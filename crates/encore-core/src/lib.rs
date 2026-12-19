pub mod difficulty;
pub mod get_ready;
pub mod pitch;
pub mod scoring;
pub mod song_difficulty;
pub mod timeline;
pub mod ultarstar_format {
    pub use crate::ultrastar::*;
}
pub mod ultrastar;

pub use difficulty::Difficulty;
pub use get_ready::{
    compute_get_ready_setup, compute_part_median_pitch, compute_voice_labels, GetReadyPart,
    GetReadySetup, GetReadySlot, VoiceLabel,
};

pub use pitch::{
    match_pitch, midi_to_frequency, midi_to_note_name, ActiveNoteRef, GlitchInfo, PipelineConfig,
    PitchDetector, PitchPipeline, PitchResult, ProcessedPitchFrame,
};
pub use scoring::{LineEndResult, LineRating, RatingGrade, ScoreCalculator, ScoreStats};
pub use song_difficulty::song_difficulty;
pub use timeline::{compute_timeline, GapKind, SingTimeline, TimelineGap};
pub use ultrastar::{
    calculate_beat_to_ms, decode_song_bytes, import, parse_from_str, parse_ultrastar_txt,
    serialize_to_ultrastar_txt, Line, Note, NoteType, ParseError, Song, SongHeader, SongPart,
    SongWriter, SongWriterError,
};

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ULTRASTAR_SONG: &str = r#"#TITLE:Encore Anthem
#ARTIST:Rust Stars
#MP3:encore_anthem.mp3
#BPM:120.00
#GAP:1000
#COVER:cover.jpg
#VIDEO:video.mp4
#VIDEOGAP:0.5
#GENRE:Synthwave
#YEAR:2026
#LANGUAGE:English
: 0 4 60 Hel-
: 4 4 62 lo 
: 8 8 64 World
- 18
* 20 8 67 Shin-
: 28 8 65 ing
E
"#;

    #[test]
    fn test_parse_ultrastar_txt() {
        let song = parse_ultrastar_txt(SAMPLE_ULTRASTAR_SONG).expect("Failed to parse song");

        assert_eq!(song.header.title, "Encore Anthem");
        assert_eq!(song.header.artist, "Rust Stars");
        assert_eq!(song.header.bpm, 120.0);
        assert_eq!(song.header.gap, 1000.0);
        assert_eq!(song.header.cover, Some("cover.jpg".to_string()));
        assert_eq!(song.parts.len(), 1);
        assert_eq!(song.parts[0].lines.len(), 2);

        // Check line 1
        let line1 = &song.parts[0].lines[0];
        assert_eq!(line1.notes.len(), 3);
        assert_eq!(line1.notes[0].lyric, "Hel-");
        assert_eq!(line1.notes[0].pitch, 60);
        assert_eq!(line1.notes[0].start_beat, 0);
        assert_eq!(line1.notes[0].duration_beats, 4);

        // GAP is 1000ms. At BPM 120, 1 beat = 15000 / 120 = 125ms.
        // Beat 0 starts at 1000ms.
        // Beat 4 starts at 1000 + 4*125 = 1500ms.
        assert_eq!(line1.notes[0].start_ms, 1000.0);
        assert_eq!(line1.notes[0].end_ms, 1500.0);
        assert_eq!(line1.notes[0].duration_ms, 500.0);
        // Verify trailing space was preserved!
        assert_eq!(line1.notes[1].lyric, "lo ");

        // Check golden note in line 2
        let line2 = &song.parts[0].lines[1];
        assert_eq!(line2.notes.len(), 2);
        assert_eq!(line2.notes[0].note_type, NoteType::Golden);
        assert_eq!(line2.notes[0].lyric, "Shin-");
    }

    #[test]
    fn test_lyric_spaces_preservation() {
        let txt = r#"#TITLE:Space Test
#ARTIST:Test
#BPM:120
#GAP:0
: 0 4 60 Try 
: 4 4 62 to 
: 8 4 64 cool 
: 12 4 60 it 
: 16 4 60 girl
E
"#;
        let song = parse_ultrastar_txt(txt).unwrap();
        let lyrics: String = song.parts[0].lines[0]
            .notes
            .iter()
            .map(|n| n.lyric.as_str())
            .collect();
        assert_eq!(lyrics, "Try to cool it girl");
    }

    #[test]
    fn test_roundtrip_serialization() {
        let song = parse_ultrastar_txt(SAMPLE_ULTRASTAR_SONG).expect("Failed to parse");
        let serialized = serialize_to_ultrastar_txt(&song);
        let song_reparsed = parse_ultrastar_txt(&serialized).expect("Failed to reparsed");

        assert_eq!(song.header.title, song_reparsed.header.title);
        assert_eq!(song.header.artist, song_reparsed.header.artist);
        assert_eq!(song.parts.len(), song_reparsed.parts.len());
        assert_eq!(
            song.parts[0].lines.len(),
            song_reparsed.parts[0].lines.len()
        );
        assert_eq!(
            song.parts[0].lines[0].notes.len(),
            song_reparsed.parts[0].lines[0].notes.len()
        );
    }

    #[test]
    fn test_windows_header_path_normalization() {
        let windows_txt = r#"#TITLE:Windows Song
#ARTIST:PC Gamer
#MP3:Audio\Music\Song.mp3
#VOCALS:Stems\Vocals.wav
#COVER:Art\Cover.jpg
#VIDEO:Clips\Video.mp4
#BPM:120.00
#GAP:0
: 0 4 60 Hello
E
"#;
        let song = parse_ultrastar_txt(windows_txt).expect("Failed to parse windows song");
        assert_eq!(song.header.mp3, "Audio/Music/Song.mp3");
        assert_eq!(song.header.vocals, Some("Stems/Vocals.wav".to_string()));
        assert_eq!(song.header.cover, Some("Art/Cover.jpg".to_string()));
        assert_eq!(song.header.video, Some("Clips/Video.mp4".to_string()));
    }

    #[test]
    fn test_pitch_detection_sine_waves() {
        let sample_rate = 44100;
        let detector = PitchDetector::new(sample_rate);

        // Generate synthetic sine wave of 440 Hz (A4)
        let freq_a4 = 440.0f32;
        let n_samples = 2048;
        let buffer_a4: Vec<f32> = (0..n_samples)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                (2.0 * std::f32::consts::PI * freq_a4 * t).sin()
            })
            .collect();

        let result = detector
            .detect_pitch(&buffer_a4)
            .expect("Pitch detection should find A4");
        assert!(
            (result.frequency - 440.0).abs() < 2.0,
            "Frequency should be close to 440Hz, got {}",
            result.frequency
        );
        assert_eq!(result.semitone, 69, "A4 is MIDI 69");
        assert_eq!(result.note_name, "A4");
        assert!(result.clarity > 0.85);

        // Generate synthetic sine wave of 261.63 Hz (C4)
        let freq_c4 = 261.63f32;
        let buffer_c4: Vec<f32> = (0..n_samples)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                (2.0 * std::f32::consts::PI * freq_c4 * t).sin()
            })
            .collect();

        let result_c4 = detector
            .detect_pitch(&buffer_c4)
            .expect("Pitch detection should find C4");
        assert!(
            (result_c4.frequency - 261.63).abs() < 2.0,
            "Frequency should be close to 261.63Hz, got {}",
            result_c4.frequency
        );
        assert_eq!(result_c4.semitone, 60, "C4 is MIDI 60");
        assert_eq!(result_c4.note_name, "C4");

        // Test vocal-like signal with strong second harmonic (fundamental 220Hz + strong 440Hz overtone)
        let freq_fund = 220.0f32; // A3
        let buffer_harmonic: Vec<f32> = (0..n_samples)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                0.6 * (2.0 * std::f32::consts::PI * freq_fund * t).sin()
                    + 0.5 * (2.0 * std::f32::consts::PI * freq_fund * 2.0 * t).sin()
            })
            .collect();

        let result_harm = detector
            .detect_pitch(&buffer_harmonic)
            .expect("Should detect fundamental A3");
        assert!(
            (result_harm.frequency - 220.0).abs() < 3.0,
            "Should detect 220Hz fundamental, not 440Hz harmonic. Got {}",
            result_harm.frequency
        );
        assert_eq!(result_harm.semitone, 57, "A3 is MIDI 57");
        assert_eq!(result_harm.note_name, "A3");
    }

    #[test]
    fn test_pitch_matching_and_octave_tolerance() {
        // Direct match
        let (is_match, diff) = match_pitch(60, 60, false, 1);
        assert!(is_match);
        assert_eq!(diff, 0);

        // Tolerance within 1 semitone (Normal difficulty)
        let (is_match, _) = match_pitch(61, 60, false, 1);
        assert!(is_match);
        let (is_match, _) = match_pitch(59, 60, false, 1);
        assert!(is_match);
        let (is_match, _) = match_pitch(62, 60, false, 1);
        assert!(!is_match, "+2 st should not match with tolerance 1");

        // Hard difficulty (tolerance 0 = exact note only)
        let (is_match, _) = match_pitch(60, 60, false, 0);
        assert!(is_match, "Exact note should match with tolerance 0");
        let (is_match, _) = match_pitch(61, 60, false, 0);
        assert!(
            !is_match,
            "+1 st should NOT match with tolerance 0 (Hard mode)"
        );
        let (is_match, _) = match_pitch(59, 60, false, 0);
        assert!(
            !is_match,
            "-1 st should NOT match with tolerance 0 (Hard mode)"
        );

        // Easy difficulty (tolerance 2 = relaxed matching)
        let (is_match, _) = match_pitch(62, 60, false, 2);
        assert!(is_match, "+2 st matches with tolerance 2 (Easy mode)");
        let (is_match, _) = match_pitch(58, 60, false, 2);
        assert!(is_match, "-2 st matches with tolerance 2 (Easy mode)");
        let (is_match, _) = match_pitch(63, 60, false, 2);
        assert!(!is_match, "+3 st should NOT match with tolerance 2");

        // Non-match without octave tolerance
        let (is_match, _) = match_pitch(48, 60, false, 1);
        assert!(!is_match);

        // Match with octave tolerance (singing 1 octave lower: C3 vs C4)
        let (is_match, diff) = match_pitch(48, 60, true, 1);
        assert!(is_match, "Should match octave lower");
        assert_eq!(diff, 0);

        // Match with octave tolerance (singing 1 octave higher: C5 vs C4)
        let (is_match, diff) = match_pitch(72, 60, true, 1);
        assert!(is_match, "Should match octave higher");
        assert_eq!(diff, 0);

        // Octave tolerance with Hard difficulty (tolerance 0)
        let (is_match, diff) = match_pitch(48, 60, true, 0);
        assert!(
            is_match,
            "Octave lower should match exact note with tolerance 0"
        );
        assert_eq!(diff, 0);
        let (is_match, _) = match_pitch(49, 60, true, 0);
        assert!(
            !is_match,
            "Octave lower + 1st should NOT match with tolerance 0"
        );

        // Octave tolerance with Easy difficulty (tolerance 2)
        let (is_match, _) = match_pitch(50, 60, true, 2);
        assert!(is_match, "Octave lower + 2st should match with tolerance 2");
        let (is_match, _) = match_pitch(51, 60, true, 2);
        assert!(
            !is_match,
            "Octave lower + 3st should NOT match with tolerance 2"
        );
    }

    #[test]
    fn test_duet_parsing() {
        let duet_txt = r#"#TITLE:Duet Stars
#ARTIST:Alice & Bob
#DUETARTISTP1:Alice
#DUETARTISTP2:Bob
#BPM:120.0
#GAP:0
P1
: 0 4 60 Hello 
: 4 4 62 world
- 8
P2
: 10 4 64 Hi 
: 14 4 67 there
E
"#;
        let song = parse_ultrastar_txt(duet_txt).expect("Parse duet song");
        assert!(song.is_duet);
        assert_eq!(song.header.p1_name, Some("Alice".to_string()));
        assert_eq!(song.header.p2_name, Some("Bob".to_string()));
        assert_eq!(song.parts.len(), 2);
        assert_eq!(song.parts[0].name, "Alice");
        assert_eq!(song.parts[1].name, "Bob");
        assert_eq!(song.parts[0].lines.len(), 1);
        assert_eq!(song.parts[1].lines.len(), 1);
    }

    #[test]
    fn test_decode_song_bytes_iso8859() {
        // Encoded in ISO-8859-1 with German umlauts (Mädchen)
        let iso_bytes = [0x4d, 0xe4, 0x64, 0x63, 0x68, 0x65, 0x6e]; // M ä d c h e n
        let decoded = decode_song_bytes(&iso_bytes);
        assert_eq!(decoded, "Mädchen");
    }

    #[test]
    fn test_scoring_system() {
        let song = parse_ultrastar_txt(SAMPLE_ULTRASTAR_SONG).expect("Failed to parse");
        let mut scoring = ScoreCalculator::new(&song.parts[0]);

        // Total regular beats in part: line 1 has 4 + 4 + 8 = 16 beats. line 2 has 8 regular = 24 total regular beats.
        // Golden beats: line 2 has 8 beats.
        // Simulate singing each note in 10ms frames:
        for (l_idx, line) in song.parts[0].lines.iter().enumerate() {
            for (n_idx, note) in line.notes.iter().enumerate() {
                let active = ActiveNoteRef {
                    part_index: 0,
                    line_index: l_idx,
                    note_index: n_idx,
                    note_type: note.note_type,
                    start_ms: note.start_ms,
                    end_ms: note.end_ms,
                    duration_ms: note.duration_ms,
                    pitch: note.pitch,
                    lyric: note.lyric.clone(),
                };
                let mut t = note.start_ms;
                while t <= note.end_ms {
                    let frame = ProcessedPitchFrame {
                        mic_local_ms: t,
                        song_ms: t + 45.0,
                        is_voicing: true,
                        is_hit: true,
                        active_note: Some(active.clone()),
                        projected_pitch: note.pitch as f32,
                        display_pitch: note.pitch as f32,
                        smoothed_pitch: note.pitch as f32,
                        octave_offset: 48,
                        raw_midi: 60.0,
                        filtered_midi: 60.0,
                        clarity: 0.95,
                        rms: 0.05,
                        glitch: None,
                    };
                    scoring.process_frame(&frame);
                    t += 10.0;
                }
            }
        }

        scoring.settle_all();
        let stats = scoring.get_stats();
        assert_eq!(stats.score, 10000, "Perfect score should be 10,000");
        assert_eq!(stats.rating, RatingGrade::Superstar);
        assert_eq!(stats.accuracy, 100.0);
    }

    #[test]
    fn relative_songs_count_beats_from_each_line_break() {
        // The same two lines, written absolute and relative, must time identically.
        let absolute = "#TITLE:A\n#ARTIST:B\n#MP3:a.mp3\n#BPM:300\n#GAP:1000\n\
: 0 4 60 One\n: 4 4 62 two\n- 10\n: 12 4 64 three\n: 16 4 65 four\n- 22\n: 24 2 60 five\nE\n";
        let relative = "#TITLE:A\n#ARTIST:B\n#MP3:a.mp3\n#BPM:300\n#GAP:1000\n#RELATIVE:YES\n\
: 0 4 60 One\n: 4 4 62 two\n- 10 12\n: 0 4 64 three\n: 4 4 65 four\n- 10 12\n: 0 2 60 five\nE\n";
        let (a, _) = parse_from_str(absolute).expect("absolute");
        let (r, _) = parse_from_str(relative).expect("relative");
        let starts = |s: &Song| {
            s.parts[0]
                .lines
                .iter()
                .flat_map(|l| l.notes.iter().map(|n| n.start_ms))
                .collect::<Vec<_>>()
        };
        assert_eq!(starts(&a), starts(&r));
        assert_eq!(r.parts[0].lines.len(), 3);
        // Line 3 starts at beat 24: 1000 ms + 24 * 50 ms.
        assert!((r.parts[0].lines[2].notes[0].start_ms - 2200.0).abs() < 1e-6);
    }

    #[test]
    fn test_ultrastar_v1_import_and_warnings() {
        let v1_txt = r#"#VERSION:1.1.0
#TITLE:Modern Anthem
#ARTIST:Spec Hero
#AUDIO:track.ogg
#VOCALS:stems/vocals.ogg
#INSTRUMENTAL:stems/inst.ogg
#BPM:120.0
#GAP:500
#PREVIEW:15.5
#MEDLEYSTARTBEAT:10
#MEDLEYENDBEAT:50
: 0 4 60 Spec 
: 4 4 64 song
E
"#;
        let (song, warnings) = parse_from_str(v1_txt).expect("Parse UltraStar 1.1");
        assert_eq!(song.header.version, Some("1.1.0".to_string()));
        assert_eq!(song.header.instrumental, Some("stems/inst.ogg".to_string()));
        assert_eq!(song.header.preview, Some(15.5));
        assert_eq!(song.header.medley_start_beat, Some(10));
        assert_eq!(song.header.medley_end_beat, Some(50));
        assert!(
            warnings.is_empty(),
            "Official 1.x spec with no unknown tags should produce no warnings"
        );

        let legacy_txt = r#"#TITLE:Legacy Song
#ARTIST:Old Creator
#MP3:song.mp3
#BPM:120.0
#UNKNOWNTAG:ignore_me
: 0 4 60 Old 
E
"#;
        let (legacy_song, legacy_warnings) = parse_from_str(legacy_txt).expect("Parse legacy");
        assert!(legacy_warnings
            .iter()
            .any(|w| w.contains("Missing #VERSION tag")));
        assert!(legacy_warnings.iter().any(|w| w.contains("UNKNOWNTAG")));
        assert_eq!(legacy_song.parts.len(), 1);
    }
}
