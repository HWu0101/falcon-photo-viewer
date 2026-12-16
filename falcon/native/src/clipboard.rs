//! Clipboard commands, reveal in the file manager, and the opening of the photo view's two context menus.
//!
//! `State::new` builds the preference model and menu identity cells. `wire` registers
//! the callbacks. `frame` closes a stale menu at the timer's original check.
//! The photo view's menus open through [`populate`]: the facts of the photo a menu was opened on, handed to the photo
//! menu's door (`photo_menu::open`) with the menu's source.
//!
//! Readable by others: startup publishes and fills `State::copy_pref_model`.
//! [`populate`] and [`OpenFolder`] (the photo menu's rows run them over a fixture).
//! The Library menu and native command queue share `State::context_serial`.
//! Library wiring gets the serial writer through `Shared::context_menu_serial`.

use crate::*;

#[derive(Clone)]
pub(crate) struct ContextMenuSerial(Rc<Cell<u64>>);

impl ContextMenuSerial {
    pub(crate) fn record_open(&self) {
        self.0.set(self.0.get().wrapping_add(1));
    }
}

// SHIM until the Library menu rigs obtain the clipboard owner action.
#[cfg(test)]
impl From<Rc<Cell<u64>>> for ContextMenuSerial {
    fn from(serial: Rc<Cell<u64>>) -> Self {
        Self(serial)
    }
}

impl Shared {
    pub(crate) fn context_menu_serial(&self) -> ContextMenuSerial {
        ContextMenuSerial(self.clipboard.context_serial.clone())
    }
}

pub(crate) struct State {
    pub(crate) copy_pref_model: Rc<slint::VecModel<CopyPrefRow>>,
    context_stamp: Rc<Cell<Option<(u64, u64, i32)>>>,
    pub(crate) context_serial: Rc<Cell<u64>>,
}

impl State {
    pub(crate) fn new() -> Self {
        let context_stamp = Rc::new(Cell::new(None::<(u64, u64, i32)>));
        let context_serial = Rc::new(Cell::new(0u64));
        // Configurable Ctrl+C copy priority (§33). This VecModel IS the source of truth for the ranking;
        // build_settings snapshots it back for persistence. Populated from the loaded settings below.
        let copy_pref_model = Rc::new(slint::VecModel::<CopyPrefRow>::default());
        Self { copy_pref_model, context_stamp, context_serial }
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    wire_reveal(app);
    wire_reveal_selected(app, shared.photos.shots.clone(), shared.review_selection.select_set.clone());

    // v0.8.28: reveal a shot's file in Windows Explorer (selects the JPG, else the RAW). idx sentinel
    // (-1 = current) — the viewer menu passes -1, the Selection-tile menu passes that tile's idx (mirrors
    // rotate-shot). The shared /select body lives in reveal_select_in_explorer.
    let reveal_shot = shared.clone();
    let awz_rev = app.as_weak();
    app.on_reveal_shot(move |idx: i32| {
        let cur_rev = &reveal_shot.photos.current;
        let shots_rev = &reveal_shot.photos.shots;
        // v0.8.34 (C2 belt-and-suspenders): don't resolve a menu-captured index into an Explorer reveal
        // while a modal is open — keeps the whole menu-action family under one uniform gate.
        let Some(a) = awz_rev.upgrade() else { return };
        if a.get_modal_open() {
            return;
        }
        let snap = shots_rev.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let idx = if idx < 0 { *cur_rev.borrow() } else { idx as usize };
        if let Some(shot) = snap.get(idx) {
            if let Some(p) = shot.jpg.as_ref().or(shot.raw.as_ref()) {
                reveal_select_in_explorer(p);
            }
        }
    });

    // Copy the current shot's file(s) to the clipboard: 0 finished-image / 1 RAW / 2 both. The menu
    // items dim when a case doesn't apply; `do_copy_kind` copies + posts a success/failure toast.
    let copy_files = shared.clone();
    // v0.8.38 (G2): copy the file(s) of shot `idx` (or -1 = current) — the context menu passes its
    // target so a film-thumb right-click copies the CLICKED shot, not whatever is on the stage.
    let photo_gate = app.as_weak();
    app.on_copy_files(move |idx, kind| {
        let cur_cp = &copy_files.photos.current;
        let shots_cp = &copy_files.photos.shots;
        let notif_cp = &copy_files.notices.pending;
        if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
        let c = if idx < 0 { *cur_cp.borrow() } else { idx as usize };
        let snap = shots_cp.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(shot) = snap.get(c) {
            do_copy_kind(shot, kind, notif_cp);
        }
    });

    // ── v0.8.194 (FIX 2026-08-18 §1C1): THE COUNTED COPY ROWS' DOOR. ─────────────────────────────
    // The twin of `copy-files` for the SET. It takes no index at all — like `bulk-mark` and
    // `clear-selection`, its subject is the selection, so a menu opened on a thumb or a Review tile
    // has no target to lie about (the v0.8.131 J2 rule: one menu, one scope).
    //
    // THE GATE IS THE KEYBOARD'S OWN. `bulk_armed` is the same wrapper P / X / U / the digits
    // consult, so a row that is mounted-but-unarmed (compare, immersive, an emptied set between the
    // populate and the click) refuses exactly where the keys refuse — and refuses SILENTLY, with
    // the wrapper's rate-limited three-term line as the diagnosable record. The Slint rows are
    // additionally `enabled: … && bulk-actions-armed`, so this is the L21 backstop, not the UI.
    let copy_selected = shared.clone();
    let acps = app.as_weak();
    let photo_gate = app.as_weak();
    app.on_copy_selected(move |kind| {
        let shots_cps = &copy_selected.photos.shots;
        let sel_cps = &copy_selected.review_selection.select_set;
        let notif_cps = &copy_selected.notices.pending;
        if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
        let Some(app) = acps.upgrade() else { return };
        if !bulk_armed(&app, sel_cps) {
            return;
        }
        let idxs = support::bulk_targets(&sel_cps.borrow());
        let snap = shots_cps.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // A stale index (a rescan retired the photograph between the populate and the click) is
        // dropped rather than aborting the whole copy — the same `filter_map` the bulk mark
        // executor applies, and the toast's `photos` count then states what really travelled.
        let picked: Vec<&Shot> = idxs.iter().filter_map(|&i| snap.get(i)).collect();
        do_copy_kind_bulk(&picked, kind, notif_cps);
    });

    // THE PHOTO VIEW'S MENUS OPEN HERE: the photo menu's four sites (the stage, a filmstrip thumb, a grid tile, a
    // Compare half: `ctx-populate`) and the Review tile in the photo view (`review-menu-populate`) each ask for the
    // menu's facts on the photo they were opened on (`populate`, below: read-only; every row's action still goes
    // through the guarded index callbacks), handed to the door with the menu's source and the site's open point; then
    // the menu's identity.
    wire_context_stale(app, shared.clipboard.context_stamp.clone(), shared.folder_opening.generation().clone(), shared.review_selection.select_gen.clone());
    let context = shared.clone();
    let awz_ctx = app.as_weak();
    app.on_ctx_populate(move |idx: i32, x: f32, y: f32| {
        if let Some(a) = awz_ctx.upgrade() {
            open_menu(&a, &context, idx, (x, y), photo_menu::Source::PhotoView);
        }
    });
    let context = shared.clone();
    let awz_ctx = app.as_weak();
    app.on_review_menu_populate(move |idx: i32, x: f32, y: f32| {
        let _t = crate::late_frames::callback("photo_menu_open");
        if let Some(a) = awz_ctx.upgrade() {
            open_menu(&a, &context, idx, (x, y), photo_menu::Source::ReviewTile);
        }
    });

    // Ctrl+C copy shortcut (§33): walk the ranked, ticked priority list and copy the first mode that is
    // applicable to the current shot. None applicable → a "nothing to copy" notice (error prevention).
    let copy_shortcut = shared.clone();
    let acs = app.as_weak();
    let photo_gate = app.as_weak();
    app.on_copy_shortcut(move || {
        let cur_cs = &copy_shortcut.photos.current;
        let shots_cs = &copy_shortcut.photos.shots;
        let notif_cs = &copy_shortcut.notices.pending;
        let ss_cs = &copy_shortcut.review_selection.select_set; // v0.8.194 (§1C2): the bulk branch's subject
        let Some(app) = acs.upgrade() else { return };
        if app.invoke_menu_action("copy".into(), true) { return; }
        if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
        let c = *cur_cs.borrow();
        let snap = shots_cs.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // ── v0.8.194 (FIX 2026-08-18 §1C2): THE KEY FOLLOWS THE SELECTION. ───────────────────────
        // Owner report: "both it and the keyboard shortcuts only copy the current image instead of
        // all selected". This is EXACTLY how the mark keys branch (main.rs "flag"/"reject"/
        // "unflag"/the digits): the ONE gate first, the plural body inside it, the single body
        // below untouched — so "when is Ctrl+C plural" has the same answer as "when is P plural",
        // and there is no second reading of the selection for a user to discover the hard way.
        //
        // The §33 walk is UNCHANGED and is fed the SET'S AGGREGATE (§1A4): `has_finished` is
        // "some selected shot has a finished file", `has_raw` the same conjunction the single arm
        // below applies (`has_raw && raw.is_some()`, the v0.8.125 Y18 predicate), so the ranking
        // the user configured decides the kind for a set exactly as it does for one photograph —
        // and `ctx_populate` publishes that same answer, so the menu's Ctrl+C chip sits on the row
        // this key really performs.
        if bulk_armed(&app, ss_cs) {
            let idxs = support::bulk_targets(&ss_cs.borrow());
            let picked: Vec<&Shot> = idxs.iter().filter_map(|&i| snap.get(i)).collect();
            copy_by_rank(&copy_prefs_snapshot(&app), &picked, true, notif_cs);
            return;
        }
        let Some(shot) = snap.get(c) else { return };
        copy_by_rank(&copy_prefs_snapshot(&app), &[shot], false, notif_cs);
    });

    // §33 Settings: toggle one mode's `enabled` (by its stable mode id) …
    let toggle_copy_pref = shared.clone();
    app.on_toggle_copy_pref(move |mode| {
        let cpm_t = &toggle_copy_pref.clipboard.copy_pref_model;
        for i in 0..cpm_t.row_count() {
            if let Some(mut r) = cpm_t.row_data(i) {
                if r.mode == mode {
                    r.enabled = !r.enabled;
                    cpm_t.set_row_data(i, r);
                    break;
                }
            }
        }
    });
    // … and reorder (drag): move the pref at `from` to index `to`. The periodic save persists the model.
    let move_copy_pref = shared.clone();
    app.on_move_copy_pref(move |from, to| {
        let cpm_m = &move_copy_pref.clipboard.copy_pref_model;
        let n = cpm_m.row_count() as i32;
        if from < 0 || to < 0 || from >= n || to >= n || from == to {
            return;
        }
        let mut v: Vec<CopyPrefRow> = (0..cpm_m.row_count()).filter_map(|i| cpm_m.row_data(i)).collect();
        let item = v.remove(from as usize);
        v.insert(to as usize, item);
        cpm_m.set_vec(v);
    });

    // Events centre: open a captured ABSOLUTE result-folder path (correct even after a folder switch).
    {
        app.on_reveal_path(move |path| {
            if !path.is_empty() {
                open_in_explorer(Path::new(path.as_str()));
            }
        });
    }
    wire_copy_path(app, shared.photos.shots.clone(), shared.photos.current.clone(), shared.notices.clone());
    // "COPY PATH" IN THE PHOTO MENU (30 November 2026; the owner's board, card 19, "beside Select all"): the photo the
    // menu was opened on (`idx`; -1 = the photo shown), not the photo on the stage; on the counted row every chosen
    // photo, one path a line in the list's order. Through the path copy's one body.
    {
        let paths = shared.clone();
        let awz = app.as_weak();
        app.on_copy_shot_paths(move |idx, plural| {
            let Some(a) = awz.upgrade() else { return };
            if a.get_modal_open() {
                return;
            }
            let found = {
                let snap = paths.photos.shots.lock().unwrap_or_else(|e| e.into_inner());
                menu_paths(&snap, *paths.photos.current.borrow(), &paths.review_selection.select_set.borrow(), idx, plural)
            };
            if found.is_empty() {
                log_event("copy path: the menu's photo resolved to no file — nothing to copy");
                return;
            }
            let n = &paths.notices;
            copy_paths_with_feedback(&a, &n.toast_counts_unread, &n.toast_left, &n.pending, &found.join("\n"), found.len());
        });
        // The Library's "Copy path" row (`roll_menu.rs`) hands its paths here: the same body, from the roll's side.
        let doors = shared.clone();
        let awz = app.as_weak();
        app.on_copy_paths(move |text, count| {
            let Some(a) = awz.upgrade() else { return };
            let n = &doors.notices;
            copy_paths_with_feedback(&a, &n.toast_counts_unread, &n.toast_left, &n.pending, &text, count.max(0) as usize);
        });
    }
    {
        let awz = app.as_weak();
        let copy_name = shared.clone();
        app.on_copy_name(move || {
            let notif_cpn = &copy_name.notices.pending; // v0.8.120 (O7): an EVENT, not an op result
            let tcu_cpn = &copy_name.notices.toast_counts_unread; // v0.8.121 (F22): the confirmation is transient
            let toast_left_cpn = &copy_name.notices.toast_left;
            if let Some(a) = awz.upgrade() {
                // v0.8.163 (§7 item 2): the body moved into `copy_filename_with_feedback` so the
                // context menu's header click can be the SAME gesture rather than a hand-copy of
                // it. The name this door reads is unchanged: the panel's own subject.
                copy_filename_with_feedback(
                    &a,
                    tcu_cpn,
                    toast_left_cpn,
                    notif_cpn,
                    a.get_info_name().as_ref(),
                );
            }
        });
    }
    // ── v0.8.163 (§7 item 2, OWNER RULING): THE CONTEXT MENU'S HEADER COPIES ITS FILENAME. ───────
    // "the EXIF panel's filename is CLICKABLE (copies the name) — the menu header does the same."
    // Same body as `on_copy_name` above (clipboard write, the "Filename copied — …" transient, the
    // logged failure), a DIFFERENT subject: `ctx-idx` is the menu's RESOLVED target, which on a
    // filmstrip thumb, a grid tile or a compare half is deliberately not the shot on the stage.
    //
    // L42: the name is re-read from the SHOT (`snap[ctx_idx].name`), not scraped back off the
    // header string the same populate composed — the bytes that answer "which file is this" are in
    // hand at this call site, and the header is a label. The two agree by construction because
    // `ctx_menu_header`'s singular arm IS that name; if a future header form ever elides or
    // decorates it, the clipboard still gets the file's real name.
    //
    // The menu is NOT closed here [VD]: a header utility is not a menu action. And the empty arm is
    // the panel's own — an out-of-range target (the state the header renders blank) says so instead
    // of copying "".
    {
        let awz_ccn = app.as_weak();
        let copy_ctx_name = shared.clone();
        app.on_copy_ctx_name(move || {
            let shots_ccn = &copy_ctx_name.photos.shots;
            let notif_ccn = &copy_ctx_name.notices.pending;
            let tcu_ccn = &copy_ctx_name.notices.toast_counts_unread;
            let toast_left_ccn = &copy_ctx_name.notices.toast_left;
            let Some(a) = awz_ccn.upgrade() else { return };
            // The open menu's photo and header, as the door keeps them (none kept: no photo).
            let (idx, roll, header) = photo_menu::opened(&a).map_or((-1, false, Default::default()), |(s, f)| (f.idx, s.library(), f.header));
            // Stage 5: on a roll tile the singular header IS the photo's name (`roll_menu.rs`, `ctx_menu_header`).
            let name = if roll {
                header.to_string()
            } else if idx < 0 {
                String::new()
            } else {
                let snap = shots_ccn.lock().unwrap_or_else(|e| e.into_inner()).clone();
                snap.get(idx as usize).map(|s| s.name.clone()).unwrap_or_default()
            };
            copy_filename_with_feedback(&a, tcu_ccn, toast_left_ccn, notif_ccn, &name);
        });
    }
}

/// An open of one of the photo view's menus on photo `idx`: its facts through the door ([`populate`]), then the menu's
/// identity: a new context serial (a queued native command carries it) and the stamp the current-menu check compares
/// ([`wire_context_stale`]: the folder's generation, the selection's revision, the resolved photo).
fn open_menu(a: &MainWindow, context: &Shared, idx: i32, point: (f32, f32), source: photo_menu::Source) {
    let serial_ctx = &context.clipboard.context_serial;
    let stamp_ctx = &context.clipboard.context_stamp;
    let sel_revision_ctx = &context.review_selection.select_gen;
    let gen_ctx = context.folder_opening.generation();
    let t = populate(a, idx, point, source, &OpenFolder::of(context));
    serial_ctx.set(serial_ctx.get().wrapping_add(1));
    stamp_ctx.set(Some((gen_ctx.load(Ordering::Relaxed), sel_revision_ctx.get(), t as i32)));
}

/// What the photo view's populate reads: the window's shared cells ([`OpenFolder::of`]), or a test's over a fixture.
pub(crate) struct OpenFolder<'a> {
    pub(crate) current: &'a RefCell<usize>,
    pub(crate) shots: &'a Mutex<crate::identity::LiveList>,
    pub(crate) review: &'a crate::review_store::ReviewStore,
    pub(crate) select_set: &'a RefCell<support::SelectSet>,
    pub(crate) folders: &'a crate::folder_table::FolderTable,
    pub(crate) cur_dir: &'a RefCell<String>,
    pub(crate) gif_animated: &'a RefCell<crate::tick::AnimatedGifs>,
    pub(crate) generation: &'a AtomicU64,
}

impl<'a> OpenFolder<'a> {
    fn of(shared: &'a Shared) -> Self {
        OpenFolder {
            current: &shared.photos.current,
            shots: &shared.photos.shots,
            review: &shared.photos.review,
            select_set: &shared.review_selection.select_set,
            folders: &shared.photos.folders,
            cur_dir: &shared.folder_opening.memory.cur_dir,
            gif_animated: &shared.render.cells.gif_animated,
            generation: shared.folder_opening.generation(),
        }
    }
}

/// THE PHOTO VIEW'S POPULATE: the facts of a menu opened on photo `idx` of the open folder (-1: the photo shown, the
/// stage's target), built in one pass and handed to the door (`photo_menu::open`) with the menu's source and the open
/// point its site handed over. Both of the photo view's menus are filled by it, so they cannot disagree about a photo.
/// Returns the resolved index.
pub(crate) fn populate(a: &MainWindow, idx: i32, point: (f32, f32), source: photo_menu::Source, cells: &OpenFolder<'_>) -> usize {
    let cur_ctx = cells.current;
    let shots_ctx = cells.shots;
    let rev_ctx = cells.review;
    let sel_ctx_set = cells.select_set; // the counted rows' selection
    let folders_ctx = cells.folders; // the Delete rows' ellipsis (the row's `drive_asks`); the folder's export record
    let cur_dir_ctx = cells.cur_dir; // the export record's third state is a file probe
    let anim_ctx = cells.gif_animated; // the Rotate rows' greying
    let gen_ctx = cells.generation;
    let t = if idx < 0 { *cur_ctx.borrow() } else { idx as usize };
    // Is the RESOLVED target an animated GIF (owner ruling D25)? Read from the lane's own record, never from
    // `kind == Gif`: a STILL GIF rotates and keeps its rows lit (L42). A target the lane has not decoded yet answers
    // `false` and the row stays live; `on_rotate_shot` then refuses out loud (L21/L26).
    let rotate_blocked = anim_ctx.borrow().is(gen_ctx.load(Ordering::Relaxed), t);
    let rating = rev_ctx.ratings().get(t).copied().unwrap_or(0);
    // The TARGET's cull marks, resolved in the same pass as its rating, so the menu never shows one photo's stars
    // beside another's flag.
    let mk_now = rev_ctx.marks().get(t).copied().unwrap_or(0);
    let snap = shots_ctx.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // The four copy-availability fields come from a PURE function (`Option<&Shot>` in, the fields out), so the rank
    // chip (which row gets the Ctrl+C keycap) is testable without a window; `None` (an out-of-range target) gives the
    // honest nothing-applicable state.
    let prefs = copy_prefs_snapshot(a);
    let f = support::ctx_populate_fields(snap.get(t), &prefs);
    // The counted rows' WHOLE labels are composed here, never in Slint: the engine has no int+string
    // concatenation, and a count re-derived in the interface is how two surfaces drift.
    let n_sel = sel_ctx_set.borrow().len();
    // "Flag 12" against "Unflag 12" is decided by the same `bulk_mark_sets` predicate the key presses use, so the
    // row never promises the opposite of what it does (ledger L20).
    let sel_idxs = support::bulk_targets(&sel_ctx_set.borrow());
    let (flag_sets, rej_sets) = {
        let mv = rev_ctx.marks();
        (
            support::bulk_mark_sets(&sel_idxs, &mv, MARK_FLAG),
            support::bulk_mark_sets(&sel_idxs, &mv, MARK_REJECT),
        )
    };
    // THE THREE COUNTED COPY ROWS: each row's number IS what its click copies (`support::bulk_copy_rows` reads them
    // off the one kind table the bulk copy copies through), so the three may differ ("Copy JPG (5)", "Copy RAW (2)"
    // over the same five photos). From the same `snap` and `sel_idxs` as the mark labels: one pass, no second lock.
    let picked: Vec<&Shot> = sel_idxs.iter().filter_map(|&i| snap.get(i)).collect();
    let rows = support::bulk_copy_rows(&picked);
    // And WHICH counted row wears the Ctrl+C cap: the same priority walk, asked about the SELECTION instead of the
    // target, because that is what the armed key copies. Used below once `plural` is known.
    let agg_rank_mode = support::ranked_copy_mode(
        &prefs,
        picked.iter().any(|s| s.jpg.is_some()),
        picked.iter().any(|s| s.has_raw && s.raw.is_some()),
    )
    .map(|m| m as i32)
    .unwrap_or(-1);
    // The ellipsis promises a dialog (R27). From the list's own cloud flags: a menu reads no disk.
    let on_screen_ctx = *cur_ctx.borrow();
    let bulk_cloud = sel_idxs.iter().filter_map(|&i| snap.get(i)).any(|s| s.cloud_placeholder);
    // The Select new / edited row: availability, and a LABEL that says why it is greyed when it is (a disabled row
    // with no explanation is the L15 defect). `read_export_manifest` answers `None` both for a folder Falcon never
    // exported into and for a record it could not read; one probe of the file tells those apart.
    let has_manifest = folders_ctx.row().export_manifest.borrow().is_some();
    let state = if has_manifest {
        support::ManifestState::Ok
    } else {
        let d = cur_dir_ctx.borrow().clone();
        if !d.is_empty() && Path::new(&d).join(support::EXPORT_MANIFEST_FILE).exists() {
            support::ManifestState::Unreadable
        } else {
            support::ManifestState::Absent
        }
    };
    // Is the CLICKED photo part of the selection? Scope never mixes in one menu: a menu opened on an unselected tile
    // offers only that photo's commands.
    let tile_selected = sel_ctx_set.borrow().contains(t);
    // THE MENU'S SUBJECT (owner ruling Q31). `bulk_scoped` is `ctx-rate-armed` recomposed from its own terms rather
    // than read back off the window: `count-selected` is written by the tick's gated sweep, not here, so the property
    // may hold what the last sweep left. The same terms (the selection, Compare, immersive, membership), so the header
    // and the star row cannot disagree about scope.
    let bulk_scoped = n_sel > 0 && !a.get_compare() && !a.get_immersive() && tile_selected;
    let tname = snap.get(t).map(|s| s.name.as_str()).unwrap_or("");
    // THE ONE PLURAL FACT: `ctx_menu_header` takes its counted form on exactly `bulk_scoped && n_sel > 1`, which also
    // makes the header unclickable and swaps the rows onto their counted, set-scoped forms. Not `ctx-rate-armed`,
    // which is TRUE at a selection of one.
    let plural = bulk_scoped && n_sel > 1;
    photo_menu::open(a, source, photo_menu::MenuFacts {
        idx: t as i32,
        target: idx,
        header: support::ctx_menu_header(n_sel, bulk_scoped, tname).into(),
        rating,
        flag: mk_now & MARK_FLAG != 0,
        reject: mk_now & MARK_REJECT != 0,
        rotate_blocked,
        has_finished: f.has_finished,
        has_raw: f.has_raw,
        copy_fmt_label: f.copy_fmt_label.as_str().into(),
        // While counted, the copy rows (and Ctrl+C) act on the SELECTION, so the cap moves to the row the selection's
        // walk performs; otherwise the target's answer stands.
        rank_mode: if plural { agg_rank_mode } else { f.rank_mode },
        delete_asks: support::delete_label_asks(folders_ctx.row().drive_asks.get(), snap.get(t).is_some_and(|s| s.cloud_placeholder)),
        tile_selected,
        plural,
        clear_sel_label: support::clear_selection_label(n_sel).into(),
        // The bare-count form ("Flag 3" / "Unflag 3"), the one function the Review panel's cull buttons use too.
        bulk_flag_label: support::bulk_btn_label("Flag", "Unflag", n_sel, flag_sets).into(),
        bulk_reject_label: support::bulk_btn_label("Reject", "Un-reject", n_sel, rej_sets).into(),
        bulk_unmark_label: support::bulk_unmark_label(n_sel).into(),
        // Every counted label is filled at every open, counted menu or not: the property must already hold the
        // right words whenever a counted row mounts.
        bulk_copy_fin_label: rows.fin_label.as_str().into(),
        bulk_copy_raw_label: rows.raw_label.as_str().into(),
        bulk_copy_both_label: rows.both_label.as_str().into(),
        bulk_copy_fin_on: rows.fin_on,
        bulk_copy_raw_on: rows.raw_on,
        bulk_copy_both_on: rows.both_on,
        bulk_delete_label: support::bulk_delete_label(n_sel, support::delete_label_asks(folders_ctx.row().drive_asks.get(), bulk_cloud) || !sel_idxs.contains(&on_screen_ctx)).into(),
        bulk_rot_cw_label: support::bulk_rotate_label(n_sel, true).into(),
        bulk_rot_ccw_label: support::bulk_rotate_label(n_sel, false).into(),
        reveal_label: support::reveal_label(n_sel).into(),
        rate_label: support::ctx_rate_label(plural, n_sel).into(),
        has_manifest: Some(has_manifest),
        sel_new_label: support::select_new_edited_label(state).into(),
        roll: None,
        point,
    });
    t
}

pub(crate) fn frame(frame: &Frame<'_>) {
    close_stale_context_menus(frame.app);
}

/// THE ONE CURRENT-MENU CHECK (`context-stale`): asked by the window's timer ([`close_stale_context_menus`]), by
/// `menu-action` and by a queued native command. A menu is checked against THE VIEW THAT OPENED IT:
/// - the photo view's menus (the photo menu and the Review tile's) are current while the folder, the selection and
///   the target are those its populate stamped (`stamp`: the folder's generation, the selection's revision, the
///   target index);
/// - the menu on a tile of the Library's roll, and the Review tile's menu opened on a tile of the Review panel over
///   the Library (the door keeps the roll's facts for these two), is current while the Library is shown and the roll and its selection are those it was opened on
///   (`roll-menu-stale`, `roll_menu.rs`). The photo view's stamp says nothing about it: only the photo view's
///   populate sets that stamp.
pub(crate) fn wire_context_stale(app: &MainWindow, stamp: Rc<Cell<Option<(u64, u64, i32)>>>, gen: Arc<AtomicU64>,
    selection: Rc<Cell<u64>>) {
    let aw = app.as_weak();
    app.on_context_stale(move || {
        let Some(a) = aw.upgrade() else { return true; };
        let kept = photo_menu::opened(&a);
        if (a.get_ctx_open() || a.get_sel_ctx_open()) && kept.as_ref().is_some_and(|(s, _)| s.library()) {
            return a.invoke_roll_menu_stale();
        }
        stamp.get() != Some((gen.load(Ordering::Relaxed), selection.get(), kept.map_or(-1, |(_, f)| f.idx)))
    });
}

/// The window's timer closes a context menu that is no longer current (each tick, after a folder swap could land).
pub(crate) fn close_stale_context_menus(app: &MainWindow) {
    if (app.get_ctx_open() || app.get_sel_ctx_open()) && app.invoke_context_stale() {
        app.set_ctx_open(false);
        app.set_sel_ctx_open(false);
    }
}

// v0.8.119 (design-sweep O17/O19/O23): the §33 priority list as a plain slice, read off the
// live Slint model. Both the Ctrl+C dispatch and the context menu's keycap resolve through it.
fn copy_prefs_snapshot(a: &MainWindow) -> Vec<(u8, bool)> {
    let m = a.get_copy_pref_model();
    (0..m.row_count())
        .filter_map(|i| m.row_data(i))
        .map(|r| (r.mode as u8, r.enabled))
        .collect()
}

/// THE COPY KEY'S ONE BODY (Ctrl+C, Command+C, the Mac's menu bar Copy row), in the photo view (`copy-shortcut`) and
/// over the Library (`roll_menu::copy_key`): the person's ranked, ticked order of copies (`prefs`, Settings) picks the
/// kind, and the files of `picked` go to the clipboard with the copy's words. `counted`: the photos are the chosen ones
/// (the photo view's armed selection, the Library's chosen photos), copied in ONE write with the counted words
/// (`do_copy_kind_bulk`; a set of one still names its photo); else the one photo, named (`do_copy_kind`). No kind
/// applies: "Nothing to copy for this photo", or its counted form.
///
/// v0.8.194 (verifier d, ruling 5): the counted arm spells "has a RAW" with the Y18 conjunction (`has_raw && raw`), as the
/// single arm does, while `support::bulk_copy_paths`, which decides the files that travel, spells it `raw.is_some()`;
/// the two are equal by the scanner's invariant (`has_raw = raw.is_some()` on every shot it builds).
pub(crate) fn copy_by_rank(prefs: &[(u8, bool)], picked: &[&Shot], counted: bool, notif: &RefCell<Vec<NotifEntry>>) {
    let has_finished = picked.iter().any(|s| s.jpg.is_some());
    let has_raw = picked.iter().any(|s| s.has_raw && s.raw.is_some());
    match (support::ranked_copy_mode(prefs, has_finished, has_raw), counted) {
        (Some(kind), true) => {
            do_copy_kind_bulk(picked, kind as i32, notif);
        }
        (Some(kind), false) => {
            if let Some(shot) = picked.first() {
                do_copy_kind(shot, kind as i32, notif);
            }
        }
        (None, true) => notif.borrow_mut().push(NotifEntry::warn(support::bulk_copy_nothing_text(picked.len()), Instant::now())),
        (None, false) => notif.borrow_mut().push(NotifEntry::warn(i18n::tr("Nothing to copy for this photo"), Instant::now())),
    }
}

/// ── v0.8.163 (§7 item 2, OWNER RULING): COPY A FILENAME, WITH THE FEEDBACK THAT GOES WITH IT. ───
///
/// "the EXIF panel's filename is CLICKABLE (copies the name) — the menu header does the same." The
/// ruling's operative word is SAME, so this is `on_copy_name`'s entire body, lifted out and called
/// by both doors instead of copied into the second one: the empty-subject refusal (logged + a
/// transient, per v0.8.120 O7 / v0.8.121 F22), the success transient naming the file, and the
/// failure's falcon.log line + persisted warn (v0.8.122 M8). A hand-copy would have been three
/// strings and two channels away from drifting the day either one is tuned.
///
/// The SUBJECT is the caller's: the panel passes the shot on the stage, the context menu passes its
/// own resolved target. That is the only thing the two clicks may differ in.
fn copy_filename_with_feedback(
    a: &MainWindow,
    counts_unread: &Cell<bool>,
    toast_left: &Cell<i32>,
    notif: &RefCell<Vec<NotifEntry>>,
    name: &str,
) {
    if name.is_empty() {
        log_event("copy filename: no shot loaded — nothing to copy");
        show_transient_toast(a, counts_unread, toast_left, i18n::tr("No photo open — nothing to copy"), 5_000);
        return;
    }
    if copy_text_to_clipboard(name) {
        show_transient_toast(a, counts_unread, toast_left, &tr_format!("Filename copied — {name}", name = name), 5_000);
    } else {
        log_event(&format!("copy filename: clipboard write FAILED for {name}"));
        notif.borrow_mut().push(NotifEntry::warn(i18n::tr("Couldn't copy the filename"), Instant::now()));
    }
}

/// A title-bar click copies the current photo's path, independent of the shortened words shown.
/// The confirmation is transient (F22). A failure goes to the events centre, never to the operation
/// result slot, since a path copy must not clear a multi-file operation's busy state (O7).
fn wire_copy_path(
    app: &MainWindow,
    shots: Arc<Mutex<crate::identity::LiveList>>,
    current: Rc<RefCell<usize>>,
    notices: Rc<operation_notices::State>,
) {
    let weak = app.as_weak();
    app.on_copy_path(move || {
        let Some(app) = weak.upgrade() else { return };
        let snap = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let index = *current.borrow();
        match snap.get(index).and_then(shot_path) {
            Some(path) => copy_paths_with_feedback(
                &app, &notices.toast_counts_unread, &notices.toast_left, &notices.pending, &path.display().to_string(), 1,
            ),
            // A swap can empty the list after the title bar enabled the click (O35).
            None => {
                log_event("copy path: no shot loaded — nothing to copy");
                show_transient_toast(
                    &app, &notices.toast_counts_unread, &notices.toast_left, i18n::tr("No photo open — nothing to copy"), 5_000,
                );
            }
        }
    });
}

/// The path "Copy path" copies for a photo: its JPG's, else its RAW's (a RAW + JPG pair is one photo). The title bar's
/// path click and both menus' "Copy path" rows take it from here.
pub(crate) fn shot_path(shot: &Shot) -> Option<&PathBuf> {
    shot.jpg.as_ref().or(shot.raw.as_ref())
}

/// The paths the photo menu's "Copy path" copies over the open folder: the menu's photo's (`idx`; -1 = the photo shown,
/// `current`), or on the counted row (`plural`) every chosen photo's in the list's order (`support::bulk_targets`).
pub(crate) fn menu_paths(shots: &crate::identity::LiveList, current: usize, chosen: &support::SelectSet, idx: i32, plural: bool) -> Vec<String> {
    let picked = if plural { support::bulk_targets(chosen) } else { vec![usize::try_from(idx).unwrap_or(current)] };
    picked.iter().filter_map(|&i| shots.get(i).and_then(shot_path)).map(|p| p.display().to_string()).collect()
}

/// What the path copy says when it has copied `count` paths (`text`: the copied text): "Path copied — {path}" for one,
/// "{count} paths copied" for several (first-idea words, listed for the owner on 30 November 2026).
pub(crate) fn paths_copied_words(text: &str, count: usize) -> String {
    if count > 1 { tr_format!("{count} paths copied", count = count) } else { tr_format!("Path copied — {path}", path = text) }
}

/// THE PATH COPY'S ONE BODY: `text` (one path, or `count` paths one a line) to the clipboard, then the transient
/// "Path copied — {path}" for one path or "{count} paths copied" for several (5 s; v0.8.121 F22: a copy confirmation
/// is transient), or on failure the falcon.log line (v0.8.122 M8: the one outcome a support log is read for) and the
/// warning "Couldn't copy the path". The title bar's path click and its folder names' right click, the folder menu's
/// and both photo menus' "Copy path" rows.
pub(crate) fn copy_paths_with_feedback(
    a: &MainWindow,
    counts_unread: &Cell<bool>,
    toast_left: &Cell<i32>,
    notif: &RefCell<Vec<NotifEntry>>,
    text: &str,
    count: usize,
) {
    if copy_text_to_clipboard(text) {
        show_transient_toast(a, counts_unread, toast_left, &paths_copied_words(text, count), 5_000);
    } else {
        log_event(&format!("copy path: clipboard write FAILED for {text}"));
        notif.borrow_mut().push(NotifEntry::warn(i18n::tr("Couldn't copy the path"), Instant::now()));
    }
}

// macOS (v0.9.13, C2 audit YELLOW fix): `/usr/bin/open` exits almost immediately once it has handed
// the request to Finder, but a spawned `Child` that nobody `wait()`s on stays a zombie process-table
// entry until THIS app exits — one per open-in-Finder / reveal-in-Finder click. Hand the child to a
// short-lived detached thread that just waits on it; no shared state, the thread exits the moment
// `open` does.
#[cfg(target_os = "macos")]
fn mac_reap_child(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

/// Open a folder in the OS file manager (Windows Explorer / macOS Finder). No-op on other OSes.
pub(crate) fn open_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let windir = std::env::var("SystemRoot")
            .or_else(|_| std::env::var("WINDIR"))
            .unwrap_or_else(|_| r"C:\Windows".to_string());
        let exe = Path::new(&windir).join("explorer.exe");
        let _ = std::process::Command::new(exe).raw_arg(format!("\"{}\"", path.display())).spawn();
    }
    // macOS (v0.9.12, C2/M13): `open <dir>` opens the folder in Finder — the analogue of launching
    // `explorer <path>`. Same argv-safe Command style as the reveal arm (`open -R <file>`), no shell,
    // so spaced/comma paths are safe; a spawn failure is silently ignored, as on Windows. v0.9.13: the
    // spawned child is handed to `mac_reap_child` so a successful `open` doesn't leave a zombie.
    #[cfg(target_os = "macos")]
    {
        log_event(&format!("open-in-finder (macOS): open {}", path.display()));
        if let Ok(child) = std::process::Command::new("/usr/bin/open").arg(path).spawn() {
            mac_reap_child(child);
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let _ = path;
}

/// v0.8.28: reveal a file in Explorer with it SELECTED in its parent folder (Windows `/select`). Distinct
/// from `open_in_explorer`, which just opens/launches the path. Shared by the viewer context menu (current
/// shot) and the Selection-tile menu (that tile's shot) so both "Reveal in Explorer" items behave alike.
pub(crate) fn reveal_select_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Absolute explorer.exe (Windows dir ROOT, not System32) to avoid PATH/binary-planting, and pass
        // the target as its own quoted token via raw_arg so spaced/comma paths still select (B14/B15).
        let windir = std::env::var("SystemRoot")
            .or_else(|_| std::env::var("WINDIR"))
            .unwrap_or_else(|_| r"C:\Windows".to_string());
        let exe = Path::new(&windir).join("explorer.exe");
        let _ = std::process::Command::new(exe)
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
    // macOS (v0.9.7, Phase 6): `open -R <path>` reveals the file SELECTED in Finder — the exact
    // analogue of `explorer /select` (MACOS_PORT §4). The label already reads "Reveal in Finder" via
    // PLATFORM.reveal_verb. `open` takes the path as a normal argv token (no shell), so spaced/comma
    // paths are safe. Best-effort: a spawn failure is silently ignored, as on Windows. v0.9.13 (C2
    // audit YELLOW fix): the spawned child is handed to `mac_reap_child` so it doesn't zombie.
    #[cfg(target_os = "macos")]
    {
        if let Ok(child) = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn() {
            mac_reap_child(child);
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let _ = path;
}

/// THE PHOTO VIEW'S COUNTED REVEAL (`reveal-selected`: "Reveal 5 in Explorer", the counted row of both photo menus),
/// over the chosen photos. Index-free like `copy-selected`: ONE file per photo, the finished file else the RAW (the
/// single row's own rule, through `support::reveal_paths`), in the photos' order in the list, then the Library's own way
/// ([`reveal_photos`]): photos of one folder are revealed at once; photos of several folders ask first (the owner, 13
/// December 2026, of this press: "B. Ask first, as the Library does."). It acts only when its keys would: not while a
/// photo is opening (`opening-photo`), not under a dialog (`modal-open`), and only with the selection armed (not in
/// Compare or immersive, `support::bulk_actions_allowed`).
pub(crate) fn wire_reveal_selected(
    app: &MainWindow,
    shots: Arc<Mutex<crate::identity::LiveList>>,
    select_set: Rc<RefCell<support::SelectSet>>,
) {
    let aw = app.as_weak();
    app.on_reveal_selected(move || {
        let Some(a) = aw.upgrade() else { return };
        // The folder's wait stands alone and first (`source_rules_tests`: selection and file actions wait while the
        // folder opens); a dialog up is its own early return.
        if a.get_opening_photo() { return; }
        if a.get_modal_open() { return; }
        if !support::bulk_actions_allowed(select_set.borrow().len(), a.get_compare(), a.get_immersive()) {
            return;
        }
        let targets = support::bulk_targets(&select_set.borrow());
        let snap = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let picked: Vec<&Shot> = targets.iter().filter_map(|&i| snap.get(i)).collect();
        let paths = support::reveal_paths(&picked);
        if paths.is_empty() {
            log_event("reveal-selected: the selection resolved to no files — nothing opened");
            return;
        }
        reveal_photos(&a, paths);
    });
}

/// `paths` grouped by the folder each lies in: the folders in the order of their first path, each group's paths in the
/// order given (the roll's order, for the Library). A path with no folder is a group of its own.
pub(crate) fn reveal_groups(paths: &[std::path::PathBuf]) -> Vec<Vec<std::path::PathBuf>> {
    let mut groups: Vec<Vec<std::path::PathBuf>> = Vec::new();
    // Each folder's group by its place in `groups`: one lookup a path (a choice across thousands of folders is grouped
    // on the window's thread before the question shows).
    let mut place: std::collections::HashMap<&std::path::Path, usize> = std::collections::HashMap::new();
    for path in paths {
        match path.parent() {
            Some(folder) => match place.get(folder) {
                Some(&at) => groups[at].push(path.clone()),
                None => {
                    place.insert(folder, groups.len());
                    groups.push(vec![path.clone()]);
                }
            },
            None => groups.push(vec![path.clone()]),
        }
    }
    groups
}

#[cfg(test)]
thread_local! {
    /// Each window a reveal would open (its files, all of one folder), in place of the file manager (the rows read it).
    pub(crate) static REVEALED: RefCell<Vec<Vec<std::path::PathBuf>>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// The photos the reveal's question holds, by folder, until it is answered (`reveal-folders-answer`).
    static ASKED: RefCell<Option<Vec<Vec<std::path::PathBuf>>>> = const { RefCell::new(None) };
}

/// REVEAL SEVERAL PHOTOS, the one way of both views (the Library's right-click menu's Reveal rows on a roll tile or a
/// Review tile, the Mac's menu bar row while the Library is shown, and the photo view's counted Reveal,
/// [`wire_reveal_selected`]): `paths` (one a photo, in the roll's order or the photo view's list's order) grouped by folder. One
/// folder: the file manager shows it with them selected, at once. Several folders: the confirm dialog asks first (kind
/// 10, the owner, 7 December 2026: "if one selected multiple photos just send a notification asking if they really
/// want to open x photos in y folders"); Reveal asks the file manager once for each folder, Cancel nothing. A path is
/// only named to the file manager: no file is opened, read or downloaded.
pub(crate) fn reveal_photos(app: &MainWindow, paths: Vec<std::path::PathBuf>) {
    let groups = reveal_groups(&paths);
    if groups.len() <= 1 {
        for group in &groups {
            reveal_in_its_folder(group);
        }
        return;
    }
    let Some(state) = crate::confirm_dialog::wired() else { return };
    let (title, body) = reveal_words(groups.len(), i18n::tr(crate::platform::PLATFORM.file_manager));
    ASKED.with(|a| *a.borrow_mut() = Some(groups));
    state.tell_reveal(i32::try_from(paths.len()).unwrap_or(i32::MAX), title, body);
    crate::confirm_dialog::ask(app, &state, crate::confirm_dialog::ConfirmKind::RevealFolders);
}

/// The reveal's question's title (beside the count of photos) and body, for photos in `folders` folders and the file
/// manager named as the Reveal rows name it (`file_manager`: "Finder" on a Mac, "Explorer" on Windows, in this run's
/// language). The title: the main session's words, 7 December 2026, told to the owner. The body promises no window,
/// because Explorer or Finder decides whether a request opens a new one: the owner's words, 13 December 2026 ("C. New
/// words in both languages that promise no window").
pub(crate) fn reveal_words(folders: usize, file_manager: &str) -> (String, String) {
    (
        tr_format!("photos in {n} folders → reveal in {file_manager}", n = folders, file_manager = file_manager),
        tr_format!("Shows each folder in {file_manager}, with its photos selected.", file_manager = file_manager),
    )
}

/// The reveal's question's answer (`reveal-folders-answer`, from the confirm dialog's dispatcher), once, where the
/// window is wired ([`wire`]; a row wires it on its own window).
pub(crate) fn wire_reveal(app: &MainWindow) {
    app.on_reveal_folders_answer(|reveal| {
        let Some(groups) = ASKED.with(|a| a.borrow_mut().take()) else { return };
        if reveal {
            for group in &groups {
                reveal_in_its_folder(group);
            }
        }
    });
}

/// v1.0.0-rc (queue item 27, sheet 2.1 B3 b, OWNER RULING) — **reveal the files of ONE folder, in ONE window, all
/// of them highlighted.**
///
/// The ruling: *"'Reveal 5 in Explorer' opens one window with all selected files highlighted"*. Five
/// `explorer /select` spawns would open five windows (or race one another for the same one), which is
/// why this is a different shell call rather than a loop over [`reveal_select_in_explorer`].
///
/// n <= 1 DELEGATES to that function, byte-unchanged — one file has always had a working answer and a
/// new COM path for it would be new risk for no behaviour. Every path shares one parent ([`reveal_groups`] made the
/// group), so the shell has exactly one window to open.
///
/// WINDOWS: `SHParseDisplayName` for the parent folder and one PIDL per file, then
/// `SHOpenFolderAndSelectItems`, then `ILFree` for each PIDL (the folder's included). COM is
/// initialised on the CALLING (UI) thread with `S_FALSE` and `RPC_E_CHANGED_MODE` accepted as
/// "already initialised": the decode crate initialises COM on ITS OWN threads, and nothing anywhere
/// proves the UI thread's state, so asking and accepting both success shapes is the honest call. No
/// `CoUninitialize`: this thread lives for the process, and balancing an init we may not have
/// performed is how a shared apartment gets torn down under another caller.
///
/// THE `apidl` CONTRACT (v1.0.0-rc TAIL, skeptic Y3): `SHOpenFolderAndSelectItems` documents its
/// third argument as `PCUITEMID_CHILD_ARRAY` — CHILD ITEMIDLISTs, relative to `pidlFolder` — while
/// `SHParseDisplayName` on a full path yields an ABSOLUTE one. `ILFindLastID` returns a borrowed
/// pointer to the last SHITEMID inside an absolute PIDL, which IS that child: it allocates
/// nothing, so the frees below stay on the absolute pointers this function owns, and the folder
/// PIDL stays absolute because that argument is `PCIDLIST_ABSOLUTE`. Explorer also accepts
/// absolute item PIDLs here — the Chromium `OpenFolderAndSelectFile` pattern has shipped that way
/// for years — so this is the CONTRACT being honoured, not a live defect being fixed; nothing in
/// the suite can exercise it either way (no rig row can call the shell), and the owner's
/// please-test round is the live check.
///
/// macOS: `NSWorkspace.activateFileViewerSelectingURLs:` is the exact analogue and needs no folder
/// argument. CANNOT RUN ON THIS HOST — verified only by `cargo check --target aarch64-apple-darwin`,
/// exactly as `mac_clipboard` below is.
fn reveal_in_its_folder(paths: &[std::path::PathBuf]) {
    #[cfg(test)]
    {
        REVEALED.with(|r| r.borrow_mut().push(paths.to_vec()));
    }
    #[cfg(not(test))]
    reveal_files_of_one_folder(paths);
}

#[cfg(not(test))]
fn reveal_files_of_one_folder(paths: &[std::path::PathBuf]) {
    if paths.len() <= 1 {
        if let Some(p) = paths.first() {
            reveal_select_in_explorer(p);
        }
        return;
    }
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::Common::ITEMIDLIST;
        use windows::Win32::UI::Shell::{ILFindLastID, ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};
        let Some(folder) = paths[0].parent().map(|p| p.to_path_buf()) else {
            log_event("reveal-many: the first path has no parent folder — falling back to one file");
            reveal_select_in_explorer(&paths[0]);
            return;
        };
        // SAFETY: every call below is a documented shell/COM entry point handed valid, owned data;
        // each PIDL this function allocates is freed exactly once at the end, including the folder's.
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if hr.is_err() && hr != windows::Win32::Foundation::RPC_E_CHANGED_MODE {
                log_event(&format!("reveal-many: CoInitializeEx refused ({hr:?}) — falling back to one file"));
                reveal_select_in_explorer(&paths[0]);
                return;
            }
            let mut folder_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHParseDisplayName(&HSTRING::from(folder.as_os_str()), None, &mut folder_pidl, 0, None).is_err()
                || folder_pidl.is_null()
            {
                log_event("reveal-many: the folder has no shell identity — falling back to one file");
                reveal_select_in_explorer(&paths[0]);
                return;
            }
            let mut owned: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
            for p in paths {
                let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                if SHParseDisplayName(&HSTRING::from(p.as_os_str()), None, &mut pidl, 0, None).is_ok()
                    && !pidl.is_null()
                {
                    owned.push(pidl);
                }
            }
            // The CHILD pointers the contract asks for — borrowed INTO the absolute PIDLs above
            // (see the doc): no allocation, and `owned` still holds everything that must be freed.
            let items: Vec<*const ITEMIDLIST> =
                owned.iter().map(|p| ILFindLastID(*p) as *const ITEMIDLIST).collect();
            let r = SHOpenFolderAndSelectItems(folder_pidl, Some(&items), 0);
            log_event(&format!(
                "reveal-many: {} of {} file(s) selected in {} ({})",
                items.len(),
                paths.len(),
                folder.display(),
                if r.is_ok() { "ok" } else { "the shell refused" }
            ));
            for it in owned {
                ILFree(Some(it as *const ITEMIDLIST));
            }
            ILFree(Some(folder_pidl as *const ITEMIDLIST));
        }
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSArray, NSURL};
        let urls: Vec<objc2::rc::Retained<NSURL>> =
            paths.iter().map(|p| unsafe { NSURL::fileURLWithPath(&objc2_foundation::NSString::from_str(&p.to_string_lossy())) }).collect();
        let arr = NSArray::from_vec(urls);
        unsafe { NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&arr) };
        log_event(&format!("reveal-many (macOS): {} file(s) selected in Finder", paths.len()));
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let _ = paths;
}

/// macOS (v0.9.12, C2/H3): put file(s) / text on the general NSPasteboard. ZERO new crates — the objects
/// are built with CoreFoundation (CFURL / CFString / CFArray — pure C, mirroring `detect_monitor_icc`'s
/// FFI style) and the three NSPasteboard messages (`generalPasteboard` / `clearContents` /
/// `writeObjects:`) go through the objc runtime. Toll-free bridging lets the CFArray of CFURL/CFString
/// stand in as the `NSArray<id<NSPasteboardWriting>>` `writeObjects:` wants; each element conforms
/// (NSURL → the file-list form Finder pastes as the real file, NSString → the plain-text path form).
/// Cannot run on this Windows host — verified only by `cargo check --target aarch64-apple-darwin`.
#[cfg(target_os = "macos")]
mod mac_clipboard {
    use std::ffi::{c_char, c_void};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    type Id = *mut c_void;
    type Sel = *mut c_void;
    const UTF8: u32 = 0x0800_0100; // kCFStringEncodingUTF8
    const POSIX: isize = 0; // kCFURLPOSIXPathStyle

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithBytes(alloc: *const c_void, bytes: *const u8, num: isize, enc: u32, external: u8) -> *const c_void;
        fn CFURLCreateWithFileSystemPath(alloc: *const c_void, path: *const c_void, style: isize, is_dir: u8) -> *const c_void;
        fn CFArrayCreate(alloc: *const c_void, values: *const *const c_void, num: isize, cb: *const c_void) -> *const c_void;
        fn CFRelease(cf: *const c_void);
        // CFArrayCallBacks (version + 4 fn ptrs) — retain/release the elements. Only its ADDRESS is used.
        static kCFTypeArrayCallBacks: [usize; 5];
    }
    // AppKit must be linked (loaded) for objc_getClass("NSPasteboard") to resolve the class object.
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}
    // The objc runtime. `objc_msgSend` is declared ONCE, then transmuted to the correctly-typed fn
    // pointer at each call shape — on ARM64 args pass in registers, so a right-typed pointer IS the
    // correct calling convention (the standard raw-objc technique; declaring the symbol multiple times
    // with clashing signatures would trip `clashing_extern_declarations`).
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
    }
    unsafe fn msg_id(recv: Id, op: Sel) -> Id {
        let f: unsafe extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    unsafe fn msg_nsint(recv: Id, op: Sel) -> isize {
        let f: unsafe extern "C" fn(Id, Sel) -> isize = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    unsafe fn msg_write(recv: Id, op: Sel, arg: *const c_void) -> i8 {
        let f: unsafe extern "C" fn(Id, Sel, *const c_void) -> i8 = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, arg)
    }

    unsafe fn cfstring(s: &str) -> *const c_void {
        CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as isize, UTF8, 0)
    }
    unsafe fn cfurl(p: &Path) -> *const c_void {
        let bytes = p.as_os_str().as_bytes(); // macOS paths are UTF-8
        let s = CFStringCreateWithBytes(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize, UTF8, 0);
        if s.is_null() {
            return std::ptr::null();
        }
        let u = CFURLCreateWithFileSystemPath(std::ptr::null(), s, POSIX, 0);
        CFRelease(s);
        u
    }
    /// Clear the general pasteboard, then `writeObjects:` the CF objects (each toll-free-bridged to
    /// NSPasteboardWriting). Returns writeObjects:'s BOOL. The CFArray retains the elements, so the
    /// caller still owns (and must release) each object it passed in.
    unsafe fn write_objects(objs: &[*const c_void]) -> bool {
        if objs.is_empty() {
            return false;
        }
        let arr = CFArrayCreate(
            std::ptr::null(),
            objs.as_ptr(),
            objs.len() as isize,
            std::ptr::addr_of!(kCFTypeArrayCallBacks) as *const c_void,
        );
        if arr.is_null() {
            return false;
        }
        let cls = objc_getClass(c"NSPasteboard".as_ptr());
        if cls.is_null() {
            CFRelease(arr);
            return false;
        }
        let pb = msg_id(cls, sel_registerName(c"generalPasteboard".as_ptr()));
        if pb.is_null() {
            CFRelease(arr);
            return false;
        }
        let _ = msg_nsint(pb, sel_registerName(c"clearContents".as_ptr()));
        let ok = msg_write(pb, sel_registerName(c"writeObjects:".as_ptr()), arr) != 0;
        CFRelease(arr);
        ok
    }

    /// Write a file list (NSURLs) PLUS a plain-text item (newline-joined paths) to the pasteboard.
    pub(super) fn put_files(paths: &[PathBuf], text: &str) -> bool {
        unsafe {
            let mut objs: Vec<*const c_void> = Vec::with_capacity(paths.len() + 1);
            for p in paths {
                let u = cfurl(p);
                if !u.is_null() {
                    objs.push(u);
                }
            }
            // A text item too, so plain-text targets (mail bodies, editors) receive the path string.
            let t = cfstring(text);
            if !t.is_null() {
                objs.push(t);
            }
            let ok = write_objects(&objs);
            for o in &objs {
                CFRelease(*o);
            }
            ok
        }
    }

    /// Write a single plain-text item (the title-bar path / EXIF-filename copy).
    #[cfg(not(test))]
    pub(super) fn put_text(text: &str) -> bool {
        unsafe {
            let t = cfstring(text);
            if t.is_null() {
                return false;
            }
            let ok = write_objects(&[t]);
            CFRelease(t);
            ok
        }
    }
}

/// Put file(s) on the OS clipboard as a file list (Windows CF_HDROP / macOS NSPasteboard NSURLs) so the
/// user can paste them into Explorer/Finder / an email / an import dialog. Returns true on success.
pub(crate) fn copy_files_to_clipboard(paths: &[PathBuf]) -> bool {
    if paths.is_empty() {
        return false;
    }
    if recorded(paths) {
        return true;
    }
    #[cfg(windows)]
    {
        use clipboard_win::{options::DoClear, raw, Clipboard};
        let strs: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        // Open the clipboard (retry — another app may briefly hold it). MUST use DoClear: it calls
        // EmptyClipboard first, which is what actually takes clipboard OWNERSHIP — without it
        // SetClipboardData(CF_HDROP) silently fails and the paste is empty (the FileList.write_clipboard
        // convenience uses NoClear, which is the bug we hit).
        let Ok(_clip) = Clipboard::new_attempts(10) else {
            return false;
        };
        raw::set_file_list_with(&strs, DoClear).is_ok()
    }
    // macOS (v0.9.12, C2/H3): the pasteboard was DEAD off-Windows (returned false), so every ⌘C copy
    // silently failed AND mis-toasted. Now write both the NSURL file list and a plain-text path item.
    #[cfg(target_os = "macos")]
    {
        let text = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
        let ok = mac_clipboard::put_files(paths, &text);
        log_event(&format!(
            "clipboard (macOS): wrote {} file URL(s) + text to NSPasteboard — {}",
            paths.len(),
            if ok { "ok" } else { "FAILED" }
        ));
        ok
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = paths;
        false
    }
}

#[cfg(test)]
thread_local! {
    /// Each file list a copy would put on the clipboard, in place of the system's clipboard (the rows read it).
    pub(crate) static COPIED: RefCell<Vec<Vec<PathBuf>>> = const { RefCell::new(Vec::new()) };
    static COPIED_TEXT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// A test build hands a copy's file list to [`COPIED`] in place of the system's clipboard, as a reveal hands its files
/// to `REVEALED`: `true`, the list is taken. The app's build never takes it.
#[cfg(test)]
fn recorded(paths: &[PathBuf]) -> bool {
    COPIED.with(|c| c.borrow_mut().push(paths.to_vec()));
    true
}
#[cfg(not(test))]
fn recorded(_paths: &[PathBuf]) -> bool {
    false
}

/// Test builds capture plain text here just as `recorded` captures file lists.
#[cfg(test)]
pub(crate) fn copy_text_to_clipboard(s: &str) -> bool {
    COPIED_TEXT.with(|c| s.clone_into(&mut c.borrow_mut()));
    true
}

/// Put plain TEXT on the OS clipboard (the title-bar path / EXIF filename click-to-copy).
#[cfg(not(test))]
pub(crate) fn copy_text_to_clipboard(s: &str) -> bool {
    #[cfg(windows)]
    {
        clipboard_win::set_clipboard_string(s).is_ok()
    }
    // macOS (v0.9.12, C2/H3): NSPasteboard plain-text item (was a dead no-op off-Windows).
    #[cfg(target_os = "macos")]
    {
        let ok = mac_clipboard::put_text(s);
        log_event(&format!("clipboard (macOS): wrote text to NSPasteboard — {}", if ok { "ok" } else { "FAILED" }));
        ok
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = s;
        false
    }
}

/// Toast text for a completed copy — names the FILE (stem) + the filetype copied, e.g.
/// "HWU_7781 RAW + JPG copied to clipboard" (user: show filename + type, not a bare file count).
///
/// Language packs (round 2): one whole message per kind; the file name and the format name are
/// values, and "image" — the word for a missing format or name — is its own message.
pub(crate) fn copy_result_text(shot: &Shot, kind: i32, _n: usize) -> String {
    let fin = shot.finished_format().unwrap_or_else(|| i18n::tr("image").to_string());
    let name = if shot.name.is_empty() { i18n::tr("image") } else { shot.name.as_str() };
    match kind {
        2 => tr_format!("{photo} RAW + {format} copied to clipboard", photo = name, format = fin),
        1 => tr_format!("{photo} RAW copied to clipboard", photo = name),
        _ => tr_format!("{photo} {format} copied to clipboard", photo = name, format = fin),
    }
}

/// Copy the shot's file(s) for `kind` (0 finished / 1 RAW / 2 both) and post a success/failure toast to
/// the events centre. Returns true on a real copy. Shared by the context-menu Copy items and the Ctrl+C
/// shortcut (§33) so both give identical feedback (H1 status-visibility).
pub(crate) fn do_copy_kind(shot: &Shot, kind: i32, notif_pending: &RefCell<Vec<NotifEntry>>) -> bool {
    let mut paths: Vec<PathBuf> = Vec::new();
    if (kind == 0 || kind == 2) && shot.jpg.is_some() {
        paths.push(shot.jpg.clone().unwrap());
    }
    if (kind == 1 || kind == 2) && shot.raw.is_some() {
        paths.push(shot.raw.clone().unwrap());
    }
    let n = paths.len();
    // v0.9.12 (C2/H3): truthful, per-OS-agnostic toast gating. THREE outcomes, not two — the old code
    // collapsed "nothing applicable" and "clipboard write failed" into one warn ("Nothing to copy"),
    // which on macOS (where the pasteboard was a dead no-op) mislabelled EVERY copy of a real file as
    // "nothing to copy". Now: n==0 → warn "nothing to copy"; write ok → success; write failed on a
    // non-empty set → error "clipboard unavailable" (there WAS something; the OS clipboard refused it).
    let (text, k, log) = if n == 0 {
        (i18n::tr("Nothing to copy for this photo").to_string(), 2, "copy to clipboard: nothing applicable to copy".to_string())
    } else if copy_files_to_clipboard(&paths) {
        (copy_result_text(shot, kind, n), 1, format!("copied {n} file(s) to clipboard (kind {kind})"))
    } else {
        (
            i18n::tr("Couldn't copy — the clipboard may be in use by another app").to_string(),
            3,
            format!("copy to clipboard: the clipboard was unavailable for {n} file(s) (kind {kind})"),
        )
    };
    let ok = k == 1;
    log_event(&log);
    notif_pending.borrow_mut().push(NotifEntry::new(text, k, std::time::Instant::now()));
    ok
}

/// v0.8.194 (FIX 2026-08-18 §1B): the PLURAL of the function above — copy `kind`'s files for EVERY
/// selected shot, in ONE clipboard write, with ONE toast and ONE log line.
///
/// `copy_files_to_clipboard` has always taken a `&[PathBuf]` (CF_HDROP is a file LIST), so the
/// clipboard layer needed nothing at all for this: what was missing was a caller that had ever been
/// told about the selection. Both new doors — the counted context-menu rows (`copy-selected`) and
/// the armed Ctrl+C — land here, so a bulk copy from the menu and one from the keyboard cannot
/// place different files or say different things (the H1 identity `do_copy_kind` gives the pair of
/// single-shot doors).
///
/// `do_copy_kind` itself is deliberately UNTOUCHED: the single-photo path is what the app does at a
/// selection of none, and it names the file ("HWU_7781 RAW + JPG copied to clipboard"), which a set
/// cannot. The kind table the two share lives in `support::bulk_copy_paths`, which is that
/// function's body mapped — not a second reading of it.
pub(crate) fn do_copy_kind_bulk(
    shots: &[&Shot],
    kind: i32,
    notif_pending: &RefCell<Vec<NotifEntry>>,
) -> bool {
    let set = support::bulk_copy_paths(shots, kind);
    let files = set.paths.len();
    let ok = files > 0 && copy_files_to_clipboard(&set.paths);
    let (text, k) = if ok {
        (bulk_copy_toast(shots, &set, kind), 1)
    } else {
        // The single-shot arm's own wording, in the plural (and count-aware — a selection of one is
        // reachable from the Selection-tile menu, whose counted rows mount on `ctx-tile-selected`).
        (support::bulk_copy_nothing_text(shots.len()), 2)
    };
    log_event(&if ok {
        format!(
            "copied {files} file(s) from {} photo(s) to clipboard (kind {kind}); {} yielded nothing",
            set.photos, set.skipped
        )
    } else {
        "copy to clipboard: nothing to copy or the clipboard was unavailable".to_string()
    });
    notif_pending.borrow_mut().push(NotifEntry::new(text, k, std::time::Instant::now()));
    ok
}

/// v0.8.194 (verifier e, architect ruling 3) — **WHEN ONE PHOTOGRAPH TRAVELLED, THE TOAST NAMES
/// IT.** The owner's recorded ruling on `copy_result_text` ("show filename + type, not a bare file
/// count") predates the bulk path and outranks it: routing a selection of ONE through the counted
/// sentence answered "1 photo copied to clipboard (1 file)", which is strictly less than what the
/// same click said before this round. Reachable two ways — the Selection-tile menu's counted rows
/// mount at a selection of one (`ctx-tile-selected`), and an armed Ctrl+C over a set of one takes
/// the bulk branch by construction — so it is the ordinary case, not a corner.
///
/// The discriminator is `photos == 1`, i.e. how many photographs YIELDED files, not how many were
/// selected: the survivor of "Copy RAW" over three shots where only one has a RAW is still one
/// named photograph. `first_counted` names it, carried out of the kind table's own loop so there is
/// no second yields-a-file predicate here.
///
/// CONSEQUENCE, recorded: this arm drops the "— 2 have no RAW" clause the counted sentence would
/// have carried, because the single form has no room for it. The ruling is explicit that the single
/// form wins at one; the skipped count still reaches the log line, which is where a "why only one?"
/// question is answered.
///
/// A separate function from `do_copy_kind_bulk` so the whole decision is testable without touching
/// the real clipboard (`copy_files_to_clipboard` writes the OS clipboard, which a test must not).
pub(crate) fn bulk_copy_toast(shots: &[&Shot], set: &support::BulkCopySet, kind: i32) -> String {
    if set.photos == 1 {
        if let Some(one) = set.first_counted.and_then(|i| shots.get(i)) {
            return copy_result_text(one, kind, set.paths.len());
        }
    }
    support::bulk_copy_result_text(
        set.photos,
        set.paths.len(),
        set.skipped,
        support::bulk_copy_skipped_what(kind),
    )
}

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "reveal_ask_tests.rs"]
mod reveal_ask_tests;
