use super::*;
use crate::{
    folder_table::FolderTable,
    identity::{FolderIx, LiveList, ShotId, ShotIndex},
    review_peek::{ReviewPeek, ReviewSnapshot, ReviewSource},
    review_store::{Review, ReviewCommands, ReviewStore},
    RotState, UndoRedo, MARK_FLAG, MARK_REJECT,
};
use std::{cell::RefCell, sync::mpsc};

struct Rig {
    app: ui::MainWindow,
    gpu: Gpu,
    roll: Rc<RefCell<RollView>>,
    commands: ReviewCommands,
    live: Arc<Mutex<LiveList>>,
    rot: RotState,
    peeks: Arc<[AtomicUsize; 2]>,
    release: mpsc::Sender<()>,
    _readers: ReaderOwner,
    _up: Uploader,
}

impl Rig {
    fn new(gpu: Gpu, ordinary: bool, late: bool) -> Self { Self::start(gpu, ordinary, late, false) }

    fn start(gpu: Gpu, ordinary: bool, late: bool, wait_for_counts: bool) -> Self {
        let app = boot(1280., 800.);
        let tree = Tree::new(vec!["Event".into()], 4, None);
        let (readers, up) = (Readers::new(1), uploader(&gpu.0));
        let peeks = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
        let calls = peeks.clone();
        let (release, rx) = mpsc::channel();
        let rx = Mutex::new(rx);
        let gear = gear_with_peek(&readers, &up, Arc::new(move |path| {
            // The tree has an empty root and one visible member. Only its member can
            // supply the deferred photo badges.
            let member = path.components().count() > 1;
            calls[usize::from(member)].fetch_add(1, Ordering::SeqCst);
            if !member || !late { return ReviewPeek::Absent; }
            rx.lock().unwrap().recv_timeout(Duration::from_secs(10)).expect("the edits release the first peek");
            let photos = [(0, 1), (2, 5), (3, 2)].map(|(i, rating)| {
                (format!("p{i:06}"), crate::support::Sel { rating, ..Default::default() })
            }).into_iter().collect();
            ReviewPeek::Known {
                source: ReviewSource::New, stamp: None,
                snapshot: ReviewSnapshot { photos, rotations: Default::default(), attrs: Default::default() },
            }
        }));
        let roll = Rc::new(RefCell::new(view_with(&app, &tree, Some(gear), CellSize::MEDIUM)));
        library(&app, true);
        until(&app, &mut roll.borrow_mut(), 4, true);
        draw_until(&app, &mut roll.borrow_mut(), &gpu, "visible folder review requested", |view| {
            peeks[1].load(Ordering::SeqCst) == 1 && (!wait_for_counts ||
                view.shown_snapshot().is_some_and(|s| s.review_counts.state == crate::roll_model::CountState::Exact))
        });
        let snapshot = roll.borrow_mut().snapshot().unwrap().clone();
        let node = &snapshot.folders[&snapshot.order.photos[0].folder];
        let folder = node.record.folder;
        let mut list = node.record.shots(&node.path);
        let index = if ordinary {
            ShotIndex::first(list.len()).owned_by(folder)
        } else {
            // The same bare name also occurs in another folder of this window.
            list.push(list[0].clone());
            ShotIndex::first(list.len()).owned_each(vec![folder, folder, folder, folder, FolderIx::of("outside")])
        };
        let count = list.len();
        let index = Arc::new(index);
        let live = Arc::new(Mutex::new(LiveList::new(Arc::new(list), index.clone())));
        let table = Rc::new(FolderTable::new());
        let store = Rc::new(ReviewStore::new(table.clone()));
        store.install(index, vec![0; count], vec![0; count]);
        RollView::wire_review(&roll, &store, live.clone());
        let commands = ReviewCommands::new(store, Rc::new(RefCell::new(UndoRedo::default())), Rc::default(), Rc::default());
        let rig = Self { app, gpu, roll, commands, live, rot: RotState::in_table(false, table), peeks, release, _readers: readers, _up: up };
        rig.park();
        rig
    }

    fn id(&self, place: usize) -> ShotId { self.commands.store.id_at(place).unwrap() }

    fn park(&self) {
        library(&self.app, false);
        self.roll.borrow_mut().frame(&self.app, Some(Path::new("R")));
    }

    // BeforeRendering may precede the tick. The first returned frame must already be correct.
    fn show(&self) -> Vec<u32> {
        library(&self.app, true);
        self.roll.borrow_mut().render(&self.app, Some((&self.gpu.0, &self.gpu.1, &self.gpu.2)));
        self.roll.borrow().picture().unwrap().instances().iter().map(|i| i.marks).collect()
    }

    fn corner(&self, place: usize) -> [u8; 4] {
        let roll = self.roll.borrow();
        let picture = roll.picture().unwrap();
        let cell = picture.instances()[place].cell;
        pixel(&self.gpu, picture.target().unwrap(), (cell[0] + cell[2] - 8.) as u32, (cell[1] + 8.) as u32)
    }
}

/// Falsifier: skip drawing the changed cells into the parked texture.
#[test]
fn fresh_a_rating_flag_reject_clear() {
    let Some(gpu) = require_gpu() else { return };
    let r = Rig::new(gpu, true, false);
    let id = r.id(0);
    let (blank, neighbor) = (r.corner(0), r.corner(1));
    r.commands.set_rating(id, 3);
    assert_eq!(r.show()[0], 3);
    r.park();
    r.commands.set_mark(id, &|_| MARK_FLAG);
    crate::roll_picture::PICTURE_WORK.with(|n| n.set(0));
    assert_eq!(r.show()[0], 11);
    assert_eq!(crate::roll_picture::PICTURE_WORK.with(|n| n.get()), 1);
    let accent = r.app.global::<ui::Theme>().get_accent();
    assert_eq!(r.corner(0), [accent.red(), accent.green(), accent.blue(), accent.alpha()]);
    assert_eq!(r.corner(1), neighbor);
    r.park();
    r.commands.set_mark(id, &|_| MARK_REJECT);
    assert_eq!(r.show()[0], 19);
    r.park();
    r.commands.set_mark(id, &|_| 0);
    r.commands.set_rating(id, 0);
    assert_eq!(r.show()[0], 0);
    assert_eq!(r.corner(0), blank);
}

/// Falsifier: stop forwarding changes at the store's edit door.
#[test]
fn fresh_b_undo() {
    let Some(gpu) = require_gpu() else { return };
    let r = Rig::new(gpu, false, false);
    r.commands.set_rating(r.id(0), 3);
    r.commands.set_rating(r.id(0), 4);
    r.commands.undo(&r.rot, &|_| {}, 0);
    assert_eq!(r.show()[0], 3);
}

/// Falsifier: leave bulk edits in the store alone.
#[test]
fn fresh_c_bulk() {
    let Some(gpu) = require_gpu() else { return };
    let r = Rig::new(gpu, false, false);
    r.commands.bulk(&[r.id(0), r.id(2)], &|v| Review { rating: 4, ..v }, "Rating");
    assert_eq!(r.show(), [4, 0, 4, 0]);
}

/// Falsifier: let the first peek replace a byte owned by a local edit.
#[test]
fn fresh_d_late_peek() {
    let Some(gpu) = require_gpu() else { return };
    let r = Rig::new(gpu, false, true);
    r.commands.set_rating(r.id(0), 4);
    for place in [1, 3] {
        r.commands.set_rating(r.id(place), 3);
        r.commands.set_rating(r.id(place), 0);
    }
    r.release.send(()).unwrap();
    library(&r.app, true);
    draw_until(&r.app, &mut r.roll.borrow_mut(), &r.gpu, "the first peek marks the third tile", |v| v.picture().unwrap().instances()[2].marks == 5);
    assert_eq!(r.show(), [4, 0, 5, 0]);
}

/// Falsifier: keep only the first edit to a tile.
#[test]
fn fresh_e_last_edit() {
    let Some(gpu) = require_gpu() else { return };
    let r = Rig::new(gpu, false, false);
    r.commands.set_rating(r.id(0), 2);
    r.commands.set_rating(r.id(0), 5);
    assert_eq!(r.show()[0], 5);
}

/// Falsifier: fall back to a matching bare name when the folder is absent.
#[test]
fn fresh_f_outside() {
    let Some(gpu) = require_gpu() else { return };
    let r = Rig::new(gpu, false, false);
    crate::roll_picture::PICTURE_WORK.with(|n| n.set(0));
    r.commands.set_rating(r.id(4), 5);
    assert_eq!(r.show(), [0; 4]);
    assert_eq!(crate::roll_picture::PICTURE_WORK.with(|n| n.get()), 0);
}

/// Falsifier: wait until the return to look up a changed list position.
#[test]
fn fresh_g_moved_window() {
    let Some(gpu) = require_gpu() else { return };
    let r = Rig::new(gpu, false, false);
    let (mut photos, old) = r.live.lock().unwrap().snapshot();
    Arc::make_mut(&mut photos).swap(0, 2);
    let ids = [2, 1, 0, 3, 4].map(|i| old.id_at(i).unwrap()).to_vec();
    let owners = [2, 1, 0, 3, 4].map(|i| old.folder_at(i).unwrap()).to_vec();
    let window = Arc::new(ShotIndex::listed(ids).owned_each(owners));
    r.live.lock().unwrap().install(photos, window.clone());
    r.commands.store.install(window, vec![0; 5], vec![0; 5]);
    r.commands.set_rating(r.id(0), 5);
    let next = Arc::new(ShotIndex::first(0));
    r.live.lock().unwrap().install(Arc::default(), next.clone());
    r.commands.store.install(next, vec![], vec![]);
    assert_eq!(r.show(), [0, 0, 5, 0]);
}

/// Falsifier: peek again in the change callback.
#[test]
fn fresh_h_no_read() {
    // Both one-time reads finish before the unrelated edit. It must trigger zero
    // additional reads in either folder, including on the first returning frame.
    let Some(gpu) = require_gpu() else { return };
    let r = Rig::start(gpu, false, false, true);
    let visits = || r.peeks.each_ref().map(|n| n.load(Ordering::SeqCst));
    assert_eq!(visits(), [1, 1]);
    let direct = crate::review_peek::DIRECT_PEEKS.with(|n| n.get());
    r.commands.set_rating(r.id(0), 4);
    assert_eq!(r.show()[0], 4);
    assert_eq!(visits(), [1, 1]);
    assert_eq!(crate::review_peek::DIRECT_PEEKS.with(|n| n.get()), direct);
}

// Falsifier: drop the synchronous patch in wire_review. The parked Library can be
// inspected before its next worker publication or its first returning draw.
#[test]
fn review_list62_photo_view_edit_is_immediate_while_parked() {
    let Some(gpu) = require_gpu() else { return };
    let r = Rig::start(gpu, true, false, true);
    let before = r.roll.borrow().shown_snapshot().unwrap();
    r.commands.set_mark(r.id(0), &|_| MARK_REJECT);
    let rejected = r.roll.borrow().shown_snapshot().unwrap();
    assert_eq!(rejected.review_counts.rejects, 1);
    assert_eq!(rejected.review_window(crate::roll_model::ReviewFilter::Rejects, None, 0..1)[0].rank, 0);
    r.commands.set_mark(r.id(0), &|_| 0);
    let cleared = r.roll.borrow().shown_snapshot().unwrap();
    assert_eq!(cleared.review_counts.rejects, 0);
    assert!(cleared.review_window(crate::roll_model::ReviewFilter::All, None, 0..1).is_empty());
    assert_eq!(before.review_counts.rejects, 0);
}
