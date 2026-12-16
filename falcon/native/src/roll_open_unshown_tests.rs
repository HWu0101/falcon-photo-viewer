//! "SHOW ALL IN PHOTO VIEW" NEVER SHOWS THE LIBRARY, AND OPENS AT THE LIST'S REAL FIRST PHOTO AS SOON AS IT IS DECIDED
//! (`roll_open.rs`: `ask_unshown`, `unshown_folder`, `first_tick`; `RollView::prepare_unshown`;
//! `RollSnapshot::first_photo_decided`). The owner, 1 December 2026, after test build 23: "the new show all in photo
//! view button still had the library view flashed for a moment before landing in photo view"; then "the photo view
//! opens as soon as the 1st photo arrives, as fast as opening a photo from the file explorer"; then "no, get the real
//! sorting first, if it is not sorted by name or an already cached sort, otherwise show first photo immediately".
//!
//! A child module of `roll_view_tests.rs` (its window and helpers). The presses are the window's own callbacks as
//! `folder_opening::wire_front` wires them: `show-all-in-photo-view` (the front page's heading button, and the Folders
//! panel's open row: `main_window.slint` calls the same callback from both) and `front-photo` (a front page card's
//! button). The title bar's Library half is wired as `main.rs` wires it (the Library shows), so a press that asks for
//! the Library shows it here too. Every frame after a press checks that the Library is not shown. The engine records
//! what it is asked (`roll_open_tests.rs`'s kind), except in the rows of the list joining behind the photo: there the
//! real opening engine is bound as `main.rs` binds it and ticked in the app's order ([`app_tick`]). The rows marked
//! FIX-FIRST24 come from the review of the first build (`REVIEW-FIRST24`). Each row names the edit that makes it fail,
//! each seen red.

use super::*;

use crate::{folder_opening::FolderMemory, identity::ShotIndex, library_open::OpenSession, roll_open, support::SortMethod};
use std::{cell::{Cell, RefCell}, collections::HashMap};

type Asked = Rc<RefCell<Vec<(Arc<RollSnapshot>, usize)>>>;

/// A generated tree under `root`, folder by folder (by its path inside the root, `""` for the root): whether it has
/// `per` photos, the folders inside it, and whether its listing fails (a folder the system refuses). One folder
/// (`held`) is listed only once `open()` is called: the walk is still running while the others are read.
struct Deep {
    root: PathBuf,
    per: usize,
    folders: HashMap<String, (bool, Vec<&'static str>, bool)>,
    held: Option<String>,
    gate: (Mutex<bool>, Condvar),
    lists: AtomicUsize,
}
impl Deep {
    /// The usual tree: shoots `a` (photos) and `b` (none of its own; `x` and `y` inside, with photos); `b/y` held.
    fn new(root: &Path, per: usize, held: bool) -> Arc<Self> {
        Self::with(root, per, &[("", false, &["a", "b"], false), ("a", true, &[], false), ("b", false, &["x", "y"], false),
            ("b/x", true, &[], false), ("b/y", true, &[], false)], held.then_some("b/y"))
    }
    fn with(root: &Path, per: usize, folders: &[(&str, bool, &[&'static str], bool)], held: Option<&str>) -> Arc<Self> {
        Arc::new(Self {
            root: root.to_owned(),
            per,
            folders: folders.iter().map(|&(path, photos, inside, fails)| (path.to_owned(), (photos, inside.to_vec(), fails))).collect(),
            held: held.map(str::to_owned),
            gate: (Mutex::new(held.is_none()), Condvar::new()),
            lists: AtomicUsize::new(0),
        })
    }
    fn open(&self) {
        *self.gate.0.lock().unwrap() = true;
        self.gate.1.notify_all();
    }
}
impl Lister for Deep {
    fn root(&self, _: &Path) -> RootFacts {
        RootFacts::default()
    }
    fn list(&self, path: &Path, _: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        let inside: Vec<String> = path.strip_prefix(&self.root).map_or_else(|_| Vec::new(),
            |p| p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect());
        let inside = inside.join("/");
        if self.held.as_deref() == Some(inside.as_str()) {
            let mut open = self.gate.0.lock().unwrap();
            while !*open {
                if cancelled() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                open = self.gate.1.wait_timeout(open, Duration::from_millis(5)).unwrap().0;
            }
        }
        let (photos, subs, fails) = self.folders.get(&inside).cloned().unwrap_or_default();
        if fails {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let shots = if photos { self.per } else { 0 };
        Ok(WalkListing {
            scan: FolderScan {
                shots: (0..shots)
                    .map(|i| Shot {
                        id: i,
                        name: format!("p{i:06}"),
                        has_raw: false,
                        has_jpg: true,
                        raw: None,
                        jpg: Some(path.join(format!("p{i:06}.jpg"))),
                        kind: SrcKind::Jpeg,
                        cloud_placeholder: false,
                        sniffed: None,
                    })
                    .collect(),
                appledouble: 0,
                metadata: BTreeMap::new(),
                enumerate_ms: 0,
                headers_ms: 0,
                finish_ms: 0,
                header_reads: 0,
                readers: 1,
                changed_sources: HashSet::new(),
            },
            subdirs: subs.iter().map(|n| SubDir { name: (*n).into(), link: false,
                attrs: if *n == "hidden" { 0x12 } else { 0 },
                st_flags: if *n == "hidden" { 0x8000 } else { 0 }, dev: None }).collect(),
            markers: vec![false],
        })
    }
}

/// The tree's root: an absolute path (a card's folder must be one), never made on disk (the lister is the tree).
fn root() -> PathBuf {
    std::env::temp_dir().join("falcon-first24-R")
}

/// A roll over `tree` and the front page's buttons wired as `main.rs` wires them, the click's way into the engine
/// given `engine`; an ordinary folder open fails the row (no press here opens a folder the ordinary way). The title
/// bar's Library half is answered as `main.rs` answers it (the Library shows). Also the click's way in itself.
fn rig_with(app: &ui::MainWindow, tree: &Arc<Deep>, engine: roll_open::Engine) -> (Rc<RefCell<RollView>>, FolderMemory, roll_open::Open) {
    rig_geared(app, tree, engine, None)
}
/// [`rig_with`] with the roll's picture made from `gear` (`hands_waits_tests.rs`: the reads of the roll's own worker).
fn rig_geared(app: &ui::MainWindow, tree: &Arc<Deep>, engine: roll_open::Engine, gear: Option<Gear>)
    -> (Rc<RefCell<RollView>>, FolderMemory, roll_open::Open) {
    let t = tree.clone();
    let view = Rc::new(RefCell::new(RollView::with(app,
        Box::new(move |root, width, size| RollModel::start(t.clone(), root, app_walk_config(), width, size)), gear)));
    let open = roll_open::wire(app, &view, engine);
    let memory = FolderMemory::new(&crate::Settings::default(), "", 0);
    crate::folder_opening::wire_front(app, &memory, Rc::new(|path, _| panic!("a folder opened the ordinary way: {path:?}")));
    let w = app.as_weak();
    app.on_toolbar_action(move |action, _, _| {
        if action == "library" {
            if let Some(a) = w.upgrade() { a.set_library_view(true); }
        }
    });
    (view, memory, open)
}

/// [`rig_with`] with an engine that records each open and takes it.
fn rig(app: &ui::MainWindow, tree: &Arc<Deep>) -> (Rc<RefCell<RollView>>, Asked, FolderMemory) {
    let (view, memory, _, asked) = rig_open(app, tree);
    (view, asked, memory)
}
fn rig_open(app: &ui::MainWindow, tree: &Arc<Deep>) -> (Rc<RefCell<RollView>>, FolderMemory, roll_open::Open, Asked) {
    let asked = Asked::default();
    let a = asked.clone();
    let (view, memory, open) = rig_with(app, tree, Box::new(move |snapshot, rank| {
        a.borrow_mut().push((snapshot, rank));
        Ok(true)
    }));
    (view, memory, open, asked)
}

/// THE REAL OPENING ENGINE, bound as `main.rs` binds it (`library_open::bind`; the click's way in is
/// `library_open::open_at_rank`), and what the photo view holds of its landed list.
struct Real {
    opening: Rc<RefCell<OpenSession>>,
    /// The photo shown (`None` before the first landing).
    current: Cell<Option<PhotoKey>>,
    /// The photos of the last window landed, in its order.
    window: RefCell<Vec<PhotoKey>>,
    landings: Cell<usize>,
    /// The engine's replies are not taken (its landing waits): for the rows where the walk ends before the landing.
    paused: Cell<bool>,
}
impl Real {
    /// The counter's total: the number of photos in the engine's list.
    fn total(&self) -> usize {
        self.current.get().and_then(|key| self.opening.borrow().position(key)).map_or(0, |p| p.total)
    }
}
fn real_rig(app: &ui::MainWindow, tree: &Arc<Deep>) -> (Rc<RefCell<RollView>>, Rc<Real>, FolderMemory) {
    let opening = Rc::new(RefCell::new(OpenSession::for_counter_test()));
    crate::library_open::bind(&opening);
    crate::library_open::install_context(false, Default::default(), Default::default());
    let (view, memory, _) = rig_with(app, tree, Box::new(crate::library_open::open_at_rank));
    let real = Rc::new(Real { opening, current: Cell::new(None), window: RefCell::default(), landings: Cell::new(0), paused: Cell::new(false) });
    (view, real, memory)
}

/// One tick in the app's order: `library_bridge::poll_opening` (the parked roll's newest list to the engine for the
/// photo shown, then a landing installed as `folder_opening` installs it and told to `roll_open::landed`), then
/// `frame_title` ([`tick`]).
fn app_tick(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, real: &Real, open: Option<&Path>) {
    if !real.paused.get() {
        let ready = roll_open::poll_stay(app, &real.opening, false).or_else(|| {
            if !real.opening.borrow().active() { return None; }
            let mut opening = real.opening.borrow_mut();
            if let Some(key) = real.current.get() { view.borrow_mut().follow_parked_order(app, &mut opening, key); }
            opening.poll(real.current.get())
        });
        if let Some(ready) = ready {
            let ids = Arc::new(ShotIndex::first(ready.prepared.keys.len()).owned_each(ready.prepared.owners.clone()));
            assert!(real.opening.borrow_mut().accepted(&ready, &ids));
            real.current.set(Some(ready.prepared.keys[ready.start]));
            real.window.replace(ready.prepared.keys.clone());
            real.landings.set(real.landings.get() + 1);
            let ticket = ready.ticket;
            crate::library_open::install_context(true, Arc::new(ready.prepared.shots), ids);
            roll_open::landed(&app.as_weak(), ticket);
        }
    }
    tick(app, view, open);
}

/// [`app_tick`]s until `done` (sixty seconds at most), the Library not shown at any of them.
fn app_ticks_until(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, real: &Real, open: Option<&Path>, what: &str,
    mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        app_tick(app, view, real, open);
        no_library(app, what);
        if done() { return; }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

/// The front page on `page` (a folder of folders), as a landing leaves it.
fn front_page(app: &ui::MainWindow, memory: &FolderMemory, page: &Path) {
    memory.land(page, false, true, None);
    app.set_empty_state(true);
    app.set_front_page_folder(page.to_string_lossy().as_ref().into());
    flush();
    assert!(app.get_front_page_open());
}

/// The Library is not shown: not the view, no roll in the window.
fn no_library(app: &ui::MainWindow, when: &str) {
    assert!(!app.get_library_mounted() && mounted(app) == 0, "the Library was shown {when}");
}

/// One tick as `library_bridge::frame_title` runs it: the roll's frame (on the unshown ask's folder, else the Library's
/// own, held while the order of a folder above the open one is read), then the ask's two steps. `open`: the folder the
/// photo view has open.
fn tick(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, open: Option<&Path>) {
    let unshown = roll_open::unshown_folder(app.get_library_mounted());
    let installed = crate::library_open::library_installed();
    let above = roll_open::library_above(app, open, installed);
    {
        let mut v = view.borrow_mut();
        let parked = v.folder();
        let root = installed.then(roll_open::installed_root).flatten();
        let kept = root.as_deref().map(PathBuf::as_path).or(parked.as_deref());
        v.hold(above.as_ref().is_some_and(|(_, reading)| *reading));
        v.unshown(unshown.is_some());
        let _ = v.frame(app, unshown.as_deref().or(library_folder(open, installed, kept, above.as_ref().map(|(folder, _)| &**folder))));
    }
    roll_open::first_tick(app, &view.borrow(), false, open);
    roll_open::first_open();
    flush();
}

/// Ticks until `done` (sixty seconds at most), the Library not shown at any of them.
fn ticks_until(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, open: Option<&Path>, what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        tick(app, view, open);
        no_library(app, what);
        if done() { return; }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

/// The folder a photo is in, by its last name, and its row.
fn place(snapshot: &RollSnapshot, key: PhotoKey) -> (String, u32) {
    let folder = &snapshot.folders[&key.folder];
    (folder.path.file_name().unwrap().to_string_lossy().into_owned(), key.row)
}

/// The one open asked so far: its list and rank.
fn one_open(asked: &Asked) -> (Arc<RollSnapshot>, usize) {
    let calls = asked.borrow();
    assert_eq!(calls.len(), 1, "one open asked of the engine");
    calls[0].clone()
}

/// The roll model's newest list (also once the request is over and the roll no longer makes it unshown).
fn latest(view: &Rc<RefCell<RollView>>) -> Option<Arc<RollSnapshot>> {
    view.borrow_mut().snapshot().cloned()
}

/// The roll's list once its walk has ended (and, `dates`, every date of it is read), after ticks.
fn final_list(app: &ui::MainWindow, view: &Rc<RefCell<RollView>>, open: Option<&Path>, dates: bool) -> Arc<RollSnapshot> {
    ticks_until(app, view, open, "the list final", || latest(view).is_some_and(|l|
        l.progress == Progress::Finished && (!dates || l.date_progress.unread == 0)));
    latest(view).unwrap()
}

/// Every photo of `list` dated: `earliest`'s photos first (in reverse row order), then the others by row.
fn date_all(view: &Rc<RefCell<RollView>>, list: &RollSnapshot, earliest: &str) {
    view.borrow().session.as_ref().unwrap().model.dates(list.order.photos.iter().map(|&k| {
        let t = if place(list, k).0 == earliest { 1_600_000_000 - i64::from(k.row) } else { 1_700_000_000 + i64::from(k.row) };
        (k, DateSlot::Known(t), 1)
    }).collect());
}

/// BY NAME, THE PHOTO VIEW OPENS WHILE THE WALK STILL RUNS, NEVER THROUGH THE LIBRARY (the front page's heading
/// button, which is the Folders panel's open row's callback too), with the real opening engine ticked in the app's
/// order: pressed on a tree whose folder `b/y` is held open, the photo view lands at the list's real first photo
/// (`a`'s first) while the walk still runs. The Library is not shown at any frame. Then the walk ends and the list joins
/// behind the photo: the counter's total and the arrows reach every folder (`a`, `b/x`, `b/y`) with the same photo
/// first, and the request (with its full-rate tick) is over. The Library switch afterwards shows that same roll (no
/// second walk).
///
/// FALSIFIERS (each seen red, on the first version of this row): `folder_opening.rs` `pair`: the photo press as it was
/// before this round (`a.invoke_toolbar_action("library")` and `roll_open::ask_first(None)`): the Library is shown.
/// `first_photo.rs` `first_photo_decided`: `if !whole { return false; }` before `read_before` (wait for the whole
/// walk): nothing opens while `b/y` is held. `library_open/session.rs` `follow_order`: the `Progress::Walking` term
/// dropped: the list never grows past the folders read when it opened.
#[test]
fn by_name_the_photo_view_opens_while_the_walk_still_runs_and_the_library_is_never_shown() {
    let app = boot(1600.0, 900.0);
    let r = root();
    let tree = Deep::new(&r, 40, true);
    let (view, real, memory) = real_rig(&app, &tree);
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    assert!(!roll_open::staying(), "the heading requests the first photo");
    no_library(&app, "at the press");
    app_ticks_until(&app, &view, &real, Some(&r), "the photo view landed", || real.landings.get() > 0);
    let list = latest(&view).unwrap();
    assert_eq!(list.progress, Progress::Walking, "the walk still runs (b/y is held)");
    let current = real.current.get().unwrap();
    assert_eq!(place(&list, current), ("a".to_owned(), 0), "the list's real first photo");
    assert!(real.total() < 120, "only the folders read so far");
    assert!(roll_open::first_asked(), "the request goes on while the list joins");
    tree.open();
    app_ticks_until(&app, &view, &real, Some(&r), "the request over", || !roll_open::pending());
    assert_eq!(real.total(), 120, "the counter's total: every photo");
    let window = real.window.borrow().clone();
    assert_eq!((window.first().copied(), real.current.get()), (Some(current), Some(current)), "the same photo, still first");
    let list = latest(&view).unwrap();
    let folders: HashSet<String> = window.iter().map(|&key| place(&list, key).0).collect();
    assert_eq!(folders, ["a", "x", "y"].map(str::to_owned).into_iter().collect(), "the arrows reach every folder");
    // Back to the Library by the Photo | Library switch: the same roll, its walk not run again.
    let lists = tree.lists.load(Ordering::SeqCst);
    library(&app, true);
    for _ in 0..3 { app_tick(&app, &view, &real, Some(&r)); }
    assert_eq!(view.borrow().folder().as_deref(), Some(r.as_path()));
    assert_eq!(view.borrow().shown_snapshot().expect("the Library shows the list").order.photos.len(), 120);
    assert_eq!(tree.lists.load(Ordering::SeqCst), lists, "no second walk");
}

/// A FRONT PAGE CARD'S "SHOW ALL IN PHOTO VIEW": the page stays (the Library is not shown at any frame, no folder opens
/// the ordinary way), then the photo view opens at the first photo of the card's folder's whole list.
///
/// FALSIFIER (seen red): `folder_opening.rs` `card`: the photo press as it was before this round (`onto(&a, target)`
/// then `roll_open::ask_first(Some(target))`): a folder opens the ordinary way.
#[test]
fn a_cards_show_all_in_photo_view_keeps_the_page_until_the_photo_view_opens() {
    let app = boot(1600.0, 900.0);
    let r = root();
    let page = r.parent().unwrap().to_owned();
    let tree = Deep::new(&r, 30, false);
    let (view, asked, memory) = rig(&app, &tree);
    front_page(&app, &memory, &page);
    app.invoke_front_photo(r.to_string_lossy().as_ref().into());
    assert!(!roll_open::staying(), "the card requests the first photo");
    ticks_until(&app, &view, Some(&page), "the first photo opened", || !asked.borrow().is_empty());
    assert!(app.get_front_page_open(), "the page stays until the photo view's landing");
    let (list, rank) = one_open(&asked);
    assert_eq!((rank, place(&list, list.order.photos[0])), (0, ("a".to_owned(), 0)));
}

/// BY DATE TAKEN WITH THE DATES NOT READ, NOTHING OPENS UNTIL THE FIRST PHOTO IS DECIDED, THEN THE REAL FIRST: the walk
/// ends and nothing opens while `a`'s dates are unread; once they come (its last photo the earliest), the photo view
/// opens at that photo, never at the name order's first. The Library is not shown at any frame.
///
/// FALSIFIER (seen red): `first_photo.rs` `first_photo_decided`: `SortMethod::Taken => true` (the dates not waited
/// for): the photo view opens at `a`'s first by name.
#[test]
fn by_date_taken_with_unread_dates_it_opens_once_the_first_photo_is_decided() {
    let app = boot(1600.0, 900.0);
    app.set_roll_folder_sort_method(SortMethod::Taken.as_i32());
    let r = root();
    let tree = Deep::new(&r, 30, false);
    let (view, asked, memory) = rig(&app, &tree);
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    ticks_until(&app, &view, Some(&r), "the walk over", || {
        latest(&view).is_some_and(|l| l.progress == Progress::Finished && l.order.photos.len() == 90)
    });
    for _ in 0..10 { tick(&app, &view, Some(&r)); no_library(&app, "while the dates are read"); }
    assert!(asked.borrow().is_empty(), "nothing opens before a's dates are read");
    let list = latest(&view).unwrap();
    let a: Vec<PhotoKey> = list.order.photos.iter().copied().filter(|&k| place(&list, k).0 == "a").collect();
    view.borrow().session.as_ref().unwrap().model.dates(
        a.iter().map(|&k| (k, DateSlot::Known(1_700_000_000 + i64::from(30 - k.row)), 1)).collect());
    ticks_until(&app, &view, Some(&r), "the first photo opened", || !asked.borrow().is_empty());
    let (list, rank) = one_open(&asked);
    assert_eq!((rank, place(&list, list.order.photos[0])), (0, ("a".to_owned(), 29)), "the earliest photo");
}

/// BY DATE TAKEN WITH THE DATES ALREADY KNOWN, IT OPENS AT ONCE: the Library was on the folder before and read its
/// dates (its roll kept while the photo view shows); pressed then, the photo view opens on the press's first tick, at
/// the real first photo, without a second walk.
///
/// FALSIFIER (seen red): `roll_view.rs` `prepare_unshown`: the kept roll ended first (`self.leave(app)` at its top: the
/// list made again by a new walk with its dates unread): nothing opens on the first tick.
#[test]
fn by_date_taken_with_dates_already_known_it_opens_at_once() {
    let app = boot(1600.0, 900.0);
    app.set_roll_folder_sort_method(SortMethod::Taken.as_i32());
    let r = root();
    let tree = Deep::new(&r, 30, false);
    let (view, asked, memory) = rig(&app, &tree);
    // The Library on the folder, its dates read.
    library(&app, true);
    let end = Instant::now() + Duration::from_secs(60);
    let mut fed = false;
    loop {
        tick(&app, &view, Some(&r));
        let shown = view.borrow().shown_snapshot();
        if let Some(shown) = shown.filter(|s| s.progress == Progress::Finished && s.order.photos.len() == 90) {
            if shown.order.slices.iter().all(|s| s.dates_settled) { break; }
            if !fed {
                view.borrow().session.as_ref().unwrap().model.dates(shown.order.photos.iter()
                    .map(|&k| (k, DateSlot::Known(1_700_000_000 + i64::from(30 - k.row)), 1)).collect());
                fed = true;
            }
        }
        assert!(Instant::now() < end, "the Library never read the dates");
        std::thread::yield_now();
    }
    // The photo view on a photo of the folder; the Library kept behind it.
    library(&app, false);
    memory.land(&r, true, false, None);
    tick(&app, &view, Some(&r));
    let lists = tree.lists.load(Ordering::SeqCst);
    app.invoke_show_all_in_photo_view();
    tick(&app, &view, Some(&r));
    no_library(&app, "after the press");
    let (list, rank) = one_open(&asked);
    assert_eq!((rank, place(&list, list.order.photos[0])), (0, ("a".to_owned(), 29)), "the earliest photo, at once");
    assert_eq!(tree.lists.load(Ordering::SeqCst), lists, "no second walk");
}

/// ANOTHER FOLDER OPENED IN THE PHOTO VIEW BEFORE THE FIRST PHOTO IS DECIDED ENDS THE ASK: pressed on the heading by
/// date taken (nothing can open before the dates), then the photo view opens another folder; when the dates come,
/// nothing opens, and the roll stops making the list.
///
/// FALSIFIER (seen red): `roll_open.rs` `first_tick`: the unshown arm of `left` always false: the photo opens over the
/// other folder.
#[test]
fn another_folder_opened_before_the_photo_ends_the_ask() {
    let app = boot(1600.0, 900.0);
    app.set_roll_folder_sort_method(SortMethod::Taken.as_i32());
    let r = root();
    let other = r.with_file_name("falcon-first24-S");
    let tree = Deep::new(&r, 30, false);
    let (view, asked, memory) = rig(&app, &tree);
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    ticks_until(&app, &view, Some(&r), "the walk over", || {
        latest(&view).is_some_and(|l| l.progress == Progress::Finished && l.order.photos.len() == 90)
    });
    let list = latest(&view).unwrap();
    tick(&app, &view, Some(&other));
    view.borrow().session.as_ref().unwrap().model.dates(
        list.order.photos.iter().map(|&k| (k, DateSlot::Known(1_700_000_000 + i64::from(k.row)), 1)).collect());
    for _ in 0..30 {
        tick(&app, &view, Some(&other));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(asked.borrow().is_empty(), "nothing opens over the other folder");
    assert!(!roll_open::first_asked() && roll_open::unshown_folder(false).is_none(), "the ask is over");
}

/// MEASUREMENT (ignored; run by name, one run): how long "Show all in photo view" waits before the photo view can show
/// its photo, on a generated tree on disk of many folders (120 shoots of 40 photos, every tenth with two folders of 20
/// inside: 5280 photos in 144 folders), by name. From the press to the opening engine's window being ready, with the
/// tick at its full rate (16 ms). An open from the file explorer names its photo, so its wait before that photo's
/// decode is none; the decode of the photo is the same work on both ways and is not in this number.
#[test]
#[ignore = "measurement: a generated tree on disk, one run"]
fn measure_show_all_first_photo_wait_on_a_generated_tree() {
    let base = std::env::var_os("CARGO_TARGET_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join("first24-measure");
    let _ = std::fs::remove_dir_all(&base);
    let pixels: Vec<u8> = (0..64 * 48 * 3).map(|p| (p * 13 % 256) as u8).collect();
    let bytes = falcon_decode::encode_jpeg_rgb(&pixels, 64, 48, 90).unwrap();
    let mut folders = 0;
    for s in 0..120 {
        let shoot = base.join(format!("s{s:03}"));
        let mut put = |dir: &Path, n: usize| {
            std::fs::create_dir_all(dir).unwrap();
            for i in 0..n { std::fs::write(dir.join(format!("p{i:06}.jpg")), &bytes).unwrap(); }
            folders += 1;
        };
        put(&shoot, 40);
        if s % 10 == 0 {
            put(&shoot.join("x"), 20);
            put(&shoot.join("y"), 20);
        }
    }
    let app = boot(1600.0, 900.0);
    let view = Rc::new(RefCell::new(RollView::with(&app, Box::new(|root, width, size|
        RollModel::start(Arc::new(falcon_decode::walk::DiskLister), root, app_walk_config(), width, size)), None)));
    let asked = Asked::default();
    let a = asked.clone();
    roll_open::wire(&app, &view, Box::new(move |snapshot, rank| {
        a.borrow_mut().push((snapshot, rank));
        Ok(true)
    }));
    let memory = FolderMemory::new(&crate::Settings::default(), "", 0);
    crate::folder_opening::wire_front(&app, &memory, Rc::new(|path, _| panic!("a folder opened the ordinary way: {path:?}")));
    front_page(&app, &memory, &base);
    let press = Instant::now();
    app.invoke_show_all_in_photo_view();
    let mut ticks = 0;
    while asked.borrow().is_empty() {
        tick(&app, &view, Some(&base));
        no_library(&app, "while measuring");
        ticks += 1;
        assert!(press.elapsed() < Duration::from_secs(60), "never opened");
        std::thread::sleep(Duration::from_millis(16));
    }
    let decided = press.elapsed();
    let (list, rank) = one_open(&asked);
    let walking = list.progress == Progress::Walking;
    let mut opening = OpenSession::new(Arc::new(|| {}));
    assert!(opening.open_at_rank(list.clone(), rank).unwrap());
    let ready = loop {
        if let Some(ready) = opening.poll(None) { break ready; }
        assert!(press.elapsed() < Duration::from_secs(60), "the opening never landed");
        std::thread::yield_now();
    };
    let window = press.elapsed();
    eprintln!("FIRST24 MEASURE: {folders} folders; first photo decided after {} ms ({ticks} ticks, walk still running: \
        {walking}, list then {} photos); engine window ready after {} ms ({} photos in it)",
        decided.as_millis(), list.order.photos.len(), window.as_millis(), ready.prepared.keys.len());
    drop(opening);
    drop(view);
    let _ = std::fs::remove_dir_all(&base);
}

/// Presses "Show all in photo view" on `r` from the front page's heading with the real engine, lets the first photo be
/// asked of the engine with its landing held (`paused`), and lets the walk end (b/y opened) BEFORE the landing; then
/// the landing, and ticks until the request is over (or sixty seconds). From a card's button with `page` the front
/// page's own folder when `card`.
fn walk_ends_before_the_landing(card: bool) -> (Rc<Real>, Rc<RefCell<RollView>>, Arc<Deep>, PathBuf) {
    let app = boot(1600.0, 900.0);
    let r = root();
    let page = r.parent().unwrap().to_owned();
    let tree = Deep::new(&r, 40, true);
    let (view, real, memory) = real_rig(&app, &tree);
    let open = if card { page.clone() } else { r.clone() };
    front_page(&app, &memory, &open);
    real.paused.set(true);
    if card { app.invoke_front_photo(r.to_string_lossy().as_ref().into()); } else { app.invoke_show_all_in_photo_view(); }
    app_ticks_until(&app, &view, &real, Some(&open), "the first photo asked of the engine", || real.opening.borrow().active());
    tree.open();
    app_ticks_until(&app, &view, &real, Some(&open), "the walk over", || {
        latest(&view).is_some_and(|l| l.progress == Progress::Finished)
    });
    for _ in 0..3 { app_tick(&app, &view, &real, Some(&open)); }
    real.paused.set(false);
    let end = Instant::now() + Duration::from_secs(60);
    while (roll_open::pending() || real.landings.get() == 0) && Instant::now() < end {
        app_tick(&app, &view, &real, Some(&open));
        no_library(&app, "while the list joins");
        std::thread::yield_now();
    }
    for _ in 0..5 { app_tick(&app, &view, &real, Some(&open)); }
    (real, view, tree, r)
}

/// The photo view holds every photo of the usual tree: the counter's total, and a window over `a`, `b/x` and `b/y`.
fn holds_every_photo(real: &Real, view: &Rc<RefCell<RollView>>) {
    assert!(real.landings.get() > 0, "the photo view landed");
    assert_eq!(real.total(), 120, "the counter's total: every photo of the tree");
    let list = latest(view).expect("the roll's list");
    let folders: HashSet<String> = real.window.borrow().iter().map(|&key| place(&list, key).0).collect();
    assert_eq!(folders, ["a", "x", "y"].map(str::to_owned).into_iter().collect(), "the arrows reach every folder");
}

/// FIX-FIRST24 3: THE WALK ENDS BEFORE THE PHOTO LANDS (the heading's button): the rest of the list still reaches the
/// photo view (the counter's total and the arrows reach every folder), and the request ends after that.
///
/// FALSIFIER (seen red on 66513be6): `roll_open.rs` `joining_tick`: the request ends once the roll's list is whole,
/// landed or not (as built in 66513be6): the engine keeps the list it opened with.
#[test]
fn the_walk_ends_before_the_landing_and_the_whole_list_still_joins() {
    let (real, view, _, _) = walk_ends_before_the_landing(false);
    holds_every_photo(&real, &view);
    assert!(!roll_open::pending(), "the request is over");
}

/// FIX-FIRST24 3: THE SAME FROM A CARD'S BUTTON, with no Library list installed before: the roll stays on the card's
/// folder through the landing (its walk not run again), and the whole list joins.
///
/// FALSIFIER (seen red on 66513be6): as the row above; here the roll also leaves the card's folder for the page's.
#[test]
fn from_a_card_the_walk_ends_before_the_landing_and_the_whole_list_still_joins() {
    let (real, view, tree, r) = walk_ends_before_the_landing(true);
    holds_every_photo(&real, &view);
    assert_eq!(view.borrow().folder().as_deref(), Some(r.as_path()), "the roll on the card's folder");
    assert_eq!(tree.lists.load(Ordering::SeqCst), 5, "one walk");
}

/// FIX-FIRST24 3: THE ENGINE BUSY WHEN THE LAST LIST COMES: the photo view lands while `b/y` is held; the engine then
/// takes no list (as while another change runs) until the walk has ended and a few ticks more; once it takes lists
/// again, the last one reaches it: the counter's total and the arrows reach every folder.
///
/// FALSIFIER (seen red on 66513be6): as above (the last list is offered once, to a busy engine).
#[test]
fn a_busy_engine_still_gets_the_last_list() {
    let app = boot(1600.0, 900.0);
    let r = root();
    let tree = Deep::new(&r, 40, true);
    let (view, real, memory) = real_rig(&app, &tree);
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    app_ticks_until(&app, &view, &real, Some(&r), "the photo view landed", || real.landings.get() > 0);
    crate::library_open::test_busy(true);
    tree.open();
    app_ticks_until(&app, &view, &real, Some(&r), "the walk over", || {
        latest(&view).is_some_and(|l| l.progress == Progress::Finished)
    });
    for _ in 0..5 { app_tick(&app, &view, &real, Some(&r)); }
    crate::library_open::test_busy(false);
    let end = Instant::now() + Duration::from_secs(20);
    while real.total() < 120 && Instant::now() < end {
        app_tick(&app, &view, &real, Some(&r));
        std::thread::yield_now();
    }
    for _ in 0..5 { app_tick(&app, &view, &real, Some(&r)); }
    holds_every_photo(&real, &view);
    assert!(!roll_open::pending(), "the request is over");
}

/// Presses the heading's button on `tree` (recorded engine) with the landing never coming, holds the walk for some
/// ticks, opens it; the open asked, and the roll's final list with every date read when `dates`.
fn first_against_final(tree: &Arc<Deep>, taken: bool, earliest: &str) -> (Arc<RollSnapshot>, usize, Arc<RollSnapshot>) {
    let app = boot(1600.0, 900.0);
    if taken { app.set_roll_folder_sort_method(SortMethod::Taken.as_i32()); }
    let r = root();
    let (view, asked, memory) = rig(&app, tree);
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    for _ in 0..40 {
        tick(&app, &view, Some(&r));
        std::thread::sleep(Duration::from_millis(2));
    }
    tree.open();
    let walked = final_list(&app, &view, Some(&r), false);
    for _ in 0..10 { tick(&app, &view, Some(&r)); }
    if taken { date_all(&view, &walked, earliest); }
    ticks_until(&app, &view, Some(&r), "the first photo opened", || !asked.borrow().is_empty());
    let last = final_list(&app, &view, Some(&r), taken);
    let (list, rank) = one_open(&asked);
    (list, rank, last)
}

/// FIX-FIRST24 1: THE FIRST GROUP HOLDS NO PHOTO (an empty folder first by name, a group of its own): the photo view
/// opens at the photo that is first in the final list, not at one in a later group while a folder between them
/// (`b/x`) is still being read.
///
/// FALSIFIER (seen red on 66513be6): `first_photo.rs`: the decision made on `self.order.slices.first()` (the empty
/// group): it opens at `c`'s first while `b/x` is held.
#[test]
fn an_empty_first_group_does_not_decide_the_first_photo() {
    let tree = Deep::with(&root(), 20, &[("", false, &["a", "b", "c"], false), ("a", false, &[], false),
        ("b", false, &["x"], false), ("b/x", true, &[], false), ("c", true, &[], false)], Some("b/x"));
    let (list, rank, last) = first_against_final(&tree, false, "");
    assert_eq!(list.order.photos[rank], last.order.photos[0], "rank 0 of the final list");
    assert_eq!(place(&last, last.order.photos[0]).0, "x");
}

/// FIX-FIRST24 1: THE FIRST FOLDER BY NAME COULD NOT BE READ (the system refused it), BY NAME: the photo view opens at
/// the final list's first photo. Not a fault on 66513be6: the unread folder there holds the decision until the walk
/// ends (it never counts as read), so it opened at the final first photo before the fix too; the row is kept.
#[test]
fn an_unreadable_first_folder_by_name_opens_at_the_final_first() {
    let tree = Deep::with(&root(), 20, &[("", false, &["a", "b", "c"], false), ("a", true, &[], true),
        ("b", false, &["x"], false), ("b/x", true, &[], false), ("c", true, &[], false)], Some("b/x"));
    let (list, rank, last) = first_against_final(&tree, false, "");
    assert_eq!(list.order.photos[rank], last.order.photos[0], "rank 0 of the final list");
}

/// FIX-FIRST24 1: THE FIRST FOLDER BY NAME COULD NOT BE READ, BY DATE TAKEN: the photo view waits for the dates of the
/// group that holds the first photo (`b`, whose `x` has its last photo the earliest), and opens there.
///
/// FALSIFIER (seen red on 66513be6): the decision made on the unreadable folder's group (no photo, so its dates count as
/// settled): it opens at `x`'s first by name as soon as the walk ends, before the dates.
#[test]
fn an_unreadable_first_folder_by_date_taken_opens_at_the_final_first() {
    let tree = Deep::with(&root(), 20, &[("", false, &["a", "b", "c"], false), ("a", true, &[], true),
        ("b", false, &["x"], false), ("b/x", true, &[], false), ("c", true, &[], false)], Some("b/x"));
    let (list, rank, last) = first_against_final(&tree, true, "x");
    assert_eq!(list.order.photos[rank], last.order.photos[0], "rank 0 of the final list");
    assert_eq!(place(&last, last.order.photos[0]), ("x".to_owned(), 19));
}

/// FIX-FIRST24 2(a): FOLDERS ORDERED BY THEIR EARLIEST DATE, PHOTOS BY DATE TAKEN, A FIRST VISIT (no date remembered;
/// the model's folders are not "placement ready", as no Timeline placement ran): nothing opens while the dates are
/// unread; once they are read, the photo view opens at the final list's first photo (`b/y`'s, the earliest).
///
/// FALSIFIER (seen red on 66513be6): the decision waits for `DateProgress::complete`, which needs every folder's
/// Timeline placement: nothing ever opens.
#[test]
fn folders_by_their_dates_open_once_the_dates_are_read() {
    let app = boot(1600.0, 900.0);
    app.set_roll_folder_sort_method(SortMethod::Taken.as_i32());
    app.set_roll_folder_order_method(1);
    let r = root();
    let tree = Deep::new(&r, 30, false);
    let (view, asked, memory) = rig(&app, &tree);
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    let walked = final_list(&app, &view, Some(&r), false);
    for _ in 0..10 { tick(&app, &view, Some(&r)); }
    assert!(asked.borrow().is_empty(), "nothing opens before the dates");
    date_all(&view, &walked, "y");
    ticks_until(&app, &view, Some(&r), "the first photo opened", || !asked.borrow().is_empty());
    let last = final_list(&app, &view, Some(&r), true);
    let (list, rank) = one_open(&asked);
    assert_eq!(list.order.photos[rank], last.order.photos[0], "rank 0 of the final list");
    assert_eq!(place(&last, last.order.photos[0]), ("y".to_owned(), 29));
}

/// FIX-FIRST24 2(b): PHOTOS BY DATE TAKEN, A FIRST VISIT, WITH THE REAL ENGINE: once the walk has ended and every date
/// is read, the request is over and the full-rate tick's reason (`roll_open::pending`) is gone.
///
/// FALSIFIER (seen red on 66513be6): the list counted whole only with `DateProgress::complete` (Timeline placement):
/// the request stays for as long as the photo view shows the list.
#[test]
fn by_date_taken_the_request_ends_once_every_date_is_read() {
    let app = boot(1600.0, 900.0);
    app.set_roll_folder_sort_method(SortMethod::Taken.as_i32());
    let r = root();
    let tree = Deep::new(&r, 30, false);
    let (view, real, memory) = real_rig(&app, &tree);
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    let mut walked = None;
    app_ticks_until(&app, &view, &real, Some(&r), "the walk over", || {
        walked = latest(&view).filter(|l| l.progress == Progress::Finished);
        walked.is_some()
    });
    date_all(&view, &walked.unwrap(), "a");
    app_ticks_until(&app, &view, &real, Some(&r), "the photo view landed", || real.landings.get() > 0);
    app_ticks_until(&app, &view, &real, Some(&r), "the request over", || !roll_open::pending());
    assert_eq!(real.total(), 90);
}

/// THE FULL-RATE TICK ENDS WITH EVERY REQUEST (`roll_open::pending`, the tick's reason `"show-all-list"`): after a press
/// on a folder with no photo; after the person opens a photo themselves while a request waits for dates; after the
/// Library (shown, pressed from its Folders panel row) is left before the photo opens; after another folder is opened in
/// the photo view before it opens. (A request whose list is whole: the by-name and by-date-taken rows above.)
///
/// FALSIFIER (seen red): `roll_open.rs` `accept_open`: the request kept for any open taken (`FIRST_OPENING` not asked):
/// the person's own open leaves the request, and the tick, running.
#[test]
fn every_way_a_request_ends_ends_the_full_rate_tick() {
    let app = boot(1600.0, 900.0);
    let r = root();
    // A folder with no photo.
    let empty = Deep::with(&r, 10, &[("", false, &["a"], false), ("a", false, &[], false)], None);
    let (view, _, memory) = rig(&app, &empty);
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    ticks_until(&app, &view, Some(&r), "the request over (no photo)", || !roll_open::first_asked());
    assert!(!roll_open::pending(), "no photo");
    // The person opens a photo while the request waits for dates.
    app.set_roll_folder_sort_method(SortMethod::Taken.as_i32());
    let tree = Deep::new(&r, 10, false);
    let (view, memory, open, asked) = rig_open(&app, &tree);
    front_page(&app, &memory, &r);
    app.invoke_show_all_in_photo_view();
    let walked = final_list(&app, &view, Some(&r), false);
    assert!(roll_open::pending() && asked.borrow().is_empty());
    open(walked.clone(), 5);
    tick(&app, &view, Some(&r));
    assert!(!roll_open::pending(), "the person's own open");
    // The Library left before the photo opens (pressed from the Folders panel's row over it).
    library(&app, true);
    memory.land(&r, true, false, None);
    tick(&app, &view, Some(&r));
    app.invoke_show_all_in_photo_view();
    tick(&app, &view, Some(&r));
    assert!(roll_open::pending());
    library(&app, false);
    tick(&app, &view, Some(&r));
    assert!(!roll_open::pending(), "the Library left");
    // Another folder opened in the photo view before the photo opens.
    app.invoke_show_all_in_photo_view();
    tick(&app, &view, Some(&r));
    assert!(roll_open::pending());
    tick(&app, &view, Some(&r.with_file_name("falcon-first24-S")));
    assert!(!roll_open::pending(), "another folder opened");
}

#[path = "roll_open_menu_tests.rs"] mod menu_photo;
#[path = "roll_open_cut_tests.rs"] mod cuts;
#[path = "roll_open_target_order_tests.rs"] mod target_order;
#[path = "roll_open_member_join_tests.rs"] mod member_join;
#[path = "roll_open_join_tests.rs"] mod joining;
#[path = "roll_open_above_tests.rs"] mod above;
#[path = "hands_waits_tests.rs"] mod hands_waits;
