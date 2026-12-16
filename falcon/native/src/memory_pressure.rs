//! Available-RAM pressure: keep requested photos, pause work done ahead of the user.
//! Normal Mac builds also release cached textures from their shared memory. [`shed_work`]
//! is shared with the background release (`background_memory`).

use crate::*;

// Windows keeps the texture caches. Give the returning decode/upload work room for roughly two
// full-resolution frames at the small tier's detail budget, plus working space, before refilling
// optional thumbnails. Nearby and pinned thumbnails already have their own allowance.
#[cfg(windows)]
pub(crate) const WINDOWS_WORK_AHEAD_RESERVE: u64 = 384 * 1024 * 1024;
#[cfg(windows)]
const THUMB_DISPLAY_BYTES_MAX: u64 = THUMB_DIM as u64 * THUMB_DIM as u64 * 4;
/// A tile can retain both its source pixels and a rotated or colour-managed copy. Allow for a
/// square tile and the entries that retain them, even if the current folder has smaller tiles.
#[cfg(windows)]
pub(crate) const REFILL_THUMB_BYTES: u64 = 2 * THUMB_DISPLAY_BYTES_MAX + 1024;

#[derive(Clone, Copy, Default)]
pub(crate) struct Pressure {
    pub(crate) active: bool,
    calm: u32,
    #[cfg(windows)]
    refill_cap: Option<usize>,
    #[cfg(windows)]
    calm_refill_cap: usize,
}

impl Pressure {
    /// Called only for a successful, once-per-second memory sample. A failed sample never
    /// releases the hold. Each platform supplies its recovery zone and shares the streak.
    #[cfg(any(windows, target_os = "macos", test))]
    pub(crate) fn sample(&mut self, zone: l2::PressureZone) -> bool {
        let before = self.active;
        match zone {
            l2::PressureZone::Low => { self.active = true; self.calm = 0; }
            l2::PressureZone::Dead => self.calm = 0,
            l2::PressureZone::Calm => {
                self.calm = self.calm.saturating_add(1);
                if self.calm >= l2::L2_CALM_SAMPLES { self.active = false; }
            }
        }
        self.active != before
    }

    /// Use the original low zone to start the hold. Windows can resume photo preparation once
    /// its own working room is back, or on the old calm readings. Thumbnail refill spends only
    /// observed free RAM beyond that reserve, using the smallest allowance in each calm streak.
    #[cfg(windows)]
    pub(crate) fn sample_windows(
        &mut self,
        zone: l2::PressureZone,
        free_now: u64,
        low_water: u64,
        resident_thumbnail_bytes: impl FnOnce() -> u64,
    ) -> bool {
        use l2::PressureZone::{Calm, Dead, Low};
        let reserve = low_water + WINDOWS_WORK_AHEAD_RESERVE;
        let zone = if zone == Dead && free_now >= reserve { Calm } else { zone };
        let first_calm = self.calm == 0;
        let changed = self.sample(zone);
        let previous_cap = self.refill_cap;
        if zone == Low {
            self.refill_cap = Some(THUMB_CACHE_MAX);
        }
        if let (Calm, Some(cap)) = (zone, self.refill_cap) {
            // Credit only part of what has actually landed. Issuing requests or waiting for
            // them to land cannot grant additional room for a later refill.
            let room = free_now.saturating_add(resident_thumbnail_bytes()).saturating_sub(reserve);
            let extra = (room / REFILL_THUMB_BYTES)
                .min((support::WHOLE_FOLDER_THUMBS_MAX - THUMB_CACHE_MAX) as u64) as usize;
            let candidate = THUMB_CACHE_MAX + extra;
            self.calm_refill_cap = if first_calm { candidate } else { self.calm_refill_cap.min(candidate) };
            if self.calm >= l2::L2_CALM_SAMPLES {
                let next = cap.max(self.calm_refill_cap);
                self.refill_cap = (next < support::WHOLE_FOLDER_THUMBS_MAX).then_some(next);
                self.calm = 0;
            }
        }
        if previous_cap != self.refill_cap && support::diagnostic_logging_enabled() {
            let allowance = |cap: Option<usize>| cap.map_or_else(|| "normal".to_owned(), |n| n.to_string());
            log_event(&format!("RAM pressure: Windows thumbnail refill allowance {} -> {}",
                allowance(previous_cap), allowance(self.refill_cap)));
        }
        changed
    }

    pub(crate) fn publish_gate(&self, otherwise: support::PublishGate) -> support::PublishGate {
        if self.active { support::PublishGate::Park } else { otherwise }
    }

    pub(crate) fn thumbnail_cap(&self, configured: usize) -> usize {
        if self.active {
            return configured.min(THUMB_CACHE_MAX);
        }
        #[cfg(windows)]
        if let Some(cap) = self.refill_cap {
            return configured.min(cap);
        }
        configured
    }
}

/// Credit the unpinned display pixels above the nearby allowance. Exclude source copies, which
/// may be shared with the Library, and leave room for the full nearby set even if it is sparse.
#[cfg(windows)]
pub(crate) fn resident_thumbnail_bytes(film: &Film) -> u64 {
    let pinned = film.pinned.borrow();
    let display_bytes: u64 = film.thumbs.borrow().iter()
        .filter(|(id, _)| !pinned.contains(id))
        .map(|(_, (image, _))| {
            let size = image.size();
            u64::from(size.width) * u64::from(size.height) * 4
        })
        .sum();
    display_bytes.saturating_sub(THUMB_CACHE_MAX as u64 * THUMB_DISPLAY_BYTES_MAX)
}

/// Run before the upload/dispatch steps on every held tick, not just on entry: work already
/// in flight can land after the initial shed. Never remove a running job's accounting marks.
/// Returns the previews removed: the tick hands it to `background_memory::release_after_trim`, so the
/// panels that are not refreshing let go of the stand-ins their rows still hold (round 2c review P1).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn shed(
    explicit: &support::ExplicitSet,
    fast: &FastTier,
    detail: &DetailTier,
    fast_gen: &Cell<u64>,
    drain: &RefCell<VecDeque<Decoded>>,
    parked_full: &RefCell<Option<Detail>>,
    sent: &RefCell<HashSet<usize>>,
    parked_done: &RefCell<Vec<support::UploadDone>>,
) -> usize {
    let mut cache = fast.cache.borrow_mut();
    let before = cache.len();
    cache.retain(|&id, _| explicit.holds(id));
    let shed_previews = before - cache.len();
    if shed_previews > 0 { fast_gen.set(fast_gen.get().wrapping_add(1)); }
    drop(cache);
    detail.cache.borrow_mut().retain(|&id, _| explicit.holds(id));
    detail.order.borrow_mut().retain(|&id| explicit.holds(id));
    shed_work(explicit, fast, detail, drain, parked_full, sent, parked_done, true);
    shed_previews
}

/// The queued, parked and drained half of [`shed`]: speculative work that has not reached a cache.
/// The background release (`background_memory`) runs this every held tick and shrinks the caches
/// gradually itself. Same rule as above: a running job keeps its accounting marks. Callers
/// releasing for system pressure or another application also return the renderer's shared spare graphics.
pub(crate) fn shed_work(
    explicit: &support::ExplicitSet,
    fast: &FastTier,
    detail: &DetailTier,
    drain: &RefCell<VecDeque<Decoded>>,
    parked_full: &RefCell<Option<Detail>>,
    sent: &RefCell<HashSet<usize>>,
    parked_done: &RefCell<Vec<support::UploadDone>>,
    release_shared_graphics: bool,
) {
    drain.borrow_mut().retain(|frame| frame.ticket.destination(frame.gen,frame.id)
        .is_some_and(|(_,place)| explicit.holds(place)));
    let mut parked = parked_full.borrow_mut();
    if let Some(frame) = parked.as_ref() {
        let dest = frame.ticket.destination(frame.gen,frame.id);
        if !dest.is_some_and(|(_,place)| explicit.holds(place)) {
            if let Some((_,place)) = dest { sent.borrow_mut().remove(&place); }
            parked.take();
        }
    }
    let mut pump = fast.pump.0.lock().unwrap_or_else(|e| e.into_inner());
    parked_done.borrow_mut().retain(|done| {
        if done.owner(pump.list.0).is_some_and(|(_,place)| !explicit.holds(place)) {
            crate::render_upload::release_upload(done,pump.list.0,&fast.uploading,&detail.uploading);
            false
        } else { true }
    });
    pump.queue.retain(|&id| explicit.holds(id));
    if let Some(times) = pump.times.as_mut() { times.retain(|id| explicit.holds(id)); }
    pump.costly_q.retain(|&id| explicit.holds(id));
    drop(pump);
    if release_shared_graphics { i_slint_renderer_femtovg::release_kept_graphics(); }
}

#[cfg(test)]
#[path = "memory_pressure_kept_graphics_tests.rs"]
mod kept_graphics_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_pauses_speculation_immediately_and_requires_sustained_recovery() {
        use l2::PressureZone::*;
        let mut p = Pressure::default();
        assert!(p.sample(Low));
        assert_eq!(p.publish_gate(support::PublishGate::Full), support::PublishGate::Park);
        assert!(!support::full_res_publish_held(p.publish_gate(support::PublishGate::Full), true, None),
            "current and awaited detail remain admissible");
        assert!(support::full_res_publish_held(p.publish_gate(support::PublishGate::Full), false, None),
            "speculative detail must not refill the cache");
        for _ in 0..3 { assert!(!p.sample(Calm)); }
        assert!(!p.sample(Dead)); // break the calm streak
        for _ in 0..3 { assert!(!p.sample(Calm)); }
        assert!(p.active);
        assert!(p.sample(Calm));
        assert!(!p.active);
        assert_eq!(p.publish_gate(support::PublishGate::Full), support::PublishGate::Full);
    }

    /// Removing the production shed call/body leaves speculative textures/queued work live.
    #[test]
    fn pressure_shed_keeps_requested_photos_and_releases_speculative_caches_and_jobs() {
        let fast = FastTier::new();
        let detail = DetailTier::new();
        let image = slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1));
        for id in 0..8 {
            fast.cache.borrow_mut().insert(id, tick::FastEntry { rendition: Default::default(), img: image.clone(), w: 1, h: 1,
                blur: Arc::from([0u8; 4]), bw: 1, bh: 1, dim: 1, turns: 0 });
            detail.cache.borrow_mut().insert(id, (image.clone(), 1, 1));
            detail.order.borrow_mut().push_back(id);
            let mut pump = fast.pump.0.lock().unwrap();
            pump.queue.push_back(id);
            pump.costly_q.insert(id);
        }
        fast.pump.0.lock().unwrap().inflight.insert(7);
        fast.pump.0.lock().unwrap().costly_inflight.insert(7);
        // Current=1, compare=2/3, hovered=4, awaited=5. All protect the existing explicit set.
        let explicit = support::ExplicitSet::new(1, true, 2, 3, 8, Some(4), 5);
        let generation = Cell::new(10);
        shed(&explicit, &fast, &detail, &generation, &RefCell::new(VecDeque::new()),
            &RefCell::new(None), &RefCell::new(HashSet::new()), &RefCell::new(Vec::new()));
        for id in 0..8 {
            assert_eq!(fast.cache.borrow().contains_key(&id), explicit.holds(id));
            assert_eq!(detail.cache.borrow().contains_key(&id), explicit.holds(id));
            assert_eq!(detail.order.borrow().places().contains(&id), explicit.holds(id));
            let pump = fast.pump.0.lock().unwrap();
            assert_eq!(pump.queue.contains(&id), explicit.holds(id));
            assert_eq!(pump.costly_q.contains(&id), explicit.holds(id));
        }
        assert_eq!(generation.get(), 11, "thumbnail bindings must release evicted texture references");
        assert!(fast.pump.0.lock().unwrap().inflight.contains(&7), "running job still owns its marker");
        assert!(fast.pump.0.lock().unwrap().costly_inflight.contains(&7));
    }
}
