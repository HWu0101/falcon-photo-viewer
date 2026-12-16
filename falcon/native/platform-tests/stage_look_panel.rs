//! A7 batch 2 (16 November 2026): THE BIG PANELS' BLOCKS MOVE WITH THEIR WORDS IN THE SAME FRAME (the architect's
//! ruling 6), in the real main window offscreen (`FALCON_LOOK_EDGE=1`, the extra check "blocks"). Settings on its glass
//! over a near-white picture, drawn by a hook that does what `glass_backdrop`'s does for a big panel (the 12 px frost,
//! the glass from it, the list's fade copied from it, the blocks from `BigGlass`, all in the panel's one marker); the
//! frames run as the app's do: the window's change handlers and animations (`update_timers_and_animations`), then a
//! wheel event over the list (as winit delivers one before the redraw), then `BeforeRendering` (the blocks read from
//! `BigGlass`), then the render.
//!
//! Each frame of three wheel notches and their glides: one block's glass edge (the row where the block's own glass
//! starts, beside its title) and its title's first row of letters (as Slint drew them) keep the same distance. A frame
//! of lag between them would move that distance by the frame's scroll step. The list's fade: its last row is the
//! panel's glass in every frame. Generated pictures only.

use super::*;
use falcon_gpu::glass::{self, GlassKit, GlassParams, GlassRenderer, GlassShape};
use falcon_gpu::panel_glass::{PanelBlocks, PanelGlass};
use falcon_ui::{BigGlass, GlassSlot};
use slint::Model;
use i_slint_renderer_femtovg::backdrop::{self, BackdropHook, BackdropRequest};

struct Run {
    gr: GlassRenderer,
    pg: PanelGlass,
    fade: falcon_gpu::list_fade::ListFade,
    fade_tex: wgpu::Texture,
    p: GlassParams,
    /// This frame: the panel's shape and tile, its blocks (with their slots) and its fade's rectangle (device px).
    shape: Option<(GlassShape, glass::ShapeLayout)>,
    blocks: Vec<(usize, [f32; 4])>,
    clip: [f32; 4],
    fade_r: Option<[i32; 4]>,
    /// B4 (19 November 2026): this frame's list TOP edge while it shows (device px), written in the same pass into band
    /// `band + 4` (the panel's band: `glass_backdrop::fade_band`; `top_fade_band`).
    top_r: Option<[i32; 4]>,
    band: u32,
    drawn: bool,
}

struct Hook(Rc<RefCell<Run>>);

impl Hook {
    fn moved(r: &Run, req: &BackdropRequest<'_>) -> Option<(GlassShape, glass::ShapeLayout, PanelBlocks)> {
        let (shape, lay) = r.shape?;
        let (dx, dy) = ((req.rect[0] - lay.canvas_org[0] as f32).round(), (req.rect[1] - lay.canvas_org[1] as f32).round());
        let s = GlassShape { x: shape.x + dx, y: shape.y + dy, ..shape };
        let b = PanelBlocks {
            rects: r.blocks.iter().map(|(_, b)| [b[0] + dx, b[1] + dy, b[2], b[3]]).collect(),
            clip: [r.clip[0] + dx, r.clip[1] + dy, r.clip[2] + dx, r.clip[3] + dy],
            radius: 0.0,
        };
        Some((s, lay, b))
    }
}

impl BackdropHook for Hook {
    fn reads(&mut self, req: &BackdropRequest<'_>) -> Option<[f32; 4]> {
        let r = self.0.borrow();
        let (s, _, b) = Self::moved(&r, req)?;
        let rr = PanelGlass::read_rect(&s, r.p.scale, falcon_gpu::panel_glass::PANEL_FROST, glass::bend_reach(&r.p), Some(&b), (req.target.width(), req.target.height())).ok()??;
        Some(rr.map(|v| v as f32))
    }

    fn encode(&mut self, req: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
        let mut r = self.0.borrow_mut();
        let (s, lay, b) = Self::moved(&r, req)?;
        let r = &mut *r;
        let frame = (req.target.width(), req.target.height());
        let rr = PanelGlass::read_rect(&s, r.p.scale, falcon_gpu::panel_glass::PANEL_FROST, glass::bend_reach(&r.p), Some(&b), frame).ok()??;
        let mut enc = req.device.create_command_encoder(&Default::default());
        let lay2 = {
            let f = r.pg.frost(req.queue, &mut enc, req.target, rr, &s, r.p.scale, falcon_gpu::panel_glass::PANEL_FROST, glass::bend_reach(&r.p)).expect("frost");
            let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
            r.gr.encode_backdrop_given(req.queue, &mut enc, &v, t0, sz, valid, &s, [lay.canvas[0], lay.canvas[1]], &r.p, None).expect("glass")
        };
        // As `glass_backdrop`'s hook: the bottom edge (into the lane's first band, as before) and, while it shows, the top
        // edge (into its panel's band + 4), in one pass.
        let strip = |f: Option<[i32; 4]>, dst: [u32; 2], top: bool| -> Option<falcon_gpu::list_fade::Strip> {
            let f = f?;
            let (cx, cy) = (lay2.canvas[0] as i32 + f[0] - lay2.canvas_org[0], lay2.canvas[1] as i32 + f[1] - lay2.canvas_org[1]);
            (cx >= 0 && cy >= 0).then_some(falcon_gpu::list_fade::Strip { src: [cx as u32, cy as u32, f[2] as u32, f[3] as u32], dst, top })
        };
        let strips: Vec<falcon_gpu::list_fade::Strip> = strip(r.fade_r, [0, 0], false).into_iter().chain(strip(r.top_r, [0, (r.band + 4) * 256], true)).collect();
        if !strips.is_empty() {
            let canvas = r.gr.canvas_texture().clone();
            r.fade.encode_strips(req.queue, &mut enc, &canvas, &r.fade_tex, &strips).expect("fade");
        }
        let canvas = r.gr.canvas_texture().clone();
        r.pg.blocks(req.queue, &mut enc, &canvas, lay2.canvas, lay2.canvas_org, &s, &b, r.p.scale).expect("blocks");
        r.drawn = true;
        Some(enc.finish())
    }
}

fn luma(px: &[u8], w: u32, x: u32, y: u32) -> f64 {
    let i = ((y * w + x) * 4) as usize;
    0.2126 * f64::from(px[i]) + 0.7152 * f64::from(px[i + 1]) + 0.0722 * f64::from(px[i + 2])
}

fn settings_glass(gpu: &Gpu, scale: f32, phys: (u32, u32)) -> (Rig, Rc<RefCell<Run>>) {
    let r = rig(gpu, scale, phys);
    let bg = r.ui.global::<BigGlass>();
    bg.set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::GlassRect::default(); 216])));
    let copy: Vec<falcon_ui::CopyPrefRow> = (0..3).map(|i| falcon_ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
    r.ui.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
    let bright = super::stage_look_c2::near_white();
    r.ui.set_photo(bright.clone());
    r.ui.set_region_photo(bright);
    r.ui.set_zoom(1.6);
    r.ui.set_stage_under_on(false);
    r.ui.set_glass_on(true);
    r.ui.set_glass_big(true);
    r.ui.set_glass_under(2);
    r.ui.set_settings_open(true);
    let kit = GlassKit::new(&gpu.device);
    let mut gr = GlassRenderer::with_kit(kit, 1024, 2048).expect("glass");
    gr.set_atlas_size(1024, 2048);
    let mut pg = PanelGlass::new(&gpu.device);
    pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let fade_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("panel-proof-fade"),
        size: wgpu::Extent3d { width: 2048, height: 2048, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    glass_registry::set_canvas(&r.ui, Image::try_from(gr.canvas_texture().clone()).expect("canvas"));
    r.ui.set_glass_canvas_fade(Image::try_from(fade_tex.clone()).expect("fade"));
    let p = GlassParams {
        scale,
        depth: 11.0,
        strength: glass::Strength::Gentle,
        frost: glass::Frost::None,
        tint: glass::Tint::Glass,
        contrast: glass::PANEL_RATIO as f32,
        transmission: glass::PANEL_TRANSMISSION,
        ceiling: glass::E_BRIGHT_3,
        ..Default::default()
    };
    let canvas = gr.canvas_texture().clone();
    let run = Rc::new(RefCell::new(Run {
        gr,
        pg,
        fade: falcon_gpu::list_fade::ListFade::new(&gpu.device),
        fade_tex,
        p,
        shape: None,
        blocks: vec![],
        clip: [0.0; 4],
        fade_r: None,
        top_r: None,
        band: 0,
        drawn: false,
    }));
    backdrop::set_backdrop_hook(vec![canvas], Box::new(Hook(run.clone())));
    (r, run)
}

impl Run {
    // BeforeRendering: the panel's tile and slot (as `set_d_slots`), its blocks (as `big_blocks`) and its fade.
    fn before(&mut self, r: &Rig) {
        let s = self.p.scale;
        let g = glass_registry::report(&r.ui, glass_registry::GlassId::Settings).rect;
        let radius = r.ui.global::<Theme>().get_radius();
        let shape = GlassShape { x: g.x * s, y: g.y * s, w: g.w * s, h: g.h * s, radius: radius * s };
        let lay = glass::place(&shape, s, [0.0, 0.0], [0, 0], 0);
        glass_registry::set_slot(&r.ui, glass_registry::GlassId::Settings, GlassSlot {
            on: true,
            fx: g.x,
            fy: g.y,
            fw: g.w,
            fh: g.h,
            clip_x: lay.canvas[0] as i32,
            clip_y: lay.canvas[1] as i32,
            clip_w: lay.canvas[2] as i32,
            clip_h: lay.canvas[3] as i32,
            x: lay.canvas_org[0] as f32 / s,
            y: lay.canvas_org[1] as f32 / s,
            w: lay.canvas[2] as f32 / s,
            h: lay.canvas[3] as f32 / s,
            gen: 0,
        });
        let bg = r.ui.global::<BigGlass>();
        bg.set_set(true);
        let m = bg.get_blocks();
        let v = bg.get_set_view();
        let fr = r.ui.get_glass_geo_setfade();
        self.shape = Some((shape, lay));
        self.blocks = (0..64usize).filter_map(|i| m.row_data(i).filter(|b| b.w > 0.0).map(|b| (i, [b.x * s, b.y * s, b.w * s, b.h * s]))).collect();
        self.clip = [v.x * s, v.y * s, (v.x + v.w) * s, (v.y + v.h) * s];
        self.fade_r = (fr.w > 0.0).then(|| [(fr.x * s).round() as i32, (fr.y * s).round() as i32, (fr.w * s).round() as i32, (fr.h * s).round() as i32]);
        let tr = r.ui.get_glass_geo_settopfade();
        self.top_r = (tr.w > 0.0).then(|| [(tr.x * s).round() as i32, (tr.y * s).round() as i32, (tr.w * s).round() as i32, (tr.h * s).round() as i32]);
        self.drawn = false;
    }
}


/// The generated photo contains a rotated, clipped concave icon. It goes through this run's femtovg
/// renderer before the real window samples it, so both its stencil and the rotated scissor are exercised.
fn rotated_photo(gpu: &Gpu) -> Image {
    use i_slint_renderer_femtovg::femtovg as fv;
    let size = 192;
    let r = fv::renderer::WGPURenderer::new(gpu.device.clone(), gpu.queue.clone());
    let mut c = fv::Canvas::new(r).unwrap();
    c.set_size(size, size, 1.0);
    c.clear_rect(0, 0, size, size, fv::Color::rgb(52, 82, 113));
    c.translate(96.0, 96.0);
    c.rotate(0.37);
    c.scissor(-49.5, -40.25, 86.0, 76.0);
    let mut arrow = fv::Path::new();
    arrow.move_to(-73.0, -14.0);
    for (x, y) in [(8., -14.), (8., -49.), (72., 0.), (8., 49.), (8., 14.), (-73., 14.)] {
        arrow.line_to(x, y);
    }
    arrow.close();
    c.fill_path(&arrow, &fv::Paint::color(fv::Color::rgb(235, 191, 78)));
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scissor-row-rotated-icon"),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        dimension: wgpu::TextureDimension::D2, mip_level_count: 1, sample_count: 1,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    gpu.queue.submit(c.flush_to_output(&tex));
    Image::try_from(tex).unwrap()
}

#[derive(Default)]
struct ClipCounts {
    pixels: u64,
    rrects: u32,
}

struct ClipSource(Rc<RefCell<ClipCounts>>);

impl backdrop::PassTimestamps for ClipSource {
    fn flush(&mut self) {}
    fn pass(&mut self) -> Option<(wgpu::QuerySet, u32, u32)> { None }
    fn pass_ended(&mut self, info: &backdrop::PassInfo) {
        let mut counts = self.0.borrow_mut();
        counts.pixels += info.pixels;
        counts.rrects += info.kinds[backdrop::PASS_KINDS.iter().position(|k| *k == "rrect").unwrap()];
    }
}

// Same Settings glass, frost, list fade, texts and rounded layers as the scrolling fixture above. Fresh
// window and layer caches for each mode. Advance the same clock by the same steps in both runs.
pub(super) fn clipped_window(gpu: &Gpu, scale: f32, on: bool) -> ([Vec<u8>; 2], u64) {
    use i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer;
    WGPURenderer::set_hardware_scissor(on);
    let phys = ((1440.0 * scale) as u32, (900.0 * scale) as u32);
    let (r, run) = settings_glass(gpu, scale, phys);
    r.ui.set_photo(rotated_photo(gpu));
    r.ui.set_grid_open(true);
    r.ui.set_grid_vp_y(-113.5);
    assert!(r.ui.get_win_corner_erase());
    let theme = r.ui.global::<Theme>();
    let base = theme.get_base();
    let color = [base.red(), base.green(), base.blue(), base.alpha()];
    let radius = theme.get_radius_window() * scale;
    let stats = Rc::new(RefCell::new(ClipCounts::default()));
    let frame = |dt: Duration, under| {
        CLOCK.with(|c| c.set(c.get() + dt));
        slint::platform::update_timers_and_animations();
        run.borrow_mut().before(&r);
        backdrop::set_window_corner_erase(Some((radius, under)));
        *stats.borrow_mut() = ClipCounts::default();
        r.adapter.renderer.render_to_texture(&r.target).expect("Settings on its glass");
    };
    // Settle the open animation and the rows that publish their positions.
    for _ in 0..4 { frame(Duration::from_secs(1), color); }
    // The window registers its canvas when the renderer draws its first frame.
    backdrop::pass_timestamp_target(r.ui.window(), &gpu.device).unwrap().set(Some(Box::new(ClipSource(stats.clone()))));
    assert!(run.borrow().drawn, "the settled Settings glass hook must draw");
    let still = read_rgba(gpu, &r.target);
    let view = r.ui.global::<BigGlass>().get_set_view();
    r.adapter.window.dispatch_event(WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(view.x + 100., view.y + 200.), delta_x: 0., delta_y: -61.5,
    });
    frame(Duration::from_millis(32), color);
    frame(Duration::from_millis(32), color);
    assert!(run.borrow().drawn, "the scrolled Settings glass hook must draw");
    let scrolled = read_rgba(gpu, &r.target);
    assert!(scrolled != still, "the clipped list moves");
    // Freeze time. Only the four DestinationOver quads change between these two renders.
    frame(Duration::ZERO, [0; 4]);
    let without = std::mem::take(&mut *stats.borrow_mut());
    frame(Duration::ZERO, color);
    let with = stats.borrow();
    assert_eq!(with.rrects - without.rrects, 4);
    let pixels = with.pixels - without.pixels;
    let side = radius.ceil() as u64 + 2; // the corner square plus the shader's soft edge rounded out
    let expected = if on { 4 * side * side } else { 4 * u64::from(phys.0) * u64::from(phys.1) };
    assert_eq!(pixels, expected, "{scale}, hardware {on}: four corner backgrounds");
    backdrop::clear_backdrop_hook();
    backdrop::set_window_corner_erase(None);
    ([still, scrolled], pixels)
}

pub fn check_scissors(gpu: &Gpu) {
    for scale in [1.0, 1.25, 1.5, 1.75] {
        let (reference, whole) = clipped_window(gpu, scale, false);
        let (clipped, corners) = clipped_window(gpu, scale, true);
        for (state, (a, b)) in ["still", "scrolled"].into_iter().zip(reference.iter().zip(&clipped)) {
            assert_eq!(a.iter().zip(b).position(|(u, v)| u != v), None, "{scale}, {state}: first differing RGBA byte");
        }
        println!("SCISSOR {scale}: two real Settings glass frames equal, four corner boxes {whole} -> {corners} pixels");
    }
}

pub fn run(gpu: &Gpu) -> Vec<String> {
    let mut failures = vec![];
    let (s, phys) = (1.5f32, (1800u32, 1200u32));
    let (r, run) = settings_glass(gpu, s, phys);
    let frame = |r: &Rig, wheel: Option<f32>| -> Vec<u8> {
        CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
        slint::platform::update_timers_and_animations();
        if let Some(dy) = wheel {
            let v = r.ui.global::<BigGlass>().get_set_view();
            r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(v.x + 100.0, v.y + 200.0), delta_x: 0.0, delta_y: dy });
        }
        run.borrow_mut().before(r);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        read_rgba(gpu, &r.target)
    };
    // Settle (the panel's open, every block made and pushed).
    for _ in 0..40 {
        let _ = frame(&r, None);
    }
    CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
    for _ in 0..4 {
        let _ = frame(&r, None);
    }
    if !run.borrow().drawn {
        failures.push("blocks: the panel's glass was never drawn".into());
        return failures;
    }
    // The block followed: a titled card at least 300 px under the view's top (it stays in view for three notches).
    let (view_top, slot) = {
        let st = run.borrow();
        let top = st.clip[1];
        let pick = st.blocks.iter().find(|(_, b)| b[1] >= top + 300.0 * s && b[3] >= 80.0 * s).map(|(i, _)| *i);
        (top, pick)
    };
    let Some(slot) = slot else {
        failures.push("blocks: no card to follow".into());
        return failures;
    };
    let _ = view_top;
    let w = phys.0;
    let measure = |px: &[u8], b: [f32; 4]| -> Option<(f64, f64)> {
        let (x0, y0) = (b[0].round() as u32, b[1].round() as i64);
        // The glass's top edge, at 60 % across the card's title row (no words there): the first row from 5 px above (in
        // the 8 px gap over the card) whose brightness leaves the panel's glass there by more than 4 levels.
        let xc = (b[0] + b[2] * 0.6) as u32;
        let from = (y0 - (5.0 * s) as i64).max(0);
        let above = luma(px, w, xc, from as u32);
        let yg = (from..y0 + (30.0 * s) as i64).find(|&y| (luma(px, w, xc, y as u32) - above).abs() > 4.0)?;
        // The title's first row of letters: the first row under the edge with a pixel brighter than 225 in the title's
        // columns.
        let yt = (yg + 1..yg + (60.0 * s) as i64).find(|&y| (x0 + (12.0 * s) as u32..x0 + (120.0 * s) as u32).any(|x| luma(px, w, x, y as u32) > 225.0))?;
        Some((yg as f64, yt as f64))
    };
    let mut seen = vec![];
    let mut base: Option<f64> = None;
    let (mut worst, mut frames, mut fade_worst) = (0.0f64, 0usize, 0.0f64);
    for notch in 0..3 {
        for k in 0..7 {
            let px = frame(&r, (k == 0).then_some(-40.0));
            let st = run.borrow();
            let Some(&(_, b)) = st.blocks.iter().find(|(i, _)| *i == slot) else {
                failures.push(format!("blocks: notch {notch} frame {k}: the card left the list"));
                break;
            };
            match measure(&px, b) {
                Some((yg, yt)) => {
                    let d = yt - yg;
                    let d0 = *base.get_or_insert(d);
                    worst = worst.max((d - d0).abs());
                    frames += 1;
                    seen.push((notch, k, b[1], yg, yt));
                }
                None => failures.push(format!("blocks: notch {notch} frame {k}: the card's edge or title not found at {b:?}")),
            }
            // The fade's last row is the panel's own glass as copied in this frame (before the blocks: the list and its
            // blocks fade into the panel's glass): the frame there as the fade's texture holds it (its alpha a step under 1).
            if let Some(f) = st.fade_r {
                let y = (f[1] + f[3] - 1) as u32;
                let ft = sle::read_tex(&gpu.device, &gpu.queue, &st.fade_tex);
                for x in (f[0] as u32 + 4..(f[0] + f[2]) as u32 - 4).step_by(9) {
                    let i = (((f[3] - 1) as u32 * ft.0 + (x - f[0] as u32)) * 4) as usize;
                    let want = 0.2126 * f64::from(ft.2[i]) + 0.7152 * f64::from(ft.2[i + 1]) + 0.0722 * f64::from(ft.2[i + 2]);
                    fade_worst = fade_worst.max((luma(&px, w, x, y) - want).abs());
                }
            }
        }
    }
    let moved: f32 = seen.first().zip(seen.last()).map_or(0.0, |(a, b)| a.2 - b.2);
    println!(
        "BLOCKS-SAME-FRAME: slot {slot}, {frames} frames over three notches (the card moved {:.1} device px): its glass edge to its title's letters varies by {worst:.1} px at most; the fade's last row against the panel's glass {fade_worst:.1} levels",
        moved
    );
    for (n, k, by, yg, yt) in &seen {
        println!("  notch {n} frame {k}: card y {by:.1}, glass edge {yg}, letters {yt}");
    }
    if f64::from(moved) < 30.0 * f64::from(s) {
        failures.push(format!("blocks: the list did not scroll ({moved:.1} px)"));
    }
    if worst > 1.5 {
        failures.push(format!("blocks: the card's glass and its words part by {worst:.1} px in a frame"));
    }
    if fade_worst > 4.0 {
        failures.push(format!("blocks: the fade's last row is {fade_worst:.1} levels from the panel's glass"));
    }
    backdrop::clear_backdrop_hook();
    r.ui.hide().ok();
    failures
}

use super::stage_look_edge as sle;

// ── A10 step 8, the owner's pick A (17 November 2026): THE LIST FADE AND THE LIST'S EDGE COLUMNS. ─────────────────────
/// One Settings window on its glass over the near-white picture for [`fade_edge`], drawn as [`run`] draws its own (the
/// same hook: the frost, the glass, the fade copied from it, then the blocks).
fn fade_rig(gpu: &Gpu, scale: f32, phys: (u32, u32)) -> (Rig, Rc<RefCell<Run>>) {
    let r = rig(gpu, scale, phys);
    let bg = r.ui.global::<BigGlass>();
    bg.set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::GlassRect::default(); 216])));
    let copy: Vec<falcon_ui::CopyPrefRow> = (0..3).map(|i| falcon_ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
    r.ui.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
    let bright = super::stage_look_c2::near_white();
    r.ui.set_photo(bright.clone());
    r.ui.set_region_photo(bright);
    r.ui.set_zoom(1.6);
    r.ui.set_stage_under_on(false);
    r.ui.set_glass_on(true);
    r.ui.set_glass_big(true);
    r.ui.set_glass_under(2);
    r.ui.set_settings_open(true);
    let kit = GlassKit::new(&gpu.device);
    let mut gr = GlassRenderer::with_kit(kit, 2048, 4096).expect("glass");
    gr.set_atlas_size(2048, 4096);
    let mut pg = PanelGlass::new(&gpu.device);
    pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let fade_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fade-edge-fade"),
        size: wgpu::Extent3d { width: 2048, height: 2048, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    glass_registry::set_canvas(&r.ui, Image::try_from(gr.canvas_texture().clone()).expect("canvas"));
    r.ui.set_glass_canvas_fade(Image::try_from(fade_tex.clone()).expect("fade"));
    let p = GlassParams {
        scale,
        depth: 11.0,
        strength: glass::Strength::Gentle,
        frost: glass::Frost::None,
        tint: glass::Tint::Glass,
        contrast: glass::PANEL_RATIO as f32,
        transmission: glass::PANEL_TRANSMISSION,
        ceiling: glass::E_BRIGHT_3,
        ..Default::default()
    };
    let canvas = gr.canvas_texture().clone();
    let run = Rc::new(RefCell::new(Run {
        gr,
        pg,
        fade: falcon_gpu::list_fade::ListFade::new(&gpu.device),
        fade_tex,
        p,
        shape: None,
        blocks: vec![],
        clip: [0.0; 4],
        fade_r: None,
        top_r: None,
        band: 0,
        drawn: false,
    }));
    backdrop::set_backdrop_hook(vec![canvas], Box::new(Hook(run.clone())));
    (r, run)
}

/// One frame of a [`fade_rig`] window, as [`run`]'s: the animations, a wheel notch when asked, the panel's tile, blocks
/// and fade as the window pushed them (without `blocks`: no block is drawn, the panel's glass alone), the render.
fn fade_frame(gpu: &Gpu, r: &Rig, run: &Rc<RefCell<Run>>, s: f32, wheel: Option<f32>, blocks: bool) -> Vec<u8> {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
    if let Some(dy) = wheel {
        let v = r.ui.global::<BigGlass>().get_set_view();
        r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(v.x + 100.0, v.y + 200.0), delta_x: 0.0, delta_y: dy });
    }
    {
        let g = glass_registry::report(&r.ui, glass_registry::GlassId::Settings).rect;
        let radius = r.ui.global::<Theme>().get_radius();
        let shape = GlassShape { x: g.x * s, y: g.y * s, w: g.w * s, h: g.h * s, radius: radius * s };
        let lay = glass::place(&shape, s, [0.0, 0.0], [0, 0], 0);
        glass_registry::set_slot(&r.ui, glass_registry::GlassId::Settings, GlassSlot {
            on: true,
            fx: g.x,
            fy: g.y,
            fw: g.w,
            fh: g.h,
            clip_x: lay.canvas[0] as i32,
            clip_y: lay.canvas[1] as i32,
            clip_w: lay.canvas[2] as i32,
            clip_h: lay.canvas[3] as i32,
            x: lay.canvas_org[0] as f32 / s,
            y: lay.canvas_org[1] as f32 / s,
            w: lay.canvas[2] as f32 / s,
            h: lay.canvas[3] as f32 / s,
            gen: 0,
        });
        let bg = r.ui.global::<BigGlass>();
        bg.set_set(true);
        let m = bg.get_blocks();
        let v = bg.get_set_view();
        let fr = r.ui.get_glass_geo_setfade();
        let mut st = run.borrow_mut();
        st.shape = Some((shape, lay));
        st.blocks = (0..64usize).filter_map(|i| m.row_data(i).filter(|b| b.w > 0.0).map(|b| (i, [b.x * s, b.y * s, b.w * s, b.h * s]))).collect();
        if !blocks {
            st.blocks.clear();
        }
        st.clip = [v.x * s, v.y * s, (v.x + v.w) * s, (v.y + v.h) * s];
        // As `Backdrop::set_fades` takes the rectangle the window pushed to real pixels.
        st.fade_r = (fr.w > 0.0).then(|| [(fr.x * s).round() as i32, (fr.y * s).round() as i32, (fr.w * s).round() as i32, (fr.h * s).round() as i32]);
        let tr = r.ui.get_glass_geo_settopfade();
        st.top_r = (tr.w > 0.0).then(|| [(tr.x * s).round() as i32, (tr.y * s).round() as i32, (tr.w * s).round() as i32, (tr.h * s).round() as i32]);
        st.drawn = false;
    }
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    read_rgba(gpu, &r.target)
}

/// What [`fade_measure`] read in one window: how much of a block each column still shows, in levels of 255 (the frame
/// with the blocks less the same frame drawn without them), for the column holding the list's left edge, the next one
/// inside, the column holding its right edge and the one before it.
struct FadeRead {
    /// The list's left edge and right edge in real pixels (a block's, which spans the list).
    edges: [f32; 2],
    /// Three rows above the fade: the block at full strength.
    above: [f64; 4],
    /// The fade's last row: a column the fade covers shows the panel's glass alone there (0).
    last: [f64; 4],
    /// The largest over the fade's last 20 real rows.
    low20: [f64; 4],
    /// The list's bottom edge in real pixels, and the block left in the row holding it and in the row above, 10
    /// columns inside the list.
    bottom: (f32, [f64; 2]),
}

/// Settings scrolled until one block passes under the whole fade (the list going on below); that frame, and the same
/// frame without the blocks. The frame is written to `out` with the places a sheet needs (its width and height, the
/// two edge columns, the fade's first row and the row after its last).
fn fade_measure(gpu: &Gpu, scale: f32, out: &std::path::Path) -> Option<FadeRead> {
    let phys = ((1200.0 * scale).round() as u32, (800.0 * scale).round() as u32);
    let (r, run) = fade_rig(gpu, scale, phys);
    for _ in 0..40 {
        let _ = fade_frame(gpu, &r, &run, scale, None, true);
    }
    CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
    for _ in 0..4 {
        let _ = fade_frame(gpu, &r, &run, scale, None, true);
    }
    let mut found = None;
    for _ in 0..60 {
        {
            let st = run.borrow();
            if let Some(f) = st.fade_r {
                let (top, bottom) = (f[1] as f32, (f[1] + f[3]) as f32);
                if let Some(b) = st.blocks.iter().map(|(_, b)| *b).find(|b| b[1] < top - 8.0 * scale && b[1] + b[3] > bottom + 8.0 * scale) {
                    found = Some((f, b, st.clip[3]));
                    break;
                }
            }
        }
        let _ = fade_frame(gpu, &r, &run, scale, Some(-40.0), true);
        for _ in 0..10 {
            let _ = fade_frame(gpu, &r, &run, scale, None, true);
        }
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(1)));
        for _ in 0..3 {
            let _ = fade_frame(gpu, &r, &run, scale, None, true);
        }
    }
    let px = fade_frame(gpu, &r, &run, scale, None, true);
    let bare = fade_frame(gpu, &r, &run, scale, None, false);
    backdrop::clear_backdrop_hook();
    r.ui.hide().ok();
    let (f, b, list_bottom) = found?;
    let w = phys.0;
    // The columns holding the list's left and right edges (a part of each when the edge lies inside a pixel).
    let (kl, kr) = (b[0].floor() as u32, (b[0] + b[2]).ceil() as u32 - 1);
    let cols = [kl, kl + 1, kr, kr - 1];
    let (y0, y1) = (f[1] as u32, (f[1] + f[3]) as u32);
    let at = |y: u32| -> [f64; 4] { std::array::from_fn(|i| luma(&px, w, cols[i], y) - luma(&bare, w, cols[i], y)) };
    let mut low20 = [0.0f64; 4];
    for y in y1 - 20..y1 {
        let d = at(y);
        for i in 0..4 {
            if d[i].abs() > low20[i].abs() {
                low20[i] = d[i];
            }
        }
    }
    let pct = (scale * 100.0).round() as u32;
    std::fs::write(out.join(format!("fade-{pct}.rgba")), &px).expect("the frame");
    std::fs::write(out.join(format!("fade-{pct}.txt")), format!("{} {} {kl} {kr} {y0} {y1}\n", phys.0, phys.1)).expect("the places");
    // The row holding the list's bottom edge (a part of it when the edge lies inside a pixel).
    let yb = list_bottom.ceil() as u32 - 1;
    let under = |y: u32| luma(&px, w, kl + 10, y) - luma(&bare, w, kl + 10, y);
    Some(FadeRead { edges: [b[0], b[0] + b[2]], above: at(y0 - 3), last: at(y1 - 1), low20, bottom: (list_bottom, [under(yb), under(yb - 1)]) })
}

/// `FALCON_LOOK_FADE_EDGE=<folder>` (it draws nothing else): A BIG PANEL'S LIST FADE COVERS THE LIST'S EDGE COLUMNS
/// AND ITS LAST ROW. The fade's strip (`ListFadeGlass`, panels.slint) lies on every real column the list touches,
/// floor(list-x * scale) .. ceil((list-x + list-w) * scale), down to the last real row it touches, ceil(list-bottom *
/// scale), while a block under it is drawn from its exact rectangle; so a block's edge in a column or row the list
/// only partly covers is faded too.
///
/// At 100, 125, 150, 175 and 200 %: Settings on its glass over the near-white picture (the panel is docked, so the
/// list's place does not depend on the window's width), a block scrolled under the whole fade. How much of the block
/// four columns still show (the frame less the same frame drawn without the blocks): the column holding the list's
/// left edge, the next one inside, the column holding its right edge and the one before it; 3 rows above the fade (the
/// block at full strength), on the fade's last row (a faded column shows no block there) and the largest over its
/// last 20 rows; and, 10 columns inside the list, in the row holding the list's bottom edge and in the row above it.
/// An edge column must show under 1.5 levels of the block on the fade's last row, and so must the row holding the
/// list's bottom edge; 17 November 2026: 0.0 everywhere.
/// FALSIFIER (run): `ListFadeGlass`'s strip back on the rounded place (`col0` = round(list-x * scale), `strip-cols` =
/// round(list-w * scale), `strip-rows` = round(fade-h * scale), `geo` the list's own rectangle): the left edge column
/// keeps 10.2 levels at 125 % and 19.4 at 150 %, the right one 5.2 at 175 %, the list's last row 3.0 at 125 %.
pub fn fade_edge(gpu: &Gpu, out: &std::path::Path) -> Vec<String> {
    std::fs::create_dir_all(out).expect("FALCON_LOOK_FADE_EDGE");
    let mut failures = vec![];
    for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        let pct = (scale * 100.0).round() as u32;
        let Some(m) = fade_measure(gpu, scale, out) else {
            failures.push(format!("fade edge {pct} %: no block came under the whole fade"));
            continue;
        };
        let row = |v: [f64; 4]| format!("{:+.1} {:+.1} {:+.1} {:+.1}", v[0], v[1], v[2], v[3]);
        println!(
            "FADE-EDGE {pct} %: the list's edges at {:.2} and {:.2}; the block left in [left edge column, next, right edge column, the one before]: above the fade {} | the fade's last row {} | its last 20 rows {} || the list's bottom at {:.2}; the block left in the row holding it {:+.1}, in the row above {:+.1}",
            m.edges[0],
            m.edges[1],
            row(m.above),
            row(m.last),
            row(m.low20),
            m.bottom.0,
            m.bottom.1[0],
            m.bottom.1[1]
        );
        if m.last[0].abs() > 1.5 || m.last[2].abs() > 1.5 || m.bottom.1[0].abs() > 1.5 {
            failures.push(format!(
                "fade edge {pct} %: an edge column keeps the block on the fade's last row ({}), or the list's last row does ({:+.1})",
                row(m.last),
                m.bottom.1[0]
            ));
        }
    }
    failures
}


// ── THE FIX OF THE LONE ROWS' BLOCKS (16 November 2026; the owner, on the second test build: "you missed out a lot of
// places in settings where K2b material should be applied"). ───────────────────────────────────────────────────────
/// The big panel a walk draws.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pan {
    Set,
    Sel,
    Ev,
}

/// EVERY BLOCK THAT GIVES UP ITS FILL ON A BIG PANEL'S GLASS GETS ITS GLASS, in the real main window drawn offscreen by
/// the patched renderer with the panels' own passes (`PanelGlass`: the 12 px frost, the glass, the blocks from the slots
/// the window pushed, as `glass_trial::big_blocks` reads them). Settings is walked from its top to its bottom a wheel
/// notch at a time with every card shown (the Custom card, the colour route, Windows' file associations and then the
/// Mac's, Advanced and Legacy open, seven copy-list rows, one of them dragged once); the Review panel's card and the
/// notifications' rows likewise. In every settled frame each block in view, FOUND BY ITS ELEMENT (`ElementHandle`: a
/// `SettingsGroup`, a switch row outside any card, a copy-list row, the Review panel's card, a notification row; not by
/// the rectangle it pushed), must (1) have a slot holding exactly its rectangle, (2) be among the rectangles the blocks'
/// pass drew that frame (`PanelGlass::drawn`), and (3) show the block's glass: over the near-white picture its inside,
/// 5 px in from its left edge, differs from the panel's glass 5 px outside it by more than 4 levels. Every one of
/// Settings' 46 slots (0 to 45) must be met at least once over the walk.
/// FALSIFIER (run): `ToggleRow` pushing its own `absolute-position` again (the defect): "a block at ... has no slot".
pub fn walk(gpu: &Gpu) -> Vec<String> {
    let mut failures = vec![];
    for pan in [Pan::Set, Pan::Sel, Pan::Ev] {
        failures.extend(walk_one(gpu, pan));
    }
    // A8 (S1): every dialog of the brief's list, each a big panel (the architect's ruling 2 for A8: a rectangle made by
    // a test proves nothing; each block is found by its element).
    for d in ["cf", "rot", "exp-list", "exp-editor", "wel", "asc", "upd", "font", "pdel", "ddel", "abt"] {
        failures.extend(walk_dialog(gpu, d));
    }
    // The two delete dialogs on their glass at 100 % as well: their card, buttons and glass picture on a whole scale
    // beside the fractional one (the clean-up's step 1.4 (c) moves them onto the shared dialog shell).
    for d in ["pdel", "ddel"] {
        failures.extend(walk_dialog_at(gpu, d, 1.0));
    }
    failures
}

fn walk_one(gpu: &Gpu, pan: Pan) -> Vec<String> {
    use i_slint_backend_testing::ElementHandle as E;
    let mut failures = vec![];
    let (scale, phys) = (1.5f32, (1800u32, 1500u32));
    let s = scale;
    let r = rig(gpu, scale, phys);
    let bg = r.ui.global::<BigGlass>();
    bg.set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::GlassRect::default(); 216])));
    let copy: Vec<falcon_ui::CopyPrefRow> = (0..7).map(|i| falcon_ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
    r.ui.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
    let notifs: Vec<falcon_ui::NotifRow> = (0..4).map(|i| falcon_ui::NotifRow { text: format!("Row {i}").into(), when: "just now".into(), seq: -1, jump_to: -1, ..Default::default() }).collect();
    r.ui.set_notif_model(slint::ModelRc::new(slint::VecModel::from(notifs)));
    let bright = super::stage_look_c2::near_white();
    r.ui.set_photo(bright.clone());
    r.ui.set_region_photo(bright);
    r.ui.set_zoom(4.0); // the near-white picture over the whole window
    r.ui.set_stage_under_on(false);
    r.ui.set_glass_on(true);
    r.ui.set_glass_big(true);
    r.ui.set_glass_under(2);
    r.ui.set_mode(3);
    r.ui.set_cmyk_route_visible(true);
    r.ui.set_file_assoc_visible(true);
    r.ui.set_dev_glass_open(true); // the fold "Customize new glass UI": its card (block 36) and its five entries only while open
    r.ui.set_dev_advanced_open(true);
    r.ui.set_dev_legacy_open(true);
    match pan {
        Pan::Set => r.ui.set_settings_open(true),
        Pan::Sel => r.ui.set_sel_open(true),
        Pan::Ev => r.ui.set_notif_open(true),
    }
    let kit = GlassKit::new(&gpu.device);
    let mut gr = GlassRenderer::with_kit(kit, 1024, 2048).expect("glass");
    gr.set_atlas_size(1024, 2048);
    let mut pg = PanelGlass::new(&gpu.device);
    pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let fade_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("panel-walk-fade"),
        size: wgpu::Extent3d { width: 2048, height: 2048, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    glass_registry::set_canvas(&r.ui, Image::try_from(gr.canvas_texture().clone()).expect("canvas"));
    r.ui.set_glass_canvas_fade(Image::try_from(fade_tex.clone()).expect("fade"));
    let p = GlassParams {
        scale,
        depth: 11.0,
        strength: glass::Strength::Gentle,
        frost: glass::Frost::None,
        tint: glass::Tint::Glass,
        contrast: glass::PANEL_RATIO as f32,
        transmission: glass::PANEL_TRANSMISSION,
        ceiling: glass::E_BRIGHT_3,
        ..Default::default()
    };
    let canvas = gr.canvas_texture().clone();
    let run = Rc::new(RefCell::new(Run { gr, pg, fade: falcon_gpu::list_fade::ListFade::new(&gpu.device), fade_tex, p, shape: None, blocks: vec![], clip: [0.0; 4], fade_r: None, top_r: None, band: 0, drawn: false }));
    backdrop::set_backdrop_hook(vec![canvas], Box::new(Hook(run.clone())));
    let slots = match pan {
        Pan::Set => 0..64usize,
        Pan::Sel => 64..72,
        Pan::Ev => 72..200,
    };
    // BeforeRendering: the panel's tile and slot (as `set_d_slots`), its blocks (as `big_blocks`) and its fade.
    let before = |r: &Rig| {
        let (g, v, fr, tr, band) = match pan {
            Pan::Set => (glass_registry::report(&r.ui, glass_registry::GlassId::Settings).rect, bg.get_set_view(), r.ui.get_glass_geo_setfade(), r.ui.get_glass_geo_settopfade(), 0),
            Pan::Sel => (glass_registry::report(&r.ui, glass_registry::GlassId::Review).rect, bg.get_sel_view(), r.ui.get_glass_geo_selfade(), r.ui.get_glass_geo_seltopfade(), 1),
            Pan::Ev => (glass_registry::report(&r.ui, glass_registry::GlassId::Events).rect, bg.get_ev_view(), r.ui.get_glass_geo_evfade(), r.ui.get_glass_geo_evtopfade(), 2),
        };
        let radius = r.ui.global::<Theme>().get_radius();
        let shape = GlassShape { x: g.x * s, y: g.y * s, w: g.w * s, h: g.h * s, radius: radius * s };
        let lay = glass::place(&shape, s, [0.0, 0.0], [0, 0], 0);
        let slot = GlassSlot {
            on: true,
            fx: g.x,
            fy: g.y,
            fw: g.w,
            fh: g.h,
            clip_x: lay.canvas[0] as i32,
            clip_y: lay.canvas[1] as i32,
            clip_w: lay.canvas[2] as i32,
            clip_h: lay.canvas[3] as i32,
            x: lay.canvas_org[0] as f32 / s,
            y: lay.canvas_org[1] as f32 / s,
            w: lay.canvas[2] as f32 / s,
            h: lay.canvas[3] as f32 / s,
            gen: 0,
        };
        match pan {
            Pan::Set => {
                glass_registry::set_slot(&r.ui, glass_registry::GlassId::Settings, slot);
                bg.set_set(true);
            }
            Pan::Sel => {
                glass_registry::set_slot(&r.ui, glass_registry::GlassId::Review, slot);
                bg.set_sel(true);
            }
            Pan::Ev => {
                glass_registry::set_slot(&r.ui, glass_registry::GlassId::Events, slot);
                bg.set_ev(true);
            }
        }
        let m = bg.get_blocks();
        let mut st = run.borrow_mut();
        st.shape = Some((shape, lay));
        st.blocks = slots.clone().filter_map(|i| m.row_data(i).filter(|b| b.w > 0.0 && b.h > 0.0).map(|b| (i, [b.x * s, b.y * s, b.w * s, b.h * s]))).collect();
        st.clip = [v.x * s, v.y * s, (v.x + v.w) * s, (v.y + v.h) * s];
        st.fade_r = (fr.w > 0.0).then(|| [(fr.x * s).round() as i32, (fr.y * s).round() as i32, (fr.w * s).round() as i32, (fr.h * s).round() as i32]);
        st.top_r = (tr.w > 0.0).then(|| [(tr.x * s).round() as i32, (tr.y * s).round() as i32, (tr.w * s).round() as i32, (tr.h * s).round() as i32]);
        st.band = band;
        st.drawn = false;
    };
    let frame = |r: &Rig, ev: Option<WindowEvent>| -> Vec<u8> {
        CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
        slint::platform::update_timers_and_animations();
        if let Some(e) = ev {
            r.adapter.window.dispatch_event(e);
        }
        before(r);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        read_rgba(gpu, &r.target)
    };
    let settle = |r: &Rig| -> Vec<u8> {
        for _ in 0..12 {
            let _ = frame(r, None);
        }
        CLOCK.with(|c| c.set(c.get() + Duration::from_secs(1)));
        let _ = frame(r, None);
        frame(r, None)
    };
    // The blocks as their elements lie now (window logical px), by kind.
    let elements = |r: &Rig| -> Vec<(&'static str, [f32; 4])> {
        let geo = |e: &E| {
            let (p, z) = (e.absolute_position(), e.size());
            [p.x, p.y, z.width, z.height]
        };
        let mut out = vec![];
        match pan {
            Pan::Set => {
                let groups: Vec<[f32; 4]> = E::find_by_element_type_name(&r.ui, "SettingsGroup").map(|e| geo(&e)).collect();
                let inside = |b: &[f32; 4]| groups.iter().any(|g| b[0] >= g[0] - 0.01 && b[1] >= g[1] - 0.01 && b[0] + b[2] <= g[0] + g[2] + 0.01 && b[1] + b[3] <= g[1] + g[3] + 0.01);
                out.extend(groups.iter().map(|g| ("a card", *g)));
                out.extend(E::find_by_element_type_name(&r.ui, "ToggleRow").map(|e| geo(&e)).filter(|b| !inside(b)).map(|b| ("a lone switch row", b)));
                out.extend(E::find_by_element_type_name(&r.ui, "RankRow").map(|e| geo(&e)).filter(|b| b[2] > 0.0).map(|b| ("a copy-list row", b)));
            }
            Pan::Sel => out.extend(E::find_by_element_id(&r.ui, "MainWindow::selwrap").flat_map(|p| p.query_descendants().match_id("ReviewPanel::ratedcard").find_all()).map(|e| ("the Review panel's card", geo(&e)))),
            Pan::Ev => out.extend(E::find_by_element_id(&r.ui, "MainWindow::nrowcard").map(|e| ("a notification row", geo(&e)))),
        }
        out
    };
    let w = phys.0;
    let mut met = std::collections::BTreeSet::new();
    let mut checked = 0usize;
    let mut check = |r: &Rig, px: &[u8], tag: &str, failures: &mut Vec<String>| {
        let st = run.borrow();
        let view = st.clip;
        let drawn = st.pg.drawn.rects.clone();
        let m = bg.get_blocks();
        let fade = 56.0 * s;
        for (kind, b) in elements(r) {
            let d = [b[0] * s, b[1] * s, b[2] * s, b[3] * s];
            if d[2] <= 0.0 || d[1] < view[1] || d[1] + d[3] > view[3] {
                continue; // not wholly in view
            }
            checked += 1;
            let slot = slots.clone().find(|&i| m.row_data(i).is_some_and(|g| (g.x - b[0]).abs() < 0.01 && (g.y - b[1]).abs() < 0.01 && (g.w - b[2]).abs() < 0.01 && (g.h - b[3]).abs() < 0.01));
            let Some(slot) = slot else {
                // While a row is dragged its place in the list is hidden (`visible: false`) and pushes no size; its
                // overlay is the row that must have its slot (13).
                if tag.contains("dragged") && kind == "a copy-list row" {
                    continue;
                }
                failures.push(format!("{tag}: {kind} at {b:?} has no slot holding its rectangle"));
                continue;
            };
            met.insert(slot);
            // The pass moves the blocks by the whole device pixels Slint moved the panel: within 1.5 px.
            if !drawn.iter().any(|q| (0..4).all(|k| (q[k] - d[k]).abs() <= 1.5)) {
                failures.push(format!("{tag}: {kind} at {b:?} (slot {slot}) is not among the blocks drawn this frame"));
                continue;
            }
            // Its glass: 5 px inside its left edge against the panel's glass 5 px outside it, over 10 px about its middle
            // (only where the list's fade does not lie over it).
            let my = d[1] + (d[3] / 2.0).min(14.0 * s);
            if my + 6.0 * s > view[3] - fade {
                continue;
            }
            let mean = |x: f32| -> f64 { (0..10).map(|k| luma(px, w, x as u32, (my - 5.0 + k as f32) as u32)).sum::<f64>() / 10.0 };
            let (inn, out) = (mean(d[0] + 5.0 * s), mean(d[0] - 5.0 * s));
            if (inn - out).abs() <= 4.0 {
                failures.push(format!("{tag}: {kind} at {b:?} (slot {slot}) shows no block glass: inside {inn:.1}, the panel's glass beside it {out:.1}"));
            }
        }
    };
    let view_of = || match pan {
        Pan::Set => bg.get_set_view(),
        Pan::Sel => bg.get_sel_view(),
        Pan::Ev => bg.get_ev_view(),
    };
    let _ = settle(&r);
    // Opened after the panel (opening Settings may close them).
    r.ui.set_dev_glass_open(true); // the fold "Customize new glass UI": its card (block 36) and its five entries only while open
    r.ui.set_dev_advanced_open(true);
    r.ui.set_dev_legacy_open(true);
    let passes = if pan == Pan::Set { 2 } else { 1 };
    let mut dragged = false;
    for pass in 0..passes {
        r.ui.set_assoc_mac_mode(pass == 1);
        let px = settle(&r);
        super::reference_frame(&format!("panel-{pan:?}-{pass}"), &px);
        let mut px = px;
        for step in 0..200 {
            check(&r, &px, &format!("{pan:?} pass {pass} step {step}"), &mut failures);
            // The dragged copy-list row, once: pressed on a row's grip and moved half a row down.
            if pan == Pan::Set && !dragged {
                let rows: Vec<[f32; 4]> = E::find_by_element_type_name(&r.ui, "RankRow").map(|e| {
                    let (p, z) = (e.absolute_position(), e.size());
                    [p.x, p.y, z.width, z.height]
                }).collect();
                let v = view_of();
                if let Some(row) = rows.iter().find(|b| b[1] > v.y + 20.0 && b[1] + b[3] + 60.0 < v.y + v.h - 60.0) {
                    let at = slint::LogicalPosition::new(row[0] + row[2] - 20.0, row[1] + row[3] / 2.0);
                    let _ = frame(&r, Some(WindowEvent::PointerPressed { position: at, button: slint::platform::PointerEventButton::Left }));
                    for k in 1..=6 {
                        let _ = frame(&r, Some(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(at.x, at.y + 4.0 * k as f32) }));
                    }
                    // The overlay is made in the frame the drag starts (its `if` mounts while that frame is drawn), so its
                    // rectangle arrives for the next frame (the push asks for it): checked in the next one.
                    let _ = frame(&r, None);
                    let pd = frame(&r, None);
                    check(&r, &pd, &format!("{pan:?} the dragged row"), &mut failures);
                    let m = bg.get_blocks();
                    if !m.row_data(13).is_some_and(|g| g.w > 0.0) {
                        failures.push("the dragged copy-list row pushed no rectangle (slot 13)".into());
                    }
                    let _ = frame(&r, Some(WindowEvent::PointerReleased { position: slint::LogicalPosition::new(at.x, at.y + 24.0), button: slint::platform::PointerEventButton::Left }));
                    px = settle(&r);
                    dragged = true;
                    continue;
                }
            }
            let before_y: Vec<[f32; 4]> = elements(&r).into_iter().map(|e| e.1).collect();
            let v = view_of();
            let _ = frame(&r, Some(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(v.x + 100.0, v.y + 200.0), delta_x: 0.0, delta_y: -150.0 }));
            px = settle(&r);
            let after_y: Vec<[f32; 4]> = elements(&r).into_iter().map(|e| e.1).collect();
            if before_y == after_y {
                check(&r, &px, &format!("{pan:?} pass {pass} the end"), &mut failures);
                break;
            }
        }
        // Back to the top for the next pass.
        let v = view_of();
        let _ = frame(&r, Some(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(v.x + 100.0, v.y + 200.0), delta_x: 0.0, delta_y: 100000.0 }));
    }
    let want: Vec<usize> = match pan {
        Pan::Set => (0..46).collect(),
        Pan::Sel => vec![64],
        Pan::Ev => (72..76).collect(),
    };
    let missing: Vec<usize> = want.iter().copied().filter(|i| !met.contains(i)).collect();
    println!("BLOCKS-WALK {pan:?}: {checked} blocks checked in view, slots met {:?}; not met {missing:?}", met);
    if !missing.is_empty() {
        failures.push(format!("{pan:?}: slots never met on the glass in view: {missing:?}"));
    }
    backdrop::clear_backdrop_hook();
    r.ui.hide().ok();
    failures
}

/// A8 (S1): one dialog of the brief's list on its glass, with the dim up, over the near-white picture, drawn by the hook
/// the panels' walk uses (the 12 px frost, the glass, the blocks from the dialog's slots as `glass_trial::big_blocks`
/// reads them, its export-mode filter included). Each block in view, found by its ELEMENT (the export sheet's runs card
/// and preset cards in its list, its three groups in the editor, the welcome panel's cards), has a slot holding exactly
/// its rectangle, is among the rectangles the blocks' pass drew that frame, and shows its block line (1 px at its left
/// edge brighter than 5 px inside it: under the dim the block's glass darkens nothing, the sketch's T = 1); a dialog
/// with no blocks gets its glass drawn and no block. The export sheet's and the welcome panel's slots are all met.
pub(super) fn walk_dialog(gpu: &Gpu, d: &str) -> Vec<String> {
    walk_dialog_at(gpu, d, 1.5)
}

/// [`walk_dialog`] at another scale: the same window, 1280 x 1000 app px; its frame is `dialog-<name>-<percent>`.
fn walk_dialog_at(gpu: &Gpu, d: &str, scale: f32) -> Vec<String> {
    use i_slint_backend_testing::ElementHandle as E;
    let mut failures = vec![];
    let phys = ((1280.0 * scale) as u32, (1000.0 * scale) as u32);
    let s = scale;
    let r = rig(gpu, scale, phys);
    let bg = r.ui.global::<BigGlass>();
    bg.set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::GlassRect::default(); 292]))); // every block slot before the Folders panel's (0 to 291); glass_trial::BLOCK_SLOTS is 294 (292 the Folders panel's and 293 the browse-speed panel's, not drawn here)
    let bright = super::stage_look_c2::near_white();
    r.ui.set_photo(bright.clone());
    r.ui.set_region_photo(bright);
    r.ui.set_zoom(4.0);
    r.ui.set_stage_under_on(false);
    r.ui.set_glass_on(true);
    r.ui.set_glass_big(true);
    r.ui.set_glass_under(2);
    r.ui.set_welcome_open(false);
    let names: Vec<slint::SharedString> = (0..3).map(|i| format!("Preset {i}").into()).collect();
    r.ui.set_wm_preset_names(slint::ModelRc::new(slint::VecModel::from(names.clone())));
    r.ui.set_wm_preset_tips(slint::ModelRc::new(slint::VecModel::from(names)));
    r.ui.set_wm_preset_briefs(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::PresetBrief::default(); 3])));
    r.ui.set_file_assoc_visible(true);
    let key = d.split('-').next().unwrap_or(d);
    match d {
        "cf" => {
            // The copy sheet with rejects: its switch card mounts (a block).
            r.ui.set_out_reject_count(3);
            ask_confirm(&r.ui, confirm_dialog::ConfirmKind::CopyPicks);
        }
        "rot" => r.ui.set_rot_reminder_open(true),
        "exp-list" => {
            r.ui.set_export_mode(0);
            r.ui.set_export_open(true);
        }
        "exp-editor" => {
            r.ui.set_export_mode(1);
            r.ui.set_wm_type(2);
            r.ui.set_export_open(true);
        }
        "wel" => r.ui.set_welcome_open(true),
        "asc" => r.ui.set_assoc_prompt_open(true),
        "upd" => r.ui.set_update_prompt_open(true),
        "font" => r.ui.set_wm_font_open(true),
        "pdel" => r.ui.set_wm_del_confirm(0),
        "ddel" => r.ui.set_display_del_confirm(true),
        "abt" => r.ui.set_about_open(true),
        _ => unreachable!(),
    }
    let kit = GlassKit::new(&gpu.device);
    let mut gr = GlassRenderer::with_kit(kit, 2048, 2048).expect("glass");
    gr.set_atlas_size(2048, 2048);
    let mut pg = PanelGlass::new(&gpu.device);
    pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let fade_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("dialog-walk-fade"),
        size: wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    glass_registry::set_canvas(&r.ui, Image::try_from(gr.canvas_texture().clone()).expect("canvas"));
    let p = GlassParams {
        scale,
        depth: 11.0,
        strength: glass::Strength::Gentle,
        frost: glass::Frost::None,
        tint: glass::Tint::Glass,
        contrast: glass::PANEL_RATIO as f32,
        transmission: glass::PANEL_TRANSMISSION,
        ceiling: glass::E_BRIGHT_3,
        ..Default::default()
    };
    let canvas = gr.canvas_texture().clone();
    let run = Rc::new(RefCell::new(Run { gr, pg, fade: falcon_gpu::list_fade::ListFade::new(&gpu.device), fade_tex, p, shape: None, blocks: vec![], clip: [0.0; 4], fade_r: None, top_r: None, band: 0, drawn: false }));
    backdrop::set_backdrop_hook(vec![canvas], Box::new(Hook(run.clone())));
    // The dialog's host in the glass registry.
    let id = match key {
        "cf" => glass_registry::GlassId::Confirm,
        "rot" => glass_registry::GlassId::RotReminder,
        "exp" => glass_registry::GlassId::Export,
        "wel" => glass_registry::GlassId::Welcome,
        "asc" => glass_registry::GlassId::AssocPrompt,
        "upd" => glass_registry::GlassId::UpdatePrompt,
        "font" => glass_registry::GlassId::FontPicker,
        "pdel" => glass_registry::GlassId::PresetDel,
        "ddel" => glass_registry::GlassId::DisplayDel,
        _ => glass_registry::GlassId::About,
    };
    let editor = d == "exp-editor";
    let slots: Vec<usize> = match d {
        "exp-list" => std::iter::once(216).chain(220..223).collect(),
        "exp-editor" => vec![217, 218, 219],
        "wel" => (280..285).collect(),
        "cf" => vec![288],
        _ => vec![],
    };
    let before = |r: &Rig| {
        let g = glass_registry::report(&r.ui, id).rect;
        let radius = r.ui.global::<Theme>().get_radius();
        let shape = GlassShape { x: g.x * s, y: g.y * s, w: g.w * s, h: g.h * s, radius: radius * s };
        let lay = glass::place(&shape, s, [0.0, 0.0], [0, 0], 0);
        let slot = GlassSlot {
            on: true,
            fx: g.x,
            fy: g.y,
            fw: g.w,
            fh: g.h,
            clip_x: lay.canvas[0] as i32,
            clip_y: lay.canvas[1] as i32,
            clip_w: lay.canvas[2] as i32,
            clip_h: lay.canvas[3] as i32,
            x: lay.canvas_org[0] as f32 / s,
            y: lay.canvas_org[1] as f32 / s,
            w: lay.canvas[2] as f32 / s,
            h: lay.canvas[3] as f32 / s,
            gen: 0,
        };
        glass_registry::set_slot(&r.ui, id, slot);
        match key {
            "cf" => bg.set_cf(true),
            "rot" => bg.set_rot(true),
            "exp" => bg.set_exp(true),
            "wel" => bg.set_wel(true),
            "asc" => bg.set_asc(true),
            "upd" => bg.set_upd(true),
            "font" => bg.set_font(true),
            "pdel" => bg.set_pdel(true),
            "ddel" => bg.set_ddel(true),
            _ => bg.set_abt(true),
        }
        let v = match key {
            "exp" => bg.get_exp_view(),
            "wel" => bg.get_wel_view(),
            _ => g,
        };
        let m = bg.get_blocks();
        let mut st = run.borrow_mut();
        st.shape = Some((shape, lay));
        st.blocks = slots.iter().filter_map(|&i| m.row_data(i).filter(|b| b.w > 0.0 && b.h > 0.0).map(|b| (i, [b.x * s, b.y * s, b.w * s, b.h * s]))).collect();
        st.clip = [v.x * s, v.y * s, (v.x + v.w) * s, (v.y + v.h) * s];
        st.fade_r = None;
        st.drawn = false;
    };
    let frame = |r: &Rig| -> Vec<u8> {
        CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
        slint::platform::update_timers_and_animations();
        before(r);
        r.adapter.renderer.render_to_texture(&r.target).expect("render");
        read_rgba(gpu, &r.target)
    };
    for _ in 0..12 {
        let _ = frame(&r);
    }
    CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
    let _ = frame(&r);
    let px = frame(&r);
    let frame_name = if (scale - 1.5).abs() < 1e-6 { format!("dialog-{d}") } else { format!("dialog-{d}-{}", (scale * 100.0).round()) };
    super::reference_frame(&frame_name, &px);
    let w = phys.0;
    let geo_of = |e: &E| {
        let (p, z) = (e.absolute_position(), e.size());
        [p.x, p.y, z.width, z.height]
    };
    let panel = glass_registry::report(&r.ui, id).rect;
    let inside = |b: &[f32; 4]| b[0] >= panel.x - 0.5 && b[1] >= panel.y - 0.5 && b[0] + b[2] <= panel.x + panel.w + 0.5 && b[1] + b[3] <= panel.y + panel.h + 0.5;
    let mut elements: Vec<(&str, [f32; 4])> = vec![];
    match d {
        "exp-list" => {
            elements.extend(E::find_by_element_type_name(&r.ui, "SettingsGroup").map(|e| geo_of(&e)).filter(|b| inside(b)).map(|b| ("the export sheet's runs card", b)));
            elements.extend(E::find_by_element_id(&r.ui, "MainWindow::pcard").map(|e| geo_of(&e)).filter(|b| inside(b)).map(|b| ("a preset card", b)));
        }
        "exp-editor" => elements.extend(E::find_by_element_type_name(&r.ui, "DlgBlock").map(|e| geo_of(&e)).filter(|b| inside(b)).map(|b| ("an editor group", b))),
        "wel" => elements.extend(E::find_by_element_type_name(&r.ui, "SettingsGroup").map(|e| geo_of(&e)).filter(|b| inside(b)).map(|b| ("a welcome card", b))),
        "cf" => elements.extend(E::find_by_element_type_name(&r.ui, "ToggleRow").map(|e| geo_of(&e)).filter(|b| inside(b)).map(|b| ("the confirmation's switch card", b))),
        _ => {}
    }
    // The dialog's close x as the frame shows it (IC13: the icon white, `Theme.icon-glass`, on glass): its brightest pixel.
    for b in E::find_by_element_type_name(&r.ui, "CloseGlyph").map(|e| geo_of(&e)).filter(|b| b[2] > 0.0 && inside(b)) {
        let (x0, y0, x1, y1) = ((b[0] * s) as u32, (b[1] * s) as u32, ((b[0] + b[2]) * s) as u32, ((b[1] + b[3]) * s) as u32);
        let ink = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| { let i = ((y * w + x) * 4) as usize; [px[i], px[i + 1], px[i + 2]] }).max_by_key(|q| u32::from(q[0]) + u32::from(q[1]) + u32::from(q[2])).unwrap_or_default();
        println!("BLOCKS-WALK dialog {d}: the close x at ({:.0}, {:.0}), its brightest pixel #{:02x}{:02x}{:02x}", b[0], b[1], ink[0], ink[1], ink[2]);
    }
    let st = run.borrow();
    if !st.drawn {
        failures.push(format!("dialog {d}: its glass was never drawn ({panel:?})"));
    }
    let view = st.clip;
    let drawn = st.pg.drawn.rects.clone();
    let m = bg.get_blocks();
    let mut met = std::collections::BTreeSet::new();
    let mut checked = 0usize;
    for (kind, b) in &elements {
        let dv = [b[0] * s, b[1] * s, b[2] * s, b[3] * s];
        if dv[2] <= 0.0 || dv[1] < view[1] || dv[1] + dv[3] > view[3] {
            continue;
        }
        checked += 1;
        let Some(slot) = slots.iter().copied().find(|&i| m.row_data(i).is_some_and(|g| (g.x - b[0]).abs() < 0.01 && (g.y - b[1]).abs() < 0.01 && (g.w - b[2]).abs() < 0.01 && (g.h - b[3]).abs() < 0.01)) else {
            failures.push(format!("dialog {d}: {kind} at {b:?} has no slot holding its rectangle"));
            continue;
        };
        met.insert(slot);
        if !drawn.iter().any(|q| (0..4).all(|k| (q[k] - dv[k]).abs() <= 1.5)) {
            failures.push(format!("dialog {d}: {kind} at {b:?} (slot {slot}) is not among the blocks drawn this frame"));
            continue;
        }
        let my = dv[1] + (dv[3] / 2.0).min(14.0 * s);
        let lum_at = |x: f32| -> f64 { (0..10).map(|k| luma(&px, w, x as u32, (my - 5.0 + k as f32) as u32)).sum::<f64>() / 10.0 };
        let line = (0..3).map(|k| lum_at(dv[0] + k as f32 - 1.0)).fold(0.0f64, f64::max);
        let inn = lum_at(dv[0] + 5.0 * s);
        if line < inn + 6.0 {
            failures.push(format!("dialog {d}: {kind} at {b:?} (slot {slot}) shows no block line: its edge {line:.1}, inside {inn:.1}"));
        }
    }
    if slots.is_empty() && !drawn.is_empty() {
        failures.push(format!("dialog {d}: blocks drawn on a dialog with none: {drawn:?}"));
    }
    let missing: Vec<usize> = slots.iter().copied().filter(|i| !met.contains(i)).collect();
    println!("BLOCKS-WALK dialog {d}: glass drawn {}, {checked} blocks checked, slots met {met:?}; not met {missing:?}", st.drawn);
    if !missing.is_empty() {
        failures.push(format!("dialog {d}: slots never met: {missing:?}"));
    }
    let _ = editor;
    drop(st);
    backdrop::clear_backdrop_hook();
    r.ui.hide().ok();
    failures
}
