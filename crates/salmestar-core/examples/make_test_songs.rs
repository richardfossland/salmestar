//! Lager de tre syntetiske testsangene i `songs-dev/` (song.txt, audio.wav, salmestar.json).
//! Ingen ekte salmer eller opptak: melodiene er skalaer og enkle motiver, lyden er sinus + overtoner.
//!
//! Kjør fra rotmappa: `cargo run -p salmestar-core --example make_test_songs`
//! Gir ingen tilfeldighet, så samme kjøring gir samme filer.

use std::fs;
use std::path::Path;

use encore_core::{parse_ultrastar_txt, NoteType, Song};

const SAMPLE_RATE: u32 = 22_050;

struct SongSpec {
    id: &'static str,
    title: &'static str,
    /// Hele `song.txt` unntatt `#TITLE`, `#ARTIST` og `#MP3`, som settes inn her.
    body: &'static str,
    difficulty: u8,
    tags: &'static [&'static str],
}

const SKALA: &str = "\
#BPM:120
#GAP:1500
: 0 4 0 Do
: 4 4 2 re
: 8 4 4 mi
: 12 4 5 fa
- 16
: 16 4 7 sol
: 20 4 9 la
: 24 4 11 si
: 28 4 12 do
- 32
: 36 4 12 do
: 40 4 11 si
: 44 4 9 la
: 48 4 7 sol
- 52
: 52 4 5 fa
: 56 4 4 mi
: 60 4 2 re
: 64 8 0 do
E
";

const DUETT: &str = "\
#BPM:100
#GAP:1200
#DUETSINGERP1:Første
#DUETSINGERP2:Andre
P1
: 0 4 0 Syng
: 4 4 4 med
: 8 8 7 meg
- 16
P2
: 16 4 7 Syng
: 20 4 9 med
: 24 8 12 deg
- 32
P1
: 32 4 7 Alle
: 36 4 5 sam-
: 40 8 4 men
- 48
P2
: 48 4 12 Alle
: 52 4 9 sam-
: 56 8 7 men
- 64
P1
: 64 8 0 Vi
: 72 8 2 to
- 80
P2
: 68 8 7 Vi
: 76 8 9 to
E
";

// Gylne, frie og rap-noter, og et BPM-skifte midt i (Encores form: `#BPM:<beat> <bpm>`).
const BLANDET: &str = "\
#BPM:120
#BPM: 40 90
#GAP:1000
: 0 4 0 Hal-
: 4 4 2 le-
* 8 8 4 lu-
: 16 4 2 ja
- 20
R 24 4 0 Ta
R 28 4 0 ler
G 32 8 0 ryt-
R 40 4 0 me
- 44
F 48 8 0 Aaah
: 56 4 7 Sing
* 60 4 9 høyt
- 64
: 68 4 7 Nå
: 72 4 5 går
: 76 4 4 vi
* 80 8 0 hjem
E
";

fn specs() -> Vec<SongSpec> {
    vec![
        SongSpec {
            id: "skala-test",
            title: "Skalaen",
            body: SKALA,
            difficulty: 1,
            tags: &["test", "skala"],
        },
        SongSpec {
            id: "duett-test",
            title: "Duetten",
            body: DUETT,
            difficulty: 2,
            tags: &["test", "duett"],
        },
        SongSpec {
            id: "blandet-test",
            title: "Blandet",
            body: BLANDET,
            difficulty: 3,
            tags: &["test", "gylden", "rap", "bpm-skifte"],
        },
    ]
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../songs-dev");
    for spec in specs() {
        let dir = root.join(spec.id);
        fs::create_dir_all(&dir).expect("kunne ikke lage mappe");
        let txt = format!(
            "#VERSION:1.0.0\n#TITLE:{}\n#ARTIST:SalmeStar testsang\n#MP3:audio.wav\n{}",
            spec.title, spec.body
        );
        // Lyden lages fra den innleste sangen, så tiden alltid stemmer med parseren (også ved BPM-skifte).
        let song = parse_ultrastar_txt(&txt).expect("testsangen må kunne leses");
        fs::write(dir.join("song.txt"), &txt).unwrap();
        fs::write(dir.join("audio.wav"), wav_bytes(&synth(&song))).unwrap();
        let tags = spec
            .tags
            .iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let meta = format!(
            "{{\n  \"id\": \"{id}\",\n  \"category\": \"test\",\n  \"theme\": \"test\",\n  \"difficulty\": {d},\n  \"rights\": {{\n    \"text\": \"Syntetisk testtekst, ingen rettigheter\",\n    \"melody\": \"Syntetisk testmelodi, ingen rettigheter\",\n    \"recording\": \"Syntetisk lyd laget av make_test_songs\",\n    \"license\": \"free\"\n  }},\n  \"tags\": [{tags}]\n}}\n",
            id = spec.id,
            d = spec.difficulty,
        );
        fs::write(dir.join("salmestar.json"), meta).unwrap();
        println!(
            "{}: {:.1} s, {} stemmer",
            spec.id,
            song.total_duration_ms / 1000.0,
            song.parts.len()
        );
    }
}

/// Mono-lyd av alle stemmer: sinus med to overtoner og myk start og slutt. Rap blir en
/// dempet støyburst (ingen tone), frie noter blir stille.
fn synth(song: &Song) -> Vec<f32> {
    let len = ((song.total_duration_ms / 1000.0 + 1.0) * SAMPLE_RATE as f64) as usize;
    let mut out = vec![0.0f32; len];
    let mut noise = 0x2545_F491_4F6C_DD1Du64;
    for note in song
        .parts
        .iter()
        .flat_map(|p| &p.lines)
        .flat_map(|l| &l.notes)
    {
        let start = (note.start_ms / 1000.0 * SAMPLE_RATE as f64) as usize;
        let end = ((note.end_ms / 1000.0 * SAMPLE_RATE as f64) as usize).min(len);
        let n = end.saturating_sub(start).max(1);
        let freq = 261.625_6 * 2f64.powf(note.pitch as f64 / 12.0);
        for i in 0..n.min(len - start) {
            let t = i as f64 / SAMPLE_RATE as f64;
            let edge = (i.min(n - 1 - i) as f64 / (0.02 * SAMPLE_RATE as f64)).min(1.0);
            let s = match note.note_type {
                NoteType::Freestyle => 0.0,
                NoteType::Rap | NoteType::RapGolden => {
                    noise ^= noise << 13;
                    noise ^= noise >> 7;
                    noise ^= noise << 17;
                    ((noise % 2000) as f64 / 1000.0 - 1.0) * 0.15
                }
                _ => {
                    let w = std::f64::consts::TAU * freq * t;
                    (w.sin() + 0.4 * (2.0 * w).sin() + 0.2 * (3.0 * w).sin()) * 0.25
                }
            };
            out[start + i] += (s * edge) as f32;
        }
    }
    out
}

fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    b.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    b
}
