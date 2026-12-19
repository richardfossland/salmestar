//! Lag mot lag.
//!
//! **Lagpoeng = snitt** av medlemmenes poeng (standard). Begrunnelse: lagene har ulikt antall
//! (7 mot 8), og bare noen få synger i hver runde (én aktiv mikrofon per lag). En sum ville
//! favorisert det største laget; snittet belønner kvalitet, ikke antall. Bare medlemmer som
//! faktisk har sunget (har et resultat) teller med i snittet, så en som ikke har fått tur
//! drar ikke laget ned. En som falt ut midt i en sang teller med de poengene han rakk.
//! [`TeamScoring::Sum`] finnes for lag med like mange spillere.
//!
//! **Kjent svakhet (åpent spørsmål til Richard):** siden bare de som har sunget teller, kan et
//! lag tjene på at den svakeste faller ut før han har fått poeng, eller på at han aldri får tur.
//! Regelen er bevisst ikke endret. Alternativer: la ikke-sungne telle som 0, eller kreve at alle
//! har sunget like mange strekk før laget kan vinne.

use serde::{Deserialize, Serialize};

use super::rng::SeededRng;
use super::{check_unique, competition_places, ModeError};

pub const MIN_TEAMS: usize = 2;
pub const MAX_TEAMS: usize = 4;
pub const MAX_PER_TEAM: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    /// Teknisk id («team-1»). Visningsnavn kommer fra innhold eller vertens valg.
    pub id: String,
    pub player_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TeamScoring {
    #[default]
    Average,
    Sum,
}

/// Poengene til en spiller som har sunget. Spillere uten tur utelates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberScore {
    pub player_id: String,
    pub score: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamRank {
    pub team_id: String,
    pub score: u32,
    /// Hvor mange medlemmer som har sunget.
    pub members_counted: u32,
    pub place: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TeamsOutcome {
    Winner { team_id: String, margin: u32 },
    Draw { team_ids: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamsResult {
    pub ranking: Vec<TeamRank>,
    pub outcome: TeamsOutcome,
}

/// Fordeler spillerne tilfeldig (med frø) på `team_count` lag. Lagstørrelsene
/// er aldri mer enn én fra hverandre.
pub fn assign_teams(
    player_ids: &[String],
    team_count: usize,
    seed: u64,
) -> Result<Vec<Team>, ModeError> {
    if !(MIN_TEAMS..=MAX_TEAMS).contains(&team_count) {
        return Err(ModeError::BadParameter("antall lag må være 2–4"));
    }
    if player_ids.len() < team_count {
        return Err(ModeError::TooFewPlayers {
            min: team_count,
            got: player_ids.len(),
        });
    }
    if player_ids.len() > MAX_PER_TEAM * team_count {
        return Err(ModeError::TooManyPlayers {
            max: MAX_PER_TEAM * team_count,
            got: player_ids.len(),
        });
    }
    check_unique(player_ids)?;
    let mut order: Vec<String> = player_ids.to_vec();
    SeededRng::new(seed).shuffle(&mut order);
    let mut teams: Vec<Team> = (0..team_count)
        .map(|i| Team {
            id: format!("team-{}", i + 1),
            player_ids: vec![],
        })
        .collect();
    for (i, p) in order.into_iter().enumerate() {
        teams[i % team_count].player_ids.push(p);
    }
    Ok(teams)
}

pub fn score_teams(
    teams: &[Team],
    scores: &[MemberScore],
    scoring: TeamScoring,
) -> Result<TeamsResult, ModeError> {
    if teams.len() < MIN_TEAMS {
        return Err(ModeError::TooFewPlayers {
            min: MIN_TEAMS,
            got: teams.len(),
        });
    }
    let all: Vec<String> = teams
        .iter()
        .flat_map(|t| t.player_ids.iter().cloned())
        .collect();
    check_unique(&all)?;
    let score_ids: Vec<String> = scores.iter().map(|s| s.player_id.clone()).collect();
    check_unique(&score_ids)?;
    for s in scores {
        if !all.contains(&s.player_id) {
            return Err(ModeError::UnknownPlayer(s.player_id.clone()));
        }
    }

    let mut rows: Vec<(String, u32, u32)> = teams
        .iter()
        .map(|t| {
            let member: Vec<u32> = scores
                .iter()
                .filter(|s| t.player_ids.contains(&s.player_id))
                .map(|s| s.score)
                .collect();
            let sum: u64 = member.iter().map(|&x| u64::from(x)).sum();
            let n = member.len() as u32;
            let score = match scoring {
                TeamScoring::Sum => sum.min(u64::from(u32::MAX)) as u32,
                TeamScoring::Average if n == 0 => 0,
                TeamScoring::Average => (sum as f64 / f64::from(n)).round() as u32,
            };
            (t.id.clone(), score, n)
        })
        .collect();
    // Det som vises er det som teller: avrundet score avgjør, ikke brøken.
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    let places = competition_places(&rows.iter().map(|r| r.1).collect::<Vec<_>>(), 1);
    let ranking: Vec<TeamRank> = rows
        .into_iter()
        .zip(places)
        .map(|((team_id, score, members_counted), place)| TeamRank {
            team_id,
            score,
            members_counted,
            place,
        })
        .collect();

    let outcome = if ranking[0].place == ranking[1].place {
        TeamsOutcome::Draw {
            team_ids: ranking
                .iter()
                .filter(|r| r.place == 1)
                .map(|r| r.team_id.clone())
                .collect(),
        }
    } else {
        TeamsOutcome::Winner {
            team_id: ranking[0].team_id.clone(),
            margin: ranking[0].score - ranking[1].score,
        }
    };
    Ok(TeamsResult { ranking, outcome })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("p{i}")).collect()
    }
    fn ms(id: &str, score: u32) -> MemberScore {
        MemberScore {
            player_id: id.into(),
            score,
        }
    }
    fn team(id: &str, players: &[&str]) -> Team {
        Team {
            id: id.into(),
            player_ids: players.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn assignment_is_balanced_deterministic_and_complete() {
        for n in 2..=16 {
            let teams = assign_teams(&ids(n), 2, 99).unwrap();
            let (a, b) = (teams[0].player_ids.len(), teams[1].player_ids.len());
            assert!(a.abs_diff(b) <= 1, "n={n}");
            assert_eq!(a + b, n);
        }
        let t1 = assign_teams(&ids(9), 2, 5).unwrap();
        assert_eq!(t1, assign_teams(&ids(9), 2, 5).unwrap());
        assert_ne!(t1, assign_teams(&ids(9), 2, 6).unwrap());
        assert_eq!(t1[0].player_ids.len(), 5); // 9 → 5 + 4
    }

    #[test]
    fn assignment_rejects_bad_input() {
        assert!(assign_teams(&ids(1), 2, 0).is_err());
        assert!(assign_teams(&ids(17), 2, 0).is_err());
        assert!(assign_teams(&ids(4), 1, 0).is_err());
        let dup = vec!["a".to_string(), "a".to_string()];
        assert_eq!(
            assign_teams(&dup, 2, 0).unwrap_err(),
            ModeError::DuplicatePlayer("a".into())
        );
    }

    #[test]
    fn average_is_fair_with_unequal_team_sizes() {
        // Lag 1 har 3 spillere, lag 2 har 5. Alle synger like bra → uavgjort, ikke seier til det store.
        let teams = [
            team("t1", &["a", "b", "c"]),
            team("t2", &["d", "e", "f", "g", "h"]),
        ];
        let scores: Vec<MemberScore> = ["a", "b", "c", "d", "e", "f", "g", "h"]
            .iter()
            .map(|p| ms(p, 6000))
            .collect();
        let avg = score_teams(&teams, &scores, TeamScoring::Average).unwrap();
        assert!(matches!(avg.outcome, TeamsOutcome::Draw { .. }));
        let sum = score_teams(&teams, &scores, TeamScoring::Sum).unwrap();
        assert_eq!(sum.ranking[0].team_id, "t2"); // summen favoriserer det store laget
    }

    #[test]
    fn winner_and_margin() {
        let teams = [team("t1", &["a", "b"]), team("t2", &["c", "d"])];
        let r = score_teams(
            &teams,
            &[ms("a", 8000), ms("b", 6000), ms("c", 5000), ms("d", 6000)],
            TeamScoring::Average,
        )
        .unwrap();
        assert_eq!(
            r.outcome,
            TeamsOutcome::Winner {
                team_id: "t1".into(),
                margin: 1500
            }
        );
        assert_eq!(r.ranking[0].score, 7000);
    }

    #[test]
    fn only_members_who_sang_count_and_empty_team_scores_zero() {
        let teams = [team("t1", &["a", "b", "c"]), team("t2", &["d", "e"])];
        let r = score_teams(&teams, &[ms("a", 4000)], TeamScoring::Average).unwrap();
        assert_eq!(r.ranking[0].team_id, "t1");
        assert_eq!(r.ranking[0].members_counted, 1);
        assert_eq!(r.ranking[1].score, 0);
        assert_eq!(r.ranking[1].members_counted, 0);
    }

    #[test]
    fn nobody_sang_is_a_draw_at_zero() {
        let teams = [team("t1", &["a"]), team("t2", &["b"])];
        let r = score_teams(&teams, &[], TeamScoring::Average).unwrap();
        assert!(matches!(r.outcome, TeamsOutcome::Draw { ref team_ids } if team_ids.len() == 2));
    }

    #[test]
    fn rounding_decides_ties() {
        // 6000.0 og 6000.4 vises begge som 6000 → uavgjort.
        let teams = [
            team("t1", &["a", "b"]),
            team("t2", &["c", "d", "e", "f", "g"]),
        ];
        let r = score_teams(
            &teams,
            &[
                ms("a", 6000),
                ms("b", 6000),
                ms("c", 6000),
                ms("d", 6000),
                ms("e", 6000),
                ms("f", 6000),
                ms("g", 6002),
            ],
            TeamScoring::Average,
        )
        .unwrap();
        assert_eq!(r.ranking[0].score, r.ranking[1].score);
        assert!(matches!(r.outcome, TeamsOutcome::Draw { .. }));
    }

    #[test]
    fn rejects_unknown_and_duplicate_scores() {
        let teams = [team("t1", &["a"]), team("t2", &["b"])];
        assert_eq!(
            score_teams(&teams, &[ms("x", 1)], TeamScoring::Sum).unwrap_err(),
            ModeError::UnknownPlayer("x".into())
        );
        assert!(score_teams(&teams, &[ms("a", 1), ms("a", 2)], TeamScoring::Sum).is_err());
        assert!(score_teams(&teams[..1], &[], TeamScoring::Sum).is_err());
    }
}
