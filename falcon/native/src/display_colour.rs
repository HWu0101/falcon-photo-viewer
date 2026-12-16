//! Display profiles, gamut changes, and the monitor colour watcher.
//! Readable by others: decode workers, photo details and boot share the one
//! output-gamut atomic. The native geometry hook and quiet-state logic read
//! the same display motion and retry latches. The native hook stamps the move
//! debounce through `note_window_move`. The settings paths retain the
//! existing display map and picker result application.

use crate::*;

pub(crate) fn output_gamut_cell() -> Arc<AtomicU32> {
    Arc::new(AtomicU32::new(0))
}

/// Keep the latest watcher results beside the list used by all section rebuilds.
/// The UI owns both. Section rebuilds publish poll hints without querying the display mode.
#[derive(Default)]
pub(crate) struct ConnectedDisplays {
    list: RefCell<Vec<support::LiveDisplay>>,
    readings: RefCell<support::ColourReadings>,
    // Empty key = the installed transform. Named keys = the last validated
    // Windows bytes for inactive displays. Never compare a file with itself on disk.
    #[cfg(windows)]
    windows_bytes: RefCell<BTreeMap<String, Arc<Vec<u8>>>>,
}

pub(crate) struct State {
    pub(crate) output_gamut: Arc<AtomicU32>,
    pub(crate) display_colors: Rc<RefCell<DisplayColorMap>>,
    pub(crate) display_live: Rc<ConnectedDisplays>,
    pub(crate) display_active: Rc<RefCell<Option<support::DisplayIdent>>>,
    pub(crate) display_open: Rc<RefCell<BTreeSet<String>>>,
    display_switching: Rc<Cell<bool>>,
    pub(crate) display_boot_tries: Rc<Cell<u32>>,
    pub(crate) display_move_at: Rc<Cell<Option<Instant>>>,
    pub(crate) topology_listener_on: Rc<Cell<bool>>,
    pub(crate) topology_tries: Rc<Cell<u32>>,
    pub(crate) display_migrated: Rc<Cell<bool>>,
    pub(crate) display_failed: Rc<RefCell<BTreeSet<String>>>,
    display_degraded: Rc<Cell<bool>>,
    display_adopt_refused: Rc<RefCell<BTreeSet<String>>>,
    display_ident_logged: Rc<RefCell<BTreeSet<String>>>,
    display_section_n: Rc<Cell<usize>>,
    pub(crate) icc_pick_key: Rc<RefCell<String>>,
    #[cfg(windows)]
    local: Local,
}

#[cfg(windows)]
#[derive(Default)]
struct Local {
    restart_target: RefCell<Option<support::ColourTarget>>,
}

/// Stamp the display debounce from the native event hook, which is installed before `Shared`.
pub(crate) fn note_window_move(display_move_at: &Cell<Option<Instant>>) {
    display_move_at.set(Some(Instant::now()));
}

impl State {
    pub(crate) fn new(output_gamut: Arc<AtomicU32>) -> Self {
        // ── v0.8.107: per-display colour management (design PER_DISPLAY_COLOR_DESIGN_2026-07-27) ──
        // `display_colors` is THE runtime copy of the persisted map (build_settings takes it by
        // reference, like the watermark presets); `display_live` is the last enumeration; `display_active`
        // is the identity the window currently resolves to. The three Cells are cadence, not state:
        // `display_switching` suppresses the chokepoint's write-back while a switch installs an entry,
        // `display_boot_tries` bounds the post-show first resolve, `display_move_at` is the Moved
        // debounce latch, `topology_listener_on` is the one-shot subclass install.
        let display_colors: Rc<RefCell<DisplayColorMap>> = Rc::new(RefCell::new(BTreeMap::new()));
        let display_live = Rc::new(ConnectedDisplays::default());
        let display_active: Rc<RefCell<Option<support::DisplayIdent>>> = Rc::new(RefCell::new(None));
        // v0.8.107 (owner ruling D1): WHICH sections are expanded. A SET, not a single key — sections
        // open and close independently, so opening a second display does not close the first.
        //
        // v0.8.108: seeded with the SYNTHESIZED row's key (""), because that is the only row the card
        // can show before the first post-show resolve — and if that resolve degrades (no enumeration),
        // it stays the only row. With the "empty set means the active row is open" sentinel gone, an
        // unseeded set would render the whole colour card as one dead collapsed header.
        let display_open: Rc<RefCell<BTreeSet<String>>> =
            Rc::new(RefCell::new(BTreeSet::from([String::new()])));
        let display_switching = Rc::new(Cell::new(false));
        let display_boot_tries = Rc::new(Cell::new(DISPLAY_BOOT_TRIES));
        let display_move_at: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
        let topology_listener_on = Rc::new(Cell::new(false));
        // v0.8.108 (audit): the subclass install is retried at tick rate until the HWND exists. BOUND it
        // and say so ONCE — the old code logged a failure line per attempt, forever, on a host that
        // could never answer.
        let topology_tries = Rc::new(Cell::new(DISPLAY_BOOT_TRIES));
        // v0.8.108 (audit A1): the persisted one-shot migration marker, as the process holds it.
        let display_migrated = Rc::new(Cell::new(false));
        // v0.8.108 (audit A11): display keys whose profile this SESSION tried and could not install.
        let display_failed: Rc<RefCell<BTreeSet<String>>> = Rc::new(RefCell::new(BTreeSet::new()));
        // v0.8.108 (audit A2): are we inside a DEGRADED-enumeration episode (live_displays returned
        // nothing)? A latch, so the honest log line is written once — never a per-tick loop. v0.8.109
        // (V5): the bounded retry is re-armed on every NEW degraded episode, which this latch used to
        // swallow; `support::degraded_resolve_plan` owns both rules.
        let display_degraded = Rc::new(Cell::new(false));
        // v0.8.109 (the TWINS ruling): display keys whose ADOPTION refusal this session has explained.
        // A refusal is a standing state re-derived on every resolve, so it is said once, not per move.
        let display_adopt_refused: Rc<RefCell<BTreeSet<String>>> = Rc::new(RefCell::new(BTreeSet::new()));
        // …and the keys whose IDENTITY STRENGTH (per-unit vs model-only) has been logged. Same reason:
        // it is a standing property of the hardware, said once per display per session.
        let display_ident_logged: Rc<RefCell<BTreeSet<String>>> = Rc::new(RefCell::new(BTreeSet::new()));
        // v0.8.109 (V10): the last section COUNT the card was rebuilt with — the 1↔2-row seam. Crossing
        // that boundary changes whether the header (and so the collapse control) exists at all, so the
        // expansion is re-asserted; nothing else about a rebuild touches the open set.
        let display_section_n = Rc::new(Cell::new(0usize));
        // The display a pending ICC file-dialog is FOR ("" = the display this window is on). Safe as a
        // single slot because `picker_busy` already makes the picker single-flight.
        let icc_pick_key: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
        Self {
            output_gamut, display_colors, display_live, display_active, display_open,
            display_switching, display_boot_tries, display_move_at, topology_listener_on,
            topology_tries, display_migrated, display_failed, display_degraded,
            display_adopt_refused, display_ident_logged, display_section_n, icc_pick_key,
            #[cfg(windows)]
            local: Local::default(),
        }
    }
}

/// The two manual picks share the live display's output handler. Keep the render cache
/// invalidations in their original order around the theme change.
pub(crate) fn wire_gamut_picks(
    app: &MainWindow,
    state: &State,
    invalidate_render: impl Fn() + 'static,
    invalidate_fonts: impl Fn() + 'static,
) {
    // Colour-managed output gamut (Settings → Display). Store the atomic the decode workers read, then
    // drop the detail + ROI caches (they hold textures in the OLD gamut) and bump the develop epoch so
    // an in-flight old-gamut decode is rejected — exactly like the RAW toggle. Since CM-1.1 the FAST scrub
    // tier is colour-managed too (its textures are keyed only by id with no gamut tag), so its cache MUST
    // be cleared here as well — else previously-visited shots keep their old-gamut scrub colour (a fast↔
    // detail seam). `shown`/`blur_key` reset so step_display re-uploads the current frame in the new gamut.
    // Persisted by the periodic settings save.
    let og_set = state.output_gamut.clone();
    let awz_og = app.as_weak();
    // v0.8.107: the chokepoint also mirrors the live scalars into the ACTIVE display's entry and
    // re-composes the card's section model — so no colour route has to know about displays.
    let dcol_og = state.display_colors.clone();
    let dact_og = state.display_active.clone();
    let dopen_og = state.display_open.clone();
    let dlive_og = state.display_live.clone();
    let dsw_og = state.display_switching.clone();
    let dfail_og = state.display_failed.clone();
    app.on_set_output_gamut(move |g| {
        let g = Gamut::from_i32(g).to_i32();
        og_set.store(g as u32, Ordering::Relaxed);
        invalidate_render();
        if let Some(a) = awz_og.upgrade() {
            // v0.8.104 (Round-A C10): read the live index BEFORE writing, because the hold clear
            // below must fire only on a REAL change.
            let changed = gamut_pick_clears_hold(a.get_output_gamut(), g);
            a.set_output_gamut(g);
            // v0.8.100 (A4): an EXPLICIT gamut pick supersedes the "hold the Custom selection through
            // a boot-failure session" latch — from here on the settings file records what the user
            // actually chose. (arm_custom_icc's success routes through here too, with g == 4, so a
            // successful re-pick lands on the real selection by the same rule.)
            //
            // v0.8.104 (Round-A C10): …but ONLY on a real change. In a boot-failure session the live
            // gamut is sRGB (0) and the hold is 4, so the sRGB chip is the LIT one — and clicking it
            // is a VISUALLY INERT act: the card looks identical before and after. Unconditionally
            // it cleared the hold, `build_settings` then persisted output_gamut = 0, and the
            // remembered Custom selection was gone for good. Next boot the profile installs fine, the
            // chip reads "Custom: Dell_S2725QS…", and the session renders sRGB — the photographer
            // sees his profile's name on the card while culling in sRGB, which is verbatim the harm
            // A4 exists to prevent. A control whose visible effect is nothing must not have a hidden
            // destructive effect on persisted state.
            //
            // Every INTENDED clear survives: arm_custom_icc's success routes in with g == 4 while the
            // live gamut is 0 (changed ⇒ cleared), and a profile reload while Custom is already
            // active has hold == -1 already. The handler still never early-outs — the re-transform
            // below runs on an unchanged index, which is what a Custom-profile reload depends on.
            if changed {
                a.set_custom_icc_hold_gamut(-1);
            }
            a.set_region_active(false);
            a.set_region_a_active(false);
            a.set_region_b_active(false);
            // v0.8.48: re-derive the UI-chrome tokens for the new output gamut / freshly-installed
            // profile (arm_custom_icc routes here via invoke_set_output_gamut(4), and this handler
            // never early-outs on an unchanged index — so a profile reload under Custom re-applies).
            apply_theme_transform(&a);
            // v0.9.21 (item 2): re-tag the CAMetalLayer for the new gamut / freshly-installed
            // profile (the custom key carries custom_profile_gen, so a reload under Custom re-tags
            // too). Pre-show boots have no winit window yet — the post-show one-shot covers them.
            #[cfg(target_os = "macos")]
            if let Some(view) = mac_ns_view_of(a.window()) {
                support::apply_metal_layer_colorspace(view, g);
            }
        }
        invalidate_fonts();
        log_event(&format!("output gamut → {}", Gamut::from_i32(g).label()));
        // v0.8.193 (B2): the LV5 chokepoint is also where the colour-change watcher's baseline is
        // refreshed. Every route that changes Falcon's own output colour lands here, so the user's
        // own act — a chip click, Auto-detect, a display switch, the boot restore — can never come
        // back at him two seconds later as "Windows colour settings changed".
        support::bump_colour_baseline_epoch();
        // v0.8.107: THE MIRROR. Every route that changes the live colour lands here, so this is the
        // one place the active display's entry is written — SKIPPED while a display switch is
        // installing, where the entry is the SOURCE and the session's temporary sRGB fallback must
        // never be mirrored back over a Custom selection.
        if let Some(a) = awz_og.upgrade() {
            if !dsw_og.get() {
                sync_active_display_entry(&a, &dcol_og, &dact_og);
            }
            dlive_og.rebuild(
                &a,
                &dcol_og.borrow(),
                dact_og.borrow().as_ref(),
                &dopen_og.borrow(),
                &dfail_og.borrow(),
            );
        }
    });
    // v0.8.107: a gamut chip inside a per-display section. The ACTIVE display routes through the
    // unchanged `set-output-gamut` chokepoint (which installs, drops every developed cache, and
    // mirrors the choice into its entry); every other display's chip edits CONFIG only — no
    // transform switch, no cache drop, because the live transform belongs to the active display.
    let awz = app.as_weak();
    let colors = state.display_colors.clone();
    let active = state.display_active.clone();
    let live = state.display_live.clone();
    let open = state.display_open.clone();
    let failed = state.display_failed.clone();
    app.on_set_display_gamut(move |key, g| {
        let Some(a) = awz.upgrade() else { return };
        let g = Gamut::from_i32(g).to_i32();
        let key = key.to_string();
        // v0.8.111 (rider a): the composer's own ownership test — see `apply_picked_icc`. A
        // clone group keyed on one member while the active identity holds another used to take
        // the config-only branch on the very row the card labels "This display".
        let is_active = support::is_active_section(
            &live.list.borrow(),
            active.borrow().as_ref().map(|d| d.key.as_str()),
            &key,
        );
        if is_active {
            // v0.8.100 (A4) verbatim: a remembered path is not proof a profile is INSTALLED, so
            // Custom with none loaded (or a failed one) opens the picker, which is the recovery.
            if g == 4 && (a.get_custom_icc_path().is_empty() || a.get_custom_icc_failed()) {
                a.invoke_pick_display_icc(key.as_str().into());
                return;
            }
            a.invoke_set_output_gamut(g);
            return;
        }
        let existing = colors.borrow().get(&key).cloned().unwrap_or_default();
        if g == 4 && existing.icc_path.is_empty() {
            a.invoke_pick_display_icc(key.as_str().into());
            return;
        }
        let known = live.list
            .borrow()
            .iter()
            .find(|d| d.owns(&key)) // v0.8.111: the same membership question, not an exact key
            .map(|d| (d.ident.name.clone(), d.ident.weak));
        let (name, weak) = known.unwrap_or((existing.name.clone(), existing.weak));
        let e = support::DisplayColor {
            gamut: g,
            icc_path: existing.icc_path.clone(),
            auto_srgb: false,
            icc_description: existing.icc_description,
            name,
            weak,
            unit_id: support::display_unit_id(&key), // v0.8.110: stamped on every write
        };
        {
            let mut mm = colors.borrow_mut();
            if e.is_default() {
                // Reset to plain sRGB ⇒ the entry is GONE (design D2) — the "forget this
                // display" affordance, and what keeps the section list to real choices.
                mm.remove(&key);
            } else {
                mm.insert(key.clone(), e);
            }
        }
        log_event(&format!(
            "display colour: {key} → {} (config only — that screen is not the one this window is on)",
            Gamut::from_i32(g).label()
        ));
        live.rebuild(
            &a,
            &colors.borrow(),
            active.borrow().as_ref(),
            &open.borrow(),
            &failed.borrow(),
        );
    });
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let state = &shared.display_colour;
    #[cfg(windows)]
    wire_colour_action(app, shared);
    let display_colors = &state.display_colors;
    let display_live = &state.display_live;
    let display_active = &state.display_active;
    let display_open = &state.display_open;
    let display_failed = &state.display_failed;
    let icc_pick_key = &state.icc_pick_key;
    let folder_opening::Picker { pick_tx, picker_busy, .. } = shared.folder_opening.picker();
    let meta = &shared.photos.meta;
    let film = &shared.thumbnails.film;
    let thumb_gen = &shared.thumbnails.thumb_gen;
    let notif_pending = &shared.notices.pending;

    // The render owner resets the fast VRAM, DetailTier and RoiZoom developed sets,
    // the RAM L2, the overlay descriptor and the shown record at the calls below.
    let render_og = shared.clone();
    let meta_og = meta.clone(); // v0.9.4 (§66/P4a): exif_built via PerShotMeta
    let glass_og = shared.clone();
    // v0.8.104 (Round-A C2): the film tier joins the LV5 chokepoint. Thumbs are colour-managed now,
    // so a gamut switch makes every cached tile stale — `drop_developed_caches` is fast/detail/roi/l2
    // by design, so the thumb arm gets its own named sweep beside it.
    let film_og = film.clone();
    let thumb_gen_og = thumb_gen.clone();
    // v0.8.90: the font-picker preview strips bake the transformed Theme.text — colour-dependent,
    // so the gamut switch resets them through the export editor.
    let export_og = shared.clone();
    wire_gamut_picks(app, state, move || {
        render_og.advance_render_epoch(); // H7: bump AFTER the output_gamut store (accept-by-stamp ⇒ Release)
        // LV5 chokepoint: drop EVERY developed (output-gamut-dependent) cache in ONE place — the fast VRAM
        // tier (colour-managed since CM-1.1), the detail tier + its LRU, detail failures, the ROI tiles,
        // and the v0.7.7 RAM L2 (covers the custom-ICC reload, which routes through this handler). Any new
        // colour-dependent cache MUST join `drop_developed_caches`, not this call site.
        // v0.8.100 (A2): the export sheet's preview sample is the one deliberate exception — it is
        // held in its SOURCE gamut and re-baked by the tick against `support::cm_bake_key`, so it
        // self-invalidates (the `cs_built` pattern) and needs no line here. A single held image, not
        // a keyed cache: dropping it would force a re-decode; the stamped key re-bakes from RAM.
        render_og.drop_developed_render_caches();
        // v0.8.104 (Round-A C2): …and the FILM tier, which is gamut-dependent as of this round. The
        // frost mip map is deliberately kept — it is derived from the UNTRANSFORMED decode (parity
        // with the fast tier's own downscale), so it is gamut-independent; clearing it would only
        // re-impose the whole-frame downscale on the next fast decode for no colour benefit.
        folder_grid::regamut_invalidate_thumbs(&film_og.pending, &thumb_gen_og);
        render_og.reset_render_colour_presentation();
        glass_og.invalidate_glass_backdrop(); // rebuild the frosted backdrop from the re-decoded frame
        // v0.8.94 (v0.8.93-audit C13): this no longer has anything to do with the colour chip — the
        // chip moved out of the exif_built block in v0.8.93 and memoizes on its OWN signature
        // (`cs_built` in `meta.rs`, read by `photo_details::step_settle_exif`), which already carries the gamut.
        // What it actually forces is the EXPANDED info panel re-rendering its "Color space" row.
        // BELT-AND-BRACES, kept deliberately: the panel's own signature `(c, wb_k.is_some(),
        // out_gamut)` already includes the gamut, so the rebuild would happen without this line —
        // but this is the LV5 chokepoint where every output-gamut-dependent cache is dropped in one
        // place, and a memo that survived it would be the odd one out. Do NOT add a `cs_built` twin
        // beside it: the chip self-invalidates.
        meta_og.exif_built.set(None);
    }, move || export_og.invalidate_watermark_font_strips_for_gamut());
    {
        let tx = pick_tx.clone();
        let busy = picker_busy.clone();
        let pick_key = icc_pick_key.clone();
        // v0.8.107: the picker is per display. The key rides in a single slot (the picker is already
        // single-flight via `picker_busy`) and the tick's drain routes the chosen file back to the
        // display the SECTION was about. "" = the display this window is on.
        app.on_pick_display_icc(move |key| {
            if busy.get() {
                return; // a picker is already open
            }
            *pick_key.borrow_mut() = key.to_string();
            busy.set(true);
            let tx = tx.clone();
            std::thread::spawn(move || {
                let picked = rfd::FileDialog::new()
                    .add_filter(i18n::tr("ICC / ICM colour profile"), &["icc", "icm"])
                    .set_title(i18n::tr("Choose a monitor / display colour profile"))
                    .pick_file();
                let _ = tx.send((PickKind::Icc, picked));
            });
        });
    }
    {
        // The pre-v0.8.107 entry points — the welcome card, the Custom-chip shortcut there, the
        // boot-failure toast route. They mean "the display this window is on", and an empty key IS
        // that meaning, so every existing call site is unchanged.
        let awz = app.as_weak();
        app.on_pick_custom_icc(move || {
            if let Some(a) = awz.upgrade() {
                a.invoke_pick_display_icc("".into());
            }
        });
    }
    {
        let awz = app.as_weak();
        app.on_detect_monitor_icc(move || {
            if let Some(a) = awz.upgrade() {
                a.invoke_detect_display_icc("".into());
            }
        });
    }
    {
        let awz = app.as_weak();
        let notif = notif_pending.clone();
        let colors = display_colors.clone();
        let active = display_active.clone();
        let live = display_live.clone();
        let open = display_open.clone();
        let failed = display_failed.clone();
        app.on_detect_display_icc(move |key| {
            let Some(a) = awz.upgrade() else { return };
            // v0.8.120 (design-sweep O39): every attempt starts from a clean in-panel status — so
            // the welcome card can never show a stale answer beside a fresh click.
            a.set_gamut_detect_note("".into());
            let key = key.to_string();
            // v0.8.100 (A3): read the display THIS WINDOW is on — the button says "this monitor".
            // v0.8.107: …and inside a per-display SECTION it says it about THAT monitor, so the hint
            // is built from that display's own enumeration entry rather than from the window.
            // v0.8.109 (V16): matched with `owns`, so a clone member's key aims at the group's own
            // source — which is the surface whose profile the OS actually assigns.
            let hint = if key.is_empty() {
                window_display_hint(&a)
            } else {
                live.list.borrow()
                    .iter()
                    .find(|d| d.owns(&key))
                    .map(|d| d.hint())
                    .unwrap_or_default()
            };
            // A section whose display is not in the live enumeration cannot be aimed at. REFUSE: an
            // EMPTY hint means "read the primary", and substituting another panel's profile is
            // exactly the harm v0.8.104 (C6/C11) and v0.8.105 (W11) closed — it would be worse here,
            // because the answer would be written into a named display's entry and persisted.
            //
            // v0.8.109 (V9): the refusal is ONE decision with TWO facts behind it, and they no
            // longer share a sentence either. `hint.is_empty()` means "I could not aim at it", which
            // is TRUE for a display that is absent AND for a display that is present with an
            // unreadable row (`DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME` failed, or the path's
            // source mode was missing — both independently fallible). v0.8.108 spent the "isn't
            // connected" sentence on both, so a connected display — including the ACTIVE one, the
            // screen the user is looking at — could be told it was unplugged. `detect_monitor_icc`
            // is still never called in either case; that half was right.
            let absent = !key.is_empty() && !live.list.borrow().iter().any(|d| d.owns(&key));
            let unaimable = !key.is_empty() && !absent && hint.is_empty();
            let refuse = absent || unaimable;
            // v0.8.193 (B1): the profile AND the display's colour mode, from ONE enumeration. A
            // refusal never probes at all, so the mode stays honestly Unknown there and
            // `autodetect_plan` lands on `Nothing` — the two refusal arms below are untouched.
            let (found, mode, exemption, windows) = if refuse {
                (None, support::DisplayColorMode::Unknown, support::Exemption::No, None)
            } else {
                let active_id = active.borrow();
                let target = if key.is_empty() {
                    active_id.as_ref().map_or("", |d| d.key.as_str())
                } else { &key };
                support::detect_monitor_icc_and_mode(target, hint)
            };
            let refused_name = || {
                live.list.borrow()
                    .iter()
                    .find(|d| d.ident.key == key)
                    .map(|d| d.ident.name.clone())
                    .or_else(|| colors.borrow().get(&key).map(|e| e.name.clone()))
                    .unwrap_or_default()
            };
            // v0.8.193 (B1): the display's own name for the sentence — the section's title where the
            // click came from a section, the ACTIVE display's otherwise. Same source the events
            // centre uses; empty degrades to "this display" inside the composer.
            let display_name = || {
                if key.is_empty() {
                    active.borrow().as_ref().map(|i| i.name.clone()).unwrap_or_default()
                } else {
                    refused_name()
                }
            };
            // v0.8.193 (architect review): the SAME `is_active_section` answer `apply_picked_icc` and
            // `on_set_display_gamut` ask — computed ONCE here, because the sRGB arm's sentence turns
            // on it. An empty key means "the display this window is on", so it is active by
            // definition (the composer's own rule, and `is_active_section`'s first line).
            let is_active = support::is_active_section(
                &live.list.borrow(),
                active.borrow().as_ref().map(|d| d.key.as_str()),
                &key,
            );
            let plan = support::autodetect_plan(mode, exemption, found, windows);
            let handed = matches!(plan, support::AutodetectPlan::ArmWindows(_));
            match plan {
                support::AutodetectPlan::ArmProfile(path) | support::AutodetectPlan::ArmWindows(path) => {
                    if apply_profile(&a, &key, &path, handed,
                        &colors, &active, &live, &open, &failed, &notif) && handed {
                        let msg = using_windows_profile(&display_name());
                        set_welcome_note(&a, &msg);
                        notif.borrow_mut().push(NotifEntry::info(msg, Instant::now()));
                    }
                }
                support::AutodetectPlan::Restart => {
                    let msg = support::restart_colour_message(&display_name());
                    set_welcome_note(&a, &msg);
                    notif.borrow_mut().push(NotifEntry::warn(msg, Instant::now()));
                }
                // v0.8.193 (B1, owner ruling): Windows is managing colour itself, so transforming to
                // the panel's own profile would DOUBLE-convert (§0.4). Arm sRGB — through
                // `set-display-gamut`, the ONE writer that already routes the active display to the
                // `set-output-gamut` chokepoint and every other display's section to config only —
                // and say exactly which mode is on and how to turn it off.
                support::AutodetectPlan::ArmSrgb { mode, would_use } => {
                    let stem = would_use.as_deref().and_then(support::profile_stem);
                    let name = display_name();
                    if is_active { a.set_custom_icc_hold_gamut(-1); }
                    a.invoke_set_display_gamut(key.as_str().into(), 0); // 0 = sRGB
                    let target = if is_active {
                        active.borrow().clone()
                    } else {
                        live.list.borrow().iter().find(|d| d.owns(&key)).map(|d| d.ident.clone())
                    };
                    if let Some(id) = target {
                        mark_auto_srgb(&mut colors.borrow_mut(), &id);
                    }
                    let msg = support::advanced_colour_autodetect_msg(
                        mode,
                        &name,
                        stem.as_deref(),
                        is_active,
                    );
                    set_welcome_note(&a, &msg);
                    notif.borrow_mut().push(NotifEntry::warn(msg, Instant::now()));
                    log_event(&format!(
                        "monitor ICC: {} is in {} — armed sRGB{}; the display's SDR profile is {}",
                        if name.is_empty() { "this display" } else { name.as_str() },
                        mode.label(),
                        if is_active { "" } else { " (config only — that screen is not the one this window is on)" },
                        stem.as_deref().unwrap_or("(none assigned)")
                    ));
                }
                // v0.8.193: the three v0.8.192 `None` arms, unchanged in content and in order — the
                // ternary that chose between them was `match found { None if absent … }` and is now
                // an `if` ladder inside the plan's Nothing arm.
                support::AutodetectPlan::Nothing => {
                    // v0.8.108 (audit A17): the REFUSAL and a genuine "no profile assigned" are two
                    // different facts and no longer share a sentence. Telling someone Falcon looked
                    // at an unplugged screen and found nothing — then pointing him at Load profile —
                    // states something that did not happen and hides the one thing he can act on.
                    if absent {
                        // v0.8.120 (O39): one sentence, two channels — the events centre and the
                        // welcome card's own status line (composed once, so they cannot drift).
                        let msg = support::display_not_connected_warn(&refused_name());
                        set_welcome_note(&a, &msg); // v0.8.121 (F13)
                        notif.borrow_mut().push(NotifEntry::warn(msg, Instant::now()));
                    } else if unaimable {
                        // v0.8.109 (V9): it IS plugged in — Falcon just cannot point a profile query
                        // at it.
                        let msg = support::display_not_readable_warn(&refused_name());
                        set_welcome_note(&a, &msg); // v0.8.121 (F13)
                        notif.borrow_mut().push(NotifEntry::warn(msg, Instant::now()));
                    } else {
                        // v0.8.120 (O39): THE first-run case — a Windows display whose assigned
                        // profile is not a matrix/TRC ICC, or where WCS/GDI detection returns
                        // nothing. This is the sentence the welcome panel could not show: it names
                        // the recovery, and the welcome's own recovery control ("or pick the gamut
                        // yourself") is right there.
                        const MSG: &str =
                            tr_noop!("Couldn't detect a monitor colour profile — use Load profile instead");
                        set_welcome_note(&a, i18n::tr(MSG)); // v0.8.121 (F13): the FOURTH writer, same helper (L27)
                        notif.borrow_mut().push(NotifEntry::warn(i18n::tr(MSG), Instant::now()));
                    }
                }
            }
            // v0.8.193 (B2): whatever Auto-detect just did, it was FALCON's doing. Re-baseline the
            // change watcher so its next snapshot is adopted rather than announced back to the user
            // as a Windows-side change.
            support::bump_colour_baseline_epoch();
        });
    }
    {
        // v0.8.107 (owner ruling D1): expand/collapse ONE section, independently of every other.
        let awz = app.as_weak();
        let colors = display_colors.clone();
        let active = display_active.clone();
        let live = display_live.clone();
        let open = display_open.clone();
        let failed = display_failed.clone();
        app.on_toggle_display_section(move |key| {
            let Some(a) = awz.upgrade() else { return };
            let key = key.to_string();
            {
                let mut o = open.borrow_mut();
                if !o.remove(&key) {
                    o.insert(key);
                }
            }
            live.rebuild(
                &a,
                &colors.borrow(),
                active.borrow().as_ref(),
                &open.borrow(),
                &failed.borrow(),
            );
        });
    }
    {
        // v0.8.107 (owner ruling D1): "the active display starts expanded, others start collapsed",
        // re-asserted on every Settings open (the `changed settings-open` observer calls this).
        let awz = app.as_weak();
        let colors = display_colors.clone();
        let active = display_active.clone();
        let live = display_live.clone();
        let open = display_open.clone();
        let failed = display_failed.clone();
        app.on_reset_display_expansion(move || {
            let Some(a) = awz.upgrade() else { return };
            reset_display_expansion(&open, active.borrow().as_ref());
            live.rebuild(
                &a,
                &colors.borrow(),
                active.borrow().as_ref(),
                &open.borrow(),
                &failed.borrow(),
            );
        });
    }
    {
        // Settings → Developer → Widen controls to fit text takes effect at once: the Custom chip's
        // own row and every section's Auto-detect pill are re-decided under the new setting.
        let awz = app.as_weak();
        let colors = display_colors.clone();
        let active = display_active.clone();
        let live = display_live.clone();
        let open = display_open.clone();
        let failed = display_failed.clone();
        app.on_fit_text_toggled(move || {
            let Some(a) = awz.upgrade() else { return };
            let label = a.get_custom_gamut_label();
            a.set_custom_gamut_long(support::custom_gamut_label_is_long(&label, fit_text(&a)));
            live.rebuild(
                &a,
                &colors.borrow(),
                active.borrow().as_ref(),
                &open.borrow(),
                &failed.borrow(),
            );
        });
    }
    {
        // v0.8.107 (owner ruling D2): FORGET a disconnected display. This is the primary removal
        // affordance — the pre-ruling path (turn it back to plain sRGB) needed the display plugged
        // in, which is exactly what a user clearing out an old dock cannot do. Deliberately gated to
        // the DISCONNECTED case in the card: a connected display's entry is removed by resetting it
        // to sRGB, which is a colour decision rather than a bookkeeping one.
        let awz = app.as_weak();
        let colors = display_colors.clone();
        let active = display_active.clone();
        let live = display_live.clone();
        let open = display_open.clone();
        let failed = display_failed.clone();
        let notif = notif_pending.clone();
        app.on_remove_display(move |key| {
            let Some(a) = awz.upgrade() else { return };
            let key = key.to_string();
            if active.borrow().as_ref().is_some_and(|d| d.key == key) {
                return; // never forget the display the window is on — its config is LIVE
            }
            // v0.8.109 (V7): …and never a display that is PLUGGED IN. The card mount-gates Remove to
            // `!connected`, but the confirm modal it now routes through lives outside the section and
            // survives a rebuild, so the display can be re-plugged between the click and the confirm.
            // That would delete a live display's configuration through a bookkeeping button — the
            // exact ungated-invoker-over-a-gated-body shape (L26) the mount gate exists to prevent.
            // Refused out loud: silence would read as a broken button.
            if support::live_owns(&live.list.borrow(), &key) {
                let name = live.list
                    .borrow()
                    .iter()
                    .find(|d| d.owns(&key))
                    .map(|d| d.ident.name.clone())
                    .or_else(|| colors.borrow().get(&key).map(|e| e.name.clone()))
                    .unwrap_or_default();
                log_event(&format!(
                    "display colour: refused to forget {key} — it is connected again"
                ));
                notif.borrow_mut().push(NotifEntry::warn(
                    support::display_forget_refusal_warn(&name),
                    Instant::now(),
                ));
                return;
            }
            let removed = colors.borrow_mut().remove(&key);
            open.borrow_mut().remove(&key);
            note_display_failure(&failed, &key, false); // nothing left to have failed
            if let Some(e) = removed {
                log_event(&format!("display colour: forgot {} ({key})", e.name));
            }
            live.rebuild(
                &a,
                &colors.borrow(),
                active.borrow().as_ref(),
                &open.borrow(),
                &failed.borrow(),
            );
        });
    }
}

// A plain sRGB pick removes a profile-less entry. Auto-detect needs to
// remember that one extra fact even when it was already on sRGB.
pub(crate) fn mark_auto_srgb(colors: &mut DisplayColorMap, id: &support::DisplayIdent) {
    let entry = colors.entry(id.key.clone()).or_insert_with(|| support::DisplayColor {
        name: id.name.clone(), weak: id.weak, unit_id: support::display_unit_id(&id.key),
        ..Default::default()
    });
    entry.auto_srgb = true;
}

fn colour_screen(name: &str) -> &str {
    if name.trim().is_empty() { i18n::tr("this display") } else { name.trim() }
}

fn using_windows_profile(name: &str) -> String {
    tr_format!("Falcon couldn't find a profile for {display}, so it chose Windows' profile.", display = colour_screen(name))
}

#[cfg(windows)]
fn wire_colour_action(app: &MainWindow, shared: &Shared) {
    // Read only at startup. A mark written by a press cannot fire in this process.
    let state = &shared.display_colour;
    *state.local.restart_target.borrow_mut() = support::colour_target_path()
        .and_then(|path| support::read_colour_target(&path, support::colour_startup().tick));
    app.on_acm_available(|key, sections| sections.iter().any(|r| r.key == key && r.offer_acm));
    let weak = app.as_weak();
    let shared = shared.clone();
    let pick = shared.clone();
    let window = weak.clone();
    app.on_use_windows_profile(move |key| {
        let Some(app) = window.upgrade() else { return };
        let state = &pick.display_colour;
        if !state.display_live.readings.borrow().offers_windows_profile(&key) { return; }
        let Some(d) = state.display_live.list.borrow().iter().find(|d| d.ident.key == key.as_str()).cloned() else { return };
        let Some(mode) = support::connected_modes(std::slice::from_ref(&d)).get(key.as_str()).copied() else {
            push_profile_error(&app, &pick.notices.pending, IccFailure::Unreadable);
            return;
        };
        if let (support::Exemption::Yes, support::LegacyRead::Profile(path)) =
            support::legacy_answer(&key, &d.hint(), mode)
        {
            apply_profile(&app, &key, &path, true, &state.display_colors, &state.display_active,
                &state.display_live, &state.display_open, &state.display_failed, &pick.notices.pending);
            support::bump_colour_baseline_epoch();
        } else {
            push_profile_error(&app, &pick.notices.pending, IccFailure::Unreadable);
        }
    });
    app.on_enable_acm_exemption(move |key| {
        let Some(app) = weak.upgrade() else { return };
        if !app.invoke_acm_available(key.clone(), app.get_display_sections()) { return; }
        let state = &shared.display_colour;
        // The bell may have been open through a display change. Re-enumerate before writing.
        let mut live = support::live_displays();
        support::prefer_configured_group_keys(&mut live, &state.display_colors.borrow());
        let offered = support::connected_modes(&live).into_iter()
            .filter_map(|(k, mode)| support::colour_action(&k, Some(mode)).0.then_some(k))
            .collect();
        let now = Instant::now();
        let notice = match support::press_colour_action(&key, offered) {
            Ok(None) => return,
            Ok(Some(msg)) => {
                refresh_sections(&app, state);
                NotifEntry::info(msg, now)
            }
            Err(_) => NotifEntry::warn(i18n::tr("Couldn't change the Windows setting for Falcon."), now),
        };
        show_transient_toast(&app, &shared.notices.toast_counts_unread, &shared.notices.toast_left, &notice.text, 10_000);
        shared.notices.pending.borrow_mut().push(notice);
    });
}

fn refresh_sections(app: &MainWindow, state: &State) {
    state.display_live.rebuild(app, &state.display_colors.borrow(),
        state.display_active.borrow().as_ref(), &state.display_open.borrow(), &state.display_failed.borrow());
}

#[cfg(windows)]
fn finish_colour_restart(frame: &Frame<'_>) {
    use support::FollowUp;
    let state = &frame.shared.display_colour;
    let mut pending = state.local.restart_target.borrow_mut();
    let Some(target) = pending.as_ref() else { return };
    let Some(d) = state.display_live.list.borrow().iter().find(|d| d.ident.key == target.key).cloned() else { return };
    let key = d.ident.key.as_str();
    if !target.matches(key, support::display_unit_id(key).as_deref()) { return; }
    let Some(mode) = support::connected_modes(std::slice::from_ref(&d)).get(key).copied() else { return };
    let (exemption, read) = support::legacy_answer(key, &d.hint(), mode);
    let notices = &frame.shared.notices.pending;
    let saved = support::resolve_active_entry(&state.display_colors.borrow(), Some(key));
    let mut attempted = None;
    let result = support::follow_up(mode, exemption, &read, &saved, || {
        let windows = match &read { support::LegacyRead::Profile(p) => Some(p.clone()), _ => None };
        let plan = support::autodetect_plan(mode, exemption, support::monitor_association(&d.hint()), windows);
        let (path, handed) = match plan {
            support::AutodetectPlan::ArmProfile(p) => (p, false),
            support::AutodetectPlan::ArmWindows(p) => (p, true),
            _ => return false,
        };
        attempted = Some(handed);
        apply_profile(frame.app, key, &path, handed, &state.display_colors, &state.display_active,
            &state.display_live, &state.display_open, &state.display_failed, notices)
    });
    let now = Instant::now();
    match result {
        FollowUp::Wait => return,
        FollowUp::Kept { srgb } => {
            let display = colour_screen(&d.ident.name);
            let mut msg = tr_format!("Falcon now manages its own colour on {display}.", display = display);
            if srgb {
                msg = support::two_sentences(&msg, i18n::tr("You can run Auto-detect to choose a monitor profile."));
            }
            notices.borrow_mut().push(NotifEntry::info(msg, now));
        }
        FollowUp::Applied => {
            let msg = if attempted == Some(true) {
                using_windows_profile(&d.ident.name)
            } else {
                let chip = state.display_colors.borrow().get(key).map(|e| e.custom_label()).unwrap_or_default();
                support::display_switch_toast(&d.ident.name, &chip)
            };
            notices.borrow_mut().push(NotifEntry::info(msg, now));
        }
        FollowUp::DidNotTake => {
            let name = d.ident.name.trim();
            let display = if name.is_empty() { i18n::tr("this display") } else { name };
            notices.borrow_mut().push(NotifEntry::warn(tr_format!(
                "Windows still manages Falcon's colour on {display}, although the option is set. Nothing was changed.",
                display = display
            ), now));
        }
        FollowUp::Failed => {
            // A profile read/parse failure was already reported by apply_profile.
            if attempted.is_none() {
                notices.borrow_mut().push(NotifEntry::warn(
                    i18n::tr("Couldn't detect a monitor colour profile — use Load profile instead"), now));
            }
        }
    }
    *pending = None;
    if let Some(path) = support::colour_target_path() {
        if support::consume_colour_target(&path, result).is_err() {
            log_event("display colour: could not remove the restart mark");
        }
    }
}

pub(crate) enum Step<'a> {
    Topology,
    Watch {
        now: Instant,
        display_resolved: bool,
        colour_watch_rx: &'a Receiver<support::ColourWatchEvent>,
    },
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step<'_>) {
    match step {
        Step::Topology => retry_topology_listener(frame),
        Step::Watch { now, display_resolved, colour_watch_rx } =>
            watch_output(frame, now, display_resolved, colour_watch_rx),
    }
}

fn retry_topology_listener(frame: &Frame<'_>) {
    let app = frame.app;
    let state = &frame.shared.display_colour;
    let dsub_t = &state.topology_listener_on;
    let dsubtries_t = &state.topology_tries;

    if !dsub_t.get() && dsubtries_t.get() > 0 {
        if install_topology_listener(app) {
            dsub_t.set(true);
            dsubtries_t.set(0);
        } else {
            dsubtries_t.set(dsubtries_t.get() - 1);
            if dsubtries_t.get() == 0 {
                log_event(
                    "display: could not install the WM_DISPLAYCHANGE listener — display changes \
                         are picked up on the next window move instead",
                );
            }
        }
    }
}

pub(crate) fn frame_resolve(frame: &Frame<'_>, now: Instant) -> bool {
    let app = frame.app;
    let state = &frame.shared.display_colour;
    let dact_t = &state.display_active;
    let dadopt_t = &state.display_adopt_refused;
    let dcol_t = &state.display_colors;
    let ddeg_t = &state.display_degraded;
    let dfail_t = &state.display_failed;
    let didlog_t = &state.display_ident_logged;
    let dlive_t = &state.display_live;
    let dmig_t = &state.display_migrated;
    let dmove_t = &state.display_move_at;
    let dopen_t = &state.display_open;
    let dseccount_t = &state.display_section_n;
    let dsw_t = &state.display_switching;
    let dtries_t = &state.display_boot_tries;
    let notif_pending_t = &frame.shared.notices.pending;

    let topology_changed = support::display_topology_dirty_take();
    let display_resolved = display_resolve_due(dtries_t, dmove_t, now, topology_changed);
    if display_resolved {
        // v0.9.62 (B1.2): a DISPLAY CHANGE — an unplug, a resolution change, a Space/arrangement
        // edit — makes the window manager re-place and re-clamp windows, and every one of those
        // arrives at the latch as an ordinary Moved/Resized of a normal window. The
        // expectation set cannot absorb them (we did not ask for them), and they are not the
        // user's chosen size either. Arm the SAME v0.8.66 suppression the unusable-restore
        // branch uses: the first post-change rect is recorded as a placement rather than
        // latched, its settle is swallowed, and the first genuinely different rect — a real
        // user move — latches and returns the gate to Live. Nothing about `LatchGate`'s
        // semantics changes; this is one more mac-only caller of it.
        #[cfg(target_os = "macos")]
        if topology_changed {
            support::arm_latch_suppress();
            log_event(
                "window: display topology changed — latch suppressed until the next real move (a WM re-place is not a user resize)",
            );
        }
        let live_now = support::live_displays();
        // v0.8.108 (audit A2 — the RED): an EMPTY enumeration means UNKNOWN, never "zero
        // displays" (support::live_displays says so in its own contract). Reading it as a real
        // topology uninstalled the calibrated profile, dropped every developed cache onto sRGB,
        // wiped the scalar mirror to disk and rendered every plugged-in monitor as "· not
        // connected" — from ONE failed Win32 call, with nothing to re-arm it. It is a NO-OP now:
        // the last good enumeration stands, the install and the config stand, and the resolve is
        // re-armed on the bounded boot-retry shape (the failure mode this hits is
        // ERROR_INSUFFICIENT_BUFFER when the topology moved between the two calls, i.e. exactly
        // when WM_DISPLAYCHANGE fired — a moment later it answers).
        let degraded = live_now.is_empty();
        let mut adopted: Vec<Adopted> = Vec::new();
        // v0.8.109 (V5): the degraded decision is one pure rule now (`degraded_resolve_plan`) —
        // the retry re-arms on every NEW degraded episode instead of only the first (v0.8.108
        // tucked the re-arm inside the once-per-episode log latch, so once the first 60-tick
        // window was spent the stale list stood until the user happened to move the window),
        // while staying bounded: a window still in flight is left alone rather than restarted at
        // tick rate. The log stays once per episode.
        let plan = if degraded {
            support::degraded_resolve_plan(
                ddeg_t.get(),
                dtries_t.get(),
                dlive_t.list.borrow().is_empty(),
            )
        } else {
            support::degraded_resolve_plan(false, 0, false)
        };
        // v0.8.110: the group-key preference runs BEFORE anything consumes the enumeration —
        // the resolve included. v0.8.109 applied it to a SHADOWED copy inside the else-arm,
        // after `resolve_active_display` had already read the untouched list, so the preferred
        // key never became the active identity: the configured clone member's entry was not
        // installed, and the composer (which looked the active row up by EXACT key) could not
        // find the active display among the live rows at all — so it synthesized a phantom
        // "This display" section beside the real mirrored row, on every single tick.
        let mut live_now = live_now;
        if !degraded {
            // v0.8.109 (V16): a Win+P Duplicate group keys on whichever member the user has
            // already configured, so switching to Duplicate keeps applying the setup he made —
            // instead of whichever target `QueryDisplayConfig` happened to list first.
            support::prefer_configured_group_keys(&mut live_now, &dcol_t.borrow());
        }
        let ident = if degraded { None } else { resolve_active_display(app, &live_now) };
        if degraded {
            if plan.log {
                log_event(
                    "display: the display enumeration answered nothing — keeping the current \
                         colour setup and the last known display list, and retrying briefly",
                );
            }
            ddeg_t.set(true);
            if plan.rearm {
                dtries_t.set(DISPLAY_BOOT_TRIES);
            }
        } else {
            ddeg_t.set(false);
            log_display_identities(&live_now, didlog_t);
            // v0.8.108 (owner ruling 18): PORT-SWAP ADOPTION runs BEFORE the resolve consumes
            // the map, so a launch straight onto a re-ported display installs its own remembered
            // configuration in this very resolve rather than starting it at sRGB.
            adopted = adopt_reconnected_displays(&live_now, dcol_t, dadopt_t);
            *dlive_t.list.borrow_mut() = live_now;
        }
        if dtries_t.get() > 0 {
            // Park the boot retry the moment a display resolves (or after the bounded window).
            dtries_t.set(if ident.is_some() { 0 } else { dtries_t.get() - 1 });
        }
        #[cfg(windows)]
        if let Some(target) = &ident {
            if topology_changed || dact_t.borrow().as_ref().is_none_or(|d| d.key != target.key) {
                refresh_windows_profiles(app, state, target);
            }
        }
        let sections = support::display_section_count(
            &dlive_t.list.borrow(),
            &dcol_t.borrow(),
            ident.as_ref().map(|i| i.key.as_str()),
        );
        let switch_toasted = Cell::new(false);
        if apply_active_display(
            app,
            ident,
            dlive_t,
            dcol_t,
            dact_t,
            dopen_t,
            dsw_t,
            notif_pending_t,
            dmig_t,
            dfail_t,
            sections > 1,
            &switch_toasted,
        ) {
            dlive_t.readings.borrow_mut().output_installed();
        }
        // v0.8.109 (V2): the adoption toast, now that the install verdict for the active display
        // is known. One event, one sentence — and never a claim that something was applied to a
        // display nothing installs for.
        // v0.8.110: …and never a SECOND sentence about the one event either — a re-docking that
        // is both an adoption and a move raised the D4 switch toast and this one, back to back,
        // saying the same thing two ways.
        toast_adoptions(app, &adopted, dact_t, notif_pending_t, switch_toasted.get());
        #[cfg(windows)]
        if !degraded && dact_t.borrow().is_some() {
            finish_colour_restart(frame);
        }
        if !degraded || plan.rebuild {
            // v0.8.109 (V10): the 1↔2-row SEAM. `compose_display_sections` force-expands a lone
            // row (ruling 8: a one-row card has no header, so no control could re-open it) but
            // cannot write that back into the open set — so re-plugging a second display, which
            // does not change the ACTIVE display and therefore does not reset the expansion,
            // left the section the user was reading silently collapsed. Crossing the boundary in
            // EITHER direction re-asserts D1's "the screen you are on, in full".
            let crossed = (dseccount_t.get() <= 1) != (sections <= 1);
            dseccount_t.set(sections);
            if crossed {
                reset_display_expansion(dopen_t, dact_t.borrow().as_ref());
            }
            dlive_t.rebuild(
                app,
                &dcol_t.borrow(),
                dact_t.borrow().as_ref(),
                &dopen_t.borrow(),
                &dfail_t.borrow(),
            );
        }
    }
    display_resolved
}

#[cfg(windows)]
pub(crate) fn follow_windows_profile(
    app: &MainWindow, state: &State, key: &str, reading: &support::DisplayColourSnapshot,
    active: bool,
) -> bool {
    if reading.exemption != support::Exemption::Yes || !reading.mode.windows_manages_colour() {
        return false;
    }
    let Some(profile) = &reading.handed else { return false };
    let Some(bytes) = &profile.bytes else { return false };
    let Some(saved) = state.display_colors.borrow().get(key).cloned() else { return false };
    if !saved.follows_windows() || support::display_entry_unit_conflict(
        saved.unit_id.as_deref(), support::display_unit_id(key).as_deref(),
    ) {
        return false;
    }
    let live = &state.display_live;
    let path = &profile.path;
    let slot = if active { "" } else { key };
    let same_path = std::path::Path::new(&saved.icc_path) == path;
    let installed = active && app.get_output_gamut() == 4 && !app.get_custom_icc_failed()
        && app.get_custom_icc_path().as_str() == saved.icc_path
        && app.get_custom_icc_description().as_str() == saved.icc_description;
    let first_observation = !live.windows_bytes.borrow().contains_key(slot);
    if same_path && (!active || installed) && live.windows_bytes.borrow().get(slot) == Some(bytes)
        && !state.display_failed.borrow().contains(key)
    {
        return false;
    }
    // A broken replacement must not displace a working saved profile. A failed
    // restore, if any, belongs to the ordinary display installer.
    let Ok((label, prof, data)) = parse_display_profile(path, None, bytes.clone()) else { return false };
    live.remember_bytes(slot, true, data);
    if !active && first_observation && same_path && saved.icc_description == label
        && !state.display_failed.borrow().contains(key)
    {
        // A first observation just established the baseline for this inactive display.
        return false;
    }
    if let Some(entry) = state.display_colors.borrow_mut().get_mut(key) {
        entry.icc_path = path.to_string_lossy().into_owned();
        entry.icc_description = label.clone();
    }
    note_display_failure(&state.display_failed, key, false);
    if active {
        // Suppress the mirror while resolving: the old active identity may
        // still be present. Only this display's entry should change.
        state.display_switching.set(true);
        falcon_color::set_custom_profile(prof);
        activate_profile(app, path, true, label);
        app.set_custom_icc_hold_gamut(-1);
        state.display_switching.set(false);
    }
    log_event("display colour: followed Windows' updated display profile");
    true
}

#[cfg(windows)]
fn refresh_windows_profiles(app: &MainWindow, state: &State, target: &support::DisplayIdent) {
    if !support::colour_startup().tick { return; }
    let live = &state.display_live;
    let following: Vec<_> = live.list.borrow().iter().filter(|d| {
        state.display_colors.borrow().get(&d.ident.key).is_some_and(support::DisplayColor::follows_windows)
    }).cloned().collect();
    if following.is_empty() { return; }
    let modes = support::connected_modes(&following);
    for d in following {
        let key = &d.ident.key;
        let Some(&mode) = modes.get(key) else { continue };
        if !mode.windows_manages_colour() { continue; }
        let (exemption, read) = support::legacy_answer(key, &d.hint(), mode);
        let (support::Exemption::Yes, support::LegacyRead::Profile(path)) = (exemption, read) else { continue };
        let now = support::DisplayColourSnapshot {
            mode, exemption, sdr_stem: None, own_profile: false,
            handed: Some(support::WindowsProfile::read(path, true)),
        };
        // A move must still flow through the normal display switch. At startup
        // the first resolved display can replace the pre-show mirror directly.
        let active = d.owns(&target.key) && state.display_active.borrow().as_ref()
            .is_none_or(|prior| d.owns(&prior.key));
        follow_windows_profile(app, state, key, &now, active);
    }
}

fn watch_output(frame: &Frame<'_>, now: Instant, display_resolved: bool, colour_watch_rx: &Receiver<support::ColourWatchEvent>) {
    let app = frame.app;
    let state = &frame.shared.display_colour;
    let displays = &state.display_live;
    if display_resolved {
        support::kick_colour_watch();
    }
    let mut refresh = false;
    // Drain queued readings before checking a move. An unchanged monitor produces
    // no event, so the resolve itself must also check the active output.
    let events = colour_watch_rx.try_iter().map(Some).chain(display_resolved.then_some(None));
    for event in events {
        #[cfg(windows)]
        if let Some(ev) = &event {
            let target = displays.list.borrow().iter().find(|d| d.ident.key == ev.key)
                .map(|d| state.display_active.borrow().as_ref().is_some_and(|id| d.owns(&id.key)));
            if let Some(active) = target {
                refresh |= follow_windows_profile(app, state, &ev.key, &ev.now, active);
            }
        }
        let list = displays.list.borrow();
        let update = displays.readings.borrow_mut().update(
            &list, state.display_active.borrow().as_ref().map(|d| d.key.as_str()),
            event, app.get_output_gamut() == 0,
        );
        refresh |= update.refresh;
        if let Some(line) = update.boot_log {
            log_event(&line);
        }
        if let Some(notice) = update.notice {
            post_colour_notice(frame, now, update.action_key, notice);
        }
    }
    if refresh {
        refresh_sections(app, state);
    }
}

fn post_colour_notice(
    frame: &Frame<'_>, now: Instant, action_key: &str, (level, msg, msg_en): (support::NotifLevel, String, String),
) {
    let app = frame.app;
    let notif_pending_t = &frame.shared.notices.pending;
    let toast_counts_unread_t = &frame.shared.notices.toast_counts_unread;
    let toast_left_t = &frame.shared.notices.toast_left;
    log_event(&format!("display colour: {msg_en}"));
    // Both channels, one sentence (the F13/O39 discipline): the events centre keeps it, and
    // the transient toast puts it in front of someone who is culling and not looking at the
    // bell. `show_transient_toast` is the v0.8.121 (F22) grammar.
    //
    // KNOWN AND CARRIED (verifier note, v0.8.193 — comment only, no behaviour change): a
    // WARN sentence goes to the bell as `NotifEntry::warn` (kind 2) but reaches the toast
    // through `show_transient_toast`, which hard-codes `set_toast_kind(0)` — informational
    // colour. So the same words arrive in two different severities on the two surfaces.
    // That is pre-existing v0.8.121 (F22) grammar shared by every transient-toast caller,
    // not something this round introduced, and changing it is a colour decision across the
    // whole toast layer — an owner line, not a fix to smuggle in here.
    let mut entry = match level {
        support::NotifLevel::Warn => NotifEntry::warn(msg.clone(), now),
        support::NotifLevel::Info => NotifEntry::info(msg.clone(), now),
    };
    entry.acm_key = action_key.to_owned();
    show_transient_toast(app, toast_counts_unread_t, toast_left_t, &msg, 10_000);
    app.set_toast_acm_key(entry.acm_key.as_str().into());
    notif_pending_t.borrow_mut().push(entry);
}

/// Restore the saved name even when the profile at this path has since changed.
pub(crate) fn install_custom_icc(path: &std::path::Path, saved: &str, live: &ConnectedDisplays) -> Result<String, IccFailure> {
    install_profile(path, Some(saved), live)
}

// None requests the handed profile's own description. An empty saved name means a
// normal file pick, even when the file is identical to one Windows handed out.
fn install_profile(path: &std::path::Path, saved: Option<&str>, live: &ConnectedDisplays) -> Result<String, IccFailure> {
    let (label, prof, _bytes) = read_display_icc(path, saved)?;
    #[cfg(windows)]
    live.remember_bytes("", saved != Some(""), _bytes.clone());
    #[cfg(not(windows))]
    let _ = live;
    // v0.8.47: log the parsed tone-curve summary (curv/para type, per-channel, inverse-LUT size) + the
    // effective gamma — the parsed parameters were previously never surfaced, which hurt field diagnosis.
    let summary = format!("{} | γ≈{:.3}", prof.trc_summary, prof.gamma);
    falcon_color::set_custom_profile(prof);
    // v0.9.21 (item 2): stash the SAME bytes for the macOS CAMetalLayer colorspace tag — the layer
    // is tagged with CGColorSpaceCreateWithICCData over exactly what the colour chain parsed, so
    // the tag matches the chain by construction. Stashed only AFTER a successful parse+install
    // (a rejected profile must never become the layer tag). set_custom_profile bumped the gen
    // above, so the next apply re-tags under the new key. v0.8.107: `read_display_icc` hands the
    // bytes back precisely so this stash stays tied to the install, not to the mere parse — a
    // per-display VALIDATION of another screen's profile must not re-tag this screen's layer.
    #[cfg(target_os = "macos")]
    support::set_active_custom_icc_bytes(&_bytes);
    // v0.9.10 (Mac fix 4): the Mac arm additionally logs the parsed profile description (None = fell back
    // to the file stem). Windows log line is byte-identical (the pre-v0.9.10 format, unextended).
    #[cfg(target_os = "macos")]
    {
        let desc = support::icc_description(&_bytes);
        log_event(&format!(
            "custom output profile loaded: {label} ({}) [{summary}] desc={desc:?}",
            path.display()
        ));
    }
    #[cfg(not(target_os = "macos"))]
    log_event(&format!("custom output profile loaded: {label} ({}) [{summary}]", path.display()));
    Ok(label)
}

/// v0.8.107: read + VALIDATE a display profile WITHOUT installing it — everything
/// [`install_custom_icc`] does except the process-global writes (the profile slot and, on macOS,
/// the CAMetalLayer tag bytes).
///
/// The per-display Settings sections need exactly this: a profile chosen for a display the window
/// is NOT on must be refused at the click if it is a LUT/cLUT/CMYK file (or unreadable), but it
/// must not become the live transform — the process holds ONE installed profile and it belongs to
/// the active display. Without the split, a per-display pick would either install the wrong
/// display's profile or accept an unusable file silently and fail on some future switch.
///
/// The watcher and this reader share one 64 MiB limit. Both pass the exact
/// bytes read to validation and installation, including the Mac layer tag.
fn read_display_icc(
    path: &std::path::Path,
    saved: Option<&str>,
) -> Result<(String, falcon_color::CustomProfile, Arc<Vec<u8>>), IccFailure> {
    let bytes = support::read_profile_bytes(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidData {
            log_event("custom output profile exceeds the 64 MiB limit — treated as unreadable");
        }
        IccFailure::Unreadable
    })?;
    parse_display_profile(path, saved, Arc::new(bytes))
}

fn parse_display_profile(
    path: &std::path::Path, saved: Option<&str>, bytes: Arc<Vec<u8>>,
) -> Result<(String, falcon_color::CustomProfile, Arc<Vec<u8>>), IccFailure> {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Custom").to_string();
    #[cfg(windows)]
    let label = match saved {
        None => falcon_color::icc_description(&bytes).filter(|s| !s.is_empty()).unwrap_or(stem),
        Some("") => stem,
        Some(name) => name.to_owned(),
    };
    #[cfg(not(windows))]
    let _ = saved;
    #[cfg(target_os = "macos")]
    let label = support::icc_description(&bytes).unwrap_or(stem);
    #[cfg(not(any(windows, target_os = "macos")))]
    let label = stem;
    let prof = falcon_color::parse_display_icc(&bytes, label.clone())
        .ok_or(IccFailure::NotMatrixTrc)?;
    Ok((label, prof, bytes))
}

/// v0.8.100 (A4 / design-sweep O31): the boot-time state for a REMEMBERED custom output profile that
/// failed to install — returns `(session_gamut, warn_line, recover_with_auto_detect)`.
///
/// The old arm logged one line, silently dropped the session to sRGB, and left the app's
/// `custom-icc-path` property empty, so the very next periodic settings save wiped the remembered
/// path off disk. A re-calibration (i1Profiler/DisplayCAL writes a new filename), a profile on a
/// volume that wasn't mounted at launch, or a temporarily-unreadable file therefore became a
/// PERMANENT loss of the setting — and the photographer culled a whole session in sRGB believing he
/// was in his calibrated profile, with nothing on screen saying otherwise.
///
/// The path is now always kept (the caller writes it back); this decides the two things that vary:
/// the SESSION gamut (Custom → sRGB fallback; any other selection is untouched, because a saved
/// path is restored regardless of the startup gamut) and the honest line the card + toast share.
/// Pure — `path` is a string, no filesystem access — so it is unit-testable on any host.
///
/// v0.8.104 (Round-A C12): the returned line is the FACT ONLY. It used to end "…or load it again
/// below", one sentence composed once for THREE surfaces — and "below" exists on exactly one of
/// them. The toast (guaranteed on every failed boot, and the only surface the user cannot miss)
/// carried no route at all, and on the welcome card the sole picker affordance is ABOVE the
/// sentence. Each surface now appends its own directional clause: the Settings card "Or load it
/// again below.", the welcome card "Or use Auto-detect above.", and the toast an actual
/// **Open Settings** pill (owner ruling: a plain open, no deep link). Same split the house already
/// uses for state-derived copy — one Rust-composed fact, per-surface direction.
///
/// The recovery direction depends on how Falcon obtained the profile. Show the saved
/// description for a Windows-supplied profile and a role for Falcon's own profile file.
/// Both are recovered with Auto-detect. A manual pick keeps its filename and Load direction.
#[cfg(test)]
pub(crate) fn custom_icc_failure_state(persisted_gamut: i32, path: &str, display: &str) -> (i32, String, bool) {
    profile_failure(persisted_gamut, path, display, "")
}

fn profile_failure(persisted_gamut: i32, path: &str, display: &str, description: &str) -> (i32, String, bool) {
    let file = std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(path);
    // "your monitor profile “X”" vs "your auto-detected monitor profile" — the second names a ROLE,
    // because the app chose that filename and it identifies nothing to the person reading it.
    // v0.8.107: the check is a PREFIX now — the artifact is per-display
    // (`monitor_detected_<key-hash>.icc`), and the pre-v0.8.107 single-display file is still ours.
    let artifact = description.is_empty() && support::is_auto_detect_icc_file(file);
    let file = if description.is_empty() { file } else { description };
    // v0.8.107: …and WHICH SCREEN it is about, when that is known. With per-display configuration
    // two sections can carry a failure at once, and "Your monitor profile “X” isn't available" in
    // both would be two identical sentences about two different screens. Empty (the boot arm, which
    // runs pre-show — winit enumerates zero monitors then) reproduces the v0.8.105 copy byte for
    // byte; the first post-show resolution recomposes it with the name.
    // Language packs: every case is one whole sentence (which profile, whether a screen is named,
    // what this session shows), so a pack can order the profile, the screen and the verdict.
    let session = if persisted_gamut == 4 { 0 } else { persisted_gamut };
    let warn = match (persisted_gamut == 4, artifact, display.is_empty()) {
        (true, true, true) => i18n::tr(
            "Your auto-detected monitor profile isn't available — showing sRGB for now. Falcon will try it again next launch.",
        )
        .to_string(),
        (true, true, false) => tr_format!(
            "Your auto-detected monitor profile for {display} isn't available — showing sRGB for now. Falcon will try it again next launch.",
            display = display
        ),
        (true, false, true) => tr_format!(
            "Your monitor profile “{file}” isn't available — showing sRGB for now. Falcon will try it again next launch.",
            file = file
        ),
        (true, false, false) => tr_format!(
            "Your monitor profile “{file}” for {display} isn't available — showing sRGB for now. Falcon will try it again next launch.",
            file = file,
            display = display
        ),
        // Not the active gamut, so nothing about THIS session's colour changed — but the Custom chip
        // would otherwise silently stop working, so the card still says why.
        (false, true, true) => i18n::tr(
            "Your auto-detected monitor profile isn't available. Falcon will try it again next launch.",
        )
        .to_string(),
        (false, true, false) => tr_format!(
            "Your auto-detected monitor profile for {display} isn't available. Falcon will try it again next launch.",
            display = display
        ),
        (false, false, true) => tr_format!(
            "Your saved monitor profile “{file}” isn't available. Falcon will try it again next launch.",
            file = file
        ),
        (false, false, false) => tr_format!(
            "Your saved monitor profile “{file}” for {display} isn't available. Falcon will try it again next launch.",
            file = file,
            display = display
        ),
    };
    (session, warn, artifact || !description.is_empty())
}

/// v0.8.104 (Round-A C10): does an output-gamut pick supersede the boot-failure "hold the Custom
/// selection" latch? Only when it is a REAL change. Pure, one line, and the whole of the C10 defect —
/// so it is unit-testable rather than buried in the `on_set_output_gamut` closure.
///
/// The no-op click is the dangerous one: in a boot-failure session the live gamut is sRGB and the
/// hold is Custom, so the sRGB chip is the LIT chip; clicking it changes nothing visible and used to
/// destroy the remembered selection on the next periodic save.
pub(crate) fn gamut_pick_clears_hold(live: i32, picked: i32) -> bool {
    live != picked
}

/// v0.8.104 (Round-A C8): the boot RESTORE-FAILURE arm as a pure-ish function — the app writes plus
/// the session gamut, in ONE place both `main()` and the rig test call.
///
/// A4's two guarding tests stated falsifiers they could not honour: the test hand-wrote the four
/// `set_*` calls itself, so deleting `main()`'s `set_custom_icc_path` line — the line that IS the
/// data-loss fix, the one that stops the next periodic save wiping a remembered profile off disk
/// forever — left the whole suite green. Extracting the arm is what makes the stated falsifiers true:
/// mutate this body and the assertions actually break.
///
/// Returns `(session_gamut, warn)`; the caller logs and pushes the notice (which needs `Instant` and
/// the pending queue, neither of which belongs in a decision function).
pub(crate) fn custom_icc_boot_apply(
    app: &MainWindow,
    persisted_gamut: i32,
    path: &str,
    // v0.8.107: the display this profile belongs to, when known. EMPTY at boot by construction —
    // the window is not shown yet, so no display can be resolved — and the first post-show
    // active-display resolution recomposes the sentence with the name.
    display: &str,
) -> (i32, String) {
    let description = app.get_custom_icc_description();
    let (session, warn, auto) = profile_failure(persisted_gamut, path, display, &description);
    if !description.is_empty() {
        let chip = support::custom_chip_label(&description);
        app.set_custom_gamut_long(support::custom_gamut_label_is_long(&chip, fit_text(app)));
        app.set_custom_gamut_label(chip.into());
    }
    // KEEP the remembered path — a transient unavailability (unmounted volume, mid-recalibration
    // rewrite) must not become a permanent loss. THIS is the data-loss fix.
    app.set_custom_icc_path(path.into());
    app.set_custom_icc_failed(true);
    app.set_custom_icc_warn(warn.as_str().into());
    // v0.8.105 (W13): which CONTROL the Settings card should point at. This flag is written here and
    // only here, beside the `custom_icc_failed` that mounts the row that reads it.
    app.set_custom_icc_auto(auto);
    if persisted_gamut == 4 {
        // Persist the CUSTOM selection even though this session renders sRGB, so the next launch's
        // retry restores the whole setup rather than just the chip.
        app.set_custom_icc_hold_gamut(4);
    }
    (session, warn)
}

/// Install a custom output ICC and arm the UI for it — the shared success/failure arm used by BOTH
/// the file picker (`on_pick_custom_icc`) and auto-detect (`on_detect_monitor_icc`). On success arm the
/// Custom chip (label + path) and switch to the Custom gamut; on failure (not a matrix/TRC display
/// profile) show the standard profile-error toast. (C3 — was duplicated verbatim in both handlers.)
fn arm_custom_icc(a: &MainWindow, path: &std::path::Path, handed: bool, live: &ConnectedDisplays, notif: &Rc<RefCell<Vec<NotifEntry>>>) -> bool {
    match install_profile(path, (!handed).then_some(""), live) {
        Ok(label) => {
            activate_profile(a, path, handed, label);
            a.set_gamut_detect_note("".into());
            true
        }
        Err(why) => { push_profile_error(a, notif, why); false }
    }
}

fn activate_profile(app: &MainWindow, path: &std::path::Path, handed: bool, label: String) {
    let chip = support::custom_chip_label(&label);
    app.set_custom_gamut_long(support::custom_gamut_label_is_long(&chip, fit_text(app)));
    app.set_custom_gamut_label(chip.into());
    app.set_custom_icc_description(if handed { label.into() } else { "".into() });
    app.set_custom_icc_path(path.to_string_lossy().to_string().into());
    app.set_custom_icc_failed(false);
    app.set_custom_icc_warn("".into());
    app.set_custom_icc_auto(false);
    app.invoke_set_output_gamut(4);
}

/// v0.8.107: WHICH live display the window is on. PURE, so the matching rule is table-testable and
/// so it can never quietly degrade: GDI device name (Windows' exact key) → macOS display id →
/// EXACT origin, and nothing else. There is deliberately no nearest-monitor step — a wrong answer
/// here configures the wrong panel, which is the harm class v0.8.104 (C6/C11) and v0.8.105 (W11)
/// closed for auto-detect, arriving through a different door.
fn match_live_display(list: &[support::LiveDisplay], hint: &support::DisplayHint) -> Option<usize> {
    if let Some(d) = hint.device.as_deref().filter(|d| !d.is_empty()) {
        return list
            .iter()
            .position(|l| l.device.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(d)));
    }
    if let Some(id) = hint.native_id {
        return list.iter().position(|l| l.native_id == Some(id));
    }
    hint.origin.and_then(|o| list.iter().position(|l| l.origin == Some(o)))
}

/// v0.8.107: the ACTIVE display's identity — the display `current_monitor()` resolves for the main
/// window (design §1; straddling two monitors, winit's answer wins, no overlap-fraction logic).
///
/// `None` means UNIDENTIFIABLE, and the caller must then do NOTHING — keep the install, the config
/// and the card exactly as they are (`apply_active_display` early-returns on `None`).
///
/// v0.8.108 (audit A2 — the RED): this used to mint a WEAK (size, origin) key whenever the match
/// failed, and `apply_active_display` then processed that as an ordinary move to a different,
/// UNCONFIGURED display. A momentary `QueryDisplayConfig` failure — which is precisely what happens
/// when the topology changes between the two calls, i.e. exactly when `WM_DISPLAYCHANGE` fired —
/// therefore uninstalled the photographer's calibrated profile, dropped every developed cache onto
/// sRGB, wiped the scalar mirror to disk, and rendered every plugged-in display as "(not connected)"
/// beside a duplicate row for the screen he was sitting in front of. Nothing re-armed.
///
/// A refusal and "identified by geometry" are not the same answer, so they no longer share an exit.
///
/// v0.8.109 (V3): …and A2's fix asked for exactly TWO answers, where v0.8.108 shipped one. The
/// REFUSAL belongs to the EMPTY enumeration (the tick's `degraded` flag, which never reaches here).
/// A NON-EMPTY list whose rows simply did not match the window's hint is a different fact — the walk
/// skipped a display, or `DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME` failed for the very row the
/// window is on — and it still falls back to the WEAK (size, origin) identity, flagged `weak: true`,
/// exactly as v0.8.107 did.
///
/// Refusing there had a quiet, permanent cost: `apply_active_display` returns before seeding
/// `display_active`, and `sync_active_display_entry` early-returns on `None` — so every colour
/// change made through the chokepoint all session went to the legacy scalars and NEVER into that
/// display's entry, and the next launch (which resolves fine) re-installed the older stored
/// configuration over the user's last choice, silently, because ruling 12 made the boot resolve
/// toast-free.
fn resolve_active_display(
    app: &MainWindow,
    live: &[support::LiveDisplay],
) -> Option<support::DisplayIdent> {
    let (hint, size) = window_display_facts(app);
    if let Some(i) = match_live_display(live, &hint) {
        return Some(live[i].ident.clone());
    }
    if live.is_empty() {
        // Belt: the tick already reads an empty enumeration as UNKNOWN and never calls this.
        return None;
    }
    support::derive_display_ident(&support::DisplayFacts {
        stable: None,
        friendly: None,
        size,
        origin: hint.origin,
    })
}

/// v0.8.107: is an active-display resolve due this tick? Pure over the two latches, so the whole
/// cadence (boot retry, move debounce, topology flag) is one testable decision instead of three
/// inline `if`s buried in a 700-line tick.
fn display_resolve_due(
    boot_tries: &Cell<u32>,
    pending_move: &Cell<Option<Instant>>,
    now: Instant,
    topology_changed: bool,
) -> bool {
    if topology_changed {
        pending_move.set(None); // the topology answer supersedes a pending move settle
        return true;
    }
    if boot_tries.get() > 0 {
        return true;
    }
    match pending_move.get() {
        Some(t) if now.duration_since(t) >= DISPLAY_MOVE_QUIET => {
            pending_move.set(None);
            true
        }
        _ => false,
    }
}

/// v0.8.107: keep the ACTIVE display's map entry in step with the live scalars.
///
/// Called from the `on_set_output_gamut` CHOKEPOINT — the one writer of the live gamut — so every
/// route that changes colour (a chip, the file picker, auto-detect, the boot restore) updates that
/// display's entry without any of them having to know which display is live.
///
/// Resetting a connected display to plain sRGB with no profile REMOVES its entry (design D2): that
/// is the "forget this display" affordance, and it is what keeps the section list to real choices
/// instead of every screen the laptop has ever been plugged into.
pub(crate) fn sync_active_display_entry(
    app: &MainWindow,
    colors: &RefCell<DisplayColorMap>,
    active: &RefCell<Option<support::DisplayIdent>>,
) {
    let Some(ident) = active.borrow().clone() else { return };
    let entry = support::DisplayColor {
        // The HOLD, not the live index: in a boot-failure session the live gamut is the sRGB
        // fallback while the user's actual selection is Custom, and writing the fallback here would
        // lose his profile on the next save — per display this time (the v0.8.100 data loss).
        gamut: support::persisted_output_gamut(
            app.get_custom_icc_hold_gamut(),
            app.get_output_gamut(),
        ),
        icc_path: app.get_custom_icc_path().to_string(),
        auto_srgb: false,
        icc_description: app.get_custom_icc_description().to_string(),
        name: ident.name.clone(),
        weak: ident.weak,
        // v0.8.110: every write STAMPS the panel it was made for — this is the backfill path for a
        // pre-v0.8.110 entry, and the only place an entry the user is actively editing is created.
        // A deliberate colour choice made on the screen in front of him wins over whatever an
        // earlier panel left under this (port-scoped) key; the section already said so.
        unit_id: support::display_unit_id(&ident.key),
    };
    let mut m = colors.borrow_mut();
    if entry.is_default() {
        m.remove(&ident.key);
    } else {
        m.insert(ident.key.clone(), entry);
    }
}

/// v0.8.107: install the ACTIVE display's colour configuration. Returns true when the effective
/// configuration actually CHANGED (the log line the owner asked for, design D4 — silent otherwise).
///
/// This is the whole per-display switch:
///   1. **Migration** (the ONE-TIME upgrade only): the legacy scalars become this display's entry,
///      gated on the persisted marker (`support::display_migration_due`).
///   2. **Name refresh** — a pure label update, never a configuration change.
///   3. **The effective entry** (`support::resolve_active_entry`); an unconfigured display is sRGB.
///   4. **The no-op gate**: if the entry already equals what is PERSISTED (the mirror), nothing is
///      installed. Crossing between two identically-configured displays must not drop every
///      developed cache — it is the app's heaviest single action.
///   5. **Install**, routed through `invoke_set_output_gamut` — the unchanged chokepoint. The ICC is
///      re-parsed from the entry's path, so falcon-color's `CUSTOM_GEN` bumps and every
///      `cm_bake_key` consumer self-invalidates exactly as a manual chip click makes it.
///
/// `switching` suppresses the chokepoint's own write-back for the duration: here the ENTRY is the
/// source of truth, and the session's temporary sRGB fallback must never be mirrored back over it.
#[expect(clippy::nonminimal_bool, reason = "the condition is written as the rule reads; the minimised form would regroup or reorder what is evaluated")]
pub(crate) fn apply_active_display(
    app: &MainWindow,
    ident: Option<support::DisplayIdent>,
    live: &ConnectedDisplays,
    colors: &RefCell<DisplayColorMap>,
    active: &RefCell<Option<support::DisplayIdent>>,
    open: &RefCell<BTreeSet<String>>,
    switching: &Cell<bool>,
    notif: &Rc<RefCell<Vec<NotifEntry>>>,
    // v0.8.108 (audit A1): the PERSISTED one-shot migration marker, as the process holds it.
    migrated: &Cell<bool>,
    // v0.8.108 (audit A11): keys whose profile Falcon actually TRIED and failed to install this
    // session. A fact about a real attempt, so a display that proved unloadable keeps its dimmed
    // chip, its warning and its recovery copy after the window moves off it.
    failed: &RefCell<BTreeSet<String>>,
    // v0.8.108 (audit A16 / owner ruling 10): does the card hold 2+ sections? The failure sentence
    // names the display only then — on a one-screen machine the name is noise, and the v0.8.105 copy
    // stays byte-identical.
    multi: bool,
    // v0.8.110: did this call raise the D4 SWITCH toast (which always names the ACTIVE display)? An
    // adoption that coincides with a move is ONE event, and `toast_adoptions` must not describe it a
    // second time — the same "one event, one toast" rule the failure arm has enforced since v0.8.107.
    switch_toasted: &Cell<bool>,
) -> bool {
    switch_toasted.set(false);
    let Some(ident) = ident else {
        // v0.8.108 (audit A2): an unidentifiable resolve is a NO-OP, not a switch. Keep the install,
        // the config and the card exactly as they are.
        return false;
    };
    let first = active.borrow().is_none();
    // (1) THE MIGRATION — the one-time upgrade, gated on the PERSISTED marker rather than on "this
    // process has not resolved yet" plus "this display has no entry". That pair was a per-DISPLAY
    // test wearing an upgrade's clothes: every launch, the first unconfigured display the window
    // landed on was given the legacy scalars, i.e. the mirror of whichever screen was active at the
    // last quit (audit A1). Reads the PERSISTED gamut (the hold when one is armed), so a boot whose
    // profile failed does not create the entry as the sRGB fallback.
    //
    // v0.8.109 (the TWINS ruling): a SESSION-ONLY display is skipped here — both halves. Its entry
    // never reaches disk (`build_settings` filters `twin:` keys), so migrating onto it would write
    // the marker while the scalars it was supposed to consume went nowhere, stranding a whole
    // upgrade the same way A1's early-out exists to prevent. The migration is simply still owed, and
    // the next resolve onto a display that CAN be remembered performs it.
    let session_only = support::is_session_only_key(&ident.key);
    // v0.8.110 (the twins ruling, SECOND HALF): the per-unit identity of the panel that is on this
    // key RIGHT NOW, against the one the stored entry was written for. Read before anything touches
    // the map, so a migration this call performs cannot be judged against its own product.
    let live_unit = support::display_unit_id(&ident.key);
    let stored_unit = colors.borrow().get(&ident.key).and_then(|e| e.unit_id.clone());
    let unit_conflict =
        support::display_entry_unit_conflict(stored_unit.as_deref(), live_unit.as_deref());
    let migration_owed = support::display_migration_due(migrated.get(), &colors.borrow());
    if !session_only && migration_owed {
        let legacy_gamut = support::persisted_output_gamut(
            app.get_custom_icc_hold_gamut(),
            app.get_output_gamut(),
        );
        let legacy_path = app.get_custom_icc_path().to_string();
        let made = support::migrate_legacy_scalars(
            &colors.borrow(),
            &ident,
            legacy_gamut,
            &legacy_path,
            live_unit.clone(),
        );
        if let Some(e) = made {
            log_event(&format!(
                "display colour: migrated the saved gamut/profile onto {} ({}) — the legacy scalars stay as its mirror",
                ident.name, ident.key
            ));
            colors.borrow_mut().insert(ident.key.clone(), e);
        }
    }
    // …and the marker is written at the FIRST post-show resolve regardless of outcome, so nothing
    // can re-arm it: not an untouched install (nothing to migrate), not a user who pressed Remove on
    // every display he ever configured. The next periodic save carries it to disk.
    if !session_only {
        migrated.set(true);
    }
    // (2) keep the entry's stored NAME/strength fresh — a label refresh, not a configuration edit.
    //
    // v0.8.110: skipped entirely for a CONTRADICTED entry. That entry describes another physical
    // panel, and stamping this monitor's name (or its per-unit id) onto it would launder the very
    // contradiction the section is about to state. The BACKFILL is the other half: a pre-v0.8.110
    // entry has no stored id, so the first write under it records the panel it is really for — from
    // then on a cable swap is detectable rather than silent.
    if !unit_conflict {
        let mut m = colors.borrow_mut();
        if let Some(e) = m.get_mut(&ident.key) {
            if !ident.name.is_empty() {
                e.name = ident.name.clone();
            }
            e.weak = ident.weak;
            if e.unit_id.is_none() {
                e.unit_id = live_unit.clone();
            }
        }
    }
    let moved = active.borrow().as_ref().is_none_or(|a| a.key != ident.key);
    *active.borrow_mut() = Some(ident.clone());
    if moved {
        // D1: "the active display starts expanded, others start collapsed" — re-asserted when the
        // window lands on a different screen, so the card is always about where you are now.
        reset_display_expansion(open, Some(&ident));
    }
    // The boot arm composed its failure sentence pre-show, when no display could be named. Now that
    // one can be, recompose it — so a two-monitor user is never shown the same sentence twice with
    // no way to tell which screen it is about.
    //
    // v0.8.108 (audit A16 / owner ruling 10): only on a card that really has 2+ sections. On a
    // one-screen machine the name answered a question nobody could be asking, and it made the toast
    // already queued (composed nameless, pre-show) and the card behind it state one fact in two
    // different sentences — the invariant main_window.slint's own comment claims. So: name it only
    // when the name disambiguates, and when it IS added, RESTATE the queued notice at the same
    // moment, so the two surfaces are one sentence by construction rather than by luck of timing.
    if multi && app.get_custom_icc_failed() && !ident.name.is_empty() {
        let persisted = support::persisted_output_gamut(
            app.get_custom_icc_hold_gamut(),
            app.get_output_gamut(),
        );
        let was = app.get_custom_icc_warn().to_string();
        let (_, warn, auto) =
            profile_failure(persisted, &app.get_custom_icc_path(), &ident.name, &app.get_custom_icc_description());
        app.set_custom_icc_warn(warn.as_str().into());
        app.set_custom_icc_auto(auto);
        if warn != was && !was.is_empty() {
            for e in notif.borrow_mut().iter_mut().filter(|e| e.text == was) {
                e.text = warn.clone();
            }
        }
    }
    // v0.8.110: a SESSION-ONLY display with the ONE-TIME migration still owed stops HERE — the A1
    // early-out shape, one step further down.
    //
    // v0.8.109 skipped the migration and the marker for a `twin:` key and then fell straight through
    // into the install below. That display has no entry (nothing may be written under a positional
    // key), so the install resolved the DEFAULT entry and drove the session to plain sRGB with no
    // profile — and the legacy scalars are a MIRROR of the active display, so the next ~1 s autosave
    // wrote sRGB + "" over the un-migrated gamut and ICC path. The migration then found default
    // scalars, had nothing to migrate, and the upgrade was gone: the marker was never burned, so it
    // re-ran every launch, on scalars it had already erased. Skipping the marker without skipping
    // the install destroyed exactly what the skip existed to protect.
    //
    // So the owed scalars STAND, untouched, until a display that can actually be remembered
    // resolves — which is the same answer `apply_active_display(app, None, …)` gives, for the same
    // reason. Once the migration is no longer owed, a twin resolves and installs like any other
    // display; only this one state refuses.
    if session_only && migration_owed {
        if moved {
            log_event(&format!(
                "display colour: {} ({}) is identified only by where it sits, so nothing can be \
                 remembered for it — holding the saved gamut/profile as they are until a display \
                 that CAN be remembered resolves",
                ident.name, ident.key
            ));
        }
        return false;
    }
    // (3) + (4): what this display wants, versus what the mirror says is installed.
    //
    // v0.8.110 (the twins ruling, SECOND HALF): a CONTRADICTED entry is not this display's
    // configuration at all — it was written for a different panel of the same model, and the key
    // moved between them because the key names the PORT. Falling back to the default entry is the
    // same answer an unconfigured display gets (sRGB, no profile), which is recoverable; installing
    // the other panel's calibrated profile is not, and it would then be re-saved under this key.
    let entry = if unit_conflict {
        if moved {
            log_event(&support::display_unit_mismatch_log(
                &ident.key,
                stored_unit.as_deref().unwrap_or("?"),
                live_unit.as_deref().unwrap_or("?"),
            ));
        }
        support::DisplayColor::default()
    } else {
        support::resolve_active_entry(&colors.borrow(), Some(&ident.key))
    };
    let persisted_gamut = support::persisted_output_gamut(
        app.get_custom_icc_hold_gamut(),
        app.get_output_gamut(),
    );
    // A missing generated file held at pre-show has not had its per-display
    // retry yet, even if the saved path still matches the mirror.
    let deferred = first && !entry.icc_description.is_empty()
        && app.get_custom_icc_hold_gamut() == 4 && !app.get_custom_icc_failed();
    if !deferred && entry.gamut == persisted_gamut && entry.icc_path == app.get_custom_icc_path().as_str()
        && entry.icc_description == app.get_custom_icc_description().as_str() {
        // Already installed (the boot arm, or an identically-configured neighbour). The live scalars
        // therefore ARE this display's configuration, failure state included — so record it here
        // too, or a boot-time profile failure would vanish from the card the moment the window moved
        // off that screen (audit A11).
        note_display_failure(failed, &ident.key, app.get_custom_icc_failed());
        return false;
    }
    // (5) INSTALL.
    switching.set(true);
    app.set_custom_icc_description(entry.icc_description.as_str().into());
    let mut install_ok = false;
    if !entry.icc_path.is_empty() {
        match install_custom_icc(std::path::Path::new(&entry.icc_path), &entry.icc_description, live) {
            Ok(label) => {
                let chip = support::custom_chip_label(&label);
                app.set_custom_gamut_long(support::custom_gamut_label_is_long(&chip, fit_text(app)));
                app.set_custom_gamut_label(chip.into());
                app.set_custom_icc_path(entry.icc_path.as_str().into());
                app.set_custom_icc_failed(false);
                app.set_custom_icc_warn("".into());
                app.set_custom_icc_auto(false);
                install_ok = true;
                note_display_failure(failed, &ident.key, false);
            }
            Err(_) => {
                // Same honesty contract as the boot arm (A4), per display: KEEP the path, say so,
                // and let this session render the sRGB fallback.
                let (_, warn, auto) =
                    profile_failure(entry.gamut, &entry.icc_path, &ident.name, &entry.icc_description);
                app.set_custom_icc_path(entry.icc_path.as_str().into());
                app.set_custom_icc_failed(true);
                app.set_custom_icc_warn(warn.as_str().into());
                app.set_custom_icc_auto(auto);
                let chip = entry.custom_label();
                app.set_custom_gamut_long(support::custom_gamut_label_is_long(&chip, fit_text(app)));
                app.set_custom_gamut_label(chip.into());
                // v0.8.108 (audit A11): this session has now PROVED that this display's profile does
                // not load. The fact belongs to the display, not to the live scalars, so the card
                // keeps saying it after the window moves away.
                note_display_failure(failed, &ident.key, true);
                if entry.gamut == 4 {
                    notif
                        .borrow_mut()
                        .push(NotifEntry::warn(warn, Instant::now()).with_open_settings());
                }
            }
        }
    } else {
        // This display has no profile of its own. The Custom chip must NOT keep the previous
        // display's profile name — it would offer to select a profile that is not this screen's.
        app.set_custom_icc_path("".into());
        app.set_custom_gamut_label(i18n::tr("Custom…").into());
        // The same gate as every other Custom label (false for the English bare form, as before).
        app.set_custom_gamut_long(support::custom_gamut_label_is_long(i18n::tr("Custom…"), fit_text(app)));
        app.set_custom_icc_failed(false);
        app.set_custom_icc_warn("".into());
        app.set_custom_icc_auto(false);
        note_display_failure(failed, &ident.key, false);
    }
    let session = if entry.gamut == 4 && !install_ok { 0 } else { entry.gamut };
    app.invoke_set_output_gamut(session);
    // The per-entry hold, set AFTER the chokepoint (which clears it on a real change).
    app.set_custom_icc_hold_gamut(support::entry_hold_gamut(entry.gamut, install_ok));
    switching.set(false);
    log_event(&format!(
        "display colour: {} ({}) → {}",
        ident.name,
        ident.key,
        Gamut::from_i32(session).label()
    ));
    // v0.8.107 (owner ruling D4): a REAL change gets a real notification naming the screen and the
    // setting now applied — moving a window between monitors is infrequent and deliberate, so
    // silence would leave the photographer guessing which profile he is judging colour through. A
    // move between identically-configured displays returned above, and says nothing at all. The
    // failure arm already pushed its own (louder) warning, so this would be the second toast about
    // one event — skip it there.
    //
    // v0.8.108 (owner ruling 12): …and NOT at boot. D4's toast means "you just moved"; the FIRST
    // post-show resolve is not a change the user made, it is the app finding out where it already
    // is. A launch-time toast on every re-docking is noise, and the colour card is one click away.
    // The log line above still records it, so the boot state is never silent to a field log.
    if !first && !(entry.gamut == 4 && !install_ok) {
        let chip = support::gamut_chip_label(session, &app.get_custom_gamut_label());
        notif.borrow_mut().push(NotifEntry::info(
            support::display_switch_toast(&ident.name, &chip),
            Instant::now(),
        ));
        // v0.8.110: this sentence has now described the active display's new setting. An adoption of
        // that same display in the same event must not say it again in different words.
        switch_toasted.set(true);
    }
    true
}

/// v0.8.108 (audit A11): record — or clear — "this session tried this display's profile and it did
/// not load". Session-scoped by design: it is a fact about an ATTEMPT, so it must not survive into a
/// launch that has not made one, and it must not be persisted as if it were a property of the file.
fn note_display_failure(failed: &RefCell<BTreeSet<String>>, key: &str, yes: bool) {
    let mut f = failed.borrow_mut();
    if yes {
        f.insert(key.to_string());
    } else {
        f.remove(key);
    }
}

/// v0.8.108 (owner ruling 18): PORT-SWAP ADOPTION. A display that turns up under a brand-new stable
/// key, but whose EDID hardware identity matches exactly one configured-but-disconnected entry, is
/// the same monitor on a different connector — so it takes its own configuration back.
///
/// Runs BEFORE the active-display resolve consumes the map, so a launch straight onto the re-ported
/// display installs the adopted setup in that very resolve. Independent of the migration marker:
/// this is not an upgrade, it is a reconnection, and it must work in every later session too.
///
/// NOT silent (the owner's ruling): the photographer is now judging colour through a profile a
/// heuristic chose for him, so it is named, with the setting it applied and a route to change it.
/// Once per adoption, not per launch — the re-keyed entry matches its own key from then on.
///
/// v0.8.109 (V2): the re-key happens here, the TOAST does not. This runs BEFORE
/// `apply_active_display`, so a toast pushed from the loop asserted a setting was applied before any
/// install was attempted — and for a display that is not the one the window is on, none ever is. The
/// adoptions are RETURNED and the caller raises one sentence per event, after the outcome is known.
///
/// v0.8.109 (the TWINS ruling): the identity adoption matches on is now per-UNIT
/// ([`support::display_unit_id`]) on BOTH sides. A model-only id — a Windows monitor whose EDID
/// carries no serial, a macOS panel whose `CGDisplaySerialNumber` is 0 — never adopts and is never
/// adopted, because the guard that made adoption safe counts orphan ENTRIES, not physical panels.
/// The refusal is logged ONCE per display per session; the stale row stays on the card, which is the
/// honest surface for "Falcon does not know whether this is the same monitor".
fn adopt_reconnected_displays(
    live: &[support::LiveDisplay],
    colors: &RefCell<DisplayColorMap>,
    // Keys whose adoption refusal this session has already explained. A refusal is a standing state,
    // not an event: it is re-derived on every resolve, so without this the same sentence would be
    // written on every window move for the life of the session.
    refused_logged: &RefCell<BTreeSet<String>>,
) -> Vec<Adopted> {
    let plan = support::plan_display_adoptions(live, &colors.borrow(), support::display_unit_id);
    for (key, why) in plan.refused {
        if refused_logged.borrow_mut().insert(key.clone()) {
            log_event(&support::display_adopt_refusal_log(&key, why));
        }
    }
    let mut done: Vec<Adopted> = Vec::new();
    for (old, new) in plan.moves {
        let Some(mut e) = colors.borrow_mut().remove(&old) else { continue };
        // The key moved, so the strength flag describes the NEW key. Everything the photographer
        // chose — gamut, profile path, the name he reads — rides across untouched.
        e.weak = live.iter().find(|d| d.ident.key == new).is_some_and(|d| d.ident.weak);
        // v0.8.110: …and so does the PER-UNIT id, restamped for the new key. Adoption has just
        // PROVEN the two keys name the same physical panel, so this is a re-statement of a fact, not
        // a guess — and it is what keeps the entry checkable after the move.
        e.unit_id = support::display_unit_id(&new);
        let name = live
            .iter()
            .find(|d| d.ident.key == new)
            .map(|d| d.ident.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| e.name.clone());
        let chip = support::gamut_chip_label(e.gamut, &e.custom_label());
        // The log stays English; `chip` above is the toast's, in this run's language.
        let chip_log = support::gamut_chip_label(e.gamut, &support::entry_custom_label_log(&e.icc_path));
        log_event(&format!(
            "display colour: adopted {old} → {new} — same monitor ({name}), different port; \
             keeping {chip_log}"
        ));
        colors.borrow_mut().insert(new.clone(), e);
        done.push(Adopted { key: new, name, chip });
    }
    done
}

/// v0.8.109 (the TWINS ruling): say ONCE, per display, per session, what Falcon can actually PROVE
/// about a display's identity.
///
/// "Model-only" is the input to every adoption refusal, and it is invisible from the UI — two
/// identical monitors look the same to the photographer whether or not their EDIDs carry serials. So
/// the field log has to be able to answer "why did my second Dell not pick up its profile?" without
/// a debugger. Once per key: a topology change that brings a genuinely new display says its piece,
/// a window move says nothing.
fn log_display_identities(live: &[support::LiveDisplay], logged: &RefCell<BTreeSet<String>>) {
    for d in live {
        if !logged.borrow_mut().insert(d.ident.key.clone()) {
            continue;
        }
        match support::display_unit_id(&d.ident.key) {
            Some(id) => log_event(&format!(
                "display: {} ({}) — per-unit identity {id}",
                d.ident.name, d.ident.key
            )),
            None => log_event(&format!(
                "display: {} ({}) — MODEL-ONLY identity ({}): no per-unit serial is readable, so \
                 this display can never take over another display's saved colour setting, and its \
                 own is never taken over",
                d.ident.name,
                d.ident.key,
                support::display_hardware_id(&d.ident.key).unwrap_or_else(|| "none".into())
            )),
        }
    }
}

/// v0.8.107: a profile arrived (file picker or auto-detect) FOR a named display.
///
/// The ACTIVE display keeps today's path exactly — install it and switch, through `arm_custom_icc`
/// and so the `set_output_gamut` chokepoint. A NON-active display's profile is VALIDATED and
/// remembered but deliberately NOT installed: the process holds one installed profile and it
/// belongs to the display the window is on. Validating anyway is what keeps a LUT/cLUT/CMYK file
/// refused at the click instead of failing silently on some future display switch.
pub(crate) fn apply_picked_icc(
    app: &MainWindow,
    key: &str,
    path: &std::path::Path,
    colors: &RefCell<DisplayColorMap>,
    active: &RefCell<Option<support::DisplayIdent>>,
    live: &ConnectedDisplays,
    open: &RefCell<BTreeSet<String>>,
    failed: &RefCell<BTreeSet<String>>,
    notif: &Rc<RefCell<Vec<NotifEntry>>>,
) {
    apply_profile(app, key, path, false, colors, active, live, open, failed, notif);
}

pub(crate) fn apply_profile(
    app: &MainWindow,
    key: &str,
    path: &std::path::Path,
    handed: bool,
    colors: &RefCell<DisplayColorMap>,
    active: &RefCell<Option<support::DisplayIdent>>,
    live: &ConnectedDisplays,
    open: &RefCell<BTreeSet<String>>,
    failed: &RefCell<BTreeSet<String>>,
    notif: &Rc<RefCell<Vec<NotifEntry>>>,
) -> bool {
    // v0.8.111 (rider a): the SAME ownership test the composer uses to paint this section as "This
    // display" (`support::is_active_section`). With an exact key match a Win+P clone group whose
    // active identity holds a different member key was painted active and then edited config-only —
    // the profile silently not installed on the screen the card said it was for.
    let is_active =
        support::is_active_section(&live.list.borrow(), active.borrow().as_ref().map(|d| d.key.as_str()), key);
    if is_active {
        let applied = arm_custom_icc(app, path, handed, live, notif);
        if applied {
            if let Some(id) = active.borrow().as_ref() {
                note_display_failure(failed, &id.key, false);
            }
        }
        return applied;
    }
    match read_display_icc(path, (!handed).then_some("")) {
        Ok((label, _, _bytes)) => {
            #[cfg(windows)]
            live.remember_bytes(key, handed, _bytes);
            let known = live.list
                .borrow()
                .iter()
                .find(|d| d.owns(key)) // v0.8.111: …and the same membership question for the row's name
                .map(|d| (d.ident.name.clone(), d.ident.weak));
            let (name, weak) = known.unwrap_or_else(|| {
                let e = colors.borrow().get(key).cloned().unwrap_or_default();
                (e.name, e.weak)
            });
            colors.borrow_mut().insert(
                key.to_string(),
                support::DisplayColor {
                    gamut: 4,
                    icc_path: path.to_string_lossy().to_string(),
                    auto_srgb: false,
                    icc_description: if handed { label.clone() } else { String::new() },
                    name,
                    weak,
                    unit_id: support::display_unit_id(key), // v0.8.110: stamped on every write
                },
            );
            log_event(&format!(
                "display colour: {key} → Custom: {label} ({}) — remembered, not installed (that \
                 screen is not the one this window is on)",
                path.display()
            ));
            // v0.8.108 (audit A11): the file just PARSED as a display profile, so whatever this
            // session proved about the previous one no longer describes this display.
            note_display_failure(failed, key, false);
            live.rebuild(
                app,
                &colors.borrow(),
                active.borrow().as_ref(),
                &open.borrow(),
                &failed.borrow(),
            );
            true
        }
        Err(why) => { push_profile_error(app, notif, why); false }
    }
}

impl ConnectedDisplays {
    #[cfg(windows)]
    fn remember_bytes(&self, key: &str, handed: bool, bytes: Arc<Vec<u8>>) {
        let mut known = self.windows_bytes.borrow_mut();
        if handed {
            known.insert(key.to_owned(), bytes);
        } else {
            known.remove(key);
        }
    }

    fn rebuild(
        &self, app: &MainWindow, colors: &DisplayColorMap, active: Option<&support::DisplayIdent>,
        open: &BTreeSet<String>, failed: &BTreeSet<String>,
    ) {
        #[cfg(windows)]
        let action = support::colour_action;
        #[cfg(windows)]
        support::set_colour_poll_displays(&self.list.borrow(), colors);
        #[cfg(not(windows))]
        let action = |_: &str, _: Option<support::DisplayColorMode>| (false, false);
        compose_display_sections(app, &self.list.borrow(), colors, active, open, failed,
            &self.readings.borrow(), action);
    }
}

// Existing display rigs supply a live list before the first poll.
#[cfg(test)]
pub(crate) fn rebuild_display_sections(
    app: &MainWindow, live: &[support::LiveDisplay], colors: &DisplayColorMap,
    active: Option<&support::DisplayIdent>, open: &BTreeSet<String>, failed: &BTreeSet<String>,
) {
    let displays = ConnectedDisplays::default();
    *displays.list.borrow_mut() = live.to_vec();
    displays.rebuild(app, colors, active, open, failed);
}

/// v0.8.107: (re)compose the Settings colour card's section model.
///
/// Every field is built HERE, in Rust, so the card has no colour logic of its own beyond mounting
/// what the model says. The ACTIVE display's row mirrors the LIVE scalars (that display IS the
/// installed transform, failure state included); every other row is composed from its persisted
/// entry. Connected displays come first in enumeration order, then the configured-but-disconnected
/// ones (design D2) — faded, collapsed by default, and expandable to their full body with a Remove
/// button in it (owner ruling D2).
///
/// The synthesized fallback row is the honest degrade, not decoration: a display Falcon cannot
/// identify still gets ONE section wired to the live state, so the card is never blank and every
/// control keeps working exactly as it did before this round.
pub(crate) fn compose_display_sections(
    app: &MainWindow,
    live: &[support::LiveDisplay],
    colors: &DisplayColorMap,
    active: Option<&support::DisplayIdent>,
    open: &BTreeSet<String>,
    // v0.8.108 (audit A11): keys this session PROVED unloadable — see `note_display_failure`.
    failed: &BTreeSet<String>,
    readings: &support::ColourReadings,
    colour_action: impl Fn(&str, Option<support::DisplayColorMode>) -> (bool, bool),
) {
    let active_key = active.map(|a| a.key.as_str());
    // v0.8.108 (audit A7/A8/A9/A12/A18 — one defect, four write-ups): the open set is the WHOLE
    // answer. It used to read `open.contains(key) || (active && open.is_empty())`, overloading
    // emptiness as "not yet seeded" — so from the card's normal opening state (`open == {active}`)
    // clicking the active section's chevron removed the only member, emptied the set, and the very
    // next rebuild re-marked it expanded. A lit, hovering control that could never do anything, on
    // the one row a single-display machine has. `reset_display_expansion` seeds explicitly now
    // (including the synthesized row's `""` key), so this is a plain lookup and D1's "sections
    // expand and collapse INDEPENDENTLY" holds in both directions.
    let is_open = |key: &str| open.contains(key);
    let action = |key: &str, connected: bool| {
        let mode = if connected { readings.mode(key) } else { None };
        colour_action(key, mode)
    };
    // v0.8.110 (the twins ruling, SECOND HALF): does the entry saved under this CONNECTED display's
    // key describe a different physical panel? Only asked of connected rows: the contradiction is
    // "the monitor on this connector is not the one this setting was written for", and there is no
    // monitor on the connector to contradict anything while the display is unplugged.
    let unit_mismatch = |key: &str| -> bool {
        colors.get(key).is_some_and(|e| {
            support::display_entry_unit_conflict(
                e.unit_id.as_deref(),
                support::display_unit_id(key).as_deref(),
            )
        })
    };
    let live_row = |key: &str, name: &str, weak: bool, unit_mismatch: bool| -> DisplaySection {
        let label = app.get_custom_gamut_label().to_string();
        let g = app.get_output_gamut();
        let chip = support::gamut_chip_label(g, &label);
        let expanded = is_open(key);
        let (offer_acm, restart_acm) = action(key, true);
        DisplaySection {
            offer_acm,
            offer_windows_profile: readings.offers_windows_profile(key),
            restart_acm,
            key: key.into(),
            name: name.into(),
            head: support::display_section_head(name, &chip, true, expanded).as_str().into(),
            // v0.8.109 (V8): the Auto-detect pill's label is composed and LENGTH-GATED in Rust — the
            // pill has no elide and its label is its minimum width, inside a 296 px card.
            auto_label: support::auto_detect_label(name, true, fit_text(app)).as_str().into(),
            expanded,
            gamut: g,
            custom_label: label.as_str().into(),
            custom_failed: app.get_custom_icc_failed(),
            custom_warn: app.get_custom_icc_warn(),
            custom_auto: app.get_custom_icc_auto(),
            connected: true,
            active: true,
            // v0.8.109 (the TWINS ruling): a positional `twin:` key cannot honestly persist, so the
            // section says so — once, muted, and only in that state.
            session_only: support::is_session_only_key(key),
            // v0.8.110 (owner ruling, item 6): a WEAK key is the same positional shape — recognised
            // by where the display sits and how big it is — and V3 restored it as the resolve
            // fallback precisely so those edits keep working. It persists, so it gets the OTHER
            // honesty line: what it is recognised by, and therefore what its settings follow.
            // Never both: a `twin:` key is weak too, and its own line already says more.
            weak: weak && !support::is_session_only_key(key),
            unit_mismatch,
        }
    };
    let entry_row = |key: &str,
                     name: &str,
                     e: &support::DisplayColor,
                     connected: bool,
                     weak: bool,
                     unit_mismatch: bool|
     -> DisplaySection {
        let label = e.custom_label();
        // v0.8.111 (rider c): the COLLAPSED head chip must name what will actually apply. On a
        // CONNECTED row whose stored entry belongs to a different physical panel (`unit_mismatch`)
        // Falcon refuses that entry and runs sRGB — but the head still advertised the refused
        // setting, so a collapsed card said "Display P3" for a screen rendering sRGB. The head is
        // composed from the default entry in that state; the stored values stay in the expanded
        // body, where the mismatch sentence is right beside them to explain why they are not live.
        let will_apply = support::DisplayColor::default();
        let head_e = if unit_mismatch && connected { &will_apply } else { e };
        let head_label = head_e.custom_label();
        let chip = support::gamut_chip_label(head_e.gamut, &head_label);
        // v0.8.108 (audit A11): a profile Falcon has not tried has no failure state to report —
        // claiming otherwise would be a guess about an unmounted volume. But a profile this session
        // DID try and could not install is not a guess, and it used to lose its dimmed chip, its
        // warning row and its recovery sentence the instant the window moved to another screen. So
        // the state is carried by the session's proven-failed set, and by nothing else.
        let did_fail = failed.contains(key);
        let (warn, auto) = if did_fail {
            let (_, w, a) = profile_failure(e.gamut, &e.icc_path, name, &e.icc_description);
            (w, a)
        } else {
            (String::new(), false)
        };
        let (offer_acm, restart_acm) = action(key, connected);
        DisplaySection {
            offer_acm,
            offer_windows_profile: connected && readings.offers_windows_profile(key),
            restart_acm,
            key: key.into(),
            name: name.into(),
            head: support::display_section_head(name, &chip, false, is_open(key)).as_str().into(),
            auto_label: support::auto_detect_label(name, false, fit_text(app)).as_str().into(),
            expanded: is_open(key),
            gamut: e.gamut,
            custom_label: label.as_str().into(),
            custom_failed: did_fail,
            custom_warn: warn.as_str().into(),
            custom_auto: auto,
            connected,
            active: false,
            session_only: support::is_session_only_key(key),
            weak: weak && !support::is_session_only_key(key),
            unit_mismatch,
        }
    };
    let mut rows: Vec<DisplaySection> = Vec::new();
    // ORDER (owner ruling D1): the ACTIVE display FIRST and in full, then the other connected
    // displays, then the configured-but-disconnected ones (D2).
    //
    // v0.8.110: "is this live row the ACTIVE one?" is asked with `LiveDisplay::owns`, like every
    // other membership question in this file since V16. With an EXACT key match a clone member could
    // ORPHAN the active row — the window is on the mirrored surface, but the active identity holds
    // the member key rather than the group's — and the fallback below then inserted a phantom "This
    // display" section beside the real mirrored row, on every tick, with no state that could settle
    // it.
    let is_active_row = |d: &support::LiveDisplay| active_key.is_some_and(|k| d.owns(k));
    if let Some(d) = live.iter().find(|d| is_active_row(d)) {
        let mism = unit_mismatch(&d.ident.key);
        rows.push(live_row(&d.ident.key, &d.ident.name, d.ident.weak, mism));
    }
    for d in live {
        if is_active_row(d) {
            continue;
        }
        let e = support::resolve_active_entry(colors, Some(&d.ident.key));
        rows.push(entry_row(&d.ident.key, &d.ident.name, &e, true, d.ident.weak, unit_mismatch(&d.ident.key)));
    }
    for (k, e) in colors {
        // v0.8.109 (V16): a key a live CLONE GROUP owns is connected — it is one of the panels the
        // mirrored surface is driving. Emitting it here made a plugged-in, mirroring monitor render
        // as a faded "(not connected)" row carrying Remove.
        if support::live_owns(live, k) {
            continue;
        }
        let name = if e.name.is_empty() { i18n::tr("Display") } else { e.name.as_str() };
        // A DISCONNECTED row carries the strength its ENTRY recorded (there is no live identity to
        // read it from) and never a unit contradiction — see `unit_mismatch`'s note.
        rows.push(entry_row(k, name, e, false, e.weak, false));
    }
    if !rows.iter().any(|r| r.active) {
        rows.insert(0, live_row("", i18n::tr("This display"), false, false));
    }
    // v0.8.108 (owner ruling 8, audit A13): a ONE-ROW card carries no section header at all — a
    // single-display machine reads a card VISUALLY AND GEOMETRICALLY IDENTICAL to v0.8.106's (same
    // strings, same spacing, no section chrome; v0.8.109 / V14 — the render tree is NOT the same
    // tree, so "byte-identical" was a claim nothing could check), matching the D3 welcome line this
    // same round mount-gated for the same reason. With no header there is no collapse control, so the one
    // row must be mounted open: otherwise a user who collapsed it while a second display was plugged
    // in would unplug that display and find an empty card with no way back in.
    if rows.len() == 1 {
        rows[0].expanded = true;
        let name = rows[0].name.to_string();
        let chip = support::gamut_chip_label(rows[0].gamut, rows[0].custom_label.as_str());
        rows[0].head = support::display_section_head(&name, &chip, rows[0].active, true).as_str().into();
    }
    // v0.8.109 (V7): the FORGET confirm is a root-level modal launched from a mount-gated Remove
    // pill, so the section it is about can stop being a disconnected row while the modal is up (the
    // tick rebuilds this model on every topology change). Re-assert the mount gate at the model: if
    // the pending key is no longer a disconnected row here, the popup has nothing left to confirm.
    // The handler refuses a connected key too — belt and braces on a destructive act.
    if app.get_display_del_confirm() {
        let k = app.get_display_del_key().to_string();
        if !rows.iter().any(|r| r.key.as_str() == k && !r.connected && !r.active) {
            app.set_display_del_confirm(false);
        }
    }
    // D3: the welcome card's extra line mounts only when a second display is really there.
    app.set_display_multi(live.len() > 1);
    app.set_display_sections(slint::ModelRc::new(slint::VecModel::from(rows)));
}

/// v0.8.107 (owner ruling D1): the section open set, re-seeded to "the active display expanded,
/// every other display collapsed". Called at each active-display change and every time Settings
/// opens — the ruling's "starts expanded / starts collapsed", asserted rather than assumed.
///
/// v0.8.108: it seeds EXPLICITLY, including the case it used to leave to a sentinel. When there is
/// no active identity the card renders a synthesized row keyed `""`, and that key is what goes in —
/// so `compose_display_sections` needs no "…or the set is empty" clause, and the active section is
/// genuinely collapsible (see the note on `is_open`).
pub(crate) fn reset_display_expansion(open: &RefCell<BTreeSet<String>>, active: Option<&support::DisplayIdent>) {
    let mut o = open.borrow_mut();
    o.clear();
    o.insert(active.map(|a| a.key.clone()).unwrap_or_default());
}

/// macOS: the CoreGraphics display-reconfiguration callback (`support::register_mac_display_listener`)
/// — the same event AppKit posts `NSApplicationDidChangeScreenParameters` from, one level down and
/// without an observer to own. Registered once; needs no window, so it succeeds on the first tick.
#[cfg(target_os = "macos")]
fn install_topology_listener(_app: &MainWindow) -> bool {
    let ok = support::register_mac_display_listener();
    log_event(if ok {
        "display: CoreGraphics display-reconfiguration listener installed"
    } else {
        "display: could not register the display-reconfiguration callback — display changes are \
         picked up on the next window move instead"
    });
    // Park the one-shot either way: a refusal will not start succeeding on the next tick, and the
    // debounced Moved re-resolve still covers the common case.
    true
}

/// Neither Windows nor macOS: no topology listener. Returning `true` parks the tick's one-shot so it
/// stops asking; display changes are still picked up by the debounced `Moved` re-resolve.
#[cfg(all(not(windows), not(target_os = "macos")))]
fn install_topology_listener(_app: &MainWindow) -> bool {
    true
}

/// Install [`topology_subclass_proc`] on the main window. Called from the tick until it succeeds
/// (the HWND exists only after the window is realized), then never again.
///
/// v0.8.108 (audit): it logs SUCCESS only. It used to log a line on every failed attempt too, and
/// the tick retries at tick rate — so a host that could never answer wrote the same sentence into
/// falcon.log 60 times a second forever. The caller bounds the attempts and states the give-up once.
#[cfg(windows)]
fn install_topology_listener(app: &MainWindow) -> bool {
    use i_slint_backend_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::UI::Shell::SetWindowSubclass;
    app.window()
        .with_winit_window(|w| {
            let Ok(h) = w.window_handle() else { return false };
            let RawWindowHandle::Win32(win) = h.as_raw() else { return false };
            let hwnd =
                windows::Win32::Foundation::HWND(win.hwnd.get() as *mut std::ffi::c_void);
            let ok = unsafe {
                SetWindowSubclass(hwnd, Some(topology_subclass_proc), TOPOLOGY_SUBCLASS_ID, 0)
            }
            .as_bool();
            if ok {
                log_event("display: WM_DISPLAYCHANGE topology listener installed");
            }
            ok
        })
        .unwrap_or(false)
}

#[cfg(test)]
#[path = "display_colour_tests.rs"]
mod tests;
