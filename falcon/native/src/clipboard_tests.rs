    use super::*;

    /// The title bar shows a shortened file name, but its real copy handler writes the entire photo path.
    #[test]
    fn title_row_copies_the_full_path_of_a_shortened_file_name() {
        use slint::Model;

        let app = crate::test_rig::boot_title_row(1536.0, 800.0);
        app.set_glass_on(true);
        app.set_stage_under_on(true);
        app.set_title_bar_way(1);
        let dir = Path::new("generated").join("trips");
        let name = format!("{}.jpg", "Landscape_".repeat(8));
        let path = dir.join(&name);
        let photo = Shot { jpg: Some(path.clone()), has_raw: false, ..crate::tests::shot(0, &name) };
        let list = identity::LiveList::new(Arc::new(vec![photo]), Arc::new(identity::ShotIndex::first(1)));
        wire_copy_path(&app, Arc::new(Mutex::new(list)), Rc::default(), Rc::new(operation_notices::State::new()));
        let (full, mid, folder) = crate::support::hud_path_tiers(&dir, &name);
        app.set_path_text(full.into());
        app.set_path_mid(mid.into());
        app.set_path_dir(folder.into());
        crate::title_row::set_crumbs(&app, &crate::title_row::crumbs(&dir, Some(&name)));
        assert!(app.get_tb_row().iter().last().unwrap().text.ends_with("….jpg"));
        app.invoke_copy_path();
        assert_eq!(COPIED_TEXT.take(), path.display().to_string());
    }

    // ── sanitize_copy_prefs — the §33 copy-priority integrity guard ──

    #[test]
    fn sanitize_fills_all_three_modes_from_empty() {
        let out = sanitize_copy_prefs(vec![]);
        assert_eq!(out.len(), 3);
        // canonical append order = RAW+JPG, JPG, RAW
        assert_eq!(out.iter().map(|p| p.mode).collect::<Vec<_>>(), vec![2, 0, 1]);
        assert!(out.iter().all(|p| p.enabled));
    }

    #[test]
    fn sanitize_dedupes_keeping_first_and_preserves_ranking_and_flags() {
        // Hand-edited: duplicate mode 2, a disabled mode 1 ranked first, missing mode 0.
        let out = sanitize_copy_prefs(vec![
            CopyPref { mode: 1, enabled: false },
            CopyPref { mode: 2, enabled: true },
            CopyPref { mode: 2, enabled: false }, // dup → dropped
        ]);
        assert_eq!(out.len(), 3, "exactly the three modes, once each");
        assert_eq!(out.iter().map(|p| p.mode).collect::<Vec<_>>(), vec![1, 2, 0], "first-seen ranking preserved, missing appended");
        assert!(!out[0].enabled, "the user's disabled flag survives");
        assert!(out[1].enabled);
        // every mode present exactly once
        let mut modes = out.iter().map(|p| p.mode).collect::<Vec<_>>();
        modes.sort();
        assert_eq!(modes, vec![0, 1, 2]);
    }

    #[test]
    fn sanitize_drops_out_of_range_modes() {
        // A garbage mode from a corrupt file must not create a 4th row or a hole.
        let out = sanitize_copy_prefs(vec![CopyPref { mode: 9, enabled: true }]);
        assert_eq!(out.len(), 3);
        let mut modes = out.iter().map(|p| p.mode).collect::<Vec<_>>();
        modes.sort();
        assert_eq!(modes, vec![0, 1, 2]);
    }

    /// v0.8.194 (§1F1, OWNER ORDER 08-18) — **THE §33 ROWS DESCRIBE THE SLOT, NOT ONE FORMAT.**
    /// The owner's screenshots had this list saying "JPG only" beside a context menu that said
    /// "Copy PNG" about the same photographs. Mode 0 is `Shot::jpg`, the FINISHED-image slot
    /// (JPG/PNG/TIFF/HEIC/WEBP/JXL), so the row now names the slot while the menu keeps naming the
    /// file. "RAW only" is unchanged — it was already exact.
    ///
    /// FALSIFIER (L28): restore either old literal and its row reddens; make the unknown-mode arm
    /// fall to the RAW label instead of the finished one and the last row reddens (the fallback is
    /// the same arm mode 0 takes, which is what makes a corrupt settings file readable).
    #[test]
    fn default_copy_prefs_are_canonical_and_labelled() {
        let d = default_copy_prefs();
        assert_eq!(d.iter().map(|p| p.mode).collect::<Vec<_>>(), vec![2, 0, 1]);
        assert!(d.iter().all(|p| p.enabled));
        assert_eq!(copy_pref_label(2), "RAW + image");
        assert_eq!(copy_pref_label(1), "RAW only");
        assert_eq!(copy_pref_label(0), "Image only (non-RAW)");
        assert_eq!(
            copy_pref_label(7),
            "Image only (non-RAW)",
            "unknown mode falls back to the finished-image label"
        );
    }

