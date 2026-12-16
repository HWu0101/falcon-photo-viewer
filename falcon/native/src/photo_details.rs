//! Photo details, their floating panels, and the window's panel preferences.
//! Wire registers the panel callbacks. Frame drains results and updates each
//! panel at its original point in the timer.
//!
//! Readable by others: opening uses the dock model and Compare latches, and
//! captures `State::scan_panel_remap_command`. Settings reads panel memory and
//! the default view. Gestures and
//! rendering share the source-dimensions request sender.
//! Keyboard Escape uses `Shared::pop_floating_panel_for_escape` to remove the latest panel and rebuild.

use crate::*;

impl Shared {
    pub(crate) fn pop_floating_panel_for_escape(&self) {
        self.photo_details.float_exif.borrow_mut().pop();
        (self.photo_details.rebuild_float_exif)();
    }
}

pub(crate) struct State {
    pub panel_lru: Rc<RefCell<Vec<(String, String)>>>,
    pub panel_min_seen: Rc<Cell<(bool, bool, i32)>>,
    pub info_view_pref: Rc<Cell<i32>>,
    pub cmp_info_last: Rc<Cell<bool>>,
    pub cmp_info_by_us: Rc<Cell<bool>>,
    pub exif_model: Rc<slint::VecModel<ExifRow>>,
    pub float_exif: Rc<RefCell<Vec<support::FloatExifEntry>>>,
    float_exif_model: Rc<slint::VecModel<FloatExifPanel>>,
    pub float_exif_built: Rc<RefCell<Vec<(usize, bool, usize)>>>,
    float_exif_drop: Rc<Cell<Option<(f32, f32)>>>,
    pub rebuild_float_exif: Rc<dyn Fn()>,
    pub workers: Workers,
    local: Local,
}

struct Local {
    last_mounted: Cell<bool>,
}

type ExifResult = (usize, u64, Vec<(String, String)>, u8, u8);

pub(crate) struct Workers {
    pub wb_req_tx: Sender<(usize, u64, PathBuf, bool)>,
    pub wb_res_rx: Receiver<(usize, u64, support::WbAnswer)>,
    pub exif_req_tx: Sender<(usize, u64, u8)>,
    pub exif_res_rx: Receiver<ExifResult>,
    pub dims_req_tx: Sender<(usize, u64)>,
}

impl State {
    pub(crate) fn scan_panel_remap_command(
        &self,
    ) -> impl Fn(bool, &[Shot], &identity::ShotIndex, usize, usize) + 'static {
        let float_exif_sc = self.float_exif.clone();
        let float_exif_built_sc = self.float_exif_built.clone();
        let rebuild_float_exif_sc = self.rebuild_float_exif.clone();
        move |scan_same_folder, new_arc, index, start, new_len| {
            let closed = if scan_same_folder {
                let mut v = float_exif_sc.borrow_mut();
                support::float_exif_reresolve_in(&mut v, new_arc, &index.folders(), start.min(new_len.saturating_sub(1)))
            } else {
                let n = float_exif_sc.borrow().len();
                float_exif_sc.borrow_mut().clear();
                n
            };
            if closed > 0 || !float_exif_sc.borrow().is_empty() {
                float_exif_built_sc.borrow_mut().clear(); // force the tick's next signature compare
                rebuild_float_exif_sc();
                log_event(&format!(
                    "float-exif: {} closed on {} ({} still open)",
                    closed,
                    if scan_same_folder { "rescan" } else { "folder change" },
                    float_exif_sc.borrow().len()
                ));
            }
        }
    }

    pub(crate) fn new(
        app: &MainWindow,
        boot: &Settings,
        shots: &Arc<Mutex<identity::LiveList>>,
        meta: &Rc<meta::PerShotMeta>,
        workers: Workers,
    ) -> Self {
        // v0.8.89: per-folder FLOATING-PANEL min-state memory (owner feature). `panel_lru` mirrors
        // `sort_lru` — the capped settings MRU for folders WITHOUT a falcon_review_data.json (journal folders
        // keep the state in the row's `attrs.panel_min`; owner ruling). `panel_min_seen` is the last (info-min,
        // raw-min) pair the recorder observed — the tick records a change only when the live props differ from
        // it. v0.8.98: every write that is NOT a per-panel arrangement — both folder-open choke points,
        // the Settings PANELS seg's apply, the recovery-from-Hidden — reseeds it to the state it just
        // wrote (photo_details::reseed_panel_min_seen), so none of them can create or rewrite a folder's memory.
        // v1.0.0-rc (item 33): the Settings INFO-VIEW seg joins that list (photo_details::apply_info_view_seg).
        // Seven sites, one body — the enumeration lives on `reseed_panel_min_seen` (ledger L44).
        let panel_lru = Rc::new(RefCell::new(boot.panel_folders.clone()));
        // v0.8.138 (X3): the observed triple is (info-min, raw-min, info-view); the birth value carries
        // the same SIMPLE the `info-view` property is born holding, so nothing is "changed" at frame 1.
        let panel_min_seen = Rc::new(Cell::new((false, false, support::INFO_VIEW_SIMPLE)));
        // v1.0.0-rc (queue item 33, OWNER RULING 2.4a, "the Settings value is a FLOOR; folders keep
        // their own memory"): THE INFO-PANEL VIEW'S LAUNCH DEFAULT, and the ONLY thing
        // `build_settings` reads for `Settings.info_view`. It is a cell rather than a Slint property
        // read because the property it would have been read from is `info-view` itself, which a
        // folder open writes (`photo_details::apply_panels_write`) — that is the F4-1 bug this round fixes.
        // Starts in Simple. main.rs seeds it from the same clamped setting as the window.
        // Only `photo_details::apply_info_view_seg` changes it after boot.
        let info_view_pref = Rc::new(Cell::new(support::INFO_VIEW_SIMPLE));
        // v0.8.159 (B2, Q19 first sentence): the compare EDGE memo + "did WE minimise it" latch.
        // v0.8.160 (R2/U2): declared HERE rather than beside the tick's other clones, because
        // `apply_scan` — defined long before them — has to CLEAR them at its forced compare exit. A
        // latch that survives a folder swap makes the next tick restore the OUTGOING folder's panel
        // against the INCOMING folder's freshly seeded memory.
        let cmp_info_last: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        let cmp_info_by_us: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        // last info-panel MOUNTED state (v0.8.95; v0.8.93 ruling 5 tracked EXPANDED, before that
        // `last_info_open`) — the panel coming on screen re-triggers the EXIF build so the WB Kelvin (a
        // heavy RAW read) is only computed when it is actually SHOWING metadata. The minimized "i" stub
        // shows none, and immersive unmounts the panel outright, so both count as collapsed.
        let last_mounted = Cell::new(false);
        // v0.8.95 (v0.8.94-audit V14): the expanded panel's row model is declared HERE, beside the meta
        // caches it renders from, rather than down with the other view models — `apply_scan` (the
        // folder-swap choke point, defined long before them) has to blank it, and a swap that left
        // folder A's rows under folder B's filename is exactly the lie this wave is closing.
        // `app.set_exif_rows` still happens at the models block below, where every other model is bound.
        let exif_model = Rc::new(slint::VecModel::<ExifRow>::default());
        // ── v0.8.159 (B2, OWNER RULING Q19): THE FLOATING EXIF PANELS' STATE. ────────────────────────
        // Declared HERE, beside the cache they render from and above `apply_scan`, for exactly the
        // reason the line above gives for `exif_model`: the folder-swap choke point has to close them,
        // and it is defined long before the models block.
        //
        // `float_exif` is the ORDERED list (open sequence, newest LAST) — that order is what Esc reads
        // ("closes the most recently opened floating panel") and what the spawn cascade counts.
        // `float_exif_model` is its Slint face, written by ONE builder. `float_exif_built` is that
        // builder's per-tick signature memo. `float_exif_drop` is the session's last dragged
        // position — [VD] SESSION-ONLY BY CONSTRUCTION: it is a plain Cell in the run's state, so it
        // resets when the process does, and the ruling's "closes ALL on a folder change" empties the
        // panels that would have read it anyway. No L43 demotion edge is owed: there is no favourable
        // posture to leave, only a remembered point.
        let float_exif: Rc<RefCell<Vec<support::FloatExifEntry>>> = Rc::new(RefCell::new(Vec::new()));
        let float_exif_model = Rc::new(slint::VecModel::<FloatExifPanel>::default());
        let float_exif_built: Rc<RefCell<Vec<(usize, bool, usize)>>> = Rc::new(RefCell::new(Vec::new()));
        let float_exif_drop: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));
        // ── THE ONE BUILDER (mechanism 1: one model, one component — and one producer). ──────────────
        // Every edge that can change what the panels show routes through this: open, close, pin, drag,
        // the folder-swap close-all, the post-op re-resolve, and the tick's parse-landed refresh. There
        // is no second place that writes `float_exif_model`, so the Slint model cannot disagree with
        // the Rust list (L27: every edge through one door).
        //
        // The ROWS are built from the SAME `exif_cache` and with the SAME "Model" filter the docked
        // panel's build uses (step_settle_exif) — a shot with no parse yet publishes an EMPTY list, which the
        // panel renders as a header over an empty body: the honest-loading state, never another
        // photograph's metadata under this one's name.
        let rebuild_float_exif: Rc<dyn Fn()> = {
            let awz = app.as_weak();
            let entries = float_exif.clone();
            let shots_fe = shots.clone();
            // 1.0.7: THE SHARED HANDLE, never a copy of the field. `exif_cache` is a plain `RefCell`
            // inside `PerShotMeta`, so cloning the field copied the map as it stood at boot (empty).
            // From the v1.0.0-rc merge through 1.0.6 every floating panel read that frozen copy and
            // showed a header over an empty body, while the docked panel, reading the live map, filled
            // in. `meta.rs` guards the whole struct against the same copy.
            let meta_fe = meta.clone();
            let model = float_exif_model.clone();
            // What the panels last showed, as (shot, rows, pinned), so the log line below records a
            // change in what the user can see once, not on every drag release.
            let shown: RefCell<Vec<(usize, usize, bool)>> = RefCell::new(Vec::new());
            Rc::new(move || {
                let Some(a) = awz.upgrade() else { return };
                let snap = shots_fe.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let cache = meta_fe.exif_cache.borrow();
                let mut now_shown: Vec<(usize, usize, bool)> = Vec::with_capacity(support::FLOAT_EXIF_MAX);
                let rows: Vec<FloatExifPanel> = entries
                    .borrow()
                    .iter()
                    .map(|e| {
                        let name = snap.get(e.idx).map(|s| s.name.as_str()).unwrap_or("");
                        let rr: Vec<ExifRow> = cache
                            .get(&e.idx)
                            .map(|pairs| {
                                pairs
                                    .iter()
                                    .filter(|(k, _)| k != "Model") // folded-grid-only, exactly as the docked build filters it
                                    // Language packs (round 2): the key above stays English; only the
                                    // drawn label is translated (`support::exif_row_shown`).
                                    .map(|(k, v)| support::exif_row_shown(k, v))
                                    .collect()
                            })
                            .unwrap_or_default();
                        now_shown.push((e.idx, rr.len(), e.pinned));
                        FloatExifPanel {
                            name: name.into(),
                            pinned: e.pinned,
                            x: e.x,
                            y: e.y,
                            rows: slint::ModelRc::new(slint::VecModel::from(rr)),
                        }
                    })
                    .collect();
                // 1.0.7: THE ROWS A PANEL ACTUALLY RECEIVED. The empty-body defect left no trace in
                // falcon.log: the parse succeeded and the open line was written, so nothing showed that
                // the published rows were empty. A multiset match against the previous publish keeps a
                // second panel on the same photograph from being hidden by the first.
                {
                    let mut unmatched = std::mem::take(&mut *shown.borrow_mut());
                    for &(idx, n, pinned) in &now_shown {
                        if let Some(p) = unmatched.iter().position(|&s| s == (idx, n, pinned)) {
                            unmatched.swap_remove(p);
                        } else if n > 0 {
                            log_event(&format!(
                                "float-exif: showing {n} EXIF rows for {} ({})",
                                snap.get(idx).map(|s| s.name.as_str()).unwrap_or("?"),
                                if pinned { "pinned" } else { "following the current photo" }
                            ));
                        }
                    }
                    *shown.borrow_mut() = now_shown;
                }
                // v0.8.160 (Y7 + L22): a panel LEAVING the list destroys its pin button, and a destroyed
                // TouchArea never fires `changed has-hover` — so a close ×, a folder change or a pinned
                // photograph's deletion, made while the pointer rests on another panel's pin, would
                // strand that tip on screen with nothing under it. This is the ONE builder every one of
                // those edges routes through, so the clear belongs here. Ownership-guarded against the
                // two sentences the root declares (the SAME two the panels bind), so a tip another host
                // owns is never touched. (The modal-open unmount edge is R1's own gate observer.)
                let shrank = rows.len() < slint::Model::row_count(&*model);
                crate::late_frames::count!("list_rebuilds"); // the recorder for late pictures: a whole list made again, and its rows
                crate::late_frames::count!("list_rows", rows.len());
                model.set_vec(rows);
                if shrank {
                    let tip = a.global::<Tip>();
                    let t = tip.get_text();
                    if t == a.get_fx_tip_pinned() || t == a.get_fx_tip_following() {
                        tip.set_text("".into());
                    }
                }
            })
        };
        Self {
            panel_lru,
            panel_min_seen,
            info_view_pref,
            cmp_info_last,
            cmp_info_by_us,
            exif_model,
            float_exif,
            float_exif_model,
            float_exif_built,
            float_exif_drop,
            rebuild_float_exif,
            workers,
            local: Local { last_mounted },
        }
    }

    pub(crate) fn install_float_model(&self, app: &MainWindow) {
        let float_exif_model = &self.float_exif_model;
        app.set_float_exif(float_exif_model.clone().into());
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    // ── v0.8.159 (B2, OWNER RULING Q19): THE FLOATING EXIF PANELS' FOUR DOORS. ───────────────────
    // Open · close · pin · drag-landing. Every one of them mutates the ONE Rust list and then calls
    // the ONE builder; none of them writes the Slint model directly.
    {
        let awz = app.as_weak();
        let shared = shared.clone();
        app.on_float_exif_open(move |idx: i32, x: f32, y: f32| {
            let _t = crate::late_frames::callback("info_panel_open");
            let fe = &shared.photo_details.float_exif;
            let folders_here = &shared.photos.folders; // the open folder's row says which folder these photos are in
            let fe_drop = &shared.photo_details.float_exif_drop;
            let shots_fe = &shared.photos.shots;
            let cur_fe = &shared.photos.current;
            let rb = &shared.photo_details.rebuild_float_exif;
            let tcu_fe = shared.notices.toast_counts_unread.clone();
            let tleft_fe = shared.notices.toast_left.clone();
            let Some(a) = awz.upgrade() else { return };
            // [VD] THE CAP IS A REFUSAL, NOT A SILENT EVICTION. Closing someone else's pinned panel
            // to make room destroys deliberate state; doing nothing at all is the L15 no-op. So the
            // fifth request says so, in the app's own transient-toast grammar, and logs it.
            if fe.borrow().len() >= support::FLOAT_EXIF_MAX {
                show_transient_toast(&a, &tcu_fe, &tleft_fe, i18n::tr(support::FLOAT_EXIF_FULL_MSG), 4_000);
                log_event("float-exif: refused — four panels are already open");
                return;
            }
            let snap = shots_fe.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let t = if idx < 0 { *cur_fe.borrow() } else { idx as usize };
            // v0.8.181 (pre-merge review): AND A STALE TARGET SPEAKS TOO. This was a bare `return`.
            // The index arrives from a menu that may have been populated before a rescan retired the
            // photograph, so a user-invoked "View EXIF" could land here and do nothing at all — no
            // panel, no sentence, no log entry to find afterwards. It is a REFUSAL, and this door
            // already has the grammar for one two lines up; it uses the same.
            let Some(shot) = snap.get(t) else {
                show_transient_toast(&a, &tcu_fe, &tleft_fe, i18n::tr(support::FLOAT_EXIF_GONE_MSG), 4_000);
                log_event(&format!(
                    "float-exif: refused — shot {t} is no longer in the folder ({} shots)",
                    snap.len()
                ));
                return;
            };
            // The spawn point, and the [VD] cascade. `open_count` is how many panels are already
            // stacked at the remembered drop point, which is what the offset steps off.
            let top = if a.get_immersive() { 8.0 } else { 52.0 };
            let (px, py) = support::float_exif_spawn(
                (x, y),
                fe_drop.get(),
                fe.borrow().len(),
                {
                    // The LOGICAL window box — the same space `x`/`y` are stored in and the same
                    // one the render clamps against.
                    let s = a.window().size().to_logical(a.window().scale_factor());
                    (s.width, s.height)
                },
                top,
            );
            // OPENS PINNED, always (the ruling: "Opens PINNED to the right-clicked photo") — which
            // is also what makes the right-click on a filmstrip thumb or a compare half mean
            // anything: the panel is about the photograph the user pointed at, not about the stage.
            fe.borrow_mut().push(support::FloatExifEntry {
                key: support::shot_basenames(shot),
                folder: folders_here.row().folder,
                idx: t,
                pinned: true,
                x: px,
                y: py,
            });
            rb();
            log_event(&format!("float-exif: opened on {} ({} open)", shot.name, fe.borrow().len()));
        });
    }
    {
        let awz = app.as_weak();
        let shared = shared.clone();
        app.on_float_exif_close(move |i: i32| {
            let _window = &awz;
            let fe = &shared.photo_details.float_exif;
            let rb = &shared.photo_details.rebuild_float_exif;
            let i = i.max(0) as usize;
            if i < fe.borrow().len() {
                fe.borrow_mut().remove(i);
                rb();
            }
        });
    }
    {
        let awz = app.as_weak();
        let shared = shared.clone();
        app.on_float_exif_toggle_pin(move |i: i32| {
            let _window = &awz;
            let fe = &shared.photo_details.float_exif;
            let folders_here = &shared.photos.folders; // the open folder's row says which folder these photos are in
            let shots_fe = &shared.photos.shots;
            let cur_fe = &shared.photos.current;
            let rb = &shared.photo_details.rebuild_float_exif;
            let i = i.max(0) as usize;
            let snap = shots_fe.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let c = *cur_fe.borrow();
            {
                let mut v = fe.borrow_mut();
                let Some(e) = v.get_mut(i) else { return };
                e.pinned = !e.pinned;
                if e.pinned {
                    // PINNING captures what is on screen NOW — the panel stops following and locks
                    // to the photograph it is currently showing, which for an unpinned panel is the
                    // current shot. Its identity key is re-taken at the same moment, so the pin is
                    // to the PHOTOGRAPH and survives a re-sort.
                    if let Some(s) = snap.get(e.idx) {
                        e.key = support::shot_basenames(s);
                        e.folder = folders_here.row().folder;
                    }
                } else {
                    // RELEASING makes it follow the current image, starting this instant rather
                    // than at the next navigation (the tick's re-target would otherwise leave it
                    // showing the old shot until something moved).
                    e.idx = c.min(snap.len().saturating_sub(1));
                    if let Some(s) = snap.get(e.idx) {
                        e.key = support::shot_basenames(s);
                        e.folder = folders_here.row().folder;
                    }
                }
            }
            rb();
        });
    }
    {
        let awz = app.as_weak();
        let shared = shared.clone();
        app.on_float_exif_moved(move |i: i32, x: f32, y: f32| {
            let _window = &awz;
            let fe = &shared.photo_details.float_exif;
            let fe_drop = &shared.photo_details.float_exif_drop;
            let rb = &shared.photo_details.rebuild_float_exif;
            let i = i.max(0) as usize;
            {
                let mut v = fe.borrow_mut();
                let Some(e) = v.get_mut(i) else { return };
                e.x = x;
                e.y = y;
            }
            // THE SESSION LATCH the ruling names: "once one is dragged, new panels open at the last
            // dragged position for the session". Per-session by construction — it lives in this
            // run's state and nothing writes it to disk.
            fe_drop.set(Some((x, y)));
            // Republished SYNCHRONOUSLY, inside the release event: the Slint arm zeroes its live
            // drag offset on the next statement, so a deferred publish would snap the panel back
            // to its old position for one frame.
            rb();
        });
    }

    // v0.8.97 (owner ruling 2026-07-26): the Settings DISPLAY seg's cell → the persisted LAUNCH
    // PREFERENCE *and* an immediate apply to both floating panels, through the ONE tested map
    // (photo_details::apply_panels_seg → support::PanelsSegCell). The seg's `sel` binds straight to
    // `panels-default`, which nothing else writes — so the highlight shows the preference and stays
    // put while the i key / − buttons / stub clicks / menus move the panels themselves.
    // v0.8.98 (v0.8.97-audit C1/C11): `panel_min_seen` rides along so the apply is INVISIBLE to the
    // per-folder recorder — a global preference click is not an arrangement of whatever folder
    // happens to be open behind the Settings sheet (see photo_details::apply_panels_seg).
    {
        let awz_iseg = app.as_weak();
        let shared = shared.clone();
        app.on_set_panels_default(move |cell| {
            let pms_iseg = shared.photo_details.panel_min_seen.clone();
            if let Some(a) = awz_iseg.upgrade() {
                apply_panels_seg(&a, cell, &pms_iseg);
            }
        });
    }

    // v1.0.0-rc (queue item 33, OWNER RULING 2.4a): the Floating-panels card's SECOND seg — the
    // info panel's view — wired exactly as the row above it, through ONE tested body
    // (photo_details::apply_info_view_seg → support::InfoView). It writes the PREFERENCE cell
    // `build_settings` persists, mirrors it into the seg's own `info-view-default` highlight,
    // applies it to the panel on screen (owner Q2's "immediate + default"), and reseeds
    // `panel_min_seen` so a global preference click is not banked as the open folder's
    // arrangement (v0.8.98's rule, and the reason `pms_ivseg` rides along).
    // v1.0.0-rc (queue item 31, sheet 2.5a): the hover A/B row's own callback. The VALUE is written
    // by the `Seg`'s own arm and persisted straight off the live property, so this exists for the
    // field-log line — and for `support::HoverAppears::label()`'s production use, exactly as
    // `apply_info_view_seg`'s line is `InfoView::label()`'s. The handler upgrades a weak window to publish the value.
    {
        let awz_hva = app.as_weak();
        let shared = shared.clone();
        app.on_set_hover_appears(move |cell| {
            let _details = &shared.photo_details;
            if let Some(a) = awz_hva.upgrade() {
                apply_hover_appears(&a, cell);
            }
        });
    }
    {
        let awz_ivseg = app.as_weak();
        let shared = shared.clone();
        app.on_set_info_view_default(move |cell| {
            let pms_ivseg = shared.photo_details.panel_min_seen.clone();
            let ivp_seg = shared.photo_details.info_view_pref.clone();
            if let Some(a) = awz_ivseg.upgrade() {
                apply_info_view_seg(&a, cell, &pms_ivseg, &ivp_seg);
            }
        });
    }

    // v0.8.97 (ruling 4): THE shared recovery-from-Hidden, called by the revealed corner stub's
    // click and the context-menu / macOS View row (and, Rust-side, by the i key's second press via
    // operation_notices::apply_info_key). One body, so every affordance restores the same thing — both panels,
    // expanded, except from the legacy pair where the develop panel is already visible.
    // v0.8.98 (v0.8.97-audit C6/C7): a recovery is not an arrangement either — same reseed, so
    // finding your way back from Hidden never banks an expanded pair into the open folder.
    {
        let awz_prest = app.as_weak();
        let shared = shared.clone();
        app.on_restore_panels(move || {
            let pms_prest = shared.photo_details.panel_min_seen.clone();
            if let Some(a) = awz_prest.upgrade() {
                apply_panels_restore(&a, &pms_prest);
            }
        });
    }
}

pub(crate) enum Step<'a> {
    Drain { generation: u64, shots: &'a [Shot] },
    ComparePanel,
    Settle { view: window_state::View<'a>, stopped: bool, last_motion: &'a RefCell<Instant> },
    Float { view: window_state::View<'a>, stopped: bool, last_motion: &'a RefCell<Instant> },
}

pub(crate) fn frame(frame: &Frame<'_>, now: Instant, step: Step<'_>) {
    match step {
        Step::Drain { generation, shots } => drain_arrivals(frame, now, generation, shots),
        Step::ComparePanel => compare_panel(frame),
        Step::Settle { view, stopped, last_motion } => settle_panel(frame, now, view, stopped, last_motion),
        Step::Float { view, stopped, last_motion } => float_panels(frame, now, view, stopped, last_motion),
    }
}

fn drain_arrivals(frame: &Frame<'_>, now: Instant, gen_now: u64, shots_now: &[Shot]) {
    let state = &frame.shared.photo_details;
    let wb_res_rx = &state.workers.wb_res_rx;
    let exif_res_rx = &state.workers.exif_res_rx;
    let meta_t = &frame.shared.photos.meta;
    let cur_t = &frame.shared.photos.current;
    let rot_t = &frame.shared.photos.rot;
    drain_wb(wb_res_rx, gen_now, &meta_t.wb_cache, cur_t, &meta_t.exif_built);
    drain_exif(exif_res_rx, gen_now, shots_now, &meta_t.exif_cache, &meta_t.exif_requested, &meta_t.exif_retry, cur_t, &meta_t.exif_built, rot_t, now);
}

fn compare_panel(frame: &Frame<'_>) {
    // v0.8.159 (B2, Q19 first sentence): the compare EDGE memo + "did WE minimise it" latch.
    // Declared above apply_scan (v0.8.160, R2), which clears the same two cells.
    let app = frame.app;
    let state = &frame.shared.photo_details;
    let cmp_info_last_t = &state.cmp_info_last;
    let cmp_info_by_us_t = &state.cmp_info_by_us;
    let panel_min_seen_t = &state.panel_min_seen;
    step_compare_info_panel(app, cmp_info_last_t, cmp_info_by_us_t, panel_min_seen_t);
}

fn settle_panel(
    frame: &Frame<'_>,
    now: Instant,
    view: window_state::View<'_>,
    stopped: bool,
    lm_t: &RefCell<Instant>,
) {
    let app = frame.app;
    let c = view.current;
    let gen_now = view.generation;
    let shots_now = view.shots;
    let state = &frame.shared.photo_details;
    let photos = &frame.shared.photos;
    let last_mounted_t = &state.local.last_mounted;
    let meta_t = &photos.meta;
    let exif_req_tx_t = &state.workers.exif_req_tx;
    let roi_t = &frame.shared.render.cells.roi;
    let dims_req_tx_t = &state.workers.dims_req_tx;
    let wb_req_tx_t = &state.workers.wb_req_tx;
    let exif_model = &state.exif_model;
    let output_gamut_t = &frame.shared.display_colour.output_gamut;
    let rot_t = &photos.rot;
    step_settle_exif(
        app, c, now, stopped, gen_now, shots_now, lm_t, last_mounted_t, &meta_t.exif_built,
        &meta_t.cs_built,
        &meta_t.exif_cache, &meta_t.exif_requested, &meta_t.exif_retry, exif_req_tx_t, &roi_t.src, &meta_t.dims_requested,
        dims_req_tx_t, &meta_t.wb_cache, &meta_t.wb_requested, wb_req_tx_t, exif_model, output_gamut_t,
        &meta_t.shot_gamut, rot_t, &meta_t.file_gamuts,
    );
}

fn float_panels(
    frame: &Frame<'_>,
    now: Instant,
    view: window_state::View<'_>,
    stopped: bool,
    lm_t: &RefCell<Instant>,
) {
    // v0.8.159 (B2, Q19): the floating panels' list, its publish memo, and the ONE builder.
    let c = view.current;
    let gen_now = view.generation;
    let shots_now = view.shots;
    let photos = &frame.shared.photos;
    let state = &frame.shared.photo_details;
    let folders_t = &photos.folders;
    let float_exif_t = &state.float_exif;
    let meta_t = &photos.meta;
    let exif_req_tx_t = &state.workers.exif_req_tx;
    let rot_t = &photos.rot;
    let float_exif_built_t = &state.float_exif_built;
    let rebuild_float_exif_t = state.rebuild_float_exif.as_ref();
    step_float_exif(
        c, now, gen_now, shots_now, &identity::ListFolders::One(folders_t.row().folder), float_exif_t, &meta_t.exif_cache, &meta_t.exif_requested,
        &meta_t.exif_retry, exif_req_tx_t, rot_t, float_exif_built_t,
        // v0.8.160 (P2/U4): the docked panel's own settle term, verbatim — one predicate, both
        // EXIF surfaces, so an unpinned panel can never re-target (and re-parse, and rebuild the
        // whole Slint model on this thread) once per index of a held browse.
        stopped && now.duration_since(*lm_t.borrow()) >= Duration::from_millis(SETTLE_MS),
        rebuild_float_exif_t,
    );
}

/// 0b) white-balance Kelvin (off-thread) → cache; rebuild EXIF if it's the on-screen shot.
///
/// Fix round 2 (`CS-13`): a [`support::WbAnswer::CloudOnly`] answer caches NOTHING and leaves the
/// request latch (`wb_requested`) set, so Preview mode never asks again for that RAW; turning RAW mode
/// on re-arms it (`on_set_raw` drops every latch with no cached reading), because then the view reads
/// the RAW anyway. The panel meanwhile shows what it shows for a photo with no RAW.
pub(crate) fn drain_wb(
    rx: &Receiver<(usize, u64, support::WbAnswer)>,
    gen_now: u64,
    wb_cache: &RefCell<HashMap<usize, Option<u32>>>,
    cur: &RefCell<usize>,
    exif_built: &Cell<Option<(usize, bool, u32)>>,
) {
    while let Ok((id, gen, answer)) = rx.try_recv() {
        let support::WbAnswer::Kelvin(k) = answer else { continue };
        if gen == gen_now {
            wb_cache.borrow_mut().insert(id, k);
            if id == *cur.borrow() {
                exif_built.set(None); // rebuild so the WB cell picks up the K
            }
        }
    }
}

/// Fix round 2 (`CS-13`): RAW mode turned on — every white-balance latch with no cached reading is
/// dropped, so a reading Preview skipped (an online-only RAW the view did not read) is asked for again,
/// now that the view reads the RAW. One still on its way is asked once more, which is harmless.
pub(crate) fn rearm_wb_for_raw_mode(wb_requested: &RefCell<HashSet<usize>>, wb_cache: &RefCell<HashMap<usize, Option<u32>>>) {
    let cache = wb_cache.borrow();
    wb_requested.borrow_mut().retain(|i| cache.contains_key(i));
}

// ── v0.8.89: bounded EXIF empty-parse RETRY (the "blank panel during import" self-heal) ──────────
// A shot whose file is still mid-copy / 0-byte / momentarily locked parses to an EMPTY row set. The
// pre-v0.8.89 drain cached that empty vec PERMANENTLY (`exif_cache.insert(id, empty)`), so the request
// gate `!exif_cache.contains_key(&c)` short-circuited forever and the (idx)-keyed latch never re-fired:
// the EXIF grid stayed blank and the colour chip stuck at the "sRGB → Custom" default even after the
// file finished importing — only a manual retry tap or a folder reopen recovered it (window_render.rs `on_retry_detail`
// documents that exact hazard). This makes an empty result a RETRYABLE state: the empty is NOT cached,
// the request latch is cleared, and a spaced re-request fires on the next settle — CAPPED so a genuinely
// EXIF-less file self-limits to the honest no-data panel (an empty vec cached once) instead of spinning.

/// Max EXIF empty-parse attempts per shot per session before we accept the file has no EXIF and cache
/// the empty result honestly. 5 parses spread over the backoff schedule below (~11 s total) — enough for
/// a slow import / OneDrive hydration to finish, bounded so a truly EXIF-less file never loops forever.
pub(crate) const EXIF_RETRY_CAP: u8 = 5;

/// Backoff before re-requesting after the Nth empty result (N = `attempts`, 1-based). 1→750 ms, 2→1.5 s,
/// 3→3 s, 4→6 s (the shift caps at 3). Pure (unit-tested).
pub(crate) fn exif_retry_backoff(attempts: u8) -> Duration {
    let shift = attempts.saturating_sub(1).min(3);
    Duration::from_millis(750u64 << shift)
}

/// Per-shot EXIF retry bookkeeping: empty results seen so far + the earliest instant to re-request.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExifRetry {
    pub(crate) attempts: u8,
    pub(crate) next_at: Instant,
}

/// What `drain_exif` does with a landed (non-dropped) EXIF result. PURE — the state table is unit-tested.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ExifDrain {
    /// Non-empty rows → cache them (success; the shot is now cached so the gate stops firing).
    Store,
    /// Empty rows, still under the cap → do NOT cache; record this attempt + clear the request latch so
    /// the next settle re-requests after the backoff (self-heal for a mid-copy / locked file).
    Retry,
    /// Empty rows, cap reached → cache the empty vec HONESTLY (the panel shows its normal no-data state
    /// and the gate stops re-firing — a genuinely EXIF-less file must not spin forever).
    GiveUp,
}

/// The drain decision for a landed result. `empty` = the rows are empty; `attempts_before` = empty
/// results already recorded for this shot; `cap` = [`EXIF_RETRY_CAP`]. This landing is the Nth attempt
/// where N = `attempts_before + 1`, so the cap is reached when `attempts_before + 1 >= cap`. Pure.
pub(crate) fn exif_drain_decision(empty: bool, attempts_before: u8, cap: u8) -> ExifDrain {
    if !empty {
        ExifDrain::Store
    } else if attempts_before.saturating_add(1) >= cap {
        ExifDrain::GiveUp
    } else {
        ExifDrain::Retry
    }
}

/// v0.8.93 (ruling 5): the info panel's MOUNT edge. Returns true on the frame the expanded panel
/// goes not-on-screen → on-screen and updates the tracker; false otherwise. PURE over its inputs and
/// unit-tested, so the rebuild trigger is provable rather than "two lines nobody re-reads".
/// Extracted precisely because the gate moved off `info-open` (which the old code tracked) onto a
/// DERIVED value: a minimize→expand round trip inside an already-open panel is an edge, and an
/// open→minimized transition is a collapse.
///
/// v0.8.95 (v0.8.94-audit V4): the input is the panel's REAL mount predicate — `info_expanded(open,
/// min) && !immersive` — not the two fields alone. The expanded panel's mount gate carries a third
/// term (`(!root.immersive || root.chrome-fading)`), so steady immersive genuinely UNMOUNTS it and
/// leaving immersive REMOUNTS it with no field change: on the two-field edge that remount fired
/// nothing, so the panel faded back in still showing the shot it was built on. One predicate, one
/// tracker, so the expand edge and the immersive-exit edge cannot diverge.
pub(crate) fn mounted_edge(mounted_now: bool, last: &Cell<bool>) -> bool {
    let edge = mounted_now && !last.get();
    last.set(mounted_now);
    edge
}

/// v0.8.95 (v0.8.94-audit V4/V14): THE honest blank — clear the folded brief AND the expanded grid in
/// one place. Called from every edge where the panel (re)starts on a shot whose rows are not cached:
/// the mount edge in `step_settle_exif` (expanding, and remounting on immersive exit) and the FOLDER
/// SWAP choke point in `apply_scan`, where the whole cache is dropped and `info-name` is blanked but
/// the rows underneath it were left describing the OLD folder's shot. Two writers, one helper, so the
/// edges cannot drift apart — which is exactly how the swap edge came to be missed.
pub(crate) fn blank_exif_panel(app: &MainWindow, exif_model: &slint::VecModel<ExifRow>) {
    app.set_exif_brief(ExifBrief::default());
    exif_model.set_vec(Vec::<ExifRow>::new());
}

/// Whether `step_settle_exif` should (re-)request an EXIF parse for the current shot. PURE. `cached` = a
/// FINAL answer is in `exif_cache` (real rows, or a given-up empty); `in_flight` = the request latch is
/// set (a parse is outstanding); `backoff_ready` = the retry backoff has elapsed (always true for the
/// first attempt — no prior record). The caller sets the latch when this returns true. Pure (unit-tested).
pub(crate) fn exif_should_request(cached: bool, in_flight: bool, backoff_ready: bool) -> bool {
    !cached && !in_flight && backoff_ready
}

/// v0.8.94 (v0.8.93-audit C12): ruling 5's DEFERRAL, expressed as a decision instead of an ordering
/// convention. `step_settle_exif` already returns early while collapsed, but that made "a collapsed
/// panel never spends an `EXIF_RETRY_CAP` attempt" a property of where one `return` sits — provable
/// only by reading the function, and silently lost if the gate ever moved below the request site
/// (the old `collapsed_deferral_consumes_no_retry_attempts` drained an empty channel and could not
/// have caught it). Folding the gate INTO the request predicate makes the guarantee survive that
/// edit: with the panel collapsed no request can be emitted however the surrounding code is
/// arranged, so no result can land, so `exif_retry`'s attempts + `next_at` are untouchable. PURE
/// (unit-tested).
///
/// v0.8.95 (v0.8.94-audit V4): the term is `mounted` — expanded AND not immersive — because immersive
/// hard-unmounts the panel too. Deferral there is the same deal as behind the stub: nothing on screen,
/// so nothing parsed and no retry budget spent, and the mount edge on immersive EXIT re-requests + blanks.
pub(crate) fn exif_should_request_now(
    mounted: bool,
    cached: bool,
    in_flight: bool,
    backoff_ready: bool,
) -> bool {
    mounted && exif_should_request(cached, in_flight, backoff_ready)
}

/// 0c) EXIF rows (parsed off-thread, E) → cache; rebuild the panel if it's the on-screen shot. v0.8.89:
/// empty parses are RETRYABLE (see the retry block above) — they are NOT cached until the cap is hit.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
pub(crate) fn drain_exif(
    rx: &Receiver<(usize, u64, Vec<(String, String)>, u8, u8)>,
    gen_now: u64,
    shots: &[Shot], // v0.8.89: name lookup for the once-per-shot retry log lines
    exif_cache: &RefCell<HashMap<usize, Vec<(String, String)>>>,
    exif_requested: &RefCell<HashSet<usize>>, // v0.8.89: cleared on an empty/dropped result so the gate re-arms
    exif_retry: &RefCell<HashMap<usize, ExifRetry>>, // v0.8.89: bounded empty-parse retry bookkeeping
    cur: &RefCell<usize>,
    exif_built: &Cell<Option<(usize, bool, u32)>>,
    rot: &RotState, // F1: the live rotation state — drop a landing whose baked turns went stale
    now: Instant,   // v0.8.89: backoff schedule base
) {
    while let Ok((id, gen, pairs, base, applied)) = rx.try_recv() {
        if gen != gen_now {
            // H2 (gen guard): a stale-FOLDER result. The folder swap already cleared exif_requested +
            // exif_retry for the whole map (an OLD-folder index has no live latch), so dropping is enough.
            continue;
        }
        // F1 (§5 defect #4) / H2 (orientation guard): the oriented-Dimensions row was composed from the
        // delta captured at REQUEST time. A rotate / auto-orient flip that landed after the request makes
        // this in-flight result stale. Drop it — and ONLY drop it: the request latch MUST stay set,
        // because every path that changes the live compose (manual rotate, the auto-orient wholesale
        // flip, a written-orientation landing) already clears the latch itself and re-requests, so by
        // the time this stale result lands the latch is owned by that STILL-OUTSTANDING correctly-
        // oriented request. Clearing it here (the v0.8.90-reverted v0.8.89 line) let the settle gate
        // fire a redundant PARALLEL request; on a mid-copy file both parses come back empty and the
        // pair double-counts the bounded retry budget with no backoff spacing (v0.8.89 audit YELLOW).
        // NOT counted toward the empty-parse cap — a rotate storm must never exhaust a shot's budget.
        if applied != rot.compose(base, id) {
            continue;
        }
        let attempts_before = exif_retry.borrow().get(&id).map_or(0, |r| r.attempts);
        match exif_drain_decision(pairs.is_empty(), attempts_before, EXIF_RETRY_CAP) {
            ExifDrain::Store => {
                exif_retry.borrow_mut().remove(&id); // a good parse clears any prior empty streak
                exif_cache.borrow_mut().insert(id, pairs);
                if id == *cur.borrow() {
                    exif_built.set(None);
                }
            }
            ExifDrain::Retry => {
                // Do NOT cache the empty. Record the attempt + schedule the spaced re-request, and clear
                // the request latch so step_settle re-fires once the backoff elapses.
                let attempts = {
                    let mut m = exif_retry.borrow_mut();
                    let e = m.entry(id).or_insert(ExifRetry { attempts: 0, next_at: now });
                    e.attempts = e.attempts.saturating_add(1);
                    e.next_at = now + exif_retry_backoff(e.attempts);
                    e.attempts
                };
                exif_requested.borrow_mut().remove(&id);
                if attempts == 1 {
                    // once per shot (first empty), NOT per retry
                    log_event(&format!(
                        "exif: empty parse for {} — will retry on settle",
                        shots.get(id).map(|s| s.name.as_str()).unwrap_or("?")
                    ));
                }
            }
            ExifDrain::GiveUp => {
                // Cap reached: cache the empty (`pairs`) HONESTLY so the panel shows its no-data state and
                // the gate stops re-firing. Clear the latch + retry record (the cache now blocks re-request).
                exif_retry.borrow_mut().remove(&id);
                exif_requested.borrow_mut().remove(&id);
                exif_cache.borrow_mut().insert(id, pairs);
                if id == *cur.borrow() {
                    exif_built.set(None);
                }
                log_event(&format!(
                    "exif: no EXIF after {EXIF_RETRY_CAP} attempts for {}",
                    shots.get(id).map(|s| s.name.as_str()).unwrap_or("?")
                ));
            }
        }
    }
}

/// v0.8.98 (v0.8.97-audit C1/C6/C7/C11): make the four panel fields as they stand RIGHT NOW invisible
/// to the per-folder min-state recorder.
///
/// The recorder (`record_panel_min_toggle`) is a TICK OBSERVER: it banks the current folder's memory
/// whenever the live `(info-min, raw-min)` pair differs from `panel_min_seen`. Reseeding that pair to
/// what a write just produced means the write is not a "user arrangement" and does not become one —
/// the exact pattern the two folder-OPEN choke points have always used (the boot folder and the
/// cross-folder swap, both now through `apply_scan` in folder_opening.rs), extracted here so every call site runs one body and a new site can't invent a variant.
///
/// THE SITES, RE-COUNTED AGAINST THE TREE at v1.0.0-rc (item 33) — SEVEN, one body (ledger L44:
/// the enumerated-sites list IS the check, so a new writer is added to it here and in the three
/// comments that repeat it): the boot folder open · `apply_scan`'s cross-folder swap (both through
/// `apply_scan`, folder_opening.rs) ·
/// `reseed_panel_min_seen_at_boot` (the empty launch) · `apply_panels_seg` · `apply_info_view_seg`
/// (item 33's Settings row) · `apply_panels_restore` · `step_compare_info_panel` (two write
/// branches, one function). "Five" stood here from v0.8.98 until this recount.
pub(crate) fn reseed_panel_min_seen(app: &MainWindow, panel_min_seen: &Cell<(bool, bool, i32)>) {
    // v0.8.138 (X3): the info VIEW joins the observed triple. It has to: the seg and the recovery
    // reseed so their own writes are invisible to the recorder, and a reseed that read only the two
    // min flags would leave the view half of the triple stale — the very next tick would then see a
    // "change" the user never made and bank it into the open folder's memory.
    panel_min_seen.set((app.get_info_min(), app.get_raw_min(), app.get_info_view()));
}

/// v0.8.99 (R0b): the BOOT seed of the same recorder — the sixth site, and the one that must run
/// even when nothing was opened at all.
///
/// `panel_min_seen` is born `(false, false)` (`photo_details::State::new`'s `Rc::new(Cell::new(...))`), and until
/// v0.8.99 the only boot-time reseed lived INSIDE the `len0 > 0` block that also resolves the boot
/// folder's panels. On a plain / empty launch (`len0 == 0`) that block is skipped — while the
/// old-schema `info_min_boot` migration a few hundred lines above may already have set
/// `info_min = true`. The very first tick then saw live `(true, false)` ≠ seen `(false, false)`,
/// called it a user arrangement, and MINTED an MRU slot (or a journal attr) for `cur_dir` — which
/// on an empty launch is `boot.last_dir`, a folder the user has not opened this session and has
/// certainly not arranged. The memory is supposed to record only what the user arranged.
///
/// `_had_photos` is main's `len0 > 0` — the condition that gates the boot open choke point and its
/// reseed — taken and DELIBERATELY IGNORED, the same way `LastScannedDir::record` takes and ignores
/// it. Taking it makes the difference explicit at the one call site where the two rules sit side by
/// side, and it is what lets the rig test falsify the rule: an implementation that honoured it
/// re-creates the minting bug exactly.
pub(crate) fn reseed_panel_min_seen_at_boot(
    app: &MainWindow,
    panel_min_seen: &Cell<(bool, bool, i32)>,
    _had_photos: bool,
) {
    reseed_panel_min_seen(app, panel_min_seen);
}

/// v0.8.97: THE one writer of the four floating-panel fields. Every path that moves BOTH panels at
/// once — the Settings seg's immediate apply, a folder/photo open — funnels through here, so
/// "Minimised" can never come to mean two slightly different things in two call sites. `min: None`
/// is the Hidden cell's strict-subset write: neither panel forgets the view it was left in.
fn apply_panels_write(app: &MainWindow, w: support::PanelsWrite) {
    app.set_info_open(w.open);
    app.set_raw_open(w.open);
    if let Some((im, rm)) = w.min {
        app.set_info_min(im);
        app.set_raw_min(rm);
    }
    // v0.8.138 (X3): `view: None` means LEAVE THE VIEW ALONE, and every seg cell sends None — only a
    // folder open carrying a remembered layout ever moves it. Same strict-subset grammar as `min`.
    if let Some(v) = w.view {
        app.set_info_view(support::info_view_or_standard(v));
    }
}

/// v0.8.97 (owner ruling 2026-07-26): THE Settings floating-panels seg dispatch. The cell index the
/// `Seg` emits does TWO things (owner Q2, "immediate + default"): it becomes the persisted LAUNCH
/// PREFERENCE (`panels-default` → `Settings.panels_default` via build_settings), and it is applied
/// to both panels right now through the tested pure map. Registered by `photo_details::wire` on
/// `set-panels-default`; the rig test registers the same one-liner, so there is one body and no
/// in-.slint twin of the mapping. An out-of-range index writes nothing — not even the preference.
///
/// This replaces v0.8.93's `apply_info_seg`, whose `debug_assert` cross-checked the seg's two halves
/// (a .slint read map against a Rust write map). There is no read map any more: `sel` binds straight
/// to `panels-default`, which this function is the only writer of, so the highlight equals the
/// clicked cell by construction rather than by agreement between two languages.
///
/// v0.8.98 (v0.8.97-audit C1/C6/C7/C11) — THE PER-FOLDER MEMORY DOES NOT SEE THIS WRITE. v0.8.93
/// argued the opposite ("the recorder is a tick observer, so it records a seg write exactly as it
/// records an i-key or − button write"), which was true of the code and wrong about the model. Under
/// the owner's ruling the memory holds WHAT THE USER ARRANGED PANEL BY PANEL; a GLOBAL preference
/// click is not an arrangement of the folder that happens to be open behind the Settings sheet. Left
/// as it was, clicking any cell silently created or rewrote that folder's memory — so the folder
/// then reopened in the cell's state for ever, "memory wins over the preference" became "the last
/// cell you clicked wins", and Hidden's strict-subset write banked a min pair the user never chose.
/// So the seg reseeds `panel_min_seen` to exactly what it just wrote (`reseed_panel_min_seen` — the
/// folder-open pattern) and the recorder's next tick sees no change. Genuine per-panel input (the i
/// key, a − button, a stub click) is untouched and records exactly as before.
pub(crate) fn apply_panels_seg(app: &MainWindow, cell: i32, panel_min_seen: &Cell<(bool, bool, i32)>) {
    let Some(target) = support::PanelsSegCell::from_index(cell) else {
        return; // out of range — never a silent partial write
    };
    app.set_panels_default(cell);
    apply_panels_write(app, target.writes());
    reseed_panel_min_seen(app, panel_min_seen);
}

/// v1.0.0-rc (queue item 33, OWNER RULING 2.4a) — THE Settings "Info panel view" seg's dispatch.
///
/// `apply_panels_seg` directly above, one row down the same card, and deliberately the same
/// shape: the cell index does TWO things (owner Q2's "immediate + default", which is the
/// precedent this row was designed against) — it becomes the persisted LAUNCH DEFAULT
/// (`info_view_pref` → `Settings.info_view` through `build_settings`) and it is applied to the
/// panel on screen right now.
///
/// AND IT RESEEDS THE PER-FOLDER RECORDER. `panel_min_seen` observes
/// `(info-min, raw-min, info-view)` since v0.8.138 (X3), so a write here that skipped the reseed
/// would be banked by the very next tick as the open folder's own arrangement — a GLOBAL
/// preference click minting a per-folder memory, the class `apply_panels_seg` exists to avoid on
/// the row above and the one ledger L44 names. The row that proves it:
/// `the_settings_view_is_a_floor_only_the_settings_row_moves` part (3), whose recorder assert
/// reddens when this line is deleted.
///
/// An out-of-range index writes NOTHING — not the preference, not the properties, not the reseed.
pub(crate) fn apply_info_view_seg(
    app: &MainWindow,
    cell: i32,
    panel_min_seen: &Cell<(bool, bool, i32)>,
    info_view_pref: &Cell<i32>,
) {
    let Some(view) = support::InfoView::from_index(cell) else {
        return; // out of range — never a silent partial write
    };
    let v = view.index();
    info_view_pref.set(v); // THE floor: build_settings reads this cell and never the property
    app.set_info_view_default(v); // the seg's own highlight — the PREFERENCE, not the live view
    app.set_info_view(v); // …and the panel on screen, now (owner Q2's immediate half)
    reseed_panel_min_seen(app, panel_min_seen);
    // ONE field-log line per click, the `apply_panels_open` precedent directly below: a
    // Settings pick is user-paced, so the line costs nothing, and it names the cell through
    // `InfoView::label()` — the same one source the seg renders — so a field log says the word
    // the user clicked instead of an index nobody can map back.
    log_event(&format!("info view: default → {} (applied to the open panel)", view.label()));
}

/// v0.8.97 (owner Q1): apply a GENUINE folder/photo open to both panels. `memory` is this folder's
/// remembered `(info-min, raw-min)` pair (`resolve_panel_min`) — present ⇒ it wins and both panels
/// come back visible in those views; absent ⇒ the launch preference decides. Called from the two
/// open choke points (the boot folder and apply_scan's cross-folder swap, both through `apply_scan` in
/// folder_opening.rs); a SAME-folder
/// rescan deliberately never reaches it.
///
/// A persisted value outside 0..2 is impossible (load_settings clamps, the `Seg` clamps its own hit
/// test) — the fallback is On rather than a silent no-op so a corrupted preference still yields the
/// visible, recoverable state rather than panels the user has to hunt for.
/// v0.8.98: ONE field-log line per genuine open, naming which of the two rules decided. It is the
/// only external evidence that the same-folder gate (support::LastScannedDir) let this open through
/// at all — the C9 failure was a SILENT skip, indistinguishable in a log from "the preference is
/// working". A folder open is user-paced, so one line costs nothing.
pub(crate) fn apply_panels_open(app: &MainWindow, memory: Option<(bool, bool, i32)>) {
    let pref = support::PanelsSegCell::from_index(app.get_panels_default())
        .unwrap_or(support::PanelsSegCell::On);
    let w = support::panels_at_open(memory, pref);
    apply_panels_write(app, w);
    log_event(&format!(
        "panels: open applied via {} → open={} min={:?}",
        match memory {
            Some(m) => format!("folder memory {m:?}"),
            None => format!("launch preference {}", pref.label()),
        },
        w.open,
        w.min
    ));
}

/// v0.8.97 (ruling 4): THE recovery-from-Hidden body — one implementation behind every affordance
/// (the i key's second press via `apply_info_key`, the revealed stub's click and the context-menu /
/// macOS View row via the `restore-panels` callback). The info panel always comes back ON and
/// EXPANDED; the develop panel joins it only when it is actually hidden (`recovery_opens_develop` —
/// the LEGACY pair, info hidden with the develop panel still visible, leaves that panel alone).
///
/// Deliberately NOT `apply_panels_write`: this is not a cell, and it must be able to move one panel
/// without touching the other.
///
/// v0.8.98 (v0.8.97-audit C6/C7): a RECOVERY IS NOT AN ARRANGEMENT either, and it reseeds
/// `panel_min_seen` for the same reason the seg does. Recovering from Hidden expands both panels, so
/// without the reseed the very act of finding your way back created a `(false, false)` memory for
/// the open folder — a folder the user had never arranged would then reopen expanded for ever,
/// pinned against a Hidden or Minimised launch preference by a rescue they only performed once.
pub(crate) fn apply_panels_restore(app: &MainWindow, panel_min_seen: &Cell<(bool, bool, i32)>) {
    if support::recovery_opens_develop(app.get_raw_open()) {
        app.set_raw_open(true);
        app.set_raw_min(false);
    }
    app.set_info_open(true);
    app.set_info_min(false);
    reseed_panel_min_seen(app, panel_min_seen);
}

/// 5) settle → show EXIF (once per settled shot). The parse runs OFF-THREAD (E): request it + read from
///    the cache, so a slow SD/network volume never hitches the tick. The panel rebuilds when the parsed rows
///    arrive and again when the off-thread WB Kelvin lands. Also includes the info-panel EXPAND rebuild trigger.
///
/// v0.8.93 (ruling 5): the EXIF pipeline gates on the panel being MOUNTED AND EXPANDED, not on
/// `info-open`. The minimized "i" stub shows no metadata, so parsing/retrying behind it is work nobody
/// can see. DEFERRED, never cancelled — while collapsed no request is sent, so no result lands, so the
/// bounded empty-parse retry budget (`EXIF_RETRY_CAP`) cannot be consumed while the panel is away:
/// `exif_retry`'s attempts + `next_at` survive untouched and the loop resumes on the mount edge.
/// v0.8.94 (audit C12): what is actually unit-tested is the DECISION —
/// `exif_should_request_now(mounted=false, …) == false` for every combination of the other three
/// inputs, plus `exif_retry` being mutated only by a landed result. The "no result can land" half is
/// the request predicate's consequence, not a separate proof.
///
/// v0.8.95 (v0.8.94-audit V4): "collapsed" now includes IMMERSIVE, which hard-unmounts the expanded
/// panel (its mount gate carries `(!root.immersive || root.chrome-fading)`). Ruling 5's own rationale
/// covers it — nothing is on screen — so immersive entry defers exactly like minimizing, and the
/// immersive-EXIT remount runs the same mount edge (rebuild + cache-miss blank) as an expand.
///
/// v0.8.94 (audit C5/C6/C7): the mount edge also BLANKS a panel whose shot has no parsed rows, so
/// expanding after navigating behind the stub reads as loading rather than as the last-mounted
/// shot's EXIF under the current filename. Ordinary expanded navigation is untouched (see the edge
/// block and the build block for the two halves of that split). v0.8.95 (V14): the blank itself is
/// `blank_exif_panel`, shared with the folder-swap choke point in `apply_scan`.
///
/// The COLOUR CHIP is deliberately NOT gated. v0.8.98 (v0.8.97-audit C5): the old reason given here
/// was "it feeds the ALWAYS-VISIBLE RAW/JPG panel" — untrue since v0.8.97, whose Hidden cell takes
/// that panel off screen entirely (and it was already minimisable to the magnifier stub). The real
/// reason has nothing to do with visibility: the chip is a PURE MEMO over state already in hand —
/// (shot, output gamut, whether the off-thread `shot_gamut` probe has landed, unreadable) — so
/// recomputing it costs no I/O, sends no request, and spends nothing from the EXIF retry budget that
/// the gate above exists to protect. Gating it would buy nothing and cost correctness across every
/// mount edge: it belongs to the OTHER panel, it never needed the EXIF rows, and it must be right
/// the instant that panel comes back rather than one parse later. (Its old home inside the EXIF
/// build is why gating naively would have frozen it: "the chip must not contradict the render" —
/// the lens self-check recorded below.)
pub(crate) fn step_settle_exif(
    app: &MainWindow,
    c: usize,
    now: Instant,
    stopped: bool,
    gen_now: u64,
    shots: &[Shot],
    last_motion: &RefCell<Instant>,
    last_mounted: &Cell<bool>, // v0.8.95: the MOUNT edge (v0.8.93: expanded; before that: info-open)
    exif_built: &Cell<Option<(usize, bool, u32)>>,
    cs_built: &Cell<Option<crate::meta::ColorChipSignature>>, // v0.8.93/v0.8.96/v0.8.119: (shot, output gamut, source value, unreadable, settled RAW develop)
    exif_cache: &RefCell<HashMap<usize, Vec<(String, String)>>>,
    exif_requested: &RefCell<HashSet<usize>>,
    exif_retry: &RefCell<HashMap<usize, ExifRetry>>, // v0.8.89: empty-parse backoff/attempt state
    exif_req_tx: &Sender<(usize, u64, u8)>,
    roi_src: &RefCell<crate::roi::SourceDims>,
    dims_requested: &RefCell<HashSet<usize>>,
    dims_req_tx: &Sender<(usize, u64)>,
    wb_cache: &RefCell<HashMap<usize, Option<u32>>>,
    wb_requested: &RefCell<HashSet<usize>>,
    wb_req_tx: &Sender<(usize, u64, PathBuf, bool)>, // fix round 2 (CS-13): + "the view reads the RAW"
    exif_model: &slint::VecModel<ExifRow>,
    output_gamut: &AtomicU32,
    shot_gamut: &RefCell<crate::meta::ShotGamuts>,
    rot: &RotState, // v0.8.0: the delta the exif request carries
    file_gamuts: &crate::meta::FileGamuts,
) {
    // v0.8.93 (ruling 5): the expanded info panel COMING ON SCREEN re-triggers the EXIF rebuild for
    // the current shot, so its WB Kelvin is requested on demand (not while the panel is minimized or
    // hidden). Derived from STATE, NOT from entry points: the i key, the panel's − button, the stub
    // click, the Settings seg, the context menu and the macOS View-menu row all merely write those
    // fields, so this one edge covers every route that exists today and every route added later.
    // v0.8.95 (v0.8.94-audit V4): the predicate is the panel's real MOUNT gate — expanded AND not
    // immersive — so the immersive-EXIT REMOUNT (no field changes at all) is an edge like any other.
    // Glass trial, step 3 (REVIEW R1): in the Pills layout the right pill shows the details too (and the
    // bottom edge's right end is measured from them), and it stands for "minimised", so it counts as the
    // panel being up. `rpill-mounted` is false whenever the trial's Pills layout is not on screen, so
    // today's layouts refresh exactly as before.
    let mounted_now = (support::info_expanded(app.get_info_open(), app.get_info_min()) && !app.get_immersive())
        || app.get_rpill_mounted()
        || app.get_fs_line_shown(); // glass trial, brief 6: the fullscreen line shows the values while it is up
    if mounted_edge(mounted_now, last_mounted) {
        exif_built.set(None);
        // v0.8.94 (v0.8.93-audit C5/C6/C7): …and if this shot has NO parsed rows yet, blank the
        // panel on the same frame. Ruling 5 defers the parse while the panel is away, so browsing
        // behind the stub (or inside immersive) leaves `exif_cache` empty for every shot passed; the
        // build's `render` is then None and its two writers never run, which would leave the
        // PREVIOUSLY-MOUNTED shot's camera / lens / ISO / shutter / date on screen under the CURRENT
        // shot's filename (`info-name` is written per-nav, ungated) until the off-thread parse lands.
        // Blanking here renders the v0.8.89 honest-loading grid instead — the same empty panel the
        // retry path already shows.
        //
        // Deliberately scoped to the MOUNT EDGE ONLY (audit C6's skeptic verdict): the alternative
        // shape — teaching the build's `render` fallback to blank whenever the last-built signature
        // names a different shot — would ALSO fire on ordinary expanded A→B navigation, where
        // `exif_built` is always `Some((A, ..))`, silently reversing the deliberate flicker-free
        // stale-until-parsed window documented in the build block below. That is a design change,
        // not a bug fix. Here the panel was not on screen a frame ago, so there is no flicker to
        // protect — only a lie to avoid.
        if !exif_cache.borrow().contains_key(&c) {
            blank_exif_panel(app, exif_model);
        }
    }

    if stopped && now.duration_since(*last_motion.borrow()) >= Duration::from_millis(SETTLE_MS) {
        // Label the displayed source without UI-thread file I/O. A RAW develop is
        // known sRGB even when the optional fast tier never uploaded. Finished images
        // prefer the detail worker's FILE probe over a potentially output-baked fast mip.
        let out_gamut = output_gamut.load(Ordering::Relaxed);
        let raw_develop = app.get_detail_live()
            && app.get_raw_mode()
            && shots.get(c).map(|s| s.has_raw).unwrap_or(false);
        let source = if raw_develop { Some(Gamut::Srgb) } else {
            file_gamuts.get_at(gen_now,c).or_else(||shot_gamut.borrow().get(&c).copied())
        };
        let unreadable=source.is_none() && (app.get_cur_failed() || app.get_cur_unsupported());
        // Include the VALUE, not only known/unknown: an authoritative late probe can
        // replace a managed proxy's answer while both are already known.
        let cs_sig = (c, out_gamut, source, unreadable, raw_develop);
        if cs_built.get() != Some(cs_sig) {
            // Language packs (round 2): `chip_english` is the chip as English writes it, for the
            // trace line below, which stays English while the chip itself may draw a translated
            // "Custom".
            let chip_english = if let Some(src) = source {
                let dst = Gamut::from_i32(out_gamut as i32);
                let converting = src != dst;
                app.set_cs_converting(converting);
                // v0.8.177: `display_name` on the SOURCE, not `label`. A file whose profile matches
                // no modeled gamut is now rendered through that profile, and the chip must say what
                // it IS — "ProPhoto RGB → sRGB" — never a modeled name it is not. Identical to
                // `label()` for every modeled gamut, so no ordinary photograph's chip changes. `dst`
                // stays on `label`: a destination is always a settings gamut.
                let src_name = src.display_name();
                // Language packs (round 2): the drawn names. Colour-space names stay as they are;
                // only the custom output's generic "Custom" is translated (`gamut_name_shown`,
                // byte-identical to `src_name` / `dst.label()` in English). The arrow joins two
                // names and has no words of its own, so the chip is not a message.
                let (src_shown, dst_shown) = (support::gamut_name_shown(src), support::gamut_name_shown(dst));
                // Glass trial (brief 4, T1): the left pill names only the photo's own space: the very name
                // the chip starts with, so the two can never disagree.
                app.set_cs_source(src_shown.as_str().into());
                app.set_cs_chip(if converting {
                    slint::format!("{} → {}", src_shown, dst_shown)
                } else {
                    src_shown.as_str().into()
                });
                app.set_cs_note(
                    if converting {
                        tr_format!(
                            "Converting {source} → {output} for display (your chosen output gamut). Make sure it matches your monitor's mode.",
                            source = src_shown,
                            output = dst_shown
                        )
                    } else {
                        tr_format!("{source} — shown directly (matches your output gamut).", source = src_shown)
                    }
                    .into(),
                );
                if converting { format!("{} → {}", src_name, dst.label()) } else { src_name }
            } else if unreadable {
                // v0.8.96: the same honest blank chip, but a note that does not promise a reading
                // that can never arrive. The placeholder card on the stage already says WHY the file
                // failed (corrupt / not downloaded / no HEVC codec / unsupported format), so this
                // states only what the chip itself cannot know.
                app.set_cs_converting(false);
                app.set_cs_chip("—".into());
                app.set_cs_source("—".into());
                app.set_cs_note(i18n::tr("Colour space unavailable for this photo.").into());
                "—".to_string()
            } else {
                // The honest blank (V3): no claim about a shot whose colour space nobody has read yet.
                app.set_cs_converting(false);
                app.set_cs_chip("—".into());
                app.set_cs_source("—".into());
                app.set_cs_note(i18n::tr("Reading this photo's colour space…").into());
                "—".to_string()
            };
            cs_built.set(Some(cs_sig));
            static TRACE_VIEW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *TRACE_VIEW.get_or_init(||std::env::var_os("FALCON_TRACE_VIEW_STATE").is_some()) {
                log_event(&format!("colour-chip: gen={gen_now} shot={c} raw={} detail={} source={source:?} label={}",
                    app.get_raw_mode(),app.get_detail_live(),chip_english));
            }
        }
        // prefetch the source dimensions for the shot we LANDED on (off-thread) so the first zoom
        // doesn't block — but only when settled, NOT per-frame during a scrub. NOT info-panel work
        // (it feeds zoom), so it stays ungated.
        //
        // v0.8.121 (Round-B fix F3b = audit A3/A13): …and it is no longer gated on Adaptive Hi-Res
        // either. This is ONE cheap off-thread header read per shot, deduped by `dims_requested`,
        // and it feeds `step_zoom_pct` — not the ROI tile path the setting governs. With the gate on,
        // an Adaptive-Hi-Res-OFF session (the supported "load the whole image up to the limit"
        // configuration, with its own res-limit sub-card) never populated `roi_src` at all, so after
        // O33 tightened `valid` the focus badge read "—" on every wheel-zoomed shot and "Focus 1:1"
        // could never engage — the marquee focus-check affordance, dead for a whole configuration.
        if !roi_src.borrow().contains_key(&c) && dims_requested.borrow_mut().insert(c) {
            let _ = dims_req_tx.send((c, gen_now));
        }
        // ── everything below is EXIF-PANEL work: MOUNTED only (ruling 5) ─────────────────────────
        if !mounted_now {
            return;
        }
        // request the EXIF parse for this shot (the worker fills exif_cache). v0.8.89: an empty parse
        // (mid-copy / 0-byte / locked file) is NOT cached — drain_exif clears the latch + schedules a
        // spaced retry, so this gate re-fires once the backoff elapses (bounded by EXIF_RETRY_CAP; after
        // the cap the empty is cached honestly and `cached` blocks re-firing). First request: no retry
        // record → backoff_ready is true → fires immediately, exactly as before. v0.8.93: not reached
        // while the panel is away, so a deferral consumes no attempt (the retry record is untouched,
        // and a backoff that elapsed meanwhile just means the first mounted settle re-requests at once).
        let cached = exif_cache.borrow().contains_key(&c);
        let in_flight = exif_requested.borrow().contains(&c);
        let backoff_ready = exif_retry.borrow().get(&c).is_none_or(|r| now >= r.next_at);
        // v0.8.94 (audit C12): `mounted_now` rides INSIDE the predicate as well as in the early
        // return above — belt-and-braces, so the "an unmounted panel spends no retry budget"
        // guarantee is a property of the decision, not of one `return`'s position (and is
        // unit-testable as such — see `collapsed_panel_emits_no_exif_request`).
        if exif_should_request_now(mounted_now, cached, in_flight, backoff_ready) {
            exif_requested.borrow_mut().insert(c);
            // v0.8.0: the manual delta rides the request (the worker composes it with the base it
            // reads itself + the auto flag — workers stay stateless w.r.t. the delta map). The
            // oriented-dims row depends on it, so the exif cache key stays (idx) — a 1b manual
            // rotate must clear this shot's exif_cache entry to re-request (noted for 1b).
            let _ = exif_req_tx.send((c, gen_now, rot.delta_of(c)));
        }
        let wb_k = wb_cache.borrow().get(&c).copied().flatten();
        // White-balance Kelvin (off-thread from the RAW). Request once per shot while MOUNTED.
        // Fix round 2 (`CS-13`): the request says whether the view reads the RAW (RAW mode, or no
        // finished picture), so the worker never opens an online-only RAW that only Preview shows
        // the JPEG of (`support::wb_read_refused`).
        if wb_k.is_none() {
            if let Some(shot) = shots.get(c) {
                if shot.has_raw && wb_requested.borrow_mut().insert(c) {
                    if let Some(p) = shot.raw.clone() {
                        let raw_viewed = app.get_raw_mode() || !shot.has_jpg;
                        let _ = wb_req_tx.send((c, gen_now, p, raw_viewed));
                    }
                }
            }
        }
        // Build the panel once per (shot, wb-known, output-gamut) signature, from the cached parsed rows.
        // The output gamut stays part of the key: the expanded grid's "Color space" reading sits beside
        // the chip, so a gamut change must re-render the panel too — no reliance on every gamut-change
        // site remembering to invalidate.
        let sig = (c, wb_k.is_some(), out_gamut);
        if exif_built.get() != Some(sig) {
            // v0.8.89: render the cached rows if present; else — ONLY when this shot has already returned
            // an empty parse and is being RETRIED (a mid-copy / locked import) — render an EMPTY panel for
            // THIS shot (blank grid + default colour chip = the honest "loading" state) instead of leaving
            // the PREVIOUS shot's EXIF on screen. Not cached (stays retryable); the bounded retry fills it
            // in when the import finishes (drain sets exif_built=None on the successful/given-up landing →
            // this rebuilds). A merely-in-flight shot (normal async parse) still renders nothing here, so
            // ordinary navigation keeps its flicker-free stale-until-parsed window unchanged.
            let render = exif_cache
                .borrow()
                .get(&c)
                .cloned()
                .or_else(|| exif_retry.borrow().contains_key(&c).then(Vec::new));
            if let Some(pairs) = render {
                // Folded-view grid: pick the essentials by label (empty when absent).
                // Language packs (round 2, PLAN §4): "label" here is the row's English KEY from
                // falcon-decode, never the drawn text, so every pick holds in any language. The
                // values are the camera's and are not translated; only the words Falcon adds around
                // them ("ISO", "AWB", the Kelvin unit) are messages.
                {
                    let pick = |label: &str| -> slint::SharedString {
                        pairs.iter().find(|(k, _)| k == label).map(|(_, v)| v.as_str()).unwrap_or("").into()
                    };
                    let iso = pairs
                        .iter()
                        .find(|(k, _)| k == "ISO")
                        .map(|(_, v)| tr_format!("ISO {iso}", iso = v))
                        .unwrap_or_default();
                    // WB cell = mode (EXIF) + computed Kelvin: auto → "AWB 5650K", else the temp alone.
                    // ("Auto" is the camera's VALUE as the exif crate writes it, never translated.)
                    let wb_mode = pairs.iter().find(|(k, _)| k == "White balance").map(|(_, v)| v.as_str());
                    let wb = match (wb_mode, wb_k) {
                        (Some("Auto"), Some(k)) => tr_format!("AWB {kelvin}K", kelvin = k),
                        (_, Some(k)) => tr_format!("{kelvin}K", kelvin = k),
                        (Some(m), None) => m.to_string(),
                        (None, None) => String::new(),
                    };
                    // Folded camera cell: model alone (short); fall back to full make+model if no Model.
                    let model = { let m = pick("Model"); if m.is_empty() { pick("Camera") } else { m } };
                    // (v0.8.93: the colour chip moved OUT of this block — it belongs to the RAW/JPG
                    // panel, which stays visible while the info panel is minimized or off. See the
                    // `cs_built` gate at the top of the settle branch.)
                    app.set_exif_brief(ExifBrief {
                        camera: model,
                        // Folded cells round long phone decimals for display (f/1.7799999 →
                        // f/1.78); the expanded rows keep the original values untouched.
                        shutter: falcon_decode::brief_shutter(&pick("Shutter")).into(),
                        iso: iso.into(),
                        lens: pick("Lens"),
                        focal: falcon_decode::brief_round(&pick("Focal length")).into(),
                        wb: wb.into(),
                        ev: pick("Exposure bias"),
                        aperture: falcon_decode::brief_round(&pick("Aperture")).into(),
                        datetime: pick("Date"),
                        colorspace: pick("Color space"),
                        artist: pick("Artist"),
                        files: pick("Files"),
                        // Glass trial, step 3: the Full list's pixel size, for the Pills layout's panel.
                        dims: pick("Dimensions"),
                    });
                }
                // Language packs (round 2, PLAN §4): the expanded rows are assembled on their English
                // KEYS — the "Model" filter and the "Color temp" insertion after "White balance" read
                // the key — and only then published with their drawn labels
                // (`support::exif_row_shown`), so no lookup ever meets translated text.
                let mut keyed: Vec<(String, String)> = pairs
                    .into_iter()
                    .filter(|(k, _)| k != "Model") // folded-grid-only; expanded shows full "Camera"
                    .collect();
                // Expanded list: add a "Color temp" row right after White balance when known.
                if let Some(k) = wb_k {
                    let ct = ("Color temp".to_string(), tr_format!("{kelvin} K", kelvin = k));
                    match keyed.iter().position(|(key, _)| key == "White balance") {
                        Some(i) => keyed.insert(i + 1, ct),
                        None => keyed.push(ct),
                    }
                }
                let rows: Vec<ExifRow> = keyed.iter().map(|(k, v)| support::exif_row_shown(k, v)).collect();
                crate::late_frames::count!("list_rebuilds"); // the recorder for late pictures: a whole list made again, and its rows
                crate::late_frames::count!("list_rows", rows.len());
                exif_model.set_vec(rows);
                exif_built.set(Some(sig));
            }
        }
    }
}

/// v0.8.159 (B2, OWNER RULING Q19, first sentence) — **ENTERING COMPARE MINIMISES THE INFO PANEL.**
///
/// "entering A/B compare MINIMIZES the exif panel by default" — its NORMAL minimise-to-stub
/// grammar, not a hide: L25 governs, the "i" stub stays on screen, and one click brings the panel
/// back INSIDE compare, which is what "by default" means. (Its sibling, the develop panel, is
/// HIDDEN in compare by ruling Q16 — a different word, deliberately, and a different mechanism: a
/// mode term in the mount gate rather than a written field.)
///
/// ON THE COMPARE **EDGE**, not on the state, and in ONE place: `compare` is written by the c key,
/// the title-bar button, the Selection menu's two send-to-half rows, the drag-to-compare drop, the
/// folder swap's forced exit and the < 2-shot refusal. A per-call-site write would have been six
/// chances to miss one (L27); an edge memo covers every route that exists and every route added
/// later.
///
/// SYMMETRY, and its honest limit: leaving compare restores the panel only if THIS function is
/// what minimised it (`by_us`) and it is still minimised — so a photographer who never had the
/// panel open does not get one on the way out. The one case it gets wrong is a manual expand AND a
/// manual re-minimise inside compare, which then expands on exit; that is two deliberate toggles
/// deep and costs one click, and the alternative is tracking every writer of `info-min`.
/// v0.8.160 (R2/U2, the 08-06 audit's second RED) — **AND THE WRITES ARE INVISIBLE TO THE FOLDER
/// RECORDER.**
///
/// `record_panel_min_toggle` is a BLIND tick observer: any `(info-min, raw-min, info-view)` that
/// differs from `panel_min_seen` is banked as "what the user arranged for this folder". Both writes
/// below are the app's, not the user's, so both reseed — the same rule the two Settings segs
/// (panels, and v1.0.0-rc item 33's info view), the recovery and the two folder-open choke points
/// have followed since v0.8.98. Without it, one
/// compare session permanently overrode whichever folder was open (the C1/C6/C7/C11 class).
///
/// THE RESEED IS INSIDE THE TWO WRITE BRANCHES, NOT AT THE TOP. An unconditional top-of-step reseed
/// would also swallow a genuine same-frame `raw-min` / `info-view` toggle — the user's own
/// arrangement, made on the tick a compare edge happens to land on, silently discarded.
pub(crate) fn step_compare_info_panel(
    app: &MainWindow,
    last: &Cell<bool>,
    by_us: &Cell<bool>,
    panel_min_seen: &Cell<(bool, bool, i32)>,
) {
    let now = app.get_compare();
    if now == last.get() {
        return;
    }
    last.set(now);
    if now {
        by_us.set(!app.get_info_min());
        if !app.get_info_min() {
            app.set_info_min(true);
            reseed_panel_min_seen(app, panel_min_seen);
        }
    } else if by_us.get() {
        by_us.set(false);
        if app.get_info_min() {
            app.set_info_min(false);
            reseed_panel_min_seen(app, panel_min_seen);
        }
    }
}

/// v0.8.160 (R2/U2, the second arm) — **A FORCED COMPARE EXIT AT A FOLDER SWAP RESTORES NOTHING.**
///
/// `apply_scan`'s order is capture → reseed-for-the-incoming-folder → `set_compare(false)`, and the
/// `by_us` latch belongs to the folder being LEFT. Carried across the swap it makes the next tick's
/// restore arm write `info-min = false` against folder B's freshly seeded pair: B's panel springs
/// open against B's OWN remembered layout, and the blind recorder banks the write as B's
/// arrangement. Clearing both cells at the swap is the whole fix — there is nothing to restore,
/// because the folder whose panel was minimised is gone.
pub(crate) fn clear_compare_info_latch(last: &Cell<bool>, by_us: &Cell<bool>) {
    by_us.set(false);
    // …and the edge memo with it: the swap's own `set_compare(false)` is then not an EDGE this step
    // has to answer for at all, so a folder that opens with compare already false reads as quiet.
    last.set(false);
}

/// v0.8.159 (B2, OWNER RULING Q19) — **THE FLOATING EXIF PANELS' PER-TICK WORK, ALL OF IT.**
///
/// Three jobs, in order, and nothing else:
///
///  1. **RE-TARGET the unpinned panels, ON SETTLE.** "releasing the pin makes it follow the current
///     image" — so an unpinned panel's index IS `current`, refreshed here rather than at each of the
///     dozen places `current` can move. Pinned panels are untouched (their index is re-resolved from
///     their carried files at the folder/rescan chokepoint, which is the only place it can change).
///     v0.8.160 (P2/U4): the refresh waits for the docked panel's own settle term, because a
///     re-target costs a parse request AND a whole-model republish, and a held arrow key was paying
///     both per index passed.
///
///  2. **REQUEST the parses.** A floating panel is a mounted, visible EXIF surface, so it asks for
///     its shot's parse through the SAME `exif_should_request_now` predicate, the same
///     `exif_requested` latch and the same bounded `exif_retry` backoff the docked panel uses —
///     one parser, one cache, one retry budget. A panel pinned to a photograph the user has since
///     browsed away from is exactly why this exists: nothing else would ever ask for that shot.
///
///  3. **REPUBLISH when something moved.** Through the caller's ONE builder (`rebuild`), which the
///     open / close / pin / drag callbacks also call — so there is a single place that turns the
///     Rust list into the Slint model and it cannot drift. The signature is (index, pinned, row
///     count) per panel plus the count: it catches a landed parse, a re-target, a pin flip and a
///     rotate (which clears the shot's cache entry), and deliberately NOT x/y — a drag publishes
///     itself synchronously so the panel does not flash back for a frame.
///
/// Costs nothing when no panel is open: the first line returns.
pub(crate) fn step_float_exif(
    c: usize,
    now: Instant,
    gen_now: u64,
    shots: &[Shot],
    // Which folder each photo of the list is in: an unpinned panel takes its photo's, with its files.
    folders: &crate::identity::ListFolders,
    entries: &RefCell<Vec<support::FloatExifEntry>>,
    exif_cache: &RefCell<HashMap<usize, Vec<(String, String)>>>,
    exif_requested: &RefCell<HashSet<usize>>,
    exif_retry: &RefCell<HashMap<usize, ExifRetry>>,
    exif_req_tx: &Sender<(usize, u64, u8)>,
    rot: &RotState,
    built: &RefCell<Vec<(usize, bool, usize)>>,
    // v0.8.160 (P2/U4): the caller's `stopped && now - last_motion >= SETTLE_MS` — the SAME term
    // `step_settle_exif` gates the docked panel's parse and build on. See job (1).
    settled: bool,
    rebuild: &dyn Fn(),
) {
    if entries.borrow().is_empty() {
        if !built.borrow().is_empty() {
            built.borrow_mut().clear();
        }
        return;
    }
    // (1) the unpinned panels follow the current image — **ON SETTLE** (v0.8.160, P2/U4).
    //
    // THE MINIMAL CORRECT FORM, and it is the WHOLE re-target rather than a per-frame header:
    // gating the re-target gates its two consequences at once, because both are consequences of the
    // index moving. Ungated, one unpinned panel + a held arrow key cost, per index passed, (a) one
    // parse request on the SINGLE exif worker — each paying `shots.lock()` + a full `Vec<Shot>`
    // clone on the pool's own mutex plus a bounded 4 MB read, with the DOCKED panel's own settle
    // request queueing behind the backlog — and (b) a signature change, i.e. `rebuild()`, which is
    // another full `Vec<Shot>` clone plus a whole-model `set_vec` ON THE UI THREAD.
    //
    // A per-frame HEADER was the alternative the finding allowed, and it is refused: the panel's
    // name comes from the shots snapshot inside the one builder, so "just the header" is the same
    // lock and the same rebuild. Holding the whole panel until settle also keeps it INTERNALLY
    // HONEST — a name and its rows always describe one photograph, which a header-only follow would
    // break for the length of every browse.
    //
    // PINNED PANELS ARE NOT GATED, here or below: their index never follows `current`, and job (2)
    // runs for them every tick because their one-shot parse is for a photograph the reader has
    // already browsed away from — it must not wait for a settle that may never come.
    if settled {
        let mut v = entries.borrow_mut();
        for e in v.iter_mut() {
            if !e.pinned && e.idx != c {
                e.idx = c;
                if let (Some(s), Some(folder)) = (shots.get(c), folders.at(c)) {
                    e.key = support::shot_basenames(s);
                    e.folder = folder;
                }
            }
        }
    }
    // (2) + (3) in one pass over the (at most four) panels.
    let mut sig: Vec<(usize, bool, usize)> = Vec::with_capacity(FLOAT_EXIF_SIG_CAP);
    for e in entries.borrow().iter() {
        let idx = e.idx;
        let cached = exif_cache.borrow().get(&idx).map(|p| p.len());
        if cached.is_none() {
            let in_flight = exif_requested.borrow().contains(&idx);
            let backoff_ready = exif_retry.borrow().get(&idx).is_none_or(|r| now >= r.next_at);
            if exif_should_request_now(true, false, in_flight, backoff_ready) {
                exif_requested.borrow_mut().insert(idx);
                let _ = exif_req_tx.send((idx, gen_now, rot.delta_of(idx)));
            }
        }
        // ── v0.8.187 (Y3): THE ROW-COUNT TERM IS A PROXY, AND THIS IS THE INVARIANT IT RESTS ON ──
        // `cached` is `pairs.len()` — a COUNT standing for the CONTENT of the row list — so this
        // signature is only a correct staleness gate while "the rows for `idx` changed" implies
        // "their COUNT changed". Two properties make that true today, and a future edit that breaks
        // EITHER makes this gate wrong (a floating panel would keep rendering the previous parse's
        // rows under the right filename, with nothing on screen to notice):
        //   1. WRITERS NULL FIRST. Every route that can change a shot's rows REMOVES the map entry
        //      before a new one lands. The census, enumerated rather than sampled (v0.8.187 X7):
        //      `on_retry_detail`; `rot_invalidate` (a manual rotate re-parses the oriented dims);
        //      the AUTO-ORIENT toggle, which clears the map WHOLESALE because the flip re-orients
        //      every shot; the APPLY-ROTATIONS drain, which removes per written shot once the new
        //      orientation is on disk; and the folder swap (the cloud sweep does NOT touch this
        //      map — five writers, censused v0.8.187 verify). So a change always
        //      transits
        //      `None` => `usize::MAX` here, which no real row count can collide with, and the
        //      signature moves even when the two parses happen to have the same number of rows.
        //   2. THE WRITE IS OFF-TICK. The parse lands in the exif worker's drain, i.e. between
        //      ticks, so this step can never observe the remove and the re-insert within one
        //      comparison and miss the transit.
        // An IN-PLACE mutation of a cached `Vec<(String, String)>` — no remove, no re-insert —
        // would satisfy neither, and is the specific edit that must not be made without replacing
        // this term with a content fold (the `sel_rated_sig` FNV-1a pattern, one file over).
        sig.push((idx, e.pinned, cached.unwrap_or(usize::MAX)));
    }
    if *built.borrow() != sig {
        *built.borrow_mut() = sig;
        rebuild();
    }
}

/// Four panels is the cap; the signature vector never needs more.
const FLOAT_EXIF_SIG_CAP: usize = support::FLOAT_EXIF_MAX;

/// v1.0.0-rc (queue item 31, sheet 2.5a) — **THE A/B ROW'S ONE WRITE AND ITS ONE LINE.**
///
/// `apply_info_view_seg`'s shape one card over, minus the halves this row does not have (there is
/// no live surface to re-apply to and no per-folder recorder to reseed): the cell index is parsed
/// through [`support::HoverAppears::from_index`], which REFUSES an out-of-range value — so a seg
/// index that lands nowhere writes NOTHING, not the property and not the line — and the property
/// this writes is the one `build_settings` persists straight off, so the file, the control and the
/// step all read one value.
///
/// The line is one per click, which is user-paced and therefore free; it exists because a hover
/// defect is otherwise LOG-SILENT (the 09-01 mac hover-flash: "Log signature: NONE — and that
/// silence is the diagnosis").
pub(crate) fn apply_hover_appears(app: &MainWindow, cell: i32) {
    let Some(a) = support::HoverAppears::from_index(cell) else {
        return; // out of range — never a silent partial write
    };
    app.set_hover_preview_instant(a == support::HoverAppears::Instant);
    log_event(match a {
        support::HoverAppears::Rest => "hover-preview: appears after a rest",
        support::HoverAppears::Instant => "hover-preview: appears at once",
    });
}

#[cfg(test)]
#[path = "photo_details_tests.rs"]
mod tests;
