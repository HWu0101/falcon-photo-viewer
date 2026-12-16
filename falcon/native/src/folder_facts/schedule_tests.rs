//! The rows of the folder lists' scheduling and of what the lists ask the disk (the lag round, 1 December 2026).
//!
//! Each row says a rule of `turn` (whose turn it is), of `listing` (what the folders inside a folder are asked) or
//! of `keep` (what is remembered) in the words a person would use, and names the change that turns it red.
use super::tests::{names_activity, png, reader, request, service, service_with_gates, Scratch};
use super::*;
use crate::read_scheduler::{DriveScheduler, ReadClass, ReadScheduler, Reads};
use std::{
    fs,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};

const SOON: Duration = Duration::from_secs(10);
/// Long enough for a job that is not held to have answered.
const HELD: Duration = Duration::from_millis(300);

/// Drains `ticket` until a fact is accepted or the time is up; whether one was.
fn within(ticket: &mut Ticket, limit: Duration, mut accept: impl FnMut(&Fact) -> bool) -> bool {
    let until = Instant::now() + limit;
    loop {
        if ticket.drain().iter().any(|a| accept(&a.fact)) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn is_names(fact: &Fact) -> bool {
    matches!(fact, Fact::Names(_))
}

fn is_counts(fact: &Fact) -> bool {
    matches!(fact, Fact::Counts { .. })
}

fn is_picture(fact: &Fact) -> bool {
    matches!(fact, Fact::Cover { result: Cover::Picture(_), .. })
}

/// Sets the folder's time a minute back: what it is asked now is settled (`listing::SETTLED`).
fn aged(folder: &Path) {
    let mut options = fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};
        options.access_mode(FILE_WRITE_ATTRIBUTES.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0);
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(folder).unwrap().set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
}

/// `n` folders in `parent`, each a minute old.
fn aged_folders(parent: &Path, n: usize) -> Vec<PathBuf> {
    (0..n)
        .map(|i| {
            let folder = parent.join(format!("Event {i:03}"));
            fs::create_dir(&folder).unwrap();
            aged(&folder);
            folder
        })
        .collect()
}

/// A folder with one photo.
fn pictured(scratch: &Scratch, name: &str) -> PathBuf {
    let folder = scratch.0.join(name);
    fs::create_dir(&folder).unwrap();
    png(&folder.join("shot.png"), [240, 0, 0]);
    folder
}

/// The request of one row for its count and its first picture.
fn row(service: &FolderFacts, folder: &Path) -> Ticket {
    let mut request = request(folder, Purpose::One);
    request.covers = 1;
    service.request(request)
}

/// The names of the folders inside `parent`, with what the answer asked the disk: questions, and listings.
fn names_asking(service: &FolderFacts, parent: &Path) -> (Arc<[Folder]>, u64, usize) {
    let before = (service.stats.fs_calls(), names_activity(service));
    let mut ticket = service.names_only(request(parent, Purpose::Inside));
    let mut rows = None;
    assert!(within(&mut ticket, SOON, |fact| match fact {
        Fact::Names(names) => {
            rows = Some(names.clone());
            true
        }
        _ => false,
    }));
    // The fence runs after the answer's last question.
    let listings = names_activity(service) - before.1;
    (rows.unwrap(), service.stats.fs_calls() - before.0, listings)
}

/// What every names answer asks before it comes to the folders: each folder above the parent and the parent
/// (`listing::local_path`), and the parent's one listing.
fn overhead(parent: &Path) -> u64 {
    parent.ancestors().count() as u64 + 1
}

#[test]
fn a_folder_lists_second_opening_asks_each_unchanged_folder_one_question() {
    // The brief's row "a folder menu's second opening asks the disk nothing for unchanged folders", as far as the
    // disk lets it be true: the parent's one listing, and one question a folder (`listing`'s top says why not none).
    // Falsifier: in `listing::children`, no kept answer is found (`let kept = None`).
    const FOLDERS: u64 = 20;
    let scratch = Scratch::new();
    aged_folders(&scratch.0, FOLDERS as usize);
    let service = service();
    let (first, asked_first, listed_first) = names_asking(&service, &scratch.0);
    let (second, asked_second, listed_second) = names_asking(&service, &scratch.0);
    let (third, asked_third, _) = names_asking(&service, &scratch.0);
    assert_eq!(first.len(), FOLDERS as usize);
    assert!(first.iter().all(|row| row.readable && row.own == Own::Ordinary));
    assert!(*first == *second && *second == *third, "the same folders gave other rows");
    assert_eq!((listed_first, listed_second), (1, 1), "the parent is listed once an opening");
    // The first time each folder is asked four questions: its own entry, an open, the question to the open
    // folder, and its export record. (Unix: and the exact lookup the listing needs there.)
    let each_first = if cfg!(windows) { 4 } else { 5 };
    assert_eq!(asked_first, overhead(&scratch.0) + FOLDERS * each_first);
    // Then one (Unix: two). The second opening also asks, once a session, what the file system is.
    let each_again = if cfg!(windows) { 1 } else { 2 };
    assert!(
        asked_second <= overhead(&scratch.0) + FOLDERS * each_again + 1,
        "the second opening asked {asked_second} questions of {FOLDERS} unchanged folders (the first asked {asked_first})"
    );
    assert!(asked_third <= asked_second);
    #[cfg(windows)]
    assert_eq!((asked_second, asked_third), (overhead(&scratch.0) + FOLDERS + 1, overhead(&scratch.0) + FOLDERS));
}

#[test]
fn what_changed_in_a_folder_since_the_last_opening_shows_at_the_next() {
    // Falsifier: `listing::Seen` leaves the folder's time out (`modified: SystemTime::UNIX_EPOCH`).
    let scratch = Scratch::new();
    let folders = aged_folders(&scratch.0, 3);
    let service = service();
    for _ in 0..2 {
        let (rows, ..) = names_asking(&service, &scratch.0);
        assert!(rows.iter().all(|row| row.own == Own::Ordinary && row.readable));
    }
    // An export record is written into the second folder: its own time moves, the parent's does not.
    fs::write(folders[1].join(crate::support::EXPORT_MANIFEST_FILE), []).unwrap();
    let (rows, ..) = names_asking(&service, &scratch.0);
    assert_eq!(rows.iter().map(|row| row.own).collect::<Vec<_>>(), [Own::Ordinary, Own::Export, Own::Ordinary]);
    // And taken away again.
    fs::remove_file(folders[1].join(crate::support::EXPORT_MANIFEST_FILE)).unwrap();
    let (rows, ..) = names_asking(&service, &scratch.0);
    assert!(rows.iter().all(|row| row.own == Own::Ordinary));
    // A folder made since is named; one removed is gone.
    fs::create_dir(scratch.0.join("Event 900")).unwrap();
    fs::remove_dir(&folders[0]).unwrap();
    let (rows, ..) = names_asking(&service, &scratch.0);
    assert_eq!(rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["Event 001", "Event 002", "Event 900"]);
}

#[test]
fn two_surfaces_asking_for_the_same_folders_list_them_once() {
    // Falsifier: `turn::Worker::take_also` takes nothing.
    const FOLDERS: u64 = 12;
    let scratch = Scratch::new();
    // Folders made just now: nothing of them is settled, so an answer of its own would ask everything again.
    let folders: Vec<_> = (0..FOLDERS).map(|i| scratch.0.join(format!("Event {i:03}"))).collect();
    folders.iter().for_each(|folder| fs::create_dir(folder).unwrap());
    let service = service();
    let before = (service.stats.fs_calls(), names_activity(&service));
    // Both requests wait together: the names worker is busy with something else when they are made.
    let (release, held) = mpsc::channel::<()>();
    service.names.send(NamesJob::Inspect(Box::new(move || held.recv().unwrap()))).unwrap();
    // One surface asks for the folders beside the open one, another for the folders inside its parent: the same.
    let mut panel = service.names_only(request(&folders[3], Purpose::Beside));
    let mut menu = service.names_only(request(&scratch.0, Purpose::Inside));
    release.send(()).unwrap();
    assert!(within(&mut panel, SOON, is_names) && within(&mut menu, SOON, is_names));
    let listed = names_activity(&service) - before.1;
    let asked = service.stats.fs_calls() - before.0;
    assert_eq!(listed, 1, "the same parent was listed for each surface");
    let each = if cfg!(windows) { 4 } else { 5 };
    assert_eq!(asked, overhead(&scratch.0) + FOLDERS * each, "the second surface asked the folders again");
}

#[test]
fn a_row_in_view_gets_its_picture_while_the_photo_view_prepares_a_whole_folder() {
    // Falsifier: in `turn::held`, a row in view waits for a free seat too (`seats && !in_view` -> `seats`).
    let scratch = Scratch::new();
    let folder = pictured(&scratch, "in view");
    let gates = Arc::new(TestGates::new());
    let service = service_with_gates(reader(), gates.clone());
    // The photo view's whole-folder pass has every seat of its thumbnail workers.
    let _pass = gates.seats.work();
    let mut ticket = row(&service, &folder);
    ticket.view(std::slice::from_ref(&folder), &[]);
    assert!(within(&mut ticket, SOON, is_picture), "the row in view waited for the photo view's whole-folder pass");
}

#[test]
fn a_row_that_is_not_in_view_still_waits_for_the_photo_views_thumbnail_workers() {
    // Falsifier: in `turn::held`, the seats are never full (`let seats = false`).
    let scratch = Scratch::new();
    let folder = pictured(&scratch, "away");
    let gates = Arc::new(TestGates::new());
    let service = service_with_gates(reader(), gates.clone());
    let pass = gates.seats.work();
    let mut ticket = row(&service, &folder);
    assert!(within(&mut ticket, SOON, is_counts), "its count does not wait for a thumbnail worker");
    assert!(!within(&mut ticket, HELD, is_picture), "a row that is not in view took the photo view's turn");
    drop(pass);
    assert!(within(&mut ticket, SOON, is_picture));
}

#[test]
fn the_librarys_date_reads_do_not_hold_back_a_row_in_view() {
    // A row in view passes the Library's date reads, queued AND running: the menu the person just opened comes
    // before a background date pass (the main session, 2 December 2026: first count 34 ms instead of 2.2 s, for up
    // to 185 ms on the dates). Falsifier: in `turn::held`, a row in view waits for running date reads too
    // (`dates && !in_view` -> `dates`).
    let scratch = Scratch::new();
    let folder = pictured(&scratch, "in view");
    let gates = Arc::new(TestGates::new());
    let service = service_with_gates(reader(), gates.clone());
    gates.set_dates(true);
    let mut ticket = row(&service, &folder);
    ticket.view(std::slice::from_ref(&folder), &[]);
    assert!(within(&mut ticket, SOON, is_counts), "the row in view waited for the Library's date reads");
    assert!(within(&mut ticket, SOON, is_picture), "its picture waited for the Library's date reads");
}

#[test]
fn a_row_that_is_not_in_view_still_waits_for_the_librarys_date_reads() {
    // Falsifier: in `turn::held`, date reads hold nothing back (`let dates = false`).
    let scratch = Scratch::new();
    let folder = pictured(&scratch, "away");
    let gates = Arc::new(TestGates::new());
    let service = service_with_gates(reader(), gates.clone());
    gates.set_dates(true);
    let mut ticket = row(&service, &folder);
    assert!(within(&mut ticket, SOON, is_names), "names wait for nothing");
    assert!(!within(&mut ticket, HELD, is_counts), "a row that is not in view read beside the Library's dates");
    gates.set_dates(false);
    assert!(within(&mut ticket, SOON, is_picture));
}

#[test]
fn the_photo_on_screen_is_never_behind_a_folder_row() {
    // A read of the photo view holds back every folder row, the rows in view too.
    // Falsifier: in `turn::held`, the line that answers true for a screen read is taken out.
    let scratch = Scratch::new();
    let folder = pictured(&scratch, "in view");
    let gates = Arc::new(TestGates::new());
    let service = service_with_gates(reader(), gates.clone());
    gates.set_foreground(true);
    let mut ticket = row(&service, &folder);
    ticket.view(std::slice::from_ref(&folder), &[]);
    assert!(within(&mut ticket, SOON, is_names), "names wait for nothing");
    assert!(!within(&mut ticket, HELD, is_counts), "a folder row read beside the photo on screen");
    gates.set_foreground(false);
    assert!(within(&mut ticket, SOON, is_picture));
}

#[test]
fn a_row_in_view_waits_for_a_gesture_in_the_photo_view_before_it_decodes() {
    // Falsifier: in `turn::held`, the line that answers true for a gesture is taken out.
    let scratch = Scratch::new();
    let folder = pictured(&scratch, "in view");
    let gates = Arc::new(TestGates::new());
    let service = service_with_gates(reader(), gates.clone());
    gates.moving.set(true, &gates.seats);
    let mut ticket = row(&service, &folder);
    ticket.view(std::slice::from_ref(&folder), &[]);
    assert!(within(&mut ticket, SOON, is_counts), "a count is not a decode");
    assert!(!within(&mut ticket, HELD, is_picture), "a folder's picture was decoded during a gesture");
    gates.moving.set(false, &gates.seats);
    crate::read_scheduler::wake_rest_reads();
    assert!(within(&mut ticket, SOON, is_picture));
}

#[test]
fn rows_in_view_are_admitted_past_three_rows_that_wait() {
    // A request admits three rows at a time. Three rows that are not in view and wait for the Library's date reads
    // must not keep a row that comes into view out of the queue.
    // Falsifier: `Ticket::admit_listings` stops at the window for every row (`if self.working >= WINDOW { break }`).
    let scratch = Scratch::new();
    let folders = aged_folders(&scratch.0, 10);
    let gates = Arc::new(TestGates::new());
    let service = service_with_gates(reader(), gates.clone());
    gates.set_dates(true);
    let mut ticket = service.request(request(&scratch.0, Purpose::Inside));
    assert!(within(&mut ticket, SOON, is_names));
    assert!(!within(&mut ticket, HELD, is_counts), "a row that is not in view read beside the Library's dates");
    // The person scrolls: the eighth folder comes into view.
    ticket.view(std::slice::from_ref(&folders[7]), &[]);
    let counted = |fact: &Fact| matches!(fact, Fact::Counts { folder, .. } if *folder == folders[7]);
    assert!(within(&mut ticket, SOON, counted), "the row that came into view stayed behind three rows that wait");
    gates.set_dates(false);
}

#[test]
fn a_row_in_view_takes_decode_memory_ahead_of_the_photo_views_work_that_is_not_on_screen_only() {
    // Falsifiers: `turn::room` asks as a row that is not in view whatever the row is; `PixelBudget::try_on_screen`
    // looks at no waiter (`let ahead = false`).
    let budget = crate::thumb_budget::PixelBudget::new(100);
    let waiting_is = |n: usize| {
        let until = Instant::now() + SOON;
        while budget.waiting() != n {
            assert!(Instant::now() < until, "{n} decodes of the photo view waiting");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    std::thread::scope(|scope| {
        // The photo view decodes; a second decode of it, for a thumbnail that is not on screen, waits for memory.
        let running = budget.admit(100, true);
        scope.spawn(|| drop(budget.admit(60, false)));
        waiting_is(1);
        assert!(turn::room(&budget, 0, false).is_none(), "a row that is not in view went ahead of the photo view");
        assert!(turn::room(&budget, 0, true).is_some(), "a row in view waited behind work that is not on screen");
        // A decode for the photo view's screen waits too: now the row in view waits as well.
        scope.spawn(|| drop(budget.admit(60, true)));
        waiting_is(2);
        assert!(turn::room(&budget, 0, true).is_none(), "a folder row went ahead of a decode for the photo view's screen");
        drop(running);
    });
}

/// Two folders the path's text puts on different drives. Nothing is asked of either.
fn two_drives() -> (PathBuf, PathBuf) {
    let root = |n: u8| {
        if cfg!(windows) {
            PathBuf::from(format!("{}:\\lag5", char::from(b'G' + n)))
        } else {
            PathBuf::from(format!("/Volumes/lag5-{n}/x"))
        }
    };
    let first = root(0);
    let second = (1..16).map(root).find(|other| Drive::of(other) != Drive::of(&first)).expect("two drives");
    (first, second)
}

#[test]
fn a_folders_drive_is_told_from_its_paths_text() {
    // The sleeping-drive rule: finding out which drive a row is on asks no drive anything, so it wakes none.
    // Falsifier: `Drive::of` gives every path the same place.
    let (first, second) = two_drives();
    assert_ne!(Drive::of(&first), Drive::of(&second));
    assert_eq!(Drive::of(&first), Drive::of(&first.join("deeper").join("still")), "a folder is on its parent's drive");
    assert_ne!(Drive::of(&first), Drive::EVERY);
    // A path that names no drive waits for the reads of every drive, as every folder row did before.
    assert_eq!(Drive::of(Path::new("somewhere")), Drive::EVERY);
}

#[cfg(windows)]
#[test]
fn a_folder_that_is_only_in_the_cloud_is_named_and_never_asked() {
    // The cloud rule, at a first opening and at a second: the folder's entry in its parent's listing says its
    // contents are not on this computer, and the folder itself is asked nothing.
    // Falsifier: in `listing::children`, a cloud folder is asked like any other.
    use windows::{core::HSTRING, Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_OFFLINE}};
    const FOLDERS: u64 = 12;
    let scratch = Scratch::new();
    let folders = aged_folders(&scratch.0, FOLDERS as usize);
    // SAFETY: the path is this call's own string.
    unsafe { SetFileAttributesW(&HSTRING::from(folders[2].as_os_str()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
    let service = service();
    let (first, asked_first, _) = names_asking(&service, &scratch.0);
    let (second, asked_second, _) = names_asking(&service, &scratch.0);
    for rows in [&first, &second] {
        assert_eq!(rows.len(), FOLDERS as usize);
        assert_eq!(rows.iter().filter(|row| row.cloud).map(|row| row.path.clone()).collect::<Vec<_>>(), [folders[2].clone()]);
    }
    // Four questions each the first time and one each the second (and once, what the file system is): none of them
    // of the cloud folder.
    assert_eq!(asked_first, overhead(&scratch.0) + (FOLDERS - 1) * 4);
    assert_eq!(asked_second, overhead(&scratch.0) + (FOLDERS - 1) + 1);
}

/// A job of [`turn`] that is nothing but its folder and what it does.
struct Probe {
    folder: PathBuf,
    run: Box<dyn FnOnce(&turn::Seat) + Send>,
}

/// A listing queue of [`Probe`] jobs.
fn probes(gates: Gates, screen: Arc<turn::Screen>) -> turn::Turns<Probe> {
    turn::Turns::new(stats::Stage::Listing, gates, screen, Arc::default(), Arc::default(), |worker| {
        std::thread::spawn(move || worker.run(|_, job: Probe, seat| (job.run)(&seat)));
        true
    })
}

/// A probe of `folder` that says `name` when it is over; with `wait`, after that has been sent to or dropped.
fn probe(folder: PathBuf, name: &'static str, done: &mpsc::Sender<&'static str>, wait: Option<mpsc::Receiver<()>>) -> Probe {
    let done = done.clone();
    Probe {
        folder,
        run: Box::new(move |_| {
            if let Some(wait) = wait {
                let _ = wait.recv();
            }
            done.send(name).unwrap();
        }),
    }
}

#[test]
fn a_job_that_waits_gives_its_turn_away_but_not_to_a_job_of_its_own_folder() {
    // Rule 4, and the second half of rule 2. Falsifiers: `Seat::wait_until` keeps the turn (the call of `desk.wait`
    // out); `Inner::choose` starts a job of a folder that has a started job.
    let (drive, _) = two_drives();
    let queue = probes(Gates::private_for_test(), Arc::default());
    let (go_on, may_go_on) = mpsc::channel::<()>();
    let (done, finished) = mpsc::channel();
    let first = {
        let done = done.clone();
        Probe {
            folder: drive.join("a"),
            run: Box::new(move |seat| {
                // What a cover job does while the photo view has every thumbnail worker.
                seat.wait_until(&|| false, || may_go_on.try_recv().ok());
                done.send("first").unwrap();
            }),
        }
    };
    assert!(queue.send(first).is_ok());
    assert!(queue.send(probe(drive.join("a"), "same folder", &done, None)).is_ok());
    assert!(queue.send(probe(drive.join("b"), "another folder", &done, None)).is_ok());
    assert_eq!(finished.recv_timeout(Duration::from_secs(3)), Ok("another folder"), "the job that waits kept its turn");
    assert!(finished.recv_timeout(HELD).is_err(), "a second job of a folder started while its first waited");
    // What the first waited for is over.
    go_on.send(()).unwrap();
    crate::read_scheduler::wake_rest_reads();
    assert_eq!(finished.recv_timeout(SOON), Ok("first"));
    assert_eq!(finished.recv_timeout(SOON), Ok("same folder"));
}

#[test]
fn a_worker_that_slept_before_a_job_started_still_sees_it_become_late() {
    // Rule 5 for the workers that went to sleep while nothing ran (they watch rows that may not start yet).
    // Falsifier: `Inner::look` never answers `Look::Watch`. It is red when this row runs ALONE: in the whole suite the
    // other rows' wakes reach the sleeping workers (every quiet service sleeps on one condition), as other work's
    // wakes would often have hidden the fault in the app.
    let (asleep, awake) = two_drives();
    let gates = Arc::new(TestGates::new());
    let screen = Arc::new(turn::Screen::default());
    let queue = probes(Gates::Private(gates.clone()), screen.clone());
    let (done, finished) = mpsc::channel();
    // The Library reads dates: a row that is not in view may not start, and the workers keep watching it.
    gates.set_dates(true);
    let in_view = [asleep.join("one"), asleep.join("two"), asleep.join("stuck"), awake.join("other drive")];
    screen.show(TicketId(u64::MAX), &in_view);
    assert!(queue.send(probe(awake.join("not in view"), "not in view", &done, None)).is_ok());
    // Two workers come to be: one in a job, one watching it. Then both sleep, with nothing running.
    let (release, held) = mpsc::channel::<()>();
    assert!(queue.send(probe(in_view[0].clone(), "one", &done, Some(held))).is_ok());
    assert!(queue.send(probe(in_view[1].clone(), "two", &done, None)).is_ok());
    release.send(()).unwrap();
    assert_eq!((finished.recv_timeout(SOON), finished.recv_timeout(SOON)), (Ok("one"), Ok("two")));
    std::thread::sleep(turn::SPARE_AFTER + HELD);
    // A folder that does not answer, and a row of another drive.
    let (release, held) = mpsc::channel::<()>();
    assert!(queue.send(probe(in_view[2].clone(), "stuck", &done, Some(held))).is_ok());
    std::thread::sleep(Duration::from_millis(50));
    assert!(queue.send(probe(in_view[3].clone(), "other drive", &done, None)).is_ok());
    assert_eq!(finished.recv_timeout(turn::SPARE_AFTER * 3), Ok("other drive"), "no worker saw the job become late");
    release.send(()).unwrap();
    assert_eq!(finished.recv_timeout(SOON), Ok("stuck"));
    gates.set_dates(false);
    crate::read_scheduler::wake_rest_reads();
    assert_eq!(finished.recv_timeout(SOON), Ok("not in view"));
}

impl turn::Work for Probe {
    fn folder(&self) -> Option<&Path> {
        Some(&self.folder)
    }

    fn cancelled(&self) -> bool {
        false
    }
}

#[test]
fn a_drive_that_does_not_answer_holds_back_only_its_own_rows() {
    // Falsifier: `turn::Flight::late` never says a job is late.
    let (asleep, awake) = two_drives();
    let queue = probes(Gates::private_for_test(), Arc::default());
    let (release, held) = mpsc::channel::<()>();
    let (done, finished) = mpsc::channel();
    assert!(queue.send(probe(asleep.join("stuck"), "stuck", &done, Some(held))).is_ok());
    assert!(queue.send(probe(asleep.join("same drive"), "same drive", &done, None)).is_ok());
    assert!(queue.send(probe(awake.join("other drive"), "other drive", &done, None)).is_ok());
    // One job at a time: until the first is taken to be waiting for its drive, nothing runs beside it.
    assert!(finished.recv_timeout(turn::SPARE_AFTER / 2).is_err(), "a second job ran beside the first");
    // Then the other drive's row goes on with another worker, and this drive's row waits for its drive.
    assert_eq!(finished.recv_timeout(turn::SPARE_AFTER * 3).expect("the other drive's row"), "other drive");
    assert!(finished.recv_timeout(HELD).is_err(), "a row of the drive that does not answer was started");
    release.send(()).unwrap();
    let mut rest = [finished.recv_timeout(SOON).unwrap(), finished.recv_timeout(SOON).unwrap()];
    rest.sort_unstable();
    assert_eq!(rest, ["same drive", "stuck"]);
}

#[test]
fn rows_in_view_come_before_the_rows_asked_before_them() {
    // Rule 1: when the turn is free, a row in view goes first, whatever was asked before it.
    // Falsifier: in `Inner::choose`, a row in view has no place before the others (`rank.is_none()` -> `false`).
    let (drive, _) = two_drives();
    let screen = Arc::new(turn::Screen::default());
    let queue = probes(Gates::private_for_test(), screen.clone());
    let (done, finished) = mpsc::channel();
    let (started, has_started) = mpsc::channel();
    let (release, held) = mpsc::channel::<()>();
    let running = {
        let done = done.clone();
        Probe {
            folder: drive.join("running"),
            run: Box::new(move |_| {
                started.send(()).unwrap();
                let _ = held.recv();
                done.send("running").unwrap();
            }),
        }
    };
    assert!(queue.send(running).is_ok());
    has_started.recv_timeout(SOON).unwrap();
    // While one job has the turn, two rows that are not in view are asked, then the row the person sees.
    screen.show(TicketId(u64::MAX), &[drive.join("in view")]);
    for name in ["asked first", "asked second", "in view"] {
        assert!(queue.send(probe(drive.join(name), name, &done, None)).is_ok());
    }
    release.send(()).unwrap();
    let order: Vec<_> = (0..4).map(|_| finished.recv_timeout(SOON).unwrap()).collect();
    assert_eq!(order, ["running", "in view", "asked first", "asked second"], "a row in view waited behind rows that are not");
}

#[test]
fn jobs_that_wait_do_not_keep_a_row_that_comes_into_view_out() {
    // Rule 5's spares for rows in view: four started covers wait for the photo view's whole-folder pass (rule 4) and
    // hold every worker; a row that then comes into view still starts.
    // Falsifier: `Seat::wait_until` never starts a spare (the call of `desk.spare` out).
    let (drive, _) = two_drives();
    let screen = Arc::new(turn::Screen::default());
    let queue = probes(Gates::private_for_test(), screen.clone());
    let (done, finished) = mpsc::channel();
    let (started, has_started) = mpsc::channel();
    // What the four wait for ends at once; each looks at it as often as it is woken (a job that loses the turn to
    // another between its two looks waits on, so what it waits for must still be there when it looks again).
    let go_on = Arc::new(std::sync::atomic::AtomicBool::new(false));
    for name in ["one", "two", "three", "four"] {
        let (done, started, go_on) = (done.clone(), started.clone(), go_on.clone());
        let waiting = Probe {
            folder: drive.join(name),
            run: Box::new(move |seat| {
                started.send(()).unwrap();
                seat.wait_until(&|| false, || go_on.load(std::sync::atomic::Ordering::Acquire).then_some(()));
                done.send(name).unwrap();
            }),
        };
        assert!(queue.send(waiting).is_ok());
        has_started.recv_timeout(SOON).unwrap();
    }
    // A row that is not in view takes no spare.
    assert!(queue.send(probe(drive.join("comes into view"), "comes into view", &done, None)).is_ok());
    assert!(finished.recv_timeout(HELD).is_err(), "a row that is not in view started beside four jobs that wait");
    // The person scrolls it into view.
    screen.show(TicketId(u64::MAX), &[drive.join("comes into view")]);
    assert_eq!(finished.recv_timeout(SOON), Ok("comes into view"), "four jobs that wait kept a row in view out");
    go_on.store(true, std::sync::atomic::Ordering::Release);
    crate::read_scheduler::wake_rest_reads();
    let mut rest: Vec<_> = (0..4).map(|_| finished.recv_timeout(SOON).unwrap()).collect();
    rest.sort_unstable();
    assert_eq!(rest, ["four", "one", "three", "two"]);
}

#[test]
fn a_job_that_waits_goes_on_when_the_job_that_runs_becomes_late_but_not_beside_a_late_job_of_its_drive() {
    // Rules 4 and 5 for a job that has started and waits. Falsifiers: `Seat::wait_until` waits with no time limit
    // (`wait_for_rest_until(None, ..)`): the first half is red when this row runs ALONE (in the whole suite other
    // rows' wakes reach the waiting job, as other work's wakes often would in the app); `kept_waiting` leaves out
    // the late job of the same drive: the second half.
    use std::sync::atomic::{AtomicBool, Ordering};
    let (here, there) = two_drives();
    let queue = probes(Gates::private_for_test(), Arc::default());
    let (done, finished) = mpsc::channel();
    let (started, has_started) = mpsc::channel();
    let waits = |folder: PathBuf, name: &'static str, ready: Arc<AtomicBool>| {
        let (done, started) = (done.clone(), started.clone());
        Probe {
            folder,
            run: Box::new(move |seat| {
                started.send(name).unwrap();
                seat.wait_until(&|| false, || ready.load(Ordering::Acquire).then_some(()));
                done.send(name).unwrap();
            }),
        }
    };
    let stuck = |folder: PathBuf, name: &'static str, held: mpsc::Receiver<()>| {
        let (done, started) = (done.clone(), started.clone());
        Probe {
            folder,
            run: Box::new(move |_| {
                started.send(name).unwrap();
                let _ = held.recv();
                done.send(name).unwrap();
            }),
        }
    };
    // A job waits; another drive's job takes the turn and does not answer. What the first waited for ends, and
    // nothing wakes it: it goes on when the other has run for two seconds.
    let ready = Arc::new(AtomicBool::new(false));
    assert!(queue.send(waits(here.join("waits"), "waits", ready.clone())).is_ok());
    assert_eq!(has_started.recv_timeout(SOON), Ok("waits"));
    let (release, held) = mpsc::channel::<()>();
    assert!(queue.send(stuck(there.join("asleep"), "asleep", held)).is_ok());
    assert_eq!(has_started.recv_timeout(SOON), Ok("asleep"));
    ready.store(true, Ordering::Release);
    assert_eq!(finished.recv_timeout(turn::SPARE_AFTER * 3), Ok("waits"), "the job stayed asleep after the other became late");
    release.send(()).unwrap();
    assert_eq!(finished.recv_timeout(SOON), Ok("asleep"));
    // A job waits; a job of ITS drive takes the turn and does not answer: the first waits for the drive too.
    let ready = Arc::new(AtomicBool::new(false));
    assert!(queue.send(waits(here.join("waits again"), "waits again", ready.clone())).is_ok());
    assert_eq!(has_started.recv_timeout(SOON), Ok("waits again"));
    let (release, held) = mpsc::channel::<()>();
    assert!(queue.send(stuck(here.join("same drive"), "same drive", held)).is_ok());
    assert_eq!(has_started.recv_timeout(SOON), Ok("same drive"));
    ready.store(true, Ordering::Release);
    crate::read_scheduler::wake_rest_reads();
    assert!(finished.recv_timeout(turn::SPARE_AFTER + Duration::from_secs(1)).is_err(), "a job went on beside a late job of its drive");
    release.send(()).unwrap();
    assert_eq!(finished.recv_timeout(SOON), Ok("same drive"));
    assert_eq!(finished.recv_timeout(SOON), Ok("waits again"));
}

#[test]
fn a_library_date_read_counts_while_it_runs_and_for_its_own_drive() {
    // The brief's rows "queued Library date reads do not hold back an on-screen folder row" (the flag's half: a read
    // that is only queued holds nothing back) and "a date read on one drive does not park a listing on another".
    // Falsifiers: `DriveState::enqueue` takes the flag when the read is queued; `work` counts the read for
    // `Drive::EVERY`.
    let reads: &'static Reads = Box::leak(Box::new(Reads::new()));
    let (here, elsewhere) = two_drives();
    let (started, starts) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let (done, results) = mpsc::channel();
    let scheduler = ReadScheduler::on(
        DriveScheduler::counting_in(reads, &here, crate::support::volume::VolumeKind::InternalSsd, 1, 1),
        move |key: &u32| {
            started.send(*key).unwrap();
            let _ = gate.lock().unwrap().recv();
            *key
        },
        |_| false,
        done,
    );
    // The drive's one reader is busy with a read that is itself quiet; three date reads wait behind it.
    scheduler.submit(0, ReadClass::Rest, 0, 0, Vec::new());
    assert_eq!(starts.recv_timeout(SOON).unwrap(), 0);
    for key in 1..=3 {
        scheduler.submit(key, ReadClass::Date, 0, key, Vec::new());
    }
    assert!(!reads.any_read(Drive::of(&here)), "a date read that is only queued held the drive's folder rows back");
    // The first of them runs.
    release.send(()).unwrap();
    assert_eq!(starts.recv_timeout(SOON).unwrap(), 1);
    assert!(reads.any_read(Drive::of(&here)), "a running date read comes before the drive's rows that are not in view");
    assert!(!reads.screen_read(Drive::of(&here)), "a date read is not a read for what is on screen");
    assert!(!reads.any_read(Drive::of(&elsewhere)), "a date read on one drive parked a listing on another");
    for _ in 0..3 {
        release.send(()).unwrap();
    }
    for _ in 0..4 {
        results.recv_timeout(SOON).unwrap();
    }
    // The answer is sent from inside the read; the flag goes a moment after it.
    let until = std::time::Instant::now() + SOON;
    while reads.any_read(Drive::of(&here)) && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!reads.any_read(Drive::of(&here)), "the flag stayed after the last read ended");
}

/// A photo larger than a card's picture.
fn large_photo(path: &Path) {
    let (w, h) = (900u32, 600u32);
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), w, h);
    encoder.set_color(png::ColorType::Rgb);
    let row: Vec<u8> = (0..w).flat_map(|x| [(x % 251) as u8, 90, 160]).collect();
    encoder.write_header().unwrap().write_image_data(&row.repeat(h as usize)).unwrap();
}

/// The first picture `ticket` is given.
fn first_picture(ticket: &mut Ticket) -> Pixels {
    let mut picture = None;
    assert!(within(ticket, SOON, |fact| match fact {
        Fact::Cover { result: Cover::Picture(pixels), .. } => {
            picture = Some(pixels.clone());
            true
        }
        _ => false,
    }));
    picture.unwrap()
}

#[test]
fn the_folders_panel_is_given_a_thumbnail_made_on_the_cover_worker() {
    // Falsifier: `covers::Job::read` answers with the kept picture whatever `fit` says.
    let scratch = Scratch::new();
    let folder = scratch.0.join("Event");
    fs::create_dir(&folder).unwrap();
    large_photo(&folder.join("shot.png"));
    let service = service();
    // The front page sharpened this folder's card: the service holds its 480 px picture.
    let mut card = row(&service, &folder);
    card.cover_size = CoverSize::Card;
    let sharp = first_picture(&mut card);
    assert_eq!(sharp.width().max(sharp.height()), 480);
    // A menu is given the picture the service holds, as before.
    let held = first_picture(&mut row(&service, &folder));
    assert_eq!(held.width().max(held.height()), 480);
    // The Folders panel keeps thumbnails: its request is answered with one.
    let mut panel = row(&service, &folder);
    panel.fit_covers();
    let thumbnail = first_picture(&mut panel);
    assert_eq!(thumbnail.width().max(thumbnail.height()), crate::THUMB_DIM);
    assert_eq!(crate::folder_thumbs::RESAMPLED.get(), 0, "this thread, the interface's, made a picture smaller");
}

#[test]
fn no_thumbnail_is_resampled_on_the_interface_thread() {
    // A picture larger than the thumbnail that reaches the panel's store is not made smaller there: a debug build
    // stops at it (its request did not ask for the fit). Falsifier: `folder_thumbs::Store::put` fits the picture it
    // is given (`let pixels = fitted(pixels)`, before its check).
    let large = Pixels::new(480, 320);
    let folder = std::env::temp_dir().join("falcon-lag5-no-such-folder");
    let kept = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::folder_thumbs::put(&folder, large)));
    assert_eq!(crate::folder_thumbs::RESAMPLED.get(), 0, "the interface thread made a picture smaller");
    assert!(kept.is_err(), "the store kept a picture larger than the thumbnail");
    crate::folder_thumbs::forget(&folder);
}

#[test]
fn a_year_of_folders_is_listed_once_across_two_visits() {
    // The brief's row "a folder shown now is never evicted from the store of facts": 150 event folders are more
    // than the 128 the store held, so a second visit listed most of them again.
    // Falsifier: in `keep::Keep::store`, the folder used longest ago is forgotten once 128 are held.
    const FOLDERS: usize = 150;
    let scratch = Scratch::new();
    aged_folders(&scratch.0, FOLDERS);
    let service = service();
    let visit = |service: &FolderFacts| {
        let mut ticket = service.request(request(&scratch.0, Purpose::Inside));
        let mut counted = 0;
        assert!(within(&mut ticket, Duration::from_secs(60), |fact| {
            counted += usize::from(is_counts(fact));
            counted == FOLDERS
        }));
        super::tests::activity(service).1
    };
    let first = visit(&service);
    assert_eq!(first, 1 + FOLDERS, "the parent and each folder are listed once");
    // The second visit lists the parent for its names, and no folder again.
    assert_eq!(visit(&service) - first, 1, "a folder seen before was listed again");
}
