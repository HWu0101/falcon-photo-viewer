use super::{keep::Keep, turn, Cover, CoverSize, Fact, Message, Pixels, Route};
use crate::{read_scheduler::ReadClass, review_peek::ReviewPeek, shared_thumb::Sources, thumb_budget};
use falcon_decode::{FolderCatalogue, Shot};
use std::{
    collections::{hash_map::DefaultHasher, HashSet},
    hash::{Hash, Hasher},
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
};
#[cfg(test)]
use std::sync::mpsc;

pub(super) type CloudProbe = Arc<dyn Fn(&Path) -> bool + Send + Sync>;
/// The cover jobs handed to the cover queue beside the listing queue this thread works for (`turn::Tally`).
#[cfg(test)]
pub(super) static SUBMITTED: turn::Counter = turn::Counter(|tally| &tally.submitted);

#[derive(Clone)]
pub(super) struct Reader {
    pub cloud: CloudProbe,
    #[cfg(test)]
    pub slot_started: Option<mpsc::Sender<(PathBuf, u8, CoverSize)>>,
    pub sources: Sources,
    output: Arc<AtomicU32>,
    auto_orient: Arc<AtomicBool>,
}

impl Reader {
    pub fn new(output: Arc<AtomicU32>, auto_orient: Arc<AtomicBool>) -> Self {
        // Same reader as the filmstrip, with independent per-photo locks: the open folder
        // must never wait behind a quiet decode holding its source lock.
        Self {
            cloud: Arc::new(falcon_decode::file_is_cloud_placeholder),
            #[cfg(test)]
            slot_started: None,
            sources: Sources::default(),
            output,
            auto_orient,
        }
    }
}

#[derive(Clone)]
struct HeldPicture {
    source: Arc<crate::shared_thumb::Photo>,
    base: u8,
    display: Option<(u64, u8, Arc<Pixels>)>,
}

impl HeldPicture {
    fn image(&mut self, reader: &Reader, delta: u8) -> Arc<Pixels> {
        let output = reader.output.load(Ordering::Relaxed) as i32;
        let colour = crate::support::cm_bake_key(output);
        let turns =
            crate::support::compose_turns(reader.auto_orient.load(Ordering::Relaxed), self.base, delta);
        if let Some((_, _, pixels)) = self.display.as_ref().filter(|(c, t, _)| (*c, *t) == (colour, turns)) {
            return pixels.clone();
        }
        let pixels = Arc::new(self.source.display(falcon_color::Gamut::from_i32(output), turns));
        self.display = Some((colour, turns, pixels.clone()));
        pixels
    }
}

#[derive(Clone)]
struct Slot {
    shot: Shot,
    turns: u8,
    split_stem: Option<String>,
    listed_cloud: bool,
}

struct Plan {
    slots: Vec<Slot>,
    total: usize,
    // Only a split group can change its picture source once the bytes have a vote. Release the
    // catalogue as soon as every candidate cover's source is settled.
    catalogue: Option<FolderCatalogue>,
}

#[derive(Clone)]
pub(super) struct Stored {
    name: String,
    size: CoverSize,
    picture: HeldPicture,
}

impl Stored {
    pub fn satisfies(&self, size: CoverSize) -> bool {
        self.size.pixels() >= size.pixels()
    }

    pub fn prefer_to(&self, other: &Self) -> bool {
        self.name == other.name && self.size.pixels() > other.size.pixels()
    }

    fn draw(mut self, reader: &Reader, turns: u8) -> (Self, Arc<Pixels>) {
        let pixels = self.picture.image(reader, turns);
        (self, pixels)
    }

    pub fn buffers(&self) -> impl Iterator<Item = &[u8]> {
        let source = self.picture.source.pixels.as_bytes();
        let display = self.picture.display.as_ref().map(|(_, _, p)| p.as_bytes());
        [Some(source), display.filter(|bytes| bytes.as_ptr() != source.as_ptr())].into_iter().flatten()
    }
}

/// The parent directory's timestamp can stay unchanged when a photo is repaired in place.
pub(super) fn fingerprint(catalogue: &FolderCatalogue) -> u64 {
    // Directory order is unspecified. Mix each name with its own attributes before combining.
    catalogue.listed_files().fold(0u64, |sum, (path, metadata)| {
        let mut hash = DefaultHasher::new();
        path.file_name().hash(&mut hash);
        metadata.map(|m| (m.len(), m.modified().ok(), falcon_decode::metadata_is_cloud_placeholder(m)))
            .hash(&mut hash);
        sum.wrapping_add(hash.finish())
    })
}

pub(super) struct Kept {
    pub fingerprint: u64,
    generation: u64,
    has_cloud: bool,
    // The cloud bit for each of the first three positions after a complete unsuccessful search.
    exhausted: Arc<OnceLock<[bool; 3]>>,
    plan: Arc<Mutex<Plan>>,
    available: u8,
}

/// An offer can outlive its cache entry without retaining decoded pictures.
#[derive(Clone)]
pub(super) struct Offer {
    plan: Arc<Mutex<Plan>>,
    // The resolved offer may have its own trimmed plan. Keep the original listing's identity.
    listed_plan: Weak<Mutex<Plan>>,
    exhausted: Arc<OnceLock<[bool; 3]>>,
    available: u8,
    width: usize,
    // This surface owns the selected identities after the first pass.
    resolved: bool,
}

impl Kept {
    pub fn from_listing(catalogue: FolderCatalogue, shots: Vec<Shot>, peek: &ReviewPeek, generation: u64) -> Self {
        let fingerprint = fingerprint(&catalogue);
        let cloud = listed_cloud_files(&catalogue);
        let has_cloud = !cloud.is_empty();
        let all_cloud = !shots.is_empty() && shots.iter().all(|s| listed_cloud_source(s, &cloud));
        let exhausted = Arc::new(OnceLock::new());
        if all_cloud { let _ = exhausted.set([true; 3]); }
        let plan = Plan::from_listing(catalogue, shots, peek, 3, &cloud);
        Self { available: plan.slots.len() as u8, plan: Arc::new(Mutex::new(plan)), exhausted,
            fingerprint, has_cloud, generation }
    }

    pub fn needs_fresh_listing(&self, generation: u64) -> bool {
        self.generation != generation && (self.has_cloud || self.exhausted.get().is_some())
    }

    pub fn exhausted(&self) -> bool { self.exhausted.get().is_some() }

    pub fn reuse_exhausted(&self, previous: &Self) {
        if self.generation == previous.generation && self.fingerprint == previous.fingerprint {
            if let Some(answer) = previous.exhausted.get() { let _ = self.exhausted.set(*answer); }
        }
    }

    /// A saved "no picture" answer is compared with a fresh directory listing on every request, the
    /// all-online-only answer too: a photo Falcon downloads when the person views it changes its cloud
    /// attribute but not the folder's modification time.
    pub fn check_for_repair(&self) -> bool {
        self.exhausted.get().is_some()
    }

    pub fn offer(&self, width: u8) -> Offer {
        Offer { exhausted: self.exhausted.clone(), plan: self.plan.clone(), listed_plan: Arc::downgrade(&self.plan), available: self.available,
            width: usize::from(width.min(3)), resolved: false }
    }

    pub fn matches(&self, offer: &Offer) -> bool {
        Arc::as_ptr(&self.plan) == offer.listed_plan.as_ptr()
    }

    /// The plan's hold on its folder's whole listing, when it keeps one (`keep::LISTINGS`).
    pub fn listing(&self) -> Option<Listing> {
        let plan = self.plan.lock().unwrap_or_else(|e| e.into_inner());
        plan.catalogue.is_some().then(|| Listing(Arc::downgrade(&self.plan)))
    }
}

/// A cover plan that keeps its folder's whole listing.
pub(super) struct Listing(Weak<Mutex<Plan>>);

impl Listing {
    /// Lets the listing go; the plan reads the folder again if it still needs it ([`Plan::refine`]). A plan a
    /// cover job is working with keeps its listing: that job lets it go when the photos are paired.
    pub fn release(self) {
        if let Some(plan) = self.0.upgrade() {
            if let Ok(mut plan) = plan.try_lock() {
                plan.catalogue = None;
            }
        }
    }
}

fn listed_cloud_files(catalogue: &FolderCatalogue) -> HashSet<PathBuf> {
    catalogue.listed_files().filter(|(_, meta)| meta.is_some_and(falcon_decode::metadata_is_cloud_placeholder))
        .map(|(path, _)| path.to_owned()).collect()
}

impl Offer {
    pub fn has_photos(&self) -> bool { self.available > 0 }

    pub fn publish_exhausted(&self, route: &Route, folder: &Path) -> bool {
        let Some(cloud) = self.exhausted.get().filter(|_| !self.resolved) else { return false };
        for (slot, &online) in cloud.iter().enumerate().take(self.width) {
            let result = if slot >= usize::from(self.available) { Cover::NoPhoto }
                else if online { Cover::CloudOnly } else { Cover::Failed };
            route.send(Message::Fact(Fact::Cover { folder: folder.to_owned(), slot: slot as u8, result }));
        }
        true
    }
}

fn split_stem(shot: &Shot) -> Option<&str> {
    let stem = shot.jpg.as_deref().or(shot.raw.as_deref())?.file_stem()?.to_str()?;
    (stem != shot.name).then_some(stem)
}

fn listed_cloud_source(shot: &Shot, cloud: &HashSet<PathBuf>) -> bool {
    // A split group can still change the RAW partner when a local file's header is read.
    source(shot).is_some_and(|path| cloud.contains(path))
        && (split_stem(shot).is_none() || shot.jpg.iter().chain(&shot.raw).all(|path| cloud.contains(path)))
}

impl Plan {
    fn from_listing(catalogue: FolderCatalogue, shots: Vec<Shot>, peek: &ReviewPeek, limit: usize, cloud: &HashSet<PathBuf>) -> Self {
        let total = shots.len();
        let slots: Vec<_> = shots
            .into_iter()
            .take(limit)
            .map(|shot| {
                let split_stem = split_stem(&shot).map(str::to_owned);
                let turns = match peek {
                    ReviewPeek::Known { snapshot, .. } => {
                        snapshot.rotations.get(&shot.name).copied().unwrap_or(0)
                    }
                    _ => 0,
                };
                let listed_cloud = listed_cloud_source(&shot, cloud);
                Slot { shot, turns, split_stem, listed_cloud }
            })
            .collect();
        let catalogue = slots.iter().any(|s| s.split_stem.is_some()).then_some(catalogue);
        Self { slots, total, catalogue }
    }

    /// A page may keep these three identities after cache eviction. An unresolved split
    /// for a different (failed) slot must never pin its whole catalogue to a page card.
    fn resolved_offer(&self, offer: &Offer, replacements: &[Option<Slot>; 3]) -> Offer {
        let slots = self
            .slots
            .iter()
            .take(offer.width)
            .enumerate()
            .map(|(i, slot)| {
                let selected = replacements[i].as_ref().unwrap_or(slot);
                Slot { shot: selected.shot.clone(), turns: selected.turns, split_stem: None, listed_cloud: false }
            })
            .collect();
        Offer { plan: Arc::new(Mutex::new(Plan { slots, total: self.total, catalogue: None })), resolved: true, ..offer.clone() }
    }

    fn refine(&mut self, i: usize, folder: &Path, route: &Route, cloud: &CloudProbe) -> io::Result<()> {
        let Some(stem) = self.slots[i].split_stem.clone() else { return Ok(()) };
        // The store lets the listings of the folders used longest ago go ([`Listing::release`]).
        if self.catalogue.is_none() {
            self.catalogue = Some(super::listing::read_catalogue(folder, &|| !wait_for_turn(route))?);
        }
        let catalogue = self.catalogue.as_mut().expect("read above");
        let open = |p: &Path| {
            if cloud(p) {
                None
            } else {
                crate::review_peek::open_local(p).ok()
            }
        };
        let shots = catalogue.cover_shots(&stem, open, || !wait_for_turn(route))?;
        let listed_cloud: HashSet<_> = catalogue.listed_files()
            .filter(|(_, meta)| meta.is_some_and(falcon_decode::metadata_is_cloud_placeholder))
            .map(|(path, _)| path).collect();
        for slot in self.slots.iter_mut().filter(|s| s.split_stem.as_ref() == Some(&stem)) {
            slot.shot = shots
                .iter()
                .find(|s| s.name == slot.shot.name)
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?
                .clone();
            slot.listed_cloud = source(&slot.shot).is_some_and(|p| listed_cloud.contains(p));
            slot.split_stem = None;
        }
        if self.slots.iter().all(|s| s.split_stem.is_none()) {
            self.catalogue = None;
        }
        Ok(())
    }
}

pub(super) struct Job {
    pub offer: Offer,
    pub route: Route,
    pub folder: PathBuf,
    pub slots: [bool; 3],
    pub size: CoverSize,
    pub keep_sources: bool,
    /// The surface keeps the pictures it is given (the Folders panel's store): one larger than a thumbnail is made
    /// a thumbnail here, on the cover worker, never on the interface thread.
    pub fit: bool,
}

impl turn::Work for Job {
    fn folder(&self) -> Option<&Path> {
        Some(&self.folder)
    }

    fn cancelled(&self) -> bool {
        self.route.cancelled()
    }

    fn sharpening(&self) -> bool {
        self.offer.resolved && self.size == CoverSize::Card
    }
}

type Drawn = Result<(Stored, Arc<Pixels>), Cover>;

impl Job {
    fn publish(&self, slot: usize, result: Drawn, keep: &Keep) {
        let folder = self.folder.clone();
        let message = match result {
            Ok((picture, pixels)) => {
                let size = picture.size;
                keep.store_cover(&folder, &self.offer, slot, picture);
                // A kept larger picture (the 480 px one a front page card was sharpened to) answers a thumbnail
                // request; the Folders panel keeps a thumbnail.
                if self.fit && pixels.width().max(pixels.height()) > crate::THUMB_DIM {
                    let pixels = Arc::new(crate::folder_thumbs::fitted((*pixels).clone()));
                    Message::Picture { folder, slot: slot as u8, pixels, size: CoverSize::Thumbnail }
                } else {
                    Message::Picture { folder, slot: slot as u8, pixels, size }
                }
            }
            Err(result) => Message::Fact(Fact::Cover { folder, slot: slot as u8, result }),
        };
        self.route.send(message);
    }

    fn read(&self, reader: &Reader, budget: &thumb_budget::PixelBudget, keep: &Keep, peek: fn(&Path) -> ReviewPeek)
        -> Option<(PathBuf, Offer)> {
        let mut plan = self.offer.plan.lock().unwrap_or_else(|e| e.into_inner());
        let sharpening = self.offer.resolved && self.size == CoverSize::Card;
        if self.offer.publish_exhausted(&self.route, &self.folder) { return None; }
        let can_substitute = !sharpening && (self.offer.resolved || plan.total > self.offer.width);
        let mut missing = Vec::new();
        let mut has_picture = false;
        let mut cloud = [false; 3];
        for (index, i) in (0..3).filter(|&i| self.slots[i]).enumerate() {
            if self.route.cancelled() { return None; }
            #[cfg(test)]
            if let Some(log) = &reader.slot_started {
                let _ = log.send((self.folder.clone(), i as u8, self.size));
            }
            if index == 0 && (self.route.yield_to_foreground() || super::listing::local_path(&self.folder).is_err()) {
                for slot in (0..3).filter(|&slot| self.slots[slot]) {
                    let result = if slot < plan.slots.len() { Cover::Failed } else { Cover::NoPhoto };
                    self.publish(slot, Err(result), keep);
                }
                return None;
            }
            let cached = keep.cover(&self.folder, &self.offer, i, self.size);
            let result = read_slot(&mut plan, i, cached.as_ref(), self, budget, reader);
            cloud[i] = matches!(result, Err(Cover::CloudOnly));
            match result {
                Err(reason) if !has_picture || (can_substitute && self.offer.resolved) => missing.push((i, reason)),
                result => {
                    // A card with a readable picture keeps its ordinary positions and cloud indicators.
                    has_picture |= result.is_ok();
                    if !self.offer.resolved {
                        for (slot, reason) in missing.drain(..) { self.publish(slot, Err(reason), keep); }
                    }
                    self.publish(i, result, keep);
                }
            }
        }
        let mut replacements = [None, None, None];
        let mut alternatives = Alternatives::new(self.offer.width);
        let mut failures = Vec::new();
        for (i, reason) in missing {
            let cached = keep.cover(&self.folder, &self.offer, i, self.size);
            let mut result = Err(reason);
            while can_substitute && !self.route.cancelled() {
                let alternatives_in_overflow = alternatives.next >= plan.slots.len();
                let Some((candidates, at)) = alternatives.next(&mut plan, self, peek) else { break };
                let attempt = read_slot(candidates, at, cached.as_ref(), self, budget, reader);
                if at < 3 && !alternatives_in_overflow {
                    cloud[at] = matches!(attempt, Err(Cover::CloudOnly));
                }
                if let Ok(picture) = attempt {
                    replacements[i] = Some(candidates.slots[at].clone());
                    has_picture = true;
                    result = Ok(picture);
                    break;
                }
            }
            match result {
                Ok(picture) => self.publish(i, Ok(picture), keep),
                Err(reason) => failures.push((i, reason)),
            }
        }
        if !has_picture && plan.total > 0 && !self.offer.resolved && !self.route.cancelled()
            && (plan.total <= plan.slots.len() || alternatives.overflow.is_some())
        {
            let _ = self.offer.exhausted.set(cloud);
        }
        for (i, reason) in failures { self.publish(i, Err(reason), keep); }
        if self.offer.resolved {
            // Future restores and sharper pictures must follow the same photo this surface now shows.
            for (i, selected) in replacements.into_iter().enumerate() {
                if let Some(slot) = selected { plan.slots[i] = slot; }
            }
            return None;
        }
        (self.keep_sources && has_picture)
            .then(|| (self.folder.clone(), plan.resolved_offer(&self.offer, &replacements)))
    }

    pub fn failed(self) {
        for slot in (0..3).filter(|&i| self.slots[i as usize]) {
            let result = if slot < self.offer.available { Cover::Failed } else { Cover::NoPhoto };
            self.route.send(Message::Fact(Fact::Cover { folder: self.folder.clone(), slot, result }));
        }
        self.route.send_completion(Message::CoverDone(None));
    }
}

/// Starts one cover worker of `worker`'s queue; false when the machine gave no thread.
///
/// Each worker is a private one-thread pool: JPEG's Rayon helpers run there at the worker's priority, and there is
/// no other decode to enter while holding a per-photo lock.
pub(super) fn start(
    worker: turn::Worker<Job>,
    reader: Reader,
    budget: Arc<thumb_budget::PixelBudget>,
    keep: Arc<Keep>,
    peek: fn(&Path) -> ReviewPeek,
    stats: Arc<super::stats::Stats>,
) -> bool {
    let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(1).thread_name(|_| "falcon-folder-covers".into()).build()
    else {
        return false;
    };
    pool.spawn(move || {
        falcon_decode::walk::refuse_cloud_downloads_on_this_thread();
        super::stats::count_on_this_thread(&stats);
        let _priority = ReadClass::Rest.enter();
        worker.run(|_, mut job, seat| {
            job.route.seat = Some(seat);
            if job.route.cancelled() {
                job.route.send_completion(Message::CoverDone(None));
                return;
            }
            let source = job.read(&reader, &budget, &keep, peek);
            job.route.send_completion(Message::CoverDone(source));
        });
    });
    true
}

/// Try the unused, naturally ordered photos once across the requested slots. Most folders need
/// only the initial three identities. Only a failed cover can require a longer temporary listing.
struct Alternatives {
    next: usize,
    overflow: Option<Plan>,
}

impl Alternatives {
    fn new(width: usize) -> Self { Self { next: width, overflow: None } }

    fn next<'a>(&'a mut self, plan: &'a mut Plan, job: &Job, peek: fn(&Path) -> ReviewPeek)
        -> Option<(&'a mut Plan, usize)> {
        if self.next < plan.slots.len() {
            let i = self.next;
            self.next += 1;
            return Some((plan, i));
        }
        if !job.offer.resolved && plan.total <= plan.slots.len() { return None; }
        if self.overflow.is_none() {
            let cancelled = || !wait_for_turn(&job.route);
            if cancelled() { return None; }
            let mut catalogue = super::listing::read_catalogue(&job.folder, &cancelled).ok()?;
            let mut shots = catalogue.entry_shots(cancelled).ok()?;
            shots.retain(|s| !plan.slots.iter().any(|selected| selected.shot.name == s.name));
            super::worker::order_photos(&mut shots);
            if cancelled() { return None; }
            let cloud = listed_cloud_files(&catalogue);
            self.overflow = Some(Plan::from_listing(catalogue, shots, &peek(&job.folder), usize::MAX, &cloud));
        }
        let extra = self.overflow.as_mut()?;
        let i = self.next - plan.slots.len();
        if i >= extra.slots.len() { return None; }
        self.next += 1;
        Some((extra, i))
    }
}

fn source(shot: &Shot) -> Option<&Path> {
    crate::roll_thumbs::picture_path(shot).or(shot.jpg.as_deref())
}

fn unavailable(path: &Path, cloud: &CloudProbe) -> Option<Cover> {
    if cloud(path) {
        return Some(Cover::CloudOnly);
    }
    match std::fs::symlink_metadata(path) {
        Ok(m) if falcon_decode::metadata_is_cloud_placeholder(&m) => Some(Cover::CloudOnly),
        Ok(m) if m.is_file() => None,
        _ => Some(Cover::Failed),
    }
}

/// Waits until the job may decode (`turn`, rule 3); false when it was cancelled.
fn wait_for_turn(route: &Route) -> bool {
    route.wait(turn::Wait::Decode);
    !route.cancelled()
}

/// Waits until the job may decode and has room for `pixels` (`turn`, rule 3); `None` when it was cancelled.
fn room<'a>(route: &Route, budget: &'a thumb_budget::PixelBudget, pixels: u64) -> Option<thumb_budget::Permit<'a>> {
    route.wait_until(|| if route.held(turn::Wait::Decode) { None } else { turn::room(budget, pixels, route.on_screen()) })
}

fn read_slot(
    plan: &mut Plan,
    i: usize,
    cached: Option<&Stored>,
    job: &Job,
    budget: &thumb_budget::PixelBudget,
    reader: &Reader,
) -> Drawn {
    // A decoder rejecting one source (including a panic) must still allow the next candidate.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode_slot(plan, i, cached, job, budget, reader)
    })).unwrap_or(Err(Cover::Failed))
}

fn decode_slot(
    plan: &mut Plan,
    i: usize,
    cached: Option<&Stored>,
    job: &Job,
    budget: &thumb_budget::PixelBudget,
    reader: &Reader,
) -> Drawn {
    let cloud = &reader.cloud;
    let Some(slot) = plan.slots.get_mut(i) else { return Err(Cover::NoPhoto) };
    if slot.listed_cloud { return Err(Cover::CloudOnly); }
    if job.route.yield_to_foreground() {
        return Err(Cover::Failed);
    }
    if let Some(stored) = cached.filter(|p| p.name == slot.shot.name) {
        if let Some(state) = source(&slot.shot).and_then(|p| unavailable(p, cloud)) {
            return Err(state);
        }
        return Ok(stored.clone().draw(reader, slot.turns));
    }
    if !wait_for_turn(&job.route) {
        return Err(Cover::Failed);
    }
    if plan.refine(i, &job.folder, &job.route, cloud).is_err() {
        return Err(Cover::Failed);
    }
    if !wait_for_turn(&job.route) {
        return Err(Cover::Failed);
    }
    let slot = &mut plan.slots[i];
    if slot.listed_cloud { return Err(Cover::CloudOnly); }
    let Some(path) = source(&slot.shot) else { return Err(Cover::Failed) };
    if let Some(state) = unavailable(path, cloud) {
        return Err(state);
    }
    // The reader follows bytes. A whole PNG named JPG must reserve the PNG's pixels; a
    // finished passenger may instead expose its RAW. Check the effective source as well.
    let checked = falcon_decode::shot_by_bytes(&slot.shot);
    let shot = checked.as_ref();
    let Some(path) = source(shot) else { return Err(Cover::Failed) };
    if let Some(state) = unavailable(path, cloud) {
        return Err(state);
    }
    if !wait_for_turn(&job.route) {
        return Err(Cover::Failed);
    }
    let charge = thumb_budget::charge(shot);
    let busy = || job.route.held(turn::Wait::Decode);
    loop {
        let Some(permit) = room(&job.route, budget, charge) else { return Err(Cover::Failed) };
        if let Some(state) = unavailable(path, cloud) {
            return Err(state);
        }
        if job.route.cancelled() {
            return Err(Cover::Failed);
        }
        if busy() {
            continue;
        }
        let decoded = reader.sources.get(shot, job.size.pixels());
        // As in the photo pool, only the requested thumbnail survives the decode. Give the room
        // back before orientation, colour conversion or any waiting for a new gesture.
        drop(permit);
        let picture = match decoded {
            Ok(photo) => {
                if job.route.cancelled() {
                    return Err(Cover::Failed);
                }
                let orientation = if photo.orientation.is_some() {
                    photo.orientation
                } else {
                    if !wait_for_turn(&job.route) {
                        return Err(Cover::Failed);
                    }
                    if let Some(state) = unavailable(path, cloud) {
                        return Err(state);
                    }
                    falcon_decode::roll_thumb::local_base_orientation(shot)
                };
                HeldPicture {
                    source: photo,
                    base: falcon_decode::orientation_to_turns(orientation.unwrap_or(1)),
                    display: None,
                }
            }
            Err(_) if cloud(path) => return Err(Cover::CloudOnly),
            Err(_) => return Err(Cover::Failed),
        };
        if let std::borrow::Cow::Owned(refined) = checked {
            slot.shot = refined;
        }
        let stored = Stored { name: slot.shot.name.clone(), size: job.size, picture };
        return Ok(stored.draw(reader, slot.turns));
    }
}
