//! A2c (15 November 2026; the owner, shown the 150 % sheet: "for the icon fix the #3 1px wider/taller versions are
//! fine they are sharper"): the title bar's row (`hudrow` in toolbar.slint: the two section chips, the path pill and
//! the count chips) and the two show handles are an EVEN number of real pixels at every display scale and sit on whole
//! real pixels, so the 16 px filmstrip and grid icons in them start on a whole pixel and are exactly centred. Rig
//! tests (Slint's testing backend, no window, no GPU): `Theme.device-scale` is set to each scale, so the layout is the
//! one that scale produces, in app px; the pixels themselves are measured offscreen by `platform-tests/icons.rs`.
//! Brief: `memory_archive/rounds/2026-11-15_library_build/BRIEF-A2c-even-hosts.md`.

use i_slint_backend_testing::ElementHandle as E;
use slint::ComponentHandle;

use crate::test_rig::{boot_title_row as boot, even, flush, hover, rect, whole};
use crate::ui;

/// The scales the owner's Windows offers.
const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

/// The one element of `ty` whose centre lies inside `host`.
fn inside(app: &ui::MainWindow, ty: &str, host: (f32, f32, f32, f32)) -> Option<(f32, f32, f32, f32)> {
    E::find_by_element_type_name(app, ty).map(|e| rect(&e)).find(|r| {
        let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
        cx > host.0 && cx < host.0 + host.2 && cy > host.1 && cy < host.1 + host.3
    })
}

/// An icon (or its box) of `w` x `h` exactly centred in `host`, and (for the 16 px line icons) on whole real pixels.
fn centred(what: &str, icon: (f32, f32, f32, f32), host: (f32, f32, f32, f32), s: f32, on_whole: bool) {
    let (dx, dy) = ((icon.0 + icon.2 / 2.0) - (host.0 + host.2 / 2.0), (icon.1 + icon.3 / 2.0) - (host.1 + host.3 / 2.0));
    assert!(dx.abs() < 1e-3 && dy.abs() < 1e-3, "{what} at {s}: off its host's centre by ({dx}, {dy}) px");
    if on_whole {
        assert!(whole(icon.0, s) && whole(icon.1, s), "{what} at {s}: its box starts at real ({}, {}), not on a whole pixel", icon.0 * s, icon.1 * s);
    }
}

/// THE HOSTS ARE EVEN AND ON WHOLE REAL PIXELS, AT EVERY SCALE. For 100, 125, 150, 175 and 200 % and window sizes whose
/// logical width or height is not a whole number: each section chip is `even-px(34) x even-px(26)` (an even number of
/// real pixels both ways, today's 34 x 26 at 100 and 200 %, 52 x 40 real at 150 %), its origin on a whole real pixel,
/// its view icon exactly centred and starting on a whole real pixel; every member of the row (the two section chips,
/// the path pill, the three count chips) is ONE height and at one y; the row's top is where its rule put it at 100,
/// 150 and 200 % (y 10: the real pixel the members grew by at 150 % goes below); the bottom handle is `even-px(86) x
/// even-px(28)` and the left `even-px(30) x even-px(84)` (130 and 46 real wide at 150 %), each on a whole real pixel,
/// its view icon exactly centred on a whole real pixel. (A3d: with its section shown no handle comes up at all; the hide
/// chevron this row also centred went with the hide handles.)
///
/// FALSIFIERS: give a host its old literal size (`width: 34px;` in `SectionChip`, `width: 86px;` in `EdgePillBottom`,
/// `height: 26px;` in `HudChip` or on the path pill): odd at 150 %, or a member of another height; centre a chip's
/// icon with `Math.round` again: off centre at 150 %; drop `Theme.on-px` from `hudrow`'s x or y, or from `bpill`'s or
/// `lpill`'s: off the whole pixel at 125 or 175 %; let the row's y use its grown height (`self.row-h` for
/// `self.row-base`): the row moves 2 px up at 150 %.
#[test]
fn the_title_bar_row_and_the_show_handles_sit_on_whole_real_pixels() {
    for (w, h) in [(1440.0f32, 900.0f32), (1441.0, 901.0), (1501.0 / 1.25, 1003.0 / 1.25), (2203.0 / 1.75, 1517.0 / 1.75)] {
        for s in SCALES {
            let app = boot(w, h);
            app.global::<ui::Theme>().set_device_scale(s);
            for (film, grid) in [(false, false), (true, true)] {
                app.set_film_visible(film);
                app.set_grid_open(grid);
                flush();
                // the title bar's row
                let chips: Vec<_> = E::find_by_element_type_name(&app, "SectionChip").map(|e| rect(&e)).collect();
                // filmstrip, grid and the Library button (whose own width and icon are library_titlebar_tests.rs's)
                assert_eq!(chips.len(), 3, "{w}x{h} at {s}: the three section chips");
                let (cw, ch) = (even(34.0, s), even(26.0, s));
                for (i, c) in chips.iter().take(2).enumerate() {
                    assert!((c.2 - cw).abs() < 1e-3 && (c.3 - ch).abs() < 1e-3, "{w}x{h} at {s}: chip {i} is {} x {}, not {cw} x {ch}", c.2, c.3);
                    assert!(whole(c.0, s) && whole(c.1, s), "{w}x{h} at {s}: chip {i} at real ({}, {})", c.0 * s, c.1 * s);
                    let ty = if i == 0 { "FilmViewGlyph" } else { "GridViewGlyph" };
                    let icon = inside(&app, ty, *c).unwrap_or_else(|| panic!("{w}x{h} at {s}: the {ty} in chip {i}"));
                    centred(&format!("{w}x{h} chip {i}'s {ty}"), icon, *c, s, true);
                }
                if s == 1.0 || s == 2.0 {
                    assert_eq!((cw, ch), (34.0, 26.0), "today's chip at {s}");
                }
                let row_y = chips[0].1;
                assert!((row_y - app.global::<ui::Theme>().invoke_on_px(10.0)).abs() < 1e-3, "{w}x{h} at {s}: the row's top at {row_y}");
                if s == 1.0 || s == 1.5 || s == 2.0 {
                    assert_eq!(row_y, 10.0, "{w}x{h} at {s}: the row's top stays where its rule put it");
                }
                let members: Vec<(String, (f32, f32, f32, f32))> = E::find_by_element_type_name(&app, "HudChip")
                    .map(|e| ("count chip".to_string(), rect(&e)))
                    .chain(E::find_by_element_id(&app, "MainToolbar::pathtxt").map(|e| ("path pill".to_string(), rect(&e))))
                    .collect();
                assert_eq!(members.len(), 4, "{w}x{h} at {s}: the path pill and three count chips mounted");
                for (what, m) in &members {
                    assert!((m.3 - ch).abs() < 1e-3 && (m.1 - row_y).abs() < 1e-3, "{w}x{h} at {s}: the {what} is {} tall at y {}, the chips {ch} at {row_y}", m.3, m.1);
                }
                // the two show handles, revealed
                // (the points the family row reveals them with: the bottom band, the left band; A3d: with the section
                // shown, the points that brought the hide handle, just above the strip and the dock's right edge, bring
                // nothing)
                for (id, ty, bw, bh, at) in [
                    ("MainWindow::bpill", "FilmViewGlyph", 86.0, 28.0, (w / 2.0, if film { h - 102.0 - 10.0 } else { h - 10.0 })),
                    ("MainWindow::lpill", "GridViewGlyph", 30.0, 84.0, (if grid { app.get_grid_dock_w() - 2.0 } else { 8.0 }, h / 2.0)),
                ] {
                    hover(&app, w / 2.0, h / 2.0);
                    hover(&app, at.0, at.1);
                    let shown = if id.ends_with("bpill") { !film } else { !grid };
                    if !shown {
                        assert_eq!(E::find_by_element_id(&app, id).count(), 0, "{w}x{h} at {s}: {id} comes up with its section shown");
                        continue;
                    }
                    let p = E::find_by_element_id(&app, id).next().map(|e| rect(&e)).unwrap_or_else(|| panic!("{w}x{h} at {s}: {id}"));
                    assert!((p.2 - even(bw, s)).abs() < 1e-3 && (p.3 - even(bh, s)).abs() < 1e-3, "{w}x{h} at {s}: {id} is {} x {}", p.2, p.3);
                    assert!(whole(p.0, s) && whole(p.1, s), "{w}x{h} at {s}: {id} at real ({}, {})", p.0 * s, p.1 * s);
                    let icon = inside(&app, ty, p).unwrap_or_else(|| panic!("{w}x{h} at {s}: the {ty} on {id}"));
                    centred(&format!("{w}x{h} {id}'s {ty}"), icon, p, s, true);
                }
            }
        }
    }
}

/// THE EVEN SIZE LIVES IN ONE FUNCTION. `Theme.even-px` (theme.slint) is the only place the rounding is written; every
/// host of the title bar's row and both handles takes its size from it, by its design size (the Photo | Library
/// switch's and the Library button's heights directly, the button's width through `Theme.view-px`, which builds on
/// it); none of their files
/// carries `device-scale` arithmetic of its own; and the function gives today's sizes at 100 and 200 % and 52 x 40,
/// 130 and 46 real pixels at 150 %.
///
/// FALSIFIERS: write a host's size with its own copy of the arithmetic (`width: Math.ceil(34px * Theme.device-scale
/// / 2px) * 2px / Theme.device-scale;`) or as a literal again (`width: 34px;`), or a second rounding in theme.slint
/// (another `Math.ceil(`), or round the function to the nearest even number instead of up (`Math.round`): 51 real px
/// at 150 % gives 52 either way, but 59.5 at 175 % gives 60 and 32.5 at 125 % gives 32, below today's size.
#[test]
fn the_even_size_lives_in_one_function() {
    // the numbers, from the function itself
    let app = boot(1200.0, 800.0);
    let t = app.global::<ui::Theme>();
    for (s, want) in [
        (1.0f32, [34.0f32, 26.0, 86.0, 28.0, 30.0, 84.0]),
        (1.5, [52.0, 40.0, 130.0, 42.0, 46.0, 126.0]),
        (2.0, [68.0, 52.0, 172.0, 56.0, 60.0, 168.0]),
        (1.25, [44.0, 34.0, 108.0, 36.0, 38.0, 106.0]),
        (1.75, [60.0, 46.0, 152.0, 50.0, 54.0, 148.0]),
    ] {
        t.set_device_scale(s);
        let got: Vec<f32> = [34.0, 26.0, 86.0, 28.0, 30.0, 84.0].iter().map(|l| t.invoke_even_px(*l) * s).collect();
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 2e-3, "at {s}: even-px gives {got:?} real px, not {want:?}");
        }
    }
}

/// A3e (RULINGS-A3 part 2): THE COUNT CHIPS' 13 PX MARKS (the Picks flag, the Rejects archive) sit on the whole real
/// pixel nearest their chip's middle, at every scale: at 150 % 6.67 px (10 real px) below the chip's top, a quarter of a
/// real pixel above its middle (1.25 before this step); at 100 % 6 px as before; never more than half a real pixel off
/// the middle, and on a whole real pixel.
/// FALSIFIER (run): give the marks their old `Math.floor((parent.height - self.height) / 2 / 1px) * 1px`: 1.25 real px
/// above the middle at 150 %.
#[test]
fn the_count_marks_sit_on_the_whole_pixel_nearest_the_chip_s_middle() {
    let app = boot(1440.0, 900.0);
    for s in SCALES {
        app.global::<ui::Theme>().set_device_scale(s);
        flush();
        let chips: Vec<_> = E::find_by_element_type_name(&app, "HudChip").map(|e| rect(&e)).collect();
        let mut seen = 0;
        for ty in ["FlagGlyph", "ArchiveGlyph"] {
            for m in E::find_by_element_type_name(&app, ty).map(|e| rect(&e)).filter(|r| (r.3 - 13.0).abs() < 1e-3) {
                let Some(c) = chips.iter().find(|c| m.1 >= c.1 && m.1 + m.3 <= c.1 + c.3 && m.0 >= c.0 && m.0 <= c.0 + c.2) else { continue };
                seen += 1;
                let off = ((m.1 + m.3 / 2.0) - (c.1 + c.3 / 2.0)) * s;
                assert!(whole(m.1, s), "{ty} at {s}: its box starts at real {}", m.1 * s);
                assert!(off.abs() <= 0.5 + 1e-3, "{ty} at {s}: {off} real px off its chip's middle");
                if s == 1.5 {
                    assert!(((m.1 - c.1) * s - 10.0).abs() < 1e-3 && (off + 0.25).abs() < 1e-3, "{ty} at 150 %: {} real px below the top, {off} off the middle", (m.1 - c.1) * s);
                }
                if s == 1.0 {
                    assert!((m.1 - c.1 - 6.0).abs() < 1e-3, "{ty} at 100 %: 6 px below the chip's top, as before");
                }
            }
        }
        assert_eq!(seen, 2, "at {s}: the two marks in the count chips");
    }
}
