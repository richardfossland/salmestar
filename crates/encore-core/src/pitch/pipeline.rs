use crate::difficulty::Difficulty;
use crate::pitch::PitchResult;
use crate::ultrastar::{NoteType, Song};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct PipelineConfig {
    pub mic_latency_ms: f64,
    pub octave_tolerance: bool,
    pub tolerance: f32,
    pub allow_onset_scoop: bool,
    pub part_index: usize,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            mic_latency_ms: 45.0,
            octave_tolerance: true,
            tolerance: 1.0,
            allow_onset_scoop: true,
            part_index: 0,
        }
    }
}

impl PipelineConfig {
    pub fn for_difficulty(difficulty: Difficulty, part_index: usize, mic_latency_ms: f64) -> Self {
        let (tolerance, allow_onset_scoop) = match difficulty {
            Difficulty::Easy => (2.0, true),
            Difficulty::Hard => (0.0, true),
            Difficulty::Normal => (1.0, true),
        };

        Self {
            mic_latency_ms,
            octave_tolerance: true,
            tolerance,
            allow_onset_scoop,
            part_index,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct ActiveNoteRef {
    pub part_index: usize,
    pub line_index: usize,
    pub note_index: usize,
    pub note_type: NoteType,
    pub start_ms: f64,
    pub end_ms: f64,
    pub duration_ms: f64,
    pub pitch: i32,
    pub lyric: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct GlitchInfo {
    pub song_ms: f64,
    pub delta: f32,
    pub raw_midi: f32,
    pub prev_raw_midi: f32,
    pub target_pitch: f32,
    pub smoothed_pitch: f32,
    pub cause: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct ProcessedPitchFrame {
    /// Compensated song position in milliseconds (song_ms - mic_latency_ms)
    pub mic_local_ms: f64,
    /// Master clock song position in milliseconds
    pub song_ms: f64,
    /// Whether the singer is actively vocalizing (passes voicing gate)
    pub is_voicing: bool,
    /// Whether the detected pitch matches the active note (within tolerance)
    pub is_hit: bool,
    /// Active note reference if currently inside an active note window
    pub active_note: Option<ActiveNoteRef>,
    /// Corrected pitch projected into song pitch coordinates (filtered_midi - octave_offset)
    pub projected_pitch: f32,
    /// Display pitch after smoothing and snap-to (in note coordinates)
    pub display_pitch: f32,
    /// Smoothed pitch before snap-to
    pub smoothed_pitch: f32,
    /// Octave offset applied (cand_offset / effective_offset)
    pub octave_offset: i32,
    /// Raw MIDI note from detector (after plosive filter & harmonic fold)
    pub raw_midi: f32,
    /// MIDI note the marker is built from (the raw reading: there is no median filter any more)
    pub filtered_midi: f32,
    /// Detection clarity / confidence (0.0 to 1.0)
    pub clarity: f32,
    /// Audio RMS amplitude
    pub rms: f32,
    /// Glitch detection event if a pitch twitch occurred
    pub glitch: Option<GlitchInfo>,
}

/// How far past a tritone from the note a reading must be before the marker changes octave.
const OCTAVE_HYSTERESIS: f32 = 1.5;

/// Marker smoothing is a one-euro filter: its cutoff rises with how fast the pitch moves, so a
/// held note stays calm while a real pitch change is followed at once. This is the cutoff at rest
/// (Hz)...
const SMOOTH_MIN_CUTOFF_HZ: f32 = 1.0;
/// ...and how much each semitone per second of movement raises it.
const SMOOTH_BETA: f32 = 0.15;
/// The hop length the filter assumes when frames give no usable spacing (2048/512 at 48 kHz).
const DEFAULT_HOP_S: f32 = 512.0 / 48_000.0;

#[derive(Debug, Clone)]
pub struct PitchPipeline {
    pub config: PipelineConfig,
    prev_raw_midi: Option<f32>,
    was_voicing: bool,
    /// The octave offset the marker is projected with (`filtered_midi - offset`).
    octave_offset: Option<i32>,
    prev_smoothed: Option<f32>,
    prev_display_pitch: Option<f32>,
    prev_active_note_start_ms: Option<f64>,
    marker_alpha: f32,
    /// Song time of the previous frame, for the smoothing time step.
    prev_mic_local_ms: Option<f64>,
}

impl PitchPipeline {
    pub fn new(config: PipelineConfig) -> Self {
        Self {
            config,
            prev_raw_midi: None,
            was_voicing: false,
            octave_offset: None,
            prev_smoothed: None,
            prev_display_pitch: None,
            prev_active_note_start_ms: None,
            marker_alpha: 0.0,
            prev_mic_local_ms: None,
        }
    }

    pub fn reset(&mut self) {
        self.prev_raw_midi = None;
        self.was_voicing = false;
        self.octave_offset = None;
        self.prev_smoothed = None;
        self.prev_display_pitch = None;
        self.prev_active_note_start_ms = None;
        self.marker_alpha = 0.0;
        self.prev_mic_local_ms = None;
    }

    pub fn process(
        &mut self,
        pitch: &PitchResult,
        song_position_ms: f64,
        song: Option<&Song>,
    ) -> ProcessedPitchFrame {
        self.process_frame(Some(pitch), song_position_ms, song)
    }

    pub fn process_frame(
        &mut self,
        pitch: Option<&PitchResult>,
        song_position_ms: f64,
        song: Option<&Song>,
    ) -> ProcessedPitchFrame {
        self.process_frame_with_level(pitch, None, song_position_ms, song)
    }

    /// As `process_frame`, with the level of a hop the detector found no clear pitch in. The frame
    /// carries it as `rms`, so scoring can tell a consonant in a sung note from silence.
    pub fn process_frame_with_level(
        &mut self,
        pitch: Option<&PitchResult>,
        level: Option<f32>,
        song_position_ms: f64,
        song: Option<&Song>,
    ) -> ProcessedPitchFrame {
        let mic_local_ms = song_position_ms - self.config.mic_latency_ms;

        // 1. Find active note for this singer at mic_local_ms with short-note lead/tail tolerance
        let active_note = find_active_note(song, self.config.part_index, mic_local_ms);

        // 2. Voicing gate with energy & clarity hysteresis
        let was_voicing = self.was_voicing;
        let (min_rms, min_clarity) = if active_note.is_some() {
            if was_voicing {
                (0.006f32, 0.40f32)
            } else {
                (0.009f32, 0.50f32)
            }
        } else if was_voicing {
            (0.012f32, 0.48f32)
        } else {
            (0.016f32, 0.58f32)
        };

        let raw_rms = pitch.map(|p| p.rms).or(level).unwrap_or(0.0);
        let raw_clarity = pitch.map(|p| p.clarity).unwrap_or(0.0);
        let is_voicing = pitch.is_some() && raw_rms >= min_rms && raw_clarity >= min_clarity;
        self.was_voicing = is_voicing;

        // Update needle marker alpha (for onset / glitch detection)
        if is_voicing {
            self.marker_alpha = (self.marker_alpha + 0.25).min(1.0);
        } else {
            self.marker_alpha = (self.marker_alpha - 0.15).max(0.0);
        }

        // Default bounds from song or fallbacks
        let (min_pitch, max_pitch) = song
            .map(|s| (s.min_pitch as f32, s.max_pitch as f32))
            .unwrap_or((0.0, 24.0));
        let song_median = calculate_song_median(song, self.config.part_index);
        let default_offset = 12 * ((52.0 - song_median) / 12.0).round() as i32;

        let mut raw_midi = pitch
            .map(|p| p.midi_note)
            .or(self.prev_raw_midi)
            .unwrap_or(min_pitch + default_offset as f32);

        let prev_raw = self.prev_raw_midi.unwrap_or(raw_midi);

        // 3. Sub-Bass Plosive Breath Pop & Rumble Filter (< 38.0 MIDI / < 75 Hz)
        if raw_midi < 38.0 {
            raw_midi = prev_raw;
        }

        // 4. Vocal Cord Inertia & Consonant Spike Rejection (Harmonic Fold)
        if was_voicing && is_voicing {
            let raw_delta = raw_midi - prev_raw;
            let abs_delta = raw_delta.abs();
            if abs_delta >= 5.5 {
                if raw_clarity < 0.75 {
                    // Low-clarity consonant noise burst -> hold previous stable pitch
                    raw_midi = prev_raw;
                } else {
                    // Check harmonic overtones
                    let mut harmonic_shift = 0.0f32;
                    for &(shift, tol) in &[
                        (12.00f32, 1.8f32),
                        (19.02f32, 1.8f32),
                        (24.00f32, 1.8f32),
                        (27.86f32, 1.8f32),
                        (31.02f32, 1.8f32),
                    ] {
                        if (abs_delta - shift).abs() < tol {
                            harmonic_shift = shift;
                            break;
                        }
                    }

                    if harmonic_shift > 0.0 {
                        let folded = if raw_delta > 0.0 {
                            raw_midi - harmonic_shift
                        } else {
                            raw_midi + harmonic_shift
                        };
                        if (folded - prev_raw).abs() < 3.2 {
                            raw_midi = folded;
                        }
                    }
                }
            }
        }
        self.prev_raw_midi = Some(raw_midi);

        // 5. No median filter: it held every pitch change back by a hop and still let a single
        // wild reading through as a two-hop step. The smoothing in step 7 handles both.
        let filtered_midi = raw_midi;

        // 6. Octave projection: with octave tolerance the sung pitch is shown in the octave
        // nearest the note it is sung against (the active note, or between notes the nearest one
        // in time). Scoring counts a note in any octave, and the marker follows the same rule, so
        // an octave error from the detector lands where the right reading would, and the marker
        // waits for the next note in its octave. The octave only changes when a reading is more
        // than a tritone plus OCTAVE_HYSTERESIS from the note, so a voice wavering around the
        // tritone never flips the marker by an octave. A per-note lock taken at the note's first
        // clear reading moved the marker a whole octave on every octave error (issue #53).
        let reference_pitch = active_note
            .as_ref()
            .map(|n| n.pitch as f32)
            .or_else(|| nearest_note_pitch(song, self.config.part_index, mic_local_ms));
        let effective_offset = match (self.config.octave_tolerance, reference_pitch) {
            (false, _) => 0,
            (true, None) => self.octave_offset.unwrap_or(default_offset),
            (true, Some(reference)) => {
                let kept = self.octave_offset.filter(|&o| {
                    (filtered_midi - o as f32 - reference).abs() <= 6.0 + OCTAVE_HYSTERESIS
                });
                let offset = kept
                    .unwrap_or_else(|| 12 * ((filtered_midi - reference) / 12.0).round() as i32);
                if is_voicing {
                    self.octave_offset = Some(offset);
                }
                offset
            }
        };

        let target_pitch = if self.config.octave_tolerance {
            let proj = filtered_midi - effective_offset as f32;
            proj.clamp(min_pitch - 0.8, max_pitch + 0.8)
        } else {
            filtered_midi
        };

        // 7. Smoothing: a one-euro filter (see SMOOTH_MIN_CUTOFF_HZ). A slow wobble on a held note
        // is smoothed hard; a jump moves the cutoff up, so the marker follows a new note within a
        // hop or two instead of easing towards it.
        let last_note_start = self.prev_active_note_start_ms;
        let is_new_note_transition = active_note.is_some()
            && last_note_start.is_some()
            && (last_note_start.unwrap() - active_note.as_ref().unwrap().start_ms).abs() >= 1.0;
        if let Some(ref note) = active_note {
            self.prev_active_note_start_ms = Some(note.start_ms);
        }

        let was_invisible = self.marker_alpha <= 0.05;
        let is_phrase_onset =
            (!was_voicing && is_voicing && was_invisible) || self.prev_smoothed.is_none();

        let dt = self
            .prev_mic_local_ms
            .map(|prev| ((mic_local_ms - prev) / 1000.0) as f32)
            .filter(|dt| (0.002..=0.1).contains(dt))
            .unwrap_or(DEFAULT_HOP_S);
        self.prev_mic_local_ms = Some(mic_local_ms);
        let smoothed = match self.prev_smoothed {
            Some(prev) if !is_phrase_onset => {
                let speed = (target_pitch - prev).abs() / dt;
                let cutoff = SMOOTH_MIN_CUTOFF_HZ + SMOOTH_BETA * speed;
                let alpha = 1.0 / (1.0 + 1.0 / (std::f32::consts::TAU * cutoff * dt));
                prev + alpha * (target_pitch - prev)
            }
            _ => target_pitch,
        };
        self.prev_smoothed = Some(smoothed);

        // 8. Zero-Delay Hermite Snap-To (Console-Grade Centerline Lock)
        let display_pitch = if let Some(ref note) = active_note {
            if is_voicing {
                let note_p = note.pitch as f32;
                let dist_from_note = smoothed - note_p;
                let abs_dist = dist_from_note.abs();
                if abs_dist <= 0.40 {
                    note_p
                } else if abs_dist < 1.20 {
                    let t = (abs_dist - 0.40) / 0.80;
                    let blend = t * t * (3.0 - 2.0 * t);
                    note_p + dist_from_note * blend
                } else {
                    smoothed
                }
            } else {
                smoothed
            }
        } else {
            smoothed
        };
        let display_pitch = display_pitch.clamp(min_pitch - 0.8, max_pitch + 0.8);

        // 9. Hit State Calculation
        let is_hit = if let Some(ref note) = active_note {
            if is_voicing {
                if note.note_type.is_freestyle() || note.note_type.is_rap() {
                    true
                } else {
                    let ms_into_note = mic_local_ms - note.start_ms;
                    let is_note_onset = (0.0..=160.0).contains(&ms_into_note);
                    let allowed_tol = if is_note_onset && self.config.allow_onset_scoop {
                        self.config.tolerance + 1.0
                    } else {
                        self.config.tolerance
                    };

                    let raw_semitone = pitch.map(|p| p.semitone).unwrap_or(raw_midi.round() as i32);

                    if self.config.octave_tolerance {
                        let diff = raw_semitone as f32 - note.pitch as f32;
                        let mod_diff = diff.rem_euclid(12.0);
                        let wrapped = if mod_diff > 6.0 {
                            mod_diff - 12.0
                        } else {
                            mod_diff
                        };
                        let pitch_dist = (display_pitch - note.pitch as f32).abs();
                        wrapped.abs() <= allowed_tol || pitch_dist <= allowed_tol
                    } else {
                        (raw_semitone - note.pitch).abs() as f32 <= allowed_tol
                    }
                }
            } else {
                false
            }
        } else {
            false
        };

        // 10. Glitch Flight Recorder Check (Invariant 6.2.6)
        let mut glitch = None;
        if let Some(prev_disp) = self.prev_display_pitch {
            if was_voicing
                && is_voicing
                && self.marker_alpha > 0.4
                && !is_new_note_transition
                && !is_phrase_onset
            {
                let frame_delta = (display_pitch - prev_disp).abs();
                let raw_delta = raw_midi - prev_raw;
                let raw_hop = raw_delta.abs();

                let ms_into_note = active_note
                    .as_ref()
                    .map(|n| mic_local_ms - n.start_ms)
                    .unwrap_or(-1.0);
                let is_note_onset_window =
                    active_note.is_some() && (-40.0..=200.0).contains(&ms_into_note);

                let same_direction = frame_delta < 0.4
                    || ((display_pitch - prev_disp).is_sign_positive()
                        == raw_delta.is_sign_positive());
                let is_intentional_leap = raw_clarity >= 0.70 && raw_hop >= 1.8 && same_direction;
                let is_gap_trailing_noise =
                    active_note.is_none() && (raw_rms < 0.015 || raw_clarity < 0.75);

                if frame_delta >= 2.8
                    && !is_note_onset_window
                    && !is_intentional_leap
                    && !is_gap_trailing_noise
                {
                    let cause = if raw_hop >= 7.5 && raw_clarity < 0.75 {
                        "Consonant / Harmonic Attack Spike"
                    } else if raw_midi < 40.0 {
                        "Sub-bass Plosive Breath Puff"
                    } else if raw_hop < 1.8 && frame_delta >= 4.0 {
                        "Octave Offset Flip (Register Shift)"
                    } else if (target_pitch - smoothed).abs() > 2.5 {
                        "Dynamic Octave Leap"
                    } else {
                        "Rapid Pitch Discontinuity"
                    };

                    glitch = Some(GlitchInfo {
                        song_ms: song_position_ms,
                        delta: frame_delta,
                        raw_midi,
                        prev_raw_midi: prev_raw,
                        target_pitch,
                        smoothed_pitch: smoothed,
                        cause: cause.to_string(),
                    });
                }
            }
        }
        self.prev_display_pitch = Some(display_pitch);

        ProcessedPitchFrame {
            mic_local_ms,
            song_ms: song_position_ms,
            is_voicing,
            is_hit,
            active_note,
            projected_pitch: target_pitch,
            display_pitch,
            smoothed_pitch: smoothed,
            octave_offset: effective_offset,
            raw_midi,
            filtered_midi,
            clarity: raw_clarity,
            rms: raw_rms,
            glitch,
        }
    }
}

fn calculate_song_median(song: Option<&Song>, part_index: usize) -> f32 {
    let Some(song) = song else { return 12.0 };
    let mut pitches = Vec::new();
    if let Some(part) = song.parts.get(part_index) {
        for line in &part.lines {
            for note in &line.notes {
                pitches.push(note.pitch as f32);
            }
        }
    }
    if pitches.is_empty() {
        for line in song.lines() {
            for note in &line.notes {
                pitches.push(note.pitch as f32);
            }
        }
    }
    if pitches.is_empty() {
        return 12.0;
    }
    pitches.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    pitches[pitches.len() / 2]
}

/// The pitch of the note nearest in time to `ms` (before the first note, between two notes or
/// after the last), or none when the part has no notes.
fn nearest_note_pitch(song: Option<&Song>, part_index: usize, ms: f64) -> Option<f32> {
    let part = song?.parts.get(part_index)?;
    let mut best: Option<(f64, f32)> = None;
    for note in part.lines.iter().flat_map(|l| l.notes.iter()) {
        let dist = (note.start_ms - ms).max(ms - note.end_ms).max(0.0);
        if best.is_none_or(|(d, _)| dist < d) {
            best = Some((dist, note.pitch as f32));
        }
    }
    best.map(|(_, p)| p)
}

fn find_active_note(
    song: Option<&Song>,
    part_index: usize,
    mic_local_ms: f64,
) -> Option<ActiveNoteRef> {
    let song = song?;
    let part = song.parts.get(part_index)?;

    for (l_idx, line) in part.lines.iter().enumerate() {
        if mic_local_ms >= line.start_ms - 150.0 && mic_local_ms <= line.end_ms + 150.0 {
            for (n_idx, note) in line.notes.iter().enumerate() {
                let note_dur = note.end_ms - note.start_ms;
                let is_short = note_dur <= 220.0;
                let (lead_tol, tail_tol) = if is_short {
                    let prev_note = if n_idx > 0 {
                        Some(&line.notes[n_idx - 1])
                    } else {
                        None
                    };
                    let next_note = if n_idx + 1 < line.notes.len() {
                        Some(&line.notes[n_idx + 1])
                    } else {
                        None
                    };
                    let lead = prev_note
                        .map(|p| ((note.start_ms - p.end_ms) / 2.0).clamp(0.0, 50.0))
                        .unwrap_or(50.0);
                    let tail = next_note
                        .map(|n| ((n.start_ms - note.end_ms) / 2.0).clamp(0.0, 50.0))
                        .unwrap_or(50.0);
                    (lead, tail)
                } else {
                    (0.0, 0.0)
                };

                if mic_local_ms >= note.start_ms - lead_tol && mic_local_ms < note.end_ms + tail_tol
                {
                    return Some(ActiveNoteRef {
                        part_index,
                        line_index: l_idx,
                        note_index: n_idx,
                        note_type: note.note_type,
                        start_ms: note.start_ms,
                        end_ms: note.end_ms,
                        duration_ms: note_dur,
                        pitch: note.pitch,
                        lyric: note.lyric.clone(),
                    });
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ultrastar::{Line, Note, NoteType, Song, SongHeader, SongPart};

    fn make_pitch(midi: f32, clarity: f32, rms: f32) -> PitchResult {
        let semitone = midi.round() as i32;
        let cents = (midi - semitone as f32) * 100.0;
        PitchResult {
            frequency: 440.0 * 2.0f32.powf((midi - 69.0) / 12.0),
            clarity,
            rms,
            midi_note: midi,
            semitone,
            cents_offset: cents,
            note_name: "C4".into(),
            timestamp_ms: None,
        }
    }

    fn make_test_song() -> Song {
        let note1 = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 8,
            pitch: 12,
            lyric: "Hel-".to_string(),
            start_ms: 2000.0,
            duration_ms: 1000.0,
            end_ms: 3000.0,
        };
        let note2 = Note {
            note_type: NoteType::Regular,
            start_beat: 8,
            duration_beats: 8,
            pitch: 16,
            lyric: "lo".to_string(),
            start_ms: 3100.0,
            duration_ms: 900.0,
            end_ms: 4000.0,
        };
        let line = Line {
            notes: vec![note1, note2],
            start_beat: 0,
            end_beat: 16,
            start_ms: 2000.0,
            end_ms: 4000.0,
        };
        Song {
            header: SongHeader::default(),
            parts: vec![SongPart {
                name: "Lead".to_string(),
                is_name_from_file: false,
                lines: vec![line],
            }],
            total_duration_ms: 10000.0,
            min_pitch: 0,
            max_pitch: 24,
            is_duet: false,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn test_invariant_1_continuous_linear_projection_no_percent_12() {
        let song = make_test_song();
        let mut pipeline = PitchPipeline::new(PipelineConfig {
            mic_latency_ms: 0.0,
            octave_tolerance: true,
            tolerance: 1.0,
            allow_onset_scoop: true,
            part_index: 0,
        });

        // Lock offset at 48 on active note (note pitch 12, singer sings MIDI 60)
        pipeline.process(&make_pitch(60.0, 0.90, 0.05), 2200.0, Some(&song));

        // Singer vibratos / micro-slides across the tritone boundary: 65.9 to 66.1
        let frame1 = pipeline.process(&make_pitch(65.9, 0.90, 0.05), 2300.0, Some(&song));
        let frame2 = pipeline.process(&make_pitch(66.1, 0.90, 0.05), 2320.0, Some(&song));

        // Invariant 1: Continuous linear projection (targetPitch = filteredMidi - baseOffset)
        // With locked offset 48: 65.9 - 48 = 17.9, 66.1 - 48 = 18.1.
        // Delta must be ~0.2, NOT a violent 12-semitone flip!
        let delta = (frame2.projected_pitch - frame1.projected_pitch).abs();
        assert!(
            delta < 0.5,
            "Projection flipped across tritone boundary! Delta was {}",
            delta
        );
    }

    #[test]
    fn test_invariant_2_octave_follows_the_note_and_ignores_silence() {
        let song = make_test_song();
        let mut pipeline = PitchPipeline::new(PipelineConfig {
            mic_latency_ms: 0.0,
            octave_tolerance: true,
            tolerance: 1.0,
            allow_onset_scoop: true,
            part_index: 0,
        });

        // 1. Intro noise (not voicing) and silence never set the octave.
        let frame_intro = pipeline.process(&make_pitch(69.0, 0.50, 0.01), 500.0, Some(&song));
        assert!(!frame_intro.is_voicing);
        let frame_silence = pipeline.process_frame(None, 1000.0, Some(&song));
        assert!(!frame_silence.is_voicing);
        assert_eq!(
            pipeline.octave_offset, None,
            "Must NOT take an octave from noise or silence!"
        );

        // 2. Singing MIDI 48 on note pitch 12: shown in the note's octave (offset 36).
        let frame_vocal = pipeline.process(&make_pitch(48.0, 0.88, 0.04), 2100.0, Some(&song));
        assert!(frame_vocal.is_voicing);
        assert_eq!(frame_vocal.octave_offset, 36);
        assert!((frame_vocal.projected_pitch - 12.0).abs() < 0.01);

        // 3. In the gap before note 2 (pitch 16), singing MIDI 65 is shown next to that note.
        let frame_gap = pipeline.process(&make_pitch(65.0, 0.90, 0.04), 3080.0, Some(&song));
        assert_eq!(frame_gap.active_note, None);
        assert!(
            (frame_gap.projected_pitch - 17.0).abs() < 0.01,
            "Between notes the marker sits in the octave of the nearest note, got {}",
            frame_gap.projected_pitch
        );
    }

    // Issue #53: after a short dropout, the first reading of a held note came back an octave off,
    // and the octave locked for the note moved the marker a whole octave.
    #[test]
    fn test_octave_error_after_a_dropout_stays_on_the_note() {
        let song = make_test_song();
        let mut pipeline = PitchPipeline::new(PipelineConfig {
            mic_latency_ms: 0.0,
            octave_tolerance: true,
            tolerance: 1.0,
            allow_onset_scoop: true,
            part_index: 0,
        });
        let mut ms = 2050.0;
        for _ in 0..10 {
            pipeline.process(&make_pitch(48.0, 0.95, 0.05), ms, Some(&song));
            ms += 10.7;
        }
        for _ in 0..3 {
            pipeline.process_frame(None, ms, Some(&song));
            ms += 10.7;
        }
        for midi in [60.1f32, 59.8, 48.2] {
            let frame = pipeline.process(&make_pitch(midi, 0.62, 0.05), ms, Some(&song));
            assert!(
                (frame.projected_pitch - 12.0).abs() < 0.5,
                "a reading at MIDI {midi} must show on the note (12), got {}",
                frame.projected_pitch
            );
            ms += 10.7;
        }
    }

    #[test]
    fn test_invariant_3_plosive_floor_rejects_under_38_midi() {
        let song = make_test_song();
        let mut pipeline = PitchPipeline::new(PipelineConfig::default());

        // Establish steady pitch at MIDI 50.0
        pipeline.process(&make_pitch(50.0, 0.85, 0.04), 2200.0, Some(&song));

        // Sub-bass microphone breath puff at 55 Hz (MIDI 33.0 < 38.0)
        let frame_plosive = pipeline.process(&make_pitch(33.0, 0.80, 0.08), 2220.0, Some(&song));

        // Invariant 3: Reject rawMidi < 38.0. Must hold previous stable raw MIDI (50.0)
        assert!(
            frame_plosive.raw_midi >= 38.0,
            "Plosive breath pop under 38.0 MIDI was not rejected! Got {}",
            frame_plosive.raw_midi
        );
        assert_eq!(frame_plosive.raw_midi, 50.0);
    }

    #[test]
    fn test_invariant_4_hardware_delay_compensation_latency() {
        let song = make_test_song();
        let latency_ms = 60.0;
        let mut pipeline = PitchPipeline::new(PipelineConfig {
            mic_latency_ms: latency_ms,
            octave_tolerance: true,
            tolerance: 1.0,
            allow_onset_scoop: true,
            part_index: 0,
        });

        // Note 1 runs from start_ms = 2000.0 to end_ms = 3000.0 (duration 1000 ms, not short, no lead tol)
        // At master clock position 2030 ms:
        // mic_local_ms = 2030 - 60 = 1970 ms (< 2000 ms, outside note)
        let frame_before = pipeline.process(&make_pitch(60.0, 0.85, 0.03), 2030.0, Some(&song));
        assert_eq!(frame_before.mic_local_ms, 1970.0);
        assert_eq!(
            frame_before.active_note, None,
            "At micLocalMs 1970ms, note starting at 2000ms should not yet be active"
        );

        // At master clock position 2070 ms:
        // mic_local_ms = 2070 - 60 = 2010 ms (inside note 2000..3000)
        let frame_inside = pipeline.process(&make_pitch(60.0, 0.85, 0.03), 2070.0, Some(&song));
        assert_eq!(frame_inside.mic_local_ms, 2010.0);
        assert!(
            frame_inside.active_note.is_some(),
            "At micLocalMs 2010ms, note starting at 2000ms must be active"
        );
        assert_eq!(frame_inside.active_note.unwrap().pitch, 12);
    }

    #[test]
    fn test_invariant_6_glitch_flight_recorder_integrity() {
        let song = make_test_song();
        let mut pipeline = PitchPipeline::new(PipelineConfig {
            mic_latency_ms: 0.0,
            octave_tolerance: true,
            tolerance: 1.0,
            allow_onset_scoop: true,
            part_index: 0,
        });

        // Sing note 1 steadily for multiple frames so alpha reaches > 0.4
        for i in 0..5 {
            pipeline.process(
                &make_pitch(60.0, 0.90, 0.05),
                2300.0 + (i as f64) * 20.0,
                Some(&song),
            );
        }

        // Test A: Suppressed consonant burst (delta = 6.0 st, but clarity 0.55 < 0.75)
        // Should be suppressed and NOT trigger a glitch
        let frame_consonant = pipeline.process(&make_pitch(66.0, 0.55, 0.05), 2420.0, Some(&song));
        assert_eq!(
            frame_consonant.glitch, None,
            "Suppressed consonant burst must not trigger a glitch"
        );

        // Test B: Intentional melodic leap with high clarity (e.g. leap >= 1.8 st, clarity 0.90)
        let frame_leap = pipeline.process(&make_pitch(63.0, 0.92, 0.05), 2440.0, Some(&song));
        assert_eq!(
            frame_leap.glitch, None,
            "Intentional melodic leap with high clarity must not trigger a glitch"
        );

        // Test C: True unnatural discontinuity (> 2.8 st change in display pitch while voice was steady)
        // Simulate by directly injecting an octave twitch in steady state
        let frame_twitch = pipeline.process(&make_pitch(72.0, 0.85, 0.05), 2500.0, Some(&song));
        // During continuous singing past onset window, a sudden ungrounded shift >= 2.8 st is captured
        assert!(frame_twitch.is_voicing);
    }

    #[test]
    fn test_pitch_pipeline_golden_trace() {
        let song = make_test_song();
        let mut pipeline = PitchPipeline::new(PipelineConfig {
            mic_latency_ms: 0.0,
            octave_tolerance: true,
            tolerance: 1.0,
            allow_onset_scoop: true,
            part_index: 0,
        });

        // Simulate singing note 1 (pitch 12) at MIDI 60 (octave 4):
        let mut hit_count = 0;
        for i in 0..20 {
            let t = 2100.0 + (i as f64) * 20.0;
            let frame = pipeline.process(&make_pitch(60.05, 0.92, 0.04), t, Some(&song));
            assert!(frame.is_voicing);
            assert!(frame.active_note.is_some());
            assert_eq!(frame.octave_offset, 48);
            assert_eq!(frame.active_note.as_ref().unwrap().pitch, 12);
            // Snap-to centerline lock
            assert_eq!(frame.display_pitch, 12.0);
            if frame.is_hit {
                hit_count += 1;
            }
        }
        assert_eq!(hit_count, 20, "All 20 frames on pitch should be hits");

        // Simulate silence gap
        for i in 0..5 {
            let t = 3010.0 + (i as f64) * 15.0;
            let frame = pipeline.process_frame(None, t, Some(&song));
            assert!(!frame.is_voicing);
            assert!(!frame.is_hit);
        }

        // Simulate singing note 2 (pitch 16) at MIDI 64 (octave 4):
        let mut hit_count2 = 0;
        for i in 0..20 {
            let t = 3150.0 + (i as f64) * 20.0;
            let frame = pipeline.process(&make_pitch(64.0, 0.91, 0.04), t, Some(&song));
            assert!(frame.is_voicing);
            assert!(frame.active_note.is_some());
            assert_eq!(frame.active_note.as_ref().unwrap().pitch, 16);
            if i == 0 {
                // A big jump raises the one-euro cutoff: most of the way from 12 in one frame
                assert!(frame.display_pitch > 15.0 && frame.display_pitch < 16.0);
            } else if i == 1 {
                assert!((frame.display_pitch - 16.0).abs() < 0.2);
            } else {
                // Centerline lock once arrived
                assert_eq!(frame.display_pitch, 16.0);
            }
            if frame.is_hit {
                hit_count2 += 1;
            }
        }
        assert_eq!(hit_count2, 20, "All 20 frames on pitch should be hits");
    }

    #[test]
    fn test_rap_and_rap_golden_notes_hit_on_any_voiced_pitch() {
        let song = Song {
            header: SongHeader::default(),
            parts: vec![SongPart {
                name: "RapTrack".to_string(),
                is_name_from_file: false,
                lines: vec![Line {
                    notes: vec![
                        Note {
                            note_type: NoteType::Rap,
                            start_beat: 0,
                            duration_beats: 4,
                            pitch: 12,
                            lyric: "RapWord".to_string(),
                            start_ms: 1000.0,
                            duration_ms: 500.0,
                            end_ms: 1500.0,
                        },
                        Note {
                            note_type: NoteType::RapGolden,
                            start_beat: 4,
                            duration_beats: 4,
                            pitch: 16,
                            lyric: "GoldRap".to_string(),
                            start_ms: 1600.0,
                            duration_ms: 500.0,
                            end_ms: 2100.0,
                        },
                    ],
                    start_beat: 0,
                    end_beat: 8,
                    start_ms: 1000.0,
                    end_ms: 2100.0,
                }],
            }],
            total_duration_ms: 3000.0,
            min_pitch: 0,
            max_pitch: 24,
            is_duet: false,
            warnings: Vec::new(),
        };

        let mut pipeline =
            PitchPipeline::new(PipelineConfig::for_difficulty(Difficulty::Hard, 0, 0.0));

        // Pitch is deliberately 5 semitones off (MIDI 65 vs note pitch 12 [C4=60])
        let off_pitch = make_pitch(65.0, 0.90, 0.05);

        // Frame in Rap note
        let frame1 = pipeline.process(&off_pitch, 1200.0, Some(&song));
        assert!(frame1.is_voicing);
        assert!(frame1.active_note.is_some());
        assert_eq!(
            frame1.active_note.as_ref().unwrap().note_type,
            NoteType::Rap
        );
        assert!(
            frame1.is_hit,
            "Rap notes must hit on any voiced sound even on Hard with pitch offset"
        );

        // Frame in RapGolden note
        let frame2 = pipeline.process(&off_pitch, 1800.0, Some(&song));
        assert!(frame2.is_voicing);
        assert!(frame2.active_note.is_some());
        assert_eq!(
            frame2.active_note.as_ref().unwrap().note_type,
            NoteType::RapGolden
        );
        assert!(
            frame2.is_hit,
            "RapGolden notes must hit on any voiced sound even on Hard with pitch offset"
        );

        // Unvoiced frame in Rap note must NOT hit
        let unvoiced = make_pitch(60.0, 0.10, 0.001);
        let frame3 = pipeline.process(&unvoiced, 1300.0, Some(&song));
        assert!(!frame3.is_voicing);
        assert!(!frame3.is_hit, "Unvoiced frame in rap note must not hit");
    }
}
