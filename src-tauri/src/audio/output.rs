//! Lydutgangen og oppsynet med den.
//!
//! [`OutputSource`] åpner en utgang (cpal, eller nulldriveren) og gir tilbake en [`OpenedOutput`]
//! med et `dead`-flagg som feilcallbacken setter. [`OutputSupervisor`] eies av kontrolltråden og
//! ser etter to ting: at `dead` er satt, og at klokka har sluttet å bli publisert (callbacks som
//! uteblir uten feilmelding, typisk når HDMI-TV-en slås av).
//!
//! Når utgangen er borte: strømmen droppes (så ingen callback skriver til klokka lenger), klokka
//! fryses på siste kjente posisjon med `running = false`, avspillingen settes på pause og
//! `AudioEvent::DeviceLost` sendes. Så prøves det å åpne standardutgangen på nytt hvert
//! sekund. Lykkes det, flyttes sangen og posisjonen over til den nye utgangen og
//! `DeviceRestored` sendes. Avspillingen starter ikke av seg selv.

use super::clock::{now_ns, ClockPoint, SongClock};
use super::format::{is_supported, render_into, unsupported_message, SCRATCH_SAMPLES};
use super::player::{AudioEvent, BlockTiming, Controls, DeviceKind, NullDriver, Renderer, Song, NULL_RATE};
use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use crossbeam_channel::Sender;
use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Så lenge uten at klokka publiseres før utgangen regnes som borte.
pub const STALE_NS: u64 = 750_000_000;
/// Tid mellom forsøk på å åpne utgangen på nytt.
pub const RETRY_NS: u64 = 1_000_000_000;

/// Lager en `Renderer` for en utgang med gitt samplerate og kanalantall.
pub type RendererFactory = Box<dyn Fn(u32, usize) -> Renderer + Send>;

pub struct OpenedOutput {
    /// Holder strømmen i live; slippes den, stopper callbackene.
    pub guard: Box<dyn Any>,
    pub name: String,
    pub sample_rate: u32,
    /// Settes av feilcallbacken når strømmen er død.
    pub dead: Arc<AtomicBool>,
}

pub trait OutputSource: Send {
    fn open(&mut self, make_renderer: &dyn Fn(u32, usize) -> Renderer) -> Result<OpenedOutput>;
}

/// Hva frontenden og `status` får vite om utgangen.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputStatus {
    pub name: String,
    pub sample_rate: u32,
    /// `Some` så lenge utgangen mangler. Norsk tekst.
    pub error: Option<String>,
}

impl OutputStatus {
    pub fn starting() -> Self {
        Self { name: "ingen lydutgang".into(), sample_rate: NULL_RATE, error: None }
    }
}

// ---------------------------------------------------------------------------
// Kilder
// ---------------------------------------------------------------------------

/// Ingen lydkort: klokka går i sanntid uten lyd. Bare når det er bedt om (`SALMESTAR_NULL_AUDIO`).
pub struct NullOutput;

impl OutputSource for NullOutput {
    fn open(&mut self, make_renderer: &dyn Fn(u32, usize) -> Renderer) -> Result<OpenedOutput> {
        let driver = NullDriver::start(make_renderer(NULL_RATE, 2));
        Ok(OpenedOutput {
            guard: Box::new(driver),
            name: "ingen lydutgang".into(),
            sample_rate: NULL_RATE,
            dead: Arc::new(AtomicBool::new(false)),
        })
    }
}

/// Standard lydutgang via cpal.
pub struct CpalOutput;

impl OutputSource for CpalOutput {
    fn open(&mut self, make_renderer: &dyn Fn(u32, usize) -> Renderer) -> Result<OpenedOutput> {
        let host = cpal::default_host();
        let device = host.default_output_device().context("Fant ingen lydutgang")?;
        let name = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "lydutgang".into());
        let default = device
            .default_output_config()
            .map_err(|e| anyhow!("Lydutgangen «{name}» har ingen konfigurasjon: {e}"))?;
        let format = default.sample_format();
        if !is_supported(format) {
            bail!("{}", unsupported_message(format));
        }
        let rate = default.sample_rate();
        let channels = default.channels();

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
        let dead = Arc::new(AtomicBool::new(false));
        let mut last_err = None;
        for size in sizes {
            let config = cpal::StreamConfig { buffer_size: size, ..base };
            let renderer = make_renderer(rate, usize::from(channels));
            let result = match format {
                SampleFormat::F32 => build_output::<f32>(&device, config, renderer, &dead),
                SampleFormat::I16 => build_output::<i16>(&device, config, renderer, &dead),
                SampleFormat::U16 => build_output::<u16>(&device, config, renderer, &dead),
                SampleFormat::I32 => build_output::<i32>(&device, config, renderer, &dead),
                SampleFormat::F64 => build_output::<f64>(&device, config, renderer, &dead),
                other => bail!("{}", unsupported_message(other)),
            };
            match result {
                Ok(stream) => {
                    stream.play().map_err(|e| anyhow!("Kunne ikke starte lydutgangen «{name}»: {e}"))?;
                    return Ok(OpenedOutput { guard: Box::new(stream), name, sample_rate: rate, dead });
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(anyhow!("Kunne ikke åpne lydutgangen «{name}»: {}", last_err.map(|e| e.to_string()).unwrap_or_default()))
    }
}

fn build_output<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut renderer: Renderer,
    dead: &Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let mut scratch = vec![0.0f32; SCRATCH_SAMPLES];
    let dead = Arc::clone(dead);
    device.build_output_stream(
        config,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let ts = info.timestamp();
            render_into::<T>(
                &mut renderer,
                &mut scratch,
                data,
                BlockTiming {
                    callback_ns: ts.callback.as_nanos() as u64,
                    playback_ns: ts.playback.as_nanos() as u64,
                    host_now_ns: now_ns(),
                },
            );
        },
        move |err| {
            if !matches!(
                err.kind(),
                cpal::ErrorKind::Xrun | cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied
            ) {
                eprintln!("[lyd] utgangsstrømmen feilet: {err}");
                dead.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

// ---------------------------------------------------------------------------
// Oppsynet
// ---------------------------------------------------------------------------

pub struct OutputSupervisor {
    source: Box<dyn OutputSource>,
    make_renderer: RendererFactory,
    current: Option<OpenedOutput>,
    opened_ns: u64,
    status: Arc<Mutex<OutputStatus>>,
    clock: Arc<SongClock>,
    controls: Arc<Controls>,
    song_tx: Sender<Arc<Song>>,
    /// Sangen som er lastet nå, så den kan flyttes til en ny utgang.
    current_song: Arc<Mutex<Option<Arc<Song>>>>,
    next_try_ns: u64,
    /// Posisjonen sangen sto på da utgangen forsvant.
    lost_pos_ms: Option<f64>,
    /// Utgangen har vært borte, så neste vellykkede åpning er en gjenoppretting.
    was_lost: bool,
}

impl OutputSupervisor {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: Box<dyn OutputSource>,
        make_renderer: RendererFactory,
        status: Arc<Mutex<OutputStatus>>,
        clock: Arc<SongClock>,
        controls: Arc<Controls>,
        song_tx: Sender<Arc<Song>>,
        current_song: Arc<Mutex<Option<Arc<Song>>>>,
    ) -> Self {
        Self {
            source,
            make_renderer,
            current: None,
            opened_ns: 0,
            status,
            clock,
            controls,
            song_tx,
            current_song,
            next_try_ns: 0,
            lost_pos_ms: None,
            was_lost: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.current.is_some()
    }

    /// Kalles av kontrolltråden med jevne mellomrom. Returnerer hendelser som skal ut.
    pub fn supervise(&mut self, now: u64) -> Vec<AudioEvent> {
        let mut events = Vec::new();

        if let Some(cur) = &self.current {
            let published = self.clock.read().host_ns.max(self.opened_ns);
            let why = if cur.dead.load(Ordering::Relaxed) {
                Some("utgangsstrømmen feilet")
            } else if now > published + STALE_NS {
                Some("utgangen sluttet å hente lyd")
            } else {
                None
            };
            if let Some(why) = why {
                let name = cur.name.clone();
                events.push(self.lose(now, &name, &format!("Lydutgangen «{name}» er borte: {why}. Prøver å åpne den igjen.")));
            }
        }

        if self.current.is_none() && now >= self.next_try_ns {
            match self.source.open(&*self.make_renderer) {
                Ok(opened) => {
                    self.opened_ns = now_ns().max(now);
                    {
                        let mut s = self.status.lock().expect("lås");
                        s.name = opened.name.clone();
                        s.sample_rate = opened.sample_rate;
                        s.error = None;
                    }
                    let name = opened.name.clone();
                    self.current = Some(opened);
                    self.carry_song_over();
                    if self.was_lost {
                        self.was_lost = false;
                        events.push(AudioEvent::DeviceRestored { kind: DeviceKind::Output, device: name });
                    }
                }
                Err(e) => {
                    self.next_try_ns = now + RETRY_NS;
                    let detail = format!("{e:#}");
                    let first = {
                        let mut s = self.status.lock().expect("lås");
                        let first = s.error.is_none();
                        s.error = Some(detail.clone());
                        first
                    };
                    if first {
                        self.was_lost = true;
                        self.freeze(now);
                        events.push(AudioEvent::DeviceLost {
                            kind: DeviceKind::Output,
                            device: self.status.lock().expect("lås").name.clone(),
                            detail,
                        });
                    }
                }
            }
        }
        events
    }

    /// Dropper utgangen og fryser klokka.
    fn lose(&mut self, now: u64, name: &str, detail: &str) -> AudioEvent {
        self.current = None; // slipper strømmen og venter til callbackene er ferdige
        self.was_lost = true;
        self.next_try_ns = now + RETRY_NS;
        self.freeze(now);
        self.status.lock().expect("lås").error = Some(detail.to_string());
        AudioEvent::DeviceLost { kind: DeviceKind::Output, device: name.to_string(), detail: detail.to_string() }
    }

    fn freeze(&mut self, now: u64) {
        let p = self.clock.read();
        // Siste kjente hørbare posisjon: ankeret, eller litt før det hvis ankeret ligger fram i tid.
        let pos = if p.running && now < p.host_ns { self.clock.song_ms_at(now) } else { p.song_ms };
        self.controls.set_playing(false);
        self.lost_pos_ms = Some(pos);
        self.clock.publish(ClockPoint { host_ns: now, song_ms: pos, running: false });
    }

    /// Gir den nye utgangen sangen og posisjonen den gamle hadde.
    fn carry_song_over(&mut self) {
        let Some(pos) = self.lost_pos_ms.take() else { return };
        // Er det en ny sang på vei (lastet mens utgangen var borte), er den allerede i køen.
        if !self.song_tx.is_empty() {
            return;
        }
        let Some(song) = self.current_song.lock().expect("lås").clone() else { return };
        if self.song_tx.try_send(song).is_err() {
            return;
        }
        let ended = self.controls.has_ended();
        self.controls.request_seek(pos);
        if ended {
            self.controls.mark_ended();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::player::tests::sine_song;
    use crossbeam_channel::{bounded, Receiver};

    #[derive(Clone, Default)]
    struct FakeOut {
        /// Neste åpning feiler med denne meldingen.
        fail: Arc<Mutex<Option<String>>>,
        opens: Arc<Mutex<u32>>,
        last_dead: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    }

    impl OutputSource for FakeOut {
        fn open(&mut self, _make: &dyn Fn(u32, usize) -> Renderer) -> Result<OpenedOutput> {
            if let Some(msg) = self.fail.lock().unwrap().clone() {
                bail!("{msg}");
            }
            *self.opens.lock().unwrap() += 1;
            let dead = Arc::new(AtomicBool::new(false));
            *self.last_dead.lock().unwrap() = Some(Arc::clone(&dead));
            Ok(OpenedOutput { guard: Box::new(()), name: "Samsung TV (HDMI)".into(), sample_rate: 48_000, dead })
        }
    }

    struct Rig {
        sup: OutputSupervisor,
        fake: FakeOut,
        clock: Arc<SongClock>,
        controls: Arc<Controls>,
        song_rx: Receiver<Arc<Song>>,
        song_slot: Arc<Mutex<Option<Arc<Song>>>>,
        status: Arc<Mutex<OutputStatus>>,
    }

    fn rig() -> Rig {
        let fake = FakeOut::default();
        let clock = Arc::new(SongClock::default());
        let controls = Arc::new(Controls::default());
        let (song_tx, song_rx) = bounded(4);
        let (retire_tx, _retire_rx) = bounded(4);
        let (events_tx, _events_rx) = bounded(4);
        let status = Arc::new(Mutex::new(OutputStatus::starting()));
        let song_slot: Arc<Mutex<Option<Arc<Song>>>> = Arc::default();
        let (c2, k2, s2) = (Arc::clone(&controls), Arc::clone(&clock), song_rx.clone());
        let make: RendererFactory = Box::new(move |rate, ch| {
            Renderer::new(rate, ch, Arc::clone(&c2), Arc::clone(&k2), s2.clone(), retire_tx.clone(), events_tx.clone())
        });
        let sup = OutputSupervisor::new(
            Box::new(fake.clone()),
            make,
            Arc::clone(&status),
            Arc::clone(&clock),
            Arc::clone(&controls),
            song_tx,
            Arc::clone(&song_slot),
        );
        Rig { sup, fake, clock, controls, song_rx, song_slot, status }
    }

    fn open(r: &mut Rig) {
        assert!(r.sup.supervise(0).is_empty());
        assert!(r.sup.is_open());
    }

    /// Simulerer at renderer har publisert en spillende klokke.
    fn playing_at(r: &Rig, host_ns: u64, song_ms: f64) {
        r.controls.set_playing(true);
        r.clock.publish(ClockPoint { host_ns, song_ms, running: true });
    }

    #[test]
    fn opens_at_start_and_reports_the_device() {
        let mut r = rig();
        open(&mut r);
        let s = r.status.lock().unwrap().clone();
        assert_eq!((s.name.as_str(), s.sample_rate, s.error), ("Samsung TV (HDMI)", 48_000, None));
    }

    #[test]
    fn a_dead_output_freezes_the_clock_pauses_and_reports() {
        let mut r = rig();
        open(&mut r);
        let t0 = now_ns();
        playing_at(&r, t0 + 20_000_000, 12_345.0);
        r.fake.last_dead.lock().unwrap().as_ref().unwrap().store(true, Ordering::Relaxed);
        *r.fake.fail.lock().unwrap() = Some("Fant ingen lydutgang".into());

        let ev = r.sup.supervise(t0 + 100_000_000);
        assert!(matches!(&ev[..], [AudioEvent::DeviceLost { kind: DeviceKind::Output, device, detail }]
            if device == "Samsung TV (HDMI)" && detail.contains("borte")), "{ev:?}");
        assert!(!r.sup.is_open());
        let p = r.clock.read();
        assert!(!p.running, "klokka står");
        assert!((p.song_ms - 12_345.0).abs() < 100.0);
        assert!(!r.controls.is_playing());
        // Klokka går ikke videre med vertstiden.
        assert_eq!(r.clock.song_ms_at(t0 + 10_000_000_000), p.song_ms);
        assert!(r.status.lock().unwrap().error.as_deref().unwrap().contains("borte"));
    }

    #[test]
    fn an_output_that_stops_pulling_audio_is_detected_without_any_error() {
        let mut r = rig();
        open(&mut r);
        let t0 = now_ns();
        playing_at(&r, t0 + 20_000_000, 5_000.0);
        // Ingen nye publiseringer. Under fristen er alt vel…
        assert!(r.sup.supervise(t0 + 500_000_000).is_empty());
        // …over fristen er utgangen borte, og posisjonen er den siste kjente (ikke 5 s + 1 s).
        *r.fake.fail.lock().unwrap() = Some("borte".into());
        let ev = r.sup.supervise(t0 + 1_000_000_000);
        assert!(matches!(&ev[..], [AudioEvent::DeviceLost { .. }]), "{ev:?}");
        assert_eq!(r.clock.read().song_ms, 5_000.0);
        assert!(!r.clock.is_running());
    }

    #[test]
    fn a_publishing_output_is_never_considered_stale() {
        let mut r = rig();
        open(&mut r);
        let t0 = now_ns();
        for k in 0..100u64 {
            let now = t0 + k * 100_000_000;
            playing_at(&r, now + 20_000_000, k as f64 * 100.0);
            assert!(r.sup.supervise(now).is_empty());
        }
    }

    #[test]
    fn it_retries_every_second_without_repeating_the_event_and_then_restores_the_song() {
        let mut r = rig();
        open(&mut r);
        let song = sine_song(440.0, 5.0, 48_000);
        *r.song_slot.lock().unwrap() = Some(Arc::clone(&song));
        let t0 = now_ns();
        playing_at(&r, t0 + 20_000_000, 3_210.0);
        r.fake.last_dead.lock().unwrap().as_ref().unwrap().store(true, Ordering::Relaxed);
        *r.fake.fail.lock().unwrap() = Some("Fant ingen lydutgang".into());
        assert_eq!(r.sup.supervise(t0 + 50_000_000).len(), 1);

        // Mens TV-en er av: ingen nye hendelser, og nytt forsøk først etter ett sekund.
        let opens_before = *r.fake.opens.lock().unwrap();
        for ms in [200u64, 600, 1_000, 1_049, 1_500, 2_000] {
            assert!(r.sup.supervise(t0 + ms * 1_000_000).is_empty());
        }
        assert_eq!(*r.fake.opens.lock().unwrap(), opens_before);
        assert!(r.song_rx.is_empty());

        // TV-en slås på igjen.
        *r.fake.fail.lock().unwrap() = None;
        let ev = r.sup.supervise(t0 + 2_600_000_000);
        assert!(matches!(&ev[..], [AudioEvent::DeviceRestored { kind: DeviceKind::Output, device }]
            if device == "Samsung TV (HDMI)"), "{ev:?}");
        assert!(r.sup.is_open());
        assert!(r.status.lock().unwrap().error.is_none());
        // Sangen er sendt til den nye utgangen, og søk til der den sto er bestilt. Ingen auto-play.
        let handed = r.song_rx.try_recv().expect("sangen følger med");
        assert!(Arc::ptr_eq(&handed, &song));
        assert!(!r.controls.is_playing());
    }

    #[test]
    fn a_song_loaded_while_the_output_was_gone_is_not_overwritten_by_the_old_one() {
        let mut r = rig();
        open(&mut r);
        let old = sine_song(440.0, 5.0, 48_000);
        *r.song_slot.lock().unwrap() = Some(old);
        let t0 = now_ns();
        playing_at(&r, t0 + 20_000_000, 1_000.0);
        r.fake.last_dead.lock().unwrap().as_ref().unwrap().store(true, Ordering::Relaxed);
        *r.fake.fail.lock().unwrap() = Some("borte".into());
        r.sup.supervise(t0 + 50_000_000);
        // Ny sang lastes mens vi venter (engine legger den i køen og i sporet).
        let newer = sine_song(220.0, 5.0, 48_000);
        *r.song_slot.lock().unwrap() = Some(Arc::clone(&newer));
        r.sup.song_tx.try_send(Arc::clone(&newer)).unwrap();
        *r.fake.fail.lock().unwrap() = None;
        r.sup.supervise(t0 + 1_200_000_000);
        let first = r.song_rx.try_recv().unwrap();
        assert!(Arc::ptr_eq(&first, &newer));
        assert!(r.song_rx.try_recv().is_err(), "ingen ekstra kopi av den gamle");
    }

    #[test]
    fn a_failing_start_is_reported_once_with_the_reason_and_recovers_later() {
        let mut r = rig();
        *r.fake.fail.lock().unwrap() = Some("Fant ingen lydutgang".into());
        let ev = r.sup.supervise(0);
        assert!(matches!(&ev[..], [AudioEvent::DeviceLost { detail, .. }] if detail == "Fant ingen lydutgang"));
        assert_eq!(r.status.lock().unwrap().error.as_deref(), Some("Fant ingen lydutgang"));
        assert!(r.sup.supervise(500_000_000).is_empty());
        assert!(r.sup.supervise(1_500_000_000).is_empty());
        *r.fake.fail.lock().unwrap() = None;
        let ev = r.sup.supervise(2_600_000_000);
        assert!(matches!(&ev[..], [AudioEvent::DeviceRestored { .. }]));
        assert!(r.status.lock().unwrap().error.is_none());
    }
}
