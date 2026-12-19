//! «Falsk sanger»: lager [`PitchFrame`]-er fra en sang, så skjerm, poeng og nettverk
//! kan testes uten mikrofon. Deterministisk for samme `seed`.

use encore_core::{NoteType, Song};
use salmestar_protocol::PitchFrame;

/// Hvor godt den falske sangeren synger.
#[derive(Debug, Clone, Copy)]
pub struct FakeSinger {
    /// Andel noter som treffes, 0–1.
    pub accuracy: f32,
    /// Oktavforskyvning i halvtoner (f.eks. -12 for en guttestemme).
    pub octave_shift: i32,
    /// Hvor sent sangeren kommer inn på hver note, ms.
    pub late_ms: f64,
    /// Avstand mellom frames, ms (20 ms i ekte spill).
    pub frame_ms: f64,
    pub seed: u64,
}

impl Default for FakeSinger {
    fn default() -> Self {
        Self { accuracy: 0.85, octave_shift: 0, late_ms: 40.0, frame_ms: 20.0, seed: 1 }
    }
}

struct Lcg(u64);
impl Lcg {
    fn next_f32(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
}

impl FakeSinger {
    /// Alle frames for én stemme (`part_index`) i sangen, fra 0 til sangslutt.
    /// UltraStar-tone 0 = C4 = MIDI 60.
    pub fn frames(&self, song: &Song, part_index: usize, player_id: &str) -> Vec<PitchFrame> {
        let Some(part) = song.parts.get(part_index) else { return Vec::new() };
        let mut rng = Lcg(self.seed.max(1));
        let notes: Vec<_> = part.lines.iter().flat_map(|l| l.notes.iter()).collect();
        // Avgjør på forhånd hvilke noter som treffes, så treffandelen er stabil.
        let hits: Vec<bool> = notes.iter().map(|_| rng.next_f32() < self.accuracy).collect();
        let end = song.total_duration_ms.max(notes.last().map(|n| n.end_ms).unwrap_or(0.0));

        let mut out = Vec::new();
        let mut t = 0.0;
        let mut idx = 0;
        while t <= end {
            while idx < notes.len() && notes[idx].end_ms <= t {
                idx += 1;
            }
            let active = notes.get(idx).filter(|n| t >= n.start_ms + self.late_ms && t < n.end_ms);
            let (midi, clarity, rms) = match active {
                Some(n) if n.note_type != NoteType::Freestyle => {
                    let base = (n.pitch + 60 + self.octave_shift) as f32;
                    let jitter = (rng.next_f32() - 0.5) * 0.3;
                    let miss = if hits[idx] { 0.0 } else { 3.0 + rng.next_f32() * 2.0 };
                    (Some(base + jitter + miss), 0.9 + rng.next_f32() * 0.09, 0.2)
                }
                _ => (None, rng.next_f32() * 0.3, 0.01),
            };
            out.push(PitchFrame { player_id: player_id.to_string(), t, midi, clarity, rms });
            t += self.frame_ms;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use encore_core::parse_ultrastar_txt;

    const SONG: &str = "#TITLE:Test\n#ARTIST:Test\n#MP3:a.ogg\n#BPM:120\n#GAP:1000\n: 0 8 0 La\n: 8 8 2 la\n- 18\n: 20 8 4 la\nE\n";

    #[test]
    fn perfect_singer_sings_every_note_in_tune() {
        let song = parse_ultrastar_txt(SONG).unwrap();
        let s = FakeSinger { accuracy: 1.0, late_ms: 0.0, ..Default::default() };
        let frames = s.frames(&song, 0, "p1");
        assert!(!frames.is_empty());
        let voiced: Vec<_> = frames.iter().filter(|f| f.midi.is_some()).collect();
        assert!(!voiced.is_empty());
        for f in &voiced {
            let m = f.midi.unwrap();
            let nearest = [60.0, 62.0, 64.0].iter().map(|p| (m - p).abs()).fold(f32::MAX, f32::min);
            assert!(nearest < 0.2, "frame at {} had midi {}", f.t, m);
        }
    }

    #[test]
    fn same_seed_gives_same_frames() {
        let song = parse_ultrastar_txt(SONG).unwrap();
        let s = FakeSinger::default();
        assert_eq!(s.frames(&song, 0, "p1"), s.frames(&song, 0, "p1"));
    }

    #[test]
    fn missing_part_gives_no_frames() {
        let song = parse_ultrastar_txt(SONG).unwrap();
        assert!(FakeSinger::default().frames(&song, 5, "p1").is_empty());
    }
}
