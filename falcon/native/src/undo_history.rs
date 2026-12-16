//! Undo and redo: the undo entries and stack, the sentences an undo shows, the undo arm and pill, and whether Ctrl+Z
//! waits for a photo still landing. Also the close and open-edge decisions, the folder filters reset on a new folder,
//! and the delete-recovery offer.
use super::*;

/// One reversible edit. `Cull` restores a shot's prior rating + mark; `Rot` (v0.8.0) restores a
/// shot's prior manual rotation delta (by NAME — the durable key — plus the idx it had when pushed,
/// for the jump + cache invalidation). One interleaved stack so Ctrl+Z walks edits in real order.
pub(crate) enum UndoEntry {
    Cull { id: crate::identity::ShotId, rating: i32, mark: u8 },
    Rot { name: String, id: crate::identity::ShotId, delta: u8 },
    /// v0.8.129 (W1-0) -- ONE reversible BULK edit over N shots: the prior (rating, mark) of every
    /// shot the operation touched, plus the VERB the revert sentence names ("Flag", "Reject",
    /// "Rating"). One entry = one cap slot through the SHARED `push_undo_bulk`, so a 300-photo bulk
    /// flag can never flood the 500-entry stack and can never need 300 Ctrl+Z presses.
    ///
    /// ADDRESSED BY EACH PHOTO'S ID, SO A LIST CHANGE MOVES NOTHING. Like `Cull` this entry carries
    /// no generation and no name: each member is the photo's `ShotId`, which the photo keeps
    /// wherever it stands, so a re-sort or a delete leaves the entry as it is. Keeping prepared
    /// work (2 November): the stack survives a same-folder rescan, and what stops `Bulk` being a
    /// mass mis-write is `photo_open::prune_history`, which drops every member whose photo did not
    /// land as the same photo, in the same `apply_scan` call as the list swap. When the carry is
    /// refused, `apply_scan` wipes the stack as it always did, so no entry survives a landing that
    /// carries nothing, although every id may still be in the list. Stated here, at the enum,
    /// because this is the only place a reader of a future change to that is guaranteed to look.
    ///
    /// A group keeps its other members when one leaves (Delete round, R8): rate 12, delete one of them,
    /// and Ctrl+Z brings that one back first, because the delete is newer, with its member back in the
    /// group, so the next press takes back all 12. The sentence counts what the walk restored, so a
    /// group that has lost a member for good says 11.
    // WAVE 1 SHIPS THE ENTRY, WAVE 2 PRODUCES IT: the pop arms (transfers.rs on_undo / on_redo) and the
    // unit table exercise it now; `push_undo_bulk`'s callers are the bulk flag / reject / rate
    // operations, which land next round. The allow goes away with them.
    Bulk { edits: Vec<(crate::identity::ShotId, i32, u8)>, verb: &'static str },
    /// v1.0.0-rc (queue item 27, sheet 2.1 B2 b, OWNER RULING) — ONE reversible ROTATION over N
    /// shots: `(name, id, PRIOR delta)` per turned shot. The rotation twin of [`UndoEntry::Bulk`],
    /// and it exists for the ruling's own words — *"one Undo for the batch"*: a batch that pushed one
    /// [`UndoEntry::Rot`] per shot would need N presses of Ctrl+Z and could fill the 500-entry cap
    /// from a single gesture.
    ///
    /// NAME-ADDRESSED, like `Rot` and unlike `Bulk`, because a rotation delta IS keyed by name in
    /// [`RotState`] — the photo's id rides along so the step follows its photo across a landing and
    /// the caches of that shot can be invalidated where it stands.
    ///
    /// **DROPPED WHOLE, NEVER IN PART.** All three prunes that drop a `Rot` — `rebase_only` (the
    /// rotation was APPLIED to the file), `on_discard_rotations` (every delta cleared) and the tick's
    /// proven-animated sweep (a GIF's frozen delta cleared) — drop a `BulkRot` if ANY of its names is
    /// in the applied/cleared set. A half-revertible batch is the L43 class in miniature: a Ctrl+Z
    /// that restores three of five turns leaves a state the user never created and cannot name, and
    /// there is no second press that finishes the job. Stated HERE, at the enum, because this is the
    /// one place a reader of a future fourth prune is guaranteed to look. A photo LEAVING the list is
    /// not one of these prunes: its turn hasn't been written anywhere, and the group keeps its other
    /// members (`photo_open::prune_history`, `park_steps`).
    ///
    /// v1.0.0-rc TAIL (skeptic R2): and HELD, at last, by
    /// `multiselect_menu_tests::the_three_bulkrot_prunes_drop_the_batch_whole` (selection_bulk_tests.rs) — the rule shipped
    /// with this note and no falsifier, and all three prunes could be neutered with the whole suite
    /// green. A fourth prune belongs in that row on the day it is written.
    BulkRot { turns: Vec<(String, crate::identity::ShotId, u8)> },
}
/// v0.8.186 (U1) — **THE SEQUENCE STAMP: one act, one number, one history.**
///
/// Falcon's reversible history is not one stack. It is this stack (cull + rotation + bulk) plus
/// the deletes and moves that live outside it ([`FileHistory`]; one slot each until the Delete
/// round) — because both of those ops end in a re-scan.
/// v0.8.37's A2 rule ordered the stack against the delete record by a PROXY:
/// *"an empty stack + a live delete record means the delete is the latest reversible action"* —
/// true back then because the delete's own re-scan emptied the stack. Keeping prepared work
/// (2 November): a same-folder re-scan now keeps the stack by file, with these stamps unchanged,
/// so Recover still comes first and the older stars follow it.
///
/// THE PROXY CANNOT ORDER THE TWO RECORDS AGAINST EACH OTHER, and v0.8.186 puts moves on Ctrl+Z,
/// so it now has to. "Delete a photo, then Move rejected" and "Move rejected, then delete a
/// photo" are both reachable, both end with an empty stack, and both leave BOTH records live in
/// the same folder. The proxy answers "the delete" to both, so after delete → move → Ctrl+Z the
/// app would recover the DELETE: a reversal the photographer did not ask for, of an op two
/// steps back, while the thing they just did stayed done.
///
/// So every undoable act takes a stamp off ONE monotonic counter (`main.rs::next_act_seq`) and
/// the histories (these three, and the Library's marking actions, `library_marks.rs`, stage 5) are
/// ordered by comparing stamps — A2's "most-recent undoable op"
/// implemented exactly rather than approximated (see [`undo_arm`]). The counter lives in `main`,
/// NOT in this struct: `apply_scan` replaces the whole `UndoRedo` at a folder change, and a counter reset there
/// would let a fresh post-scan edit claim a LOWER number than the delete record that survived
/// the scan — the records are deliberately not cleared by it.
pub(crate) struct Act {
    /// The stamp: monotonic across the session, never re-used, never reset.
    pub(crate) seq: u64,
    pub(crate) entry: UndoEntry,
}

/// Undo + redo stacks (interleaved cull + rotation edits). Cleared on folder swap, kept by file
/// across a same-folder rescan (`photo_open::prune_history`).
#[derive(Default)]
pub(crate) struct UndoRedo {
    pub(crate) undo: Vec<Act>,
    pub(crate) redo: Vec<Act>,
}

impl UndoRedo {
    /// The file now contains this turn. Remove its stamped history entry on both branches.
    /// A grouped turn is one reversible action, so applying any member retires the whole action.
    pub(crate) fn forget_applied_turns(&mut self, applied: impl Fn(&str, crate::identity::ShotId) -> bool) {
        let keep = |act: &Act| match &act.entry {
            UndoEntry::Rot { name, id, .. } => !applied(name, *id),
            UndoEntry::BulkRot { turns } => !turns.iter().any(|(name, id, _)| applied(name, *id)),
            _ => true,
        };
        self.undo.retain(keep);
        self.redo.retain(keep);
    }

    /// v0.8.186 (U1): the stamp of the act Ctrl+Z would pop (`None` = nothing on the stack) —
    /// the stack's candidate in [`undo_arm`]'s race.
    pub(crate) fn top_seq(&self) -> Option<u64> {
        self.undo.last().map(|a| a.seq)
    }
    /// v0.8.186 (U3): the stamp of the act Ctrl+Y would re-apply. An undone act KEEPS its stamp
    /// when it moves to the redo branch, because the number identifies the ACT and not the slot
    /// it is parked in — which is what lets the events row that act raised still be found by seq
    /// once it is on the redo side (the light rim's target).
    pub(crate) fn redo_top_seq(&self) -> Option<u64> {
        self.redo.last().map(|a| a.seq)
    }
}

pub(crate) fn push_undo(us: &RefCell<UndoRedo>, seq: u64, id: crate::identity::ShotId, r: i32, m: u8) {
    let mut s = us.borrow_mut();
    s.redo.clear(); // a fresh edit invalidates the redo branch
    s.undo.push(Act { seq, entry: UndoEntry::Cull { id, rating: r, mark: m } });
    if s.undo.len() > 500 {
        s.undo.remove(0);
    }
}
/// v0.8.129 (W1-0): push ONE grouped bulk edit. Same stack, same 500 cap, same redo-invalidation as
/// every other push -- the only difference is that N shots ride in one slot. An EMPTY edit list is
/// dropped: a bulk operation that changed nothing must not consume a slot or invalidate the redo
/// branch (the `*slot != newm` discipline the single-shot writers already keep).
pub(crate) fn push_undo_bulk(
    us: &RefCell<UndoRedo>,
    seq: u64,
    edits: Vec<(crate::identity::ShotId, i32, u8)>,
    verb: &'static str,
) {
    if edits.is_empty() {
        return;
    }
    let mut s = us.borrow_mut();
    s.redo.clear();
    s.undo.push(Act { seq, entry: UndoEntry::Bulk { edits, verb } });
    if s.undo.len() > 500 {
        s.undo.remove(0);
    }
}

/// v1.0.0-rc (queue item 27, sheet 2.1 B2 b): push ONE grouped ROTATION. [`push_undo_bulk`]'s twin,
/// term for term — same stack, same 500 cap, same redo invalidation, same empty-list drop (a batch
/// that turned nothing must not consume a slot or kill the redo branch).
pub(crate) fn push_undo_bulk_rot(us: &RefCell<UndoRedo>, seq: u64, turns: Vec<(String, crate::identity::ShotId, u8)>) {
    if turns.is_empty() {
        return;
    }
    let mut s = us.borrow_mut();
    s.redo.clear();
    s.undo.push(Act { seq, entry: UndoEntry::BulkRot { turns } });
    if s.undo.len() > 500 {
        s.undo.remove(0);
    }
}

/// v1.0.0-rc TAIL (queue item 27, skeptic R2) — **THE TWO INLINE PRUNE PREDICATES, MADE REACHABLE.**
///
/// `on_discard_rotations` and the tick's proven-animated sweep each spelled their `BulkRot` term as
/// a `matches!` or a closure over `&Act` INSIDE `main.rs`, where no row can call it — and that is
/// exactly how all three prunes came to ship with no falsifier at all: neutering every one of them
/// left the whole `falcon-native` suite green (1 060 / 0 / 3, measured). A predicate a test cannot
/// reach is a predicate nothing holds, so both live here now, the two sites call them, and
/// `multiselect_menu_tests::the_three_bulkrot_prunes_drop_the_batch_whole` (selection_bulk_tests.rs) drives all
/// three (L28).
///
/// This one is `on_discard_rotations`' term: EVERY rotation act goes, single or grouped, because
/// every delta one could restore has just been cleared. It is a predicate rather than a stack clear
/// because CULL history survives that op — which is the half a row can falsify.
pub(crate) fn act_is_a_rotation(a: &Act) -> bool {
    matches!(&a.entry, UndoEntry::Rot { .. } | UndoEntry::BulkRot { .. })
}

/// v1.0.0-rc TAIL (queue item 27, skeptic R2) — the tick's proven-animated term: does this act hold
/// a turn for THIS shot? A grouped rotation that holds the name ANYWHERE is dropped WHOLE by the
/// caller's `retain`, never trimmed to the turns it does not name — see [`UndoEntry::BulkRot`], and
/// note that `rebase_only`'s own prune answers the same question over a SET of names.
pub(crate) fn act_turns_name(a: &Act, name: &str) -> bool {
    match &a.entry {
        UndoEntry::Rot { name: n, .. } => n.as_str() == name,
        UndoEntry::BulkRot { turns } => turns.iter().any(|(n, _, _)| n.as_str() == name),
        _ => false,
    }
}

/// v0.8.129 (W1-0): the ONE sentence a grouped revert / re-apply prints -- with an HONEST applied
/// count. A photo that is not in the list when the entry pops (it cannot happen while
/// `photo_open::prune_history` prunes the stack, but the walk is written not to depend on that) is skipped and SAID, rather
/// than counted as done. Pure -> table-tested.
///
/// Language packs (round 2): `verb` (the bulk family — "Rating", "Clear", "Flag", "Reject",
/// "Rotation") and `action` ("reverted" / "re-applied") are English ids, so together they pick one
/// whole counted message; an unknown pair keeps the composed English. The partial form counts the
/// TOTAL ("of 9 photos"), which is the noun's count. [`bulk_edit_sentence_english`] is the log's.
pub(crate) fn bulk_edit_sentence(verb: &str, action: &str, applied: usize, total: usize) -> String {
    let missing = total.saturating_sub(applied);
    if applied == total {
        match (verb, action) {
            ("Rating", "reverted") => tr_plural!(applied, "Rating reverted on {n} photo", "Rating reverted on {n} photos"),
            ("Clear", "reverted") => tr_plural!(applied, "Clear reverted on {n} photo", "Clear reverted on {n} photos"),
            ("Flag", "reverted") => tr_plural!(applied, "Flag reverted on {n} photo", "Flag reverted on {n} photos"),
            ("Reject", "reverted") => tr_plural!(applied, "Reject reverted on {n} photo", "Reject reverted on {n} photos"),
            ("Rotation", "reverted") => tr_plural!(applied, "Rotation reverted on {n} photo", "Rotation reverted on {n} photos"),
            ("Rating", "re-applied") => tr_plural!(applied, "Rating re-applied on {n} photo", "Rating re-applied on {n} photos"),
            ("Clear", "re-applied") => tr_plural!(applied, "Clear re-applied on {n} photo", "Clear re-applied on {n} photos"),
            ("Flag", "re-applied") => tr_plural!(applied, "Flag re-applied on {n} photo", "Flag re-applied on {n} photos"),
            ("Reject", "re-applied") => tr_plural!(applied, "Reject re-applied on {n} photo", "Reject re-applied on {n} photos"),
            ("Rotation", "re-applied") => {
                tr_plural!(applied, "Rotation re-applied on {n} photo", "Rotation re-applied on {n} photos")
            }
            _ => bulk_edit_sentence_english(verb, action, applied, total),
        }
    } else {
        match (verb, action) {
            ("Rating", "reverted") => tr_plural!(total, "Rating reverted on {applied} of {n} photos ({missing} no longer in this folder)", "Rating reverted on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            ("Clear", "reverted") => tr_plural!(total, "Clear reverted on {applied} of {n} photos ({missing} no longer in this folder)", "Clear reverted on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            ("Flag", "reverted") => tr_plural!(total, "Flag reverted on {applied} of {n} photos ({missing} no longer in this folder)", "Flag reverted on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            ("Reject", "reverted") => tr_plural!(total, "Reject reverted on {applied} of {n} photos ({missing} no longer in this folder)", "Reject reverted on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            ("Rotation", "reverted") => tr_plural!(total, "Rotation reverted on {applied} of {n} photos ({missing} no longer in this folder)", "Rotation reverted on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            ("Rating", "re-applied") => tr_plural!(total, "Rating re-applied on {applied} of {n} photos ({missing} no longer in this folder)", "Rating re-applied on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            ("Clear", "re-applied") => tr_plural!(total, "Clear re-applied on {applied} of {n} photos ({missing} no longer in this folder)", "Clear re-applied on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            ("Flag", "re-applied") => tr_plural!(total, "Flag re-applied on {applied} of {n} photos ({missing} no longer in this folder)", "Flag re-applied on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            ("Reject", "re-applied") => tr_plural!(total, "Reject re-applied on {applied} of {n} photos ({missing} no longer in this folder)", "Reject re-applied on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            ("Rotation", "re-applied") => tr_plural!(total, "Rotation re-applied on {applied} of {n} photos ({missing} no longer in this folder)", "Rotation re-applied on {applied} of {n} photos ({missing} no longer in this folder)", applied = applied, missing = missing),
            _ => bulk_edit_sentence_english(verb, action, applied, total),
        }
    }
}

/// The English sentence of [`bulk_edit_sentence`], for the bulk-undo / bulk-redo log lines.
pub(crate) fn bulk_edit_sentence_english(verb: &str, action: &str, applied: usize, total: usize) -> String {
    let noun = if applied == 1 { "photo" } else { "photos" };
    if applied == total {
        format!("{verb} {action} on {applied} {noun}")
    } else {
        format!(
            "{verb} {action} on {applied} of {total} photos ({} no longer in this folder)",
            total - applied
        )
    }
}

/// Language packs (round 2): the compare-Held sentence of `show_or_say` — "Rating restored on
/// HWU_1234 — not shown while both halves are pinned". `what` is the caller's English id (the log
/// line names it in English), so it only picks the whole message; an unknown `what` keeps the
/// composed English.
pub(crate) fn not_shown_while_pinned(what: &str, name: &str) -> String {
    match what {
        "Rating restored" => {
            tr_format!("Rating restored on {photo} — not shown while both halves are pinned", photo = name)
        }
        "Rotation restored" => {
            tr_format!("Rotation restored on {photo} — not shown while both halves are pinned", photo = name)
        }
        "Rating re-applied" => {
            tr_format!("Rating re-applied on {photo} — not shown while both halves are pinned", photo = name)
        }
        "Rotation re-applied" => {
            tr_format!("Rotation re-applied on {photo} — not shown while both halves are pinned", photo = name)
        }
        "Next unrated found" => {
            tr_format!("Next unrated found on {photo} — not shown while both halves are pinned", photo = name)
        }
        _ => format!("{what} on {name} — not shown while both halves are pinned"),
    }
}

/// v0.8.0: push a rotation edit (prior delta, by name and the photo's id) onto the same bounded undo stack.
pub(crate) fn push_undo_rot(us: &RefCell<UndoRedo>, seq: u64, name: &str, id: crate::identity::ShotId, prev_delta: u8) {
    let mut s = us.borrow_mut();
    s.redo.clear();
    s.undo.push(Act { seq, entry: UndoEntry::Rot { name: name.to_string(), id, delta: prev_delta & 3 } });
    if s.undo.len() > 500 {
        s.undo.remove(0);
    }
}
/// Reflect a shot's rating + mark into the UI properties (current-shot star/flag/reject).
pub(crate) fn sync_cull_ui(a: &MainWindow, rating: i32, mark: u8) {
    a.set_rating(rating);
    a.set_flagged(mark & MARK_FLAG != 0);
    a.set_rejected(mark & MARK_REJECT != 0);
}

/// v0.8.121 (Round-B fix F2/F23i = audit A2/A6): what a close request should DO, as a pure
/// decision — the ordering bug this fixes was invisible because it lived inside a Slint callback the
/// rig cannot install.
///
/// The rule the old code broke: EXACTLY ONE disposition quits, and the staged-edit reverts (BASIC
/// SHORTCUTS, the export preset editor) belong to that one alone. Running them above the two
/// refusing exits threw away a rebind the user was still making, on a gesture the app itself then
/// refused, and logged "(Cancel semantics)" for a cancel nobody issued.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum CloseAction {
    /// The close proceeds — and this is the ONLY disposition that may revert a staged edit.
    Quit,
    /// Unapplied rotations, nothing in the way: raise the reminder. The app stays open.
    RaiseReminder,
    /// Unapplied rotations behind a scrim-bearing modal: refuse, defer the reminder (never stack a
    /// second scrim), and say so.
    DeferForModal,
}

/// Pure — table-tested. `reminder_open` means the reminder is ALREADY up, i.e. this is the second ×,
/// which the reminder's own contract treats as acknowledge-and-quit.
pub(crate) fn close_request_action(
    reminder_open: bool,
    rotations_pending: bool,
    modal_blocking: bool,
) -> CloseAction {
    if reminder_open || !rotations_pending {
        return CloseAction::Quit;
    }
    if modal_blocking {
        return CloseAction::DeferForModal;
    }
    CloseAction::RaiseReminder
}

/// The Empty-→Bin confirm's own RISING edge (Round-B fix F9 = audit A14).
///
/// The dialog opens through Rust's door (`on_empty_rejected_ask`, `confirm_dialog::ask`) with the
/// count of `./Rejected` the last panel, operation or folder edge probed, and nothing bumps the folder
/// generation when Explorer, a card ingest or a sync client writes into ./Rejected while the panel
/// sits open; so the open's edge probes again, and the dialog's live step carries the fresh count into
/// its big red magnitude. A RISING edge and not "the dialog is open": the probe is a `read_dir`, and
/// this runs in the tick, so an is-open test would put a disk read on every frame the dialog is up.
/// Pure — unit-tested.
pub(crate) fn confirm_open_edge(kind_now: i32, kind_last: i32, kind: i32) -> bool {
    kind_now == kind && kind_last != kind
}

/// v0.8.123 (I1a) — THE PER-FOLDER RESET OF THE SELECTION PANEL'S TWO FILTERS.
///
/// The owner's report was "the Selection panel is always empty", and this is its root: `apply_scan`
/// re-seeds every other piece of per-folder panel state — ratings, marks, moved-out entries, the
/// tile-number plan, the thumb caches, the rotation state — and re-seeded NEITHER filter. A digit
/// chosen in folder A therefore stayed lit and silently filtered every folder opened after it, with
/// nothing on screen to contradict it: the mode pills and the Rated count are WHOLE-FOLDER totals,
/// so they kept showing real numbers over a grid that could only be empty.
///
/// It is ONE body rather than three lines at the call site because the three writes must not be
/// separable: the tile predicate reads the MODE from a Rust `Cell` (`review_selection::step_selection`'s
/// `filter_mode`) and the DIGIT from a Slint property, and the investigation flagged exactly that
/// split as the structural hazard — one of the two reset without the other is a state no click can
/// produce and no reader expects. The `-1` / `0` pair is "no rating filter, Reviewed", i.e. the
/// state a fresh launch has.
///
/// THE CALL SITE IS THE POINT: `apply_scan`, beside its unconditional `sel_gen` bump — the folder
/// chokepoint every open / drop / argv / re-sort / delete-recover / move re-scan passes through. Not
/// the panel's open handler: the panel is commonly ALREADY OPEN across a swap (the owner's case), and
/// the filter belongs to the folder being culled, not to the act of opening the panel. v0.8.124 (R1)
/// puts a gate in front of it — see [`reset_folder_filters_on_scan`], which is what `apply_scan`
/// calls now. This body stays unconditional: it is the ACT, not the decision.
///
/// FALSIFIER (L28): drop either write and the rig row's corresponding assert reddens; drop the `fm`
/// Cell write alone and the row still reddens on the MODE, which is the half a Slint-only reset
/// would have missed.
pub(crate) fn reset_folder_filters(a: &crate::ui::MainWindow, fm: &std::cell::Cell<i32>) {
    fm.set(0);
    a.set_filter_mode(0);
    a.set_sel_rating_filter(-1);
}

/// v0.8.124 (R1 + R9, the v0.8.123 audit) — DOES **THIS** SCAN RESET THE PANEL'S FILTERS?
///
/// I1a hung the reset on `apply_scan` with no folder test at all, and `apply_scan` is not only the
/// folder-swap path: a same-folder landing (id == 0) re-enters it for every post-op rescan — a delete, a
/// move-rejects, an undo-move, a recover, and every sort pick. So a photographer who filtered the
/// Selection panel to "Rejects" or to "rated exactly 2" and then pressed delete on one tile had his
/// filter silently thrown away, mid-cull, on every single op. The fix is the discriminator the
/// neighbouring panel-state restore already uses ([`LastScannedDir::opens_new_folder`]) — one
/// instrument, one precedent, read BEFORE the scan tail records this folder so it still describes the
/// PREVIOUS scan.
///
/// THE DELIBERATE CONSEQUENCE, stated rather than discovered later: a same-folder RE-OPEN through the
/// picker or a drag-drop of the folder you are already in now KEEPS the filter. `begin_reload` routes
/// that to a same-folder rescan, so it is indistinguishable from a post-op rescan here. That is the
/// panel_min precedent's own ruling in the block above ("a SAME-FOLDER rescan still skips the restore
/// entirely — the live UI already reflects the user's state"), applied to the two filters.
///
/// Boot is unaffected: an empty `LastScannedDir` answers `opens_new_folder == true`, so the reset
/// runs, and the filters are at their defaults anyway.
///
/// Returns whether it reset, so the call site can say which of the two things it did in the log.
///
/// FALSIFIER (L28): drop the `!same_folder` gate and the SAME-FOLDER block of the rig row reddens (a
/// live "rated exactly 2" is wiped by a re-sort); drop the [`reset_folder_filters`] call and the
/// CROSS-FOLDER block reddens (the owner's original bug returns); invert the gate and both redden.
/// (v0.8.132: the rig row passes the boolean its caller computes now — the same two directions
/// through the same body; what moved out is only WHERE the question gets asked.)
pub(crate) fn reset_folder_filters_on_scan(
    a: &crate::ui::MainWindow,
    fm: &std::cell::Cell<i32>,
    // v0.8.132 (J16 (f)): the ANSWER, not the instrument. `apply_scan` asked
    // `last_scanned_dir.opens_new_folder(...)` three separate times inside one arm — the selection
    // carry, the folder-attrs merge, and this — each with its own paragraph explaining that it has
    // to be read BEFORE the scan tail records the folder. Three copies of one precondition is three
    // chances to drift one of them past the record. The arm computes it once now and hands it in.
    same_folder: bool,
) -> bool {
    if !same_folder {
        reset_folder_filters(a, fm);
    }
    !same_folder
}

/// v0.8.123 (I1d): the Selection panel's MODE arm, as ONE expression.
///
/// It is the `mode_ok` half of `review_selection::step_selection`'s `matches` closure, moved out verbatim so the new
/// per-digit histogram can ask the same question the tile feed asks. That histogram exists to make a
/// digit chip inert when nothing in the CURRENT mode carries that rating (L15/L21: a lit control must
/// never build an empty view), which means it has to agree with the tile feed EXACTLY — a second,
/// hand-written copy of these five arms is precisely the divergence class this codebase has spent
/// three rounds closing. The closure keeps its own rating-VALUE term (`ratingf`); only the mode arm
/// is shared, because only the mode arm is what the histogram buckets over.
///
/// 0 Reviewed (touched) / 1 Picks / 2 Rejects / 3 Rated / 4 Rotated (v0.8.0) / 5 Selected
/// (v0.8.129 -- the hidden transient category; `selected` is the SelectSet's membership answer for
/// this shot, passed in because the set is not part of the per-shot payload). Untouched shots are
/// never shown in this panel.
///
/// v0.8.129 NOTE on the catch-all: the final arm is `_ =>` (Reviewed), so before mode 5 had an arm
/// of its own the hidden category would have rendered SILENTLY as Reviewed. The unknown-mode assert
/// in the table below pins the catch-all and is EXTENDED, not broken, by the new arm.
///
/// FALSIFIER (L28), stated honestly in v0.8.124 (N27) — THE UNIT TABLE IS THE ONLY FALSIFIER.
/// Change any arm and the mode table below fails. It does NOT redden "the panel's own rig rows":
/// `review_selection::step_selection` is never invoked by a test, and the dchip rig rows write `dchip-counts` by hand
/// and so are blind to the histogram's predicate. What the extraction buys is that the chip and the
/// grid ask ONE function — agreement by construction, not by test — which is a real property but a
/// different one, and the v0.8.123 wording claimed a second independent guard that does not exist.
#[inline]
pub(crate) fn sel_mode_ok(filt: i32, r: i32, mk: u8, rotated: bool, selected: bool) -> bool {
    match filt {
        1 => mk & MARK_FLAG != 0,
        2 => mk & MARK_REJECT != 0,
        3 => r >= 1,
        4 => rotated,
        5 => selected,
        _ => r >= 1 || mk & (MARK_FLAG | MARK_REJECT) != 0,
    }
}

/// v0.8.121 (Round-B fix F14 = audit Y6): reconcile the rating-digit filter with a NEW filter mode.
///
/// Mode 3 ("★ Rated") is `r >= 1` and the 0 digit ANDs `r == 0` — together an empty set for every
/// shot in every folder, with a lit gold pill and a lit blue chip both claiming a filter. Y59
/// guarded the digit chip's click, which left the other ordering (digit 0 first, then the pill)
/// wide open. Living here means every invoker of `set-filter` is covered by construction — the L21
/// mirror in the shared body rather than on one caller. Deliberately narrow: mode 1 and mode 2 with
/// digit 0 are the coherent "unrated picks / unrated rejects" intents and are untouched. Pure.
///
/// (v0.8.124, N6/N31: this block was orphaned onto `reset_folder_filters` when I1a's two functions
/// were inserted between it and its body — `cargo doc` and every editor hover then rendered F14's
/// rationale as the documentation of the per-folder RESET, which has nothing to do with
/// `set-filter`. Moved back; no code change.)
pub(crate) fn reconcile_rating_filter(new_mode: i32, rating_filter: i32) -> i32 {
    if new_mode == 3 && rating_filter == 0 {
        -1
    } else {
        rating_filter
    }
}

/// v0.8.122 (M6 = the v0.8.121 verify's S3 finding): **is the delete-recovery offer live?** — ONE
/// rule, read by the events row's `can-recover` pill AND by `on_recover_delete`'s own guard.
///
/// The files go back to `record_dir`, so a recovery is only meaningful while that folder is the one
/// on screen. F20 moved the PILL onto the SCAN domain's folder (`scanned_dir` — "the last folder a
/// scan landed on") because `cur_dir` is deliberately the photos-only next-launch memory and does
/// not move on a photo-less landing; the HANDLER was left reading `cur_dir`. The two then
/// disagreed in exactly the case F20 was about: delete in A → open a photo-less B → the pill
/// correctly hides, but Ctrl+Z (which does not go through the pill) still saw `cur_dir == A`,
/// restored into A and RELOADED the folder the user had just left, silently. L21/L26: the remote
/// surface's enablement and the handler's guard are the same predicate, so they cannot drift again.
///
/// An EMPTY scanned folder is never a match — that IS the photo-less landing, and the both-empty
/// degenerate case must not read as agreement. Pure — unit-tested.
pub(crate) fn recover_offer_live(record_dir: &str, scanned_dir: &str) -> bool {
    !scanned_dir.is_empty() && record_dir == scanned_dir
}

/// v0.8.184 (fix wave W1, review RED): **where a one-sentence edit result has to GO.**
///
/// The toast card is a hard 320px pinned 3px from the window's right edge at y = 47
/// (main_window.slint `toastcard`). The events panel is 360px pinned 3px from the SAME edge at
/// y = 3, and it is declared LATER in the same parent — so while it is open it paints straight
/// over the card. Every sentence raised behind it is invisible, and the linger still burns.
///
/// That was survivable while the only invokers of the cull-history handlers were the chords,
/// because `notif-open` rides `popup-open` and the chords are swallowed under it. v0.8.184's
/// Events-header pills are the FIRST invokers that fire with the panel open by construction — so a
/// grouped revert ("Flag reverted on 12 photos") and the compare-Held nudge would have produced no
/// visible feedback at all, on the one surface built to show the user what happened.
///
/// The answer is the discipline `step_notifs` already keeps in operation_notices.rs (*"if the panel
/// is open the user is already seeing events — don't badge or toast over them"*), pushed down to
/// the raiser: when the panel is open the sentence becomes a PANEL ROW instead of a toast, which
/// is the same channel, in the surface the user is looking at, and persists instead of expiring.
///
/// Pure and enum-valued rather than a bare bool so the dispatch is a `match` with no third
/// behaviour available to it — the two arms are the whole contract. Unit-tested.
/// The two channels a one-sentence edit result can take. See `edit_say_route` above for which
/// one applies when, and `operation_notices::say_edit_result` for the dispatch that consumes it.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum EditSay {
    /// The events panel is closed: raise the transient toast, exactly as before this fix.
    Toast,
    /// The events panel is OPEN and covering the card: push the same sentence as an events row.
    PanelRow,
}

pub(crate) fn edit_say_route(notif_open: bool) -> EditSay {
    if notif_open {
        EditSay::PanelRow
    } else {
        EditSay::Toast
    }
}

/// v0.8.186 (U1) — **is the MOVE record still reversible?** The move's folder tag is its
/// correctness anchor (#11): the pairs name absolute paths in ONE shoot folder, so the undo is
/// meaningful only while that folder is the open one, and an emptied pair list is nothing to undo.
///
/// ONE rule, THREE readers, which is the whole reason it is a function: the tick's `can-undo-move`
/// publish (the per-row and header pills' gate), `on_undo_move`'s own re-check, and — new this
/// round — [`undo_arm`]'s move candidate. The three used to be three hand-copies of `!p.is_empty()
/// && *f == *cur_dir`; adding a fourth reader is exactly how L21/L26 defects start. Pure.
///
/// 1.1.x (safety round R2): the open folder is `scanned_dir`, the folder ON SCREEN, not `cur_dir`
/// (the last folder that had photos, kept for next-launch memory). An empty landing or a plain
/// launch leaves `cur_dir` on the previous folder, so keying here on it offered — and performed —
/// an Undo move in a folder the user had left. Every reader passes `scanned_dir` now.
pub(crate) fn move_undo_live(folder_tag: &str, pairs: usize, scanned_dir: &str) -> bool {
    pairs > 0 && folder_tag == scanned_dir
}

/// v0.8.186 (U1) — **WHICH HISTORY Ctrl+Z REACHES**, and the stamp of the act it would reverse.
///
/// The three candidates are the cull stack's top, the delete record and the move record; the
/// caller passes each one's stamp *only if it is live* (the stack's own `top_seq`, the delete
/// record through `recover_offer_live`, the move record through [`move_undo_live`]), so this
/// function is pure recency and nothing else. NEWEST WINS. Ties are impossible — the stamps come
/// off one monotonic counter and no two acts share a number — and the `>` comparisons below make
/// the total order explicit rather than relying on a `max_by_key` tie rule nobody can name.
///
/// `None` means NOTHING IS REVERSIBLE. It does not mean "do nothing": `on_undo` keeps v0.8.37's
/// cross-folder nudge as an explicit last arm (a delete record that exists but is not offerable
/// still answers a keypress with the honest "another folder" sentence). That arm is deliberately
/// NOT a candidate here, because [`cull_undo_armed`] is `is_some()` on this result and a visible
/// control must never be lit for an action that can only refuse (L15/L21 — the v0.8.184 ruling).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum UndoArm {
    /// Pop the cull/rotation/bulk stack.
    Stack(u64),
    /// Recover the recycled files (`on_recover_delete`) — no redo, by design.
    Delete(u64),
    /// Move the recorded files back out of ./Rejected (`on_undo_move`) — no redo, by design.
    Move(u64),
}

impl UndoArm {
    /// The stamp of the act this arm would reverse — the key the linkage rims match rows on (U3).
    pub(crate) fn seq(self) -> u64 {
        match self {
            UndoArm::Stack(s) | UndoArm::Delete(s) | UndoArm::Move(s) => s,
        }
    }
}

pub(crate) fn undo_arm(
    stack_top: Option<u64>,
    delete_live: Option<u64>,
    move_live: Option<u64>,
) -> Option<UndoArm> {
    let mut best: Option<UndoArm> = None;
    for cand in [
        stack_top.map(UndoArm::Stack),
        delete_live.map(UndoArm::Delete),
        move_live.map(UndoArm::Move),
    ]
    .into_iter()
    .flatten()
    {
        if best.is_none_or(|b| cand.seq() > b.seq()) {
            best = Some(cand);
        }
    }
    best
}

/// v0.8.186 (U1) — **THE ONE ANSWER BOTH SIDES READ**: the folder gates, then the recency race.
///
/// `on_undo` DISPATCHES on this and the tick PUBLISHES from it (enablement, the pill label, the
/// rim target), so the lit control and the handler cannot disagree about what Ctrl+Z will do —
/// they are not two mirrors of one rule, they are one call. The gates are the shared predicates
/// the handlers themselves guard with: `recover_offer_live` for the delete record (the M6 rule)
/// and [`move_undo_live`] for the move record (#11's folder tag).
///
/// 1.1.x (safety round R2): ONE folder for both records — the folder on screen. The move arm used
/// to take a second `cur_dir` parameter, which an empty landing leaves on the previous folder.
pub(crate) fn live_undo_arm(
    undo_top: Option<u64>,
    delete_rec: Option<(&str, u64)>,
    scanned_dir: &str,
    move_rec: Option<(&str, usize, u64)>,
) -> Option<UndoArm> {
    undo_arm(
        undo_top,
        delete_rec.filter(|(d, _)| recover_offer_live(d, scanned_dir)).map(|(_, s)| s),
        move_rec.filter(|(f, p, _)| move_undo_live(f, *p, scanned_dir)).map(|(_, _, s)| s),
    )
}

/// v0.8.186 (U2) — the Undo pill's LABEL, from the arm that would fire. The owner's design: *"make
/// the undo move and undo in the same button but changes text on actual context"*. Two strings and
/// no more (the ruling): the move is the one reversal whose object is FILES ON DISK rather than a
/// mark, and saying so is what makes a single button honest (L20 — a static imperative over a
/// state-dependent dispatch is wrong in some state). Stack and Delete both read "Undo": the delete
/// arm's own confirmation names the files it restores, and "Undo delete" would promise a redo
/// symmetry that deliberately does not exist.
pub(crate) fn undo_pill_label(arm: Option<UndoArm>) -> &'static str {
    match arm {
        Some(UndoArm::Move(_)) => "Undo move",
        _ => "Undo",
    }
}

/// v0.8.186 (fix wave, review finding 5) — **the Undo control's ENABLEMENT, pre-flight.**
///
/// An armed arm is not always a performable one. The MOVE arm alone is refused while another file
/// operation holds `sel_busy` — so during a copy, an export or a move the Undo pill was fully lit,
/// labelled "Undo move", and did nothing when clicked. That is L15/L21 exactly: a visible control whose
/// click can only be refused, and the refusal was SILENT as well (fixed in the same wave, at the shared
/// body).
///
/// The other two arms are deliberately NOT gated: `on_recover_delete` never checks `sel_busy` (its job
/// joins the file queue), and the stack arms are pure in-memory edits. Gating them on `sel_busy` would
/// grey a control that would have worked. THIS ASYMMETRY IS THE POINT — the predicate mirrors which
/// handler can refuse, not a blanket "is the app busy". A running queue is no term here: a Recover or an
/// Undo move joins it, and neither is ever refused for that. Pure → table-tested.
pub(crate) fn undo_control_enabled(arm: Option<UndoArm>, op_busy: bool) -> bool {
    match arm {
        Some(UndoArm::Move(_)) => !op_busy,
        Some(_) => true,
        None => false,
    }
}

/// v0.8.186 (U3) — **the linkage row**: the index of the first events row whose stamp is `target`,
/// or −1 for "no row describes it". Published per tick for both directions (accent = will be
/// undone, light = will be redone) and read in Slint as `i == root.undo-target-row`, so the rims
/// have ONE writer and the rows carry no per-row state (L44).
///
/// −1 on `None` is the same sentinel `jump_to` uses for "no button", and it is what mounts the
/// PINNED last-action row instead (U4): a live row and the pinned row are mutually exclusive by
/// construction, because both are decided from this one number.
pub(crate) fn seq_row_index(rows: impl Iterator<Item = Option<u64>>, target: Option<u64>) -> i32 {
    let Some(t) = target else { return -1 };
    let mut rows = rows;
    rows.position(|s| s == Some(t)).map_or(-1, |i| i as i32)
}

/// v0.8.186 (U4) — **the sentence the pinned last-action row shows**, composed from the act at the
/// top of the history plus the LIVE state of what it touched.
///
/// The entry records what to RESTORE, never what happened — so the verb is the transition from the
/// recorded prior values to the live current ones, which is also why this cannot be a method on
/// `UndoEntry`. The grammar is the app's existing one, not a new one: `mark_verb` for the marks
/// (the same table `note_offscreen_edit` speaks), the single-shot rating phrasing, `{verb} — {name}`
/// with `seq_stem` as the subject (the em-dash form every one-line status uses), and
/// `bulk_done_sentence` / `bulk_rate_done` for the grouped acts — verbatim, including the "Unmarked"
/// word for a Clear, so the pinned row reads exactly like the toast the same act raises.
///
/// An EMPTY STRING means "cannot describe this honestly, mount nothing": an unnamed subject (an
/// photo no list holds, whose step `photo_open::prune_history` drops first) or an act whose values did not move. `note_offscreen_edit` keeps the
/// same rule — a sentence naming nothing is worse than no sentence.
pub(crate) fn last_act_sentence(act: &UndoEntry, subject: &str, cur_r: i32, cur_m: u8) -> String {
    match act {
        UndoEntry::Cull { rating: prev_r, mark: prev_m, .. } => {
            if subject.is_empty() {
                return String::new();
            }
            if *prev_m != cur_m {
                edit_on_subject(mark_verb(*prev_m, cur_m), subject)
            } else if *prev_r != cur_r {
                if cur_r >= 1 {
                    rated_on_subject(cur_r, subject)
                } else {
                    edit_on_subject("Rating cleared", subject)
                }
            } else {
                String::new()
            }
        }
        UndoEntry::Rot { .. } => {
            if subject.is_empty() {
                String::new()
            } else {
                edit_on_subject("Rotated", subject)
            }
        }
        // The grouped acts already speak in counts, so they carry no subject name. The DIRECTION
        // is read off the first edit's own transition (a bulk op writes one uniform change to
        // every target, so the first one names the op) rather than off the stored verb alone,
        // which records only the family — the `bulk_apply` (verb, word) table, from data.
        UndoEntry::Bulk { edits, verb } => {
            let n = edits.len();
            let Some((_, prev_r, prev_m)) = edits.first() else {
                return String::new();
            };
            match *verb {
                "Rating" if *prev_r != cur_r => bulk_rate_done(n, cur_r),
                "Clear" if *prev_m != cur_m => bulk_done_sentence("Unmarked", n),
                "Flag" if *prev_m != cur_m => bulk_done_sentence(
                    if cur_m & MARK_FLAG != 0 { "Flagged" } else { "Unflagged" },
                    n,
                ),
                "Reject" if *prev_m != cur_m => bulk_done_sentence(
                    if cur_m & MARK_REJECT != 0 { "Rejected" } else { "Un-rejected" },
                    n,
                ),
                // The first target's own values did not move (another edit put them back), or an
                // unknown verb: no direction can be read, so say nothing rather than guess.
                _ => String::new(),
            }
        }
        // v1.0.0-rc (item 27): the grouped ROTATION names a count, exactly as the grouped mark acts
        // do. There is no direction to read off the live state here and none is wanted: the pinned row
        // says what the top of the history IS, and a rotation's own direction is already spent (the
        // batch's toast said it at the time). An empty batch never reaches the stack —
        // `push_undo_bulk_rot` drops it — so the empty arm is a belt, not a state.
        UndoEntry::BulkRot { turns } => {
            if turns.is_empty() {
                String::new()
            } else {
                bulk_done_sentence("Rotated", turns.len())
            }
        }
    }
}

/// v0.8.184 (D1): **is the cull-history pair ARMED?** — the ONE rule the new Undo/Redo surfaces
/// (both context menus' rows, the Events header's pill pair) derive their `enabled` from, so a lit
/// control can never resolve to a refusal (L21/L26: enablement is derived FROM the handler's own
/// branches, never re-authored from the model's state view).
///
/// It mirrors `on_undo`'s ACTUAL branches, term for term. v0.8.184 mirrored a handler that read
/// an empty stack and a delete record; v0.8.186 (U1) replaced that ordering proxy with
/// the stamp race, so this mirrors [`undo_arm`] — LITERALLY, by calling it: armed ⇔ some arm would
/// fire. The two folder rules it applies first are the same shared predicates the handlers guard
/// with (`recover_offer_live` for the delete record, [`move_undo_live`] for the move record), so
/// the surfaces and the handlers cannot drift; the cross-check row in the unit table pins the
/// agreement in both directions.
///
/// A foreign-folder DELETE record must NOT arm these rows even though `on_undo` still answers it:
/// the chord's honest "another folder" nudge is a keyboard answer to a keyboard press, and a
/// visible control that greets a click with a refusal is the L15/L21 defect one level up. That is
/// why the nudge is not one of `undo_arm`'s candidates.
///
/// STRINGS, not `Path`s, deliberately: `recover_offer_live` — the comparison this must mirror — is
/// a string rule over the same two cells (`DeleteRecord::dir`, `scanned_dir`), and a `Path`
/// re-spelling would be a SECOND notion of folder identity, which is exactly the drift the M6 fix
/// removed. Pure → table-tested.
///
/// IT RETURNS THE ARM, not just a bool, and that is v0.8.186's structural half: the tick publishes
/// the pill's enablement, its LABEL and the rim's target row from this one answer, so a fourth
/// surface cannot be added with a fifth spelling of "is undo available". The REDO half stays a bare
/// `redo_len > 0` and is stated here rather than at the call site because it carries a contract:
/// neither record has a redo (no re-delete, no re-move), so only the stack can ever arm it.
pub(crate) fn cull_undo_armed(
    undo_top: Option<u64>,
    redo_len: usize,
    delete_rec: Option<(&str, u64)>,
    scanned_dir: &str,
    move_rec: Option<(&str, usize, u64)>,
) -> (Option<UndoArm>, bool) {
    (
        live_undo_arm(undo_top, delete_rec, scanned_dir, move_rec),
        redo_len > 0,
    )
}

/// R8: Ctrl+Z pressed while the newest thing to take back is a star on a photo that hasn't landed yet.
/// Taking the next thing instead would reach an older star on another photo, so the press waits for the
/// landing: the tick asks again after each reread. `arm` is the act the press would otherwise reach.
pub(crate) fn undo_waits_for_landing(arm: Option<UndoArm>, returning: Option<u64>) -> bool {
    returning.is_some_and(|r| arm.is_none_or(|a| r > a.seq()))
}

#[cfg(test)]
#[path = "undo_history_tests.rs"]
mod tests;
