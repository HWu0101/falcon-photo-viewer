use super::*;
// Page-level rows also use this service's real worker fences and generated fixtures.
#[path = "../front_page/feeder_tests.rs"]
mod front_page;
#[path = "../folder_tree/feeder_tests.rs"]
mod folder_tree;
#[path = "../folder_tree/kept_thumbs_tests.rs"]
mod kept_thumbs;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

// Compile the same access the frame wiring will use, without creating a native window.
const _: fn(&crate::window_state::Shared) -> FolderFacts = |window| window.folder_facts.clone();

pub(super) struct Scratch(pub(super) PathBuf);
impl Scratch {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "falcon-facts-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn request(folder: &Path, purpose: Purpose) -> Request {
    Request::new(purpose, folder.to_owned())
}

pub(super) fn service() -> FolderFacts {
    FolderFacts::for_test()
}

pub(super) fn reader() -> super::covers::Reader {
    super::covers::Reader::new(Default::default(), Arc::new(AtomicBool::new(true)))
}

fn service_with_cover_budget(reader: covers::Reader, bytes: usize) -> (FolderFacts, Arc<keep::Keep>) {
    let keep = Arc::new(keep::Keep::new(bytes));
    let service =
        FolderFacts::with_keep(reader, crate::review_peek::review_peek, keep.clone(), Gates::private_for_test());
    (service, keep)
}

pub(super) fn service_with_gates(reader: covers::Reader, gates: Arc<TestGates>) -> FolderFacts {
    FolderFacts::with_keep(
        reader,
        crate::review_peek::review_peek,
        Arc::new(keep::Keep::default()),
        Gates::Private(gates),
    )
}

/// The worker fences hold the refresh across a tick even when the listing is immediate.
#[test]
fn sibling_controls_stay_during_a_focus_refresh_until_the_new_names_arrive() {
    let app = crate::test_rig::boot_photo(1200., 820.);
    let scratch = Scratch::new();
    let parent = scratch.0.join("trip");
    let [a, b, c] = ["A", "B", "C"].map(|name| parent.join(name));
    for dir in [&a, &b, &c] { fs::create_dir_all(dir).unwrap(); }
    let facts = service();
    let mut neighbours = crate::folder_opening::folder_edges::Neighbours::default();
    let mut tick = |root: &Path| {
        neighbours.tick(&app, &facts, Some(root));
        (app.get_previous_folder(), app.get_next_folder())
    };
    let pause = || {
        let (release, held) = mpsc::channel::<()>();
        facts.names.send(NamesJob::Inspect(Box::new(move || { let _ = held.recv(); }))).unwrap();
        release
    };
    tick(&b);
    names_activity(&facts);
    assert_eq!(tick(&b), (true, true));
    fs::remove_dir(&c).unwrap();
    let release = pause();
    facts.window_returned();
    assert_eq!(tick(&b), (true, true), "keep both while the refreshed names are pending");
    release.send(()).unwrap();
    names_activity(&facts);
    assert_eq!(tick(&b), (true, false), "replace the pair on success");

    let release = pause();
    assert_eq!(tick(&a), (false, false), "never keep a different folder's buttons");
    release.send(()).unwrap();
    names_activity(&facts);
    assert_eq!(tick(&a), (false, true));
    for dir in [&a, &b, &parent] { fs::remove_dir(dir).unwrap(); }
    facts.window_returned();
    tick(&a);
    names_activity(&facts);
    assert_eq!(tick(&a), (false, false), "a failed listing removes stale destinations");
}

pub(super) fn names_activity(service: &FolderFacts) -> usize {
    let (send, recv) = mpsc::channel();
    service
        .names
        .send(NamesJob::Inspect(Box::new(move || send.send(listing::LISTINGS.get()).unwrap())))
        .unwrap();
    recv.recv_timeout(Duration::from_secs(30)).unwrap()
}

pub(super) fn activity(service: &FolderFacts) -> (std::thread::ThreadId, usize) {
    let names = names_activity(service);
    let (send, recv) = mpsc::channel();
    service
        .jobs
        .send(Job::Inspect(Box::new(move || {
            send.send((std::thread::current().id(), listing::LISTINGS.get())).unwrap();
        })))
        .unwrap();
    let (worker, details) = recv.recv_timeout(Duration::from_secs(30)).unwrap();
    (worker, names + details)
}

pub(super) fn cover_jobs(service: &FolderFacts) -> usize {
    let (send, recv) = mpsc::channel();
    service.jobs.send(Job::Inspect(Box::new(move || send.send(covers::SUBMITTED.get()).unwrap()))).unwrap();
    recv.recv_timeout(Duration::from_secs(30)).unwrap()
}

fn wait(ticket: &mut Ticket, mut accept: impl FnMut(&Fact) -> bool) -> Vec<Fact> {
    let until = Instant::now() + Duration::from_secs(30);
    let mut facts = Vec::new();
    loop {
        let answers = ticket.drain();
        assert!(answers.iter().all(|a| a.ticket == ticket.id()));
        let done = answers.iter().any(|a| accept(&a.fact));
        facts.extend(answers.into_iter().map(|a| a.fact));
        if done {
            return facts;
        }
        assert!(Instant::now() < until, "missing folder answer");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn names_are_natural_tagged_and_returned_before_any_listing() {
    let scratch = Scratch::new();
    for name in ["set10", "set2", "Picks", "Rejected", "export", "sent"] {
        fs::create_dir(scratch.0.join(name)).unwrap();
    }
    fs::write(scratch.0.join("sent").join(crate::support::EXPORT_MANIFEST_FILE), []).unwrap();
    let service = service();
    let mut ticket = service.request(request(&scratch.0.join("set2"), Purpose::Beside));
    let Message::Names(rows, order, _) = ticket.inbox.recv_timeout(Duration::from_secs(30)).unwrap() else {
        panic!()
    };
    assert!(ticket.inbox.try_recv().is_err());
    assert_eq!(order.len(), 6);
    let labels: Vec<_> = rows.iter().map(|r| (r.name.as_str(), r.own)).collect();
    assert_eq!(
        labels,
        [
            ("export", Own::Ordinary),
            ("Picks", Own::Picks),
            ("Rejected", Own::Rejected),
            ("sent", Own::Export),
            ("set2", Own::Ordinary),
            ("set10", Own::Ordinary)
        ]
    );
    assert!(rows.iter().all(|r| r.readable && r.path == scratch.0.join(&r.name)));
    ticket.cancel();
}

#[test]
fn unreadable_and_root_beside() {
    let scratch = Scratch::new();
    let missing = scratch.0.join("missing");
    let service = service();
    let mut one = service.request(request(&missing, Purpose::One));
    let facts = wait(&mut one, |_| true);
    assert!(
        matches!(&facts[0], Fact::Names(rows) if rows.len() == 1 && !rows[0].readable && rows[0].path == missing)
    );
    let mut inside = service.request(request(&missing, Purpose::Inside));
    assert!(matches!(&wait(&mut inside, |_| true)[0], Fact::Unreadable(p) if p == &missing));
    let root = scratch.0.ancestors().last().unwrap();
    let mut beside = service.request(request(root, Purpose::Beside));
    assert!(matches!(&wait(&mut beside, |_| true)[0], Fact::Names(rows) if rows.is_empty()));

    let child = scratch.0.join("vanishing");
    fs::create_dir(&child).unwrap();
    let mut listed = service.request(request(&scratch.0, Purpose::Inside));
    activity(&service);
    fs::remove_dir(&child).unwrap();
    let facts = wait(&mut listed, |f| matches!(f, Fact::Unreadable(_)));
    assert!(
        matches!(facts.as_slice(), [Fact::Names(rows), Fact::Unreadable(p)] if rows.len() == 1 && *p == child)
    );
    activity(&service);
    assert!(listed.drain().is_empty());
}

#[cfg(windows)]
#[test]
fn a_named_directory_that_denies_listing_is_unreadable_in_the_names_answer() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_WRITE,
    };
    let scratch = Scratch::new();
    let child = scratch.0.join("held");
    fs::create_dir(&child).unwrap();
    // Permit attribute lookups, deny list-directory access for the life of this generated handle.
    let held = fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY.0)
        .share_mode((FILE_SHARE_DELETE | FILE_SHARE_WRITE).0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(&child)
        .unwrap();
    assert!(listing::local_dir(&child).is_ok());
    let service = service();
    let mut ticket = service.request(request(&scratch.0, Purpose::Inside));
    let facts = wait(&mut ticket, |f| matches!(f, Fact::Names(_)));
    assert!(
        matches!(&facts[0], Fact::Names(rows) if rows.len() == 1 && rows[0].path == child && !rows[0].readable)
    );
    assert_eq!(activity(&service).1, 1, "unreadable child listing started");
    drop(held);
    ticket.replace(request(&scratch.0, Purpose::Inside));
    let facts = wait(&mut ticket, |f| matches!(f, Fact::Names(_)));
    assert!(matches!(&facts[0], Fact::Names(rows) if rows[0].readable));
}

#[test]
fn thousands_of_names_one_parent_read_bounded_detail() {
    let scratch = Scratch::new();
    for i in 0..3000 {
        fs::create_dir(scratch.0.join(format!("day{i}"))).unwrap();
    }
    let mut req = request(&scratch.0, Purpose::Inside);
    req.first = vec![scratch.0.join("day2700"), scratch.0.join("day7"), scratch.0.join("day2700")];
    let service = service();
    let mut ticket = service.request(req);
    let (worker, listed) = activity(&service);
    assert_eq!(listed, 1);
    assert_ne!(worker, std::thread::current().id());
    assert_eq!(listing::LISTINGS.get(), 0);
    assert!(
        matches!(ticket.drain().as_slice(), [Answer { fact: Fact::Names(rows), .. }] if rows.len() == 3000)
    );
    assert_eq!(activity(&service).1, 1 + WINDOW);
    let started: Vec<_> = ticket
        .inbox
        .try_iter()
        .filter_map(|msg| match msg {
            Message::Fact(Fact::Counts { folder, .. }) => Some(folder),
            _ => None,
        })
        .collect();
    assert_eq!(started, ["day2700", "day7", "day0"].map(|s| scratch.0.join(s)));
}

#[test]
fn names_and_kept_refresh_arrive_while_queued_counts_wait_for_foreground() {
    let scratch = Scratch::new();
    let child = scratch.0.join("delivery");
    fs::create_dir(&child).unwrap();
    let gates = Arc::new(TestGates::new());
    let service = service_with_gates(reader(), gates.clone());
    let mut queued = service.request(request(&scratch.0, Purpose::Inside));
    assert_eq!(names_activity(&service), 1);

    gates.set_foreground(true);
    assert!(matches!(queued.drain()[0].fact, Fact::Names(_)));
    fs::write(child.join(crate::support::EXPORT_MANIFEST_FILE), []).unwrap();
    let next = service.request(request(&scratch.0, Purpose::Inside));
    let Message::Names(rows, _, _) = next.inbox.recv_timeout(Duration::from_secs(3)).expect("names while busy") else {
        panic!("missing names");
    };
    assert_eq!(rows[0].own, Own::Export);
    assert_eq!(names_activity(&service), 1, "kept names enumerated again");
    assert!(matches!(queued.inbox.recv_timeout(Duration::from_millis(100)), Err(mpsc::RecvTimeoutError::Timeout)));

    gates.set_foreground(false);
    wait(&mut queued, |f| matches!(f, Fact::Counts { .. }));
}

#[test]
fn app_constructor_uses_process_wide_gates() {
    // Falsifier: pass Gates::private_for_test() from FolderFacts::new.
    let service = FolderFacts::new(Default::default(), Arc::new(AtomicBool::new(true)));
    let ticket = service.ticket(0);
    let gates = &ticket.route.gates;
    let _foreground = read_scheduler::ForegroundRead::start();
    let drive = read_scheduler::Drive::of(&std::env::temp_dir());
    assert!(gates.screen_read(drive), "the ticket must see an open-folder read, on any drive");
    assert!(gates.any_read(drive), "covers must also see the foreground read");
    assert!(std::ptr::eq(gates.cover_seats().0, &thumb_width::SEATS));
    assert!(Arc::ptr_eq(&gates.pixel_budget(), &thumb_budget::shared()));
}

#[test]
fn pending_covers_queued_work_and_buffered_answers_until_drained() {
    let scratch = Scratch::new();
    fs::create_dir(scratch.0.join("day")).unwrap();
    let service = service();
    let (release_names, held) = mpsc::channel();
    service.names.send(NamesJob::Inspect(Box::new(move || {
        let _ = held.recv();
    }))).unwrap();
    let mut ticket = service.request(request(&scratch.0, Purpose::Inside));
    assert!(ticket.pending(), "names still queued");
    assert!(ticket.drain().is_empty());
    release_names.send(()).unwrap();
    names_activity(&service);
    assert!(ticket.pending(), "names buffered");

    let (release_details, held) = mpsc::channel();
    service.jobs.send(Job::Inspect(Box::new(move || {
        let _ = held.recv();
    }))).unwrap();
    assert!(matches!(ticket.drain()[0].fact, Fact::Names(_)));
    assert!(ticket.pending(), "detail listing queued");
    assert!(ticket.drain().is_empty());
    release_details.send(()).unwrap();
    activity(&service);
    assert!(ticket.pending(), "counts and marks buffered");
    assert!(ticket.drain().iter().any(|a| matches!(a.fact, Fact::Counts { .. })));
    assert!(!ticket.pending(), "all answers drained");

    ticket.replace(request(&scratch.0.join("missing"), Purpose::Inside));
    names_activity(&service);
    assert!(ticket.pending(), "unreadable answer buffered");
    assert!(matches!(ticket.drain()[0].fact, Fact::Unreadable(_)));
    assert!(!ticket.pending());
    ticket.replace(request(&scratch.0, Purpose::Inside));
    ticket.cancel();
    assert!(!ticket.pending());
}

#[test]
fn counts_share_open_pairing_and_the_listing_of_direct_children() {
    let scratch = Scratch::new();
    for name in ["photo2.cr3", "photo2.jpg", "photo3.dng", "photo10.png", "notes.txt"] {
        fs::write(scratch.0.join(name), []).unwrap();
    }
    for name in ["day20", "day3", "Picks", "delivery"] {
        fs::create_dir(scratch.0.join(name)).unwrap();
    }
    fs::write(scratch.0.join("delivery").join(crate::support::EXPORT_MANIFEST_FILE), []).unwrap();
    let service = service();
    let mut ticket = service.request(request(&scratch.0, Purpose::One));
    let facts = wait(&mut ticket, |f| matches!(f, Fact::Counts { .. }));
    let Some(Fact::Counts { folder, counts }) = facts.iter().find(|f| matches!(f, Fact::Counts { .. }))
    else {
        panic!()
    };
    assert_eq!(folder, &scratch.0);
    assert_eq!((counts.photos, counts.with_raw, counts.finished_only), (3, 2, 1));
    assert_eq!((counts.folders, counts.own_folders), (2, 2));
    assert_eq!(
        counts.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["day3", "day20", "delivery", "Picks"]
    );
    assert_eq!(activity(&service).1, 1);
}

fn through_marks(service: &FolderFacts, path: &Path) -> (Counts, Marks) {
    let mut ticket = service.request(request(path, Purpose::One));
    let facts = wait(&mut ticket, |f| matches!(f, Fact::Marks { .. }));
    let [Fact::Names(_), Fact::Counts { counts, .. }, Fact::Marks { marks, .. }] = facts.as_slice() else {
        panic!("stage order");
    };
    (counts.clone(), marks.clone())
}

#[test]
fn photos_all_online_only_counts_the_listed_shots() {
    // As in the walk's synthetic listing, supply the online-only bit on the paired shots.
    let scratch = Scratch::new();
    let mut actual = Vec::new();
    for (photos, online) in [(3, 0), (3, 1), (3, 3), (0, 0)] {
        let folder = scratch.0.join(format!("{photos}-{online}"));
        fs::create_dir(&folder).unwrap();
        for i in 0..photos {
            fs::write(folder.join(format!("{i}.jpg")), []).unwrap();
        }
        let mut catalogue = listing::read_catalogue(&folder, &|| false).unwrap();
        let mut shots = catalogue.entry_shots(|| false).unwrap();
        for shot in shots.iter_mut().take(online) {
            shot.cloud_placeholder = true;
        }
        let counts = Counts::from_shots(&shots, [].into());
        actual.push((counts.photos, counts.online_only, counts.photos_all_online_only()));
    }
    assert_eq!(actual, [(3, 0, false), (3, 1, false), (3, 3, true), (0, 0, false)]);
}

// The walk's Windows disk fixture: OFFLINE is one of the listing's real attribute tests.
// This generated file has no cloud provider. No recall attribute or download is needed.
#[cfg(windows)]
fn offline_file(path: &Path) {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new().write(true).create_new(true)
        .attributes(falcon_decode::FILE_ATTRIBUTE_OFFLINE).open(path).unwrap();
}

#[cfg(windows)]
#[test]
fn photos_all_online_only_survives_a_keep_hit_without_a_second_listing() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("photo.jpg"), []).unwrap();
    offline_file(&scratch.0.join("photo.dng"));
    let service = service();
    let (listed, _) = through_marks(&service, &scratch.0);
    assert_eq!((listed.photos, listed.online_only, listed.photos_all_online_only()), (1, 1, true));
    let (kept, _) = through_marks(&service, &scratch.0);
    assert_eq!(
        (kept.photos, kept.online_only, kept.photos_all_online_only(), activity(&service).1),
        (1, 1, true, 1)
    );
}

#[test]
fn marks_follow_listed_keys_and_natural_positions() {
    let scratch = Scratch::new();
    for i in [1, 2, 7, 10, 30] {
        fs::write(scratch.0.join(format!("shot{i}.jpg")), []).unwrap();
    }
    let service = service();
    let (_, absent) = through_marks(&service, &scratch.0);
    assert!(absent.positions.is_empty());
    fs::write(
        scratch.0.join(crate::support::SELECTION_FILE),
        br#"{"photos":{
        "shot1":{"flag":true},"shot2":{"reject":true},"shot7":{"flag":true},
        "shot30":{"flag":true},"gone":{"reject":true}}}"#,
    )
    .unwrap();
    let (_, found) = through_marks(&service, &scratch.0);
    assert_eq!((found.picks, found.rejects), (3, 1));
    assert_eq!(
        found.positions.as_ref(),
        [
            Mark { at: 0.0, reject: false },
            Mark { at: 0.2, reject: true },
            Mark { at: 0.4, reject: false },
            Mark { at: 0.8, reject: false },
        ]
    );
}

#[test]
fn keep_reuses_then_validates_both_stamps() {
    let scratch = Scratch::new();
    let service = service();
    fs::write(scratch.0.join("shot.jpg"), []).unwrap();
    let review = scratch.0.join(crate::support::SELECTION_FILE);
    fs::write(&review, br#"{"photos":{}}"#).unwrap();
    assert_eq!(through_marks(&service, &scratch.0).0.photos, 1);
    assert_eq!(through_marks(&service, &scratch.0).0.photos, 1);
    assert_eq!(activity(&service).1, 1);
    fs::write(&review, br#"{"photos":{"shot":{"flag":true}}}"#).unwrap();
    assert_eq!(through_marks(&service, &scratch.0).1.picks, 1);
    assert_eq!(activity(&service).1, 2);
    fs::write(scratch.0.join("second.jpg"), []).unwrap();
    assert_eq!(through_marks(&service, &scratch.0).0.photos, 2);
    assert_eq!(activity(&service).1, 3);
}

#[test]
fn cancelled_and_replaced_work_is_discarded() {
    let scratch = Scratch::new();
    let service = service();
    // A fence on the actual worker makes the order deterministic, even on a fast disk.
    let (release, held) = mpsc::channel();
    service.names.send(NamesJob::Inspect(Box::new(move || held.recv().unwrap()))).unwrap();
    let mut ticket = service.request(request(&scratch.0, Purpose::Inside));
    let old = ticket.id();
    ticket.replace(request(&scratch.0, Purpose::One));
    assert_ne!(old, ticket.id());
    release.send(()).unwrap();
    assert_eq!(activity(&service).1, 0, "the superseded parent listing ran");
    let facts = wait(&mut ticket, |f| matches!(f, Fact::Names(_)));
    assert_eq!(facts.len(), 1);
    // The real folder is allowed to finish and enqueue answers, then cancellation retires them.
    assert_eq!(activity(&service).1, 1);
    ticket.cancel();
    assert!(ticket.drain().is_empty());
}

pub(super) fn png(path: &Path, rgb: [u8; 3]) {
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 2, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(&rgb.repeat(2)).unwrap();
}

fn covers(service: &FolderFacts, folder: &Path, wanted: u8) -> Vec<Fact> {
    let mut req = request(folder, Purpose::One);
    req.covers = wanted;
    let mut ticket = service.request(req);
    wait(&mut ticket, |f| matches!(f, Fact::Cover { slot, .. } if *slot + 1 == wanted.min(3)))
}

fn kept_entry(keep: &keep::Keep, path: &Path) -> Option<Arc<keep::Entry>> {
    let stamp = keep::stamp(path, fs::metadata(path).unwrap().modified().ok());
    keep.get(path, stamp)
}

#[test]
fn every_folder_seen_keeps_its_facts() {
    // The store of facts has no limit of folders (it held 128: `schedule_tests` has the row a person would say).
    // Falsifier: in `keep::Keep::store`, forget the folder used longest ago once 128 are held.
    let scratch = Scratch::new();
    let (service, keep) = service_with_cover_budget(reader(), 8 * 1024);
    let first = scratch.0.join("day0");
    for i in 0..82 {
        let card = scratch.0.join(format!("day{i}"));
        fs::create_dir(&card).unwrap();
        for j in 0..3 {
            png(&card.join(format!("photo{j}.png")), [240, 0, 0]);
        }
        let blocks: Vec<_> = (0..4)
            .map(|j| {
                let block = card.join(format!("camera{j}"));
                fs::create_dir(&block).unwrap();
                block
            })
            .collect();
        covers(&service, &card, 3);
        for block in blocks {
            through_marks(&service, &block);
        }
    }
    assert_eq!(activity(&service).1, 410);
    assert_eq!(keep.kept_folder_count(), 410);
    let row = kept_entry(&keep, &first).expect("the first card's folder facts should stay");
    assert_eq!(row.detail.counts.photos, 3);
    let offer = row.detail.covers.offer(3);
    for slot in 0..3 {
        assert!(keep.cover(&first, &offer, slot, CoverSize::Thumbnail).is_some());
    }
    // The folders asked for counts alone stay as the cards do: the first card's and the last one's.
    assert!(kept_entry(&keep, &first.join("camera0")).is_some());
    assert!(kept_entry(&keep, &scratch.0.join("day81").join("camera3")).is_some());
    // The first card and its folders again: nothing is listed a second time.
    covers(&service, &first, 3);
    for j in 0..4 {
        through_marks(&service, &first.join(format!("camera{j}")));
    }
    assert_eq!(activity(&service).1, 410, "a folder seen before was listed again");
}

#[test]
fn kept_cover_bytes_stay_bounded_as_forty_folders_arrive() {
    // Falsifier: admit new pixels without releasing the oldest row's pictures.
    const COVER_BYTES: usize = 2 * 4;
    const CAP: usize = 2 * 3 * COVER_BYTES;
    let scratch = Scratch::new();
    let (service, keep) = service_with_cover_budget(reader(), CAP);
    let oldest = scratch.0.join("day0");
    let mut pictures = Vec::new();
    let mut surface = None;
    for i in 0..40 {
        let folder = scratch.0.join(format!("day{i}"));
        fs::create_dir(&folder).unwrap();
        for j in 0..3 {
            png(&folder.join(format!("shot{j}.png")), [240, 0, 0]);
        }
        if i == 0 {
            fs::write(folder.join(crate::support::SELECTION_FILE), br#"{"photos":{"shot0":{"flag":true}}}"#)
                .unwrap();
        }
        let mut ticket = service.request(Request { covers: 3, ..request(&folder, Purpose::One) });
        let until = Instant::now() + Duration::from_secs(30);
        let mut row = Vec::new();
        while ticket.pending() {
            for answer in ticket.drain_rows(|_| true, usize::MAX, |r| r) {
                if let Fact::Cover { result: Cover::Picture(pixels), .. } = answer.fact {
                    if surface.is_none() {
                        surface = Some(pixels);
                    }
                    row.push(answer.kept);
                    assert!(keep.kept_cover_bytes() <= CAP);
                }
            }
            assert!(Instant::now() < until, "missing folder covers");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(row.len(), 3);
        assert_eq!(keep.kept_cover_bytes(), ((i + 1) * 3 * COVER_BYTES).min(CAP));
        pictures.push(row);
        // A folder used again moves ahead of the other retained folder for the next eviction.
        if i == 1 {
            assert!(matches!(
                covers(&service, &oldest, 1).last(),
                Some(Fact::Cover { result: Cover::Picture(_), .. })
            ));
        }
        if i == 2 {
            assert!(pictures[0].iter().all(|p| p.upgrade().is_some()));
            assert!(pictures[1].iter().all(|p| p.upgrade().is_none()));
        }
    }
    assert!(pictures[..38].iter().flatten().all(|p| p.upgrade().is_none()));
    assert!(pictures[38..].iter().flatten().all(|p| p.upgrade().is_some()));
    assert_eq!(&surface.unwrap().as_bytes()[..4], &[240, 0, 0, 255]);
    assert_eq!(activity(&service).1, 40);
    let (counts, marks) = through_marks(&service, &oldest);
    assert_eq!((counts.photos, marks.picks), (3, 1));
    assert_eq!(activity(&service).1, 40, "evicting pixels must keep the folder's listing");
}

#[test]
fn kept_cover_bytes_count_shared_storage_once() {
    // Falsifier: count the source and display storage even when the two pointers match.
    let scratch = Scratch::new();
    png(&scratch.0.join("a-turned.png"), [0, 220, 0]);
    png(&scratch.0.join("b-plain.png"), [0, 220, 0]);
    fs::write(scratch.0.join(crate::support::SELECTION_FILE), br#"{"rotations":{"a-turned":1}}"#).unwrap();
    let (service, keep) = service_with_cover_budget(reader(), 8 + 16);
    let facts = covers(&service, &scratch.0, 2);
    let shapes: Vec<_> = facts
        .iter()
        .filter_map(|fact| match fact {
            Fact::Cover { result: Cover::Picture(pixels), .. } => Some((pixels.width(), pixels.height())),
            _ => None,
        })
        .collect();
    assert_eq!(shapes, [(1, 2), (2, 1)]);
    assert_eq!(keep.kept_cover_bytes(), 8 + 16, "the turned cover needs its own display pixels");
}

#[test]
fn all_counts_arrive_with_covers_held_and_the_cover_queue_stays_bounded() {
    const ROWS: usize = 20;
    let scratch = Scratch::new();
    for i in 0..ROWS {
        let folder = scratch.0.join(format!("day{i}"));
        fs::create_dir(&folder).unwrap();
        png(&folder.join("shot.png"), [0, 220, 0]);
    }
    // Hold the real lane at its existing cloud-probe seam, before it reads the first picture.
    let (release, held) = mpsc::channel();
    let held = std::sync::Mutex::new(Some(held));
    let (entered, at_gate) = mpsc::channel();
    let mut reader = reader();
    reader.cloud = Arc::new(move |_| {
        if let Some(held) = held.lock().unwrap().take() {
            let _ = entered.send(());
            let _ = held.recv();
        }
        false
    });
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    let mut req = request(&scratch.0, Purpose::Inside);
    req.covers = 1;
    let mut ticket = service.request(req);
    let mut counts = 0;
    for _ in 0..=ROWS {
        activity(&service);
        let answers = ticket.drain();
        counts += answers.iter().filter(|a| matches!(a.fact, Fact::Counts { .. })).count();
        assert!(answers.iter().all(|a| !matches!(a.fact, Fact::Cover { .. })));
    }
    at_gate.recv_timeout(Duration::from_secs(5)).expect("cover lane at the fence");
    assert_eq!(counts, ROWS, "counts must progress while covers wait");
    let (sent, submitted) = mpsc::channel();
    service.jobs.send(Job::Inspect(Box::new(move || sent.send(covers::SUBMITTED.get()).unwrap()))).unwrap();
    assert_eq!(submitted.recv_timeout(Duration::from_secs(5)).unwrap(), COVER_WINDOW);
    assert_eq!(ticket.cover_pending.len(), ROWS - COVER_WINDOW);
    assert!(ticket.pending(), "covers still queued and working");

    release.send(()).unwrap();
    let mut finished = 0;
    wait(&mut ticket, |fact| {
        finished += usize::from(matches!(fact, Fact::Cover { result: Cover::Picture(_), .. }));
        finished == ROWS
    });
}

#[test]
fn covers_are_ordered_cloud_is_never_decoded_or_skipped_and_missing_is_terminal() {
    let scratch = Scratch::new();
    let first = scratch.0.join("shot2.png");
    png(&first, [240, 0, 0]);
    png(&scratch.0.join("shot10.png"), [0, 220, 0]);
    let raw = scratch.0.join("shot10.cr3");
    fs::write(&raw, []).unwrap();
    fs::write(scratch.0.join(crate::support::SELECTION_FILE), br#"{"rotations":{"shot10":1}}"#).unwrap();
    let mut reader = reader();
    reader.cloud = Arc::new(move |p| p == first || p == raw);
    let sources = reader.sources.clone();
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    let facts = covers(&service, &scratch.0, 7);
    let [Fact::Names(_), Fact::Counts { .. }, Fact::Marks { .. }, Fact::Cover { slot: 0, result: Cover::CloudOnly, .. }, Fact::Cover { slot: 1, result: Cover::Picture(pic), .. }, Fact::Cover { slot: 2, result: Cover::NoPhoto, .. }] =
        facts.as_slice()
    else {
        panic!("cover stages");
    };
    assert_eq!(&pic.as_bytes()[..4], &[0, 220, 0, 255]);
    assert_eq!((pic.width(), pic.height()), (1, 2), "saved turn must be ready to draw");
    assert_eq!(sources.reads(), 1, "the cloud-only source reached a decoder");
    let _ = covers(&service, &scratch.0, 3);
    assert_eq!((activity(&service).1, sources.reads()), (1, 1), "kept cover reopened");
}

#[test]
fn corrupt_cover_finishes_as_failed_and_unknown_review_emits_no_marks() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("shot.jpg"), b"generated invalid image").unwrap();
    fs::write(scratch.0.join(crate::support::SELECTION_FILE), br#"{"photos":{"shot":{"flag":true}}}"#)
        .unwrap();
    let service =
        FolderFacts::with_readers(reader(), |p| crate::review_peek::review_peek_with(p, |_| true, |_| None));
    let facts = covers(&service, &scratch.0, 1);
    assert!(matches!(
        &facts[..],
        [Fact::Names(_), Fact::Counts { .. }, Fact::Cover { slot: 0, result: Cover::Failed, .. }]
    ));
}

#[test]
fn replacement_drops_the_rows_already_queued_by_the_tick() {
    let scratch = Scratch::new();
    for i in 0..9 {
        fs::create_dir(scratch.0.join(i.to_string())).unwrap();
    }
    let service = service();
    let mut ticket = service.request(request(&scratch.0, Purpose::Inside));
    assert_eq!(activity(&service).1, 1);
    let (release, held) = mpsc::channel();
    service.jobs.send(Job::Inspect(Box::new(move || held.recv().unwrap()))).unwrap();
    assert_eq!(ticket.drain().len(), 1);
    ticket.replace(request(&scratch.0, Purpose::One));
    release.send(()).unwrap();
    assert_eq!(activity(&service).1, 1);
}

#[test]
fn kept_child_names_follow_the_childs_export_record() {
    let scratch = Scratch::new();
    let child = scratch.0.join("delivery");
    fs::create_dir(&child).unwrap();
    let service = service();
    assert_eq!(through_marks(&service, &scratch.0).0.own_folders, 0);
    fs::write(child.join(crate::support::EXPORT_MANIFEST_FILE), []).unwrap();
    let mut ticket = service.request(request(&scratch.0, Purpose::Inside));
    let facts = wait(&mut ticket, |f| matches!(f, Fact::Names(_)));
    assert!(matches!(&facts[0], Fact::Names(rows) if rows[0].own == Own::Export));
    ticket.cancel();
    let counts = through_marks(&service, &scratch.0).0;
    assert_eq!((counts.folders, counts.own_folders), (0, 1));
}

#[test]
fn the_picture_of_a_folder_that_is_not_in_view_waits_for_everything_the_photo_view_does() {
    // A folder row that is not in view gets its picture only when the photo view is at rest: no gesture, no read of
    // the photo view or the Library running, a thumbnail worker of the photo view free (it is not preparing a whole
    // folder), and room in the decode memory. `schedule_tests` has what a row IN VIEW waits for (the first two) and
    // what it does not (the last two, as far as only work that is itself not on screen wants them).
    // Falsifier, one each: in `turn::held` take out the gesture's line, the date reads (`let dates = false`), the
    // seats (`let seats = false`); in `covers::room` ask for room for no pixels.
    #[derive(Debug)]
    enum Held {
        Moving,
        Foreground,
        Dates,
        Seats,
        Pixels,
    }
    let scratch = Scratch::new();
    png(&scratch.0.join("shot.png"), [240, 0, 0]);
    let mut passed = Vec::new();
    for held in [Held::Moving, Held::Foreground, Held::Dates, Held::Seats, Held::Pixels] {
        let gates = Arc::new(TestGates::new());
        let (started, slot) = mpsc::channel();
        let mut reader = reader();
        reader.slot_started = Some(started);
        let service = service_with_gates(reader, gates.clone());
        let mut req = request(&scratch.0, Purpose::One);
        req.covers = 1;
        let mut ticket = service.request(req);
        wait(&mut ticket, |f| matches!(f, Fact::Names(_)));
        activity(&service);

        // The listing has offered a cover. Hold one gate before draining the offer to the cover queue.
        gates.moving.set(matches!(held, Held::Moving), &gates.seats);
        gates.set_foreground(matches!(held, Held::Foreground));
        gates.set_dates(matches!(held, Held::Dates));
        let work = matches!(held, Held::Seats).then(|| gates.seats.work());
        let pixels = matches!(held, Held::Pixels).then(|| gates.pixels.admit(gates.pixels.cap(), true));
        ticket.drain();
        // A job that waits for a read is not started at all (it asks the disk first); the others start and wait
        // before they decode.
        if !matches!(held, Held::Foreground | Held::Dates) {
            slot.recv_timeout(Duration::from_secs(5)).expect("cover slot started");
        }
        let parked = ticket.inbox.recv_timeout(Duration::from_millis(300));
        gates.set_dates(false);
        gates.moving.set(false, &gates.seats);
        gates.set_foreground(false);
        drop(work);
        drop(pixels);

        let cover = match parked {
            Err(mpsc::RecvTimeoutError::Timeout) => {
                ticket.inbox.recv_timeout(Duration::from_secs(5)).expect("cover finished after release")
            }
            Ok(cover) => {
                passed.push(held);
                cover
            }
            Err(gone) => panic!("the service went: {gone}"),
        };
        assert!(matches!(cover, Message::Picture { .. }));
    }
    assert!(passed.is_empty(), "the picture did not wait for: {passed:?}");
}

#[test]
fn build21_cover_skips_cloud_corrupt_and_unsupported_sources() {
    let scratch = Scratch::new();
    let cloud = scratch.0.join("a.jpg");
    let mut reader = reader();
    fs::write(&cloud, []).unwrap();
    reader.cloud = Arc::new(move |p| p == cloud);
    for name in ["b.cr3", "c.heic", "d.jpg"] {
        fs::write(scratch.0.join(name), b"invalid").unwrap();
    }
    jpeg_encoder::Encoder::new(fs::File::create(scratch.0.join("e.jpg")).unwrap(), 90)
        .encode(&[20, 160, 60].repeat(4), 2, 2, jpeg_encoder::ColorType::Rgb).unwrap();
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    for wanted in [1, 3] {
        let facts = covers(&service, &scratch.0, wanted);
        assert_eq!(facts.iter().filter(|fact| matches!(fact, Fact::Cover { result: Cover::Picture(_), .. })).count(), 1);
    }
}

#[test]
fn build21_missing_source_of_kept_large_picture_uses_next_local_photo() {
    let scratch = Scratch::new();
    let first = scratch.0.join("a.png");
    png(&first, [11, 22, 33]);
    png(&scratch.0.join("b.png"), [44, 55, 66]);
    let service = service();
    let mut first_pass = service.request(Request { covers: 1, cover_size: CoverSize::Card,
        ..request(&scratch.0, Purpose::One) });
    first_pass.keep_cover_sources();
    wait(&mut first_pass, |f| matches!(f, Fact::Cover { result: Cover::Picture(_), .. }));
    let deadline = Instant::now() + Duration::from_secs(30);
    while first_pass.pending() {
        assert!(Instant::now() < deadline, "large cover did not settle");
        first_pass.drain();
        std::thread::yield_now();
    }
    fs::remove_file(first).unwrap();
    let mut second = first_pass.further_covers(&scratch.0, [true, false, false], CoverSize::Thumbnail).unwrap();
    let facts = wait(&mut second, |f| matches!(f, Fact::Cover { .. }));
    assert!(facts.iter().any(|f| matches!(f, Fact::Cover { result: Cover::Picture(p), .. }
        if p.as_bytes()[..4] == [44, 55, 66, 255])));
}

#[test]
fn build21_a_single_cover_and_a_card_keep_their_own_photo_choices() {
    let scratch = Scratch::new();
    let online = scratch.0.join("a.png");
    png(&online, [200, 0, 0]);
    for (name, colour) in [("b.png", [2, 22, 2]), ("c.png", [3, 33, 3]), ("d.png", [4, 44, 4])] {
        png(&scratch.0.join(name), colour);
    }
    let mut reader = reader();
    reader.cloud = Arc::new(move |path| path == online);
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    let single = || {
        let facts = covers(&service, &scratch.0, 1);
        assert!(matches!(facts.last(), Some(Fact::Cover { result: Cover::Picture(p), .. })
            if p.as_bytes()[..4] == [2, 22, 2, 255]));
    };
    single();
    let facts = covers(&service, &scratch.0, 3);
    let slots: Vec<_> = facts.iter().filter_map(|f| match f {
        Fact::Cover { result, .. } => Some(result), _ => None,
    }).collect();
    assert!(matches!(slots.as_slice(), [Cover::CloudOnly, Cover::Picture(b), Cover::Picture(c)]
        if b.as_bytes()[..4] == [2, 22, 2, 255] && c.as_bytes()[..4] == [3, 33, 3, 255]));
    single();
}

#[test]
fn build21_a_new_cover_request_retries_a_failed_decode() {
    let scratch = Scratch::new();
    let path = scratch.0.join("photo.png");
    fs::write(&path, b"incomplete").unwrap();
    let service = service();
    assert!(matches!(covers(&service, &scratch.0, 1).last(), Some(Fact::Cover { result: Cover::Failed, .. })));
    png(&path, [1, 2, 3]);
    assert!(matches!(covers(&service, &scratch.0, 1).last(), Some(Fact::Cover { result: Cover::Picture(p), .. })
        if p.as_bytes()[..4] == [1, 2, 3, 255]));
}

#[test]
fn build21_sharpening_follows_the_picture_selected_by_the_last_restore() {
    let scratch = Scratch::new();
    let original = scratch.0.join("a.png");
    png(&original, [11, 22, 33]);
    png(&scratch.0.join("b.png"), [44, 55, 66]);
    let service = service();
    let mut owner = service.request(Request { covers: 1, ..request(&scratch.0, Purpose::One) });
    owner.keep_cover_sources();
    let deadline = Instant::now() + Duration::from_secs(30);
    while owner.pending() {
        assert!(Instant::now() < deadline);
        owner.drain();
        std::thread::sleep(Duration::from_millis(1));
    }
    let pass = |size| {
        let mut ticket = owner.further_covers(&scratch.0, [true, false, false], size).unwrap();
        wait(&mut ticket, |f| matches!(f, Fact::Cover { .. }))
    };
    fs::remove_file(&original).unwrap();
    assert!(matches!(pass(CoverSize::Card).last(), Some(Fact::Cover { result: Cover::Failed, .. })),
        "keep the small picture if its larger version cannot be read");
    assert!(matches!(pass(CoverSize::Thumbnail).last(), Some(Fact::Cover { result: Cover::Picture(p), .. })
        if p.as_bytes()[..4] == [44, 55, 66, 255]));
    png(&original, [200, 100, 50]);
    assert!(matches!(pass(CoverSize::Card).last(), Some(Fact::Cover { result: Cover::Picture(p), .. })
        if p.as_bytes()[..4] == [44, 55, 66, 255]), "sharpen the replacement now on screen");
}

#[cfg(windows)]
#[test]
fn review101_cloud_listing_is_enough_across_a_scroll_until_return_or_import() {
    use crate::folder_tree::{Feeder, Slot};
    let scratch = Scratch::new();
    let open = scratch.0.join("year");
    let day = open.join("day");
    fs::create_dir_all(&day).unwrap();
    for i in 0..4000 { offline_file(&day.join(format!("{i:04}.jpg"))); }
    let mut reader = reader();
    let live_cloud_checks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let checks = live_cloud_checks.clone();
    reader.cloud = Arc::new(move |path| {
        let cloud = falcon_decode::file_is_cloud_placeholder(path);
        if cloud { checks.fetch_add(1, Ordering::Relaxed); }
        cloud
    });
    let (send, slots) = mpsc::channel();
    reader.slot_started = Some(send);
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    offline_file(&day.join(crate::support::SELECTION_FILE));
    assert!(matches!(covers(&service, &day, 1).last(), Some(Fact::Cover { result: Cover::CloudOnly, .. })));
    assert_eq!(activity(&service).1, 1, "one directory listing for the first cover");
    assert!(slots.try_recv().is_err(), "the cover lane would be able to list the folder again");
    let mut tree = Feeder::open(&service, scratch.0.clone(), open);
    let settle = |tree: &mut Feeder| {
        let end = Instant::now() + Duration::from_secs(60);
        while tree.pending() {
            assert!(Instant::now() < end);
            tree.tick();
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    tree.set_on_screen(std::slice::from_ref(&day));
    settle(&mut tree);
    assert!(tree.model().iter().any(|r| r.path == day && matches!(r.cover, Some(Slot::CloudOnly))));
    let listed = activity(&service).1;
    tree.set_on_screen(&[]);
    tree.set_on_screen(std::slice::from_ref(&day));
    settle(&mut tree);
    assert_eq!(live_cloud_checks.load(Ordering::Relaxed), 0, "online-only entries incurred live metadata calls");
    assert!(!slots.try_iter().any(|(p, _, _)| p == day), "an all-cloud listing reached the cover lane");
    assert_eq!(activity(&service).1, listed + 1, "one listing checks whether a photo became local; no check per photo");
    service.window_returned();
    settle(&mut tree);
    assert_eq!(activity(&service).1, listed + 2, "returning to Falcon refreshes the online-only listing");
    png(&day.join("new.png"), [9, 19, 29]);
    assert!(matches!(covers(&service, &day, 1).last(), Some(Fact::Cover { result: Cover::Picture(_), .. })));
    assert_eq!(live_cloud_checks.load(Ordering::Relaxed), 0);
}

#[test]
fn review101_undecodable_photos_are_searched_once_until_one_changes() {
    let scratch = Scratch::new();
    for i in 0..12 { fs::write(scratch.0.join(format!("{i}.png")), b"incomplete").unwrap(); }
    let mut reader = reader();
    let checks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = checks.clone();
    reader.cloud = Arc::new(move |_| { count.fetch_add(1, Ordering::Relaxed); false });
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    let failed = |width| {
        let facts = covers(&service, &scratch.0, width);
        assert_eq!(facts.iter().filter(|f| matches!(f, Fact::Cover { result: Cover::Failed, .. })).count(), usize::from(width));
    };
    failed(1);
    let first = checks.load(Ordering::Relaxed);
    assert!(first >= 12);
    failed(3);
    assert_eq!(checks.load(Ordering::Relaxed), first, "unchanged failures reached the reader again");
    png(&scratch.0.join("11.png"), [12, 34, 56]);
    assert!(matches!(covers(&service, &scratch.0, 1).last(), Some(Fact::Cover { result: Cover::Picture(_), .. })));
}

#[cfg(windows)]
#[test]
fn review101_local_jpg_after_online_only_entries_is_read_even_with_an_online_only_raw() {
    let scratch = Scratch::new();
    for i in 0..20 { offline_file(&scratch.0.join(format!("{i:02}.jpg"))); }
    let jpg = scratch.0.join("pair.jpg");
    jpeg_encoder::Encoder::new(fs::File::create(jpg).unwrap(), 90)
        .encode(&[20, 160, 60].repeat(4), 2, 2, jpeg_encoder::ColorType::Rgb).unwrap();
    offline_file(&scratch.0.join("pair.cr3"));
    let mut reader = reader();
    let sources = reader.sources.clone();
    let probes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = probes.clone();
    reader.cloud = Arc::new(move |path| {
        let online = falcon_decode::file_is_cloud_placeholder(path);
        if online { count.fetch_add(1, Ordering::Relaxed); }
        online
    });
    let service = FolderFacts::with_readers(reader, crate::review_peek::review_peek);
    let facts = covers(&service, &scratch.0, 1);
    assert!(facts.iter().any(|f| matches!(f, Fact::Counts { counts, .. }
        if counts.photos == 21 && counts.photos_all_online_only())));
    assert!(matches!(facts.last(), Some(Fact::Cover { result: Cover::Picture(pic), .. }) if pic.width() == 2));
    assert_eq!(sources.reads(), 1);
    assert_eq!(probes.load(Ordering::Relaxed), 0, "unneeded live checks before the local JPG");
}
