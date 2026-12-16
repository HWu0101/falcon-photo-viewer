//! Glass trial, brief 6 (12 November 2026, branch `claude/glass-trial-ui`): FLIP-EACH for the fullscreen
//! line. The line itself is markup (`main_window.slint`, `fsline`); this is the one thing it needs from
//! Rust: whether its neutral mark at rest is drawn in white or in a dark ink.
//!
//! The owner chose FLIP-EACH ("FLIP-EACH looks good"): each neutral icon is white until white would fall
//! under 3 to 1 against what is under it (about 56 % grey), then `#171717`; "default to white when it is
//! close to 50-50". At rest the only neutral mark on the line is CHECK (TAIL-LIT leaves only the lit marks,
//! which keep their colours); while the line is up it stands on the deeper shade and every icon is white,
//! as drawn. So one mark reads the picture, and only while it is shown at rest.
//!
//! THE SOURCE, and why. The picture under CHECK is read from the photo's own small copy that Falcon
//! already keeps for the legacy frost (the fast tier's 160 px box-filtered mip, or the thumbnail's parked
//! mip while only the stand-in is on stage), mapped through the stage's own `img-*` box and the photo's
//! quarter turns exactly as the legacy compositor maps it (`backdrop::compose_canvas`), taken into the
//! output gamut by the same transform (`window_glass::frost_mip_for_display`), and composited over the stage colour
//! where the icon leaves the photo (black bars). Why this one:
//! - cheap: at most 256 lookups into a 160 px buffer, only when something it depends on changed (the key
//!   below); while nothing changes a tick costs a few property reads and a comparison;
//! - never a visible frame late: the step runs in the tick right after `step_display` publishes the photo,
//!   so a new photo and its ink land in the same frame; the mip is the box average of the photo, which at a
//!   fitted view is about one icon's area per mip pixel (a 2560 px wide photo on screen: 16 px per mip
//!   pixel), the statistic the sketch used (a mean under the icon);
//! - one source for the geometry: the photo's box and the icon's place are the window's own properties
//!   (`img-*`, `fs-check-geo`), never recomputed here.
//!
//! What it cannot see: when the photo is zoomed far in, one mip pixel covers more than the icon (at 100 %
//! of a 6000 px photo about 37 screen px), so the ink follows the area around the icon rather than the
//! detail under it. The alternative, reading the GPU stage, belongs to the glass renderer (the other lane).
//!
//! THE MARGIN. Dark above 56 % grey (white at 3 to 1, the sketch's switch point), back to white only below
//! 47 % grey: the dead band the owner was told about ("to dark above about 56%, back to white below about
//! 47%") so the ink does not flicker while panning over a mid-grey. A new photo starts from white (the
//! owner's default) and takes the plain switch point, so a photo's ink never depends on the one before.

use std::cell::RefCell;

use slint::ComponentHandle;

use crate::support::RotState;
use crate::identity::AtPlace;
use crate::tick::{FastCache, FrostMap};
use crate::ui;

/// The white ink's colour (`Theme.text`; the dark ink, #171717, is the window's).
pub(crate) const WHITE_INK: [u8; 3] = [247, 247, 247];

fn lin(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Relative luminance of an encoded colour (sRGB transfer, Rec. 709 weights).
pub(crate) fn rel_lum(rgb: [u8; 3]) -> f32 {
    let [r, g, b] = rgb.map(|c| lin(f32::from(c) / 255.0));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The background luminance above which the white ink falls under 3 to 1 (about 56 % grey).
pub(crate) fn dark_above() -> f32 {
    (rel_lum(WHITE_INK) + 0.05) / 3.0 - 0.05
}

/// The background luminance below which a dark ink goes back to white (47 % grey).
pub(crate) fn white_below() -> f32 {
    lin(0.47)
}

/// FLIP-EACH with its margin: the ink is dark after `was_dark` and a background of luminance `lum`.
pub(crate) fn ink_dark(was_dark: bool, lum: f32) -> bool {
    if was_dark {
        lum >= white_below()
    } else {
        lum > dark_above()
    }
}

/// A photo's small copy as the stage shows it: RGBA pixels, size, and the quarter turns the stage applies.
pub(crate) struct Picture<'a> {
    pub px: &'a [u8],
    pub w: u32,
    pub h: u32,
    pub turns: u8,
}

/// The mean luminance of what is shown inside `icon` (x, y, w, h; stage logical px): the photo's copy
/// where the photo's box `photo` covers it, the stage colour elsewhere, read at the centre of every
/// logical pixel of the icon. `to_display` takes RGBA bytes into the output gamut.
pub(crate) fn luminance_under(
    pic: Option<&Picture<'_>>,
    photo: [f32; 4],
    icon: [f32; 4],
    stage: [u8; 3],
    to_display: impl FnOnce(Vec<u8>) -> Vec<u8>,
) -> f32 {
    let (nx, ny) = (icon[2].round().max(1.0) as usize, icon[3].round().max(1.0) as usize);
    let n = nx * ny;
    let stage_l = rel_lum(stage);
    let mut picked = Vec::with_capacity(n * 4);
    let mut outside = 0usize;
    for j in 0..ny {
        for i in 0..nx {
            let x = icon[0] + (i as f32 + 0.5) * icon[2] / nx as f32;
            let y = icon[1] + (j as f32 + 0.5) * icon[3] / ny as f32;
            let inside = photo[2] > 0.0
                && photo[3] > 0.0
                && x >= photo[0]
                && x < photo[0] + photo[2]
                && y >= photo[1]
                && y < photo[1] + photo[3];
            match pic {
                Some(p) if inside && p.w > 0 && p.h > 0 && p.px.len() == p.w as usize * p.h as usize * 4 => {
                    // `backdrop::compose_canvas`'s mapping, verbatim.
                    let u = ((x - photo[0]) / photo[2]).clamp(0.0, 0.999_999);
                    let v = ((y - photo[1]) / photo[3]).clamp(0.0, 0.999_999);
                    let (su, sv) = match p.turns % 4 {
                        1 => (v, 1.0 - u),
                        2 => (1.0 - u, 1.0 - v),
                        3 => (1.0 - v, u),
                        _ => (u, v),
                    };
                    let sx = ((su * p.w as f32) as u32).min(p.w - 1);
                    let sy = ((sv * p.h as f32) as u32).min(p.h - 1);
                    let o = ((sy * p.w + sx) * 4) as usize;
                    picked.extend_from_slice(&p.px[o..o + 4]);
                }
                _ => outside += 1,
            }
        }
    }
    let shown = if picked.is_empty() { picked } else { to_display(picked) };
    let mut sum = stage_l * outside as f32;
    for q in shown.chunks_exact(4) {
        // A transparent pixel shows the stage behind it (the stage draws the picture over its colour).
        let a = f32::from(q[3]) / 255.0;
        let mix = |c: u8, s: u8| (f32::from(c) * a + f32::from(s) * (1.0 - a)).round() as u8;
        sum += rel_lum([mix(q[0], stage[0]), mix(q[1], stage[1]), mix(q[2], stage[2])]);
    }
    sum / n as f32
}

/// What the ink depends on. Equal = nothing to do.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    shot: usize,
    mip: usize,
    mw: u32,
    mh: u32,
    turns: u8,
    photo: [f32; 4],
    icon: [f32; 4],
    gamut: i32,
    stage: [u8; 3],
}

/// The ink's state across ticks.
#[derive(Default)]
pub(crate) struct LineInk {
    key: Option<Key>,
    shot: Option<usize>,
    dark: bool,
}

/// The tick's step (after `step_display`): CHECK's ink at rest. Does nothing unless CHECK can be on
/// screen (the line on, the photo in the selection), and nothing but compare when no input changed.
pub(crate) fn step_line_ink(
    app: &ui::MainWindow,
    c: usize,
    cache: &RefCell<FastCache>,
    frost: &FrostMap,
    shot_gamut: &RefCell<crate::meta::ShotGamuts>,
    rot: &RotState,
    st: &RefCell<LineInk>,
) {
    if !app.get_fs_line_on() || !app.get_cur_in_selection() {
        return;
    }
    let mut st = st.borrow_mut();
    let new_shot = st.shot != Some(c);
    // The fast tier's copy, else the thumbnail's parked one (what the stand-in shows), as the legacy
    // compositor picks them for the stage's photo.
    let fast = cache.borrow().get(&c).map(|e| {
        let g = shot_gamut.borrow().get(&c).copied().unwrap_or(falcon_color::Gamut::Srgb);
        (e.blur.clone(), e.bw, e.bh, g)
    });
    let mip = match fast {
        Some(m) => Some(m),
        None => match frost.try_lock() {
            Ok(m) => m.get_at(c).cloned(),
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().get_at(c).cloned(),
            Err(std::sync::TryLockError::WouldBlock) => return, // a thumbnail worker holds it: next tick
        },
    };
    let Some((px, mw, mh, src)) = mip else {
        // Nothing to read yet: a new photo starts white; the same photo keeps its ink.
        if new_shot {
            st.shot = Some(c);
            st.key = None;
            st.dark = false;
            app.set_fs_check_dark(false);
        }
        return;
    };
    let geo = app.get_fs_check_geo();
    let st_c = app.global::<ui::Theme>().get_stage();
    let key = Key {
        shot: c,
        mip: px.as_ptr() as usize,
        mw,
        mh,
        turns: rot.effective_from(c, false),
        photo: [app.get_img_x(), app.get_img_y(), app.get_img_w(), app.get_img_h()],
        icon: [geo.x, geo.y, geo.w, geo.h],
        gamut: app.get_output_gamut(),
        stage: [st_c.red(), st_c.green(), st_c.blue()],
    };
    if st.key == Some(key) {
        return;
    }
    let dst = falcon_color::Gamut::from_i32(key.gamut);
    let pic = Picture { px: &px, w: mw, h: mh, turns: key.turns };
    let lum = luminance_under(Some(&pic), key.photo, key.icon, key.stage, |v| {
        crate::window_glass::frost_mip_for_display(std::borrow::Cow::Owned(v), src, dst).into_owned()
    });
    let dark = ink_dark(!new_shot && st.dark, lum);
    st.key = Some(key);
    st.shot = Some(c);
    st.dark = dark;
    app.set_fs_check_dark(dark);
}

#[cfg(test)]
mod tests;
