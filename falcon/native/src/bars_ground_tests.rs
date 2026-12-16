//! B4 (19 November 2026; `memory_archive/rounds/2026-11-15_library_build/BRIEF-B4-soft-edge-at-fit-and-panel-gap.md`,
//! part 2): THE BARS WITH NO PHOTO UNDER THEM. The rows of the layout, the tone and the window's ground, without a GPU
//! (the pictures and the pixel checks are `platform-tests/stage_look_b4edge.rs`'s). Each test names the edit that fails it.
//! The bars fall in one smooth fall over each whole bar (`BRIEF-B4-fade-out-whole-bar.md`, the owner's pick "I prefer
//! option C"; `BRIEF-B4-bars-row-removed.md`: simply how the bars look, no developer row).

use slint::ComponentHandle;

use crate::soft_edge_wire::{self, corrected, layout, tone_geometry, Band, TonePhoto, ToneScene, FILM_LEN, TOP_LEN};
use crate::test_rig::boot;
use crate::ui;

/// The smoothstep, `u * u * (3 - 2u)` on `[0, 1]`.
fn smoothstep(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// THE WHOLE-BAR FALL, THE OWNER'S OPTION C: each bar's own ground over the stage's colour at `1 - smoothstep(d / D)`,
/// `d` from the window's edge on the bar's side, `D` the bar's OWN depth where it meets the stage: the title bar's height
/// (44 px, the window's `titlebar-h`), the filmstrip's slot (102 px, `film-band`, from the window's bottom edge up), the
/// grid panel's width (from the window's left edge; it follows the column count: 264, 392 and 520 px). Whole (1) at the
/// window's edge, falling without rising, nothing (0) at and past the bar's own edge. At 100, 125, 150, 175 and 200 %,
/// sampled at device rows' (columns') centres as the window's ramp images and the composer sample it: every row whose centre
/// lies inside the bar carries some of the bar's ground (before the 8 bits), none past it; the window's title bar ramp image
/// has as many rows as the band and the 8-bit ramp the formula gives. With the filmstrip hidden or the dock closed, no
/// ramp there; a bar's depth not given, no ramp for it. The window gives `layout_of` its own numbers.
///
/// FALSIFIER (soft_edge_wire.rs, `Layout::ramps`): end the fall at the band's end (`TOP_LEN`, `FILM_LEN`, the side band's
/// length) instead of the bar's own depth, begin it anywhere but the window's edge, use another curve, or let `layout_of`
/// leave out `.bars(..)`, and this fails.
#[test]
fn the_whole_bar_fall_ends_at_each_bars_own_edge() {
    use falcon_gpu::soft_edge::Curve;
    for (cols, panel) in [(2.0f32, 264.0f32), (3.0, 392.0), (4.0, 520.0)] {
        let tiles = 8.0 + (cols - 1.0) * 128.0 + 120.0;
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            let frame = ((1800.0 * scale) as u32, (1200.0 * scale) as u32);
            let l = layout(frame, scale, true, Some(tiles), (false, false), panel).bars(44.0, 102.0);
            let r = l.ramps();
            for (g, depth, rows) in [(r[0], 44.0f64, l.top), (r[1], 102.0, l.film_rows), (r[2], f64::from(panel), l.side.expect("the side band").0)] {
                assert!(g.on, "{g:?}");
                assert_eq!((g.from, f64::from(g.len), g.curve), (0.0, depth, Some(Curve::Smoothstep)), "from the window's edge to the bar's own edge");
                let mut last = 1.0;
                for i in 0..=2000 {
                    let d = depth * 1.2 * f64::from(i) / 2000.0;
                    let (v, want) = (g.at(d), 1.0 - smoothstep(d / depth));
                    assert!((v - want).abs() < 1e-9, "{g:?} at {d}: {v}, want {want}");
                    assert!(v <= last + 1e-12, "{g:?}: rises at {d}");
                    last = v;
                }
                assert_eq!(g.at(0.0), 1.0, "whole at the window's edge");
                assert_eq!(g.at(depth), 0.0, "nothing at the bar's own edge");
                // Device rows: the band reaches past the bar (55, 108 px; 16 px past the tiles), so every row the ramp
                // touches is the band's.
                let s = f64::from(scale);
                assert!(f64::from(rows) >= (depth * s).ceil(), "{g:?} at {scale}: the band's {rows} rows hold the bar");
                for k in 0..rows {
                    let c = (f64::from(k) + 0.5) / s;
                    let v = g.at(c);
                    if c < depth {
                        assert!(v > 0.0, "{g:?} at {scale}: row {k} (centre {c}) inside the bar carries its ground");
                    } else {
                        assert_eq!(v, 0.0, "{g:?} at {scale}: row {k} (centre {c}) past the bar's edge carries nothing");
                    }
                }
            }
            // The title bar's ramp image: the band's rows, the formula to 8 bits.
            let img = soft_edge_wire::ramp_image(&r[0], l.top, scale, true, [23, 23, 23, 255]).to_rgba8().expect("the ramp's pixels");
            assert_eq!((img.width(), img.height()), (1, l.top));
            for (k, px) in img.as_slice().iter().enumerate() {
                let c = (k as f64 + 0.5) / f64::from(scale);
                assert_eq!(px.a, ((1.0 - smoothstep(c / 44.0)) * 255.0).round() as u8, "row {k} at {scale}");
            }
            // The filmstrip hidden, the dock closed: no ramp there.
            let bare = layout(frame, scale, false, None, (false, false), 0.0).bars(44.0, 102.0).ramps();
            assert!(bare[0].on && !bare[1].on && !bare[2].on, "{bare:?}");
            // The bars' depths not given: no ramp for them (the panel's comes from `stage_left`).
            let none = layout(frame, scale, true, Some(tiles), (false, false), panel).ramps();
            assert!(!none[0].on && !none[1].on && none[2].on, "{none:?}");
        }
    }
    // The window gives its own numbers: the title bar's height, the filmstrip's slot, the panel's width.
    let app = boot(1200.0, 800.0);
    app.set_stage_under_on(true);
    app.set_empty_state(false);
    app.set_film_visible(true);
    assert!(app.get_photo_view_shown(), "the photo's view (the Library not mounted)");
    let l = soft_edge_wire::layout_of(&app);
    assert_eq!(l.depths, [app.get_titlebar_h(), app.get_film_band(), app.get_stage_x()], "the bars' own numbers");
    assert_eq!((l.depths[0], l.depths[1]), (44.0, 102.0), "the title bar's height and the filmstrip's slot today");
}

fn photo(rect: [f32; 4], clip: [f32; 4]) -> TonePhoto {
    TonePhoto { image: soft_edge_wire::Picture(slint::Image::default()), rect, px: (1500, 1000), clip }
}

fn scene(rect: [f32; 4]) -> ToneScene {
    ToneScene { photos: vec![photo(rect, [0.0, 0.0, 1800.0, 1200.0])], base: [23.0 / 255.0; 3], stage: [10.0 / 255.0; 3] }
}

/// THE TONE TAKES THE PHOTO'S COLOUR WHERE NO PHOTO LIES UNDER A BAND: with the photo fitted below the title bar and above
/// the filmstrip, the whole of both bands is ground (share 1; the stage's colour where no bar's ramp lies, as here with the
/// bars' depths not given), so their tone
/// comes wholly from the strip of the photo nearest each (the photo's top, its bottom, each as deep as its band is long);
/// zoomed with the photo under the whole of a band, nothing of it is ground (no correction: the tone exactly as before);
/// a photo partly under a band gives a share between, so the tone moves continuously as the person zooms in. With the
/// dock open, its column (the side band's image) is never counted as ground for the title bar's and the filmstrip's. The
/// correction moves the mean by the ground's share from the ground's colour to the nearest part's.
///
/// FALSIFIER (soft_edge_wire.rs): count the photo's rectangle as ground, leave the dock's column in, take the strip from
/// the far side of the photo, or apply the correction without its share, and this fails.
#[test]
fn the_tone_takes_the_nearest_part_where_no_photo_lies_under_a_band() {
    let s = 1.5f32;
    let l = layout((1800, 1200), s, true, None, (false, false), 0.0);
    // Fitted: the photo 1800 x 700 device px from row 250 (below the title bar's band, above the filmstrip's).
    let (fix, strips) = tone_geometry(&l, &scene([0.0, 250.0, 1800.0, 700.0]));
    let top = fix[Band::Top as usize].expect("the title bar's band is all ground");
    let bottom = fix[Band::Bottom as usize].expect("the filmstrip's band is all ground");
    assert!((top.0 - 1.0).abs() < 1e-6 && (bottom.0 - 1.0).abs() < 1e-6, "all ground: {top:?} {bottom:?}");
    assert!(top.1.iter().all(|c| (c - 10.0 / 255.0).abs() < 1e-6), "with no ramp the ground is the stage's colour: {top:?}");
    let (uv, _) = strips[0][Band::Top as usize].expect("the photo's top strip");
    assert!((uv[1] - 0.0).abs() < 1e-6 && (uv[3] - TOP_LEN * s / 700.0).abs() < 1e-4 && uv[0] == 0.0 && uv[2] == 1.0, "the top strip {uv:?}");
    let (uvb, _) = strips[0][Band::Bottom as usize].expect("the photo's bottom strip");
    assert!((uvb[3] - 1.0).abs() < 1e-6 && (uvb[1] - (1.0 - FILM_LEN * s / 700.0)).abs() < 1e-4, "the bottom strip {uvb:?}");
    // Zoomed: the photo under the whole of both bands.
    let (fix, _) = tone_geometry(&l, &scene([-200.0, -300.0, 2400.0, 1900.0]));
    assert!(fix[Band::Top as usize].is_none() && fix[Band::Bottom as usize].is_none(), "under the photo: no correction {fix:?}");
    // Partly: the photo's top 30 device rows inside the title bar's band, over its middle half.
    let rows = soft_edge_wire::rows_for(TOP_LEN, s) as f32;
    let (fix, _) = tone_geometry(&l, &scene([450.0, rows - 30.0, 900.0, 800.0]));
    let (u, _, _) = fix[Band::Top as usize].expect("partly ground");
    let want = 1.0 - (30.0 * 900.0) / (rows * 1800.0);
    assert!((u - want).abs() < 1e-3, "share {u}, want {want}");
    // The dock open: its column is the side band's image, not ground.
    let dock = layout((1800, 1200), s, true, Some(384.0), (false, false), 392.0);
    let (fix, strips) = tone_geometry(&dock, &scene([600.0, 250.0, 1200.0, 700.0]));
    let side_cols = dock.rect(Band::Side).expect("the side band")[2] as f32;
    let (u, _, _) = fix[Band::Top as usize].expect("ground right of the dock");
    assert!((u - (1800.0 - side_cols) / 1800.0).abs() < 1e-4, "share {u} without the dock's {side_cols} columns");
    assert!(strips[0][Band::Top as usize].is_some_and(|(uv, _)| uv[0] == 0.0), "the strip starts at the photo's left edge, right of the dock");
    // The correction.
    let one = |n: [f32; 4]| [n, [0.0; 4]];
    let m = corrected([0.1, 0.1, 0.1], Some((1.0, [0.1; 3], [1.0, 0.0])), one([0.5, 0.2, 0.05, 1.0]));
    assert!((m[0] - 0.5).abs() < 1e-6 && (m[1] - 0.2).abs() < 1e-6 && (m[2] - 0.05).abs() < 1e-6, "all ground: the nearest part's {m:?}");
    let m = corrected([0.3, 0.3, 0.3], Some((0.5, [0.1; 3], [1.0, 0.0])), one([0.5, 0.2, 0.05, 1.0]));
    assert!((m[0] - 0.5).abs() < 1e-6 && (m[1] - 0.35).abs() < 1e-6, "half: {m:?}");
    assert_eq!(corrected([0.3; 3], None, one([0.5, 0.2, 0.05, 1.0])), [0.3; 3], "no correction: the mean as read");
    assert_eq!(corrected([0.3; 3], Some((1.0, [0.1; 3], [1.0, 0.0])), [[0.0; 4]; 2]), [0.3; 3], "a strip not read: the mean as read");
}

/// THE WINDOW SHOWS THE BARS' GROUND WHILE THE SOFT EDGE DRAWS ITS BANDS: `edge-ground` and `ground-fade` on, the two ramps
/// (1:1 on the title bar's band's and the filmstrip's band's device rows, the bar's ground at each row's opacity, 8 bits:
/// whole at the window's edge, nothing at the band's end); the edge off, all off. No developer row chooses it: a
/// `glass-trial.json` that still holds the removed row's key `bars_no_photo` (the eighth and ninth builds wrote it) loads
/// without error, every other row keeping its step, and the next save leaves the key out.
///
/// FALSIFIER: publish `edge-ground` off with a layout or a ramp off its band's rows (soft_edge_wire.rs), leave
/// `ground-fade` off while `edge-ground` is on (main_window.slint), or treat a key that names no row as a broken file
/// (`glass_trial::parse` returning the starting values), and this fails.
#[test]
fn the_window_shows_the_bars_ground_and_no_row_chooses_it() {
    let app = boot(1200.0, 800.0);
    app.set_stage_under_on(true);
    app.set_empty_state(false);
    let l = soft_edge_wire::layout((1200, 800), 1.0, true, None, (false, false), 0.0).bars(44.0, 102.0);
    soft_edge_wire::publish(&app, Some(&l));
    assert!(app.get_edge_ground() && app.get_ground_fade(), "the soft edge's bars: the ground and its ramps");
    let (t, b) = (app.get_edge_gtop(), app.get_edge_gbottom());
    assert!(t.on && t.y == 0.0 && t.h == l.top as f32 && t.w == 1200.0, "{t:?}");
    assert!(b.on && b.y == 800.0 - l.film_rows as f32 && b.h == l.film_rows as f32, "{b:?}");
    let img = app.get_edge_gtop_image().to_rgba8().expect("the ramp's pixels");
    assert_eq!((img.width(), img.height()), (1, l.top));
    let px = img.as_slice();
    assert_eq!(px[0].a, 255, "the bar's whole ground at its edge");
    assert_eq!(px[(l.top - 1) as usize].a, 0, "nothing at its band's end");
    let base = app.global::<ui::Theme>().get_base();
    assert_eq!((px[0].r, px[0].g, px[0].b), (base.red(), base.green(), base.blue()));
    soft_edge_wire::publish(&app, None);
    assert!(!app.get_edge_ground() && !app.get_ground_fade(), "the edge off: the ground as before");
    assert!(!app.get_edge_gtop().on && !app.get_edge_gbottom().on);
    // No row; a file holding the removed row's key loads, the other rows kept, and a save leaves the key out.
    use crate::glass_trial::{parse, serialize, ROWS, SHADOW};
    assert!(ROWS.iter().all(|r| r.key != "bars_no_photo" && r.label != "Bars with no photo under them"), "no such row");
    for (rev, held) in [(4, "Fade out"), (5, "Solid (before)"), (5, "Fade out (whole bar)")] {
        let old = format!("{{\"rev\": {rev}, \"on\": false, \"rows\": {{\"bars_no_photo\": \"{held}\", \"shadow\": \"40%\"}}}}");
        let w = parse(&old);
        assert!(!w.on, "a file of revision {rev} holding {held}: the saved switch is kept");
        assert_eq!(ROWS[SHADOW].steps[w.sel[SHADOW]], "40%", "a file of revision {rev} holding {held}: the other rows are kept");
        assert!(!serialize(&w).contains("bars_no_photo"), "the next save leaves the key out");
    }
}

/// A/B COMPARE'S BARS TAKE THEIR TONE FROM BOTH HALVES (the main session's answer, 20 November 2026: "Compare's bars are the
/// same bars"): at the default size, with no photo under a band, its nearest part is ONE mean of both halves' strips (each
/// inside its half's column), weighted by their areas; the tone differs between two differently coloured pairs and is grey
/// for two grey photos; with one half empty, the other half's strip alone.
///
/// FALSIFIER (soft_edge_wire.rs): take only half A's strip, weigh the halves equally whatever their strips' areas, or
/// leave a half's column unclipped (its strip reaches into the other half), and this fails.
#[test]
fn compare_takes_the_tone_from_both_halves() {
    let s = 1.5f32;
    let l = layout((1800, 1200), s, true, None, (false, false), 0.0).bars(44.0, 102.0);
    // Two halves of 899 device px with a 2 px gap; each photo fitted inside its half, below the title bar's band.
    let (a_clip, b_clip) = ([0.0, 0.0, 899.0, 1200.0], [901.0, 0.0, 899.0, 1200.0]);
    let pair = |w_a: f32| ToneScene {
        photos: vec![photo([0.0, 300.0, w_a, 500.0], a_clip), photo([901.0, 300.0, 899.0, 500.0], b_clip)],
        base: [23.0 / 255.0; 3],
        stage: [10.0 / 255.0; 3],
    };
    let (fix, strips) = tone_geometry(&l, &pair(899.0));
    let (u, _, w) = fix[Band::Top as usize].expect("the title bar's band is all ground");
    assert!((u - 1.0).abs() < 1e-6 && w[0] > 0.0 && w[1] > 0.0 && (w[0] - w[1]).abs() < 1e-3, "both halves' strips, equal areas: {u} {w:?}");
    let (ua, ub) = (strips[0][Band::Top as usize].expect("half A's strip").0, strips[1][Band::Top as usize].expect("half B's strip").0);
    assert!(ua[2] <= 1.0 + 1e-6 && ub[0] >= 0.0, "each strip inside its own photo: {ua:?} {ub:?}");
    let tone = |a: [f32; 4], b: [f32; 4], fx: soft_edge_wire::Fix| falcon_gpu::soft_edge::tone_of_mean(corrected([10.0 / 255.0; 3], Some(fx), [a, b]));
    let fx = fix[Band::Top as usize].expect("fix");
    let (warm, cool) = (tone([0.9, 0.3, 0.1, 1.0], [0.8, 0.5, 0.1, 1.0], fx), tone([0.1, 0.3, 0.9, 1.0], [0.1, 0.6, 0.7, 1.0], fx));
    assert!(warm[0] > warm[2] && cool[2] > cool[0], "two differently coloured pairs give different tones: {warm:?} {cool:?}");
    let grey = tone([0.5, 0.5, 0.5, 1.0], [0.3, 0.3, 0.3, 1.0], fx);
    assert!((grey[0] - grey[1]).abs() < 1e-6 && (grey[1] - grey[2]).abs() < 1e-6, "two grey photos: a grey tone {grey:?}");
    // Half A narrower: its strip weighs less.
    let (fix, _) = tone_geometry(&l, &pair(450.0));
    let (_, _, w) = fix[Band::Top as usize].expect("fix");
    assert!(w[0] < w[1] * 0.6, "the narrower half's strip weighs less: {w:?}");
    // One half only: that half's strip alone.
    let one = ToneScene { photos: vec![photo([901.0, 300.0, 899.0, 500.0], b_clip)], base: [23.0 / 255.0; 3], stage: [10.0 / 255.0; 3] };
    let (fix, _) = tone_geometry(&l, &one);
    let (_, _, w) = fix[Band::Top as usize].expect("fix");
    assert!(w[0] > 0.0 && w[1] == 0.0, "one photo: its strip alone {w:?}");
}
