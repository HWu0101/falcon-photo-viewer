//! The Settings association controls and the default-handler prompt.
//!
//! `State::new` installs the Mac rows model at startup. `wire` registers the window callbacks.
//!
//! Readable by others: window setup constructs `State`. The UI rig drives
//! `assoc_apply_ui` and `assoc_remove_ui` with fake registry operations.

use crate::*;

pub(crate) struct State {
    mac_assoc_model: Rc<slint::VecModel<MacAssocRow>>,
}

impl State {
    pub(crate) fn new(app: &MainWindow) -> Self {
        let mac_assoc_model = std::rc::Rc::new(slint::VecModel::<MacAssocRow>::default());
        app.set_mac_assoc_rows(mac_assoc_model.clone().into());
        Self { mac_assoc_model }
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    // ── W1 file associations (process_life.rs): the Settings section's four callbacks.
    // refresh-assoc fires on every Settings OPEN so the checkboxes/buttons mirror the live
    // registry (defaults — finished ON, RAW off — stay untouched while unregistered).
    // v0.9.16 (Round B): + the Mac default-handler rows model, rebuilt by the SAME refresh (and by
    // every Mac assoc action) — one model, VecModel-swapped, empty + inert on Windows.
    let awz = app.as_weak();
    let refresh_shared = shared.clone();
    app.on_refresh_assoc(move || {
        let mam_refresh = &refresh_shared.file_associations.mac_assoc_model;
        #[cfg(target_os = "macos")]
        mam_refresh.set_vec(mac_assoc_rows_build());
        #[cfg(not(target_os = "macos"))]
        let _ = &mam_refresh; // the capture is Mac-only fuel; inert (and warning-free) on Windows
        if let Some(a) = awz.upgrade() {
            let reg = assoc_registered();
            a.set_assoc_registered(reg);
            if reg {
                // Index order == process_life.rs ASSOC_FAMILIES (v0.8.59: +gif/bmp/jxl before raw).
                let st = assoc_family_states();
                a.set_assoc_jpeg(st[0]);
                a.set_assoc_png(st[1]);
                a.set_assoc_tiff(st[2]);
                // v0.8.71: a stale HEIC registration (codec later uninstalled) must not re-check the
                // now-disabled row; the next Apply's gate then cleans the stale registry entries.
                a.set_assoc_heic(st[support::HEIC_FAMILY_IDX] && heic_assoc_available(heic_codec_state()));
                a.set_assoc_webp(st[4]);
                a.set_assoc_gif(st[5]);
                a.set_assoc_bmp(st[6]);
                a.set_assoc_jxl(st[7]);
                a.set_assoc_raw(st[8]);
            }
        }
    });
    file_icons::wire_preference(app, support::assoc_raw_icons);
    let awz = app.as_weak();
    app.on_assoc_apply(move || {
        if let Some(a) = awz.upgrade() {
            assoc_apply_ui(&a, heic_assoc_available(heic_codec_state()), assoc_apply);
        }
    });
    let awz = app.as_weak();
    app.on_assoc_remove(move || {
        if let Some(a) = awz.upgrade() {
            assoc_remove_ui(&a, assoc_remove);
        }
    });
    app.on_assoc_open_defaults(open_default_apps);

    // ── v0.9.16 (Round B assoc): the Mac default-handler actions + the first-launch popup choice.
    // Make-default + the popup route through mac_make_default_family (capture-then-set, v0.9.17 FIX 2
    // = PER UTI: each UTI's incumbent is persisted the FIRST time, never overwritten, never Falcon);
    // Reset restores each UTI to its own captured incumbent via the per-UTI ladder. All rebuild the
    // rows model so the read-back line reflects LaunchServices truth immediately.
    #[cfg(target_os = "macos")]
    {
        let action_shared = shared.clone();
        app.on_mac_assoc_make_default(move |idx| {
            let mam = &action_shared.file_associations.mac_assoc_model;
            mac_make_default_family(idx as usize);
            mam.set_vec(mac_assoc_rows_build());
        });
        let action_shared = shared.clone();
        app.on_mac_assoc_reset(move |idx| {
            let mam = &action_shared.file_associations.mac_assoc_model;
            if !mac_experiment::associations_allowed() { return; }
            let idx = idx as usize;
            let Some((label, exts)) = ASSOC_FAMILIES.get(idx) else { return };
            // v0.9.17 (FIX 2): restore EACH UTI to its OWN captured incumbent. The ladder (pure,
            // unit-tested) runs PER UTI over that UTI's captured id + that UTI's live claimant list:
            // captured-if-installed → Preview-if-claimant → skip that UTI (+ count). A multi-vendor
            // RAW user gets each vendor's app back on its own extension, not one target smeared over
            // all of them.
            // 1.1.0-rc.1 (issue #11 batch, M2 + M3): a UTI is reset only while Falcon is its default,
            // and each successful reset consumes its captured incumbent (`assoc_reset_step`).
            let utis = mac_assoc::resolve_utis(exts);
            let legacy_uti = utis.first().cloned().unwrap_or_default();
            let mut map = support::decode_prev_map(assoc_prev_snapshot()[idx].as_deref(), &legacy_uti);
            let (mut restored, mut skipped, mut first_err) = (0usize, 0usize, 0i32);
            for uti in &utis {
                match support::assoc_reset_step(&mut map, uti, mac_assoc::default_handler(uti).as_deref(),
                    &mac_assoc::all_handlers(uti), |t| mac_assoc::set_default(uti, t)) {
                    Some((_, 0)) => restored += 1,
                    Some((_, st)) => { if first_err == 0 { first_err = st; } }
                    None => skipped += 1,
                }
            }
            support::assoc_prev_store(idx, support::encode_prev_map(&map));
            if first_err == 0 {
                log_event(&format!(
                    "assoc: reset {label} — {restored} UTI(s) restored, {skipped} skipped (no target)"
                ));
            } else {
                log_event(&format!(
                    "assoc: reset {label} — {restored} restored, {skipped} skipped, first error status {first_err}"
                ));
            }
            mam.set_vec(mac_assoc_rows_build());
        });
        let action_shared = shared.clone();
        let awz = app.as_weak();
        app.on_assoc_prompt_choice(move |choice| {
            let mam = &action_shared.file_associations.mac_assoc_model;
            // 1.1.0-rc.1 (issue #11 batch, M4): a test build sets no defaults, so it doesn't claim to.
            if !mac_experiment::associations_allowed() {
                log_event("assoc: first-launch choice ignored (test build)");
                return;
            }
            let families = assoc_prompt_families(choice);
            log_event(&format!(
                "assoc: first-launch choice {choice} ({}) — {} family(ies)",
                match choice {
                    1 => "RAW + JPG/HEIC",
                    2 => "all supported formats",
                    _ => "none (declare-only)",
                },
                families.len()
            ));
            // Every family is set even after one fails (no short circuit).
            #[expect(clippy::unnecessary_fold, reason = "every family is set even after one fails: `all` would stop at the first failure")]
            let all_set = families.iter().fold(true, |all, &fi| mac_make_default_family(fi) && all);
            mam.set_vec(mac_assoc_rows_build());
            // 2026-10-29 (owner): the guide's Apply to all (choice 2; the first-launch popup never
            // stacks with the guide) says it worked, only when every format was set.
            if let Some(a) = awz.upgrade() {
                if choice == 2 && all_set && a.get_welcome_open() {
                    a.set_welcome_assoc_applied(true);
                }
            }
        });
    }
}

// ── v0.9.16 (Round B assoc): the Mac FILE ASSOCIATIONS card's builders ─────────────────────────────

/// Build the Settings card's nine rows from LaunchServices truth: per family, the CURRENT default and
/// whether Reset has a target. READ-BACK (owner choice): the `current` line shows the REPRESENTATIVE
/// UTI's default — exts[0]'s live-resolved UTI → display name via NSWorkspace. One line per family, so
/// the representative extension (the family's primary, e.g. .cr3 for Canon-led RAW, .jpg for JPEG) is
/// the meaningful "what happens when I double-click a typical file of this family" indicator; a
/// per-UTI breakdown would bloat the card, and after Make-default ALL UTIs are Falcon so the
/// representative reads "Falcon" honestly. RESET-ENABLED (v0.9.17 FIX 2): true when the per-UTI ladder
/// yields a target for AT LEAST ONE of the family's UTIs (captured incumbent still installed, or
/// Preview claims that type) — the same per-UTI logic the Reset action runs. Called on every Settings
/// open (refresh-assoc) and after every Mac assoc action.
#[cfg(target_os = "macos")]
fn mac_assoc_rows_build() -> Vec<MacAssocRow> {
    let prev = assoc_prev_snapshot();
    ASSOC_FAMILIES
        .iter()
        .enumerate()
        .map(|(i, (label, exts))| {
            let current_id = mac_assoc::family_current(exts);
            // Language packs (round 2): one message per line; the app's name is a value (macOS
            // gives it in the system's language), and "Falcon" is the product name.
            let current = match current_id.as_deref() {
                Some(id) if id.eq_ignore_ascii_case(FALCON_BUNDLE_ID) => tr_format!("Default: {app}", app = "Falcon"),
                Some(id) => tr_format!("Default: {app}", app = mac_assoc::app_display_name(id)),
                // No per-user preference recorded — the OS falls back to its own pick.
                None => i18n::tr("Default: system default").to_string(),
            };
            let utis = mac_assoc::resolve_utis(exts);
            let legacy_uti = utis.first().cloned().unwrap_or_default();
            let map = support::decode_prev_map(prev[i].as_deref(), &legacy_uti);
            // 1.1.0-rc.1 (issue #11 batch, M2): only a type Falcon is the default for can be reset.
            let reset_enabled = utis.iter().any(|uti| {
                support::assoc_reset_plan(mac_assoc::default_handler(uti).as_deref(),
                    map.get(uti).map(String::as_str), &mac_assoc::all_handlers(uti)).is_some()
            });
            let note = if !mac_experiment::associations_allowed() { i18n::tr("unavailable in test builds") }
                else if reset_enabled { "" } else { i18n::tr("no previous default to restore") };
            MacAssocRow {
                label: (*label).into(),
                current: current.into(),
                reset_enabled,
                note: note.into(),
            }
        })
        .collect()
}

/// Make Falcon the default for one family (the Make-default button AND the first-launch popup both
/// land here). CAPTURE-THEN-SET (owner rule, v0.9.17 FIX 2 = PER UTI): read EACH live-resolved UTI's
/// current default and capture it FIRST-time-only (never overwrite, never Falcon's own id) into the
/// family's per-UTI incumbent map, then set every UTI to Falcon. A multi-vendor RAW user's per-vendor
/// defaults are each preserved so Reset can restore them independently. One greppable log line.
#[cfg(target_os = "macos")]
/// Returns whether every type of the family now opens in Falcon (2026-10-29: the guide's Apply to all
/// says so only when all of them did).
fn mac_make_default_family(idx: usize) -> bool {
    if !mac_experiment::associations_allowed() { return false; }
    let Some((label, exts)) = ASSOC_FAMILIES.get(idx) else { return false };
    let utis = mac_assoc::resolve_utis(exts);
    let legacy_uti = utis.first().cloned().unwrap_or_default();
    let mut map = support::decode_prev_map(assoc_prev_snapshot()[idx].as_deref(), &legacy_uti);
    let mut captured = 0usize;
    for uti in &utis {
        if let Some(cur) = mac_assoc::default_handler(uti) {
            if support::prev_capture_into(&mut map, uti, &cur) {
                captured += 1;
            }
        }
    }
    support::assoc_prev_store(idx, support::encode_prev_map(&map));
    let (ok, err) = mac_assoc::family_set_default(exts, FALCON_BUNDLE_ID);
    if err == 0 && ok > 0 {
        log_event(&format!(
            "assoc: set default {label} -> {FALCON_BUNDLE_ID} ({ok} UTIs, {captured} incumbent(s) captured)"
        ));
        true
    } else {
        log_event(&format!(
            "assoc: set default {label} FAILED ({ok} UTIs set, first status {err})"
        ));
        false
    }
}

/// Settings' Update / Add to Open With, the welcome guide's Apply to all and the update prompt's
/// Update, as ONE body the rig tests drive with a fake `apply` (the `file_icons::wire_preference`
/// seam). It applies the checkbox properties, which `refresh-assoc` loads from the registry.
/// 1.1.0-rc.1 (issue #11): a successful apply also cancels a waiting update prompt — photos now open
/// in this exe, so the prompt must not open after the guide that offered Apply to all closes.
pub(crate) fn assoc_apply_ui(a: &MainWindow, heic_avail: bool, apply: impl FnOnce(&[bool], bool) -> std::io::Result<()>) {
    // Index order == process_life.rs ASSOC_FAMILIES (v0.8.59: +gif/bmp/jxl before raw).
    let mut on = [
        a.get_assoc_jpeg(),
        a.get_assoc_png(),
        a.get_assoc_tiff(),
        a.get_assoc_heic(),
        a.get_assoc_webp(),
        a.get_assoc_gif(),
        a.get_assoc_bmp(),
        a.get_assoc_jxl(),
        a.get_assoc_raw(),
    ];
    // v0.8.71: no codec → HEIC never registers (and a previously-registered HEIC family's
    // entries are REMOVED by this apply — the unchecked-family cleanup path). The property
    // is already false (boot force + the row's disable), so this gate is belt-and-braces.
    // 1.1.0-rc.1 (A5): `heic_avail` is false only for a DEFINITE absence.
    support::gate_heic(&mut on, heic_avail);
    match apply(&on, a.get_distinct_raw_icons()) {
        Ok(()) => {
            a.set_assoc_registered(true);
            a.set_assoc_status("".into());
            a.set_update_prompt_armed(false);
            // 2026-10-29 (owner: the guide's Apply to all gave no feedback): while the guide is open
            // only its Apply to all can apply (Settings and the update prompt never stack with it), so
            // its button now says it worked until the guide closes.
            if a.get_welcome_open() {
                a.set_welcome_assoc_applied(true);
            }
            log_event(&format!("assoc: registered/updated (families {on:?})"));
        }
        Err(e) => {
            a.set_assoc_status(tr_format!("Couldn't write the registration: {error}", error = e).into());
            log_event(&format!("assoc: register FAILED: {e}"));
        }
    }
}

/// Settings' Remove, as ONE body the rig tests drive with a fake `remove` (the registry delete).
/// 1.1.0-rc.1 (review R2): it also cancels a waiting update prompt — photos no longer open in Falcon,
/// so there is nothing to update (`support::update_prompt`), and the prompt must not open after the
/// Settings panel the guide closed into.
pub(crate) fn assoc_remove_ui(a: &MainWindow, remove: impl FnOnce()) {
    remove();
    a.set_assoc_registered(false);
    a.set_assoc_status("".into());
    a.set_update_prompt_armed(false);
    log_event("assoc: removed");
}

#[cfg(test)]
#[path = "file_associations_tests.rs"]
mod tests;
