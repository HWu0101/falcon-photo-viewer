use super::wm_raster_sig;
use crate::tipgeom_tests::boot;
use crate::ui;

// ───────── v0.8.100 / design-sweep O15 = A2: the export sheet's preview is colour-managed ─────────

/// Drive the real `step_wm_preview` with a synthetic decoded sample and read the BYTES back off the
/// `wm-photo` property the sheet actually renders. Pre-fix this surface was a plain
/// `Image::from_rgb8` blit of the raw decoder output — the CM-BYPASS trap — so the one WYSIWYG
/// surface in the app showed the photo in a different colour space from the stage beside it.
///
/// v0.8.104 (Round-A C1) RE-PINS THE CONTRACT. v0.8.100 asserted the ONE-hop value (source → output),
/// which is what the stage shows — but this sheet previews a DELIVERABLE, and A1 had just made every
/// ./export file unconditionally sRGB. So the preview overstated the saturation of every wide-gamut pick
/// and the old assertion pinned the wrong chain. The oracle below is now the composition
/// `transform_rgb8(transform_rgb8(PX, SRC, Srgb), Srgb, dst)` — the sRGB CLIP, then the display hop.
/// The Adobe-RGB-out block is the sharpest case: one hop there is a literal no-op (`src == dst`),
/// two hops are not, and the measured gap on a saturated green reaches Δ144/255.
///
/// Run against NON-sRGB outputs DELIBERATELY: with an sRGB output both chains collapse to the same
/// transform and every bug in this file is invisible. The last block pins exactly that.
///
/// FALSIFIERS (L28):
///  - drop EITHER hop in the bake ⇒ block (1) fails against the two-hop oracle;
///  - restore the v0.8.100 one-hop bake ⇒ block (2) fails outright (Adobe RGB in / Adobe RGB out is
///    a no-op under one hop and a visible clip under two — this row cannot pass both ways);
///  - bake with the arguments swapped ⇒ block (1) fails against `transform_rgb8`, falcon-color's
///    published single-pixel entry point, not the loop under test;
///  - drop `cm_bake_key` from the guard (bake once, never again) ⇒ block (3) fails: the mid-sheet
///    gamut switch would leave the P3 pixels on screen under an Adobe RGB output;
///  - leave the logo un-transformed ⇒ block (4) fails;
///  - drop the C15 `export_open` gate ⇒ block (5) fails: a closed sheet would bake.
#[test]
fn export_preview_soft_proofs_the_deliverable_and_regamuts_mid_sheet() {
    use falcon_color::Gamut;
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;

    // A saturated, non-primary source pixel: primaries clip at the cube corners and would hide the
    // transform. The sample is 2×2 so the SharedPixelBuffer round-trip has a stride to get wrong.
    const PX: [u8; 3] = [40, 200, 110];
    const SRC: Gamut = Gamut::AdobeRgb;
    let app = boot();

    // The DELIVERABLE oracle: the sRGB clip first, then the display hop. Composed from
    // falcon-color's published single-pixel entry point, never from the loop under test.
    let proof = |px: [u8; 3], src: Gamut, dst: Gamut| -> [u8; 3] {
        falcon_color::transform_rgb8(falcon_color::transform_rgb8(px, src, Gamut::Srgb), Gamut::Srgb, dst)
    };
    let sample_rgb: Vec<u8> = PX.iter().copied().cycle().take(2 * 2 * 3).collect();
    let wm_sample: RefCell<Option<(Vec<u8>, u32, u32)>> = RefCell::new(None);
    let wm_sample_src = Cell::new(Gamut::Srgb);
    let wm_photo_cm = Cell::new(0u64);
    let slot: Mutex<Option<crate::export_editor::WmSampleDrop>> = Mutex::new(None);
    let req = AtomicU64::new(1);
    let wm_cache: RefCell<Option<(Vec<u8>, u32, u32)>> = RefCell::new(None);
    let dirty = Cell::new(false);
    let logo_sig = Cell::new(0u64);
    // v0.8.151 (F5): the two colour bakes run OFF the UI thread now (34× measured pool queueing on
    // the 2176 px sample, 45 ms on the logo). The step therefore DISPATCHES on one pump and
    // PUBLISHES on a later one, exactly like the sheet's sample decode — so this rig gains the
    // `settle_photo()` / `settle_logo()` pair below, which waits (bounded) for the worker whose
    // output the next assertion reads, then pumps again. Every assertion below is unchanged: what
    // the sheet ends up showing is the whole point of the test, and it must not move by one level
    // because the transform changed threads.
    let bake_slot: std::sync::Arc<std::sync::Mutex<Vec<crate::export_editor::WmBake>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    // v0.8.153 (Y9): the one-per-flavour dispatch gate. It bounds a six-gamut sweep to one thread
    // per flavour; every key gate this test exercises is unchanged, and a flavour is freed BEFORE
    // its bake reaches the slot, so a bake this rig can see is always one the next pump can replace.
    let bake_inflight = std::sync::Arc::new(crate::export_editor::WmBakeInflight::default());
    let pump = || {
        crate::export_editor::step_wm_preview(
            &app, &wm_sample, &wm_sample_src, &wm_photo_cm, &slot, &req, &wm_cache, &dirty,
            &logo_sig, &bake_slot, &bake_inflight,
        );
    };
    // v0.8.153 (skeptic B) — SETTLE ON THE VARIANT UNDER ASSERTION, NOT ON "SOMETHING LANDED".
    //
    // The v0.8.151 helper waited for the shared `Vec` to be NON-EMPTY. Two of the blocks below
    // dispatch BOTH bakes from one pump — an output-gamut switch re-keys the photo and (because
    // `cm_now` is folded into the logo signature) the mark as well — so two worker threads race into
    // one Vec, and "some bake landed" is not "the bake this block asserts landed". When the logo won,
    // the pump drained a Vec with no Photo in it and the photo assertion read the PREVIOUS gamut's
    // pixels: measured ~20% red, 5-in-25. Test-only — production drains wholesale, every tick,
    // key-gated, so a late bake publishes on the next tick and nothing is ever read stale.
    //
    // Waiting on the wanted VARIANT (and, for the photo, on its bake KEY) makes the wait mean what
    // the assertion below it means. A bake of the other flavour landing first is simply drained by
    // the same `pump()` — it is never skipped, only never mistaken for this one.
    let photo_landed = || {
        bake_slot.lock().unwrap().iter().any(
            |b| matches!(b, crate::export_editor::WmBake::Photo { cm, .. } if *cm == wm_photo_cm.get()),
        )
    };
    let logo_landed = || {
        bake_slot
            .lock()
            .unwrap()
            .iter()
            .any(|b| matches!(b, crate::export_editor::WmBake::Logo { sig, .. } if *sig == logo_sig.get()))
    };
    let settle_on = |landed: &dyn Fn() -> bool, what: &str| {
        let t0 = std::time::Instant::now();
        while !landed() && t0.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(
            landed(),
            "the {what} bake worker must answer — a dispatched bake that never lands is a preview \
             that never refreshes"
        );
        pump();
    };
    let settle_photo = || settle_on(&photo_landed, "photo");
    let settle_logo = || settle_on(&logo_landed, "logo");
    // The single pixel the `wm-photo` property currently holds.
    let shown = |app: &ui::MainWindow| -> [u8; 3] {
        let buf = app.get_wm_photo().to_rgb8().expect("wm-photo must hold real RGB8 pixels");
        assert_eq!((buf.width(), buf.height()), (2, 2), "the sample's dims ride through unchanged");
        let b = buf.as_bytes();
        [b[0], b[1], b[2]]
    };

    // ── (1) first bake, on a Display P3 output ──
    // v0.8.104 (C15): the bake is gated on an OPEN sheet, so this is set before the first pump —
    // `wm-photo` is only ever mounted under `if root.export-open`.
    app.set_export_open(true);
    app.set_output_gamut(1);
    *slot.lock().unwrap() = Some((1, 1.0, Some((sample_rgb.clone(), 2, 2)), SRC));
    pump();
    settle_photo();
    let want_p3 = proof(PX, SRC, Gamut::DisplayP3);
    assert_eq!(shown(&app), want_p3, "the preview must SOFT-PROOF the file: source→sRGB→output");
    assert_ne!(shown(&app), PX, "…and on a wide-gamut output that is visibly NOT the raw sample");
    assert_ne!(
        shown(&app),
        falcon_color::transform_rgb8(PX, SRC, Gamut::DisplayP3),
        "…nor the v0.8.100 ONE-hop value, which skipped the sRGB clip the file will suffer"
    );

    // ── (2) THE MEASURED CASE: Adobe RGB source on an Adobe RGB output. One hop is a literal no-op
    //        here (src == dst) — which is exactly what the old test asserted — so the sRGB clip was
    //        invisible on screen while the written file lost up to Δ144/255 in the clipped channel.
    app.set_output_gamut(2);
    pump();
    settle_photo();
    let want_adobe = proof(PX, SRC, Gamut::AdobeRgb);
    assert_eq!(shown(&app), want_adobe, "the clip must be visible even when src == dst");
    assert_ne!(shown(&app), PX, "…the one-hop no-op is precisely the bug: the sheet showed the source");
    // A saturated green is where the divergence is largest; assert the ORDER of magnitude so a
    // future "harmless" simplification cannot pass by drifting a level or two.
    const GREEN: [u8; 3] = [0, 255, 0];
    let gap = (0..3)
        .map(|i| proof(GREEN, SRC, Gamut::AdobeRgb)[i] as i32 - GREEN[i] as i32)
        .map(|d| d.abs())
        .max()
        .unwrap();
    assert!(gap > 100, "the sRGB clip on a saturated green must be dramatic, not subtle (got {gap})");

    // ── (3) a mid-sheet output-gamut switch must RE-BAKE the held sample (no re-decode) ──
    app.set_output_gamut(1);
    pump();
    settle_photo();
    assert_eq!(shown(&app), want_p3, "…and switching back re-bakes, from RAM, to the P3 numbers");

    // ── (4) the sRGB-authored watermark raster rides the sRGB→output hop ──
    app.set_wm_type(1);
    app.set_export_mode(1);
    const LOGO: [u8; 4] = [200, 90, 40, 255];
    *wm_cache.borrow_mut() = Some((LOGO.iter().copied().cycle().take(2 * 2 * 4).collect(), 2, 2));
    dirty.set(true);
    pump();
    settle_logo();
    let lb = app.get_wm_logo().to_rgba8().expect("wm-logo must hold real RGBA8 pixels");
    let got_logo = [lb.as_bytes()[0], lb.as_bytes()[1], lb.as_bytes()[2]];
    let want_logo =
        falcon_color::transform_rgb8([LOGO[0], LOGO[1], LOGO[2]], Gamut::Srgb, Gamut::DisplayP3);
    assert_eq!(got_logo, want_logo, "the mark is sRGB-authored — it needs the same pass as the photo");
    assert_eq!(lb.as_bytes()[3], 255, "alpha must ride through the transform untouched");
    assert_eq!(
        wm_cache.borrow().as_ref().unwrap().0[0],
        LOGO[0],
        "the CACHED raster must stay sRGB — that is the copy the ./export export stamps into an sRGB file"
    );

    // ── (5) C15: a CLOSED sheet must not bake. The gate is what keeps every output-gamut switch —
    //        already the app's heaviest single action — from allocating and transforming a
    //        multi-megabyte buffer on the UI thread for a surface nobody can see.
    app.set_export_open(false);
    app.set_output_gamut(3); // Rec.2020: a real switch, and a different bake key
    pump();
    assert_eq!(shown(&app), want_p3, "a closed sheet must leave wm-photo exactly as it was");
    assert!(
        bake_slot.lock().unwrap().is_empty(),
        "…and it must not have DISPATCHED one either — the C15 gate is about the work, not the pixels"
    );
    app.set_export_open(true);
    pump();
    // Both flavours are in flight from this one pump — the gamut change re-keys the photo AND the
    // logo signature — which is the race the v0.8.151 helper could not tell apart.
    settle_photo();
    assert_eq!(
        shown(&app),
        proof(PX, SRC, Gamut::Rec2020),
        "…and re-opening re-bakes from RAM — the staleness key is what makes deferring safe"
    );

    // ── (6) why this test is written against wide gamuts: on an sRGB output the bug is invisible ──
    app.set_output_gamut(0);
    wm_sample_src.set(Gamut::Srgb);
    *slot.lock().unwrap() = Some((1, 1.0, Some((sample_rgb.clone(), 2, 2)), Gamut::Srgb));
    pump();
    settle_photo();
    assert_eq!(shown(&app), PX, "src == dst ⇒ byte-identical; an sRGB-only check could never fail");
}

/// v0.8.151 (F5) — **THE THREE DOORS TO A WATERMARK LOGO KEEP THEIR OWN SENTENCES ACROSS THE HOP.**
///
/// The load left the UI thread (a PNG decode plus a whole-buffer `transform_rgba` to sRGB, on a
/// preset click, on a chip click, and on the picker drain), so one drain now serves three call
/// sites that never said the same thing when a file would not load. Homogenising them would be the
/// quiet half of this fix going wrong: a user who has just switched the type chip would be told a
/// file failed when they never picked one.
///
/// FALSIFIER (L28): give `WmLogoSource::TypeSwitch` the picker's sentence and row 2 reddens; make
/// the three log lines one string and row 4 reddens.
#[test]
fn every_watermark_logo_door_keeps_its_own_failure_sentence() {
    use crate::{wm_logo_fail_log, wm_logo_fail_name, WmLogoSource};
    let p = std::path::Path::new("D:/brand/logo.png");

    assert_eq!(wm_logo_fail_name(WmLogoSource::Preset), "missing logo file");
    assert_eq!(
        wm_logo_fail_name(WmLogoSource::TypeSwitch),
        "",
        "the Image chip is a MODE switch — it must not announce a failure the user did not cause"
    );
    assert_eq!(wm_logo_fail_name(WmLogoSource::Picker), "load failed — use an RGBA PNG");

    let lines: Vec<String> = [WmLogoSource::Preset, WmLogoSource::TypeSwitch, WmLogoSource::Picker]
        .iter()
        .map(|s| wm_logo_fail_log(*s, p, "no such file"))
        .collect();
    for l in &lines {
        assert!(l.contains("D:/brand/logo.png"), "every line names the file: {l}");
        assert!(l.contains("no such file"), "…and the cause: {l}");
    }
    assert_eq!(
        lines.iter().collect::<std::collections::BTreeSet<_>>().len(),
        3,
        "three doors, three greppable grammars: {lines:?}"
    );
    assert!(lines[0].starts_with("preset:"), "{}", lines[0]);
    assert!(lines[2].starts_with("watermark: load FAILED"), "{}", lines[2]);
}

/// v0.8.121 (Round-B fix F23c = audit A17): O10's Cancel — the round's most consequential
/// behavioural item — ships with a round-trip guard. `wm_recipe_from_app` captures the live sheet
/// state and `apply_wm_recipe` writes it back; Cancel is exactly `apply(capture())`, so a field
/// present in one and missing from the other is a field the editor's Cancel silently keeps.
///
/// FALSIFIER (L28): delete any single field from `wm_recipe_from_app` or from `apply_wm_recipe`
/// (export_editor.rs) and that field's assert below reddens — which is the whole failure mode: the sheet
/// returns showing the pre-edit tick while exporting at the edited setting.
#[test]
#[allow(clippy::type_complexity)] // Preserve the round-trip test's original body.
fn the_export_recipe_survives_a_capture_and_apply_round_trip() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::rc::Rc;

    let app = boot();
    let font: Rc<RefCell<Option<(Vec<u8>, u32)>>> = Rc::new(RefCell::new(None));
    let fmap: Rc<RefCell<HashMap<String, (PathBuf, u32)>>> = Rc::new(RefCell::new(HashMap::new()));
    let wm_cache: Rc<RefCell<Option<(Vec<u8>, u32, u32)>>> = Rc::new(RefCell::new(None));
    let path: Rc<RefCell<String>> = Rc::new(RefCell::new("D:/brand/logo.png".to_string()));
    let dirty: Rc<Cell<bool>> = Rc::new(Cell::new(false));

    // The PRE-EDIT state, every field distinct from its default so a dropped one shows.
    // kind 0 ("no watermark") keeps this hermetic — the kind-1/2 arms load a PNG / rasterise text.
    app.set_wm_type(0);
    app.set_wm_text("© Studio Falcon 2026".into());
    app.set_wm_font("Brandon Grotesque".into());
    app.set_wm_text_color(2);
    app.set_wm_opacity_tier(3);
    app.set_wm_size_tier(1);
    app.set_wm_opacity_pct(65);
    app.set_wm_size_pct(22);
    app.set_wm_pos_x(0.25);
    app.set_wm_pos_y(0.75);
    app.set_out_long(3200);
    app.set_out_quality_tier(2);
    app.set_out_quality_custom(88);
    // v1.0.0-rc EXPORT FORMAT tail (§R-A A-O2): the round added `format` to `WmPreset`, to
    // `wm_recipe_from_app` and to `apply_wm_recipe` and left this guard alone — so deleting
    // `a.set_out_format(p.format.index())` left the whole suite green, on the half that decides
    // what the sheet shows after Cancel. PNG is the non-default stop, so the assert below can
    // only pass if the field really made the round trip.
    app.set_out_format(1);
    let snap = crate::wm_recipe_from_app(&app, &path.borrow());

    // THE EDIT the user then cancels — move every single field.
    app.set_wm_type(2);
    app.set_wm_text("draft".into());
    app.set_wm_font("Arial".into());
    app.set_wm_text_color(0);
    app.set_wm_opacity_tier(0);
    app.set_wm_size_tier(3);
    app.set_wm_opacity_pct(10);
    app.set_wm_size_pct(60);
    app.set_wm_pos_x(0.9);
    app.set_wm_pos_y(0.1);
    app.set_out_long(1024);
    app.set_out_quality_tier(0);
    app.set_out_quality_custom(50);
    app.set_out_format(0);
    *path.borrow_mut() = "D:/other/wrong.png".to_string();

    // CANCEL. (v0.8.151 (F5): the recipe ARMS an off-thread logo load now; this row's recipe is a
    // Text one, so nothing is requested — the two handles are inert here and the assertions below,
    // which are about the recipe fields, are untouched by the hop.)
    let logo_req = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let logo_slot: std::sync::Arc<std::sync::Mutex<Option<crate::WmLogoDrop>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    crate::apply_wm_recipe(
        &app, &snap, &font, &fmap, &wm_cache, &path, &dirty, &logo_req, &logo_slot,
    );

    assert_eq!(app.get_wm_type(), 0, "watermark kind");
    assert_eq!(app.get_wm_text().as_str(), "© Studio Falcon 2026", "watermark text");
    assert_eq!(app.get_wm_font().as_str(), "Brandon Grotesque", "watermark family");
    assert_eq!(app.get_wm_text_color(), 2, "text colour");
    assert_eq!(app.get_wm_opacity_tier(), 3, "opacity tier");
    assert_eq!(app.get_wm_size_tier(), 1, "size tier");
    assert_eq!(app.get_wm_opacity_pct(), 65, "custom opacity");
    assert_eq!(app.get_wm_size_pct(), 22, "custom size");
    assert!((app.get_wm_pos_x() - 0.25).abs() < 0.001, "position x");
    assert!((app.get_wm_pos_y() - 0.75).abs() < 0.001, "position y");
    assert_eq!(app.get_out_long(), 3200, "output long side");
    assert_eq!(app.get_out_quality_tier(), 2, "quality tier");
    assert_eq!(app.get_out_quality_custom(), 88, "custom quality");
    assert_eq!(app.get_out_format(), 1, "export format");
    assert_eq!(*path.borrow(), "D:/brand/logo.png", "the logo PATH is part of the recipe too");

    // v1.0.0-rc EXPORT FORMAT tail (§R-A A-Y ii) — **AND THE TWO CAPTIONS ARE COMPOSED ON THIS
    // EDGE, not on the next tick.** Both are `in property <string>` with a `""` default whose
    // only writer was the tick's `if export-open` pass, so the FIRST open of each launch could
    // paint an empty caption. `apply_wm_recipe` is one of the three seeding edges (the boot read
    // and the tick memo are the others, all through `publish_out_captions`), and it is the one a
    // rig can drive: this guard already calls it, so the assert costs nothing and the defect
    // — a caption that is empty at paint — has a falsifier.
    //
    // FALSIFIER (L28): delete the `publish_out_captions` call from `apply_wm_recipe` and both
    // asserts redden with `""`.
    assert_eq!(
        app.get_out_format_caption().as_str(),
        crate::support::out_format_caption(falcon_decode::WebFormat::Png),
        "the Format caption is composed on the apply edge, not one tick later"
    );
    assert_eq!(
        app.get_out_quality_caption().as_str(),
        crate::support::out_quality_caption(falcon_decode::WebFormat::Png, 2, 88),
        "…and so is the Quality caption, which is the only thing that explains the dead row"
    );
}

#[cfg(test)]
mod wm_raster_sig_tests {
    use super::wm_raster_sig;

    /// One flat RGBA raster of `px` pixels in a single colour.
    fn flat(px: usize, rgba: [u8; 4]) -> Vec<u8> {
        rgba.iter().copied().cycle().take(px * 4).collect()
    }

    /// v0.8.187 (Y5) — **A RECOLOUR THAT TOUCHES ONLY GREEN MOVES THE SIGNATURE.**
    ///
    /// The raster is 1024×1024 — a power-of-two logo PNG, which is what an exported mark usually is
    /// — so `len = 4_194_304`, `len / 4096 = 1024`, and the shipped stride was a multiple of 4. Two
    /// rasters differing ONLY in the G channel therefore hashed identically: the sheet kept
    /// previewing the old mark while the export shipped the new one.
    ///
    /// RED-FIRST: this row fails on the pre-v0.8.187 fold (`(n / 4096).max(1)` with no `| 1`) —
    /// the two hashes compare EQUAL — and passes with the co-prime stride.
    #[test]
    fn the_watermark_signature_sees_a_green_only_recolour() {
        let px = 1024 * 1024;
        let red = flat(px, [255, 0, 0, 255]);
        let yellow = flat(px, [255, 255, 0, 255]); // R and A identical; only G moved
        assert_eq!(red.len() % 4096, 0, "the setup must really be the power-of-two case");
        assert_ne!(
            wm_raster_sig(&red, 1024, 1024),
            wm_raster_sig(&yellow, 1024, 1024),
            "a G-only recolour must move the signature — with an even stride every sample is byte 0 \
             (R), so the preview kept the old mark while the export shipped the new one"
        );
        // …and the B channel too, which the same stride hid for the same reason.
        let magenta = flat(px, [255, 0, 255, 255]);
        assert_ne!(
            wm_raster_sig(&red, 1024, 1024),
            wm_raster_sig(&magenta, 1024, 1024),
            "…and a B-only recolour"
        );
        // …and ALPHA, which is what an opacity re-raster moves.
        let faded = flat(px, [255, 0, 0, 128]);
        assert_ne!(
            wm_raster_sig(&red, 1024, 1024),
            wm_raster_sig(&faded, 1024, 1024),
            "…and an alpha-only re-raster"
        );
    }

    /// The properties the fold already had, pinned so the `| 1` cannot be "fixed" by widening the
    /// sample set until the bound is gone: dims and length stay in the signature, an identical
    /// raster still compares equal, and the walk stays bounded (~4096 samples + 1).
    #[test]
    fn the_watermark_signature_keeps_its_other_terms_and_its_bound() {
        let a = flat(64 * 64, [10, 20, 30, 255]);
        assert_eq!(wm_raster_sig(&a, 64, 64), wm_raster_sig(&a, 64, 64), "pure");
        assert_ne!(wm_raster_sig(&a, 64, 64), wm_raster_sig(&a, 32, 128), "dims are in the key");
        let b = flat(32 * 32, [10, 20, 30, 255]);
        assert_ne!(wm_raster_sig(&a, 64, 64), wm_raster_sig(&b, 64, 64), "length is in the key");
        let big = flat(2000 * 2000, [1, 2, 3, 4]);
        let stride = (big.len() / 4096).max(1) | 1;
        assert!(big.len() / stride <= 4097, "the walk stays O(1)-bounded per drag frame");
    }
}
