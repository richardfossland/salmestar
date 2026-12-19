//! Spillrunden: kobler lyd (`audio`) → poengøkt (`salmestar-core`) → storskjerm (`HostEvent`).
//!
//! Flyt:
//! 1. `game_list_songs` lister sanger i `songs-dev/` (bare i utviklingsbygg) og `~/SalmeStar/songs/`.
//! 2. `game_start` laster sangen, lager `ScoringSession`, åpner mikrofoner og starter en
//!    rundetråd. Avspillingen starter IKKE ennå.
//! 3. Storskjermen lytter på `HOST_EVENT` og kaller `host_ready`. Da sendes `SongLoaded` og
//!    gjeldende poeng (Tauri spiller ikke av hendelser på nytt), og første gang startes sangen.
//! 4. Rundetråden mater `PitchFrame`-er (vertsmikrofoner og falske sangere) inn i poengøkta og
//!    sender `HostEvent`-ene videre. Ved sangslutt sendes `Finished`.
//!
//! Enhetsvarsler fra lydmotoren (enhet borte/tilbake) sendes på `AUDIO_EVENT`.

use crate::audio::player::AudioEvent;
use crate::audio::{AudioEngine, AudioState};
use crossbeam_channel::{select, Receiver};
use salmestar_core::fake_singer::FakeSinger;
use salmestar_core::{load_song_dir, LoadedSong, ScoringSession, Titles};
use salmestar_protocol::{
    Difficulty, GameMode, HostEvent, Lane, MicSource, PitchFrame, Player, HOST_EVENT,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use ts_rs::TS;

/// Tauri-hendelsen for enhetsvarsler fra lydmotoren (`AudioEvent` som JSON).
pub const AUDIO_EVENT: &str = "salmestar://audio";

/// Hvor en spillers tonehøyde kommer fra i fase 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "apps/host/src/generated/")]
pub enum InputChoice {
    /// Mikrofon på verten: enhets-id fra `audio_list_inputs` og kanal 1..=N.
    Host { device_id: String, channel: u16 },
    /// Falsk sanger (testing uten mikrofon). `accuracy` 0–1.
    Fake { accuracy: f32, octave_shift: i32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "apps/host/src/generated/")]
pub struct PlayerSetup {
    pub id: String,
    pub name: String,
    pub color: String,
    pub avatar: String,
    /// Stemme i sangen (0, eller 0/1 ved duett).
    pub track_index: u32,
    pub latency_ms: f64,
    pub input: InputChoice,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "apps/host/src/generated/")]
pub struct StartRequest {
    /// Sangmappa, som i `SongSummary.dir`.
    pub song_dir: String,
    pub players: Vec<PlayerSetup>,
    pub difficulty: Difficulty,
    pub mode: GameMode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "apps/host/src/generated/")]
pub struct SongSummary {
    pub dir: String,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_ms: f64,
    /// Navn på stemmene (én, eller to ved duett).
    pub parts: Vec<String>,
}

/// Det som må sendes på nytt når storskjermen (re)kobler seg til.
#[derive(Default)]
pub struct Replay {
    song_loaded: Option<HostEvent>,
    scores: HashMap<String, HostEvent>,
    finished: Option<HostEvent>,
}

struct Round {
    stop: Arc<AtomicBool>,
    replay: Arc<Mutex<Replay>>,
    thread: Option<JoinHandle<()>>,
    mic_players: Vec<String>,
    started: bool,
}

#[derive(Default)]
pub struct GameState {
    round: Mutex<Option<Round>>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Mappene det letes etter sanger i.
fn song_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if cfg!(debug_assertions) {
        roots.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../songs-dev"));
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        roots.push(PathBuf::from(home).join("SalmeStar").join("songs"));
    }
    roots
}

/// Leser alle sangmapper under `roots`. Ugyldige mapper hoppes over (logges).
pub fn list_songs(roots: &[PathBuf]) -> Vec<SongSummary> {
    let mut out = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.join("song.txt").is_file())
            .collect();
        dirs.sort();
        for dir in dirs {
            match load_song_dir(&dir) {
                Ok(s) => out.push(summary(&s)),
                Err(e) => eprintln!("[spill] hopper over {}: {e}", dir.display()),
            }
        }
    }
    out
}

fn summary(s: &LoadedSong) -> SongSummary {
    SongSummary {
        dir: s.dir.to_string_lossy().into_owned(),
        id: s.meta.id.clone(),
        title: s.song.header.title.clone(),
        artist: s.song.header.artist.clone(),
        duration_ms: s.song.total_duration_ms,
        parts: s.song.parts.iter().map(|p| p.name.clone()).collect(),
    }
}

/// Gjør oppsettet om til `Lane`-er for poengøkta.
pub fn lanes_for(players: &[PlayerSetup]) -> Vec<Lane> {
    players
        .iter()
        .map(|p| Lane {
            player: Player {
                id: p.id.clone(),
                name: p.name.clone(),
                color: p.color.clone(),
                avatar: p.avatar.clone(),
                source: match &p.input {
                    InputChoice::Host { device_id, channel } => {
                        MicSource::Host { device: device_id.clone(), channel: *channel }
                    }
                    InputChoice::Fake { .. } => MicSource::Host { device: "falsk-sanger".into(), channel: 0 },
                },
                latency_ms: p.latency_ms,
                connected: true,
            },
            track_index: p.track_index,
        })
        .collect()
}

/// Falske sangere: ferdige frames som slippes inn etter hvert som sangklokka passerer dem.
pub struct FakeQueue {
    frames: Vec<PitchFrame>,
    next: usize,
}

impl FakeQueue {
    pub fn new(loaded: &LoadedSong, players: &[PlayerSetup]) -> Self {
        let mut frames: Vec<PitchFrame> = players
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match p.input {
                InputChoice::Fake { accuracy, octave_shift } => Some(
                    FakeSinger { accuracy, octave_shift, seed: 1 + i as u64, ..Default::default() }
                        .frames(&loaded.song, p.track_index as usize, &p.id),
                ),
                InputChoice::Host { .. } => None,
            })
            .flatten()
            .collect();
        frames.sort_by(|a, b| a.t.total_cmp(&b.t));
        Self { frames, next: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Frames med `t <= song_ms` som ikke er sluppet ennå.
    pub fn due(&mut self, song_ms: f64) -> &[PitchFrame] {
        let start = self.next;
        while self.next < self.frames.len() && self.frames[self.next].t <= song_ms {
            self.next += 1;
        }
        &self.frames[start..self.next]
    }
}

/// Sender hendelser videre og husker det som må spilles av på nytt.
fn publish(emit: &dyn Fn(&HostEvent), replay: &Mutex<Replay>, events: Vec<HostEvent>) {
    for ev in events {
        if let Ok(mut r) = replay.lock() {
            match &ev {
                HostEvent::Score { player_id, .. } => {
                    r.scores.insert(player_id.clone(), ev.clone());
                }
                HostEvent::Finished { .. } => r.finished = Some(ev.clone()),
                _ => {}
            }
        }
        emit(&ev);
    }
}

/// Rundetråden. Ren nok til å testes med egne kanaler og klokke.
#[allow(clippy::too_many_arguments)]
pub fn run_round(
    mut session: ScoringSession,
    mut fakes: FakeQueue,
    frames: Receiver<PitchFrame>,
    audio_events: Receiver<AudioEvent>,
    song_ms: &dyn Fn() -> f64,
    emit: &dyn Fn(&HostEvent),
    emit_audio: &dyn Fn(&AudioEvent),
    replay: &Mutex<Replay>,
    stop: &AtomicBool,
) {
    while !stop.load(Ordering::Relaxed) {
        select! {
            recv(frames) -> f => {
                if let Ok(f) = f {
                    publish(emit, replay, session.process_frame(&f));
                }
                // Ta resten som ligger klar uten å vente.
                while let Ok(f) = frames.try_recv() {
                    publish(emit, replay, session.process_frame(&f));
                }
            }
            recv(audio_events) -> e => match e {
                Ok(AudioEvent::SongEnded) => {
                    let events = session.finish();
                    if let Some(HostEvent::Finished { results }) = events.last() {
                        for r in results {
                            eprintln!("[spill] ferdig: {} fikk {} poeng ({})", r.player_id, r.score, r.title);
                        }
                    }
                    publish(emit, replay, events);
                    return;
                }
                Ok(other) => emit_audio(&other),
                Err(_) => return,
            },
            default(Duration::from_millis(10)) => {}
        }
        if !fakes.is_empty() {
            let now = song_ms();
            let due: Vec<PitchFrame> = fakes.due(now).to_vec();
            for f in &due {
                publish(emit, replay, session.process_frame(f));
            }
        }
    }
}

fn stop_round(engine: &AudioEngine, round: &mut Round) {
    round.stop.store(true, Ordering::Relaxed);
    engine.stop();
    for id in &round.mic_players {
        engine.close_input(id);
    }
    if let Some(t) = round.thread.take() {
        let _ = t.join();
    }
}

#[tauri::command]
pub fn game_list_songs() -> Vec<SongSummary> {
    list_songs(&song_roots())
}

#[tauri::command]
pub async fn game_start(
    app: AppHandle,
    audio: State<'_, AudioState>,
    game: State<'_, GameState>,
    request: StartRequest,
) -> Result<(), String> {
    let engine = audio.engine(&app)?;
    if request.players.is_empty() {
        return Err("Velg minst én spiller.".into());
    }
    // Stopp en runde som pågår.
    if let Some(mut old) = game.round.lock().map_err(err)?.take() {
        stop_round(&engine, &mut old);
    }

    let loaded = load_song_dir(&request.song_dir).map_err(err)?;
    let lanes = lanes_for(&request.players);
    let session = ScoringSession::new(
        loaded.song.clone(),
        &lanes,
        request.difficulty,
        request.mode,
        Titles::builtin(),
    )
    .map_err(err)?;
    let fakes = FakeQueue::new(&loaded, &request.players);

    let audio_path = loaded.audio_path();
    let eng = Arc::clone(&engine);
    tauri::async_runtime::spawn_blocking(move || eng.load_song(&audio_path))
        .await
        .map_err(err)?
        .map_err(|e| format!("{e:#}"))?;

    let mut mic_players = Vec::new();
    for p in &request.players {
        if let InputChoice::Host { device_id, channel } = &p.input {
            engine.open_input(&p.id, device_id, *channel).map_err(|e| format!("{}: {e:#}", p.name))?;
            mic_players.push(p.id.clone());
        }
    }

    let replay = Arc::new(Mutex::new(Replay {
        song_loaded: Some(HostEvent::SongLoaded { song: loaded.view(), lanes }),
        ..Default::default()
    }));
    let stop = Arc::new(AtomicBool::new(false));

    // Tøm det som ligger igjen fra forrige runde.
    let frames = engine.frames();
    let audio_events = engine.events();
    while frames.try_recv().is_ok() {}
    while audio_events.try_recv().is_ok() {}

    let thread = {
        let (replay, stop, engine, app) = (Arc::clone(&replay), Arc::clone(&stop), Arc::clone(&engine), app.clone());
        std::thread::Builder::new()
            .name("salmestar-runde".into())
            .spawn(move || {
                let app_audio = app.clone();
                run_round(
                    session,
                    fakes,
                    frames,
                    audio_events,
                    &|| engine.status().position_ms,
                    &|ev| {
                        let _ = app.emit(HOST_EVENT, ev);
                    },
                    &|ev| {
                        let _ = app_audio.emit(AUDIO_EVENT, ev);
                    },
                    &replay,
                    &stop,
                );
            })
            .map_err(err)?
    };

    eprintln!(
        "[spill] runde klar: «{}», {} spiller(e), {} mikrofon(er)",
        loaded.song.header.title,
        request.players.len(),
        mic_players.len()
    );
    *game.round.lock().map_err(err)? =
        Some(Round { stop, replay, thread: Some(thread), mic_players, started: false });
    Ok(())
}

#[tauri::command]
pub fn game_stop(app: AppHandle, audio: State<'_, AudioState>, game: State<'_, GameState>) -> Result<(), String> {
    let engine = audio.engine(&app)?;
    if let Some(mut round) = game.round.lock().map_err(err)?.take() {
        stop_round(&engine, &mut round);
    }
    Ok(())
}

/// Feil og diagnostikk fra storskjermen havner i vertsloggen (webvisningen har ingen egen konsoll i appen).
#[tauri::command]
pub fn host_log(level: String, message: String) {
    let clean: String = message.chars().filter(|c| !c.is_control() || *c == ' ').take(2000).collect();
    eprintln!("[skjerm:{level}] {clean}");
}

/// Storskjermen lytter nå. Send det den trenger, og start sangen første gang.
#[tauri::command]
pub fn host_ready(app: AppHandle, audio: State<'_, AudioState>, game: State<'_, GameState>) -> Result<(), String> {
    let mut guard = game.round.lock().map_err(err)?;
    let Some(round) = guard.as_mut() else { return Ok(()) };
    {
        let r = round.replay.lock().map_err(err)?;
        if let Some(ev) = &r.song_loaded {
            app.emit(HOST_EVENT, ev).map_err(err)?;
        }
        for ev in r.scores.values() {
            app.emit(HOST_EVENT, ev).map_err(err)?;
        }
        if let Some(ev) = &r.finished {
            app.emit(HOST_EVENT, ev).map_err(err)?;
        }
    }
    eprintln!("[spill] storskjermen er klar (start: {})", !round.started);
    if !round.started {
        round.started = true;
        audio.engine(&app)?.play().map_err(|e| format!("{e:#}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::{bounded, unbounded};
    use std::cell::RefCell;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../songs-dev")
    }

    fn fake_player(id: &str, track: u32, accuracy: f32) -> PlayerSetup {
        PlayerSetup {
            id: id.into(),
            name: id.into(),
            color: "#d4a017".into(),
            avatar: "orgel".into(),
            track_index: track,
            latency_ms: 0.0,
            input: InputChoice::Fake { accuracy, octave_shift: 0 },
        }
    }

    #[test]
    fn lists_the_three_dev_songs() {
        let songs = list_songs(&[root()]);
        let ids: Vec<_> = songs.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(songs.len(), 3, "{ids:?}");
        assert!(songs.iter().any(|s| s.parts.len() == 2), "duetten mangler");
    }

    #[test]
    fn start_request_json_shape() {
        let json = r##"{"songDir":"/x","difficulty":"medium","mode":"duel","players":[
            {"id":"p1","name":"Ola","color":"#fff","avatar":"orgel","trackIndex":0,"latencyMs":30,
             "input":{"kind":"host","deviceId":"in:0","channel":2}},
            {"id":"p2","name":"Kari","color":"#000","avatar":"due","trackIndex":0,"latencyMs":0,
             "input":{"kind":"fake","accuracy":0.9,"octaveShift":-12}}]}"##;
        let r: StartRequest = serde_json::from_str(json).unwrap();
        assert_eq!(r.players[0].input, InputChoice::Host { device_id: "in:0".into(), channel: 2 });
        assert_eq!(r.players[1].input, InputChoice::Fake { accuracy: 0.9, octave_shift: -12 });
    }

    /// Hele kjeden uten lydkort: sangklokke → falske sangere → poengøkt → HostEvent → Finished.
    fn play_through(song_id: &str, players: Vec<PlayerSetup>, mode: GameMode) -> Vec<HostEvent> {
        let loaded = load_song_dir(root().join(song_id)).unwrap();
        let lanes = lanes_for(&players);
        let session =
            ScoringSession::new(loaded.song.clone(), &lanes, Difficulty::Medium, mode, Titles::builtin()).unwrap();
        let fakes = FakeQueue::new(&loaded, &players);
        let (_ftx, frx) = bounded::<PitchFrame>(16);
        let (etx, erx) = unbounded::<AudioEvent>();
        let end = loaded.song.total_duration_ms + 500.0;
        let clock = RefCell::new(0.0_f64);
        let out = RefCell::new(Vec::new());
        let replay = Mutex::new(Replay::default());
        let stop = AtomicBool::new(false);
        run_round(
            session,
            fakes,
            frx,
            erx,
            &|| {
                // Hver runde i løkka flytter klokka 50 ms; ved slutten kommer SongEnded.
                let mut c = clock.borrow_mut();
                *c += 50.0;
                if *c > end {
                    let _ = etx.try_send(AudioEvent::SongEnded);
                }
                *c
            },
            &|ev| out.borrow_mut().push(ev.clone()),
            &|_| {},
            &replay,
            &stop,
        );
        assert!(replay.lock().unwrap().finished.is_some());
        out.into_inner()
    }

    fn final_scores(events: &[HostEvent]) -> HashMap<String, u32> {
        let Some(HostEvent::Finished { results }) = events.last() else { panic!("siste hendelse er ikke Finished") };
        results.iter().map(|r| (r.player_id.clone(), r.score)).collect()
    }

    #[test]
    fn perfect_fake_singer_gets_a_top_score_through_the_whole_chain() {
        let ev = play_through("skala-test", vec![fake_player("p1", 0, 1.0)], GameMode::Duel);
        assert!(ev.iter().any(|e| matches!(e, HostEvent::Pitch { hit: true, .. })));
        assert!(ev.iter().any(|e| matches!(e, HostEvent::LineRated { .. })));
        assert!(final_scores(&ev)["p1"] >= 9_500);
    }

    #[test]
    fn duet_scores_both_parts_and_better_singer_wins() {
        let ev = play_through(
            "duett-test",
            vec![fake_player("p1", 0, 1.0), fake_player("p2", 1, 0.3)],
            GameMode::Duel,
        );
        let s = final_scores(&ev);
        assert!(s["p1"] >= 9_000, "{s:?}");
        assert!(s["p2"] < s["p1"], "{s:?}");
    }

    #[test]
    fn stop_flag_ends_the_round_without_finished() {
        let loaded = load_song_dir(root().join("skala-test")).unwrap();
        let players = vec![fake_player("p1", 0, 1.0)];
        let session = ScoringSession::new(
            loaded.song.clone(),
            &lanes_for(&players),
            Difficulty::Medium,
            GameMode::Duel,
            Titles::builtin(),
        )
        .unwrap();
        let (_ftx, frx) = bounded::<PitchFrame>(1);
        let (_etx, erx) = unbounded::<AudioEvent>();
        let replay = Mutex::new(Replay::default());
        let stop = AtomicBool::new(true);
        run_round(session, FakeQueue::new(&loaded, &players), frx, erx, &|| 0.0, &|_| {}, &|_| {}, &replay, &stop);
        assert!(replay.lock().unwrap().finished.is_none());
    }
}
