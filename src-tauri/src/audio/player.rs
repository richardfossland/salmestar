//! Avspilling: [`Renderer`] fyller utgangsbufferet og publiserer hovedklokka.
//!
//! `Renderer` kjenner ikke cpal. Den får et buffer og et [`BlockTiming`] og kan derfor
//! kjøres av cpal-callbacken, av [`NullDriver`] (maskin uten lydutgang, tester) eller direkte
//! i en test med simulerte tidsstempler.
//!
//! Regler for lydtråden: ingen allokering, ingen låser. Alt utenfra kommer inn via atomics
//! ([`Controls`]) eller via kanaler som bare leses med `try_recv`. En sang som byttes ut
//! sendes tilbake på `retire`-kanalen, så den store bufferen frigjøres utenfor lydtråden.

use super::clock::{now_ns, ClockPoint, SongClock, StreamHostMap};
use super::decode::SongAudio;
use crossbeam_channel::{Receiver, Sender};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// En lastet sang.
#[derive(Debug)]
pub struct Song {
    pub audio: SongAudio,
    pub path: String,
}

impl Song {
    pub fn duration_ms(&self) -> f64 {
        self.audio.duration_ms()
    }
}

/// Verdi i `seek_ms` som betyr «ingen søk bestilt».
const NO_SEEK: u64 = u64::MAX;

/// Hvilken side av lyden en enhetshendelse gjelder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceKind {
    Input,
    Output,
}

/// Varsler fra lyden. `SongEnded` sendes fra lydtråden med `try_send` (aldri blokkerende);
/// enhetshendelsene kommer fra kontrolltråden.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AudioEvent {
    /// Sangen spilte ut til slutten.
    SongEnded,
    /// En enhet forsvant eller sluttet å levere (HDMI slått av, USB trukket ut). Klokka står
    /// stille og avspillingen er satt på pause. `detail` er norsk tekst om hva som skjedde.
    DeviceLost { kind: DeviceKind, device: String, detail: String },
    /// Enheten (eller standardenheten) er åpnet igjen.
    DeviceRestored { kind: DeviceKind, device: String },
}

/// Det kommandotråden styrer og lydtråden leser.
#[derive(Debug)]
pub struct Controls {
    playing: AtomicBool,
    seek_ms: AtomicU64,
    ended: AtomicBool,
}

impl Default for Controls {
    fn default() -> Self {
        Self { playing: AtomicBool::new(false), seek_ms: AtomicU64::new(NO_SEEK), ended: AtomicBool::new(false) }
    }
}

impl Controls {
    pub fn set_playing(&self, playing: bool) {
        self.playing.store(playing, Ordering::Release);
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Acquire)
    }

    /// Bestill søk. Utføres ved neste buffer.
    pub fn request_seek(&self, ms: f64) {
        self.ended.store(false, Ordering::Release);
        self.seek_ms.store(ms.max(0.0).to_bits(), Ordering::Release);
    }

    pub fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// Brukes når en sang som allerede er spilt ut flyttes til ny utgang.
    pub fn mark_ended(&self) {
        self.ended.store(true, Ordering::Release);
    }

    /// Nullstill «ferdig»-flagget (ny sang).
    pub fn clear_ended(&self) {
        self.ended.store(false, Ordering::Release);
    }
}

/// Tidsstemplene til ett utgangsbuffer, slik cpal gir dem (ns i strømmens egen tid) pluss
/// vertstiden da callbacken startet.
#[derive(Debug, Clone, Copy)]
pub struct BlockTiming {
    pub callback_ns: u64,
    pub playback_ns: u64,
    pub host_now_ns: u64,
}

/// Lengden på inn- og uttoningen ved start, pause og søk. Fjerner klikk.
const FADE_SECONDS: f64 = 0.005;

pub struct Renderer {
    out_rate: u32,
    out_channels: usize,
    song: Option<Arc<Song>>,
    /// Posisjon i sangens egne rammer.
    pos: f64,
    gain: f32,
    map: StreamHostMap,
    controls: Arc<Controls>,
    clock: Arc<SongClock>,
    /// Kanalene under er bare koblet til tråder som aldri parkerer på dem (de poller med
    /// `try_recv`), så `try_send`/`try_recv` her går uten lås og uten å vekke noen.
    song_rx: Receiver<Arc<Song>>,
    retire_tx: Sender<Arc<Song>>,
    events_tx: Sender<AudioEvent>,
    /// En sang som skulle leveres tilbake mens retire-kanalen var full. Beholdes (og leveres
    /// senere) i stedet for å slippes i lydtråden.
    stash: Option<Arc<Song>>,
}

impl Renderer {
    pub fn new(
        out_rate: u32,
        out_channels: usize,
        controls: Arc<Controls>,
        clock: Arc<SongClock>,
        song_rx: Receiver<Arc<Song>>,
        retire_tx: Sender<Arc<Song>>,
        events_tx: Sender<AudioEvent>,
    ) -> Self {
        Self {
            out_rate,
            out_channels: out_channels.max(1),
            song: None,
            pos: 0.0,
            gain: 0.0,
            map: StreamHostMap::default(),
            controls,
            clock,
            song_rx,
            retire_tx,
            events_tx,
            stash: None,
        }
    }

    pub fn out_rate(&self) -> u32 {
        self.out_rate
    }

    pub fn out_channels(&self) -> usize {
        self.out_channels
    }

    /// Fyller `out` (interleaved, `out_channels` kanaler) og publiserer klokka.
    pub fn render(&mut self, out: &mut [f32], timing: BlockTiming) {
        let ch = self.out_channels;
        let frames_out = out.len() / ch;
        self.map.observe(timing.callback_ns, timing.host_now_ns);
        let audible_ns = self.map.to_host_ns(timing.playback_ns);

        // Lever tilbake en sang som ble stående igjen forrige gang.
        if let Some(old) = self.stash.take() {
            if let Err(e) = self.retire_tx.try_send(old) {
                self.stash = Some(e.into_inner());
            }
        }
        // Ta ikke imot en ny sang før den forrige er levert, så en sang aldri må slippes her.
        if self.stash.is_none() {
            if let Ok(song) = self.song_rx.try_recv() {
                if let Some(old) = self.song.replace(song) {
                    if let Err(e) = self.retire_tx.try_send(old) {
                        self.stash = Some(e.into_inner());
                    }
                }
                self.pos = 0.0;
                self.gain = 0.0;
            }
        }

        let seek = self.controls.seek_ms.swap(NO_SEEK, Ordering::AcqRel);
        if seek != NO_SEEK {
            if let Some(song) = &self.song {
                let ms = f64::from_bits(seek);
                self.pos = (ms / 1000.0 * song.audio.sample_rate as f64).min(song.audio.frames() as f64);
                // Fade inn fra stillhet etter et hopp.
                self.gain = 0.0;
            }
        }

        out.fill(0.0);
        let mut ended_now = false;
        // Arc-klone er en atomisk teller, ikke en allokering, og kan aldri bli siste referanse.
        if let Some(song) = self.song.clone() {
            let playing = self.controls.is_playing();
            let target = if playing { 1.0f32 } else { 0.0 };
            let fade_step = (1.0 / (FADE_SECONDS * self.out_rate as f64)) as f32;
            let ratio = song.audio.sample_rate as f64 / self.out_rate as f64;
            let total = song.audio.frames();
            let last = total.saturating_sub(1);
            let samples = &song.audio.samples[..];

            for frame in out.chunks_exact_mut(ch) {
                if self.gain == 0.0 && target == 0.0 {
                    break; // frosset: resten er stillhet
                }
                if self.pos >= total as f64 {
                    // Slutten nådd. Meldingen sendes bare første gang (ikke under nedtoningen etterpå).
                    ended_now = !self.controls.has_ended();
                    self.gain = 0.0;
                    break;
                }
                if self.gain < target {
                    self.gain = (self.gain + fade_step).min(target);
                } else if self.gain > target {
                    self.gain = (self.gain - fade_step).max(target);
                }
                let i1 = self.pos as usize;
                let t = (self.pos - i1 as f64) as f32;
                let i0 = i1.saturating_sub(1);
                let i2 = (i1 + 1).min(last);
                let i3 = (i1 + 2).min(last);
                let l = hermite(samples[i0 * 2], samples[i1 * 2], samples[i2 * 2], samples[i3 * 2], t) * self.gain;
                let r = hermite(samples[i0 * 2 + 1], samples[i1 * 2 + 1], samples[i2 * 2 + 1], samples[i3 * 2 + 1], t)
                    * self.gain;
                match ch {
                    1 => frame[0] = (l + r) * 0.5,
                    _ => {
                        frame[0] = l;
                        frame[1] = r;
                    }
                }
                self.pos += ratio;
            }
        }

        if ended_now {
            self.controls.playing.store(false, Ordering::Release);
            self.controls.ended.store(true, Ordering::Release);
            // SongEnded eier ingen heap, så en full kanal frigjør ingenting her.
            let _ = self.events_tx.try_send(AudioEvent::SongEnded);
            if let Some(song) = &self.song {
                self.pos = song.audio.frames() as f64;
            }
        }

        // Ankeret ligger ved slutten av bufferet: «pos lyder når bufferet er spilt ut».
        let block_ns = (frames_out as f64 / self.out_rate as f64 * 1.0e9) as u64;
        let song_ms = match &self.song {
            Some(song) => self.pos / song.audio.sample_rate as f64 * 1000.0,
            None => 0.0,
        };
        let running = self.controls.is_playing() && !self.controls.has_ended() && self.song.is_some();
        self.clock.publish(ClockPoint { host_ns: audible_ns + block_ns, song_ms, running });
    }
}

/// Fire-punkts Hermite (Catmull-Rom). Gir nøyaktig `y1` ved `t == 0`, så samplerate-lik
/// avspilling er bit-eksakt.
#[inline]
fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + y1
}

/// Reservedriver uten lydkort: kaller `Renderer::render` i sanntid fra en egen tråd.
/// Brukes når maskinen mangler lydutgang og når `SALMESTAR_NULL_AUDIO=1` (tester, CI).
pub struct NullDriver {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

pub const NULL_RATE: u32 = 48_000;
const NULL_BLOCK_FRAMES: usize = 256;

impl NullDriver {
    pub fn start(mut renderer: Renderer) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("salmestar-null-audio".into())
            .spawn(move || {
                let mut buf = vec![0.0f32; NULL_BLOCK_FRAMES * renderer.out_channels];
                let block_ns = (NULL_BLOCK_FRAMES as u64 * 1_000_000_000) / u64::from(renderer.out_rate);
                let start = std::time::Instant::now();
                let mut k = 0u64;
                while !thread_stop.load(Ordering::Relaxed) {
                    let due = Duration::from_nanos(k * block_ns);
                    let elapsed = start.elapsed();
                    if elapsed < due {
                        std::thread::sleep(due - elapsed);
                    }
                    // Strømtiden er den ideelle tidslinja; «avspilling» skjer én blokk senere.
                    renderer.render(
                        &mut buf,
                        BlockTiming { callback_ns: k * block_ns, playback_ns: (k + 1) * block_ns, host_now_ns: now_ns() },
                    );
                    k += 1;
                }
            })
            .expect("kunne ikke starte nulldriver");
        Self { stop, thread: Some(thread) }
    }
}

impl Drop for NullDriver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crossbeam_channel::bounded;

    pub const SR: u32 = 48_000;

    /// Sinus som stereo-sang.
    pub fn sine_song(freq: f32, seconds: f32, rate: u32) -> Arc<Song> {
        let frames = (seconds * rate as f32) as usize;
        let mut samples = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v = (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * 0.5;
            samples.push(v);
            samples.push(v);
        }
        Arc::new(Song { audio: SongAudio { sample_rate: rate, samples }, path: "sinus".into() })
    }

    pub struct Rig {
        pub renderer: Renderer,
        pub controls: Arc<Controls>,
        pub clock: Arc<SongClock>,
        pub song_tx: Sender<Arc<Song>>,
        pub retire_rx: Receiver<Arc<Song>>,
        pub events_rx: Receiver<AudioEvent>,
        pub k: u64,
        pub host_epoch: u64,
    }

    pub const BLOCK: usize = 256;

    impl Rig {
        pub fn new(out_rate: u32) -> Self {
            let controls = Arc::new(Controls::default());
            let clock = Arc::new(SongClock::default());
            let (song_tx, song_rx) = bounded(4);
            let (retire_tx, retire_rx) = bounded(4);
            let (events_tx, events_rx) = bounded(8);
            let renderer =
                Renderer::new(out_rate, 2, Arc::clone(&controls), Arc::clone(&clock), song_rx, retire_tx, events_tx);
            Self { renderer, controls, clock, song_tx, retire_rx, events_rx, k: 0, host_epoch: 4_000_000_000, }
        }

        /// Ett buffer med simulerte tidsstempler: strømtid fra 10^12, 15 ms utgangsforsinkelse,
        /// null jitter. Returnerer lyden.
        pub fn block(&mut self) -> Vec<f32> {
            let rate = self.renderer.out_rate as u64;
            let block_ns = BLOCK as u64 * 1_000_000_000 / rate;
            let stream = 1_000_000_000_000u64 + self.k * block_ns;
            let mut out = vec![0.0f32; BLOCK * 2];
            self.renderer.render(
                &mut out,
                BlockTiming {
                    callback_ns: stream,
                    playback_ns: stream + 15_000_000,
                    host_now_ns: self.host_epoch + self.k * block_ns,
                },
            );
            self.k += 1;
            out
        }

        pub fn blocks(&mut self, n: usize) -> Vec<f32> {
            (0..n).flat_map(|_| self.block()).collect()
        }
    }

    #[test]
    fn plays_the_loaded_song_bit_exact_at_equal_rates() {
        let mut rig = Rig::new(SR);
        let song = sine_song(440.0, 1.0, SR);
        rig.song_tx.send(Arc::clone(&song)).unwrap();
        rig.controls.set_playing(true);
        let out = rig.blocks(20);
        // Etter 5 ms fade er lyden identisk med kilden.
        let skip = (0.006 * SR as f64) as usize * 2;
        assert_eq!(&out[skip..skip + 2000], &song.audio.samples[skip..skip + 2000]);
        // Fade: første ramme er stille.
        assert_eq!(out[0], 0.0);
    }

    #[test]
    fn position_is_counted_from_played_samples() {
        let mut rig = Rig::new(SR);
        rig.song_tx.send(sine_song(440.0, 5.0, SR)).unwrap();
        rig.controls.set_playing(true);
        rig.blocks(100); // 100 * 256 = 25 600 rammer = 533,33 ms
        let p = rig.clock.read();
        assert!(p.running);
        assert!((p.song_ms - 533.333).abs() < 0.01, "{}", p.song_ms);
    }

    #[test]
    fn clock_includes_the_reported_output_latency() {
        // Bufferet som akkurat er rendret lyder først 15 ms (forsinkelsen) senere. Klokka skal
        // si at det som er hørbart *nå* (callback-tidspunktet) ligger 15 ms + én buffer bak
        // enden av det som er rendret.
        let mut rig = Rig::new(SR);
        rig.song_tx.send(sine_song(440.0, 5.0, SR)).unwrap();
        rig.controls.set_playing(true);
        rig.blocks(100);
        let k = rig.k - 1;
        let block_ns = BLOCK as u64 * 1_000_000_000 / SR as u64;
        let now = rig.host_epoch + k * block_ns; // da siste callback startet
        let heard_now = rig.clock.song_ms_at(now);
        // Rendret t.o.m. 533,33 ms; 15 ms forsinkelse + denne bufferets 5,33 ms er ikke hørt ennå.
        let expected = 533.333 - 15.0 - 256.0 / 48.0;
        assert!((heard_now - expected).abs() < 0.05, "{heard_now} vs {expected}");
    }

    #[test]
    fn pause_freezes_the_clock_and_play_resumes_from_there() {
        let mut rig = Rig::new(SR);
        rig.song_tx.send(sine_song(440.0, 5.0, SR)).unwrap();
        rig.controls.set_playing(true);
        rig.blocks(50);
        rig.controls.set_playing(false);
        rig.blocks(3); // fade ut
        let frozen = rig.clock.read();
        assert!(!frozen.running);
        let silent = rig.blocks(10);
        assert!(silent.iter().all(|s| *s == 0.0));
        let after = rig.clock.read();
        assert_eq!(after.song_ms, frozen.song_ms);
        assert!(frozen.song_ms > 266.0 && frozen.song_ms < 275.0, "{}", frozen.song_ms);
        rig.controls.set_playing(true);
        rig.blocks(10);
        assert!(rig.clock.read().song_ms > frozen.song_ms + 50.0);
    }

    #[test]
    fn seek_moves_the_clock_while_paused_and_playing() {
        let mut rig = Rig::new(SR);
        rig.song_tx.send(sine_song(440.0, 10.0, SR)).unwrap();
        rig.blocks(1);
        rig.controls.request_seek(3_000.0);
        rig.blocks(1);
        let p = rig.clock.read();
        assert!(!p.running);
        assert_eq!(p.song_ms, 3_000.0);
        rig.controls.set_playing(true);
        rig.controls.request_seek(7_000.0);
        rig.blocks(10);
        let p = rig.clock.read();
        assert!(p.running);
        assert!((p.song_ms - (7_000.0 + 2560.0 / 48.0)).abs() < 0.01, "{}", p.song_ms);
    }

    #[test]
    fn song_end_stops_clock_at_duration_and_sends_event() {
        let mut rig = Rig::new(SR);
        rig.song_tx.send(sine_song(440.0, 0.5, SR)).unwrap();
        rig.controls.set_playing(true);
        rig.blocks(120); // 0,64 s
        let p = rig.clock.read();
        assert!(!p.running);
        assert_eq!(p.song_ms, 500.0);
        assert!(rig.controls.has_ended());
        assert!(!rig.controls.is_playing());
        assert_eq!(rig.events_rx.try_recv(), Ok(AudioEvent::SongEnded));
        assert!(rig.events_rx.try_recv().is_err(), "bare én melding per slutt");
    }

    #[test]
    fn resamples_song_to_the_output_rate_and_keeps_the_pitch() {
        // 44,1 kHz-fil spilt på 48 kHz-utgang: samme varighet, samme tone.
        let mut rig = Rig::new(SR);
        rig.song_tx.send(sine_song(440.0, 2.0, 44_100)).unwrap();
        rig.controls.set_playing(true);
        let out = rig.blocks(300); // 1,6 s
        let mono: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        let p = rig.clock.read();
        assert!((p.song_ms - 1600.0).abs() < 0.1, "{}", p.song_ms);
        // Null-kryssinger i ett sekund etter fade: 440 Hz → 440 oppgående kryssinger.
        let seg = &mono[SR as usize / 10..SR as usize / 10 + SR as usize];
        let crossings = seg.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((439..=441).contains(&crossings), "{crossings}");
        // Og interpolasjonen er ren: avviket fra en ideell sinus er lite.
        let worst = (SR as usize / 10..SR as usize / 2)
            .map(|i| {
                let src_pos = i as f64 * 44_100.0 / SR as f64;
                let ideal = (std::f64::consts::TAU * 440.0 * src_pos / 44_100.0).sin() as f32 * 0.5;
                (mono[i] - ideal).abs()
            })
            .fold(0.0f32, f32::max);
        assert!(worst < 0.002, "{worst}");
    }

    #[test]
    fn replaced_song_is_handed_back_instead_of_freed_in_the_audio_thread() {
        let mut rig = Rig::new(SR);
        let first = sine_song(440.0, 1.0, SR);
        rig.song_tx.send(Arc::clone(&first)).unwrap();
        rig.blocks(1);
        rig.song_tx.send(sine_song(220.0, 1.0, SR)).unwrap();
        rig.blocks(1);
        let retired = rig.retire_rx.try_recv().expect("gammel sang skal komme tilbake");
        assert!(Arc::ptr_eq(&retired, &first));
        assert_eq!(rig.clock.read().song_ms, 0.0);
    }

    #[test]
    fn a_full_retire_channel_never_makes_the_audio_thread_drop_a_song() {
        let controls = Arc::new(Controls::default());
        let clock = Arc::new(SongClock::default());
        let (song_tx, song_rx) = bounded(4);
        let (retire_tx, retire_rx) = bounded(1); // plass til bare én
        let (events_tx, _e) = bounded(1);
        let mut r = Renderer::new(SR, 2, controls, clock, song_rx.clone(), retire_tx, events_tx);
        let timing = BlockTiming { callback_ns: 0, playback_ns: 0, host_now_ns: 0 };
        let mut buf = vec![0.0f32; 128];
        let songs: Vec<Arc<Song>> = (0..4).map(|i| sine_song(200.0 + i as f32, 0.1, SR)).collect();
        let weak: Vec<_> = songs.iter().map(Arc::downgrade).collect();
        for s in songs {
            song_tx.send(s).unwrap(); // eneste sterke referanser er nå i køen
        }
        r.render(&mut buf, timing); // A inn
        r.render(&mut buf, timing); // B inn, A ut til retire (plassen fylt)
        r.render(&mut buf, timing); // C inn, B får ikke plass: blir i stash
        assert!(weak[1].upgrade().is_some(), "B er ikke droppet i lydtråden");
        r.render(&mut buf, timing); // stash fortsatt full: D tas ikke imot
        assert_eq!(song_rx.len(), 1, "D venter i køen");
        assert!(weak[1].upgrade().is_some());
        // Kontrolltråden tømmer retire-kanalen; neste buffer leverer B og tar imot D.
        let a = retire_rx.try_recv().unwrap();
        assert!(Arc::ptr_eq(&a, &weak[0].upgrade().unwrap()));
        r.render(&mut buf, timing);
        assert_eq!(retire_rx.try_recv().map(|b| Arc::ptr_eq(&b, &weak[1].upgrade().unwrap())), Ok(true));
        assert_eq!(song_rx.len(), 0, "D er tatt imot");
    }

    #[test]
    fn mono_and_surround_outputs_get_the_stereo_image_in_the_first_channels() {
        for ch in [1usize, 6] {
            let controls = Arc::new(Controls::default());
            let clock = Arc::new(SongClock::default());
            let (song_tx, song_rx) = bounded(1);
            let (retire_tx, _r) = bounded(1);
            let (events_tx, _e) = bounded(1);
            let mut r = Renderer::new(SR, ch, Arc::clone(&controls), clock, song_rx, retire_tx, events_tx);
            song_tx.send(sine_song(440.0, 1.0, SR)).unwrap();
            controls.set_playing(true);
            let mut buf = vec![0.0f32; 1024 * ch];
            r.render(&mut buf, BlockTiming { callback_ns: 0, playback_ns: 0, host_now_ns: 0 });
            let energy: f32 = buf.chunks_exact(ch).map(|f| f[0].abs()).sum();
            assert!(energy > 1.0, "kanal 0 stille ved {ch} kanaler");
            if ch == 6 {
                assert!(buf.chunks_exact(ch).all(|f| f[2..].iter().all(|s| *s == 0.0)));
            }
        }
    }
}
