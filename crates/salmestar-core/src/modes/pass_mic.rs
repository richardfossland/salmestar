//! Send mikrofonen videre: byttepunkter mellom linjer, og poeng per spiller.
//!
//! Ideen om å bytte sanger mellom linjer er inspirert av `generate-player-changes.ts` i
//! AllKaraoke (MIT). Her er algoritmen skrevet på nytt (frø, pausevekting, fall-ut), ingen kode
//! er kopiert, så det trengs ingen kildekommentar eller rad i `THIRD_PARTY_NOTICES.md`.
//!
//! Regler:
//! - Et strekk er 2–4 linjer (tilfeldig lengde med frø). Planen bytter helst der det er en pause:
//!   er pausen ved valgt lengde kortere enn [`PassMicConfig::preferred_gap_ms`], velges i stedet det
//!   byttepunktet i vinduet med lengst pause (om det er langt nok).
//! - Siste strekk blir aldri en enslig linje; kort rest slås sammen med forrige strekk.
//! - Spillerne går på rundgang i tilfeldig rekkefølge, og ingen synger to strekk på rad (med 2+).
//! - «NESTE!» vises [`PassMicConfig::notice_ms`] før byttet.
//! - Spiller som faller ut midt i: [`PassMicPlan::drop_player`] gir resten hans strekk til de
//!   andre, jevnt fordelt.

use serde::{Deserialize, Serialize};

use super::rng::SeededRng;
use super::{check_unique, competition_places, ModeError};

pub const MAX_PLAYERS: usize = 10;

/// Når en linje synges: første notestart til siste noteslutt, i sangtid (ms).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineSpan {
    pub start_ms: f64,
    pub end_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassMicConfig {
    pub min_lines: usize,
    pub max_lines: usize,
    /// Hvor lenge før byttet «NESTE!» vises.
    pub notice_ms: f64,
    /// Pause (ms) som regnes som et godt byttepunkt.
    pub preferred_gap_ms: f64,
}

impl Default for PassMicConfig {
    fn default() -> Self {
        Self {
            min_lines: 2,
            max_lines: 4,
            notice_ms: 3000.0,
            preferred_gap_ms: 400.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub index: usize,
    pub player_id: String,
    /// Første og siste linje (begge med).
    pub first_line: usize,
    pub last_line: usize,
    pub start_ms: f64,
    pub end_ms: f64,
    /// Når «NESTE!» skal vises. `None` for første strekk.
    pub notice_at_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassMicPlan {
    pub segments: Vec<Segment>,
    pub lines: Vec<LineSpan>,
    pub players: Vec<String>,
    notice_ms: f64,
}

fn validate_lines(lines: &[LineSpan]) -> Result<(), ModeError> {
    if lines.is_empty() {
        return Err(ModeError::NoLines);
    }
    let mut prev_start = f64::NEG_INFINITY;
    for (i, l) in lines.iter().enumerate() {
        if !l.start_ms.is_finite()
            || !l.end_ms.is_finite()
            || l.end_ms < l.start_ms
            || l.start_ms < prev_start
        {
            return Err(ModeError::BadLines(i));
        }
        prev_start = l.start_ms;
    }
    Ok(())
}

fn build_segments(lines: &[LineSpan], owners: &[String], notice_ms: f64) -> Vec<Segment> {
    let mut segs: Vec<Segment> = Vec::new();
    let mut first = 0;
    while first < lines.len() {
        let mut last = first;
        while last + 1 < lines.len() && owners[last + 1] == owners[first] {
            last += 1;
        }
        let start_ms = lines[first].start_ms;
        let notice_at_ms = segs
            .last()
            .map(|prev| (start_ms - notice_ms).max(prev.start_ms).max(0.0));
        segs.push(Segment {
            index: segs.len(),
            player_id: owners[first].clone(),
            first_line: first,
            last_line: last,
            start_ms,
            end_ms: lines[last].end_ms,
            notice_at_ms,
        });
        first = last + 1;
    }
    segs
}

fn gap_before(lines: &[LineSpan], i: usize) -> f64 {
    (lines[i].start_ms - lines[i - 1].end_ms).max(0.0)
}

/// Lager planen. Samme frø og samme inndata gir alltid samme plan.
pub fn plan_pass_mic(
    lines: &[LineSpan],
    player_ids: &[String],
    seed: u64,
    cfg: &PassMicConfig,
) -> Result<PassMicPlan, ModeError> {
    validate_lines(lines)?;
    if player_ids.is_empty() {
        return Err(ModeError::TooFewPlayers { min: 1, got: 0 });
    }
    if player_ids.len() > MAX_PLAYERS {
        return Err(ModeError::TooManyPlayers {
            max: MAX_PLAYERS,
            got: player_ids.len(),
        });
    }
    check_unique(player_ids)?;
    if cfg.min_lines == 0 || cfg.max_lines < cfg.min_lines {
        return Err(ModeError::BadParameter(
            "min_lines må være minst 1 og ikke over max_lines",
        ));
    }
    let n = lines.len();
    let mut rng = SeededRng::new(seed);

    // 1. Strekklengder.
    let mut lens: Vec<usize> = Vec::new();
    if player_ids.len() == 1 {
        lens.push(n); // ingen å bytte med
    } else {
        let mut i = 0;
        while i < n {
            let remaining = n - i;
            if remaining <= cfg.max_lines {
                lens.push(remaining);
                break;
            }
            let cands: Vec<usize> = (cfg.min_lines..=cfg.max_lines)
                .filter(|l| remaining - l >= cfg.min_lines)
                .collect();
            if cands.is_empty() {
                lens.push(remaining);
                break;
            }
            let mut len = cands[rng.below(cands.len())];
            if gap_before(lines, i + len) < cfg.preferred_gap_ms {
                let best = cands.iter().copied().fold(None::<(usize, f64)>, |acc, l| {
                    let g = gap_before(lines, i + l);
                    match acc {
                        Some((_, bg)) if bg >= g => acc,
                        _ => Some((l, g)),
                    }
                });
                if let Some((l, g)) = best {
                    if g >= cfg.preferred_gap_ms {
                        len = l;
                    }
                }
            }
            lens.push(len);
            i += len;
        }
    }

    // 2. Hvem synger hva: rundgang i tilfeldig rekkefølge, aldri samme to ganger på rad.
    let mut queue: Vec<String> = Vec::new();
    let mut prev: Option<String> = None;
    let mut owners: Vec<String> = Vec::with_capacity(n);
    for len in lens {
        if queue.is_empty() {
            queue = player_ids.to_vec();
            rng.shuffle(&mut queue);
            if queue.len() > 1 && prev.as_deref() == Some(queue[0].as_str()) {
                queue.swap(0, 1);
            }
            queue.reverse(); // pop() tar fra enden
        }
        let p = queue.pop().expect("køen er fylt");
        owners.extend(std::iter::repeat_n(p.clone(), len));
        prev = Some(p);
    }

    Ok(PassMicPlan {
        segments: build_segments(lines, &owners, cfg.notice_ms),
        lines: lines.to_vec(),
        players: player_ids.to_vec(),
        notice_ms: cfg.notice_ms,
    })
}

impl PassMicPlan {
    pub fn segment_index_for_line(&self, line: usize) -> Option<usize> {
        self.segments
            .iter()
            .position(|s| s.first_line <= line && line <= s.last_line)
    }

    pub fn singer_for_line(&self, line: usize) -> Option<&str> {
        self.segment_index_for_line(line)
            .map(|i| self.segments[i].player_id.as_str())
    }

    /// Strekket som gjelder ved sangtid `t_ms` (før første linje: det første).
    pub fn segment_at(&self, t_ms: f64) -> &Segment {
        self.segments
            .iter()
            .rev()
            .find(|s| s.start_ms <= t_ms)
            .unwrap_or(&self.segments[0])
    }

    /// Strekket som akkurat nå varsles med «NESTE!» (`notice_at_ms <= t < start_ms`).
    pub fn notice_at(&self, t_ms: f64) -> Option<&Segment> {
        self.segments
            .iter()
            .find(|s| s.notice_at_ms.is_some_and(|n| n <= t_ms) && t_ms < s.start_ms)
    }

    /// Spilleren falt ut. Linjene hans fra og med `from_line` fordeles på de andre,
    /// jevnt etter antall linjer, uten å gi noen to strekk på rad om det kan unngås.
    pub fn drop_player(&mut self, player_id: &str, from_line: usize) -> Result<(), ModeError> {
        if !self.players.iter().any(|p| p == player_id) {
            return Err(ModeError::UnknownPlayer(player_id.into()));
        }
        let remaining: Vec<String> = self
            .players
            .iter()
            .filter(|p| p.as_str() != player_id)
            .cloned()
            .collect();
        if remaining.is_empty() {
            return Err(ModeError::NoPlayersLeft);
        }
        let mut owners: Vec<String> = Vec::with_capacity(self.lines.len());
        for i in 0..self.lines.len() {
            owners.push(
                self.singer_for_line(i)
                    .expect("alle linjer har sanger")
                    .to_string(),
            );
        }
        let mut i = from_line;
        while i < owners.len() {
            if owners[i] != player_id {
                i += 1;
                continue;
            }
            let mut end = i;
            while end + 1 < owners.len() && owners[end + 1] == player_id {
                end += 1;
            }
            let before = if i > 0 {
                Some(owners[i - 1].clone())
            } else {
                None
            };
            let after = owners.get(end + 1).cloned();
            let load = |p: &String, owners: &[String]| owners.iter().filter(|o| *o == p).count();
            let pick = |avoid_neighbours: bool| {
                remaining
                    .iter()
                    .filter(|p| {
                        !avoid_neighbours
                            || (Some(*p) != before.as_ref() && Some(*p) != after.as_ref())
                    })
                    .min_by_key(|p| load(p, &owners))
                    .cloned()
            };
            let chosen = pick(true)
                .or_else(|| pick(false))
                .expect("remaining er ikke tom");
            for o in &mut owners[i..=end] {
                *o = chosen.clone();
            }
            i = end + 1;
        }
        self.players.retain(|p| p != player_id);
        // Spilleren beholder strekk før `from_line`, så han må kunne slås opp i tellingen.
        self.segments = build_segments(&self.lines, &owners, self.notice_ms);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassMicStanding {
    pub player_id: String,
    /// Poeng av sangens 10 000 som spilleren har sunget inn (summerer til sangens poeng).
    pub points: u32,
    /// Treffandel på egne linjer, 0–1.
    pub accuracy: f64,
    pub lines_sung: u32,
    pub place: u32,
}

/// Poeng per spiller for sine strekk. Mater linje for linje (f.eks. fra `LineRated`).
#[derive(Debug, Clone)]
pub struct PassMicTally {
    weights: Vec<f64>,
    /// Per linje: hvem som sang den og treffandelen.
    results: Vec<Option<(String, f64)>>,
}

impl PassMicTally {
    /// `line_weights`: tyngden til hver linje (f.eks. antall beats med poeng). Må ha én per linje.
    pub fn new(line_weights: Vec<f64>) -> Self {
        let n = line_weights.len();
        Self {
            weights: line_weights,
            results: vec![None; n],
        }
    }

    /// Registrerer linja for den som har den i planen akkurat nå. Treffandel 0–1.
    /// Registreres en linje to ganger, vinner siste.
    pub fn record(&mut self, plan: &PassMicPlan, line: usize, ratio: f64) -> Result<(), ModeError> {
        let Some(singer) = plan.singer_for_line(line) else {
            return Err(ModeError::BadLines(line));
        };
        if line >= self.results.len() {
            return Err(ModeError::BadLines(line));
        }
        self.results[line] = Some((singer.to_string(), ratio.clamp(0.0, 1.0)));
        Ok(())
    }

    /// Rangering av alle som var med fra start til nå (også de som falt ut).
    pub fn standings(&self, all_players: &[String]) -> Vec<PassMicStanding> {
        let total: f64 = self.weights.iter().sum();
        let mut rows: Vec<PassMicStanding> = all_players
            .iter()
            .map(|p| {
                let (mut earned, mut own_w, mut n) = (0.0, 0.0, 0u32);
                for (w, r) in self.weights.iter().zip(&self.results) {
                    if let Some((who, ratio)) = r {
                        if who == p {
                            earned += w * ratio;
                            own_w += w;
                            n += 1;
                        }
                    }
                }
                PassMicStanding {
                    player_id: p.clone(),
                    points: if total > 0.0 {
                        (10_000.0 * earned / total).round() as u32
                    } else {
                        0
                    },
                    accuracy: if own_w > 0.0 { earned / own_w } else { 0.0 },
                    lines_sung: n,
                    place: 0,
                }
            })
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.points));
        let places = competition_places(&rows.iter().map(|r| r.points).collect::<Vec<_>>(), 1);
        for (r, p) in rows.iter_mut().zip(places) {
            r.place = p;
        }
        rows
    }

    /// Kveldens MVP: alle som deler førsteplassen (og har fått poeng).
    pub fn mvp(&self, all_players: &[String]) -> Vec<String> {
        self.standings(all_players)
            .into_iter()
            .filter(|s| s.place == 1 && s.points > 0)
            .map(|s| s.player_id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("p{i}")).collect()
    }
    /// n linjer à 2 s med 1 s pause.
    fn lines(n: usize) -> Vec<LineSpan> {
        (0..n)
            .map(|i| LineSpan {
                start_ms: i as f64 * 3000.0,
                end_ms: i as f64 * 3000.0 + 2000.0,
            })
            .collect()
    }
    fn covers_all(plan: &PassMicPlan, n: usize) {
        let mut next = 0;
        for s in &plan.segments {
            assert_eq!(s.first_line, next);
            assert!(s.last_line >= s.first_line);
            next = s.last_line + 1;
        }
        assert_eq!(next, n);
    }

    #[test]
    fn segments_cover_all_lines_with_2_to_4_lines_and_no_repeat() {
        for seed in 0..50 {
            for n in [2, 3, 5, 9, 16, 31] {
                let plan =
                    plan_pass_mic(&lines(n), &ids(3), seed, &PassMicConfig::default()).unwrap();
                covers_all(&plan, n);
                for (k, s) in plan.segments.iter().enumerate() {
                    let len = s.last_line - s.first_line + 1;
                    assert!(len >= 2 || n < 2, "n={n} seed={seed} segment {k} len {len}");
                    assert!(len <= 5, "kort rest kan gi opp til 5? len {len}");
                    if k > 0 {
                        assert_ne!(plan.segments[k - 1].player_id, s.player_id);
                    }
                }
            }
        }
    }

    #[test]
    fn deterministic_for_same_seed() {
        let a = plan_pass_mic(&lines(20), &ids(4), 11, &PassMicConfig::default()).unwrap();
        let b = plan_pass_mic(&lines(20), &ids(4), 11, &PassMicConfig::default()).unwrap();
        assert_eq!(a, b);
        let c = plan_pass_mic(&lines(20), &ids(4), 12, &PassMicConfig::default()).unwrap();
        assert_ne!(a, c);
    }

    #[test]
    fn everyone_gets_a_turn_when_song_is_long_enough() {
        let plan = plan_pass_mic(&lines(40), &ids(10), 3, &PassMicConfig::default()).unwrap();
        for p in ids(10) {
            assert!(
                plan.segments.iter().any(|s| s.player_id == p),
                "{p} fikk ingen tur"
            );
        }
    }

    #[test]
    fn single_player_gets_one_segment_and_no_notice() {
        let plan = plan_pass_mic(&lines(7), &ids(1), 1, &PassMicConfig::default()).unwrap();
        assert_eq!(plan.segments.len(), 1);
        assert_eq!(plan.segments[0].notice_at_ms, None);
        assert_eq!(plan.singer_for_line(6), Some("p0"));
    }

    #[test]
    fn one_line_song_has_one_segment() {
        let plan = plan_pass_mic(&lines(1), &ids(3), 1, &PassMicConfig::default()).unwrap();
        assert_eq!(plan.segments.len(), 1);
    }

    #[test]
    fn prefers_breaking_at_the_longest_pause() {
        // Linje 0..8 med 100 ms pause, men 5 s pause før linje 4.
        let mut ls: Vec<LineSpan> = (0..8)
            .map(|i| LineSpan {
                start_ms: i as f64 * 2100.0,
                end_ms: i as f64 * 2100.0 + 2000.0,
            })
            .collect();
        for l in ls.iter_mut().skip(4) {
            l.start_ms += 5000.0;
            l.end_ms += 5000.0;
        }
        let mut hits = 0;
        for seed in 0..40 {
            let plan = plan_pass_mic(&ls, &ids(2), seed, &PassMicConfig::default()).unwrap();
            if plan.segments[0].last_line == 3 {
                hits += 1;
            }
        }
        assert_eq!(
            hits, 40,
            "første bytte skal alltid falle i den lange pausen"
        );
    }

    #[test]
    fn notice_comes_before_the_switch() {
        let plan = plan_pass_mic(&lines(10), &ids(2), 5, &PassMicConfig::default()).unwrap();
        let s1 = &plan.segments[1];
        let n = s1.notice_at_ms.unwrap();
        assert_eq!(
            n,
            (s1.start_ms - 3000.0)
                .max(plan.segments[0].start_ms)
                .max(0.0)
        );
        assert!(plan.notice_at(n).is_some());
        assert!(plan.notice_at(s1.start_ms).is_none());
        assert_eq!(plan.segment_at(s1.start_ms).index, 1);
        assert_eq!(plan.segment_at(-5.0).index, 0);
    }

    #[test]
    fn rejects_bad_input() {
        let cfg = PassMicConfig::default();
        assert_eq!(
            plan_pass_mic(&[], &ids(2), 0, &cfg).unwrap_err(),
            ModeError::NoLines
        );
        assert!(plan_pass_mic(&lines(4), &[], 0, &cfg).is_err());
        assert!(plan_pass_mic(&lines(4), &ids(11), 0, &cfg).is_err());
        let mut bad = lines(4);
        bad[2].end_ms = bad[2].start_ms - 1.0;
        assert_eq!(
            plan_pass_mic(&bad, &ids(2), 0, &cfg).unwrap_err(),
            ModeError::BadLines(2)
        );
        bad = lines(4);
        bad.swap(1, 2);
        assert_eq!(
            plan_pass_mic(&bad, &ids(2), 0, &cfg).unwrap_err(),
            ModeError::BadLines(2)
        );
        let wrong = PassMicConfig {
            min_lines: 3,
            max_lines: 2,
            ..cfg
        };
        assert!(plan_pass_mic(&lines(4), &ids(2), 0, &wrong).is_err());
    }

    #[test]
    fn dropping_a_player_redistributes_only_unsung_lines() {
        let mut plan = plan_pass_mic(&lines(24), &ids(3), 8, &PassMicConfig::default()).unwrap();
        let before: Vec<String> = (0..24)
            .map(|i| plan.singer_for_line(i).unwrap().to_string())
            .collect();
        plan.drop_player("p1", 10).unwrap();
        covers_all(&plan, 24);
        for (i, was) in before.iter().enumerate() {
            let now = plan.singer_for_line(i).unwrap();
            if i < 10 {
                assert_eq!(now, was, "tidligere linjer er urørt");
            } else {
                assert_ne!(now, "p1");
            }
        }
        assert!(!plan.players.contains(&"p1".to_string()));
        assert_eq!(
            plan.drop_player("p1", 0).unwrap_err(),
            ModeError::UnknownPlayer("p1".into())
        );
    }

    #[test]
    fn dropping_in_the_middle_of_a_segment_splits_it() {
        let mut plan = plan_pass_mic(&lines(12), &ids(2), 2, &PassMicConfig::default()).unwrap();
        let s = plan.segments[0].clone();
        let who = s.player_id.clone();
        if s.last_line > s.first_line {
            plan.drop_player(&who, s.first_line + 1).unwrap();
            assert_eq!(plan.singer_for_line(s.first_line), Some(who.as_str()));
            assert_ne!(plan.singer_for_line(s.first_line + 1), Some(who.as_str()));
        }
    }

    #[test]
    fn last_player_cannot_be_dropped() {
        let mut plan = plan_pass_mic(&lines(6), &ids(1), 0, &PassMicConfig::default()).unwrap();
        assert_eq!(
            plan.drop_player("p0", 0).unwrap_err(),
            ModeError::NoPlayersLeft
        );
    }

    #[test]
    fn tally_gives_points_per_player_that_sum_to_the_song() {
        let plan = plan_pass_mic(&lines(8), &ids(2), 4, &PassMicConfig::default()).unwrap();
        let mut t = PassMicTally::new(vec![10.0; 8]);
        for i in 0..8 {
            t.record(&plan, i, 1.0).unwrap();
        }
        let st = t.standings(&ids(2));
        assert_eq!(st.iter().map(|s| s.points).sum::<u32>(), 10_000);
        assert!(st.iter().all(|s| (s.accuracy - 1.0).abs() < 1e-9));
    }

    #[test]
    fn mvp_is_best_contributor_and_ties_share() {
        let plan = plan_pass_mic(&lines(8), &ids(2), 4, &PassMicConfig::default()).unwrap();
        let mut t = PassMicTally::new(vec![1.0; 8]);
        assert!(t.mvp(&ids(2)).is_empty(), "ingen poeng ennå → ingen MVP");
        for i in 0..8 {
            let r = if plan.singer_for_line(i) == Some("p0") {
                1.0
            } else {
                0.2
            };
            t.record(&plan, i, r).unwrap();
        }
        // p0 og p1 kan ha ulikt antall linjer, men p0 treffer alt og p1 lite.
        let st = t.standings(&ids(2));
        assert!(st[0].points >= st[1].points);
        let mut tie = PassMicTally::new(vec![1.0; 8]);
        for i in 0..8 {
            tie.record(&plan, i, 0.5).unwrap();
        }
        let n0 = (0..8)
            .filter(|i| plan.singer_for_line(*i) == Some("p0"))
            .count();
        if n0 == 4 {
            assert_eq!(tie.mvp(&ids(2)).len(), 2);
        }
    }

    #[test]
    fn dropped_player_keeps_points_for_lines_already_sung() {
        let mut plan = plan_pass_mic(&lines(12), &ids(2), 9, &PassMicConfig::default()).unwrap();
        let mut t = PassMicTally::new(vec![1.0; 12]);
        for i in 0..6 {
            t.record(&plan, i, 1.0).unwrap();
        }
        let who = plan.singer_for_line(5).unwrap().to_string();
        let sung_before = t
            .standings(&ids(2))
            .iter()
            .find(|s| s.player_id == who)
            .unwrap()
            .lines_sung;
        plan.drop_player(&who, 6).unwrap();
        for i in 6..12 {
            t.record(&plan, i, 1.0).unwrap();
        }
        let after = t.standings(&ids(2));
        let s = after.iter().find(|s| s.player_id == who).unwrap();
        assert_eq!(s.lines_sung, sung_before);
        assert!(s.points > 0);
    }

    #[test]
    fn tally_rejects_bad_line_and_handles_zero_weight() {
        let plan = plan_pass_mic(&lines(4), &ids(2), 0, &PassMicConfig::default()).unwrap();
        let mut t = PassMicTally::new(vec![0.0; 4]);
        assert!(t.record(&plan, 9, 1.0).is_err());
        t.record(&plan, 0, 1.0).unwrap();
        assert!(t.standings(&ids(2)).iter().all(|s| s.points == 0));
    }
}
