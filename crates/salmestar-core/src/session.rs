//! `ScoringSession`: én per runde. Tar [`PitchFrame`] inn og gir [`HostEvent`] ut.
//! Ren logikk: ingen I/O, ingen tråder, ingen klokke. Tiden kommer fra `PitchFrame.t`.
//!
//! Bygger på Encore (`PitchPipeline` for aktiv note og stemmeport, `ScoreCalculator` for
//! tidskreditt, bro over korte hull og linjerangering). SalmeStar legger oppå:
//! tolerance i brøkdels halvtoner, 9 000 notepoeng (gylne dobbelt) + 1 000 linjebonus,
//! combo over 80 %, og allsang. Se `SCORING.md`.

use std::collections::{BTreeMap, HashSet};

use encore_core::pitch::note_name_static;
use encore_core::{
    midi_to_frequency, NoteType, PipelineConfig, PitchPipeline, PitchResult, ProcessedPitchFrame,
    ScoreCalculator, Song,
};
use salmestar_protocol::{
    Difficulty, GameMode, HostEvent, Lane, LineRating, PitchFrame, PlayerResult,
};

use crate::difficulty::{octave_free_distance, tolerance_semitones};
use crate::song_view::ULTRASTAR_TO_MIDI;
use crate::titles::Titles;

/// Poeng fordelt på noter, etter lengde (gylne noter teller dobbelt i vektingen).
pub const NOTE_POINTS: f64 = 9000.0;
/// Poeng fordelt på linjer. Hver linje gir full andel ved treff over [`LINE_FULL_BONUS_RATIO`].
pub const LINE_BONUS_POINTS: f64 = 1000.0;
pub const LINE_FULL_BONUS_RATIO: f64 = 0.9;
/// Vekt for gylne noter i notepoengene.
pub const GOLDEN_WEIGHT: f64 = 2.0;
/// En note over denne andelen treff øker combo; ellers nullstilles den.
pub const COMBO_RATIO: f64 = 0.8;
/// Allsang: rammer fra ulike mikrofoner slås sammen i bøtter av denne størrelsen (ms).
pub const SING_ALONG_SLOT_MS: f64 = 20.0;
/// Allsang: en mikrofon som ikke har levert noe på så lenge (sangtid, ms) i forhold til den
/// fremste, regnes som falt ut, og bøttene slutter å vente på den.
pub const SING_ALONG_STALL_MS: f64 = 300.0;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SessionError {
    #[error("runden trenger minst én spiller")]
    NoLanes,
    #[error("spiller «{0}» er med flere ganger")]
    DuplicatePlayer(String),
    #[error("spiller «{player}» skal synge stemme {track}, men sangen har bare {parts}")]
    NoSuchTrack {
        player: String,
        track: u32,
        parts: usize,
    },
    #[error(
        "allsang krever at alle synger samme stemme, men «{player}» har stemme {track} og «{first}» har stemme {first_track}"
    )]
    SingAlongTrackMismatch {
        player: String,
        track: u32,
        first: String,
        first_track: u32,
    },
}

/// Hvem som regner for en spiller: tonehøydekjeden og hvilket poengregnskap som får rammene.
struct Mic {
    player_id: String,
    pipeline: PitchPipeline,
    track: usize,
    /// Plassen i `Track::mic_last` (allsang).
    pos: usize,
}

/// Ett poengregnskap: én per spiller i konkurranse, ett felles i allsang.
struct Track {
    calc: ScoreCalculator,
    players: Vec<String>,
    /// Sum av vekter for alle noter som gir poeng.
    total_weight: f64,
    /// Linjer som kan gi bonus (har noter som gir poeng).
    scorable_lines: usize,
    line_bonus: f64,
    combo: u32,
    max_combo: u32,
    combo_cursor: usize,
    last_emitted: Option<(u32, u32)>,
    /// Allsang: rammer som venter på å slås sammen, per bøtte.
    pending: BTreeMap<i64, Vec<ProcessedPitchFrame>>,
    /// Allsang: sist sette sangtid (ms) per mikrofon, i lanerekkefølge. `None` = ikke levert ennå.
    mic_last: Vec<Option<f64>>,
    /// Allsang: første bøtte som ikke er mating ennå. Rammer før den kom for sent og kastes.
    next_slot: i64,
}

impl Track {
    fn new(song: &Song, part_index: usize, players: Vec<String>) -> Self {
        let calc = ScoreCalculator::new(&song.parts[part_index]);
        let total_weight = calc.notes.iter().map(note_weight).sum();
        let scorable_lines = calc.lines.iter().filter(|l| l.total_beats > 0).count();
        let players_len = players.len();
        Self {
            calc,
            players,
            total_weight,
            scorable_lines,
            line_bonus: 0.0,
            combo: 0,
            max_combo: 0,
            combo_cursor: 0,
            last_emitted: None,
            pending: BTreeMap::new(),
            mic_last: vec![None; players_len],
            next_slot: i64::MIN,
        }
    }

    fn score(&self) -> u32 {
        if self.total_weight <= 0.0 {
            return 0;
        }
        let earned: f64 = self
            .calc
            .notes
            .iter()
            .map(|n| note_weight(n) * (n.credited_ms / n.duration_ms.max(1e-9)).min(1.0))
            .sum();
        let points = NOTE_POINTS * earned / self.total_weight + self.line_bonus;
        points.round().clamp(0.0, 10_000.0) as u32
    }

    /// Mater en ferdig utvalgt ramme til Encore og samler linjer, combo og hendelser.
    fn feed(&mut self, frame: &ProcessedPitchFrame, events: &mut Vec<HostEvent>) {
        let ended = self.calc.process_frame(frame);
        self.after_calc(ended, events);
    }

    fn after_calc(&mut self, ended: Vec<encore_core::LineEndResult>, events: &mut Vec<HostEvent>) {
        self.update_combo();
        for line in ended {
            if self.calc.lines[line.line_index].total_beats == 0 {
                continue; // bare frie noter: ingenting å rangere
            }
            let ratio = f64::from(line.hit_ratio);
            if self.scorable_lines > 0 {
                self.line_bonus += LINE_BONUS_POINTS / self.scorable_lines as f64
                    * (ratio / LINE_FULL_BONUS_RATIO).min(1.0);
            }
            let rating = rate_line(line.hit_ratio, line.silent);
            for p in &self.players {
                events.push(HostEvent::LineRated {
                    player_id: p.clone(),
                    line_index: line.line_index as u32,
                    rating,
                });
            }
        }
        self.emit_score(events);
    }

    /// Combo: hver note som er ferdig, i rekkefølge. Frie noter teller ikke.
    fn update_combo(&mut self) {
        while let Some(n) = self.calc.notes.get(self.combo_cursor) {
            if !n.is_settled {
                break;
            }
            self.combo_cursor += 1;
            if n.note_type == NoteType::Freestyle {
                continue;
            }
            if n.credited_ms / n.duration_ms.max(1e-9) > COMBO_RATIO {
                self.combo += 1;
                self.max_combo = self.max_combo.max(self.combo);
            } else {
                self.combo = 0;
            }
        }
    }

    fn emit_score(&mut self, events: &mut Vec<HostEvent>) {
        let now = (self.score(), self.combo);
        if self.last_emitted != Some(now) {
            self.last_emitted = Some(now);
            for p in &self.players {
                events.push(HostEvent::Score {
                    player_id: p.clone(),
                    score: now.0,
                    combo: now.1,
                });
            }
        }
    }

    /// Allsang: tar imot en ramme fra mikrofon `pos` og mater det som er ferdig.
    ///
    /// En bøtte er ferdig når alle aktive mikrofoner har levert forbi den (hver mikrofon leverer
    /// i rekkefølge). Mikrofoner kommer med ulik forsinkelse og i klumper (mobil: pakker), så
    /// bøtta må vente på den som ligger lengst bak. En mikrofon som ligger mer enn
    /// `SING_ALONG_STALL_MS` bak den fremste (eller aldri har levert), er falt ut og ventes
    /// det ikke på. Rammene fra den, når de kommer, er for sene og kastes.
    fn add_sing_along(
        &mut self,
        pos: usize,
        frame: ProcessedPitchFrame,
        events: &mut Vec<HostEvent>,
    ) {
        let local = frame.mic_local_ms;
        let slot = (local / SING_ALONG_SLOT_MS).floor() as i64;
        let last = &mut self.mic_last[pos];
        *last = Some(last.map_or(local, |l| l.max(local)));
        if slot >= self.next_slot {
            self.pending.entry(slot).or_default().push(frame);
        }
        let front = self
            .mic_last
            .iter()
            .flatten()
            .fold(f64::MIN, |a, b| a.max(*b));
        let watermark = self
            .mic_last
            .iter()
            .map(|l| l.unwrap_or(0.0))
            .filter(|l| *l >= front - SING_ALONG_STALL_MS)
            .fold(f64::MAX, f64::min);
        self.flush_slots((watermark / SING_ALONG_SLOT_MS).floor() as i64, events);
    }

    /// Allsang: slå sammen alt som ligger i bøtter eldre enn `before` og mat Encore.
    fn flush_slots(&mut self, before: i64, events: &mut Vec<HostEvent>) {
        self.next_slot = self.next_slot.max(before);
        let due: Vec<i64> = self.pending.range(..before).map(|(k, _)| *k).collect();
        for slot in due {
            let frames = self.pending.remove(&slot).unwrap_or_default();
            if let Some(mut best) = best_frame(frames) {
                // Felles tid for bøtta, slik at Encore ser jevne steg.
                best.mic_local_ms = (slot + 1) as f64 * SING_ALONG_SLOT_MS;
                self.feed(&best, events);
            }
        }
    }
}

fn note_weight(n: &encore_core::scoring::TrackedNote) -> f64 {
    match n.note_type {
        NoteType::Freestyle => 0.0,
        NoteType::Golden | NoteType::RapGolden => GOLDEN_WEIGHT * f64::from(n.duration_beats),
        NoteType::Regular | NoteType::Rap => f64::from(n.duration_beats),
    }
}

fn rate_line(ratio: f32, silent: bool) -> LineRating {
    if silent {
        return LineRating::Poor;
    }
    match encore_core::LineRating::from_hit_ratio(ratio) {
        Some(encore_core::LineRating::Perfect) => LineRating::Perfect,
        Some(encore_core::LineRating::Great) => LineRating::Great,
        Some(encore_core::LineRating::Good) => LineRating::Good,
        None if ratio >= 0.25 => LineRating::Ok,
        None => LineRating::Poor,
    }
}

/// Beste ramme blant mikrofonene i én bøtte: treff først, så stemme, så ramme i en aktiv note,
/// så høyest volum (volumet teller for Encores bro over hull).
fn best_frame(frames: Vec<ProcessedPitchFrame>) -> Option<ProcessedPitchFrame> {
    frames.into_iter().max_by(|a, b| {
        let key = |f: &ProcessedPitchFrame| (f.is_hit, f.is_voicing, f.active_note.is_some());
        key(a).cmp(&key(b)).then(
            a.rms
                .partial_cmp(&b.rms)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    })
}

/// SalmeStar sin treffregel. Encore rundet tonen til hele halvtoner og la til ett halvtone på
/// innsatsen; her måles den brøkdelte tonen mot noten, oktavfritt, med toleransen som gitt.
/// Rap krever bare stemme. Frie noter gir ikke poeng og tegnes ikke som treff.
fn is_hit(frame: &ProcessedPitchFrame, tolerance: f32) -> bool {
    let Some(note) = &frame.active_note else {
        return false;
    };
    if !frame.is_voicing {
        return false;
    }
    match note.note_type {
        NoteType::Freestyle => false,
        NoteType::Rap | NoteType::RapGolden => true,
        NoteType::Regular | NoteType::Golden => {
            octave_free_distance(frame.filtered_midi, (note.pitch + ULTRASTAR_TO_MIDI) as f32)
                <= tolerance
        }
    }
}

fn pitch_result(frame: &PitchFrame, midi: f32) -> PitchResult {
    let semitone = midi.round() as i32;
    PitchResult {
        frequency: midi_to_frequency(midi),
        clarity: frame.clarity,
        rms: frame.rms,
        midi_note: midi,
        semitone,
        cents_offset: (midi - semitone as f32) * 100.0,
        note_name: note_name_static(semitone),
        timestamp_ms: Some(frame.t),
    }
}

pub struct ScoringSession {
    song: Song,
    tolerance: f32,
    sing_along: bool,
    titles: Titles,
    mics: Vec<Mic>,
    tracks: Vec<Track>,
    finished: bool,
}

impl ScoringSession {
    /// `lanes`: hvem som synger hvilken stemme. I allsang (`GameMode::SingAlong`) deler alle
    /// ett felles poengregnskap og må synge samme stemme (ellers `SingAlongTrackMismatch`);
    /// ellers har hver spiller sitt eget.
    pub fn new(
        song: Song,
        lanes: &[Lane],
        difficulty: Difficulty,
        mode: GameMode,
        titles: Titles,
    ) -> Result<Self, SessionError> {
        if lanes.is_empty() {
            return Err(SessionError::NoLanes);
        }
        let mut seen = HashSet::new();
        for lane in lanes {
            if !seen.insert(lane.player.id.as_str()) {
                return Err(SessionError::DuplicatePlayer(lane.player.id.clone()));
            }
            if lane.track_index as usize >= song.parts.len() {
                return Err(SessionError::NoSuchTrack {
                    player: lane.player.id.clone(),
                    track: lane.track_index,
                    parts: song.parts.len(),
                });
            }
        }
        let sing_along = mode == GameMode::SingAlong;
        if sing_along {
            let first = &lanes[0];
            if let Some(other) = lanes.iter().find(|l| l.track_index != first.track_index) {
                return Err(SessionError::SingAlongTrackMismatch {
                    player: other.player.id.clone(),
                    track: other.track_index,
                    first: first.player.id.clone(),
                    first_track: first.track_index,
                });
            }
        }
        let mut tracks = Vec::new();
        let mut mics = Vec::new();
        if sing_along {
            let part = lanes[0].track_index as usize;
            tracks.push(Track::new(
                &song,
                part,
                lanes.iter().map(|l| l.player.id.clone()).collect(),
            ));
        }
        for (pos, lane) in lanes.iter().enumerate() {
            let part_index = if sing_along {
                lanes[0].track_index
            } else {
                lane.track_index
            } as usize;
            if !sing_along {
                tracks.push(Track::new(&song, part_index, vec![lane.player.id.clone()]));
            }
            let config = PipelineConfig {
                mic_latency_ms: lane.player.latency_ms,
                octave_tolerance: true,
                // Treffregelen er SalmeStars egen (`is_hit`); denne brukes ikke.
                tolerance: tolerance_semitones(difficulty),
                allow_onset_scoop: false,
                part_index,
            };
            mics.push(Mic {
                player_id: lane.player.id.clone(),
                pipeline: PitchPipeline::new(config),
                track: if sing_along { 0 } else { tracks.len() - 1 },
                pos,
            });
        }
        Ok(Self {
            song,
            tolerance: tolerance_semitones(difficulty),
            sing_along,
            titles,
            mics,
            tracks,
            finished: false,
        })
    }

    /// Oppdaterer inngangsforsinkelsen etter kalibrering.
    pub fn set_latency(&mut self, player_id: &str, latency_ms: f64) {
        if let Some(m) = self.mics.iter_mut().find(|m| m.player_id == player_id) {
            m.pipeline.config.mic_latency_ms = latency_ms;
        }
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Nåværende poengsum for en spiller (felles i allsang).
    pub fn score_of(&self, player_id: &str) -> Option<u32> {
        let mic = self.mics.iter().find(|m| m.player_id == player_id)?;
        Some(self.tracks[mic.track].score())
    }

    pub fn combo_of(&self, player_id: &str) -> Option<u32> {
        let mic = self.mics.iter().find(|m| m.player_id == player_id)?;
        Some(self.tracks[mic.track].combo)
    }

    pub fn max_combo_of(&self, player_id: &str) -> Option<u32> {
        let mic = self.mics.iter().find(|m| m.player_id == player_id)?;
        Some(self.tracks[mic.track].max_combo)
    }

    /// Tar imot én ramme. `frame.t` er vertens sangklokke; spillerens `latency_ms` trekkes fra her.
    /// Ukjente spillere og rammer etter `finish` gir ingen hendelser.
    pub fn process_frame(&mut self, frame: &PitchFrame) -> Vec<HostEvent> {
        let mut events = Vec::new();
        if self.finished {
            return events;
        }
        let Some(mic) = self
            .mics
            .iter_mut()
            .find(|m| m.player_id == frame.player_id)
        else {
            return events;
        };
        let pitch = frame
            .midi
            .filter(|m| m.is_finite())
            .map(|m| pitch_result(frame, m));
        let mut processed = mic.pipeline.process_frame_with_level(
            pitch.as_ref(),
            Some(frame.rms),
            frame.t,
            Some(&self.song),
        );
        processed.is_hit = is_hit(&processed, self.tolerance);

        events.push(HostEvent::Pitch {
            player_id: mic.player_id.clone(),
            song_ms: processed.mic_local_ms,
            // Oktaven er allerede flyttet inn til notebjelken (`display_pitch` er i UltraStar-tone).
            midi: processed
                .is_voicing
                .then_some(processed.display_pitch + ULTRASTAR_TO_MIDI as f32),
            hit: processed.is_hit,
        });

        let track = &mut self.tracks[mic.track];
        if self.sing_along {
            track.add_sing_along(mic.pos, processed, &mut events);
        } else {
            track.feed(&processed, &mut events);
        }
        events
    }

    /// Sangen er slutt: gjør opp resten og gir `Finished`. Kan kalles flere ganger; bare første gir hendelser.
    pub fn finish(&mut self) -> Vec<HostEvent> {
        let mut events = Vec::new();
        if self.finished {
            return events;
        }
        self.finished = true;
        for track in &mut self.tracks {
            track.flush_slots(i64::MAX, &mut events);
            let ended = track.calc.settle_all();
            track.after_calc(ended, &mut events);
        }
        let results = self
            .mics
            .iter()
            .map(|m| {
                let score = self.tracks[m.track].score();
                PlayerResult {
                    player_id: m.player_id.clone(),
                    score,
                    title: self.titles.title_for(score).to_string(),
                }
            })
            .collect();
        events.push(HostEvent::Finished { results });
        events
    }
}
