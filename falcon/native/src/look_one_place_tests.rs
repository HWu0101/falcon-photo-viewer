//! The clean-up's step 1.1 (23 November 2026): THE LOOK IS CHOSEN IN ONE PLACE, `Theme.new-glass` (theme.slint), and
//! the components take it from there. Rig rows (Slint's testing backend, no window, no GPU), on the helpers of
//! `picks_a8_tests.rs` (this file is its child module). What a person SEES in each look, that a surface's inks follow
//! its own glass only, and that a switch of the look arrives whole in one drawn frame are proved on real frames by the
//! look lane (`platform-tests/stage_look_looks.rs`, `FALCON_LOOK_LOOKS`): the rig draws nothing and cannot read a
//! word's colour.

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use super::boot;
use crate::ui;

/// THE WINDOW'S `glass-on` AND `Theme.new-glass` ARE ONE VALUE. A write to either is read through the other at once,
/// with no change handler run in between (nothing here calls `flush`), and what `Theme` derives from the look (the
/// view icons' drawings, the menus' body distance) has the new value in that same evaluation. So one write from Rust
/// reaches every reader before the next picture, wherever in a frame the write comes.
///
/// FALSIFIER (run red): main_window.slint, `in-out property <bool> glass-on: false;` with
/// `changed glass-on => { Theme.new-glass = root.glass-on; }` in place of the two-way binding: "the new glass, read
/// through Theme at once".
#[test]
fn the_look_is_one_value_under_the_windows_name_and_themes() {
    let app = boot(1200.0, 800.0);
    let theme = app.global::<ui::Theme>();
    assert!(!app.get_glass_on() && !theme.get_new_glass(), "a new window is legacy blur's until Rust says otherwise");
    assert_eq!((theme.get_view_m3(), theme.get_menu_gap()), (false, 3.0), "legacy blur: the earlier view icons, 3 px in the menus");
    app.set_glass_on(true);
    assert!(theme.get_new_glass(), "the new glass, read through Theme at once");
    assert_eq!((theme.get_view_m3(), theme.get_menu_gap()), (true, 2.0), "the new glass: M3's view icons, 2 px in the menus, at once");
    theme.set_new_glass(false);
    assert!(!app.get_glass_on(), "legacy blur set on Theme, read through the window at once");
    assert_eq!((theme.get_view_m3(), theme.get_menu_gap()), (false, 3.0), "back to legacy blur at once");
}

/// The heights of every mounted element of a kind.
fn heights(app: &ui::MainWindow, kind: &str) -> Vec<f32> {
    E::find_by_element_type_name(app, kind).map(|e| e.size().height).filter(|h| *h > 0.0).collect()
}

/// A MENU'S ROWS TAKE THE LOOK WITH NOTHING PASSED AT THEIR USE, from a window's first values on. A window that is
/// given the new glass before anything else is run has the photo menu's rows at the new glass's heights (a row 26, a
/// separator 6, the name row 30: the heights the menus' own arithmetic counts on); switched to legacy blur they are 30,
/// 7 and 32 at once (no change handler run), and back.
///
/// FALSIFIER (run red): menu.slint, `MenuItem`: `in property <bool> tight: false;`: "the new glass: a row is 26".
#[test]
fn a_menus_rows_take_the_look_from_theme() {
    let app = boot(1200.0, 800.0);
    app.set_glass_on(true);
    crate::photo_menu::set_facts(&app, |m| m.header = "sample_0042.jpg".into());
    app.set_ctx_x(300.0);
    app.set_ctx_y(60.0);
    crate::photo_menu::show(&app, false);
    let all = |v: Vec<f32>, want: f32| !v.is_empty() && v.iter().all(|h| (h - want).abs() < 0.01);
    assert!(all(heights(&app, "MenuItem"), 26.0), "the new glass: a row is 26: {:?}", heights(&app, "MenuItem"));
    assert!(all(heights(&app, "MenuSep"), 6.0), "the new glass: a separator is 6: {:?}", heights(&app, "MenuSep"));
    assert!(all(heights(&app, "MenuHeader"), 30.0), "the new glass: the name row is 30: {:?}", heights(&app, "MenuHeader"));
    app.set_glass_on(false);
    assert!(all(heights(&app, "MenuItem"), 30.0), "legacy blur: a row is 30: {:?}", heights(&app, "MenuItem"));
    assert!(all(heights(&app, "MenuSep"), 7.0), "legacy blur: a separator is 7: {:?}", heights(&app, "MenuSep"));
    assert!(all(heights(&app, "MenuHeader"), 32.0), "legacy blur: the name row is 32: {:?}", heights(&app, "MenuHeader"));
    app.set_glass_on(true);
    assert!(all(heights(&app, "MenuItem"), 26.0), "and back: a row is 26: {:?}", heights(&app, "MenuItem"));
}

/// THE INKS ON A BIG PANEL'S OR A DIALOG'S GLASS ARE `Theme`'S FUNCTIONS OF THAT SURFACE'S FLAG (the owner's picks Q7-G
/// and K2b for the big panels and "A3; S1" for the dialogs, 16 November 2026). With the surface's glass drawn this
/// frame (`true`): the grey words straight on the surface are the text white (`#f7f7f7`), a block's descriptions
/// `#cccccc`, a control's well in a block dark glass 55, the list's soft end 56 px; without it (`false`): each token
/// itself, and 28 px. These are the rows that read the window's ink properties (`set-on-mute`, `cf-on-mute`, ...) in
/// `picks_b2_tests.rs` and `picks_a8_tests.rs` before those properties became these functions; that each HOST passes
/// its own flag and no other's is proved on the hosts' drawn frames (`stage_look_looks.rs`, part 2: the rig cannot
/// read a word's colour).
///
/// FALSIFIER (run red): theme.slint, `on-mute`: `glass ? root.text-mute : root.text-mute`: "on its glass".
#[test]
fn the_inks_on_a_surfaces_glass_are_themes_functions_of_its_flag() {
    let app = boot(1200.0, 800.0);
    let theme = app.global::<ui::Theme>();
    let (text, mute, dim, well, dark) = (theme.get_text(), theme.get_text_mute(), theme.get_text_dim(), theme.get_well(), theme.get_dark_glass());
    assert_eq!(
        (theme.invoke_on_mute(false), theme.invoke_on_dim(false), theme.invoke_in_mute(false), theme.invoke_well_on(false), theme.invoke_list_fade(false)),
        (mute, dim, mute, well, 28.0),
        "no glass: the tokens, and the 28 px fade"
    );
    assert_eq!(
        (theme.invoke_on_mute(true), theme.invoke_on_dim(true), theme.invoke_in_mute(true), theme.invoke_well_on(true), theme.invoke_list_fade(true)),
        (text, text, dim, dark, 56.0),
        "on its glass: the text white, a block's descriptions, dark glass 55, the 56 px fade"
    );
    assert_eq!(text.as_argb_encoded() & 0xffffff, 0xf7f7f7, "the text white is #f7f7f7");
    assert_eq!(dim.as_argb_encoded() & 0xffffff, 0xcccccc, "a block's descriptions #cccccc");
    // The look does not move them: an ink follows the drawn glass, not the choice of the new glass.
    app.set_glass_on(true);
    assert_eq!((theme.invoke_on_mute(false), theme.invoke_well_on(false)), (mute, well), "the new glass chosen, the surface's glass not drawn: the tokens");
}
