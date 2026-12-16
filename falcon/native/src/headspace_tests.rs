//! HEADSPACE (28 November 2026): the spacing of the Library's headings, the owner's pick "C" (after "the titles in the
//! library view is now too tight on the left and maybe also in the bottom, so redo the spacing to adapt to the smaller
//! right-left spacing of library view" and "the problem is that the spacing above it is much bigger than left and
//! bottom"). In the real `MainWindow` (`test_rig`), over the made-up tree of `roll_groups_tests` (its helpers, this file
//! is its child module), at 100, 150 and 200 % and in both looks: a heading's name begins 16 px from the window's left
//! edge (the tiles 4 px in) and keeps 12 px under its 16 px box to its tiles, with 20 px above its line from the tiles
//! above; a folder's heading in an opened group begins 32 px in (16 further than its group's) and keeps 8 px above and
//! 8 px under its text. Each row names the edit that makes it fail.
use super::*;

/// The element boxes with this id that stand in heading row `row` (their top inside that heading's line).
fn in_row(app: &ui::MainWindow, id: &str, row: [f32; 4]) -> [f32; 4] {
    boxes(app, id).into_iter().find(|b| b[1] >= row[1] - 0.01 && b[1] < row[1] + row[3]).unwrap_or_else(|| panic!("a {id} in the heading at {row:?}"))
}
/// The window at `scale` (the size again after the scale: it is in app px at that scale), as `test_rig::boot_photo_scaled`
/// sets it, with no folder of its own.
fn boot_at(w: f32, h: f32, scale: f32) -> ui::MainWindow {
    let app = boot(w, h);
    app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    app.window().set_size(slint::LogicalSize::new(w, h));
    crate::sync_theme_device_scale(&app.global::<ui::Theme>(), scale);
    flush();
    app
}
fn near(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 0.01, "{what}: {a} against {b}");
}

/// Every standard heading: its name's box 16 px from the window's left edge, 16 high at its line's top, its line 28 high
/// and ending where its tiles begin (12 px under the name's box); the layout keeps 20 px from the tiles above to the
/// next line, as before. The detail's 8 px after the name and the line's right edge stay.
///
/// FALSIFIER (seen red): in roll_heading.slint give `nametext` `x: ... : 2px` (today's 6 px from the edge); or
/// `height: 24px` with roll_layout.rs `HEADING` 24 and `BETWEEN_SLICES` 44 (8 px under the name).
#[test]
fn headspace_a_headings_name_begins_16_px_in_with_12_px_under_and_20_above() {
    for glass in [false, true] {
        for scale in [1.0f32, 1.5, 2.0] {
            let app = boot_at(1600.0, 1000.0, scale);
            app.set_glass_on(glass);
            app.set_stage_under_on(glass);
            flush();
            let view = view_over(&app, &Tree::new(SHOOTS));
            library(&app, true);
            let snap = until(&app, &view, "R", R_PHOTOS, |s| s.order.slices.len() >= 2);
            let heads_now = heads(&app);
            assert!(heads_now.len() >= 2, "two headings in view: {heads_now:?}");
            for (row, h) in boxes(&app, "RollStage::head").into_iter().enumerate() {
                let n = in_row(&app, "RollHeading::nametext", h);
                near(n[0], 16.0, &format!("{glass} {scale}: heading {row}'s name from the window's left edge"));
                near(h[0], 4.0, "the line on the tiles' left edge");
                near(n[1], h[1], "the name at the line's top");
                near(n[3], 16.0, "the name's box: 16 high");
                near(h[3], 28.0, "the line: 28 high");
                near(h[1] + h[3] - (n[1] + n[3]), 12.0, "12 px under the name's box to the line's end");
            }
            for (i, slice) in snap.order.slices.iter().enumerate().take(2) {
                let r = snap.layout.heading_rect(i).unwrap();
                let first = snap.layout.tile_rect(slice.ranks.start).unwrap();
                assert_eq!((r.h, r.y + r.h), (28.0, first.y), "the layout's line: 28 high, ending where its tiles begin");
                if i > 0 {
                    let last = snap.layout.tile_rect(snap.order.slices[i - 1].ranks.end - 1).unwrap();
                    assert_eq!(r.y - (last.y + last.h), 20.0, "20 px from the tiles above to the line");
                }
            }
            library(&app, false);
        }
    }
}

/// A folder's heading in an opened group: its path's box 32 px from the window's left edge (16 px further than its
/// group's name), 15 high, 5 px down its 28 px line so that 8 px are left under it to its tiles; 8 px above it from the
/// tiles above (or from its group's name for the group's first folder).
///
/// FALSIFIER (seen red): in roll_heading.slint give `nametext` `y: root.part ? 1px` (8 px under the box become 12);
/// or `x: root.part ? 2px + Theme.space-4` (22 px from the edge); or in roll_layout.rs `PART_DROP` 1.0 (the text
/// keeps its 8 px under but stands 4 px lower than the layout's 8 px above).
#[test]
fn headspace_a_folders_heading_begins_32_px_in_with_8_px_above_and_under() {
    for glass in [false, true] {
        for scale in [1.0f32, 1.5, 2.0] {
            let app = boot_at(1600.0, 1400.0, scale);
            app.set_glass_on(glass);
            app.set_stage_under_on(glass);
            flush();
            let view = view_over(&app, &Tree::new(SHOOTS));
            library(&app, true);
            until(&app, &view, "R", R_PHOTOS, |s| s.order.slices.iter().any(|x| x.shape == Shape::Combined));
            // The group may stand expanded from the window before (the expanded groups last while Falcon runs).
            let snap = if heads(&app).iter().any(|h| h.0 == "Trip" && h.2) { show(&app, &view) } else { click_hint(&app, &view, "Trip", true) };
            let rows = heads(&app);
            let lines = boxes(&app, "RollStage::head");
            let group = rows.iter().position(|h| h.0 == "Trip").expect("the group's own heading");
            let group_name = in_row(&app, "RollHeading::nametext", lines[group]);
            let parts: Vec<usize> = rows.iter().enumerate().filter(|(_, h)| h.3).map(|(i, _)| i).collect();
            assert!(parts.len() >= 2, "folder headings in view: {rows:?}");
            for (k, &row) in parts.iter().enumerate() {
                let (h, n) = (lines[row], in_row(&app, "RollHeading::nametext", lines[row]));
                let d = in_row(&app, "RollHeading::detailtext", h);
                let what = format!("{glass} {scale}: folder heading {k}");
                near(n[0], 32.0, &format!("{what}: its path from the window's left edge"));
                near(n[0] - group_name[0], 16.0, &format!("{what}: 16 px further than its group's name"));
                near(n[3], 15.0, &format!("{what}: the path's box"));
                near(n[1] - h[1], 5.0, &format!("{what}: 5 px down its line"));
                near(d[1], n[1], &format!("{what}: the detail beside the path"));
                near(h[1] + h[3] - (n[1] + n[3]), 8.0, &format!("{what}: 8 px under its text"));
            }
            // Above each folder's text, in the layout: 8 px from the tiles above, or from its group's name (16 high).
            for (j, _) in snap.order.slices.iter().enumerate().filter(|(_, s)| matches!(s.shape, Shape::Folder { .. })) {
                let text = snap.layout.heading_rect(j).unwrap().y + 5.0;
                let prev = &snap.order.slices[j - 1];
                let above = if prev.ranks.is_empty() { snap.layout.heading_rect(j - 1).unwrap().y + 16.0 } else {
                    let last = snap.layout.tile_rect(prev.ranks.end - 1).unwrap();
                    last.y + last.h
                };
                assert!((text - above - 8.0).abs() < 1e-9, "{glass} {scale}: 8 px above folder heading {j}'s text: {}", text - above);
            }
            library(&app, false);
        }
    }
}

/// The first heading's name stands 6 px under the title bar's lower edge with the roll at its top, in both looks (the
/// owner, to "the first heading's text box 6 px under the title bar's lower edge": "q1 a"); a roll with no headings
/// (Years, a roll not cut into groups) keeps its first row 18 px under it, as before.
///
/// FALSIFIER (seen red): `roll_view::TOP_PAD` 18 (the first heading 18 px under the bar); or in roll_layout.rs
/// `Rows::top` 0 for every roll (the bare roll's first row 6 px under it).
#[test]
fn headspace_the_first_heading_stands_6_px_under_the_title_bar() {
    for glass in [false, true] {
        for scale in [1.0f32, 1.5] {
            let app = boot_at(1600.0, 1000.0, scale);
            app.set_glass_on(glass);
            app.set_stage_under_on(glass);
            flush();
            let view = view_over(&app, &Tree::new(SHOOTS));
            library(&app, true);
            until(&app, &view, "R", R_PHOTOS, |_| true);
            assert_eq!(view.borrow().pos(&app), 0.0, "the roll at its top");
            let bar = app.get_titlebar_h();
            let first = boxes(&app, "RollStage::head")[0];
            let n = in_row(&app, "RollHeading::nametext", first);
            near(n[1] - bar, 6.0, &format!("{glass} {scale}: the first heading's name under the title bar's lower edge"));
            library(&app, false);
        }
    }
    use crate::roll_layout::{CellSize, FixedCells, RollLayout, YearCards};
    assert_eq!(TOP_PAD + FixedCells::ungrouped(1600.0, CellSize::MEDIUM, 40).tile_rect(0).unwrap().y, 18.0, "a roll with no headings: its first row");
    assert_eq!(TOP_PAD + YearCards::new(1600.0, 3).tile_rect(0).unwrap().y, 18.0, "Years: its first row");
}

/// The floating heading's name begins 16 px from the window's left edge, where the headings' names begin: its box 2 px
/// right of the tiles' left edge, its name 10 px inside it (the owner, to "move the box 2 px right": "q2 a"); the box
/// ends no further than the tiles' right edge.
///
/// FALSIFIER (seen red): in roll_headings.rs `FLOAT_INSET` 0.0 (the name at 14 px).
#[test]
fn headspace_the_floating_headings_name_begins_16_px_in() {
    for scale in [1.0f32, 1.5, 2.0] {
        let app = boot_at(1200.0, 900.0, scale);
        let view = view_over(&app, &Tree::new(SHOOTS));
        library(&app, true);
        let snap = until(&app, &view, "R", R_PHOTOS, |_| true);
        let y = snap.layout.heading_rect(0).unwrap().y + 28.0 + 60.0;
        let total = TOP_PAD + snap.layout.height() + END_PAD;
        app.invoke_roll_seek(((y + TOP_PAD) / (total - f64::from(app.get_roll_view_h()))) as f32);
        show(&app, &view);
        assert!(app.get_roll_float_on(), "{scale}: the label shows");
        flush();
        let b = boxes(&app, "RollStage::floathead")[0];
        let n = boxes(&app, "FloatHeading::floatname")[0];
        near(b[0], 6.0, &format!("{scale}: the box 2 px right of the tiles' left edge"));
        near(n[0], 16.0, &format!("{scale}: the name from the window's left edge"));
        let f = app.get_roll_float();
        let right = snap.layout.heading_rect(0).unwrap();
        assert_eq!(f.x + f.w, ((right.x + right.w) * f64::from(scale)).round() as i32, "{scale}: the box's room ends at the tiles' right edge");
        library(&app, false);
    }
}
