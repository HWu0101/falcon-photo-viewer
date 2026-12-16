//! THE PHOTO COUNTER STAYS LONGER IN A NARROW TITLE BAR (the owner, 6 December 2026, message 871: "it should keep the
//! total count (currrent/total button) for a while until the window is too narrow to hold the photo's name (the folder
//! goes into...+down arrow, but typically photo names stay), and the flag/reject count buttons stay hidden early in
//! narrow windows as is"). As the window narrows, the picks and the rejects leave first, where all three numbers left
//! before; the counter stays while the path beside it still shows the photo's name whole, and leaves before it would be
//! cut. A title that is a folder's own path (no photo's name) has no number beside it once that path would be cut.
//! The counter's leaving is one step: it leaves once and comes back once at the same width, in every form of the title
//! (the owner, 6 December 2026, message 874: "A with the fault corrected": while it is in the bar the photo's name keeps
//! its whole room and the open folder's name takes what is left).
//! Rig tests (Slint's testing backend, no window, no GPU), on the helpers of `title_bar_ways_tests.rs` (this file is its
//! child module). The pictures are the look lane's (`FALCON_LOOK_TBNUMS`, `platform-tests/stage_look_tbways.rs`).

use std::path::{Path, PathBuf};

use slint::{ComponentHandle, Model};

use super::{all, deep, glass_app, hover, legacy_app, line_words, one_line, piece3, row, DEEP_DIR, R};
use crate::title_row::{self, Crumb};
use crate::ui;

/// The numbers in the bar (the counter, the picks, the rejects: each a `HudChip`), left to right.
fn nums(app: &ui::MainWindow) -> Vec<R> {
    let mut v = all(app, "HudChip");
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    v
}

/// The bar's centre band, where every member of the group stands.
fn band(app: &ui::MainWindow) -> R {
    super::super::by_id(app, "MainToolbar::hudclip")
}

fn inside(r: R, band: R) -> bool {
    r.0 >= band.0 - 0.01 && r.0 + r.2 <= band.0 + band.2 + 0.01
}

fn at(app: &ui::MainWindow, w: u32) {
    app.window().set_size(slint::LogicalSize::new(w as f32, 800.0));
    hover(app, 100.0, 300.0);
}

/// The width of `words` as the one-line path draws them in legacy blur (`Theme.font-body`, the window's family): the
/// row's measuring text measures at `Theme.font-md` in the same family and weight, and a text's width follows its size
/// (the shaper adds advances scaled from the font's own units, with no hinting).
fn line_width(app: &ui::MainWindow, words: &str) -> f32 {
    let theme = app.global::<ui::Theme>();
    title_row::measure(app, words) * theme.get_font_body() / theme.get_font_md()
}

/// The one-line path's text as laid out (its width is the piece's).
fn line_box(app: &ui::MainWindow) -> R {
    super::super::by_id(app, "MainToolbar::pathtxt")
}

#[cfg(windows)]
const TRIPS: &str = r"D:\Archive\Camera_Uploads\Selected_Work\Photos_2026_Autumn_Trips";
#[cfg(not(windows))]
const TRIPS: &str = "/Archive/Camera_Uploads/Selected_Work/Photos_2026_Autumn_Trips";

fn trips_file(length: usize) -> String {
    format!("{}.jpg", &"Landscape_2026-12-16_".repeat(3)[..length - 4])
}

/// The default buttons and four-digit counter at 100 % with Inter. Both glass ways draw the folder row.
/// Legacy blur always draws the one-line path. FALSIFIER: at 48 (the next multiple of four above 45)
/// legacy blur loses picks and rejects with the 60-character name at 1536 px.
#[test]
fn a_long_title_file_name_keeps_the_picks_and_rejects_at_laptop_width() {
    let limit = title_row::FILE_NAME_LIMIT;
    for (look, way) in [("glass", 1), ("dark", 2), ("legacy", 0)] {
        let app = if way == 0 { legacy_app() } else { glass_app(way) };
        #[cfg(target_os = "macos")]
        {
            app.set_native_window_controls(true);
            app.set_titlebar_leading_inset(80.0);
            app.set_is_mac(true);
        }
        app.set_count_all(8888);
        app.set_count_picks(888);
        app.set_count_rejects(888);
        app.set_hud_pos("8888/8888".into());
        app.set_hud_pos_widest_a("0000/8888".into());
        app.set_hud_pos_widest_b("8888/8888".into());
        assert_eq!(app.window().scale_factor(), 1.0);
        at(&app, 1536);
        for length in [60, limit] {
            let file = trips_file(length);
            let shown = if length == limit { file.clone() } else { format!("{}….jpg", &file[..limit - 4]) };
            one_line(&app, TRIPS, &file);
            assert_eq!(nums(&app).len(), 3, "{look}, {length} characters at limit {limit}: counter, picks and rejects");
            let last = app.get_tb_row().iter().last().unwrap();
            assert!(last.file);
            assert_eq!(last.text.as_str(), shown);
            let crumb = app.get_tb_crumbs().iter().last().unwrap();
            assert_eq!(crumb.text, last.text);
            assert_eq!(crumb.ta.as_str(), title_row::template(&shown, '8'));
            assert_eq!(crumb.tb.as_str(), title_row::template(&shown, '0'));
            assert_eq!(crumb.path.as_str(), Path::new(TRIPS).join(&file).to_string_lossy());
            assert_eq!(last.path, crumb.path);
        }
    }
}

#[test]
fn the_one_line_title_limits_only_the_photo_name_and_keeps_the_hover_text() {
    let app = legacy_app();
    let file = trips_file(60);
    let shown = format!("{}….jpg", &file[..title_row::FILE_NAME_LIMIT - 4]);
    let dir = Path::new(TRIPS);
    let (full, mid, folder) = crate::support::hud_path_tiers(dir, &file);
    let (bar_full, bar_mid, _) = crate::support::hud_path_tiers(dir, &shown);
    one_line(&app, TRIPS, &file);
    let bar = app.get_toolbar_state();
    assert_eq!(bar.path_text.as_str(), bar_full);
    assert_eq!(bar.path_mid.as_str(), bar_mid);
    assert_eq!(bar.path_dir.as_str(), folder);
    assert_eq!(bar.path_tip_text.as_str(), full);
    assert_eq!(app.get_path_text().as_str(), full);
    assert_eq!(app.get_path_mid().as_str(), mid);
    at(&app, 1920);
    assert_eq!(line_words(&app), bar_full);
    at(&app, 1280);
    assert_eq!(line_words(&app), bar_mid);

    let folder_only = dir.join(file);
    crate::support::publish_folder_words(&app, &folder_only);
    let bar = app.get_toolbar_state();
    assert_eq!(bar.path_text.as_str(), crate::support::hud_dir(&folder_only));
    assert_eq!(bar.path_dir, bar.path_text);
    assert!(bar.path_mid.is_empty());
}

/// (a) THE ROW OF FOLDERS (ways A and B), the photo view, the deep path, the window from 1600 down to 900 px in 4 px
/// steps: there is a span of widths where the counter is in the bar and the picks and the rejects are not; at every
/// width of it the one number is the counter at its whole width (as at 1600 px), inside the band and after the path's
/// piece, and the photo's name (the row's last item) is drawn at its own width or more, never cut: the counter leaves no
/// later than the photo's name would be cut beside it.
///
/// FALSIFIER (toolbar.slint, `hudclip`): `property <bool> pos-show: self.chips-show;` (the counter leaves with the picks
/// and the rejects, as before): no width shows the counter alone. Or in title_row.rs `decide`, `pos_fit` true whenever
/// the piece has its least room: the counter stands beside a cut photo's name.
#[test]
fn the_counter_stays_beside_the_rows_whole_photo_name_after_the_picks_and_rejects_leave() {
    for way in [1, 2] {
        let app = glass_app(way);
        at(&app, 1600);
        row(&app, &deep(), None);
        let wide = nums(&app);
        assert_eq!(wide.len(), 3, "way {way}: the three numbers at 1600 px");
        let counter_w = wide[0].2;
        let mut alone = Vec::new();
        for w in (900..=1600u32).rev().step_by(4) {
            at(&app, w);
            row(&app, &deep(), None);
            let n = nums(&app);
            if n.len() != 1 {
                continue;
            }
            alone.push(w);
            let (c, b, p) = (n[0], band(&app), piece3(&app));
            assert!((c.2 - counter_w).abs() < 0.01, "way {way}, {w} px: the one number {c:?} is the counter, whole ({counter_w} wide)");
            assert!(inside(c, b), "way {way}, {w} px: the counter {c:?} inside the band {b:?}");
            assert!(p.0 + p.2 <= c.0 + 0.01, "way {way}, {w} px: the path's piece {p:?} ends before the counter {c:?}");
            let last = app.get_tb_row().iter().last().expect("the row");
            assert!(last.file, "way {way}, {w} px: the row ends with the photo's name ({last:?})");
            let own = title_row::measure(&app, &last.text);
            assert!(last.room == 0.0 || last.room >= own - 0.01, "way {way}, {w} px: the counter beside the photo's name cut to {} of {own} px", last.room);
        }
        assert!(!alone.is_empty(), "way {way}: no width shows the counter without the picks and the rejects");
        println!("way {way}: the counter alone from {:?} to {:?} px", alone.last(), alone.first());
    }
}

/// (b) THE ONE-LINE PATH IN LEGACY BLUR, the photo view, the deep path as the app composes it, the window from 1600 px
/// down in 1 px steps to a width with no number: once the picks and the rejects have left, the counter is in the bar at
/// every width where the MIDDLE form ("…" and the photo's name) or the whole path fits beside it (the room beside the
/// counter, `TbRow.avail-pos`, with the piece's 4 px to spare; half a pixel either side of the edge is not judged, as the
/// drawn width is the measured one scaled to the line's size), and at none where neither does; so its last width is
/// pinned. At every width with the counter alone the words are the whole path or its middle form (the middle form where
/// the whole path does not fit beside the counter), drawn whole in their piece, and the counter is whole inside the
/// band; the counter does stand beside the middle form at some widths.
///
/// FALSIFIERS (toolbar.slint, `hudclip`): the one-line arm of `pos-show` reading `mpathfull` alone (the counter only
/// beside the whole path): no width shows the counter beside the middle form; the arm demanding 60 px more of `cap-pos`
/// (`… + self.path-pad + 60px <= self.cap-pos`): the counter is gone at widths where the middle form fits beside it.
#[test]
fn in_legacy_blur_the_counter_stays_beside_the_middle_form() {
    let app = legacy_app();
    let (full, mid, _) = crate::support::hud_path_tiers(Path::new(DEEP_DIR), "IMG_1017.JPG");
    let fits = line_width(&app, &full).min(line_width(&app, &mid)) + 4.0;
    at(&app, 1600);
    one_line(&app, DEEP_DIR, "IMG_1017.JPG");
    let wide = nums(&app);
    assert_eq!(wide.len(), 3, "the three numbers at 1600 px");
    let counter_w = wide[0].2;
    let mut alone = Vec::new();
    let mut picks_gone = false;
    let mut last_n = 3;
    for w in (700..=1600u32).rev() {
        at(&app, w);
        one_line(&app, DEEP_DIR, "IMG_1017.JPG");
        let n = nums(&app);
        last_n = n.len();
        picks_gone |= n.len() < 3;
        if !picks_gone {
            continue;
        }
        let beside = app.global::<ui::TbRow>().get_avail_pos();
        if beside >= 60.5 && fits <= beside - 0.5 {
            assert_eq!(n.len(), 1, "{w} px: a form with the photo's name fits beside the counter ({fits} px in {beside}) and the counter is not in the bar");
        }
        if beside < 59.5 || fits > beside + 0.5 {
            assert!(n.is_empty(), "{w} px: no form with the photo's name fits beside the counter ({fits} px in {beside}) and {} numbers are in the bar", n.len());
        }
        if n.len() != 1 {
            continue;
        }
        let words = line_words(&app);
        alone.push((w, words.clone()));
        let (c, b, t) = (n[0], band(&app), line_box(&app));
        assert!(words == full || words == mid, "{w} px: beside the counter the whole path or its middle form, not {words:?}");
        if line_width(&app, &full) + 4.0 > beside + 0.5 {
            assert_eq!(words, mid, "{w} px: the whole path does not fit beside the counter, so the middle form");
        }
        assert!(line_width(&app, &words) <= t.2 + 0.5, "{w} px: {words:?} ({} px) is cut in its piece {t:?}", line_width(&app, &words));
        assert!((c.2 - counter_w).abs() < 0.01 && inside(c, b), "{w} px: the counter {c:?} whole inside the band {b:?}");
        assert!(t.0 + t.2 <= c.0 + 0.01, "{w} px: the path {t:?} ends before the counter {c:?}");
    }
    assert_eq!(last_n, 0, "no number at 700 px");
    assert!(alone.iter().any(|(_, t)| *t == mid), "no width shows the counter beside the middle form ({alone:?})");
    println!("legacy blur: the counter alone from {:?} to {:?} px", alone.last().map(|a| a.0), alone.first().map(|a| a.0));
}

/// The width of `words` as the one-line path draws them in this window's look: legacy blur at `Theme.font-body`
/// ([`line_width`]), the new glass at `Theme.font-md` (the row's measuring text's own size).
fn drawn_width(app: &ui::MainWindow, words: &str) -> f32 {
    if app.get_stage_under_on() { title_row::measure(app, words) } else { line_width(app, words) }
}

/// A photo at the top of a drive whose whole path is NARROWER than its middle form (the review's generated case), in
/// the platform's own form: Windows a drive with a narrow letter ("I:\", so the whole path "I:\A123456.jpg" against
/// "…\A123456.jpg"); the Mac the top of its start drive ("/": "/A123456.jpg" against "…/A123456.jpg").
const TOP: &str = if cfg!(windows) { "I:\\" } else { "/" };
const TOP_FILE: &str = "A123456.jpg";

/// One width of the one-line sweep at a drive's top: the window's width, the numbers in the bar, the room beside the
/// counter (`TbRow.avail-pos`), the words drawn and their piece (none while the path is not in the bar).
struct LineStep {
    w: u32,
    n: usize,
    beside: f32,
    words: String,
    piece: Option<R>,
}

/// The one-line path of [`TOP`]'s photo, the window from 1600 px down in 1 px steps to 700 px (a width with no number),
/// every width after the picks and the rejects have left. Legacy blur, or the new glass's way "Today".
fn top_sweep(app: &ui::MainWindow) -> Vec<LineStep> {
    at(app, 1600);
    one_line(app, TOP, TOP_FILE);
    assert_eq!(nums(app).len(), 3, "the three numbers at 1600 px");
    let mut out = Vec::new();
    for w in (700..=1600u32).rev() {
        at(app, w);
        one_line(app, TOP, TOP_FILE);
        let n = nums(app).len();
        if n == 3 && out.is_empty() {
            continue;
        }
        out.push(LineStep { w, n, beside: app.global::<ui::TbRow>().get_avail_pos(), words: line_words(app), piece: crate::test_rig::rect_of(app, "MainToolbar::pathtxt") });
    }
    assert_eq!(out.last().map(|s| s.n), Some(0), "no number at 700 px");
    out
}

/// (d) THE ONE-LINE PATH AT A DRIVE'S TOP (legacy blur, and the new glass's way "Today"): the whole path is narrower
/// than its middle form. Swept in 1 px steps from 1600 px down to a width with no number: at every width after the picks
/// and the rejects have left, the counter is in the bar exactly while the whole path or the middle form fits beside it
/// (the room beside the counter with the piece's spare room: 4 px in legacy blur, 28 as glass; half a pixel either side
/// of the edge is not judged).
///
/// FALSIFIER (toolbar.slint, `hudclip`): the one-line arm of `pos-show` asking only whether the middle form fits
/// (`mpathmid.preferred-width + self.path-pad <= self.cap-pos`): the counter is gone at widths where the whole path fits
/// beside it.
#[test]
fn at_a_drive_s_top_the_counter_stays_while_the_whole_path_fits_beside_it() {
    for glass in [false, true] {
        let look = if glass { "the new glass, way \"Today\"" } else { "legacy blur" };
        let app = if glass { glass_app(0) } else { legacy_app() };
        let (full, mid, _) = crate::support::hud_path_tiers(Path::new(TOP), TOP_FILE);
        let (fw, mw) = (drawn_width(&app, &full), drawn_width(&app, &mid));
        assert!(fw < mw, "{look}: the whole path {full:?} ({fw} px) is narrower than its middle form {mid:?} ({mw} px)");
        let fits = fw.min(mw) + if glass { 28.0 } else { 4.0 };
        let mut alone = Vec::new();
        for s in top_sweep(&app) {
            assert!(s.n <= 1, "{look}, {} px: the picks and the rejects came back ({} numbers)", s.w, s.n);
            if s.beside >= 60.5 && fits <= s.beside - 0.5 {
                assert_eq!(s.n, 1, "{look}, {} px: the whole path fits beside the counter ({fits} px in {}) and the counter is not in the bar", s.w, s.beside);
            }
            if s.beside < 59.5 || fits > s.beside + 0.5 {
                assert_eq!(s.n, 0, "{look}, {} px: neither form fits beside the counter ({fits} px in {}) and the counter is in the bar", s.w, s.beside);
            }
            if s.n == 1 {
                alone.push(s.w);
            }
        }
        println!("{look}: the counter alone from {:?} to {:?} px", alone.last(), alone.first());
    }
}

/// (e) THE WORDS BESIDE THE COUNTER AT A DRIVE'S TOP: the same sweep as (d), legacy blur and the way "Today": at every
/// width at which the counter is in the bar (the picks and the rejects gone), the words drawn are the whole path or the
/// middle form, drawn whole in their piece; and the counter alone is seen at one width at least.
///
/// FALSIFIER (toolbar.slint, `hudclip`): `path-shown` choosing from `cap-free` (`pill-cap`'s counter arm taken out): the
/// whole path is chosen where it does not fit beside the counter, and is drawn cut.
#[test]
fn at_a_drive_s_top_the_words_beside_the_counter_are_a_whole_form() {
    for glass in [false, true] {
        let look = if glass { "the new glass, way \"Today\"" } else { "legacy blur" };
        let app = if glass { glass_app(0) } else { legacy_app() };
        let (full, mid, _) = crate::support::hud_path_tiers(Path::new(TOP), TOP_FILE);
        let mut alone = 0;
        for s in top_sweep(&app) {
            if s.n != 1 {
                continue;
            }
            alone += 1;
            assert!(s.words == full || s.words == mid, "{look}, {} px: beside the counter the whole path or the middle form, not {:?}", s.w, s.words);
            let dw = drawn_width(&app, &s.words);
            let piece = s.piece.unwrap_or_else(|| panic!("{look}, {} px: the counter with no path", s.w));
            assert!(dw <= piece.2 + 0.5, "{look}, {} px: {:?} ({dw} px) is cut in its piece {piece:?}", s.w, s.words);
        }
        assert!(alone > 0, "{look}: no swept width shows the counter alone in the bar");
        println!("{look}: the counter alone at {alone} widths");
    }
}

/// THE REVIEW'S CASE FOR THE ROW: a short photo's name in a folder whose name is long, with parent folders (generated
/// names; Windows's form, which the row only compares).
fn long_open_folder() -> Vec<Crumb> {
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    let dir = r"D:\Photos\Shoots\Weekend selects and more";
    vec![
        c("D:", "D:\\", false),
        c("Photos", r"D:\Photos", false),
        c("Shoots", r"D:\Photos\Shoots", false),
        c("Weekend selects and more", dir, false),
        c("a1.jpg", &format!(r"{dir}\a1.jpg"), true),
    ]
}

/// One width of the row's sweep: the window's width, the numbers in the bar, the row as shown, the room beside the
/// counter (`TbRow.avail-pos`).
struct RowStep {
    w: u32,
    n: usize,
    row: Vec<ui::TbItem>,
    beside: f32,
}

fn row_sweep(app: &ui::MainWindow, list: &[Crumb], widths: impl Iterator<Item = u32>) -> Vec<RowStep> {
    widths
        .map(|w| {
            at(app, w);
            row(app, list, None);
            RowStep { w, n: nums(app).len(), row: app.get_tb_row().iter().collect(), beside: app.global::<ui::TbRow>().get_avail_pos() }
        })
        .collect()
}

/// (f) THE COUNTER LEAVES ONCE (the row of folders, ways A and B, the review's case: a long open folder's name, a short
/// photo's name, parent folders). The window swept down in 1 px steps from 1300 px (all three numbers) to 700 px (none):
/// after the picks and the rejects have left, the counter's being in the bar changes exactly once.
///
/// FALSIFIER (title_row.rs `decide`): `pos_fit` judged from the row as the equal sharing decides it for the room beside
/// the counter (the last name's share whole): the counter leaves when the photo's name would share its room with the open
/// folder's, comes back when the open folder goes into the "…", and leaves again.
#[test]
fn with_a_long_open_folder_the_counter_leaves_once_as_the_window_narrows() {
    for way in [1, 2] {
        let app = glass_app(way);
        let steps = row_sweep(&app, &long_open_folder(), (700..=1300u32).rev());
        assert_eq!(steps[0].n, 3, "way {way}: the three numbers at 1300 px");
        assert_eq!(steps.last().map(|s| s.n), Some(0), "way {way}: no number at 700 px");
        let after: Vec<&RowStep> = steps.iter().skip_while(|s| s.n == 3).collect();
        let changes: Vec<u32> = after.windows(2).filter(|p| (p[0].n == 1) != (p[1].n == 1)).map(|p| p[1].w).collect();
        assert_eq!(changes.len(), 1, "way {way}: after the picks and the rejects left at {} px the counter's being in the bar changed at {changes:?} px", after[0].w);
        assert_eq!(after[0].n, 1, "way {way}: the counter stays when the picks and the rejects leave at {} px", after[0].w);
        assert!(after.iter().all(|s| s.n <= 1), "way {way}: the picks and the rejects came back");
        println!("way {way}: the picks and the rejects shown down to {} px; the counter down to {} px", after[0].w + 1, changes[0] + 1);
    }
}

/// (g) BESIDE THE COUNTER THE PHOTO'S NAME STAYS WHOLE AND THE OPEN FOLDER GIVES WAY (the owner, 6 December 2026, message
/// 874: "A with the fault corrected": "while the counter is in the bar the photo's name keeps its whole room and the
/// folder's name takes what is left"). The review's case, ways A and B, swept down in 1 px steps from 1300 px to 700 px
/// and up again:
/// - the counter leaves and comes back at the same width;
/// - at every width with the counter alone the photo's name is whole (its pattern's room);
/// - one width narrower than the counter's last, the row's "…" and the photo's name do not fit beside the counter (it
///   did not leave early), and at its last width they do;
/// - beside the counter the open folder's name is whole, or cut short to exactly the room left for it (rounded down, as
///   `beside_counter` rounds it) while that is at least its least width (its first letter and its "…"), or in the "…"
///   once less is left; each of the three is seen.
///
/// FALSIFIER (title_row.rs `decide`): the counter-alone row decided by `narrowest` and `caps` (equal shares): beside the
/// counter the open folder goes into the "…" while more than its least width would be left for it.
#[test]
fn beside_the_counter_the_photo_s_name_stays_whole_and_the_open_folder_gives_way() {
    use title_row::Item::{Ell, Name};
    let list = long_open_folder();
    for way in [1, 2] {
        let app = glass_app(way);
        let down = row_sweep(&app, &list, (700..=1300u32).rev());
        let up = row_sweep(&app, &list, 700..=1300u32);
        let leave = down.iter().filter(|s| s.n == 1).map(|s| s.w).min().expect("the counter alone at some width");
        let back = up.iter().find(|s| s.n == 1).map(|s| s.w).expect("the counter back at some width");
        assert_eq!(back, leave, "way {way}: the counter left at {leave} px (its last width) and came back at {back} px");
        let tb = app.global::<ui::TbRow>();
        let (gaps, ell, bold) = (title_row::gaps(&app), title_row::measure(&app, "…"), tb.get_active_weight());
        let file_w = ["a1.jpg", "a8.jpg", "a0.jpg"].map(|s| title_row::measure(&app, s)).into_iter().fold(0.0, f32::max);
        let folder = title_row::limit_name(&list[3].text);
        let own = title_row::measure_at(&app, &folder, bold);
        let least = title_row::measure_at(&app, "W", bold) + ell;
        // The row's "…" and the photo's name, with its 4 px to spare; and what is left for the open folder's name in the
        // row "…", the open folder, the photo's name.
        let shortest = title_row::width_of(&[Ell, Name(1)], &[0.0, file_w], Some(1), gaps, ell) + title_row::SLACK;
        let left_for = |beside: f32| beside - title_row::SLACK - title_row::width_of(&[Ell, Name(0), Name(1)], &[0.0, file_w], Some(1), gaps, ell);
        let (mut whole, mut cut, mut gone) = (0, 0, 0);
        for s in down.iter().filter(|s| s.n == 1) {
            let last = s.row.last().expect("the row");
            assert!(last.file && (last.room == 0.0 || last.room >= file_w - 0.01), "way {way}, {} px: beside the counter the photo's name {last:?} is not whole ({file_w} px)", s.w);
            match s.row.iter().find(|i| i.active) {
                Some(a) if a.room == 0.0 || a.room >= own - 0.01 => whole += 1,
                Some(a) => {
                    cut += 1;
                    let given = left_for(s.beside).floor().max(1.0);
                    assert!((a.room - given).abs() < 0.01, "way {way}, {} px: the open folder's name given {} px, not the room left ({given} px)", s.w, a.room);
                    assert!(a.room >= least - 1.0, "way {way}, {} px: the open folder's name cut to {} px, less than its least {least}", s.w, a.room);
                    assert!(left_for(s.beside) >= least - 0.01, "way {way}, {} px: the open folder's name shown with {} px left for it, less than its least {least}", s.w, left_for(s.beside));
                }
                None => {
                    gone += 1;
                    let kinds: Vec<i32> = s.row.iter().map(|i| i.kind).collect();
                    assert_eq!(kinds, vec![1, 0], "way {way}, {} px: the \"…\" and the photo's name ({:?})", s.w, s.row);
                    assert!(left_for(s.beside) < least + 0.01, "way {way}, {} px: the open folder in the \"…\" with {} px left for it (its least {least})", s.w, left_for(s.beside));
                }
            }
        }
        let at_leave = down.iter().find(|s| s.w == leave).expect("its last width");
        let narrower = down.iter().find(|s| s.w + 1 == leave).expect("one width narrower");
        assert!(shortest <= at_leave.beside, "way {way}, {leave} px: the \"…\" and the photo's name ({shortest} px) fit beside the counter ({})", at_leave.beside);
        assert!(shortest > narrower.beside, "way {way}, {} px: the \"…\" and the photo's name ({shortest} px) still fit beside the counter ({}): it left early", narrower.w, narrower.beside);
        assert!(whole > 0 && cut > 0 && gone > 0, "way {way}: beside the counter the open folder whole at {whole}, cut at {cut}, in the \"…\" at {gone} widths");
        println!("way {way}: the counter's last width {leave} px; the open folder whole at {whole}, cut at {cut}, in the \"…\" at {gone} widths");
    }
}

/// A folder deep down with long generated names, in the platform's own form (Windows: from the drive "D:\"; the Mac:
/// from "/D"), whose title is long at every window this row sweeps.
fn long_folder() -> PathBuf {
    let mut p = PathBuf::from(if cfg!(windows) { "D:\\" } else { "/D" });
    for name in ["Photos", "Shoots", "2026-10-24 Harbour at dawn and the long walk", "Selects for the printed book, second pass"] {
        p.push(name);
    }
    p
}

/// A window in legacy blur with the Library open over a folder that has no photo of its own but has photos in its
/// folders (the photo view's list is empty; the Library shows 40 photos and its counter), the title bar's one-line words
/// published as the landing publishes a folder's own path (`support::publish_folder_words`).
fn library_over_folders() -> ui::MainWindow {
    let app = legacy_app();
    app.set_library_view(true);
    app.set_count_all(0);
    app.set_empty_state(true);
    title_row::set_crumbs(&app, &[]);
    crate::support::publish_folder_words(&app, &long_folder());
    hover(&app, 100.0, 300.0);
    app
}

/// (c) A FOLDER'S OWN LONG PATH (no photo's name) IN LEGACY BLUR, published the way the landing publishes it, the
/// Library open over that folder: from 1800 down to 900 px in 4 px steps, the words are the folder's path, and wherever
/// any number is in the bar the path is drawn whole in its piece: no number ever stands beside a cut folder path.
///
/// FALSIFIER: `publish_folder_words` leaving `path-dir` empty (the window cannot tell the folder's path from a
/// sentence): the numbers stand beside the cut path at the narrow widths, as before.
#[test]
fn no_number_stands_beside_a_cut_folder_path() {
    let app = library_over_folders();
    let words = app.get_path_text().to_string();
    let mut with_nums = 0;
    for w in (900..=1800u32).rev().step_by(4) {
        at(&app, w);
        assert_eq!(line_words(&app), words, "{w} px: the folder's path");
        let n = nums(&app);
        if n.is_empty() {
            continue;
        }
        with_nums += 1;
        let t = line_box(&app);
        assert!(line_width(&app, &words) <= t.2 + 0.5, "{w} px: {} numbers beside the folder's path cut to {t:?} ({} px)", n.len(), line_width(&app, &words));
    }
    println!("a folder's own path: numbers in the bar at {with_nums} of the widths");
}

/// PIN: with a folder's own long path (published as the landing publishes it, the Library open over it, legacy blur), at
/// a wide window (1800 px) the three numbers are in the bar.
#[test]
fn with_a_folder_s_own_long_path_the_numbers_are_in_the_bar_at_a_wide_window() {
    let app = library_over_folders();
    at(&app, 1800);
    assert_eq!(nums(&app).len(), 3, "the three numbers at 1800 px beside {:?}", line_words(&app));
}

/// PIN: A SCAN'S SENTENCE KEEPS TODAY'S BEHAVIOUR. While a folder is scanned the title's words are a sentence
/// ("Scanning …", `folder_opening`: the sentence in `path-text`, `path-mid` and `path-dir` empty) and the folder still on
/// screen keeps its numbers: at the owner's smallest window (960 px) in legacy blur the three numbers are in the bar
/// beside the sentence, which is cut by its piece as before.
#[test]
fn a_scan_s_sentence_keeps_the_numbers_at_a_narrow_window_as_before() {
    let app = legacy_app();
    at(&app, 960);
    let folder = crate::support::hud_dir(&long_folder());
    app.set_path_text(format!("Scanning {folder}…").into());
    app.set_path_mid("".into());
    app.set_path_dir("".into());
    hover(&app, 100.0, 300.0);
    assert_eq!(nums(&app).len(), 3, "the three numbers beside the scan's sentence at 960 px");
    assert_eq!(line_words(&app), format!("Scanning {folder}…"), "the sentence");
}

/// With a deep path in the photo view, narrow and widen the window in 1 px steps.
/// The picks and rejects must return at the same width they left in both looks.
#[test]
fn the_picks_and_rejects_leave_and_come_back_at_the_same_widths() {
    let both = |app: &ui::MainWindow, show: &dyn Fn(&ui::MainWindow)| -> (u32, u32) {
        let picks = |app: &ui::MainWindow, w: u32| -> bool {
            at(app, w);
            show(app);
            nums(app).len() == 3
        };
        let leave = (1000..=1300u32).rev().take_while(|&w| picks(app, w)).last().expect("shown at 1300 px");
        let back = (1000..=1300u32).find(|&w| picks(app, w)).expect("shown again");
        (leave, back)
    };
    let row_app = glass_app(1);
    let (row_leave, row_back) = both(&row_app, &|app| row(app, &deep(), None));
    let line_app = legacy_app();
    let (line_leave, line_back) = both(&line_app, &|app| one_line(app, DEEP_DIR, "IMG_1017.JPG"));
    println!("picks and rejects: the row shown from {row_leave} (back at {row_back}), the one-line path from {line_leave} (back at {line_back})");
    assert_eq!(row_back, row_leave, "the row: back at the width they left");
    assert_eq!(line_back, line_leave, "the one-line path: back at the width they left");
    assert_eq!(row_leave, ROW_PICKS_FROM, "the row: the narrowest window with the picks and the rejects");
    // The one-line path is made from `DEEP_DIR`, which is in the platform's own form (backslashes from "D:\" on
    // Windows, slashes from "/D" on every other target), so its recorded width is Windows' alone. The row of folders
    // is given the same crumb texts on every system (`deep`).
    if cfg!(windows) {
        assert_eq!(line_leave, LINE_PICKS_FROM, "the one-line path: the narrowest window with the picks and the rejects");
    }
}

/// Narrowest windows with the picks and rejects at 100 % with Inter, for the deep path, both recorded on Windows: the
/// row of folders (way A; compared on every system) and legacy blur's one-line path (the Windows form of the path;
/// compared on Windows only).
const ROW_PICKS_FROM: u32 = 1130;
const LINE_PICKS_FROM: u32 = 1152;

// WITH NO NUMBER LEFT, THE PHOTO'S NAME STAYS WHOLE AND THE OPEN FOLDER STAYS IN THE "…" (the owner, 6 December 2026,
// message 876: "B", to the question whether, with no number left in a narrow title bar, the photo's name should stay
// whole there too: "the same rule as beside the counter").

/// The picture's long-folder path (generated names): "D: › Photos › Shoots › 2026-05-12 Coast walk › IMG_1017.JPG", the
/// open folder's name longer than the photo's.
fn coast_long() -> Vec<Crumb> {
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    let dir = r"D:\Photos\Shoots\2026-05-12 Coast walk";
    vec![
        c("D:", "D:\\", false),
        c("Photos", r"D:\Photos", false),
        c("Shoots", r"D:\Photos\Shoots", false),
        c("2026-05-12 Coast walk", dir, false),
        c("IMG_1017.JPG", &format!(r"{dir}\IMG_1017.JPG"), true),
    ]
}

/// What `title_row::decide` decides from, measured as it measures them, for the published names (`tb-crumbs`) and the
/// active folder `active`: each name's width (the active one at the SemiBold it is drawn in; the file's name the widest
/// of its words and its two patterns), each name's least (its first letter and the "…"), the file's place, the row's
/// gaps and the "…"'s width.
struct Inputs {
    widths: Vec<f32>,
    least: Vec<f32>,
    active: Option<usize>,
    file: Option<usize>,
    gaps: title_row::Gaps,
    ell: f32,
    names: Vec<String>,
}

fn inputs(app: &ui::MainWindow, active: Option<usize>) -> Inputs {
    let published: Vec<ui::TbCrumb> = app.get_tb_crumbs().iter().collect();
    let bold = app.global::<ui::TbRow>().get_active_weight();
    let ell = title_row::measure(app, "…");
    let weight = |i: usize| if Some(i) == active { bold } else { 0 };
    let widths = published
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let own = title_row::measure_at(app, &c.text, weight(i));
            if c.file { own.max(title_row::measure(app, &c.ta)).max(title_row::measure(app, &c.tb)) } else { own }
        })
        .collect();
    let least = published
        .iter()
        .enumerate()
        .map(|(i, c)| title_row::measure_at(app, &c.text.chars().next().map(String::from).unwrap_or_default(), weight(i)) + ell)
        .collect();
    Inputs {
        widths,
        least,
        active,
        file: published.iter().position(|c| c.file),
        gaps: title_row::gaps(app),
        ell,
        names: published.iter().map(|c| c.text.to_string()).collect(),
    }
}

/// The row's shortest form that shows its last name: the "…" and that name (the name alone with nothing above it).
fn shortest_row(n: usize) -> Vec<title_row::Item> {
    if n > 1 { vec![title_row::Item::Ell, title_row::Item::Name(n - 1)] } else { vec![title_row::Item::Name(0)] }
}

/// A row as (kind, words, room) per item, the file's name not cut at its pattern's room (as `decide` writes it).
type RowWords = Vec<(i32, String, f32)>;

fn words_of(inp: &Inputs, row: &[title_row::Item], room: &[f32]) -> RowWords {
    row.iter()
        .zip(room)
        .map(|(it, r)| match *it {
            title_row::Item::Ell => (1, "…".to_string(), 0.0),
            title_row::Item::Name(i) => (0, inp.names[i].clone(), if *r == 0.0 && Some(i) == inp.file { inp.widths[i] } else { *r }),
        })
        .collect()
}

fn shown_words(app: &ui::MainWindow) -> RowWords {
    app.get_tb_row().iter().map(|i| (i.kind, i.text.to_string(), i.room)).collect()
}

fn same_words(a: &RowWords, b: &RowWords) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.0 == y.0 && x.1 == y.1 && (x.2 - y.2).abs() < 0.01)
}

/// The row `title_row::narrowest` gives today when it is handed ONLY the shortest row, in the room `room`, with its
/// rooms from `title_row::caps`.
fn narrowest_of_shortest(inp: &Inputs, room: f32) -> RowWords {
    let row = title_row::narrowest(shortest_row(inp.widths.len()), &inp.widths, &inp.least, inp.active, inp.file, inp.gaps, inp.ell, room);
    let caps = title_row::caps(&row, &inp.widths, inp.file, inp.gaps, inp.ell, room);
    words_of(inp, &row, &caps)
}

/// The width the shortest row needs, with its 4 px to spare.
fn shortest_need(inp: &Inputs) -> f32 {
    title_row::width_of(&shortest_row(inp.widths.len()), &inp.widths, inp.file, inp.gaps, inp.ell) + title_row::SLACK
}

/// The room the row was decided for: beside the counter alone, or with no number the free room (as `decide` floors it).
fn row_room(app: &ui::MainWindow, numbers: usize) -> f32 {
    let tb = app.global::<ui::TbRow>();
    if numbers == 1 { tb.get_avail_pos() } else { tb.get_avail_free().max(title_row::MIN_PIECE) }
}

/// (h) WITH NO NUMBER LEFT THE PHOTO'S NAME HAS ITS WHOLE ROOM. The picture's path (the deep one) and the long-folder
/// path, ways A and B: the window narrowed in 1 px steps from 1130 px to the first width with no number after the
/// counter was alone; there, the photo's name (the row's last item) has its whole room (its pattern's).
///
/// FALSIFIER (title_row.rs `decide`): the free room's row by `narrowest` and `caps` over every name: the open folder
/// comes back beside the photo's name and both share the room, the photo's name cut.
#[test]
fn with_no_number_left_the_photo_s_name_keeps_its_whole_room() {
    for (what, list) in [("the deep path", deep()), ("the long-folder path", coast_long())] {
        for way in [1, 2] {
            let app = glass_app(way);
            let mut counter_seen = false;
            let mut first_none = None;
            for w in (600..=1130u32).rev() {
                at(&app, w);
                row(&app, &list, None);
                let n = nums(&app).len();
                counter_seen |= n == 1;
                if counter_seen && n == 0 {
                    first_none = Some(w);
                    break;
                }
            }
            let w = first_none.unwrap_or_else(|| panic!("{what}, way {way}: the counter never left between 1130 and 600 px"));
            let inp = inputs(&app, Some(list.len() - 2));
            let file_w = inp.widths[list.len() - 1];
            let last = app.get_tb_row().iter().last().expect("the row");
            assert!(
                last.file && last.room >= file_w - 0.01,
                "{what}, way {way}, {w} px (the first width with no number): the photo's name given {} of its {file_w} px ({:?})",
                last.room,
                shown_words(&app)
            );
        }
    }
}

/// (i) AS THE WINDOW NARROWS PAST THE COUNTER NO NAME COMES BACK (the owner's "B"). The picture's path and the
/// long-folder path, ways A and B, the window swept in 1 px steps from 1300 px (all three numbers) down to 560 px (the
/// rig's narrowest window) and up again: the same row at the same width both ways. From the width at which the picks and the rejects have left (where
/// the row's room grows, so names may come back: that is as before) down:
/// - the names the row shows never grow as the window narrows (a name gone into the "…" never returns), and with no
///   number left the open folder is in the "…";
/// - the photo's name is whole at every width at which the shortest form ("…" and the photo's name) fits the room the
///   row has (beside the counter, or the free room); with no number left the row there is EXACTLY the shortest form,
///   the "…" included (the "…" is how a person reaches the folders above);
/// - below that the row is what `narrowest` gives for the shortest row alone.
///
/// FALSIFIER (title_row.rs `decide`): the free room's row by `narrowest` over `items` of every name: after the counter
/// leaves the open folder comes back, cut, beside a cut photo's name.
#[test]
fn as_the_window_narrows_past_the_counter_no_name_comes_back() {
    for (what, list) in [("the deep path", deep()), ("the long-folder path", coast_long())] {
        for way in [1, 2] {
            let app = glass_app(way);
            let mut down: std::collections::BTreeMap<u32, RowWords> = Default::default();
            let mut prev: Option<(u32, Vec<String>)> = None;
            let mut picks_gone = false;
            let mut checked = 0;
            for w in (560..=1300u32).rev() {
                at(&app, w);
                row(&app, &list, None);
                let n = nums(&app).len();
                let shown = shown_words(&app);
                down.insert(w, shown.clone());
                if w == 1300 {
                    assert_eq!(n, 3, "{what}, way {way}: the three numbers at 1300 px");
                }
                picks_gone |= n < 3;
                if !picks_gone {
                    continue;
                }
                checked += 1;
                let names: Vec<String> = shown.iter().filter(|s| s.0 == 0).map(|s| s.1.clone()).collect();
                if let Some((pw, pn)) = &prev {
                    assert!(names.iter().all(|x| pn.contains(x)), "{what}, way {way}: at {w} px the row {names:?} shows a name that was not there at {pw} px ({pn:?})");
                }
                prev = Some((w, names));
                let inp = inputs(&app, Some(list.len() - 2));
                if n == 0 {
                    assert!(app.get_tb_row().iter().all(|i| !i.active), "{what}, way {way}, {w} px: with no number the open folder is in the \"…\" ({shown:?})");
                }
                let room = row_room(&app, n);
                if shortest_need(&inp) <= room {
                    let last = shown.last().expect("the row");
                    let file_w = inp.widths[list.len() - 1];
                    assert!(last.1 == list[list.len() - 1].text && last.2 >= file_w - 0.01, "{what}, way {way}, {w} px ({n} numbers): the photo's name not whole ({shown:?}, {file_w} px)");
                    if n == 0 {
                        let short = shortest_row(inp.widths.len());
                        let want = words_of(&inp, &short, &vec![0.0; short.len()]);
                        assert!(same_words(&shown, &want), "{what}, way {way}, {w} px (no number): the row {shown:?}, not the shortest form {want:?}");
                    }
                } else {
                    let want = narrowest_of_shortest(&inp, room);
                    assert!(same_words(&shown, &want), "{what}, way {way}, {w} px ({n} numbers): the row {shown:?}, not narrowest's for the shortest row {want:?}");
                }
            }
            assert!(checked > 0, "{what}, way {way}: the picks and the rejects never left");
            for w in 560..=1300u32 {
                at(&app, w);
                row(&app, &list, None);
                let shown = shown_words(&app);
                assert!(same_words(&shown, &down[&w]), "{what}, way {way}, {w} px: widening shows {shown:?}, narrowing showed {:?}", down[&w]);
            }
        }
    }
}

/// (j) A ROW WITH NO COUNTER MOUNTED whose open folder is not its last name: the Library open on "2026-10-24 Harbour",
/// its row ending at a deeper folder ("100CANON"), with no counter's words (the counter cannot stand in the bar), ways A
/// and B, the window from 1300 px down to 600 px in 1 px steps. At every width at which the numbers' rule has given the
/// row the free room (`TbRow.nums-fit` false), while the shortest form fits that room: the last name whole; the names
/// `items` keeps where they fit; else the open folder cut to the room left, rounded as `beside_counter` rounds it, while
/// that is at least its least width, and in the "…" below. Narrower, the row is what `narrowest` gives for the shortest
/// row. The open folder is seen whole, cut and in the "…".
///
/// FALSIFIER (title_row.rs `decide`): the free room's row by `narrowest` and `caps` over every name: the two names share
/// the room and the last one is cut while the shortest form fits.
#[test]
fn a_row_with_no_counter_keeps_its_last_name_whole_and_the_open_folder_gives_way() {
    use title_row::Item::{Ell, Name};
    let top = PathBuf::from(if cfg!(windows) { "D:\\" } else { "/D" });
    let root = top.join("Photos").join("Shoots").join("2026-10-24 Harbour");
    let dir = root.join("EOS R5 II").join("100CANON");
    for way in [1, 2] {
        let app = glass_app(way);
        app.set_library_view(true);
        app.set_hud_pos("".into());
        hover(&app, 100.0, 300.0);
        let list = title_row::crumbs(&dir, None);
        let active = list.iter().position(|c| Path::new(&c.path) == root);
        let n = list.len();
        let (mut whole, mut cut, mut gone, mut below) = (0, 0, 0, 0);
        for w in (600..=1300u32).rev() {
            at(&app, w);
            row(&app, &list, Some(&root));
            let tb = app.global::<ui::TbRow>();
            if tb.get_nums_fit() {
                continue;
            }
            let inp = inputs(&app, active);
            let a = active.expect("the open folder in the row");
            assert_eq!(inp.names.len(), n, "{w} px: the Library's names");
            let free = tb.get_avail_free().max(title_row::MIN_PIECE);
            let shown = shown_words(&app);
            if shortest_need(&inp) > free {
                below += 1;
                let want = narrowest_of_shortest(&inp, free);
                assert!(same_words(&shown, &want), "way {way}, {w} px: the row {shown:?}, not narrowest's for the shortest row {want:?}");
                continue;
            }
            let last = shown.last().expect("the row");
            assert!(last.1 == inp.names[n - 1] && (last.2 == 0.0 || last.2 >= inp.widths[n - 1] - 0.01), "way {way}, {w} px: the last name not whole ({shown:?})");
            let kept = title_row::items(n, &inp.widths, inp.active, inp.file, inp.gaps, inp.ell, free);
            let total = title_row::width_of(&kept, &inp.widths, inp.file, inp.gaps, inp.ell);
            if total + title_row::SLACK <= free {
                whole += 1;
                let want = words_of(&inp, &kept, &vec![0.0; kept.len()]);
                assert!(same_words(&shown, &want), "way {way}, {w} px: the names that fit {want:?}, shown {shown:?}");
                continue;
            }
            let left = free - title_row::SLACK - (total - inp.widths[a]);
            if left >= inp.least[a] {
                cut += 1;
                let mut room = vec![0.0; kept.len()];
                room[kept.iter().position(|it| *it == Name(a)).expect("the open folder kept")] = left.floor().max(1.0);
                let want = words_of(&inp, &kept, &room);
                assert!(same_words(&shown, &want), "way {way}, {w} px: the open folder cut to the room left ({left} px): {want:?}, shown {shown:?}");
            } else {
                gone += 1;
                let want = words_of(&inp, &[Ell, Name(n - 1)], &[0.0, 0.0]);
                assert!(same_words(&shown, &want), "way {way}, {w} px: the open folder in the \"…\" ({left} px left, its least {}): {want:?}, shown {shown:?}", inp.least[a]);
            }
        }
        assert!(whole > 0 && cut > 0 && gone > 0 && below > 0, "way {way}: whole at {whole}, cut at {cut}, in the \"…\" at {gone}, below the shortest form at {below} widths");
        println!("way {way}: the open folder whole at {whole}, cut at {cut}, in the \"…\" at {gone} widths; below the shortest form at {below}");
    }
}
