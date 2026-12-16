//! Tests of `undo_history.rs`, mounted from it as `tests`: undo, close and the folder filters.
use super::*;

#[cfg(test)]
mod round_b_copy_tests {
    use super::*;

    /// v0.8.121 (F2 / F23i). The ordering invariant the audit's A2/A6 found broken, stated as a
    /// table: exactly ONE disposition quits, so exactly one may revert a staged edit.
    ///
    /// FALSIFIER (L28): make the `modal_blocking` arm return `Quit` (the pre-fix shape, where the
    /// revert ran before the refusal returned) and row 3 reddens; drop the `reminder_open` short
    /// circuit and row 1 reddens — the second × would raise the reminder it is already looking at.
    #[test]
    fn only_a_close_that_actually_quits_may_revert_a_staged_edit() {
        use CloseAction::*;
        // Row 1: the reminder is up ⇒ this × is the acknowledge, and it quits.
        assert_eq!(close_request_action(true, true, false), Quit);
        assert_eq!(close_request_action(true, true, true), Quit, "…even under a modal");
        // Row 2: nothing pending ⇒ an ordinary quit, modal or not.
        assert_eq!(close_request_action(false, false, false), Quit);
        assert_eq!(close_request_action(false, false, true), Quit);
        // Row 3: pending + a scrim-bearing modal ⇒ REFUSED (and it must not quit, so it must not
        // revert). This is the arm A2/A6 caught discarding the user's rebind.
        assert_eq!(close_request_action(false, true, true), DeferForModal);
        // Row 4: pending, nothing in the way ⇒ the reminder, app stays open — also not a quit.
        assert_eq!(close_request_action(false, true, false), RaiseReminder);
        // The invariant itself, spelled out so a future arm cannot quietly join the reverting set.
        for (r, p, m) in [(false, true, true), (false, true, false)] {
            assert_ne!(
                close_request_action(r, p, m),
                Quit,
                "a REFUSED close must never reach the staged-edit revert"
            );
        }
    }

    /// v0.8.121 (F9). FALSIFIER (L28): drop the `kind_last != kind` term and row 2 reddens — the
    /// probe would fire on every tick the dialog is up, which is a `read_dir` per frame.
    #[test]
    fn the_destructive_confirm_reprobes_on_its_own_opening_edge() {
        assert!(confirm_open_edge(3, 0, 3), "0 -> 3 is the dialog opening");
        assert!(!confirm_open_edge(3, 3, 3), "3 -> 3 is the dialog SITTING there");
        assert!(!confirm_open_edge(0, 3, 3), "3 -> 0 is the dialog closing");
        assert!(!confirm_open_edge(6, 0, 3), "a DIFFERENT dialog is not this one");
    }

    /// v0.8.121 (F14). FALSIFIER (L28): return `rating_filter` unconditionally (the pre-fix shared
    /// body) and row 1 reddens; widen the guard past `rating_filter == 0` and row 3 reddens — ★3
    /// under Rated is a perfectly satisfiable pair.
    #[test]
    fn the_rated_mode_can_never_arrive_beside_the_zero_digit() {
        assert_eq!(reconcile_rating_filter(3, 0), -1, "the unsatisfiable pair is refused at the body");
        assert_eq!(reconcile_rating_filter(0, 0), 0, "Reviewed + unrated is a real request");
        assert_eq!(reconcile_rating_filter(1, 0), 0, "unrated PICKS is a real request");
        assert_eq!(reconcile_rating_filter(2, 0), 0, "unrated REJECTS is a real request");
        assert_eq!(reconcile_rating_filter(3, 3), 3, "★3 under Rated is satisfiable and stays");
        assert_eq!(reconcile_rating_filter(3, -1), -1, "no digit, nothing to reconcile");
    }

    /// v0.8.122 (M6). The pill and the handler read ONE predicate, so the agreement the S3 finding
    /// caught broken is a property of the code.
    ///
    /// FALSIFIER (L28): drop the `!scanned_dir.is_empty()` term and row 4 reddens; return `true`
    /// unconditionally (the pre-F20 handler, which compared against nothing) and rows 2 and 3
    /// redden; compare against `cur_dir` semantics by returning `record_dir == record_dir` and row
    /// 2 reddens — that is precisely the "quietly restores into A" defect.
    #[test]
    fn the_recover_offer_and_its_handler_read_one_folder_rule() {
        assert!(recover_offer_live("D:/shoot", "D:/shoot"), "same folder ⇒ the recovery is real");
        assert!(!recover_offer_live("D:/shoot", "E:/other"), "the files would return to a folder you left");
        assert!(
            !recover_offer_live("D:/shoot", ""),
            "a PHOTO-LESS landing is the Y3 case: the scan domain moved, so the offer retires"
        );
        assert!(!recover_offer_live("", ""), "no record folder is no offer — not an agreement");
    }

    /// v0.8.184 (fix wave W1). **The channel choice, both ways.** The events panel covers the
    /// toast card outright (360px at x = W−363 / y = 3, declared LATER in the same parent than the
    /// 320px card at x = W−323 / y = 47), so a sentence raised while it is open is not merely
    /// hard to see — it is behind an opaque surface, and its linger expires unseen. The round's
    /// Events-header pills are the first invokers of `on_undo`/`on_redo` that fire with the panel
    /// open by construction (the chords cannot: `notif-open` rides `popup-open`).
    ///
    /// DIFFERENTIAL (the L28 sub-clause): both arms, from the one input that decides — a single
    /// arm would pass under a router that ignored its argument.
    ///
    /// FALSIFIER (L28) — the exact asserts that redden: return `EditSay::Toast` unconditionally
    /// (the pre-fix behaviour) and the panel-open row fails; invert the arms and BOTH fail; make
    /// the closed case route to `PanelRow` and the closed row fails, which is the regression that
    /// would silently stop every transient in the app that flows through this helper.
    #[test]
    fn an_edit_sentence_goes_to_the_panel_exactly_when_the_panel_is_covering_the_toast() {
        assert_eq!(
            edit_say_route(true),
            EditSay::PanelRow,
            "panel open ⇒ the card is occluded, so the sentence must become a row"
        );
        assert_eq!(
            edit_say_route(false),
            EditSay::Toast,
            "panel closed ⇒ the card is visible and behaviour is byte-identical to pre-fix"
        );
    }

    /// v0.8.184 (D1 / F1). The Undo+Redo rows the round mounts on four surfaces (both context
    /// menus, the Events header) are lit by ONE predicate, and that predicate is `on_undo`'s own
    /// first branch — including the folder-identity check its delete arm reaches through
    /// `on_recover_delete` → `recover_offer_live`.
    ///
    /// DIFFERENTIAL (the L28 sub-clause): rows (d) and (e) are the SAME empty-stack state and
    /// differ only in the record's folder, so the pair proves the predicate reads the folder at
    /// all — an assertion `f(x) == f(x)` could not.
    ///
    /// FALSIFIER (L28) — the exact asserts that redden:
    ///   • drop the folder guard (`delete_rec_dir.is_some()`) → row (e) fails: a record left in
    ///     another folder would light a control whose click can only produce the "another folder"
    ///     refusal;
    ///   • drop the delete arm from `live_undo_arm` (the stack alone) → row (d) fails: the
    ///     recoverable delete is exactly the case where the stack is empty and Ctrl+Z still does
    ///     something;
    ///   • drop the move arm → row (g) fails, which is the round's own addition;
    ///   • swap the tuple's two fields → rows (b) and (c) fail.
    ///
    /// v0.8.186 (U1 / F-B): rows (g)–(j) add the MOVE record, which joined Ctrl+Z this round. The
    /// signature carries stamps now because the predicate is `live_undo_arm(...).is_some()` — the
    /// dispatch itself — rather than a second spelling of it.
    #[test]
    fn the_cull_history_rows_are_armed_by_on_undos_own_branches() {
        let cur = "D:/shoot";
        let del = |d: &'static str| Some((d, 10u64));
        let mv = |d: &'static str, n: usize| Some((d, n, 20u64));
        // The published PAIR: `can-cull-undo` is "some arm would fire", `can-cull-redo` is the
        // second field. Reading the tuple this way is exactly what the tick does.
        let armed = |a: (Option<UndoArm>, bool)| (a.0.is_some(), a.1);
        // (a) nothing at all — both dead.
        assert_eq!(armed(cull_undo_armed(None, 0, None, cur, None)), (false, false));
        // (b) a rating/rotation edit on the stack — undo only (a fresh edit clears redo).
        assert_eq!(armed(cull_undo_armed(Some(1), 0, None, cur, None)), (true, false));
        // (c) an undo just happened — redo only.
        assert_eq!(armed(cull_undo_armed(None, 1, None, cur, None)), (false, true));
        // (d) THE DELETE ARM: empty stack + a record from THIS folder ⇒ Ctrl+Z recovers, so the
        //     rows must be live. There is deliberately no redo-of-delete.
        assert_eq!(armed(cull_undo_armed(None, 0, del(cur), cur, None)), (true, false));
        // (e) …and the same state with a FOREIGN record stays dark: `on_recover_delete` refuses
        //     it, and an enabled control may not resolve to a refusal.
        assert_eq!(armed(cull_undo_armed(None, 0, del("E:/other"), cur, None)), (false, false));
        // (f) THE BOTH-EMPTY DEGENERATE CASE, and it is the row that actually pins the
        //     photo-less-landing term (v0.8.184 verify: the first draft passed `Some(cur)` with an
        //     empty scanned dir, which stays false with the term REMOVED too — "D:/shoot" == "" is
        //     false either way — so it only duplicated row (e) and pinned nothing). With BOTH
        //     empty, deleting `!scanned_dir.is_empty()` from `recover_offer_live` makes "" == ""
        //     true and this row flips to (true, false). That is the F20/M6 rule: a photo-less
        //     landing moved the scan domain, so the offer retires rather than reading the
        //     both-empty case as agreement.
        assert_eq!(armed(cull_undo_armed(None, 0, del(""), "", None)), (false, false));
        // ── v0.8.186 (U1 / F-B): THE MOVE ARM ────────────────────────────────────────────────
        // (g) a live move record from THIS folder arms Undo — the whole point of the round, and
        //     the state a user reaches by pressing "Move rejected" and nothing else.
        assert_eq!(armed(cull_undo_armed(None, 0, None, cur, mv(cur, 12))), (true, false));
        // (h) DIFFERENTIAL against (g) on the FOLDER alone: the same record tagged elsewhere must
        //     not arm anything — `on_undo_move` returns without touching a file, so a lit control
        //     would be an enabled no-op (L15/L21).
        assert_eq!(armed(cull_undo_armed(None, 0, None, cur, mv("E:/other", 12))), (false, false));
        // (i) DIFFERENTIAL against (g) on the PAIR COUNT alone: an emptied record is nothing to
        //     undo. Drop `pairs > 0` from `move_undo_live` and this row flips.
        assert_eq!(armed(cull_undo_armed(None, 0, None, cur, mv(cur, 0))), (false, false));
        // (j) …and the move NEVER arms redo: there is deliberately no re-move, exactly as there is
        //     no re-delete. Delete the `redo_len > 0` and give the pair the arm's answer and this
        //     row reddens on its second field.
        assert!(!armed(cull_undo_armed(None, 0, None, cur, mv(cur, 12))).1);
    }

    /// v0.8.186 (fix wave, review finding 5) — **the Undo control greys for the ONE arm that can
    /// still be refused after it is armed.**
    ///
    /// `on_undo_move` refuses while another file operation
    /// holds `sel_busy`; the other two arms have no such gate. So "armed" and "clickable" are not
    /// the same question for the move, and the pill has to answer the second one.
    ///
    /// DIFFERENTIAL (the L28 sub-clause): every row appears in BOTH busy states, so the table
    /// proves the term is read for the move arm and NOT read for the others — an `f(x) == f(x)`
    /// pair could not.
    ///
    /// FALSIFIER (L28): drop the `op_busy` term and row (b) fails; widen it to every arm
    /// (`Some(_) => !op_busy`) and rows (d) and (f) fail — the delete recovery and a plain
    /// rating undo would go grey during any background copy, which is a control greyed for a
    /// refusal that would never have happened.
    #[test]
    fn the_undo_control_greys_only_for_the_arm_another_operation_can_refuse() {
        // (a) the move arm, idle ⇒ clickable.
        assert!(undo_control_enabled(Some(UndoArm::Move(9)), false));
        // (b) the move arm, an op in flight ⇒ GREY. `on_undo_move` would refuse this click outright.
        assert!(!undo_control_enabled(Some(UndoArm::Move(9)), true));
        // (c)+(d) the delete arm is unaffected in both states: `on_recover_delete` never checks
        //         `sel_busy`, so greying it would refuse a click that would have worked.
        assert!(undo_control_enabled(Some(UndoArm::Delete(9)), false));
        assert!(undo_control_enabled(Some(UndoArm::Delete(9)), true));
        // (e)+(f) …and the stack arms are pure in-memory edits.
        assert!(undo_control_enabled(Some(UndoArm::Stack(9)), false));
        assert!(undo_control_enabled(Some(UndoArm::Stack(9)), true));
        // (g)+(h) nothing armed is never enabled, busy or not.
        assert!(!undo_control_enabled(None, false));
        assert!(!undo_control_enabled(None, true));
    }

    /// v0.8.186 (U1 / F-A) — **THE ROUND'S HEADLINE FALSIFIER: Ctrl+Z REACHES THE NEWEST ACT.**
    ///
    /// Falcon keeps three reversible histories — the cull stack, the delete record, the move
    /// record — and until this round only the first two were on Ctrl+Z, ordered by v0.8.37's
    /// PROXY: *"an empty stack + a live delete record means the delete is the latest reversible
    /// action"*. That proxy was sound for those two while the delete's own re-scan emptied the
    /// stack (a same-folder re-scan keeps it by file since 2 November).
    ///
    /// IT CANNOT ORDER THE TWO RECORDS AGAINST EACH OTHER, and row (2) is the reachable sequence
    /// that proves it: delete a photo, then Move rejected. Both ops re-scan, so the stack is empty;
    /// neither op clears the other's record and both are tagged with the same folder, so BOTH are
    /// live. The proxy answers "the delete" — so Ctrl+Z would restore files from the Recycle Bin
    /// while the move the photographer had just made stayed done. RED-FIRST: implement
    /// `live_undo_arm` as the proxy (stack first, then the folder-checked delete record, then the
    /// move record — the order the shipped code checked them in) and this test panics at row (2)
    /// with `left: Some(Delete(30))`, `right: Some(Move(40))`. That run was taken before the real
    /// dispatch was written (v0.8.186 red-first gate). Row (5) reddens under the same proxy too —
    /// a rule that always prefers the stack cannot answer `all(7, 9, 8)` with `Delete(9)` — but the
    /// test stops at the first, and row (2) is the one that describes a photographer's afternoon.
    ///
    /// FALSIFIER (L28), the other asserts and what reddens each. TWO EARLIER ENTRIES HERE WERE
    /// INERT and are replaced (the fix wave's hunter caught them): "change `>` to `>=`" and "make
    /// the stack lose ties to the records" both name TIE behaviour, and there are no ties — the
    /// stamps come off one monotonic counter, which is the property
    /// `the_act_stamp_counter_never_repeats_itself` (main.rs) now pins rather than assumes. Neither
    /// edit could redden anything. The real ones:
    ///   • flip `>` to `<` in `undo_arm` (prefer the OLDEST) → rows (1), (2) and (5) all fail;
    ///   • drop any one candidate from `undo_arm`'s array → row (5)'s three readings fail, one per
    ///     dropped arm, which is why that row reads the same three stamps three ways;
    ///   • drop the `recover_offer_live` filter from `live_undo_arm` → row (6) fails;
    ///   • drop `move_undo_live` → row (7) fails;
    ///   • return `best` before the loop finishes (take the FIRST candidate rather than the max) →
    ///     row (2) fails, because the stack is empty there and the delete is enumerated first.
    #[test]
    fn ctrl_z_reaches_the_newest_of_the_three_histories() {
        let cur = "D:/shoot";
        // (1) A2 PRESERVED: an edit made AFTER a delete is popped first — the rule v0.8.37 shipped,
        //     now a consequence of the stamps rather than of the empty-stack proxy.
        assert_eq!(
            live_undo_arm(Some(31), Some((cur, 30)), cur, None),
            Some(UndoArm::Stack(31))
        );
        // (2) THE HEADLINE: delete (30) → Move rejected (40). Both re-scans emptied the stack;
        //     both records are live in this folder. The move is newer, so the move is what Ctrl+Z
        //     undoes. The crude rule answers Delete(30) here and ONLY here.
        assert_eq!(
            live_undo_arm(None, Some((cur, 30)), cur, Some((cur, 12, 40))),
            Some(UndoArm::Move(40))
        );
        // (3) …AND THE MIRROR SEQUENCE, which the crude rule gets right by luck: Move rejected
        //     (40) → delete (50) ⇒ the delete. Without this row (2) alone could be satisfied by a
        //     rule that simply always prefers the move.
        assert_eq!(
            live_undo_arm(None, Some((cur, 50)), cur, Some((cur, 12, 40))),
            Some(UndoArm::Delete(50))
        );
        // (4) NOTHING LIVE ⇒ no arm. `on_undo` keeps the cross-folder nudge as its own last arm;
        //     it is deliberately not a candidate here, because the surfaces light on `is_some()`.
        assert_eq!(live_undo_arm(None, Some(("E:/other", 30)), cur, None), None);
        assert_eq!(live_undo_arm(None, None, cur, None), None);
        // (5) ALL THREE LIVE: the newest wins whichever one it is — the same three stamps, read
        //     three ways, so no arm can be hard-wired to win.
        let all = |a, b, c| live_undo_arm(Some(a), Some((cur, b)), cur, Some((cur, 12, c)));
        assert_eq!(all(9, 8, 7), Some(UndoArm::Stack(9)));
        assert_eq!(all(7, 9, 8), Some(UndoArm::Delete(9)));
        assert_eq!(all(8, 7, 9), Some(UndoArm::Move(9)));
        // (6) THE DELETE FOLDER GATE, differential against (3): the same two records, the record's
        //     folder changed and nothing else ⇒ the move wins instead.
        assert_eq!(
            live_undo_arm(None, Some(("E:/other", 50)), cur, Some((cur, 12, 40))),
            Some(UndoArm::Move(40))
        );
        // (7) THE MOVE FOLDER GATE, differential against (2): the same two records, the move's tag
        //     changed and nothing else ⇒ the delete wins instead. This is the "move in folder A,
        //     swap to B" row — the move arm is not offered at all.
        assert_eq!(
            live_undo_arm(None, Some((cur, 30)), cur, Some(("E:/other", 12, 40))),
            Some(UndoArm::Delete(30))
        );
        // (8) THE LABEL rides the arm and nothing else (U2): only the move renames the button.
        assert_eq!(undo_pill_label(Some(UndoArm::Move(40))), "Undo move");
        assert_eq!(undo_pill_label(Some(UndoArm::Delete(40))), "Undo");
        assert_eq!(undo_pill_label(Some(UndoArm::Stack(40))), "Undo");
        assert_eq!(undo_pill_label(None), "Undo");
    }

    /// v0.8.186 (U3 / F-D) — **the linkage rims find their row by STAMP, or find nothing.**
    ///
    /// FALSIFIER (L28): return `0` instead of `-1` for the no-match case and rows (b)/(c) fail —
    /// and the app would rim the newest event row for an act it does not describe, which is the
    /// defect this sentinel exists to prevent. Match on `Some(t) == s` without the `Some` (i.e.
    /// treat an untagged row as a match) and row (c) fails.
    #[test]
    fn the_rim_target_row_is_found_by_stamp() {
        let rows = [Some(7u64), None, Some(4), Some(2)];
        // (a) a tagged row exists ⇒ its index, in the model's own newest-first order.
        assert_eq!(seq_row_index(rows.into_iter(), Some(4)), 2);
        assert_eq!(seq_row_index(rows.into_iter(), Some(7)), 0);
        // (b) the act has no row (the case the PINNED row exists for — U4) ⇒ −1.
        assert_eq!(seq_row_index(rows.into_iter(), Some(5)), -1);
        // (c) nothing is armed at all ⇒ −1, and the untagged rows must not absorb it.
        assert_eq!(seq_row_index(rows.into_iter(), None), -1);
        assert_eq!(seq_row_index([None, None].into_iter(), Some(1)), -1);
        // (d) empty model ⇒ −1 (the panel's own empty state).
        assert_eq!(seq_row_index(std::iter::empty(), Some(1)), -1);
    }

    /// v0.8.186 (U4) — **the pinned row's sentence is the app's existing verb grammar, read off
    /// the transition** (the entry stores what to RESTORE, so the verb lives in the difference).
    ///
    /// FALSIFIER (L28): compare against the entry's own values instead of the live ones and every
    /// row below reports the opposite direction ("Unflagged" for a flag); drop the empty-subject
    /// guard and the stale-index row returns a bare " — ".
    #[test]
    fn the_last_action_sentence_names_what_just_happened() {
        // The sentence reads the entry's values and the live ones: which photo the entry names does
        // not enter it, so each entry here is for a photo of a list of twelve.
        let ids = crate::identity::test_ids(12);
        let id = |at: usize| ids.id_at(at).expect("an id for every photo of the list");
        let cull = |pr, pm| UndoEntry::Cull { id: id(3), rating: pr, mark: pm };
        // A flag: prior mark 0, live mark FLAG. Same table `note_offscreen_edit` speaks.
        assert_eq!(last_act_sentence(&cull(0, 0), "HWU_1234", 0, MARK_FLAG), "Flagged — HWU_1234");
        // …and its undo direction, from the same pair read the other way.
        assert_eq!(last_act_sentence(&cull(0, MARK_FLAG), "HWU_1234", 0, 0), "Unflagged — HWU_1234");
        // A rating, set and cleared.
        assert_eq!(last_act_sentence(&cull(0, 0), "HWU_1235", 3, 0), "Rated 3 — HWU_1235");
        assert_eq!(last_act_sentence(&cull(3, 0), "HWU_1235", 0, 0), "Rating cleared — HWU_1235");
        // A rotation names no angle: the entry holds the prior DELTA, and "Rotated" is the verb the
        // rotate path's own off-screen notice uses.
        assert_eq!(
            last_act_sentence(&UndoEntry::Rot { name: "a.jpg".into(), id: id(0), delta: 0 }, "HWU_1236", 0, 0),
            "Rotated — HWU_1236"
        );
        // The grouped acts speak in counts, in `bulk_done_sentence` / `bulk_rate_done`'s words.
        let bulk = |verb, n: usize| UndoEntry::Bulk {
            edits: (0..n).map(|i| (id(i), 0, 0u8)).collect(),
            verb,
        };
        assert_eq!(last_act_sentence(&bulk("Flag", 12), "", 0, MARK_FLAG), "Flagged 12 photos");
        assert_eq!(last_act_sentence(&bulk("Reject", 1), "", 0, MARK_REJECT), "Rejected 1 photo");
        assert_eq!(last_act_sentence(&bulk("Rating", 4), "", 5, 0), "Rated 4 photos 5★");
        assert_eq!(last_act_sentence(&bulk("Clear", 3), "", 0, MARK_FLAG), "Unmarked 3 photos");
        // NOTHING HONEST TO SAY ⇒ "" ⇒ the row is not mounted: an unnamed subject (a stale index
        // after a rescan), and an act whose values did not move.
        assert_eq!(last_act_sentence(&cull(0, 0), "", 0, MARK_FLAG), "");
        assert_eq!(last_act_sentence(&cull(0, 0), "HWU_1234", 0, 0), "");
        assert_eq!(last_act_sentence(&bulk("Flag", 0), "", 0, MARK_FLAG), "");
    }
}
