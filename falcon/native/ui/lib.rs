//! Falcon's interface as a library: the `slint::slint!` compilation unit that `falcon-native`
//! reaches as `crate::ui` (`use falcon_ui as ui;` in its `main.rs`), so `use ui::*` and
//! `crate::ui::X` resolve exactly as they did when this was `native/src/ui.rs`.
//!
//! Every component, global and struct lives in a `.slint` file in this folder, `MainWindow`
//! included (`main_window.slint`). The macro imports and re-exports exactly the symbols the app
//! needs. The macro records every imported file, so editing any `.slint` file rebuilds this crate
//! (and only this crate and what links it).
//!
//! `build.rs` beside this file sets what the Slint compiler reads at expansion time: element debug
//! info for debug builds (the headless rig), the bundled translations, and the scale-factor guard.

slint::slint! {
    // ONE compilation unit: main_window.slint pulls in the component files.
    import { ToolbarState } from "toolbar.slint";
    import { MacToolbarWindow } from "mac_toolbar.slint";
    import { MainWindow } from "main_window.slint";
    import { Theme, Tip, Gesture } from "theme.slint";
    import { GlassPiece, GlassRow } from "glass_group.slint";
    import { LibraryCounter, FilmItem, SelTileRow, ExifRow, ExifBrief, KeybindRow, NotifRow, CopyPrefRow, WmFontRow, DisplaySection, GlassTrialRow, GlassRect, GlassSlot, GlassReport, GlassIds, GlassReg, BigGlass, TbGlass, TbPiece, TbRow, TbCrumb, TbItem, ModalLayerKey, LayerFacts } from "structs.slint";
    import { DialogButton, DialogTone, ConfirmWords, ConfirmCountTone, ConfirmExtra, ConfirmVia } from "modal_host.slint";
    import { MenuLive, MenuKeyCaps, MenuRowView, MenuRowDef, MenuRowKind, MenuMeasure } from "photo_menu.slint";
    export { MainWindow, MacToolbarWindow, ToolbarState, Theme, Tip, Gesture, LibraryCounter, FilmItem, SelTileRow, ExifRow, ExifBrief, KeybindRow, NotifRow, CopyPrefRow, WmFontRow, DisplaySection, GlassTrialRow, GlassRect, GlassSlot, GlassReport, GlassIds, GlassReg, BigGlass, GlassRow, GlassPiece, TbGlass, TbPiece, TbRow, TbCrumb, TbItem, ModalLayerKey, LayerFacts, DialogButton, DialogTone, ConfirmWords, ConfirmCountTone, ConfirmExtra, ConfirmVia }
    export { MenuLive, MenuKeyCaps, MenuRowView, MenuRowDef, MenuRowKind, MenuMeasure } // the photo menu's rows as data (`photo_menu.rs` in falcon-native)
}

pub mod badge_art {
    slint::slint! {
        import { CullBadge, TileBadge } from "filmstrip.slint";
        import { CloudGlyph } from "glyphs.slint";
        import { Chip, ChipRole } from "widgets.slint";
        import { Theme } from "theme.slint";
        export { Theme }
        export component Sheet inherits Window {
            background: transparent;
            default-font-family: "Inter";
            in property <length> inset;
            in property <length> pitch;
            out property <length> file-date-width: file-date.width;
            in property <length> cloud-x;
            CullBadge { x: root.inset; y: root.inset; flag: true; }
            CullBadge { x: root.inset + root.pitch; y: root.inset; reject: true; }
            for i in 5 : Chip {
                x: root.inset + (i + 2) * root.pitch;
                y: root.inset;
                role: ChipRole.badge;
                text: i + 1;
            }
            file-date := TileBadge {
                x: root.inset + 7 * root.pitch; y: root.inset;
                text: "File date";
            }
            CloudGlyph {
                x: root.cloud-x; y: root.inset;
                width: 22px; height: 22px; tint: Theme.icon;
            }
        }
    }
}

/// The About card's app icon at the window's display scale (the owner's pick, 17 November 2026): when
/// `Theme.device-scale` gives the icon a new real size (72 px x the scale, rounded), `MainWindow.about-icon` is set
/// to the 256 px picture (`about-icon-source`) reduced to it by [`reduced_by_area`]; otherwise nothing is done (one
/// size comparison). The app calls it from `sync_device_scale` (`falcon-native`'s `main.rs`: at boot, every tick
/// and before every frame), so the icon follows a move to another display.
pub fn sync_about_icon(app: &MainWindow) {
    use slint::ComponentHandle;
    let side = (72.0 * app.global::<Theme>().get_device_scale()).round().max(1.0) as u32;
    let now = app.get_about_icon().size();
    if now.width == side && now.height == side {
        return;
    }
    if let Some(icon) = reduced_by_area(&app.get_about_icon_source(), side, side) {
        app.set_about_icon(icon);
    }
}

/// `picture` reduced to `w` x `h` pixels by area coverage (the About card's icon, [`sync_about_icon`]). Each new
/// pixel is the mean of the part of the picture it covers, with alpha premultiplied (a see-through edge keeps its
/// colour), so every pixel of the picture counts by its share. The renderer's own reduction reads 2 x 2 pixels per
/// screen pixel, which skips pixels and aliases once a picture is shrunk more than twice. `None` for a picture
/// without pixels, or when `w` or `h` is 0.
pub fn reduced_by_area(picture: &slint::Image, w: u32, h: u32) -> Option<slint::Image> {
    let src = picture.to_rgba8()?;
    let (sw, sh) = (src.width() as usize, src.height() as usize);
    if sw == 0 || sh == 0 || w == 0 || h == 0 {
        return None;
    }
    let px = src.as_slice();
    // Along one axis: for each new pixel, the old pixels it covers with the share of each.
    let spans = |n_src: usize, n_dst: u32| -> Vec<Vec<(usize, f64)>> {
        let step = n_src as f64 / f64::from(n_dst);
        (0..n_dst)
            .map(|i| {
                let (a, b) = (f64::from(i) * step, f64::from(i + 1) * step);
                ((a.floor() as usize)..(b.ceil() as usize).min(n_src))
                    .map(|k| (k, ((k + 1) as f64).min(b) - (k as f64).max(a)))
                    .filter(|&(_, share)| share > 0.0)
                    .collect()
            })
            .collect()
    };
    let (cols, rows) = (spans(sw, w), spans(sh, h));
    let mut out = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
    for (o, (ys, xs)) in out.make_mut_slice().iter_mut().zip(rows.iter().flat_map(|ys| cols.iter().map(move |xs| (ys, xs)))) {
        let (mut acc, mut area) = ([0f64; 4], 0f64);
        for &(y, wy) in ys {
            for &(x, wx) in xs {
                let p = px[y * sw + x];
                let (k, a) = (wx * wy, f64::from(p.a) / 255.0);
                acc[0] += k * a * f64::from(p.r);
                acc[1] += k * a * f64::from(p.g);
                acc[2] += k * a * f64::from(p.b);
                acc[3] += k * a;
                area += k;
            }
        }
        let a = acc[3] / area;
        let c = |v: f64| if acc[3] > 0.0 { (v / acc[3]).round().clamp(0.0, 255.0) as u8 } else { 0 };
        *o = slint::Rgba8Pixel { r: c(acc[0]), g: c(acc[1]), b: c(acc[2]), a: (a * 255.0).round().clamp(0.0, 255.0) as u8 };
    }
    Some(slint::Image::from_rgba8(out))
}

/// The Mac title-bar diagnostics bar: its own compilation unit, as it was in `falcon-native`
/// (`mac_experiment_ui.rs`), so its `Theme` stays separate from the main window's. Compiled on
/// macOS and for the app's tests only (the `mac-probe` feature); a Windows release never builds it.
#[cfg(feature = "mac-probe")]
pub mod mac_probe {
    slint::slint! {
        import { MacExperimentBar } from "mac_experiment.slint";
        export { MacExperimentBar }
    }
}
