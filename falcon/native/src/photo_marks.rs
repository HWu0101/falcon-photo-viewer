//! Stars, flags, rejects and rating sidecars.
//! Readable by others: transfers uses the existing ReviewCommands facade. Delete
//! shares the cull target, guard and bulk executor. Keyboard uses the same bulk
//! commands through Shared. The mixed settings timer uses the review flush clock
//! at its original two points.
use crate::comparison::{compare_cull_blocked, compare_cull_target};

use crate::*;

type BulkApply = dyn Fn(BulkOp, &[usize]);
type BulkRateRequest = dyn Fn(i32, bool, support::BulkArmSource);

pub(crate) struct State {
    pub(crate) commands: Rc<review_store::ReviewCommands>,
    pub(crate) cull_target: Rc<dyn Fn() -> usize>,
    pub(crate) cull_gate: Rc<dyn Fn() -> bool>,
    pub(crate) bulk_apply: Rc<BulkApply>,
    bulk_rate_request: Rc<BulkRateRequest>,
}

pub(crate) struct Inputs<'a> {
    pub(crate) review: &'a Rc<review_store::ReviewStore>,
    // borrowed from transfers until the whole file group moves
    pub(crate) undo_stack: &'a Rc<RefCell<UndoRedo>>,
    // `main()`'s loose cell
    pub(crate) act_seq: &'a Rc<Cell<u64>>,
    // the owners' own states, read here for their cells: the Review selection (`sel_gen`, `select_set`,
    // `select_gen`), comparison (`compare`, the two halves' indices and frames), folder opening's memory
    // (`cur_dir`, the live list's generation) and notices (the toast cells, the pending rows)
    pub(crate) selection: &'a review_selection::State,
    pub(crate) comparison: &'a comparison::State,
    pub(crate) folder_memory: &'a folder_opening::FolderMemory,
    pub(crate) notices: &'a operation_notices::State,
    // the photo on screen and the shared photo list (`Photos`), and render's shown record: render's `State`
    // is built inside `Shared::new`, after this, so `main()` hands in the cell it will hold
    pub(crate) current: &'a Rc<RefCell<usize>>,
    pub(crate) shown: &'a Rc<RefCell<Option<support::ShownRec>>>,
    pub(crate) len_atomic: &'a Arc<AtomicUsize>,
    pub(crate) shots: &'a Arc<Mutex<identity::LiveList>>,
}

impl State {
    pub(crate) fn new(app: &MainWindow, inputs: Inputs<'_>) -> Self {
        let Inputs {
            review, undo_stack, act_seq, selection, comparison, folder_memory, notices,
            current, shown, len_atomic, shots,
        } = inputs;
        let (sel_gen, select_set, select_gen) = (&selection.sel_gen, &selection.select_set, &selection.select_gen);
        let (compare, cmp_a_idx, cmp_b_idx) = (&comparison.compare, &comparison.cmp_a_idx, &comparison.cmp_b_idx);
        let (cmp_half_a, cmp_half_b) = (&comparison.cmp_half_a, &comparison.cmp_half_b);
        let (cur_dir, generation) = (&folder_memory.cur_dir, folder_memory.generation());
        let (toast_counts_unread, toast_left, notif_pending) = (&notices.toast_counts_unread, &notices.toast_left, &notices.pending);
        let commands = Rc::new(review_store::ReviewCommands::new(review.clone(), undo_stack.clone(), act_seq.clone(), sel_gen.clone()));
        // ── cull edits: rating (stars) + flag (pick) + reject, with Ctrl+Z undo ──
        // Each change records (index, prev_rating, prev_mark) so undo restores both dimensions.
        // Flag and reject are mutually exclusive. `sel_gen` bumps so the tick rebuilds the
        // Selection-panel list + filmstrip badges, and the periodic save persists the change.
        // G1 cull gate: a cull key is IGNORED (with a quiet, rate-limited toast) while the stage is
        // not showing the current shot in ANY form — real frame, thumb stand-in, or the placeholder
        // card (rejecting a corrupt file stays legitimate). Exact same-index check against `shown`
        // (not the ≤1-tick-lagging UI prop), so a rating can never land on a photo the user cannot
        // see during a cold landing. An empty folder falls through to the existing silent no-op.
        //
        // v0.8.125 (C1 / design-sweep O1): compare is NO LONGER EXEMPT. The exemption's stated reason
        // — "its halves have their own live feed" — was the assumption O1 disproved: the feed wrote a
        // half's pixels only when a frame existed and its name/rating/flags unconditionally, so
        // pressing 2 or x while a half was still catching up rated the shot NAMED in the label, which
        // is not the shot on screen. The compare arm asks the same question of the FOCUSED half (the
        // accent-bordered one — the rating target), reading the very record the pixels were drawn
        // from, and refuses with the SAME sentence, the same rate limit and the same log line the
        // single view uses. One gate, one grammar, two modes.
        //
        // v0.8.126 (R1 / audit N12 [RED]): the gate and the WRITE resolve the same index through ONE
        // helper now. v0.8.125 asked the FOCUSED HALF whether it had caught up and then wrote
        // `*current.borrow()`; C4 had just removed the per-tick sync that made those the same number,
        // so a rating could be certified against half B and land on a shot displayed in NEITHER half
        // and named in NEITHER pin label. Resolving the target from the half REMOVES that invariant
        // rather than re-asserting it - note `compare_cull_target` does not even take `current`.
        //
        // v0.8.126 (R2): ...and the identity carries the folder GENERATION, so a stale half record
        // left by the previous scan can never certify the new folder's pixels (see `HalfFrame`).
        //
        // v0.8.126 (judge-first f+h / audit N28 + the v0.8.121 F8 doctrine): the refusal is a TRANSIENT
        // toast now, not a logged NotifEntry - "you pressed a key that does not apply right now" is not
        // an incident, which is the rule the pin refusal already follows and the rule this one broke.
        // And in compare the sentence names THIS HALF: with one half blank under a pill and the other
        // showing a photograph, "the photo" is ambiguous and, when the ready half is the one the
        // photographer thought he was rating, actively misleading about which press was dropped.
        let cull_target: Rc<dyn Fn() -> usize> = {
            let cur = current.clone();
            let compare = compare.clone();
            let a_idx = cmp_a_idx.clone();
            let b_idx = cmp_b_idx.clone();
            let awz = app.as_weak();
            Rc::new(move || {
                if compare.get() {
                    let focus = awz.upgrade().map_or(0, |a| a.get_cmp_focus());
                    compare_cull_target(focus, a_idx.get(), b_idx.get())
                } else {
                    *cur.borrow()
                }
            })
        };
        let cull_gate = {
            let shown = shown.clone();
            let cur = current.clone();
            let compare = compare.clone();
            let len_g = len_atomic.clone();
            let half_a_g = cmp_half_a.clone();
            let half_b_g = cmp_half_b.clone();
            let a_idx_g = cmp_a_idx.clone();
            let b_idx_g = cmp_b_idx.clone();
            let gen_g = generation.clone();
            let tcu_g = toast_counts_unread.clone();
            let toast_left_g = toast_left.clone();
            let awz_g = app.as_weak();
            let toast_at: Rc<RefCell<Option<Instant>>> = Rc::new(RefCell::new(None));
            move || -> bool {
                if len_g.load(Ordering::Relaxed) == 0 {
                    return false;
                }
                let (blocked, why, sentence) = if compare.get() {
                    // `cmp-focus` is written only by Rust handlers (the swap key, the half click, the
                    // wheel's auto-focus, the retarget helper), so it is never stale here.
                    let focus = awz_g.upgrade().map_or(0, |a| a.get_cmp_focus());
                    (
                        compare_cull_blocked(
                            focus,
                            a_idx_g.get(),
                            b_idx_g.get(),
                            half_a_g.get(),
                            half_b_g.get(),
                            gen_g.load(Ordering::Relaxed),
                        ),
                        "cull key ignored: the focused compare half is still loading (G1 gate)",
                        i18n::tr("Still loading — press again when this half appears"),
                    )
                } else {
                    let c = *cur.borrow();
                    (
                        support::photo_not_on_stage(shown.borrow().as_ref().map(|(i, _, _)| *i), c),
                        "cull key ignored: current shot not on stage yet (G1 gate)",
                        i18n::tr("Still loading — press again when the photo appears"),
                    )
                };
                if blocked {
                    let now = Instant::now();
                    // v1.0.0-rc (item 30, §1.D / L29): the rate is a NAMED constant, shared with the
                    // wheel's own refusal and with every other refusal toast in this file — "the same
                    // brief toast the other refusal shows" (owner, 2.3b) is a fact of the code now,
                    // not six literals that happen to agree.
                    let recent = toast_at.borrow().is_some_and(|t| {
                        now.duration_since(t) < Duration::from_millis(support::REFUSAL_TOAST_GAP_MS)
                    });
                    if !recent {
                        *toast_at.borrow_mut() = Some(now);
                        log_event(why);
                        if let Some(a) = awz_g.upgrade() {
                            show_transient_toast(&a, &tcu_g, &toast_left_g, sentence, 10_000);
                        }
                    }
                }
                blocked
            }
        };

        // ── v0.8.130 (W2-2, spec R-B): THE ONE BULK EXECUTOR ─────────────────────────────────────
        //
        // Every bulk mark/rating in the app runs through here: the P / X / digit keys, the Review
        // panel's glowing per-tile controls, the counted context rows, and the delete dialog's "Mark
        // as rejected". It applies R-B's UNIFORM-STATE rule, writes ONE grouped undo entry for the
        // whole operation (so a 300-photo flag costs one Ctrl+Z and one of the stack's 500 slots),
        // bumps `sel_gen` ONCE, re-syncs the cull chrome only when the shot on screen was one of the
        // targets, and says what it did in one counted sentence.
        //
        // A shot whose (rating, mark) would not CHANGE is not recorded: an operation that changed
        // nothing must not consume an undo slot or invalidate the redo branch (the `*slot != newm`
        // discipline the single-shot writers already keep), which is also why the sentence counts the
        // edits it made rather than the size of the selection.
        // v0.8.131 (F-P1 / F-P5): TWO CHANGES OF SHAPE.
        //
        // (1) It takes its TARGETS as a parameter. Every invoker decides what it is acting on and hands
        //     that vector in — the keys and the tile controls pass the live selection, [Yes] passes the
        //     set the QUESTION named (F-P5), the plural delete dialog passes its captured identities.
        //     One executor, no Yes-only derivation, and no invoker can quietly act on a different set
        //     from the one it showed the user.
        // (2) It SAYS what it did on the card, and it does not navigate. The counted sentence used to
        //     go to `show_or_say`, whose text arm is reachable only in compare's Held state — which
        //     bulk can never be in (it early-returns above) — so in single view a bulk op printed to
        //     the log alone and JUMPED the stage + filmstrip to the lowest selected index. Pressing P
        //     on a 12-photo selection while browsing #500 threw the user 490 photographs backwards.
        //     The transient toast is unconditional: undo/redo carry no compare gate, the card is
        //     mode-free, and silence in compare/immersive would be a regression, not a rule.
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        let bulk_apply: Rc<dyn Fn(BulkOp, &[usize])> = {
            // The grouped edit's own command: ONE Undo step and ONE stamp (v0.8.186, U1) for the whole
            // act, and one `sel_gen` bump.
            let cmd_b = commands.clone();
            let cur = current.clone();
            let tcu = toast_counts_unread.clone();
            let tleft = toast_left.clone();
            let awz = app.as_weak();
            // v0.8.131 (J9) — ACCEPTED DIVERGENCE, recorded where it happens: this executor does NOT
            // run `cull_gate`.
            //
            // v0.8.134 (F-9): the old justification - "every bulk invoker requires the Review panel to
            // be open" - stopped being true at v0.8.133's ruling 5, when the EXIF cull row and the two
            // context menus moved to `bulk_actions_allowed`, which carries no `sel_open` term; v0.8.135
            // (W1) finished the job by moving the KEYS onto the same gate. The real
            // reason survives the split and is the stronger one: `cull_gate` asks whether the CURRENT
            // shot's pixels are on the stage yet (`shown != Some(current)`, or the focused compare
            // half's frame identity) and refuses the press if they are not, because a single-photo cull
            // key writes to whatever is under the eye. A bulk op does not read `current` at all - it
            // writes to an EXPLICIT captured set - so the gate's premise does not exist here; there is
            // no decode state it could be waiting on. The targets' own visibility is carried by the
            // selection rims, the "Selected: N" chip and the counted, DIRECTED labels on every control
            // that would act plurally. The single-photo writers keep the gate, for the reason it exists.
            let shots_b = shots.clone(); // stage 5 (part B)
            let np_b = notif_pending.clone();
            Rc::new(move |op: BulkOp, targets: &[usize]| {
                let several = library_open::marks_through_library();
                if !several && !library_open::permit(library_open::WriteAction::Review) { return; }
                let Some(a) = awz.upgrade() else { return };
                // addendum A-2/A-3, on the HANDLER side: the selection is fully dormant in compare and
                // immersive. Every invoker mirrors this in its own enablement (L21/L26), and this is
                // the guard that makes those mirrors a courtesy rather than the only defence.
                if a.get_compare() || a.get_immersive() {
                    return;
                }
                let idxs = targets;
                if idxs.is_empty() {
                    // v0.8.131 (F-P1 rule 5): a user-invoked op ALWAYS speaks. Reachable through a
                    // captured target vector whose photographs have all left the folder.
                    show_transient_toast(&a, &tcu, &tleft, &support::bulk_no_change("", 0), 5_000);
                    return;
                }
                let total = idxs.len();
                let cur_now = *cur.borrow();
                // Which way a toggle goes is the whole group's answer, read before anything is written.
                let sets = match op {
                    BulkOp::Toggle(bit) => support::bulk_mark_sets(idxs, &cmd_b.store.marks(), bit),
                    _ => true,
                };
                let (verb, word) = match op {
                    BulkOp::Toggle(bit) | BulkOp::Set(bit) if bit == MARK_FLAG => {
                        ("Flag", if sets { "Flagged" } else { "Unflagged" })
                    }
                    BulkOp::Toggle(_) | BulkOp::Set(_) => ("Reject", if sets { "Rejected" } else { "Un-rejected" }),
                    BulkOp::Clear => ("Clear", "Unmarked"),
                    BulkOp::Rate(_) => ("Rating", ""),
                };
                // The per-photo write keeps the EXISTING exclusive-closure semantics: setting a bit
                // REPLACES the byte (flag replaces reject and vice versa), clearing it masks the bit
                // off. Byte-identical to what `set_mark_bit` does for one shot.
                let patch = |was: review_store::Review| match op {
                    BulkOp::Toggle(bit) | BulkOp::Set(bit) => review_store::Review { mark: if sets { bit } else { was.mark & !bit }, ..was },
                    // v0.8.131 (J7): `u` on a selection clears BOTH marks — the plural of the
                    // single-shot `clear_mark`, byte-identical in what it writes.
                    BulkOp::Clear => review_store::Review { mark: 0, ..was },
                    BulkOp::Rate(v) => review_store::Review { rating: v.clamp(0, 5), ..was },
                };
                // The targets are places in the list on screen; a place past its end names no photo.
                let (applied, touched_current) = if several {
                    // Stage 5 (part B): the same group, each photo in its own folder, through the manager: ONE action,
                    // one Undo (LQ11 A). The marks are the patch's, in Codex's three fields.
                    let marks = match op {
                        BulkOp::Toggle(bit) | BulkOp::Set(bit) if bit == MARK_FLAG => vec![library_saving::LibraryMark::Flag(sets)],
                        BulkOp::Toggle(_) | BulkOp::Set(_) => vec![library_saving::LibraryMark::Reject(sets)],
                        BulkOp::Clear => vec![library_saving::LibraryMark::Flag(false), library_saving::LibraryMark::Reject(false)],
                        BulkOp::Rate(v) => vec![library_saving::LibraryMark::Rating(v.clamp(0, 5))],
                    };
                    let _ = &patch;
                    let marked = roll_view::photo_view_mark(&a, &shots_b, &cmd_b.store, idxs, &marks, verb, true, &np_b);
                    let applied = marked.as_ref().map_or(0, |m| m.changed.len());
                    // Nothing changed because folders refused (their notice says so): no "already ..." sentence, which
                    // would claim the refused photos hold the mark.
                    if applied == 0 && marked.is_some_and(|m| !m.refused.is_empty()) {
                        return;
                    }
                    (applied, applied > 0 && idxs.contains(&cur_now))
                } else {
                    let ids: Vec<identity::ShotId> = idxs.iter().filter_map(|&i| cmd_b.store.id_at(i)).collect();
                    let edits = cmd_b.bulk(&ids, &patch, verb);
                    (edits.len(), edits.iter().any(|e| e.position == cur_now))
                };
                if applied == 0 {
                    // Nothing to undo — but NOT nothing to say (F-P1 rule 5). An op that changed
                    // nothing is an answer, and silence here is how a user learns to distrust the key.
                    show_transient_toast(&a, &tcu, &tleft, &support::bulk_no_change(word, total), 5_000);
                    return;
                }
                if touched_current {
                    // The immersive cull-chip flash that used to sit here was DEAD CODE: this body
                    // returns above when `immersive` is set, so the branch could never be taken
                    // (v0.8.131, F-P1 rule 3 — deleting the jump while keeping it would leave a lie).
                    sync_cull_ui(&a, cmd_b.store.rating_at(cur_now), cmd_b.store.marks_at(cur_now));
                }
                let sentence = match op {
                    BulkOp::Rate(v) => support::bulk_rate_done(applied, v),
                    BulkOp::Clear => support::bulk_done_sentence("Unmarked", applied),
                    _ => support::bulk_done_sentence(word, applied),
                };
                // Language packs (round 2): the log keeps the English sentence; the card shows `sentence`.
                let sentence_en = match op {
                    BulkOp::Rate(v) => support::bulk_rate_done_english(applied, v),
                    BulkOp::Clear => support::bulk_done_sentence_english("Unmarked", applied),
                    _ => support::bulk_done_sentence_english(word, applied),
                };
                log_event(&format!("bulk: {sentence_en} (of {total} selected)"));
                // ~5 s on the mode-free card. The count sits where the user is looking, and no
                // photograph moves under them (F-P1).
                show_transient_toast(&a, &tcu, &tleft, &sentence, 5_000);
            })
        };
        // v0.8.130 (W2-2, owner ruling Q1): a digit with a selection is ASK-FIRST. `bulk_rate_pending`
        // holds the stars the question is about; `toast-bulk-ask` is the ARMING flag the [Yes] pill
        // mounts on, and it is cleared by EVERY toast teardown -- a newer toast, the dismiss ×, the
        // timeout, Esc. That is ledger L18 made structural rather than enumerated: every dismissal
        // that is not [Yes] is a No, because [Yes] can only be reached while the flag is still set.
        // v0.8.131 (F-P5 + F-P6): the pending ask is a CAPTURED SUBJECT (support::BulkAsk, thread-local
        // so every teardown can reach it), and the DIRECTION of the rating is decided here, once, from
        // the selection's uniform state — never from the one tile that happened to be clicked.
        //
        // `re_press_clears` is the invoker's answer to "does pressing the rating a photo already has
        // mean clear it?": the tile stars pass true (that is what a star click has always meant on one
        // photo), the keyboard digit passes the user's own same-key-clear setting.
        //
        // v0.8.133 (the visual wave, ruling 5): ...and the third parameter is WHICH PREDICATE the
        // invoker was armed by. The ask outlives the gesture, so `[Yes]` has to re-validate — and with
        // the predicate split there are two gates that differ on the Review panel. Passing the source
        // in at ask time is what stops a question raised from the EXIF row (panel shut, legitimately
        // armed) from being refused at [Yes] by a term it never rode.
        let bulk_rate_request: Rc<dyn Fn(i32, bool, support::BulkArmSource)> = {
            let apply = bulk_apply.clone();
            let ss = select_set.clone();
            let rev = review.clone();
            let sgen = select_gen.clone();
            let gen_br = generation.clone();
            let dir_br = cur_dir.clone();
            let tcu = toast_counts_unread.clone();
            let tleft = toast_left.clone();
            let awz = app.as_weak();
            Rc::new(move |stars: i32, re_press_clears: bool, via: support::BulkArmSource| {
                let Some(a) = awz.upgrade() else { return };
                let targets = support::bulk_targets(&ss.borrow()); // v0.8.132 (OQ2 (a)): the WHOLE selection
                let n = targets.len();
                if n == 0 {
                    return;
                }
                let uniform = support::uniform_rating(&targets, &rev.ratings());
                let target = support::bulk_rate_target(stars, uniform, re_press_clears);
                // An operation that would change nothing never opens a question (F-P6 rule 3).
                if let Some(msg) = support::bulk_rate_inert(n, target, uniform) {
                    show_transient_toast(&a, &tcu, &tleft, &msg, 5_000);
                    return;
                }
                if a.get_direct_bulk_rating() {
                    // The DEVELOPER lever (off by default): the owner's own testing path. It tears a
                    // live ask down BEFORE applying — otherwise a question raised a moment earlier
                    // stayed armed behind this write and [Yes] could apply a second one.
                    let _ = support::clear_bulk_ask(&a); // silent: the lever applies, it does not report
                    apply(BulkOp::Rate(target), &targets);
                    return;
                }
                // THE WRITE ORDER IS LOAD-BEARING (F-P5 rule 1): the toast is raised FIRST, because
                // raising one tears down any pending ask — including, if this ran the other way round,
                // the capture made one line earlier. v1.0.0-rc (item 30, §1.A): through the question's
                // OWN raiser, which is where the 20 s linger and the "a question replacing a question
                // says nothing extra" rule live; the order itself is unchanged.
                show_ask_toast(&a, &tcu, &tleft, &support::bulk_rate_ask(n, target));
                support::arm_bulk_ask(
                    &a,
                    support::BulkAsk {
                        stars: target,
                        targets,
                        select_gen: sgen.get(),
                        generation: gen_br.load(Ordering::Relaxed),
                        dir: dir_br.borrow().clone(),
                        via,
                    },
                );
            })
        };
        Self { commands, cull_target, cull_gate: Rc::new(cull_gate), bulk_apply, bulk_rate_request }
    }
}

impl Shared {
    pub(crate) fn apply_bulk_mark(&self, op: BulkOp, targets: &[usize]) {
        (self.photo_marks.bulk_apply)(op, targets);
    }

    pub(crate) fn request_bulk_rate(&self, stars: i32, clears: bool, via: support::BulkArmSource) {
        (self.photo_marks.bulk_rate_request)(stars, clears, via);
    }
}

/// v0.8.130 (W2-2): which bulk edit a key, a glowing panel control or a menu row asked for. ONE
/// enum, ONE executor -- so the uniform-state rule, the grouped undo entry, the single sel_gen
/// bump and the single counted sentence cannot diverge between the three invokers (L26).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BulkOp {
    /// Spec R-B's uniform-state toggle of a mark bit: CLEARS it when every selected photo already
    /// carries it, else SETS it on all of them.
    Toggle(u8),
    /// Force the bit ON regardless of the current spread -- the delete dialog's "Mark as rejected"
    /// safe alternative, which is an imperative, not a toggle.
    Set(u8),
    /// Set this rating (0 = clear) on every selected photo.
    Rate(i32),
    /// v0.8.131 (J7): clear BOTH marks — the `u` key's plural. Not a `Set(0)`: the bit arms carry
    /// a bit, and "no marks at all" is a state, not a bit.
    Clear,
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let commands = &shared.photo_marks.commands;
    let cull_gate = &shared.photo_marks.cull_gate;
    let cull_target = &shared.photo_marks.cull_target;
    let shots = &shared.photos.shots;
    let notif_pending = &shared.notices.pending;
    let toast_counts_unread = &shared.notices.toast_counts_unread;
    let toast_left = &shared.notices.toast_left;
    let current = &shared.photos.current;

    // The stars' own command (`review_store::ReviewCommands`): the Undo step (v0.8.186, U1: every
    // undoable act takes a stamp), the edit and the generation bump are made there, once. This
    // callback keeps which photo is meant, and the feedback.
    let set_rating_shared = shared.clone(); // v0.8.33 (M8): arm the immersive cull chip on a rating mutation
    let awz = app.as_weak();
    app.on_set_rating(move |n| {
        let cmd_r = &set_rating_shared.photo_marks.commands;
        let gate_r = &set_rating_shared.photo_marks.cull_gate;
        let cull_tgt_r = &set_rating_shared.photo_marks.cull_target;
        let shots_r = &set_rating_shared.photos.shots; // stage 5 (part B): a list of several folders marks through the Library's manager
        let np_r = &set_rating_shared.notices.pending;
        let several = library_open::marks_through_library();
        if !several && !library_open::permit(library_open::WriteAction::Review) { return; }
        if gate_r() {
            return;
        }
        // v0.8.126 (R1): the SAME photo the gate just cleared - and the one the command's Undo
        // step records, so Ctrl+Z restores the shot the key actually edited.
        if several {
            // Stage 5 (part B): the photo's OWN folder, through the manager; its Undo is the Library's (one line). The
            // stars then show what the photo holds (a refused folder keeps its saved stars on screen).
            if let Some(a) = awz.upgrade() {
                roll_view::photo_view_rate(&a, shots_r, &cmd_r.store, cull_tgt_r(), n, true, np_r);
            }
        } else if let Some(id) = cmd_r.store.id_at(cull_tgt_r()) {
            cmd_r.set_rating(id, n);
        }
        if let Some(a) = awz.upgrade() {
            if !several {
                a.set_rating(n);
            }
            // v0.8.33 (M8): confirm the cull mutation with the bottom-right immersive chip. Fires on
            // EVERY post-gate invocation (even a no-op re-press deserves feedback) — the G1 cull gate
            // already returned above with its own toast on a refusal. Single-view immersive only.
            if a.get_immersive() && !a.get_compare() {
                set_rating_shared.arm_cull_reveal(&a); // glass trial, brief 6: the line's linger while it is on
            }
        }
    });
    // Flag / reject toggles (mutually exclusive): setting one clears the other.
    let set_mark_bit = {
        let cmd_m = commands.clone(); // the marks' own command: the Undo step, the edit, the bump
        let awz = app.as_weak();
        let gate_m = cull_gate.clone();
        let cull_tgt_m = cull_target.clone();
        let marks_shared = shared.clone(); // v0.8.33 (M8): arm the immersive cull chip on a flag/reject/clear
        let shots_m = shots.clone(); // stage 5 (part B)
        let np_m = notif_pending.clone();
        move |newm_of: &dyn Fn(u8) -> u8| {
            if gate_m() {
                return;
            }
            if library_open::marks_through_library() {
                // Stage 5 (part B): the same toggle, written to the photo's own folder through the manager.
                let pos = cull_tgt_m();
                let new = newm_of(cmd_m.store.marks_at(pos));
                if let Some(a) = awz.upgrade() {
                    let (marks, verb) = roll_view::marks_for(new);
                    roll_view::photo_view_mark(&a, &shots_m, &cmd_m.store, &[pos], &marks, verb, false, &np_m);
                    let newm = cmd_m.store.marks_at(pos);
                    a.set_flagged(newm & MARK_FLAG != 0);
                    a.set_rejected(newm & MARK_REJECT != 0);
                    if a.get_immersive() && !a.get_compare() {
                        marks_shared.arm_cull_reveal(&a);
                    }
                }
                return;
            }
            // v0.8.126 (R1): the gate's own photo. The TOGGLE POLARITY that produced `newm_of` is
            // computed Slint-side from `root.flagged` / `root.rejected`, which `step_compare_feed`
            // now derives from this same focused half - so the input and the output of the toggle
            // describe one photograph.
            let edited = cmd_m.store.id_at(cull_tgt_m()).and_then(|id| cmd_m.set_mark(id, newm_of));
            // What the photo holds now; 0 when there is no such photo, as before.
            let newm = edited.map_or(0, |e| e.after.mark);
            if let Some(a) = awz.upgrade() {
                a.set_flagged(newm & MARK_FLAG != 0);
                a.set_rejected(newm & MARK_REJECT != 0);
                // v0.8.33 (M8): confirm the flag/reject/clear with the bottom-right immersive chip
                // (feeds on_set_flag / on_set_reject / on_clear_mark). Single-view immersive only.
                if a.get_immersive() && !a.get_compare() {
                    marks_shared.arm_cull_reveal(&a); // glass trial, brief 6: the line's linger while it is on
                }
            }
        }
    };
    let sm_flag = set_mark_bit.clone();
    app.on_set_flag(move |on| {
        if !library_open::marks_through_library() && !library_open::permit(library_open::WriteAction::Review) { return; }
        sm_flag(&|old| if on { MARK_FLAG } else { old & !MARK_FLAG }) });
    let sm_rej = set_mark_bit.clone();
    app.on_set_reject(move |on| {
        if !library_open::marks_through_library() && !library_open::permit(library_open::WriteAction::Review) { return; }
        sm_rej(&|old| if on { MARK_REJECT } else { old & !MARK_REJECT }) });
    let sm_clr = set_mark_bit.clone();
    app.on_clear_mark(move || {
        if !library_open::marks_through_library() && !library_open::permit(library_open::WriteAction::Review) { return; }
        sm_clr(&|_old| 0) });

    // ── index-targeted cull edits (from the Selection tiles) — edit shot `idx`, NOT the current
    //    photo, so refining a tile while viewing a different shot can't mis-rate the wrong one. ──
    {
        let sel_set_rating_shared = shared.clone();
        let awz = app.as_weak();
        app.on_sel_set_rating(move |idx, n, from_menu| {
            let cmd_sr = &sel_set_rating_shared.photo_marks.commands; // the rating's command: its Undo step (v0.8.186, U1), the edit, the bump
            let cur = &sel_set_rating_shared.photos.current;
            let shots_sr = &sel_set_rating_shared.photos.shots; // v0.8.155 (D1b): the off-screen target's filename
            let tcu_sr = &sel_set_rating_shared.notices.toast_counts_unread;
            let tleft_sr = &sel_set_rating_shared.notices.toast_left;
            let np_sr = &sel_set_rating_shared.notices.pending; // stage 5 (part B)
            let several = library_open::marks_through_library();
            if !several && !library_open::permit(library_open::WriteAction::Review) { return; }
            let idx = idx as usize;
            // The tile's own photo, by the place the tile holds in the list on screen.
            // On several folders the stars of the photo on stage show what it holds after the write (`photo_view_rate`).
            let on_stage = idx == *cur.borrow();
            let changed = if several {
                awz.upgrade().is_some_and(|a| roll_view::photo_view_rate(&a, shots_sr, &cmd_sr.store, idx, n, on_stage, np_sr))
            } else {
                cmd_sr.store.id_at(idx).and_then(|id| cmd_sr.set_rating(id, n)).is_some_and(|e| e.changed)
            };
            if let Some(a) = awz.upgrade() {
                if on_stage {
                    if !several {
                        a.set_rating(n); // keep the on-image RATING panel in sync
                    }
                } else if changed && from_menu {
                    // v0.8.155 (D1b): the edit landed on a photo that is not on screen — say which.
                    // Gated on `changed` so a no-op re-rate (clicking the star that is already set)
                    // stays silent: nothing happened, so there is nothing to report.
                    let say = |name: &str| {
                        if n >= 1 {
                            support::rated_on_subject(n, name)
                        } else {
                            support::edit_on_subject("Rating cleared", name)
                        }
                    };
                    note_offscreen_edit(&a, tcu_sr, tleft_sr, shots_sr, idx, say);
                }
            }
        });
    }
    let apply_mark_idx = {
        let cmd_am = commands.clone(); // the marks' command: its Undo step (v0.8.186, U1), the edit, the bump
        let cur = current.clone();
        let shots_am = shots.clone(); // v0.8.155 (D1b)
        let tcu_am = toast_counts_unread.clone();
        let tleft_am = toast_left.clone();
        let awz = app.as_weak();
        let np_am = notif_pending.clone(); // stage 5 (part B)
        move |idx: usize, from_menu: bool, newm_of: &dyn Fn(u8) -> u8| {
            let (changed, newm, oldm) = if library_open::marks_through_library() {
                // Stage 5 (part B): the tile's own photo, in its own folder, through the manager.
                let old = cmd_am.store.marks_at(idx);
                let (marks, verb) = roll_view::marks_for(newm_of(old));
                let marked = awz.upgrade().and_then(|a| roll_view::photo_view_mark(&a, &shots_am, &cmd_am.store, &[idx], &marks, verb, false, &np_am));
                (marked.is_some_and(|m| !m.changed.is_empty()), cmd_am.store.marks_at(idx), old)
            } else {
                let edited = cmd_am.store.id_at(idx).and_then(|id| cmd_am.set_mark(id, newm_of));
                edited.map_or((false, 0u8, 0u8), |e| (e.changed, e.after.mark, e.before.mark))
            };
            if let Some(a) = awz.upgrade() {
                if idx == *cur.borrow() {
                    a.set_flagged(newm & MARK_FLAG != 0);
                    a.set_rejected(newm & MARK_REJECT != 0);
                } else if changed && from_menu {
                    // v0.8.155 (D1b) + v0.8.160 (B3/U10): the verb is `support::mark_verb(old,
                    // new)` — a table over the two VALUES, not over the bits that moved. The old
                    // xor form's first arm ("Unmarked") could only ever fire on the two CROSS-MARKS
                    // (flag→reject, reject→flag), which it then misreported, while the real unmark
                    // moves one bit and never reached it. Its comment claimed the opposite; the
                    // string is gone. See `mark_verb` for why exclusivity makes that total.
                    note_offscreen_edit(
                        &a, &tcu_am, &tleft_am, &shots_am, idx,
                        |name| support::edit_on_subject(support::mark_verb(oldm, newm), name),
                    );
                }
            }
        }
    };
    let amf = apply_mark_idx.clone();
    app.on_sel_toggle_flag(move |idx, from_menu| {
        if !library_open::marks_through_library() && !library_open::permit(library_open::WriteAction::Review) { return; }
        amf(idx as usize, from_menu, &|old| if old & MARK_FLAG != 0 { 0 } else { MARK_FLAG }) });
    let amr = apply_mark_idx.clone();
    app.on_sel_toggle_reject(move |idx, from_menu| {
        if !library_open::marks_through_library() && !library_open::permit(library_open::WriteAction::Review) { return; }
        amr(idx as usize, from_menu, &|old| if old & MARK_REJECT != 0 { 0 } else { MARK_REJECT }) });
    // v0.8.120 (design-sweep Y56): clear BOTH marks on a shot by index — the context menu's
    // "Unmark", matching the macOS Photo menu's row of the same name. The two toggles above cannot
    // express it (each toggles its own bit), and the same-index guarded path keeps undo, sel_gen
    // and the badge refresh identical to a flag/reject edit.
    let amu = apply_mark_idx.clone();
    app.on_sel_unmark(move |idx, from_menu| {
        if !library_open::marks_through_library() && !library_open::permit(library_open::WriteAction::Review) { return; }
        amu(idx as usize, from_menu, &|_| 0) });

    // ── v0.8.130 (W2-2 / W2-4): the bulk + manifest callbacks ────────────────────────────────
    {
        let bulk_mark_shared = shared.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_bulk_mark(move |kind: i32| {
            let apply = &bulk_mark_shared.photo_marks.bulk_apply;
            let ss = &bulk_mark_shared.review_selection.select_set;
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz.upgrade() else { return };
            // v0.8.133 (ruling 5): the EXPLICIT-surface gate, re-asked Rust-side (L21/L26). Its three
            // invokers — the EXIF cull row and the two context menus' bulk rows — all mount on the
            // same predicate, and until this wave they rode `bulk_apply`'s own dormancy check
            // instead, which is the same two terms under no name. Named here, the mirrors and the
            // handler are one expression and the differential rows below can tell them apart.
            if !support::bulk_actions_allowed(ss.borrow().len(), a.get_compare(), a.get_immersive()) {
                return;
            }
            let targets = support::bulk_targets(&ss.borrow()); // v0.8.132 (OQ2 (a))
            // v0.8.163 (§7 item 3 [VD]): kind 2 = UNMARK, the plural menu's fourth mark row. Not a
            // new body — `BulkOp::Clear` is the `u` key's own plural (v0.8.131 J7), so the row and
            // the key clear the same set through the same op, undo entry and toast included.
            apply(
                match kind {
                    0 => BulkOp::Toggle(MARK_FLAG),
                    1 => BulkOp::Toggle(MARK_REJECT),
                    _ => BulkOp::Clear,
                },
                &targets,
            );
        });
    }
    {
        // The EXPLICIT star surfaces — the EXIF panel's cull row and the two context menus' rating
        // rows. All are click-on-a-star gestures, so all carry the star's own re-press-clears
        // meaning (F-P6 rule 2), and all are armed by `bulk_actions_allowed` (v0.8.133, ruling 5) —
        // which the ask CAPTURES, so [Yes] answers the question the same gate asked.
        let bulk_rate_ask_shared = shared.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_bulk_rate_ask(move |stars: i32| {
            let req = &bulk_rate_ask_shared.photo_marks.bulk_rate_request;
            let ss = &bulk_rate_ask_shared.review_selection.select_set;
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz.upgrade() else { return };
            if !support::bulk_actions_allowed(ss.borrow().len(), a.get_compare(), a.get_immersive()) {
                return;
            }
            req(stars, true, support::BulkArmSource::Actions);
        });
    }
    {
        // ── v0.9.64 (OWNER RULING 08-04): the mac MENU BAR's two plural doors ────────────────────
        // The bar's Photo rows are the KEYBOARD's twins — they carry the bare cull keys as their
        // display hints and their single-photo arms are the key arms' own bodies — so these two
        // hand the shared executors exactly what the keys hand them.
        //
        // Both re-ask `bulk_actions_allowed` here rather than trusting the row's enablement: a menu
        // title can be up to one snapshot-pump cycle stale (the fullscreen row's precedent), so the
        // gate must be answered at CLICK time, and it must be answered by the same call every other
        // bulk invoker makes (L21/L26). Neither has a body of its own: `bulk-unmark` reaches
        // `bulk_apply(BulkOp::Clear, …)`, which is the identical call the `u` key makes, and
        // `bulk-rate-ask-key` reaches `bulk_rate_request`, which is where the direction is decided
        // and the ask-first toast is raised. No menu-only twin of anything exists.
        let bulk_unmark_shared = shared.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_bulk_unmark(move || {
            let apply = &bulk_unmark_shared.photo_marks.bulk_apply;
            let ss = &bulk_unmark_shared.review_selection.select_set;
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz.upgrade() else { return };
            if !support::bulk_actions_allowed(ss.borrow().len(), a.get_compare(), a.get_immersive()) {
                return;
            }
            // v0.8.131 (J7)'s plural of `clear_mark`: BOTH marks off, one grouped undo entry, one
            // counted toast — because it is the same `bulk_apply` call, not a copy of it.
            apply(BulkOp::Clear, &support::bulk_targets(&ss.borrow()));
        });
    }
    {
        let bulk_rate_ask_key_shared = shared.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_bulk_rate_ask_key(move |stars: i32| {
            let req = &bulk_rate_ask_key_shared.photo_marks.bulk_rate_request;
            let ss = &bulk_rate_ask_key_shared.review_selection.select_set;
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz.upgrade() else { return };
            if !support::bulk_actions_allowed(ss.borrow().len(), a.get_compare(), a.get_immersive()) {
                return;
            }
            // The two lines that differ from `on_bulk_rate_ask`, and the whole reason this door
            // exists: the user's OWN same-key-clear setting (not the star click's unconditional
            // true), and `Keys` as the provenance the refusal line names and `[Yes]` re-validates
            // through. Both variants answer `bulk_actions_allowed` today, so the source is a record
            // rather than a gate — and a record that said "a context menu asked" when a menu-bar
            // row did is the un-diagnosable class v0.8.135 added it for.
            req(stars, a.get_same_key_clear(), support::BulkArmSource::Keys);
        });
    }
    {
        let bulk_rate_yes_shared = shared.clone();
        let awz = app.as_weak();
        let photo_gate = app.as_weak();
        app.on_bulk_rate_yes(move || {
            let apply = &bulk_rate_yes_shared.photo_marks.bulk_apply;
            let ss = &bulk_rate_yes_shared.review_selection.select_set;
            let sgen = &bulk_rate_yes_shared.review_selection.select_gen;
            let gen_y = bulk_rate_yes_shared.folder_opening.generation();
            let dir_y = &bulk_rate_yes_shared.folder_opening.memory.cur_dir;
            let tcu = &bulk_rate_yes_shared.notices.toast_counts_unread;
            let tleft = &bulk_rate_yes_shared.notices.toast_left;
            let roll_y = &bulk_rate_yes_shared.library.roll; // stage 5, choosing: the Library's question
            let np_y = &bulk_rate_yes_shared.notices.pending;
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            let Some(a) = awz.upgrade() else { return };
            // The arming flag is the whole gate (L18): if any teardown cleared it, this is a No.
            if !a.get_toast_bulk_ask() {
                return;
            }
            let ask = support::take_bulk_ask();
            // The pill's own dismissal, performed HERE and BEFORE anything raises a new card: the
            // capture is already in hand, so the teardown this runs (which clears the flag and the
            // subject) can no longer disarm the answer it is part of. See the pill's note.
            a.invoke_dismiss_toast();
            let Some(ask) = ask else { return };
            // Stage 5, choosing: the Library's question has its own subject, by identity (`roll_choice::ask_yes`).
            if ask.dir == roll_view::choice::LIBRARY_ASK {
                roll_view::choice::ask_yes(&a, roll_y, &ask, np_y);
                return;
            }
            // The whole decision is `support::bulk_ask_verdict` — L21/L26 (the card is mode-free
            // and outlives the panel, so [Yes] mirrors the handler's own gate) plus the
            // plural-delete identity precedent (apply the set the QUESTION named, and only while
            // those indices still mean the same photographs).
            // v0.8.133 (ruling 5): re-validate with the predicate that ARMED this question, never
            // with a gate re-derived inline here.
            // v0.8.134 (F-7): through `support::bulk_ask_armed`. This was four inline lines and
            // the test that pinned them held a hand copy of the same four, so the named falsifier
            // ("make the selector ignore `ask.via`") could be applied here and redden nothing.
            // v0.8.135 (W1): the `sel_open` argument is gone with the predicate that read it — the
            // one gate has three terms. The capture still rides along and still selects, so the day
            // a surface needs its own arming rule again there is one line to re-split.
            let n_live = ss.borrow().len();
            let armed = support::bulk_ask_armed(ask.via, a.get_immersive(), a.get_compare(), n_live);
            match support::bulk_ask_verdict(&ask, armed, sgen.get(), gen_y.load(Ordering::Relaxed), &dir_y.borrow()) {
                support::AskVerdict::Apply => apply(BulkOp::Rate(ask.stars), &ask.targets),
                support::AskVerdict::NotArmed => {
                    show_transient_toast(&a, tcu, tleft, i18n::tr("Not applied — bulk editing is no longer armed"), 5_000);
                    log_event("bulk: [Yes] arrived with bulk no longer armed — nothing applied");
                }
                support::AskVerdict::MovedOn => {
                    show_transient_toast(&a, tcu, tleft, &support::bulk_ask_stale(), 5_000);
                    log_event("bulk: the ask's subject moved on before [Yes] — nothing applied");
                }
            }
        });
    }
    {
        let awz = app.as_weak();
        app.on_bulk_rate_no(move || {
            // The EXPLICIT No. Every other dismissal reaches the same state through the ONE
            // teardown helper, so this exists for the pill, not for the semantics.
            if let Some(a) = awz.upgrade() {
                let _ = support::clear_bulk_ask(&a); // the explicit No says No and nothing more
            }
        });
    }

    // The "Sync ratings to XMP" switch (the Review panel's, and the Mac's menu bar row): its one code path and its
    // one-time catch-up over the open folder or several folders (`xmp_catch_up.rs`).
    xmp_catch_up::wire(app, xmp_catch_up::Parts {
        state: Default::default(),
        confirm: shared.confirm_dialog.clone(),
        roll: shared.library.roll.clone(),
        shots: shared.photos.shots.clone(),
        review: shared.photos.review.clone(),
        folders: shared.photos.folders.clone(),
        notices: shared.notices.pending.clone(),
    });
}

/// WHEN the tick asks for the open folder's review save (`support::save_row` under
/// `SaveReason::Tick`, which then decides whether anything is owed). The quiet point (brought
/// forward on close), the one-second round and the five counters they keep. Nothing else moves the
/// counters: not a landing, not a save by another caller.
pub(crate) struct ReviewFlushClock<'a> {
    /// Bumped by every edit of stars, marks, turns or panel memory.
    pub(crate) sel_gen: &'a Cell<u64>,
    pub(crate) last_sel_gen: &'a Cell<u64>,
    pub(crate) quiesce_ctr: &'a Cell<u32>,
    pub(crate) last_flush_gen: &'a Cell<u64>,
    pub(crate) flush_backstop: &'a Cell<u32>,
}

impl ReviewFlushClock<'_> {
    /// How many ticks without an edit make the quiet point.
    pub(crate) const QUIESCE_TICKS: u32 = 15;
    /// The backstop: every this many one-second rounds the flush is asked for with no edit made.
    pub(crate) const BACKSTOP_ROUNDS: u32 = 15;

    /// Closing before the quiet point must reach the writer while a failure can still
    /// be shown. Take each new edit once. The normal round still retries failed writes.
    pub(crate) fn close_requested(&self) -> bool {
        let generation = self.sel_gen.get();
        if generation == self.last_flush_gen.get() { return false; }
        self.last_sel_gen.set(generation);
        self.quiesce_ctr.set(0);
        self.last_flush_gen.set(generation);
        self.flush_backstop.set(0);
        true
    }

    /// EVERY TICK. Ratings WAL / quiescence flush (Phase G). Cull edits bump `sel_gen`. On the
    /// first idle tick after a burst of edits settles (~250 ms), flush the selection immediately —
    /// so an unexpected exit or crash loses ~0 (not up to the 1 s periodic window). A continuous
    /// non-stop burst never reaches the quiet point and falls back to the periodic cadence —
    /// deliberately: a full JSON rewrite on every keypress would hitch a big folder or a slow SD
    /// card (the smoothness foundation). `true`: flush now.
    pub(crate) fn quiet_point(&self) -> bool {
        if self.sel_gen.get() != self.last_sel_gen.get() {
            self.last_sel_gen.set(self.sel_gen.get());
            self.quiesce_ctr.set(Self::QUIESCE_TICKS);
        } else if self.quiesce_ctr.get() > 0 {
            let n = self.quiesce_ctr.get() - 1;
            self.quiesce_ctr.set(n);
            if n == 0 {
                self.last_flush_gen.set(self.sel_gen.get());
                return true;
            }
        }
        false
    }

    /// EVERY ONE-SECOND ROUND. The periodic selection flush is DIRTY-GATED on sel_gen: the flush
    /// rebuilds the O(shots) name→cull map + pretty-prints it just to COMPARE, which on a 6–12
    /// k-shot folder cost ~5–10 ms on the UI thread every second of scrubbing (with no edits at
    /// all). A ~15 s unconditional backstop still catches any change that fails to bump sel_gen
    /// (the photo a person stopped on), and a failed WRITE retries via the same backstop (the
    /// comparison inside the save is unchanged). `true`: flush now.
    pub(crate) fn round(&self) -> bool {
        let backstop = self.flush_backstop.get() + 1;
        if self.sel_gen.get() != self.last_flush_gen.get() || backstop >= Self::BACKSTOP_ROUNDS {
            self.flush_backstop.set(0);
            self.last_flush_gen.set(self.sel_gen.get());
            true
        } else {
            self.flush_backstop.set(backstop);
            false
        }
    }
}

pub(crate) enum PersistenceStep {
    Quiet,
    Closing,
    Round,
}

pub(crate) fn frame<R>(clock: &ReviewFlushClock<'_>, step: PersistenceStep, flush_sel: &impl Fn() -> R) {
    match step {
        PersistenceStep::Quiet => quiet_flush(clock, flush_sel),
        PersistenceStep::Closing => if clock.close_requested() { flush_sel(); },
        PersistenceStep::Round => round_flush(clock, flush_sel),
    }
}

fn quiet_flush<R>(clock: &ReviewFlushClock<'_>, flush_sel: &impl Fn() -> R) {
    if clock.quiet_point() {
        flush_sel();
    }
}

fn round_flush<R>(clock: &ReviewFlushClock<'_>, flush_sel: &impl Fn() -> R) {
    if clock.round() {
        flush_sel();
    }
}

#[cfg(test)]
#[path = "photo_marks_tests.rs"]
mod tests;
