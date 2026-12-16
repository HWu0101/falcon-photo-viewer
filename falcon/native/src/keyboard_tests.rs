use slint::ComponentHandle;

use crate::test_rig::hover;
use crate::tipgeom_tests::boot;
use crate::ui;

/// Language packs, round 2 (PLAN §4): BASIC key tokens stay English where they are saved and
/// compared; only what is drawn is translated. Under `xx-TEST` a Space binding is still "Space" in
/// the keymap and in `kb-cmppin` (what the FocusScope's dispatch compares), while the Settings row
/// and the welcome's keycaps show the translated key names.
///
/// FALSIFIERS: drop the `tr` from `support::key_token_name` (the Settings row shows "Space"); make
/// `refresh_basic_keys` publish `pretty_key` instead of the token (`kb-cmppin` becomes "⟦Space⟧");
/// make main_window.slint's `key-name` return its token (the welcome keycap shows "Space").
#[cfg(falcon_pseudo_language)]
#[test]
fn basic_key_tokens_stay_english_and_only_their_keycaps_are_translated() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    crate::i18n::use_pseudo_language();
    slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
    let map: std::collections::HashMap<String, String> =
        crate::BASIC_ACTIONS.iter().map(|(id, _, d)| (id.to_string(), d.to_string())).collect();
    crate::support::refresh_basic_keys(&app, &map);
    assert_eq!(app.get_kb_cmppin().as_str(), "Space", "the dispatch compares the English token");
    assert_eq!(app.get_kb_cmpswap().as_str(), "Tab");
    assert_eq!(map["cmppin"], "Space", "and the keymap that is saved keeps it");
    let rows = crate::support::basic_rows(&map, &None, &None);
    let pin = rows.iter().find(|r| r.action.as_str() == "cmppin").expect("the pin row");
    assert_eq!(pin.key.as_str(), "⟦Space⟧", "the Settings keycap is drawn translated");
    assert_eq!(pin.label.as_str(), "⟦Compare: pin active half⟧");
    assert_eq!(crate::support::pretty_key("Left"), "←", "an arrow keeps its glyph");
    assert_eq!(crate::support::pretty_key("x"), "X", "a letter is a letter");
    app.set_welcome_open(true);
    hover(&app, 600.0, 300.0); // layout pass
    let count = |label: &str| E::find_by_accessible_label(&app, label).count();
    assert_eq!(count("⟦Space⟧"), 1, "the welcome's pin keycap is drawn translated");
    assert_eq!(count("⟦Tab⟧"), 1, "…and its swap keycap");
    assert_eq!(count("Space"), 0);
    crate::i18n::use_english();
}

/// Fix round 2 (11 November 2026, `F14-input-1`): the key arm hands Rust the system's key repeat with
/// every printable key, so `on_key_typed` can make a held star, flag or reject key act once
/// (`support::key_repeat_ignored`): a press arrives with `false`, its repeats with `true`.
///
/// FALSIFIER (L28): drop `e.repeat` from the FocusScope's `key-typed` call and the repeats arrive as
/// presses (the call would not compile with one argument; pass `false` and this reddens).
#[test]
fn a_held_printable_key_reaches_rust_marked_as_a_repeat() {
    use slint::platform::WindowEvent;
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    app.set_welcome_open(false);
    let typed = Rc::new(RefCell::new(Vec::<(String, bool)>::new()));
    {
        let typed = typed.clone();
        app.on_key_typed(move |t, repeat| typed.borrow_mut().push((t.to_string(), repeat)));
    }
    for key in ["3", "p"] {
        let text: slint::SharedString = key.into();
        app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        for _ in 0..2 {
            app.window().dispatch_event(WindowEvent::KeyPressRepeated { text: text.clone() });
        }
        app.window().dispatch_event(WindowEvent::KeyReleased { text });
    }
    let want: Vec<(String, bool)> = ["3", "p"]
        .iter()
        .flat_map(|k| [(k.to_string(), false), (k.to_string(), true), (k.to_string(), true)])
        .collect();
    assert_eq!(*typed.borrow(), want, "one press, then its repeats marked as repeats");
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.78 (audit FIX, contract asymmetry): closing Settings mid-edit must revert
// exactly like Cancel. on_settings_closed and on_basics_cancelled (keyboard.rs) now
// both call the SAME shared body, `crate::revert_basics_edit` — this rig drives
// that shared function directly against a REAL MainWindow (it writes through
// live properties + row models, so it needs one), proving the close-path revert
// is the identical function Cancel uses, not a parallel re-implementation that
// could silently drift from it. keyboard.rs's own test module stays UI-free (see the
// convention note atop this file); `basics_cancel_snapshot_restores_exactly`
// there pins the pure restore MATH this function performs.
// ─────────────────────────────────────────────────────────────────────────────

/// Pins the v0.8.78 fix at the function level: `revert_basics_edit` restores the Edit-press
/// snapshot exactly (basics ids only — a CONTROLS rebind from the same visit survives),
/// abandons a still-armed capture + inline collision warning, releases the FocusScope's
/// capture funnel, and re-syncs the kb-* dispatch tokens. Before this round, on_settings_closed
/// (Esc / gear / click-away) ran NONE of this — it only re-locked and silently kept (and
/// persisted) whatever basics rebinds were live-committed mid-edit.
#[test]
fn close_path_revert_matches_cancel_revert() {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    let app = boot();
    let keymap: Rc<RefCell<HashMap<String, String>>> = Rc::new(RefCell::new(
        crate::ACTIONS
            .iter()
            .chain(crate::BASIC_ACTIONS)
            .map(|(id, _, d)| (id.to_string(), d.to_string()))
            .collect(),
    ));
    // the Edit-press snapshot (mirrors on_basics_unlocked), taken BEFORE the mid-edit churn below.
    let snap: Rc<RefCell<Vec<(String, String)>>> =
        Rc::new(RefCell::new(crate::basics_snapshot(&keymap.borrow())));
    // mid-edit churn: two basics rebinds live-committed, a still-armed capture, an inline warning.
    keymap.borrow_mut().insert("prev".into(), "End".into());
    keymap.borrow_mut().insert("delete".into(), "Space".into());
    keymap.borrow_mut().insert("rate1".into(), "q".into()); // a same-visit CONTROLS rebind
    let capturing: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(Some("next".to_string())));
    let bind_conflict: Rc<RefCell<Option<(String, String)>>> = Rc::new(RefCell::new(Some((
        "next".to_string(),
        "Previous photo".to_string(),
    ))));
    let keybind_model = Rc::new(slint::VecModel::<ui::KeybindRow>::default());
    let basic_model = Rc::new(slint::VecModel::<ui::KeybindRow>::default());
    app.set_capture_armed(true);

    // this is EXACTLY the call on_settings_closed makes when basics-edit is still true (and the
    // one on_basics_cancelled always makes) — no re-implementation to drift out of sync.
    crate::revert_basics_edit(
        &app,
        &keymap,
        &snap,
        &capturing,
        &bind_conflict,
        &keybind_model,
        &basic_model,
    );

    assert_eq!(
        keymap.borrow().get("prev").map(String::as_str),
        Some("Left"),
        "the pre-edit 'prev' binding must be restored"
    );
    assert_eq!(
        keymap.borrow().get("delete").map(String::as_str),
        Some("Del"),
        "the pre-edit 'delete' binding must be restored"
    );
    assert_eq!(
        keymap.borrow().get("rate1").map(String::as_str),
        Some("q"),
        "a same-visit CONTROLS rebind must survive a basics revert"
    );
    assert!(capturing.borrow().is_none(), "a still-armed capture must be abandoned");
    assert!(bind_conflict.borrow().is_none(), "an inline collision warning must be cleared");
    assert!(!app.get_capture_armed(), "the FocusScope capture funnel must release");
    assert_eq!(app.get_kb_prev(), "Left", "the dispatch token must re-sync to the restored binding");
    assert_eq!(app.get_kb_del(), "Del", "the dispatch token must re-sync to the restored binding");
}
