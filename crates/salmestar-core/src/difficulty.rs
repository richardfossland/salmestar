//! Vanskelighetsgrad → toleranse i halvtoner.

use salmestar_protocol::Difficulty;

/// Hvor langt unna noten en toneramme kan ligge og fortsatt telle som treff (halvtoner,
/// inklusive grensen). Lett ±2, Middels ±1, Vanskelig ±0,5.
///
/// Encores `match_pitch` og `PipelineConfig.tolerance` regner i hele halvtoner på en avrundet
/// tone. SalmeStar sammenligner derfor selv den målte, brøkdelte tonen mot noten (se
/// `session::is_hit`) i stedet for å endre Encore.
pub fn tolerance_semitones(difficulty: Difficulty) -> f32 {
    match difficulty {
        Difficulty::Easy => 2.0,
        Difficulty::Medium => 1.0,
        Difficulty::Hard => 0.5,
    }
}

/// Korteste avstand mellom to toner modulo 12 (oktavfri), 0–6 halvtoner.
pub fn octave_free_distance(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(12.0);
    if d > 6.0 {
        12.0 - d
    } else {
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerances_follow_the_plan() {
        assert_eq!(tolerance_semitones(Difficulty::Easy), 2.0);
        assert_eq!(tolerance_semitones(Difficulty::Medium), 1.0);
        assert_eq!(tolerance_semitones(Difficulty::Hard), 0.5);
    }

    #[test]
    fn distance_ignores_octaves() {
        assert_eq!(octave_free_distance(60.0, 72.0), 0.0);
        assert_eq!(octave_free_distance(48.0, 60.0), 0.0);
        assert!((octave_free_distance(60.3, 48.0) - 0.3).abs() < 1e-4);
        assert!((octave_free_distance(59.5, 60.0) - 0.5).abs() < 1e-4);
        assert!((octave_free_distance(66.0, 60.0) - 6.0).abs() < 1e-4);
        assert!((octave_free_distance(71.0, 60.0) - 1.0).abs() < 1e-4);
    }
}
