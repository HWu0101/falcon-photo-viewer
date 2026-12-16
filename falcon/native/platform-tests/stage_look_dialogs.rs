//! Step A8 (16 November 2026; `BRIEF-A8-dialogs.md`, the owner's pick "A3; S1"): THE DIM BEHIND A DIALOG, in the real
//! main window drawn offscreen by the patched renderer with the soft edge on (`FALCON_LOOK_EDGE=1`, the extra check
//! "dialogs"). Generated pictures only; the report, and with `FALCON_LOOK_LANE_OUT` the frame of the two dims at each
//! scale (`dialogs-two-<scale>.rgba`, for a set compared with another build's).
//!
//! - Rulings 1 and 1a (the architect's correction): at 100, 125, 150 and 200 % every device row from the window's top
//!   down to 140 px, in columns where nothing of the bar lies, is the frame without the dialog under the formula
//!   `a(y) = 0.40 + (170/255 - 0.40) * smoothstep(clamp(y / 110, 0, 1))` of `#0a0a0a` (`tb_dialogs.dim_ramp`), within 1
//!   of 255: the piece drawn inside the title bar and the dim below it meet at the bar's bottom edge with no step.
//! - Ruling 1b: two dialogs up (the delete-preset confirmation over the export sheet): the formula twice, within 2 (two 8-bit blends).
//! - Ruling 2: the bar's items above the dim: a live item's full-coverage pixels keep their ink exactly; a blocked
//!   item's change from today's bar under a dialog is the dim beneath it times what shows through its 35 % (65 % to
//!   all of it), within 1 of 255.
//! - Ruling 4: C2's weight is the same with a dialog up as without it (the bands measure the frame before the dims).
//! - The dialog stack (the clean-up's step 1.4 (e), 23 November 2026): the strip is DRAWN in the title bar with one dialog
//!   up and with two (`strip`): a rig that did not wire the stack (`dialog_stack::wire`) would count no dims and draw none.

use super::stage_look_c2 as c2;
use super::stage_look_edge::EdgeRun;
use super::*;
use i_slint_backend_testing::ElementHandle as E;

fn a_of(y: f64) -> f64 {
    let t = (y / 110.0).clamp(0.0, 1.0);
    0.40 + (170.0 / 255.0 - 0.40) * t * t * (3.0 - 2.0 * t)
}

fn px(f: &[u8], w: u32, x: u32, y: u32) -> [f64; 3] {
    let i = ((y * w + x) * 4) as usize;
    [f64::from(f[i]), f64::from(f[i + 1]), f64::from(f[i + 2])]
}

/// THE STRIP IS DRAWN: over the title bar's rows (`0..edge_row`) in the free columns, how much darker `got` is than the
/// frame without a dialog (`f0`), against what `n` dims of the formula give there (`n` 1 or 2), as a share (mean of
/// the darkening over the mean of the formula's). Near 1 when the strip is drawn; near 0 when it is not.
fn strip(f0: &[u8], got: &[u8], w: u32, cols: &[u32], edge_row: u32, s: f64, n: u32) -> f64 {
    let (mut dark, mut want) = (0.0f64, 0.0f64);
    for &x in cols {
        for y in 0..edge_row {
            let a = a_of((f64::from(y) + 0.5) / s);
            let keep = (1.0 - a).powi(n as i32);
            let (i0, g) = (px(f0, w, x, y), px(got, w, x, y));
            for k in 0..3 {
                dark += i0[k] - g[k];
                want += (i0[k] - 10.0) * (1.0 - keep);
            }
        }
    }
    if want > 0.0 { dark / want } else { 0.0 }
}

/// The bar's items and the open dialogs' panels, window logical px.
fn occupied(r: &Rig, ww: f32) -> Vec<[f32; 4]> {
    let bar = r.ui.get_titlebar_h();
    let geo = |e: &E| {
        let (p, z) = (e.absolute_position(), e.size());
        [p.x, p.y, z.width, z.height]
    };
    let mut v: Vec<[f32; 4]> = vec![];
    for ty in ["IconBtn", "SectionChip", "HudChip", "CacheMeter", "Text"] {
        v.extend(E::find_by_element_type_name(&r.ui, ty).map(|e| geo(&e)).filter(|g| g[1] < bar && g[2] > 0.0 && g[2] < ww * 0.6));
    }
    for ty in ["SolidPanel", "GlassPanel", "AboutCard"] {
        v.extend(E::find_by_element_type_name(&r.ui, ty).map(|e| geo(&e)).filter(|g| g[2] > 0.0 && g[1] < 160.0));
    }
    v
}

/// Up to `n` device columns where nothing of the bar and no dialog lies (6 px clear either side).
fn free_columns(r: &Rig, scale: f32, w: u32, n: usize) -> Vec<u32> {
    let occ = occupied(r, w as f32 / scale);
    let mut out = vec![];
    let mut x = 24.0f32;
    while x < w as f32 / scale - 24.0 && out.len() < n {
        if occ.iter().all(|g| x < g[0] - 6.0 || x > g[0] + g[2] + 6.0) {
            out.push((x * scale) as u32);
            x += 37.0;
        } else {
            x += 3.0;
        }
    }
    out
}

pub fn run(gpu: &Gpu, edge: &EdgeRun, _sizes: &[(f32, (u32, u32))]) -> Vec<String> {
    let mut failures = vec![];
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        ramp(gpu, edge, scale, &mut failures);
    }
    weight(gpu, edge, &mut failures);
    failures
}

fn ramp(gpu: &Gpu, edge: &EdgeRun, scale: f32, failures: &mut Vec<String>) {
    let phys = ((1600.0 * scale / 1.25) as u32, (1000.0 * scale / 1.25) as u32);
    let r = rig(gpu, scale, phys);
    edge.attach(&r.ui);
    // A flat picture: the bar's background is then the same along a row, so a blocked item's background is known.
    let grey = c2::pic(1500, 1000, &|_, _| [0.62, 0.6, 0.57]);
    r.ui.set_photo(grey.clone());
    r.ui.set_region_photo(grey);
    r.ui.set_glass_on(true);
    r.ui.set_glass_big(true);
    r.ui.set_glass_under(2);
    let st = State { name: "dialogs", zoom: 1.0, ..BASE };
    let _ = r.draw_with(gpu, &st, Some((edge, true)));
    let f0 = c2::settle(gpu, &r, edge);
    let (w, s) = (phys.0, f64::from(scale));
    let bar = r.ui.get_titlebar_h();
    // Today's bar under a dialog (the new look off: the flat dim below the bar, the bar untouched), then the new look.
    r.ui.set_glass_big(false);
    ask_confirm(&r.ui, confirm_dialog::ConfirmKind::CopyPicks);
    let today = c2::settle(gpu, &r, edge);
    r.ui.set_glass_big(true);
    let a3 = c2::settle(gpu, &r, edge);
    // The strip is drawn: read from the frames before the window's own count is checked, so a rig that does not wire the
    // dialog stack fails here on what it draws.
    let drawn = strip(&f0, &a3, w, &free_columns(&r, scale, w, 6), (f64::from(bar) * s) as u32, s, 1);
    println!("DIALOGS-STRIP @{scale}: one dialog up, the title bar's rows darkened by {drawn:.3} of the formula's dim");
    if !(0.5..1.5).contains(&drawn) {
        failures.push(format!("dialogs @{scale}: the title bar's dim strip is not drawn with a dialog up ({drawn:.3} of the formula's dim)"));
    }
    if !r.ui.get_dlg_d() || r.ui.get_dlg_dims() != 1 {
        failures.push(format!("dialogs @{scale}: the new look is not on ({}, {})", r.ui.get_dlg_d(), r.ui.get_dlg_dims()));
        return;
    }
    let cols = free_columns(&r, scale, w, 6);
    let rows = ((140.0 * s) as u32).min(phys.1);
    let edge_row = (f64::from(bar) * s) as u32;
    let (mut worst, mut worst_above, mut worst_below, mut n) = (0.0f64, 0.0f64, 0.0f64, 0usize);
    for &x in &cols {
        for y in 0..rows {
            let a = a_of((f64::from(y) + 0.5) / s);
            let i0 = px(&f0, w, x, y);
            let got = px(&a3, w, x, y);
            let d = (0..3).map(|k| (got[k] - (i0[k] * (1.0 - a) + 10.0 * a).round()).abs()).fold(0.0, f64::max);
            worst = worst.max(d);
            if y < edge_row {
                worst_above = worst_above.max(d);
            } else if y < edge_row + (8.0 * s) as u32 {
                worst_below = worst_below.max(d);
            }
            n += 1;
        }
    }
    println!(
        "DIALOGS-RAMP @{scale}: {} columns x {rows} rows ({n} pixels) against the formula: largest {worst} of 255; the bar's last rows {worst_above}, the 8 px under its edge {worst_below}",
        cols.len()
    );
    if cols.len() < 3 {
        failures.push(format!("dialogs @{scale}: only {} free columns", cols.len()));
    }
    if worst > 1.0 {
        failures.push(format!("dialogs @{scale}: the dim is {worst} of 255 off the formula"));
    }
    // The bar's items (ruling 2): their full-coverage pixels, found in the frame without the dialog (the icon ink). A
    // live item keeps its ink exactly. A blocked one is drawn at 35 % in its own layer (its edge pixels resampled at a
    // fractional scale), so its change from today's bar under a dialog is what the dim did beneath it, times what of
    // the background shows through: between 65 % (its full ink) and all of it, within 1. The background under an item is
    // read in the same row right beside it (the nearest three pixels in a row where the frame without the dialog equals
    // today's bar: no ink there): with the bars' whole-bar ground the bar's background is not the same all along a row
    // (one or two levels lighter at the first free column, some 150 px to the right of the left-hand items, at 100 %).
    let ink = r.ui.global::<Theme>().get_icon_glass();
    let ink = [f64::from(ink.red()), f64::from(ink.green()), f64::from(ink.blue())];
    let (mut live, mut blocked, mut live_bad, mut blocked_worst, mut at) = (0usize, 0usize, 0usize, 0.0f64, (0u32, 0u32));
    for y in 0..edge_row {
        for x in 0..w {
            let p0 = px(&f0, w, x, y);
            if (0..3).any(|k| (p0[k] - ink[k]).abs() > 0.5) {
                continue;
            }
            let (pt, pa) = (px(&today, w, x, y), px(&a3, w, x, y));
            if (0..3).all(|k| (pt[k] - ink[k]).abs() <= 1.0) {
                live += 1;
                if (0..3).any(|k| (pa[k] - ink[k]).abs() > 1.0) {
                    live_bad += 1;
                }
            } else {
                blocked += 1;
                let a = a_of((f64::from(y) + 0.5) / s);
                let clear = |c: u32| c >= 1 && c + 1 < w && (c - 1..=c + 1).all(|k| px(&f0, w, k, y) == px(&today, w, k, y));
                let side = (1..w).flat_map(|d| [x.checked_sub(d), Some(x + d)]).flatten().find(|&c| clear(c));
                let u0 = px(&f0, w, side.unwrap_or(cols[0]), y);
                let d = (0..3)
                    .map(|k| {
                        let delta = a * (10.0 - u0[k]);
                        let change = pa[k] - pt[k];
                        let (lo, hi) = (0.65 * delta.min(delta * 1.0), delta);
                        let (lo, hi) = (lo.min(hi), lo.max(hi));
                        if change < lo - 1.0 { lo - change } else if change > hi + 1.0 { change - hi } else { 0.0 }
                    })
                    .fold(0.0, f64::max);
                if d > blocked_worst {
                    blocked_worst = d;
                    at = (x, y);
                }
            }
        }
    }
    println!("DIALOGS-BAR @{scale}: {live} live ink pixels ({live_bad} changed), {blocked} blocked ink pixels (largest {blocked_worst:.1} of 255 off their 35 % over the dimmed bar, at {at:?})");
    if live == 0 || blocked == 0 || live_bad > 0 || blocked_worst > 0.0 {
        failures.push(format!("dialogs @{scale}: the bar's items: {live} live ({live_bad} changed), {blocked} blocked (largest {blocked_worst:.1})"));
    }
    // Two dims (ruling 1b): the delete-preset confirmation over the export sheet.
    r.ui.set_confirm_kind(0);
    r.ui.set_export_open(true);
    r.ui.set_wm_del_confirm(0);
    let two = c2::settle(gpu, &r, edge);
    // The frame itself, for a set compared byte for byte with another build's (`FALCON_LOOK_LANE_OUT` / `_REF`).
    super::reference_frame(&format!("dialogs-two-{scale}"), &two);
    let cols2 = free_columns(&r, scale, w, 6);
    let mut worst2 = 0.0f64;
    for &x in &cols2 {
        for y in 0..rows {
            let a = a_of((f64::from(y) + 0.5) / s);
            let i0 = px(&f0, w, x, y);
            let got = px(&two, w, x, y);
            let d = (0..3)
                .map(|k| {
                    let e1 = (i0[k] * (1.0 - a) + 10.0 * a).round();
                    (got[k] - (e1 * (1.0 - a) + 10.0 * a).round()).abs()
                })
                .fold(0.0, f64::max);
            worst2 = worst2.max(d);
        }
    }
    println!("DIALOGS-TWO @{scale}: {} columns, the two dims against the formula twice: largest {worst2} of 255 ({} pieces in the bar)", cols2.len(), r.ui.get_dlg_dims());
    let drawn2 = strip(&f0, &two, w, &cols2, edge_row, s, 2);
    println!("DIALOGS-STRIP @{scale}: two dialogs up, the title bar's rows darkened by {drawn2:.3} of the formula's two dims");
    if !(0.5..1.5).contains(&drawn2) {
        failures.push(format!("dialogs @{scale}: the title bar's two dim strips are not drawn ({drawn2:.3} of the formula's two dims)"));
    }
    // Two roundings (each dim is blended in 8 bits on its own), so within 2 of 255.
    if cols2.is_empty() || worst2 > 2.0 || r.ui.get_dlg_dims() != 2 {
        failures.push(format!("dialogs @{scale}: two dims {worst2} of 255 off ({} columns)", cols2.len()));
    }
    r.ui.set_wm_del_confirm(-1);
    r.ui.set_export_open(false);
    r.ui.hide().ok();
}

/// C2's weight with a dialog up and without it, over a near-white picture.
fn weight(gpu: &Gpu, edge: &EdgeRun, failures: &mut Vec<String>) {
    let (scale, phys) = (1.5f32, (1800u32, 1200u32));
    let r = rig(gpu, scale, phys);
    edge.attach(&r.ui);
    let w = c2::near_white();
    r.ui.set_photo(w.clone());
    r.ui.set_region_photo(w);
    r.ui.set_glass_on(true);
    r.ui.set_glass_big(true);
    r.ui.set_glass_under(2);
    let st = State { name: "dialogs-c2", zoom: 2.0, ..BASE };
    let _ = r.draw_with(gpu, &st, Some((edge, true)));
    let _ = c2::settle(gpu, &r, edge);
    let l = edge.edge.borrow().layout().expect("a layout");
    let w0 = c2::gpu_weight(gpu, edge, &l);
    ask_confirm(&r.ui, confirm_dialog::ConfirmKind::CopyPicks);
    let _ = c2::settle(gpu, &r, edge);
    let l = edge.edge.borrow().layout().expect("a layout");
    let w1 = c2::gpu_weight(gpu, edge, &l);
    let wmax = w0.iter().copied().fold(0.0, f64::max);
    let d = w0.iter().zip(&w1).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    println!("DIALOGS-C2: w up to {wmax:.3} without the dialog; with it the largest change is {d:.6}");
    if wmax < 0.5 || d > 1e-6 {
        failures.push(format!("dialogs: C2's weight moved by {d} with a dialog up (w up to {wmax})"));
    }
    r.ui.hide().ok();
}
