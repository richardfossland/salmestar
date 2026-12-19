//! Tester på tvers av modulene, med genererte sinustoner (ikke ekte sang).
//!
//! - Filer (wav generert i testen, ogg og mp3 fra `testdata/`) dekodes og spilles.
//! - `AudioEngine` kjøres med nulldriver og sjekkes mot veggklokka: Tick-ene kommer jevnt.
//! - «Loopback»: en sinusfil spilles gjennom `Renderer`, lydbufferet mates inn som mikrofon
//!   med simulerte cpal-tidsstempler, og rammene må ha riktig tone og riktig `t`.
//! - Ignorerte tester mot ekte lydkort, som kjøres for hånd (se bunnen).

use super::clock::now_ns;
use super::decode::decode_file;
use super::engine::{AudioEngine, NULL_AUDIO_ENV};
use super::input::tests::rig;
use super::input::CpalSource;
use super::output::{OpenedOutput, OutputSource};
use super::player::{DeviceKind, NullDriver, Renderer, NULL_RATE};
use std::sync::atomic::{AtomicBool, Ordering};
use super::input::{spawn_mic, InputTiming};
use super::player::tests::{Rig, BLOCK, SR};
use super::player::{AudioEvent, Song};
use crossbeam_channel::bounded;
use salmestar_protocol::{HostEvent, PitchFrame};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn testdata(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/audio/testdata").join(name)
}

fn temp_wav(name: &str, freq: f64, seconds: f64, rate: u32, channels: u16) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("salmestar-lyd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let frames = (seconds * f64::from(rate)) as usize;
    let mut data: Vec<u8> = Vec::with_capacity(frames * usize::from(channels) * 2);
    for i in 0..frames {
        let v = ((std::f64::consts::TAU * freq * i as f64 / f64::from(rate)).sin() * 0.5 * 32767.0) as i16;
        for _ in 0..channels {
            data.extend_from_slice(&v.to_le_bytes());
        }
    }
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    wav.extend_from_slice(&(channels * 2).to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    std::fs::write(&path, wav).unwrap();
    path
}

/// Null-kryssinger (oppover) per sekund i venstre kanal fra `from` i `len` rammer: frekvensen.
fn measured_hz(samples: &[f32], rate: u32) -> f64 {
    let mono: Vec<f32> = samples.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    let crossings = mono.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    crossings as f64 / (mono.len() as f64 / f64::from(rate))
}

#[test]
fn wav_ogg_and_mp3_decode_to_the_same_440_hz_tone() {
    let wav = temp_wav("a4.wav", 440.0, 1.0, 44_100, 1);
    for (path, label) in [(wav, "wav"), (testdata("sine440.ogg"), "ogg"), (testdata("sine440.mp3"), "mp3")] {
        let audio = decode_file(&path).unwrap_or_else(|e| panic!("{label}: {e:#}"));
        assert_eq!(audio.sample_rate, 44_100, "{label}");
        assert!(audio.duration_ms() > 990.0 && audio.duration_ms() < 1100.0, "{label}: {} ms", audio.duration_ms());
        // Hopp over starten (mp3-koderforsinkelse) og mål frekvensen i et halvt sekund.
        let seg = &audio.samples[2 * 8_000..2 * 8_000 + 2 * 22_050];
        let hz = measured_hz(seg, 44_100);
        assert!((hz - 440.0).abs() < 2.0, "{label}: {hz} Hz");
    }
}

#[test]
fn decoding_a_missing_or_broken_file_gives_a_norwegian_error() {
    let err = decode_file(Path::new("/finnes/ikke.ogg")).unwrap_err();
    assert!(format!("{err:#}").contains("Kunne ikke åpne"), "{err:#}");
    let junk = std::env::temp_dir().join(format!("salmestar-lyd-{}-junk.ogg", std::process::id()));
    std::fs::write(&junk, vec![0x42u8; 4096]).unwrap();
    assert!(decode_file(&junk).is_err());
}

/// Motor med nulldriver og en samler for Tick-er.
type TickLog = Arc<Mutex<Vec<(Instant, f64)>>>;

fn null_engine() -> (AudioEngine, TickLog) {
    std::env::set_var(NULL_AUDIO_ENV, "1");
    let ticks: TickLog = Arc::default();
    let sink_ticks = Arc::clone(&ticks);
    let engine = AudioEngine::new(Arc::new(move |e| {
        if let HostEvent::Tick { song_ms } = e {
            sink_ticks.lock().unwrap().push((Instant::now(), song_ms));
        }
    }))
    .unwrap();
    (engine, ticks)
}

#[test]
#[ignore = "tidsfølsom mot veggklokka; feiler under last (f.eks. parallelle bygg). Kjør med `cargo test -- --ignored` på en rolig maskin"]
fn a_file_plays_from_the_commands_and_ticks_arrive_evenly() {
    let (engine, ticks) = null_engine();
    assert_eq!(engine.play().unwrap_err().to_string(), "Ingen sang er lastet");

    let wav = temp_wav("tick.wav", 440.0, 10.0, 44_100, 2);
    let info = engine.load_song(&wav).unwrap();
    assert_eq!(info.sample_rate, 44_100);
    assert!((info.duration_ms - 10_000.0).abs() < 1.0);

    // Lastet, men ikke spilt: bare frosne Tick-er (posisjon 0), hvert 100. ms, ikke 60 i sekundet.
    std::thread::sleep(Duration::from_millis(250));
    let before = ticks.lock().unwrap().len();
    // 60 Hz ville gitt ca. 15. Romslig grense, siden en travel maskin kan gi litt ekstra.
    assert!(before < 10, "{before} tick uten avspilling");
    assert!(ticks.lock().unwrap().iter().all(|t| t.1 == 0.0));

    engine.play().unwrap();
    let t_play = Instant::now();
    std::thread::sleep(Duration::from_millis(1_500));
    let status = engine.status();
    assert!(status.playing && status.loaded);
    // Posisjonen følger veggklokka (nulldriveren har én buffers forsinkelse, ~5 ms). Romslig
    // toleranse, siden testen også kjører på en maskin med mye annen last.
    let wall_ms = t_play.elapsed().as_secs_f64() * 1000.0;
    assert!((status.position_ms - wall_ms).abs() < 120.0, "{} vs {wall_ms}", status.position_ms);

    engine.pause();
    std::thread::sleep(Duration::from_millis(100));
    let paused_at = engine.status().position_ms;
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(engine.status().position_ms, paused_at, "pausen holder posisjonen");
    assert!(!engine.status().playing);

    let all: Vec<(Instant, f64)> = ticks.lock().unwrap().iter().skip(before).cloned().collect();
    let running: Vec<&(Instant, f64)> = all.iter().filter(|t| t.0 < t_play + Duration::from_millis(1_500)).collect();
    // 1,5 s à 60 Hz = 90.
    assert!((60..=98).contains(&running.len()), "{} tick på 1,5 s", running.len());
    let gaps: Vec<f64> = running.windows(2).map(|w| (w[1].0 - w[0].0).as_secs_f64() * 1000.0).collect();
    let max_gap = gaps.iter().cloned().fold(0.0, f64::max);
    let mean_gap = gaps.iter().sum::<f64>() / gaps.len() as f64;
    assert!(max_gap < 150.0, "største mellomrom {max_gap} ms");
    assert!((mean_gap - 16.67).abs() < 5.0, "snitt {mean_gap} ms");
    assert!(running.windows(2).all(|w| w[1].1 >= w[0].1), "Tick-ene går aldri bakover");

    // Søk mens pauset flytter posisjonen og gir en Tick.
    let n = ticks.lock().unwrap().len();
    engine.seek(4_000.0).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(engine.status().position_ms, 4_000.0);
    assert!(ticks.lock().unwrap().len() > n);
    assert_eq!(ticks.lock().unwrap().last().unwrap().1, 4_000.0);

    // Fortsetter fra 4 s, ikke fra 0.
    engine.play().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let p = engine.status().position_ms;
    assert!(p > 4_200.0 && p < 4_500.0, "{p}");

    engine.stop();
    std::thread::sleep(Duration::from_millis(150));
    let s = engine.status();
    assert!(!s.playing);
    assert_eq!(s.position_ms, 0.0);
}

#[test]
fn song_end_is_reported_and_play_restarts_from_the_beginning() {
    let (engine, _ticks) = null_engine();
    let wav = temp_wav("kort.wav", 330.0, 0.4, 48_000, 1);
    engine.load_song(&wav).unwrap();
    let events = engine.events();
    engine.play().unwrap();
    assert_eq!(events.recv_timeout(Duration::from_secs(2)), Ok(AudioEvent::SongEnded));
    let s = engine.status();
    assert!(s.ended && !s.playing);
    assert!((s.position_ms - 400.0).abs() < 1.0, "{}", s.position_ms);
    engine.play().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let p = engine.status().position_ms;
    assert!(p > 50.0 && p < 200.0, "spilles om igjen fra start: {p}");
}

#[test]
fn seek_is_clamped_and_bad_input_is_rejected() {
    let (engine, _ticks) = null_engine();
    assert!(engine.seek(100.0).is_err());
    engine.load_song(&temp_wav("klem.wav", 440.0, 1.0, 48_000, 1)).unwrap();
    engine.seek(99_999.0).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(engine.status().position_ms, engine.status().duration_ms);
    engine.seek(-50.0).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(engine.status().position_ms, 0.0);
    assert!(engine.seek(f64::NAN).is_err());
}

/// Lydutgang som kan «trekkes ut»: en nulldriver som render på ekte, men med `dead` og `refuse`
/// styrt av testen.
#[derive(Clone, Default)]
struct PullableOutput {
    refuse: Arc<AtomicBool>,
    dead: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl OutputSource for PullableOutput {
    fn open(&mut self, make: &dyn Fn(u32, usize) -> Renderer) -> anyhow::Result<OpenedOutput> {
        if self.refuse.load(Ordering::Relaxed) {
            anyhow::bail!("Fant ingen lydutgang");
        }
        let dead = Arc::new(AtomicBool::new(false));
        *self.dead.lock().unwrap() = Some(Arc::clone(&dead));
        Ok(OpenedOutput {
            guard: Box::new(NullDriver::start(make(NULL_RATE, 2))),
            name: "Samsung TV (HDMI)".into(),
            sample_rate: NULL_RATE,
            dead,
        })
    }
}

/// Når HDMI-TV-en slås av: klokka og Tick-ene fryser, avspillingen settes på pause, `DeviceLost`
/// sendes, og når utgangen kommer tilbake fortsetter sangen fra samme sted (uten å spille av seg selv).
#[test]
fn losing_the_output_freezes_everything_and_regaining_it_resumes_from_the_same_spot() {
    let out = PullableOutput::default();
    let ticks: TickLog = Arc::default();
    let sink_ticks = Arc::clone(&ticks);
    let engine = AudioEngine::with_sources(
        Arc::new(move |e| {
            if let HostEvent::Tick { song_ms } = e {
                sink_ticks.lock().unwrap().push((Instant::now(), song_ms));
            }
        }),
        Box::new(out.clone()),
        Box::new(CpalSource),
    )
    .unwrap();
    let events = engine.events();
    engine.load_song(&temp_wav("tv.wav", 440.0, 20.0, 44_100, 2)).unwrap();
    engine.play().unwrap();
    std::thread::sleep(Duration::from_millis(600));
    let before = engine.status();
    assert!(before.playing && before.output_error.is_none());
    assert!(before.position_ms > 400.0);

    // TV-en slås av: feil i strømmen, og enheten er borte når vi prøver igjen.
    out.refuse.store(true, Ordering::Relaxed);
    out.dead.lock().unwrap().as_ref().unwrap().store(true, Ordering::Relaxed);
    let lost = events.recv_timeout(Duration::from_secs(2)).expect("DeviceLost");
    let AudioEvent::DeviceLost { kind, device, detail } = lost else { panic!("{lost:?}") };
    assert_eq!((kind, device.as_str()), (DeviceKind::Output, "Samsung TV (HDMI)"));
    assert!(detail.contains("borte"), "{detail}");

    let frozen = engine.status();
    assert!(!frozen.playing, "pauset");
    assert!(frozen.output_error.is_some());
    assert!(frozen.position_ms >= before.position_ms - 5.0 && frozen.position_ms < before.position_ms + 300.0);
    assert!(engine.play().unwrap_err().to_string().contains("Lydutgangen mangler"));
    assert!(!engine.clock().is_running());

    // Klokka står: posisjonen er den samme om en halv sekund, og Tick-ene gjentar den.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(engine.status().position_ms, frozen.position_ms);
    let tail: Vec<f64> = ticks.lock().unwrap().iter().rev().take(4).map(|t| t.1).collect();
    assert!(tail.iter().all(|p| *p == frozen.position_ms), "{tail:?} vs {}", frozen.position_ms);
    assert!(events.try_recv().is_err(), "ingen nye DeviceLost mens vi venter");

    // TV-en slås på igjen.
    out.refuse.store(false, Ordering::Relaxed);
    let back = events.recv_timeout(Duration::from_secs(3)).expect("DeviceRestored");
    assert_eq!(back, AudioEvent::DeviceRestored { kind: DeviceKind::Output, device: "Samsung TV (HDMI)".into() });
    std::thread::sleep(Duration::from_millis(200));
    let s = engine.status();
    assert!(s.output_error.is_none());
    assert!(!s.playing, "spiller ikke av seg selv");
    assert!((s.position_ms - frozen.position_ms).abs() < 1.0, "{} vs {}", s.position_ms, frozen.position_ms);
    engine.play().unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let p = engine.status().position_ms;
    assert!(p > frozen.position_ms + 300.0 && p < frozen.position_ms + 600.0, "{p}");
}

/// Uten lydutgang ved oppstart: motoren starter, sier hvorfor, og tar utgangen i bruk når den kommer.
#[test]
fn a_missing_output_at_startup_is_reported_not_silently_replaced_by_a_fake_one() {
    let out = PullableOutput::default();
    out.refuse.store(true, Ordering::Relaxed);
    let engine = AudioEngine::with_sources(Arc::new(|_| {}), Box::new(out.clone()), Box::new(CpalSource)).unwrap();
    let st = engine.status();
    assert_eq!(st.output_error.as_deref(), Some("Fant ingen lydutgang"));
    engine.load_song(&temp_wav("uten.wav", 440.0, 5.0, 48_000, 1)).unwrap();
    assert!(engine.play().is_err());
    assert!(matches!(engine.events().try_recv(), Ok(AudioEvent::DeviceLost { kind: DeviceKind::Output, .. })));
    out.refuse.store(false, Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(1_300));
    assert!(engine.status().output_error.is_none());
    engine.play().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(engine.status().position_ms > 100.0);
}

/// Hele kjeden uten maskinvare. En 440 Hz sinusfil dekodes, spilles av `Renderer` (44,1 kHz-fil
/// til 48 kHz-utgang, 15 ms utgangsforsinkelse), og lyden mates som kanal 2 i et 2-kanals kort
/// med 7 ms lyd-/ADC-forsinkelse og 3 ms sen callback. Rammene må vise A4 og ha `t` lik
/// sangtiden til vindumidten pluss de 7 ms.
#[test]
#[ignore = "tidsfølsom mot veggklokka; feiler under last (f.eks. parallelle bygg). Kjør med `cargo test -- --ignored` på en rolig maskin"]
fn sine_file_played_and_picked_up_gives_the_right_tone_and_song_time() {
    let wav = temp_wav("loop.wav", 440.0, 3.0, 44_100, 2);
    let audio = decode_file(&wav).unwrap();
    let mut out = Rig::new(SR);
    out.song_tx.send(Arc::new(Song { audio, path: "loop".into() })).unwrap();
    out.controls.set_playing(true);

    // Spill 2 s og ta vare på det som kom ut.
    let blocks = 2 * SR as usize / BLOCK;
    let heard: Vec<f32> = out.blocks(blocks);
    let host_epoch = out.host_epoch;
    let acoustic_ns = 7_000_000u64;
    let latency_ns = 15_000_000u64; // samme som Rig

    let (frames_tx, frames_rx) = bounded::<PitchFrame>(1024);
    let mut mic = rig(2);
    let (tap, _handle) = spawn_mic("loop", 1, SR, out.clock.clone(), frames_tx);
    mic.join_tx.send(tap).unwrap();

    let mic_block = 480usize;
    let total = heard.len() / 2;
    for (k, start) in (0..total - mic_block + 1).step_by(mic_block).enumerate() {
        // Kanal 1 (indeks 0) er stille, kanal 2 har det som kom ut av høyttaleren (venstre).
        let data: Vec<f32> =
            (0..mic_block).flat_map(|i| [0.0, heard[(start + i) * 2]]).collect();
        // Lyden i utgangsramme n lød i høyttaleren på vertstid host_epoch + latency + n/48k, og
        // fanges 7 ms senere. Strømtiden til inngangen har en helt annen epoke.
        let n_ns = (start as f64 / f64::from(SR) * 1e9) as u64;
        let capture_host = host_epoch + latency_ns + n_ns + acoustic_ns;
        let stream = 91_000_000_000 + capture_host;
        mic.cb.process(
            &data,
            InputTiming { callback_ns: stream + 3_000_000, capture_ns: stream, host_now_ns: capture_host + 3_000_000 },
        );
        // Mat inn omtrent i sanntid (40 ms lyd per 40 ms). Mates det mye raskere, forbigår
        // tonehøydetråden blokker når maskinen er opptatt, og da forskyves rammene i testen.
        if k % 4 == 3 {
            std::thread::sleep(Duration::from_millis(40));
        }
    }
    // Tonehøydetråden kan ligge etter når maskinen er opptatt: vent til det ikke kommer flere rammer
    // på 300 ms (men ikke lenger enn 10 s), i stedet for å gjette en fast ventetid.
    let mut frames: Vec<PitchFrame> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last_new = Instant::now();
    while Instant::now() < deadline && last_new.elapsed() < Duration::from_millis(300) {
        let before = frames.len();
        frames.extend(frames_rx.try_iter());
        if frames.len() > before {
            last_new = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(frames.len() > 90, "{} rammer", frames.len());

    // Hopp over de første rammene (fade-in på 5 ms og vinduer som delvis er stille).
    let steady: Vec<&PitchFrame> = frames.iter().filter(|f| f.t > 80.0).collect();
    assert!(steady.len() > 80);
    for f in &steady {
        let m = f.midi.expect("tone");
        assert!((m - 69.0).abs() < 0.1, "midi {m} ved t={}", f.t);
        assert!(f.clarity > 0.9 && f.rms > 0.3);
    }
    // t = sangtid ved vindumidten (+ 7 ms lyden brukte fram til mikrofonen). Vindu i (fra 0):
    // midten er mikrofonsample 1024 + 960 i.
    for (i, f) in frames.iter().enumerate() {
        let expected = (1024.0 + 960.0 * i as f64) / 48.0 + 7.0;
        assert!((f.t - expected).abs() < 0.5, "ramme {i}: t={} forventet {expected}", f.t);
    }
}

/// Bare oppslag, ingen strøm åpnes (ingen mikrofontillatelse trengs). Uten lydkort er listen tom.
#[test]
fn listing_inputs_does_not_panic_and_describes_each_device() {
    if let Ok(devices) = super::input::list_inputs() {
        for d in &devices {
            println!("{} | {} | {} kanaler | {} Hz | standard: {}", d.id, d.name, d.channels, d.sample_rate, d.is_default);
            assert!(d.channels >= 1 && d.sample_rate >= 8_000 && !d.id.is_empty());
        }
    }
}

#[test]
fn now_ns_is_monotone() {
    let a = now_ns();
    std::thread::sleep(Duration::from_millis(2));
    assert!(now_ns() >= a + 1_500_000);
}

// ---------------------------------------------------------------------------
// Mot ekte lydkort. Kjøres for hånd:
//   cargo test -p salmestar real_ -- --ignored --nocapture --test-threads=1
// ---------------------------------------------------------------------------

#[test]
#[ignore = "bruker ekte lydutgang og spiller en 440 Hz-tone i 1 s"]
fn real_output_plays_a_file_and_the_clock_runs() {
    std::env::remove_var(NULL_AUDIO_ENV);
    let engine = AudioEngine::new(Arc::new(|_| {})).unwrap();
    println!("utgang: {} @ {} Hz", engine.status().output, engine.status().output_sample_rate);
    engine.load_song(&temp_wav("ekte.wav", 440.0, 2.0, 44_100, 2)).unwrap();
    engine.play().unwrap();
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_millis(1_000));
    let pos = engine.status().position_ms;
    println!("posisjon {pos:.1} ms etter {:.1} ms veggtid", t0.elapsed().as_secs_f64() * 1000.0);
    assert!(pos > 800.0 && pos < 1_050.0);
}

#[test]
#[ignore = "åpner standardmikrofonen (gir tillatelsesdialog på macOS)"]
fn real_default_microphone_gives_frames_while_the_song_runs() {
    std::env::set_var(NULL_AUDIO_ENV, "1"); // klokka går uten at vi spiller noe
    let engine = AudioEngine::new(Arc::new(|_| {})).unwrap();
    let devices = engine.list_inputs().unwrap();
    for d in &devices {
        println!("{} | {} | {} kanaler | {} Hz{}", d.id, d.name, d.channels, d.sample_rate, if d.is_default { " | standard" } else { "" });
    }
    engine.load_song(&temp_wav("stille.wav", 440.0, 10.0, 48_000, 2)).unwrap();
    engine.play().unwrap();
    engine.open_input("vert", "", 1).unwrap();
    std::thread::sleep(Duration::from_millis(1_500));
    let frames: Vec<PitchFrame> = engine.frames().try_iter().collect();
    println!("{} rammer, siste: {:?}", frames.len(), frames.last());
    assert!(frames.len() > 40, "mikrofonen ga bare {} rammer", frames.len());
    engine.close_input("vert");
}
