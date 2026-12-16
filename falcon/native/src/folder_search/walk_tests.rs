use super::*;
use falcon_decode::{
    dir_class::Platform,
    walk::{DiskLister, RootFacts},
    FolderScan, SubDir, WalkListing,
};
use std::{
    collections::HashMap,
    ffi::OsString,
    io,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

fn read_results(walk: &NamesWalk, roots: usize) -> Vec<Folder> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut folders = Vec::new();
    let mut finished = 0;
    while finished < roots && Instant::now() < deadline {
        match walk.try_recv() {
            Ok(Arrival::Row(folder)) => folders.push(folder),
            Ok(Arrival::FinishedRoot) => finished += 1,
            Err(mpsc::TryRecvError::Empty) => thread::sleep(Duration::from_millis(2)),
            Err(mpsc::TryRecvError::Disconnected) => break,
        }
    }
    assert_eq!(finished, roots, "each added root settles once");
    folders
}

#[derive(Default)]
struct Entries {
    children: HashMap<PathBuf, Vec<SubDir>>,
    calls: Mutex<Vec<PathBuf>>,
}

impl Lister for Entries {
    fn list(&self, _: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        panic!("search must only use directory entries")
    }

    fn root(&self, _: &Path) -> RootFacts {
        RootFacts::default()
    }

    fn entries(&self, dir: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        self.calls.lock().unwrap().push(dir.to_owned());
        Ok(empty_listing(self.children.get(dir).cloned().unwrap_or_default()))
    }
}

fn subdir(name: &str, attrs: u32) -> SubDir {
    SubDir {
        name: OsString::from(name),
        attrs,
        link: false,
        dev: None,
        st_flags: 0,
    }
}

fn empty_listing(subdirs: Vec<SubDir>) -> WalkListing {
    let scan = FolderScan {
        shots: Vec::new(),
        appledouble: 0,
        metadata: Default::default(),
        enumerate_ms: 0,
        headers_ms: 0,
        finish_ms: 0,
        header_reads: 0,
        readers: 0,
        changed_sources: Default::default(),
    };
    WalkListing {
        scan,
        subdirs,
        markers: Vec::new(),
    }
}

fn config() -> WalkConfig {
    let mut config = crate::roll_view::app_walk_config();
    config.platform = Platform::Windows;
    config.limits.pool = 1;
    config
}

#[test]
// Fails if the walk drops its continuation or sheds the own-folder tags and counts.
fn real_entries_walks_to_depth_and_keeps_counts_and_own_kind() {
    let root = std::env::temp_dir().join(format!("falcon-search-walk-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    let picks = root.as_path().join("Picks");
    let leaf = picks.join("folder").join("delivery");
    std::fs::create_dir_all(&leaf).unwrap();
    std::fs::write(leaf.join("picture.jpg"), []).unwrap();
    std::fs::write(leaf.join(crate::support::EXPORT_MANIFEST_FILE), []).unwrap();
    let mut config = config();
    config.limits.folders = 2;
    config.limits.depth = 1;
    let walk = NamesWalk::with_lister(Arc::new(DiskLister), config, false);
    assert!(walk.add(root.as_path().to_owned(), Some(&picks)));
    let rows = read_results(&walk, 1);
    assert_eq!(rows.len(), 4);
    let pick = rows.iter().find(|row| row.path == picks).unwrap();
    assert!(pick.tags.contains(Tags::PICKS));
    assert_eq!(
        pick.state,
        State::Complete {
            photos: 0,
            subfolders: 1,
            all_online_only: false
        }
    );
    let end = rows.iter().find(|row| row.path == leaf).unwrap();
    assert!(end.tags.contains(Tags::EXPORT));
    assert_eq!(
        end.state,
        State::Complete {
            photos: 1,
            subfolders: 0,
            all_online_only: false
        }
    );
}

#[test]
// Fails if visited descendants are dispatched again or pruned before their parent's direct count.
fn pin_inside_reach_and_reach_inside_pin_are_each_listed_once_when_widening() {
    let top = PathBuf::from("top");
    let reach = top.join("reach");
    let pin = reach.join("pin");
    let leaf = pin.join("leaf");
    let beside = top.join("beside");
    let entries = Arc::new(Entries {
        children: HashMap::from([
            (top.clone(), vec![subdir("reach", 0), subdir("beside", 0)]),
            (reach.clone(), vec![subdir("pin", 0)]),
            (pin.clone(), vec![subdir("leaf", 0)]),
        ]),
        ..Entries::default()
    });
    let walk = NamesWalk::with_lister(entries.clone(), config(), false);
    assert!(walk.add(reach.clone(), Some(&pin)));
    let pin_request = if cfg!(windows) { reach.join("PIN") } else { pin.clone() };
    assert!(walk.add(pin_request, None));
    assert_eq!(read_results(&walk, 2).len(), 3);
    assert!(walk.add(top.clone(), None));
    let wider = read_results(&walk, 1);
    assert_eq!(wider.len(), 2);
    let root = wider.iter().find(|row| row.path == top).unwrap();
    assert_eq!(
        root.state,
        State::Complete {
            photos: 0,
            subfolders: 2,
            all_online_only: false
        }
    );
    assert_eq!(*entries.calls.lock().unwrap(), [reach, pin, leaf, top, beside]);
}

#[test]
// Fails if the coordinator drops serve-first priority or enters the tagged cloud child.
fn a_raised_subtree_is_listed_first_and_a_cloud_child_is_reported_without_entry() {
    #[cfg(windows)]
    let scratch = crate::folder_opening::cloud_fixture();
    #[cfg(windows)]
    let root = {
        let opened = scratch.root.join("shown");
        falcon_decode::FolderCatalogue::read_cloud_open(Platform::HERE, &opened, || false).unwrap().unwrap();
        assert_eq!(falcon_decode::walk::guard_entries_under(&scratch.root), 1);
        scratch.root.join("other")
    };
    #[cfg(not(windows))]
    let root = PathBuf::from("top");
    let cloud = root.join("cloud");
    let near = root.join("near");
    let entries = Arc::new(Entries {
        children: HashMap::from([
            (
                root.clone(),
                vec![subdir("away", 0), subdir("near", 0), subdir("cloud", 0x0040_0000)],
            ),
            (near.clone(), vec![subdir("leaf", 0)]),
        ]),
        ..Entries::default()
    });
    let walk = NamesWalk::with_lister(entries.clone(), config(), false);
    assert!(walk.add(root.clone(), Some(&near)));
    let rows = read_results(&walk, 1);
    assert_eq!(rows.len(), 5);
    assert_eq!(
        rows.iter().find(|row| row.path == cloud).unwrap().state,
        State::InTheCloud
    );
    assert_eq!(
        *entries.calls.lock().unwrap(),
        [root.clone(), near.clone(), near.join("leaf"), root.join("away")]
    );
    #[cfg(windows)]
    assert_eq!(falcon_decode::walk::guard_entries_under(&scratch.root), 1);
}

struct HeldListing {
    started: mpsc::Sender<()>,
    finished: mpsc::Sender<bool>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl Lister for HeldListing {
    fn root(&self, _: &Path) -> RootFacts {
        RootFacts::default()
    }

    fn list(&self, _: &Path, _: &[&str], _: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        panic!("search must only use directory entries")
    }

    fn entries(&self, _: &Path, _: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        self.started.send(()).unwrap();
        let _ = self.release.lock().unwrap().recv();
        self.finished.send(cancelled()).unwrap();
        Ok(empty_listing(Vec::new()))
    }
}

#[test]
// Fails if the coordinator waits for an abandoned listing before finishing its root.
fn a_never_answering_listing_settles_without_waiting_for_its_thread() {
    let (started, ready) = mpsc::channel();
    let (finished, done) = mpsc::channel();
    let (release, parked) = mpsc::channel();
    let mut config = config();
    config.limits.listing_allowed = Duration::from_millis(300);
    let walk = NamesWalk::with_lister(
        Arc::new(HeldListing {
            started,
            finished,
            release: Mutex::new(parked),
        }),
        config,
        false,
    );
    assert!(walk.add("host".into(), None));
    ready.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(read_results(&walk, 1)[0].state, State::NotAnswering);
    assert!(matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)));
    release.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(2)).unwrap();
}

#[test]
// Fails if drop omits cancellation or joins the listing thread.
fn dropping_the_walk_cancels_a_listing_without_joining_it() {
    let (started, ready) = mpsc::channel();
    let (finished, done) = mpsc::channel();
    let (release, parked) = mpsc::channel();
    let walk = NamesWalk::with_lister(
        Arc::new(HeldListing {
            started,
            finished,
            release: Mutex::new(parked),
        }),
        config(),
        false,
    );
    assert!(walk.add("host".into(), None));
    ready.recv_timeout(Duration::from_secs(2)).unwrap();
    drop(walk);
    release.send(()).unwrap();
    assert!(done.recv_timeout(Duration::from_secs(2)).unwrap());
}
