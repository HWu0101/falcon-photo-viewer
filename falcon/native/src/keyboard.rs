//! The keyboard binding editor and the Escape and printable-key dispatchers.
//! `wire` registers the callbacks. Startup publishes the existing binding maps and models.
//!
//! Readable by others: `keymap`, `keybind_model` and `basic_model` are shared with startup
//! and settings persistence; the macOS menu snapshot (`frame_control`) also reads `keymap`. `capturing`, `bind_conflict` and `basics_snap` also serve
//! shutdown's staged-edit revert. Reset uses `Shared::save_settings_next_tick`.

use crate::*;


pub(crate) struct State {
    pub(crate) keymap: Rc<RefCell<HashMap<String, String>>>,
    pub(crate) capturing: Rc<RefCell<Option<String>>>,
    pub(crate) keybind_model: Rc<slint::VecModel<KeybindRow>>,
    pub(crate) basic_model: Rc<slint::VecModel<KeybindRow>>,
    pub(crate) bind_conflict: Rc<RefCell<Option<(String, String)>>>,
    pub(crate) basics_snap: Rc<RefCell<Vec<(String, String)>>>,
}

impl State {
    pub(crate) fn new() -> Self {
        // key rebinding (action id → key) + the action currently capturing a new key
        let keymap: Rc<RefCell<HashMap<String, String>>> = Rc::new(RefCell::new(HashMap::new()));
        let capturing: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let keybind_model = Rc::new(slint::VecModel::<KeybindRow>::default());
        // v0.8.65 (C3/H4): the BASIC SHORTCUTS rows (same shape/machinery as keybind_model) + the one
        // live capture-collision — (action id, inline message) — the J5-3 fix renders at that row.
        let basic_model = Rc::new(slint::VecModel::<KeybindRow>::default());
        let bind_conflict: Rc<RefCell<Option<(String, String)>>> = Rc::new(RefCell::new(None));
        let basics_snap: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));
        Self {
            keymap, capturing, keybind_model, basic_model, bind_conflict, basics_snap,
        }
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    // Esc: hide a shown hover preview → close the newest floating EXIF panel → cancel a key
    // capture → exit immersive → else close any open popup.
    let awz = app.as_weak();
    let owners_esc = shared.clone(); // v1.0.0-rc (item 31, h1): the fifth rung's one side effect
    app.on_escape_pressed(move || {
        let fe_esc = &owners_esc.photo_details.float_exif;
        let cap_e = &owners_esc.keyboard.capturing;
        let km_e = &owners_esc.keyboard.keymap;
        let kbm_e = &owners_esc.keyboard.keybind_model;
        let bbm_e = &owners_esc.keyboard.basic_model;
        let exit_immersive_from_escape = |app: &MainWindow| owners_esc.exit_immersive_from_escape(app);
        let roll_esc = &owners_esc.library.roll; // stage 5, choosing: the Library's Escape ends the roll's selection
        if let Some(a) = awz.upgrade() {
            // ── v0.8.159 (B2 mechanism 6, OWNER RULING Q19): "Esc closes the MOST RECENTLY OPENED
            // floating panel before Esc does anything else." The list is kept in open order, so
            // "most recently opened" is `pop()`.
            //
            // THE ORDER AT TIP, and where this now sits (the enumeration the spec asked for):
            //   0. v1.0.0-rc (item 31, sheet 2.5h h1): the Review panel's HOVER PREVIEW  ← newer
            //      — it appeared last, it is under the pointer, and the Slint half of this ladder
            //      states its own principle as "literally the reverse of the markup's mount order".
            //      THIS NARROWS RULING Q19 BY ONE RUNG and the narrowing is flagged, in
            //      `support::EscRoute::HidePreview`'s own doc and in the round record's §C.11.
            //   0b. the newest floating EXIF panel                                ← was 0
            //   1. cancel a live key capture (Settings → Controls rebinding)
            //   2. exit immersive
            //   3. the popup cascade (settings · loading · ctx · sel-ctx · sort · row-menu ·
            //      row-list · notif · the Folders panel), through `support::any_popup_open`
            //   4. a pending bulk ask (Esc = No)
            //   5. clear the transient selection, on the bare browse view only
            //
            // ONE DEVIATION FROM "before anything else", REPORTED RATHER THAN TAKEN SILENTLY: the
            // arm yields to `modal-open`. v0.8.160 (R1) makes that deviation true by construction
            // rather than by assertion: the panels' `for` is mount-gated on `!modal-open`, so while
            // a sheet is up there is NO PANEL for this arm to close — v0.8.159's claim that a sheet
            // "paints above" them was the finding, not the fact. The capture funnel is inside a
            // modal (the Settings sheet) and is therefore covered by the same term. Everything the
            // owner's sentence is actually ranked against — the menus, immersive, the selection —
            // is BELOW this arm.
            // The three exclusive arms are ONE decision (support::esc_route) rather than three
            // hand-ordered `if`s, so the ORDER itself has a differential test instead of living
            // only in the comment above (L27: one dispatch point).
            let route = support::esc_route(
                a.get_modal_open(),
                fe_esc.borrow().len(),
                cap_e.borrow().is_some(),
                a.get_immersive(),
                // v1.0.0-rc (item 31): the PUBLISHED shown flag — the STEP's, and the step writes
                // it ONE TICK BEHIND THE MOUNT. The mount reads TWO properties
                // (`sel-preview-shown && hover-preview-live`), so a popup takes the card down in
                // the SAME FRAME while this flag stays true until the next tick, and an Esc
                // arriving inside that window (16 ms in the motion posture the click itself arms)
                // is consumed as `HidePreview` rather than passed through to the menu it was aimed
                // at. Harmless — the popup has already taken the card down, and the next tick
                // clears the flag — but it is not "never". [09-07, skeptic A Y7: this said "Esc
                // hides it" can NEVER be true of a card that is not on screen; A drove the state
                // and it is reachable.] The second half of the old sentence stands: the flag
                // cannot become false while a card IS on screen, because this step is its only
                // writer and it publishes the picture and the flag in the same breath.
                a.get_sel_preview_shown(),
            );
            if route == support::EscRoute::HidePreview {
                // The step owns the state machine; Esc only says that it happened. Consumed, never
                // passed through: a pass-through would fall to `Cascade` and clear the
                // photographer's transient selection when they meant to dismiss a picture.
                owners_esc.dismiss_hover_preview();
                return;
            }
            if route == support::EscRoute::FloatExif {
                owners_esc.pop_floating_panel_for_escape();
                return;
            }
            if route == support::EscRoute::CancelCapture {
                *cap_e.borrow_mut() = None;
                a.set_capture_armed(false); // v0.8.65 (C3/H4): release the FocusScope capture funnel
                kbm_e.set_vec(keybind_rows(&km_e.borrow(), &None, &None));
                bbm_e.set_vec(basic_rows(&km_e.borrow(), &None, &None));
                return;
            }
            if route == support::EscRoute::ExitImmersive {
                exit_immersive_from_escape(&a);
            } else {
                // Rungs 3 and 4 (the seven popups, then a pending question) are one function, `escape_popups_then_ask`,
                // shared with the Library's own Escape (`roll_view::choice::escape`, the key ladder's `library-escape`).
                // Stage 5, choosing: while the Library is shown the same ladder ends the ROLL's selection, never the
                // hidden photo view's (this arm is reached there only past a key capture's own rung).
                if a.get_library_mounted() {
                    roll_view::choice::escape(&a, roll_esc);
                    return;
                }
                if escape_popups_then_ask(&a) {
                    return;
                }
                // …and ONLY then, on the bare browse view, Esc clears the selection (owner ruling
                // Q6/Q11). Immersive already returned above. Compare is excluded explicitly: it is
                // not a panel flag, so without this term an Esc inside compare with no popups open
                // would destroy a selection instead of doing compare's own work (addendum A-2).
                // With the Review panel OPEN the nested × is right in front of the user, so Esc
                // stays panel work there — the selection survives, exactly as ruled.
                // v0.8.132 (J16 (e)): …through `support::esc_clears_selection`, whose three terms
                // have differential rows of their own now rather than living only in this comment.
                if support::esc_clears_selection(false, a.get_compare(), a.get_sel_open()) {
                    a.invoke_clear_selection();
                }
            }
        }
    });

    // begin capturing a new key for the given action id (CONTROLS rows always; BASIC rows while the
    // section's Edit mode is unlocked — the Slint TouchArea gates that). Arming raises the
    // FocusScope's capture funnel (capture-armed) so special keys route to key-typed as tokens.
    let awz_r = app.as_weak();
    let rebind = shared.clone();
    app.on_rebind(move |action| {
        let cap_r = &rebind.keyboard.capturing;
        let km_r = &rebind.keyboard.keymap;
        let kbm_r = &rebind.keyboard.keybind_model;
        let bbm_r = &rebind.keyboard.basic_model;
        let cf_r = &rebind.keyboard.bind_conflict;
        *cap_r.borrow_mut() = Some(action.to_string());
        *cf_r.borrow_mut() = None; // a fresh capture clears a stale inline collision warning
        kbm_r.set_vec(keybind_rows(&km_r.borrow(), &cap_r.borrow(), &None));
        bbm_r.set_vec(basic_rows(&km_r.borrow(), &cap_r.borrow(), &None));
        if let Some(a) = awz_r.upgrade() {
            a.set_capture_armed(true);
        }
    });

    // v0.8.77 (owner, two-mode BASIC section): Edit pressed — snapshot the basics' bindings so
    // Cancel (and, since v0.8.78, ANY other Settings-close while still mid-edit) can honestly
    // revert. The VIEW→EDIT flip itself is Slint-side (basics-edit). The state also shares
    // `basics_snap` with on_settings_closed below.
    let basics_unlocked = shared.clone();
    app.on_basics_unlocked(move || {
        let km_bu = &basics_unlocked.keyboard.keymap;
        let snap_bu = &basics_unlocked.keyboard.basics_snap;
        *snap_bu.borrow_mut() = basics_snapshot(&km_bu.borrow());
    });

    // N22 (UI half): closing Settings by ANY path (gear, Esc, click-away) abandons a still-armed
    // rebind capture and clears its "press a key…" row state — otherwise the list re-opens still
    // "listening" (the keymap itself was already protected by the settings-open gate in on_key_typed).
    // v0.8.65 (C3): it also re-locks the BASIC SHORTCUTS section and clears any inline collision
    // warning, so a re-opened panel always starts read-only and clean.
    // v0.8.78 (audit FIX, contract asymmetry): a v0.8.65-era comment here used to document the
    // re-lock as explicitly WITHOUT revert. That made a dismiss gesture (Esc / gear / click-away)
    // silently KEEP — and persist, via the ~1 s periodic save — whatever basics rebinds were
    // live-committed mid-edit, contradicting the honest-Cancel contract the new Save/Cancel
    // affordance advertises. If `basics-edit` is still true when Settings closes, this now runs
    // the SAME `revert_basics_edit` body Cancel uses; otherwise it keeps the original CONTROLS-only
    // capture/warning cleanup. Explicit Save (`on_basics_locked`) remains the only commit path.
    let awz_sc = app.as_weak();
    let settings_closed = shared.clone();
    app.on_settings_closed(move || {
        let cap_sc = &settings_closed.keyboard.capturing;
        let km_sc = &settings_closed.keyboard.keymap;
        let kbm_sc = &settings_closed.keyboard.keybind_model;
        let bbm_sc = &settings_closed.keyboard.basic_model;
        let cf_sc = &settings_closed.keyboard.bind_conflict;
        let snap_sc = &settings_closed.keyboard.basics_snap;
        if let Some(a) = awz_sc.upgrade() {
            if a.get_basics_edit() {
                revert_basics_edit(&a, km_sc, snap_sc, cap_sc, cf_sc, kbm_sc, bbm_sc);
            } else {
                let had_cap = cap_sc.borrow_mut().take().is_some();
                let had_warn = cf_sc.borrow_mut().take().is_some();
                if had_cap || had_warn {
                    kbm_sc.set_vec(keybind_rows(&km_sc.borrow(), &None, &None));
                    bbm_sc.set_vec(basic_rows(&km_sc.borrow(), &None, &None));
                }
                a.set_capture_armed(false);
            }
            a.set_basics_edit(false);
        }
    });

    // v0.8.65 (C3/H4): the BASIC section's Save button — re-lock is Slint-side (basics-edit flips);
    // Rust abandons a still-armed capture + clears the inline warning. The bindings themselves are
    // already live in the keymap — the ~1 s periodic save (build_settings serializes the whole map)
    // is the commit, the same path every CONTROLS rebind rides.
    let awz_bl = app.as_weak();
    let basics_locked = shared.clone();
    app.on_basics_locked(move || {
        let cap_bl = &basics_locked.keyboard.capturing;
        let km_bl = &basics_locked.keyboard.keymap;
        let kbm_bl = &basics_locked.keyboard.keybind_model;
        let bbm_bl = &basics_locked.keyboard.basic_model;
        let cf_bl = &basics_locked.keyboard.bind_conflict;
        let had_cap = cap_bl.borrow_mut().take().is_some();
        let had_warn = cf_bl.borrow_mut().take().is_some();
        if had_cap || had_warn {
            kbm_bl.set_vec(keybind_rows(&km_bl.borrow(), &None, &None));
            bbm_bl.set_vec(basic_rows(&km_bl.borrow(), &None, &None));
        }
        if let Some(a) = awz_bl.upgrade() {
            a.set_capture_armed(false);
        }
    });

    // v0.8.77 (owner): Cancel — restore the Edit-press snapshot (basics ids only; a CONTROLS
    // rebind from the same visit is untouched), abandon a still-armed capture + inline warning,
    // refresh both row models + the live dispatch tokens. The restored map rides the same ~1 s
    // periodic save (build_settings) as every rebind — no separate persistence path.
    // v0.8.78: the EDIT→collapse flip is Slint-side (root.basics-edit = false right after this
    // callback fires) — closing Settings mid-edit no longer diverges from this path: it now runs
    // the SAME `revert_basics_edit` body (see on_settings_closed above). The two callbacks only
    // differ in WHO flips `basics-edit` back to false afterward (Slint here, Rust there).
    let awz_bc = app.as_weak();
    let basics_cancelled = shared.clone();
    app.on_basics_cancelled(move || {
        let cap_bc = &basics_cancelled.keyboard.capturing;
        let km_bc = &basics_cancelled.keyboard.keymap;
        let kbm_bc = &basics_cancelled.keyboard.keybind_model;
        let bbm_bc = &basics_cancelled.keyboard.basic_model;
        let cf_bc = &basics_cancelled.keyboard.bind_conflict;
        let snap_bc = &basics_cancelled.keyboard.basics_snap;
        if let Some(a) = awz_bc.upgrade() {
            revert_basics_edit(&a, km_bc, snap_bc, cap_bc, cf_bc, kbm_bc, bbm_bc);
        }
    });

    // v0.8.65 (C3/H4): "Reset to defaults" for the BASIC section only (unlocked mode). Token
    // defaults can never collide with a CONTROLS binding (captures there are printable-only), so
    // this needs no conflict pass — it just restores the table and refreshes the dispatch tokens.
    let awz_rs = app.as_weak();
    let reset_basic_binds = shared.clone();
    app.on_reset_basic_binds(move || {
        let cap_rs = &reset_basic_binds.keyboard.capturing;
        let km_rs = &reset_basic_binds.keyboard.keymap;
        let kbm_rs = &reset_basic_binds.keyboard.keybind_model;
        let bbm_rs = &reset_basic_binds.keyboard.basic_model;
        let cf_rs = &reset_basic_binds.keyboard.bind_conflict;
        {
            let mut km = km_rs.borrow_mut();
            for (id, _, d) in BASIC_ACTIONS {
                km.insert(id.to_string(), d.to_string());
            }
        }
        *cap_rs.borrow_mut() = None;
        *cf_rs.borrow_mut() = None;
        kbm_rs.set_vec(keybind_rows(&km_rs.borrow(), &None, &None));
        bbm_rs.set_vec(basic_rows(&km_rs.borrow(), &None, &None));
        if let Some(a) = awz_rs.upgrade() {
            a.set_capture_armed(false);
            refresh_basic_keys(&a, &km_rs.borrow());
            // v0.8.137 (W3, found while auditing the chip family): THIS IS A THIRD SITE, and
            // `refresh_menu_shortcuts`'s own doc denied there was one ("both callers are exactly the
            // two moments a binding can change... no third site to remember"). It became one at
            // v0.8.120, when `sc-delete` moved off the platform constant onto the LIVE keymap: this
            // handler rewrites every BASIC binding — `delete` among them — and refreshed only the
            // dispatch tokens. Rebind "Delete photo…" to End, then press Reset here, and the context
            // menu kept teaching "End" for a key that was `Del` again, until some unrelated rebind
            // happened to refresh it. The chip family this wave adds to is exactly the thing that
            // was stale, so it is fixed here rather than recorded.
            support::refresh_menu_shortcuts(&a, &km_rs.borrow());
        }
    });

    // ── v0.8.156 (C3, owner ruling Q8+Q32): the CONTROLS section's "Reset to defaults" ──
    // The BASIC pill's twin, and deliberately its SHAPE too: one click restores the table (that
    // pill confirms nothing, so neither does this one), the bindings commit LIVE like every rebind
    // in this section, and no staged Edit/Save/Cancel layer is introduced (none was ordered, and
    // CONTROLS has no Edit mode to stage into).
    //
    // MID-CAPTURE (L18 — every way of leaving a state has to mean something): a row may be sitting
    // on "Press a key…" when this is pressed, including a BASIC row while that section is unlocked.
    // The capture is ABANDONED here, exactly as the BASIC pill abandons it: a reset that left the
    // funnel armed would bind the user's very next keystroke onto a row he had just restored — the
    // v0.8.65-era N22 stranding, re-created by a new control. `capture-armed` goes down with it, so
    // the FocusScope stops forwarding special keys as capture tokens, and both row models are
    // rebuilt with `capturing = None` so no keycap keeps saying "Press a key…".
    //
    // The restore table + its one honest warn live in `support::reset_cull_binds` (unit-tested
    // there, including the reachable BASIC-duplicate edge this pill can create).
    let awz_cr = app.as_weak();
    let reset_cull_binds = shared.clone();
    app.on_reset_cull_binds(move || {
        let cap_cr = &reset_cull_binds.keyboard.capturing;
        let km_cr = &reset_cull_binds.keyboard.keymap;
        let kbm_cr = &reset_cull_binds.keyboard.keybind_model;
        let bbm_cr = &reset_cull_binds.keyboard.basic_model;
        let cf_cr = &reset_cull_binds.keyboard.bind_conflict;
        let warn = support::reset_cull_binds(&mut km_cr.borrow_mut());
        *cap_cr.borrow_mut() = None;
        *cf_cr.borrow_mut() = warn;
        kbm_cr.set_vec(keybind_rows(&km_cr.borrow(), &None, &cf_cr.borrow()));
        bbm_cr.set_vec(basic_rows(&km_cr.borrow(), &None, &cf_cr.borrow()));
        if let Some(a) = awz_cr.upgrade() {
            a.set_capture_armed(false);
            // The v0.8.137 lesson, in the other section: `refresh_menu_shortcuts` publishes
            // rotcw / rotccw / zoom / info / full AND the Review panel's empty-state hints (which
            // name flag / reject / the rating keys) — all CONTROLS ids this just rewrote. Skipped,
            // every one of those surfaces would teach the key the user had before pressing Reset.
            // `refresh_basic_keys` is deliberately NOT called: the FocusScope's dispatch properties
            // carry BASIC bindings only, and this pill never writes one.
            support::refresh_menu_shortcuts(&a, &km_cr.borrow());
        }
        // L12 (persist at the moment the state changes): the keymap rides `build_settings`, whose
        // periodic flush is 60 ticks away at an arbitrary phase — and at the 8 Hz idle rate an open
        // Settings sheet can sit well past a second between flushes. Arming the counter makes the
        // NEXT tick write it, through the same choke point (and the same unchanged-JSON dedup), so
        // a reset survives a hard kill instead of depending on how long the user then lingers.
        reset_cull_binds.save_settings_next_tick();
    });

    // a printable key was pressed: assign it (capture mode) or dispatch its hotkey.
    let awz = app.as_weak();
    let key_typed = shared.clone();
    app.on_key_typed(move |text, repeat| {
        let cap_k = &key_typed.keyboard.capturing;
        let km_k = &key_typed.keyboard.keymap;
        let kbm_k = &key_typed.keyboard.keybind_model;
        let bbm_k = &key_typed.keyboard.basic_model;
        let cf_k = &key_typed.keyboard.bind_conflict;
        let ss_k = &key_typed.review_selection.select_set; // v0.8.130 (W2-2): the bulk gate's count
        let bulk_apply_k = |op, targets: &[usize]| key_typed.apply_bulk_mark(op, targets);
        let bulk_rate_k = |stars, clears, via| key_typed.request_bulk_rate(stars, clears, via);
        let pms_key = &key_typed.photo_details.panel_min_seen; // v0.8.98: …and its RECOVERY arm must not bank a memory
        let roll_k = &key_typed.library.roll; // stage 5: the Library's mark keys
        let np_k = &key_typed.notices.pending;
        let text = text.to_string();
        // Accept only a SINGLE non-control character (B18): Enter/Tab/Backspace etc. carry
        // non-empty text and would otherwise be captured as a binding or dispatched. SPACE is
        // reserved for the compare-mode pin-toggle (#7) — excluding it here means the raw " " can't
        // be bound to a cull action, so the compare Space intercept can never silently swallow a
        // rebind (audit). v0.8.65 (C3/H4): the FocusScope's capture funnel additionally forwards
        // special keys as their canonical TOKENS ("Left"/"Tab"/"Space"/…) while a rebind is
        // listening — tokens are capture-only (onto BASIC rows), never dispatched here.
        let one_char = {
            let mut it = text.chars();
            match (it.next(), it.next()) {
                (Some(c), None) => Some(c),
                _ => None,
            }
        };
        let is_single_char = one_char.is_some_and(is_bindable_char);
        // v0.8.66 (C3 audit): a single Private-Use char is a special key the FocusScope's `key-token`
        // does NOT canonicalize (Up/Down, PageUp/Down, Insert, F-keys). It rides the capture funnel
        // RAW and its is_control() is FALSE, so without this it would pass the printable gate and BIND
        // — silent, persisted, rendered as tofu, and it hijacks Up/grid nav. Let it PAST the gate here
        // (so the capture branch can REFUSE it with a warning); dispatch never matches it (no valid
        // binding is ever a PUA char after this fix), so normal-key dispatch is unchanged.
        let is_pua = one_char.is_some_and(is_pua_char);
        let is_token = BASIC_TOKENS.contains(&text.as_str());
        if !is_single_char && !is_token && !is_pua {
            return;
        }
        let capturing_action = cap_k.borrow().clone();
        if let Some(action) = capturing_action {
            // N22) a rebind is only armable from the open Settings panel. If Settings was closed while a
            // capture was still armed (via the gear/loading toggle, not Esc), ABANDON it — otherwise the
            // next printable key pressed on the stage (e.g. 'x' to reject) would be silently rebound to the
            // captured action AND stripped from its real action, breaking cull hotkeys with no feedback.
            if awz.upgrade().is_none_or(|a| !a.get_settings_open()) {
                *cap_k.borrow_mut() = None;
                if let Some(a) = awz.upgrade() {
                    a.set_capture_armed(false);
                }
                return;
            }
            // Tokens bind only the BASIC rows — the CONTROLS section keeps its printable-char
            // contract ("kept to printable chars so capture / compare / display all stay trivial").
            // A special key pressed while a CONTROLS row is listening is simply ignored (the row
            // keeps listening), mirroring how control keys never reached its capture before.
            if is_token && !is_basic_action(&action) {
                // v0.8.120 (design-sweep Y51/Y62): the refusal SAYS SO, through the same J5-3 warn
                // plumbing the PUA arm eleven lines below already uses. This branch was a bare
                // `return`: pressing Space (the single most-requested cull binding), Tab, Del,
                // Backspace or any arrow/Home/End while a CONTROLS row was listening did literally
                // nothing visible — the keycap kept saying "Press a key…" for ever and the app
                // never said why, while the identical gesture with ↑ explained itself. Same shape
                // as that arm: the bind never commits, the row keeps LISTENING (capture stays
                // armed) so the next valid key binds immediately, and both row models refresh so
                // the inline line renders. The message names the section that DOES take these keys.
                // v0.8.121 (Round-B fix F7 = audit A11, L17): the old sentence — "<key> is a basic
                // shortcut — rebind it under BASIC SHORTCUTS" — named a recovery that does not
                // exist. The gate is on the KEY CLASS, never on the binding, so freeing Space under
                // BASIC SHORTCUTS changes nothing: the same refusal fires again, and the section it
                // points at does not contain the cull action the user is binding. The sibling
                // refusal in this same warn slot ("<key> is taken by “{holder}”") DOES have that
                // recovery, which is exactly what primes the fruitless round trip. State the hard
                // limit and what to press instead. Composed in support beside `selection_empty_hints`
                // FROM `BASIC_TOKENS`, so the sentence and the list cannot drift.
                *cf_k.borrow_mut() = Some((
                    action.clone(),
                    support::reserved_token_refusal(BASIC_TOKENS),
                ));
                kbm_k.set_vec(keybind_rows(&km_k.borrow(), &cap_k.borrow(), &cf_k.borrow()));
                bbm_k.set_vec(basic_rows(&km_k.borrow(), &cap_k.borrow(), &cf_k.borrow()));
                return;
            }
            // v0.8.66 (C3 audit): a Private-Use special key (Up/Down, PageUp/Down, Insert, F-keys —
            // whatever `key-token` doesn't canonicalize) can't be bound: it renders as tofu and would
            // shadow real navigation. REFUSE it through the J5-3 warn plumbing — the bind never
            // commits and the inline line explains why — but keep the row LISTENING (capture stays
            // armed) so the user can immediately press a valid key. `pretty_key` isn't used: the char
            // has no keycap, so the message is generic.
            if is_pua {
                *cf_k.borrow_mut() =
                    Some((action.clone(), i18n::tr("That key can't be bound here").to_string()));
                kbm_k.set_vec(keybind_rows(&km_k.borrow(), &cap_k.borrow(), &cf_k.borrow()));
                bbm_k.set_vec(basic_rows(&km_k.borrow(), &cap_k.borrow(), &cf_k.borrow()));
                return;
            }
            // v0.8.65 (C3, the J5-3 fix): a collision with ANY existing binding (either section) no
            // longer silently clears the other action — refuse the bind, end the capture, and show
            // an INLINE warning at the captured row. The user resolves it by rebinding the holder.
            if let Some(holder) = capture_conflict(&km_k.borrow(), &action, &text) {
                *cap_k.borrow_mut() = None;
                *cf_k.borrow_mut() =
                    Some((action.clone(), tr_format!("{key} is taken by “{holder}”", key = pretty_key(&text), holder = holder)));
                kbm_k.set_vec(keybind_rows(&km_k.borrow(), &None, &cf_k.borrow()));
                bbm_k.set_vec(basic_rows(&km_k.borrow(), &None, &cf_k.borrow()));
                if let Some(a) = awz.upgrade() {
                    a.set_capture_armed(false);
                }
                return;
            }
            km_k.borrow_mut().insert(action, text.clone());
            *cap_k.borrow_mut() = None;
            *cf_k.borrow_mut() = None;
            kbm_k.set_vec(keybind_rows(&km_k.borrow(), &None, &None));
            bbm_k.set_vec(basic_rows(&km_k.borrow(), &None, &None));
            if let Some(a) = awz.upgrade() {
                a.set_capture_armed(false);
                refresh_menu_shortcuts(&a, &km_k.borrow()); // v0.8.28: keep the menu peeks in sync after a rebind
                refresh_basic_keys(&a, &km_k.borrow()); // v0.8.65: the FocusScope dispatch arms read these
            }
            return;
        }
        if is_token {
            return; // tokens are capture-only — normal-mode special keys dispatch in the FocusScope
        }
        let action = km_k
            .borrow()
            .iter()
            .find(|(_, v)| v.as_str() == text)
            .map(|(k, _)| k.clone());
        if let (Some(a), Some(app)) = (action, awz.upgrade()) {
            // Fix round 2 (`F14-input-1`): a held star, flag or reject key marks once — the system's
            // key repeat must not flip the mark on and off (here, before an open menu's row can be
            // pressed by it too). Every other action repeats as before.
            if support::key_repeat_ignored(a.as_str(), repeat) { return; }
            if app.invoke_menu_action(a.as_str().into(), true) { return; }
            // Don't dispatch cull hotkeys while a popup is open — e.g. typing a number into
            // the custom-fps field (unfocused, or after its clear-focus) must not rate (B9).
            // The confirm modal also swallows them so a stray key can't slip past it.
            // (v0.8.13: reads the ONE ui.rs `modal-open` predicate — no Rust-side twin.)
            //
            // v0.9.67 (OWNER RULING 08-08 (ii)): …with ONE narrow exception, the fullscreen action.
            // `welcome-open` is a term in `modal-open`, so the rebindable "full" key (default F) was
            // inert on the welcome screen exactly like F11 and ⌃⌘F were. The gate it reads instead
            // is `modal-open-fs` — the SAME predicate the .slint arms now read, defined in .slint as
            // `modal-open` minus welcome, so the three doors into one action cannot disagree (L26).
            // Every other action still reads `modal-open` verbatim.
            let blocked = if a.as_str() == "full" {
                app.get_modal_open_fs()
            } else if a.as_str() == "zoom" {
                // v1.0.6: the Fit key is inspection, so it reads the inspection gate (dialogs and the
                // welcome guide), not the unfinished-boundary wait `modal-open` adds.
                app.get_inspection_blocked()
            } else {
                app.get_modal_open()
            };
            if blocked {
                // Mac field diagnostic (2026-09-25): in the full04-3 log one F reached this handler
                // route as plain "f" and nothing happened, with no line saying why. Name the gate
                // that refused the full-screen key; never the key itself.
                #[cfg(target_os = "macos")]
                if a.as_str() == "full" {
                    log_event(&format!(
                        "full-screen key refused: settings={} speed={} confirm={} export={} rotation={} display={} association={} opening={}",
                        app.get_settings_open(),
                        app.get_loading_open(),
                        app.get_confirm_kind(),
                        app.get_export_open(),
                        app.get_rot_reminder_open(),
                        app.get_display_del_confirm(),
                        app.get_assoc_prompt_open(),
                        // `modal-open-fs`'s opening term: the opened photo isn't on screen yet.
                        app.get_opening_photo() && !app.get_photo_ready()
                    ));
                }
                return;
            }
            // In the Library, after the same binding lookup, held-key rule and gates as here: [`library_action`].
            if app.get_library_mounted() {
                library_action(&app, roll_k, np_k, a.as_str());
                return;
            }
            match a.as_str() {
                // v0.8.37 (FIX B): the KEYBOARD number keys toggle — pressing the shot's CURRENT
                // rating key clears it to 0, when the "Press current rating again to clear" setting
                // is on. `invoke_set_rating` still runs the one cull choke point (undo push + chip
                // flash + panel sync).
                //
                // v0.8.131 (JV2) — THE OLD COMMENT WAS FALSE. It claimed the star SURFACES (the
                // EXIF card, the immersive card, the context-menu row) "keep plain set semantics".
                // They do not: every one of them sends `rating == N ? 0 : N` and has always cleared
                // on a re-press (hud.slint:305-309, main_window.slint:8284-8288). What is unique to
                // the keyboard path is that its clear is USER-SETTABLE — the stars ignore the
                // setting and always toggle. That difference is real and is why `bulk_rate_request`
                // takes `re_press_clears` from its invoker rather than reading the setting itself.
                "rate1" | "rate2" | "rate3" | "rate4" | "rate5" => {
                    let pressed = a.as_str()["rate".len()..].parse::<i32>().unwrap_or(0);
                    // v0.8.130 (W2-2, owner ruling N1) / v0.8.135 (W1, the owner's supersession of
                    // it): with a selection alive — panel open or not — the digit asks about the
                    // WHOLE selection instead. When it is not armed the key falls through to
                    // today's single-photo semantics SILENTLY (that is not a refusal, A-3, so it
                    // gets no toast), and the gate logs its three terms so the fall-through is
                    // diagnosable from the log rather than only from the screen.
                    if bulk_armed(&app, ss_k) {
                        // v0.8.131 (F-P6 rule 2): the digit hands the user's OWN same-key-clear
                        // setting to the one direction decision — the star click's `true` and this
                        // are the only two answers that exist, and they meet in `bulk_rate_target`.
                        bulk_rate_k(pressed, app.get_same_key_clear(), support::BulkArmSource::Keys);
                        return;
                    }
                    let target = support::same_key_clear_target(pressed, app.get_rating(), app.get_same_key_clear());
                    app.invoke_set_rating(target);
                }
                "rate0" => {
                    if bulk_armed(&app, ss_k) {
                        bulk_rate_k(0, app.get_same_key_clear(), support::BulkArmSource::Keys);
                        return;
                    }
                    app.invoke_set_rating(0)
                }
                "flag" => {
                    if bulk_armed(&app, ss_k) {
                        bulk_apply_k(BulkOp::Toggle(MARK_FLAG), &support::bulk_targets(&ss_k.borrow()));
                        return;
                    }
                    app.invoke_set_flag(!app.get_flagged())
                }
                "reject" => {
                    if bulk_armed(&app, ss_k) {
                        bulk_apply_k(BulkOp::Toggle(MARK_REJECT), &support::bulk_targets(&ss_k.borrow()));
                        return;
                    }
                    app.invoke_set_reject(!app.get_rejected())
                }
                // v0.8.131 (J7 / JV5): `u` joins the bulk family while armed — the plural of
                // clear_mark, one grouped undo, one counted toast, and its targets captured the
                // same way P and X capture theirs.
                "unflag" => {
                    if bulk_armed(&app, ss_k) {
                        bulk_apply_k(BulkOp::Clear, &support::bulk_targets(&ss_k.borrow()));
                        return;
                    }
                    app.invoke_clear_mark()
                }
                "nextunrated" => app.invoke_next_unrated(),
                "compare" => app.invoke_toggle_compare(),
                // v0.8.92 (L25) / v0.8.93 (ruling 1): with the panel ON the i key toggles
                // EXPANDED ⇄ MINIMIZED and by the action enum's TYPE can never turn it off. With the
                // panel FULLY-OFF it is no longer a dead key: the first press ARMS the bottom-right
                // corner reveal (the same transient stub the hover zone shows, same linger, same
                // fade) and a second press while that stub is up restores ON + EXPANDED. Both live in
                // operation_notices::apply_info_key — ONE dispatch body, shared with the rig test. v0.8.98: the
                // recovery arm reseeds `panel_min_seen` like every other recovery route.
                // v0.8.93 (ruling 1): the i key ARMS the fully-off stub's reveal countdown (notices'
                // `info_left`, through `Shared::apply_info_key`).
                "info" => key_typed.apply_info_key(&app, pms_key),
                // v0.8.38 (G6): Selection panel toggle — the Slint body applies the top-left panel
                // exclusivity (closes settings/speed) and no-ops while immersive.
                "selpanel" => app.invoke_toggle_sel_panel(),
                "zoom" => app.invoke_pan_reset(),
                "full" => app.invoke_toggle_fullscreen(),
                // v0.8.0: rotate the CURRENT shot (idx -1 = current) ±1 quarter-turn.
                // v1.0.0-rc (queue item 27, sheet 2.1 B2 b): …or the WHOLE SELECTION while one is
                // armed — the P / X / U pattern verbatim (`bulk_armed`, the plural door, an early
                // return, the single call untouched behind it). It has to be the key as well as the
                // rows, because the photo menu's plural rotate rows wear the R / Shift+R caps: a chip
                // over a key that still turned one photograph is the v0.8.137 W3 defect exactly.
                "rotcw" => {
                    if bulk_armed(&app, ss_k) {
                        app.invoke_bulk_rotate(1);
                        return;
                    }
                    app.invoke_rotate_shot(-1, 1);
                }
                "rotccw" => {
                    if bulk_armed(&app, ss_k) {
                        app.invoke_bulk_rotate(-1);
                        return;
                    }
                    app.invoke_rotate_shot(-1, -1);
                }
                // v0.8.65 (C3/H4): the BASIC actions dispatch in the FocusScope (its kb-* arms
                // accept the event before key-typed can see it — including printable rebinds), so
                // these ids are unreachable here in practice; listed so a future addition can't
                // fall into the catch-all unnoticed.
                "prev" | "next" | "first" | "last" | "cmpswap" | "cmppin" | "delete" => {}
                _ => {}
            }
        }
    });
}

/// Is this action id one of the BASIC (token-capable) rows?
fn is_basic_action(id: &str) -> bool {
    BASIC_ACTIONS.iter().any(|(a, _, _)| *a == id)
}

/// v0.8.77 (owner, two-mode BASIC section): snapshot the BASIC rows' current bindings at
/// Edit-press so the section's Cancel can honestly REVERT — captures commit live into the keymap
/// with no staging (Save is just re-lock), so a Cancel that didn't restore would lie. Basics ids
/// only: a CONTROLS rebind made in the same Settings visit is never touched by a basics Cancel.
/// A missing entry (hand-edited file) falls back to the token default — the same value the row
/// displays via `bind_rows`, so restore reproduces exactly what the user saw at Edit-press.
/// A PRINTABLE KEY'S ACTION WHILE THE LIBRARY IS SHOWN (`on_key_typed`, after its binding lookup, held-key rule and
/// gates; the Slint key arm lets only these keys through, `main_window.slint`): the five mark actions mark, and R and
/// Shift+R turn, the roll's outlined photo or its selection (`roll_marks.rs`, `roll_turns.rs`); the Review panel's key
/// opens and closes the panel over the Library (`roll_review.rs`); Compare A|B's key presses what the title bar's Compare
/// button presses there, the same callback and so the same photo and the same "two photos" test (`roll_view_rows.rs`;
/// the owner, 13 December 2026: "16 only C works the other 2 are disabled for now as currently they do not make sense in
/// library view"); every other action does nothing there, Zoom to Fit's and the info panel's keys among them.
pub(crate) fn library_action(app: &MainWindow, roll: &Rc<RefCell<roll_view::RollView>>, notices: &RefCell<Vec<NotifEntry>>,
    action: &str) {
    if let Some(ask) = roll_view::MarkAsk::of_action(action) {
        roll_view::mark_key(app, roll, ask, notices);
    } else if let Some(quarter) = roll_view::turn_of_action(action) {
        roll_view::turn_key(app, roll, quarter, notices);
    } else if action == "selpanel" {
        app.invoke_toggle_sel_panel();
    } else if action == "compare" {
        app.invoke_library_compare();
    }
}

pub(crate) fn basics_snapshot(map: &HashMap<String, String>) -> Vec<(String, String)> {
    BASIC_ACTIONS
        .iter()
        .map(|(id, _, d)| {
            (
                id.to_string(),
                map.get(*id).cloned().unwrap_or_else(|| d.to_string()),
            )
        })
        .collect()
}

/// v0.8.78 (audit FIX, contract asymmetry): the shared BASIC-edit REVERT body. Restores the
/// Edit-press snapshot into the live keymap (basics ids only), abandons a still-armed capture +
/// inline collision warning, and refreshes both row models + the live dispatch tokens. Used by
/// BOTH the explicit Cancel button (`on_basics_cancelled`) and `on_settings_closed` when Settings
/// closes while `basics-edit` is still true (Esc, the gear, click-away). Before this round only
/// Cancel restored — every other exit silently KEPT (and persisted, via the ~1 s periodic save)
/// whatever rebinds had live-committed mid-edit, contradicting the honest-revert contract a
/// Save/Cancel affordance implies. Explicit Save (`on_basics_locked`) remains the only commit path;
/// this function is never called from there.
pub(crate) fn revert_basics_edit(
    app: &MainWindow,
    keymap: &Rc<RefCell<HashMap<String, String>>>,
    snapshot: &Rc<RefCell<Vec<(String, String)>>>,
    capturing: &Rc<RefCell<Option<String>>>,
    bind_conflict: &Rc<RefCell<Option<(String, String)>>>,
    keybind_model: &Rc<slint::VecModel<KeybindRow>>,
    basic_model: &Rc<slint::VecModel<KeybindRow>>,
) {
    {
        let mut km = keymap.borrow_mut();
        for (id, k) in snapshot.borrow().iter() {
            km.insert(id.clone(), k.clone());
        }
    }
    *capturing.borrow_mut() = None;
    *bind_conflict.borrow_mut() = None;
    keybind_model.set_vec(keybind_rows(&keymap.borrow(), &None, &None));
    basic_model.set_vec(basic_rows(&keymap.borrow(), &None, &None));
    app.set_capture_armed(false);
    refresh_basic_keys(app, &keymap.borrow());
}

#[cfg(test)]
#[path = "keyboard_tests.rs"]
mod tests;
