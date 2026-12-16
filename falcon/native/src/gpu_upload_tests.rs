//! Tests of `gpu_upload.rs`, mounted from it as `tests`: texture publishing and the upload thread.
use super::*;
pub(crate) use publish_tests::test_gpu;

#[cfg(test)]
mod publish_tests {
    use super::*;
    use std::time::Duration;

    /// v0.8.167 — **A PUBLISH NEVER TOUCHES THE FRAME ALREADY ON SCREEN**, asserted where the
    /// claim actually lives.
    ///
    /// WHY THIS ROW EXISTS HERE. v0.8.166 made the same claim in `falcon-gpu`, against a band
    /// writer this app no longer calls, driving a texture the TEST created rather than the one the
    /// publish path creates — so it could not have caught the thing it named (a publish path that
    /// reused or cached its destination). The property belongs to [`create_texture_rgba`], the
    /// app's one full-res staging site, so this row drives THAT.
    ///
    /// WHAT IT ASSERTS, and why identity rather than pixels: two publishes must hand back two
    /// DIFFERENT textures. `wgpu::Texture` compares by resource identity (`impl_eq_ord_hash_proxy`
    /// on its inner dispatch handle), so `a != b` is exactly "the second publish did not write into
    /// the first one's destination" — which is the whole of the atomicity argument, because the
    /// destination only reaches the scene graph when `render_upload::step_upload_drain` wraps the FINISHED
    /// texture in a `slint::Image`. A pixel readback of the incumbent is deliberately NOT attempted:
    /// the shipped descriptor carries `TEXTURE_BINDING | RENDER_ATTACHMENT` and no `COPY_SRC`, and a
    /// test that added `COPY_SRC` would be testing a texture the app never creates (the v0.8.166
    /// banding wave added exactly one such usage flag and it is part of what was reverted).
    ///
    /// FALSIFIER (L28): give `create_texture_rgba` a cached destination — stage into a
    /// `thread_local!` texture instead of `create_texture_with_data`'s fresh one — and the
    /// inequality reddens. That cached shape is the ONLY way a half-written frame could reach the
    /// screen, which is why it is the thing pinned.
    ///
    /// Self-skips without a GPU adapter, like every other live-GPU row in this tree.
    #[test]
    fn a_publish_never_disturbs_the_frame_already_on_screen() {
        if !live_gpu_row("a_publish_never_disturbs_the_frame_already_on_screen") {
            return;
        }
        let Some(gpu) = test_gpu() else {
            eprintln!("skip: no GPU adapter");
            return;
        };
        // Stage 4 (15 November 2026): asked at both sizes of upload. A small frame keeps
        // `create_texture_with_data`; one of 1 MiB or more goes through pooled staging, which pools the
        // STAGING and never the destination. The property is the same for both.
        let mut st = Stager::new(false, 8 << 30, Arc::new(AtomicBool::new(false)));
        for (w, h) in [(64u32, 48u32), (1024u32, 700u32)] {
        let frame = |seed: u8| -> Vec<u8> {
            (0..(w as usize) * (h as usize) * 4).map(|i| (i as u8) ^ seed | 1).collect()
        };
        let (shown, next) = (frame(0x00), frame(0xa5));
        assert_ne!(shown, next, "the two frames must actually differ");

        let on_screen = create_texture_rgba(&gpu, &mut st, &shown, w, h);
        let published = create_texture_rgba(&gpu, &mut st, &next, w, h);
        assert!(
            on_screen != published,
            "a publish must create its OWN destination — the frame on screen is not a target, and \
             if it were, a user would see the next photo half-drawn over this one"
        );
        // …and a third publish is distinct from BOTH, so the property is "every publish", not "the
        // first two happened to differ".
        let third = create_texture_rgba(&gpu, &mut st, &shown, w, h);
        assert!(third != on_screen && third != published, "every publish gets its own destination");
        // The dims survive the staging — the frame the tick will wrap is the frame it asked for.
        for t in [&on_screen, &published, &third] {
            assert_eq!((t.width(), t.height()), (w, h));
        }
        }
        assert!(st.pool.buffers() > 0, "the larger frame did go through the staging pool");
    }

    /// 2026-10-25 (graphics-memory sharing, round 1). FALSIFIER: delete the empty submit in
    /// `idle_reclaim` and the staging buffer is still in the allocator after the GPU went idle —
    /// the 25 October shape (polling alone frees nothing). Self-skips without a GPU adapter, or on a
    /// backend that gives no allocator report. Runs in its own process, with a time limit
    /// (`crate::hw_child::ROW_LIMIT`): on 27 October a driver call in this row spun for over an hour.
    #[test]
    fn going_idle_hands_staged_uploads_to_the_gpu_so_their_staging_is_freed() {
        if !live_gpu_row("going_idle_hands_staged_uploads_to_the_gpu_so_their_staging_is_freed") {
            return;
        }
        let Some(gpu) = test_gpu() else {
            eprintln!("skip: no GPU adapter");
            return;
        };
        let staging = |gpu: &Gpu| -> Option<u64> {
            let r = gpu.0.generate_allocator_report()?;
            Some(r.allocations.iter().filter(|a| a.name.contains("Staging")).map(|a| a.size).sum())
        };
        if staging(&gpu).is_none() {
            eprintln!("skip: no allocator report on this backend");
            return;
        }
        // Stage 4 (15 November 2026): the OLD path on purpose (no stager). Uploads of 1 MiB and more now
        // carry their own copy in their own submit; what still waits in one of wgpu's staging buffers for
        // somebody's submit is a write under that floor, and an upload that fell back to the old path.
        let (w, h) = (1024u32, 1024u32);
        let tex = rgba_texture(&gpu, None, &vec![7u8; (w * h * 4) as usize], w, h, wgpu::TextureUsages::empty());
        let _ = gpu.0.poll(wgpu::PollType::Poll);
        assert!(staging(&gpu).unwrap() >= u64::from(w * h * 4), "the write waits in a staging buffer");
        let mut staged = true;
        idle_reclaim(&gpu, &mut staged);
        assert!(!staged, "one submit per idle burst");
        // Non-blocking polls only, as the thread's own 250 ms idle polls are: a blocking wait could
        // itself flush the pending writes and hide a missing submit.
        let deadline = Instant::now() + std::time::Duration::from_secs(3);
        while staging(&gpu) != Some(0) && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let _ = gpu.0.poll(wgpu::PollType::Poll);
        }
        assert_eq!(staging(&gpu), Some(0), "the idle step must free the staging buffer");
        drop(tex);
    }

    /// 15 November 2026 (the drag-smoothness round, stage 4): THE RGBA FAMILY PUTS THE SAME BYTES IN THE
    /// TEXTURE THROUGH POOLED STAGING AS IT DID THROUGH `create_texture_with_data`. The three doors every
    /// RGBA upload takes (`create_texture_rgba`, `create_texture_cm`, `create_texture_rotated`), each asked
    /// the old way (no stager) and the new way, on fresh buffers and again after a different picture went
    /// through the same buffers and kept source texture: an odd width (rows padded to the copy pitch), the
    /// colour-managed arm, a quarter turn (the output's sides swap), and a frame under the 1 MiB floor (which
    /// keeps the old call). Read back through `COPY_SRC`, which this row adds to both sides alike: what is
    /// compared is the bytes that arrived, and the upload path does not depend on that flag. Each case
    /// ends back to back (stage 5): three uploads of two pictures with no wait for the card between them.
    ///
    /// FALSIFIERS (RUN): make `stage::fill_rows` lay the rows at the unpadded pitch and the odd width fails;
    /// make `cm_texture` skip the copy into its kept source texture and the colour-managed case fails.
    /// The back-to-back leg has no falsifier of its own: what it rests on is wgpu's order (one encoder
    /// carries an upload's copy and its pass, and submits run in order), and every edit here that breaks
    /// that order fails the first leg as well. What the leg adds is that no wait is part of the answer.
    /// Self-skips without a GPU adapter.
    #[test]
    fn the_rgba_uploads_put_the_same_bytes_in_the_texture_through_pooled_staging() {
        if !live_gpu_row("the_rgba_uploads_put_the_same_bytes_in_the_texture_through_pooled_staging") {
            return;
        }
        let Some(gpu) = test_gpu() else {
            eprintln!("skip: no GPU adapter");
            return;
        };
        let read = |tex: &wgpu::Texture| -> Vec<u8> {
            let (w, h) = (tex.width(), tex.height());
            let padded = (w * 4).div_ceil(256) * 256;
            let buf = gpu.0.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(padded) * u64::from(h),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut enc = gpu.0.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
                },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            gpu.1.submit([enc.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = gpu.0.poll(wgpu::PollType::wait_indefinitely());
            rx.recv().expect("map channel").expect("map readback");
            let mapped = buf.slice(..).get_mapped_range();
            (0..h as usize).flat_map(|row| mapped[row * padded as usize..row * padded as usize + (w * 4) as usize].to_vec()).collect()
        };
        let picture = |w: u32, h: u32, seed: u32| -> Vec<u8> {
            let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(7);
            (0..(w * h * 4) as usize)
                .map(|i| {
                    s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    if i % 4 == 3 { 255 } else { (s >> 24) as u8 }
                })
                .collect()
        };
        let ct = ColorTransform::new(&gpu.0);
        let lost = Arc::new(AtomicBool::new(false));
        let mut st = falcon_gpu::stage::Stager::new(false, 8 << 30, lost);
        let copy_src = wgpu::TextureUsages::COPY_SRC;
        // (w, h, the door)
        #[derive(Clone, Copy, Debug)]
        enum Door {
            Plain,
            Managed,
            Turned(u8),
        }
        let cases = [
            (1001u32, 667u32, Door::Plain),   // odd width: 4004-byte rows, padded to 4096
            (1001, 667, Door::Managed),       // Display P3 into sRGB
            (1001, 667, Door::Turned(1)),     // a quarter turn through the pass
            (1001, 667, Door::Turned(2)),
            (300, 200, Door::Plain),          // under the floor: the old call
            (300, 200, Door::Managed),
        ];
        for (k, &(w, h, door)) in cases.iter().enumerate() {
            let (a, b) = (picture(w, h, 10 + k as u32), picture(w, h, 90 + k as u32));
            let up = |st: Option<&mut falcon_gpu::stage::Stager>, px: &[u8]| -> wgpu::Texture {
                match door {
                    Door::Plain => rgba_texture(&gpu, st, px, w, h, copy_src),
                    Door::Managed => cm_texture(&gpu, st, &ct, px, w, h, Gamut::DisplayP3, Gamut::Srgb, 0, copy_src),
                    Door::Turned(t) => cm_texture(&gpu, st, &ct, px, w, h, Gamut::Srgb, Gamut::Srgb, t, copy_src),
                }
            };
            let old = read(&up(None, &a));
            let fresh = up(Some(&mut st), &a);
            let (ow, oh) = if matches!(door, Door::Turned(t) if t & 1 == 1) { (h, w) } else { (w, h) };
            assert_eq!((fresh.width(), fresh.height()), (ow, oh), "{door:?} {w}x{h}: the output's size");
            assert!(read(&fresh) == old, "{door:?} {w}x{h}: pooled staging put other bytes in the texture (fresh buffers)");
            assert!(read(&up(Some(&mut st), &b)) != old, "{door:?} {w}x{h}: another picture must read differently");
            assert!(read(&up(Some(&mut st), &a)) == old, "{door:?} {w}x{h}: pooled staging put other bytes in the texture after another picture used the same buffers");
            // BACK TO BACK (stage 5): three uploads of two pictures through the same buffers and kept
            // source texture with no wait for the card between them, as the upload thread runs them.
            let old_b = read(&up(None, &b));
            let first = up(Some(&mut st), &a);
            let second = up(Some(&mut st), &b);
            let third = up(Some(&mut st), &a);
            assert!(read(&second) == old_b, "{door:?} {w}x{h}: back to back, the second upload's texture is not its own picture");
            assert!(read(&first) == old, "{door:?} {w}x{h}: back to back, the first upload's texture was disturbed by the second");
            assert!(read(&third) == old, "{door:?} {w}x{h}: back to back, the third upload's texture is not its own picture");
        }
        assert!(st.pool.buffers() > 0 && !st.sources.is_empty(), "the big cases did go through the pool and a kept source texture");
    }

    /// Stages 4 and 5 (15 November 2026): A CACHED TEXTURE LEAVES THROUGH THE UPLOAD THREAD'S DOOR, AT THE END
    /// OF THE TICK, AND THE THREAD'S HOUSEKEEPING GIVES THINGS BACK. Every way an entry can leave a photo
    /// cache (`TexMap`: remove, a replacing insert, retain, clear, extend over an entry; and, since stage 5,
    /// an image swapped for another inside `retain` or `update_each`, a map that is dropped, a key given
    /// twice to `collect`), a dropped zoom tile, and an uploaded texture dropped before it reached a cache
    /// (`Landed`) put the texture on the list first, so the interface thread's own drop is never the one
    /// that frees it. Nothing is SENT before the tick's end (`flush_retired`): that order is what replaced
    /// stage 4's 400 ms hold. The upload thread's `StageLink::tend` drops what has arrived at once,
    /// publishes what the staging pool and the kept source textures hold, and gives them back on the
    /// lost-device latch and when the app holds memory back; `StageLink::release_all` does all of it in
    /// one go and says how many bytes went.
    ///
    /// FALSIFIERS (RUN): drop the `retire` call from `TexMap::retain` and the retain leg counts 0; from
    /// `RoiTile`'s `Drop` and the tile leg counts 0; take `Drop` from `TexMap` and the dropped-map leg
    /// counts 0; make `TexMap::guarded` retire nothing and the swapped-image legs count 0; take the retire
    /// out of `Landed`'s `Drop` and its leg counts 0; make `retire_texture` send at once and the "nothing
    /// before the tick's end" check fails; make `tend` ignore the `release` flag and the pool is still held
    /// after it; make it skip the latch and that leg fails; make `release_all` keep the pool and its sum is
    /// wrong. Self-skips without a GPU adapter.
    #[test]
    fn a_cached_texture_leaves_through_the_upload_threads_door() {
        if !live_gpu_row("a_cached_texture_leaves_through_the_upload_threads_door") {
            return;
        }
        let Some(gpu) = test_gpu() else {
            eprintln!("skip: no GPU adapter");
            return;
        };
        let door = retire_channel().expect("this row's process opens the door first");
        let tex = |seed: u8| rgba_texture(&gpu, None, &[seed; 16], 2, 2, wgpu::TextureUsages::empty());
        let img = |t: &wgpu::Texture| slint::Image::try_from(t.clone()).expect("a texture wraps into an image");
        // What the upload thread's end received for this "tick". Nothing reaches it before the tick's end.
        let took = |door: &Receiver<Vec<wgpu::Texture>>| -> Vec<wgpu::Texture> {
            assert_eq!(door.try_iter().count(), 0, "nothing is sent before the tick's end");
            flush_retired();
            door.try_iter().flatten().collect()
        };
        let t: Vec<wgpu::Texture> = (0..16).map(tex).collect();
        let mut cache: TexMap<(slint::Image, u32, u32)> = TexMap::new();
        for (k, tex) in t.iter().enumerate().take(5) {
            assert!(cache.insert(k, (img(tex), 2, 2)).is_none());
        }
        assert!(took(&door).is_empty(), "an insert into an empty place retires nothing");
        // remove
        let gone = cache.remove(&0);
        assert!(gone.is_some() && took(&door) == vec![t[0].clone()], "a removed entry's texture went to the door");
        // a replacing insert
        assert!(cache.insert(1, (img(&t[5]), 2, 2)).is_some());
        assert!(took(&door) == vec![t[1].clone()], "the replaced entry's texture went to the door");
        // retain
        cache.retain(|&k, _| k != 2);
        assert!(took(&door) == vec![t[2].clone()], "the entry retain dropped went to the door, the kept ones did not");
        // extend over an entry
        cache.extend([(3usize, (img(&t[6]), 2, 2))]);
        assert!(took(&door) == vec![t[3].clone()], "an entry extend replaced went to the door");
        // clear: what is left (1 -> t5, 3 -> t6, 4 -> t4)
        cache.clear();
        let left = took(&door);
        assert_eq!(left.len(), 3, "clear retires every entry");
        assert!([&t[5], &t[6], &t[4]].iter().all(|w| left.contains(w)));
        // a zoom tile
        drop(RoiTile { format: Default::default(), timing: None, id: crate::identity::live_id(0).expect("a photo at place 0"), u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0, src_long: 2, img: img(&t[7]), bytes: 16, turns: 0 });
        assert!(took(&door) == vec![t[7].clone()], "a dropped zoom tile's texture went to the door");
        // an image that is no GPU texture retires nothing
        retire(&slint::Image::default());
        assert!(took(&door).is_empty());
        // Stage 5, the three gaps the review found in the guarantee.
        // 1. An image swapped for another while the entry stays: inside `retain`, and inside `update_each`.
        cache.insert(0, (img(&t[8]), 2, 2));
        cache.retain(|_, v| {
            v.0 = img(&t[9]);
            true
        });
        assert!(took(&door) == vec![t[8].clone()], "an image swapped inside retain: the one it replaced went to the door");
        cache.update_each(|v| v.1 = 7);
        assert!(took(&door).is_empty(), "a tag changed in place retires nothing");
        cache.update_each(|v| v.0 = img(&t[10]));
        assert!(took(&door) == vec![t[9].clone()], "an image swapped inside update_each: the one it replaced went to the door");
        // 2. A map that is dropped whole.
        cache.insert(1, (img(&t[11]), 2, 2));
        drop(cache);
        let left = took(&door);
        assert!(left.len() == 2 && left.contains(&t[10]) && left.contains(&t[11]), "a dropped map retires every entry");
        // 3. A key given twice to `collect`.
        let twice: TexMap<(slint::Image, u32, u32)> = [(0usize, (img(&t[12]), 2, 2)), (0, (img(&t[13]), 2, 2))].into_iter().collect();
        assert!(took(&door) == vec![t[12].clone()], "the first of two entries collected under one key went to the door");
        drop(twice);
        assert!(took(&door) == vec![t[13].clone()], "and the one that stayed went when its map was dropped");
        // An uploaded texture that never reaches a cache.
        drop(Landed::new(t[14].clone()));
        assert!(took(&door) == vec![t[14].clone()], "a landed texture that is dropped went to the door");
        let taken = Landed::new(t[15].clone()).take();
        assert!(took(&door).is_empty() && taken == t[15], "one that is taken is the caller's");

        // The upload thread's housekeeping.
        let (lost, release) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (resident, kept) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let base = retired_bytes(); // what this row took from the door by hand above stays counted
        let mut cache: TexMap<(slint::Image, u32, u32)> = TexMap::new();
        cache.insert(0, (img(&t[0]), 2, 2));
        let twin = cache.get(&0).cloned();
        drop(twin); // a clone of the image, dropped: nothing (only the cache's own exits retire)
        cache.remove(&0);
        cache.insert(0, (img(&t[0]), 2, 2));
        cache.clear(); // the same texture a second time
        assert_eq!(flush_retired(), 16, "one reference per texture and its bytes once, however often it was retired in the tick");
        assert_eq!(retired_bytes(), base + 16, "what is on its way out is counted");
        let link = StageLink { lost: lost.clone(), release: release.clone(), resident: resident.clone(), kept: kept.clone(), retired: Some(door), memory: 8 << 30 };
        let mut st = Stager::new(false, 8 << 30, lost.clone());
        let ct = ColorTransform::new(&gpu.0);
        let big = vec![9u8; 1024 * 700 * 4];
        let fill = |st: &mut Stager| {
            let _frame = create_texture_rgba(&gpu, st, &big, 1024, 700);
            for _ in 0..2 {
                // twice: a source texture is kept from the second time its size is asked for
                let _managed = create_texture_cm(&gpu, st, &ct, &big, 1024, 700, Gamut::DisplayP3, Gamut::Srgb, 0);
            }
        };
        fill(&mut st);
        let held = st.resident_bytes();
        let held_kept = st.sources.resident_bytes();
        assert!(held >= 2 * 1024 * 700 * 4 && held_kept == 1024 * 700 * 4, "the pool holds a staging buffer and one kept source texture: {held} / {held_kept}");
        link.tend(&mut st);
        assert_eq!(retired_bytes(), base, "a retired texture is dropped as it arrives: no hold");
        assert_eq!((resident.load(Ordering::Relaxed), kept.load(Ordering::Relaxed)), (held, held_kept), "what is held is published for the memory line and the release's sums");
        assert_eq!(st.resident_bytes(), held, "an ordinary turn gives nothing back");
        // The app holds memory back: the pool goes, once.
        release.store(true, Ordering::Relaxed);
        link.tend(&mut st);
        assert_eq!((st.resident_bytes(), resident.load(Ordering::Relaxed), kept.load(Ordering::Relaxed)), (0, 0, 0), "the hold gives the pool back");
        assert!(!release.load(Ordering::Relaxed), "the ask is taken once");
        // The lost-device latch: the pool goes and nothing is lent.
        fill(&mut st);
        assert!(st.resident_bytes() > 0);
        lost.store(true, Ordering::Relaxed);
        link.tend(&mut st);
        assert_eq!(st.resident_bytes(), 0, "the latch drops the pool");
        assert!(st.pool.acquire(&gpu.0, 8 << 20).is_none(), "and a lost device is lent nothing");
        lost.store(false, Ordering::Relaxed);
        // "Release everything now": the retired textures, the pool and the kept sources, and the sum.
        fill(&mut st);
        link.tend(&mut st);
        let held = st.resident_bytes();
        assert!(held > 0 && resident.load(Ordering::Relaxed) == held);
        retire_texture(t[1].clone());
        retire_texture(t[2].clone());
        assert_eq!(flush_retired(), 32);
        release.store(true, Ordering::Relaxed);
        assert_eq!(link.release_all(&gpu, &mut st), 32 + held, "everything given back, and counted");
        assert_eq!(
            (st.resident_bytes(), resident.load(Ordering::Relaxed), kept.load(Ordering::Relaxed), retired_bytes()),
            (0, 0, 0, base),
            "after it nothing is held, nothing is on its way, and that is what is published"
        );
        assert!(!release.load(Ordering::Relaxed), "an ask left on the flag is answered by it too");
    }

    /// Stage 5 (15 November 2026): THE UPLOAD THREAD ANSWERS "RELEASE EVERYTHING NOW". The real thread
    /// (`spawn_upload_thread`) on a real device: it uploads a frame through its staging pool, the frame's
    /// texture is dropped without reaching a cache, and the interface's `release_uploads_now` comes back
    /// `Done` with exactly those bytes: the staging the thread held and the texture on its way out. After
    /// the answer nothing is held and nothing is on its way. This is what the out-of-memory recovery and
    /// the background release wait for before they poll the device and write their lines.
    ///
    /// FALSIFIERS (RUN): make the thread's `ReleaseAll` arm send no reply and the answer is `TimedOut`;
    /// make `StageLink::release_all` keep the pool and the thread still holds it after the answer; take
    /// the `flush_retired` out of `release_uploads_now` and the dropped texture is not in the sum.
    /// Self-skips without a GPU adapter.
    #[test]
    fn the_upload_thread_answers_release_everything_now() {
        if !live_gpu_row("the_upload_thread_answers_release_everything_now") {
            return;
        }
        let Some(gpu) = test_gpu() else {
            eprintln!("skip: no GPU adapter");
            return;
        };
        let (gpu_tx, gpu_rx) = std::sync::mpsc::channel();
        let (job_tx, job_rx) = std::sync::mpsc::sync_channel::<UploadJob>(8);
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let (lost, release) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (resident, kept) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let flag = |v: bool| Arc::new(AtomicBool::new(v));
        spawn_upload_thread(
            gpu_rx,
            job_rx,
            done_tx,
            Arc::new(AtomicU32::new(0)),
            flag(false),
            Arc::new(AtomicU32::new(0)),
            flag(true),
            flag(true),
            flag(false),
            Arc::new(Mutex::new(None)),
            flag(false),
            StageLink { lost: lost.clone(), release: release.clone(), resident: resident.clone(), kept: kept.clone(), retired: retire_channel(), memory: 8 << 30 },
        );
        gpu_tx.send(gpu.clone()).expect("the thread takes the device");
        let (w, h) = (1024u32, 700u32);
        let frame_bytes = u64::from(w) * u64::from(h) * 4;
        job_tx.send(UploadJob::Backdrop { rgba: vec![7u8; frame_bytes as usize], w, h }).expect("a job");
        let landed = match done_rx.recv_timeout(Duration::from_secs(20)) {
            Ok(UploadDone::Backdrop { texture, .. }) => texture,
            _ => panic!("the upload did not answer with its texture"),
        };
        // The thread tends after the job: wait for what it holds to be published.
        let until = Instant::now() + Duration::from_secs(10);
        while resident.load(Ordering::Relaxed) == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        let held = resident.load(Ordering::Relaxed);
        assert!(held >= frame_bytes, "the thread holds the frame's staging buffer: {held}");
        drop(landed); // it never reached a cache: on the list, for the tick's end
        assert_eq!(retired_bytes(), 0, "not sent yet");
        let answer = release_uploads_now(&job_tx, &lost, &release, Duration::from_secs(10));
        assert_eq!(answer, ReleaseAnswer::Done(held + frame_bytes), "the thread gave back its staging and the dropped texture, and said so");
        assert_eq!((resident.load(Ordering::Relaxed), kept.load(Ordering::Relaxed), retired_bytes()), (0, 0, 0), "after the answer nothing is held and nothing is on its way");
        // Asked again with nothing held: answered, with nothing.
        assert_eq!(release_uploads_now(&job_tx, &lost, &release, Duration::from_secs(10)), ReleaseAnswer::Done(0), "asked again with nothing held");
    }

    /// Stage 5 (15 November 2026): THE WAIT FOR THAT ANSWER HAS AN END. No device and no upload thread
    /// here: the ask's own rules. It is taken before any upload that waits (`pick_photo_upload`); with the
    /// thread busy past the bound the caller gets `TimedOut` at the bound and the ask stays queued; a
    /// device lost during the wait ends it at once (`Lost`); an ask that cannot be queued raises the
    /// hold flag instead, which the thread honours after its job in hand (`NotSent`).
    ///
    /// FALSIFIERS (RUN): move the bound's test two seconds out and the first leg overruns its second;
    /// take the lost-device test out of the wait and that leg ends `TimedOut`; take the `ReleaseAll` line
    /// out of `pick_photo_upload` and the displayed photo's upload is picked first; leave the hold flag
    /// alone when the queue is full and the last leg finds it down.
    #[test]
    fn the_wait_for_a_release_ends_at_its_bound_and_at_once_on_a_lost_device() {
        let (lost, hold) = (AtomicBool::new(false), AtomicBool::new(false));
        // Taken first, whatever waits and whatever is displayed.
        let (reply, _answer) = std::sync::mpsc::channel();
        let ask = UploadJob::ReleaseAll { reply };
        let from_ram = UploadJob::FromRam {
            ticket: Default::default(),
            rendition: Default::default(),
            id: 2, gen: 0, rgba: Arc::from(vec![0u8; 4]), w: 8, h: 8, blur: Arc::from(vec![0u8; 4]), bw: 2, bh: 2,
            dim: 8, turns: 0, sup: false, gamut: Gamut::Srgb, dst: Gamut::Srgb,
        };
        let backdrop = UploadJob::Backdrop { rgba: Vec::new(), w: 0, h: 0 };
        let jobs = [&from_ram, &backdrop, &ask];
        for (focus, priority) in [(Some((0u64, 2usize)), true), (None, true), (None, false)] {
            assert_eq!(pick_photo_upload(jobs.iter().copied(), focus, priority), 2, "the ask is taken before any upload ({focus:?}, {priority})");
        }
        assert!(is_fast_lane(&ask) && upload_photo(&ask).is_none());
        // The bound: nobody takes the ask.
        let (tx, rx) = std::sync::mpsc::sync_channel::<UploadJob>(8);
        // The release begins with `flush_retired`, and the retired list is the whole process's: in the whole suite
        // it holds other rows' textures, which a test (no upload thread) drops right there. Flush before the clock
        // starts, so that the clock times the wait alone.
        flush_retired();
        let at = Instant::now();
        assert_eq!(release_uploads_now(&tx, &lost, &hold, Duration::from_millis(60)), ReleaseAnswer::TimedOut);
        if cfg!(windows) {
            let waited = at.elapsed();
            assert!(waited >= Duration::from_millis(60) && waited < Duration::from_secs(1), "the wait ended at its bound: {waited:?}");
        }
        assert!(matches!(rx.try_recv(), Ok(UploadJob::ReleaseAll { .. })), "the ask stays queued and is answered when it is reached");
        assert!(!hold.load(Ordering::Relaxed));
        // A device lost during the wait.
        let lost = Arc::new(AtomicBool::new(false));
        let setter = {
            let lost = lost.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(40));
                lost.store(true, Ordering::Relaxed);
            })
        };
        flush_retired();
        let at = Instant::now();
        assert_eq!(release_uploads_now(&tx, &lost, &hold, Duration::from_secs(3)), ReleaseAnswer::Lost, "a device lost during the wait is its answer");
        if cfg!(windows) {
            assert!(at.elapsed() < Duration::from_secs(1), "a lost device ends the wait at once: {:?}", at.elapsed());
        }
        setter.join().expect("the setter");
        // An ask that cannot be queued: the hold flag carries it.
        let lost = AtomicBool::new(false);
        let (full_tx, _full_rx) = std::sync::mpsc::sync_channel::<UploadJob>(1);
        full_tx.send(UploadJob::Backdrop { rgba: Vec::new(), w: 0, h: 0 }).expect("room for one");
        assert_eq!(release_uploads_now(&full_tx, &lost, &hold, Duration::from_secs(3)), ReleaseAnswer::NotSent);
        assert!(hold.swap(false, Ordering::Relaxed), "the hold flag was raised in the ask's place");
        // The thread took the ask and went away without answering (it is shutting down).
        let (gone_tx, gone_rx) = std::sync::mpsc::sync_channel::<UploadJob>(1);
        let taker = std::thread::spawn(move || drop(gone_rx.recv()));
        assert_eq!(release_uploads_now(&gone_tx, &lost, &hold, Duration::from_secs(3)), ReleaseAnswer::NotSent);
        taker.join().expect("the taker");
    }

    /// The lost-device fix (18 November 2026, the crash on the owner's laptop): after `device.destroy()` (what wgpu
    /// does to the whole device when the driver answers "out of memory" to one request), the upload thread's colour
    /// and rotation pass makes its uniform and records its pass with no panic. Red at BASE 19eb7d1: `cm_texture`'s
    /// uniform was made with `create_buffer_init`, whose mapping of an invalid buffer panics. Fails again if it goes
    /// back to a buffer mapped at creation. Self-skips without a GPU adapter.
    #[test]
    fn a_lost_device_never_panics_the_colour_pass() {
        if !live_gpu_row("a_lost_device_never_panics_the_colour_pass") {
            return;
        }
        let Some(gpu) = test_gpu() else {
            eprintln!("skip: no GPU adapter");
            return;
        };
        // As the app's handler (`window_render.rs`, `on_uncaptured_error`): an uncaptured error is counted, never a panic.
        let errors = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = errors.clone();
        gpu.0.on_uncaptured_error(Arc::new(move |_e: wgpu::Error| {
            seen.fetch_add(1, Ordering::Relaxed);
        }));
        let ct = ColorTransform::new(&gpu.0);
        let px = vec![128u8; 64 * 32 * 4];
        let usage = wgpu::TextureUsages::COPY_SRC;
        // A healthy pass first (the pipeline and the LUT exist).
        let _ = cm_texture(&gpu, None, &ct, &px, 64, 32, Gamut::DisplayP3, Gamut::Srgb, 0, usage);
        let _ = gpu.0.poll(wgpu::PollType::wait_indefinitely());
        assert_eq!(errors.load(Ordering::Relaxed), 0, "no error before the loss");
        gpu.0.destroy();
        let _ = cm_texture(&gpu, None, &ct, &px, 64, 32, Gamut::DisplayP3, Gamut::Srgb, 0, usage);
        let _ = cm_texture(&gpu, None, &ct, &px, 64, 32, Gamut::Srgb, Gamut::Srgb, 1, usage);
        let _ = gpu.0.poll(wgpu::PollType::Poll);
        eprintln!("after the loss: no panic; {} uncaptured errors", errors.load(Ordering::Relaxed));
    }

    /// A headless device for the live-GPU rows above. `None` self-skips.
    pub(crate) fn test_gpu() -> Option<Gpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .ok()?;
        // The app's own device limits (the review of the new look's fix 0): these rows stand in for its device.
        let limits = falcon_gpu::app_device_limits(&adapter.limits());
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() })).ok()
    }

    /// The live-GPU rows' first line: each runs in its own process with a time limit
    /// (`crate::hw_child`, shared since 28 October with the other crates' hardware tests; round 2b
    /// follow-up, owner 27 October: "add the time limit").
    fn live_gpu_row(row: &str) -> bool {
        crate::hw_child::run_here(module_path!(), row)
    }

}
