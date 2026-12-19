//! Poeng i nettleseren: `ScoringSession` fra `salmestar-core` som WebAssembly.
//!
//! To lag:
//! - [`Engine`]: ren Rust uten wasm-bindgen. Eier en `ScoringSession` og en kø med frames, og
//!   kan testes direkte på vertsmaskinen.
//! - [`WasmSession`]: tynt wasm-bindgen-skall som snakker JSON-strenger. Hendelsene har akkurat
//!   de samme typene (`HostEvent`) som Tauri sender.
//!
//! Flyt: `new` → `song_loaded_json` (første hendelse til skjermen) → `push_frame(s)` etter hvert
//! som frames kommer fra mikrofon eller relé → `tick(t)` med sangklokka gir hendelsene for alle
//! frames med `t` ≤ klokka → `finish` ved sangslutt.

use salmestar_core::encore_core::parse_ultrastar_txt;
use salmestar_core::fake_singer::FakeSinger;
use salmestar_core::protocol::{Difficulty, GameMode, HostEvent, Lane, PitchFrame};
use salmestar_core::{song_view, SalmeStarMeta, ScoringSession, Titles};
use wasm_bindgen::prelude::*;

/// Oppsettet for en runde. JSON fra verten (`camelCase`).
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundConfig {
    pub lanes: Vec<Lane>,
    pub difficulty: Difficulty,
    pub mode: GameMode,
}

/// Ren kjerne: sang + `ScoringSession` + kø med frames som venter på sangklokka.
pub struct Engine {
    session: ScoringSession,
    song_loaded: HostEvent,
    /// Frames som ikke er nådd av klokka ennå.
    queue: Vec<PitchFrame>,
    /// Sangklokka ved siste `tick`.
    last_tick_ms: f64,
    /// Se [`MAX_FUTURE_MS`]. Uendelig i simuleringer der hele sangen legges i køen på forhånd.
    future_limit_ms: f64,
}

/// Frames stemplet lenger fram enn dette (ms) foran sangklokka forkastes (feil klokkesynk
/// eller en mobil som jukser), så køen ikke vokser og alt havner på `finish`.
pub const MAX_FUTURE_MS: f64 = 5_000.0;
/// Øvre grense for køen. Fire mobiler à 50 frames/s er 200 frames i sekundet.
pub const MAX_QUEUE: usize = 20_000;

impl Engine {
    /// `song_txt`: UltraStar-teksten uendret. `meta_json`: `salmestar.json`. `config_json`: [`RoundConfig`].
    pub fn new(song_txt: &str, meta_json: &str, config_json: &str) -> Result<Self, String> {
        let song = parse_ultrastar_txt(song_txt).map_err(|e| format!("song.txt: {e}"))?;
        let meta = SalmeStarMeta::from_json(meta_json).map_err(|e| e.to_string())?;
        let config: RoundConfig =
            serde_json::from_str(config_json).map_err(|e| format!("rundeoppsett: {e}"))?;
        let view = song_view(&song, &meta.id, &meta.theme);
        let session = ScoringSession::new(
            song,
            &config.lanes,
            config.difficulty,
            config.mode,
            Titles::builtin(),
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            session,
            song_loaded: HostEvent::SongLoaded {
                song: view,
                lanes: config.lanes,
            },
            queue: Vec::new(),
            last_tick_ms: 0.0,
            future_limit_ms: MAX_FUTURE_MS,
        })
    }

    /// Første hendelse til skjermen.
    pub fn song_loaded(&self) -> &HostEvent {
        &self.song_loaded
    }

    /// Legger en frame i køen. Frames med ugyldig tid, langt fram i tid, eller når køen er
    /// full, forkastes stille.
    pub fn push_frame(&mut self, frame: PitchFrame) {
        if !frame.t.is_finite()
            || frame.t > self.last_tick_ms + self.future_limit_ms
            || self.queue.len() >= MAX_QUEUE
        {
            return;
        }
        self.queue.push(frame);
    }

    /// Slår av grensen for frames langt fram i tid. Bare for tester og simuleringer der hele
    /// sangens frames legges i køen før klokka går; aldri for frames fra nettet.
    pub fn allow_future_frames(&mut self) {
        self.future_limit_ms = f64::INFINITY;
    }

    pub fn set_latency(&mut self, player_id: &str, latency_ms: f64) {
        self.session.set_latency(player_id, latency_ms);
    }

    /// Behandler alle køede frames med `t <= song_ms`, i tidsrekkefølge (stabilt per spiller),
    /// og gir hendelsene. Sangklokka sendes ikke ut her; det er skjermens egen sak (`Tick`).
    pub fn tick(&mut self, song_ms: f64) -> Vec<HostEvent> {
        if song_ms.is_finite() && song_ms > self.last_tick_ms {
            self.last_tick_ms = song_ms;
        }
        if self.queue.is_empty() {
            return Vec::new();
        }
        let (mut due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.queue)
            .into_iter()
            .partition(|f| f.t <= song_ms);
        self.queue = later;
        due.sort_by(|a, b| a.t.total_cmp(&b.t));
        let mut events = Vec::new();
        for f in &due {
            events.extend(self.session.process_frame(f));
        }
        events
    }

    /// Sangen er slutt: tar resten av køen, så `finish`. Bare første kall gir hendelser.
    pub fn finish(&mut self) -> Vec<HostEvent> {
        let mut events = self.tick(f64::INFINITY);
        events.extend(self.session.finish());
        events
    }

    pub fn is_finished(&self) -> bool {
        self.session.is_finished()
    }

    pub fn score_of(&self, player_id: &str) -> Option<u32> {
        self.session.score_of(player_id)
    }
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<String, JsError> {
    serde_json::to_string(value).map_err(|e| JsError::new(&e.to_string()))
}

/// Frames fra den falske sangeren i `salmestar-core`, som JSON (`PitchFrame[]`). For utvikling og
/// felles tester: samme frames kan sendes gjennom Rust direkte og gjennom WASM.
pub fn fake_frames(
    song_txt: &str,
    part_index: usize,
    player_id: &str,
    accuracy: f32,
    late_ms: f64,
    seed: u64,
) -> Result<Vec<PitchFrame>, String> {
    let song = parse_ultrastar_txt(song_txt).map_err(|e| format!("song.txt: {e}"))?;
    let singer = FakeSinger {
        accuracy,
        late_ms,
        seed,
        ..Default::default()
    };
    Ok(singer.frames(&song, part_index, player_id))
}

/// wasm-bindgen-skallet. Alt inn og ut er JSON-strenger.
/// `fake_frames` som JSON-streng.
#[wasm_bindgen(js_name = fakeFramesJson)]
pub fn fake_frames_json(
    song_txt: &str,
    part_index: u32,
    player_id: &str,
    accuracy: f32,
    late_ms: f64,
    seed: u32,
) -> Result<String, JsError> {
    let frames = fake_frames(
        song_txt,
        part_index as usize,
        player_id,
        accuracy,
        late_ms,
        u64::from(seed),
    )
    .map_err(|e| JsError::new(&e))?;
    to_json(&frames)
}

#[wasm_bindgen]
pub struct WasmSession {
    engine: Engine,
}

#[wasm_bindgen]
impl WasmSession {
    #[wasm_bindgen(constructor)]
    pub fn new(song_txt: &str, meta_json: &str, config_json: &str) -> Result<WasmSession, JsError> {
        Engine::new(song_txt, meta_json, config_json)
            .map(|engine| WasmSession { engine })
            .map_err(|e| JsError::new(&e))
    }

    /// `HostEvent::SongLoaded` som JSON.
    #[wasm_bindgen(js_name = songLoadedJson)]
    pub fn song_loaded_json(&self) -> Result<String, JsError> {
        to_json(self.engine.song_loaded())
    }

    /// Én `PitchFrame` som JSON.
    #[wasm_bindgen(js_name = pushFrame)]
    pub fn push_frame(&mut self, frame_json: &str) -> Result<(), JsError> {
        let frame: PitchFrame =
            serde_json::from_str(frame_json).map_err(|e| JsError::new(&format!("frame: {e}")))?;
        self.engine.push_frame(frame);
        Ok(())
    }

    /// En tabell av `PitchFrame` som JSON (mobilpakker).
    #[wasm_bindgen(js_name = pushFrames)]
    pub fn push_frames(&mut self, frames_json: &str) -> Result<(), JsError> {
        let frames: Vec<PitchFrame> =
            serde_json::from_str(frames_json).map_err(|e| JsError::new(&format!("frames: {e}")))?;
        for f in frames {
            self.engine.push_frame(f);
        }
        Ok(())
    }

    #[wasm_bindgen(js_name = setLatency)]
    pub fn set_latency(&mut self, player_id: &str, latency_ms: f64) {
        self.engine.set_latency(player_id, latency_ms);
    }

    /// Tabell av `HostEvent` som JSON for alle frames med `t <= song_ms`.
    pub fn tick(&mut self, song_ms: f64) -> Result<String, JsError> {
        to_json(&self.engine.tick(song_ms))
    }

    /// Tabell av `HostEvent` som JSON, avsluttet med `Finished`.
    pub fn finish(&mut self) -> Result<String, JsError> {
        to_json(&self.engine.finish())
    }

    #[wasm_bindgen(js_name = isFinished)]
    pub fn is_finished(&self) -> bool {
        self.engine.is_finished()
    }

    /// Poengsum nå, eller `undefined` for ukjent spiller.
    #[wasm_bindgen(js_name = scoreOf)]
    pub fn score_of(&self, player_id: &str) -> Option<u32> {
        self.engine.score_of(player_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use salmestar_core::fake_singer::FakeSinger;
    use salmestar_core::protocol::{MicSource, Player};
    use std::path::PathBuf;

    fn dev_song(id: &str) -> (String, String) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../songs-dev")
            .join(id);
        (
            std::fs::read_to_string(dir.join("song.txt")).unwrap(),
            std::fs::read_to_string(dir.join("salmestar.json")).unwrap(),
        )
    }

    fn lane(id: &str, track: u32) -> Lane {
        Lane {
            player: Player {
                id: id.into(),
                name: id.into(),
                color: "#d4a017".into(),
                avatar: "orgel".into(),
                source: MicSource::Host {
                    device: "falsk-sanger".into(),
                    channel: 0,
                },
                latency_ms: 0.0,
                connected: true,
            },
            track_index: track,
        }
    }

    fn config(lanes: &[Lane]) -> String {
        serde_json::json!({ "lanes": lanes, "difficulty": "medium", "mode": "duel" }).to_string()
    }

    fn perfect() -> FakeSinger {
        FakeSinger {
            accuracy: 1.0,
            late_ms: 0.0,
            ..Default::default()
        }
    }

    fn finals(events: &[HostEvent]) -> Vec<(String, u32)> {
        match events.last() {
            Some(HostEvent::Finished { results }) => results
                .iter()
                .map(|r| (r.player_id.clone(), r.score))
                .collect(),
            other => panic!("siste hendelse er ikke Finished: {other:?}"),
        }
    }

    /// Samme frames rett gjennom `ScoringSession` (slik Tauri gjør) og gjennom `Engine` (slik
    /// WASM gjør) gir lik poengsum og identiske hendelser.
    #[test]
    fn engine_matches_scoring_session_directly() {
        let (txt, meta) = dev_song("duett-test");
        let lanes = [lane("p1", 0), lane("p2", 1)];
        let song = parse_ultrastar_txt(&txt).unwrap();
        let mut frames: Vec<PitchFrame> = (0..2)
            .flat_map(|i| perfect().frames(&song, i, &lanes[i].player.id))
            .collect();
        frames.sort_by(|a, b| a.t.total_cmp(&b.t));

        let mut direct = ScoringSession::new(
            song.clone(),
            &lanes,
            Difficulty::Medium,
            GameMode::Duel,
            Titles::builtin(),
        )
        .unwrap();
        let mut direct_events = Vec::new();
        for f in &frames {
            direct_events.extend(direct.process_frame(f));
        }
        direct_events.extend(direct.finish());

        let mut engine = Engine::new(&txt, &meta, &config(&lanes)).unwrap();
        engine.allow_future_frames();
        let mut wasm_events = Vec::new();
        for f in &frames {
            engine.push_frame(f.clone());
        }
        // Klokka går i 16 ms-steg som på skjermen.
        let end = song.total_duration_ms + 500.0;
        let mut t = 0.0;
        while t < end {
            wasm_events.extend(engine.tick(t));
            t += 16.0;
        }
        wasm_events.extend(engine.finish());

        assert_eq!(finals(&direct_events), finals(&wasm_events));
        assert_eq!(direct_events, wasm_events);
    }

    #[test]
    fn duet_with_perfect_singers_gets_full_marks() {
        let (txt, meta) = dev_song("duett-test");
        let lanes = [lane("p1", 0), lane("p2", 1)];
        let song = parse_ultrastar_txt(&txt).unwrap();
        let mut engine = Engine::new(&txt, &meta, &config(&lanes)).unwrap();
        engine.allow_future_frames();
        for (i, lane) in lanes.iter().enumerate() {
            for f in perfect().frames(&song, i, &lane.player.id) {
                engine.push_frame(f);
            }
        }
        let events = engine.finish();
        assert_eq!(
            finals(&events),
            vec![("p1".to_string(), 10_000), ("p2".to_string(), 10_000)]
        );
    }

    /// Pinnet fasit som WASM-testen i `apps/host` (webFeed.wasm.test.ts) også må gi.
    pub const PINNED_DUET: [(&str, u32); 2] = [("p1", PINNED_P1), ("p2", PINNED_P2)];
    pub const PINNED_P1: u32 = 8352;
    pub const PINNED_P2: u32 = 5019;

    #[test]
    fn pinned_imperfect_duet_score() {
        let (txt, meta) = dev_song("duett-test");
        let lanes = [lane("p1", 0), lane("p2", 1)];
        let mut engine = Engine::new(&txt, &meta, &config(&lanes)).unwrap();
        engine.allow_future_frames();
        for (i, acc) in [0.7_f32, 0.4].into_iter().enumerate() {
            for f in fake_frames(&txt, i, &lanes[i].player.id, acc, 40.0, 3 + i as u64).unwrap() {
                engine.push_frame(f);
            }
        }
        let got = finals(&engine.finish());
        let want: Vec<(String, u32)> = PINNED_DUET
            .iter()
            .map(|(p, s)| (p.to_string(), *s))
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn tick_holds_back_frames_from_the_future() {
        let (txt, meta) = dev_song("skala-test");
        let lanes = [lane("p1", 0)];
        let mut engine = Engine::new(&txt, &meta, &config(&lanes)).unwrap();
        engine.push_frame(PitchFrame {
            player_id: "p1".into(),
            t: 5000.0,
            midi: Some(60.0),
            clarity: 0.9,
            rms: 0.2,
        });
        assert!(engine.tick(1000.0).is_empty());
        assert!(!engine.tick(5000.0).is_empty());
    }

    #[test]
    fn bad_input_gives_errors_not_panics() {
        let (txt, meta) = dev_song("skala-test");
        assert!(Engine::new("ikke en sang", &meta, "{}").is_err());
        assert!(Engine::new(&txt, "{}", "{}").is_err());
        assert!(Engine::new(&txt, &meta, "{}").is_err());
        assert!(Engine::new(&txt, &meta, &config(&[])).is_err());
    }

    #[test]
    fn song_loaded_is_the_first_event() {
        let (txt, meta) = dev_song("skala-test");
        let engine = Engine::new(&txt, &meta, &config(&[lane("p1", 0)])).unwrap();
        assert!(matches!(engine.song_loaded(), HostEvent::SongLoaded { .. }));
    }

    #[test]
    fn frames_far_ahead_of_the_clock_are_dropped() {
        let (txt, meta) = dev_song("skala-test");
        let lanes = [lane("p1", 0)];
        let mut engine = Engine::new(&txt, &meta, &config(&lanes)).unwrap();
        let frame = |t: f64| PitchFrame { player_id: "p1".into(), t, midi: Some(60.0), clarity: 0.9, rms: 0.2 };
        engine.push_frame(frame(MAX_FUTURE_MS + 1.0));
        engine.push_frame(frame(f64::NAN));
        assert!(engine.queue.is_empty(), "for langt fram eller ugyldig tid skal forkastes");
        engine.push_frame(frame(MAX_FUTURE_MS - 1.0));
        assert_eq!(engine.queue.len(), 1);
        engine.tick(10_000.0);
        engine.push_frame(frame(10_000.0 + MAX_FUTURE_MS - 1.0));
        assert_eq!(engine.queue.len(), 1, "grensen følger klokka");
    }
}
