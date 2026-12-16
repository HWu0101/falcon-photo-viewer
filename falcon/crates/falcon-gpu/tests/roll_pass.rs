//! Generated cells only; the app's limits, never the adapter's larger defaults.
#[path = "../../test-support/hw_child.rs"]
mod hw_child;
#[path = "roll_pass/new_glow.rs"]
mod new_glow; // the blue glow on new photos
use falcon_gpu::roll::{Instance, RollRenderer, Style};
use std::{sync::Arc, time::Instant};

fn device(timestamps: bool) -> Option<(wgpu::Device, wgpu::Queue)> {
    let inst = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let features = if timestamps {
        adapter.features() & wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    };
    let limits = falcon_gpu::app_device_limits(&adapter.limits());
    let (d, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features,
        required_limits: limits,
        ..Default::default()
    }))
    .expect("app device");
    d.on_uncaptured_error(Arc::new(|e| panic!("roll GPU validation: {e}")));
    eprintln!(
        "roll adapter={:?}; app limits: storage={}, uniform={}, layers={}; timestamp feature={:?}",
        adapter.get_info(),
        d.limits().max_storage_buffers_per_shader_stage,
        d.limits().max_uniform_buffer_binding_size,
        d.limits().max_texture_array_layers,
        features
    );
    Some((d, q))
}

fn pages(d: &wgpu::Device, q: &wgpu::Queue) -> wgpu::Texture {
    let t = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("generated roll pages"),
        size: wgpu::Extent3d {
            width: 128,
            height: 128,
            depth_or_array_layers: 2,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for z in 0..2 {
        let bytes: Vec<_> = (0..128 * 128)
            .flat_map(|_| if z == 0 { [220, 40, 80, 255] } else { [30, 170, 230, 255] })
            .collect();
        q.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z },
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(512),
                rows_per_image: Some(128),
            },
            wgpu::Extent3d {
                width: 128,
                height: 128,
                depth_or_array_layers: 1,
            },
        );
    }
    t
}

fn mapped(d: &wgpu::Device, b: &wgpu::Buffer) -> Vec<u8> {
    let (tx, rx) = std::sync::mpsc::channel();
    b.map_async(wgpu::MapMode::Read, .., move |r| {
        tx.send(r).unwrap();
    });
    d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let v = b.get_mapped_range(..).to_vec();
    b.unmap();
    v
}
fn read(d: &wgpu::Device, q: &wgpu::Queue, t: &wgpu::Texture) -> Vec<u8> {
    let pitch = (t.width() * 4).div_ceil(256) * 256;
    let b = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(pitch) * u64::from(t.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = d.create_command_encoder(&Default::default());
    e.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &b,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(t.height()),
            },
        },
        t.size(),
    );
    q.submit([e.finish()]);
    mapped(d, &b)
        .chunks(pitch as usize)
        .flat_map(|r| r[..t.width() as usize * 4].iter().copied())
        .collect()
}
fn distance(p: [f32; 2], half: [f32; 2], r: f32) -> f32 {
    let x = p[0].abs() - half[0] + r;
    let y = p[1].abs() - half[1] + r;
    x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - r
}
fn cpu(i: &Instance, x: f32, y: f32, scale: f32) -> [u8; 4] {
    let rgb = if i.layer == 0 { [220., 40., 80.] } else { [30., 170., 230.] };
    cpu_colour(i, x, y, scale, rgb)
}
fn cpu_colour(i: &Instance, x: f32, y: f32, scale: f32, rgb: [f32; 3]) -> [u8; 4] {
    cpu_fill(i, x, y, scale, rgb, [0., 0., 0., 0.32])
}
fn cpu_fill(i: &Instance, x: f32, y: f32, scale: f32, rgb: [f32; 3], fill: [f32; 4]) -> [u8; 4] {
    let p = [x - i.cell[0], y - i.cell[1]];
    let half = [i.cell[2] * 0.5, i.cell[3] * 0.5];
    let corner = match i.kind { 1 => 6., 2 => 8., _ => 4. };
    let r = (corner * scale).min(half[0]).min(half[1]);
    let cov = (0.5 - distance([p[0] - half[0], p[1] - half[1]], half, r)).clamp(0., 1.);
    let mut c = [fill[0] * fill[3], fill[1] * fill[3], fill[2] * fill[3], fill[3]];
    if i.state > 0 {
        let a = (p[0] - i.photo[0]).min(i.photo[0] + i.photo[2] - p[0]) + 0.5;
        let b = (p[1] - i.photo[1]).min(i.photo[1] + i.photo[3] - p[1]) + 0.5;
        let a = a.clamp(0., 1.) * b.clamp(0., 1.);
        for j in 0..3 { c[j] = rgb[j] / 255. * a + c[j] * (1. - a); }
        c[3] = a + c[3] * (1. - a);
    }
    if i.current != 0 {
        let b = 2. * scale;
        let a = (1. - (0.5 - distance([p[0] - half[0], p[1] - half[1]], [half[0] - b, half[1] - b], (r - b).max(0.))).clamp(0., 1.)) * i.outline_opacity;
        let accent = Style::default().accent;
        for j in 0..4 {
            c[j] = accent[j] * a + c[j] * (1. - a);
        }
    }
    if cov == 0. {
        return [0; 4];
    }
    [
        (c[0] / c[3] * 255.).round() as u8,
        (c[1] / c[3] * 255.).round() as u8,
        (c[2] / c[3] * 255.).round() as u8,
        (c[3] * cov * 255.).round() as u8,
    ]
}

/// Falsifiers: remove current outline, change side alpha .32 to .8, or force every layer to zero.
/// Fractional positions and 100–200% scale exercise the actual rounded edge, not just tile centres.
#[test]
fn generated_cells_match_cpu_reference() {
    if !hw_child::run_here(module_path!(), "generated_cells_match_cpu_reference") {
        return;
    }
    let Some((d, q)) = device(false) else {
        eprintln!("SKIP no adapter");
        return;
    };
    let tex = pages(&d, &q);
    let view = tex.create_view(&Default::default());
    let mut roll = RollRenderer::new(&d);
    let binding = roll.bind_pages(&view);
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let cells: Vec<_> = (0..6)
            .map(|n| Instance {
                cell: [5.25 + (n % 3) as f32 * 90., 5.5 + (n / 3) as f32 * 90., 74., 72.],
                photo: [7., 17., 60., 38.],
                uv: [0., 0., 1., 1.],
                layer: n % 2,
                state: n % 3,
                current: u32::from(n > 2),
                tier: n % 2,
                ..Default::default()
            })
            .collect();
        let mut enc = d.create_command_encoder(&Default::default());
        let out = roll
            .encode(
                &q,
                &mut enc,
                [288, 192],
                Style { scale, ..Default::default() },
                &cells,
                [Some(&binding), Some(&binding), None, None],
            )
            .unwrap()
            .clone();
        q.submit([enc.finish()]);
        let actual = read(&d, &q, &out);
        let mut worst = 0u8;
        for y in 0..192 {
            for x in 0..288 {
                let expected = cells
                    .iter()
                    .map(|i| cpu(i, x as f32 + 0.5, y as f32 + 0.5, scale))
                    .find(|p| p[3] > 0)
                    .unwrap_or([0; 4]);
                for j in 0..4 {
                    worst = worst.max(actual[(y * 288 + x) * 4 + j].abs_diff(expected[j]));
                }
            }
        }
        assert!(
            worst <= 2,
            "CPU/GPU max channel error {worst} at scale {scale} (tolerance 2/255 for UNORM rounding)"
        );
    }
}

/// Falsifier: read every badge from glyph entry zero. Distinct artwork also checks the atlas UVs,
/// flag/reject/rating coexistence and the absence of a blank corner slot for a lone active mark.
#[test]
fn marks_sample_the_supplied_glyph_page() {
    if !hw_child::run_here(module_path!(), "marks_sample_the_supplied_glyph_page") {
        return;
    }
    let Some((d, q)) = device(false) else {
        return;
    };
    use falcon_gpu::roll_pages::{BadgeImage, GlyphPage};
    let colours: [[u8; 4]; 9] = std::array::from_fn(|n| [20 + n as u8 * 25, 220 - n as u8 * 25, 45 + n as u8 * 20, 255]);
    let bytes: [Vec<u8>; 9] = std::array::from_fn(|n| (0..if n < 2 { 18 * 18 } else { 12 * 18 }).flat_map(|_| colours[n]).collect());
    let glyphs = GlyphPage::new(
        &d,
        &q,
        std::array::from_fn(|n| BadgeImage {
            size: [if n < 2 { 18 } else { 12 }, 18],
            logical_size: [if n < 2 { 18. } else { 12. }, 18.],
            rgba: &bytes[n],
        }),
    )
    .unwrap();
    let tex = pages(&d, &q);
    let mut roll = RollRenderer::new(&d);
    let bind = roll.bind_pages_with_glyphs(&tex.create_view(&Default::default()), &glyphs);
    for scale in [1., 1.5, 2.] {
        for marks in [0u32, 8, 16, 8 | 16, 1, 2 | 8, 3 | 16, 4 | 8 | 16, 5 | 8] {
            let i = Instance {
                cell: [0., 0., 160. * scale, 64. * scale],
                photo: [0., 0., 160. * scale, 64. * scale],
                uv: [0., 0., 1., 1.],
                state: 2,
                marks,
                ..Default::default()
            };
            let mut enc = d.create_command_encoder(&Default::default());
            let w = (160. * scale) as u32;
            let h = (64. * scale) as u32;
            let tex = roll
                .encode(
                    &q,
                    &mut enc,
                    [w, h],
                    Style { scale, ..Default::default() },
                    &[i],
                    [Some(&bind), None, None, None],
                )
                .unwrap()
                .clone();
            q.submit([enc.finish()]);
            let image = read(&d, &q, &tex);
            let mut right = w as f32 - 4. * scale;
            for (yes, n) in [(marks & 16 != 0, 1), (marks & 8 != 0, 0), (marks & 7 != 0, (marks & 7) as usize + 1)] {
                if !yes {
                    continue;
                }
                let width = if n < 2 { 18. } else { 12. };
                let x = (right - width * scale * 0.5) as usize;
                let y = (13. * scale) as usize;
                assert_eq!(&image[(y * w as usize + x) * 4..(y * w as usize + x) * 4 + 4], &colours[n]);
                right -= (width + 4.) * scale;
            }
            // The photo away from badges keeps its original colour.
            let p = ((h as usize - 10) * w as usize + 10) * 4;
            assert_eq!(&image[p..p + 4], &[220, 40, 80, 255]);
        }
    }
}

/// Falsifiers: use a square bound for entry 7, move it to the top, omit entry 8,
/// or let a cloud tile sample retained photo pixels. Review marks coexist with both states.
#[test]
fn timeline_glyphs_have_their_own_bounds_and_cloud_hides_retained_pixels() {
    if !hw_child::run_here(module_path!(), "timeline_glyphs_have_their_own_bounds_and_cloud_hides_retained_pixels") { return; }
    let Some((d, q)) = device(false) else { return; };
    use falcon_gpu::roll_pages::{BadgeImage, GlyphPage, GLYPH_COUNT};
    let dimensions: [[u32; 2]; GLYPH_COUNT] = std::array::from_fn(|n| match n { 7 => [49, 16], 8 => [22, 22], _ => [18, 18] });
    let colours: [[u8; 4]; GLYPH_COUNT] = std::array::from_fn(|n| [20 + n as u8 * 25, 220 - n as u8 * 20, 45 + n as u8 * 20, 255]);
    let bytes: [Vec<u8>; GLYPH_COUNT] = std::array::from_fn(|n| colours[n].repeat((dimensions[n][0] * dimensions[n][1]) as usize));
    let glyphs = GlyphPage::new(&d, &q, std::array::from_fn(|n| BadgeImage {
        size: dimensions[n], logical_size: dimensions[n].map(|v| v as f32), rgba: &bytes[n],
    })).unwrap();
    let photos = pages(&d, &q);
    let mut pass = RollRenderer::new(&d);
    let binding = pass.bind_pages_with_glyphs(&photos.create_view(&Default::default()), &glyphs);
    for scale in [1.0f32, 1.5] {
        for glass in [false, true] {
            for date_state in [1, 2] {
                let (w, h) = ((160. * scale) as u32, (64. * scale) as u32);
                let fill = if glass { [0., 0., 0., 0.32] } else { [0.1, 0.2, 0.3, 1.] };
                let i = Instance { cell: [0., 0., w as f32, h as f32], photo: [0., 0., w as f32, h as f32],
                    uv: [0., 0., 1., 1.], state: 2, marks: 8, date_state, ..Default::default() };
                let mut enc = d.create_command_encoder(&Default::default());
                let target = pass.encode(&q, &mut enc, [w, h], Style { scale, cell_fill: fill, ..Default::default() }, &[i], [Some(&binding), None, None, None]).unwrap().clone();
                q.submit([enc.finish()]);
                let image = read(&d, &q, &target);
                let at = |x: f32, y: f32| {
                    let p = (((y * scale) as usize) * w as usize + (x * scale) as usize) * 4;
                    &image[p..p + 4]
                };
                assert_eq!(at(147., 13.), colours[0], "the review flag survives the date glyph");
                if date_state == 1 {
                    assert_eq!(at(5., 45.), colours[7], "file-date mark begins four px from left, sixteen high");
                    assert_eq!(at(51., 59.), colours[7], "the label is wider than eighteen px");
                    assert_eq!(at(54., 59.), [220, 40, 80, 255], "four px below/right is still the picture");
                    assert_eq!(at(10., 10.), [220, 40, 80, 255]);
                } else {
                    assert_eq!(at(80., 32.), colours[8], "cloud is centred");
                    let expected = fill.map(|v| (v * 255.).round() as u8);
                    assert!(at(20., 40.).iter().zip(expected).all(|(a,b)| a.abs_diff(b) <= 1), "retained picture does not cover the cloud tile's fill");
                }
            }
        }
    }
    // B5, the second job: the band at the cell's edge and its glow (`band`, `edge`) add two aligned rectangles; the
    // glows' colours (a new photo's glow is blue, `glows`) one word.
    assert_eq!(std::mem::size_of::<Instance>(), 132, "the card partition adds one aligned rectangle; the band and its glow two more; the glows' colours a word");
}

/// Manual measurement through the production pass. Ignored in the normal suite to avoid comparing
/// timings while its other tests compete for the GPU. No timing assertion: record and interpret the
/// distribution. Geometry is rebuilt each frame, just as scrolling changes every instance.
#[test]
#[ignore = "run alone for B3's 300/1300/5000-tile frame-time table"]
fn roll_frame_times() {
    let Some((d, q)) = device(true) else {
        panic!("benchmark needs a GPU");
    };
    // Distinct generated 128-pixel cells, not thousands of samples of two cache-hot pixels.
    // 20 x 2048-square layers = 320 MiB; only 5000 cells are displayed, with no file I/O.
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("roll timing pages"),
        size: wgpu::Extent3d {
            width: 2048,
            height: 2048,
            depth_or_array_layers: 20,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for z in 0..20 {
        let pixels: Vec<u8> = (0..2048 * 2048u32)
            .flat_map(|p| {
                [
                    (p.wrapping_mul(31) ^ z) as u8,
                    ((p / 2048).wrapping_mul(7) + z) as u8,
                    (p.wrapping_mul(13) + z * 5) as u8,
                    255,
                ]
            })
            .collect();
        q.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z },
                aspect: wgpu::TextureAspect::All,
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8192),
                rows_per_image: Some(2048),
            },
            wgpu::Extent3d {
                width: 2048,
                height: 2048,
                depth_or_array_layers: 1,
            },
        );
    }
    q.submit([]);
    d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let view = tex.create_view(&Default::default());
    let mut roll = RollRenderer::new(&d);
    let artwork: Vec<u8> = (0..18 * 18).flat_map(|n| [60 + (n % 18) as u8 * 10, 120, 200, 220]).collect();
    let glyphs = falcon_gpu::roll_pages::GlyphPage::new(
        &d,
        &q,
        std::array::from_fn(|_| falcon_gpu::roll_pages::BadgeImage {
            size: [18, 18],
            logical_size: [18., 18.],
            rgba: &artwork,
        }),
    )
    .unwrap();
    let binding = roll.bind_pages_with_glyphs(&view, &glyphs);
    let ts = d.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let query = ts.then(|| {
        d.create_query_set(&wgpu::QuerySetDescriptor {
            label: None,
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        })
    });
    let resolve = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let result = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 16,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    // `chosen`: every tile chosen (its rim and its glow, a halo each, on whole pixels as the roll snaps its cells; the
    // time includes `with_glows`), the costliest frame of review 61's B3; otherwise no tile glows.
    for (count, chosen) in [300, 1300, 5000].into_iter().flat_map(|count| [(count, false), (count, true)]) {
        let cols = (count as f32 * 1.6).sqrt().ceil() as usize;
        let rows = (count as usize).div_ceil(cols);
        let (cw, ch) = (3840. / cols as f32, 2160. / rows as f32);
        let (cw, ch) = if chosen { (cw.floor(), ch.floor()) } else { (cw, ch) };
        let mut cells: Vec<_> = (0..count)
            .map(|n| Instance {
                band: if chosen { [0.97, 0.97, 0.97, 1.] } else { [0.; 4] },
                edge: if chosen { [1., 1., 0.55, 0.] } else { [0.; 4] },
                cell: [(n as usize % cols) as f32 * cw, (n as usize / cols) as f32 * ch, cw - 4., ch - 4.],
                photo: [0., 0., cw - 4., ch - 4.],
                uv: [
                    (n % 16) as f32 / 16.,
                    ((n / 16) % 16) as f32 / 16.,
                    ((n % 16) + 1) as f32 / 16.,
                    (((n / 16) % 16) + 1) as f32 / 16.,
                ],
                layer: n / 256,
                state: if n % 8 == 0 { 1 } else { 2 },
                current: u32::from(n == 0),
                marks: (n % 6)
                    | if n % 3 == 0 {
                        8
                    } else if n % 7 == 0 {
                        16
                    } else {
                        0
                    },
                ..Default::default()
            })
            .collect();
        let (mut cpu_us, mut gpu_us, mut full_us) = (Vec::new(), Vec::new(), Vec::new());
        for frame in 0..120 {
            let start = Instant::now();
            let step = if chosen { 1. } else { 0.25 };
            for i in &mut cells {
                i.cell[1] += if frame % 2 == 0 { step } else { -step };
            }
            let drawn = if chosen { falcon_gpu::roll::with_glows(&mut cells, 1.) } else { std::borrow::Cow::Borrowed(&cells[..]) };
            let mut enc = d.create_command_encoder(&Default::default());
            let stamps = query.as_ref().map(|q| wgpu::RenderPassTimestampWrites {
                query_set: q,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: Some(1),
            });
            roll.encode_measured(&q, &mut enc, [3840, 2160], Style::default(), &drawn, [Some(&binding), None, None, None], stamps)
                .unwrap();
            drop(drawn);
            if let Some(query) = &query {
                enc.resolve_query_set(query, 0..2, &resolve, 0);
                enc.copy_buffer_to_buffer(&resolve, 0, &result, 0, 16);
            }
            q.submit([enc.finish()]);
            let cpu = start.elapsed().as_secs_f64() * 1e6;
            let gpu = if ts {
                let b = mapped(&d, &result);
                (u64::from_le_bytes(b[8..16].try_into().unwrap()) - u64::from_le_bytes(b[..8].try_into().unwrap())) as f64 * q.get_timestamp_period() as f64
                    / 1000.
            } else {
                d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                f64::NAN
            };
            if frame >= 20 {
                cpu_us.push(cpu);
                gpu_us.push(gpu);
                full_us.push(start.elapsed().as_secs_f64() * 1e6);
            }
        }
        fn stats(v: &mut [f64]) -> (f64, f64) {
            v.sort_by(f64::total_cmp);
            (v[v.len() / 2], v[v.len() * 95 / 100])
        }
        eprintln!(
            "ROLL_TIMING tiles={count} chosen={chosen} size=3840x2160 warmup=20 samples=100 cpu_us(p50,p95)={:?} gpu_us={:?} complete_us={:?}",
            stats(&mut cpu_us),
            stats(&mut gpu_us),
            stats(&mut full_us)
        );
    }
}

/// Falsifier: return premultiplied output. Compose exactly as an imported straight-alpha Slint
/// image: rgb * alpha + backdrop * (1-alpha). Fractional origins, letterboxing and one-pixel gaps.
#[test]
fn roll_composites_as_straight_alpha_at_fractional_origins() {
    if !hw_child::run_here(module_path!(), "roll_composites_as_straight_alpha_at_fractional_origins") {
        return;
    }
    let Some((d, q)) = device(false) else { return };
    let tex = pages(&d, &q);
    let mut roll = RollRenderer::new(&d);
    let binding = roll.bind_pages(&tex.create_view(&Default::default()));
    for scale in [1.25, 1.5] {
        let cells: Vec<_> = (0..2)
            .map(|n| Instance {
                cell: [5.25 + n as f32 * 75., 7.3, 74., 72.],
                photo: [8.3, 15.7, 57.4, 41.2],
                uv: [0., 0., 1., 1.],
                layer: n,
                state: 2,
                ..Default::default()
            })
            .collect();
        let mut enc = d.create_command_encoder(&Default::default());
        let out = roll
            .encode(
                &q,
                &mut enc,
                [168, 96],
                Style { scale, ..Default::default() },
                &cells,
                [Some(&binding), None, None, None],
            )
            .unwrap()
            .clone();
        q.submit([enc.finish()]);
        let actual = read(&d, &q, &out);
        let mut partial = 0;
        for y in 0..96 {
            for x in 0..168 {
                let expected = cells
                    .iter()
                    .map(|i| cpu(i, x as f32 + 0.5, y as f32 + 0.5, scale))
                    .find(|p| p[3] > 0)
                    .unwrap_or([0; 4]);
                let got = &actual[(y * 168 + x) * 4..(y * 168 + x) * 4 + 4];
                if expected[3] > 0 && expected[3] < 255 {
                    partial += 1;
                }
                for (c, bg) in [80., 120., 160.].into_iter().enumerate() {
                    let composite = |p: &[u8]| f32::from(p[c]) * f32::from(p[3]) / 255. + bg * (1. - f32::from(p[3]) / 255.);
                    assert!(
                        (composite(got) - composite(&expected)).abs() <= 2.,
                        "composition at {x},{y}, scale {scale}, channel {c}: {got:?} vs {expected:?}"
                    );
                }
            }
        }
        assert!(partial > 500, "the reference includes translucent side fill and covered edges");
    }
}

/// Falsifiers: remove the five-tap soft filter, or remove the per-tap clamps. A high-contrast
/// pattern occupies only a subrectangle of a bright green page; a flat colour could catch neither.
#[test]
fn soft_preview_filters_detail_without_sampling_neighbour_cells() {
    if !hw_child::run_here(module_path!(), "soft_preview_filters_detail_without_sampling_neighbour_cells") {
        return;
    }
    let Some((d, q)) = device(false) else { return };
    let tex = pages(&d, &q);
    let colour = |x: usize, y: usize| -> [u8; 4] {
        if (16..48).contains(&x) && (16..48).contains(&y) {
            if (x + y).is_multiple_of(2) {
                [240, 20, 40, 255]
            } else {
                [20, 40, 240, 255]
            }
        } else {
            [0, 255, 0, 255]
        }
    };
    let pixels: Vec<u8> = (0..128 * 128).flat_map(|n| colour(n % 128, n / 128)).collect();
    q.write_texture(
        tex.as_image_copy(),
        &pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(512),
            rows_per_image: Some(128),
        },
        wgpu::Extent3d {
            width: 128,
            height: 128,
            depth_or_array_layers: 1,
        },
    );
    let sample = |x: f32, y: f32| -> [f32; 3] {
        let x = x.clamp(16.5, 47.5) - 0.5;
        let y = y.clamp(16.5, 47.5) - 0.5;
        let (ix, iy) = (x.floor() as usize, y.floor() as usize);
        let (fx, fy) = (x.fract(), y.fract());
        std::array::from_fn(|c| {
            f32::from(colour(ix, iy)[c]) * (1. - fx) * (1. - fy)
                + f32::from(colour(ix + 1, iy)[c]) * fx * (1. - fy)
                + f32::from(colour(ix, iy + 1)[c]) * (1. - fx) * fy
                + f32::from(colour(ix + 1, iy + 1)[c]) * fx * fy
        })
    };
    let mut roll = RollRenderer::new(&d);
    let binding = roll.bind_pages(&tex.create_view(&Default::default()));
    let cell = Instance {
        cell: [4.25, 5.3, 64., 64.],
        photo: [0., 0., 64., 64.],
        uv: [0.125, 0.125, 0.375, 0.375],
        state: 1,
        ..Default::default()
    };
    let mut enc = d.create_command_encoder(&Default::default());
    let out = roll
        .encode(&q, &mut enc, [80, 80], Style::default(), &[cell], [Some(&binding), None, None, None])
        .unwrap()
        .clone();
    q.submit([enc.finish()]);
    let actual = read(&d, &q, &out);
    let mut soft_differs = 0;
    for y in 0..80 {
        for x in 0..80 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let u = (16. + (px - cell.cell[0]) * 0.5).clamp(16.5, 47.5);
            let v = (16. + (py - cell.cell[1]) * 0.5).clamp(16.5, 47.5);
            let centre = sample(u, v);
            let taps = [sample(u + 0.75, v), sample(u - 0.75, v), sample(u, v + 0.75), sample(u, v - 0.75)];
            let softened = std::array::from_fn(|c| (4. * centre[c] + taps.iter().map(|t| t[c]).sum::<f32>()) / 8.);
            let expected = cpu_colour(&cell, px, py, 1., softened);
            let sharp = cpu_colour(&cell, px, py, 1., centre);
            if expected[3] > 240 && expected[0].abs_diff(sharp[0]) > 10 {
                soft_differs += 1;
            }
            for c in 0..4 {
                assert!(actual[(y * 80 + x) * 4 + c].abs_diff(expected[c]) <= 2, "soft sample at{x},{y}, channel{c}");
            }
        }
    }
    assert!(soft_differs > 100, "textured pixels actually distinguish soft from sharp");
}

/// Falsifier: keep the shader's old hard-coded black32% fill. Also exercises straight-alpha
/// conversion with a translucent coloured fill, beneath pictures and outside them.
#[test]
fn caller_cell_fill_matches_cpu_reference() {
    if !hw_child::run_here(module_path!(), "caller_cell_fill_matches_cpu_reference") { return; }
    let Some((d, q)) = device(false) else { return; };
    let tex = pages(&d, &q);
    let mut roll = RollRenderer::new(&d);
    let binding = roll.bind_pages(&tex.create_view(&Default::default()));
    for fill in [[20./255., 20./255., 20./255., 1.], [0.4, 0.2, 0.1, 0.5]] {
        let cells: Vec<_> = (0..3).map(|n| Instance {
            cell: [5.25 + n as f32 * 90., 5.5, 74., 72.], photo: [7., 17., 60., 38.],
            uv: [0., 0., 1., 1.], state: n, current: u32::from(n == 2), ..Default::default()
        }).collect();
        let mut enc = d.create_command_encoder(&Default::default());
        let out = roll.encode(&q, &mut enc, [288, 96], Style { cell_fill: fill, ..Default::default() },
            &cells, [Some(&binding), None, None, None]).unwrap().clone();
        q.submit([enc.finish()]);
        let actual = read(&d, &q, &out);
        let mut worst = 0;
        for y in 0..96 { for x in 0..288 {
            let expected = cells.iter().map(|i| cpu_fill(i, x as f32 + 0.5, y as f32 + 0.5, 1., [220.,40.,80.], fill))
                .find(|p| p[3] > 0).unwrap_or([0;4]);
            for j in 0..4 { worst = worst.max(actual[(y*288+x)*4+j].abs_diff(expected[j])); }
        }}
        assert!(worst <= 2, "caller fill differs from CPU by {worst}/255");
    }
}

fn card_pages(d: &wgpu::Device, q: &wgpu::Queue, side: u32, green_first: bool) -> wgpu::Texture {
    let t = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("generated card pictures"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 2,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for layer in 0..2 {
        let pixels: Vec<_> = (0..side * side)
            .flat_map(|n| {
                if layer == 1 {
                    [30, 170, 230, 255]
                } else if green_first {
                    [40, 220, 90, 255]
                }
                // A panoramic source has a broad blue centre and red/green sides. Only a centre crop
                // fills a month's extreme left/right with blue; a fit or stretched full UV cannot.
                else if n % side < side / 4 {
                    [220, 40, 80, 255]
                } else if n % side >= side * 3 / 4 {
                    [40, 220, 90, 255]
                } else {
                    [30, 170, 230, 255]
                }
            })
            .collect();
        q.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 4),
                rows_per_image: Some(side),
            },
            wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
    }
    t
}

/// Falsifiers: contain instead of cover, square/individually rounded year pictures, omit a gap,
/// hard-code one tier binding, draw marks on cards, or ignore outline opacity. The reference
/// uses the approved dimensions rather than reading the shader's partition coordinates back.
#[test]
fn timeline_cards_crop_fill_and_share_one_rounded_frame_across_tiers() {
    if !hw_child::run_here(
        module_path!(),
        "timeline_cards_crop_fill_and_share_one_rounded_frame_across_tiers",
    ) {
        return;
    }
    let Some((d, q)) = device(false) else {
        return;
    };
    use falcon_gpu::roll::{cover_uv, year_card_parts, MONTH_CARD, YEAR_CARD};
    let medium = card_pages(&d, &q, 512, true);
    let large = card_pages(&d, &q, 1024, false);
    let artwork = [250u8, 10, 240, 255].repeat(18 * 18);
    let glyphs = falcon_gpu::roll_pages::GlyphPage::new(
        &d,
        &q,
        std::array::from_fn(|_| falcon_gpu::roll_pages::BadgeImage {
            size: [18, 18],
            logical_size: [18., 18.],
            rgba: &artwork,
        }),
    )
    .unwrap();
    let mut roll = RollRenderer::new(&d);
    let small_binding =
        roll.bind_pages_with_glyphs(&medium.create_view(&Default::default()), &glyphs);
    let big_binding = roll.bind_pages_with_glyphs(&large.create_view(&Default::default()), &glyphs);
    for scale in [1.0f32, 1.5] {
        let parts = year_card_parts([784. * scale, 396. * scale], scale);
        assert_eq!(parts[0].photo, [0., 0., 528. * scale, 396. * scale]);
        assert_eq!(
            parts[1].photo,
            [532. * scale, 0., 252. * scale, 196. * scale]
        );
        assert_eq!(
            parts[2].photo,
            [532. * scale, 200. * scale, 252. * scale, 196. * scale]
        );
        for fill in [[0., 0., 0., 0.32], [20. / 255., 20. / 255., 20. / 255., 1.]] {
            for kind in [MONTH_CARD, YEAR_CARD] {
                for (current, state) in [(0, 2), (1, 2), (0, 0)] {
                    let size = if kind == MONTH_CARD {
                        [388. * scale, 258. * scale]
                    } else {
                        [784. * scale, 396. * scale]
                    };
                    let cell = [4., 4., size[0], size[1]];
                    let base = Instance {
                        cell,
                        kind,
                        current,
                        outline_opacity: 0.4,
                        // These are deliberately populated: card drawing must suppress them.
                        marks: 8 | 16 | 5,
                        date_state: 1,
                        state,
                        ..Default::default()
                    };
                    let cells: Vec<_> = if kind == MONTH_CARD {
                        vec![Instance {
                            photo: [0., 0., size[0], size[1]],
                            uv: cover_uv([0., 0., 1., 0.25], [1024, 256], size),
                            tier: 3,
                            ..base
                        }]
                    } else {
                        parts
                            .iter()
                            .enumerate()
                            .map(|(n, p)| Instance {
                                photo: p.photo,
                                clip: p.clip,
                                // Left is blue from the 1024 page, top green and bottom blue from 512.
                                uv: [0., 0., 1., 1.],
                                tier: if n == 0 { 3 } else { 2 },
                                layer: u32::from(n != 1),
                                state: if state == 0 {
                                    0
                                } else if n == 1 {
                                    1
                                } else {
                                    2
                                },
                                ..base
                            })
                            .collect()
                    };
                    let output_size = [size[0] as u32 + 8, size[1] as u32 + 8];
                    let mut enc = d.create_command_encoder(&Default::default());
                    let out = roll
                        .encode(
                            &q,
                            &mut enc,
                            output_size,
                            Style {
                                scale,
                                cell_fill: fill,
                                ..Default::default()
                            },
                            &cells,
                            [None, None, Some(&small_binding), Some(&big_binding)],
                        )
                        .unwrap()
                        .clone();
                    q.submit([enc.finish()]);
                    let actual = read(&d, &q, &out);
                    let mut worst = 0;
                    for y in 0..output_size[1] {
                        for x in 0..output_size[0] {
                            let px = x as f32 + 0.5;
                            let py = y as f32 + 0.5;
                            let local = [px - 4., py - 4.];
                            let n = if kind == MONTH_CARD || local[0] < 532. * scale {
                                0
                            } else if local[1] < 200. * scale {
                                1
                            } else {
                                2
                            };
                            let colour = if kind == YEAR_CARD && n == 1 {
                                [40., 220., 90.]
                            } else {
                                [30., 170., 230.]
                            };
                            let expected = cpu_fill(&cells[n], px, py, scale, colour, fill);
                            let at = ((y * output_size[0] + x) * 4) as usize;
                            for c in 0..4 {
                                worst = worst.max(actual[at + c].abs_diff(expected[c]));
                            }
                        }
                    }
                    assert!(
                        worst <= 2,
                        "card kind={kind} current={current} scale={scale}: max error {worst}"
                    );
                }
            }
        }
    }
}

/// Falsifiers: keep the tile's 22 px cloud, sample retained covers, or use straight-alpha
/// multiplication on a premultiplied rendered glyph. Both atlas encodings are exercised.
#[test]
fn timeline_cloud_cards_use_thirty_pixel_glyph_and_never_retained_cover_pixels() {
    if !hw_child::run_here(
        module_path!(),
        "timeline_cloud_cards_use_thirty_pixel_glyph_and_never_retained_cover_pixels",
    ) {
        return;
    }
    let Some((d, q)) = device(false) else {
        return;
    };
    use falcon_gpu::{
        roll::{MONTH_CARD, YEAR_CARD},
        roll_pages::{BadgeImage, GlyphPage, RenderedGlyph, GLYPH_COUNT},
    };
    let source = pages(&d, &q);
    let cloud = [100u8, 180, 220, 128];
    let bytes = cloud.repeat(22 * 22);
    let glyphs = GlyphPage::new(
        &d,
        &q,
        std::array::from_fn(|_| BadgeImage {
            size: [22, 22],
            logical_size: [22., 22.],
            rgba: &bytes,
        }),
    )
    .unwrap();
    let sheet = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("rendered cloud glyph"),
        size: wgpu::Extent3d {
            width: 22,
            height: 22,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let premultiplied = [50u8, 90, 110, 128].repeat(22 * 22);
    q.write_texture(
        sheet.as_image_copy(),
        &premultiplied,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(88),
            rows_per_image: Some(22),
        },
        sheet.size(),
    );
    let rendered = GlyphPage::from_rendered(
        &d,
        &sheet,
        std::array::from_fn::<_, GLYPH_COUNT, _>(|_| RenderedGlyph {
            origin: [0, 0],
            size: [22, 22],
            logical_size: [22., 22.],
        }),
    );
    let mut roll = RollRenderer::new(&d);
    for atlas in [&glyphs, &rendered] {
        let binding = roll.bind_pages_with_glyphs(&source.create_view(&Default::default()), atlas);
        for scale in [1.0f32, 1.5] {
            for fill in [[0., 0., 0., 0.32], [20. / 255., 20. / 255., 20. / 255., 1.]] {
                for kind in [MONTH_CARD, YEAR_CARD] {
                    let size = if kind == MONTH_CARD {
                        [388. * scale, 258. * scale]
                    } else {
                        [784. * scale, 396. * scale]
                    };
                    let cell = Instance {
                        cell: [0., 0., size[0], size[1]],
                        photo: [0., 0., size[0], size[1]],
                        clip: [0., 0., size[0], size[1]],
                        uv: [0., 0., 1., 1.],
                        kind,
                        state: 2,
                        date_state: 2,
                        marks: 8 | 5,
                        ..Default::default()
                    };
                    let mut enc = d.create_command_encoder(&Default::default());
                    let out = roll
                        .encode(
                            &q,
                            &mut enc,
                            size.map(|v| v as u32),
                            Style {
                                scale,
                                cell_fill: fill,
                                ..Default::default()
                            },
                            &[cell],
                            [Some(&binding), None, None, None],
                        )
                        .unwrap()
                        .clone();
                    q.submit([enc.finish()]);
                    let image = read(&d, &q, &out);
                    let left = ((size[0] - 30. * scale) * 0.5).floor() as u32;
                    let top = ((size[1] - 30. * scale) * 0.5).floor() as u32;
                    for y in 0..out.height() {
                        for x in 0..out.width() {
                            let mut reference = cell;
                            reference.state = 0;
                            let mut expected = cpu_fill(
                                &reference,
                                x as f32 + 0.5,
                                y as f32 + 0.5,
                                scale,
                                [0.; 3],
                                fill,
                            );
                            if (left..left + (30. * scale) as u32).contains(&x)
                                && (top..top + (30. * scale) as u32).contains(&y)
                            {
                                let alpha = 128. / 255.;
                                let a = alpha + fill[3] * (1. - alpha);
                                for c in 0..3 {
                                    expected[c] = ((f32::from(cloud[c]) / 255. * alpha
                                        + fill[c] * fill[3] * (1. - alpha))
                                        / a
                                        * 255.)
                                        .round()
                                        as u8;
                                }
                                expected[3] = (a * 255.).round() as u8;
                            }
                            let at = ((y * out.width() + x) * 4) as usize;
                            for c in 0..4 {
                                assert!(image[at + c].abs_diff(expected[c]) <= 2,
                            "cloud kind={kind} scale={scale} at {x},{y} channel {c}: {:?} expected {expected:?}", &image[at..at + 4]);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A level-zero linear lookup aliases the fine diagonal weave and the near-Nyquist rings.
/// Compare the real pass against the decode crate fitting the original directly to each size.
#[test]
fn retained_class_minifies_like_an_exact_fit() {
    if !hw_child::run_here(module_path!(), "retained_class_minifies_like_an_exact_fit") { return; }
    let (device, queue) = device(false).expect("offscreen GPU");
    let mut roll = RollRenderer::new(&device);
    let mut original = Vec::with_capacity(1024 * 1024 * 4);
    for y in 0..1024 {
        for x in 0..1024 {
            let checks = if (x / 8 + y / 11) % 2 == 0 { -52. } else { 52. };
            let (x, y) = (x as f64, y as f64);
            let phase = std::f64::consts::TAU * (x * x + y * y) / 4096.;
            original.extend([
                127. + 65. * phase.cos() + 29. * (0.09 * x).sin(),
                126. + 55. * (0.22 * x + 0.16 * y).sin() + 38. * (0.15 * y).sin(),
                130. + checks + 14. * (0.173 * x * y).cos(),
                255.,
            ].map(|v| v.round() as u8));
        }
    }
    let (class, _, _) = falcon_decode::downscale_rgba(&original, 1024, 1024, 256);
    let atlas = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("class minification reference page"),
        size: wgpu::Extent3d { width: 512, height: 256, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x: 256, y: 0, z: 0 }, ..atlas.as_image_copy() },
        &class, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(1024), rows_per_image: None },
        wgpu::Extent3d { width: 256, height: 256, depth_or_array_layers: 1 });
    let binding = roll.bind_pages(&atlas.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default()
    }));
    // At Large, draw the existing full thumbnail directly while refinement is pending.
    // Compare two presentations of the same stretched source; the 256px source is the reference.
    let draw_base = |roll: &mut RollRenderer, state| {
        let side = 338;
        let rect = [0., 0., side as f32, side as f32];
        let instance = Instance { cell: rect, photo: rect, uv: [0.5, 0., 1., 1.], state, ..Default::default() };
        let mut enc = device.create_command_encoder(&Default::default());
        let target = roll.encode(&queue, &mut enc, [side, side], Style::default(),
            &[instance], [Some(&binding), None, None, None]).unwrap().clone();
        queue.submit([enc.finish()]);
        read(&device, &queue, &target)
    };
    assert!(draw_base(&mut roll, 2) == draw_base(&mut roll, 3), "the full thumbnail must not get the soft-preview blur");

    for side in [132, 157, 183, 211, 247] {
        let rect = [0., 0., side as f32, side as f32];
        let instance = Instance { cell: rect, photo: rect, uv: [0.5, 0., 1., 1.], state: 2, ..Default::default() };
        let mut enc = device.create_command_encoder(&Default::default());
        let target = roll.encode(&queue, &mut enc, [side, side], Style::default(),
            &[instance], [Some(&binding), None, None, None]).unwrap().clone();
        queue.submit([enc.finish()]);
        let actual = read(&device, &queue, &target);
        let (reference, _, _) = falcon_decode::downscale_rgba(&original, 1024, 1024, side);
        let (mut squared, mut count) = (0., 0);
        for y in 4..side - 4 {
            for x in 4..side - 4 {
                let i = ((y * side + x) * 4) as usize;
                for c in 0..3 {
                    squared += (f64::from(actual[i+c]) - f64::from(reference[i+c])).powi(2);
                    count += 1;
                }
            }
        }
        let rms = (squared / f64::from(count)).sqrt();
        eprintln!("QUALITY45 class=256 side={side} rgb_rms={rms:.3}");
        assert!(rms < 4., "direct-fit RMS error {rms:.3}/255 at {side} px");
    }
}

/// The corner audit's finding 3 (22 November 2026): a chosen Library tile (the white band at its edge and its glow, a
/// HALO instance before it, as `roll::with_glows` sends them) at 100 to 200 % and at nine whole-pixel places of
/// the Library's 154 by 102 px tiles with their 4 px gap. Composed over a dark ground: on all four sides no pixel of
/// the first ring outside the cell is darker than the pixel beside it in the second ring (the glow falls off outward;
/// a pixel the tile's pass replaced over the glow read the bare ground, a dark line along one whole side), the left and
/// right halves mirror each other (the glow's 2 px offset down is why top and bottom are not compared), and no glow lies
/// inside the cell (every pixel the cell covers wholly is the same as the same tile drawn without its glow).
/// Falsifier: in `roll.wgsl` `fs`, return the tile's own colour at its coverage for a glowing tile too (the edge
/// pixels REPLACE the glow), or let `fs_halo` draw inside the cell.
#[test]
fn a_chosen_tiles_glow_meets_its_rim_on_every_side() {
    if !hw_child::run_here(module_path!(), "a_chosen_tiles_glow_meets_its_rim_on_every_side") {
        return;
    }
    let Some((d, q)) = device(false) else { return };
    let tex = pages(&d, &q);
    let mut roll = RollRenderer::new(&d);
    let binding = roll.bind_pages(&tex.create_view(&Default::default()));
    let ground = 28.0f32;
    let mut worst_ring = 0.0f32;
    let mut worst_mirror = 0.0f32;
    for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        let (w, h) = ((154. * scale).round(), (102. * scale).round());
        let size = [(3. * 158. * scale + 80. * scale) as u32, (3. * 106. * scale + 80. * scale) as u32];
        for n in 0..9 {
            let (x, y) = ((24. + (n % 3) as f32 * 158.) * scale, (40. + (n / 3) as f32 * 106.) * scale);
            let cell = [x.round(), y.round(), w, h];
            // The rim at rest and under the pointer (`border-select-w` 1 px with `glow-select` 55 %, the hot width 2 px
            // with 85 %).
            for (band_w, glow) in [(1.0f32, 0.55f32), (2.0, 0.85)] {
                let tile = Instance {
                    cell,
                    photo: [0., 0., w, h],
                    uv: [0., 0., 1., 1.],
                    state: 2,
                    band: [0.97, 0.97, 0.97, 1.],
                    edge: [band_w, 1., glow, 0.],
                    ..Default::default()
                };
                let halo = Instance { kind: falcon_gpu::roll::HALO, edge: [band_w, 1., glow, falcon_gpu::roll::halo_margin(scale)], ..tile };
                let plain = Instance { edge: [band_w, 1., 0., 0.], ..tile };
                let draw = |roll: &mut RollRenderer, instances: &[Instance]| {
                    let mut enc = d.create_command_encoder(&Default::default());
                    let out = roll
                        .encode(&q, &mut enc, size, Style { scale, ..Default::default() }, instances, [Some(&binding), None, None, None])
                        .unwrap()
                        .clone();
                    q.submit([enc.finish()]);
                    read(&d, &q, &out)
                };
                let glowing = draw(&mut roll, &[halo, tile]);
                let bare = draw(&mut roll, &[plain]);
                let lum = |px: &[u8], x: i32, y: i32| -> f32 {
                    let i = ((y as u32 * size[0] + x as u32) * 4) as usize;
                    let a = f32::from(px[i + 3]) / 255.;
                    f32::from(px[i + 1]) * a + ground * (1. - a)
                };
                let (cx, cy, cw, ch) = (cell[0] as i32, cell[1] as i32, cell[2] as i32, cell[3] as i32);
                let r = (4. * scale).ceil() as i32 + 2;
                let at = format!("scale {scale}, place {n}, band {band_w}");
                // The first and second ring outside each straight side.
                for t in r..ch - r {
                    let y = cy + t;
                    for (first, second, side) in [(cx - 1, cx - 2, "left"), (cx + cw, cx + cw + 1, "right")] {
                        let gap = lum(&glowing, second, y) - lum(&glowing, first, y);
                        worst_ring = worst_ring.max(gap);
                        assert!(gap <= 1.0, "{at}: the {side} side's first ring {first},{y} is {gap:.1} levels darker than its second ring");
                    }
                }
                for t in r..cw - r {
                    let x = cx + t;
                    for (first, second, side) in [(cy - 1, cy - 2, "top"), (cy + ch, cy + ch + 1, "bottom")] {
                        let gap = lum(&glowing, x, second) - lum(&glowing, x, first);
                        worst_ring = worst_ring.max(gap);
                        assert!(gap <= 1.0, "{at}: the {side} side's first ring {x},{first} is {gap:.1} levels darker than its second ring");
                    }
                }
                // Left and right mirror, the corners included, 12 real pixels out.
                let reach = (12. * scale) as i32;
                for yy in cy - reach..cy + ch + reach {
                    for k in 0..cw / 2 + reach {
                        let (left, right) = (cx + k - reach, cx + cw - 1 - k + reach);
                        let diff = (lum(&glowing, left, yy) - lum(&glowing, right, yy)).abs();
                        worst_mirror = worst_mirror.max(diff);
                        assert!(diff <= 2.0, "{at}: {left},{yy} and its mirror {right},{yy} differ by {diff:.1} levels");
                    }
                }
                // No glow inside: every pixel the cell covers wholly is the tile without its glow.
                for yy in cy + 1..cy + ch - 1 {
                    for xx in cx + 1..cx + cw - 1 {
                        let i = ((yy as u32 * size[0] + xx as u32) * 4) as usize;
                        if bare[i + 3] == 255 {
                            assert_eq!(glowing[i..i + 4], bare[i..i + 4], "{at}: the glow lies inside the cell at {xx},{yy}");
                        }
                    }
                }
            }
        }
    }
    eprintln!("CORNERS3 worst first-ring deficit {worst_ring:.2} levels, worst left/right mirror difference {worst_mirror:.2}");
}

/// Review 61's finding B3 (22 November 2026): GLOWS THAT MEET AT A TILE'S EDGE. Chosen Library tiles side by side (154
/// by 102 px, the 4 px gap, whole-pixel places, the instances as the roll sends them: `roll::with_glows`), at 100, 125,
/// 150 and 200 %: two in a row, two with one under the pointer (its stronger glow), a row of four, a block of two by
/// two, a chosen tile among tiles that are not chosen, and two rows 12 px apart (two folders' rows). Every pixel of
/// the picture is compared with the pictures of each tile drawn ALONE: where no tile lies, the glows add up as the
/// halos add them (1 less the product of what each leaves); in a pixel a tile covers in part (its rounded corners),
/// what that tile's own picture leaves open takes the other tiles' glows at that same pixel, in alpha and in colour;
/// a pixel a tile covers wholly is that tile's own, byte for byte. So a neighbour's glow never stops at a tile's edge
/// pixels (a darker seam at the corners that face the neighbour), whether that tile glows itself or not.
/// `FALCON_B3_OUT` names a folder for the enlarged pictures (the pair's and the block's meeting corners, 16 times).
/// Falsifier: in `roll.wgsl` `fs`, lay a tile's part-covered pixels over its own glow alone (BASE), or leave the
/// neighbours out of `roll::with_glows`.
#[test]
fn glows_of_neighbouring_tiles_add_up_at_a_tiles_edge_pixels() {
    if !hw_child::run_here(module_path!(), "glows_of_neighbouring_tiles_add_up_at_a_tiles_edge_pixels") {
        return;
    }
    let Some((d, q)) = device(false) else { return };
    let tex = pages(&d, &q);
    let mut roll = RollRenderer::new(&d);
    let binding = roll.bind_pages(&tex.create_view(&Default::default()));
    let out = std::env::var_os("FALCON_B3_OUT").map(std::path::PathBuf::from);
    // (column, row, extra px between the rows, glow: 0 not chosen, 0.55 chosen, 0.85 chosen under the pointer)
    type Place = (u32, u32, f32);
    let layouts: [(&str, f32, &[Place]); 6] = [
        ("two", 0., &[(0, 0, 0.55), (1, 0, 0.55)]),
        ("two, one under the pointer", 0., &[(0, 0, 0.55), (1, 0, 0.85)]),
        ("a row of four", 0., &[(0, 0, 0.55), (1, 0, 0.55), (2, 0, 0.55), (3, 0, 0.55)]),
        ("two by two", 0., &[(0, 0, 0.55), (1, 0, 0.55), (0, 1, 0.55), (1, 1, 0.55)]),
        ("one chosen among others", 0., &[(0, 0, 0.), (1, 0, 0.55), (2, 0, 0.), (1, 1, 0.), (0, 1, 0.)]),
        ("rows 12 px apart", 8., &[(0, 0, 0.55), (0, 1, 0.55), (1, 1, 0.85)]),
    ];
    let mut worst_edge = 0.0f32;
    let mut worst_open = 0.0f32;
    let mut lost: Vec<String> = Vec::new();
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        let (w, h, gap) = ((154. * scale).round(), (102. * scale).round(), (4. * scale).round());
        let (x0, y0) = ((40. * scale).round(), (40. * scale).round());
        let size = [(x0 * 2. + 4. * (w + gap)) as u32, (y0 * 2. + 2. * (h + gap) + (8. * scale).round()) as u32];
        let mut draw = |instances: &mut [Instance]| {
            let mut enc = d.create_command_encoder(&Default::default());
            let all = falcon_gpu::roll::with_glows(instances, scale);
            let out = roll
                .encode(&q, &mut enc, size, Style { scale, ..Default::default() }, &all, [Some(&binding), None, None, None])
                .unwrap()
                .clone();
            q.submit([enc.finish()]);
            read(&d, &q, &out)
        };
        for (name, extra, places) in layouts {
            let tiles: Vec<Instance> = places.iter().map(|&(col, row, glow)| {
                let cell = [x0 + col as f32 * (w + gap), y0 + row as f32 * (h + gap + (extra * scale).round()), w, h];
                let chosen = glow > 0.;
                Instance {
                    cell,
                    photo: [0., 0., w, h],
                    uv: [0., 0., 1., 1.],
                    state: 2,
                    band: if chosen { [0.97, 0.97, 0.97, 1.] } else { [0.; 4] },
                    edge: if chosen { [if glow > 0.6 { 2. } else { 1. }, 1., glow, 0.] } else { [0.; 4] },
                    ..Default::default()
                }
            }).collect();
            let together = draw(&mut tiles.clone());
            let alone: Vec<Vec<u8>> = tiles.iter().map(|t| draw(&mut [*t])).collect();
            let at = |px: &[u8], x: u32, y: u32| -> [f32; 4] {
                let i = ((y * size[0] + x) * 4) as usize;
                [f32::from(px[i]) / 255., f32::from(px[i + 1]) / 255., f32::from(px[i + 2]) / 255., f32::from(px[i + 3]) / 255.]
            };
            let (mut edge_pixels, mut layout_edge, mut layout_open) = (0, 0.0f32, 0.0f32);
            let (mut bad, mut wrong) = ((0.0f32, String::new()), 0);
            for y in 0..size[1] {
                for x in 0..size[0] {
                    // The tile whose cell reaches this pixel (cells never overlap), if any.
                    let own = tiles.iter().position(|t| {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        px > t.cell[0] - 1. && px < t.cell[0] + t.cell[2] + 1. && py > t.cell[1] - 1. && py < t.cell[1] + t.cell[3] + 1.
                    });
                    let own_px = own.map_or([0.; 4], |k| at(&alone[k], x, y));
                    let others: f32 = 1. - (0..tiles.len()).filter(|&k| Some(k) != own).map(|k| 1. - at(&alone[k], x, y)[3]).product::<f32>();
                    let got = at(&together, x, y);
                    let place = format!("{name} at {scale}: pixel {x},{y}");
                    if own_px[3] >= 1. {
                        let i = ((y * size[0] + x) * 4) as usize;
                        assert_eq!(together[i..i + 4], alone[own.unwrap()][i..i + 4], "{place}: a wholly covered pixel is the tile's own");
                        continue;
                    }
                    let open = 1. - own_px[3];
                    let want_a = own_px[3] + open * others;
                    let alpha_off = (want_a - got[3]) * 255.;
                    let colour_off = (0..3).map(|c| ((own_px[c] * own_px[3] + open * others) - got[c] * got[3]).abs() * 255.).fold(0., f32::max);
                    let part = own_px[3] > 0. && own.is_some_and(|k| {
                        let t = &tiles[k];
                        x as f32 >= t.cell[0] && (x as f32) < t.cell[0] + t.cell[2] && y as f32 >= t.cell[1] && (y as f32) < t.cell[1] + t.cell[3]
                    });
                    if part {
                        edge_pixels += 1;
                        layout_edge = layout_edge.max(alpha_off.abs()).max(colour_off);
                    } else {
                        layout_open = layout_open.max(alpha_off.abs()).max(colour_off);
                    }
                    if (alpha_off.abs() > 2.5 || colour_off > 3.5) && alpha_off.abs().max(colour_off) > bad.0 {
                        bad = (alpha_off.abs().max(colour_off), format!(
                            "{place} ({}): alpha {:.0} where the tiles alone give {:.1} ({alpha_off:+.1} levels), colour off by {colour_off:.1}",
                            if part { "a part-covered pixel of a tile" } else { "between the tiles" }, got[3] * 255., want_a * 255.));
                        wrong += 1;
                    }
                }
            }
            assert!(edge_pixels > 0, "{name} at {scale}: no part-covered pixel was looked at");
            eprintln!("B3 {name} at {scale}: {edge_pixels} part-covered pixels, worst there {layout_edge:.2} levels, worst between the tiles {layout_open:.2}");
            // The enlarged pictures: the meeting corners over the dark ground, 16 times.
            if let Some(dir) = out.as_ref().filter(|_| (scale == 1.0 || scale == 1.5) && (name == "two" || name == "two by two" || name == "one chosen among others")) {
                let reach = (8. * scale).round() as u32;
                let (cx, cy) = ((x0 + w) as u32, if name == "two" { y0 as u32 } else { (y0 + h) as u32 });
                let (left, top, cw, ch) = (cx - reach, cy - reach, gap as u32 + 2 * reach, gap as u32 + 2 * reach);
                let zoom = 16u32;
                let mut rgb = vec![0u8; (cw * zoom * ch * zoom * 3) as usize];
                for yy in 0..ch * zoom {
                    for xx in 0..cw * zoom {
                        let p = at(&together, left + xx / zoom, top + yy / zoom);
                        let o = ((yy * cw * zoom + xx) * 3) as usize;
                        for c in 0..3 { rgb[o + c] = (p[c] * p[3] * 255. + 28. * (1. - p[3])).round() as u8; }
                    }
                }
                std::fs::create_dir_all(dir).unwrap();
                let file = dir.join(format!("b3-{}-{}.png", name.replace(' ', "-"), (scale * 100.) as u32));
                let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(file).unwrap()), cw * zoom, ch * zoom);
                enc.set_color(png::ColorType::Rgb);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header().unwrap().write_image_data(&rgb).unwrap();
            }
            if !bad.1.is_empty() { lost.push(format!("{} ({wrong} or more such pixels)", bad.1)); }
            worst_edge = worst_edge.max(layout_edge);
            worst_open = worst_open.max(layout_open);
        }
    }
    eprintln!("B3 worst at a tile's part-covered pixels {worst_edge:.2} levels, worst between the tiles {worst_open:.2}");
    assert!(lost.is_empty(), "the neighbours' glow is lost in {} of 24 pictures; the worst pixel of each:
{}", lost.len(), lost.join("
"));
}
