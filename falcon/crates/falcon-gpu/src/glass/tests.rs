//! The glass's plain arithmetic, without a GPU. Each test names the edit that would make it fail.

use super::*;

fn panel() -> GlassShape {
    // The worst-case panel at 1.5x as the previews snap it: 323 x 243 logical -> 485 x 365 device.
    GlassShape { x: 1212.0, y: 739.0, w: 485.0, h: 365.0, radius: 18.0 }
}

fn close(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

// ── shape maths ──────────────────────────────────────────────────────────────────────────────────────

/// Fails if `sd_round_rect` loses the corner term or its sign (e.g. `- r` dropped, or `max` for `min`).
#[test]
fn round_rect_distance_matches_the_python_formula() {
    let (c, hs, r) = ([0.0, 0.0], [100.0, 50.0], 18.0);
    assert!(close(sd_round_rect([0.0, 0.0], c, hs, r), -50.0, 1e-5), "centre: the nearer edge is 50 away");
    assert!(close(sd_round_rect([100.0, 0.0], c, hs, r), 0.0, 1e-5), "on the right edge");
    assert!(close(sd_round_rect([110.0, 0.0], c, hs, r), 10.0, 1e-5), "10 outside the right edge");
    // On the corner diagonal: the corner circle's centre is (82, 32); a point 18 beyond it is on the edge.
    let k = 18.0 / 2f32.sqrt();
    assert!(close(sd_round_rect([82.0 + k, 32.0 + k], c, hs, r), 0.0, 1e-4), "on the rounded corner");
    // The box corner itself is outside a rounded box by r * (sqrt 2 - 1).
    assert!(close(sd_round_rect([100.0, 50.0], c, hs, r), 18.0 * (2f32.sqrt() - 1.0), 1e-4));
}

/// Fails if the normal's tie-break changes from the Python's `qx > qy` (to `>=`), or if the corner case
/// stops normalising.
#[test]
fn normal_matches_the_python_including_its_tie_break() {
    let (c, hs, r) = ([0.0, 0.0], [100.0, 50.0], 18.0);
    assert_eq!(sd_normal([90.0, 0.0], c, hs, r), [1.0, 0.0], "right edge");
    assert_eq!(sd_normal([-90.0, 0.0], c, hs, r), [-1.0, 0.0], "left edge");
    assert_eq!(sd_normal([0.0, 45.0], c, hs, r), [0.0, 1.0], "bottom edge");
    let n = sd_normal([92.0, 42.0], c, hs, r);
    assert!(close(n[0], 2f32.sqrt() / 2.0, 1e-6) && close(n[1], 2f32.sqrt() / 2.0, 1e-6), "corner diagonal: {n:?}");
    // qx == qy inside (both -10): the Python picks the y axis.
    assert_eq!(sd_normal([72.0, 22.0], c, hs, r), [0.0, 1.0]);
    // On the centre line the sign is 0, as numpy's sign(0).
    assert_eq!(sd_normal([0.0, 0.0], c, hs, r), [0.0, 0.0]);
}

/// Fails if coverage stops being `clamp(0.5 - d)` at pixel centres (e.g. `d < 0` as the test), which
/// changes the count of glass pixels for a plain rectangle.
#[test]
fn glass_pixels_of_a_square_box_is_its_area() {
    let s = GlassShape { x: 10.0, y: 20.0, w: 30.0, h: 7.0, radius: 0.0 };
    assert_eq!(glass_pixels(&[s]), 30 * 7);
    // The rounded panel loses its four corners: 4 x (1 - pi/4) x 18^2 ~ 278 pixels, give or take the
    // anti-aliased ones.
    let full = 485u64 * 365;
    let n = glass_pixels(&[panel()]);
    assert!(n < full && full - n > 230 && full - n < 300, "panel glass pixels {n}");
}

// ── the bend ─────────────────────────────────────────────────────────────────────────────────────────

/// Fails if STRONG stops being `0.7 * 22 / depth`, or the profile stops being squared, or depth stops
/// scaling with the scale factor.
#[test]
fn strong_keeps_the_first_previews_total_bend_at_every_depth() {
    for depth in RIM_DEPTHS {
        let p = GlassParams { depth, strength: Strength::Strong, ..Default::default() };
        assert!(close(p.refraction(), 0.7 * 22.0 / depth, 1e-6));
        // 0.7 x 22 logical x 1.5 = 23.1 device px at the very edge, whatever the depth.
        assert!(close(displacement(&p, 0.0), 23.1, 1e-4), "depth {depth}");
        assert_eq!(displacement(&p, depth * 1.5), 0.0, "nothing bends past the rim band");
        // Half way into the band: (1 - 1/2)^2 = 1/4 of the edge's bend.
        assert!(close(displacement(&p, depth * 0.75), 23.1 / 4.0, 1e-4));
    }
    let g = GlassParams { depth: 11.0, strength: Strength::Gentle, ..Default::default() };
    assert!(close(g.refraction(), 0.7, 1e-7));
    assert!(close(displacement(&g, 0.0), 0.7 * 11.0 * 1.5, 1e-5));
}

// ── the tint ─────────────────────────────────────────────────────────────────────────────────────────

/// Fails if E_BRIGHT_3 drifts from lens_dimmer's definition: encode((L(#f7f7f7) + 0.05) / 3 - 0.05).
#[test]
fn e_bright_3_is_the_python_value() {
    let lin = |e: f64| if e <= 0.04045 { e / 12.92 } else { ((e + 0.055) / 1.055).powf(2.4) };
    let enc = |l: f64| if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    let e = enc((lin(247.0 / 255.0) + 0.05) / 3.0 - 0.05);
    assert!((E_BRIGHT_3 as f64 - e).abs() < 1e-6, "{E_BRIGHT_3} vs {e}");
}

/// Fails if DIMMER's clamp or formula changes, or FIXED stops being 0.14.
#[test]
fn dimmer_follows_the_brightness_it_shows_and_fixed_does_not() {
    assert_eq!(tint_alpha(Tint::Dimmer, 0.0), TINT_MIN, "black: the lightest tint");
    assert_eq!(tint_alpha(Tint::Dimmer, E_BRIGHT_3), TINT_MIN, "at the limit: still the lightest");
    assert!(close(tint_alpha(Tint::Dimmer, 0.9), 1.0 - E_BRIGHT_3 / 0.9, 1e-6), "in between");
    assert_eq!(tint_alpha(Tint::Dimmer, 1.0), 1.0 - E_BRIGHT_3 / 1.0);
    assert!(tint_alpha(Tint::Dimmer, 1.0) < TINT_MAX, "white needs 0.437, under the 0.45 cap");
    for b in [0.0, 0.5, 1.0] {
        assert_eq!(tint_alpha(Tint::Fixed, b), 0.14);
    }
    assert!(close(lum([1.0, 0.0, 0.0]), 0.2126, 1e-7) && close(lum([0.0, 0.0, 1.0]), 0.0722, 1e-7));
}

// ── frost taps ───────────────────────────────────────────────────────────────────────────────────────

fn bilinear_1d(a: &[f32], x: f32) -> f32 {
    // Pixel centres at i + 0.5, clamp to edge (glass_previews.bilinear).
    let xc = (x - 0.5).clamp(0.0, (a.len() - 1) as f32);
    let i = xc.floor() as usize;
    let j = (i + 1).min(a.len() - 1);
    let f = xc - i as f32;
    a[i] * (1.0 - f) + a[j] * f
}

fn speckle(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) as f32 / (1u32 << 24) as f32
        })
        .collect()
}

/// Fails if TWOWAY's kernel width rule changes (radius = ceil(3 sigma) rounded down to even): 9 taps at
/// sigma 1.5 device px (f_twoway), 13 at 2.0 and 17 at 2.5 (frost_soften.gauss), i.e. 5, 7 and 9 reads
/// per pass for the logical sigmas 1.0, 4/3 and 5/3 at 1.5x.
#[test]
fn twoway_width_follows_the_sigma() {
    assert_eq!(twoway_radius(1.5), 4);
    assert_eq!(twoway_radius(2.0), 6);
    assert_eq!(twoway_radius(2.5), 8);
    let reads: Vec<usize> = TWOWAY_SIGMAS
        .iter()
        .map(|s| {
            let p = GlassParams { frost: Frost::TwoWay, twoway_sigma: *s, ..Default::default() };
            1 + 2 * twoway_pairs(p.twoway_sigma_device()).1.len()
        })
        .collect();
    assert_eq!(reads, vec![5, 7, 9]);
    assert!(close(GlassParams { twoway_sigma: 4.0 / 3.0, ..Default::default() }.twoway_sigma_device(), 2.0, 1e-6));
    assert!(twoway_radius(0.1) >= 2, "always at least one pair");
}

/// Fails if a TWOWAY pair offset or weight is computed wrongly (e.g. offsets as plain tap indices, or
/// the kernel not normalised over the taps kept): at every trial sigma the linear reads must equal the
/// Python's truncated Gaussian exactly on the pixel grid.
#[test]
fn twoway_pairs_equal_the_truncated_gaussian() {
    let a = speckle(96, 7);
    for sigma in [1.5f32, 2.0, 2.5] {
        let k = twoway_kernel(sigma);
        let r = k.len() - 1;
        let sum = k[0] + 2.0 * k[1..].iter().sum::<f32>();
        assert!(close(sum, 1.0, 1e-6), "sigma {sigma}");
        assert!(close(k[1] / k[0], (-1.0 / (2.0 * sigma * sigma)).exp(), 1e-6));
        let (w0, pairs) = twoway_pairs(sigma);
        assert_eq!(pairs.len(), r / 2);
        for i in 12..84 {
            let x = i as f32 + 0.5;
            let full: f32 = (-(r as i32)..=r as i32).map(|t| k[t.unsigned_abs() as usize] * a[(i + t) as usize]).sum();
            let lin = w0 * bilinear_1d(&a, x)
                + pairs.iter().map(|&(w, o)| w * (bilinear_1d(&a, x - o) + bilinear_1d(&a, x + o))).sum::<f32>();
            assert!(close(full, lin, 1e-5), "sigma {sigma} pixel {i}: {full} vs {lin}");
        }
    }
    let (_, p15) = twoway_pairs(1.5);
    assert!(close(p15[0].1, 1.3393, 1e-3) && close(p15[1].1, 3.1748, 1e-3), "offsets {p15:?}");
}

/// Fails if FIVE's offset stops being 1.6 device px at 1.5x or stops scaling with the scale.
#[test]
fn five_offset_scales_with_the_scale() {
    assert!(close(five_offset(1.5), 1.6, 1e-7));
    assert!(close(five_offset(2.0), 1.6 * 2.0 / 1.5, 1e-6));
}

/// Fails if HALF's corner reads move (e.g. to `c +- 0.5`) or the half grid's centres stop sitting at
/// `start + 2k + 1`: then a half texel is no longer half_down's mean of device pixels 2m-1 .. 2m+2.
#[test]
fn half_reads_average_the_four_by_four_block_of_half_down() {
    // 2D raster, anchor 0 (the photo at the stage origin): frost_methods.half_down's block for half
    // texel m is device pixels 2m-1 ..= 2m+2 on each axis.
    let (w, h) = (40usize, 30usize);
    let a: Vec<f32> = speckle(w * h, 11);
    let at = |x: f32, y: f32| {
        // 2D bilinear with pixel centres at i + 0.5
        let xc = (x - 0.5).clamp(0.0, (w - 1) as f32);
        let yc = (y - 0.5).clamp(0.0, (h - 1) as f32);
        let (x0, y0) = (xc.floor() as usize, yc.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (xc - x0 as f32, yc - y0 as f32);
        let r0 = a[y0 * w + x0] * (1.0 - fx) + a[y0 * w + x1] * fx;
        let r1 = a[y1 * w + x0] * (1.0 - fx) + a[y1 * w + x1] * fx;
        r0 * (1.0 - fy) + r1 * fy
    };
    let (sx, nw) = half_grid(10.0, 30.0, 0.0);
    let (sy, _) = half_grid(8.0, 20.0, 0.0);
    assert_eq!(sx, 6.0, "anchor 0: the tile starts on an even pixel, 4 before the shape");
    assert_eq!(nw, 14, "covers 6 .. 34");
    for ky in 0..4 {
        for kx in 0..nw as usize - 1 {
            let (cx, cy) = (sx + 2.0 * kx as f32 + 1.0, sy + 2.0 * ky as f32 + 1.0);
            let four = 0.25 * (at(cx - 1.0, cy - 1.0) + at(cx + 1.0, cy - 1.0) + at(cx - 1.0, cy + 1.0) + at(cx + 1.0, cy + 1.0));
            let (mx, my) = (((cx - 1.0) / 2.0) as usize, ((cy - 1.0) / 2.0) as usize);
            let mut block = 0.0;
            for yy in 2 * my - 1..=2 * my + 2 {
                for xx in 2 * mx - 1..=2 * mx + 2 {
                    block += a[yy * w + xx];
                }
            }
            assert!(close(four, block / 16.0, 1e-5), "half texel ({mx},{my})");
        }
    }
    // The glass reads the half picture at q / 2 relative to the tile: a device pixel centre (x + 0.5)
    // lands at half coordinate (x + 0.5 - start) / 2, as half_up's (xs + 0.5) / 2 when start is 0.
    assert_eq!((13.5 - 0.0) / 2.0, 6.75);
}

/// Fails if the half grid stops following the photo (anchor ignored) or stops covering 4 px beyond the
/// shape on both sides (2 for the glass's read near the edge, one more half texel for the tent).
#[test]
fn half_grid_follows_the_photo_and_covers_the_shape() {
    for anchor in [0.0, 0.25, 1.0, 1.75, -3.5, 101.3] {
        for (lo, hi) in [(10.0, 30.0), (11.0, 30.0), (10.5, 29.25)] {
            let (s, n) = half_grid(lo, hi, anchor);
            assert!(close((s - anchor).rem_euclid(2.0), 0.0, 1e-4) || close((s - anchor).rem_euclid(2.0), 2.0, 1e-4));
            assert!(s <= lo - 4.0 + 1e-4 && s > lo - 6.0, "start {s} for {lo}, anchor {anchor}");
            let end = s + 2.0 * n as f32;
            assert!(end >= hi + 4.0 - 1e-4 && end < hi + 6.0, "end {end} for {hi}");
        }
    }
}

/// Fails if HALF SOFT's tent reads move off the corners between half texels (e.g. to +- 1): four reads
/// at +- half a texel must equal frost_soften.half_soft's conv_sep(d, [0.25, 0.5, 0.25]).
#[test]
fn soft_tent_reads_are_the_three_by_three_tent() {
    let (w, h) = (24usize, 18usize);
    let d = speckle(w * h, 3);
    let at = |x: f32, y: f32| {
        let xc = (x - 0.5).clamp(0.0, (w - 1) as f32);
        let yc = (y - 0.5).clamp(0.0, (h - 1) as f32);
        let (x0, y0) = (xc.floor() as usize, yc.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (xc - x0 as f32, yc - y0 as f32);
        let r0 = d[y0 * w + x0] * (1.0 - fx) + d[y0 * w + x1] * fx;
        let r1 = d[y1 * w + x0] * (1.0 - fx) + d[y1 * w + x1] * fx;
        r0 * (1.0 - fy) + r1 * fy
    };
    let k = [0.25f32, 0.5, 0.25];
    for j in 1..h - 1 {
        for i in 1..w - 1 {
            let (cx, cy) = (i as f32 + 0.5, j as f32 + 0.5);
            let four = 0.25 * (at(cx - 0.5, cy - 0.5) + at(cx + 0.5, cy - 0.5) + at(cx - 0.5, cy + 0.5) + at(cx + 0.5, cy + 0.5));
            let mut tent = 0.0;
            for (b, kb) in k.iter().enumerate() {
                for (a, ka) in k.iter().enumerate() {
                    tent += ka * kb * d[(j + b - 1) * w + (i + a - 1)];
                }
            }
            assert!(close(four, tent, 1e-5), "texel ({i},{j})");
        }
    }
    // SOFT applies to HALF only, and adds the tent pass.
    let soft = GlassParams { softness: Softness::Soft, ..Default::default() };
    assert!(soft.soft() && soft.passes() == 3);
    assert_eq!(GlassParams { softness: Softness::Normal, ..Default::default() }.passes(), 2);
    let tw = GlassParams { frost: Frost::TwoWay, softness: Softness::Soft, ..Default::default() };
    assert!(!tw.soft() && tw.passes() == 3);
}

// ── the frost curve ──────────────────────────────────────────────────────────────────────────────────

/// Fails if a curve shape changes (SMOOTH k^2 (3 - 2k), LATE k^3, EARLY 1 - (1 - k)^3) or stops being
/// clamped to 0..1.
#[test]
fn curve_shapes_are_frost_curves() {
    for k in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
        assert!(close(CurveShape::Smooth.eval(k), k * k * (3.0 - 2.0 * k), 1e-6));
        assert!(close(CurveShape::Late.eval(k), k * k * k, 1e-6));
        assert!(close(CurveShape::Early.eval(k), 1.0 - (1.0 - k).powi(3), 1e-6));
    }
    for c in CurveShape::ALL {
        assert_eq!(c.eval(-1.0), 0.0, "{}", c.name());
        assert_eq!(c.eval(2.0), 1.0, "{}", c.name());
    }
    assert!(CurveShape::Late.eval(0.5) < CurveShape::Smooth.eval(0.5));
    assert!(CurveShape::Early.eval(0.5) > CurveShape::Smooth.eval(0.5));
}

/// Fails if the floor stops being the strength at the edge, the width stops counting in rim depths (in
/// device px), or the curve stops being skipped when it changes nothing (floor 1, or no frost).
#[test]
fn frost_strength_rises_from_the_floor_over_the_width() {
    let mk = |floor: f32, width: f32, shape: CurveShape| GlassParams {
        softness: Softness::Soft,
        curve: FrostCurve { floor, width, shape },
        ..Default::default()
    };
    // rim 11 logical at 1.5x: depth 16.5 device px
    let p = mk(0.30, 1.0, CurveShape::Smooth);
    assert!(close(p.frost_strength(0.0), 0.30, 1e-6), "the floor at the edge");
    assert!(close(p.frost_strength(16.5), 1.0, 1e-6), "full where the bend ends");
    assert!(close(p.frost_strength(100.0), 1.0, 1e-6), "uniform inside");
    assert!(close(p.frost_strength(8.25), 0.30 + 0.70 * 0.5, 1e-6), "half way: smoothstep 0.5");
    let wide = mk(0.30, 2.0, CurveShape::Smooth);
    assert!(close(wide.frost_strength(16.5), 0.30 + 0.70 * 0.5, 1e-6), "width 2: half way at one depth");
    assert!(close(wide.frost_strength(33.0), 1.0, 1e-6));
    assert!(close(mk(0.0, 1.0, CurveShape::Late).frost_strength(8.25), 0.125, 1e-6));
    assert!(close(mk(0.15, 2.0, CurveShape::Early).frost_strength(8.25), 0.15 + 0.85 * (1.0 - 0.75f32.powi(3)), 1e-6));
    // Uniform: no curve, no second read.
    let uni = mk(1.0, 1.0, CurveShape::Smooth);
    assert_eq!(uni.curve_shape(), None);
    assert_eq!(uni.frost_strength(0.0), 1.0);
    assert_eq!(GlassParams::default().curve, FrostCurve::UNIFORM, "uniform is the default");
    let none = GlassParams { frost: Frost::None, curve: FrostCurve { floor: 0.3, width: 1.0, shape: CurveShape::Smooth }, ..Default::default() };
    assert_eq!(none.curve_shape(), None, "with no frost, clear and frost are the same read");
    assert_eq!(p.curve_shape(), Some(CurveShape::Smooth));
    assert_eq!(CURVE_FLOORS, [1.0, 0.45, 0.30, 0.15, 0.10, 0.0]);
    assert_eq!(CURVE_WIDTHS, [1.0, 2.0]);
}

/// Fails if `light` stops scaling both the lit edge and the inner stroke, or `sheen` stops removing only
/// the broad bevel term (0.10 x LIGHT_INT x max(ndl, 0) x prof), or either lands in the wrong uniform.
#[test]
fn light_scales_the_lit_edge_and_sheen_switches_the_bevel() {
    let base = GlassParams::default();
    // At the very edge of the lit top-left corner: ndl = 1, t = 0, d = 0, prof = 1.
    let (spec, stroke) = lit_edge(&base, 1.0, 0.0, 0.0, 1.0);
    assert!(close(spec, 0.45 + 0.045, 1e-6) && close(stroke, 0.14, 1e-7), "as previewed: {spec} {stroke}");
    let half = GlassParams { light: 0.5, ..base };
    let (s2, k2) = lit_edge(&half, 1.0, 0.0, 0.0, 1.0);
    assert!(close(s2, spec / 2.0, 1e-6) && close(k2, 0.07, 1e-7), "light 0.5 halves both");
    let no_sheen = GlassParams { sheen: false, ..base };
    assert!(close(lit_edge(&no_sheen, 1.0, 0.0, 0.0, 1.0).0, 0.45, 1e-6), "no sheen: the bevel term goes");
    // Inside the lit band but past the 2.5 logical px edge band, only the sheen is left.
    assert!(close(lit_edge(&base, 1.0, 6.0, -6.0, 0.25).0, 0.045 * 0.25, 1e-6));
    assert_eq!(lit_edge(&no_sheen, 1.0, 6.0, -6.0, 0.25).0, 0.0);
    // The far (bottom-right) side: half strength, no sheen there in any case.
    assert!(close(lit_edge(&base, -1.0, 0.0, 0.0, 1.0).0, 0.225, 1e-6));
    assert_eq!(LIGHTS, [1.0, 0.5]);
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams { light: 0.5, sheen: false, ..base }, need);
    assert_eq!((raw.g.extra[3], raw.g.frost_k[3]), (0.5, 0.0));
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &base, need);
    assert_eq!((raw.g.extra[3], raw.g.frost_k[3]), (1.0, 1.0));
}

/// Step 2. Fails if the tint's easing stops using the frost curve's width and shape (e.g. reads the frost's
/// own floor, or skips when the frost curve is uniform), if "Same" stops leaving the tint exactly as it
/// was, or if the floor or the shadow strength land anywhere but the free slots the shader reads.
#[test]
fn tint_at_the_edge_follows_the_frost_curve_geometry_and_shadow_strength_packs() {
    // tint_shadow.py: a * (floor + (1 - floor) * EARLY(t / 22 logical)), WIDE EARLY at rim 11, 1.5x.
    let p = GlassParams {
        curve: FrostCurve { floor: 1.0, width: 2.0, shape: CurveShape::Early },
        tint_floor: 0.3,
        ..Default::default()
    };
    let early = |k: f32| 1.0 - (1.0 - k.clamp(0.0, 1.0)).powi(3);
    for t in [0.0f32, 3.0, 8.25, 16.5, 24.0, 33.0, 60.0] {
        let want = 0.3 + 0.7 * early(t / 33.0);
        assert!(close(p.tint_strength(t), want, 1e-6), "t {t}: {} vs {want}", p.tint_strength(t));
    }
    assert!(close(p.tint_strength(0.0), 0.3, 1e-6), "the floor at the very edge");
    // Whatever the frost's own floor and method: the geometry is the curve row's.
    let frost_floored = GlassParams { curve: FrostCurve { floor: 0.10, ..p.curve }, frost: Frost::None, ..p };
    assert_eq!(frost_floored.tint_strength(8.25), p.tint_strength(8.25));
    let band_smooth = GlassParams { curve: FrostCurve { floor: 1.0, width: 1.0, shape: CurveShape::Smooth }, ..p };
    assert!(close(band_smooth.tint_strength(8.25), 0.3 + 0.7 * 0.5, 1e-6), "width 1, smoothstep half way");
    // Same: exactly 1 everywhere, so the tint is step 1's.
    let same = GlassParams { tint_floor: 1.0, ..p };
    for t in [0.0f32, 5.0, 50.0] {
        assert_eq!(same.tint_strength(t), 1.0);
    }
    assert_eq!(GlassParams::default().tint_floor, 1.0, "the renderer's default is Same");
    assert_eq!(GlassParams::default().shadow_a, SH_A, "…and today's shadow");
    assert_eq!(TINT_FLOORS, [1.0, 0.6, 0.3, 0.0]);
    assert_eq!(SHADOW_STRENGTHS, [0.55, 0.40, 0.28, 0.18]);
    // Packing: defaults leave every step-1 slot as it was (shadow.w 0 = the shader's skip).
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    let def = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams::default(), need);
    assert_eq!(def.g.shadow, [9.0, 6.0, 0.55, 0.0]);
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams { shadow_a: 0.18, ..p }, need);
    assert!(close(raw.g.shadow[2], 0.18, 1e-7) && close(raw.g.shadow[3], 0.7, 1e-6), "{:?}", raw.g.shadow);
    assert_eq!(raw.g.sizes2[2], 3.0, "EARLY's code");
    assert_eq!(raw.g.sizes2[3], 2.0 * 16.5, "the curve's width in device px");
    assert_eq!(raw.g.sizes2[..2], def.g.sizes2[..2], "the TWOWAY atlas size is untouched");
}

/// Follow-up to step 2. Fails if `scrim_skip` stops reaching the right shape's `misc.y` (or reaches every
/// shape), or if its default stops being "every shape reads the scrim".
#[test]
fn a_shape_under_the_scrim_is_marked_in_its_own_slot() {
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    let def = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams::default(), need);
    assert!(def.shapes.iter().all(|s| s.misc[1] == 0.0), "default: every shape reads the scrim");
    let p = GlassParams { scrim_skip: 0b10, ..Default::default() };
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &p, need);
    assert_eq!([raw.shapes[0].misc[1], raw.shapes[1].misc[1], raw.shapes[2].misc[1]], [0.0, 1.0, 0.0]);
    assert_eq!(raw.shapes[1].misc[0], def.shapes[1].misc[0], "the radius stays");
}

// ── layout ───────────────────────────────────────────────────────────────────────────────────────────

fn worst_case() -> Vec<GlassShape> {
    vec![
        panel(),
        GlassShape { x: 27.0, y: 1053.0, w: 880.0, h: 51.0, radius: 18.0 },
        GlassShape { x: 27.0, y: 27.0, w: 242.0, h: 51.0, radius: 18.0 },
    ]
}

fn inside(inner: [i64; 4], outer: [i64; 4]) -> bool {
    inner[0] >= outer[0] && inner[1] >= outer[1] && inner[0] + inner[2] <= outer[0] + outer[2] && inner[1] + inner[3] <= outer[1] + outer[3]
}

fn apart(a: [u32; 4], b: [u32; 4]) -> bool {
    a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1]
}

fn i64s(v: [u32; 4]) -> [i64; 4] {
    [v[0] as i64, v[1] as i64, v[2] as i64, v[3] as i64]
}

/// Fails if the shadow margin stops being 3 sigma + drop (33 device px at 1.5x) or loses its floor of
/// 1 + the widest TWOWAY radius (17), which keeps every frost tile inside its canvas tile.
#[test]
fn shadow_margin_is_three_sigma_plus_the_drop() {
    assert_eq!(shadow_margin(1.5), 33);
    assert_eq!(shadow_margin(1.0), 22);
    assert_eq!(shadow_margin(2.0), 44);
    assert_eq!(shadow_margin(0.5), 17);
}

/// Fails if tiles overlap, leave the canvas, or a frost tile leaves its shape's canvas tile (then the
/// frost atlases, sized from the canvas, could overflow or overlap) - for many shape mixes and anchors.
#[test]
fn layout_keeps_every_tile_inside_and_apart() {
    let mut sets = vec![worst_case()];
    let r = speckle(400, 5);
    for k in 0..40 {
        let mut s = Vec::new();
        for j in 0..(1 + k % 8) {
            let v = |n: usize| r[(k * 9 + j * 4 + n) % r.len()];
            s.push(GlassShape {
                x: (v(0) * 2000.0).floor() + if k % 3 == 0 { 0.5 } else { 0.0 },
                y: (v(1) * 1200.0).floor(),
                w: 40.0 + (v(2) * 600.0).floor(),
                h: 40.0 + (v(3) * 300.0).floor(),
                radius: 18.0,
            });
        }
        sets.push(s);
    }
    for (si, shapes) in sets.iter().enumerate() {
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            let need = canvas_size_for(shapes, scale, 1400);
            for (anchor, rows) in [([0.0, 0.0], 4), ([0.5, 1.25], 6), ([1.9, 0.1], 16)] {
                let lay = layout(shapes, scale, anchor, need, rows).unwrap_or_else(|e| panic!("set {si}: {e}"));
                let half_size = half_atlas_size(need);
                for (i, l) in lay.iter().enumerate() {
                    assert!(inside(i64s(l.canvas), [0, 0, need.0 as i64, need.1 as i64]), "set {si} tile {i} leaves the canvas");
                    assert!(inside(i64s(l.half), [0, 0, half_size.0 as i64, half_size.1 as i64]), "set {si} half tile {i}");
                    // frost tiles inside the canvas tile, in canvas space
                    assert!(inside(i64s(l.htile), i64s(l.canvas)), "set {si} across tile {i}");
                    assert!(inside(i64s(l.vtile), i64s(l.canvas)), "set {si} down tile {i}");
                    // and each tile's stage position matches its canvas position
                    assert_eq!(l.vtile[0] as i64 - l.canvas[0] as i64, (l.v_org[0] - l.canvas_org[0]) as i64);
                    assert_eq!(l.htile[1] as i64 - l.canvas[1] as i64, (l.h_org[1] - l.canvas_org[1]) as i64);
                    for (j, m) in lay.iter().enumerate().skip(i + 1) {
                        assert!(apart(l.canvas, m.canvas), "set {si}: canvas tiles {i} and {j} overlap");
                        assert!(apart(l.half, m.half), "set {si}: half tiles {i} and {j} overlap");
                        assert!(apart(l.htile, m.htile), "set {si}: across tiles {i} and {j} overlap");
                    }
                }
            }
        }
    }
}

/// Fails if the canvas tile stops covering the shape plus the shadow margin, or its stage origin and
/// the returned tile disagree.
#[test]
fn canvas_tile_is_the_shape_plus_its_shadow() {
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    assert_eq!(lay[0].canvas_org, [1212 - 33, 739 - 33]);
    assert_eq!([lay[0].canvas[2], lay[0].canvas[3]], [485 + 66, 365 + 66]);
    assert_eq!(lay[0].canvas[..2], [0, 0]);
    // The long pill does not fit beside the panel in 1400 px, so it starts the second row.
    assert_eq!(lay[1].canvas[..2], [0, 431 + GUTTER]);
    assert!(matches!(layout(&shapes, 1.5, [0.0, 0.0], (need.0, need.1 - 1), 4), Err(LayoutError::CanvasTooSmall { .. })));
    // 32 shapes fit (the owner, 3 December 2026: "increase it to a impossible number like 32"); the 33rd is an error
    // the caller falls back on for one frame.
    let thirty_two = vec![GlassShape { w: 60.0, h: 30.0, ..panel() }; 32];
    assert!(layout(&thirty_two, 1.5, [0.0, 0.0], (10_000, 10_000), 4).is_ok());
    let thirty_three = vec![GlassShape { w: 60.0, h: 30.0, ..panel() }; 33];
    assert!(matches!(layout(&thirty_three, 1.5, [0.0, 0.0], (10_000, 10_000), 4), Err(LayoutError::TooManyShapes(33))));
    // The across tile carries the kernel's rows above and below the down tile.
    assert_eq!(lay[0].htile[3], lay[0].vtile[3] + 8);
    assert_eq!(lay[0].h_org[1], lay[0].v_org[1] - 4);
}

// ── parameter packing ────────────────────────────────────────────────────────────────────────────────

/// Fails if a member is added to or reordered in the uniform structs without the WGSL (every member is
/// a vec4, so the sizes and offsets below are the WGSL layout).
#[test]
fn uniform_layout_matches_the_wgsl() {
    // Step 3 added one vec4 (`hover`) at the end of the globals; stage 5a eight (TWOWAY pairs 8..23)
    // and one (`mat`: the ceiling, the backdrop flag); the darkened glass one (`dim`, 13 November); the
    // adaptive darkened glass two (`adapt`, `adapt2`); grouped markers two for their output tile.
    assert_eq!(std::mem::size_of::<GlobalsRaw>(), 30 * 16);
    // Step 3 added two vec4s at the end of each shape (the selection glow) and then three more (the
    // opened panel's button backings).
    // Brief 4 added one more (a shape's own rim); the adaptive darkened glass two (`meas`, `mtile`).
    assert_eq!(std::mem::size_of::<ShapeRaw>(), 17 * 16);
    assert_eq!(std::mem::offset_of!(ShapeRaw, tint), 16 * 16);
    assert_eq!(std::mem::size_of::<UniformsRaw>(), 30 * 16 + MAX_SHAPES * 17 * 16);
    assert_eq!(std::mem::offset_of!(ShapeRaw, meas), 14 * 16);
    assert_eq!(std::mem::offset_of!(ShapeRaw, mtile), 15 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, adapt), 26 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, adapt2), 27 * 16);
    assert_eq!(std::mem::offset_of!(ShapeRaw, rim), 13 * 16);
    assert_eq!(std::mem::offset_of!(ShapeRaw, light), 8 * 16);
    assert_eq!(std::mem::offset_of!(ShapeRaw, back_a), 10 * 16);
    assert_eq!(std::mem::offset_of!(UniformsRaw, shapes), 30 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, taps_hi), 16 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, weights_hi), 20 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, mat), 24 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, dim), 25 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, hover), 15 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, look), 5 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, taps), 7 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, weights), 9 * 16);
    assert_eq!(std::mem::offset_of!(GlobalsRaw, sizes), 12 * 16);
    assert_eq!(MAX_PAIRS, 24, "taps0..taps5 and weights0..weights5 in the WGSL hold 24 each");
    assert_eq!(std::mem::offset_of!(ShapeRaw, hv_org), 7 * 16);
    // The WGSL text declares the same counts.
    let globals = WGSL.split("struct Globals {").nth(1).and_then(|s| s.split("};").next()).expect("Globals");
    assert_eq!(globals.matches("vec4<f32>").count(), 30);
    let shape = WGSL.split("struct Shape {").nth(1).and_then(|s| s.split("};").next()).expect("Shape");
    assert_eq!(shape.matches("vec4<f32>").count(), 17);
    // One count of shapes: the WGSL's constant is glass.rs's, and every array of shapes, the ease requests and the
    // strength row read it (no literal count left).
    assert_eq!(MAX_SHAPES, 32);
    assert!(WGSL.contains(&format!("const MAX_SHAPES: u32 = {MAX_SHAPES}u;")));
    assert!(WGSL.contains("array<Shape, MAX_SHAPES>") && WGSL.contains("requests: array<vec4<f32>, MAX_SHAPES>"));
    for src in [WGSL, GATED_WGSL] {
        assert!(!src.contains("vec2<f32>(16.0, 1.0)") && src.contains("vec2<f32>(f32(MAX_SHAPES), 1.0)"), "the strength row is MAX_SHAPES wide");
    }
    // The uniform block fits the binding every device Falcon asks for guarantees (WebGL2's downlevel limits: 16384).
    let size = std::mem::size_of::<UniformsRaw>();
    assert_eq!(size, 9184);
    assert!(size as u64 <= crate::app_base_limits().max_uniform_buffer_binding_size, "{size} bytes");
}

/// Fails if a parameter lands in the wrong slot (e.g. depth in logical px, refraction GENTLE for STRONG,
/// the shadow's sigma not halved, DIMMER's flag inverted).
#[test]
fn parameters_pack_into_the_slots_the_shader_reads() {
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    let p = GlassParams {
        depth: 8.0,
        prism: true,
        twoway_sigma: 4.0 / 3.0,
        curve: FrostCurve { floor: 0.3, width: 2.0, shape: CurveShape::Early },
        ..Default::default()
    };
    let raw = pack([1.0, 2.0, 3.0, 4.0], None, [0.04, 0.04, 0.04], [0.0; 4], &shapes, &lay, &p, need);
    assert_eq!(raw.g.photo_rect, [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(raw.g.outside[3], 0.0, "no region tile");
    assert_eq!(raw.g.look, [12.0, 0.7 * 22.0 / 8.0, 1.5, 1.0]);
    assert_eq!(raw.g.tint[3], 1.0, "DIMMER");
    assert_eq!(raw.g.tint[0], 16.0 / 255.0);
    assert_eq!(raw.g.shadow, [9.0, 6.0, 0.55, 0.0]);
    assert_eq!(raw.g.frost_k[0], 1.6, "FIVE offset");
    let (w0, pairs) = twoway_pairs(2.0);
    assert_eq!(raw.g.frost_k[1], w0, "TWOWAY centre weight at sigma 2.0 device px");
    assert_eq!(raw.g.frost_k[2], 3.0, "three pairs");
    assert_eq!((raw.g.taps[2], raw.g.weights[2]), (pairs[2].1, pairs[2].0));
    assert_eq!((raw.g.taps[3], raw.g.weights[3]), (0.0, 0.0), "unused pairs weigh nothing");
    assert_eq!(raw.g.extra, [3.0, 0.3, 2.0 * 12.0, 1.0], "shapes, floor, width in device px, light");
    let s = raw.shapes[0];
    assert_eq!(s.geo, [1212.0 + 242.5, 739.0 + 182.5, 242.5, 182.5]);
    assert_eq!(s.misc[0], 18.0);
    assert_eq!(s.org[..2], [(1212 - 33) as f32, (739 - 33) as f32]);
    assert_eq!(raw.shapes[3].geo, [0.0; 4], "unused slots stay empty");
    let fixed = GlassParams { tint: Tint::Fixed, shadow: false, ..Default::default() };
    let raw = pack([0.0; 4], Some([5.0, 6.0, 7.0, 8.0]), [0.0; 3], [0.0; 4], &shapes, &lay, &fixed, need);
    assert_eq!(raw.g.tint[3], 0.0);
    assert_eq!(raw.g.look[3], 0.0);
    assert_eq!(raw.g.outside[3], 1.0);
    assert_eq!(raw.g.region_rect, [5.0, 6.0, 7.0, 8.0]);
}

/// Step 3: each shape's hover amount lands in its own `misc.z` (SNAP) or `misc.w` (LIFT), the targets in
/// `hover`, and the defaults pack exactly as before (zeros). FALSIFIER: swap the two weights, index the
/// amounts by anything but the shape, or pack a target for the look that is not chosen.
#[test]
fn hover_amounts_and_targets_pack_per_shape() {
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    let def = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams::default(), need);
    assert_eq!(def.g.hover, [0.0; 4]);
    assert!(def.shapes.iter().all(|s| s.misc[2] == 0.0 && s.misc[3] == 0.0), "defaults: no hover anywhere");
    let mut hover = [0.0; MAX_SHAPES];
    hover[1] = 0.4;
    let snap = GlassParams { hover_look: HoverLook::Snap { tint: SNAP_TINT }, hover, ..Default::default() };
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &snap, need);
    assert_eq!(raw.g.hover, [0.45, 0.0, 0.0, 0.0]);
    assert_eq!((raw.shapes[0].misc[2], raw.shapes[1].misc[2], raw.shapes[1].misc[3]), (0.0, 0.4, 0.0));
    let lift = GlassParams { hover_look: HoverLook::Lift { stroke: LIFT_STROKE, shadow: LIFT_SHADOW }, hover, ..Default::default() };
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &lift, need);
    assert_eq!(raw.g.hover, [0.0, 0.32, 0.55, 0.0]);
    assert_eq!((raw.shapes[1].misc[2], raw.shapes[1].misc[3], raw.shapes[2].misc[3]), (0.0, 0.4, 0.0));
    let none = GlassParams { hover, ..Default::default() };
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &none, need);
    assert_eq!((raw.g.hover, raw.shapes[1].misc[2], raw.shapes[1].misc[3]), ([0.0; 4], 0.0, 0.0), "NONE ignores the amounts");
}

/// Step 3, the selection glow: a shape's light packs as centre and half size, then radius, sigma and
/// strength; no light (the default) packs zeros, so the shader skips it. FALSIFIER: pack the light into
/// another shape, the corner instead of the centre, or a strength for a light of no size.
#[test]
fn a_light_packs_into_its_own_shape() {
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    let def = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams::default(), need);
    assert!(def.shapes.iter().all(|s| s.light2[2] == 0.0), "no light anywhere by default");
    let mut lights = [GlassLight::default(); MAX_SHAPES];
    lights[2] = GlassLight { x: 100.0, y: 40.0, w: 200.0, h: 30.0, radius: 16.5, sigma: 6.0, strength: LIGHT_STRENGTH };
    lights[1] = GlassLight { x: 5.0, y: 5.0, w: 0.0, h: 30.0, radius: 3.0, sigma: 1.0, strength: 0.5 };
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams { lights, ..Default::default() }, need);
    assert_eq!(raw.shapes[2].light, [200.0, 55.0, 100.0, 15.0]);
    assert_eq!(raw.shapes[2].light2, [15.0, 6.0, 0.82, 0.0], "the radius is held to the half height");
    assert_eq!(raw.shapes[1].light2[2], 0.0, "a light of no size is no light");
    assert_eq!(raw.shapes[0].light2[2], 0.0);
}

/// Step 3, the button backings pack as two centres and half sizes, then the two levels, the radius and
/// the cap; none by default. FALSIFIER: swap the levels, pack a corner instead of a centre, or a cap for
/// a shape that has no backing.
#[test]
fn a_backing_packs_into_its_own_shape() {
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    let def = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams::default(), need);
    assert!(def.shapes.iter().all(|s| s.back_k[3] == 0.0), "no backing by default");
    let mut backings = [GlassBacking::default(); MAX_SHAPES];
    backings[0] = GlassBacking { rects: [[10.0, 20.0, 105.0, 39.0], [130.0, 20.0, 129.0, 39.0]], v: BACKING_V, radius: 9.0, cap: BACKING_CAP };
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams { backings, ..Default::default() }, need);
    assert_eq!(raw.shapes[0].back_a, [62.5, 39.5, 52.5, 19.5]);
    assert_eq!(raw.shapes[0].back_b, [194.5, 39.5, 64.5, 19.5]);
    assert_eq!(raw.shapes[0].back_k, [0.18, 0.10, 9.0, 0.75]);
    assert_eq!(raw.shapes[1].back_k[3], 0.0);
}

/// Step 3, DIM FIRST's highlight curve: the identity up to the knee (0.60 x E_BRIGHT_3), continuous at it,
/// never above E_BRIGHT_3, never decreasing, and nearly at the ceiling for white. The tint modes pack as
/// the shader reads them, and only the two DIM FIRST steps switch the compression on (13 November: the
/// darkened glass packs no fill and its own switch, 2).
/// FALSIFIER: move the knee, drop the `(ceil - knee)` scale of the exponent (the curve passes the
/// ceiling or jumps at the knee), pack DIM FIRST as FIXED, or switch the compression on for DIMMER.
#[test]
fn dim_first_compresses_highlights_under_the_ceiling() {
    let ceil = E_BRIGHT_3;
    let knee = 0.60 * ceil;
    for i in 0..=1000 {
        let l = i as f32 / 1000.0;
        let d = dim_luma(l);
        if l <= knee {
            assert_eq!(d, l, "identity under the knee at {l}");
        }
        assert!(d <= ceil + 1e-6, "never above the ceiling: {l} -> {d}");
        assert!(d <= l + 1e-6, "never brighter: {l} -> {d}");
        if i > 0 {
            assert!(d >= dim_luma((i - 1) as f32 / 1000.0) - 1e-7, "never decreasing at {l}");
        }
    }
    assert!((dim_luma(knee + 1e-4) - (knee + 1e-4)).abs() < 1e-4, "continuous at the knee");
    assert!(dim_luma(1.0) > ceil - 0.03, "white nearly at the ceiling: {}", dim_luma(1.0));
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    for (tint, w, dim) in
        [(Tint::Dimmer, 1.0, 0.0), (Tint::Fixed, 0.0, 0.0), (Tint::DimFirst, 2.0, 1.0), (Tint::DimFirstThin, 0.0, 1.0), (Tint::Glass, 2.0, 2.0)]
    {
        let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams { tint, ..Default::default() }, need);
        assert_eq!((raw.g.tint[3], raw.g.hover[3]), (w, dim), "{tint:?}");
    }
    assert_eq!((tint_alpha(Tint::DimFirst, 0.9), tint_alpha(Tint::DimFirstThin, 0.9)), (0.0, 0.14));
    assert_eq!(tint_alpha(Tint::Glass, 0.9), 0.0, "the darkened glass: no fill");
}

/// THE DARKENED GLASS (13 November, "GLASS 40; GLASS 15"). The direct formula `enc(lin(x) t)` gives the
/// model's values (`dim_glass.py`, pinned in the brief) for both strengths, and its three numbers (k, x_t)
/// are the model's; the shader's three-piece form (`darken_pieces`, the WGSL's `darken` in f32) agrees with
/// the direct formula over the whole range in steps of 1/100 000, the pieces meet at their joints, and the
/// two strengths are the named constants.
/// FALSIFIER: use the sRGB curve's 0.04045 as the upper joint instead of x_t (the band of dark values
/// takes the straight line), drop the `- 0.055` of the straight piece, take k as t^(1/2.2), or darken the
/// encoded value (`x t`) everywhere, and this fails.
#[test]
fn the_darkened_glass_is_the_models_function_and_its_pieces_are_exact() {
    assert_eq!((PANEL_TRANSMISSION, MENU_TRANSMISSION), (0.40, 0.15), "GLASS 40 for panels and pills, GLASS 15 for menus");
    // (t, k, x_t, [(x, f(x))])
    type Pinned<'a> = (f64, f64, f64, &'a [(f64, f64)]);
    let pinned: [Pinned; 2] = [
        (
            0.40,
            0.682_639_891,
            0.084_824_685,
            &[
                (1.0, 0.665_185_085),
                (247.0 / 255.0, 0.643_768_931),
                (0.8, 0.528_657_107),
                (0.6, 0.392_129_128),
                (0.4, 0.255_601_150),
                (0.2, 0.119_073_172),
                (0.1, 0.050_809_183),
                (0.06, 0.025_304_131),
                (0.04, 0.016),
                (0.02, 0.008),
                (0.0, 0.0),
            ],
        ),
        (
            0.15,
            0.453_633_053,
            0.155_412_153,
            &[
                (1.0, 0.423_582_871),
                (0.8, 0.332_856_261),
                (0.6, 0.242_129_650),
                (0.4, 0.151_403_039),
                (0.2, 0.060_676_429),
                (0.1, 0.019_424_236),
                (0.06, 0.009_489_049),
                (0.04, 0.006),
                (0.02, 0.003),
                (0.0, 0.0),
            ],
        ),
    ];
    for (t, k, xt, values) in pinned {
        for &(x, want) in values {
            let got = darken(x, t);
            assert!((got - want).abs() < 2e-9, "t {t}: f({x}) = {got:.9}, the model's {want:.9}");
        }
        let c = darken_consts(t as f32);
        assert_eq!(c[0], t as f32);
        assert!((f64::from(c[1]) - k).abs() < 1e-7, "t {t}: k {} vs {k}", c[1]);
        assert!((f64::from(c[2]) - xt).abs() < 1e-7, "t {t}: x_t {} vs {xt}", c[2]);
        // The three pieces against the direct formula, over the whole range.
        let mut worst = 0.0f64;
        for i in 0..=100_000 {
            let x = i as f32 / 100_000.0;
            let d = (f64::from(darken_pieces(x, c)) - darken(f64::from(x), t)).abs();
            worst = worst.max(d);
        }
        assert!(worst < 1e-6, "t {t}: the pieces differ from the formula by {worst:e}");
        // The joints: the pieces meet (each piece evaluated on both sides agrees to float precision).
        let [tf, kf, xtf] = c;
        let straight = |x: f32| kf * (x + 0.055) - 0.055;
        let sliver = |x: f32| 12.92 * tf * ((x + 0.055) / 1.055).powf(2.4);
        assert!((straight(xtf) - sliver(xtf)).abs() < 1e-6, "t {t}: the upper joint");
        assert!((sliver(0.04045) - 0.04045 * tf).abs() < 1e-6, "t {t}: the lower joint");
        // Teeth: the band of dark values is really there (x_t well above the toe's 0.04045), so the sweep
        // above did test the third piece.
        assert!(xtf > 0.04045 + 0.04, "t {t}: x_t {xtf}");
        eprintln!("t {t}: k {kf}, x_t {xtf}, worst difference {worst:e}");
    }
    // The darkened glass passes the same share of the light at every brightness: lin(f(x)) / lin(x) = t.
    for x in [0.02f64, 0.1, 0.3, 0.5, 0.7, 0.9, 1.0] {
        let lin = |e: f64| if e <= 0.04045 { e / 12.92 } else { ((e + 0.055) / 1.055).powf(2.4) };
        assert!((lin(darken(x, 0.4)) / lin(x) - 0.4).abs() < 1e-9, "the same share at {x}");
    }
}

/// The darkened glass's strength is data: each material's transmission lands in the `dim` lane as its three
/// numbers (no pipeline constant), whatever the Tint step; `check_params` refuses a transmission of 0, below
/// 0, above 1 or NaN, and takes both named strengths and 1.
/// FALSIFIER: pack the transmission itself into `dim.y` (k), make it an `override`, or let `check_params`
/// take 0 or NaN.
#[test]
fn the_transmission_is_data_and_out_of_range_is_refused() {
    let shapes = [panel()];
    let lay = layout(&shapes, 1.5, [0.0, 0.0], (2048, 2048), 0).expect("fits");
    for t in [PANEL_TRANSMISSION, MENU_TRANSMISSION] {
        let p = GlassParams { tint: Tint::Glass, transmission: t, ..Default::default() };
        let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &p, (2048, 2048));
        let c = darken_consts(t);
        assert_eq!(raw.g.dim, [c[0], c[1], c[2], 0.0], "t {t}");
        assert!(check_params(&p).is_ok(), "t {t}");
    }
    // Read from the uniforms, and no override carries it.
    // (13 November, the adaptive glass: read once per fragment into `DIM_T` / `DIM_K` by `set_dim`.)
    assert!(WGSL.contains("DIM_T = u.g.dim.x;") && WGSL.contains("DIM_K = u.g.dim.y;"), "the shader reads the `dim` lane");
    let overrides: Vec<&str> = WGSL.lines().filter(|l| l.trim().starts_with("override ")).collect();
    assert!(overrides.iter().all(|l| !l.contains("TRANS") && !l.contains("DIM") && !l.contains("dim")), "{overrides:?}");
    assert!(check_params(&GlassParams { transmission: 1.0, ..Default::default() }).is_ok(), "1 = clear glass");
    for bad in [0.0, -0.4, 1.01, f32::NAN] {
        let e = check_params(&GlassParams { transmission: bad, ..Default::default() }).expect_err("refused");
        assert!(e.to_string().contains("transmission"), "{bad}: {e}");
    }
}

/// Brief 4, T4: a shape's own rim packs as its depth in device px and its refraction, in its own slot;
/// none by default; THIN n's refraction is the panels' STRONG bend at 11 px (1.4).
/// FALSIFIER: pack the depth in logical px, or into another shape.
#[test]
fn a_shapes_own_rim_packs_into_its_slot() {
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    let def = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams::default(), need);
    assert!(def.shapes.iter().all(|s| s.rim == [0.0; 4]), "no own rim by default");
    let mut rims = [ShapeRim::default(); MAX_SHAPES];
    rims[1] = ShapeRim { depth: 6.0, refraction: THIN_REFRACTION };
    let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &GlassParams { rims, ..Default::default() }, need);
    assert_eq!(raw.shapes[1].rim, [9.0, 1.4, 0.0, 0.0]);
    assert_eq!(raw.shapes[0].rim, [0.0; 4]);
    assert!((THIN_REFRACTION - 1.4).abs() < 1e-6 && (THIN_REFRACTION * 6.0 - 15.4 * 6.0 / 11.0).abs() < 1e-5, "THIN 6: 8.4 px at the very edge");
}

/// Fails if a WGSL `override` is added without a value from Rust, or a Rust constant is renamed: naga
/// refuses a pipeline whose overrides lack values, so every override must be in `constants()`.
#[test]
fn every_wgsl_override_gets_its_value_from_rust() {
    let key = |frost, curve, prism| GlassKey { frost, soft: false, curve, prism };
    let names: Vec<&str> = constants(key(Frost::Half, None, false)).iter().map(|(n, _)| *n).collect();
    let declared: Vec<&str> = WGSL
        .lines()
        .filter_map(|l| l.trim().strip_prefix("override "))
        .map(|l| l.split(':').next().expect("name").trim())
        .collect();
    assert_eq!(declared.len(), names.len(), "{declared:?} vs {names:?}");
    for d in &declared {
        assert!(names.contains(d), "override {d} has no value");
    }
    let c = constants(key(Frost::Five, Some(CurveShape::Late), true));
    assert!(c.contains(&("FROST", 2.0)) && c.contains(&("PRISM", 1.0)) && c.contains(&("CURVE", 2.0)));
    assert!(constants(key(Frost::Half, None, false)).contains(&("CURVE", 0.0)));
}

// ── stage 5a ─────────────────────────────────────────────────────────────────────────────────────────

/// Fails if the ceiling formula drifts from `menu_glass.enc_for`, or the menus' 7 to 1 is not darker
/// than the panels' 3 to 1, or the ceiling stops reaching the shader's `mat.x` (the older Tint steps'
/// ceiling; the darkened glass's strength is `the_transmission_is_data_and_out_of_range_is_refused`).
#[test]
fn the_ceiling_is_data_and_seven_to_one_is_darker() {
    assert!((ceiling_for(3.0) - E_BRIGHT_3).abs() < 1e-6, "{} vs {E_BRIGHT_3}", ceiling_for(3.0));
    let seven = ceiling_for(MENU_RATIO);
    assert!(seven < E_BRIGHT_3 && seven > 0.2, "7 to 1: {seven}");
    let shapes = [panel()];
    let lay = layout(&shapes, 1.5, [0.0, 0.0], (2048, 2048), 0).expect("fits");
    for ceil in [E_BRIGHT_3, seven] {
        let p = GlassParams { ceiling: ceil, ..Default::default() };
        let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &p, (2048, 2048));
        assert_eq!(raw.g.mat, [ceil, 0.0, 0.0, 0.0], "the scene model's draws are not backdrop draws");
    }
    assert!(!WGSL.contains("override E_BRIGHT"), "the ceiling is no pipeline constant");
}

/// Fails if the menus' frost x2 (a 2.7 logical px Gaussian) stops fitting the kernel at 225 % display
/// scaling and above (brief 5, A3), or its pairs stop reaching the shader.
#[test]
fn the_menus_frost_fits_at_every_usual_scaling() {
    for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0, 3.5, 4.0, 5.0] {
        let p = GlassParams { scale, frost: Frost::TwoWay, twoway_sigma: MENU_FROST_SIGMA, ..Default::default() };
        let pairs = twoway_radius(p.twoway_sigma_device()) / 2;
        assert!(pairs <= MAX_PAIRS, "at {scale}: {pairs} pairs > {MAX_PAIRS}");
        let shapes = [panel()];
        let rows = twoway_radius(p.twoway_sigma_device());
        let lay = layout(&shapes, scale, [0.0, 0.0], (8192, 8192), rows).expect("fits");
        // The across tile stays inside the canvas tile (the margin covers the kernel).
        assert!(inside(i64s(lay[0].htile), i64s(lay[0].canvas)), "scale {scale}");
        let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &p, (8192, 8192));
        let (w0, pr) = twoway_pairs(p.twoway_sigma_device());
        assert_eq!(raw.g.frost_k[1], w0);
        assert_eq!(raw.g.frost_k[2], pr.len() as f32);
        let last = pr.len() - 1;
        let got = if last < 8 { raw.g.taps[last] } else { raw.g.taps_hi[last - 8] };
        assert_eq!(got, pr[last].1, "scale {scale}: the last pair's offset");
    }
}

/// Fails if `place` and `layout` disagree on a shape's tiles, or the margin stops covering a wide kernel.
#[test]
fn place_is_layouts_tile_and_the_margin_covers_the_kernel() {
    let shapes = worst_case();
    let need = canvas_size_for(&shapes, 1.5, 1400);
    let lay = layout(&shapes, 1.5, [0.5, 1.0], need, 12).expect("fits");
    for (s, l) in shapes.iter().zip(&lay) {
        assert_eq!(place(s, 1.5, [0.5, 1.0], [l.canvas[0], l.canvas[1]], 12), *l);
    }
    assert_eq!(tile_margin(1.5, 4), shadow_margin(1.5));
    assert_eq!(tile_margin(0.5, 40), 41);
}

/// Fails if a backdrop read stops covering the shape plus the frost's reach, or leaves the frame.
#[test]
fn the_backdrop_read_is_the_shape_plus_the_reach_inside_the_frame() {
    let s = GlassShape { x: 100.5, y: 40.0, w: 300.0, h: 200.0, radius: 18.0 };
    let half = GlassParams::default();
    let r = backdrop_read(&s, &half, (3840, 2160)).expect("inside");
    assert_eq!(backdrop_reach(&half), 6.0);
    assert_eq!((r.x, r.y, r.w, r.h), (94, 34, 313, 212));
    let menu = GlassParams { frost: Frost::TwoWay, twoway_sigma: MENU_FROST_SIGMA, ..Default::default() };
    assert_eq!(backdrop_reach(&menu), twoway_radius(menu.twoway_sigma_device()) as f32 + 2.0);
    // Clamped to the frame at its edges; nothing at all when the shape is off the frame.
    let edge = GlassShape { x: 2.0, y: 2.0, w: 50.0, h: 50.0, radius: 9.0 };
    let r = backdrop_read(&edge, &menu, (100, 100)).expect("inside");
    assert_eq!((r.x, r.y), (0, 0));
    assert!(backdrop_read(&GlassShape { x: 200.0, ..edge }, &menu, (100, 100)).is_none());
}

/// Lane H, H5: THE STRIPS TILE THE TILE LESS ITS SKIP, AND EACH STEP SKIPS LESS THAN THE STEP AFTER IT BY
/// EXACTLY THE REACH THAT STEP READS THROUGH. The strips are disjoint, inside the tile, and cover every tile
/// pixel outside the skip; a skip that misses the tile (or is empty) gives the whole tile. For the menus'
/// material (TWOWAY) the down target's skip is the glass pass's less the bend's reach, the across target's that
/// less the kernel's radius plus one (vertically only), the copy's that less the same (horizontally only).
/// Prints the work for the hover preview at 4K (150 %: 1920 x 1280 device px, its 9 px rim; 200 %: 2560 x 1706,
/// 12 px), as a share of the whole tile.
///
/// FALSIFIER: drop a strip (e.g. the right one) or let one overlap the skip, or shrink a step by another reach,
/// and this fails.
#[test]
fn the_strips_tile_the_rest_and_each_skip_keeps_the_reach_read_through_it() {
    let tile = [10u32, 20, 100, 60];
    let covered = |v: &[[u32; 4]], skip: PxRect| {
        let mut n = vec![0u8; 100 * 60];
        for r in v {
            for y in r[1]..r[1] + r[3] {
                for x in r[0]..r[0] + r[2] {
                    assert!((10..110).contains(&x) && (20..80).contains(&y), "inside the tile");
                    let inside = (x as i64) >= skip[0] && (x as i64) < skip[2] && (y as i64) >= skip[1] && (y as i64) < skip[3];
                    assert!(!inside, "no strip pixel in the skip");
                    n[((y - 20) * 100 + (x - 10)) as usize] += 1;
                }
            }
        }
        n
    };
    for skip in [[30i64, 35, 70, 60], [0, 0, 50, 50], [50, 30, 500, 500], [20, 25, 30, 26]] {
        let v = strips(tile, skip);
        let n = covered(&v, skip);
        for y in 20..80i64 {
            for x in 10..110i64 {
                let inside = x >= skip[0] && x < skip[2] && y >= skip[1] && y < skip[3];
                assert_eq!(n[((y - 20) * 100 + (x - 10)) as usize], u8::from(!inside), "pixel ({x}, {y}) of skip {skip:?}");
            }
        }
    }
    assert_eq!(strips(tile, [0; 4]), vec![tile], "no skip: the whole tile");
    assert_eq!(strips(tile, [200, 200, 300, 300]), vec![tile], "a skip off the tile: the whole tile");
    let mut p = GlassParams { frost: Frost::TwoWay, twoway_sigma: MENU_FROST_SIGMA, ..Default::default() };
    for (scale, w, h, rim) in [(1.5f32, 1920.0f32, 1280.0f32, 9.0f32), (2.0, 2560.0, 1706.0, 12.0)] {
        p.scale = scale;
        // The hover preview's frame: its corner is its rim (13 November 2026), 6 px times the scale.
        let shape = GlassShape { x: 100.0, y: 80.0, w, h, radius: rim };
        let hole = GlassHole { x: 100.0 + rim, y: 80.0 + rim, w: w - 2.0 * rim, h: h - 2.0 * rim };
        let s = ring_skips(&hole, &p);
        let bend = bend_reach(&p);
        let k = twoway_radius(p.twoway_sigma_device()) as i64 + 1;
        assert_eq!(s.glass, [(100.0 + rim) as i64, (80.0 + rim) as i64, (100.0 + w - rim) as i64, (80.0 + h - rim) as i64]);
        assert_eq!(s.down, [s.glass[0] + bend, s.glass[1] + bend, s.glass[2] - bend, s.glass[3] - bend]);
        assert_eq!(s.across, [s.down[0], s.down[1] + k, s.down[2], s.down[3] - k]);
        assert_eq!(s.copy, [s.across[0] + k, s.across[1], s.across[2] - k, s.across[3]]);
        assert!(bend as f32 >= p.refraction() * p.depth_device(), "the bend's whole reach");
        let lay = place(&shape, scale, [0.0, 0.0], [0, 0], twoway_radius(p.twoway_sigma_device()));
        let area = |v: &[[u32; 4]]| v.iter().map(|r| r[2] as u64 * r[3] as u64).sum::<u64>();
        let into = |sk: PxRect, org: [i32; 2], t: [u32; 4]| px_into(sk, org, t);
        let read = backdrop_read(&shape, &p, (100_000, 100_000)).expect("inside");
        for (what, t, sk) in [
            ("copy", [read.x, read.y, read.w, read.h], s.copy),
            ("across", lay.htile, into(s.across, lay.h_org, lay.htile)),
            ("down", lay.vtile, into(s.down, lay.v_org, lay.vtile)),
            ("glass", lay.canvas, into(s.glass, lay.canvas_org, lay.canvas)),
        ] {
            let (all, ring) = (t[2] as u64 * t[3] as u64, area(&strips(t, sk)));
            eprintln!("{scale}x {what}: whole {all} px, ring {ring} px ({:.1} %)", 100.0 * ring as f64 / all as f64);
            assert!(ring * 4 < all, "{what}: the ring is a small part of the tile");
        }
    }
}

// ── The adaptive darkened glass (13 November 2026: "24px with no cap", "adaptive for menus too") ──────

/// A picture of `w` x `h` luminances, `bg` everywhere and `v` in the rectangles given.
fn lum_picture(w: usize, h: usize, bg: f64, spots: &[([usize; 4], f64)]) -> Vec<f64> {
    let mut l = vec![bg; w * h];
    for &([x, y, sw, sh], v) in spots {
        for j in y..y + sh {
            for i in x..x + sw {
                l[j * w + i] = v;
            }
        }
    }
    l
}

/// The brute-force definition, every window position summed afresh (the integral image's own check).
fn brute(lum: &[f64], stride: usize, rect: [usize; 4], win: usize) -> f64 {
    let [x, y, w, h] = rect;
    let (wx, wy) = (win.min(w), win.min(h));
    let mut best = 0.0f64;
    for j in 0..=h - wy {
        for i in 0..=w - wx {
            let mut s = 0.0;
            for b in 0..wy {
                for a in 0..wx {
                    s += lum[(y + j + b) * stride + x + i + a];
                }
            }
            best = best.max(s / (wx * wy) as f64);
        }
    }
    best
}

/// THE REFERENCE FOR P (`brightest_part`, an integral image) against hand cases: a flat field gives its own
/// level; one bright block smaller than the window gives its share of the window, equal to it its level at
/// one position only, larger than it its level; a rectangle shorter than the window measures with the window
/// shrunk to its height; a dark picture gives T = 1 (no cap below); the two ratios' text floors are the
/// brief's numbers. And the integral image agrees with summing every window afresh.
/// FALSIFIER: let the window slide at a stride of 2 (or of a block), keep the window square when the
/// rectangle is shorter, divide by the window's area where the window was shrunk, cap T below 1 or let it
/// pass 1, or take Yw as the luminance of pure white, and this fails.
#[test]
fn the_brightest_part_and_t_follow_the_definition() {
    let (w, h) = (120usize, 90usize);
    let win = 24;
    // A flat field.
    let flat = lum_picture(w, h, 0.5, &[]);
    assert!((brightest_part(&flat, w, [10, 10, 100, 70], win) - 0.5).abs() < 1e-12);
    // A bright block of 12 x 12 (smaller): 144 / 576 of the window at its level, over black.
    let small = lum_picture(w, h, 0.0, &[([40, 30, 12, 12], 0.8)]);
    assert!((brightest_part(&small, w, [0, 0, w, h], win) - 0.8 * 144.0 / 576.0).abs() < 1e-12);
    // Equal: the window over it exactly.
    let equal = lum_picture(w, h, 0.1, &[([41, 33, 24, 24], 0.9)]);
    assert!((brightest_part(&equal, w, [0, 0, w, h], win) - 0.9).abs() < 1e-12);
    // One pixel off in each direction loses a row and a column: the reference must not do that.
    let off = (23.0 * 23.0 * 0.9 + (576.0 - 529.0) * 0.1) / 576.0;
    assert!(brightest_part(&equal, w, [0, 0, w, h], win) > off + 0.01);
    // Larger.
    let large = lum_picture(w, h, 0.1, &[([30, 20, 50, 40], 0.7)]);
    assert!((brightest_part(&large, w, [0, 0, w, h], win) - 0.7).abs() < 1e-12);
    // A rectangle 10 px high (shorter than the window): a 24 x 10 window; a bright strip 6 px high in it.
    let strip = lum_picture(w, h, 0.2, &[([0, 50, w, 6], 1.0)]);
    let want = (6.0 * 1.0 + 4.0 * 0.2) / 10.0;
    assert!((brightest_part(&strip, w, [5, 48, 100, 10], win) - want).abs() < 1e-12, "the window shrinks to the height");
    // Narrower than the window too: the whole rectangle is the one window.
    assert!((brightest_part(&strip, w, [5, 48, 8, 10], win) - want).abs() < 1e-12);
    // Against summing every window afresh, on a picture with structure.
    let mut s = 1u32;
    let noise: Vec<f64> = (0..w * h)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(s >> 8) / f64::from(1u32 << 24)
        })
        .collect();
    for (rect, win) in [([0, 0, w, h], 24), ([7, 3, 61, 40], 24), ([7, 3, 61, 17], 24), ([2, 2, 20, 30], 24), ([0, 0, w, h], 7)] {
        let (a, b) = (brightest_part(&noise, w, rect, win), brute(&noise, w, rect, win));
        assert!((a - b).abs() < 1e-9, "{rect:?} {win}: {a} vs {b}");
    }
    // The text floors and T.
    assert!((text_white() - 0.930_110).abs() < 1e-6);
    assert!((text_floor(3.0) - 0.276_703_619).abs() < 1e-8);
    assert!((text_floor(7.0) - 0.090_015_837).abs() < 1e-8);
    assert_eq!(adaptive_transmission(0.01, 3.0), 1.0, "over a dark picture the glass is clear");
    assert_eq!(adaptive_transmission(0.0, 7.0), 1.0, "and over black");
    assert!((adaptive_transmission(0.9, 3.0) - text_floor(3.0) / 0.9).abs() < 1e-12, "no cap below");
    assert!((adaptive_transmission(1.0, 7.0) - 0.090_015_837).abs() < 1e-8);
    // The model's 24 px numbers turn into its T: dusk panel P 0.6193 -> 0.447, dusk menu P 0.9031 -> 0.0997.
    assert!((adaptive_transmission(0.619_336_846_793_060_3, 3.0) - 0.446_774_030_789_952_15).abs() < 1e-9);
    assert!((adaptive_transmission(0.903_140_953_160_292_5, 7.0) - 0.099_669_754_312_202_58).abs() < 1e-9);
    // The window and the block at the trial's scales; the pixels a shape covers.
    assert_eq!((adapt_window(1.0), adapt_window(1.5), adapt_window(2.0)), (24, 36, 48));
    assert_eq!((adapt_block(1.0), adapt_block(1.5), adapt_block(2.0)), (6, 9, 12));
    assert_eq!(shape_pixels(&GlassShape { x: 10.0, y: 20.0, w: 30.0, h: 5.0, radius: 2.0 }), [10, 20, 30, 5]);
    assert_eq!(shape_pixels(&GlassShape { x: 10.4, y: 20.6, w: 30.0, h: 5.0, radius: 2.0 }), [10, 21, 30, 5]);
}

/// The adaptive glass's ratio is data and its measuring passes come first: the `dim` lane carries Yc(r) for
/// the adaptive glass and 0 for the fixed one; the passes are the five measuring passes then the material's
/// own; `check_params` refuses a ratio below 1 (other than 0) and NaN.
/// FALSIFIER: pack the ratio itself (not Yc), leave `dim.w` set on the fixed glass, draw the measuring
/// passes after the frost, or accept a ratio of 0.5, and this fails.
#[test]
fn the_adaptive_ratio_is_data_and_measures_first() {
    let base = GlassParams { tint: Tint::Glass, ..Default::default() };
    let shapes = [GlassShape { x: 30.0, y: 30.0, w: 100.0, h: 40.0, radius: 8.0 }];
    let need = canvas_size_for(&shapes, 1.5, 1024);
    let lay = layout(&shapes, 1.5, [0.0, 0.0], need, 4).expect("fits");
    for (ratio, want) in [(0.0f32, 0.0f32), (3.0, text_floor(3.0) as f32), (7.0, text_floor(7.0) as f32)] {
        let p = GlassParams { contrast: ratio, ..base };
        let raw = pack([0.0; 4], None, [0.0; 3], [0.0; 4], &shapes, &lay, &p, need);
        assert_eq!(raw.g.dim[3], want, "ratio {ratio}");
        assert_eq!(p.adaptive(), ratio > 0.0);
        let kinds = kinds_for(&p);
        let measures = [PassKind::Lum, PassKind::HSum, PassKind::VBlock, PassKind::Cols, PassKind::Strength];
        if ratio > 0.0 {
            assert_eq!(&kinds[..5], &measures, "the measuring passes first");
            assert_eq!(p.passes(), 5 + GlassParams { contrast: 0.0, ..p }.passes());
        } else {
            assert!(kinds.iter().all(|k| !measures.contains(k)));
        }
    }
    // An older Tint step never measures, whatever the ratio.
    assert!(!GlassParams { tint: Tint::DimFirst, contrast: 3.0, ..Default::default() }.adaptive());
    for bad in [0.5f32, -3.0, f32::NAN] {
        let e = check_params(&GlassParams { contrast: bad, ..base }).expect_err("refused");
        assert!(e.to_string().contains("contrast"), "{bad}: {e}");
    }
    assert!(check_params(&GlassParams { contrast: 1.0, ..base }).is_ok());
}
