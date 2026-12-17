//! Rows for the slice headings of the Library's roll (`roll_headings.rs`). Each row names the edit that makes it fail.
use super::*;
use crate::support::exif_datetime_epoch as key;
use std::collections::HashMap;

/// The count's three forms.
///
/// FALSIFIER: write `photos` for every count (`1 photos`); or group the digits of a large number with a comma
/// (`12,345 photos`).
#[test]
fn headings_the_count_says_one_photo_and_writes_a_large_number_in_plain_digits() {
    assert_eq!(count_words(1), "1 photo");
    assert_eq!(count_words(412), "412 photos");
    assert_eq!(count_words(12_345), "12345 photos");
    assert_eq!(count_words(2), "2 photos");
}

/// The span's four forms, as drawn: the shortest that names both ends without repeating what they share.
///
/// FALSIFIER: always write both ends in full (`24 October 2026 – 25 October 2026`); or use a hyphen for the en dash;
/// or take the day from the key divided by 86,400 without the calendar (`civil`): the day and the month are wrong.
#[test]
fn headings_the_span_has_four_forms() {
    let k = |s: &str| key(s).expect("a date");
    assert_eq!(span_words(k("2026:10:26 08:00:00"), k("2026:10:26 23:59:59")), "26 October 2026");
    assert_eq!(span_words(k("2026:10:24 00:00:00"), k("2026:10:25 23:59:59")), "24 – 25 October 2026");
    assert_eq!(span_words(k("2026:10:30 12:00:00"), k("2026:11:02 12:00:00")), "30 October – 2 November 2026");
    assert_eq!(span_words(k("2026:12:30 12:00:00"), k("2027:01:02 12:00:00")), "30 December 2026 – 2 January 2027");
    // The same day number in two months, the same month in two years, a leap day, a day before 1970.
    assert_eq!(span_words(k("2026:01:05 12:00:00"), k("2026:02:05 12:00:00")), "5 January – 5 February 2026");
    assert_eq!(span_words(k("2025:03:01 12:00:00"), k("2026:03:01 12:00:00")), "1 March 2025 – 1 March 2026");
    assert_eq!(span_words(k("2024:02:29 00:00:00"), k("2024:03:01 00:00:00")), "29 February – 1 March 2024");
    assert_eq!(span_words(k("1969:12:31 23:00:00"), k("1969:12:31 23:30:00")), "31 December 1969");
}

/// Falsifiers: translate month names alone, leave the weekday first, repeat the year for
/// a shared year, or translate a real folder called Picks as if it were a category.
#[test]
fn chinese_headings_use_calendar_order_and_keep_actual_folder_names() {
    let k = |s| key(s).unwrap();
    let first = k("2026:10:25 06:12:00");
    let last = k("2026:10:25 18:40:00");
    let (_model, snapshot) = timeline_headings(&[("Harbour", 1), ("Other", 1)], |folder, _| {
        if folder == "Harbour" { first } else { last }
    });
    crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
    assert_eq!(day_words(&snapshot, 0, 2026).unwrap(),
        ("10月25日 周日".into(), "2 个文件夹 · 2 张照片 · 06:12 – 18:40".into()));
    assert_eq!(day_words(&snapshot, 0, 2027).unwrap().0, "2026年10月25日 周日");
    assert_eq!(detail_words(1, Some((first, last)), true), "1 张照片 · 2026年10月25日");
    assert_eq!(span_words(first, k("2026:10:26 00:00:00")), "2026年10月25日 – 26日");
    assert_eq!(span_words(first, k("2026:11:02 00:00:00")), "2026年10月25日 – 11月2日");
    assert_eq!(span_words(first, k("2027:01:02 00:00:00")), "2026年10月25日 – 2027年1月2日");
    assert_eq!(category_words(Category::Picks), Some("已选"));
    assert_eq!(category_words(Category::Exports), Some("已导出"));
    assert_eq!(part_words("/ Picks / export"), "/ Picks / export");
    crate::i18n::use_english();
    assert_eq!(day_words(&snapshot, 0, 2026).unwrap().0, "Sunday 25 October");
}

/// A shoot's own group reads the shoot's name; its Picks and Exports read their category alone, with no slash and no
/// shoot name (the owner, 27 November 2026: "just naming it's category would give enough information"). Checked in
/// `name_words`, and in the headings the window is given (`place_in_year`, which `place` calls): on a made-up Folder
/// roll the shoot's heading reads its name, and the same slice made the shoot's Picks or Exports reads the word.
///
/// FALSIFIER: give `name_words` back the folder's name for a Picks or Exports slice; or the shoot's name before the
/// word ("2026-10-24 Harbour / Exports", as before 27 November 2026); or, in `place_in_year`, hand `slice.name` over
/// without `name_words`.
#[test]
fn headings_an_exports_slice_says_exports_after_its_shoots_name() {
    let (_model, roll) = folder_headings(&[("2026-10-24 Harbour", 3), ("Walk", 2)]);
    let at = roll.order.slices.iter().position(|s| s.name.as_ref() == "2026-10-24 Harbour").expect("the shoot's slice");
    assert_eq!(name_words(&roll.order.slices[at]), "2026-10-24 Harbour");
    let app = boot(800.0, 600.0, 1.0);
    let view = View { pos: TOP_PAD, width: 800.0, height: 600.0, reach: 0.0, scale: 1.0 };
    let names = |app: &ui::MainWindow| heads_of(app).into_iter().map(|h| h.0).collect::<Vec<_>>();
    place_in_year(&app, &roll, &view, 0);
    assert_eq!(names(&app).len(), roll.order.slices.len(), "premise: every slice's heading is in view");
    assert_eq!(names(&app)[at], "2026-10-24 Harbour", "the shoot's heading: its name alone");
    for (n, (category, word)) in [(Category::Exports, "Exports"), (Category::Picks, "Picks")].into_iter().enumerate() {
        let mut copy = heading_snapshot_copy(&roll);
        copy.revision += 1 + n as u64;
        copy.order.slices[at].category = category;
        copy.order.slices[at].holder = Some("2026-10-24 Harbour".into());
        assert_eq!(name_words(&copy.order.slices[at]), word);
        place_in_year(&app, &copy, &view, 0);
        assert_eq!(names(&app)[at], word, "the shoot's {word}: the category alone");
    }
    clear(&app);
}

/// The count alone while the slice's dates are being read, and the span once they are in.
///
/// FALSIFIER: drop the `settled` test in `detail_words` (a span of the dates read so far shows while they are being
/// read, and changes under the person's eyes); or write a place-holder when there is no span.
#[test]
fn headings_the_detail_is_the_count_alone_until_the_dates_are_in() {
    let span = Some((key("2026:10:24 09:00:00").unwrap(), key("2026:10:25 18:00:00").unwrap()));
    assert_eq!(detail_words(412, span, false), "412 photos");
    assert_eq!(detail_words(412, None, false), "412 photos");
    assert_eq!(detail_words(412, span, true), "412 photos · 24 – 25 October 2026");
    assert_eq!(detail_words(1, None, true), "1 photo", "dates in, none of them known: the count alone");
}

/// The hint replaces the name chips (the owner, 27 November 2026: "normally it's just categories and a small hint of
/// how many folders is that combination from"; "Count, names on hover"): a group of more than one folder that gives
/// photos says how many ("3 folders") and its tooltip lists them, one line each, as their expanded headings read; a
/// group of one folder has neither; an expanded group's heading keeps its hint, its folders' headings read their paths
/// and have none.
///
/// FALSIFIER: in `hint_words` give a hint to a group of one folder (`n > 0`), or to a folder's heading in an expanded
/// group; or in `tip_words` join the folders' names without their paths, or on one line.
#[test]
fn headings_one_chip_for_each_direct_subfolder_that_gives_photos() {
    use crate::roll_model::Part;
    let (_model, roll) = folder_headings(&[("Trip", 3)]);
    let part = |path: &str, photos: usize| Part { folder: 0, path: path.into(), photos, span: None };
    let mut slice = roll.order.slices[0].clone();
    slice.parts = Arc::from([part("/", 3)]);
    assert_eq!((hint_words(&slice), tip_words(&slice)), (String::new(), String::new()), "one folder: no hint");
    slice.parts = Arc::from([part("/", 1), part("/ day1", 1), part("/ day1 / raw", 1)]);
    assert_eq!(hint_words(&slice), "3 folders");
    assert_eq!(tip_words(&slice), "(this folder)\n/ day1\n/ day1 / raw");
    slice.shape = Shape::Open { photos: 3 };
    assert_eq!((hint_words(&slice), name_words(&slice)), ("3 folders".to_owned(), "Trip".to_owned()), "expanded: the group's heading keeps its name and hint");
    slice.shape = Shape::Folder { group: 0, part: 1 };
    assert_eq!((hint_words(&slice), tip_words(&slice), name_words(&slice)), (String::new(), String::new(), "/ day1".to_owned()), "a folder's heading: its path, no hint");
}

// ───────────────────────────── The heading on the window ─────────────────────────────
// The real `MainWindow` under Slint's testing backend (no window), the real `RollModel` over made-up trees (an
// injected lister, no disk). The rig draws nothing: places and sizes are the elements' own, in real pixels; colours are
// proved by the source text and the tokens' values. `boot`, `flush`, `library`, `until`, `wheel`, `device`, `Uploader`
// and `real_gear` are `roll_view_tests.rs`'s helpers, copied (that file's are private to it and it is not edited).
use crate::{
    read_scheduler::DriveScheduler,
    roll_model::{Progress, RollModel},
    roll_picture::{Gear, UploadDoor, UploadWork},
    roll_thumbs::ThumbService,
    roll_view::{app_walk_config, RollView, END_PAD},
    support::volume::VolumeKind,
    ui,
};
use falcon_decode::{
    walk::{Lister, RootFacts},
    FolderScan, Shot, SrcKind, SubDir, WalkListing,
};
use i_slint_backend_testing::ElementHandle as E;
use slint::{wgpu_29::wgpu, ComponentHandle};
use std::{
    collections::{BTreeMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use crate::test_rig::{boot_photo_scaled as boot, flush_tree as flush};

fn library(app: &ui::MainWindow, on: bool) {
    app.set_library_view(on);
    flush();
}
/// The look: the new glass (with the soft edge, so the picture reaches under the title bar) or legacy blur.
fn look(app: &ui::MainWindow, glass: bool) {
    app.set_glass_on(glass);
    app.set_stage_under_on(glass);
    flush();
}
/// A wheel step at (`x`, `y`) of the window, in app px.
fn wheel(app: &ui::MainWindow, x: f32, y: f32, dy: f32) {
    use i_slint_core::{input::MouseEvent, lengths::LogicalPoint};
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(MouseEvent::Wheel {
        position: LogicalPoint::new(x, y),
        delta_x: 0.0,
        delta_y: dy,
        phase: i_slint_core::input::TouchPhase::Cancelled,
    });
    flush();
}
fn ctrl(app: &ui::MainWindow, down: bool) {
    let text: slint::SharedString = slint::platform::Key::Control.into();
    app.window().dispatch_event(if down { slint::platform::WindowEvent::KeyPressed { text } } else { slint::platform::WindowEvent::KeyReleased { text } });
}

/// A made-up tree under `R`: folders by their path below it (`Trip/A7`), each with a number of photos; the folders
/// on the way are made with none.
struct Nest {
    dirs: HashMap<PathBuf, (Vec<String>, usize)>,
}
impl Nest {
    fn new(folders: &[(&str, usize)]) -> Arc<Self> {
        let mut dirs: HashMap<PathBuf, (Vec<String>, usize)> = HashMap::new();
        dirs.insert(PathBuf::from("R"), (Vec::new(), 0));
        for (path, photos) in folders {
            let mut at = PathBuf::from("R");
            for part in path.split('/') {
                let subs = &mut dirs.get_mut(&at).unwrap().0;
                if !subs.iter().any(|s| s == part) {
                    subs.push(part.to_string());
                }
                at.push(part);
                dirs.entry(at.clone()).or_default();
            }
            dirs.get_mut(&at).unwrap().1 = *photos;
        }
        Arc::new(Self { dirs })
    }
    /// `shoots` folders directly under `R`, `per` photos each.
    fn flat(shoots: usize, per: usize) -> Arc<Self> {
        let names: Vec<String> = (0..shoots).map(|i| format!("s{i:04}")).collect();
        Self::new(&names.iter().map(|n| (n.as_str(), per)).collect::<Vec<_>>())
    }
}
impl Lister for Nest {
    fn root(&self, _: &Path) -> RootFacts {
        RootFacts::default()
    }
    fn list(&self, path: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let (subs, photos) = self.dirs.get(path).cloned().unwrap_or_default();
        Ok(WalkListing {
            scan: FolderScan {
                shots: (0..photos)
                    .map(|i| Shot {
                        id: i,
                        name: format!("p{i:06}"),
                        has_raw: false,
                        has_jpg: true,
                        raw: None,
                        jpg: Some(path.join(format!("p{i:06}.jpg"))),
                        kind: SrcKind::Jpeg,
                        cloud_placeholder: false,
                        sniffed: None,
                    })
                    .collect(),
                appledouble: 0,
                metadata: BTreeMap::new(),
                enumerate_ms: 0,
                headers_ms: 0,
                finish_ms: 0,
                header_reads: 0,
                readers: 1,
                changed_sources: HashSet::new(),
            },
            subdirs: subs.iter().map(|n| SubDir { name: n.as_str().into(), link: false, attrs: 0, st_flags: 0, dev: None }).collect(),
            markers: vec![false],
        })
    }
}
fn view_over(app: &ui::MainWindow, tree: &Arc<Nest>, gear: Option<Gear>) -> RollView {
    let t = tree.clone();
    RollView::with(app, Box::new(move |root, width, size| RollModel::start(t.clone(), root, app_walk_config(), width, size)), gear)
}
/// Frames until the roll holds `photos` photos and its walk has ended (sixty seconds at most).
fn until(app: &ui::MainWindow, view: &mut RollView, photos: usize) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        view.frame(app, Some(Path::new("R")));
        if view.snapshot().is_some_and(|s| s.order.photos.len() == photos && s.progress == Progress::Finished) {
            // Every row starts from the roll's TOP, whatever order the folders arrived in: a slice that arrives above
            // the first tile in view moves the roll down with that tile (the roll's "first tile stays" rule), so on a
            // busy machine a row could begin below the first heading (seen 17 November 2026).
            app.invoke_roll_seek(0.0);
            view.frame(app, Some(Path::new("R")));
            flush();
            return;
        }
        assert!(Instant::now() < end, "the roll never reached {photos} photos");
        std::thread::yield_now();
    }
}
/// The picture's view as `RollView::render` makes it.
fn view_now(app: &ui::MainWindow, view: &RollView) -> View {
    View {
        pos: view.pos(app),
        width: f64::from(app.get_roll_view_w()),
        height: f64::from(app.get_roll_view_h()),
        reach: f64::from(app.get_under_top()),
        scale: f64::from(app.window().scale_factor()),
    }
}
/// One tick, then the headings placed for the view as `render` places them (no device needed).
fn show(app: &ui::MainWindow, view: &mut RollView) -> (Arc<RollSnapshot>, View) {
    view.frame(app, Some(Path::new("R")));
    let snap = view.snapshot().expect("a snapshot").clone();
    let v = view_now(app, view);
    place(app, &snap, &v);
    flush();
    (snap, v)
}
/// The elements with this id, each `[x, y, width, height]` in REAL pixels of the window.
fn boxes(app: &ui::MainWindow, id: &str) -> Vec<[f64; 4]> {
    let s = f64::from(app.window().scale_factor());
    E::find_by_element_id(app, id)
        .map(|e| {
            let (p, z) = (e.absolute_position(), e.size());
            [f64::from(p.x) * s, f64::from(p.y) * s, f64::from(z.width) * s, f64::from(z.height) * s]
        })
        .collect()
}
fn opacities(app: &ui::MainWindow, id: &str) -> Vec<f32> {
    E::find_by_element_id(app, id).map(|e| e.computed_opacity()).collect()
}
#[track_caller]
fn near(got: f64, want: f64, what: &str) {
    assert!((got - want).abs() < 0.02, "{what}: {got} is not {want}");
}
#[track_caller]
fn whole(got: f64, what: &str) {
    assert!((got - got.round()).abs() < 0.02, "{what}: {got} is not whole real pixels");
}
fn heads_of(app: &ui::MainWindow) -> Vec<(String, String, String)> {
    app.get_roll_heads().iter().map(|h| (h.name.to_string(), h.detail.to_string(), h.hint.to_string())).collect()
}
fn tops_of(app: &ui::MainWindow) -> Vec<i32> {
    app.get_roll_head_tops().iter().collect()
}
/// The slices whose headings the picture's range holds, by the layout.
fn in_view(snap: &RollSnapshot, v: &View) -> Vec<usize> {
    let top = v.pos - TOP_PAD - v.reach;
    snap.layout.headings_in(top..top + v.reach + v.height)
}
/// Every heading on the window stands on its tiles: its top is 28 px above its slice's first row of tiles, in real
/// pixels counted from the picture's top, with the picture's own rounding of that row. Returns how many were looked at.
#[track_caller]
fn on_their_tiles(app: &ui::MainWindow, snap: &RollSnapshot, v: &View) -> usize {
    let ids = in_view(snap, v);
    let (img, heads, tops) = (boxes(app, "RollStage::rollimage")[0], boxes(app, "RollStage::head"), tops_of(app));
    assert_eq!((heads.len(), tops.len()), (ids.len(), ids.len()), "a heading for each slice the picture holds");
    let top = v.pos - TOP_PAD - v.reach;
    for (i, &ix) in ids.iter().enumerate() {
        let tile = snap.layout.tile_rect(snap.order.slices[ix].ranks.start).expect("the slice's first tile");
        let row = ((tile.y - top) * v.scale).round(); // `snapped_cell`, roll_picture.rs
        assert_eq!(f64::from(tops[i]), row - 28.0 * v.scale, "slice {ix} at {}: the heading's top, in the picture's real pixels", v.pos);
        near(heads[i][1] - img[1], row - 28.0 * v.scale, "the element's top from the picture's");
        near(heads[i][3], 28.0 * v.scale, "the heading's height");
        assert!(tops[i].abs() < 100_000, "a small number, whatever the roll's length: {}", tops[i]);
    }
    ids.len()
}

/// The heading's parts stand in the layout's heading rectangle exactly as the picked drawing's table says, in real
/// pixels, at 100, 150 and 200 %, with the new glass and with legacy blur.
///
/// FALSIFIER: in roll_heading.slint give `nametext` `x: 0px` (the name on the tiles' left edge, not 12 px right of
/// it); or `detailtext` `y: 0px` or `height: 16px`; or 8 px for the 10 px before the hint; or drop `whole(...)` from a
/// width (the next box begins on a part of a real pixel); in `place`, hand `r.x` over unscaled (the heading leaves the
/// tiles' left edge at 150 %).
#[test]
fn headings_stand_in_the_layouts_rectangle_as_the_table_says() {
    for glass in [false, true] {
        for scale in [1.0f32, 1.5, 2.0] {
            // Ten Medium columns with enough height to keep both slices' headings in view.
            let app = boot(1960.0, 1200.0, scale);
            look(&app, glass);
            let tree = Nest::new(&[("Trip", 3), ("Trip/A7", 40), ("Trip/Z9", 30), ("Walk", 5)]);
            let mut view = view_over(&app, &tree, None);
            library(&app, true);
            until(&app, &mut view, 78);
            let (snap, v) = show(&app, &mut view);
            let s = v.scale;
            assert_eq!(v.reach > 0.0, glass, "the picture reaches under the title bar with the new glass only");
            assert_eq!(heads_of(&app), [("Trip".to_owned(), "73 photos".to_owned(), "3 folders".to_owned()), ("Walk".to_owned(), "5 photos".to_owned(), String::new())]);
            assert_eq!(on_their_tiles(&app, &snap, &v), 2);
            let img = boxes(&app, "RollStage::rollimage")[0];
            let (heads, names, details, hints) = (boxes(&app, "RollStage::head"), boxes(&app, "RollHeading::nametext"), boxes(&app, "RollHeading::detailtext"), boxes(&app, "RollHeading::hint"));
            assert_eq!((names.len(), details.len(), hints.len()), (2, 2, 1), "one hint: a group of one folder has none");
            for i in 0..2 {
                let (r, slice) = (snap.layout.heading_rect(i).unwrap(), &snap.order.slices[i]);
                let first = snap.layout.tile_rect(slice.ranks.start).unwrap();
                assert_eq!((r.h, r.x, r.y + r.h), (28.0, first.x, first.y), "the layout's rectangle: 28 high, on the tiles' left edge, ending where the tiles begin");
                let (h, n, d) = (heads[i], names[i], details[i]);
                near(h[0] - img[0], (r.x * s).round(), "the heading's left: the tiles' left edge as the picture rounds it");
                near(h[0] + h[2] - img[0], ((r.x + r.w) * s).round(), "the heading's right: the rectangle's");
                near(n[0], h[0] + 12.0 * s, "the name: 12 px right of the tiles' left edge (16 px from the window's)");
                near(n[1], h[1], "the name: at the rectangle's top");
                near(n[3], 16.0 * s, "the name's box: 16 high");
                near(d[0], n[0] + n[2] + 8.0 * s, "the detail: 8 px after the name's box ends");
                near(d[1], h[1] + s, "the detail: 1 px lower than the name");
                near(d[3], 15.0 * s, "the detail's box: 15 high");
                assert!(n[2] > 0.0 && d[2] > 0.0);
                whole(n[2], "the name's width");
                whole(d[2], "the detail's width");
            }
            // The first slice fills its first row: the rectangle ends on the tiles' right edge.
            let (r, slice) = (snap.layout.heading_rect(0).unwrap(), &snap.order.slices[0]);
            let row_y = snap.layout.tile_rect(slice.ranks.start).unwrap().y;
            let right = slice.ranks.clone().map(|k| snap.layout.tile_rect(k).unwrap()).take_while(|t| t.y == row_y).map(|t| t.x + t.w).fold(0.0, f64::max);
            assert_eq!(r.x + r.w, right, "the line ends at the tiles' right edge");
            let (h, d) = (heads[0], details[0]);
            let c = hints[0];
            near(c[0], d[0] + d[2] + 10.0 * s, "the hint: 10 px after the detail ends");
            near(c[1], h[1], "the hint: at the rectangle's top");
            near(c[3], 16.0 * s, "the hint: 16 high");
            whole(c[2], "the hint's width");
            whole(c[0] - img[0], "the hint's left");
            let (words, arrow) = (boxes(&app, "HeadChip::chiptext")[0], boxes(&app, "HeadChip::chiparrow")[0]);
            near(words[0], c[0] + 5.0 * s, "the hint's words: 5 px in");
            near(arrow[0], words[0] + words[2] + s, "the arrow: 1 px after the words");
            assert!(arrow[0] + arrow[2] <= c[0] + c[2] + 0.02, "the arrow inside the hint");
            assert_eq!(opacities(&app, "RollHeading::hint"), [1.0], "the hint fits");
            library(&app, false);
            view.frame(&app, None);
        }
    }
}

/// The tokens of the picked drawing hold its values in the booted window's `Theme` (the rig draws nothing): the
/// name's ink `#f7f7f7` at 13 px, the detail's `#a3a3a3` at 12 px, the chips' black 32 % and the dark badge's 80 %
/// near-black, 9 px chip words, a 4 px chip corner.
///
/// FALSIFIER: `font-md: 13px;` in the theme; or `text-mute: #b0b0b0;`.
#[test]
fn headings_look_is_each_looks_tokens() {
    let app = boot(1600.0, 1000.0, 1.0);
    let (th, c) = (app.global::<ui::Theme>(), slint::Color::from_argb_u8);
    assert_eq!((th.get_text(), th.get_text_mute()), (c(255, 0xf7, 0xf7, 0xf7), c(255, 0xa3, 0xa3, 0xa3)));
    assert_eq!((th.get_photo_badge(), th.get_badge_bg()), (c(0x52, 0, 0, 0), c(0xcc, 0x0a, 0x0a, 0x0a)));
    assert_eq!((th.get_font_body(), th.get_font_md(), th.get_font_xs(), th.get_radius_xs()), (13.0, 12.0, 9.0, 4.0));
}

/// On the tiles at every position: at roll positions that are not whole pixels, at every scale Windows offers, and far
/// down a long tree (beyond one scroll band, near 17.8 million px), a heading's top is exactly 28 px above its first
/// row of tiles in real pixels, by the picture's own rounding of that row.
///
/// FALSIFIER: in `place`, take the top from the view's own (`v.pos - TOP_PAD`, without the reach: the headings stand a
/// title bar's height off with the new glass); or round the heading alone (`((r.y - top) * v.scale).floor()`: off by
/// one real pixel at part positions); or hand the place over in app px as an `f32` of the roll's own coordinate (at
/// 17.8 million px a part of a pixel is lost and the small-number check fails).
#[test]
fn headings_stay_on_their_tiles_at_every_position() {
    for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
        let app = boot(700.0, 800.0, scale);
        look(&app, scale > 1.4);
        let tree = Nest::flat(40, 7);
        let mut view = view_over(&app, &tree, None);
        library(&app, true);
        until(&app, &mut view, 280);
        let mut looked = 0;
        for step in [0.0f32, -0.25, -0.25, -0.25, -0.25, -0.5, -33.25, -0.75, -101.5, -0.25, -260.25, 17.75] {
            wheel(&app, 350.0, 400.0, step);
            let (snap, v) = show(&app, &mut view);
            looked += on_their_tiles(&app, &snap, &v);
        }
        assert!(looked >= 24, "headings were in view at every position: {looked}");
        library(&app, false);
        view.frame(&app, None);
    }
    // Large keeps one column at this width, giving the precision check 300,000 rows.
    let app = boot(200.0, 800.0, 1.5);
    app.set_roll_tile_w(crate::roll_layout::CellSize::LARGE.width as f32);
    look(&app, true);
    let tree = Nest::flat(2000, 150);
    let mut view = view_over(&app, &tree, None);
    library(&app, true);
    until(&app, &mut view, 300_000);
    let (total, h) = (TOP_PAD + view.snapshot().unwrap().layout.height() + END_PAD, f64::from(app.get_roll_view_h()));
    // To a slice's start near 17.8 million px, then on in parts of a pixel.
    let near_far = view.snapshot().unwrap().layout.headings_in(17_800_000.0..17_900_000.0)[0];
    let y = view.snapshot().unwrap().layout.heading_rect(near_far).unwrap().y;
    app.invoke_roll_seek(((y - 300.0) / (total - h)) as f32);
    let mut looked = 0;
    for _ in 0..12 {
        wheel(&app, 100.0, 400.0, -0.25);
        let (snap, v) = show(&app, &mut view);
        assert!(v.pos > 17_000_000.0, "{}", v.pos);
        looked += on_their_tiles(&app, &snap, &v);
    }
    assert!(looked >= 12, "a heading was in view far down: {looked}");
    library(&app, false);
    view.frame(&app, None);
}

/// Too long for the line: a hint that does not fit whole is absent (and takes no pointer); a name too long for the
/// line is cut and its detail and hint are gone; between the two the hint goes first, then the detail is cut before
/// the name; nothing is drawn past the tiles' right edge.
///
/// FALSIFIER: in roll_heading.slint drop the hint's `opacity` line (a hint is drawn across the tiles' right edge); or
/// drop `max(0px, root.width - self.x)` from the name's width (a long name runs out of the window); or cut the name
/// before the detail (give `nametext` the width left after the detail).
#[test]
fn headings_too_long_for_the_line_lose_chips_then_the_detail_then_the_name() {
    let app = boot(1000.0, 16000.0, 1.0);
    // Names of growing length, each a group of two folders (3 photos and 1 in a folder inside): the same detail
    // ("4 photos") and the same hint ("2 folders") on every heading.
    let lengths: Vec<usize> = (1..=80).map(|i| i * 3).collect();
    let mut folders: Vec<(String, usize)> = Vec::new();
    for &n in &lengths {
        let name = format!("N{}", "m".repeat(n));
        folders.push((format!("{name}/x"), 1));
        folders.push((name, 3));
    }
    let tree = Nest::new(&folders.iter().map(|(p, n)| (p.as_str(), *n)).collect::<Vec<_>>());
    let mut view = view_over(&app, &tree, None);
    library(&app, true);
    until(&app, &mut view, 4 * lengths.len());
    let (snap, v) = show(&app, &mut view);
    assert_eq!(on_their_tiles(&app, &snap, &v), lengths.len(), "every heading is in view");
    let (heads, names, details) = (boxes(&app, "RollStage::head"), boxes(&app, "RollHeading::nametext"), boxes(&app, "RollHeading::detailtext"));
    // (The rig's search leaves out an element that lies wholly outside the layer's cut: found by its heading's row.)
    let hints: Vec<_> = boxes(&app, "RollHeading::hint").into_iter().zip(opacities(&app, "RollHeading::hint")).collect();
    assert!(heads_of(&app).iter().all(|h| h.2 == "2 folders"), "premise: a hint on every heading");
    let right = heads[0][0] + heads[0][2];
    let full_detail = details[0][2];
    let (mut whole_hint, mut whole_detail, mut cut_detail, mut cut_name) = (0, 0, 0, 0);
    let mut last = 0.0;
    assert_eq!(names.len(), heads.len());
    for i in 0..heads.len() {
        // A detail with no room is not shown (the rig's search leaves it out): found by its heading's row.
        let (n, d) = (names[i], details.iter().copied().find(|d| (d[1] - heads[i][1] - 1.0).abs() < 0.02).unwrap_or([right, 0.0, 0.0, 0.0]));
        let hint = hints.iter().find(|(c, _)| (c[1] - heads[i][1]).abs() < 0.02).filter(|(_, o)| *o == 1.0);
        assert!(n[0] + n[2] <= right + 0.02 && d[2] >= 0.0 && (d[2] == 0.0 || d[0] + d[2] <= right + 0.02), "slice {i}: nothing past the tiles' right edge");
        assert!(hint.is_none_or(|(c, _)| c[0] + c[2] <= right + 0.02), "slice {i}: a shown hint fits whole");
        assert!(n[2] >= last, "a longer name is never given a narrower box");
        last = n[2];
        if hint.is_some() {
            whole_hint += 1;
            assert!((d[2] - full_detail).abs() < 0.02 && whole_detail + cut_detail + cut_name == 0, "slice {i}: a hint only beside a whole detail, before any heading lost its hint");
        } else if (d[2] - full_detail).abs() < 0.02 {
            whole_detail += 1;
            assert_eq!(cut_detail + cut_name, 0, "whole details come first");
        } else if d[2] > 0.0 {
            cut_detail += 1;
            assert!(d[2] < full_detail && cut_name == 0);
            near(d[0] + d[2], right, "a cut detail ends at the tiles' right edge");
        } else {
            cut_name += usize::from((n[0] + n[2] - right).abs() < 0.02);
        }
    }
    assert!(whole_hint > 0 && whole_detail > 0 && cut_detail > 0 && cut_name > 1, "all four states were met: {whole_hint} with the hint, {whole_detail} with a whole detail and no hint, {cut_detail} with the detail cut, {cut_name} with the name cut to the line");
    library(&app, false);
    view.frame(&app, None);
}

/// Bounded work: scrolling a long tree, the list of headings is rewritten only when the set in view changes, and the
/// words made are the headings in view; a move inside the same set changes the tops only.
///
/// FALSIFIER: in `place`, drop `s.slices == slices` from the test and rewrite the list on every call (a rewrite a
/// frame); or make the words of every slice of the snapshot (the work grows with the roll).
#[test]
fn headings_are_rewritten_only_when_the_set_in_view_changes() {
    let work = |shoots: usize, per: usize| {
        let app = boot(1700.0, 1000.0, 1.0);
        let tree = Nest::flat(shoots, per);
        let mut view = view_over(&app, &tree, None);
        library(&app, true);
        until(&app, &mut view, shoots * per);
        app.invoke_roll_seek(0.5);
        let (snap, v) = show(&app, &mut view);
        let before = (REWRITES.with(Cell::get), HEAD_WORK.with(Cell::get));
        let (mut set, mut changes, mut most) = (in_view(&snap, &v), 0, 0);
        for _ in 0..100 {
            wheel(&app, 800.0, 500.0, -72.0);
            let (snap, v) = show(&app, &mut view);
            let now = in_view(&snap, &v);
            most = most.max(now.len());
            if now != set {
                changes += 1;
                set = now;
            }
        }
        // Parts of a pixel inside one set: the tops move, the list is the same list. Where a heading enters or leaves
        // within the next 2 px (it depends on the layout's row heights), one more wheel step on finds a place inside one.
        let (list, tops, rewrites) = loop {
            let start = (app.get_roll_heads(), tops_of(&app), REWRITES.with(Cell::get));
            let mut inside = true;
            for step in [-0.25; 8].into_iter().chain([-72.0]) {
                if step < -1.0 && inside {
                    break;
                }
                wheel(&app, 800.0, 500.0, step);
                let (snap, v) = show(&app, &mut view);
                let now = in_view(&snap, &v);
                most = most.max(now.len());
                if now != set {
                    (changes, set, inside) = (changes + 1, now, false);
                }
            }
            if inside {
                break start;
            }
        };
        assert!(app.get_roll_heads() == list && REWRITES.with(Cell::get) == rewrites, "no rewrite while the set stays");
        assert_eq!(tops_of(&app), tops.iter().map(|t| t - 2).collect::<Vec<_>>(), "the tops followed the roll by 2 px");
        library(&app, false);
        view.frame(&app, None);
        (REWRITES.with(Cell::get) - before.0, HEAD_WORK.with(Cell::get) - before.1, changes, most)
    };
    let (small, large) = (work(20, 100), work(2000, 150));
    for (rewrites, made, changes, most) in [small, large] {
        assert!(changes > 3, "the set in view changed while scrolling: {changes}");
        assert_eq!(rewrites, changes, "a rewrite for each change of the set, and no other");
        assert!(made <= changes * most && most <= 12, "words only for the headings in view: {made} for {changes} sets of at most {most}");
    }
}

/// A heading takes no pointer (except its hint, whose click is `roll_groups_tests`'): the wheel over a heading scrolls
/// the roll as it does beside it, and Ctrl + wheel over a heading is the tile's size as beside it (and never scrolls).
///
/// FALSIFIER: put a `TouchArea` with a `scroll-event` that accepts into `RollHeading`, or one over the whole heading
/// (the headings' layer stands above `rollpointer` since 27 November 2026, for the hint).
#[test]
fn headings_take_no_pointer() {
    let app = boot(1600.0, 1000.0, 1.0);
    let tree = Nest::flat(30, 40);
    let mut view = view_over(&app, &tree, None);
    library(&app, true);
    until(&app, &mut view, 1200);
    let sized = Rc::new(Cell::new(0));
    let s = sized.clone();
    app.on_roll_size_wheel(move |_, _, _| s.set(s.get() + 1));
    wheel(&app, 800.0, 500.0, -300.0);
    // A point on a heading's name; 60 px lower is on the tiles under it.
    let on_heading = |app: &ui::MainWindow| {
        let n = boxes(app, "RollHeading::nametext").into_iter().find(|n| n[1] > 200.0 && n[1] < 700.0).expect("a heading in the middle of the view");
        ((n[0] + 4.0) as f32, (n[1] + 8.0) as f32)
    };
    show(&app, &mut view);
    let p0 = view.pos(&app);
    let (x, y) = on_heading(&app);
    wheel(&app, x, y, -40.0);
    show(&app, &mut view);
    let p1 = view.pos(&app);
    assert_eq!(p1 - p0, 40.0, "the wheel over a heading scrolls the roll");
    let (x, y) = on_heading(&app);
    wheel(&app, x, y + 60.0, -40.0);
    show(&app, &mut view);
    assert_eq!(view.pos(&app) - p1, 40.0, "and the same beside it");
    let p2 = view.pos(&app);
    let (x, y) = on_heading(&app);
    ctrl(&app, true);
    wheel(&app, x, y, -40.0);
    assert_eq!((sized.get(), view.pos(&app)), (1, p2), "Ctrl + wheel over a heading: the tile's size, no scroll");
    wheel(&app, x, y + 60.0, -40.0);
    assert_eq!((sized.get(), view.pos(&app)), (2, p2), "and the same beside it");
    ctrl(&app, false);
    library(&app, false);
    view.frame(&app, None);
}

struct Gpu(wgpu::Device, wgpu::Queue, wgpu::Instance);
fn device() -> Option<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: falcon_gpu::app_device_limits(&adapter.limits()), ..Default::default() })).ok().map(|(d, q)| Gpu(d, q, instance))
}
/// Owned test uploader. A panic releases it and joins it within a deadline.
struct Uploader {
    door: UploadDoor,
    stop: Arc<AtomicBool>,
    done: std::sync::mpsc::Receiver<()>,
    thread: Option<std::thread::JoinHandle<()>>,
    stops: Arc<Mutex<Vec<crate::roll_picture::Stop>>>,
}
impl Drop for Uploader {
    fn drop(&mut self) {
        let stops = self.stops.lock().unwrap().clone();
        for stop in &stops {
            stop.stop();
        }
        self.stop.store(true, Ordering::Release);
        if self.done.recv_timeout(Duration::from_secs(3)).is_ok() {
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        } else {
            eprintln!("test uploader did not stop within its deadline");
        }
        let end = Instant::now() + Duration::from_secs(3);
        while stops.iter().any(|s| !s.ended()) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
fn uploader(device: &wgpu::Device) -> Uploader {
    let (tx, rx) = std::sync::mpsc::channel::<UploadWork>();
    let (finished, done) = std::sync::mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let (d, ended) = (device.clone(), stop.clone());
    let thread = std::thread::spawn(move || {
        let mut stager = falcon_gpu::stage::Stager::new(false, 8 << 30, Arc::new(AtomicBool::new(false)));
        while !ended.load(Ordering::Acquire) {
            match rx.recv_timeout(Duration::from_millis(5)) {
                Ok(work) => work(&d, &mut stager),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            let _ = d.poll(wgpu::PollType::Poll);
        }
        let _ = finished.send(());
    });
    Uploader { door: Arc::new(move |w| tx.send(w).map_err(|e| e.0)), stop, done, thread: Some(thread), stops: Arc::new(Mutex::new(Vec::new())) }
}
/// The engine's own service with the real readers (the rows' trees are not on any disk: every tile stays empty).
fn real_gear(up: &Uploader) -> Gear {
    Gear {
        stops: Some(up.stops.clone()),
        upload: up.door.clone(),
        service: Arc::new(|_, output, colour_key| ThumbService::new(DriveScheduler::new(VolumeKind::InternalSsd, 2, 2), output, colour_key)),
        colour: Box::new(|| (falcon_color::Gamut::Srgb, 0)),
        wake: Arc::new(|| {}),
    }
}

/// The headings are placed by the call that hands the picture to the window (`RollView::render`), against the
/// picture's own tiles: after a frame of the window each heading's top is exactly 28 px above a row of the picture's
/// instances, on their left edge, at part positions too; and the session's end leaves no heading on the window.
///
/// FALSIFIER: drop the `roll_headings::place` line from `RollView::render` (no heading after a frame); or call it
/// from `frame` with the tick's position (a wheel step between the tick and the frame leaves the headings a step
/// behind the picture); or drop the `roll_headings::clear` line from `leave` (the last folder's headings stay).
#[test]
fn headings_are_placed_with_the_picture_and_end_with_the_session() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1600.0, 1500.0, 1.5);
    look(&app, true);
    let tree = Nest::flat(30, 40);
    let up = uploader(&gpu.0);
    let mut view = view_over(&app, &tree, Some(real_gear(&up)));
    library(&app, true);
    until(&app, &mut view, 1200);
    let mut looked = 0;
    for step in [0.0f32, -0.25, -0.25, -77.5, -0.25, -300.75] {
        view.frame(&app, Some(Path::new("R")));
        // A wheel step between the tick and the window's frame: the picture is drawn for the position at the frame.
        wheel(&app, 800.0, 500.0, step);
        view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
        flush();
        let (heads, tops) = (app.get_roll_heads(), tops_of(&app));
        let cells: Vec<[f32; 4]> = view.picture().expect("a picture").instances().iter().map(|i| i.cell).collect();
        assert!(heads.row_count() > 0 && heads.row_count() == tops.len() && !cells.is_empty(), "headings after a frame of the window");
        let v = view_now(&app, &view);
        let bottom = ((v.height + v.reach) * v.scale) as f32;
        for (h, top) in heads.iter().zip(&tops) {
            let under = (top + 42) as f32; // 28 px at 150 %
            if under >= bottom {
                continue; // the heading is the picture's last thing: its tiles begin below the picture
            }
            assert!(cells.iter().any(|c| c[1] == under && c[0] == h.x as f32), "a heading at {top} has a row of the picture's tiles at {under}, from its left edge {}", h.x);
            looked += 1;
        }
        let snap = view.snapshot().unwrap().clone();
        on_their_tiles(&app, &snap, &view_now(&app, &view));
    }
    assert!(looked >= 12);
    library(&app, false);
    view.frame(&app, None);
    flush();
    assert_eq!((app.get_roll_heads().row_count(), app.get_roll_head_tops().row_count(), E::find_by_element_id(&app, "RollStage::head").count()), (0, 0, 0), "the session's end leaves no heading");
}

// ───────────────────────────── The floating heading ─────────────────────────────
// The small label at the top left that names the slice the roll's upper edge lies in (`FloatHeading`,
// roll_heading.slint; `slice_at`, `float_shows` and `place` here). The same rig and the same helpers as the headings'
// rows above. The rig draws nothing: places and sizes are the elements' own; the look is the source's tokens.

/// The label as the window holds it: whether it shows, its name and its detail.
fn float_of(app: &ui::MainWindow) -> (bool, String, String) {
    let f = app.get_roll_float();
    (app.get_roll_float_on(), f.name.to_string(), f.detail.to_string())
}
/// Puts the roll at `pos` (as near as the scroll bar's fraction says it), then one tick and the headings.
fn stand_at(app: &ui::MainWindow, view: &mut RollView, pos: f64) -> (Arc<RollSnapshot>, View) {
    let (total, h) = (TOP_PAD + view.snapshot().expect("a snapshot").layout.height() + END_PAD, f64::from(app.get_roll_view_h()));
    app.invoke_roll_seek((pos / (total - h)) as f32);
    show(app, view)
}
/// The fade's end (the rig's clock stands still until it is moved).
fn settle() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(300));
    flush();
}
/// The pointer at (`x`, `y`) of the window, in app px: moved there (`None`), or its primary button pressed or released.
fn pointer(app: &ui::MainWindow, x: f32, y: f32, down: Option<bool>) {
    use i_slint_core::{input::MouseEvent, items::PointerEventButton, lengths::LogicalPoint};
    let (position, button) = (LogicalPoint::new(x, y), PointerEventButton::Left);
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(match down {
        None => MouseEvent::Moved { position, touch_finger_id: 0 },
        Some(true) => MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 },
        Some(false) => MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 },
    });
    flush();
}

/// What one position of the roll shows, read from the ELEMENTS on the window.
struct FloatSeen {
    /// The slice the label names, when it shows.
    slice: Option<usize>,
    /// The pixel rows of the upper slice's own heading still in view (0: just wholly out), when that heading is mounted.
    own_left: Option<f64>,
    /// From the label's lower edge to the nearest later heading's top, in real pixels, when one is mounted.
    gap: Option<f64>,
}
/// The label is what the rule says for this position, judged from the heading ELEMENTS on the window (their real
/// pixels) and the layout: the slice is the last whose heading begins at or above the roll's upper edge; the label
/// shows only when that slice's own heading has no pixel row under that edge and no later heading's top is nearer
/// than 8 px to the label's lower edge. When it shows: that slice's name and count, 2 px right of the tiles' left edge to the real
/// pixel, its top 8 px under the roll's upper edge.
#[track_caller]
fn float_checked(app: &ui::MainWindow, snap: &RollSnapshot, v: &View) -> FloatSeen {
    let s = v.scale;
    let y0 = v.pos - TOP_PAD;
    let at = (0..snap.order.slices.len()).take_while(|&i| snap.layout.heading_rect(i).is_some_and(|r| r.y <= y0)).last();
    let ids = in_view(snap, v);
    let (img, heads) = (boxes(app, "RollStage::rollimage")[0], boxes(app, "RollStage::head"));
    assert_eq!(heads.len(), ids.len(), "a heading element for each slice the picture holds");
    let edge = (img[1] + v.reach * s).round();
    let (box_top, box_bottom) = (edge + 8.0 * s, edge + 36.0 * s);
    let own_left = at.and_then(|at| ids.iter().position(|&i| i == at)).map(|k| (heads[k][1] + heads[k][3]).round() - edge);
    let gap = at.and_then(|at| ids.iter().zip(&heads).filter(|(i, _)| **i > at).map(|(_, h)| h[1].round() - box_bottom).reduce(f64::min));
    let want = at.filter(|_| own_left.is_none_or(|rows| rows <= 0.0) && gap.is_none_or(|g| g >= 8.0 * s));
    let (on, name, detail) = float_of(app);
    assert_eq!(on, want.is_some(), "at {}: the upper slice is {at:?}, its heading has {own_left:?} pixel rows in view, the next heading is {gap:?} real pixels under the label", v.pos);
    if let Some(at) = want {
        let slice = &snap.order.slices[at];
        assert_eq!((name, detail), (slice.name.to_string(), count_words(slice.ranks.len())), "at {}: the upper slice's name and count", v.pos);
        let (b, r) = (boxes(app, "RollStage::floathead")[0], snap.layout.heading_rect(at).unwrap());
        assert_eq!(snap.layout.tile_rect(slice.ranks.start).unwrap().x, r.x, "the heading's rectangle begins on the tiles' left edge");
        near(b[0] - img[0], (r.x * s).round() + (2.0 * s).round(), "the label's left: 2 px right of the tiles' left edge as the picture rounds it");
        near(b[1], box_top, "the label's top: 8 px under the roll's upper edge");
        whole(b[1], "the label's top");
        let f = app.get_roll_float();
        assert!(f.x.abs() < 100_000 && f.y.abs() < 100_000 && f.w.abs() < 100_000, "small numbers, whatever the roll's length");
    }
    FloatSeen { slice: want, own_left, gap }
}
/// Steps the roll down from where it stands to `to`: in quarter pixels while a heading's lower edge nears the roll's
/// upper edge or a heading's top nears the label, in 7.75 px steps between. Checks every position
/// ([`float_checked`]). Returns the labels in the order they were seen (`None`: no label) and four pins, each true
/// when a position showed it: no label while the upper slice's heading had exactly ONE pixel row in view; the label
/// once that heading was just wholly out; the label while the next heading was exactly 8 px under it; no label one
/// real pixel nearer.
fn float_walk(app: &ui::MainWindow, view: &mut RollView, x: f32, to: f64) -> (Vec<Option<String>>, [bool; 4]) {
    let (mut seen, mut pins) = (Vec::new(), [false; 4]);
    loop {
        let (snap, v) = show(app, view);
        let got = float_checked(app, &snap, &v);
        let name = got.slice.map(|at| snap.order.slices[at].name.to_string());
        if seen.last() != Some(&name) {
            seen.push(name);
        }
        let clear = 8.0 * v.scale;
        pins[0] |= got.own_left == Some(1.0) && got.slice.is_none();
        pins[1] |= got.own_left == Some(0.0) && got.slice.is_some();
        pins[2] |= got.gap == Some(clear) && got.slice.is_some();
        pins[3] |= got.gap == Some(clear - 1.0) && got.slice.is_none();
        if v.pos >= to {
            return (seen, pins);
        }
        // A heading's top `d` px under the roll's upper edge: its lower edge crosses that edge at -28, its top comes
        // within 8 px of the label's lower edge (36 px under the edge) at 44.
        let y0 = v.pos - TOP_PAD;
        let fine = in_view(&snap, &v).iter().filter_map(|&i| snap.layout.heading_rect(i)).any(|r| {
            let d = r.y - y0;
            (-30.5..-17.5).contains(&d) || (41.5..54.5).contains(&d)
        });
        wheel(app, x, 400.0, if fine { -0.25 } else { -7.75 });
    }
}

/// The label's words: the shoot's name in bold always; in grey the count alone for the shoot's own group, the
/// category and the count for its Picks and Exports ("Exports, 3 photos"), never the dates. Checked in `float_words`,
/// and in the label the window is given (`show_float`) for a made-up Folder roll's slice made the shoot's Exports, with
/// its dates read and a span known. (Inside an expanded group: `roll_groups_tests`.)
///
/// FALSIFIER: in `float_words` give the category's word as the bold part (as the heading has it); or leave the
/// category out of the grey part; or, in `show_float`, make the detail with `detail_words` (the dates follow the
/// count).
#[test]
fn floating_words_are_the_name_and_the_count_alone() {
    let (_model, roll) = folder_headings(&[("Trip", 3), ("Walk", 2)]);
    let at = roll.order.slices.iter().position(|s| s.name.as_ref() == "Trip").expect("the slice");
    assert_eq!(float_words(&roll.order.slices[at]), ("Trip".to_owned(), "3 photos".to_owned()));
    let mut trip = heading_snapshot_copy(&roll);
    trip.revision += 1;
    let slice = &mut trip.order.slices[at];
    slice.category = Category::Exports;
    slice.holder = Some("Trip".into());
    slice.date_span = Some((key("2026:10:24 09:00:00").unwrap(), key("2026:10:25 18:00:00").unwrap()));
    slice.dates_settled = true;
    assert_eq!(float_words(slice), ("Trip".to_owned(), "Exports, 3 photos".to_owned()));
    slice.category = Category::Picks;
    assert_eq!(float_words(slice), ("Trip".to_owned(), "Picks, 3 photos".to_owned()));
    slice.holder = None;
    assert_eq!(float_words(slice), ("Picks".to_owned(), "3 photos".to_owned()), "no folder above the group: its word, and the count");
    slice.category = Category::Exports;
    slice.holder = Some("Trip".into());
    let app = boot(800.0, 600.0, 1.0);
    show_float(&app, &trip, Some((at, [0, 8, 400])), 0);
    assert_eq!(float_of(&app), (true, "Trip".to_owned(), "Exports, 3 photos".to_owned()), "the label: the shoot's name, then the category and the count");
    clear(&app);
}

/// The rule's two parts as numbers: the label shows only when its slice's own heading is wholly out above the roll's
/// upper edge and no later heading is nearer than 8 px to its box; and the slice is the last whose heading begins at
/// or above the line, found without a search while a heading is in the picture or the line stays in the same slice.
///
/// FALSIFIER: in `float_shows` write `own_bottom < edge + 1.0` (the label over a heading's last pixel row); or `>`
/// for `>=` (the label goes one real pixel early); or drop the `later_tops` test (a heading passes under the label).
/// In `slice_at` answer the first heading in view (the label names the slice below); or drop the `last` test (a
/// search every frame inside a tall slice).
#[test]
fn floating_rule_is_the_own_heading_wholly_out_and_no_later_heading_within_8_px() {
    // The roll's upper edge at 44, the label's box from 52 to 80.
    let shows = |own_bottom: f64, later: &[f64]| float_shows(own_bottom, 44.0, 80.0, 8.0, later.iter().copied());
    assert!(!shows(45.0, &[]), "one pixel row of its own heading is in view: no label");
    assert!(shows(44.0, &[]), "its own heading is just wholly out");
    assert!(shows(-500.0, &[88.0, 700.0]), "the next heading is exactly 8 px under the box");
    assert!(!shows(-500.0, &[87.0]), "a real pixel nearer: no label");
    assert!(!shows(-500.0, &[700.0, 60.0]), "any later heading counts");
    assert!(!shows(-500.0, &[30.0]), "a heading passing behind the box: no label");
    // Headings at 0, 1000, 2000 and 3000.
    let y = |i: usize| Some(i as f64 * 1000.0);
    let searches = || FLOAT_SEARCHES.with(Cell::get);
    let before = searches();
    assert_eq!(slice_at(y, 4, -18.0, &[0], None), None, "at the roll's top the line is above the first heading");
    assert_eq!(slice_at(y, 4, 0.0, &[0], None), Some(0));
    assert_eq!(slice_at(y, 4, 990.0, &[1], None), Some(0), "the heading in the picture begins below the line: the slice before it");
    assert_eq!(slice_at(y, 4, 1000.0, &[1], Some(0)), Some(1));
    assert_eq!(slice_at(y, 4, 2010.0, &[1, 2, 3], None), Some(2), "the last in the picture that begins at or above the line");
    assert_eq!(slice_at(y, 4, 1500.0, &[], Some(1)), Some(1), "no heading in the picture: the slice of the frame before, still holding the line");
    assert_eq!(slice_at(y, 4, 3500.0, &[], Some(3)), Some(3), "the last slice has no heading after it");
    assert_eq!(searches(), before, "none of these is searched for");
    assert_eq!(slice_at(y, 4, 3500.0, &[], Some(1)), Some(3), "a jump: searched for");
    assert_eq!(slice_at(y, 4, 2500.0, &[], None), Some(2));
    assert_eq!(slice_at(y, 4, -5.0, &[], Some(0)), None);
    assert_eq!(searches(), before + 3);
    assert_eq!(slice_at(y, 0, 5.0, &[], None), None, "no slices");
}

/// The label's box and its two texts stand as the drawing's table says, in real pixels, at 100, 150 and 200 %, with
/// the new glass and with legacy blur: the box 28 high with its left edge on the tiles' left edge and its top 8 px
/// under the title bar's lower edge; the name's box 16 high, 10 px in and 6 px down; the detail's 14 high, 7 px down,
/// 8 px after the name's box; 20 px after the detail to the box's right edge.
///
/// FALSIFIER: in roll_heading.slint give `floatname` `x: 8px` or `y: 7px`; or `floatdetail` `y: 6px` or
/// `height: 16px`; or end the box's width with `+ 10px`; or `height: 24px` for the box; or drop `whole(...)` from a
/// text's width. In `float_at` take `FLOAT_TOP` without the reach (`(FLOAT_TOP * v.scale).round()`: with the new glass
/// the label stands under the title bar); or hand `own.x` over unscaled (off the tiles' left edge at 150 %).
#[test]
fn floating_heading_stands_as_the_table_says() {
    for glass in [false, true] {
        for scale in [1.0f32, 1.5, 2.0] {
            let app = boot(1600.0, 1000.0, scale);
            look(&app, glass);
            let tree = Nest::new(&[("Trip", 3), ("Trip/A7", 400), ("Walk", 5)]);
            let mut view = view_over(&app, &tree, None);
            library(&app, true);
            until(&app, &mut view, 408);
            let (_, v) = show(&app, &mut view);
            assert_eq!((float_of(&app).0, v.reach > 0.0), (false, glass), "at the roll's top the first heading is in view: no label");
            wheel(&app, 800.0, 500.0, -100.0);
            let (snap, v) = show(&app, &mut view);
            settle();
            let s = v.scale;
            assert_eq!(float_of(&app), (true, "Trip".to_owned(), "403 photos".to_owned()));
            assert_eq!(float_checked(&app, &snap, &v).slice, Some(0));
            let img = boxes(&app, "RollStage::rollimage")[0];
            let edge = img[1] + v.reach * s; // the title bar's lower edge: the picture reaches `reach` above it
            let (b, n, d) = (boxes(&app, "RollStage::floathead")[0], boxes(&app, "FloatHeading::floatname")[0], boxes(&app, "FloatHeading::floatdetail")[0]);
            let r = snap.layout.heading_rect(0).unwrap();
            near(b[0] - img[0], (r.x * s).round() + (2.0 * s).round(), "the box's left: 2 px right of the tiles' left edge as the picture rounds it");
            near(b[1], edge + 8.0 * s, "the box's top: 8 px under the title bar's lower edge");
            near(b[3], 28.0 * s, "the box: 28 high");
            near(n[0], b[0] + 10.0 * s, "the name: 10 px in");
            near(n[1], b[1] + 6.0 * s, "the name: 6 px under the box's top");
            near(n[3], 16.0 * s, "the name's box: 16 high");
            near(d[0], n[0] + n[2] + 8.0 * s, "the detail: 8 px after the name's box ends");
            near(d[1], b[1] + 7.0 * s, "the detail: 7 px under the box's top");
            near(d[3], 14.0 * s, "the detail's box: 14 high");
            near(b[0] + b[2], d[0] + d[2] + 20.0 * s, "the box ends 20 px after the detail");
            assert!(n[2] > 0.0 && d[2] > 0.0);
            for (len, what) in [(b[0] - img[0], "the box's left"), (b[1], "the box's top"), (b[2], "the box's width"), (b[3], "the box's height"), (n[2], "the name's width"), (d[2], "the detail's width")] {
                whole(len, what);
            }
            assert_eq!(opacities(&app, "RollStage::floathead"), [1.0], "shown");
            library(&app, false);
            view.frame(&app, None);
        }
    }
}

/// The floating label's tokens hold the drawing's values in the booted window's `Theme` (the rig draws nothing): the
/// words' inks `#f7f7f7` and `#a3a3a3` at 13 and 12 px, the solid panel's fill `#171717` and its 1 px hairline white
/// at 8 % (its look with legacy blur and in any frame its glass is not drawn; its glass with the new glass is
/// `library_glass_tests.rs`'s), an 8 px corner, the app's short fade of 100 ms (the fade itself is the next row).
///
/// FALSIFIER: `radius-ctrl: 12px;` in the theme; or `anim-fast: 150ms;`.
#[test]
fn floating_heading_look_holds_the_drawings_tokens() {
    let app = boot(1600.0, 1000.0, 1.0);
    let (th, c) = (app.global::<ui::Theme>(), slint::Color::from_argb_u8);
    assert_eq!((th.get_text(), th.get_text_mute(), th.get_base(), th.get_border_strong()), (c(255, 0xf7, 0xf7, 0xf7), c(255, 0xa3, 0xa3, 0xa3), c(255, 0x17, 0x17, 0x17), c(0x14, 255, 255, 255)));
    assert_eq!((th.get_font_body(), th.get_font_md(), th.get_radius_ctrl(), th.get_anim_fast()), (13.0, 12.0, 8.0, 100));
}

/// The label comes and goes with the app's short fade (100 ms on its opacity) with interface motion on in Settings,
/// and at once with it off (the row after the look's row has why).
///
/// FALSIFIER: in roll_heading.slint drop the `animate k` line (the label pops); or write `visible: root.shown;`
/// for the opacity (no fade); or give the fade `Theme.anim-med`.
#[test]
fn floating_heading_fades_in_and_out_in_the_apps_short_time() {
    for motion in [false, true] {
        let app = boot(1600.0, 1000.0, 1.0);
        app.set_motion_ui(motion);
        let tree = Nest::flat(4, 200);
        let mut view = view_over(&app, &tree, None);
        library(&app, true);
        until(&app, &mut view, 800);
        show(&app, &mut view);
        settle();
        let opacity = |app: &ui::MainWindow| opacities(app, "RollStage::floathead")[0];
        let ms = |n: u64| i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(n));
        assert_eq!((float_of(&app).0, opacity(&app)), (false, 0.0), "at the roll's top: no label");
        wheel(&app, 800.0, 500.0, -100.0);
        show(&app, &mut view);
        if !motion {
            assert_eq!((float_of(&app).0, opacity(&app)), (true, 1.0), "motion off: shown at once");
            wheel(&app, 800.0, 500.0, 100.0);
            show(&app, &mut view);
            assert_eq!((float_of(&app).0, opacity(&app)), (false, 0.0), "motion off: gone at once");
            library(&app, false);
            view.frame(&app, None);
            continue;
        }
        assert!(float_of(&app).0 && opacity(&app) < 0.05, "it begins from nothing: {}", opacity(&app));
        ms(50);
        assert!((0.2..0.8).contains(&opacity(&app)), "half way after 50 ms (motion {motion}): {}", opacity(&app));
        ms(60);
        assert_eq!(opacity(&app), 1.0, "shown after 100 ms");
        wheel(&app, 800.0, 500.0, 100.0);
        show(&app, &mut view);
        assert!(!float_of(&app).0 && opacity(&app) > 0.95, "it goes from full, with its words: {:?}", float_of(&app));
        assert_eq!(float_of(&app).1, "s0000", "the words stay while it fades out");
        ms(50);
        assert!((0.2..0.8).contains(&opacity(&app)), "half way out after 50 ms (motion {motion}): {}", opacity(&app));
        ms(60);
        assert_eq!(opacity(&app), 0.0, "gone after 100 ms");
        library(&app, false);
        view.frame(&app, None);
    }
}

/// When the label shows, stepping the roll in quarter pixels through a slice's start, its middle and the next
/// heading's approach: absent at the roll's top; absent while the slice's own heading has one pixel row in view;
/// shown once it is wholly out; absent from the moment the next heading is nearer than 8 px; shown again with the
/// next slice's name once that heading is wholly out. At every position the label is 2 px right of the tiles' left edge to the
/// real pixel. The same far down a long roll (past 17 million px), where inside a tall slice with no heading in the
/// picture the slice is not searched for again.
///
/// FALSIFIER: in `float_at` take the slice from the roll's anchor (`snapshot.anchor(top + v.reach, v.height)`, the
/// first COMPLETE row: the label goes while a slice's last row is cut, long before the next heading is near); or test
/// the own heading against the picture's top (`0.0` for the edge: with the new glass the label waits a title bar's
/// height); or write `FLOAT_CLEAR` as 0 (the heading touches the label); or compare in app px without the picture's
/// rounding (`own.y + own.h <= top + v.reach`: a pixel row early or late at part positions); or hand the place over
/// as the roll's own coordinate in an `f32` (the small-number check fails far down).
#[test]
fn floating_heading_shows_for_the_upper_slice_between_its_heading_and_the_next() {
    for (scale, glass) in [(1.0f32, false), (1.5, true), (1.25, true)] {
        let app = boot(1600.0, 1000.0, scale);
        look(&app, glass);
        let tree = Nest::flat(4, 60);
        let mut view = view_over(&app, &tree, None);
        library(&app, true);
        until(&app, &mut view, 240);
        let snap = view.snapshot().unwrap().clone();
        let names: Vec<Option<String>> = (0..3).map(|i| Some(snap.order.slices[i].name.to_string())).collect();
        let to = snap.layout.heading_rect(2).unwrap().y + 28.0 + TOP_PAD + 100.0;
        let (seen, pins) = float_walk(&app, &mut view, 800.0, to);
        assert_eq!(seen, [None, names[0].clone(), None, names[1].clone(), None, names[2].clone()], "at {scale}: absent at the top, then each slice's name between its own heading and the next");
        assert_eq!(pins, [true; 4], "at {scale}: one pixel row left (absent), wholly out (shown), the next heading 8 px under (shown), a real pixel nearer (absent)");
        library(&app, false);
        view.frame(&app, None);
    }
    // Large keeps one column at this width, giving the precision check 300,000 rows.
    let app = boot(200.0, 800.0, 1.5);
    app.set_roll_tile_w(crate::roll_layout::CellSize::LARGE.width as f32);
    look(&app, true);
    let tree = Nest::flat(2000, 150);
    let mut view = view_over(&app, &tree, None);
    library(&app, true);
    until(&app, &mut view, 300_000);
    let snap = view.snapshot().unwrap().clone();
    let far = snap.layout.headings_in(17_800_000.0..17_900_000.0)[0];
    let y = snap.layout.heading_rect(far).unwrap().y;
    let (_, v) = stand_at(&app, &mut view, y - 70.0 + TOP_PAD);
    assert!(v.pos > 17_000_000.0, "{}", v.pos);
    let searches = FLOAT_SEARCHES.with(Cell::get);
    let (seen, pins) = float_walk(&app, &mut view, 100.0, y + 28.0 + TOP_PAD + 40.0);
    let name = |i: usize| Some(snap.order.slices[i].name.to_string());
    assert_eq!(seen, [name(far - 1), None, name(far)], "far down: the slice before, absent while the heading passes, then the slice itself");
    assert_eq!(pins, [true; 4]);
    // On into the slice until no heading is in the picture: the slice is the one of the frame before, not searched for.
    for _ in 0..20 {
        wheel(&app, 100.0, 400.0, -100.0);
        let (snap, v) = show(&app, &mut view);
        assert_eq!(float_checked(&app, &snap, &v).slice, Some(far));
    }
    let (snap, v) = show(&app, &mut view);
    assert!(in_view(&snap, &v).is_empty(), "no heading in the picture inside the tall slice");
    assert_eq!(FLOAT_SEARCHES.with(Cell::get), searches, "no search while the roll moves on from where it stands");
    library(&app, false);
    view.frame(&app, None);
}

/// Too long for the tiles' width: the box ends exactly on the tiles' right edge, the name is cut and the detail stays
/// whole (as wide as the same count's beside a short name).
///
/// FALSIFIER: in roll_heading.slint drop `root.max-w - 38px - floatdetail.width` from the name's width (the box runs
/// out past the tiles, out of the window); or cut the detail too (`overflow: elide` and a share of the width); in
/// `float_at` hand over the window's width for `w`.
#[test]
fn floating_heading_never_reaches_past_the_tiles_right_edge() {
    let long = "A very long folder name".repeat(12);
    for scale in [1.0f32, 1.5] {
        let app = boot(700.0, 800.0, scale);
        look(&app, scale > 1.0);
        let tree = Nest::new(&[(long.as_str(), 80), ("Short", 80)]);
        let mut view = view_over(&app, &tree, None);
        library(&app, true);
        until(&app, &mut view, 160);
        let (mut details, mut cut) = (Vec::new(), 0);
        for i in 0..2 {
            let y = view.snapshot().unwrap().layout.heading_rect(i).unwrap().y;
            let (snap, v) = stand_at(&app, &mut view, y + 28.0 + TOP_PAD + 30.0);
            settle();
            let s = v.scale;
            assert_eq!(float_checked(&app, &snap, &v).slice, Some(i));
            let (on, name, detail) = float_of(&app);
            assert!(on && detail == "80 photos", "{name}: {detail}");
            let (img, r) = (boxes(&app, "RollStage::rollimage")[0], snap.layout.heading_rect(i).unwrap());
            let right = img[0] + ((r.x + r.w) * s).round();
            let (b, n, d) = (boxes(&app, "RollStage::floathead")[0], boxes(&app, "FloatHeading::floatname")[0], boxes(&app, "FloatHeading::floatdetail")[0]);
            assert!(b[0] + b[2] <= right + 0.02 && right <= f64::from(app.get_roll_view_w()) * s, "the box ends at {} and the tiles at {right}", b[0] + b[2]);
            near(b[0] + b[2], d[0] + d[2] + 20.0 * s, "the detail and its 20 px are inside the box");
            if name == long {
                near(b[0] + b[2], right, "the long name is cut exactly at the tiles' right edge");
                assert!(n[2] > 100.0 * s, "the name keeps the width that is left: {}", n[2]);
                cut += 1;
            } else {
                assert!(b[0] + b[2] < right - 100.0 * s, "the short name's box hugs its words");
            }
            details.push(d[2]);
        }
        assert_eq!((cut, details[0]), (1, details[1]), "one name was cut, and the detail is whole beside both");
        library(&app, false);
        view.frame(&app, None);
    }
}

/// A lister that holds one folder's listing back until it is let go (a walk still running).
struct Gate {
    nest: Arc<Nest>,
    held: &'static str,
    open: AtomicBool,
}
impl Lister for Gate {
    fn root(&self, path: &Path) -> RootFacts {
        self.nest.root(path)
    }
    fn list(&self, path: &Path, kinds: &[&str], stop: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let end = Instant::now() + Duration::from_secs(30);
        while path.ends_with(self.held) && !self.open.load(Ordering::Acquire) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.nest.list(path, kinds, stop)
    }
}

/// The label's words reach the window only when the slice or its count changes: moving inside a slice writes
/// nothing, another slice writes once, and while a walk is still running the count follows it.
///
/// FALSIFIER: in `show_float` drop the `now != held` test and write on every call (a write a frame); or drop the
/// revision from the test of what is known (the count of a slice still being walked stays the first one).
#[test]
fn floating_heading_is_rewritten_only_when_the_slice_or_its_count_changes() {
    let app = boot(1600.0, 1000.0, 1.0);
    let tree = Nest::flat(4, 200);
    let mut view = view_over(&app, &tree, None);
    library(&app, true);
    until(&app, &mut view, 800);
    let rewrites = || FLOAT_REWRITES.with(Cell::get);
    let start = |view: &mut RollView, i: usize| view.snapshot().unwrap().layout.heading_rect(i).unwrap().y + 28.0 + TOP_PAD + 50.0;
    let at = start(&mut view, 1);
    let (snap, v) = stand_at(&app, &mut view, at);
    assert_eq!(float_checked(&app, &snap, &v).slice, Some(1));
    let (held, before) = (app.get_roll_float(), rewrites());
    for step in std::iter::repeat_n(-0.25f32, 40).chain(std::iter::repeat_n(-30.0, 20)) {
        wheel(&app, 800.0, 500.0, step);
        let (snap, v) = show(&app, &mut view);
        assert_eq!(float_checked(&app, &snap, &v).slice, Some(1), "inside the slice, 610 px on");
    }
    assert!(app.get_roll_float() == held && rewrites() == before, "nothing written while the roll moves inside one slice");
    let at = start(&mut view, 2);
    let (snap, v) = stand_at(&app, &mut view, at);
    assert_eq!((float_checked(&app, &snap, &v).slice, rewrites()), (Some(2), before + 1), "another slice: written once");
    let at = start(&mut view, 1);
    let (snap, v) = stand_at(&app, &mut view, at);
    assert_eq!((float_checked(&app, &snap, &v).slice, rewrites()), (Some(1), before + 2));
    library(&app, false);
    view.frame(&app, None);

    // A walk still running: `Trip` has 403 photos while its last camera folder is held back, 433 once it is in.
    let app = boot(1600.0, 1000.0, 1.0);
    let gate = Arc::new(Gate { nest: Nest::new(&[("Trip", 3), ("Trip/A7", 400), ("Trip/Z9", 30)]), held: "Z9", open: AtomicBool::new(false) });
    let g = gate.clone();
    let mut view = RollView::with(&app, Box::new(move |root, width, size| RollModel::start(g.clone(), root, app_walk_config(), width, size)), None);
    library(&app, true);
    let frames_until = |app: &ui::MainWindow, view: &mut RollView, photos: usize, done: bool| {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            view.frame(app, Some(Path::new("R")));
            if view.snapshot().is_some_and(|s| s.order.photos.len() == photos && (s.progress == Progress::Finished) == done) {
                return;
            }
            assert!(Instant::now() < end, "the roll never reached {photos} photos");
            std::thread::yield_now();
        }
    };
    frames_until(&app, &mut view, 403, false);
    // As `until` ends: the roll is put at its top by hand, and the scroller takes the roll's height.
    app.invoke_roll_seek(0.0);
    view.frame(&app, Some(Path::new("R")));
    flush();
    wheel(&app, 800.0, 500.0, -100.0);
    let (snap, v) = show(&app, &mut view);
    assert_eq!(float_checked(&app, &snap, &v).slice, Some(0), "the roll at {}", v.pos);
    assert_eq!(float_of(&app), (true, "Trip".to_owned(), "403 photos".to_owned()), "while the walk runs");
    let before = rewrites();
    gate.open.store(true, Ordering::Release);
    frames_until(&app, &mut view, 433, true);
    let (snap, v) = show(&app, &mut view);
    assert_eq!(float_checked(&app, &snap, &v).slice, Some(0));
    assert_eq!((float_of(&app), rewrites()), ((true, "Trip".to_owned(), "433 photos".to_owned()), before + 1), "the count followed the walk, with one write");
    library(&app, false);
    view.frame(&app, None);
}

/// THE LABEL'S FADE FOLLOWS "INTERFACE MOTION" (19 November 2026; brief `BRIEF-B3-kind-fixes.md` item 8). Its kind is a
/// small card over the content that comes and goes on a condition; the photo view's elements of that kind (the
/// floating info cards and the revealed controls, main_window.slint `info-reveal-eff` and `chip-reveal-eff`; the
/// toast) fade with the setting on and come and go at once with it off. With "Interface motion" on the label comes
/// and goes over `Theme.anim-fast` (100 ms); with it off it is whole or gone at once. Both looks.
///
/// FALSIFIERS: (roll_heading.slint, `FloatHeading`) `opacity: root.k;` (the fade with motion off; run red at BASE);
/// (roll.slint) drop `motion: root.motion;` from `floathead` (the same).
#[test]
fn floating_heading_fade_follows_interface_motion() {
    for glass in [false, true] {
        let app = boot(1600.0, 1000.0, 1.0);
        look(&app, glass);
        app.set_motion_ui(true); // on from the mount, as the app starts
        library(&app, true);
        app.set_roll_float(ui::RollFloat { name: "s0000".into(), detail: "200 photos".into(), x: 16, y: 8, w: 1500 });
        let seen = || opacities(&app, "RollStage::floathead")[0];
        let tick = |ms: u64| {
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(ms));
            flush();
        };
        assert_eq!(seen(), 0.0, "glass {glass}: no label at the start");
        // On: the short fade both ways.
        for on in [true, false] {
            app.set_roll_float_on(on);
            flush();
            let first = seen();
            tick(40);
            let part = seen();
            assert!(part > 0.02 && part < 0.98 && (part - first).abs() > 0.02, "glass {glass}: motion on, shown {on}: part way after 40 ms ({first} then {part})");
            tick(300);
            assert_eq!(seen(), if on { 1.0 } else { 0.0 }, "glass {glass}: motion on, shown {on}: the fade's end");
        }
        // Interface motion off: at once both ways.
        app.set_motion_ui(false);
        for on in [true, false, true, false] {
            app.set_roll_float_on(on);
            flush();
            assert_eq!(seen(), if on { 1.0 } else { 0.0 }, "glass {glass}: motion off, shown {on}: at once");
        }
    }
}

/// The label takes the press and passes the wheel (FIX21B, 30 November 2026; the owner: "Clicking on the floating
/// glass folder name in library when scrolled down should return to the top of that folder instead of doing nothing
/// and let the mouse click through it onto the photo behind it"): a press and a release on it never reach the tile
/// under it (its click is `roll_groups_tests::float_click`'s), while beside it they reach the roll with their point;
/// the wheel over it scrolls the roll as beside it, and Ctrl + wheel over it is the tile's size as beside it (and never
/// scrolls).
///
/// FALSIFIER (seen red): in roll.slint drop the floating heading's branch of `rollpointer`'s `pointer-event` (the press
/// and the release on the label reach the tile under it).
#[test]
fn floating_heading_takes_the_press_and_passes_the_wheel() {
    let app = boot(1600.0, 1000.0, 1.0);
    look(&app, false);
    let tree = Nest::flat(30, 40);
    let mut view = view_over(&app, &tree, None);
    library(&app, true);
    until(&app, &mut view, 1200);
    let sized = Rc::new(Cell::new(0));
    let s = sized.clone();
    app.on_roll_size_wheel(move |_, _, _| s.set(s.get() + 1));
    let said = Rc::new(RefCell::new(Vec::new()));
    let log = said.clone();
    app.on_roll_tile_pointer(move |down, x, y, plain| log.borrow_mut().push((down, x, y, plain)));
    // The second row of tiles behind the label's middle (22 px under the roll's upper edge).
    let row = view.snapshot().unwrap().layout.rows_in(0.0..1000.0)[1].rect;
    wheel(&app, 800.0, 500.0, -((row.y + row.h / 2.0 - 22.0 + TOP_PAD) as f32));
    let (snap, v) = show(&app, &mut view);
    assert_eq!(float_checked(&app, &snap, &v).slice, Some(0));
    let (img, b) = (boxes(&app, "RollStage::rollimage")[0], boxes(&app, "RollStage::floathead")[0]);
    // A point on the label (20 px into the row's first tile), and one beside it: the same point of the fourth tile.
    let fourth = snap.layout.tile_rect(3).unwrap().x - snap.layout.tile_rect(0).unwrap().x;
    let (on, beside) = (((b[0] + 20.0) as f32, (b[1] + 14.0) as f32), ((b[0] + 20.0 + fourth) as f32, (b[1] + 14.0) as f32));
    for p in [on, beside] {
        assert!(view.tile_at(&app, f64::from(p.0) - img[0], f64::from(p.1) - img[1]).is_some(), "a tile is at {p:?}");
    }
    assert!(f64::from(on.0) < b[0] + b[2] && f64::from(beside.0) > b[0] + b[2] + 100.0);
    let p0 = view.pos(&app);
    wheel(&app, on.0, on.1, -40.0);
    show(&app, &mut view);
    let p1 = view.pos(&app);
    assert_eq!(p1 - p0, 40.0, "the wheel over the label scrolls the roll");
    wheel(&app, beside.0, beside.1, -40.0);
    let (snap, v) = show(&app, &mut view);
    assert_eq!(view.pos(&app) - p1, 40.0, "and the same beside it");
    assert_eq!(float_checked(&app, &snap, &v).slice, Some(0), "the label is still there");
    let p2 = view.pos(&app);
    ctrl(&app, true);
    wheel(&app, on.0, on.1, -40.0);
    assert_eq!((sized.get(), view.pos(&app)), (1, p2), "Ctrl + wheel over the label: the tile's size, no scroll");
    wheel(&app, beside.0, beside.1, -40.0);
    assert_eq!((sized.get(), view.pos(&app)), (2, p2), "and the same beside it");
    ctrl(&app, false);
    // The presses last: a click on the label brings its folder back (the roll moves in the next frame).
    for down in [None, Some(true), Some(false)] {
        pointer(&app, on.0, on.1, down);
    }
    assert_eq!(said.borrow().as_slice(), &[], "a press and a release on the label at {on:?} never reach the tile under it");
    for down in [None, Some(true), Some(false)] {
        pointer(&app, beside.0, beside.1, down);
    }
    let want = (beside.0 - img[0] as f32, beside.1 - img[1] as f32, true);
    assert_eq!(said.borrow().as_slice(), [(true, want.0, want.1, want.2), (false, want.0, want.1, want.2)], "a press and a release beside it at {beside:?} reach the roll with their point");
    library(&app, false);
    view.frame(&app, None);
}

/// The label is placed by the call that hands the picture to the window (`RollView::render`): after a frame of the
/// window, with a wheel step between the tick and the frame, the label is what the rule says for the position the
/// picture was drawn for; and the session's end leaves no label.
///
/// FALSIFIER: in `place` drop the `show_float` line (no label after a frame); or call it from `RollView::frame` with
/// the tick's position (the label a step behind the picture); in `clear` drop the label's lines (the last folder's
/// label stays set).
#[test]
fn floating_heading_is_placed_with_the_picture_and_ends_with_the_session() {
    let Some(gpu) = device() else {
        eprintln!("skip: no GPU adapter");
        return;
    };
    let app = boot(1600.0, 1000.0, 1.5);
    look(&app, true);
    let tree = Nest::flat(30, 40);
    let up = uploader(&gpu.0);
    let mut view = view_over(&app, &tree, Some(real_gear(&up)));
    library(&app, true);
    until(&app, &mut view, 1200);
    let (mut shown, mut absent) = (0, 0);
    // The first two positions (the roll's top, and 5.25 px down) have the first heading in view: no label. The steps
    // after them add up (a wheel step is kept through a new snapshot of its own frame, 17 November 2026): labels.
    for step in [0.0f32, -5.25, -80.25, -0.25, -200.5, -150.0, -100.75, -60.0, -40.25, -20.0, -20.0, -20.0, -20.0, -20.0, -300.75] {
        view.frame(&app, Some(Path::new("R")));
        // A wheel step between the tick and the window's frame: the picture is drawn for the position at the frame.
        wheel(&app, 800.0, 500.0, step);
        view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
        flush();
        let snap = view.snapshot().unwrap().clone();
        match float_checked(&app, &snap, &view_now(&app, &view)).slice {
            Some(_) => shown += 1,
            None => absent += 1,
        }
    }
    assert!(shown >= 3 && absent >= 2, "the label was shown at {shown} positions and absent at {absent}");
    wheel(&app, 800.0, 500.0, -300.0);
    view.frame(&app, Some(Path::new("R")));
    view.render(&app, Some((&gpu.0, &gpu.1, &gpu.2)));
    assert!(float_of(&app).0, "a label before the session ends");
    library(&app, false);
    view.frame(&app, None);
    flush();
    assert_eq!((float_of(&app), app.get_roll_float() == ui::RollFloat::default(), E::find_by_element_id(&app, "RollStage::floathead").count()), ((false, String::new(), String::new()), true, 0), "the session's end leaves no label");
}

/// Build real worker-made Days without opening a window, touching a photo or starting a reader.
fn timeline_headings(folders: &[(&str, usize)], date: impl Fn(&str, usize) -> i64) -> (RollModel, Arc<RollSnapshot>) {
    use crate::{library_record::DateSlot, roll_layout::CellSize, roll_model::PlacementFolder};
    let tree = Nest::new(folders);
    let total: usize = folders.iter().map(|(_, n)| *n).sum();
    let mut model = RollModel::start(tree, PathBuf::from("R"), app_walk_config(), 800.0, CellSize::SMALL).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let initial = loop {
        model.install_ready(4);
        if let Some(s) = model.snapshot().filter(|s| s.progress == Progress::Finished && s.order.photos.len() == total) { break s.clone(); }
        assert!(Instant::now() < deadline, "synthetic day records did not arrive");
        std::thread::yield_now();
    };
    model.dates(initial.folders.iter().flat_map(|(&folder, node)| {
        let date = &date;
        (0..node.record.len()).map(move |row| (crate::head_service::PhotoKey { folder, row: row as u32 }, DateSlot::Known(date(node.path.file_name().unwrap().to_str().unwrap(), row)), 0))
    }).collect());
    model.placements(initial.folders.keys().map(|&folder| PlacementFolder { folder, ..Default::default() }).collect());
    model.cut(Cut::Timeline(TimelineLevel::Days));
    let snapshot = loop {
        if let Some(s) = model.snapshot().filter(|s| s.cut == Cut::Timeline(TimelineLevel::Days) && s.date_progress.complete) { break s.clone(); }
        assert!(Instant::now() < deadline, "synthetic day dates did not complete");
        std::thread::yield_now();
    };
    (model, snapshot)
}

/// A real worker-made Folder roll of a made-up tree (`Nest`), without opening a window, touching a photo or starting a
/// reader: the walk's first finished snapshot that holds every photo.
fn folder_headings(folders: &[(&str, usize)]) -> (RollModel, Arc<RollSnapshot>) {
    use crate::roll_layout::CellSize;
    let total: usize = folders.iter().map(|(_, n)| *n).sum();
    let mut model = RollModel::start(Nest::new(folders), PathBuf::from("R"), app_walk_config(), 800.0, CellSize::SMALL).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let snapshot = loop {
        model.install_ready(4);
        if let Some(s) = model.snapshot().filter(|s| s.progress == Progress::Finished && s.order.photos.len() == total) { break s.clone(); }
        assert!(Instant::now() < deadline, "the made-up roll did not arrive");
        std::thread::yield_now();
    };
    assert!(snapshot.cut == Cut::Folder, "premise: a Folder roll");
    (model, snapshot)
}

/// Keep a fixture's alternate publication local without changing the real snapshot's ownership.
fn heading_snapshot_copy(snapshot: &RollSnapshot) -> RollSnapshot {
    snapshot.clone()
}

/// Falsifiers: always add a year; use Sunday = 0; format a shared minute twice.
#[test]
fn timeline_headings_day_names_and_minute_spans() {
    let date = crate::wall_clock::calendar_date(key("2026:10:25 06:12:00").unwrap());
    assert_eq!(day_name(date, 2026), "Sunday 25 October");
    assert_eq!(day_name(date, 2027), "Sunday 25 October 2026");
    assert_eq!(day_name(crate::wall_clock::calendar_date(key("2024:02:29 00:00:00").unwrap()), 2026), "Thursday 29 February 2024");
    assert_eq!(day_times((key("2026:10:25 06:12:00").unwrap(), key("2026:10:25 18:40:59").unwrap())), "06:12 – 18:40");
    assert_eq!(day_times((key("2026:10:25 06:12:01").unwrap(), key("2026:10:25 06:12:59").unwrap())), "06:12");
}

/// Falsifiers: expose the count before whole-tree completion; count photos as folders; keep the
/// folder part on a phone-only day; add camera chips to Days; leave Days out of `place`.
#[test]
fn timeline_headings_publish_name_then_the_three_worker_summary_forms() {
    let stamp = |day, time: &str| key(&format!("2026:10:{day} {time}")).unwrap();
    let (_model, snapshot) = timeline_headings(&[("Harbour", 4), ("Other", 1), ("Third", 1), ("202610__", 2), ("2026-10 (1)", 1)], |folder, row| {
        match (folder, row) {
            ("Harbour", 0) => stamp(25, "06:12:00"),
            ("Harbour", 1) => stamp(25, "18:40:00"),
            ("Harbour", 2) => stamp(26, "06:12:00"),
            ("Harbour", _) => stamp(28, "06:12:49"),
            ("Other", _) => stamp(26, "12:00:00"),
            ("Third", _) => stamp(26, "18:40:00"),
            ("202610__", 0) => stamp(27, "06:12:00"),
            _ => stamp(27, "18:40:00"),
        }
    });
    assert_eq!(day_words(&snapshot, 0, 2026), Some(("Sunday 25 October".into(), "Harbour · 2 photos · 06:12 – 18:40".into())));
    assert_eq!(day_words(&snapshot, 1, 2026).unwrap().1, "3 folders · 3 photos · 06:12 – 18:40");
    assert_eq!(day_words(&snapshot, 2, 2026).unwrap().1, "3 photos · 06:12 – 18:40");
    assert_eq!(day_words(&snapshot, 3, 2026).unwrap().1, "Harbour · 1 photo · 06:12");
    let mut reading = heading_snapshot_copy(&snapshot);
    reading.revision += 1;
    reading.date_progress.complete = false;
    reading.date_progress.putting_in_order = false; // A settled screen alone does not release detail.
    for group in 0..4 { assert!(day_words(&reading, group, 2026).unwrap().1.is_empty()); }
    let app = boot(800.0, 600.0, 1.0);
    let view = View { pos: TOP_PAD, width: 800.0, height: 600.0, reach: 0.0, scale: 1.0 };
    place_in_year(&app, &reading, &view, 2026);
    assert_eq!(heads_of(&app)[0], ("Sunday 25 October".into(), String::new(), String::new()));
    place_in_year(&app, &snapshot, &view, 2026);
    assert_eq!(heads_of(&app)[0], ("Sunday 25 October".into(), "Harbour · 2 photos · 06:12 – 18:40".into(), String::new()));
    place_in_year(&app, &snapshot, &view, 2027);
    assert_eq!(heads_of(&app)[0].0, "Sunday 25 October 2026", "year change invalidates cached words");
    clear(&app);
}

/// Falsifier: recompute day-folder summaries while making words, or rebuild the list per frame.
/// Large days still make one heading, with its same immutable worker-built summary across frames.
#[test]
fn timeline_headings_reuse_summaries_and_bound_word_work_to_visible_days() {
    crate::roll_model::DAY_SUMMARY_ROWS.with(|n| n.set(0));
    let (_model, snapshot) = timeline_headings(&[("Harbour", 10_000)], |_, _| key("2026:10:25 06:12:00").unwrap());
    let app = boot(800.0, 600.0, 1.0);
    let mut view = View { pos: TOP_PAD, width: 800.0, height: 600.0, reach: 0.0, scale: 1.0 };
    let summary = snapshot.order.timeline.clone().unwrap();
    let work = HEAD_WORK.with(Cell::get);
    place_in_year(&app, &snapshot, &view, 2026);
    assert_eq!(HEAD_WORK.with(Cell::get) - work, 1);
    let list = app.get_roll_heads();
    let rewrites = REWRITES.with(Cell::get);
    for _ in 0..20 {
        view.pos += 0.25;
        place_in_year(&app, &snapshot, &view, 2026);
    }
    assert_eq!(HEAD_WORK.with(Cell::get) - work, 1);
    assert_eq!(REWRITES.with(Cell::get), rewrites);
    assert!(app.get_roll_heads() == list);
    assert!(Arc::ptr_eq(&summary, snapshot.order.timeline.as_ref().unwrap()));
    assert_eq!(summary.day_folders[0].count, 1);
    assert_eq!(crate::roll_model::DAY_SUMMARY_ROWS.with(Cell::get), 0, "no summary photo visits on the interface thread");
    clear(&app);
}

/// Falsifiers: reject Timeline in `float_at`; take the first heading below the edge; omit next
/// heading clearance; retain the old day across a jump; publish a label for All photos.
#[test]
fn timeline_headings_float_at_the_upper_day_with_existing_clearance() {
    let (_model, snapshot) = timeline_headings(&[("Harbour", 120)], |_, row| key(if row < 60 { "2026:10:25 06:12:00" } else { "2026:10:26 18:40:00" }).unwrap());
    let app = boot(800.0, 300.0, 1.0);
    let own = snapshot.layout.heading_rect(0).unwrap();
    let next = snapshot.layout.heading_rect(1).unwrap();
    let mut view = View { pos: TOP_PAD + own.h - 1.0, width: 800.0, height: 300.0, reach: 0.0, scale: 1.0 };
    place_in_year(&app, &snapshot, &view, 2026);
    assert!(!app.get_roll_float_on(), "one heading pixel is still visible");
    view.pos += 1.0;
    place_in_year(&app, &snapshot, &view, 2026);
    assert_eq!(float_of(&app), (true, "Sunday 25 October".into(), "Harbour · 60 photos · 06:12".into()));
    view.pos = TOP_PAD + next.y - (FLOAT_TOP + FLOAT_H + FLOAT_CLEAR);
    place_in_year(&app, &snapshot, &view, 2026);
    assert!(app.get_roll_float_on(), "next heading keeps exactly 8 px clearance");
    view.pos += 1.0;
    place_in_year(&app, &snapshot, &view, 2026);
    assert!(!app.get_roll_float_on(), "next heading has come too near");
    view.pos = TOP_PAD + next.y + next.h + 1.0;
    place_in_year(&app, &snapshot, &view, 2026);
    assert_eq!(float_of(&app), (true, "Monday 26 October".into(), "Harbour · 60 photos · 18:40".into()));
    let mut all = heading_snapshot_copy(&snapshot);
    all.cut = Cut::Timeline(TimelineLevel::AllPhotos);
    place_in_year(&app, &all, &view, 2026);
    assert!(!app.get_roll_float_on());
    assert_eq!(app.get_roll_heads().row_count(), 0);
    clear(&app);
}

fn card_headings(level: TimelineLevel) -> (RollModel, Arc<RollSnapshot>) {
    let (mut model, _) = timeline_headings(&[("Harbour", 4)], |_, row| key(match row {
        0 | 1 => "2025:09:25 06:12:00", 2 => "2025:10:25 18:40:00", _ => "2026:01:01 10:00:00",
    }).unwrap());
    model.layout(1600.0, crate::roll_layout::CellSize::SMALL);
    model.cut(Cut::Timeline(level));
    let deadline = Instant::now() + Duration::from_secs(30);
    let snapshot = loop {
        if let Some(s) = model.snapshot().filter(|s| s.cut == Cut::Timeline(level)) { break s.clone(); }
        assert!(Instant::now() < deadline, "synthetic card snapshot did not arrive");
        std::thread::yield_now();
    };
    (model, snapshot)
}
fn cards_of(app: &MainWindow) -> Vec<RollCard> {
    let model = app.get_roll_cards();
    (0..model.row_count()).filter_map(|row| model.row_data(row)).collect()
}

/// Falsifiers: use the first month for a year's heading, publish unfinished counts, omit singular
/// wording or cloud-only suffix, or leave card models/Months headings active in a photo level.
#[test]
fn timeline_cards_labels_and_months_year_headings_have_the_approved_words() {
    let (_model, snapshot) = card_headings(TimelineLevel::Months);
    let app = boot(1600.0, 1000.0, 1.0);
    let view = View { pos: TOP_PAD, width: 1600.0, height: 1000.0, reach: 0.0, scale: 1.0 };
    place_in_year(&app, &snapshot, &view, 2026);
    assert_eq!(cards_of(&app).iter().map(|c| (c.name.to_string(), c.detail.to_string(), c.year)).collect::<Vec<_>>(),
        [("September".into(), "2 photos".into(), false), ("October".into(), "1 photo".into(), false), ("January".into(), "1 photo".into(), false)]);
    assert_eq!(heads_of(&app), [("2025".into(), "3 photos".into(), String::new()), ("2026".into(), "1 photo".into(), String::new())]);
    let mut cloud = heading_snapshot_copy(&snapshot);
    cloud.revision += 1;
    Arc::make_mut(cloud.order.timeline.as_mut().unwrap()).months.groups[0].only_cloud = true;
    place_in_year(&app, &cloud, &view, 2026);
    assert_eq!(cards_of(&app)[0].detail, "2 photos (only in the cloud)");
    let mut reading = heading_snapshot_copy(&cloud);
    reading.revision += 1;
    reading.date_progress.complete = false;
    place_in_year(&app, &reading, &view, 2026);
    assert!(cards_of(&app).iter().all(|c| c.detail.is_empty()));
    assert!(heads_of(&app).iter().all(|h| h.1.is_empty()));
    let (_model, years) = card_headings(TimelineLevel::Years);
    place_in_year(&app, &years, &view, 2026);
    assert_eq!(cards_of(&app).iter().map(|c| (c.name.to_string(), c.detail.to_string(), c.year)).collect::<Vec<_>>(),
        [("2025".into(), "3 photos".into(), true), ("2026".into(), "1 photo".into(), true)]);
    assert_eq!(app.get_roll_heads().row_count(), 0);
    assert!(!app.get_roll_float_on());
    let mut cloud_year = heading_snapshot_copy(&years);
    cloud_year.revision += 1;
    Arc::make_mut(cloud_year.order.timeline.as_mut().unwrap()).years.groups[1].only_cloud = true;
    place_in_year(&app, &cloud_year, &view, 2026);
    assert_eq!(cards_of(&app)[1].detail, "1 photo (only in the cloud)");
    let mut photo = heading_snapshot_copy(&snapshot);
    photo.cut = Cut::Timeline(TimelineLevel::AllPhotos);
    place_in_year(&app, &photo, &view, 2026);
    assert_eq!(app.get_roll_cards().row_count(), 0);
    clear(&app);

    // Falsifier: a card or year heading bypasses the pack, including its cloud-only detail.
    crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
    place_in_year(&app, &cloud, &view, 2026);
    assert_eq!(heads_of(&app)[0], ("2025年".into(), "3 张照片".into(), String::new()));
    assert_eq!(cards_of(&app)[0].name, "9月");
    assert_eq!(cards_of(&app)[0].detail, "2 张照片（仅存于云端）");
    place_in_year(&app, &cloud_year, &view, 2026);
    assert_eq!(cards_of(&app)[1].name, "2026年");
    assert_eq!(cards_of(&app)[1].detail, "1 张照片（仅存于云端）");
    clear(&app);
    crate::i18n::use_english();
}

/// Falsifiers: hand absolute roll coordinates to Slint, round logical lengths before scale,
/// rebuild models on each stationary frame/revision, recompute words on scroll, or drop a card
/// as soon as its picture leaves while its label is still visible.
#[test]
fn timeline_cards_labels_snap_with_the_picture_and_publish_only_changed_facts() {
    for level in [TimelineLevel::Months, TimelineLevel::Years] {
        let (_model, snapshot) = card_headings(level);
        for scale in [1.0, 1.5] {
            let app = boot(1600.0, 1000.0, scale as f32);
            let mut view = View { pos: TOP_PAD + 0.25, width: 1600.0, height: 1000.0, reach: 32.0, scale };
            place_in_year(&app, &snapshot, &view, 2026);
            let known = app.get_roll_cards();
            for (item, card) in cards_of(&app).iter().enumerate() {
                let r = snapshot.layout.tile_rect(item).unwrap();
                let top = view.pos - TOP_PAD - view.reach;
                let x = (r.x * scale).round();
                let y = ((r.y - top) * scale).round();
                near(f64::from(card.x) * scale, x, "card left matches GPU");
                near(f64::from(card.y) * scale, y, "card top matches GPU");
                near(f64::from(card.w) * scale, ((r.x + r.w) * scale).round() - x, "card width matches GPU");
                near(f64::from(card.h) * scale, ((r.y + r.h - top) * scale).round() - y, "card height matches GPU");
            }
            let writes = CARD_REWRITES.with(Cell::get);
            let words = CARD_WORK.with(Cell::get);
            let head_writes = REWRITES.with(Cell::get);
            let placements = CARD_PLACEMENTS.with(Cell::get);
            for _ in 0..20 { place_in_year(&app, &snapshot, &view, 2026); }
            assert_eq!(CARD_PLACEMENTS.with(Cell::get), placements, "the same view never enumerates its card geometry twice");
            assert_eq!(CARD_REWRITES.with(Cell::get), writes);
            assert_eq!(CARD_WORK.with(Cell::get), words);
            let mut fresh = heading_snapshot_copy(&snapshot);
            fresh.revision += 1;
            place_in_year(&app, &fresh, &view, 2026);
            assert_eq!(CARD_PLACEMENTS.with(Cell::get), placements + 1);
            assert_eq!(CARD_REWRITES.with(Cell::get), writes, "identical fresh facts need no model write");
            assert_eq!(REWRITES.with(Cell::get), head_writes, "cover changes need no year-heading write");
            let words = CARD_WORK.with(Cell::get);
            view.pos += 1.0;
            place_in_year(&app, &fresh, &view, 2026);
            assert_eq!(CARD_PLACEMENTS.with(Cell::get), placements + 2);
            assert!(app.get_roll_cards() == known, "moving retains the same model");
            assert_eq!(CARD_REWRITES.with(Cell::get), writes + 1);
            assert_eq!(CARD_WORK.with(Cell::get), words, "scroll changes geometry only");
            let first = snapshot.layout.tile_rect(0).unwrap();
            view.pos = TOP_PAD + view.reach + first.y + first.h + 1.0;
            place_in_year(&app, &snapshot, &view, 2026);
            assert_eq!(cards_of(&app)[0].name, if level == TimelineLevel::Months { "September" } else { "2025" });
            app.set_roll_cards(ModelRc::default());
            let placements = CARD_PLACEMENTS.with(Cell::get);
            place_in_year(&app, &snapshot, &view, 2026);
            assert_eq!(CARD_PLACEMENTS.with(Cell::get), placements + 1);
            assert!(!cards_of(&app).is_empty(), "the window's replacement model is repopulated");
            clear(&app);
            assert_eq!(app.get_roll_cards().row_count(), 0);
        }
    }
}

/// Falsifiers: suppress Months floating labels, count just the first month, ignore next-year
/// clearance, keep old year words after a jump, or show a Years floating label.
#[test]
fn timeline_months_float_with_the_year_count_and_existing_clearance() {
    let (_model, snapshot) = card_headings(TimelineLevel::Months);
    let app = boot(1600.0, 300.0, 1.5);
    let own = snapshot.layout.heading_rect(0).unwrap();
    let next = snapshot.layout.heading_rect(1).unwrap();
    let mut view = View { pos: TOP_PAD + own.h - 1.0, width: 1600.0, height: 300.0, reach: 0.0, scale: 1.5 };
    place_in_year(&app, &snapshot, &view, 2026);
    assert!(!app.get_roll_float_on());
    view.pos += 1.0;
    place_in_year(&app, &snapshot, &view, 2026);
    assert_eq!(float_of(&app), (true, "2025".into(), "3 photos".into()));
    let mut reading = heading_snapshot_copy(&snapshot);
    reading.revision += 1;
    reading.date_progress.complete = false;
    place_in_year(&app, &reading, &view, 2026);
    assert_eq!(float_of(&app), (true, "2025".into(), String::new()));
    view.pos = TOP_PAD + next.y - (FLOAT_TOP + FLOAT_H + FLOAT_CLEAR);
    place_in_year(&app, &snapshot, &view, 2026);
    assert!(app.get_roll_float_on());
    view.pos += 1.0;
    place_in_year(&app, &snapshot, &view, 2026);
    assert!(!app.get_roll_float_on());
    view.pos = TOP_PAD + next.y + next.h + 1.0;
    place_in_year(&app, &snapshot, &view, 2026);
    assert_eq!(float_of(&app), (true, "2026".into(), "1 photo".into()));
    clear(&app);
}

// ── B4 step 7b (19 November 2026): THE CARDS' LABEL ROWS ARE DRAWN (roll_heading.slint, `CardLabel`; roll.slint, the
// headings' layer). The rows read the window's own elements: the row (`cardlabel`), its name (`cardname`) and its
// detail (`carddetail`), against the picture (`rollimage`), in real pixels.

/// Inter's baseline under the middle of its line, in em (ascent 1984 and line 2478 of 2048 units).
const INTER_MID: f64 = 1984.0 / 2048.0 - 2478.0 / 2048.0 / 2.0;
fn set_cards(app: &ui::MainWindow, cards: Vec<RollCard>) {
    app.set_roll_cards(ModelRc::new(VecModel::from(cards)));
    flush();
}
/// A card at (`x`, `y`) of the picture, its size `w` x `h`, every edge moved to whole real pixels at `s` (as Rust
/// hands it over).
fn card_at(x: f64, y: f64, w: f64, h: f64, s: f64, name: &str, detail: &str, year: bool) -> RollCard {
    let (l, t) = ((x * s).round(), (y * s).round());
    RollCard {
        x: (l / s) as f32, y: (t / s) as f32,
        w: ((((x + w) * s).round() - l) / s) as f32, h: ((((y + h) * s).round() - t) / s) as f32,
        name: name.into(), detail: detail.into(), year,
    }
}
fn words_of(app: &ui::MainWindow, id: &str) -> Vec<String> {
    E::find_by_element_id(app, id).map(|e| e.accessible_label().unwrap_or_default().to_string()).collect()
}
/// Every card's label row against its card, as the owner's drawing places it (real pixels, from the picture's top-left).
#[track_caller]
fn labels_on_their_cards(app: &ui::MainWindow) -> usize {
    let s = f64::from(app.window().scale_factor());
    let img = boxes(app, "RollStage::rollimage")[0];
    let cards: Vec<RollCard> = app.get_roll_cards().iter().collect();
    let (rows, names, details) = (boxes(app, "RollStage::cardlabel"), boxes(app, "CardLabel::cardname"), boxes(app, "CardLabel::carddetail"));
    // An empty detail is not drawn at all (`visible: false`: the rig finds no element for it).
    let shown = cards.iter().filter(|c| !c.detail.is_empty()).count();
    assert_eq!((rows.len(), names.len(), details.len()), (cards.len(), cards.len(), shown), "a label row for each card, a detail for each count");
    let mut details = details.into_iter();
    for (i, c) in cards.iter().enumerate() {
        let (r, n) = (rows[i], names[i]);
        let (left, right, bottom) = (f64::from(c.x) * s, f64::from(c.x + c.w) * s, f64::from(c.y + c.h) * s);
        let (gap, size, high) = if c.year { (7.0, 15.0, 18.0) } else { (6.0, 13.0, 16.0) };
        near(r[0] - img[0], left, "the row: at the card's left");
        near(r[2], right - left, "the row: as wide as the card");
        near(r[1] - img[1], bottom + (gap * s).round(), "the row: 6 px (Months) or 7 px (Years) under the picture");
        whole(r[1] - img[1], "the row's top");
        near(n[0] - img[0], left + (2.0 * s).round(), "the name: 2 px in from the card's left");
        near(n[1], r[1], "the name: at the row's top");
        near(n[3], high * s, "the name's box: its line's height");
        whole(n[0] - img[0], "the name's left");
        whole(n[2], "the name's width");
        if c.detail.is_empty() {
            continue;
        }
        let d = details.next().expect("the detail's element");
        near(d[0] + d[2] - img[0], right - (2.0 * s).round(), "the detail: ending 2 px in from the card's right");
        whole(d[0] - img[0], "the detail's left");
        near(d[3], 15.0 * s, "the detail's box: 15 high");
        let (name_base, detail_base) = (n[1] + n[3] / 2.0 + INTER_MID * size * s, d[1] + d[3] / 2.0 + INTER_MID * 12.0 * s);
        assert!((name_base - detail_base).abs() <= 0.5 + 1e-6, "the detail on the name's baseline, to half a real pixel: {name_base} vs {detail_base}");
        if s == 1.0 {
            near(d[1] - n[1], if c.year { 3.0 } else { 1.0 }, "the detail's box at 100 %: 1 px (Months) or 3 px (Years) lower");
        }
        assert!(d[0] >= n[0] + n[2] + 8.0 * s - 0.02, "the detail begins at least 8 px after the name");
    }
    cards.len()
}

/// The label row under a month card and a year card, at the five scales in both looks: the name 2 px in from the
/// card's left, 6 px (Months) or 7 px (Years) under the picture; the detail right-aligned, ending 2 px in from the card's
/// right, on the name's baseline; the words the card's own; the font sizes' tokens 13, 15 and 12 px.
///
/// FALSIFIERS: (roll_heading.slint) the detail left-aligned (`carddetail`'s `x: cardname.x + cardname.width + 8px`);
/// `x: 0px` on `cardname`; `carddetail`'s `y: 0px` (off the baseline in Years); `name-h` 16 px in Years; `name-size`
/// `Theme.font-body` in Years; (roll.slint) `(c.year ? 6 : 7)` for the gap.
#[test]
fn card_labels_stand_under_their_cards_as_the_owners_drawing_says() {
    for glass in [false, true] {
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            let app = boot(1700.0, 1000.0, scale);
            look(&app, glass);
            library(&app, true);
            let s = f64::from(scale);
            set_cards(&app, vec![
                card_at(208.3, 90.6, 388.0, 258.0, s, "September", "412 photos", false),
                card_at(604.3, 90.6, 388.0, 258.0, s, "October", "86 photos (only in the cloud)", false),
                card_at(208.3, 420.2, 784.0, 396.0, s, "2026", "3806 photos", true),
            ]);
            assert_eq!(labels_on_their_cards(&app), 3);
            assert_eq!(words_of(&app, "CardLabel::cardname"), ["September", "October", "2026"]);
            assert_eq!(words_of(&app, "CardLabel::carddetail"), ["412 photos", "86 photos (only in the cloud)", "3806 photos"]);
            library(&app, false);
        }
    }
    let app = boot(1600.0, 1000.0, 1.0);
    let th = app.global::<ui::Theme>();
    assert_eq!((th.get_font_body(), th.get_title_size(), th.get_font_md()), (13.0, 15.0, 12.0));
}

/// An empty detail (the dates not read yet) draws nothing and the name stays at its place; a detail too long for the
/// narrowest built card (a month's, 388 px) is cut with the usual elide and the name stays whole; the longest words
/// Rust makes fit whole.
///
/// FALSIFIERS: (roll_heading.slint) drop `root.detail == "" ? 0px :` from `carddetail`'s width (an empty detail is
/// drawn, with a box); give `cardname` the width left after the detail (`root.width - 2 * root.inset - carddetail.width`: the name is
/// cut first); drop `overflow: elide` from the detail.
#[test]
fn card_labels_an_empty_detail_draws_nothing_and_a_long_one_is_cut_before_the_name() {
    for scale in [1.0f32, 1.5] {
        let s = f64::from(scale);
        let app = boot(1700.0, 1000.0, scale);
        look(&app, scale > 1.0);
        library(&app, true);
        let month = |detail: &str| card_at(208.0, 90.0, crate::roll_layout::MonthCards::SIZE.width, crate::roll_layout::MonthCards::SIZE.height, s, "September", detail, false);
        set_cards(&app, vec![month(""), card_at(208.0, 420.0, 784.0, 396.0, s, "2026", "", true)]);
        assert_eq!(labels_on_their_cards(&app), 2);
        assert!(boxes(&app, "CardLabel::carddetail").is_empty(), "an empty detail is not drawn");
        let alone = boxes(&app, "CardLabel::cardname")[0];
        // The longest words Rust makes: the longest month and a six-figure count with its cloud words.
        let longest = "300000 photos (only in the cloud)";
        set_cards(&app, vec![month(longest)]);
        labels_on_their_cards(&app);
        let (n, d) = (boxes(&app, "CardLabel::cardname")[0], boxes(&app, "CardLabel::carddetail")[0]);
        near(n[2], alone[2], "the name whole beside a detail");
        let whole_detail = d[2];
        set_cards(&app, vec![card_at(208.0, 90.0, 784.0, 396.0, s, "September", longest, false)]);
        near(boxes(&app, "CardLabel::carddetail")[0][2], whole_detail, "the longest detail is whole on a month card");
        // Too long: the detail is cut where the name's room ends (8 px after it), the name whole.
        let long = "3806 photos (only in the cloud) · 3806 photos (only in the cloud) · 3806 photos";
        set_cards(&app, vec![month(long)]);
        labels_on_their_cards(&app);
        let (n, d, r) = (boxes(&app, "CardLabel::cardname")[0], boxes(&app, "CardLabel::carddetail")[0], boxes(&app, "RollStage::cardlabel")[0]);
        near(n[2], alone[2], "the name whole beside a cut detail");
        let room = r[0] + r[2] - (2.0 * s).round() - (n[0] + n[2] + 8.0 * s);
        assert!(d[2] <= room + 0.02 && d[2] > room - s - 0.02, "the detail fills the room left and no more: {} of {room}", d[2]);
        library(&app, false);
    }
}

/// The label rows ride the roll with the picture: as Rust places the cards at roll positions that are not whole
/// pixels, at every scale, each row stands under its card on whole real pixels. They are in the headings' layer (cut
/// at the picture's edges, under the floating heading), not in the scroller's band; the rig checks only the rows'
/// places.
///
/// FALSIFIER: (roll.slint) `y: c.y + c.h + (c.year ? 7px : 6px);` (off whole real pixels at 125 and 175 %).
#[test]
fn card_labels_ride_the_scroll_with_the_picture_on_whole_real_pixels() {
    for level in [TimelineLevel::Months, TimelineLevel::Years] {
        let (_model, snapshot) = card_headings(level);
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            let app = boot(1600.0, 1000.0, scale);
            look(&app, scale > 1.4);
            library(&app, true);
            let mut view = View { pos: TOP_PAD, width: 1600.0, height: 1000.0, reach: f64::from(app.get_under_top()), scale: f64::from(scale) };
            let mut looked = 0;
            for step in [0.0, 0.25, 0.25, 0.5, 33.25, 0.75, 101.5, 0.25, 17.75] {
                view.pos += step;
                place_in_year(&app, &snapshot, &view, 2026);
                flush();
                looked += labels_on_their_cards(&app);
            }
            assert!(looked >= 9, "cards were in view at every position: {looked}");
            library(&app, false);
            clear(&app);
        }
    }
}
