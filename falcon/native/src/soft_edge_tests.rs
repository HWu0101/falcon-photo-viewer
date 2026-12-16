//! A3c (15 November 2026): the soft edge's wiring rows (`soft_edge_wire.rs`): where the bands lie, the tone's ease
//! over a sequence of photos, and the developer row. The pictures are drawn offscreen by `platform-tests/stage_look.rs`.

use std::time::Duration;

use crate::soft_edge_wire::{self, ease, layout, rows_for, Band, Tone, START_TONE, TONE_EASE, TONE_SETTLED};
use falcon_gpu::soft_edge::{tone_of_mean, Curve, EdgeSide};

/// The bands' rectangles are whole device pixels counted from the window's edges, exactly the rows whose centre
/// lies inside the fade (no row past the fade is drawn as a band), at every scale the owner's Windows offers.
/// The filmstrip hidden: no bottom band (a sharp cut). The dock closed: no side band.
///
/// FALSIFIER (L28): count a band's rows as `ceil(L * scale)` in `rows_for` (at 150 %, 82.5 gives 83 rows instead of
/// 82); or anchor the bottom band at the filmstrip's top instead of the window's bottom.
#[test]
fn the_bands_lie_on_whole_pixels_from_the_window_s_edges() {
    for (scale, top, film) in [(1.0f32, 55u32, 108u32), (1.25, 69, 135), (1.5, 82, 162), (1.75, 96, 189), (2.0, 110, 216)] {
        assert_eq!(rows_for(55.0, scale), top, "title bar band at {scale}");
        assert_eq!(rows_for(108.0, scale), film, "filmstrip band at {scale}");
        let frame = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
        // The default dock: 392 px, its tiles ending at 384 (A3c ruling 1: the edge ends 16 px past the TILES).
        let l = layout(frame, scale, true, Some(384.0), (false, false), 392.0);
        assert_eq!(l.rect(Band::Top), Some([0, 0, frame.0, top]));
        assert_eq!(l.rect(Band::Bottom), Some([0, frame.1 - film, frame.0, film]));
        assert_eq!(l.rect(Band::Side), Some([0, 0, rows_for(384.0 + 16.0, scale), frame.1]));
        assert_eq!(l.canvas_need(), (frame.0, top + film), "the title bar's band and the filmstrip's (the review's fix 1: the show handle's edge has its own canvas)");
        // The two bands share the canvas: the title bar's at its top, the filmstrip's below it.
        assert_eq!(l.clip(Band::Top), Some([0, 0, frame.0 as i32, top as i32]));
        assert_eq!(l.clip(Band::Bottom), Some([0, top as i32, frame.0 as i32, film as i32]));
        let hidden = layout(frame, scale, false, None, (false, false), 0.0);
        assert_eq!(hidden.rect(Band::Bottom), None, "the filmstrip hidden: a sharp cut, no band");
        assert_eq!(hidden.rect(Band::Side), None, "the dock closed: no side edge");
        assert_eq!(hidden.clip(Band::Bottom), None);
    }
}

/// Each band is section 2's definition: the title bar's `40 u^3` and `0.75 u^3` over 55 px from the top; the
/// filmstrip's long tail, the same `u^3` for its blur and its shade, over 108 px from the bottom (the owner, 22 November
/// 2026: "I prefer the long tail for filmstrip edge"); the side edge's plateau blur and smoothstep shade from the window's left to 16 px past the grid's tiles (A3c ruling 1:
/// 400 px for the default dock, whose tiles end at 384; `1198:6`'s L).
///
/// FALSIFIER (L28): give the side edge the plateau for its shade too; or the filmstrip's band the plateau
/// (`FILM_CURVE = PLATEAU`).
#[test]
fn each_band_is_section_2_s_definition() {
    let l = layout((1800, 1200), 1.5, true, Some(384.0), (false, false), 392.0);
    let t = l.band(Band::Top, START_TONE).unwrap();
    assert_eq!((t.from, t.length, t.sigma_edge, t.blur, t.shade_edge, t.shade), (EdgeSide::Top, 55.0, 40.0, Curve::Cubic, 0.75, Curve::Cubic));
    let b = l.band(Band::Bottom, START_TONE).unwrap();
    assert_eq!((b.from, b.length, b.sigma_edge, b.blur, b.shade_edge, b.shade), (EdgeSide::Bottom, 108.0, 40.0, Curve::Cubic, 0.75, Curve::Cubic));
    let pl = Curve::Plateau { t: 85.0366, p: 2.5 };
    let s = l.band(Band::Side, START_TONE).unwrap();
    assert_eq!((s.from, s.length, s.sigma_edge, s.blur, s.shade_edge, s.shade), (EdgeSide::Left, 400.0, 40.0, pl, 0.75, Curve::Smoothstep));
    // No developer row chooses the curve. A `glass-trial.json` that still holds the removed row's key `film_edge` (the
    // builds up to the thirteenth test build wrote it) loads without error, every other row keeping its step, and the
    // next save leaves the key out.
    use crate::glass_trial::{parse, serialize, ROWS, SHADOW};
    assert!(ROWS.iter().all(|r| r.key != "film_edge" && r.label != "Filmstrip edge"), "no such row");
    for held in ["Full, then fade", "Long tail"] {
        let old = format!("{{\"rev\": 5, \"on\": false, \"rows\": {{\"film_edge\": \"{held}\", \"shadow\": \"40%\"}}}}");
        let w = parse(&old);
        assert!(!w.on, "a file holding {held}: the saved switch is kept");
        assert_eq!(ROWS[SHADOW].steps[w.sel[SHADOW]], "40%", "a file holding {held}: the other rows are kept");
        assert!(!serialize(&w).contains("film_edge"), "the next save leaves the key out");
    }
}

/// THE TONE NEVER JUMPS between photos. A sequence of generated photos, each held for a few frames, then a run of
/// photos changed on every frame (a held arrow), then an idle pause of seconds followed by a new photo: the tone each
/// frame is drawn with moves by at most what one frame of the ease allows (`TONE_STEP_MAX` of a 200 ms ease, about
/// 22 % of the gap in one 50 ms step and so far less at 60 or 144 Hz), it reaches each held photo's tone within the
/// ease, and it lands exactly on it.
///
/// FALSIFIER (L28): drop the `min(TONE_STEP_MAX)` in `ease` (the frame after the pause jumps to the new tone); or set
/// the tone straight from the mean (`cur = target`).
#[test]
fn the_tone_eases_over_a_sequence_of_photos_without_a_jump() {
    // The mean colour of what lies under a band for four generated photos (pale sky, dark street, busy greens,
    // neutral grey), and the tones they give.
    let means = [[0.80f32, 0.86, 0.95], [0.10, 0.09, 0.14], [0.25, 0.55, 0.20], [0.5, 0.5, 0.5]];
    let tones: Vec<[f32; 3]> = means.iter().map(|m| tone_of_mean(*m)).collect();
    let mut t = Tone::default();
    let mut worst_step = 0.0f32;
    let run = |t: &mut Tone, target: [f32; 3], frames: usize, dt: Duration, worst: &mut f32| {
        t.target = target;
        for _ in 0..frames {
            let next = ease(t.cur, t.target, dt);
            let gap = (0..3).map(|i| (t.target[i] - t.cur[i]).abs()).fold(0.0, f32::max);
            let step = (0..3).map(|i| (next[i] - t.cur[i]).abs()).fold(0.0, f32::max);
            // One frame moves the tone by at most a 50 ms ease step of the gap (and never past the target).
            let k = 1.0 - (-(dt.min(soft_edge_wire::TONE_STEP_MAX).as_secs_f32()) / (TONE_EASE.as_secs_f32() / 3.0)).exp();
            assert!(step <= gap * k + TONE_SETTLED + 1e-6, "a step of {step} on a gap of {gap}");
            *worst = worst.max(step);
            t.cur = next;
        }
    };
    let frame = Duration::from_micros(16_667);
    for tone in &tones {
        run(&mut t, *tone, 24, frame, &mut worst_step); // 400 ms held: arrived (within 5 % at 200 ms, landed by then)
        assert_eq!(t.cur, *tone, "a held photo's tone is reached and landed on exactly");
        assert!(t.settled());
    }
    for i in 0..40 {
        run(&mut t, tones[i % 4], 1, frame, &mut worst_step); // a held arrow
    }
    // A long idle, then a new photo: the first frame after the pause eases from where the tone was.
    run(&mut t, tones[2], 1, Duration::from_secs(5), &mut worst_step);
    assert_ne!(t.cur, tones[2], "the frame after a long pause does not jump to the new tone");
    // Between the darkest and the palest sample tones the full gap is about 0.1; one 60 Hz frame moves at most 22 %
    // of a 50 ms step: well under one level of 255 per frame at 144 Hz.
    assert!(worst_step < 0.05, "worst step {worst_step}");
}

/// SOFTEDGE (5 December 2026): A PERSON WHO PICKS EACH GLASS QUALITY in Settings > Display > Look and browses in
/// the photo view (filmstrip shown, 1920 x 1080 at 125 % and 3840 x 2160 at 150 %), or scrolls the Library (no filmstrip
/// band), gets these hand-overs and passes on the graphics chip in each frame the window draws: at Full, as built, each
/// bar's edge from its own marker (2 hand-overs, each bar's passes: its pyramid's levels, the two blurs, the compose, the
/// mean's two) and C2 (its six measures and its overlay); at Efficient, both bars from the title bar's marker (1
/// hand-over) in one set of passes. In the Library both have the title bar's marker alone.
#[test]
fn the_passes_per_frame_at_each_glass_quality_step() {
    use crate::glass_step::GlassStep;
    use crate::glass_trial::edge_work;
    use crate::soft_edge_wire::EdgeWork;
    use falcon_gpu::soft_edge::passes_for;
    // C2's six measures and its overlay: every frame the title bar's edge is drawn, at Full and Efficient.
    const C2_PASSES: u32 = 7;
    assert_eq!(edge_work(GlassStep::Full), EdgeWork::Full);
    assert_eq!(edge_work(GlassStep::Efficient), EdgeWork::Efficient);
    for (frame, scale) in [((1920u32, 1080u32), 1.25f32), ((3840, 2160), 1.5)] {
        for (film, view) in [(true, "photo view"), (false, "Library")] {
            let l = layout(frame, scale, film, None, (false, false), 0.0);
            // What the frame takes when what lies under the bars changed (Full and Efficient: in every frame).
            let mut got = Vec::new();
            for step in [GlassStep::Full, GlassStep::Efficient] {
                let w = edge_work(step);
                let (mut handovers, mut passes) = (0u32, 0u32);
                for marker in [Band::Top, Band::Bottom].into_iter().filter(|b| l.marker(*b) && l.rect(*b).is_some()) {
                    let bands: Vec<_> = w.marker_bands(&l, marker).into_iter().filter_map(|b| l.band(b, START_TONE)).collect();
                    if !bands.is_empty() {
                        handovers += 1;
                        passes += passes_for(&bands, &w.work()).unwrap();
                    }
                }
                passes += C2_PASSES;
                got.push((step, handovers, passes));
            }
            let one = |b: Band, w: EdgeWork| passes_for(&[l.band(b, START_TONE).unwrap()], &w.work()).unwrap();
            let full_passes = C2_PASSES + one(Band::Top, EdgeWork::Full) + if film { one(Band::Bottom, EdgeWork::Full) } else { 0 };
            let eff_passes = C2_PASSES
                + if film {
                    passes_for(&[l.band(Band::Top, START_TONE).unwrap(), l.band(Band::Bottom, START_TONE).unwrap()], &EdgeWork::Efficient.work()).unwrap()
                } else {
                    one(Band::Top, EdgeWork::Efficient)
                };
            eprintln!("{view} {frame:?} at {scale}: {got:?}");
            assert_eq!(got[0], (GlassStep::Full, if film { 2 } else { 1 }, full_passes), "{view}: Full as built");
            assert_eq!(got[1], (GlassStep::Efficient, 1, eff_passes), "{view}: Efficient, one hand-over");
            if film {
                assert!(eff_passes < full_passes, "{view}: both bars share one set of passes");
                assert_eq!(full_passes, 27, "{view}: today's 27 passes (2 x 10, C2's 7) at both sizes");
            }
        }
    }
}
