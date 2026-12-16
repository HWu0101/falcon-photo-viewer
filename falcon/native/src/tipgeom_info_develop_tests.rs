// The tipgeom rig's rows for one surface. The info (EXIF) panel and the develop (raw) panel: states, corner stubs and
// reveal, panel memory, colour chip, the cull row. A child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures
// and the helpers more than one surface shares. The one import is `use super::*;`: an explicit `use
// crate::test_rig::...` would swap the parent's `click`, `frame` and `wheel` for test_rig's different functions of the
// same names.
use super::*;

/// Fix round 2 (11 November 2026, `CS-13`): **THE WHITE-BALANCE REQUEST SAYS WHETHER THE VIEW READS
/// THE RAW**, and a skip is never cached. In Preview a pair's request says "not viewed" (so the worker
/// leaves an online-only RAW alone) and is sent once; a RAW-only photo's says "viewed". A `CloudOnly`
/// answer caches nothing and keeps the latch, so Preview does not ask again; turning RAW mode on
/// re-arms it and the new request says "viewed". A real reading is cached as before.
///
/// FALSIFIER (L28): send `true` (or no flag) for the pair and the first assert reddens; cache the
/// skip in `drain_wb` and the cache assert reddens; drop `rearm_wb_for_raw_mode` and RAW mode never
/// asks again.
#[test]
fn the_white_balance_request_says_whether_the_view_reads_the_raw() {
    use std::path::PathBuf;
    let app = boot();
    app.set_info_open(true);
    app.set_info_min(false);
    let rig = ExifPanelRig::new(&app);
    let pair = crate::Shot { id: 0, name: "P".into(), has_raw: true, has_jpg: true, raw: Some(PathBuf::from("P.CR3")),
        jpg: Some(PathBuf::from("P.JPG")), kind: falcon_decode::SrcKind::Jpeg, cloud_placeholder: true, sniffed: None };
    let alone = crate::Shot { id: 1, name: "A".into(), has_jpg: false, jpg: None, raw: Some(PathBuf::from("A.CR3")), ..pair.clone() };
    let shots = [pair, alone];
    let settle = |c: usize| {
        rig.exif_built.set(None);
        crate::photo_details::step_settle_exif(
            &app, c, rig.now, true, 1, &shots, &rig.last_motion, &rig.last_mounted, &rig.exif_built,
            &rig.cs_built, &rig.exif_cache, &rig.exif_requested, &rig.exif_retry, &rig.exif_tx,
            &rig.roi_src, &rig.dims_requested, &rig.dims_tx, &rig.wb_cache, &rig.wb_requested,
            &rig.wb_tx, &rig.exif_model, &rig.output_gamut, &rig.shot_gamut, &rig.rot,
            &rig.file_gamuts,
        );
    };
    app.set_raw_mode(false);
    settle(0);
    assert_eq!(rig._wb_rx.try_recv().ok(), Some((0, 1, PathBuf::from("P.CR3"), false)), "Preview: the pair's RAW is not viewed");
    settle(0);
    assert!(rig._wb_rx.try_recv().is_err(), "asked once per photo");
    settle(1);
    assert_eq!(rig._wb_rx.try_recv().ok(), Some((1, 1, PathBuf::from("A.CR3"), true)), "a RAW-only photo's RAW is what the view reads");

    // The worker's answers: a skip caches nothing, a reading is cached.
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send((0, 1, crate::support::WbAnswer::CloudOnly)).unwrap();
    tx.send((1, 1, crate::support::WbAnswer::Kelvin(Some(5200)))).unwrap();
    let cur = std::cell::RefCell::new(0usize);
    crate::photo_details::drain_wb(&rx, 1, &rig.wb_cache, &cur, &rig.exif_built);
    assert!(!rig.wb_cache.borrow().contains_key(&0), "the skip is not cached");
    assert_eq!(rig.wb_cache.borrow().get(&1), Some(&Some(5200)), "a reading is");
    settle(0);
    assert!(rig._wb_rx.try_recv().is_err(), "Preview never asks again for the skipped RAW");

    // RAW mode on: the skipped photo is asked for again, now as viewed; the cached one is not.
    crate::photo_details::rearm_wb_for_raw_mode(&rig.wb_requested, &rig.wb_cache);
    app.set_raw_mode(true);
    settle(0);
    assert_eq!(rig._wb_rx.try_recv().ok(), Some((0, 1, PathBuf::from("P.CR3"), true)), "RAW mode: asked again, as viewed");
    settle(1);
    assert!(rig._wb_rx.try_recv().is_err(), "a cached reading is not asked for again");
}

/// Language packs (round 2, PLAN §4, batch 5): EXIF rows are found and filtered by the English KEY
/// falcon-decode gives each row, and only the label Slint draws is translated. Under the
/// pseudo-language the folded grid still picks the model, ISO and the white-balance mode (whose
/// "Auto" is the camera's value and stays as it is), the expanded list still drops "Model" and still
/// puts "Color temp" right after "White balance", and every drawn label is translated while every
/// value is not. A label the table does not know is drawn as it is. English is unchanged.
///
/// FALSIFIERS: find a row by its drawn label (`k == i18n::tr("ISO")` in the folded grid, or
/// `key == i18n::tr("White balance")` for the insertion) and the ISO cell empties / "Color temp"
/// moves to the end; publish the key in `support::exif_row_shown` instead of `exif_label_shown`'s
/// label and the drawn labels stay English.
#[cfg(falcon_pseudo_language)]
#[test]
fn the_exif_rows_are_found_by_their_english_keys_and_only_the_drawn_labels_are_translated() {
    let app = boot();
    app.set_info_open(true);
    app.set_info_min(false);
    let rig = ExifPanelRig::new(&app);
    rig.exif_cache.borrow_mut().insert(
        0,
        exif_pairs(&[
            ("Camera", "NIKON Z 8"),
            ("Model", "Z 8"),
            ("ISO", "400"),
            ("White balance", "Auto"),
            ("Flash", "Fired"),
            ("Color space", "sRGB"),
            ("Lens serial", "1234567"), // not a label falcon-decode writes today: drawn as it is
        ]),
    );
    rig.wb_cache.borrow_mut().insert(0, Some(5650));

    crate::i18n::use_pseudo_language();
    rig.settle(&app, 0);
    let brief = app.get_exif_brief();
    assert_eq!(brief.camera.as_str(), "Z 8", "the folded camera cell still finds Model by its key");
    assert_eq!(brief.iso.as_str(), "⟦ISO 400⟧", "…and ISO; the words Falcon adds around the value are a message");
    assert_eq!(brief.wb.as_str(), "⟦AWB 5650K⟧", "…and the white-balance mode, whose \"Auto\" is matched as the camera's value");
    assert_eq!(brief.colorspace.as_str(), "sRGB", "values are the camera's and stay as they are");
    assert_eq!(
        rig.rows(),
        exif_pairs(&[
            ("⟦Camera⟧", "NIKON Z 8"),
            ("⟦ISO⟧", "400"),
            ("⟦White balance⟧", "Auto"),
            ("⟦Color temp⟧", "⟦5650 K⟧"),
            ("⟦Flash⟧", "Fired"),
            ("⟦Color space⟧", "sRGB"),
            ("Lens serial", "1234567"),
        ]),
        "Model is still filtered out, Color temp still follows White balance, and only the drawn labels are translated"
    );

    crate::i18n::use_english();
    rig.settle(&app, 0);
    let brief = app.get_exif_brief();
    assert_eq!((brief.iso.as_str(), brief.wb.as_str()), ("ISO 400", "AWB 5650K"), "English is unchanged");
    assert_eq!(
        rig.rows(),
        exif_pairs(&[
            ("Camera", "NIKON Z 8"),
            ("ISO", "400"),
            ("White balance", "Auto"),
            ("Color temp", "5650 K"),
            ("Flash", "Fired"),
            ("Color space", "sRGB"),
            ("Lens serial", "1234567"),
        ]),
        "English rows are unchanged"
    );
}

/// Language packs (round 2, PLAN §5, batch 5): the info panel's STANDARD grid floors six short cells
/// at 54 px (shutter, exposure bias) and 64 px (ISO, focal length, aperture, colour space) so the
/// camera, lens and date cells elide first. Five of them draw the camera's values exactly as
/// falcon-decode formats them; values are not translated, so nothing in those cells can grow, and
/// they keep their floors with Widen controls to fit text on or off. The ISO cell draws Falcon's own
/// words ("ISO {iso}"): with the toggle on it is never narrower than its translated text and never
/// below 64 px, and its grid column widens with it; off, exactly 64 px in any language. English at
/// an everyday ISO never moves. A long camera name squeezes the grid so every floored column sits
/// on its floor.
///
/// FALSIFIERS: ignore the toggle at the ISO cell (`min-width: 64px`) and the translated "on" step
/// fails; give the shutter cell the same toggle rule and English moves when the toggle is turned on.
#[test]
fn the_iso_cell_widens_to_its_translated_words_only_when_asked_and_the_value_cells_keep_their_floors() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot();
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_info_view(crate::support::INFO_VIEW_STANDARD);
    let rig = ExifPanelRig::new(&app);
    let shot = |iso: &str| {
        exif_pairs(&[
            ("Model", "A camera whose model name is far too long for the panel to hold"),
            ("Lens", "50mm f/1.8"),
            ("Focal length", "50 mm"),
            ("Aperture", "f/2.8"),
            ("Shutter", "1/1000.4324342 s"), // drawn "1/1000.4 s": wider than its 54 px floor
            ("ISO", iso),
            ("Exposure bias", "-0.33 EV"),
            ("White balance", "Manual"),
            ("Color space", "Adobe RGB"),
            ("Date", "2026-10-04 12:00:00"),
        ])
    };
    rig.exif_cache.borrow_mut().insert(0, shot("6400"));
    rig.exif_cache.borrow_mut().insert(1, shot("102400"));
    let metrics = BriefCellMetrics::new().expect("isolated production BriefCell metrics");
    let text_w = |s: &str| {
        metrics.set_sample(s.into());
        metrics.get_text_width()
    };
    // Every grid cell as (drawn text, width), read off the panel itself.
    let cells = || -> Vec<(String, f32)> {
        hover(&app, 700.0, 400.0); // layout pass, pointer off the panel
        E::find_by_element_type_name(&app, "BriefCell")
            .filter(|e| e.size().width > 0.0)
            .map(|e| (e.accessible_label().unwrap_or_default().to_string(), e.size().width))
            .collect()
    };
    let width = |cells: &[(String, f32)], text: &str| {
        cells.iter().find(|(t, _)| t == text).map(|c| c.1).unwrap_or_else(|| panic!("a cell draws {text:?}: {cells:?}"))
    };
    let (iso_en, shutter, ev) = ("ISO 6400", "1/1000.4 s", "-0.33 EV");
    let col5 = ["50 mm", "f/2.8", "Adobe RGB"];

    rig.settle(&app, 0);
    assert_eq!(app.get_exif_brief().iso.as_str(), iso_en);
    assert_eq!(app.get_exif_brief().shutter.as_str(), shutter);
    let en_off = cells();
    // Premises: the grid is squeezed onto its floors; the English ISO words fit 64 px, so English
    // cannot move; the shutter value is wider than its 54 px floor, so a shutter cell that followed
    // the toggle would move English.
    assert_eq!(width(&en_off, iso_en), 64.0, "premise: squeezed, the ISO column sits on its 64 px floor");
    assert_eq!(width(&en_off, shutter), 54.0, "premise: …and the shutter column on its 54 px floor");
    assert!(text_w(iso_en) <= 64.0, "premise: the English ISO words fit 64 px ({})", text_w(iso_en));
    assert!(text_w(shutter) > 54.0, "premise: the shutter value is wider than 54 px ({})", text_w(shutter));
    app.global::<ui::Theme>().set_fit_text(true);
    assert_eq!(cells(), en_off, "English, toggle on: no cell moves");
    app.global::<ui::Theme>().set_fit_text(false);

    crate::i18n::use_test_pack("xx-LONG", "one_other", r#"{"ISO {iso}": "Sensitivity (ISO) {iso}"}"#);
    rig.settle(&app, 1);
    crate::i18n::use_english();
    let iso_tr = "Sensitivity (ISO) 102400";
    assert_eq!(app.get_exif_brief().iso.as_str(), iso_tr, "the ISO cell's words are a message");
    let need = text_w(iso_tr);
    assert!(need > 64.0, "premise: the translation is wider than 64 px ({need})");
    let tr_off = cells();
    assert_eq!(width(&tr_off, iso_tr), 64.0, "translated, toggle off: exactly 64 px");
    for v in [shutter, ev].iter().chain(col5.iter()) {
        assert_eq!(width(&tr_off, v), width(&en_off, v), "the value cell {v:?} draws the camera's value as in English");
    }
    app.global::<ui::Theme>().set_fit_text(true);
    let tr_on = cells();
    let iso_w = width(&tr_on, iso_tr);
    assert!(iso_w >= need - 0.01, "toggle on: the ISO cell holds its translated words ({iso_w} vs {need})");
    for v in col5 {
        assert_eq!(width(&tr_on, v), iso_w, "…and its grid column ({v:?}) widens with it");
    }
    for v in [shutter, ev] {
        assert_eq!(width(&tr_on, v), 54.0, "the value cell {v:?} keeps its 54 px floor");
    }
    app.global::<ui::Theme>().set_fit_text(false);
    assert_eq!(width(&cells(), iso_tr), 64.0, "toggle off again: exactly 64 px");

    // The same rule in English: an ISO whose own words outgrow 64 px (Windows' Inter draws
    // "ISO 102400" at 65 px) shows them whole with the toggle on, and keeps 64 px off.
    rig.settle(&app, 1);
    let iso_max = "ISO 102400";
    assert_eq!(width(&cells(), iso_max), 64.0, "English, toggle off: exactly 64 px");
    app.global::<ui::Theme>().set_fit_text(true);
    assert_eq!(width(&cells(), iso_max), text_w(iso_max).max(64.0), "English, toggle on: max(64 px, its words)");
    app.global::<ui::Theme>().set_fit_text(false);
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.92 (L25): the info panel's three-state model — the FULLY-OFF corner
// reveal (the M8 grammar in normal view) and the minimized "i" stub, measured
// on the real MainWindow. The stage's window offset is the v0.7.2 contract
// (44px title bar, stage at window x=0 with the grid dock closed); the FIRST
// corner-hover assert validates that mapping before anything else leans on it.
// ─────────────────────────────────────────────────────────────────────────────

/// Window coords of the stage's bottom-right corner-zone interior + the stub centre.
/// Stub geometry: 40×40 at 18px insets from the stage's bottom-right (the develop
/// panel's minimized grammar — the magnifier stub mirrors it bottom-left).
fn stage_br(app: &ui::MainWindow) -> ((f32, f32), (f32, f32)) {
    let (sw, sh) = (app.get_stage_w(), app.get_stage_h());
    assert!(sw > 400.0 && sh > 300.0, "stage measured ({sw}×{sh}) — layout ran");
    ((sw - 10.0, 44.0 + sh - 10.0), (sw - 18.0 - 20.0, 44.0 + sh - 18.0 - 20.0))
}

/// Fully-off (Settings) → hovering the bottom-right corner reveals the "i" stub;
/// clicking it restores the panel OPEN + EXPANDED. End-to-end: zone flag → tick
/// linger → mounted stub → click.
///
/// v0.8.97: the stub's click delegates to the shared `restore-panels` body, registered here exactly
/// as main.rs registers it — and with BOTH panels hidden (the only state the Hidden cell produces),
/// so this end-to-end path proves the develop panel comes back with the info one. The whole-model
/// coverage of the other recovery routes lives in `recovery_from_hidden_restores_both_panels`.
#[test]
fn info_fully_off_corner_reveal_restores_expanded() {
    let app = boot();
    let pms = panel_seen(); // v0.8.98: the recorder's last-seen pair, exactly as main.rs passes it
    let awz = app.as_weak();
    app.on_restore_panels(move || {
        if let Some(a) = awz.upgrade() {
            crate::photo_details::apply_panels_restore(&a, &pms);
        }
    });
    app.set_info_open(false); // the deliberate Settings Hidden…
    app.set_info_min(false);
    app.set_raw_open(false); // …which takes the develop panel with it
    app.set_raw_min(true); // (left minimised, so "restored EXPANDED" is a real claim)
    hover(&app, 600.0, 300.0); // layout pass, pointer mid-stage
    let ((zx, zy), (bx, by)) = stage_br(&app);
    assert!(!app.get_chip_corner_hot(), "mid-stage: the BR zone is not armed");
    hover(&app, zx, zy);
    assert!(
        app.get_chip_corner_hot(),
        "the BR corner zone arms off the stage pointer (validates the 44px stage mapping)"
    );
    // One tick arms the reveal in the fully-off NORMAL-view context…
    let (chip, raw, info) = (
        std::cell::Cell::new(0i32),
        std::cell::Cell::new(0i32),
        std::cell::Cell::new(0i32),
    );
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(app.get_info_revealed(), "fully-off + corner hover ⇒ the i-stub reveals");
    assert!(!app.get_chip_revealed(), "…and the IMMERSIVE cull chip stays down (not immersive)");
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    // …hovering the revealed stub itself holds the linger (the keep-alive latch)…
    hover(&app, bx, by);
    assert!(app.get_info_stub_hot(), "hovering the revealed stub feeds the keep-alive");
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(app.get_info_revealed(), "stub hover holds the reveal open");
    // …and clicking it restores the panel: OPEN (the persisted setting) + EXPANDED.
    click(&app, bx, by, i_slint_core::items::PointerEventButton::Left);
    assert!(app.get_info_open(), "reveal-click turns the info panel back ON");
    assert!(!app.get_info_min(), "…EXPANDED, not minimized");
    assert!(
        app.get_raw_open() && !app.get_raw_min(),
        "…and brings the develop panel back with it, expanded (v0.8.97 ruling 4)"
    );
    assert!(!app.get_info_stub_hot(), "L22: the mid-hover unmount cleared the keep-alive latch");
}

/// The minimized "i" stub (panel ON): clicking expands — and by construction the
/// click path writes only info-min, never info-open.
#[test]
fn info_minimized_stub_click_expands_only() {
    let app = boot();
    app.set_info_open(true);
    app.set_info_min(true);
    hover(&app, 600.0, 300.0); // layout pass
    let (_, (bx, by)) = stage_br(&app);
    click(&app, bx, by, i_slint_core::items::PointerEventButton::Left);
    assert!(!app.get_info_min(), "stub click expands the panel");
    assert!(app.get_info_open(), "info-open untouched (it was on — stays on)");
    // The minimized stub never feeds the fully-off keep-alive (it is gated on !info-open).
    hover(&app, bx, by);
    assert!(!app.get_info_stub_hot(), "the keep-alive latch is reveal-only");
}

/// The reveal's lifecycle honesty: it decays after the linger once the pointer
/// leaves, and the immersive edge kills it the same tick (context forced to 0 —
/// the M8 stranded-value rule), with no stranded keep-alive re-arming it later.
#[test]
fn info_reveal_decays_and_dies_on_the_immersive_edge() {
    let app = boot();
    app.set_info_open(false);
    hover(&app, 600.0, 300.0);
    let ((zx, zy), _) = stage_br(&app);
    let (chip, raw, info) = (
        std::cell::Cell::new(0i32),
        std::cell::Cell::new(0i32),
        std::cell::Cell::new(0i32),
    );
    // Arm, leave, decay: default linger 3 s ≈ 180 frames — after 181 idle ticks it is gone.
    hover(&app, zx, zy);
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(app.get_info_revealed());
    hover(&app, 600.0, 300.0); // leave the corner (stub not hovered either)
    for _ in 0..181 {
        crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    }
    assert!(!app.get_info_revealed(), "the linger decays to hidden after the corner is left");
    // Arm again, then enter immersive: the context flips false → forced to 0 in ONE tick.
    hover(&app, zx, zy);
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(app.get_info_revealed());
    app.set_immersive(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(!app.get_info_revealed(), "the immersive edge kills the normal-view reveal");
    assert!(!app.get_info_stub_hot(), "the immersive reset set clears the keep-alive latch");
    app.set_immersive(false);
}

/// v0.8.96 (T3): the fully-off "i"-stub reveal MEASURED — the exact appear → linger → fade timeline
/// the Settings caption and the tester doc promise in words, pinned in frames.
///
/// NORMAL view, panel fully off via Settings, the shipped 3 s linger, the ~16 ms (≈60 f/s) tick:
///   • `apply_info_key` shows the stub in the SAME frame as the press (no one-frame lag) and arms
///     `info_left` = `reveal_linger_frames(3)` = 180 frames.
///   • Pointer parked AWAY from the bottom-right zone: the stub is STILL up after 179 idle ticks and
///     DOWN on the 180th — ≈3.0 s. The visible dissolve is the .slint side (`info-reveal` →
///     `info-reveal-eff`, Theme.anim-med = 200 ms, the mount held open by `> 0.001`), so the surface
///     is fully gone ≈3.2 s after the press.
///   • Pointer parked INSIDE the zone: `reveal_linger_step`'s hot arm reloads the FULL 180 every
///     frame, so the stub holds for as long as the pointer stays there — hover-hold, BY DESIGN, and
///     the reason a reveal can look like it "never fades" if the mouse is resting in that corner.
///
/// FALSIFIER (L28): make `reveal_linger_step`'s idle arm return `left` instead of `left - 1` and the
/// 180th-frame assertion fails; make its hot arm return `left - 1` (dropping the keep-alive) and the
/// hover-hold half fails 180 ticks in; change `reveal_linger_frames`' 60 and the 179/180 pair fails.
#[test]
fn info_stub_reveal_timeline_expires_at_the_linger_and_hover_holds_it() {
    let app = boot();
    app.set_info_open(false); // the deliberate Settings fully-off — the reveal's live context
    app.set_info_min(false);
    hover(&app, 600.0, 300.0); // layout pass; pointer mid-stage = OUTSIDE the corner zone
    let ((zx, zy), _) = stage_br(&app);
    let (chip, raw, info) = (
        std::cell::Cell::new(0i32),
        std::cell::Cell::new(0i32),
        std::cell::Cell::new(0i32),
    );
    let pms = panel_seen(); // v0.8.98: the recorder's last-seen pair, exactly as main.rs passes it
    let linger = crate::support::reveal_linger_frames(app.get_reveal_linger_sec());
    assert_eq!(linger, 180, "the shipped default is 3 s ≈ 180 frames — the timeline is in those units");

    // ── (a) armed by the i key with the pointer AWAY: up on the press frame, still up one frame
    //        short of the linger, down exactly ON it.
    assert!(
        !app.get_chip_corner_hot(),
        "mid-stage: the corner zone is NOT armed (else the countdown below would reload every tick \
         and this half would prove nothing)"
    );
    crate::operation_notices::apply_info_key(&app, &info, &pms);
    assert!(app.get_info_revealed(), "the stub is up in the SAME frame as the press");
    assert_eq!(info.get(), linger, "…with a full linger armed");
    for f in 1..linger {
        crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
        assert!(app.get_info_revealed(), "frame {f} of {linger}: still revealed");
    }
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(
        !app.get_info_revealed(),
        "frame {linger}: the linger is spent and the stub unmounts (the .slint info-reveal-eff ramp \
         then dissolves it over anim-med — the mount outlives this bool by that fade)"
    );
    assert!(!app.get_info_open(), "…and nothing was restored — a reveal is not a state change");

    // ── (b) the same cycle with the pointer parked in the bottom-right zone: HOVER-HOLD.
    hover(&app, zx, zy);
    assert!(app.get_chip_corner_hot(), "the pointer is inside the reveal zone");
    crate::operation_notices::apply_info_key(&app, &info, &pms);
    for _ in 0..(linger * 3) {
        crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    }
    assert!(
        app.get_info_revealed(),
        "hover-hold: three full lingers of idle ticks and the stub is still up, because the zone \
         reloads the countdown every frame — by design"
    );
    // …and it decays on the very next linger once the pointer leaves.
    hover(&app, 600.0, 300.0);
    for _ in 0..linger {
        crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    }
    assert!(!app.get_info_revealed(), "one linger after the pointer leaves, it is gone");
}

/// v0.8.92-audit: the compare edge is the immersive edge's sibling — compare mounts
/// over the single-view stage, so the fully-off "i"-stub reveal must die there too.
/// The strand this pins: reveal armed → pointer parked ON the stub (info-stub-hot
/// latched) → `c` opens compare. The stub's corner TouchArea unmounts WITHOUT firing
/// changed has-hover, so nothing but the `changed compare` reset can drop the latch;
/// and the tick's info context (`!imm && !info_open && !compare`) force-expires the
/// countdown the same tick — otherwise the stub floats over the A/B split until the
/// pointer moves. And compare-OFF must return the surface to normal arming.
#[test]
fn info_reveal_dies_on_the_compare_edge() {
    let pms = panel_seen(); // v0.8.98: the recorder's last-seen pair, exactly as main.rs passes it
    let app = boot();
    app.set_info_open(false); // fully off via Settings — the reveal's live context
    app.set_info_min(false);
    hover(&app, 600.0, 300.0); // layout pass, pointer mid-stage
    let ((zx, zy), (bx, by)) = stage_br(&app);
    let (chip, raw, info) = (
        std::cell::Cell::new(0i32),
        std::cell::Cell::new(0i32),
        std::cell::Cell::new(0i32),
    );
    // Arm the reveal in the fully-off NORMAL-view context…
    hover(&app, zx, zy);
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(app.get_info_revealed(), "fully-off + corner hover ⇒ the i-stub reveals");
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    // …and park the pointer ON the revealed stub so the keep-alive latch is set.
    hover(&app, bx, by);
    assert!(app.get_info_stub_hot(), "pointer on the revealed stub latches the keep-alive");
    // Flip compare on: the `changed compare` reset drops the latch (the stub's TouchArea
    // unmounts mid-hover and never fires changed has-hover — L22), and the tick's context
    // flips false → the countdown is forced to 0 in ONE tick.
    app.set_compare(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_info_stub_hot(), "the compare reset set clears the stranded keep-alive latch");
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(!app.get_info_revealed(), "the compare edge force-expires the normal-view reveal");
    // The stub's mount gate carries `!compare`, so with compare true (and info-revealed now
    // false) the GlassPanel `if` is false either way — the belt that unmounts a mid-fade stub.
    assert!(app.get_compare(), "compare is live — the mount gate's !compare belt holds it unmounted");
    // Compare OFF → the surface returns to normal arming (context live again).
    app.set_compare(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hover(&app, zx, zy);
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(app.get_info_revealed(), "compare-off restores the fully-off corner reveal");
    hover(&app, 600.0, 300.0); // leave the corner clean for any later test on this thread

    // ── v0.8.93 (ruling 1): the SAME edge, for a reveal armed by the i KEY instead of the hover
    // zone. The whole point of arming the existing machinery rather than minting a parallel timer is
    // that the transient stub inherits every lifecycle rule for free — this pins that it really does.
    // (`apply_info_key` is the one dispatch body keyboard.rs's key handler calls, so this exercises the
    // production path, not a copy of it.)
    app.set_info_open(false);
    app.set_info_min(false);
    info.set(0);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    // One tick with the pointer off the corner brings `info-revealed` down (the tick OWNS that
    // property — in production it is likewise driven to false on every frame the stub is not up).
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(!app.get_info_revealed(), "stub down — the precondition for an ARM");
    crate::operation_notices::apply_info_key(&app, &info, &pms); // press i while fully off
    assert!(app.get_info_revealed(), "i while fully-off ARMS the stub in the same frame");
    assert!(info.get() > 0, "…by loading the SHARED reveal countdown (no parallel timer)");
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(app.get_info_revealed(), "the armed reveal survives the next tick");
    // v0.8.94 (v0.8.93-audit C8): park the pointer ON the i-armed stub FIRST. Without this the
    // `info-stub-hot` assertion after the edge was vacuous — the latch is written only by the stub
    // TouchArea's `changed has-hover`, which never fired with the pointer left mid-stage, so it
    // asserted false-stays-false and a dropped `changed compare` reset would still have passed here.
    hover(&app, bx, by);
    assert!(app.get_info_stub_hot(), "pointer on the i-armed stub latches the keep-alive");
    // Compare on: the armed countdown is the same Cell the hover reveal uses, so the tick's
    // `!compare` context force-expires it identically — no separate reset to remember.
    app.set_compare(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(!app.get_info_revealed(), "the compare edge kills an i-ARMED reveal too");
    assert_eq!(info.get(), 0, "the countdown is force-expired, not merely hidden");
    assert!(!app.get_info_stub_hot(), "no keep-alive latch survives the edge");
    // …and while compare is live the key is a deliberate no-op (ruling 3: compare recovery stays the
    // Settings seg + the context menu — v0.9.26 (v0.9.25-audit V7): opened there from a FILMSTRIP
    // thumbnail or a grid-dock tile, NOT from the photo, whose right-click TouchArea sits inside
    // `if !root.compare`. The key must not arm a stub that floats over the split.)
    crate::operation_notices::apply_info_key(&app, &info, &pms);
    assert!(!app.get_info_revealed(), "i in compare while off does NOT arm");
    assert_eq!(info.get(), 0);
    assert!(!app.get_info_open(), "…and never restores behind the user's back either");
    app.set_compare(false);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
}

/// v0.8.97 (owner ruling 2026-07-26): the Settings seg's PREFERENCE binding, measured on the real
/// window. This REPLACES `info_settings_seg_binding_is_two_way` (v0.8.93 ruling 2), which pinned the
/// live-state mirror the owner has now retired: `sel` no longer derives from the panels, it binds to
/// `panels-default`, and the map it used to cross-check (`support::info_seg_cell`) is gone.
///
/// Three things this has to prove, because the ruling is made of exactly these three:
/// (b) IMMEDIATE + DEFAULT — clicking a cell sets both panels now AND lands the preference;
/// (c) INDEPENDENCE — after that, the per-panel controls move ONE panel and the highlight does not
///     follow (the failure mode the old two-way binding *guaranteed*);
/// and the v0.8.94 C10 lesson is kept: everything goes through the DECLARED callback, registered
/// here byte-for-byte as main.rs registers it, so an unregistered or mis-typed `set-panels-default`
/// fails here instead of shipping a seg that renders, highlights and does nothing.
///
/// FALSIFIER (L28): bind `sel` back to a live-state expression (`!info-open ? 0 : …`) and the
/// independence block fires on the first i-key press; drop the `app.set_panels_default(cell)` line
/// in `photo_details::apply_panels_seg` and every "the preference landed" assertion fires; make
/// `PanelsSegCell::writes` touch only the info panel and the `raw-open`/`raw-min` assertions fire.
#[test]
fn panels_settings_seg_is_a_preference_and_applies_immediately() {
    let app = boot();
    let pms = panel_seen(); // v0.8.98: the recorder's last-seen pair, exactly as main.rs passes it
    // The production wiring, byte-for-byte (photo_details.rs `app.on_set_panels_default`).
    let awz = app.as_weak();
    app.on_set_panels_default(move |cell| {
        if let Some(a) = awz.upgrade() {
            crate::photo_details::apply_panels_seg(&a, cell, &pms);
        }
    });

    // ── (b) IMMEDIATE + DEFAULT, from every starting live state. Each cell writes exactly what it
    //        names, to BOTH panels, and the preference it writes is the cell itself.
    for start in [(false, false, false, false), (true, true, true, true), (false, true, true, false)] {
        for cell in 0..3 {
            let (io, im, ro, rm) = start;
            app.set_info_open(io);
            app.set_info_min(im);
            app.set_raw_open(ro);
            app.set_raw_min(rm);
            app.invoke_set_panels_default(cell); // the DECLARED callback, not the tick fn behind it
            assert_eq!(app.get_panels_default(), cell, "from {start:?}: the preference is the cell");
            match cell {
                0 => {
                    assert!(!app.get_info_open() && !app.get_raw_open(), "Hidden hides BOTH panels");
                    assert_eq!(app.get_info_min(), im, "Hidden leaves the remembered info view alone");
                    assert_eq!(app.get_raw_min(), rm, "…and the develop one");
                }
                1 => assert!(
                    app.get_info_open() && app.get_info_min() && app.get_raw_open() && app.get_raw_min(),
                    "Minimised parks BOTH panels as stubs (from {start:?})"
                ),
                _ => assert!(
                    app.get_info_open() && !app.get_info_min() && app.get_raw_open() && !app.get_raw_min(),
                    "On opens BOTH panels expanded (from {start:?})"
                ),
            }
        }
    }

    // ── (c) INDEPENDENCE: the per-panel controls move one panel each and NEVER move the highlight.
    app.invoke_set_panels_default(2); // On — both panels open, preference = On
    app.invoke_toggle_info_panel(); // the info panel's own command (ctx menu / View row / i key body)
    assert!(app.get_info_min(), "the info panel minimised…");
    assert!(app.get_raw_open() && !app.get_raw_min(), "…and the develop panel did not move");
    assert_eq!(app.get_panels_default(), 2, "…and the seg still shows the PREFERENCE, not the panels");
    app.set_raw_min(true); // the develop panel's own − button
    assert_eq!(app.get_panels_default(), 2, "a develop-panel toggle does not move the seg either");

    // An out-of-range index (defensive — Seg clamps its own hit test) writes nothing at all: not the
    // panels, and not the preference.
    app.invoke_set_panels_default(2);
    app.invoke_set_panels_default(7);
    assert_eq!(app.get_panels_default(), 2, "an unknown cell index leaves the preference alone");
    assert!(app.get_info_open() && !app.get_info_min(), "…and is inert on the panels");
    assert!(app.get_raw_open() && !app.get_raw_min());
}

/// v0.8.97 (owner Q1), test (a): the LAUNCH MATRIX as the app actually applies it — the pure map is
/// unit-tested in photo_details_model_tests.rs, this pins the tick applier both folder-open choke points call
/// (the boot folder + the cross-folder swap, both through `apply_scan` in folder_opening.rs): it reads the live `panels-default` off
/// the window and writes all four panel fields, from whatever the previous folder left behind.
///
/// FALSIFIER (L28): have `apply_panels_open` ignore `memory` and always use the preference and every
/// memory row fails; have it read a hardcoded cell instead of `panels-default` and the no-memory
/// rows fail for two of the three preferences.
#[test]
fn folder_open_applies_memory_then_the_launch_preference() {
    let app = boot();
    // Whatever the PREVIOUS folder was left in — the open must not depend on it.
    let messy = |a: &ui::MainWindow| {
        a.set_info_open(false);
        a.set_info_min(true);
        a.set_raw_open(true);
        a.set_raw_min(false);
    };
    for pref in 0..3 {
        app.set_panels_default(pref);
        // ── memory EXISTS: restored verbatim, both panels visible, preference ignored.
        for mem in [(false, false), (true, false), (false, true), (true, true)] {
            messy(&app);
            crate::photo_details::apply_panels_open(&app, Some((mem.0, mem.1, crate::support::INFO_VIEW_STANDARD)));
            assert!(
                app.get_info_open() && app.get_raw_open(),
                "pref {pref}, memory {mem:?}: an arranged folder reopens VISIBLE"
            );
            assert_eq!((app.get_info_min(), app.get_raw_min()), mem, "pref {pref}: …as remembered");
            assert_eq!(app.get_panels_default(), pref, "an open never rewrites the preference");
        }
        // ── NO memory: the preference decides, on both panels.
        messy(&app);
        crate::photo_details::apply_panels_open(&app, None);
        let fields = (app.get_info_open(), app.get_info_min(), app.get_raw_open(), app.get_raw_min());
        match pref {
            // Hidden: both away, and NEITHER remembered view is rewritten (messy left info-min true,
            // raw-min false — both must survive, so a later recovery restores what the user had).
            0 => assert_eq!(fields, (false, true, false, false), "Hidden"),
            1 => assert_eq!(fields, (true, true, true, true), "Minimised"),
            _ => assert_eq!(fields, (true, false, true, false), "On"),
        }
    }
}

fn seed_panel_settings(app: &ui::MainWindow, settings: crate::support::Settings) {
    let settings = crate::support::normalize_loaded_settings(settings);
    let view = settings.info_view.clamp(0, 2);
    app.set_info_view(view);
    app.set_info_view_default(view);
    app.set_panels_default(settings.panels_default);
}

#[test]
fn fresh_install_simple_pill_and_legacy_card() {
    let app = boot();
    app.set_glass_pills(true);
    let mut mounted = Vec::new();
    for glass in [true, false] {
        app.set_glass_on(glass);
        seed_panel_settings(&app, crate::support::Settings::default());
        crate::photo_details::apply_panels_open(&app, None);
        mounted.push((app.get_rpill_mounted(), app.get_info_panel_mounted(), app.get_info_view()));
    }
    let simple = crate::support::INFO_VIEW_SIMPLE;
    assert_eq!(mounted, [(true, false, simple), (false, true, simple)]);
}

#[test]
fn saved_simple_view_opens_as_right_pill() {
    let app = boot();
    app.set_glass_on(true);
    app.set_glass_pills(true);
    let json = r#"{"panels_default_v1":true,"panels_default":2,"info_view":0}"#;
    seed_panel_settings(&app, serde_json::from_str(json).unwrap());
    crate::photo_details::apply_panels_open(&app, None);
    assert!(!app.get_info_min() && app.get_info_view() == crate::support::INFO_VIEW_SIMPLE);
    assert!(app.get_rpill_mounted() && !app.get_info_panel_mounted());
}

/// v0.8.98-close (M1) — the OWNER RULING, 2026-07-26, verbatim: **"for new user default, it should
/// always be both panels on"**, followed all the way from an empty disk to the pixels.
///
/// The matrix above pins the applier given a preference; photo_details_model_tests.rs' `fresh_install_defaults_to_
/// both_panels_on` pins the preference a config-less boot produces. This is the JOIN — the one
/// sentence the ruling is actually about: with no settings.json at all, the first folder a new user
/// opens has both floating panels On and the info view set to Simple. It walks main.rs' own three steps:
/// `load_settings`' no-file path → seed the launch preference and both views → `photo_details::apply_panels_open(&app, None)` (the folder-open choke point, no per-folder
/// memory because a new user has none).
///
/// FALSIFIER (L28): change `support::default_panels_on()` to any other cell and the four field
/// assertions fail (Hidden closes both, Minimised parks both as stubs).
#[test]
fn fresh_install_first_open_puts_both_panels_on() {
    let app = boot();
    // Steps 1 and 2 — normalize the no-file settings and seed the window as main.rs does.
    seed_panel_settings(&app, crate::support::Settings::default());
    // Leave the window in the WORST prior state, so nothing below can pass by inheritance.
    app.set_info_open(false);
    app.set_info_min(true);
    app.set_raw_open(false);
    app.set_raw_min(true);
    // Step 3 — the first folder open. A brand-new install has no per-folder memory anywhere, so the
    // launch preference is what decides (`resolve_panel_min` would return None for every folder).
    crate::photo_details::apply_panels_open(&app, None);
    assert_eq!(app.get_info_view(), crate::support::INFO_VIEW_SIMPLE);
    assert_eq!(app.get_info_view_default(), crate::support::INFO_VIEW_SIMPLE);
    assert!(app.get_info_open(), "fresh install, first open: the info panel is ON");
    assert!(app.get_raw_open(), "…and so is the develop panel — BOTH, per the ruling");
    assert!(!app.get_info_min(), "neither panel is minimised");
    assert!(!app.get_raw_min());
    assert_eq!(
        app.get_panels_default(),
        2,
        "…and the Settings seg shows On, so the ruling is visible as well as applied"
    );
}

/// v0.8.97 (ruling 4 + ruling 5): recovery from Hidden, driven through EVERY affordance that reaches
/// the shared body, plus the plural wording that goes with it — and the LEGACY exception.
///
/// FALSIFIER (L28): have `restore-panels`' handler write only the info fields (the v0.8.96 body) and
/// the "both panels came back" assertions fire; make `recovery_opens_develop` unconditional and the
/// legacy block fires (a visible develop panel would be yanked to expanded); give `info-cmd-title`'s
/// off arm a bare "Show panels" and the legacy wording assertion fires.
#[test]
fn recovery_from_hidden_restores_both_panels() {
    let app = boot();
    let pms = panel_seen(); // v0.8.98: the recorder's last-seen pair, exactly as main.rs passes it
    let awz = app.as_weak();
    let pms_cb = pms.clone();
    app.on_restore_panels(move || {
        if let Some(a) = awz.upgrade() {
            crate::photo_details::apply_panels_restore(&a, &pms_cb);
        }
    });
    let hide_both = |a: &ui::MainWindow| {
        a.set_info_open(false);
        a.set_raw_open(false);
        // …with BOTH minimised remembered, so the restore has something to override.
        a.set_info_min(true);
        a.set_raw_min(true);
    };
    let both_back = |a: &ui::MainWindow, via: &str| {
        assert!(a.get_info_open() && !a.get_info_min(), "{via}: the info panel is back, expanded");
        assert!(a.get_raw_open() && !a.get_raw_min(), "{via}: the develop panel is back, expanded");
    };

    // Route 1: the shared callback itself (the revealed corner stub's click, and the macOS View row).
    hide_both(&app);
    assert_eq!(app.get_info_cmd_title().as_str(), "Show panels", "both hidden → the plural title");
    app.invoke_restore_panels();
    both_back(&app, "restore-panels");

    // Route 2: the context-menu row / the in-app command (`toggle-info-panel`'s off arm).
    hide_both(&app);
    app.invoke_toggle_info_panel();
    both_back(&app, "toggle-info-panel");

    // Route 3: the i key's SECOND press (the first only arms the transient reveal — ruling 1).
    hide_both(&app);
    let info_left = std::cell::Cell::new(0i32);
    crate::operation_notices::apply_info_key(&app, &info_left, &pms);
    assert!(!app.get_info_open() && !app.get_raw_open(), "the first press restores nothing");
    assert!(app.get_info_revealed(), "…it arms the reveal");
    crate::operation_notices::apply_info_key(&app, &info_left, &pms);
    both_back(&app, "i key, second press");

    // ── the LEGACY pair (info hidden, develop visible): only a pre-v0.8.97 settings.json can load
    //    into it, and there the command really does restore one panel — so it says so, and it leaves
    //    the develop panel exactly where the user has it (minimised here, to make "untouched" visible).
    app.set_info_open(false);
    app.set_info_min(true);
    app.set_raw_open(true);
    app.set_raw_min(true);
    assert_eq!(
        app.get_info_cmd_title().as_str(),
        "Show info panel",
        "legacy: the develop panel is already visible — the title stays singular"
    );
    app.invoke_restore_panels();
    assert!(app.get_info_open() && !app.get_info_min(), "legacy: the info panel is restored");
    assert!(
        app.get_raw_open() && app.get_raw_min(),
        "legacy: the develop panel is untouched — still visible, still minimised"
    );
}

/// v0.8.98 (v0.8.97-audit C1/C6/C7/C11): THE PER-FOLDER MEMORY IS WHAT THE USER ARRANGED PANEL BY
/// PANEL — a GLOBAL preference click and a RECOVERY are neither, and neither may write it.
///
/// v0.8.93 argued the opposite in a doc comment ("the recorder is a tick observer, so it records a
/// seg write exactly as an i-key write"), and under v0.8.97's model that inverted the feature:
/// clicking any cell in Settings silently created or rewrote the memory of whichever folder happened
/// to be open behind the sheet, so that folder then reopened in the cell's state for ever and
/// "memory wins over the preference" quietly became "the last cell you clicked wins". Recovering
/// from Hidden did the same with an expanded pair — a folder rescued once was pinned expanded
/// against the user's own Hidden/Minimised default.
///
/// Drives the REAL recorder body (`settings_quit::record_panel_min_toggle`, the one the tick and apply_scan
/// both call) against the REAL callbacks, wired as main.rs wires them.
///
/// FALSIFIER (L28): delete the `reseed_panel_min_seen` line from `photo_details::apply_panels_seg` and part
/// (1) fails on the first cell; delete it from `apply_panels_restore` and parts (3) and (4) fail;
/// delete BOTH and part (2) fails too (an existing memory would be rewritten). Delete the reseed
/// from every site including the folder-open choke points and part (5) still passes — which is the
/// point: genuine per-panel input must keep recording exactly as it always did.
#[test]
fn panels_writes_are_invisible_to_the_folder_recorder() {
    let app = boot();
    app.set_info_view(crate::support::INFO_VIEW_STANDARD);
    let pms = panel_seen();
    let awz = app.as_weak();
    let p_seg = pms.clone();
    app.on_set_panels_default(move |cell| {
        if let Some(a) = awz.upgrade() {
            crate::photo_details::apply_panels_seg(&a, cell, &p_seg);
        }
    });
    let awz2 = app.as_weak();
    let p_rest = pms.clone();
    app.on_restore_panels(move || {
        if let Some(a) = awz2.upgrade() {
            crate::photo_details::apply_panels_restore(&a, &p_rest);
        }
    });

    // The recorder's world: a JOURNAL folder (sel_json_present = true), so a bank shows up as
    // `folder_attrs.panel_min` plus the `sel_gen` bump that gets it flushed.
    let attrs = std::cell::RefCell::new(crate::support::FolderAttrs::default());
    let panel_lru = std::cell::RefCell::new(Vec::<(String, String)>::new());
    let sel_gen = std::cell::Cell::new(0u64);
    let observe = |pms: &std::cell::Cell<(bool, bool, i32)>| {
        crate::settings_quit::record_panel_min_toggle(
            (app.get_info_min(), app.get_raw_min(), app.get_info_view()),
            10, // cap
            pms,
            "C:/Folder",
            true, // journal folder
            &attrs,
            &panel_lru,
            &sel_gen,
        );
    };
    let banked = || (attrs.borrow().panel_min, sel_gen.get());

    // A folder open resolved the panels and seeded the recorder — the state every case starts from.
    app.invoke_set_panels_default(2); // On
    crate::photo_details::reseed_panel_min_seen(&app, &pms);
    observe(&pms);
    assert_eq!(banked(), (None, 0), "precondition: this folder has no memory yet");

    // ── (1) Clicking ANY cell never creates the open folder's memory.
    for cell in [1, 0, 2, 1, 0] {
        app.invoke_set_panels_default(cell);
        observe(&pms);
        assert_eq!(
            banked(),
            (None, 0),
            "cell {cell}: a global preference click banked a per-folder memory — the folder behind \
             the Settings sheet was never arranged by the user"
        );
    }

    // ── (2) A folder that DOES have a memory keeps it, byte for byte, across a seg click.
    attrs.borrow_mut().panel_min = Some((true, false, crate::support::INFO_VIEW_STANDARD)); // info parked, develop open: the user's own
    sel_gen.set(7);
    for cell in [0, 1, 2] {
        app.invoke_set_panels_default(cell);
        observe(&pms);
        assert_eq!(
            banked(),
            (Some((true, false, crate::support::INFO_VIEW_STANDARD)), 7),
            "cell {cell}: an existing arrangement must survive a preference click untouched"
        );
    }
    attrs.borrow_mut().panel_min = None;
    sel_gen.set(0);

    // ── (3) RECOVERY from Hidden banks nothing — by the stub's click / the context-menu row.
    //        Park BOTH panels first: Hidden is a strict-subset write that leaves the min flags
    //        alone, so without this the recovery's expand would not move the recorded pair at all
    //        and the case would prove nothing.
    let park_then_hide = |pms: &std::cell::Cell<(bool, bool, i32)>| {
        app.invoke_set_panels_default(1); // Minimised → the recorded pair is (true, true)
        observe(pms);
        app.invoke_set_panels_default(0); // Hidden → both away, min flags untouched
        observe(pms);
        assert_eq!(banked(), (None, 0), "…and the two clicks that got here banked nothing");
        assert!(app.get_info_min() && app.get_raw_min(), "precondition: parked before hiding");
    };
    park_then_hide(&pms);
    app.invoke_restore_panels();
    observe(&pms);
    assert!(app.get_info_open() && app.get_raw_open(), "precondition: the recovery really ran");
    assert!(
        !app.get_info_min() && !app.get_raw_min(),
        "precondition: it EXPANDED both — a genuine change to the pair the recorder watches"
    );
    assert_eq!(
        banked(),
        (None, 0),
        "finding your way back from Hidden is a rescue, not an arrangement — banking it would pin \
         this folder expanded against the user's own Hidden default, for ever"
    );

    // ── (4) …and by the i key's second press, the third recovery route.
    park_then_hide(&pms);
    let info_left = std::cell::Cell::new(0i32);
    crate::operation_notices::apply_info_key(&app, &info_left, &pms); // press 1: arms the stub
    crate::operation_notices::apply_info_key(&app, &info_left, &pms); // press 2: restores both
    observe(&pms);
    assert!(app.get_info_open() && !app.get_info_min(), "precondition: the i-key recovery ran");
    assert!(app.get_raw_open() && !app.get_raw_min(), "…and brought the develop panel with it");
    assert_eq!(banked(), (None, 0), "the i key's recovery arm banks nothing either");

    // ── (5) GENUINE per-panel input still records, exactly as before. This is the half the reseed
    //        must not touch: the memory would be dead if it did.
    app.invoke_set_panels_default(2); // On, both expanded
    observe(&pms);
    assert_eq!(banked(), (None, 0), "…starting clean");

    crate::operation_notices::apply_info_key(&app, &info_left, &pms); // the i key, panel ON → SetMin(true)
    observe(&pms);
    assert_eq!(
        banked(),
        (Some((true, false, crate::support::INFO_VIEW_STANDARD)), 1),
        "the i key parking the info panel IS an arrangement — it must record"
    );

    app.set_raw_min(true); // what the develop panel's own `−` TouchArea writes
    observe(&pms);
    assert_eq!(banked(), (Some((true, true, crate::support::INFO_VIEW_STANDARD)), 2), "the `−` button records");

    app.set_info_min(false); // what the "i" stub's click writes while merely MINIMISED
    observe(&pms);
    assert_eq!(banked(), (Some((false, true, crate::support::INFO_VIEW_STANDARD)), 3), "stub-click-to-expand records");

    // ── (6) v0.8.160 (R2/U2): THE COMPARE EDGES ARE NOT ARRANGEMENTS EITHER. ──────────────────
    //     `step_compare_info_panel` (Q19's first sentence) writes `info-min` on the compare edges,
    //     and the recorder above is BLIND and UNCONDITIONAL: without a reseed inside those two
    //     write branches one compare session permanently overrode whichever folder happened to be
    //     open — the same C1/C6/C7/C11 class this whole test exists for, through a door opened one
    //     wave ago.
    attrs.borrow_mut().panel_min = None;
    sel_gen.set(0);
    app.invoke_set_panels_default(2); // On, both expanded — a clean start
    crate::photo_details::reseed_panel_min_seen(&app, &pms);
    observe(&pms);
    assert_eq!(banked(), (None, 0), "precondition: this folder has no memory again");

    let cmp_last = std::cell::Cell::new(false);
    let cmp_by_us = std::cell::Cell::new(false);
    let cmp_step = |a: &ui::MainWindow| {
        crate::photo_details::step_compare_info_panel(a, &cmp_last, &cmp_by_us, &pms);
    };
    app.set_compare(true);
    cmp_step(&app);
    observe(&pms);
    assert!(app.get_info_min(), "precondition: entering compare really minimised it");
    assert_eq!(
        banked(),
        (None, 0),
        "ENTERING compare minimised the panel and the recorder banked it as the folder's own \
         arrangement — one A/B session would pin this folder Minimised for ever"
    );

    app.set_compare(false);
    cmp_step(&app);
    observe(&pms);
    assert!(!app.get_info_min(), "precondition: leaving compare restored it");
    assert_eq!(banked(), (None, 0), "…and LEAVING banks nothing either — same write, same rule");

    // ── (7) THE SECOND ARM: A FOLDER SWAP **WHILE IN COMPARE**. apply_scan captures, reseeds for
    //     the INCOMING folder, then forces `compare = false` — and the `by_us` latch used to
    //     survive the swap, so the next tick's restore arm wrote `info-min = false` against folder
    //     B's freshly seeded pair. Neither folder's memory may move, and B's panel must stay in the
    //     state B's own memory asked for.
    app.set_compare(true);
    cmp_step(&app); // A's panel is minimised by us, and `by_us` is latched
    observe(&pms);
    assert_eq!(banked(), (None, 0), "precondition: still nothing banked for folder A");
    // …the swap: apply_scan applies folder B's remembered layout (Minimised), reseeds the recorder
    // for B, clears the compare latch, and leaves compare.
    crate::photo_details::apply_panels_open(&app, Some((true, true, crate::support::INFO_VIEW_STANDARD)));
    crate::photo_details::reseed_panel_min_seen(&app, &pms);
    crate::photo_details::clear_compare_info_latch(&cmp_last, &cmp_by_us);
    app.set_compare(false);
    cmp_step(&app);
    observe(&pms);
    assert!(
        app.get_info_min(),
        "folder B opened Minimised because that is B's own memory — the outgoing folder's compare \
         latch must not spring B's panel open"
    );
    assert_eq!(
        banked(),
        (None, 0),
        "…and nothing was banked against B either: a restore fired at B is a write B never asked \
         for, and the blind recorder would have made it B's arrangement"
    );
}

/// v0.8.94 (v0.8.93-audit C14/C20): the info command's three TITLES, pinned across the language
/// boundary. They render from two places — the photo right-click MenuItem (.slint) and, on macOS,
/// the View-menu row built from Rust — and a doc comment claimed they were "single-sourced" while
/// nothing bound the two copies: a reword on either side would have shipped two different words for
/// one command with all tests green. The .slint side is now the root property `info-cmd-title`, and
/// this pins it, for all EIGHT (open, min, raw-open) states, against the table the Rust side renders.
/// (Branch note: on macos-prototype the expected value comes from `support::info_menu_title`
/// itself — the function does not exist on the Windows trunk, where the View menu does not.)
///
/// v0.8.97 (ruling 5): the OFF arm gained the plural. `raw-open` is what tells the two cases apart —
/// both panels hidden (the only state the seg can produce) versus the LEGACY pair a pre-v0.8.97
/// settings.json loads into — so it is now a dimension of the pin, and the ON titles are asserted
/// UNCHANGED across it (they are the info panel's own controls; per-panel independence).
#[test]
fn info_cmd_title_is_pinned_across_languages() {
    let app = boot();
    for (open, min, raw_open) in [
        (false, false, false),
        (false, true, false),
        (false, false, true),
        (false, true, true),
        (true, true, false),
        (true, false, false),
        (true, true, true),
        (true, false, true),
    ] {
        app.set_info_open(open);
        app.set_info_min(min);
        app.set_raw_open(raw_open);
        // Out of Falcon's full screen and in it (there a shown panel's row reads "Show info panel": review 281, D2).
        for full in [false, true] {
            app.set_immersive(full);
            assert_eq!(
                app.get_info_cmd_title().as_str(),
                crate::support::info_menu_title(open, min, raw_open, full),
                "ctx-menu title for (open={open}, min={min}, raw_open={raw_open}, full={full}) must equal the \
                 macOS View row's"
            );
        }
        app.set_immersive(false);
    }
}

/// v0.8.98 (v0.8.97-audit C4): the Settings seg's THREE RENDERED LABELS are pinned to
/// `support::PanelsSegCell::label()`, in index order — the `info-cmd-title` precedent, applied to
/// the other half-pinned control in the same card.
///
/// The `opts` line has carried the comment "= support::PanelsSegCell::label(), in index order" since
/// v0.8.97 and nothing checked it: the array literal lived inline in the Settings tree where Rust
/// could not see it, so "Minimised" could become "Parked" on one side only and every test would stay
/// green while the field log and the migration line named a cell the user cannot find. Hoisting the
/// list to `panels-seg-opts` (nothing else renders those words) makes the claim testable, and this
/// makes it tested.
///
/// FALSIFIER (L28): reword any one entry of `panels-seg-opts` — or reorder two — and this fails on
/// that index; reword the matching `PanelsSegCell::label()` arm and it fails the same way from the
/// other side. Bind `opts` back to an inline literal and the pin goes vacuous, which is why `opts`
/// reads `root.panels-seg-opts` and the seg has no second copy of the words.
#[test]
fn panels_seg_labels_are_pinned_to_the_cells() {
    use slint::Model;
    let app = boot();
    let rendered: Vec<String> =
        app.get_panels_seg_opts().iter().map(|s| s.to_string()).collect();
    let cells = [
        crate::support::PanelsSegCell::Hidden,
        crate::support::PanelsSegCell::Minimised,
        crate::support::PanelsSegCell::On,
    ];
    let from_rust: Vec<String> = cells.iter().map(|c| c.label().to_string()).collect();
    assert_eq!(
        rendered, from_rust,
        "the seg's rendered labels must BE PanelsSegCell::label(), in index order — one source, \
         or the control says one thing and the log/migration another"
    );
    // …and "index order" is the seg's own cell order, not merely the order they were typed in.
    for (i, c) in cells.iter().enumerate() {
        assert_eq!(c.index(), i as i32, "cell {i} is not at index {i}");
    }
    assert_eq!(rendered.len(), 3, "three cells, three labels");
}

/// The bottom-LEFT reveal zone and the parked magnifier stub's centre, in window coordinates — the
/// mirror of `stage_br`, but measured off the STAGE ELEMENT rather than assuming a 44px title bar:
/// the tests below cross the immersive edge, where the title bar is gone and the stage's origin
/// moves. The zone point sits at x=10, LEFT of the stub's 18px inset, so the stage TouchArea (not
/// the stub) owns that hover — Slint hover is exclusive and the two must be separable here.
fn stage_bl(app: &ui::MainWindow) -> ((f32, f32), (f32, f32)) {
    let e = i_slint_backend_testing::ElementHandle::find_by_element_id(app, "MainWindow::stage")
        .next()
        .expect("the image stage is mounted");
    let (p, s) = (e.absolute_position(), e.size());
    assert!(s.width > 400.0 && s.height > 300.0, "stage measured {:?} — layout ran", s);
    let bottom = p.y + s.height;
    ((p.x + 10.0, bottom - 10.0), (p.x + 18.0 + 20.0, bottom - 18.0 - 20.0))
}

/// v0.8.98 (v0.8.97-audit C13): THE IMMERSIVE DEVELOP PEEK REACHES A PARKED PANEL.
///
/// The bottom-left corner hover has always armed the peek whenever the develop panel exists — the
/// tick's `raw_ctx` carries `raw-open` and deliberately no `raw-min` term — but only the EXPANDED
/// panel's mount gate carried the `raw-revealed` disjunct. So with the panel parked to its magnifier
/// the hover ran a three-second countdown, set `raw-revealed`, and mounted nothing at all: a silent
/// dead end (L25), and the state the Settings "Minimised" cell now makes the default. The stub's
/// gate carries the same disjunct as of v0.8.98, so the peek produces a clickable magnifier.
///
/// FALSIFIER (L28): drop `|| root.raw-revealed || root.raw-reveal-eff-i > 0.001` from
/// `raw-stub-mounted` and the mount assertion fails (the peek is back to revealing nothing); add a
/// `!raw-min` term to the tick's `raw_ctx` and the `raw-revealed` assertion fails first (the
/// countdown would never arm over a parked panel); revert the stub's opacity to plain `chrome-eff`
/// and nothing here fails — which is why the opacity is asserted through the mounted element's
/// SIZE plus the eff term's construction, and why the click below is the real proof it is reachable.
#[test]
fn immersive_develop_peek_reveals_the_parked_stub() {
    let app = boot();
    app.set_motion_ui(false); // instant chrome-eff — no animation to settle
    app.set_raw_open(true);
    app.set_raw_min(true); // PARKED: the Settings "Minimised" cell's develop half
    hover(&app, 600.0, 400.0); // layout pass, pointer mid-stage
    let (chip, raw, info) =
        (std::cell::Cell::new(0i32), std::cell::Cell::new(0i32), std::cell::Cell::new(0i32));

    // ── Normal view: the stub is simply the minimised state, mounted as always.
    assert!(
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::magstub")
            .next()
            .is_some(),
        "control: the parked magnifier mounts in normal view"
    );

    // ── Immersive: chrome is gone, and with it the stub…
    app.set_immersive(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    hover(&app, 600.0, 400.0); // re-run layout: no title bar, so the stage's origin moves
    let (zone, stub_c) = stage_bl(&app);
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(!app.get_raw_revealed(), "no hover yet — nothing revealed");
    assert!(
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::magstub")
            .next()
            .is_none(),
        "immersive with no peek armed: the corner is empty (that IS immersive)"
    );

    // ── …until the bottom-left zone is hovered. The countdown arms over a PARKED panel.
    hover(&app, zone.0, zone.1);
    assert!(app.get_raw_corner_hot(), "the pointer is inside the bottom-left reveal zone");
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(app.get_raw_revealed(), "the peek arms while the develop panel is PARKED");
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    let stub =
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::magstub")
            .next()
            .expect(
                "the revealed peek must MOUNT the magnifier stub — before v0.8.98 the countdown \
                 ran, raw-revealed went true, and absolutely nothing appeared",
            );
    assert_eq!(stub.size().width, 40.0, "…at its real 40×40 size, not a collapsed ghost");
    assert!(
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::rawpanel")
            .next()
            .is_none(),
        "…and the EXPANDED panel stays away — parked is parked until the user clicks"
    );

    // ── One click expands it, in immersive, exactly as clicking the parked stub does in normal view.
    click(&app, stub_c.0, stub_c.1, i_slint_core::items::PointerEventButton::Left);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_raw_min(), "clicking the revealed magnifier expands the develop panel");
    assert!(
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::rawpanel")
            .next()
            .is_some(),
        "…and the panel is on screen (the peek's own disjunct keeps it mounted in immersive)"
    );
}

/// v0.8.98 (v0.8.97-audit C2/C3/C10): the develop panel's L22 latch clears fire on the UNMOUNT EDGE
/// and only there — and `raw-corner-hot` is not one of them.
///
/// v0.8.97 hung the clear off `changed raw-open`, which is neither the mount predicate nor a subset
/// of it. It MISSED every other unmount (a `−` press, a folder open that parks the panels, the
/// immersive edge) — the panel dies, `cs-hover` / `raw-panel-hot` live on, and a stranded
/// `raw-panel-hot` holds the peek's linger open for ever, so the reveal disjunct pins the panel
/// visible in immersive with the pointer nowhere near it (C3). And it FIRED on the re-show edge,
/// where nothing has unmounted: `raw-corner-hot` is reported by the STAGE TouchArea (mount gate
/// `!compare` only), so clearing it there threw away a still-true reading from a resting pointer
/// that no further `changed` could re-report (C10) — stranding the very peek it meant to protect.
///
/// FALSIFIER (L28): put the clear back on `changed raw-open` (both edges, raw-open only) and part
/// (a) fails on the `−` edge and part (c) fails on the re-show edge. Add `raw-corner-hot` back to
/// the clear set and (c) fails. Drop the `if (!root.raw-panel-mounted)` guard so the handler clears
/// on BOTH edges of the derived property and (c) fails too (the mount edge is a re-show).
#[test]
fn develop_panel_latches_clear_on_the_unmount_edge_only() {
    let app = boot();
    app.set_motion_ui(false);
    app.set_raw_open(true);
    app.set_raw_min(false);
    hover(&app, 600.0, 400.0); // layout pass

    // ── (a) the `−` edge: the panel unmounts mid-hover and takes its latches with it.
    let chip = crate::test_rig::find(&app, "MainWindow::rawhdr / PanelHeader::phlead")
        .into_iter()
        .next()
        .expect("the colour chip's touch area (its title row's hover lead) is mounted with the develop panel expanded");
    let (cp, cs) = (chip.absolute_position(), chip.size());
    hover(&app, cp.x + cs.width / 2.0, cp.y + cs.height / 2.0);
    assert!(app.get_cs_hover(), "hovering the colour chip latches cs-hover");
    assert!(app.get_raw_panel_hot(), "…and the panel's keep-alive");
    app.set_raw_min(true); // what the panel's own `−` button writes
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(
        !app.get_cs_hover(),
        "minimising unmounts the colour chip mid-hover — a stranded cs-hover leaves the colour \
         note floating over nothing (v0.8.97's `changed raw-open` never saw this edge)"
    );
    assert!(
        !app.get_raw_panel_hot(),
        "…and a stranded keep-alive holds the immersive peek's linger open for ever, which pins \
         the panel visible in immersive under a resting pointer (C3)"
    );

    // ── (b) the same, for the parked STUB's own unmount edge (it shares the keep-alive).
    let (_, stub_c) = stage_bl(&app);
    hover(&app, stub_c.0, stub_c.1);
    assert!(app.get_raw_panel_hot(), "hovering the parked magnifier holds the peek open");
    app.set_raw_open(false); // the Settings Hidden cell / a folder open under Hidden
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(!app.get_raw_panel_hot(), "the stub unmounted mid-hover — its latch goes with it");

    // ── (c) the RE-SHOW edge clears NOTHING, and `raw-corner-hot` is never in the set. Park the
    //        pointer in the bottom-left zone with the develop surfaces away (so the stage TouchArea
    //        owns the hover and really has reported the zone), then bring the panel back.
    let (zone, _) = stage_bl(&app);
    hover(&app, zone.0, zone.1);
    assert!(app.get_raw_corner_hot(), "the stage TouchArea reports the zone");
    app.set_raw_open(true);
    app.set_raw_min(true);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    assert!(
        app.get_raw_corner_hot(),
        "the re-show edge must not throw away a live zone reading: the stage TouchArea never \
         unmounted, so nothing will re-report it until the pointer moves — and the peek the user \
         is asking for by resting there simply never arrives (C10)"
    );
}

/// v0.8.94 (v0.8.93-audit C21): the shared info-panel command is INERT while immersive, where
/// neither info surface can mount. Before this, the state-derived imperative title promised a
/// visible change the mount gates could not deliver — and worse, one click flipped the title from
/// "Show" to "Minimise", so a second click left `info-min = true` and the user exited immersive to
/// the stub instead of the panel they had asked for twice. This drives the SHARED callback (the
/// right-click row's body, and on macOS the View row's) rather than a copy of it.
///
/// THE RENDERED ROW (the owner, 13 December 2026, question 9 answer B, and to whether it also holds in the photo
/// view's own full screen: "yes"): in full screen the photo menu's info panel row is LIT. Its press does not run this
/// shared callback alone: it leaves full screen first and then shows the panel (`view_rows::act`,
/// `leave_full_screen`; `photo_menu_full_screen_tests.rs` presses it). So the second half asserts that the row,
/// found by the label the person reads and checked through `accessible-enabled` (see menu.slint), is usable in full
/// screen and out of it, while the shared callback pressed directly in full screen stays inert (the first half).
/// Until that answer the row was dimmed in full screen (v0.8.95), because nothing could show the panel there.
///
/// v0.8.97: the off arm now delegates to `restore-panels`, so this registers that handler exactly as
/// main.rs does. Without the registration the callback would be a silent no-op and the inertness
/// half of this test would pass even with the immersive gate deleted — the C10 lesson, one callback
/// later. The loop also covers `raw-open` both ways, so neither the both-hidden nor the legacy
/// recovery can sneak a write past the gate.
#[test]
fn info_panel_command_is_inert_in_immersive() {
    let app = boot();
    let pms = panel_seen(); // v0.8.98: the recorder's last-seen pair, exactly as main.rs passes it
    let awz = app.as_weak();
    app.on_restore_panels(move || {
        if let Some(a) = awz.upgrade() {
            crate::photo_details::apply_panels_restore(&a, &pms);
        }
    });
    app.set_immersive(true);
    for (open, min) in [(false, false), (false, true), (true, true), (true, false)] {
        for raw_open in [false, true] {
            app.set_info_open(open);
            app.set_info_min(min);
            app.set_raw_open(raw_open);
            app.set_raw_min(false);
            app.invoke_toggle_info_panel();
            assert_eq!(app.get_info_open(), open, "immersive: info-open untouched (was {open})");
            assert_eq!(app.get_info_min(), min, "immersive: info-min untouched (was {min})");
            assert_eq!(app.get_raw_open(), raw_open, "immersive: raw-open untouched (was {raw_open})");
        }
    }
    app.set_raw_open(true);

    // ── the RENDERED row. The context menu mounts in immersive (no gate anywhere in its chain) and
    //    the right-click sites subtract the 44px title bar only when NOT immersive — coordinate math
    //    that exists solely to place it correctly there — so this is a surface a user really reaches.
    let row_enabled = |a: &ui::MainWindow| -> Option<bool> {
        let label = a.get_info_cmd_title().to_string();
        let row = i_slint_backend_testing::ElementHandle::find_by_accessible_label(a, &label)
            .next()
            .unwrap_or_else(|| panic!("no rendered ctx-menu row labelled {label:?} (ctx-open? layout?)"));
        row.accessible_enabled()
    };
    app.set_info_open(true);
    app.set_info_min(false);
    crate::photo_menu::show(&app, false);
    hover(&app, 600.0, 300.0); // layout pass — the menu is a conditional subtree
    assert_eq!(
        row_enabled(&app),
        Some(true),
        "full screen: the info panel row is lit (its press leaves full screen and shows the panel)"
    );
    app.set_immersive(false);
    hover(&app, 600.0, 300.0);
    assert_eq!(row_enabled(&app), Some(true), "…and lit out of full screen as before");
    app.set_ctx_open(false);

    // …and OUT of immersive it is the unchanged v0.8.93 command: off → ON + EXPANDED, then a plain
    // min flip. (Compare is deliberately NOT gated — the expanded panel mounts over the A/B split,
    // which is what ruling 3's compare recovery rests on. v0.8.95 (V7): in compare the menu itself
    // is reached from a FILMSTRIP thumbnail / grid-dock tile right-click — the STAGE right-click
    // handler sits inside `if !root.compare : TouchArea` and is unmounted there.)
    app.set_immersive(false);
    app.set_info_open(false);
    app.set_info_min(true);
    app.invoke_toggle_info_panel();
    assert!(app.get_info_open() && !app.get_info_min(), "off → ON + EXPANDED");
    app.invoke_toggle_info_panel();
    assert!(app.get_info_open() && app.get_info_min(), "…then minimise");
    app.set_compare(true);
    app.invoke_toggle_info_panel();
    assert!(app.get_info_open() && !app.get_info_min(), "compare keeps the command live (ruling 3)");
    app.set_compare(false);
}

/// v0.8.93 (ruling 1): the two-press keyboard recovery, end to end on the real window — press i to
/// flash the stub, press i again to restore ON + EXPANDED. The second press must land the SAME state
/// the revealed stub's CLICK lands (one restore semantic, two routes — ledger L18/L25), and the
/// panel must be genuinely recoverable without touching Settings.
#[test]
fn info_key_two_press_recovery_from_fully_off() {
    let app = boot();
    let pms = panel_seen(); // v0.8.98: the recorder's last-seen pair, exactly as main.rs passes it
    app.set_info_open(false); // the deliberate Settings fully-off
    app.set_info_min(true); // …with a remembered "minimized" — the restore must override it
    hover(&app, 600.0, 300.0); // layout pass
    let info = std::cell::Cell::new(0i32);
    let (chip, raw) = (std::cell::Cell::new(0i32), std::cell::Cell::new(0i32));

    // Press 1: arm only — the panel stays OFF (the key can't skip the "here it is" beat).
    crate::operation_notices::apply_info_key(&app, &info, &pms);
    assert!(!app.get_info_open(), "the first press does not restore");
    assert!(app.get_info_revealed(), "the first press reveals the transient stub");
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    assert!(app.get_info_revealed());

    // Press 2 (stub up): restore ON + EXPANDED — identical to clicking the stub.
    crate::operation_notices::apply_info_key(&app, &info, &pms);
    assert!(app.get_info_open(), "the second press turns the panel back ON");
    assert!(!app.get_info_min(), "…EXPANDED, overriding the remembered minimized state");

    // Now ON, the key is the plain minimize/expand toggle again (v0.8.92 behaviour intact).
    crate::operation_notices::apply_info_key(&app, &info, &pms);
    assert!(app.get_info_open() && app.get_info_min(), "ON: i minimizes, never turns off");
    crate::operation_notices::apply_info_key(&app, &info, &pms);
    assert!(app.get_info_open() && !app.get_info_min(), "ON: i expands again");

    // And the transient stub DECAYS if the second press never comes (it is a flash, not a new state).
    app.set_info_open(false);
    info.set(0);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info); // stub down (the tick owns info-revealed)
    assert!(!app.get_info_revealed());
    crate::operation_notices::apply_info_key(&app, &info, &pms);
    assert!(app.get_info_revealed());
    for _ in 0..(crate::support::reveal_linger_frames(app.get_reveal_linger_sec()) + 1) {
        crate::operation_notices::step_immersive_reveal(&app, &chip, &raw, &info);
    }
    assert!(!app.get_info_revealed(), "untouched, the i-armed stub fades like the hover reveal");
    assert!(!app.get_info_open(), "…leaving the panel off (a flash is not a state change)");
}

/// v0.8.94 (v0.8.93-audit C5/C6/C7): expanding the info panel after navigating behind the stub must
/// render an HONEST BLANK, never the previously-expanded shot's EXIF under the current filename.
/// Ruling 5 defers the parse while collapsed, so nothing is cached for the shots the user browsed
/// past; the build's `render` is then None and its two writers never run, leaving the last-built
/// shot's camera / lens / ISO / shutter / date on screen while `info-name` (written per-nav, ungated)
/// already shows the new file. The mount edge now blanks the panel when the cache lacks this shot.
///
/// The second half is the guard rail on the fix: ORDINARY expanded navigation must keep its
/// deliberate flicker-free stale-until-parsed window, which the rejected alternative shape (blank
/// whenever the last-built signature names another shot) would have destroyed.
///
/// v0.8.95 (v0.8.94-audit V4/V13): the walk now runs on the panel's real MOUNT predicate, so it
/// covers the IMMERSIVE round trip too — entering defers like minimizing, leaving is a remount edge
/// with the same honest blank — and the deferral steps assert `exif_requested` (the latch the gate
/// itself writes) instead of a cache no production code in this rig can fill. Step (6) is the fix's
/// other half: expanding onto a CACHED shot must not blank.
///
/// FALSIFIER (L28) for that half: delete the cache-miss guard `if !exif_cache.borrow().contains_key(&c)`
/// at the mount edge in `photo_details::step_settle_exif` (making the blank unconditional) and this test fails
/// at step (8)'s MID-MOTION assert — `camera == ""` where "CamA" is expected. It does NOT fail at step
/// (6): every tick there is a SETTLED one, and a settled tick's rebuild refills from the warm cache
/// inside the very same call, so the spurious blank is painted over before any assertion can see it.
/// Production has no such repaint on hand — the blank sits ABOVE the settle gate and the rebuild
/// INSIDE it, so a mount edge taken during motion (pressing `i`, the stub, or the Settings seg with a
/// nav key still held) would leave the panel empty until motion stops plus SETTLE_MS = 150 ms. Step
/// (8) reproduces exactly that split by ticking with `stopped = false`.
///
/// Drives the real `photo_details::step_settle_exif` against a real MainWindow — the function is where the
/// gate, the edge and the build all live, so nothing here is a re-implementation.
#[test]
fn expand_after_collapsed_navigation_renders_blank_not_the_previous_shot() {
    use slint::Model;
    use std::cell::{Cell, RefCell};
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    let app = boot();
    let exif_model = std::rc::Rc::new(slint::VecModel::<ui::ExifRow>::default());
    app.set_exif_rows(exif_model.clone().into());

    // Channels: the requests this test provokes are real sends; keeping the receivers alive means a
    // send never errors, and nothing on the other end has to exist for the panel logic under test.
    let (exif_tx, _exif_rx) = channel::<(usize, u64, u8)>();
    let (dims_tx, _dims_rx) = channel::<(usize, u64)>();
    let (wb_tx, _wb_rx) = channel::<(usize, u64, std::path::PathBuf, bool)>();

    let last_motion = RefCell::new(Instant::now());
    let now = *last_motion.borrow() + Duration::from_secs(1); // settled (>= SETTLE_MS)
    let last_mounted = Cell::new(true); // booting mounted+expanded — the pre-state of the walk below
    let exif_built: Cell<Option<(usize, bool, u32)>> = Cell::new(None);
    let cs_built: Cell<Option<crate::meta::ColorChipSignature>> = Cell::new(None); // v0.8.119 (Y68): + the settled-RAW-develop term
    let exif_cache: RefCell<HashMap<usize, Vec<(String, String)>>> = RefCell::new(HashMap::new());
    let exif_requested: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let exif_retry: RefCell<HashMap<usize, crate::photo_details::ExifRetry>> = RefCell::new(HashMap::new());
    let roi_src: RefCell<crate::roi::SourceDims> = RefCell::new(crate::roi::SourceDims::new());
    let dims_requested: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let wb_cache: RefCell<HashMap<usize, Option<u32>>> = RefCell::new(HashMap::new());
    let wb_requested: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let output_gamut = AtomicU32::new(0);
    let shot_gamut: RefCell<crate::meta::ShotGamuts> = RefCell::new(crate::meta::ShotGamuts::new());
    let rot = crate::RotState::new(true);

    // v0.8.95-guard: the rig ticks in BOTH motion states, because the fix has two halves that live on
    // opposite sides of the settle gate — the mount edge (blank) ABOVE it, the rebuild INSIDE it.
    // `settle` is the settled tick (`stopped`, `now` a full second past `last_motion`): it runs both.
    // `tick_moving` is the same call with `stopped=false` — production's mid-scrub tick (a held nav
    // key; the `now − last_motion < SETTLE_MS` tail does the same) — where the edge runs and the
    // rebuild does not. Only the moving twin can observe a blank that a settled tick would repaint
    // within the same call. See step (8).
    let tick = |c: usize, stopped: bool| {
        crate::photo_details::step_settle_exif(
            &app,
            c,
            now,
            stopped,
            1,   // gen
            &[], // no Shot rows needed: the WB request is the only consumer and it skips on None
            &last_motion,
            &last_mounted,
            &exif_built,
            &cs_built,
            &exif_cache,
            &exif_requested,
            &exif_retry,
            &exif_tx,
            &roi_src,
            &dims_requested,
            &dims_tx,
            &wb_cache,
            &wb_requested,
            &wb_tx,
            &exif_model,
            &output_gamut,
            &shot_gamut,
            &rot, &crate::meta::FileGamuts::default(),
        )
    };
    let settle = |c: usize| tick(c, true);
    let tick_moving = |c: usize| tick(c, false);
    let rows = |cam: &str| vec![("Model".to_string(), cam.to_string()), ("ISO".to_string(), "100".to_string())];

    // (1) Expanded on shot A, rows cached → the panel builds.
    app.set_info_open(true);
    app.set_info_min(false);
    exif_cache.borrow_mut().insert(0, rows("CamA"));
    settle(0);
    assert_eq!(app.get_exif_brief().camera.as_str(), "CamA", "expanded on A with a warm cache");
    assert_eq!(exif_model.row_count(), 1, "…and the expanded grid has A's rows (Model is folded-only)");

    // (2) Minimise, then browse to an uncached shot B. Nothing is requested, nothing is rebuilt —
    //     the stub shows no metadata, so the stale values are harmless while they are invisible.
    app.set_info_min(true);
    settle(0);
    settle(1);
    // v0.8.95 (v0.8.94-audit V13): assert the observable the GATE writes. The old assertion here
    // ("nothing is in exif_cache") could not fail: `exif_cache` is test-local and only `drain_exif`
    // — which this rig does not run — ever inserts into it, so it held with or without the gate.
    // `exif_requested` is the latch `step_settle_exif` itself sets beside the send, so this line
    // fails the moment the mount term is dropped from the request predicate.
    assert!(
        !exif_requested.borrow().contains(&1),
        "ruling 5: collapsed navigation REQUESTS nothing (the latch the gate itself writes)"
    );
    assert!(exif_cache.borrow().get(&1).is_none(), "…so nothing can land, either");
    assert_eq!(app.get_exif_brief().camera.as_str(), "CamA", "…and the hidden panel is left alone");

    // (3) EXPAND on B. The edge fires and the cache has nothing for B → the honest blank, not A.
    app.set_info_min(false);
    settle(1);
    assert_eq!(
        app.get_exif_brief().camera.as_str(),
        "",
        "expanding onto an unparsed shot must blank, never show the previous shot's camera"
    );
    assert_eq!(exif_model.row_count(), 0, "…and the expanded grid empties with it");
    assert!(exif_requested.borrow().contains(&1), "…while the parse for B is on its way");

    // (4) The parse lands (drain_exif caches + clears exif_built) → the panel fills with B's own data.
    exif_cache.borrow_mut().insert(1, rows("CamB"));
    exif_built.set(None);
    settle(1);
    assert_eq!(app.get_exif_brief().camera.as_str(), "CamB", "the landing fills the blank panel");

    // (5) GUARD RAIL: ordinary EXPANDED navigation is untouched. B → C (uncached) fires no mount
    //     edge, so the deliberate flicker-free stale-until-parsed window survives exactly as before.
    settle(2);
    assert_eq!(
        app.get_exif_brief().camera.as_str(),
        "CamB",
        "expanded A→B navigation must keep its documented stale-until-parsed window (NOT blanked)"
    );

    // (6) v0.8.95 (v0.8.94-audit V13): the fix's OTHER half — no SPURIOUS blank. Minimise, browse
    //     back to a shot that IS cached, expand: the edge fires and finds rows, so the panel fills
    //     from the cache with no blank frame in between.
    app.set_info_min(true);
    settle(0);
    app.set_info_min(false);
    settle(0);
    assert_eq!(
        app.get_exif_brief().camera.as_str(),
        "CamA",
        "expanding onto a CACHED shot must not blank — the blank is for a cache MISS only"
    );
    assert_eq!(exif_model.row_count(), 1, "…and its rows are back on screen");

    // (7) v0.8.95 (v0.8.94-audit V4): IMMERSIVE is a mount edge in both directions. Entering
    //     unmounts the panel (its mount gate carries `!immersive`), so the pipeline defers exactly
    //     as it does behind the stub — no request, no retry budget spent, nothing built.
    app.set_immersive(true);
    settle(3);
    assert!(
        !exif_requested.borrow().contains(&3),
        "immersive unmounts the panel: navigation there must request nothing (ruling 5's rationale)"
    );
    //     …and LEAVING immersive REMOUNTS it with no field change at all — the edge the two-field
    //     tracker could not see. On a shot with no parsed rows that is the same honest blank as an
    //     expand; before this the panel faded back in still wearing shot 0's camera.
    app.set_immersive(false);
    settle(3);
    assert_eq!(
        app.get_exif_brief().camera.as_str(),
        "",
        "the immersive-exit remount must blank an uncached shot, not restore the last-built one"
    );
    assert_eq!(exif_model.row_count(), 0, "…grid too");
    assert!(exif_requested.borrow().contains(&3), "…and the deferred parse goes out on the remount");

    // (8) v0.8.95-guard: step (6)'s MID-MOTION twin — the step that actually falsifies the
    //     cache-miss guard. Same walk (minimise → browse back to the cached shot A → expand), but
    //     every tick is a MOVING one, so the mount edge runs with no rebuild behind it to repaint
    //     what the edge wrote. That is production's shape whenever the user hits `i` (or the stub,
    //     or the Settings seg) while a nav key is still held: the blank sits above the settle gate,
    //     the rebuild inside it, so an unconditional blank would leave the panel empty for the rest
    //     of the motion plus SETTLE_MS (150 ms) — the flash the guard exists to prevent.
    settle(0); // remount on the cached shot A first: the panel is showing CamA again
    assert_eq!(app.get_exif_brief().camera.as_str(), "CamA", "…precondition for (8): A is up and warm");
    app.set_info_min(true);
    tick_moving(0);
    app.set_info_min(false);
    tick_moving(0);
    assert_eq!(
        app.get_exif_brief().camera.as_str(),
        "CamA",
        "expanding MID-MOTION onto a cached shot must NOT blank (no rebuild runs to hide a spurious one)"
    );
    assert_eq!(exif_model.row_count(), 1, "…and the grid keeps its rows through the mid-motion edge");
}

/// v0.8.95 (v0.8.94-audit V3/V12): the RAW/JPG panel's colour chip must not describe the PREVIOUS
/// shot. `shot_gamut` is written only by the fast-upload drain, while step_display puts the new
/// shot's own thumbnail on the stage the instant it is nav'd to — so on a cold volume there is a
/// real window where shot B's pixels sit beside shot A's "Adobe RGB → Display P3". v0.8.94's C3 fix
/// closed the tick-thread ICC read (CM-1.1) but left that window open, and shipped with NO coverage
/// at all: the only test touching this code path left `shot_gamut` empty, so the whole block was
/// dead in every test. Now: blank while the probe is out, the real reading when it lands, and ONE
/// build per (shot, output gamut, probe-landed) signature.
///
/// v0.8.96 (owner ruling 2026-07-26), steps (5)–(9): the blank has THREE causes. A shot in the
/// stage's permanent-failure / unsupported state can never have a probe land, so "Reading this
/// photo's colour space…" promises something that will never happen — it now reads "Colour space
/// unavailable for this photo." `unreadable` is a SIGNATURE term, not just a branch, so a shot that
/// transitions pending → failed re-fires the note exactly once (G3 memo discipline: no per-tick
/// rewrites), and a landed probe outranks the failure flags.
///
/// FALSIFIER (L28): drop `unreadable` from `cs_sig` (leaving only the branch) and step (6) fails —
/// the pending blank stays memoized and the note never updates when the shot fails. Drop the
/// `!gamut_known &&` from `unreadable` and step (9) fails — a real reading gets overwritten by
/// "unavailable". Widen the branch to fire without the failure flags and step (5) fails.
#[test]
fn colour_chip_blanks_until_the_gamut_probe_lands() {
    use std::cell::{Cell, RefCell};
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    let app = boot();
    let exif_model = std::rc::Rc::new(slint::VecModel::<ui::ExifRow>::default());
    app.set_exif_rows(exif_model.clone().into());
    let (exif_tx, _exif_rx) = channel::<(usize, u64, u8)>();
    let (dims_tx, _dims_rx) = channel::<(usize, u64)>();
    let (wb_tx, _wb_rx) = channel::<(usize, u64, std::path::PathBuf, bool)>();

    let last_motion = RefCell::new(Instant::now());
    let now = *last_motion.borrow() + Duration::from_secs(1); // settled (>= SETTLE_MS)
    let last_mounted = Cell::new(false); // the chip is NOT info-panel work — it runs with the panel off
    let exif_built: Cell<Option<(usize, bool, u32)>> = Cell::new(None);
    let cs_built: Cell<Option<crate::meta::ColorChipSignature>> = Cell::new(None); // v0.8.119 (Y68): + the settled-RAW-develop term
    let exif_cache: RefCell<HashMap<usize, Vec<(String, String)>>> = RefCell::new(HashMap::new());
    let exif_requested: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let exif_retry: RefCell<HashMap<usize, crate::photo_details::ExifRetry>> = RefCell::new(HashMap::new());
    let roi_src: RefCell<crate::roi::SourceDims> = RefCell::new(crate::roi::SourceDims::new());
    let dims_requested: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let wb_cache: RefCell<HashMap<usize, Option<u32>>> = RefCell::new(HashMap::new());
    let wb_requested: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    // Output gamut 2 = Display P3 (falcon_color::Gamut::from_i32) — a converting pair with Adobe RGB.
    let out: u32 = falcon_color::Gamut::DisplayP3.to_i32() as u32;
    let output_gamut = AtomicU32::new(out);
    let shot_gamut: RefCell<crate::meta::ShotGamuts> = RefCell::new(crate::meta::ShotGamuts::new());
    let rot = crate::RotState::new(true);

    let settle = |c: usize| {
        crate::photo_details::step_settle_exif(
            &app, c, now, true, 1, &[], &last_motion, &last_mounted, &exif_built, &cs_built,
            &exif_cache, &exif_requested, &exif_retry, &exif_tx, &roi_src, &dims_requested,
            &dims_tx, &wb_cache, &wb_requested, &wb_tx, &exif_model, &output_gamut, &shot_gamut,
            &rot, &crate::meta::FileGamuts::default(),
        )
    };

    // (1) Cold shot: the probe has not landed, so the chip claims NOTHING. (Not "sRGB", the property
    //     default — the point is that no reading is a reading, and the previous shot's is a lie.)
    app.set_cs_chip("Adobe RGB → Display P3".into()); // the PREVIOUS shot's reading, as it would be
    app.set_cs_converting(true);
    settle(1);
    assert_eq!(app.get_cs_chip().as_str(), "—", "no probe yet ⇒ the honest blank, not shot A's label");
    assert!(!app.get_cs_converting(), "…and nothing is claimed to be converting");
    assert_eq!(
        app.get_cs_note().as_str(),
        "Reading this photo's colour space…",
        "…and the hover note says what is actually happening"
    );
    assert_eq!(
        cs_built.get(),
        Some((1, out, None, false, false)),
        "the blank is memoized on its own signature (nothing failed — the probe is genuinely out)"
    );

    // (2) A second settle tick writes nothing new (the memo is the whole point — this runs at 60 Hz).
    app.set_cs_chip("SENTINEL".into());
    settle(1);
    assert_eq!(app.get_cs_chip().as_str(), "SENTINEL", "the blank is written ONCE, not every tick");

    // (3) The probe lands (the fast-upload drain inserts) → the real reading replaces the blank.
    shot_gamut.borrow_mut().insert(1, falcon_color::Gamut::AdobeRgb);
    settle(1);
    assert_eq!(app.get_cs_chip().as_str(), "Adobe RGB → Display P3", "the landing fills the chip");
    assert!(app.get_cs_converting(), "…in the accent/bold converting state");
    assert_eq!(
        app.get_cs_note().as_str(),
        "Converting Adobe RGB → Display P3 for display (your chosen output gamut). Make sure it \
         matches your monitor's mode.",
        "…and the hover note explains the conversion"
    );
    assert_eq!(cs_built.get(), Some((1, out, Some(falcon_color::Gamut::AdobeRgb), false, false)), "…under the landed signature");

    // (4) …once. A third settle is a no-op: one build per (shot, output gamut, probe-landed).
    app.set_cs_chip("SENTINEL".into());
    settle(1);
    assert_eq!(app.get_cs_chip().as_str(), "SENTINEL", "one build per signature, not one per tick");

    // ── v0.8.96 (owner ruling 2026-07-26): the THIRD state — a shot the pipeline has permanently
    //    given up on. "Reading this photo's colour space…" is a lie there: nothing is being read and
    //    nothing ever will be, and the stage is showing the failure placeholder, not a photo.
    //
    // (5) A DIFFERENT shot, still pending and NOT failed: the "Reading…" note is untouched. This is
    //     the control — if the new branch ever swallowed the pending case, it fails here first.
    settle(2);
    assert_eq!(app.get_cs_chip().as_str(), "—", "shot 2's probe is out ⇒ the honest blank");
    assert_eq!(
        app.get_cs_note().as_str(),
        "Reading this photo's colour space…",
        "a genuinely PENDING probe still says a read is under way"
    );
    assert_eq!(cs_built.get(), Some((2, out, None, false, false)), "…memoized as pending, not unreadable");

    // (6) The SAME shot transitions pending → permanently failed (the stage's placeholder card takes
    //     over). The note must re-fire ONCE with the honest unavailable message; the chip stays "—".
    app.set_cur_failed(true);
    settle(2);
    assert_eq!(app.get_cs_chip().as_str(), "—", "a failed shot still claims no colour space");
    assert!(!app.get_cs_converting(), "…and nothing is claimed to be converting");
    assert_eq!(
        app.get_cs_note().as_str(),
        "Colour space unavailable for this photo.",
        "the transition into the failure state re-fires the note, and it stops promising a read"
    );
    assert_eq!(cs_built.get(), Some((2, out, None, true, false)), "…under the unreadable signature");

    // (7) …ONCE. The G3 memo discipline holds for the new state too — no per-tick rewrites.
    app.set_cs_note("SENTINEL".into());
    settle(2);
    assert_eq!(app.get_cs_note().as_str(), "SENTINEL", "one build per signature, not one per tick");

    // (8) The statically-undecodable family (AVIF/JXL → `cur-unsupported`) is the same state and gets
    //     the same note — its probe can never land either.
    app.set_cur_failed(false);
    app.set_cur_unsupported(true);
    settle(3);
    assert_eq!(
        app.get_cs_note().as_str(),
        "Colour space unavailable for this photo.",
        "an unsupported format is unreadable for the same reason"
    );

    // (9) A LANDED probe wins over the failure flags — a shot whose gamut is known keeps its real
    //     reading whatever the tiers are doing now (the `!gamut_known` term, first in the guard).
    app.set_cur_failed(true);
    shot_gamut.borrow_mut().insert(3, falcon_color::Gamut::DisplayP3);
    settle(3);
    assert_eq!(app.get_cs_chip().as_str(), "Display P3", "a landed probe still reports its reading");
    assert_eq!(
        app.get_cs_note().as_str(),
        "Display P3 — shown directly (matches your output gamut).",
        "…with the matching note, not the unavailable one"
    );
    app.set_cur_failed(false);
    app.set_cur_unsupported(false);
}

/// v0.8.99 (R0b, PRE-EXISTING defect): an EMPTY launch must not mint a per-folder panel memory.
///
/// `panel_min_seen` is born `(false, false)`. Until v0.8.99 the boot-time reseed lived inside
/// main.rs' `if len0 > 0` block — the boot OPEN choke point. A plain / empty launch skips that block
/// entirely, and yet the settings apply a few hundred lines earlier may already have run the
/// old-schema info-panel migration (`if settings.info_min_boot { app.set_info_min(true) }`). So the
/// first tick observed live `(true, false)` against a seed of `(false, false)`, called the
/// difference a user arrangement, and banked it against `cur_dir` — which on an empty launch is
/// `boot.last_dir`, the REMEMBERED folder from a previous session. A folder the user has not opened,
/// let alone arranged, acquired a remembered panel layout (and burned a capped MRU slot) merely
/// because the app was launched with no photos and an old settings.json.
///
/// Drives the REAL boot seed (`photo_details::reseed_panel_min_seen_at_boot`) and the REAL recorder body
/// (`settings_quit::record_panel_min_toggle`) against a REAL MainWindow, wired as main.rs wires them.
///
/// FALSIFIER (L28): gate `reseed_panel_min_seen_at_boot`'s body on its `_had_photos` argument
/// (`if had_photos { reseed_panel_min_seen(..) }`) — i.e. re-create the `len0 > 0` shape the boot
/// had before v0.8.99 — and part (1)'s minted-slot rows fail. Make the body a no-op entirely and
/// part (1) fails the same way while part (3) additionally fails. Delete part (2)'s recorder call
/// and nothing fails — which is why part (2) is there: it proves the seed is not a mute button.
#[test]
fn an_empty_launch_mints_no_panel_memory() {
    use std::cell::{Cell, RefCell};
    let app = boot();
    app.set_info_view(crate::support::INFO_VIEW_STANDARD); // older settings without a view
    let pms = panel_seen();

    // The recorder's world for an empty launch: NO journal (nothing is open), so a bank shows up as
    // a capped settings-MRU slot for whatever `cur_dir` names.
    let attrs = RefCell::new(crate::support::FolderAttrs::default());
    let panel_lru = RefCell::new(Vec::<(String, String)>::new());
    let sel_gen = Cell::new(0u64);
    let remembered = "C:/Remembered"; // = boot.last_dir; cur_dir's empty-launch seed
    let observe = || {
        crate::settings_quit::record_panel_min_toggle(
            (app.get_info_min(), app.get_raw_min(), app.get_info_view()),
            10, // cap
            &pms,
            remembered,
            false, // no falcon_review_data.json in play — the MRU arm
            &attrs,
            &panel_lru,
            &sel_gen,
        );
    };
    let banked = || (panel_lru.borrow().clone(), attrs.borrow().panel_min, sel_gen.get());

    // ── (1) THE BUG: the boot settings apply runs the old-schema migration, nothing is opened, the
    //        first tick observes. Nothing may be banked.
    app.set_info_min(true); // main.rs: `if settings.info_min_boot { app.set_info_min(true) }`
    crate::photo_details::reseed_panel_min_seen_at_boot(&app, &pms, false); // len0 == 0 — the empty launch
    observe();
    assert_eq!(
        banked(),
        (vec![], None, 0),
        "an empty launch banked a panel memory for the REMEMBERED folder — a folder this session \
         never opened and the user never arranged"
    );
    assert_eq!(pms.get(), (true, false, crate::support::INFO_VIEW_STANDARD), "…because the seed took the migration's live pair as given");

    // ── (2) The seed is not a mute button: a genuine arrangement after boot still records.
    app.set_raw_min(true); // what the develop panel's own `−` TouchArea writes
    observe();
    assert_eq!(
        banked(),
        (vec![(remembered.to_string(), crate::support::encode_panel_min(true, true, crate::support::INFO_VIEW_STANDARD))], None, 0),
        "a real per-panel arrangement must still reach the memory (the MRU arm; `sel_gen` is the \
         journal arm's dirty signal and stays put here)"
    );

    // ── (3) …and a NORMAL boot is unchanged: the open choke point has already reseeded, so the new
    //        unconditional call is a byte-for-byte no-op on the path that always worked.
    panel_lru.borrow_mut().clear();
    sel_gen.set(0);
    crate::photo_details::apply_panels_open(&app, Some((true, false, crate::support::INFO_VIEW_STANDARD))); // the boot folder's remembered layout
    crate::photo_details::reseed_panel_min_seen(&app, &pms); // main.rs' in-block reseed (len0 > 0)
    let after_open = pms.get();
    crate::photo_details::reseed_panel_min_seen_at_boot(&app, &pms, true); // …then the v0.8.99 line
    assert_eq!(pms.get(), after_open, "the unconditional seed is idempotent after a real boot open");
    observe();
    assert_eq!(banked(), (vec![], None, 0), "a restored boot folder still banks nothing");
}

/// v0.8.116 (D-D, owner ruling) — THE EXIF PANEL'S OVERFLOW GRADIENT.
///
/// "Do the gradient if overflows for better consistency with settings panel". The expanded EXIF list
/// was the one scrolling surface in the app that cut a row in half at its clip edge with nothing to
/// say so; the Settings body, the Selection panel, the events panel and the welcome columns all wear
/// `PanelBottomFade`. This row pins the REUSE (the same component, positioned by the same expression)
/// and the OVERFLOW-ONLY condition — the input to `more`, since a gradient's opacity is not readable
/// from the element tree.
///
/// FALSIFIER (L28): mint a new gradient rectangle instead of instantiating `PanelBottomFade` and the
/// type-name count fails. Position it inside the Flickable (where it would scroll away with the
/// content) and the bottom-edge assertion fails. Bind `more: true` and the SHORT-LIST arm still
/// passes — which is why the row asserts the CLAMP instead: with the list hugging its content
/// (`viewport-height == height`, `viewport-y == 0`) the shipped expression is false by construction,
/// and that is the "never a permanent veil" half of the ruling. Move the fade out of the
/// FULL (`info-view == 2`) arm and the STANDARD count fails. (v0.8.138 / X3 renamed the state:
/// the bool became a three-valued `info-view`; this row's meaning is unchanged.)
///
/// v0.8.118 (V4): drop the call-site `height: min(28px, exflick.height)` and the SHORT-LIST fit rows
/// fail by the shortfall (~11px on one row) while the clamp row above them stays green — which is
/// exactly the half v0.8.117 closed and the half it did not.
#[test]
fn the_expanded_exif_list_wears_the_shared_overflow_fade() {
    let app = boot();
    app.set_motion_ui(false);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_info_view(crate::support::INFO_VIEW_FULL); // v0.8.138 (X3): was set_exif_expanded(true)
    let rows: Vec<ui::ExifRow> = (0..40)
        .map(|i| ui::ExifRow {
            k: slint::format!("Field {i}"),
            v: slint::format!("Value {i}"),
        })
        .collect();
    app.set_exif_rows(slint::ModelRc::new(slint::VecModel::from(rows)));
    hover(&app, 600.0, 300.0);

    let fades = || {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "PanelBottomFade")
            .collect::<Vec<_>>()
    };
    let flick = || {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "ExifRowsView::exflick")
            .next()
            .expect("the expanded EXIF list is mounted")
    };
    // Settings / Selection / events / welcome are all closed, so the EXIF fade is the only one up.
    let f = fades();
    assert_eq!(f.len(), 1, "exactly one PanelBottomFade — the EXIF list's, the SHARED component");
    let (fade, fl) = (&f[0], flick());
    assert_eq!(fade.absolute_position().x, fl.absolute_position().x, "the fade spans the scroll body");
    assert_eq!(fade.size().width, fl.size().width, "…exactly, not a hand-sized rectangle");
    assert!(
        (fade.absolute_position().y + fade.size().height
            - (fl.absolute_position().y + fl.size().height))
            .abs()
            < 0.01,
        "the fade sits ON the body's bottom edge (the Settings/Selection/events geometry verbatim)"
    );
    // v0.8.118 (V4): …at its full 28px, because THIS body is taller than that. The new call-site
    // `height: min(28px, exflick.height)` may only ever shrink the fade onto a SHORT list; on an
    // overflowing one the geometry is byte-identical to v0.8.117's.
    assert!(
        (fade.size().height - 28.0).abs() < 0.01,
        "an overflowing list wears the full 28px fade (got {}px)",
        fade.size().height
    );
    // OVERFLOW: 40 rows on an 800px window clamp the list to its `avail` budget, so content continues
    // below the clip edge — the state the gradient exists for.
    let avail = (app.get_stage_h() - 230.0).max(120.0);
    assert!(
        (fl.size().height - avail).abs() < 0.01,
        "40 EXIF rows must clamp the list to its stage budget ({avail}px, got {})",
        fl.size().height
    );

    // ── v0.8.117 (F7): THE CLAMP. `PanelBottomFade` is a fixed 28px tall and THIS Flickable can be
    // SHORTER than that — a single EXIF row is ~17px — so the raw `y + height − 28` goes NEGATIVE and
    // the gradient paints UP over the HRule and the filename header. `more` is false in that state, so
    // it sits at opacity 0; but the opacity ANIMATES (panels.slint), so a shot-to-shot change from an
    // overflowing list to a ≤1-row list fades a mis-placed 28px gradient out ACROSS the header for one
    // Theme.anim. The four sibling call sites are immune only because their Flickables are never that
    // short — an accident, not a rule.
    //
    // FALSIFIER (L28): drop the `max(0px, …)` and this fails by the shortfall (~11px on one row) while
    // every assertion above stays green, because they all run on a list that overflows.
    app.set_exif_rows(slint::ModelRc::new(slint::VecModel::from(vec![ui::ExifRow {
        k: "ISO".into(),
        v: "100".into(),
    }])));
    hover(&app, 600.0, 300.0);
    let (f1, fl1) = (fades(), flick());
    assert_eq!(f1.len(), 1, "the fade is still mounted on a one-row list (it is `more` that is false)");
    assert!(
        fl1.size().height < 28.0,
        "a one-row EXIF list must be shorter than the 28px fade ({}px) — the case the clamp is for",
        fl1.size().height
    );
    assert!(
        f1[0].absolute_position().y >= fl1.absolute_position().y - 0.01,
        "the fade must never sit ABOVE the scroll body it belongs to (fade y {}, body y {}) — \
         unclamped it paints over the HRule and the filename header",
        f1[0].absolute_position().y,
        fl1.absolute_position().y
    );
    // ── v0.8.118 (V4): …AND IT MUST FIT. The clamp fixed the SIGN, not the SIZE: at a hard 28px
    // the gradient still hung ~11px past the wrapper's BOTTOM on a one-row list, onto the HRule and
    // the cull row — v0.8.117 moved the spill from the header to the later siblings (which paint
    // over most of it) rather than removing it, while its comment claimed the fade was "at the top
    // of" the short list. Sizing it at the call site is what makes that sentence true.
    assert!(
        f1[0].size().height <= fl1.size().height + 0.01,
        "the fade may never be TALLER than the body it belongs to (fade {}px, body {}px)",
        f1[0].size().height,
        fl1.size().height
    );
    assert!(
        f1[0].absolute_position().y + f1[0].size().height
            <= fl1.absolute_position().y + fl1.size().height + 0.01,
        "…so the whole gradient sits INSIDE the wrapper (fade bottom {}, body bottom {}) — unsized \
         it overhangs downward onto the HRule and the cull row",
        f1[0].absolute_position().y + f1[0].size().height,
        fl1.absolute_position().y + fl1.size().height
    );
    // …and back to the overflowing list for the rest of the row.
    let rows40: Vec<ui::ExifRow> = (0..40)
        .map(|i| ui::ExifRow { k: slint::format!("Field {i}"), v: slint::format!("Value {i}") })
        .collect();
    app.set_exif_rows(slint::ModelRc::new(slint::VecModel::from(rows40)));
    hover(&app, 600.0, 300.0);

    // NO VEIL: a tall window fits the whole list, the body hugs its content, and the shipped `more`
    // expression (viewport-height + viewport-y > height) is false by construction.
    app.window().set_size(slint::LogicalSize::new(1200.0, 2400.0));
    hover(&app, 600.0, 300.0);
    let (fl2, avail2) = (flick(), (app.get_stage_h() - 230.0).max(120.0));
    assert!(
        fl2.size().height < avail2 - 1.0,
        "on a tall window the list hugs its content ({} < {avail2}) — nothing continues below, so \
         the gradient is off",
        fl2.size().height
    );

    // …and it is scoped to the EXPANDED arm: the folded 5×3 brief never clips.
    app.set_info_view(crate::support::INFO_VIEW_STANDARD); // v0.8.138 (X3): was set_exif_expanded(false)
    hover(&app, 600.0, 300.0);
    assert_eq!(fades().len(), 0, "the folded EXIF brief scrolls nothing and wears no fade");
}

/// v0.8.121 (Round-B fix F23b = audit A16): the Y68 colour-chip arm that had zero coverage. The
/// v0.8.119 tests were widened to a 5-tuple and every row padded the new term with `false`, because
/// every driver passed an EMPTY `&[Shot]` slice — so `raw_develop` was false on every row and the
/// `if raw_develop { Gamut::Srgb }` swap, the behaviourally load-bearing half, never executed.
///
/// The fact it guards: the fast tier is ALWAYS the JPG, but a SETTLED frame in RAW mode is a rawler
/// develop, which is sRGB — so on an Adobe-RGB-tagged RAW+JPG pair the chip used to claim
/// "Adobe RGB → Display P3" over an sRGB develop, a wrong claim on the colour-judgement surface.
///
/// FALSIFIER (L28): delete the `if raw_develop { Gamut::Srgb } else { … }` swap in
/// `step_settle_exif` (`photo_details.rs`) and block 2 reddens; drop `raw_develop` from `cs_sig` and block 2
/// reddens too (the memo would never re-fire on the mode change).
#[test]
fn the_colour_chip_names_the_settled_raw_develops_space() {
    use std::cell::{Cell, RefCell};
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    let app = boot();
    let exif_model = std::rc::Rc::new(slint::VecModel::<ui::ExifRow>::default());
    app.set_exif_rows(exif_model.clone().into());
    let (exif_tx, _exif_rx) = channel::<(usize, u64, u8)>();
    let (dims_tx, _dims_rx) = channel::<(usize, u64)>();
    let (wb_tx, _wb_rx) = channel::<(usize, u64, std::path::PathBuf, bool)>();

    let last_motion = RefCell::new(Instant::now());
    let now = *last_motion.borrow() + Duration::from_secs(1); // settled
    let last_mounted = Cell::new(false);
    let exif_built: Cell<Option<(usize, bool, u32)>> = Cell::new(None);
    let cs_built: Cell<Option<crate::meta::ColorChipSignature>> = Cell::new(None);
    let exif_cache: RefCell<HashMap<usize, Vec<(String, String)>>> = RefCell::new(HashMap::new());
    let exif_requested: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let exif_retry: RefCell<HashMap<usize, crate::photo_details::ExifRetry>> = RefCell::new(HashMap::new());
    let roi_src: RefCell<crate::roi::SourceDims> = RefCell::new(crate::roi::SourceDims::new());
    let dims_requested: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let wb_cache: RefCell<HashMap<usize, Option<u32>>> = RefCell::new(HashMap::new());
    let wb_requested: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    let out: u32 = falcon_color::Gamut::DisplayP3.to_i32() as u32;
    let output_gamut = AtomicU32::new(out);
    let shot_gamut: RefCell<crate::meta::ShotGamuts> = RefCell::new(crate::meta::ShotGamuts::new());
    let rot = crate::RotState::new(true);
    let file_gamuts=crate::meta::FileGamuts::default();

    // THE MISSING INGREDIENT: a REAL shot row, with a RAW sibling.
    let shots = vec![falcon_decode::Shot {
        id: 0,
        name: "HWU_7781".to_string(),
        has_raw: true,
        has_jpg: true,
        raw: None,
        jpg: None,
        kind: falcon_decode::SrcKind::Jpeg,
        cloud_placeholder: false,
        sniffed: None,
    }];
    let settle = |c: usize| {
        crate::photo_details::step_settle_exif(
            &app, c, now, true, 1, &shots, &last_motion, &last_mounted, &exif_built, &cs_built,
            &exif_cache, &exif_requested, &exif_retry, &exif_tx, &roi_src, &dims_requested,
            &dims_tx, &wb_cache, &wb_requested, &wb_tx, &exif_model, &output_gamut, &shot_gamut,
            &rot, &file_gamuts,
        )
    };

    // ── (1) NOT developing RAW: the probe's own reading is the source, exactly as before ──
    shot_gamut.borrow_mut().insert(0, falcon_color::Gamut::AdobeRgb);
    app.set_raw_mode(false);
    app.set_detail_live(false);
    settle(0);
    assert_eq!(
        app.get_cs_chip().as_str(),
        "Adobe RGB → Display P3",
        "the fast tier IS the JPG, so its tagged gamut is what is on the stage"
    );
    assert_eq!(cs_built.get(), Some((0, out, Some(falcon_color::Gamut::AdobeRgb), false, false)), "…memoized with raw-develop OFF");

    // ── (2) THE Y68 ARM: RAW mode + a settled full-res frame = a rawler develop, which is sRGB ──
    app.set_raw_mode(true);
    app.set_detail_live(true);
    settle(0);
    assert_eq!(
        cs_built.get(),
        Some((0, out, Some(falcon_color::Gamut::Srgb), false, true)),
        "the signature carries the develop state, so the chip re-fires on the mode change"
    );
    assert_eq!(
        app.get_cs_chip().as_str(),
        "sRGB → Display P3",
        "the frame under judgement is the develop — the chip must name ITS space, not the JPG's"
    );
    assert!(app.get_cs_converting(), "…and sRGB → Display P3 really is a conversion");

    // ── (3) leaving RAW mode puts the JPG's own reading back ──
    app.set_raw_mode(false);
    settle(0);
    assert_eq!(app.get_cs_chip().as_str(), "Adobe RGB → Display P3", "…and back again");

    // A successful RAW develop is sRGB even if no fast image was ever uploaded.
    shot_gamut.borrow_mut().clear();
    app.set_raw_mode(true); app.set_detail_live(true);
    settle(0);
    assert_eq!(app.get_cs_chip().as_str(),"sRGB → Display P3");
    // HEIC and other finished detail paths publish independently of the fast cache.
    app.set_raw_mode(false);
    file_gamuts.note_at(1,0,falcon_color::Gamut::DisplayP3);
    settle(0);
    assert_eq!(app.get_cs_chip().as_str(),"Display P3");
    // A late authoritative source changes the reading even though it was already known.
    file_gamuts.note_at(1,0,falcon_color::Gamut::AdobeRgb);
    settle(0);
    assert_eq!(app.get_cs_chip().as_str(),"Adobe RGB → Display P3");
}

/// v0.8.133 (C.4 iii, ledger L5) - **THE EXIF CULL ROW FITS AT EVERY SELECTION SIZE.**
///
/// While armed the two buttons carry counted, directed labels, and until v0.8.136 the row's budget
/// was a fixed 276px (the 308px EXIF panel minus its 2x16px padding). v0.8.132's children totalled
/// 275px with hard 70/86px buttons - one pixel of slack - so the first three-digit selection would
/// have pushed the five stars off the glass with nothing to stop it: this row sets no elide and no
/// ancestor of it clips. The widths hug their labels above the old literals as floors.
///
/// The label set is the WIDEST the row has: the CLEAR verbs ("Unflag", "Un-reject"), which are
/// longer than the set verbs, at each count in the ladder. Composed through the shipped producer,
/// never a copy of it.
///
/// ── v0.8.136 (V1, owner report) — THE BUDGET IS NO LONGER A CONSTANT, so this row stops asserting
/// one. v0.8.133 solved the overflow by FOLDING the row onto two lines; the owner's answer is
/// "make the width of the panel adapt to these buttons", and the panel now binds its width to the
/// row's published `line1-need`. Two consequences land here and both are inverted rather than
/// loosened:
///  (a) the row's width is `max(276, need)` — asserted against the need computed from the SHIPPED
///      button widths, so it is still a measurement and not a re-typed number;
///  (b) the armed row is ONE LINE at every count in the ladder, which is the exact opposite of what
///      v0.8.135 pinned here. The wrap survives as a safety for a panel that CANNOT grow (a stage
///      too narrow for the need); `the_exif_panel_widens_to_fit_its_armed_row` drives that state
///      and pins the fold there, where it now belongs.
///
/// FALSIFIER (L28): revert the panel to `width: 308px` and block (a) reddens at every n>=1 (the row
/// stays 276 while the need is 326 and up) AND block (b) reddens with it (the row folds again).
///
/// v0.8.134 (R5) — THE SECOND FALSIFIER, AND ITS CLAIM IS THE MEASURED ONE. The doc promised that
/// restoring the hard `70px` / `86px` widths at the two call sites would redden this row, and it did
/// not: every assert then read the STAR CELL, whose width is a constant `5x19 + 4x3`. The line that
/// grows with `n` — the two counted buttons — was not measured at all. The block below adds it, and
/// the mutation reddens at **n=99**, on the label assert: "Unflag 99" is 55px wide inside a 70px
/// pill whose content also carries a 14px glyph and 8px of spacing, so it renders 5px past the
/// button's right edge onto the panel.
#[test]
fn the_exif_cull_row_fits_at_every_selection_size() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    for n in [1usize, 9, 99, 999, 9999] {
        app.set_count_selected(n as i32);
        // `sets == false` => the CLEAR verbs, which are the wider pair - the L5 "widest state" rule.
        app.set_bulk_flag_label(crate::support::bulk_btn_label("Flag", "Unflag", n, false).as_str().into());
        app.set_bulk_reject_label(crate::support::bulk_btn_label("Reject", "Un-reject", n, false).as_str().into());
        hover(&app, 700.0, 400.0);
        assert!(app.get_bulk_actions_armed(), "n={n}: the row is armed");
        let row = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cullrow")
            .next()
            .expect("the EXIF panel's cull row is mounted");
        let stars: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullStarCell::starbox")
            .filter(|e| e.size().width > 1.0)
            .collect();
        assert_eq!(stars.len(), 1, "exactly one cull row is mounted (the immersive card is not)");
        let (rp, rs) = (row.absolute_position(), row.size());
        let (sp, ss) = (stars[0].absolute_position(), stars[0].size());
        let btn1 = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullActionRow::flagbtn")
            .find(|e| e.size().width > 1.0)
            .expect("the flag button");
        let btn2 = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullActionRow::rejbtn")
            .find(|e| e.size().width > 1.0)
            .expect("the reject button");
        let (b1p, b1s) = (btn1.absolute_position(), btn1.size());

        // ── (a) THE BUDGET ADAPTS. `need` is recomputed from the shipped widths — the two hugging
        //     pills, the star CELL and the three 12px halo-separating gaps — so this asserts the
        //     RULE (`max(276, need)`), never a transcribed width.
        //     v0.8.137 (W2): the cell term is the PILL, not the cluster. The pill is the cell (it
        //     fills it exactly), and it is 2 x Theme.space-2 wider than the five stars because that
        //     padding is reserved in both states. Reading `ss` here — the cluster — is precisely the
        //     v0.8.134 R5 mistake of measuring the one thing in this row that does not change.
        let cell = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullStarCell::pill")
            .find(|e| e.size().width > 1.0)
            .expect("the star cell's pill");
        let need = b1s.width + btn2.size().width + cell.size().width + 3.0 * 12.0;
        assert!(
            (rs.width - need.max(276.0)).abs() < 1.0,
            "n={n}: the row's budget must be max(276, need={need}) — got {}",
            rs.width
        );
        assert!(need > 276.0, "n={n}: the armed need must exceed the old fixed budget, else (a) proves nothing");
        assert!(
            (cell.size().width - ss.width - 16.0).abs() < 0.51,
            "n={n}: the star cell is the cluster plus 2 x space-2 of pill padding (cell {}, cluster {})",
            cell.size().width,
            ss.width
        );

        // ── (b) ONE LINE. Compared at the MID-LINE, which is the row's own contract: every cell is
        //     26px tall and the HorizontalLayout centres them, so the 19px stars sit ~4px lower than
        //     the 26px pills by construction. Their centres are what "one line" means here.
        assert!(
            ((sp.y + ss.height / 2.0) - (b1p.y + b1s.height / 2.0)).abs() < 2.0,
            "n={n}: the armed row must be ONE line now (stars centred at {}, buttons at {})",
            sp.y + ss.height / 2.0,
            b1p.y + b1s.height / 2.0
        );
        assert!(
            sp.x + ss.width <= rp.x + rs.width + 0.51,
            "n={n}: the star cluster runs to {} but the row ends at {} - the row overflows the glass",
            sp.x + ss.width,
            rp.x + rs.width
        );
        assert!(sp.x >= rp.x, "n={n}: the stars never start left of the row");

        // ── v0.8.134 (R5): THE LINE THAT GROWS. ─────────────────────────────────────────────────
        // Two measurements, because the hugging width buys two different things:
        //  (i)  each button's LABEL stays inside its own pill. This is what `hug` is for, and it is
        //       exactly what the hard 70/86px literals break: `CullButton` sets no elide and nothing
        //       here clips, so at four digits the glyph and the count simply render outside the
        //       coloured rectangle, onto the panel. (MEASURED, not assumed: the inner `brow` is NOT
        //       the probe — a layout child of a Rectangle is sized to its parent, so `brow.size()`
        //       reads the pill width while its children spill either side of it. The Text is the
        //       thing that moves, so the Text is what this reads.)
        //  (ii) the button line's right edge stays inside the row — the L5 "widest state" question
        //       for line 1 itself.
        let btns: Vec<_> = ["CullActionRow::flagbtn", "CullActionRow::rejbtn"]
            .iter()
            .filter_map(|id| {
                i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id).find(|e| e.size().width > 1.0)
            })
            .collect();
        assert_eq!(btns.len(), 2, "n={n}: the armed row mounts both counted buttons");
        let labels = [
            crate::support::bulk_btn_label("Flag", "Unflag", n, false),
            crate::support::bulk_btn_label("Reject", "Un-reject", n, false),
        ];
        for (b, want) in btns.iter().zip(labels.iter()) {
            let (bp, bs) = (b.absolute_position(), b.size());
            // (ii) - the line, against the row.
            assert!(
                bp.x + bs.width <= rp.x + rs.width + 0.51,
                "n={n}: the button line runs to {} but the row ends at {} - line 1 overflows the glass",
                bp.x + bs.width,
                rp.x + rs.width
            );
            // (i) - the label, against its own pill. The SHIPPED string, from the producer.
            let texts: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "Text")
                .filter(|t| t.accessible_label().map(|s| s.to_string()).as_deref() == Some(want.as_str()))
                .collect();
            assert_eq!(texts.len(), 1, "n={n}: {want:?} is on screen exactly once");
            let (tp, ts) = (texts[0].absolute_position(), texts[0].size());
            assert!(
                tp.x >= bp.x - 0.51 && tp.x + ts.width <= bp.x + bs.width + 0.51,
                "n={n}: {want:?} is {}px wide and runs [{}, {}] while its {}px button spans [{}, {}] - \
                 the label is rendering outside the pill",
                ts.width,
                tp.x,
                tp.x + ts.width,
                bs.width,
                bp.x,
                bp.x + bs.width
            );
        }
    }
    // ── THE SINGLE-LINE STATE, which is the unarmed one - and which the 12px armed gap must not
    // cost anything. v0.8.136: four cells at 70 + 86 + 107 with three 4px gaps was 275px against a
    // fixed 276 — one pixel of slack, which is why a gap bump applied unconditionally would have run
    // the single-photo row off the glass to fix a halo problem it does not have (it casts none).
    //
    // v0.8.137 (W2) — AND THAT ONE PIXEL OF SLACK IS SPENT. The star cell now reserves the plural
    // pill's 2 x 8px flanks in BOTH states so arming cannot slide the stars, so the unarmed row
    // needs 70 + 86 + 123 + 3x4 = 291, and 291 + 32 = 323 > the 308px floor: THE FLOOR NO LONGER
    // BINDS AND THE RESTING PANEL IS 15px WIDER than v0.8.136's. That is a real, visible change to
    // the default state and it is asserted here as the rule (`need + 32`, measured) rather than
    // quietly loosened — the alternative was mount-gating the pill, which moves five stars every
    // time a selection appears, and the owner ruled that out by name.
    app.set_count_selected(0);
    hover(&app, 700.0, 400.0);
    assert!(!app.get_bulk_actions_armed(), "the row is back to single-photo");
    let row = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cullrow")
        .next()
        .expect("the EXIF panel's cull row is mounted");
    let stars = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullStarCell::starbox")
        .find(|e| e.size().width > 1.0)
        .expect("the single-photo star cell");
    let btn = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullActionRow::flagbtn")
        .find(|e| e.size().width > 1.0)
        .expect("the flag button");
    let (rp, rs) = (row.absolute_position(), row.size());
    let (sp, ss) = (stars.absolute_position(), stars.size());
    let (bp, bs) = (btn.absolute_position(), btn.size());
    let cell0 = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullStarCell::pill")
        .find(|e| e.size().width > 1.0)
        .expect("the star cell's pill is mounted UNARMED too — it is the cluster's padding");
    let btn2w = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullActionRow::rejbtn")
        .find(|e| e.size().width > 1.0)
        .expect("the reject button")
        .size()
        .width;
    let need0 = bs.width + btn2w + cell0.size().width + 3.0 * 4.0;
    assert!(
        (rs.width - need0).abs() < 1.0,
        "unarmed, the row's budget is its own measured need ({need0}) — got {}",
        rs.width
    );
    assert!(
        need0 > 276.0,
        "…and that need ({need0}) is now ABOVE the old 276 budget, which is why the 308px floor \
         stopped binding — if this ever drops back under 276 the floor is live again and the \
         resting panel's pin below must move back to 308"
    );
    assert!(
        ((sp.y + ss.height / 2.0) - (bp.y + bs.height / 2.0)).abs() < 2.0,
        "the unarmed row is ONE line (stars centred at {}, buttons at {})",
        sp.y + ss.height / 2.0,
        bp.y + bs.height / 2.0
    );
    assert!(
        sp.x + ss.width <= rp.x + rs.width + 0.51,
        "…and it still fits the glass: the stars run to {} against a row ending at {}",
        sp.x + ss.width,
        rp.x + rs.width
    );
}

/// v0.8.136 (V1, OWNER REPORT) — **THE EXIF PANEL IS AS WIDE AS THE ROW IT HOSTS.**
///
/// "the layout of the exif panel is still problematic, perhaps due to the slightly larger width the
/// numbers introduced, so make the width of the panel adapt to these buttons" (owner verbatim).
/// v0.8.133 measured the overflow correctly and answered it by folding the row; the owner's answer
/// is to widen the glass, and for THIS panel he is right — it floats, it is anchored to the stage's
/// bottom-right corner, and its `x` is solved FROM its width, so every pixel it grows it grows
/// leftward into open stage.
///
/// Four things are asserted, and the last two are the ones that make this a design and not a
/// binding:
///  (1) UNARMED IT DOES NOT MOVE. 308px exactly — the unarmed need is 275 and 275 + 2x16 = 307, so
///      the floor wins by a pixel and every pre-v0.8.136 screenshot still matches.
///  (2) ARMED it is `need + 2x16`, at four counts, with the need recomputed from the shipped widths.
///  (3) IT GROWS LEFTWARD. The right edge is pinned at `stage - 18` at every count; `x` decreases
///      monotonically as the labels lengthen. This is the property that makes widening safe at all,
///      and a `x: 18px` left-anchored panel would break it while every width assert stayed green.
///  (4) IT IS CAPPED, AND THE FOLD IS THE SAFETY UNDER THE CAP. `stage` clips (main_window.slint),
///      so a panel wider than the stage loses its left edge — labels and all. Driven here with a
///      pathological label rather than an unreachably narrow window: the panel stops at
///      `stage - 36` and the row's hand-split takes over, which is the one job the fold has left.
///
/// FALSIFIER (L28): revert to `width: 308px` and blocks 2 and 4 redden (the panel stays 308 while
/// its row needs 326+, and the pathological row stops folding because 276 < need was always true);
/// drop the `min(parent.width - 36px, …)` cap and block 4's cap row reddens by ~700px; drop the
/// `max(308px, …)` floor and block 1 reddens by 1px, which is exactly the slack v0.8.133 measured.
#[test]
fn the_exif_panel_widens_to_fit_its_armed_row() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    let panel = || {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::exifpanel")
            .next()
            .expect("the EXIF GlassPanel is mounted")
    };
    let cluster = || {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullStarCell::starbox")
            .find(|e| e.size().width > 1.0)
            .expect("the cull row's star cluster")
    };
    let pill = |id: &str| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .find(|e| e.size().width > 1.0)
            .unwrap_or_else(|| panic!("{id} is mounted"))
    };

    // ── (1) UNARMED: the need + its padding, and the 308px FLOOR NO LONGER BINDS. ──────────────
    // v0.8.136 pinned 308 here and called it byte-identical to every build before it. v0.8.137's
    // star pill reserves 2 x 8px of flank in both states (so arming cannot move the stars), which
    // lifts the unarmed need from 275 to 291 and the panel from 308 to 323. Asserted as the RULE
    // against the shipped widths, with the floor's own status asserted beside it — a pin of "323"
    // alone would go stale silently the next time a label or a token moves.
    app.set_count_selected(0);
    hover(&app, 700.0, 400.0);
    assert!(!app.get_bulk_actions_armed(), "no selection: the row is single-photo");
    let plain_w = panel().size().width;
    let need0 = pill("CullActionRow::flagbtn").size().width
        + pill("CullActionRow::rejbtn").size().width
        + pill("CullStarCell::pill").size().width
        + 3.0 * 4.0;
    assert!(
        (plain_w - (need0 + 32.0)).abs() < 0.51,
        "the unarmed panel is its row's need ({need0}) plus 2x16px of padding — got {plain_w}"
    );
    assert!(
        plain_w > 308.0,
        "…and it is now ABOVE the 308px floor ({plain_w}), which is the documented cost of \
         reserving the pill's padding while unarmed. If this ever falls back to 308 the floor is \
         binding again and the panel comment must say so."
    );
    let right_edge = panel().absolute_position().x + plain_w;

    // ── (2)+(3) ARMED: the width is the need, and the growth is leftward. ──────────────────────
    let mut last_x = f32::MAX;
    for n in [1usize, 99, 999, 9999] {
        app.set_count_selected(n as i32);
        app.set_bulk_flag_label(crate::support::bulk_btn_label("Flag", "Unflag", n, false).as_str().into());
        app.set_bulk_reject_label(crate::support::bulk_btn_label("Reject", "Un-reject", n, false).as_str().into());
        hover(&app, 700.0, 400.0);
        let need = pill("CullActionRow::flagbtn").size().width
            + pill("CullActionRow::rejbtn").size().width
            + pill("CullStarCell::pill").size().width // v0.8.137 (W2): the CELL, not the cluster
            + 3.0 * 12.0;
        let (pp, ps) = (panel().absolute_position(), panel().size());
        assert!(
            (ps.width - (need + 32.0)).abs() < 0.51,
            "n={n}: the panel must be the row's need ({need}) plus its own 2x16px padding — got {}",
            ps.width
        );
        assert!(ps.width > 308.0, "n={n}: …and that is genuinely wider than the old fixed panel");
        assert!(
            (pp.x + ps.width - right_edge).abs() < 0.51,
            "n={n}: the panel's RIGHT edge is anchored — it grew the wrong way (right edge {} vs {right_edge})",
            pp.x + ps.width
        );
        assert!(pp.x < last_x, "n={n}: a longer label must push the panel further left (x {} vs {last_x})", pp.x);
        last_x = pp.x;
    }

    // ── (4) THE CAP, and the fold under it. BOTH knobs are needed to reach this state, and saying
    // why is the point of the row: at the SUPPORTED MINIMUM window (560px wide — main_window.slint)
    // the stage still leaves ~490px of row budget, and the widest REAL label set, four digits of
    // "Un-reject 9999", needs 374. So the cap is unreachable by any real selection on any supported
    // window — which is the honest reading of "the wrap machinery stays only as a safety for absurd
    // widths". The absurd width is supplied directly, at the narrowest window, and the two
    // behaviours that matter under it are asserted: the panel stops at the glass, and the row folds
    // rather than running its stars off the panel.
    app.window().set_size(slint::LogicalSize::new(560.0, 800.0));
    app.set_count_selected(12);
    app.set_bulk_flag_label("Unflag every single one of the twelve photographs you selected".into());
    app.set_bulk_reject_label("Un-reject every single one of the twelve photographs you selected".into());
    hover(&app, 280.0, 400.0);
    let stage_w = app.get_stage_w();
    assert!(stage_w > 0.0, "the stage is measured");
    let (pp, ps) = (panel().absolute_position(), panel().size());
    assert!(
        ps.width <= stage_w - 36.0 + 0.51,
        "the panel must stop at the stage minus its 18px insets (panel {}, stage {stage_w}) — `stage` clips, \
         so anything wider loses its left edge and the labels with it",
        ps.width
    );
    assert!(pp.x >= 18.0 - 0.51, "…so its left edge stays on the glass (x {})", pp.x);
    // …and now the fold is doing the job it was kept for: line 1 genuinely cannot fit, so the stars
    // go to line 2 rather than off the panel.
    let (cp, cs) = (cluster().absolute_position(), cluster().size());
    let b1 = pill("CullActionRow::flagbtn");
    let (bp, bs) = (b1.absolute_position(), b1.size());
    assert!(
        cp.y >= bp.y + bs.height - 0.51,
        "under the cap the row must FOLD — the stars belong on line 2 (stars at y {}, buttons end at {})",
        cp.y,
        bp.y + bs.height
    );
    let row = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cullrow")
        .next()
        .expect("the cull row");
    assert!(
        cp.x + cs.width <= row.absolute_position().x + row.size().width + 0.51,
        "…and the folded stars are still inside the row"
    );
    app.set_count_selected(0);
    app.set_info_open(false);
}

/// v0.8.136 (V2, OWNER REPORT) — **AN ARMED CULL BUTTON STILL ANSWERS THE POINTER.**
///
/// v0.8.135 fixed "the armed row looks washed out" by resting the armed button on `fill-hover` —
/// the opaque flatten that used to be its HOVER state. Correct look, and it consumed the hover:
/// "after your fix these buttons now have no hover state when some photos are selected, which is
/// not what's supposed to happen" (owner verbatim). A control that would write to twelve
/// photographs is the last one allowed to go quiet under the pointer.
///
/// v0.8.136's step was the ON state's own `tone` plus a halo escalation `glow-select` ->
/// `glow-select-hi`.
///
/// v0.8.137 (W4) answered that with a SECOND ladder: armed rest `fill-hover`, armed hover
/// `*-armed-hover-flat` — the unarmed pair shifted one rung up.
///
/// ── v0.8.138 (X6), THE FOURTH AND COMPLETE STATEMENT. ───────────────────────────────────────────
/// The owner, having seen the shifted ladder: "the glow should not make the whole button brighter
/// or darker, simply just add the glow, and other parts should be the same in terms of hover and
/// styling." Shifted up IS brighter, so the shift is deleted. THE MODEL:
///
///   AN ARMED BUTTON DIFFERS FROM A NORMAL ONE BY EXACTLY TWO THINGS — THE HALO, AND THE LABEL.
///
///   unarmed:  rest `fill`             -> hover `fill-hover`
///   armed:    rest `fill-soft-flat`   -> hover `fill-hover`   (the SAME token, not a step above)
///
/// and `fill-soft-flat` is the OPAQUE FLATTEN of `fill` itself, so the armed rest is the same
/// rendered pixel as the normal rest on this button's guaranteed-solid host. The opacity is not a
/// visual state: it exists because a 55%-white halo renders BEHIND the face, and a translucent face
/// lets its core through and lifts the button — literally the "brighter" in the ruling.
/// Everything else — `solid`, the glyph tint, the label colour, the rim, the halo's constancy — is
/// already keyed on `on` or on `glow` alone, so there is no armed-specific styling branch left to
/// remove.
///
/// WHAT IS PINNABLE HERE, honestly: Slint exposes no fill or shadow readback and this rig renders
/// nothing, so the faces are not checked here. What IS measured live: that the pointer can arrive
/// at all, i.e. that the armed button's TouchArea is live and under the coordinates the row's own
/// geometry puts it at. The TOKENS' values are pinned elsewhere and properly —
/// `theme_design_table` carries the new pair as rows 44/45, and
/// `theme_tokens_transform_on_custom_profile` proves each is the flatten of the TRANSFORMED soft
/// tint at the SOFT alpha (not the soft-hover alpha, which is the near-miss that would put the
/// armed rest one hover step bright again).
///
/// FALSIFIER (L28): make the armed button `hit: false` and the live dispatch row reddens.
#[test]
fn an_armed_cull_button_still_answers_the_pointer() {

    // THE LIVE HALF: the pointer really can reach the armed pill. Its TouchArea is what produces
    // `has-hover` for the button's faces, so a click landing on the bulk dispatch is direct
    // evidence that the surface the hover needs is live, enabled, and where the row puts it.
    use i_slint_core::items::PointerEventButton;
    use std::cell::RefCell;
    use std::rc::Rc;
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_count_selected(12);
    app.set_bulk_flag_label(crate::support::bulk_btn_label("Flag", "Unflag", 12, true).as_str().into());
    app.set_bulk_reject_label(crate::support::bulk_btn_label("Reject", "Un-reject", 12, true).as_str().into());
    hover(&app, 700.0, 400.0);
    assert!(app.get_bulk_actions_armed(), "the row is armed");
    let marks: Rc<RefCell<Vec<i32>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let m = marks.clone();
        app.on_bulk_mark(move |k| m.borrow_mut().push(k));
    }
    let b = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "CullActionRow::flagbtn")
        .find(|e| e.size().width > 1.0)
        .expect("the armed flag pill");
    let (bp, bs) = (b.absolute_position(), b.size());
    let (cx, cy) = (bp.x + bs.width / 2.0, bp.y + bs.height / 2.0);
    hover(&app, cx, cy);
    click(&app, cx, cy, PointerEventButton::Left);
    assert_eq!(*marks.borrow(), vec![0], "the pointer reaches the armed pill's own TouchArea at its centre");
    app.set_count_selected(0);
    app.set_info_open(false);
}

/// v0.8.133 (C.3 / ledger L20) - **THE ROW SAYS THE DIRECTION IT WILL APPLY.**
///
/// A bare "Flag 4" over a set that is already entirely flagged states the opposite of what the press
/// does, and this row is the one bulk surface with no tile grid beside it to read the group's state
/// from. The verb is bound to the same `bulk_mark_sets` bit that decides the write.
///
/// FALSIFIER (L28): make `bulk_btn_label` ignore `sets` and the clear-direction block reddens.
#[test]
fn the_exif_row_label_says_the_direction_it_will_apply() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_count_selected(12);
    let labels = |app: &ui::MainWindow| -> Vec<String> {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(app, "Text")
            .filter_map(|t| t.accessible_label())
            .map(|s| s.to_string())
            .collect()
    };
    for (sets, want_flag, want_rej) in
        [(true, "Flag 12", "Reject 12"), (false, "Unflag 12", "Un-reject 12")]
    {
        app.set_bulk_flag_label(crate::support::bulk_btn_label("Flag", "Unflag", 12, sets).as_str().into());
        app.set_bulk_reject_label(crate::support::bulk_btn_label("Reject", "Un-reject", 12, sets).as_str().into());
        hover(&app, 700.0, 400.0);
        let ls = labels(&app);
        assert!(ls.iter().any(|s| s == want_flag), "sets={sets}: {want_flag:?} is on screen (saw {ls:?})");
        assert!(ls.iter().any(|s| s == want_rej), "sets={sets}: {want_rej:?} is on screen");
    }
    app.set_count_selected(0);
}

/// v0.8.133 (C.1) - **THE IMMERSIVE CULL CARD NEVER ARMS.**
///
/// `CullActionRow` mounts twice: the EXIF panel's row (which this wave arms) and the immersive
/// bottom-right cull card, which is single-view immersive only. It must stay single-photo: the
/// arming predicate is false in immersive at all, and live outside it.
///
/// FALSIFIER (L28): drop `!immersive` from `bulk-actions-armed` and the first assertion reddens.
#[test]
fn the_immersive_cull_card_never_arms() {
    let app = boot();
    app.set_count_selected(12);
    app.set_compare(false);
    app.set_immersive(true);
    assert!(!app.get_bulk_actions_armed(), "the explicit-surface predicate is dormant in immersive");
    app.set_immersive(false);
    assert!(app.get_bulk_actions_armed(), "...and live outside it - so the first assertion is measuring something");
    app.set_count_selected(0);
}

/// 5 October 2026 (Part 1, F1) — **THE IMMERSIVE CULL CARD IS AS WIDE AS ITS ROW, SO ITS STARS
/// ARE CENTRED.**
///
/// The card was a fixed 308px (276px of row after its 2x16px padding) on the reasoning that its
/// single-photo row "always" needed 275. v0.8.137 grew the star cell to 123px and the row to 291px,
/// and nothing re-derived the card: its stars ran 15px into the right padding — 16px of margin on
/// the left, 1px on the right — and no row measured the card, so it shipped that way. The card now
/// binds its width to the row's `line1-need` exactly as the EXIF panel does.
///
/// Asserted on the mounted card at a normal window: (1) it is the row's need (re-measured from the
/// shipped button and star-cell widths) plus 2x16px; (2) the row sits inside it with EQUAL margins,
/// the property the bug broke; (3) it stays right-anchored 18px from the stage edge.
///
/// FALSIFIER (L28): restore `width: 308px` on `cullcard` and blocks 1 and 2 redden (308 vs 323; a
/// 1px right margin against a 16px left one).
#[test]
fn the_immersive_cull_card_is_as_wide_as_its_row() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    // Motion off: under the testing backend no animation is driven, so the card's reveal (an
    // animated property when motion is on) would never mount it. See the backdrop-sampler test.
    app.set_motion_ui(false);
    app.set_count_selected(0);
    app.set_compare(false);
    app.set_info_open(false);
    app.set_info_revealed(false);
    app.set_immersive(true);
    app.set_chip_revealed(true);
    let one = |id: &str| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .find(|e| e.size().width > 1.0)
            .unwrap_or_else(|| panic!("{id} is mounted"))
    };
    let card = one("MainWindow::cullcard");
    let flag = one("CullActionRow::flagbtn");
    let rej = one("CullActionRow::rejbtn");
    let stars = one("CullStarCell::pill");
    let (cp, cs) = (card.absolute_position(), card.size());

    // (1) The need, re-measured from what shipped, plus the card's own padding.
    let need = flag.size().width + rej.size().width + stars.size().width + 3.0 * 4.0;
    assert!(
        (cs.width - (need + 32.0)).abs() < 0.51,
        "the card must be its row's need ({need}) plus 2x16px of padding — got {}",
        cs.width
    );

    // (2) Equal margins: the row starts 16px in from the card's left edge and the star cell ends
    // 16px in from its right edge.
    let left = flag.absolute_position().x - cp.x;
    let right = cp.x + cs.width - (stars.absolute_position().x + stars.size().width);
    assert!(
        (left - 16.0).abs() < 0.51 && (right - 16.0).abs() < 0.51,
        "the card's row must sit centred inside it — left margin {left}, right margin {right}"
    );

    // (3) Right-anchored: the card grows leftward from the stage's bottom-right corner.
    let stage_w = app.window().size().to_logical(app.window().scale_factor()).width;
    assert!(
        (cp.x + cs.width - (stage_w - 18.0)).abs() < 0.51,
        "the card's right edge must stay 18px from the stage edge — right edge {}, stage {stage_w}",
        cp.x + cs.width
    );
    app.set_immersive(false);
    app.set_chip_revealed(false);
}

/// v0.8.138 (X3, owner-designed) — **THE INFO PANEL'S FOURTH STATE, AND THE THREE PROMISES IT MADE.**
///
/// The owner designed a SIMPLE view: the immersive cull card's look (a filename row and the cull
/// row, nothing else) brought onto the normal stage. The state set becomes
/// stub · SIMPLE · STANDARD · FULL, and `exif-expanded` — a bool that could only ever say "the long
/// list or the short grid" — becomes `info-view`, an int over the SIZE ladder 0 < 1 < 2.
///
/// Three things were promised while adding it, and this row measures each:
///
///  (1) THE VIEWS ARE REALLY DISTINCT, and the header is the same three buttons in all of them.
///      "…" and the chevron and "−" are PERSISTENT (no `if`), which is both the L4 reading — a
///      control that is always there cannot surprise you by vanishing — and the rig reading: a
///      mount-gated header could not be probed in every state, because a conditional element stops
///      resolving under `find_by_element_id`. "…" is a toggle (the owner ruled it so: full goes back
///      to standard); the rig does not click the header, so its transitions are not checked here.
///
///  (2) THE i KEY IS UNTOUCHED, which is the promise with the most ways to go wrong. `info-view` is
///      ORTHOGONAL to `info-min`: the stub is still the (open, min) pair, `support::info_key_action`
///      is still closed over (open, min), and unfolding returns to WHATEVER VIEW WAS HELD. That is
///      the old promise ("re-opening returns to the view the user minimised from") now covering
///      three views instead of two, so it is checked from all three.
///
///  (3) Floating panels changes visibility and minimisation. Only the separate Info panel view
///      row changes the launch view.
///
/// The CullActionRow is deliberately NOT re-created per view: it is the same instance outside the
/// gated body, so bulk arming, the counted labels, the armed pill and the panel-width adaptation
/// all carry into simple with nothing forked. That is asserted as element identity + geometry.
///
/// FALSIFIER (L28), each named with what it reddens:
///  - Widen the standard arm's gate (`if root.info-view != 2 : GridLayout`) and block 1's
///    "SIMPLE carries no brief grid" row reddens — simple would grow the metadata back.
///  - Mount-gating "…" or the chevron (`if root.info-view != 2 : exbtn0 := IconBtn`) does not merely
///    redden this row, it FAILS TO COMPILE — the panel's hover-glass `hot` expression names both,
///    and Slint cannot resolve an id inside an `if`. The minus is the title row's dismiss button
///    (`infohdr`, `PanelHeader`; the clean-up's step 1.4 (g)), mounted by the row's fixed `mode` and
///    named in the panel's `hot` through the row's `hot`, so for it the runtime row above is the only
///    line.
///  - Reset the view in `apply_panels_write` (drop the `if let Some(v)` guard, or give any
///    `PanelsSegCell::writes()` a `view: Some(..)`) and block 3 reddens — a preference click would
///    throw away a simple or full arrangement.
///  - Have the stub restore force `info-view = 1` and block 2 reddens for two of the three views.
///  - Gate the cull row on the view (mount it inside the standard/full arms) and block 4 reddens on
///    the lookup, which is the fork the ruling forbids.
#[test]
fn the_info_panel_has_four_states_and_the_i_key_still_owns_only_one_axis() {
    use crate::support::{INFO_VIEW_FULL, INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD};

    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);

    let btn = |id: &str| crate::test_rig::find(&app, id).into_iter().find(|e| e.size().width > 1.0);
    let brief_cells = || {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "BriefCell")
            .filter(|e| e.size().width > 0.0)
            .count()
    };
    let full_list = || {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "ExifRowsView::exflick")
            .next()
            .is_some()
    };

    // ── (1) THREE DISTINCT VIEWS, ONE PERSISTENT HEADER. ──────────────────────────────────────
    for view in [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL] {
        app.set_info_view(view);
        hover(&app, 700.0, 400.0);
        for id in ["MainWindow::exbtn0", "MainWindow::exbtn1", "MainWindow::infohdr / PanelHeader::phclose"] {
            assert!(
                btn(id).is_some(),
                "view {view}: {id} must be mounted in EVERY view — the header is paint-toggled, \
                 never mount-gated"
            );
        }
        assert!(
            i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::exifpanel")
                .next()
                .is_some(),
            "view {view}: the panel itself is mounted in all three (info_expanded is unchanged)"
        );
    }
    // SIMPLE shows NO metadata: neither the standard brief grid nor the full list.
    app.set_info_view(INFO_VIEW_SIMPLE);
    hover(&app, 700.0, 400.0);
    assert_eq!(brief_cells(), 0, "SIMPLE carries no brief grid — it is filename + cull row only");
    assert!(!full_list(), "SIMPLE carries no EXIF list");
    // STANDARD shows the grid and not the list.
    app.set_info_view(INFO_VIEW_STANDARD);
    hover(&app, 700.0, 400.0);
    assert!(brief_cells() > 0, "STANDARD shows the compact brief grid");
    assert!(!full_list(), "STANDARD is not the long list");
    // FULL shows the list and not the grid.
    app.set_info_view(INFO_VIEW_FULL);
    hover(&app, 700.0, 400.0);
    assert!(full_list(), "FULL shows the scrolling EXIF list");
    assert_eq!(brief_cells(), 0, "FULL replaces the grid rather than stacking on it");

    // ── (2) THE i KEY OWNS `info-min` AND NOTHING ELSE — from all three views. ─────────────────
    let info_left = std::cell::Cell::new(0i32);
    let pms = panel_seen();
    for view in [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL] {
        app.set_info_view(view);
        app.set_info_min(false);
        crate::operation_notices::apply_info_key(&app, &info_left, &pms); // fold to the stub
        assert!(app.get_info_min(), "view {view}: the i key folds the panel");
        assert_eq!(
            app.get_info_view(),
            view,
            "view {view}: folding must not forget the view — that is the whole i-key promise"
        );
        crate::operation_notices::apply_info_key(&app, &info_left, &pms); // unfold
        assert!(!app.get_info_min(), "view {view}: the second press unfolds");
        assert_eq!(
            app.get_info_view(),
            view,
            "view {view}: the stub restores to the view you minimised FROM, all three of them"
        );
        assert!(app.get_info_open(), "view {view}: the i key never turns the panel off");
    }
    // …and the View-menu / context-menu row's title is a function of (open, min, raw-open) only, so
    // the new axis is invisible to it. Same string in all three views: semantics UNCHANGED.
    app.set_info_min(false);
    let titles: Vec<String> = [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL]
        .iter()
        .map(|v| {
            app.set_info_view(*v);
            app.get_info_cmd_title().to_string()
        })
        .collect();
    assert_eq!(
        titles,
        vec!["Minimise info panel"; 3],
        "the View row must not learn about the view axis — its ladder reads (open, min, raw-open)"
    );

    // ── (3) FLOATING PANELS LEAVES THE VIEW ALONE. ─────────────────────────────
    // The Settings seg moves the MIN flags; it must leave the view exactly where it found it.
    for cell in [0, 1, 2] {
        for view in [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL] {
            app.set_info_view(view);
            crate::photo_details::apply_panels_seg(&app, cell, &pms);
            assert_eq!(
                app.get_info_view(),
                view,
                "seg cell {cell} moved the info VIEW (from {view}) — a global preference click is \
                 not an instruction about how much EXIF to read"
            );
        }
    }
    // The recovery-from-Hidden likewise expands the panel without choosing a view for you.
    for view in [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL] {
        app.set_info_view(view);
        app.set_info_open(false);
        crate::photo_details::apply_panels_restore(&app, &pms);
        assert!(app.get_info_open() && !app.get_info_min(), "the recovery brings the panel back");
        assert_eq!(app.get_info_view(), view, "…in the view it was left in, not a chosen one");
    }

    // ── (4) THE CULL ROW IS ONE INSTANCE, CARRIED INTO SIMPLE UNFORKED. ───────────────────────
    // Same element id in every view, same width, and the panel still sizes itself from its need —
    // which is what makes bulk arming, the counted labels and the armed pill work in simple for
    // free rather than by a second implementation.
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_count_selected(12);
    app.set_bulk_flag_label(crate::support::bulk_btn_label("Flag", "Unflag", 12, true).as_str().into());
    app.set_bulk_reject_label(
        crate::support::bulk_btn_label("Reject", "Un-reject", 12, true).as_str().into(),
    );
    let mut row_w = Vec::new();
    let mut panel_w = Vec::new();
    for view in [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL] {
        app.set_info_view(view);
        hover(&app, 700.0, 400.0);
        let row = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::cullrow")
            .next()
            .unwrap_or_else(|| panic!("view {view}: the cull row must be the SAME instance, always mounted"));
        let panel =
            i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::exifpanel")
                .next()
                .expect("the panel");
        assert!(app.get_bulk_actions_armed(), "view {view}: arming carries over — the row is not forked");
        row_w.push(row.size().width);
        panel_w.push(panel.size().width);
    }
    assert!(
        (row_w[0] - row_w[1]).abs() < 0.51 && (row_w[1] - row_w[2]).abs() < 0.51,
        "the cull row is the same width in all three views (got {row_w:?}) — one component, one need"
    );
    assert!(
        (panel_w[0] - panel_w[1]).abs() < 0.51 && (panel_w[1] - panel_w[2]).abs() < 0.51,
        "…and the panel's armed width binding follows it into simple unchanged (got {panel_w:?})"
    );
    // SIMPLE really is the SHORTER panel — the two-row hug the owner designed, not a standard panel
    // with its middle painted out. Measured as height, which is the property he will see.
    let heights: Vec<f32> = [INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL]
        .iter()
        .map(|v| {
            app.set_info_view(*v);
            hover(&app, 700.0, 400.0);
            i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::exifpanel")
                .next()
                .expect("the panel")
                .size()
                .height
        })
        .collect();
    assert!(
        heights[0] < heights[1],
        "SIMPLE must hug its two rows and be SHORTER than STANDARD (got {heights:?})"
    );
    app.set_count_selected(0);
    app.set_info_view(INFO_VIEW_STANDARD);
}

/// v0.8.138 (X3) — **A FOLDER REOPENS IN THE EXACT VIEW YOU LEFT, AND AN OLD RECORD STILL MEANS
/// WHAT IT ALWAYS MEANT.**
///
/// The per-folder memory (v0.8.89) carried the two panel MIN flags. It never carried the info view,
/// because until this release there was nothing worth carrying — `exif-expanded` was born false and
/// was never persisted, so every folder reopened in STANDARD by construction. Adding SIMPLE makes
/// the view a real arrangement, so the record grows to hold it.
///
/// THE COMPAT CONTRACT, which is the load-bearing half: the settings-MRU token grows from 2 chars to
/// 3 by APPENDING, and the sidecar gains a NEW KEY (`info_view`). Both old shapes therefore keep
/// their old meaning with no migration and no stored byte rewritten — a 2-char token and a sidecar
/// without the key both read as STANDARD, which is what they described.
///
/// This row drives the RECORDER and the RESOLVER end to end, which the pure-function rows in
/// photo_details_model_tests.rs cannot: it proves a view-only change (nothing else moved) is seen as an arrangement
/// and banked, and that reopening applies it.
///
/// FALSIFIER (L28):
///  - Drop `app.get_info_view()` from `reseed_panel_min_seen` and the "a reseed is invisible" row
///    reddens — the next tick would bank a change the user never made.
///  - Drop it from the recorder's observed triple (settings_quit.rs' `record_panel_min_toggle` call in `step_persistence`) and the
///    view-only-change row reddens: shrinking to simple would never be remembered.
///  - Make `decode_panel_min` reject 2-char tokens and the legacy row reddens with the folder
///    forgetting its layout entirely.
#[test]
fn the_folder_memory_remembers_the_view_and_reads_old_records_unchanged() {
    use crate::support::{
        decode_panel_min, encode_panel_min, resolve_panel_min, FolderAttrs, INFO_VIEW_FULL,
        INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD,
    };

    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_info_view(INFO_VIEW_STANDARD);

    let attrs = std::cell::RefCell::new(FolderAttrs::default());
    let panel_lru = std::cell::RefCell::new(Vec::<(String, String)>::new());
    let sel_gen = std::cell::Cell::new(0u64);
    let pms = panel_seen();
    let observe = || {
        crate::settings_quit::record_panel_min_toggle(
            (app.get_info_min(), app.get_raw_min(), app.get_info_view()),
            10, // cap
            &pms,
            "C:/Shoot",
            false, // MRU folder (no sidecar) — the token path
            &attrs,
            &panel_lru,
            &sel_gen,
        );
    };

    // Seed the recorder at the state a folder open would have left it in.
    crate::photo_details::reseed_panel_min_seen(&app, &pms);
    observe();
    assert!(panel_lru.borrow().is_empty(), "precondition: nothing arranged yet");

    // ── A VIEW-ONLY ARRANGEMENT IS AN ARRANGEMENT. The user takes the panel down to SIMPLE with the
    //    panel's own down arrow; no min flag moves. Before X3 the recorder could not see this at all.
    app.set_info_view(INFO_VIEW_SIMPLE);
    observe();
    assert_eq!(
        crate::support::lru_get(&panel_lru.borrow(), "C:/Shoot"),
        Some(encode_panel_min(false, false, INFO_VIEW_SIMPLE)),
        "shrinking to SIMPLE is a per-panel arrangement and must be banked"
    );
    assert_eq!(
        decode_panel_min(&encode_panel_min(false, false, INFO_VIEW_SIMPLE)),
        Some((false, false, INFO_VIEW_SIMPLE)),
        "…and the token round-trips"
    );

    // ── AND IT COMES BACK. A folder open resolves the record and applies it, view and all.
    app.set_info_view(INFO_VIEW_FULL); // something else entirely, as a different folder would leave it
    let mem = resolve_panel_min(None, &panel_lru.borrow(), "C:/Shoot", 10);
    assert_eq!(mem, Some((false, false, INFO_VIEW_SIMPLE)), "the resolver reads the view back");
    crate::photo_details::apply_panels_open(&app, mem);
    assert_eq!(app.get_info_view(), INFO_VIEW_SIMPLE, "reopening lands in the remembered view");
    assert!(app.get_info_open() && !app.get_info_min(), "…and visible, as a remembered folder always is");

    // ── A RESEED IS INVISIBLE. The open above wrote the view; reseeding must make that write
    //    unobservable, or the very next tick banks a "change" the user did not make.
    //
    //    THE LRU IS CLEARED FIRST, and that is not tidiness — it is what makes this row able to
    //    fail. Left populated, the entry the recorder would WRONGLY re-mint here happens to carry
    //    the same token the arrangement above already banked, so "the value did not change" is true
    //    whether or not the reseed covered the view axis. Cleared, the only way an entry can exist
    //    after `observe()` is the bug: a folder open banking itself as an arrangement.
    panel_lru.borrow_mut().clear();
    crate::photo_details::reseed_panel_min_seen(&app, &pms);
    observe();
    assert!(
        panel_lru.borrow().is_empty(),
        "a folder open is not an arrangement — the reseed must cover the VIEW axis too, or the \
         next tick mints a memory for a folder the user has not arranged (got {:?})",
        panel_lru.borrow()
    );

    // ── THE LEGACY RECORD. A v0.8.89..v0.8.137 settings.json carries 2-char tokens; they must keep
    //    meaning exactly what they meant, which is the two min flags and the STANDARD view.
    panel_lru.borrow_mut().clear();
    panel_lru.borrow_mut().push(("C:/Old".to_string(), "10".to_string()));
    let legacy = resolve_panel_min(None, &panel_lru.borrow(), "C:/Old", 10);
    assert_eq!(
        legacy,
        Some((true, false, INFO_VIEW_STANDARD)),
        "an old 2-char token: info minimised, develop open, STANDARD view — its old meaning exactly"
    );
    app.set_info_view(INFO_VIEW_SIMPLE);
    crate::photo_details::apply_panels_open(&app, legacy);
    assert_eq!(
        app.get_info_view(),
        INFO_VIEW_STANDARD,
        "a folder arranged before this release must NOT reopen in a view that did not exist then"
    );
    assert!(app.get_info_min(), "…and its recorded min flag is honoured unchanged");

    // ── NO MEMORY AT ALL leaves the view alone: an un-arranged folder inherits what you were
    //    already reading in, which is what it did before the view was remembered.
    app.set_info_min(false);
    app.set_info_view(INFO_VIEW_FULL);
    crate::photo_details::apply_panels_open(&app, None);
    assert_eq!(
        app.get_info_view(),
        INFO_VIEW_FULL,
        "an un-arranged folder must not reset the view — `view: None` means LEAVE IT ALONE"
    );
    app.set_info_view(INFO_VIEW_STANDARD);
}

/// v0.8.159 (B2, OWNER RULING Q19) - **THE CLOSE-TRIGGER MATRIX'S "CLOSE NONE" ROWS.**
///
/// The ruling's matrix has four rows. Two of them are DELETIONS - folder change closes ALL, a
/// pinned photograph's deletion closes THAT panel - and both are decided by
/// `support::float_exif_reresolve`, which has its own differential unit rows. The other two are
/// ABSENCES: "entering/leaving compare and immersive close NONE". An absence cannot be unit-tested
/// (there is no function to call), so it is tested HERE, where the four mode edges can actually be
/// driven and the panels counted on the other side of each one.
///
/// This is also the row that proves the PLACEMENT decisions: window-rooted (so immersive, which
/// takes the title bar away, does not unmount them), above the docked panels, and BELOW the context
/// menus and modals.
///
/// FALSIFIER (L28): put the `for` inside the stage container (whose gate carries `!immersive` terms
/// on its panel children) or add any `compare`/`immersive` term to its mount, and block 1 reddens
/// on the first edge it touches. Delete the `if !root.modal-open` wrapper from the `for` (v0.8.160,
/// R1) and block 2's first assert reddens — that wrapper IS the z-order arbiter, because the mount
/// order this file can express cannot be reordered into one.
#[test]
fn the_floating_exif_panels_survive_every_mode_edge() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 950.0));
    app.set_immersive(false);
    app.set_compare(false);

    let panel = |name: &str, pinned: bool, x: f32, y: f32| ui::FloatExifPanel {
        name: name.into(),
        pinned,
        x,
        y,
        rows: slint::ModelRc::new(slint::VecModel::from(vec![
            ui::ExifRow { k: "Camera".into(), v: "Z 8".into() },
            ui::ExifRow { k: "ISO".into(), v: "400".into() },
        ])),
    };
    let two = || -> slint::ModelRc<ui::FloatExifPanel> {
        slint::ModelRc::new(slint::VecModel::from(vec![
            panel("DSC_0001.NEF", true, 300.0, 200.0),
            panel("DSC_0002.NEF", false, 500.0, 300.0),
        ]))
    };
    app.set_float_exif(two());
    hover(&app, 700.0, 500.0);

    let mounted = |a: &ui::MainWindow| -> usize {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(a, "FloatingExif").count()
    };
    assert_eq!(mounted(&app), 2, "premise: two panels in the model are two panels on screen");

    // ── (1) THE FOUR MODE EDGES CLOSE NOTHING. Each is driven in BOTH directions, because the
    //     ruling's row is about entering AND leaving.
    for (label, on) in [("compare enter", true), ("compare leave", false)] {
        app.set_compare(on);
        hover(&app, 700.0, 500.0);
        assert_eq!(mounted(&app), 2, "{label} closes NONE");
    }
    for (label, on) in [("immersive enter", true), ("immersive leave", false)] {
        app.set_immersive(on);
        hover(&app, 700.0, 500.0);
        assert_eq!(mounted(&app), 2, "{label} closes NONE - the panels float above immersive");
    }

    // ── (2) THE MODAL ARBITER (L14), v0.8.160 (R1/U1). The panels mount AFTER six of the seven
    //     modal-open terms, so "a sheet paints above them" was FALSE ON SCREEN: they painted over
    //     Settings / loading / confirm / the rotation reminder / export / welcome and stole their
    //     clicks. Reordering is unreachable (sel-open, export-running, the toast card and notif-open
    //     sit between the sheets), so the mount gate carries the arbiter instead: while ANY modal is
    //     open the panels are UNMOUNTED, and they come back intact when it closes. That is the
    //     z-order claim in the only form this rig can express - a count.
    app.set_settings_open(true);
    hover(&app, 700.0, 500.0);
    assert_eq!(mounted(&app), 0, "a modal UNMOUNTS the panels - modal means modal");
    app.set_settings_open(false);
    hover(&app, 700.0, 500.0);
    assert_eq!(mounted(&app), 2, "…and closing it brings both back");
    // …AT THEIR OWN POSITIONS AND WITH THEIR OWN PIN STATE. The model is Rust-side, so the unmount
    // cannot touch it; this is what proves the remount reads it rather than re-seeding anything.
    let mut geo: Vec<(f32, f32)> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "FloatingExif")
            .map(|e| (e.absolute_position().x, e.absolute_position().y))
            .collect();
    geo.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!((geo[0].0 - 300.0).abs() < 1.0 && (geo[0].1 - 200.0).abs() < 1.0, "panel 1 at {geo:?}");
    assert!((geo[1].0 - 500.0).abs() < 1.0 && (geo[1].1 - 300.0).abs() < 1.0, "panel 2 at {geo:?}");
    // The PIN survives too, read through the tip the pin publishes (v0.8.160 Y7): panel 1 was
    // opened pinned, panel 2 unpinned, and the two sentences are state-derived.
    let pins: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "FloatingExif::fxpin")
            .collect();
    assert_eq!(pins.len(), 2, "both remounted panels carry their pin control");
    let mut tips: Vec<String> = Vec::new();
    for p in &pins {
        let (px, py) = (p.absolute_position().x, p.absolute_position().y);
        let (pw, ph) = (p.size().width, p.size().height);
        hover(&app, px + pw / 2.0, py + ph / 2.0);
        tips.push(app.global::<ui::Tip>().get_text().to_string());
    }
    tips.sort();
    assert!(
        tips.iter().any(|t| t.starts_with("Pinned to this photo")),
        "the pinned panel still says it is pinned: {tips:?}"
    );
    assert!(
        tips.iter().any(|t| t.starts_with("Following the current photo")),
        "…and the unpinned one still says it is following: {tips:?}"
    );

    // ── (3) L23/L24, THE CLAMP: a panel dragged to (1000, 700) on a wide window must be pulled
    //     back inside a narrow one, WITHOUT its stored position changing (the model is the same
    //     object throughout - only the render re-solves). 1000 is INSIDE the wide window's range
    //     (1400 − 308 panel − 8 margin = 1084), so the first row measures the un-clamped case and
    //     the second measures the clamp, rather than both measuring the clamp.
    app.set_float_exif(slint::ModelRc::new(slint::VecModel::from(vec![panel(
        "FAR.NEF", true, 1000.0, 700.0,
    )])));
    hover(&app, 700.0, 500.0);
    let wide_x = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "FloatingExif")
        .next()
        .expect("the panel")
        .absolute_position()
        .x;
    assert!((wide_x - 1000.0).abs() < 1.0, "on a 1400px window it renders where it was dragged ({wide_x})");
    app.window().set_size(slint::LogicalSize::new(700.0, 500.0));
    hover(&app, 350.0, 250.0);
    let e = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "FloatingExif")
        .next()
        .expect("the panel is still mounted after the resize");
    let (px, py) = (e.absolute_position().x, e.absolute_position().y);
    let (pw, ph) = (e.size().width, e.size().height);
    assert!(px >= 0.0 && px + pw <= 700.0 + 0.5, "clamped inside the narrowed window: x {px} w {pw}");
    assert!(py >= 0.0 && py + ph <= 500.0 + 0.5, "…and inside it vertically: y {py} h {ph}");
    assert!(py >= 44.0, "…and never over the title bar (top-limit 52px, minus rounding): y {py}");

    app.set_float_exif(slint::ModelRc::new(slint::VecModel::from(Vec::<ui::FloatExifPanel>::new())));
}

/// v1.0.0-rc (queue item 33, §2 R1 — OWNER RULING 2.4a) — **THE VIEW IS A FLOOR, AND ONLY THE
/// SETTINGS ROW MOVES IT.**
///
/// The 08-12 review's F4-1. `build_settings` read `app.get_info_view()`, and
/// `photo_details::apply_panels_write` writes that property at every folder open carrying a remembered
/// layout — so opening a folder you had once read in Simple rewrote the GLOBAL launch default to
/// Simple about a second later, with nothing on screen to say so. The owner ruled (a): "the
/// Settings value is a FLOOR; folders keep their own memory."
///
/// Driven end to end on the REAL bodies, wired as main.rs wires them: the folder restore is
/// `photo_details::apply_panels_open` (the actual open choke point, which is what reaches
/// `apply_panels_write`), the seg is `photo_details::apply_info_view_seg` behind the DECLARED callback,
/// and the record is `support::build_settings` itself.
///
/// FALSIFIER (L28): give `build_settings` back its `info_view: app.get_info_view()` and block (1)
/// fails with `left: 0 right: 2`; delete the `reseed_panel_min_seen` line from
/// `apply_info_view_seg` and block (3) fails with a banked memory the user never arranged; give
/// `InfoView::from_index` a `_ => Some(Standard)` arm and block (4) fails on all three fields.
#[test]
fn the_settings_view_is_a_floor_only_the_settings_row_moves() {
    use crate::support::{INFO_VIEW_FULL, INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD};
    use std::collections::HashMap;

    let app = boot();
    let pms = panel_seen();
    let pref = std::rc::Rc::new(std::cell::Cell::new(INFO_VIEW_STANDARD));
    // The production wiring, byte for byte (photo_details.rs' `app.on_set_info_view_default`).
    let awz = app.as_weak();
    let p_seg = pms.clone();
    let ivp = pref.clone();
    app.on_set_info_view_default(move |cell| {
        if let Some(a) = awz.upgrade() {
            crate::photo_details::apply_info_view_seg(&a, cell, &p_seg, &ivp);
        }
    });

    let km: HashMap<String, String> = HashMap::new();
    let built = || {
        crate::support::build_settings(
            &app, false, true, &km, "", "", &[], &[], "", &[], &[],
            &std::collections::BTreeMap::new(), false, pref.get(),
        )
        .info_view
    };

    // ── (1) THE FLOOR. The preference says FULL; a folder open restores SIMPLE into the panel.
    pref.set(INFO_VIEW_FULL);
    app.set_info_view_default(INFO_VIEW_FULL);
    crate::photo_details::apply_panels_open(&app, Some((false, false, INFO_VIEW_SIMPLE)));
    assert_eq!(
        app.get_info_view(),
        INFO_VIEW_SIMPLE,
        "precondition: the folder's remembered view really reached the live panel"
    );
    assert_eq!(
        built(),
        INFO_VIEW_FULL,
        "a folder's remembered view must NOT become the launch default (F4-1) — the record \
         answers to the Settings row and to nothing else"
    );

    // ── (2) THE SEG MOVES IT, and applies to the open panel at once (owner Q2).
    app.invoke_set_info_view_default(INFO_VIEW_SIMPLE);
    assert_eq!(pref.get(), INFO_VIEW_SIMPLE, "the preference cell is what the click writes");
    assert_eq!(app.get_info_view_default(), INFO_VIEW_SIMPLE, "…the seg's own highlight follows");
    assert_eq!(app.get_info_view(), INFO_VIEW_SIMPLE, "…the panel on screen follows");
    assert_eq!(built(), INFO_VIEW_SIMPLE, "…and so does the record");

    // ── (3) THE CLICK IS NOT THE OPEN FOLDER'S ARRANGEMENT. `panel_min_seen` observes the VIEW
    //        as well (v0.8.138 X3), so without the reseed the very next tick banks a global
    //        preference click as this folder's own layout — the v0.8.98 rule, one axis over.
    let attrs = std::cell::RefCell::new(crate::support::FolderAttrs::default());
    let panel_lru = std::cell::RefCell::new(Vec::<(String, String)>::new());
    let sel_gen = std::cell::Cell::new(0u64);
    let observe = || {
        crate::settings_quit::record_panel_min_toggle(
            (app.get_info_min(), app.get_raw_min(), app.get_info_view()),
            10, // cap
            &pms,
            "C:/Folder",
            true, // journal folder — a bank shows up in the attrs plus a sel_gen bump
            &attrs,
            &panel_lru,
            &sel_gen,
        );
    };
    let banked = || (attrs.borrow().panel_min, sel_gen.get());
    crate::photo_details::reseed_panel_min_seen(&app, &pms); // the folder open that got us here
    observe();
    assert_eq!(banked(), (None, 0), "precondition: this folder has no memory yet");
    for cell in [INFO_VIEW_FULL, INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD, INFO_VIEW_FULL] {
        app.invoke_set_info_view_default(cell);
        observe();
        assert_eq!(
            banked(),
            (None, 0),
            "cell {cell}: a GLOBAL preference click banked a per-folder memory — the folder \
             behind the Settings sheet was never arranged by the user"
        );
    }

    // ── (4) AN INDEX THAT IS NOT A CELL WRITES NOTHING AT ALL — not the preference, not the
    //        highlight, not the panel.
    let before = (pref.get(), app.get_info_view_default(), app.get_info_view());
    for bad in [-1, 3, 7] {
        app.invoke_set_info_view_default(bad);
        assert_eq!(
            (pref.get(), app.get_info_view_default(), app.get_info_view()),
            before,
            "index {bad} is not a cell: a silent partial write of a preference is worse than \
             ignoring an impossible click"
        );
    }
}

/// v1.0.0-rc (queue item 33, §2 R2 — OWNER RULING 2.4a) — **THE PANEL'S OWN BUTTONS MOVE THE VIEW
/// AND THE FOLDER'S MEMORY, NEVER THE DEFAULT.**
///
/// The other half of the floor, and the half that makes it a floor rather than a mirror: the two
/// persisters now answer DIFFERENT questions, so this row asserts BOTH answers about one gesture.
/// The per-folder recorder must still see a view change (it is an arrangement — v0.8.138's whole
/// point) while the global record must not move at all.
///
/// HOW THE GESTURE IS DRIVEN, stated rather than implied: the arrow's expression is applied
/// THROUGH THE PROPERTY (`info-view = info-view == 0 ? 1 : 0`), the house pattern
/// `the_info_panel_has_four_states_and_the_i_key_still_owns_only_one_axis` uses for these two
/// one-expression handlers. The handlers' own text is not checked here.
///
/// FALSIFIER (L28): give `build_settings` back its `info_view: app.get_info_view()` and block (1)
/// fails; drop `app.get_info_view()` from `reseed_panel_min_seen` and block (2) still passes —
/// which is why block (2) asserts the recorder SEES this one.
#[test]
fn the_panels_own_buttons_move_the_view_and_never_the_default() {
    use crate::support::{INFO_VIEW_FULL, INFO_VIEW_SIMPLE, INFO_VIEW_STANDARD};
    use std::collections::HashMap;

    let app = boot();
    let pms = panel_seen();
    let pref = std::rc::Rc::new(std::cell::Cell::new(INFO_VIEW_FULL));
    app.set_info_view_default(INFO_VIEW_FULL);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_info_view(INFO_VIEW_STANDARD);

    let km: HashMap<String, String> = HashMap::new();
    let built = || {
        crate::support::build_settings(
            &app, false, true, &km, "", "", &[], &[], "", &[], &[],
            &std::collections::BTreeMap::new(), false, pref.get(),
        )
        .info_view
    };

    let attrs = std::cell::RefCell::new(crate::support::FolderAttrs::default());
    let panel_lru = std::cell::RefCell::new(Vec::<(String, String)>::new());
    let sel_gen = std::cell::Cell::new(0u64);
    let observe = || {
        crate::settings_quit::record_panel_min_toggle(
            (app.get_info_min(), app.get_raw_min(), app.get_info_view()),
            10,
            &pms,
            "C:/Shoot",
            true,
            &attrs,
            &panel_lru,
            &sel_gen,
        );
    };
    crate::photo_details::reseed_panel_min_seen(&app, &pms);
    observe();
    assert_eq!(attrs.borrow().panel_min, None, "precondition: nothing arranged yet");

    // ── (1) THE GESTURE: the panel's own down arrow, its shipped expression, applied to the
    //        property. STANDARD → SIMPLE.
    app.set_info_view(if app.get_info_view() == 0 { 1 } else { 0 });
    assert_eq!(app.get_info_view(), INFO_VIEW_SIMPLE, "precondition: the arrow took it to SIMPLE");
    assert_eq!(
        built(),
        INFO_VIEW_FULL,
        "the panel's own control must not touch the launch default — that is the ruling"
    );

    // ── (2) …AND THE PER-FOLDER RECORDER DOES SEE IT. The two persisters answer different
    //        questions now, and a row that only proved the global one would leave the feature
    //        half-tested: a view the folder forgets is the v0.8.138 regression, not a fix.
    observe();
    assert_eq!(
        attrs.borrow().panel_min,
        Some((false, false, INFO_VIEW_SIMPLE)),
        "shrinking the panel with its own arrow IS a per-panel arrangement and must be banked"
    );
    assert!(sel_gen.get() > 0, "…and the bank bumps the generation that gets it flushed");
}

#[test]
fn raw_selector_is_authoritative_and_no_raw_message_preserves_panel_geometry() {
    use std::{
        rc::Rc,
        sync::atomic::{AtomicBool, AtomicU64, Ordering},
    };
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400., 950.));
    app.set_welcome_open(false);
    app.set_empty_state(false);
    app.set_raw_open(true);
    app.set_raw_min(false);
    app.set_cur_has_raw(true);
    app.set_cur_has_finished(true);
    let raw = Rc::new(AtomicBool::new(false));
    let epoch = Rc::new(AtomicU64::new(1));
    let rot = Rc::new(crate::RotState::new(true));
    let (r, e, o, weak) = (raw.clone(), epoch.clone(), rot.clone(), app.as_weak());
    app.on_set_raw(move |on| {
        if let Some(a) = weak.upgrade() {
            crate::view::accept_raw_mode(&a, on, &r, &o, &e);
        }
    });
    let geometry = |id: &str| {
        let el = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .expect(id);
        (el.absolute_position(), el.size())
    };
    hover(&app, 700., 400.);
    let (_, paired_size) = geometry("MainWindow::rawpanel");
    let (pos, size) = geometry("MainWindow::rawseg");
    let tap = |fraction: f32| {
        click(
            &app,
            pos.x + size.width * fraction,
            pos.y + size.height / 2.,
            i_slint_core::items::PointerEventButton::Left,
        )
    };
    app.set_opening_photo(true);
    tap(0.75);
    assert!(!app.get_raw_mode() && !raw.load(Ordering::Relaxed));
    assert_eq!(epoch.load(Ordering::Relaxed), 1);
    // Even a direct callback cannot split UI and engine while discovery is gated.
    app.invoke_set_raw(true);
    assert!(!app.get_raw_mode() && !raw.load(Ordering::Relaxed));
    app.set_opening_photo(false);
    tap(0.75);
    assert!(app.get_raw_mode() && raw.load(Ordering::Relaxed) && rot.raw_mode.get());
    assert_eq!(epoch.load(Ordering::Relaxed), 2);
    tap(0.75);
    assert_eq!(
        epoch.load(Ordering::Relaxed),
        2,
        "same selection must not drop valid caches"
    );
    tap(0.25);
    assert!(!app.get_raw_mode() && !raw.load(Ordering::Relaxed) && !rot.raw_mode.get());
    assert_eq!(epoch.load(Ordering::Relaxed), 3);
    app.set_cur_has_raw(false);
    hover(&app, 700., 400.);
    let (_, no_raw_size) = geometry("MainWindow::rawpanel");
    assert_eq!(
        paired_size, no_raw_size,
        "no extra message row on finished-only files"
    );
    let (_, box_size) = geometry("MainWindow::no-raw");
    assert_eq!(box_size.height, 26.);
    tap(0.75);
    assert!(
        !raw.load(Ordering::Relaxed),
        "the no-RAW message has no toggle action"
    );
    app.set_cur_has_raw(true);
    app.set_cur_has_finished(false);
    hover(&app, 700., 400.);
    assert_eq!(
        geometry("MainWindow::rawpanel").1,
        paired_size,
        "RAW-only keeps Preview/RAW in the same slot"
    );
    let texts: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "Text")
            .filter_map(|el| el.accessible_label())
            .map(|s| s.to_string())
            .collect();
    assert!(texts.iter().any(|s| s == "Preview"));
}
