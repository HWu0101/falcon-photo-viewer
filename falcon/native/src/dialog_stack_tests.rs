//! THE DIALOG STACK'S ROWS (the clean-up's step 1.4 (e), 23 November 2026; brief
//! `memory_archive/rounds/2026-11-15_library_build/BRIEF-CL-1.4e-the-one-dialog-stack.md`), on the real window under the
//! test rig: the window's ONE list of modal layers (`layer-open`, `main_window.slint`) read through the ONE table of
//! `dialog_stack.rs` (`layers`): the facts against the truth table the window's lists said before they read the stack,
//! every list against the facts and its other terms, the facts in the pass that opens a dialog, and what Escape and
//! Enter do with any one or two layers open, in the photo view and in the Library, against the record taken before the
//! Escape ladder and the Enter arms became the stack's two functions.

use std::cell::RefCell;
use std::rc::Rc;

use slint::platform::Key;
use slint::ComponentHandle;

use crate::dialog_stack::LAYERS;
use crate::confirm_dialog::ConfirmKind;
use crate::test_rig::{ask_confirm, bare, flush, folder, key, window};
use crate::ui;
use ui::ModalLayerKey as K;

/// Every layer, in the stack's order (the enum's).
fn keys() -> Vec<K> {
    LAYERS.iter().map(|l| l.key).collect()
}

/// The layer's name as `ModalLayerKey` spells it in structs.slint.
fn name(k: K) -> &'static str {
    match k {
        K::About => "about",
        K::Language => "language",
        K::Ddel => "ddel",
        K::Pdel => "pdel",
        K::Font => "font",
        K::Upd => "upd",
        K::Asc => "asc",
        K::Wel => "wel",
        K::WmLarge => "wm-large",
        K::ExpEditor => "exp-editor",
        K::Exp => "exp",
        K::Rot => "rot",
        K::Cf => "cf",
    }
}

/// Opens one layer by the window's own flag (the confirmation in kind 2, Move rejects; the export sheet's editor is the
/// sheet in its mode 1).
fn open_one(app: &ui::MainWindow, k: K) {
    match k {
        K::About => app.set_about_open(true),
        K::Language => app.set_language_menu_open(true),
        K::Ddel => app.set_display_del_confirm(true),
        K::Pdel => app.set_wm_del_confirm(0),
        K::Font => app.set_wm_font_open(true),
        K::Upd => app.set_update_prompt_open(true),
        K::Asc => app.set_assoc_prompt_open(true),
        K::Wel => app.set_welcome_open(true),
        K::WmLarge => app.set_wm_large(true),
        K::ExpEditor => {
            app.set_export_open(true);
            app.set_export_mode(1);
        }
        K::Exp => app.set_export_open(true),
        K::Rot => app.set_rot_reminder_open(true),
        K::Cf => ask_confirm(app, ConfirmKind::MoveRejects),
    }
}

/// The layers in `open` open, every other one closed.
fn set_layers(app: &ui::MainWindow, open: &[K]) {
    app.set_about_open(false);
    app.set_language_menu_open(false);
    app.set_display_del_confirm(false);
    app.set_wm_del_confirm(-1);
    app.set_wm_font_open(false);
    app.set_update_prompt_open(false);
    app.set_assoc_prompt_open(false);
    app.set_welcome_open(false);
    app.set_wm_large(false);
    app.set_export_open(false);
    app.set_export_mode(0);
    app.set_rot_reminder_open(false);
    app.set_confirm_kind(0);
    for &k in open {
        open_one(app, k);
    }
}

/// None, every layer alone, and every pair.
fn open_sets() -> Vec<Vec<K>> {
    let ks = keys();
    let mut sets = vec![vec![]];
    sets.extend(ks.iter().map(|&k| vec![k]));
    for (i, &a) in ks.iter().enumerate() {
        sets.extend(ks[i + 1..].iter().map(|&b| vec![a, b]));
    }
    sets
}

fn set_name(open: &[K]) -> String {
    if open.is_empty() {
        return "none".into();
    }
    open.iter().map(|&k| name(k)).collect::<Vec<_>>().join("+")
}

/// The other terms the lists read, each off or on.
#[derive(Clone, Copy, Debug)]
struct Cond {
    immersive: bool,
    settings: bool,
    loading: bool,
    boundary: bool,
    mac: bool,
    glass: bool,
}

fn conds() -> impl Iterator<Item = Cond> {
    (0..64u8).map(|b| Cond {
        immersive: b & 1 != 0,
        settings: b & 2 != 0,
        loading: b & 4 != 0,
        boundary: b & 8 != 0,
        mac: b & 16 != 0,
        glass: b & 32 != 0,
    })
}

fn set_cond(app: &ui::MainWindow, c: Cond) {
    app.set_immersive(c.immersive);
    app.set_settings_open(c.settings);
    app.set_loading_open(c.loading);
    // `opening-boundary-wait`: a photo opening at a batch's edge.
    app.set_opening_photo(c.boundary);
    app.set_opening_wait_dir(i32::from(c.boundary));
    app.set_native_window_controls(c.mac);
    // `dlg-d`: the new glass with the big panels' glass under the pointer (Windows).
    app.set_glass_on(c.glass);
    app.set_glass_under(if c.glass { 2 } else { 0 });
}

fn key_event(k: Key) -> i_slint_core::items::KeyEvent {
    let mut e = i_slint_core::items::KeyEvent::default();
    e.text = k.into();
    e
}

/// What every list says: `dlg-dims`, `real-dialog-open`, `modal-blocking`, `dialog-open`, `modal-open-base`,
/// `modal-open`, `modal-open-fs`, `toast-blocked`, `inspection-blocked`, `browse-blocked`, and `library-key-stays` for
/// Enter and for Escape.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lists {
    dlg_dims: i32,
    real: bool,
    blocking: bool,
    dialog_open: bool,
    modal_base: bool,
    modal: bool,
    modal_fs: bool,
    toast: bool,
    inspection: bool,
    browse: bool,
    enter_stays: bool,
    escape_stays: bool,
}

/// The lists as the window computes them.
fn lists(app: &ui::MainWindow) -> Lists {
    Lists {
        dlg_dims: app.get_dlg_dims(),
        real: app.get_real_dialog_open(),
        blocking: app.get_modal_blocking(),
        dialog_open: app.get_dialog_open(),
        modal_base: app.get_modal_open_base(),
        modal: app.get_modal_open(),
        modal_fs: app.get_modal_open_fs(),
        toast: app.get_toast_blocked(),
        inspection: app.get_inspection_blocked(),
        browse: app.get_browse_blocked(),
        enter_stays: app.invoke_library_key_stays(key_event(Key::Return)),
        escape_stays: app.invoke_library_key_stays(key_event(Key::Escape)),
    }
}

/// The lists computed from the stack's facts (`layers`) and each list's OTHER terms, as the window spells them.
fn from_facts(app: &ui::MainWindow) -> Lists {
    let l = app.get_layers();
    let dialog_open = app.get_settings_open() || app.get_loading_open() || l.real;
    let modal_base = app.get_opening_boundary_wait() || dialog_open;
    Lists {
        dlg_dims: if !app.get_dlg_d() || app.get_immersive() { 0 } else { l.dims },
        real: l.real,
        blocking: l.blocking,
        dialog_open,
        modal_base,
        modal: modal_base || l.modal_not_dialog,
        modal_fs: dialog_open
            || (!app.get_native_window_controls() && l.modal_not_dialog)
            || (!app.get_photo_ready() && app.get_opening_photo()),
        toast: l.blocking || l.modal_not_dialog || app.get_toast_hovered(),
        inspection: dialog_open || l.modal_not_dialog,
        browse: l.real || l.modal_not_dialog,
        enter_stays: l.enter_stays,
        escape_stays: true,
    }
}

/// EVERY LIST READS THE STACK AND KEEPS ITS OTHER TERMS: for no layer, every layer alone and every pair, each with every
/// other term the lists read off and on (immersive, Settings, the speed panel, the wait at a batch's edge, the Mac's own
/// window controls, the dialogs' glass), each list equals the list computed from the stack's facts and those terms. (At
/// the commit that added the stack beside the old lists, this row proved the table against them in all 5888 states.)
/// The window's truth table (each layer alone, the dialogs' glass on, the other terms off) is printed (`TRUTH|`).
/// FALSIFIER: drop `!root.native-window-controls &&` from `modal-open-fs` (main_window.slint).
#[test]
fn every_list_equals_the_stack_s_facts_for_every_layer_and_pair() {
    let app = window(1200.0, 800.0);
    let mut bad = vec![];
    let mut n = 0;
    for open in open_sets() {
        for c in conds() {
            set_layers(&app, &open);
            set_cond(&app, c);
            let (have, want) = (lists(&app), from_facts(&app));
            n += 1;
            if have != want {
                bad.push(format!("{} {c:?}:\n  the window {have:?}\n  the facts  {want:?}", set_name(&open)));
            }
        }
    }
    println!("TRUTH| layer | dlg-dims | real-dialog-open | modal-blocking | dialog-open | modal-open | modal-open-fs (Windows) | modal-open-fs (Mac) | toast-blocked | browse-blocked | inspection-blocked | Enter stays | top | enter-top |");
    for open in std::iter::once(vec![]).chain(keys().into_iter().map(|k| vec![k])) {
        let row = |mac: bool| {
            set_layers(&app, &open);
            set_cond(&app, Cond { immersive: false, settings: false, loading: false, boundary: false, mac, glass: true });
            (lists(&app), app.get_layers())
        };
        let ((w, f), (m, _)) = (row(false), row(true));
        let b = |v: bool| if v { "yes" } else { "-" };
        let enter_top = if f.enter_stays { name(f.enter_top) } else { "-" };
        let top = if f.top_plus_one > 0 { name(f.top) } else { "-" };
        println!(
            "TRUTH| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {top} | {enter_top} |",
            set_name(&open), w.dlg_dims, b(w.real), b(w.blocking), b(w.dialog_open), b(w.modal), b(w.modal_fs), b(m.modal_fs),
            b(w.toast), b(w.browse), b(w.inspection), b(w.enter_stays)
        );
    }
    assert!(bad.is_empty(), "{} of {n} states differ:\n{}", bad.len(), bad.join("\n"));
}

/// THE TRUTH TABLE, as the window's lists said it before they read the stack (printed at that commit): each layer's
/// own row of facts. `dims`: a piece of the title bar's dim (`dlg-dims`); `real`: `real-dialog-open`; `blocking`:
/// `modal-blocking`; `enter`: Enter answers it (`library-key-stays`, the Enter arm); `swallows`: it takes every key
/// (About's arm); `modal_not_dialog`: the welcome guide's term of `modal-open` and its kin. The export sheet's editor
/// has a row of its own facts only for Escape: it is open inside the sheet, whose facts come with it.
#[rustfmt::skip]
const TRUTH: [(K, i32, bool, bool, bool, bool, bool); 13] = [
    //               dims  real   blocking enter  swallows modal_not_dialog
    (K::About,       1,    true,  true,    false, true,    false),
    (K::Language,    0,    false, false,   false, false,   false),
    (K::Ddel,        1,    true,  true,    true,  false,   false),
    (K::Pdel,        1,    false, false,   true,  false,   false),
    (K::Font,        1,    false, false,   false, false,   false),
    (K::Upd,         1,    true,  true,    false, false,   false),
    (K::Asc,         1,    true,  true,    false, false,   false),
    (K::Wel,         1,    false, false,   false, false,   true),
    (K::WmLarge,     0,    false, false,   false, false,   false),
    (K::ExpEditor,   0,    false, false,   false, false,   false),
    (K::Exp,         1,    true,  true,    false, false,   false),
    (K::Rot,         1,    true,  true,    true,  false,   false),
    (K::Cf,          1,    true,  true,    true,  false,   false),
];

/// The facts the truth table gives for the layers in `open` (the export sheet's editor brings the sheet): the innermost
/// open one, the innermost one that answers Enter, the pieces of the dim summed, every other column joined.
fn truth(open: &[K]) -> ui::LayerFacts {
    let mut f = ui::LayerFacts::default();
    for &(k, dims, real, blocking, enter, swallows, modal_not_dialog) in &TRUTH {
        if !(open.contains(&k) || (k == K::Exp && open.contains(&K::ExpEditor))) {
            continue;
        }
        if f.top_plus_one == 0 {
            f.top_plus_one = k as i32 + 1;
            f.top = k;
        }
        if enter && !f.enter_stays {
            f.enter_stays = true;
            f.enter_top = k;
        }
        f.dims += dims;
        f.real |= real;
        f.blocking |= blocking;
        f.swallows_keys |= swallows;
        f.modal_not_dialog |= modal_not_dialog;
    }
    f
}

/// THE STACK'S FACTS ARE THE TRUTH TABLE: for no layer, every layer alone and every pair, the window's `layers` equals
/// what the truth table gives (so every list that reads it says what it said before the stack).
/// FALSIFIER: flip one cell of `dialog_stack::LAYERS` (pdel's `dims`).
#[test]
fn the_stack_s_facts_are_the_truth_table_for_every_layer_and_pair() {
    let app = bare();
    let mut bad = vec![];
    for open in open_sets() {
        set_layers(&app, &open);
        let (have, want) = (app.get_layers(), truth(&open));
        if have != want {
            bad.push(format!("{}:\n  the window {have:?}\n  the table  {want:?}", set_name(&open)));
        }
    }
    assert!(bad.is_empty(), "{} open sets differ from the truth table:\n{}", bad.len(), bad.join("\n"));
}

/// THE FIRST FRAME: the facts are read in the binding pass that opens a dialog, with no change handler run (the rig's
/// `flush` is not called), so the title bar's dim strip (`dlg-dims`) comes with the dialog's own dim.
/// FALSIFIER: compute `layers` in a `changed layer-open` handler instead of its binding (main_window.slint).
#[test]
fn the_facts_arrive_in_the_pass_that_opens_a_dialog() {
    let app = window(1200.0, 800.0);
    app.set_glass_on(true);
    app.set_glass_under(2);
    flush();
    assert!(app.get_dlg_d(), "the dialogs' glass is on");
    assert_eq!(app.get_dlg_dims(), 0);
    ask_confirm(&app, ConfirmKind::MoveRejects);
    assert_eq!(app.get_dlg_dims(), 1, "the confirmation's piece of the dim, with no change handler run");
    assert!(app.get_modal_blocking() && app.get_real_dialog_open(), "and it blocks at once");
    app.set_export_open(true);
    app.set_wm_del_confirm(0);
    assert_eq!(app.get_dlg_dims(), 3, "three pieces: the confirmation, the export sheet and its delete-preset question");
}

/// One state to press a key in: layers open by their flags, or the confirmation in a kind of its own.
#[derive(Clone, Copy)]
enum Open {
    L(K),
    /// The confirmation's kind, and the copy's count (`count-out-col1`, Copy's own enabling for kind 1).
    Cf(i32, i32),
}

fn apply(app: &ui::MainWindow, o: Open) {
    match o {
        Open::L(k) => open_one(app, k),
        Open::Cf(kind, out) => {
            app.set_count_out_col1(out);
            ask_confirm(app, ConfirmKind::from_raw(kind).expect("a confirm kind"));
        }
    }
}

/// Every case pressed: none, every layer alone, every pair, and the confirmation alone in the kinds whose Escape or
/// Enter differ (1 with and without photos to copy, 8 the export's file collision, 9 the export's cloud question).
fn cases() -> Vec<(String, Vec<Open>)> {
    let mut out: Vec<(String, Vec<Open>)> = open_sets().into_iter().map(|s| (set_name(&s), s.into_iter().map(Open::L).collect())).collect();
    for (n, kind, count) in [("cf1", 1, 0), ("cf1-copy", 1, 3), ("cf8", 8, 0), ("cf9", 9, 0)] {
        out.push((n.into(), vec![Open::Cf(kind, count)]));
    }
    out
}

type Log = Rc<RefCell<Vec<String>>>;

/// Every callback a key's way through the window can reach (the key handler's arms, the functions they call, the
/// change handlers of what they write), written to one log with its arguments.
fn listen(app: &ui::MainWindow) -> Log {
    let log: Log = Rc::default();
    macro_rules! on {
        ($($set:ident($($a:ident),*) => $name:literal, $ret:expr;)*) => {$(
            let l = log.clone();
            app.$set(move |$($a),*| {
                let args: Vec<String> = vec![$(format!("{:?}", $a)),*];
                l.borrow_mut().push(format!("{}({})", $name, args.join(",")));
                $ret
            });
        )*};
    }
    on! {
        on_wm_request_sample(a) => "wm-request-sample", ();
        on_export_editor_cancel() => "export-editor-cancel", ();
        on_export_collide_cancel() => "export-collide-cancel", ();
        on_export_cloud_cancel() => "export-cloud-cancel", ();
        on_export_editor_open() => "export-editor-open", ();
        on_copy_picks(a) => "copy-picks", ();
        on_set_filter(a) => "set-filter", ();
        on_exit_immersive() => "exit-immersive", false;
        on_escape_pressed() => "escape-pressed", ();
        on_library_escape() => "library-escape", ();
        on_roll_key(a) => "roll-key", ();
        on_key_typed(a, b) => "key-typed", ();
        on_toggle_fullscreen() => "toggle-fullscreen", ();
        on_toggle_hud() => "toggle-hud", ();
        on_settings_closed() => "settings-closed", ();
        on_refresh_assoc() => "refresh-assoc", ();
        on_reset_display_expansion() => "reset-display-expansion", ();
        on_wm_name_changed(a) => "wm-name-changed", ();
        on_navigate(a) => "navigate", ();
        on_navigate_step(a) => "navigate-step", ();
        on_nav_released() => "nav-released", ();
        on_delete_key() => "delete-key", ();
        on_sel_jump(a) => "sel-jump", ();
        on_select_all_displayed() => "select-all-displayed", ();
        on_clear_selection() => "clear-selection", ();
        on_roll_select_all() => "roll-select-all", ();
        on_roll_clear_selection() => "roll-clear-selection", ();
        on_undo() => "undo", ();
        on_redo() => "redo", ();
        on_copy_shortcut() => "copy-shortcut", ();
        on_menu_action(a, b) => "menu-action", false;
    }
    log
}

/// Every root property a key's way through the window can write (the rest of the root is computed from these, which the
/// truth table above pins), and the tooltip's two.
fn written(app: &ui::MainWindow) -> Vec<(&'static str, String)> {
    macro_rules! read {
        ($($name:literal: $get:ident;)*) => { vec![$(($name, format!("{:?}", app.$get())),)*] };
    }
    let mut v = read! {
        "about-open": get_about_open;
        "language-menu-open": get_language_menu_open;
        "display-del-confirm": get_display_del_confirm;
        "wm-del-confirm": get_wm_del_confirm;
        "wm-font-open": get_wm_font_open;
        "update-prompt-open": get_update_prompt_open;
        "assoc-prompt-open": get_assoc_prompt_open;
        "welcome-open": get_welcome_open;
        "wm-large": get_wm_large;
        "export-open": get_export_open;
        "export-mode": get_export_mode;
        "rot-reminder-open": get_rot_reminder_open;
        "confirm-kind": get_confirm_kind;
        "sel-rating-filter": get_sel_rating_filter;
        "filter-mode": get_filter_mode;
        "sel-open": get_sel_open;
        "sel-pin": get_sel_pin;
        "sel-hover-idx": get_sel_hover_idx;
        "settings-open": get_settings_open;
        "loading-open": get_loading_open;
        "notif-open": get_notif_open;
        "ctx-open": get_ctx_open;
        "sel-ctx-open": get_sel_ctx_open;
        "sort-open": get_sort_open;
        "immersive": get_immersive;
        "opening-photo": get_opening_photo;
        "assoc-prompt-shown": get_assoc_prompt_shown;
        "assoc-prompt-armed": get_assoc_prompt_armed;
        "update-prompt-armed": get_update_prompt_armed;
        "onboarding-shown": get_onboarding_shown;
        "about-error": get_about_error;
        "include-rejects": get_include_rejects;
        "raw-export-mode": get_raw_export_mode;
        "gamut-detect-note": get_gamut_detect_note;
        "welcome-updating": get_welcome_updating;
        "welcome-assoc-applied": get_welcome_assoc_applied;
        "menu-key-used": get_menu_key_used;
        "shift-held": get_shift_held;
        "ctrl-held": get_ctrl_held;
        "dev-advanced-open": get_dev_advanced_open;
        "dev-legacy-open": get_dev_legacy_open;
        "dev-glass-open": get_dev_glass_open;
    };
    let tip = app.global::<ui::Tip>();
    v.push(("Tip.text", format!("{:?}", tip.get_text())));
    v.push(("Tip.cy", format!("{:?}", tip.get_cy())));
    v
}

/// What one key does in one state: every written property that changed (its new value) and every callback that fired,
/// in a window of its own (the photo view, or the Library), with the dialogs' glass on.
fn record(library: bool, press: Key, open: &[Open]) -> String {
    let app = window(1200.0, 800.0);
    folder(&app, 40);
    app.set_glass_on(true);
    app.set_glass_under(2);
    app.set_library_view(library);
    for &o in open {
        apply(&app, o);
    }
    flush();
    let log = listen(&app);
    let before = written(&app);
    key(&app, press);
    let after = written(&app);
    let mut out: Vec<String> = before.iter().zip(&after).filter(|(b, a)| b.1 != a.1).map(|(_, a)| format!("{}={}", a.0, a.1)).collect();
    out.extend(log.borrow().iter().cloned());
    out.join(" ")
}

/// The record of every case at the commit before the Escape ladder and the Enter arms became the stack's two functions
/// (`layer-escape`, `layer-enter`): `(context key case, what happened)`.
#[rustfmt::skip]
const RECORD: &[(&str, &str)] = &[
    ("photo esc none", "escape-pressed()"),
    ("photo esc about", "about-open=false"),
    ("photo esc language", "language-menu-open=false"),
    ("photo esc ddel", "display-del-confirm=false"),
    ("photo esc pdel", "wm-del-confirm=-1"),
    ("photo esc font", "wm-font-open=false"),
    ("photo esc upd", "update-prompt-open=false"),
    ("photo esc asc", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("photo esc wel", "welcome-open=false onboarding-shown=true"),
    ("photo esc wm-large", "wm-large=false wm-request-sample(720)"),
    ("photo esc exp-editor", "export-editor-cancel()"),
    ("photo esc exp", "export-open=false"),
    ("photo esc rot", "rot-reminder-open=false"),
    ("photo esc cf", "confirm-kind=0"),
    ("photo esc about+language", "about-open=false"),
    ("photo esc about+ddel", "about-open=false"),
    ("photo esc about+pdel", "about-open=false"),
    ("photo esc about+font", "about-open=false"),
    ("photo esc about+upd", "about-open=false"),
    ("photo esc about+asc", "about-open=false"),
    ("photo esc about+wel", "about-open=false"),
    ("photo esc about+wm-large", "about-open=false"),
    ("photo esc about+exp-editor", "about-open=false"),
    ("photo esc about+exp", "about-open=false"),
    ("photo esc about+rot", "about-open=false"),
    ("photo esc about+cf", "about-open=false"),
    ("photo esc language+ddel", "language-menu-open=false"),
    ("photo esc language+pdel", "language-menu-open=false"),
    ("photo esc language+font", "language-menu-open=false"),
    ("photo esc language+upd", "language-menu-open=false"),
    ("photo esc language+asc", "language-menu-open=false"),
    ("photo esc language+wel", "language-menu-open=false"),
    ("photo esc language+wm-large", "language-menu-open=false"),
    ("photo esc language+exp-editor", "language-menu-open=false"),
    ("photo esc language+exp", "language-menu-open=false"),
    ("photo esc language+rot", "language-menu-open=false"),
    ("photo esc language+cf", "language-menu-open=false"),
    ("photo esc ddel+pdel", "display-del-confirm=false"),
    ("photo esc ddel+font", "display-del-confirm=false"),
    ("photo esc ddel+upd", "display-del-confirm=false"),
    ("photo esc ddel+asc", "display-del-confirm=false"),
    ("photo esc ddel+wel", "display-del-confirm=false"),
    ("photo esc ddel+wm-large", "display-del-confirm=false"),
    ("photo esc ddel+exp-editor", "display-del-confirm=false"),
    ("photo esc ddel+exp", "display-del-confirm=false"),
    ("photo esc ddel+rot", "display-del-confirm=false"),
    ("photo esc ddel+cf", "display-del-confirm=false"),
    ("photo esc pdel+font", "wm-del-confirm=-1"),
    ("photo esc pdel+upd", "wm-del-confirm=-1"),
    ("photo esc pdel+asc", "wm-del-confirm=-1"),
    ("photo esc pdel+wel", "wm-del-confirm=-1"),
    ("photo esc pdel+wm-large", "wm-del-confirm=-1"),
    ("photo esc pdel+exp-editor", "wm-del-confirm=-1"),
    ("photo esc pdel+exp", "wm-del-confirm=-1"),
    ("photo esc pdel+rot", "wm-del-confirm=-1"),
    ("photo esc pdel+cf", "wm-del-confirm=-1"),
    ("photo esc font+upd", "wm-font-open=false"),
    ("photo esc font+asc", "wm-font-open=false"),
    ("photo esc font+wel", "wm-font-open=false"),
    ("photo esc font+wm-large", "wm-font-open=false"),
    ("photo esc font+exp-editor", "wm-font-open=false"),
    ("photo esc font+exp", "wm-font-open=false"),
    ("photo esc font+rot", "wm-font-open=false"),
    ("photo esc font+cf", "wm-font-open=false"),
    ("photo esc upd+asc", "update-prompt-open=false"),
    ("photo esc upd+wel", "update-prompt-open=false"),
    ("photo esc upd+wm-large", "update-prompt-open=false"),
    ("photo esc upd+exp-editor", "update-prompt-open=false"),
    ("photo esc upd+exp", "update-prompt-open=false"),
    ("photo esc upd+rot", "update-prompt-open=false"),
    ("photo esc upd+cf", "update-prompt-open=false"),
    ("photo esc asc+wel", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("photo esc asc+wm-large", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("photo esc asc+exp-editor", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("photo esc asc+exp", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("photo esc asc+rot", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("photo esc asc+cf", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("photo esc wel+wm-large", "welcome-open=false onboarding-shown=true"),
    ("photo esc wel+exp-editor", "welcome-open=false onboarding-shown=true"),
    ("photo esc wel+exp", "welcome-open=false onboarding-shown=true"),
    ("photo esc wel+rot", "welcome-open=false onboarding-shown=true"),
    ("photo esc wel+cf", "welcome-open=false onboarding-shown=true"),
    ("photo esc wm-large+exp-editor", "wm-large=false wm-request-sample(720)"),
    ("photo esc wm-large+exp", "wm-large=false wm-request-sample(720)"),
    ("photo esc wm-large+rot", "wm-large=false wm-request-sample(720)"),
    ("photo esc wm-large+cf", "wm-large=false wm-request-sample(720)"),
    ("photo esc exp-editor+exp", "export-editor-cancel()"),
    ("photo esc exp-editor+rot", "export-editor-cancel()"),
    ("photo esc exp-editor+cf", "export-editor-cancel()"),
    ("photo esc exp+rot", "export-open=false"),
    ("photo esc exp+cf", "export-open=false"),
    ("photo esc rot+cf", "rot-reminder-open=false"),
    ("photo esc cf1", "confirm-kind=0"),
    ("photo esc cf1-copy", "confirm-kind=0"),
    ("photo esc cf8", "export-open=true confirm-kind=0 export-collide-cancel()"),
    ("photo esc cf9", "export-open=true confirm-kind=0 export-cloud-cancel()"),
    ("photo enter none", "key-typed(\"\\n\",false)"),
    ("photo enter about", ""),
    ("photo enter language", "key-typed(\"\\n\",false)"),
    ("photo enter ddel", "display-del-confirm=false"),
    ("photo enter pdel", "wm-del-confirm=-1"),
    ("photo enter font", "key-typed(\"\\n\",false)"),
    ("photo enter upd", "key-typed(\"\\n\",false)"),
    ("photo enter asc", "key-typed(\"\\n\",false)"),
    ("photo enter wel", "key-typed(\"\\n\",false)"),
    ("photo enter wm-large", "key-typed(\"\\n\",false)"),
    ("photo enter exp-editor", "key-typed(\"\\n\",false)"),
    ("photo enter exp", "key-typed(\"\\n\",false)"),
    ("photo enter rot", "rot-reminder-open=false sel-open=true set-filter(4)"),
    ("photo enter cf", "confirm-kind=0"),
    ("photo enter about+language", ""),
    ("photo enter about+ddel", ""),
    ("photo enter about+pdel", ""),
    ("photo enter about+font", ""),
    ("photo enter about+upd", ""),
    ("photo enter about+asc", ""),
    ("photo enter about+wel", ""),
    ("photo enter about+wm-large", ""),
    ("photo enter about+exp-editor", ""),
    ("photo enter about+exp", ""),
    ("photo enter about+rot", ""),
    ("photo enter about+cf", ""),
    ("photo enter language+ddel", "display-del-confirm=false"),
    ("photo enter language+pdel", "wm-del-confirm=-1"),
    ("photo enter language+font", "key-typed(\"\\n\",false)"),
    ("photo enter language+upd", "key-typed(\"\\n\",false)"),
    ("photo enter language+asc", "key-typed(\"\\n\",false)"),
    ("photo enter language+wel", "key-typed(\"\\n\",false)"),
    ("photo enter language+wm-large", "key-typed(\"\\n\",false)"),
    ("photo enter language+exp-editor", "key-typed(\"\\n\",false)"),
    ("photo enter language+exp", "key-typed(\"\\n\",false)"),
    ("photo enter language+rot", "rot-reminder-open=false sel-open=true set-filter(4)"),
    ("photo enter language+cf", "confirm-kind=0"),
    ("photo enter ddel+pdel", "display-del-confirm=false"),
    ("photo enter ddel+font", "display-del-confirm=false"),
    ("photo enter ddel+upd", "display-del-confirm=false"),
    ("photo enter ddel+asc", "display-del-confirm=false"),
    ("photo enter ddel+wel", "display-del-confirm=false"),
    ("photo enter ddel+wm-large", "display-del-confirm=false"),
    ("photo enter ddel+exp-editor", "display-del-confirm=false"),
    ("photo enter ddel+exp", "display-del-confirm=false"),
    ("photo enter ddel+rot", "display-del-confirm=false"),
    ("photo enter ddel+cf", "display-del-confirm=false"),
    ("photo enter pdel+font", "wm-del-confirm=-1"),
    ("photo enter pdel+upd", "wm-del-confirm=-1"),
    ("photo enter pdel+asc", "wm-del-confirm=-1"),
    ("photo enter pdel+wel", "wm-del-confirm=-1"),
    ("photo enter pdel+wm-large", "wm-del-confirm=-1"),
    ("photo enter pdel+exp-editor", "wm-del-confirm=-1"),
    ("photo enter pdel+exp", "wm-del-confirm=-1"),
    ("photo enter pdel+rot", "wm-del-confirm=-1"),
    ("photo enter pdel+cf", "wm-del-confirm=-1"),
    ("photo enter font+upd", "key-typed(\"\\n\",false)"),
    ("photo enter font+asc", "key-typed(\"\\n\",false)"),
    ("photo enter font+wel", "key-typed(\"\\n\",false)"),
    ("photo enter font+wm-large", "key-typed(\"\\n\",false)"),
    ("photo enter font+exp-editor", "key-typed(\"\\n\",false)"),
    ("photo enter font+exp", "key-typed(\"\\n\",false)"),
    ("photo enter font+rot", "rot-reminder-open=false sel-open=true set-filter(4)"),
    ("photo enter font+cf", "confirm-kind=0"),
    ("photo enter upd+asc", "key-typed(\"\\n\",false)"),
    ("photo enter upd+wel", "key-typed(\"\\n\",false)"),
    ("photo enter upd+wm-large", "key-typed(\"\\n\",false)"),
    ("photo enter upd+exp-editor", "key-typed(\"\\n\",false)"),
    ("photo enter upd+exp", "key-typed(\"\\n\",false)"),
    ("photo enter upd+rot", "rot-reminder-open=false set-filter(4)"),
    ("photo enter upd+cf", "confirm-kind=0"),
    ("photo enter asc+wel", "key-typed(\"\\n\",false)"),
    ("photo enter asc+wm-large", "key-typed(\"\\n\",false)"),
    ("photo enter asc+exp-editor", "key-typed(\"\\n\",false)"),
    ("photo enter asc+exp", "key-typed(\"\\n\",false)"),
    ("photo enter asc+rot", "rot-reminder-open=false set-filter(4)"),
    ("photo enter asc+cf", "confirm-kind=0"),
    ("photo enter wel+wm-large", "key-typed(\"\\n\",false)"),
    ("photo enter wel+exp-editor", "key-typed(\"\\n\",false)"),
    ("photo enter wel+exp", "key-typed(\"\\n\",false)"),
    ("photo enter wel+rot", "welcome-open=false rot-reminder-open=false sel-open=true onboarding-shown=true set-filter(4)"),
    ("photo enter wel+cf", "confirm-kind=0"),
    ("photo enter wm-large+exp-editor", "key-typed(\"\\n\",false)"),
    ("photo enter wm-large+exp", "key-typed(\"\\n\",false)"),
    ("photo enter wm-large+rot", "rot-reminder-open=false sel-open=true set-filter(4)"),
    ("photo enter wm-large+cf", "confirm-kind=0"),
    ("photo enter exp-editor+exp", "key-typed(\"\\n\",false)"),
    ("photo enter exp-editor+rot", "rot-reminder-open=false set-filter(4)"),
    ("photo enter exp-editor+cf", "confirm-kind=0"),
    ("photo enter exp+rot", "rot-reminder-open=false set-filter(4)"),
    ("photo enter exp+cf", "confirm-kind=0"),
    ("photo enter rot+cf", "rot-reminder-open=false set-filter(4)"),
    ("photo enter cf1", ""),
    ("photo enter cf1-copy", "copy-picks(0)"),
    ("photo enter cf8", "export-open=true confirm-kind=0 export-collide-cancel()"),
    ("photo enter cf9", "export-open=true confirm-kind=0 export-cloud-cancel()"),
    ("library esc none", "library-escape()"),
    ("library esc about", "about-open=false"),
    ("library esc language", "language-menu-open=false"),
    ("library esc ddel", "display-del-confirm=false"),
    ("library esc pdel", "wm-del-confirm=-1"),
    ("library esc font", "wm-font-open=false"),
    ("library esc upd", "update-prompt-open=false"),
    ("library esc asc", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("library esc wel", "welcome-open=false onboarding-shown=true"),
    ("library esc wm-large", "wm-large=false wm-request-sample(720)"),
    ("library esc exp-editor", "export-editor-cancel()"),
    ("library esc exp", "export-open=false"),
    ("library esc rot", "rot-reminder-open=false"),
    ("library esc cf", "confirm-kind=0"),
    ("library esc about+language", "about-open=false"),
    ("library esc about+ddel", "about-open=false"),
    ("library esc about+pdel", "about-open=false"),
    ("library esc about+font", "about-open=false"),
    ("library esc about+upd", "about-open=false"),
    ("library esc about+asc", "about-open=false"),
    ("library esc about+wel", "about-open=false"),
    ("library esc about+wm-large", "about-open=false"),
    ("library esc about+exp-editor", "about-open=false"),
    ("library esc about+exp", "about-open=false"),
    ("library esc about+rot", "about-open=false"),
    ("library esc about+cf", "about-open=false"),
    ("library esc language+ddel", "language-menu-open=false"),
    ("library esc language+pdel", "language-menu-open=false"),
    ("library esc language+font", "language-menu-open=false"),
    ("library esc language+upd", "language-menu-open=false"),
    ("library esc language+asc", "language-menu-open=false"),
    ("library esc language+wel", "language-menu-open=false"),
    ("library esc language+wm-large", "language-menu-open=false"),
    ("library esc language+exp-editor", "language-menu-open=false"),
    ("library esc language+exp", "language-menu-open=false"),
    ("library esc language+rot", "language-menu-open=false"),
    ("library esc language+cf", "language-menu-open=false"),
    ("library esc ddel+pdel", "display-del-confirm=false"),
    ("library esc ddel+font", "display-del-confirm=false"),
    ("library esc ddel+upd", "display-del-confirm=false"),
    ("library esc ddel+asc", "display-del-confirm=false"),
    ("library esc ddel+wel", "display-del-confirm=false"),
    ("library esc ddel+wm-large", "display-del-confirm=false"),
    ("library esc ddel+exp-editor", "display-del-confirm=false"),
    ("library esc ddel+exp", "display-del-confirm=false"),
    ("library esc ddel+rot", "display-del-confirm=false"),
    ("library esc ddel+cf", "display-del-confirm=false"),
    ("library esc pdel+font", "wm-del-confirm=-1"),
    ("library esc pdel+upd", "wm-del-confirm=-1"),
    ("library esc pdel+asc", "wm-del-confirm=-1"),
    ("library esc pdel+wel", "wm-del-confirm=-1"),
    ("library esc pdel+wm-large", "wm-del-confirm=-1"),
    ("library esc pdel+exp-editor", "wm-del-confirm=-1"),
    ("library esc pdel+exp", "wm-del-confirm=-1"),
    ("library esc pdel+rot", "wm-del-confirm=-1"),
    ("library esc pdel+cf", "wm-del-confirm=-1"),
    ("library esc font+upd", "wm-font-open=false"),
    ("library esc font+asc", "wm-font-open=false"),
    ("library esc font+wel", "wm-font-open=false"),
    ("library esc font+wm-large", "wm-font-open=false"),
    ("library esc font+exp-editor", "wm-font-open=false"),
    ("library esc font+exp", "wm-font-open=false"),
    ("library esc font+rot", "wm-font-open=false"),
    ("library esc font+cf", "wm-font-open=false"),
    ("library esc upd+asc", "update-prompt-open=false"),
    ("library esc upd+wel", "update-prompt-open=false"),
    ("library esc upd+wm-large", "update-prompt-open=false"),
    ("library esc upd+exp-editor", "update-prompt-open=false"),
    ("library esc upd+exp", "update-prompt-open=false"),
    ("library esc upd+rot", "update-prompt-open=false"),
    ("library esc upd+cf", "update-prompt-open=false"),
    ("library esc asc+wel", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("library esc asc+wm-large", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("library esc asc+exp-editor", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("library esc asc+exp", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("library esc asc+rot", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("library esc asc+cf", "assoc-prompt-open=false assoc-prompt-shown=true"),
    ("library esc wel+wm-large", "welcome-open=false onboarding-shown=true"),
    ("library esc wel+exp-editor", "welcome-open=false onboarding-shown=true"),
    ("library esc wel+exp", "welcome-open=false onboarding-shown=true"),
    ("library esc wel+rot", "welcome-open=false onboarding-shown=true"),
    ("library esc wel+cf", "welcome-open=false onboarding-shown=true"),
    ("library esc wm-large+exp-editor", "wm-large=false wm-request-sample(720)"),
    ("library esc wm-large+exp", "wm-large=false wm-request-sample(720)"),
    ("library esc wm-large+rot", "wm-large=false wm-request-sample(720)"),
    ("library esc wm-large+cf", "wm-large=false wm-request-sample(720)"),
    ("library esc exp-editor+exp", "export-editor-cancel()"),
    ("library esc exp-editor+rot", "export-editor-cancel()"),
    ("library esc exp-editor+cf", "export-editor-cancel()"),
    ("library esc exp+rot", "export-open=false"),
    ("library esc exp+cf", "export-open=false"),
    ("library esc rot+cf", "rot-reminder-open=false"),
    ("library esc cf1", "confirm-kind=0"),
    ("library esc cf1-copy", "confirm-kind=0"),
    ("library esc cf8", "export-open=true confirm-kind=0 export-collide-cancel()"),
    ("library esc cf9", "export-open=true confirm-kind=0 export-cloud-cancel()"),
    ("library enter none", "roll-key(6)"),
    ("library enter about", ""),
    ("library enter language", "roll-key(6)"),
    ("library enter ddel", "display-del-confirm=false"),
    ("library enter pdel", "wm-del-confirm=-1"),
    ("library enter font", "roll-key(6)"),
    ("library enter upd", ""),
    ("library enter asc", ""),
    ("library enter wel", ""),
    ("library enter wm-large", "roll-key(6)"),
    ("library enter exp-editor", ""),
    ("library enter exp", ""),
    ("library enter rot", "rot-reminder-open=false sel-open=true set-filter(4)"),
    ("library enter cf", "confirm-kind=0"),
    ("library enter about+language", ""),
    ("library enter about+ddel", ""),
    ("library enter about+pdel", ""),
    ("library enter about+font", ""),
    ("library enter about+upd", ""),
    ("library enter about+asc", ""),
    ("library enter about+wel", ""),
    ("library enter about+wm-large", ""),
    ("library enter about+exp-editor", ""),
    ("library enter about+exp", ""),
    ("library enter about+rot", ""),
    ("library enter about+cf", ""),
    ("library enter language+ddel", "display-del-confirm=false"),
    ("library enter language+pdel", "wm-del-confirm=-1"),
    ("library enter language+font", "roll-key(6)"),
    ("library enter language+upd", ""),
    ("library enter language+asc", ""),
    ("library enter language+wel", ""),
    ("library enter language+wm-large", "roll-key(6)"),
    ("library enter language+exp-editor", ""),
    ("library enter language+exp", ""),
    ("library enter language+rot", "rot-reminder-open=false sel-open=true set-filter(4)"),
    ("library enter language+cf", "confirm-kind=0"),
    ("library enter ddel+pdel", "display-del-confirm=false"),
    ("library enter ddel+font", "display-del-confirm=false"),
    ("library enter ddel+upd", "display-del-confirm=false"),
    ("library enter ddel+asc", "display-del-confirm=false"),
    ("library enter ddel+wel", "display-del-confirm=false"),
    ("library enter ddel+wm-large", "display-del-confirm=false"),
    ("library enter ddel+exp-editor", "display-del-confirm=false"),
    ("library enter ddel+exp", "display-del-confirm=false"),
    ("library enter ddel+rot", "display-del-confirm=false"),
    ("library enter ddel+cf", "display-del-confirm=false"),
    ("library enter pdel+font", "wm-del-confirm=-1"),
    ("library enter pdel+upd", "wm-del-confirm=-1"),
    ("library enter pdel+asc", "wm-del-confirm=-1"),
    ("library enter pdel+wel", "wm-del-confirm=-1"),
    ("library enter pdel+wm-large", "wm-del-confirm=-1"),
    ("library enter pdel+exp-editor", "wm-del-confirm=-1"),
    ("library enter pdel+exp", "wm-del-confirm=-1"),
    ("library enter pdel+rot", "wm-del-confirm=-1"),
    ("library enter pdel+cf", "wm-del-confirm=-1"),
    ("library enter font+upd", ""),
    ("library enter font+asc", ""),
    ("library enter font+wel", ""),
    ("library enter font+wm-large", "roll-key(6)"),
    ("library enter font+exp-editor", ""),
    ("library enter font+exp", ""),
    ("library enter font+rot", "rot-reminder-open=false sel-open=true set-filter(4)"),
    ("library enter font+cf", "confirm-kind=0"),
    ("library enter upd+asc", ""),
    ("library enter upd+wel", ""),
    ("library enter upd+wm-large", ""),
    ("library enter upd+exp-editor", ""),
    ("library enter upd+exp", ""),
    ("library enter upd+rot", "rot-reminder-open=false set-filter(4)"),
    ("library enter upd+cf", "confirm-kind=0"),
    ("library enter asc+wel", ""),
    ("library enter asc+wm-large", ""),
    ("library enter asc+exp-editor", ""),
    ("library enter asc+exp", ""),
    ("library enter asc+rot", "rot-reminder-open=false set-filter(4)"),
    ("library enter asc+cf", "confirm-kind=0"),
    ("library enter wel+wm-large", ""),
    ("library enter wel+exp-editor", ""),
    ("library enter wel+exp", ""),
    ("library enter wel+rot", "welcome-open=false rot-reminder-open=false sel-open=true onboarding-shown=true set-filter(4)"),
    ("library enter wel+cf", "confirm-kind=0"),
    ("library enter wm-large+exp-editor", ""),
    ("library enter wm-large+exp", ""),
    ("library enter wm-large+rot", "rot-reminder-open=false sel-open=true set-filter(4)"),
    ("library enter wm-large+cf", "confirm-kind=0"),
    ("library enter exp-editor+exp", ""),
    ("library enter exp-editor+rot", "rot-reminder-open=false set-filter(4)"),
    ("library enter exp-editor+cf", "confirm-kind=0"),
    ("library enter exp+rot", "rot-reminder-open=false set-filter(4)"),
    ("library enter exp+cf", "confirm-kind=0"),
    ("library enter rot+cf", "rot-reminder-open=false set-filter(4)"),
    ("library enter cf1", ""),
    ("library enter cf1-copy", "copy-picks(0)"),
    ("library enter cf8", "export-open=true confirm-kind=0 export-collide-cancel()"),
    ("library enter cf9", "export-open=true confirm-kind=0 export-cloud-cancel()"),
];

fn check_record(library: bool, press: Key, k: &str) {
    let ctx = if library { "library" } else { "photo" };
    let t = std::time::Instant::now();
    let mut bad = vec![];
    let mut n = 0;
    for (case, open) in cases() {
        let id = format!("{ctx} {k} {case}");
        let got = record(library, press, &open);
        n += 1;
        match RECORD.iter().find(|(c, _)| *c == id) {
            Some((_, want)) if *want == got => {}
            Some((_, want)) => bad.push(format!("{id}: was {want:?}, now {got:?}")),
            None => bad.push(format!("RECORD|    ({id:?}, {got:?}),")),
        }
    }
    println!("{ctx} {k}: {n} cases in {} ms", t.elapsed().as_millis());
    assert!(bad.is_empty(), "{} of {n} cases differ from the record:\n{}", bad.len(), bad.join("\n"));
}

/// ESCAPE AND ENTER DO WHAT THEY DID: for no layer, every layer alone, every pair and the confirmation's kinds, Escape and
/// Enter pressed through the window's key handler, in the photo view and in the Library: every written property that
/// changed and every callback that fired equal the record taken before the ladder became the stack's.
/// FALSIFIER: swap two layers' places in the stack (their members of `ModalLayerKey`, their terms of `layer-open`, their
/// rows of `dialog_stack::LAYERS`): the pair of them goes red.
#[test]
fn escape_in_the_photo_view_does_what_it_did() {
    check_record(false, Key::Escape, "esc");
}

#[test]
fn escape_in_the_library_does_what_it_did() {
    check_record(true, Key::Escape, "esc");
}

#[test]
fn enter_in_the_photo_view_does_what_it_did() {
    check_record(false, Key::Return, "enter");
}

#[test]
fn enter_in_the_library_does_what_it_did() {
    check_record(true, Key::Return, "enter");
}
