//! The lag round (1 December 2026): the renderer keeps, for reuse, the textures of thumbnails and covers no element
//! shows any more and the shadows' masks (the vendored renderer's `picture_cache.rs` and `shadow_masks.rs`). Falcon's
//! memory releases let go of them. That the renderer's call lets go of all that is kept and of nothing shown is the
//! renderer's row (`platform-tests/shared_pictures.rs`, `platform-tests/shadow_masks.rs`); this row holds the call.

use super::*;

/// The background release and the Mac's memory-pressure hold both run `shed_work` on every tick they hold.
/// FALSIFIER (run and seen red): without the `release_kept_graphics` call in `shed_work` the count stands still.
#[test]
fn every_held_tick_lets_go_of_the_graphics_kept_for_reuse() {
    let before = i_slint_renderer_femtovg::kept_graphics_releases();
    let (fast, detail) = (FastTier::new(), DetailTier::new());
    let explicit = support::ExplicitSet::new(0, false, 0, 0, 1, None, -1);
    shed_work(&explicit, &fast, &detail, &RefCell::new(VecDeque::new()), &RefCell::new(None), &RefCell::new(HashSet::new()),
        &RefCell::new(Vec::new()), true);
    shed_work(&explicit, &fast, &detail, &RefCell::new(VecDeque::new()), &RefCell::new(None), &RefCell::new(HashSet::new()),
        &RefCell::new(Vec::new()), false); // foreground Library still uses the shared renderer
    assert_eq!(i_slint_renderer_femtovg::kept_graphics_releases(), before + 1,
        "a held tick did not let go of the graphics kept for reuse");
}
