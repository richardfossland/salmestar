//! Sender `HostEvent::Tick` ca. 60 ganger i sekundet mens sangen spilles.
//!
//! Posisjonen leses fra [`SongClock`] ved sendetidspunktet, ikke fra et buffer, så Tick-ene
//! følger den hørbare posisjonen jevnt selv om lydbufferet er stort. Tidspunktene styres med
//! faste frister (ikke «sov 16 ms»), så jitter ikke hoper seg opp.
//!
//! Står klokka stille (pause, stopp, søk) sendes én Tick når posisjonen endrer seg, slik at
//! skjermen følger med uten å få en strøm av like meldinger.

use super::clock::{now_ns, SongClock};
use salmestar_protocol::HostEvent;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// 60 Hz.
pub const TICK_PERIOD_NS: u64 = 16_666_667;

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
            let mut last_frozen: Option<f64> = None;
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
                } else if last_frozen != Some(song_ms) {
                    last_frozen = Some(song_ms);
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
    fn a_paused_clock_sends_one_tick_per_change_not_sixty() {
        let clock = Arc::new(SongClock::default());
        clock.publish(ClockPoint { host_ns: now_ns(), song_ms: 4_000.0, running: false });
        let ticks = collect(clock, 60_000.0, Duration::from_millis(300));
        assert_eq!(ticks.len(), 1);
        assert_eq!(ticks[0].1, 4_000.0);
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
