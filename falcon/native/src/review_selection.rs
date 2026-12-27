//! One-folder Review filters, transient selection and row publication.
//! wire installs the gestures and chips. frame publishes the captured list between
//! the resume and hover steps, including the scroll held through a same-folder landing.
//!
//! THE PANEL'S ROWS ARE A WINDOW (`review_rows.rs`, the one writer this producer shares with the Library's
//! `roll_review.rs`): the list (the photos of the open tab, in the folder's order) is kept in the frame's memory
//! ([`SelCache`]) and only the rows near the panel's view are in the model. What reads "the whole list" reads the
//! memory, never the model: the opening recentre, a landing's held scroll, the pin's follow, the demand-loading of
//! the tiles in view and the jump list's entries.
//!
//! Readable by others: `State` shares `filter_mode`, `sel_gen`, `select_set` and `select_gen`.
//! Window setup and memory trimming reach `rows.model` and `rows.key`. The panel-scroll detector
//! reaches `rows.scroll`. Folder opening calls `State::leave_empty_filter`,
//! `restore_scan_selection`, `discard_stale_scan_restore`, `refresh_scan_filters` and
//! `merge_landing_scroll`.
//! Transfers read `Shared::displayed_order`. The timer uses the landing scroll returned by `frame`.
//! `SelCache::list` and `SelCache::lay` give the panel's list and where its rows stand to the steps the frame
//! runs around the publication (`sel_hold_start`, `sel_hold_finish`, `review_pin::step_follow`).
use crate::folder_grid::{failed_thumbs_in, feed_visible_thumb, lookup_thumb, make_film_item, thumb_needs_bake};
use crate::review_rows::{SEL_GRID_PAD_TOP, SEL_ROW_PITCH};

use crate::*;
use review_rows::{Kept, Lay, Rows, Source};
use window_state::View;

thread_local! {
    /// The close reminder's "Open Review" opened the panel on its Rotated filter: at its next placement the panel stands
    /// at the listed photo nearest the photo on stage ([`review_toward_current`]).
    static TOWARD_CURRENT: Cell<bool> = const { Cell::new(false) };
}

/// The close reminder's "Open Review" opened the photo view's panel on its Rotated filter: at its next placement it
/// stands at the listed photo nearest the photo on stage, in the panel's order (the owner, 24 November 2026: "maybe
/// scroll to the closest photo"), through the panel's one scroll channel.
pub(crate) fn review_toward_current() {
    TOWARD_CURRENT.with(|t| t.set(true));
}

type TileFeedKey = (u64, i32, u64, u64, u64, u64);
type RestoreStash = Option<(String, support::SelectionCapture)>;

#[derive(Default)]
pub(crate) struct State {
    // Reviewed, Picks, Rejects, Rated, Rotated and Selected.
    pub filter_mode: Rc<Cell<i32>>,
    // Bumped on any rating/flag/reject change or folder swap so the tick rebuilds the
    // Selection-panel list + the filmstrip badges only when the selection actually changes.
    pub sel_gen: Rc<Cell<u64>>,
    // ── v0.8.129 (W1-1, spec R-A): THE TRANSIENT MULTI-SELECT WORKING SET ──────────────────
    // Disjoint from flag/reject and NOT a mark bit (see support::SelectSet for why the bit design
    // was invalid). Its API is the only writer, so no cull path can touch it by construction.
    pub select_set: Rc<RefCell<support::SelectSet>>,
    pub(crate) selection: Rc<one_selection::Selection>,
    // Its OWN invalidation counter, widening the three tile-surface rebuild keys and the Review
    // panel's count sweep. NEVER `sel_gen`: that one ARMS THE PERSISTENCE FLUSH (a measured 5-10 ms
    // O(shots) rebuild+compare per bump on a 6-12k folder), so a Ctrl+click sweep would hitch and
    // every selection change would dirty a JSON that cannot represent a selection anyway.
    pub select_gen: Rc<Cell<u64>>,
    sel_pre5_mode: Rc<Cell<i32>>,
    sel_restore_stash: Rc<RefCell<RestoreStash>>,
    // Delete round, R3: what a same-folder landing keeps of the grid's and the Review panel's scroll.
    // `apply_scan` replaces it at every landing, and the tick takes it beside the steps that own them.
    landing_scroll: Rc<Cell<Option<photo_open::KeptScroll>>>,
    pub rows: RowState,
    local: Local,
}

/// Model and memos also read or updated by the window setup and timer.
pub(crate) struct RowState {
    // The Review panel's real rows: the rows of the list near the panel's view (`review_rows.rs`), written while the
    // panel is open.
    pub model: Rc<slint::VecModel<SelTileRow>>,
    // v0.8.123 (I1f): (sel_gen, packed filter, thumb-arrival gen, FOLDER gen).
    // v0.8.129 (W1-1): + `select_gen`, so a Ctrl+click rebuilds the mode-5 grid.
    // v0.8.187 (Y1): + the fast tier's arrival generation.
    pub key: Rc<Cell<TileFeedKey>>,
    pub scroll: Cell<Option<support::PanelMemo>>,
}

impl Default for RowState {
    fn default() -> Self {
        Self {
            model: Rc::new(slint::VecModel::default()),
            key: Rc::new(Cell::new((u64::MAX, i32::MAX, u64::MAX, u64::MAX, u64::MAX, u64::MAX))),
            scroll: Cell::new(None),
        }
    }
}

/// What only the Review frame remembers.
struct Local {
    // (#20) gate the O(len) count sweep. v0.8.129 (H9): `select_gen` MUST be here too ? the sweep
    // publishes count_selected AND buckets the digit histogram over mode 5, so without it every
    // count on the panel would lag a Ctrl+click until some unrelated edit bumped `sel_gen`.
    counts: Cell<(u64, u64, u64, u64)>,
    // v0.8.130 (W2-1): the adapting output column's key (see the note in `Feed`).
    output: Cell<(u64, u64, u64, i32, i32, i32, i32)>,
    rated: Cell<(i32, u64)>,
    log: Cell<(i32, i32, usize, usize, usize, i32, u64)>,
    view: Cell<(bool, u64)>,
    cache: RefCell<SelCache>,
    pin: review_pin::Shown,
}

impl Default for Local {
    fn default() -> Self {
        Self {
            counts: Cell::new((u64::MAX, u64::MAX, u64::MAX, u64::MAX)),
            output: Cell::new((u64::MAX, u64::MAX, u64::MAX, i32::MIN, i32::MIN, i32::MIN, i32::MIN)),
            rated: Cell::new((0, 0)),
            log: Cell::new((i32::MIN, i32::MIN, usize::MAX, usize::MAX, usize::MAX, i32::MIN, u64::MAX)),
            view: Cell::new((false, u64::MAX)),
            cache: RefCell::default(), // 2026-10-29 (owner, testing rc.2)
            pin: review_pin::Shown::default(), // A5: what the tick remembers of the Review panel's pin
        }
    }
}

// ── v0.8.129 (W1-5, addendum A-4 / spec R-E): THE ONE EXIT-FALLBACK HELPER ──────────────
//
// The selection can empty through SIX routes: the Selected chip's nested ×, the Esc arm, an
// empty-space click on the grid dock, a click past the ends of the filmstrip, toggling the last
// member off, and a rescan whose by-name remap finds nothing left (a delete of the whole
// selection, or a folder swap). Ledger L27: an edge-keyed fix must enumerate EVERY edge through
// ONE helper, so every one of those routes goes through State::leave_empty_filter.
//
// It does exactly two things. (1) If the view is standing on the hidden "Selected" category, it
// leaves — IN THE SAME EVENT, so there is never a frame with filter_mode == 5 and the chip that
// reaches it unmounted (L25: a dismissal must leave a visible way back, and mode 5's only door
// is a chip gated on count > 0). It goes back to the category the user came FROM, through
// `on_set_filter` — the shared body every other invoker uses, never the property directly (the
// filter lives in a Rust Cell AND a Slint property, and only that callback writes both).
// (2) If a USER cleared three or more photos, it stashes their names and offers [Restore].
// A folder swap and the remap pruning are NOT user clears and are deliberately silent — the
// owner's ruling was about the toast appearing too often, and a swap is the commonest event
// there is.
// v0.8.131 (J3, ledger L27): the STASH + [Restore] offer, as its own helper — because the
// empty-the-selection routes are no longer the only ones that lose photographs. A REPLACING
// route (Ctrl+A, Select new / edited) discards the whole previous selection just as
// thoroughly, and the N2 principle covers replace-as-clear: three or more photographs going
// away without a way back is the thing the pill exists for, whichever gesture did it.
impl State {
    /// Leaving Selected goes through the same callback as a chip click, within this event.
    pub(crate) fn leave_empty_filter(&self, a: &MainWindow) {
        let fm = &self.filter_mode;
        let pre5 = &self.sel_pre5_mode;

        if let Some(target) = support::sel_exit_mode(fm.get(), pre5.get()) {
            a.invoke_set_filter(target);
            log_event(&format!("selection: emptied — category fell back to {target}"));
        }
    }

    pub(crate) fn restore_scan_selection(
        &self,
        carry: Option<support::SelectionCapture>,
        shots: Arc<Vec<Shot>>,
        index: Arc<identity::ShotIndex>,
        same_folder: bool,
        library: bool,
    ) -> (bool, usize) {
        let mut set = self.select_set.borrow_mut();
        let sel_had = !set.is_empty();
        if !same_folder && !library { self.selection.clear(); }
        set.land(self.selection.clone(), self.select_gen.clone(), shots, index);
        if let Some(capture) = carry {
            let photos = set.remap_capture(capture);
            set.restore_selection(photos);
        }
        let sel_kept = set.len();
        self.select_gen.set(self.select_gen.get().wrapping_add(1));
        if !same_folder {
            self.sel_pre5_mode.set(0); // the remembered category is per-folder state, like the filters
        }
        (sel_had, sel_kept)
    }

    pub(crate) fn clear_working_selection(&self) -> Option<(usize, support::SelectionCapture)> {
        if self.selection.photos.borrow().is_empty() { return None; }
        let mut set = self.select_set.borrow_mut();
        let capture = set.capture();
        let n = set.clear();
        self.select_gen.set(self.select_gen.get().wrapping_add(1));
        Some((n, capture))
    }

    pub(crate) fn restore_working_selection(&self, capture: support::SelectionCapture) -> usize {
        let mut set = self.select_set.borrow_mut();
        let photos = if library_open::library_installed() { capture.photos } else { set.remap_capture(capture) };
        if photos.is_empty() { return 0; }
        set.restore_selection(photos)
    }

    pub(crate) fn sync_photo_selection(&self, app: &MainWindow) {
        if app.get_library_mounted() { return; }
        let emptied = {
            let set = self.select_set.borrow();
            set.sync();
            self.filter_mode.get() == 5 && set.is_empty()
        };
        if emptied { self.leave_empty_filter(app); }
    }

    pub(crate) fn discard_stale_scan_restore(&self, dir: &Path) -> bool {
        // v0.8.131 (F-P4): the swap retirement.
        let stale = self.sel_restore_stash
            .borrow()
            .as_ref()
            .is_some_and(|(d, _)| !support::restore_offer_live(d, &dir.display().to_string()));
        if stale {
            *self.sel_restore_stash.borrow_mut() = None;
        }
        stale
    }

    pub(crate) fn refresh_scan_filters(&self, aw: &slint::Weak<MainWindow>, scan_same_folder: bool) {
        let sel_gen = &self.sel_gen;
        sel_gen.set(sel_gen.get().wrapping_add(1)); // rebuild Selection panel + badges
        // v0.8.123 (I1a) — THE OWNER'S BUG, at its root: the Selection panel's TWO filters are
        // per-folder state and this chokepoint was resetting neither. Everything else about the
        // panel is re-seeded here — ratings, marks, the moved-out entries, the tile plan, the
        // thumb caches — but a digit chosen in folder A stayed lit, and its mode with it, so
        // every folder opened afterwards was silently filtered to (say) "shots rated exactly 2"
        // and read as EMPTY. Nothing on screen contradicted it: the pill and chip counts are
        // whole-folder totals, so they kept showing numbers while the grid showed nothing.
        //
        // Reset at the SWAP, not at the panel's door: the filter is a property of the folder you
        // are culling, and the panel may already be open across the swap (the common case — the
        // owner's). The `fm` Cell and the two Slint properties move together because the tile
        // predicate reads the mode from the Cell (`review_selection::step_selection`'s `filter_mode`) and the
        // digit from the property; splitting them is the structural hazard the investigation
        // called out. Both reminder invokers already force `sel-rating-filter = -1` on their own
        // route, so this adds no second opinion — it covers the route nobody was covering.
        //
        // v0.8.124 (R1) — AND ONLY ON A SWAP. `apply_scan` is not only the folder-open path: the
        // same-folder landing (id == 0) re-enters it for every post-op rescan — delete, move-rejects,
        // undo-move, recover, and every sort pick — so the unconditional reset threw the user's
        // live filter away mid-cull, on every op. The gate is the SAME discriminator the panel
        // min-state restore twenty lines above uses, recomputed here because that one is scoped
        // to its own block; `last_scanned_dir.record` runs BELOW, so this still reads the
        // PREVIOUS scan. Deliberate consequence, stated: a same-folder RE-OPEN through the
        // picker or a drag-drop now keeps the filter too — it lands as the same id-0 same-folder
        // rescan (R3: scanned off-thread since 1 November, `photo_open::settle_reopen`) and it is
        // indistinguishable from a post-op rescan here, which is exactly the panel_min
        // precedent's ruling applied to the two filters.
        //
        // The decision is logged, not just taken: it is the only observable proof from a boot
        // log that the wiring survives (see `support::reset_folder_filters_on_scan`, whose rig
        // row pins BOTH directions of the gate through the same `Rc` clone chain used here).
        if let Some(a) = aw.upgrade() {
            let reset = support::reset_folder_filters_on_scan(
                &a,
                &self.filter_mode,
                scan_same_folder, // v0.8.132 (J16 (f)): the arm's one answer
            );
            log_event(if reset {
                "sel-filters: reset (new folder)"
            } else {
                "sel-filters: kept (same-folder rescan)"
            });
        }
    }

    pub(crate) fn merge_landing_scroll(&self, kept_scroll: Option<photo_open::KeptScroll>) {
        let landing_scroll = &self.landing_scroll;
        landing_scroll.set(photo_open::KeptScroll::after(landing_scroll.take(), kept_scroll));
    }
}

impl Shared {
    fn offer_restore(&self, a: &MainWindow, n_lost: usize, keys: support::SelectionCapture) {
        let stash = &self.review_selection.sel_restore_stash;
        let scanned_sor = &self.folder_opening.memory.last_scanned_dir;
        let tcu = &self.notices.toast_counts_unread;
        let tleft = &self.notices.toast_left;

        if keys.is_empty() {
            return;
        }
        // Tagged with the folder the PHOTOGRAPHS came from (the scan domain), so the offer can
        // be retired the moment it stops being about what is on screen.
        roll_view::choice::drop_restore(); // the pill is this offer's now, not the roll's
        *stash.borrow_mut() = Some((scanned_sor.borrow().dir().to_string(), keys));
        // The transient channel (never logged): a selection change is not an event, it is a
        // gesture. This pill uses the long linger (10 seconds). It
        // offers the same kind of thing as delete Recover (get back what you just lost), and
        // the owner ruled the two lingers should match.
        show_transient_toast(a, tcu, tleft, &support::selection_cleared_toast(n_lost), 10_000);
        a.set_toast_restore(true);
    }

    fn selection_emptied(&self, a: &MainWindow, keys: Option<(usize, support::SelectionCapture)>) {
        let offer = |n_lost, keys| self.offer_restore(a, n_lost, keys);

        self.review_selection.leave_empty_filter(a);
        if let Some((n_lost, capture)) = keys.filter(|(n, _)| support::selection_clear_offers_restore(*n, true)) {
            offer(n_lost, capture);
        }
    }

    // ── v0.8.129 (W1-2 / W1-5): THE SELECTION GESTURES, AND EVERY WAY OUT OF THEM ────────────
    //
    // Four callbacks over one set. Each re-checks the dormancy predicate the Slint classifier
    // (`sel-gesture-kind`) already applied: the UI decides whether a click LOOKS like a gesture,
    // this side decides whether the app may act. L21/L26 — an enablement mirror is a courtesy to
    // the user, never a substitute for the handler's own guard.
    //
    // `Shared::displayed_order` answers the one question a RANGE and a select-all need: what is on
    // screen, in the order it is on screen. From a Review-panel tile that is the panel's filtered
    // feed (through `support::displayed_order`, which IS the tile feed's predicate); from the
    // filmstrip, the grid dock or the stage it is the whole folder, because those surfaces show
    // the whole folder and a filter with no surface must not narrow a gesture invisibly.
    pub(crate) fn displayed_order(&self, a: &MainWindow, panel: bool) -> Vec<usize> {
        let ss = &self.review_selection.select_set;
        let rev = &self.photos.review;
        let rot_o = &self.photos.rot;
        let fm = &self.review_selection.filter_mode;
        let len_o = &self.photos.len;

        let len = len_o.load(Ordering::Relaxed);
        if !panel {
            return (0..len).collect();
        }
        let rv = rev.ratings();
        let mv = rev.marks();
        let sel = ss.borrow();
        support::displayed_order(
            len,
            fm.get(),
            a.get_sel_rating_filter().clamp(-1, 5),
            &rv,
            &mv,
            &|i| rot_o.delta_of(i) != 0,
            &|i| sel.contains(i),
        )
    }
}

pub(crate) fn wire_filter(app: &MainWindow, state: &Rc<State>) {
    let selection = state.clone();
    let awz = app.as_weak();
    app.on_set_filter(move |i| {
        let fm_s = &selection.filter_mode;
        let sg_s = &selection.sel_gen;
        let pre5_s = &selection.sel_pre5_mode;
        let photo_gate = &awz;

        if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
        // v0.8.129 (W1-4/A-4): remember where the user came FROM when the hidden "Selected"
        // category is entered — that is where the exit fallback returns the view when the
        // selection empties. Recorded on the ENTRY EDGE only, so bouncing between mode 5 and
        // itself (a re-click of the chip) cannot overwrite the memory with 5.
        if i == 5 && fm_s.get() != 5 {
            pre5_s.set(fm_s.get());
        }
        fm_s.set(i);
        sg_s.set(sg_s.get().wrapping_add(1));
        if let Some(a) = awz.upgrade() {
            // v0.8.121 (Round-B fix F14 = audit Y6, L21/L27): the reconciliation lives in the
            // SHARED body, not inline on one invoker. Y59 guarded the digit chip ("0 while
            // Rated → drop to Reviewed first"), which left the OTHER ordering wide open: click
            // the 0 chip on Reviewed, then click the ★ Rated pill, and `filter-mode` is 3
            // (`r >= 1`) while `sel-rating-filter` is 0 (`r == 0`) — an empty set for every shot
            // in every folder, with a lit gold pill and a lit blue chip both claiming a filter.
            // Mode 3 is the only mode the 0 digit contradicts (unrated picks / unrated rejects
            // are coherent intents), so the guard stays exactly that narrow. Here it is total:
            // every route into mode 3 passes through this callback.
            //
            // v0.8.123 (I1g, RULED — comment only, no behaviour change). Y59 and F14 guard the
            // same unsatisfiable pair from opposite directions and therefore sacrifice opposite
            // halves of it, which reads as an inconsistency until the rule behind it is stated:
            // THE NEWEST CLICK WINS. Click the 0 chip while Rated is lit and the chip is what
            // the user just asked for, so the chip keeps its value and the MODE yields to
            // Reviewed (Y59, at the chip's own TouchArea). Click the Rated pill while the 0 chip
            // is lit and the pill is the newest intent, so the mode keeps 3 and the DIGIT yields
            // to -1 (F14, here). Same rule, applied at whichever end the click arrived from —
            // the alternative (a fixed winner) would mean one of the two clicks silently does
            // nothing, which is worse than either yield. The twin note is at the chip site in
            // main_window.slint.
            let reconciled = support::reconcile_rating_filter(i, a.get_sel_rating_filter());
            if reconciled != a.get_sel_rating_filter() {
                a.set_sel_rating_filter(reconciled);
            }
            a.set_filter_mode(i);
        }
    });
}

/// All photo-view clears share this handler. The window supplies the filter fallback and Restore offer.
pub(crate) fn wire_clear(
    app: &MainWindow, state: Rc<State>, emptied: impl Fn(&MainWindow, (usize, support::SelectionCapture)) + 'static,
) {
    let awz = app.as_weak();
    app.on_clear_selection(move || {
        let Some(a) = awz.upgrade() else { return };
        if a.get_opening_photo() { return; }
        // In Compare only the visible Review panel's Selected × requests a clear.
        // The menus, shortcuts and empty-space clicks keep their own Compare guards.
        if a.get_immersive() || (a.get_compare() && (!a.get_review_mounted() || a.get_modal_open())) {
            return;
        }
        if let Some(cleared) = state.clear_working_selection() {
            emptied(&a, cleared);
        }
    });
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    wire_filter(app, &shared.review_selection);
    {
        let shared = shared.clone();
        let awz = app.as_weak();
        app.on_sel_gesture(move |idx: i32, kind: i32, from_panel: bool| {
            let ss = &shared.review_selection.select_set;
            let sgen = &shared.review_selection.select_gen;
            let order_of = |a, panel| shared.displayed_order(a, panel);
            let len_g = &shared.photos.len;
            let cur_g = &shared.photos.current; // v0.8.135 (W12): the START-END range's origin
            let photo_gate = &awz;

            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz.upgrade() else { return };
            if a.get_compare() || a.get_immersive() || a.get_modal_open() {
                return; // addendum A-2: fully dormant there — stated on BOTH sides of the seam
            }
            let len = len_g.load(Ordering::Relaxed);
            if idx < 0 || idx as usize >= len {
                return; // a VOID strip slot (press-idx -1), or an index from a model the tick rebuilt
            }
            let idx = idx as usize;
            let order = if kind == 0 { Vec::new() } else { order_of(&a, from_panel) };
            let before = ss.borrow().len();
            // The names are captured ONLY when this operation could empty the set: the toggle of a
            // LONE member, or a replacing range whose span turns out to be empty. An additive range
            // can never empty it and a toggle with more than one member cannot either, so the
            // ordinary Ctrl+click sweep pays nothing at all for the recovery machinery.
            let replaced = (kind == 1).then(|| ss.borrow().capture());
            // v0.8.135 (W12, owner ruling): the START-END origin. A Shift+click with no anchor ranges
            // from the photograph on the stage — the convention the owner reported as broken, and the
            // reason it looked broken is that the only thing that had ever SET an anchor was a
            // Ctrl+click. `current` is the authority (the same cell the cull writers use), passed as
            // an Option so `range_span`'s displayed-set degradations stay in one place.
            let cur_now = Some(*cur_g.borrow()).filter(|&c| c < len);
            {
                let mut set = ss.borrow_mut();
                match kind {
                    0 => {
                        set.toggle(idx);
                    }
                    1 => {
                        set.set_range(&order, cur_now, idx);
                    }
                    2 => {
                        set.add_range(&order, cur_now, idx);
                    }
                    _ => return,
                }
            }
            sgen.set(sgen.get().wrapping_add(1));
            if before > 0 && ss.borrow().is_empty() {
                shared.selection_emptied(&a, replaced.map(|capture| (capture.len(), capture)));
            }
        });
    }
    {
        let shared = shared.clone();
        let awz = app.as_weak();
        app.on_select_all_displayed(move || {
            let ss = &shared.review_selection.select_set;
            let sgen = &shared.review_selection.select_gen;
            let order_of = |a, panel| shared.displayed_order(a, panel);
            let offer_sa = |n_lost, keys| {
                let Some(a) = awz.upgrade() else { return };
                shared.offer_restore(&a, n_lost, keys);
            };
            let photo_gate = &awz;

            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz.upgrade() else { return };
            if a.get_compare() || a.get_immersive() || a.get_modal_open() {
                return;
            }
            // [VD] With the Review panel OPEN its filtered feed IS the displayed set, so Ctrl+A
            // there means "everything this panel is showing". With it closed the strip and the dock
            // show the whole folder, and the panel's filters have no surface to be read from.
            let panel = a.get_sel_open() && !a.get_immersive();
            let order = order_of(&a, panel);
            if order.is_empty() {
                return; // nothing displayed: a no-op, not an empty selection
            }
            // v0.8.131 (J3): what this REPLACE discards. Captured before the write, keyed on file
            // basenames like every other carry, and offered back only when it costs three or more.
            let (lost, keys) = {
                let set = ss.borrow();
                let keys = set.capture();
                let kept = order.iter().filter(|&&i| set.contains(i)).count();
                (keys.len().saturating_sub(kept), keys)
            };
            let n = ss.borrow_mut().select_all(&order);
            sgen.set(sgen.get().wrapping_add(1));
            if support::selection_clear_offers_restore(lost, true) {
                offer_sa(lost, keys);
            }
            log_event(&format!("selection: select-all took {n} displayed photo(s), replacing {lost}"));
        });
    }
    {
        let shared = shared.clone();
        wire_clear(app, shared.review_selection.clone(), move |a, cleared| shared.selection_emptied(a, Some(cleared)));
    }
    {
        let shared = shared.clone();
        let awz = app.as_weak();
        app.on_restore_selection(move || {
            let stash = &shared.review_selection.sel_restore_stash;
            let scanned_r = &shared.folder_opening.memory.last_scanned_dir; // v0.8.131 (F-P4): the liveness reads the SCAN domain
            let tcu = shared.notices.toast_counts_unread.clone();
            let tleft = shared.notices.toast_left.clone();
            let roll_rs = shared.library.roll.clone(); // stage 5, choosing: the pill may be the roll's offer
            let photo_gate = &awz;

            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz.upgrade() else { return };
            if roll_view::choice::restore_pill(&a, &roll_rs) { return; }
            // v0.8.131 (F-P4 rule 3): the four siblings' A-2 guard, which this handler never had.
            if a.get_compare() || a.get_immersive() {
                return;
            }
            // …and the pill's own dismissal, performed HERE so the sentences below survive it
            // (the F-P1 class: a dismissal in the same event kills the toast the action raises).
            a.invoke_dismiss_toast();
            // The stash is CONSUMED. A Restore is a one-shot recovery: leaving it armed would let a
            // second tap overwrite a selection the user has since rebuilt by hand (L17 — a
            // control's label is a contract, and "Restore" promises exactly one restoration).
            // v0.8.131: the FIRST tap already replaces a rebuilt selection, which the old comment
            // here did not say — `restore_keys` clears before it matches. That is the ruled
            // behaviour; what it must never do is replace one with NOTHING (below).
            let Some((stash_dir, keys)) = stash.borrow_mut().take() else { return };
            if keys.is_empty() {
                return;
            }
            // The same liveness the pill's retirement uses: an offer about another folder is not
            // an offer, and taking it would restore folder A's selection into folder B.
            if !support::restore_offer_live(&stash_dir, scanned_r.borrow().dir()) {
                a.set_toast_restore(false);
                show_transient_toast(&a, &tcu, &tleft, i18n::tr("That selection belonged to another folder"), 5_000);
                log_event("selection: restore refused — the stash names a folder that is no longer open");
                return;
            }
            // DRY RUN FIRST. `restore_keys` clears the live set before it matches, so a restore
            // that lands nothing would otherwise WIPE a selection the user rebuilt by hand and
            // then report "restored (0 of 9)" — a refusal dressed as a success, with the working
            // set destroyed. Count against the live shots BEFORE touching anything.
            let total = keys.len();
            let applied = shared.review_selection.restore_working_selection(keys);
            if applied == 0 {
                a.set_toast_restore(false);
                show_transient_toast(&a, &tcu, &tleft, i18n::tr("Those photos are no longer in this folder"), 5_000);
                log_event(&format!("selection: restore landed nothing of {total} photo(s) — set untouched"));
                return;
            }
            // Say what actually came back: a restore whose photos have left the folder must not
            // read as a success (the honesty grammar — an invisible action states its own count).
            show_transient_toast(
                &a,
                &tcu,
                &tleft,
                &support::selection_restored_toast(applied, total),
                5_000,
            );
            log_event(&format!("selection: restore re-applied {applied}/{total} photo(s)"));
        });
    }
    {
        let shared = shared.clone();
        let awz = app.as_weak();
        // v0.8.130 (W2-4): SELECT NEW / EDITED. Classification is stored-vs-LIVE destination stat
        // and nothing else (A-8/H9): never against a source file, which is why the row and the
        // tester doc both say "by size/date" rather than "edited".
        app.on_select_new_edited(move || {
            let ss = &shared.review_selection.select_set;
            let sgen = &shared.review_selection.select_gen;
            let folders_ne = &shared.photos.folders;
            let shots_ne = &shared.photos.shots;
            let offer_ne = |n_lost, keys| { // v0.8.131 (J3)
                let Some(a) = awz.upgrade() else { return };
                shared.offer_restore(&a, n_lost, keys);
            };
            let tcu = shared.notices.toast_counts_unread.clone();
            let tleft = shared.notices.toast_left.clone();
            let photo_gate = &awz;

            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz.upgrade() else { return };
            if a.get_compare() || a.get_immersive() {
                return; // A-2
            }
            let Some(man) = folders_ne.row().export_manifest.borrow().clone() else {
                show_transient_toast(&a, &tcu, &tleft, i18n::tr("Falcon didn't export this folder — nothing to compare against"), 6_500);
                return;
            };
            let snap = shots_ne.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let mut idxs: Vec<usize> = Vec::new();
            let (mut n_new, mut n_ed) = (0usize, 0usize);
            for (i, s) in snap.iter().enumerate() {
                match support::export_verdict(&man, &support::shot_dest_names(s)) {
                    support::ExportVerdict::New => {
                        idxs.push(i);
                        n_new += 1;
                    }
                    support::ExportVerdict::Edited => {
                        idxs.push(i);
                        n_ed += 1;
                    }
                    support::ExportVerdict::Unchanged => {}
                }
            }
            if idxs.is_empty() {
                // Do NOT clear whatever the user already had — an answer of "none" is not a clear.
                show_transient_toast(&a, &tcu, &tleft, &support::select_new_edited_toast(0, 0), 6_500);
                log_event("select-new-edited: nothing new or edited in this folder");
                return;
            }
            // v0.8.131 (J3): this route REPLACES too, so it offers the same way back. Captured
            // before the write; the toast the route raises below supersedes the recovery card, so
            // the pill rides THIS sentence rather than a second one (show_transient_toast clears
            // `toast_restore`, hence the order: offer, then speak).
            let (lost, keys) = {
                let set = ss.borrow();
                let keys = set.capture();
                let kept = idxs.iter().filter(|&&i| set.contains(i)).count();
                (keys.len().saturating_sub(kept), keys)
            };
            ss.borrow_mut().select_all(&idxs);
            sgen.set(sgen.get().wrapping_add(1));
            show_transient_toast(&a, &tcu, &tleft, &support::select_new_edited_toast(n_new, n_ed), 6_500);
            if support::selection_clear_offers_restore(lost, true) {
                offer_ne(lost, keys);
                a.set_toast_text(support::select_new_edited_toast(n_new, n_ed).into());
            }
            log_event(&format!("select-new-edited: {n_new} new + {n_ed} edited selected ({} manifest entries)", man.len()));
        });
    }
}

pub(crate) fn frame(frame: &Frame, view: View) -> Option<photo_open::KeptScroll> {
    let app = frame.app;
    let shared = frame.shared;
    let selection = &shared.review_selection;
    let landing_scroll_t = &selection.landing_scroll;
    let pin_shown = &selection.local.pin;
    let folders_t = &shared.photos.folders;

    // R3: a landing's scroll, taken here because `step_selection` is about to make again the list it reads. The
    // grid's half runs before `step_folder_grid` in the window timer.
    let kept_scroll = landing_scroll_t.take();
    frame_on(app, &view, Feed::from_window(shared, PlanAt::Open(folders_t)), kept_scroll.as_ref(), || shared.arm_cull_reveal(app), pin_shown);
    kept_scroll
}

/// WHERE A PUBLICATION FINDS THE OPEN FOLDER'S NUMBER-CHIP PLAN (`FolderRow::tile_plan`, a cell of the folder's row,
/// written when a list lands). The window's cell is borrowed for ONE step that writes tiles and no longer:
/// `step_selection` whole, as before the rows became a window, and the one `place_window` that follows a scroll asked
/// for after it (`frame_on`). The steps between them (a landing's hold, the pin's) run with the cell free.
#[derive(Clone, Copy)]
enum PlanAt<'a> {
    /// The window's: the open folder's row is asked, and its plan borrowed, at each step that needs it.
    Open(&'a folder_table::FolderTable),
    /// A rig's own plan.
    #[cfg_attr(not(test), expect(dead_code, reason = "read only by the tests"))]
    Given(&'a falcon_decode::TileNumberPlan),
}

impl PlanAt<'_> {
    fn with<R>(self, step: impl FnOnce(&falcon_decode::TileNumberPlan) -> R) -> R {
        match self {
            PlanAt::Open(folders) => step(&folders.row().tile_plan.borrow()),
            PlanAt::Given(plan) => step(plan),
        }
    }
}

/// The Review panel's frame work in the timer's order, on one feed (the window's stores in the app, a rig's in a
/// test).
fn frame_on(app: &MainWindow, view: &View, feed: Feed, kept_scroll: Option<&photo_open::KeptScroll>, arm_cull_reveal: impl FnOnce(), pin_shown: &review_pin::Shown) {
    let View { current: c, generation: gen_now, .. } = *view;
    let Feed { last_sel_view, sel_cache, sel_vp_prog, filter_mode, .. } = feed;
    // R3: the held landing reads the list the scroll belongs to, before `step_selection` makes it again.
    let sel_hold = kept_scroll.and_then(|kept| sel_hold_start(app, kept, gen_now, last_sel_view, sel_cache.borrow().list()));
    // A5: a pinned step or landing moved the photo: the panel brings its tile into view, below.
    let pin_moved = review_pin::take_moved(c);
    review_pin::before_tiles(app, pin_moved, gen_now, last_sel_view);
    feed.plan.with(|plan| step_selection(app, view, feed, plan));
    let asked = app.get_sel_scroll_seq();
    if let Some(hold) = sel_hold {
        let memo = sel_cache.borrow();
        sel_hold_finish(app, hold, memo.list(), memo.lay(), sel_vp_prog);
    }
    // A5: the pin's two things a person sees outside the panel's header: the stepped-to tile kept
    // in view, and the full-screen line's text and its showing itself (before `step_immersive_reveal`).
    review_pin::step_follow(app, c, pin_moved, sel_cache.borrow().lay(), sel_vp_prog);
    // A scroll asked for after the tiles were placed (the held landing's, the pin's follow): the window of real rows
    // follows it in this same tick, so no frame shows the new place with the rows of the old one.
    if app.get_sel_scroll_seq() != asked {
        feed.plan.with(|plan| place_window(app, view, feed, plan, Kept::Leave, None));
    }
    review_pin::step_line_with_reveal(app, c, filter_mode.get(), arm_cull_reveal, pin_shown);
}

/// WHAT `step_selection` REMEMBERS BETWEEN PASSES: the panel's list (the photos of the open tab, in the folder's
/// order) and where its rows stand; the window of real rows as it is in the model, with each real tile's inputs
/// (the owner, testing rc.2, 29 October 2026: "lighter row updates": only the rows whose inputs changed are
/// rewritten); and the jump list's sampled rows with the row count they were sampled for ("re-sample after bigger
/// changes") and their tiles as given to the window.
#[derive(Default)]
pub(crate) struct SelCache {
    order: Vec<usize>,
    lay: Lay,
    rows: Rows<TileSig>,
    /// The last scroll request the window was placed for (`sel-scroll-seq`).
    seq: i32,
    /// The rebuild key less the picture generations: (sel_gen, filter, folder generation, select_gen).
    content: Option<(u64, i32, u64, u64)>,
    jump: Option<JumpBasis>,
    /// The jump list's entries as the window has them: the model, the rows they are of and each tile's inputs.
    jump_model: Option<Rc<slint::VecModel<SelTileRow>>>,
    jump_shown: Vec<usize>,
    jump_sigs: Vec<[Option<TileSig>; 2]>,
    /// The owner's 3B (24 November 2026: "3B only for multiple folders"): whether the live list holds photos of several
    /// folders, decided once per list (the list's ids, `identity::live_ids`, by identity) and never per tile.
    owners: Option<(Arc<identity::ShotIndex>, bool)>,
}

impl SelCache {
    /// The panel's list: the photos of the open tab as places in the open folder, in the folder's order.
    pub(crate) fn list(&self) -> &[usize] {
        &self.order
    }
    /// Where the list's rows stand.
    pub(crate) fn lay(&self) -> &Lay {
        &self.lay
    }
    /// How many tile inputs (each holding its picture) the memory keeps.
    #[cfg(test)]
    pub(crate) fn pictures(&self) -> usize {
        self.rows.tiles().count() + self.jump_sigs.iter().flatten().flatten().count()
    }
    /// How many rows that stayed in the window were written again, in all (the rows that count).
    #[cfg(test)]
    pub(crate) fn writes(&self) -> usize {
        self.rows.writes
    }
    /// The jump list's model, made and handed to the window once.
    fn jump_model(&mut self, app: &MainWindow) -> Rc<slint::VecModel<SelTileRow>> {
        self.jump_model.get_or_insert_with(|| {
            let model = Rc::new(slint::VecModel::default());
            app.set_review_jump_tiles(slint::ModelRc::from(model.clone()));
            model
        }).clone()
    }
}

/// One photo's inputs to its Review tile: the photo, the folder's generation, and what can change while the panel
/// holds the same photos. The name, number, badge and kind come from the folder's scan, which a new folder
/// generation replaces: another folder can hold the same photo numbers in the same order, so the generation is in
/// the signature and every real tile is written again then (the row
/// `the_review_rows_are_rewritten_only_where_a_tile_changed_and_match_a_full_rebuild`, "another folder").
#[derive(Clone)]
struct TileSig {
    idx: usize,
    generation: u64,
    // A thumbnail is compared by its pixel buffer, so a new one is a change. A preview frame standing
    // in (a GPU texture) never compares equal in Slint 1.17, so such a row is rewritten every pass:
    // right, only not lighter.
    thumb: slint::Image,
    valid: bool,
    rating: i32,
    mk: u8,
    rot: u8,
    failed: bool,
    selected: bool,
    cloud: bool,
    current: bool,
    /// The photo's own folder, only while the list holds photos of several folders (the owner's 3B: the tile writes
    /// its name after the number, `FilmItem.folder`); `None` over a list of one folder. In the comparison, so a tile
    /// already written is written again when the list and its answer change.
    folder: Option<identity::FolderIx>,
}

impl PartialEq for TileSig {
    fn eq(&self, o: &Self) -> bool {
        // Slint never counts two empty images as equal (`ImageInner`'s `PartialEq` has no arm for
        // two `None`s), and while a big folder loads most tiles have no picture yet: here an empty
        // picture equals another empty one, or every such row would count as changed every pass.
        let empty = |i: &slint::Image| i.size().width == 0;
        (self.thumb == o.thumb || (empty(&self.thumb) && empty(&o.thumb)))
            && (self.idx, self.generation, self.valid, self.rating, self.mk, self.rot, self.failed, self.selected, self.cloud, self.current, self.folder)
                == (o.idx, o.generation, o.valid, o.rating, o.mk, o.rot, o.failed, o.selected, o.cloud, o.current, o.folder)
    }
}

/// The jump list's rows, and the row count, tier, filter and folder they were sampled for.
struct JumpBasis {
    picks: Vec<usize>,
    basis_rows: usize,
    n: usize,
    ident: Option<(i32, u64)>,
}

#[derive(Clone, Copy)]
struct Feed<'a> {
    plan: PlanAt<'a>, // v0.8.85: the folder-aware number-chip plan → make_film_item
    ratings: &'a dyn crate::review_store::Values<i32>,
    marks: &'a dyn crate::review_store::Values<u8>,
    filter_mode: &'a Cell<i32>,
    sel_gen: &'a Cell<u64>,
    // v0.8.129 (W1-1/W1-4): the transient selection + its own generation. `select_gen` widens BOTH
    // gated passes below — the count sweep (which publishes count_selected AND buckets the digit
    // histogram over mode 5) and the tile rebuild — or the panel would lag a Ctrl+click by however
    // long it takes some unrelated edit to bump `sel_gen`.
    select: &'a RefCell<support::SelectSet>,
    select_gen: &'a Cell<u64>,
    cache: &'a RefCell<FastCache>,
    // v0.8.187 (Y1): the fast tier's monotonic ARRIVAL generation (the `thumb_gen` twin). The
    // tile feed serves a cached FAST frame as its stopgap, so a landing changes what this surface
    // should show; a length key could not see one once the cache was full. See `step_upload_drain`.
    fast_gen: &'a Cell<u64>,
    // v0.8.32 (§64): the film/thumbnail-tier subsystem — the Selection grid reads `film.thumbs` (fill/show),
    // `film.pending` (dedup), and `film.failed` (the (gen,idx) skip). Was three separate &-params
    // (thumb_cache, thumb_pending, thumb_failed). `thumb_gen`/`thumb_req` stay individual (out of Film).
    film: &'a Film,
    thumb_gen: &'a Cell<u64>,
    thumb_req: &'a Sender<support::ThumbReq>, // v0.8.0: (idx, gen, manual delta, explicit) — worker composes
    // v0.8.123 (I1f): the rebuild key carries `gen_now` (the FOLDER generation) as its fourth
    // slot. Every scan path bumps `sel_gen` today, so the folder was covered TRANSITIVELY — a
    // by-construction hole: one future scan route that forgets the bump would strand this grid on
    // the previous folder's tiles with no way to notice. The generation is the folder's own
    // identity, so keying on it makes the coverage structural rather than conventional.
    last_sel_key: &'a Cell<TileFeedKey>, // v0.8.187 (Y1): + the fast tier's arrival generation
    // ── v0.8.187 (W2, audit M2): THE CLOUD TERM. ────────────────────────────────────────────────
    // This block publishes `move_cloud_notice` — "N of these are not downloaded yet" — from
    // `cloud_tagged`, and the key had no term for it. `step_cloud_retry` SHRINKS that set with no
    // generation bump (a placeholder that finished hydrating is dropped from it), so the advisory
    // kept quoting a download count the folder no longer owed until an unrelated edit moved
    // `sel_gen`/`gen`/`select_gen`. The out-column key one block below took exactly this term in
    // v0.8.131 (F-P8) for exactly this reason and left this one behind; the fourth slot closes it.
    last_count_key: &'a Cell<(u64, u64, u64, u64)>,
    // v0.8.130 (W2-1): the adapting output column's own key. It CANNOT ride `last_count_key`: that
    // one has neither the rating-VALUE filter (a digit chip alone bumps neither review generation)
    // nor the live copy-content choice inside the confirm dialog. Seven slots, compared per tick,
    // walked only when one of them moves.
    last_out_key: &'a Cell<(u64, u64, u64, i32, i32, i32, i32)>,
    // v0.8.124 (R2): the I1e discriminator's CONTENT key. `last_sel_log` is the last line actually
    // written — (filt, ratingf, len, items, rows, n_rated, rated_sig) — so a rebuild that changed
    // nothing a reader would act on writes nothing. `sel_rated_sig` is (n_rated, a fold over the
    // rated payload), produced by the already-unfiltered count sweep below: ratings and marks can
    // only change on a route that bumps `sel_gen` (an edit) or `gen_now` (a swap), which is exactly
    // that sweep's gate, so the signature is fresh whenever the payload could have moved.
    sel_rated_sig: &'a Cell<(i32, u64)>,
    last_sel_log: &'a Cell<(i32, i32, usize, usize, usize, i32, u64)>,
    // v0.8.154 (A3, ruling Q11): (was-open, folder generation) — the open-edge / folder-swap
    // recenter tracker, `step_folder_grid`'s `last_grid_view` cell in the Review panel's shape.
    last_sel_view: &'a Cell<(bool, u64)>,
    // ── v0.8.178 (W4 tail 2): WHERE THIS STEP DECLARES A SCROLL IT WROTE ITSELF ──────────────────
    // The open-edge recenter below writes `sel-scroll-y` and bumps `sel-scroll-seq`, and the .slint
    // side's `changed scroll-seq` handler mirrors that value straight into `sel-vp-y` — which is the
    // property the tick's panel-scroll detector reads to stamp the INPUT clock. So the app read its
    // own recenter as a user scroll one tick later, and since the edge also fires on a GENERATION
    // change, opening a folder with the Review panel already open parked the new folder's runway
    // from ~200 ms after the swap to the full park window. Same expected-value memo as the folder
    // grid's `grid_vp_prog`. v1.0.0-rc (FIX 2026-09-07, round X1 / F5): the lifetime is no longer
    // "one tick" — the detector runs `support::panel_scroll_memo_step` over it, which keeps the memo
    // until the mirror ARRIVES (bounded at `PANEL_MEMO_MAX_TICKS`), because THIS panel's mirror is
    // written by the `.slint` `changed scroll-seq` handler rather than by this step.
    sel_vp_prog: &'a Cell<Option<support::PanelMemo>>,
    sel_model: &'a slint::VecModel<SelTileRow>,
    rot: &'a RotState, // v0.8.0: the delta each thumb request carries
    cloud_tagged: &'a RefCell<HashSet<usize>>, // v0.8.24 (D4): live cloud-placeholder set → the download advisory
    sel_cache: &'a RefCell<SelCache>, // the list, the window of real rows and the jump list's memory
    // Fix round 2 (`CS-27`): the copy confirm's download count reads the folder and ./Picks ONCE, as
    // listings (`support::CopyCountListing::read` in production), only while that confirm is open
    // and only when a cloud-tagged photo is among the targets. Tests hand in a made-up listing.
    copy_listing: &'a dyn Fn(&std::path::Path, &HashSet<std::ffi::OsString>) -> support::CopyCountListing,
    // The confirm dialog's state: the copy's words and warning lines and the move's cloud line, composed here, are told
    // to it (`confirm_dialog::State::tell_*`).
    confirm: &'a crate::confirm_dialog::State,
}

impl<'a> Feed<'a> {
    /// Borrow the live stores for one publication. Tests can supply separate marks and a counted listing.
    fn from_window(shared: &'a Shared, plan: PlanAt<'a>) -> Self {
        let photos = &shared.photos;
        let thumbnails = &shared.thumbnails;
        let selection = &shared.review_selection;
        let rows = &selection.rows;
        let local = &selection.local;
        Self {
            plan,
            ratings: &*photos.review,
            marks: &*photos.review,
            filter_mode: &selection.filter_mode,
            sel_gen: &selection.sel_gen,
            select: &selection.select_set,
            select_gen: &selection.select_gen,
            rot: &photos.rot,
            cloud_tagged: &photos.meta.cloud_tagged,
            cache: &thumbnails.fast.cache,
            fast_gen: &thumbnails.fast_gen, // v0.8.187 (Y1)
            film: &thumbnails.film, // v0.8.32 (§64): &Film
            thumb_gen: &thumbnails.thumb_gen,
            thumb_req: &thumbnails.request,
            last_sel_key: &rows.key,
            last_count_key: &local.counts,
            last_out_key: &local.output,
            sel_rated_sig: &local.rated,
            last_sel_log: &local.log,
            // v0.8.178 (W4 tail 2): where this step declares the scroll its open-edge recenter
            // wrote itself, so the panel-scroll detector at the head of the tick does not read it
            // as the user's.
            last_sel_view: &local.view,
            sel_vp_prog: &rows.scroll,
            sel_model: &rows.model,
            sel_cache: &local.cache, // the list, the window of real rows and the jump list's memory
            copy_listing: &support::CopyCountListing::read, // fix round 2 (CS-27): the copy count's two listings
            confirm: &shared.confirm_dialog,
        }
    }
}

/// 8b) Selection panel: update counts, the panel's list (made again only when its inputs change and the
/// panel is open) and the window of real rows for the panel's view. The notification step handles
/// finished operation results. `plan`: the open folder's number-chip plan, borrowed for this step (`PlanAt`).
fn step_selection(app: &MainWindow, view: &View, feed: Feed, plan: &falcon_decode::TileNumberPlan) {
    let View { current: c, len, generation: gen_now, shots } = *view;
    let Feed {
        ratings, marks, filter_mode, sel_gen,
        select, select_gen, fast_gen, film,
        thumb_gen, thumb_req, last_sel_key, last_count_key, last_out_key,
        sel_rated_sig, last_sel_log, last_sel_view, sel_vp_prog,
        rot, cloud_tagged, sel_cache, copy_listing, confirm, ..
    } = feed;

    // Whether the panel is open, and whether this pass made its list again: both are set where the list is made.
    let open;
    let dirty;
    // (Op-result draining + sel_busy reset moved to step_notifs — the unified events centre.
    //  The reload_req drain moved to the TOP of the tick, before the shots/gen snapshot — N5/N6/N7.)
    app.set_cur_idx(c as i32); // reactive tile highlight — cheap, every tick (changes on nav, not edits)
    // Glass trial, brief 6: the fullscreen line's CHECK mark — is the photo on stage in the selection?
    // One hash lookup per tick; Slint drops an unchanged write.
    app.set_cur_in_selection(select.borrow().contains(c));
    {
        // #20) the counts change ONLY on a cull edit (bumps `sel_gen`) or a folder swap (bumps `gen_now`),
        // so skip this O(len) sweep on idle ticks — it was recomputed 60×/s over the whole folder before.
        // v0.8.187 (W2, audit M2): + the live placeholder count. See the param note.
        //
        // AND THE DEEPER LIMITATION, RECORDED HERE RATHER THAN IMPLIED (the skeptic pair's kill of
        // "one term suffices"): `cloud_tagged` itself only ever SHRINKS, and only through the
        // failure-gated sweep in `step_cloud_retry` — a placeholder is dropped from the set when a
        // retry of a FAILED decode succeeds. A shot that is a placeholder at scan and is never
        // visited (so never fails, so never retried) therefore stays tagged for the folder's life,
        // and this advisory over-counts by it. That is the over-warn direction on a line that
        // already carries "see the log", and un-tagging without a decode needs a periodic re-stat
        // of the attribute — a costed design question, deliberately NOT this wave. The already-fixed
        // copy advisory (`copy_cloud_notice`, out-column block below) shares the same residual.
        let count_key = (sel_gen.get(), gen_now, select_gen.get(), cloud_tagged.borrow().len() as u64);
        if last_count_key.get() != count_key {
            last_count_key.set(count_key);
            let rv = ratings.read();
            let mv = marks.read();
            let sel = select.borrow(); // v0.8.129 (W1-4): mode 5 buckets over THIS
            let (mut n_reviewed, mut n_rated, mut n_picks, mut n_rejects) = (0i32, 0i32, 0i32, 0i32);
            // v0.8.123 (I1d, L15/L21 — PER-DIGIT HONESTY): the same gated O(len) pass buckets `r`
            // over the MODE-FILTERED set, so each 0..5 digit chip knows whether anything is behind
            // it. A chip with an empty bucket renders inert + muted instead of lighting up over a
            // grid that can only be empty. Bucketed through `support::sel_mode_ok` — the tile
            // feed's own mode arm — so the chip and the grid cannot disagree.
            //
            // The gate is right: this sweep is keyed on `(sel_gen, gen_now)`, and every route into a
            // mode change goes through `on_set_filter`, which bumps `sel_gen`. The rating-VALUE
            // filter is deliberately NOT in the bucket predicate (a histogram over its own filter
            // would report 0 for every digit but the lit one).
            let filt_h = filter_mode.get();
            let mut dchip = [0i32; 6];
            // v0.8.124 (R2): an order-dependent FNV-1a fold over the RATED payload the I1e
            // discriminator prints — (index, rating, marks) for every rated shot. It costs three
            // multiplies per rated shot inside a sweep that is already walking them, and it is what
            // lets the log line be deduped WITHOUT going silent across the state change most likely
            // to be under investigation: a r3→r4 edit, or a flag on an already-rated shot, leaves
            // filt / ratingf / len / items / rows all identical and moves only this number.
            let mut rated_sig = 0u64;
            // v0.8.124 (R3): the bucket the digit-0 chip's CLICK lands in while "★ Rated" is lit.
            // That click drops the mode to Reviewed FIRST (the Y59 route), so the view it builds is
            // (mode 0, rating 0) = reviewed-but-unrated — and `dchip[0]` under mode 3 is
            // structurally 0 for every folder (mode 3's arm is `r >= 1`), which is what made I1d's
            // enablement gate kill that route outright. Bucketed through the SAME shared arm, so
            // the chip's escape and the grid it builds still cannot disagree.
            let mut n_landing_zero = 0i32;
            for i in 0..len {
                let r = rv.get(i).copied().unwrap_or(0);
                let mk = mv.get(i).copied().unwrap_or(0);
                let rotated = rot.delta_of(i) != 0;
                let is_sel = sel.contains(i); // v0.8.129 (W1-4)
                if (0..=5).contains(&r) && support::sel_mode_ok(filt_h, r, mk, rotated, is_sel) {
                    dchip[r as usize] += 1;
                }
                if r == 0 && support::sel_mode_ok(0, r, mk, rotated, is_sel) {
                    n_landing_zero += 1;
                }
                if r >= 1 {
                    n_rated += 1;
                    for b in [i as u64, r as u64, u64::from(mk)] {
                        rated_sig = (rated_sig ^ b).wrapping_mul(0x0100_0000_01b3);
                    }
                }
                if mk & MARK_FLAG != 0 {
                    n_picks += 1;
                }
                if mk & MARK_REJECT != 0 {
                    n_rejects += 1;
                }
                if r >= 1 || mk & (MARK_FLAG | MARK_REJECT) != 0 {
                    n_reviewed += 1;
                }
            }
            sel_rated_sig.set((n_rated, rated_sig)); // v0.8.124 (R2): the discriminator's content key
            app.set_dchip_landing_zero(n_landing_zero); // v0.8.124 (R3): the Y59 click's landing view
            app.set_dchip_counts(slint::ModelRc::new(slint::VecModel::from(dchip.to_vec())));
            app.set_count_all(len as i32);
            app.set_count_reviewed(n_reviewed);
            app.set_count_rated(n_rated);
            app.set_count_picks(n_picks);
            app.set_count_rejects(n_rejects);
            // v0.8.129 (W1-1/W1-4): the selection's own tally, published beside its siblings from
            // the same gated sweep. It is `len()`, not a walk — but it belongs HERE because the
            // sweep is the one place the panel's counts are written, and because the digit histogram
            // above already had to re-run for the same reason (H9: the sweep is key-gated, so
            // `select_gen` had to enter the key or every count on this panel would lag a Ctrl+click).
            let n_selected = sel.len();
            app.set_count_selected(n_selected as i32);
            app.set_selected_chip_label(support::selected_chip_label(n_selected).into());
            // ── v0.8.133 (the visual wave, C.4 ii): THE ALWAYS-ON-SCREEN BULK ROW'S INPUTS ──────
            // The EXIF panel's cull row and both context menus' star rows read these four. They are
            // produced HERE rather than in `on_ctx_populate` for one reason: populate runs on a
            // right-click, and the EXIF row is on screen the whole time — a producer that only fires
            // when a menu opens would leave the always-visible surface quoting a selection that has
            // since changed. This sweep's key is (sel_gen, gen_now, select_gen), and every route that
            // can move any of the three inputs — a mark edit, a rating edit, a selection change, a
            // folder swap — bumps one of them, so the labels are fresh whenever they could be stale.
            //
            // DIRECTION, not just count (ledger L20): "Flag 4" on a set that is already entirely
            // flagged states the opposite of what the button does, and this row has no tile grid
            // beside it to read the group's state from. `bulk_mark_sets` is the same predicate the
            // keys and the menu rows apply, so the button, its label and the write are one fact.
            let bulk_idxs = support::bulk_targets(&sel);
            let (flag_sets, rej_sets) = (
                support::bulk_mark_sets(&bulk_idxs, &mv, MARK_FLAG),
                support::bulk_mark_sets(&bulk_idxs, &mv, MARK_REJECT),
            );
            app.set_bulk_flag_label(support::bulk_btn_label("Flag", "Unflag", n_selected, flag_sets).into());
            app.set_bulk_reject_label(support::bulk_btn_label("Reject", "Un-reject", n_selected, rej_sets).into());
            // The GROUP's on-state is the complement of "the press would set it".
            app.set_bulk_flag_on(!flag_sets);
            app.set_bulk_reject_on(!rej_sets);
            // -1 = a mixed spread ⇒ no star filled, which is what mixed honestly looks like.
            app.set_bulk_uniform_rating(support::uniform_rating(&bulk_idxs, &rv).unwrap_or(-1));
            // Glass trial, step 3 (the selection glow): the right pill's count, the same N as the labels.
            app.set_glass_count_label(crate::glass_trial::count_label(n_selected).into());
            drop(sel);
            app.set_count_rotated(rot.count_rotated() as i32); // v0.8.0: distinct in-folder rotated shots
            // RIDER (S2): picks that still carry an unapplied manual rotation — the Copy takes ORIGINAL
            // bytes, so a straightened shot would arrive un-straightened. Composed here with the other
            // tallies (a rotate bumps sel_gen, so this stays current) → the Copy-selected confirm dialog
            // shows it; empty ⇒ the line is hidden.
            // v0.8.134 (R4): the old tail said "Mirrors on_copy_picks' own post-copy toast count",
            // which nothing here does. `on_copy_picks` has no rotation count in its post-copy
            // toast at all - its sentence is the export tuple's (copied / already there /
            // divergences / attention / failed). The rotation warning it DOES raise is a separate
            // pre-copy `NotifEntry::warn` ("{pend} pick(s) have unapplied rotations"), composed
            // from its own walk over the copy's target set. What survives below is the MOVE
            // advisory, and it mirrors nothing: it is mark-based on purpose (see the F-P8 note).
            // v0.8.131 (F-P8): the two COPY advisories moved to the out-column block below, where
            // the target set is already walked. The MOVE advisory stays HERE and stays mark-based:
            // `out_col1_targets(2)` is false — the move really does act on the whole folder's
            // MARK_REJECT set — so relocating it would have blanked it exactly on Rejects.
            // v0.8.24 (D4): how many INCLUDED shots are cloud placeholders whose bytes the Move
            // would pull down. Empty ⇒ the line hides.
            let ct = cloud_tagged.borrow();
            let cloud_rejects = cloud_placeholder_picks(&mv, MARK_REJECT, |i| ct.contains(&i));
            drop(ct);
            confirm.tell_move(cloud_download_notice(cloud_rejects));
            // H6: the chips bind the count properties directly, so the tallies above are all the
            // refresh they need; keep the position chip in step with the folder length.
            app.set_ordinary_hud_pos(slint::format!("{}/{}", c + 1, len));
            // v0.8.58 (owner): the position chip's SHOT-INVARIANT frame templates — the chip
            // sizes to the wider of these FOLDER-derived renderings (all-0s / all-8s numerator
            // of the total's digit count + the literal total; N ≤ total so N never needs more
            // digits), not to the live "N/total". Set HERE, under the count_key gate, so the
            // frame changes only on a folder swap / len change — never during browsing. Two
            // digit templates because Inter's figures are proportional and Slint 1.17 has no
            // tabular-numerals API (checked): which digit renders widest is the font's business.
            let d = len.max(1).to_string().len();
            app.set_ordinary_hud_widest_a(slint::format!("{}/{}", "0".repeat(d), len));
            app.set_ordinary_hud_widest_b(slint::format!("{}/{}", "8".repeat(d), len));
        }

    // ── v0.8.130 (W2-1, design section 6): THE ADAPTING OUTPUT COLUMN ────────────────────────
    //
    // Everything the Review panel's first column needs, published from ONE place: its heading, its
    // two button labels, the SIZE of the set they act on (which is their enablement, L15) and the
    // confirm dialog's counted title + body. The set is the panel's own DISPLAYED feed —
    // `displayed_order` IS the tile grid's predicate — so the buttons, the grid and the confirm's
    // number are three readings of one walk and cannot disagree (the M8 "displayed" ruling).
    //
    // Gated on `sel_open` as well as the state key, because the row only exists while the panel
    // is open — and `sel_open` is IN the key, so opening the panel refreshes it.
    {
        let filt_o = filter_mode.get();
        let ratingf_o = app.get_sel_rating_filter().clamp(-1, 5);
        let content_o = app.get_copy_content();
        // v0.8.132 (OQ1): which way the rejected-photographs toggle reads for THIS publish. While
        // neither surface is open there is no toggle on screen, so the counts speak for the state
        // the next open will start in — see `support::include_rejects_effective` for why that and
        // not simply the last value somebody left behind in a cancelled dialog.
        let inc_o = support::include_rejects_effective(
            app.get_confirm_kind() == 1 || app.get_export_open(),
            app.get_include_rejects(),
            filt_o,
        );
        // v0.8.131 (F-P8, rider): + `cloud_tagged.len()`. `step_cloud_retry` SHRINKS that set with
        // no generation bump, so a placeholder that finished downloading left the advisory standing
        // until something unrelated moved — decay-only staleness, but staleness with a number on it.
        let out_key = (
            sel_gen.get(),
            gen_now,
            select_gen.get(),
            filt_o + (ratingf_o + 2) * 16,
            // Fix round 2 (`CS-27`): + whether the copy confirm is open, packed beside the content
            // choice (0..=2): the download count is taken fresh at the open (and on every change of
            // the set while it is open), never while it is closed.
            content_o + 4 * (app.get_confirm_kind() == 1) as i32,
            // v0.8.132 (OQ1): + `inc_o`, packed into the same slot (the established idiom in this
            // key). A flip of the toggle re-composes the WHOLE column — the counts, the confirm's
            // two strings, the sheet's three and the two copy advisories — off the EFFECTIVE set,
            // which is the only way an advisory can describe what [Copy picks] is about to do.
            app.get_sel_open() as i32 + 2 * inc_o as i32 + 4 * cloud_tagged.borrow().len() as i32,
            // v1.0.0-rc EXPORT FORMAT tail (§R-B B-Y, and ledger L45): the LIST sentence now names
            // the selected preset's FORMAT, so the format is an INPUT to a composer this memo
            // dedups — and a dedup record whose key is missing an input its composers read is the
            // L45 class exactly. Its own slot rather than a packed one: the slot above already
            // carries an unbounded `len()` term, so any multiplier would collide with it.
            app.get_out_format(),
        );
        if last_out_key.get() != out_key {
            last_out_key.set(out_key);
            // THE VEC, not just its length (v0.8.131, F-P8): the two kind-1 copy advisories are
            // composed from this same walk. Filtering it is the whole cost; the two O(len) mark
            // scans they used to run are gone.
            let order_all = if support::out_col1_targets(filt_o) && app.get_sel_open() {
                let rv = ratings.read();
                let mv = marks.read();
                let sel = select.borrow();
                support::displayed_order(
                    len,
                    filt_o,
                    ratingf_o,
                    &rv,
                    &mv,
                    &|i| rot.delta_of(i) != 0,
                    &|i| sel.contains(i),
                )
            } else {
                Vec::new()
            };
            // v0.8.132 (OQ1): …and the EFFECTIVE set, through the ONE helper both handlers call.
            // `n_rej` is measured over the feed BEFORE the exclusion — the row that turns the
            // toggle back on is mount-gated on it, so a row that fell to zero when you switched it
            // off would take itself off the screen (L4 with a self-inflicted wound).
            let (order, n_rej) = support::out_effective_targets(order_all, &marks.read(), inc_o);
            let n_out = order.len();
            app.set_count_out_col1(n_out as i32);
            app.set_out_reject_count(n_rej as i32);
            app.set_out_include_label(support::include_rejects_label(n_rej).into());
            // ── queue 36 (§1.B, OWNER-RULED 2026-09-06): THE RAW-ONLY ROW'S NUMBER ──────────
            // Counted over the EFFECTIVE set, inside the walk that is already here: `order` is the
            // photographs [Export] will step over, so this is the same number the run will meet.
            // `support::raw_only_pick` is THE ONE PREDICATE (see its doc) — the run's arm and the
            // pre-run collision scan ask it too, so the row's label, the overwrite modal's
            // denominator and the files that land cannot be about three different sets.
            //
            // THE MEMO KEY (`out_key`) NEEDS NO NEW TERM, and saying why is this block's standing
            // ledger-L45 obligation. `n_raw` is a function of the effective set and of `shots`, and
            // every input to both is already in the key: `gen_now` is the folder's identity (a swap
            // re-mints every shot's `has_jpg`/`raw`), and `sel_gen`/`select_gen`/the filter slot/
            // `inc_o` decide the set. The RAW source choice is deliberately NOT a term — unlike
            // `include-rejects`, which changes the SET and therefore sits in the key as `inc_o`,
            // `raw-export-mode` changes only what the RUN does with members this pass has already
            // counted, and it is read at run time by the export handler rather than by any composer
            // this memo dedups. A term for it would re-walk the folder on a flip that cannot move a
            // single published string.
            let n_raw = order
                .iter()
                .filter(|&&i| shots.get(i).is_some_and(support::raw_only_pick))
                .count();
            app.set_out_raw_only_count(n_raw as i32);
            app.set_out_include_raw_label(support::include_raw_only_label(n_raw).into());
            // The caption rides the same publish: one worded string, one producer, and it costs a
            // pointer copy on a pass that runs only when something in the key has moved.
            app.set_include_raw_caption(i18n::tr(support::RAW_ONLY_CAPTION).into());
            app.set_raw_develop_caption(i18n::tr(crate::raw_export::RAW_DEVELOP_CAPTION).into());
            app.set_include_rejects_default(support::include_rejects_default(filt_o));
            app.set_out_col1_title(support::out_col1_title(filt_o).into());
            app.set_out_copy_label(support::out_col1_label(filt_o, false).into());
            app.set_out_web_label(support::out_col1_label(filt_o, true).into());
            confirm.tell_copy(support::out_confirm_title(filt_o, n_out), support::out_confirm_body(filt_o, n_out, content_o));
            // v0.8.131 (F-P7): the WEB sheet's three retargeted strings, from the same walk. The
            // sheet led with `count-picks` while this column's button enabled on `count-out-col1`.
            app.set_out_web_sentence(support::out_web_sentence(filt_o, n_out).into());
            // v1.0.0-rc EXPORT FORMAT tail (§R-B B-Y): …and the format the SELECTED PRESET will
            // write, read off the same property `apply-preset` writes and the export dispatcher
            // reads, so the list's sentence cannot name a container the run will not produce.
            app.set_out_web_description(
                support::out_web_description(
                    filt_o,
                    n_out,
                    falcon_decode::WebFormat::from_index(app.get_out_format()),
                )
                .into(),
            );
            app.set_out_web_progress_title(support::out_web_progress_title(filt_o, n_out).into());
            // v0.8.131 (F-P8): the two kind-1 COPY advisories, over the copy's OWN target set. The
            // else arm BLANKS them — a latched string from the last category the column targeted is
            // exactly the stale advisory this fix is about.
            if n_out > 0 {
                let ct = cloud_tagged.borrow();
                let rot_notice = unapplied_rotation_notice(unapplied_rotation_in(&order, |i| rot.delta_of(i)));
                // Fix round 2 (`CS-27`): FILES, not photos — the ones this copy will read under the
                // "what to copy" choice that are online-only now and not already in ./Picks. Read
                // fresh while the confirm is open (the line is drawn only there), from ONE listing of
                // the folder and one of ./Picks, and only when a cloud-tagged photo is among the
                // targets: a local folder lists nothing.
                let n_cloud = if app.get_confirm_kind() == 1 {
                    support::copy_download_count(
                        &order,
                        shots,
                        support::CopyContent::from_i32(content_o),
                        |i| ct.contains(&i),
                        copy_listing,
                    )
                } else {
                    0
                };
                confirm.tell_copy_notices(rot_notice, cloud_download_notice(n_cloud));
            } else {
                confirm.tell_copy_notices("", "");
            }
        }
    }

        let filt = filter_mode.get();
        // Phase D: the rating-VALUE filter (-1 off / 0..5 exact) ANDs with the mode filter. Packed
        // with `filt` into the rebuild key's i32 slot so a filter change rebuilds without changing
        // the key tuple's type.
        let ratingf = app.get_sel_rating_filter().clamp(-1, 5);
        let filt_key = filt + (ratingf + 2) * 16;
        let sgv = sel_gen.get();
        // Key on the monotonic thumbnail ARRIVAL generation (thumbnails ARE the tile art), NOT the
        // fast-scrub cache (churns every tick during a scrub → used to rebuild this whole grid each
        // tick while the panel was open) and NOT the thumb_cache SIZE either: on a >THUMB_CACHE_MAX
        // folder the cache pins at the cap (insert+evict leaves len unchanged), so a size key stopped
        // firing for newly-decoded tiles and they stuck on the fast-frame stopgap (F1). The arrival
        // generation ticks on every decoded/failed thumb, so a landing always re-runs this rebuild.
        let tgen = thumb_gen.get();
        // ── v0.8.187 (Y1): …AND THE FAST TIER'S ARRIVAL GENERATION, WHICH THIS KEY NEVER HAD ─────
        // The paragraph above is right that the fast-scrub CACHE must not be in this key: it was
        // read as `cache.len()`, a number that moves on every insert during a scrub whether or not
        // any tile in this panel changed. But this grid's tiles come from `lookup_thumb`, which
        // serves a cached FAST FRAME as the stopgap whenever the thumbnail has not landed — so a
        // fast frame arriving for a tile in view genuinely changes what this panel should show, and
        // the key could not hear it. `fast_gen` is the term that separates the two: it moves on a
        // LANDING (the one production insert in `step_upload_drain`) and never on an eviction, so it
        // says "new art exists" rather than "the cache is a different size", which is exactly the
        // distinction `thumb_gen` already draws for the tier beside it. Its cost is the rebuild this
        // panel already pays per thumbnail landing — the same O(len) walk, on the same kind of edge.
        let fgen = fast_gen.get();
        let selgv = select_gen.get(); // v0.8.129 (W1-1)
        // THE PANEL'S LIST is made again only while the panel is open, and NEVER mid drag-to-compare: a list of
        // another length replaces every tile, and destroying the tile that holds the pointer grab kills the drag (in
        // Slint no grab ⇒ no `moved` for anyone, so the floating preview froze wherever a background thumbnail
        // happened to arrive — the user-reported "second drag gets stuck"). The key stays dirty, so the deferred
        // pass runs on the first tick after the drop.
        //
        // CLOSED, the model keeps the list's first rows: they are what a reopened panel shows before its first tick
        // (its scroller is made anew at the top). The background release
        // (`background_memory::release_unrefreshed_models`) empties a closed panel's model and marks the key unbuilt;
        // the memory then lets go of its tiles' pictures too, and the next pass after the panel opens writes every
        // real row anew.
        open = app.get_sel_open();
        if !open {
            let released = last_sel_key.get() == crate::background_memory::SEL_KEY_UNBUILT;
            let mut memo = sel_cache.borrow_mut();
            if !memo.order.is_empty() && memo.content.is_some() {
                memo.content = None;
            }
            if released {
                memo.rows.forget();
                memo.jump_sigs = Vec::new();
                memo.jump_shown = Vec::new();
                if let Some(model) = &memo.jump_model {
                    if model.row_count() > 0 { model.set_vec(Vec::new()); }
                }
            }
            let top = memo.lay.window(0.0, app.get_sel_vp_h());
            let parked = released || memo.rows.window() == top;
            drop(memo);
            if !parked && !app.get_sel_dragging() {
                place_window(app, view, feed, plan, Kept::Leave, Some(0.0));
            }
        }
        dirty = open && !app.get_sel_dragging() && last_sel_key.get() != (sgv, filt_key, tgen, gen_now, selgv, fgen);
        if dirty {
            let prev_key = last_sel_key.get();
            last_sel_key.set((sgv, filt_key, tgen, gen_now, selgv, fgen));
            let rv = ratings.read();
            let mv = marks.read();
            let sel = select.borrow(); // v0.8.129 (W1-1)
            // 0 Reviewed (touched) / 1 Picks / 2 Rejects / 3 Rated / 4 Rotated (v0.8.0) / 5 Selected. Untouched
            // never shown here. The rating-value filter (Phase D) then narrows to shots rated EXACTLY
            // `ratingf` (0 = unrated-but-reviewed).
            //
            // v0.8.131 (J16 / F4 f9) — THE PANEL'S FEED IS `support::displayed_order`, not a textual copy of it:
            // the output column, the confirm counts and the Ctrl+A order all read that function, so "the grid and
            // the buttons agree" is one call (the panel-grid == displayed_order rig row asserts it). It walks the
            // whole folder (one cheap test a photo); the tiles are made only for the rows near the panel's view.
            let order = support::displayed_order(
                len,
                filt,
                ratingf,
                &rv,
                &mv,
                &|i| rot.delta_of(i) != 0,
                &|i| sel.contains(i),
            );
            // Codex review R1: the jump list's content key, published with the rows below.
            let rows_key = support::review_rows_key(gen_now, &order);
            let n_items = order.len(); // v0.8.124 (R2): PHOTOS, before the pairing halves the count
            let n_rows = n_items.div_ceil(2);
            let mut memo = sel_cache.borrow_mut();
            let content = (sgv, filt_key, gen_now, selgv);
            // The rows the model stood for before this pass (none after the background release emptied it).
            let shown_rows = if prev_key == crate::background_memory::SEL_KEY_UNBUILT { 0 } else { memo.lay.rows() };
            let same_list = prev_key != crate::background_memory::SEL_KEY_UNBUILT && memo.content == Some(content) && memo.order == order;
            // A LIST OF ANOTHER LENGTH REPLACES EVERY TILE; ANYTHING ELSE KEEPS THE TILES AND WRITES ONLY WHAT CHANGED.
            // (The owner, testing rc.2, 29 October 2026: "lighter row updates": a thumbnail or a preview frame landing
            // anywhere in the folder moves the key, tens of times a second on a large folder, and each real tile's
            // inputs are compared and only a changed row is written: `place_window`, `Kept::Compare`.) The same photos
            // in the same order, or the same NUMBER of rows with other photos (a rating, a flag, one photo out and
            // one in), write in place: a tile keeps its elements, its TouchArea and its preview (sheet 2.5h, h5; the
            // row `a_rating_in_place_keeps_the_hover`).
            //
            // v1.0.0-rc (queue item 31, §2 Q8 / ledger L22): a list of another row count sets the window whole —
            // every `SelTile` subtree is destroyed and recreated — and "a destroyed TouchArea NEVER fires `changed
            // has-hover`", so the hovered tile's index would be stranded on the window root with no event left to
            // clear it. The step that performs the reset clears it, in the same tick, BEFORE `step_hover_preview` runs
            // and reads it. The in-place arm deliberately does NOT. Row: `a_reset_tile_set_cannot_strand_the_hover`.
            if !same_list && shown_rows != n_rows {
                app.set_sel_hover_idx(-1);
                memo.rows.forget();
            }
            memo.lay = Lay::one_run(n_items);
            memo.order = order;
            memo.content = Some(content);
            Source::Folder.publish_list(app, &memo.lay);
            if app.get_review_jump_photos() != n_items as i32 {
                app.set_review_jump_photos(n_items as i32);
            }
            drop(memo);
            if app.get_review_rows_key() != rows_key {
                app.set_review_rows_key(rows_key);
            }
            drop(sel);
            // v0.8.123 (I1e) — THE DISCRIMINATOR, permanent. The owner's "the Selection panel is
            // always empty" report cost a two-pass investigation because the log said nothing at all
            // about this panel: every hypothesis (mode divergence, a stale model, a clamp, a star
            // off-by-one) had to be eliminated by reading code. One line turns the next such report
            // into a lookup — the two inputs (`filt`, `ratingf`), the folder length, how many photos
            // matched and how many ROWS the list has, and the shots that carry a rating at all.
            //
            // v0.8.124 (R2) — IT IS KEYED ON ITS OWN CONTENT, NOT ON THE REBUILD. The rebuild key carries
            // `thumb_gen`, which ticks on EVERY decoded or failed thumbnail, so opening a 400-shot
            // folder with the panel up wrote ~400 identical lines, each one a synchronous
            // create_dir_all + open + append + close on the UI thread against `log_event`'s own
            // contract ("Lifecycle + per-(full-res)-decode only, never the 60 Hz path"). None of the
            // terms move on a thumbnail landing, so those lines were byte-identical but for the
            // timestamp. The gate below is the LAST LINE WRITTEN, so one logical change logs once
            // and a thumbnail fill logs nothing.
            //
            // THE RATED SWEEP STAYS UNFILTERED, deliberately. Its whole diagnostic value is showing
            // rated shots that did NOT make the grid — that is how you tell "the panel is empty" from
            // "the panel is right and the folder is empty" — so it must never be folded into the list
            // above, which would make it a subset of `items`. What DID move into the (already
            // unfiltered) count sweep is the cheap SIGNATURE that decides whether to run this at all;
            // the O(len) string pass runs only when the line is actually going to be written.
            //
            // The rated list is capped — the line is a discriminator, not a dump — and says so when
            // it truncates.
            {
                const RATED_LOG_MAX: usize = 24;
                let (n_rated_total, rated_sig) = sel_rated_sig.get();
                let content = (filt, ratingf, len, n_items, n_rows, n_rated_total, rated_sig);
                if last_sel_log.get() != content {
                    last_sel_log.set(content);
                    let mut rated: Vec<String> = Vec::new();
                    for i in 0..len {
                        if rated.len() >= RATED_LOG_MAX {
                            break;
                        }
                        if rv.get(i).copied().unwrap_or(0) >= 1 {
                            rated.push(format!(
                                "({i},r{},mk{})",
                                rv.get(i).copied().unwrap_or(0),
                                mv.get(i).copied().unwrap_or(0)
                            ));
                        }
                    }
                    let more = (n_rated_total as usize).saturating_sub(rated.len());
                    // v0.8.124 (R2/N17): `items` is PHOTOS and `rows` is the list's rows, two photos a row.
                    log_event(&format!(
                        "sel-panel rebuild: filt={filt} ratingf={ratingf} len={len} \
                         items={n_items} rows={n_rows} rated={n_rated_total} [{}]{}",
                        rated.join(" "),
                        if more > 0 { format!(" +{more} more") } else { String::new() }
                    ));
                }
            }
        }
    }

    // ── v0.8.154 (A3, OWNER RULING Q11): THE REVIEW PANEL OPENS RECENTRED ON THE CURRENT SHOT ──
    //
    // The sibling ruling, verbatim (fidelity-decisions, 07-18): "Dock re-open → RECENTER on the
    // current shot (not restore-last-scroll)". This is `step_folder_grid`'s open-edge block with the
    // Review grid's own geometry — the same cell shape (was-open, folder generation), the same
    // "don't consume the edge until the layout has solved" deferral, the same centre-the-row math —
    // so the two panels cannot drift into two behaviours. It is NOT a copy of the follow-recenter:
    // the dock's `else if last_grid_c != c` arm chases the current shot while the dock is already
    // open, and this panel has no such behaviour and is not being given one (a Review panel
    // that scrolled itself while you were reading it is the THINKING-FLOW lens's own complaint).
    // Delete round, R3: nor does a landing that keeps the photo on screen and the order recentre it:
    // `sel_hold_start` has marked that generation settled, and the panel holds its tile.
    //
    // IMMERSIVE COUNTS AS CLOSED, deliberately, and here that is the opposite of the dock's rule for
    // a reason that is in the code rather than in the ruling: the dock preserves its scroll across
    // immersive because `grid-vp-y` is a two-way alias STORED ON ROOT, so the offset survives the
    // unmount. This panel's mirror is one-way (v0.8.123 I1b) and its Flickable is mount-gated on
    // `sel-open && !immersive`, so an immersive round trip lands it at viewport-y 0 — i.e.
    // at the TOP, with no way to keep the old offset short of restoring the alias that round
    // deliberately removed. Recentring is strictly better than the jump-to-top it replaces.
    //
    // THE EDGE WAITS FOR THE LIST THAT EXISTS NOW (Codex review 123, 2 December 2026). A list made anew starts at
    // its top and takes, as it is made, every scroll request made before it (`scroller-made`), so a request made
    // before it is lost and the list stays at its top for good. Its height mirror (`sel-vp-h`) outlives it, so a
    // height kept from an earlier opening is no sign that the list is made: a tick between the open and the
    // list's making (the regular tick at full rate, the wake's timer after a rest) took it as one. The edge
    // therefore waits for the list made since the panel was last seen closed (`sel-vp-live`).
    {
        let open_now = app.get_sel_open() && !app.get_immersive();
        if !open_now {
            // Re-arm on every closed tick, so ANY re-open route (the title-bar button, the `s` key,
            // a picks/rejects chip, an immersive exit) fires the edge below — one bool, one path.
            last_sel_view.set((false, last_sel_view.get().1));
            // The list is gone (closed, or unmounted by immersive): the height it left is an earlier opening's.
            if app.get_sel_vp_live() {
                app.set_sel_vp_live(false);
            }
        } else {
            let (was_open, was_gen) = last_sel_view.get();
            // The close reminder's "Open Review" (the owner, 24 November 2026): the listed photo nearest the photo on
            // stage, in the panel's order, also when the panel was already open.
            let toward = TOWARD_CURRENT.with(Cell::get);
            if !was_open || was_gen != gen_now || toward {
                let memo = sel_cache.borrow();
                let rows = memo.lay.rows();
                let view_h = app.get_sel_vp_h();
                // Both are unknown on the mount tick (the list is made above only once
                // `sel_open` is true; `sel-vp-h` lands when the panel's layout solves), and the height
                // is the list's own only once that list is made (`sel-vp-live`). Returning
                // WITHOUT consuming the edge retries next tick — `step_folder_grid`'s
                // `if view_h <= 0.0 { return; }` discipline, which is why that one has never
                // recentred on a zero-height viewport.
                if rows > 0 && view_h > 0.0 && app.get_sel_vp_live() {
                    last_sel_view.set((true, gen_now));
                    TOWARD_CURRENT.with(|t| t.set(false));
                    // The current shot may be filtered OUT of this view (open the panel on Picks
                    // while browsing an unflagged shot). Then there is nothing to centre on and the
                    // panel keeps its start-at-top — never an invented scroll to a neighbour; except
                    // for the close reminder's "Open Review", which asks for the nearest listed photo.
                    let place = match memo.order.binary_search(&c) {
                        Ok(place) => Some(place),
                        Err(_) if !toward || memo.order.is_empty() => None,
                        Err(0) => Some(0),
                        Err(place) if place == memo.order.len() => Some(place - 1),
                        Err(place) => Some(if c - memo.order[place - 1] <= memo.order[place] - c { place - 1 } else { place }),
                    };
                    let row = place.map(|place| memo.lay.row_of(place).0);
                    if let Some(row) = row {
                        let vp_y = memo.lay.recenter(row, view_h);
                        // The NONCE, not the value: re-opening on the same shot computes the same
                        // y, and the Flickable it must reach was reconstructed at 0 by the remount.
                        Source::Folder.scroll_to(app, vp_y);
                        // v0.8.178 (W4 tail 2): …and the same value lands in `sel-vp-y` (the .slint
                        // `changed scroll-seq` handler mirrors it), which is what the tick's
                        // panel-scroll detector reads. OURS, not the user's — see the param.
                        sel_vp_prog.set(Some(support::PanelMemo::new(vp_y)));
                    }
                }
            }
        }
    }

    // THE JUMP LIST'S ROWS (the jump lists round, 29 October 2026). Its entries are panel rows
    // sampled evenly for the tier the Slint side publishes from the scroll bar's real height
    // (`review-jump-n`), republished only when they change (at most 64 numbers).
    //
    // Owner, testing rc.2 ("Re-sample after bigger changes"): a new pick no longer re-samples
    // them all. The sampled rows are kept, the last moved to the last row, until the row count
    // has moved by one entry's spacing from the count they were sampled for; a new tier, filter
    // or folder samples afresh (`support::jump_rows_kept`).
    let panel_shown = app.get_sel_open() && !app.get_immersive();
    let picks: Vec<usize> = if !panel_shown { Vec::new() } else {
        let (picks, basis) = {
            let mut memo = sel_cache.borrow_mut();
            let n = app.get_review_jump_n().max(0) as usize;
            let rows = memo.lay.rows();
            let ident = memo.content.map(|(_, f, g, _)| (f, g));
            let kept = match &memo.jump {
                Some(j) if j.n == n && j.ident == ident => support::jump_rows_kept(&j.picks, j.basis_rows, rows, n),
                _ => None,
            };
            match kept {
                Some(p) => {
                    let basis = memo.jump.as_ref().map_or(rows, |j| j.basis_rows);
                    if let Some(j) = memo.jump.as_mut() {
                        j.picks.clone_from(&p);
                    }
                    (p, basis)
                }
                None => {
                    let p = support::jump_rows(rows, n);
                    memo.jump = Some(JumpBasis { picks: p.clone(), basis_rows: rows, n, ident });
                    (p, rows)
                }
            }
        };
        // The Slint side finds the entry for a row on the spacing of the count they were sampled for.
        if app.get_review_jump_basis() != basis as i32 {
            app.set_review_jump_basis(basis as i32);
        }
        let shown = app.get_review_jump_rows();
        if shown.row_count() != picks.len() || picks.iter().enumerate().any(|(i, &r)| shown.row_data(i) != Some(r as i32)) {
            app.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from(
                picks.iter().map(|&r| r as i32).collect::<Vec<i32>>(),
            )));
        }
        picks
    };

    // THE WINDOW OF REAL ROWS for the panel's view, every tick while the panel is open (a scroll moves the view
    // without touching the list's key), and the jump list's tiles. Through a drag to Compare the tiles in the model
    // are held (see `Kept::Hold`); the tick the list was made again compares every real tile's inputs. Until the
    // panel's list is made (`sel-vp-live`, above) its view is the top, where a list made anew starts; the place its
    // mirror kept is an earlier opening's.
    if open {
        let kept = if app.get_sel_dragging() { Kept::Hold } else if dirty { Kept::Compare } else { Kept::Leave };
        place_window(app, view, feed, plan, kept, (!app.get_sel_vp_live()).then_some(0.0));
    }

    // v0.8.42 (Item 1): Selection-panel DEMAND LOADING, independent of the filmstrip window. The panel
    // tracks its OWN visible tile range — the grid Flickable's viewport, mirrored to `sel-vp-y`/`sel-vp-h`
    // — and every tick while open (a scroll moves the viewport WITHOUT touching the rebuild key, so this
    // must run outside the key-gated pass above):
    //   (a) PINS the visible tiles' indices (`film.pinned`, replaced wholesale — membership = "visible
    //       right now") so drain_thumbs' farthest-from-anchor eviction can't empty the tiles under the
    //       user's eye on a >THUMB_CACHE_MAX folder (the reported "Selection tiles go dark" bug), and
    //   (b) requests missing visible thumbs through the EXISTING pool path, centre-out from the viewport
    //       middle, capped at SEL_FEED_PENDING_MAX (40/48 — the strip runs earlier in the tick and always
    //       finds ≥8 free slots; same anti-starvation discipline as the frost feeder).
    // The rows it loads are the list's (the frame's memory), the same rows the window of real rows holds: the
    // view's and two more above and below (`review_rows::MARGIN_ROWS`).
    // Panel closed — or immersive, where the panel is unmounted — ⇒ ZERO requests, zero pinning: the pin
    // set empties and drain_thumbs takes its byte-identical pre-v0.8.42 eviction branch.
    if panel_shown {
        let memo = sel_cache.borrow();
        // (row-distance from the viewport-centre row, absolute shot index) for every tile in range.
        let mut want: Vec<(usize, usize)> = Vec::new();
        let scroll = (-app.get_sel_vp_y()).max(0.0);
        let vh = app.get_sel_vp_h();
        // Nothing while the view's height is not known yet, or is not yet the list's that exists now (the ticks
        // after the panel opens and before its list is made: `sel-vp-live`).
        if vh > 0.0 && app.get_sel_vp_live() && memo.lay.rows() > 0 {
            let (r0, count) = memo.lay.window(scroll, vh);
            let rc = (r0 + r0 + count - 1) / 2;
            for r in r0..r0 + count {
                let d = r.abs_diff(rc);
                let (place, n) = memo.lay.places(r);
                // `< len` guards a list that survives a swap-with-open-panel for a tick (indices are
                // re-keyed); the request's gen tag makes even a slip-through harmless.
                for &idx in memo.order[place..place + n].iter().filter(|&&idx| idx < len) {
                    want.push((d, idx));
                }
            }
        }
        // While the jump list is open its photos are on screen too: they join `want` after every visible
        // tile (a distance past the farthest), so they are pinned with them below and asked for after
        // them, through the same cloud check, failure latch, start-up hold and request cap. Owner,
        // testing rc.2: they are asked for from the entry under the pointer (else the current entry,
        // `review-jump-focus`) outward ("Thumbnails near the pointer first"), and they stay pinned while
        // the panel is open, so a reopened list shows them at once ("Keep list thumbnails between
        // opens"); closed, nothing new is asked for, and only those already loaded stay pinned: a pin
        // also keeps a queued request from being retired (`step_retire_thumbs`), and the newly visible
        // tiles must not wait behind a closed list's requests.
        let jump_open = app.get_review_jump_open();
        let loaded = film.thumbs.borrow();
        let past = want.iter().map(|&(d, _)| d + 1).max().unwrap_or(0);
        let focus = (app.get_review_jump_focus().max(0) as usize).min(picks.len().saturating_sub(1));
        let mut keep: Vec<usize> = Vec::new();
        for (rank, &r) in picks.iter().enumerate() {
            if r >= memo.lay.rows() { continue; }
            let (place, n) = memo.lay.places(r);
            for &idx in memo.order[place..place + n].iter().filter(|&&idx| idx < len) {
                if jump_open {
                    want.push((past + rank.abs_diff(focus), idx));
                } else if loaded.contains_key(&idx) {
                    keep.push(idx);
                }
            }
        }
        drop(loaded);
        drop(memo);
        {
            // Replace the pin set wholesale (≲ ~40 entries — a viewport, not a folder — plus the jump
            // list's at most 128). Cleared on close below and on folder swap by
            // Film::on_folder_swap (the §64 membership invariant).
            let mut pin = film.pinned.borrow_mut();
            pin.clear();
            pin.extend(want.iter().map(|&(_, i)| i));
            pin.extend(keep);
        }
        want.sort_by_key(|&(d, _)| d); // centre-out: the tiles under the user's eye decode first
        let tc = film.thumbs.borrow();
        // v0.8.105 (W2/W4): "missing" includes "present but baked for the PREVIOUS output
        // gamut" — this feeder is the panel's ONE request path (the tiles' writer drops the
        // catalogue lookup_thumb builds), so a bare containment test would leave a switched
        // session's panel showing the old colours until eviction.
        let cm_now = support::cm_bake_key(app.get_output_gamut());
        // 2026-10-28 (the cloud-only round): this feeder runs EVERY tick, so a noted cloud tile would
        // be asked for, answered and asked for again at tick rate. One short lock for the window.
        let cloud_now = support::cloud_noted_in(
            &film.cloud_skipped, gen_now, shots, support::ReadTier::Thumb, want.iter().map(|&(_, i)| i),
        );
        let mut tp = film.pending.borrow_mut();
        let tfail = film.failed.lock().unwrap_or_else(|e| e.into_inner());
        for (_, idx) in want {
            if thumb_needs_bake(&tc, idx, cm_now) && !tfail.contains(&(gen_now, idx)) && !cloud_now.contains(&idx)
                && !film.defer_requests.get()
            {
                feed_visible_thumb(thumb_req, &mut tp, idx, gen_now, rot.delta_of(idx), SEL_FEED_PENDING_MAX);
            }
        }
    } else if !film.pinned.borrow().is_empty() {
        film.pinned.borrow_mut().clear(); // panel closed ⇒ zero pinning (the Item-1 contract)
    }
}

/// PLACES THE WINDOW OF REAL ROWS for the panel's view and writes its tiles (`review_rows::Rows::write`), and gives
/// the jump list its entries' tiles. `at`: the scroll to place it for (`None`: where the scroller stands, or the
/// place this tick asked it for).
///
/// - **The scroll.** A scroll the producer asked for in this tick (the opening recentre, a landing's held scroll, the
///   pin's follow: `sel-scroll-y` with a new `sel-scroll-seq`) reaches the scroller when Slint next runs its
///   handlers, before the next frame is drawn; the window is placed for that scroll now, so that frame has its rows.
/// - **A tile's inputs** ([`TileSig`]) are gathered for the rows the write touches only: the picture (the thumbnail,
///   else the cached preview frame standing in: `lookup_thumb`), the stars and marks, the pending turn, the failed
///   and cloud notes (one short lock each, for these photos only), the selection and the photo on screen.
/// - **A tile that goes away under the pointer never says its hover ended** ("a destroyed TouchArea never says
///   leave", ledger L22): when the write took the hovered photo's tile out of the model, the hovered index is cleared
///   here, in the tick that removed it, before `step_hover_preview` reads it.
/// - **The jump list's tiles** (`review-jump-tiles`, one row an entry): its entries are rows anywhere in the list, so
///   they are made from the list by place. Written whole when the entries are other rows, else only where a tile's
///   inputs changed; compared when the window's tiles are.
fn place_window(app: &MainWindow, view: &View, feed: Feed, plan: &falcon_decode::TileNumberPlan, kept: Kept, at: Option<f32>) {
    let View { current: c, generation: gen_now, shots, .. } = *view;
    let Feed { ratings, marks, select, cache, film, rot, sel_model, sel_cache, .. } = feed;
    let mut guard = sel_cache.borrow_mut();
    let jump_model = guard.jump_model(app);
    let SelCache { order, lay, rows, seq, jump, jump_shown, jump_sigs, owners, .. } = &mut *guard;
    let (order, lay) = (&*order, &*lay);
    // THE FOLDER AFTER THE NUMBER ONLY OVER A LIST OF SEVERAL FOLDERS (the owner, 24 November 2026: "3B only for multiple
    // folders"): the live list's ids say whose each photo is (`Owners::Each` for a list landed from several folders, one
    // folder for a folder's list); the answer is the list's, asked once when its ids change.
    let live = identity::live_ids();
    let several = match owners {
        Some((ids, several)) if Arc::ptr_eq(ids, &live) => *several,
        _ => {
            let several = live.folders().several();
            *owners = Some((live.clone(), several));
            several
        }
    };
    let (mut vp_y, view_h) = Source::Folder.view(app);
    let asked = app.get_sel_scroll_seq();
    if *seq != asked {
        *seq = asked;
        vp_y = app.get_sel_scroll_y();
    }
    let want = lay.window((-at.unwrap_or(vp_y)).max(0.0), view_h);
    let picks: &[usize] = if at.is_some() { jump_shown.as_slice() } else { jump.as_ref().map_or(&[][..], |j| j.picks.as_slice()) };
    let picks: Vec<usize> = picks.iter().copied().filter(|&r| r < lay.rows()).collect();
    let jump_due = kept != Kept::Hold && (kept == Kept::Compare || *jump_shown != picks || jump_model.row_count() != picks.len());
    // Nothing to do: the state the panel is in nearly all of the time.
    let (first, count) = rows.window();
    let held = kept == Kept::Hold && count > 0 && want.0 >= first && want.0 + want.1 <= first + count;
    if kept != Kept::Compare && !jump_due && sel_model.row_count() == count && (want == (first, count) || held) {
        return;
    }
    // The photos whose tiles this write can touch: the wanted rows' and the jump list's.
    let photos_of = |r: usize| { let (place, n) = lay.places(r); order[place..place + n].iter().copied() };
    let touched: Vec<usize> = (want.0..want.0 + want.1).chain(if jump_due { picks.clone() } else { Vec::new() }).flat_map(photos_of).collect();
    let rv = ratings.read();
    let mv = marks.read();
    let sel = select.borrow();
    let fast = cache.borrow();
    let tc = film.thumbs.borrow();
    let cm_now = support::cm_bake_key(app.get_output_gamut()); // v0.8.105 (W2/W4)
    let failed_now = failed_thumbs_in(&film.failed, gen_now, touched.iter().copied());
    let cloud_now = support::cloud_noted_in(&film.cloud_skipped, gen_now, shots, support::ReadTier::Thumb, touched.iter().copied());
    // `lookup_thumb` catalogues the misses while it picks its stand-in; the demand-loading in `step_selection` is the
    // panel's ONE request path (v0.8.42, Item 1), so the catalogue is dropped.
    let misses = RefCell::new(Vec::new());
    let sig = |place: usize, _line: bool| -> Option<TileSig> {
        // (`< shots.len()`: a list that survives a folder swap for a tick, held through a drag.)
        let i = *order.get(place).filter(|&&i| i < shots.len())?;
        let (thumb, valid) = lookup_thumb(&tc, &fast, i, &mut misses.borrow_mut(), cm_now);
        Some(TileSig {
            idx: i,
            generation: gen_now,
            thumb,
            valid,
            rating: rv.get(i).copied().unwrap_or(0),
            mk: mv.get(i).copied().unwrap_or(0),
            rot: rot.delta_of(i), // v0.8.0: this shot's manual delta (badge + Rotated filter)
            failed: failed_now.contains(&i),
            selected: sel.contains(i),
            cloud: cloud_now.contains(&i),
            current: i == c,
            folder: if several { live.folder_at(i) } else { None },
        })
    };
    let item = |_place: usize, s: &TileSig| {
        let mut item = make_film_item(&shots[s.idx], s.idx, c, s.thumb.clone(), s.valid, s.rating, s.mk, s.rot, plan, s.failed, s.selected, s.cloud);
        // 3B: the photo's own folder's name, written as the Library's panel writes it (`identity::folder_own_name`).
        if let Some(folder) = s.folder { item.folder = folder.own_name().into(); }
        item
    };
    let window = rows.write(sel_model, lay, want, kept, &sig, &item);
    Source::Folder.publish_window(app, &window);
    Source::Folder.keep_caption_tip(app, &window, rows.tiles().map(|t| t.idx)); // 2C: the folder's tooltip goes with its tile
    if window.removed {
        let hovered = app.get_sel_hover_idx();
        if hovered != -1 && !rows.tiles().any(|t| t.idx as i32 == hovered) {
            app.set_sel_hover_idx(-1);
        }
    }
    if jump_due {
        let (tiles, sigs): (Vec<_>, Vec<_>) = picks.iter().map(|&r| Rows::row(lay, r, &sig, &item)).unzip();
        if *jump_shown != picks || jump_model.row_count() != picks.len() || jump_sigs.len() != picks.len() {
            jump_model.set_vec(tiles);
        } else {
            for (i, (tile, now)) in tiles.into_iter().zip(&sigs).enumerate() {
                if jump_sigs[i] != *now {
                    jump_model.set_row_data(i, tile);
                }
            }
        }
        *jump_sigs = sigs;
        *jump_shown = picks;
    }
}

// The existing headless rigs inject independent stores and a controlled folder listing.
#[cfg(test)]
pub(crate) fn test_step_selection(
    app: &MainWindow,
    c: usize,
    len: usize,
    gen_now: u64,
    shots: &[Shot],
    plan: &falcon_decode::TileNumberPlan,
    ratings: &dyn crate::review_store::Values<i32>,
    marks: &dyn crate::review_store::Values<u8>,
    filter_mode: &Cell<i32>,
    sel_gen: &Cell<u64>,
    select: &RefCell<support::SelectSet>,
    select_gen: &Cell<u64>,
    cache: &RefCell<FastCache>,
    fast_gen: &Cell<u64>,
    film: &Film,
    thumb_gen: &Cell<u64>,
    thumb_req: &Sender<support::ThumbReq>,
    last_sel_key: &Cell<TileFeedKey>,
    last_count_key: &Cell<(u64, u64, u64, u64)>,
    last_out_key: &Cell<(u64, u64, u64, i32, i32, i32, i32)>,
    sel_rated_sig: &Cell<(i32, u64)>,
    last_sel_log: &Cell<(i32, i32, usize, usize, usize, i32, u64)>,
    last_sel_view: &Cell<(bool, u64)>,
    sel_vp_prog: &Cell<Option<support::PanelMemo>>,
    sel_model: &slint::VecModel<SelTileRow>,
    rot: &RotState,
    cloud_tagged: &RefCell<HashSet<usize>>,
    sel_cache: &RefCell<SelCache>,
    copy_listing: &dyn Fn(&std::path::Path, &HashSet<std::ffi::OsString>) -> support::CopyCountListing,
) {
    let confirm = crate::test_rig::confirm_state(); // the rig's window's confirm dialog
    step_selection(app, &View { current: c, len, generation: gen_now, shots }, Feed {
        plan: PlanAt::Given(plan), ratings, marks, filter_mode, sel_gen,
        select, select_gen, cache, fast_gen, film,
        thumb_gen, thumb_req, last_sel_key, last_count_key, last_out_key,
        sel_rated_sig, last_sel_log, last_sel_view, sel_vp_prog, sel_model,
        rot, cloud_tagged, sel_cache, copy_listing, confirm: &confirm,
    }, plan);
}

/// The frame's whole Review work on a rig's stores, in the timer's order (`frame_on`): what the window's timer runs
/// for this panel each tick, with a landing's kept scroll when there is one.
#[cfg(test)]
pub(crate) fn test_frame(
    app: &MainWindow,
    c: usize,
    len: usize,
    gen_now: u64,
    shots: &[Shot],
    plan: &falcon_decode::TileNumberPlan,
    ratings: &dyn crate::review_store::Values<i32>,
    marks: &dyn crate::review_store::Values<u8>,
    filter_mode: &Cell<i32>,
    sel_gen: &Cell<u64>,
    select: &RefCell<support::SelectSet>,
    select_gen: &Cell<u64>,
    cache: &RefCell<FastCache>,
    fast_gen: &Cell<u64>,
    film: &Film,
    thumb_gen: &Cell<u64>,
    thumb_req: &Sender<support::ThumbReq>,
    last_sel_key: &Cell<TileFeedKey>,
    last_count_key: &Cell<(u64, u64, u64, u64)>,
    last_out_key: &Cell<(u64, u64, u64, i32, i32, i32, i32)>,
    sel_rated_sig: &Cell<(i32, u64)>,
    last_sel_log: &Cell<(i32, i32, usize, usize, usize, i32, u64)>,
    last_sel_view: &Cell<(bool, u64)>,
    sel_vp_prog: &Cell<Option<support::PanelMemo>>,
    sel_model: &slint::VecModel<SelTileRow>,
    rot: &RotState,
    cloud_tagged: &RefCell<HashSet<usize>>,
    sel_cache: &RefCell<SelCache>,
    copy_listing: &dyn Fn(&std::path::Path, &HashSet<std::ffi::OsString>) -> support::CopyCountListing,
    kept_scroll: Option<&photo_open::KeptScroll>,
    chip_left: &Cell<i32>,
    pin_shown: &review_pin::Shown,
) {
    let confirm = crate::test_rig::confirm_state(); // the rig's window's confirm dialog
    frame_on(app, &View { current: c, len, generation: gen_now, shots }, Feed {
        plan: PlanAt::Given(plan), ratings, marks, filter_mode, sel_gen,
        select, select_gen, cache, fast_gen, film,
        thumb_gen, thumb_req, last_sel_key, last_count_key, last_out_key,
        sel_rated_sig, last_sel_log, last_sel_view, sel_vp_prog, sel_model,
        rot, cloud_tagged, sel_cache, copy_listing, confirm: &confirm,
    }, kept_scroll, || chip_left.set(crate::operation_notices::reveal_arm(app)), pin_shown);
}

/// RIDER (S2, "Copy-with-unapplied-rotation"): how many shots IN THE COPY'S TARGET SET still carry
/// a non-zero manual rotation delta — a straighten the user has NOT Applied to the file, so a Copy
/// (original bytes) would carry the un-straightened image.
///
/// v0.8.131 (F-P8) — AN INDEX SLICE, NOT A MARK SCAN. It scanned the whole folder for MARK_FLAG
/// while the copy it advises had been retargeted to the panel's DISPLAYED feed, so the advisory
/// described one set and the button copied another: 8 selected placeholders with zero flags hid the
/// line entirely and the confirmed copy silently hydrated 8 RAWs. The caller already walks the
/// target set (`displayed_order`), so the set IS the argument — no second walk, no second predicate.
///
/// v0.8.131: the "Mirrors on_copy_picks' post-copy toast count" claim is GONE with the scan it
/// described. The post-copy toast counts what the copy did; this counts what it is about to do.
/// They agree when nothing changes in between, which is not the same as being the same number.
pub(crate) fn unapplied_rotation_in(order: &[usize], delta_of: impl Fn(usize) -> u8) -> usize {
    order.iter().filter(|&&i| delta_of(i) != 0).count()
}

// (Fix round 2, `CS-27`: the photo-counting cloud twin that stood here is gone. The copy's download
// count is `support::copy_cloud_files`, over the same index slice, counting FILES. The MOVE path keeps
// the mark-based form below — its target really is MARK_REJECT, folder-wide.)

/// Compose the Copy-selected confirm-dialog notice for `n` picks carrying an unapplied rotation. Empty
/// when `n == 0` (the dialog hides the line). Singular/plural — RIDER wording.
pub(crate) fn unapplied_rotation_notice(n: usize) -> String {
    match n {
        0 => String::new(),
        n => tr_plural!(
            n,
            "{n} photo has unapplied rotation — Apply rotations first if you want it to travel.",
            "{n} photos have unapplied rotation — Apply rotations first if you want them to travel."
        ),
    }
}

/// v0.8.24 (D4): how many INCLUDED shots (those with `mark_bit` set) are cloud (OneDrive) placeholders —
/// files a Copy / Move would have to DOWNLOAD (their bytes aren't local). Pure over the marks snapshot + a
/// placeholder accessor → unit-tested. Mirrors [`unapplied_rotation_picks`]' shape.
pub(crate) fn cloud_placeholder_picks(marks: &[u8], mark_bit: u8, is_cloud: impl Fn(usize) -> bool) -> usize {
    marks
        .iter()
        .enumerate()
        .filter(|(i, m)| **m & mark_bit != 0 && is_cloud(*i))
        .count()
}

/// Compose the Copy / Move confirm-dialog download advisory for `n` cloud-only files in the op's set.
/// Empty when `n == 0` (the dialog hides the line). Singular / plural. Informational — the op is NOT blocked.
pub(crate) fn cloud_download_notice(n: usize) -> String {
    match n {
        0 => String::new(),
        n => tr_plural!(
            n,
            "{n} cloud-only file will be downloaded by this operation.",
            "{n} cloud-only files will be downloaded by this operation."
        ),
    }
}

/// R3: the Review panel holds its tile through a landing that keeps the photo on screen and the order.
/// Runs just before `review_selection::step_selection`, while `list` (the panel's list, in the frame's memory) is
/// still the list the scroll belongs to, and answers the panel's row at the top of the view and the first row's tile
/// from there that stayed. Marking this generation settled takes the place of `review_selection::step_selection`'s
/// recentre. `None` leaves that recentre: a new photo, a panel opening this tick, a landing before this one, or a
/// drag holding the refill.
pub(crate) fn sel_hold_start(
    app: &MainWindow,
    kept: &photo_open::KeptScroll,
    gen_now: u64,
    last_sel_view: &Cell<(bool, u64)>,
    list: &[usize],
) -> Option<(usize, Option<usize>)> {
    let (was_open, was_gen) = last_sel_view.get();
    if !kept.same_photo
        || !was_open
        || was_gen != kept.gen_before
        || !app.get_sel_open()
        || app.get_immersive()
        || app.get_sel_dragging()
    {
        return None;
    }
    last_sel_view.set((true, gen_now));
    let scroll = (-app.get_sel_vp_y()).max(0.0);
    let top = ((scroll - SEL_GRID_PAD_TOP) / SEL_ROW_PITCH).floor().max(0.0) as usize;
    // Each row's first tile, from the row at the top of the view on.
    let tile = list.iter().step_by(crate::review_rows::COLUMNS).skip(top).find_map(|&photo| kept.stayed(photo));
    Some((top, tile))
}

/// R3: after `review_selection::step_selection` has made the list again (`list`, and `lay`: where its rows stand),
/// the scroll moves by as many rows as the tile did (clamped), and writes nothing if it didn't. Written the way the
/// panel's recenter writes it: the value, the nonce and the memo (see the recenter's notes in
/// `review_selection::step_selection`).
pub(crate) fn sel_hold_finish(
    app: &MainWindow,
    (top, tile): (usize, Option<usize>),
    list: &[usize],
    lay: &crate::review_rows::Lay,
    sel_vp_prog: &Cell<Option<support::PanelMemo>>,
) {
    let row = tile.and_then(|t| list.iter().position(|&photo| photo == t)).map_or(top, |place| lay.row_of(place).0);
    let scroll = (-app.get_sel_vp_y()).max(0.0);
    let target = (scroll + (row as f32 - top as f32) * SEL_ROW_PITCH).clamp(0.0, lay.max_scroll(app.get_sel_vp_h()));
    if (target - scroll).abs() > 0.01 {
        crate::review_rows::Source::Folder.scroll_to(app, -target);
        sel_vp_prog.set(Some(support::PanelMemo::new(-target)));
    }
}

#[cfg(test)]
mod sel_visible_tests {
    use super::*;

    /// The Selection request site's RESERVATION (mirrors frost_feed_refuses_at_budget's invariant):
    /// the panel may never consume the strip's last slots.
    #[test]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn sel_feed_reserves_strip_slots() {
        assert!(SEL_FEED_PENDING_MAX < THUMB_PENDING_MAX, "panel must leave slots for the strip");
        assert!(THUMB_PENDING_MAX - SEL_FEED_PENDING_MAX >= 8, "≥8 slots reserved for the strip");
    }


}

#[cfg(test)]
mod unapplied_rotation_tests {
    use super::*;

    // v0.8.131 (F-P8): the counter takes THE COPY'S OWN TARGET SET as an index slice. It used to
    // scan the whole folder for MARK_FLAG, which is the set the copy stopped acting on in v0.8.130.
    //
    // FALSIFIER (L28): count over `0..len` instead of `order` and the third row reddens — that row
    // IS the shipped bug (a target set with a rotated member that carries no flag).
    #[test]
    fn none_when_no_target_has_a_delta() {
        assert_eq!(unapplied_rotation_in(&[0, 1, 2], |_| 0), 0);
        assert_eq!(unapplied_rotation_notice(0), "");
    }

    #[test]
    fn counts_only_targets_with_a_delta() {
        // The target set is {0, 2, 3}; idx1 is NOT in it, and its delta must be ignored.
        let deltas = [1u8, 2, 3, 0];
        assert_eq!(unapplied_rotation_in(&[0, 2, 3], |i| deltas[i]), 2);
        assert_eq!(
            unapplied_rotation_notice(2),
            "2 photos have unapplied rotation — Apply rotations first if you want them to travel."
        );
    }

    #[test]
    fn singular_notice_wording() {
        let deltas = [1u8, 0];
        assert_eq!(unapplied_rotation_in(&[0, 1], |i| deltas[i]), 1);
        assert_eq!(
            unapplied_rotation_notice(1),
            "1 photo has unapplied rotation — Apply rotations first if you want it to travel."
        );
    }
}

#[cfg(test)]
mod cloud_notice_tests {
    use super::*;

    #[test]
    fn none_when_no_marked_shot_is_a_placeholder() {
        // Picks + a reject exist, but none are cloud placeholders → 0, and the notice hides.
        let marks = [MARK_FLAG, MARK_FLAG, MARK_REJECT];
        assert_eq!(cloud_placeholder_picks(&marks, MARK_FLAG, |_| false), 0);
        assert_eq!(cloud_placeholder_picks(&marks, MARK_REJECT, |_| false), 0);
        assert_eq!(cloud_download_notice(0), "");
    }

    #[test]
    fn counts_only_marked_placeholders_for_the_given_bit() {
        // idx0 pick+cloud → counts for MARK_FLAG; idx1 pick+local → no; idx2 reject+cloud → counts only
        // for MARK_REJECT. The two ops therefore see different counts over the same folder.
        let marks = [MARK_FLAG, MARK_FLAG, MARK_REJECT];
        let cloud = [true, false, true];
        assert_eq!(cloud_placeholder_picks(&marks, MARK_FLAG, |i| cloud[i]), 1);
        assert_eq!(cloud_placeholder_picks(&marks, MARK_REJECT, |i| cloud[i]), 1);
    }

    #[test]
    fn singular_and_plural_wording() {
        assert_eq!(cloud_download_notice(1), "1 cloud-only file will be downloaded by this operation.");
        assert_eq!(cloud_download_notice(3), "3 cloud-only files will be downloaded by this operation.");
    }
}
