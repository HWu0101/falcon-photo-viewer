//! Generated photos, the disk walk and the real export worker under the windowless test backend.
use super::*;
use crate::{library_saving::LibraryMark, roll_model::Category};
use falcon_decode::walk::DiskLister;
use std::ffi::OsStr;

fn disk_picks(per: usize, picks: &[(&str, u32)], held: &[&str]) -> (Rig, Win) {
    let rig = disk_rig(&["a", "b", "c"], per, held);
    rig.app.set_lib_export_dest(1);
    picked_over(rig, picks)
}

fn exports_in(shown: &RollSnapshot, path: &Path) -> bool {
    let Some((&ix, _)) = shown
        .folders
        .iter()
        .find(|(_, node)| node.path.as_path() == path)
    else {
        return false;
    };
    shown.order.slices.iter().any(|slice| {
        slice.category == Category::Exports
            && slice.folders.contains(&ix)
            && shown.order.photos[slice.ranks.clone()]
                .iter()
                .any(|key| key.folder == ix)
    })
}

fn anchor(rig: &Rig) -> crate::roll_model::Anchor {
    let view = rig.view.borrow();
    let shown = view.shown_snapshot().unwrap();
    shown
        .anchor_for(
            view.pos(&rig.app) - TOP_PAD,
            f64::from(rig.app.get_roll_view_h()) - BAR_REACH,
            rig.current().map(|rank| shown.order.photos[rank]),
            None,
        )
        .unwrap()
}

#[test]
fn arrivals_return_during_library_export_leaves_the_destination_to_the_job() {
    let (rig, win) = disk_picks(3, &[("a", 0), ("a", 1)], &[]);
    let writing = Arc::new(Gate::default());
    writing.armed.store(true, Ordering::Release);
    let gate = writing.clone();
    *win.progress.before_publish.lock().unwrap() = Some(Box::new(move |progress| {
        *progress.before_publish.lock().unwrap() = Some(Box::new(move |progress| {
            gate.wait(&|| progress.cancel.load(Ordering::Relaxed));
        }));
    }));
    let session = rig.view.borrow().session_identity();
    win.with(&rig, le::go);
    win.until(&rig, "second output waiting to publish", |_| writing.entered.load(Ordering::Acquire));
    fs::write(rig.tree.root.join("b/outside.jpg"), jpeg(12, 8)).unwrap();
    let pending = {
        let view = rig.view.borrow();
        let model = &view.session.as_ref().unwrap().model;
        model.new_photo_events().unwrap().verify();
        model.arrivals_barrier();
        let count = model.pending_photos();
        view.window_returned();
        model.arrivals_barrier();
        count
    };
    writing.released.store(true, Ordering::Release);
    // The partial output would count beside the outside photo, then be adopted on return.
    assert_eq!(pending, 1);
    win.until(&rig, "the result and both published outputs", |w| w.line().is_some()
        && rig.shown().folders.values().any(|n| n.path.as_path() == rig.export_dir("a") && n.record.len() == 2));
    assert_eq!(rig.view.borrow().session_identity(), session);
    let after = rig.shown();
    let mut marked = Vec::new();
    for &key in after.order.photos.iter() {
        if rig.view.borrow().photo_is_new(key) {
            marked.push(after.folders[&key.folder].record.name(key.row as usize));
        }
    }
    assert_eq!(marked, ["outside"]);
}

#[test]
fn library_export_take_in_keeps_the_session_and_place() {
    let rig = disk_rig(&["a", "b", "b/day", "c"], 40, &[]);
    rig.app.set_lib_export_dest(1);
    let picks: Vec<_> = (0..24).map(|row| ("a", row)).collect();
    let (rig, win) = picked_over(rig, &picks);
    let mut expanded = crate::roll_model::Expanded::default();
    expanded.toggle(&rig.tree.root.join("b"), Category::Own);
    rig.view
        .borrow()
        .session
        .as_ref()
        .unwrap()
        .model
        .expanded(Arc::new(expanded));
    win.until(&rig, "the expanded group", |_| {
        rig.shown().order.slices.iter().any(|slice| {
            slice.name.as_ref() == "b"
                && matches!(slice.shape, crate::roll_model::Shape::Open { photos: 80 })
        })
    });
    rig.app.invoke_roll_seek(0.5);
    rig.frames(3);
    rig.outline(rig.rank_of("b", 7));
    let chosen = rig.shown().order.photos[rig.rank_of("b", 9)];
    {
        let mut view = rig.view.borrow_mut();
        let s = view.session.as_mut().unwrap();
        let shown = s.shown.clone().unwrap();
        s.choice.sync(&shown);
        s.choice.toggle(&shown, chosen);
    }
    let pinned = rig
        .view
        .borrow()
        .file_selection_of(&[rig.rank_of("b", 9)])
        .unwrap();
    rig.app.set_sel_pin(true);
    rig.app.set_lib_sel_vp_y(-120.0);
    rig.frames(2);
    let before = rig.shown();
    let place = anchor(&rig);
    let outline = rig.current().map(|rank| before.order.photos[rank]);
    let session = rig.view.borrow().session_identity();
    let panel = (
        rig.app.get_filter_mode(),
        rig.app.get_sel_pin(),
        rig.app.get_lib_sel_vp_y(),
    );
    assert!(panel.2 < 0.0);
    let counts = || {
        [
            rig.app.get_lib_count_picks(),
            rig.app.get_lib_count_rejects(),
            rig.app.get_lib_count_reviewed(),
            rig.app.get_lib_count_rated(),
            rig.app.get_lib_count_selected(),
        ]
    };
    let counts_before = counts();
    let all = rig.app.get_lib_count_all();
    let walks = WALKS_AGAIN.with(Cell::get);

    win.with(&rig, le::go);
    win.until(&rig, "the result", |w| w.line().is_some());
    assert_eq!(
        rig.view.borrow().session_identity(),
        session,
        "a new folder keeps the roll session"
    );
    win.until(&rig, "the Exports group", |_| {
        exports_in(&rig.shown(), &rig.export_dir("a"))
    });

    let after = rig.shown();
    let now = anchor(&rig);
    assert_eq!(now.photo, place.photo);
    assert!(
        (now.offset - place.offset).abs() < 0.5,
        "{} → {}",
        place.offset,
        now.offset
    );
    assert_eq!(rig.current().map(|rank| after.order.photos[rank]), outline);
    assert_eq!(rig.view.borrow().session_identity(), session);
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks);
    assert!(Arc::ptr_eq(&after.expanded, &before.expanded));
    assert_eq!(
        (
            rig.app.get_filter_mode(),
            rig.app.get_sel_pin(),
            rig.app.get_lib_sel_vp_y()
        ),
        panel
    );
    assert_eq!(counts(), counts_before);
    assert_eq!(rig.app.get_lib_count_all(), all + picks.len() as i32);
    let view = rig.view.borrow();
    let s = view.session.as_ref().unwrap();
    assert_eq!(s.choice.len(), 1);
    assert!(s.choice.contains(&after, chosen));
    assert_eq!(pinned.keys(), &[chosen]);
    assert!(Arc::ptr_eq(
        &pinned.snapshot().folders[&chosen.folder].record,
        &after.folders[&chosen.folder].record
    ));
    for (&ix, node) in &before.folders {
        assert!(Arc::ptr_eq(&after.folders[&ix].path, &node.path));
        assert_eq!(after.folders[&ix].record.folder, node.record.folder);
    }
    assert_eq!(
        after
            .order
            .photos
            .iter()
            .copied()
            .filter(|p| before.folders.contains_key(&p.folder))
            .collect::<Vec<_>>(),
        *before.order.photos,
    );
}

#[test]
fn library_export_take_in_keeps_photo_view_marks_working_while_parked() {
    let disk = Arc::new(GatedDisk::default());
    disk.intake.armed.store(true, Ordering::Release);
    let (rig, win) = gated(disk.clone(), &[]);
    let photo = Photo::over(&rig);
    let session = rig.view.borrow().session_identity();
    let walks = WALKS_AGAIN.with(Cell::get);
    win.with(&rig, le::go);
    library(&rig.app, false);
    win.until(&rig, "the parked result", |w| w.line().is_some());
    assert_eq!(rig.view.borrow().session_identity(), session);
    assert_eq!(
        win.state.walk_wanted(),
        None,
        "a new folder needs no deferred walk"
    );
    assert!(!exports_in(&rig.shown(), &rig.export_dir("a")));
    win.until(&rig, "the parked take-in listing", |_| {
        disk.intake.entered.load(Ordering::Acquire)
    });
    let mark = |rating| {
        let notices = RefCell::new(Vec::new());
        let pos = photo.position("b", "p000002");
        let marked = crate::roll_view::photo_view_mark(
            &rig.app,
            &photo.list,
            &photo.store,
            &[pos],
            &[LibraryMark::Rating(rating)],
            "Rating",
            false,
            &notices,
        );
        assert!(marked.is_some_and(|m| !m.changed.is_empty()));
        assert_eq!(photo.store.rating_at(pos), rating);
    };
    mark(3);
    disk.intake.released.store(true, Ordering::Release);
    library(&rig.app, true);
    win.until(&rig, "the Exports group on return", |_| {
        exports_in(&rig.shown(), &rig.export_dir("a"))
    });
    assert_eq!(rig.view.borrow().session_identity(), session);
    library(&rig.app, false);
    rig.frame();
    mark(4);
    library(&rig.app, true);
    rig.frame();
    assert_eq!(rig.bits(rig.rank_of("b", 2)) & 7, 4);
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks);
}

#[test]
fn library_export_take_in_mixed_destinations_need_one_walk() {
    let (rig, win) = disk_picks(3, &[("a", 0), ("b", 1)], &["a"]);
    let walks = WALKS_AGAIN.with(Cell::get);
    win.with(&rig, le::go);
    win.until(&rig, "the mixed result", |w| w.line().is_some());
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1);
    rig.until(12);
    for (shoot, name) in [("a", "p000000"), ("b", "p000001")] {
        let path = rig.export_dir(shoot);
        assert!(exports_in(&rig.shown(), &path));
        let shown = rig.shown();
        let node = shown
            .folders
            .values()
            .find(|n| n.path.as_path() == path)
            .unwrap();
        assert!(node.record.named_row(name).is_some());
    }
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1);
}

/// Keep a disk request in flight until the row has delivered the next event.
#[derive(Default)]
struct Gate {
    armed: AtomicBool,
    entered: AtomicBool,
    released: AtomicBool,
}

impl Gate {
    fn wait(&self, cancelled: &dyn Fn() -> bool) {
        if !self.armed.swap(false, Ordering::SeqCst) {
            return;
        }
        self.entered.store(true, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(15);
        while !self.released.load(Ordering::Acquire) && !cancelled() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[derive(Default)]
struct GatedDisk {
    intake: Gate,
    discovery: Gate,
    refuse_intake: bool,
}

impl Lister for GatedDisk {
    fn root(&self, path: &Path) -> RootFacts {
        DiskLister.root(path)
    }

    fn entry(
        &self,
        parent: &Path,
        name: &OsStr,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<Option<SubDir>> {
        if parent.ends_with("a") && name == "export" {
            self.intake.wait(cancelled);
            if self.refuse_intake {
                return Ok(None);
            }
        }
        DiskLister.entry(parent, name, cancelled)
    }

    fn list(
        &self,
        path: &Path,
        markers: &[&str],
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<WalkListing> {
        if path.ends_with("c") {
            self.discovery.wait(cancelled);
        }
        DiskLister.list(path, markers, cancelled)
    }
}

fn gated(lister: Arc<GatedDisk>, held: &[&str]) -> (Rig, Win) {
    let rig = disk_rig_with(&["a", "b", "c"], 3, held, lister);
    rig.app.set_lib_export_dest(1);
    picked_over(rig, &[("a", 0)])
}

#[test]
fn library_export_take_in_worker_refusal_falls_back_once_shown_or_parked() {
    for parked in [false, true] {
        let disk = Arc::new(GatedDisk {
            refuse_intake: true,
            ..Default::default()
        });
        disk.intake.armed.store(true, Ordering::Release);
        let (rig, win) = gated(disk.clone(), &[]);
        let walks = WALKS_AGAIN.with(Cell::get);
        let session = rig.view.borrow().session_identity();
        win.with(&rig, le::go);
        if parked {
            library(&rig.app, false);
        }
        win.until(&rig, "the attempted take-in", |_| {
            disk.intake.entered.load(Ordering::Acquire)
        });
        assert_eq!(
            rig.view.borrow().session_identity(),
            session,
            "the worker got a request without a new walk"
        );
        assert_eq!(WALKS_AGAIN.with(Cell::get), walks);
        disk.intake.released.store(true, Ordering::Release);
        if parked {
            win.until(&rig, "the worker's deferred fallback", |w| {
                w.state.walk_wanted().is_some()
            });
            assert_eq!(
                win.state.walk_wanted().as_deref(),
                Some(rig.tree.root.as_path())
            );
            assert_eq!(rig.view.borrow().session_identity(), session);
            assert_eq!(WALKS_AGAIN.with(Cell::get), walks);
            library(&rig.app, true);
            rig.frame();
            win.with(&rig, le::step);
            assert_eq!(
                WALKS_AGAIN.with(Cell::get),
                walks + 1,
                "the first step after return"
            );
        }
        win.until(&rig, "one fallback walk", |_| {
            WALKS_AGAIN.with(Cell::get) == walks + 1
        });
        win.until(&rig, "the export after fallback", |_| {
            rig.view
                .borrow()
                .shown_snapshot()
                .is_some_and(|shown| exports_in(&shown, &rig.export_dir("a")))
        });
        assert_eq!(win.state.walk_wanted(), None);
        assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1);
    }
}

#[test]
fn library_export_take_in_two_results_share_the_in_flight_walk() {
    let disk = Arc::new(GatedDisk::default());
    disk.intake.armed.store(true, Ordering::Release);
    let (rig, win) = gated(disk.clone(), &[]);
    let walks = WALKS_AGAIN.with(Cell::get);
    let session = rig.view.borrow().session_identity();
    win.with(&rig, le::go);
    win.until(&rig, "the first intake request", |_| {
        disk.intake.entered.load(Ordering::Acquire)
    });

    win.result.lock().unwrap().take();
    rig.app.set_lib_export_dest(0);
    win.with(&rig, le::go);
    win.until(&rig, "the second result", |w| w.line().is_some());
    let root_export = rig.tree.root.join("export");
    assert!(root_export.join("p000000.jpg").is_file());
    assert!(!exports_in(&rig.shown(), &rig.export_dir("a")));
    disk.intake.released.store(true, Ordering::Release);

    win.until(&rig, "both export folders", |_| {
        let shown = rig.shown();
        exports_in(&shown, &rig.export_dir("a")) && exports_in(&shown, &root_export)
    });
    assert_eq!(rig.view.borrow().session_identity(), session);
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks);
}

#[test]
fn library_export_take_in_refusal_and_running_export_share_one_fallback() {
    let disk = Arc::new(GatedDisk {
        refuse_intake: true,
        ..Default::default()
    });
    disk.intake.armed.store(true, Ordering::Release);
    let (rig, win) = gated(disk.clone(), &[]);
    let walks = WALKS_AGAIN.with(Cell::get);
    win.with(&rig, le::go);
    win.until(&rig, "the first intake request", |_| {
        disk.intake.entered.load(Ordering::Acquire)
    });

    let writing = Arc::new(Gate::default());
    writing.armed.store(true, Ordering::Release);
    let writer_gate = writing.clone();
    *win.progress.before_publish.lock().unwrap() = Some(Box::new(move |progress| {
        writer_gate.wait(&|| progress.cancel.load(Ordering::Relaxed));
    }));
    win.result.lock().unwrap().take();
    rig.app.set_lib_export_dest(0);
    win.with(&rig, le::go);
    win.until(&rig, "the second run writing", |_| {
        writing.entered.load(Ordering::Acquire)
    });
    disk.intake.released.store(true, Ordering::Release);
    win.until(&rig, "a fallback for both changes", |w| {
        w.state.walk_wanted().is_some() || WALKS_AGAIN.with(Cell::get) != walks
    });
    let while_writing = WALKS_AGAIN.with(Cell::get);
    writing.released.store(true, Ordering::Release);
    assert_eq!(while_writing, walks);

    win.until(&rig, "the second result", |w| w.line().is_some());
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1);
    win.until(&rig, "both folders after the fallback", |_| {
        rig.view.borrow().shown_snapshot().is_some_and(|shown| {
            exports_in(&shown, &rig.export_dir("a"))
                && exports_in(&shown, &rig.tree.root.join("export"))
        })
    });
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1);
}

#[test]
fn library_export_take_in_can_join_a_fresh_walk_still_listing() {
    let disk = Arc::new(GatedDisk::default());
    let (rig, win) = gated(disk.clone(), &["a"]);
    let walks = WALKS_AGAIN.with(Cell::get);
    disk.discovery.armed.store(true, Ordering::Release);
    win.with(&rig, le::go);
    win.until(&rig, "the first result", |w| w.line().is_some());
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1);
    win.until(&rig, "the fresh walk waiting on discovery", |_| {
        disk.discovery.entered.load(Ordering::Acquire)
            && rig.view.borrow().shown_snapshot().is_some_and(|s| {
                s.progress == Progress::Walking
                    && s.order
                        .photos
                        .iter()
                        .any(|key| s.folders[&key.folder].path.ends_with("a"))
            })
    });
    // The windowless rig has no review-page worker during this partial walk.
    // Take the next selection from the photos that have already arrived.
    let chosen = rig.shown().order.photos[rig.rank_of("a", 0)];
    {
        let mut view = rig.view.borrow_mut();
        let s = view.session.as_mut().unwrap();
        let shown = s.shown.clone().unwrap();
        s.choice.sync(&shown);
        s.choice.toggle(&shown, chosen);
    }
    rig.app.set_filter_mode(5);
    win.until(&rig, "the second selection", |_| {
        rig.app.get_lib_count_out_col1() == 1
    });
    let session = rig.view.borrow().session_identity();
    win.result.lock().unwrap().take();
    rig.app.set_lib_export_dest(0);
    win.with(&rig, le::go);
    win.until(&rig, "the second result during discovery", |w| {
        w.line().is_some()
    });
    assert_eq!(rig.view.borrow().session_identity(), session);
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1);
    disk.discovery.released.store(true, Ordering::Release);
    win.until(&rig, "both folders after discovery", |_| {
        let shown = rig.shown();
        shown.progress == Progress::Finished
            && exports_in(&shown, &rig.export_dir("a"))
            && exports_in(&shown, &rig.tree.root.join("export"))
    });
    assert_eq!(rig.view.borrow().session_identity(), session);
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1);
}

#[test]
fn library_export_take_in_replacing_listed_files_with_a_record_needs_no_walk() {
    let (rig, win) = disk_picks(3, &[("a", 0)], &[]);
    win.with(&rig, le::go);
    win.until(&rig, "the first export", |_| {
        exports_in(&rig.shown(), &rig.export_dir("a"))
    });
    let walks = WALKS_AGAIN.with(Cell::get);
    let session = rig.view.borrow().session_identity();
    win.result.lock().unwrap().take();
    win.with(&rig, le::go);
    win.until(&rig, "the collision question", |_| {
        rig.app.get_confirm_kind() == 8
    });
    rig.app.set_confirm_kind(0);
    win.with(&rig, |w| le::answered(w, 2));
    win.until(&rig, "the replacement result", |w| w.line().is_some());
    assert_eq!(rig.view.borrow().session_identity(), session);
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks);
    assert_eq!(win.state.walk_wanted(), None);
}

#[test]
fn library_export_take_in_photo_view_rebuild_matches_latest_and_date_taken() {
    use crate::roll_model::{FolderOrder, FolderOrderMethod};
    let (rig, win) = disk_picks(3, &[("a", 0), ("a", 1)], &[]);
    let order = FolderOrder {
        method: FolderOrderMethod::Latest,
        descending: true,
    };
    let sort = (crate::support::SortMethod::Taken, false);
    let dates = |answers| {
        rig.view
            .borrow()
            .session
            .as_ref()
            .unwrap()
            .model
            .dates(answers);
    };
    {
        let view = rig.view.borrow();
        let model = &view.session.as_ref().unwrap().model;
        model.folder_order(order);
        model.folder_sort(sort);
    }
    let initial = rig.shown();
    let known = |key, stamp| (key, DateSlot::Known(stamp), 0);
    let before_dates: Vec<_> = initial
        .order
        .photos
        .iter()
        .map(|&key| {
            let folder = &initial.folders[&key.folder].path;
            let stamp = if folder.ends_with("a") {
                200
            } else if folder.ends_with("b") {
                300
            } else {
                100
            };
            known(key, stamp - i64::from(key.row))
        })
        .collect();
    dates(before_dates.clone());
    win.until(&rig, "the first date order", |_| {
        let shown = rig.shown();
        shown.folder_order == order
            && shown.folder_sort == sort
            && before_dates.iter().all(|&(key, date, _)| {
                shown.folders[&key.folder].record.date(key.row as usize) == date
            })
    });
    let before = rig.shown();
    assert!(before.folders[&before.order.photos[0].folder]
        .path
        .ends_with("b"));

    win.with(&rig, le::go);
    let export = rig.export_dir("a");
    win.until(&rig, "the export with unread dates", |_| {
        exports_in(&rig.shown(), &export)
    });
    let unread = rig.shown();
    let export_keys: Vec<_> = unread
        .order
        .photos
        .iter()
        .copied()
        .filter(|key| unread.folders[&key.folder].path.as_path() == export)
        .collect();
    assert_eq!(export_keys.len(), 2);
    assert!(export_keys
        .iter()
        .all(|key| unread.folders[&key.folder].record.date(key.row as usize) == DateSlot::Unread));
    assert_eq!(
        crate::library_open::tests::rebuild_folder_photos(unread.clone()),
        *unread.order.photos,
        "the unread export leaves the first walk's date order settled"
    );
    let member = rig.tree.root.join("b");
    assert_eq!(
        crate::library_open::tests::follow_folder_photos_after_member_scan(
            before.clone(),
            unread.clone(),
            &member
        ),
        *unread.order.photos,
        "a member rescan also follows the new folder"
    );

    // The newest dates would move the shoot above b on a fresh walk.
    let answers = vec![known(export_keys[0], 501), known(export_keys[1], 500)];
    dates(answers.clone());
    win.until(&rig, "the export's settled dates", |_| {
        let shown = rig.shown();
        answers
            .iter()
            .all(|&(key, date, _)| shown.folders[&key.folder].record.date(key.row as usize) == date)
    });
    let settled = rig.shown();
    assert!(settled.folders[&settled.order.photos[0].folder]
        .path
        .ends_with("b"));
    assert!(settled.order.ranks[&export_keys[1]] < settled.order.ranks[&export_keys[0]]);
    assert_eq!(
        crate::library_open::tests::rebuild_folder_photos(settled.clone()),
        *settled.order.photos,
        "the settled export matches the Library's published order"
    );
    assert_eq!(
        crate::library_open::tests::follow_folder_photos_after_member_scan(
            before,
            settled.clone(),
            &member
        ),
        *settled.order.photos,
        "a member rescan also follows the settled folder"
    );
}

#[test]
fn arrivals_add_keeps_place_outline_and_choice_in_a_shown_folder() {
    let rig = disk_rig(&["a", "b", "c"], 40, &[]);
    rig.app.invoke_roll_seek(0.5);
    rig.frames(3);
    rig.outline(rig.rank_of("b", 7));
    let chosen = rig.shown().order.photos[rig.rank_of("b", 9)];
    {
        let mut view = rig.view.borrow_mut();
        let s = view.session.as_mut().unwrap();
        let shown = s.shown.clone().unwrap();
        s.choice.sync(&shown);
        s.choice.toggle(&shown, chosen);
    }
    rig.frames(2);
    let before = rig.shown();
    let place = anchor(&rig);
    let outlined = before.order.photos[rig.current().unwrap()];
    fs::write(rig.tree.root.join("b/first.jpg"), jpeg(12, 8)).unwrap();
    {
        let view = rig.view.borrow();
        let model = &view.session.as_ref().unwrap().model;
        model
            .new_photo_events()
            .unwrap()
            .changed(rig.tree.root.join("b/first.jpg"));
        model.arrivals_barrier();
        assert_eq!(view.pending_photos(0), (1, true));
        assert_eq!(view.pending_photos(1), (1, false));
        assert_eq!(rig.shown().order.photos.len(), 120);
        view.window_returned();
        model.arrivals_barrier();
        assert_eq!(view.pending_photos(1), (0, true));
    }
    rig.until(121);
    let after = rig.shown();
    let added = after.order.photos[rig.rank_of("b", 40)];
    assert_eq!(
        after.folders[&added.folder].record.name(added.row as usize),
        "first"
    );
    assert!(after.order.ranks[&added] < rig.rank_of("b", 0));
    for key in [outlined, chosen, place.photo] {
        let shot = |s: &RollSnapshot| {
            let node = &s.folders[&key.folder];
            node.record.shot(&node.path, key.row as usize).jpg
        };
        assert_eq!(shot(&before), shot(&after));
    }
    assert_eq!(after.order.photos[rig.current().unwrap()], outlined);
    let now = anchor(&rig);
    assert_eq!(now.photo, place.photo);
    assert!((now.offset - place.offset).abs() < 0.5);
    let view = rig.view.borrow();
    let s = view.session.as_ref().unwrap();
    assert_eq!(s.choice.len(), 1);
    assert!(s.choice.contains(&after, chosen));
    assert_eq!(view.pending_photos(1), (0, true));
    assert!(view.photo_is_new(added));
    assert!(!view.photo_is_new(chosen));
    drop(view);
    // A fresh walk of this root gives the file a different row number.
    rig.view.borrow_mut().walk_again(&rig.app);
    rig.until(121);
    let rewalked = rig.shown();
    let first = *rewalked
        .order
        .photos
        .iter()
        .find(|key| rewalked.folders[&key.folder].record.name(key.row as usize) == "first")
        .unwrap();
    assert!(rig.view.borrow().photo_is_new(first));
    let child_root = rig.tree.root.join("b");
    let mut view = rig.view.borrow_mut();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        view.frame(&rig.app, Some(&child_root));
        if let Some(new_root) = view
            .shown_snapshot()
            .filter(|s| s.progress == Progress::Finished)
        {
            let same_file = *new_root
                .order
                .photos
                .iter()
                .find(|key| new_root.folders[&key.folder].record.name(key.row as usize) == "first")
                .unwrap();
            assert!(
                !view.photo_is_new(same_file),
                "a different root owns its own marks"
            );
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}
