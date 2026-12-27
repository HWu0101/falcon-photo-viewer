//! THE RULES OF THE RUST SOURCES: the few facts about the code that no behaviour test can hold, each a named test.
//!
//! What belongs here: "only one place writes this value", "no module but X calls this", "this handler waits before
//! it acts", "this is asked for the folder on screen". What does not: a quoted statement, a count of how often a
//! line is written, a cut of a file by a handler's text. Those pin spelling; they were removed in the clean-up's
//! step 1.0 (22 November 2026, the owner: "2 is approved too") and none is added again.
//!
//! HOW TO ADD A RULE, SO THAT MOVING CODE TO ANOTHER FILE NEVER BREAKS IT
//! 1. Search the crate, never one file by name. Start from `app_code()` (the app's own code, tests left out) or
//!    `rust_sources()` (everything). Never `include_str!("main.rs")`, never `module(.., "src/x.rs")` unless the rule
//!    is about that module as a whole ("this module never deletes"), and then its comment says so.
//! 2. Anchor on what the code IS, never on where it stands or how its neighbours are spelled:
//!    - a callback's handler: `handler(&app, "copy_picks")` (the closure, or the function the closure calls);
//!    - a function's or a struct's block: `block(&app, "fn fold_move(")`; the file that declares a thing: `file_declaring`;
//!    - every call of a function with its arguments: `calls(&app, "move_arm", Call::Method)`;
//!    - the statements at the top of a handler: `top_statements`; the code lines with a name: `rows_with`, `uses_in`;
//!    - a closure's or a function's body by its name: `named_block` (a stored closure's accessor and a delegate to a
//!      function of the same name are passed over);
//!    - the order of two statements in the frame: `runs_before(&app, a, b)` on two rows, never "after it in the same
//!      file": either may stand in a step a feature's file runs for the frame (`<feature>::Step::<Name>`, or a
//!      function called by the feature's path), and the order is read where the frame asks for each.
//! 3. State the rule in the test's comment in plain words (RULE), why no behaviour test holds it, and the FALSIFIER:
//!    the one edit to product code that turns it red. Run that edit once, see the red, and name the run.
//! 4. If the thing can be RUN cheaply (the handler's wiring takes a small state a test can build), write the row
//!    that runs it instead; a rule about text is the second choice.
//! 5. A move that trips a rule restates the rule (rule 11 of `docs/development/window-features.md`); it never
//!    removes it, and a rule that lists callbacks keeps every callback it had.
//!
//! All the helpers that read source live in `test_source.rs`, once; this file holds rules only. The rules stand in
//! groups by what they guard: the data's single owners (the top of the file), the app's single places and doors
//! (`main_rs_group`, named for where its rules came from; the name is kept so the tests keep their names), the
//! roll's and the cache tiers' rules, and the folder's wait and the folder on screen (`folder_rules`).

use crate::test_source::{
    block, code_lines, declared_files, file_declaring, indent, is_test_file, module, name_at, names, product, product_lines, rust_sources, shader_sources,
    slint_sources, uses_in, uses_in_product, Src,
};

/// RULE: a consumer holds the `Rc<PerShotMeta>` and never a clone of one of its cells. The stores are `RefCell` and
/// `Cell` fields, and both are `Clone` by COPYING their content: `meta.exif_cache.clone()` compiles and gives a
/// second, private store that the writers never reach.
///
/// Why no behaviour test: the copy works until the first write after it, in whichever consumer made it; only "no
/// line anywhere clones a cell" covers the consumers that do not exist yet.
///
/// FALSIFIER: `let cache = meta.exif_cache.clone();` in any source file.
#[test]
fn no_consumer_copies_a_per_shot_metadata_cell() {
    let sources = rust_sources();
    let declaration = "pub(crate) struct PerShotMeta {";
    let own = &file_declaring(&sources, declaration).text;
    let decl_at = own.find(declaration).expect("the struct declaration");
    let decl = &own[decl_at..decl_at + own[decl_at..].find("\n}").expect("the struct's end")];
    let cells: Vec<&str> = decl
        .lines()
        .filter_map(|l| l.trim().strip_prefix("pub(crate) "))
        .filter_map(|l| l.split_once(':'))
        .filter(|(_, ty)| ty.trim_start().starts_with("RefCell<") || ty.trim_start().starts_with("Cell<"))
        .map(|(name, _)| name.trim())
        .collect();
    assert!(cells.contains(&"exif_cache") && cells.len() >= 9, "the parse must find the stores: {cells:?}");
    let mut copies = Vec::new();
    for src in &sources {
        for (n, line) in src.text.lines().enumerate() {
            if !line.trim_start().starts_with("//") && cells.iter().any(|cell| line.contains(&format!(".{cell}.clone()"))) {
                copies.push(format!("{}:{}: {}", src.rel, n + 1, line.trim()));
            }
        }
    }
    assert!(copies.is_empty(), "clone the Rc<PerShotMeta> and borrow the field; cloning the field copies the store:\n{}", copies.join("\n"));
}

/// RULE: each cell has one holder. A feature's struct (any struct in a file that declares a feature's
/// `pub(crate) struct State {`) holds a cell another group owns only while that owner has not moved into a feature,
/// and then says so with a comment naming the owner ("borrowed from <group> until it moves"). Every such field is on
/// the list below, with why its owner has not moved; a feature reaches an owner that HAS moved through `Shared`, or
/// through the owner's state handed to it (`docs/development/window-features.md`, rule 2).
///
/// Why no behaviour test: a borrowed copy is a clone of the owner's `Rc`, so it behaves the same until someone
/// reads the borrower to find the owner; only the text says which field is a copy.
///
/// FALSIFIER: put back `// borrowed from opening until it moves` over a field of a feature's struct (for example
/// over `display_colour::State::icc_pick_key`).
#[test]
fn a_feature_holds_a_borrowed_cell_only_while_its_owner_has_not_moved() {
    // (file, field): the owner of all ten is the file group (the queue, the file history, the result slot and the
    // undo stack), which still stands in `main()`; `transfers` takes them from it, and `photo_marks` takes the undo
    // stack from `transfers` until that whole group moves.
    const ALLOWED: &[(&str, &str)] = &[
        ("photo_marks.rs", "undo_stack"),
        ("transfers.rs", "result"),
        ("transfers.rs", "busy"),
        ("transfers.rs", "cancel"),
        ("transfers.rs", "progress"),
        ("transfers.rs", "queue"),
        ("transfers.rs", "file_history"),
        ("transfers.rs", "undo_stack"),
        ("transfers.rs", "rim_targets"),
        ("transfers.rs", "reload_req"),
    ];
    let app = crate::test_source::app_code();
    let features: Vec<&Src> = app.iter().filter(|s| s.text.contains("pub(crate) struct State {")).collect();
    assert!(features.len() >= 20, "the parse must find the feature files: {}", features.len());
    let mut borrowed = Vec::new();
    for src in &features {
        let file = src.rel.rsplit('/').next().unwrap_or(&src.rel);
        let mut at = 0;
        while let Some(n) = src.text[at..].find("struct ") {
            let start = at + n;
            at = start + "struct ".len();
            let line_start = src.text[..start].rfind('\n').map_or(0, |i| i + 1);
            let lead = src.text[line_start..start].trim();
            if !(lead.is_empty() || lead == "pub(crate)" || lead == "pub") {
                continue; // `struct` inside a comment or a string, not a declaration
            }
            let head_end = src.text[start..].find(['{', ';']).map_or(src.text.len(), |e| start + e);
            if !src.text[head_end..].starts_with('{') {
                continue;
            }
            let body = crate::test_source::block_from(&src.text, start);
            // A comment covers the fields under it until the next comment.
            let mut comment = String::new();
            let mut last_was_comment = false;
            for line in body.lines().skip(1) {
                let t = line.trim();
                if let Some(c) = t.strip_prefix("//") {
                    if !last_was_comment {
                        comment.clear();
                    }
                    comment.push_str(c);
                    last_was_comment = true;
                    continue;
                }
                last_was_comment = false;
                let (code, trailing) = t.split_once("//").unwrap_or((t, ""));
                let field = code.trim_start_matches("pub(crate) ").trim_start_matches("pub ");
                let Some((name, _)) = field.split_once(':') else { continue };
                if name.contains(' ') || name.is_empty() {
                    continue;
                }
                if (comment.contains("borrowed") || trailing.contains("borrowed")) && !ALLOWED.contains(&(file, name)) {
                    borrowed.push(format!("{file}: {name}"));
                }
            }
        }
    }
    assert!(borrowed.is_empty(), "fields marked borrowed that are not on the list (reach the owner instead): {borrowed:?}");
}

/// RULE: `main()` makes no `generation` cell and names no `position_op`. Folder opening makes the live list's
/// generation (`folder_opening::FolderMemory`, its one writer) and `main()` holds one alias of it, for the worker
/// contexts it builds before folder opening's `State` exists (and captures of that alias inside its closures);
/// `transfers` makes `position_op` and its users go through `hold_position` and `holding_position`.
///
/// Why no behaviour test: a second cell made in `main()` would run exactly like the owner's until a landing bumped
/// only one of them; the moment it matters is a race no test drives.
///
/// FALSIFIER: `let generation = Arc::new(AtomicU64::new(0));` back in `main()`.
#[test]
fn main_makes_no_generation_or_position_op_cell() {
    let app = crate::test_source::app_code();
    let body = block(&app, "fn main() -> Result<(), Box<dyn Error>> {");
    let lets: Vec<&str> = code_lines(body).map(str::trim).filter(|l| l.starts_with("let generation ")).collect();
    let alias = lets.iter().filter(|l| l.contains("folder_memory.generation().clone()")).count();
    let other: Vec<&&str> = lets.iter()
        .filter(|l| !l.contains("folder_memory.generation().clone()") && !l.starts_with("let generation = generation.clone();"))
        .collect();
    assert_eq!(alias, 1, "main() holds one alias of folder opening's generation: {lets:?}");
    assert!(other.is_empty(), "main() makes no generation cell of its own: {other:?}");
    let named: Vec<&str> = code_lines(body).filter(|l| l.contains("position_op")).collect();
    assert!(named.is_empty(), "main() names no position_op (transfers makes it): {named:?}");
}

/// RULE (the owner's hard rule, said twice: the only thing Falcon ever deletes by itself is its own `falcon.cache`):
/// the date cache's modules and the thumbnails' placement module call NO file-removing, renaming, truncating or
/// creating function. They ask the guarded operations in `support`, which check that the file is Falcon's own.
///
/// Why no behaviour test: the behaviour rows (`date_cache_write_tests`) prove the guarded door deletes only Falcon's
/// file; they cannot prove that no second door exists. The modules are found by their name pattern (`date_cache_*`),
/// so a new one is covered the day it is added; the rule is about these modules as wholes, so it reads whole files,
/// comments included (no line of them needs an exception today).
///
/// FALSIFIER: `std::fs::remove_file(&path)` in any `date_cache_*.rs`.
#[test]
fn the_date_cache_modules_use_only_the_guarded_file_operations() {
    let sources = rust_sources();
    let modules: Vec<&Src> = sources
        .iter()
        .filter(|s| {
            let name = s.rel.rsplit('/').next().unwrap_or_default();
            (name.starts_with("date_cache_") && !is_test_file(&s.rel)) || s.rel == "src/roll_thumbs/placement.rs"
        })
        .collect();
    assert!(modules.len() >= 2 && modules.iter().any(|s| s.rel.ends_with("placement.rs")), "the modules are found: {:?}", modules.iter().map(|s| &s.rel).collect::<Vec<_>>());
    let forbidden = ["remove_file", "remove_dir", "rename", "set_len", "truncate", "File::create", "OpenOptions", "fs::write", "remove_own_date_cache"];
    for src in modules {
        for (line, text) in src.text.lines().enumerate() {
            for word in forbidden {
                assert!(!text.contains(word), "{}:{} contains {word}; use the existing guarded support operations", src.rel, line + 1);
            }
        }
    }
}

/// RULE: the head service (the reader of the photos' first bytes) never touches today's date memo: its product code
/// names none of `TAKEN_CACHE`, `read_dates_inline`, `TakenPass`. The memo lives in `support`.
///
/// Why no behaviour test: a service that also read the memo would give the same answers; the rule is the absence of
/// the dependency. The service's file is found by its declaration.
///
/// FALSIFIER: name `TakenPass` in the service's code.
#[test]
fn the_head_service_never_names_the_date_memo() {
    let sources = rust_sources();
    let code = product(file_declaring(&sources, "pub(crate) struct HeadService {"));
    for memo in ["TAKEN_CACHE", "read_dates_inline", "TakenPass"] {
        assert!(!code.contains(memo), "the head service touches {memo}");
    }
}

/// RULE: the Review file's pure reader (`review_peek.rs`) depends on none of the write, save, convert, notice or
/// waiting mechanisms: it reads and answers.
///
/// Why no behaviour test: the reader's effects on files are tested by behaviour beside it (`review_peek/tests.rs`);
/// a dependency on global state (the save records, the notice slot) has no effect a test can see until two readers
/// race. The rule is about that module as a whole, so it names the module.
///
/// FALSIFIER: route the reader through `convert_with(` or record into `REVIEW_SAVES`.
#[test]
fn the_review_reader_has_no_write_or_global_state_dependencies() {
    let sources = rust_sources();
    let reader = &module(&sources, "src/review_peek.rs").text;
    for forbidden in [
        "REVIEW_SAVES", "REVIEW_LATEST", "REVIEW_UNRESOLVED", "REVIEW_VISIT", "log_event(", "warn_slot", "convert_with(", "review_data_state(",
        "sleep(", "fs::write(", "fs::rename(", "fs::remove", ".create(", ".truncate(",
    ] {
        assert!(!reader.contains(forbidden), "side-effect dependency in the pure reader: {forbidden}");
    }
}

/// RULE: the date cache's writer deletes nothing itself: `date_cache_write.rs` names neither `remove_file` nor
/// `remove_own_date_cache`, and hands removals to the existing queue (`send_date_cache_removals`).
///
/// Why no behaviour test: see `the_date_cache_modules_use_only_the_guarded_file_operations`; this is the same rule
/// for the one module that also has to REQUEST removals, so it says which door it may use.
///
/// FALSIFIER: remove the merged source with `std::fs::remove_file` in the writer.
#[test]
fn the_date_cache_writer_removes_only_through_the_removal_queue() {
    let sources = rust_sources();
    let writer = &module(&sources, "src/date_cache_write.rs").text;
    assert!(!writer.contains("remove_file") && !writer.contains("remove_own_date_cache"), "the writer deletes by itself");
    assert!(code_lines(writer).any(|l| l.contains("send_date_cache_removals")), "the existing deletion queue only");
}

/// RULE (A9, 16 November 2026, the owner's "C"): the darker patch under a button on glass is ONE rule in the shaders:
/// one `fn backing(` in all of the graphics crate's shader files.
///
/// Why no behaviour test: a second copy of the curve would draw the same patch today (the frames stay equal) and
/// differ after the next tuning of one of them.
///
/// FALSIFIER: paste `fn backing(` into another `.wgsl` file.
#[test]
fn the_darker_patch_under_a_button_is_one_shader_rule() {
    let shaders = shader_sources();
    let found = uses_in(&shaders, "fn backing(");
    assert_eq!(found.iter().map(|(_, n)| n).sum::<usize>(), 1, "one rule in the shaders: {found:?}");
}

/// RULE (the clean-up's step 1.3 (d), 23 November 2026): a host of the real backdrop's glass reports its rectangle and its
/// look under the pointer through the glass registry (its `GlassSpot` into `GlassReg.reports`, `glass_registry.rs`), never
/// through a property of the window's root: no root property of `MainWindow` is named `glass-geo-*` or `glass-hov-*` but
/// the eight below, each with its reason.
///
/// Why no behaviour test: a root rectangle beside the registry works as well as a report while one reader reads it; the
/// fault is the second path (the old wiring had one a host, and every host's copy had to be kept equal by hand), which
/// nothing on screen shows.
///
/// FALSIFIER (run r1 of step 1.3 (d)): declare `out property <GlassRect> glass-geo-istub;` (the "i" stub's old rectangle)
/// at the window's root in main_window.slint: "beside the registry: [\"glass-geo-istub\"]".
#[test]
fn a_glass_host_reports_through_the_registry_not_a_root_property() {
    // The big panels' list fades and their top edges (A7 P2 C; B4; the Folders panel's tree, stage 6): not glass hosts
    // but the rectangles of the fade texture their rows are written to (`Backdrop::set_fades`, no marker, no slot),
    // pushed by each fade's image.
    const ALLOWED: [&str; 8] = [
        "glass-geo-setfade",
        "glass-geo-selfade",
        "glass-geo-evfade",
        "glass-geo-settopfade",
        "glass-geo-seltopfade",
        "glass-geo-evtopfade",
        "glass-geo-fpfade",
        "glass-geo-fptopfade",
    ];
    let ui = slint_sources();
    let window = block(&ui, "export component MainWindow inherits Window");
    // The root's own declarations stand at the indent of the window's first line of code (its children's bodies deeper).
    let lines: Vec<&str> = code_lines(window).skip(1).filter(|l| !l.trim().is_empty()).collect();
    let root = indent(lines.first().expect("the window's body"));
    let names: Vec<&str> = lines
        .iter()
        .filter(|l| indent(l) == root)
        .filter_map(|l| l.split_once("property <").map(|(_, rest)| rest))
        .filter_map(|rest| rest.split_once('>').map(|(_, name)| name.trim_start()))
        .map(|name| name.split(|c: char| c == ':' || c == ';' || c.is_whitespace()).next().unwrap_or(""))
        .filter(|name| name.starts_with("glass-geo-") || name.starts_with("glass-hov-"))
        .collect();
    let extra: Vec<&&str> = names.iter().filter(|n| !ALLOWED.contains(n)).collect();
    assert!(extra.is_empty(), "root glass rectangles or hover amounts beside the registry: {extra:?}");
    assert_eq!(names.len(), ALLOWED.len(), "the list fades' eight are found (the rule reads the root): {names:?}");
}

/// RULE (the clean-up's step 1.3 (d)): the scene of the real backdrop's glass (`glass_trial::d_scene`) is the glass
/// registry's walk: it names no `Surface` that has a row of the table (a host's surface comes from its row alone).
///
/// Why no behaviour test: a block of its own for a surface beside the table's walk gives the same scene while the two
/// agree (the recorded scenes stay green); it is the second path the registry replaced, found only when one changes.
///
/// FALSIFIER (run r1 of step 1.3 (d)): in `d_scene`, a check of its own on the Review panel (`debug_assert!(v.iter()
/// .filter(|s| s.surf == Surface::Review).count() <= 1)`): "d_scene names ... [\"Surface::Review\"]".
#[test]
fn the_scene_names_no_surface_the_registry_has() {
    let rust = rust_sources();
    let scene = block(&rust, "fn d_scene(");
    let code: String = code_lines(scene).collect::<Vec<_>>().join(" ");
    let named: Vec<String> = crate::glass_registry::TABLE
        .iter()
        .flat_map(|row| row.surface.surfaces())
        .map(|s| format!("Surface::{}", format!("{s:?}").split('(').next().unwrap_or("")))
        .filter(|name| names(&code, name))
        .collect();
    assert!(named.is_empty(), "d_scene names surfaces of the registry's rows: {named:?}");
}

// ── THE main.rs GROUP (the clean-up's step 1.0, part C, 23 November 2026): the rules that stood in tests reading
// `main.rs` and the files beside it as text. Each counts or forbids something in the APP's code wherever it stands
// (`main.rs`, `tick.rs` or the feature files the clean-up moves code into), so a move keeps it green.
mod main_rs_group {
    use crate::test_source::{app_code, block, calls, count_in as count, file_declaring, handler, named_block, places, slint_sources, uses_in, Call, Site, Src};
    use std::collections::BTreeSet;

    /// The censuses below see only the app: a test module's quotes and a rig's own calls are not counted, and every
    /// module the crate's root (`main.rs`, which Cargo fixes) declares for the product is in it, whatever the modules
    /// are called after the clean-up's moves.
    ///
    /// FALSIFIER (run `cl10f-red5`): a product module whose file is named as a test file (`mod test_probe;` in
    /// `main.rs`, with `src/test_probe.rs`): "src/test_probe.rs is the app's".
    #[test]
    fn the_app_code_leaves_out_the_tests_and_what_only_they_include() {
        let app = app_code();
        let root = app.iter().find(|s| s.rel == "src/main.rs").expect("the crate's root is the app's");
        let all: Vec<String> = crate::test_source::rust_sources().into_iter().map(|s| s.rel).collect();
        let declared: Vec<String> = crate::test_source::declared_files(&root.rel, &root.text).into_iter().filter(|f| all.contains(f)).collect();
        assert!(declared.len() >= 10, "the root's modules are found: {declared:?}");
        for module in &declared {
            assert!(app.iter().any(|s| &s.rel == module), "{module} is the app's");
        }
        for left_out in ["src/roll_kept_latency.rs", "src/library_saving/tests/rotation_handover.rs", "src/source_rules_tests.rs"] {
            assert!(!app.iter().any(|s| s.rel == left_out), "{left_out} is test code");
        }
        assert!(uses_in(&app, "#[test]").is_empty(), "no test module is left in the app's code: {:?}", uses_in(&app, "#[test]"));
    }

    /// RULE: the background release is evaluated ONCE per tick: one controller (`Background::new(`), one observation
    /// of the person's use (`background_memory::observe(`) and one final target (`final_cache_target(`) in the app.
    ///
    /// Why no behaviour test: the tick's body is not driven headlessly; a second evaluation agrees with the first on
    /// every test input and differs only when the two read the clock or the card a moment apart.
    ///
    /// FALSIFIER: a second `background_memory::observe(` anywhere in the app's code.
    #[test]
    fn the_background_release_is_evaluated_once() {
        let app = app_code();
        assert_eq!(count(&app, "Background::new("), 1, "one background controller");
        for name in ["observe", "final_cache_target"] {
            let found = calls(&app, name, Call::Function);
            assert_eq!(found.len(), 1, "one `{name}(` a tick: {:?}", places(&found));
        }
    }

    /// RULE: work prepared ahead goes through the ONE priority registry: the requested set is published in one place
    /// (`PREP.publish(`), the registry is configured once (`PREP.configure(`), each preparing worker takes its place
    /// (`PREP.worker(`: the preview worker, the thumbnail worker and the full-resolution worker), and thread
    /// priorities are set only by the registry's own file and the two existing watchers' LOWEST calls.
    ///
    /// Why no behaviour test: a second publisher or a worker outside the registry runs the same jobs at the wrong
    /// priority; nothing a test can observe changes until the machine is busy.
    ///
    /// FALSIFIER: `SetThreadPriority(` in another file, or a fourth `PREP.worker(`.
    #[test]
    fn work_prepared_ahead_goes_through_one_priority_registry() {
        let app = app_code();
        assert_eq!(count(&app, "PREP.publish("), 1, "one publish of the requested set");
        assert_eq!(count(&app, "PREP.configure("), 1, "configured once");
        assert_eq!(count(&app, "PREP.worker("), 3, "the preview, thumbnail and full-resolution workers take their places");
        let registry = file_declaring(&app, "static PREP: Registry").rel.clone();
        let setters = uses_in(&app, "SetThreadPriority(");
        let own: usize = setters.iter().filter(|(f, _)| *f == registry).map(|(_, n)| n).sum();
        let others: usize = setters.iter().filter(|(f, _)| *f != registry).map(|(_, n)| n).sum();
        assert_eq!((own, others), (2, 2), "the registry's two, and the two watchers' LOWEST calls: {setters:?}");
    }

    /// RULE (WINPRIO, 4 December 2026): the window's own thread runs above normal priority after start, and the upload
    /// thread too, so on a machine whose cores are all decoding a key press, the next frame and the photo's last step
    /// to the screen go first. Run: the one raise (`raise_current_thread_for_screen`) really leaves the calling thread
    /// above normal on Windows (and touches nothing elsewhere). Read: it is called exactly twice in the app, once by
    /// `main()` (the thread that then runs the window's loop) and once at the start of the upload thread
    /// (`spawn_upload_thread`).
    ///
    /// Why the second half is read, not run: the window's thread is `main()`'s, which no test drives, and the upload
    /// thread's handle is never given out.
    ///
    /// FALSIFIER: today's code, where both threads stay at normal: an empty `raise_current_thread_for_screen` (red
    /// on Windows: normal, not above normal), or either call taken out.
    #[test]
    fn the_window_s_thread_and_the_upload_thread_go_ahead_of_the_workers() {
        #[cfg(windows)]
        {
            use windows::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
            let level = std::thread::spawn(|| {
                crate::prep_priority::raise_current_thread_for_screen("test");
                // SAFETY: a plain query of the calling thread.
                unsafe { GetThreadPriority(GetCurrentThread()) }
            })
            .join()
            .unwrap();
            assert_eq!(level, THREAD_PRIORITY_ABOVE_NORMAL.0, "the screen's threads run above normal (normal is 0)");
        }
        // Elsewhere the raise does nothing and must not fail.
        #[cfg(not(windows))]
        std::thread::spawn(|| crate::prep_priority::raise_current_thread_for_screen("test")).join().unwrap();
        let app = app_code();
        let raise = "raise_current_thread_for_screen(";
        let found = calls(&app, "raise_current_thread_for_screen", Call::Function);
        assert_eq!(found.len(), 2, "the window's thread and the upload thread, each once: {:?}", places(&found));
        assert!(block(&app, "fn main() -> Result<(), Box<dyn Error>> {").contains(raise), "the window's thread is main()'s");
        assert!(block(&app, "fn spawn_upload_thread(").contains(raise), "the upload thread raises itself as it starts");
    }

    /// THE RAISE SAYS ONE LINE (the owner, message 827, 5 December 2026): after each screen thread's raise at start, one
    /// diagnostic line with the thread, whether the raise took and the priority applied (Windows; the log writes it only
    /// while Diagnostic logging is on). Elsewhere there is no raise and no line.
    ///
    /// FALSIFIER (run `libfix-red`, 5 December 2026, red): no line after the raise (250c6a9f: none at all): left `[]`.
    #[test]
    fn the_screen_threads_raise_says_one_line() {
        let lines = std::thread::spawn(|| {
            crate::prep_priority::raise_current_thread_for_screen("window");
            crate::prep_priority::RAISE_LINES.with(|l| l.borrow().clone())
        })
        .join()
        .unwrap();
        if cfg!(windows) {
            assert_eq!(lines, ["screen priority: the window thread raised; its priority is now 1 (above normal)"]);
        } else {
            assert!(lines.is_empty(), "no raise and no line: {lines:?}");
        }
        assert_eq!(crate::prep_priority::raise_line("upload", Err("Access is denied.".into()), 0),
            "screen priority: the upload thread's raise failed (Access is denied.); its priority is 0 (normal)");
    }

    /// RULE (1.0.16): the save sequence exists ONCE: one shutdown tail (`graceful_shutdown(`), one export flush inside
    /// it (`stop_and_flush_completed(`; the export run's panic guard has the only other), one registration with the system's quit hook (`register_save_sequence(`), one
    /// Mac title-bar restore (`mac_experiment::shutdown`).
    ///
    /// Why no behaviour test: the system quit and the after-loop exit happen only in the running app; a second copy of
    /// the tail passes every test of the steps and drifts from the first on the next change.
    ///
    /// FALSIFIER: paste a second `support::graceful_shutdown(` call after the loop.
    #[test]
    fn the_save_sequence_is_built_once() {
        let app = app_code();
        for name in ["graceful_shutdown", "register_save_sequence"] {
            let found = calls(&app, name, Call::Function);
            assert_eq!(found.len(), 1, "one `{name}(`: {:?}", places(&found));
        }
        // The export flush: the sequence's one call, and the export run's panic guard's.
        let flushes = calls(&app, "stop_and_flush_completed", Call::Method);
        assert_eq!(flushes.len(), 2, "the sequence's export flush and the panic guard's: {:?}", places(&flushes));
        assert!(block(&app, "impl Drop for RunGuard {").contains("stop_and_flush_completed("), "the second is the panic guard's");
        assert_eq!(count(&app, "mac_experiment::shutdown"), 1, "one Mac title-bar restore");
    }

    /// RULE (1.0.15): every settings save persists the GPU-decoding CHOICE, never the runtime flag that is off on a
    /// launch without the accelerator: each `build_settings(` call (the boot seed, the periodic save, the quit) passes
    /// the choice, and the periodic save (`step_persistence(`) is handed the choice.
    ///
    /// Why no behaviour test: the flag and the choice agree on every machine with the accelerator; they differ only on
    /// a launch without it, which no test machine makes.
    ///
    /// FALSIFIER: pass `use_nvjpeg.load(…)` to any `build_settings` call.
    #[test]
    fn every_settings_save_persists_the_gpu_choice_not_the_runtime_flag() {
        let app = app_code();
        let saves = calls(&app, "build_settings", Call::Function);
        assert_eq!(saves.len(), 3, "the boot seed, the periodic save and the quit: {:?}", places(&saves));
        for save in &saves {
            let flag = save.args.split(',').nth(1).unwrap_or_default();
            assert!(flag.contains("nvjpeg_choice") && !flag.contains("use_nvjpeg"), "{}: a settings save passes `{}`", save.at, flag.trim());
        }
        let periodic = calls(&app, "step_persistence", Call::Function);
        assert!(!periodic.is_empty() && periodic.iter().all(|s| s.args.contains("nvjpeg_choice")), "the periodic save is handed the choice: {:?}", places(&periodic));
    }

    /// RULE (W11): there is exactly ONE selection set and it cannot be forked. It is built in ONE place in the app:
    /// named itself (`SelectSet::default()`), or, since the one-folder Review selection has a module of its own, as the
    /// `select_set` field of the one window-owned state (`review_selection::State::default()`: the shared handle every
    /// consumer clones). `SelectSet` derives `Default` and nothing else, and so does the state that owns it, so no
    /// by-value copy of either compiles.
    ///
    /// Why no behaviour test: a second set gives a chip and a key gate that disagree only in the running app, when the
    /// two handles drift; every test that builds its own set sees one.
    ///
    /// FALSIFIER: a second `SelectSet::default()` or a second `review_selection::State::default()` in the app, or
    /// `#[derive(Default, Clone)]` on the set or on that state.
    #[test]
    fn there_is_exactly_one_selection_set_and_it_cannot_be_forked() {
        let app = app_code();
        let (named, owned) = (count(&app, "SelectSet::default()"), count(&app, "review_selection::State::default()"));
        assert_eq!(named + owned, 1, "one selection set in the app (named itself: {named}; as the Review selection's state: {owned})");
        let home = file_declaring(&app, "pub(crate) struct SelectSet {");
        let before = home.text.split("pub(crate) struct SelectSet {").next().unwrap_or_default();
        let derive = before.trim_end().lines().last().unwrap_or_default();
        assert_eq!(derive.trim(), "#[derive(Default)]", "{}: a clonable set can be forked by value", home.rel);
        // The state that owns the handle (where the set is one of its fields) cannot be copied by value either.
        for owner in app.iter().filter(|s| s.text.contains("pub select_set: Rc<RefCell<")) {
            let before = owner.text.split("pub(crate) struct State {").next().unwrap_or_default();
            let derive = before.trim_end().lines().last().unwrap_or_default();
            assert_eq!(derive.trim(), "#[derive(Default)]", "{}: a clonable state forks the set it owns", owner.rel);
        }
    }

    /// RULE (R4): both worker staleness sites ask the ONE predicate: `fast_job_stale(` is called twice (before the
    /// decode, and in the HEIC lane's supersession watch), and the file those calls stand in never names the radius
    /// (`DROP_DIST`) itself: only the predicate and its pinned-list half compare it.
    ///
    /// Why no behaviour test: the watch runs only inside a live hardware HEIC tile grid; a re-inlined comparison there
    /// passes every headless row (`the_fast_worker_decodes_a_far_job_when_it_is_the_hover_ask` drives the other site).
    ///
    /// FALSIFIER: `(idx as i64 - cur as i64).abs() > support::DROP_DIST` in place of either call.
    #[test]
    fn both_worker_staleness_sites_ask_the_one_predicate() {
        let app = app_code();
        let sites = calls(&app, "fast_job_stale", Call::Function);
        assert_eq!(sites.len(), 2, "the pre-decode test and the supersession watch: {:?}", places(&sites));
        let callers: BTreeSet<&str> = sites.iter().map(|s| s.at.split_once(':').map_or(s.at.as_str(), |(f, _)| f)).collect();
        let named: Vec<String> = uses_in(&app, "DROP_DIST").into_iter().map(|(f, _)| f).filter(|f| callers.contains(f.as_str())).collect();
        assert!(named.is_empty(), "a worker's file asks the predicate and never names the radius itself: {named:?}");
    }

    /// RULE (round X1 / F5): the panel-scroll detector runs the memo's lifecycle: both panels call
    /// `panel_scroll_memo_step(`, nothing outside the file that declares the truth table (`panel_scroll_stamped(`)
    /// calls it directly, and no memo is taken unconditionally (`_vp_prog.take()`).
    ///
    /// Why no behaviour test: the step is pure and tested (`the_recenter_memo_waits_for_its_mirror`); that the tick asks
    /// it, instead of a lifecycle written inline, is not visible from a pure row.
    ///
    /// FALSIFIER: `sel_vp_prog.take()` beside the detector.
    #[test]
    fn the_panel_scroll_detector_asks_the_memo_step() {
        let app = app_code();
        let steps = calls(&app, "panel_scroll_memo_step", Call::Function);
        assert_eq!(steps.len(), 2, "the Review panel and the folder dock: {:?}", places(&steps));
        let home = format!("{}:", file_declaring(&app, "fn panel_scroll_stamped(").rel);
        let direct: Vec<Site> = calls(&app, "panel_scroll_stamped", Call::Function).into_iter().filter(|s| !s.at.starts_with(&home)).collect();
        assert!(direct.is_empty(), "only through the lifecycle step: {:?}", places(&direct));
        assert_eq!(count(&app, "_vp_prog.take()"), 0, "the arrival consumes a memo, nothing else");
    }

    /// RULE: no mover of the photo steps by itself: the arrow tap (`on_navigate`), the held arrow, the wheel, A/B
    /// Compare's wheel and its arrows each ask `review_pin::next_photo` and none spells "the place plus or minus one";
    /// the first four say what their step did (`note_step`); Home and End are answered by `end_photo`; and the
    /// folder's own movers (the filmstrip's wheel, the grid's edge rows, Next unrated) never ask the pinned list.
    ///
    /// Why no behaviour test: a mover that counts by itself steps right on every list that is not pinned, which is
    /// every list a rig shows unless it pins one for that very mover.
    ///
    /// The callbacks' code is found by `handler`, so a feature's `wire` that hands a callback to a named function
    /// keeps the rule.
    ///
    /// FALSIFIER (run `cl10f-red2`): `*c = (*c as i64 + dir as i64).clamp(0, 9) as usize;` in the arrow tap in place of
    /// `*c = next.to;`: "on_navigate steps by itself".
    #[test]
    fn no_mover_steps_by_itself() {
        let app = app_code();
        let movers = [
            ("on_navigate", handler(&app, "navigate")),
            ("step_scrub_advance", block(&app, "fn step_scrub_advance(").to_string()),
            ("step_wheel_advance", block(&app, "fn step_wheel_advance(").to_string()),
            ("step_compare_browse_advance", block(&app, "fn step_compare_browse_advance(").to_string()),
            ("step_compare_retarget", block(&app, "fn step_compare_retarget(").to_string()),
        ];
        let by_itself = ["as i64 + dir", "as i64 + d)", "as i64 + d,", "as i64 - dir", "+ 1).min(", "saturating_sub(1)).max("];
        for (n, (mover, body)) in movers.iter().enumerate() {
            assert!(body.contains("next_photo("), "{mover} asks the one answer");
            for own in by_itself {
                assert!(!body.contains(own), "{mover} steps by itself: `{own}`");
            }
            assert!(n == 4 || body.contains("note_step("), "{mover} reports its step");
        }
        assert!(handler(&app, "pin_end").contains("end_photo("), "Home and End: Rust answers from the list");
        for stays in ["film_scroll", "grid_boundary_step", "next_unrated"] {
            assert!(!handler(&app, stays).contains("review_pin::"), "on_{stays} stays the folder's");
        }
    }

    /// RULE: the stars' and marks' cells are written only inside the review store's two doors: its fields are private,
    /// `ratings` and `marks` are borrowed mutably twice each (the install and the edit), the index once, and the cull
    /// Undo records (`push_undo(`, `push_undo_bulk(`) are made only by the store. The rule is about the store's own
    /// file, found by its declaration.
    ///
    /// Why no behaviour test: a third writer, or a callback that writes the store itself, works on every input a test
    /// gives; it skips the store's own bookkeeping (touched rows, Undo) only on the path it was written for.
    ///
    /// FALSIFIER: make a field `pub(crate)`, or call `push_undo(` from a callback.
    #[test]
    fn stars_and_marks_change_only_through_the_two_doors() {
        let app = app_code();
        let store = file_declaring(&app, "pub(crate) struct ReviewStore {");
        let fields = block(&app, "pub(crate) struct ReviewStore {");
        for field in ["ratings:", "marks:", "index:"] {
            let line = fields.lines().find(|l| l.trim_start().trim_start_matches("pub(crate) ").trim_start_matches("pub ").starts_with(field)).unwrap_or_else(|| panic!("the store's `{field}`"));
            assert!(!line.contains("pub"), "private: {}", line.trim());
        }
        for (cell, writers) in [("self.ratings.borrow_mut()", 2), ("self.marks.borrow_mut()", 2), ("self.index.borrow_mut()", 1)] {
            assert_eq!(store.text.matches(cell).count(), writers, "`{cell}`: the install, and the edit");
        }
        let own = format!("{}:", store.rel);
        for name in ["push_undo", "push_undo_bulk"] {
            let outside: Vec<Site> = calls(&app, name, Call::Function).into_iter().filter(|s| !s.at.starts_with(&own)).collect();
            assert!(outside.is_empty(), "`{name}(` outside the store: {:?}", places(&outside));
        }
    }

    /// RULE: the engine's events are taken in ONE place (`take_events(`, the tick's hand-over to `roll_events::tick`).
    ///
    /// Why no behaviour test: a second taker empties the queue before the first; each alone works.
    ///
    /// FALSIFIER: call `library_open::take_events()` a second time anywhere in the app.
    #[test]
    fn the_engine_s_events_are_taken_in_one_place() {
        let app = app_code();
        let takers = calls(&app, "take_events", Call::Function);
        assert_eq!(takers.len(), 1, "one taker: {:?}", places(&takers));
    }

    /// RULE: the Library's open switch (`roll_open::landed(`) is called in ONE place, at the landing the engine
    /// accepted.
    ///
    /// Why no behaviour test: the acceptance runs only inside the app's landing; a second call would switch the view
    /// for a landing the engine did not accept.
    ///
    /// FALSIFIER: call `roll_open::landed(` a second time.
    #[test]
    fn the_library_s_open_switch_is_called_in_one_place() {
        let app = app_code();
        assert_eq!(count(&app, "roll_open::landed("), 1, "one call of the switch");
    }

    /// RULE: the roll's `frame` is called in ONE place, and it is handed the rule's answer (`library_folder(`).
    ///
    /// Why no behaviour test: the tick's call is not driven headlessly; the rows drive `frame` with the answer they make
    /// themselves.
    ///
    /// FALSIFIER: hand `open` to `frame` as before 17 November 2026, or call it a second time.
    #[test]
    fn the_roll_s_frame_is_handed_the_rule_s_answer_in_one_place() {
        let app = app_code();
        let frames: Vec<Site> = calls(&app, "frame", Call::Method).into_iter().filter(|s| s.args.contains("library_folder(") || s.args.split(',').count() == 2).collect();
        assert_eq!(frames.len(), 1, "one call of the roll's frame: {:?}", places(&frames));
        assert!(frames[0].args.contains("library_folder("), "{}: the rule's answer goes to the frame", frames[0].at);
    }

    /// RULE (the clean-up's step 1.5, slices (a) and (b), 23 November 2026): the confirm dialog opens through ONE door,
    /// `confirm_dialog::ask`, which publishes the dialog's spec before it sets the kind, and the dialog draws only that
    /// spec. A kind other than 0 is written to `confirm-kind` (`set_confirm_kind(`) only in the file that declares the
    /// spec: in the app's code, in every test and in the picture lanes (`platform-tests/`), the door's own rows (the
    /// test files its feature mounts) the one exception. The spec's three properties (`set_confirm_words(`,
    /// `set_confirm_notices(`, `set_confirm_buttons(`) are written in that file alone, rows and lanes included. In the
    /// markup `confirm-kind` is assigned no kind: an open asks Rust through `confirm-ask(kind)` (and every close is
    /// Rust's too, the answers' among them, through `confirm-answer`).
    ///
    /// Why no behaviour test: an open that sets the kind itself shows a dialog with the last spec published, or an empty
    /// one; a row can prove the door publishes first (`confirm_dialog_tests`), not that no site, row or lane goes round
    /// it.
    ///
    /// FALSIFIER: put back `a.set_confirm_kind(3);` in `on_empty_rejected_ask` (the app), `app.set_confirm_kind(2)` in
    /// `dialog_stack_tests`' `open_one` (a row), `ui.set_confirm_kind(9)` in `stage_look_looks`' `cf-k9` (a lane), or
    /// `root.confirm-kind = 1;` at the Review panel's Copy (the markup).
    #[test]
    fn the_confirm_dialog_opens_only_through_its_door() {
        use crate::test_source::{declared_files, is_test_file, platform_test_sources, rust_sources};
        let app = app_code();
        let door_file = file_declaring(&app, "pub(crate) struct ConfirmSpec").rel.clone();
        let door = format!("{door_file}:");
        let writes = calls(&app, "set_confirm_kind", Call::Method);
        assert!(writes.iter().any(|s| s.at.starts_with(&door) && s.args.trim() != "0"), "premise: the door writes the kind");
        let around: Vec<&Site> = writes.iter().filter(|s| s.args.trim() != "0" && !s.at.starts_with(&door)).collect();
        assert!(around.is_empty(), "a confirm kind written outside the door (`confirm_dialog::ask`): {:?}", around.iter().map(|s| format!("{} ({})", s.at, s.args)).collect::<Vec<_>>());
        // The rows and the lanes. The door's own rows are the test files its feature mounts: the door's file and the file
        // that declares it (test items, so read in their whole text).
        let mut everything = rust_sources();
        let feature: Vec<&Src> = everything.iter().filter(|s| s.rel == door_file || declared_files(&s.rel, &s.text).contains(&door_file)).collect();
        let own_rows: Vec<String> =
            feature.iter().flat_map(|s| declared_files(&s.rel, &s.text)).filter(|f| is_test_file(f)).map(|f| format!("{f}:")).collect();
        assert!(own_rows.iter().any(|r| r.contains("_tests.rs")), "premise: the door's file mounts its rows: {own_rows:?}");
        let lanes = platform_test_sources();
        assert!(lanes.iter().any(|s| s.rel.ends_with("stage_look.rs")), "premise: the lanes are read");
        everything.extend(lanes);
        let own = |at: &str| at.starts_with(&door) || own_rows.iter().any(|r| at.starts_with(r.as_str()));
        let opened: Vec<String> =
            calls(&everything, "set_confirm_kind", Call::Method).into_iter().filter(|s| s.args.trim() != "0" && !own(&s.at)).map(|s| format!("{} ({})", s.at, s.args)).collect();
        assert!(opened.is_empty(), "a row or a lane opens the confirm dialog round its door (a row: `test_rig::ask_confirm`; a lane: its `ask_confirm`): {opened:?}");
        let mut spec_writes = Vec::new();
        for setter in ["set_confirm_words", "set_confirm_notices", "set_confirm_buttons"] {
            spec_writes.extend(calls(&everything, setter, Call::Method).into_iter().filter(|s| !s.at.starts_with(&door)).map(|s| format!("{setter}: {}", s.at)));
        }
        assert!(spec_writes.is_empty(), "the confirm dialog's spec written outside the door's file: {spec_writes:?}");
        // The markup: no open. (Every close is Rust's now, the dispatcher's among them; a close, `= 0`, would be allowed.)
        let (mut named, mut opens) = (0, Vec::new());
        for src in slint_sources() {
            for (n, line) in src.text.lines().enumerate() {
                let code = line.split_once("//").map_or(line, |(c, _)| c);
                for (at, _) in code.match_indices("confirm-kind") {
                    let before = code[..at].chars().next_back().unwrap_or(' ');
                    if before.is_alphanumeric() || before == '-' || before == '_' {
                        continue;
                    }
                    named += 1;
                    // An assignment: `=` that is neither `==` nor the `=>` of a change handler.
                    let rest = code[at + "confirm-kind".len()..].trim_start();
                    let Some(value) = rest.strip_prefix('=').filter(|v| !v.starts_with('=') && !v.starts_with('>')) else { continue };
                    if value.split(';').next().map(str::trim) != Some("0") {
                        opens.push(format!("{}:{}: {}", src.rel, n + 1, line.trim()));
                    }
                }
            }
        }
        assert!(named > 1, "premise: the parse finds the property in the markup (its declaration, `dim-cf`)");
        assert!(opens.is_empty(), "the markup opens the confirm dialog only through `confirm-ask(kind)`:
{}", opens.join("
"));
    }

    /// RULE (the clean-up's step 1.5 (b), 23 November 2026): the confirm dialog's markup draws the spec Rust publishes
    /// and nothing else of a kind; its answers go to Rust's one dispatcher. In the markup no expression compares
    /// `confirm-kind` with a number other than 0 (open or closed), but in the things that stay keyed on the kind, each
    /// named here with its reason:
    /// - the `changed confirm-kind` handler: the copy's (kind 1) open edge puts its "Include N rejected photos?" switch
    ///   back to the category's default, whatever opened it. The switch is one of the copy's own controls, which stay
    ///   markup with their state in the window's root, and the edge is the kind's own, in the pass that opens it.
    ///
    /// And the dialog's block (`cfhost`) holds no `@tr(` of a word the spec says (the words `spec` looks up, `tr` and
    /// `tr_counted`, wherever it stands).
    ///
    /// Why no behaviour test: a chain keyed on the kind draws what the spec says until a word or a kind changes in one
    /// place and not the other; the table of `confirm_dialog_tests` shows what is drawn, not that it has one source.
    ///
    /// FALSIFIER: put back `if root.confirm-kind == 2 : Text { ... }` in the block (a comparison with 2), or a Text with `text: @tr("falcon" => "Cancel");` in it (a word of the spec).
    #[test]
    fn the_confirm_dialog_draws_only_its_spec() {
        use crate::test_source::{block_from, name_at};
        // The spec's words: the string arguments of every `tr(` and `tr_counted(` in the constructors.
        let app = app_code();
        let constructors = block(&app, "pub(crate) fn spec(");
        let mut words = BTreeSet::new();
        for call in ["tr(", "tr_counted("] {
            for (at, _) in constructors.match_indices(call) {
                if constructors[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let mut rest = &constructors[at + call.len()..];
                while let Some(r) = rest.trim_start().strip_prefix('"') {
                    let end = r.find('"').expect("a closed string");
                    words.insert(r[..end].to_string());
                    rest = r[end + 1..].trim_start().strip_prefix(',').unwrap_or("");
                }
            }
        }
        assert!(words.contains("Cancel") && words.contains("rejects → move to ./Rejected"), "premise: the spec's words are read: {words:?}");
        const OPS: [&str; 6] = ["==", "!=", ">=", "<=", ">", "<"];
        let number = |s: &str| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>();
        let (mut zeros, mut allowed, mut keyed, mut block_seen, mut spoken) = (0, 0, Vec::new(), false, Vec::new());
        for src in slint_sources() {
            // The code without its comments, line for line, so a place keeps its line number.
            let code = src.text.lines().map(|l| l.split_once("//").map_or(l, |(c, _)| c)).collect::<Vec<_>>().join("\n");
            let handler = code.find("changed confirm-kind =>").map(|at| at..at + block_from(&code, at).len());
            for at in name_at(&code, "confirm-kind") {
                let after = code[at + "confirm-kind".len()..].trim_start();
                // The left side of the comparison is the property's path (`root.`), the number before the operator.
                let before = code[..at].trim_end_matches(|c: char| c.is_alphanumeric() || c == '.' || c == '-' || c == '_').trim_end();
                let n = if let Some(op) = OPS.iter().find(|op| after.starts_with(**op) && !after.starts_with("=>")) {
                    number(after[op.len()..].trim_start())
                } else if let Some(op) = OPS.iter().find(|op| before.ends_with(**op) && !before.ends_with("=>")) {
                    let left = before[..before.len() - op.len()].trim_end();
                    left[left.trim_end_matches(|c: char| c.is_ascii_digit()).len()..].to_string()
                } else {
                    continue;
                };
                if n.is_empty() {
                    continue; // not a comparison with a number (`property <int> confirm-kind`)
                }
                if n == "0" {
                    zeros += 1;
                } else if handler.as_ref().is_some_and(|h| h.contains(&at)) {
                    allowed += 1;
                } else {
                    let line = code[..at].matches('\n').count();
                    keyed.push(format!("{}:{}: {}", src.rel, line + 1, code.lines().nth(line).unwrap_or("").trim()));
                }
            }
            if let Some(at) = code.find("cfhost := ModalHost") {
                block_seen = true;
                let block = block_from(&code, at);
                for (i, _) in block.match_indices("@tr(") {
                    let arg = &block[i + "@tr(".len()..];
                    // `@tr("falcon" => "word" ...)`: the first string after the context's arrow.
                    let word = arg.split_once("=>").map_or(arg, |(_, r)| r).trim_start();
                    if let Some(w) = word.strip_prefix('"').and_then(|r| r.split_once('"')).map(|(w, _)| w) {
                        if words.contains(w) {
                            spoken.push(w.to_string());
                        }
                    }
                }
                assert!(block.contains("@tr("), "premise: the block's own words (the copy's controls) are read");
            }
        }
        assert!(zeros > 0, "premise: the parse finds a comparison with 0 (`dim-cf`)");
        assert_eq!(allowed, 1, "premise: the allow-list's one comparison is found (the `changed confirm-kind` handler)");
        assert!(keyed.is_empty(), "the markup keys on the confirm kind outside the allow-list (draw the spec, answer through `confirm-answer`):\n{}", keyed.join("\n"));
        assert!(block_seen, "premise: the confirm dialog's block is found");
        assert!(spoken.is_empty(), "the confirm dialog's block says a word of the spec itself: {spoken:?}");
    }

    /// RULE (the clean-up's step 1.5 (c), 23 November 2026): what the app's features tell the confirm dialog (the
    /// counts, words and warning lines only it shows) is plain state of its feature, `confirm_dialog::Told`, written
    /// through the feature's commands (`State::tell_*`), never a window property. In the markup no property is declared
    /// with the name of a field of `Told` (the one list of those facts, read here); and every property `Facts::read`
    /// reads from the window is one the markup reads too (`root.<name>`: a count a button or a chip shows), so no fact
    /// crosses the window only to come back.
    ///
    /// Why no behaviour test: a property put back beside a field compiles, and draws the same words while one feature
    /// writes both; it is a second home any code can write, and only reading the sources sees it.
    ///
    /// FALSIFIER: declare `in property <string> delete-body: "";` again in `main_window.slint` (a field of `Told`), or
    /// read `app.get_accel_migrated()` (a property no markup reads) in `Facts::read`.
    #[test]
    fn the_confirm_dialogs_told_facts_are_no_window_properties() {
        use crate::test_source::name_at;
        /// The name a markup line declares as a property (`in property <string> delete-body: "";`), if it declares one.
        fn declared(line: &str) -> Option<&str> {
            let (_, rest) = line.split_once("property")?;
            let (_, after) = rest.trim_start().strip_prefix('<')?.split_once('>')?;
            after.trim_start().split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).next().filter(|n| !n.is_empty())
        }
        let app = app_code();
        let fields: Vec<String> = block(&app, "pub(crate) struct Told {")
            .lines()
            .filter_map(|l| l.trim().strip_prefix("pub "))
            .filter_map(|l| l.split_once(':'))
            .map(|(name, _)| name.trim().replace('_', "-"))
            .collect();
        assert!(fields.len() >= 16 && fields.iter().any(|f| f == "delete-body"), "premise: the fields of `Told` are read: {fields:?}");
        let read = block(&app, "pub(crate) fn read(app: &MainWindow, state: &State)");
        let gets: Vec<String> =
            read.match_indices("app.get_").filter_map(|(at, _)| read[at + "app.get_".len()..].split('(').next()).map(|n| n.replace('_', "-")).collect();
        assert!(gets.iter().any(|g| g == "count-out-col1"), "premise: what `Facts::read` reads from the window is found: {gets:?}");
        // The markup's code without its comments.
        let markup: Vec<(String, String)> = slint_sources()
            .into_iter()
            .map(|s| {
                let code = s.text.lines().map(|l| l.split_once("//").map_or(l, |(c, _)| c)).collect::<Vec<_>>().join("
");
                (s.rel, code)
            })
            .collect();
        let declarations: Vec<String> = markup
            .iter()
            .flat_map(|(rel, code)| code.lines().filter(|l| declared(l).is_some_and(|n| fields.iter().any(|f| f == n))).map(move |l| format!("{rel}: {}", l.trim())))
            .collect();
        assert!(markup.iter().any(|(_, code)| code.lines().any(|l| declared(l) == Some("count-out-col1"))), "premise: the markup's declarations are read");
        assert!(declarations.is_empty(), "a fact the features tell the confirm dialog is declared as a window property again (it is `Told`'s, told through `State::tell_*`):
{}", declarations.join("
"));
        let detours: Vec<&String> =
            gets.iter().filter(|g| !markup.iter().any(|(_, code)| name_at(code, &format!("root.{g}")).next().is_some())).collect();
        assert!(detours.is_empty(), "`Facts::read` reads a window property no markup reads (a fact the dialog alone uses is `Told`'s): {detours:?}");
    }

    /// RULE (28 October, round 2b review P2): every test that reaches the graphics card or the hardware decoder runs in
    /// its own process, with the time limit: each row in these files starts with the guard (`crate::hw_child`), unless
    /// it is on its file's short list of pure rows (parsers, struct layouts, shader text, CPU-only code, a hook that
    /// decodes nothing, a manual report), which never enter a driver. The files are named: the rule is about them as
    /// wholes. Reading the sources is the same on every host, so this runs even for the Windows-only decoder files.
    ///
    /// Why no behaviour test: a row without the guard passes on a healthy driver and hangs the whole suite on a sick
    /// one; only reading the rows says which rows can.
    ///
    /// FALSIFIER: delete a row's guard (for example `rotation.rs`' or `hw_photo.rs`' `the_grid_has_no_seam`) and this
    /// reddens, naming the file and the row.
    #[test]
    fn every_hardware_row_runs_in_its_own_process() {
        const FILES: &[(&str, &[&str])] = &[
            ("falcon-gpu/src/heic.rs", &[
                "display_swaps_on_the_quarter_turns_and_only_those",
                "output_dims_are_finish_sources",
                "a_crop_outside_the_mosaic_is_refused",
                "the_finish_shader_keeps_its_shape",
            ]),
            ("falcon-gpu/tests/rotation.rs", &[]),
            ("falcon-gpu/tests/shader_compile.rs", &[]),
            ("falcon-gpu/tests/yuv_kernel_twin.rs", &["the_twin_shader_stays_integer_only"]),
            ("falcon-gpu/tests/develop.rs", &[]),
            ("falcon-gpu/tests/raw_highlights.rs", &[]),
            // 15 November 2026 (the drag-smoothness round, stages 4 and 5): the staged upload's five rows.
            ("falcon-gpu/tests/staged_upload.rs", &[]),
            ("falcon-hwdec/tests/hw_tile_decode.rs", &[]),
            ("falcon-hwdec/tests/hw_photo.rs", &[
                "a_main10_primary_is_refused_before_it_can_enter_an_8_bit_session",
                "the_bit_depth_gate_refuses_every_witness_that_is_not_eight",
            ]),
            ("falcon-hwdec/tests/heic_orientation.rs", &[]),
            ("falcon-decode/tests/heic.rs", &[
                "the_orientation_rule_only_drops_a_turn_the_decoder_already_made",
                "the_consumed_turns_rule_is_format_blind_and_platform_derived",
                "the_stop_acceptance_test_refuses_a_codec_that_cannot_really_shrink",
                "manual_rotation_composes_from_the_corrected_heic_base",
                "heic_stop_ladder_cost_report",
                "the_stop_ladder_only_takes_stops_that_cover_and_pay",
                "scaled_dims_matches_resize_to_long",
                "the_hardware_lane_serves_fast_and_native_and_never_the_thumb_tier",
            ]),
        ];
        // The guards' spellings: the shared one, from a unit test, and `hw_photo.rs`' serialised one (the
        // last spelling opens no row now). Split so this row's own text is never one of them.
        let guards = [
            ["if !hw_child::", "run_here(module_path!(), \""].concat(),
            ["if !crate::hw_child::", "run_here(module_path!(), \""].concat(),
            ["if !run_", "here(\""].concat(),
            ["if hw_child::", "in_child() {"].concat(),
        ];
        let mut guarded = 0;
        for (file, pure) in FILES {
            let src = std::fs::read_to_string(format!("{}/../crates/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap().replace('\r', "");
            let mut names = Vec::new();
            for chunk in src.split("#[test]").skip(1) {
                let after = &chunk[chunk.find("fn ").expect("a test fn") + 3..];
                let name = &after[..after.find('(').expect("its name")];
                let body = after[after.find('{').expect("its body") + 1..].trim_start();
                let is_guarded = guards.iter().any(|g| body.starts_with(g.as_str()));
                assert!(is_guarded || pure.contains(&name), "{file}: {name} reaches the driver without the time limit");
                guarded += usize::from(is_guarded);
                names.push(name.to_string());
            }
            for p in *pure {
                assert!(names.iter().any(|n| n == p), "{file}: the pure row {p} is still there");
            }
        }
        assert_eq!(guarded, 44, "36 hardware rows including the P3 shader readback, plus eight staged-upload rows");
    }

    /// RULE (L44): the saved mode is written only by the person's own actions: `set_saved_mode(` has its four callers
    /// (the boot seed, the boot apply, the Settings and guide row, the ask toast's pill), and none hands it the mode in
    /// effect. What the decision does is `battery_power_saver_never_overwrites_the_saved_mode` (`power_modes_tests.rs`).
    ///
    /// Why no behaviour test: the tick's body is not driven headlessly; a tick that saved the battery's Power saver
    /// passes every row of the decision.
    ///
    /// FALSIFIER: `support::set_saved_mode(i32::from(mode_eff.mode))` in the tick.
    #[test]
    fn the_saved_mode_is_written_only_by_the_person_s_actions() {
        let app = app_code();
        let writers = calls(&app, "set_saved_mode", Call::Function);
        assert_eq!(writers.len(), 4, "the boot seed, the boot apply, the Settings and guide row, the ask toast's pill: {:?}", places(&writers));
        for w in &writers {
            assert!(!w.args.contains("mode_eff"), "{}: the mode in effect is never saved", w.at);
        }
    }

    /// RULE (W5): every in-flight latch is set only if its send landed, and every decode worker catches its own panic:
    /// the request lanes include the GIF and ROI lanes (`ReqLane`), no bare send stands behind a latch, the ROI
    /// rollback clears its flag, and the GIF worker (`falcon-gif`) catches a panic and answers `GifLoad::Failed`.
    ///
    /// Why no behaviour test: both ends compile while disconnected, and the disconnection is invisible from any test
    /// that has a live worker; the workers are threads started inside `main`.
    ///
    /// FALSIFIER: `let _ = roi_req_tx.send(` back at either ROI site, or drop the GIF worker's `catch_unwind`.
    #[test]
    fn every_request_lane_rolls_back_and_every_decode_worker_catches() {
        let app = app_code();
        let lanes = block(&app, "enum ReqLane {");
        assert!(lanes.contains("Gif") && lanes.contains("Roi"), "the GIF and ROI lanes are enumerated");
        for bare in ["let _ = roi_req_tx.send(", "let _ = req_tx.send((c, gen_now"] {
            assert_eq!(count(&app, bare), 0, "a latch behind an unchecked send: `{bare}`");
        }
        assert!(count(&app, "roi_busy.store(false") > 0, "the ROI rollback clears the very flag its send set");
        let spawn = r#".name("falcon-gif".into())"#;
        let home = file_declaring(&app, spawn);
        let at = home.text.find(spawn).expect("found above");
        let body = &home.text[at..at + home.text[at..].find(r#".expect("spawn falcon-gif worker")"#).expect("its spawn tail")];
        assert!(body.contains("catch_unwind") && body.contains("GifLoad::Failed"), "the GIF worker catches its panic and answers");
    }

    /// RULE (F-E): the glyph-weight DEVELOPER levers are retired at every writer and reader: no markup file names the
    /// `GlyphDev` global or its identifiers, no Rust file of the app names the three settings keys, and the markup has
    /// ONE hairline component (`AaHairline`) and no `GridGlyph`.
    ///
    /// Why no behaviour test: a deleted field or global is not a value anything can query; only its absence in the text
    /// proves it gone.
    ///
    /// FALSIFIER: restore `dev_frame_w` in the settings, or `GlyphDev` in any markup file.
    #[test]
    fn the_glyph_weight_levers_are_retired_everywhere() {
        let ui = slint_sources();
        for token in [
            "GlyphDev", "dev-film-line-mode", "dev-grid-rule-mode", "dev-frame-w", "film-line-mode", "film-line-aa", "film-line-h",
            "grid-rule-mode", "grid-rule-w", "grid-rule-gap", "frame-bw", "linefill", "lineaa",
        ] {
            assert!(uses_in(&ui, token).is_empty(), "the retired identifier `{token}`: {:?}", uses_in(&ui, token));
        }
        let app = app_code();
        for key in ["dev_film_line_mode", "dev_grid_rule_mode", "dev_frame_w"] {
            assert_eq!(count(&app, key), 0, "the retired settings key `{key}`");
        }
        assert_eq!(uses_in(&ui, "export component AaHairline").iter().map(|(_, n)| n).sum::<usize>(), 1, "one hairline component");
        assert!(uses_in(&ui, "export component GridGlyph").is_empty(), "the grid glyph is retired");
    }

    /// RULE: the Power saver leaf has ONE publisher (`set_efficiency_leaf(`), and it publishes the quiet limit
    /// (`.quiet`). What the leaf follows is `the_leaf_mounts_while_power_saver_is_in_effect_whatever_the_reason`.
    ///
    /// Why no behaviour test: the tick's publish is not driven headlessly; a second publisher fights the first only in
    /// the running app.
    ///
    /// FALSIFIER: publish `mode_eff.forced()` instead.
    #[test]
    fn the_power_saver_leaf_has_one_publisher() {
        let app = app_code();
        let publishers = calls(&app, "set_efficiency_leaf", Call::Method);
        assert_eq!(publishers.len(), 1, "one publisher: {:?}", places(&publishers));
        assert!(publishers[0].args.contains(".quiet"), "{}: it publishes the quiet limit", publishers[0].at);
    }

    /// RULE (v0.8.184, W1): EVERY CULL-HISTORY SENTENCE GOES THROUGH THE ONE ROUTER. Behind an open events panel a toast
    /// is never seen, so what the cull history says (the Undo and Redo step, `show_or_say`'s held branch, the Recover's
    /// refusal of another folder) reaches the person through `say_edit_result`, never `show_transient_toast`, and the
    /// Undo and Redo dispatchers leave feedback to their shared step. (Moved here on 23 November 2026 from `support.rs`'s
    /// test of the same name, which cut `main.rs` and `transfers.rs` by text.) `show_or_say` is the closure the
    /// navigation feature builds and stores (`let show_or_say: Rc<dyn Fn(usize, &str)> = {` in `attach_show_or_say`);
    /// its accessor of the same name (`fn show_or_say(&self)`) only hands it out, and `named_block` passes over it.
    ///
    /// FALSIFIER (run `cl10e-red1`): add `show_transient_toast(&app, &tcu_rc, &toast_left_rc, i18n::tr("Folder changed —
    /// delete cancelled"), 10_000);` before the Recover's refusal (`say_edit_result`) in `on_recover_delete`: "the Recover
    /// raises a toast directly". (Run `cl10f-red1`, for the closure read across the feature boundary: in `navigation.rs`
    /// add `show_transient_toast(&a, &tcu, &tleft, "", 10_000);` before the held branch's `say_edit_result(`:
    /// "show_or_say raises a toast directly".)
    #[test]
    fn every_cull_history_sentence_goes_through_the_one_router() {
        let app = app_code();
        for callback in ["undo", "redo"] {
            assert!(!handler(&app, callback).contains("show_transient_toast("), "the {callback} dispatcher leaves feedback to the shared step");
        }
        for (what, body) in [("step_history", named_block(&app, "step_history")), ("show_or_say", named_block(&app, "show_or_say")),
            ("the Recover", handler(&app, "recover_delete"))] {
            assert!(!body.contains("show_transient_toast("), "{what} raises a toast directly: behind an open events panel it is never seen");
            assert!(body.contains("say_edit_result("), "{what} reaches the person through the one router");
        }
    }

    /// RULE R57 R13 (Codex's review 57): A BULK ACTION IS A GROUP WHATEVER ITS SIZE. The bulk handler (`bulk_apply`)
    /// marks through `photo_view_mark` as a group (its `group` argument is `true`), so Ctrl+Z of a bulk action on one
    /// photo says the counted sentence and moves nothing. The row
    /// `a_bulk_action_on_one_photo_is_undone_as_a_group_and_moves_nothing` runs `photo_view_mark` as a group; this holds
    /// the handler to it. (Moved here on 23 November 2026 from that row, which quoted `main.rs`'s line.)
    ///
    /// FALSIFIER (run `cl10e-red1`): in `bulk_apply` pass `false` for the group: "the bulk handler marks as a group".
    #[test]
    fn the_bulk_handler_marks_as_a_group_whatever_its_size() {
        let app = app_code();
        let bulk = Src { rel: "bulk_apply".into(), text: named_block(&app, "bulk_apply") };
        let marks = calls(std::slice::from_ref(&bulk), "photo_view_mark", Call::Function);
        assert!(!marks.is_empty(), "the bulk handler marks through `photo_view_mark`");
        for site in &marks {
            assert_eq!(site.args.split(',').nth(6).map(str::trim), Some("true"), "the bulk handler marks as a group: {}", site.args);
        }
    }

    /// KEPT AS A CRATE-WIDE CHECK (step 1.0's third case: it pins spelling, and nothing else holds what it matters for):
    /// THE RESUME ROWS' MODEL MATCHES THE LANDING. The resume offer's rows in `tipgeom_stage_tests.rs`
    /// (`opening_a_photo_file_offers_the_position_saved_before_the_open`,
    /// `opening_the_photo_the_person_was_on_offers_nothing`) run a copy of `apply_scan`'s last stage (`resume_offer_at`),
    /// because `apply_scan` is a closure built by `folder_opening::Actions` that no row can call. These are the facts the copy follows: the
    /// partial stage turns `opening-photo` on; the final stage's live attrs win over the file's; the offer reads the review
    /// file's attr or the settings' list and asks only when the remembered photo is not the one landed on; the tick
    /// records through `step_resume_record`. When one changes, the copy is out of date. (Moved here on 23 November
    /// 2026 from the rows' helper `resume_rows_apply_scan_facts`, which read `main.rs` by name; this reads the app's code
    /// wherever it stands. When the landing is a function a row can call, the rows call it and this check goes.)
    ///
    /// FALSIFIER (run `cl10e-red1`): in `folder_opening.rs` write `if idx != start {` as `if start != idx {`: "the resume rows'
    /// model is out of date". (The record is asked for as a call of `step_resume_record`, by whichever module path it
    /// stands under after the moves; run `cl10f-red2`: in `folder_opening.rs` delete the block that calls it: "the tick records
    /// through `step_resume_record`".)
    #[test]
    fn the_resume_rows_model_matches_the_landing() {
        let app = app_code();
        let code: String = app.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n");
        for fact in [
            "a.set_opening_photo(partial);",
            "folder_table::landed_attrs(same_folder, row.attrs.borrow().clone(), attrs)",
            ".and_then(|_| row.attrs.borrow().resume_shot.clone())",
            "lru_get(&viewed_lru.borrow(), &dir.display().to_string())",
            "if idx != start {",
        ] {
            assert!(code.contains(fact), "the app no longer has `{fact}`: the resume rows' model (`resume_offer_at`) is out of date");
        }
        assert!(!calls(&app, "step_resume_record", Call::Function).is_empty(), "the tick records through `step_resume_record`: the resume rows' model (`resume_offer_at`) is out of date");
    }
}
// ---- Groups 1 and 2 of the clean-up's step 1.0 (the Slint files' group and the Rust sources other than `main.rs`;
// builder CL-1.0b). The rules of `main.rs`'s group stand in their own block.

/// RULE (B3): THE ROLL'S CELL ARITHMETIC IS WRITTEN ONLY IN ITS LAYOUT. No product code of the roll's modules (the
/// files and folders named `roll_*`), except the file that declares the layout (`struct FixedCells`), multiplies by
/// the pitch or multiplies or divides by the column count: the model and the thumbnails' request layer ask the layout
/// for a tile's rectangle and for the tile at a point.
///
/// Why no behaviour test: a second copy of the arithmetic gives the same rectangles until the layout changes (the
/// behaviour beside it, `b3_cell_arithmetic_stays_in_the_layout_seam`, exercises the layout's own answers). The
/// modules are found by their name pattern, so a new roll module is covered the day it is added; the layout's file is
/// found by its declaration.
///
/// FALSIFIER: `let y = row as f64 * pitch;` in `roll_thumbs`'s product code.
#[test]
fn the_rolls_cell_arithmetic_is_written_only_in_its_layout() {
    let sources = rust_sources();
    let layout = &file_declaring(&sources, "pub(crate) struct FixedCells {").rel;
    let roll: Vec<&Src> = sources.iter().filter(|s| s.rel.strip_prefix("src/").is_some_and(|r| r.starts_with("roll_")) && &s.rel != layout).collect();
    assert!(roll.len() >= 5, "the roll's modules are found: {}", roll.len());
    for src in roll {
        let code = product(src);
        for copy in ["* pitch", "* self.columns", "/ self.columns"] {
            assert!(!code_lines(&code).any(|l| l.contains(copy)), "{}: `{copy}` outside the layout", src.rel);
        }
    }
}

/// RULE (the clean-up's step 1.6 (a), 23 November 2026; restated in step (c), when the facts left the window): THE PHOTO
/// MENU'S FACTS HAVE ONE WRITER. The facts of an open menu are kept in one place, the door's state (`photo_menu::State`,
/// its `open`), and only the door (`photo_menu::open`) writes them, from the facts each populate builds: no other
/// function of the file that declares the door writes the state's `open` (the field is private to that file, so no
/// other file can). No window property holds a fact (`no_markup_declares_a_photo_menu_fact`).
///
/// Why no behaviour test: a second writer agrees with the door in every state a row sets up, until the facts' rules
/// change in one place and not the other (the Library's populate left three facts from the last open at BASE: two
/// writers, one of which did not write them).
///
/// FALSIFIER (run red first, `cl16c-red`): `*state.open.borrow_mut() = None;` in `photo_menu::keep_handlers`.
#[test]
fn the_photo_menus_facts_are_written_only_by_its_door() {
    let app = crate::test_source::app_code();
    let door_decl = "pub(crate) fn open(app: &MainWindow, source: Source, facts: MenuFacts) {";
    let file = product(file_declaring(&app, door_decl));
    let door = block(&app, door_decl);
    let writes = |text: &str| -> usize {
        [".open.borrow_mut()", ".open.replace(", ".open.replace_with(", ".open.swap(", ".open.take()", ".open.set("]
            .iter()
            .map(|w| code_lines(text).map(|l| l.matches(w).count()).sum::<usize>())
            .sum()
    };
    assert!(writes(door) >= 1, "the door writes the facts it keeps");
    assert_eq!(writes(&file), writes(door), "the door's state `open` is written outside the door (photo_menu::open)");
}

/// RULE (the clean-up's step 1.6 (b), 23 November 2026): THE MENU'S COMMAND IDS ARE DECODED IN ONE TABLE. The window's
/// `menu-action` has no body in the markup (Rust answers it from `photo_menu::COMMANDS`), no markup compares a command
/// id, the window has no `roll-menu` (the roll decoded the same ids again), the Mac menu bar's `context_action` names its
/// commands from the table (no id of its own), the roll's menu file names no id, and the ids only the menu knows
/// (`delete-one`, `copy-fin`, `copy-raw`, `copy-both`) stand in no product file but the table's. (The keys' names that
/// the ids share, `flag`, `rate3` and the rest, belong to the key map, which sends them.)
///
/// Why no behaviour test: a second decoding agrees with the table in every state a row sets up, until an id is added
/// or its row changes in one place and not the other (before this step four places said what an id does).
///
/// FALSIFIER (run red first): `TAG_COPY => return Some("copy"),` in `menubar_model::context_action`.
#[test]
fn the_menus_command_ids_are_decoded_in_one_table() {
    let app = crate::test_source::app_code();
    let ui = crate::test_source::slint_sources();
    let mut faults = Vec::new();
    for s in &ui {
        for line in code_lines(&s.text) {
            let l = line.trim();
            if l.starts_with("menu-action(") && l.ends_with("=> {") {
                faults.push(format!("{}: `menu-action` has a body in the markup: {l}", s.rel));
            }
            if l.contains("callback roll-menu(") {
                faults.push(format!("{}: the window declares `roll-menu` again", s.rel));
            }
        }
    }
    let table = file_declaring(&app, "pub(crate) const COMMANDS: [(&str, Command);");
    let ids: Vec<&str> = crate::photo_menu::COMMANDS.iter().map(|(id, _)| *id).collect();
    assert!(ids.len() >= 19 && ids.contains(&"rate3"), "the table's ids: {ids:?}");
    for s in &ui {
        for line in code_lines(&s.text) {
            for id in &ids {
                if line.contains(&format!("== \"{id}\"")) || line.contains(&format!("!= \"{id}\"")) {
                    faults.push(format!("{}: the markup compares the command id {id:?}: {}", s.rel, line.trim()));
                }
            }
        }
    }
    let bar = block(&app, "pub(crate) fn context_action(tag: i32)");
    if code_lines(bar).any(|l| l.contains('"')) {
        faults.push("menubar_model::context_action names an id of its own".into());
    }
    let roll = file_declaring(&app, "impl photo_menu::LibraryRows for RollRows");
    for id in &ids {
        if code_lines(&product(roll)).any(|l| l.contains(&format!("\"{id}\""))) {
            faults.push(format!("{}: names the command id {id:?}", roll.rel));
        }
    }
    for id in ["delete-one", "copy-fin", "copy-raw", "copy-both"] {
        let quoted = format!("\"{id}\"");
        for s in app.iter().filter(|s| s.rel != table.rel) {
            if code_lines(&s.text).any(|l| l.contains(&quoted)) {
                faults.push(format!("{}: names the menu's own id {id:?}", s.rel));
            }
        }
        for s in &ui {
            if code_lines(&s.text).any(|l| l.contains(&quoted)) {
                faults.push(format!("{}: names the menu's own id {id:?}", s.rel));
            }
        }
    }
    assert!(faults.is_empty(), "the command ids decoded outside `photo_menu::COMMANDS`:\n{}", faults.join("\n"));
}

/// RULE (the clean-up's step 1.6 (b), 23 November 2026): THE ROLL'S MENU CHECKS NOTHING OF ITS OWN. Whether a row of the
/// menu over the Library acts (the current-menu check, a dialog or a capture, the row's availability) is
/// `photo_menu::perform`'s; the roll's menu file reads none of the menu's facts or live terms (`ctx-*`, Undo and Redo,
/// the capture, the Library's switches, the re-press setting). Its handlers keep their own guards (the toggle waits
/// for a dialog or an opening photo, as `sel_gesture` does), and the open reads what its facts need.
///
/// Why no behaviour test: a second check agrees with `view` in every state a row sets up (the recordings of
/// `photo_menu_act_library_tests.rs` prove that today), until a row's rule changes in one place and not the other.
///
/// FALSIFIER (run red first): `let _ = app.get_ctx_plural();` at the top of `RollRows::toggle`.
#[test]
fn the_rolls_menu_checks_nothing_of_its_own() {
    let app = crate::test_source::app_code();
    let roll = file_declaring(&app, "impl photo_menu::LibraryRows for RollRows");
    let code = product(roll);
    let reads: Vec<&str> = code_lines(&code)
        .filter(|l| ["get_ctx_", "get_can_cull_", "get_capture_armed", "get_roll_menu_", "get_same_key_clear"].iter().any(|n| l.contains(n)))
        .map(str::trim)
        .collect();
    assert!(reads.is_empty(), "{}: the roll's menu reads a fact or a live term of its own:\n{}", roll.rel, reads.join("\n"));
}

/// RULE (the clean-up's step 1.6 (c), 23 November 2026, in place of step (b)'s "the facts are read and written as one
/// set", whose two functions went with the window's fact properties): NO MARKUP DECLARES A PHOTO MENU'S FACT. The facts
/// of an open menu are the fields of `photo_menu::MenuFacts` and of the roll's `RollFacts`, kept by the door. No markup
/// file declares a property under a name such a field had on the window: `ctx-` and the field in kebab case (the roll's
/// `ctx-roll-` and its field, and `ctx-roll`), `delete-asks`, and the window's derived four (`ctx-armed`, `ctx-count`,
/// `ctx-uniform`, `ctx-rate-armed`). One list, the structs' fields; none is declared again.
///
/// Why no behaviour test: a fact declared again on the window, written beside the door and read by a row, draws the
/// same rows in every state a row sets up while the two agree, and drifts at the next change of either (before this
/// step a fact was a field, a window property, a write in `publish` and a read in `MenuFacts::read`).
///
/// FALSIFIER (run red first, `cl16c-red`): `in property <int> ctx-rank-mode: -1;` declared in `PhotoMenu`.
#[test]
fn no_markup_declares_a_photo_menu_fact() {
    let app = crate::test_source::app_code();
    let ui = crate::test_source::slint_sources();
    let fields = |decl: &str| -> Vec<String> {
        code_lines(block(&app, decl))
            .filter_map(|l| l.trim().strip_prefix("pub "))
            .filter_map(|l| l.split_once(':'))
            .map(|(name, _)| name.trim().replace('_', "-"))
            .collect()
    };
    let (facts, roll) = (fields("pub(crate) struct MenuFacts {"), fields("pub(crate) struct RollFacts {"));
    assert!(facts.len() >= 30 && facts.iter().any(|f| f == "header"), "the facts' fields are found: {facts:?}");
    assert!(roll.iter().any(|f| f == "flag-sets"), "the roll's fields are found");
    let mut gone: std::collections::BTreeSet<String> = facts.iter().map(|f| format!("ctx-{f}")).collect();
    gone.extend(roll.iter().map(|f| format!("ctx-roll-{f}")));
    gone.extend(["ctx-roll", "ctx-armed", "ctx-count", "ctx-uniform", "ctx-rate-armed", "delete-asks"].map(String::from));
    let mut faults = Vec::new();
    for s in &ui {
        for line in code_lines(&s.text) {
            for (at, _) in line.match_indices("property <") {
                let Some((_, rest)) = line[at..].split_once('>') else { continue };
                let name: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
                if gone.contains(&name) {
                    faults.push(format!("{}: declares the photo menu's fact `{name}`: {}", s.rel, line.trim()));
                }
            }
        }
    }
    assert!(faults.is_empty(), "a photo menu's fact declared in the markup (the facts are the door's):\n{}", faults.join("\n"));
}

/// RULE (round X1, F2): EVERY FAST EVICTION ASKS ONE PROTECTION. The fast tier's eviction predicate
/// (`fast_evict_protected`) is asked only through `support::ExplicitSet`: no product code but the predicate's own
/// declaration and `impl ExplicitSet` names it, so every eviction (the drain's arrival, the per-tick retention, the
/// RAM deposit) gets its answer from a set built from the same terms.
///
/// Why no behaviour test: a second, inline copy of the predicate at one eviction protects the same frames today and
/// drifts at the next change of the terms; only "no other caller" covers the evictions not written yet. Crate-wide:
/// the predicate and the set are found by their declarations. (The old row's counts of constructions and of the
/// closure handed on were spelling and went.)
///
/// FALSIFIER: `support::fast_evict_protected(i, c, compare, a, b, len, pin)` at an eviction in the tick.
#[test]
fn every_fast_eviction_asks_one_protection() {
    let sources = rust_sources();
    let predicate = "fast_evict_protected(";
    file_declaring(&sources, "pub(crate) fn fast_evict_protected(");
    let inside = block(&sources, "impl ExplicitSet {").matches(predicate).count();
    let everywhere: usize = uses_in_product(&sources, predicate).iter().map(|(_, n)| n).sum();
    assert!(inside >= 1, "`ExplicitSet` asks the predicate");
    assert_eq!(everywhere, inside + 1, "the predicate is asked outside `ExplicitSet`: {:?}", uses_in_product(&sources, predicate));
}

/// RULE (round X1, F3 and F4): EVERY PARK SITE ASKS THE HOVER EXEMPTION. Every caller of `fast_frame_parked` (the two
/// drain filters) passes the widened exemption (`exempt(`, the hovered and awaited frames included), and no caller
/// of `support::fast_speculation_held` (the dispatch hold among them) asks the retired narrow test `is_displayed`.
/// A census, crate-wide: sites == askers.
///
/// Why no behaviour test: a park site that asked the narrow test holds the hovered frame only while a hover lands
/// during a held tick, a timing the rig cannot make on purpose; the census covers every site, today's and the next.
///
/// FALSIFIER: revert a drain call site to `fast_frame_parked(d, gen_now, fast_hold, displayed(d.id))`.
#[test]
fn every_park_site_asks_the_hover_exemption() {
    let sources = rust_sources();
    let mut callers = 0;
    for (rel, lines) in product_lines(&sources) {
        for line in &lines {
            if line.contains("fast_frame_parked(") && !line.contains("fn fast_frame_parked(") {
                callers += 1;
                assert!(line.contains("exempt("), "{rel}: a park site without the widened exemption: {}", line.trim());
            }
            if line.contains("fast_speculation_held(") && !line.contains("fn fast_speculation_held(") {
                assert!(!line.contains("is_displayed)"), "{rel}: the narrow test asked at a park site: {}", line.trim());
            }
        }
    }
    assert!(callers >= 2, "the drain's park sites are found ({callers})");
}

/// RULE (round X1, F1): EVERY DETAIL-TIER HOLD ASKS THE AWAITED EXEMPTION. Every product call of the three holds
/// (`support::full_res_publish_held`, `support::speculative_dispatch_held`, `support::drain_admits_heavy`) has the widened
/// predicate `detail_frame_explicit(` in its own call (within five lines either side). A census, crate-wide: sites ==
/// askers.
///
/// Why no behaviour test: a hold that asked the bare on-screen test parks an awaited frame only in the frames between
/// an arrival and its display, which the rig cannot time; the census covers every hold. (The old row's exact counts of
/// sites and of the bare test's spellings were spelling and went.)
///
/// The scan finds holds by call name in every product source and excludes declarations.
///
/// FALSIFIER: the RAM serve's publish gate back on the bare `support::displayed_shot(...)` term. (Run `cl10f-red2`: at
/// the full-resolution publish in `render_upload::step_upload_detail` (`let held = support::full_res_publish_held(`), the gate's
/// `support::detail_frame_explicit(dt.id, support::displayed_shot(…), awaited)` replaced by its bare
/// `support::displayed_shot(…)`: "a detail-tier hold asks the narrow predicate".)
#[test]
fn every_detail_tier_hold_asks_the_awaited_exemption() {
    let sources = rust_sources();
    let holds = ["full_res_publish_held(", "speculative_dispatch_held(", "drain_admits_heavy("];
    let mut sites = 0;
    for (rel, lines) in product_lines(&sources) {
        for (i, line) in lines.iter().enumerate() {
            if holds.iter().any(|h| name_at(line, h).next().is_some() && !line.contains(&format!("fn {h}"))) {
                sites += 1;
                let window = lines[i.saturating_sub(5)..(i + 6).min(lines.len())].join("\n");
                assert!(window.contains("detail_frame_explicit("), "{rel}: a detail-tier hold asks the narrow predicate: {}", line.trim());
            }
        }
    }
    assert!(sites >= 3, "the holds are found ({sites})");
}

/// RULE (round X1, F2): EVERY FILL OF THE DETAIL PARK RE-MARKS THE ID OUTSTANDING. Each place that puts a decoded
/// frame into the detail park (`*parked.borrow_mut() = Some(`) re-inserts its id into `det_sent` beside it (within
/// three lines), or the prefetch would re-decode it and a carried frame would reach the estimator unpaced. A census,
/// crate-wide: fills == markers.
///
/// Why no behaviour test: a third filler that forgot the mark latches the id while nothing holds it; no value row
/// watches every filler, and the census covers the next one.
///
/// FALSIFIER: drop F2's `det_sent.borrow_mut().insert(dt.id);` beside the full-queue park.
#[test]
fn every_fill_of_the_detail_park_marks_the_id_outstanding() {
    let sources = rust_sources();
    let mut fills = 0;
    for (rel, lines) in product_lines(&sources) {
        for (i, line) in lines.iter().enumerate() {
            if line.contains("*parked.borrow_mut() = Some(") {
                fills += 1;
                let window = lines[i.saturating_sub(3)..(i + 4).min(lines.len())].join("\n");
                assert!(window.contains("det_sent.borrow_mut().insert("), "{rel}: a park filled without re-marking the id: {}", line.trim());
            }
        }
    }
    assert!(fills >= 2, "the park's fillers are found ({fills})");
}

/// RULE (1.0.15, PR #4 review SAVE-O3): THE APP FLUSHES FILES ONLY THROUGH THE NETWORK-SHARE-SAFE SYNC. No source of the
/// crate calls the plain `.sync_all()` / `.sync_data()`: every flush goes through the shared durable flush
/// `falcon_decode::file_io::sync_file`, which on macOS falls back to an ordinary fsync where a network share (SMB)
/// refuses the full one (errno 45, issue #6). The one exception is the Windows-only icon helper's cache file (its
/// module, `windows_icon_bridge.rs`, is named because the exception is that module as a whole). The needles are built
/// at run time so the rule cannot match itself. (Moved here from `main.rs`'s tests in the clean-up's step 1.0.)
///
/// Why no behaviour test: the plain flush works on every local disk and fails only on a Mac network share, which no
/// test machine has; only "no other caller" covers the copy paths not written yet.
///
/// FALSIFIER: put `out.sync_all()` back in `support::copy_via_part`.
#[test]
fn the_app_flushes_files_only_through_the_network_share_safe_sync() {
    let needles = [format!(".{}()", "sync_all"), format!(".{}()", "sync_data")];
    let mut plain = Vec::new();
    for src in rust_sources() {
        for (i, line) in src.text.lines().enumerate() {
            if !line.trim_start().starts_with("//") && needles.iter().any(|n| line.contains(n.as_str())) {
                plain.push(format!("{}:{}", src.rel, i + 1));
            }
        }
    }
    assert!(plain.iter().all(|p| p.starts_with("src/windows_icon_bridge.rs:")), "only the Windows icon helper may flush with the plain call; found {plain:?}");
}

/// RULE: EVERY FILE OF THE `support` MODULE BEGINS WITH A `//!` HEADER saying what the file is: `support.rs`, each file it
/// mounts (its topic files and their tests files) and each file those mount in turn. The module is named because the
/// rule is about that module as a whole; its files are found by following its mounts (`declared_files`), wherever
/// they point, never by a list of names.
///
/// Why no behaviour test: a header is a comment; only the text holds it. The split of `support.rs` into topic files
/// moved code without one, and a reader opening a topic file learns from its first lines what it holds.
///
/// FALSIFIER: delete the `//!` lines at the top of `gpu_bench.rs` (or of any file `support.rs` mounts).
#[test]
fn every_file_of_the_support_module_begins_with_a_header() {
    let sources = rust_sources();
    let mut todo = vec![module(&sources, "src/support.rs").rel.clone()];
    let mut seen: Vec<String> = Vec::new();
    let mut bare = Vec::new();
    while let Some(rel) = todo.pop() {
        if seen.contains(&rel) {
            continue;
        }
        let src = module(&sources, &rel);
        if !src.text.starts_with("//!") {
            bare.push(rel.clone());
        }
        todo.extend(declared_files(&src.rel, &src.text).into_iter().filter(|f| sources.iter().any(|s| &s.rel == f)));
        seen.push(rel);
    }
    assert!(seen.len() > 20, "the walk reaches the topic files: {seen:?}");
    assert!(bare.is_empty(), "files of the support module without a `//!` header: {bare:?}");
}

// ── THE FOLDER'S WAIT, THE FOLDER ON SCREEN AND THE FRAME'S ORDER (23 November 2026). These rules stood in tests
// that cut `main.rs` by a handler's text; the first moves of handlers out of `main()` dropped them. Each is restated
// here on what the code IS (the handler of a callback, the call of a function, the arm of a report), so it holds in
// whichever file the handler stands.
//
// Why rules about the text and not rows that run the handlers (the choice, per callback): a row needs the window's
// whole shared state (`window_state::Shared`), which only `main()` builds and which has no constructor a test can
// call; building one is a change to product code. `set_filter` has its running row
// (`review_chips_wait_for_the_folder_and_update_both_filter_values`) because its wiring takes the feature's own
// small state. When the other handlers' wiring takes theirs, each rule below is replaced by such a row.
mod folder_rules {
    use crate::test_source::{app_code, block, block_from, bound_to, calls, function_of, handler, indent, named_block, places, rows, rows_with, runs_before, top_statements, Call, Src};

    /// Where `needle` first stands in `code`; a panic that says `what` is missing.
    fn pos(code: &str, needle: &str, what: &str) -> usize {
        code.find(needle).unwrap_or_else(|| panic!("{what}: `{needle}` is not there"))
    }

    /// Whether a top-level statement is the folder's wait and nothing else: `if <window>.get_opening_photo()) { return; }`.
    fn is_the_wait(statement: &str) -> bool {
        // On a weak handle (`if aw.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }`), or on the window a
        // binding above it already upgraded (`if a.get_opening_photo() { return; }`): the wait alone either way.
        statement == "if a.get_opening_photo() { return; }"
            || (statement.starts_with("if ") && statement.contains(".get_opening_photo()) { return; }") && !statement.contains("&&") && !statement.contains("||"))
    }

    /// The handler's code with its statements, for the messages.
    fn handled(app: &[Src], callback: &str) -> (String, Vec<String>) {
        let code = handler(app, callback);
        let statements = top_statements(&code).into_iter().map(str::to_string).collect();
        (code, statements)
    }

    /// RULE (queue entry 6; the owner, 2 November 2026: "always allow and remove the setting", recorded as "sorting,
    /// selection and file or whole-folder actions still wait"): A SELECTION GESTURE AND A FILE ACTION WAIT WHILE THE
    /// FOLDER OPENS. The handler of each callback below returns on the window's `opening-photo`, on that alone, and
    /// before it does anything: only bindings and other plain early returns stand before the wait. The list holds
    /// every selection gesture, every bulk form over a selection, Compare, "next unrated", copy, delete, move, the
    /// turns' Apply and Discard, export and their ways back (the second half of the list came from
    /// `folder_open_tests.rs`'s two rows, which cut `main.rs` by text, on 23 November 2026). The side-file switch waits
    /// only in the photo view: its own rule is the next test.
    ///
    /// FALSIFIER (run 23 November 2026, `red1`): take the line `if awz.upgrade().is_some_and(|a|
    /// a.get_opening_photo()) { return; }` out of `move_rejects` in `transfers.rs`: "move_rejects waits". (For the
    /// added callbacks, run `cl10e-red2`: the same line out of `on_delete_shot` in `delete_recover.rs`: "delete_shot waits".)
    #[test]
    fn selection_and_file_actions_wait_while_the_folder_opens() {
        let app = app_code();
        for callback in ["sel_gesture", "select_all_displayed", "clear_selection", "restore_selection", "select_new_edited",
            "copy_picks", "move_rejects", "export_web", "undo_move",
            "discard_rotations", "apply_rotations", "delete_recycle", "open_export",
            "bulk_mark", "bulk_rate_ask", "bulk_unmark", "bulk_rate_ask_key", "bulk_rate_yes", "bulk_rotate", "bulk_delete_ask",
            "reveal_selected", "toggle_compare", "sel_to_compare", "next_unrated", "copy_files", "copy_selected", "copy_shortcut",
            "delete_key", "delete_shot", "delete_flag_reject", "recover_delete", "empty_rejected"] {
            let (_, statements) = handled(&app, callback);
            let at = statements.iter().position(|s| is_the_wait(s)).unwrap_or_else(|| panic!("{callback} waits while the folder opens: {statements:#?}"));
            for before in &statements[..at] {
                let plain = before.starts_with("let ") || (before.starts_with("if ") && before.ends_with("{ return; }"));
                assert!(plain, "{callback}: `{before}` runs before the folder's wait");
            }
        }
    }

    /// RULE (the same entry, and the brief ROWXMP2, 8 December 2026: the switch and its question "do not depend on the
    /// photo view opening a folder behind the Library"): THE SIDE-FILE SWITCH AND ITS AGREEMENT WAIT WHILE THE PHOTO
    /// VIEW'S FOLDER OPENS, AND ONLY IN THE PHOTO VIEW. The handlers of `toggle_xmp_sync` and `xmp_backfill_confirm`
    /// (`xmp_catch_up.rs`) return on the window's `opening-photo` when the Library is not shown, before they do
    /// anything: only bindings and other plain early returns stand before that wait.
    ///
    /// FALSIFIER (run red, `rowxmp2-red`): `xmp_catch_up.rs`, `wire`: the wait of `toggle_xmp_sync` without
    /// `&& !a.get_library_mounted()` (it waits over the Library too): "toggle_xmp_sync waits in the photo view only".
    #[test]
    fn the_side_file_switch_waits_for_the_folder_only_in_the_photo_view() {
        let app = app_code();
        let photo_views_wait = |s: &str| s.starts_with("if ")
            && s.ends_with(".get_opening_photo() && !a.get_library_mounted()) { return; }") && !s.contains("||");
        for callback in ["toggle_xmp_sync", "xmp_backfill_confirm"] {
            let (_, statements) = handled(&app, callback);
            let at = statements.iter().position(|s| photo_views_wait(s))
                .unwrap_or_else(|| panic!("{callback} waits in the photo view only: {statements:#?}"));
            for before in &statements[..at] {
                let plain = before.starts_with("let ") || (before.starts_with("if ") && before.ends_with("{ return; }"));
                assert!(plain, "{callback}: `{before}` runs before the folder's wait");
            }
        }
    }

    /// RULE (the same entry): CTRL+Z AND CTRL+Y NEVER WAIT FOR THE FOLDER AS A WHOLE: a star or a mark is taken back
    /// while the folder opens. Ctrl+Z waits only when what it would take back is NOT a step of the review stack (a
    /// delete or a move), and it asks that BEFORE it tests the landing and before it spends its one "other folder"
    /// answer (`nudge_once`), so a press during the opening costs nothing.
    ///
    /// FALSIFIER (run 23 November 2026, `red1`): give `redo` in `transfers.rs` the folder's wait as its first line
    /// (`if awz_h.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }`): "redo is a review action". (For
    /// the order's legs, run `cl10e-red1`: `undo`'s wait moved below its `match arm {` block, past `nudge_once()`: "the
    /// opening folder is asked before the landing". The other-folder leg cannot fail alone while the landing's question,
    /// `undo_waits_for_landing`, stands before the `match` that holds `nudge_once()`: the landing's leg fails first.)
    #[test]
    fn undo_and_redo_never_wait_as_a_whole_and_ctrl_z_asks_the_opening_first() {
        let app = app_code();
        for callback in ["undo", "redo"] {
            let (_, statements) = handled(&app, callback);
            assert!(!statements.iter().any(|s| is_the_wait(s)), "{callback} is a review action: it never waits for the folder as a whole");
        }
        let (undo, statements) = handled(&app, "undo");
        let wait = statements.iter().find(|s| s.contains("get_opening_photo()")).expect("Ctrl+Z waits for a delete or a move taken back");
        assert!(wait.contains("UndoArm::Stack"), "only what is not a review step waits: `{wait}`");
        let at = |s: &str| undo.find(s).unwrap_or_else(|| panic!("Ctrl+Z: `{s}`"));
        assert!(at("get_opening_photo()") < at("undo_waits_for_landing("), "the opening folder is asked before the landing");
        assert!(at("get_opening_photo()") < at("nudge_once()"), "and before the other-folder answer is spent");
    }

    /// RULE R2 (the 1 November safety round): FILE ACTIONS ACT ON THE FOLDER ON SCREEN, NEVER ON `cur_dir`.
    /// `cur_dir` is the last folder that had photos (the next launch's memory); `scanned_dir` is the folder on
    /// screen. With no folder open, or a folder with no photos, the two differ, and a reader of `cur_dir` moved,
    /// took back or armed something in a folder the person was not looking at. So: the handlers of Move rejected,
    /// Undo move and Ctrl+Z never name `cur_dir` and do name `scanned_dir`; every question to the history about
    /// which record is armed (`delete_arm`, `move_arm`, `cull_undo_armed`, `live_undo_arm`) is asked without
    /// `cur_dir`; the fold of a finished move compares with `scanned_dir`; and what publishes `can-undo-move` and
    /// `can-recover` asks the history for the folder on screen.
    ///
    /// FALSIFIER (run 23 November 2026, `red1`): in `transfers.rs`, where `can-undo-move` is published, ask
    /// `move_arm(&frame.shared.cur_dir.borrow())`: "move_arm is asked for the folder on screen".
    #[test]
    fn file_actions_and_their_arms_take_the_folder_on_screen() {
        let app = app_code();
        for callback in ["move_rejects", "undo_move", "undo"] {
            let (code, _) = handled(&app, callback);
            assert!(!code.contains("cur_dir"), "{callback} never reads `cur_dir`");
            assert!(code.contains("scanned_dir"), "{callback} acts on the folder on screen");
        }
        for (name, kind) in [("delete_arm", Call::Method), ("move_arm", Call::Method), ("cull_undo_armed", Call::Function), ("live_undo_arm", Call::Function)] {
            let sites = calls(&app, name, kind);
            assert!(!sites.is_empty(), "{name} is called");
            for site in &sites {
                assert!(!site.args.contains("cur_dir"), "{name} is asked for the folder on screen ({}): {}", site.at, site.args);
            }
        }
        let fold = block(&app, "fn fold_move(");
        assert!(!fold.contains("cur_dir") && fold.contains("scanned_dir"), "the fold parks steps only from the folder on screen");
        for (publish, arm) in [("set_can_undo_move", "move_arm("), ("set_can_recover", "delete_arm(")] {
            let sites = calls(&app, publish, Call::Method);
            assert!(sites.iter().any(|s| s.args.contains(arm)), "{publish} is published from the history");
            for site in sites.iter().filter(|s| s.args.trim() != "false") {
                assert!(site.args.contains(arm) && site.args.contains("scanned_dir") && !site.args.contains("cur_dir"), "{publish} ({}) asks for the folder on screen: {}", site.at, site.args);
            }
        }
    }

    /// The row of the one call of `name(` in the app's code (a declaration is not a call), with its file's rows.
    fn the_call<'a>(app: &'a [Src], name: &str) -> (&'a str, Vec<&'a str>, usize) {
        let needle = format!("{name}(");
        let mut found: Vec<_> = rows_with(app, &needle).into_iter().filter(|(_, rows, i)| !rows[*i].contains(&format!("fn {needle}"))).collect();
        assert_eq!(found.len(), 1, "`{needle}` is called once in the app: {:?}", found.iter().map(|(f, _, i)| format!("{f}:{}", i + 1)).collect::<Vec<_>>());
        found.remove(0)
    }

    /// RULE R3 (a landing keeps the scroll): THE FRAME HOLDS EACH LIST'S SCROLL BESIDE THE STEP THAT REBUILDS IT, IN
    /// THIS ORDER: the Review panel's hold starts, the panel's rows are rebuilt (`step_selection`), its hold
    /// finishes; then the grid's hold (`hold_grid_on_landing`), then the grid's step (`step_folder_grid`). A hold
    /// after its step reads rows that were already recentred. The grid's two stand in one function of the grid's
    /// feature (its publication), and the frame asks for that publication (`folder_grid::Step::Publish`) after the
    /// Review panel's frame, from which it takes the kept scroll.
    ///
    /// FALSIFIER (run 23 November 2026, `merge32-s-red`): in `folder_grid.rs` move the `if let Some(kept) = kept_scroll
    /// { hold_grid_on_landing(…); }` block below the `step_folder_grid(…)` call: "the grid's hold stands before the
    /// grid's step".
    #[test]
    fn a_landings_scroll_is_held_beside_its_steps_in_order() {
        let app = app_code();
        // The Review panel's half: the three calls stand in one function, in this order.
        let (file, rows, start) = the_call(&app, "sel_hold_start");
        let after = |from: usize, needle: &str| (from + 1..rows.len()).find(|&i| rows[i].contains(needle));
        let step = after(start, "step_selection(").unwrap_or_else(|| panic!("{file}: the rows are rebuilt after the hold starts"));
        let finish = after(step, "sel_hold_finish(").unwrap_or_else(|| panic!("{file}: the hold finishes after the rows are rebuilt"));
        assert!(!(start..finish).any(|i| rows[i].trim_start().starts_with("fn ") || rows[i].contains(" fn ")), "{file}: one function holds the three");
        // The grid's half: in one function, the hold, then the step.
        let (file, rows, hold) = the_call(&app, "hold_grid_on_landing");
        let is_fn = |i: usize| rows[i].trim_start().starts_with("fn ") || rows[i].contains(" fn ");
        let top = (0..hold).rev().find(|&i| is_fn(i)).unwrap_or_else(|| panic!("{file}: the grid's hold stands in a function"));
        let end = (hold + 1..rows.len()).find(|&i| is_fn(i)).unwrap_or(rows.len());
        let grid_step = |range: std::ops::Range<usize>| range.into_iter().find(|&i| rows[i].contains("step_folder_grid(") && !rows[i].contains("fn step_folder_grid("));
        assert!(grid_step(top..hold).is_none(), "{file}: the grid's hold stands before the grid's step");
        assert!(grid_step(hold..end).is_some(), "{file}: the grid's step follows its hold, in the same function");
        // And the frame asks for the grid's publication once, after the Review panel's frame.
        let asked = rows_with(&app, "folder_grid::Step::Publish");
        assert_eq!(asked.len(), 1, "the frame asks for the grid's publication in one place");
        let (file, rows, publish) = &asked[0];
        assert!((0..*publish).any(|i| rows[i].contains("review_selection::frame(")), "{file}: the Review panel's frame runs before the grid's publication");
        assert!(!(*publish..rows.len()).any(|i| rows[i].contains("review_selection::frame(")), "{file}: and not again after it");
    }

    /// RULE R44 (the Delete round): A FINISHED MOVE IS FOLDED BEFORE ITS FOLDER IS REREAD. Where the frame takes a
    /// Move's request for a reread, it folds the move into the history first (`Step::FoldMove`), while the list
    /// still holds the moved photos, and only then asks for the reread (`.want(`).
    ///
    /// FALSIFIER (run 23 November 2026, `red1`): in `folder_opening.rs`'s `queue_request` (a step of the frame pipeline)
    /// swap the two lines `transfers::frame(&frame, transfers::Step::FoldMove);` and `reread_t.borrow_mut().want(p, true);`: "the fold stands before the reread".
    #[test]
    fn a_finished_move_is_folded_before_its_folder_is_reread() {
        let app = app_code();
        let found = rows_with(&app, "Step::FoldMove)");
        assert_eq!(found.len(), 1, "the frame folds a Move's request in one place");
        let (file, rows, at) = &found[0];
        let level = indent(rows[*at]);
        let inside = |i: &usize| rows[*i].trim().is_empty() || indent(rows[*i]) >= level;
        let before = (0..*at).rev().take_while(inside).any(|i| rows[i].contains(".want("));
        let after = (*at + 1..rows.len()).take_while(inside).any(|i| rows[i].contains(".want("));
        assert!(!before && after, "{file}: the fold stands before the reread, in the same block");
    }

    /// RULE (stage 5, choosing): THE RESTORE PILL REACHES THE LIBRARY'S OFFER FIRST. The pill is one control for two
    /// offers; the handler of `restore-selection` asks the roll (`choice::restore_pill`) straight after the folder's
    /// wait, before the photo view's own conditions, and the photo view's own offer drops the roll's
    /// (`choice::drop_restore`), so one press never restores both.
    ///
    /// FALSIFIER (run 23 November 2026, `red1`): in `review_selection.rs` move the line `if
    /// roll_view::choice::restore_pill(&a, &roll_rs) { return; }` below the `if a.get_compare() || a.get_immersive()`
    /// block: "the roll is asked first".
    #[test]
    fn the_restore_pill_asks_the_library_s_offer_first() {
        let app = app_code();
        let (_, statements) = handled(&app, "restore_selection");
        let acts: Vec<&String> = statements.iter().filter(|s| !s.starts_with("let ")).collect();
        let wait = acts.iter().position(|s| is_the_wait(s)).expect("the folder's wait");
        let next = acts.get(wait + 1).expect("the handler goes on");
        assert!(next.contains("choice::restore_pill(") && next.ends_with("{ return; }"), "the roll is asked first, and its answer ends the press: `{next}`");
        assert!(block(&app, "fn offer_restore(").contains("choice::drop_restore()"), "the photo view's offer drops the roll's");
    }

    /// RULE (R46, the blue edge): ONLY A RECOVER'S AND AN UNDO MOVE'S REPORTS WRITE `brought_back`. The list of
    /// photos the person brought back is the blue edge's one source; it grows only where a report of one of those
    /// two jobs is folded, and nothing else adds to it or replaces it.
    ///
    /// FALSIFIER (run 23 November 2026, `red1`): add `to.history.borrow_mut().brought_back.extend(Vec::new());` to
    /// the `FileDone::Delete` arm of `fold_file_done`: "a Recover's or an Undo move's report".
    #[test]
    fn only_a_recovers_and_an_undo_moves_reports_write_brought_back() {
        let app = app_code();
        let writes = rows_with(&app, "brought_back.extend(");
        assert!(writes.len() >= 2, "both reports write it");
        for (file, rows, at) in &writes {
            let arm = (0..*at).rev().find(|&i| rows[i].contains("FileDone::") && rows[i].contains("=>")).map(|i| rows[i]).unwrap_or("");
            assert!(arm.contains("FileDone::Recover") || arm.contains("FileDone::UndoMove"), "{file}:{}: written in a Recover's or an Undo move's report, not `{}`", at + 1, arm.trim());
        }
        for other in ["brought_back.push(", "brought_back.insert(", "brought_back.append(", "brought_back = "] {
            assert!(rows_with(&app, other).is_empty(), "`{other}`: nothing else adds to the list or replaces it");
        }
    }

    /// RULE (the owner's hard rule about what Falcon may delete): THE DATE CACHE FILE IS REMOVED THROUGH ONE DOOR.
    /// One line in the app removes a file by the cache's name, and the door (`remove_own_date_cache`, which checks
    /// that the file is Falcon's own) has three callers: the writer's arm and the two fallbacks when no writer can
    /// take it. (Moved here from `only_falcons_own_cache_is_ever_removed`, which read `support.rs` by name.)
    ///
    /// FALSIFIER (run 23 November 2026, `red1`): add `let _ = std::fs::remove_file(dir.join(DATE_CACHE_NAME));` to
    /// any function of the app: "one removal of the file".
    #[test]
    fn the_date_cache_file_is_removed_through_one_door() {
        let app = app_code();
        let removals: Vec<_> = rows_with(&app, "remove_file(").into_iter().filter(|(_, rows, i)| rows[*i].contains("DATE_CACHE_NAME")).collect();
        assert_eq!(removals.len(), 1, "one removal of the file: {:?}", removals.iter().map(|(f, _, i)| format!("{f}:{}", i + 1)).collect::<Vec<_>>());
        assert_eq!(calls(&app, "remove_own_date_cache", Call::Function).len(), 3, "the writer's arm, and the two fallbacks when no writer can take it");
    }

    /// RULE: EVERY TEST ROW OF THIS CRATE THAT OPENS THE LIVE GPU RUNS IN ITS OWN PROCESS: a row that takes the
    /// machine's graphics card (`test_gpu()`) asks `live_gpu_row` first, which runs it in a child with a time limit,
    /// so a driver that hangs ends one row and not the whole run. (Moved here from
    /// `a_child_row_that_hangs_is_ended_at_its_limit`, which counted in `support.rs` only; the other crates' rows are
    /// `every_hardware_row_runs_in_its_own_process`'s.)
    ///
    /// FALSIFIER: delete the guard line (`live_gpu_row`) of one such row in `gpu_upload_tests.rs`:
    /// "runs in its own process" (run before the split, 23 November 2026, `red1`).
    #[test]
    fn every_live_gpu_row_of_this_crate_runs_in_its_own_process() {
        // The needles are split so this row's own text holds neither.
        let (takes, guard) = (["= test_gpu", "() else {"].concat(), ["if !live_gpu_", "row(\""].concat());
        let mut rows = 0;
        for src in crate::test_source::rust_sources() {
            let (n, guarded) = (src.text.matches(&takes).count(), src.text.matches(&guard).count());
            assert_eq!(guarded, n, "{}: every live-GPU row runs in its own process", src.rel);
            rows += n;
        }
        assert!(rows >= 2, "the live-GPU rows are found");
    }

    // ---- Restated on 23 November 2026 (builder CL-1.0e) from the last tests that cut `main.rs`, `transfers.rs` or
    // `file_queue.rs` by text (`folder_open_tests.rs`, `main.rs`'s and `photo_open.rs`'s tests, `transfers_tests.rs`),
    // and from what `photo_open.rs`'s tests lost in the moves and in step 1.0. Red runs: `cl10e-red1`.

    /// RULE (queue entry 6; moved here from `review_actions_never_wait_for_the_folder_and_folder_actions_still_do`,
    /// which cut `main.rs` by text): A REVIEW ACTION NEVER WAITS FOR THE FOLDER. A star, a flag, a reject, a clear and a
    /// turn, by key or by the Review list, work while the folder opens: their handlers never ask the window's
    /// `opening-photo`.
    ///
    /// FALSIFIER (run `cl10e-red1`): give `on_set_flag`'s handler the folder's wait as its first line: "set_flag is a
    /// review action".
    #[test]
    fn review_actions_never_wait_for_the_folder() {
        let app = app_code();
        for callback in ["set_rating", "set_flag", "set_reject", "clear_mark", "rotate_shot", "sel_set_rating", "sel_toggle_flag",
            "sel_toggle_reject", "sel_unmark"] {
            assert!(!handler(&app, callback).contains("get_opening_photo"), "{callback} is a review action: it never waits for the folder");
        }
    }

    /// RULE R3, THE LANDING'S HALF (moved here from `a_landings_scroll_is_read_first_and_held_beside_its_steps`, which
    /// cut `main.rs` by text; the frame's half is `a_landings_scroll_is_held_beside_its_steps_in_order`): A LANDING READS
    /// THE SCROLL BEFORE THE SWAP AND PUTS IT BACK AFTER. `apply_scan` reads what it keeps of the scroll (`keep_scroll`,
    /// with the strip's free scroll) before the new list is installed and before the view is reset for the swap, puts
    /// the strip back (`restore_free_scroll`) after both, and hands the frame what it kept (`merge_landing_scroll`) at every
    /// landing, outside the strip's `if`, so a re-sort leaves nothing behind. Review merges the scroll through
    /// `KeptScroll::after` and publishes the result.
    ///
    /// FALSIFIER (run `cl10e-red1`): move the `merge_landing_scroll(…)` call in `apply_scan` into the
    /// `if let Some(strip)` block above it: "at every landing". Drop the merge in Review: "publishes the merged scroll".
    #[test]
    fn a_landing_reads_the_scroll_before_the_swap_and_puts_it_back_after() {
        let app = app_code();
        let apply = named_block(&app, "apply_scan");
        let order = ["keep_scroll(", ".install(", "reset_for_swap(", "restore_free_scroll(", "merge_landing_scroll("];
        let at: Vec<usize> = order.iter().map(|s| pos(&apply, s, "apply_scan")).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "apply_scan reads the scroll before the swap and the reset and puts it back after: {order:?} at {at:?}");
        let r = rows(&apply);
        let strip = r.iter().position(|l| l.contains("restore_free_scroll(")).expect("found above");
        let kept = r.iter().position(|l| l.contains("merge_landing_scroll(")).expect("found above");
        assert!(indent(r[kept]) < indent(r[strip]), "apply_scan hands on what it kept at every landing, outside the strip's `if`");
        let merge = named_block(&app, "merge_landing_scroll");
        assert!(merge.contains("landing_scroll.set(photo_open::KeptScroll::after(landing_scroll.take(), kept_scroll))"), "Review publishes the merged scroll");
    }

    /// RULE R2, EMPTY ./REJECTED (moved here from `main.rs`'s `empty_acts_on_the_folder_on_screen`, which cut `main.rs`
    /// by text): EMPTY ./REJECTED AND ITS COUNT TAKE THE FOLDER ON SCREEN. The handler reads its folder from a cell
    /// bound to `scanned_dir`, never `cur_dir` (the last folder that had photos, which an empty landing leaves behind);
    /// the count beside the button is asked for in one place, for the folder on screen
    /// (`delete_recover::RejectedCounter::step`, which has the folder listed on a thread of its own: the lister is named
    /// once, as that counter's runner), and with no folder open nothing is listed, never a ./Rejected under the
    /// process's working folder. The Empty confirm's own count is read in the tick the confirm opens, for the folder
    /// on screen (`RejectedCounter::read_now`, one place), so the confirm never leads with a count older than its
    /// opening.
    ///
    /// FALSIFIER (run `cl10e-red1`): in `main.rs` bind Empty's cell `sd_er` to `cur_dir.clone()`: "the folder on screen".
    /// FALSIFIER (run `lag9 r20`): in `RejectedCounter::step` ask without the check for no folder (`if false {` in
    /// place of `if on_screen.is_empty() {`): "nothing is listed with no folder open".
    /// FALSIFIER (run `lag9 fx`): in `rejected_count` send the confirm's open the worker's way (`if false {` in place of
    /// `if confirm_opened {`): "the confirm's open reads the folder itself".
    #[test]
    fn empty_rejected_and_its_count_take_the_folder_on_screen() {
        let app = app_code();
        let code = handler(&app, "empty_rejected");
        assert!(!code.contains("cur_dir"), "Empty never reads `cur_dir`");
        let read = code.split_once("let dir = ").expect("Empty binds its folder").1;
        let cell = read[..read.find(".borrow()").expect("from a cell")].trim().to_string();
        let binds = rows_with(&app, &format!("let {cell} = "));
        assert_eq!(binds.len(), 1, "`{cell}` is bound once");
        let (file, r, i) = &binds[0];
        assert!(r[*i].contains("scanned_dir") && !r[*i].contains("cur_dir"), "{file}: Empty's `{cell}` is the folder on screen: {}", r[*i].trim());
        let asks = rows_with(&app, ".rejected.step(");
        assert_eq!(asks.len(), 1, "the count is asked for in one place");
        let (file, r, i) = &asks[0];
        assert!(r[*i].contains("scanned_dir") && !r[*i].contains("cur_dir"), "{file}: the count asks the folder on screen: {}", r[*i].trim());
        let lister: Vec<_> = rows_with(&app, "rejected_file_count").into_iter().filter(|(_, r, i)| !r[*i].contains("fn rejected_file_count(")).collect();
        assert_eq!(lister.len(), 1, "the lister is named once");
        let (file, r, i) = &lister[0];
        assert!(r[*i].contains("with_runner("), "{file}: as the counter's runner, which lists on a thread of its own: {}", r[*i].trim());
        let fresh = rows_with(&app, ".rejected.read_now(");
        assert_eq!(fresh.len(), 1, "the confirm's own count is read in one place");
        let (file, r, i) = &fresh[0];
        assert!(r[*i].contains("scanned_dir") && !r[*i].contains("cur_dir"), "{file}: the confirm's count is of the folder on screen: {}", r[*i].trim());
        assert!((i.saturating_sub(2)..*i).any(|j| r[j].contains("if confirm_opened {")), "{file}: the confirm's open reads the folder itself");
        let listed = rows_with(&app, "self.ask(on_screen)");
        assert_eq!(listed.len(), 1, "the counter's step has a folder listed in one place");
        let (file, r, i) = &listed[0];
        assert!((i.saturating_sub(3)..*i).any(|j| r[j].contains("if on_screen.is_empty() {")), "{file}: nothing is listed with no folder open");
    }

    /// RULE R2 (results carry no position; the owner, R1: "do not move"): ONLY A RECOVER NAMES A PHOTO TO LAND ON.
    /// Move rejected and Undo move ask for the folder's reread and nothing else: their handlers never read the
    /// person's photo (`current`) or the landing's name. Where the jobs' reports are folded (`fold_file_done`), the
    /// landing's name is written only in a Recover's report, so a delete's, a move's or a crash's report never moves the
    /// person. (Back from the assertions `photo_open.rs`'s tests lost: "no position is captured", "its report asks for
    /// the folder and nothing else".)
    ///
    /// FALSIFIER (run `cl10e-red1`): add `let _ = to.landing_name.borrow();` to the `FileDone::Delete` arm of
    /// `fold_file_done`: "written only in a Recover's report".
    #[test]
    fn only_a_recover_names_a_photo_to_land_on() {
        let app = app_code();
        for callback in ["move_rejects", "undo_move"] {
            let code = handler(&app, callback);
            assert!(!code.contains("current") && !code.contains("landing_name"), "{callback} captures no position");
        }
        let fold = block(&app, "fn fold_file_done(");
        let r = rows(fold);
        let names: Vec<usize> = (0..r.len()).filter(|&i| r[i].contains("landing_name")).collect();
        assert!(!names.is_empty(), "a Recover's report names its photo");
        for i in names {
            let arm = (0..i).rev().find(|&j| r[j].contains("FileDone::") && r[j].contains("=>")).map_or("", |j| r[j]);
            assert!(arm.contains("FileDone::Recover"), "the landing's name is written only in a Recover's report, not `{}`", arm.trim());
        }
    }

    /// RULE R2 (the person's place): A RECOVER COUNTS FROM ITS PRESS, AND ONLY THE PERSON'S OWN MOVES COUNT. The
    /// Recover's press reads the navigation count before it hands it to the job (`press_recover(…, count, …)`), so a
    /// step the person takes while the job runs counts and the landing leaves them where they went. A landing
    /// (`apply_scan`) is Falcon's move and never counts. Every route of the person's own moves counts: an arrow, a jump
    /// (the strip, the grid), an undo showing the other half, leaving Compare, the other half, a photo sent to Compare,
    /// and the tick's held keys, scrub and wheel, counted after their steps. (Back from the assertions `photo_open.rs`'s
    /// tests lost: "the press reads the count", "a landing is Falcon's move, never the person's", "every route of the
    /// person's own navigation counts".) The jump and the shared "show the result" are closures the navigation feature
    /// builds and stores (`let prime_jump: Rc<dyn Fn(usize, Option<usize>)> = {` in `attach_prime_jump`, `let show_or_say: … = {` in
    /// `attach_show_or_say`); its accessors of the same names (`fn prime_jump(&self)`, `fn show_or_say(&self)`) only
    /// hand the stored closure out, and `named_block` passes over them, so the closures' bodies are what is read.
    ///
    /// FALSIFIER (run `cl10e-red1`): add `support::note_navigation(&nav_count);` after `apply_scan`'s `settle_landing`
    /// line: "a landing is Falcon's move". (Run `merge32-t-red`, 23 November 2026: in the frame pipeline move the line
    /// `comparison::frame(&frame, comparison::Step::Browse { … });` above `let browse_from = …`: "the tick's
    /// step_compare_browse_advance stands after it". Run `cl10f-red1`: in `navigation.rs` replace the jump closure's
    /// `support::note_navigation(&nav_pj);` with `let _ = &nav_pj;`: "prime_jump is the person's move". Run
    /// `cl10f-red2`, for the steps followed into `navigation.rs`: in the frame pipeline move the `if *cur_t.borrow() !=
    /// browse_from { shared.note_navigation(); }` block above `let wheel_block =
    /// navigation::frame_wheel(…)`: "the tick counts its steps after them".)
    #[test]
    fn a_recover_counts_from_its_press_and_only_the_persons_moves_count() {
        let app = app_code();
        let recover = handler(&app, "recover_delete");
        let presses = calls(std::slice::from_ref(&Src { rel: "on_recover_delete".into(), text: recover.clone() }), "press_recover", Call::Function);
        assert_eq!(presses.len(), 1, "the Recover presses once");
        let count = presses[0].args.split(',').nth(3).expect("the press hands on a count").trim().to_string();
        let read = pos(&recover, &format!("let {count} = "), "the Recover reads its count");
        assert!(recover[read..].lines().next().unwrap_or("").contains(".get()"), "the count is read from the counter: `{count}`");
        assert!(read < pos(&recover, "press_recover(", "the Recover"), "the count is read at the press, before the job");
        assert!(!named_block(&app, "apply_scan").contains("note_navigation("), "a landing is Falcon's move, never the person's");
        for callback in ["navigate", "toggle_compare", "compare_set_active", "sel_to_compare"] {
            assert!(handler(&app, callback).contains("note_navigation("), "{callback} is the person's move: it counts");
        }
        for name in ["prime_jump", "show_or_say"] {
            assert!(named_block(&app, name).contains("note_navigation("), "{name} is the person's move: it counts");
        }
        let mut start = rows_with(&app, "let browse_from = ");
        assert_eq!(start.len(), 1, "the tick notes where the person was before its own steps");
        let from = start.remove(0);
        // Each advance runs in a step a feature runs for the frame (Compare's wheel in `comparison::Step::Browse`, the
        // held keys' scrub in `navigation::frame_scrub`, the wheel in `navigation::frame_wheel`) or in the frame itself;
        // `runs_before` reads each one's place where the frame asks for it.
        let steps: Vec<_> = ["step_compare_browse_advance", "step_scrub_advance", "step_wheel_advance"].into_iter().map(|name| (name, the_call(&app, name))).collect();
        for (name, step) in &steps {
            assert_eq!(runs_before(&app, from.clone(), step.clone()), Some(true), "{}: the tick's {name} stands after it", from.0);
        }
        // The count stands in the frame's own function, beside `browse_from`, after every advance.
        let counted = rows_with(&app, "note_navigation(").into_iter().filter(|row| row.0 == from.0 && function_of(&row.1, row.2) == function_of(&from.1, from.2));
        let counted: Vec<_> = counted.filter(|row| row.2 > from.2 && steps.iter().all(|(_, step)| runs_before(&app, step.clone(), row.clone()) == Some(true))).collect();
        assert!(!counted.is_empty(), "{}: the tick counts its steps after them, in the same function", from.0);
    }

    /// RULE R7 (the owner: Del, Ctrl+Z, then Ctrl+Y does nothing) and R40: ONLY THE PERSON'S FILE PRESSES END THE REDO
    /// BRANCH. A delete's press is noted in the tick's drain (`take_out`), for the dialog's and the key's arms alike,
    /// after the drain refuses a changed list and before the record is filed (not in the handler: the Mac's menu arm
    /// presses from inside a tick); Move rejected notes its press before its worker starts; the Delete handler, a
    /// Recover and an Undo move never note one (taking something back leaves the redo branch). (Moved here from
    /// `redo_is_empty_after_a_delete_and_a_move`, which cut `main.rs` by text, with what the move dropped from it: Move
    /// rejected's press and Undo move's.)
    ///
    /// FALSIFIER (run `cl10e-red1`): add `support::note_file_press(&state.undo_stack);` to `undo_move` in `transfers.rs`:
    /// "undo_move never ends the redo branch".
    #[test]
    fn only_the_persons_file_presses_end_the_redo_branch() {
        let app = app_code();
        let drain = named_block(&app, "take_out");
        let noted = pos(&drain, "note_file_press(", "the delete's drain notes the press");
        assert!(pos(&drain, ".gen != ", "the drain refuses a changed list") < noted, "the drain notes the press after its refusal");
        assert!(noted < pos(&drain, "press_delete(", "the drain files the record"), "and before the record");
        let moving = handler(&app, "move_rejects");
        assert!(pos(&moving, "note_file_press(", "Move rejected notes its press") < pos(&moving, "std::thread::spawn(", "Move rejected's worker"), "before its worker starts");
        for callback in ["delete_recycle", "recover_delete", "undo_move"] {
            assert!(!handler(&app, callback).contains("note_file_press("), "{callback} never ends the redo branch");
        }
    }

    /// RULE R40 (the Delete round's press): A DELETE GOES THROUGH THE ONE DRAIN, IN ITS SAFE ORDER. The Delete
    /// handler only stashes the press: it never files a record, draws a stamp, queues a job or flushes. The tick's drain
    /// (`take_out`) is the one place that files a delete's record (`press_delete`): it builds the list that is left
    /// (`take_out_scan`), takes Compare's seats from it, files the record, lands (`apply_scan`, with its flush) and only
    /// then queues the job, so the job's barrier covers that flush; it lands by the sort applied, not the menu's. The tick
    /// takes a stashed press first of all, before the jobs' reports and before a Move's reread. (Moved here from
    /// `the_handler_stashes_and_the_tick_takes_it_out` and `star_del_undo_undo_ends_unstarred_on_that_photo`, which cut
    /// `main.rs` by text, with `del_in_compare_is_wired_to_the_active_half`'s seats.) The tick's three may each stand in
    /// the frame or in a step a feature runs for it (today the stash's take is `delete_recover::Step::Press`, the
    /// reports' take `delete_recover::Step::Completions`, the fold `transfers::Step::FoldMove`): `runs_before` follows
    /// each out to the rows of the frame that ask for it and reads the order in the innermost function that holds both.
    ///
    /// FALSIFIER (run `cl10e-red1`): in the drain swap the lines `apply_scan(done);` and `file_queue.push(job, None);`:
    /// "the drain's order". (Run `cl10f-red1`, for the tick's order: in the frame pipeline move the line
    /// `delete_recover::frame(&frame, delete_recover::Step::Press { … });` below the call to
    /// `folder_opening::Step::QueueRequest`: "the stash first".)
    #[test]
    fn a_delete_goes_through_the_one_drain_in_its_safe_order() {
        let app = app_code();
        let presses = calls(&app, "press_delete", Call::Function);
        let drain = named_block(&app, "take_out");
        assert!(presses.len() == 1 && drain.matches("press_delete(").count() == 1, "one place files a delete's record, the drain: {:?}", places(&presses));
        let stash = handler(&app, "delete_recycle");
        for never in ["press_delete(", "next_act_seq(", ".push(", "flush"] {
            assert!(!stash.contains(never), "the Delete handler only stashes the press: `{never}`");
        }
        let order = ["take_out_scan(", "seats_emptied(", "press_delete(", "apply_scan(", ".push(job"];
        let at: Vec<usize> = order.iter().map(|s| pos(&drain, s, "the drain")).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "the drain's order: {order:?} at {at:?}");
        assert!(!drain.contains("get_sort_method") && !drain.contains("get_sort_desc"), "the drain lands by the sort applied, not the menu's");
        // The frame's order, wherever each part stands: in the frame, or in the step a feature runs for it.
        let mut taken: Vec<_> = rows_with(&app, ".take()").into_iter().filter(|(_, r, i)| r[*i].contains("take_out_stash")).collect();
        assert_eq!(taken.len(), 1, "the tick takes the stash in one place");
        let mut reports = rows_with(&app, "take_results()");
        assert_eq!(reports.len(), 1, "the tick takes the jobs' reports in one place");
        let mut fold = rows_with(&app, "Step::FoldMove)");
        assert_eq!(fold.len(), 1, "the frame folds a Move's request in one place");
        let (taken, reports, fold) = (taken.remove(0), reports.remove(0), fold.remove(0));
        let at = |(f, _, i): &crate::test_source::Row| format!("{f}:{}", i + 1);
        let what = format!("the stash ({}), the reports ({}), the fold ({})", at(&taken), at(&reports), at(&fold));
        assert_eq!(runs_before(&app, taken, reports.clone()), Some(true), "the stash first, then the jobs' reports: {what}");
        assert_eq!(runs_before(&app, reports, fold), Some(true), "then a Move's reread: {what}");
    }

    /// RULE R8 and R2 (a landing keeps what the person did): A LANDING CARRIES THE LIVE REVIEW AND THE PARKED STEPS, AND
    /// A WAITING CTRL+Z RUNS RIGHT AFTER IT. `apply_scan` carries the live stars and marks over the new list by name
    /// (`carry_live_review_of`), gives a photo's parked undo steps back only after the carry has put the list's own state
    /// across (`carry.restore` before `return_parked_steps`), and in another folder lets Ctrl+Z speak afresh (`nudged =
    /// false`). The tick resumes a Ctrl+Z that waited for the landing after the reread's acceptance (`Step::ResumeUndo`
    /// after the `Acceptance::Land` arm), and a folder that could not be read holds nothing up (its `Acceptance::Failed`
    /// arm gives the steps back, `no_landing`). (Moved here from `star_del_undo_undo_ends_unstarred_on_that_photo`,
    /// `other_folder_press_speaks_once_and_forgets_nothing` and `the_handler_stashes_and_the_tick_takes_it_out`, which cut
    /// `main.rs` by text.)
    ///
    /// FALSIFIER (runs `cl10e-red1` and, restated to follow the acceptance and the resume wherever each stands,
    /// `cl10f-red2`): in the frame pipeline move `transfers::frame(&frame, transfers::Step::ResumeUndo);` above the call to
    /// `folder_opening::Step::AcceptReread`: "resumed after the landing".
    #[test]
    fn a_landing_carries_the_live_review_and_the_steps_and_resumes_a_waiting_ctrl_z() {
        let app = app_code();
        let apply = named_block(&app, "apply_scan");
        assert!(apply.contains("carry_live_review_of("), "a landing carries the live review over the new list by name");
        assert!(pos(&apply, "carry.restore(", "apply_scan") < pos(&apply, "return_parked_steps(", "apply_scan"), "the steps come back after the carry, so they address the same list");
        assert!(apply.contains("nudged = false"), "another folder lets Ctrl+Z speak afresh");
        // The acceptance (the reread folder's landing) and the resume may each stand in the frame or in a step a
        // feature runs for it; `runs_before` reads their order where the frame asks for them.
        let mut resume = rows_with(&app, "Step::ResumeUndo)");
        assert_eq!(resume.len(), 1, "the tick resumes a waiting Ctrl+Z in one place");
        let resume = resume.remove(0);
        let arm = |name: &str| -> Vec<crate::test_source::Row> { rows_with(&app, name).into_iter().filter(|(_, r, i)| r[*i].contains("=>")).collect() };
        let mut land = arm("Acceptance::Land(");
        assert_eq!(land.len(), 1, "the reread's acceptance lands in one place");
        let land = land.remove(0);
        assert_eq!(runs_before(&app, land.clone(), resume.clone()), Some(true), "{}: a waiting Ctrl+Z is resumed after the landing", resume.0);
        for accepted in rows_with(&app, "let accepted = ") {
            let between = runs_before(&app, land.clone(), accepted.clone()) == Some(true) && runs_before(&app, accepted.clone(), resume.clone()) == Some(true);
            assert!(!between, "{}: resumed after the landing, not before the acceptance", resume.0);
        }
        let same_match = |(f, r, i): &crate::test_source::Row| *f == land.0 && *i < land.2 && function_of(r, *i) == function_of(&land.1, land.2);
        let failed: Vec<_> = arm("Acceptance::Failed").into_iter().filter(same_match).collect();
        assert_eq!(failed.len(), 1, "{}: the acceptance's failure arm", land.0);
        assert!(failed[0].1[failed[0].2].contains("no_landing("), "{}: a folder that could not be read holds nothing up", land.0);
    }

    /// RULE R5, R6, R21, R25, R27 (the Delete round): EVERY DELETE DOOR ASKS ITS GATES BEFORE IT ACTS. The Delete key
    /// and a menu's Delete refuse what may not be deleted (`delete_key_allowed`) before their door; the key deletes the
    /// photo X and the stars act on (in Compare the focused half, `compare_cull_target`); a second press while one waits
    /// for the tick is ignored by the key, a menu's Delete and a selection's, and Ctrl+Z waits for it, before it chooses
    /// what to take back (the press has no record yet); a delete that goes at once is refused while another file
    /// operation runs; one photo opens the dialog when it cannot come back and goes at once only when it can
    /// (`route.asks()`); a selection goes at once only by `selection_goes_at_once`. (Moved here from
    /// `the_handler_stashes_and_the_tick_takes_it_out`, which cut `main.rs` by text, with what the move dropped from it,
    /// Ctrl+Z's wait, and the gates of `every_route_goes_at_once_or_asks_by_one_rule` and
    /// `del_in_compare_is_wired_to_the_active_half`, which step 1.0 removed.)
    ///
    /// FALSIFIER (run `cl10e-red1`): take `if take_out_ds.borrow().is_some() { return; }` out of `on_delete_shot`:
    /// "delete_shot ignores a second press".
    #[test]
    fn every_delete_door_asks_its_gates_before_it_acts() {
        let app = app_code();
        let stash = bound_to(&app, "take_out_stash");
        let gates = |s: &str, tail: &str| stash.iter().any(|n| s.starts_with(&format!("if {n}.borrow().is_some() {tail}")));
        for callback in ["delete_key", "delete_shot", "bulk_delete_ask"] {
            let (_, statements) = handled(&app, callback);
            assert!(statements.iter().any(|s| gates(s, "{ return; }")), "{callback} ignores a second press while one waits for the tick: {statements:#?}");
        }
        let (undo, statements) = handled(&app, "undo");
        assert!(statements.iter().any(|s| gates(s, "{")), "Ctrl+Z waits for a delete pressed since the last tick: {statements:#?}");
        let wait = stash.iter().filter_map(|n| undo.find(&format!("if {n}.borrow().is_some()"))).min().expect("found above");
        assert!(wait < pos(&undo, "live_undo_arm(", "Ctrl+Z"), "Ctrl+Z waits before it chooses what to take back");
        for callback in ["delete_key", "delete_shot"] {
            let code = handler(&app, callback);
            let door = code.rfind("delete_one").unwrap_or_else(|| panic!("{callback} deletes through the one door"));
            assert!(pos(&code, "delete_key_allowed(", callback) < door, "{callback} refuses what may not be deleted before its door");
        }
        let key = handler(&app, "delete_key");
        assert!(bound_to(&app, "cull_target").iter().any(|t| key.contains(&format!("{t}()"))), "the key deletes the photo X and the stars act on");
        assert!(named_block(&app, "cull_target").contains("compare_cull_target("), "in Compare, the focused half");
        let now = named_block(&app, "press_now");
        let r = rows(&now);
        let busy = r.iter().position(|l| l.trim_start().starts_with("if ") && l.contains(".load(Ordering::SeqCst)")).expect("a delete at once asks whether another file operation runs");
        let stashed = r.iter().position(|l| l.contains(".borrow_mut() = Some(")).expect("a delete at once stashes the press");
        assert!(busy < stashed && r[busy..stashed].iter().any(|l| l.contains("return;")), "a delete at once is refused while another file operation runs");
        let one = named_block(&app, "delete_one");
        let (asks, dialog, otherwise) = (pos(&one, ".asks() {", "one photo's door"), pos(&one, "open_delete_confirm(", "one photo's door"), pos(&one, "} else {", "one photo's door"));
        assert!(asks < dialog && dialog < otherwise && otherwise < one.rfind("press_now").expect("it can go at once"), "one photo opens the dialog when it cannot come back, and goes at once only when it can");
        let many = named_block(&app, "open_bulk_delete");
        assert!(pos(&many, "selection_goes_at_once(", "a selection") < many.rfind("press_now").expect("a selection can go at once"), "a selection goes at once only by the one rule");
    }

    /// RULE R21, R22, R23 (the owner: the dialog's words and the call "can't differ"): A DELETE'S AND AN EMPTY'S
    /// CONFIRM DO WHAT THEIR DIALOG SAID. The route (to the bin or for good) is decided when the dialog opens and stored
    /// beside it; the Delete's confirm asks the drive nothing again (no `delete_route`, no `drive_asks`, no cloud probe);
    /// Empty ./Rejected's confirm asks nothing again either and reads the choice its dialog stored (`empty_for_good`),
    /// which the dialog's opening sets. (Back from `the_words_and_the_call_are_decided_together` and
    /// `empty_rejected_decides_when_its_dialog_opens`, whose source checks step 1.0 removed.)
    ///
    /// FALSIFIER (run `cl10e-red1`): add `let _ = support::delete_route(false, &[]);` to the Delete's confirm handler
    /// (`on_delete_recycle`): "the Delete's confirm asks nothing again".
    #[test]
    fn a_deletes_and_an_emptys_confirm_do_what_their_dialog_said() {
        let app = app_code();
        let confirm = handler(&app, "delete_recycle");
        for again in ["delete_route(", "drive_asks", "file_is_cloud_placeholder"] {
            assert!(!confirm.contains(again), "the Delete's confirm asks nothing again: `{again}`");
        }
        let empty = handler(&app, "empty_rejected");
        assert!(!empty.contains("drive_asks"), "Empty's confirm asks nothing again");
        let chosen = bound_to(&app, "empty_for_good");
        assert!(chosen.iter().any(|n| empty.contains(&format!("{n}.get()"))), "Empty's confirm reads what its dialog chose");
        let ask = handler(&app, "empty_rejected_ask");
        assert!(chosen.iter().any(|n| ask.contains(&format!("{n}.set("))), "and the dialog's opening chose it");
    }

    /// RULE R21 (privacy; and "letters get reused"): A FOLDER'S DRIVE ANSWER IS LOGGED WITHOUT THE FOLDER'S NAME AND
    /// NEVER SAVED. The open's log line (`delete_asks_at_open`) names the drive's root and type, never the folder (a
    /// folder's name is private); and the settings have no field for the answer, because a drive letter can be another
    /// drive next time. (Back from `each_reread_says_what_the_drive_answered`, whose source checks step 1.0 removed.)
    ///
    /// FALSIFIER (run `cl10e-red1`): add `{}` with `dir.display()` to the first log line of `delete_asks_at_open`: "never
    /// names the folder".
    #[test]
    fn a_folders_drive_answer_is_logged_without_its_name_and_never_saved() {
        let app = app_code();
        let open = rows(block(&app, "fn delete_asks_at_open(")).join("\n");
        assert!(!open.contains(".display()"), "the open's log line never names the folder");
        let settings = block(&app, "pub(crate) struct Settings {");
        assert!(!settings.contains("delete_asks") && !settings.contains("drive_asks"), "the drive's answer is never saved");
    }

    /// RULE (the cloud rule: batch work never downloads; R2; N7): COMING BACK TO FALCON ASKS FOR THE FOLDER ON SCREEN
    /// AND READS NOTHING ITSELF. The return's ask (`ask_on_return`) only asks for the reread (whose own listing reads
    /// names, sizes and dates, never a cloud-only file's bytes): it opens, lists and reads no file. The tick asks it for
    /// the folder on screen, never `cur_dir`, and drops a reread whose folder is no longer on screen
    /// (`forget_unless(… still_on_screen …)`). (Back from `coming_back_asks_from_the_tick_and_lists_only` and
    /// `the_reread_runs_off_the_interface_thread`, whose source checks step 1.0 removed.)
    ///
    /// FALSIFIER (run `cl10e-red1`): add `let _ = std::fs::metadata(on_screen);` to `ask_on_return`: "reads nothing
    /// itself".
    #[test]
    fn coming_back_asks_for_the_folder_on_screen_and_reads_nothing() {
        let app = app_code();
        let ask = rows(block(&app, "fn ask_on_return(")).join("\n");
        for reads in ["std::fs", "scan_folder", "spawn", "File::", "read_dir", "metadata"] {
            assert!(!ask.contains(reads), "the return's ask reads nothing itself: `{reads}`");
        }
        let asks = calls(&app, "ask_on_return", Call::Function);
        assert!(!asks.is_empty() && asks.iter().all(|s| !s.args.contains("cur_dir")), "the tick asks for the folder on screen: {:?}", places(&asks));
        let guards = calls(&app, "forget_unless", Call::Method);
        assert!(!guards.is_empty() && guards.iter().all(|s| s.args.contains("still_on_screen(")), "a reread of a folder no longer on screen is dropped: {:?}", places(&guards));
    }

    /// RULE (FIX A2; R2): A RECOVER AND AN UNDO MOVE REFUSE ANOTHER FOLDER BEFORE THEY PRESS. The files go back to the
    /// record's folder, so the Recover's handler asks `recover_offer_live` (the record's folder against the folder on
    /// screen) and the Undo move's asks `move_live`, each before its press; the refusal returns without pressing.
    /// (Back from `other_folder_press_speaks_once_and_forgets_nothing`, which cut `main.rs` by text, and
    /// `two_moves_two_undos`, whose check the move dropped.)
    ///
    /// FALSIFIER (run `cl10e-red1`): take the `return;` out of the `move_live` refusal in `undo_move` (`transfers.rs`):
    /// "another folder's record is refused".
    #[test]
    fn a_recover_and_an_undo_move_refuse_another_folder_before_they_press() {
        let app = app_code();
        for (callback, gate, press) in [("recover_delete", "recover_offer_live(", "press_recover("), ("undo_move", "move_live(", "press_undo_move(")] {
            let code = handler(&app, callback);
            let at = pos(&code, gate, callback);
            let refusal = block_from(&code, code[..at].rfind("if ").expect("the gate is an `if`"));
            assert!(refusal.contains("return;") && !refusal.contains(press), "{callback}: another folder's record is refused, and nothing is pressed:\n{refusal}");
            assert!(at < pos(&code, press, callback), "{callback}: asked before the press");
        }
    }

    /// RULE R44: A MOVE'S WORKER POSTS ITS PAIRS BEFORE IT ASKS FOR THE REREAD, AND THE FOLD PARKS THEIR STEPS. Move
    /// rejected's worker hands the moved pairs to the tick (the move slot) before it asks for the reread (the reload
    /// request), so the tick folds the move while the list still holds the moved photos; the fold (`fold_move`) parks
    /// the moved photos' undo steps into the move's record (`park_steps` before `push_move`). (Moved here from
    /// `transfers_tests.rs`'s `the_move_worker_posts_its_pairs_before_the_reread_request`, which cut `transfers.rs` by
    /// text, with `two_moves_two_undos`'s fold, which the move dropped.)
    ///
    /// FALSIFIER (run `cl10e-red1`): in `move_rejects` (`transfers.rs`) move the `*rl.lock()…` line above the `if
    /// !moves.is_empty()` block: "the worker posts its pairs before it asks for the reread".
    #[test]
    fn a_moves_worker_posts_its_pairs_before_the_reread_and_the_fold_parks_their_steps() {
        let app = app_code();
        let moving = handler(&app, "move_rejects");
        let write = |field: &str| -> usize {
            bound_to(&app, field).iter().filter_map(|n| moving.find(&format!("*{n}.lock()"))).min().unwrap_or_else(|| panic!("Move rejected's worker writes `{field}`"))
        };
        assert!(write(".move_slot") < write(".reload_req"), "the worker posts its pairs before it asks for the reread");
        let fold = named_block(&app, "fold_move");
        assert!(pos(&fold, "park_steps(", "the fold") < pos(&fold, "push_move(", "the fold"), "the fold parks the moved photos' steps into the move's record");
    }

    /// The two callbacks are wired to the full window. Their workers must supply the same origin on
    /// success and on panic, even if another folder is on screen when the card is raised.
    #[test]
    fn late_transfer_workers_post_their_own_folders() {
        let app = app_code();
        for callback in ["copy_picks", "move_rejects"] {
            let code = handler(&app, callback);
            assert!(code.contains("origin: Some(dir.clone())"), "{callback} guard takes the worker's folder");
            assert!(code.contains("Some(dir)"), "{callback} result takes the worker's folder");
        }
    }

    /// RULE (fix round 1, CS-26): THE SIDE FILES TRAVEL AFTER THE PENDING STAR WRITES. Copy picks and Move rejected
    /// queue the pending star writes (`sync_xmp_ratings`) before their worker starts, and the worker waits for them
    /// (`writer_barrier_for`) before it carries anything (`export_marked`, or Copy picks' `export_marked_counted`, which
    /// also counts its progress card), so a carried sidecar holds the latest star
    /// and no write lands at the old path. R48 stands beside it: a Move's line and an Undo move's are judged by
    /// `OpSeverity::of_result` (only a failed photo is an error). (Moved here from `transfers_tests.rs`'s
    /// `the_side_files_travel_after_the_pending_star_writes`, which cut `transfers.rs` and `file_queue.rs` by text.)
    ///
    /// FALSIFIER (run `cl10e-red1`): delete the `support::writer_barrier_for(…)` line of `copy_picks`: "the worker waits
    /// for the star writes".
    #[test]
    fn the_side_files_travel_after_the_pending_star_writes() {
        let app = app_code();
        for callback in ["copy_picks", "move_rejects"] {
            let code = handler(&app, callback);
            let spawn = pos(&code, "std::thread::spawn(", callback);
            assert!(pos(&code, "sync_xmp_ratings(", callback) < spawn, "{callback}: the pending stars are queued before the worker starts");
            let worker = &code[spawn..];
            let carried = pos(worker, "export_marked", callback);
            assert!(worker.find("writer_barrier_for(").is_some_and(|w| w < carried), "{callback}: the worker waits for the star writes before it carries anything");
        }
        assert!(handler(&app, "move_rejects").contains("OpSeverity::of_result("), "R48: a Move's line is an error only for a failed photo");
        assert!(block(&app, "fn run_undo_move(").contains("OpSeverity::of_result("), "and so is an Undo move's");
    }

    /// RULE (the owner, 6 December 2026: "when doing copy picks there's no progress bar like export, add it"): THE PHOTO
    /// VIEW'S COPY PICKS SHOWS EXPORT'S PROGRESS CARD. Its handler names the card's title and starts the card
    /// (`ExportProgress::begin_copy`) before its worker starts; the worker holds the card's `RunGuard` and counts on it
    /// (`export_marked_counted(…, Some(&progress))`, whose count `file_transfer_tests.rs` runs). The handler is a window
    /// callback the rig cannot install; the Library's Copy picks is run whole in `library_files/tests.rs`.
    ///
    /// FALSIFIER (run red): `copy_picks` (`transfers.rs`) without its `state.progress.begin_copy(total);` line: "the card
    /// starts".
    #[test]
    fn the_photo_view_s_copy_picks_shows_the_progress_card() {
        let app = app_code();
        let code = handler(&app, "copy_picks");
        let spawn = pos(&code, "std::thread::spawn(", "copy_picks");
        assert!(pos(&code, "set_web_progress_run_title(", "the card's title") < spawn, "the card's title is named before the worker starts");
        assert!(pos(&code, "begin_copy(", "the card starts") < spawn, "the card starts before the worker");
        let worker = &code[spawn..];
        assert!(worker.contains("RunGuard("), "the worker's end ends the card");
        assert!(worker.contains("Some(&progress)"), "the worker counts on the card");
    }

    /// RULE (the cloud rule): EVERY EXPORT ASKS THE CLOUD QUESTION BEFORE IT DOWNLOADS. Export for web and its
    /// collision dialog's Skip existing and Overwrite go through `ask_cloud`, which counts the cloud-only photos with
    /// the real probe (`file_is_cloud_placeholder`); the run (`launch_web`) starts only there, when nothing would
    /// download (nothing agreed, `HashSet::new()`), or from the cloud question's Download and export. (Moved here from
    /// `transfers_tests.rs`'s `each_export_path_asks_before_downloading`, which counted quoted lines of `transfers.rs`.)
    ///
    /// FALSIFIER (run `cl10e-red1`): in `export_web` (`transfers.rs`) call `launch_web(awz, shared, pending,
    /// support::WebCollide::NotAsked, HashSet::new());` in place of `ask_cloud(…)`: "Export for web asks the cloud
    /// question".
    #[test]
    fn every_export_asks_the_cloud_question_before_it_downloads() {
        let app = app_code();
        for callback in ["export_web", "export_collide_skip", "export_collide_overwrite"] {
            assert!(handler(&app, callback).contains("ask_cloud("), "{callback}: Export for web asks the cloud question");
        }
        let ask = rows(block(&app, "fn ask_cloud(")).join("\n");
        assert!(ask.contains("file_is_cloud_placeholder"), "the question counts with the real probe");
        let agreed = handler(&app, "export_cloud_go");
        let runs = calls(&app, "launch_web", Call::Function);
        assert_eq!(runs.len(), ask.matches("launch_web(").count() + agreed.matches("launch_web(").count(), "the run starts only where the question was asked: {:?}", places(&runs));
        let unasked = calls(std::slice::from_ref(&Src { rel: "ask_cloud".into(), text: ask.clone() }), "launch_web", Call::Function);
        assert!(!unasked.is_empty() && unasked.iter().all(|s| s.args.contains("HashSet::new()")), "the question's own run downloads nothing: nothing was agreed");
    }
}

/// RULE: A COMMENT THAT SENDS A READER TO `tick.rs` NAMES SOMETHING `tick.rs` HAS. The per-frame steps live in their
/// features' files; `tick.rs` keeps what they share (its header lists it) and re-exports a few names. A comment in the
/// app's Rust or Slint sources that names a path under `tick` (`tick::<name>`) or says "`<name>` (tick.rs)" must name
/// an item `tick.rs` declares or re-exports, read from `tick.rs` itself, so a reader is never sent to a file that does
/// not have the thing. There is no exemption for history: a comment that says where a thing used to be names the file
/// it is in now, or leaves the place out.
///
/// Why no behaviour test: a comment compiles whatever it names; only reading the comments beside `tick.rs`'s own
/// lists holds it.
///
/// FALSIFIER (run `cl32z-red1`): in `blue_edge.rs`'s header, name `step_blue_edge` under `tick` again in place of
/// `delete_recover`: "a comment names `step_blue_edge` under tick, which tick.rs neither declares nor re-exports".
#[test]
fn every_comment_that_sends_a_reader_to_tick_names_what_tick_has() {
    let rust = rust_sources();
    let tick = &module(&rust, "src/tick.rs").text;
    let ident = |s: &str| -> String { s.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect() };
    let mut has: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut lines = tick.lines();
    while let Some(line) = lines.next() {
        let item = line.trim_start().trim_start_matches("pub(crate) ").trim_start_matches("pub ");
        for kw in ["fn ", "struct ", "enum ", "type ", "const ", "static ", "trait ", "mod "] {
            if let Some(rest) = item.strip_prefix(kw) {
                has.insert(ident(rest));
            }
        }
        if let Some(rest) = item.strip_prefix("use ") {
            let mut stmt = rest.to_string();
            while !stmt.contains(';') {
                stmt.push_str(lines.next().expect("a use statement ends with `;`"));
            }
            let stmt = stmt.split(';').next().unwrap_or_default();
            let (path, group) = stmt.split_once('{').map_or((stmt, ""), |(p, g)| (p, g.trim_end_matches('}')));
            let names: Vec<&str> = if group.is_empty() { vec![path.rsplit("::").next().unwrap_or_default()] } else { group.split(',').collect() };
            for name in names {
                let visible = name.rsplit(" as ").next().unwrap_or_default().trim();
                if !visible.is_empty() && visible != "*" && visible != "self" {
                    has.insert(ident(visible.rsplit("::").next().unwrap_or_default()));
                }
            }
        }
    }
    assert!(["FastCache", "send_or_rollback", "drain_dims", "NotifEntry"].iter().all(|n| has.contains(*n)), "the parse must find tick.rs's items and re-exports: {has:?}");
    let mut wrong = Vec::new();
    let slint = crate::test_source::slint_sources();
    for src in rust.iter().chain(slint.iter()) {
        for (i, line) in src.text.lines().enumerate() {
            let Some(at) = line.find("//") else { continue };
            let comment = &line[at..];
            let mut named = Vec::new();
            for (pos, _) in comment.match_indices("tick::") {
                let before = comment[..pos].chars().next_back();
                if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                    continue;
                }
                named.push(ident(&comment[pos + "tick::".len()..]));
            }
            for (pos, _) in comment.match_indices("` (tick.rs)") {
                if let Some(open) = comment[..pos].rfind('`') {
                    named.push(ident(&comment[open + 1..pos]));
                }
            }
            for name in named.into_iter().filter(|n| !n.is_empty() && !has.contains(n)) {
                wrong.push(format!("{}:{}: a comment names `{name}` under tick, which tick.rs neither declares nor re-exports", src.rel, i + 1));
            }
        }
    }
    assert!(wrong.is_empty(), "every comment that names tick names what tick.rs has:\n{}", wrong.join("\n"));
}

// ── THE ULTRAFAST CONTROLS' WIRING WHERE NO ROW RUNS IT (Codex review 207, 7 December 2026). The rows of
// `ultrafast_ui_tests.rs` run what a test can reach; these three places stand in code only the app runs: the developer
// overlay's frame and the start (`main()`, which builds the window's whole shared state, `window_state::Shared`, with no
// constructor a test can call) and the glass's frame on the window's graphics device (`glass_trial::Glass`'s frame step,
// which needs the window's renderer and its real backdrop).
mod ultrafast_wiring {
    use crate::test_source::{app_code, calls, function_of, places, rows, Call, Site};

    /// RULE: the developer overlay's word for what browsing decodes reads the window's Ultrafast: every call of
    /// `about::hud_scrub_mode` is given `get_ultrafast()` as its second argument, and the overlay makes one.
    ///
    /// Why no behaviour test: the overlay's line is composed in its frame step (`about::frame`), which takes the window's
    /// whole shared state.
    ///
    /// FALSIFIER: `hud_scrub_mode(app.get_quality_super() != 0, false)` in `about::frame`.
    #[test]
    fn the_overlay_s_scrub_word_reads_the_window_s_ultrafast() {
        let app = app_code();
        let sites = calls(&app, "hud_scrub_mode", Call::Function);
        assert!(!sites.is_empty(), "the overlay names what browsing decodes");
        for s in &sites {
            let ultrafast = s.args.split(',').nth(1).unwrap_or_default();
            assert!(ultrafast.contains("get_ultrafast()"), "{}: the overlay's word is given `{}` for Ultrafast", s.at, ultrafast.trim());
        }
    }

    /// RULE: the start restores the saved Ultrafast with the Faster/Sharper choice: `apply_preview_settings(` is called by
    /// the function that loads the settings file at the start (`load_settings(`), with the settings it loaded.
    ///
    /// Why no behaviour test: the start is `main()`; the restore itself runs in `a_flip_of_the_switch_is_saved_and_restored`.
    ///
    /// FALSIFIER: delete `support::apply_preview_settings(&app, &settings);` from `main()`.
    #[test]
    fn the_start_restores_ultrafast_from_the_settings_it_loaded() {
        let app = app_code();
        // A call's file and its row's index in that file's rows.
        let at = |s: &Site| {
            let (file, line) = s.at.rsplit_once(':').expect("file:line");
            (file.to_string(), line.parse::<usize>().expect("a line number") - 1)
        };
        let function = |file: &str, i: usize| {
            let src = app.iter().find(|s| s.rel == file).expect("the call's file");
            function_of(&rows(&src.text), i)
        };
        let loads = calls(&app, "load_settings", Call::Function);
        assert_eq!(loads.len(), 1, "the start loads the settings file in one place: {:?}", places(&loads));
        let (file, i) = at(&loads[0]);
        let start = function(&file, i).expect("the load stands in a function");
        let restores = calls(&app, "apply_preview_settings", Call::Function);
        let at_start: Vec<&Site> = restores.iter().filter(|s| { let (f, j) = at(s); f == file && function(&f, j) == Some(start) }).collect();
        assert_eq!(at_start.len(), 1, "the start's function restores the preview settings once: {:?}", places(&restores));
        assert_eq!(at_start[0].args.split(',').nth(1).map(str::trim), Some("&settings"), "…from the settings it loaded");
    }

    /// RULE: each frame hands the big panels' blocks (the browse-speed panel's Ultrafast switch row's among them) to the
    /// glass that draws them: the glass's frame step calls `set_blocks(` with this frame's `big_blocks(`.
    ///
    /// Why no behaviour test: the frame step runs on the window's graphics device with its real backdrop; the blocks it
    /// hands on run in `the_panels_ultrafast_switch_stands_in_its_block_as_a_settings_switch_does`.
    ///
    /// FALSIFIER: delete `b.set_blocks(&big_blocks(app, &tiles), scene.scale);` from the glass's frame step.
    #[test]
    fn each_frame_hands_the_big_panels_blocks_to_the_glass() {
        let app = app_code();
        let handed = calls(&app, "set_blocks", Call::Method);
        assert!(handed.iter().any(|s| s.args.contains("big_blocks(")), "the frame hands this frame's blocks to the glass: {:?}", places(&handed));
    }
}
