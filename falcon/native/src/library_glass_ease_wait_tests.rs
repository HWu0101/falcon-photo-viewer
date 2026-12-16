//! IDLEDRAW (27 November 2026): THE EASE ASKS FOR ITS FRAMES WHILE A READ THAT MAY SHOW A NEW MOVEMENT IS ON ITS WAY.
//! With an idle Library drawing no frame of its own, nothing else asks for the frame after a scroll's last frame; the
//! glass's darkness must not pause there until the tick takes the read. The main session, for the owner (27 November
//! 2026): "While a measurement the ease asked for is still on its way back, the ease asks for the next frame, so the
//! glass's darkness never pauses on a frame nobody asked for." (`glass_backdrop::ease`, "which reads ask".)

use super::*;
use crate::glass_backdrop::ease::Ease;
use std::time::{Duration, Instant};

/// The window's protocol on the bench at 120 Hz, from a frame something else asked for in which what lies under the
/// glass became grey `v`: the hook draws the bar and takes its read without waiting for it; after each frame the window
/// asks for the next one only when the ease asks (`Ease::asks_next`; nothing else moves); every 16 ms the tick takes the
/// reads sent before it (the bench waits for them: a read is back within a frame or two) and asks for a frame when one
/// shows the darkness moving. Runs until nothing has asked for 300 ms. The answer: the frames drawn, the frames only the tick asked for (a pause), and the time of the last frame.
fn run(bench: &mut EaseBench, e: &mut Ease, t0: Instant, ms: &mut u64, v: u8) -> (u32, u32, u64) {
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let start = *ms;
    bench.fill(v);
    bench.draw(e, at(*ms));
    let mut asked = e.asks_next();
    assert!(asked, "the frame after the change: the ease asks at once");
    let (mut frames, mut by_tick, mut last) = (1u32, 0u32, *ms);
    loop {
        *ms += 1;
        if ms.is_multiple_of(16) {
            // A millisecond here is one turn of this loop, which no graphics system keeps pace with in real time. In
            // the app a read is back within a frame or two (the module header of `glass_backdrop::ease`); the bench
            // says the same in its own time: at each tick every read sent before it is back. Without this wait a
            // slower graphics system (the Mac build's machine, 14 December 2026) still had all four buffers of the
            // ring on their way when the 300 quiet turns were over: the next change's frame took no read, so
            // nothing asked.
            bench.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            if e.collect(&bench.device, true) && !asked {
                asked = true;
                by_tick += 1;
            }
        }
        if asked && *ms - last >= 8 {
            bench.draw(e, at(*ms));
            frames += 1;
            last = *ms;
            asked = e.asks_next();
        }
        if !asked && *ms - last >= 300 {
            break;
        }
        assert!(*ms - start < 5000, "the ease settles");
    }
    (frames, by_tick, last - start)
}

/// A CHANGE UNDER THE GLASS KEEPS THE FRAMES COMING UNTIL ITS EASE HAS SETTLED, AND THEN NOTHING ASKS (on a real device;
/// skipped with a line when there is none): the bar settled over a near-white picture, then a frame something else asked
/// for (a scroll's last) puts a dark picture under it: every frame of the clearing is one the ease asked for itself,
/// none waits for the tick; it lands, nothing asks for 300 ms and no read is left in flight. Back to near white: the same
/// for the darkening, in fewer frames.
///
/// FALSIFIER (seen red): `waiting` read as `false` in `Ease::asks_next` (only a read already taken asks):
/// "the frame after the change: the ease asks at once".
#[test]
fn a_change_under_the_glass_keeps_the_frames_until_its_ease_has_settled() {
    let Some(mut bench) = EaseBench::new() else { return };
    let mut e = Ease::default();
    let t0 = Instant::now();
    let mut ms = 0u64;
    // Settled over near white: frames something else asked for, every read taken before the next.
    bench.fill(244);
    for _ in 0..3 {
        bench.draw(&mut e, t0 + Duration::from_millis(ms));
        ms += 16;
        bench.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        assert!(!e.collect(&bench.device, true), "near white from its first frame: nothing moving");
    }
    assert!(!e.asks_next() && e.reads_in_flight() == 0, "premise: settled, nothing on its way");
    let (clear, clear_tick, clear_ms) = run(&mut bench, &mut e, t0, &mut ms, 20);
    let (dark, dark_tick, dark_ms) = run(&mut bench, &mut e, t0, &mut ms, 244);
    println!("IDLEDRAW ease: clearing {clear} frames over {clear_ms} ms ({clear_tick} asked by the tick); darkening {dark} frames over {dark_ms} ms ({dark_tick} asked by the tick)");
    assert_eq!((clear_tick, dark_tick), (0, 0), "no frame of the ease waited for the tick");
    assert!(clear > 20 && dark > 5 && dark * 2 < clear, "both eased over many frames, the clearing slower ({clear}, {dark})");
    bench.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    assert!(!e.collect(&bench.device, true) && !e.easing(), "landed: the last reads show nothing moving");
    assert_eq!(e.reads_in_flight(), 0, "landed: no read left in flight");
    assert!(!e.asks_next(), "landed: nothing asks");
}

/// THE GLASS'S OWN FRAMES ARE NOT A CHANGE UNDER THE GLASS (on a real device; skipped with a line when there is none):
/// over a settled ease, frames that are no change under the glass (`Ease::no_change`: frames the glass asks for itself,
/// as the soft edge does for its own read-backs a frame at a time, and the paint Windows delivers after each present
/// with no request pending) take reads that ask for nothing, so after each the ease asks for no frame: nothing keeps the
/// frames coming. (Seen in the real app before this row: the ease answered each of the soft edge's frames, and then each
/// of Windows' paints, with one of its own, and the frames never stopped.)
///
/// FALSIFIER (seen red): `Ease::no_change` doing nothing: "a frame the glass asked for itself: the ease asks
/// nothing".
#[test]
fn frames_the_glass_asks_for_itself_make_the_ease_ask_nothing() {
    let Some(mut bench) = EaseBench::new() else { return };
    let mut e = Ease::default();
    let t0 = Instant::now();
    let at = |k: u64| t0 + Duration::from_millis(16 * k);
    bench.fill(244);
    for k in 0..3 {
        bench.draw(&mut e, at(k));
        bench.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        e.collect(&bench.device, true);
    }
    assert!(!e.asks_next(), "premise: settled, nothing asks");
    for k in 3..23 {
        e.no_change();
        bench.draw(&mut e, at(k));
        assert!(!e.asks_next(), "a frame the glass asked for itself: the ease asks nothing (frame {k})");
        bench.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        assert!(!e.collect(&bench.device, true), "nothing moves under it");
    }
    assert_eq!(e.reads_in_flight(), 0, "no read left in flight");
}
