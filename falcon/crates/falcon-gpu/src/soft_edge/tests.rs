//! The soft edge's pure parts: the curves against the sketches' own numbers, the pyramid's variance, the
//! level rule and the plan. The GPU proof is `tests/soft_edge.rs`.

use super::*;

const T2: f32 = 85.0366;

fn band(from: EdgeSide, rect: [u32; 4], length: f32, scale: f32, sigma: f32, blur: Curve, shade_edge: f32, shade: Curve) -> EdgeBand {
    EdgeBand { rect, from, length, scale, sigma_edge: sigma, blur, shade_edge, shade, tone: [0.1, 0.1, 0.1] }
}

/// The curves reproduce `RECON-A3.md` 1.2's tables (computed there by the sketch scripts' own
/// functions). FALSIFIER: write `Plateau` as `g(u, p)` (forgetting `d' / t`), or `Cubic` as `u^2`.
#[test]
fn curves_match_the_sketches_tables() {
    // A: the title bar, sigma 40 u^3 at d = 11, 22, 30, 44.
    for (d, s) in [(11.0, 20.5), (22.0, 8.64), (30.0, 3.76), (44.0, 0.32)] {
        let v = 40.0 * Curve::Cubic.at(d, 55.0);
        assert!((v - s).abs() < 0.01 + s * 0.002, "cubic at {d}: {v} vs {s}");
    }
    // C: the bottom band 1198:6, z = height above the bottom, d = 108 - z.
    let pl = Curve::Plateau { t: T2, p: 2.5 };
    for (z, s) in [(0.0, 40.0), (23.0, 40.0), (30.0, 38.9), (50.0, 27.6), (70.0, 12.7), (91.0, 2.14), (100.0, 0.36)] {
        let v = 40.0 * pl.at(z, 108.0);
        assert!((v - s).abs() < 0.06, "plateau at {z}: {v} vs {s}");
    }
    // E: the side edge's shade, 0.75 smoothstep(1 - x / 400).
    for (x, a) in [(100.0, 63.3), (200.0, 37.5), (300.0, 11.7), (384.0, 0.35)] {
        let v = 75.0 * Curve::Smoothstep.at(x, 400.0);
        assert!((v - a).abs() < 0.06, "smoothstep at {x}: {v} vs {a}");
    }
    assert_eq!(Curve::Cubic.at(55.0, 55.0), 0.0);
    assert_eq!(pl.at(108.0, 108.0), 0.0);
    assert_eq!(Curve::Smoothstep.at(400.0, 400.0), 0.0);
    assert_eq!(Curve::Cubic.at(0.0, 55.0), 1.0);
}

/// `pre_var(k)` is the variance a cascade of k halvings with [1, 3, 3, 1] / 8 really has: computed here by
/// convolving the filters out in full resolution. FALSIFIER: `pre_var` as `0.75 * k` (forgetting that
/// each level's filter acts on texels twice as wide), or a filter of other weights in the shader's tap_w.
#[test]
fn pyramid_variance_is_the_cascade_s() {
    for k in 1..=5usize {
        // The impulse response of level k sampled at one texel: apply k reductions' filters upsampled.
        let mut h = vec![1.0f64];
        for j in 0..k {
            let step = 1usize << j;
            let f = [1.0, 3.0, 3.0, 1.0];
            let mut out = vec![0.0; h.len() + 3 * step];
            for (a, &x) in h.iter().enumerate() {
                for (t, &w) in f.iter().enumerate() {
                    out[a + t * step] += x * w / 8.0;
                }
            }
            h = out;
        }
        let sum: f64 = h.iter().sum();
        let mean: f64 = h.iter().enumerate().map(|(i, &w)| i as f64 * w).sum::<f64>() / sum;
        let var: f64 = h.iter().enumerate().map(|(i, &w)| (i as f64 - mean).powi(2) * w).sum::<f64>() / sum;
        assert!((var - pre_var(k)).abs() < 1e-9, "level {k}: {var} vs {}", pre_var(k));
    }
}

/// The level rule: the weights always sum to 1, change continuously with sigma (no jump anywhere, so no
/// seam between rows), and every level a row uses is accurate there (sigma_v at least SMIN, at most
/// 2 FADE SMIN plus the pyramid's share). FALSIFIER: a hard switch at `level_start` (no cross-fade), or a
/// cross-fade into a level before its start.
#[test]
fn level_rule_is_continuous_and_stays_in_the_accurate_range() {
    let mut prev: Option<[f64; MAX_LEVEL + 2]> = None;
    let mut s = 0.0f64;
    let mut worst_jump = 0.0f64;
    while s < 200.0 {
        let (k, w0, w1) = level_mix(s);
        assert!((w0 + w1 - 1.0).abs() < 1e-12);
        let mut w = [0.0; MAX_LEVEL + 2];
        w[k] = w0;
        w[k + 1] += w1;
        for (lv, &wl) in w.iter().enumerate() {
            if wl > 0.0 && lv >= 1 {
                let v = sigma_v(lv, s);
                assert!(v >= SMIN - 1e-9, "sigma {s}: level {lv} used at sigma_v {v}");
                assert!(v <= 2.0 * FADE * SMIN + 0.5, "sigma {s}: level {lv} at sigma_v {v} (too many taps)");
            }
        }
        if let Some(p) = prev {
            let j = p.iter().zip(&w).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
            worst_jump = worst_jump.max(j);
        }
        prev = Some(w);
        s += 0.001;
    }
    // A step of 0.001 in sigma moves a weight by at most about 0.001 / (a ln 1.5) * 1.5.
    assert!(worst_jump < 0.01, "a weight jumps by {worst_jump}");
}

/// Rows past the fade are not in the plan's changed rows, and the read rectangle holds the whole band
/// and the blur's reach. FALSIFIER: count changed rows as `ceil(L * scale)`, or leave the reach out of
/// the need.
#[test]
fn plan_changed_rows_and_reach() {
    let b = band(EdgeSide::Top, [0, 0, 400, 100], 55.0, 1.5, 40.0, Curve::Cubic, 0.75, Curve::Cubic);
    let p = plan(&b).unwrap().unwrap();
    assert_eq!(p.changed, 82, "55 * 1.5 = 82.5: rows 0..82 have centres before 82.5");
    assert!(b.distance(81) < 55.0 && b.distance(82) >= 55.0);
    let r = band_read_rect(&b, (400, 1000)).unwrap().unwrap();
    assert_eq!((r[0], r[1], r[2]), (0, 0, 400), "clamped at the frame's edges");
    // The top rows have sigma 60: the vertical reach is about 3.5 x 60 below them.
    assert!(r[3] >= 200 && r[3] < 330, "read height {}", r[3]);
    // A bottom band reads upwards from its rectangle.
    let b = band(EdgeSide::Bottom, [0, 900, 400, 100], 55.0, 1.5, 40.0, Curve::Cubic, 0.75, Curve::Cubic);
    let r = band_read_rect(&b, (400, 1000)).unwrap().unwrap();
    assert_eq!(r[1] + r[3], 1000);
    assert!(r[1] < 900 - 150);
    // Zero length draws nothing.
    let b = band(EdgeSide::Left, [0, 0, 100, 100], 0.0, 1.5, 40.0, Curve::Cubic, 0.75, Curve::Cubic);
    assert!(plan(&b).unwrap().is_none());
    assert!(band_read_rect(&b, (400, 400)).unwrap().is_none());
}
