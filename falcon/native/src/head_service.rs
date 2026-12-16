//! The Library's head reads: each photo's date, turn, stored size, Software text and embedded
//! pictures, from one bounded read of its file (`falcon_decode::head`), on its drive's scheduler.
//!
//! The mounted Library uses this through its roll model and picture worker.
//!
//! - **Requests name a photo** by its folder's number in the walk and its row in that folder's record
//!   ([`PhotoKey`]); the service finds the file to read from the record.
//! - **Which file:** the finished file when it is the picture, else the RAW (a passenger is not the
//!   picture). A pair whose finished file has no date takes the RAW's, as today's Date taken sort
//!   does (`falcon_decode::read_date_taken_with`).
//! - **The date goes into the record's date slot** as exactly today's sort key
//!   (`library_record::date_slot_for`). A read that could not tell (`Unread`: an unsupported kind, a
//!   damaged or cut file, a work limit) is stored as today's sort treats it, known absent, and is never
//!   queued again by the service itself. A file it could not open is Unavailable (a caller may ask
//!   again later).
//! - **The rest goes into a small side table** that holds only photos near the view, under
//!   [`SIDE_TABLE_CAP`].
//! - **Two cloud checks, as today's date read keeps them:** the listing's own bit for the file, before
//!   anything is queued; then a fresh look just before the open, inside the scheduler. The fresh look
//!   is skipped only where the listing is from the same pass and the drive is a share (a look costs a
//!   round trip there). A pair's RAW gets both checks before its own open.
//! - **A panic in one read costs that photo only; a result for a cancelled generation is dropped; no
//!   line names a file or a folder.** It neither reads nor writes today's date memo.

use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::sync::{Mutex, atomic::{AtomicUsize, Ordering}};

use falcon_decode::head::{DateState, EmbeddedImage, FileRole, HeadFacts};

use crate::library_record::{aspect_code, date_slot_for, DateSlot, FolderRecord};
use crate::read_scheduler::{Done, DriveScheduler, Outcome, ReadClass, ReadScheduler};
#[cfg(test)]
use crate::support::volume::VolumeKind;

/// Keep thumbnail facts for about ten screens of the densest grid. Each entry holds
/// fixed-size colour, turn, shape and modification evidence, at most 16 embedded ranges
/// and at most 1 KiB of Software text. It holds no compressed pictures or ICC profiles.
pub(crate) const SIDE_TABLE_CAP: usize = 2_048;

// Descriptor pressure is separate from decode concurrency. A missed permit uses the ordinary
// open/close path; it never narrows the drive or CPU worker count.
const OPEN_PICTURE_CAP: usize = 128;
static OPEN_PICTURES: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)] pub(crate) static SOURCE_OPEN_CALLS: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)] pub(crate) static SOURCE_REUSES: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)] pub(crate) static SOURCE_HANDLE_PEAK: AtomicUsize = AtomicUsize::new(0);
pub(crate) fn source_opened() {
    #[cfg(test)] SOURCE_OPEN_CALLS.fetch_add(1, Ordering::Relaxed);
}
#[derive(Debug)]
struct DescriptorPermit;
impl DescriptorPermit {
    fn take() -> Option<Self> {
        let old = OPEN_PICTURES.fetch_update(Ordering::AcqRel, Ordering::Acquire,
            |n| (n < OPEN_PICTURE_CAP).then_some(n + 1)).ok()?;
        #[cfg(test)] SOURCE_HANDLE_PEAK.fetch_max(old + 1, Ordering::Relaxed);
        #[cfg(not(test))] let _ = old;
        Some(Self)
    }
}
impl Drop for DescriptorPermit {
    fn drop(&mut self) { OPEN_PICTURES.fetch_sub(1, Ordering::AcqRel); }
}
#[derive(Debug)]
struct OpenPicture { file: Option<std::fs::File>, _permit: DescriptorPermit }
/// Short-lived handle handoff shared only by the corresponding head and thumbnail jobs.
#[derive(Clone, Debug, Default)]
pub(crate) struct PictureFile(Arc<Mutex<Option<OpenPicture>>>);
impl PictureFile {
    pub(crate) fn discard(&self) { self.0.lock().unwrap_or_else(|e| e.into_inner()).take(); }
    pub(crate) fn use_file<T>(&self, consume: impl FnOnce(Option<std::fs::File>) -> T) -> T {
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        let file = held.as_mut().and_then(|p| p.file.take());
        #[cfg(test)] if file.is_some() { SOURCE_REUSES.fetch_add(1, Ordering::Relaxed); }
        let result = consume(file);
        drop(held);
        result
    }
}

/// A photo of the walk: its folder's number in the walk, and its row in that folder's record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct PhotoKey {
    pub(crate) folder: u32,
    pub(crate) row: u32,
}

/// What a photo near the view keeps besides its date.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NearFacts {
    pub(crate) kind_by_bytes: Option<falcon_decode::SrcKind>,
    pub(crate) preview: falcon_decode::head::PreviewFacts,
    /// The file's EXIF orientation (1 to 8).
    pub(crate) orientation: Option<u32>,
    /// HEIF only: the container's own turn, which a Windows codec applies while decoding.
    pub(crate) container_turn: Option<u32>,
    /// Stored pixels, before the turn.
    pub(crate) stored_dims: Option<(u32, u32)>,
    /// The Software text, bounded (a later stage tells a file an editing program wrote by it).
    pub(crate) software: Option<String>,
    /// Where the embedded pictures lie, as file offsets of the file that was read.
    pub(crate) embedded: Vec<EmbeddedImage>,
}

impl NearFacts {
    pub(crate) fn of(f: HeadFacts) -> NearFacts {
        NearFacts {
            kind_by_bytes: f.kind_by_bytes,
            preview: f.preview,
            orientation: f.orientation,
            container_turn: f.container_turn,
            stored_dims: f.stored_dims,
            software: f.software,
            embedded: f.embedded,
        }
    }
}

/// The side table: the newest answers, the oldest leaving first past the cap, and whatever the caller
/// says is far from the view.
pub(crate) struct SideTable {
    cap: usize,
    map: HashMap<PhotoKey, (NearFacts, u64)>,
    order: VecDeque<(PhotoKey, u64)>,
    stamp: u64,
}

impl SideTable {
    pub(crate) fn new(cap: usize) -> SideTable {
        SideTable { cap: cap.max(1), map: HashMap::new(), order: VecDeque::new(), stamp: 0 }
    }

    pub(crate) fn insert(&mut self, key: PhotoKey, facts: NearFacts) {
        self.stamp += 1;
        self.map.insert(key, (facts, self.stamp));
        self.order.push_back((key, self.stamp));
        while self.map.len() > self.cap {
            let Some((old, stamp)) = self.order.pop_front() else { break };
            if self.map.get(&old).is_some_and(|(_, s)| *s == stamp) {
                self.map.remove(&old);
            }
        }
        // The queue holds stale stamps of replaced entries; keep it near the map's size.
        if self.order.len() > 2 * self.cap {
            let map = &self.map;
            self.order.retain(|(k, s)| map.get(k).is_some_and(|(_, t)| t == s));
        }
    }

    pub(crate) fn get(&self, key: &PhotoKey) -> Option<&NearFacts> {
        self.map.get(key).map(|(f, _)| f)
    }

    /// Forget every photo the caller no longer counts as near the view.
    pub(crate) fn keep_near(&mut self, near: impl Fn(&PhotoKey) -> bool) {
        self.map.retain(|k, _| near(k));
        let map = &self.map;
        self.order.retain(|(k, s)| map.get(k).is_some_and(|(_, t)| t == s));
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}

/// One photo's read, as the scheduler carries it. Equal and hashed by its photo only, so a photo is
/// queued at most once.
#[derive(Clone, Debug)]
pub(crate) struct HeadJob {
    key: PhotoKey,
    file_generation: u64,
    /// The file whose facts are the photo's.
    primary: PathBuf,
    date_unread: bool,
    role: FileRole,
    /// A pair's RAW, read for its date when the finished file has none, and its listing bit.
    raw: Option<(PathBuf, bool)>,
    picture_file: Option<PictureFile>,
}

impl PartialEq for HeadJob {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.file_generation == other.file_generation
    }
}
impl Eq for HeadJob {}
impl Hash for HeadJob {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key.hash(state);
        self.file_generation.hash(state);
    }
}

/// Whether the fresh look just before an open is asked: always, except on a share whose listing is
/// from this same pass (a look is a round trip there, and the listing is seconds old).
#[cfg(test)]
pub(crate) fn fresh_look(kind: VolumeKind, same_pass_listing: bool) -> bool {
    !(same_pass_listing && kind == VolumeKind::NetworkShare)
}

/// What one finished read gives the service.
pub(crate) type ReadResult = (DateSlot, NearFacts);

type Door = Arc<dyn Fn(&Path, FileRole) -> HeadFacts + Send + Sync>;
pub(crate) type OpenDoor = Arc<dyn Fn(&Path, FileRole, &mut std::fs::File) -> HeadFacts + Send + Sync>;
type Gate = Arc<dyn Fn(&Path) -> bool + Send + Sync>;
type HeadConsumer<'a> = dyn FnMut(PhotoKey, DateSlot, u8, Option<&NearFacts>) + 'a;

/// The date slot for a door's answer. `Unread` (could not be told) is what today's sort makes of no
/// date: known absent.
pub(crate) fn slot_for(date: &DateState) -> DateSlot {
    match date {
        DateState::Known(text) => date_slot_for(Some(text)),
        DateState::KnownAbsent | DateState::Unread => date_slot_for(None),
        DateState::Unavailable => DateSlot::Unavailable,
    }
}

/// The read itself, on a scheduler thread, after the scheduler's fresh look at `primary`.
fn read_one(job: &HeadJob, door: &Door, open: Option<&OpenDoor>, online_only: &Gate, fresh_look: bool) -> ReadResult {
    let opened = job.picture_file.as_ref().and(open).and_then(|read| {
        let permit = DescriptorPermit::take()?;
        source_opened();
        let mut file = std::fs::File::open(&job.primary).ok()?;
        let facts = read(&job.primary, job.role, &mut file);
        Some((facts, OpenPicture { file: Some(file), _permit: permit }))
    });
    let facts = if let Some((facts, file)) = opened {
        if !facts.embedded.is_empty() && !falcon_decode::roll_thumb::edited(facts.software.as_deref()) {
            *job.picture_file.as_ref().unwrap().0.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
        }
        facts
    } else { source_opened(); door(&job.primary, job.role) };
    let mut date = facts.date.clone();
    // Today's rule: a pair's RAW gives the date when the finished file has none. Its own two cloud
    // checks come first, so an online-only RAW is never opened.
    if job.role == FileRole::Finished && !matches!(date, DateState::Known(_)) {
        if let Some((raw, listed_online)) = &job.raw {
            if *listed_online || (fresh_look && online_only(raw)) {
                date = DateState::Unavailable;
            } else {
                source_opened();
                if let DateState::Known(text) = door(raw, FileRole::Raw).date {
                    date = DateState::Known(text);
                }
            }
        }
    }
    (slot_for(&date), NearFacts::of(facts))
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
struct Counts {
    read: usize,
    unavailable: usize,
    failed: usize,
    nothing_to_read: usize,
}

/// One drive's head reads.
pub(crate) struct HeadService {
    open_door: Arc<Mutex<Option<OpenDoor>>>,
    changed_files: HashMap<PhotoKey, u64>,
    scheduler: ReadScheduler<HeadJob, ReadResult>,
    done: mpsc::Receiver<Done<HeadJob, ReadResult>>,
    /// Answers made without a read (the listing's cloud bit; a photo with no file to read).
    ready: Vec<(PhotoKey, DateSlot, Option<PathBuf>)>,
    side: SideTable,
    counts: Counts,
    pending: std::collections::HashSet<PhotoKey>,
    capture: Option<crate::support::date_cache_capture::Capture>,
}

impl HeadService {
    #[cfg(test)]
    pub(crate) fn measure(&self, m: &mut crate::roll_measure::Memory) {
        m.vec("thumb.heads", &self.ready); m.set("thumb.heads", &self.pending);
        m.map("thumb.heads", &self.side.map); m.deque("thumb.heads", &self.side.order);
        for (near, _) in self.side.map.values() { m.near("thumb.heads", near); }
        m.count("near_facts", self.side.map.len());
    }

    /// The same with the door and the fresh look handed in (the rows give their own).
    #[cfg(test)]
    pub(crate) fn with(kind: VolumeKind, width: usize, cores: usize, fresh_look: bool, door: Door, online_only: Gate) -> HeadService {
        Self::on(DriveScheduler::new(kind, width, cores), fresh_look, door, online_only)
    }

    /// Join the drive's existing queue; thumbnails and review peeks use this same handle.
    pub(crate) fn on(drive: DriveScheduler, fresh_look: bool, door: Door, online_only: Gate) -> HeadService {
        let (tx, done) = mpsc::channel();
        let (read_door, read_gate) = (door.clone(), online_only.clone());
        let gate = online_only.clone();
        let open_door: Arc<Mutex<Option<OpenDoor>>> = Arc::new(Mutex::new(None));
        let read_open = open_door.clone();
        let scheduler = ReadScheduler::on(
            drive,
            move |job: &HeadJob| {
                let open = read_open.lock().unwrap_or_else(|e| e.into_inner()).clone();
                read_one(job, &read_door, open.as_ref(), &read_gate, fresh_look)
            },
            move |p: &Path| fresh_look && gate(p),
            tx,
        );
        HeadService { open_door, changed_files: HashMap::new(), scheduler, done, ready: Vec::new(), side: SideTable::new(SIDE_TABLE_CAP), counts: Counts::default(), pending: std::collections::HashSet::new(), capture: None }
    }

    /// A session observes accepted reads directly, before UI delivery can be dropped on leave.
    pub(crate) fn remember_with(&mut self, capture: Option<crate::support::date_cache_capture::Capture>) { self.capture = capture; }

    pub(crate) fn wake_with(&mut self, wake: crate::read_scheduler::ReadWake) { self.scheduler.wake_with(wake); }
    pub(crate) fn open_heads_with(&mut self, reader: OpenDoor) {
        *self.open_door.lock().unwrap_or_else(|e| e.into_inner()) = Some(reader);
    }

    /// Ask for one photo's head read. `dir` is the folder's spelling as the walk listed it; `order` its
    /// place in the walk (a seeking drive reads folder by folder).
    pub(crate) fn request(&mut self, key: PhotoKey, class: ReadClass, record: &FolderRecord, dir: &Path, order: u32) {
        self.request_priority(key, class, 0, record, dir, order);
    }
    pub(crate) fn request_priority(&mut self, key: PhotoKey, class: ReadClass, priority: u64, record: &FolderRecord, dir: &Path, order: u32) {
        self.request_inner(key, class, priority, record, dir, order, None);
    }
    pub(crate) fn request_picture(&mut self, key: PhotoKey, class: ReadClass, record: &FolderRecord, dir: &Path, order: u32, file: PictureFile) {
        self.request_inner(key, class, 0, record, dir, order, Some(file));
    }
    fn request_inner(&mut self, key: PhotoKey, class: ReadClass, priority: u64, record: &FolderRecord, dir: &Path, order: u32, picture_file: Option<PictureFile>) {
        let row = key.row as usize;
        if row >= record.len() {
            return;
        }
        self.pending.insert(key);
        let shot = record.shot(dir, row);
        let (jpg_online, raw_online) = record.file_cloud(row);
        let (primary, role, listed_online) = match (shot.jpg.filter(|_| shot.has_jpg), shot.raw.clone()) {
            (Some(jpg), _) => (jpg, FileRole::Finished, jpg_online),
            (None, Some(raw)) => (raw, FileRole::Raw, raw_online),
            (None, None) => {
                // An unsupported lone file: today's sort has no date for it.
                self.counts.nothing_to_read += 1;
                self.ready.push((key, DateSlot::KnownAbsent, None));
                return;
            }
        };
        // The first cloud check: the listing's own bit. Nothing is queued, nothing opened.
        if listed_online {
            self.counts.unavailable += 1;
            self.ready.push((key, DateSlot::Unavailable, Some(primary)));
            return;
        }
        let raw = (role == FileRole::Finished).then_some(shot.raw).flatten().map(|r| (r, raw_online));
        let files = vec![primary.clone()];
        let file_generation = self.changed_files.get(&key).copied().unwrap_or(0);
        let date_unread = record.date(row) == DateSlot::Unread;
        self.scheduler.submit_priority(HeadJob { key, file_generation, primary, role, raw, picture_file, date_unread }, class, priority, order, key.row, files);
    }

    /// Move a queued photo to another class, or drop it, as the view moves.
    pub(crate) fn raise(&self, key: PhotoKey, class: ReadClass) -> bool {
        self.scheduler.raise(&self.probe(key), class)
    }
    /// The photos whose reads something the person asked for waits on (`ReadScheduler::await_where`), until the next
    /// call; `None`: none.
    pub(crate) fn await_where(&self, awaited: Option<Arc<dyn Fn(PhotoKey) -> bool + Send + Sync>>, unread_only: bool) {
        self.scheduler.await_where(awaited.map(|awaits| Arc::new(move |job: &HeadJob| awaits(job.key) && (!unread_only || job.date_unread)) as _));
    }


    pub(crate) fn drop_request(&mut self, key: PhotoKey) -> bool {
        let dropped = self.scheduler.drop_request(&self.probe(key));
        if dropped { self.pending.remove(&key); }
        dropped
    }

    /// Cancel queued capture-only reads on a file-time Timeline. Anything already running
    /// still delivers its facts; a queued thumbnail prerequisite retains its place.
    pub(crate) fn drop_queued_except(&mut self, keep: impl Fn(PhotoKey) -> bool) -> Vec<PhotoKey> {
        self.scheduler.queued_keys().into_iter().map(|job| job.key)
            .filter(|&key| !keep(key) && self.drop_request(key)).collect()
    }

    /// A key-only job, for the scheduler's lookups (equality is by photo).
    fn probe(&self, key: PhotoKey) -> HeadJob {
        HeadJob { key, file_generation: self.changed_files.get(&key).copied().unwrap_or(0), primary: PathBuf::new(), date_unread: false, role: FileRole::Finished, raw: None, picture_file: None }
    }

    pub(crate) fn file_changes(&mut self, key: PhotoKey) {
        self.drop_request(key);
        *self.changed_files.entry(key).or_default() += 1;
        self.pending.remove(&key);
        self.side.map.remove(&key);
        self.ready.retain(|(photo, _, _)| *photo != key);
    }

    /// Cancel every request so far and forget cached facts before the caller reuses photo keys for
    /// another walk. Old answers, including ones already delivered, are rejected by `drain`.
    pub(crate) fn cancel(&mut self) {
        self.scheduler.cancel();
        self.changed_files.clear();
        self.ready.clear();
        self.pending.clear();
        self.side.keep_near(|_| false);
    }

    /// Hand each date and displayed-shape code to `apply` (the caller's record), and keep the
    /// rest in the side table. Only the current generation can reach either destination. Returns
    /// how many answers were handed over. Cancellation and draining both require exclusive access
    /// to this service, so the generation cannot change during this drain.
    #[cfg(test)]
    pub(crate) fn drain(&mut self, apply: &mut dyn FnMut(PhotoKey, DateSlot, u8)) -> usize {
        self.drain_facts(&mut |key,slot,shape,_| apply(key,slot,shape))
    }

    /// Worker consumer can use near facts before the bounded side table evicts earlier answers.
    pub(crate) fn drain_facts(&mut self, apply: &mut HeadConsumer<'_>) -> usize {
        let mut n = 0;
        for (key, slot, path) in self.ready.drain(..) {
            self.pending.remove(&key);
            if let (Some(capture), Some(path)) = (&self.capture, path) {
                capture.accepted_from(key, &path, slot, 0, false);
            }
            apply(key, slot, 0, None);
            n += 1;
        }
        let generation = self.scheduler.generation();
        while let Ok(done) = self.done.try_recv() {
            if done.generation != generation {
                continue;
            }
            let key = done.key.key;
            if done.key.file_generation != self.changed_files.get(&key).copied().unwrap_or(0) { continue; }
            self.pending.remove(&key);
            match done.outcome {
                Outcome::Read((slot, near)) => {
                    self.counts.read += 1;
                    if slot == DateSlot::Unavailable {
                        self.counts.unavailable += 1;
                    }
                    let shape = aspect_code(near.stored_dims, near.orientation, near.container_turn);
                    if let Some(capture) = &self.capture {
                        capture.accepted_from(key, &done.key.primary, slot, shape, true);
                    }
                    apply(key, slot, shape, Some(&near));
                    if !near.preview.out_of_memory { self.side.insert(key, near); }
                }
                Outcome::Unavailable => {
                    self.counts.unavailable += 1;
                    if let Some(capture) = &self.capture {
                        capture.accepted_from(key, &done.key.primary, DateSlot::Unavailable, 0, false);
                    }
                    apply(key, DateSlot::Unavailable, 0, None);
                }
                Outcome::Panicked => {
                    self.counts.failed += 1;
                    if let Some(capture) = &self.capture {
                        capture.accepted_from(key, &done.key.primary, DateSlot::Unavailable, 0, false);
                    }
                    apply(key, DateSlot::Unavailable, 0, None);
                }
            }
            n += 1;
        }
        n
    }

    pub(crate) fn has_inline_dates(&self) -> bool { !self.ready.is_empty() }
    pub(crate) fn unawaited_queued(&self) -> usize { self.scheduler.unawaited_queued() }
    pub(crate) fn queued(&self) -> usize { self.scheduler.queued() }
    pub(crate) fn is_queued(&self, key: PhotoKey) -> bool { self.scheduler.is_queued(&self.probe(key)) }
    pub(crate) fn is_pending(&self, key: PhotoKey) -> bool { self.pending.contains(&key) }
    /// Includes running reads and completed replies still waiting for the accepted drain.
    pub(crate) fn idle(&self) -> bool { self.pending.is_empty() }
    /// Accepted physical reads only; remembered dates and listing-only cloud answers do not count.
    pub(crate) fn reads(&self) -> usize { self.counts.read }
    /// At most the caller's queue budget. A view change retargets queued jobs, never running reads.
    pub(crate) fn reprioritize(&self, priority: impl Fn(PhotoKey) -> (ReadClass, u64)) {
        self.scheduler.reprioritize(|job| priority(job.key));
    }

    pub(crate) fn near(&self, key: PhotoKey) -> Option<&NearFacts> {
        self.side.get(&key)
    }

    #[cfg(test)]
    pub(crate) fn keep_near(&mut self, near: impl Fn(&PhotoKey) -> bool) {
        self.side.keep_near(near);
    }

    /// One line for the caller's log: counts only.
    #[cfg(test)]
    pub(crate) fn summary(&self) -> String {
        let c = self.counts;
        format!(
            "head reads: {} read, {} unavailable (online-only or unreadable), {} failed, {} with nothing to read; {} kept near the view",
            c.read, c.unavailable, c.failed, c.nothing_to_read, self.side.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::Folders;
    use crate::library_record::FileFacts;
    use falcon_decode::dir_class::Tags;
    use falcon_decode::{Shot, SrcKind};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    /// Falsifier: discard the opened handle, consume it twice, or retain a date-only read.
    #[test]
    fn picture_handle_handoff_is_consumed_once_and_date_reads_do_not_hold_it() {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("falcon-head-handoff-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("generated.JPG");
        std::fs::write(&path, b"generated container for handle ownership").unwrap();
        let slot = PictureFile::default();
        let job = HeadJob { key: PhotoKey { folder:0, row:0 }, file_generation:0, primary:path.clone(),
            date_unread:false, role:FileRole::Finished, raw:None, picture_file:Some(slot.clone()) };
        let reads = Arc::new(AtomicUsize::new(0));
        let count = reads.clone();
        let ordinary: Door = Arc::new(move |_,_| { count.fetch_add(1, Ordering::Relaxed); facts(DateState::KnownAbsent) });
        let open: OpenDoor = Arc::new(|_,_,file| {
            assert!(file.metadata().unwrap().len() > 0);
            let mut f = facts(DateState::KnownAbsent);
            f.embedded.push(EmbeddedImage { what:falcon_decode::head::EmbeddedKind::ExifThumbnail, range:0..1, dims:Some((1,1)) });
            f
        });
        let gate: Gate = Arc::new(|_| false);
        let record = record(&[shot("generated", true, false, &dir)]);
        let mut service = HeadService::with(VolumeKind::InternalSsd, 1, 1, true, ordinary.clone(), gate.clone());
        service.open_heads_with(open.clone());
        service.request_picture(job.key, ReadClass::Tile, &record, &dir, 0, slot.clone());
        assert_eq!(drain_all(&mut service, 1).len(), 1);
        assert_eq!(reads.load(Ordering::Relaxed), 0, "header used the opened reader");
        std::fs::remove_file(&path).unwrap();
        slot.use_file(|file| assert!(file.is_some(), "same handle survives pathname removal"));
        slot.use_file(|file| assert!(file.is_none(), "a picture consumes its handle once"));
        let mut date_job = job;
        date_job.picture_file = None;
        read_one(&date_job, &ordinary, Some(&open), &gate, true);
        assert_eq!(reads.load(Ordering::Relaxed), 1, "date-only reads keep the ordinary open/close path");
        assert!(slot.0.lock().unwrap().is_none());
        std::fs::remove_dir(&dir).unwrap();
    }

    fn shot(name: &str, jpg: bool, raw: bool, dir: &Path) -> Shot {
        Shot {
            id: 0, name: name.into(), has_raw: raw, has_jpg: jpg,
            raw: raw.then(|| dir.join(format!("{name}.CR3"))), jpg: jpg.then(|| dir.join(format!("{name}.JPG"))),
            kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
        }
    }

    /// A record whose files named with `cloud` are online-only in the listing.
    fn record(shots: &[Shot]) -> FolderRecord {
        FolderRecord::from_shots(Folders::new().intern("D"), Tags::NONE, shots, |p| {
            Some(FileFacts { len: 1, modified: None, cloud: p.to_string_lossy().contains("cloud"), hidden_system: false })
        })
    }

    fn facts(date: DateState) -> HeadFacts {
        HeadFacts { date, orientation: Some(6), stored_dims: Some((6000, 4000)), ..HeadFacts::default() }
    }

    /// A door that answers by the file's name and counts its opens; a name with `panic` panics, one
    /// with `cloud` must never be opened.
    fn door(opens: Arc<Mutex<Vec<PathBuf>>>) -> Door {
        Arc::new(move |p: &Path, _| {
            opens.lock().unwrap().push(p.to_path_buf());
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            assert!(!name.contains("cloud"), "an online-only file was opened");
            assert!(!name.contains("panic"), "this read panics");
            if name.ends_with(".CR3") {
                facts(DateState::Known("2020:01:02 03:04:05".into()))
            } else if name.contains("undated") {
                facts(DateState::KnownAbsent)
            } else if name.contains("unread") {
                facts(DateState::Unread)
            } else if name.contains("ioerror") {
                facts(DateState::Unavailable)
            } else if name.contains("unset") {
                facts(DateState::Known("0000:00:00 00:00:00".into()))
            } else {
                facts(DateState::Known("2024:07:31 23:59:58".into()))
            }
        })
    }

    fn drain_all(s: &mut HeadService, want: usize) -> HashMap<PhotoKey, DateSlot> {
        let mut got = HashMap::new();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while got.len() < want && std::time::Instant::now() < until {
            s.drain(&mut |k, slot, _| {
                got.insert(k, slot);
            });
            std::thread::sleep(Duration::from_millis(2));
        }
        got
    }

    fn key(row: u32) -> PhotoKey {
        PhotoKey { folder: 7, row }
    }

    /// A parked Library's date pass revisits its queue on read completions. Falsifier: raise every
    /// queued job again, even at the same priority. One unchanged pass reinserts all 1,024 jobs.
    #[test]
    fn parked_date_pass_only_reorders_changed_reads() {
        use crate::read_scheduler::QUEUE_INSERTS;
        let dir = Path::new("generated");
        let rec = record(&(0..=1024).map(|n| shot(&format!("p{n}"), true, false, dir)).collect::<Vec<_>>());
        let (started, entered) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        let mut service = HeadService::with(VolumeKind::InternalSsd, 1, 1, true, Arc::new(move |path, _| {
            if path.ends_with("p0.JPG") {
                started.send(()).unwrap();
                let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(15));
            }
            facts(DateState::KnownAbsent)
        }), Arc::new(|_| false));
        service.request(key(0), ReadClass::Date, &rec, dir, 0);
        entered.recv_timeout(Duration::from_secs(10)).unwrap();
        for row in 1..=1024 { service.request(key(row), ReadClass::Date, &rec, dir, 0); }
        let edits = |priority: &dyn Fn(PhotoKey) -> (ReadClass, u64)| {
            QUEUE_INSERTS.take();
            service.reprioritize(priority);
            QUEUE_INSERTS.take()
        };
        let unchanged = edits(&|_| (ReadClass::Date, 0));
        let move_one = |key: PhotoKey| if key.row == 1 { (ReadClass::Tile, 3) } else { (ReadClass::Date, 0) };
        let changed = edits(&move_one);
        let steady = edits(&move_one);
        release.send(()).unwrap();
        assert_eq!((unchanged, changed, steady), (0, 1, 0), "queue insertions across three date passes");
    }

    fn epoch(text: &str) -> DateSlot {
        DateSlot::Known(crate::support::exif_datetime_epoch(text).unwrap())
    }

    /// Interpose only the delivery channel. The real request, scheduler and injected door produce
    /// the answer; the test controls when that unchanged answer reaches the real service drain.
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    fn relay(s: &mut HeadService) -> (mpsc::Receiver<Done<HeadJob, ReadResult>>, mpsc::Sender<Done<HeadJob, ReadResult>>) {
        let (tx, rx) = mpsc::channel();
        (std::mem::replace(&mut s.done, rx), tx)
    }

    /// FALSIFIER: remove the generation check in `drain`: a completed, undrained old date is
    /// applied to the replacement folder, and its orientation enters the new side table.
    #[test]
    fn cancel_rejects_an_answer_already_waiting_in_the_channel() {
        let dir = Path::new("old");
        let rec = record(&[shot("dated", true, false, dir)]);
        let mut replacement = record(&[shot("new", true, false, Path::new("new"))]);
        let mut s = HeadService::with(VolumeKind::InternalSsd, 1, 1, true,
            door(Arc::new(Mutex::new(Vec::new()))), Arc::new(|_| false));
        let (rx, tx) = relay(&mut s);
        s.request(key(0), ReadClass::Tile, &rec, dir, 0);
        let answer = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        tx.send(answer).unwrap(); // completed and waiting BEFORE cancel
        s.cancel();
        assert_eq!(s.drain(&mut |k, slot, _| replacement.set_date(k.row as usize, slot)), 0);
        assert_eq!(replacement.date(0), DateSlot::Unread);
        assert!(s.near(key(0)).is_none());
    }

    /// FALSIFIER: remove the generation check in `drain` (or merely empty its channel in `cancel`):
    /// the delayed old answer is accepted. Tagging every result with the current generation at
    /// consumption also fails. The fresh request reuses the key and must still publish normally.
    #[test]
    fn cancel_rejects_a_late_delivery_but_accepts_the_reused_key() {
        let dir = Path::new("old");
        let rec = record(&[shot("dated", true, false, dir)]);
        let new_dir = Path::new("new");
        let mut replacement = record(&[shot("rawonly", false, true, new_dir)]);
        let mut s = HeadService::with(VolumeKind::InternalSsd, 1, 1, true,
            door(Arc::new(Mutex::new(Vec::new()))), Arc::new(|_| false));
        let (rx, tx) = relay(&mut s);
        s.request(key(0), ReadClass::Tile, &rec, dir, 0);
        let answer = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        s.cancel();
        tx.send(answer).unwrap(); // same ordering as cancel between the worker's check and send
        assert_eq!(s.drain(&mut |k, slot, _| replacement.set_date(k.row as usize, slot)), 0);
        assert_eq!(replacement.date(0), DateSlot::Unread);
        assert!(s.near(key(0)).is_none());
        s.done = rx; // resume normal delivery from the same scheduler
        s.request(key(0), ReadClass::Clicked, &replacement, new_dir, 0);
        let got = drain_all(&mut s, 1);
        assert_eq!(got[&key(0)], epoch("2020:01:02 03:04:05"));
        assert_eq!(s.near(key(0)).unwrap().orientation, Some(6));
    }

    /// FALSIFIER: retain the side table in `cancel`: a reused key exposes the previous folder's
    /// orientation and embedded-picture facts even before its new read completes.
    #[test]
    fn cancel_forgets_near_facts_before_retargeting() {
        let dir = Path::new("old");
        let rec = record(&[shot("dated", true, false, dir)]);
        let mut s = HeadService::with(VolumeKind::InternalSsd, 1, 1, true,
            door(Arc::new(Mutex::new(Vec::new()))), Arc::new(|_| false));
        s.request(key(0), ReadClass::Tile, &rec, dir, 0);
        assert_eq!(drain_all(&mut s, 1).len(), 1);
        assert!(s.near(key(0)).is_some());
        s.cancel();
        assert!(s.near(key(0)).is_none());
        assert!(s.side.order.is_empty());
        s.request(key(0), ReadClass::Clicked, &rec, dir, 0);
        assert_eq!(drain_all(&mut s, 1).len(), 1);
        assert!(s.near(key(0)).is_some());
    }

    /// Step 9 (D8, the cloud rule): **an online-only photo is Unavailable and never opened**, by the
    /// listing's bit before anything is queued, and by the fresh look just before the open; a pair's
    /// online-only RAW is not opened for its date either.
    ///
    /// FALSIFIER: drop the listing check in `request` (the door is called for the listed cloud file:
    /// it panics, the photo reads Unavailable through the panic but the door saw the file: the open
    /// row reds), or skip the RAW's checks in `read_one` (the cloud RAW is opened).
    #[test]
    fn an_online_only_photo_is_unavailable_and_never_opened() {
        let dir = PathBuf::from("D");
        let shots = vec![
            shot("listedcloud", true, false, &dir),
            shot("freshly", true, false, &dir),
            shot("undatedpair", true, true, &dir),
            shot("local", true, false, &dir),
        ];
        let mut shots = shots;
        // The pair's RAW is online-only in the listing: name it so.
        shots[2].raw = Some(dir.join("undatedpair_cloud.CR3"));
        let rec = record(&shots);
        let opens = Arc::new(Mutex::new(Vec::new()));
        let looked = Arc::new(AtomicUsize::new(0));
        let l = looked.clone();
        let gate: Gate = Arc::new(move |p: &Path| {
            l.fetch_add(1, Ordering::SeqCst);
            p.to_string_lossy().contains("freshly")
        });
        let mut s = HeadService::with(VolumeKind::InternalSsd, 2, 4, true, door(opens.clone()), gate);
        for row in 0..4 {
            s.request(key(row), ReadClass::Tile, &rec, &dir, 0);
        }
        let got = drain_all(&mut s, 4);
        assert_eq!(got[&key(0)], DateSlot::Unavailable, "the listing says online-only");
        assert_eq!(got[&key(1)], DateSlot::Unavailable, "the fresh look says online-only");
        assert_eq!(got[&key(2)], DateSlot::Unavailable, "undated JPEG, online-only RAW: the date is not known");
        assert_eq!(got[&key(3)], epoch("2024:07:31 23:59:58"));
        let opened: Vec<String> = opens.lock().unwrap().iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert!(!opened.iter().any(|n| n.contains("cloud")), "nothing online-only was opened");
        assert_eq!(opened.len(), 2, "the pair's JPEG and the local photo");
        assert_eq!(looked.load(Ordering::SeqCst), 3, "a fresh look before each of the three opens the listing let through");
    }

    /// Step 9 (D8): **the record's date slot takes each state**: today's sort key for a date, known
    /// absent for none, for a text the key refuses and for "could not be told", Unavailable for a file
    /// that could not be read; and a pair whose JPEG has no date takes its RAW's.
    ///
    /// FALSIFIER: store `Unread` as Unread or Unavailable (the could-not-be-told row reds), or read the
    /// pair's RAW only when the JPEG's read failed (the pair row reds).
    #[test]
    fn the_date_slot_takes_each_state() {
        let dir = PathBuf::from("D");
        let shots = vec![
            shot("dated", true, false, &dir),
            shot("undated", true, false, &dir),
            shot("unread", true, false, &dir),
            shot("ioerror", true, false, &dir),
            shot("unset", true, false, &dir),
            shot("undatedpair", true, true, &dir),
            shot("rawonly", false, true, &dir),
            Shot { kind: SrcKind::Unsupported, ..shot("lone", false, false, &dir) },
        ];
        let mut shots = shots;
        shots[7].jpg = Some(dir.join("lone.avif"));
        let rec = record(&shots);
        let opens = Arc::new(Mutex::new(Vec::new()));
        let mut s = HeadService::with(VolumeKind::InternalSsd, 2, 4, true, door(opens.clone()), Arc::new(|_: &Path| false));
        for row in 0..8 {
            s.request(key(row), ReadClass::Rest, &rec, &dir, 0);
        }
        let got = drain_all(&mut s, 8);
        assert_eq!(got[&key(0)], epoch("2024:07:31 23:59:58"));
        assert_eq!(got[&key(1)], DateSlot::KnownAbsent, "no date");
        assert_eq!(got[&key(2)], DateSlot::KnownAbsent, "could not be told: what today's sort has");
        assert_eq!(got[&key(3)], DateSlot::Unavailable, "could not be read");
        assert_eq!(got[&key(4)], DateSlot::KnownAbsent, "a text today's key refuses");
        assert_eq!(got[&key(5)], epoch("2020:01:02 03:04:05"), "the pair's RAW gives the date");
        assert_eq!(got[&key(6)], epoch("2020:01:02 03:04:05"), "a RAW-only photo reads its RAW");
        assert_eq!(got[&key(7)], DateSlot::KnownAbsent, "an unsupported lone file: nothing to read");
        assert!(!opens.lock().unwrap().iter().any(|p| p.ends_with("lone.avif")), "and it was not opened");
        let near = s.near(key(0)).expect("kept near the view");
        assert_eq!((near.orientation, near.stored_dims), (Some(6), Some((6000, 4000))));
        // Nothing asks again by itself: no further answers arrive.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(s.drain(&mut |_, _, _| {}), 0);
    }

    /// Step 9 (D8): **a panic in one read costs that photo only; a result for a cancelled generation is
    /// dropped.**
    ///
    /// FALSIFIER: let the scheduler's worker die on a panic (no `catch_unwind`: the other photos never
    /// arrive), or send results across a cancel (the held photo's answer arrives).
    #[test]
    fn a_panic_costs_one_photo_and_a_cancelled_result_is_dropped() {
        let dir = PathBuf::from("D");
        let shots: Vec<Shot> = ["a", "panic", "b", "c"].iter().map(|n| shot(n, true, false, &dir)).collect();
        let rec = record(&shots);
        let mut s = HeadService::with(VolumeKind::InternalSsd, 1, 4, true, door(Arc::new(Mutex::new(Vec::new()))), Arc::new(|_: &Path| false));
        for row in 0..4 {
            s.request(key(row), ReadClass::Tile, &rec, &dir, 0);
        }
        let got = drain_all(&mut s, 4);
        assert_eq!(got[&key(1)], DateSlot::Unavailable, "the panic cost that photo");
        for row in [0, 2, 3] {
            assert_eq!(got[&key(row)], epoch("2024:07:31 23:59:58"), "row {row}");
        }
        assert!(s.summary().contains("1 failed"));

        // Cancel while a read is held: neither it nor the queued ones answer.
        let hold = Arc::new((Mutex::new(false), Condvar::new()));
        let started = Arc::new((Mutex::new(false), Condvar::new()));
        let (h, st) = (hold.clone(), started.clone());
        let held: Door = Arc::new(move |_: &Path, _| {
            *st.0.lock().unwrap() = true;
            st.1.notify_all();
            let mut open = h.0.lock().unwrap();
            while !*open {
                open = h.1.wait(open).unwrap();
            }
            facts(DateState::Known("2024:07:31 23:59:58".into()))
        });
        let mut s = HeadService::with(VolumeKind::InternalSsd, 1, 4, true, held, Arc::new(|_: &Path| false));
        s.request(key(0), ReadClass::Tile, &rec, &dir, 0);
        {
            let mut go = started.0.lock().unwrap();
            while !*go {
                go = started.1.wait(go).unwrap();
            }
        }
        for row in 2..4 {
            s.request(key(row), ReadClass::Tile, &rec, &dir, 0);
        }
        s.cancel();
        *hold.0.lock().unwrap() = true;
        hold.1.notify_all();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(s.drain(&mut |_, _, _| {}), 0, "nothing from before the cancel");
        s.request(key(3), ReadClass::Clicked, &rec, &dir, 0);
        let got = drain_all(&mut s, 1);
        assert_eq!(got[&key(3)], epoch("2024:07:31 23:59:58"), "the service goes on");
    }

    /// Step 9 (D8): **on a share whose listing is from the same pass, the fresh look is saved**; on every
    /// other drive it is asked once per photo.
    ///
    /// FALSIFIER: make `fresh_look` always true (the same-pass share row asks), or let the scheduler's
    /// gate skip the look on every drive (the SSD row asks nothing).
    #[test]
    fn a_share_listed_in_the_same_pass_saves_the_fresh_look() {
        let dir = PathBuf::from("D");
        let shots: Vec<Shot> = ["a", "b", "c"].iter().map(|n| shot(n, true, false, &dir)).collect();
        let rec = record(&shots);
        for (kind, same_pass, looks) in [(VolumeKind::NetworkShare, true, 0), (VolumeKind::NetworkShare, false, 3), (VolumeKind::InternalSsd, true, 3)] {
            let fresh_look = fresh_look(kind, same_pass);
            let looked = Arc::new(AtomicUsize::new(0));
            let l = looked.clone();
            let mut s = HeadService::with(kind, 2, 4, fresh_look, door(Arc::new(Mutex::new(Vec::new()))), Arc::new(move |_: &Path| {
                l.fetch_add(1, Ordering::SeqCst);
                false
            }));
            for row in 0..3 {
                s.request(key(row), ReadClass::Tile, &rec, &dir, 0);
            }
            assert_eq!(drain_all(&mut s, 3).len(), 3);
            assert_eq!(looked.load(Ordering::SeqCst), looks, "{kind:?}, same pass {same_pass}");
        }
    }

    /// Step 9 (D8): **the side table stays under its bound while the view moves across 300,000
    /// photos**, and what is on screen is in it.
    ///
    /// FALSIFIER: drop the eviction in `insert` (the table grows with the walk), or evict the newest
    /// instead of the oldest (the photos on screen are missing).
    #[test]
    fn the_side_table_stays_under_its_bound_across_300000_photos() {
        let mut table = SideTable::new(SIDE_TABLE_CAP);
        let near = NearFacts { kind_by_bytes: None, preview: Default::default(), orientation: Some(1), container_turn: None, stored_dims: Some((10, 10)), software: None, embedded: Vec::new() };
        let screen = 300u32;
        let mut peak = 0;
        let mut first = 0u32;
        while first + screen <= 300_000 {
            for row in first..first + screen {
                table.insert(PhotoKey { folder: row / 1_000, row: row % 1_000 }, near.clone());
                peak = peak.max(table.len());
                assert!(table.len() <= SIDE_TABLE_CAP, "over the bound at photo {row}");
            }
            for row in first..first + screen {
                assert!(table.get(&PhotoKey { folder: row / 1_000, row: row % 1_000 }).is_some(), "the screen is kept");
            }
            first += screen / 2;
        }
        assert!(peak <= SIDE_TABLE_CAP, "{peak} entries");
        assert!(table.order.len() <= 2 * SIDE_TABLE_CAP + 1, "the order queue stays bounded too");
        table.keep_near(|k| k.folder == 299);
        assert!(table.len() <= 1_000 && table.len() > 0, "far photos forgotten on request");
    }

    /// Step 9 (D8): **no line names a file or a folder.** (That this module never names today's date
    /// memo, which lives in `support`, is the rule `the_head_service_never_names_the_date_memo` in
    /// `source_rules_tests.rs`.)
    ///
    /// FALSIFIER: the line row reds on any separator, dot or name a later edit puts into `summary`.
    #[test]
    fn no_name_in_the_line_and_no_date_memo() {
        let dir = PathBuf::from("Secret Trip.2024");
        let rec = record(&[shot("IMG_0001", true, false, &dir)]);
        let mut s = HeadService::with(VolumeKind::InternalSsd, 1, 4, true, door(Arc::new(Mutex::new(Vec::new()))), Arc::new(|_: &Path| false));
        s.request(key(0), ReadClass::Tile, &rec, &dir, 0);
        drain_all(&mut s, 1);
        let line = s.summary();
        for bad in ["/", "\\", ".", "Secret", "IMG"] {
            assert!(!line.contains(bad), "the line holds {bad:?}: {line}");
        }
    }

    /// Falsifier: always deliver shape 0 or discard the container's turn before drain.
    #[test]
    fn b3_head_drain_carries_displayed_shape_on_shared_drive() {
        let drive=DriveScheduler::new(VolumeKind::InternalSsd,1,1);
        let door:Door=Arc::new(|_,_| HeadFacts { stored_dims:Some((6000,4000)),container_turn:Some(6),..HeadFacts::default() });
        let mut service=HeadService::on(drive,true,door,Arc::new(|_|false));
        let r=record(&[shot("frame",true,false,Path::new("R"))]);
        service.request(key(0),ReadClass::Tile,&r,Path::new("R"),0);
        let until=std::time::Instant::now()+Duration::from_secs(10);
        let mut got=None;
        while got.is_none() && std::time::Instant::now()<until {
            service.drain(&mut |_,_,shape| got=Some(shape)); std::thread::yield_now();
        }
        assert_eq!(got,Some(109));
    }

}
