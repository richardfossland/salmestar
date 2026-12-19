//! Lydtråden skal ikke allokere. En tellende allokator teller allokeringer på tråden som
//! har slått på `COUNTING`, mens testen kjører det callbackene kjører. Idé fra Encores
//! `encore-audio/tests/rt_alloc.rs`.

use super::input::tests::rig;
use super::input::{spawn_mic, InputTiming};
use super::player::tests::{sine_song, Rig, BLOCK, SR};
use super::player::BlockTiming;
use crate::audio::clock::{ClockPoint, SongClock};
use crossbeam_channel::bounded;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

struct Counting;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static FREES: Cell<usize> = const { Cell::new(0) };
}

fn bump(c: &'static std::thread::LocalKey<Cell<usize>>) {
    let _ = COUNTING.try_with(|on| {
        if on.get() {
            let _ = c.try_with(|n| n.set(n.get() + 1));
        }
    });
}

// SAFETY: Delegerer rett til `System`, som oppfyller `GlobalAlloc`.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump(&ALLOCS);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        bump(&FREES);
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump(&ALLOCS);
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Kjører `f` og returnerer (allokeringer, frigjøringer) gjort på denne tråden.
fn counted(f: impl FnOnce()) -> (usize, usize) {
    ALLOCS.with(|a| a.set(0));
    FREES.with(|a| a.set(0));
    COUNTING.with(|c| c.set(true));
    f();
    COUNTING.with(|c| c.set(false));
    (ALLOCS.with(Cell::get), FREES.with(Cell::get))
}

#[test]
fn the_output_callback_neither_allocates_nor_frees() {
    for (song_rate, label) in [(48_000u32, "samme rate"), (44_100, "resampling")] {
        let mut rig = Rig::new(SR);
        rig.song_tx.send(sine_song(440.0, 3.0, song_rate)).unwrap();
        rig.controls.set_playing(true);
        let mut buf = vec![0.0f32; BLOCK * 2];
        rig.blocks(2); // varm opp (første buffer tar imot sangen)
        let (a, f) = counted(|| {
            for k in 0..300u64 {
                rig.renderer.render(
                    &mut buf,
                    BlockTiming {
                        callback_ns: 1_000_000_000_000 + k * 5_333_333,
                        playback_ns: 1_000_000_000_000 + k * 5_333_333 + 15_000_000,
                        host_now_ns: 4_000_000_000 + k * 5_333_333,
                    },
                );
                if k == 100 {
                    rig.controls.set_playing(false);
                }
                if k == 150 {
                    rig.controls.request_seek(1_500.0);
                    rig.controls.set_playing(true);
                }
            }
        });
        assert_eq!((a, f), (0, 0), "utgangs-callbacken allokerte/frigjorde ({label})");
    }
}

#[test]
fn the_input_callback_neither_allocates_nor_frees() {
    let mut r = rig(2);
    let clock = Arc::new(SongClock::default());
    clock.publish(ClockPoint { host_ns: 0, song_ms: 0.0, running: true });
    let (frames_tx, _frames_rx) = bounded(4);
    let (tap_a, _ha) = spawn_mic("a", 0, SR, Arc::clone(&clock), frames_tx.clone());
    let (tap_b, _hb) = spawn_mic("b", 1, SR, clock, frames_tx);
    r.join_tx.send(tap_a).unwrap();
    r.join_tx.send(tap_b).unwrap();
    let block = vec![0.1f32; 512 * 2];
    // Varm opp: mikrofonene meldes inn i første kall.
    r.cb.process(&block, InputTiming { callback_ns: 0, capture_ns: 0, host_now_ns: 0 });
    let (a, f) = counted(|| {
        for k in 1..400u64 {
            r.cb.process(&block, InputTiming { callback_ns: k * 10_000_000, capture_ns: k * 10_000_000, host_now_ns: k * 10_000_000 });
        }
    });
    assert_eq!((a, f), (0, 0), "inngangs-callbacken allokerte/frigjorde");
}

#[test]
fn the_pitch_tracker_does_not_allocate_after_construction() {
    let mut t = super::pitch::PitchTracker::new(48_000);
    let chunk: Vec<f32> = (0..4096).map(|i| (i as f32 * 0.0575).sin() * 0.4).collect();
    let mut n = 0usize;
    t.push_chunk(&chunk, 0, 0, |_| n += 1); // varm opp
    let (a, _) = counted(|| {
        for k in 1..50u64 {
            t.push_chunk(&chunk, k * 4096, k * 85_333_333, |_| n += 1);
        }
    });
    assert!(n > 100);
    assert_eq!(a, 0, "analysen allokerte");
}

#[test]
fn the_converting_callbacks_neither_allocate_nor_free() {
    use super::format::{process_input, render_into};
    let mut rig = Rig::new(SR);
    rig.song_tx.send(sine_song(440.0, 3.0, 44_100)).unwrap();
    rig.controls.set_playing(true);
    let mut scratch = vec![0.0f32; super::format::SCRATCH_SAMPLES];
    let mut out = vec![0i16; BLOCK * 2];
    let mut inp = rig_in();
    let data = vec![1000i16; 512];
    let mut tap_scratch = vec![0.0f32; super::format::SCRATCH_SAMPLES];
    let timing = |k: u64| BlockTiming {
        callback_ns: 1_000_000_000_000 + k * 5_333_333,
        playback_ns: 1_000_000_000_000 + k * 5_333_333 + 15_000_000,
        host_now_ns: 4_000_000_000 + k * 5_333_333,
    };
    render_into::<i16>(&mut rig.renderer, &mut scratch, &mut out, timing(0)); // varm opp
    process_input(&mut inp.cb, &mut tap_scratch, &data, InputTiming { callback_ns: 0, capture_ns: 0, host_now_ns: 0 });
    let (a, f) = counted(|| {
        for k in 1..200u64 {
            render_into::<i16>(&mut rig.renderer, &mut scratch, &mut out, timing(k));
            let ns = k * 10_000_000;
            process_input(&mut inp.cb, &mut tap_scratch, &data, InputTiming { callback_ns: ns, capture_ns: ns, host_now_ns: ns });
        }
    });
    assert_eq!((a, f), (0, 0));
}

/// Inngangsrigg med én mikrofon på kanal 1.
fn rig_in() -> super::input::tests::MicRig {
    let r = rig(1);
    let clock = Arc::new(SongClock::default());
    clock.publish(ClockPoint { host_ns: 0, song_ms: 0.0, running: true });
    let (frames_tx, _rx) = bounded(4);
    let (tap, handle) = spawn_mic("z", 0, SR, clock, frames_tx);
    std::mem::forget(handle); // tråden dør med testprosessen
    r.join_tx.send(tap).unwrap();
    r
}
