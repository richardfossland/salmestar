use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub enum NoteType {
    /// Regular note ':'
    Regular,
    /// Golden note '*' - scores bonus points
    Golden,
    /// Freestyle note 'F' - no pitch check, can sing anything
    Freestyle,
    /// Rap note 'R'
    Rap,
    /// Golden rap note 'G'
    RapGolden,
}

impl NoteType {
    pub fn from_char(c: char) -> Option<Self> {
        match c {
            ':' => Some(Self::Regular),
            '*' => Some(Self::Golden),
            'F' | 'f' => Some(Self::Freestyle),
            'R' | 'r' => Some(Self::Rap),
            'G' | 'g' => Some(Self::RapGolden),
            _ => None,
        }
    }

    pub fn to_char(self) -> char {
        match self {
            Self::Regular => ':',
            Self::Golden => '*',
            Self::Freestyle => 'F',
            Self::Rap => 'R',
            Self::RapGolden => 'G',
        }
    }

    pub fn is_golden(self) -> bool {
        matches!(self, Self::Golden | Self::RapGolden)
    }

    pub fn is_freestyle(self) -> bool {
        matches!(self, Self::Freestyle)
    }

    pub fn is_rap(self) -> bool {
        matches!(self, Self::Rap | Self::RapGolden)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct Note {
    pub note_type: NoteType,
    #[specta(type = i32)]
    pub start_beat: i64,
    pub duration_beats: u32,
    pub pitch: i32,
    pub lyric: String,
    // Millisecond timing precomputed for fast rendering and lookup
    pub start_ms: f64,
    pub duration_ms: f64,
    pub end_ms: f64,
}

impl Note {
    pub fn contains_ms(&self, ms: f64) -> bool {
        ms >= self.start_ms && ms < self.end_ms
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct Line {
    pub notes: Vec<Note>,
    #[specta(type = i32)]
    pub start_beat: i64,
    #[specta(type = i32)]
    pub end_beat: i64,
    pub start_ms: f64,
    pub end_ms: f64,
}

impl Line {
    pub fn full_text(&self) -> String {
        self.notes.iter().map(|n| n.lyric.as_str()).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type, Default)]
pub struct SongPart {
    pub name: String,
    #[serde(default)]
    pub is_name_from_file: bool,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct BpmChange {
    #[specta(type = i32)]
    pub beat: i64,
    pub bpm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default, specta::Type)]
pub struct SongHeader {
    pub version: Option<String>,
    pub title: String,
    pub artist: String,
    pub mp3: String,
    pub vocals: Option<String>,
    pub instrumental: Option<String>,
    pub bpm: f64,
    pub gap: f64,
    pub cover: Option<String>,
    pub background: Option<String>,
    pub video: Option<String>,
    pub videogap: Option<f64>,
    pub genre: Option<String>,
    pub year: Option<u32>,
    pub language: Option<String>,
    pub edition: Option<String>,
    pub creator: Option<String>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub preview: Option<f64>,
    pub medley_start_beat: Option<i64>,
    pub medley_end_beat: Option<i64>,
    pub relative: bool,
    pub bpm_changes: Vec<BpmChange>,
    // Duet / Multi-player metadata (UltraStar format tags)
    pub p1_name: Option<String>,
    pub p2_name: Option<String>,
    pub p3_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct Song {
    pub header: SongHeader,
    pub parts: Vec<SongPart>,
    pub total_duration_ms: f64,
    pub min_pitch: i32,
    pub max_pitch: i32,
    pub is_duet: bool,
    pub warnings: Vec<String>,
}

impl Song {
    /// Convert beat into millisecond offset using GAP and BPM changes
    pub fn beat_to_ms(&self, beat: i64) -> f64 {
        calculate_beat_to_ms(
            beat,
            self.header.bpm,
            self.header.gap,
            &self.header.bpm_changes,
        )
    }

    /// Iterate over all lines across all parts
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.parts.iter().flat_map(|p| &p.lines)
    }

    /// Find the active note for a given playback millisecond and part index
    pub fn note_at_ms(&self, ms: f64, part_index: usize) -> Option<(&Line, &Note)> {
        if let Some(part) = self.parts.get(part_index) {
            for line in &part.lines {
                if ms >= line.start_ms && ms <= line.end_ms {
                    for note in &line.notes {
                        if note.contains_ms(ms) {
                            return Some((line, note));
                        }
                    }
                }
            }
        }
        None
    }
}

/// Helper function to convert beat into milliseconds taking tempo changes into account.
/// UltraStar beat formula: 1 beat = 60000 / (bpm * 4) ms
pub fn calculate_beat_to_ms(
    beat: i64,
    base_bpm: f64,
    gap_ms: f64,
    bpm_changes: &[BpmChange],
) -> f64 {
    if bpm_changes.is_empty() {
        let ms_per_beat = 15000.0 / base_bpm.max(0.001);
        return gap_ms + (beat as f64) * ms_per_beat;
    }

    let mut sorted_changes = bpm_changes.to_vec();
    sorted_changes.sort_by_key(|c| c.beat);

    let mut current_beat: i64 = 0;
    let mut current_ms = gap_ms;
    let mut current_bpm = base_bpm;

    for change in &sorted_changes {
        if change.beat > beat {
            break;
        }
        let beats_in_segment = change.beat - current_beat;
        let ms_per_beat = 15000.0 / current_bpm.max(0.001);
        current_ms += (beats_in_segment as f64) * ms_per_beat;
        current_beat = change.beat;
        current_bpm = change.bpm;
    }

    let remaining_beats = beat - current_beat;
    let ms_per_beat = 15000.0 / current_bpm.max(0.001);
    current_ms + (remaining_beats as f64) * ms_per_beat
}

#[cfg(test)]
mod json_tests {
    use super::*;

    #[test]
    fn note_times_come_back_from_json_unchanged() {
        // A song goes to the screen and back to the Sing session as JSON. Note times off by one
        // bit afterwards no longer matched the screen's own: those notes scored but never filled.
        // At 276.26 BPM, 86 of one song's 487 notes came back changed without exact parsing.
        let beat_ms = 60_000.0 / (276.26 * 4.0);
        for beat in 0..4000u32 {
            let ms = 21_840.0 + beat as f64 * beat_ms;
            let back: f64 = serde_json::from_str(&serde_json::to_string(&ms).unwrap()).unwrap();
            assert_eq!(
                back.to_bits(),
                ms.to_bits(),
                "beat {beat}: {ms} came back as {back}"
            );
        }
        let note = Note {
            note_type: NoteType::Golden,
            start_beat: 1935,
            duration_beats: 4,
            pitch: 26,
            lyric: "real ".to_string(),
            start_ms: 126904.07007891117,
            duration_ms: 217.18682,
            end_ms: 127121.25678708463,
        };
        let back: Note = serde_json::from_str(&serde_json::to_string(&note).unwrap()).unwrap();
        assert_eq!(back.start_ms.to_bits(), note.start_ms.to_bits());
    }
}
