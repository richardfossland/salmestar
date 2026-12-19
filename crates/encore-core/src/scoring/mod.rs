use crate::pitch::ProcessedPitchFrame;
use crate::ultrastar::{NoteType, Song, SongPart};
use serde::{Deserialize, Serialize};

/// Maximum allowed elapsed time between consecutive frames before treating it as a clock jump/gap.
/// A normal frame interval is ~10-12 ms. Any gap > 100 ms earns zero credit.
pub const MAX_FRAME_GAP_MS: f64 = 100.0;

/// A whole note is credited as a hit if at least 50% of its duration was sung on-pitch.
pub const NOTE_HIT_THRESHOLD_RATIO: f64 = 0.50;

/// A golden note sung on pitch for at least this much of its length counts as sung perfectly: a Perfect line whose
/// golden notes all were makes the singer's box pop in gold. Credit comes frame by frame, so a note held all the way
/// through still misses a few ms at its edges.
pub const GOLDEN_PERFECT_RATIO: f64 = 0.90;

/// Inside a note, a hop the detector found no clear pitch in although the singer was loud enough
/// (a consonant, a breath, a rough tone) counts like the singing next to it: it is credited when it
/// is within this long of a run of hits in the same note, after the run or before it. The mic does
/// not give a pitch for much of what is sung; most of the note time a real take lost was this.
pub const BRIDGE_MS: f64 = 150.0;

/// The hits a run needs before it bridges (about 53 ms at 48 kHz): a hit that lands by chance in
/// off-pitch singing does not carry the time around it.
pub const BRIDGE_MIN_RUN: u32 = 5;

/// How loud an unpitched hop must be to count as sung (the voicing gate's onset level).
pub const BRIDGE_MIN_RMS: f32 = 0.009;

/// A note's first credit span starts at the note's start when it begins this close after it. This
/// is the active-note tail tolerance on short notes: credit earned up to this late after the note
/// ends still fits inside the note.
pub const FILL_ONSET_SNAP_MS: f64 = 50.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub enum RatingGrade {
    ToneDeaf,
    Amateur,
    Wannabe,
    Hopeful,
    RisingStar,
    LeadSinger,
    Superstar,
}

impl RatingGrade {
    pub fn from_score(score: u32) -> Self {
        match score {
            0..=1999 => Self::ToneDeaf,
            2000..=3999 => Self::Amateur,
            4000..=5999 => Self::Wannabe,
            6000..=7499 => Self::Hopeful,
            7500..=8499 => Self::RisingStar,
            8500..=9199 => Self::LeadSinger,
            _ => Self::Superstar,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::ToneDeaf => "Tone Deaf",
            Self::Amateur => "Amateur",
            Self::Wannabe => "Wannabe",
            Self::Hopeful => "Hopeful",
            Self::RisingStar => "Rising Star",
            Self::LeadSinger => "Lead Singer",
            Self::Superstar => "Superstar",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum LineRating {
    Good,
    Great,
    Perfect,
}

impl LineRating {
    pub fn from_hit_ratio(ratio: f32) -> Option<Self> {
        if ratio >= 0.95 {
            Some(Self::Perfect)
        } else if ratio >= 0.75 {
            Some(Self::Great)
        } else if ratio >= 0.50 {
            Some(Self::Good)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct LineEndResult {
    pub line_index: usize,
    pub hit_ratio: f32,
    pub rating: Option<LineRating>,
    pub silent: bool,
    /// The line has golden notes and every one was sung perfectly (GOLDEN_PERFECT_RATIO).
    pub golden: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct BestLineInfo {
    pub line_index: usize,
    pub text: String,
    pub hit_ratio: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct ScoreStats {
    pub score: u32,
    pub combo: u32,
    pub max_combo: u32,
    pub regular_hits: u32,
    pub regular_total: u32,
    pub golden_hits: u32,
    pub golden_total: u32,
    pub notes_hit: u32,
    pub notes_total: u32,
    pub accuracy: f32,
    pub rating: RatingGrade,
}

/// The stretch of a note that one frame earned credit for, in song time (mic-local ms), inside the
/// note. The highway fills exactly these spans, so what it shows is what scored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct CreditSpan {
    pub line_index: usize,
    pub note_index: usize,
    /// Start of the credited note, which identifies it on the highway.
    pub note_start_ms: f64,
    pub from_ms: f64,
    pub to_ms: f64,
}

#[derive(Debug, Clone)]
pub struct TrackedNote {
    pub line_index: usize,
    pub note_index: usize,
    pub note_type: NoteType,
    pub start_ms: f64,
    pub end_ms: f64,
    pub duration_ms: f64,
    pub duration_beats: u32,
    pub credited_ms: f64,
    /// End of the note's last credit span: later spans start no earlier, so spans never overlap.
    pub fill_end_ms: Option<f64>,
    /// Start of the note's first credit span. Credit that no longer fits after the last span (a
    /// note sung late, into its tail tolerance) goes just before this, so it still shows.
    pub fill_start_ms: Option<f64>,
    /// Song time of the frame that made the last span. A frame credited right after it continues
    /// that span, so a run sung without a break fills without a break.
    pub fill_sung_to_ms: Option<f64>,
    pub is_settled: bool,
}

#[derive(Debug, Clone)]
pub struct TrackedLine {
    pub line_index: usize,
    pub text: String,
    pub total_beats: u32,
    pub credited_beats: f64,
    pub start_ms: f64,
    pub end_ms: f64,
    pub is_settled: bool,
    pub any_voicing: bool,
    pub golden_notes: u32,
    /// No golden note of the line has ended short of GOLDEN_PERFECT_RATIO so far.
    pub golden_all_perfect: bool,
}

pub struct ScoreCalculator {
    pub total_regular_beats: u32,
    pub total_golden_beats: u32,
    pts_per_regular_beat: f64,
    pts_per_golden_beat: f64,

    pub notes: Vec<TrackedNote>,
    pub lines: Vec<TrackedLine>,

    prev_mic_local_ms: Option<f64>,
    pub furthest_ms: f64,
    /// What the last processed frame was credited for, if anything.
    last_credit: Option<CreditSpan>,

    // Live state
    pub score_accum: f64,
    pub combo: u32,
    pub max_combo: u32,
    pub regular_hits: u32,
    pub regular_total: u32,
    pub golden_hits: u32,
    pub golden_total: u32,

    // Bridging (BRIDGE_MS): the note and time of the last hit of a full run, unpitched time
    // waiting for the next run (note, start, ms), and the current run of hits (length, start).
    last_hit: Option<((usize, usize), f64)>,
    pending: Option<((usize, usize), f64, f64)>,
    hit_run: (u32, f64),
}

impl ScoreCalculator {
    pub fn new(part: &SongPart) -> Self {
        let mut regular_beats = 0u32;
        let mut golden_beats = 0u32;
        let mut notes = Vec::new();
        let mut lines = Vec::new();

        for (l_idx, line) in part.lines.iter().enumerate() {
            let mut line_beats = 0u32;
            for (n_idx, note) in line.notes.iter().enumerate() {
                if note.note_type.is_golden() {
                    golden_beats += note.duration_beats;
                    line_beats += note.duration_beats;
                } else if !note.note_type.is_freestyle() {
                    regular_beats += note.duration_beats;
                    line_beats += note.duration_beats;
                }

                notes.push(TrackedNote {
                    line_index: l_idx,
                    note_index: n_idx,
                    note_type: note.note_type,
                    start_ms: note.start_ms,
                    end_ms: note.end_ms,
                    duration_ms: note.duration_ms,
                    duration_beats: note.duration_beats,
                    credited_ms: 0.0,
                    fill_end_ms: None,
                    fill_start_ms: None,
                    fill_sung_to_ms: None,
                    is_settled: false,
                });
            }

            lines.push(TrackedLine {
                line_index: l_idx,
                text: line.full_text(),
                total_beats: line_beats,
                credited_beats: 0.0,
                start_ms: line.start_ms,
                end_ms: line.end_ms,
                is_settled: false,
                any_voicing: false,
                golden_notes: line
                    .notes
                    .iter()
                    .filter(|n| n.note_type.is_golden())
                    .count() as u32,
                golden_all_perfect: true,
            });
        }

        // Standard UltraStar distribution:
        // 9000 points distributed across regular notes
        // 1000 points distributed across golden notes
        // If a part has no golden notes, regular gets all 10000;
        // If a part has only golden notes, golden gets all 10000.
        let (pts_per_regular_beat, pts_per_golden_beat) =
            match (regular_beats > 0, golden_beats > 0) {
                (true, true) => (9000.0 / regular_beats as f64, 1000.0 / golden_beats as f64),
                (true, false) => (10000.0 / regular_beats as f64, 0.0),
                (false, true) => (0.0, 10000.0 / golden_beats as f64),
                (false, false) => (0.0, 0.0),
            };

        Self {
            total_regular_beats: regular_beats,
            total_golden_beats: golden_beats,
            pts_per_regular_beat,
            pts_per_golden_beat,
            notes,
            lines,
            prev_mic_local_ms: None,
            furthest_ms: 0.0,
            last_credit: None,
            score_accum: 0.0,
            combo: 0,
            max_combo: 0,
            regular_hits: 0,
            regular_total: 0,
            golden_hits: 0,
            golden_total: 0,
            last_hit: None,
            pending: None,
            hit_run: (0, 0.0),
        }
    }

    /// The span the last `process_frame` call credited, or `None` if it earned nothing.
    pub fn last_credit(&self) -> Option<CreditSpan> {
        self.last_credit
    }

    pub fn from_song(song: &Song, part_index: usize) -> Option<Self> {
        song.parts.get(part_index).map(Self::new)
    }

    pub fn seek(&mut self, position_ms: f64) {
        self.prev_mic_local_ms = None;
        self.last_hit = None;
        self.pending = None;
        self.hit_run = (0, 0.0);
        if position_ms > self.furthest_ms {
            // Seeking forward gives up skipped notes
            for note in &mut self.notes {
                if !note.is_settled && position_ms >= note.end_ms {
                    note.is_settled = true;
                    if !note.note_type.is_freestyle() {
                        let hit_ratio = if note.duration_ms > 0.0 {
                            note.credited_ms / note.duration_ms
                        } else {
                            0.0
                        };
                        let is_hit = hit_ratio >= NOTE_HIT_THRESHOLD_RATIO;
                        if note.note_type.is_golden() && hit_ratio < GOLDEN_PERFECT_RATIO {
                            if let Some(line) = self.lines.get_mut(note.line_index) {
                                line.golden_all_perfect = false;
                            }
                        }
                        if is_hit {
                            self.combo += 1;
                            if self.combo > self.max_combo {
                                self.max_combo = self.combo;
                            }
                            if note.note_type.is_golden() {
                                self.golden_hits += 1;
                            } else {
                                self.regular_hits += 1;
                            }
                        } else {
                            self.combo = 0;
                        }

                        if note.note_type.is_golden() {
                            self.golden_total += 1;
                        } else {
                            self.regular_total += 1;
                        }
                    }
                }
            }
            for line in &mut self.lines {
                if !line.is_settled && position_ms >= line.end_ms {
                    line.is_settled = true;
                }
            }
            self.furthest_ms = position_ms;
        }
    }

    /// Credits `effective_dt` ms sung up to `mic_local_ms` to note `idx`.
    fn credit_note(&mut self, idx: usize, mic_local_ms: f64, effective_dt: f64) {
        let note = &mut self.notes[idx];
        let remaining_ms = (note.duration_ms - note.credited_ms).max(0.0);
        let credit_ms = effective_dt.min(remaining_ms);
        if credit_ms > 0.0 && note.duration_ms > 0.0 {
            note.credited_ms += credit_ms;
            // Where the credit goes in the note: where it was sung, packed
            // after earlier spans and kept inside the note, so the spans add up
            // to exactly the note's credit. Credit from the short-note lead and
            // tail tolerance lands just outside the note and moves inside.
            let sung_from_ms = mic_local_ms - effective_dt;
            let mut from_ms = (mic_local_ms - credit_ms).max(note.start_ms);
            match (note.fill_end_ms, note.fill_sung_to_ms) {
                (None, _) if from_ms - note.start_ms <= FILL_ONSET_SNAP_MS => {
                    from_ms = note.start_ms
                }
                (None, _) => {}
                (Some(end), Some(sung_to)) if (sung_from_ms - sung_to).abs() < 1e-6 => {
                    from_ms = end
                }
                (Some(end), _) => from_ms = from_ms.max(end),
            }
            let mut to_ms = from_ms + credit_ms;
            if to_ms > note.end_ms {
                to_ms = note.end_ms;
                from_ms = (to_ms - credit_ms).max(note.fill_end_ms.unwrap_or(note.start_ms));
            }
            // Too little room left after the last span (the note was sung late and
            // its fill already reaches the end): the credit goes in front of the
            // fill instead, so a hit sung in the tail tolerance still shows.
            let mut before_fill = false;
            if let Some(fill_start) = note.fill_start_ms {
                if to_ms - from_ms < credit_ms && fill_start - note.start_ms > to_ms - from_ms {
                    to_ms = fill_start;
                    from_ms = (fill_start - credit_ms).max(note.start_ms);
                    before_fill = true;
                }
            }
            if to_ms > from_ms {
                if before_fill {
                    note.fill_start_ms = Some(from_ms);
                } else {
                    note.fill_end_ms = Some(to_ms);
                    note.fill_start_ms.get_or_insert(from_ms);
                }
                note.fill_sung_to_ms = Some(mic_local_ms);
                // Bridged time credited in the same frame as a hit makes one span with it.
                let (from_ms, to_ms) = match self.last_credit {
                    Some(prev)
                        if prev.line_index == note.line_index
                            && prev.note_index == note.note_index
                            && ((from_ms - prev.to_ms).abs() < 1e-6
                                || (to_ms - prev.from_ms).abs() < 1e-6) =>
                    {
                        (from_ms.min(prev.from_ms), to_ms.max(prev.to_ms))
                    }
                    _ => (from_ms, to_ms),
                };
                self.last_credit = Some(CreditSpan {
                    line_index: note.line_index,
                    note_index: note.note_index,
                    note_start_ms: note.start_ms,
                    from_ms,
                    to_ms,
                });
            }
            let beats_credited = credit_ms * (note.duration_beats as f64 / note.duration_ms);
            if note.note_type.is_golden() {
                self.score_accum += beats_credited * self.pts_per_golden_beat;
            } else {
                self.score_accum += beats_credited * self.pts_per_regular_beat;
            }
            if let Some(line) = self.lines.get_mut(note.line_index) {
                line.credited_beats += beats_credited;
            }
        }
    }

    /// Process a frame from the pitch pipeline for this part slot.
    /// Returns any lines that finished during this frame: Vec<LineEndResult>
    pub fn process_frame(&mut self, frame: &ProcessedPitchFrame) -> Vec<LineEndResult> {
        self.last_credit = None;
        let mic_local_ms = frame.mic_local_ms;
        let old_furthest = self.furthest_ms;
        if mic_local_ms > self.furthest_ms {
            self.furthest_ms = mic_local_ms;
        }

        let dt = match self.prev_mic_local_ms {
            Some(prev_ms) => mic_local_ms - prev_ms,
            None => 0.0,
        };
        self.prev_mic_local_ms = Some(mic_local_ms);

        // Track voicing per line
        if frame.is_voicing {
            for line in &mut self.lines {
                if mic_local_ms >= line.start_ms && mic_local_ms <= line.end_ms {
                    line.any_voicing = true;
                }
            }
        }

        // 1. Credit is time on the note, not frames.
        // Skip credit if clock jumped (dt <= 0 or dt > MAX_FRAME_GAP_MS)
        // or if below furthest point
        if dt > 0.0 && dt <= MAX_FRAME_GAP_MS && mic_local_ms > old_furthest {
            let effective_dt = dt.min(mic_local_ms - old_furthest);
            if let Some(ref active) = frame.active_note {
                if !active.note_type.is_freestyle() {
                    let key = (active.line_index, active.note_index);
                    if let Some(idx) = self
                        .notes
                        .iter()
                        .position(|n| n.line_index == key.0 && n.note_index == key.1)
                    {
                        let unclear = !frame.is_voicing && frame.rms >= BRIDGE_MIN_RMS;
                        if frame.is_hit {
                            if self.hit_run.0 == 0 {
                                self.hit_run.1 = mic_local_ms - effective_dt;
                            }
                            self.hit_run.0 += 1;
                            self.credit_note(idx, mic_local_ms, effective_dt);
                            if self.hit_run.0 >= BRIDGE_MIN_RUN {
                                // The unpitched time just before the run: only its last
                                // BRIDGE_MS counts.
                                if let Some((pk, _, ms)) = self.pending.take() {
                                    if pk == key {
                                        self.credit_note(idx, self.hit_run.1, ms.min(BRIDGE_MS));
                                    }
                                }
                                self.last_hit = Some((key, mic_local_ms));
                            }
                        } else if unclear {
                            self.hit_run.0 = 0;
                            match self.last_hit {
                                Some((k, t)) if k == key && mic_local_ms - t <= BRIDGE_MS => {
                                    self.credit_note(idx, mic_local_ms, effective_dt);
                                }
                                _ => match self.pending {
                                    Some((pk, _, ref mut ms)) if pk == key => *ms += effective_dt,
                                    _ => {
                                        self.pending =
                                            Some((key, mic_local_ms - effective_dt, effective_dt))
                                    }
                                },
                            }
                        } else {
                            self.hit_run.0 = 0;
                            self.pending = None;
                            if frame.is_voicing {
                                self.last_hit = None;
                            }
                        }
                    }
                }
            }
        }

        // 2. Settle notes that have ended
        for note in &mut self.notes {
            if !note.is_settled && mic_local_ms >= note.end_ms {
                note.is_settled = true;
                if !note.note_type.is_freestyle() {
                    let hit_ratio = if note.duration_ms > 0.0 {
                        note.credited_ms / note.duration_ms
                    } else {
                        0.0
                    };
                    let is_hit = hit_ratio >= NOTE_HIT_THRESHOLD_RATIO;
                    if note.note_type.is_golden() && hit_ratio < GOLDEN_PERFECT_RATIO {
                        if let Some(line) = self.lines.get_mut(note.line_index) {
                            line.golden_all_perfect = false;
                        }
                    }
                    if is_hit {
                        self.combo += 1;
                        if self.combo > self.max_combo {
                            self.max_combo = self.combo;
                        }
                        if note.note_type.is_golden() {
                            self.golden_hits += 1;
                        } else {
                            self.regular_hits += 1;
                        }
                    } else {
                        self.combo = 0;
                    }

                    if note.note_type.is_golden() {
                        self.golden_total += 1;
                    } else {
                        self.regular_total += 1;
                    }
                }
            }
        }

        // 3. Check for lines that ended during this frame.
        // Lines ended below furthest point produce no line result.
        let mut finished_lines = Vec::new();
        for line in &mut self.lines {
            if !line.is_settled && mic_local_ms >= line.end_ms {
                line.is_settled = true;
                if line.end_ms > old_furthest {
                    let ratio = if line.total_beats > 0 {
                        ((line.credited_beats / line.total_beats as f64) as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let rating = LineRating::from_hit_ratio(ratio);
                    let silent = !line.any_voicing;
                    finished_lines.push(LineEndResult {
                        line_index: line.line_index,
                        hit_ratio: ratio,
                        rating,
                        silent,
                        golden: line.golden_notes > 0 && line.golden_all_perfect,
                    });
                }
            }
        }

        finished_lines
    }

    /// Settle all remaining unsettled notes and lines (called when the song ends).
    pub fn settle_all(&mut self) -> Vec<LineEndResult> {
        for note in &mut self.notes {
            if !note.is_settled {
                note.is_settled = true;
                if !note.note_type.is_freestyle() {
                    let hit_ratio = if note.duration_ms > 0.0 {
                        note.credited_ms / note.duration_ms
                    } else {
                        0.0
                    };
                    let is_hit = hit_ratio >= NOTE_HIT_THRESHOLD_RATIO;
                    if note.note_type.is_golden() && hit_ratio < GOLDEN_PERFECT_RATIO {
                        if let Some(line) = self.lines.get_mut(note.line_index) {
                            line.golden_all_perfect = false;
                        }
                    }
                    if is_hit {
                        self.combo += 1;
                        if self.combo > self.max_combo {
                            self.max_combo = self.combo;
                        }
                        if note.note_type.is_golden() {
                            self.golden_hits += 1;
                        } else {
                            self.regular_hits += 1;
                        }
                    } else {
                        self.combo = 0;
                    }

                    if note.note_type.is_golden() {
                        self.golden_total += 1;
                    } else {
                        self.regular_total += 1;
                    }
                }
            }
        }

        let mut finished_lines = Vec::new();
        for line in &mut self.lines {
            if !line.is_settled {
                line.is_settled = true;
                if line.end_ms > self.furthest_ms {
                    let ratio = if line.total_beats > 0 {
                        ((line.credited_beats / line.total_beats as f64) as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let rating = LineRating::from_hit_ratio(ratio);
                    let silent = !line.any_voicing;
                    finished_lines.push(LineEndResult {
                        line_index: line.line_index,
                        hit_ratio: ratio,
                        rating,
                        silent,
                        golden: line.golden_notes > 0 && line.golden_all_perfect,
                    });
                }
            }
        }

        finished_lines
    }

    /// Best line in the performance, based on beat-weighted hit ratio (excluding freestyle).
    pub fn best_line(&self) -> Option<BestLineInfo> {
        let mut best: Option<(usize, f32, &str)> = None;
        for line in &self.lines {
            if line.total_beats > 0 {
                let ratio =
                    ((line.credited_beats / line.total_beats as f64) as f32).clamp(0.0, 1.0);
                match best {
                    None => best = Some((line.line_index, ratio, &line.text)),
                    Some((_, best_ratio, _)) => {
                        if ratio > best_ratio {
                            best = Some((line.line_index, ratio, &line.text));
                        }
                    }
                }
            }
        }

        best.map(|(line_index, hit_ratio, text)| BestLineInfo {
            line_index,
            text: text.to_string(),
            hit_ratio,
        })
    }

    pub fn get_stats(&self) -> ScoreStats {
        let score = (self.score_accum.round() as u32).min(10000);
        let total_notes = self.regular_total + self.golden_total;
        let hit_notes = self.regular_hits + self.golden_hits;

        let accuracy = if total_notes > 0 {
            (hit_notes as f32 / total_notes as f32) * 100.0
        } else {
            0.0
        };

        ScoreStats {
            score,
            combo: self.combo,
            max_combo: self.max_combo,
            regular_hits: self.regular_hits,
            regular_total: self.regular_total,
            golden_hits: self.golden_hits,
            golden_total: self.golden_total,
            notes_hit: hit_notes,
            notes_total: total_notes,
            accuracy: (accuracy * 10.0).round() / 10.0,
            rating: RatingGrade::from_score(score),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::{ActiveNoteRef, ProcessedPitchFrame};
    use crate::ultrastar::{Line, Note, NoteType, SongHeader, SongPart};

    fn make_test_frame(
        mic_local_ms: f64,
        is_hit: bool,
        active_note: Option<ActiveNoteRef>,
    ) -> ProcessedPitchFrame {
        ProcessedPitchFrame {
            mic_local_ms,
            song_ms: mic_local_ms + 45.0,
            is_voicing: true,
            is_hit,
            active_note,
            projected_pitch: 12.0,
            display_pitch: 12.0,
            smoothed_pitch: 12.0,
            octave_offset: 48,
            raw_midi: 60.0,
            filtered_midi: 60.0,
            clarity: 0.95,
            rms: 0.05,
            glitch: None,
        }
    }

    fn make_active_ref(note: &Note, line_index: usize, note_index: usize) -> ActiveNoteRef {
        ActiveNoteRef {
            part_index: 0,
            line_index,
            note_index,
            note_type: note.note_type,
            start_ms: note.start_ms,
            end_ms: note.end_ms,
            duration_ms: note.duration_ms,
            pitch: note.pitch,
            lyric: note.lyric.clone(),
        }
    }

    #[test]
    fn test_golden_split_9000_1000() {
        let note_reg = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 18,
            pitch: 12,
            lyric: "Reg".to_string(),
            start_ms: 1000.0,
            duration_ms: 1800.0,
            end_ms: 2800.0,
        };
        let note_gold = Note {
            note_type: NoteType::Golden,
            start_beat: 18,
            duration_beats: 2,
            pitch: 14,
            lyric: "Gold".to_string(),
            start_ms: 3000.0,
            duration_ms: 200.0,
            end_ms: 3200.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note_reg.clone(), note_gold.clone()],
                start_beat: 0,
                end_beat: 20,
                start_ms: 1000.0,
                end_ms: 3200.0,
            }],
        };

        let mut scorer = ScoreCalculator::new(&part);
        assert_eq!(scorer.total_regular_beats, 18);
        assert_eq!(scorer.total_golden_beats, 2);

        // Sing regular note perfectly in 10 ms steps (1000 to 2800)
        let ref_reg = make_active_ref(&note_reg, 0, 0);
        let mut t = 1000.0;
        while t <= 2800.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_reg.clone())));
            t += 10.0;
        }

        // Sing golden note perfectly in 10 ms steps (3000 to 3200)
        let ref_gold = make_active_ref(&note_gold, 0, 1);
        t = 3000.0;
        while t <= 3200.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_gold.clone())));
            t += 10.0;
        }

        scorer.settle_all();
        let stats = scorer.get_stats();
        assert_eq!(
            stats.score, 10000,
            "Perfect score with golden split must be 10000"
        );
        assert_eq!(stats.combo, 2);
        assert_eq!(stats.max_combo, 2);
        assert_eq!(stats.notes_hit, 2);
        assert_eq!(stats.notes_total, 2);
        assert_eq!(stats.golden_hits, 1);
        assert_eq!(stats.golden_total, 1);
        assert_eq!(stats.regular_hits, 1);
        assert_eq!(stats.regular_total, 1);
        assert_eq!(stats.rating, RatingGrade::Superstar);
    }

    #[test]
    fn test_no_golden_part_reaches_10000() {
        let note = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 10,
            pitch: 12,
            lyric: "NoGold".to_string(),
            start_ms: 500.0,
            duration_ms: 1000.0,
            end_ms: 1500.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note.clone()],
                start_beat: 0,
                end_beat: 10,
                start_ms: 500.0,
                end_ms: 1500.0,
            }],
        };

        let mut scorer = ScoreCalculator::new(&part);
        assert_eq!(scorer.total_regular_beats, 10);
        assert_eq!(scorer.total_golden_beats, 0);

        let ref_n = make_active_ref(&note, 0, 0);
        let mut t = 500.0;
        while t <= 1500.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_n.clone())));
            t += 10.0;
        }

        scorer.settle_all();
        let stats = scorer.get_stats();
        assert_eq!(
            stats.score, 10000,
            "Song without golden notes must reach 10,000 points"
        );
        assert_eq!(stats.rating, RatingGrade::Superstar);
    }

    #[test]
    fn test_only_golden_part_reaches_10000() {
        let note = Note {
            note_type: NoteType::Golden,
            start_beat: 0,
            duration_beats: 8,
            pitch: 16,
            lyric: "AllGold".to_string(),
            start_ms: 500.0,
            duration_ms: 800.0,
            end_ms: 1300.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note.clone()],
                start_beat: 0,
                end_beat: 8,
                start_ms: 500.0,
                end_ms: 1300.0,
            }],
        };

        let mut scorer = ScoreCalculator::new(&part);
        assert_eq!(scorer.total_regular_beats, 0);
        assert_eq!(scorer.total_golden_beats, 8);

        let ref_n = make_active_ref(&note, 0, 0);
        let mut t = 500.0;
        while t <= 1300.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_n.clone())));
            t += 10.0;
        }

        scorer.settle_all();
        let stats = scorer.get_stats();
        assert_eq!(
            stats.score, 10000,
            "Song with only golden notes must reach 10,000 points"
        );
        assert_eq!(stats.rating, RatingGrade::Superstar);
    }

    #[test]
    fn test_freestyle_ignored_no_points_no_combo_not_in_total() {
        let note_reg = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 10,
            pitch: 12,
            lyric: "Reg".to_string(),
            start_ms: 500.0,
            duration_ms: 1000.0,
            end_ms: 1500.0,
        };
        let note_free = Note {
            note_type: NoteType::Freestyle,
            start_beat: 10,
            duration_beats: 10,
            pitch: 14,
            lyric: "Free".to_string(),
            start_ms: 1600.0,
            duration_ms: 1000.0,
            end_ms: 2600.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note_reg.clone(), note_free.clone()],
                start_beat: 0,
                end_beat: 20,
                start_ms: 500.0,
                end_ms: 2600.0,
            }],
        };

        let mut scorer = ScoreCalculator::new(&part);
        assert_eq!(scorer.total_regular_beats, 10);
        assert_eq!(scorer.total_golden_beats, 0);

        // Sing regular note
        let ref_reg = make_active_ref(&note_reg, 0, 0);
        let mut t = 500.0;
        while t <= 1500.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_reg.clone())));
            t += 10.0;
        }

        // Sing freestyle note
        let ref_free = make_active_ref(&note_free, 0, 1);
        t = 1600.0;
        while t <= 2600.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_free.clone())));
            t += 10.0;
        }

        scorer.settle_all();
        let stats = scorer.get_stats();
        assert_eq!(
            stats.score, 10000,
            "Regular note alone gives all 10000 points"
        );
        assert_eq!(stats.combo, 1, "Freestyle does not increment combo");
        assert_eq!(stats.notes_hit, 1, "Freestyle not counted in notes_hit");
        assert_eq!(stats.notes_total, 1, "Freestyle not counted in notes_total");
        assert_eq!(stats.accuracy, 100.0);
    }

    #[test]
    fn test_rap_notes_score_and_advance_combo() {
        let note_rap = Note {
            note_type: NoteType::Rap,
            start_beat: 0,
            duration_beats: 8,
            pitch: 12,
            lyric: "Yo".to_string(),
            start_ms: 1000.0,
            duration_ms: 800.0,
            end_ms: 1800.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note_rap.clone()],
                start_beat: 0,
                end_beat: 8,
                start_ms: 1000.0,
                end_ms: 1800.0,
            }],
        };

        let mut scorer = ScoreCalculator::new(&part);
        let ref_rap = make_active_ref(&note_rap, 0, 0);

        let mut t = 1000.0;
        while t <= 1800.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_rap.clone())));
            t += 10.0;
        }

        scorer.settle_all();
        let stats = scorer.get_stats();
        assert_eq!(stats.score, 10000);
        assert_eq!(stats.combo, 1);
        assert_eq!(stats.notes_hit, 1);
        assert_eq!(stats.notes_total, 1);
    }

    #[test]
    fn test_per_part_totals_on_duet() {
        let p1_note = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 10,
            pitch: 12,
            lyric: "Part1".to_string(),
            start_ms: 1000.0,
            duration_ms: 1000.0,
            end_ms: 2000.0,
        };
        let p2_note = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 40,
            pitch: 16,
            lyric: "Part2".to_string(),
            start_ms: 1000.0,
            duration_ms: 4000.0,
            end_ms: 5000.0,
        };
        let song = Song {
            header: SongHeader::default(),
            parts: vec![
                SongPart {
                    name: "Singer1".to_string(),
                    is_name_from_file: false,
                    lines: vec![Line {
                        notes: vec![p1_note.clone()],
                        start_beat: 0,
                        end_beat: 10,
                        start_ms: 1000.0,
                        end_ms: 2000.0,
                    }],
                },
                SongPart {
                    name: "Singer2".to_string(),
                    is_name_from_file: false,
                    lines: vec![Line {
                        notes: vec![p2_note.clone()],
                        start_beat: 0,
                        end_beat: 40,
                        start_ms: 1000.0,
                        end_ms: 5000.0,
                    }],
                },
            ],
            total_duration_ms: 6000.0,
            min_pitch: 0,
            max_pitch: 24,
            is_duet: true,
            warnings: Vec::new(),
        };

        // Scorer for Singer 1 (part 0)
        let mut scorer1 = ScoreCalculator::new(&song.parts[0]);
        let ref1 = make_active_ref(&p1_note, 0, 0);
        let mut t = 1000.0;
        while t <= 2000.0 {
            scorer1.process_frame(&make_test_frame(t, true, Some(ref1.clone())));
            t += 10.0;
        }
        scorer1.settle_all();
        assert_eq!(
            scorer1.get_stats().score,
            10000,
            "Duet singer 1 must reach 10,000 on their own part"
        );

        // Scorer for Singer 2 (part 1)
        let mut scorer2 = ScoreCalculator::new(&song.parts[1]);
        let ref2 = make_active_ref(&p2_note, 0, 0);
        t = 1000.0;
        while t <= 5000.0 {
            scorer2.process_frame(&make_test_frame(t, true, Some(ref2.clone())));
            t += 10.0;
        }
        scorer2.settle_all();
        assert_eq!(
            scorer2.get_stats().score,
            10000,
            "Duet singer 2 must reach 10,000 on their own part"
        );
    }

    #[test]
    fn test_tempo_independence_same_performance_two_bpms() {
        // Chart A: 120 BPM -> 1 beat = 125 ms (UltraStar 4 beats/sec * 4 = 16 beats per bar)
        // Chart B: 240 BPM -> 1 beat = 62.5 ms
        // Both charts have a 1000 ms note. In Chart A it's 8 beats; in Chart B it's 16 beats.
        let note_a = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 8,
            pitch: 12,
            lyric: "A".to_string(),
            start_ms: 1000.0,
            duration_ms: 1000.0,
            end_ms: 2000.0,
        };
        let note_b = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 16,
            pitch: 12,
            lyric: "B".to_string(),
            start_ms: 1000.0,
            duration_ms: 1000.0,
            end_ms: 2000.0,
        };

        let part_a = SongPart {
            name: "PartA".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note_a.clone()],
                start_beat: 0,
                end_beat: 8,
                start_ms: 1000.0,
                end_ms: 2000.0,
            }],
        };
        let part_b = SongPart {
            name: "PartB".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note_b.clone()],
                start_beat: 0,
                end_beat: 16,
                start_ms: 1000.0,
                end_ms: 2000.0,
            }],
        };

        let mut scorer_a = ScoreCalculator::new(&part_a);
        let mut scorer_b = ScoreCalculator::new(&part_b);

        let ref_a = make_active_ref(&note_a, 0, 0);
        let ref_b = make_active_ref(&note_b, 0, 0);

        // Sing 600 ms of the 1000 ms note (60% hit)
        let mut t = 1000.0;
        while t <= 1600.0 {
            scorer_a.process_frame(&make_test_frame(t, true, Some(ref_a.clone())));
            scorer_b.process_frame(&make_test_frame(t, true, Some(ref_b.clone())));
            t += 10.0;
        }

        scorer_a.settle_all();
        scorer_b.settle_all();

        let stats_a = scorer_a.get_stats();
        let stats_b = scorer_b.get_stats();

        assert_eq!(
            stats_a.score, stats_b.score,
            "Scores must be identical regardless of BPM"
        );
        assert_eq!(stats_a.accuracy, stats_b.accuracy);
        assert_eq!(stats_a.combo, stats_b.combo);
    }

    #[test]
    fn test_clock_jumps_pause_seek_gap_earn_nothing() {
        let note = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 10,
            pitch: 12,
            lyric: "Jump".to_string(),
            start_ms: 1000.0,
            duration_ms: 1000.0,
            end_ms: 2000.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note.clone()],
                start_beat: 0,
                end_beat: 10,
                start_ms: 1000.0,
                end_ms: 2000.0,
            }],
        };

        let mut scorer = ScoreCalculator::new(&part);
        let ref_n = make_active_ref(&note, 0, 0);

        // Frame 1 at 1000 ms
        scorer.process_frame(&make_test_frame(1000.0, true, Some(ref_n.clone())));
        // Frame 2 at 1010 ms (+10 ms): earns 10 ms
        scorer.process_frame(&make_test_frame(1010.0, true, Some(ref_n.clone())));
        let score_after_10ms = scorer.score_accum;
        assert!(score_after_10ms > 0.0);

        // Backward seek / pause repeat (dt <= 0)
        scorer.process_frame(&make_test_frame(1010.0, true, Some(ref_n.clone()))); // dt == 0
        scorer.process_frame(&make_test_frame(1005.0, true, Some(ref_n.clone()))); // dt < 0
        assert_eq!(
            scorer.score_accum, score_after_10ms,
            "dt <= 0 earns nothing"
        );

        // Forward jump / gap > 100 ms (dt == 200 ms)
        scorer.process_frame(&make_test_frame(1205.0, true, Some(ref_n.clone())));
        assert_eq!(
            scorer.score_accum, score_after_10ms,
            "dt > 100 ms earns nothing"
        );

        // Next normal frame (+10 ms) earns normally
        scorer.process_frame(&make_test_frame(1215.0, true, Some(ref_n.clone())));
        assert!(scorer.score_accum > score_after_10ms);
    }

    #[test]
    fn test_credit_spans_cover_exactly_what_scored() {
        let note = Note {
            note_type: NoteType::Golden,
            start_beat: 0,
            duration_beats: 200,
            pitch: 12,
            lyric: "Long".to_string(),
            start_ms: 1000.0,
            duration_ms: 5000.0,
            end_ms: 6000.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note.clone()],
                start_beat: 0,
                end_beat: 200,
                start_ms: 1000.0,
                end_ms: 6000.0,
            }],
        };
        let mut scorer = ScoreCalculator::new(&part);
        let ref_n = make_active_ref(&note, 0, 0);

        // Hit from 1000 to 3000 ms, a miss until 4000 ms, then a hit to the end.
        let mut spans: Vec<CreditSpan> = Vec::new();
        let mut t = 990.0;
        while t <= 6100.0 {
            let hit = !(3000.0..4000.0).contains(&t);
            let active = (1000.0..6000.0).contains(&t).then(|| ref_n.clone());
            scorer.process_frame(&make_test_frame(t, hit && active.is_some(), active));
            if let Some(span) = scorer.last_credit() {
                assert_eq!(span.note_start_ms, 1000.0);
                assert!(
                    span.from_ms >= 1000.0 && span.to_ms <= 6000.0 && span.to_ms > span.from_ms
                );
                spans.push(span);
            } else {
                assert!(
                    !(1010.0..3000.0).contains(&t) || !hit,
                    "a hit frame at {t} ms had no span"
                );
            }
            t += 10.0;
        }
        // A hit frame earns the time since the previous frame, so the first one, at the note
        // start, earns 10 ms before the note. Spans move it inside: they add up to the credit.
        let spanned: f64 = spans.iter().map(|s| s.to_ms - s.from_ms).sum();
        assert!(
            (scorer.notes[0].credited_ms - spanned).abs() < 1e-6,
            "spans cover the credit inside the note: {spanned} of {}",
            scorer.notes[0].credited_ms
        );
        assert!(
            spans
                .iter()
                .all(|s| s.to_ms <= 3000.0 || s.from_ms >= 3990.0),
            "nothing spans the missed second"
        );
        // A frame that earns nothing clears the span.
        scorer.process_frame(&make_test_frame(6200.0, false, None));
        assert_eq!(scorer.last_credit(), None);
    }

    #[test]
    fn test_a_perfect_line_is_golden_when_its_golden_notes_were_sung_through() {
        let note = |note_type, start_ms: f64, duration_ms: f64, beats: u32| Note {
            note_type,
            start_beat: 0,
            duration_beats: beats,
            pitch: 12,
            lyric: "la".to_string(),
            start_ms,
            duration_ms,
            end_ms: start_ms + duration_ms,
        };
        // Each line: a long regular note (38 beats), then a short golden one (2 beats).
        let line = |start: f64| Line {
            notes: vec![
                note(NoteType::Regular, start, 1900.0, 38),
                note(NoteType::Golden, start + 1900.0, 400.0, 2),
            ],
            start_beat: 0,
            end_beat: 40,
            start_ms: start,
            end_ms: start + 2300.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![line(1000.0), line(4000.0)],
        };
        let mut scorer = ScoreCalculator::new(&part);
        let mut ended = Vec::new();
        let mut t = 990.0;
        while t <= 6500.0 {
            let mut active = None;
            for (l, ln) in part.lines.iter().enumerate() {
                for (n, nt) in ln.notes.iter().enumerate() {
                    if (nt.start_ms..nt.end_ms).contains(&t) {
                        active = Some(make_active_ref(nt, l, n));
                    }
                }
            }
            // The second line's golden note is sung for its first half only.
            let hit = active.is_some() && !(6100.0..6300.0).contains(&t);
            ended.extend(scorer.process_frame(&make_test_frame(t, hit, active)));
            t += 10.0;
        }
        assert_eq!(ended.len(), 2);
        assert_eq!(ended[0].rating, Some(LineRating::Perfect));
        assert!(ended[0].golden, "golden note sung through");
        assert_eq!(
            ended[1].rating,
            Some(LineRating::Perfect),
            "half a short golden note still leaves a Perfect line"
        );
        assert!(!ended[1].golden, "but not a golden one");
    }

    #[test]
    fn test_short_note_sung_only_in_its_tail_fills_what_it_scored() {
        // 100 ms note, sung from its very end: only the 50 ms tail tolerance earns, which is
        // half the note, so it counts as hit. The lane must show all 50 ms of it, not one frame
        // squeezed against the note's end (issue #2: hit notes left uncoloured).
        let note = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 4,
            pitch: 12,
            lyric: "Late".to_string(),
            start_ms: 1000.0,
            duration_ms: 100.0,
            end_ms: 1100.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note.clone()],
                start_beat: 0,
                end_beat: 4,
                start_ms: 1000.0,
                end_ms: 1100.0,
            }],
        };
        let mut scorer = ScoreCalculator::new(&part);
        let ref_n = make_active_ref(&note, 0, 0);
        let mut t = 1000.0;
        while t <= 1100.0 {
            scorer.process_frame(&make_test_frame(t, false, Some(ref_n.clone())));
            t += 10.0;
        }
        let mut spans = Vec::new();
        while t <= 1150.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_n.clone())));
            spans.extend(scorer.last_credit());
            t += 10.0;
        }
        assert!(
            (scorer.notes[0].credited_ms - 50.0).abs() < 1e-6,
            "the tail earned 50 ms, got {}",
            scorer.notes[0].credited_ms
        );
        let spanned: f64 = spans.iter().map(|s| s.to_ms - s.from_ms).sum();
        assert!(
            (spanned - 50.0).abs() < 1e-6,
            "and fills 50 ms, got {spanned} ms"
        );
        assert!(spans
            .iter()
            .all(|s| s.from_ms >= 1000.0 && s.to_ms <= 1100.0 && s.to_ms > s.from_ms));
    }

    #[test]
    fn test_short_note_sung_late_fills_what_it_scored() {
        // 100 ms note, sung 40 ms late: the tail tolerance credits the last 40 ms after the note.
        let note = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 4,
            pitch: 12,
            lyric: "Short".to_string(),
            start_ms: 1000.0,
            duration_ms: 100.0,
            end_ms: 1100.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note.clone()],
                start_beat: 0,
                end_beat: 4,
                start_ms: 1000.0,
                end_ms: 1100.0,
            }],
        };
        let mut scorer = ScoreCalculator::new(&part);
        let ref_n = make_active_ref(&note, 0, 0);
        scorer.process_frame(&make_test_frame(1030.0, false, Some(ref_n.clone())));
        let mut spans = Vec::new();
        let mut t = 1040.0;
        while t <= 1140.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_n.clone())));
            spans.extend(scorer.last_credit());
            t += 10.0;
        }
        assert!(
            (scorer.notes[0].credited_ms - 100.0).abs() < 1e-6,
            "fully credited"
        );
        let spanned: f64 = spans.iter().map(|s| s.to_ms - s.from_ms).sum();
        assert!(
            (spanned - 100.0).abs() < 1e-6,
            "and fully filled, got {spanned} ms"
        );
        assert!(spans
            .iter()
            .all(|s| s.from_ms >= 1000.0 && s.to_ms <= 1100.0));
        assert!(
            spans.windows(2).all(|w| w[1].from_ms >= w[0].to_ms - 1e-9),
            "no overlap"
        );
    }

    #[test]
    fn test_per_note_cap_stops_counting_twice() {
        let note = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 10,
            pitch: 12,
            lyric: "Cap".to_string(),
            start_ms: 1000.0,
            duration_ms: 500.0,
            end_ms: 1500.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note.clone()],
                start_beat: 0,
                end_beat: 10,
                start_ms: 1000.0,
                end_ms: 1500.0,
            }],
        };

        let mut scorer = ScoreCalculator::new(&part);
        let ref_n = make_active_ref(&note, 0, 0);

        // Sing full 500 ms note
        let mut t = 1000.0;
        while t <= 1500.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_n.clone())));
            t += 10.0;
        }

        assert_eq!(scorer.score_accum.round() as u32, 10000);

        // Try singing for another 500 ms on the same note
        while t <= 2000.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref_n.clone())));
            t += 10.0;
        }

        assert_eq!(
            scorer.score_accum.round() as u32,
            10000,
            "Per-note cap prevents exceeding 10000"
        );
    }

    #[test]
    fn test_line_hit_ratio_and_best_line() {
        let note1 = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 10,
            pitch: 12,
            lyric: "First line".to_string(),
            start_ms: 1000.0,
            duration_ms: 1000.0,
            end_ms: 2000.0,
        };
        let note2 = Note {
            note_type: NoteType::Regular,
            start_beat: 10,
            duration_beats: 10,
            pitch: 14,
            lyric: "Second line".to_string(),
            start_ms: 2500.0,
            duration_ms: 1000.0,
            end_ms: 3500.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![
                Line {
                    notes: vec![note1.clone()],
                    start_beat: 0,
                    end_beat: 10,
                    start_ms: 1000.0,
                    end_ms: 2000.0,
                },
                Line {
                    notes: vec![note2.clone()],
                    start_beat: 10,
                    end_beat: 20,
                    start_ms: 2500.0,
                    end_ms: 3500.0,
                },
            ],
        };

        let mut scorer = ScoreCalculator::new(&part);
        let ref1 = make_active_ref(&note1, 0, 0);
        let ref2 = make_active_ref(&note2, 1, 0);

        // Line 1: Sing half (500 ms)
        let mut t = 1000.0;
        while t <= 1500.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref1.clone())));
            t += 10.0;
        }
        // Advance past line 1 end without hits
        let ended_lines1 = scorer.process_frame(&make_test_frame(2010.0, false, None));
        assert_eq!(ended_lines1.len(), 1);
        assert_eq!(ended_lines1[0].line_index, 0);
        assert!((ended_lines1[0].hit_ratio - 0.50).abs() < 0.05);

        // Line 2: Sing fully (1000 ms)
        let mut ended_lines2 = Vec::new();
        t = 2500.0;
        while t <= 3510.0 {
            let active = if t <= 3500.0 {
                Some(ref2.clone())
            } else {
                None
            };
            ended_lines2.extend(scorer.process_frame(&make_test_frame(t, t <= 3500.0, active)));
            t += 10.0;
        }
        assert_eq!(ended_lines2.len(), 1);
        assert_eq!(ended_lines2[0].line_index, 1);
        assert!((ended_lines2[0].hit_ratio - 1.0).abs() < 0.01);

        let best = scorer.best_line().expect("Should have best line");
        assert_eq!(best.line_index, 1);
        assert_eq!(best.text, "Second line");
        assert!((best.hit_ratio - 1.0).abs() < 0.01);
    }

    #[test]
    fn test_seek_backward_preserves_score_until_furthest_point() {
        let note1 = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 50,
            pitch: 12,
            lyric: "Line 1".to_string(),
            start_ms: 1000.0,
            duration_ms: 5000.0,
            end_ms: 6000.0,
        };
        let note2 = Note {
            note_type: NoteType::Regular,
            start_beat: 60,
            duration_beats: 20,
            pitch: 14,
            lyric: "Line 2".to_string(),
            start_ms: 7000.0,
            duration_ms: 2000.0,
            end_ms: 9000.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![
                Line {
                    notes: vec![note1.clone()],
                    start_beat: 0,
                    end_beat: 50,
                    start_ms: 1000.0,
                    end_ms: 6000.0,
                },
                Line {
                    notes: vec![note2.clone()],
                    start_beat: 60,
                    end_beat: 80,
                    start_ms: 7000.0,
                    end_ms: 9000.0,
                },
            ],
        };

        let mut scorer = ScoreCalculator::new(&part);
        let ref1 = make_active_ref(&note1, 0, 0);
        let ref2 = make_active_ref(&note2, 1, 0);

        // Sing Line 1 perfectly (1000..6000 ms)
        let mut t = 1000.0;
        while t <= 6000.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref1.clone())));
            t += 10.0;
        }

        let score_after_line1 = scorer.score_accum;
        assert!(score_after_line1 > 0.0);
        assert_eq!(scorer.furthest_ms, 6000.0);

        // Seek back 5 s (to 1000 ms)
        scorer.seek(1000.0);
        assert_eq!(
            scorer.furthest_ms, 6000.0,
            "Furthest point must remain at 6000 ms"
        );

        // Sing Line 1 again perfectly (1000..6000 ms)
        t = 1000.0;
        while t <= 6000.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref1.clone())));
            assert_eq!(
                scorer.score_accum, score_after_line1,
                "Score must remain unchanged below furthest point"
            );
            t += 10.0;
        }

        // Sing Line 2 past furthest point (7000..9000 ms)
        t = 7000.0;
        while t <= 9000.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref2.clone())));
            t += 10.0;
        }

        assert!(
            scorer.score_accum > score_after_line1,
            "Scoring must continue after passing furthest point"
        );
    }

    #[test]
    fn test_seek_forward_skips_notes_and_continues_scoring() {
        let note1 = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 10,
            pitch: 12,
            lyric: "Note 1".to_string(),
            start_ms: 1000.0,
            duration_ms: 1000.0,
            end_ms: 2000.0,
        };
        let note2 = Note {
            note_type: NoteType::Regular,
            start_beat: 20,
            duration_beats: 10,
            pitch: 14,
            lyric: "Note 2".to_string(),
            start_ms: 3000.0,
            duration_ms: 1000.0,
            end_ms: 4000.0,
        };
        let note3 = Note {
            note_type: NoteType::Regular,
            start_beat: 40,
            duration_beats: 10,
            pitch: 16,
            lyric: "Note 3".to_string(),
            start_ms: 5000.0,
            duration_ms: 1000.0,
            end_ms: 6000.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![
                Line {
                    notes: vec![note1.clone()],
                    start_beat: 0,
                    end_beat: 10,
                    start_ms: 1000.0,
                    end_ms: 2000.0,
                },
                Line {
                    notes: vec![note2.clone()],
                    start_beat: 20,
                    end_beat: 30,
                    start_ms: 3000.0,
                    end_ms: 4000.0,
                },
                Line {
                    notes: vec![note3.clone()],
                    start_beat: 40,
                    end_beat: 50,
                    start_ms: 5000.0,
                    end_ms: 6000.0,
                },
            ],
        };

        let mut scorer = ScoreCalculator::new(&part);
        let ref1 = make_active_ref(&note1, 0, 0);
        let ref3 = make_active_ref(&note3, 2, 0);

        // Sing Note 1
        let mut t = 1000.0;
        while t <= 2000.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref1.clone())));
            t += 10.0;
        }
        let score_after_1 = scorer.score_accum;
        assert_eq!(scorer.combo, 1);
        assert_eq!(scorer.regular_hits, 1);

        // Seek forward to 4500 ms (skipping Note 2)
        scorer.seek(4500.0);
        assert_eq!(scorer.furthest_ms, 4500.0);
        assert_eq!(scorer.combo, 0, "Combo must be reset on skipped note");
        assert_eq!(scorer.regular_total, 2, "Note 2 must be counted in total");
        assert_eq!(scorer.regular_hits, 1, "Skipped note must not count as hit");

        // Sing Note 3 (5000..6000 ms)
        t = 5000.0;
        while t <= 6000.0 {
            scorer.process_frame(&make_test_frame(t, true, Some(ref3.clone())));
            t += 10.0;
        }

        assert!(
            scorer.score_accum > score_after_1,
            "Scoring must continue after skipped notes"
        );
        assert_eq!(scorer.combo, 1, "Combo must resume");
        assert_eq!(scorer.regular_hits, 2);
        assert_eq!(scorer.regular_total, 3);
    }

    #[test]
    fn test_line_ended_below_furthest_point_produces_no_result() {
        let note1 = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 20,
            pitch: 12,
            lyric: "Line 1".to_string(),
            start_ms: 1000.0,
            duration_ms: 2000.0,
            end_ms: 3000.0,
        };
        let note2 = Note {
            note_type: NoteType::Regular,
            start_beat: 40,
            duration_beats: 20,
            pitch: 14,
            lyric: "Line 2".to_string(),
            start_ms: 5000.0,
            duration_ms: 2000.0,
            end_ms: 7000.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![
                Line {
                    notes: vec![note1.clone()],
                    start_beat: 0,
                    end_beat: 20,
                    start_ms: 1000.0,
                    end_ms: 3000.0,
                },
                Line {
                    notes: vec![note2.clone()],
                    start_beat: 40,
                    end_beat: 60,
                    start_ms: 5000.0,
                    end_ms: 7000.0,
                },
            ],
        };

        let mut scorer = ScoreCalculator::new(&part);
        let ref1 = make_active_ref(&note1, 0, 0);

        // Seek forward to 6000 ms without singing Line 1
        scorer.seek(6000.0);
        assert_eq!(scorer.furthest_ms, 6000.0);

        // Seek back to 500 ms
        scorer.seek(500.0);
        assert_eq!(scorer.furthest_ms, 6000.0);

        // Advance frames through Line 1 (1000..3010 ms)
        let mut ended_lines = Vec::new();
        let mut t = 1000.0;
        while t <= 3010.0 {
            ended_lines.extend(scorer.process_frame(&make_test_frame(t, true, Some(ref1.clone()))));
            t += 10.0;
        }

        // Line 1 ended at 3000 ms, which is below furthest_ms (6000 ms)
        assert!(
            ended_lines.is_empty(),
            "A line ended below furthest point must produce no line result"
        );
    }

    #[test]
    fn test_line_ratings_and_silent_line() {
        assert_eq!(LineRating::from_hit_ratio(0.49), None);
        assert_eq!(LineRating::from_hit_ratio(0.50), Some(LineRating::Good));
        assert_eq!(LineRating::from_hit_ratio(0.74), Some(LineRating::Good));
        assert_eq!(LineRating::from_hit_ratio(0.75), Some(LineRating::Great));
        assert_eq!(LineRating::from_hit_ratio(0.94), Some(LineRating::Great));
        assert_eq!(LineRating::from_hit_ratio(0.95), Some(LineRating::Perfect));
        assert_eq!(LineRating::from_hit_ratio(1.00), Some(LineRating::Perfect));

        // Test silent line tracking
        let note = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 10,
            pitch: 12,
            lyric: "SilentLine".to_string(),
            start_ms: 1000.0,
            duration_ms: 1000.0,
            end_ms: 2000.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note.clone()],
                start_beat: 0,
                end_beat: 10,
                start_ms: 1000.0,
                end_ms: 2000.0,
            }],
        };

        // Case 1: mic voiced nothing during line -> silent: true
        let mut scorer_silent = ScoreCalculator::new(&part);
        let mut t = 1000.0;
        let mut ended = Vec::new();
        while t <= 2010.0 {
            let mut frame = make_test_frame(t, false, None);
            frame.is_voicing = false;
            ended.extend(scorer_silent.process_frame(&frame));
            t += 10.0;
        }
        assert_eq!(ended.len(), 1);
        assert!(
            ended[0].silent,
            "Line with no voicing must have silent = true"
        );
        assert_eq!(ended[0].rating, None);

        // Case 2: mic voiced during line -> silent: false
        let mut scorer_voiced = ScoreCalculator::new(&part);
        t = 1000.0;
        ended.clear();
        while t <= 2010.0 {
            let mut frame = make_test_frame(t, false, None);
            frame.is_voicing = t == 1500.0; // voiced for 1 frame
            ended.extend(scorer_voiced.process_frame(&frame));
            t += 10.0;
        }
        assert_eq!(ended.len(), 1);
        assert!(
            !ended[0].silent,
            "Line with voicing must have silent = false"
        );
    }

    /// Plays `pattern` over one 1000 ms note in 10 ms frames: `H` a hit, `U` loud but no clear
    /// pitch, `O` sung off pitch, `S` silence. Returns the scorer and the note's credited ms.
    fn bridge_run(pattern: &str) -> (ScoreCalculator, f64) {
        let note = Note {
            note_type: NoteType::Regular,
            start_beat: 0,
            duration_beats: 10,
            pitch: 12,
            lyric: "Bridge".to_string(),
            start_ms: 1000.0,
            duration_ms: 1000.0,
            end_ms: 2000.0,
        };
        let part = SongPart {
            name: "Lead".to_string(),
            is_name_from_file: false,
            lines: vec![Line {
                notes: vec![note.clone()],
                start_beat: 0,
                end_beat: 10,
                start_ms: 1000.0,
                end_ms: 2000.0,
            }],
        };
        let mut scorer = ScoreCalculator::new(&part);
        let active = make_active_ref(&note, 0, 0);
        let mut first = make_test_frame(1000.0, false, None);
        first.is_voicing = false;
        scorer.process_frame(&first);
        for (i, c) in pattern.chars().enumerate() {
            let mut frame =
                make_test_frame(1010.0 + i as f64 * 10.0, c == 'H', Some(active.clone()));
            frame.is_voicing = matches!(c, 'H' | 'O');
            frame.rms = if c == 'S' { 0.0 } else { 0.05 };
            scorer.process_frame(&frame);
        }
        let credited = scorer.notes[0].credited_ms;
        (scorer, credited)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn test_bridge_credits_a_consonant_between_hits() {
        let (_, credited) = bridge_run(&format!(
            "{}{}{}",
            "H".repeat(10),
            "U".repeat(8),
            "H".repeat(10)
        ));
        assert!(close(credited, 280.0), "credited {credited}");
    }

    #[test]
    fn test_bridge_credits_a_consonant_before_a_run() {
        let (_, credited) = bridge_run(&format!("{}{}", "U".repeat(5), "H".repeat(10)));
        assert!(close(credited, 150.0), "credited {credited}");
    }

    #[test]
    fn test_bridge_keeps_the_fill_one_span() {
        // The run's fifth hit credits the consonant before it too: the frame shows both as one span.
        let (scorer, _) = bridge_run(&format!("{}{}", "U".repeat(5), "H".repeat(5)));
        let span = scorer.last_credit().expect("credit");
        assert!(close(span.to_ms - span.from_ms, 60.0), "span {span:?}");
    }

    #[test]
    fn test_bridge_reaches_only_bridge_ms() {
        let (_, after) = bridge_run(&format!("{}{}", "H".repeat(10), "U".repeat(30)));
        assert!(close(after, 100.0 + BRIDGE_MS), "after a run: {after}");
        let (_, before) = bridge_run(&format!("{}{}", "U".repeat(30), "H".repeat(10)));
        assert!(close(before, BRIDGE_MS + 100.0), "before a run: {before}");
    }

    #[test]
    fn test_bridge_needs_a_run_of_hits() {
        // Without a hit, or with hits that never make a run, unpitched singing earns nothing.
        let (_, none) = bridge_run(&"U".repeat(50));
        assert!(close(none, 0.0), "no hits: {none}");
        let short = "HHHUUUUU".repeat(6);
        let (_, credited) = bridge_run(&short);
        assert!(close(credited, 6.0 * 30.0), "short runs: {credited}");
    }

    #[test]
    fn test_bridge_stops_at_off_pitch_singing_and_silence() {
        let (_, off) = bridge_run(&format!("{}{}{}", "H".repeat(10), "OOO", "U".repeat(5)));
        assert!(close(off, 100.0), "after off pitch: {off}");
        let (_, silent) = bridge_run(&format!("{}{}{}", "U".repeat(5), "SSS", "H".repeat(10)));
        assert!(close(silent, 100.0), "across silence: {silent}");
    }

    #[test]
    fn test_bridge_starts_fresh_after_a_seek() {
        let (mut scorer, _) = bridge_run(&"H".repeat(10));
        scorer.seek(1105.0);
        let note = scorer.notes[0].clone();
        let active = ActiveNoteRef {
            part_index: 0,
            line_index: 0,
            note_index: 0,
            note_type: note.note_type,
            start_ms: note.start_ms,
            end_ms: note.end_ms,
            duration_ms: note.duration_ms,
            pitch: 12,
            lyric: "Bridge".to_string(),
        };
        let before = scorer.notes[0].credited_ms;
        for i in 0..5 {
            let mut frame = make_test_frame(1110.0 + i as f64 * 10.0, false, Some(active.clone()));
            frame.is_voicing = false;
            scorer.process_frame(&frame);
        }
        assert!(
            close(scorer.notes[0].credited_ms, before),
            "bridged across a seek"
        );
    }
}
