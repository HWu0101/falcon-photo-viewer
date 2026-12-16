//! A7 batch 2 (16 November 2026): the big panels' glass (Q7-G), their blocks (K2b) and the controls inside the blocks
//! (`memory_archive/rounds/2026-11-15_library_build/BRIEF-A7-batch2.md`, items 2 to 4, and the architect's rulings A
//! and B). Rig and source tests (Slint's testing backend, no window, no GPU). The glass and the blocks' pixels are
//! proven against the sketch's scripts in `falcon-gpu/tests/panel_glass.rs`; a block's glass and its words in the same
//! frame while the list scrolls in `platform-tests/stage_look_panel.rs`.

use i_slint_backend_testing::ElementHandle as E;
use slint::{ComponentHandle, Model};

use crate::test_rig::{boot_big_glass as boot, flush};
use crate::ui;

// ITEM 2 (Q7-G), the big panels' words on their glass: the inks are `Theme`'s functions of each panel's own flag since
// the clean-up's step 1.1; their row is `the_inks_on_a_surfaces_glass_are_themes_functions_of_its_flag`
// (`look_one_place_tests.rs`), and each panel's own flag is proved on its drawn frames (`stage_look_looks.rs`).

/// ITEM 3 (K2b): EVERY BLOCK OF SETTINGS PUSHES ITS RECTANGLE, AND ON THE GLASS GIVES UP ITS FILL. With Settings open
/// each of its cards (`SettingsGroup`), each lone toggle that is its own card and each row of the copy list has its
/// slot in `BigGlass.blocks` filled with exactly the rectangle the window lays it out at, and after a scroll of the
/// list with the rectangle it moved to; the list's view is pushed too. A block that unmounts (Advanced shut) leaves
/// its slot empty. On the glass a block's fill is transparent while its panel's glass is drawn (`BigGlass.on`), the
/// block colour otherwise; the notifications' rows and the Review panel's card likewise (the rig cannot read fills:
/// not checked here).
///
/// FALSIFIER (run): drop `changed blk-geo => { BigGlass.push(root.blk, root.blk-geo); }` from `SettingsGroup`: "a card
/// at (23.0, 136.0, 320.0, 89.0) has its slot" (its rectangle stays the one it had when it was made).
#[test]
fn every_block_pushes_its_rectangle_and_gives_up_its_fill_on_the_glass() {
    let app = boot(1200.0, 900.0);
    let copy: Vec<ui::CopyPrefRow> = (0..3).map(|i| ui::CopyPrefRow { label: format!("Option {i}").into(), enabled: true, ..Default::default() }).collect();
    app.set_copy_pref_model(slint::ModelRc::new(slint::VecModel::from(copy)));
    app.set_settings_open(true);
    flush();
    let bg = app.global::<ui::BigGlass>();
    let slots = || -> Vec<(f32, f32, f32, f32)> {
        let m = bg.get_blocks();
        (0..64).filter_map(|i| m.row_data(i)).filter(|g| g.w > 0.0).map(|g| (g.x, g.y, g.w, g.h)).collect()
    };
    let groups: Vec<(f32, f32, f32, f32)> = E::find_by_element_type_name(&app, "SettingsGroup")
        .map(|e| {
            let (p, s) = (e.absolute_position(), e.size());
            (p.x, p.y, s.width, s.height)
        })
        .collect();
    // The panel's elements are made when first read (Slint makes an `if`'s contents lazily); their pushes run with the
    // window's next change handlers (`update_timers_and_animations`, before the next frame).
    flush();
    let pushed = slots();
    assert!(pushed.len() >= 25, "Settings' blocks pushed their slots ({})", pushed.len());
    for g in &groups {
        assert!(pushed.iter().any(|p| (p.0 - g.0).abs() < 1e-3 && (p.1 - g.1).abs() < 1e-3 && (p.2 - g.2).abs() < 1e-3 && (p.3 - g.3).abs() < 1e-3), "a card at {g:?} has its slot ({} pushed: {:?})", pushed.len(), &pushed[..pushed.len().min(8)]);
    }
    // The fix of the lone rows' blocks (the owner's second test build): every switch row that is not inside a card is a
    // block of its own (a lone row), and every row of the copy list: each has its slot at exactly its rectangle.
    let inside = |r: &(f32, f32, f32, f32)| groups.iter().any(|g| r.0 >= g.0 - 1e-3 && r.1 >= g.1 - 1e-3 && r.0 + r.2 <= g.0 + g.2 + 1e-3 && r.1 + r.3 <= g.1 + g.3 + 1e-3);
    let lone: Vec<(f32, f32, f32, f32)> = E::find_by_element_type_name(&app, "ToggleRow")
        .chain(E::find_by_element_type_name(&app, "RankRow"))
        .map(|e| {
            let (p, s) = (e.absolute_position(), e.size());
            (p.x, p.y, s.width, s.height)
        })
        .filter(|r| !inside(r))
        .collect();
    flush();
    let pushed = slots();
    assert!(lone.len() >= 3, "lone rows found ({})", lone.len());
    for g in &lone {
        assert!(pushed.iter().any(|p| (p.0 - g.0).abs() < 1e-3 && (p.1 - g.1).abs() < 1e-3 && (p.2 - g.2).abs() < 1e-3 && (p.3 - g.3).abs() < 1e-3), "a lone row at {g:?} has its slot");
    }
    let view = bg.get_set_view();
    let flick = E::find_by_element_id(&app, "MainWindow::setflick").next().expect("the list");
    assert!((view.y - flick.absolute_position().y).abs() < 1e-3 && (view.h - flick.size().height).abs() < 1e-3, "the list's view: {view:?}");
    // A scroll of 200 px: every card's slot moves with it.
    let before = slots();
    let vy = app.global::<ui::BigGlass>().get_gen();
    app.window().dispatch_event(slint::platform::WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(view.x + 100.0, view.y + 200.0),
        delta_x: 0.0,
        delta_y: -200.0,
    });
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
    flush();
    let after = slots();
    assert!(bg.get_gen() > vy, "the pushes counted");
    let moved = before.iter().zip(&after).filter(|(a, b)| (a.1 - b.1 - 200.0).abs() < 1.0 || (b.1 - a.1 + 200.0).abs() < 1.0).count();
    assert!(moved >= before.len() / 2, "moved with the list ({moved} of {})", before.len());
    // The copy list's rows: slots 6 on.
    let rows = app.get_copy_pref_model().row_count();
    let m = bg.get_blocks();
    assert!(rows >= 1 && (6..6 + rows).all(|i| m.row_data(i).is_some_and(|g| g.w > 0.0)), "the copy list's {rows} rows have their slots");
    // A block that goes: Advanced shut leaves its three slots empty.
    app.set_dev_advanced_open(true);
    flush();
    let _ = E::find_by_element_type_name(&app, "SettingsGroup").count(); // made when first read
    flush();
    assert!((37..40).any(|i| m.row_data(i).is_some_and(|g| g.w > 0.0)), "Advanced open: its blocks pushed");
    app.set_dev_advanced_open(false);
    flush();
    assert!((37..40).all(|i| m.row_data(i).is_some_and(|g| g.w == 0.0)), "Advanced shut: its slots empty");
}
