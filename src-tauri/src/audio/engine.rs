//! `AudioEngine`: ett håndtak for avspilling, mikrofoner og klokke.
//!
//! cpal-strømmer kan ikke flyttes mellom tråder (`cpal::Stream` er `!Send`), så en egen
//! kontrolltråd eier utgangsstrømmen og alle inngangsstrømmer. Alt annet snakker med lydtråden
//! gjennom atomics og kanaler (se `player.rs`), og med kontrolltråden gjennom [`Cmd`].

use super::clock::{now_ns, SongClock};
use super::decode;
use super::input::{InputDeviceInfo, InputManager};
use super::player::{AudioEvent, BlockTiming, Controls, NullDriver, Renderer, Song, NULL_RATE};
use super::ticker::{spawn_ticker, EventSink};
use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{bounded, unbounded, Receiver, Sender};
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
    pub song: Option<SongInfo>,
}

enum Cmd {
    OpenInput { player_id: String, device_id: String, channel: u16, reply: Sender<Result<()>> },
    CloseInput { player_id: String },
    Shutdown,
}

struct OutputInfo {
    name: String,
    sample_rate: u32,
}

pub struct AudioEngine {
    cmd_tx: Sender<Cmd>,
    controls: Arc<Controls>,
    clock: Arc<SongClock>,
    song_tx: Sender<Arc<Song>>,
    frames_rx: Receiver<PitchFrame>,
    events_rx: Receiver<AudioEvent>,
    song: Mutex<Option<SongInfo>>,
    duration_bits: Arc<AtomicU64>,
    output: OutputInfo,
    stop: Arc<AtomicBool>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl AudioEngine {
    /// Starter lydutgang, kontrolltråd og tick-tråd. `sink` får alle `HostEvent`-er (Tick).
    pub fn new(sink: EventSink) -> Result<Self> {
        let _ = now_ns(); // fest tidsbasen før noe annet
        let controls = Arc::new(Controls::default());
        let clock = Arc::new(SongClock::default());
        let (song_tx, song_rx) = bounded::<Arc<Song>>(4);
        let (retire_tx, retire_rx) = bounded::<Arc<Song>>(8);
        let (events_tx, events_rx) = bounded::<AudioEvent>(16);
        let (frames_tx, frames_rx) = bounded::<PitchFrame>(1024);
        let (cmd_tx, cmd_rx) = unbounded::<Cmd>();
        let (ready_tx, ready_rx) = bounded::<Result<OutputInfo>>(1);
        let stop = Arc::new(AtomicBool::new(false));
        let duration_bits = Arc::new(AtomicU64::new(0f64.to_bits()));

        let control = {
            let controls = Arc::clone(&controls);
            let clock = Arc::clone(&clock);
            std::thread::Builder::new()
                .name("salmestar-audio-control".into())
                .spawn(move || {
                    control_main(cmd_rx, ready_tx, controls, clock, song_rx, retire_tx, retire_rx, events_tx, frames_tx)
                })
                .context("kunne ikke starte lydtråden")?
        };
        let output = ready_rx
            .recv()
            .map_err(|_| anyhow!("Lydtråden stoppet under oppstart"))??;

        let ticker = spawn_ticker(Arc::clone(&clock), Arc::clone(&duration_bits), Arc::clone(&stop), sink);
        Ok(Self {
            cmd_tx,
            controls,
            clock,
            song_tx,
            frames_rx,
            events_rx,
            song: Mutex::new(None),
            duration_bits,
            output,
            stop,
            threads: Mutex::new(vec![control, ticker]),
        })
    }

    /// Kanalen med `PitchFrame`-er fra alle åpne vertsmikrofoner. Koordinatoren kobler
    /// den til poengøkta. Kan klones fritt.
    pub fn frames(&self) -> Receiver<PitchFrame> {
        self.frames_rx.clone()
    }

    /// Varsler fra lydtråden (sangslutt).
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
        self.song_tx
            .send_timeout(song, Duration::from_secs(2))
            .map_err(|_| anyhow!("Lydtråden tok ikke imot sangen"))?;
        self.duration_bits.store(info.duration_ms.to_bits(), Ordering::Relaxed);
        *self.song.lock().expect("lås") = Some(info.clone());
        Ok(info)
    }

    pub fn play(&self) -> Result<()> {
        self.require_song()?;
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
        AudioStatus {
            loaded: song.is_some(),
            playing: self.controls.is_playing(),
            ended: self.controls.has_ended(),
            position_ms: self.clock.song_ms_at(now_ns()).clamp(0.0, duration_ms),
            duration_ms,
            output: self.output.name.clone(),
            output_sample_rate: self.output.sample_rate,
            song,
        }
    }

    pub fn list_inputs(&self) -> Result<Vec<InputDeviceInfo>> {
        super::input::list_inputs()
    }

    /// Åpner `device_id` og setter `player_id` på kanal `channel` (1–N). Tom id = standardmikrofon.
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

/// Utgangen: enten en cpal-strøm (som må leve så lenge den skal spille) eller nulldriveren.
enum Output {
    Cpal(#[allow(dead_code)] cpal::Stream),
    Null(#[allow(dead_code)] NullDriver),
}

#[allow(clippy::too_many_arguments)]
fn control_main(
    cmd_rx: Receiver<Cmd>,
    ready_tx: Sender<Result<OutputInfo>>,
    controls: Arc<Controls>,
    clock: Arc<SongClock>,
    song_rx: Receiver<Arc<Song>>,
    retire_tx: Sender<Arc<Song>>,
    retire_rx: Receiver<Arc<Song>>,
    events_tx: Sender<AudioEvent>,
    frames_tx: Sender<PitchFrame>,
) {
    let make_renderer = |rate: u32, channels: usize| {
        Renderer::new(
            rate,
            channels,
            Arc::clone(&controls),
            Arc::clone(&clock),
            song_rx.clone(),
            retire_tx.clone(),
            events_tx.clone(),
        )
    };

    let want_null = std::env::var(NULL_AUDIO_ENV).is_ok_and(|v| !v.is_empty() && v != "0");
    let (_output, info) = match (!want_null).then(|| open_output(&make_renderer)) {
        Some(Ok((stream, info))) => (Output::Cpal(stream), info),
        other => {
            if let Some(Err(e)) = other {
                eprintln!("[lyd] ingen lydutgang, bruker stille klokke: {e:#}");
            }
            let driver = NullDriver::start(make_renderer(NULL_RATE, 2));
            (Output::Null(driver), OutputInfo { name: "ingen lydutgang".into(), sample_rate: NULL_RATE })
        }
    };
    let _ = ready_tx.send(Ok(info));

    let mut inputs = InputManager::new(Arc::clone(&clock), frames_tx);
    loop {
        match cmd_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Cmd::OpenInput { player_id, device_id, channel, reply }) => {
                let _ = reply.send(inputs.open(&player_id, &device_id, channel));
            }
            Ok(Cmd::CloseInput { player_id }) => inputs.close(&player_id),
            Ok(Cmd::Shutdown) | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
        }
        inputs.reap();
        // Sanger lydtråden har byttet ut slippes her, ikke i callbacken.
        while retire_rx.try_recv().is_ok() {}
    }
    inputs.close_all();
}

fn open_output(make_renderer: &dyn Fn(u32, usize) -> Renderer) -> Result<(cpal::Stream, OutputInfo)> {
    let host = cpal::default_host();
    let device = host.default_output_device().context("Fant ingen lydutgang")?;
    let default = device
        .default_output_config()
        .map_err(|e| anyhow!("Enheten har ingen utgangskonfigurasjon: {e}"))?;
    let rate = default.sample_rate();
    let channels = default.channels();
    let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "lydutgang".into());

    let mut sizes = Vec::new();
    if let cpal::SupportedBufferSize::Range { min, max } = default.buffer_size() {
        for want in [256u32, 512] {
            if (*min..=*max).contains(&want) {
                sizes.push(cpal::BufferSize::Fixed(want));
            }
        }
    }
    sizes.push(cpal::BufferSize::Default);

    let base: cpal::StreamConfig = default.into();
    let mut last_err = None;
    for size in sizes {
        let mut renderer = make_renderer(rate, usize::from(channels));
        let result = device.build_output_stream(
            cpal::StreamConfig { buffer_size: size, ..base },
            move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                let ts = info.timestamp();
                renderer.render(
                    data,
                    BlockTiming {
                        callback_ns: ts.callback.as_nanos() as u64,
                        playback_ns: ts.playback.as_nanos() as u64,
                        host_now_ns: now_ns(),
                    },
                );
            },
            |err| eprintln!("[lyd] utgangsstrømmen feilet: {err}"),
            None,
        );
        match result {
            Ok(stream) => {
                stream.play().map_err(|e| anyhow!("Kunne ikke starte lydutgangen: {e}"))?;
                return Ok((stream, OutputInfo { name, sample_rate: rate }));
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(anyhow!("Kunne ikke åpne lydutgangen: {}", last_err.map(|e| e.to_string()).unwrap_or_default()))
}
