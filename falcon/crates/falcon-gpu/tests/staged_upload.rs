//! The drag-smoothness round, stage 4 (15 November 2026): LIVE-GPU tests of the staged upload path
//! (`falcon_gpu::stage`). The bytes that reach a texture through a pooled staging buffer and a kept source
//! texture must be the bytes the old path (`create_texture_with_data`, i.e. `write_texture`) puts there:
//! only where they travel may change. Self-skips without a GPU adapter. Each test names the edit that makes
//! it fail.

#[path = "../../test-support/hw_child.rs"]
mod hw_child;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use falcon_color::Gamut;
use falcon_gpu::stage::{self, Stager};
use falcon_gpu::{YuvConvert, YuvPlanes};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

/// Read an RGBA8 texture back to bytes (256-aligned rows stripped).
fn read_texture(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Vec<u8> {
    read_layer(device, queue, tex, 0)
}
fn read_layer(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture, layer: u32) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let unpadded = w * 4;
    let padded = unpadded.div_ceil(256) * 256;
    // In bands of rows, each within the device's largest buffer (one band on the app's kind of device; the
    // small-limit device of the fall-back row needs several).
    let band = u32::try_from(device.limits().max_buffer_size / u64::from(padded))
        .unwrap_or(u32::MAX)
        .clamp(1, h);
    let mut out = Vec::with_capacity(unpadded as usize * h as usize);
    let mut y = 0;
    while y < h {
        let rows = band.min(h - y);
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(padded) * u64::from(rows),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(rows),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: rows,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().expect("map channel").expect("map readback");
        {
            let mapped = buf.slice(..).get_mapped_range();
            for row in 0..rows as usize {
                let start = row * padded as usize;
                out.extend_from_slice(&mapped[start..start + unpadded as usize]);
            }
        }
        buf.unmap();
        y += rows;
    }
    out
}

/// Photo-like bytes that differ per `seed` and per position (a cheap generator; never all one value, so a
/// row landing one byte off shows).
fn noise(n: usize, seed: u32) -> Vec<u8> {
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(12345);
    (0..n)
        .map(|i| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((s >> 24) as u8) ^ (i as u8).wrapping_mul(31)
        })
        .collect()
}

struct Frame {
    y: Vec<u8>,
    cb: Vec<u8>,
    cr: Vec<u8>,
    w: u32,
    h: u32,
    cw: u32,
    ch: u32,
}

/// B3 byte identity, through the real allocator and the worker/encode split, on app limits.
/// Falsifiers: force copied layer to zero; fill rows at their unpadded pitch; remove the current-slot
/// filter; ignore the reservation serial. Check untouched padding and cells too, then repeat through
/// the recycled staging buffer. The stale job has the same key and slot as its replacement.
#[test]
fn roll_cell_batches_land_in_their_allocated_slots() {
    if !hw_child::run_here(module_path!(), "roll_cell_batches_land_in_their_allocated_slots") {
        return;
    }
    use falcon_gpu::{
        roll::Tier,
        roll_pages::{PageStore, PhotoKey},
        stage::CellCopy,
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        return;
    };
    let (d, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
        ..Default::default()
    }))
    .unwrap();
    let mut store = PageStore::new(&d, Tier::Small, 200).unwrap();
    assert!(store.spec.layers > 1);
    let reservations: Vec<_> = (0..store.spec.capacity())
        .map(|row| {
            store
                .slots
                .reserve(PhotoKey { folder: 0, row }, if row == 17 { 10_000 } else { u64::from(row) })
                .unwrap()
        })
        .collect();
    let (mut stager, _) = stager();
    let mut expected = vec![vec![0u8; store.spec.side as usize * store.spec.side as usize * 4]; store.spec.layers as usize];
    for cycle in 0..2 {
        let data: Vec<_> = (0..300).map(|n| noise(73 * 61 * 4, n + cycle * 400)).collect();
        let copies: Vec<_> = reservations
            .iter()
            .zip(&data)
            .map(|(r, rgba)| CellCopy {
                origin: store.spec.origin(r.index),
                size: [73, 61],
                rgba,
            })
            .collect();
        // This call is the upload-thread half. No encoder or queue is passed to it.
        let batch = stager.prepare_cells(&d, store.texture(), &copies).unwrap().expect("mapped pooled batch");
        assert_eq!(batch.len(), 300);
        if cycle == 0 {
            // The slot is reassigned while its old upload is on the worker, then the SAME photo key
            // returns to the SAME physical slot. Only the reservation serial distinguishes the old job.
            let other = store.slots.reserve(PhotoKey { folder: 0, row: 900 }, 900).unwrap();
            assert_eq!(other.index, reservations[17].index);
            let again = store.slots.reserve(reservations[17].key, 17).unwrap();
            assert_eq!(again.index, reservations[17].index);
            assert!(!store.slots.is_current(reservations[17]));
        }
        let mut enc = d.create_command_encoder(&Default::default());
        batch.encode(&mut enc, |n| store.slots.is_current(reservations[n]));
        q.submit([enc.finish()]);
        stager.done_cells(batch);
        for (n, c) in copies.iter().enumerate() {
            if n == 17 {
                continue;
            }
            for y in 0..61usize {
                let at = ((c.origin.y as usize + y) * store.spec.side as usize + c.origin.x as usize) * 4;
                expected[c.origin.z as usize][at..at + 73 * 4].copy_from_slice(&data[n][y * 73 * 4..(y + 1) * 73 * 4]);
            }
        }
        for layer in 0..store.spec.layers {
            let actual = read_layer(&d, &q, store.texture(), layer);
            let first = actual.iter().zip(&expected[layer as usize]).position(|(a, b)| a != b);
            assert!(
                first.is_none(),
                "all bytes including untouched cells: first mismatch {first:?}, layer {layer}, cycle {cycle}"
            );
        }
        assert!(stager.pool.resident_bytes() > 0, "the staged path was actually used");
    }
    // A final partial batch is smaller than STAGE_FLOOR; it still uses pooled staging.
    let copy = CellCopy {
        origin: store.spec.origin(reservations[17].index),
        size: [73, 61],
        rgba: &noise(73 * 61 * 4, 999),
    };
    let batch = stager.prepare_cells(&d, store.texture(), &[copy]).unwrap().expect("last small batch");
    stager.done_cells(batch); // cancelled before encoding: buffer can still be recycled
    d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
}

/// `sub_h`: chroma halved down too (4:2:0) or across only (4:2:2).
fn frame(w: u32, h: u32, sub_h: bool, seed: u32) -> Frame {
    let (cw, ch) = (w.div_ceil(2), if sub_h { h.div_ceil(2) } else { h });
    Frame {
        y: noise((w * h) as usize, seed),
        cb: noise((cw * ch) as usize, seed + 1),
        cr: noise((cw * ch) as usize, seed + 2),
        w,
        h,
        cw,
        ch,
    }
}

fn planes(f: &Frame) -> YuvPlanes<'_> {
    YuvPlanes {
        y: &f.y,
        cb: &f.cb,
        cr: &f.cr,
        w: f.w,
        h: f.h,
        cw: f.cw,
        ch: f.ch,
    }
}

fn stager() -> (Stager, Arc<AtomicBool>) {
    let lost = Arc::new(AtomicBool::new(false));
    (Stager::new(false, 8 << 30, lost.clone()), lost) // a card with 8 GiB of its own: the ceiling never binds here
}

/// THE BYTE-IDENTITY ROW. For every shape the app uploads through the fused convert (a full-size 4:2:0 and
/// 4:2:2 photo, an odd width whose rows need padding to the copy pitch, the four turns, the colour-managed
/// arm), the staged path's output equals the old path's, byte for byte. It is asked per shape on fresh
/// buffers; then, after a DIFFERENT photo went through the same buffers and source textures, on reused
/// ones; then back to back, three uploads of two photos with no wait for the card between them. The other
/// photo's output is also checked to differ, so the comparison can see a difference.
///
/// FALSIFIERS (RUN): make `fill_rows` lay the rows at the unpadded pitch and the odd width fails (the
/// first run of this falsifier passed: the odd-width case then in the row was under the staging floor, so
/// it never met a padded row; the 3001-wide cases were added for it); skip one plane's copy in
/// `convert_staged` and the first case fails; give the Cb and the Cr plane one cache place and the first
/// case fails (one plane's bytes are read for both). The back-to-back leg has no falsifier of its own:
/// what it rests on is wgpu's order (one encoder carries an upload's copies and its pass, and submits run
/// in order), and every edit to the upload that breaks that order fails the first leg as well. What the
/// leg adds is that no wait for the card is part of the answer.
#[test]
fn the_staged_convert_puts_the_same_bytes_in_the_texture() {
    if !hw_child::run_here(module_path!(), "the_staged_convert_puts_the_same_bytes_in_the_texture") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let conv = YuvConvert::new(&device).expect("yuv pipeline");
    let (mut st, _lost) = stager();
    // (w, h, 4:2:0?, turns, src, dst)
    let mut cases: Vec<(u32, u32, bool, u8, Gamut, Gamut)> = vec![
        // An odd width whose planes are all big enough to be staged: 3001-byte luma rows (padded to 3072)
        // and 1501-byte chroma rows (padded to 1536), 2001 rows of them at 4:2:2 and 1001 at 4:2:0.
        (3001, 2001, false, 0, Gamut::Srgb, Gamut::Srgb),
        (3001, 2001, true, 1, Gamut::Srgb, Gamut::Srgb),
        (1001, 667, true, 0, Gamut::Srgb, Gamut::Srgb), // every plane under the 1 MiB floor: the write_texture arm
        (1001, 667, false, 1, Gamut::Srgb, Gamut::Srgb),
        (1001, 667, true, 2, Gamut::Srgb, Gamut::Srgb),
        (640, 427, true, 3, Gamut::Srgb, Gamut::Srgb),
        (2048, 1365, true, 0, Gamut::DisplayP3, Gamut::Srgb), // the colour-managed arm
        (2048, 1365, false, 3, Gamut::Srgb, Gamut::DisplayP3),
    ];
    // The rig's sizes: a 45 MP photo, both chroma layouts. About 1 GB of card and system memory for the
    // moment of the comparison, so on the developer PC only (the cloud Mac's machine is small).
    if cfg!(windows) && device.limits().max_texture_dimension_2d >= 8192 {
        cases.push((8192, 5464, true, 0, Gamut::Srgb, Gamut::Srgb));
        cases.push((8192, 5464, false, 0, Gamut::Srgb, Gamut::Srgb));
    }
    for (k, &(w, h, sub_h, turns, src, dst)) in cases.iter().enumerate() {
        let what = format!("{w}x{h} {} turns {turns} {src:?}->{dst:?}", if sub_h { "4:2:0" } else { "4:2:2" });
        let (a, b) = (frame(w, h, sub_h, 100 + k as u32), frame(w, h, sub_h, 900 + k as u32));
        let old = read_texture(&device, &queue, &conv.convert(&device, &queue, &planes(&a), src, dst, turns).expect("old path"));
        let fresh = conv
            .convert_staged(&device, &queue, &mut st, &planes(&a), src, dst, turns)
            .expect("staged path");
        let (ow, oh) = if turns & 1 == 1 { (h, w) } else { (w, h) };
        assert_eq!((fresh.width(), fresh.height()), (ow, oh), "{what}: the output's size");
        assert!(
            read_texture(&device, &queue, &fresh) == old,
            "{what}: the staged path's bytes differ from the old path's (fresh buffers)"
        );
        let other = conv
            .convert_staged(&device, &queue, &mut st, &planes(&b), src, dst, turns)
            .expect("staged path, another photo");
        assert!(
            read_texture(&device, &queue, &other) != old,
            "{what}: another photo must read differently (or this row sees nothing)"
        );
        let again = conv
            .convert_staged(&device, &queue, &mut st, &planes(&a), src, dst, turns)
            .expect("staged path, reused");
        assert!(
            read_texture(&device, &queue, &again) == old,
            "{what}: the staged path's bytes differ after another photo used the same buffers and textures"
        );
        drop((fresh, other, again));
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        // BACK TO BACK (stage 5): two photos through the same kept textures with NO wait for the card in
        // between, as the upload thread runs them. The second upload's copies are queued while the first
        // one's pass may not have run; each output must still hold its own photo.
        let old_b = read_texture(
            &device,
            &queue,
            &conv.convert(&device, &queue, &planes(&b), src, dst, turns).expect("old path, the other photo"),
        );
        let first = conv
            .convert_staged(&device, &queue, &mut st, &planes(&a), src, dst, turns)
            .expect("staged, first of two");
        let second = conv
            .convert_staged(&device, &queue, &mut st, &planes(&b), src, dst, turns)
            .expect("staged, second of two");
        let third = conv
            .convert_staged(&device, &queue, &mut st, &planes(&a), src, dst, turns)
            .expect("staged, third");
        assert!(
            read_texture(&device, &queue, &second) == old_b,
            "{what}: back to back, the second upload's texture is not its own photo"
        );
        assert!(
            read_texture(&device, &queue, &first) == old,
            "{what}: back to back, the first upload's texture was disturbed by the second"
        );
        assert!(
            read_texture(&device, &queue, &third) == old,
            "{what}: back to back, the third upload's texture is not its own photo"
        );
        eprintln!("identical: {what}");
    }
}

/// THE POOL IS A POOL: a run of uploads of one size makes its staging buffers and its source textures once.
/// (A map comes back only after the device has run the copy, so the run polls between uploads, as the app's
/// upload thread does after every job.)
///
/// FALSIFIER (RUN): make `StagePool::recycle` do nothing (the buffer never comes back) and the buffer count
/// climbs with every upload: the "every later upload reuses them" assert fails.
#[test]
fn a_run_of_uploads_allocates_its_staging_once() {
    if !hw_child::run_here(module_path!(), "a_run_of_uploads_allocates_its_staging_once") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let conv = YuvConvert::new(&device).expect("yuv pipeline");
    let (mut st, _lost) = stager();
    let f = frame(3008, 2000, true, 7); // Y 6 MB (an 8 MiB buffer), chroma 1.5 MB each (2 MiB buffers)
    let t0 = std::time::Instant::now();
    let mut counts = Vec::new();
    for _ in 0..12 {
        let tex = conv
            .convert_staged(&device, &queue, &mut st, &planes(&f), Gamut::Srgb, Gamut::Srgb, 0)
            .expect("staged");
        drop(tex);
        let _ = device.poll(wgpu::PollType::wait_indefinitely()); // the copies run, the maps come back
        counts.push((st.pool.buffers(), st.sources.len(), st.resident_bytes()));
    }
    assert_eq!(counts[0].0, 3, "the first upload makes one buffer per plane: {counts:?}");
    assert_eq!(counts[0].1, 0, "a size seen once is not kept yet (stage 5: a one-off, like a zoom tile's)");
    assert_eq!(counts[1].1, 3, "seen again, the three source textures are kept (Y, Cb, Cr)");
    assert!(
        counts[1..].iter().all(|c| *c == counts[1]),
        "every later upload reuses the buffers and the three kept planes: {counts:?}"
    );
    assert_eq!(stage::stage_class(3008 * 2000), 8 << 20);
    assert_eq!(
        counts[1].2,
        (8 << 20) + 2 * (2 << 20) + 3008 * 2000 + 2 * 1504 * 1000,
        "resident: the buffers' classes and the planes"
    );
    assert!(t0.elapsed() < std::time::Duration::from_secs(20), "no upload waited out the pool's deadline");
    st.release();
    assert_eq!(
        (st.pool.buffers(), st.sources.len(), st.resident_bytes()),
        (0, 0, 0),
        "released whole (idle, memory held back)"
    );
    // …and it works again after a release.
    conv.convert_staged(&device, &queue, &mut st, &planes(&f), Gamut::Srgb, Gamut::Srgb, 0)
        .expect("staged after a release");
}

/// THE POOL NEVER TRAPS THE UPLOAD THREAD. One upload that needs more buffers of a size than the pool keeps
/// (three equal planes on a pool of two) gets them at once: it never waits for itself. With the app's
/// lost-device latch set the pool hands out nothing and creates nothing, at once. A buffer whose map fails
/// (a lost device) is never handed out again. (The wait for a buffer on its way back also ends at a 1.5 s
/// deadline; no row holds a map back that long, so that exit is read, not run.)
///
/// FALSIFIERS (RUN): let `acquire` wait whenever the class is at its count (drop `|| mapping == 0`) and the
/// first leg takes the 1.5 s deadline and gets nothing; drop the latch test at the top of `acquire` and the
/// "at once" leg fails (a third class is created); make the `map_async` callback store READY whatever the
/// answer and the failed-map leg fails.
#[test]
fn a_lost_device_never_traps_the_pool() {
    if !hw_child::run_here(module_path!(), "a_lost_device_never_traps_the_pool") {
        return;
    }
    let Some((device, _queue)) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let lost = Arc::new(AtomicBool::new(false));
    let mut pool = stage::StagePool::new(2, 1 << 30, lost.clone());
    // One upload, three planes of one size, a pool that keeps two: the third is made at once (none of the
    // class is on its way back, so waiting would be waiting for itself).
    let a = pool.acquire(&device, 4 << 20).expect("a first buffer");
    let b = pool.acquire(&device, 4 << 20).expect("a second buffer");
    let t0 = std::time::Instant::now();
    let c = pool.acquire(&device, 4 << 20).expect("a third buffer for the same upload");
    if cfg!(windows) {
        assert!(t0.elapsed() < std::time::Duration::from_millis(500), "…at once: {:?}", t0.elapsed());
    }
    assert_eq!(pool.buffers(), 3);
    c.buf.unmap();
    pool.recycle(c);
    // The latch: nothing handed out, nothing created, no wait.
    lost.store(true, Ordering::Relaxed);
    let t0 = std::time::Instant::now();
    assert!(
        pool.acquire(&device, 4 << 20).is_none() && pool.acquire(&device, 64 << 20).is_none(),
        "a lost device: nothing is handed out"
    );
    if cfg!(windows) {
        assert!(t0.elapsed() < std::time::Duration::from_millis(200), "…and at once");
    }
    assert_eq!(pool.buffers(), 3, "…and nothing was created");
    lost.store(false, Ordering::Relaxed);
    // A healthy hand-back: the maps come back and the buffers are free again.
    a.buf.unmap();
    pool.recycle(a);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    assert_eq!(pool.ready_buffers(), 2, "handed-back buffers are free once their maps have come back");
    let a = pool.acquire(&device, 4 << 20).expect("one of them again");
    assert_eq!(pool.buffers(), 3, "…reused, not a fourth one");
    // Now the device is lost (destroyed, which is what FALCON_SIM_DEVICE_LOST does to the app's; the app's
    // lost-device callback sets the latch). A map asked for after that fails: its buffer is never free again.
    a.buf.unmap();
    b.buf.unmap();
    device.destroy();
    lost.store(true, Ordering::Relaxed);
    pool.recycle(a);
    pool.recycle(b);
    let _ = device.poll(wgpu::PollType::Poll);
    assert_eq!(
        pool.ready_buffers(),
        1,
        "a buffer whose map failed is never free again (the one mapped before the loss still reads free)"
    );
    assert!(pool.acquire(&device, 4 << 20).is_none(), "and the lost device hands out nothing");
    pool.clear();
    assert_eq!((pool.buffers(), pool.resident_bytes()), (0, 0), "the pool is dropped on the latch");
}

/// A device like the app's, but whose largest buffer is 4 MiB (the app's is 256 MiB; the rule is the same).
fn small_buffer_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits {
            max_buffer_size: 4 << 20,
            ..Default::default()
        },
        ..Default::default()
    }))
    .ok()
}

/// THE REVIEW'S MUST-FIX (stage 5): A STAGING BUFFER THE DEVICE CANNOT MAKE FALLS BACK, IT DOES NOT PANIC.
/// Stage 4 asked the device for any size; over `max_buffer_size` (256 MiB on the app's device: a padded RGBA
/// frame over about 67 MP, with Adaptive Hi-Res off) `create_buffer` is a validation error, the "mapped"
/// buffer it returns panics when read, and the photo was latched failed, where the old path uploaded it.
/// Two exits, both rowed on a device whose limit is 4 MiB: the pool does not ask for a buffer over the
/// device's limit; and when the device refuses a buffer anyway (here: the pool is told the limit is higher
/// than it is, so `create_buffer` itself refuses, as it would for want of memory), the refusal is taken
/// from the error scope and nothing is kept. Either way the upload takes the old path and the picture is
/// the old path's, byte for byte.
///
/// FALSIFIERS (RUN): take the error scopes away from `StagePool::acquire` and the refused-creation leg dies
/// in wgpu's uncaptured-error handler; take the limit test away as well and the first leg dies the same
/// way. (The limit test alone has no falsifier: with it gone the scope takes the same refusal. It stays
/// because it spares the device a call that must fail, for every plane of every such photo.)
#[test]
fn a_staging_buffer_the_device_cannot_make_falls_back_to_the_old_path() {
    if !hw_child::run_here(module_path!(), "a_staging_buffer_the_device_cannot_make_falls_back_to_the_old_path") {
        return;
    }
    let Some((device, queue)) = small_buffer_device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    assert_eq!(device.limits().max_buffer_size, 4 << 20, "the device took the small limit");
    let conv = YuvConvert::new(&device).expect("yuv pipeline");
    let f = frame(3008, 2000, false, 21); // Y 6 MB (an 8 MiB buffer: over the limit), chroma 3 MB each (4 MiB: within it)
    let old = read_texture(
        &device,
        &queue,
        &conv.convert(&device, &queue, &planes(&f), Gamut::Srgb, Gamut::Srgb, 0).expect("old path"),
    );
    // 1. Over the device's limit: not asked for.
    let lost = Arc::new(AtomicBool::new(false));
    let mut st = Stager::new(false, 8 << 30, lost.clone());
    assert!(st.pool.acquire(&device, 6 << 20).is_none(), "a buffer over the device's limit is not lent");
    assert_eq!(st.pool.buffers(), 0, "…and not made");
    let tex = conv
        .convert_staged(&device, &queue, &mut st, &planes(&f), Gamut::Srgb, Gamut::Srgb, 0)
        .expect("staged: Y by the old path, chroma pooled");
    assert!(read_texture(&device, &queue, &tex) == old, "over the limit: the picture is the old path's");
    assert_eq!(st.pool.buffers(), 2, "the two planes within the limit were pooled, the one over it was not");
    // 2. Refused by the device: taken from the error scope.
    let mut st = Stager::new(false, 8 << 30, lost.clone());
    st.pool.assume_buffer_limit(u64::MAX);
    assert!(st.pool.acquire(&device, 6 << 20).is_none(), "a buffer the device refuses is not lent");
    assert_eq!((st.pool.buffers(), st.pool.resident_bytes()), (0, 0), "…and nothing of it is kept");
    let tex = conv
        .convert_staged(&device, &queue, &mut st, &planes(&f), Gamut::Srgb, Gamut::Srgb, 0)
        .expect("staged, the Y buffer refused");
    assert!(read_texture(&device, &queue, &tex) == old, "refused: the picture is the old path's");
    let again = conv
        .convert_staged(&device, &queue, &mut st, &planes(&f), Gamut::Srgb, Gamut::Srgb, 0)
        .expect("and again");
    assert!(read_texture(&device, &queue, &again) == old, "refused again: still the old path's picture");
}

/// THE POOL AND THE KEPT TEXTURES HAVE A SIZE THEY CANNOT EXCEED (stage 5). A run of uploads of forty
/// different sizes (what zoom tiles do: their size follows where the person looks) through a stager whose
/// memory share is 16 MiB: after every upload the pool is within its budget, no one-off size's source
/// texture is kept, and every picture is the old path's, byte for byte. Then the pieces by themselves: a
/// free buffer up to twice the size asked for serves (no new buffer); a size asked for twice is kept, within
/// the kept textures' own budget; what is not used for the ageing time goes.
///
/// FALSIFIERS (RUN): take the budget's loop out of `StagePool::acquire` and `age` and the pool passes 16 MiB
/// during the run; make `fits` want the exact class and the slack leg makes a second buffer; make
/// `TexCache::get` keep at first sight and the run keeps one-off sizes; make `age` do nothing and the last
/// leg still holds its buffers.
#[test]
fn a_run_of_many_sizes_stays_within_the_budget_and_puts_the_same_bytes() {
    if !hw_child::run_here(module_path!(), "a_run_of_many_sizes_stays_within_the_budget_and_puts_the_same_bytes") {
        return;
    }
    let Some((device, queue)) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let conv = YuvConvert::new(&device).expect("yuv pipeline");
    let lost = Arc::new(AtomicBool::new(false));
    let mut st = Stager::new(false, 128 << 20, lost.clone()); // an eighth of 128 MiB: a 16 MiB ceiling
    let (mut worst, mut biggest_upload) = (0u64, 0u64);
    for k in 0..40u32 {
        // Sizes that walk about as zoom tiles' do: 1200..2960 wide, 800..2000 high, both chroma layouts.
        let (w, h) = (1200 + (k * 577) % 1800, 800 + (k * 331) % 1200);
        let f = frame(w, h, k % 2 == 0, 300 + k);
        let old = read_texture(
            &device,
            &queue,
            &conv.convert(&device, &queue, &planes(&f), Gamut::Srgb, Gamut::Srgb, 0).expect("old path"),
        );
        let tex = conv
            .convert_staged(&device, &queue, &mut st, &planes(&f), Gamut::Srgb, Gamut::Srgb, 0)
            .expect("staged");
        assert!(
            read_texture(&device, &queue, &tex) == old,
            "upload {k} ({w}x{h}): the staged bytes differ from the old path's"
        );
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        st.age();
        let one = [
            u64::from(w) * u64::from(h),
            u64::from(f.cw) * u64::from(f.ch),
            u64::from(f.cw) * u64::from(f.ch),
        ]
        .iter()
        .filter(|b| **b >= stage::STAGE_FLOOR)
        .map(|b| stage::stage_class(*b) * stage::CLASS_SLACK)
        .sum::<u64>();
        biggest_upload = biggest_upload.max(one);
        worst = worst.max(st.pool.resident_bytes());
        assert!(
            st.pool.resident_bytes() <= st.pool.budget(0),
            "upload {k}: the pool holds {} bytes, its budget is {}",
            st.pool.resident_bytes(),
            st.pool.budget(0)
        );
        assert_eq!(st.sources.len(), 0, "upload {k}: a size seen once is not kept");
    }
    assert!(
        worst <= (16 << 20).max(biggest_upload),
        "the pool never passed its ceiling (16 MiB, or one upload if that is more): {worst}"
    );
    eprintln!(
        "forty sizes: the pool's most was {} MiB in {} buffers at the end",
        worst >> 20,
        st.pool.buffers()
    );

    // A free buffer up to twice the size asked for serves.
    let mut pool = stage::StagePool::new(3, 1 << 30, lost.clone());
    let big = pool.acquire(&device, 7 << 20).expect("an 8 MiB buffer");
    big.buf.unmap();
    pool.recycle(big);
    pool.end_upload();
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let _small = pool.acquire(&device, 3 << 20).expect("a 4 MiB ask");
    assert_eq!(pool.buffers(), 1, "the free 8 MiB buffer served the 4 MiB ask: no second buffer");
    assert!(
        pool.acquire(&device, 3 << 19).is_some() && pool.buffers() == 2,
        "a 2 MiB ask is beyond the slack of what is left and gets its own"
    );

    // A size asked for twice is kept, within the kept textures' budget; unused things go.
    let mut st = Stager::new(false, 8 << 30, lost.clone());
    let f = frame(2400, 1600, true, 77);
    for n in 0..3 {
        conv.convert_staged(&device, &queue, &mut st, &planes(&f), Gamut::Srgb, Gamut::Srgb, 0)
            .expect("staged");
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        assert_eq!(st.sources.len(), if n == 0 { 0 } else { 3 }, "kept from the second time on (upload {n})");
    }
    assert!(st.sources.resident_bytes() <= st.sources.budget(), "the kept textures are within their budget");
    assert!(st.pool.buffers() > 0);
    st.pool.age(std::time::Duration::ZERO);
    st.sources.age(std::time::Duration::ZERO);
    assert_eq!(
        (st.pool.buffers(), st.sources.len(), st.resident_bytes()),
        (0, 0, 0),
        "what has not been used for the ageing time goes"
    );
}

/// Falsifiers: allocator-local serials let old-store bytes through; removing the prepared-batch
/// admission cap lets a hidden drawing surface keep borrowing buffers. Encoding/discarding releases
/// exactly one admission, without changing the buffer's submit/recycle obligation.
#[test]
fn old_store_batches_are_rejected_and_unrecorded_batches_are_bounded() {
    if !hw_child::run_here(module_path!(), "old_store_batches_are_rejected_and_unrecorded_batches_are_bounded") {
        return;
    }
    let Some((d, q)) = device() else { return };
    use falcon_gpu::{
        roll::Tier,
        roll_pages::{PageStore, PhotoKey},
        stage::CellCopy,
    };
    let mut old = PageStore::new(&d, Tier::Small, 2).unwrap();
    let mut current = PageStore::new(&d, Tier::Small, 2).unwrap();
    let key = PhotoKey { folder: 1, row: 2 };
    let a = old.slots.reserve(key, 0).unwrap();
    let b = current.slots.reserve(key, 0).unwrap();
    assert_ne!(a, b);
    assert!(!current.slots.is_current(a));
    let bytes = noise(73 * 61 * 4, 77);
    let copy = CellCopy {
        origin: old.spec.origin(a.index),
        size: [73, 61],
        rgba: &bytes,
    };
    let (mut st, _) = stager();
    let batch = st.prepare_cells(&d, old.texture(), std::slice::from_ref(&copy)).unwrap().unwrap();
    let mut enc = d.create_command_encoder(&Default::default());
    batch.encode(&mut enc, |_| current.slots.is_current(a));
    q.submit([enc.finish()]);
    st.done_cells(batch);
    assert!(
        read_texture(&d, &q, old.texture()).iter().all(|v| *v == 0),
        "the stale copy did not even reach the retained old texture"
    );
    assert!(read_texture(&d, &q, current.texture()).iter().all(|v| *v == 0));
    let mut held = Vec::new();
    for _ in 0..2 {
        held.push(
            st.prepare_cells(&d, current.texture(), std::slice::from_ref(&copy))
                .unwrap()
                .expect("two batches can be prepared"),
        );
    }
    let before = (st.pool.buffers(), st.pool.resident_bytes());
    for _ in 0..20 {
        assert!(st.prepare_cells(&d, current.texture(), std::slice::from_ref(&copy)).unwrap().is_none());
    }
    assert_eq!(
        (st.pool.buffers(), st.pool.resident_bytes()),
        before,
        "paused recording creates no more buffers"
    );
    let first = held.remove(0);
    let mut enc = d.create_command_encoder(&Default::default());
    first.encode(&mut enc, |_| false);
    held.push(
        st.prepare_cells(&d, current.texture(), std::slice::from_ref(&copy))
            .unwrap()
            .expect("recording frees one admission"),
    );
    assert!(st.prepare_cells(&d, current.texture(), std::slice::from_ref(&copy)).unwrap().is_none());
    q.submit([enc.finish()]);
    st.done_cells(first);
    let before = (st.pool.buffers(), st.pool.resident_bytes());
    let retired = held.remove(0).retire();
    st.discard_retired(retired);
    assert_eq!(st.pool.buffers(), before.0 - 1, "only the parked unsubmitted slot was discarded");
    assert_eq!(st.pool.resident_bytes(), before.1 - falcon_gpu::stage::STAGE_FLOOR, "its actual staging bytes left the pool");
    for batch in held {
        st.done_cells(batch);
    }
    d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let after = st
        .prepare_cells(&d, current.texture(), std::slice::from_ref(&copy))
        .unwrap()
        .expect("discarding prepared work releases admission");
    st.done_cells(after);
}

/// THE OUT-OF-MEMORY HUNT (18 November 2026, `REPORT-read-oom-cause.md` candidate A): every fall back to
/// `queue.write_texture` (whose staging buffer, refused, loses the whole device) is counted by its reason for the app's
/// `memory:` line, an upload under the 1 MiB floor (the normal path) is not, and a refusal the pool's out-of-memory
/// scope caught is said in one line (it was silent). The pool is driven as the rows above drive it: the refusal by a
/// device told its limit is higher than it is, the deadline by a buffer still on its way back and no time to wait. A
/// working device cannot be made to refuse for want of memory, so the line is driven through `note_oom`, the function
/// the pool's scope calls.
///
/// FALSIFIERS (RUN): drop the `FALLBACK_SCOPE` add in `acquire` (the refused leg counts nothing); drop the
/// `FALLBACK_DEADLINE` add (the deadline leg counts nothing); make `note_oom` write nothing (no line).
#[test]
fn a_fall_back_is_counted_by_its_reason_and_a_caught_out_of_memory_is_said() {
    if !hw_child::run_here(module_path!(), "a_fall_back_is_counted_by_its_reason_and_a_caught_out_of_memory_is_said") {
        return;
    }
    let Some((device, _queue)) = small_buffer_device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let f0 = stage::fallbacks();
    let lost = Arc::new(AtomicBool::new(false));
    let mut pool = stage::StagePool::new(1, 1 << 30, lost);
    assert!(pool.acquire(&device, 1000).is_none(), "under the floor: write_texture, the normal path");
    assert_eq!(stage::fallbacks(), f0, "…and not counted");
    // Refused inside the pool's error scopes.
    pool.assume_buffer_limit(u64::MAX);
    assert!(pool.acquire(&device, 6 << 20).is_none(), "a buffer the device refuses is not lent");
    assert_eq!(stage::fallbacks(), stage::Fallbacks { scope: f0.scope + 1, ..f0 }, "counted as refused by the scope");
    // The deadline: the pool keeps one buffer of the size, it is on its way back, and there is no time to wait.
    let a = pool.acquire(&device, 2 << 20).expect("a buffer");
    a.buf.unmap();
    pool.recycle(a);
    pool.assume_deadline(std::time::Duration::ZERO);
    assert!(pool.acquire(&device, 2 << 20).is_none(), "nothing came back in no time");
    assert_eq!(stage::fallbacks(), stage::Fallbacks { scope: f0.scope + 1, deadline: f0.deadline + 1 }, "counted as the deadline");
    // A caught out-of-memory: one line, the error's whole text on it; with no place to say it, nothing.
    static LINES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    stage::set_oom_note(Some(|l: &str| LINES.lock().expect("lines").push(l.to_string())));
    stage::note_oom(8 << 20, "Out of Memory\n    In Device::create_buffer, label = 'falcon-stage'");
    stage::set_oom_note(None);
    stage::note_oom(8 << 20, "Out of Memory");
    let lines = LINES.lock().expect("lines");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("upload staging: the device refused a 8 MB staging buffer"), "{}", lines[0]);
    assert!(lines[0].ends_with("— Out of Memory | In Device::create_buffer, label = 'falcon-stage'"), "{}", lines[0]);
}
