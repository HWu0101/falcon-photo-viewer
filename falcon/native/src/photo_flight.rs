//! A decode or upload owns its place until its ticket is replaced or its list lands.
//! Browsing and sharp work follow the selected photo. A zoom source follows its own photo,
//! including either half of Compare. Each tier supplies its landing verdict.
use crate::{camera_view, identity::ShotId, l2, support};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone, Debug)]
pub(crate) struct DecodeSettings {
    pub dim: Arc<AtomicU32>,
    pub sharp: bool,
    pub output: Arc<AtomicU32>,
    pub raw: Arc<AtomicBool>,
    pub epoch: Arc<AtomicU64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rendition {
    dim: u32,
    cm: u64,
    raw: bool,
    epoch: u64,
}

impl DecodeSettings {
    fn read(&self, has_raw: bool) -> Rendition {
        Rendition {
            dim: self.dim.load(Ordering::Relaxed),
            cm: support::cm_bake_key(self.output.load(Ordering::Relaxed) as i32),
            raw: has_raw && self.raw.load(Ordering::Relaxed),
            epoch: if self.sharp {
                self.epoch.load(Ordering::Acquire)
            } else {
                0
            },
        }
    }
}

#[derive(Clone)]
struct Subscription {
    gen: u64,
    place: usize,
    photo: Option<ShotId>,
    adopted: bool,
    has_raw: bool,
    wanted: Option<(Arc<DecodeSettings>, Rendition)>,
    camera: Option<camera_view::LandingPolicy>,
}

impl Subscription {
    fn compatible(&self, camera: bool, has_raw: bool) -> bool {
        self.wanted.as_ref().is_none_or(|(settings, before)| {
            let now = settings.read(self.has_raw);
            now.cm == before.cm
                && (!has_raw || now.raw == before.raw)
                && now.epoch == before.epoch
                && (camera
                    || if settings.sharp {
                        before.dim == now.dim
                    } else {
                        l2::dim_satisfies(before.dim, now.dim)
                    })
        })
    }
}

/// Clones refer to one claim. The empty ticket belongs to a frame synthesized outside
/// the decode queue, before a RAM upload reserves its slot.
#[derive(Clone, Default)]
pub(crate) struct Ticket(Option<Arc<Mutex<Option<Subscription>>>>);

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Ticket")
            .field(&self.0.as_ref().map(Arc::as_ptr))
            .finish()
    }
}

impl Ticket {
    pub(crate) fn current(&self) -> Option<(u64, usize)> {
        let receipt = self.0.as_ref()?;
        receipt.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| (s.gen, s.place))
    }

    pub(crate) fn same_receipt(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub fn held_elsewhere(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|receipt| Arc::strong_count(receipt) > 1)
    }

    pub fn destination(&self, gen: u64, place: usize) -> Option<(u64, usize)> {
        if self.0.is_none() { return Some((gen, place)); }
        self.current()
    }

    pub fn worker_view(
        &self,
        list: &Mutex<crate::identity::LiveList>,
        current: &std::sync::atomic::AtomicUsize,
        gen: u64,
        place: usize,
    ) -> Option<(u64, usize, usize)> {
        let _list = list.lock().unwrap_or_else(|e| e.into_inner());
        let (gen, at) = self.destination(gen, place)?;
        Some((gen, at, current.load(Ordering::Relaxed)))
    }

    pub fn publish(
        &self,
        old_gen: u64,
        old_place: usize,
        generation: u64,
        selected: usize,
    ) -> Option<usize> {
        self.place_in(
            old_gen,
            old_place,
            generation,
            selected,
            crate::identity::live_position,
        )
    }

    pub fn place_in(
        &self,
        old_gen: u64,
        old_place: usize,
        generation: u64,
        selected: usize,
        position_of: impl FnOnce(ShotId) -> Option<usize>,
    ) -> Option<usize> {
        let Some(inner) = &self.0 else {
            return (old_gen == generation).then_some(old_place);
        };
        let guard = inner.lock().unwrap_or_else(|e| e.into_inner());
        let sub = guard.as_ref()?;
        (sub.gen == generation
            && (!sub.adopted
                || (sub.place == selected
                    && sub
                        .photo
                        .is_some_and(|id| position_of(id) == Some(sub.place))
                    && sub.compatible(sub.camera.is_some(), sub.has_raw))))
        .then_some(sub.place)
    }

    pub fn preview_serves(
        &self,
        rendition: camera_view::Rendition,
        size: (u32, u32),
        turns: u8,
        dim: u32,
    ) -> bool {
        let Some(inner) = &self.0 else { return true };
        let guard = inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().is_some_and(|s| {
            !s.adopted
                || crate::photo_open::preview_fits(
                    s.camera.as_ref().map(|policy| policy.current(s.gen)),
                    s.place,
                    rendition,
                    size,
                    turns,
                    dim,
                    s.wanted
                        .as_ref()
                        .map_or(dim, |(cfg, _)| cfg.dim.load(Ordering::Relaxed)),
                )
        })
    }
}

#[derive(Default)]
pub(crate) struct Claims {
    entries: HashMap<usize, Weak<Mutex<Option<Subscription>>>>,
    pub settings: Option<Arc<DecodeSettings>>,
}

impl std::fmt::Debug for Claims {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Claims")
            .field("places", &self.entries.len())
            .finish()
    }
}

impl Claims {
    pub fn ticket_at(&self, place: usize) -> Option<Ticket> {
        Some(Ticket(Some(self.entries.get(&place)?.upgrade()?)))
    }

    pub fn issue(
        &mut self,
        gen: u64,
        place: usize,
        photo: Option<ShotId>,
        has_raw: bool,
    ) -> Ticket {
        let wanted = self.settings.as_ref().map(|s| (s.clone(), s.read(has_raw)));
        self.insert(Subscription {
            gen,
            place,
            photo,
            has_raw,
            wanted,
            camera: None,
            adopted: false,
        })
    }

    pub fn upload(
        &mut self,
        source: &Ticket,
        gen: u64,
        place: usize,
        has_raw: bool,
    ) -> Option<Ticket> {
        if let Some(receipt) = &source.0 {
            let sub = receipt.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
            Some(self.insert(sub))
        } else {
            Some(self.issue(gen, place, crate::identity::live_id(place), has_raw))
        }
    }

    fn insert(&mut self, sub: Subscription) -> Ticket {
        let place = sub.place;
        let receipt = Arc::new(Mutex::new(Some(sub)));
        self.entries.retain(|_, w| w.strong_count() != 0);
        if let Some(old) = self
            .entries
            .insert(place, Arc::downgrade(&receipt))
            .and_then(|w| w.upgrade())
        {
            *old.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        Ticket(Some(receipt))
    }

    pub fn land(
        &mut self,
        gen: u64,
        previous: usize,
        selected: Option<(ShotId, bool)>,
        place: usize,
        permit: bool,
        camera: Option<camera_view::LandingPolicy>,
    ) -> bool {
        self.rebind(gen, |old, sub| {
            let (photo, has_raw) = selected?;
            (permit && old == previous && sub.photo == Some(photo)
                && sub.compatible(camera.is_some(), has_raw))
                .then(|| (place, has_raw, camera.clone()))
        })
    }

    /// A zoom master has no selected-place restriction. The landing checks the
    /// version of the file(s) used by its representation for each active photo.
    pub fn land_sources(&mut self, gen: u64, mut destination: impl FnMut(ShotId) -> Option<usize>) {
        self.rebind(gen, |_, sub| Some((destination(sub.photo?)?, sub.has_raw, None)));
    }

    fn rebind(&mut self, gen: u64, mut destination: impl FnMut(usize, &Subscription)
        -> Option<(usize, bool, Option<camera_view::LandingPolicy>)>) -> bool {
        let old = std::mem::take(&mut self.entries);
        for (previous, weak) in old {
            let Some(receipt) = weak.upgrade() else { continue };
            let mut guard = receipt.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sub) = guard.as_mut() else { continue };
            let next = (sub.gen == gen.wrapping_sub(1)).then(|| destination(previous, sub)).flatten();
            if let Some((place, has_raw, camera)) = next {
                sub.gen = gen;
                sub.place = place;
                sub.adopted = true;
                sub.has_raw = has_raw;
                sub.camera = camera;
                self.entries.insert(place, weak);
            } else {
                *guard = None;
            }
        }
        !self.entries.is_empty()
    }
}

/// The sharp worker may also supply a browsing preview with a different size contract.
#[derive(Debug)]
pub(crate) struct SharpRequest {
    pub deferred: Arc<crate::work_room::SharpSlot>,
    pub place: usize,
    pub local_only: bool,
    pub ticket: Ticket,
    pub preview: Option<Ticket>,
}
