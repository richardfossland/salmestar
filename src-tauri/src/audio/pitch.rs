//! Fra monosamples til tonehøyderammer: 2048-vindu, ca. 20 ms hopp, McLeod-detektoren fra
//! `encore_core`. Rent regnestykke uten tråder og enheter, så det kan testes med genererte signaler.
//!
//! Tid: hver ramme får vertstiden til *midten* av vinduet (lyden som faktisk ble målt). Vertstiden
//! regnes fra cpal-tidsstemplet til første sample i hver chunk, og oversettes til sangtid av
//! `SongClock` i miksertråden. Spillerens egen inngangsforsinkelse (kalibrering) trekkes ikke fra her.

use encore_core::pitch::PitchDetector;

/// Vindusstørrelse i samples.
pub const WINDOW: usize = 2048;
/// Ønsket tid mellom to rammer.
pub const HOP_SECONDS: f64 = 0.020;

/// Én måling før den får spiller og sangtid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawFrame {
    /// Vertstid (ns) til midten av vinduet.
    pub center_host_ns: u64,
    pub midi: Option<f32>,
    pub clarity: f32,
    pub rms: f32,
}

pub struct PitchTracker {
    sample_rate: u32,
    hop: usize,
    detector: PitchDetector,
    /// Sist mottatte samples. Starter ved absolutt sampleindeks `buf_start`.
    buf: Vec<f32>,
    buf_start: u64,
    /// Neste sampleindeks (eksklusiv) der et vindu skal ende.
    next_end: u64,
    expected: Option<u64>,
}

impl PitchTracker {
    pub fn new(sample_rate: u32) -> Self {
        let hop = ((f64::from(sample_rate) * HOP_SECONDS).round() as usize).max(1);
        Self {
            sample_rate,
            hop,
            detector: PitchDetector::new(sample_rate),
            // Plass til vindu + størrelsen på de største chunkene, så push_chunk aldri allokerer.
            buf: Vec::with_capacity(WINDOW * 2 + super::input::CHUNK_FRAMES),
            buf_start: 0,
            next_end: 0,
            expected: None,
        }
    }

    pub fn hop_samples(&self) -> usize {
        self.hop
    }

    /// Mater inn en chunk. `start_index` er sampleindeksen til første sample i strømmen, og
    /// `first_sample_host_ns` er vertstiden da det ble fanget. Hull i indeksene (tapte chunker)
    /// nullstiller vinduet. `emit` kalles for hver ferdig ramme.
    pub fn push_chunk(
        &mut self,
        samples: &[f32],
        start_index: u64,
        first_sample_host_ns: u64,
        mut emit: impl FnMut(RawFrame),
    ) {
        if self.expected != Some(start_index) {
            self.buf.clear();
            self.buf_start = start_index;
            self.next_end = start_index + WINDOW as u64;
        }
        self.expected = Some(start_index + samples.len() as u64);
        self.buf.extend_from_slice(samples);

        let ns_per_sample = 1.0e9 / f64::from(self.sample_rate);
        let end_available = self.buf_start + self.buf.len() as u64;
        while self.next_end <= end_available {
            let from = (self.next_end - WINDOW as u64 - self.buf_start) as usize;
            let window = &self.buf[from..from + WINDOW];
            let center_index = self.next_end - (WINDOW as u64) / 2;
            let center_offset = center_index as f64 - start_index as f64;
            let center_host_ns = (first_sample_host_ns as f64 + center_offset * ns_per_sample).max(0.0) as u64;
            let frame = match self.detector.detect_pitch(window) {
                Some(r) => RawFrame { center_host_ns, midi: Some(r.midi_note), clarity: r.clarity, rms: r.rms },
                None => RawFrame {
                    center_host_ns,
                    midi: None,
                    clarity: 0.0,
                    rms: PitchDetector::calculate_rms(window),
                },
            };
            emit(frame);
            self.next_end += self.hop as u64;
        }

        // Behold bare det neste vindu trenger: de siste WINDOW samplene før `next_end - hop + ...`.
        let keep_from = self.next_end.saturating_sub(WINDOW as u64).max(self.buf_start);
        let drop_n = (keep_from - self.buf_start) as usize;
        if drop_n > 0 {
            self.buf.drain(..drop_n);
            self.buf_start = keep_from;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sine(freq: f64, rate: u32, start: usize, n: usize, amp: f32) -> Vec<f32> {
        (start..start + n)
            .map(|i| (std::f64::consts::TAU * freq * i as f64 / f64::from(rate)).sin() as f32 * amp)
            .collect()
    }

    fn run(freq: f64, rate: u32, chunk: usize, seconds: f64) -> Vec<RawFrame> {
        let mut t = PitchTracker::new(rate);
        let total = (seconds * f64::from(rate)) as usize;
        let mut frames = Vec::new();
        let mut i = 0;
        while i < total {
            let n = chunk.min(total - i);
            let s = sine(freq, rate, i, n, 0.5);
            let host = (i as f64 / f64::from(rate) * 1e9) as u64;
            t.push_chunk(&s, i as u64, host, |f| frames.push(f));
            i += n;
        }
        frames
    }

    #[test]
    fn hop_is_20_ms() {
        assert_eq!(PitchTracker::new(48_000).hop_samples(), 960);
        assert_eq!(PitchTracker::new(44_100).hop_samples(), 882);
    }

    #[test]
    fn a4_sine_gives_midi_69_at_both_common_rates() {
        for rate in [44_100u32, 48_000] {
            let frames = run(440.0, rate, 256, 1.0);
            assert!(frames.len() >= 45, "{} rammer", frames.len());
            for f in &frames {
                let m = f.midi.expect("tone funnet");
                assert!((m - 69.0).abs() < 0.1, "midi {m} ved {rate}");
                assert!(f.clarity > 0.9);
                assert!((f.rms - 0.5 / 2f32.sqrt()).abs() < 0.02);
            }
        }
    }

    #[test]
    fn other_pitches_are_found_too() {
        // C4 261,63 Hz = 60; G3 196 Hz = 55; E5 659,25 Hz = 76.
        for (freq, midi) in [(261.6256, 60.0f32), (195.9977, 55.0), (659.2551, 76.0)] {
            let frames = run(freq, 48_000, 480, 0.5);
            let last = frames.last().unwrap();
            assert!((last.midi.unwrap() - midi).abs() < 0.1, "{freq}: {:?}", last.midi);
        }
    }

    #[test]
    fn chunk_size_does_not_change_the_result() {
        let a = run(440.0, 48_000, 128, 0.5);
        let b = run(440.0, 48_000, 4096, 0.5);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            // Avrunding av ns per chunk kan gi 1 ns forskjell.
            assert!(x.center_host_ns.abs_diff(y.center_host_ns) <= 2);
            assert!((x.midi.unwrap() - y.midi.unwrap()).abs() < 1e-4);
        }
    }

    #[test]
    fn frames_are_20_ms_apart_and_timed_at_the_window_center() {
        let frames = run(440.0, 48_000, 256, 0.5);
        // Første vindu dekker 0..2048, midten er sample 1024 = 21,333 ms.
        assert!((frames[0].center_host_ns as f64 - 21_333_333.0).abs() < 2.0);
        for w in frames.windows(2) {
            let d = w[1].center_host_ns as f64 - w[0].center_host_ns as f64;
            assert!((d - 20_000_000.0).abs() < 2.0, "{d}");
        }
    }

    #[test]
    fn silence_gives_no_pitch_but_a_frame_with_rms() {
        let mut t = PitchTracker::new(48_000);
        let mut frames = Vec::new();
        t.push_chunk(&vec![0.0; 4096], 0, 0, |f| frames.push(f));
        assert!(!frames.is_empty());
        assert!(frames.iter().all(|f| f.midi.is_none() && f.rms == 0.0 && f.clarity == 0.0));
    }

    #[test]
    fn a_gap_in_the_stream_restarts_the_window() {
        let mut t = PitchTracker::new(48_000);
        let mut frames = Vec::new();
        t.push_chunk(&sine(440.0, 48_000, 0, 2048, 0.5), 0, 0, |f| frames.push(f));
        assert_eq!(frames.len(), 1);
        // 10 000 samples tapt: neste chunk starter på 12 048 og må fylle et helt nytt vindu.
        t.push_chunk(&sine(440.0, 48_000, 12_048, 1000, 0.5), 12_048, 251_000_000, |f| frames.push(f));
        assert_eq!(frames.len(), 1, "for lite data til et nytt vindu etter hullet");
        t.push_chunk(&sine(440.0, 48_000, 13_048, 1100, 0.5), 13_048, 272_000_000, |f| frames.push(f));
        assert_eq!(frames.len(), 2);
        let c = frames[1].center_host_ns as f64;
        // Midten av vinduet som starter på 12 048: sample 13 072.
        assert!((c - 13_072.0 / 48_000.0 * 1e9 - 0.0).abs() < 1.0e6 * 0.5 + 1.0e6, "{c}");
    }
}
