use super::*;

/// Build only the competing GPU picture source: real Library decode jobs to a panel-sized
/// atlas and 12 quads in a separate roll pass. No Slint controls or production code use it.
struct PanelAtlas {
    renderer: falcon_gpu::roll::RollRenderer,
    page: falcon_gpu::roll_pages::PageStore,
    binding: falcon_gpu::roll::PageBinding,
    quads: Vec<falcon_gpu::roll::Instance>,
}
impl PanelAtlas {
    const OUTPUT: [u32; 2] = [638, 1282];
    fn new(gpu: &Gpu) -> Self {
        let renderer = falcon_gpu::roll::RollRenderer::new(&gpu.0);
        let page =
            falcon_gpu::roll_pages::PageStore::new(&gpu.0, falcon_gpu::roll::Tier::Large, 12)
                .unwrap();
        let binding = renderer.bind_pages(page.view());
        Self {
            renderer,
            page,
            binding,
            quads: vec![Default::default(); 12],
        }
    }
    fn render(&mut self, gpu: &Gpu) {
        let mut enc = gpu.0.create_command_encoder(&Default::default());
        self.renderer
            .encode(
                &gpu.1,
                &mut enc,
                Self::OUTPUT,
                Default::default(),
                &self.quads,
                [None, None, Some(&self.binding), None, None],
            )
            .unwrap();
        gpu.1.submit([enc.finish()]);
    }
    fn load(
        &mut self,
        gpu: &Gpu,
        shown: &RollSnapshot,
        keys: &[PhotoKey],
        mut service: ThumbService,
    ) {
        use crate::roll_thumbs::{Demand, ViewRequest};
        use falcon_gpu::roll::Tier;
        let demand: Vec<_> = keys
            .iter()
            .enumerate()
            .map(|(rank, &key)| Demand {
                key,
                rank,
                visible: true,
                size: TILE,
                tier: Tier::Large,
            })
            .collect();
        service.request_pictures(
            shown,
            &mut self.page.slots,
            ViewRequest {
                visible: 0..keys.len(),
                device_size: TILE,
                pages: self.page.spec,
                output: Gamut::Srgb,
                colour_key: 0,
            },
            &demand,
        );
        let mut ready = [false; 12];
        settled(|| {
            service.drain(&self.page.slots, |result| {
                let Some(frame) = result.frame else { return };
                let i = keys.iter().position(|&key| key == result.key).unwrap();
                let dst = self.page.spec.origin(result.reservation.index);
                gpu.1.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: self.page.texture(),
                        mip_level: 0,
                        origin: dst,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &frame.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * frame.w),
                        rows_per_image: Some(frame.h),
                    },
                    wgpu::Extent3d {
                        width: frame.w,
                        height: frame.h,
                        depth_or_array_layers: 1,
                    },
                );
                let uv = self
                    .page
                    .image_uv(result.reservation, [frame.w, frame.h])
                    .unwrap();
                let (w, h) = (TILE[0] as f32, TILE[1] as f32);
                self.quads[i] = falcon_gpu::roll::Instance {
                    cell: [(i % 2) as f32 * (w + 2.0), (i / 2) as f32 * (h + 2.0), w, h],
                    photo: [0., 0., w, h],
                    uv,
                    layer: dst.z,
                    state: 2,
                    tier: Tier::Large as u32,
                    ..Default::default()
                };
                ready[i] |= result.state == State::Sharp;
            });
            ready.iter().all(|&r| r).then_some(())
        });
        self.render(gpu);
        gpu.0.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    }
}

#[test]
#[ignore = "generated local-drive measurements, run explicitly"]
fn review62_tile_picture_ways() {
    use crate::roll_thumbs::ThumbService;
    let gpu = device().expect("offscreen graphics device for picture measurements");
    let files = SampleDirectory::new(240);
    let shown = listing(&files.0, &(0..240).collect::<Vec<_>>());
    let mut ranks: Vec<_> = (210..222).collect();
    ranks.sort_by_key(|&n| usize::abs_diff(n, 215));
    let targets = rows(&shown, ranks);
    let keys: Vec<_> = targets.iter().map(|row| row.photo().key()).collect();

    let shared_drive = DriveScheduler::new(VolumeKind::InternalSsd, 2, 2);
    let kept = store();
    let mut service = PanelPictures::new(
        shared_drive.clone(),
        kept.clone(),
        Default::default(),
        Arc::new(|| {}),
    );
    let start = Instant::now();
    let covering = |item: &PanelImage| {
        matches!(item, PanelImage::Ready(image)
        if image.size().width >= TILE[0] && image.size().height >= TILE[1])
    };
    let visible = settled(|| {
        let found = tile_states(&mut service, &shown, &targets);
        found.iter().all(covering).then_some(found)
    });
    let cold_us = start.elapsed().as_micros();
    let live_bytes: usize = visible
        .iter()
        .map(|i| pixels_of(i).unwrap().as_bytes().len())
        .sum();
    let charged = kept.lock().unwrap().stats().2;
    tile_states(&mut service, &shown, &[]);
    drop(visible);
    let start = Instant::now();
    settled(|| {
        tile_states(&mut service, &shown, &targets)
            .iter()
            .all(covering)
            .then_some(())
    });
    let warm_us = start.elapsed().as_micros();

    let alt_kept = store();
    let mut gpu_times = Vec::new();
    let mut atlas = None;
    for _ in 0..2 {
        let start = Instant::now();
        let mut panel = PanelAtlas::new(&gpu);
        let mut decode = ThumbService::new(shared_drive.clone(), Gamut::Srgb, 0);
        decode.store = alt_kept.clone();
        panel.load(&gpu, &shown, &keys, decode);
        gpu_times.push(start.elapsed().as_micros());
        atlas = Some(panel);
    }
    let mut atlas = atlas.unwrap();
    let cached_start = Instant::now();
    atlas.render(&gpu);
    gpu.0.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let gpu_resident_us = cached_start.elapsed().as_micros();
    let gpu_bytes = atlas.page.spec.bytes()
        + PanelAtlas::OUTPUT
            .iter()
            .map(|&n| u64::from(n))
            .product::<u64>()
            * 4;
    eprintln!("REVIEW62 tile cold_us={cold_us} warm_us={warm_us} handles_pixel_bytes={live_bytes} kept_charged_bytes={charged} atlas_cold_us={} atlas_warm_us={} atlas_bytes={gpu_bytes} atlas_resident_us={gpu_resident_us}", gpu_times[0], gpu_times[1]);

    let app = boot(1280.0, 800.0);
    let up = uploader(&gpu.0);
    let gear = Gear {
        service: Arc::new(|session, gamut, key| ThumbService::new(session.scheduler(), gamut, key)),
        ..real_gear(&up)
    };
    let mut view = RollView::with(
        &app,
        Box::new(|root, w, h| {
            RollModel::start(
                Arc::new(falcon_decode::walk::DiskLister),
                root,
                app_walk_config(),
                w,
                h,
            )
        }),
        Some(gear),
    );
    library(&app, true);
    settled(|| {
        view.frame(&app, Some(&files.0));
        view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
        let states = states(&view);
        (view.shown_snapshot().is_some_and(|s| s.order.photos.len() == 240)
            && !states.is_empty()
            && states.iter().all(|&s| s == 2))
        .then_some(())
    });
    let live = view.shown_snapshot().unwrap();
    let rows = rows(&live, 210..222);
    let mut observed = [Vec::new(), Vec::new(), Vec::new()];
    for cycle in 0..6 {
        for i in 0..3 {
            let mode = (cycle + i) % 3;
            if mode == 1 {
                settled(|| {
                    view.panel_thumbs(&rows, TILE)
                        .iter()
                        .all(|i| matches!(i, PanelImage::Ready(_)))
                        .then_some(())
                });
            } else {
                view.panel_thumbs(&[], TILE);
            }
            app.invoke_roll_seek(0.0);
            for _ in 0..60 {
                let start = Instant::now();
                wheel(&app, -15., i_slint_core::input::TouchPhase::Cancelled);
                view.frame(&app, Some(&files.0));
                view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
                if mode == 1 {
                    std::hint::black_box(view.panel_thumbs(&rows, TILE));
                }
                if mode == 2 {
                    atlas.render(&gpu);
                }
                observed[mode].push(start.elapsed().as_nanos());
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    let [closed, ram, atlas] = &mut observed;
    eprintln!(
        "REVIEW62 scrolling closed_ns={} images_ns={} atlas_pass_ns={} count={}",
        median_time(closed),
        median_time(ram),
        median_time(atlas),
        ram.len()
    );
}
