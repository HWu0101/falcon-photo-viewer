//! Limit background main JPEG reads when several workers are taking seconds per photo.
//! The quick camera-picture path stays open. This is independent of HEIC/raster scheduling.
use super::{uses_camera, CameraViews, FastCache, Shot, Worker};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Weak,
};
use std::time::{Duration, Instant};

// In the reported workload the quick jobs took about 150 ms, then many took 2–14 s.
// Ignore isolated outliers. A lower recovery threshold and a fresh batch at each width
// keep late replies from counting as evidence about work started under a new limit.
const SLOW: Duration = Duration::from_millis(1200);
const FAST: Duration = Duration::from_millis(400);
const RECENT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct JpegPressure {
    running: usize,
    // An exception belongs to the photo being viewed, not every photo passed on the way.
    borrowed: Vec<(usize, Weak<AtomicBool>)>,
    seconds: f32,
    limit: Option<usize>,
    changed: Option<Instant>,
    last: Option<Instant>,
    slow: u8,
    fast: u8,
    steady: u8,
    growth: Option<Instant>,
    first_batch: bool,
}

impl JpegPressure {
    /// A larger stage can turn a whole bank of ready camera pictures into
    /// simultaneous main-file reads. Test that burst with the existing small
    /// allowance before issuing a full pool's worth of reads.
    pub(super) fn grew(&mut self, now: Instant) {
        if self.limit.is_none() && self.changed.is_none_or(|t| now.duration_since(t) >= RECENT) {
            self.growth = Some(now);
        }
    }

    fn start_batch(&mut self, now: Instant, cap: usize, replacements: impl FnOnce() -> bool) {
        let Some(at) = self.growth else { return };
        if self.limit.is_some() || now.duration_since(at) > Duration::from_secs(1) {
            self.growth = None;
        } else if replacements() {
            self.growth = None;
            self.first_batch = true;
            self.slow = 0;
            self.limit = Some(cap.clamp(2, 6));
            self.changed = Some(now);
        }
    }

    pub(super) fn retarget(&mut self, stage: [Option<usize>; 2], hover: Option<usize>) {
        self.borrowed.retain(|(idx, stop)| {
            let Some(stop) = stop.upgrade() else {
                return false;
            };
            if stage.contains(&Some(*idx)) || hover == Some(*idx) {
                return true;
            }
            stop.store(true, Ordering::Release);
            false
        });
    }

    fn observe(&mut self, start: Instant, end: Instant, width: usize, overlap: usize) {
        // Replies can arrive out of order. Even the previous batch kept the device
        // busy, but only work admitted under this limit can steer it.
        let previous = self.last;
        self.last = Some(previous.map_or(end, |at| at.max(end)));
        if self.changed.is_some_and(|at| start < at) {
            return;
        }
        let elapsed = end.saturating_duration_since(start);
        let idle = overlap == 1
            && elapsed < FAST
            && previous.is_some_and(|at| start.saturating_duration_since(at) > RECENT);
        if previous.is_some_and(|at| end.saturating_duration_since(at) > RECENT) {
            self.slow = 0;
            self.fast = 0;
            self.steady = 0;
        }
        let old = self.limit;
        if let Some(limit) = old {
            if overlap <= limit + 1 {
                self.seconds = 0.75 * self.seconds + 0.25 * elapsed.as_secs_f32();
            }
        }
        if std::mem::take(&mut self.first_batch) && elapsed < FAST {
            // A fast first completion is enough to release the initial probe.
            self.limit = None;
        } else if elapsed >= SLOW {
            self.fast = 0;
            self.steady = 0;
            if overlap < 3 {
                self.slow = 0;
                return;
            }
            self.slow = self.slow.saturating_add(1);
            if self.slow >= 3 {
                let target = crate::support::costly_prefetch_cap(width);
                self.limit = Some(old.map_or(target, |n| n.min(target)));
                if old.is_none() {
                    self.seconds = elapsed.as_secs_f32() * target as f32 / overlap as f32;
                }
            }
        } else {
            self.slow = 0;
            if let Some(n) = old {
                // Moderate reads are neutral for the fast streak. A steady but
                // slower device probes one extra slot after 24 healthy completions.
                self.fast += u8::from(elapsed < FAST);
                self.steady += 1;
                if idle || self.fast >= 8 || self.steady >= 24 {
                    let raised = if idle || self.fast >= 8 { n * 2 } else { n + 1 };
                    self.limit = (raised < width).then_some(raised);
                }
            }
        }
        if old != self.limit {
            self.changed = Some(end);
            self.steady = 0;
            self.fast = 0;
            self.slow = 0;
            let count = self.limit.unwrap_or(width);
            crate::log_event(&format!(
                "JPEG pressure: background preview limit {count} of {width}"
            ));
        }
    }
}

impl CameraViews {
    /// Keep the ordinary queue intact until reads fall behind. Don't spend a slow slot on camera probes
    /// or other formats. A missed probe that needs a main decode must still pass start_main.
    pub(crate) fn pace_jpegs(
        &self,
        ready: &mut Vec<usize>,
        shots: &[Shot],
        cache: &FastCache,
        explicit: impl Fn(usize) -> bool,
        lane: &crate::review_pin::Lane<'_>,
        inflight: &std::collections::HashSet<usize>,
        cap: usize,
    ) {
        let mut s = self.dispatch.lock().unwrap_or_else(|e| e.into_inner());
        if s.pressure.growth.is_some() {
            let raw = s.policy.raw;
            s.pressure.start_batch(Instant::now(), cap, || {
                ready
                    .iter()
                    .filter(|&&i| {
                        shots.get(i).is_some_and(|shot| uses_camera(shot, raw))
                            && cache.get(&i).is_some_and(|e| {
                                matches!(e.rendition, super::Rendition::First { .. })
                            })
                    })
                    .nth(7)
                    .is_some()
            });
        }
        let Some(limit) = s.pressure.limit else {
            return;
        };
        // If a held browse outruns the measured throughput, an upgrade for the very
        // next neighbour would finish after it has passed. Within the existing window,
        // aim just ahead of where the user will be at delivery. Only reorder background
        // JPEG upgrades. No effect on visible photos, first pictures or navigation.
        let velocity = self.velocity.get();
        let steps = (velocity.abs() * s.pressure.seconds).ceil() as usize;
        if steps > limit && s.policy.fit && s.policy.stage[1].is_none() {
            let offset = steps.saturating_add(2).min(24);
            let target = if velocity > 0.0 {
                lane.here().saturating_add(offset).min(lane.len() - 1)
            } else {
                lane.here().saturating_sub(offset)
            };
            let can_move = |i: usize| {
                !explicit(i)
                    && cache.contains_key(&i)
                    && shots
                        .get(i)
                        .is_some_and(|shot| uses_camera(shot, s.policy.raw))
            };
            let mut ahead: Vec<_> = ready.iter().copied().filter(|&i| can_move(i)).collect();
            ahead.sort_by_key(|&i| {
                let Some(at) = lane.place(i) else {
                    return (usize::MAX, false);
                };
                (
                    at.abs_diff(target),
                    if velocity > 0.0 {
                        at < target
                    } else {
                        at > target
                    },
                )
            });
            let mut order = ahead.into_iter();
            for i in ready.iter_mut().filter(|i| can_move(**i)) {
                *i = order.next().unwrap();
            }
        }
        // Include workers still pricing a known main read. Already running work
        // is part of this set, so never add the two counts.
        let claimed = inflight
            .iter()
            .filter(|&&i| {
                (s.main.contains(&i) || s.miss.contains(&i))
                    && shots
                        .get(i)
                        .is_some_and(|shot| uses_camera(shot, s.policy.raw))
            })
            .count();
        let mut left = limit.saturating_sub(s.pressure.running.max(claimed));
        ready.retain(|&i| {
            if !shots
                .get(i)
                .is_some_and(|shot| uses_camera(shot, s.policy.raw))
            {
                return true;
            }
            let main =
                s.miss.contains(&i) || s.deferred.contains(&i) || s.needs_main(i, cache.get(&i));
            if !main {
                return true;
            }
            if left == 0 {
                return explicit(i);
            }
            left -= 1;
            true
        });
    }
}

impl Worker {
    /// The queue can predate a limit change. Reserve under the dispatch lock before decoding.
    /// Previously displayed work still counts when the person moves on.
    pub(crate) fn start_main(
        &self,
        gen: u64,
        width: usize,
        explicit: bool,
        idx: usize,
        stop: &Arc<AtomicBool>,
    ) -> Option<MainRead<'_>> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let tracked = s.gen == gen;
        let displayed = s.policy.displayed(idx);
        let p = &mut s.pressure;
        if tracked {
            if !explicit && p.limit.is_some_and(|n| p.running >= n) {
                return None;
            }
            if displayed && explicit && p.limit.is_some() {
                p.borrowed.push((idx, Arc::downgrade(stop)));
            }
            p.running += 1;
        }
        Some(MainRead {
            worker: self,
            generation: tracked.then_some(gen),
            width,
            overlap: p.running,
            start: Instant::now(),
            success: false,
        })
    }
}

pub(crate) struct MainRead<'a> {
    worker: &'a Worker,
    generation: Option<u64>,
    width: usize,
    overlap: usize,
    start: Instant,
    success: bool,
}
impl MainRead<'_> {
    pub(crate) fn finish(mut self, success: bool) {
        self.success = success;
    }
}
impl Drop for MainRead<'_> {
    fn drop(&mut self) {
        let end = Instant::now();
        let mut s = self.worker.state.lock().unwrap_or_else(|e| e.into_inner());
        if Some(s.gen) != self.generation {
            return;
        }
        let p = &mut s.pressure;
        let overlap = self.overlap.max(p.running);
        p.running -= 1;
        if self.success {
            p.observe(self.start, end, self.width, overlap);
        } else {
            p.last = Some(p.last.map_or(end, |at| at.max(end)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared_thumb::Sources;

    /// Never cancel a still-displayed Compare half or hover, and free superseded work.
    #[test]
    fn jpeg_pressure_retires_only_passed_foreground_reads() {
        let camera = CameraViews::default();
        let worker = camera.worker(Sources::default());
        {
            let mut s = camera.dispatch.lock().unwrap();
            s.policy.stage = [Some(4), Some(7)];
            s.pressure.limit = Some(2);
        }
        let a = Arc::default();
        let b = Arc::default();
        let _first = worker.start_main(0, 18, true, 4, &a).unwrap();
        let _second = worker.start_main(0, 18, true, 7, &b).unwrap();
        let mut s = camera.dispatch.lock().unwrap();
        s.pressure.retarget([Some(5), Some(7)], Some(4));
        assert!(!a.load(Ordering::Acquire));
        s.pressure.retarget([Some(5), Some(7)], None);
        assert!(a.load(Ordering::Acquire));
        assert!(!b.load(Ordering::Acquire));
    }

    /// A burst after a genuine enlargement probes once. Removing the growth
    /// gate would also limit ordinary work. A quick device releases on its first read.
    #[test]
    fn jpeg_pressure_probes_only_the_initial_wave_after_growth() {
        let mut p = JpegPressure::default();
        let now = Instant::now();
        p.start_batch(now, 4, || true);
        assert_eq!(p.limit, None);
        p.grew(now);
        p.start_batch(now, 4, || false);
        assert_eq!(p.limit, None);
        p.start_batch(now, 4, || true);
        assert_eq!(p.limit, Some(4));
        p.observe(now, now + FAST / 2, 18, 4);
        assert_eq!(p.limit, None);
        p.grew(now + FAST);
        p.start_batch(now + FAST, 4, || true);
        assert_eq!(p.limit, None);
        let later = now + RECENT + SLOW;
        p.grew(later);
        p.start_batch(later, 4, || true);
        p.observe(later, later + SLOW, 18, 4);
        assert_eq!(p.limit, Some(4));
    }

    /// A drive recovering to 500 ms per read used to stay limited indefinitely.
    /// The first healthy read after a pause can also probe a wider batch.
    #[test]
    fn jpeg_pressure_recovers_at_moderate_speed_and_after_idle() {
        let mut p = JpegPressure {
            limit: Some(4),
            ..Default::default()
        };
        let mut at = Instant::now();
        let half = Duration::from_millis(500);
        for _ in 0..24 {
            p.observe(at, at + half, 18, 4);
            at += half;
        }
        assert_eq!(p.limit, Some(5));
        at += RECENT + half;
        p.observe(at, at + FAST / 2, 18, 1);
        assert_eq!(p.limit, Some(10));
        at += half;
        for _ in 0..8 {
            p.observe(at, at + FAST / 2, 18, 5);
            at += FAST / 2;
            p.observe(at, at + half, 18, 5);
            at += half;
        }
        assert_eq!(p.limit, None);
    }

    /// Work admitted before tightening does not steer the limit, but its completion
    /// still counts as activity. A solitary quick read can widen after a real pause.
    #[test]
    fn jpeg_pressure_does_not_mistake_backlog_for_idle() {
        let now = Instant::now();
        let mut p = JpegPressure {
            changed: Some(now),
            last: Some(now),
            limit: Some(4),
            ..Default::default()
        };
        let mut at = now + RECENT + FAST;
        p.observe(now - FAST, at, 18, 16);
        p.observe(at, at + FAST / 2, 18, 1);
        assert_eq!(p.limit, Some(4), "a late reply just arrived");
        for (duration, overlap) in [(FAST / 2, 3), (Duration::from_secs(1), 1)] {
            at += RECENT + SLOW;
            p.observe(at, at + duration, 18, overlap);
            assert_eq!(p.limit, Some(4));
        }
        at += RECENT + SLOW;
        p.observe(at, at + FAST / 2, 18, 1);
        assert_eq!(p.limit, Some(8));
    }

    /// With pressure disabled this never rations the three slow overlapping reads.
    /// Old completions cannot relax a new limit, and fast results restore the original width.
    #[test]
    fn jpeg_pressure_sustained_only_and_recovers() {
        let mut p = JpegPressure::default();
        let now = Instant::now();
        let slow = Duration::from_secs(2);
        for _ in 0..10 {
            p.observe(now, now + slow, 18, 1);
        }
        assert_eq!(p.limit, None);
        p.observe(now, now + slow, 18, 15);
        assert_eq!(p.limit, None);
        let mut at = now + slow + RECENT + slow;
        for _ in 0..2 {
            p.observe(at, at + slow, 18, 15);
        }
        assert_eq!(p.limit, None);
        p.observe(at, at + slow, 18, 15);
        assert_eq!(p.limit, Some(4));
        at += slow;
        for _ in 0..10 {
            p.observe(at - FAST, at - FAST / 2, 18, 15);
        }
        assert_eq!(p.limit, Some(4));
        for next in [Some(8), Some(16), None] {
            for _ in 0..8 {
                p.observe(at, at + FAST / 2, 18, 4);
                at += FAST / 2;
            }
            assert_eq!(p.limit, next);
        }
    }

    /// Removing the foreground exemption blocks an explicit shot. Failing to release or
    /// mixing generations either strands a worker or steals a slot in the new folder.
    #[test]
    fn jpeg_pressure_main_admission_tracks_real_jobs_and_folder_changes() {
        let camera = CameraViews::default();
        let worker = camera.worker(Sources::default());
        camera.dispatch.lock().unwrap().pressure.limit = Some(2);
        let a = worker.start_main(0, 18, false, 1, &Arc::default()).unwrap();
        let b = worker.start_main(0, 18, false, 1, &Arc::default()).unwrap();
        assert!(worker
            .start_main(0, 18, false, 1, &Arc::default())
            .is_none());
        worker
            .start_main(0, 18, true, 1, &Arc::default())
            .unwrap()
            .finish(true);
        drop(a);
        let c = worker.start_main(0, 18, false, 1, &Arc::default()).unwrap();
        camera.land(1, None);
        drop((b, c));
        let s = camera.dispatch.lock().unwrap();
        assert_eq!(s.pressure.running, 0);
        assert_eq!(s.pressure.limit, None);
    }
}
