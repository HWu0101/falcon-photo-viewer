//! Tests of `photo_details_model.rs`, mounted from it as `tests`: the panels' minimum widths, the info views, Esc's
//! route and the floating EXIF cards.
use super::*;

#[cfg(test)]
mod panel_min_tests {
    use super::*;

    #[test]
    fn encode_decode_round_trip() {
        // v0.8.138 (X3): the round trip now spans the full 4x3 space — both min flags against all
        // three views — and the token is 3 chars.
        for (i, r) in [(false, false), (true, false), (false, true), (true, true)] {
            for v in [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL] {
                assert_eq!(decode_panel_min(&encode_panel_min(i, r, v)), Some((i, r, v)));
            }
        }
        // The first two chars are byte-for-byte what v0.8.89 wrote, in the same order — the view is
        // APPENDED, never interleaved. This is the assert that would catch a "tidier" re-ordering.
        assert_eq!(encode_panel_min(true, false, INFO_VIEW_STANDARD), "101");
        assert_eq!(encode_panel_min(false, true, INFO_VIEW_SIMPLE), "010");
        assert_eq!(encode_panel_min(true, true, INFO_VIEW_FULL), "112");
        // An out-of-range view is written as STANDARD rather than as a char nothing can read back.
        assert_eq!(encode_panel_min(false, false, 7), "001");
    }

    /// v0.8.138 (X3): THE LEGACY TOKEN, AND IT IS THE POINT OF THE WHOLE ENCODING CHOICE.
    ///
    /// Every settings.json in the field carries 2-char tokens. They must keep their exact old
    /// meaning without being migrated, rewritten or reinterpreted — so a 2-char token decodes to
    /// the same two booleans it always did, plus STANDARD, which is the view those releases were
    /// always in. The first write after this upgrade replaces the token with its 3-char form
    /// naturally, through `lru_upsert`, because the user arranged something.
    ///
    /// FALSIFIER (L28): make `decode_panel_min` reject `b.len() != 3` (i.e. "clean up" the legacy
    /// arm) and every folder anyone has ever arranged forgets its layout — this row reddens on the
    /// first assert. Change the absent-view default from STANDARD to SIMPLE and it reddens with the
    /// view number, which is the user-visible harm: folders reopening two rows tall.
    #[test]
    fn a_legacy_two_char_token_keeps_its_old_meaning() {
        assert_eq!(decode_panel_min("10"), Some((true, false, INFO_VIEW_STANDARD)));
        assert_eq!(decode_panel_min("01"), Some((false, true, INFO_VIEW_STANDARD)));
        assert_eq!(decode_panel_min("00"), Some((false, false, INFO_VIEW_STANDARD)));
        assert_eq!(decode_panel_min("11"), Some((true, true, INFO_VIEW_STANDARD)));
        // And the two shapes AGREE where they overlap: a legacy token and the 3-char token this
        // build would write for the same standard-view arrangement decode identically.
        for (i, r) in [(false, false), (true, false), (false, true), (true, true)] {
            let legacy = format!("{}{}", i as u8, r as u8);
            assert_eq!(
                decode_panel_min(&legacy),
                decode_panel_min(&encode_panel_min(i, r, INFO_VIEW_STANDARD)),
                "the legacy shape and the new shape must mean the same thing for {legacy:?}"
            );
        }
    }

    #[test]
    fn decode_rejects_garbage() {
        assert_eq!(decode_panel_min(""), None);
        assert_eq!(decode_panel_min("1"), None);
        assert_eq!(decode_panel_min("2x"), None);
        assert_eq!(decode_panel_min("ab"), None);
        // v0.8.138 (X3) — RE-PINNED, AND THE CHANGE IS STATED RATHER THAN QUIETLY DROPPED. "111"
        // used to be garbage (wrong length) and is now a LEGAL 3-char record: both panels minimised,
        // standard view. That is the direct, intended consequence of admitting a 3-char token, and
        // it costs nothing — no build ever WROTE "111", so no stored byte changes meaning.
        assert_eq!(decode_panel_min("111"), Some((true, true, INFO_VIEW_STANDARD)));
        // The garbage the new grammar admits instead: a bad VIEW char, and length 4.
        assert_eq!(decode_panel_min("113"), None, "view chars are 0/1/2 only");
        assert_eq!(decode_panel_min("11x"), None);
        assert_eq!(decode_panel_min("1111"), None, "3 chars is the ceiling, not a floor");
        assert_eq!(decode_panel_min("x11"), None, "the min bits are still strict");
    }
    #[test]
    fn pack_presence_rules() {
        assert_eq!(pack_panel_min(None, None, None), None, "never recorded → None");
        assert_eq!(
            pack_panel_min(Some(true), Some(false), Some(INFO_VIEW_FULL)),
            Some((true, false, INFO_VIEW_FULL))
        );
        // a partial hand-edit fills the missing side with the default.
        assert_eq!(pack_panel_min(Some(true), None, None), Some((true, false, INFO_VIEW_STANDARD)));
        assert_eq!(pack_panel_min(None, Some(true), None), Some((false, true, INFO_VIEW_STANDARD)));
        // v0.8.138: the view alone is enough to make a record present…
        assert_eq!(
            pack_panel_min(None, None, Some(INFO_VIEW_SIMPLE)),
            Some((false, false, INFO_VIEW_SIMPLE))
        );
        // …and an out-of-range one degrades to STANDARD rather than to something undrawable.
        assert_eq!(pack_panel_min(None, None, Some(-3)), Some((false, false, INFO_VIEW_STANDARD)));
    }
    #[test]
    fn views_clamp_to_standard() {
        for v in [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL] {
            assert_eq!(info_view_or_standard(v), v, "a real view is its own value");
        }
        for v in [-1, 3, 99, i32::MIN, i32::MAX] {
            assert_eq!(info_view_or_standard(v), INFO_VIEW_STANDARD, "{v} must degrade to STANDARD");
        }
    }
    #[test]
    fn resolve_precedence_mirrors_sort() {
        // A legacy 2-char MRU entry and a v0.8.138 3-char one, side by side in the same list —
        // which is exactly what a settings.json looks like for the first few folders after upgrade.
        let mru =
            vec![("C:/A".to_string(), "10".to_string()), ("C:/B".to_string(), "012".to_string())];
        // JSON attr wins over the MRU.
        assert_eq!(
            resolve_panel_min(Some((false, true, INFO_VIEW_SIMPLE)), &mru, "C:/A", 10),
            Some((false, true, INFO_VIEW_SIMPLE))
        );
        // No JSON attr → the MRU is consulted. C:/A is legacy → STANDARD; C:/B carries FULL.
        assert_eq!(resolve_panel_min(None, &mru, "C:/A", 10), Some((true, false, INFO_VIEW_STANDARD)));
        assert_eq!(resolve_panel_min(None, &mru, "C:/B", 10), Some((false, true, INFO_VIEW_FULL)));
        // Unknown folder → None (default behavior unchanged).
        assert_eq!(resolve_panel_min(None, &mru, "C:/Z", 10), None);
        // cap 0 = memory OFF → never read, even with a JSON attr present.
        assert_eq!(resolve_panel_min(Some((true, true, INFO_VIEW_FULL)), &mru, "C:/A", 0), None);
    }
}

#[cfg(test)]
mod info_panel_three_state_tests {
    use super::*;

    #[test]
    fn old_schema_hidden_migrates_to_minimized_once() {
        // The owner's live file shape: old schema (no marker), info_open pressed-i false.
        let mut s: Settings = serde_json::from_str(r#"{"info_open": false}"#).unwrap();
        assert!(!s.info_open_v2, "absent marker key MUST read old-schema (field-level default)");
        assert!(migrate_info_panel(&mut s), "old-hidden converts");
        assert!(s.info_open, "…to OPEN");
        assert!(s.info_min_boot, "…MINIMIZED (the visible stub)");
        assert!(s.info_open_v2, "…and the marker is stamped");
        // Idempotent: a second pass (e.g. a hard kill before any save) is a clean no-op.
        s.info_min_boot = false;
        assert!(!migrate_info_panel(&mut s), "second run: no re-conversion");
        assert!(s.info_open && !s.info_min_boot && s.info_open_v2);
    }

    #[test]
    fn old_schema_open_gains_marker_only() {
        let mut s: Settings = serde_json::from_str(r#"{"info_open": true}"#).unwrap();
        assert!(!migrate_info_panel(&mut s), "open stays open — nothing to convert (not logged)");
        assert!(s.info_open && !s.info_min_boot);
        assert!(s.info_open_v2, "the marker still stamps so later saves are new-schema");
        // An entirely-empty old file behaves the same (info_open fills true from the container default).
        let mut e: Settings = serde_json::from_str("{}").unwrap();
        assert!(e.info_open, "container default");
        assert!(!migrate_info_panel(&mut e));
        assert!(e.info_open && e.info_open_v2);
    }

    #[test]
    fn new_schema_fully_off_is_respected() {
        // The deliberate Settings fully-off: marker present → NO migration, hidden stays hidden.
        let mut s: Settings =
            serde_json::from_str(r#"{"info_open": false, "info_open_v2": true}"#).unwrap();
        assert!(!migrate_info_panel(&mut s));
        assert!(!s.info_open, "deliberate fully-off survives the load untouched");
        assert!(!s.info_min_boot);
    }

    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn marker_persists_and_transient_never_does() {
        // Fresh installs are born new-schema (no migration, no log) …
        assert!(Settings::default().info_open_v2, "fresh install = new-schema");
        // … and a round-trip carries the marker but NEVER the transient boot signal.
        let mut s = Settings::default();
        s.info_min_boot = true; // even if set, it must not serialize
        let j = serde_json::to_string(&s).unwrap();
        assert!(j.contains("\"info_open_v2\": true") || j.contains("\"info_open_v2\":true"));
        assert!(!j.contains("info_min_boot"), "transient field is serde(skip)");
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert!(back.info_open_v2 && !back.info_min_boot);
    }

    // ── v0.8.93 rulings ──────────────────────────────────────────────────────────────────────────

    #[test]
    fn expanded_is_the_one_derived_predicate() {
        assert!(info_expanded(true, false), "open + not minimized = EXPANDED");
        assert!(!info_expanded(true, true), "the stub shows no metadata");
        assert!(!info_expanded(false, false));
        assert!(!info_expanded(false, true), "off wins over a remembered min");
    }

    /// Ruling 1's full table: the ON half is the v0.8.92 behaviour byte-for-byte, and the OFF half
    /// is the new transient-reveal grammar — arm, then commit — with the reveal context's own gate.
    #[test]
    fn i_key_action_table() {
        // Panel ON (normal view): unchanged toggle, and `revealed` is irrelevant there.
        for revealed in [false, true] {
            assert_eq!(info_key_action(true, false, revealed, false, false), InfoKeyAction::SetMin(true));
            assert_eq!(info_key_action(true, true, revealed, false, false), InfoKeyAction::SetMin(false));
        }
        // Panel ON stays a plain toggle in COMPARE — the expanded panel really does mount over the
        // A/B split (its mount gate carries no compare term), so the key must keep working there
        // (ruling 3 does not touch the ON states).
        assert_eq!(info_key_action(true, false, false, false, true), InfoKeyAction::SetMin(true));
        assert_eq!(info_key_action(true, true, false, false, true), InfoKeyAction::SetMin(false));
        // v0.8.94 (audit C1): IMMERSIVE is different — it hard-unmounts BOTH surfaces, so the key
        // is inert there in EVERY state. Previously the ON branch ignored `imm` and wrote info-min
        // invisibly (and the tick recorder persisted it into the folder's panel memory).
        for (min, revealed, cmp) in [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, true, false),
            (false, false, true),
            (true, true, true),
        ] {
            assert_eq!(
                info_key_action(true, min, revealed, true, cmp),
                InfoKeyAction::Nothing,
                "ON in immersive: nothing mounts, so the key writes nothing (min={min})"
            );
        }
        // FULLY-OFF, normal view: first press ARMS the stub, second press (stub up) RESTORES.
        assert_eq!(info_key_action(false, false, false, false, false), InfoKeyAction::ArmReveal);
        assert_eq!(info_key_action(false, true, false, false, false), InfoKeyAction::ArmReveal);
        assert_eq!(info_key_action(false, false, true, false, false), InfoKeyAction::RestoreExpanded);
        assert_eq!(info_key_action(false, true, true, false, false), InfoKeyAction::RestoreExpanded);
        // FULLY-OFF in compare / immersive: no-op in EVERY combination — the reveal context is dead
        // there, so arming would load a countdown the tick force-expires the same tick (and a
        // stranded `revealed` must not become a back-door restore).
        for (imm, cmp) in [(true, false), (false, true), (true, true)] {
            for (min, revealed) in [(false, false), (false, true), (true, false), (true, true)] {
                assert_eq!(
                    info_key_action(false, min, revealed, imm, cmp),
                    InfoKeyAction::Nothing,
                    "off/imm={imm}/compare={cmp}/min={min}/revealed={revealed}"
                );
            }
        }
    }

    // ── v0.8.97: the launch-preference model ─────────────────────────────────────────────────────
    // RETIRED HERE: `info_seg_round_trips_and_covers_every_transition`, which pinned the v0.8.93
    // two-way mirror (live state → highlighted cell, `info_seg_cell`). That map no longer exists —
    // the seg shows a PREFERENCE, so there is nothing for a live state to round-trip through. Its
    // load-bearing half (every cell writes exactly the state it names, from anywhere) survives, and
    // now covers BOTH panels, in `panels_seg_cells_write_both_panels` below.

    /// The cell↔index mapping (rendered row order [Hidden | Minimised | On], the `Seg`'s `sel`, and
    /// the persisted `panels_default` are all the SAME integer), and each cell's write, applied to
    /// BOTH panels.
    ///
    /// FALSIFIER (L28): give `Minimised` `min: Some((true, false))` (info only — the v0.8.96 shape,
    /// where the seg owned one panel) and the "both panels" assertion fires; swap any two `index()`
    /// arms and the round-trip fires.
    #[test]
    fn panels_seg_cells_write_both_panels() {
        let cells = [PanelsSegCell::Hidden, PanelsSegCell::Minimised, PanelsSegCell::On];
        for c in cells {
            assert_eq!(PanelsSegCell::from_index(c.index()), Some(c));
        }
        assert_eq!(PanelsSegCell::from_index(0), Some(PanelsSegCell::Hidden));
        assert_eq!(PanelsSegCell::from_index(1), Some(PanelsSegCell::Minimised));
        assert_eq!(PanelsSegCell::from_index(2), Some(PanelsSegCell::On));
        assert_eq!(PanelsSegCell::from_index(-1), None, "out of range never writes");
        assert_eq!(PanelsSegCell::from_index(3), None);
        // The owner's re-wording, pinned: "Off" is gone, "Minimised" keeps the house spelling.
        assert_eq!(PanelsSegCell::Hidden.label(), "Hidden");
        assert_eq!(PanelsSegCell::Minimised.label(), "Minimised");
        assert_eq!(PanelsSegCell::On.label(), "On");
        // L17: each cell writes EXACTLY what it names — and one `open` drives both panels, one `min`
        // pair covers both, so no cell can ever move one panel and forget the other.
        assert_eq!(
            PanelsSegCell::On.writes(),
            PanelsWrite { open: true, min: Some((false, false)), view: None }
        );
        assert_eq!(
            PanelsSegCell::Minimised.writes(),
            PanelsWrite { open: true, min: Some((true, true)), view: None }
        );
        // Hidden is the strict-subset write: it forgets neither panel's remembered view.
        assert_eq!(PanelsSegCell::Hidden.writes(), PanelsWrite { open: false, min: None, view: None });
    }

    /// v0.9.24 (ruling 4) / L20: the command title is state-derived and matches the in-app context
    /// menu VERBATIM, and the key hint appears only where ONE press really performs the action.
    ///
    /// v0.8.97 (ruling 5): + the `raw_open` dimension. The OFF arm is plural when both floating
    /// panels are hidden (what the seg's Hidden cell produces) and singular in the LEGACY pair; the
    /// ON arms must be INDIFFERENT to it, because they move only the info panel.
    ///
    /// FALSIFIER (L28): make the ON arms read `raw_open` and the indifference loop fires; drop the
    /// plural branch and the both-hidden row fires; give the legacy state the plural and the
    /// "one panel, one verb" row fires.
    #[test]
    fn info_menu_title_is_state_derived() {
        // The four-argument form of this file's rows: out of full screen (the last argument).
        let info_menu_title = |open: bool, min: bool, raw_open: bool| super::info_menu_title(open, min, raw_open, false);
        let info_menu_hints_key = |open: bool| super::info_menu_hints_key(open, false);
        // In Falcon's full screen a shown panel's row reads "Show info panel" whatever its size (the press leaves
        // full screen and keeps the panel as it is), the hidden rows keep their words, and no state shows the key.
        // FALSIFIER: drop the `full` arm and the two shown rows read "Expand" and "Minimise" again.
        for min in [false, true] {
            assert_eq!(super::info_menu_title(true, min, true, true), "Show info panel");
            assert_eq!(super::info_menu_title(true, min, false, true), "Show info panel");
            assert_eq!(super::info_menu_title(false, min, true, true), "Show info panel");
            assert_eq!(super::info_menu_title(false, min, false, true), "Show panels");
        }
        assert!(!super::info_menu_hints_key(true, true) && !super::info_menu_hints_key(false, true));
        assert_eq!(info_menu_title(false, false, false), "Show panels", "both hidden → plural");
        assert_eq!(info_menu_title(false, true, false), "Show panels", "off wins over a remembered min");
        assert_eq!(
            info_menu_title(false, false, true),
            "Show info panel",
            "LEGACY (develop still visible) → the command really does restore one panel"
        );
        assert_eq!(info_menu_title(false, true, true), "Show info panel");
        assert_eq!(info_menu_title(true, true, true), "Expand info panel");
        assert_eq!(info_menu_title(true, false, true), "Minimise info panel");
        // The ON titles are the INFO panel's own controls — the develop panel's state is none of
        // their business (per-panel independence, the whole point of the v0.8.97 ruling).
        for min in [false, true] {
            assert_eq!(
                info_menu_title(true, min, false),
                info_menu_title(true, min, true),
                "an ON title must not depend on the develop panel"
            );
        }
        // No two states share a title — the row can never lie about what the click will do.
        let titles = [
            info_menu_title(false, false, false),
            info_menu_title(false, false, true),
            info_menu_title(true, true, true),
            info_menu_title(true, false, true),
        ];
        for (i, a) in titles.iter().enumerate() {
            for b in titles.iter().skip(i + 1) {
                assert_ne!(a, b, "each state gets its own verb");
            }
        }
        assert!(info_menu_hints_key(true), "ON: one press does exactly this");
        assert!(!info_menu_hints_key(false), "OFF: the key reveals first — no false equivalence");
    }

    /// Owner Q1's LAUNCH MATRIX: {memory exists × the three cells} × the four remembered pairs.
    /// Memory wins where it exists (and always comes back visible — the memory stores min only);
    /// with no memory the preference decides, identically to clicking that cell.
    ///
    /// FALSIFIER (L28): make `panels_at_open` prefer the seg over the memory (swap the match arms)
    /// and every "memory wins" row fails; make the memory arm carry `open: false` under a Hidden
    /// preference and the "a remembered folder always comes back visible" assertion fails.
    #[test]
    fn panels_at_open_launch_matrix() {
        let pairs = [(false, false), (true, false), (false, true), (true, true)];
        let cells = [PanelsSegCell::Hidden, PanelsSegCell::Minimised, PanelsSegCell::On];
        // ── memory EXISTS: the remembered pair is restored, both panels visible, whatever the seg says.
        // v0.8.138 (X3): …and the remembered VIEW with it, across all three views. The matrix is
        // 4 pairs x 3 views x 3 cells, so no combination of "what you left" and "what the global
        // preference says" can lose the view.
        for pair in pairs {
            for view in [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL] {
                for pref in cells {
                    let w = panels_at_open(Some((pair.0, pair.1, view)), pref);
                    assert!(w.open, "a remembered folder always reopens VISIBLE (pref {pref:?})");
                    assert_eq!(w.min, Some(pair), "…in the remembered views (pref {pref:?})");
                    assert_eq!(
                        w.view,
                        Some(view),
                        "…and in the remembered INFO view (pref {pref:?}, view {view})"
                    );
                }
            }
        }
        // v0.8.138 (X3): NO memory ⇒ `view: None` ⇒ the live view is LEFT ALONE. A fresh folder
        // inherits the view you were already reading in — which is what it did before the view was
        // remembered at all, so nothing about opening an un-arranged folder changed.
        for pref in cells {
            assert_eq!(panels_at_open(None, pref).view, None, "{pref:?} must not touch the view");
        }
        // ── NO memory: the preference decides, and decides exactly what its own cell commits.
        for pref in cells {
            assert_eq!(panels_at_open(None, pref), pref.writes(), "{pref:?}");
        }
        // Spelled out, so a silent change to `writes()` cannot quietly redefine "launch".
        assert_eq!(
            panels_at_open(None, PanelsSegCell::Hidden),
            PanelsWrite { open: false, min: None, view: None },
            "Hidden: both panels closed, neither remembered view touched"
        );
        assert_eq!(
            panels_at_open(None, PanelsSegCell::Minimised),
            PanelsWrite { open: true, min: Some((true, true)), view: None }
        );
        assert_eq!(
            panels_at_open(None, PanelsSegCell::On),
            PanelsWrite { open: true, min: Some((false, false)), view: None }
        );
    }

    /// Ruling 4: recovery from Hidden restores BOTH panels — except from the LEGACY pair, where the
    /// develop panel is already on screen and must not be touched.
    ///
    /// FALSIFIER (L28): return a constant `true` and the legacy row fails (recovery would yank a
    /// visible develop panel back to expanded); return a constant `false` and the hidden row fails
    /// (the develop panel would stay unreachable — the L25 dead end this ruling exists to prevent).
    #[test]
    fn recovery_brings_the_develop_panel_back_only_when_it_is_hidden() {
        assert!(recovery_opens_develop(false), "both hidden → recovery restores both");
        assert!(
            !recovery_opens_develop(true),
            "LEGACY (info hidden, develop visible): recovery restores info only"
        );
    }

    /// v0.8.98 (v0.8.97-audit C9): the same-folder test that gates the folder-open panel restore
    /// must survive a PHOTO-LESS open and a PLAIN LAUNCH — the two sequences where `cur_dir` (the
    /// old test) goes stale while a scan really has landed somewhere else. Drives the type exactly
    /// as apply_scan does: `opens_new_folder` where the gate is read, `record` at the scan tail,
    /// unconditionally.
    ///
    /// FALSIFIER (L28): make `record` conditional on the folder having photos (`if had_photos`) —
    /// i.e. re-create `cur_dir`'s rule — and repro (a) fails on the "back to A" line. Drop the
    /// `had_photos` gate in `at_boot` (seed `init_dir` unconditionally) and the `empty_boot` row
    /// fails — a boot that resolved no panels would claim it had. Return a constant `true` from
    /// `opens_new_folder` and the rescan rows fail (every post-op rescan would yank the panels the
    /// user just moved).
    #[test]
    fn the_same_folder_test_survives_empty_opens_and_a_plain_launch() {
        // ── repro (a): A → a PHOTO-LESS B → back to A.
        let mut g = LastScannedDir::at_boot("C:/A", true); // booted on A, panels resolved for A
        assert!(!g.opens_new_folder("C:/A"), "a rescan of the boot folder is not an open");
        assert!(g.opens_new_folder("C:/B"), "B is a genuine open");
        g.record("C:/B", false); // …and B had NO photos — the tail records it ANYWAY
        assert!(
            g.opens_new_folder("C:/A"),
            "back to A after a photo-less B is a GENUINE open — A's remembered layout (or the \
             launch preference) must be applied. Under `cur_dir` this answered `same folder` and \
             the restore was skipped"
        );
        g.record("C:/A", true);

        // ── repro (b): a plain no-argv LAUNCH, then the first real open. The picker starts in the
        //    remembered last folder, so that folder is exactly what the user opens first.
        let mut p = LastScannedDir::at_boot("", false);
        assert_eq!(p, LastScannedDir::default(), "a plain launch has scanned nothing");
        assert!(
            p.opens_new_folder("C:/Remembered"),
            "the first real open after a plain launch applies the launch preference — under \
             `cur_dir` (seeded with the remembered folder) this answered `same folder` and the \
             preference never applied at all"
        );
        p.record("C:/Remembered", true);

        // …and an argv boot that landed on a folder with NO photos resolved nothing either, so
        // opening that same folder later is still a genuine open.
        let empty_boot = LastScannedDir::at_boot("C:/EmptyArgv", false);
        assert!(empty_boot.opens_new_folder("C:/EmptyArgv"));

        // ── the property the test exists to protect: a SAME-folder rescan still skips.
        let mut r = LastScannedDir::at_boot("C:/A", true);
        for _ in 0..3 {
            assert!(!r.opens_new_folder("C:/A"), "delete / recover / re-sort post-op rescan");
            r.record("C:/A", true);
        }
    }

    /// v0.8.99 (R0c, PRE-EXISTING defect) — the N7 folder-tag guard, third domain off `cur_dir`.
    ///
    /// The two post-op rescan queues (`reload_req`, `sort_reload_req`) tag their request with the
    /// folder the op ran on, and the tick's drain re-scans only if the user is still there. The
    /// drain asked `p == cur_dir`, and `cur_dir` is "the last folder that had PHOTOS" — so on a
    /// PHOTO-LESS detour (delete the last shot in A → A rescans empty and the user opens photo-less
    /// B; or a move op finishes while the user is already in an empty B) the guard answered "still
    /// on A" while B was on screen, and a queued rescan of A yanked the user out of the folder they
    /// were looking at. Composed here exactly as the drain composes it: the memory decides the
    /// gate, the gate decides whether the rescan runs.
    ///
    /// SEMANTICS (v0.8.99 ruling, unchanged from the old code's shape): a guard that fails DROPS the
    /// request. `take()` has already consumed it and there is nothing to hold it in; a rescan of a
    /// folder nobody is displaying is moot, because the disk truth is read again the next time that
    /// folder is genuinely opened. The file op itself already hit disk — only the re-listing is
    /// skipped.
    ///
    /// FALSIFIER (L28): drop the `!self.0.is_empty()` clause from `still_on_screen` and the
    /// plain-launch row fails (a request tagged with the empty string would fire). Make
    /// `still_on_screen` return a constant `true` and both detour rows fail (every stale request
    /// would yank); a constant `false` and the same-folder rows fail (no post-op rescan would ever
    /// run — the delete/move/undo feature would silently stop refreshing the list).
    #[test]
    fn a_queued_post_op_rescan_follows_the_displayed_folder_not_cur_dir() {
        // ── the property the guard exists for: the op's own folder is still on screen → RUN.
        let mut g = LastScannedDir::at_boot("C:/A", true);
        assert!(g.still_on_screen("C:/A"), "a move/delete/undo rescan for the displayed folder runs");

        // ── the detour. `cur_dir` does not move (photo-less B has no photos); the scan memory does.
        g.record("C:/B", false);
        let cur_dir = "C:/A"; // unchanged, by cur_dir's own rule — the stale-guard precondition
        assert!(cur_dir == "C:/A", "cur_dir never left A — that is the whole bug");
        assert!(
            !g.still_on_screen("C:/A"),
            "a rescan queued for A must NOT fire while photo-less B is displayed — under `cur_dir` \
             this answered `still on A` and the drain yanked the user back to A"
        );
        assert!(g.still_on_screen("C:/B"), "…and B, which IS displayed, is answered honestly");

        // ── back to A: the request would have to be re-posted by a new op; a fresh one runs.
        g.record("C:/A", true);
        assert!(g.still_on_screen("C:/A"));

        // ── a plain launch has scanned nothing, so nothing is "still on screen" — including the
        //    empty string the memory itself holds.
        let p = LastScannedDir::at_boot("", false);
        assert!(!p.still_on_screen(""), "the empty memory is not a displayed folder");
        assert!(!p.still_on_screen("C:/Remembered"), "…and neither is next-launch memory");
    }

    /// The one-shot migration: derived once from the old world, then never again.
    ///
    /// FALSIFIER (L28): drop the `panels_default_v1` early return and the idempotency assertion
    /// fires (a later launch would overwrite a preference the user has since changed); read
    /// `info_open` from a file that `migrate_info_panel` has not run on yet and the pre-v0.8.92 row
    /// lands on Hidden instead of Minimised.
    #[test]
    fn panels_default_migrates_once_from_the_old_world() {
        // A v0.8.93→96 file with the DELIBERATE Settings Off → Hidden.
        let mut off: Settings =
            serde_json::from_str(r#"{"info_open": false, "info_open_v2": true}"#).unwrap();
        assert!(!off.panels_default_v1, "absent marker MUST read old-schema (field-level default)");
        assert_eq!(migrate_panels_default(&mut off), Some(PanelsSegCell::Hidden));
        assert_eq!(off.panels_default, 0);
        assert!(off.panels_default_v1);
        assert!(off.panels_migrated_boot, "…and the save nudge is signalled (main.rs persists NOW)");
        // …and it never re-derives, even after the user picks something else.
        off.panels_default = 2;
        off.panels_migrated_boot = false;
        assert_eq!(migrate_panels_default(&mut off), None, "one-shot");
        assert_eq!(off.panels_default, 2, "idempotent — the user's own pick survives");
        assert!(!off.panels_migrated_boot, "…and no second nudge");

        // An ordinary visible-panel file → On.
        let mut on: Settings = serde_json::from_str(r#"{"info_open": true}"#).unwrap();
        assert_eq!(migrate_panels_default(&mut on), Some(PanelsSegCell::On));
        assert_eq!(on.panels_default, 2);

        // A PRE-v0.8.92 pressed-i file, in the real load order: migrate_info_panel first (hidden →
        // open + the transient minimized signal), then this — which must land on Minimised, not On,
        // or the launch rule would expand the very stub the older migration just parked.
        let mut old: Settings = serde_json::from_str(r#"{"info_open": false}"#).unwrap();
        assert!(migrate_info_panel(&mut old), "the v0.8.92 migration converts first");
        assert_eq!(migrate_panels_default(&mut old), Some(PanelsSegCell::Minimised));
        assert_eq!(old.panels_default, 1);

        // A FRESH install is born new-schema (nothing to migrate, nothing logged) and defaults to On.
        let mut fresh = Settings::default();
        assert!(fresh.panels_default_v1);
        assert_eq!(fresh.panels_default, PanelsSegCell::On.index());
        assert!(fresh.raw_open, "the develop panel starts visible");
        assert_eq!(migrate_panels_default(&mut fresh), None);
    }

    /// v0.8.98-close (M1) — the OWNER RULING, 2026-07-26, verbatim: **"for new user default, it
    /// should always be both panels on"** — pinned at the door a new user actually comes through.
    ///
    /// The behaviour was already right; what was missing was anything that would NOTICE if it
    /// stopped being right. This drives the EXACT path a config-less first boot takes inside
    /// `load_settings` — the no-file arm's `Settings::default()`, put through the same
    /// `normalize_loaded_settings` tail — plus the two other doors into a defaulted value (the
    /// corrupt-file reset takes that identical arm; a settings.json that parses without the key
    /// takes the field-level serde default).
    ///
    /// FALSIFIER (L28): change `default_panels_on()` to `PanelsSegCell::Hidden.index()` (or
    /// `Minimised`) and every row below fails, as does the first-open composition in
    /// tipgeom_tests::info_develop's `fresh_install_first_open_puts_both_panels_on`. Remove BOTH the field's
    /// `#[serde(default = "default_panels_on")]` and the container `#[serde(default)]` and the
    /// absent-key row fails to parse at all.
    #[test]
    fn fresh_install_defaults_to_both_panels_on() {
        // ── door 1: NO settings.json — the real first run. This is `load_settings`' own no-file
        //    arm followed by its own tail, not a re-implementation of either.
        let fresh = normalize_loaded_settings(Settings::default());
        assert_eq!(fresh.info_view, INFO_VIEW_SIMPLE);
        assert_eq!(
            fresh.panels_default,
            PanelsSegCell::On.index(),
            "OWNER RULING: a new user's first boot is BOTH PANELS ON"
        );
        assert_eq!(
            PanelsSegCell::from_index(fresh.panels_default),
            Some(PanelsSegCell::On),
            "…and it decodes to the On cell (the seg's rightmost), not merely to the integer 2"
        );
        // The tail must not touch it: a fresh install is born new-schema, so the one-shot
        // derivation cannot overwrite the ruling with a cell inferred from the live flags.
        assert!(fresh.panels_default_v1, "fresh install is already new-schema");
        assert!(!fresh.panels_migrated_boot, "nothing migrated → no save nudge");
        // What the ruling MEANS on screen, not just what integer it is.
        assert_eq!(
            panels_at_open(None, PanelsSegCell::On),
            PanelsWrite { open: true, min: Some((false, false)), view: None },
            "both panels ON = open AND expanded"
        );

        // ── door 2: a settings.json that parses but carries no `panels_default` key.
        let no_key: Settings = serde_json::from_str(r#"{"panels_default_v1": true}"#).unwrap();
        assert_eq!(
            no_key.panels_default,
            PanelsSegCell::On.index(),
            "absent key → the NAMED default, not whatever a struct reshuffle leaves behind"
        );

        // ── and the one source both doors read.
        assert_eq!(default_panels_on(), PanelsSegCell::On.index());
    }

    /// v0.8.98-close (M2) — the SORT-domain sibling of the C9 staleness: the sync reload's
    /// live-vs-disk sort merge asked `cur_dir` ("the last folder that had PHOTOS") whether this was
    /// the same folder, so a photo-less detour made the return trip merge the WRONG folder's live
    /// attrs. Composed here exactly as main.rs composes it: the memory decides the gate, the gate
    /// decides the merge.
    ///
    /// FALSIFIER (L28): swap `sort_attr_at_rescan`'s two arms and both the rescan row and the
    /// different-folder row fail. (The `stale_gate` rows below are a WITNESS, not a falsifier: they
    /// spell out what `cur_dir` answered, but `cur_dir` is not reachable from this pure signature,
    /// so no mutation of the code under test can reproduce it.)
    #[test]
    fn sync_reload_sort_merge_follows_the_scan_memory_not_cur_dir() {
        let disk_a = Some("name.asc"); // what A's falcon_review_data.json says
        let live_a = Some("date.desc"); // …and the sort the user just picked in A

        // ── the property the merge exists for: a genuine SAME-folder rescan (delete / recover /
        //    move post-op, a re-sort, re-opening the folder already open) trusts the LIVE attr —
        //    the pre-swap flush rides the async writer, so the file can lag the pick by a beat.
        let mut scanned = LastScannedDir::at_boot("C:/A", true);
        for _ in 0..3 {
            assert_eq!(
                sort_attr_at_rescan(!scanned.opens_new_folder("C:/A"), live_a, disk_a),
                Some("date.desc".to_string()),
                "delete / recover / re-sort rescan: the live attr wins over a lagging disk copy"
            );
            scanned.record("C:/A", true);
        }

        // ── the detour: a PHOTO-LESS B. `cur_dir` does not move (it only tracks folders WITH
        //    photos); the scan memory does. apply_scan has by now replaced the live attrs with B's.
        let cur_dir = "C:/A"; // unchanged, by cur_dir's own rule — the stale-memory precondition
        scanned.record("C:/B", false);
        let live_b = Some("size.asc"); // the live attrs are B's now

        // Back to A. THE DEFECT, spelled out so it can never be reintroduced silently:
        let stale_gate = cur_dir == "C:/A";
        assert!(stale_gate, "cur_dir never left A — that is the whole bug");
        assert_eq!(
            sort_attr_at_rescan(stale_gate, live_b, disk_a),
            Some("size.asc".to_string()),
            "under `cur_dir` the return to A merges B's live sort attr as if it were A's"
        );

        // …and the fix, same instrument the panel gate uses:
        let honest_gate = !scanned.opens_new_folder("C:/A");
        assert!(!honest_gate, "the scan memory knows B happened in between");
        assert_eq!(
            sort_attr_at_rescan(honest_gate, live_b, disk_a),
            Some("name.asc".to_string()),
            "FIXED: A comes back on A's OWN disk attr, never B's live one"
        );

        // The remaining rows of the decision, so a lazy rewrite can't collapse it.
        assert_eq!(
            sort_attr_at_rescan(false, live_b, None),
            None,
            "a different folder with no disk attr resolves to None — the MRU/Name fallback, NOT \
             the previous folder's live pick"
        );
        assert_eq!(
            sort_attr_at_rescan(true, None, disk_a),
            Some("name.asc".to_string()),
            "same folder, nothing live yet → the disk copy"
        );
        assert_eq!(sort_attr_at_rescan(true, None, None), None);
    }

    /// The LEGACY pair must stay REPRESENTABLE across a save/load round-trip — a user who chose the
    /// old Off keeps the develop panel visible, and the marker persists so the migration is over.
    ///
    /// FALSIFIER (L28): make `build_settings`-style saves force `raw_open = info_open` (a "tidy"
    /// lossy migration) and the legacy assertion below fails.
    #[test]
    fn legacy_info_hidden_develop_visible_round_trips() {
        let mut s = Settings { info_open: false, raw_open: true, ..Settings::default() };
        s.panels_default = PanelsSegCell::Hidden.index();
        s.panels_migrated_boot = true; // even if set, it must not serialize
        let j = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert!(!back.info_open && back.raw_open, "the legacy pair survives a round-trip");
        assert!(back.panels_default_v1, "…and the file is new-schema, so nothing re-derives");
        assert_eq!(back.panels_default, 0);
        assert!(!j.contains("panels_migrated_boot"), "the transient signal is serde(skip)");
        assert!(!back.panels_migrated_boot);
    }
}

#[cfg(test)]
mod esc_route_tests {
    use super::{esc_route, EscRoute};

    /// FALSIFIER (L28, differential): move the `float_panels > 0` arm BELOW `capturing` or below
    /// `immersive` and rows 2 and 3 redden — they are the two states the ruling's word "before"
    /// is actually about, and both are constructed here with the lower arm ALSO true, so an
    /// ordering mistake cannot hide behind a state where only one arm applies.
    ///
    /// v1.0.0-rc (queue item 31, h1): every row gains the FIFTH input, `preview_shown`, and it is
    /// FALSE in all of them — which is what keeps this row about the ruling it was written for.
    /// The narrowing itself is the sibling row `esc_hides_a_shown_preview_before_the_exif_card`.
    #[test]
    fn a_floating_panel_takes_the_escape_before_anything_else_it_can_reach() {
        // 1. Nothing open at all → the ordinary tail.
        assert_eq!(esc_route(false, 0, false, false, false), EscRoute::Cascade);
        // 2. A panel open AND a key capture armed: the panel wins.
        assert_eq!(esc_route(false, 1, true, false, false), EscRoute::FloatExif);
        // 3. A panel open AND immersive: the panel wins (and immersive closes NO panels — that is
        //    the close-trigger matrix's own row, tested in float_exif_tests).
        assert_eq!(esc_route(false, 2, false, true, false), EscRoute::FloatExif);
        // 4. …but a MODAL is up, so the panels are UNMOUNTED (v0.8.160, R1) and Esc belongs to the
        //    sheet: the chain falls through, and the capture funnel (inside that sheet) is reachable.
        assert_eq!(esc_route(true, 3, true, false, false), EscRoute::CancelCapture);
        assert_eq!(esc_route(true, 3, false, false, false), EscRoute::Cascade);
        // 5. The pre-existing order between the two older arms is unchanged.
        assert_eq!(esc_route(false, 0, true, true, false), EscRoute::CancelCapture);
        assert_eq!(esc_route(false, 0, false, true, false), EscRoute::ExitImmersive);
    }

    /// v1.0.0-rc (queue item 31, sheet 2.5h (h1)) — **THE FIFTH RUNG, AND THE ONE RULING IT
    /// NARROWS.** A shown hover preview takes the Esc before the floating EXIF panel does: it
    /// appeared last, it is under the pointer, and the ladder's own principle is the reverse of
    /// mount order. Differential, like its sibling: every row that asserts the preview WINS is
    /// constructed with a floating panel ALSO open, so a rank mistake cannot hide.
    ///
    /// FALSIFIER (L28): move the `preview_shown` arm BELOW the `float_panels` arm and rows 2 and 3
    /// redden with `left: FloatExif right: HidePreview`; drop its `!modal_open` guard and row 4
    /// reddens by stealing the sheet's Esc.
    #[test]
    fn esc_hides_a_shown_preview_before_the_exif_card() {
        // 1. A preview alone → hide it.
        assert_eq!(esc_route(false, 0, false, false, true), EscRoute::HidePreview);
        // 2. A preview AND a floating EXIF panel: the preview wins — the narrowing, stated.
        assert_eq!(esc_route(false, 1, false, false, true), EscRoute::HidePreview);
        // 3. …and it still wins with a capture armed and immersive on beneath it.
        assert_eq!(esc_route(false, 2, true, true, true), EscRoute::HidePreview);
        // 4. A MODAL is up: the card is unmounted with the panels, so the sheet keeps its Esc.
        assert_eq!(esc_route(true, 0, true, false, true), EscRoute::CancelCapture);
        assert_eq!(esc_route(true, 0, false, false, true), EscRoute::Cascade);
        // 5. No preview → the pre-existing ladder, unchanged, rung for rung.
        assert_eq!(esc_route(false, 1, false, false, false), EscRoute::FloatExif);
        assert_eq!(esc_route(false, 0, true, false, false), EscRoute::CancelCapture);
        assert_eq!(esc_route(false, 0, false, true, false), EscRoute::ExitImmersive);
        assert_eq!(esc_route(false, 0, false, false, false), EscRoute::Cascade);
    }
}

#[cfg(test)]
mod float_exif_tests {
    use super::*;

    fn shot_named(id: usize, file: &str) -> Shot {
        Shot {
            id,
            name: file.to_string(),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(std::path::PathBuf::from(file)),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    /// FALSIFIER (L28): delete the `Some((dx, dy))` arm's `FLOAT_EXIF_CASCADE * n` term and the
    /// second assert reddens — four panels would open at one point, three of them fully occluded.
    /// Delete the `+ 14.0` offsets and the first reddens: the pointer would land on the panel it
    /// just summoned, so the same click that opened it would also start dragging it.
    #[test]
    fn a_spawn_avoids_the_pointer_then_cascades_off_the_last_drop() {
        let win = (1600.0, 900.0);
        assert_eq!(
            float_exif_spawn((400.0, 300.0), None, 0, win, 52.0),
            (414.0, 314.0),
            "first panel of the session: near the click, clear of the pointer"
        );
        assert_eq!(
            float_exif_spawn((400.0, 300.0), Some((700.0, 200.0)), 2, win, 52.0),
            (756.0, 256.0),
            "after a drag: the last dropped position, stepped once per already-open panel"
        );
        // …and it can never be stored off-window, whatever the click or the latch said.
        let (x, y) = float_exif_spawn((1590.0, 890.0), None, 0, win, 52.0);
        assert!(x <= win.0 - FLOAT_EXIF_W - FLOAT_EXIF_MARGIN, "clamped inside the right edge: {x}");
        assert!(y >= 52.0 && y <= win.1 - FLOAT_EXIF_H - FLOAT_EXIF_MARGIN, "clamped inside top/bottom: {y}");
        // A window narrower than the panel degrades to the margin rather than to a negative x.
        let (nx, _) = float_exif_spawn((10.0, 10.0), None, 0, (200.0, 400.0), 52.0);
        assert_eq!(nx, FLOAT_EXIF_MARGIN, "a window narrower than the panel parks it at the margin");
    }

    /// FALSIFIER (L28, differential): make the pinned arm re-point at `current` like the unpinned
    /// one and the first two asserts swap answers — a pinned panel would follow the browse instead
    /// of holding its photograph, and a deleted photograph's panel would live on showing another
    /// shot's metadata. Key the pinned arm on the INDEX instead of the basenames and the third
    /// assert reddens: after a delete above it, index 2 is a different photograph.
    #[test]
    fn a_pinned_panel_follows_its_photograph_and_closes_when_it_leaves() {
        let mk = |file: &str, idx: usize, pinned: bool| FloatExifEntry {
            key: shot_basenames(&shot_named(idx, file)),
            folder: crate::identity::FolderIx::of(""),
            idx,
            pinned,
            x: 10.0,
            y: 10.0,
        };
        // C is pinned at index 2; a second panel is unpinned and follows the current shot.
        let mut v = vec![mk("C.jpg", 2, true), mk("A.jpg", 0, false)];
        // A is deleted → every later photograph shifts down one slot.
        let after = [shot_named(0, "B.jpg"), shot_named(1, "C.jpg"), shot_named(2, "D.jpg")];
        let closed = float_exif_reresolve(&mut v, &after, 1);
        assert_eq!(closed, 0, "nothing PINNED was deleted, so nothing closes");
        assert_eq!(v[0].idx, 1, "the pinned panel followed C.jpg to its new slot");
        assert!(v[0].pinned && v[0].key == vec!["C.jpg".to_string()], "…still pinned, still to C");
        assert_eq!(v[1].idx, 1, "the unpinned panel re-points at the current shot");
        assert!(!v[1].pinned && v[1].key == vec!["C.jpg".to_string()], "…and re-keys to what it now shows");
        // Now C ITSELF is deleted. The pinned panel closes; the unpinned one just follows on.
        let gone = [shot_named(0, "B.jpg"), shot_named(1, "D.jpg")];
        let closed2 = float_exif_reresolve(&mut v, &gone, 0);
        assert_eq!(closed2, 1, "the pinned panel's photograph left the folder → its panel closes");
        assert_eq!(v.len(), 1, "…and only that one");
        assert!(!v[0].pinned, "the survivor is the unpinned panel");
        assert_eq!(v[0].idx, 0, "which is now showing B.jpg, the current shot");
        // v0.8.160 (Y11): a dead assert lived here — `before.len() == 4` on a four-element array
        // literal declared six lines up, under a comment about "one photograph in two panels" that
        // it did not test. Vacuous by construction (L28's own class), so it is gone rather than
        // rewritten: the four asserts above already cover the fixture it was pretending to guard.
    }
}

