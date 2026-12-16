//! EXPORT FROM THE LIBRARY, THE INTERFACE (the brief LIBEXPORT, 27 November 2026). THE REFERENCE is the photo view's
//! export on one folder (`transfers.rs`: the sheet's Export, its collision and cloud questions, its run and its result
//! line; `export_editor.rs`: the sheet and its preview sample; `review_selection.rs`: the counts and words it reads).
//! The backend is `library_files::export` (Codex handoff 77); this file owns the run on the window thread, after the
//! model of a Library file job, `library_rotations.rs`. Nothing here draws.
//!
//! - **The set** ([`members`]): the LIBRARY panel's list of the open tab (`RollView::review_set`: the shown snapshot's
//!   ranks, the tab and its star number), minus rejected photos unless the sheet's switch includes them; nothing on the
//!   Rejects tab. The photo view's rule (`support::out_export_target_list`), over the Library's review list.
//! - **The facts** ([`publish`], at each tick while the Library is shown): the Review panel's Export count
//!   (`lib-count-out-col1`), the sheet's sentence and description for each place (`lib-out-sentence-one` / `-each`,
//!   `lib-out-description-one` / `-each`), its rejected and RAW-only rows' counts and words, and whether the two places
//!   of the switch "EXPORT TO" differ for this set (`lib-export-split`; they are the same place only when every photo
//!   lies directly in the Library's top folder). The switch itself is shown at every export over the Library (DECISIONS
//!   LB21, LQ9: "ask each time"). Counted again only when the panel's list is made
//!   again (`Review::relists`), the tab, the rejected-photos switch or the preset's format changed: never per frame.
//! - **The place** (`lib-export-dest`, the switch): 0 the one export folder in the top folder, 1 the export folder of
//!   each photo's own folder. Kept in the window's property until Falcon closes; each start begins with the one export
//!   folder (the owner, 27 November 2026: "as Copy picks"). A set whose two places are one goes into the top folder's
//!   own export folder, the same place either choice names, through the each-folder destination.
//! - **The run** ([`go`] from the sheet's Export, `library-export-go`; [`step`] at each tick; [`answered`] from the
//!   confirm dialog's dispatcher, `library-export-answer`), in the engine's order (Codex handoff 77): the set pinned as
//!   a `FileSelection` with the sheet's recipe (`transfers::sheet_recipe`, the photo view's watermark guard) →
//!   `prepare_export` on a count worker → the collision question (kind 8) with the numbers over every destination
//!   folder → `scan_cloud` on a count worker → the cloud question (kind 9, "Download and export" with the count) →
//!   `FileActions::export_selection` (it takes the ONE busy flag the close, the quit and the save sequence read) → the
//!   progress card (the installed `ExportProgress`, the photo view's card and its Cancel) → `take_export_result`. A list
//!   that changed under a count or a submission is counted again and asked again (the Library's file jobs' rule,
//!   `library_rotations.rs`), but only a new listing of what the press was made over ([`Over`]: the roll's session, the
//!   panel's tab and its star number): when the Library was opened again (another folder, or the same one anew), the
//!   tab or the star number changed since the press, the run is dropped (nothing exported, nothing asked; one log line),
//!   so a recount never exports a set nobody pressed Export over. A Cancel at either question drops the plan and returns
//!   to the sheet, as the photo view's.
//! - **The result** ([`finished`]): one line through the file operations' result channel (`transfers.result`), kind 2
//!   with the folder whose export folder "Show" opens: the top folder for the one export folder; for each folder's own,
//!   the FIRST folder (in the Library's order) when its export folder is there after the run, else the first whose export
//!   folder received files (the owner, 27 November 2026: "first folder's"); no "Show" when no such export folder is
//!   there (`operation_notices::export_show_origin`, the photo view's rule too). The line says how many folders received
//!   files. The result's destination changes
//!   (`ExportResult::take_in_for`) then tell the current walk which new folders to list. This works with the roll
//!   shown or parked behind the photo view. If the changes need a fresh walk, it keeps the person's place and
//!   waits until the Library is shown on that folder ([`take_in_new_files`], [`take_in_wanted`]).
//! - **Quitting**: the run is the engine's worker on the shared quit latch; the save sequence's file-operation step waits
//!   for the busy flag as for the photo view's export, and the shutdown flush covers its export record (handoff 77).
use crate::library_files::{
    self,
    export::{ExportCloud, ExportDestination, ExportPlan, ExportReady, ExportRecipe, ExportResult, ExportTakeIn},
    FileActions, SubmitError,
};
use crate::roll_model::FileSelection;
use crate::roll_model::RollSnapshot;
use crate::support::WebCollide;
use crate::transfers::SheetRecipe;
use crate::*;
use std::sync::mpsc;

#[path = "library_export_words.rs"]
pub(crate) mod words;

/// The reject mark in the Library's review list (`ReviewList::value`: the stars in the low three bits, 8 the flag, 16
/// the reject).
const REJECT: u8 = 16;

/// What the published facts were counted from: the panel's list (its making), the tab, the rejected-photos switch as
/// counted, the preset's format.
type FactsKey = (u64, i32, bool, i32);

/// The Library's export between ticks (kept in `transfers::State`).
#[derive(Default)]
pub(crate) struct State {
    facts: Cell<Option<FactsKey>>,
    /// The run asked for, from the press to its result.
    run: RefCell<Option<Run>>,
    stage: RefCell<Stage>,
    /// One fallback for the top folder, shared by results and worker refusals ([`take_in_wanted`]).
    walk: RefCell<Option<PathBuf>>,
    walk_outputs: RefCell<Vec<crate::roll_model::arrivals::OwnOutputs>>,
}

/// What a press was made over: the roll's session (`RollView::session_identity`), the panel's tab and its star number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Over {
    session: Option<usize>,
    tab: i32,
    star: i32,
}

impl Over {
    /// What differs between the press's and `now` (`None`: nothing).
    fn differs(&self, now: &Over) -> Option<&'static str> {
        if self.session != now.session {
            Some("the Library was opened again")
        } else if self.tab != now.tab {
            Some("the panel's tab changed")
        } else if self.star != now.star {
            Some("the star number changed")
        } else {
            None
        }
    }
}

/// Where a run stands.
#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    /// The set waits for the panel's list of the newest listing (a press before it was made, or a list that changed).
    Wanted,
    /// `prepare_export` on its count worker.
    Counting(mpsc::Receiver<Result<ExportPlan, SubmitError>>),
    /// The collision question is open over this plan.
    Collide(ExportPlan),
    /// `scan_cloud` on its count worker.
    Scanning(mpsc::Receiver<Result<ExportReady, SubmitError>>),
    /// The cloud question is open over this run.
    Cloud(ExportReady),
    /// The engine runs the export of this stamp.
    Running(u64),
}

/// One run as the press asked for it.
struct Run {
    recipe: SheetRecipe,
    auto_orient: bool,
    /// The tab the run was asked from (its noun in the words) and the rejected-photos switch as it stood.
    filt: i32,
    include_rejects: bool,
    /// The place chosen (the switch's), and whether the switch was shown (no switch: the top folder's own export
    /// folder, which is both places).
    dest: ExportDestination,
    split: bool,
    /// The collision question's answer.
    collide: WebCollide,
    /// The Library's top folder and the set's folders in the Library's order, and the set's photos, as last counted.
    top: PathBuf,
    folders: Vec<PathBuf>,
    count: usize,
    /// What the press was made over, and whether the run was counted again after a list that changed.
    over: Over,
    recounted: bool,
}

impl Run {
    /// The engine's recipe (a fresh one for each count: the plan owns it).
    fn recipe(&self) -> ExportRecipe {
        let r = &self.recipe;
        ExportRecipe {
            long: r.long,
            quality: r.quality,
            watermark: r.wm.as_ref().map(|w| falcon_decode::Watermark {
                rgba: w.rgba.clone(), w: w.w, h: w.h, scale: w.scale, opacity: w.opacity, pos_x: w.pos_x, pos_y: w.pos_y,
            }),
            auto_orient: self.auto_orient,
            suffix: r.suffix.clone(),
            format: r.fmt,
            raw_policy: r.raw_policy,
        }
    }
    /// The one export folder's words name the top folder; the each-folder words name none. They are the words of the
    /// one export folder chosen, and of a set with no switch (every photo directly in the top folder: its export folder
    /// is the one place; the owner, 27 November 2026: "the new wording's fine").
    fn one(&self) -> bool {
        self.dest == ExportDestination::Root || !self.split
    }
}

/// WHAT THE LIBRARY'S EXPORT READS AND WRITES OF THE WINDOW: the app's own pieces ([`with_window`]), or a row's.
pub(crate) struct Window<'a> {
    pub(crate) app: &'a MainWindow,
    pub(crate) state: &'a State,
    pub(crate) confirm: &'a confirm_dialog::State,
    pub(crate) roll: &'a RefCell<roll_view::RollView>,
    /// The Library's file actions (`library_files::actions`).
    pub(crate) actions: Option<Rc<FileActions>>,
    /// The engine's count (`library_files::export::prepare_export`; a row passes the engine's form with its own cloud
    /// check, `prepare_export_with_cloud`).
    pub(crate) prepare: Prepare,
    /// The sheet's recipe at the press (`transfers::sheet_recipe`: `None` when its watermark guard blocked the run).
    pub(crate) recipe: &'a dyn Fn() -> Option<SheetRecipe>,
    /// Auto-orient, as the photo view's run reads it.
    pub(crate) auto_orient: bool,
    /// The file operations' result channel (`transfers.result`).
    pub(crate) result: &'a Mutex<Option<support::OpResult>>,
    /// The app's short notification (`show_transient_toast`).
    pub(crate) say: &'a dyn Fn(&str),
}

/// The engine's count of a run: the pinned set, the recipe and the place.
pub(crate) type Prepare = fn(FileSelection, ExportRecipe, ExportDestination) -> Result<ExportPlan, SubmitError>;

/// The app's [`Window`], for the length of `act`.
fn with_window<R>(app: &MainWindow, shared: &Shared, act: impl FnOnce(&Window<'_>) -> R) -> R {
    let aw = app.as_weak();
    let recipe = || transfers::sheet_recipe(&aw, shared);
    let say = |text: &str| show_transient_toast(app, &shared.notices.toast_counts_unread, &shared.notices.toast_left, text, 10_000);
    act(&Window {
        app,
        state: &shared.transfers.library_export,
        confirm: &shared.confirm_dialog,
        roll: &shared.library.roll,
        actions: library_files::actions(),
        prepare: library_files::export::prepare_export,
        recipe: &recipe,
        auto_orient: shared.photos.auto_orient.load(Ordering::Relaxed),
        result: &shared.transfers.result,
        say: &say,
    })
}

/// The sheet's Export over the Library and the dispatcher's answers (once, where the window is wired).
pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let (aw, sh) = (app.as_weak(), shared.clone());
    app.on_library_export_go(move || {
        if let Some(a) = aw.upgrade() {
            with_window(&a, &sh, go);
        }
    });
    let (aw, sh) = (app.as_weak(), shared.clone());
    app.on_library_export_answer(move |code| {
        if let Some(a) = aw.upgrade() {
            with_window(&a, &sh, |w| answered(w, code));
        }
    });
}

/// The frame pipeline's step (after the roll's frame, which makes the panel's list).
pub(crate) fn frame(frame: &Frame<'_>) {
    with_window(frame.app, frame.shared, step);
}

/// The photos of the export: the panel's list `ranks` of `shown` (the tab `filt`), minus rejected photos unless
/// `include_rejects` (the photo view's rule, `support::out_export_target_list`), with how many of the list are rejected
/// (counted before they are left out, so the switch that brings them back stays shown).
pub(crate) fn members(shown: &RollSnapshot, ranks: &[usize], filt: i32, include_rejects: bool) -> (Vec<usize>, usize) {
    if !support::out_col1_targets(filt) {
        return (Vec::new(), 0);
    }
    let list = &shown.review_list;
    let rejected = |rank: usize| list.value(rank) & REJECT != 0;
    let n_rej = ranks.iter().filter(|&&rank| rejected(rank)).count();
    let set = if include_rejects || n_rej == 0 {
        ranks.to_vec()
    } else {
        ranks.iter().copied().filter(|&rank| !rejected(rank)).collect()
    };
    (set, n_rej)
}

/// The Library's top folder of `shown` (the walk's root: folder 0, with no parent).
pub(crate) fn top_folder(shown: &RollSnapshot) -> Option<&Arc<PathBuf>> {
    shown.folders.get(&0).filter(|node| node.parent.is_none()).map(|node| &node.path)
}

/// A folder's name as the words give it (its last part; a drive's root, which has none, as written).
pub(crate) fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The folders `set` lies in, each once, in the Library's order (the order of the ranks).
pub(crate) fn folders_of(shown: &RollSnapshot, set: &[usize]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &rank in set {
        let Some(key) = shown.order.photos.get(rank) else { continue };
        if seen.insert(key.folder) {
            if let Some(node) = shown.folders.get(&key.folder) {
                out.push(node.path.as_ref().clone());
            }
        }
    }
    out
}

/// Whether the two places differ for `set`: some photo lies outside the top folder itself.
pub(crate) fn split_of(shown: &RollSnapshot, set: &[usize]) -> bool {
    set.iter().any(|&rank| shown.order.photos.get(rank).is_some_and(|key| key.folder != 0))
}

/// What the Review panel's Export button and the sheet read over the Library, for one list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    /// The photos the export takes, the rejected photos of the list (before they are left out) and the RAW-only ones.
    pub(crate) count: usize,
    pub(crate) rejects: usize,
    pub(crate) raw_only: usize,
    /// The two places of the switch "EXPORT TO" differ for this set.
    pub(crate) split: bool,
    /// The title sentence and the description line for the one export folder and for each folder's own; the same
    /// (today's) when the two places are one.
    pub(crate) sentence_one: String,
    pub(crate) sentence_each: String,
    pub(crate) description_one: String,
    pub(crate) description_each: String,
}

/// The facts of the panel's list `ranks` of `shown` (the tab `filt`, the rejected-photos switch `include`, the
/// preset's format `format`).
pub(crate) fn facts(shown: &RollSnapshot, ranks: &[usize], filt: i32, include: bool, format: falcon_decode::WebFormat) -> Facts {
    let (set, rejects) = members(shown, ranks, filt, include);
    let count = set.len();
    let raw_only = set.iter().filter(|&&rank| {
        shown.order.photos.get(rank).and_then(|key| Some(shown.folders.get(&key.folder)?.record.raw_only(key.row as usize))) == Some(true)
    }).count();
    let split = split_of(shown, &set);
    let (sentence_one, sentence_each, description_one, description_each) = match top_folder(shown).filter(|_| split) {
        Some(top) => {
            let (top, folders) = (folder_name(top), folders_of(shown, &set).len());
            (
                words::sentence_one(filt, count, &top),
                words::sentence_each(filt, count, folders),
                words::description_one(filt, count, format, &top),
                words::description_each(filt, count, format),
            )
        }
        // One place: today's sentence and line.
        None => {
            let (sentence, description) = (support::out_web_sentence(filt, count), support::out_web_description(filt, count, format));
            (sentence.clone(), sentence, description.clone(), description)
        }
    };
    Facts { count, rejects, raw_only, split, sentence_one, sentence_each, description_one, description_each }
}

/// The facts the button and the sheet read ([`facts`]), counted again only when what they are counted from changed.
pub(crate) fn publish(w: &Window<'_>) {
    let app = w.app;
    if !app.get_library_mounted() {
        return;
    }
    let filt = app.get_filter_mode();
    let include = support::include_rejects_effective(app.get_export_open(), app.get_include_rejects(), filt);
    let fmt = app.get_out_format();
    let Ok(roll) = w.roll.try_borrow() else { return };
    let Some((shown, ranks, relists)) = roll.review_set() else {
        // No list of the Library's (the panel is closed, or its list waits for the newest listing): nothing to export.
        if w.state.facts.replace(None).is_some() || app.get_lib_count_out_col1() != 0 {
            app.set_lib_count_out_col1(0);
            app.set_lib_export_split(false);
        }
        return;
    };
    let key = (relists, filt, include, fmt);
    if w.state.facts.get() == Some(key) {
        return;
    }
    w.state.facts.set(Some(key));
    let f = facts(shown, ranks, filt, include, falcon_decode::WebFormat::from_index(fmt));
    app.set_lib_count_out_col1(count_i32(f.count));
    app.set_lib_export_split(f.split);
    app.set_lib_out_sentence_one(f.sentence_one.into());
    app.set_lib_out_sentence_each(f.sentence_each.into());
    app.set_lib_out_description_one(f.description_one.into());
    app.set_lib_out_description_each(f.description_each.into());
    app.set_lib_out_reject_count(count_i32(f.rejects));
    app.set_lib_out_include_label(support::include_rejects_label(f.rejects).into());
    app.set_lib_out_raw_only_count(count_i32(f.raw_only));
    app.set_lib_out_include_raw_label(support::include_raw_only_label(f.raw_only).into());
}

fn count_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// The sheet's Export over the Library: the run is asked for, and its set counted.
pub(crate) fn go(w: &Window<'_>) {
    let app = w.app;
    // The button's own gates, asked again at the press (a press can be one frame behind what it shows).
    if app.get_opening_photo() || app.get_sel_busy() || !matches!(*w.state.stage.borrow(), Stage::Idle) {
        return;
    }
    let Some(recipe) = (w.recipe)() else { return }; // the watermark guard said why
    let split = app.get_lib_export_split();
    let dest = if split && app.get_lib_export_dest() == 0 { ExportDestination::Root } else { ExportDestination::EachFolder };
    let Some(over) = over_now(w) else { return };
    *w.state.run.borrow_mut() = Some(Run {
        recipe,
        auto_orient: w.auto_orient,
        filt: over.tab,
        // The switch as it stood at the press (the sheet closes on the way here, and its closing does not reset it).
        include_rejects: app.get_include_rejects(),
        dest,
        split,
        collide: WebCollide::NotAsked,
        top: PathBuf::new(),
        folders: Vec::new(),
        count: 0,
        over,
        recounted: false,
    });
    log_event(&format!("library export: asked ({})", if dest == ExportDestination::Root { "one export folder" } else { "each folder's export folder" }));
    if !count(w) {
        *w.state.stage.borrow_mut() = Stage::Wanted;
    }
}

/// What the Library's panel stands on now (`None`: the roll cannot be read this moment).
fn over_now(w: &Window<'_>) -> Option<Over> {
    let session = w.roll.try_borrow().ok()?.session_identity();
    Some(Over { session, tab: w.app.get_filter_mode(), star: roll_view::RollView::review_star(w.app) })
}

/// Why the asked run no longer belongs to its press: the panel stands on another session, tab or star number than the
/// press was made over (`None`: the same, or no run).
fn moved_on(w: &Window<'_>) -> Option<&'static str> {
    let over = w.state.run.borrow().as_ref()?.over;
    over.differs(&over_now(w)?)
}

/// The run is dropped because the panel moved on since the press (said in the log; nothing exported, nothing asked).
fn drop_moved(w: &Window<'_>, why: &str) {
    drop_run(w, &format!("{why} since Export was pressed — dropped, nothing exported"));
}

/// A recounted run is asked about or submitted only while the panel stands on what its press was made over; else it is
/// dropped (true).
fn recount_moved_on(w: &Window<'_>) -> bool {
    if !w.state.run.borrow().as_ref().is_some_and(|run| run.recounted) {
        return false;
    }
    let Some(why) = moved_on(w) else { return false };
    drop_moved(w, why);
    true
}

/// Starts the count of the asked run over the panel's newest list (it sets the stage: counting, or idle when nothing
/// is left to export or the list is not made over what the press was). False: the list is not there yet (asked again on
/// the tick).
fn count(w: &Window<'_>) -> bool {
    let Ok(roll) = w.roll.try_borrow() else { return false };
    let Some((shown, ranks, _)) = roll.review_set() else { return false };
    let Some((filt, include, over)) = w.state.run.borrow().as_ref().map(|run| (run.filt, run.include_rejects, run.over)) else { return true };
    // The set is counted only over a list made over what the press was made over (the list's own session, tab and star
    // number): a list of another folder, tab or star number is not the one Export was pressed over.
    let made = roll.review_over().map(|(session, tab, star)| Over { session: Some(session), tab, star });
    if let Some(why) = made.and_then(|made| over.differs(&made)) {
        drop_moved(w, why);
        return true;
    }
    let (set, _) = members(shown, ranks, filt, include);
    if set.is_empty() {
        drop_run(w, "nothing to export");
        return true;
    }
    let Some(selection) = roll.file_selection_of(&set) else { return false };
    let prepare = w.prepare;
    let (recipe, dest) = {
        let mut run = w.state.run.borrow_mut();
        let Some(run) = run.as_mut() else { return true };
        run.top = top_folder(shown).map(|p| p.as_ref().clone()).unwrap_or_default();
        run.folders = folders_of(shown, &set);
        run.count = set.len();
        (run.recipe(), run.dest)
    };
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new().name("library-export-count".into()).spawn(move || {
        let _ = tx.send(prepare(selection, recipe, dest));
    });
    *w.state.stage.borrow_mut() = if spawned.is_ok() { Stage::Counting(rx) } else { Stage::Idle };
    true
}

/// The run is given up (said in the log).
fn drop_run(w: &Window<'_>, why: &str) {
    log_event(&format!("library export: {why}"));
    *w.state.stage.borrow_mut() = Stage::Idle;
    *w.state.run.borrow_mut() = None;
}

/// A refusal of the engine: a list that changed is counted again (and asked again) when the panel still stands on what
/// the press was made over, else the run is dropped; a busy file queue is said in the photo view's words; anything else
/// is logged.
fn refused(w: &Window<'_>, why: SubmitError) {
    match why {
        SubmitError::ListChanged { .. } => match moved_on(w) {
            Some(moved) => drop_moved(w, moved),
            None => {
                log_event("library export: the roll's list changed since the count — counting again");
                if let Some(run) = w.state.run.borrow_mut().as_mut() {
                    run.recounted = true;
                }
                *w.state.stage.borrow_mut() = Stage::Wanted;
            }
        },
        SubmitError::Busy => {
            if !w.app.get_sel_busy() {
                (w.say)(i18n::tr("Busy with another file operation — try again in a moment"));
            }
            drop_run(w, "another file operation runs — refused");
        }
        other => drop_run(w, &format!("refused ({other:?})")),
    }
}

/// The counted plan: the collision question when files the run would write exist, else the cloud count.
fn counted(w: &Window<'_>, plan: ExportPlan) {
    if recount_moved_on(w) {
        return; // the plan is let go with it
    }
    let numbers = plan.numbers();
    if numbers.collisions == 0 {
        scan(w, plan, WebCollide::NotAsked);
        return;
    }
    log_event(&format!("library export: {} of {} deliverable(s) already exist — asking", numbers.collisions, numbers.deliverables));
    let title = {
        let run = w.state.run.borrow();
        let one = run.as_ref().is_some_and(Run::one);
        let top = run.as_ref().map(|r| folder_name(&r.top)).unwrap_or_default();
        words::collide_title(numbers.collisions, numbers.deliverables, one.then_some(top.as_str()))
    };
    w.confirm.tell_library_collide(count_i32(numbers.collisions), title);
    *w.state.stage.borrow_mut() = Stage::Collide(plan);
    confirm_dialog::ask(w.app, w.confirm, confirm_dialog::ConfirmKind::ExportCollide);
}

/// The cloud count after the collision answer, on a count worker.
fn scan(w: &Window<'_>, plan: ExportPlan, collide: WebCollide) {
    if let Some(run) = w.state.run.borrow_mut().as_mut() {
        run.collide = collide;
    }
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new().name("library-export-cloud".into()).spawn(move || {
        let _ = tx.send(plan.scan_cloud(collide));
    });
    *w.state.stage.borrow_mut() = if spawned.is_ok() { Stage::Scanning(rx) } else { Stage::Idle };
}

/// The scanned run: the cloud question when photos would download first, else the run.
fn scanned(w: &Window<'_>, ready: ExportReady) {
    if recount_moved_on(w) {
        return;
    }
    let downloads = ready.numbers().downloads;
    if downloads == 0 {
        submit(w, ready, ExportCloud::Skip);
        return;
    }
    log_event(&format!("library export: {downloads} cloud-only photo(s) would be downloaded — asking"));
    w.confirm.tell_library_cloud(count_i32(downloads));
    *w.state.stage.borrow_mut() = Stage::Cloud(ready);
    confirm_dialog::ask(w.app, w.confirm, confirm_dialog::ConfirmKind::ExportCloud);
}

/// The run starts (the engine takes the busy flag; its refusals as [`refused`]).
fn submit(w: &Window<'_>, ready: ExportReady, cloud: ExportCloud) {
    let Some(actions) = w.actions.as_ref() else {
        drop_run(w, "no file actions installed");
        return;
    };
    match actions.export_selection(ready, cloud) {
        Ok(stamp) => {
            // The photo view's title for the set (`support::out_web_progress_title`): it names no folder.
            let title = w.state.run.borrow().as_ref()
                .map(|run| support::out_web_progress_title(run.filt, run.count)).unwrap_or_default();
            // The photo view's start (`transfers::launch_web`): the card's title captured, the start said, the buttons
            // greyed at once (the busy flag is re-read at each tick).
            w.app.set_web_progress_run_title(title.as_str().into());
            (w.say)(&tr_format!("{title}…", title = title));
            w.app.set_sel_busy(true);
            log_event(&format!("library export: started (stamp {stamp}, {})", if cloud == ExportCloud::Download { "downloads agreed" } else { "no downloads" }));
            *w.state.stage.borrow_mut() = Stage::Running(stamp);
        }
        Err(why) => refused(w, why),
    }
}

/// One tick: the facts, a waiting count, the counts' answers, the run's result and any fresh walk they need.
pub(crate) fn step(w: &Window<'_>) {
    publish(w);
    let stage = std::mem::take(&mut *w.state.stage.borrow_mut());
    match stage {
        Stage::Wanted if !w.app.get_library_mounted() => drop_run(w, "the Library was left before the count"),
        Stage::Wanted => {
            if !count(w) {
                *w.state.stage.borrow_mut() = Stage::Wanted;
            }
        }
        Stage::Counting(rx) => match rx.try_recv() {
            Ok(Ok(plan)) => counted(w, plan),
            Ok(Err(why)) => refused(w, why),
            Err(mpsc::TryRecvError::Empty) => *w.state.stage.borrow_mut() = Stage::Counting(rx),
            Err(mpsc::TryRecvError::Disconnected) => drop_run(w, "the count ended without an answer"),
        },
        Stage::Scanning(rx) => match rx.try_recv() {
            Ok(Ok(ready)) => scanned(w, ready),
            Ok(Err(why)) => refused(w, why),
            Err(mpsc::TryRecvError::Empty) => *w.state.stage.borrow_mut() = Stage::Scanning(rx),
            Err(mpsc::TryRecvError::Disconnected) => drop_run(w, "the cloud count ended without an answer"),
        },
        Stage::Running(stamp) => {
            let result = w.actions.as_ref().and_then(|a| a.take_export_result());
            match result {
                Some(result) if result.stamp == stamp => finished(w, &result),
                Some(other) => {
                    log_event(&format!("library export: a result of another run (stamp {}) — set aside", other.stamp));
                    *w.state.stage.borrow_mut() = Stage::Running(stamp);
                }
                None => *w.state.stage.borrow_mut() = Stage::Running(stamp),
            }
        }
        other => *w.state.stage.borrow_mut() = other,
    }
    take_in_wanted(w);
}

/// An answer to one of the Library's two questions (the dispatcher's number: 0 the collision question's Cancel, 1 its
/// Skip existing, 2 its Overwrite, 3 the cloud question's Cancel, 4 its Download and export).
pub(crate) fn answered(w: &Window<'_>, code: i32) {
    let stage = std::mem::take(&mut *w.state.stage.borrow_mut());
    // An answer that goes on with a recounted run: only while the panel stands on what the press was made over.
    if matches!((code, &stage), (1 | 2, Stage::Collide(_)) | (4, Stage::Cloud(_))) && recount_moved_on(w) {
        return;
    }
    match (code, stage) {
        (0, Stage::Collide(_)) => drop_run(w, "collision question — cancelled, nothing exported"),
        (1, Stage::Collide(plan)) => scan(w, plan, WebCollide::Skip),
        (2, Stage::Collide(plan)) => scan(w, plan, WebCollide::Overwrite),
        (3, Stage::Cloud(_)) => drop_run(w, "cloud question — cancelled, nothing exported or downloaded"),
        (4, Stage::Cloud(ready)) => submit(w, ready, ExportCloud::Download),
        (_, other) => *w.state.stage.borrow_mut() = other,
    }
}

/// The run's result: its line through the result channel, with the folder whose export folder "Show" opens; then the
/// listing work it asks for.
fn finished(w: &Window<'_>, result: &ExportResult) {
    let Some(run) = w.state.run.borrow_mut().take() else { return };
    let totals = result.totals;
    // The folder whose export folder "Show" opens (`operation_notices::export_show_origin`, the one rule the photo view's
    // export follows too): the top folder for the one export folder; else the FIRST folder of the set, in the Library's
    // order (the owner, 27 November 2026: "first folder's"), when its export folder is there after the run; when it is
    // not (none of its photos was written and it had no export folder), the first folder whose export folder received
    // files; none ("" — no "Show") when neither is there (every photo skipped before an export folder was made). The
    // words name the folder that received files when only one did (the first of the set when none did).
    let received = |dir: &PathBuf| result.destinations.iter().any(|d| d.parent() == Some(dir.as_path()));
    let first_received = run.folders.iter().find(|dir| received(dir));
    let receiving = first_received.or(run.folders.first()).cloned().unwrap_or_default();
    let origin = if run.one() {
        crate::operation_notices::export_show_origin(Some(&run.top), result.folders.values().any(|f| f.destination_held), None)
    } else {
        let first = run.folders.first();
        let first_there = first.and_then(|dir| result.folders.get(dir)).is_some_and(|f| f.destination_held);
        crate::operation_notices::export_show_origin(first.map(PathBuf::as_path), first_there, first_received.map(PathBuf::as_path))
    };
    let written = totals.exported;
    let line = if result.interrupted && totals.cancelled > 0 {
        words::stopped(written, totals.failed)
    } else {
        let head = if run.one() {
            words::done_one(run.filt, written, &folder_name(&run.top))
        } else {
            // The folders that received files (all of the set's when none did: the line then counts what was there).
            let folders = if result.destinations.is_empty() { run.folders.len() } else { result.destinations.len() };
            if folders == 1 {
                words::done_each_one_folder(run.filt, written, &folder_name(&receiving))
            } else {
                words::done_each(run.filt, written, folders)
            }
        };
        // The export folders that could not be made, in the Library's order: the top folder's for the one export folder
        // (every source folder reports it), else each source folder's own.
        let not_made: Vec<(String, String)> = if run.one() {
            result.folders.values().find_map(create_error).map(|e| (folder_name(&run.top), e)).into_iter().collect()
        } else {
            run.folders.iter().filter_map(|dir| Some((folder_name(dir), create_error(result.folders.get(dir)?)?))).collect()
        };
        format!(
            "{head}{}{}{}{}{}",
            words::clause_existing(totals.skipped_existing, run.collide == WebCollide::Skip),
            words::clause_raw_only(totals.skipped_raw_only),
            words::clause_cloud(totals.skipped_cloud),
            words::clause_failed(totals.failed),
            words::clause_not_made(&not_made),
        )
    };
    for (dir, folder) in &result.folders {
        if folder.folder_failure.is_some() || folder.manifest_failed || !folder.item_failures.is_empty() {
            log_event(&format!(
                "library export: {} — {:?}, items {:?}, record not saved: {}",
                dir.display(), folder.folder_failure, folder.item_failures, folder.manifest_failed
            ));
        }
    }
    log_event(&format!(
        "library export: {} — {} written, {} existing, {} RAW-only, {} cloud-only, {} failed, {} cancelled, into {} folder(s)",
        if result.interrupted { "stopped" } else { "done" }, totals.exported, totals.skipped_existing, totals.skipped_raw_only,
        totals.skipped_cloud, totals.failed, totals.cancelled, result.destinations.len()
    ));
    *w.result.lock().unwrap_or_else(|e| e.into_inner()) =
        Some((line, support::OpSeverity::from_err(totals.failed > 0), 2, Some(origin)));
    take_in_new_files(w, result);
}

/// The system's reason when a folder's export folder could not be made.
fn create_error(folder: &library_files::export::ExportFolderResult) -> Option<String> {
    match &folder.folder_failure {
        Some(library_files::export::ExportFolderFailure::Destination(support::WebFolderFailure::Create(error))) => Some(error.clone()),
        _ => None,
    }
}

/// The seam after a run: send new folders to the issuing walk, even if it is parked. A held folder
/// that needs another listing, or a take-in that cannot start, shares the fallback in [`take_in_wanted`].
fn take_in_new_files(w: &Window<'_>, result: &ExportResult) {
    let Ok(mut roll) = w.roll.try_borrow_mut() else { return };
    let Some(shown) = roll.shown_snapshot() else { return };
    let Some(root) = roll.folder() else { return };
    if w.state.walk.borrow().as_deref() == Some(&*root) {
        w.state.walk_outputs.borrow_mut().extend(result.outputs.clone());
        // This walk will start after the run has published all its files.
        return;
    }
    match result.take_in_for(&shown) {
        ExportTakeIn::Unchanged => return,
        ExportTakeIn::Folders(folders) if roll.take_in(&folders) => return,
        ExportTakeIn::Folders(_) | ExportTakeIn::Walk => {}
    }
    w.state.walk_outputs.borrow_mut().extend(result.outputs.clone());
    *w.state.walk.borrow_mut() = Some(root.to_path_buf());
}

/// Consume worker refusals and make one fallback after the result step. Let an export already writing
/// to this roll finish first, so the fresh walk covers both runs. A parked roll keeps the request until
/// the Library is shown again, when its return position is set and the top folder can be checked.
fn take_in_wanted(w: &Window<'_>) {
    let Ok(mut roll) = w.roll.try_borrow_mut() else { return };
    let live = roll.folder();
    if roll.take_in_needs_restart() {
        *w.state.walk.borrow_mut() = live.as_deref().map(Path::to_path_buf);
    }
    if !w.app.get_library_mounted() {
        return;
    }
    let mut walk = w.state.walk.borrow_mut();
    let Some(root) = walk.as_deref() else { return };
    if live.as_deref() != Some(root) {
        log_event(&format!("library export: the wanted fresh walk of {} dropped — the Library shows another folder", root.display()));
        walk.take();
        w.state.walk_outputs.borrow_mut().clear();
        return;
    }
    if matches!(*w.state.stage.borrow(), Stage::Running(_))
        && w.state.run.borrow().as_ref().is_some_and(|run| run.top == root)
    {
        return;
    }
    log_event(&format!("library export: a fresh walk of {} asked", root.display()));
    walk.take();
    drop(walk);
    roll.walk_again(w.app);
    w.state.walk_outputs.borrow_mut().clear();
}

/// The export sheet's preview sample over the Library (`export_editor.rs`): the first photo of the Library's set whose
/// file is on this device (asked fresh, metadata only, stopping at the first; the cloud-only round, owner answer 9:
/// opening the sheet must not download a photo the export has not asked about), else the outlined photo when its file
/// is on this device; else none.
pub(crate) fn sample_shot(roll: &roll_view::RollView, filt: i32, include_rejects: bool) -> Option<falcon_decode::Shot> {
    let local = |shot: &falcon_decode::Shot| {
        !support::read_file(shot, support::ReadTier::Thumb).is_some_and(|(_, p)| falcon_decode::file_is_cloud_placeholder(p))
    };
    let shot_at = |shown: &RollSnapshot, rank: usize| {
        let key = shown.order.photos.get(rank)?;
        let node = shown.folders.get(&key.folder)?;
        Some(node.record.shot(&node.path, key.row as usize))
    };
    let (shown, ranks, _) = roll.review_set()?;
    let (set, _) = members(shown, ranks, filt, include_rejects);
    set.iter().filter_map(|&rank| shot_at(shown, rank)).find(local)
        .or_else(|| roll.outlined_rank().and_then(|rank| shot_at(shown, rank)).filter(local))
}

#[cfg(test)]
impl State {
    /// Where the run stands, for the rows: its name.
    pub(crate) fn stage_name(&self) -> &'static str {
        match &*self.stage.borrow() {
            Stage::Idle => "idle",
            Stage::Wanted => "wanted",
            Stage::Counting(_) => "counting",
            Stage::Collide(_) => "collide",
            Stage::Scanning(_) => "scanning",
            Stage::Cloud(_) => "cloud",
            Stage::Running(_) => "running",
        }
    }
    /// The top folder of a pending fallback, for the rows.
    pub(crate) fn walk_wanted(&self) -> Option<PathBuf> {
        self.walk.borrow().clone()
    }
}
