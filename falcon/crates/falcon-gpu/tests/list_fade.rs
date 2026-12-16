//! A7 (16 November 2026; P2 C, the owner's pick: "the list fades out, nothing painted on the glass"): the list fade's
//! pass on a real GPU, on the app's device limits (`falcon_gpu::list_fade`). Generated pictures only; offscreen; each
//! row in its own process under the time limit (`hw_child`), skipping, saying so, with no GPU.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use falcon_gpu::list_fade::{row_alpha, top_row_alpha, ListFade, Strip};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok()
}

fn texture(device: &wgpu::Device, w: u32, h: u32, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("list-fade-test"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage,
        view_formats: &[],
    })
}

fn read(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = buf.slice(..).get_mapped_range();
    (0..h).flat_map(|y| data[(y * row) as usize..(y * row + w * 4) as usize].to_vec()).collect()
}

/// A generated "canvas": every pixel a different colour, opaque.
fn canvas_bytes(w: u32, h: u32) -> Vec<u8> {
    (0..w * h).flat_map(|i| [(i * 7 % 251) as u8, (i * 13 % 241) as u8, (i * 29 % 239) as u8, 255]).collect()
}

/// THE FADE'S ROWS ARE THE GLASS'S ROWS WITH A RISING ALPHA, AND NOTHING ELSE. For a fade of 56, 84 and 112 rows (the
/// 56 px fade at 100, 150 and 200 %; A7 batch 2, the architect's ruling B, it was 28 px) copied from inside a canvas (as from a panel's tile) into a band of the fade texture: every pixel's
/// colour is the canvas pixel's, unchanged; its alpha is (row + 0.5) / rows within one level (the GPU's own rounding to
/// 8 bits measured up to 0.52 of a level); nothing outside the
/// written rectangle is touched. Then the cost at 4K and 150 % (a 480 x 84 fade): GPU wall time of the encode, 60 runs.
///
/// FALSIFIER (run): `let a = (f32(p.y) + 1.0) / u.dst.z;` in list_fade.wgsl: "row 0's alpha".
#[test]
fn the_fade_is_the_glass_rows_with_a_rising_alpha() {
    if !hw_child::run_here(module_path!(), "the_fade_is_the_glass_rows_with_a_rising_alpha") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("list fade: no GPU adapter - skipping");
        return;
    };
    let (cw, ch) = (640u32, 400u32);
    let band_h = 256u32; // `glass_backdrop::FADE_BAND_H`
    let canvas = texture(&device, cw, ch, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST);
    let cb = canvas_bytes(cw, ch);
    queue.write_texture(canvas.as_image_copy(), &cb, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(cw * 4), rows_per_image: Some(ch) }, wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 });
    let mut pass = ListFade::new(&device);
    for (rows, band) in [(56u32, 0u32), (84, 1), (112, 2)] {
        let target = texture(&device, 2048, 3 * band_h, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let src = [37u32, 211u32, 480u32, rows];
        let dst = [0u32, band * band_h];
        let mut enc = device.create_command_encoder(&Default::default());
        pass.encode(&queue, &mut enc, &canvas, src, &target, dst).expect("the fade");
        queue.submit([enc.finish()]);
        let out = read(&device, &queue, &target);
        for y in 0..3 * band_h {
            for x in 0..2048u32 {
                let o = ((y * 2048 + x) * 4) as usize;
                let inside = x < src[2] && y >= dst[1] && y < dst[1] + rows;
                if !inside {
                    assert_eq!(&out[o..o + 4], &[0, 0, 0, 0], "{rows}: ({x}, {y}) outside the fade is untouched");
                    continue;
                }
                let r = y - dst[1];
                let c = (((src[1] + r) * cw + src[0] + x) * 4) as usize;
                assert_eq!(&out[o..o + 3], &cb[c..c + 3], "{rows}: ({x}, {y}) the glass's colour, unchanged");
                let want = row_alpha(r, rows) * 255.0;
                assert!((f32::from(out[o + 3]) - want).abs() <= 1.0 + 1e-3, "{rows}: row {r}'s alpha {} against {want}", out[o + 3]);
            }
        }
    }
    // The cost: a fade as wide as Settings' list at 4K and 150 % (320 x 1.5 = 480 px, 84 rows), each encode submitted
    // and waited for alone (so the time includes a submit and a wait, an upper bound for the work inside the panel's
    // own encode).
    let target = texture(&device, 2048, 3 * band_h, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT);
    let mut t = Vec::new();
    for _ in 0..60 {
        let t0 = std::time::Instant::now();
        let mut enc = device.create_command_encoder(&Default::default());
        pass.encode(&queue, &mut enc, &canvas, [0, 0, 480, 84], &target, [0, 0]).expect("the fade");
        queue.submit([enc.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        t.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    t.sort_by(|a, b| a.total_cmp(b));
    eprintln!("A7-LIST-FADE 480 x 84: encode + submit + wait ms p50 {:.3} p95 {:.3}", t[30], t[57]);
}

/// B4 (19 November 2026; the owner: "use a soft falloff for the top too"): A LIST'S TOP EDGE IS ITS BOTTOM EDGE
/// MIRRORED, WRITTEN IN THE SAME PASS. For 56, 84 and 112 rows (56 px at 100, 150 and 200 %), the bottom strip (rows of
/// the canvas low in the tile) into band `b` and the top strip (rows high in the tile) into band `b + 3` of a six-band
/// fade texture, in one `encode_strips`: every pixel's colour is its own strip's canvas pixel, unchanged; the bottom
/// strip's alpha is (row + 0.5) / rows, the top strip's the same mirrored, (rows - row - 0.5) / rows, each within one
/// level; nothing else is touched. Then the cost of the two strips against the bottom one alone (480 x 84, 60 runs).
///
/// FALSIFIERS (run, list_fade.wgsl): the top strip's ramp not mirrored (`let r = f32(p.y);`): "top row 0's alpha";
/// its rows read from the scratch's first row (`textureLoad(src, p, 0)`): "the top strip's colour".
#[test]
fn the_top_edge_is_the_bottom_edge_mirrored_in_the_same_pass() {
    if !hw_child::run_here(module_path!(), "the_top_edge_is_the_bottom_edge_mirrored_in_the_same_pass") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("list fade: no GPU adapter - skipping");
        return;
    };
    let (cw, ch) = (640u32, 400u32);
    let band_h = 256u32; // `glass_backdrop::FADE_BAND_H`
    let canvas = texture(&device, cw, ch, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST);
    let cb = canvas_bytes(cw, ch);
    queue.write_texture(canvas.as_image_copy(), &cb, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(cw * 4), rows_per_image: Some(ch) }, wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 });
    let mut pass = ListFade::new(&device);
    for (rows, band) in [(56u32, 0u32), (84, 1), (112, 2)] {
        let target = texture(&device, 2048, 6 * band_h, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let bottom = Strip { src: [37, 211, 480, rows], dst: [0, band * band_h], top: false };
        let top = Strip { src: [37, 9, 480, rows], dst: [0, (band + 3) * band_h], top: true };
        let mut enc = device.create_command_encoder(&Default::default());
        pass.encode_strips(&queue, &mut enc, &canvas, &target, &[bottom, top]).expect("the two strips");
        queue.submit([enc.finish()]);
        let out = read(&device, &queue, &target);
        for y in 0..6 * band_h {
            for x in 0..2048u32 {
                let o = ((y * 2048 + x) * 4) as usize;
                let strip = [bottom, top].into_iter().find(|s| x < s.src[2] && y >= s.dst[1] && y < s.dst[1] + rows);
                let Some(s) = strip else {
                    assert_eq!(&out[o..o + 4], &[0, 0, 0, 0], "{rows}: ({x}, {y}) outside both strips is untouched");
                    continue;
                };
                let r = y - s.dst[1];
                let c = (((s.src[1] + r) * cw + s.src[0] + x) * 4) as usize;
                let what = if s.top { "the top strip's" } else { "the bottom strip's" };
                assert_eq!(&out[o..o + 3], &cb[c..c + 3], "{rows}: ({x}, {y}) {what} colour, the glass's unchanged");
                let want = if s.top { top_row_alpha(r, rows) } else { row_alpha(r, rows) } * 255.0;
                let name = if s.top { "top row" } else { "bottom row" };
                assert!((f32::from(out[o + 3]) - want).abs() <= 1.0 + 1e-3, "{rows}: {name} {r}'s alpha {} against {want}", out[o + 3]);
            }
        }
    }
    let target = texture(&device, 2048, 6 * band_h, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT);
    let mut time = |strips: &[Strip]| {
        let mut t = Vec::new();
        for _ in 0..60 {
            let t0 = std::time::Instant::now();
            let mut enc = device.create_command_encoder(&Default::default());
            pass.encode_strips(&queue, &mut enc, &canvas, &target, strips).expect("the fade");
            queue.submit([enc.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            t.push(t0.elapsed().as_secs_f64() * 1e3);
        }
        t.sort_by(|a, b| a.total_cmp(b));
        (t[30], t[57])
    };
    let one = time(&[Strip { src: [0, 300, 480, 84], dst: [0, 0], top: false }]);
    let two = time(&[Strip { src: [0, 300, 480, 84], dst: [0, 0], top: false }, Strip { src: [0, 0, 480, 84], dst: [0, 3 * band_h], top: true }]);
    eprintln!("B4-LIST-FADE 480 x 84: bottom alone p50 {:.3} p95 {:.3} ms; bottom and top in one pass p50 {:.3} p95 {:.3} ms (encode + submit + wait)", one.0, one.1, two.0, two.1);
}
