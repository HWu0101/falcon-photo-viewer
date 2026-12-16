use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "falcon-pins-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn store(&self) -> Store {
        Store {
            file: self.0.join(FILE_NAME),
        }
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn done(rx: mpsc::Receiver<Vec<PathBuf>>) -> Vec<PathBuf> {
    rx.recv_timeout(Duration::from_secs(10)).unwrap()
}

#[test]
fn pinned_round_trip_in_pin_order() {
    let p = Profile::new();
    let s = p.store();
    let folders = ["Zulu", "Alpha", "Beta"].map(|n| p.0.join(n));
    for f in &folders {
        done(s.pin(f.clone()));
    }
    assert_eq!(done(p.store().list()), folders);
    assert_eq!(
        serde_json::from_slice::<Saved>(&fs::read(s.file).unwrap())
            .unwrap()
            .version,
        1
    );
}

#[test]
fn pinned_another_spelling_keeps_the_original() {
    let p = Profile::new();
    let s = p.store();
    let original = p.0.join("Gallery");
    done(s.pin(original.clone()));
    let spelling = if cfg!(windows) {
        p.0.join("gALLery")
    } else {
        p.0.join("./Gallery/")
    };
    assert_eq!(done(s.pin(spelling.clone())), [original]);
    assert!(done(s.unpin(spelling)).is_empty());
}

fn edit_accented_pin(rule: PinRule, saved: Vec<PathBuf>, action: Action) -> Vec<PathBuf> {
    let profile = Profile::new();
    let file = profile.store().file;
    save_to(&file, saved, &mut write_atomic).unwrap();
    let request = Request { file, action, reply: mpsc::channel().0 };
    let result = request.transaction(&mut write_atomic, rule).unwrap();
    assert_eq!(load_from(&request.file).unwrap(), result);
    result
}

// FALSIFIER: compare the exact stored spelling of the requested Unpin path.
#[test]
fn on_mac_unpin_removes_a_pin_with_the_other_accent_spelling() {
    let joined = PathBuf::from("generated/Caf\u{E9}");
    let separate = PathBuf::from("generated/Cafe\u{301}");
    assert!(edit_accented_pin(PinRule::Mac, vec![joined], Action::Unpin(separate)).is_empty());
}

// FALSIFIER: remove only the exact spelling when both forms were saved.
#[test]
fn on_mac_unpin_removes_both_saved_spellings_and_keeps_the_plain_name() {
    let joined = PathBuf::from("generated/Caf\u{E9}");
    let separate = PathBuf::from("generated/Cafe\u{301}");
    let plain = PathBuf::from("generated/Cafe");
    let result = edit_accented_pin(
        PinRule::Mac, vec![joined, separate.clone(), plain.clone()], Action::Unpin(separate),
    );
    assert_eq!(result, [plain]);
}

// FALSIFIER: compare the exact stored spelling when checking for a duplicate pin.
#[test]
fn on_mac_pinning_the_other_accent_spelling_keeps_only_the_original() {
    let joined = PathBuf::from("generated/Caf\u{E9}");
    let separate = PathBuf::from("generated/Cafe\u{301}");
    for (rule, expected) in [
        (PinRule::Windows, vec![joined.clone(), separate.clone()]),
        (PinRule::Mac, vec![joined.clone()]),
    ] {
        assert_eq!(edit_accented_pin(rule, vec![joined.clone()], Action::Pin(separate.clone())), expected);
    }
}

#[test]
fn pinned_broken_list_is_preserved_before_next_pin() {
    let p = Profile::new();
    let s = p.store();
    fs::write(&s.file, b"unfinished json").unwrap();
    assert!(done(s.list()).is_empty());
    done(s.pin(p.0.join("Next")));
    assert_eq!(
        fs::read(p.0.join("pinned_folders.json.corrupt")).unwrap(),
        b"unfinished json"
    );
    File::create(&s.file)
        .unwrap()
        .set_len(CONFIG_MAX_BYTES + 1)
        .unwrap();
    assert!(done(s.list()).is_empty());
    assert!(s.pin(p.0.join("Later")).recv().is_err());
    assert_eq!(fs::metadata(&s.file).unwrap().len(), CONFIG_MAX_BYTES + 1);
}

#[test]
fn pinned_two_windows_edit_current_disk_list() {
    let p = Profile::new();
    let (a, b) = (p.store(), p.store());
    assert!(done(a.list()).is_empty());
    assert!(done(b.list()).is_empty());
    let [first, second] = ["First", "Second"].map(|n| p.0.join(n));
    // Window A is at its final write. B queues a pin on another worker while A still
    // holds the sibling lock. Replacing the JSON must happen before that lock releases.
    let (reply, a_done) = mpsc::channel();
    let a_request = Request {
        file: a.file.clone(),
        action: Action::Pin(first.clone()),
        reply,
    };
    let mut b_done = None;
    a_request
        .run(&mut |path, bytes| {
            let other_handle = OpenOptions::new()
                .read(true)
                .write(true)
                .open(path.with_extension("lock"))?;
            assert!(
                matches!(other_handle.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
                "the write escaped the cross-window lock"
            );
            b_done = Some(b.pin(second.clone()));
            write_atomic(path, bytes)
        })
        .unwrap();
    assert_eq!(done(a_done), std::slice::from_ref(&first));
    assert_eq!(done(b_done.unwrap()), [first.clone(), second.clone()]);
    assert_eq!(done(a.unpin(second)), std::slice::from_ref(&first));
    assert_eq!(done(b.list()), [first]);
}

#[test]
fn pinned_pin_and_unpin_write_off_the_calling_thread() {
    let p = Profile::new();
    let s = p.store();
    let folder = p.0.join("Trip");
    let before = CALLER_WRITES.get();
    done(s.pin(folder.clone()));
    assert_eq!(load_from(&s.file).unwrap(), std::slice::from_ref(&folder));
    assert_eq!(CALLER_WRITES.get(), before);
    done(s.unpin(folder));
    assert!(load_from(&s.file).unwrap().is_empty());
    assert_eq!(CALLER_WRITES.get(), before);
}

#[test]
fn the_menus_pin_property_and_start_model_follow_the_store() {
    use crate::folder_facts::FolderFacts;
    use slint::Model;
    use std::{cell::RefCell, rc::Rc, time::Instant};
    let profile = Profile::new();
    let store = profile.store();
    let [a, b] = ["First", "Second"].map(|n| profile.0.join(n));
    for p in [&a, &b] {
        fs::create_dir(p).unwrap();
    }
    let app = crate::test_rig::bare();
    let service = FolderFacts::for_test();
    let state = Rc::new(RefCell::new(screen::State::new(Some(store.clone()))));
    let opened = Rc::new(RefCell::new(Vec::new()));
    screen::wire(&app, &state, {
        let opened = opened.clone();
        Rc::new(move |p| opened.borrow_mut().push(p))
    });
    // `menu`: the folder of the title bar's folder menu (`row-menu-path`), as its press sets it.
    let settle = |start, menu: Option<&Path>| {
        app.set_row_menu_path(menu.map(|p| p.to_string_lossy().as_ref().into()).unwrap_or_default());
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            state.borrow_mut().tick(&app, &service, start, None);
            if !state.borrow().pending() {
                break;
            }
            assert!(Instant::now() < until, "pin state did not settle");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    settle(false, Some(&a));
    assert!(!app.get_row_menu_pinned());
    app.invoke_pin_folder(a.to_string_lossy().as_ref().into());
    settle(false, Some(&a));
    assert!(app.get_row_menu_pinned());
    settle(false, Some(&b));
    assert!(!app.get_row_menu_pinned());
    settle(false, Some(&a));
    assert!(app.get_row_menu_pinned());
    app.invoke_unpin_folder(a.to_string_lossy().as_ref().into());
    settle(false, Some(&a));
    assert!(!app.get_row_menu_pinned());

    // Another window made the pin. Opening this menu asks for a new on-disk list.
    done(store.pin(a.clone()));
    app.set_row_menu_pin_known(false);
    app.invoke_refresh_row_menu_pin();
    app.set_row_menu_open(true);
    settle(false, Some(&a));
    assert!(app.get_row_menu_pin_known());
    assert!(app.get_row_menu_pinned());
    app.set_row_menu_open(false);
    done(store.pin(b.clone()));
    settle(true, None);
    assert!(app.get_start_screen_shown() && !app.get_row_menu_pinned());
    let rows = app.get_pinned_folder_cards();
    assert_eq!(rows.row_count(), 2);
    let first = rows.row_data(0).unwrap();
    assert!(first.available && first.availability_known && first.counted);
    assert_eq!(first.covers.row_count(), 3);
    app.invoke_open_pinned_folder(first.path);
    assert_eq!(opened.borrow().as_slice(), std::slice::from_ref(&a));
    settle(false, Some(&a));
    assert!(!app.get_start_screen_shown());
    assert_eq!(app.get_pinned_folder_cards().row_count(), 0);
    done(store.unpin(b));
    settle(true, None);
    assert_eq!(app.get_pinned_folder_cards().row_count(), 1);
}

#[test]
fn pinned_unpin_and_pin_keep_completed_start_cards() {
    use crate::{folder_facts::FolderFacts, ui};
    use i_slint_core::model::{ModelChangeListener, ModelChangeListenerContainer};
    use slint::Model;
    use std::{cell::RefCell, pin::Pin, rc::Rc, time::Instant};

    #[derive(Debug, PartialEq, Eq)]
    enum Edit {
        Add(usize, usize),
        Remove(usize, usize),
        Change(usize),
        Reset,
    }
    #[derive(Default)]
    struct Edits(RefCell<Vec<Edit>>);
    impl ModelChangeListener for Edits {
        fn row_added(self: Pin<&Self>, index: usize, count: usize) {
            self.0.borrow_mut().push(Edit::Add(index, count));
        }
        fn row_removed(self: Pin<&Self>, index: usize, count: usize) {
            self.0.borrow_mut().push(Edit::Remove(index, count));
        }
        fn row_changed(self: Pin<&Self>, index: usize) {
            self.0.borrow_mut().push(Edit::Change(index));
        }
        fn reset(self: Pin<&Self>) {
            self.0.borrow_mut().push(Edit::Reset);
        }
    }

    let profile = Profile::new();
    let store = profile.store();
    let paths = ["First", "Second", "Third", "Fourth"].map(|n| profile.0.join(n));
    for (i, path) in paths.iter().enumerate() {
        fs::create_dir(path).unwrap();
        for j in 0..3 {
            let file = fs::File::create(path.join(format!("photo{j}.png"))).unwrap();
            let mut encoder = png::Encoder::new(file, 2, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.write_header().unwrap().write_image_data(&[20 + i as u8, j, 60].repeat(2)).unwrap();
        }
        fs::write(
            path.join(crate::support::SELECTION_FILE),
            br#"{"photos":{"photo1":{"flag":true}}}"#,
        ).unwrap();
    }
    let block = paths[0].join("Child");
    fs::create_dir_all(block.join("Grandchild")).unwrap();
    for path in &paths[..3] {
        done(store.pin(path.clone()));
    }
    let app = crate::test_rig::bare();
    let service = FolderFacts::for_test();
    let state = Rc::new(RefCell::new(screen::State::new(Some(store.clone()))));
    screen::wire(&app, &state, Rc::new(|_| {}));
    let tick = || state.borrow_mut().tick(&app, &service, true, None);
    let settle = || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while state.borrow().pending() {
            tick();
            assert!(Instant::now() < deadline, "pinned cards did not settle");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    app.invoke_pinned_folders_viewport(0, 4);
    tick();
    settle();
    let rows = app.get_pinned_folder_cards();
    assert_eq!(rows.row_count(), 3);
    let complete = |row: &ui::PinnedFolderCard, i: usize| {
        assert_eq!(row.path.as_str(), paths[i].to_string_lossy());
        assert!(row.counted, "surviving card lost its count on the edit tick");
        assert_eq!(row.photos, 3);
        assert!(row.marks_known);
        assert_eq!(row.picks, 1);
        assert_eq!(row.blocks.row_count(), usize::from(i == 0));
        if let Some(child) = row.blocks.row_data(0) {
            assert!(child.counted);
            assert_eq!(child.cells.row_data(0), Some(5));
        }
        for (j, cover) in row.covers.iter().enumerate() {
            assert_eq!(cover.state, 1);
            let pixels = cover.thumb.to_rgba8().expect("surviving cover lost its pixels on the edit tick");
            assert_eq!(&pixels.as_bytes()[..4], &[20 + i as u8, j as u8, 60, 255]);
        }
    };
    for (i, row) in rows.iter().enumerate() {
        complete(&row, i);
    }
    assert_eq!(service.listing_count(), 5);
    let edits = Box::pin(ModelChangeListenerContainer::new(Edits::default()));
    rows.model_tracker().attach_peer(edits.as_ref().model_peer());
    let take_edits = || std::mem::take(&mut *edits.as_ref().get().0.borrow_mut());

    // Falsifier: recreate the feeder and reset the whole model when the store replies.
    app.invoke_unpin_folder(paths[1].to_string_lossy().as_ref().into());
    // The store is FIFO. Its later list reply fences the edit without a spare screen tick.
    assert!(done(store.list()).iter().eq([&paths[0], &paths[2]]));
    tick();
    assert_eq!(rows.row_count(), 2);
    complete(&rows.row_data(0).unwrap(), 0);
    complete(&rows.row_data(1).unwrap(), 2);
    assert_eq!(take_edits(), [Edit::Remove(1, 1)]);
    settle();
    assert_eq!(service.listing_count(), 5);
    assert!(take_edits().is_empty());

    app.invoke_pin_folder(paths[3].to_string_lossy().as_ref().into());
    assert!(done(store.list()).iter().eq([&paths[0], &paths[2], &paths[3]]));
    tick();
    assert_eq!(rows.row_count(), 3);
    complete(&rows.row_data(0).unwrap(), 0);
    complete(&rows.row_data(1).unwrap(), 2);
    let added = rows.row_data(2).unwrap();
    assert_eq!(added.path.as_str(), paths[3].to_string_lossy());
    assert!(!added.availability_known && !added.counted && !added.marks_known);
    assert!(added.covers.iter().all(|cover| cover.state == 0));
    assert_eq!(take_edits(), [Edit::Add(2, 1)]);
    settle();
    complete(&rows.row_data(2).unwrap(), 3);
    assert_eq!(service.listing_count(), 6);
    assert!(take_edits().iter().all(|edit| *edit == Edit::Change(2)));
}

#[test]
fn pinned_activation_refreshes_only_changed_cards_and_sleeps_off_screen() {
    use crate::folder_facts::FolderFacts;
    use i_slint_core::model::{ModelChangeListener, ModelChangeListenerContainer};
    use slint::Model;
    use std::{cell::RefCell, pin::Pin, rc::Rc, time::Instant};

    #[derive(Default)]
    struct Changed(RefCell<Vec<usize>>);
    impl ModelChangeListener for Changed {
        fn row_changed(self: Pin<&Self>, index: usize) {
            self.0.borrow_mut().push(index);
        }
        fn row_added(self: Pin<&Self>, _: usize, _: usize) {
            panic!("availability changed the pin list");
        }
        fn row_removed(self: Pin<&Self>, _: usize, _: usize) {
            panic!("availability changed the pin list");
        }
        fn reset(self: Pin<&Self>) {
            panic!("availability reset the card model");
        }
    }

    let profile = Profile::new();
    let store = profile.store();
    let [present, missing] = ["Present", "Unplugged"].map(|name| profile.0.join(name));
    let fill = |folder: &Path| {
        fs::create_dir(folder).unwrap();
        let file = fs::File::create(folder.join("photo.png")).unwrap();
        let mut encoder = png::Encoder::new(file, 2, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header().unwrap().write_image_data(&[20, 30, 40, 20, 30, 40]).unwrap();
    };
    fill(&present);
    fill(&present.join("Block"));
    done(store.pin(present.clone()));
    done(store.pin(missing.clone()));
    let app = crate::test_rig::bare();
    let service = FolderFacts::for_test();
    let state = Rc::new(RefCell::new(screen::State::new(Some(store))));
    screen::wire(&app, &state, Rc::new(|_| {}));
    app.invoke_pinned_folders_viewport(0, 2);
    let settle = |shown| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            state.borrow_mut().tick(&app, &service, shown, None);
            if !state.borrow().pending() {
                break;
            }
            assert!(Instant::now() < deadline, "pinned availability did not settle");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let activate = state.borrow().activation_notifier();
    settle(true);
    let rows = app.get_pinned_folder_cards();
    let initial = rows.row_data(1).unwrap();
    assert!(initial.availability_known && !initial.available && !initial.counted);
    assert_eq!(service.listing_count(), 2);

    let listener = Box::pin(ModelChangeListenerContainer::new(Changed::default()));
    rows.model_tracker().attach_peer(listener.as_ref().model_peer());
    let take_changes = || std::mem::take(&mut *listener.as_ref().get().0.borrow_mut());

    // Falsifiers: ignore the activation, or rebuild/relist other cards when one becomes readable.
    fill(&missing);
    settle(true);
    assert!(!rows.row_data(1).unwrap().available, "an idle tick must not probe");
    activate();
    settle(true);
    let recovered = rows.row_data(1).unwrap();
    assert!(recovered.available && recovered.counted);
    assert_eq!(recovered.photos, 1);
    let picture = recovered.covers.row_data(0).unwrap().thumb.to_rgba8().unwrap();
    assert_eq!(&picture.as_bytes()[..4], &[20, 30, 40, 255]);
    let changes = take_changes();
    assert!(!changes.is_empty() && changes.into_iter().all(|i| i == 1));
    assert_eq!(service.listing_count(), 3);

    let unchanged = rows.row_data(0).unwrap();
    assert_eq!(unchanged.covers.row_data(0).unwrap().state, 1);
    assert!(unchanged.blocks.row_data(0).unwrap().counted);
    fs::copy(missing.join("photo.png"), missing.join("earlier.png")).unwrap();
    fs::write(missing.join(crate::support::SELECTION_FILE), br#"{"photos":{"photo":{"flag":true}}}"#).unwrap();
    settle(true);
    assert_eq!(rows.row_data(1).unwrap().photos, 1, "idle ticks keep the old count");
    activate();
    state.borrow_mut().tick(&app, &service, true, None);
    let first = rows.row_data(1).unwrap();
    assert_eq!((first.photos, first.picks), (1, 0));
    assert_eq!(first.covers, recovered.covers);
    settle(true);
    let updated = rows.row_data(1).unwrap();
    assert!(updated.available);
    assert_eq!((updated.photos, updated.picks), (2, 1));
    assert_eq!(updated.covers.row_data(1).unwrap().state, 1, "the added photo has a cover");
    let still = rows.row_data(0).unwrap();
    assert_eq!(still.covers, unchanged.covers);
    assert_eq!(still.blocks, unchanged.blocks);
    let changes = take_changes();
    assert!(!changes.is_empty() && changes.into_iter().all(|i| i == 1));
    assert_eq!(service.listing_count(), 4, "only the changed pin is listed again");

    // Falsifier: clear the last known details when the path stops answering.
    fs::remove_dir_all(&missing).unwrap();
    activate();
    settle(true);
    let removed = rows.row_data(1).unwrap();
    assert!(removed.availability_known && !removed.available && removed.counted);
    assert_eq!(removed.photos, 2);
    assert_eq!(removed.covers.row_data(0).unwrap().thumb.to_rgba8().unwrap().as_bytes(), picture.as_bytes());
    assert_eq!(take_changes(), [1]);
    assert_eq!(service.listing_count(), 4);
    activate();
    settle(true);
    assert!(take_changes().is_empty(), "an unchanged answer must not write a row");
    assert!(!state.borrow().pending());

    // A Library drive notification alone (`volumes_may_have_changed`) does not refresh the
    // start screen: the pins' own notice does (`pin_notice`). Activation still discovers the change.
    fill(&missing);
    crate::roll_volumes::volumes_may_have_changed(Vec::new());
    settle(true);
    assert!(!rows.row_data(1).unwrap().available, "a Library drive signal alone refreshed a pin");
    activate();
    settle(true);
    assert!(rows.row_data(1).unwrap().available);
    fs::remove_dir_all(&missing).unwrap();
    activate();
    settle(true);

    #[cfg(windows)]
    {
        let broadcast = |event, device_type| {
            let volume = [20u32, device_type, 0, 1, 0];
            // The synthetic payload has the same header and lifetime as the WM_DEVICECHANGE data.
            unsafe { crate::roll_volumes::note_device_change(event, volume.as_ptr() as isize) };
        };
        fill(&missing);
        broadcast(0x8000, 5); // Device interface, not a volume.
        settle(true);
        assert!(!rows.row_data(1).unwrap().available);
        broadcast(0x8000, 2); // Volume arrival.
        settle(true);
        assert!(rows.row_data(1).unwrap().available);
        fs::remove_dir_all(&missing).unwrap();
        broadcast(0x8004, 2); // Volume removal.
        settle(true);
        assert!(!rows.row_data(1).unwrap().available);
    }

    let listed = service.listing_count();
    drop(listener);
    settle(false);
    fill(&missing);
    activate();
    state.borrow_mut().tick(&app, &service, false, None);
    assert!(!state.borrow().pending(), "a hidden start screen must not queue probes");
    assert_eq!(app.get_pinned_folder_cards().row_count(), 0);
    assert_eq!(service.listing_count(), listed);
}

#[test]
fn pinned_activation_does_not_stack() {
    use crate::folder_facts::{Folder, FolderFacts, Own};
    use std::{cell::RefCell, rc::Rc, sync::Mutex, time::Instant};

    let profile = Profile::new();
    let store = profile.store();
    let folder = profile.0.join("Pinned");
    fs::create_dir(&folder).unwrap();
    done(store.pin(folder));
    let (entered, probes) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let held = Mutex::new(held);
    let service = FolderFacts::for_test_with_pin_probe(move |path, _| {
        entered.send(()).unwrap();
        let _ = held.lock().unwrap().recv();
        Folder { name: "Pinned".into(), path: path.to_owned(), own: Own::Ordinary, readable: true, cloud: false }
    });
    let app = crate::test_rig::bare();
    let state = Rc::new(RefCell::new(screen::State::new(Some(store))));
    let activate = state.borrow().activation_notifier();
    let tick = || state.borrow_mut().tick(&app, &service, true, None);
    let await_probe = || {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            tick();
            if probes.try_recv().is_ok() {
                break;
            }
            assert!(Instant::now() < deadline, "the pin probe never started");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let settle = || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while state.borrow().pending() {
            tick();
            assert!(Instant::now() < deadline, "the pin probe never settled");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    await_probe();
    release.send(()).unwrap();
    settle();

    activate();
    await_probe();
    activate();
    tick();
    drop(release);
    settle();
    assert_eq!(probes.try_iter().count(), 0, "the second activation must not queue another probe");
}
