//! THE FOLDER STEP'S TWO SHARED PARTS, `FolderRow` AND `MarksBar` (folder_parts.slint; 29 November 2026), drawn from
//! fixture `FolderLine`s in the title bar's folder menu, their first mount: what shows at each stage of the facts'
//! arrival (not counted, counted, not readable, a cover only in the cloud), where each part stands, and where the marks
//! lie along the bar (at 0, 0.5 and 1). Rig tests, a child module of `title_bar_ways_tests.rs`, on its helpers and on
//! `title_row_menu_tests.rs`'s. The colours (the blue of a pick, the red of a reject, the open folder's blue name) are
//! not readable in the rig: the sheet of step 2 shows them.

use i_slint_backend_testing::ElementHandle as E;
use slint::{ModelRc, VecModel};

use super::title_row_menu_tests::{line, near, open_menu};
use super::{coast, glass_app, row, R};
use crate::test_rig::{find, rect};
use crate::ui;

fn mark(at: f32, reject: bool) -> ui::FolderMark {
    ui::FolderMark { at, reject }
}

/// Five folders, one a state: names only yet; counted with nothing marked; counted with marks at 0, 0.5 and 1 (the
/// open folder, with its cover); not readable; counted, its first photo only in the cloud.
fn fixtures() -> Vec<ui::FolderLine> {
    let cover = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(4, 3));
    vec![
        line("Names only", "D:\\P\\Names only", false),
        ui::FolderLine { counted: true, photos: 174, ..line("Counted", "D:\\P\\Counted", false) },
        ui::FolderLine {
            counted: true,
            photos: 12345,
            marks: ModelRc::new(VecModel::from(vec![mark(0.0, false), mark(0.5, true), mark(1.0, false)])),
            picks: 2,
            rejects: 1,
            thumb: cover,
            thumb_valid: true,
            ..line("Marked", "D:\\P\\Marked", true)
        },
        ui::FolderLine { readable: false, counted: true, photos: 9, ..line("Locked", "D:\\P\\Locked", false) },
        ui::FolderLine { counted: true, photos: 0, cloud: true, ..line("Cloud", "D:\\P\\Cloud", false) },
    ]
}

/// The parts of one id inside the row's menu that lie in the row `r` (by their middle's height).
fn inside(app: &ui::MainWindow, id: &str, r: R) -> Vec<E> {
    find(app, &format!("MainWindow::rowmenu / {id}"))
        .into_iter()
        .filter(|e| {
            let p = rect(e);
            let mid = p.1 + p.3 / 2.0;
            mid >= r.1 && mid < r.1 + r.3
        })
        .collect()
}

fn one(app: &ui::MainWindow, id: &str, r: R) -> R {
    let v = inside(app, id, r);
    assert_eq!(v.len(), 1, "one `{id}` in the row at y {}", r.1);
    rect(&v[0])
}

/// WHAT A FOLDER'S ROW SHOWS AT EACH STAGE, AND WHERE (the contract's order of arrival: the names at once, then the
/// counts, the marks, the cover). Names only: the thumbnail's well and the name; no bar, no count. Counted: the bar
/// and the count, the number written without a thousands separator. Not readable: the name only. A first photo only in
/// the cloud: the cloud outline in the thumbnail's place. In every state the name stands at the same place (62 px in,
/// 3 px above the thumbnail's top), so nothing moves when the rest arrives. The places: the thumbnail 39 x 26, 13 px
/// in, centred in the row; the bar 90 x 4, under the name's start, 21 px under the name's top; the count's right edge
/// 13 px inside the menu, its top 4 px under the thumbnail's.
///
/// FALSIFIERS (folder_parts.slint): `property <bool> facts: root.line.readable;` (seen red: a bar and a count before
/// the counts arrived); `if true : thumb := JumpThumb` (a thumbnail on a folder that cannot be read); `x: root.name-x`
/// → `x: root.side + (root.line.readable ? 49px : 0px)` on the name (a not-readable folder's name jumps left).
#[test]
fn a_folder_row_shows_what_has_arrived_each_part_at_its_place() {
    let app = glass_app(1);
    row(&app, &coast(), None);
    app.set_row_menu_rows(ModelRc::new(VecModel::from(fixtures())));
    let p = open_menu(&app);
    let mut rows: Vec<R> = find(&app, "MainWindow::rowmenu / MenuPanel::panel").iter().flat_map(|e| e.query_descendants().match_type_name("FolderRow").find_all()).map(|e| rect(&e)).collect();
    rows.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    assert_eq!(rows.len(), 5, "five folders");
    // (thumbnail, bar, the count's words, cloud outline)
    let want = [(1, 0, "", 0), (1, 1, "174", 0), (1, 1, "12345", 0), (0, 0, "", 0), (1, 1, "0", 1)];
    let names = ["Names only", "Counted", "Marked", "Locked", "Cloud"];
    for (k, r) in rows.iter().enumerate() {
        let what = names[k];
        let (thumbs, bars, count, cloud) = want[k];
        assert_eq!(inside(&app, "FolderRow::thumb", *r).len(), thumbs, "{what}: its thumbnail");
        assert_eq!(inside(&app, "FolderRow::bar", *r).len(), bars, "{what}: its marks bar");
        let n = inside(&app, "FolderRow::count", *r);
        assert_eq!(n.len(), 1, "{what}: the count's text is always mounted");
        assert_eq!(n[0].accessible_label().unwrap_or_default().as_str(), count, "{what}: the count's words");
        let glyphs = find(&app, "MainWindow::rowmenu / MenuPanel::panel").iter().flat_map(|e| e.query_descendants().match_type_name("CloudGlyph").find_all()).filter(|e| { let g = rect(e); g.1 >= r.1 && g.1 < r.1 + r.3 }).count();
        assert_eq!(glyphs, cloud, "{what}: the cloud outline");
        // The name: the same place in every state.
        let name = one(&app, "FolderRow::name", *r);
        let thumb_y = r.1 + (r.3 - 26.0) / 2.0;
        assert!(near(name.0, p.0 + 62.0) && near(name.1, thumb_y - 3.0), "{what}: the name stands 62 px in, 3 px above the thumbnail's top ({name:?} in {r:?})");
        if thumbs == 1 {
            let t = one(&app, "FolderRow::thumb", *r);
            assert!(near(t.0, p.0 + 13.0) && near(t.1, thumb_y) && near(t.2, 39.0) && near(t.3, 26.0), "{what}: the thumbnail 39 x 26, 13 px in, centred ({t:?} in {r:?})");
        }
        if bars == 1 {
            let b = one(&app, "FolderRow::bar", *r);
            assert!(near(b.0, name.0) && near(b.1, name.1 + 21.0) && near(b.2, 90.0) && near(b.3, 4.0), "{what}: the bar 90 x 4, 21 px under the name's top ({b:?})");
            let cnt = rect(&n[0]);
            assert!(near(cnt.0 + cnt.2, p.0 + p.2 - 13.0) && near(cnt.1, thumb_y + 4.0), "{what}: the count ends 13 px inside the menu, 4 px under the thumbnail's top ({cnt:?})");
            assert!(name.0 + name.2 <= cnt.0 - 8.0 + 0.02, "{what}: the name ends 8 px before the count");
        }
    }
    assert!(rows.windows(2).all(|w| near(w[1].1 - w[0].1, 44.0)), "the rows are 44 px apart ({rows:?})");
}

/// THE MARKS LIE ALONG THE BAR: a mark at 0 at the bar's left edge, at 1 flush with its right edge, at 0.5 centred, each
/// 1.5 px wide and the bar's full height; a counted folder with nothing marked has the plain bar; a place outside 0..1
/// is held at the bar's end.
///
/// FALSIFIERS (folder_parts.slint, `MarksBar`): `x: … * root.width` (seen red: the mark at 1 lies outside the bar);
/// `height: root.height / 2` on a mark.
#[test]
fn the_marks_lie_along_the_bar_from_edge_to_edge() {
    let app = glass_app(1);
    row(&app, &coast(), None);
    let mut lines = fixtures();
    lines.push(ui::FolderLine {
        counted: true,
        marks: ModelRc::new(VecModel::from(vec![mark(-0.5, true), mark(1.5, true)])),
        ..line("Outside", "D:\\P\\Outside", false)
    });
    app.set_row_menu_rows(ModelRc::new(VecModel::from(lines)));
    open_menu(&app);
    let mut bars: Vec<R> = find(&app, "MainWindow::rowmenu / FolderRow::bar").iter().map(rect).collect();
    bars.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
    assert_eq!(bars.len(), 4, "the four counted, readable folders");
    let marks_of = |b: R| -> Vec<R> {
        let mut v: Vec<R> = inside(&app, "MarksBar::mark", (b.0, b.1 - 1.0, b.2, b.3 + 2.0)).iter().map(rect).collect();
        v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        v
    };
    assert!(marks_of(bars[0]).is_empty(), "nothing marked: the plain bar");
    let (b, m) = (bars[1], marks_of(bars[1]));
    assert_eq!(m.len(), 3, "three marks");
    assert!(m.iter().all(|r| near(r.2, 1.5) && near(r.3, b.3) && near(r.1, b.1)), "each 1.5 px wide and the bar's height ({m:?})");
    assert!(near(m[0].0, b.0), "at 0: the bar's left edge ({:?}, {b:?})", m[0]);
    assert!(near(m[1].0 + 0.75, b.0 + b.2 / 2.0), "at 0.5: centred ({:?})", m[1]);
    assert!(near(m[2].0 + m[2].2, b.0 + b.2), "at 1: flush with the right edge ({:?})", m[2]);
    let m = marks_of(bars[3]);
    assert!(m.len() == 2 && near(m[0].0, bars[3].0) && near(m[1].0 + m[1].2, bars[3].0 + bars[3].2), "a place outside 0..1 is held at the bar's end ({m:?})");
}
