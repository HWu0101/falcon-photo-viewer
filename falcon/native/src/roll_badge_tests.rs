//! The mounted roll receives review facts independently of the picture worker's pixel uploads.
use super::*;

/// Falcon selects the language before preparing a new badge texture. The texture takes its
/// file-date crop from this sheet's measured width.
#[test]
fn timeline_file_date_badge_uses_the_selected_language_and_measures_the_label() {
    let _app = crate::test_rig::window(640., 480.);
    let make_sheet = |language| {
        slint::select_bundled_translation(language).expect("the language is bundled");
        let sheet = falcon_ui::badge_art::Sheet::new().unwrap();
        sheet.window().set_size(slint::LogicalSize::new(320., 60.));
        sheet
    };
    let english = make_sheet("en");
    assert_eq!(english.get_file_date_label().as_str(), "File date");
    let english_width = english.get_file_date_width();

    let chinese = make_sheet("zh-CN");
    assert_eq!(chinese.get_file_date_label().as_str(), "文件日期");
    let chinese_width = f64::from(chinese.get_file_date_width());
    assert!(chinese_width > 10., "the width includes the Chinese text");
    assert!(chinese_width + 8. <= CellSize::SMALL.width, "the badge fits the smallest tile with 4 px on both sides");

    let pseudo = make_sheet("xx-TEST");
    assert_eq!(pseudo.get_file_date_label().as_str(), "⟦File date⟧");
    assert!(pseudo.get_file_date_width() > english_width, "the badge uses the width of the displayed text");
    slint::select_bundled_translation("en").unwrap();
}

/// Synthetic records on a real worker-built order/layout. The Picture entry point receives this
/// immutable snapshot exactly as in production; no image file exists and the reader panics if entered.
fn date_picture_snapshot(source: &RollSnapshot, cut: crate::roll_model::Cut, revision: u64) -> Arc<RollSnapshot> {
    use crate::{library_record::{FileFacts, FolderRecord}, roll_model::{Cut, TimelineLevel}};
    let mut folders = source.folders.clone();
    let node = folders.values_mut().find(|n| n.record.len() == 5).unwrap();
    let shots: Vec<_> = (0..5).map(|row| Shot {
        id: row, name: format!("p{row:06}"), has_raw: row == 3, has_jpg: true,
        jpg: Some(node.path.join(format!("p{row:06}.jpg"))),
        raw: (row == 3).then(|| node.path.join(format!("p{row:06}.CR3"))),
        kind: SrcKind::Jpeg, cloud_placeholder: row == 1 || row == 2, sniffed: None,
    }).collect();
    let mut record = FolderRecord::from_shots(node.record.folder, node.record.tags, &shots, |path| Some(FileFacts {
        len: 1, modified: None, cloud: matches!(row_of(path), 1 | 2) || path.extension().is_some_and(|e| e == "CR3"), hidden_system: false,
    }));
    for (row, date) in [(0, DateSlot::KnownAbsent), (1, DateSlot::Known(10)), (2, DateSlot::KnownAbsent), (3, DateSlot::Known(20))] {
        record.set_date(row, date);
    }
    node.record = Arc::new(record);
    let layout = if cut == Cut::Timeline(TimelineLevel::AllPhotos) {
        crate::roll_layout::CutLayout::Cells(crate::roll_layout::FixedCells::ungrouped(1280., CellSize::MEDIUM, 5))
    } else { source.layout.clone() };
    Arc::new(RollSnapshot {
        revision, layout,
        review_counts: Default::default(), review_list: Default::default(),
            content: Arc::new(crate::roll_model::SnapshotContent {
                folder_sort: (crate::support::SortMethod::Name, false), folder_order: source.folder_order,
            order: source.order.clone(), cut, merge_layer: source.merge_layer,
            date_progress: source.date_progress, folders, progress: source.progress, owner_folders: source.owner_folders.clone(),
            failed_folders: source.failed_folders, helper_exclusions: source.helper_exclusions, date_reorders: source.date_reorders,
            included_folders: source.included_folders.clone(), order_builds: source.order_builds, expanded: Default::default(),
            retained_adoptions: source.retained_adoptions.clone(),
        }),
    })
}

/// Falsifiers: omit tile_date_state at the caller, ask for glyphs only with a review mark,
/// replace both new drawings with square entries, omit converted icon/text ink, or drop date_state
/// when copying a patched instance. This reads real Slint TileBadge / CloudGlyph pixels, offscreen.
#[test]
fn timeline_date_artwork_is_drawn_in_both_looks_and_scales_and_survives_patches() {
    use crate::{roll_model::{Cut, TileDateState, TimelineLevel}, roll_picture::{Picture, View, PICTURE_WORK}};
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 5, None);
    let mut view = view_over(&app, &tree);
    library(&app, true);
    until(&app, &mut view, 5, true);
    let source = view.snapshot().unwrap().clone();
    let snapshot = date_picture_snapshot(&source, Cut::Timeline(TimelineLevel::AllPhotos), source.revision + 100);
    let keys = &snapshot.order.photos;
    assert_eq!(keys.iter().map(|&k| snapshot.tile_date_state(k).unwrap()).collect::<Vec<_>>(),
        [TileDateState::FileDate, TileDateState::Cloud, TileDateState::Cloud, TileDateState::Photo, TileDateState::Photo],
        "cloud beats both known and absent dates, while a local JPEG with cloud RAW stays a photo");
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    // The fixture records entry into the real worker's cloud gate as well as any forbidden
    // reader call. One ms makes that existing gate counter active, without holding a reader.
    readers.slow_ms.store(1, Ordering::Release);
    let gear = gear(&readers, &up);
    let mut picture = Picture::new(&gpu.0, crate::read_scheduler::SessionDrive::new(PathBuf::from("R")), &gear).unwrap();
    let mut returns = Vec::new();
    for glass in [false, true] {
        app.set_glass_on(glass);
        // A nonidentity conversion also checks the icon's addition to the copied palette.
        app.set_output_gamut(Gamut::DciP3.to_i32());
        crate::apply_theme_transform(&app);
        for scale in [1.0f32, 1.5] {
            app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
            app.window().set_size(slint::LogicalSize::new(1280., 800.));
            flush();
            let v = View { pos: TOP_PAD, width: 1280., height: 300., reach: 0., scale: f64::from(scale) };
            picture.draw(&app, &gpu.0, &gpu.1, &gpu.2, &snapshot, v, None, None, (Gamut::Srgb, 0), &mut returns);
            assert_eq!(picture.instances().iter().map(|i| i.date_state).collect::<Vec<_>>(), [1, 2, 2, 0, 0]);
            assert!(picture.badge_builds > 0, "date artwork alone requests the glyph page");
            let cells: Vec<_> = picture.instances().iter().map(|i| i.cell).collect();
            let crop = |rank: usize, cloud: bool, picture: &Picture| {
                let c = cells[rank];
                let (x, y, w, h) = if cloud {
                    ((c[0] + (c[2] - 22. * scale) * 0.5).floor(), (c[1] + (c[3] - 22. * scale) * 0.5).floor(), 22., 22.)
                } else { (c[0] + 4. * scale, c[1] + c[3] - 20. * scale, 78., 16.) };
                pixels(&gpu, picture.target().unwrap(), x as u32, y as u32, (w * scale).ceil() as u32, (h * scale).ceil() as u32)
            };
            let file = crop(0, false, &picture);
            let cloud = crop(1, true, &picture);
            let th = app.global::<ui::Theme>();
            let has = |px: &[[u8; 4]], ink: slint::Color| {
                let ink = [ink.red(), ink.green(), ink.blue()];
                px.iter().any(|p| p[..3].iter().zip(ink).all(|(a,b)| a.abs_diff(b) <= 2) && p[3] > 240)
            };
            assert!(has(&file, th.get_text()), "{glass}/{scale}: File date text at the lower-left");
            assert!(has(&cloud, th.get_icon()), "{glass}/{scale}: the grid cloud in the centre");
            picture.edit_marks(&snapshot, keys[0], 8);
            picture.edit_marks(&snapshot, keys[1], 16);
            PICTURE_WORK.with(|n| n.set(0));
            picture.draw(&app, &gpu.0, &gpu.1, &gpu.2, &snapshot, v, None, None, (Gamut::Srgb, 0), &mut returns);
            assert_eq!(PICTURE_WORK.with(|n| n.get()), 2, "the review edit uses a partial redraw");
            assert_eq!((picture.instances()[0].date_state, picture.instances()[1].date_state), (1, 2));
            assert_eq!((picture.instances()[0].marks, picture.instances()[1].marks), (8, 16));
            assert_eq!(crop(0, false, &picture), file, "file-date artwork survives the review edit");
            assert_eq!(crop(1, true, &picture), cloud, "cloud artwork survives the review edit");
        }
    }
    let folder = date_picture_snapshot(&source, Cut::Folder, snapshot.revision + 1);
    picture.draw(&app, &gpu.0, &gpu.1, &gpu.2, &folder,
        View { pos: TOP_PAD, width: 1280., height: 300., reach: 0., scale: 1.5 },
        None, None, (Gamut::Srgb, 0), &mut returns);
    assert!(picture.instances().iter().all(|i| i.date_state == 0), "Folder retains its old tiles");
    let deadline = Instant::now() + Duration::from_secs(3);
    while readers.gate_blocks.load(Ordering::Acquire) == 0 {
        assert!(Instant::now() < deadline, "the real picture worker never checked its cloud gate");
        std::thread::sleep(Duration::from_millis(1));
    }
    picture.end(&mut returns);
    readers.drive.lock().unwrap().take();
    let deadline = Instant::now() + Duration::from_secs(3);
    while readers.stops.lock().unwrap().iter().any(|s| !s.ended())
        || readers.dropped.load(Ordering::Acquire) < readers.made.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "the picture worker/readers never finished");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(readers.made.load(Ordering::Acquire) > 0, "the real thumbnail service ran");
    assert_eq!(readers.cloud_attempts.load(Ordering::SeqCst), 0, "neither panic-on-cloud reader was entered");
    library(&app, false);
    view.frame(&app, None);
}

/// Falsifier: clear the mark bits when building a tile instance.
#[test]
fn roll_badge_page_follows_scale_and_look_and_survives_redraws() {
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 8, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 8, true);
    draw(&app, &mut view, &gpu);
    let key = view.snapshot().unwrap().order.photos[0];
    view.session.as_ref().unwrap().model.marks(key.folder, vec![(key.row, 13)]);
    draw_until(&app, &mut view, &gpu, "the picture shows the mark", |v| {
        v.picture().unwrap().instances()[0].marks == 13
    });
    let picture = view.picture().unwrap();
    assert_eq!((picture.instances()[0].state, picture.instances()[0].marks), (0, 13));
    assert_eq!(picture.badge_builds, 1);
    // The filled corner is the flag colour on the empty tile.
    let cell = picture.instances()[0].cell;
    let corner = pixel(&gpu, picture.target().unwrap(), (cell[0] + cell[2] - 8.) as u32, (cell[1] + 8.) as u32);
    let accent = app.global::<ui::Theme>().get_accent();
    assert_eq!(corner, [accent.red(), accent.green(), accent.blue(), accent.alpha()]);
    for rating in [2, 3, 4] {
        view.session.as_ref().unwrap().model.marks(key.folder, vec![(key.row, rating)]);
        draw_until(&app, &mut view, &gpu, "another mark on the same page", |v| {
            v.picture().unwrap().instances()[0].marks == u32::from(rating)
        });
    }
    assert_eq!(view.picture().unwrap().badge_builds, 1, "mark changes reuse the page");
    app.set_glass_on(!app.get_glass_on());
    flush();
    draw(&app, &mut view, &gpu);
    assert_eq!(view.picture().unwrap().badge_builds, 2, "the new look has its own page");
    app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    app.window().set_size(slint::LogicalSize::new(1280., 800.));
    flush();
    draw(&app, &mut view, &gpu);
    assert_eq!(view.picture().unwrap().badge_builds, 3, "the new scale has its own page");
    library(&app, false);
    view.frame(&app, None);
}

/// Falsifiers: use Style's default accent; leave the legacy side fill at #141414;
/// omit a glyph colour when copying the window's palette; or omit palette values from
/// the drawing/page keys (the second conversion is made without changing the thumbnail key).
#[test]
fn roll_picture_interface_colours_follow_the_live_theme_conversion() {
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    app.set_glass_on(false);
    let tree = Tree::new(vec!["Event".into()], 3, None);
    // All tiles are cloud placeholders: no picture can cover the fill or add source colours.
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let mut view = view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM);
    library(&app, true);
    until(&app, &mut view, 3, true);
    let snap = view.snapshot().unwrap().clone();
    for (rank, marks) in [(0, 8), (1, 16), (2, 5)] {
        let key = snap.order.photos[rank];
        view.session
            .as_ref()
            .unwrap()
            .model
            .marks(key.folder, vec![(key.row, marks)]);
    }
    draw_until(&app, &mut view, &gpu, "all three marks", |v| {
        v.picture()
            .unwrap()
            .instances()
            .iter()
            .map(|i| i.marks)
            .collect::<Vec<_>>()
            == [8, 16, 5]
    });
    let bytes = |c: slint::Color| [c.red(), c.green(), c.blue(), c.alpha()];
    let mut previous = None;
    for gamut in [Gamut::AdobeRgb, Gamut::DciP3, Gamut::P3Gamma22] {
        app.set_output_gamut(gamut.to_i32());
        crate::apply_theme_transform(&app);
        flush();
        let th = app.global::<ui::Theme>();
        let accent = bytes(th.get_accent());
        let fill = bytes(th.get_roll_side_legacy());
        assert_ne!(accent, [63, 140, 255, 255], "the conversion is nonidentity");
        assert_ne!(
            fill,
            [20, 20, 20, 255],
            "the neutral also follows the display curve"
        );
        if let Some(old) = previous {
            assert_ne!(accent, old, "the second profile changes the ink");
        }
        previous = Some(accent);
        let before = view.picture().unwrap().badge_builds;
        let revision = view.snapshot().unwrap().revision;
        assert!(
            view.picture().unwrap().wants_frame(
                &app,
                revision,
                view.pos(&app) - TOP_PAD - f64::from(app.get_under_top())
            ),
            "a stationary picture requests the changed palette"
        );
        draw(&app, &mut view, &gpu);
        let picture = view.picture().unwrap();
        assert_eq!(
            picture.badge_builds,
            before + 1,
            "the glyph page follows the same conversion"
        );
        let cells: Vec<_> = picture.instances().iter().map(|i| i.cell).collect();
        let at = |rank: usize, x: f32, y: f32| {
            pixel(
                &gpu,
                picture.target().unwrap(),
                (cells[rank][0] + x) as u32,
                (cells[rank][1] + y) as u32,
            )
        };
        assert_eq!(
            at(0, 1., 30.),
            accent,
            "the current-photo outline is the grid's converted accent"
        );
        assert_eq!(
            at(0, 50., 40.),
            fill,
            "the legacy side fill is converted once"
        );
        let glyphs: Vec<_> = cells.iter().map(|&[left, top, width, _]| {
            let (x, y) = ((left + width - 22.) as u32, (top + 4.) as u32);
            pixels(&gpu, picture.target().unwrap(), x, y, 18, 18)
        }).collect();
        let has_ink = |rank: usize, ink: slint::Color| {
            let ink = bytes(ink);
            glyphs[rank]
                .iter()
                .any(|p| p.iter().zip(ink).all(|(a, b)| a.abs_diff(b) <= 2))
        };
        assert!(has_ink(0, th.get_accent()), "the flag fill");
        assert!(has_ink(1, th.get_danger()), "the reject fill");
        assert!(
            has_ink(0, th.get_text()),
            "the flag glyph uses the converted text ink"
        );
        assert!(
            has_ink(1, th.get_text()),
            "the reject glyph uses the converted text ink"
        );
        assert!(
            has_ink(2, th.get_star()),
            "the rating digit uses the converted star ink"
        );
        // The rating's blank corner is its translucent converted fill over the converted tile.
        let badge = bytes(th.get_photo_badge());
        let expected = std::array::from_fn::<_, 4, _>(|ch| {
            if ch == 3 {
                255
            } else {
                (f32::from(badge[ch]) * f32::from(badge[3]) / 255.
                    + f32::from(fill[ch]) * (1. - f32::from(badge[3]) / 255.))
                    .round() as u8
            }
        });
        let rating_fill = at(2, cells[2][2] - 19., 7.);
        assert!(
            rating_fill
                .into_iter()
                .zip(expected)
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "rating fill {rating_fill:?}, expected {expected:?}"
        );
    }
    // The glass material keeps its exact straight-alpha input, independent of the output profile.
    app.set_glass_on(true);
    flush();
    draw(&app, &mut view, &gpu);
    let picture = view.picture().unwrap();
    let c = picture.instances()[0].cell;
    let glass = pixel(
        &gpu,
        picture.target().unwrap(),
        (c[0] + 50.) as u32,
        (c[1] + 40.) as u32,
    );
    assert_eq!(&glass[..3], &[0, 0, 0]);
    assert!(glass[3].abs_diff(82) <= 1);
    library(&app, false);
    view.frame(&app, None);
}
