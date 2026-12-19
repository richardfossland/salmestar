//! Mikrofoninngang: list enheter, åpne én enhet, trekk ut valgt kanal og lag `PitchFrame`-er.
//!
//! Oppsettet er hentet fra Encores `encore-audio/src/input.rs` og `input/capture.rs` (MIT, se
//! THIRD_PARTY_NOTICES.md), men mye enklere: ingen fake-mikrofoner, ingen stemmesending, ingen
//! forsterkning. Det som er beholdt er selve ideen:
//!
//! - Én cpal-strøm per enhet, delt av alle spillere som bruker kanaler på den (to mikrofoner på
//!   to kanaler i samme lydkort er normalt).
//! - Callbacken gjør bare det billigste: trekker ut kanalen til hver spiller over i
//!   forhåndsallokerte buffere og sender dem videre. Tonehøydeanalysen (2048-vindu) kjører på
//!   spillerens egen tråd, så den aldri kan gjøre callbacken sen.
//! - Callbacken eier listen over mikrofoner. Nye kommer inn via en kanal, og de som er ferdige
//!   leveres tilbake dit de kan frigjøres. Callbacken allokerer og låser aldri: chunkene går
//!   over lock-free SPSC-ringer (`rtrb`) som analysetråden poller, ikke over kanaler som tråden
//!   kan parkere på.
//! - Enheter som forsvinner oppdages (feilcallback eller callbacks som uteblir), mikrofonene
//!   settes i kø og åpnes på nytt, og `AudioEvent::DeviceLost/DeviceRestored` sendes.

use super::clock::{now_ns, SongClock, StreamHostMap};
use super::format::{is_supported, process_input, unsupported_message, SCRATCH_SAMPLES};
use super::pitch::PitchTracker;
use super::player::{AudioEvent, DeviceKind};
use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use crossbeam_channel::{bounded, Receiver, Sender};
use salmestar_protocol::PitchFrame;
use serde::Serialize;
use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// Maks frames i én chunk fra callbacken til spillertråden.
pub const CHUNK_FRAMES: usize = 4096;
/// Chunker per spiller i omløp. 16 × 4096 rammer er over 1,3 s ved 48 kHz.
const POOL_CHUNKS: usize = 16;
/// Maks antall mikrofoner (spillere) på én enhet.
const MAX_MICS: usize = 16;
/// Så lenge uten callback før en enhet regnes som borte.
const STALE_NS: u64 = 1_500_000_000;
/// Tid mellom forsøk på å åpne en forsvunnet enhet på nytt.
pub const RETRY_NS: u64 = 1_000_000_000;

// ---------------------------------------------------------------------------
// Enhetsliste
// ---------------------------------------------------------------------------

/// En inngangsenhet slik frontenden ser den.
#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "apps/host/src/generated/")]
pub struct InputDeviceInfo {
    /// Stabil id som sendes tilbake til `audio_open_input`.
    pub id: String,
    pub name: String,
    /// Antall kanaler enheten åpnes med. Kanalvalget til en spiller er 1..=channels.
    pub channels: u16,
    pub sample_rate: u32,
    pub is_default: bool,
}

pub fn list_inputs() -> Result<Vec<InputDeviceInfo>> {
    let host = cpal::default_host();
    let default_id = host.default_input_device().and_then(|d| d.id().ok()).map(|i| i.to_string());
    let mut out: Vec<InputDeviceInfo> = Vec::new();
    for device in host.input_devices().map_err(|e| anyhow!("Kunne ikke liste lydinnganger: {e}"))? {
        let Ok(id) = device.id().map(|i| i.to_string()) else { continue };
        if out.iter().any(|d| d.id == id) {
            continue;
        }
        let Ok(config) = device.default_input_config() else { continue };
        let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| id.clone());
        out.push(InputDeviceInfo {
            is_default: default_id.as_deref() == Some(id.as_str()),
            id,
            name,
            channels: config.channels(),
            sample_rate: config.sample_rate(),
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Callback-siden
// ---------------------------------------------------------------------------

/// Samples fra én kanal, med sampleindeks og vertstid til første sample.
pub struct Chunk {
    pub samples: Vec<f32>,
    /// Sampleindeks i strømmen (teller også samples som ble kastet).
    pub start_index: u64,
    pub host_ns: u64,
}

/// Callback-sidens del av en spillers mikrofon. Begge ringene er lock-free og har plass til
/// alle bufferne i omløp, så en `push` kan ikke feile; om det likevel skjer beholdes bufferet
/// i `spare` i stedet for å slippes i callbacken.
pub struct MicTap {
    running: Arc<AtomicBool>,
    /// Kanalindeks, 0-basert.
    channel: usize,
    free_rx: rtrb::Consumer<Vec<f32>>,
    work_tx: rtrb::Producer<Chunk>,
    spare: Option<Vec<f32>>,
}

/// cpal-tidsstemplene til ett inngangsbuffer (ns i strømmens tid) og vertstiden for callbacken.
#[derive(Debug, Clone, Copy)]
pub struct InputTiming {
    pub callback_ns: u64,
    pub capture_ns: u64,
    pub host_now_ns: u64,
}

pub struct InputCallback {
    channels: usize,
    sample_rate: u32,
    map: StreamHostMap,
    list: Vec<MicTap>,
    join_rx: Receiver<MicTap>,
    left_tx: Sender<MicTap>,
    frame_counter: u64,
    /// Vertstid for siste callback, til oppsynet som oppdager enheter som har sluttet å levere.
    last_callback_ns: Arc<AtomicU64>,
}

impl InputCallback {
    pub fn new(
        channels: usize,
        sample_rate: u32,
        join_rx: Receiver<MicTap>,
        left_tx: Sender<MicTap>,
        last_callback_ns: Arc<AtomicU64>,
    ) -> Self {
        Self {
            channels: channels.max(1),
            sample_rate,
            map: StreamHostMap::default(),
            list: Vec::with_capacity(MAX_MICS),
            join_rx,
            left_tx,
            frame_counter: 0,
            last_callback_ns,
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Kalles fra cpal-callbacken. Allokerer ikke og låser ikke.
    pub fn process(&mut self, data: &[f32], timing: InputTiming) {
        let channels = self.channels;
        let frames = data.len() / channels;
        self.last_callback_ns.store(timing.host_now_ns, Ordering::Relaxed);
        self.map.observe(timing.callback_ns, timing.host_now_ns);
        let block_host_ns = self.map.to_host_ns(timing.capture_ns);

        while self.list.len() < MAX_MICS {
            let Ok(mic) = self.join_rx.try_recv() else { break };
            self.list.push(mic);
        }

        let ns_per_frame = 1.0e9 / f64::from(self.sample_rate);
        for mic in &mut self.list {
            if !mic.running.load(Ordering::Relaxed) {
                continue;
            }
            let mut offset = 0;
            while offset < frames {
                let n = (frames - offset).min(CHUNK_FRAMES);
                // Ingen ledig buffer: spilleren henger etter. Chunken kastes, og indeksen
                // som teller videre gjør at analysen ser hullet og starter et nytt vindu.
                if let Some(mut buf) = mic.spare.take().or_else(|| mic.free_rx.pop().ok()) {
                    buf.clear();
                    let ch = mic.channel.min(channels - 1);
                    for f in 0..n {
                        buf.push(data[(offset + f) * channels + ch]);
                    }
                    let chunk = Chunk {
                        samples: buf,
                        start_index: self.frame_counter + offset as u64,
                        host_ns: block_host_ns + (offset as f64 * ns_per_frame) as u64,
                    };
                    if let Err(rtrb::PushError::Full(chunk)) = mic.work_tx.push(chunk) {
                        mic.spare = Some(chunk.samples);
                    }
                }
                offset += n;
            }
        }
        self.frame_counter += frames as u64;

        // Lever én ferdig mikrofon per callback tilbake til kontrolltråden.
        if let Some(i) = self.list.iter().position(|m| !m.running.load(Ordering::Relaxed)) {
            let mic = self.list.swap_remove(i);
            if let Err(e) = self.left_tx.try_send(mic) {
                self.list.push(e.into_inner());
            }
        }
    }

    #[cfg(test)]
    pub fn mic_count(&self) -> usize {
        self.list.len()
    }
}

/// For tester i andre moduler: en `MicTap` med egne ringender.
#[cfg(test)]
pub fn test_tap(channel: usize, free_rx: rtrb::Consumer<Vec<f32>>, work_tx: rtrb::Producer<Chunk>) -> MicTap {
    MicTap { running: Arc::new(AtomicBool::new(true)), channel, free_rx, work_tx, spare: None }
}

// ---------------------------------------------------------------------------
// Spillertråden
// ---------------------------------------------------------------------------

/// Gjør chunker om til `PitchFrame`-er med `t` i sangklokka.
pub struct MicWorker {
    player_id: String,
    tracker: PitchTracker,
    clock: Arc<SongClock>,
    frames_tx: Sender<PitchFrame>,
    free_tx: rtrb::Producer<Vec<f32>>,
}

impl MicWorker {
    pub fn new(
        player_id: String,
        sample_rate: u32,
        clock: Arc<SongClock>,
        frames_tx: Sender<PitchFrame>,
        free_tx: rtrb::Producer<Vec<f32>>,
    ) -> Self {
        Self { player_id, tracker: PitchTracker::new(sample_rate), clock, frames_tx, free_tx }
    }

    pub fn handle_chunk(&mut self, chunk: Chunk) {
        let Self { player_id, tracker, clock, frames_tx, free_tx } = self;
        tracker.push_chunk(&chunk.samples, chunk.start_index, chunk.host_ns, |raw| {
            // Rammer utenfor en sang har ingen sangtid. Poengmotoren trenger dem ikke.
            if !clock.is_running() {
                return;
            }
            let frame = PitchFrame {
                player_id: player_id.clone(),
                t: clock.song_ms_at(raw.center_host_ns),
                midi: raw.midi,
                clarity: raw.clarity,
                rms: raw.rms,
            };
            // Full kanal: mottakeren henger etter. Vi kaster heller rammen enn å blokkere.
            let _ = frames_tx.try_send(frame);
        });
        let _ = free_tx.push(chunk.samples);
    }
}

/// En kjørende spillertråd. Stopper og venter når den slippes.
pub struct MicHandle {
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for MicHandle {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Hvor ofte spillertråden ser etter nye chunker. Chunkene har egne tidsstempler, så
/// pollingen påvirker ikke `t`.
const POLL: Duration = Duration::from_millis(2);

/// Lager en mikrofon: `MicTap` til callbacken og en tråd som analyserer chunkene.
pub fn spawn_mic(
    player_id: &str,
    channel_index: usize,
    sample_rate: u32,
    clock: Arc<SongClock>,
    frames_tx: Sender<PitchFrame>,
) -> (MicTap, MicHandle) {
    let running = Arc::new(AtomicBool::new(true));
    let (work_tx, mut work_rx) = rtrb::RingBuffer::<Chunk>::new(POOL_CHUNKS);
    let (mut free_tx, free_rx) = rtrb::RingBuffer::<Vec<f32>>::new(POOL_CHUNKS);
    for _ in 0..POOL_CHUNKS {
        let _ = free_tx.push(Vec::with_capacity(CHUNK_FRAMES));
    }
    let mut worker = MicWorker::new(player_id.to_string(), sample_rate, clock, frames_tx, free_tx);
    let thread_running = Arc::clone(&running);
    let thread = std::thread::Builder::new()
        .name(format!("salmestar-mic-{player_id}"))
        .spawn(move || {
            while thread_running.load(Ordering::Relaxed) {
                match work_rx.pop() {
                    Ok(chunk) => worker.handle_chunk(chunk),
                    Err(_) if work_rx.is_abandoned() => break,
                    Err(_) => std::thread::sleep(POLL),
                }
            }
        })
        .expect("kunne ikke starte mikrofontråd");
    let tap =
        MicTap { running: Arc::clone(&running), channel: channel_index, free_rx, work_tx, spare: None };
    (tap, MicHandle { running, thread: Some(thread) })
}

// ---------------------------------------------------------------------------
// Enheter
// ---------------------------------------------------------------------------

/// En åpen enhet. Slippes `guard` (cpal-strømmen), lukkes enheten.
pub struct OpenDevice {
    _guard: Box<dyn Any>,
    /// Stabil nøkkel (cpal-id).
    pub key: String,
    pub name: String,
    pub channels: u16,
    pub sample_rate: u32,
    join_tx: Sender<MicTap>,
    left_rx: Receiver<MicTap>,
    /// Satt av feilcallbacken når strømmen er død.
    dead: Arc<AtomicBool>,
    last_callback_ns: Arc<AtomicU64>,
    opened_ns: u64,
    players: Vec<String>,
}

impl OpenDevice {
    /// For tester og alternative kilder. `callback` fås fra [`OpenDevice::new_with_callback`].
    pub fn new_with_callback(
        guard: Box<dyn Any>,
        key: &str,
        name: &str,
        channels: u16,
        sample_rate: u32,
        dead: Arc<AtomicBool>,
    ) -> (Self, InputCallback) {
        let (join_tx, join_rx) = bounded::<MicTap>(MAX_MICS);
        let (left_tx, left_rx) = bounded::<MicTap>(MAX_MICS);
        let last = Arc::new(AtomicU64::new(0));
        let cb = InputCallback::new(usize::from(channels), sample_rate, join_rx, left_tx, Arc::clone(&last));
        let dev = Self {
            _guard: guard,
            key: key.into(),
            name: name.into(),
            channels,
            sample_rate,
            join_tx,
            left_rx,
            dead,
            last_callback_ns: last,
            opened_ns: now_ns(),
            players: Vec::new(),
        };
        (dev, cb)
    }

    fn is_gone(&self, now: u64) -> Option<&'static str> {
        if self.dead.load(Ordering::Relaxed) {
            return Some("strømmen feilet (enheten ble sannsynligvis koblet fra)");
        }
        let base = self.last_callback_ns.load(Ordering::Relaxed).max(self.opened_ns);
        (now > base + STALE_NS).then_some("enheten sluttet å levere lyd")
    }
}

/// Hvor enheter kommer fra. cpal i drift, falske kilder i tester.
pub trait DeviceSource: Send {
    /// Stabil nøkkel for `device_id` (tom eller «default» = standardenheten), uten å åpne den.
    fn resolve(&mut self, device_id: &str) -> Result<String>;
    fn open(&mut self, device_id: &str) -> Result<OpenDevice>;
}

fn is_default_id(id: &str) -> bool {
    id.is_empty() || id == "default"
}

pub struct CpalSource;

impl CpalSource {
    fn find(device_id: &str) -> Result<cpal::Device> {
        let host = cpal::default_host();
        if is_default_id(device_id) {
            return host.default_input_device().context("Fant ingen standard mikrofon");
        }
        let id: cpal::DeviceId = device_id.parse().map_err(|_| anyhow!("Ugyldig enhets-id: {device_id}"))?;
        host.device_by_id(&id).with_context(|| format!("Fant ikke lydenheten {device_id}"))
    }
}

impl DeviceSource for CpalSource {
    fn resolve(&mut self, device_id: &str) -> Result<String> {
        let device = Self::find(device_id)?;
        Ok(device.id().map(|i| i.to_string()).unwrap_or_else(|_| device_id.to_string()))
    }

    fn open(&mut self, device_id: &str) -> Result<OpenDevice> {
        let device = Self::find(device_id)?;
        let key = device.id().map(|i| i.to_string()).unwrap_or_else(|_| device_id.to_string());
        let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| key.clone());
        let default = device
            .default_input_config()
            .map_err(|e| anyhow!("Enheten «{name}» har ingen inngangskonfigurasjon: {e}"))?;
        let format = default.sample_format();
        if !is_supported(format) {
            bail!("{}", unsupported_message(format));
        }
        let channels = default.channels();
        let sample_rate = default.sample_rate();
        let (join_tx, join_rx) = bounded::<MicTap>(MAX_MICS);
        let (left_tx, left_rx) = bounded::<MicTap>(MAX_MICS);
        let dead = Arc::new(AtomicBool::new(false));
        let last = Arc::new(AtomicU64::new(0));

        // Prøv en liten buffer først, så enhetens standard.
        let mut sizes = Vec::new();
        if let cpal::SupportedBufferSize::Range { min, max } = default.buffer_size() {
            if (*min..=*max).contains(&256) {
                sizes.push(cpal::BufferSize::Fixed(256));
            }
        }
        sizes.push(cpal::BufferSize::Default);

        let base: cpal::StreamConfig = default.into();
        let mut last_err = None;
        for size in sizes {
            let config = cpal::StreamConfig { buffer_size: size, ..base };
            let make = || {
                InputCallback::new(
                    usize::from(channels),
                    sample_rate,
                    join_rx.clone(),
                    left_tx.clone(),
                    Arc::clone(&last),
                )
            };
            let result = match format {
                SampleFormat::F32 => build_input::<f32>(&device, config, make(), &dead),
                SampleFormat::I16 => build_input::<i16>(&device, config, make(), &dead),
                SampleFormat::U16 => build_input::<u16>(&device, config, make(), &dead),
                SampleFormat::I32 => build_input::<i32>(&device, config, make(), &dead),
                SampleFormat::F64 => build_input::<f64>(&device, config, make(), &dead),
                other => bail!("{}", unsupported_message(other)),
            };
            match result {
                Ok(stream) => {
                    stream.play().map_err(|e| anyhow!("Kunne ikke starte mikrofonen «{name}»: {e}"))?;
                    return Ok(OpenDevice {
                        _guard: Box::new(stream),
                        key,
                        name,
                        channels,
                        sample_rate,
                        join_tx,
                        left_rx,
                        dead,
                        last_callback_ns: last,
                        opened_ns: now_ns(),
                        players: Vec::new(),
                    });
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(anyhow!(
            "Kunne ikke åpne mikrofonen «{name}»: {}",
            last_err.map(|e| e.to_string()).unwrap_or_default()
        ))
    }
}

fn build_input<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut callback: InputCallback,
    dead: &Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let mut scratch = vec![0.0f32; SCRATCH_SAMPLES];
    let dead = Arc::clone(dead);
    device.build_input_stream(
        config,
        move |data: &[T], info: &cpal::InputCallbackInfo| {
            let ts = info.timestamp();
            process_input(
                &mut callback,
                &mut scratch,
                data,
                InputTiming {
                    callback_ns: ts.callback.as_nanos() as u64,
                    capture_ns: ts.capture.as_nanos() as u64,
                    host_now_ns: now_ns(),
                },
            );
        },
        move |err| {
            if !matches!(
                err.kind(),
                cpal::ErrorKind::Xrun | cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied
            ) {
                eprintln!("[lyd] inngangsstrømmen feilet: {err}");
                dead.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

// ---------------------------------------------------------------------------
// Kontrolltråden: åpne, lukke, passe på
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
struct MicSpec {
    /// Slik spilleren ba om det (tom = standard).
    device_id: String,
    channel: u16,
}

struct ActiveMic {
    key: String,
    spec: MicSpec,
    _handle: MicHandle,
}

struct Pending {
    spec: MicSpec,
    next_try_ns: u64,
}

/// Holder styr på åpne enheter og spillernes mikrofoner. Eies av kontrolltråden, siden
/// `cpal::Stream` ikke kan flyttes mellom tråder.
pub struct InputManager {
    source: Box<dyn DeviceSource>,
    devices: HashMap<String, OpenDevice>,
    mics: HashMap<String, ActiveMic>,
    /// Mikrofoner som mistet enheten og venter på at den (eller standardenheten) kommer tilbake.
    pending: HashMap<String, Pending>,
    clock: Arc<SongClock>,
    frames_tx: Sender<PitchFrame>,
}

impl InputManager {
    pub fn new(clock: Arc<SongClock>, frames_tx: Sender<PitchFrame>) -> Self {
        Self::with_source(Box::new(CpalSource), clock, frames_tx)
    }

    pub fn with_source(source: Box<dyn DeviceSource>, clock: Arc<SongClock>, frames_tx: Sender<PitchFrame>) -> Self {
        Self { source, devices: HashMap::new(), mics: HashMap::new(), pending: HashMap::new(), clock, frames_tx }
    }

    /// Åpner `device_id` (tom streng eller «default» = standardenhet) og setter `player_id` på
    /// kanal `channel` (1–N). Feil rapporteres til kalleren og gir ingen ventende mikrofon.
    pub fn open(&mut self, player_id: &str, device_id: &str, channel: u16) -> Result<()> {
        self.close(player_id);
        let spec = MicSpec { device_id: device_id.to_string(), channel };
        self.start_mic(player_id, &spec).map(|_| ())
    }

    /// Returnerer navnet på enheten mikrofonen havnet på.
    fn start_mic(&mut self, player_id: &str, spec: &MicSpec) -> Result<String> {
        let key = self.source.resolve(&spec.device_id)?;
        if self.devices.get(&key).is_some_and(|d| d.dead.load(Ordering::Relaxed)) {
            self.devices.remove(&key);
        }
        if !self.devices.contains_key(&key) {
            let dev = self.source.open(&spec.device_id)?;
            self.devices.insert(key.clone(), dev);
        }
        let dev = self.devices.get_mut(&key).expect("nettopp satt inn");
        if spec.channel == 0 || spec.channel > dev.channels {
            let (n, name) = (dev.channels, dev.name.clone());
            if dev.players.is_empty() {
                self.devices.remove(&key);
            }
            bail!("Kanal {} finnes ikke på «{name}»: enheten har {n} kanal(er)", spec.channel);
        }
        let (tap, handle) = spawn_mic(
            player_id,
            usize::from(spec.channel) - 1,
            dev.sample_rate,
            Arc::clone(&self.clock),
            self.frames_tx.clone(),
        );
        if dev.join_tx.try_send(tap).is_err() {
            bail!("Enheten tar ikke flere mikrofoner");
        }
        dev.players.push(player_id.to_string());
        let name = dev.name.clone();
        self.mics.insert(player_id.to_string(), ActiveMic { key, spec: spec.clone(), _handle: handle });
        Ok(name)
    }

    pub fn close(&mut self, player_id: &str) {
        self.pending.remove(player_id);
        let Some(mic) = self.mics.remove(player_id) else { return };
        let key = mic.key.clone();
        drop(mic); // stopper og venter på tråden; callbacken ser at mikrofonen er ferdig
        if let Some(dev) = self.devices.get_mut(&key) {
            dev.players.retain(|p| p != player_id);
            if dev.players.is_empty() {
                // Siste mikrofon: lukk enheten.
                self.devices.remove(&key);
            }
        }
    }

    pub fn close_all(&mut self) {
        let ids: Vec<String> = self.mics.keys().chain(self.pending.keys()).cloned().collect();
        for id in ids {
            self.close(&id);
        }
    }

    /// Frigjør mikrofoner callbackene har levert tilbake. Kalles med jevne mellomrom.
    pub fn reap(&mut self) {
        for dev in self.devices.values() {
            while dev.left_rx.try_recv().is_ok() {}
        }
    }

    /// Ser etter enheter som har forsvunnet, setter mikrofonene deres i kø og prøver å åpne
    /// dem på nytt (først samme enhet, så standardenheten). Kalles av kontrolltråden med jevne
    /// mellomrom; `now` er [`now_ns`].
    pub fn supervise(&mut self, now: u64) -> Vec<AudioEvent> {
        let mut events = Vec::new();

        let gone: Vec<(String, &'static str)> =
            self.devices.iter().filter_map(|(k, d)| d.is_gone(now).map(|why| (k.clone(), why))).collect();
        for (key, why) in gone {
            let Some(dev) = self.devices.remove(&key) else { continue };
            for player in &dev.players {
                if let Some(mic) = self.mics.remove(player) {
                    self.pending.insert(player.clone(), Pending { spec: mic.spec.clone(), next_try_ns: now });
                }
            }
            let device = dev.name.clone();
            drop(dev);
            events.push(AudioEvent::DeviceLost {
                kind: DeviceKind::Input,
                device: device.clone(),
                detail: format!("Mikrofonen «{device}» er borte: {why}. Prøver å åpne den igjen."),
            });
        }

        let due: Vec<String> =
            self.pending.iter().filter(|(_, p)| now >= p.next_try_ns).map(|(id, _)| id.clone()).collect();
        for player in due {
            let Some(spec) = self.pending.get(&player).map(|p| p.spec.clone()) else { continue };
            let mut result = self.start_mic(&player, &spec);
            if result.is_err() && !is_default_id(&spec.device_id) {
                let fallback = MicSpec { device_id: String::new(), channel: spec.channel };
                result = self.start_mic(&player, &fallback);
            }
            match result {
                Ok(name) => {
                    self.pending.remove(&player);
                    // Én melding per enhet, ikke per spiller.
                    let event = AudioEvent::DeviceRestored { kind: DeviceKind::Input, device: name };
                    if !events.contains(&event) {
                        events.push(event);
                    }
                }
                Err(_) => {
                    if let Some(p) = self.pending.get_mut(&player) {
                        p.next_try_ns = now + RETRY_NS;
                    }
                }
            }
        }
        events
    }

    pub fn open_players(&self) -> Vec<String> {
        let mut v: Vec<String> = self.mics.keys().chain(self.pending.keys()).cloned().collect();
        v.sort();
        v
    }

    /// Spillere som venter på at en enhet kommer tilbake.
    pub fn pending_players(&self) -> Vec<String> {
        let mut v: Vec<String> = self.pending.keys().cloned().collect();
        v.sort();
        v
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::audio::clock::ClockPoint;
    use std::collections::HashSet;
    use std::sync::Mutex;

    const SR: u32 = 48_000;

    pub struct MicRig {
        pub cb: InputCallback,
        pub join_tx: Sender<MicTap>,
        pub left_rx: Receiver<MicTap>,
    }

    pub fn rig(channels: usize) -> MicRig {
        let (join_tx, join_rx) = bounded(MAX_MICS);
        let (left_tx, left_rx) = bounded(MAX_MICS);
        MicRig {
            cb: InputCallback::new(channels, SR, join_rx, left_tx, Arc::new(AtomicU64::new(0))),
            join_tx,
            left_rx,
        }
    }

    /// Interleaved blokk der kanal `c` har `sig[c]`.
    fn interleave(sig: &[Vec<f32>]) -> Vec<f32> {
        let n = sig[0].len();
        (0..n).flat_map(|i| sig.iter().map(move |s| s[i])).collect()
    }

    fn tone(freq: f64, start: usize, n: usize) -> Vec<f32> {
        (start..start + n).map(|i| (std::f64::consts::TAU * freq * i as f64 / f64::from(SR)).sin() as f32 * 0.4).collect()
    }

    /// En mikrofon uten tråd: testen eier begge ender av ringene.
    fn bare_mic(channel: usize, pool: usize) -> (MicTap, rtrb::Consumer<Chunk>, rtrb::Producer<Vec<f32>>) {
        let (work_tx, work_rx) = rtrb::RingBuffer::new(pool);
        let (mut free_tx, free_rx) = rtrb::RingBuffer::new(pool);
        for _ in 0..pool {
            free_tx.push(Vec::with_capacity(CHUNK_FRAMES)).unwrap();
        }
        (MicTap { running: Arc::new(AtomicBool::new(true)), channel, free_rx, work_tx, spare: None }, work_rx, free_tx)
    }

    #[test]
    fn each_player_gets_only_their_own_channel() {
        let mut r = rig(2);
        let (m1, mut w1, _f1) = bare_mic(0, 4);
        let (m2, mut w2, _f2) = bare_mic(1, 4);
        r.join_tx.send(m1).unwrap();
        r.join_tx.send(m2).unwrap();
        let block = interleave(&[vec![0.25; 100], vec![-0.5; 100]]);
        r.cb.process(&block, InputTiming { callback_ns: 0, capture_ns: 0, host_now_ns: 0 });
        let a = w1.pop().unwrap();
        let b = w2.pop().unwrap();
        assert!(a.samples.iter().all(|s| *s == 0.25) && a.samples.len() == 100);
        assert!(b.samples.iter().all(|s| *s == -0.5) && b.samples.len() == 100);
        assert_eq!((a.start_index, b.start_index), (0, 0));
        r.cb.process(&block, InputTiming { callback_ns: 2_000_000, capture_ns: 2_000_000, host_now_ns: 2_000_000 });
        assert_eq!(w1.pop().unwrap().start_index, 100);
    }

    #[test]
    fn a_stopped_mic_is_handed_back_and_never_dropped_in_the_callback() {
        let mut r = rig(1);
        let clock = Arc::new(SongClock::default());
        let (ftx, _frx) = bounded(8);
        let (tap, handle) = spawn_mic("a", 0, SR, clock, ftx);
        r.join_tx.send(tap).unwrap();
        r.cb.process(&[0.0; 64], InputTiming { callback_ns: 0, capture_ns: 0, host_now_ns: 0 });
        assert_eq!(r.cb.mic_count(), 1);
        drop(handle);
        r.cb.process(&[0.0; 64], InputTiming { callback_ns: 1, capture_ns: 1, host_now_ns: 1 });
        assert_eq!(r.cb.mic_count(), 0);
        assert_eq!(r.left_rx.len(), 1);
    }

    #[test]
    fn a_slow_player_loses_chunks_but_the_callback_never_waits() {
        let mut r = rig(1);
        let (mic, mut work_rx, _free_tx) = bare_mic(0, 2);
        r.join_tx.send(mic).unwrap();
        for k in 0..5u64 {
            r.cb.process(&[0.1; 128], InputTiming { callback_ns: k, capture_ns: k, host_now_ns: k });
        }
        let mut got = Vec::new();
        while let Ok(c) = work_rx.pop() {
            got.push(c.start_index);
        }
        assert_eq!(got, [0, 128], "to buffere i puljen, resten kastes");
    }

    #[test]
    fn buffers_returned_by_the_player_are_reused() {
        let mut r = rig(1);
        let (mic, mut work_rx, mut free_tx) = bare_mic(0, 1);
        r.join_tx.send(mic).unwrap();
        let t = |k: u64| InputTiming { callback_ns: k, capture_ns: k, host_now_ns: k };
        r.cb.process(&[0.1; 64], t(0));
        r.cb.process(&[0.2; 64], t(1)); // ingen buffer igjen
        let first = work_rx.pop().unwrap();
        assert!(work_rx.pop().is_err());
        free_tx.push(first.samples).unwrap();
        r.cb.process(&[0.3; 64], t(2));
        let third = work_rx.pop().unwrap();
        assert_eq!(third.start_index, 128);
        assert!(third.samples.iter().all(|s| *s == 0.3));
    }

    /// Hele veien med simulerte tidsstempler: sinus i kanal 2 av et 2-kanals kort, med en annen
    /// tone i kanal 1, gjennom callback, analysetråd og sangklokke.
    #[test]
    fn channel_2_of_an_interface_gives_frames_with_the_right_tone_and_song_time() {
        let clock = Arc::new(SongClock::default());
        // Sangen startet på vertstid 1 s og spilte jevnt: song_ms = (host - 1 s) i ms.
        clock.publish(ClockPoint { host_ns: 1_000_000_000, song_ms: 0.0, running: true });
        let (frames_tx, frames_rx) = bounded(512);
        let mut r = rig(2);
        let (tap, _handle) = spawn_mic("p2", 1, SR, Arc::clone(&clock), frames_tx);
        r.join_tx.send(tap).unwrap();

        let block = 480; // 10 ms
        let sine_a4 = tone(440.0, 0, SR as usize * 2);
        let other = tone(311.0, 0, SR as usize * 2);
        let cap_delay_ns = 4_000_000u64; // callbacken kommer 4 ms etter at lyden ble fanget
        for k in 0..(SR as usize * 2 / block) {
            let from = k * block;
            let data = interleave(&[other[from..from + block].to_vec(), sine_a4[from..from + block].to_vec()]);
            let capture_host = 1_000_000_000 + (from as f64 / f64::from(SR) * 1e9) as u64;
            let stream = 55_000_000_000 + capture_host; // vilkårlig strømepoke
            r.cb.process(
                &data,
                InputTiming {
                    callback_ns: stream + cap_delay_ns,
                    capture_ns: stream,
                    host_now_ns: capture_host + cap_delay_ns,
                },
            );
            if k % 8 == 7 {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        std::thread::sleep(Duration::from_millis(200));
        let frames: Vec<PitchFrame> = frames_rx.try_iter().collect();
        assert!(frames.len() > 80, "{} rammer", frames.len());
        for f in &frames {
            assert_eq!(f.player_id, "p2");
            let m = f.midi.expect("tone");
            assert!((m - 69.0).abs() < 0.15, "midi {m}");
        }
        assert!((frames[0].t - 21.333).abs() < 1.0, "første t = {}", frames[0].t);
        for w in frames.windows(2) {
            assert!((w[1].t - w[0].t - 20.0).abs() < 0.5, "{} -> {}", w[0].t, w[1].t);
        }
    }

    #[test]
    fn no_frames_are_sent_while_the_song_is_not_running() {
        let clock = Arc::new(SongClock::default());
        clock.publish(ClockPoint { host_ns: 0, song_ms: 0.0, running: false });
        let (frames_tx, frames_rx) = bounded(16);
        let (free_tx, _free_rx) = rtrb::RingBuffer::new(4);
        let mut w = MicWorker::new("x".into(), SR, clock, frames_tx, free_tx);
        w.handle_chunk(Chunk { samples: tone(440.0, 0, 4096), start_index: 0, host_ns: 0 });
        assert!(frames_rx.try_recv().is_err());
    }

    // ---- Enheter som forsvinner -------------------------------------------------------------

    /// Falsk enhetskilde. Hver åpnede enhet får en `dead`-flagg testen kan sette.
    type OpenedLog = Arc<Mutex<Vec<(String, Arc<AtomicBool>, InputCallback)>>>;

    #[derive(Clone, Default)]
    struct Fake {
        /// (nøkkel, navn, kanaler) for enhetene som finnes akkurat nå. Første = standard.
        present: Arc<Mutex<Vec<(String, String, u16)>>>,
        /// Nøkler som ikke lar seg åpne selv om de finnes.
        refuse: Arc<Mutex<HashSet<String>>>,
        opened: OpenedLog,
    }

    impl Fake {
        fn with(devices: &[(&str, &str, u16)]) -> Self {
            let f = Self::default();
            *f.present.lock().unwrap() =
                devices.iter().map(|(k, n, c)| ((*k).to_string(), (*n).to_string(), *c)).collect();
            f
        }
        fn find(&self, id: &str) -> Result<(String, String, u16)> {
            let p = self.present.lock().unwrap();
            let hit = if is_default_id(id) { p.first() } else { p.iter().find(|d| d.0 == id) };
            hit.cloned().ok_or_else(|| anyhow!("Fant ikke lydenheten {id}"))
        }
        fn dead_flag(&self, key: &str) -> Arc<AtomicBool> {
            Arc::clone(&self.opened.lock().unwrap().iter().rev().find(|o| o.0 == key).unwrap().1)
        }
        fn open_count(&self, key: &str) -> usize {
            self.opened.lock().unwrap().iter().filter(|o| o.0 == key).count()
        }
    }

    impl DeviceSource for Fake {
        fn resolve(&mut self, id: &str) -> Result<String> {
            Ok(self.find(id)?.0)
        }
        fn open(&mut self, id: &str) -> Result<OpenDevice> {
            let (key, name, ch) = self.find(id)?;
            if self.refuse.lock().unwrap().contains(&key) {
                bail!("Kunne ikke åpne mikrofonen «{name}»");
            }
            let dead = Arc::new(AtomicBool::new(false));
            let (dev, cb) = OpenDevice::new_with_callback(Box::new(()), &key, &name, ch, SR, Arc::clone(&dead));
            self.opened.lock().unwrap().push((key, dead, cb));
            Ok(dev)
        }
    }

    fn manager(fake: &Fake) -> (InputManager, Receiver<PitchFrame>) {
        let (tx, rx) = bounded(64);
        (InputManager::with_source(Box::new(fake.clone()), Arc::new(SongClock::default()), tx), rx)
    }

    #[test]
    fn two_players_share_one_open_device_and_the_last_one_closes_it() {
        let fake = Fake::with(&[("usb", "Qu-5", 8)]);
        let (mut m, _rx) = manager(&fake);
        m.open("a", "usb", 1).unwrap();
        m.open("b", "usb", 5).unwrap();
        assert_eq!(fake.open_count("usb"), 1);
        assert!(m.open("c", "usb", 9).unwrap_err().to_string().contains("8 kanal"));
        assert!(m.open("c", "usb", 0).is_err());
        m.close("a");
        assert_eq!(m.devices.len(), 1);
        m.close("b");
        assert!(m.devices.is_empty());
    }

    #[test]
    fn a_dead_stream_queues_the_mics_and_reopens_the_same_device() {
        let fake = Fake::with(&[("usb", "Qu-5", 4), ("mac", "MacBook-mikrofon", 1)]);
        let (mut m, _rx) = manager(&fake);
        m.open("a", "usb", 2).unwrap();
        m.open("b", "usb", 3).unwrap();
        assert!(m.supervise(10).is_empty(), "friske enheter gir ingen hendelser");

        // Feilcallbacken melder at strømmen døde.
        fake.dead_flag("usb").store(true, Ordering::Relaxed);
        let ev = m.supervise(1_000);
        assert_eq!(ev.len(), 2, "{ev:?}"); // tapt og gjenåpnet i samme runde, én melding per enhet
        assert!(matches!(&ev[0], AudioEvent::DeviceLost { kind: DeviceKind::Input, device, .. } if device == "Qu-5"));
        assert!(matches!(&ev[1], AudioEvent::DeviceRestored { kind: DeviceKind::Input, device } if device == "Qu-5"));
        assert_eq!(fake.open_count("usb"), 2, "åpnet på nytt");
        assert_eq!(m.open_players(), ["a", "b"]);
        assert!(m.pending_players().is_empty());
        // Samme kanaler som før.
        assert_eq!(m.mics["a"].spec.channel, 2);
        assert_eq!(m.mics["b"].spec.channel, 3);
    }

    #[test]
    fn while_the_device_is_missing_the_mics_wait_and_come_back_when_it_does() {
        let fake = Fake::with(&[("usb", "Qu-5", 4)]);
        let (mut m, _rx) = manager(&fake);
        m.open("a", "usb", 4).unwrap();
        fake.present.lock().unwrap().clear(); // kortet trekkes ut
        fake.dead_flag("usb").store(true, Ordering::Relaxed);
        let ev = m.supervise(1_000_000_000);
        assert_eq!(ev.len(), 1);
        assert!(matches!(&ev[0], AudioEvent::DeviceLost { .. }));
        assert_eq!(m.pending_players(), ["a"]);

        // Ikke før fristen, og aldri nye DeviceLost mens vi venter.
        assert!(m.supervise(1_500_000_000).is_empty());
        assert!(m.supervise(2_100_000_000).is_empty());
        assert_eq!(m.pending_players(), ["a"]);

        fake.present.lock().unwrap().push(("usb".into(), "Qu-5".into(), 4));
        let ev = m.supervise(3_200_000_000);
        assert!(matches!(&ev[..], [AudioEvent::DeviceRestored { device, .. }] if device == "Qu-5"));
        assert!(m.pending_players().is_empty());
        assert_eq!(m.open_players(), ["a"]);
    }

    #[test]
    fn a_missing_device_falls_back_to_the_default_input_when_the_channel_exists() {
        let fake = Fake::with(&[("mac", "MacBook-mikrofon", 1), ("usb", "Headset", 1)]);
        let (mut m, _rx) = manager(&fake);
        m.open("a", "usb", 1).unwrap();
        fake.present.lock().unwrap().retain(|d| d.0 != "usb");
        fake.dead_flag("usb").store(true, Ordering::Relaxed);
        let ev = m.supervise(5);
        assert!(matches!(&ev[..], [AudioEvent::DeviceLost { .. }, AudioEvent::DeviceRestored { device, .. }] if device == "MacBook-mikrofon"));
        assert_eq!(m.mics["a"].key, "mac");

        // Kanal 3 av et 4-kanals kort finnes ikke på standardmikrofonen: da blir den stående i kø.
        let fake = Fake::with(&[("mac", "MacBook-mikrofon", 1), ("usb", "Qu-5", 4)]);
        let (mut m, _rx) = manager(&fake);
        m.open("a", "usb", 3).unwrap();
        fake.present.lock().unwrap().retain(|d| d.0 != "usb");
        fake.dead_flag("usb").store(true, Ordering::Relaxed);
        let ev = m.supervise(5);
        assert_eq!(ev.len(), 1);
        assert_eq!(m.pending_players(), ["a"]);
    }

    #[test]
    fn a_stream_that_stops_calling_back_counts_as_gone_even_without_an_error() {
        let fake = Fake::with(&[("usb", "Qu-5", 2)]);
        let (mut m, _rx) = manager(&fake);
        m.open("a", "usb", 1).unwrap();
        let t0 = m.devices["usb"].opened_ns;
        assert!(m.supervise(t0 + 1_000_000_000).is_empty(), "under fristen");
        // En callback melder seg; fristen regnes fra den.
        m.devices["usb"].last_callback_ns.store(t0 + 1_400_000_000, Ordering::Relaxed);
        assert!(m.supervise(t0 + 2_800_000_000).is_empty());
        let ev = m.supervise(t0 + 3_000_000_000);
        assert!(matches!(&ev[0], AudioEvent::DeviceLost { .. }), "{ev:?}");
    }

    #[test]
    fn closing_a_player_cancels_its_pending_reopen() {
        let fake = Fake::with(&[("usb", "Qu-5", 2)]);
        let (mut m, _rx) = manager(&fake);
        m.open("a", "usb", 1).unwrap();
        fake.present.lock().unwrap().clear();
        fake.dead_flag("usb").store(true, Ordering::Relaxed);
        m.supervise(1);
        m.close("a");
        assert!(m.open_players().is_empty());
        fake.present.lock().unwrap().push(("usb".into(), "Qu-5".into(), 2));
        assert!(m.supervise(10_000_000_000).is_empty());
        assert!(m.devices.is_empty());
    }

    #[test]
    fn a_device_that_refuses_to_open_keeps_the_mic_pending() {
        let fake = Fake::with(&[("usb", "Qu-5", 2)]);
        let (mut m, _rx) = manager(&fake);
        m.open("a", "usb", 1).unwrap();
        fake.refuse.lock().unwrap().insert("usb".into());
        fake.dead_flag("usb").store(true, Ordering::Relaxed);
        let ev = m.supervise(1);
        assert_eq!(ev.len(), 1);
        assert_eq!(m.pending_players(), ["a"]);
        fake.refuse.lock().unwrap().clear();
        let ev = m.supervise(1_000_000_001);
        assert!(matches!(&ev[..], [AudioEvent::DeviceRestored { .. }]));
    }
}
