//! Full-size, unturned sources for zoom. RGB has already been converted for its
//! output profile. Native JPEG planes stay in source colour until a crop uploads.
use crate::*;
use std::result::Result;
use std::sync::{Condvar, OnceLock};

#[derive(Clone, Debug)]
pub(crate) struct Key {
    ticket: photo_flight::Ticket,
    pub(crate) raw: bool,
    pub(crate) dst: Gamut,
    pub(crate) profile: u64,
    // A retry belongs to the zoom input on this photo. It is not part of pixel identity.
    gesture: u64,
}

impl Key {
    pub(crate) fn follow(&self, request: &work_room::Request) {
        request.follow(&self.ticket, work_room::Priority::Current);
    }
    pub(crate) fn destination(&self) -> Option<(u64, usize)> {
        self.ticket.current()
    }

    pub(crate) fn same_source(&self, other: &Self) -> bool {
        self.raw == other.raw && self.ticket.same_receipt(&other.ticket)
    }

    pub(crate) fn colour_matches(&self, dst: Gamut) -> bool {
        self.dst == dst && (dst != Gamut::Custom || self.profile == falcon_color::custom_profile_gen())
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.same_source(other) && self.dst == other.dst && self.profile == other.profile
    }
}
impl Eq for Key {}

pub(crate) fn settled(since_move: Duration, since_return: Option<Duration>) -> bool {
    let wait = Duration::from_millis(IDLE_DEEPEN_MS);
    since_move >= wait && since_return.is_none_or(|since| since >= wait)
}

pub(crate) fn mode_allows(mode: u8, off_battery: bool) -> bool {
    mode == support::MODE_PERFORMANCE || (mode == support::MODE_BALANCED && off_battery)
}

pub(crate) fn memory_room(available: Option<u64>, floor: u64) -> usize {
    usize::try_from(available.unwrap_or_default().saturating_sub(floor)).unwrap_or(usize::MAX)
}

pub(crate) type Rgb = (Vec<u8>, u32, u32);
type SharedRgb = shared::Shared<Rgb>;
type SharedPlanes = shared::Shared<falcon_nvjpeg::YuvFrame>;

// Stable Arc construction cannot report a failed allocation. Both zoom owners need only
// shared reads, cheap clones and a count. Keep their allocation and its invariant local.
mod shared {
    use std::mem::ManuallyDrop;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Slot<T> {
        owners: AtomicUsize,
        value: T,
    }

    pub(crate) struct Shared<T> {
        ptr: NonNull<Slot<T>>,
        capacity: usize,
    }

    // SAFETY: Only shared references to T escape, and the final owner can drop T on
    // any thread. The only other shared state is the atomic owner count.
    unsafe impl<T: Send + Sync> Send for Shared<T> {}
    unsafe impl<T: Send + Sync> Sync for Shared<T> {}

    impl<T> Shared<T> {
        pub(super) fn try_new(value: T, #[cfg(test)] refuse: bool) -> Result<Self, std::collections::TryReserveError> {
            let mut storage = Vec::new();
            let slots = 1;
            // Exercise the same fallible reservation without exhausting the machine.
            #[cfg(test)]
            let slots = if refuse { usize::MAX } else { slots };
            storage.try_reserve_exact(slots)?;
            storage.push(Slot { owners: AtomicUsize::new(1), value });
            let mut storage = ManuallyDrop::new(storage);
            let capacity = storage.capacity();
            let ptr = NonNull::new(storage.as_mut_ptr()).unwrap();
            Ok(Self { ptr, capacity })
        }

        fn slot(&self) -> &Slot<T> {
            // SAFETY: Each handle owns one count. The slot stays initialized and
            // immovable for this borrow and is never accessed mutably while shared.
            unsafe { self.ptr.as_ref() }
        }

        pub(super) fn is_sole_owner(&self) -> bool {
            self.slot().owners.load(Ordering::Acquire) == 1
        }
    }

    impl<T> Clone for Shared<T> {
        fn clone(&self) -> Self {
            self.slot().owners.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .expect("too many zoom owners");
            Self { ptr: self.ptr, capacity: self.capacity }
        }
    }

    impl<T> std::ops::Deref for Shared<T> {
        type Target = T;
        fn deref(&self) -> &T { &self.slot().value }
    }

    impl<T> AsRef<T> for Shared<T> {
        fn as_ref(&self) -> &T { self }
    }

    impl<T> Drop for Shared<T> {
        fn drop(&mut self) {
            if self.slot().owners.fetch_sub(1, Ordering::AcqRel) == 1 {
                // SAFETY: Only the last decrement reaches zero. It acquires all earlier
                // owners' releases, and cloning requires a live owner. Rebuild exactly the
                // original Vec (same type, pointer, length and actual capacity) once.
                unsafe { drop(Vec::from_raw_parts(self.ptr.as_ptr(), 1, self.capacity)) }
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Stages {
    pub(crate) read: Option<Instant>,
    pub(crate) decode: Option<Instant>,
    pub(crate) colour: Option<Instant>,
}
struct Entry {
    key: Key,
    pixels: SharedRgb,
    served: &'static str,
    stages: Stages,
}
struct Flight {
    key: Key,
    has_raw: bool,
    no_room: shared::Shared<AtomicBool>,
    room_at_start: usize,
    source_bytes: u64,
    joined: bool,
    stop: Arc<AtomicBool>,
    // Ownership moves from the decoder to the interface and into an Entry, without a copy.
    completed: Option<(SharedRgb, Stages, Duration)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    NoRoom,
    Dropped(&'static str),
}

impl From<&'static str> for Failure {
    fn from(reason: &'static str) -> Self { Self::Dropped(reason) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Work { Full, Crops }

struct Refusal {
    key: Key,
    work: Work,
    bytes: u64,
    room: usize,
}

#[derive(Default)]
struct State {
    entries: arrayvec::ArrayVec<Entry, 2>,
    colour: Option<(Gamut, u64)>,
    // Each active source/role shares one order-2 receipt, through decode, cache and upload.
    claims: [photo_flight::Claims; 2],
    planes: Vec<(Key, SharedPlanes, Gamut)>,
    flight: Option<Flight>,
    attempted: Option<Key>,
    refused: Vec<Refusal>,
    // Both visible requests can publish their answer even if growing the refusal list itself fails.
    emergency: [Option<Refusal>; 2],
    gesture: u64,
    gesture_photos: [Option<identity::ShotId>; 2],
    gesture_room: usize,
    memory_refusal: Option<Key>,
    target: Option<Key>,
    mode: u8,
    protect: Option<support::ExplicitSet>,
    other: Option<(Key, u64)>,
    room: usize,
    hold: Option<&'static str>,
}
#[derive(Default)]
pub(crate) struct Sources {
    #[cfg(test)]
    pub(crate) probe: tests::MemoryProbe,
    #[cfg(test)]
    pub(crate) test_account: Arc<work_room::Account>,
    state: Mutex<State>,
    changed: Condvar,
    pool: OnceLock<Option<prep_priority::ZoomPool>>,
    pub(crate) accelerated: AtomicBool,
    pub(crate) ram_floor: AtomicU64,
    pub(crate) plane_switches: OnceLock<(Arc<AtomicBool>, Arc<AtomicBool>)>,
}
pub(crate) enum Lookup {
    Ready(SharedRgb, &'static str, Stages),
    Cold,
    NoRoom,
    Moved,
}

fn note(key: &Key, mode: u8, event: impl FnOnce() -> String) {
    if support::diagnostic_logging_enabled() {
        log_event(&format!(
            "zoom-prep place={:?} mode={} {}",
            key.destination().map(|(_, i)| i),
            support::mode_log_name(mode),
            event()
        ));
    }
}

impl State {
    fn forget(&mut self, key: &Key) {
        self.refused.retain(|r| !r.key.same_source(key));
        for slot in &mut self.emergency {
            if slot.as_ref().is_some_and(|r| r.key.same_source(key)) { *slot = None; }
        }
    }

    fn gesture_at(&self, place: usize) -> u64 {
        identity::live_id(place).filter(|id| self.gesture_photos.contains(&Some(*id)))
            .map_or(0, |_| self.gesture)
    }

    fn remember(&mut self, key: &Key, work: Work, bytes: u64, start_room: usize) {
        if key.destination().is_none() { return; }
        self.forget(key);
        let refusal = Refusal { key: key.clone(), work, bytes: bytes.max(1), room: self.room.max(start_room) };
        if self.refused.try_reserve(1).is_ok() {
            self.refused.push(refusal);
        } else {
            self.emergency.rotate_right(1);
            self.emergency[0] = Some(refusal);
        }
    }

    // The room that passed admission is the baseline, including memory the failed decode
    // returned. A fresh sample must gain a source buffer or the failed batch's workspace.
    // A later input on this photo can instead use the room measured for that gesture.
    fn refused(&self, key: &Key, explicit: bool) -> Option<&Refusal> {
        self.refused.iter().chain(self.emergency.iter().flatten()).find(|r| r.key.same_source(key)
            && !(explicit && key.gesture > r.key.gesture && self.room.max(self.gesture_room) as u64 >= r.bytes)
            && self.room.checked_sub(r.room).is_none_or(|gain| (gain as u64) < r.bytes))
    }

    fn victim(&self, key: &Key) -> Option<usize> {
        self.entries.iter().position(|e| {
            e.pixels.is_sole_owner()
                && (e.key.dst != key.dst || e.key.profile != key.profile
                    || !e.key.destination().is_some_and(|(_, i)| self.protect.is_some_and(|p| p.holds(i))))
        })
    }

    fn fits(&self, key: &Key, estimate: u64, room: usize) -> bool {
        let other = self
            .other.as_ref()
            .filter(|(k, _)| !self.entries.iter().any(|e| &e.key == k))
            .map_or(0, |(_, n)| *n);
        // Available RAM already excludes every resident buffer.
        room > 0
            && estimate.saturating_add(other) <= room as u64
            && (self.entries.len() < 2 || self.victim(key).is_some())
    }
}

impl Sources {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn zoom_gesture(&self, places: [usize; 2]) {
        let room = self.available(self.ram_floor.load(Ordering::Relaxed));
        let mut s = self.lock();
        s.gesture_room = room;
        s.gesture = s.gesture.saturating_add(1);
        s.gesture_photos = places.map(identity::live_id);
    }

    fn available(&self, floor: u64) -> usize {
        #[cfg(test)]
        if let Some(room) = self.probe.room() { return room; }
        memory_room(Some(falcon_decode::admission::remaining()), floor)
    }

    pub(crate) fn room(&self) -> usize {
        self.available(self.ram_floor.load(Ordering::Relaxed)).max(self.lock().room)
    }

    pub(crate) fn no_room(&self, key: &Key, work: Work, bytes: u64, room: usize) {
        let after = self.available(self.ram_floor.load(Ordering::Relaxed));
        self.lock().remember(key, work, bytes, room.max(after));
    }

    pub(crate) fn eligible(&self, key: &Key, crop_bytes: impl FnOnce() -> u64, planes_fit: impl Fn(u32, u32) -> bool) -> bool {
        let s = self.lock();
        let Some(r) = s.refused(key, true) else { return true };
        if s.flight.as_ref().is_some_and(|f| f.key == *key && !f.stop.load(Ordering::Acquire)) { return true; }
        if self.plane_switches.get().is_some_and(|(nv, yuv)| nv.load(Ordering::Relaxed) && yuv.load(Ordering::Relaxed))
            && key.destination().is_some_and(|(g, i)| !support::yuv_refused(g, i, support::YuvRequest::Zoom))
            && s.planes.iter().any(|(k, p, _)| k.same_source(key) && planes_fit(p.w, p.h)) {
            return r.work == Work::Full || crop_bytes() < r.bytes;
        }
        let ready = s.entries.iter().any(|e| e.key == *key);
        match r.work {
            Work::Full => ready,
            Work::Crops => ready && crop_bytes() < r.bytes,
        }
    }

    fn stop(&self, s: &mut State, reason: &'static str) {
        if let Some(f) = &s.flight {
            if !f.stop.swap(true, Ordering::AcqRel) {
                if f.joined {
                    if let Some(Some(pool)) = self.pool.get() {
                        pool.reset();
                    }
                }
                note(&f.key, s.mode, || format!("dropped reason={reason}"));
                s.attempted = None;
                self.changed.notify_all();
            }
        }
    }

    /// One tick after the screen-size pictures and both explicit crop requests have had their turn.
    /// Confirm the live photo, colour profile and policy before accepting the unturned pixels.
    pub(crate) fn focus(
        &self,
        target: Option<Key>,
        protect: support::ExplicitSet,
        hold: Option<&'static str>,
        mode: u8,
        room: usize,
        other: Option<(Key, u64)>,
    ) {
        let mut s = self.lock();
        if s.target != target {
            s.attempted = None;
            s.memory_refusal = None;
        }
        s.mode = mode;
        s.target = target.clone();
        s.protect = Some(protect);
        s.room = room;
        s.other = other;
        s.hold = hold;
        let Some(f) = s.flight.as_ref() else { return };
        let reason = if Some(&f.key) != target.as_ref() {
            Some("photo or rendering changed")
        } else {
            hold
        };
        if let Some(reason) = reason {
            self.stop(&mut s, reason);
        }
        let f = s.flight.as_mut().unwrap();
        let Some((pixels, stamps, elapsed)) = f.completed.take() else {
            return;
        };
        let f = s.flight.take().unwrap();
        let mut retired = None;
        // The completed pixels transfer into the store without allocating another RGB buffer.
        if f.stop.load(Ordering::Acquire) || f.key.destination().is_none() {
            retired = Some(pixels);
        } else if !s.fits(&f.key, 0, s.room) {
            note(&f.key, mode, || {
                "dropped reason=RAM allowance or requested sources in use".into()
            });
            f.no_room.store(true, Ordering::Release);
            s.remember(&f.key, Work::Full, f.source_bytes, f.room_at_start);
            s.attempted = None;
            retired = Some(pixels);
        } else {
            if s.entries.len() == 2 {
                let victim = s
                    .victim(&f.key)
                    .expect("admitted source has a free or replaceable slot");
                retired = Some(s.entries.remove(victim).pixels);
            }
            let served = if f.joined {
                "joined-preparation"
            } else {
                "prepared-source"
            };
            s.forget(&f.key);
            s.entries.push(Entry {
                key: f.key.clone(),
                pixels,
                served,
                stages: stamps,
            });
            note(&f.key, mode, || format!("finished ms={}", elapsed.as_millis()));
        }
        self.changed.notify_all();
        drop(s);
        if let Some(old) = retired {
            Self::retire(vec![old]);
        }
    }

    fn retire(buffers: Vec<SharedRgb>) {
        if !buffers.is_empty() {
            crate::let_go::later_counted(buffers, |p| {
                if p.is_sole_owner() {
                    p.0.capacity() as u64
                } else {
                    0
                }
            });
        }
    }

    fn reserve(&self, key: Key, bytes: u64, has_raw: bool) -> Option<Arc<AtomicBool>> {
        let mut s = self.lock();
        if s.hold.is_some()
            || s.target.as_ref() != Some(&key)
            || s.flight.is_some()
            || s.attempted.as_ref() == Some(&key)
            || s.refused(&key, false).is_some()
            || s.entries.iter().any(|e| e.key == key)
        {
            return None;
        }
        if !s.fits(&key, bytes, s.room) {
            if s.memory_refusal.as_ref() != Some(&key) {
                note(&key, s.mode, || {
                    "dropped reason=RAM allowance or requested sources in use".into()
                });
            }
            s.memory_refusal = Some(key);
            return None;
        }
        let Ok(no_room) = shared::Shared::try_new(
            AtomicBool::new(false),
            #[cfg(test)]
            self.probe.refuse_storage("flight flag"),
        ) else {
            let room = s.room;
            s.remember(&key, Work::Full, bytes, room);
            return None;
        };
        let stop = Arc::<AtomicBool>::default();
        s.attempted = Some(key.clone());
        s.flight = Some(Flight {
            no_room,
            room_at_start: s.room,
            source_bytes: bytes,
            key,
            has_raw,
            joined: false,
            stop: stop.clone(),
            completed: None,
        });
        Some(stop)
    }

    pub(crate) fn prepare(self: &Arc<Self>, key: Key, shot: &Shot, dims: (u32, u32), ram_floor: u64) {
        // Reserve a cache slot for one RGB source. The decoder prices its actual stop.
        let Some(grant) = work_room::native(self, work_room::Pool::Stopped, rgb_bytes(dims), work_room::Priority::Ahead) else {
            return;
        };
        let Some(stop) = self.reserve(key.clone(), rgb_bytes(dims), shot.has_raw) else {
            return;
        };
        let sources = self.clone();
        let shot = shot.clone();
        let receipt = stop.clone();
        let result = std::thread::Builder::new()
            .name("falcon-zoom-preparation".into())
            .spawn(move || {
                let start = Instant::now();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let pool = sources
                        .pool
                        .get_or_init(|| {
                            prep_priority::ZoomPool::new(
                                std::thread::available_parallelism().map_or(1, usize::from),
                            )
                        })
                        .as_ref()
                        .ok_or("priority pool unavailable")?;
                    {
                        let s = sources.lock();
                        let f = s
                            .flight
                            .as_ref()
                            .filter(|_| !stop.load(Ordering::Acquire))
                            .ok_or("superseded")?;
                        if f.joined {
                            pool.promote();
                        }
                    }
                    pool.run(|| sources.decode(key, &shot, dims, stop.clone(), ram_floor))
                }))
                .unwrap_or(Err(Failure::Dropped("decoder panicked")));
                drop(grant);
                #[cfg(test)]
                if result.is_ok() {
                    crate::folder_opening::round248_zoom_event(shot.jpg.as_deref(), crate::folder_opening::ZoomEvent::Prepared);
                }
                sources.finish_for(&stop, result, start);
                #[cfg(test)]
                crate::folder_opening::round248_zoom_event(shot.jpg.as_deref(), crate::folder_opening::ZoomEvent::PreparationFinished);
            });
        if result.is_err() {
            self.finish_for(&receipt, Err("worker unavailable".into()), Instant::now());
        }
    }

    fn decode(
        &self,
        key: Key,
        shot: &Shot,
        dims: (u32, u32),
        stop: Arc<AtomicBool>,
        ram_floor: u64,
    ) -> Result<(Rgb, Stages), Failure> {
        if stop.load(Ordering::Acquire) {
            return Err("superseded".into());
        }
        let path = shot.jpg.as_deref().ok_or("no finished file")?;
        // Directory metadata is safe to read for placeholders. A pair can have just its RAW online-only.
        let local = || {
            std::fs::metadata(path).ok().map(|m| {
                (
                    m.is_file(),
                    falcon_decode::metadata_is_cloud_placeholder(&m),
                    m.len(),
                )
            })
        };
        local_read(local(), |_| {
            let peak = rgb_bytes(dims);
            let free_now = self.available(ram_floor);
            let mode = {
                let mut s = self.lock();
                if !s.fits(&key, peak, s.room) {
                    return Err("RAM allowance".into());
                }
                if !s.fits(&key, peak, free_now) {
                    return Err("RAM pressure".into());
                }
                if let Some(f) = s.flight.as_mut().filter(|f| Arc::ptr_eq(&f.stop, &stop)) {
                    f.room_at_start = f.room_at_start.max(free_now);
                }
                s.mode
            };
            if stop.load(Ordering::Acquire) {
                return Err("superseded".into());
            }
            let shot = falcon_decode::shot_by_bytes(shot);
            if !shot.has_jpg || !shot.is_jpeg_source() {
                return Err("source format changed".into());
            }
            if source_dimensions(&shot) != Some(dims) {
                return Err("source dimensions changed".into());
            }
            if stop.load(Ordering::Acquire) {
                return Err("superseded".into());
            }
            note(&key, mode, || "started".into());
            let mut stages = Stages::default();
            let logging = support::diagnostic_logging_enabled();
            let (mut rgb, w, h) = local_read(local(), |_| {
                let token = stop.clone();
                let decode = || falcon_decode::decode_full_rgb_preparing(&shot, token, || {
                    if logging {
                        stages.read = Some(Instant::now());
                    }
                });
                #[cfg(test)]
                let decode = || self.probe.decode(true, decode);
                decode().map_err(|e| if falcon_decode::is_oom(&e) { Failure::NoRoom } else { "decode failed".into() })
            })?;
            if logging {
                stages.decode = Some(Instant::now());
            }
            if stop.load(Ordering::Acquire) {
                return Err("superseded".into());
            }
            let src = local_read(local(), |_| falcon_decode::try_shot_source_gamut(&shot).map_err(|_| Failure::NoRoom))?;
            if !falcon_color::transform_rgb_preparing(&mut rgb, src, key.dst, &stop) {
                return Err("superseded".into());
            }
            if logging {
                stages.colour = Some(Instant::now());
            }
            Ok(((rgb, w, h), stages))
        })
    }

    #[cfg(test)]
    fn finish(&self, result: Result<(Rgb, Stages), &'static str>, start: Instant) {
        let receipt = self.lock().flight.as_ref().unwrap().stop.clone();
        self.finish_for(&receipt, result.map_err(Failure::from), start);
    }

    fn finish_for(&self, receipt: &Arc<AtomicBool>, result: Result<(Rgb, Stages), Failure>, start: Instant) {
        let result = result.and_then(|(rgb, stages)| self.share_rgb(rgb).map(|p| (p, stages)));
        let mut s = self.lock();
        let mode = s.mode;
        let Some(f) = s.flight.as_mut().filter(|f| Arc::ptr_eq(&f.stop, receipt)) else { return };
        if let Some(Some(pool)) = self.pool.get() {
            pool.reset();
        }
        match result {
            Ok((rgb, stages)) if !f.stop.load(Ordering::Acquire) => {
                f.completed = Some((rgb, stages, start.elapsed()));
            }
            other => {
                if !f.stop.load(Ordering::Acquire) {
                    if let Err(why) = &other {
                        let reason = match why { Failure::NoRoom => "out of memory", Failure::Dropped(s) => s };
                        note(&f.key, mode, || format!("dropped reason={reason}"));
                    }
                }
                let f = s.flight.take().unwrap();
                if matches!(other, Err(Failure::NoRoom)) && !f.stop.load(Ordering::Acquire) {
                    f.no_room.store(true, Ordering::Release);
                    let after = self.available(self.ram_floor.load(Ordering::Relaxed));
                    s.remember(&f.key, Work::Full, f.source_bytes, f.room_at_start.max(after));
                    s.attempted = None;
                }
                self.changed.notify_all();
                drop(s);
                drop(other);
            }
        }
        // Successful pixels are announced by focus, after the live UI checks and stores them.
    }

    pub(crate) fn want_regions(&self, ids: &[usize], gen: u64, raw_mode: bool) {
        let mut s = self.lock();
        let gesture = s.flight.as_ref().and_then(|f| f.key.destination()).map_or(0, |(_, i)| s.gesture_at(i));
        let Some(f) = s.flight.as_mut() else { return };
        if f.stop.load(Ordering::Acquire) {
            return;
        }
        if !f.key.destination().is_some_and(|(g, i)| g == gen && ids.contains(&i)) || f.key.raw != (raw_mode && f.has_raw) {
            self.stop(&mut s, "another zoom");
        } else if f.completed.is_none() {
            f.key.gesture = f.key.gesture.max(gesture);
            if !f.joined {
                f.joined = true;
                if let Some(Some(pool)) = self.pool.get() { pool.promote(); }
            }
        }
    }

    pub(crate) fn lookup(&self, key: Key) -> Lookup {
        let mut s = self.lock();
        loop {
            if key.destination().is_none() { return Lookup::Moved; }
            if let Some(e) = s.entries.iter_mut().find(|e| e.key == key) {
                let served = std::mem::replace(&mut e.served, "cached-source");
                let stages = if served == "joined-preparation" {
                    e.stages
                } else {
                    Stages::default()
                };
                return Lookup::Ready(e.pixels.clone(), served, stages);
            }
            let current = s.target.as_ref() == Some(&key);
            let Some(f) = s.flight.as_mut().filter(|f| f.key == key) else {
                return if s.refused(&key, true).is_some_and(|r| r.work == Work::Full) { Lookup::NoRoom } else { Lookup::Cold };
            };
            if f.stop.load(Ordering::Acquire) {
                if !current { return Lookup::Moved; }
                // Reuse this slot once the stopped decoder has released its working memory.
            } else if !f.joined && f.completed.is_none() {
                f.joined = true;
                if let Some(Some(pool)) = self.pool.get() {
                    pool.promote();
                }
                #[cfg(test)]
                self.changed.notify_all();
            }
            f.key.gesture = f.key.gesture.max(key.gesture);
            #[cfg(test)]
            self.probe.waiter.store(true, Ordering::Release);
            let flight_answer = f.no_room.clone();
            s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
            if flight_answer.load(Ordering::Acquire) { return Lookup::NoRoom; }
            if s.target.as_ref() != Some(&key) && !key.destination().is_some_and(|(_, i)| s.protect.is_some_and(|p| p.holds(i))) {
                return Lookup::Moved;
            }
        }
    }

    /// Called on the interface thread while the live index describes this request.
    pub(crate) fn key(&self, id: usize, gen: u64, raw: bool, dst: Gamut, profile: u64) -> Key {
        let mut s = self.lock();
        let profile = if dst == Gamut::Custom { profile } else { 0 };
        let colour = (dst, profile);
        let mut old = Vec::new();
        if s.colour != Some(colour) {
            s.colour = Some(colour);
            old.extend(s.entries.drain(..).map(|e| e.pixels));
            if s.flight.as_ref().is_some_and(|f| (f.key.dst, f.key.profile) != colour) {
                self.stop(&mut s, "output profile changed");
            }
        }
        let gesture = s.gesture_at(id);
        let claims = &mut s.claims[usize::from(raw)];
        let ticket = claims.ticket_at(id).unwrap_or_else(||
            claims.issue(gen, id, identity::live_id(id), raw));
        drop(s);
        Self::retire(old);
        Key { ticket, raw, dst, profile, gesture }
    }

    fn share_rgb(&self, pixels: Rgb) -> Result<SharedRgb, Failure> {
        SharedRgb::try_new(
            pixels,
            #[cfg(test)]
            self.probe.refuse_storage("source storage"),
        ).map_err(|_| Failure::NoRoom)
    }

    pub(crate) fn insert(&self, key: Key, pixels: Rgb, protected: impl Fn(&Key) -> bool) -> Result<Option<SharedRgb>, Failure> {
        let pixels = self.share_rgb(pixels)?;
        let mut s = self.lock();
        // Landing moves or revokes the receipt under this same lock. A worker
        // holding the old bytes can never put them back after a replacement.
        if key.destination().is_none() || s.colour != Some((key.dst, key.profile)) { return Ok(None); }
        if let Some(e) = s.entries.iter().find(|e| e.key == key) { return Ok(Some(e.pixels.clone())); }
        let retired = (s.entries.len() == 2).then(|| {
            let i = s.entries.iter().position(|e| !protected(&e.key)).unwrap_or(0);
            s.entries.remove(i)
        });
        s.forget(&key);
        s.entries.push(Entry { key, pixels: pixels.clone(), served: "cached-source", stages: Stages::default() });
        drop(s);
        drop(retired);
        Ok(Some(pixels))
    }

    // Join a pending preparation before starting a different full decode.
    // A cached planeset may still serve, but never repeat a refused full pass.
    pub(crate) fn may_decode_planes(&self, key: &Key) -> bool {
        let s = self.lock();
        s.refused(key, true).is_none() && !s.flight.as_ref().is_some_and(|f| f.key == *key)
    }

    pub(crate) fn planes(&self, key: &Key) -> Option<(SharedPlanes, Gamut)> {
        let s = self.lock();
        key.destination()?;
        s.planes.iter().find(|(k, ..)| k.same_source(key)).map(|(_, f, src)| (f.clone(), *src))
    }

    pub(crate) fn insert_planes(&self, key: &Key, frame: falcon_nvjpeg::YuvFrame, gamut: Gamut,
        protected: impl Fn(&Key) -> bool) -> Result<Option<(SharedPlanes, Gamut)>, Failure> {
        let frame = SharedPlanes::try_new(
            frame,
            #[cfg(test)]
            self.probe.refuse_storage("plane storage"),
        ).map_err(|_| Failure::NoRoom)?;
        let mut s = self.lock();
        if key.destination().is_none() { return Ok(None); }
        if s.planes.len() < 2 { s.planes.try_reserve(1).map_err(|_| Failure::NoRoom)?; }
        let old = (s.planes.len() == 2).then(|| {
            let i = s.planes.iter().position(|(k, ..)| !protected(k)).unwrap_or(0);
            s.planes.remove(i)
        });
        s.forget(key);
        s.planes.push((key.clone(), frame.clone(), gamut));
        drop(s);
        drop(old);
        Ok(Some((frame, gamut)))
    }

    pub(crate) fn land(&self, gen: u64, carry: Option<&photo_open::CarriedById>) {
        let mut s = self.lock();
        for (raw, claims) in s.claims.iter_mut().enumerate() {
            claims.land_sources(gen, |id| carry?.zoom_place(id, raw != 0));
        }
        let valid = |k: &Key| k.destination().is_some_and(|(g, _)| g == gen);
        let mut rgb = Vec::new();
        for i in (0..s.entries.len()).rev() {
            if !valid(&s.entries[i].key) { rgb.push(s.entries.remove(i).pixels); }
        }
        let planes: Vec<_> = s.planes.extract_if(.., |(k, ..)| !valid(k)).map(|(_, f, _)| f).collect();
        if s.flight.as_ref().is_some_and(|f| !valid(&f.key)) { self.stop(&mut s, "source changed"); }
        s.target = s.target.take().filter(&valid);
        s.attempted = s.attempted.take().filter(&valid);
        s.memory_refusal = s.memory_refusal.take().filter(&valid);
        s.refused.retain(|r| valid(&r.key));
        for slot in &mut s.emergency { if slot.as_ref().is_some_and(|r| !valid(&r.key)) { *slot = None; } }
        s.other = s.other.take().filter(|(k, _)| valid(k));
        // The next focus tick supplies protection in the new list's coordinates.
        s.protect = None;
        self.changed.notify_all();
        drop(s);
        Self::retire(rgb);
        if !planes.is_empty() {
            crate::let_go::later_counted(planes, |f| if f.is_sole_owner() {
                (f.y.capacity() + f.cb.capacity() + f.cr.capacity()) as u64
            } else { 0 });
        }
    }

}
pub(crate) fn rgb_bytes((w, h): (u32, u32)) -> u64 {
    u64::from(w).saturating_mul(u64::from(h)).saturating_mul(3)
}
fn local_read<T>(
    file: Option<(bool, bool, u64)>,
    read: impl FnOnce(u64) -> Result<T, Failure>,
) -> Result<T, Failure> {
    match file {
        Some((true, false, size)) => read(size),
        _ => Err("file unavailable or cloud-only".into()),
    }
}

#[cfg(test)]
#[path = "zoom_source_tests.rs"]
mod tests;
