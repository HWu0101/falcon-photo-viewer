//! Pictures for one open tree. Only visits to a visible tile advance its recency.
use super::{PhotoKey, RollSnapshot, State};
use falcon_color::Gamut;
use falcon_decode::roll_thumb::packed::Packed;
use falcon_gpu::roll::Tier;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Change {
    pub generation: u64,
    pub source_revision: u64,
    pub turns: u32,
}
pub(crate) type Changes = Arc<HashMap<PhotoKey, Change>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Key {
    pub photo: PhotoKey,
    listing: u64,
    tier: u32,
    gamut: i32,
    profile: u64,
    pub(super) stamp: Option<(u64, SystemTime)>,
    pub change: Change,
}
impl Key {
    pub fn new(
        s: &RollSnapshot,
        photo: PhotoKey,
        tier: Tier,
        _size: [u32; 2],
        gamut: Gamut,
        profile: u64,
        changes: &Changes,
    ) -> Self {
        let record = &s.folders[&photo.folder].record;
        let stamp = record.picture_stamp(photo.row as usize);
        Self {
            photo,
            listing: record.picture_read(photo.row),
            // Frames contain the whole picture. A card crop and a fitted tile share pixels.
            tier: tier as u32,
            gamut: gamut.to_i32(),
            profile,
            stamp,
            change: Change {
                turns: u32::from(s.pending_turn(photo).unwrap_or(0)),
                ..changes.get(&photo).copied().unwrap_or_default()
            },
        }
    }
    pub fn at_class(self, class: Tier) -> Self { Self { tier: class as u32, ..self } }
    pub fn belongs_to(self, shown: &RollSnapshot) -> bool {
        shown.folders.get(&self.photo.folder).is_some_and(|node| (self.photo.row as usize) < node.record.len() && node.record.picture_read(self.photo.row) == self.listing)
    }
    pub fn auto_orient(self) -> bool { self.profile & super::AUTO_OFF == 0 }
    pub fn class(self) -> Tier { Tier::ALL[self.tier as usize] }
    pub fn compatible(self, other: Self) -> bool {
        self.photo == other.photo && self.listing == other.listing && self.gamut == other.gamut && self.profile == other.profile
            && self.stamp == other.stamp && self.change == other.change
    }
}

/// Coverage concerns the pixels actually sampled, including a card's centre crop.
pub(crate) fn covers(image: [u32; 2], destination: [u32; 2], fill: bool) -> bool {
    if image.contains(&0) { return false; }
    let axes = [image[0] >= destination[0], image[1] >= destination[1]];
    if fill { axes[0] && axes[1] } else { axes[0] || axes[1] }
}

pub(crate) type Shared = Arc<Mutex<Store>>;
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Stamp {
    Present(u64, SystemTime),
    Absent,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FileState([Stamp; 2]);
impl FileState {
    pub fn read(shot: &falcon_decode::Shot) -> Option<Self> {
        let file = super::picture_path(shot)?;
        let sidecar = falcon_decode::sidecar_path_for(file, !shot.has_jpg);
        let stamp = |path: &std::path::Path| match std::fs::metadata(path) {
            Ok(meta) => meta.modified().map_or(Stamp::Unknown, |time| Stamp::Present(meta.len(), time)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Stamp::Absent,
            Err(_) => Stamp::Unknown,
        };
        Some(Self([stamp(file), stamp(&sidecar)]))
    }

    pub fn matches_picture(self, file: &std::fs::File) -> bool {
        file.metadata().is_ok_and(|m| m.modified().is_ok_and(|time| self.0[0] == Stamp::Present(m.len(), time)))
    }

    pub fn sidecar_absent(self) -> bool { self.0[1] == Stamp::Absent }
}
#[derive(Clone)]
enum Pixels {
    Packed(Packed),
    Shared(Arc<crate::shared_thumb::Display>),
    /// A Review tile retains precisely the allocation that its Slint image presents.
    Panel(slint::SharedPixelBuffer<slint::Rgba8Pixel>),
}
#[derive(Clone)]
pub(crate) struct Image {
    pub serial: u64,
    pub width: u32,
    pub height: u32,
    /// The decode reached the original's resolution or the largest supported atlas size.
    pub terminal: bool,
    pixels: Pixels,
}
impl Image {
    pub fn with_terminal(mut self, terminal: bool) -> Self {
        self.terminal = terminal;
        self
    }
    fn serial() -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }
    pub fn buffer(&self) -> slint::SharedPixelBuffer<slint::Rgba8Pixel> {
        match &self.pixels {
            Pixels::Shared(display) => display.pixels.clone(),
            Pixels::Panel(buffer) => buffer.clone(),
            Pixels::Packed(p) => slint::SharedPixelBuffer::clone_from_slice(&p.rgba(), self.width, self.height),
        }
    }
    pub fn shared_buffer(&self) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
        match &self.pixels {
            Pixels::Shared(display) => Some(display.pixels.clone()),
            Pixels::Panel(buffer) => Some(buffer.clone()),
            Pixels::Packed(_) => None,
        }
    }
    pub fn bytes(&self) -> usize {
        match &self.pixels {
            Pixels::Packed(p) => p.bytes(),
            Pixels::Shared(p) => p.bytes(),
            Pixels::Panel(buffer) => buffer.as_bytes().len(),
        }
    }
    pub(crate) fn is_packed(&self) -> bool { matches!(self.pixels, Pixels::Packed(_)) }

    pub(crate) fn unpacked_rgba(&self) -> Option<&[u8]> {
        match &self.pixels {
            Pixels::Packed(_) => None,
            Pixels::Shared(display) => Some(display.pixels.as_bytes()),
            Pixels::Panel(buffer) => Some(buffer.as_bytes()),
        }
    }

    pub fn rgba(&self) -> Vec<u8> {
        match &self.pixels {
            Pixels::Packed(p) => p.rgba(),
            Pixels::Shared(p) => p.pixels.as_bytes().to_vec(),
            Pixels::Panel(buffer) => buffer.as_bytes().to_vec(),
        }
    }
}
impl From<slint::SharedPixelBuffer<slint::Rgba8Pixel>> for Image {
    fn from(buffer: slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> Self {
        Self { serial: Self::serial(), width: buffer.width(), height: buffer.height(), terminal: false, pixels: Pixels::Panel(buffer) }
    }
}
impl From<Packed> for Image {
    fn from(p: Packed) -> Self { Self { serial: Self::serial(), width: p.width, height: p.height, terminal: false, pixels: Pixels::Packed(p) } }
}
impl From<Arc<crate::shared_thumb::Display>> for Image {
    fn from(p: Arc<crate::shared_thumb::Display>) -> Self {
        Self { serial: Self::serial(), width: p.pixels.width(), height: p.pixels.height(), terminal: false, pixels: Pixels::Shared(p) }
    }
}
struct Entry {
    image: Arc<Image>,
    first_slot: Option<falcon_gpu::roll_pages::Reservation>,
    file_state: Option<FileState>,
    state: State,
    shown: u64,
}
pub(crate) struct Store {
    entries: BTreeMap<Key, Entry>,
    oldest: BTreeSet<(u64, Key)>,
    clock: u64,
    expiry: Option<Expiry>,
    pub bytes: usize,
    pub(crate) charged: Arc<std::sync::atomic::AtomicUsize>,
    // Disposable RGBA copies for the predicted return screen. The ordinary copies keep
    // their existing eviction order and expiry allowance.
    return_pixels: HashMap<u64, Arc<Vec<u8>>>,
    return_bytes: usize,
    pub limit: usize,
}
/// Ranks delegate to the immutable Library order. The two ends are the only possible
/// farthest photos, even if the person steps on while the release is running.
struct Expiry {
    revision: u64,
    choice: u64,
    order: std::collections::VecDeque<(usize, Key)>,
}
// Includes the two index entries, their spare capacity and the shared allocation.
pub(crate) const OVERHEAD: usize = 768;
const RETURN_OVERHEAD: usize = 128;
pub(crate) fn log_return_copies(event: &str, count: usize, bytes: usize) {
    if count != 0 && crate::support::diagnostic_logging_enabled() {
        crate::support::log_event(&format!("library: {event} {count} return copies ({:.2} MB)", bytes as f64 / 1_000_000.0));
    }
}

impl Store {
    #[cfg(test)]
    pub(crate) fn measure_year(&self) -> (usize, usize, usize) {
        let sources: Vec<_> = self.entries.iter().collect();
        let mut year = Self::new(self.limit);
        let mut total = 0;
        for index in 0..45_204 {
            let (&source, entry) = sources[index % sources.len()];
            let key = Key {
                photo: PhotoKey {
                    folder: (index % 82) as u32,
                    row: (index / 82) as u32,
                },
                ..source
            };
            total += entry.image.bytes() + OVERHEAD;
            year.insert(key, entry.state, (*entry.image).clone(), true, None, None);
        }
        assert!(year.bytes <= self.limit);
        if total <= self.limit {
            assert_eq!(year.entries.len(), 45_204);
        }
        year.stats()
    }
    #[cfg(test)]
    pub(crate) fn sample(&self, count: usize) -> Vec<Arc<Image>> {
        self.entries
            .values()
            .take(count)
            .map(|e| e.image.clone())
            .collect()
    }
    #[cfg(test)]
    pub(crate) fn retained_ranks(&self, snapshot: &RollSnapshot) -> std::collections::BTreeSet<usize> {
        self.entries.keys().filter_map(|key| snapshot.order.ranks.get(&key.photo).copied()).collect()
    }

    #[cfg(test)]
    pub(crate) fn stats(&self) -> (usize, usize, usize) {
        (
            self.entries.len(),
            self.entries.values().map(|e| e.image.bytes()).sum::<usize>()
                + self.return_pixels.values().map(|p| p.len()).sum::<usize>(),
            self.bytes + self.return_bytes,
        )
    }
    pub fn new(limit: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            oldest: BTreeSet::new(),
            clock: 0,
            expiry: None,
            bytes: 0,
            charged: Default::default(),
            return_pixels: HashMap::new(),
            return_bytes: 0,
            limit,
        }
    }
    pub fn state(&self, key: &Key) -> Option<State> {
        self.entries.get(key).map(|e| e.state)
    }
    pub fn forget(&mut self, photo: PhotoKey) {
        let first = Key {
            photo,
            listing: 0,
            tier: 0,
            gamut: i32::MIN,
            profile: 0,
            stamp: None,
            change: Change::default(),
        };
        while let Some((&key, _)) = self.entries.range(first..).next() {
            if key.photo != photo {
                break;
            }
            let entry = self.entries.remove(&key).unwrap();
            self.oldest.remove(&(entry.shown, key));
            self.bytes -= entry.image.bytes() + OVERHEAD;
            self.forget_return(entry.image.serial);
        }
        self.publish_bytes();
    }
    fn publish_bytes(&self) {
        self.charged.store(self.bytes, std::sync::atomic::Ordering::Relaxed);
    }

    pub(crate) fn return_pixels(&self, serial: u64) -> Option<Arc<Vec<u8>>> {
        self.return_pixels.get(&serial).cloned()
    }

    pub(crate) fn return_copy_stats(&self) -> (usize, usize) {
        (self.return_pixels.len(), self.return_bytes)
    }

    pub(crate) fn clear_return(&mut self) {
        let (count, bytes) = self.return_copy_stats();
        self.return_pixels = HashMap::new();
        self.return_bytes = 0;
        log_return_copies("gave back", count, bytes);
    }

    fn forget_return(&mut self, serial: u64) {
        if let Some(pixels) = self.return_pixels.remove(&serial) {
            self.return_bytes -= pixels.capacity() + RETURN_OVERHEAD;
        }
    }

    fn return_room(&self) -> usize {
        self.limit.saturating_sub(self.bytes + self.return_bytes)
    }

    /// Keep overlap with the previous prediction and admit only copies that fit beside
    /// the usual retained thumbnails. The worker expands the returned images without this lock.
    pub(crate) fn plan_return(&mut self, images: BTreeMap<Key, Arc<Image>>) -> Vec<(Key, Arc<Image>)> {
        let wanted: BTreeSet<_> = images.values().map(|image| image.serial).collect();
        let (count, bytes) = self.return_copy_stats();
        self.return_pixels.retain(|serial, _| wanted.contains(serial));
        self.return_bytes = self.return_pixels.values().map(|p| p.capacity() + RETURN_OVERHEAD).sum();
        log_return_copies("gave back", count - self.return_pixels.len(), bytes - self.return_bytes);
        let mut room = self.return_room();
        images.into_iter().filter(|(_, image)| {
            let charge = image.width as usize * image.height as usize * 4 + RETURN_OVERHEAD;
            if self.return_pixels.contains_key(&image.serial) || charge > room { return false; }
            room -= charge;
            true
        }).collect()
    }

    pub(crate) fn keep_return(&mut self, key: Key, serial: u64, pixels: Vec<u8>) {
        let charge = pixels.capacity() + RETURN_OVERHEAD;
        if charge <= self.return_room() && !self.return_pixels.contains_key(&serial)
            && self.entries.get(&key).is_some_and(|e| e.image.serial == serial) {
            self.return_bytes += charge;
            self.return_pixels.insert(serial, Arc::new(pixels));
        }
    }

    /// Detach all stored pixels while preserving the UI's lock-free meter.
    pub(crate) fn take_all(&mut self) -> Self {
        let empty = Self { charged: self.charged.clone(), ..Self::new(0) };
        let old = std::mem::replace(self, empty);
        self.publish_bytes();
        old
    }
    /// Best already retained first picture for one hover; never asks for a thumbnail.
    pub fn largest(&mut self, key: Key) -> Option<Arc<Image>> {
        let selected = Tier::ALL.iter().map(|&tier| key.at_class(tier))
            .filter_map(|k| self.entries.get(&k).map(|e| (k, u64::from(e.image.width) * u64::from(e.image.height))))
            .max_by_key(|&(_, area)| area)?.0;
        self.shown(&selected).map(|(_, image)| image)
    }
    /// The exact bytes accepted by a drawing slot, if still retained. Another preview
    /// at identical dimensions can replace it between a worker completion and a draw.
    pub fn landed(&self, key: Key, serial: u64) -> Option<Arc<Image>> {
        if serial == 0 { return None; }
        Tier::ALL.iter().find_map(|&tier| self.entries.get(&key.at_class(tier))
            .filter(|entry| entry.image.serial == serial).map(|entry| entry.image.clone()))
    }
    /// One lookup per class, independent of the number of pictures in the tree. Prefer the
    /// smallest covering sharp frame; otherwise show the largest available frame immediately.
    /// Only a visible use advances recency, exactly as `shown` did for exact-size entries.
    pub fn best(&mut self, key: &Key, destination: [u32; 2], fill: bool, visible: bool)
        -> Option<(Key, State, Arc<Image>)> {
        let mut best: Option<(Key, bool, u64)> = None;
        for class in Tier::ALL {
            // Small and Medium show the common photo thumbnail even after a Large visit.
            if key.class() == Tier::Medium && class != Tier::Medium { continue; }
            let candidate = Key { tier: class as u32, ..*key };
            let Some(entry) = self.entries.get(&candidate) else { continue };
            let image_size = [entry.image.width, entry.image.height];
            // A verified intermediate can be insufficient for its decode class yet cover
            // this smaller request. Readiness is separate from actual display coverage.
            let covering = if entry.state == State::Rough {
                false
            } else if key.class() == Tier::Medium {
                entry.state == State::Sharp
            } else if class == Tier::Medium && key.class().side() > crate::THUMB_DIM {
                entry.image.terminal
            } else {
                entry.state != State::Empty && (entry.image.terminal || covers(image_size, destination, fill))
            };
            let area = u64::from(image_size[0]) * u64::from(image_size[1]);
            if best.is_none_or(|(_, good, pixels)| (covering && !good)
                || (covering == good && if covering { area < pixels } else { area > pixels })) {
                best = Some((candidate, covering, area));
            }
        }
        let (selected, sharp, _) = best?;
        let (state, image) = if visible {
            self.shown(&selected)?
        } else {
            let entry = self.entries.get(&selected)?;
            (entry.state, entry.image.clone())
        };
        let display = if sharp { State::Sharp } else if state == State::Rough { State::Rough } else { State::Soft };
        Some((selected, display, image))
    }
    pub fn file_state(&self, key: &Key) -> Option<FileState> {
        self.entries.get(key)?.file_state
    }
    pub fn first_upload(&self, key: &Key, r: falcon_gpu::roll_pages::Reservation) -> bool {
        self.entries
            .get(key)
            .is_some_and(|e| e.first_slot == Some(r))
    }
    pub fn shown(&mut self, key: &Key) -> Option<(State, Arc<Image>)> {
        let entry = self.entries.get_mut(key)?;
        self.oldest.remove(&(entry.shown, *key));
        self.clock += 1;
        entry.shown = self.clock;
        self.oldest.insert((entry.shown, *key));
        Some((entry.state, entry.image.clone()))
    }
    pub fn insert(
        &mut self,
        key: Key,
        state: State,
        image: impl Into<Image>,
        visible: bool,
        file_state: Option<FileState>,
        first_slot: Option<falcon_gpu::roll_pages::Reservation>,
    ) {
        let mut image = image.into();
        // A complete shared base smaller than its fixed stop has exhausted its source.
        if key.class() == Tier::Medium && state == State::Sharp {
            image.terminal |= image.width.max(image.height) < Tier::Medium.side();
        }
        let charge = image.bytes() + OVERHEAD;
        if charge > self.limit || (self.state(&key) == Some(State::Sharp) && state != State::Sharp)
        {
            return;
        }
        self.expiry = None;
        let mut shown = 0;
        if let Some(e) = self.entries.remove(&key) {
            shown = e.shown;
            self.oldest.remove(&(shown, key));
            self.bytes -= e.image.bytes() + OVERHEAD;
            self.forget_return(e.image.serial);
        }
        if visible {
            self.clock += 1;
            shown = self.clock;
        }
        self.entries.insert(
            key,
            Entry {
                image: Arc::new(image),
                state,
                shown,
                file_state,
                first_slot,
            },
        );
        self.oldest.insert((shown, key));
        self.bytes += charge;
        self.trim(self.limit);
    }
    pub fn returned(&mut self) { self.expiry = None; }

    /// Expiry changes residency, leaving the active mode's insertion budget ready for the return.
    pub fn expire(&mut self, target: usize, snapshot: &RollSnapshot, anchor: usize,
        choice: &crate::roll_view::choice::Choice, protected: &[PhotoKey], screen: std::ops::Range<usize>) {
        if self.bytes <= target { return; }
        let mut expiry = self.expiry.take().filter(|e| e.revision == snapshot.revision && e.choice == choice.revision())
            .unwrap_or_else(|| {
                let mut order: Vec<_> = self.entries.keys().filter_map(|&key| {
                    let belongs = key.belongs_to(snapshot);
                    if belongs && choice.contains(snapshot, key.photo) { return None; }
                    let rank = if belongs { snapshot.order.ranks.get(&key.photo).copied() } else { None };
                    Some((rank.unwrap_or(usize::MAX), key))
                }).collect();
                order.sort_unstable();
                Expiry { revision: snapshot.revision, choice: choice.revision(), order: order.into() }
            });
        let order = &mut expiry.order;
        // The returning screen and requested identities can change at every step. Skip them
        // and put their endpoints back in rank order. Calendar cells keep their cover photos.
        let cards = snapshot.card_groups();
        let (mut left, mut right) = (Vec::new(), Vec::new());
        while self.bytes > target {
            let Some((first, _)) = order.front() else { break; };
            let last = order.back().unwrap().0;
            if cards.is_none() && screen.contains(first) && screen.contains(&last) {
                break; // all remaining entries are within the returning screen
            }
            let from_left = first.abs_diff(anchor) > last.abs_diff(anchor);
            let endpoint = if from_left { order.pop_front() } else { order.pop_back() }.unwrap();
            let (rank, key) = endpoint;
            let on_screen = rank != usize::MAX && cards.map_or_else(|| screen.contains(&rank), |groups| {
                groups.group_at(rank).is_some_and(|item| {
                    screen.contains(&item) && groups.groups[item].covers.contains(&key.photo)
                })
            });
            if protected.contains(&key.photo) || on_screen {
                if from_left { left.push(endpoint); } else { right.push(endpoint); }
                continue;
            }
            if let Some(entry) = self.entries.remove(&key) {
                self.oldest.remove(&(entry.shown, key));
                self.bytes -= entry.image.bytes() + OVERHEAD;
                self.forget_return(entry.image.serial);
            }
        }
        for entry in left.into_iter().rev() { order.push_front(entry); }
        order.extend(right.into_iter().rev());
        self.expiry = Some(expiry);
        self.publish_bytes();
    }

    pub fn trim(&mut self, limit: usize) {
        self.limit = limit;
        if limit == 0 {
            drop(self.take_all());
            return;
        }
        if self.bytes + self.return_bytes > limit { self.clear_return(); }
        while self.bytes > limit {
            let (_, key) = self.oldest.pop_first().expect("charged thumbnail");
            let entry = self.entries.remove(&key).unwrap();
            self.bytes -= entry.image.bytes() + OVERHEAD;
        }
        self.publish_bytes();
    }
}
pub(crate) fn budget(room: usize, mode: u8, custom_mb: i32) -> usize {
    use crate::support::*;
    match mode {
        MODE_PERFORMANCE => room,
        MODE_BALANCED => room / 2,
        MODE_CUSTOM => room.min(custom_mb.clamp(100, 2000) as usize * 1_000_000),
        _ => room / 8,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use falcon_decode::roll_thumb::{packed::Packed, Frame};

    fn key(row: u32) -> Key {
        Key {
            listing: 0,
            photo: PhotoKey {
                folder: row % 82,
                row: row / 82,
            },
            tier: 0,
            gamut: 0,
            profile: 0,
            stamp: None,
            change: Change::default(),
        }
    }

    #[test]
    fn kept_thumbnail_budget_evicts_by_last_shown_and_preserves_sharp() {
        let frame = Frame {
            rgba: vec![128; 64],
            w: 4,
            h: 4,
            gamut: Gamut::Srgb,
        };
        let p = Packed::new(&frame);
        let cost = p.bytes() + OVERHEAD;
        let mut store = Store::new(cost * 3);
        for i in 0..3 {
            store.insert(key(i), State::Sharp, p.clone(), true, None, None);
        }
        store.shown(&key(0)).unwrap();
        store.insert(key(3), State::Sharp, p.clone(), true, None, None);
        assert_eq!(store.state(&key(1)), None);
        store.insert(key(0), State::Soft, p, true, None, None);
        assert_eq!(store.state(&key(0)), Some(State::Sharp));
        store.trim(cost);
        assert_eq!(store.stats().0, 1);
        assert_eq!(store.state(&key(3)), Some(State::Sharp));
        store.trim(0);
        assert_eq!(store.stats(), (0, 0, 0));
    }

    #[test]
    fn kept_thumbnail_year_fits_without_growing_the_roll_record() {
        // The 64 by 48 pattern comes from the generated Library measurement.
        let rgb: Vec<_> = (0..64 * 48 * 3)
            .map(|i| ((i * 37 + i / 17) % 256) as u8)
            .collect();
        let f = Frame {
            rgba: falcon_decode::rgb_to_rgba(&rgb),
            w: 64,
            h: 48,
            gamut: Gamut::Srgb,
        };
        let packed = Packed::new(&f);
        assert_eq!(packed.rgba(), f.rgba);
        let size = packed.bytes() + OVERHEAD;
        let mut store = Store::new(size * 45_204);
        for row in 0..45_204 {
            store.insert(key(row), State::Sharp, packed.clone(), true, None, None);
        }
        let (n, payload, charged) = store.stats();
        assert_eq!((n, charged), (45_204, n * size));
        assert!(size <= rgb.len() + OVERHEAD);
        assert_eq!(store.shown(&key(0)).unwrap().1.rgba(), f.rgba);
        eprintln!("KEPT38 year rows={n} folders=82 payload={payload} charge={charged} bytes_per_photo={size}");
    }

    /// Falsifiers: use only the requested class, accept a card's long side without its
    /// short side, mix display profiles, or hide the smaller fallback while upgrading.
    #[test]
    fn classes_choose_actual_coverage_and_preserve_the_best_fallback() {
        let mut store = Store::new(8 << 20);
        let small = key(0);
        let medium = Key { tier: Tier::Medium as u32, ..small };
        let large = Key { tier: Tier::Large as u32, ..small };
        let frame = |w, h| Frame { rgba: [60, 120, 180, 255].repeat((w * h) as usize), w, h, gamut: Gamut::Srgb };
        store.insert(small, State::Sharp, Packed::new(&frame(128, 85)), true, None, None);
        let fallback = store.best(&large, [180, 120], false, true).unwrap();
        assert_eq!((fallback.0, fallback.1), (small, State::Soft));
        store.insert(medium, State::Sharp, Packed::new(&frame(256, 171)), true, None, None);
        store.insert(large, State::Sharp, Packed::new(&frame(512, 341)), true, None, None);
        assert_eq!(store.best(&small, [180, 120], false, true).unwrap().0, medium);
        assert_eq!(store.best(&large, [128, 90], true, true).unwrap().0, large, "an upgrade keeps the sharper source for a card crop");
        assert_eq!(store.best(&large, [128, 90], false, true).unwrap().0, small, "contain uses its fitted rectangle");
        assert!(store.best(&Key { profile: 1, ..small }, [94, 62], false, true).is_none());
        assert!(store.best(&Key { change: Change { generation: 1, ..Default::default() }, ..small }, [94, 62], false, true).is_none());
        let preview = Key { photo: PhotoKey { folder: 2, row: 0 }, ..large };
        store.insert(preview, State::Soft, Packed::new(&frame(256, 171)), true, None, None);
        assert_eq!(store.best(&preview, [400, 267], false, true).unwrap().1, State::Soft,
            "an intermediate that has too few pixels stays soft");
        assert_eq!(store.best(&preview, [180, 120], false, true).unwrap().1, State::Sharp,
            "a verified intermediate covers a smaller request without another read");
        assert_eq!(store.state(&preview), Some(State::Soft), "promotion changes only display readiness");
        assert!(!store.shown(&preview).unwrap().1.terminal,
            "a promoted intermediate is not a native-small terminal source");
        assert_eq!(store.bytes, store.entries.values().map(|entry| entry.image.bytes() + OVERHEAD).sum::<usize>());
        let tiny = Key { photo: PhotoKey { folder: 1, row: 0 }, tier: Tier::Medium as u32, ..small };
        store.insert(tiny, State::Sharp, Packed::new(&frame(30, 20)), true, None, None);
        assert_eq!(store.best(&tiny, [800, 600], true, true).unwrap().1, State::Sharp, "a native-small source never loops through impossible upgrades");
    }

    #[test]
    fn kept_thumbnail_colour_and_alpha_round_trip_exactly() {
        let mut random = 0x31415926u32;
        let mut pixels = vec![0; 91 * 63 * 4];
        for opaque in [true, false] {
            for compressed in [true, false] {
                for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
                    for c in p.iter_mut() {
                        random ^= random << 13;
                        random ^= random >> 17;
                        random ^= random << 5;
                        *c = if compressed {
                            (i / 20) as u8
                        } else {
                            (random >> 24) as u8
                        };
                    }
                    if opaque {
                        p[3] = 255;
                    }
                }
                let frame = Frame {
                    rgba: pixels.clone(),
                    w: 91,
                    h: 63,
                    gamut: Gamut::DisplayP3,
                };
                let packed = Packed::new(&frame);
                assert_eq!(frame.rgba, packed.rgba());
                assert!(packed.bytes() <= 91 * 63 * if opaque { 3 } else { 4 });
            }
        }
    }
}
