//! Browsing pictures, their GPU uploads, the fast decode queue and its per-folder failure marks.
use crate::*;

/// The fast-decode tier's owned state (see the module doc for the membership boundary). Wrapped in an
/// `Rc<FastTier>` on the UI thread; the two worker-shared stores (`failed`, `pump`) are individually
/// `Arc`-cloned into each decode-pool worker at spawn, exactly as the loose handles were.
pub(crate) struct FastTier {
    pub(crate) uploads: RefCell<crate::photo_flight::Claims>,
    pub(crate) camera: crate::camera_view::CameraViews,
    pub(crate) cache: RefCell<tick::FastCache>,
    /// Positions omitted by the per-format window this tick. A count alone loses gaps.
    pub(crate) meter_skipped: RefCell<HashSet<usize>>,
    /// Decoded pictures waiting for the uploader. Jumps and hovers share this with prefetch.
    pub(crate) drain_buf: RefCell<VecDeque<Decoded>>,
    /// v1.0.0-rc (queue item 31, §3.C.2) — **THE ONE INDEX THE EVICTION MAY NOT TAKE WHILE THE
    /// POINTER IS ON IT.**
    ///
    /// The fast eviction ranks by how far OUTSIDE the prefetch window a frame sits, so a frame
    /// fetched for a Review tile two hundred shots from `current` is the FIRST candidate on the very
    /// next over-budget insert — a fetch/evict ping-pong of exactly the class the v0.3.56 window-aware
    /// key was written to kill. This pin joins `support::displayed_shot`'s term at that ONE eviction
    /// site (never a second spelling of the exemption), and `step_hover_preview` is its only writer:
    /// it holds the SHOWN index and is cleared to `None` the moment nothing is shown, so the frame
    /// becomes ordinary again as soon as the pointer leaves. Row:
    /// `a_hovered_frame_is_not_evicted_under_the_pointer`.
    pub(crate) hover_pin: Cell<Option<usize>>,
    /// v1.0.0-rc (FIX 2026-09-07) — **THE INDEX THE HOVER PREVIEW IS ASKING FOR, WHERE THE
    /// DECODE POOL'S WORKERS CAN READ IT**; `-1` is no ask.
    ///
    /// `folder_grid::HoverTier::requested` is a `Cell` on the UI thread and the pool's workers are
    /// other threads, so the ask itself is invisible to them — which is why the fast pool
    /// popped a far hover ask and dropped it as a stale window job, every tick, for as long as
    /// the pointer rested (the owner's 2026-09-07 field report). This atomic is that cell's
    /// cross-thread mirror: `step_hover_preview` writes it in the same statement group that
    /// sets `requested`, from the same value, and is the only writer that puts an INDEX in it
    /// (L28 — one derivation, one line); [`FastTier::on_folder_swap`] below clears it to `-1`
    /// beside the pin.
    ///
    /// THERE ARE **TWO** PRODUCTION READING PREDICATES, one per filter the ask must survive, at
    /// FOUR load sites between them (`main.rs`'s pre-decode test and its supersession watch, and
    /// one per tick step below — counted at the tree) [09-07 (b), D-V3:
    /// this said "The one production reader is `support::fast_job_stale`", and the drain's was
    /// added the same day, after the owner measured the second half of the same bug]:
    /// `support::fast_job_stale`, which the decode-pool WORKERS reach through the clone in
    /// `FastWorkerCtx::hover_ask`, and `support::fast_frame_exempt`, which the UPLOAD DRAIN and the
    /// prefetch's backpressure count read straight off this field on the UI thread
    /// (`render_upload::step_upload_fast`, `render_prefetch::step_prefetch_fast`). The first keeps the far ask from
    /// being dropped undecoded; the second keeps its finished frame from being parked as
    /// speculation for the gesture hold's 3 000 ms tail. Rows:
    /// `the_hover_ask_is_mirrored_where_the_fast_workers_can_read_it` and
    /// `a_parked_gate_publishes_the_hover_previews_frame`.
    pub(crate) hover_ask: Arc<AtomicI64>,
    pub(crate) uploading: RefCell<HashSet<usize>>,
    pub(crate) memory: Arc<Mutex<HashSet<(u64, usize)>>>,
    pub(crate) failed: Arc<Mutex<HashSet<(u64, usize)>>>,
    pub(crate) pump: Arc<(Mutex<Pump>, Condvar)>,
}

impl FastTier {
    pub(crate) fn new() -> FastTier {
        FastTier {
            uploads: Default::default(),
            camera: Default::default(),
            cache: RefCell::new(Default::default()),
            meter_skipped: Default::default(),
            drain_buf: Default::default(),
            hover_pin: Cell::new(None), // v1.0.0-rc (item 31): nothing hovered at birth
            // v1.0.0-rc (FIX 2026-09-07): …and nothing asked for either.
            hover_ask: Arc::new(AtomicI64::new(-1)),
            uploading: RefCell::new(HashSet::new()),
            memory: Default::default(),
            failed: Arc::new(Mutex::new(HashSet::new())),
            pump: Arc::new((
                Mutex::new(Pump {
                    claims: Default::default(), list: Default::default(), retired: Vec::new(), times: None,
                    queue: VecDeque::new(),
                    inflight: HashSet::new(),
                    costly_q: HashSet::new(),
                    costly_inflight: HashSet::new(),
                    deferred: Default::default(), local_only_q: HashSet::new(),
                }),
                Condvar::new(),
            )),
        }
    }

    /// Reissuing this request would revoke the buffered frame's receipt. Only
    /// consider the current list. A memory-deferred request still needs a worker.
    pub(crate) fn awaiting_upload(&self, idx: usize, gen: u64) -> bool {
        self.uploading.borrow().contains(&idx)
            || self.drain_buf.borrow().iter().any(|d| d.gen == gen && d.id == idx)
    }

    /// Called after the queue and worker claims move with the live list.
    pub(crate) fn on_folder_swap(&self) {
        self.cache.borrow_mut().clear();
        // v1.0.0-rc (item 31): the hover pin is an INDEX into the outgoing folder, so it joins the
        // four stores this chokepoint clears. `step_hover_preview` lets go of it on the next tick
        // anyway — but NOT because the swap makes its gate false [09-07, skeptic A Y2: this
        // parenthetical said "the gen check makes its gate false for one tick" and there is no such
        // check and no such effect]. `hover-preview-live` is `hover-to-preview && sel-open &&
        // !immersive && !popup-open && !compare`, five terms with NO generation in them, and a scan
        // or a swap touches none of the five. What lets go is the PIN, which follows the PUBLISHED
        // card: the new folder publishes its own record or the default, and the pin is written from
        // that. A stale index living even one tick inside an exemption predicate is still the L43
        // shape, and this is the one place that cannot be forgotten.
        self.hover_pin.set(None);
        // v1.0.0-rc (FIX 2026-09-07): the ask is an INDEX into the outgoing folder too, and it
        // feeds an exemption that WORKER THREADS read — the same L43 shape as the pin above, one
        // thread further out. Row: the swap leg of
        // `the_hover_ask_is_mirrored_where_the_fast_workers_can_read_it`.
        self.hover_ask.store(-1, Ordering::Relaxed);
        self.memory.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.failed.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.uploading.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1×1 placeholder frame — the same no-backend `slint::Image` construction the
    /// `rotate_invalidate_tests` use, so a `FastEntry` can be built under `cargo test` (no event loop).
    fn img() -> slint::Image {
        slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1))
    }

    /// A different folder releases every old place, including places with workers still running.
    #[test]
    fn fast_tier_swap_clears_everything() {
        let fast = FastTier::new();
        // Populate every store the swap is responsible for.
        let blur: Arc<[u8]> = Arc::from(vec![0u8; 4]);
        fast.cache.borrow_mut().insert(
            7,
            FastEntry { rendition: Default::default(), img: img(), w: 2, h: 1, blur, bw: 1, bh: 1, dim: 2048, turns: 0 },
        );
        fast.uploading.borrow_mut().insert(7);
        fast.failed.lock().unwrap().insert((3, 7));
        {
            let (m, _) = &*fast.pump;
            let mut p = m.lock().unwrap();
            p.queue.push_back(7);
            p.costly_q.insert(7); // v0.8.112: 7 was admitted as costly work — a queue property
            p.inflight.insert(9);
            p.costly_inflight.insert(9);
        }

        fast.pump.0.lock().unwrap().land_list(1,Default::default(),0,None,0,false,None);
        fast.on_folder_swap();

        assert!(fast.cache.borrow().is_empty(), "fast VRAM cache cleared on swap");
        assert!(fast.uploading.borrow().is_empty(), "in-flight upload markers cleared on swap");
        assert!(fast.failed.lock().unwrap().is_empty(), "(gen,idx) failure latch cleared on swap");
        let (m, _) = &*fast.pump;
        let p = m.lock().unwrap();
        assert!(p.queue.is_empty(), "prefetch queue cleared on swap");
        assert!(p.costly_q.is_empty(), "…and its cost marks with it (v0.8.112)");
        assert!(p.inflight.is_empty());
        assert!(p.costly_inflight.is_empty());
    }

}
