//! The owner's findings in the second test build (16 November 2026; `memory_archive/rounds/2026-11-15_library_build/
//! BRIEF-A7d-test-findings.md`). GPU measurements of the glass the app's own materials draw (the app's device limits,
//! `glass_trial::materials_for` at the trial's default rows), over generated pictures only.

use falcon_gpu::glass::{self, GlassKit, GlassRenderer, GlassShape};
use falcon_gpu::panel_glass::PanelGlass;
use slint::wgpu_29::wgpu;

use crate::glass_backdrop::Material;
use crate::glass_trial::{self, TrialValues};

fn poll<F: std::future::Future>(fut: F) -> F::Output {
    pollster::block_on(fut)
}

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = poll(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    poll(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok()
}

fn read(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> (u32, Vec<u8>) {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = buf.slice(..).get_mapped_range().to_vec();
    (row / 4, data)
}

fn lin(c: f64) -> f64 {
    let c = c / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn lum(c: [f64; 3]) -> f64 {
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn over(top: [f64; 3], alpha: f64, under: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| top[k] * alpha + under[k] * (1.0 - alpha))
}

/// A generated picture: near-white (the near-white top of the sketches) or bright and busy (bright patches of colour).
fn picture(w: u32, h: u32, busy: bool) -> Vec<u8> {
    let mut v = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let c = if busy {
                let n = (x / 7 * 131 + y / 5 * 71 + (x / 13) * (y / 11) * 17) % 97;
                let k = n as f64 / 96.0;
                [180.0 + 75.0 * k, 255.0 - 60.0 * k, 200.0 + 55.0 * ((n % 7) as f64 / 6.0)]
            } else {
                [244.0, 243.0, 240.0]
            };
            let i = ((y * w + x) * 4) as usize;
            v[i..i + 3].copy_from_slice(&c.map(|c: f64| c as u8));
            v[i + 3] = 255;
        }
    }
    v
}

/// ITEM 3: THE INFO PANEL'S FULL VIEW, ON THE BIG PANELS' GLASS (as in the second test build) AND ON THE MEDIUM PANEL'S
/// (the normal info panel's glass held at its look under the pointer): Flag's and Reject's words against their washes,
/// the keys and the values against the glass, over the near-white picture and the bright busy one. A measurement (it
/// prints the numbers for the report); it asserts only that the medium panel's glass is not lighter than the big
/// panels' where the buttons sit.
#[test]
fn the_full_views_flag_and_reject_on_the_big_and_the_medium_panels_glass() {
    let Some((device, queue)) = device() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let scale = 1.5f32;
    let m = glass_trial::materials_for(&TrialValues::default(), scale, glass::GLASS_TINT);
    let (fw, fh) = (900u32, 900u32);
    // The full view's place (window logical px): 324 x 520, at 500, 40; Flag and Reject in its bottom row.
    let shape = GlassShape { x: 500.0 * scale, y: 40.0 * scale, w: 324.0 * scale, h: 520.0 * scale, radius: 12.0 * scale };
    let kit = GlassKit::new(&device);
    let mut gr = GlassRenderer::with_kit(kit, 1600, 1600).expect("renderer");
    gr.set_atlas_size(1600, 1600);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let big = m.of(Material::BigPanel);
    let mut medium = m.of(Material::Panel);
    medium.hover[0] = 1.0;
    for p in [&big, &medium] {
        gr.prepare(p);
    }
    gr.prepare_backdrop(format);
    gr.prepare_backdrop_binds(&medium);
    let mut pg = PanelGlass::new(&device);
    pg.prepare(gr.canvas_texture().format());
    let frame = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("a7d-frame"),
        size: wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let accent = [0x3f as f64, 0x8c as f64, 0xff as f64];
    let danger = [0xe5 as f64, 0x48 as f64, 0x4d as f64];
    let (mute, white) = ([163.0; 3], [247.0; 3]);
    for busy in [false, true] {
        queue.write_texture(
            frame.as_image_copy(),
            &picture(fw, fh, busy),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(fw * 4), rows_per_image: None },
            wgpu::Extent3d { width: fw, height: fh, depth_or_array_layers: 1 },
        );
        let mut means = vec![];
        for (name, p) in [("big panels' glass (Q7-G)", &big), ("medium panel's glass", &medium)] {
            let mut enc = device.create_command_encoder(&Default::default());
            let lay = if std::ptr::eq(p, &big) {
                let read = PanelGlass::read_rect(&shape, scale, falcon_gpu::panel_glass::PANEL_FROST, glass::bend_reach(p), None, (fw, fh)).expect("read").expect("inside");
                let f = pg.frost(&queue, &mut enc, &frame, read, &shape, scale, falcon_gpu::panel_glass::PANEL_FROST, glass::bend_reach(p)).expect("frost");
                let (v, t0, sz, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
                gr.encode_backdrop_given(&queue, &mut enc, &v, t0, sz, valid, &shape, [0, 0], p, None).expect("glass")
            } else {
                gr.encode_backdrop(&queue, &mut enc, &frame, &shape, [0, 0], p, None).expect("glass")
            };
            queue.submit([enc.finish()]);
            let (stride, px) = read(&device, &queue, gr.canvas_texture());
            let at = |x: f32, y: f32| -> [f64; 3] {
                // window logical px -> canvas px
                let cx = (lay.canvas[0] as i64 + (x * scale) as i64 - lay.canvas_org[0] as i64) as u32;
                let cy = (lay.canvas[1] as i64 + (y * scale) as i64 - lay.canvas_org[1] as i64) as u32;
                let i = ((cy * stride + cx) * 4) as usize;
                [px[i] as f64, px[i + 1] as f64, px[i + 2] as f64]
            };
            let mean = |x0: f32, y0: f32, w: f32, h: f32| -> [f64; 3] {
                let mut s = [0.0; 3];
                let mut n = 0.0;
                let mut y = y0;
                while y < y0 + h {
                    let mut x = x0;
                    while x < x0 + w {
                        let c = at(x, y);
                        for k in 0..3 {
                            s[k] += c[k];
                        }
                        n += 1.0;
                        x += 2.0;
                    }
                    y += 2.0;
                }
                s.map(|v| v / n)
            };
            // Flag (16, h-46, 70 x 28) and Reject (94, h-46, 86 x 28) in the panel's frame; the rows' area above.
            let (px0, py0) = (500.0f32, 40.0f32);
            let g_flag = mean(px0 + 16.0, py0 + 520.0 - 46.0, 70.0, 28.0);
            let g_rej = mean(px0 + 94.0, py0 + 520.0 - 46.0, 86.0, 28.0);
            let g_rows = mean(px0 + 16.0, py0 + 60.0, 292.0, 360.0);
            let wash_f = over(accent, f64::from(0x29) / 255.0, g_flag);
            let wash_r = over(danger, f64::from(0x3d) / 255.0, g_rej);
            println!(
                "A7D-3 {} on {name}: Flag's word {:.2} : 1 on its wash, Reject's {:.2} : 1; keys (#a3a3a3) {:.2} : 1, values (#f7f7f7) {:.2} : 1 on the glass (its mean {:?})",
                if busy { "busy picture" } else { "near-white" },
                contrast(accent, wash_f),
                contrast(danger, wash_r),
                contrast(mute, g_rows),
                contrast(white, g_rows),
                g_rows.map(|v| v.round())
            );
            means.push(lum(g_flag));
        }
        assert!(means[1] <= means[0] + 1e-3, "the medium panel's glass is not lighter than the big panels' under Flag ({means:?})");
    }
}

/// ITEM 4 (the owner: "the speed panel was still using the old glass"; "speed panel opens up from the title bar so
/// counts as big panel"; "extensions of big panels inherit their glass behavior, for example the jump list and hover
/// preview"): THE SPEED POPUP IS A BIG PANEL, AND THE TWO JUMP LISTS' CARDS AND THE HOVER PREVIEW'S FRAME ARE ITS
/// EXTENSIONS: on Windows all four take the big panels' glass (Q7-G), exactly as Settings does (the Mac as before). The
/// rig checks the four surfaces' kind and glass. On its glass every grey word straight on the popup reads the popup's
/// ink (the text white), its two tracks its well (dark glass 55), and the section list's track is dark glass 55 on its
/// glass (not checked here).
///
/// FALSIFIER (run): `Surface::Speed` left out of `Kind::Big`: "the speed popup".
#[test]
fn the_speed_popup_and_the_big_panels_extensions_take_the_big_panels_glass() {
    use crate::glass_backdrop::{Kind, Surface};
    for (s, kind, what) in [
        (Surface::Speed, Kind::Big, "the speed popup"),
        (Surface::Sections, Kind::BigExtension, "Settings' section list's card"),
        (Surface::Jump, Kind::BigExtension, "the Review jump list's card"),
        (Surface::Preview, Kind::BigExtension, "the hover preview's frame"),
    ] {
        assert_eq!(s.kind(), kind, "{what}");
        assert_eq!(s.material(), Surface::Settings.material(), "{what}: Settings' glass");
    }
}

