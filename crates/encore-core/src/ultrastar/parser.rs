use super::model::*;
use std::path::Path;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ParseError {
    #[error("Missing required header: {0}")]
    MissingHeader(&'static str),
    #[error("Invalid number at line {line}: {raw} ({source})")]
    InvalidNumber {
        line: usize,
        raw: String,
        source: std::num::ParseFloatError,
    },
    #[error("Invalid integer at line {line}: {raw} ({source})")]
    InvalidInt {
        line: usize,
        raw: String,
        source: std::num::ParseIntError,
    },
    #[error("Malformed line at {0}: {1}")]
    MalformedLine(usize, String),
    #[error("Empty song content")]
    EmptyContent,
    #[error("I/O error: {0}")]
    Io(String),
}

fn parse_float_tolerant(s: &str) -> Result<f64, std::num::ParseFloatError> {
    let normalized = s.trim().replace(',', ".");
    normalized.parse::<f64>()
}

/// Decode bytes to string, trying UTF-8 first, then falling back to Windows-1252/ISO-8859-1
pub fn decode_song_bytes(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    // Fallback: Latin1 / Windows-1252 (1 byte per char)
    bytes.iter().map(|&b| b as char).collect()
}

fn parse_note_line_parts(remainder: &str) -> Option<(&str, &str, &str, &str)> {
    let s = remainder.trim_start_matches([' ', '\t']);
    let end1 = s.find([' ', '\t'])?;
    let start_str = &s[..end1];
    let rest1 = s[end1..].trim_start_matches([' ', '\t']);

    let end2 = rest1.find([' ', '\t'])?;
    let len_str = &rest1[..end2];
    let rest2 = rest1[end2..].trim_start_matches([' ', '\t']);

    let end3 = rest2.find([' ', '\t']).unwrap_or(rest2.len());
    let pitch_str = &rest2[..end3];

    // The separator between pitch and lyric is the single whitespace char right after pitch.
    // If there is another space right after that, it belongs to the lyric as a leading space.
    let lyric = if end3 < rest2.len() {
        let after_pitch = &rest2[end3..];
        if let Some(ch) = after_pitch.chars().next() {
            &after_pitch[ch.len_utf8()..]
        } else {
            ""
        }
    } else {
        ""
    };

    Some((start_str, len_str, pitch_str, lyric))
}

pub fn normalize_header_path(val: &str) -> String {
    val.trim().trim_matches('"').replace('\\', "/")
}

/// Primary UltraStar 1.x importer.
/// Reads the file from disk, decodes bytes, and parses into a format-agnostic `Song` with warnings.
pub fn import(path: impl AsRef<Path>) -> Result<(Song, Vec<String>), ParseError> {
    let path_ref = path.as_ref();
    let bytes = std::fs::read(path_ref).map_err(|e| ParseError::Io(e.to_string()))?;
    let content = decode_song_bytes(&bytes);
    parse_from_str(&content)
}

/// Backwards compatibility wrapper for parsing text directly.
pub fn parse_ultrastar_txt(content: &str) -> Result<Song, ParseError> {
    parse_from_str(content).map(|(song, _)| song)
}

/// Parse UltraStar .txt content implementing UltraStar 1.x spec with lenient legacy fallback.
pub fn parse_from_str(content: &str) -> Result<(Song, Vec<String>), ParseError> {
    // Strip UTF-8 BOM if present
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);

    let mut header = SongHeader::default();
    let mut bpm_changes = Vec::new();
    let mut raw_lines: Vec<(usize, Vec<Note>)> = Vec::new(); // (part_index, notes)
    let mut current_line_notes: Vec<Note> = Vec::new();
    let mut current_part_idx: usize = 0;
    // #RELATIVE:YES songs count each line's beats from the previous line break, per part.
    let mut relative_offset: [i64; 2] = [0, 0];
    let mut has_duet_markers = false;
    let mut warnings: Vec<String> = Vec::new();

    let mut min_pitch = i32::MAX;
    let mut max_pitch = i32::MIN;

    for (idx, original_line) in content.lines().enumerate() {
        let line_num = idx + 1;
        // Strip only carriage returns and newlines - DO NOT strip trailing spaces from note lines,
        // as UltraStar encodes word boundaries via trailing spaces on notes!
        let line_no_crlf = original_line.trim_end_matches(&['\r', '\n'][..]);
        let line = line_no_crlf.trim_start_matches([' ', '\t']);

        if line.is_empty() {
            continue;
        }

        if let Some(stripped) = line.strip_prefix('#') {
            if let Some((tag, val)) = stripped.split_once(':') {
                let tag = tag.trim().to_uppercase();
                let val = val.trim();

                match tag.as_str() {
                    "VERSION" => header.version = Some(val.to_string()),
                    "TITLE" => header.title = val.to_string(),
                    "ARTIST" => header.artist = val.to_string(),
                    "MP3" | "AUDIO" => header.mp3 = normalize_header_path(val),
                    "VOCALS" => header.vocals = Some(normalize_header_path(val)),
                    "INSTRUMENTAL" => header.instrumental = Some(normalize_header_path(val)),
                    "COVER" => header.cover = Some(normalize_header_path(val)),
                    "BACKGROUND" => header.background = Some(normalize_header_path(val)),
                    "VIDEO" => header.video = Some(normalize_header_path(val)),
                    "GENRE" => header.genre = Some(val.to_string()),
                    "LANGUAGE" => header.language = Some(val.to_string()),
                    "EDITION" => header.edition = Some(val.to_string()),
                    "CREATOR" => header.creator = Some(val.to_string()),
                    "DUETARTISTP1" | "P1" | "DUETSINGERP1" => {
                        header.p1_name = Some(val.to_string());
                        has_duet_markers = true;
                    }
                    "DUETARTISTP2" | "P2" | "DUETSINGERP2" => {
                        header.p2_name = Some(val.to_string());
                        has_duet_markers = true;
                    }
                    "DUETARTISTP3" | "P3" | "DUETSINGERP3" => {
                        header.p3_name = Some(val.to_string());
                        has_duet_markers = true;
                    }
                    "BPM" => {
                        let parts: Vec<&str> = val.split_whitespace().collect();
                        if parts.len() == 2 {
                            let beat: i64 =
                                parts[0].parse().map_err(|e| ParseError::InvalidInt {
                                    line: line_num,
                                    raw: parts[0].to_string(),
                                    source: e,
                                })?;
                            let bpm = parse_float_tolerant(parts[1]).map_err(|e| {
                                ParseError::InvalidNumber {
                                    line: line_num,
                                    raw: parts[1].to_string(),
                                    source: e,
                                }
                            })?;
                            bpm_changes.push(BpmChange { beat, bpm });
                        } else if let Ok(bpm) = parse_float_tolerant(val) {
                            header.bpm = bpm;
                        } else {
                            warnings.push(format!("Line {}: invalid BPM '{}'", line_num, val));
                        }
                    }
                    "GAP" => {
                        header.gap = parse_float_tolerant(val).unwrap_or(0.0);
                    }
                    "VIDEOGAP" => {
                        header.videogap = parse_float_tolerant(val).ok();
                    }
                    "YEAR" => {
                        header.year = val.parse().ok();
                    }
                    "START" => {
                        header.start = parse_float_tolerant(val).ok();
                    }
                    "END" => {
                        header.end = parse_float_tolerant(val).ok();
                    }
                    "PREVIEW" | "PREVIEWSTART" => {
                        header.preview = parse_float_tolerant(val).ok();
                    }
                    "MEDLEYSTARTBEAT" => {
                        header.medley_start_beat = val.parse().ok();
                    }
                    "MEDLEYENDBEAT" => {
                        header.medley_end_beat = val.parse().ok();
                    }
                    "RELATIVE" => {
                        header.relative = val.eq_ignore_ascii_case("YES")
                            || val == "1"
                            || val.eq_ignore_ascii_case("TRUE");
                    }
                    _ => {
                        warnings.push(format!(
                            "Unknown header tag '#{}' at line {}",
                            tag, line_num
                        ));
                    }
                }
            }
            continue;
        }

        // Check for Duet player switch markers: P1, P2, P3...
        let upper_line = line.to_uppercase();
        if upper_line == "P1" || upper_line == "P 1" {
            if !current_line_notes.is_empty() {
                raw_lines.push((current_part_idx, std::mem::take(&mut current_line_notes)));
            }
            current_part_idx = 0;
            has_duet_markers = true;
            continue;
        } else if upper_line == "P2" || upper_line == "P 2" {
            if !current_line_notes.is_empty() {
                raw_lines.push((current_part_idx, std::mem::take(&mut current_line_notes)));
            }
            current_part_idx = 1;
            has_duet_markers = true;
            continue;
        } else if upper_line == "P3" || upper_line == "P 3" {
            if !current_line_notes.is_empty() {
                raw_lines.push((current_part_idx, std::mem::take(&mut current_line_notes)));
            }
            current_part_idx = 2;
            has_duet_markers = true;
            continue;
        }

        let first_char = match line.chars().next() {
            Some(c) => c,
            None => continue,
        };

        match first_char {
            ':' | '*' | 'F' | 'f' | 'R' | 'r' | 'G' | 'g' => {
                let note_type = NoteType::from_char(first_char).unwrap();
                let remainder = &line[first_char.len_utf8()..];

                let (start_str, len_str, pitch_str, lyric_str) =
                    match parse_note_line_parts(remainder) {
                        Some(parts) => parts,
                        None => {
                            warnings.push(format!("Malformed note at line {}: {}", line_num, line));
                            continue;
                        }
                    };
                let lyric = lyric_str.to_string();

                let start_beat: i64 = match start_str.parse() {
                    Ok(b) => b,
                    Err(e) => {
                        warnings.push(format!("Invalid start beat at line {}: {}", line_num, e));
                        continue;
                    }
                };
                let duration_beats: u32 = match len_str.parse() {
                    Ok(d) => d,
                    Err(e) => {
                        warnings.push(format!("Invalid duration beat at line {}: {}", line_num, e));
                        continue;
                    }
                };
                let pitch: i32 = match pitch_str.parse() {
                    Ok(p) => p,
                    Err(e) => {
                        warnings.push(format!("Invalid pitch at line {}: {}", line_num, e));
                        continue;
                    }
                };

                if pitch < min_pitch {
                    min_pitch = pitch;
                }
                if pitch > max_pitch {
                    max_pitch = pitch;
                }

                let start_beat = if header.relative {
                    start_beat + relative_offset[current_part_idx.min(1)]
                } else {
                    start_beat
                };
                current_line_notes.push(Note {
                    note_type,
                    start_beat,
                    duration_beats,
                    pitch,
                    lyric,
                    start_ms: 0.0,
                    duration_ms: 0.0,
                    end_ms: 0.0,
                });
            }
            '-' => {
                if !current_line_notes.is_empty() {
                    raw_lines.push((current_part_idx, std::mem::take(&mut current_line_notes)));
                }
                if header.relative {
                    // "- a b": the next line starts b beats on (or a, when b is missing).
                    let mut nums = line[1..]
                        .split_whitespace()
                        .filter_map(|t| t.parse::<i64>().ok());
                    let first = nums.next();
                    let second = nums.next();
                    if let Some(shift) = second.or(first) {
                        relative_offset[current_part_idx.min(1)] += shift;
                    } else {
                        warnings.push(format!(
                            "Relative line break without beats at line {}: {}",
                            line_num, line
                        ));
                    }
                }
            }
            // SalmeStar-patch (se PATCHES.md): «B beat bpm» i notedelen er standard
            // UltraStar for tempobytte. I relativ modus er beat relativ til gjeldende linje.
            'B' | 'b' => {
                let mut parts = line[1..].split_whitespace();
                let beat = parts.next().and_then(|t| t.parse::<i64>().ok());
                let bpm = parts.next().and_then(|t| parse_float_tolerant(t).ok());
                match (beat, bpm) {
                    (Some(beat), Some(bpm)) if bpm > 0.0 => {
                        let beat = if header.relative {
                            beat + relative_offset[current_part_idx.min(1)]
                        } else {
                            beat
                        };
                        bpm_changes.push(BpmChange { beat, bpm });
                    }
                    _ => warnings.push(format!("Invalid BPM change at line {}: {}", line_num, line)),
                }
            }
            'E' | 'e' => {
                if !current_line_notes.is_empty() {
                    raw_lines.push((current_part_idx, std::mem::take(&mut current_line_notes)));
                }
                break;
            }
            _ => {
                warnings.push(format!("Unrecognized line {}: {}", line_num, line));
            }
        }
    }

    if !current_line_notes.is_empty() {
        raw_lines.push((current_part_idx, current_line_notes));
    }

    if header.version.is_none() {
        warnings.push("Missing #VERSION tag (legacy UltraStar format)".to_string());
    }

    header.bpm_changes = bpm_changes;

    if header.title.is_empty() {
        return Err(ParseError::MissingHeader("TITLE"));
    }
    if header.artist.is_empty() {
        return Err(ParseError::MissingHeader("ARTIST"));
    }
    if header.bpm <= 0.0 {
        header.bpm = 120.0;
        warnings.push("BPM was missing or invalid; defaulted to 120.0".to_string());
    }

    // Determine how many parts exist
    let max_part_idx = raw_lines.iter().map(|(p, _)| *p).max().unwrap_or(0);
    let part_count = if has_duet_markers {
        (max_part_idx + 1).max(2)
    } else {
        1
    };

    let mut part_lines: Vec<Vec<Line>> = vec![Vec::new(); part_count];
    let mut total_duration_ms = 0.0;

    for (part_idx, mut line_notes) in raw_lines {
        if line_notes.is_empty() {
            continue;
        }

        let line_start_beat = line_notes.first().map(|n| n.start_beat).unwrap_or(0);
        let line_end_beat = line_notes
            .last()
            .map(|n| n.start_beat + n.duration_beats as i64)
            .unwrap_or(0);

        for note in &mut line_notes {
            note.start_ms =
                calculate_beat_to_ms(note.start_beat, header.bpm, header.gap, &header.bpm_changes);
            let end_ms = calculate_beat_to_ms(
                note.start_beat + note.duration_beats as i64,
                header.bpm,
                header.gap,
                &header.bpm_changes,
            );
            note.end_ms = end_ms;
            note.duration_ms = (end_ms - note.start_ms).max(0.0);

            if note.end_ms > total_duration_ms {
                total_duration_ms = note.end_ms;
            }
        }

        let start_ms = line_notes.first().map(|n| n.start_ms).unwrap_or(0.0);
        let end_ms = line_notes.last().map(|n| n.end_ms).unwrap_or(0.0);

        let target_part = if part_idx < part_count { part_idx } else { 0 };
        part_lines[target_part].push(Line {
            notes: line_notes,
            start_beat: line_start_beat,
            end_beat: line_end_beat,
            start_ms,
            end_ms,
        });
    }

    if min_pitch == i32::MAX {
        min_pitch = 0;
        max_pitch = 0;
    }

    let mut parts = Vec::new();
    for (i, mut lines) in part_lines.into_iter().enumerate() {
        lines.sort_by(|a, b| {
            a.start_ms
                .partial_cmp(&b.start_ms)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let (name, is_name_from_file) = match i {
            0 => match header.p1_name.clone() {
                Some(n) => (n, true),
                None => (
                    if part_count > 1 {
                        "Part 1".to_string()
                    } else {
                        "Lead".to_string()
                    },
                    false,
                ),
            },
            1 => match header.p2_name.clone() {
                Some(n) => (n, true),
                None => ("Part 2".to_string(), false),
            },
            2 => match header.p3_name.clone() {
                Some(n) => (n, true),
                None => ("Part 3".to_string(), false),
            },
            n => (format!("Part {}", n + 1), false),
        };
        parts.push(SongPart {
            name,
            is_name_from_file,
            lines,
        });
    }

    let is_duet = parts.len() > 1;

    Ok((
        Song {
            header,
            parts,
            total_duration_ms,
            min_pitch,
            max_pitch,
            is_duet,
            warnings: warnings.clone(),
        },
        warnings,
    ))
}

// SalmeStar-patch (se PATCHES.md): tester for «B beat bpm» i notedelen.
#[cfg(test)]
mod b_line_tests {
    use super::*;

    fn note_ms(song: &Song, idx: usize) -> f64 {
        song.parts[0].lines.iter().flat_map(|l| l.notes.iter()).nth(idx).unwrap().start_ms
    }

    #[test]
    fn b_line_changes_tempo_from_that_beat() {
        // 120 BPM = 125 ms per beat. Fra beat 4 gjelder 60 BPM = 250 ms per beat.
        let txt = "#TITLE:T\n#ARTIST:A\n#MP3:a.ogg\n#BPM:120\n#GAP:0\n: 0 2 0 a\nB 4 60\n: 8 2 0 b\nE\n";
        let (song, warnings) = parse_from_str(txt).unwrap();
        assert!(!warnings.iter().any(|w| w.contains("Unrecognized")), "{warnings:?}");
        assert_eq!(song.header.bpm_changes.len(), 1);
        assert!((note_ms(&song, 0) - 0.0).abs() < 1e-9);
        assert!((note_ms(&song, 1) - 1500.0).abs() < 1e-9, "fikk {}", note_ms(&song, 1));
    }

    #[test]
    fn b_line_is_relative_in_relative_mode() {
        // Linjeskift «- 4 4» flytter neste linje 4 beats; «B 2 60» gjelder da fra absolutt beat 6.
        let txt = "#TITLE:T\n#ARTIST:A\n#MP3:a.ogg\n#BPM:120\n#GAP:0\n#RELATIVE:YES\n: 0 2 0 a\n- 4 4\nB 2 60\n: 4 2 0 b\nE\n";
        let (song, _) = parse_from_str(txt).unwrap();
        assert_eq!(song.header.bpm_changes[0].beat, 6);
        // Note b ligger på absolutt beat 8: 6×125 + 2×250 = 1250 ms.
        assert!((note_ms(&song, 1) - 1250.0).abs() < 1e-9, "fikk {}", note_ms(&song, 1));
    }

    #[test]
    fn invalid_b_line_gives_warning_not_error() {
        let txt = "#TITLE:T\n#ARTIST:A\n#MP3:a.ogg\n#BPM:120\n#GAP:0\n: 0 2 0 a\nB x\nE\n";
        let (song, warnings) = parse_from_str(txt).unwrap();
        assert!(song.header.bpm_changes.is_empty());
        assert!(warnings.iter().any(|w| w.contains("Invalid BPM change")));
    }
}
