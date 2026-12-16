//! B4 (19 November 2026; the owner: "the upper edge of the scrollable panel like settings uses a sharp cut while there
//! is a nice soft falloff on the bottom - use a soft falloff for the top too (appear when scrolled up for a bit, same
//! logic as the bottom one which disappears if reaches the end)"): THE SOFT TOP EDGE IN PICTURES
//! (`FALCON_LOOK_TOP_FADE=<folder>`, it draws nothing else). The real main window offscreen over the near-white
//! generated picture, each big panel on its glass drawn by a hook that does what `glass_backdrop`'s does (the 12 px
//! frost, the glass from it, the list's two edges copied from it in one pass, then the blocks; `stage_look_panel.rs`'s
//! twin), and with legacy blur. The scroll is the same notches in every run, decided from the list's own place, so the
//! frames can be compared with those of the tree before the top edge (`stage_look_topfade_api.rs` is the one file that
//! differs there).
//!
//! Settings at 100 and 150 %, scrolled until a card crosses both edges' strips: down a column inside one card's padding
//! through the top strip, the card's contrast against the glass (the frame less the same frame drawn without the
//! blocks) rises row by row over the 56 px and mirrors the bottom strip's rows within one level (both read against
//! their card's full contrast just outside the strip); at the very top no top edge is drawn (that frame, and the frame
//! with legacy blur scrolled the same, are compared with the earlier tree's byte for byte by the caller). The Review
//! panel and the notifications panel scrolled the same way, and the Settings LIBRARY card's two rows, are written as
//! pictures only. Generated pictures only.
//!
//! Each row's share is read against the same frame drawn with no list edge (the fade texture cleared), so the scene does
//! not decide it: the panel's glass darkens toward its rim under the list's last rows, where a card and the glass grow
//! alike. At most one level off (0.01 more for the float sums: each figure is a difference of rounded 8-bit frames).
//!
//! FALSIFIERS (run): the tree before the top edge (the reference run, `stage_look_topfade_api.rs` in its earlier form):
//! "the top edge does not mirror the bottom" (no top strip: the whole card shows through the list's first rows).

use super::*;
use falcon_gpu::glass::{self, GlassKit, GlassParams, GlassRenderer, GlassShape};
use falcon_gpu::panel_glass::{PanelBlocks, PanelGlass};
use falcon_ui::{BigGlass, GlassSlot};
use i_slint_backend_testing::ElementHandle as E;
use i_slint_renderer_femtovg::backdrop::{self, BackdropHook, BackdropRequest};
use slint::Model;
use super::stage_look_topfade_api as api;

/// The fade texture's band height (`glass_backdrop::FADE_BAND_H`).
const BAND_H: u32 = 256;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pan {
    Set,
    Sel,
    Ev,
}

impl Pan {
    fn band(self) -> u32 {
        match self {
            Pan::Set => 0,
            Pan::Sel => 1,
            Pan::Ev => 2,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Pan::Set => "settings",
            Pan::Sel => "review",
            Pan::Ev => "notifications",
        }
    }
}

struct Run {
    gr: GlassRenderer,
    pg: PanelGlass,
    fade: falcon_gpu::list_fade::ListFade,
    fade_tex: wgpu::Texture,
    p: GlassParams,
    shape: Option<(GlassShape, glass::ShapeLayout)>,
    blocks: Vec<(usize, [f32; 4])>,
    clip: [f32; 4],
    bottom_r: Option<[i32; 4]>,
    top_r: Option<[i32; 4]>,
    band: u32,
    /// Draw no list edge at all this frame (the fade texture cleared): the list as it lies under its edges.
    no_edges: bool,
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
        let src = |f: Option<[i32; 4]>| -> Option<[u32; 4]> {
            let f = f?;
            let (cx, cy) = (lay2.canvas[0] as i32 + f[0] - lay2.canvas_org[0], lay2.canvas[1] as i32 + f[1] - lay2.canvas_org[1]);
            (cx >= 0 && cy >= 0).then_some([cx as u32, cy as u32, f[2] as u32, f[3] as u32])
        };
        let (bottom, top) = (src(r.bottom_r).map(|s| (s, [0, r.band * BAND_H])), src(r.top_r).map(|s| (s, [0, (r.band + 4) * BAND_H])));
        if r.no_edges {
            let view = r.fade_tex.create_view(&Default::default());
            let _ = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("top-fade-lane-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        } else if bottom.is_some() || top.is_some() {
            let canvas = r.gr.canvas_texture().clone();
            api::encode(&mut r.fade, req.queue, &mut enc, &canvas, &r.fade_tex, bottom, top);
        }
        let canvas = r.gr.canvas_texture().clone();
        r.pg.blocks(req.queue, &mut enc, &canvas, lay2.canvas, lay2.canvas_org, &s, &b, r.p.scale).expect("blocks");
        Some(enc.finish())
    }
}

fn luma(px: &[u8], w: u32, x: u32, y: u32) -> f64 {
    let i = ((y * w + x) * 4) as usize;
    0.2126 * f64::from(px[i]) + 0.7152 * f64::from(px[i + 1]) + 0.0722 * f64::from(px[i + 2])
}

fn flat(w: u32, h: u32, c: [u8; 3]) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    buf.make_mut_slice().fill(Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: 255 });
    Image::from_rgba8(buf)
}

/// One window: `pan` open over the near-white picture, on its glass (the hook attached) or with legacy blur.
fn window(gpu: &Gpu, pan: Pan, scale: f32, glass_on: bool, library: bool) -> (Rig, Rc<RefCell<Run>>) {
    let phys = ((1200.0 * scale).round() as u32, (800.0 * scale).round() as u32);
    let r = rig(gpu, scale, phys);
    let bg = r.ui.global::<BigGlass>();
    bg.set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![falcon_ui::GlassRect::default(); 216])));
    let copy: Vec<falcon_ui::CopyPrefRow> = (0..3).map(|i| falcon_ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
    r.ui.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
    let bright = super::stage_look_c2::near_white();
    r.ui.set_photo(bright.clone());
    r.ui.set_region_photo(bright);
    // The near-white picture over the whole window and no filmstrip under the panels' last rows: both list edges lie
    // over the same picture, so a card's contrast reads alike at each.
    r.ui.set_zoom(4.0);
    r.ui.set_film_visible(false);
    r.ui.set_stage_under_on(false);
    r.ui.set_glass_on(glass_on);
    r.ui.set_glass_big(true);
    r.ui.set_glass_under(2);
    if library {
        r.ui.set_mode(3);
        r.ui.set_library_cache_make("12800".into());
        r.ui.set_library_cache_keep("25600".into());
    }
    match pan {
        Pan::Set => r.ui.set_settings_open(true),
        Pan::Sel => {
            let tile = |idx: i32| FilmItem { thumb: flat(120, 80, [96, 118, 140]), number: (idx + 1).to_string().into(), badge: "JPG".into(), valid: true, idx, ..Default::default() };
            let rows: Vec<falcon_ui::SelTileRow> = (0..12).map(|k| falcon_ui::SelTileRow { a: tile(2 * k), b: tile(2 * k + 1), has_b: true }).collect();
            super::stage_look_review::whole_list(&r.ui, slint::ModelRc::new(slint::VecModel::from(rows)));
            r.ui.set_sel_open(true);
        }
        Pan::Ev => {
            let rows: Vec<falcon_ui::NotifRow> =
                (0..24).map(|i| falcon_ui::NotifRow { text: format!("Notification {i}").into(), when: "just now".into(), seq: -1, jump_to: -1, ..Default::default() }).collect();
            r.ui.set_notif_model(slint::ModelRc::new(slint::VecModel::from(rows)));
            r.ui.set_notif_open(true);
        }
    }
    let kit = GlassKit::new(&gpu.device);
    let mut gr = GlassRenderer::with_kit(kit, 2048, 4096).expect("glass");
    gr.set_atlas_size(2048, 4096);
    let mut pg = PanelGlass::new(&gpu.device);
    pg.prepare(wgpu::TextureFormat::Rgba8Unorm);
    let fade_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("top-fade-lane"),
        size: wgpu::Extent3d { width: 2048, height: 8 * BAND_H, depth_or_array_layers: 1 },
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
        bottom_r: None,
        top_r: None,
        band: pan.band(),
        no_edges: false,
    }));
    if glass_on {
        backdrop::set_backdrop_hook(vec![canvas], Box::new(Hook(run.clone())));
    }
    (r, run)
}

/// The list's own place (window logical px): the panel's view (`BigGlass`), which the list's edges are read from.
fn view(r: &Rig, pan: Pan) -> falcon_ui::GlassRect {
    let bg = r.ui.global::<BigGlass>();
    match pan {
        Pan::Set => bg.get_set_view(),
        Pan::Sel => bg.get_sel_view(),
        Pan::Ev => bg.get_ev_view(),
    }
}

/// One frame: the animations, a wheel notch when asked (over the list), the panel's tile, blocks and edges as the window
/// pushed them (without `blocks`: no block is drawn), the render.
fn frame(gpu: &Gpu, r: &Rig, run: &Rc<RefCell<Run>>, pan: Pan, s: f32, glass_on: bool, wheel: Option<f32>, blocks: bool) -> Vec<u8> {
    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
    slint::platform::update_timers_and_animations();
    if let Some(dy) = wheel {
        let v = view(r, pan);
        r.adapter.window.dispatch_event(WindowEvent::PointerScrolled { position: slint::LogicalPosition::new(v.x + v.w / 2.0, v.y + v.h / 2.0), delta_x: 0.0, delta_y: dy });
    }
    if glass_on {
        let bg = r.ui.global::<BigGlass>();
        let (g, fr) = match pan {
            Pan::Set => (glass_registry::report(&r.ui, glass_registry::GlassId::Settings).rect, r.ui.get_glass_geo_setfade()),
            Pan::Sel => (glass_registry::report(&r.ui, glass_registry::GlassId::Review).rect, r.ui.get_glass_geo_selfade()),
            Pan::Ev => (glass_registry::report(&r.ui, glass_registry::GlassId::Events).rect, r.ui.get_glass_geo_evfade()),
        };
        let tr = api::top_geo(&r.ui, pan.band());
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
        let slots = match pan {
            Pan::Set => {
                glass_registry::set_slot(&r.ui, glass_registry::GlassId::Settings, slot);
                bg.set_set(true);
                0..64usize
            }
            Pan::Sel => {
                glass_registry::set_slot(&r.ui, glass_registry::GlassId::Review, slot);
                bg.set_sel(true);
                64..72
            }
            Pan::Ev => {
                glass_registry::set_slot(&r.ui, glass_registry::GlassId::Events, slot);
                bg.set_ev(true);
                72..200
            }
        };
        let m = bg.get_blocks();
        let v = view(r, pan);
        let d = |g: falcon_ui::GlassRect| (g.w > 0.0).then(|| [(g.x * s).round() as i32, (g.y * s).round() as i32, (g.w * s).round() as i32, (g.h * s).round() as i32]);
        let mut st = run.borrow_mut();
        st.shape = Some((shape, lay));
        st.blocks = slots.filter_map(|i| m.row_data(i).filter(|b| b.w > 0.0 && b.h > 0.0).map(|b| (i, [b.x * s, b.y * s, b.w * s, b.h * s]))).collect();
        if !blocks {
            st.blocks.clear();
        }
        st.clip = [v.x * s, v.y * s, (v.x + v.w) * s, (v.y + v.h) * s];
        // As `Backdrop::set_fades` / `set_top_fades` take the rectangles the window pushed to real pixels.
        st.bottom_r = d(fr);
        st.top_r = d(tr);
    }
    r.adapter.renderer.render_to_texture(&r.target).expect("render");
    read_rgba(gpu, &r.target)
}

/// The settle every case starts with (the panel's open, every block made and pushed).
fn settle(gpu: &Gpu, r: &Rig, run: &Rc<RefCell<Run>>, pan: Pan, s: f32, glass_on: bool) {
    for _ in 0..40 {
        let _ = frame(gpu, r, run, pan, s, glass_on, None, true);
    }
    CLOCK.with(|c| c.set(c.get() + Duration::from_secs(2)));
    for _ in 0..4 {
        let _ = frame(gpu, r, run, pan, s, glass_on, None, true);
    }
}

/// A notch and its glide.
fn notch(gpu: &Gpu, r: &Rig, run: &Rc<RefCell<Run>>, pan: Pan, s: f32, glass_on: bool) {
    let _ = frame(gpu, r, run, pan, s, glass_on, Some(-40.0), true);
    for _ in 0..10 {
        let _ = frame(gpu, r, run, pan, s, glass_on, None, true);
    }
    CLOCK.with(|c| c.set(c.get() + Duration::from_secs(1)));
    for _ in 0..3 {
        let _ = frame(gpu, r, run, pan, s, glass_on, None, true);
    }
}

/// The two strips' real rows, as `ListTopFadeGlass` and `ListFadeGlass` place them on the list's view `v` (logical px):
/// the top one from the row holding the list's top edge to the rounded end of the 56 px; the bottom one from the rounded
/// start of the last 56 px to the row holding the list's bottom edge.
fn strips(v: &falcon_ui::GlassRect, s: f32) -> ([u32; 2], [u32; 2]) {
    let top = [(v.y * s + 0.001).floor() as u32, ((v.y + 56.0) * s).round() as u32];
    let bottom = [((v.y + v.h - 56.0) * s).round() as u32, ((v.y + v.h) * s - 0.001).ceil() as u32];
    (top, bottom)
}

/// The widest card (a block, device px: a card, not a block inside one) that crosses the whole strip `rows`, 8 px clear
/// of each end.
fn crossing(blocks: &[(usize, [f32; 4])], rows: [u32; 2], s: f32) -> Option<[f32; 4]> {
    blocks.iter().map(|(_, b)| *b).filter(|b| b[1] < rows[0] as f32 - 8.0 * s && b[1] + b[3] > rows[1] as f32 + 8.0 * s && b[2] > 40.0 * s).max_by(|a, b| a[2].total_cmp(&b[2]))
}

fn save(out: &std::path::Path, name: &str, px: &[u8], w: u32, h: u32, meta: &str) {
    std::fs::write(out.join(format!("{name}.rgba")), px).expect("the frame");
    std::fs::write(out.join(format!("{name}.txt")), format!("size {w} {h}\n{meta}")).expect("the places");
}

/// Scrolls `pan` until a card crosses both strips (Settings) or until the list is about half way (the other panels):
/// the same notches in every run, decided from the list's own place and its blocks (both trees push those alike).
/// Gives the notches taken.
fn to_middle(gpu: &Gpu, r: &Rig, run: &Rc<RefCell<Run>>, pan: Pan, s: f32) -> Option<usize> {
    for n in 0..60 {
        {
            let st = run.borrow();
            let (top, bottom) = strips(&view(r, pan), s);
            let ready = match pan {
                Pan::Set => crossing(&st.blocks, top, s).is_some() && crossing(&st.blocks, bottom, s).is_some(),
                _ => n == 4,
            };
            if ready {
                return Some(n);
            }
        }
        notch(gpu, r, run, pan, s, true);
    }
    None
}

/// `FALCON_LOOK_TOP_FADE=<folder>`: the cases above; gives the checks that failed.
pub fn run(gpu: &Gpu, out: &std::path::Path) -> Vec<String> {
    std::fs::create_dir_all(out).expect("FALCON_LOOK_TOP_FADE");
    let mut failures = vec![];
    for scale in [1.0f32, 1.5] {
        let pct = (scale * 100.0).round() as u32;
        let s = scale;
        for pan in [Pan::Set, Pan::Sel, Pan::Ev] {
            let (r, run) = window(gpu, pan, s, true, false);
            let (w, h) = (r.target.width(), r.target.height());
            settle(gpu, &r, &run, pan, s, true);
            let v = view(&r, pan);
            let (top, bottom) = strips(&v, s);
            let meta = |top: [u32; 2], bottom: [u32; 2], v: falcon_ui::GlassRect| {
                format!("list {} {} {} {}\ntop {} {}\nbottom {} {}\n", v.x * s, v.y * s, v.w * s, v.h * s, top[0], top[1], bottom[0], bottom[1])
            };
            if pan == Pan::Set {
                let px = frame(gpu, &r, &run, pan, s, true, None, true);
                save(out, &format!("{}-{pct}-glass-top", pan.name()), &px, w, h, &meta(top, bottom, v));
            }
            let Some(n) = to_middle(gpu, &r, &run, pan, s) else {
                failures.push(format!("{} {pct} %: no card crossed both edges", pan.name()));
                backdrop::clear_backdrop_hook();
                r.ui.hide().ok();
                continue;
            };
            let px = frame(gpu, &r, &run, pan, s, true, None, true);
            let v = view(&r, pan);
            let (top, bottom) = strips(&v, s);
            save(out, &format!("{}-{pct}-glass-middle", pan.name()), &px, w, h, &format!("{}notches {n}\n", meta(top, bottom, v)));
            if pan == Pan::Set {
                // The strips as the window pushed them (real px), which the measure reads; the view's own (above) only
                // decides the scroll, alike in every tree.
                let (pushed_top, pushed_bottom) = {
                    let st = run.borrow();
                    let rows = |r: Option<[i32; 4]>| r.map(|r| [r[1] as u32, (r[1] + r[3]) as u32]);
                    (rows(st.top_r), rows(st.bottom_r))
                };
                println!("TOP-FADE settings {pct} %: the view's rows {top:?} / {bottom:?}; pushed: top {pushed_top:?}, bottom {pushed_bottom:?}");
                let (top, bottom) = (pushed_top.unwrap_or(top), pushed_bottom.unwrap_or(bottom));
                let (bt, bb) = {
                    let st = run.borrow();
                    (crossing(&st.blocks, top, s).expect("a card across the top strip"), crossing(&st.blocks, bottom, s).expect("a card across the bottom strip"))
                };
                let bare = frame(gpu, &r, &run, pan, s, true, None, false);
                save(out, &format!("{}-{pct}-glass-middle-bare", pan.name()), &bare, w, h, "");
                // The same frame with no list edge drawn (with and without the blocks): the list as it lies under its
                // edges, so each row's share of the card that its edge lets through reads the edge alone, whatever the
                // glass and the card do there (the panel's glass darkens toward its rim under the list's last rows).
                run.borrow_mut().no_edges = true;
                let px0 = frame(gpu, &r, &run, pan, s, true, None, true);
                let bare0 = frame(gpu, &r, &run, pan, s, true, None, false);
                run.borrow_mut().no_edges = false;
                let col = |b: [f32; 4]| (b[0] + 6.0 * s).ceil() as u32;
                let (ct, cb) = (col(bt), col(bb));
                let diff = |a: &[u8], b: &[u8], x: u32, y: u32| luma(a, w, x, y) - luma(b, w, x, y);
                // Per row: (the card's contrast through the edge, the card's contrast with no edge).
                let up: Vec<(f64, f64)> = (top[0]..top[1]).map(|y| (diff(&px, &bare, ct, y), diff(&px0, &bare0, ct, y))).collect();
                let down: Vec<(f64, f64)> = (bottom[0]..bottom[1]).map(|y| (diff(&px, &bare, cb, y), diff(&px0, &bare0, cb, y))).collect();
                let (nt, nb) = (up.len() as f64, down.len() as f64);
                // Off the ideal ramp, in levels of the card's own contrast at the row: the top edge lets through
                // (i + 0.5) / rows of it, the bottom edge 1 - (j + 0.5) / rows.
                let ramp = up.iter().enumerate().map(|(i, (f, n))| (f - n * (i as f64 + 0.5) / nt).abs()).fold(0.0f64, f64::max);
                let ramp_b = down.iter().enumerate().map(|(j, (f, n))| (f - n * (1.0 - (j as f64 + 0.5) / nb)).abs()).fold(0.0f64, f64::max);
                // The mirror, row against row when both strips have as many rows: the bottom row's contrast against what
                // it would show with the top row's share.
                let mirror = if up.len() == down.len() {
                    (0..up.len()).map(|i| {
                        let (ft, nt0) = up[i];
                        let (fb, nb0) = down[down.len() - 1 - i];
                        if nt0.abs() < 8.0 || nb0.abs() < 8.0 { 0.0 } else { (ft / nt0 * nb0 - fb).abs() }
                    }).fold(0.0f64, f64::max)
                } else {
                    ramp_b
                };
                let (ft, fb) = (up.last().map_or(0.0, |u| u.1), down.first().map_or(0.0, |d| d.1));
                let sg = ft.signum();
                let falls = up.windows(2).filter(|p| sg * (p[1].0 - p[0].0) < -1.0).count();
                let r1 = |v: &[(f64, f64)]| v.iter().map(|(f, n)| format!("{f:.0}/{n:.0}")).collect::<Vec<_>>().join(" ");
                println!(
                    "TOP-FADE settings {pct} %: top strip rows {}..{} ({} rows), bottom {}..{} ({} rows); the card's contrast with no edge {ft:+.1} (top strip's last row) {fb:+.1} (bottom strip's first); off the ramp: top {ramp:.3}, bottom {ramp_b:.3} levels; mirror off by {mirror:.3} levels; top rows falling back {falls}
  top (through the edge / with no edge): {}
  bottom: {}",
                    top[0],
                    top[1],
                    up.len(),
                    bottom[0],
                    bottom[1],
                    down.len(),
                    r1(&up),
                    r1(&down),
                );
                if up.len().abs_diff(down.len()) > 1 {
                    failures.push(format!("settings {pct} %: the top strip has {} rows, the bottom {}", up.len(), down.len()));
                }
                if ft.abs() < 8.0 || fb.abs() < 8.0 {
                    failures.push(format!("settings {pct} %: a card shows too little contrast to read ({ft:+.1}, {fb:+.1})"));
                } else if mirror > 1.01 || ramp > 1.01 || ramp_b > 1.01 || falls > 0 {
                    failures.push(format!("settings {pct} %: the top edge does not mirror the bottom (mirror {mirror:.2}, ramps {ramp:.2} {ramp_b:.2}, falls {falls})"));
                }
            }
            backdrop::clear_backdrop_hook();
            r.ui.hide().ok();
            // Legacy blur, scrolled by the same notches (compared with the earlier tree by the caller).
            if pan == Pan::Set {
                let (r, run) = window(gpu, pan, s, false, false);
                settle(gpu, &r, &run, pan, s, false);
                for _ in 0..n {
                    notch(gpu, &r, &run, pan, s, false);
                }
                let px = frame(gpu, &r, &run, pan, s, false, None, true);
                save(out, &format!("{}-{pct}-legacy-middle", pan.name()), &px, w, h, &format!("notches {n}\n"));
                r.ui.hide().ok();
            }
        }
        // The LIBRARY card's two rows, in the new glass, scrolled until both are in view.
        let pan = Pan::Set;
        let (r, run) = window(gpu, pan, s, true, true);
        let (w, h) = (r.target.width(), r.target.height());
        settle(gpu, &r, &run, pan, s, true);
        let card = |r: &Rig| E::find_by_element_id(&r.ui, "MainWindow::libsetcard").next().map(|e| (e.absolute_position(), e.size()));
        for _ in 0..300 {
            let v = view(&r, pan);
            match card(&r) {
                Some((p, z)) if p.y + z.height < v.y + v.h - 8.0 && p.y > v.y + 8.0 => break,
                _ => notch(gpu, &r, &run, pan, s, true),
            }
        }
        let px = frame(gpu, &r, &run, pan, s, true, None, true);
        let c = card(&r).map_or(String::new(), |(p, z)| format!("card {} {} {} {}\n", p.x * s, p.y * s, z.width * s, z.height * s));
        save(out, &format!("settings-{pct}-glass-library-rows"), &px, w, h, &c);
        backdrop::clear_backdrop_hook();
        r.ui.hide().ok();
    }
    failures
}
