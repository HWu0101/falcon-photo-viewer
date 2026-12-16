//! THE LAG ROUND (1 December 2026): a shadow whose colour changes is coloured again from its kept blurred shape instead
//! of being drawn and blurred again (`vendor/i-slint-renderer-femtovg/shadow_masks.rs`), on a real GPU, headless, on
//! Vulkan and on DirectX 12.
//!
//! A tile's shadow darkens at once under the pointer and eases back over 120 ms (`grid.slint`, `filmstrip.slint`).
//! Upstream's shadow texture has its colour in it, so every frame of the fade drew and blurred the shape again, for
//! every tile the pointer had just left. Two windows play the same pointer sweep here, one this way and one upstream's
//! (`set_shadow_masks(false)`):
//! - every frame is the same, byte for byte (nothing drawn changes), with even and uneven corners, the two
//!   outside-only shadows and sizes that are no whole number of real pixels;
//! - a fading shadow's shape is blurred once for its geometry, however many tiles fade and however long;
//! - the kept masks stay within their budget, the ones used longest ago go first, a large shadow keeps none, and
//!   `release_kept_graphics` lets go of all of them;
//! - a mask made at one scale factor is not used at another;
//! - a release asked for while a frame is being drawn is done after that frame's flush.
//!
//! A process of its own, because it installs its own Slint platform.

#[path = "../../crates/test-support/hw_child.rs"]
mod hw_child;
#[path = "headless.rs"]
mod headless;

use headless::{gpu_for, inst, platform, Gpu, Inst};
use i_slint_renderer_femtovg::{release_kept_graphics, set_shadow_masks, shadow_masks_kept_bytes, shadows_blurred, shadows_coloured};
use slint::wgpu_29::wgpu;
use slint::ComponentHandle;

slint::slint! {
    // A row of tiles as the grid's and the strip's are: the shadow darkens at once under the pointer (`hot`) and eases
    // back over 120 ms. Below them, shadows that fade with `hot == 0`: one with four different corners and both
    // offsets (a mask copied upside down or mirrored would show), and the two outside-only kinds.
    export component Tiles inherits Window {
        in property <int> hot: -1;
        background: #20262c;
        for i in 8: Rectangle {
            x: 14px + i * 46px;
            y: 16px;
            width: 40px;
            height: 30px;
            border-radius: 5px;
            background: #39414a;
            drop-shadow-color: i == root.hot ? #000000d0 : #00000050;
            drop-shadow-blur: 9px;
            drop-shadow-offset-y: 2px;
            animate drop-shadow-color { duration: i == root.hot ? 0ms : 120ms; easing: ease; }
        }
        Rectangle {
            x: 16px; y: 74px; width: 61px; height: 33px;
            border-top-left-radius: 14px; border-top-right-radius: 2px; border-bottom-right-radius: 9px; border-bottom-left-radius: 0px;
            background: #39414a;
            drop-shadow-color: root.hot == 0 ? #1060ffc0 : #00000060;
            drop-shadow-blur: 7px;
            drop-shadow-offset-x: 3px;
            drop-shadow-offset-y: 1px;
            animate drop-shadow-color { duration: 120ms; easing: ease; }
        }
        Rectangle {
            x: 110px; y: 74px; width: 52px; height: 34px;
            border-radius: 6px;
            drop-shadow-color: root.hot == 0 ? #ffd040e0 : #00000070;
            drop-shadow-blur: 8px;
            drop-shadow-offset-y: 2px;
            drop-shadow-spread: -0.015625px;
            animate drop-shadow-color { duration: 120ms; easing: ease; }
        }
        Rectangle {
            x: 196px; y: 74px; width: 52px; height: 34px;
            border-radius: 6px;
            drop-shadow-color: root.hot == 0 ? #40ff90e0 : #00000070;
            drop-shadow-blur: 8px;
            drop-shadow-offset-y: 2px;
            drop-shadow-spread: -0.03125px;
            animate drop-shadow-color { duration: 120ms; easing: ease; }
        }
    }

    // Two shadows of one size and one blur whose corners differ: a mask belongs to its corners too.
    export component Corners inherits Window {
        in property <bool> lit;
        background: #20262c;
        Rectangle {
            x: 16px; y: 16px; width: 61px; height: 33px;
            border-radius: 3px;
            background: #39414a;
            drop-shadow-color: root.lit ? #000000d0 : #00000050;
            drop-shadow-blur: 7px;
            animate drop-shadow-color { duration: 120ms; easing: ease; }
        }
        Rectangle {
            x: 110px; y: 16px; width: 61px; height: 33px;
            border-radius: 16px;
            background: #39414a;
            drop-shadow-color: root.lit ? #000000d0 : #00000050;
            drop-shadow-blur: 7px;
            animate drop-shadow-color { duration: 120ms; easing: ease; }
        }
    }

    // One shadow whose place, size, corners and blur are set from outside, for the same size in real pixels at two
    // scale factors.
    export component Scaled inherits Window {
        in property <length> sx;
        in property <length> sy;
        in property <length> sw;
        in property <length> sh;
        in property <length> sr;
        in property <length> sblur;
        in property <bool> lit;
        background: #20262c;
        Rectangle {
            x: root.sx; y: root.sy; width: root.sw; height: root.sh;
            border-radius: root.sr;
            background: #39414a;
            drop-shadow-color: root.lit ? #ff2020e0 : #2040ffa0;
            drop-shadow-blur: root.sblur;
            animate drop-shadow-color { duration: 120ms; easing: ease; }
        }
    }

    // A shadow whose colour follows `on`, easing over 120 ms.
    component Shade inherits Rectangle {
        in property <bool> on;
        border-radius: 12px;
        drop-shadow-color: self.on ? #000000c0 : #00000040;
        drop-shadow-blur: 9px;
        animate drop-shadow-color { duration: 120ms; easing: ease; }
    }

    // Eight shadows of eight sizes, each about 0.85 MiB as a mask (more than the masks' budget together), and a ninth
    // whose mask would be larger than a quarter of the budget. Each has its own switch, so one changing its colour
    // leaves the others' textures as they are.
    export component Large inherits Window {
        in property <bool> l0;
        in property <bool> l1;
        in property <bool> l2;
        in property <bool> l3;
        in property <bool> l4;
        in property <bool> l5;
        in property <bool> l6;
        in property <bool> l7;
        in property <bool> big;
        background: #20262c;
        Shade { x: 30px; y: 30px; width: 380px; height: 380px; on: root.l0; }
        Shade { x: 30px; y: 30px; width: 382px; height: 382px; on: root.l1; }
        Shade { x: 30px; y: 30px; width: 384px; height: 384px; on: root.l2; }
        Shade { x: 30px; y: 30px; width: 386px; height: 386px; on: root.l3; }
        Shade { x: 30px; y: 30px; width: 388px; height: 388px; on: root.l4; }
        Shade { x: 30px; y: 30px; width: 390px; height: 390px; on: root.l5; }
        Shade { x: 30px; y: 30px; width: 392px; height: 392px; on: root.l6; }
        Shade { x: 30px; y: 30px; width: 394px; height: 394px; on: root.l7; }
        Shade { x: 20px; y: 20px; width: 470px; height: 470px; on: root.big; }
    }
}

/// The masks' budget (`shadow_masks::MASK_BYTES`).
const MASK_BYTES: u64 = 4 << 20;

/// The backends this machine has, each with a device. Metal is in the list for the Mac, whose only graphics API it
/// is: without it every row here fails there with "no graphics adapter" (as `backdrop.rs` lists it).
fn backends() -> Vec<(wgpu::Backends, Gpu)> {
    let mut out = Vec::new();
    for backend in [wgpu::Backends::VULKAN, wgpu::Backends::DX12, wgpu::Backends::METAL] {
        match gpu_for(backend) {
            Some(gpu) => out.push((backend, gpu)),
            None => eprintln!("{backend:?}: no adapter; skipped"),
        }
    }
    out
}

/// What one frame cost in shadows: shapes drawn and blurred, textures coloured from a kept mask.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Cost {
    blurred: u64,
    coloured: u64,
}

impl std::ops::AddAssign for Cost {
    fn add_assign(&mut self, o: Self) {
        self.blurred += o.blurred;
        self.coloured += o.coloured;
    }
}

/// One frame of `w` this way (`masks`) or upstream's; its picture and its cost.
fn frame<C: ComponentHandle>(gpu: &Gpu, w: &Inst<C>, masks: bool) -> (Vec<u8>, Cost) {
    set_shadow_masks(masks);
    let (b, c) = (shadows_blurred(), shadows_coloured());
    let px = w.frame(gpu);
    set_shadow_masks(true);
    (px, Cost { blurred: shadows_blurred() - b, coloured: shadows_coloured() - c })
}

/// Where two frames first differ, and how far apart they are at most.
fn differs(a: &[u8], b: &[u8], width: u32) -> Option<String> {
    let first = a.iter().zip(b).position(|(x, y)| x != y)?;
    let most = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
    let pixels = a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x != y).count();
    let px = (first / 4) as u32;
    Some(format!("{pixels} pixels differ, the first at {} {}, the largest difference {most} of 255", px % width, px / width))
}

/// THE ROWS OF THE KEPT MASK, in what the person does: the pointer sweeps along a row of tiles, each tile's shadow
/// darkening at once and easing back after the pointer left; every frame is upstream's frame, and the shape is blurred
/// once for each geometry whose colour changes, not once a frame for each fading tile.
/// FALSIFIERS (each run and seen red): no mask ever kept (`keeps_mask` false in `draw_box_shadow`) fails "N shadow
/// shapes blurred during the sweep (3 expected)"; `colour_shadow_from_mask` without its copy of the mask fails "frame
/// differs"; a mask's geometry without its corner radii (`Shape::of` leaving the four radii out) fails "two corner
/// shapes of one size, frame 2: frame differs".
#[test]
fn a_fading_shadow_colour_blurs_its_shape_once_and_every_frame_is_upstreams() {
    if !hw_child::run_here(module_path!(), "a_fading_shadow_colour_blurs_its_shape_once_and_every_frame_is_upstreams") {
        return;
    }
    let clock = platform();
    let mut fails: Vec<String> = Vec::new();
    let gpus = backends();
    assert!(!gpus.is_empty(), "no graphics adapter: the row ran nothing");
    const LOGICAL: (u32, u32) = (396, 130);
    for (backend, gpu) in &gpus {
        for scale in [1.0f32, 1.5] {
            let a = inst(gpu, LOGICAL, scale, || Tiles::new().expect("component")); // this way
            let b = inst(gpu, LOGICAL, scale, || Tiles::new().expect("component")); // upstream's
            let width = a.target.width();
            // `count` frames with the pointer on tile `hot` (-1: off the row): what they cost this way and upstream's.
            let step = |hot: i32, count: usize, name: &str, fails: &mut Vec<String>| -> (Cost, Cost) {
                a.ui.set_hot(hot);
                b.ui.set_hot(hot);
                let (mut ours, mut theirs) = (Cost::default(), Cost::default());
                for k in 0..count {
                    clock.set(clock.get() + 16);
                    let (pa, ca) = frame(gpu, &a, true);
                    let (pb, cb) = frame(gpu, &b, false);
                    ours += ca;
                    theirs += cb;
                    if let Some(d) = differs(&pa, &pb, width) {
                        fails.push(format!("{backend:?} {scale}x, {name}, frame {k}: frame differs from upstream's: {d}"));
                    }
                }
                (ours, theirs)
            };
            // The sweep: the pointer rests three frames on each tile, then leaves the row and the last fades end.
            let sweep = |name: &str, fails: &mut Vec<String>| -> (Cost, Cost) {
                let (mut ours, mut theirs) = (Cost::default(), Cost::default());
                for hot in (0..8).chain([-1]) {
                    let (o, t) = step(hot, if hot < 0 { 12 } else { 3 }, name, fails);
                    ours += o;
                    theirs += t;
                }
                (ours, theirs)
            };
            // At rest: every shadow is made for the first time, upstream's way in both windows.
            let (ours, theirs) = step(-1, 2, "at rest", &mut fails);
            if ours != theirs || ours.coloured != 0 {
                fails.push(format!("{backend:?} {scale}x, at rest: {ours:?} this way, {theirs:?} upstream's (the same and no mask expected)"));
            }
            let kept = shadow_masks_kept_bytes();
            if kept != 0 {
                fails.push(format!("{backend:?} {scale}x: shadows at rest keep {kept} bytes of masks (none expected)"));
            }
            let (ours, theirs) = sweep("the sweep", &mut fails);
            eprintln!(
                "{backend:?} {scale}x, a pointer sweep over 8 tiles (36 frames): shadow shapes blurred {} (upstream's way {}), coloured from a kept mask {}; per tile {:.1} (upstream's {:.1}); masks kept {} bytes",
                ours.blurred,
                theirs.blurred,
                ours.coloured,
                ours.blurred as f32 / 8.0,
                theirs.blurred as f32 / 8.0,
                shadow_masks_kept_bytes()
            );
            // Three geometries change their colour: the tiles' (one for all eight), the uneven shadow's and the two
            // outside-only shadows' (one size, so one mask).
            if ours.blurred != 3 {
                fails.push(format!("{backend:?} {scale}x: {} shadow shapes blurred during the sweep (3 expected: one for each geometry whose colour changes)", ours.blurred));
            }
            if theirs.blurred < 30 {
                fails.push(format!("{backend:?} {scale}x: upstream's way blurred {} shapes in the sweep: the row's fades did not happen", theirs.blurred));
            }
            // A second sweep finds every mask: nothing is blurred at all.
            let (ours, _) = sweep("the second sweep", &mut fails);
            if ours.blurred != 0 {
                fails.push(format!("{backend:?} {scale}x: {} shadow shapes blurred in the second sweep (0 expected: every mask is kept)", ours.blurred));
            }
            // The app's memory release: the masks go, and the next fade is still upstream's frame.
            release_kept_graphics();
            let kept = shadow_masks_kept_bytes();
            if kept != 0 {
                fails.push(format!("{backend:?} {scale}x: after the release {kept} bytes of masks are still kept"));
            }
            let _ = step(3, 3, "after the release", &mut fails);
            let _ = step(-1, 12, "after the release, at rest", &mut fails);
            release_kept_graphics();
            // Two shadows of one size and blur with different corners, fading together: each is drawn from its own
            // mask.
            let c = inst(gpu, (190, 66), scale, || Corners::new().expect("component")); // this way
            let d = inst(gpu, (190, 66), scale, || Corners::new().expect("component")); // upstream's
            let mut ours = Cost::default();
            for (k, lit) in [false, false, true, true, true, false, false, false].into_iter().enumerate() {
                c.ui.set_lit(lit);
                d.ui.set_lit(lit);
                clock.set(clock.get() + 16);
                let (pc, cost) = frame(gpu, &c, true);
                let (pd, _) = frame(gpu, &d, false);
                ours += cost;
                if let Some(diff) = differs(&pc, &pd, c.target.width()) {
                    fails.push(format!("{backend:?} {scale}x, two corner shapes of one size, frame {k}: frame differs from upstream's: {diff}"));
                }
            }
            if ours.coloured == 0 {
                fails.push(format!("{backend:?} {scale}x, two corner shapes of one size: no shadow was coloured from a kept mask ({ours:?})"));
            }
            release_kept_graphics();
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// A MASK IS ITS SCALE FACTOR'S. A shadow fades at 100 % (its mask is kept), then the window goes to 200 % with every
/// length halved, so the shadow is the same size in real pixels: the kept mask's geometry matches, but a rounded shape
/// is cut into straight pieces by the scale factor's settings, so the mask of 100 % is not the shape 200 % draws.
/// Every frame at 200 % is upstream's frame, byte for byte.
/// FALSIFIER (run and seen red): `ShadowMasks::begin_frame` keeping the masks at a new scale factor fails "at 200 %,
/// ... frame differs from upstream's".
#[test]
fn a_kept_mask_is_not_used_at_another_scale_factor() {
    if !hw_child::run_here(module_path!(), "a_kept_mask_is_not_used_at_another_scale_factor") {
        return;
    }
    use slint::platform::{WindowAdapter, WindowEvent};
    let clock = platform();
    let mut fails: Vec<String> = Vec::new();
    let gpus = backends();
    assert!(!gpus.is_empty(), "no graphics adapter: the row ran nothing");
    for (backend, gpu) in &gpus {
        let a = inst(gpu, (200, 160), 1.0, || Scaled::new().expect("component")); // this way
        let b = inst(gpu, (200, 160), 1.0, || Scaled::new().expect("component")); // upstream's
        let width = a.target.width();
        let lengths = |half: f32| {
            for w in [&a, &b] {
                w.ui.set_sx(20. * half);
                w.ui.set_sy(20. * half);
                w.ui.set_sw(160. * half);
                w.ui.set_sh(120. * half);
                w.ui.set_sr(32. * half);
                w.ui.set_sblur(2. * half);
            }
        };
        let step = |lit: bool, count: usize, name: &str, fails: &mut Vec<String>| -> Cost {
            a.ui.set_lit(lit);
            b.ui.set_lit(lit);
            let mut ours = Cost::default();
            for k in 0..count {
                clock.set(clock.get() + 16);
                let (pa, ca) = frame(gpu, &a, true);
                let (pb, _) = frame(gpu, &b, false);
                ours += ca;
                if let Some(d) = differs(&pa, &pb, width) {
                    fails.push(format!("{backend:?} {name}, frame {k}: frame differs from upstream's: {d}"));
                }
            }
            ours
        };
        lengths(1.0);
        let _ = step(false, 2, "at 100 %, at rest", &mut fails);
        let lit = step(true, 3, "at 100 %, lit", &mut fails);
        let _ = step(false, 10, "at 100 %, back", &mut fails);
        if lit.coloured == 0 || shadow_masks_kept_bytes() == 0 {
            fails.push(format!("{backend:?}: the fade at 100 % kept no mask ({lit:?}): the row proved nothing"));
        }
        // 200 %, every length halved: the same picture size, the same shadow in real pixels.
        for w in [&a, &b] {
            w.adapter.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
            w.adapter.window().dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(100., 80.) });
        }
        lengths(0.5);
        let rest = step(false, 2, "at 200 %, at rest", &mut fails);
        let _ = step(true, 3, "at 200 %, lit", &mut fails);
        let _ = step(false, 10, "at 200 %, back", &mut fails);
        eprintln!("{backend:?}: the same shadow in real pixels at 200 % after a fade at 100 %: first drawn with {} shapes blurred, {} coloured from a kept mask", rest.blurred, rest.coloured);
        if rest.coloured != 0 {
            fails.push(format!("{backend:?}: at 200 % the shadow was first drawn from a mask made at 100 % ({rest:?})"));
        }
        release_kept_graphics();
        drop((a, b));
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// A RELEASE WHILE A FRAME IS BEING DRAWN waits for that frame's flush. In the frame in which a shadow's colour first
/// changes, its mask is made, blurred and copied from by commands that are queued until the frame's flush, and the
/// keep is the mask's one holder. `release_kept_graphics` called between the item walk and the flush (a rendering
/// callback) must not delete it: the frame is the frame drawn with no release, and after it no mask is kept.
/// FALSIFIERS (each run and seen red): `release_kept_graphics` releasing at once while a frame is drawn (its
/// `DRAWING` test taken out) stops the row in the renderer's blur, or fails "the frame with a release in it differs";
/// a frame's end not doing the asked release (`Drawing::flushed` without its `release_now`) fails "after the frame N
/// bytes of masks are still kept".
#[test]
fn a_release_while_a_frame_is_drawn_leaves_the_frames_masks_alone() {
    if !hw_child::run_here(module_path!(), "a_release_while_a_frame_is_drawn_leaves_the_frames_masks_alone") {
        return;
    }
    let clock = platform();
    let mut fails: Vec<String> = Vec::new();
    let gpus = backends();
    assert!(!gpus.is_empty(), "no graphics adapter: the row ran nothing");
    for (backend, gpu) in &gpus {
        let a = inst(gpu, (396, 130), 1.0, || Tiles::new().expect("component")); // a release in its frame
        let b = inst(gpu, (396, 130), 1.0, || Tiles::new().expect("component")); // none
        let width = a.target.width();
        for _ in 0..2 {
            clock.set(clock.get() + 16);
            let _ = (a.frame(gpu), b.frame(gpu));
        }
        // The pointer comes onto the first tile: this frame makes the masks.
        a.ui.set_hot(0);
        b.ui.set_hot(0);
        clock.set(clock.get() + 16);
        let (blurred0, coloured0) = (shadows_blurred(), shadows_coloured());
        let without = b.frame(gpu);
        let made = (shadows_blurred() - blurred0, shadows_coloured() - coloured0);
        if made.1 == 0 || shadow_masks_kept_bytes() == 0 {
            fails.push(format!("{backend:?}: the frame made no mask ({made:?}): the row proved nothing"));
        }
        let asked = std::cell::Cell::new(false);
        let with = a.frame_with(gpu, &|_| {
            release_kept_graphics();
            asked.set(true);
        });
        if !asked.get() {
            fails.push(format!("{backend:?}: the frame never called in: the row proved nothing"));
        }
        if let Some(d) = differs(&with, &without, width) {
            fails.push(format!("{backend:?}: the frame with a release in it differs from the frame without: {d}"));
        }
        let kept = shadow_masks_kept_bytes();
        eprintln!("{backend:?}: a release asked for inside the frame that makes the masks: the frame is the same; {kept} bytes of masks kept after it");
        if kept != 0 {
            fails.push(format!("{backend:?}: after the frame {kept} bytes of masks are still kept (0 expected: the release is done after the flush)"));
        }
        // The fade goes on, the same in both windows.
        a.ui.set_hot(-1);
        b.ui.set_hot(-1);
        for k in 0..10 {
            clock.set(clock.get() + 16);
            if let Some(d) = differs(&a.frame(gpu), &b.frame(gpu), width) {
                fails.push(format!("{backend:?}: after the release, frame {k}: the two windows differ: {d}"));
            }
        }
        release_kept_graphics();
        drop((a, b));
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// The kept masks stay within their budget, the ones used longest ago go first, and a shadow whose mask would be
/// larger than a quarter of the budget keeps none; every frame is upstream's frame.
/// FALSIFIERS (each run and seen red): `ShadowMasks::insert` letting nothing go fails "N bytes of masks kept: over the
/// budget"; `insert` letting the newest kept go (`remove(len - 2)` for `remove(0)`) fails "a shadow lit late: N shapes
/// blurred"; `fits` answering yes to any size fails "the large shadow kept a mask".
#[test]
fn the_kept_masks_stay_within_their_budget_and_a_large_shadow_keeps_none() {
    if !hw_child::run_here(module_path!(), "the_kept_masks_stay_within_their_budget_and_a_large_shadow_keeps_none") {
        return;
    }
    let clock = platform();
    let mut fails: Vec<String> = Vec::new();
    let gpus = backends();
    assert!(!gpus.is_empty(), "no graphics adapter: the row ran nothing");
    for (backend, gpu) in &gpus {
        release_kept_graphics();
        let a = inst(gpu, (512, 512), 1.0, || Large::new().expect("component")); // this way
        let b = inst(gpu, (512, 512), 1.0, || Large::new().expect("component")); // upstream's
        // Ten frames (longer than a fade) after shadow `k` (8: the large one) is switched `on`: what they cost this way.
        let light = |k: usize, on: bool, name: &str, fails: &mut Vec<String>| -> Cost {
            for ui in [&a.ui, &b.ui] {
                match k {
                    0 => ui.set_l0(on),
                    1 => ui.set_l1(on),
                    2 => ui.set_l2(on),
                    3 => ui.set_l3(on),
                    4 => ui.set_l4(on),
                    5 => ui.set_l5(on),
                    6 => ui.set_l6(on),
                    7 => ui.set_l7(on),
                    _ => ui.set_big(on),
                }
            }
            let mut cost = Cost::default();
            for f in 0..10 {
                clock.set(clock.get() + 16);
                let (pa, ca) = frame(gpu, &a, true);
                let (pb, _) = frame(gpu, &b, false);
                cost += ca;
                if let Some(d) = differs(&pa, &pb, 512) {
                    fails.push(format!("{backend:?}, {name}, frame {f}: frame differs from upstream's: {d}"));
                }
                let kept = shadow_masks_kept_bytes();
                if kept > MASK_BYTES {
                    fails.push(format!("{backend:?}, {name}, frame {f}: {kept} bytes of masks kept: over the budget of {MASK_BYTES}"));
                }
            }
            cost
        };
        let _ = light(8, false, "at rest", &mut fails);
        // The large shadow changes its colour: every frame of its fade is upstream's way, and nothing is kept.
        let cost = light(8, true, "the large shadow lit", &mut fails);
        let kept = shadow_masks_kept_bytes();
        if kept != 0 || cost.coloured != 0 || cost.blurred < 5 {
            fails.push(format!("{backend:?}: the large shadow kept a mask ({kept} bytes kept, {} textures coloured from one, {} shapes blurred in its fade)", cost.coloured, cost.blurred));
        }
        // The eight, one after another: each keeps its mask, and the first ones go for the last.
        for k in 0..8 {
            let cost = light(k, true, "one after another", &mut fails);
            if cost.blurred != 1 {
                fails.push(format!("{backend:?}: shadow {k} lit: {} shapes blurred in its fade (1 expected)", cost.blurred));
            }
            let _ = light(k, false, "one after another, back", &mut fails);
        }
        let kept = shadow_masks_kept_bytes();
        eprintln!("{backend:?}: eight shadows of about 0.85 MiB each lit one after another: {kept} bytes of masks kept (budget {MASK_BYTES})");
        if kept < MASK_BYTES / 2 {
            fails.push(format!("{backend:?}: only {kept} bytes of masks kept after eight fades (more than half the budget expected)"));
        }
        let cost = light(6, true, "a shadow lit late, again", &mut fails);
        if cost.blurred != 0 {
            fails.push(format!("{backend:?}: a shadow lit late: {} shapes blurred when it is lit again (0 expected: its mask is kept)", cost.blurred));
        }
        let cost = light(0, true, "the shadow lit first, again", &mut fails);
        if cost.blurred == 0 {
            fails.push(format!("{backend:?}: the shadow lit first: nothing blurred when it is lit again (its mask was the first to go)"));
        }
        release_kept_graphics();
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
