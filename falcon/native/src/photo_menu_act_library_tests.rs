//! THE ROWS' CLICKS AND THE MENU'S COMMANDS OVER THE LIBRARY, RECORDED: the Library's half of the falsifier of the
//! clean-up's step 1.6 (b) (the open folder's: `photo_menu_act_tests.rs`, whose recorders, flips and lines this uses). On
//! the roll's rig, with the roll's REAL handlers (the marks, the selection, the Review panel's way into the photo view,
//! the reveal): for every state of step (a)'s Library table, each also with every live term that changes a row's
//! availability or a gate flipped with the menu open, every row of the open menu is clicked and every command id is sent
//! through `menu-action` as a row's click and as a key, each on a menu opened afresh through its real site; one line says
//! what it caused: the window callbacks it called (the header's copy, Undo and Redo, which are recorders here), then what
//! the roll's handlers changed (every photo's marks, the chosen tiles, Select all and Clear selection among them since
//! the owner's 4B of 24 November 2026 routed those two rows through the roll's handlers, the roll's sentences, the
//! reveals, the photos opened), the two flags, `menu-key-used` and the answer. A child of
//! `photo_menu_library_tests.rs` (the roll's rig is private to its test modules).
//!
//! Also here: the row that a row's action over the Library reads the facts the door kept.
//!
//! The recording is an instrument, ignored in the suite: `FALCON_MENU_RECORD_LIB=<file>` writes, `FALCON_MENU_RECORD_LIB_REF=<file>`
//! compares (the open folder's writer and comparer, `keep_or_compare_at`).

use super::*;
use crate::photo_menu::tests::act as rec;

/// The roll's state a handler can change, as text.
fn roll_state(rig: &Rig, photos: usize) -> String {
    let bits: Vec<String> = (0..photos).map(|r| rig.bits(r).to_string()).collect();
    format!("marks {} chosen {:?} asked {:?}", bits.join(","), rig.chosen(), rig.asked.borrow())
}

/// A live term set to another value with the menu open (the roll's own current-menu check for "stale": a new roll
/// session under the open menu); the closure puts it back.
type LibFlip = (&'static str, fn(&Rig) -> Box<dyn Fn(&Rig)>);

const LIB_FLIPS: [LibFlip; 8] = [
    ("as opened", |_| Box::new(|_| {})),
    ("can-cull-undo", |r| { let was = r.app.get_can_cull_undo(); r.app.set_can_cull_undo(!was); Box::new(move |r| r.app.set_can_cull_undo(was)) }),
    ("can-cull-redo", |r| { let was = r.app.get_can_cull_redo(); r.app.set_can_cull_redo(!was); Box::new(move |r| r.app.set_can_cull_redo(was)) }),
    ("opening-photo", |r| { let was = r.app.get_opening_photo(); r.app.set_opening_photo(!was); Box::new(move |r| r.app.set_opening_photo(was)) }),
    ("about-open (modal-open)", |r| { let was = r.app.get_about_open(); r.app.set_about_open(!was); Box::new(move |r| r.app.set_about_open(was)) }),
    ("capture-armed", |r| { let was = r.app.get_capture_armed(); r.app.set_capture_armed(!was); Box::new(move |r| r.app.set_capture_armed(was)) }),
    ("the menu stale (a new roll session)", |r| {
        let was = r.view.borrow().cancelled;
        r.view.borrow_mut().cancelled = was.wrapping_add(1);
        Box::new(move |r| r.view.borrow_mut().cancelled = was)
    }),
    ("same-key-clear", |r| { let was = r.app.get_same_key_clear(); r.app.set_same_key_clear(!was); Box::new(move |r| r.app.set_same_key_clear(was)) }),
];

/// The Library's recording (see the file's head).
#[test]
#[ignore = "an instrument: FALCON_MENU_RECORD_LIB=<file> writes, FALCON_MENU_RECORD_LIB_REF=<file> compares"]
fn every_click_and_command_of_the_librarys_menus_does_what_it_did() {
    let rig = menus_rig();
    let photos = 12;
    // The rows' window callbacks are recorders (their handlers would feed the next line); the roll's own handlers run.
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    for (name, set) in [("copy-ctx-name", 0), ("undo", 1), ("redo", 2)] {
        let (l, aw) = (log.clone(), rig.app.as_weak());
        let push = move || {
            let w = aw.upgrade().expect("the window");
            l.borrow_mut().push(format!("{name}() [{}{}]", u8::from(w.get_ctx_open()), u8::from(w.get_sel_ctx_open())));
        };
        match set {
            0 => rig.app.on_copy_ctx_name(push),
            1 => rig.app.on_undo(push),
            _ => rig.app.on_redo(push),
        }
    }
    let (a1, a2, a4, b1, b3) = (rig.rank_of("a", 1), rig.rank_of("a", 2), rig.rank_of("a", 4), rig.rank_of("b", 1), rig.rank_of("b", 3));
    let x = rig.clear_of_panel(1);
    type Case<'a> = (&'a str, Box<dyn Fn(&Rig) + 'a>, bool);
    let cases: Vec<Case> = vec![
        ("a roll tile, nothing chosen", Box::new(move |r: &Rig| r.roll_menu_on(a2)), false),
        ("a roll tile chosen alone", Box::new(move |r: &Rig| { r.click_with(a2, true, false); r.roll_menu_on(a2) }), false),
        ("a roll tile among three chosen in one folder", Box::new(move |r: &Rig| {
            for k in [a1, a2, a4] { r.click_with(k, true, false); }
            r.roll_menu_on(a2)
        }), false),
        ("a roll tile among three chosen in two folders", Box::new(move |r: &Rig| {
            for k in [a1, a2, b1] { r.click_with(k, true, false); }
            r.roll_menu_on(b1)
        }), false),
        ("a roll tile not chosen, two others are", Box::new(move |r: &Rig| {
            for k in [a1, a4] { r.click_with(k, true, false); }
            r.roll_menu_on(b3)
        }), false),
        ("a flagged and rated roll tile", Box::new(move |r: &Rig| {
            if r.bits(b3) & 8 == 0 { r.mark(b3, "p"); }
            if r.bits(b3) & 7 != 4 { r.mark(b3, "4"); }
            r.roll_menu_on(b3)
        }), false),
        ("a rejected roll tile", Box::new(move |r: &Rig| { if r.bits(a4) & 16 == 0 { r.mark(a4, "x"); } r.roll_menu_on(a4) }), false),
        ("the panel, one tile chosen", Box::new(move |r: &Rig| { r.click_with(x, true, false); r.panel_menu_on() }), true),
        ("the panel, three chosen", Box::new(move |r: &Rig| {
            let (y, z) = (r.clear_of_panel(x + 1), r.rank_of("b", 5));
            for k in [x, y, z] { r.click_with(k, true, false); }
            r.panel_menu_on()
        }), true),
    ];
    let lines = RefCell::new(Vec::new());
    let mut said = 0usize;
    // A reveal's files from their folder on (the generated root's name differs from run to run).
    let files = |calls: Vec<Vec<std::path::PathBuf>>| -> Vec<Vec<String>> {
        calls.iter().map(|c| c.iter().map(|p| {
            let n: Vec<String> = p.iter().rev().take(2).map(|s| s.to_string_lossy().into_owned()).collect();
            n.into_iter().rev().collect::<Vec<_>>().join("/")
        }).collect()).collect()
    };
    let mut entry = |rig: &Rig, label: String, act: &dyn Fn(&Rig) -> Option<bool>| {
        let before = roll_state(rig, photos);
        log.borrow_mut().clear();
        let _ = revealed();
        rig.app.set_menu_key_used(false);
        let answer = act(rig);
        flush();
        let calls = std::mem::take(&mut *log.borrow_mut());
        let after = roll_state(rig, photos);
        let new_said: Vec<String> = rig.said.borrow().iter().skip(said).cloned().collect();
        said = rig.said.borrow().len();
        lines.borrow_mut().push(format!("{label}: {} | {} | said {:?} | revealed {:?} => [{}{}] key-used {} answer {}",
            if calls.is_empty() { "nothing".into() } else { calls.join(" ; ") },
            if after == before { "the roll unchanged".to_string() } else { after },
            new_said, files(revealed()), u8::from(rig.app.get_ctx_open()), u8::from(rig.app.get_sel_ctx_open()),
            rig.app.get_menu_key_used(), answer.map_or("-".to_string(), |a| a.to_string())));
    };
    for (name, open, review) in &cases {
        let review = *review;
        // The site again on a calm roll, with the Review panel's photos marked again (the panel lists the marked photos,
        // and a recorded row may have taken the mark off). False when the site cannot open the menu now (an earlier
        // row's action moved the roll under the case): the line says so and nothing is clicked.
        let reopen = |rig: &Rig| -> bool {
            rig.calm();
            if rig.bits(b3) & 8 == 0 { rig.mark(b3, "p"); }
            if rig.bits(b3) & 7 != 4 { rig.mark(b3, "4"); }
            if rig.bits(a4) & 16 == 0 { rig.mark(a4, "x"); }
            rig.calm();
            let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| open(rig))).is_ok();
            opened && (rig.app.get_ctx_open(), rig.app.get_sel_ctx_open()) == (!review, review) && crate::photo_menu::facts(&rig.app).roll.is_some()
        };
        assert!(reopen(&rig), "{name}: the site opened its menu over the Library");
        let all = rec::targets(&rig.app, review);
        for (flip_name, flip) in LIB_FLIPS {
            eprintln!("library recording: {name} | {flip_name}");
            for t in &all {
                if !reopen(&rig) {
                    lines.borrow_mut().push(format!("{name} | {flip_name} | click {}: the site did not open the menu", t.name()));
                    continue;
                }
                let back = flip(&rig);
                flush();
                // A row the rig's 800 px window clips is recorded as not on screen (the answer `false`).
                entry(&rig, format!("{name} | {flip_name} | click {}", t.name()), &|r: &Rig| {
                    (!rec::click_target(&r.app, review, t)).then_some(false)
                });
                back(&rig);
            }
            for id in rec::COMMAND_IDS.iter().filter(|_| !rec::header_only()) {
                for via_key in [false, true] {
                    if !reopen(&rig) {
                        lines.borrow_mut().push(format!("{name} | {flip_name} | menu-action({id:?}, {via_key}): the site did not open the menu"));
                        continue;
                    }
                    let back = flip(&rig);
                    flush();
                    entry(&rig, format!("{name} | {flip_name} | menu-action({id:?}, {via_key})"),
                        &|r: &Rig| Some(r.app.invoke_menu_action((*id).into(), via_key)));
                    back(&rig);
                }
            }
        }
    }
    let lines = lines.into_inner();
    assert!(lines.len() > if rec::header_only() { 50 } else { 3_000 }, "the table recorded {} lines", lines.len());
    // The open folder's writer and comparer, on this table's own two variables.
    rec::keep_or_compare_at(&lines, std::env::var_os("FALCON_MENU_RECORD_LIB"), std::env::var_os("FALCON_MENU_RECORD_LIB_REF"));
}

/// THE FACTS A ROW'S ACTION READS OVER THE LIBRARY ARE THE DOOR'S (the main session's answer to Q1, 23 November 2026):
/// in every state of the Library's table, once the real site opened the menu through the door, what
/// `photo_menu::perform` reads (`open_menu`: the door's state while that menu's own flag is open) is the door's own,
/// field for field.
///
/// FALSIFIER: in `open_menu`, the roll's `count` set to 0 on the facts it hands back (the counted states differ). (Its
/// first falsifier set the roll's `one_folder`, a fact that went with the counted Reveal's dimming on 7 December 2026.)
#[test]
fn a_rows_action_reads_the_facts_the_door_kept_in_every_state_over_the_library() {
    let rig = menus_rig();
    let (a1, a2, a4, b1, b3) = (rig.rank_of("a", 1), rig.rank_of("a", 2), rig.rank_of("a", 4), rig.rank_of("b", 1), rig.rank_of("b", 3));
    let x = rig.clear_of_panel(1);
    type Case<'a> = (&'a str, Box<dyn Fn(&Rig) + 'a>);
    let cases: Vec<Case> = vec![
        ("a roll tile, nothing chosen", Box::new(move |r: &Rig| r.roll_menu_on(a2))),
        ("a roll tile chosen alone", Box::new(move |r: &Rig| { r.click_with(a2, true, false); r.roll_menu_on(a2) })),
        ("a roll tile among three chosen in one folder", Box::new(move |r: &Rig| {
            for k in [a1, a2, a4] { r.click_with(k, true, false); }
            r.roll_menu_on(a2)
        })),
        ("a roll tile among three chosen in two folders", Box::new(move |r: &Rig| {
            for k in [a1, a2, b1] { r.click_with(k, true, false); }
            r.roll_menu_on(b1)
        })),
        ("a flagged and rated roll tile", Box::new(move |r: &Rig| {
            if r.bits(b3) & 8 == 0 { r.mark(b3, "p"); }
            if r.bits(b3) & 7 != 4 { r.mark(b3, "4"); }
            r.roll_menu_on(b3)
        })),
        ("a roll tile while a photo opens", Box::new(move |r: &Rig| { r.app.set_opening_photo(true); r.roll_menu_on(a2) })),
        ("the panel, one tile chosen", Box::new(move |r: &Rig| { r.click_with(x, true, false); r.panel_menu_on() })),
        ("the panel, three chosen", Box::new(move |r: &Rig| {
            let (y, z) = (r.clear_of_panel(x + 1), r.rank_of("b", 5));
            for k in [x, y, z] { r.click_with(k, true, false); }
            r.panel_menu_on()
        })),
    ];
    let mut faults = Vec::new();
    for (name, open) in &cases {
        rig.calm();
        open(&rig);
        let kept = crate::photo_menu::opened(&rig.app).expect("the door kept the open menu");
        let read = crate::photo_menu::open_menu(&rig.app).expect("a menu is open");
        if kept.0 != read.0 {
            faults.push(format!("{name}: the door's source {:?}, the action reads {:?}", kept.0, read.0));
        }
        for d in rec::differences(&format!("{:#?}", kept.1), &format!("{:#?}", read.1)) {
            faults.push(format!("{name}: {d}"));
        }
    }
    assert!(faults.is_empty(), "{} difference(s):
{}", faults.len(), faults.join("
"));
}
