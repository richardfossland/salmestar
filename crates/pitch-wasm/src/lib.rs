//! Tonehøyde i nettleseren: `PitchDetector` (McLeod) fra `encore-core` som WebAssembly,
//! liten nok til å kjøre i en AudioWorklet.
//!
//! API-et bruker bare tall og flate `f32`-lister (ingen strenger), så glue-koden trenger
//! ikke `TextDecoder`, som AudioWorklet mangler. Vinduet (2048 samples) og hoppet
//! (1024 samples, ca. 21 ms ved 48 kHz) holdes her, så workleten bare mater inn
//! 128-samples blokker og spør etter nye målinger.
//!
//! Porter og terskler er de samme som i Encore og `spike/phone-mic`: 75–950 Hz,
//! klarhet ≥ 0,48, RMS ≥ 0,0055. Vert og mobil bruker altså nøyaktig samme detektor.

use encore_core::pitch::PitchDetector;
use wasm_bindgen::prelude::*;

/// Vindu i samples. Dekker laveste tone (75 Hz) med god margin ved 48 kHz.
pub const WINDOW: usize = 2048;
/// Hopp mellom målinger i samples.
pub const HOP: usize = 1024;

/// Siste måling. `midi` er NaN når ingen tone ble funnet.
#[derive(Clone, Copy)]
struct Measurement {
    hz: f32,
    midi: f32,
    clarity: f32,
    rms: f32,
}

impl Measurement {
    const NONE: Self = Self { hz: 0.0, midi: f32::NAN, clarity: 0.0, rms: 0.0 };
}

/// Mater inn lyd blokk for blokk og gir en tonehøydemåling per `HOP` samples.
#[wasm_bindgen]
pub struct PitchStream {
    detector: PitchDetector,
    window: Vec<f32>,
    filled: usize,
    since_hop: usize,
    last: Measurement,
}

#[wasm_bindgen]
impl PitchStream {
    /// `sample_rate` er `AudioContext.sampleRate` (typisk 44100 eller 48000).
    #[wasm_bindgen(constructor)]
    pub fn new(sample_rate: f32) -> PitchStream {
        PitchStream {
            detector: PitchDetector::new(sample_rate.round() as u32),
            window: vec![0.0; WINDOW],
            filled: 0,
            since_hop: 0,
            last: Measurement::NONE,
        }
    }

    /// Mater inn en blokk (typisk 128 samples). Returnerer hvor mange nye målinger som ble
    /// ferdige (0 eller 1 for blokker på 128; flere hvis blokka er større enn `HOP`).
    /// Les resultatet med `midi()`, `hz()`, `clarity()` og `rms()`.
    pub fn push(&mut self, input: &[f32]) -> u32 {
        let mut measurements = 0;
        // Behandle blokka i stykker som aldri krysser et hopp, så ingen måling hoppes over.
        let mut rest = input;
        while !rest.is_empty() {
            let take = rest.len().min(HOP - self.since_hop).min(WINDOW);
            let (chunk, tail) = rest.split_at(take);
            self.window.copy_within(take.., 0);
            self.window[WINDOW - take..].copy_from_slice(chunk);
            self.filled = (self.filled + take).min(WINDOW);
            self.since_hop += take;
            rest = tail;
            if self.since_hop >= HOP {
                self.since_hop = 0;
                // Første måling kommer når vinduet er fullt (HOP deler WINDOW).
                if self.filled == WINDOW {
                    self.last = self.measure();
                    measurements += 1;
                }
            }
        }
        measurements
    }

    /// MIDI-tone (69 = A4, brøk = cent), NaN når ingen tone ble funnet.
    pub fn midi(&self) -> f32 {
        self.last.midi
    }

    /// Frekvens i Hz, 0 når ingen tone ble funnet.
    pub fn hz(&self) -> f32 {
        self.last.hz
    }

    /// Klarhet fra McLeod, 0–1 (0 når ingen tone ble funnet).
    pub fn clarity(&self) -> f32 {
        self.last.clarity
    }

    /// Volum (RMS) i vinduet, 0–1. Gyldig også uten tone.
    pub fn rms(&self) -> f32 {
        self.last.rms
    }

    /// Antall samples fra vinduets midtpunkt til siste sample i vinduet.
    pub fn half_window(&self) -> u32 {
        (WINDOW / 2) as u32
    }

    /// Nullstiller bufferen (f.eks. når mikrofonen byttes).
    pub fn reset(&mut self) {
        self.window.fill(0.0);
        self.filled = 0;
        self.since_hop = 0;
        self.last = Measurement::NONE;
    }

    fn measure(&self) -> Measurement {
        let rms = PitchDetector::calculate_rms(&self.window);
        match self.detector.detect_pitch(&self.window) {
            Some(r) => Measurement { hz: r.frequency, midi: r.midi_note, clarity: r.clarity, rms },
            None => Measurement { rms, ..Measurement::NONE },
        }
    }
}

/// Én frittstående måling på et ferdig vindu (≥ 256 samples). NaN når ingen tone.
#[wasm_bindgen]
pub fn detect_midi(samples: &[f32], sample_rate: f32) -> f32 {
    PitchDetector::new(sample_rate.round() as u32)
        .detect_pitch(samples)
        .map_or(f32::NAN, |r| r.midi_note)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, sr: f32, n: usize, amp: f32) -> Vec<f32> {
        (0..n).map(|i| amp * (2.0 * std::f32::consts::PI * hz * i as f32 / sr).sin()).collect()
    }

    fn midi_of(hz: f32) -> f32 {
        69.0 + 12.0 * (hz / 440.0).log2()
    }

    #[test]
    fn sinus_gir_riktig_midi_i_blokker_av_128() {
        for sr in [44100.0_f32, 48000.0] {
            for hz in [110.0_f32, 220.0, 261.63, 440.0, 659.26] {
                let mut s = PitchStream::new(sr);
                let mut got = Vec::new();
                for block in sine(hz, sr, 20_000, 0.5).chunks(128) {
                    if s.push(block) > 0 {
                        got.push(s.midi());
                    }
                }
                assert!(got.len() >= 15, "for få målinger: {}", got.len());
                let last = *got.last().unwrap();
                assert!((last - midi_of(hz)).abs() < 0.1, "{hz} Hz @ {sr}: fikk {last}, ventet {}", midi_of(hz));
            }
        }
    }

    #[test]
    fn stillhet_gir_ingen_tone() {
        let mut s = PitchStream::new(48000.0);
        for block in vec![0.0f32; 8192].chunks(128) {
            s.push(block);
        }
        assert!(s.midi().is_nan());
        assert_eq!(s.hz(), 0.0);
    }

    #[test]
    fn male_hopp_uavhengig_av_blokkstorrelse() {
        let data = sine(220.0, 48000.0, 10_240, 0.5);
        let count = |size: usize| {
            let mut s = PitchStream::new(48000.0);
            data.chunks(size).map(|b| s.push(b)).sum::<u32>()
        };
        // (10240 - 2048) / 1024 + 1 = 9 målinger
        assert_eq!(count(128), 9);
        assert_eq!(count(100), 9);
        assert_eq!(count(3000), 9);
    }

    #[test]
    fn detect_midi_frittstaende() {
        let v = detect_midi(&sine(440.0, 48000.0, 2048, 0.4), 48000.0);
        assert!((v - 69.0).abs() < 0.1);
    }
}
