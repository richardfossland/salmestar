//! Spillmoduser: ren, deterministisk regellogikk oppå poengene fra [`crate::ScoringSession`].
//!
//! Modusene vet ingenting om hvordan frames kommer inn. De tar ferdige poeng, eller
//! linjeresultater, og gir rangering, utfall og planer som skjermen kan tegne.
//! Ingen tråder, ingen filsystem, ingen systemklokke og ingen tilfeldighet uten injisert frø
//! (se [`rng::SeededRng`]), så alt kompilerer også til `wasm32-unknown-unknown`.
//!
//! - [`duel`]: 2–4 spillere samtidig, vinner eller uavgjort.
//! - [`teams`]: lagfordeling og lagpoeng (snitt som standard).
//! - [`pass_mic`]: byttepunkter mellom linjer og poeng per spiller.
//! - [`tournament`]: utslagsturnering for 4, 8 og 16 (2–16 støttes, med walkover).
//! - [`sing_along`]: menighetsmåler 0–100 og terskler. Ingen taper.
//!
//! Brukertekst (kommentarer, titler) hører hjemme i `content/*.json`, ikke her.

pub mod duel;
pub mod pass_mic;
pub mod rng;
pub mod sing_along;
pub mod teams;
pub mod tournament;

pub use duel::{resolve_duel, DuelEntry, DuelOutcome, DuelRank, DuelResult};
pub use pass_mic::{
    plan_pass_mic, LineSpan, PassMicConfig, PassMicPlan, PassMicStanding, PassMicTally, Segment,
};
pub use rng::SeededRng;
pub use sing_along::{MeterEvent, MeterLevel, SingAlongMeter, SingAlongSummary};
pub use teams::{
    assign_teams, score_teams, MemberScore, Team, TeamRank, TeamScoring, TeamsOutcome, TeamsResult,
};
pub use tournament::{Match, MatchId, Placement, Reported, RoundKind, Slot, Tournament};

/// Feil fra reglene i spillmodusene.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ModeError {
    #[error("trenger minst {min} spillere, fikk {got}")]
    TooFewPlayers { min: usize, got: usize },
    #[error("maks {max} spillere, fikk {got}")]
    TooManyPlayers { max: usize, got: usize },
    #[error("«{0}» er med flere ganger")]
    DuplicatePlayer(String),
    #[error("ukjent spiller «{0}»")]
    UnknownPlayer(String),
    #[error("sangen har ingen linjer")]
    NoLines,
    #[error("linje {0} har ugyldig tid eller ligger ikke i rekkefølge")]
    BadLines(usize),
    #[error("ugyldig innstilling: {0}")]
    BadParameter(&'static str),
    #[error("ingen spillere igjen")]
    NoPlayersLeft,
    #[error("kampen finnes ikke")]
    UnknownMatch,
    #[error("kampen er ikke klar: begge plasser må være avgjort")]
    MatchNotReady,
    #[error("kampen er allerede avgjort")]
    MatchDecided,
    #[error("kampen står uavgjort, bruk omkamp eller loddtrekning")]
    NoTie,
}

/// Sjekker at id-ene er unike.
pub(crate) fn check_unique(ids: &[String]) -> Result<(), ModeError> {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !seen.insert(id.as_str()) {
            return Err(ModeError::DuplicatePlayer(id.clone()));
        }
    }
    Ok(())
}

/// Konkurranserangering: like poeng gir lik plass, neste plass hoppes over (1, 1, 3).
/// `scores` må allerede være sortert synkende. `first_place` er plassen til første element.
pub(crate) fn competition_places(scores: &[u32], first_place: u32) -> Vec<u32> {
    let mut out = Vec::with_capacity(scores.len());
    for (i, s) in scores.iter().enumerate() {
        if i > 0 && scores[i - 1] == *s {
            out.push(out[i - 1]);
        } else {
            out.push(first_place + i as u32);
        }
    }
    out
}
