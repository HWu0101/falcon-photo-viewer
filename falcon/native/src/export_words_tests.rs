//! Tests of `export_words.rs`, mounted from it as `tests`: the bulk copy rows, the context-menu fields, the copy modes,
//! the watermark recipe and brief, preset names, and the copy and watermark words.
use super::*;

#[cfg(test)]
mod bulk_copy_tests {
    use super::*;

    fn shot(jpg: Option<&str>, raw: Option<&str>) -> Shot {
        Shot {
            id: 0,
            name: "HWU_7781".to_string(),
            has_raw: raw.is_some(),
            has_jpg: jpg.is_some(),
            raw: raw.map(PathBuf::from),
            jpg: jpg.map(PathBuf::from),
            // v1.0.0-rc: DERIVED, never typed — see `fixture_kind_from_path`.
            kind: jpg.map_or(SrcKind::Jpeg, super::fixture_kind_from_path),
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    /// v0.8.194 (§1A1) — **THE BULK KIND TABLE IS THE SINGLE-SHOT ONE, MAPPED.**
    ///
    /// The whole of the owner's bug is that a set had no kind table at all. This row is that table:
    /// three kinds over a deliberately MIXED selection (a pair, a JPG-only, a RAW-only, and a shot
    /// with nothing on disk), asserting the paths, their ORDER, the photographs counted and the ones
    /// skipped — the three numbers the row labels and the toast are composed from.
    ///
    /// FALSIFIER (L28): stop kind 2 from including single-file shots (require both) and the kind-2
    /// rows redden; drop the `skipped` tally and every skipped assert reddens; reverse the
    /// jpg-before-raw push order and the pair's path order reddens.
    #[test]
    fn the_bulk_copy_kind_table_is_the_single_shot_one_mapped_over_the_set() {
        let pair = shot(Some("C:/f/a.jpg"), Some("C:/f/a.NEF"));
        let jpg_only = shot(Some("C:/f/b.jpg"), None);
        let raw_only = shot(None, Some("C:/f/c.NEF"));
        let empty = shot(None, None);
        let sel: Vec<&Shot> = vec![&pair, &jpg_only, &raw_only, &empty];

        // kind 0 — the finished file, where there is one.
        let f = bulk_copy_paths(&sel, 0);
        assert_eq!(f.paths, vec![PathBuf::from("C:/f/a.jpg"), PathBuf::from("C:/f/b.jpg")]);
        assert_eq!((f.photos, f.skipped), (2, 2), "the RAW-only and the empty shot yield nothing");

        // kind 1 — the RAW.
        let r = bulk_copy_paths(&sel, 1);
        assert_eq!(r.paths, vec![PathBuf::from("C:/f/a.NEF"), PathBuf::from("C:/f/c.NEF")]);
        assert_eq!((r.photos, r.skipped), (2, 2));

        // kind 2 — EVERY file present, which for a single-file shot is that one file. A set of
        // JPG-only and RAW-only shots is the case the "both" row exists for.
        let b = bulk_copy_paths(&sel, 2);
        assert_eq!(
            b.paths,
            vec![
                PathBuf::from("C:/f/a.jpg"),
                PathBuf::from("C:/f/a.NEF"),
                PathBuf::from("C:/f/b.jpg"),
                PathBuf::from("C:/f/c.NEF"),
            ],
            "jpg before raw within a shot, shots in selection order"
        );
        assert_eq!((b.photos, b.skipped), (3, 1), "only the shot with nothing on disk is skipped");

        // The empty selection is a real state (the gate refuses it, but the composer must not lie).
        let n = bulk_copy_paths(&[], 2);
        assert!(n.paths.is_empty() && n.photos == 0 && n.skipped == 0);

        // photos + skipped is the set's size, for every kind — the toast's two numbers.
        for k in 0..3 {
            let s = bulk_copy_paths(&sel, k);
            assert_eq!(s.photos + s.skipped, sel.len(), "kind {k} must account for every photograph");
        }
    }

    /// v0.8.194 (§1A2/§1A3) — **THE COUNTED ROW TITLES AND THE PLURAL TOAST, BYTE FOR BYTE.**
    ///
    /// FALSIFIER (L28): restore the "(n)" at n = 1 (the v0.8.194 first-cut rule, `n == 0`) and the
    /// selection-of-one row reddens — that state is the Selection-tile menu's ordinary one; drop the
    /// zero arm and the greyed-row row reddens ("Copy RAW (0)"); let the plural "Nothing to copy"
    /// fall back to the singular string and its row reddens; drop the singular/plural switch on
    /// either noun and the 1-photo sentence reddens.
    #[test]
    fn the_counted_copy_labels_and_the_plural_toast_are_exact() {
        assert_eq!(bulk_copy_row_label("Copy JPG", 3), "Copy JPG (3)");
        assert_eq!(bulk_copy_row_label("Copy RAW", 2), "Copy RAW (2)");
        // A COUNT IS NEWS ONLY WHEN IT IS A PLURAL (ruling 2). At one the row must read exactly as
        // the single-target menu's does, because the tile menu mounts it over a selection of one.
        assert_eq!(
            bulk_copy_row_label("Copy both", 1),
            "Copy both",
            "a set of ONE reads as one photograph — only the door stays set-scoped"
        );
        assert_eq!(bulk_copy_row_label("Copy RAW", 0), "Copy RAW", "a greyed row counts nothing");

        // ALL COUNTED: two numbers, no clause.
        assert_eq!(
            bulk_copy_result_text(3, 5, 0, bulk_copy_skipped_what(2)),
            "3 photos copied to clipboard (5 files)"
        );
        assert_eq!(
            bulk_copy_result_text(1, 1, 0, bulk_copy_skipped_what(0)),
            "1 photo copied to clipboard (1 file)",
            "both nouns are singular at one"
        );
        // SOME SKIPPED: the clause names the count AND the reason, per kind.
        assert_eq!(
            bulk_copy_result_text(3, 3, 2, bulk_copy_skipped_what(1)),
            "3 photos copied to clipboard (3 files) — 2 have no RAW"
        );
        assert_eq!(
            bulk_copy_result_text(2, 2, 1, bulk_copy_skipped_what(0)),
            "2 photos copied to clipboard (2 files) — 1 has no image"
        );
        assert_eq!(bulk_copy_skipped_what(2), "files", "kind 2 skips only a shot with neither");

        // THE REFUSAL, both numbers. The singular arm is the EXISTING single-shot string, verbatim.
        assert_eq!(bulk_copy_nothing_text(4), "Nothing to copy for these photos");
        assert_eq!(bulk_copy_nothing_text(1), "Nothing to copy for this photo");
    }

    /// v0.8.194 (§1C3) — **THE FINISHED ROW NAMES A FORMAT ONLY WHEN THE SET AGREES**, and the
    /// three rows' enablement is the kind table's own count.
    ///
    /// FALSIFIER (L28): name the FIRST shot's format unconditionally and the mixed row reddens;
    /// bind `both_on` to "≥ 1 shot carrying both" and the jpg-only + raw-only row reddens (that set
    /// is exactly what the aggregate Ctrl+C walk copies, so greying it would put the chip on a dead
    /// row); bind any `*_on` to `count_selected > 0` and the no-RAW row reddens; count the "both"
    /// label off kind 2's own `photos` again (the v0.8.194 first cut) and the greyed-row assert
    /// reddens with "Copy both (2)" over two photographs that click could not act on.
    #[test]
    fn the_plural_copy_rows_name_the_set_they_act_on() {
        let a = shot(Some("C:/f/a.jpg"), Some("C:/f/a.NEF"));
        let b = shot(Some("C:/f/b.JPEG"), None);
        let png = shot(Some("C:/f/c.png"), None);
        let raw_only = shot(None, Some("C:/f/d.NEF"));

        // UNIFORM (jpg + jpeg both name "JPG" — `finished_format`'s own table). The RAW row's count
        // is ONE here, so it wears no parenthetical while its siblings do — the rule is per ROW.
        let r = bulk_copy_rows(&[&a, &b]);
        assert_eq!(r.fin_label, "Copy JPG (2)");
        assert_eq!(r.raw_label, "Copy RAW", "one RAW in the set is not a plural");
        assert_eq!(r.both_label, "Copy both (2)");
        assert!(r.fin_on && r.raw_on && r.both_on);

        // A SELECTION OF ONE (the Selection-tile menu's own state): every row reads exactly as the
        // single-target menu's does — and the finished row's text IS that menu's published string.
        let one = bulk_copy_rows(&[&a]);
        let prefs0: Vec<(u8, bool)> =
            default_copy_prefs().into_iter().map(|p| (p.mode, p.enabled)).collect();
        assert_eq!(
            one.fin_label,
            ctx_populate_fields(Some(&a), &prefs0).copy_fmt_label,
            "at one, the counted row and the single row are the same words"
        );
        assert_eq!((one.raw_label.as_str(), one.both_label.as_str()), ("Copy RAW", "Copy both"));
        assert!(one.fin_on && one.raw_on && one.both_on, "…and all three still act");

        // MIXED: no single format is true of the click.
        let r = bulk_copy_rows(&[&a, &png]);
        assert_eq!(r.fin_label, "Copy images (2)");

        // NO RAW ANYWHERE: the RAW row greys and keeps its bare name; "both" greys with it — AND
        // LOSES ITS COUNT WITH IT (ruling 1). Kind 2 yields a file from both of these photographs,
        // so an unguarded label would read "Copy both (2)" on a row that cannot be pressed.
        let r = bulk_copy_rows(&[&b, &png]);
        assert_eq!(r.raw_label, "Copy RAW");
        assert_eq!(r.both_label, "Copy both", "a dead row states a name, never a number");
        assert!(r.fin_on && !r.raw_on && !r.both_on);

        // JPG-ONLY + RAW-ONLY: no shot carries both, but the SET does — and "Copy both" over it
        // copies every file in the selection, which is what the Ctrl+C aggregate walk would do.
        let r = bulk_copy_rows(&[&b, &raw_only]);
        assert!(r.both_on, "the set's own 'both' — the L21 agreement with the aggregate rank walk");
        assert_eq!(r.both_label, "Copy both (2)");

        // NOTHING FINISHED: the single row's fallback wording, on a greyed row.
        let r = bulk_copy_rows(&[&raw_only]);
        assert_eq!(r.fin_label, "Copy image");
        assert!(!r.fin_on);

        // AND THE AGGREGATE WALK AGREES WITH THE ROWS (§1A4): the bools Ctrl+C is fed over a
        // selection are the same two facts these rows are lit by.
        let prefs: Vec<(u8, bool)> =
            default_copy_prefs().into_iter().map(|p| (p.mode, p.enabled)).collect();
        let sel: Vec<&Shot> = vec![&b, &raw_only];
        let any_f = sel.iter().any(|s| s.jpg.is_some());
        let any_r = sel.iter().any(|s| s.has_raw && s.raw.is_some());
        assert_eq!(
            ranked_copy_mode(&prefs, any_f, any_r),
            Some(2),
            "the ranked walk picks 'both' over this set — and the row it chips is enabled"
        );
        assert!(bulk_copy_rows(&sel).both_on);
    }

    /// v0.8.194 (verifier e, architect ruling 3) — **A BULK COPY THAT MOVED ONE PHOTOGRAPH NAMES
    /// IT.** The owner's ruling on `copy_result_text` is recorded at its definition: show the
    /// FILENAME and the filetype, never a bare file count. Routing a selection of one through it
    /// answered "1 photo copied to clipboard (1 file)" — strictly less than what that same click
    /// said before this round, and reachable two ordinary ways (the Selection-tile menu's counted
    /// rows mount at a selection of one; an armed Ctrl+C over a set of one takes the bulk branch).
    ///
    /// The discriminator is PHOTOGRAPHS THAT YIELDED FILES, not photographs selected — which is why
    /// the three-shot "Copy RAW" case below, with one RAW among them, must also name its survivor.
    ///
    /// Driven through `clipboard::bulk_copy_toast`, the whole decision, rather than through
    /// `do_copy_kind_bulk`, which would write the real OS clipboard.
    ///
    /// FALSIFIER (L28): drop the `photos == 1` arm and blocks 1 and 2 redden with the counted
    /// sentence (block 3 is that sentence's own composer and is deliberately unaffected);
    /// make the arm test `shots.len() == 1` instead and the three-shot survivor row reddens;
    /// resolve the survivor by a second `find` over the shots rather than `first_counted` and the
    /// survivor row names the wrong photograph the moment a skipped shot precedes it.
    #[test]
    fn a_bulk_copy_of_one_photograph_names_the_file() {
        let pair = shot(Some("C:/f/a.jpg"), Some("C:/f/a.NEF"));
        let jpg_only = shot(Some("C:/f/b.jpg"), None);
        let png = shot(Some("C:/f/c.png"), None);
        let toast = |sel: &[&Shot], kind: i32| -> String {
            crate::clipboard::bulk_copy_toast(sel, &bulk_copy_paths(sel, kind), kind)
        };

        // (1) A SELECTION OF ONE, both files: the single form, verbatim — including its type tag.
        assert_eq!(toast(&[&pair], 2), "HWU_7781 RAW + JPG copied to clipboard");
        assert_eq!(toast(&[&pair], 0), "HWU_7781 JPG copied to clipboard");

        // (2) THE SURVIVOR OF A LARGER SET. Three selected, one RAW between them — one photograph
        //     travelled, so it is named. `first_counted` is what makes this the RIGHT one: the
        //     yielding shot is second, behind a skipped one.
        assert_eq!(toast(&[&jpg_only, &pair, &png], 1), "HWU_7781 RAW copied to clipboard");

        // (3) WHAT THE SINGLE FORM REPLACED, on that very set — the counted composer is unchanged
        //     and still says this; the ruling is about which of the two the toast USES at one.
        let survivor = bulk_copy_paths(&[&jpg_only, &pair, &png], 1);
        assert_eq!((survivor.photos, survivor.skipped), (1, 2));
        assert_eq!(
            bulk_copy_result_text(survivor.photos, survivor.paths.len(), survivor.skipped, bulk_copy_skipped_what(1)),
            "1 photo copied to clipboard (1 file) — 2 have no RAW",
            "the clause the single form cannot carry — it survives in the log line instead"
        );

        // (4) TWO OR MORE travelled → the counted sentence, skipped clause and all.
        let pair2 = shot(Some("C:/f/d.jpg"), Some("C:/f/d.NEF"));
        assert_eq!(
            toast(&[&pair, &pair2, &png], 1),
            "2 photos copied to clipboard (2 files) — 1 has no RAW"
        );
        assert_eq!(toast(&[&pair, &jpg_only], 0), "2 photos copied to clipboard (2 files)");
        assert_eq!(toast(&[&pair, &jpg_only, &png], 2), "3 photos copied to clipboard (4 files)");
    }
}

#[cfg(test)]
mod ctx_populate_tests {
    use super::*;

    fn shot(finished: bool, raw_flag: bool, raw_path: bool) -> Shot {
        Shot {
            id: 0,
            name: "HWU_7781".to_string(),
            has_raw: raw_flag,
            has_jpg: finished,
            raw: if raw_path { Some(std::path::PathBuf::from("C:/f/a.NEF")) } else { None },
            jpg: if finished { Some(std::path::PathBuf::from("C:/f/a.jpg")) } else { None },
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    /// v0.8.125 (C6b = Round-B Y18, C6d) — THE CONTEXT MENU'S COPY ROWS, AS A TABLE.
    ///
    /// Y18: the menu's "Copy RAW" row was enabled on `shot.has_raw` alone — the SCAN's "this shot
    /// has a RAW sibling" — while both the Ctrl+C dispatch and the rank-chip resolver require
    /// `has_raw && raw.is_some()`, i.e. a PATH to copy. So a shot in that gap rendered a lit "Copy
    /// RAW" row whose click copied nothing, sitting beside a keycap the same populate call had put
    /// somewhere else. One predicate now, and this row is why.
    ///
    /// C6d: the whole body is a pure function, which is what makes the two seams testable at all —
    /// the rank-chip seam (which row wears the Ctrl+C cap) and the no-target branch.
    ///
    /// FALSIFIER (L28): restore `has_raw: shot.has_raw` (drop the `raw.is_some()` conjunction) and
    /// the phantom-RAW row fails — the menu lights a row that cannot act. Return the previous
    /// target's fields for `None` instead of the nothing-applicable state and the no-target row
    /// fails. Feed `rank_mode` `has_finished`/`has_raw` in the wrong order and the JPG-only row's
    /// chip lands on the RAW cap.
    #[test]
    fn ctx_populate_publishes_one_predicate_per_copy_row() {
        let d: Vec<(u8, bool)> =
            default_copy_prefs().into_iter().map(|p| (p.mode, p.enabled)).collect();

        // a RAW+JPG pair: both rows live, and the Ctrl+C cap belongs on "Copy both" (mode 2).
        let s = shot(true, true, true);
        let f = ctx_populate_fields(Some(&s), &d);
        assert!(f.has_finished && f.has_raw);
        assert_eq!(f.rank_mode, 2, "the cap goes where the key really acts");

        // THE Y18 GAP: the scan flagged a RAW sibling but no path was resolved. The key would copy
        // the JPG (mode 0); the row must not offer a RAW copy it cannot perform.
        let s = shot(true, true, false);
        let f = ctx_populate_fields(Some(&s), &d);
        assert!(!f.has_raw, "a RAW row with no RAW path is a lit control that does nothing");
        assert_eq!(f.rank_mode, 0, "…and the cap follows the same predicate, so the two agree");

        // RAW-only: no finished file at all — the label falls back to the generic verb.
        let s = shot(false, true, true);
        let f = ctx_populate_fields(Some(&s), &d);
        assert!(!f.has_finished && f.has_raw);
        assert_eq!(f.rank_mode, 1);

        // nothing on disk for either → no row is the shortcut's row (the chip disappears).
        let s = shot(false, false, false);
        assert_eq!(ctx_populate_fields(Some(&s), &d).rank_mode, -1);

        // NO TARGET (an out-of-range ctx index): publish the honest nothing-applicable state
        // rather than leaving the PREVIOUS target's answers on the menu.
        let f = ctx_populate_fields(None, &d);
        assert!(!f.has_finished && !f.has_raw);
        assert_eq!(f.rank_mode, -1);
        assert_eq!(f.copy_fmt_label, "Copy image");
    }
}

#[cfg(test)]
mod ranked_copy_tests {
    use super::*;

    /// v0.8.119 (design-sweep O17/O19/O23): the walk the ctx menu's Ctrl+C keycap now follows.
    /// The load-bearing case is the FIRST row: at the shipped default ranking (2, 0, 1) a RAW+JPG
    /// shot resolves to mode 2 — "Copy both", two rows below the row that used to wear the chip.
    ///
    /// FALSIFIER (L28): make `ranked_copy_mode` ignore the order (e.g. `iter().rev().find(...)`,
    /// or return the first APPLICABLE regardless of `enabled`) and the default-ranking row below
    /// stops returning 2 / the disabled-mode row stops skipping. Drop the `has_finished && has_raw`
    /// conjunction from arm 2 and the raw-only row wrongly answers 2 for a shot with no JPG.
    #[test]
    fn ranked_copy_mode_matches_the_ctrl_c_walk() {
        let d: Vec<(u8, bool)> =
            default_copy_prefs().into_iter().map(|p| (p.mode, p.enabled)).collect();
        assert_eq!(d, vec![(2, true), (0, true), (1, true)], "the shipped default ranking");
        // RAW+JPG at the default ranking → "Copy both", NOT the first menu row.
        assert_eq!(ranked_copy_mode(&d, true, true), Some(2));
        // JPG-only: mode 2 is inapplicable, mode 0 wins.
        assert_eq!(ranked_copy_mode(&d, true, false), Some(0));
        // RAW-only: 2 and 0 are inapplicable, mode 1 wins.
        assert_eq!(ranked_copy_mode(&d, false, true), Some(1));
        // nothing on disk for either → no row is the shortcut's row (the chip disappears).
        assert_eq!(ranked_copy_mode(&d, false, false), None);
        // a user-reordered, partly-ticked list: rank order wins and disabled modes are skipped.
        let reordered = [(1u8, false), (0u8, true), (2u8, true)];
        assert_eq!(
            ranked_copy_mode(&reordered, true, true),
            Some(0),
            "mode 1 is unticked and mode 0 outranks mode 2 here"
        );
    }
}

#[cfg(test)]
mod wm_recipe_tests {
    use super::{wm_position_label, wm_preset_recipe, WmPreset};

    fn preset(kind: i32, out_long: i32, quality_tier: i32, quality_custom: i32, pos: (f32, f32)) -> WmPreset {
        WmPreset {
            // v1.0.0-rc EXPORT FORMAT (F3): the helper builds the SHIPPED format, so every existing
            // assertion in this module keeps the exact string it pinned before this round.
            format: falcon_decode::WebFormat::Jpeg,
            name: "P".into(),
            kind,
            image_path: String::new(),
            text: String::new(),
            font: String::new(),
            text_color: 0,
            opacity_tier: 1,
            size_tier: 1,
            pos_x: pos.0,
            pos_y: pos.1,
            out_long,
            quality_tier,
            opacity_pct: 0,
            size_pct: 0,
            quality_custom,
        }
    }

    /// v0.8.160 (Y9): THE NINE BANDS AND THEIR EDGES.
    ///
    /// Presets store whatever point the drag left behind, so every point in the unit square has to
    /// produce a sentence — and the two BOUNDARIES are the part a reader cannot check by eye.
    /// Exactly `1/3` and exactly `2/3` belong to the MIDDLE band on each axis (see the fn's doc).
    ///
    /// FALSIFIER (L28): change either comparison to `<=` / `>=` and the two boundary asserts redden
    /// (they would read "top-left" and "bottom-right" instead of "center").
    #[test]
    fn the_placement_sentence_covers_the_square_and_names_its_edges() {
        assert_eq!(wm_position_label(0.05, 0.05), "top-left");
        assert_eq!(wm_position_label(0.5, 0.05), "top");
        assert_eq!(wm_position_label(0.95, 0.05), "top-right");
        assert_eq!(wm_position_label(0.05, 0.5), "left");
        assert_eq!(wm_position_label(0.5, 0.5), "center");
        assert_eq!(wm_position_label(0.95, 0.5), "right");
        assert_eq!(wm_position_label(0.05, 0.95), "bottom-left");
        assert_eq!(wm_position_label(0.5, 0.95), "bottom");
        assert_eq!(wm_position_label(0.95, 0.95), "bottom-right");
        // THE EDGES: the ties go to the middle band, on both axes and in both directions.
        let third = 1.0f32 / 3.0;
        assert_eq!(wm_position_label(third, third), "center", "exactly 1/3 is the MIDDLE band");
        assert_eq!(wm_position_label(2.0 * third, 2.0 * third), "center", "…and so is exactly 2/3");
        // …and one hair outside each edge flips, so the bands are not simply collapsed to centre.
        assert_eq!(wm_position_label(third - 0.01, third - 0.01), "top-left");
        assert_eq!(wm_position_label(2.0 * third + 0.01, 2.0 * third + 0.01), "bottom-right");
    }

    /// v0.8.160 (Y9): the RECIPE line's three branches that are not plain formatting — the Full-size
    /// sentinel, the custom-overrides-tier rule, and the placement OMISSION for a preset with no
    /// mark.
    ///
    /// FALSIFIER (L28): print `p.out_long` unconditionally and the Full-size assert reddens with
    /// "100000 px"; read `p.quality_tier` instead of `eff_pct(...)` and the custom-override assert
    /// reddens; drop the `p.kind == 0` arm and the no-mark assert gains a placement clause for a
    /// mark that will never be drawn (the L20 class in one word).
    #[test]
    fn the_preset_recipe_states_the_export_it_will_actually_run() {
        // Tier-driven quality on a downscaled export, with a mark ⇒ the full four-term line.
        let p = preset(2, 2048, 0, 0, (0.95, 0.95));
        let line = wm_preset_recipe(&p);
        assert!(line.starts_with("2048 px · q"), "{line}");
        assert!(line.ends_with("· text mark · bottom-right"), "{line}");

        // THE SENTINEL: 100000 is "Full", not a pixel count the photographer could ever have typed.
        let p = preset(1, 100_000, 0, 0, (0.05, 0.5));
        let line = wm_preset_recipe(&p);
        assert!(line.starts_with("Full size · q"), "{line}");
        assert!(line.ends_with("· image mark · left"), "{line}");

        // THE CUSTOM OVERRIDE: a typed value (> 0) beats the named tier, exactly as the exporter
        // reads it — the tooltip must not describe a different export from the row it labels.
        let tiered = wm_preset_recipe(&preset(2, 2048, 3, 0, (0.5, 0.5)));
        let custom = wm_preset_recipe(&preset(2, 2048, 3, 55, (0.5, 0.5)));
        assert!(custom.contains("· q55 ·"), "a typed quality wins over the tier: {custom}");
        assert_ne!(tiered, custom, "…and it really differs from the tier line");
        // …and it is clamped into a legal JPEG quality rather than printed raw.
        assert!(wm_preset_recipe(&preset(2, 2048, 3, 900, (0.5, 0.5))).contains("· q100 ·"));
        assert!(wm_preset_recipe(&preset(2, 2048, 3, -7, (0.5, 0.5))).contains("· q"), "a negative custom falls back to the tier");

        // THE OMISSION: no mark ⇒ no placement clause, whatever the leftover pos_x/pos_y say.
        let none = wm_preset_recipe(&preset(0, 2048, 0, 0, (0.95, 0.95)));
        assert!(none.ends_with("· no mark"), "{none}");
        assert!(!none.contains("bottom-right"), "a mark that will not be drawn has no position: {none}");
    }
}
/// queue 34 (§1.D) — **THE BRIEF'S TABLE, AND ITS AGREEMENT WITH THE RECIPE.**
///
/// `wm_recipe_tests` above is deliberately UNTOUCHED: the term extraction this round made must
/// leave `wm_preset_recipe`'s output byte-identical, and the way to prove that is to change nothing
/// about the rows that pin it. What is new lives here.
#[cfg(test)]
mod wm_brief_tests {
    use super::{wm_preset_brief, wm_preset_recipe, WmPreset};
    use falcon_decode::WebFormat;

    fn preset(fmt: WebFormat, out_long: i32, kind: i32, quality_tier: i32, quality_custom: i32) -> WmPreset {
        WmPreset {
            format: fmt,
            name: "P".into(),
            kind,
            image_path: String::new(),
            text: String::new(),
            font: String::new(),
            text_color: 0,
            opacity_tier: 1,
            size_tier: 1,
            pos_x: 0.95,
            pos_y: 0.95,
            out_long,
            quality_tier,
            opacity_pct: 0,
            size_pct: 0,
            quality_custom,
        }
    }

    /// The whole grid the owner's four terms have to answer: two formats × two sizes × the three
    /// mark kinds × a tiered and a typed quality. 24 presets, and the two OMISSIONS are the part
    /// that matters — a PNG has no compression term and an unmarked preset has no mark term, so
    /// those rows mount one chip fewer rather than a chip that says "none".
    ///
    /// FALSIFIER (L28): read `p.quality_tier` instead of `eff_pct(...)` in `out_quality_term` and
    /// every typed-quality row reddens (`q80` against `q88`); return `"PNG"` there instead of the
    /// empty string and every PNG row reddens with a compression chip for a format that has no
    /// compression setting; drop the `100_000` sentinel from `out_size_term` and the Full-size rows
    /// read "100000 px".
    #[test]
    fn the_preset_brief_states_the_four_characteristics_the_owner_asked_for() {
        for (fmt, fmt_word) in [(WebFormat::Jpeg, "JPG"), (WebFormat::Png, "PNG")] {
            for (long, size_word) in [(2048, "2048 px"), (100_000, "Full size")] {
                for (kind, mark_word) in [(0, ""), (1, "image mark"), (2, "text mark")] {
                    for (tier, custom, jpg_q) in [(1, 0, "q80"), (0, 88, "q88")] {
                        let p = preset(fmt, long, kind, tier, custom);
                        let b = wm_preset_brief(&p);
                        let want_q = if fmt == WebFormat::Png { "" } else { jpg_q };
                        assert_eq!(
                            (b.fmt.as_str(), b.size.as_str(), b.quality.as_str(), b.mark.as_str()),
                            (fmt_word, size_word, want_q, mark_word),
                            "brief for {fmt:?} / long {long} / kind {kind} / tier {tier} custom {custom}"
                        );
                    }
                }
            }
        }
        // The clamp the exporter applies is the clamp the chip states — a hand-edited settings.json
        // cannot put an illegal quality on the row.
        assert_eq!(wm_preset_brief(&preset(WebFormat::Jpeg, 2048, 2, 3, 900)).quality.as_str(), "q100");
        assert_eq!(
            wm_preset_brief(&preset(WebFormat::Jpeg, 2048, 2, 3, -7)).quality.as_str(),
            "q97",
            "a negative custom falls back to the tier, exactly as `eff_pct` reads it"
        );
    }

    /// queue 34 §1.D / R7 — **THE TWO COMPOSERS AGREE, TERM BY TERM.**
    ///
    /// The chips and the hover tooltip describe the same export, and the ONLY structural reason
    /// they can be trusted to is that both read the same three helpers. This row is that claim's
    /// falsifier: for every preset in the grid, the recipe line must CONTAIN each of the brief's
    /// terms — with the two documented substitutions where the tooltip fills a slot the chips omit
    /// (a PNG's container noun, and "no mark").
    ///
    /// FALSIFIER (L28): re-inline any term in `wm_preset_recipe` — print `p.out_long` unconditionally,
    /// or re-derive the quality from `p.quality_tier` — and the corresponding `contains` reddens with
    /// the recipe line and the term that is missing from it.
    #[test]
    fn the_brief_and_the_recipe_are_composed_from_the_same_terms() {
        for fmt in [WebFormat::Jpeg, WebFormat::Png] {
            for long in [2048, 100_000] {
                for kind in [0, 1, 2] {
                    for (tier, custom) in [(1, 0), (0, 88)] {
                        let p = preset(fmt, long, kind, tier, custom);
                        let (b, line) = (wm_preset_brief(&p), wm_preset_recipe(&p));
                        assert!(line.contains(b.size.as_str()), "size term missing from {line:?}");
                        let q = if b.quality.is_empty() { "PNG" } else { b.quality.as_str() };
                        assert!(line.contains(q), "quality term {q:?} missing from {line:?}");
                        let m = if b.mark.is_empty() { "no mark" } else { b.mark.as_str() };
                        assert!(line.contains(m), "mark term {m:?} missing from {line:?}");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod preset_name_tests {
    use super::*;
    #[test]
    fn preset_name_ok_rejects_blank_and_whitespace() {
        assert!(!preset_name_ok(""));
        assert!(!preset_name_ok(" "));
        assert!(!preset_name_ok("\t \u{a0}")); // a tab, a space and a NBSP — all Unicode whitespace
        assert!(preset_name_ok("Instagram"));
        assert!(preset_name_ok("  Studio brand  "), "padding is not emptiness — the name is real");
    }

    /// v0.8.187 (W1 i, owner design D24) — **THE NAME IS A FILENAME COMPONENT NOW.**
    ///
    /// With the sheet's suffix toggle on, this string is written into `<stem>_<preset>.jpg`. Each
    /// row below is a name the OS cannot express, and each one used to be savable.
    ///
    /// RED-FIRST: every assert in this row fails against the pre-v0.8.187 one-liner
    /// (`!name.trim().is_empty()`), which called all of them savable.
    #[test]
    fn preset_name_ok_rejects_what_a_filename_cannot_hold() {
        // The path-separator pair is the one with teeth: it does not make a bad name, it makes a
        // DIFFERENT PLACE — `Studio/Web` re-roots the deliverable into a subfolder that may not
        // exist, and the run fails on every file with a message about the wrong thing.
        assert!(!preset_name_ok("Studio/Web"));
        assert!(!preset_name_ok("Studio\\Web"));
        // …and the alternate-data-stream colon, the wildcard pair, the redirection pair, the pipe
        // and the quote.
        for bad in ["a:b", "a*b", "a?b", "a<b", "a>b", "a|b", "a\"b"] {
            assert!(!preset_name_ok(bad), "{bad} is not expressible as a filename");
        }
        assert!(!preset_name_ok("tab\there"), "control characters too");
        // The DOS devices, with and without an extension, in any case.
        for dev in ["NUL", "nul", "CON", "prn", "AUX", "COM1", "lpt9", "nul.jpg"] {
            assert!(!preset_name_ok(dev), "{dev} is a reserved device name");
        }
        assert!(preset_name_ok("COM0"), "…but COM0 and LPT0 are not reserved");
        assert!(preset_name_ok("COM10"), "…nor is COM10");
        // A trailing dot is stripped by the shell, so the app and the disk would disagree about
        // the name of the file that was written (L42, in the small).
        assert!(!preset_name_ok("Instagram."));
        assert!(preset_name_ok("v1.2 web"), "an interior dot is ordinary");
    }

    /// The compose-time belt, for names PERSISTED by an older build (settings.json survives the
    /// upgrade, so `preset_name_ok` at the input cannot be the only guard).
    #[test]
    fn sanitize_name_component_is_the_second_belt() {
        assert_eq!(sanitize_name_component("Instagram"), "Instagram", "a legal name is untouched");
        assert_eq!(sanitize_name_component("  Studio brand  "), "Studio brand", "trimmed");
        assert_eq!(sanitize_name_component("Studio/Web"), "Studio_Web", "no separator survives");
        assert_eq!(sanitize_name_component("a:b*c?"), "a_b_c_");
        assert_eq!(sanitize_name_component("Instagram. "), "Instagram", "trailing dots and spaces go");
        assert_eq!(sanitize_name_component("NUL"), "NUL_", "the device is suffixed out of reserve");
        assert_eq!(sanitize_name_component("///"), "___", "…and a name of separators is still a name");
        assert_eq!(sanitize_name_component(" . "), "preset", "an empty result still names the file");
        let once = sanitize_name_component("Studio/Web.");
        assert_eq!(sanitize_name_component(&once), once, "idempotent");
    }

    /// v0.8.187 (W1 i): ONE producer of the deliverable's name — the collision scan, the run and
    /// the manifest key all read it, so a modal's count and the run's behaviour cannot diverge.
    #[test]
    fn the_web_deliverable_name_is_composed_in_one_place() {
        assert_eq!(web_deliverable_name("HWU_1234", None, falcon_decode::WebFormat::Jpeg), "HWU_1234.jpg");
        assert_eq!(web_deliverable_name("HWU_1234", Some("Instagram"), falcon_decode::WebFormat::Jpeg), "HWU_1234_Instagram.jpg");
        assert_eq!(
            web_deliverable_name("HWU_1234", Some("Studio/Web"), falcon_decode::WebFormat::Jpeg),
            "HWU_1234_Studio_Web.jpg",
            "the belt runs INSIDE the producer, so no caller can forget it"
        );
        // v1.0.0-rc EXPORT FORMAT (F2): the EXTENSION is the run's format, from the enum's own
        // `ext()`. The stem, the suffix and the sanitizer are untouched by it — only the last
        // three characters move — which is what lets a stem legitimately hold both renderings.
        assert_eq!(web_deliverable_name("HWU_1234", None, falcon_decode::WebFormat::Png), "HWU_1234.png");
        assert_eq!(
            web_deliverable_name("HWU_1234", Some("Studio/Web"), falcon_decode::WebFormat::Png),
            "HWU_1234_Studio_Web.png",
            "the sanitizer runs on the PNG stop too — the belt is not format-shaped"
        );
    }
}

// ───────────────────── v0.8.36 durable-writer + data-safety tests ─────────────────────
#[cfg(test)]
mod writer_tests {
    use super::*;

    /// v0.8.187 (X9/X12): the two sentences the export sheet gained — WHY Save is grey, and WHAT the
    /// files will be called. Both are composed from the same predicates the behaviour uses, which is
    /// the whole point of composing them in Rust.
    ///
    /// FALSIFIER (L28): give `preset_name_problem` a rule `preset_name_ok` does not have (or drop
    /// one it does) and the paired rows below disagree — the loop asserts the two are the SAME
    /// predicate, which is what stops the sentence and the greying from drifting apart.
    #[test]
    fn the_preset_name_reason_and_the_filename_example_say_what_the_rules_do() {
        // The pairing: a problem sentence exists EXACTLY when the name is not savable (except for
        // the empty field, which is unsavable but must not scold).
        for n in ["Instagram", "v1.2 web", "  Studio brand  ", "COM0"] {
            assert!(preset_name_ok(n), "{n} is savable");
            assert_eq!(preset_name_problem(n), "", "{n} has nothing to explain");
        }
        for n in ["Studio/Web", "a:b", "Instagram.", "NUL", "lpt9", "tab\there"] {
            assert!(!preset_name_ok(n), "{n} is not savable");
            assert!(!preset_name_problem(n).is_empty(), "{n} must say why: it is greyed");
        }
        assert_eq!(preset_name_problem(""), "", "an untouched field is not scolded");
        assert_eq!(preset_name_problem("   "), "", "…nor a field of spaces");
        // The sentences name the rule that was broken, not a generic complaint.
        assert!(preset_name_problem("Studio/Web").contains("can\'t contain"));
        assert!(preset_name_problem("Instagram.").contains("dot"));
        assert!(preset_name_problem("NUL").contains("device name"));

        // X12: the example is the REAL output name, through the run's own producer — so the
        // sanitizer is visible before the run rather than discovered in the folder after it.
        assert_eq!(web_name_example(None, falcon_decode::WebFormat::Jpeg), "Files will be named HWU_1234.jpg");
        assert_eq!(
            web_name_example(Some("Instagram"), falcon_decode::WebFormat::Jpeg),
            "Files will be named HWU_1234_Instagram.jpg"
        );
        // v1.0.0-rc EXPORT FORMAT (F2): the caption under the suffix toggle names the file the run
        // would ACTUALLY write — including its extension. A `.jpg` here under a PNG run would be
        // the L42 class in one character, four rows below the row that decides it.
        assert_eq!(
            web_name_example(Some("Instagram"), falcon_decode::WebFormat::Png),
            "Files will be named HWU_1234_Instagram.png"
        );
        assert_eq!(
            web_name_example(Some("Studio/Web"), falcon_decode::WebFormat::Jpeg),
            "Files will be named HWU_1234_Studio_Web.jpg",
            "a legacy illegal name shows what it will ACTUALLY be called"
        );
    }

    /// v1.0.0-rc EXPORT FORMAT (F3) — **AN OLD SETTINGS FILE, AND AN OLD PRESET, ARE JPG.**
    ///
    /// The whole migration is `WebFormat`'s `Default` plus the struct-level `#[serde(default)]`
    /// both structs already carried — which is a claim about two crates' derive attributes, so it
    /// is asserted against real JSON rather than reasoned about. A settings.json written by any
    /// build before this one has no `out_format` key at all; a preset saved before this one has no
    /// `format`. Both must load as the format they were actually written under, and neither may
    /// fail to deserialise — a hard error there would drop the user's whole file.
    ///
    /// FALSIFIERS (L28): make `WebFormat::default()` answer `Png` and both "an old file is JPG"
    /// rows redden; drop `#[serde(rename_all = "lowercase")]` and the spelling row reddens with
    /// `"Png"`; give either field a non-defaulting type and the missing-key rows fail to parse.
    #[test]
    fn the_export_format_persists_and_an_old_file_reads_as_jpg() {
        use falcon_decode::WebFormat;
        // (1) THE WIRE SPELLING, pinned: it is what a hand-edited settings.json will contain.
        assert_eq!(serde_json::to_string(&WebFormat::Jpeg).unwrap(), "\"jpeg\"");
        assert_eq!(serde_json::to_string(&WebFormat::Png).unwrap(), "\"png\"");
        assert_eq!(serde_json::from_str::<WebFormat>("\"png\"").unwrap(), WebFormat::Png);
        assert_eq!(serde_json::from_str::<WebFormat>("\"jpeg\"").unwrap(), WebFormat::Jpeg);

        // (2) A PRESET WITHOUT THE KEY — exactly what every saved preset on disk looks like today.
        let old: WmPreset = serde_json::from_str(
            r#"{"name":"Instagram","kind":2,"out_long":2048,"quality_tier":1}"#,
        )
        .expect("an old preset must still load");
        assert_eq!(old.format, WebFormat::Jpeg, "an old preset is the format it was saved under");
        assert_eq!(old.name, "Instagram", "…and the rest of the recipe is intact");
        // …and it round-trips as PNG once the user picks one.
        let png = WmPreset { format: WebFormat::Png, ..old.clone() };
        let back: WmPreset = serde_json::from_str(&serde_json::to_string(&png).unwrap()).unwrap();
        assert_eq!(back.format, WebFormat::Png, "a saved PNG preset comes back a PNG preset");

        // (3) A SETTINGS FILE WITHOUT THE KEY. The struct is large; `{}` is the extreme case of the
        //     same absence and exercises the container default for every field at once.
        let s: Settings = serde_json::from_str("{}").expect("an empty settings file must load");
        assert_eq!(s.out_format, WebFormat::Jpeg, "an old settings.json exports JPG, as it always did");
        let s2: Settings = serde_json::from_str(r#"{"out_format":"png","out_long":4096}"#)
            .expect("a settings file that names the format must load it");
        assert_eq!(s2.out_format, WebFormat::Png);
        assert_eq!(s2.out_long, 4096, "the neighbouring field is unaffected");

        // (4) THE PRESET TOOLTIP distinguishes two recipes that differ only in format — the whole
        //     reason the field is IN the preset. The JPG line is byte-identical to the shipped one.
        //     (The placement reads top-left because the JSON above carries no pos_x/pos_y: the
        //     absent-key case again, and the same struct-level default that supplies the format.)
        let jpg_tip = wm_preset_recipe(&old);
        let png_tip = wm_preset_recipe(&png);
        assert_eq!(jpg_tip, "2048 px · q80 · text mark · top-left", "the JPG line is unchanged");
        assert_eq!(png_tip, "2048 px · PNG · text mark · top-left", "…and a PNG says PNG, not a q");
        assert_ne!(jpg_tip, png_tip, "two presets that differ only in format must not read alike");
    }

    /// v1.0.0-rc EXPORT FORMAT (F4) — **THE OUTPUT SECTION'S COMPOSED CAPTIONS, EVERY STATE.**
    ///
    /// The sheet leaves the Quality row mounted (and, since the tail, inert) on a PNG; the CAPTION is
    /// what tells the user why it is grey. The Format row's caption is the round's headline sentence
    /// — the answer to "can Falcon convert images?" — and it moved into Rust in the tail for the
    /// same reason: a sentence written in a Slint literal is one no row can read.
    ///
    /// THE HONESTY ASSERTS ARE NOT DECORATION. Two of the three shipped strings were false for real
    /// inputs (§R-B B-R1/B-R2): "lossless" is a claim about a FILE that this pipeline flattened onto
    /// white and stripped to 8 bits until round 35 (the encoder is still the only lossless stage, and a
    /// HEIC is still flattened by its OS decoder), and "converted from every source" is contradicted by the run's own
    /// toast. A word-level assert is the only thing that stops either from being written back in by a
    /// later hand that finds the shorter phrasing tempting.
    ///
    /// FALSIFIERS (L28): drop the format arm and the two PNG rows redden with a JPEG tier sentence;
    /// move the format arm BELOW the custom arm and the "PNG with a custom quality" row reddens
    /// with `""`; drop the `clamp` and a corrupt tier panics instead of reading as Web; put
    /// "lossless" back into either caption and the honesty assert reddens.
    #[test]
    fn the_quality_caption_says_when_the_quality_does_not_apply() {
        use falcon_decode::WebFormat;
        // The four JPEG tiers, verbatim from the sheet they were moved out of.
        assert_eq!(out_quality_caption(WebFormat::Jpeg, 0, 0), "smallest files for web pages");
        assert_eq!(out_quality_caption(WebFormat::Jpeg, 1, 0), "crisp for Instagram & social");
        assert_eq!(out_quality_caption(WebFormat::Jpeg, 2, 0), "high detail for prints");
        assert_eq!(out_quality_caption(WebFormat::Jpeg, 3, 0), "near-lossless, largest files");
        // A typed value describes itself — the Seg's Custom cell shows the number.
        assert_eq!(out_quality_caption(WebFormat::Jpeg, 1, 88), "", "a custom quality needs no sentence");
        // PNG answers the same way whatever the tier says, INCLUDING with a custom value armed —
        // the tier is still there (the user may switch back), it just cannot reach the file.
        assert_eq!(out_quality_caption(WebFormat::Png, 1, 0), PNG_QUALITY_CAPTION);
        assert_eq!(out_quality_caption(WebFormat::Png, 3, 0), PNG_QUALITY_CAPTION);
        assert_eq!(
            out_quality_caption(WebFormat::Png, 1, 88),
            PNG_QUALITY_CAPTION,
            "a custom quality is just as inapplicable — the format decides FIRST"
        );
        assert_eq!(PNG_QUALITY_CAPTION, "not used for PNG — larger files, no loss");
        // A tier from outside the four stops reads as the first one rather than panicking.
        assert_eq!(out_quality_caption(WebFormat::Jpeg, -3, 0), "smallest files for web pages");
        assert_eq!(out_quality_caption(WebFormat::Jpeg, 99, 0), "near-lossless, largest files");
        
        // THE FORMAT ROW'S CAPTION, both stops, and the index guard `from_index` cannot produce
        // but a hand-written call could.
        assert_eq!(out_format_caption(WebFormat::Jpeg), "any image in, JPG out — smallest files");
        assert_eq!(out_format_caption(WebFormat::Png), "any image in, PNG out — no compression loss");
        assert_ne!(
            out_format_caption(WebFormat::Jpeg),
            out_format_caption(WebFormat::Png),
            "the two stops must not read alike — the caption is what distinguishes them"
        );
        
        // THE HONESTY ASSERTS (§R-B B-R1/B-R2). Until round 35 `over_white` + `STRIP_16` at decode and RGB8
        // at encode meant the DELIVERABLE was never lossless; since round 35 the PNG stop keeps what the file
        // holds, but a HEIC is still flattened by its OS decoder and the JPG stop still composites, so no
        // caption may call the DELIVERABLE lossless unqualified; and the run skips RAW-only and
        // unsupported picks, so no caption may claim every source is converted.
        for s in [
            out_format_caption(WebFormat::Jpeg),
            out_format_caption(WebFormat::Png),
            PNG_QUALITY_CAPTION,
        ] {
            assert!(
                !s.to_lowercase().contains("lossless"),
                "the encoder is lossless; the deliverable is not for every source (a HEIC is flattened by its OS decoder, the JPG stop composites): {s:?}"
            );
            assert!(
                !s.contains("every source"),
                "the run skips RAW-only and unsupported picks and says so in its own toast: {s:?}"
            );
        }
    }

    /// **v0.8.181 — AN OLDER WORKER MUST NOT CLOBBER A NEWER PAYLOAD.**
    ///
    /// The failure it closes is a silent one, which is why it gets a row: the drain takes whatever
    /// is in the slot and refuses it by id, so a clobbered fresh payload leaves the user with an
    /// empty preview and the log with nothing in it.
    ///
    /// FALSIFIER (L28, RED-FIRST — RUN): make `install_latest_drop` write unconditionally (the
    /// pre-fix shape at both call sites) and row 2 reads `left: "old" right: "new"`.
    #[test]
    fn an_older_worker_never_clobbers_a_newer_payload() {
        let slot: Mutex<Option<(u64, &'static str)>> = Mutex::new(None);
        let held = |s: &Mutex<Option<(u64, &'static str)>>| s.lock().unwrap().map(|d| d.1);

        // Row 1: an empty slot takes anything.
        assert_eq!(install_latest_drop(&slot, 2, (2, "new"), |d| d.0), None);
        assert_eq!(held(&slot), Some("new"));

        // Row 2: request #1's worker finishes AFTER #2's and finds #2 already waiting. It is stale
        // by construction — the drain would refuse it a tick later — so it does not get to destroy
        // the answer the user is actually waiting for.
        assert_eq!(
            install_latest_drop(&slot, 1, (1, "old"), |d| d.0),
            Some(2),
            "the drop is REPORTED, so the log can say a payload was discarded"
        );
        assert_eq!(held(&slot), Some("new"), "THE FIX: the newer payload survives");

        // Row 3: …and a genuinely newer one still replaces it, which is the whole point of the slot.
        assert_eq!(install_latest_drop(&slot, 3, (3, "newer"), |d| d.0), None);
        assert_eq!(held(&slot), Some("newer"));
    }

    /// v0.8.121 (F16). FALSIFIER (L28): reword either Slint surface or the export-time entry away
    /// from this fn and the "one sentence" assert below no longer describes the app — the sentence
    /// exists precisely so there is one place to change.
    #[test]
    fn the_missing_typeface_fact_has_one_sentence() {
        let s = wm_font_missing_text("Brandon Grotesque");
        assert_eq!(
            s,
            "“Brandon Grotesque” isn't installed on this machine — the watermark exports in a substitute typeface."
        );
        assert!(s.contains("substitute typeface"), "the shared vocabulary");
        assert!(!s.starts_with('⚠'), "the warn glyph belongs to the surface, not the sentence");
    }
}
