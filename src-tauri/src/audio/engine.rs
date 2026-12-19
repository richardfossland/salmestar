//! `AudioEngine`: ett håndtak for avspilling, mikrofoner og klokke.
//!
//! cpal-strømmer kan ikke flyttes mellom tråder (`cpal::Stream` er `!Send`), så en egen
//! kontrolltråd eier utgangsstrømmen og alle inngangsstrømmer. Alt annet snakker med lydtråden
//! gjennom atomics og kanaler (se `player.rs`), og med kontrolltråden gjennom [`Cmd`].
//!
//! Kontrolltråden våkner minst hvert 25. ms. Hver gang:
//! - tar den imot kommandoer (åpne/lukke mikrofon),
//! - frigjør det lydtråden leverer tilbake (gamle sanger, ferdige mikrofoner),
//! - sender videre `SongEnded` fra lydtråden til de som lytter på [`AudioEngine::events`],
//! - og passer på enhetene (`OutputSupervisor`, `InputManager::supervise`), se `output.rs`.

use super::clock::{now_ns, SongClock};
use super::decode;
use super::input::{CpalSource, DeviceSource, InputDeviceInfo, InputManager};
use super::output::{CpalOutput, NullOutput, OutputSource, OutputStatus, OutputSupervisor, RendererFactory};
use super::player::{AudioEvent, Controls, Renderer, Song};
use super::ticker::{spawn_ticker, EventSink};
use anyhow::{anyhow, bail, Context, Result};
use crossbeam_channel::{bounded, unbounded, Receiver, Sender, TrySendError};
use salmestar_protocol::PitchFrame;
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Settes `SALMESTAR_NULL_AUDIO=1`, åpnes ingen lydutgang. Klokka går i sanntid likevel.
/// Brukes av tester og på maskiner uten lydkort.
pub const NULL_AUDIO_ENV: &str = "SALMESTAR_NULL_AUDIO";

/// Hvor ofte kontrolltråden ser etter ting.
const CONTROL_PERIOD: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SongInfo {
    pub path: String,
    pub duration_ms: f64,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioStatus {
    pub loaded: bool,
    pub playing: bool,
    pub ended: bool,
    pub position_ms: f64,
    pub duration_ms: f64,
    /// Navnet på utgangsenheten, eller «ingen lydutgang».
    pub output: String,
    pub output_sample_rate: u32,
    /// `Some` (norsk tekst) så lenge lydutgangen mangler. Klokka står da stille.
    pub output_error: Option<String>,
    pub song: Option<SongInfo>,
}

enum Cmd {
    OpenInput { player_id: String, device_id: String, channel: u16, reply: Sender<Result<()>> },
    CloseInput { player_id: String },
    Shutdown,
}

pub struct AudioEngine {
    cmd_tx: Sender<Cmd>,
    controls: Arc<Controls>,
    clock: Arc<SongClock>,
    song_tx: Sender<Arc<Song>>,
    /// Bare til å kaste en gammel sang som står i veien når køen er full.
    song_rx: Receiver<Arc<Song>>,
    frames_rx: Receiver<PitchFrame>,
    events_rx: Receiver<AudioEvent>,
    song: Mutex<Option<SongInfo>>,
    current_song: Arc<Mutex<Option<Arc<Song>>>>,
    duration_bits: Arc<AtomicU64>,
    output: Arc<Mutex<OutputStatus>>,
    stop: Arc<AtomicBool>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl AudioEngine {
    /// Starter lydutgang, kontrolltråd og tick-tråd. `sink` får alle `HostEvent`-er (Tick).
    /// Mangler lydutgangen, starter motoren likevel: `status().output_error` sier hvorfor, en
    /// `DeviceLost` ligger i `events()`, og utgangen åpnes av seg selv når den dukker opp.
    pub fn new(sink: EventSink) -> Result<Self> {
        let want_null = std::env::var(NULL_AUDIO_ENV).is_ok_and(|v| !v.is_empty() && v != "0");
        let output: Box<dyn OutputSource> = if want_null { Box::new(NullOutput) } else { Box::new(CpalOutput) };
        Self::with_sources(sink, output, Box::new(CpalSource))
    }

    /// Som [`AudioEngine::new`], men med egne kilder for enheter (tester).
    pub fn with_sources(
        sink: EventSink,
        output_source: Box<dyn OutputSource>,
        input_source: Box<dyn DeviceSource>,
    ) -> Result<Self> {
        let _ = now_ns(); // fest tidsbasen før noe annet
        let controls = Arc::new(Controls::default());
        let clock = Arc::new(SongClock::default());
        let (song_tx, song_rx) = bounded::<Arc<Song>>(4);
        let (retire_tx, retire_rx) = bounded::<Arc<Song>>(8);
        let (render_events_tx, render_events_rx) = bounded::<AudioEvent>(16);
        let (events_tx, events_rx) = bounded::<AudioEvent>(64);
        let (frames_tx, frames_rx) = bounded::<PitchFrame>(1024);
        let (cmd_tx, cmd_rx) = unbounded::<Cmd>();
        let (ready_tx, ready_rx) = bounded::<()>(1);
        let stop = Arc::new(AtomicBool::new(false));
        let duration_bits = Arc::new(AtomicU64::new(0f64.to_bits()));
        let status = Arc::new(Mutex::new(OutputStatus::starting()));
        let current_song: Arc<Mutex<Option<Arc<Song>>>> = Arc::default();

        let parts = ControlParts {
            cmd_rx,
            ready_tx,
            controls: Arc::clone(&controls),
            clock: Arc::clone(&clock),
            song_tx: song_tx.clone(),
            song_rx: song_rx.clone(),
            retire_tx,
            retire_rx,
            render_events_tx,
            render_events_rx,
            events_tx,
            frames_tx,
            status: Arc::clone(&status),
            current_song: Arc::clone(&current_song),
            stop: Arc::clone(&stop),
        };
        let control = std::thread::Builder::new()
            .name("salmestar-audio-control".into())
            .spawn(move || control_main(parts, output_source, input_source))
            .context("kunne ikke starte lydtråden")?;
        ready_rx.recv().map_err(|_| anyhow!("Lydtråden stoppet under oppstart"))?;

        let ticker = spawn_ticker(Arc::clone(&clock), Arc::clone(&duration_bits), Arc::clone(&stop), sink);
        Ok(Self {
            cmd_tx,
            controls,
            clock,
            song_tx,
            song_rx,
            frames_rx,
            events_rx,
            song: Mutex::new(None),
            current_song,
            duration_bits,
            output: status,
            stop,
            threads: Mutex::new(vec![control, ticker]),
        })
    }

    /// Kanalen med `PitchFrame`-er fra alle åpne vertsmikrofoner. Koordinatoren kobler
    /// den til poengøkta. Kan klones fritt.
    pub fn frames(&self) -> Receiver<PitchFrame> {
        self.frames_rx.clone()
    }

    /// Varsler: sangslutt og enheter som forsvinner/kommer tilbake. Flere mottakere deler
    /// meldingene (hver melding går til én av dem), så koble til én.
    pub fn events(&self) -> Receiver<AudioEvent> {
        self.events_rx.clone()
    }

    /// Hovedklokka. Gir sangposisjonen som lød i høyttaleren til en gitt vertstid.
    pub fn clock(&self) -> Arc<SongClock> {
        Arc::clone(&self.clock)
    }

    /// Dekoder filen (kan ta noen hundre ms) og gjør den til aktiv sang. Stopper avspillingen.
    pub fn load_song(&self, path: &Path) -> Result<SongInfo> {
        let audio = decode::decode_file(path)?;
        let info = SongInfo {
            path: path.display().to_string(),
            duration_ms: audio.duration_ms(),
            sample_rate: audio.sample_rate,
        };
        let song = Arc::new(Song { audio, path: info.path.clone() });
        self.controls.set_playing(false);
        self.controls.clear_ended();
        *self.current_song.lock().expect("lås") = Some(Arc::clone(&song));
        // Står lydutgangen uten lyd, hoper sanger seg opp i køen. Da kastes den eldste.
        let mut pending = song;
        for _ in 0..8 {
            match self.song_tx.try_send(pending) {
                Ok(()) => break,
                Err(TrySendError::Full(back)) => {
                    pending = back;
                    let _ = self.song_rx.try_recv();
                }
                Err(TrySendError::Disconnected(_)) => bail!("Lydtråden er stoppet"),
            }
        }
        self.duration_bits.store(info.duration_ms.to_bits(), Ordering::Relaxed);
        *self.song.lock().expect("lås") = Some(info.clone());
        Ok(info)
    }

    pub fn play(&self) -> Result<()> {
        self.require_song()?;
        if let Some(e) = self.output.lock().expect("lås").error.clone() {
            bail!("Lydutgangen mangler: {e}");
        }
        if self.controls.has_ended() {
            self.controls.request_seek(0.0);
        }
        self.controls.set_playing(true);
        Ok(())
    }

    pub fn pause(&self) {
        self.controls.set_playing(false);
    }

    pub fn stop(&self) {
        self.controls.set_playing(false);
        self.controls.request_seek(0.0);
    }

    pub fn seek(&self, ms: f64) -> Result<()> {
        let duration = self.require_song()?.duration_ms;
        if !ms.is_finite() {
            bail!("Ugyldig posisjon");
        }
        self.controls.request_seek(ms.clamp(0.0, duration));
        Ok(())
    }

    pub fn status(&self) -> AudioStatus {
        let song = self.song.lock().expect("lås").clone();
        let duration_ms = song.as_ref().map_or(0.0, |s| s.duration_ms);
        let out = self.output.lock().expect("lås").clone();
        AudioStatus {
            loaded: song.is_some(),
            playing: self.controls.is_playing(),
            ended: self.controls.has_ended(),
            position_ms: self.clock.song_ms_at(now_ns()).clamp(0.0, duration_ms),
            duration_ms,
            output: out.name,
            output_sample_rate: out.sample_rate,
            output_error: out.error,
            song,
        }
    }

    pub fn list_inputs(&self) -> Result<Vec<InputDeviceInfo>> {
        super::input::list_inputs()
    }

    /// Åpner `device_id` og setter `player_id` på kanal `channel` (1–N). Tom id = standardmikrofon.
    /// Forsvinner enheten senere, åpnes den på nytt av seg selv (se `AudioEvent::DeviceLost`).
    pub fn open_input(&self, player_id: &str, device_id: &str, channel: u16) -> Result<()> {
        let (reply, rx) = bounded(1);
        self.cmd_tx
            .send(Cmd::OpenInput { player_id: player_id.into(), device_id: device_id.into(), channel, reply })
            .map_err(|_| anyhow!("Lydtråden er stoppet"))?;
        rx.recv_timeout(Duration::from_secs(10)).map_err(|_| anyhow!("Lydtråden svarte ikke"))?
    }

    pub fn close_input(&self, player_id: &str) {
        let _ = self.cmd_tx.send(Cmd::CloseInput { player_id: player_id.into() });
    }

    fn require_song(&self) -> Result<SongInfo> {
        self.song.lock().expect("lås").clone().ok_or_else(|| anyhow!("Ingen sang er lastet"))
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.cmd_tx.send(Cmd::Shutdown);
        for t in self.threads.lock().expect("lås").drain(..) {
            let _ = t.join();
        }
    }
}

struct ControlParts {
    cmd_rx: Receiver<Cmd>,
    ready_tx: Sender<()>,
    controls: Arc<Controls>,
    clock: Arc<SongClock>,
    song_tx: Sender<Arc<Song>>,
    song_rx: Receiver<Arc<Song>>,
    retire_tx: Sender<Arc<Song>>,
    retire_rx: Receiver<Arc<Song>>,
    /// Lydtråden skriver hit, kontrolltråden poller (parkerer aldri) og sender videre.
    render_events_tx: Sender<AudioEvent>,
    render_events_rx: Receiver<AudioEvent>,
    events_tx: Sender<AudioEvent>,
    frames_tx: Sender<PitchFrame>,
    status: Arc<Mutex<OutputStatus>>,
    current_song: Arc<Mutex<Option<Arc<Song>>>>,
    stop: Arc<AtomicBool>,
}

fn control_main(p: ControlParts, output_source: Box<dyn OutputSource>, input_source: Box<dyn DeviceSource>) {
    let make_renderer: RendererFactory = {
        let (controls, clock) = (Arc::clone(&p.controls), Arc::clone(&p.clock));
        let (song_rx, retire_tx, events_tx) = (p.song_rx.clone(), p.retire_tx.clone(), p.render_events_tx.clone());
        Box::new(move |rate, channels| {
            Renderer::new(
                rate,
                channels,
                Arc::clone(&controls),
                Arc::clone(&clock),
                song_rx.clone(),
                retire_tx.clone(),
                events_tx.clone(),
            )
        })
    };
    let mut output = OutputSupervisor::new(
        output_source,
        make_renderer,
        Arc::clone(&p.status),
        Arc::clone(&p.clock),
        Arc::clone(&p.controls),
        p.song_tx.clone(),
        Arc::clone(&p.current_song),
    );
    let mut inputs = InputManager::with_source(input_source, Arc::clone(&p.clock), p.frames_tx.clone());

    let publish = |e: AudioEvent| {
        // Full kanal: ingen lytter. Eldre hendelser er mindre viktige enn at vi ikke henger.
        let _ = p.events_tx.try_send(e);
    };
    for e in output.supervise(now_ns()) {
        publish(e);
    }
    let _ = p.ready_tx.send(());

    while !p.stop.load(Ordering::Relaxed) {
        match p.cmd_rx.recv_timeout(CONTROL_PERIOD) {
            Ok(Cmd::OpenInput { player_id, device_id, channel, reply }) => {
                let _ = reply.send(inputs.open(&player_id, &device_id, channel));
            }
            Ok(Cmd::CloseInput { player_id }) => inputs.close(&player_id),
            Ok(Cmd::Shutdown) | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
        }
        inputs.reap();
        // Sanger lydtråden har byttet ut slippes her, ikke i callbacken.
        while p.retire_rx.try_recv().is_ok() {}
        while let Ok(e) = p.render_events_rx.try_recv() {
            publish(e);
        }
        let now = now_ns();
        for e in output.supervise(now).into_iter().chain(inputs.supervise(now)) {
            publish(e);
        }
    }
    inputs.close_all();
}
