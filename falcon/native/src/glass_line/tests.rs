//! FLIP-EACH without a window. Each test names the edit that makes it fail.

use super::*;

fn grey(v: u8) -> [u8; 3] {
    [v, v, v]
}

/// A flat picture of one colour, `w` x `h`.
fn flat(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    (0..w * h).flat_map(|_| c).collect()
}

/// The switch point is where white falls under 3 to 1 (about 56 % grey), and the way back is 47 % grey;
/// 50 % keeps white (the owner: "default to white when it is close to 50-50").
/// FALSIFIER: make `dark_above` use 4.5 to 1 or `white_below` 50 % grey, or let `ink_dark` ignore
/// `was_dark` (no margin), and this fails.
#[test]
fn the_ink_switches_at_three_to_one_and_comes_back_only_below_47_percent() {
    let at = |pct: f32| lin(pct / 100.0);
    assert!((dark_above() - 0.2767).abs() < 0.001, "white #f7f7f7 at 3 to 1: {}", dark_above());
    assert!(!ink_dark(false, at(50.0)), "50 % grey keeps white");
    assert!(!ink_dark(false, at(55.5)), "just under the switch keeps white");
    assert!(ink_dark(false, at(57.0)), "just over it goes dark");
    // The margin: once dark, it holds through the band and goes back only below 47 %.
    for pct in [56.0, 52.0, 49.0, 47.5] {
        assert!(ink_dark(true, at(pct)), "dark holds at {pct} %");
    }
    assert!(!ink_dark(true, at(46.5)), "back to white below 47 %");
    // Panning over a grey that wobbles round the switch point: one change, not a flicker.
    let mut dark = false;
    let mut flips = 0;
    for k in 0..40 {
        let pct = if k % 2 == 0 { 55.0 } else { 58.0 };
        let next = ink_dark(dark, at(pct));
        flips += usize::from(next != dark);
        dark = next;
    }
    assert_eq!(flips, 1, "a wobble across 56 % flips the ink once");
}

/// The picture is read where the stage shows it: through the photo's box and its quarter turns, with the
/// stage colour beyond the photo.
/// FALSIFIER: drop the quarter-turn mapping (turns ignored), read the copy without the box (e.g. from its
/// top-left whatever the box), or count a pixel outside the photo as photo, and this fails.
#[test]
fn the_luminance_is_read_through_the_photos_box_and_turns() {
    // A 4 x 2 copy: left half black, right half white.
    let mut px = Vec::new();
    for _y in 0..2 {
        for x in 0..4 {
            px.extend_from_slice(if x < 2 { &[0, 0, 0, 255] } else { &[255, 255, 255, 255] });
        }
    }
    let pic = |turns| Picture { px: &px, w: 4, h: 2, turns };
    let id = |v: Vec<u8>| v;
    let photo = [100.0, 50.0, 400.0, 200.0];
    // An icon in the photo's right half reads white; in its left half black.
    let right = [400.0, 100.0, 16.0, 16.0];
    let left = [150.0, 100.0, 16.0, 16.0];
    assert!((luminance_under(Some(&pic(0)), photo, right, grey(10), id) - 1.0).abs() < 1e-4);
    assert!(luminance_under(Some(&pic(0)), photo, left, grey(10), id) < 1e-4);
    // Half a turn: the stage shows the copy upside down and mirrored, so the right half is black.
    assert!(luminance_under(Some(&pic(2)), photo, right, grey(10), id) < 1e-4);
    // An icon beyond the photo (a black bar) reads the stage colour; one straddling the edge, the mix.
    let bar = [20.0, 100.0, 16.0, 16.0];
    let stage = grey(128);
    assert!((luminance_under(Some(&pic(0)), photo, bar, stage, id) - rel_lum(stage)).abs() < 1e-5);
    let straddle = [492.0, 100.0, 16.0, 16.0]; // half on the white photo, half on the stage
    let want = (1.0 + rel_lum(stage)) / 2.0;
    assert!((luminance_under(Some(&pic(0)), photo, straddle, stage, id) - want).abs() < 1e-3);
    // The output-gamut transform is applied to the photo's pixels (and only to them).
    let darker = |v: Vec<u8>| v.chunks_exact(4).flat_map(|q| [q[0] / 2, q[1] / 2, q[2] / 2, q[3]]).collect();
    assert!(luminance_under(Some(&pic(0)), photo, right, grey(10), darker) < 0.3);
    // A transparent pixel shows the stage behind it.
    let clear = flat(4, 2, [255, 255, 255, 0]);
    let see_through = Picture { px: &clear, w: 4, h: 2, turns: 0 };
    assert!((luminance_under(Some(&see_through), photo, right, stage, id) - rel_lum(stage)).abs() < 1e-5);
}

/// The trial's file keeps the line's own pin, off by default, and the linger row starts at 1 s (the owner,
/// 13 November 2026: "reduce the default fullscreen linger time from 3 to 1s"), in the reveal countdown's own
/// unit; today's card keeps its setting's 3 s.
/// FALSIFIER: start the row anywhere but "1 s", map its steps through anything but
/// `reveal_linger_frames`, or let the line's pin start on, and this fails.
#[test]
fn the_line_starts_unpinned_and_lingers_one_second() {
    use crate::glass_trial::{TrialValues, LINE_LINGER, ROWS};
    let v = TrialValues::default();
    assert!(!v.line_pin, "the owner: pin off by default");
    assert_eq!(v.line_linger(), crate::support::reveal_linger_frames(1), "the owner's 1 s = 60 ticks");
    assert_eq!(ROWS[LINE_LINGER].label, "Fullscreen line lingers");
    let mut w = v;
    for (k, secs) in [1, 2, 3, 5, 10].into_iter().enumerate() {
        assert!(w.pick(LINE_LINGER, k) || v.sel[LINE_LINGER] == k);
        assert_eq!(w.line_linger(), secs * 60, "step {k}");
    }
}
