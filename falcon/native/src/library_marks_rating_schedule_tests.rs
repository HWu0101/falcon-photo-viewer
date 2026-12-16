//! Disk and ordering checks for bulk Library rating saves. Measurements are opt-in.
use super::*;
use crate::support::WriteMsg;
use std::{
    io,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

fn physical_tree(sizes: &[usize], pairs_percent: usize) -> Tree {
    let mut tree = Tree::new(sizes);
    let mut sequence = 0;
    let nodes = tree
        .folders
        .values()
        .map(|node| {
            let mut shots = node.record.shots(&node.path);
            for shot in &mut shots {
                let jpeg = node.path.join(&shot.name).with_extension("jpg");
                fs::write(&jpeg, [1; 32]).unwrap();
                shot.jpg = Some(jpeg);
                shot.kind = falcon_decode::SrcKind::Jpeg;
                if sequence % 100 < pairs_percent {
                    let raw = node.path.join(&shot.name).with_extension("dng");
                    fs::write(&raw, [2; 32]).unwrap();
                    shot.raw = Some(raw);
                    shot.has_raw = true;
                }
                sequence += 1;
            }
            (
                node.ix,
                Node::saving_fixture(node.ix, node.path.as_ref().clone(), &shots),
            )
        })
        .collect();
    tree.shown = crate::roll_model::RollSnapshot::mark_fixture(nodes);
    tree
}

fn wire(tree: &Tree, rig: &Rig, tx: mpsc::Sender<WriteMsg>) {
    let journal = tree.root.join("journal");
    rig._saving.borrow_mut().sync_ratings(
        || true,
        move |dir, bytes, changes| {
            support::submit_rated_via(Some(&tx), journal.clone(), dir, bytes, changes)
        },
    );
}

fn mark_all(tree: &Tree, expected: usize) -> Duration {
    let mut choice = crate::roll_view::choice::Choice::default();
    assert_eq!(choice.select_all(tree), expected);
    let selection = tree.chosen_marks(&choice);
    let now = Instant::now();
    let marked = apply(&selection, &[LibraryMark::Rating(4)]).unwrap();
    assert_eq!(marked.changed.len(), expected);
    assert!(record(&marked, "Rating", true).is_some());
    now.elapsed()
}

fn submit(rig: &Rig) -> Duration {
    let now = Instant::now();
    rig._saving
        .borrow_mut()
        .flush_dirty(|dir, bytes| rig.writer.enqueue(dir, bytes));
    now.elapsed()
}

fn rate_all(tree: &Tree, rig: &Rig, expected: usize) -> (Duration, Duration) {
    (mark_all(tree, expected), submit(rig))
}

fn write_sidecar(path: &Path, stars: u8) -> io::Result<()> {
    falcon_decode::write_xmp_rating_sidecar(path, stars)
        .map(|_| ())
        .map_err(|e| io::Error::other(e.to_string()))
}

fn worker(
    rx: mpsc::Receiver<WriteMsg>,
    review: impl FnMut(&Path, &[u8]) -> io::Result<()>,
    sidecar: impl FnMut(&Path, u8) -> io::Result<()>,
) {
    support::writer_loop(
        rx,
        review,
        sidecar,
        |_, _, _| panic!("write failed"),
        support::review_write_target,
        |_, _, _| {},
    );
}

#[test]
fn handoff58a1_queued_marks_precede_sidecars() {
    let tree = physical_tree(&[1, 1], 100);
    let rig = Rig::new();
    let (tx, rx) = mpsc::channel();
    wire(&tree, &rig, tx);
    rate_all(&tree, &rig, 2);
    drop(rig);
    let mut writes = 0;
    worker(rx, support::write_atomic, |_, _| {
        for ix in 0..2 {
            assert!(tree
                .saved(ix)
                .is_some_and(|f| f.photos[&tree.name(ix, 0)].rating == 4));
        }
        writes += 1;
        Ok(())
    });
    assert_eq!(writes, 4);
}

#[test]
fn handoff58a1_bulk_producer_commits_every_review_before_its_first_sidecar() {
    let tree = physical_tree(&[1, 1], 100);
    let rig = Rig::new();
    let (tx, rx) = mpsc::channel::<WriteMsg>();
    let writes = Arc::new(AtomicUsize::new(0));
    let observed = writes.clone();
    let worker = std::thread::spawn(move || worker(rx, support::write_atomic, |_, _| {
        observed.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }));
    let journal = tree.root.join("journal");
    let unrelated = tree.root.join("primary");
    let first = Cell::new(true);
    let seen = writes.clone();
    rig._saving.borrow_mut().sync_ratings(
        || true,
        move |dir, bytes, changes| {
            support::submit_rated_via(Some(&tx), journal.clone(), dir, bytes, changes)?;
            if first.replace(false) {
                // The next folder's serialization cannot begin until this callback returns.
                tx.send(WriteMsg::Write { target: unrelated.clone(), data: vec![7] }).unwrap();
                assert!(support::confirm_folder_writer_channel(&tx, Vec::new(), Duration::from_secs(10)));
                assert!(fs::read(&unrelated).is_ok_and(|b| b == [7]));
                assert!(support::review_write_target(dir).is_file());
                let (observe, idle) = mpsc::channel();
                tx.send(WriteMsg::ObserveWriterIdle(observe)).unwrap();
                idle.recv_timeout(Duration::from_secs(10)).unwrap();
                assert_eq!(seen.load(Ordering::SeqCst), 0, "a sidecar ran before the next folder was submitted");
            }
            Ok(())
        },
    );
    rate_all(&tree, &rig, 2);
    drop(rig);
    worker.join().unwrap();
    assert_eq!(writes.load(Ordering::SeqCst), 4);
}

#[test]
fn handoff58a1_deleted_before_turn_gets_no_sidecar() {
    let tree = physical_tree(&[1], 100);
    let rig = Rig::new();
    let (tx, rx) = mpsc::channel();
    wire(&tree, &rig, tx);
    rate_all(&tree, &rig, 1);
    drop(rig);
    let shot = tree.folders[&0].record.shot(tree.dir(0), 0);
    let gone = shot.raw.unwrap();
    fs::remove_file(&gone).unwrap();
    worker(rx, support::write_atomic, write_sidecar);
    assert!(!falcon_decode::sidecar_path_for(&gone, true).exists());
    assert_eq!(
        falcon_decode::sidecar_rating(&falcon_decode::sidecar_path_for(&shot.jpg.unwrap(), false))
            .as_deref(),
        Some("4")
    );
}

fn library_sizes() -> Vec<usize> {
    (0..82)
        .map(|i| match i {
            0 => 5000,
            1..=67 => 494,
            _ => 493,
        })
        .collect()
}

/// Exit the child process on a wall-clock deadline, without draining the worker or dropping
/// its locks. The parent owns the temporary tree and reads only the committed review files.
#[test]
#[ignore = "one-second process exit during a 45,000-photo rating"]
fn handoff58a1_forced_exit_one_second() {
    const CHILD: &str = "FALCON_TEST_RATING_EXIT_CHILD";
    let sizes = library_sizes();
    if std::env::var_os(CHILD).is_some() {
        let tree = physical_tree(&sizes, 99);
        let rig = Rig::new();
        let (tx, rx) = mpsc::channel();
        wire(&tree, &rig, tx);
        let _writer = std::thread::spawn(move || worker(rx, support::write_atomic, write_sidecar));
        mark_all(&tree, 45_000);
        let deadline = Instant::now() + Duration::from_secs(1);
        let _quit = std::thread::spawn(move || {
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            std::process::exit(73);
        });
        submit(&rig);
        std::thread::sleep(Duration::from_secs(5));
        panic!("process deadline did not fire");
    }
    let owner = Tree::new(&[1]);
    let test = std::thread::current();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            test.name().unwrap(),
            "--exact",
            "--ignored",
            "--test-threads=1",
        ])
        .env(CHILD, "1")
        .env("TEMP", &owner.root)
        .env("TMP", &owner.root)
        .env("TMPDIR", &owner.root)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    let tree = fs::read_dir(&owner.root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.join("journal").is_dir())
        .unwrap();
    let journal = tree.join("journal");
    let pending = fs::read_dir(&journal)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|s| s == "pending"))
        .count();
    let mut rows = 0;
    let mut complete = 0;
    for (ix, &size) in sizes.iter().enumerate() {
        let dir = tree.join(format!("{ix:05}"));
        if let Ok(data) = fs::read(support::review_write_target(&dir)) {
            let file = support::parse_selection(&data).unwrap();
            if file.photos.len() == size && file.photos.values().all(|r| r.rating == 4) {
                rows += size;
                complete += 1;
            }
        }
    }
    println!("BENCH58 exit_deadline_ms=1000 expected_folders=82 durable_folders={complete} durable_marks={rows} retained_journals={pending}");
    assert_eq!((complete, rows), (82, 45_000));
    assert!(pending > 0);
}

fn wait_for_folder(tx: &mpsc::Sender<WriteMsg>, dir: &Path) -> bool {
    support::confirm_folder_writer_channel(tx, vec![dir.to_owned()], Duration::from_secs(10))
}

#[test]
#[ignore = "physical Copy picks during a 3,000-pair Library rating"]
fn handoff58a1_other_folder_copy_and_library_barrier() {
    let tree = physical_tree(&[3000], 100);
    let ordinary = physical_tree(&[1], 100);
    let touched = physical_tree(&[1], 100);
    let rig = Rig::new();
    let (tx, rx) = mpsc::channel();
    wire(&tree, &rig, tx.clone());
    let large = tree.dir(0).to_owned();
    let (begin, first) = mpsc::channel();
    let large_sides = Arc::new(AtomicUsize::new(0));
    let progress = Arc::clone(&large_sides);
    let writer = std::thread::spawn(move || {
        worker(rx, support::write_atomic, |p, s| {
            write_sidecar(p, s)?;
            if p.parent() == Some(&large) && progress.fetch_add(1, Ordering::SeqCst) == 0 {
                begin.send(()).unwrap();
            }
            Ok(())
        })
    });
    let shot = ordinary.folders[&0].record.shot(ordinary.dir(0), 0);
    let side = falcon_decode::sidecar_path_for(shot.raw.as_ref().unwrap(), true);
    write_sidecar(&side, 1).unwrap();
    rate_all(&tree, &rig, 3000);
    first.recv_timeout(Duration::from_secs(10)).unwrap();
    let start = Instant::now();
    let shots = [shot];
    let ordinary_journal = RefCell::default();
    support::reseed_xmp_journal(&shots, &[1], &ordinary_journal);
    for (i, rating) in support::xmp_rating_deltas(&shots, &[5], &mut ordinary_journal.borrow_mut())
    {
        for (member, raw) in [(&shots[i].raw, true), (&shots[i].jpg, false)] {
            let sidecar = falcon_decode::sidecar_path_for(member.as_ref().unwrap(), raw);
            tx.send(WriteMsg::XmpRating { sidecar, rating }).unwrap();
        }
    }
    let confirmed = wait_for_folder(&tx, ordinary.dir(0));
    let copy_ms = start.elapsed().as_millis();
    let copy = support::export_marked(
        ordinary.dir(0),
        &shots,
        &[MARK_FLAG],
        MARK_FLAG,
        support::PICKS_SUBFOLDER,
        false,
        support::CopyContent::RawOnly,
        &AtomicBool::new(false),
        true,
    );
    let copied = ordinary
        .dir(0)
        .join(support::PICKS_SUBFOLDER)
        .join(side.file_name().unwrap());
    let copied_star = falcon_decode::sidecar_rating(&copied);
    let copied_at = large_sides.load(Ordering::SeqCst);

    rate_all(&touched, &rig, 1);
    let start = Instant::now();
    let library_confirmed = wait_for_folder(&tx, touched.dir(0));
    let library_ms = start.elapsed().as_millis();
    let library_at = large_sides.load(Ordering::SeqCst);
    let member = touched.folders[&0]
        .record
        .shot(touched.dir(0), 0)
        .raw
        .unwrap();
    let touched_star =
        falcon_decode::sidecar_rating(&falcon_decode::sidecar_path_for(&member, true));
    drop(tx);
    drop(rig);
    writer.join().unwrap();
    println!("BENCH58 pairs=3000 copied_stars={} copy_wait_ms={copy_ms} copy_at_sidecar={copied_at} library_wait_ms={library_ms} library_at_sidecar={library_at}",
        copied_star.as_deref().unwrap_or("0"));
    assert_eq!(copy.0, 1);
    assert_eq!(copied_star.as_deref(), Some("5"));
    assert!(confirmed && copy_ms < 10_000 && copied_at < 6000);
    assert!(library_confirmed && library_ms < 10_000 && library_at < 6000);
    assert_eq!(touched_star.as_deref(), Some("4"));
}
