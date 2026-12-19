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
//!   leveres tilbake dit de kan frigjøres. Callbacken allokerer og låser aldri.

use super::clock::{now_ns, SongClock, StreamHostMap};
use super::pitch::PitchTracker;
use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError, Sender};
use salmestar_protocol::PitchFrame;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// Maks frames i én chunk fra callbacken til spillertråden.
pub const CHUNK_FRAMES: usize = 4096;
/// Chunker per spiller i omløp. 16 × 4096 rammer er over 1,3 s ved 48 kHz.
const POOL_CHUNKS: usize = 16;
/// Maks antall mikrofoner (spillere) på én enhet.
const MAX_MICS: usize = 16;

// ---------------------------------------------------------------------------
// Enhetsliste
// ---------------------------------------------------------------------------

/// En inngangsenhet slik frontenden ser den.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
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

/// Callback-sidens del av en spillers mikrofon.
pub struct MicTap {
    running: Arc<AtomicBool>,
    /// Kanalindeks, 0-basert.
    channel: usize,
    free_rx: Receiver<Vec<f32>>,
    free_tx: Sender<Vec<f32>>,
    work_tx: Sender<Chunk>,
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
}

impl InputCallback {
    pub fn new(channels: usize, sample_rate: u32, join_rx: Receiver<MicTap>, left_tx: Sender<MicTap>) -> Self {
        Self {
            channels: channels.max(1),
            sample_rate,
            map: StreamHostMap::default(),
            list: Vec::with_capacity(MAX_MICS),
            join_rx,
            left_tx,
            frame_counter: 0,
        }
    }

    /// Kalles fra cpal-callbacken. Allokerer ikke.
    pub fn process(&mut self, data: &[f32], timing: InputTiming) {
        let channels = self.channels;
        let frames = data.len() / channels;
        self.map.observe(timing.callback_ns, timing.host_now_ns);
        let block_host_ns = self.map.to_host_ns(timing.capture_ns);

        while self.list.len() < MAX_MICS {
            let Ok(mic) = self.join_rx.try_recv() else { break };
            self.list.push(mic);
        }

        let ns_per_frame = 1.0e9 / f64::from(self.sample_rate);
        for mic in &self.list {
            if !mic.running.load(Ordering::Relaxed) {
                continue;
            }
            let mut offset = 0;
            while offset < frames {
                let n = (frames - offset).min(CHUNK_FRAMES);
                // Ingen ledig buffer: spilleren henger etter. Chunken kastes, og indeksen
                // som teller videre gjør at analysen ser hullet og starter et nytt vindu.
                if let Ok(mut buf) = mic.free_rx.try_recv() {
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
                    if let Err(e) = mic.work_tx.try_send(chunk) {
                        // Aldri frigjør bufferet her; gi det tilbake til puljen.
                        let _ = mic.free_tx.try_send(e.into_inner().samples);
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

// ---------------------------------------------------------------------------
// Spillertråden
// ---------------------------------------------------------------------------

/// Gjør chunker om til `PitchFrame`-er med `t` i sangklokka.
pub struct MicWorker {
    player_id: String,
    tracker: PitchTracker,
    clock: Arc<SongClock>,
    frames_tx: Sender<PitchFrame>,
    free_tx: Sender<Vec<f32>>,
}

impl MicWorker {
    pub fn new(
        player_id: String,
        sample_rate: u32,
        clock: Arc<SongClock>,
        frames_tx: Sender<PitchFrame>,
        free_tx: Sender<Vec<f32>>,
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
            // Full kanal: mottakeren henger etter, og da er den nyeste rammen den viktigste
            // som kastes sist. Vi kaster heller denne enn å blokkere.
            let _ = frames_tx.try_send(frame);
        });
        let _ = free_tx.try_send(chunk.samples);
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

/// Lager en mikrofon: `MicTap` til callbacken og en tråd som analyserer chunkene.
pub fn spawn_mic(
    player_id: &str,
    channel_index: usize,
    sample_rate: u32,
    clock: Arc<SongClock>,
    frames_tx: Sender<PitchFrame>,
) -> (MicTap, MicHandle) {
    let running = Arc::new(AtomicBool::new(true));
    let (free_tx, free_rx) = bounded::<Vec<f32>>(POOL_CHUNKS);
    let (work_tx, work_rx) = bounded::<Chunk>(POOL_CHUNKS);
    for _ in 0..POOL_CHUNKS {
        let _ = free_tx.try_send(Vec::with_capacity(CHUNK_FRAMES));
    }
    let mut worker = MicWorker::new(player_id.to_string(), sample_rate, clock, frames_tx, free_tx.clone());
    let thread_running = Arc::clone(&running);
    let thread = std::thread::Builder::new()
        .name(format!("salmestar-mic-{player_id}"))
        .spawn(move || {
            while thread_running.load(Ordering::Relaxed) {
                match work_rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(chunk) => worker.handle_chunk(chunk),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("kunne ikke starte mikrofontråd");
    let tap = MicTap { running: Arc::clone(&running), channel: channel_index, free_rx, free_tx, work_tx };
    (tap, MicHandle { running, thread: Some(thread) })
}

// ---------------------------------------------------------------------------
// Enheter og kontrolltråden
// ---------------------------------------------------------------------------

/// En åpen enhet. Slippes strømmen, lukkes enheten.
struct OpenDevice {
    _stream: cpal::Stream,
    channels: u16,
    sample_rate: u32,
    join_tx: Sender<MicTap>,
    left_rx: Receiver<MicTap>,
    dead: Arc<AtomicBool>,
    players: Vec<String>,
}

fn open_device(device: &cpal::Device) -> Result<OpenDevice> {
    let default = device
        .default_input_config()
        .map_err(|e| anyhow!("Enheten har ingen inngangskonfigurasjon: {e}"))?;
    let channels = default.channels();
    let sample_rate = default.sample_rate();
    let (join_tx, join_rx) = bounded::<MicTap>(MAX_MICS);
    let (left_tx, left_rx) = bounded::<MicTap>(MAX_MICS);
    let dead = Arc::new(AtomicBool::new(false));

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
        let mut callback = InputCallback::new(usize::from(channels), sample_rate, join_rx.clone(), left_tx.clone());
        let thread_dead = Arc::clone(&dead);
        let result = device.build_input_stream(
            cpal::StreamConfig { buffer_size: size, ..base },
            move |data: &[f32], info: &cpal::InputCallbackInfo| {
                let ts = info.timestamp();
                callback.process(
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
                    thread_dead.store(true, Ordering::Relaxed);
                }
            },
            None,
        );
        match result {
            Ok(stream) => {
                stream.play().map_err(|e| anyhow!("Kunne ikke starte mikrofonen: {e}"))?;
                return Ok(OpenDevice {
                    _stream: stream,
                    channels,
                    sample_rate,
                    join_tx,
                    left_rx,
                    dead,
                    players: Vec::new(),
                });
            }
            Err(e) => last_err = Some(e),
        }
    }
    Err(anyhow!("Kunne ikke åpne mikrofonen: {}", last_err.map(|e| e.to_string()).unwrap_or_default()))
}

/// Holder styr på åpne enheter og spillernes mikrofoner. Eies av kontrolltråden, siden
/// `cpal::Stream` ikke kan flyttes mellom tråder.
pub struct InputManager {
    devices: HashMap<String, OpenDevice>,
    mics: HashMap<String, (String, MicHandle)>,
    clock: Arc<SongClock>,
    frames_tx: Sender<PitchFrame>,
}

impl InputManager {
    pub fn new(clock: Arc<SongClock>, frames_tx: Sender<PitchFrame>) -> Self {
        Self { devices: HashMap::new(), mics: HashMap::new(), clock, frames_tx }
    }

    /// Åpner `device_id` (tom streng eller «default» = standardenhet) og setter `player_id` på
    /// kanal `channel` (1–N).
    pub fn open(&mut self, player_id: &str, device_id: &str, channel: u16) -> Result<()> {
        self.close(player_id);
        let host = cpal::default_host();
        let device = if device_id.is_empty() || device_id == "default" {
            host.default_input_device().context("Fant ingen standard mikrofon")?
        } else {
            let id: cpal::DeviceId =
                device_id.parse().map_err(|_| anyhow!("Ugyldig enhets-id: {device_id}"))?;
            host.device_by_id(&id).with_context(|| format!("Fant ikke lydenheten {device_id}"))?
        };
        let key = device.id().map(|i| i.to_string()).unwrap_or_else(|_| device_id.to_string());

        if self.devices.get(&key).is_some_and(|d| d.dead.load(Ordering::Relaxed)) {
            self.devices.remove(&key);
        }
        if !self.devices.contains_key(&key) {
            self.devices.insert(key.clone(), open_device(&device)?);
        }
        let dev = self.devices.get_mut(&key).expect("nettopp satt inn");
        if channel == 0 || channel > dev.channels {
            let n = dev.channels;
            if dev.players.is_empty() {
                self.devices.remove(&key);
            }
            bail!("Kanal {channel} finnes ikke: enheten har {n} kanal(er)");
        }
        let (tap, handle) = spawn_mic(
            player_id,
            usize::from(channel) - 1,
            dev.sample_rate,
            Arc::clone(&self.clock),
            self.frames_tx.clone(),
        );
        dev.join_tx.try_send(tap).map_err(|_| anyhow!("Enheten tar ikke flere mikrofoner"))?;
        dev.players.push(player_id.to_string());
        self.mics.insert(player_id.to_string(), (key, handle));
        Ok(())
    }

    pub fn close(&mut self, player_id: &str) {
        let Some((key, handle)) = self.mics.remove(player_id) else { return };
        drop(handle); // stopper og venter på tråden; callbacken ser at mikrofonen er ferdig
        if let Some(dev) = self.devices.get_mut(&key) {
            dev.players.retain(|p| p != player_id);
            if dev.players.is_empty() {
                // Siste mikrofon: lukk enheten (slipper strømmen) og venter ikke på callbacken.
                self.devices.remove(&key);
            }
        }
    }

    pub fn close_all(&mut self) {
        let ids: Vec<String> = self.mics.keys().cloned().collect();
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

    pub fn open_players(&self) -> Vec<String> {
        let mut v: Vec<String> = self.mics.keys().cloned().collect();
        v.sort();
        v
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::audio::clock::ClockPoint;

    const SR: u32 = 48_000;

    pub struct MicRig {
        pub cb: InputCallback,
        pub join_tx: Sender<MicTap>,
        pub left_rx: Receiver<MicTap>,
    }

    pub fn rig(channels: usize) -> MicRig {
        let (join_tx, join_rx) = bounded(MAX_MICS);
        let (left_tx, left_rx) = bounded(MAX_MICS);
        MicRig { cb: InputCallback::new(channels, SR, join_rx, left_tx), join_tx, left_rx }
    }

    /// Interleaved blokk der kanal `c` har `sig[c]`.
    fn interleave(sig: &[Vec<f32>]) -> Vec<f32> {
        let n = sig[0].len();
        (0..n).flat_map(|i| sig.iter().map(move |s| s[i])).collect()
    }

    fn tone(freq: f64, start: usize, n: usize) -> Vec<f32> {
        (start..start + n).map(|i| (std::f64::consts::TAU * freq * i as f64 / f64::from(SR)).sin() as f32 * 0.4).collect()
    }

    #[test]
    fn each_player_gets_only_their_own_channel() {
        let mut r = rig(2);
        let (w1_tx, w1_rx) = bounded(4);
        let (w2_tx, w2_rx) = bounded(4);
        let mk = |ch: usize, work_tx: Sender<Chunk>| {
            let (free_tx, free_rx) = bounded(4);
            for _ in 0..4 {
                free_tx.send(Vec::with_capacity(CHUNK_FRAMES)).unwrap();
            }
            MicTap { running: Arc::new(AtomicBool::new(true)), channel: ch, free_rx, free_tx, work_tx }
        };
        r.join_tx.send(mk(0, w1_tx)).unwrap();
        r.join_tx.send(mk(1, w2_tx)).unwrap();
        let block = interleave(&[vec![0.25; 100], vec![-0.5; 100]]);
        r.cb.process(&block, InputTiming { callback_ns: 0, capture_ns: 0, host_now_ns: 0 });
        let a = w1_rx.try_recv().unwrap();
        let b = w2_rx.try_recv().unwrap();
        assert!(a.samples.iter().all(|s| *s == 0.25) && a.samples.len() == 100);
        assert!(b.samples.iter().all(|s| *s == -0.5) && b.samples.len() == 100);
        assert_eq!((a.start_index, b.start_index), (0, 0));
        r.cb.process(&block, InputTiming { callback_ns: 2_000_000, capture_ns: 2_000_000, host_now_ns: 2_000_000 });
        assert_eq!(w1_rx.try_recv().unwrap().start_index, 100);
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
        let (work_tx, work_rx) = bounded(2);
        let (free_tx, free_rx) = bounded(2);
        for _ in 0..2 {
            free_tx.send(Vec::with_capacity(CHUNK_FRAMES)).unwrap();
        }
        r.join_tx
            .send(MicTap { running: Arc::new(AtomicBool::new(true)), channel: 0, free_rx, free_tx, work_tx })
            .unwrap();
        for k in 0..5u64 {
            r.cb.process(&[0.1; 128], InputTiming { callback_ns: k, capture_ns: k, host_now_ns: k });
        }
        let got: Vec<u64> = work_rx.try_iter().map(|c| c.start_index).collect();
        assert_eq!(got, [0, 128], "to buffere i puljen, resten kastes");
    }

    /// Hele veien med simulerte tidsstempler: sinus i kanal 2 av et 2-kanals kort, med støy
    /// i kanal 1, gjennom callback, analysetråd og sangklokke.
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
        let other = tone(311.0, 0, SR as usize * 2); // kanal 1 synger noe helt annet
        let cap_delay_ns = 4_000_000u64; // callbacken kommer 4 ms etter at lyden ble fanget
        for k in 0..(SR as usize * 2 / block) {
            let from = k * block;
            let data = interleave(&[other[from..from + block].to_vec(), sine_a4[from..from + block].to_vec()]);
            let capture_host = 1_000_000_000 + (from as f64 / f64::from(SR) * 1e9) as u64;
            // Strømtid med vilkårlig epoke.
            let stream = 55_000_000_000 + capture_host;
            r.cb.process(
                &data,
                InputTiming {
                    callback_ns: stream + cap_delay_ns,
                    capture_ns: stream,
                    host_now_ns: capture_host + cap_delay_ns,
                },
            );
            // Gi analysetråden tid, ellers kastes chunker i denne ikke-sanntids-testen.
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
        // t: vinduets midte i sangtid. Sangtid = (host - 1 s). Første vindu 0..2048 samples,
        // midten 1024 = 21,33 ms.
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
        let (free_tx, _free_rx) = bounded(4);
        let mut w = MicWorker::new("x".into(), SR, clock, frames_tx, free_tx);
        w.handle_chunk(Chunk { samples: tone(440.0, 0, 4096), start_index: 0, host_ns: 0 });
        assert!(frames_rx.try_recv().is_err());
    }
}
