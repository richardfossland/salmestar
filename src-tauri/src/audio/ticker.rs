//! Sender `HostEvent::Tick` ca. 60 ganger i sekundet mens sangen spilles.
//!
//! Posisjonen leses fra [`SongClock`] ved sendetidspunktet, ikke fra et buffer, så Tick-ene
//! følger den hørbare posisjonen jevnt selv om lydbufferet er stort. Tidspunktene styres med
//! faste frister (ikke «sov 16 ms»), så jitter ikke hoper seg opp.
//!
//! Står klokka stille (pause, stopp, søk, tapt lydutgang) sendes en Tick med en gang posisjonen
//! endrer seg, og deretter den samme posisjonen på nytt hvert 100. ms. Skjermen får da
//! vite at klokka står, i stedet for å gjette seg videre fra siste Tick.

use super::clock::{now_ns, SongClock};
use salmestar_protocol::HostEvent;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// 60 Hz.
pub const TICK_PERIOD_NS: u64 = 16_666_667;
/// Intervallet mellom Tick-er med frossen posisjon.
pub const FROZEN_PERIOD_NS: u64 = 100_000_000;

pub type EventSink = Arc<dyn Fn(HostEvent) + Send + Sync>;

pub fn spawn_ticker(
    clock: Arc<SongClock>,
    duration_ms_bits: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    sink: EventSink,
) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name("salmestar-tick".into())
        .spawn(move || {
            let mut deadline = now_ns();
            // (posisjon, tidspunkt) for siste frosne Tick.
            let mut last_frozen: Option<(f64, u64)> = None;
            while !stop.load(Ordering::Relaxed) {
                let now = now_ns();
                if now < deadline {
                    std::thread::sleep(Duration::from_nanos(deadline - now));
                }
                let now = now_ns();
                // Henger vi mer enn tre perioder etter (maskinen var travel), hopp fram i stedet for å sende en kø.
                deadline = if now > deadline + 3 * TICK_PERIOD_NS { now + TICK_PERIOD_NS } else { deadline + TICK_PERIOD_NS };

                let point = clock.read();
                let duration = f64::from_bits(duration_ms_bits.load(Ordering::Relaxed));
                let song_ms = clock.song_ms_at(now).clamp(0.0, duration.max(0.0));
                if point.running {
                    last_frozen = None;
                    sink(HostEvent::Tick { song_ms });
                } else if last_frozen.is_none_or(|(pos, at)| pos != song_ms || now >= at + FROZEN_PERIOD_NS) {
                    last_frozen = Some((song_ms, now));
                    sink(HostEvent::Tick { song_ms });
                }
            }
        })
        .expect("kunne ikke starte tick-tråd")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::clock::ClockPoint;
    use std::sync::Mutex;
    use std::time::Instant;

    fn collect(clock: Arc<SongClock>, duration: f64, run_for: Duration) -> Vec<(Instant, f64)> {
        let seen: Arc<Mutex<Vec<(Instant, f64)>>> = Arc::default();
        let sink_seen = Arc::clone(&seen);
        let stop = Arc::new(AtomicBool::new(false));
        let handle = spawn_ticker(
            clock,
            Arc::new(AtomicU64::new(duration.to_bits())),
            Arc::clone(&stop),
            Arc::new(move |e| {
                if let HostEvent::Tick { song_ms } = e {
                    sink_seen.lock().unwrap().push((Instant::now(), song_ms));
                }
            }),
        );
        std::thread::sleep(run_for);
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
        let v = seen.lock().unwrap().clone();
        v
    }

    #[test]
    #[ignore = "tidsfølsom mot veggklokka; feiler under last. Kjør med `cargo test -- --ignored` på en rolig maskin"]
    fn ticks_arrive_at_60_hz_and_follow_the_clock() {
        let clock = Arc::new(SongClock::default());
        clock.publish(ClockPoint { host_ns: now_ns(), song_ms: 1_000.0, running: true });
        let ticks = collect(clock, 60_000.0, Duration::from_millis(1_000));
        assert!((55..=62).contains(&ticks.len()), "{} tick på 1 s", ticks.len());
        let gaps: Vec<f64> = ticks.windows(2).map(|w| (w[1].0 - w[0].0).as_secs_f64() * 1000.0).collect();
        let max_gap = gaps.iter().cloned().fold(0.0, f64::max);
        assert!(max_gap < 30.0, "største mellomrom {max_gap} ms");
        // Posisjonen øker i takt med veggklokka: ca. 1 s på ca. 1 s.
        let span = ticks.last().unwrap().1 - ticks[0].1;
        assert!((span - 1_000.0).abs() < 80.0, "{span}");
        assert!(ticks.windows(2).all(|w| w[1].1 >= w[0].1), "monoton");
    }

    #[test]
    fn a_paused_clock_repeats_the_frozen_position_every_100_ms_not_sixty_times() {
        let clock = Arc::new(SongClock::default());
        clock.publish(ClockPoint { host_ns: now_ns(), song_ms: 4_000.0, running: false });
        let ticks = collect(clock, 60_000.0, Duration::from_millis(1_050));
        // Første med en gang, så ca. 10 til: 11 ± 1.
        assert!((10..=12).contains(&ticks.len()), "{} tick på 1,05 s", ticks.len());
        assert!(ticks.iter().all(|t| t.1 == 4_000.0), "samme songMs hele veien");
        for w in ticks.windows(2) {
            let gap = (w[1].0 - w[0].0).as_secs_f64() * 1000.0;
            assert!((85.0..=125.0).contains(&gap), "mellomrom {gap} ms");
        }
    }

    #[test]
    fn a_seek_while_frozen_gives_a_tick_at_once_not_after_up_to_100_ms() {
        let clock = Arc::new(SongClock::default());
        clock.publish(ClockPoint { host_ns: now_ns(), song_ms: 1_000.0, running: false });
        let seen: Arc<Mutex<Vec<(Instant, f64)>>> = Arc::default();
        let sink_seen = Arc::clone(&seen);
        let stop = Arc::new(AtomicBool::new(false));
        let handle = spawn_ticker(
            Arc::clone(&clock),
            Arc::new(AtomicU64::new(60_000f64.to_bits())),
            Arc::clone(&stop),
            Arc::new(move |e| {
                if let HostEvent::Tick { song_ms } = e {
                    sink_seen.lock().unwrap().push((Instant::now(), song_ms));
                }
            }),
        );
        std::thread::sleep(Duration::from_millis(250));
        let t_seek = Instant::now();
        clock.publish(ClockPoint { host_ns: now_ns(), song_ms: 9_000.0, running: false });
        std::thread::sleep(Duration::from_millis(60));
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
        let v = seen.lock().unwrap().clone();
        let first_new = v.iter().find(|t| t.1 == 9_000.0).expect("Tick etter søk");
        assert!((first_new.0 - t_seek).as_secs_f64() < 0.04);
    }

    #[test]
    fn ticks_never_pass_the_song_duration() {
        let clock = Arc::new(SongClock::default());
        clock.publish(ClockPoint { host_ns: now_ns(), song_ms: 990.0, running: true });
        let ticks = collect(clock, 1_000.0, Duration::from_millis(200));
        assert!(ticks.iter().all(|t| t.1 <= 1_000.0));
        assert_eq!(ticks.last().unwrap().1, 1_000.0);
    }
}
