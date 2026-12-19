use crate::ultrastar::Song;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum GapKind {
    Intro,
    Break,
    Outro,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct TimelineGap {
    pub kind: GapKind,
    pub start_ms: f64,
    pub end_ms: f64,
    pub landing_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct SingTimeline {
    pub gaps: Vec<TimelineGap>,
}

/// Computes the timeline of skippable gaps for a song.
/// A gap is any stretch strictly over 10 s (10,000 ms) where no part sings:
/// - Intro: from 0.0 to the first sung line start, landing 3 s before the next line.
/// - Break: between two sung stretches, landing 3 s before the next line.
/// - Outro: from the end of the last sung stretch to total_duration_ms, with no landing point.
pub fn compute_timeline(song: &Song) -> SingTimeline {
    let mut intervals: Vec<(f64, f64)> = Vec::new();
    for part in &song.parts {
        for line in &part.lines {
            if line.end_ms > line.start_ms {
                intervals.push((line.start_ms, line.end_ms));
            }
        }
    }

    if intervals.is_empty() {
        return SingTimeline { gaps: Vec::new() };
    }

    intervals.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    // Merge overlapping or adjacent intervals across all parts
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (start, end) in intervals {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        } else {
            merged.push((start, end));
        }
    }

    let mut gaps = Vec::new();

    // 1. Intro
    let first_start = merged[0].0;
    if first_start > 10000.0 {
        let landing = (first_start - 3000.0).max(0.0);
        gaps.push(TimelineGap {
            kind: GapKind::Intro,
            start_ms: 0.0,
            end_ms: first_start,
            landing_ms: Some(landing),
        });
    }

    // 2. Breaks
    for i in 0..merged.len().saturating_sub(1) {
        let break_start = merged[i].1;
        let next_start = merged[i + 1].0;
        let duration = next_start - break_start;
        if duration > 10000.0 {
            let landing = (next_start - 3000.0).max(break_start);
            gaps.push(TimelineGap {
                kind: GapKind::Break,
                start_ms: break_start,
                end_ms: next_start,
                landing_ms: Some(landing),
            });
        }
    }

    // 3. Outro
    let last_end = merged.last().unwrap().1;
    if song.total_duration_ms > last_end {
        let outro_duration = song.total_duration_ms - last_end;
        if outro_duration > 10000.0 {
            gaps.push(TimelineGap {
                kind: GapKind::Outro,
                start_ms: last_end,
                end_ms: song.total_duration_ms,
                landing_ms: None,
            });
        }
    }

    SingTimeline { gaps }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ultrastar::{Line, Note, NoteType, SongHeader, SongPart};

    fn make_test_line(start_ms: f64, duration_ms: f64) -> Line {
        Line {
            notes: vec![Note {
                note_type: NoteType::Regular,
                start_beat: 0,
                duration_beats: 4,
                pitch: 12,
                lyric: "test".to_string(),
                start_ms,
                duration_ms,
                end_ms: start_ms + duration_ms,
            }],
            start_beat: 0,
            end_beat: 4,
            start_ms,
            end_ms: start_ms + duration_ms,
        }
    }

    #[test]
    fn test_gaps_intro_break_outro_and_ignore_9s() {
        // Chart with 14 s intro, 15 s break, 9 s gap (ignored), 12 s outro
        // Line 1: 14,000 -> 18,000 (intro = 14 s)
        // Line 2: 33,000 -> 37,000 (break = 33,000 - 18,000 = 15 s)
        // Line 3: 46,000 -> 50,000 (gap = 46,000 - 37,000 = 9 s -> not listed)
        // Song duration: 62,000 (outro = 62,000 - 50,000 = 12 s)
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![
                make_test_line(14000.0, 4000.0),
                make_test_line(33000.0, 4000.0),
                make_test_line(46000.0, 4000.0),
            ],
        };

        let song = Song {
            header: SongHeader::default(),
            parts: vec![part],
            total_duration_ms: 62000.0,
            min_pitch: 12,
            max_pitch: 12,
            is_duet: false,
            warnings: Vec::new(),
        };

        let timeline = compute_timeline(&song);
        assert_eq!(timeline.gaps.len(), 3, "Must list exactly 3 gaps");

        // 1. Intro
        assert_eq!(timeline.gaps[0].kind, GapKind::Intro);
        assert_eq!(timeline.gaps[0].start_ms, 0.0);
        assert_eq!(timeline.gaps[0].end_ms, 14000.0);
        assert_eq!(timeline.gaps[0].landing_ms, Some(11000.0)); // 14,000 - 3,000

        // 2. Break
        assert_eq!(timeline.gaps[1].kind, GapKind::Break);
        assert_eq!(timeline.gaps[1].start_ms, 18000.0);
        assert_eq!(timeline.gaps[1].end_ms, 33000.0);
        assert_eq!(timeline.gaps[1].landing_ms, Some(30000.0)); // 33,000 - 3,000

        // 3. Outro
        assert_eq!(timeline.gaps[2].kind, GapKind::Outro);
        assert_eq!(timeline.gaps[2].start_ms, 50000.0);
        assert_eq!(timeline.gaps[2].end_ms, 62000.0);
        assert_eq!(timeline.gaps[2].landing_ms, None);
    }
}
