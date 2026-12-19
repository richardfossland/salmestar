//! Sangklokka og koblingen fra cpal-tidsstempler til vertens tid.
//!
//! Tre deler:
//! - [`now_ns`]: vertens monotone tid i nanosekunder siden prosessen startet. Alt i
//!   `audio/` som heter `host_ns` er i denne tidsbasen.
//! - [`StreamHostMap`]: oversetter en strøms egen tid (cpal `StreamInstant`) til `host_ns`.
//!   cpal sier ikke hvordan strømtiden henger sammen med `Instant`, så vi måler
//!   `host_ns(ved callback) - stream_ns(callback)` ved hvert kall. Planleggingsjitter gjør bare
//!   målingen for stor, aldri for liten, så minimum over de siste målingene er forskyvningen.
//! - [`SongClock`]: ett publisert ankerpunkt «sangposisjon X lyder i høyttaleren til tid Y»,
//!   skrevet av utgangs-callbacken og lest av alle andre. Posisjonen til enhver vertstid
//!   regnes ut fra ankeret (`song_ms_at`), så Tick og mikrofonrammer får glatt tid uavhengig
//!   av bufferstørrelse.
//!
//! Ingen av dem allokerer eller låser, så de kan brukes i lydtråden.

use std::sync::atomic::{fence, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

/// Vertens monotone tid i nanosekunder siden første kall.
pub fn now_ns() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// Antall målinger minimumet tas over. Ved 256 rammer og 48 kHz er det ca. 0,3 s.
const OFFSET_WINDOW: usize = 64;

/// Oversetter en cpal-strøms tid til vertstid. Én per strøm.
#[derive(Debug, Clone)]
pub struct StreamHostMap {
    offsets: [i64; OFFSET_WINDOW],
    count: usize,
    next: usize,
}

impl Default for StreamHostMap {
    fn default() -> Self {
        Self { offsets: [0; OFFSET_WINDOW], count: 0, next: 0 }
    }
}

impl StreamHostMap {
    /// Kalles ved hvert callback med strømtiden callbacken ble kalt til (`ts.callback`) og
    /// vertstiden da callbacken faktisk startet.
    pub fn observe(&mut self, stream_ns: u64, host_ns: u64) {
        self.offsets[self.next] = host_ns as i64 - stream_ns as i64;
        self.next = (self.next + 1) % OFFSET_WINDOW;
        self.count = (self.count + 1).min(OFFSET_WINDOW);
    }

    /// Strømtid → vertstid. Før første måling er forskyvningen 0.
    pub fn to_host_ns(&self, stream_ns: u64) -> u64 {
        let offset = self.offsets[..self.count].iter().copied().min().unwrap_or(0);
        (stream_ns as i64 + offset).max(0) as u64
    }
}

/// Ankerpunktet [`SongClock`] publiserer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockPoint {
    /// Vertstiden da `song_ms` lyder i høyttaleren.
    pub host_ns: u64,
    pub song_ms: f64,
    /// Sangen spilles nå, så posisjonen går videre med vertstiden.
    pub running: bool,
}

/// Hovedklokka. Én skriver (utgangs-callbacken), mange lesere. Implementert som seqlock
/// slik at skriveren aldri venter og leserne aldri ser et halvskrevet punkt.
#[derive(Debug, Default)]
pub struct SongClock {
    seq: AtomicU64,
    host_ns: AtomicU64,
    song_ms_bits: AtomicU64,
    running: AtomicU64,
}

impl SongClock {
    /// Bare utgangssiden skriver. Allokerer ikke og venter ikke.
    pub fn publish(&self, point: ClockPoint) {
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        self.host_ns.store(point.host_ns, Ordering::Relaxed);
        self.song_ms_bits.store(point.song_ms.to_bits(), Ordering::Relaxed);
        self.running.store(point.running as u64, Ordering::Relaxed);
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    pub fn read(&self) -> ClockPoint {
        loop {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let host_ns = self.host_ns.load(Ordering::Relaxed);
            let song_ms = f64::from_bits(self.song_ms_bits.load(Ordering::Relaxed));
            let running = self.running.load(Ordering::Relaxed) != 0;
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == s1 {
                return ClockPoint { host_ns, song_ms, running };
            }
        }
    }

    /// Sangposisjonen (ms) som lød i høyttaleren til vertstiden `host_ns`. Kan kalles for
    /// tidspunkter litt bakover i tid (mikrofonrammer) så sant sangen ikke har blitt flyttet imellom.
    pub fn song_ms_at(&self, host_ns: u64) -> f64 {
        let p = self.read();
        if p.running {
            p.song_ms + (host_ns as f64 - p.host_ns as f64) / 1.0e6
        } else {
            p.song_ms
        }
    }

    pub fn is_running(&self) -> bool {
        self.read().running
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Enkel deterministisk «tilfeldighet» for jitter, uten ekstra avhengigheter.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f64) / ((1u64 << 31) as f64)
        }
    }

    #[test]
    fn map_finds_the_true_offset_despite_scheduling_jitter() {
        // Strømtiden begynner på et vilkårlig tall, og verten er 5,25 s foran den.
        let stream_epoch = 777_000_000_000u64;
        let true_offset: i64 = 5_250_000_000 - stream_epoch as i64;
        let mut map = StreamHostMap::default();
        let mut rng = Lcg(7);
        let block_ns = 5_333_333u64; // 256 rammer ved 48 kHz
        for k in 0..200u64 {
            let stream_ns = stream_epoch + k * block_ns;
            // Callbacken starter 0–3 ms for sent, aldri for tidlig.
            let jitter = (rng.next() * 3_000_000.0) as i64;
            let host_ns = (stream_ns as i64 + true_offset + jitter) as u64;
            map.observe(stream_ns, host_ns);
        }
        let probe = stream_epoch + 1_000 * block_ns;
        let got = map.to_host_ns(probe) as i64;
        let want = probe as i64 + true_offset;
        assert!((got - want).abs() < 300_000, "feil {} ns", got - want);
    }

    #[test]
    fn map_follows_a_change_of_offset_within_one_window() {
        let mut map = StreamHostMap::default();
        for k in 0..OFFSET_WINDOW as u64 {
            map.observe(k * 1_000_000, 10_000_000 + k * 1_000_000);
        }
        // Verten hopper 2 ms (f.eks. etter at enheten ble byttet).
        for k in 0..OFFSET_WINDOW as u64 {
            map.observe(k * 1_000_000, 12_000_000 + k * 1_000_000);
        }
        assert_eq!(map.to_host_ns(0), 12_000_000);
    }

    #[test]
    fn clock_extrapolates_while_running_and_freezes_when_paused() {
        let c = SongClock::default();
        c.publish(ClockPoint { host_ns: 1_000_000_000, song_ms: 5_000.0, running: true });
        assert_eq!(c.song_ms_at(1_000_000_000), 5_000.0);
        assert!((c.song_ms_at(1_250_000_000) - 5_250.0).abs() < 1e-9);
        // Bakover i tid (mikrofonramme tatt 40 ms før ankeret).
        assert!((c.song_ms_at(960_000_000) - 4_960.0).abs() < 1e-9);
        c.publish(ClockPoint { host_ns: 2_000_000_000, song_ms: 6_000.0, running: false });
        assert_eq!(c.song_ms_at(9_000_000_000), 6_000.0);
        assert!(!c.is_running());
    }

    #[test]
    fn output_timestamps_give_a_smooth_song_clock() {
        // Simulert utgang: 48 kHz, 256 rammer, enheten melder 20 ms utgangsforsinkelse,
        // og callbacken er 0–2 ms sen. Lytter leser klokka midt mellom to callbacks.
        let clock = SongClock::default();
        let mut map = StreamHostMap::default();
        let mut rng = Lcg(42);
        let block_ns = 5_333_333u64;
        let latency_ns = 20_000_000u64;
        let stream_epoch = 123_456_789_000u64;
        let host_epoch = 9_000_000_000u64; // verten er 9 s inne
        let mut song_ms = 0.0f64;
        let mut max_err_ms = 0.0f64;
        for k in 0..400u64 {
            let cb_stream = stream_epoch + k * block_ns;
            let play_stream = cb_stream + latency_ns;
            let jitter = (rng.next() * 2_000_000.0) as u64;
            let host_now = host_epoch + k * block_ns + jitter;
            map.observe(cb_stream, host_now);
            let audible = map.to_host_ns(play_stream);
            let end_song = song_ms + 256.0 / 48.0;
            clock.publish(ClockPoint {
                host_ns: audible + block_ns,
                song_ms: end_song,
                running: true,
            });
            song_ms = end_song;
            if k > 80 {
                // Sannheten: lyd i høyttaleren ved vertstid h har posisjon
                // (h - (host_epoch + latency)) fra tid 0.
                let h = host_epoch + k * block_ns + 2_500_000;
                let truth = (h as f64 - (host_epoch + latency_ns) as f64) / 1.0e6;
                max_err_ms = max_err_ms.max((clock.song_ms_at(h) - truth).abs());
            }
        }
        assert!(max_err_ms < 1.0, "klokka avviker {max_err_ms} ms");
    }

    #[test]
    fn seqlock_never_returns_a_torn_point() {
        let clock = Arc::new(SongClock::default());
        let writer = {
            let clock = Arc::clone(&clock);
            std::thread::spawn(move || {
                for n in 1..200_000u64 {
                    clock.publish(ClockPoint {
                        host_ns: n,
                        song_ms: (n * 2) as f64,
                        running: n % 2 == 0,
                    });
                }
            })
        };
        for _ in 0..200_000 {
            let p = clock.read();
            assert_eq!(p.song_ms, (p.host_ns * 2) as f64);
            assert_eq!(p.running, p.host_ns % 2 == 0 && p.host_ns != 0);
        }
        writer.join().unwrap();
    }
}
