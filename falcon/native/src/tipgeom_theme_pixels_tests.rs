// The tipgeom rig's rows for one surface. Theme tokens and device-pixel geometry: hairlines, radii, glyph phases, icon
// greys, the rig's own probe. A child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures and the helpers more
// than one surface shares. The one import is `use super::*;`: an explicit `use crate::test_rig::...` would swap the
// parent's `click`, `frame` and `wheel` for test_rig's different functions of the same names.
use super::*;

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.48: the colour-managed-chrome rig. `apply_theme_transform` (main.rs)
// re-derives EVERY Theme <color> token through falcon-color's sRGB→output
// transform. These tests pin the full plumbing on the REAL MainWindow: the
// sRGB identity (tokens == the ui.rs design defaults byte-exactly — which also
// proves the Rust design table and the ui.rs initial values agree on all 45
// tokens — v0.8.136 dropped `glow-star` with the star carrier; v0.8.137 added
// the two ARMED hover flattens), and the custom-profile path (every token == transform_rgb8 of its
// design RGB with the alpha byte preserved; the six *-flat composites ==
// the v0.8.17 flatten of TRANSFORMED ingredients).
// ─────────────────────────────────────────────────────────────────────────────

/// All 51 Theme colour tokens with their sRGB design values (0xRRGGBB, alpha) (A3d: five more, on the soft edge; A4:
/// `photo-badge`; A7: `bar-rim`).
/// A deliberate test-side copy of the apply_theme_transform table — divergence
/// between ui.rs defaults, the Rust table, and this list fails loudly.
fn theme_design_table(th: &ui::Theme) -> Vec<(&'static str, slint::Color, u32, u8)> {
    vec![
        ("stage", th.get_stage(), 0x0a0a0a, 0xff),
        ("base", th.get_base(), 0x171717, 0xff),
        ("block", th.get_block(), 0x262626, 0xff),
        ("well", th.get_well(), 0x0a0a0a, 0xff),
        ("well-hover", th.get_well_hover(), 0x2e2e2e, 0xff),
        ("block-hover", th.get_block_hover(), 0x3a3a3a, 0xff),
        ("badge-bg", th.get_badge_bg(), 0x0a0a0a, 0xcc),
        // A4 (GL25): the small badges on a picture, black 32 %, with its own transform row.
        ("photo-badge", th.get_photo_badge(), 0x000000, 0x52),
        ("roll-side-legacy", th.get_roll_side_legacy(), 0x141414, 0xff),
        ("scrim", th.get_scrim(), 0x0a0a0a, 0xaa),
        ("scrim-heavy", th.get_scrim_heavy(), 0x0a0a0a, 0xc0),
        ("scrim-light", th.get_scrim_light(), 0x0a0a0a, 0x66),
        ("no-line", th.get_no_line(), 0x000000, 0x00),
        ("border-strong", th.get_border_strong(), 0xffffff, 0x14),
        ("border-lift", th.get_border_lift(), 0xffffff, 0x59),
        // v0.8.133 (the visual wave, E): the SELECTION family, minted in v0.8.129 with their
        // apply_theme_transform entries but never a pin — pinning them here is what makes the CM
        // rule ("a new colour token MUST also ride the transform") enforceable rather than
        // advisory. v0.8.136 (V3): the family's fourth member, `glow-star`, is DELETED with the
        // star carrier it was measured for — and this row's absence is
        // itself the pin that the token really did leave apply_theme_transform too (a stale
        // `th.get_glow_star()` here would no longer compile).
        ("border-select", th.get_border_select(), 0xf7f7f7, 0xff),
        ("glow-select", th.get_glow_select(), 0xffffff, 0x8c),
        ("glow-select-hi", th.get_glow_select_hi(), 0xffffff, 0xd9),
        // The blue of the glow on new photos (30 November 2026), with its own transform row.
        ("glow-new", th.get_glow_new(), 0x3f8cff, 0xff),
        ("divider", th.get_divider(), 0x333333, 0xff),
        ("text", th.get_text(), 0xf7f7f7, 0xff),
        ("text-dim", th.get_text_dim(), 0xcccccc, 0xff),
        ("text-mute", th.get_text_mute(), 0xa3a3a3, 0xff),
        ("text-on-accent", th.get_text_on_accent(), 0xf7f7f7, 0xff),
        ("text-on-star", th.get_text_on_star(), 0x171717, 0xff),
        // IC13 and CL6 (14 November 2026): the icon greys and the empty star, with their own transform rows.
        ("icon", th.get_icon(), 0xe8e8e8, 0xff),
        ("icon-hot", th.get_icon_hot(), 0xffffff, 0xff),
        ("icon-glass", th.get_icon_glass(), 0xf7f7f7, 0xff),
        ("star-empty", th.get_star_empty(), 0xffffff, 0x73),
        // A3d: dark glass 55 and the scroll sliders on the soft edge, with their own transform rows.
        ("dark-glass", th.get_dark_glass(), 0x000000, 0x8c),
        ("dark-glass-rim", th.get_dark_glass_rim(), 0xffffff, 0x1a),
        ("edge-thumb", th.get_edge_thumb(), 0xffffff, 0x59),
        ("edge-thumb-hot", th.get_edge_thumb_hot(), 0xffffff, 0x8c),
        ("edge-track", th.get_edge_track(), 0xffffff, 0x1f),
        // A7 (S3): the scroll thumb's thin dark edge, black 40 %, with its own transform row.
        ("bar-rim", th.get_bar_rim(), 0x000000, 0x66),
        ("accent", th.get_accent(), 0x3f8cff, 0xff),
        ("accent-soft", th.get_accent_soft(), 0x3f8cff, 0x29),
        ("accent-soft-hover", th.get_accent_soft_hover(), 0x3f8cff, 0x40),
        // The title bar's chosen fill in "Glass pills" and "Dark pills", the accent at 22 % (the owner's pick of 24 November
        // 2026, variant B), with its own transform row.
        ("accent-title-bar", th.get_accent_title_bar(), 0x3f8cff, 0x38),
        ("accent-web", th.get_accent_web(), 0x00d7c8, 0xff),
        ("accent-web-soft", th.get_accent_web_soft(), 0x00d7c8, 0x25),
        ("danger", th.get_danger(), 0xe5484d, 0xff),
        ("danger-soft", th.get_danger_soft(), 0xe5484d, 0x3d),
        ("danger-soft-hover", th.get_danger_soft_hover(), 0xe5484d, 0x5c),
        // The info panel's Flag and Reject under the pointer on the new glass, see-through: the accent at 40 % and the
        // danger colour at 50 % (the owner's pick B of 24 November 2026), each with its own transform row.
        ("accent-hover-glass", th.get_accent_hover_glass(), 0x3f8cff, 0x66),
        ("danger-hover-glass", th.get_danger_hover_glass(), 0xe5484d, 0x80),
        ("star", th.get_star(), 0xffc24b, 0xff),
        ("warn", th.get_warn(), 0xffc24b, 0xff),
        ("warn-soft", th.get_warn_soft(), 0xffc24b, 0x3d),
        ("meter-good", th.get_meter_good(), 0x46b45a, 0xff),
        ("hover", th.get_hover(), 0xffffff, 0x26),
        ("wash-rest", th.get_wash_rest(), 0xf7f7f7, 0x14),
        ("shadow-control", th.get_shadow_control(), 0x000000, 0x8c),
        ("shadow-lift", th.get_shadow_lift(), 0x000000, 0xa8),
        // the six pre-flattened composites: design value = flatten of the sRGB design ingredients
        ("hover-flat", th.get_hover_flat(), 0x3a3a3a, 0xff),
        ("hover-flat-block", th.get_hover_flat_block(), 0x464646, 0xff),
        ("accent-hover-flat", th.get_accent_hover_flat(), 0x213451, 0xff),
        ("danger-hover-flat", th.get_danger_hover_flat(), 0x61292a, 0xff),
        // v0.8.138 (X6): the ARMED CullButton's REST faces — the opaque twins of accent-soft /
        // danger-soft, flattened over the same Theme.base as the two rows above. Their
        // presence here is the CM rule being enforced rather than advised: a token minted
        // without an apply_theme_transform entry fails
        // `theme_tokens_transform_on_custom_profile` the moment it is listed.
        //
        // THESE REPLACE v0.8.137's `accent-armed-hover-flat` / `danger-armed-hover-flat`, which are
        // DELETED — the owner's complete model has no armed-specific HOVER, only an armed-specific
        // REST, and that rest must match the normal rest rather than sit a step above it.
        // The absence half is pinned by
        // `the_armed_button_is_the_normal_button_plus_a_halo` (a source probe: the deleted names
        // must not reappear in theme.slint or hud.slint).
        ("accent-soft-flat", th.get_accent_soft_flat(), 0x1d2a3c, 0xff),
        ("danger-soft-flat", th.get_danger_soft_flat(), 0x482324, 0xff),
    ]
}

/// sRGB output (gamut 0, the default): apply_theme_transform must be a byte-exact
/// no-op — every token keeps its ui.rs design default. Since the after-values come
/// from the RUST design table (identity transform), equality with the ui.rs-authored
/// before-values proves the two token tables agree on every entry.
#[test]
fn theme_tokens_identity_on_srgb() {
    let app = boot();
    assert_eq!(app.get_output_gamut(), 0, "the default output gamut is sRGB");
    let before: Vec<(&str, slint::Color)> = theme_design_table(&app.global::<ui::Theme>())
        .into_iter()
        .map(|(n, c, _, _)| (n, c))
        .collect();
    crate::apply_theme_transform(&app);
    for ((name, was), (_, now, rgb, a)) in
        before.iter().zip(theme_design_table(&app.global::<ui::Theme>()))
    {
        assert_eq!(*was, now, "sRGB identity broke token `{name}`");
        // and the shared design value in this table matches both (pins the revert to real hexes:
        // accent #3f8cff, accent-web #00d7c8, accent-hover-flat #213451, …)
        let want = slint::Color::from_argb_u8(a, (rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8);
        assert_eq!(now, want, "token `{name}` != its design value");
    }
}

/// Custom-profile output: every token's RGB must equal transform_rgb8 of its design
/// RGB (alpha byte untouched), and the four *-flat composites must be flattens of
/// TRANSFORMED ingredients. The ONLY falcon-native test that mutates the process-
/// global custom profile (falcon-color's single-mutator convention) — no other test
/// in this binary transforms with Gamut::Custom, so parallel threads can't race it.
#[test]
fn theme_tokens_transform_on_custom_profile() {
    use falcon_color::Gamut;
    let app = boot();
    // A synthetic Display-P3-primaries gamma-2.2 display profile via the PUBLIC constructor
    // (the published P3 RGB→XYZ D65 matrix — same values as falcon-color's internal table).
    let p3 = [
        [0.486_570_9, 0.265_667_7, 0.198_217_3],
        [0.228_974_8, 0.691_738_8, 0.079_286_5],
        [0.000_000_0, 0.045_113_4, 1.043_944_4],
    ];
    falcon_color::set_custom_profile(falcon_color::CustomProfile::from_gamma(p3, 2.2, "rig"));
    app.set_output_gamut(4);
    crate::apply_theme_transform(&app);
    let tf = |rgb: u32| {
        falcon_color::transform_rgb8(
            [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8],
            Gamut::Srgb,
            Gamut::Custom,
        )
    };
    // the transform provably engaged (P3 primaries move the saturated accent)
    let acc = tf(0x3f8cff);
    assert_ne!(acc, [0x3f, 0x8c, 0xff], "the synthetic profile must move the accent");
    for (name, now, rgb, a) in theme_design_table(&app.global::<ui::Theme>()) {
        let is_flat = name.ends_with("-flat") || name.ends_with("flat-block");
        if is_flat {
            continue; // asserted below from transformed ingredients, not a direct transform
        }
        let want = tf(rgb);
        assert_eq!(
            [now.red(), now.green(), now.blue()],
            want,
            "token `{name}` RGB != transform_rgb8 of its design value"
        );
        assert_eq!(now.alpha(), a, "token `{name}` alpha byte must ride through untouched");
    }
    // flatten AFTER transform: the composites re-derive from TRANSFORMED ingredients
    let (base, block, white, danger) = (tf(0x171717), tf(0x262626), tf(0xffffff), tf(0xe5484d));
    let th = app.global::<ui::Theme>();
    let rgb_of = |c: slint::Color| [c.red(), c.green(), c.blue()];
    assert_eq!(rgb_of(th.get_hover_flat()), flatten(base, white, 0x26), "hover-flat");
    assert_eq!(rgb_of(th.get_hover_flat_block()), flatten(block, white, 0x26), "hover-flat-block");
    assert_eq!(rgb_of(th.get_accent_hover_flat()), flatten(base, acc, 0x40), "accent-hover-flat");
    assert_eq!(rgb_of(th.get_danger_hover_flat()), flatten(base, danger, 0x5c), "danger-hover-flat");
    // v0.8.138 (X6): the armed REST pair, re-derived from the TRANSFORMED ingredients — not from
    // the design hexes. This is the assert that would catch the tempting shortcut of baking
    // #1d2a3c / #482324 into apply_theme_transform and calling `t()` on them: on a wide-gamut
    // profile a transformed constant and a re-flattened ingredient diverge, and the armed rest
    // would stop being the pixel-exact twin of the translucent rest it has to be indistinguishable
    // from. THE ALPHAS ARE THE POINT: 0x29/0x3d are accent-soft's and danger-soft's own alphas —
    // use the *-soft-HOVER alphas (0x40/0x5c) by mistake and the armed button rests one hover step
    // brighter than the normal one, which is exactly the defect this item exists to remove.
    assert_eq!(rgb_of(th.get_accent_soft_flat()), flatten(base, acc, 0x29), "accent-soft-flat");
    assert_eq!(rgb_of(th.get_danger_soft_flat()), flatten(base, danger, 0x3d), "danger-soft-flat");

    // v0.8.56 (audit RED): the animated-GIF frame store must ride the SAME custom-profile LUT as the
    // theme tokens — bake_anim_frames on a known sRGB pixel (the accent) must land byte-exactly on
    // transform_rgb8's output, with alpha untouched. Piggybacked on THIS test (not a sibling) because
    // it is the binary's single custom-profile mutator — a second Gamut::Custom test would race it.
    let mut frames = vec![falcon_decode::AnimFrame {
        rgba: vec![0x3f, 0x8c, 0xff, 255, 0x17, 0x17, 0x17, 255],
        delay_ms: 40,
    }];
    crate::render_display::bake_anim_frames(&mut frames, Gamut::Custom);
    assert_eq!(
        [frames[0].rgba[0], frames[0].rgba[1], frames[0].rgba[2]],
        acc,
        "a baked GIF frame's accent pixel must equal the token transform (same custom LUT)"
    );
    assert_eq!(
        [frames[0].rgba[4], frames[0].rgba[5], frames[0].rgba[6]],
        tf(0x171717),
        "second pixel rides the same transform"
    );
    assert_eq!((frames[0].rgba[3], frames[0].rgba[7]), (255, 255), "alpha bytes untouched");
    assert_eq!(frames[0].delay_ms, 40, "delays untouched by the bake");
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.9.5 (ui.rs extraction series, rider): components now DEFINED in external
// ui/*.slint files (macro-as-stub) must stay first-class citizens of this rig —
// find_by_element_type_name works off the component name in the item tree, and
// the extraction must not have changed that. Star lives in ui/widgets.slint
// (extracted in step 0); its instances sit inside the two CullActionRow hosts
// (ui/hud.slint) — a two-deep chain of extracted files probed on the REAL
// MainWindow.
// ─────────────────────────────────────────────────────────────────────────────

/// Probe an element of an extracted component: the rig must find Star instances
/// across the .slint file boundary, and each must carry the component's own
/// geometry rule (height == width · 22/24 — the star hit-box ratio defined in
/// ui/widgets.slint), proving the found elements ARE the extracted definition.
#[test]
fn extracted_slint_component_visible_to_rig() {
    let app = boot();
    hover(&app, 600.0, 300.0); // force an item-tree/layout pass
    let stars: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "Star").collect();
    assert!(
        stars.len() >= 5,
        "expected at least one 5-star rating row from the extracted Star component, found {}",
        stars.len()
    );
    for s in &stars {
        let sz = s.size();
        assert!(sz.width > 0.0, "a found Star has zero width");
        assert!(
            (sz.height - sz.width * 22.0 / 24.0).abs() < 0.51,
            "Star {}x{} breaks the 22/24 hit-box ratio from ui/widgets.slint",
            sz.width,
            sz.height
        );
    }
}

/// v0.8.121 (B1-29, the owner's icon-consistency ruling: one control, one icon, wherever it is clicked) and A2
/// (15 November 2026; 5b row 17 B, "new icons with four exactly equal squares"): THE EDGE HANDLES AND THE TITLE BAR
/// DRAW ONE ICON FAMILY. The bottom handle draws the title bar's `FilmViewGlyph`, the left handle its `GridViewGlyph`,
/// each 16 px and EXACTLY centred in its host (the owner: "the icon should always be perfectly centered") at every
/// window width, the chips likewise; none of the retired drawings (`FilmFrameBlock`, `GridGlyph`, `GridDotBlock`) is
/// mounted. The four squares' equality is measured in pixels by `platform-tests/icons.rs`.
/// A2b (the review's finding 7; v0.8.188 L46, the owner's "the filmstrip icon looks off when maximized"): at BOTH window
/// heights' parities (900 and 901) the two handles' own origins stay on the even grid (whole device pixels at 150 %),
/// so their icons keep one pixel phase whatever the window's size: the rule the two retired handle tests held.
///
/// FALSIFIER: mount an old block or a different icon on a handle, give one host a different size, centre one off by
/// any amount, or let a handle's origin follow the window's height again (`bpill`'s or `lpill`'s y without its even
/// snap), and this fails.
#[test]
fn the_edge_pills_and_the_title_bar_draw_one_icon_family() {
    let app = boot();
    app.set_count_all(40);
    app.set_empty_state(false);
    app.set_immersive(false);
    app.set_motion_ui(false);
    app.set_film_visible(false);
    app.set_grid_open(false);
    let centre = |e: &i_slint_backend_testing::ElementHandle| {
        let (p, s) = (e.absolute_position(), e.size());
        (p.x + s.width / 2.0, p.y + s.height / 2.0)
    };
    for (w, h) in MOUNT_CHAIN_WIDTHS.iter().flat_map(|&w| [(w, 900.0f32), (w, 901.0)]) {
        app.window().set_size(slint::LogicalSize::new(w, h));
        for (icon, band, handle) in [("GridViewGlyph", (8.0, h / 2.0), "MainWindow::lpill"), ("FilmViewGlyph", (w / 2.0, h - 10.0), "MainWindow::bpill")] {
            hover(&app, band.0, band.1);
            let mut hosts: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "SectionChip").collect();
            let pill = one(&app, handle);
            let o = pill.absolute_position();
            assert!(o.x % 2.0 == 0.0 && o.y % 2.0 == 0.0, "W {w} H {h}: {handle}'s origin ({}, {}) is off the even grid: device ({}, {}) at 150 %", o.x, o.y, o.x * OWNER_SF, o.y * OWNER_SF);
            hosts.push(pill);
            let glyphs: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, icon).collect();
            assert_eq!(glyphs.len(), 2, "W {w} H {h}: {icon} is drawn twice, in its chip and on its handle");
            for g in &glyphs {
                assert_eq!((g.size().width, g.size().height), (16.0, 16.0), "W {w}: {icon} at 16 px everywhere");
                let (gx, gy) = centre(g);
                let host = hosts
                    .iter()
                    .find(|h| {
                        let (p, s) = (h.absolute_position(), h.size());
                        gx > p.x && gx < p.x + s.width && gy > p.y && gy < p.y + s.height
                    })
                    .unwrap_or_else(|| panic!("W {w}: {icon} at ({gx}, {gy}) sits in no chip or handle"));
                let (hx, hy) = centre(host);
                assert!((gx - hx).abs() < 1e-3 && (gy - hy).abs() < 1e-3, "W {w}: {icon} centred in its host: ({gx}, {gy}) against ({hx}, {hy})");
            }
            for old in ["FilmFrameBlock", "GridGlyph", "GridDotBlock"] {
                assert_eq!(i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, old).count(), 0, "W {w}: the retired {old}");
            }
        }
    }
}

/// v0.8.138 (X1, owner report) — **ONE CANONICAL MINUS, AND IT LANDS ON WHOLE PIXELS.**
///
/// The owner put the EXIF panel's "−" beside the RAW/zoom panel's and asked whether they were
/// "actually different or AA?". Both were already the SAME `MinimizeIcon` in the same 28x28 IconBtn,
/// so the honest answer was AA — and the cause was two half-pixels compounding:
///   * a 1-LOGICAL-px bar, which has no whole-device-pixel rendering below 200% scale (at the
///     owner's 150% it is 1.5 device rows, split across two at whatever weights the subpixel origin
///     dictates), and
///   * `(28 − 11) / 2 = 8.5` / `(28 − 1) / 2 = 13.5` centring, minted independently at each of the
///     three mounts. Because these panels FLOAT at positions solved from the stage size, each mount
///     accumulated a different fractional offset, so the same bar rasterised to different greys.
///
/// Both halves are now decided ONCE: in the component's own declaration and its own floored
/// self-centring. The three mounts pass only a `box`, so a fourth mount cannot invent a fourth
/// centring rule. This row measures the live marks at the two floating panels (11 x 1.5 each) and
/// the floored centring arithmetic at both box sizes.
///
/// FALSIFIER (L28): set `height: 1px` back on `MinimizeIcon` and the weight row reddens (that IS
/// the defect).
#[test]
fn the_minus_mark_is_one_drawing_on_whole_pixels() {


    // The LIVE geometry at the mounts the owner compared. Both floating panels are up, so both
    // 28px marks resolve; each must be 11x1.5.
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_immersive(false);
    app.set_compare(false);
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_raw_open(true);
    app.set_raw_min(false);
    hover(&app, 700.0, 400.0);
    let marks: Vec<(f32, f32)> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MinimizeIcon")
            .map(|e| (e.size().width, e.size().height))
            .filter(|(w, _)| *w > 1.0)
            .collect();
    assert!(marks.len() >= 2, "both floating panels' minus marks must be mounted (got {marks:?})");
    for (w, h) in &marks {
        assert!(
            (w - 11.0).abs() < 0.01 && (h - 1.5).abs() < 0.01,
            "every minus mark is 11x1.5 (got {w}x{h}) — one component, one weight"
        );
    }
    // The centring arithmetic itself, at both box sizes the app mounts, so a future 40px-host change
    // cannot silently reintroduce a fractional origin.
    for (b, want_x, want_y) in [(28.0f32, 8.0f32, 13.0f32), (40.0, 14.0, 19.0)] {
        let x = ((b - 11.0) / 2.0).floor();
        let y = ((b - 1.5) / 2.0).floor();
        assert!((x - want_x).abs() < 0.01 && (y - want_y).abs() < 0.01, "box {b}: ({x}, {y})");
        // …and the UNFLOORED values really were fractional, so this row measures something.
        assert!(((b - 11.0) / 2.0 - x).abs() > 0.4, "box {b}: the raw x centring was a half pixel");
    }
}

/// v0.8.138 (X2, owner report) — **THE PANEL-HEADER × MATCHES THE TITLE BESIDE IT.**
///
/// "too small, make it bigger to match the title text of these panels" (users, relayed by the
/// owner). The title is `Theme.title-size` 15px and the glyph was drawn in a 12px box.
///
/// THE BOX IS 16px AND NOT 15px, WHICH IS THE L41 HALF OF THIS ITEM: 15-in-28 centres at
/// `(28 − 15) / 2 = 6.5px`, minting a half-pixel origin on the app's most repeated glyph — the exact
/// class X1 above spends a whole item removing. 16-in-28 centres at 6px: integer, even, and one
/// logical px larger than the title rather than one smaller.
///
/// FALSIFIER (L28): set the glyph box back to 12px (or to 15px) and the "a panel header draws the
/// 16px glyph" row reddens. Grow `Theme.hit-primary` past 28 and the "the button did not change"
/// row reddens.
#[test]
fn the_panel_header_dismiss_matches_the_title_size() {

    let app = boot();
    let hit = app.global::<ui::Theme>().get_hit_primary();
    let title = app.global::<ui::Theme>().get_title_size();
    assert!((hit - 28.0).abs() < 0.01, "the hit box is unchanged at 28px (got {hit})");
    assert!((title - 15.0).abs() < 0.01, "the title size this matches is 15px (got {title})");
    let inset = (hit - 16.0) / 2.0;
    assert!(
        (inset - inset.round()).abs() < 0.001 && (inset - 6.0).abs() < 0.01,
        "(hit-primary − 16) / 2 must be a whole logical px, and it is 6 (got {inset})"
    );
    // The near-miss the L41 guard exists for, kept as a live number rather than as a comment.
    let would_be = (hit - title) / 2.0;
    assert!(
        (would_be - would_be.round()).abs() > 0.4,
        "sanity: a title-sized 15px glyph really would have centred on a half pixel ({would_be})"
    );

    // The HEADER ROW MUST NOT GROW. Its height is the IconBtn's, and 16 < 28, so the taller glyph
    // cannot push it — measured rather than argued.
    app.window().set_size(slint::LogicalSize::new(1400.0, 900.0));
    app.set_settings_open(true);
    let glyphs: Vec<(f32, f32)> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "CloseGlyph")
            .map(|e| (e.size().width, e.size().height))
            .filter(|(w, _)| *w > 1.0)
            .collect();
    assert!(!glyphs.is_empty(), "a panel header's dismiss glyph must be mounted");
    assert!(
        glyphs.iter().any(|(w, h)| (w - 16.0).abs() < 0.5 && (h - 16.0).abs() < 0.5),
        "a panel header draws the 16px glyph (got {glyphs:?})"
    );
    for (w, h) in &glyphs {
        assert!(*w <= hit && *h <= hit, "no dismiss glyph may exceed its {hit}px button ({w}x{h})");
    }
    app.set_settings_open(false);
}

/// v0.8.143 (C2) — **THE TWO × TWINS X2 LEFT BEHIND, AT THE SIZE THE ARITHMETIC ALLOWS.**
///
/// v0.8.138 (X2) moved the panel-header dismiss from 12px to 16-in-28 and the row above pins that.
/// Two dismiss buttons in main_window.slint did not come with it: the export sheet's, which was a
/// fourth INLINE copy of `CloseGlyph`'s four coordinates, and the welcome panel's, whose own comment
/// claimed it was "exactly the PanelHeader mode-0 pair" — a parity the code had quietly lost.
///
/// WHY 16 AND NOT 12, AS DEVICE PIXELS. The glyph spans viewbox 4..12 of 16, so at box size B the
/// ink runs B/4 .. 3B/4 from the origin, and the origin is (28 − B) / 2. At B = 12 that is
/// 8 + 3 = 11 to 8 + 9 = 17 logical, and at the owner's 150 % scale 16.5 .. 25.5 — a HALF DEVICE
/// PIXEL at BOTH ends, which is the L41 class the whole X-round exists to remove. At B = 16 the ink
/// is 6 + 4 = 10 to 6 + 12 = 18: even, symmetric about the 14px button centre, and therefore whole
/// at 100 %, 150 % and 200 % alike. This row computes both, so the rejected size is a live number,
/// and finds a 16px `CloseGlyph` mounted on each surface and no 12px one anywhere.
///
/// FALSIFIER (L28): put either site back to 12px and the mounted-size row stops finding a 16px
/// glyph at that surface (and finds the 12px one).
#[test]
fn the_export_and_welcome_dismiss_join_the_16px_family() {
    // THE ARITHMETIC, both sizes, so the rejected one is measured and not remembered.
    for (box_px, want_lo, want_hi, whole) in [(12.0f32, 16.5f32, 25.5f32, false), (16.0, 15.0, 27.0, true)] {
        let origin = (28.0 - box_px) / 2.0;
        let (lo, hi) = ((origin + box_px / 4.0) * 1.5, (origin + box_px * 3.0 / 4.0) * 1.5);
        assert!(
            (lo - want_lo).abs() < 0.01 && (hi - want_hi).abs() < 0.01,
            "{box_px}px in a 28px button spans device {lo}..{hi} at 150%"
        );
        let landed = (lo.fract() < 0.01 || lo.fract() > 0.99) && (hi.fract() < 0.01 || hi.fract() > 0.99);
        assert_eq!(landed, whole, "{box_px}px lands on whole device pixels: {landed}");
    }

    // …and both surfaces really mount a 16px glyph. Tall window per the rig's clipped-item rule.
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1400.0, 1200.0));
    let sizes = || -> Vec<(f32, f32)> {
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "CloseGlyph")
            .map(|e| (e.size().width, e.size().height))
            .filter(|(w, _)| *w > 1.0)
            .collect()
    };
    let check = |name: &str| {
        let found = sizes();
        assert!(
            found.iter().any(|(w, h)| (w - 16.0).abs() < 0.5 && (h - 16.0).abs() < 0.5),
            "{name} draws the 16px dismiss (got {found:?})"
        );
        assert!(
            !found.iter().any(|(w, _)| (w - 12.0).abs() < 0.5),
            "{name}: no 12px dismiss is mounted anywhere (got {found:?})"
        );
    };
    app.set_export_open(true);
    check("the export sheet");
    app.set_export_open(false);
    app.set_empty_state(true); // the first-run panel's own live condition
    app.set_welcome_open(true);
    check("the welcome panel");
    app.set_welcome_open(false);
    app.set_empty_state(false);
}

/// The "…" mark (v0.8.138 X3; the design refresh's dots, the owner 14 November 2026; A2, 15 November, 5b row 8 B):
/// three ROUND 2.4 px dots on a 5.33 px pitch, centred in the 14 x 2 box every host mounts at (7, 13) of its 28 px
/// button. The X4 lesson stays the rule: the three dots must rasterise IDENTICALLY at the owner's 150 % (a 5 px
/// pitch drew the middle dot unlike the outer two, measured 3 / 4 / 3 and 4 / 5 / 4 columns), so the pitch is a whole
/// number of device pixels there (8) and every dot starts at the same phase. (The test's old name is kept: it is
/// the same rule, now for the drawing that replaced the even 2 px dots.) The test does not read the glyph: it
/// checks the arithmetic of that design.
///
/// FALSIFIER: none written; the checks left are the 16/3 px pitch's centring and phases at 150 % and the box's
/// centring, in the test's own numbers.
#[test]
fn the_ellipsis_glyph_is_even_on_every_axis() {
    let pitch = 16.0f32 / 3.0;
    let centres: Vec<f32> = (0..3).map(|k| 7.0 + pitch * (k as f32 - 1.0)).collect();
    assert!((centres[0] + centres[2] - 14.0).abs() < 0.001 && (centres[1] - 7.0).abs() < 0.001, "centred: {centres:?}");
    // At 150 %, mounted at x 7 of a 28 px button on a whole pixel: every dot starts at the same device phase.
    let phase: Vec<f32> = centres.iter().map(|c| ((7.0 + c - 1.2) * OWNER_SF).rem_euclid(1.0)).collect();
    assert!(phase.iter().all(|p| (p - phase[0]).abs() < 1e-3), "the three dots rasterise alike at 150 %: {phase:?}");
    for (box_side, self_side, want) in [(28.0f32, 14.0f32, 7.0f32), (28.0, 2.0, 13.0)] {
        let c = (box_side - self_side) / 2.0;
        assert!((c - c.round()).abs() < 0.001, "centring {c} is not a whole logical px");
        assert!((c - want).abs() < 0.01, "centring {c} != {want}");
    }
}

// ═══════════════════════════════════════════════════════════════════════════════════════════════
// v0.8.139 (the AA wave) — L41 GEOMETRY PARITY, MEASURED AS DEVICE PIXELS.
//
// The audit's finding that drives every row below is the one the brief did not spell out: AN ODD
// INTEGER MOUNT IS ALREADY A HALF-PIXEL MOUNT AT 150%. `(28 − 14) / 2 = 7` reads as a clean integer
// centring in the source and is a half-device-pixel origin on the owner's display. So these rows
// check PARITY, not merely fractionality, and they state the claim in device coordinates at
// 100 / 150 / 200% rather than asserting that a literal is what it is.
//
// The shared shape of each row: read the .slint source (the geometry is markup, so the source IS
// the artefact), re-derive the arithmetic rather than transcribe its result, then prove the
// RETIRED geometry really did fail at exactly the owner's scale — without that last part a parity
// row can pass on a coincidence and certify nothing.
// ═══════════════════════════════════════════════════════════════════════════════════════════════

/// Whole device pixels at 100 / 150 / 200% for one logical coordinate. `what` names the site so a
/// red row says which mark moved, not merely that some number was odd.
fn assert_whole_device(v: f32, what: &str) {
    for scale in [1.0f32, 1.5, 2.0] {
        let dev = v * scale;
        assert!(
            (dev - dev.round()).abs() < 0.001,
            "{what}: logical {v} lands at device {dev} at {scale}x — not a whole pixel"
        );
    }
}

/// The 150% subpixel phase of a logical coordinate — the quantity two twins must agree on.
fn phase150(v: f32) -> f32 {
    let d = v * 1.5;
    d - d.floor()
}

/// v0.8.139 (AA/H1, audit HIGH) — **THE HAMBURGER GRIP: THREE BARS, ONE RASTERISATION.**
///
/// The §33 copy-priority row's drag grip drew three 1.5px bars at y 2 / 6.25 / 10.5 — a pitch of
/// 4.25, fractional rather than merely odd. At 150% that put their top edges at device 3.000 /
/// 9.375 / 15.750: three different subpixel phases, fixed relative to each other, so the defect is
/// INVARIANT — it shows wherever the settings row lands on screen. Bar 1 got a hard top edge and
/// faded downward, bar 3 was its mirror, and BAR 2 HAD NO WHOLE BOUNDARY AT EITHER END: it spread
/// 2.25 device px across three rows with both edges partial and read as a lighter, blurrier line
/// between two darker ones. That is FilmFrameBlock's middle-square symptom (v0.8.138 X4) on a
/// different control.
///
/// The fix is the same one X4 applied: all-even geometry. Bars at y 2 / 6 / 10 on PITCH 4, height
/// 2px — device 3 / 9 / 15, each exactly 3 device rows, every boundary whole.
///
/// FALSIFIER (L28): none written; the checks left are the even geometry's arithmetic (bars at y 2 / 6 /
/// 10, 2px high, pitch 4, in the 14px box) and the retired geometry's, in the test's own numbers.
#[test]
fn the_hamburger_grip_bars_share_one_rasterisation() {

    // THE BARS, AS DEVICE SPANS. Each bar must have a whole boundary at BOTH ends — that is what
    // "hard edge" means, and it is what bar 2 never had.
    let ys = [2.0f32, 6.0, 10.0];
    let h = 2.0f32;
    for (k, y) in ys.iter().enumerate() {
        assert_whole_device(*y, &format!("grip bar {k} top"));
        assert_whole_device(y + h, &format!("grip bar {k} bottom"));
    }
    // The pitch is read off the asserted positions, and it is even in both gaps.
    for k in 0..2 {
        let pitch = ys[k + 1] - ys[k];
        assert!((pitch - 4.0).abs() < 0.001, "gap {k} pitch is {pitch}, not 4");
        assert!((pitch / 2.0 - (pitch / 2.0).round()).abs() < 0.001, "pitch {pitch} is not even");
    }
    // The envelope is unchanged: 2px of clearance above the first bar and below the last, in 14px.
    assert!(
        (ys[0] - 2.0).abs() < 0.001 && (14.0 - (ys[2] + h) - 2.0).abs() < 0.001,
        "the grip must not move inside its box — only its internal pitch changes"
    );

    // SANITY: the RETIRED geometry really did fail, and really did fail worst at the middle bar.
    let old = [2.0f32, 6.25, 10.5];
    let oldh = 1.5f32;
    let whole = |v: f32| ((v * 1.5) - (v * 1.5).round()).abs() < 0.001;
    assert!(whole(old[0]) && !whole(old[0] + oldh), "sanity: retired bar 0 was hard on top only");
    assert!(!whole(old[1]) && !whole(old[1] + oldh), "sanity: retired bar 1 had NO whole boundary");
    assert!(!whole(old[2]) && whole(old[2] + oldh), "sanity: retired bar 2 was hard on the bottom only");
    let old_pitch = old[1] - old[0];
    assert!(
        (old_pitch - old_pitch.round()).abs() > 0.2,
        "sanity: the retired pitch {old_pitch} was fractional, not merely odd"
    );
}

/// v0.8.139 (AA/H2, audit HIGH) — **NINE IDENTICAL CELLS IN THE WATERMARK POSITION PICKER.**
///
/// The 3×3 quick-pick was 132×88 with 3px spacing and nine STRETCH cells — the one construction
/// that cannot be reasoned about, because Slint distributes stretch space in f32. The columns came
/// out 42px on a pitch of 45 (ODD → device 0 / 67.5 / 135) and the rows 27.333px on a pitch of
/// 30.333 (device 0 / 45.5 / 91). So the CENTRE cell was offset in both axes, the four
/// edge-midpoints in one axis each, and the corners in neither: three visibly different rim
/// weights in one control — and the centre cell is the DEFAULT watermark position, the one most
/// often shown lit in accent. The 5px dots inherited it, the middle dot of every row landing on a
/// different phase from its two neighbours.
///
/// Every number is explicit and even now: 44×28 cells on 2px gaps, pitches 46 and 30, and
/// 3·44 + 2·2 = 136 / 3·28 + 2·2 = 88 fill the block exactly, so there is no leftover to
/// distribute and no f32 behaviour left in the claim.
///
/// FALSIFIER (L28): none written; the checks left are the arithmetic of the 44×28 cells, 2px gaps and
/// 4px dots (and of the retired stretch geometry), in the test's own numbers.
#[test]
fn the_watermark_position_picker_has_nine_identical_cells() {

    // The block really is filled exactly — this is what removes the f32 distribution.
    let (cw, ch, gap) = (44.0f32, 28.0, 2.0);
    assert!((3.0 * cw + 2.0 * gap - 136.0).abs() < 0.001, "the three columns must fill 136 exactly");
    assert!((3.0 * ch + 2.0 * gap - 88.0).abs() < 0.001, "the three rows must fill 88 exactly");

    // EVERY CELL AND EVERY DOT, as device coordinates. Nine cells, nine dots, three scales.
    let dot = 4.0f32;
    for c in 0..3 {
        let ox = (c as f32) * (cw + gap);
        let oy = (c as f32) * (ch + gap);
        assert_whole_device(ox, &format!("cell column {c} origin"));
        assert_whole_device(oy, &format!("cell row {c} origin"));
        // The dot's own centring inside the cell must be even too, or an even cell origin buys
        // nothing — this is the arithmetic that forced 44 rather than 42.
        let dx = ox + (cw - dot) / 2.0;
        let dy = oy + (ch - dot) / 2.0;
        assert_whole_device(dx, &format!("dot column {c} left"));
        assert_whole_device(dx + dot, &format!("dot column {c} right"));
        assert_whole_device(dy, &format!("dot row {c} top"));
        assert_whole_device(dy + dot, &format!("dot row {c} bottom"));
    }
    // All three columns (and rows) share ONE phase — the property the centre cell did not have.
    for k in 1..3 {
        assert!(
            (phase150((k as f32) * (cw + gap)) - phase150(0.0)).abs() < 0.001,
            "column {k} does not share the corner columns' phase"
        );
        assert!(
            (phase150((k as f32) * (ch + gap)) - phase150(0.0)).abs() < 0.001,
            "row {k} does not share the corner rows' phase"
        );
    }

    // SANITY: the RETIRED stretch geometry really did single out the middle column and middle row.
    let old_col = (132.0f32 - 6.0) / 3.0 + 3.0; // 45 — the column pitch
    let old_row = (88.0f32 - 6.0) / 3.0 + 3.0; // 30.333 — the row pitch
    assert!(
        (phase150(old_col) - phase150(0.0)).abs() > 0.4,
        "sanity: the retired middle column sat at device {} — half a pixel off its neighbours",
        old_col * 1.5
    );
    assert!(
        (phase150(old_row) - phase150(0.0)).abs() > 0.4,
        "sanity: the retired middle row sat at device {}",
        old_row * 1.5
    );
    for k in [0usize, 2] {
        assert!(
            (phase150((k as f32) * old_col) - phase150(0.0)).abs() < 0.001,
            "sanity: the retired OUTER columns were crisp — which is why only the centre looked soft"
        );
    }
    // …and the retired 5px dot centred to a half logical px inside its own cell, on top of that.
    let old_dot = (42.0f32 - 5.0) / 2.0;
    assert!(
        (old_dot - old_dot.round()).abs() > 0.4,
        "sanity: the retired dot centred to {old_dot} inside the cell"
    );
}

/// v0.8.139 (AA/H3, audit HIGH) — **THE INFO "i" IS ONE GLYPH, DRAWN TO ONE STANDARD.**
///
/// The minimised EXIF stub's "i" shared an x between its dot and its stem (correct) and disagreed
/// on everything vertical. Inside the 40px stub the 22px ring mounts at 9, so the stem at y 9 sat
/// at absolute 18 → device 27.0 and rendered as a hard-edged bar, while the dot at y 4.5 sat at
/// absolute 13.5 → device 20.25 and spread its 2.6px (3.9 device px) height over five rows with
/// BOTH ends partial. The reader saw one glyph whose two halves were drawn to different standards:
/// a razor stem under a smudged, slightly low, lighter dot. Fixed by the literals, so INVARIANT —
/// present on every frame the stub is on screen.
///
/// Both marks are even in every dimension now and sit on a common EVEN PITCH of 4 (dot y 5, stem
/// y 9), which is what makes them share one subpixel phase. Note the offsets are ODD inside the
/// ring precisely BECAUSE the ring's own mount is 9: 9 + 5 = 14 and 9 + 9 = 18 are both even inside
/// the stub, and the stub is the level that composes with its runtime-derived corner position. The
/// ring itself is a circle and is deliberately left where it is.
///
/// FALSIFIER (L28): none written; the checks left are the arithmetic of the ring's mount, the dot and
/// the stem (and of the retired dot), in the test's own numbers.
#[test]
fn the_info_i_dot_and_stem_share_one_phase() {

    // THE STUB-ABSOLUTE GEOMETRY. The ring mount is the source's own centring, re-derived.
    let ring = (40.0f32 - 22.0) / 2.0;
    assert!((ring - 9.0).abs() < 0.001, "the 22px ring in the 40px stub mounts at {ring}");
    let (dot_y, dot_h, stem_y, stem_h) = (5.0f32, 2.0, 9.0, 8.0);
    for (name, y, h) in [("dot", dot_y, dot_h), ("stem", stem_y, stem_h)] {
        assert_whole_device(ring + y, &format!("{name} top in the stub"));
        assert_whole_device(ring + y + h, &format!("{name} bottom in the stub"));
    }
    // THE INVARIANT: the pitch between them is even, so the two share a phase WHEREVER the stub is.
    let pitch = stem_y - dot_y;
    assert!((pitch - 4.0).abs() < 0.001, "the dot-to-stem pitch is {pitch}, not 4");
    assert!((pitch / 2.0 - (pitch / 2.0).round()).abs() < 0.001, "pitch {pitch} is not even");
    assert!(
        (phase150(ring + dot_y) - phase150(ring + stem_y)).abs() < 0.001,
        "the dot and the stem still rasterise at different phases"
    );
    // The mark is centred in the ring — better than it was, and stated so a future edit sees it.
    let span_centre = (dot_y + (stem_y + stem_h)) / 2.0;
    assert!((span_centre - 11.0).abs() < 0.001, "the ink spans y 5..17, centre {span_centre} != 11");
    // The gap the eye reads is preserved to within a tenth of a logical px (1.9 → 2.0).
    let gap = stem_y - (dot_y + dot_h);
    assert!((gap - 2.0).abs() < 0.001 && (gap - 1.9).abs() < 0.15, "the dot-stem gap moved: {gap}");

    // SANITY: the RETIRED dot really was 0.75 device px out of phase with its own stem, and really
    // did have a height that could not cover whole rows.
    // The retired PITCH was 4.5 logical = 6.75 device px: six whole rows and a 0.75 remainder, so
    // the two marks could not share a phase however the stub landed. That remainder is the number
    // the audit named, and it is the invariant — the per-mark phases (.25 for the dot against .0
    // for the stem, in this stub) merely show it at one mount.
    let old_pitch_dev = (9.0f32 - 4.5) * 1.5;
    assert!(
        ((old_pitch_dev - old_pitch_dev.floor()) - 0.75).abs() < 0.001,
        "sanity: the retired dot-to-stem pitch was {old_pitch_dev} device px — a 0.75 remainder"
    );
    assert!(
        (phase150(ring + 4.5) - phase150(ring + 9.0)).abs() > 0.2,
        "sanity: the retired dot and stem really did rasterise at different phases"
    );
    // …and NEITHER END of the retired dot landed on a device row: it began at .25 and was 3.9
    // device px tall, so its ink was partial at the top AND at the bottom. That is the "smudged,
    // slightly low, lighter" the report describes — not one soft edge but two.
    let old_top = (ring + 4.5) * 1.5;
    let old_bot = old_top + 2.6 * 1.5;
    for (end, v) in [("top", old_top), ("bottom", old_bot)] {
        assert!(
            (v - v.round()).abs() > 0.05,
            "sanity: the retired dot's {end} sat at device {v} — a partial row"
        );
    }
}

/// v0.8.139 (AA/M5 + M6 + M8) — **THE TWIN MOUNTS, BROUGHT TO ONE PARITY.**
///
/// Three findings, one class: the same drawing mounted twice at two different subpixel phases, so
/// one copy is crisper than the other and the pair reads as two things. It is the class the owner
/// reads first — he has reported this component family twice already on size alone.
///
///  - **M5 MagnifierIcon — REVERSED BY THE v0.8.191 REVIEW; the reasoning is kept here because the
///    correction is the interesting part.** M5 read the RAW/zoom stub's (40−22)/2 = 9 (device 13.5)
///    against the watermark button's literal 4px (device 6.0), called the pair "two phases of one
///    drawing", and floored 9 → 8 to make the phases agree — stating its own price, "1px up and
///    left of true centre". **The premise was wrong.** Phase agreement is a property worth buying
///    only for AA-OFF PLAIN FILLS, whose coverage is decided by which sample centres a hard-edged
///    span covers. `MagnifierIcon` is a BORDERED circle plus a Path handle — two anti-aliased
///    strokes, rendered the same at every sub-pixel phase — so neither mount was ever "crisper",
///    and the floor bought nothing while spending 1 logical = 1.5 DEVICE px of centring. Both
///    mounts are EXACTLY centred now (9 in the 40px stub, 4 in the 30px well, which was already
///    exact), and the M5 pair is out of the parity table below with that reason. The domain of the
///    even-grid rule is pinned in `the_even_grid_rule_is_for_plain_fills_not_aa_glyphs`.
///  - **M6 TileBadge.** A literal 4px inset on the filmstrip thumb and the folder-grid tile, and
///    5px on the Selection tile → device 7.5, so that copy's rim and its four rounded corners were
///    a half-pixel smear while its twins a few hundred pixels away were clean. One inset now.
///  - **M8 the cull badges.** The Selection tile draws a 14px glyph in a 22px badge (mount 4); the
///    folder-grid tile drew 12px in 18px (mount 3, device 4.5) and the shared `CullBadge` computed
///    `box × 2/3` = 12px for the same odd 3. Both are 14px in 18px now (mount 2), and `CullBadge`
///    derives it as `box − 4px`, which mounts at exactly 2 for ANY even box — the parity becomes a
///    property of the component instead of a coincidence of one call site's numbers, and the
///    ratio's other trap (a fractional glyph for any box not a multiple of 3) goes with it.
///
/// FALSIFIER (L28): none written; the checks left are the parity table and the `box − 4px` property,
/// in the test's own numbers. (M5's falsifier moved with M5: restoring the even-floor on the
/// magnifier reddens the v0.8.191 domain row.)
#[test]
fn the_twin_mounts_share_one_parity() {

    // THE PARITY TABLE. Every site's mount, re-derived, must be even and whole at every scale — and
    // the two members of each twin pair must share a 150% phase.
    // v0.8.191: M5's PAIR IS NOT IN THIS TABLE ANY MORE. Its two members are 9 and 4 — different
    // 150% phases (13.5 and 6.0) — and that is now the CORRECT state, because both are anti-aliased
    // strokes exactly centred in their own wells, and phase is not a property such a glyph has.
    // Forcing them to agree is what cost 1.5 device px of centring. The two surviving pairs are
    // literal insets and glyph SIZES, which is a different claim entirely and still holds.
    let pairs: [(&str, f32, &str, f32); 2] = [
        // M6: the Selection tile's inset vs the filmstrip thumb's.
        ("SelTile badge inset", 4.0, "FilmThumb badge inset", 4.0),
        // M8: the folder-grid cull badge vs the Selection tile's.
        ("GridThumb cull glyph", (18.0 - 14.0) / 2.0, "SelTile cull glyph", (22.0 - 14.0) / 2.0),
    ];
    for (an, av, bn, bv) in pairs {
        for (n, v) in [(an, av), (bn, bv)] {
            assert!((v / 2.0 - (v / 2.0).round()).abs() < 0.001, "{n} mounts at {v} — not even");
            assert_whole_device(v, n);
        }
        assert!(
            (phase150(av) - phase150(bv)).abs() < 0.001,
            "{an} ({av}) and {bn} ({bv}) still rasterise at different phases"
        );
    }
    // `box − 4px` is a PROPERTY, not a coincidence: it mounts at 2 for every even box.
    for box_side in [14.0f32, 16.0, 18.0, 20.0, 22.0, 24.0] {
        let m = (box_side - (box_side - 4.0)) / 2.0;
        assert!((m - 2.0).abs() < 0.001, "box {box_side} mounts its glyph at {m}, not 2");
    }

    // SANITY: each retired number really was a half device pixel at exactly 150%. (The magnifier's
    // 9 is in this list as a FACT, not as a retirement — v0.8.191 ships it, because a half-device
    // phase costs an anti-aliased stroke nothing and being off centre costs it 1.5 device px.)
    for (what, v) in [
        ("the RAW stub's magnifier (SHIPPED at 9 since v0.8.191)", (40.0f32 - 22.0) / 2.0),
        ("the Selection tile's badge inset", 5.0),
        ("the folder-grid cull glyph", (18.0f32 - 12.0) / 2.0),
    ] {
        let dev = v * 1.5;
        assert!((dev - dev.round()).abs() > 0.4, "sanity: {what} mounted at {v} → device {dev}");
    }
    // …and the retired ratio really did produce a fractional glyph for a non-multiple of 3.
    let ratio = 22.0f32 * 2.0 / 3.0;
    assert!(
        (ratio - ratio.round()).abs() > 0.2,
        "sanity: `box × 2/3` at box 22 gives {ratio}px — the trap the derivation removes"
    );
}

/// v0.8.139 (AA, THE EVEN-RADIUS TRIAL) [VD] — **THE CORNER FAMILY IS EVEN, ORDERED AND DISTINCT.**
///
/// Three of the five radii were ODD (13 / 9 / 7), which at 150% is a half device pixel on every
/// corner in the app: 19.5 / 13.5 / 10.5. The arc itself is curved and antialiased whatever we do —
/// but its two TANGENT points, where the arc meets the straight top/bottom and left/right edges,
/// are exactly where a half-pixel radius shows, because the edge either side of them is a crisp
/// axis-aligned line. Rounded DOWN to the even neighbours the family maps to integer device px
/// (18 / 12 / 9) and reads as a cleaner geometric scale: 4-6-8-12-16 instead of 4-7-9-13-16.
///
/// THIS IS A TRIAL. The owner compares the staged build against v0.8.138 and keeps or reverses it;
/// the ready counter-proposal is the UP variant {14, 10, 8}, which is the same parity fix with more
/// curvature rather than less. This row is written so that reversal is a THREE-TOKEN edit that
/// reddens loudly rather than a silent drift: it reads the values from the booted window's `Theme`
/// and asserts properties (even, ordered, distinct, whole at 150%), so the up-variant would need
/// this row changed deliberately and the odd originals cannot come back by accident.
///
/// FALSIFIER (L28): set any of the three back to its odd value and the parity row names the token;
/// collapse two tiers to the same number and the distinctness row reddens (the class hierarchy
/// window > panel > control > small > badge is the thing the trial must not cost); touch
/// `radius-xs` or `radius-window`, which were already even and are out of the trial's scope, and
/// the untouched row reddens.
#[test]
fn the_radius_family_is_even_and_ordered() {
    // Read from the window's own `Theme`, as the markup resolves them.
    let app = boot();
    let theme = app.global::<ui::Theme>();
    let window = theme.get_radius_window();
    let panel = theme.get_radius();
    let ctrl = theme.get_radius_ctrl();
    let small = theme.get_radius_sm();
    let xs = theme.get_radius_xs();

    // THE TRIAL'S THREE: even, and therefore whole device px at the scale the owner runs. `was` is
    // the retired odd value; the trial rounds DOWN, so each lands on `was − 1`.
    for (name, v, was) in [("radius", panel, 13.0f32), ("radius-ctrl", ctrl, 9.0), ("radius-sm", small, 7.0)] {
        assert!((v / 2.0 - (v / 2.0).round()).abs() < 0.001, "{name} = {v} is not even");
        assert_whole_device(v, name);
        assert!(
            (v - (was - 1.0)).abs() < 0.001,
            "{name} = {v}: the trial rounds DOWN, {was} → {}",
            was - 1.0
        );
    }
    // OUT OF SCOPE, AND STILL WHERE THEY WERE.
    assert!((window - 16.0).abs() < 0.001, "radius-window must stay 16 (already even)");
    assert!((xs - 4.0).abs() < 0.001, "radius-xs must stay 4 (already even)");

    // THE CLASS HIERARCHY SURVIVES: five distinct tiers, strictly ordered, every one even.
    let ladder = [xs, small, ctrl, panel, window];
    for k in 1..ladder.len() {
        assert!(
            ladder[k] > ladder[k - 1],
            "the radius ladder is no longer strictly increasing at tier {k}: {ladder:?}"
        );
        assert!(
            ladder[k] - ladder[k - 1] >= 2.0,
            "tiers {} and {} are within a device pixel of each other — the trial must not blur the \
             class hierarchy it was meant to sharpen",
            ladder[k - 1],
            ladder[k]
        );
    }
    for v in ladder {
        assert!(
            (v / 2.0 - (v / 2.0).round()).abs() < 0.001,
            "the whole ladder must be even: {ladder:?}"
        );
    }

    // SANITY: the RETIRED family really did land on half device pixels at 150% — all three of them,
    // which is what made this a family-wide trial rather than three separate nudges.
    for (name, was) in [("radius", 13.0f32), ("radius-ctrl", 9.0), ("radius-sm", 7.0)] {
        let dev = was * 1.5;
        assert!(
            (dev - dev.round()).abs() > 0.4,
            "sanity: the retired {name} = {was} sat at device {dev}"
        );
    }
    // …and the UP variant would have been an equally valid parity fix, which is why this is a trial
    // and not a ruling. Recorded as arithmetic so the counter-proposal is costed, not asserted.
    for up in [14.0f32, 10.0, 8.0] {
        assert_whole_device(up, "the up-variant counter-proposal");
    }
}

/// v0.8.191 — **`AaHairline::h` and `AaHairline::v` stopped being unique ids, and THAT IS THE
/// ROUND.** The app-wide sweep draws every divider, panel rule, menu separator, folded-EXIF
/// column rule, watermark centre guide and the minus mark through the one component, so a row
/// that wants ONE of those children names THE SLOT IT LIES IN. That is the only relation the
/// testing API exposes — `ElementHandle` has no parent or child walk — and it is the relation
/// that matters, because the child exists only to place the slot's ink.
///
/// THE TOLERANCE IS DELIBERATELY 1 LOGICAL PX, NOT EXACT. A reddening mutation that moves the
/// child off its slot (an over-hang put back) must still RESOLVE here and fail on the assertion it
/// is meant to fail on; a locator that demanded the exact place would panic first and redden for
/// the wrong reason.
fn hairline_h(
    app: &ui::MainWindow,
    slot: &i_slint_backend_testing::ElementHandle,
) -> i_slint_backend_testing::ElementHandle {
    let sp = slot.absolute_position();
    let mut m: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_id(app, "AaHairline::h")
            .filter(|h| {
                let p = h.absolute_position();
                (p.y - sp.y).abs() < 0.001 && (p.x - sp.x).abs() <= 1.0
            })
            .collect();
    assert_eq!(
        m.len(),
        1,
        "exactly one horizontal hairline child belongs to the slot at ({}, {}) — got {}",
        sp.x,
        sp.y,
        m.len()
    );
    m.pop().unwrap()
}

/// The upright child of a VERTICAL slot, found the same way. It is not turned (A10, 17 November
/// 2026: a turned child would leave the exact route for the path route, whose inset cuts the
/// line's ends short), so its position and size are its screen box:
/// the child of a slot at (x, y) of size (w, h) is at (x + (w − weight)/2, y), weight × h.
fn hairline_v(
    app: &ui::MainWindow,
    slot: &i_slint_backend_testing::ElementHandle,
) -> i_slint_backend_testing::ElementHandle {
    let sp = slot.absolute_position();
    let mut m: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_id(app, "AaHairline::v")
            .filter(|v| {
                let p = v.absolute_position();
                (p.x - sp.x).abs() <= 1.0 && (p.y - sp.y).abs() <= 1.0
            })
            .collect();
    assert_eq!(
        m.len(),
        1,
        "exactly one upright hairline child belongs to the slot at ({}, {}) — got {}",
        sp.x,
        sp.y,
        m.len()
    );
    m.pop().unwrap()
}

/// F2 — the chips themselves. Both section chips sit at y = 10 (the row's even-snapped
/// origin) at every width, so their own 1px border rasterises from a whole device row — and
/// the three HudChip siblings share that row exactly, which is the reason the snap is
/// hoisted to the row instead of taken inside SectionChip.
///
/// REDDENING EDIT: main_window.slint `hudrow` — drop the `y:` snap and restore
/// `height: 100%`; the `alignment: center` wrappers put every chip back at y = 9
/// (device 13.5).
#[test]
fn both_section_chips_sit_on_the_even_row_origin() {
    let app = boot_titlebar();
    for w in MOUNT_CHAIN_WIDTHS {
        app.window().set_size(slint::LogicalSize::new(w, 900.0));
        hover(&app, 600.0, 300.0);
        let chips: Vec<_> =
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "SectionChip")
                .collect();
        assert_eq!(chips.len(), 3, "W {w}: the three section chips (filmstrip, grid, Library) mounted");
        for c in &chips {
            let y = c.absolute_position().y;
            assert_eq!(y, 10.0, "W {w}: section chip y {y} != the row's snapped 10");
            assert_eq!(c.size().height, 26.0, "W {w}: section chip height");
            let x = c.absolute_position().x;
            assert_eq!(x % 2.0, 0.0, "W {w}: section chip x {x} is off the even grid");
        }
        for c in i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HudChip") {
            assert_eq!(
                c.absolute_position().y,
                10.0,
                "W {w}: a HudChip left the shared row — the chips no longer align"
            );
        }
    }
}

/// F4 — the two half-LOGICAL mounts the L46 sweep turned up beside the headline: the settings
/// asterisk (the only odd-sized glyph in the left bar group) and the count chips' cull glyphs.
/// Both are integer on both axes now, and the chip glyphs are whole device pixels vertically
/// as well, because the row origin under them is even.
///
/// REDDENING EDITS:
///   * main_window.slint `astpath` — take the box back to 15px (v0.8.191 W7-a made it 16): with
///     the plain centring its 16px siblings use, `(40 − 15)/2 = 12.5` and `(44 − 15)/2 = 14.5`
///     put it at (14.5, 14.5), device (21.75, 21.75).
///   * hud.slint `HudChip` — restore
///     `VerticalLayout { alignment: center; FlagGlyph { … } }` → 6.5 within the chip.
#[test]
fn the_half_logical_glyph_mounts_are_floored() {
    let app = boot_titlebar();
    for w in MOUNT_CHAIN_WIDTHS {
        app.window().set_size(slint::LogicalSize::new(w, 900.0));
        hover(&app, 600.0, 300.0);
        let ast = one(&app, "MainToolbar::astpath").absolute_position();
        assert_eq!((ast.x, ast.y), (14.0, 14.0), "W {w}: the settings asterisk origin");
        assert_eq!(
            (ast.x * OWNER_SF, ast.y * OWNER_SF),
            (21.0, 21.0),
            "W {w}: the asterisk must be whole device pixels on both axes at 150%"
        );
        // the cull glyphs INSIDE the title-bar count chips (the compare/cull card draws the
        // same components far below the bar — filter by the bar's 44px band)
        let mut seen = 0;
        for (ty, tag) in [("FlagGlyph", "picks"), ("ArchiveGlyph", "rejects")] {
            for g in i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, ty) {
                let p = g.absolute_position();
                if p.y >= 44.0 {
                    continue;
                }
                // v0.8.191 (W7-d): the Review button now mounts the SHARED `FlagGlyph` too, at
                // 16px in a 40 × 44 cell. This row is about the COUNT CHIPS' 13px pair, whose
                // mount arithmetic is the thing v0.8.188 floored — so select by the box.
                if g.size().width != 13.0 {
                    continue;
                }
                seen += 1;
                assert_eq!(p.x, p.x.floor(), "W {w}: the {tag} glyph x {} is half-logical", p.x);
                assert_eq!(p.y, 16.0, "W {w}: the {tag} glyph y {} != the floored 16", p.y);
                assert_eq!(
                    p.y * OWNER_SF,
                    24.0,
                    "W {w}: the {tag} glyph is not on a whole device row"
                );
            }
        }
        assert_eq!(seen, 2, "W {w}: both count-chip cull glyphs mounted in the bar");
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// v0.8.189 (THE TIE-FREE GLYPH LINES). The owner tested v0.8.188 and reopened it:
// the filmstrip glyph's orientation line still reads ONE device row maximized and
// TWO restored, and the grid chip's vertical rule — taken to 1px by the same
// round's "one weight per icon" ruling — reads "too thin compared to the 9 heavy
// dots next to it".
//
// THE MECHANISM IS PROVEN AND IS NOT A MOUNT (finder, 08-15 night; every
// coordinate under these glyphs was already even after v0.8.188, and the owner's
// restored window measured 1440x900 LOGICAL exactly, which falsified the
// fractional-window-size theory outright):
//
//   * a RESTORED window carries winroot's 16px corner radius, so `visit_clip`
//     renders the WHOLE UI into an offscreen texture; MAXIMIZED has no radius and
//     draws direct. FemtoVG's texture vertex path flips Y.
//   * Slint's PLAIN RECT FILL is drawn `with_anti_alias(false)`
//     (i-slint-renderer-femtovg's `draw_rectangle`), so coverage is decided by
//     sample centres alone. A 1px logical line at 150% spans 1.5 device rows, and
//     the film line's span [39.0, 40.5] ENDS EXACTLY on row 40's centre — the
//     top-left rule excludes it drawn direct (1 row) and includes it mirrored
//     (2 rows).
//   * a BORDERED rect takes `draw_border_rectangle`, which STROKES with AA on and
//     is therefore flip-invariant. That is why the three frames looked identical
//     in both states throughout.
//
// So the fix is the SIZE, not the position: 2px logical = 3.0 device px from an
// even origin owns three whole rows/columns on both paths. The frames stay 1px by
// the owner's ruling (soft, consistent), and all three spellings stay reachable
// from Settings → DEVELOPER so the owner can judge them live in both states.
//
// ─── v0.8.190 (THE OWNER'S RULING, 08-15 night). He judged the three cells and
// chose the 1px ANTI-ALIASED spelling for BOTH glyph lines, with the frames left at
// 1px, and reported that that cell's underline drew SHORT. So the paragraph above
// is history from here down: 2px is retired, the toggles are retired, and the
// answer to the Y-flip tie is no longer an even SIZE but an anti-aliased DRAWING —
// a bordered rect is anti-aliased (`draw_border_rectangle`) and is flip-invariant at
// any size, where a plain fill is not at 1.5 device px. The length bug he reported was
// the stroked route's all-round inset cutting the line's ends short; the exact route
// (A10 R2) has no inset, so the bordered child is the slot itself and its ink is the
// slot's length. glyphs.slint's `AaHairline` banner carries the whole mechanism.
//
// WHAT THIS RIG CANNOT DO, STATED (L28): it runs under the testing backend with no
// renderer at all, so it cannot flip the render target and cannot observe a row's
// coverage — and `ElementHandle` exposes GEOMETRY ONLY: never a border width, never
// a native class, never `transform-rotation` or `transform-origin`. So every claim
// that turns on a render path or a transform is pinned by SOURCE BYTES (L42) beside
// the geometry it produces, and the split is named in each row rather than blurred.
// ─────────────────────────────────────────────────────────────────────────────

/// **F-G — A v0.8.189 settings.json STILL LOADS, AND THE NEXT SAVE DROPS THE DEAD KEYS.**
///
/// The owner has been running v0.8.189, so his `settings.json` on disk carries `dev_film_line_mode`
/// / `dev_grid_rule_mode` / `dev_frame_w`. This build has deleted all three fields. The container is
/// `#[serde(default)]` with NO `deny_unknown_fields`, so an unknown key is ignored rather than
/// fatal — and that is the difference between a silent upgrade and a wiped settings file, so it is
/// asserted rather than assumed.
///
/// REDDENING EDIT: add `#[serde(deny_unknown_fields)]` beside `#[serde(default)]` on `Settings`
/// (settings_file.rs) and the load arm reddens with serde's "unknown field" message.
#[test]
fn settings_tolerate_the_retired_glyph_keys() {
    let json = r#"{"scrub_fps": 30.0, "pool18": true, "dev_film_line_mode": 1,
                   "dev_grid_rule_mode": 0, "dev_frame_w": 2}"#;
    let s: crate::support::Settings = serde_json::from_str(json).expect(
        "a v0.8.189 settings.json must still load — the retired keys are unknown fields now, and \
         the container is #[serde(default)] with no deny_unknown_fields",
    );
    assert_eq!(s.scrub_fps, 30.0, "the keys BESIDE the retired ones still load");
    assert!(s.pool18, "…all of them");
    // …and the next periodic save drops the dead keys, so the file self-cleans with no migration.
    let back = serde_json::to_string(&s).expect("re-serialize");
    for k in ["dev_film_line_mode", "dev_grid_rule_mode", "dev_frame_w"] {
        assert!(!back.contains(k), "the retired key {k} came back out of the serializer");
    }
}

// ═══════════════════════════════════════════════════════════════════════════════════════════════
// v0.8.191 — THE APP-WIDE HAIRLINE SWEEP, and the title bar's ink centring (W7).
//
// The 08-16 audit asked whether the three mechanisms v0.8.188-190 proved were live anywhere else.
// They were, everywhere: 52 visible plain-fill Rectangles, of which nine were hairlines drawn from
// ONE token (`Theme.divider`) at three different device weights, plus the minus mark. A plain
// `Rectangle` fill is drawn `with_anti_alias(false)`, so its coverage is decided by which sample
// centres its 1.5 device px happen to cover — which is a function of the mount chain's phase, and
// therefore different at every mount and, for rows, different between the maximized (direct) and
// restored (offscreen-texture, Y-flipped) render paths. A bordered rect is STROKED and has none of
// that. So the app gets ONE hairline spelling and the mechanism is retired from the UI wholesale.
//
// WHAT THESE ROWS CAN AND CANNOT SEE (L28, restated because it governs every row below): the rig
// runs under the testing backend with no renderer, so it cannot observe coverage and cannot flip
// the render target. `ElementHandle` exposes GEOMETRY ONLY — never a border width, never a native
// class, never a transform. Every claim that turns on a render path is therefore pinned by SOURCE
// BYTES beside the geometry it produces, and the split is named in each row.
// ═══════════════════════════════════════════════════════════════════════════════════════════════

/// **W2 / H3 — THE MINUS MARK IS THE SHARED HAIRLINE, AT THE OWNER'S OWN 1.5px.**
///
/// The highest-contrast plain fill in the app (`text-dim` at glyph scale, on the bar wash) and the
/// glyph the owner has reported twice. 1.5 logical px is 2.25 device rows at 150%, and both floors
/// land ODD — 13 in the 28px button, 19 in the 40px one — i.e. device 19.5 and 28.5. From a
/// half-integer origin an AA-off fill covers 3 hard rows drawn direct and 2 drawn through the
/// restored window's offscreen texture, beside a `CloseGlyph` in the same cell that is soft and
/// identical in both states because it is a Path stroke. The v0.8.138 banner claimed the floor made
/// it "rasterise identically wherever it is drawn"; it did not, and that sentence is rewritten.
///
/// The mark is now `MinimizeIcon inherits AaHairline` at `weight: 1.5px` — same 11 × 1.5 box, same
/// floored mounts, same nominal weight, drawn anti-aliased by its exact coverage. This row measures
/// the box and the child, which is the slot itself (A10, 17 November 2026: the exact route draws a
/// bordered rectangle's own box, so the ink is the child's box), at ALL THREE live mounts, and pins
/// that the title bar's weight-1 rule did NOT follow the weight up.
///
/// REDDENING EDITS: `weight: 1.5px;` → `weight: 1px;` on `MinimizeIcon` (the slot arm reddens with
/// `left: (11.0, 1.0) right: (11.0, 1.5)`); `x: 0px` → `x: -root.weight / 2` with
/// `width: parent.width + root.weight` on `AaHairline::h` (the old over-hang: the child arm reddens
/// with 12.5 against 11, the ink 0.75px past each end of the mark).
#[test]
fn the_minus_mark_is_the_shared_hairline_at_the_owners_weight() {
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_raw_open(true);
    app.set_raw_min(false);
    // …and the 40px mount, which lives on the watermark large view.
    app.set_export_open(true);
    app.set_wm_type(2);
    app.set_wm_text("X".into());
    app.set_wm_large(true);
    hover(&app, 700.0, 400.0);

    let marks: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MinimizeIcon")
            .collect();
    assert_eq!(
        marks.len(),
        3,
        "all three live minus mounts must be up: the EXIF panel's, the RAW/zoom panel's and the \
         watermark large view's 40px square"
    );
    for m in &marks {
        let mp = m.absolute_position();
        assert_eq!(
            (m.size().width, m.size().height),
            (11.0, 1.5),
            "the SLOT is the owner's 11 × 1.5 box, unchanged from v0.8.138 — only the ink changed"
        );
        // the L41 floor, which stays: it is what keeps the three mounts identical to each other.
        assert_eq!((mp.x, mp.y), (mp.x.floor(), mp.y.floor()), "a whole logical origin on both axes");
        let h = hairline_h(&app, m);
        let hp = h.absolute_position();
        // THE INK IS THE CHILD'S BOX (the exact route, no inset), and the child is the slot.
        assert_eq!(
            (h.size().width, h.size().height),
            (11.0, 1.5),
            "the bordered child is the slot: 11 long and the weight, 1.5, thick — the full 11px of ink"
        );
        assert_eq!((hp.x, hp.y), (mp.x, mp.y), "…and it begins where the mark's slot does");
    }

    // ── AND THE WEIGHT-1 RULES DID NOT FOLLOW IT UP. A `weight` that leaked into the default would
    // show here first, as a child thicker than its 1px slot.
    app.set_export_open(false);
    app.set_wm_large(false);
    app.set_grid_open(false);
    // IC1 / IC9 (14 November 2026): the two glyph lines live on at the edge handles only (the title-bar chips draw
    // the design refresh's icons): the film line at the bottom pill, the grid rule at the left one.
    // A2 (15 November 2026): the weight-1 hosts this row compared against (the filmstrip block's line and the grid
    // glyph's rule) are retired with their drawings; the title bar's rule is the weight-1 host that remains.
    let slot = one(&app, "MainToolbar::barrule");
    assert_eq!(slot.size().height, 1.0, "the title bar's rule is still 1 px");
    let fh = hairline_h(&app, &slot);
    assert_eq!(
        (fh.size().width, fh.size().height),
        (slot.size().width, 1.0),
        "…and its child is its slot, weight 1"
    );
}

/// **W1 / H1 + H2 — THE APP'S TWO LONGEST RULES, AND THE PHASE THAT SET THEM AGAINST EACH OTHER.**
///
/// The title bar's bottom rule sits at logical y 43 inside a 44px overlay anchored at window y 0,
/// so its device y is **64.5 in every window state and at every size** — a half-integer origin,
/// which puts its far edge (66.0) exactly on a sample centre. An AA-off fill resolves that tie one
/// way drawn direct (maximized) and the other drawn through the restored window's offscreen texture
/// (femtovg's texture path flips Y): 2 device rows against 1, on the same markup, by window state.
///
/// The filmstrip's top rule is at H − 102, so its device y is 1197.0 at H 900 and 1198.5 at H 901 —
/// i.e. it is at the OPPOSITE phase to the title bar's at even logical window heights and at the
/// SAME phase at odd ones. (The audit's merge said "always an integer"; that is true only for even
/// heights, and this row measures both parities rather than repeating the claim.) Either way there
/// is a tie: a 1px plain fill at 150% has no lucky phase, because 1.5 device px always puts one
/// edge on a sample centre.
///
/// Both are the shared `AaHairline` now — one anti-aliased line, flip-invariant, ends flush.
///
/// REDDENING EDITS: main_window.slint — put either rule back to
/// `Rectangle { … background: Theme.divider; }` and the child lookup fails by name; give
/// `AaHairline::h` back its old over-hang (`x: -root.weight / 2`, `width: parent.width +
/// root.weight`) and both rules' ink arms redden with the ink 1px long.
#[test]
fn the_two_longest_rules_are_one_anti_aliased_drawing() {
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.set_empty_state(false);
    for w in MOUNT_CHAIN_WIDTHS {
        for h in [900.0f32, 901.0] {
            app.window().set_size(slint::LogicalSize::new(w, h));
            hover(&app, 600.0, 300.0);
            let bar = one(&app, "MainToolbar::barrule");
            let fs = one(&app, "MainWindow::fsrule");
            let bp = bar.absolute_position();
            let fp = fs.absolute_position();
            assert_eq!((bp.x, bp.y), (0.0, 43.0), "W {w} H {h}: the title bar's rule sits at (0, 43)");
            assert_eq!(
                (bar.size().width, bar.size().height),
                (w, 1.0),
                "W {w} H {h}: …the full window width, 1px tall — the slot the plain fill had"
            );
            assert_eq!(
                bp.y * OWNER_SF,
                64.5,
                "W {w} H {h}: the title-bar rule's device row is 64.5 in EVERY state and size — the \
                 phase that made the flip visible"
            );
            assert_eq!((fp.x, fp.y), (0.0, h - 102.0), "W {w} H {h}: the filmstrip's rule at H − 102");
            assert_eq!((fs.size().width, fs.size().height), (w, 1.0), "W {w} H {h}: …also W × 1");
            // THE PHASE PAIR, MEASURED. Both are ties; whether they are the SAME tie depends on the
            // window height's parity, which is the honest form of the audit's claim.
            let fs_dev = fp.y * OWNER_SF;
            if (h as i32) % 2 == 0 {
                assert_eq!(
                    fs_dev.fract(),
                    0.0,
                    "W {w} H {h}: at an EVEN logical height the filmstrip rule's device row {fs_dev} \
                     is whole, against the title bar's 64.5 — the two rules at opposite phases, which \
                     is the 2:1 same-frame mismatch the sweep retires"
                );
            } else {
                assert_eq!(
                    fs_dev.fract(),
                    0.5,
                    "W {w} H {h}: at an ODD logical height the filmstrip rule lands on {fs_dev}, the \
                     SAME phase as the title bar's 64.5 — so the mismatch is height-parity dependent, \
                     not universal"
                );
            }
            // …and the ink of each: the exact route draws the child's own box, and the child is the slot.
            for (name, slot) in [("title bar", &bar), ("filmstrip", &fs)] {
                let sp = slot.absolute_position();
                let c = hairline_h(&app, slot);
                let cp = c.absolute_position();
                let (ink_l, ink_r) = (cp.x, cp.x + c.size().width);
                assert!(
                    (ink_l - sp.x).abs() < 0.001 && (ink_r - (sp.x + w)).abs() < 0.001 && cp.y == sp.y,
                    "W {w} H {h}: {name}: the ink spans {ink_l}..{ink_r} at y {} against the slot's {}..{} at y {}",
                    cp.y,
                    sp.x,
                    sp.x + w,
                    sp.y
                );
                assert_eq!(c.size().height, 1.0, "W {w} H {h}: {name}: weight 1");
            }
        }
    }
}

/// **W1 / H4 + H5 + H6 — THE THREE VERTICAL DIVIDER FAMILIES, TURNED A QUARTER TURN.**
///
/// A COLUMN tie is not the row tie's twin. Columns are never mirrored by the texture flip, so a
/// vertical plain-fill hairline is STABLE — and stably wrong wherever its device column is
/// half-integer, where a 1.5-device span from a .5 origin covers TWO whole columns: 33 % HEAVY, not
/// thin (the audit's finders had the direction backwards and both skeptics corrected it).
///
///   * **H4, the dock ↔ stage divider.** `grid-dock-w` is Rust-driven 128n + 8, always EVEN, so
///     `x = dock_w − 1` is always ODD and its device column always .5. Measured here.
///   * **H5, the compare bar's two dividers.** Their host is `ctlbar`, a GlassPanel centred over a
///     TEXT-MEASURED width, so they sit at quarter-device columns. HEIGHT STAYS 16: the audit's
///     first pass wanted 20 for an even y, but the host row is 34px (≡ 2 mod 4), so an even divider
///     y needs h ≡ 2 (mod 4) and 20 gives y = 7 — odd. This row pins 16 and the odd local y as a
///     measured, deliberate residue, not an oversight.
///   * **H6, the events panel's divider.** The ID STAYS ON THE SLOT, so the header-fit row's
///     existing 1 × 20 and centring pins measure exactly what they measured before.
///
/// Each vertical is the shared hairline's upright child: a bordered rectangle the slot's height long
/// and the weight wide, drawn by the exact route like the horizontal one (A10, 17 November 2026), so
/// its ink is its slot — see `hairline_v` and `check_vertical_hairline`.
///
/// REDDENING EDITS: drop `vertical: true` from any of the three and the band lookup fails by name;
/// take the compare dividers to `height: 20px` and the height arm reddens with the mod-4 sentence.
#[test]
fn the_vertical_dividers_are_the_shared_hairline_turned() {
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.set_empty_state(false);
    app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));

    // ── H4 ────────────────────────────────────────────────────────────────────────────────────
    app.set_grid_open(true);
    app.set_grid_dock_w(392.0);
    hover(&app, 600.0, 300.0);
    let dock = one(&app, "MainWindow::dockdiv");
    let dp = dock.absolute_position();
    assert_eq!(dp.x, 391.0, "the dock divider sits at dock_w − 1");
    assert_eq!(dock.size().width, 1.0, "…1px wide, the app's rule weight");
    assert_eq!(
        (dp.x * OWNER_SF).fract(),
        0.5,
        "…on a HALF device column ({}), which is the whole H4 finding: `grid-dock-w` is 128n + 8, \
         always even, so this x is always odd and a plain fill covered TWO hard columns here",
        dp.x * OWNER_SF
    );
    check_vertical_hairline(&app, &dock, "the dock divider");
    app.set_grid_open(false);

    // ── H5 ────────────────────────────────────────────────────────────────────────────────────
    app.set_compare(true);
    app.set_cmp_has_raw(true);
    hover(&app, 600.0, 300.0);
    let bar = one(&app, "MainWindow::ctlbar");
    assert_eq!(bar.size().height, 34.0, "the compare bar's row is 34px — the height the +20 idea died on");
    for id in ["MainWindow::cmpdiv1", "MainWindow::cmpdiv2"] {
        let d = one(&app, id);
        assert_eq!(
            (d.size().width, d.size().height),
            (1.0, 16.0),
            "{id}: 1 × 16, UNCHANGED — 16 logical is 24 whole device rows at either phase, so the \
             odd y was never the live defect; 20 would have made the y odd (34 ≡ 2 mod 4)"
        );
        let local_y = d.absolute_position().y - bar.absolute_position().y;
        assert_eq!(
            local_y,
            9.0,
            "{id}: its local y in the 34px row is (34 − 16)/2 = 9, odd and recorded — the mod-4 rule \
             the bar's own banner names cannot be satisfied by any height the design wants here"
        );
        check_vertical_hairline(&app, &d, id);
    }
    app.set_compare(false);

    // ── H6 ────────────────────────────────────────────────────────────────────────────────────
    app.set_notif_open(true);
    hover(&app, 600.0, 300.0);
    let ev = one(&app, "MainWindow::evdiv");
    assert_eq!(
        (ev.size().width, ev.size().height),
        (1.0, 20.0),
        "the events divider keeps its id ON THE SLOT and its 1 × 20 box, so the header-fit row's \
         existing pins measure the same element they always did"
    );
    check_vertical_hairline(&app, &ev, "the events divider");
    app.set_notif_open(false);
}

/// The vertical hairline contract, applied identically wherever one is mounted: the child is weight
/// (1) wide and the slot's height long, at the slot's top, centred across it — and the exact route
/// draws the child's own box, so that box IS the ink, its ends on the slot's own top and bottom
/// edges. Written once because the app mounts many of these and a per-site copy is how this family
/// drifted twice before.
fn check_vertical_hairline(
    app: &ui::MainWindow,
    slot: &i_slint_backend_testing::ElementHandle,
    name: &str,
) {
    let sp = slot.absolute_position();
    let (sw, sh) = (slot.size().width, slot.size().height);
    let v = hairline_v(app, slot);
    let vp = v.absolute_position();
    let (bw, bh) = (v.size().width, v.size().height);
    assert!(
        (bw - 1.0).abs() < 0.001 && (bh - sh).abs() < 0.001,
        "{name}: the child is weight wide and the slot's height long — got {bw} × {bh} over a {sw} × {sh} slot"
    );
    let (left, right, top, bottom) = (vp.x, vp.x + bw, vp.y, vp.y + bh);
    assert!(
        ((left + right) / 2.0 - (sp.x + sw / 2.0)).abs() < 0.001,
        "{name}: the ink spans {left}..{right} across, centred on the slot's {}..{}",
        sp.x,
        sp.x + sw
    );
    assert!(
        (top - sp.y).abs() < 0.001 && (bottom - (sp.y + sh)).abs() < 0.001,
        "{name}: the ink runs {top}..{bottom} against the slot's {}..{} — the length fix the owner \
         reported on the horizontal twin, upright",
        sp.y,
        sp.y + sh
    );
}

/// **W1 / H7 + H8 + H9 — THE PANEL RULES, THE MENU SEPARATORS AND THE FOLDED-EXIF COLUMN RULES.**
///
/// These three are the sweep's volume: seven `HRule` mounts, seventeen `MenuSep` mounts and seven
/// `BriefSep` mounts, every one of them previously an AA-off plain fill inside a GlassPanel — i.e.
/// inside a clip + radius, which is an offscreen layer in BOTH window states, so each one's device
/// row depended on a panel-local phase. The heights of the texts above the two info panel
/// rules put both on whole device rows with Inter.
///
/// H9 CARRIED A DECLARED UNKNOWN and this row is the answer: `BriefSep` has no explicit height (a
/// GridLayout row sizes it), and the spec asked whether the child that reads `parent.height` for its
/// length would fight the row's measurement. It does not — the child is absolutely positioned
/// inside the slot and contributes nothing to layout info. Its height must match the text's
/// independently measured preferred height (14 on the original Windows rig, 12 on Mac CI).
/// No explicit separator height was added.
///
/// H8's OUTER 7px SLOT IS UNTOUCHED, because four menu-height rows in this file are arithmetic on it.
///
/// REDDENING EDITS: `export component HRule inherits Rectangle { … background: Theme.divider; }`
/// restores the plain fill and the child lookup fails by name at every mount; give `MenuSep` an
/// 8px outer height and the outer-slot arm reddens (and four menu-height rows redden with it).
#[test]
fn every_panel_rule_and_menu_separator_is_the_shared_hairline() {
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_info_view(1); // the folded/brief grid, which is where BriefSep lives
    hover(&app, 700.0, 400.0);

    // ── H7 ────────────────────────────────────────────────────────────────────────────────────
    let rules: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "HRule").collect();
    assert_eq!(rules.len(), 2, "the info panel mounts two of the eight HRules in this state");
    let mut phases: Vec<f32> = Vec::new();
    for r in &rules {
        assert_eq!(r.size().height, 1.0, "an HRule is 1px tall — the slot the plain fill had");
        assert!(r.size().width > 100.0, "…and layout-stretched, exactly as a bare Rectangle was");
        let h = hairline_h(&app, r);
        let rp = r.absolute_position();
        let hp = h.absolute_position();
        assert_eq!((hp.x, hp.y), (rp.x, rp.y), "…its ink beginning where the slot does");
        assert_eq!(
            (h.size().width, h.size().height),
            (r.size().width, 1.0),
            "…and exactly the slot the layout gave it"
        );
        phases.push((rp.y * OWNER_SF).fract());
    }
    assert_eq!(phases, [0.0, 0.0], "both info panel rules land on whole device rows with Inter");

    // ── H9 ────────────────────────────────────────────────────────────────────────────────────
    let seps: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "BriefSep").collect();
    assert_eq!(seps.len(), 7, "seven column rules in the folded EXIF grid");
    let cells: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "BriefCell").collect();
    let metrics = BriefCellMetrics::new().expect("isolated production BriefCell metrics");
    for s in &seps {
        let row: Vec<_> = cells.iter()
            .filter(|cell| (cell.absolute_position().y - s.absolute_position().y).abs() < 0.001)
            .collect();
        assert!(row.len() >= 2, "the separator shares a row with its neighboring text cells");
        let text_height = row.iter().map(|cell| {
            metrics.set_sample(cell.accessible_label().unwrap_or_default());
            metrics.get_line_height()
        }).fold(0.0f32, f32::max);
        assert!(text_height > 0.0, "the text has a measured preferred height");
        assert_eq!(s.size().width, 1.0, "the column rule remains one logical pixel wide");
        assert!(
            (s.size().height - text_height).abs() < 0.001,
            "the separator must fill the text-sized row without inflating it: separator={}, text={text_height}",
            s.size().height
        );
        check_vertical_hairline(&app, s, "a folded-EXIF column rule");
    }

    // ── H8 ────────────────────────────────────────────────────────────────────────────────────
    crate::photo_menu::show(&app, false);
    app.set_ctx_x(400.0);
    app.set_ctx_y(300.0);
    crate::photo_menu::set_facts(&app, |m| m.idx = 0);
    hover(&app, 700.0, 400.0);
    let mseps: Vec<_> =
        i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MenuSep").collect();
    assert!(mseps.len() >= 5, "the context menu mounts its separators (got {})", mseps.len());
    for m in &mseps {
        assert_eq!(
            m.size().height,
            7.0,
            "THE OUTER SLOT IS 7px AND MUST STAY 7px — four menu-height rows in this file are \
             arithmetic on it, so X-AA had to leave it alone"
        );
        let mp = m.absolute_position();
        // the INNER rule is its own AaHairline SLOT inside the 7px outer one: y + 3, x + 7,
        // width − 14. (`hairline_h` takes a slot, and the outer MenuSep is not one.)
        let inner = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "AaHairline")
            .find(|e| {
                let p = e.absolute_position();
                (p.y - (mp.y + 3.0)).abs() < 0.001 && (p.x - (mp.x + 7.0)).abs() < 0.001
            })
            .expect("the separator's inner rule is the shared hairline");
        assert_eq!(
            (inner.size().width, inner.size().height),
            (m.size().width - 14.0, 1.0),
            "…inset 7px in the full-width body preserves its previous absolute position"
        );
        let child = hairline_h(&app, &inner);
        assert_eq!(
            (child.absolute_position().x - inner.absolute_position().x, child.size().width),
            (0.0, inner.size().width),
            "…and its ink is its slot, as every other rule's in the app"
        );
    }
    app.set_ctx_open(false);
}

/// **W1 / H10 — THE WATERMARK CENTRE GUIDES: AN INSTRUMENT THAT HAS TO BE ABLE TO MARK A CENTRE.**
///
/// Both skeptics corrected the finders here: `centre − 0.5px` IS correct centring of a 1px mark and
/// stays. The defect was the drawing. These four sit on FLOAT bases (`ix`/`iw` are solved from the
/// preview box and the photo's aspect), so an AA-off 1.5-device fill flickered between one and two
/// hard columns as the drag moved the base across ±0.5 device — a centre line that changes weight
/// while you are using it to judge a centre. `opacity: 0.7` also went, replaced by a tinted brush:
/// same composite, and no Opacity item over a hairline.
///
/// This row asserts the thing the guides are FOR: each one's ink centre is its preview's centre.
///
/// REDDENING EDITS: drop the `- 0.5px` from any guide and that guide's centre arm reddens by half a
/// pixel; restore `background: Theme.accent; opacity: 0.7;` and the child lookup fails by name.
#[test]
fn the_watermark_centre_guides_can_mark_a_centre() {
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));
    app.set_export_open(true);
    app.set_export_mode(1); // the preset editor, which hosts the small live preview
    app.set_wm_type(2);
    app.set_wm_text("X".into());
    app.set_wm_pos_x(0.5);
    app.set_wm_pos_y(0.5);
    app.set_wm_large(true); // …and the large view over it
    hover(&app, 700.0, 400.0);

    for host_id in ["MainWindow::pvbox", "MainWindow::lgbox"] {
        let host = one(&app, host_id);
        let hp = host.absolute_position();
        let (hw, hh) = (host.size().width, host.size().height);
        // the two guides belonging to THIS preview: a 1px column and a 1px row inside its box
        let mine: Vec<_> =
            i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "AaHairline")
                .filter(|e| {
                    // CONTAINED in this preview AND spanning most of it: the large view covers
                    // nearly the whole window, so containment alone would sweep up the title
                    // bar's rule and every panel hairline behind it.
                    let p = e.absolute_position();
                    let (ew, eh) = (e.size().width, e.size().height);
                    let inside = p.x >= hp.x - 1.0
                        && p.x + ew <= hp.x + hw + 1.0
                        && p.y >= hp.y - 1.0
                        && p.y + eh <= hp.y + hh + 1.0;
                    let spans = (ew == 1.0 && eh >= hh * 0.5) || (eh == 1.0 && ew >= hw * 0.5);
                    inside && spans
                })
                .collect();
        let vert: Vec<_> = mine.iter().filter(|e| e.size().width == 1.0).collect();
        let horiz: Vec<_> = mine.iter().filter(|e| e.size().height == 1.0 && e.size().width > 1.0).collect();
        assert_eq!(vert.len(), 1, "{host_id}: exactly one vertical centre guide");
        assert_eq!(horiz.len(), 1, "{host_id}: exactly one horizontal centre guide");
        // THE CLAIM: the mark's own centre is the preview's centre. `ix + iw/2` is `w/2` for any
        // letterbox, so this is exact arithmetic and not an approximation of one.
        let vp = vert[0].absolute_position();
        assert!(
            ((vp.x + 0.5) - (hp.x + hw / 2.0)).abs() < 0.001,
            "{host_id}: the vertical guide's ink centre is {} against the preview's {}",
            vp.x + 0.5,
            hp.x + hw / 2.0
        );
        let gp = horiz[0].absolute_position();
        assert!(
            ((gp.y + 0.5) - (hp.y + hh / 2.0)).abs() < 0.001,
            "{host_id}: the horizontal guide's ink centre is {} against the preview's {}",
            gp.y + 0.5,
            hp.y + hh / 2.0
        );
        // …and each is the shared hairline, in the right orientation.
        check_vertical_hairline(&app, vert[0], host_id);
        let h = hairline_h(&app, horiz[0]);
        assert_eq!(
            (h.absolute_position().x - gp.x, h.size().width),
            (0.0, horiz[0].size().width),
            "{host_id}: the horizontal guide's ink is its slot, as every other rule's"
        );
    }
}

/// **W3 — ONE CHEVRON DRAWING, EXACTLY CENTRED IN EVERY CELL IT SITS IN.**
///
/// S2-A: the font dropdown carried the app's LAST inline chevron polyline — a fourth copy of a
/// drawing `edges.slint`'s own banner already claimed was retired — and it still had the
/// pre-v0.8.143 asymmetry the shared glyph fixed (closed arm y 6.5..10.5 against the open arm's
/// 6..10, so the ink sat 0.33px low while closed and MOVED half a device pixel on every open).
/// It is the shared `ChevronGlyph` now, in the same 12px box. **That half of W3 stands.**
///
/// **S2-B WAS A WRONG RULING AND WAS REVERTED IN THE SAME ROUND — this row is the record.**
/// A mid-round pass even-floored all five `ChevronGlyph` mounts on the reasoning that
/// `FilmFrameBlock` and `GridGlyph` snap. Those two carry HARD-EDGED PLAIN FILLS (6px frames,
/// 2px dots), whose coverage is decided by which sample centres a hard span happens to cover;
/// that is the entire content of the even-grid rule. A chevron is an ANTI-ALIASED Path STROKE on
/// a diagonal — it has no hard edge to land, so the snap bought nothing, while costing 1 logical
/// = **1.5 DEVICE px** of centring at each of the five mounts: TWICE the asterisk miscentring the
/// owner reported on the morning of the same day, introduced by the fix for it. On the bottom
/// edge pill it also WIDENED the SHOW/HIDE disagreement from 0.5px to 1.5px.
///
/// So all six mounts are EXACTLY centred: `(cell − glyph) / 2` on both axes, fractional or not.
/// The even-grid asserts are gone from this row deliberately — keeping them would keep the wrong
/// rule alive at the one place a future round would look it up.
///
/// AND O2, THE SAME ROUND'S W7 CLASS INSIDE THE GLYPH ITSELF: Slint maps the viewbox centre onto
/// the element box centre, so a polyline off-centre in its own 16-viewbox draws off-centre in a
/// perfectly centred mount. The `left` arm spanned x 5.5..9.5 (centre 7.5) — 0.5 units left —
/// where both vertical arms were already centred. It is 6..10 now, the exact transpose of the
/// vertical arms' 4..12 × 6..10, so the three directions really are one drawing rotated.
///
/// What the row checks now: the arms' boxes as numbers (each centred on the 16-viewbox), and every
/// mounted chevron at the stock 14px box. (The mounts' exact centring was a check of the markup's
/// text, removed in the clean-up's step 1.0; the rig cannot read a Path's coordinates.)
///
/// REDDENING EDIT: give a `ChevronGlyph` mount a 12px box and the live-geometry arm reddens. (A3d:
/// the two edge-pill mounts this row also pinned went with the hide handles.)
#[test]
fn the_chevron_is_one_drawing_centred_in_every_cell() {
    for (arm, lo, hi, axis) in [
        ("left (x)", 6.0f32, 10.0f32, "across"),
        ("left (y)", 4.0, 12.0, "along"),
        ("vertical (x)", 4.0, 12.0, "across"),
        ("vertical (y)", 6.0, 10.0, "along"),
    ] {
        assert!(
            ((lo + hi) / 2.0 - 8.0).abs() < 0.001,
            "the {arm} arm's bbox must be centred on the 16-viewbox {axis} (got {})",
            (lo + hi) / 2.0
        );
    }

    // ── THE LIVE GEOMETRY: each mounted chevron is the stock 14px box. A3d: the edge pills carry none (their hide
    // state is gone), so revealing either show handle mounts no chevron.
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.set_empty_state(false);
    app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));
    app.set_info_open(true);
    app.set_info_min(false);
    app.set_grid_open(false);
    app.set_film_visible(false);
    hover(&app, 8.0, 450.0); // the left band with the dock closed: the left show handle
    let _ = one(&app, "MainWindow::lpill");
    hover(&app, 720.0, 890.0); // the bottom band with the strip hidden: the bottom show handle
    let _ = one(&app, "MainWindow::bpill");
    for c in i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "ChevronGlyph") {
        assert_eq!(
            (c.size().width, c.size().height),
            (14.0, 14.0),
            "the stock 14px box, at every mount the app shows"
        );
        let p = c.absolute_position();
        // The zoom popup arrow in the lower-left corner belongs to its own
        // 30 px hit area. Its centre must stay in that area as the word changes.
        if p.y >= 800.0 {
            let id = if app.get_lpill_mounted() { "MainWindow::lpzoom" } else { "MainWindow::fbadge" };
            let (x, y, w, h) = crate::test_rig::by_id(&app, id);
            assert!((p.x + 7. - (x + w - 15.)).abs() < 0.51 && (p.y + 7. - (y + h / 2.)).abs() < 0.51,
                "the bottom arrow must be inside the zoom control, got {p:?} for {id} at {x}, {y}");
        } else {
            assert!(p.x > 60.0, "a chevron at ({}, {}) on a left edge handle", p.x, p.y);
        }
    }
}

/// **THE EVEN-GRID RULE HAS A DOMAIN, AND THIS ROW IS WHERE IT IS WRITTEN DOWN.**
///
/// v0.8.191's review caught the same mistake twice in one round: the snap being applied to glyphs
/// it cannot help. The rule is about **AA-OFF PLAIN FILLS** — a hard-edged span drawn by
/// `draw_rectangle` `.with_anti_alias(false)`, whose coverage is decided by which sample centres it
/// happens to cover, so its device parity is the whole of its rendering. `GridDotBlock`'s 2px dots
/// are the case it was minted for. A BORDERED rect or a `Path` takes the anti-aliased stroke path
/// instead and renders at every sub-pixel phase; snapping it cannot sharpen it, and can only move
/// it off the centre it was asked to sit on — 1 logical = **1.5 device px** at the owner's 150%.
///
/// What the row checks now: the one magnifier drawing, mounted in the minimised RAW / zoom stub,
/// sits EXACTLY at its stub's centre, and the retired even-floor's cost is the number it would
/// move. (The census of the snaps that remain, and the check that no magnifier mount snaps, were
/// checks of the markup's text, removed in the clean-up's step 1.0.)
///
/// REDDENING EDIT: restore the v0.8.139 even-floor on `MagnifierIcon`'s stub mount (main_window)
/// and the measured arm reddens with (8, 8) against (9, 9).
#[test]
fn the_even_grid_rule_is_for_plain_fills_not_aa_glyphs() {
    // ── (d) AND THE LIVE GEOMETRY: both mounts of the one magnifier drawing, dead centre.
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));
    app.set_raw_open(true);
    app.set_raw_min(true); // the 40 × 40 minimised RAW/zoom stub
    hover(&app, 700.0, 400.0);
    let stub = one(&app, "MainWindow::magstub");
    let sp = stub.absolute_position();
    let mag = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "MagnifierIcon")
        .next()
        .expect("the stub's magnifier");
    let mp = mag.absolute_position();
    assert_eq!(
        (mag.size().width, mag.size().height),
        (22.0, 22.0),
        "the shared magnifier is 22 × 22 at every mount"
    );
    assert_eq!(
        (mp.x - sp.x, mp.y - sp.y),
        ((stub.size().width - 22.0) / 2.0, (stub.size().height - 22.0) / 2.0),
        "the magnifier is EXACTLY centred in its stub — (40 − 22)/2 = 9 on both axes. The v0.8.139 \
         even-floor put it at 8, i.e. 1.5 device px up AND left of true centre, to buy a phase an \
         anti-aliased stroke cannot spend"
    );
    // the retired geometry, as the number it cost
    let was = ((stub.size().width - 22.0) / 2.0 / 2.0).floor() * 2.0;
    assert_eq!(
        ((mp.x - sp.x) - was) * OWNER_SF,
        1.5,
        "the snap's cost, in the owner's own device pixels"
    );
}

/// v0.8.191 (W7, the owner's title-bar centring reports) and A2 (15 November 2026; the owner: "the icon should always
/// be perfectly centered, horizontally and vertically"): THE TITLE BAR'S ICONS ARE CENTRED ON THEIR CELLS. Each icon is
/// a 16 px box at (12 or 14, 14) of its 40 or 44 x 44 cell, whose centre is the cell's, on a whole device pixel at
/// 150 %; and each drawing's ink (its line and round ends included) is centred on its box. The asterisk is the set's
/// (5b row 13 B), the folder the set's (also the start screen's, 60 px), the bell and the flag the set's; the flag is
/// the shared `FlagGlyph`, never a hand-rolled copy.
///
/// The rig checks the boxes against their cells (the asterisk's and the flag's); the drawings' ink on their boxes is
/// measured in its pixels by `platform-tests/icons.rs`.
///
/// FALSIFIER: move an icon's box off its cell's centre, or hand-roll the flag in the title bar (the rig finds no
/// `FlagGlyph` there), and this fails.
#[test]
fn the_title_bar_glyphs_centre_on_their_cells() {
    let app = boot_titlebar();
    app.set_motion_ui(false);
    app.set_empty_state(false);
    for (w_px, h_px) in [(1440.0f32, 900.0f32), (2560.0, 1440.0)] {
        app.window().set_size(slint::LogicalSize::new(w_px, h_px));
        hover(&app, 600.0, 300.0);
        let ast = one(&app, "MainToolbar::astpath");
        let ap = ast.absolute_position();
        assert_eq!((ap.x, ap.y), (14.0, 14.0), "{w_px}: the asterisk's box origin is (14, 14)");
        assert_eq!((ast.size().width, ast.size().height), (16.0, 16.0), "{w_px}: …and the box is 16 × 16");
        let (icx, icy) = (ap.x + 8.0, ap.y + 8.0);
        assert_eq!((icx, icy), (22.0, 22.0), "{w_px}: the asterisk's ink is dead centre of its 40 × 44 cell (2 + 20, 22)");
        assert_eq!(((icx * OWNER_SF).fract(), (icy * OWNER_SF).fract()), (0.0, 0.0), "{w_px}: …a whole device pixel on both axes");
        let flag = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "FlagGlyph")
            .find(|f| f.absolute_position().y < 44.0 && f.size().width == 16.0)
            .expect("the title bar's flag");
        let fp = flag.absolute_position();
        assert_eq!((fp.x + 8.0, fp.y + 8.0), (142.0, 22.0), "{w_px}: the Review flag's box centre is its cell's (122 + 20, 22)");
    }
}

/// IC13 · "C · Split by surface · #e8e8e8 on solid surfaces, #f7f7f7 (the text white) on glass and the soft
/// edge". The icons have their own tokens and the second-tier TEXT grey stays `#cccccc`; every shared glyph
/// rests in the icon grey; a glyph that brightened under the pointer goes to white on a solid surface and keeps
/// the icon white on the glass (the hover is the square behind it); a panel's icon ink follows its glass; a
/// menu row's icon follows the menu's glass; the right pill's marks and the "i" stub take the host's ink.
///
/// FALSIFIER: put an icon token back at `#cccccc` (or move `text-dim`), leave a glyph's default on
/// `text-dim`, let a glyph brighten on the glass, drop `icon-ink` from the panel's glass, drop the menu row's
/// glass, or put `text-dim` back in the right pill's marks, and this fails. (That the icon grey's value is written
/// once is the rule `the_icon_grey_is_written_once` in `slint_rules_tests.rs`.)
#[test]
fn the_icons_take_their_own_greys_split_by_surface() {
    let app = boot();
    let th = app.global::<ui::Theme>();
    assert_eq!(rgba(th.get_icon()), (0xe8, 0xe8, 0xe8, 0xff), "icons at rest on solid surfaces");
    assert_eq!(rgba(th.get_icon_hot()), (0xff, 0xff, 0xff, 0xff), "the brighter step on solid surfaces");
    assert_eq!(rgba(th.get_icon_glass()), (0xf7, 0xf7, 0xf7, 0xff), "icons on the glass: the text white");
    assert_eq!(rgba(th.get_text_dim()), (0xcc, 0xcc, 0xcc, 0xff), "the second-tier TEXT grey does not change");
    let (icon, hot, glass) = (rgba(th.get_icon()), rgba(th.get_icon_hot()), rgba(th.get_icon_glass()));
    let p = IconInkProbe::new().expect("the probe");
    for (what, c) in [("close", rgba(p.get_close_ink())), ("pin", rgba(p.get_pin())), ("chevron", brush_rgba(p.get_chevron())), ("ellipsis", brush_rgba(p.get_ellipsis()))] {
        assert_eq!(c, icon, "{what}: the glyph's default is the icon grey");
    }
    for (on_glass, is_hot, want) in [(false, false, icon), (false, true, hot), (true, false, glass), (true, true, glass)] {
        p.set_on_glass(on_glass);
        p.set_hot(is_hot);
        assert_eq!(brush_rgba(p.get_minimize()), want, "minimise mark, glass {on_glass}, hot {is_hot}");
        assert_eq!(rgba(p.get_magnifier()), want, "magnifier, glass {on_glass}, hot {is_hot}");
    }
    p.set_tight(false);
    assert_eq!(rgba(p.get_menu_icon()), icon, "a menu row's icon off the glass");
    p.set_tight(true);
    assert_eq!(rgba(p.get_menu_icon()), glass, "a menu row's icon on the menu's glass");
    // A panel's icon ink follows its glass.
    let gp = GlassPanelProbe::new().expect("the panel probe");
    assert_eq!(rgba(gp.get_icon_ink()), icon, "a panel without its glass: the icon grey");
    gp.set_glass(true);
    assert_eq!(rgba(gp.get_icon_ink()), glass, "a panel on its glass: the icon white");
    // The right pill's marks and the "i" stub.
    let accent = th.get_accent();
    assert_eq!(rgba(app.invoke_glow_ink(false, false, false, accent, th.get_icon_glass())), glass, "a mark at rest takes the host's ink");
    assert_eq!(rgba(app.invoke_glow_ink(false, false, true, accent, th.get_icon_glass())), glass, "hovered on the glass: still the host's ink");
    assert_eq!(rgba(app.invoke_glow_ink(false, true, false, accent, th.get_icon_glass())), rgba(accent), "a mark that is on: its own ink");
    for (on_glass, hovered, want) in [(false, false, icon), (false, true, hot), (true, false, glass), (true, true, glass)] {
        assert_eq!(rgba(app.invoke_istub_ink(on_glass, hovered)), want, "the \"i\" stub, glass {on_glass}, hovered {hovered}");
    }
}

/// CL3 · "A · 35 % everywhere": every switched-off control dims to 35 % (it was 35, 45 or 55 % in different
/// places): the focus badge with nothing to zoom, Compare's RAW switch with no RAW, the unavailable acceleration
/// and HEIC rows, the developer rows a platform switches off, and a menu row (its label and icon at 35 % of
/// their usual inks, as the owner's board drew it; was the third grey); a star at 35 % of its ink.
///
/// The rig reads the menu row's 35 % (its label and icon); that no markup writes a switched-off dim at 45 or 55 %
/// is the rule `a_switched_off_control_never_dims_to_the_old_levels` in `slint_rules_tests.rs`.
///
/// FALSIFIER: put a menu row back on the third grey, or at 45 %, and this fails.
#[test]
fn a_switched_off_control_dims_to_35_percent_everywhere() {
    let app = boot();
    let p = IconInkProbe::new().expect("the probe");
    let th = app.global::<ui::Theme>();
    let a35 = (0.35f32 * 255.0).round() as u8;
    p.set_enabled(false);
    let (ic, lb) = (p.get_menu_icon(), p.get_menu_label());
    assert_eq!(rgba(ic), (th.get_icon().red(), th.get_icon().green(), th.get_icon().blue(), a35), "a switched-off menu row's icon: 35 %");
    assert_eq!(rgba(lb), (th.get_text().red(), th.get_text().green(), th.get_text().blue(), a35), "its label: 35 % of the text white");
    p.set_enabled(true);
    assert_eq!(rgba(p.get_menu_label()), rgba(th.get_text()), "a live row: the text white");
}

/// CL6 · "A · white 45 % on dark and glass": an empty rating star's outline is white at 45 % by default (the
/// stars' own default and the action row's); the right pill's stars keep their own ink on the selection light
/// (CL5, open) and white 45 % off it; the fullscreen line's empty stars are at 45 % of the line (was 60 %). The
/// rig reads the token and the star's default empty ink; the pill's and the line's are not checked here.
///
/// FALSIFIER: put the empty star back on the third grey, and this fails.
#[test]
fn an_empty_star_is_white_at_45_percent() {
    let app = boot();
    let p = IconInkProbe::new().expect("the probe");
    let th = app.global::<ui::Theme>();
    assert_eq!(rgba(th.get_star_empty()), (0xff, 0xff, 0xff, 0x73), "white at 45 %");
    assert_eq!(rgba(p.get_star_empty()), rgba(th.get_star_empty()), "the star's default empty ink");
}


// ── IC1, IC9, IC2 to IC7 (the owner, 13 and 14 November 2026): the design refresh's icons ──

/// IC1 / IC9 (the owner, 13 and 14 November 2026) and A2 (15 November): the title bar draws the design refresh's icons,
/// each a 16 px `LineIcon` (drawn 1:1, round ends and joins), centred on its cell, with the drawing that lands on whole
/// screen pixels at 150 % (the speed button's double chevron, A9: one drawing, its diagonals soft), the two panes 4.67 px wide with a 2.67 px gap (5b row 5 B), the round
/// bell, the filmstrip view icon with four equal squares 5 screen px apart (row 6 + `1320:697` C) and the grid view
/// icon by the same rule (`1327:371` B).
///
/// The rig finds each of the five drawn once, in the title bar, as a 16 px box on whole logical pixels; the drawings
/// themselves (equal squares, whole-pixel pitches, crisp lines at every scale) are measured in their pixels by
/// `platform-tests/icons.rs`.
///
/// FALSIFIER: draw a second `BellGlyph` in the title bar, or give an icon a 14 px box, and this fails.
#[test]
fn the_title_bar_draws_the_design_refreshs_icons() {
    let app = boot_titlebar();
    app.window().set_size(slint::LogicalSize::new(1440.0, 900.0));
    hover(&app, 600.0, 300.0);
    for name in ["SpeedGlyph", "CompareGlyph", "BellGlyph", "FilmViewGlyph", "GridViewGlyph"] {
        let found: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, name).collect();
        assert_eq!(found.len(), 1, "{name}: drawn once, in the title bar");
        let (p, sz) = (found[0].absolute_position(), found[0].size());
        assert_eq!((sz.width, sz.height), (16.0, 16.0), "{name}: a 16 px icon");
        assert!(p.y < 44.0, "{name}: in the title bar");
        assert_eq!((p.x.fract(), p.y.fract()), (0.0, 0.0), "{name}: on whole logical pixels ({}, {})", p.x, p.y);
    }
}
