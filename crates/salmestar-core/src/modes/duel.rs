//! Duell: 2–4 spillere synger samtidig. Høyest poeng vinner.
//!
//! Spiller som faller ut midt i («dropped») beholder poengene han rakk, men rangeres under alle
//! som sang ferdig. Er bare én igjen, vinner han på walkover (`by_forfeit`).

use serde::{Deserialize, Serialize};

use super::{check_unique, competition_places, ModeError};

pub const DUEL_MIN_PLAYERS: usize = 2;
pub const DUEL_MAX_PLAYERS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuelEntry {
    pub player_id: String,
    pub score: u32,
    /// Falt ut før sangen var ferdig.
    #[serde(default)]
    pub dropped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuelRank {
    pub player_id: String,
    pub score: u32,
    /// 1 = best. Like poeng gir lik plass (1, 1, 3).
    pub place: u32,
    pub dropped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DuelOutcome {
    Winner {
        player_id: String,
        /// Poengforskjell til nærmeste konkurrent.
        margin: u32,
        by_forfeit: bool,
    },
    /// To eller flere deler førsteplassen.
    Draw { player_ids: Vec<String> },
    /// Alle falt ut.
    NoContest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuelResult {
    pub ranking: Vec<DuelRank>,
    pub outcome: DuelOutcome,
}

fn validate(entries: &[DuelEntry]) -> Result<(), ModeError> {
    if entries.len() < DUEL_MIN_PLAYERS {
        return Err(ModeError::TooFewPlayers {
            min: DUEL_MIN_PLAYERS,
            got: entries.len(),
        });
    }
    if entries.len() > DUEL_MAX_PLAYERS {
        return Err(ModeError::TooManyPlayers {
            max: DUEL_MAX_PLAYERS,
            got: entries.len(),
        });
    }
    let ids: Vec<String> = entries.iter().map(|e| e.player_id.clone()).collect();
    check_unique(&ids)
}

/// Spilleren som leder alene akkurat nå (for «ledelsesskifte»). `None` ved delt ledelse.
pub fn current_leader(entries: &[DuelEntry]) -> Option<&str> {
    let active: Vec<&DuelEntry> = entries.iter().filter(|e| !e.dropped).collect();
    let top = active.iter().map(|e| e.score).max()?;
    let mut leaders = active.iter().filter(|e| e.score == top);
    let first = leaders.next()?;
    if leaders.next().is_some() {
        None
    } else {
        Some(first.player_id.as_str())
    }
}

pub fn resolve_duel(entries: &[DuelEntry]) -> Result<DuelResult, ModeError> {
    validate(entries)?;
    let mut active: Vec<&DuelEntry> = entries.iter().filter(|e| !e.dropped).collect();
    let mut dropped: Vec<&DuelEntry> = entries.iter().filter(|e| e.dropped).collect();
    // Stabil sortering: like poeng beholder inngangsrekkefølgen.
    active.sort_by_key(|e| std::cmp::Reverse(e.score));
    dropped.sort_by_key(|e| std::cmp::Reverse(e.score));

    let a_scores: Vec<u32> = active.iter().map(|e| e.score).collect();
    let d_scores: Vec<u32> = dropped.iter().map(|e| e.score).collect();
    let mut ranking = Vec::new();
    for (e, p) in active.iter().zip(competition_places(&a_scores, 1)) {
        ranking.push(DuelRank {
            player_id: e.player_id.clone(),
            score: e.score,
            place: p,
            dropped: false,
        });
    }
    for (e, p) in dropped
        .iter()
        .zip(competition_places(&d_scores, active.len() as u32 + 1))
    {
        ranking.push(DuelRank {
            player_id: e.player_id.clone(),
            score: e.score,
            place: p,
            dropped: true,
        });
    }

    let outcome = match active.as_slice() {
        [] => DuelOutcome::NoContest,
        [only] => {
            let best_other = dropped.first().map_or(0, |d| d.score);
            DuelOutcome::Winner {
                player_id: only.player_id.clone(),
                margin: only.score.saturating_sub(best_other),
                by_forfeit: true,
            }
        }
        [first, second, ..] => {
            if first.score == second.score {
                DuelOutcome::Draw {
                    player_ids: active
                        .iter()
                        .take_while(|e| e.score == first.score)
                        .map(|e| e.player_id.clone())
                        .collect(),
                }
            } else {
                DuelOutcome::Winner {
                    player_id: first.player_id.clone(),
                    margin: first.score - second.score,
                    by_forfeit: false,
                }
            }
        }
    };
    Ok(DuelResult { ranking, outcome })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str, score: u32) -> DuelEntry {
        DuelEntry {
            player_id: id.into(),
            score,
            dropped: false,
        }
    }
    fn gone(id: &str, score: u32) -> DuelEntry {
        DuelEntry {
            player_id: id.into(),
            score,
            dropped: true,
        }
    }

    #[test]
    fn higher_score_wins_with_margin() {
        let r = resolve_duel(&[e("a", 5000), e("b", 7200)]).unwrap();
        assert_eq!(
            r.outcome,
            DuelOutcome::Winner {
                player_id: "b".into(),
                margin: 2200,
                by_forfeit: false
            }
        );
        assert_eq!(r.ranking[0].player_id, "b");
        assert_eq!(r.ranking[0].place, 1);
        assert_eq!(r.ranking[1].place, 2);
    }

    #[test]
    fn exact_tie_is_a_draw() {
        let r = resolve_duel(&[e("a", 6000), e("b", 6000)]).unwrap();
        assert_eq!(
            r.outcome,
            DuelOutcome::Draw {
                player_ids: vec!["a".into(), "b".into()]
            }
        );
        assert!(r.ranking.iter().all(|x| x.place == 1));
    }

    #[test]
    fn four_players_partial_tie_for_first() {
        let r = resolve_duel(&[e("a", 100), e("b", 900), e("c", 900), e("d", 500)]).unwrap();
        assert_eq!(
            r.outcome,
            DuelOutcome::Draw {
                player_ids: vec!["b".into(), "c".into()]
            }
        );
        let places: Vec<u32> = r.ranking.iter().map(|x| x.place).collect();
        assert_eq!(places, vec![1, 1, 3, 4]);
    }

    #[test]
    fn tie_for_second_still_has_a_winner() {
        let r = resolve_duel(&[e("a", 900), e("b", 500), e("c", 500)]).unwrap();
        assert!(
            matches!(r.outcome, DuelOutcome::Winner { ref player_id, margin: 400, .. } if player_id == "a")
        );
        let places: Vec<u32> = r.ranking.iter().map(|x| x.place).collect();
        assert_eq!(places, vec![1, 2, 2]);
    }

    #[test]
    fn dropped_player_ranks_below_finishers_even_with_more_points() {
        let r = resolve_duel(&[gone("a", 9000), e("b", 1000), e("c", 800)]).unwrap();
        assert_eq!(r.ranking[0].player_id, "b");
        assert_eq!(r.ranking[2].player_id, "a");
        assert_eq!(r.ranking[2].place, 3);
        assert!(matches!(
            r.outcome,
            DuelOutcome::Winner {
                margin: 200,
                by_forfeit: false,
                ..
            }
        ));
    }

    #[test]
    fn last_one_standing_wins_by_forfeit() {
        let r = resolve_duel(&[gone("a", 3000), e("b", 1000)]).unwrap();
        assert_eq!(
            r.outcome,
            DuelOutcome::Winner {
                player_id: "b".into(),
                margin: 0,
                by_forfeit: true
            }
        );
    }

    #[test]
    fn everyone_dropped_is_no_contest() {
        let r = resolve_duel(&[gone("a", 3000), gone("b", 1000)]).unwrap();
        assert_eq!(r.outcome, DuelOutcome::NoContest);
        assert_eq!(r.ranking[0].place, 1);
    }

    #[test]
    fn rejects_bad_player_counts_and_duplicates() {
        assert_eq!(
            resolve_duel(&[e("a", 1)]).unwrap_err(),
            ModeError::TooFewPlayers { min: 2, got: 1 }
        );
        let five: Vec<DuelEntry> = (0..5).map(|i| e(&format!("p{i}"), 1)).collect();
        assert_eq!(
            resolve_duel(&five).unwrap_err(),
            ModeError::TooManyPlayers { max: 4, got: 5 }
        );
        assert_eq!(
            resolve_duel(&[e("a", 1), e("a", 2)]).unwrap_err(),
            ModeError::DuplicatePlayer("a".into())
        );
    }

    #[test]
    fn leader_is_none_on_tie_and_ignores_dropped() {
        assert_eq!(current_leader(&[e("a", 5), e("b", 7)]), Some("b"));
        assert_eq!(current_leader(&[e("a", 5), e("b", 5)]), None);
        assert_eq!(
            current_leader(&[gone("a", 99), e("b", 7), e("c", 3)]),
            Some("b")
        );
        assert_eq!(current_leader(&[]), None);
    }
}
