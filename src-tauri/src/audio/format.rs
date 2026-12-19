//! Sampleformater. Enhetene leverer ikke alltid `f32` (ALSA og noen Windows-drivere bruker
//! `i16`, `i32` eller `u16`), så strømmen bygges i enhetens eget format og konverteres til/fra
//! `f32` i callbacken. Konverteringen går via et forhåndsallokert arbeidsbuffer, så callbacken
//! fortsatt ikke allokerer.

use super::input::{InputCallback, InputTiming};
use super::player::{BlockTiming, Renderer};
use cpal::{FromSample, Sample, SampleFormat};

/// Størrelsen på arbeidsbufferet i samples. Større callbacks deles opp.
pub const SCRATCH_SAMPLES: usize = 32_768;

/// Formatene vi kan bygge strømmer i.
pub fn is_supported(format: SampleFormat) -> bool {
    matches!(
        format,
        SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16 | SampleFormat::I32 | SampleFormat::F64
    )
}

/// Feilmelding for et format vi ikke støtter.
pub fn unsupported_message(format: SampleFormat) -> String {
    format!(
        "Lydenheten bruker sampleformatet {format:?}, som SalmeStar ikke støtter ennå (støttet: f32, i16, u16, i32, f64)"
    )
}

/// Fyller `data` (enhetens format) fra `Renderer` via `scratch` (f32). Deler opp hvis `data`
/// er større enn arbeidsbufferet.
pub fn render_into<T>(renderer: &mut Renderer, scratch: &mut [f32], data: &mut [T], timing: BlockTiming)
where
    T: Sample + FromSample<f32>,
{
    let ch = renderer.out_channels();
    let rate = u64::from(renderer.out_rate());
    let step = (scratch.len() / ch).max(1) * ch;
    let mut done_frames = 0u64;
    for slice in data.chunks_mut(step) {
        let n = slice.len();
        let offset_ns = done_frames * 1_000_000_000 / rate;
        let part = &mut scratch[..n];
        renderer.render(
            part,
            BlockTiming {
                callback_ns: timing.callback_ns + offset_ns,
                playback_ns: timing.playback_ns + offset_ns,
                host_now_ns: timing.host_now_ns + offset_ns,
            },
        );
        for (out, s) in slice.iter_mut().zip(part.iter()) {
            *out = T::from_sample(*s);
        }
        done_frames += (n / ch) as u64;
    }
}

/// Mater `InputCallback` med data i enhetens format.
pub fn process_input<T>(cb: &mut InputCallback, scratch: &mut [f32], data: &[T], timing: InputTiming)
where
    T: Sample,
    f32: FromSample<T>,
{
    let ch = cb.channels();
    let rate = u64::from(cb.sample_rate());
    let step = (scratch.len() / ch).max(1) * ch;
    let mut done_frames = 0u64;
    for slice in data.chunks(step) {
        let n = slice.len();
        let part = &mut scratch[..n];
        for (dst, s) in part.iter_mut().zip(slice) {
            *dst = f32::from_sample(*s);
        }
        let offset_ns = done_frames * 1_000_000_000 / rate;
        cb.process(
            part,
            InputTiming {
                callback_ns: timing.callback_ns + offset_ns,
                capture_ns: timing.capture_ns + offset_ns,
                host_now_ns: timing.host_now_ns + offset_ns,
            },
        );
        done_frames += (n / ch) as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::input::tests::rig;
    use crate::audio::player::tests::{sine_song, Rig, SR};

    fn timing() -> BlockTiming {
        BlockTiming { callback_ns: 1_000_000_000, playback_ns: 1_015_000_000, host_now_ns: 5_000_000_000 }
    }

    fn playing_rig() -> Rig {
        let rig = Rig::new(SR);
        rig.song_tx.send(sine_song(440.0, 2.0, SR)).unwrap();
        rig.controls.set_playing(true);
        rig
    }

    #[test]
    fn supported_formats_are_f32_i16_u16_i32_f64_and_others_give_a_clear_message() {
        for f in [SampleFormat::F32, SampleFormat::I16, SampleFormat::U16, SampleFormat::I32, SampleFormat::F64] {
            assert!(is_supported(f), "{f:?}");
        }
        assert!(!is_supported(SampleFormat::I24));
        assert!(!is_supported(SampleFormat::U8));
        let msg = unsupported_message(SampleFormat::I24);
        assert!(msg.contains("I24") && msg.contains("støtter"), "{msg}");
    }

    #[test]
    fn output_in_i16_and_u16_matches_the_f32_output() {
        let mut reference = playing_rig();
        let mut f = vec![0.0f32; 2048];
        reference.renderer.render(&mut f, timing());
        let mut scratch = vec![0.0f32; 4096];

        let mut r16 = playing_rig();
        let mut out16 = vec![0i16; 2048];
        render_into::<i16>(&mut r16.renderer, &mut scratch, &mut out16, timing());
        let mut ru16 = playing_rig();
        let mut outu = vec![0u16; 2048];
        render_into::<u16>(&mut ru16.renderer, &mut scratch, &mut outu, timing());
        let mut r32 = playing_rig();
        let mut out32 = vec![0i32; 2048];
        render_into::<i32>(&mut r32.renderer, &mut scratch, &mut out32, timing());

        assert!(f.iter().any(|s| s.abs() > 0.4), "ikke stille");
        for i in 0..2048 {
            assert!((f64::from(out16[i]) / 32768.0 - f64::from(f[i])).abs() < 2.0 / 32768.0, "i16 {i}");
            assert!((f64::from(outu[i]) / 32768.0 - 1.0 - f64::from(f[i])).abs() < 2.0 / 32768.0, "u16 {i}");
            assert!((f64::from(out32[i]) / 2_147_483_648.0 - f64::from(f[i])).abs() < 1e-6, "i32 {i}");
        }
    }

    #[test]
    fn silence_in_u16_is_the_midpoint_not_zero() {
        let mut rig = Rig::new(SR); // ingen sang
        let mut out = vec![1u16; 512];
        render_into::<u16>(&mut rig.renderer, &mut vec![0.0; 1024], &mut out, timing());
        assert!(out.iter().all(|s| *s == 32768));
    }

    #[test]
    fn a_callback_bigger_than_the_scratch_is_split_and_the_clock_stays_right() {
        let mut big = playing_rig();
        let mut small = playing_rig();
        let mut a = vec![0i16; 4096];
        let mut b = vec![0i16; 4096];
        render_into::<i16>(&mut big.renderer, &mut vec![0.0; 8192], &mut a, timing());
        render_into::<i16>(&mut small.renderer, &mut vec![0.0; 300], &mut b, timing()); // 150 rammer om gangen
        assert_eq!(a, b, "samme lyd uansett oppdeling");
        let (pa, pb) = (big.clock.read(), small.clock.read());
        assert_eq!(pa.song_ms, pb.song_ms);
        assert!((pa.host_ns as i64 - pb.host_ns as i64).abs() < 50_000, "{} vs {}", pa.host_ns, pb.host_ns);
    }

    #[test]
    fn input_in_i16_u16_and_f64_gives_the_same_samples_as_f32() {
        let n = 600;
        let src: Vec<f32> = (0..n).map(|i| (i as f32 * 0.05).sin() * 0.7).collect();

        fn run<T: cpal::Sample>(src: &[f32], conv: impl Fn(f32) -> T, tol: f32) -> usize
        where
            f32: FromSample<T>,
        {
            let mut r = rig(1);
            let (work_tx, mut work_rx) = rtrb::RingBuffer::new(4);
            let (mut free_tx, free_rx) = rtrb::RingBuffer::new(4);
            for _ in 0..4 {
                free_tx.push(Vec::with_capacity(crate::audio::input::CHUNK_FRAMES)).unwrap();
            }
            r.join_tx.send(crate::audio::input::test_tap(0, free_rx, work_tx)).unwrap();
            let data: Vec<T> = src.iter().map(|s| conv(*s)).collect();
            // Liten arbeidsbuffer: tvinger oppdeling i tre deler.
            let mut scratch = vec![0.0f32; 256];
            process_input(&mut r.cb, &mut scratch, &data, crate::audio::input::InputTiming {
                callback_ns: 0, capture_ns: 0, host_now_ns: 0,
            });
            let mut got = Vec::new();
            let mut starts = Vec::new();
            while let Ok(c) = work_rx.pop() {
                starts.push(c.start_index);
                got.extend(c.samples);
            }
            assert_eq!(got.len(), src.len());
            assert_eq!(starts, [0, 256, 512], "sammenhengende indekser");
            for (g, s) in got.iter().zip(src) {
                assert!((g - s).abs() <= tol, "{g} vs {s}");
            }
            starts.len()
        }
        assert_eq!(run::<f32>(&src, |s| s, 0.0), 3);
        run::<i16>(&src, i16::from_sample, 1.0 / 16384.0);
        run::<u16>(&src, u16::from_sample, 1.0 / 16384.0);
        run::<f64>(&src, f64::from, 1e-6);
    }
}
