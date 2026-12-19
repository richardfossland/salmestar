//! How hard a song is to sing, 1–5, estimated from its notes.
//!
//! UltraStar files carry no difficulty, and this is not the singer's Easy/Normal/Hard setting (see
//! [`crate::Difficulty`]). Five things make a song hard, each scored 0–1 between an easy and a hard reference
//! value:
//!
//! - range: semitones between the 5th and 95th percentile pitch, counted by time sung, so a few short pickup
//!   notes or one stray note do not stretch it
//! - speed: syllables per second while singing (inside lines, so intros, outros and breaks do not count;
//!   a `~` continuation is the same syllable, not a new one)
//! - leaps: share of note-to-note jumps of a fourth (5 semitones) or more inside a line
//! - runs: share of notes that are `~` continuations, a syllable moving across several pitches
//! - held: share of the pitched singing time in notes of a second or longer
//!
//! The references sit near the 10th and 90th percentile of a 72-part library of pop, rock and musical songs;
//! weights and bands were tuned by ear on it (2026-11-15). Runs and held notes, the hard part of big ballads,
//! weigh more than leaps, which in fast songs are mostly fourths between short syllables.
//! A song is hard when it is hard on the whole and also when one or two things are very hard (a fast but flat
//! rap verse, a slow ballad with a two-octave range), so the score blends the weighted mean with the mean of the
//! two highest components. Absolute pitch is not used: files put the same melody in different octaves.
//!
//! Freestyle and rap notes have no pitch to hit, so they count for speed only. A duet takes its harder part.

use crate::ultrastar::{Line, Note, Song};

const LEAP_SEMITONES: i32 = 5;
const HELD_MS: f64 = 1000.0;

struct Scale {
    easy: f64,
    hard: f64,
    weight: f64,
}

const RANGE: Scale = Scale {
    easy: 7.0,
    hard: 17.0,
    weight: 0.25,
};
const SPEED: Scale = Scale {
    easy: 1.6,
    hard: 3.6,
    weight: 0.20,
};
const LEAPS: Scale = Scale {
    easy: 0.02,
    hard: 0.26,
    weight: 0.10,
};
const RUNS: Scale = Scale {
    easy: 0.02,
    hard: 0.22,
    weight: 0.25,
};
const HELD: Scale = Scale {
    easy: 0.05,
    hard: 0.35,
    weight: 0.15,
};

/// How much of the score is the mean of the two hardest components rather than the weighted mean.
const PEAK_SHARE: f64 = 0.3;
/// Lowest score for 2, 3, 4 and 5 stars.
const BANDS: [f64; 4] = [0.212, 0.371, 0.478, 0.625];

impl Scale {
    fn level(&self, value: f64) -> f64 {
        ((value - self.easy) / (self.hard - self.easy)).clamp(0.0, 1.0)
    }
}

fn is_pitched(n: &Note) -> bool {
    !n.note_type.is_rap() && !n.note_type.is_freestyle()
}

fn is_continuation(n: &Note) -> bool {
    n.lyric.trim_start().starts_with('~')
}

/// 0–1 for one singing part; `None` when it has no notes.
pub fn part_score(lines: &[Line]) -> Option<f64> {
    let lines: Vec<&Line> = lines.iter().filter(|l| !l.notes.is_empty()).collect();
    if lines.is_empty() {
        return None;
    }

    let sung_ms: f64 = lines
        .iter()
        .map(|l| l.notes[l.notes.len() - 1].end_ms - l.notes[0].start_ms)
        .sum();
    let syllables = lines
        .iter()
        .flat_map(|l| l.notes.iter())
        .filter(|n| !is_continuation(n))
        .count();
    let speed = syllables as f64 / (sung_ms / 1000.0).max(1.0);

    let mut leaps = 0usize;
    let mut steps = 0usize;
    let mut runs = 0usize;
    let mut pitched_ms = 0.0;
    let mut held_ms = 0.0;
    let mut pitches: Vec<(i32, f64)> = Vec::new();
    for line in &lines {
        let pitched: Vec<&Note> = line.notes.iter().filter(|n| is_pitched(n)).collect();
        for pair in pitched.windows(2) {
            steps += 1;
            if (pair[1].pitch - pair[0].pitch).abs() >= LEAP_SEMITONES {
                leaps += 1;
            }
        }
        for n in &pitched {
            runs += usize::from(is_continuation(n));
            pitched_ms += n.duration_ms;
            if n.duration_ms >= HELD_MS {
                held_ms += n.duration_ms;
            }
            pitches.push((n.pitch, n.duration_ms));
        }
    }
    pitches.sort_unstable_by_key(|&(p, _)| p);
    let range = match (pitches.first(), pitches.last()) {
        (Some(_), Some(&(top, _))) => {
            // The pitch where the time sung so far first reaches `q` of all of it.
            let at = |q: f64| {
                let mut sung = 0.0;
                pitches
                    .iter()
                    .find(|&&(_, ms)| {
                        sung += ms;
                        sung >= q * pitched_ms
                    })
                    .map_or(top, |&(p, _)| p)
            };
            (at(0.95) - at(0.05)) as f64
        }
        _ => 0.0,
    };
    let share = |part: f64, whole: f64| if whole > 0.0 { part / whole } else { 0.0 };

    let levels = [
        (RANGE.level(range), RANGE.weight),
        (SPEED.level(speed), SPEED.weight),
        (LEAPS.level(share(leaps as f64, steps as f64)), LEAPS.weight),
        (
            RUNS.level(share(runs as f64, pitches.len() as f64)),
            RUNS.weight,
        ),
        (HELD.level(share(held_ms, pitched_ms)), HELD.weight),
    ];
    let mean =
        levels.iter().map(|(l, w)| l * w).sum::<f64>() / levels.iter().map(|(_, w)| w).sum::<f64>();
    let mut sorted: Vec<f64> = levels.iter().map(|(l, _)| *l).collect();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let peak = (sorted[0] + sorted[1]) / 2.0;
    Some((1.0 - PEAK_SHARE) * mean + PEAK_SHARE * peak)
}

/// 1–5 for a song; 0 when it has no notes to judge.
pub fn song_difficulty(song: &Song) -> u8 {
    song.parts
        .iter()
        .filter_map(|p| part_score(&p.lines))
        .reduce(f64::max)
        .map_or(0, |s| 1 + BANDS.iter().filter(|&&b| s >= b).count() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ultrastar::{Note, NoteType, SongHeader, SongPart};

    fn note(note_type: NoteType, pitch: i32, start_ms: f64, duration_ms: f64) -> Note {
        Note {
            note_type,
            start_beat: 0,
            duration_beats: 1,
            pitch,
            lyric: "la".into(),
            start_ms,
            duration_ms,
            end_ms: start_ms + duration_ms,
        }
    }

    /// `count` lines of 8 notes, `gap` ms apart, each `len` ms long, cycling through `pitches`.
    fn part(count: usize, gap: f64, len: f64, pitches: &[i32], ty: NoteType) -> SongPart {
        let lines = (0..count)
            .map(|l| Line {
                notes: (0..8)
                    .map(|i| {
                        note(
                            ty,
                            pitches[i % pitches.len()],
                            (l * 8 + i) as f64 * gap,
                            len,
                        )
                    })
                    .collect(),
                start_beat: 0,
                end_beat: 0,
                start_ms: 0.0,
                end_ms: 0.0,
            })
            .collect();
        SongPart {
            name: "P".into(),
            is_name_from_file: false,
            lines,
        }
    }

    fn song(parts: Vec<SongPart>) -> Song {
        Song {
            header: SongHeader::default(),
            parts,
            total_duration_ms: 0.0,
            min_pitch: 0,
            max_pitch: 0,
            is_duet: false,
            warnings: vec![],
        }
    }

    const HARD: [i32; 8] = [48, 60, 72, 55, 67, 50, 62, 74];

    #[test]
    fn no_notes_is_not_rated() {
        assert_eq!(song_difficulty(&song(vec![])), 0);
    }

    #[test]
    fn slow_narrow_ballad_is_1() {
        let s = song(vec![part(
            20,
            900.0,
            800.0,
            &[60, 62, 64, 62],
            NoteType::Regular,
        )]);
        assert_eq!(song_difficulty(&s), 1);
    }

    #[test]
    fn fast_wide_jumpy_song_is_5() {
        let s = song(vec![part(40, 150.0, 100.0, &HARD, NoteType::Regular)]);
        assert_eq!(song_difficulty(&s), 5);
    }

    #[test]
    fn density_alone_does_not_decide_it() {
        let hard = song_difficulty(&song(vec![part(
            40,
            150.0,
            100.0,
            &HARD,
            NoteType::Regular,
        )]));
        let flat = song_difficulty(&song(vec![part(
            40,
            150.0,
            100.0,
            &[60, 61, 62, 61],
            NoteType::Regular,
        )]));
        let ballad = song_difficulty(&song(vec![part(
            20,
            900.0,
            800.0,
            &[60, 62, 64, 62],
            NoteType::Regular,
        )]));
        assert!(flat < hard && flat > ballad);
    }

    #[test]
    fn duet_takes_the_harder_part() {
        let s = song(vec![
            part(20, 900.0, 800.0, &[60, 62], NoteType::Regular),
            part(40, 150.0, 100.0, &HARD, NoteType::Regular),
        ]);
        assert_eq!(song_difficulty(&s), 5);
    }

    #[test]
    fn a_slow_ballad_with_a_wide_range_and_held_notes_is_not_easy() {
        let s = song(vec![part(
            20,
            1500.0,
            1400.0,
            &[55, 72, 60, 74, 57, 71],
            NoteType::Regular,
        )]);
        assert!(song_difficulty(&s) >= 3);
    }

    #[test]
    fn runs_are_harder_than_one_note_per_syllable() {
        let plain = part(20, 400.0, 350.0, &[60, 62, 64, 62], NoteType::Regular);
        let mut runs = plain.clone();
        for line in &mut runs.lines {
            for (i, n) in line.notes.iter_mut().enumerate() {
                if i % 2 == 1 {
                    n.lyric = "~".into();
                }
            }
        }
        let plain = part_score(&plain.lines).unwrap();
        let runs = part_score(&runs.lines).unwrap();
        assert!(runs > plain);
    }

    #[test]
    fn short_pickup_notes_do_not_stretch_the_range() {
        let mut low = part(20, 400.0, 350.0, &[60, 62, 64, 62], NoteType::Regular);
        // A 60 ms note at 40 before every line: 11% of the notes, 2% of the time sung.
        let pickups: Vec<Line> = (0..20)
            .map(|l| Line {
                notes: vec![note(NoteType::Regular, 40, l as f64 * 3200.0 - 100.0, 60.0)],
                start_beat: 0,
                end_beat: 0,
                start_ms: 0.0,
                end_ms: 0.0,
            })
            .collect();
        low.lines.extend(pickups);
        let plain = part(20, 400.0, 350.0, &[60, 62, 64, 62], NoteType::Regular);
        let low = part_score(&low.lines).unwrap();
        let plain = part_score(&plain.lines).unwrap();
        assert!(low - plain < 0.05, "{low} vs {plain}");
    }

    #[test]
    fn rap_has_no_pitch_to_hit() {
        let hard = song_difficulty(&song(vec![part(
            40,
            150.0,
            100.0,
            &HARD,
            NoteType::Regular,
        )]));
        let rap = song_difficulty(&song(vec![part(
            40,
            150.0,
            100.0,
            &[10, 90, 10, 90],
            NoteType::Rap,
        )]));
        assert!(rap < hard);
    }
}
