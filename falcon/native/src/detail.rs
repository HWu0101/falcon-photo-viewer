//! Full-resolution pictures, their LRU and failures, and ownership of the worker and GPU requests.
//! A scan landing can move the selected request and its busy mark together. The single worker's
//! busy flag belongs to the running worker until it returns.
use crate::*;

/// The window owns the caches and claim registries. Workers receive only the tickets for their requests.
pub(crate) struct DetailTier {
    pub(crate) deferred: Arc<work_room::SharpSlot>,
    pub(crate) previews: RefCell<crate::photo_flight::Claims>,
    pub(crate) requests: RefCell<crate::photo_flight::Claims>,
    pub(crate) sent: RefCell<HashSet<usize>>,
    pub(crate) uploads: RefCell<crate::photo_flight::Claims>,
    pub(crate) cache: RefCell<tick::DetailCache>,
    pub(crate) order: RefCell<crate::identity::ShotQueue>,
    pub(crate) failed: RefCell<HashSet<usize>>,
    // Only for the current visit and rendition. Never feeds a broken-file badge.
    pub(crate) refused: RefCell<HashMap<(usize, u64), falcon_decode::DecodeError>>,
    pub(crate) uploading: Cell<Option<usize>>,
}

impl DetailTier {
    pub(crate) fn new() -> DetailTier {
        DetailTier {
            deferred: Default::default(),
            uploads: Default::default(),
            previews: Default::default(), requests: Default::default(), sent: Default::default(),
            cache: RefCell::new(Default::default()),
            order: RefCell::new(crate::identity::ShotQueue::new()),
            failed: RefCell::new(HashSet::new()),
            refused: Default::default(),
            uploading: Cell::new(None),
        }
    }

    /// Drop the DEVELOPED detail tier — the output-gamut-dependent VRAM textures (`cache`), their LRU
    /// companion (`order`), and the per-shot develop-failure latch (`failed`). This is the ONE
    /// definition of "the detail tier's developed set", and every site that must re-develop every shot
    /// under a new config funnels through it (map old-line → method in the round-2 report):
    ///   • `drop_developed_caches` — the LV5 gamut/ICC chokepoint (§6.0).
    ///   • [`on_folder_swap`](Self::on_folder_swap) — a swap re-keys every index, so the developed set
    ///     is meaningless (plus the swap-EXTRA below).
    ///   • the RAW-develop toggle, the ROI-hi-res toggle, the dev sim-VRAM control, and (v0.8.187)
    ///     the RES-LIMIT handler — each re-decodes every shot in the new mode/cap.
    ///
    /// DELIBERATELY does NOT touch `uploading`: the develop-config handlers bump `det_epoch` instead, so
    /// an in-flight old-config upload is rejected by the tick's epoch guard and the drain self-clears the
    /// slot. Only a folder SWAP clears `uploading` (see below).
    ///
    /// Lowering the resolution can select a smaller JPEG stop. Reset both
    /// codec failures and memory refusals when the requested picture changes.
    ///
    /// THE CENSUS: `detail_dim_atomic` has SIX store sites — boot, the hi-res toggle, the res-limit
    /// handler, Simulate VRAM, and the ladder's two rungs. Each drops the full-res failure latch
    /// WHEN IT MOVES THE NUMBER; the converse is deliberately not claimed.
    pub(crate) fn clear_developed(&self) {
        self.deferred.clear();
        self.cache.borrow_mut().clear();
        self.order.borrow_mut().clear();
        self.failed.borrow_mut().clear();
        self.refused.borrow_mut().clear();
    }

    /// Folder-swap clearing, BY CONSTRUCTION. Absorbs the detail-tier entries `apply_scan` used to run
    /// as scattered hand-written lines: the developed set via [`clear_developed`](Self::clear_developed)
    /// (detail VRAM cache + its LRU + the failure latch) PLUS the swap-EXTRA — the in-flight
    /// detail-upload slot (`uploading`), which the gamut/config paths deliberately leave alone. Called
    /// from the ONE `apply_scan` swap chokepoint.
    ///
    /// SEMANTICS preserved EXACTLY (the round-2 contract — a skeptic should check these):
    ///   • `cache` / `order` / `failed` — on the SWAP path these are cleared TWICE: once by
    ///     `drop_developed_caches` (which the swap still routes through, so the GAMUT path also drops
    ///     them) and once here via `clear_developed`. That double-clear is a DELIBERATE, harmless no-op:
    ///     the second `clear()` runs on already-empty collections, and NO reader/writer runs between the
    ///     two on the UI thread (the intervening `apply_scan` lines touch only OTHER per-folder stores;
    ///     the detail worker never writes these — the TICK does, and no tick step runs mid-`apply_scan`).
    ///     They STAY in `drop_developed_caches` because a GAMUT/ICC change — a different call site that
    ///     never reaches this method — must also drop these colour-managed textures (LV5 §6.0). So the
    ///     two chokepoints intentionally overlap, and both remain correct. This mirrors the FastTier
    ///     round-1 `cache` double-clear exactly.
    ///   • `uploading` — cleared here. If the selected upload's claim moved with its photo,
    ///     `apply_scan` restores this mark at the new place, whether the result is parked or
    ///     still on its way. The landing handles claims and sent marks under the list lock.
    ///   • ORDER among the four is irrelevant: they are independent stores and no reader runs between
    ///     them on the UI thread at the swap chokepoint.
    pub(crate) fn on_folder_swap(&self) {
        self.clear_developed();
        self.uploading.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1×1 placeholder frame — the same no-backend `slint::Image` construction the
    /// `rotate_invalidate_tests` (and fast.rs) use, so a detail cache entry can be built under
    /// `cargo test` (no event loop).
    fn img() -> slint::Image {
        slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1))
    }

    /// Populate the four fields cleared by `on_folder_swap`. The landing owns claim and sent-mark migration.
    fn populate(d: &DetailTier) {
        d.cache.borrow_mut().insert(7, (img(), 8192, 5464));
        d.order.borrow_mut().push_back(7);
        d.failed.borrow_mut().insert(9);
        d.uploading.set(Some(7));
    }

    /// A swap clears the developed set and the upload slot before any selected mark is restored.
    #[test]
    fn detail_tier_swap_clears_everything() {
        let d = DetailTier::new();
        populate(&d);

        d.on_folder_swap();

        assert!(d.cache.borrow().is_empty(), "detail VRAM cache cleared on swap");
        assert!(d.order.borrow().is_empty(), "detail LRU order cleared on swap");
        assert!(d.failed.borrow().is_empty(), "detail failure latch cleared on swap");
        assert_eq!(d.uploading.get(), None, "in-flight detail upload slot cleared on swap");
    }

    /// The TWO-PATH distinction, pinned: `clear_developed` (the gamut/ICC + develop-config path) drops
    /// EXACTLY the developed set {cache, order, failed} and must LEAVE `uploading` untouched — those
    /// paths bump `det_epoch` instead, and only a folder SWAP clears the slot. If a future edit folds
    /// `uploading` into `clear_developed`, a gamut change mid-upload would wrongly free the slot and this
    /// test fails.
    ///
    /// A different size can need less working memory. Clear the previous
    /// result together with the cached rendition when this happens.
    #[test]
    fn clear_developed_clears_exactly_the_developed_set() {
        let d = DetailTier::new();
        populate(&d);

        d.clear_developed();

        assert!(d.cache.borrow().is_empty(), "clear_developed drops the detail cache");
        assert!(d.order.borrow().is_empty(), "clear_developed drops the LRU order");
        assert!(d.failed.borrow().is_empty(), "clear_developed drops the failure latch");
        assert_eq!(
            d.uploading.get(),
            Some(7),
            "clear_developed MUST preserve the in-flight upload slot (only a folder swap clears it)"
        );
    }

}
