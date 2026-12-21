//! Selection of the browsing rendition and temporary first picture. Pixels travel through the ordinary fast
//! worker, uploader and byte-budgeted caches. This state carries only dispatch decisions.
use crate::{
    support,
    tick::{FastCache, FastEntry},
    MainWindow, Shot, SrcKind,
};
use slint::{ComponentHandle, Image};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Rendition {
    #[default]
    Main,
    Camera {
        source: (u32, u32),
    },
    First {
        source: (u32, u32),
    },
    // A first picture without the JPEG camera's permission to become final.
    Rough {
        source: (u32, u32),
    },
    Faster,
    Sharper,
}

impl Rendition {
    pub(crate) fn source(self) -> Option<(u32, u32)> {
        match self {
            Self::Camera { source } | Self::First { source } | Self::Rough { source } => Some(source),
            _ => None,
        }
    }

    pub(crate) fn temporary(self) -> bool {
        self.rough() || matches!(self, Self::First { .. })
    }

    pub(crate) fn rough(self) -> bool {
        matches!(self, Self::Rough { .. })
    }
}

/// Only a finished JPEG can have a camera rendition that counts as final.
/// Temporary-only offers are independent of this permission.
pub(crate) fn uses_camera(s: &Shot, raw: bool) -> bool {
    eligible(s) && !(raw && s.has_raw)
}

pub(crate) fn eligible(s: &Shot) -> bool {
    s.has_jpg && s.sniffed.unwrap_or(s.kind) == SrcKind::Jpeg
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Policy {
    stage: [Option<usize>; 2],
    stage_px: [f64; 2],
    hover: Option<usize>,
    window: [f32; 2],
    scale: f32,
    request: u32,
    sharper: bool,
    ultra: bool,
    rested: bool,
    fit: bool,
    raw: bool,
    pub(crate) allowance: u64,
}

impl Policy {
    fn displayed(self, idx: usize) -> bool {
        self.stage.contains(&Some(idx))
    }

    fn sharp_at_rest(self, idx: usize) -> bool {
        self.allowance > 0 && self.ultra && self.fit && self.rested && self.displayed(idx)
    }

    fn stage_fitted(self, source: (u32, u32), turns: u8) -> u32 {
        let (w, h) = if turns & 1 == 1 {
            (source.1, source.0)
        } else {
            source
        };
        let long = f64::from(w.max(h));
        (self.stage_px[0] * long / f64::from(w))
            .min(self.stage_px[1] * long / f64::from(h))
            .ceil() as u32
    }

    fn sampling_matches(self, i: usize, rendition: Rendition) -> bool {
        !((self.sharp_at_rest(i) && rendition != Rendition::Sharper)
            || (self.ultra && rendition == Rendition::Main)
            || (!self.ultra
                && ((self.sharper && rendition == Rendition::Faster)
                    || (!self.sharper && rendition == Rendition::Sharper))))
    }

    pub(crate) fn ready(mut self, idx: usize, rendition: Rendition, size: (u32,u32), turns: u8, dim: u32, request: u32) -> bool {
        // A landing can keep a stand-in on either displayed photo, even while zoomed.
        // Coverage still decides when the stage is ready and whether to request an upgrade.
        if rendition.temporary() && self.displayed(idx) {
            return true;
        }
        self.request = request;
        if rendition.source().is_some() {
            self.covers_picture(idx, rendition, size, turns, false)
        } else {
            self.sampling_matches(idx, rendition) && crate::l2::dim_satisfies(dim, self.request)
        }
    }

    fn covers(self, idx: usize, e: &FastEntry, hover: bool) -> bool {
        self.covers_picture(idx, e.rendition, (e.w, e.h), e.turns, hover)
    }

    fn covers_picture(self, idx: usize, rendition: Rendition, size: (u32,u32), turns: u8, hover: bool) -> bool {
        if rendition.rough() { return false; }
        let Some((w, h)) = rendition.source() else {
            return false;
        };
        let resting = self.sharp_at_rest(idx) && !hover;
        if self.displayed(idx) && !self.fit && !hover {
            return false;
        }
        let stored = size.0.max(size.1);
        let long = w.max(h);
        let fitted = if hover {
            let (pw, ph) = support::hover_card(
                self.window[0],
                self.window[1],
                size.0 as f32 / size.1.max(1) as f32,
                self.scale,
            )
            .photo;
            (pw.max(ph) * self.scale).round() as u32
        } else {
            self.stage_fitted((w, h), turns)
        };
        falcon_decode::roll_thumb::camera_final(
            stored,
            fitted,
            long,
            self.request,
            self.sharper || resting,
            self.ultra && !resting,
        )
    }
}

mod pressure;
use pressure::JpegPressure;

#[derive(Default)]
pub(crate) struct Dispatch {
    pressure: JpegPressure,
    gen: u64,
    policy: Policy,
    main: HashSet<usize>,
    // Ultrafast can legitimately request a JPEG camera probe over a
    // resident proper picture. Such a probe must never request a rough one.
    resident: HashSet<usize>,
    miss: HashSet<usize>,
    hover_probe: Option<usize>,
    // A busy scratch budget declines this attempt only. An eviction permits another probe.
    deferred: HashSet<usize>,
    // Pixels have one cache slot. Keep the verified dimensions after a main frame replaces
    // the camera picture so a smaller fit or a switch to Ultrafast can select it again.
    stored: HashMap<usize, ((u32, u32), u32, u8)>,
}

#[derive(Clone)]
pub(crate) struct Worker {
    state: Arc<Mutex<Dispatch>>,
    pub(crate) sources: crate::shared_thumb::Sources,
}

/// A landing can precede this tick's camera setup. Use its measured stage until the
/// new list has a live policy, then use the current window size, sampling and zoom.
#[derive(Clone)]
pub(crate) struct LandingPolicy {
    dispatch: Arc<Mutex<Dispatch>>,
    initial: Policy,
}

impl LandingPolicy {
    pub(crate) fn current(&self, generation: u64) -> Policy {
        let state = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
        if state.gen == generation { state.policy } else { self.initial }
    }
}

impl Dispatch {
    // An evicted first picture still needs the larger copy. Keep this decision
    // identical for pressure admission and dispatch to the JPEG worker.
    fn needs_main(&self, i: usize, entry: Option<&FastEntry>) -> bool {
        match entry {
            Some(e) => e.rendition.source().is_some() || !self.wants_stored(i, e.turns),
            None => self.stored.get(&i).is_some_and(|&(_, _, turns)| !self.wants_stored(i, turns)),
        }
    }

    fn wants_stored(&self, i: usize, turns: u8) -> bool {
        let p = self.policy;
        if p.allowance == 0 || p.displayed(i) && !p.fit || self.deferred.contains(&i) {
            return false;
        }
        if let Some(&(source, side, _)) = self.stored.get(&i) {
            return !p.camera_kind(i, source, side, turns).temporary();
        }
        p.ultra && !self.miss.contains(&i)
    }
}

impl Worker {
    /// Only a cold request may publish an intermediate frame. The verified
    /// JPEG and all existing cache entries take precedence over another offer.
    pub(crate) fn first_cap(&self, gen: u64, idx: usize, shot: &Shot) -> Option<u32> {
        let cap=self.sources.detail_cap();
        if cap == 0 || !shot.has_jpg { return None; }
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.gen != gen || state.main.contains(&idx) || state.resident.contains(&idx) || state.stored.contains_key(&idx)
            || state.policy.raw && shot.has_raw {
            return None;
        }
        Some(cap)
    }

    pub(crate) fn ask(
        &self,
        gen: u64,
        idx: usize,
        shot: &Shot,
        hover: bool,
    ) -> Option<(Policy, bool, bool)> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let p = s.policy;
        if !eligible(shot) || p.allowance == 0 || gen != s.gen || p.raw && shot.has_raw && !hover {
            return None;
        }
        let main = s.main.contains(&idx);
        let probe = !main && !s.miss.contains(&idx) && (!p.displayed(idx) || p.fit);
        Some((p, probe, main && p.sharp_at_rest(idx)))
    }

    pub(crate) fn sampling_state(&self, idx: usize) -> (bool, bool) {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (s.policy.ultra, s.main.contains(&idx) && s.policy.sharp_at_rest(idx))
    }

    pub(crate) fn displayed(&self, gen: u64, idx: usize) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.gen == gen && s.policy.displayed(idx)
    }

    pub(crate) fn found(&self, gen: u64, idx: usize, source: (u32, u32), side: u32, turns: u8) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.gen == gen {
            s.deferred.remove(&idx);
            s.stored.insert(idx, (source, side, turns));
        }
    }

    pub(crate) fn only_probing_hover(&self, gen: u64, idx: usize) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.gen == gen && s.hover_probe == Some(idx) && !s.policy.displayed(idx)
    }

    pub(crate) fn miss(&self, gen: u64, idx: usize, busy: bool) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.gen == gen {
            if busy {
                s.deferred.insert(idx);
            } else {
                s.stored.remove(&idx);
                s.deferred.remove(&idx);
                s.miss.insert(idx);
            }
        }
    }
}

impl Policy {
    pub(crate) fn camera_kind(
        self,
        idx: usize,
        source: (u32, u32),
        stored: u32,
        turns: u8,
    ) -> Rendition {
        let long = source.0.max(source.1);
        let fitted = self.stage_fitted(source, turns);
        let resting = self.sharp_at_rest(idx);
        if falcon_decode::roll_thumb::camera_final(
            stored,
            fitted,
            long,
            self.request,
            self.sharper || resting,
            self.ultra && !resting,
        ) {
            Rendition::Camera { source }
        } else {
            Rendition::First { source }
        }
    }

    pub(crate) fn sampling(self, rest_sharp: bool, baseline: bool) -> (bool, Rendition) {
        if !self.ultra {
            (baseline, Rendition::Main)
        } else if rest_sharp {
            (true, Rendition::Sharper)
        } else {
            (false, Rendition::Faster)
        }
    }
}

#[derive(Default)]
pub(crate) struct CameraViews {
    policy: Cell<Policy>,
    pub(crate) velocity: Cell<f32>,
    dispatch: Arc<Mutex<Dispatch>>,
}

impl CameraViews {
    pub(crate) fn pending_policy(&self, initial: Policy) -> LandingPolicy {
        LandingPolicy { dispatch: self.dispatch.clone(), initial }
    }
    pub(crate) fn worker(&self, sources: crate::shared_thumb::Sources) -> Worker {
        Worker {
            state: self.dispatch.clone(),
            sources,
        }
    }

    /// Preview policy for the places the landing will display. Its hover/dispatch
    /// requests will be reset, while its decode tier and physical display stay live.
    pub(crate) fn landing_policy(&self, app: &MainWindow, stage: [Option<usize>; 2], request: u32, fit: bool) -> Policy {
        let (w,h) = if stage[1].is_some() { (app.get_cmp_hw(), app.get_cmp_hh()) } else { (app.get_stage_w(), app.get_stage_h()) };
        let sf = app.window().scale_factor();
        Policy { stage, stage_px: [f64::from(w * sf), f64::from(h * sf)], request, fit, hover: None,
            ultra: app.get_ultrafast(), ..self.policy.get() }
    }

    pub(crate) fn configure(
        &self,
        app: &MainWindow,
        stage: [Option<usize>; 2],
        gen: u64,
        request: u32,
        sharper: bool,
        rested: bool,
        bytes: u64,
    ) {
        let sf = app.window().scale_factor();
        let win = app.window().size().to_logical(sf);
        let (w, h) = if app.get_compare() {
            (app.get_cmp_hw(), app.get_cmp_hh())
        } else {
            (app.get_stage_w(), app.get_stage_h())
        };
        let mut policy = Policy {
            stage,
            stage_px: [f64::from(w * sf), f64::from(h * sf)],
            window: [win.width, win.height],
            scale: sf,
            request,
            sharper,
            ultra: app.get_ultrafast(),
            rested,
            fit: app.get_zoom() <= 1.0,
            raw: app.get_raw_mode(),
            hover: self.policy.get().hover,
            // The stage and hover, or both Compare halves, can be protected together.
            allowance: (bytes / 2).min(crate::thumb_budget::shared_ref().cap() * 2),
        };
        if app.get_library_mounted() {
            policy.allowance = 0;
        }
        self.policy.set(policy);
        let mut s = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
        if s.gen != gen {
            s.gen = gen;
            s.pressure = Default::default();
            s.main.clear();
            s.resident.clear();
            s.miss.clear();
            s.hover_probe = None;
            s.stored.clear();
            s.deferred.clear();
        }
        if policy.fit && s.policy.fit && s.stored.len() >= 8
            && (policy.stage_px[0] > s.policy.stage_px[0] || policy.stage_px[1] > s.policy.stage_px[1])
        {
            s.pressure.grew(std::time::Instant::now());
        }
        s.pressure.retarget(policy.stage, policy.hover);
        s.policy = policy;
    }

    pub(crate) fn land(&self, gen: u64, selected: Option<&LandingPolicy>) {
        let policy = selected.map_or_else(Policy::default, |p| p.initial);
        self.policy.set(policy);
        *self.dispatch.lock().unwrap_or_else(|e| e.into_inner()) = Dispatch { gen, policy, ..Default::default() };
    }

    pub(crate) fn schedule_queue(
        &self,
        indices: &std::collections::VecDeque<usize>,
        inflight: &HashSet<usize>,
        cache: &FastCache,
    ) {
        let mut s = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
        s.main.retain(|i| inflight.contains(i));
        s.resident.retain(|i| inflight.contains(i));
        for &i in indices {
            let entry = cache.get(&i);
            if entry.is_some() { s.resident.insert(i); }
            if s.needs_main(i, entry) { s.main.insert(i); }
        }
    }

    pub(crate) fn schedule(&self, idx: usize, main: bool) {
        let mut s = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
        if main {
            s.main.insert(idx);
        } else {
            s.main.remove(&idx);
            s.resident.remove(&idx);
        }
    }

    pub(crate) fn can_probe_hover(&self, gen: u64, idx: usize) -> bool {
        let s = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
        s.gen != gen || !s.miss.contains(&idx)
    }

    pub(crate) fn set_hover_probe(&self, idx: Option<usize>) {
        self.dispatch
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .hover_probe = idx;
    }

    pub(crate) fn hover_request(&self, shown: Option<usize>, app: &MainWindow) {
        let mut p = self.policy.get();
        p.scale = app.window().scale_factor();
        let win = app.window().size().to_logical(p.scale);
        p.window = [win.width, win.height];
        p.hover = shown;
        self.policy.set(p);
    }

    /// Count a neighbour at browsing quality, never at the hover card's smaller size.
    /// A temporary picture can become sufficient after shrinking, so recheck its fit.
    pub(crate) fn browse_ready(&self, idx: usize, entry: &FastEntry, turns: u8, camera: bool) -> bool {
        if entry.turns != turns { return false; }
        let policy = self.policy.get();
        if entry.rendition.source().is_some() {
            camera && policy.covers(idx, entry, false)
        } else {
            (!camera || policy.sampling_matches(idx, entry.rendition))
                && crate::l2::dim_satisfies(entry.dim, policy.request)
        }
    }

    pub(crate) fn stage(&self, idx: usize, cache: &FastCache) -> Option<(Image, bool)> {
        let e = cache.get(&idx)?;
        e.rendition.source()?;
        Some((e.img.clone(), self.policy.get().covers(idx, e, false)))
    }

    pub(crate) fn hover(&self, idx: usize, cache: &FastCache) -> Option<(Image, bool)> {
        let e = cache.get(&idx)?;
        e.rendition.source()?;
        Some((e.img.clone(), self.policy.get().covers(idx, e, true)))
    }

    pub(crate) fn class(
        &self,
        i: usize,
        e: Option<&FastEntry>,
        want: u32,
        turns: u8,
    ) -> Option<bool> {
        let p = self.policy.get();
        let Some(e) = e.filter(|e| e.turns == turns) else {
            return Some(false);
        };
        if e.rendition.source().is_some() {
            let hover_only = p.hover == Some(i) && !p.displayed(i);
            return (!p.covers(i, e, hover_only)).then_some(true);
        }
        if self
            .dispatch
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .wants_stored(i, turns)
        {
            return Some(true);
        }
        if !p.sampling_matches(i, e.rendition)
        {
            return Some(true);
        }
        crate::render_prefetch::fast_want_class(Some(e), want, turns)
    }

    #[cfg(test)]
    pub(crate) fn configure_for_test(
        &self,
        stage: [Option<usize>; 2],
        box_px: [u32; 2],
        request: u32,
        sharper: bool,
        ultrafast: bool,
        rested: bool,
    ) {
        self.policy.set(Policy {
            stage,
            stage_px: box_px.map(f64::from),
            window: box_px.map(|n| n as f32),
            scale: 1.0,
            request,
            sharper,
            ultra: ultrafast,
            rested,
            fit: true,
            allowance: 64 << 20,
            ..Policy::default()
        });
    }
}

/// Generated MPF fixture shared by the camera worker and folder landing tests.
#[cfg(test)]
pub(crate) fn jpeg_with_preview(primary: &[u8], preview: &[u8]) -> Vec<u8> {
    const TABLE: usize = 40;
    const MP_ENTRY: usize = 16;
    let mut tiff = b"II\x2a\0\x08\0\0\0".to_vec();
    tiff.extend_from_slice(&2u16.to_le_bytes());
    for (tag, kind, count, value) in [(0xb001u16, 4u16, 1u32, 2u32), (0xb002, 7, 32, TABLE as u32)]
    {
        tiff.extend_from_slice(&tag.to_le_bytes());
        tiff.extend_from_slice(&kind.to_le_bytes());
        tiff.extend_from_slice(&count.to_le_bytes());
        tiff.extend_from_slice(&value.to_le_bytes());
    }
    tiff.resize(TABLE + 2 * MP_ENTRY, 0);
    let second = TABLE + MP_ENTRY;
    let app2_bytes = 8 + tiff.len(); // marker, segment length, MPF signature and TIFF table
    let tiff_file_offset = 10;
    tiff[second + 4..second + 8].copy_from_slice(&(preview.len() as u32).to_le_bytes());
    tiff[second + 8..second + 12]
        .copy_from_slice(&((primary.len() + app2_bytes - tiff_file_offset) as u32).to_le_bytes());
    let mut jpeg = primary[..2].to_vec();
    jpeg.extend_from_slice(&[0xff, 0xe2]);
    jpeg.extend_from_slice(&((app2_bytes - 2) as u16).to_be_bytes());
    jpeg.extend_from_slice(b"MPF\0");
    jpeg.extend(tiff);
    jpeg.extend_from_slice(&primary[2..]);
    jpeg.extend_from_slice(preview);
    jpeg
}
