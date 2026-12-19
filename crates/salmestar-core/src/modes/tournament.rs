//! Utslagsturnering for 4, 8 og 16 (2–16 spillere eller lag støttes).
//!
//! - Trekning: deltakerne stokkes med injisert frø og får seeding 1..n. Bracketen følger
//!   standard seeding (1 mot siste, 2 mot nest siste, …), så seed 1 og 2 møtes først i finalen.
//! - Færre enn 4/8/16: tomme plasser er «bye». Beste seeds får bye først (walkover i 1. runde),
//!   og to bye møtes aldri. Oddetall gir derfor walkover uten ekstra regler.
//! - Uavgjort i en kamp gir ikke vinner: `report_result` svarer [`Reported::Tie`] og kampen
//!   spilles om (ny sang), eller avgjøres med [`Tournament::decide_by_lot`] (deterministisk lodd).
//! - Spiller som faller ut: [`Tournament::withdraw`]. Motstanderen går videre på walkover.
//! - Plassering: 1 vinner, 2 finaletaper, semifinaletapere deler 3. plass, kvartfinaletapere
//!   deler 5., åttedelsfinaletapere deler 9. (ingen bronsefinale).
//!
//! Deltakerne er bare id-er; en deltaker kan være en spiller eller et lag.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::rng::SeededRng;
use super::{check_unique, ModeError};

pub const MAX_ENTRANTS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Slot {
    Player {
        player_id: String,
    },
    Bye,
    /// Venter på resultatet av forrige runde.
    Pending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchId {
    pub round: usize,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    pub id: MatchId,
    pub a: Slot,
    pub b: Slot,
    pub resolved: bool,
    /// `None` hvis kampen er avgjort uten vinner (to bye/uteblitte).
    pub winner: Option<String>,
    /// Deltakere som tapte her, for plassering.
    pub losers: Vec<String>,
    pub walkover: bool,
    pub decided_by_lot: bool,
    pub score_a: Option<u32>,
    pub score_b: Option<u32>,
    /// Hvor mange ganger kampen har endt uavgjort og blitt spilt om.
    pub replays: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoundKind {
    Final,
    SemiFinal,
    QuarterFinal,
    RoundOf16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Reported {
    Decided {
        winner: String,
    },
    /// Uavgjort: spill kampen om, eller bruk `decide_by_lot`.
    Tie,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub player_id: String,
    pub place: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tournament {
    /// Deltakerne i seedingrekkefølge etter trekningen (seed 1 først).
    pub seeding: Vec<String>,
    pub size: usize,
    pub rounds: Vec<Vec<Match>>,
    withdrawn: BTreeSet<String>,
    seed: u64,
}

/// Seeds i plassrekkefølge for en bracket av gitt størrelse: [1,8,4,5,2,7,3,6] for 8.
fn bracket_order(size: usize) -> Vec<usize> {
    let mut cur = vec![1usize];
    while cur.len() < size {
        let m = cur.len() * 2;
        cur = cur.iter().flat_map(|&s| [s, m + 1 - s]).collect();
    }
    cur
}

fn new_match(round: usize, index: usize, a: Slot, b: Slot) -> Match {
    Match {
        id: MatchId { round, index },
        a,
        b,
        resolved: false,
        winner: None,
        losers: vec![],
        walkover: false,
        decided_by_lot: false,
        score_a: None,
        score_b: None,
        replays: 0,
    }
}

impl Tournament {
    /// Trekning. 2–16 deltakere; bracketstørrelsen er neste toerpotens (2, 4, 8 eller 16).
    pub fn new(entrants: &[String], seed: u64) -> Result<Self, ModeError> {
        if entrants.len() < 2 {
            return Err(ModeError::TooFewPlayers {
                min: 2,
                got: entrants.len(),
            });
        }
        if entrants.len() > MAX_ENTRANTS {
            return Err(ModeError::TooManyPlayers {
                max: MAX_ENTRANTS,
                got: entrants.len(),
            });
        }
        check_unique(entrants)?;
        let mut seeding = entrants.to_vec();
        SeededRng::new(seed).shuffle(&mut seeding);
        let size = entrants.len().next_power_of_two();
        let order = bracket_order(size);
        let slot = |seed_no: usize| match seeding.get(seed_no - 1) {
            Some(p) => Slot::Player {
                player_id: p.clone(),
            },
            None => Slot::Bye,
        };
        let mut rounds: Vec<Vec<Match>> = Vec::new();
        let mut count = size / 2;
        let mut r = 0;
        while count >= 1 {
            let ms = (0..count)
                .map(|i| {
                    if r == 0 {
                        new_match(0, i, slot(order[2 * i]), slot(order[2 * i + 1]))
                    } else {
                        new_match(r, i, Slot::Pending, Slot::Pending)
                    }
                })
                .collect();
            rounds.push(ms);
            count /= 2;
            r += 1;
        }
        let mut t = Self {
            seeding,
            size,
            rounds,
            withdrawn: BTreeSet::new(),
            seed,
        };
        t.settle();
        Ok(t)
    }

    pub fn round_kind(&self, round: usize) -> Option<RoundKind> {
        if round >= self.rounds.len() {
            return None;
        }
        Some(match self.rounds.len() - 1 - round {
            0 => RoundKind::Final,
            1 => RoundKind::SemiFinal,
            2 => RoundKind::QuarterFinal,
            _ => RoundKind::RoundOf16,
        })
    }

    pub fn get(&self, id: MatchId) -> Option<&Match> {
        self.rounds.get(id.round)?.get(id.index)
    }

    fn is_active(&self, slot: &Slot) -> Option<String> {
        match slot {
            Slot::Player { player_id } if !self.withdrawn.contains(player_id) => {
                Some(player_id.clone())
            }
            _ => None,
        }
    }

    /// Kamper der begge deltakerne er klare og ingen vinner er funnet, i rekkefølge.
    pub fn playable_matches(&self) -> Vec<&Match> {
        self.rounds
            .iter()
            .flatten()
            .filter(|m| {
                !m.resolved && self.is_active(&m.a).is_some() && self.is_active(&m.b).is_some()
            })
            .collect()
    }

    pub fn next_match(&self) -> Option<&Match> {
        self.playable_matches().into_iter().next()
    }

    pub fn is_finished(&self) -> bool {
        self.rounds
            .last()
            .and_then(|r| r.first())
            .is_some_and(|m| m.resolved)
    }

    pub fn champion(&self) -> Option<&str> {
        let f = self.rounds.last()?.first()?;
        if f.resolved {
            f.winner.as_deref()
        } else {
            None
        }
    }

    fn resolve(
        &mut self,
        id: MatchId,
        winner: Option<String>,
        losers: Vec<String>,
        walkover: bool,
    ) {
        {
            let m = &mut self.rounds[id.round][id.index];
            m.resolved = true;
            m.winner = winner.clone();
            m.losers = losers;
            m.walkover = walkover;
        }
        if id.round + 1 < self.rounds.len() {
            let next = &mut self.rounds[id.round + 1][id.index / 2];
            let slot = match winner {
                Some(player_id) => Slot::Player { player_id },
                None => Slot::Bye,
            };
            if id.index.is_multiple_of(2) {
                next.a = slot;
            } else {
                next.b = slot;
            }
        }
    }

    /// Løser alle kamper som ikke trenger spilling: bye og uteblitte spillere.
    fn settle(&mut self) {
        loop {
            let mut changed = false;
            for r in 0..self.rounds.len() {
                for i in 0..self.rounds[r].len() {
                    let m = &self.rounds[r][i];
                    if m.resolved || m.a == Slot::Pending || m.b == Slot::Pending {
                        continue;
                    }
                    let (a, b) = (self.is_active(&m.a), self.is_active(&m.b));
                    if a.is_some() && b.is_some() {
                        continue;
                    }
                    let mut losers = Vec::new();
                    for s in [&m.a, &m.b] {
                        if let Slot::Player { player_id } = s {
                            if self.withdrawn.contains(player_id) {
                                losers.push(player_id.clone());
                            }
                        }
                    }
                    let id = m.id;
                    self.resolve(id, a.or(b), losers, true);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn ready_match(&self, id: MatchId) -> Result<&Match, ModeError> {
        let m = self.get(id).ok_or(ModeError::UnknownMatch)?;
        if m.resolved {
            return Err(ModeError::MatchDecided);
        }
        if self.is_active(&m.a).is_none() || self.is_active(&m.b).is_none() {
            return Err(ModeError::MatchNotReady);
        }
        Ok(m)
    }

    fn finish_with(&mut self, id: MatchId, a_wins: bool) -> String {
        let m = &self.rounds[id.round][id.index];
        let (Slot::Player { player_id: pa }, Slot::Player { player_id: pb }) =
            (m.a.clone(), m.b.clone())
        else {
            unreachable!("kampen er klar");
        };
        let (w, l) = if a_wins { (pa, pb) } else { (pb, pa) };
        self.resolve(id, Some(w.clone()), vec![l], false);
        self.settle();
        w
    }

    /// Rapporterer poengene fra en spilt kamp.
    pub fn report_result(
        &mut self,
        id: MatchId,
        score_a: u32,
        score_b: u32,
    ) -> Result<Reported, ModeError> {
        self.ready_match(id)?;
        {
            let m = &mut self.rounds[id.round][id.index];
            m.score_a = Some(score_a);
            m.score_b = Some(score_b);
            if score_a == score_b {
                m.replays += 1;
                return Ok(Reported::Tie);
            }
        }
        Ok(Reported::Decided {
            winner: self.finish_with(id, score_a > score_b),
        })
    }

    /// Avgjør en uavgjort kamp med deterministisk lodd fra turneringsfrøet. Gir
    /// [`ModeError::NoTie`] med mindre siste rapport for kampen var uavgjort. En avgjort
    /// rapport løser kampen, så en åpen kamp med omkamper har alltid endt uavgjort sist.
    pub fn decide_by_lot(&mut self, id: MatchId) -> Result<String, ModeError> {
        let replays = self.ready_match(id)?.replays;
        if replays == 0 {
            return Err(ModeError::NoTie);
        }
        let salt = ((id.round as u64) << 40) ^ ((id.index as u64) << 20) ^ u64::from(replays);
        let a_wins = SeededRng::new(self.seed).fork(salt).below(2) == 0;
        self.rounds[id.round][id.index].decided_by_lot = true;
        Ok(self.finish_with(id, a_wins))
    }

    /// Spilleren faller ut. Tap i kampen han står i (eller kommer til), motstanderen går videre.
    pub fn withdraw(&mut self, player_id: &str) -> Result<(), ModeError> {
        if !self.seeding.iter().any(|p| p == player_id) {
            return Err(ModeError::UnknownPlayer(player_id.into()));
        }
        self.withdrawn.insert(player_id.to_string());
        self.settle();
        Ok(())
    }

    /// Plasseringene som er avgjort så langt. Vinner 1, finaletaper 2, så delte plasser.
    pub fn placements(&self) -> Vec<Placement> {
        let total = self.rounds.len();
        let mut out = Vec::new();
        if let Some(c) = self.champion() {
            out.push(Placement {
                player_id: c.to_string(),
                place: 1,
            });
        }
        for r in (0..total).rev() {
            let place = if r == total - 1 {
                2
            } else {
                (1usize << (total - 1 - r)) as u32 + 1
            };
            for m in &self.rounds[r] {
                for l in &m.losers {
                    out.push(Placement {
                        player_id: l.clone(),
                        place,
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("p{i}")).collect()
    }

    /// Spiller alle kamper; den med lavest tall i id-en vinner (alltid avgjort).
    fn play_out(t: &mut Tournament) {
        while let Some(m) = t.next_match() {
            let (id, a, b) = (m.id, m.a.clone(), m.b.clone());
            let num = |s: &Slot| match s {
                Slot::Player { player_id } => player_id[1..].parse::<u32>().unwrap(),
                _ => unreachable!(),
            };
            let (sa, sb) = if num(&a) < num(&b) {
                (900, 100)
            } else {
                (100, 900)
            };
            t.report_result(id, sa, sb).unwrap();
        }
    }

    #[test]
    fn bracket_order_is_standard() {
        assert_eq!(bracket_order(2), vec![1, 2]);
        assert_eq!(bracket_order(4), vec![1, 4, 2, 3]);
        assert_eq!(bracket_order(8), vec![1, 8, 4, 5, 2, 7, 3, 6]);
        assert_eq!(bracket_order(16).len(), 16);
    }

    #[test]
    fn full_bracket_sizes_have_right_shape() {
        for (n, rounds) in [(4usize, 2usize), (8, 3), (16, 4)] {
            let t = Tournament::new(&ids(n), 1).unwrap();
            assert_eq!(t.size, n);
            assert_eq!(t.rounds.len(), rounds);
            assert_eq!(t.rounds[0].len(), n / 2);
            assert_eq!(t.playable_matches().len(), n / 2);
            assert!(t.rounds[0].iter().all(|m| !m.walkover));
        }
    }

    #[test]
    fn draw_is_deterministic_per_seed() {
        let a = Tournament::new(&ids(8), 5).unwrap();
        assert_eq!(a, Tournament::new(&ids(8), 5).unwrap());
        assert_ne!(a.seeding, Tournament::new(&ids(8), 6).unwrap().seeding);
        let mut s = a.seeding.clone();
        s.sort();
        assert_eq!(s, ids(8));
    }

    #[test]
    fn full_play_through_gives_champion_and_places() {
        let mut t = Tournament::new(&ids(8), 3).unwrap();
        play_out(&mut t);
        assert!(t.is_finished());
        assert_eq!(t.champion(), Some("p0"));
        let pl = t.placements();
        assert_eq!(pl.len(), 8);
        let place = |p: &str| pl.iter().find(|x| x.player_id == p).unwrap().place;
        assert_eq!(place("p0"), 1);
        assert_eq!(place("p1"), 2);
        let mut places: Vec<u32> = pl.iter().map(|p| p.place).collect();
        places.sort();
        assert_eq!(places, vec![1, 2, 3, 3, 5, 5, 5, 5]);
    }

    #[test]
    fn sixteen_places_have_shared_ninth() {
        let mut t = Tournament::new(&ids(16), 9).unwrap();
        play_out(&mut t);
        let mut places: Vec<u32> = t.placements().iter().map(|p| p.place).collect();
        places.sort();
        assert_eq!(places, vec![1, 2, 3, 3, 5, 5, 5, 5, 9, 9, 9, 9, 9, 9, 9, 9]);
    }

    #[test]
    fn five_players_in_eight_slots_gives_walkovers_for_top_seeds() {
        let t = Tournament::new(&ids(5), 2).unwrap();
        assert_eq!(t.size, 8);
        // 3 bye → 3 walkover i 1. runde; én ekte kamp.
        let walkovers = t.rounds[0].iter().filter(|m| m.walkover).count();
        assert_eq!(walkovers, 3);
        let real_first_round = t
            .playable_matches()
            .iter()
            .filter(|m| m.id.round == 0)
            .count();
        assert_eq!(real_first_round + walkovers, 4);
        // De tre beste seedene har bye.
        for seed_no in 0..3 {
            let p = &t.seeding[seed_no];
            let has_walkover = t.rounds[0]
                .iter()
                .any(|m| m.walkover && m.winner.as_deref() == Some(p));
            assert!(has_walkover, "seed {} skulle hatt bye", seed_no + 1);
        }
    }

    #[test]
    fn odd_counts_work_for_every_n_and_never_pair_two_byes() {
        for n in 2..=16 {
            for seed in 0..5 {
                let mut t = Tournament::new(&ids(n), seed).unwrap();
                assert!(t.rounds[0].iter().all(|m| m.winner.is_some()
                    || matches!((&m.a, &m.b), (Slot::Player { .. }, Slot::Player { .. }))));
                play_out(&mut t);
                assert!(t.is_finished(), "n={n}");
                assert_eq!(t.placements().len(), n, "n={n}");
                assert!(t.champion().is_some());
            }
        }
    }

    #[test]
    fn two_players_is_just_a_final() {
        let mut t = Tournament::new(&ids(2), 0).unwrap();
        assert_eq!(t.rounds.len(), 1);
        assert_eq!(t.round_kind(0), Some(RoundKind::Final));
        let m = t.next_match().unwrap().id;
        t.report_result(m, 1, 2).unwrap();
        assert!(t.is_finished());
    }

    #[test]
    fn tie_keeps_the_match_open_and_lot_decides_deterministically() {
        let mut t = Tournament::new(&ids(4), 4).unwrap();
        let id = t.next_match().unwrap().id;
        assert_eq!(t.report_result(id, 500, 500).unwrap(), Reported::Tie);
        assert!(!t.get(id).unwrap().resolved);
        assert_eq!(t.get(id).unwrap().replays, 1);
        let mut t2 = t.clone();
        let w1 = t.decide_by_lot(id).unwrap();
        assert_eq!(t2.decide_by_lot(id).unwrap(), w1);
        assert!(t.get(id).unwrap().decided_by_lot);
        // Omkamp kan også avgjøres normalt.
        assert!(matches!(
            t2.report_result(id, 1, 2),
            Err(ModeError::MatchDecided)
        ));
    }

    #[test]
    fn lot_requires_a_tie_first() {
        let mut t = Tournament::new(&ids(4), 4).unwrap();
        let id = t.next_match().unwrap().id;
        assert_eq!(t.decide_by_lot(id).unwrap_err(), ModeError::NoTie);
        assert!(!t.get(id).unwrap().resolved);
        t.report_result(id, 3, 3).unwrap();
        assert!(t.decide_by_lot(id).is_ok());
    }

    #[test]
    fn rematch_after_tie_can_be_decided_by_score() {
        let mut t = Tournament::new(&ids(4), 4).unwrap();
        let id = t.next_match().unwrap().id;
        assert_eq!(t.report_result(id, 7, 7).unwrap(), Reported::Tie);
        assert!(matches!(
            t.report_result(id, 9, 3).unwrap(),
            Reported::Decided { .. }
        ));
        assert_eq!(t.get(id).unwrap().replays, 1);
    }

    #[test]
    fn withdraw_before_match_gives_opponent_walkover() {
        let mut t = Tournament::new(&ids(4), 1).unwrap();
        let m = t.next_match().unwrap().clone();
        let Slot::Player { player_id: dropper } = m.a.clone() else {
            panic!()
        };
        let Slot::Player { player_id: other } = m.b.clone() else {
            panic!()
        };
        t.withdraw(&dropper).unwrap();
        let after = t.get(m.id).unwrap();
        assert!(after.resolved && after.walkover);
        assert_eq!(after.winner.as_deref(), Some(other.as_str()));
        assert_eq!(after.losers, vec![dropper]);
    }

    #[test]
    fn withdraw_of_an_advanced_player_before_his_next_opponent_is_known() {
        let mut t = Tournament::new(&ids(4), 1).unwrap();
        // Spill første kamp, la vinneren falle ut mens den andre semifinalen ennå ikke er spilt.
        let first = t.next_match().unwrap().id;
        let Reported::Decided { winner } = t.report_result(first, 10, 1).unwrap() else {
            panic!()
        };
        t.withdraw(&winner).unwrap();
        let second = t.next_match().unwrap().id;
        let Reported::Decided { winner: w2 } = t.report_result(second, 10, 1).unwrap() else {
            panic!()
        };
        // Finalen er løst på walkover til vinneren av semifinale 2.
        assert!(t.is_finished());
        assert_eq!(t.champion(), Some(w2.as_str()));
        let pl = t.placements();
        assert_eq!(pl.iter().find(|p| p.player_id == winner).unwrap().place, 2);
    }

    #[test]
    fn last_one_standing_after_everyone_else_withdraws_is_champion() {
        let mut t = Tournament::new(&ids(4), 1).unwrap();
        for p in ids(4).into_iter().take(3) {
            t.withdraw(&p).unwrap();
        }
        assert!(t.is_finished());
        assert_eq!(t.champion(), Some("p3"));
        assert!(t.next_match().is_none());
        let pl = t.placements();
        assert_eq!(pl.len(), 4);
        assert_eq!(pl.iter().find(|p| p.player_id == "p3").unwrap().place, 1);
    }

    #[test]
    fn errors_for_unknown_and_not_ready_matches() {
        let mut t = Tournament::new(&ids(4), 1).unwrap();
        assert_eq!(
            t.report_result(MatchId { round: 5, index: 0 }, 1, 0)
                .unwrap_err(),
            ModeError::UnknownMatch
        );
        assert_eq!(
            t.report_result(MatchId { round: 1, index: 0 }, 1, 0)
                .unwrap_err(),
            ModeError::MatchNotReady
        );
        assert_eq!(
            t.withdraw("ukjent").unwrap_err(),
            ModeError::UnknownPlayer("ukjent".into())
        );
        assert!(Tournament::new(&ids(1), 0).is_err());
        assert!(Tournament::new(&ids(17), 0).is_err());
        assert!(Tournament::new(&["a".into(), "a".into()], 0).is_err());
    }

    #[test]
    fn round_kinds_name_the_last_rounds() {
        let t = Tournament::new(&ids(16), 0).unwrap();
        assert_eq!(t.round_kind(0), Some(RoundKind::RoundOf16));
        assert_eq!(t.round_kind(1), Some(RoundKind::QuarterFinal));
        assert_eq!(t.round_kind(2), Some(RoundKind::SemiFinal));
        assert_eq!(t.round_kind(3), Some(RoundKind::Final));
        assert_eq!(t.round_kind(4), None);
    }

    #[test]
    fn state_serializes_for_the_screen() {
        let t = Tournament::new(&ids(4), 1).unwrap();
        let json = serde_json::to_string(&t).unwrap();
        assert!(json.contains("\"rounds\""));
        assert!(json.contains("\"type\":\"player\""));
    }
}
