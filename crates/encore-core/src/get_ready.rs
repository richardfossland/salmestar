use crate::difficulty::Difficulty;
use crate::ultrastar::{Song, SongPart};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum VoiceLabel {
    Higher,
    Lower,
    Highest,
    Middle,
    Lowest,
}

impl VoiceLabel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Higher => "higher",
            Self::Lower => "lower",
            Self::Highest => "highest",
            Self::Middle => "middle",
            Self::Lowest => "lowest",
        }
    }

    pub fn display_label(&self) -> &'static str {
        match self {
            Self::Higher => "Higher voice",
            Self::Lower => "Lower voice",
            Self::Highest => "Highest voice",
            Self::Middle => "Middle voice",
            Self::Lowest => "Lowest voice",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct GetReadySlot {
    pub mic_number: u32,
    pub part_index: usize,
    pub singer: Option<String>,
    pub difficulty: Difficulty,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct GetReadyPart {
    pub part_index: usize,
    pub name_from_file: Option<String>,
    pub voice_label: Option<VoiceLabel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct GetReadySetup {
    pub slots: Vec<GetReadySlot>,
    pub key: i32,
    pub last_key: Option<i32>,
    pub parts: Vec<GetReadyPart>,
}

/// Computes the duration-weighted median pitch for a song part.
/// Freestyle notes are ignored. Notes are weighted by duration_ms (or duration_beats).
pub fn compute_part_median_pitch(part: &SongPart) -> Option<f64> {
    let mut notes_with_weight: Vec<(f64, f64)> = Vec::new();
    for line in &part.lines {
        for note in &line.notes {
            if note.note_type.is_freestyle() {
                continue;
            }
            let weight = if note.duration_ms > 0.0 {
                note.duration_ms
            } else {
                note.duration_beats as f64
            };
            if weight > 0.0 {
                notes_with_weight.push((note.pitch as f64, weight));
            }
        }
    }

    if notes_with_weight.is_empty() {
        return None;
    }

    // Sort ascending by pitch
    notes_with_weight.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let total_weight: f64 = notes_with_weight.iter().map(|(_, w)| *w).sum();
    let half_weight = total_weight / 2.0;

    let mut accumulated = 0.0;
    for (pitch, weight) in notes_with_weight {
        accumulated += weight;
        if accumulated >= half_weight {
            return Some(pitch);
        }
    }

    None
}

/// Compare each part's median note pitch, weighted by note length.
/// Label only when every neighbouring pair differs by 3 semitones or more
/// and no pair differs by 10 to 14 semitones (an octave written off by the chart).
/// For 2 parts: Higher / Lower.
/// For 3 parts: Highest / Middle / Lowest.
/// Otherwise None for all parts.
pub fn compute_voice_labels(parts: &[SongPart]) -> Vec<Option<VoiceLabel>> {
    if parts.len() < 2 || parts.len() > 3 {
        return vec![None; parts.len()];
    }

    let medians: Vec<Option<f64>> = parts.iter().map(compute_part_median_pitch).collect();

    // If any part has no valid notes, no labels
    if medians.iter().any(|m| m.is_none()) {
        return vec![None; parts.len()];
    }

    let part_medians: Vec<(usize, f64)> = medians
        .iter()
        .enumerate()
        .map(|(i, m)| (i, m.unwrap()))
        .collect();

    let mut sorted = part_medians.clone();
    sorted.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

    // "no pair differs by 10 to 14 semitones (an octave written off by the chart)"
    for i in 0..sorted.len() {
        for j in (i + 1)..sorted.len() {
            let diff = (sorted[j].1 - sorted[i].1).abs();
            if (10.0..=14.0).contains(&diff) {
                return vec![None; parts.len()];
            }
        }
    }

    // "every neighbouring pair differs by 3 semitones or more"
    for w in sorted.windows(2) {
        let diff = (w[1].1 - w[0].1).abs();
        if diff < 3.0 {
            return vec![None; parts.len()];
        }
    }

    let mut labels = vec![None; parts.len()];
    if sorted.len() == 2 {
        labels[sorted[0].0] = Some(VoiceLabel::Lower);
        labels[sorted[1].0] = Some(VoiceLabel::Higher);
    } else if sorted.len() == 3 {
        labels[sorted[0].0] = Some(VoiceLabel::Lowest);
        labels[sorted[1].0] = Some(VoiceLabel::Middle);
        labels[sorted[2].0] = Some(VoiceLabel::Highest);
    }

    labels
}

/// Pure computation of GetReadySetup:
/// 1. Mics, names and difficulties come from the machine-wide last setup.
/// 2. A mic no longer configured is left out, a missing one kept.
/// 3. Parts: when the song has the same number of parts as the last setup, each mic keeps its part.
///    Otherwise mics are split across parts in mic order (Mic 1 -> A, Mic 2 -> B, Mic 3 -> A …);
///    a solo puts every mic in Part A.
/// 4. No last setup yet: every connected configured mic as a guest on Normal, split as in rule 3.
/// 5. Configured mics not in the last setup stay out.
/// 6. Key = this song's last key, else 0.
pub fn compute_get_ready_setup(
    song: &Song,
    stored_slots: Option<&[GetReadySlot]>,
    configured_mics: &[(u32, bool)], // (mic_number, connected)
    last_key: Option<i32>,
) -> GetReadySetup {
    let song_part_count = song.parts.len().max(1);

    let voice_labels = compute_voice_labels(&song.parts);
    let parts: Vec<GetReadyPart> = song
        .parts
        .iter()
        .enumerate()
        .map(|(i, p)| GetReadyPart {
            part_index: i,
            name_from_file: if p.is_name_from_file {
                Some(p.name.clone())
            } else {
                None
            },
            voice_label: voice_labels.get(i).copied().flatten(),
        })
        .collect();

    let configured_map: HashMap<u32, bool> = configured_mics.iter().copied().collect();

    let slots = match stored_slots {
        None => {
            // First song ever: every connected configured mic as a guest on Normal,
            // split in mic order (or solo: all part 0).
            let mut connected: Vec<u32> = configured_mics
                .iter()
                .filter(|(_, conn)| *conn)
                .map(|(num, _)| *num)
                .collect();
            connected.sort();

            connected
                .iter()
                .enumerate()
                .map(|(idx, &mic_num)| {
                    let part_index = if song_part_count == 1 {
                        0
                    } else {
                        idx % song_part_count
                    };
                    GetReadySlot {
                        mic_number: mic_num,
                        part_index,
                        singer: None,
                        difficulty: Difficulty::Normal,
                    }
                })
                .collect()
        }
        Some(stored) => {
            // A mic of the last setup that's no longer configured is left out, a missing one kept.
            // Configured mics that aren't in the last setup stay out.
            let mut surviving_slots: Vec<GetReadySlot> = stored
                .iter()
                .filter(|s| configured_map.contains_key(&s.mic_number))
                .cloned()
                .collect();

            let stored_part_count = stored.iter().map(|s| s.part_index + 1).max().unwrap_or(1);

            if song_part_count == 1 {
                // A solo puts every mic in part 0
                for s in &mut surviving_slots {
                    s.part_index = 0;
                }
            } else if song_part_count == stored_part_count {
                // When the song has the same number of parts as the last setup, each mic keeps its part.
                for s in &mut surviving_slots {
                    if s.part_index >= song_part_count {
                        s.part_index = song_part_count - 1;
                    }
                }
            } else {
                // Otherwise mics are split across parts in mic order (Mic 1 -> A, Mic 2 -> B, Mic 3 -> A …)
                let mut mic_order: Vec<u32> =
                    surviving_slots.iter().map(|s| s.mic_number).collect();
                mic_order.sort();

                let mic_to_part: HashMap<u32, usize> = mic_order
                    .into_iter()
                    .enumerate()
                    .map(|(idx, mic_num)| (mic_num, idx % song_part_count))
                    .collect();

                for s in &mut surviving_slots {
                    if let Some(&p) = mic_to_part.get(&s.mic_number) {
                        s.part_index = p;
                    }
                }
            }

            surviving_slots
        }
    };

    let key = last_key.unwrap_or(0);

    GetReadySetup {
        slots,
        key,
        last_key,
        parts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ultrastar::{parse_from_str, Line, Note, NoteType, SongHeader};

    #[test]
    fn test_ac1_duet_file_part_names() {
        // A duet file with only #DUETSINGERP1:Mara / #DUETSINGERP2:Leo
        let txt_named = r#"#TITLE:Duet Song
#ARTIST:Two Singers
#BPM:120.0
#GAP:0
#DUETSINGERP1:Mara
#DUETSINGERP2:Leo
P1
: 0 4 60 Hel-
: 4 4 62 lo
P2
: 8 4 64 Wor-
: 12 4 65 ld
E
"#;
        let (song_named, _) = parse_from_str(txt_named).expect("parse named duet");
        assert_eq!(song_named.parts.len(), 2);
        assert_eq!(song_named.parts[0].name, "Mara");
        assert!(song_named.parts[0].is_name_from_file);
        assert_eq!(song_named.parts[1].name, "Leo");
        assert!(song_named.parts[1].is_name_from_file);

        // A duet with no names gets parts marked as not from the file
        let txt_unnamed = r#"#TITLE:Unnamed Duet
#ARTIST:Two Singers
#BPM:120.0
#GAP:0
P1
: 0 4 60 Hel-
: 4 4 62 lo
P2
: 8 4 64 Wor-
: 12 4 65 ld
E
"#;
        let (song_unnamed, _) = parse_from_str(txt_unnamed).expect("parse unnamed duet");
        assert_eq!(song_unnamed.parts.len(), 2);
        assert_eq!(song_unnamed.parts[0].name, "Part 1");
        assert!(!song_unnamed.parts[0].is_name_from_file);
        assert_eq!(song_unnamed.parts[1].name, "Part 2");
        assert!(!song_unnamed.parts[1].is_name_from_file);
    }

    #[test]
    fn test_ac2_duet_after_stored_solo_setup() {
        // Duet song with 2 parts
        let song = Song {
            header: SongHeader::default(),
            parts: vec![
                SongPart {
                    name: "Part 1".to_string(),
                    is_name_from_file: false,
                    lines: vec![],
                },
                SongPart {
                    name: "Part 2".to_string(),
                    is_name_from_file: false,
                    lines: vec![],
                },
            ],
            total_duration_ms: 1000.0,
            min_pitch: 0,
            max_pitch: 0,
            is_duet: true,
            warnings: vec![],
        };

        // Stored solo setup of Mics 1, 2, 3 (all part 0)
        let stored = vec![
            GetReadySlot {
                mic_number: 1,
                part_index: 0,
                singer: Some("Ana".to_string()),
                difficulty: Difficulty::Normal,
            },
            GetReadySlot {
                mic_number: 2,
                part_index: 0,
                singer: None,
                difficulty: Difficulty::Normal,
            },
            GetReadySlot {
                mic_number: 3,
                part_index: 0,
                singer: Some("Ben".to_string()),
                difficulty: Difficulty::Normal,
            },
        ];

        let configured = vec![(1, true), (2, true), (3, true)];

        let setup = compute_get_ready_setup(&song, Some(&stored), &configured, None);

        // Expect: Mic 1 and 3 on part 0, and Mic 2 on part 1
        assert_eq!(setup.slots.len(), 3);
        let slot1 = setup.slots.iter().find(|s| s.mic_number == 1).unwrap();
        let slot2 = setup.slots.iter().find(|s| s.mic_number == 2).unwrap();
        let slot3 = setup.slots.iter().find(|s| s.mic_number == 3).unwrap();

        assert_eq!(slot1.part_index, 0);
        assert_eq!(slot2.part_index, 1);
        assert_eq!(slot3.part_index, 0);
    }

    #[test]
    fn test_ac3_no_stored_setup_and_mic_added_since() {
        let song = Song {
            header: SongHeader::default(),
            parts: vec![SongPart {
                name: "Lead".to_string(),
                is_name_from_file: false,
                lines: vec![],
            }],
            total_duration_ms: 1000.0,
            min_pitch: 0,
            max_pitch: 0,
            is_duet: false,
            warnings: vec![],
        };

        // With no stored setup: every connected configured mic returned as a guest on Normal
        let configured = vec![(1, true), (2, false), (3, true)];
        let setup = compute_get_ready_setup(&song, None, &configured, None);
        assert_eq!(setup.slots.len(), 2);
        assert_eq!(setup.slots[0].mic_number, 1);
        assert_eq!(setup.slots[0].singer, None);
        assert_eq!(setup.slots[0].difficulty, Difficulty::Normal);
        assert_eq!(setup.slots[1].mic_number, 3);
        assert_eq!(setup.slots[1].singer, None);
        assert_eq!(setup.slots[1].difficulty, Difficulty::Normal);

        // A mic added since the stored setup is not returned
        let stored = vec![GetReadySlot {
            mic_number: 1,
            part_index: 0,
            singer: Some("Ana".to_string()),
            difficulty: Difficulty::Hard,
        }];
        // Configured now has mic 1 and newly added mic 4
        let configured_with_added = vec![(1, true), (4, true)];
        let setup_with_added =
            compute_get_ready_setup(&song, Some(&stored), &configured_with_added, None);
        assert_eq!(setup_with_added.slots.len(), 1);
        assert_eq!(setup_with_added.slots[0].mic_number, 1);
        assert!(setup_with_added.slots.iter().all(|s| s.mic_number != 4));
    }

    #[test]
    fn test_ac4_voice_labels_median_pitch() {
        let make_part_with_pitch = |pitch: i32| -> SongPart {
            SongPart {
                name: "Part".to_string(),
                is_name_from_file: false,
                lines: vec![Line {
                    notes: vec![Note {
                        note_type: NoteType::Regular,
                        start_beat: 0,
                        duration_beats: 4,
                        pitch,
                        lyric: "La".to_string(),
                        start_ms: 0.0,
                        duration_ms: 500.0,
                        end_ms: 500.0,
                    }],
                    start_beat: 0,
                    end_beat: 4,
                    start_ms: 0.0,
                    end_ms: 500.0,
                }],
            }
        };

        // Parts with median pitches 67 and 59 get higher/lower labels
        let parts_67_59 = vec![make_part_with_pitch(67), make_part_with_pitch(59)];
        let labels = compute_voice_labels(&parts_67_59);
        assert_eq!(
            labels,
            vec![Some(VoiceLabel::Higher), Some(VoiceLabel::Lower)]
        );

        // 62 and 60 get none (diff is 2, which is < 3)
        let parts_62_60 = vec![make_part_with_pitch(62), make_part_with_pitch(60)];
        let labels_close = compute_voice_labels(&parts_62_60);
        assert_eq!(labels_close, vec![None, None]);

        // 71 and 59 (12 apart) get none (diff is 12, in 10..=14)
        let parts_71_59 = vec![make_part_with_pitch(71), make_part_with_pitch(59)];
        let labels_octave = compute_voice_labels(&parts_71_59);
        assert_eq!(labels_octave, vec![None, None]);
    }

    #[test]
    fn test_ac5_key_preservation() {
        let song = Song {
            header: SongHeader::default(),
            parts: vec![SongPart {
                name: "Lead".to_string(),
                is_name_from_file: false,
                lines: vec![],
            }],
            total_duration_ms: 1000.0,
            min_pitch: 0,
            max_pitch: 0,
            is_duet: false,
            warnings: vec![],
        };

        // When last_key is -2, key must be -2 and last_key Some(-2)
        let setup = compute_get_ready_setup(&song, None, &[], Some(-2));
        assert_eq!(setup.key, -2);
        assert_eq!(setup.last_key, Some(-2));

        // When last_key is None, key defaults to 0 and last_key is None
        let setup_default = compute_get_ready_setup(&song, None, &[], None);
        assert_eq!(setup_default.key, 0);
        assert_eq!(setup_default.last_key, None);
    }
}
