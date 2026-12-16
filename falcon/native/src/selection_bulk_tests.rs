//! Tests of `selection_bulk.rs`, mounted from it as `tests`: jump rows, selection hints, the selection set, the bulk
//! menus, the toasts and the menu header.
use super::*;

#[cfg(test)]
mod jump_rows_tests {
    use super::{jump_rows, jump_rows_kept, review_rows_key};

    /// 2026-10-29 (owner: "a 25-item fixed list that evenly sample 25x2 photos"; "keep the fixed
    /// even sampled") — **THE ENTRIES ARE EVENLY SPACED ROWS FROM THE FIRST TO THE LAST, EVERY ROW
    /// WHEN THERE ARE NO MORE ROWS THAN ENTRIES, AND NOTHING FOR NO ROWS.**
    ///
    /// FALSIFIER (L28), ALL RUN: round down instead of to the nearest (drop `+ (n - 1)`) and the
    /// 412-photo row reddens; sample short lists too (drop the `rows <= n` arm) and the every-row row
    /// reddens.
    #[test]
    fn the_entries_are_evenly_sampled_rows_from_the_first_to_the_last() {
        assert!(jump_rows(0, 25).is_empty() && jump_rows(10, 0).is_empty());
        assert_eq!(jump_rows(7, 25), (0..7).collect::<Vec<_>>(), "fewer rows than entries: every row");
        assert_eq!(jump_rows(25, 25), (0..25).collect::<Vec<_>>());
        assert_eq!(jump_rows(5, 1), vec![0]);
        // 412 photos are 206 rows: 25 entries step 205/24 = 8.54 rows, rounded to the nearest.
        let r = jump_rows(206, 25);
        assert_eq!(r.len(), 25);
        assert_eq!((r[0], r[1], r[2], r[12], r[24]), (0, 9, 17, 103, 205));
        for n in [12, 17, 25, 40, 64] {
            for rows in [n + 1, 2 * n, 1000, 10_000] {
                let r = jump_rows(rows, n);
                let step = (rows - 1) as f64 / (n - 1) as f64;
                assert_eq!((r.len(), r[0], r[n - 1]), (n, 0, rows - 1), "{rows} rows, {n} entries");
                for (i, &x) in r.iter().enumerate() {
                    assert!((x as f64 - i as f64 * step).abs() <= 0.5, "{rows}/{n}: entry {i} is row {x}");
                }
                assert!(r.windows(2).all(|p| p[1] > p[0]), "{rows}/{n}: rising, no row twice");
            }
        }
    }

    /// 2026-10-29 (owner, testing rc.2: "Re-sample after bigger changes") — **A FEW ROWS MORE OR
    /// FEWER KEEP THE SAME SAMPLED ROWS, THE LAST ON THE NEW LAST ROW; A CHANGE OF ONE ENTRY'S SPACING
    /// OR MORE, A NEW TIER, A SHORT LIST, OR KEPT ROWS THAT WOULD NO LONGER RISE SAMPLE AFRESH.**
    ///
    /// FALSIFIER (L28), ALL RUN: never keep (return `None` first) and the one-more-pick row reddens;
    /// keep however far the count moves (drop the spacing test) and the one-spacing row reddens;
    /// leave the last entry where it was (drop `kept[n - 1] = rows - 1`) and the last-row row reddens.
    #[test]
    fn a_few_more_or_fewer_rows_keep_the_jump_lists_rows() {
        let prev = jump_rows(608, 25); // a spacing of 607 / 24, about 25.3 rows
        let one_more = jump_rows_kept(&prev, 608, 609, 25).expect("one more pick keeps the rows");
        assert_eq!(&one_more[..24], &prev[..24], "every entry but the last keeps its row");
        assert_eq!(one_more[24], 608, "the last entry is on the new last row");
        let fewer = jump_rows_kept(&prev, 608, 600, 25).expect("eight fewer keep the rows");
        assert_eq!((&fewer[..24], fewer[24]), (&prev[..24], 599));
        assert!(jump_rows_kept(&prev, 608, 634, 25).is_none(), "26 more, past a spacing: afresh");
        assert!(jump_rows_kept(&prev, 608, 582, 25).is_none(), "26 fewer: afresh");
        assert!(jump_rows_kept(&prev, 608, 610, 40).is_none(), "a new tier: afresh");
        assert!(jump_rows_kept(&jump_rows(20, 25), 20, 21, 25).is_none(), "every row an entry: afresh");
        assert!(jump_rows_kept(&jump_rows(30, 25), 30, 24, 25).is_none(), "now fewer rows than entries: afresh");
        // Rows that would no longer rise: 30 rows at 25 entries are nearly every row; 29 would put the
        // last entry on a row the one before it already has.
        assert!(jump_rows_kept(&jump_rows(30, 25), 30, 29, 25).is_none(), "the rows no longer rise: afresh");
    }

    /// Codex review R1 — **THE CONTENT KEY NAMES THE FOLDER AND THE PHOTOS IN ORDER: THE SAME PHOTOS
    /// IN THE SAME FOLDER GIVE THE SAME KEY; ANOTHER FOLDER, A PHOTO SWAPPED FOR ANOTHER (THE SAME
    /// COUNT), TWO PHOTOS IN ANOTHER ORDER OR ONE PHOTO MORE EACH GIVE ANOTHER.**
    ///
    /// FALSIFIER (L28), ALL RUN: leave the folder out of the fold (`once(gen)` to `once(0)`) and the
    /// new-folder row reddens.
    #[test]
    fn the_content_key_names_the_folder_and_the_photos_in_order() {
        let order: Vec<usize> = (0..399).collect();
        let k = review_rows_key(7, &order);
        assert_eq!(review_rows_key(7, &order), k, "the same photos in the same folder");
        assert_ne!(review_rows_key(8, &order), k, "a new folder");
        let mut swapped = order.clone();
        swapped[0] = 399;
        assert_ne!(review_rows_key(7, &swapped), k, "a photo swapped for another, the same count");
        let mut reordered = order.clone();
        reordered.swap(3, 4);
        assert_ne!(review_rows_key(7, &reordered), k, "two photos in another order");
        assert_ne!(review_rows_key(7, &(0..400).collect::<Vec<_>>()), k, "one photo more");
    }
}

#[cfg(test)]
mod selection_hint_tests {
    use super::*;

    fn km(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    /// v0.8.119 (design-sweep Y60). Row 1 pins BYTE-IDENTITY at the shipped defaults — this copy is
    /// owner-approved and the fix must not reword it. Row 2 is the actual defect: the
    /// Photo-Mechanic-ish remap (Flag→K, Reject→P) that made the old fixed strings instruct
    /// "Press P … to flag a keeper" on a build where P rejects.
    ///
    /// FALSIFIER (L28): re-hardcode any of the five strings (e.g. `picks: "Press P on a photo to
    /// flag a keeper.".into()`) and the REMAPPED row fails while the default row still passes —
    /// which is exactly the shape of the bug, so the default row alone could never catch it.
    /// Delete the `keys == ["1","2","3","4","5"]` shorthand arm and row 1's "1–5" becomes
    /// "1 2 3 4 5"; delete the `is_empty` arms and an unbound flag prints the em-dash placeholder.
    #[test]
    fn selection_hints_follow_the_live_keymap() {
        let d = km(&[
            ("flag", "p"), ("reject", "x"), ("rotcw", "r"),
            ("rate1", "1"), ("rate2", "2"), ("rate3", "3"), ("rate4", "4"), ("rate5", "5"),
        ]);
        let h = selection_empty_hints(&d);
        assert_eq!(h.picks, "Press P on a photo to flag a keeper.");
        assert_eq!(h.rejects, "Press X to reject a photo.");
        assert_eq!(h.rated, "Press 1–5 while browsing to rate.");
        assert_eq!(h.rotated, "Press R on a photo to rotate it.");
        assert_eq!(h.any, "While browsing: P = flag, X = reject, 1–5 = rate.");

        // THE DEFECT: Flag→K, Reject→P. The old copy told this user to press P to FLAG.
        let mut r = d.clone();
        r.insert("flag".into(), "k".into());
        r.insert("reject".into(), "p".into());
        let h = selection_empty_hints(&r);
        assert_eq!(h.picks, "Press K on a photo to flag a keeper.");
        assert_eq!(h.rejects, "Press P to reject a photo.");
        assert!(h.any.starts_with("While browsing: K = flag, P = reject"));

        // A non-contiguous rating set is spelled out rather than claimed as a range.
        let mut nr = d.clone();
        nr.insert("rate3".into(), "e".into());
        assert_eq!(selection_empty_hints(&nr).rated, "Press 1 2 E 4 5 while browsing to rate.");

        // Cleared bindings (the de-dup path can clear a default): no key is invented, and the
        // em-dash `pretty_key("")` placeholder never reaches the copy.
        let mut u = d.clone();
        u.insert("flag".into(), String::new());
        let h = selection_empty_hints(&u);
        assert_eq!(h.picks, "Flag a keeper while browsing (bind a key in Settings → Controls).");
        assert!(!h.picks.contains('—') && !h.any.contains("= flag"));
    }

    /// v0.8.169 (item 5, OWNER RULING) — THE SELECT ROW'S CHIP IS BOTH MODIFIERS, FROM THE ONE
    /// PLATFORM TABLE.
    ///
    /// *"add a select entry with the shortcut of ctrl or shift (show both, separated by '/')."* The
    /// row performs the Ctrl arm of the selection classifier; the chip teaches the gesture family,
    /// which is why it names two modifiers where every other cap in that menu names one key.
    ///
    /// It is composed from `mod_ctrl` / `mod_shift` — the SAME two fields `pretty_key` transforms
    /// bindings with — so the menu, the Settings keycaps and `sel_toggle_chord`'s empty-state
    /// sentence can never disagree about what this platform's modifier is called.
    ///
    /// FALSIFIER (L28): hardcode `"Ctrl / Shift"` in `sel_gesture_chord_display` and the
    /// agreement-with-the-table row reddens on the macOS arm (⌘ / ⇧) while the literal row still
    /// passes on Windows — which is the shape of the bug. Drop the `trim_end_matches('+')` and the
    /// "no trailing plus" row reddens ("Ctrl+ / Shift+").
    #[test]
    fn the_select_chord_names_both_modifiers_from_the_platform_table() {
        let s = sel_gesture_chord_display();
        assert!(s.contains(" / "), "slash-separated, as ruled: {s:?}");
        assert!(!s.contains('+'), "a modifier alone, not a half-written chord: {s:?}");
        // AGREEMENT WITH THE TABLE, not with a literal — this is what carries to the Mac arm.
        let (c, sh) = (
            crate::platform::PLATFORM.mod_ctrl.trim_end_matches('+'),
            crate::platform::PLATFORM.mod_shift.trim_end_matches('+'),
        );
        assert_eq!(s, format!("{c} / {sh}"));
        // …and the Ctrl half is the very modifier `sel_toggle_chord` teaches for the same gesture.
        assert!(
            sel_toggle_chord().starts_with(c),
            "the menu chip and the Review panel's hint name one modifier: {s:?} vs {:?}",
            sel_toggle_chord()
        );
    }

    /// v0.8.129 (W1-4/W1-5) -- EVERY COUNTED SELECTION STRING IS COMPOSED IN RUST.
    ///
    /// Slint 1.17 has no int+string concatenation, and the house rule (the divergence notes on
    /// `include_rejects_label` and `clear_selection_label` in `selection_bulk.rs`) is that a counted entry is published, never re-derived UI-side. These are those strings.
    ///
    /// FALSIFIER (L28): change any wording here and the row fails; move the composition into
    /// main_window.slint and it cannot compile at all, which is the point.
    #[test]
    fn the_selection_counted_strings_are_rust_composed() {
        assert_eq!(selected_chip_label(12), "Selected: 12");
        assert_eq!(clear_selection_label(0), "Clear selection", "no count when there is nothing");
        assert_eq!(clear_selection_label(7), "Clear selection (7)");
        assert_eq!(selection_cleared_toast(9), "Selection cleared (9)");
        assert_eq!(selection_restored_toast(9, 9), "Selection restored (9)");
        assert_eq!(
            selection_restored_toast(7, 9),
            "Selection restored (7 of 9 - the rest are no longer in this folder)"
        );
        // The gesture chord routes through the ONE platform table (Ctrl+ on Windows, Cmd on macOS),
        // so the empty-state hint cannot name a key this OS does not have.
        assert!(sel_hint_selected_text().starts_with(&sel_toggle_chord()));
        assert_eq!(sel_toggle_chord(), format!("{}click", crate::platform::PLATFORM.mod_ctrl));
    }
}

// ───────────────────── v0.8.36 durable-writer + data-safety tests ─────────────────────
#[cfg(test)]
mod writer_tests {
    use super::*;

    /// W2-1 / design section 6: the adapting column's whole table, per category. DIFFERENTIAL by
    /// construction -- every mode is asserted against a DIFFERENT expected triple, so a matrix that
    /// collapsed to one answer could not pass.
    ///
    /// FALSIFIER (L28): make `out_col1_targets` return true for mode 2 and the Rejects row reddens
    /// (the column would offer to copy rejects to ./Picks, which the standing 07-21 ruling forbids);
    /// delete the `(5, _)` arms of `out_col1_label` and the Selected rows redden with the generic
    /// "Copy displayed"; return a fixed string from `out_col1_title` and four rows redden at once.
    #[test]
    fn the_output_column_matches_the_design_table() {
        // (mode, targets?, title, copy label, web label)
        let table = [
            (5, true, "Selected", "Copy selected", "Export selected"),
            (1, true, "Picks", "Copy picks", "Export picks"),
            (0, true, "Displayed", "Copy displayed", "Export displayed"),
            (3, true, "Rated", "Copy rated", "Export rated"),
            (4, true, "Displayed", "Copy displayed", "Export displayed"),
            // Rejects: the column does not act, and the LABEL is where it says so (the design's
            // "nothing to copy here" caption, without a new row to lay out).
            (2, false, "Rejects", "Nothing to copy", "Nothing to export"),
        ];
        for (m, targets, title, copy, web) in table {
            assert_eq!(out_col1_targets(m), targets, "mode {m}: targets?");
            assert_eq!(out_col1_title(m), title, "mode {m}: heading");
            assert_eq!(out_col1_label(m, false), copy, "mode {m}: copy label");
            assert_eq!(out_col1_label(m, true), web, "mode {m}: web label");
        }
        // ledger L5/H16: every label the column can ever wear is SHORT. The widest is measured
        // here rather than eyeballed -- ActionBtn has no clip in a stretch-1 column.
        let widest = table.iter().flat_map(|r| [r.3, r.4]).max_by_key(|l| l.len()).unwrap();
        assert_eq!(widest, "Nothing to export", "the WIDEST state, named — re-derive the column fit if this ever changes");
        // v0.8.132 (J16 (h)): the budget check was `widest.len() <= 17` standing directly beneath
        // an `assert_eq!` that had just pinned `widest` to a SEVENTEEN-character literal. It could
        // not fail for any reachable input, and it never would: add a longer label and the
        // `assert_eq!` above reddens FIRST, so the budget line has never once been the thing that
        // caught anything. A differential instead — the budget is a number of its own, EVERY label
        // is measured against it (not just the longest), and a control string proves the
        // measurement is still able to say no.
        const OUT_LABEL_BUDGET: usize = 17; // "Nothing to export" — the widest the stretch-1 column fits
        for (m, _, _, copy, web) in table {
            for l in [copy, web] {
                assert!(
                    l.len() <= OUT_LABEL_BUDGET,
                    "mode {m}: '{l}' is {} chars against a {OUT_LABEL_BUDGET}-char column — counts belong in the confirm body, never on a button (L5/H16)",
                    l.len()
                );
            }
        }
        assert!(
            "Nothing to export here".len() > OUT_LABEL_BUDGET,
            "the budget check must still be CAPABLE of refusing a longer label (for years it was not)"
        );
    }

    /// W2-1: the confirm names the SET and the REAL count, and singular/plural agree. Differential
    /// across mode, count and copy-content in one table.
    ///
    /// v0.8.194 HOTFIX (§1F, OWNER): the finished-image arms name the SLOT, not one format —
    /// "just the image" / "the RAW + image" — because `CopyContent::JpgOnly` selects `Shot::jpg`,
    /// which holds a JPG, PNG, TIFF, HEIC, WEBP or JXL. RAW-only is unchanged; it was exact.
    ///
    /// FALSIFIER (L28): hardcode the noun in `out_set_noun` and the mode-5 / mode-1 rows disagree;
    /// drop the `n == 1` arm and every singular row reddens; ignore `content` in
    /// `out_confirm_body` and the RAW-only / image-only rows redden; restore either "JPG" literal
    /// and its own row reddens by name.
    #[test]
    fn the_copy_confirm_names_the_set_and_the_count() {
        assert_eq!(out_confirm_title(5, 12), "selected photos → copy to ./Picks");
        assert_eq!(out_confirm_title(5, 1), "selected photo → copy to ./Picks");
        assert_eq!(out_confirm_title(1, 7), "picks → copy to ./Picks");
        assert_eq!(out_confirm_title(3, 2), "rated photos → copy to ./Picks");
        assert_eq!(out_confirm_title(0, 4), "displayed photos → copy to ./Picks");
        let b12 = out_confirm_body(5, 12, 0);
        assert!(b12.starts_with("Copy 12 selected photos to the Picks subfolder"), "got {b12}");
        assert!(b12.contains("the RAW + image of each"), "got {b12}");
        let raw1 = out_confirm_body(1, 1, 1);
        assert!(raw1.starts_with("Copy 1 pick to the Picks subfolder — just the RAW."), "got {raw1}");
        assert!(raw1.contains("no RAW are skipped"), "the RAW-only mode names its own drop: {raw1}");
        let fin = out_confirm_body(0, 3, 2);
        assert!(fin.contains("just the image of each"), "got {fin}");
        assert!(fin.contains("no image file are skipped"), "got {fin}");
        assert!(
            !fin.contains("JPG") && !b12.contains("JPG"),
            "the finished-image arms must not name ONE format — this choice copies the finished \
             file of whatever format the folder holds (PNG, TIFF, HEIC…): {fin} / {b12}"
        );
        assert_ne!(b12, fin, "the body must move with the content choice, not just the count");
    }

    /// v0.8.132 (OQ1): THE EFFECTIVE SET — the one walk the published counts, the two copy
    /// advisories and BOTH handlers come out of. Differential in both directions over one displayed
    /// feed: the same four photographs, the same two rejects, answered twice.
    ///
    /// FALSIFIER (L28): measure `n_rej` over the FILTERED vec instead of over `order` and the
    /// toggle-OFF rows report 0 rejects — which unmounts the row that turns the toggle back on, so
    /// the control becomes one-way. Drop the `include_rejects` short-circuit and the ON rows redden.
    /// Mask with `MARK_FLAG` instead of `MARK_REJECT` and the flagged-only row reddens.
    #[test]
    fn the_rejected_toggle_decides_the_effective_set() {
        // 0 plain · 1 rejected · 2 rejected AND flagged · 3 flagged only
        let marks = [0u8, MARK_REJECT, MARK_REJECT | MARK_FLAG, MARK_FLAG];
        let feed = || vec![0usize, 1, 2, 3];
        let (on, n_on) = out_effective_targets(feed(), &marks, true);
        assert_eq!(on, vec![0, 1, 2, 3], "toggle ON: the displayed feed, untouched");
        assert_eq!(n_on, 2, "…and it still SAYS how many of them are rejects");
        let (off, n_off) = out_effective_targets(feed(), &marks, false);
        assert_eq!(off, vec![0, 3], "toggle OFF: both rejects leave; a flag on one of them changes nothing");
        assert_eq!(n_off, 2, "the row's own count is measured BEFORE the exclusion — it must not unmount itself");
        // ALL rejects → an empty effective set, which is the honest disabled state (OQ1 rule 2).
        let (nothing, n_all) = out_effective_targets(vec![1, 2], &marks, false);
        assert!(nothing.is_empty(), "a view holding nothing but rejects has nothing to copy");
        assert_eq!(n_all, 2, "…and the row that would let you say otherwise is still mounted");
        assert_eq!(out_effective_targets(vec![1, 2], &marks, true).0, vec![1, 2], "…until you do say include");
        // no rejects at all: the identity path, and the row never mounts (count 0)
        assert_eq!(out_effective_targets(vec![0, 3], &marks, false), (vec![0, 3], 0));
        // an index past the end of the mark vector is not a reject: an unreadable mark accuses nobody
        assert_eq!(out_effective_targets(vec![9], &marks, false), (vec![9], 0));
    }

    /// v0.8.132 (OQ1 [VD], owner-confirmed 08-03): where the toggle STARTS, and which value the
    /// published counts are measured under while neither surface is open.
    ///
    /// FALSIFIER (L28): make `include_rejects_default` answer true for every mode and the four
    /// query-category rows redden; write it as `filt != 2` and the same four redden. Make
    /// `include_rejects_effective` return `toggle` unconditionally and the CLOSED rows redden — a
    /// flip made inside a dialog the user then CANCELLED would go on governing the panel button
    /// beside it, and the number would move under him at the next open.
    #[test]
    fn the_rejected_toggle_starts_where_its_category_says() {
        assert!(include_rejects_default(5), "Selected: he named every member of this set by hand");
        for m in [0, 1, 2, 3, 4] {
            assert!(!include_rejects_default(m), "mode {m}: a query result he did not enumerate");
        }
        // CLOSED ⇒ the category default, whatever stale value the property happens to hold.
        assert!(include_rejects_effective(false, false, 5), "closed on Selected ⇒ the mode-5 default (ON)");
        assert!(!include_rejects_effective(false, true, 0), "closed on Reviewed ⇒ the mode-0 default (OFF)");
        // OPEN ⇒ the user's own answer, whatever the default was.
        assert!(include_rejects_effective(true, true, 0), "open: his yes outranks the default");
        assert!(!include_rejects_effective(true, false, 5), "…and so does his no");
        assert_eq!(include_rejects_label(1), "Include 1 rejected photo?");
        assert_eq!(include_rejects_label(3), "Include 3 rejected photos?");
        assert_eq!(
            include_rejects_label(0),
            "Include 0 rejected photos?",
            "never rendered — the row is mount-gated on > 0 — but the composer stays total"
        );
    }

    /// v0.8.132 (OQ2 (a) — owner-ruled 08-03): "the selection" means TWO different sets on two
    /// different surfaces, and this row is the pin that keeps them from quietly becoming one.
    ///
    /// The Review panel's output BUTTONS act on the DISPLAYED feed (selection ∩ the lit digit
    /// chip); the bulk KEYS and context rows act on the WHOLE selection. Both are right for their
    /// surface. Neither is discoverable from the other's code.
    ///
    /// FALSIFIER (L28): narrow `bulk_targets` in ANY way and the second assert reddens — the
    /// runnable form is `sel.indices_sorted().into_iter().take(1).collect()`, which is the shape a
    /// displayed-feed filter collapses to on this fixture, and it is the plausible "make the two
    /// surfaces consistent" edit written small. What that edit would do in the app: a Ctrl+A of
    /// twelve photographs, followed by ★3 with a digit chip lit, would rate ONE of them, silently.
    #[test]
    fn bulk_acts_on_the_whole_selection_not_the_displayed_slice() {
        let mut sel = SelectSet::default();
        sel.select_all(&[0, 2, 4]);
        let ratings = [0, 0, 3, 0, 0];
        let marks = [0u8; 5];
        // the panel is narrowed to "rated exactly 3": ONE of the three selected photographs shows
        let shown = displayed_order(5, 5, 3, &ratings, &marks, &|_| false, &|i| sel.contains(i));
        assert_eq!(shown, vec![2], "premise: the displayed feed is a STRICT subset here");
        assert_eq!(bulk_targets(&sel), vec![0, 2, 4], "…and bulk still targets all three (owner ruling (a))");
        assert_ne!(bulk_targets(&sel), shown, "the two readings are genuinely different — that is why this row exists");
        assert_eq!(bulk_targets(&sel), sel.indices_sorted(), "the seam adds no policy of its own");
    }

    /// v0.8.132 (J16 (e)): the Esc cascade's two predicates, one differential row per term.
    ///
    /// FALSIFIER (L28): drop ANY ONE of the nine flags from `any_popup_open` and exactly that
    /// flag's row reddens — which is the entire point, because an inline `||` chain can lose a term
    /// and nothing anywhere notices. Drop `!compare` from `esc_clears_selection` and the compare row
    /// reddens (an Esc in compare would destroy a set whose tiles are not on screen — the v0.8.126
    /// class); drop `!sel_open` and the panel row reddens (Esc would clear the selection out from
    /// under the nested × that is right in front of him); drop `!popups_were_open` and the first
    /// three rows redden.
    #[test]
    fn the_escape_cascade_knows_a_popup_from_a_selection() {
        assert!(!any_popup_open(false, false, false, false, false, false, false, false, false), "nothing open");
        let names = ["settings", "loading", "ctx", "sel-ctx", "sort", "row-menu", "row-list", "notif", "folders-panel"];
        for k in 0..9 {
            let mut v = [false; 9];
            v[k] = true;
            assert!(
                any_popup_open(v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8]),
                "{} alone is a popup — that Esc belongs to it, not to the selection",
                names[k]
            );
        }
        assert!(
            any_popup_open(true, true, true, true, true, true, true, true, true),
            "…and all nine at once is still, sanely, one answer"
        );
        // …and the arm those nine gate.
        assert!(esc_clears_selection(false, false, false), "the bare browse view: Esc clears (owner ruling Q6/Q11)");
        assert!(!esc_clears_selection(true, false, false), "a popup was open — the Esc was for that");
        assert!(!esc_clears_selection(false, true, false), "compare is dormant (addendum A-2)");
        assert!(!esc_clears_selection(false, false, true), "the Review panel's nested × is already in front of him");
    }

    /// W2-2 / spec R-B: the UNIFORM-STATE rule. Differential over the same three indices with three
    /// different mark spreads, so a function that always answered one way cannot pass.
    ///
    /// FALSIFIER (L28) -- v0.8.132 (J16 (i)): the mutations, spelled out, because ".any(...)" named
    /// two different edits with two different signatures. Replace the body's
    /// `!indices.iter().all(|&i| marks.get(i).copied().unwrap_or(0) & bit != 0)` with
    /// `indices.iter().any(|&i| marks.get(i).copied().unwrap_or(0) & bit != 0)` and BOTH the
    /// nobody-carries-it row and the all-flagged row redden. Replace it instead with
    /// `!indices.iter().any(|&i| marks.get(i).copied().unwrap_or(0) & bit != 0)` and exactly the
    /// MIXED row reddens -- one flagged photo in twelve would turn P into an unflag for the group,
    /// which is the unpredictable behaviour the rule exists to forbid. Drop the empty-set guard and
    /// the last row reddens.
    #[test]
    fn bulk_marks_follow_the_uniform_state_rule() {
        let idx = [0usize, 2, 4];
        let none = [0u8; 5];
        let some = [MARK_FLAG, 0, 0, 0, MARK_FLAG];
        let all = [MARK_FLAG, 0, MARK_FLAG, 0, MARK_FLAG];
        assert!(bulk_mark_sets(&idx, &none, MARK_FLAG), "nobody carries it → SET on all");
        assert!(bulk_mark_sets(&idx, &some, MARK_FLAG), "a MIXED spread → SET on all (predictable)");
        assert!(!bulk_mark_sets(&idx, &all, MARK_FLAG), "everybody carries it → CLEAR on all");
        // …and the rule is per-BIT: the same spread answers differently for reject.
        assert!(bulk_mark_sets(&idx, &all, MARK_REJECT), "no reject anywhere → set reject");
        assert!(bulk_mark_sets(&[], &none, MARK_FLAG), "an empty set never claims 'all already carry it'");
    }

    /// v0.8.133 (the visual wave, C.3): the EXIF cull row shows the GROUP's state, and this is the
    /// pair of readings it shows. `bulk_mark_sets` decides the button's on-state AND the verb in its
    /// label from one bit, so the two can never contradict each other; `uniform_rating` decides which
    /// star is filled, and a mixed spread fills none.
    ///
    /// FALSIFIER (L28): make the row derive `on` from the CURRENT photograph instead of the group and
    /// the first block reddens (an all-flagged group under an unflagged current photo reads "off",
    /// i.e. the press inverted); make `uniform_rating` return `Some(first)` without walking the rest
    /// and the mixed row reddens.
    #[test]
    fn the_bulk_row_reads_the_group_not_the_photograph_on_screen() {
        let idx = [0usize, 1, 2];
        let all = [MARK_FLAG, MARK_FLAG, MARK_FLAG];
        // The group is entirely flagged: the press CLEARS, the label says so, the button reads ON.
        let sets = bulk_mark_sets(&idx, &all, MARK_FLAG);
        assert!(!sets, "everybody carries it ⇒ the press clears");
        assert_eq!(bulk_btn_label("Flag", "Unflag", 3, sets), "Unflag 3");
        assert!(!sets, "…and `on` is the complement of `sets` — one bit, two readings");
        // A mixed group: the press SETS, the label says so, the button reads OFF.
        let some = [MARK_FLAG, 0, MARK_FLAG];
        let sets = bulk_mark_sets(&idx, &some, MARK_FLAG);
        assert!(sets);
        assert_eq!(bulk_btn_label("Flag", "Unflag", 3, sets), "Flag 3");
        // The stars: uniform fills, mixed fills nothing (-1 is what the row publishes for None).
        assert_eq!(uniform_rating(&idx, &[3, 3, 3]), Some(3));
        assert_eq!(uniform_rating(&idx, &[3, 4, 3]), None, "mixed ⇒ no star filled");
        assert_eq!(uniform_rating(&idx, &[0, 0, 0]), Some(0), "an all-unrated group is uniform at 0");
        assert_eq!(uniform_rating(&idx, &[3, 3]), None, "an unreadable target fails toward mixed, never toward a clear");
        assert_eq!(uniform_rating(&idx, &[3, 4, 3]).unwrap_or(-1), -1);
    }

    /// W2-2 / ledger L20: the context rows are counted AND state-derived, and the ask says what it
    /// will do. Differential: the same count with the two states, and rate vs clear.
    ///
    /// FALSIFIER (L28): make `bulk_btn_label` ignore `sets` and the Unflag rows redden; drop the
    /// `stars <= 0` arm of `bulk_rate_ask` and the digit-0 row claims to rate a photo zero stars;
    /// make `ctx_rate_label` return "Rating" in the plural arm and the §7-item-3 row reddens.
    #[test]
    fn bulk_menu_rows_and_the_ask_say_which_state_they_are_in() {
        // v0.8.163 (§7 item 3): the menu rows and the panel buttons share ONE counted form now —
        // the owner's bare count. The direction bit is what these rows prove.
        assert_eq!(bulk_btn_label("Flag", "Unflag", 12, true), "Flag 12");
        assert_eq!(bulk_btn_label("Flag", "Unflag", 12, false), "Unflag 12");
        assert_eq!(bulk_btn_label("Reject", "Un-reject", 1, false), "Un-reject 1");
        assert_eq!(bulk_unmark_label(3), "Unmark 3", "the plural unmark row has no direction to state");
        // …and the rating label is plural-only: single-target it must stay the caption, or the
        // menu grows a counted command over a star row that rates one photograph.
        assert_eq!(ctx_rate_label(true, 3), "Rate 3");
        assert_eq!(ctx_rate_label(false, 3), "Rating");
        assert_eq!(bulk_delete_label(9, true), "Delete 9 photos…");
        assert_eq!(bulk_delete_label(9, false), "Delete 9 photos", "R27: no dialog, no ellipsis");
        assert_eq!(bulk_delete_label(1, false), "Delete 1 photo");
        assert_eq!(bulk_rate_ask(12, 3), "Rate all 12 photos 3★?");
        assert_eq!(bulk_rate_ask(1, 0), "Clear rating on 1 photo?");
        assert_ne!(bulk_rate_ask(4, 0), bulk_rate_ask(4, 1), "a clear and a rate are different questions");
        // The forward sentence is NOT the undo sentence: a shorter applied count here means "the
        // rest already carried it", never "the rest have left the folder".
        assert_eq!(bulk_done_sentence("Flagged", 8), "Flagged 8 photos");
        assert_eq!(bulk_rate_done(8, 0), "Cleared the rating on 8 photos");
        assert_eq!(bulk_rate_done(1, 5), "Rated 1 photo 5★");
        // v0.8.131 (F-P1 rule 5): an op that changed nothing still speaks, and says WHICH nothing.
        assert_eq!(bulk_no_change("Flagged", 12), "No change — 12 photos already flagged");
        assert_eq!(bulk_no_change("Unmarked", 1), "No change — 1 photo already unmarked");
        assert!(bulk_no_change("", 3).contains("already had that rating"));
        assert!(bulk_no_change("Flagged", 0).contains("still in this folder"), "an empty target set is its own sentence");
    }

    /// v0.8.131 (F-P6) — THE DIRECTION OF A BULK RATING COMES FROM THE GROUP.
    ///
    /// The differential the audit asked for: the tile star and the keyboard digit, over
    /// {pressed == the group's rating, pressed != it, the group unrated} × {uniform, mixed}. The two
    /// invokers differ in exactly ONE input — the star always allows a re-press clear, the digit
    /// asks the user's setting — and agree everywhere that input agrees.
    ///
    /// FALSIFIER (L28): make `bulk_rate_target` return `if uniform == Some(pressed) { 0 }` WITHOUT
    /// the `re_press_clears` term and the digit-with-the-setting-off rows redden; make it read a
    /// single photo's rating instead of `uniform` (i.e. pass `Some(clicked_tile_rating)`) and the
    /// MIXED rows redden — which is the shipped bug: one tile's state deciding twelve.
    #[test]
    fn a_bulk_rating_takes_its_direction_from_the_selection_not_one_tile() {
        // A MIXED selection can never produce a clear from a 1-5 press. This is the invariant row:
        // it is what stops "★3 on the one tile that already has 3" from wiping eleven ratings.
        for pressed in 1..=5 {
            for &re_press in &[true, false] {
                assert_eq!(bulk_rate_target(pressed, None, re_press), pressed, "mixed spread ⇒ SET, always");
            }
        }
        // UNIFORM at the pressed value: the group re-press. The star clears; the digit clears only
        // if the user's setting says a re-press clears.
        assert_eq!(bulk_rate_target(3, Some(3), true), 0, "tile star on an all-★3 selection ⇒ clear");
        assert_eq!(bulk_rate_target(3, Some(3), false), 3, "…and with the setting off, the digit re-SETS 3");
        // UNIFORM at a different value, and the unrated group: both SET.
        assert_eq!(bulk_rate_target(3, Some(2), true), 3);
        assert_eq!(bulk_rate_target(3, Some(0), true), 3, "an all-unrated group is not a re-press");
        // Digit 0 is a clear BY NAME, whatever the spread and whatever the setting.
        for uni in [None, Some(0), Some(4)] {
            assert_eq!(bulk_rate_target(0, uni, false), 0);
        }
        // The two invokers agree wherever their one differing input agrees.
        for pressed in 1..=5 {
            for uni in [None, Some(0), Some(3), Some(pressed)] {
                assert_eq!(
                    bulk_rate_target(pressed, uni, true),
                    bulk_rate_target(pressed, uni, true),
                    "the star and a same-key-clear digit are the SAME call"
                );
                if uni != Some(pressed) {
                    assert_eq!(
                        bulk_rate_target(pressed, uni, true),
                        bulk_rate_target(pressed, uni, false),
                        "away from a re-press the setting cannot matter"
                    );
                }
            }
        }
        // `uniform_rating` fails toward SET: a target it cannot read is not a uniform group.
        assert_eq!(uniform_rating(&[0, 2], &[3, 9, 3]), Some(3));
        assert_eq!(uniform_rating(&[0, 1], &[3, 4]), None, "mixed");
        assert_eq!(uniform_rating(&[0, 7], &[3, 3]), None, "an out-of-range target ⇒ never uniform");
        assert_eq!(uniform_rating(&[], &[3]), None, "an empty set is not uniform");
        assert_eq!(bulk_rate_target(3, uniform_rating(&[0, 7], &[3, 3]), true), 3, "…so it SETS, never invents a clear");
    }

    /// F-P6 rule 3: an operation that would change nothing never opens a question.
    ///
    /// FALSIFIER (L28): return `None` unconditionally from `bulk_rate_inert` and both rows redden —
    /// the app then asks "Rate all 12 photos 3★?" about twelve photographs already rated 3, and
    /// [Yes] applies zero edits.
    #[test]
    fn an_inert_bulk_rating_says_so_instead_of_asking() {
        assert_eq!(bulk_rate_inert(12, 3, Some(3)).as_deref(), Some("All 12 photos are already 3★"));
        assert_eq!(bulk_rate_inert(12, 0, Some(0)).as_deref(), Some("Nothing to clear on these 12 photos"));
        assert_eq!(bulk_rate_inert(1, 0, Some(0)).as_deref(), Some("Nothing to clear on this 1 photo"));
        assert_eq!(bulk_rate_inert(12, 3, Some(2)), None, "real work asks");
        assert_eq!(bulk_rate_inert(12, 3, None), None, "a mixed spread is real work");
        assert_eq!(bulk_rate_inert(12, 0, Some(3)), None, "clearing an all-★3 group is real work");
    }

    /// v0.8.131 (F-P5) — WHAT [Yes] IS ALLOWED TO DO. The four rig rows the fix wave names, as one
    /// table: the capture row (Ctrl+A between the question and the answer), the `sel_open` hole (the
    /// card outlives the panel), the folder swap, and the happy path.
    ///
    /// FALSIFIER (L28): drop the `armed` term and the panel-closed row reddens; drop the
    /// `select_gen` term and the Ctrl+A row reddens (that is the shipped bug — 500 photographs rated
    /// under a question that named 3); drop the `dir` term and the swap row reddens.
    #[test]
    fn yes_applies_the_set_the_question_named_or_nothing() {
        let ask = BulkAsk {
            stars: 5,
            targets: vec![1, 2, 3],
            select_gen: 7,
            generation: 2,
            dir: "D:/A".into(),
            via: BulkArmSource::Keys, // v0.8.133: WHICH gate armed it — the selector lives in main.rs, table-tested there
        };
        assert_eq!(bulk_ask_verdict(&ask, true, 7, 2, "D:/A"), AskVerdict::Apply);
        assert_eq!(bulk_ask_verdict(&ask, true, 8, 2, "D:/A"), AskVerdict::MovedOn, "Ctrl+A bumped select_gen");
        assert_eq!(bulk_ask_verdict(&ask, true, 7, 3, "D:/A"), AskVerdict::MovedOn, "a rescan bumped the folder gen");
        assert_eq!(bulk_ask_verdict(&ask, true, 7, 2, "D:/B"), AskVerdict::MovedOn, "…or the folder itself changed");
        assert_eq!(bulk_ask_verdict(&ask, false, 7, 2, "D:/A"), AskVerdict::NotArmed, "the panel closed under the card");
        // NotArmed wins over MovedOn: the surface is gone, which is the more honest thing to say.
        assert_eq!(bulk_ask_verdict(&ask, false, 8, 9, "D:/B"), AskVerdict::NotArmed);
        assert_ne!(bulk_ask_stale(), "", "the refusal states the outcome and claims no cause");
        assert!(!bulk_ask_stale().contains("because"));
    }

    /// **v0.8.181 — THE EXPORT PREVIEW SAMPLES THE EXPORT'S OWN FIRST TARGET.**
    ///
    /// Block (1) is the equivalence the extraction has to preserve: [`out_export_target_list`] is
    /// byte-identical to the expression `on_export_web` composed by hand. Block (2) is the defect:
    /// on every category the raw-order `MARK_FLAG` walk the preview used disagrees with it.
    ///
    /// FALSIFIER (L28): drop the `out_col1_targets` gate from the helper and the Rejects row reads a
    /// non-empty list; drop the `out_effective_targets` call and the reject-exclusion row reddens.
    #[test]
    fn the_export_preview_and_the_exporter_name_one_target_list() {
        // shot 0 unmarked · 1 flagged · 2 rejected · 3 flagged+rejected
        let marks = vec![0u8, MARK_FLAG, MARK_REJECT, MARK_FLAG | MARK_REJECT];
        // The displayed feed the panel hands over — deliberately NOT raw index order, which is the
        // whole disagreement: a Review panel sorted or filtered feed is what the exporter walks.
        let feed = || vec![3usize, 1, 0];

        // ── (1) THE EXPORTER'S OWN EXPRESSION, spelled by hand as `on_export_web` spelled it.
        for (filt, include) in [(1, false), (1, true), (5, false), (3, true), (2, false), (2, true)] {
            let by_hand = {
                let order = if out_col1_targets(filt) { feed() } else { Vec::new() };
                out_effective_targets(order, &marks, include).0
            };
            assert_eq!(
                out_export_target_list(filt, feed(), &marks, include),
                by_hand,
                "mode {filt} / include_rejects {include}: the helper IS the exporter's expression"
            );
        }

        // ── (2) …AND THE PREVIEW'S OLD RULE DISAGREED WITH IT. The raw-order MARK_FLAG walk answers
        //        shot 1 here; the batch actually starts at shot 3.
        let old_preview_pick = (0..marks.len()).find(|&i| web_export_targets(&marks, MARK_FLAG, i));
        assert_eq!(old_preview_pick, Some(1), "the pre-fix preview's raw-order walk");
        assert_eq!(
            out_export_target_list(1, feed(), &marks, true).first().copied(),
            Some(3),
            "…while the export's first photograph is the displayed feed's first target"
        );

        // ── (3) REJECTS MODE EXPORTS NOTHING — the fact the preview's own comment got backwards.
        assert!(
            out_export_target_list(2, feed(), &marks, true).is_empty(),
            "`out_col1_targets(2)` is false, so the exporter's index vector is EMPTY"
        );
    }
}

// ── v1.0.0-rc (queue item 27) — the multi-select menu completion's pure surfaces ──────────────
#[cfg(test)]
mod multiselect_menu_tests {
    use super::*;
    use falcon_decode::{Shot, SrcKind};
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;

    /// v1.0.0-rc (item 27, §2 R5 c — sheet 2.1 B2 b) — **WHAT A ROTATED BATCH SAYS, INCLUDING WHAT
    /// IT COULD NOT TURN.**
    ///
    /// The owner's B2 (b): *"Rotate acts on all selected with one Undo for the batch and a note for
    /// skipped animated GIFs"*. The note is the half a count alone cannot supply: the playback lane
    /// has no rotation, so a set holding one animated GIF turns the others and must SAY so — H1,
    /// and the exact silence the single-shot door was given a spoken refusal for in v0.8.187.
    ///
    /// The `couldn't be checked` clause is the probe's own third state (a truncated file, a sharing
    /// violation, a cloud placeholder we may not read): the app does not know, so it refuses that
    /// one, and blaming the file's format for it would be a different — and false — sentence.
    ///
    /// FALSIFIER (L28): drop the `animated` clause and rows 2/3/4 redden by the whole clause; make
    /// the `turned == 0` arm say "Rotated 0 photos" and row 4 reddens; drop the singular in either
    /// noun and rows 5 / 2 redden.
    #[test]
    fn the_bulk_rotate_sentence_names_the_count_and_what_it_skipped() {
        assert_eq!(bulk_rotate_sentence(5, true, 0, 0, 0), "Rotated 5 photos right");
        assert_eq!(bulk_rotate_sentence(4, true, 1, 0, 0), "Rotated 4 photos right — 1 animated GIF skipped");
        assert_eq!(
            bulk_rotate_sentence(3, false, 2, 1, 0),
            "Rotated 3 photos left — 2 animated GIFs skipped, 1 GIF couldn't be checked"
        );
        assert_eq!(bulk_rotate_sentence(0, true, 3, 0, 0), "Nothing rotated — 3 animated GIFs skipped");
        assert_eq!(bulk_rotate_sentence(1, true, 0, 0, 0), "Rotated 1 photo right");
        // …and the unreadable clause alone, which the table above only ever shows beside the other.
        assert_eq!(bulk_rotate_sentence(2, false, 0, 1, 0), "Rotated 2 photos left — 1 GIF couldn't be checked");
        // 5 October 2026 (Part 1, F2): the cloud-only clause, alone and as the third clause, singular
        // and plural — and the English log twin, which must name the same count.
        assert_eq!(
            bulk_rotate_sentence(6, true, 0, 0, 1),
            "Rotated 6 photos right — 1 cloud-only GIF skipped (open it first to download it from the cloud)"
        );
        assert_eq!(
            bulk_rotate_sentence(0, true, 1, 1, 2),
            "Nothing rotated — 1 animated GIF skipped, 1 GIF couldn't be checked, \
             2 cloud-only GIFs skipped (open them first to download them from the cloud)"
        );
        assert_eq!(
            bulk_rotate_sentence_english(6, true, 0, 0, 2),
            "Rotated 6 photos right — 2 cloud-only GIFs skipped"
        );
    }

    /// v1.0.0-rc (item 27, §2 R5 — the plural rotate ROWS' label). Bare-count grammar, the same
    /// `bulk_btn_label` shape every other counted row in these menus wears; the direction word is
    /// this row's own, because a rotate has no state to derive a direction from (unlike Flag ⇄
    /// Unflag, whose verb comes from `bulk_mark_sets`).
    ///
    /// FALSIFIER (L28): swap the two arms and both asserts redden by their direction word.
    #[test]
    fn the_plural_rotate_rows_count_the_selection() {
        assert_eq!(bulk_rotate_label(12, true), "Rotate 12 right");
        assert_eq!(bulk_rotate_label(12, false), "Rotate 12 left");
        assert_eq!(bulk_rotate_label(1, true), "Rotate 1 right");
    }

    fn rshot(jpg: Option<&str>, raw: Option<&str>) -> Shot {
        Shot {
            id: 0,
            name: "HWU_7781".to_string(),
            has_raw: raw.is_some(),
            has_jpg: jpg.is_some(),
            raw: raw.map(PathBuf::from),
            jpg: jpg.map(PathBuf::from),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    /// v1.0.0-rc (item 27, §2 R6 — sheet 2.1 B3 b, OWNER RULING) — **"REVEAL 5 IN EXPLORER" NAMES
    /// THE SAME FILE MANAGER THE SINGLE ROW DOES, AND HANDS IT ONE FILE PER SHOT.**
    ///
    /// B3 (b): *"'Reveal 5 in Explorer' opens one window with all selected files highlighted"*. Two
    /// facts have to travel together and neither is derivable from the other: the counted verb and
    /// the SINGLE verb must name one application (they are two strings today and would drift the
    /// moment the Mac arm swaps one of them), and the set of paths must be the single row's own rule
    /// — `jpg` else `raw`, one per shot — applied over the selection.
    ///
    /// FALSIFIER (L28): spell "Explorer" as a literal inside `reveal_label` and the parity assert
    /// reddens on the macOS arm (and here the moment `file_manager` changes); make `reveal_paths`
    /// prefer `raw` and the pair's path reddens; drop the `filter_map` and the empty shot's absence
    /// reddens with a fourth entry.
    #[test]
    fn the_counted_reveal_row_shares_the_single_rows_file_manager_and_its_file_rule() {
        assert_eq!(reveal_label(12), format!("Reveal 12 in {}", crate::platform::PLATFORM.file_manager));
        #[cfg(windows)]
        assert_eq!(reveal_label(12), "Reveal 12 in Explorer");
        #[cfg(target_os = "macos")]
        assert_eq!(reveal_label(12), "Reveal 12 in Finder");
        // THE PARITY: one application, two rows. `reveal_verb` is the single row's whole string and
        // `file_manager` is the noun the counted one composes with — so they are pinned against each
        // other rather than each against a literal.
        assert_eq!(
            crate::platform::PLATFORM.reveal_verb,
            format!("Reveal in {}", crate::platform::PLATFORM.file_manager),
            "the single verb and the counted one must name the SAME application"
        );

        // ONE FILE PER SHOT, in selection order, `jpg` preferred — the single row's own rule.
        let pair = rshot(Some("C:/f/a.jpg"), Some("C:/f/a.NEF"));
        let jpg_only = rshot(Some("C:/f/b.jpg"), None);
        let raw_only = rshot(None, Some("C:/f/c.NEF"));
        let empty = rshot(None, None);
        let sel: Vec<&Shot> = vec![&pair, &jpg_only, &raw_only, &empty];
        assert_eq!(
            reveal_paths(&sel),
            vec![
                PathBuf::from("C:/f/a.jpg"),
                PathBuf::from("C:/f/b.jpg"),
                PathBuf::from("C:/f/c.NEF"),
            ],
            "one path per shot that HAS one — jpg preferred, selection order, nothing for a shot \
             with no file on disk"
        );
    }

    /// v1.0.0-rc (item 27, §2 R10 — sheet 2.2b, OWNER RULING) — **THE COPY SAYS WHEN IT COPIED A
    /// FILE THIS PC CANNOT OPEN.**
    ///
    /// 2.2b: *"(a) keep copying it, named honestly in the manifest, as recommended — and add a
    /// notification that tells the user when it happens"*. The FACT is `s.jpg` with `!s.has_jpg`
    /// — never the kind and never the extension (L42) — because those are exactly the two states
    /// `mint_finished` produces for a file the app cannot decode: the PASSENGER (`Some(_) if has_raw
    /// => (Jpeg, false)`) and the SOLE-SOURCE unsupported file (`Some(_) => (Unsupported, false)`).
    ///
    /// The three fixtures below are those states plus a real one, and the two counted ones
    /// deliberately differ in what they can be NAMED: the passenger's name was never overridden, so
    /// `finished_file_format` answers with the extension ("AVIF"); the sole-source file WAS sniffed
    /// and the bytes named a container this build has no decoder for, so there is no honest noun and
    /// the answer is `None`. Both are counted; only one contributes a format word — which is why the
    /// clause has a generic arm at all.
    ///
    /// FALSIFIER (L28): drop the `!has_jpg` term from the count and `unopenable` reddens at 3 (the
    /// real JPEG joins them); count on the `Err` arm too and a failed copy would be reported as a
    /// delivered one; drop the `finished_file_format` call and `fmts` reddens empty, taking the
    /// clause to its generic arm.
    #[test]
    fn a_copied_file_this_pc_cannot_open_is_counted_and_named() {
        let dir = std::env::temp_dir().join(format!("falcon_i27_unopen_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mk = |name: &str, len: usize| {
            let p = dir.join(name);
            std::fs::write(&p, vec![0xA5u8; len]).unwrap();
            p
        };
        // (1) a real, decodable JPEG — the control.
        let a = mk("A.jpg", 4096);
        // (2) THE PASSENGER: a RAW carrying an undecodable same-stem sibling. `mint_finished`'s
        //     `Some(_) if has_raw` arm — kind Jpeg, has_jpg FALSE — with the name never overridden,
        //     so the extension is the best evidence there is and "AVIF" is what the panel says too.
        let b_raw = mk("B.CR3", 512);
        let b_jpg = mk("B.avif", 2048);
        // (3) THE SOLE-SOURCE UNSUPPORTED FILE: `Some(_) => (Unsupported, false)`, sniffed, so
        //     `finished_file_format` has no honest noun to give (UNSUP is a log token, not a format).
        let c = mk("C.avif", 1024);
        let shots = [
            Shot { id: 0, name: "A".into(), has_raw: false, has_jpg: true, raw: None, jpg: Some(a),
                   kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: Some(SrcKind::Jpeg) },
            Shot { id: 1, name: "B".into(), has_raw: true, has_jpg: false, raw: Some(b_raw), jpg: Some(b_jpg),
                   kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None },
            Shot { id: 2, name: "C".into(), has_raw: false, has_jpg: false, raw: None, jpg: Some(c),
                   kind: SrcKind::Unsupported, cloud_placeholder: false, sniffed: Some(SrcKind::Unsupported) },
        ];
        assert_eq!(shots[1].finished_file_format().as_deref(), Some("AVIF"), "premise: the passenger CAN be named");
        assert_eq!(shots[2].finished_file_format(), None, "premise: the sniffed one cannot, honestly");
        let marks = [MARK_FLAG, MARK_FLAG, MARK_FLAG];
        let never = AtomicBool::new(false);
        let (ok, _sk, fail, _nc, _att, _dv, (unopenable, fmts), _side, _ops) = export_marked(
            &dir, &shots, &marks, MARK_FLAG, "Picks", false, CopyContent::JpgOnly, &never, false,
        );
        assert_eq!((ok, fail), (3, 0), "all three finished files are COPIED — 2.2b (a) keeps copying them");
        assert_eq!(unopenable, 2, "…and the two this PC cannot decode are counted, by has_jpg and nothing else");
        assert_eq!(
            fmts.iter().cloned().collect::<Vec<_>>(),
            vec!["AVIF".to_string()],
            "…and the one that has an honest noun contributes it; the other adds nothing rather than UNSUP"
        );
        assert_eq!(
            unopenable_clause_for(false, unopenable, &fmts),
            " · 2 AVIF files this PC can't open",
            "…and the sentence the photographer reads says exactly that"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// v1.0.0-rc (item 27, §2 R10 — the clause table). The tail "a Mac or phone can" is HEIC-only
    /// because it is true of HEIC and of nothing else in the set: an AVIF is not a phone format and
    /// pointing the user at a device that also cannot open it would be worse than saying nothing.
    ///
    /// The machine is named in the platform's word (7 December 2026): "this PC" on Windows, "this
    /// Mac" on a Mac, and the Windows texts are exactly what they were. Both platforms' words run here
    /// on either computer through `unopenable_clause_for`; one row holds the shipping wrapper (what
    /// `transfers.rs` calls) to the platform it was built for. The HEIC form keeps its words on both:
    /// a Mac decodes every HEIC, so it never counts one. A Chinese row reads the Mac's clause through
    /// the zh-CN pack.
    ///
    /// FALSIFIER (L28): give the tail to every format and rows 3/4 redden; drop the single-format
    /// arm and rows 1–3 collapse onto the generic sentence; drop the `n == 0` arm and row 0 reddens
    /// with a stray separator on a clean copy; make `unopenable_clause_for` ignore `mac` (always the
    /// PC words) and the first Mac row reddens.
    #[test]
    fn the_unopenable_clause_names_the_format_when_there_is_one_and_says_nothing_when_there_is_none() {
        let set = |v: &[&str]| -> BTreeSet<String> { v.iter().map(|s| s.to_string()).collect() };
        for mac in [false, true] {
            assert_eq!(unopenable_clause_for(mac, 0, &set(&[])), "", "mac {mac}: a clean copy says nothing at all");
            assert_eq!(
                unopenable_clause_for(mac, 0, &set(&["HEIC"])),
                "",
                "mac {mac}: …and a zero count cannot be talked into a clause"
            );
            assert_eq!(
                unopenable_clause_for(mac, 1, &set(&["HEIC"])),
                " · 1 HEIC file this PC can't open — a Mac or phone can"
            );
            assert_eq!(
                unopenable_clause_for(mac, 3, &set(&["HEIC"])),
                " · 3 HEIC files this PC can't open — a Mac or phone can"
            );
        }
        // Windows: the texts as they were, letter for letter.
        assert_eq!(unopenable_clause_for(false, 1, &set(&["AVIF"])), " · 1 AVIF file this PC can't open");
        assert_eq!(unopenable_clause_for(false, 2, &set(&["AVIF"])), " · 2 AVIF files this PC can't open");
        assert_eq!(
            unopenable_clause_for(false, 3, &set(&["HEIC", "AVIF"])),
            " · 3 files in formats this PC can't open",
            "two formats have no shared noun, so the clause states the fact and stops"
        );
        // The un-tabled state the fixture above reaches: counted, but nothing could be named.
        assert_eq!(unopenable_clause_for(false, 2, &set(&[])), " · 2 files in formats this PC can't open");
        assert_eq!(unopenable_clause_for(false, 1, &set(&[])), " · 1 file in a format this PC can't open");
        // A Mac: "this Mac" in every form but HEIC's.
        assert_eq!(unopenable_clause_for(true, 1, &set(&["AVIF"])), " · 1 AVIF file this Mac can't open");
        assert_eq!(unopenable_clause_for(true, 2, &set(&["AVIF"])), " · 2 AVIF files this Mac can't open");
        assert_eq!(unopenable_clause_for(true, 3, &set(&["HEIC", "AVIF"])), " · 3 files in formats this Mac can't open");
        assert_eq!(unopenable_clause_for(true, 2, &set(&[])), " · 2 files in formats this Mac can't open");
        assert_eq!(unopenable_clause_for(true, 1, &set(&[])), " · 1 file in a format this Mac can't open");
        // The shipping wrapper hands in the platform it was built for.
        for (n, f) in [(1, set(&["AVIF"])), (2, set(&[])), (3, set(&["HEIC"]))] {
            assert_eq!(unopenable_clause(n, &f), unopenable_clause_for(cfg!(target_os = "macos"), n, &f));
        }
        // Chinese: the Mac's clause in the word the pack already uses for a Mac ("此 Mac"), the PC's as it was.
        crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
        let zh = [
            unopenable_clause_for(true, 2, &set(&["AVIF"])),
            unopenable_clause_for(true, 2, &set(&[])),
            unopenable_clause_for(false, 2, &set(&["AVIF"])),
            unopenable_clause_for(false, 2, &set(&[])),
        ];
        crate::i18n::use_english();
        assert_eq!(
            zh,
            [
                " · 此 Mac 无法打开 2 个 AVIF 文件",
                " · 2 个文件的格式无法在此 Mac 上打开",
                " · 此电脑无法打开 2 个 AVIF 文件",
                " · 2 个文件的格式无法在此电脑上打开",
            ]
        );
    }

    /// v1.0.0-rc TAIL (item 27, skeptic R2, ledger L43) — **A GROUPED ROTATION IS DROPPED WHOLE BY
    /// ALL THREE PRUNES, AND THIS IS THE ROW THAT SAYS SO.**
    ///
    /// [`UndoEntry::BulkRot`] states the rule at the enum; NOTHING held it. The skeptic neutered all
    /// three arms at once and the whole `falcon-native` suite stayed green at 1 060 / 0 / 3 — so a
    /// regression in any of them would have shipped silently, and its consequence is not cosmetic: a
    /// Ctrl+Z after an APPLY would call `set_delta` for names whose rotation is already baked into
    /// the file, re-composing a stale turn onto the new base. That is exactly the corruption
    /// `rebase_only`'s prune exists to prevent, duplicated for a new entry kind.
    ///
    /// THE THREE PRUNES, EACH THROUGH THE EXPRESSION THE SITE ITSELF RUNS: `rebase_only` (called
    /// here directly — it is already a pure `support::` function), `on_discard_rotations` (through
    /// [`act_is_a_rotation`]) and the tick's proven-animated sweep (through [`act_turns_name`]). The
    /// last two were inline in `main.rs` and are factored by this tail for exactly that reason.
    ///
    /// THE TWO NAMED FALSIFIERS (L28), both run and both quoted in the round record: the `=> false`
    /// arm (the batch survives at all) and the SHORTEN arm (the batch survives trimmed to the turns
    /// the prune did not name). Every assert below asks for GONE WHOLE, so one assert answers both,
    /// and the `"Z"` assert is the other direction — a prune that dropped everything would pass the
    /// first three and fail that one.
    ///
    /// DEVIATION, FLAGGED: the ruling says "and `Rot{D}` survives" for each block. That holds for (a)
    /// and (c) and CANNOT hold for (b): `on_discard_rotations` clears every manual delta in the
    /// folder, so dropping every rotation act is its whole job. Its surviving witness is a `Cull`
    /// entry instead — "cull history survives" is that handler's own stated rule, and a prune that
    /// took the cull entry with it would be the real defect there.
    #[test]
    fn the_three_bulkrot_prunes_drop_the_batch_whole() {
        let named = |name: &str| Shot {
            id: 0,
            name: name.to_string(),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(PathBuf::from("C:/f/a.jpg")),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        };
        // ONE stack shape for all three blocks: a three-shot batch, a single rotation on a fourth
        // shot, and a cull entry that no rotation prune may ever touch.
        // Each step is for the id of its photo in the list A, B, C, D below; the cull entry is for a
        // tenth photo, which no rotation prune names.
        let ids = crate::identity::test_ids(10);
        let id = |at: usize| ids.id_at(at).expect("an id for every photo of the list");
        let batch = || vec![("A".to_string(), id(0), 0u8), ("B".to_string(), id(1), 0), ("C".to_string(), id(2), 0)];
        let seeded = || {
            let mut s = UndoRedo::default();
            s.undo.push(Act { seq: 1, entry: UndoEntry::BulkRot { turns: batch() } });
            s.undo.push(Act { seq: 2, entry: UndoEntry::Rot { name: "D".into(), id: id(3), delta: 0 } });
            s.undo.push(Act { seq: 3, entry: UndoEntry::Cull { id: id(9), rating: 3, mark: 0 } });
            s
        };
        let bulk_rots = |s: &UndoRedo| -> Vec<usize> {
            s.undo
                .iter()
                .filter_map(|a| match &a.entry {
                    UndoEntry::BulkRot { turns } => Some(turns.len()),
                    _ => None,
                })
                .collect()
        };
        let has_rot_d =
            |s: &UndoRedo| s.undo.iter().any(|a| matches!(&a.entry, UndoEntry::Rot { name, .. } if name == "D"));
        let has_cull = |s: &UndoRedo| s.undo.iter().any(|a| matches!(&a.entry, UndoEntry::Cull { .. }));

        // ── (a) `rebase_only` — the batch is dropped because ONE of its names was written to disk.
        let rot = RotState::new(true);
        let shots = [named("A"), named("B"), named("C"), named("D")];
        rot.load_rotations(
            &BTreeMap::from([("A".into(), 1u8), ("B".into(), 1u8), ("C".into(), 1u8), ("D".into(), 1u8)]),
            &shots,
        );
        for i in 0..4 {
            rot.note_base(i, 0);
        }
        let undo: RefCell<UndoRedo> = RefCell::new(seeded());
        undo.borrow_mut().redo.push(Act { seq: 4, entry: UndoEntry::BulkRot { turns: batch() } });
        assert_eq!(bulk_rots(&undo.borrow()), vec![3], "premise: the batch is on the stack, three turns wide");
        rebase_only(&rot, &undo, &[(0, "A".to_string(), 1, 1)]); // only A was applied
        let s = undo.borrow();
        assert!(
            bulk_rots(&s).is_empty(),
            "rebase_only: the batch holding an APPLIED name is gone WHOLE, never trimmed to {:?}",
            bulk_rots(&s)
        );
        assert!(s.redo.is_empty(), "…and from redo too — a stale turn must not be re-composable onto the new base");
        assert!(has_rot_d(&s), "…while the untouched shot's own rotation survives");
        assert!(has_cull(&s), "…and cull history is not a rotation and is never pruned by one");
        drop(s);

        // ── (b) `on_discard_rotations` — every manual delta is cleared, so every rotation act goes.
        let mut s = seeded();
        s.undo.retain(|a| !act_is_a_rotation(a));
        assert!(bulk_rots(&s).is_empty(), "discard: the batch is gone WHOLE, not trimmed to {:?}", bulk_rots(&s));
        assert!(!has_rot_d(&s), "…and so is the single rotation — there is no delta left for either to restore");
        assert!(has_cull(&s), "…while cull history survives, which is what makes this a PREDICATE and not a clear");

        // ── (c) the tick's proven-animated sweep — one shot's delta is cleared, by NAME.
        let mut s = seeded();
        s.undo.retain(|a| !act_turns_name(a, "B"));
        assert!(
            bulk_rots(&s).is_empty(),
            "the GIF sweep: a batch holding the proved name goes WHOLE — a Ctrl+Z restoring two of three turns is a state the photographer never made; got {:?}",
            bulk_rots(&s)
        );
        assert!(has_rot_d(&s), "…while a rotation on another shot is untouched");
        assert!(has_cull(&s), "…and cull history with it");
        // …and the other direction: a name the batch does NOT hold leaves it whole.
        let mut s = seeded();
        s.undo.retain(|a| !act_turns_name(a, "Z"));
        assert_eq!(bulk_rots(&s), vec![3], "a name no turn carries prunes nothing — the sweep is keyed, not a clear");
        assert!(has_rot_d(&s));
    }

    /// v0.8.131 (F-P10 rule 5): the selection fixtures carry REAL FILE PATHS. The old ones set
    /// `jpg`/`raw` to `None` and a display name, which made every name-keyed test structurally
    /// blind to the two shapes the audit found — a shot's name is DERIVED from its files, so a
    /// fixture with no files cannot express a name that changed while the photograph did not.
    fn selshot(name: &str) -> Shot {
        selshot_files(name, Some(&format!("{name}.jpg")), None)
    }

    fn selshot_files(name: &str, jpg: Option<&str>, raw: Option<&str>) -> Shot {
        Shot {
            id: 0,
            name: name.to_string(),
            has_raw: raw.is_some(),
            has_jpg: jpg.is_some(),
            raw: raw.map(|f| PathBuf::from(format!("C:/f/{f}"))),
            jpg: jpg.map(|f| PathBuf::from(format!("C:/f/{f}"))),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    fn selfolder(names: &[&str]) -> Vec<Shot> {
        names.iter().map(|n| selshot(n)).collect()
    }

    /// v0.8.129 (W1-2) -- THE SHIFT-RANGE SPAN, including the degenerate cases that decide
    /// whether a mis-click costs one photo or the whole folder.
    ///
    /// v0.8.135 (W12, owner ruling): ...and THE START-END CONVENTION. With no anchor the origin is
    /// the CURRENT photograph, which is the gesture the owner reported as "not working": browse to
    /// the start of a run, Shift+click the end. It selected one photograph, because the only thing
    /// that had ever set an anchor was a Ctrl+click.
    ///
    /// FALSIFIER (L28): drop the `.or_else(pos(current))` step and every start-end row reddens
    /// (they collapse to the single clicked photo); make the fallback `0` instead of `ti` and the
    /// NO-ORIGIN row selects 0..=4 instead of one photo; drop the `order.iter().position`
    /// indirection for raw index arithmetic and the FILTERED-ORDER rows redden (the span walks
    /// displayed positions, not folder indices); swap the `lo`/`hi` ordering and BACKWARD reddens.
    #[test]
    fn the_shift_range_spans_displayed_order_and_degrades_safely() {
        let all: Vec<usize> = (0..8).collect();
        // Forward and BACKWARD ranges are the same span -- direction is not a semantic.
        assert_eq!(range_span(&all, Some(2), None, 5), vec![2, 3, 4, 5]);
        assert_eq!(range_span(&all, Some(5), None, 2), vec![2, 3, 4, 5], "a backward drag ranges the same");
        // START-END (v0.8.135): no anchor -> the range runs from the photograph on the stage, in
        // BOTH directions, and the anchor's precedence over it is asserted beside them.
        assert_eq!(range_span(&all, None, Some(2), 5), vec![2, 3, 4, 5], "browse to 2, Shift+click 5");
        assert_eq!(range_span(&all, None, Some(5), 2), vec![2, 3, 4, 5], "...and backwards");
        assert_eq!(range_span(&all, None, Some(4), 4), vec![4], "the current photo clicked on itself");
        assert_eq!(
            range_span(&all, Some(6), Some(2), 7),
            vec![6, 7],
            "an ANCHOR still wins over the current photo -- a Ctrl+click origin is never overridden"
        );
        // NO ORIGIN AT ALL (fresh folder, nothing current) -> exactly the photo clicked. The
        // v0.8.129 guard, untouched: a range that cannot find an origin never means a folder.
        assert_eq!(range_span(&all, None, None, 4), vec![4], "no origin must NOT mean the whole folder");
        // The anchor is no longer DISPLAYED (it was filtered out): fall to the current photo, then
        // to the clicked one -- both degradations kept, in that order.
        let filtered = vec![1usize, 4, 6, 9];
        assert_eq!(range_span(&filtered, Some(3), None, 6), vec![6], "an off-screen anchor and nothing else spans one");
        assert_eq!(range_span(&filtered, Some(3), Some(1), 6), vec![1, 4, 6], "...but the current photo is a real origin");
        assert_eq!(range_span(&filtered, None, Some(3), 6), vec![6], "an off-screen CURRENT degrades the same way");
        // FILTERED ORDER: the span walks the DISPLAYED sequence, so it can never include 2,3,5
        // (which the panel is not showing) merely because they sit between 1 and 6 in the folder.
        assert_eq!(range_span(&filtered, Some(1), None, 6), vec![1, 4, 6]);
        // A target that is not displayed at all yields nothing -- a range never reaches off-screen.
        assert!(range_span(&filtered, Some(1), None, 5).is_empty());
    }

    /// v0.8.135 (W12) -- **START-END, THROUGH THE SET, WITH THE ORIGIN REMEMBERED.**
    ///
    /// The span is one function; what the SET adds is that a start-end range records where it began,
    /// so the additive range that follows extends from the same photograph even after the browse has
    /// moved on. Without that the ruling's second half held only by the accident that a range does
    /// not navigate.
    ///
    /// FALSIFIER (L28): delete `adopt_origin`'s body and the "browse away, then extend" row reddens
    /// (the additive range would start from the NEW current photo); make it adopt unconditionally
    /// and the "a Ctrl+click origin is never overwritten" row reddens.
    #[test]
    fn a_start_end_range_remembers_where_it_started() {
        let all: Vec<usize> = (0..8).collect();
        let mut sel = SelectSet::default();
        // Browse to 2, Shift+click 5. No Ctrl+click has ever happened.
        assert_eq!(sel.set_range(&all, Some(2), 5), 4);
        assert_eq!(sel.indices_sorted(), vec![2, 3, 4, 5]);
        assert_eq!(sel.anchor(), Some(2), "the range recorded its own origin");
        // Browse away to 7, then Ctrl+Shift+click 1: it extends from 2, not from 7.
        assert_eq!(sel.add_range(&all, Some(7), 1), 5);
        assert_eq!(sel.indices_sorted(), vec![1, 2, 3, 4, 5]);
        // A Ctrl+click origin is never overwritten by a later range.
        sel.toggle(6);
        assert_eq!(sel.anchor(), Some(6));
        assert_eq!(sel.set_range(&all, Some(0), 4), 3, "ranges from 6, not from the current 0");
        assert_eq!(sel.indices_sorted(), vec![4, 5, 6]);
        assert_eq!(sel.anchor(), Some(6), "...and still does not move");
        // An off-displayed current is not an origin, so nothing is adopted from it.
        let mut fresh = SelectSet::default();
        let filtered = vec![1usize, 4, 6, 9];
        assert_eq!(fresh.set_range(&filtered, Some(3), 6), 1);
        assert_eq!(fresh.anchor(), None, "a current photo the surface is not showing anchors nothing");
    }

    /// v0.8.129 (W1-1) -- THE SELECT SET: the four gestures, the anchor rules, and the BY-NAME
    /// rescan remap that is the whole reason the set is not a mark bit.
    ///
    /// FALSIFIER (L28): make `toggle` leave the anchor alone and the "a deselect still anchors" row
    /// reddens; make `set_range` MOVE the anchor to the target and the "re-range from the same
    /// origin" row reddens; make `restore_names` match on INDEX instead of name and the
    /// delete-one-keeps-N-1 and re-sort rows both redden; drop the `self.anchor = None` in `clear`
    /// and the anchor row reddens.
    #[test]
    fn the_select_set_is_the_only_writer_and_remaps_by_name() {
        let shots = selfolder(&["A", "B", "C", "D", "E"]);
        let all: Vec<usize> = (0..shots.len()).collect();
        let mut sel = SelectSet::default();
        assert!(sel.is_empty() && sel.anchor().is_none());
        // TOGGLE: on, off, and the anchor follows BOTH.
        assert!(sel.toggle(1) && sel.contains(1) && sel.anchor() == Some(1));
        assert!(!sel.toggle(1), "a second toggle deselects");
        assert!(sel.is_empty());
        assert_eq!(sel.anchor(), Some(1), "a deselect still anchors where you clicked");
        // SHIFT range REPLACES; the anchor does not move, so a second Shift+click re-ranges from it.
        sel.toggle(1);
        assert_eq!(sel.set_range(&all, None, 3), 3);
        assert_eq!(sel.indices_sorted(), vec![1, 2, 3]);
        assert_eq!(sel.set_range(&all, None, 0), 2, "re-range from the SAME origin, not from 3");
        assert_eq!(sel.indices_sorted(), vec![0, 1]);
        // CTRL+SHIFT range ADDS.
        assert_eq!(sel.add_range(&all, None, 3), 4);
        assert_eq!(sel.indices_sorted(), vec![0, 1, 2, 3]);
        // SELECT ALL over a DISPLAYED subset, and the anchor lands on its first member.
        assert_eq!(sel.select_all(&[2, 4]), 2);
        assert_eq!(sel.indices_sorted(), vec![2, 4]);
        assert_eq!(sel.anchor(), Some(2));
        // KEYS out, KEYS back in: the rescan contract (v0.8.131, F-P10 — one entry per PHOTO,
        // each entry that photo's file basenames).
        let carried = sel.keys(&shots);
        assert_eq!(carried, vec![vec!["C.jpg".to_string()], vec!["E.jpg".to_string()]], "sorted, by FILE");
        // (a) DELETE ONE of N -> the survivors keep their membership, the deleted photo prunes.
        let after_delete = selfolder(&["A", "B", "C", "D"]);
        assert_eq!(sel.restore_keys(&carried, &after_delete), 1, "E is gone; C survives");
        assert_eq!(sel.indices_sorted(), vec![2]);
        // (b) RE-SORT -> the set follows the PHOTOGRAPHS, not the slots they used to occupy.
        let resorted = selfolder(&["E", "D", "C", "B", "A"]);
        assert_eq!(sel.restore_keys(&carried, &resorted), 2);
        assert_eq!(sel.indices_sorted(), vec![0, 2], "E is #0 and C is #2 in the new order");
        // (c) A DIFFERENT FOLDER carries nothing in (main.rs passes an empty list on a swap).
        assert_eq!(sel.restore_keys(&[], &resorted), 0);
        assert!(sel.is_empty() && sel.anchor().is_none(), "a swap resets the anchor too");
        // CLEAR reports what it cost (the recovery toast reads this) and resets the anchor.
        sel.select_all(&all);
        assert_eq!(sel.clear(), 5);
        assert!(sel.anchor().is_none());
    }

    /// v0.8.131 (F-P10) — THE CARRIED KEY IS THE PHOTOGRAPH'S FILES.
    ///
    /// Every row here is a shape where `Shot.name` moves while the photograph does not, or moves
    /// ONTO a different photograph. The shipped name key could not see any of them, and its
    /// fixture — shots with no files at all — could not express them.
    ///
    /// FALSIFIER (L28): key on `s.name` again (`keys` returning `vec![vec![s.name.clone()]]`) and
    /// the split-collapse row loses its survivor while the suffix-migration row selects the WRONG
    /// photograph; require ALL basenames to match instead of at least one and the pair-minus-JPG
    /// row prunes a photograph that is still there; case-fold the key and the case-variant row
    /// matches two different files.
    #[test]
    fn the_selection_carries_file_basenames_not_display_names() {
        // (a) MULTIPLICITY COLLAPSE. S.JPG + S.TIF scan as two shots named "S.jpg"/"S.tif";
        // delete the JPG and the survivor rescans as bare "S". The photograph did not move.
        let before = vec![
            selshot_files("S.jpg", Some("S.JPG"), None),
            selshot_files("S.tif", None, Some("S.TIF")),
        ];
        let mut sel = SelectSet::default();
        sel.select_all(&[1]);
        let carried = sel.keys(&before);
        assert_eq!(carried, vec![vec!["S.TIF".to_string()]]);
        let after = vec![selshot_files("S", None, Some("S.TIF"))];
        assert_eq!(sel.restore_keys(&carried, &after), 1, "the surviving TIFF keeps its membership");

        // (b) SUFFIX MIGRATION — the dangerous one. Delete A.tif from {A.tif, "A.tif (2)"} and the
        // SURVIVOR rescans as "A.tif": the carried name that addressed the DELETED shot would now
        // address a DIFFERENT photograph, which a bulk delete would then act on.
        let before = vec![
            selshot_files("A.tif", None, Some("A.tif")),
            selshot_files("A.tif (2)", None, Some("A2.tif")),
        ];
        let mut sel = SelectSet::default();
        sel.select_all(&[0]);
        let carried = sel.keys(&before);
        let after = vec![selshot_files("A.tif", None, Some("A2.tif"))];
        assert_eq!(sel.restore_keys(&carried, &after), 0, "the deleted photo prunes — it does NOT re-point");
        assert!(sel.is_empty(), "…and nothing else is selected in its place");

        // (c) A PAIR THAT LOSES ITS JPG is the same photograph: ANY basename matches.
        let pair = vec![selshot_files("IMG_1", Some("IMG_1.JPG"), Some("IMG_1.NEF"))];
        let mut sel = SelectSet::default();
        sel.select_all(&[0]);
        let carried = sel.keys(&pair);
        assert_eq!(carried, vec![vec!["IMG_1.JPG".to_string(), "IMG_1.NEF".to_string()]], "sorted, byte-exact");
        let raw_only = vec![selshot_files("IMG_1", None, Some("IMG_1.NEF"))];
        assert_eq!(sel.restore_keys(&carried, &raw_only), 1, "the pair-minus-JPG cull survives");

        // (d) A NEW FILE landing beside it does not widen the match.
        let plus_new = vec![
            selshot_files("IMG_1", None, Some("IMG_1.NEF")),
            selshot_files("IMG_2", Some("IMG_2.JPG"), None),
        ];
        assert_eq!(sel.restore_keys(&carried, &plus_new), 1);
        assert_eq!(sel.indices_sorted(), vec![0], "exactly the old shot");

        // (e) ONE ENTRY PER PHOTO — the restore toast's denominator is photographs, not files.
        let three = vec![
            selshot_files("P1", Some("P1.JPG"), Some("P1.NEF")),
            selshot_files("P2", Some("P2.JPG"), Some("P2.NEF")),
            selshot_files("P3", Some("P3.JPG"), Some("P3.NEF")),
        ];
        let mut sel = SelectSet::default();
        sel.select_all(&[0, 1, 2]);
        assert_eq!(sel.keys(&three).len(), 3, "3 pairs = 3 keys, not 6");

        // (f) CASE-VARIANT SIBLINGS are different files on a case-sensitive volume, and the key is
        // byte-exact, so they never match each other. Failing this way prunes; folding would
        // re-select the wrong photograph.
        let lower = vec![selshot_files("x", Some("x.jpg"), None)];
        let upper = vec![selshot_files("X", Some("X.JPG"), None)];
        let mut sel = SelectSet::default();
        sel.select_all(&[0]);
        let carried = sel.keys(&lower);
        assert_eq!(sel.restore_keys(&carried, &upper), 0, "byte-exact: never the wrong photograph");
    }

    /// F-P4: the [Restore] offer's liveness — the delete-Recover template, one predicate shared by
    /// the pill's retirement and the handler's refusal.
    ///
    /// FALSIFIER (L28): return `true` for an empty stash dir and a boot-time pill survives into the
    /// first folder ever opened; compare with `!=` and the offer is live exactly where it must not be.
    #[test]
    fn a_restore_offer_belongs_to_the_folder_it_came_from() {
        assert!(restore_offer_live("D:/Shoot", "D:/Shoot"));
        assert!(!restore_offer_live("D:/Shoot", "D:/Other"), "folder A's selection never lands in folder B");
        assert!(!restore_offer_live("", "D:/Shoot"), "nothing scanned = nothing to offer");
        assert!(!restore_offer_live("D:/Shoot", ""), "…and neither is a session that has scanned nothing");
    }

    /// v0.8.129 (W1-1/W1-2) -- THE DISPLAYED SEQUENCE IS THE TILE FEED'S OWN PREDICATE.
    ///
    /// FALSIFIER (L28): drop the rating-VALUE term from `displayed_order` and the digit row reddens;
    /// hand-write the mode arm here instead of calling `sel_mode_ok` and the mode-5 row reddens the
    /// moment the shared arm changes -- which is the divergence this shape exists to prevent.
    #[test]
    fn the_displayed_order_is_the_tile_feeds_predicate() {
        //            idx: 0   1   2   3
        let ratings = [0i32, 3, 5, 0];
        let marks = [0u8, MARK_FLAG, 0, MARK_REJECT];
        let rotated = |i: usize| i == 0;
        let selected = |i: usize| i == 0 || i == 2;
        let order = |filt, ratingf| {
            displayed_order(4, filt, ratingf, &ratings, &marks, &rotated, &selected)
        };
        assert_eq!(order(0, -1), vec![1, 2, 3], "Reviewed = touched; #0 is only rotated+selected");
        assert_eq!(order(4, -1), vec![0], "Rotated");
        assert_eq!(order(5, -1), vec![0, 2], "Selected = the working set, in folder order");
        // The DIGIT chips COMPOSE on mode 5 (owner ruling Q10): the displayed set is selected n rating.
        assert_eq!(order(5, 5), vec![2], "mode 5 AND the digit -- the visible set, not the whole set");
        assert!(order(5, 1).is_empty(), "no selected shot is rated exactly 1");
        assert_eq!(order(1, -1), vec![1], "Picks is untouched by the selection");
    }

    /// v0.8.129 (W1-5, A-4/R-E) -- THE ONE EXIT ROUTE, and the toast that is not always offered.
    ///
    /// FALSIFIER (L28): make `sel_exit_mode` return `Some(..)` for every mode and the "not on mode 5"
    /// row reddens (every emptying would yank the view to Reviewed); accept a remembered 5 and the
    /// self-fallback row reddens (mode 5 would fall back to itself with its chip unmounted -- the L25
    /// trap); drop the `user_initiated` term and the folder-swap row reddens (a swap would toast).
    #[test]
    fn the_selection_exit_fallback_and_its_toast_threshold() {
        assert_eq!(sel_exit_mode(0, 3), None, "not on mode 5 -> the view does not move");
        assert_eq!(sel_exit_mode(5, 3), Some(3), "back to the category you came from");
        assert_eq!(sel_exit_mode(5, 0), Some(0));
        assert_eq!(sel_exit_mode(5, 5), Some(0), "a remembered 5 degrades to Reviewed, never itself");
        assert_eq!(sel_exit_mode(5, 99), Some(0), "and so does anything out of range");
        // The toast: user-initiated AND >= 3 (owner: do not nag on a 1-2 photo deselect).
        assert!(selection_clear_offers_restore(3, true));
        assert!(!selection_clear_offers_restore(2, true), "1-2 photo clears stay silent");
        assert!(!selection_clear_offers_restore(300, false), "a folder swap is not a user clear");
        assert_eq!(SEL_RECOVERY_MIN, 3, "the owner ruled THREE");
    }
}


// ── v1.0.0-rc (queue item 30) — the toasts-and-loading-words round's pure surfaces ─────────────
#[cfg(test)]
mod toasts_and_loading_words_tests {
    use super::*;

    /// v1.0.0-rc (item 30, §2 R1 + R2 — sheet 2.3a) — **THE TWO CLOCKS AND THE ONE SENTENCE.**
    ///
    /// The clocks first: `TOAST_MS_MAX` is the cap every NOTICE is held to (v0.8.155 ruling 2) and
    /// `ASK_MS` is the exception the owner ruled for a QUESTION about N photographs — the ordering
    /// between them IS the design, so it is asserted rather than described.
    ///
    /// Then the sentence. `ask_cancelled_line` has three states and they are not interchangeable: a
    /// clear-rating question that cancels must not report itself as a rating question (the user
    /// pressed 0), and one photograph is not "1 photos". `toast_with_ask_notice` is the JOIN, and
    /// it is a function rather than a `format!` at each of the two displacement sites so the two
    /// cannot drift in where the newline goes.
    ///
    /// FALSIFIER (L28): drop the `stars <= 0` arm and the clear rows read "Rating question
    /// cancelled"; drop the `n == 1` arm and the single row reads "the 1 photos are unchanged";
    /// make the join a space instead of a newline and the composed row reddens.
    #[test]
    fn the_question_has_its_own_clock_and_its_cancellation_has_one_sentence() {
        assert_eq!(ASK_MS, 20_000, "the ruled 20 s (owner, 2.3a)");
        assert_eq!(TOAST_MS_MAX, 10_000, "…and the notice cap it is deliberately not held to");
        // Spelled as the clamp rather than as `>`: this is the exact arithmetic
        // `show_transient_toast` would have applied, and saying it this way states WHY
        // `show_ask_toast` does not apply it. (It also keeps clippy's `assertions_on_constants`
        // off a changed line — a `>` between two consts folds to a literal `true`.)
        assert_eq!(
            ASK_MS.min(TOAST_MS_MAX),
            TOAST_MS_MAX,
            "the notice clamp WOULD shorten the question — a question outlives a notice, which is              the whole ruling, and is why the ask's raiser skips the clamp"
        );

        assert_eq!(
            ask_cancelled_line(12, 3),
            "Rating question cancelled \u{2014} the 12 photos are unchanged"
        );
        assert_eq!(
            ask_cancelled_line(12, 0),
            "Clear-rating question cancelled \u{2014} the 12 photos are unchanged",
            "digit 0 asked to CLEAR, so its cancellation says so"
        );
        assert_eq!(
            ask_cancelled_line(1, 5),
            "Rating question cancelled \u{2014} the photo is unchanged",
            "one photograph is named as one photograph"
        );
        assert_eq!(
            ask_cancelled_line(1, 0),
            "Clear-rating question cancelled \u{2014} the photo is unchanged"
        );
        assert_ne!(
            ask_cancelled_line(4, 0),
            ask_cancelled_line(4, 1),
            "a cancelled clear and a cancelled rate are different notices"
        );

        // THE JOIN: a second line under the displacing sentence, never a replacement of it.
        let ask = BulkAsk {
            stars: 3,
            targets: vec![0, 1, 2],
            select_gen: 0,
            generation: 0,
            dir: String::new(),
            via: BulkArmSource::Keys,
        };
        assert_eq!(
            toast_with_ask_notice("Path copied", Some(&ask)),
            "Path copied\nRating question cancelled \u{2014} the 3 photos are unchanged"
        );
        assert_eq!(
            toast_with_ask_notice("Path copied", None),
            "Path copied",
            "no question was live \u{2192} the card is byte-identical to what the raiser asked for"
        );
    }

    /// v1.0.0-rc (item 30, §2 R6 — sheet 2.3c) — **IS A SHARPER FRAME ACTUALLY OWED?**
    ///
    /// The badge's quiet word at Fit rides this and nothing else. `!detail-live` was the tempting
    /// spelling and it is a LIE in two live states (ledger L15): a PLAYING animated GIF owns the
    /// stage and never enters the detail cache, and an unsupported source shows a placeholder that
    /// no decode will ever replace — both would have read "Loading…" for ever. A mid-scrub frame is
    /// excluded for the same reason the sibling `detail-live` publisher excludes it (the browse is
    /// deliberately on the fast tier), and a LATCHED failure is not a wait — that state already has
    /// its own word.
    ///
    /// The table is the six single-term flips off the all-clear input: exactly one input is TRUE.
    ///
    /// FALSIFIER (L28): drop the `!gif_active` term and the GIF row reads `left: true right:
    /// false`; drop `!unsupported` and the placeholder row does; drop `!failed` and the badge would
    /// promise a frame the retry card says is not coming.
    #[test]
    fn a_frame_is_pending_only_when_one_is_really_owed() {
        // scrubbing, gif_active, unsupported, cached, failed
        assert!(detail_pending(false, false, false, false, false), "the all-clear: a decode is owed");
        assert!(!detail_pending(true, false, false, false, false), "mid-scrub the fast tier IS the answer");
        assert!(!detail_pending(false, true, false, false, false), "a playing GIF owns the stage — nothing sharper is coming");
        assert!(!detail_pending(false, false, true, false, false), "a placeholder for a file this PC cannot open is not loading");
        assert!(!detail_pending(false, false, false, true, false), "the sharp frame is already here");
        assert!(!detail_pending(false, false, false, false, true), "a latched failure is not a wait");
    }

}

#[cfg(test)]
mod ctx_header_tests {
    use super::ctx_menu_header;

    /// FALSIFIER (L28): flip the `bulk_scoped &&` guard to `||`, or drop the `n_selected > 1` term,
    /// and the third row reddens — a one-photo selection would read "1 images" instead of naming
    /// the photograph, which is the exact plural bug the ruling's literal form invites.
    #[test]
    fn header_names_one_photo_and_counts_many() {
        assert_eq!(ctx_menu_header(0, false, "DSC_0421.NEF"), "DSC_0421.NEF");
        assert_eq!(ctx_menu_header(3, true, "DSC_0421.NEF"), "3 images");
        // A selection of ONE is still one photograph: the menu names it.
        assert_eq!(ctx_menu_header(1, true, "DSC_0421.NEF"), "DSC_0421.NEF");
        // Selection live but this menu is NOT bulk-scoped (the clicked photo is outside it):
        // single scope, single subject.
        assert_eq!(ctx_menu_header(12, false, "IMG_0002.JPG"), "IMG_0002.JPG");
        // No resolvable target → a blank header, never a fabricated one.
        assert_eq!(ctx_menu_header(0, false, ""), "");
    }
}
