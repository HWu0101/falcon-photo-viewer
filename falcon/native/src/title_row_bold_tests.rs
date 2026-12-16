//! THE ACTIVE FOLDER'S NAME IS MEASURED AT THE WEIGHT IT IS DRAWN IN (24 November 2026; the owner: "for title bar I
//! prefer option A the bolder text"). The active name is drawn SemiBold (`TbRow.active-weight`, toolbar.slint
//! `TbRowItem`), so Rust measures it at that weight (`title_row::measure_at`) when it decides which names show
//! (`title_row::decide`): a long active name leaves room for its SemiBold self, and the row Rust decides is the row the
//! window draws, so nothing jumps or flashes when the active folder changes. A child module of `title_bar_ways_tests.rs`,
//! on its helpers.

use slint::{ComponentHandle, Model};

use super::{glass_app, items, piece3, row, set_band, R};
use crate::title_row::{self, Crumb, Item};
use crate::ui;

/// The drawn names of the row (the hidden measuring row's have no height), left to right.
fn drawn_names(app: &ui::MainWindow) -> Vec<R> {
    let mut t: Vec<R> = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "TbRowItem::txt")
        .map(|e| crate::test_rig::rect(&e))
        .filter(|r| r.3 > 0.0)
        .collect();
    t.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    t
}

/// A LONG ACTIVE NAME IS CUT AT ITS SEMIBOLD WIDTH: the active folder's name ("Harbour walk, dusk light", 24 characters,
/// within the limit) is drawn exactly as wide as Rust measures it at `TbRow.active-weight` (wider than at the regular
/// weight); and at a bar whose room lies between the whole row's width with the name regular and with it SemiBold, the
/// drive leaves and a "…" stands first (the row does not fit at the weight it is drawn in), the row inside its piece.
///
/// FALSIFIER: `measure_at(app, &c.text, 0)` for every name in `title_row::decide` (the active name measured regular):
/// the row is decided whole at that bar and the drive stays.
#[test]
fn a_long_active_name_is_cut_at_its_semibold_width() {
    let active = "Harbour walk, dusk light";
    let file = "IMG_1017.JPG";
    let c = |t: &str, p: &str, f: bool| Crumb { text: t.into(), path: p.into(), file: f };
    let list = vec![
        c("D:", "D:\\", false),
        c("Pictures", "D:\\Pictures", false),
        c(active, &format!("D:\\Pictures\\{active}"), false),
        c(file, &format!("D:\\Pictures\\{active}\\{file}"), true),
    ];
    for way in [1, 2] {
        let app = glass_app(way);
        set_band(&app, 2400.0);
        row(&app, &list, None);
        let bold = app.global::<ui::TbRow>().get_active_weight();
        assert_eq!(bold, 600, "the active name is SemiBold");
        let shown: Vec<(i32, bool)> = app.get_tb_row().iter().map(|i| (i.kind, i.active)).collect();
        assert_eq!(shown, vec![(0, false), (0, false), (0, true), (0, false)], "way {way}: the whole row, the third name active");
        let (regular, semibold) = (title_row::measure(&app, active), title_row::measure_at(&app, active, bold));
        assert!(semibold > regular + 2.0, "way {way}: SemiBold is wider ({semibold} against {regular})");
        let t = drawn_names(&app);
        assert_eq!(t.len(), 4, "way {way}: four names drawn ({t:?})");
        assert!((t[2].2 - semibold).abs() < 1e-3, "way {way}: the active name is drawn {} px wide, Rust measured {semibold} px", t[2].2);
        // A room between the whole row's width with the active name regular and with it SemiBold.
        let (gaps, ell) = (title_row::gaps(&app), title_row::measure(&app, "…"));
        let file_w = [file.to_string(), title_row::template(file, '8'), title_row::template(file, '0')]
            .iter()
            .map(|s| title_row::measure(&app, s))
            .fold(0.0, f32::max);
        let whole = [Item::Name(0), Item::Name(1), Item::Name(2), Item::Name(3)];
        let at = |w: f32| {
            let widths = [title_row::measure(&app, "D:"), title_row::measure(&app, "Pictures"), w, file_w];
            title_row::width_of(&whole, &widths, Some(3), gaps, ell)
        };
        let target = (at(regular) + at(semibold)) / 2.0 + title_row::SLACK;
        let avail = app.global::<ui::TbRow>().get_avail();
        set_band(&app, 2400.0 - (avail - target));
        row(&app, &list, None);
        let got = app.global::<ui::TbRow>().get_avail();
        assert!((got - target).abs() < 0.5, "way {way}: the bar's room is {got}, aimed at {target}");
        let shown: Vec<(i32, bool)> = app.get_tb_row().iter().map(|i| (i.kind, i.active)).collect();
        assert_eq!(shown[0], (1, false), "way {way}: the drive leaves for the SemiBold name, a \"…\" first ({shown:?})");
        assert!(shown.contains(&(0, true)), "way {way}: the active folder stays ({shown:?})");
        let it = items(&app);
        let p = piece3(&app);
        let last = it.last().expect("an item");
        assert!(it[0].0 >= p.0 - 0.5 && last.0 + last.2 <= p.0 + p.2 + 0.5, "way {way}: the row stays inside its piece {p:?} ({it:?})");
    }
}
