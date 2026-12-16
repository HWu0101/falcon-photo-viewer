//! NO FRAME DRAWS THE ROW OF FOLDERS BEFORE IT IS DECIDED (24 November 2026; the owner: "the title bar flashes badly
//! when scrolling through the photos - it seems like there's a frame of the file path at full length then one at the
//! shortened length, thus making the length of that part change rapidly causing flickering"). Rig rows in the APP'S
//! order: the tick publishes the new names (`title_row::set_crumbs`, from `navigation::step_bookkeeping`; in the
//! Library `title_row::tick` itself, when the outline moves to a tile of another folder) and decides the row later in
//! the same tick (`title_row::tick`, from `library_bridge::frame_title`), with nothing between them (no pointer move, no
//! element lookup: both would instantiate the tree and let Slint measure early); then Slint draws ONE frame
//! (`test_rig::frame`, what Slint does at the start of a frame, and the handlers that are due). What that first frame
//! shows must already be the settled row. A child module of `title_bar_ways_tests.rs`, on its helpers; what a person
//! sees in pixels is drawn by the look lane (`platform-tests/stage_look_tbways.rs`, `FALCON_LOOK_TBHIDDEN=1`).

use std::path::Path;

use slint::Model;

use super::{glass_app, items, row, set_band, shown, Shown};
use crate::test_rig::{flush, frame};
use crate::title_row::{self, Crumb};
use crate::ui;

/// A photo in a deep folder (the drive, five folders, the file): at a band of 560 px the row cannot show it whole.
fn deep(file: &str) -> Vec<Crumb> {
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    let dir = "D:\\Photos\\Shoots\\2026-10-24 Harbour\\EOS R5 II\\100CANON";
    vec![
        c("D:", "D:\\", false),
        c("Photos", "D:\\Photos", false),
        c("Shoots", "D:\\Photos\\Shoots", false),
        c("2026-10-24 Harbour", "D:\\Photos\\Shoots\\2026-10-24 Harbour", false),
        c("EOS R5 II", "D:\\Photos\\Shoots\\2026-10-24 Harbour\\EOS R5 II", false),
        c("100CANON", dir, false),
        c(file, &format!("{dir}\\{file}"), true),
    ]
}

/// One frame as the window makes it after the tick: the tree instantiated at the frame's start, the handlers that are
/// due, then what is drawn.
fn draw(app: &ui::MainWindow) -> Shown {
    frame(app);
    flush();
    shown(app)
}

/// One photo step in the app's order: the names published and the row decided in one tick, then the frames that follow
/// (each after its own tick, as the app's timer runs one before each frame). Every frame's row; the last is the settled one.
fn step(app: &ui::MainWindow, list: &[Crumb], frames: usize) -> Vec<Shown> {
    title_row::set_crumbs(app, list);
    title_row::tick(app, None, None);
    let mut out = vec![draw(app)];
    for _ in 1..frames {
        title_row::tick(app, None, None);
        out.push(draw(app));
    }
    out
}

/// The row's own width as one frame draws it: from its first item's left edge to its last item's right edge.
fn span(s: &Shown) -> f32 {
    match (s.items.first(), s.items.last()) {
        (Some(a), Some(b)) => b.0 + b.2 - a.0,
        _ => 0.0,
    }
}

/// THE FIRST FRAME AFTER A PHOTO STEP IS THE SETTLED ROW, both ways: a path too long for the bar is shown shortened ("…"
/// first, the drive gone) from the very first frame that draws the new photo's names, with the same names, rooms and
/// rectangles as the frames after it.
///
/// FALSIFIER: the code this round started from (commit 9022f5ed, the rows' red run): the names' widths measured by
/// Slint's own hidden texts at the next frame (`TbRow.w`) and the row shown whole until then: the first frame draws the
/// whole path, every folder from the drive and no "…".
#[test]
fn the_first_frame_after_a_photo_step_is_the_settled_row() {
    for way in [1, 2] {
        let app = glass_app(way);
        set_band(&app, 560.0);
        row(&app, &deep("IMG_1017.JPG"), None);
        for file in ["IMG_1018.JPG", "DSC00042.ARW"] {
            let frames = step(&app, &deep(file), 4);
            let first = &frames[0];
            let kinds: Vec<(i32, &str)> = first.row.iter().map(|r| (r.0, r.1.as_str())).collect();
            assert_eq!(kinds.first().map(|k| k.0), Some(1), "way {way}, {file}: the first frame has the \"…\" first: {kinds:?}");
            assert!(!kinds.iter().any(|k| k.1 == "D:"), "way {way}, {file}: the first frame does not show the drive: {kinds:?}");
            assert_eq!(kinds.last().map(|k| k.1), Some(file), "way {way}, {file}: the first frame names the new photo: {kinds:?}");
            for (k, f) in frames.iter().enumerate().skip(1) {
                assert_eq!(first, f, "way {way}, {file}: frame {k} after the step differs from the first");
            }
        }
    }
}

/// NO FRAME'S ROW IS WIDER THAN ITS SETTLED ROW, both ways, at a narrow bar (the row shortened) and a wide one (shown
/// whole): photo after photo of different name lengths, each frame after a step is compared with the row it settles
/// on, the row's own width (its items, first to last) and its piece's.
///
/// FALSIFIER: as the first row's (the first frame draws the whole path, wider than the bar's room).
#[test]
fn no_frame_s_row_is_wider_than_its_settled_row() {
    let names = ["IMG_1017.JPG", "IMG_1017-Pano-edit-2.JPG", "DSC00042.ARW", "A.JPG", "IMG_1017 a long name for one photo.JPG", "IMG_1018.JPG"];
    for way in [1, 2] {
        for band in [560.0, 974.0] {
            let app = glass_app(way);
            set_band(&app, band);
            row(&app, &deep(names[0]), None);
            for file in names.iter().skip(1).chain(names.iter()) {
                let frames = step(&app, &deep(file), 4);
                let settled = frames.last().expect("frames");
                for (k, f) in frames.iter().enumerate() {
                    assert!(
                        span(f) <= span(settled) + 0.01 && f.piece.2 <= settled.piece.2 + 0.01,
                        "way {way}, band {band}, {file}, frame {k}: the row {} px in a piece of {} px is wider than its settled row {} px in {} px",
                        span(f),
                        f.piece.2,
                        span(settled),
                        settled.piece.2
                    );
                }
            }
        }
    }
}

/// THE LIBRARY: THE OUTLINE MOVES TO A TILE OF ANOTHER FOLDER, both ways. The tick publishes that folder's names and
/// decides its row in one call (`title_row::tick`), so the first frame already shows the settled row (shortened at a
/// narrow bar), outline after outline.
///
/// FALSIFIER: as the first row's (the first frame after the outline moves draws the folder's whole path).
#[test]
fn the_library_s_first_frame_after_the_outline_moves_is_the_settled_row() {
    // The Library's folder and the outlined folders in the platform's own form (`title_row::tick` keeps a folder only
    // under the Library's, by `Path::starts_with`, and names it by its components; on the Mac a backslash is part of a
    // name): Windows from the drive "D:\", the Mac from "/D".
    let lib = Path::new(if cfg!(windows) { "D:\\Photos\\Shoots" } else { "/D/Photos/Shoots" });
    let outlines = if cfg!(windows) {
        [
            "D:\\Photos\\Shoots\\2026-10-24 Harbour\\EOS R5 II\\100CANON",
            "D:\\Photos\\Shoots\\2026-11-02 Coast walk at dawn\\Card 2\\101CANON",
            "D:\\Photos\\Shoots\\Loose",
            "D:\\Photos\\Shoots\\2026-10-24 Harbour\\EOS R5 II\\100CANON",
        ]
    } else {
        [
            "/D/Photos/Shoots/2026-10-24 Harbour/EOS R5 II/100CANON",
            "/D/Photos/Shoots/2026-11-02 Coast walk at dawn/Card 2/101CANON",
            "/D/Photos/Shoots/Loose",
            "/D/Photos/Shoots/2026-10-24 Harbour/EOS R5 II/100CANON",
        ]
    };
    for way in [1, 2] {
        let app = glass_app(way);
        set_band(&app, 560.0);
        app.set_library_view(true);
        row(&app, &deep("IMG_1017.JPG"), Some(lib));
        for o in outlines {
            title_row::tick(&app, Some(lib), Some(Path::new(o)));
            let mut frames = vec![draw(&app)];
            for _ in 0..3 {
                title_row::tick(&app, Some(lib), Some(Path::new(o)));
                frames.push(draw(&app));
            }
            let last = Path::new(o).file_name().and_then(|n| n.to_str()).unwrap_or_default();
            assert_eq!(frames[0].row.last().map(|r| r.1.as_str()), Some(last), "way {way}, {o}: the first frame ends at the outlined photo's folder");
            for (k, f) in frames.iter().enumerate().skip(1) {
                assert_eq!(&frames[0], f, "way {way}, {o}: frame {k} after the outline moved differs from the first");
            }
        }
    }
}

/// RUST'S WIDTHS ARE THE WIDTHS THE ROW DRAWS: the measuring text Rust reads the moment it publishes
/// (`title_row::measure`, the window's `tb-measure`) gives every name the width its item draws it at, for Latin, accented,
/// CJK, long and short names and a file's two patterns, at 100, 125, 150 and 200 %. So the row Rust decides from them
/// is the row that is drawn.
///
/// FALSIFIER: `font-size: Theme.font-body` on `tbmeasure` (main_window.slint): every width differs from the drawn one.
#[test]
fn rust_s_widths_are_the_widths_the_row_draws() {
    use slint::ComponentHandle;
    let names = ["D:", "Pictures", "海辺の散歩 2026", "Ünïcödé façade", "x", "IMG_8888.JPG", "IMG_0000.JPG", "照片", "Wide WWWW mmmm", "il1"];
    let list: Vec<Crumb> = names.iter().map(|n| Crumb { text: (*n).into(), path: format!("D:\\{n}"), file: false }).collect();
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        let app = glass_app(1);
        app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
        crate::sync_theme_device_scale(&app.global::<ui::Theme>(), scale);
        set_band(&app, 2400.0);
        row(&app, &list, None);
        let texts: Vec<String> = app.get_tb_row().iter().map(|i| i.text.to_string()).collect();
        assert_eq!(texts, names, "{scale}: every name shown, no \"…\"");
        let g = title_row::gaps(&app);
        let it = items(&app);
        assert_eq!(it.len(), names.len(), "{scale}: one item a name");
        for (k, (r, n)) in it.iter().zip(names).enumerate() {
            // an item is its name and what stands after a folder's (the row's last has no room before a next name)
            let drawn = r.2 - (g.name_after + g.arrow + if k + 1 < it.len() { g.next } else { 0.0 });
            let rust = title_row::measure(&app, n);
            assert!(rust > 0.0 && (drawn - rust).abs() < 1e-3, "{scale}, \"{n}\": drawn {drawn} px, Rust measured {rust} px");
        }
    }
}
