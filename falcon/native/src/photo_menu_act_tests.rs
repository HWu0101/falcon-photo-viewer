//! THE ROWS' CLICKS AND THE MENU'S COMMANDS, RECORDED: the open folder's half of the falsifier of the clean-up's step
//! 1.6 (b), "every click, key and Mac menu bar command does exactly what it did, in the same order, including the cases
//! where it does nothing". For every state of the open folder's table (`photo_view_cases`, the states of step (a) that
//! change a row), each also with every live term that changes a row's availability or a gate flipped WITH THE MENU
//! OPEN, every row of the open menu is clicked (the header, the five stars, each item, top to bottom) and every command
//! id is sent through `menu-action` both as a row's click and as a key; one line says what it caused: the window
//! callbacks it called, in order, each with its arguments and the two menus' flags at the call, then the two flags,
//! `menu-key-used` and `menu-action`'s answer. Every window callback a row can reach is a recorder here, so a handler's
//! own effects never feed the next line. The Library's half: `photo_menu_act_library_tests.rs`.
//!
//! An instrument, ignored in the suite (it clicks about 17 000 rows): `FALCON_MENU_RECORD=<file>` writes the recording;
//! `FALCON_MENU_RECORD_REF=<file>` compares it line for line with the file another build wrote and fails naming the
//! first differences; `FALCON_MENU_RECORD_ONLY=header` records the header's clicks alone. Made at BASE `b32b38dd` (the recording in the step's scratch folder), compared at its head.
//!
//! Also here: the row that a row's action reads the facts the door kept (the main session's answer to Q1), and the
//! cost of a click (ignored; it prints).

use std::cell::Cell;

use super::*;

/// The two menus' flags, as `[photo menu, Review tile's menu]`.
fn flags(app: &ui::MainWindow) -> String {
    format!("[{}{}]", u8::from(app.get_ctx_open()), u8::from(app.get_sel_ctx_open()))
}

/// Every window callback a row of either menu, `menu-action` or a gate can call, each recording its call (with its
/// arguments and the flags at the call) in place of its handler. `stale` is what the current-menu check answers.
pub(crate) fn listen(app: &ui::MainWindow, stale: Rc<Cell<bool>>) -> Rc<RefCell<Vec<String>>> {
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    macro_rules! rec {
        ($on:ident, $name:literal, ($($a:ident),*)) => {{
            let (l, aw) = (log.clone(), app.as_weak());
            app.$on(move |$($a),*| {
                let w = aw.upgrade().expect("the window");
                let args: Vec<String> = vec![$(format!("{:?}", $a)),*];
                l.borrow_mut().push(format!("{}({}) {}", $name, args.join(","), flags(&w)));
            });
        }};
    }
    rec!(on_copy_ctx_name, "copy-ctx-name", ());
    rec!(on_sel_toggle_flag, "sel-toggle-flag", (i, m));
    rec!(on_sel_toggle_reject, "sel-toggle-reject", (i, m));
    rec!(on_sel_unmark, "sel-unmark", (i, m));
    rec!(on_sel_set_rating, "sel-set-rating", (i, r, m));
    rec!(on_bulk_mark, "bulk-mark", (k));
    rec!(on_bulk_rate_ask, "bulk-rate-ask", (n));
    rec!(on_bulk_rate_ask_key, "bulk-rate-ask-key", (n));
    rec!(on_bulk_delete_ask, "bulk-delete-ask", ());
    rec!(on_delete_shot, "delete-shot", (i));
    rec!(on_bulk_rotate, "bulk-rotate", (t));
    rec!(on_rotate_shot, "rotate-shot", (i, t));
    rec!(on_copy_selected, "copy-selected", (m));
    rec!(on_copy_files, "copy-files", (i, m));
    rec!(on_undo, "undo", ());
    rec!(on_redo, "redo", ());
    rec!(on_sel_gesture, "sel-gesture", (i, k, p));
    rec!(on_select_all_displayed, "select-all-displayed", ());
    rec!(on_clear_selection, "clear-selection", ());
    rec!(on_select_new_edited, "select-new-edited", ());
    rec!(on_sel_to_compare, "sel-to-compare", (i, h));
    rec!(on_pan_reset, "pan-reset", ());
    rec!(on_toggle_info_panel, "toggle-info-panel", ());
    rec!(on_toggle_fullscreen, "toggle-fullscreen", ());
    rec!(on_float_exif_open, "float-exif-open", (i, x, y));
    rec!(on_reveal_shot, "reveal-shot", (i));
    rec!(on_reveal_selected, "reveal-selected", ());
    rec!(on_roll_select_all, "roll-select-all", ());
    rec!(on_roll_clear_selection, "roll-clear-selection", ());
    let (l, aw) = (log.clone(), app.as_weak());
    app.on_context_stale(move || {
        let w = aw.upgrade().expect("the window");
        l.borrow_mut().push(format!("context-stale?={} {}", stale.get(), flags(&w)));
        stale.get()
    });
    log
}

/// A live term set to another value with the menu open; the closure puts it back.
pub(crate) type Flip = (&'static str, fn(&ui::MainWindow, &Cell<bool>) -> Box<dyn Fn(&ui::MainWindow, &Cell<bool>)>);

/// Every live term that changes a row's availability or a gate before the row (`photo_menu::view`'s live terms, the
/// window's `modal-open` and `capture-armed`, the current-menu check), and the setting a rating key reads.
pub(crate) const FLIPS: [Flip; 16] = [
    ("as opened", |_, _| Box::new(|_, _| {})),
    ("can-cull-undo", |a, _| { let was = a.get_can_cull_undo(); a.set_can_cull_undo(!was); Box::new(move |a, _| a.set_can_cull_undo(was)) }),
    ("can-cull-redo", |a, _| { let was = a.get_can_cull_redo(); a.set_can_cull_redo(!was); Box::new(move |a, _| a.set_can_cull_redo(was)) }),
    ("count-all", |a, _| { let was = a.get_count_all(); a.set_count_all(if was >= 2 { 1 } else { 9 }); Box::new(move |a, _| a.set_count_all(was)) }),
    ("count-selected", |a, _| { let was = a.get_count_selected(); a.set_count_selected(if was > 0 { 0 } else { 2 }); Box::new(move |a, _| a.set_count_selected(was)) }),
    ("sel-open", |a, _| { let was = a.get_sel_open(); a.set_sel_open(!was); Box::new(move |a, _| a.set_sel_open(was)) }),
    ("sel-row-count", |a, _| { let was = a.get_sel_row_count(); a.set_sel_row_count(if was > 0 { 0 } else { 3 }); Box::new(move |a, _| a.set_sel_row_count(was)) }),
    ("immersive", |a, _| { let was = a.get_immersive(); a.set_immersive(!was); Box::new(move |a, _| a.set_immersive(was)) }),
    ("compare", |a, _| { let was = a.get_compare(); a.set_compare(!was); Box::new(move |a, _| a.set_compare(was)) }),
    ("capture-armed", |a, _| { let was = a.get_capture_armed(); a.set_capture_armed(!was); Box::new(move |a, _| a.set_capture_armed(was)) }),
    ("zoom (at-fit)", |a, _| { let was = a.get_zoom(); a.set_zoom(if was > 1.0 { 1.0 } else { 2.0 }); Box::new(move |a, _| a.set_zoom(was)) }),
    ("info-open", |a, _| { let was = a.get_info_open(); a.set_info_open(!was); Box::new(move |a, _| a.set_info_open(was)) }),
    ("opening-photo", |a, _| { let was = a.get_opening_photo(); a.set_opening_photo(!was); Box::new(move |a, _| a.set_opening_photo(was)) }),
    ("about-open (modal-open)", |a, _| { let was = a.get_about_open(); a.set_about_open(!was); Box::new(move |a, _| a.set_about_open(was)) }),
    ("the menu stale", |_, s| { s.set(true); Box::new(|_, s| s.set(false)) }),
    ("same-key-clear", |a, _| { let was = a.get_same_key_clear(); a.set_same_key_clear(!was); Box::new(move |a, _| a.set_same_key_clear(was)) }),
];

/// Every id `menu-action` takes at BASE, and four it does not.
pub(crate) const COMMAND_IDS: [&str; 24] = [
    "flag", "reject", "unflag", "delete", "delete-one", "rotcw", "rotccw", "copy", "copy-fin", "copy-raw", "copy-both",
    "rate0", "rate1", "rate2", "rate3", "rate4", "rate5", "undo", "redo",
    "select", "reveal", "open", "zoom", "",
];

/// One clickable thing of the open menu: its name in the recording and how to find it again after a reopen.
#[derive(Clone)]
pub(crate) enum Target {
    Header,
    Star(i32),
    /// The k-th `MenuItem` of the open menu, top to bottom, with its words.
    Item(usize, String),
}

impl Target {
    pub(crate) fn name(&self) -> String {
        match self {
            Target::Header => "the header".into(),
            Target::Star(n) => format!("star {n}"),
            Target::Item(k, words) => format!("row {k} {words:?}"),
        }
    }
}

/// The open menu's panel (x, y, w, h).
fn panel(app: &ui::MainWindow, review: bool) -> (f32, f32, f32, f32) {
    let host = if review { "MainWindow::sctxmenu / MenuPanel::panel" } else { "MainWindow::ctxmenu / MenuPanel::panel" };
    find(app, host).first().map(rect).unwrap_or_else(|| panic!("the menu {host} is open"))
}

fn inside(p: (f32, f32, f32, f32), e: &E) -> bool {
    let (x, y) = mid(rect(e));
    x > p.0 && x < p.0 + p.2 && y > p.1 && y < p.1 + p.3
}

/// The open menu's items, top to bottom.
fn items(app: &ui::MainWindow, review: bool) -> Vec<E> {
    let p = panel(app, review);
    let mut v: Vec<E> = E::find_by_element_type_name(app, "MenuItem").filter(|e| inside(p, e)).collect();
    v.sort_by(|a, b| rect(a).1.total_cmp(&rect(b).1));
    v
}

/// Only the header's clicks are recorded (`FALCON_MENU_RECORD_ONLY=header`), no other row and no command.
pub(crate) fn header_only() -> bool {
    std::env::var("FALCON_MENU_RECORD_ONLY").is_ok_and(|v| v == "header")
}

/// Everything clickable in the open menu (the header alone with [`header_only`]).
pub(crate) fn targets(app: &ui::MainWindow, review: bool) -> Vec<Target> {
    frame(app);
    if header_only() {
        return vec![Target::Header];
    }
    let mut t = vec![Target::Header];
    t.extend((1..=5).map(Target::Star));
    for (k, e) in items(app, review).iter().enumerate() {
        t.push(Target::Item(k, e.accessible_label().map(|s| s.to_string()).unwrap_or_default()));
    }
    t
}

/// A real click on the target in the open menu (an item by its place: a flipped live term may change its words).
/// False, and nothing clicked, when the target is not on screen in the open menu.
pub(crate) fn click_target(app: &ui::MainWindow, review: bool, target: &Target) -> bool {
    frame(app);
    let e = match target {
        // The header's own touch area, as wide as its name (none on the counted header, which copies nothing).
        Target::Header => {
            let p = panel(app, review);
            match E::find_by_element_id(app, "MenuHeader::hta").find(|e| inside(p, e) && e.size().width > 0.5) {
                Some(e) => e,
                None => return false,
            }
        }
        Target::Star(n) => {
            // The star of the open menu's rating row, inside its mount (step (c): one component, two mounts).
            let id = format!("MainWindow::{} / PhotoMenuRow::s{n}", if review { "sctxmenu" } else { "ctxmenu" });
            let star = find(app, &id).into_iter().next();
            star.unwrap_or_else(|| panic!("the star {id}"))
        }
        Target::Item(k, _) => match items(app, review).into_iter().nth(*k) {
            Some(e) => e,
            None => return false,
        },
    };
    e.mock_single_click(PointerEventButton::Left);
    flush();
    true
}

/// The line of one click or command: what the log holds since `from`, then the flags, `menu-key-used` and the answer.
pub(crate) fn line(app: &ui::MainWindow, log: &RefCell<Vec<String>>, label: String, answer: Option<bool>) -> String {
    let calls = std::mem::take(&mut *log.borrow_mut());
    let answer = answer.map_or("-".to_string(), |a| a.to_string());
    format!("{label}: {} => {} key-used {} answer {answer}", if calls.is_empty() { "nothing".into() } else { calls.join(" ; ") },
        flags(app), app.get_menu_key_used())
}

/// Writes the recording to `write`, and compares it line for line with the one another build wrote to `compare`.
pub(crate) fn keep_or_compare_at(lines: &[String], write: Option<std::ffi::OsString>, compare: Option<std::ffi::OsString>) {
    if let Some(path) = write {
        std::fs::write(&path, lines.join("
") + "
").expect("the recording's file");
        println!("recorded {} lines to {}", lines.len(), PathBuf::from(path).display());
    }
    if let Some(path) = compare {
        let base = std::fs::read_to_string(&path).expect("the reference recording");
        let base: Vec<&str> = base.lines().collect();
        // Each differing line, and the first of each kind (the flip and the click or command, any state), so that
        // several faults planted at once each show.
        let (mut n, mut kinds) = (0usize, Vec::<(String, String)>::new());
        for i in 0..base.len().max(lines.len()) {
            let (b, h) = (base.get(i).copied().unwrap_or("(none)"), lines.get(i).map_or("(none)", String::as_str));
            if b != h {
                n += 1;
                let label = b.split_once(": ").map_or(b, |(l, _)| l);
                let kind = label.split(" | ").skip(1).collect::<Vec<_>>().join(" | ");
                if kinds.len() < 400 && !kinds.iter().any(|(k, _)| *k == kind) {
                    kinds.push((kind, format!("line {}:
  BASE {b}
  HEAD {h}", i + 1)));
                }
            }
        }
        assert!(n == 0, "{n} line(s) differ from the reference ({} lines here, {} there); the first of each kind:
{}", lines.len(),
            base.len(), kinds.into_iter().map(|(_, e)| e).collect::<Vec<_>>().join("
"));
        println!("the same as the reference, {} lines", lines.len());
    }
}

/// The open folder's recording (see the file's head).
fn the_open_folders_recording() -> Vec<String> {
    let app = boot(W, H);
    super::super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    wire_populate(&app, &folder);
    let stale = Rc::new(Cell::new(false));
    let log = listen(&app, stale.clone());
    let mut lines = Vec::new();
    for (name, site, set) in photo_view_cases() {
        start(&app, &folder);
        set(&app, &folder);
        flush();
        open_at(&app, &folder, site);
        let review = matches!(site, Site::ReviewTile(_));
        assert_eq!((app.get_ctx_open(), app.get_sel_ctx_open()), (!review, review), "{name}: the site opened its menu");
        log.borrow_mut().clear();
        let reopen = |app: &ui::MainWindow| {
            app.set_menu_key_used(false);
            crate::photo_menu::set_open(app, false, !review);
            crate::photo_menu::set_open(app, true, review);
            flush();
        };
        let all = targets(&app, review);
        for (flip_name, flip) in FLIPS {
            reopen(&app);
            let back = flip(&app, &stale);
            flush();
            for t in &all {
                reopen(&app);
                let on_screen = click_target(&app, review, t);
                let label = format!("{name} | {flip_name} | click {}{}", t.name(), if on_screen { "" } else { " (not on screen)" });
                lines.push(line(&app, &log, label, None));
            }
            for id in COMMAND_IDS.iter().filter(|_| !header_only()) {
                for via_key in [false, true] {
                    reopen(&app);
                    let answer = app.invoke_menu_action((*id).into(), via_key);
                    flush();
                    lines.push(line(&app, &log, format!("{name} | {flip_name} | menu-action({id:?}, {via_key})"), Some(answer)));
                }
            }
            back(&app, &stale);
            flush();
        }
        // No menu open: every command takes the caller's own arm.
        app.set_ctx_open(false);
        app.set_sel_ctx_open(false);
        app.set_menu_key_used(false);
        flush();
        for id in COMMAND_IDS.iter().filter(|_| !header_only()) {
            let answer = app.invoke_menu_action((*id).into(), true);
            lines.push(line(&app, &log, format!("{name} | no menu open | menu-action({id:?}, true)"), Some(answer)));
        }
    }
    lines
}

/// The recording of the open folder's menus, written or compared (see the file's head).
#[test]
#[ignore = "an instrument: FALCON_MENU_RECORD=<file> writes, FALCON_MENU_RECORD_REF=<file> compares"]
fn every_click_and_command_of_the_open_folders_menus_does_what_it_did() {
    let lines = the_open_folders_recording();
    assert!(lines.len() > if header_only() { 500 } else { 10_000 }, "the table recorded {} lines", lines.len());
    keep_or_compare_at(&lines, std::env::var_os("FALCON_MENU_RECORD"), std::env::var_os("FALCON_MENU_RECORD_REF"));
}

/// THE COST OF A CLICK: a real click on a row (Flag) and a command by key (`menu-action("flag", true)`) on the open
/// folder's menu, a single photo and a counted selection, each the median of 400 timed calls (the reopen between calls
/// not timed), the median of five runs; printed. Run at BASE and at head with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement: prints the cost of a click"]
fn the_cost_of_a_click() {
    let app = boot(W, H);
    super::super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    wire_populate(&app, &folder);
    let log = listen(&app, Rc::new(Cell::new(false)));
    let mut report = Vec::new();
    for (what, picks) in [("one photo", vec![]), ("a selection of three", vec![2usize, 5, 7])] {
        start(&app, &folder);
        folder.select(&app, &picks);
        open_at(&app, &folder, Site::Film(5));
        let flag = items(&app, false).into_iter().position(|e| e.accessible_label().is_some_and(|l| l.starts_with("Flag") || l.starts_with("Unflag")))
            .expect("the Flag row");
        let words = items(&app, false)[flag].accessible_label().unwrap().to_string();
        let target = Target::Item(flag, words);
        let (mut clicks, mut keys) = (Vec::new(), Vec::new());
        for _ in 0..5 {
            let (mut c, mut k) = (Vec::new(), Vec::new());
            for _ in 0..400 {
                crate::photo_menu::show(&app, false);
                flush();
                frame(&app);
                let e = match &target { Target::Item(k, _) => items(&app, false).into_iter().nth(*k).unwrap(), _ => unreachable!() };
                let t0 = std::time::Instant::now();
                e.mock_single_click(PointerEventButton::Left);
                c.push(t0.elapsed().as_secs_f64() * 1e6);
                crate::photo_menu::show(&app, false);
                flush();
                let t0 = std::time::Instant::now();
                app.invoke_menu_action("flag".into(), true);
                k.push(t0.elapsed().as_secs_f64() * 1e6);
                log.borrow_mut().clear();
            }
            c.sort_by(f64::total_cmp);
            k.sort_by(f64::total_cmp);
            clicks.push(c[c.len() / 2]);
            keys.push(k[k.len() / 2]);
        }
        clicks.sort_by(f64::total_cmp);
        keys.sort_by(f64::total_cmp);
        report.push(format!("COST OF A CLICK, {what}: a click on the Flag row {:.1} us, the Flag key {:.1} us (median of five runs of 400; runs {:?} / {:?})",
            clicks[2], keys[2], clicks.iter().map(|v| (v * 10.0).round() / 10.0).collect::<Vec<_>>(), keys.iter().map(|v| (v * 10.0).round() / 10.0).collect::<Vec<_>>()));
        // Where a command's time goes (the head's parts: reading the open menu from the door's state, the live terms,
        // one row's view; the read-back of the facts from the window, `MenuFacts::read`, is gone).
        crate::photo_menu::show(&app, false);
        flush();
        let part = |f: &dyn Fn()| {
            let mut t: Vec<f64> = (0..400).map(|_| { let t0 = std::time::Instant::now(); f(); t0.elapsed().as_secs_f64() * 1e6 }).collect();
            t.sort_by(f64::total_cmp);
            t[t.len() / 2]
        };
        let facts = part(&|| { std::hint::black_box(crate::photo_menu::open_menu(&app)); });
        let live = part(&|| { std::hint::black_box(app.get_menu_live()); });
        let (source, f) = crate::photo_menu::open_menu(&app).expect("a menu is open");
        let l = app.get_menu_live();
        let one = part(&|| { std::hint::black_box(crate::photo_menu::view(crate::photo_menu::Row::Flag, source, &f, &l)); });
        report.push(format!("  its parts at head (medians of 400): open_menu {facts:.1} us, menu-live {live:.1} us, one row's view {one:.1} us"));
    }
    println!("{}", report.join("\n"));
}

/// Where two facts' debug texts differ, line by line.
pub(crate) fn differences(kept: &str, read: &str) -> Vec<String> {
    let (a, b): (Vec<&str>, Vec<&str>) = (kept.lines().collect(), read.lines().collect());
    (0..a.len().max(b.len()))
        .filter(|&i| a.get(i) != b.get(i))
        .map(|i| format!("kept {:?}, read {:?}", a.get(i).map(|s| s.trim()), b.get(i).map(|s| s.trim())))
        .collect()
}

/// THE FACTS A ROW'S ACTION READS ARE THE DOOR'S (the main session's answer to Q1, 23 November 2026): in every state of
/// the open folder's table, once the real site opened the menu through the door, what `photo_menu::perform` reads
/// (`open_menu`: the door's state while that menu's own flag is open) is the door's own source and facts, field for
/// field. The Library's sources: `photo_menu_act_library_tests.rs`.
///
/// FALSIFIER (run red first): `open.then_some((source, MenuFacts { rotate_blocked: false, ..facts }))` in place of
/// `open.then_some((source, facts))` in `open_menu` (the animated GIF's state differs).
#[test]
fn a_rows_action_reads_the_facts_the_door_kept_in_every_state_of_the_open_folder() {
    let app = boot(W, H);
    super::super::wire(&app);
    keys_as_the_app(&app);
    let folder = Folder::new();
    wire_populate(&app, &folder);
    let mut faults = Vec::new();
    for (name, site, set) in photo_view_cases() {
        start(&app, &folder);
        set(&app, &folder);
        flush();
        open_at(&app, &folder, site);
        let kept = opened(&app).expect("the door kept the open menu");
        let read = crate::photo_menu::open_menu(&app).expect("a menu is open");
        if kept.0 != read.0 {
            faults.push(format!("{name}: the door's source {:?}, the action reads {:?}", kept.0, read.0));
        }
        for d in differences(&format!("{:#?}", kept.1), &format!("{:#?}", read.1)) {
            faults.push(format!("{name}: {d}"));
        }
    }
    assert!(faults.is_empty(), "{} difference(s):
{}", faults.len(), faults.join("
"));
}
