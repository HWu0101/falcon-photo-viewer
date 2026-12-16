//! THE GLASS QUALITY (`glass_step.rs`): the switch of two, its speed-mode default, and its effect on the glass (brief
//! GLASSSWITCH, 6 December 2026). The owner, message 867: "the difference is marginal, so efficient becomes the default,
//! and auto and fastest gets dropped and removed, the logic is now a simple switch for full and efficient"; and message
//! 868, of the two readings of the default: "B" (Efficient in Balanced and Eco, Full in Turbo and Custom; a level picked
//! by hand stays). Each row is written as what the person does and names the edit that turns it red. Rig rows (Slint's
//! testing backend, no window) and table rows.

use super::*;
use crate::glass_backdrop::Material;
use crate::support::{MODE_BALANCED, MODE_CUSTOM, MODE_PERFORMANCE, MODE_POWER_SAVER};
use crate::test_rig::{boot, click, flush, hover};
use i_slint_backend_testing::ElementHandle as E;

const SCALE: f32 = 1.5;

/// The values drawing the step `step`, set directly (as `Glass::set_step` sets it).
fn drawing(step: GlassStep) -> TrialValues {
    TrialValues { step, ..Default::default() }
}

/// The glass passes one surface records in a frame for material `p` (the renderer's own count: the measuring passes,
/// the frost's, the glass; the copy of the frame and a frost made first come on top and are the same at every step), and
/// how many texels its five measuring passes draw for a surface `dims` device px (the luminance pass's grid, the
/// window sums, the blocks, the block columns and the one strength texel: the shader's quads, `glass.wgsl`'s `vs_lum` to
/// `vs_strength`, from `glass::measure_grid`).
fn counts(p: &GlassParams, dims: [u32; 2]) -> (u32, [u32; 2], u64) {
    let g = glass::measure_grid(dims, glass::measure_step(p.measure_half, false));
    let full = glass::adapt_window(p.scale);
    let win = if p.measure_half { glass::half_window(full) } else { full };
    let w = [g[0].min(win), g[1].min(win)];
    let pos = [g[0] - w[0] + 1, g[1] - w[1] + 1];
    let b = glass::adapt_block(p.scale);
    let blocks = [pos[0].div_ceil(b), pos[1].div_ceil(b)];
    let texels = u64::from(g[0]) * u64::from(g[1]) + u64::from(pos[0]) * u64::from(g[1]) + u64::from(blocks[0]) * u64::from(blocks[1]) + u64::from(blocks[0]) + 1;
    (p.passes(), g, texels)
}

/// EFFICIENT MAKES THE SMALL PIECES' FROST ONE PASS, AND EVERY SURFACE MEASURES ITS DARKNESS AT HALF SIZE. For each kind
/// of glass surface the passes it records per frame are counted at Full and at Efficient (the materials the frame plans
/// with, `materials_for(..).of(..)`, and the glass that reads the photo, `params_for`), with the measuring passes' size
/// for a surface of the info panel's size.
/// - At Full every kind draws exactly today's glass (the parameters unchanged, field for field) and today's counts: the
///   title bar's pills, the info panel and the tooltips 8 passes (five measures, the half-size frost, its tent, the
///   glass); the menus' darker glass 8 (its two-way frost); the menus' frosted glass and the big panels 6 (their frost
///   is made first); the measures at full size.
/// - At Efficient the small pieces have one frost pass fewer (7: the tent is gone), the menus and the big panels keep
///   their count, and every kind's measure grid is half the surface across and down, so its measuring passes draw
///   about a quarter of the texels.
///
/// FALSIFIER (seen red): the step ignored (`params_for` without `v.step.apply(&mut p)`): Efficient counts as Full.
#[test]
fn efficient_makes_the_small_pieces_frost_one_pass_and_every_surface_measure_at_half_size() {
    let dims = [(323.0 * SCALE) as u32, (243.0 * SCALE) as u32];
    let full = drawing(GlassStep::Full);
    let eff = drawing(GlassStep::Efficient);
    // Full is today's glass, field for field.
    assert_eq!(format!("{:?}", params_for(&full, SCALE, glass::GLASS_TINT)), format!("{:?}", rows_params(&full, SCALE, glass::GLASS_TINT)), "Full: today's glass");
    let kinds: [(&str, Option<Material>, u32, u32); 7] = [
        ("a title bar pill (the pills' glass)", Some(Material::Pills), 8, 7),
        ("the info panel (the panels' glass, from the window)", Some(Material::Panel), 8, 7),
        ("the info panel and corner pills (from the photo)", None, 8, 7),
        ("a tooltip", Some(Material::Tip), 8, 7),
        ("a menu (the menus' frosted glass, the default)", Some(Material::MenuFrost), 6, 6),
        ("the menus' darker glass (the floating EXIF panels, the toast)", Some(Material::Menu), 8, 8),
        ("a big panel", Some(Material::BigPanel), 6, 6),
    ];
    let of = |v: &TrialValues, m: Option<Material>| match m {
        Some(m) => materials_for(v, SCALE, glass::GLASS_TINT).of(m),
        None => params_for(v, SCALE, glass::GLASS_TINT),
    };
    for (what, m, today, efficient) in kinds {
        let (fp, fg, ft) = counts(&of(&full, m), dims);
        let (ep, eg, et) = counts(&of(&eff, m), dims);
        eprintln!("{what}: Full {fp} passes, measure grid {fg:?} ({ft} texels); Efficient {ep} passes, grid {eg:?} ({et} texels)");
        assert_eq!(fp, today, "{what}: Full draws today's passes");
        assert_eq!(fg, dims, "{what}: Full measures every device pixel");
        assert_eq!(ep, efficient, "{what}: Efficient's passes");
        assert_eq!(eg, [dims[0] / 2, dims[1] / 2], "{what}: Efficient measures at half size");
        assert!(et * 3 < ft, "{what}: the measuring passes draw about a quarter of the texels ({et} of {ft})");
        assert!(of(&eff, m).measure_half && !of(&full, m).measure_half, "{what}");
    }
}

// ── The switch, its default and its saved words (6 December 2026) ────────────────────────────────────────────────────

/// The four speed modes (Settings, "Turbo | Balanced | Eco | Custom"), each with the step a person who never picked a
/// level on the switch gets (the owner, message 868: "B").
const MODES: [(u8, &str, GlassStep); 4] = [
    (MODE_PERFORMANCE, "Turbo", GlassStep::Full),
    (MODE_BALANCED, "Balanced", GlassStep::Efficient),
    (MODE_POWER_SAVER, "Eco", GlassStep::Efficient),
    (MODE_CUSTOM, "Custom", GlassStep::Full),
];

/// The word of the switch's cell for step `step`.
fn word(step: GlassStep) -> &'static str {
    if step == GlassStep::Full { "Full" } else { "Efficient" }
}

/// Falcon started with the trial's values `values` (as read from its file `file`) while the speed mode in use is `mode`,
/// as `Glass::boot` starts it.
fn start(app: &ui::MainWindow, values: TrialValues, mode: u8, file: Option<PathBuf>) -> Rc<RefCell<Glass>> {
    Glass::starting(app, values, mode, file, None)
}

/// The speed mode in use becomes `mode`, as the tick hands it on (`window_glass::follow_mode`).
fn mode_changes(app: &ui::MainWindow, glass: &Rc<RefCell<Glass>>, mode: u8) {
    glass.borrow_mut().follow_mode(app, mode);
}

/// Settings open at the height where every card is mounted, Falcon started as [`start`] starts it.
fn started(values: TrialValues, mode: u8, file: Option<PathBuf>) -> (ui::MainWindow, Rc<RefCell<Glass>>) {
    let app = boot(1200.0, 9000.0);
    app.set_motion_ui(false);
    app.set_welcome_open(false);
    let glass = start(&app, values, mode, file);
    app.set_settings_open(true);
    flush();
    hover(&app, 600.0, 300.0);
    (app, glass)
}

/// Settings open at the height where every card is mounted, the glass's values `values` and its file `file`.
fn settings(values: TrialValues, file: Option<PathBuf>) -> (ui::MainWindow, Rc<RefCell<Glass>>) {
    let app = boot(1200.0, 9000.0);
    app.set_motion_ui(false);
    app.set_welcome_open(false);
    let glass = Glass::with_values(&app, values, file, None);
    app.set_settings_open(true);
    flush();
    hover(&app, 600.0, 300.0);
    (app, glass)
}

/// The middle of the cell that says `word` in the card's `Seg` `id`.
fn cell(app: &ui::MainWindow, id: &str, word: &str) -> (f32, f32) {
    let seg = E::find_by_element_id(app, id).next().unwrap_or_else(|| panic!("{id} is mounted"));
    let (sp, ss) = (seg.absolute_position(), seg.size());
    let c = E::find_by_accessible_label(app, word)
        .find(|e| {
            let p = e.absolute_position();
            p.x >= sp.x && p.x < sp.x + ss.width && p.y >= sp.y && p.y < sp.y + ss.height
        })
        .unwrap_or_else(|| panic!("the {word:?} cell of {id}"));
    let (p, s) = (c.absolute_position(), c.size());
    (p.x + s.width / 2.0, p.y + s.height / 2.0)
}

/// The words of the "Glass quality" control's cells, left to right.
fn switch_words(app: &ui::MainWindow) -> Vec<String> {
    let seg = E::find_by_element_id(app, "MainWindow::glassqualityseg").next().expect("the Glass quality control is mounted");
    let mut texts: Vec<(f32, String)> = seg
        .query_descendants()
        .match_type_name("Text")
        .find_all()
        .iter()
        .filter_map(|t| t.accessible_label().map(|l| (t.absolute_position().x, l.to_string())))
        .filter(|(_, l)| !l.is_empty())
        .collect();
    texts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut words: Vec<String> = Vec::new();
    for (_, w) in texts {
        if !words.contains(&w) {
            words.push(w);
        }
    }
    words
}

/// The word of the cell the control shows chosen.
fn shown(app: &ui::MainWindow) -> String {
    let words = switch_words(app);
    usize::try_from(app.get_glass_quality()).ok().and_then(|i| words.get(i).cloned()).unwrap_or_else(|| format!("no cell {}", app.get_glass_quality()))
}

/// Every glass surface draws `step`: the glass that reads the photo and every material the frame plans with are made
/// exactly as at that step.
fn draws(v: &TrialValues, step: GlassStep, what: &str) {
    assert_eq!(v.step, step, "{what}: the step every glass surface draws");
    let want = drawing(step);
    assert_eq!(format!("{:?}", params_for(v, SCALE, glass::GLASS_TINT)), format!("{:?}", params_for(&want, SCALE, glass::GLASS_TINT)), "{what}: the glass that reads the photo");
    for m in [Material::Pills, Material::Panel, Material::Tip, Material::MenuFrost, Material::Menu, Material::BigPanel] {
        assert_eq!(
            format!("{:?}", materials_for(v, SCALE, glass::GLASS_TINT).of(m)),
            format!("{:?}", materials_for(&want, SCALE, glass::GLASS_TINT).of(m)),
            "{what}: {m:?}"
        );
    }
}

/// The trial's file, once its writer has written `want` into it (a bounded wait: the writer is a thread of its own).
fn file_says(path: &Path, want: &str) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if std::fs::read_to_string(path).is_ok_and(|t| t.contains(want)) {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A folder of this row's own under the temporary folder, empty.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("falcon-glassswitch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the row's folder");
    dir
}

/// THE GLASS QUALITY IS A SWITCH OF TWO, "FULL" AND "EFFICIENT", WITH NO NOTE UNDER IT (the owner, message 867). The
/// person opens Settings, Display, Look in the new glass: under "New glass | Legacy blur" the heading "Glass quality" and
/// under it one control with exactly two cells, "Full" then "Efficient", as wide as the switch above it and standing
/// where it stands across; nothing of the card lies under the control.
///
/// FALSIFIERS: any extra cell in `opts`; the note's `Text` left under the control.
#[test]
fn the_glass_quality_is_a_switch_of_full_and_efficient_with_no_note_under_it() {
    let (app, _glass) = started(parse("{}"), MODE_BALANCED, None);
    assert_eq!(switch_words(&app), ["Full", "Efficient"], "two cells, Full then Efficient");
    let rect = |id: &str| {
        let e = E::find_by_element_id(&app, id).next().unwrap_or_else(|| panic!("{id} is mounted"));
        (e.absolute_position(), e.size())
    };
    let (qp, qs) = rect("MainWindow::glassqualityseg");
    let (lp, ls) = rect("MainWindow::glassmatseg");
    let (cp, cs) = rect("MainWindow::glassmatcard");
    assert!((qp.x - lp.x).abs() < 0.01 && (qs.width - ls.width).abs() < 0.01 && (qs.height - ls.height).abs() < 0.01, "as wide and as tall as New glass | Legacy blur, under it");
    let heading = E::find_by_accessible_label(&app, "Glass quality").next().expect("the heading is mounted").absolute_position().y;
    assert!(lp.y < heading && heading < qp.y, "the heading between the Look switch and the control");
    let below: Vec<String> = E::find_by_element_type_name(&app, "Text")
        .filter(|t| {
            let p = t.absolute_position();
            p.x >= cp.x && p.x < cp.x + cs.width && p.y >= qp.y + qs.height && p.y < cp.y + cs.height
        })
        .filter_map(|t| t.accessible_label().map(|l| l.to_string()))
        .filter(|l| !l.is_empty())
        .collect();
    assert!(below.is_empty(), "nothing of the card under the control: {below:?}");
}

/// WITH NOTHING PICKED, THE LEVEL IS THE SPEED MODE'S, AT START AND AT ONCE WHEN THE MODE CHANGES (the owner, message
/// 868: "B"). A person who never picked a level starts Falcon in each speed mode: in Balanced and in Eco the control shows
/// "Efficient" and every glass surface draws Efficient, in Turbo and in Custom "Full" and Full. Then, Settings still open,
/// the speed mode changes to each of the others: the control and every surface follow in the same step.
///
/// FALSIFIERS: `Glass::starting` ignoring the mode (a fixed level at start); `follow_mode` doing nothing (the level
/// stays where it started); `level_of_mode` giving Full for Balanced.
#[test]
fn with_nothing_picked_the_level_is_the_speed_modes_at_start_and_when_it_changes() {
    for (mode, name, step) in MODES {
        let (app, glass) = started(parse("{}"), mode, None);
        assert_eq!(shown(&app), word(step), "started in {name}: the control");
        draws(&glass.borrow().values, step, &format!("started in {name}"));
        for (to, to_name, to_step) in MODES {
            mode_changes(&app, &glass, to);
            assert_eq!(shown(&app), word(to_step), "{name}, then {to_name}: the control");
            draws(&glass.borrow().values, to_step, &format!("{name}, then {to_name}"));
        }
    }
}

/// THE TICK HANDS THE SPEED MODE IN USE TO THE GLASS (Codex review 191: the row above calls `Glass::follow_mode` itself,
/// so it passes with the tick's own call gone). A source rule: the tick in `frame_control.rs` calls
/// `window_glass::follow_mode` with the mode in effect, and that function hands it to the glass.
///
/// FALSIFIER: the tick's call taken out (a change of the speed mode no longer reaches the glass).
#[test]
fn the_tick_hands_the_speed_mode_in_use_to_the_glass() {
    let frame = include_str!("../frame_control.rs");
    assert!(frame.contains("window_glass::follow_mode(&frame, mode_eff.mode);"), "the tick's call");
    let wire = include_str!("../window_glass.rs");
    let at = wire.find("pub(crate) fn follow_mode(").expect("window_glass::follow_mode");
    assert!(wire[at..].lines().take(5).any(|l| l.contains("glass.follow_mode(frame.app, mode)")), "handed on to the glass");
}

/// A FILE WITHOUT THE KEY, WITH ANY OTHER WORD, OR SAVED WHILE NOTHING WAS PICKED, FOLLOWS THE SPEED MODE. The trial's
/// file of a person who never picked a level holds no `quality` (a file from before the control, or one saved since by
/// another change, such as the right pill's pin), or a word that is neither "full" nor "efficient": started from it in
/// each speed mode, the control and every surface are the mode's level. A file saved while nothing was picked reads
/// as nothing picked again.
///
/// FALSIFIERS: `serialize` writing the level in use as the `quality` word (a save makes the mode's level a pick); `parse`
/// taking a word it does not know as a pick.
#[test]
fn a_file_without_the_key_with_another_word_or_saved_with_nothing_picked_follows_the_speed_mode() {
    let dir = temp_dir("unpicked");
    let path = dir.join(FILE_NAME);
    // A file saved while nothing was picked: started in Balanced, the person pins the right pill (a save of the file).
    {
        let (app, glass) = started(parse("{}"), MODE_BALANCED, Some(path.clone()));
        glass.borrow_mut().set_pin(&app, true);
        assert!(file_says(&path, "\"pin\": true"), "the pin saved the file");
    }
    let saved = std::fs::read_to_string(&path).expect("the saved file");
    let texts = [
        ("a file without the key", "{\"on\": true, \"rev\": 5, \"rows\": {}}".to_string()),
        ("another word", "{\"quality\": \"sharpest\"}".to_string()),
        ("a file saved while nothing was picked", saved),
    ];
    for (what, text) in &texts {
        std::fs::write(&path, text).expect("the file");
        for (mode, name, step) in MODES {
            let (app, glass) = started(load_from(&path), mode, None);
            assert_eq!(shown(&app), word(step), "{what}, in {name}: the control");
            draws(&glass.borrow().values, step, &format!("{what}, in {name}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// NOTHING OF AUTO IS READ OR MADE AT START (turned round from `auto_starts_at_the_last_used_step_before_any_frame`, which
/// showed Auto starting at the step its file remembered). A computer that ran a test build with Auto still has its
/// `glass-auto.json` beside the trial's file, remembering Full for this setup. Falcon starts at the speed mode's level
/// (Efficient in Balanced), leaves that file byte for byte as it was, and makes no other file in the folder.
///
/// FALSIFIER: the start reading the old file and using its step: Full.
#[test]
fn nothing_of_auto_is_read_or_made_at_start() {
    let app = boot(800.0, 600.0);
    let dir = temp_dir("auto-left");
    let record = |battery, step| serde_json::json!({
        "key": {
            "version": env!("CARGO_PKG_VERSION"),
            "hardware": {"gpu": "generated", "cpu": "generated", "memory": 8},
            "screen": [800, 600], "scale": 1.0f32.to_bits(), "refresh_mhz": 60_000, "battery": battery,
        },
        "step": step,
    });
    let left = dir.join("glass-auto.json");
    let bytes = serde_json::to_vec(&[record(false, "full"), record(true, "full")]).unwrap();
    std::fs::write(&left, &bytes).unwrap();
    let glass = start(&app, TrialValues::default(), MODE_BALANCED, Some(dir.join(FILE_NAME)));
    draws(&glass.borrow().values, GlassStep::Efficient, "started in Balanced beside an old Auto file");
    assert_eq!(std::fs::read(&left).unwrap(), bytes, "the old file is left as it was");
    let names: Vec<String> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["glass-auto.json"], "no file made at start");
    let _ = std::fs::remove_dir_all(&dir);
}

/// PINNED (passes before and after the switch): A SAVED OR PICKED LEVEL GIVES THAT CHOICE, AND STAYS THROUGH CHANGES OF
/// THE SPEED MODE AND A RESTART. A saved "full" starts on Full in Balanced and a saved "efficient" on Efficient in Turbo.
/// Then, started in Balanced with nothing picked, the person picks "Full": the step is Full at once and the file says
/// "full"; the speed mode becomes Eco and Full stays; Falcon started again from the file in Eco shows Full. They pick
/// "Efficient": Efficient at once, saved; the mode becomes Turbo and Efficient stays, and stays after a restart in Turbo.
///
/// FALSIFIERS: `follow_mode` overriding a pick (Full turns Efficient in Eco); `set_quality` not saving (a restart forgets
/// the pick).
#[test]
fn a_saved_or_picked_level_stays_through_speed_mode_changes_and_restarts() {
    let (app, glass) = started(parse("{\"quality\": \"full\"}"), MODE_BALANCED, None);
    assert_eq!(shown(&app), "Full", "a saved \"full\" in Balanced");
    draws(&glass.borrow().values, GlassStep::Full, "a saved \"full\" in Balanced");
    let (app, glass) = started(parse("{\"quality\": \"efficient\"}"), MODE_PERFORMANCE, None);
    assert_eq!(shown(&app), "Efficient", "a saved \"efficient\" in Turbo");
    draws(&glass.borrow().values, GlassStep::Efficient, "a saved \"efficient\" in Turbo");

    let dir = temp_dir("picked");
    let path = dir.join(FILE_NAME);
    let (app, glass) = started(parse("{}"), MODE_BALANCED, Some(path.clone()));
    for (pick, step, then, then_name) in [("Full", GlassStep::Full, MODE_POWER_SAVER, "Eco"), ("Efficient", GlassStep::Efficient, MODE_PERFORMANCE, "Turbo")] {
        let (x, y) = cell(&app, "MainWindow::glassqualityseg", pick);
        click(&app, x, y);
        assert_eq!(shown(&app), pick, "{pick} picked: the control");
        draws(&glass.borrow().values, step, &format!("{pick} picked, at once"));
        assert!(file_says(&path, &format!("\"quality\": \"{}\"", pick.to_lowercase())), "{pick}: saved as its word");
        mode_changes(&app, &glass, then);
        assert_eq!(shown(&app), pick, "{pick} picked, then {then_name}: the control");
        draws(&glass.borrow().values, step, &format!("{pick} picked, then {then_name}"));
        let (again, g2) = started(load_from(&path), then, None);
        assert_eq!(shown(&again), pick, "{pick}, started again in {then_name}: the control");
        draws(&g2.borrow().values, step, &format!("{pick}, started again in {then_name}"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A CLICK ON THE CELL THAT IS ALREADY LIT IS A PICK BY HAND TOO (Codex review 191; the owner, message 868: until a
/// person picks by hand the level follows the speed mode, and a level picked by hand stays). A person who never picked
/// starts Falcon in Balanced, sees "Efficient" lit and clicks it: the file says "efficient"; the speed mode becomes Turbo
/// and Efficient stays, and stays after a restart in Turbo. The same for "Full", lit in Turbo, through Balanced.
///
/// FALSIFIER: the control dropping a click on its lit cell (`if (i != root.glass-quality)` round the callback in the
/// Look card): nothing is saved, and the next change of the speed mode takes the level with it.
#[test]
fn a_click_on_the_lit_cell_is_a_pick_by_hand_and_stays_through_speed_mode_changes_and_restarts() {
    for (mode, name, pick, step, then, then_name) in [
        (MODE_BALANCED, "Balanced", "Efficient", GlassStep::Efficient, MODE_PERFORMANCE, "Turbo"),
        (MODE_PERFORMANCE, "Turbo", "Full", GlassStep::Full, MODE_BALANCED, "Balanced"),
    ] {
        let dir = temp_dir(&format!("lit-{}", pick.to_lowercase()));
        let path = dir.join(FILE_NAME);
        let (app, glass) = started(parse("{}"), mode, Some(path.clone()));
        assert_eq!(shown(&app), pick, "started in {name} with nothing picked: the lit cell");
        let (x, y) = cell(&app, "MainWindow::glassqualityseg", pick);
        click(&app, x, y);
        assert_eq!(shown(&app), pick, "{pick} clicked while lit: the control");
        draws(&glass.borrow().values, step, &format!("{pick} clicked while lit"));
        assert!(file_says(&path, &format!("\"quality\": \"{}\"", pick.to_lowercase())), "{pick} clicked while lit: saved as its word");
        mode_changes(&app, &glass, then);
        assert_eq!(shown(&app), pick, "{pick} clicked while lit, then {then_name}: the control");
        draws(&glass.borrow().values, step, &format!("{pick} clicked while lit, then {then_name}"));
        let (again, g2) = started(load_from(&path), then, None);
        assert_eq!(shown(&again), pick, "{pick} clicked while lit, started again in {then_name}: the control");
        draws(&g2.borrow().values, step, &format!("{pick} clicked while lit, started again in {then_name}"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// WITH LEGACY BLUR CHOSEN THE GLASS QUALITY IS HIDDEN (the owner, message 810: "glass quality should be hidden in legacy
/// looks"). The person chooses "Legacy blur" in the Look card: the heading "Glass quality" and the control are gone, and
/// the choice made before stays. Back on "New glass" both are there again, showing that choice, and a click on a cell
/// takes effect.
///
/// FALSIFIER: the `if root.glass-on` taken off the control's block in the Look card (the control stays under Legacy blur).
#[test]
fn with_legacy_blur_the_glass_quality_slider_is_hidden() {
    let (app, glass) = settings(parse("{\"on\": true, \"quality\": \"full\"}"), None);
    let cell_before = app.get_glass_quality();
    let (bx, by) = cell(&app, "MainWindow::glassmatseg", "Legacy blur");
    click(&app, bx, by);
    assert!(!app.get_glass_on() && !glass.borrow().values.on, "Legacy blur chosen");
    assert!(E::find_by_element_id(&app, "MainWindow::glassqualityseg").next().is_none(), "no control under Legacy blur");
    assert!(E::find_by_accessible_label(&app, "Glass quality").next().is_none(), "the heading is not shown under Legacy blur");
    assert_eq!((app.get_glass_quality(), glass.borrow().values.step), (cell_before, GlassStep::Full), "the choice stays");
    assert_eq!(glass.borrow().values.quality, Some(GlassQuality::Full), "and stays a level picked by hand");
    let (gx, gy) = cell(&app, "MainWindow::glassmatseg", "New glass");
    click(&app, gx, gy);
    assert!(E::find_by_accessible_label(&app, "Glass quality").next().is_some(), "the heading is back on New glass");
    assert_eq!(shown(&app), "Full", "showing the choice");
    let (x, y) = cell(&app, "MainWindow::glassqualityseg", "Efficient");
    click(&app, x, y);
    assert_eq!((shown(&app).as_str(), glass.borrow().values.step), ("Efficient", GlassStep::Efficient), "back on New glass the pick lands");
}
