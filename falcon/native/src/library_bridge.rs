//! Window wiring and timer phases for the Library's roll and title row.

use crate::*;

pub(crate) struct State {
    pub roll: Rc<RefCell<roll_view::RollView>>,
    pub neighbours: Rc<RefCell<folder_opening::folder_edges::Neighbours>>,
    pub overview: RefCell<crate::sort_overview::State>,
    /// What the Sort menu's folder overview was last given to draw (`sort_overview/panel.rs`).
    pub overview_panel: RefCell<crate::sort_overview::Panel>,
}

impl State {
    pub(crate) fn new(
        app: &MainWindow,
        upload_job_tx: &std::sync::mpsc::SyncSender<support::UploadJob>,
        output_gamut: &Arc<AtomicU32>,
        film: &Film,
        auto_orient: &Arc<AtomicBool>,
    ) -> Self {
        let roll = Rc::new(RefCell::new(roll_view::RollView::new(app, roll_picture::Gear::app(app, upload_job_tx.clone(), output_gamut.clone(), film.sources.clone(), auto_orient.clone()))));
        Self { roll, neighbours: Default::default(), overview: Default::default(), overview_panel: Default::default() }
    }

    pub(crate) fn wire_early(&self, app: &MainWindow, last_input: &Rc<Cell<Instant>>) {
        let roll = &self.roll;
        roll_view::RollView::wire_timeline(app, roll);
        roll_view::RollView::wire_groups(app, roll); // a click on a heading's hint expands or combines its group
        let cache_roll = roll.clone();
        support::date_cache_placement::wire_limits(app, move |limits| cache_roll.borrow().cache_limits(limits));
        let wheel_roll = roll.clone();
        inspection::wire_roll_size(app, last_input, roll.borrow().sizes.clone(), move |app, x, y| {
            wheel_roll.borrow_mut().hold_photo(app, Some((x.into(), y.into())));
        });
    }
}

pub(crate) fn wire_title(
    app: &MainWindow,
    shared: &Shared,
) {
    let tx = shared.folder_opening.picker().pick_tx.clone();
    let tcu = shared.notices.toast_counts_unread.clone();
    let left = shared.notices.toast_left.clone();
    let notif = shared.notices.pending.clone();
    crate::title_row::wire(app);
    crate::row_menu::wire(app);
    let (shots, current) = (shared.photos.shots.clone(), shared.photos.current.clone());
    wire_title_crumb(app, move |path| {
        let _ = tx.send((PickKind::OpenFolder, Some(path)));
    }, &shared.library.roll, move || {
        shots.lock().unwrap_or_else(|e| e.into_inner()).get(*current.borrow()).cloned()
    }, move |app, path| {
        crate::clipboard::copy_paths_with_feedback(app, &tcu, &left, &notif, path, 1);
    });
}

/// Ordinary folder opens keep the mounted view. Ancestor names in photo view go to wire_front_with_photo.
pub(crate) fn wire_title_crumb(app: &MainWindow, open: impl Fn(PathBuf) + 'static,
    roll: &Rc<RefCell<roll_view::RollView>>, photo: impl Fn() -> Option<Shot> + 'static,
    copy: impl Fn(&MainWindow, &str) + 'static) {
    let weak = app.as_weak();
    let roll = roll.clone();
    app.on_title_crumb(move |kind, path| {
        let Some(app) = weak.upgrade() else { return };
        if path.is_empty() { return; }
        if kind == 0 {
            log_event(&format!("title bar: open the folder {path}"));
            let path = PathBuf::from(path.as_str());
            if app.get_library_mounted() { roll.borrow_mut().opening_crumb(&path, &photo); }
            open(path);
        } else {
            copy(&app, path.as_str());
        }
    });
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let roll = &shared.library.roll;
    let review = &shared.photos.review;
    let shots = &shared.photos.shots;
    let current = &shared.photos.current;
    let notif_pending = &shared.notices.pending;
    let toast_counts_unread = &shared.notices.toast_counts_unread;
    let toast_left = &shared.notices.toast_left;
    // The Library's roll (PLAN-B3 step 6): its state, shared by the tick (the walk's arrivals, the position, the
    // anchor) and the frame hook below (the picture). Nothing runs unless it is mounted.
    roll_view::RollView::wire_review(roll, review, shots.clone());
    crate::folders_panel::wire(app); // the Folders panel's reveal button
    counter_order::wire(app, roll, {
        let (shots, current) = (shots.clone(), current.clone());
        move || shots.lock().unwrap_or_else(|e| e.into_inner()).index().id_at(*current.borrow())
    });
    let roll_opens = roll_open::wire(app, roll, Box::new(library_open::open_at_rank));
    roll_keys::wire(app, roll, roll_opens); // the roll's keys; Enter opens through the click's own way in
    roll_view::wire_marks(app, roll, notif_pending.clone()); // stage 5: the hover overlay's corner badges mark
    roll_view::wire_menu(app, roll, notif_pending.clone(), shared.context_menu_serial()); // stage 5: the photo menu on a roll tile
    roll_view::wire_view_rows(app, roll); // the title bar's Compare button while the Library is shown
    roll_view::wire_review_panel(app, roll, notif_pending.clone()); // stage 5: the Review panel's tiles over the Library
    // Stage 5, choosing (`roll_choice.rs`): the roll speaks through the photo view's own raisers; `roll-select-all`
    // (Ctrl+A) and `roll-clear-selection` (Ctrl+D, and the Review panel's × beside "Selected" and a click on its empty
    // space), each asking as `Asker::of_keys` inside `choose_all` / `choose_none`: the open panel while the panel is
    // shown over the Library (on Months and Years too: the owner's "All"), else the roll; Escape's ladder.
    roll_view::choice::set_voice(roll_view::choice::Voice {
        say: { let (tcu, tleft) = (toast_counts_unread.clone(), toast_left.clone()); Box::new(move |a: &MainWindow, t: &str, ms: i32| show_transient_toast(a, &tcu, &tleft, t, ms)) },
        ask: { let (tcu, tleft) = (toast_counts_unread.clone(), toast_left.clone()); Box::new(move |a: &MainWindow, t: &str| show_ask_toast(a, &tcu, &tleft, t)) },
    });
    // The bell's list only, with no card ("Select new / edited" answered while another card shows, `roll_select_new.rs`).
    roll_view::choice::set_note({ let pending = notif_pending.clone(); Box::new(move |_: &MainWindow, t: &str| crate::operation_notices::note_in_list(&pending, t)) });
    {
        let (aw, r) = (app.as_weak(), roll.clone());
        app.on_roll_select_all(move || { if let (Some(a), Ok(mut v)) = (aw.upgrade(), r.try_borrow_mut()) { v.choose_all(&a); } });
        let (aw, r) = (app.as_weak(), roll.clone());
        app.on_roll_clear_selection(move || { if let (Some(a), Ok(mut v)) = (aw.upgrade(), r.try_borrow_mut()) { v.choose_none(&a); } });
        let (aw, r) = (app.as_weak(), roll.clone());
        app.on_library_escape(move || { if let Some(a) = aw.upgrade() { roll_view::choice::escape(&a, &r); } });
    }
    // The roll stands at the current photo on entry and measures parked-cache distance from it while shedding.
    roll.borrow_mut().photo_shown({
        let (shots, current) = (shots.clone(), current.clone());
        Box::new(move || {
            let (list, at) = (shots.lock().unwrap_or_else(|e| e.into_inner()), *current.borrow());
            roll_stand::shown(library_open::library_installed(), list.index().id_at(at), list.get(at))
        })
    });
}

pub(crate) struct Local {
    failure_notice: RefCell<library_notices::FailureNotice>,
    roll_was_mounted: Cell<bool>,
}

impl Local {
    pub(crate) fn new() -> Self {
        let failure_notice_t = RefCell::new(library_notices::FailureNotice::default());
        let roll_was_mounted = Cell::new(false);
        Self { failure_notice: failure_notice_t, roll_was_mounted }
    }
}

pub(crate) fn check_review_counts(frame: &Frame<'_>, in_front_t: &Cell<Option<bool>>, active: Option<bool>) {
    let roll_tick = &frame.shared.library.roll;
    if file_queue::came_back(in_front_t.get(), active) { roll_tick.borrow().check_review_counts(); }
}

pub(crate) fn poll_opening(
    frame: &Frame<'_>,
    library_opening_t: &RefCell<library_open::OpenSession>,
    reload_req_t: &Mutex<Option<PathBuf>>,
    reread_t: &RefCell<file_queue::Reread>,
    landing_holds: impl FnOnce(bool) -> support::LandingHolds,
) -> Option<library_open::ReadyWindow> {
    let app = frame.app;
    let shots_t = &frame.shared.photos.shots;
    let cur_t = &frame.shared.photos.current;
    let roll_tick = &frame.shared.library.roll;
    // The replacement is cancellable right up to this tick. The current list stays live meanwhile.
    if let Some(ready) = roll_open::poll_stay(app, library_opening_t, frame.shared.folder_opening.open_in_flight(app)) {
        return Some(ready);
    }
    // Library results share the scan landing, with their own rank/order/owner context.
    if library_opening_t.borrow().active() {
        let library_ready = {
            let (_, ids) = shots_t.lock().unwrap_or_else(|e|e.into_inner()).snapshot();
            let mut opening = library_opening_t.borrow_mut();
            let key = ids.id_at(*cur_t.borrow()).and_then(|id|opening.photo(id));
            if opening.overview_released() {
                opening.check_release(key.filter(|_| !app.get_library_mounted()), frame.shared.navigation.overview_navigation_stamp());
            }
            // A Resume still being prepared yields to any later move of the current photo, shown Library or not.
            opening.check_resume(key, frame.shared.navigation.overview_navigation_stamp());
            // Compare's other half: the current photo is the focused half, so the other is the unfocused one. A far
            // Compare's key makes its move whole before this runs (`comparison::commit_move`).
            let other = frame.shared.comparison.partner(app).and_then(|at| ids.id_at(at)).and_then(|id| opening.photo(id));
            opening.compare_beside(other);
            if let Some(key) = key {
                roll_tick.borrow_mut().follow_parked_order(app, &mut opening, key);
                opening.navigate(key);
            }
            opening.poll_with_holds(key, landing_holds(reload_req_t.try_lock().map_or(true, |g| g.is_some()) || reread_t.borrow().wanted_or_running()))
        };
        return library_ready;
    }
    None
}

/// A front page card's "Show all in library", or the Folders panel's open row's on a folder the Library does not show
/// (`folder_opening::wire_front`), asked for the Library on `library_for`'s folder
/// and opened it: while that open is on its way (`in_flight`) and the folder open is still another, the Library holds
/// its roll (`RollView::hold`), so it never starts on the page's own folder. The request ends when that folder is open,
/// when no open is on its way any more (it failed, or another replaced it and landed), or when the Library is left.
pub(crate) fn roll_held(library_for: &RefCell<Option<PathBuf>>, open: Option<&Path>, in_flight: bool, mounted: bool) -> bool {
    let mut wanted = library_for.borrow_mut();
    let Some(folder) = wanted.as_deref() else { return false };
    if !mounted || !in_flight || open == Some(folder) {
        *wanted = None;
        return false;
    }
    true
}

/// `steps` is the tick's step clock: each step here ends with its own mark (`roll`, `title_row`, `row_menu`, `pinned`,
/// `front_page`, `folders_panel`), so a slow one is named by `worst_step=` and by the recorder for late pictures.
pub(crate) fn frame_title(
    frame: &Frame<'_>, l2_t: &RefCell<L2Store>,
    bg_hold: bool, memory_hold: bool, steps: &mut late_frames::StepClock,
    photo: Option<&Path>,
) {
    let app = frame.app;
    let roll_tick = &frame.shared.library.roll;
    let notif_pending_t = &frame.shared.notices.pending;
    let mut nav_again: Option<crate::folder_opening::front_nav::Next> = None;
    // 9b-ter) The mounted Library advances its walk, position and anchor. A parked roll receives its outstanding review reads.
    // Its folder is `library_folder`'s answer: the photo view's open folder; the roll's own while the photo view's list
    // is one the Library opened (the engine's own flag, set when a list lands); or, over an ordinary list, the folder
    // above the open one that a title bar folder menu showed the Library on (`roll_open::library_above`; the roll
    // waits while that folder's order is read, for a bounded time: `roll_open::order_wait`).
    {
        let place = frame.shared.folder_opening.memory.open_folder.borrow();
        let open = place.as_deref();
        if let Ok(mut r) = roll_tick.try_borrow_mut() {
            #[cfg(windows)]
            r.hold_return_preparation(l2_t.borrow().work_ahead_pressure().active);
            let room = if (bg_hold && app.get_library_mounted()) || memory_hold { 0 } else { l2_t.borrow().thumbnail_room() };
            r.thumbnail_budget(app, room);
            let parked = r.folder();
            let opening = &frame.shared.folder_opening;
            let installed = library_open::library_installed();
            // A cancelled change of list can leave the roll on a different folder.
            let root = installed.then(roll_open::installed_root).flatten();
            let kept = root.as_deref().map(PathBuf::as_path).or(parked.as_deref());
            let above = roll_open::library_above(app, open, installed);
            let reading = above.as_ref().is_some_and(|(_, reading)| *reading);
            let above = above.as_ref().map(|(folder, _)| &**folder);
            let in_flight = opening.open_in_flight(app);
            r.hold(roll_held(&opening.memory.library_for, open, in_flight, app.get_library_mounted()) || reading);
            // "Show all in photo view" pressed where the Library is not shown: the roll makes that folder's list with the
            // Library unshown (and goes on while the list joins behind the photo it opened).
            let unshown = roll_open::unshown_folder(app.get_library_mounted());
            r.unshown(unshown.is_some());
            let notice = r.frame(app, unshown.as_deref().or(roll_view::library_folder(open, installed, kept, above)));
            // A failed or superseded open must not aim a later visit to that same parent.
            r.settle_crumb(in_flight, || opening.reopening_for_crumb());
            // "Show all in photo view": find the current photo or open the first one.
            roll_open::first_tick(app, &r, in_flight, open);
            frame.shared.notices.requests.borrow_mut().extend(r.take_notice_requests());
            // The title bar's row of folders (ways A and B): in the Library its active folder is the same rule's answer,
            // and its names are those of the outlined photo's folder.
            let outlined = r.outlined_folder();
            let library = roll_view::library_folder(open, installed, kept, above);
            // The title bar's Back and Forward: the place the window shows goes into their chain (`front_nav`), before
            // the row of folders is decided (the control's room is the row's) and before the front page's tick, which
            // keeps the pages the chain holds.
            // A revealed neighbour need not belong to the original Library walk. Remember the
            // whole photo list's root, even under the Library, without moving the Library itself.
            let under = {
                let session = installed.then(library_open::session).flatten();
                let opening = session.as_ref().and_then(|s| s.try_borrow().ok());
                let scope = opening.as_ref().filter(|s| s.installed_session().is_some()).and_then(|s| s.scope_root()).or(library);
                crate::folder_opening::front_nav::photo_side(app, open, scope, installed, photo)
            };
            let place = if app.get_library_mounted() {
                crate::folder_opening::front_nav::place_now(app, open, library, installed, photo)
            } else { under.clone() };
            nav_again = crate::folder_opening::front_nav::look_at_window(app, &opening.memory.front, opening.open_in_flight(app), place, under);
            steps.mark_fine("roll");
            title_row::tick(app, library, outlined.as_deref().map(|p| p.as_path()));
            steps.mark_fine("title_row");
            // The row's menu's folder rows, from the folder facts service, after the row is decided.
            let active = crate::row_menu::tick(app, &frame.shared.folder_facts);
            steps.mark_fine("row_menu");
            // The folder the row is on: when it changes the pins are read again (the Folders panel's pins and the
            // folder pictures use them).
            let folder_now = active.as_deref().or(if app.get_library_mounted() { library } else { open });
            let start = frame.shared.folder_opening.start_screen_shown(app);
            let activated = frame.shared.pinned.borrow_mut().tick(app, &frame.shared.folder_facts, start, folder_now);
            if activated { r.window_returned(); }
            steps.mark_fine("pinned");
            // The front page of folder cards: its feeder's answers, and the scroll place to restore after Back.
            crate::front_page_view::tick(app, &frame.shared.folder_facts, &frame.shared.folder_opening.memory.front, activated);
            steps.mark_fine("front_page");
            crate::folders_panel::frame_at_location(
                app, &frame.shared.folder_facts, active.as_deref(), Some(&opening.memory),
                Some(&frame.shared.pinned.borrow()), activated,
            );
            frame.shared.library.neighbours.borrow_mut().tick(app, &frame.shared.folder_facts, open);
            steps.mark_fine("folders_panel");
            if let Some(entry) = notice {
                notif_pending_t.borrow_mut().push(entry);
            }
        }
    }
    // A Back or Forward asked while the Library showed has landed: the photo view, now that nothing of the tick is
    // borrowed.
    if nav_again == Some(crate::folder_opening::front_nav::Next::PhotoView) {
        app.invoke_toolbar_action("photo-view".into(), 0., 0.);
    }
    roll_open::first_open();
    // The first-photo ask has now either ended or handed its walk to the photo list.
    if let Ok(roll) = roll_tick.try_borrow() { roll.update_photo_waits(app); }
}

pub(crate) fn frame_events(frame: &Frame<'_>) {
    let app = frame.app;
    let toast_counts_unread_t = &frame.shared.notices.toast_counts_unread;
    let toast_left_t = &frame.shared.notices.toast_left;
    // 9b-quater) the opening engine's events, taken every tick (an empty vector when it has nothing to say): a
    // write held on a list the Library opened is said once (roll_events.rs).
    roll_events::tick(app, library_open::take_events(), toast_counts_unread_t, toast_left_t);
}

pub(crate) fn frame_mount(frame: &Frame<'_>, local: &Local, shots_now: &[Shot]) {
    let app = frame.app;
    let roll_was_mounted = &local.roll_was_mounted;
    let folders_t = &frame.shared.photos.folders;
    let review_t = &frame.shared.photos.review;
    let cur_t = &frame.shared.photos.current;
    let mounted = app.get_library_mounted();
    let was_mounted = roll_was_mounted.replace(mounted);
    if was_mounted != mounted {
        // R57 R6: the surface left takes its standing question and Restore pill with it.
        roll_view::choice::surface_left(app, was_mounted);
    }
    if was_mounted && !mounted {
        // A list of one folder takes its folder back with the turns made in the roll (`resume_photo`): each place whose
        // display turn moved has its pictures invalidated at its new turn (`rotation_controls::turns_moved`).
        let before = frame.shared.photos.rot.delta_idx.borrow().clone();
        library_persistence::returned_to_photo(app, &folders_t.row(), shots_now, review_t, *cur_t.borrow());
        rotation_controls::turns_moved(frame.shared, &before);
    }
}

pub(crate) fn frame_failure(frame: &Frame<'_>, local: &Local, now: Instant) {
    let app = frame.app;
    let failure_notice_t = &local.failure_notice;
    let notif_pending_t = &frame.shared.notices.pending;
    let notif_log_t = &frame.shared.notices.log;
    let notif_model_t = &frame.shared.notices.model;
    let scanned_dir_t = &frame.shared.folder_opening.memory.scanned_dir;
    // Stage 5, part C (LQ13 B, P7): the Library's failed saves as ONE red entry whose count stays current.
    let words = library_notices::failure_words(&library_notices::failed_folders());
    let mut card = |old: &str, new: &str| {
        if app.get_toast_text().as_str() == old { app.set_toast_text(new.into()); }
    };
    if failure_notice_t.borrow_mut().step(words, now, notif_pending_t, notif_log_t, &mut card) {
        rebuild_notif_model(notif_model_t, &notif_log_t.borrow(), now, &scanned_dir_t.borrow());
    }
}
