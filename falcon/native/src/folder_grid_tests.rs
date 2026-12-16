use super::*;
use crate::navigation::grid_test_scrub_wait_ready as scrub_wait_ready;

#[cfg(test)]
mod thumb_retire_tests {
    use super::*;

    fn feed(film: &Film, tx: &Sender<support::ThumbReq>, idxs: std::ops::Range<usize>, limit: usize) {
        let mut tp = film.pending.borrow_mut();
        for i in idxs {
            feed_visible_thumb(tx, &mut tp, i, 7, 0, limit);
        }
    }

    fn landed(idx: usize) -> ThumbDrop {
        (idx, 7, vec![255; 4].into(), 1, 1, 0, 0, 0)
    }

    /// The old rows' requests hold every pending slot when the dock scrolls. The new rows must
    /// still be decoded first, and the old queued rows not at all.
    /// FALSIFIER: return before the retirement loop in `step_retire_thumbs`; nothing retires, the
    /// new rows are never admitted and the workers keep taking 101..109.
    #[test]
    fn a_grid_scroll_serves_the_new_rows_before_the_rows_it_left() {
        let film = Film::new();
        let (tx, rx) = channel();
        let mut queue = support::ThumbQueue::new(rx);
        let tg = Cell::new(0u64);
        let strip = (0, 5); // the filmstrip around the current photo 2
        film.pinned.borrow_mut().extend(100..110);
        feed(&film, &tx, 100..110, 10);
        assert_eq!(step_retire_thumbs(&tx, &film, strip, &thumb_keep_around(2, None), 7, &tg), 0, "nothing has left the screen");
        assert_eq!(queue.try_take(), Some(support::ThumbReq::explicit(100, 7, 0)), "a worker starts the first old tile");

        // The dock scrolls: rows 200..210 replace 100..110 in its live window (`film.pinned`).
        film.pinned.borrow_mut().clear();
        film.pinned.borrow_mut().extend(200..210);
        feed(&film, &tx, 200..210, 10);
        assert!(!film.pending.borrow().contains(&200), "every slot is held by the old rows");
        assert_eq!(step_retire_thumbs(&tx, &film, strip, &thumb_keep_around(2, None), 7, &tg), 10, "all ten old requests retire, the running one too");
        assert_eq!(tg.get(), 1, "one arrival-counter bump, so the key-gated dock refills next tick");
        assert_eq!(film.losses.get(), 1, "…and one loss, so the whole-folder feeder rescans (round 2b, C-02)");
        feed(&film, &tx, 200..210, 10); // that refill
        let next: Vec<usize> = std::iter::from_fn(|| queue.try_take().map(|r| r.idx)).collect();
        assert_eq!(next, (200..210).collect::<Vec<_>>(), "the new rows run first; the old queued rows never run");
    }

    /// Only a request that was once on screen is retired: the blur feeder's requests for shots
    /// nobody has looked at stay queued, and the filmstrip window and the current photo's
    /// neighbours count as on screen.
    /// FALSIFIER: retire every off-screen request (drop the `seen` test) and the blur feeder's
    /// shot 5 is retired on the second pass.
    #[test]
    fn only_requests_that_were_on_screen_are_retired() {
        let film = Film::new();
        let (tx, rx) = channel();
        let tg = Cell::new(0u64);
        film.pending.borrow_mut().extend([5, 7]); // 5: the blur feeder's; 7: a grid tile
        film.pinned.borrow_mut().insert(7);
        let far = (40, 5); // the filmstrip shows shots 40..45
        assert_eq!(step_retire_thumbs(&tx, &film, far, &thumb_keep_around(30, None), 7, &tg), 0);
        film.pinned.borrow_mut().clear();
        assert_eq!(step_retire_thumbs(&tx, &film, far, &thumb_keep_around(30, None), 7, &tg), 1, "the grid tile left the screen");
        assert_eq!(rx.try_recv().unwrap(), support::ThumbReq::retire(7, 7));
        assert_eq!(*film.pending.borrow(), HashSet::from([5]), "the blur feeder's request stays");
        assert_eq!(step_retire_thumbs(&tx, &film, far, &thumb_keep_around(6, None), 7, &tg), 0, "next to the current photo is on screen");
        assert_eq!(step_retire_thumbs(&tx, &film, (3, 5), &thumb_keep_around(30, None), 7, &tg), 0, "so is the filmstrip's window");
        assert_eq!(step_retire_thumbs(&tx, &film, far, &thumb_keep_around(30, None), 7, &tg), 1, "once seen, leaving retires it");
        assert!(film.pending.borrow().is_empty());
        assert_eq!(tg.get(), 2);
    }

    /// A retired tile is never left grey: a decode that had already started still lands and is
    /// cached, and a tile that scrolls back before then is requested again.
    /// FALSIFIER: keep the pending slot in `step_retire_thumbs` (send the retirement only); 101's
    /// re-request becomes a promotion of a job that no longer exists and nothing is queued.
    #[test]
    fn a_retired_tile_is_never_left_without_a_thumbnail() {
        let film = Film::new();
        let (tx, rx) = channel();
        let (res_tx, res_rx) = channel::<ThumbDrop>();
        let rot = RotState::new(true);
        let tg = Cell::new(0u64);
        let mut queue = support::ThumbQueue::new(rx);
        film.pinned.borrow_mut().extend([100, 101]);
        feed(&film, &tx, 100..102, 10);
        step_retire_thumbs(&tx, &film, (0, 5), &thumb_keep_around(2, None), 7, &tg);
        assert_eq!(queue.try_take().map(|r| r.idx), Some(100), "100 starts decoding");
        film.pinned.borrow_mut().clear();
        assert_eq!(step_retire_thumbs(&tx, &film, (0, 5), &thumb_keep_around(2, None), 7, &tg), 2);

        film.pinned.borrow_mut().insert(101); // scrolls back before anything lands
        feed(&film, &tx, 101..102, 10);
        assert_eq!(queue.try_take().map(|r| r.idx), Some(101), "the re-request outlives the earlier retirement");
        assert!(queue.try_take().is_none());

        res_tx.send(landed(100)).unwrap(); // the decode that started before its retirement
        drain_thumbs(&res_rx, &film, &rot, &tg, 7, 0, 2, 0, THUMB_CACHE_MAX);
        assert!(film.thumbs.borrow().contains_key(&100), "finished work is cached, not discarded");
        assert!(film.pending.borrow().contains(&101), "and it does not free another tile's slot");
    }

    /// Compare with both halves free: A (the current photo) is at the top of the folder and B far
    /// down. The grid asked for B's next photo (501) while those rows were on screen, then scrolled
    /// away before the decode started. With "Never browse onto a blank photo" the wheel waits for
    /// 501, so the request must survive, run, and make that step ready.
    /// FALSIFIER: return `[c; 3]` from `thumb_keep_around` in Compare; 501 is retired and the
    /// readiness check never turns true.
    #[test]
    fn a_compare_halfs_next_photo_survives_a_grid_scroll() {
        let film = Film::new();
        let (tx, rx) = channel();
        let (res_tx, res_rx) = channel::<ThumbDrop>();
        let mut queue = support::ThumbQueue::new(rx);
        let rot = RotState::new(true);
        let tg = Cell::new(0u64);
        let shots: Vec<Shot> = (0..600)
            .map(|id| Shot {
                id,
                name: format!("IMG_{id:04}"),
                has_raw: false,
                has_jpg: true,
                raw: None,
                jpg: Some(std::path::PathBuf::from("C:/f/a.jpg")),
                kind: SrcKind::Jpeg,
                cloud_placeholder: false,
                sniffed: None,
            })
            .collect();
        let fast = RefCell::new(FastCache::new());
        let fast_failed = Mutex::new(HashSet::new());
        let ready = |film: &Film| scrub_wait_ready(501, 500, 7, &shots, &film.thumbs, &fast, &film.failed, &fast_failed, &film.cloud_skipped);
        let keep = thumb_keep_around(0, Some((0, 500)));
        let strip = (0, 5); // the filmstrip follows A
        film.pinned.borrow_mut().extend(495..510); // the grid shows B's rows
        feed(&film, &tx, 501..502, 10);
        step_retire_thumbs(&tx, &film, strip, &keep, 7, &tg);
        film.pinned.borrow_mut().clear(); // the dock scrolls away before 501's decode starts
        assert_eq!(step_retire_thumbs(&tx, &film, strip, &keep, 7, &tg), 0, "B's next photo stays requested");
        assert!(!ready(&film), "the wheel step is waiting for 501");
        assert_eq!(queue.try_take().map(|r| r.idx), Some(501));
        res_tx.send(landed(501)).unwrap();
        drain_thumbs(&res_rx, &film, &rot, &tg, 7, 0, 0, 0, THUMB_CACHE_MAX);
        assert!(ready(&film), "its thumbnail lands and the Compare step can go");
        assert_eq!(thumb_keep_around(9, None), [9; 3], "outside Compare only the current photo is kept");
    }

    /// With the grid dock open far from the current photo, the rows around the dock's viewport
    /// survive eviction, so scrolling back to rows just left needs no new decode.
    /// FALSIFIER: drop the `grid` term from `drain_thumbs`'s distance and 900..1000 are evicted.
    #[test]
    fn the_grid_docks_neighbourhood_survives_eviction() {
        let film = Film::new();
        let (res_tx, res_rx) = channel::<ThumbDrop>();
        let rot = RotState::new(true);
        let tg = Cell::new(0u64);
        film.grid_anchor.set(Some(900));
        for i in (0..300).chain(800..1000) {
            res_tx.send(landed(i)).unwrap();
        }
        drain_thumbs(&res_rx, &film, &rot, &tg, 7, 0, 0, 0, THUMB_CACHE_MAX);
        let tc = film.thumbs.borrow();
        assert_eq!(tc.len(), THUMB_CACHE_MAX);
        assert!((800..1000).all(|i| tc.contains_key(&i)), "the dock's neighbourhood is kept");
        assert!((0..200).all(|i| tc.contains_key(&i)), "and so is the current photo's");
        assert!((200..300).all(|i| !tc.contains_key(&i)), "the farthest from every anchor go first");
    }
}

#[cfg(test)]
mod thumb_drain_tests {
    use crate::cloud_sweep::heal_thumb_failure;
    use crate::window_glass::{frost_chrome, frost_mip_for_display};
    use super::*;

    // A valid 1×1 RGBA payload. drain_thumbs builds the slint::Image itself from a SharedPixelBuffer
    // (pure CPU — no event loop needed), so the test only has to feed correctly-sized channel tuples.
    fn px() -> Vec<u8> {
        vec![255u8, 255, 255, 255]
    }

    /// v0.7.7 F1 regression: once the RAM thumb cache pins at THUMB_CACHE_MAX, a further decoded
    /// thumbnail leaves `len()` unchanged (insert+evict), so the filmstrip/Selection rebuild keys can
    /// no longer watch cache SIZE. `drain_thumbs` must bump a monotonic arrival generation for every
    /// landing of the CURRENT folder — a decoded thumb OR a failure marker (w==0) — and must NOT bump
    /// for a stale-generation message (which changes nothing visible).
    #[test]
    fn drain_bumps_gen_even_when_cache_is_pinned() {
        let (tx, rx) = channel::<ThumbDrop>();
        // v0.8.32 (§64): the three stores drain_thumbs owns now live in one Film; alias them so the setup
        // + assertions below read unchanged (cache.borrow() / pending.borrow_mut() / frost_map.lock() all
        // still work on the &-aliases), and pass `&film` to the drain.
        let film = Film::new();
        let cache = &film.thumbs;
        let pending = &film.pending;
        let gen = Cell::new(0u64);
        let gen_now = 7u64;
        let rot = RotState::new(true);

        // Fill PAST the cap so eviction pins the cache exactly at THUMB_CACHE_MAX. Anchors (c=0,
        // strip_anchor=0) are far from every high index sent later, so those are the eviction victims.
        for i in 0..(THUMB_CACHE_MAX + 50) {
            tx.send((i, gen_now, px().into(), 1, 1, 0, 0, 0)).unwrap();
        }
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX); // v0.8.32 (§64): &Film
        assert_eq!(cache.borrow().len(), THUMB_CACHE_MAX, "cache pins at the cap");
        let gen_after_fill = gen.get();
        assert!(gen_after_fill > 0, "the fill bumped the arrival generation");

        // (a) A further DECODED thumbnail past the cap: len stays pinned, gen still bumps once.
        let pinned = cache.borrow().len();
        tx.send((10_000, gen_now, px().into(), 1, 1, 0, 0, 0)).unwrap();
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX); // v0.8.32 (§64): &Film
        assert_eq!(cache.borrow().len(), pinned, "cache stays pinned at the cap");
        assert_eq!(gen.get(), gen_after_fill + 1, "a pinned-cache arrival still bumps the gen");

        // (b) A FAILURE/malformed marker (w==0) frees a pending slot → must also bump the gen.
        pending.borrow_mut().insert(20_000);
        let before = gen.get();
        tx.send((20_000, gen_now, Vec::new().into(), 0, 0, 0, 0, 0)).unwrap();
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX); // v0.8.32 (§64): &Film
        assert_eq!(gen.get(), before + 1, "a failure marker bumps the gen");
        assert!(!pending.borrow().contains(&20_000), "a failure marker frees the pending slot");
        assert_eq!(cache.borrow().len(), pinned, "a failure marker adds nothing to the cache");

        // (c) A STALE-generation message changes nothing visible → must NOT bump the gen.
        let before = gen.get();
        pending.borrow_mut().insert(30_000);
        tx.send((30_000, gen_now + 1, px().into(), 1, 1, 0, 0, 0)).unwrap();
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX); // v0.8.32 (§64): &Film
        assert_eq!(gen.get(), before, "a stale-generation message does not bump the gen");
        assert_eq!(cache.borrow().len(), pinned, "a stale message is not cached");
        assert!(pending.borrow().contains(&30_000), "stale result must not release a new generation's pending request");

        // (d) v0.8.0: a thumb whose BAKED turns no longer match the live compose (the manual delta
        // moved mid-flight) is DROPPED — gen bumps (a landing), the base is still cached, but the
        // stale-rotation pixels never enter the cache; the cell re-requests with live turns.
        rot.delta_idx.borrow_mut().insert(40_000, 1); // live turns for 40_000 are now 1
        let before = gen.get();
        let lost = film.losses.get();
        tx.send((40_000, gen_now, px().into(), 1, 1, 0, 0, 0)).unwrap(); // applied=0 ≠ live 1
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX); // v0.8.32 (§64): &Film
        assert_eq!(gen.get(), before + 1, "a dropped stale-turns thumb still bumps the gen");
        assert_eq!(film.losses.get(), lost + 1, "…and is a loss the whole-folder feeder hears (round 2b)");
        assert!(!cache.borrow().contains_key(&40_000), "stale-rotation pixels are not cached");
        assert_eq!(rot.base.borrow().get(&40_000), Some(&0), "the base is cached even on a drop");

        // (e) …and one whose applied turns MATCH the live compose lands normally. A NEAR-anchor
        // index (2) — the far 40_000 would be insert-then-evicted by the cap logic, which is the
        // eviction contract, not the turns guard, doing the dropping.
        rot.delta_idx.borrow_mut().insert(2, 1);
        tx.send((2, gen_now, px().into(), 1, 1, 0, 1, 0)).unwrap(); // applied=1 == live (0 base + 1 delta)
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX); // v0.8.32 (§64): &Film
        assert!(cache.borrow().contains_key(&2), "a live-turns thumb is cached");
    }

    /// v0.8.104 (Round-A C2): thumbs are COLOUR-MANAGED now, so the drain owns a second staleness
    /// rule — a tile baked for a different output gamut must never enter the cache — and the
    /// `on_set_output_gamut` chokepoint must make every tile already in it re-bake.
    ///
    /// The defect this closes: the filmstrip and the Selection grid blitted SOURCE-gamut bytes while
    /// the stage two inches away was converted, permanently, in the app's primary culling view. Once
    /// the worker bakes them, a decode in flight across a gamut switch would land in the WRONG space
    /// and sit there until eviction — the same class, arriving through a race instead of by design.
    ///
    /// v0.8.105 (W2/W4): the sweep no longer EMPTIES the cache. Doing so blanked every tile in the
    /// strip and the grid to the "…" placeholder (their only fallback, the fast cache, is cleared on
    /// the same line) and re-decoded the visible window at 208–434 ms a tile, on the app's heaviest
    /// action — and it broke the frost map's only memory bound, because `drain_thumbs` evicts frost
    /// keys by iterating the THUMB cache. Entries keep their bake key instead: `lookup_thumb` shows a
    /// stale one and re-requests it, the drain overwrites when the right bake lands.
    ///
    /// FALSIFIERS (L28): drop the `cm != cm_now` guard in `drain_thumbs` and block 1 fails (the
    /// stale-gamut tile enters the cache); drop the `thumb_gen` bump from `regamut_invalidate_thumbs`
    /// and block 3 fails, so the strip would never rebuild and the cells would never re-request;
    /// drop its `pending` clear and block 3's re-request assert fails (the cell stays deduped out);
    /// make the sweep clear `thumbs` again (the v0.8.104 shape) and block 2 fails — the strip goes
    /// blank and the frost keys are orphaned; drop the stale-key branch in `lookup_thumb` and block 5
    /// fails, so a switch would show old colours FOREVER; put a bare `contains_key` back in the
    /// Selection feeder (the panel's ONE request path) and block 6 fails, which is the same
    /// forever-stale outcome scoped to the panel; clear `frost` in the sweep and block 4
    /// fails — the mip is gamut-INDEPENDENT (derived from the untransformed decode, matching the fast
    /// tier's own), and re-clearing it would re-impose a whole-frame downscale for no colour benefit.
    #[test]
    fn drain_drops_a_thumb_baked_for_another_gamut_and_a_switch_re_bakes_without_blanking() {
        let (tx, rx) = channel::<ThumbDrop>();
        let film = Film::new();
        let cache = &film.thumbs;
        let pending = &film.pending;
        let gen = Cell::new(0u64);
        let gen_now = 5u64;
        let rot = RotState::new(true);
        // Real keys, from the real fn — sRGB and Display P3 are genuinely different destinations.
        let srgb_key = support::cm_bake_key_of(0, 0);
        let p3_key = support::cm_bake_key_of(1, 0);
        assert_ne!(srgb_key, p3_key, "the two gamuts must not share a bake key");

        // ── (1) a lander baked for the OTHER gamut is dropped, and still frees its slot ──
        pending.borrow_mut().insert(11);
        tx.send((11, gen_now, px().into(), 1, 1, 0, 0, p3_key)).unwrap();
        let before = gen.get();
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, srgb_key, 0, 0, THUMB_CACHE_MAX);
        assert!(!cache.borrow().contains_key(&11), "a thumb baked for another gamut must not cache");
        assert_eq!(film.losses.get(), 1, "…and the drop is a loss the whole-folder feeder hears (round 2b)");
        assert!(!pending.borrow().contains(&11), "…but the request slot is freed, like a stale-turns drop");
        assert_eq!(gen.get(), before + 1, "…and the landing still bumps the gen, so the cell re-requests");
        // …while a lander carrying the LIVE key is cached exactly as before.
        tx.send((12, gen_now, px().into(), 1, 1, 0, 0, srgb_key)).unwrap();
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, srgb_key, 0, 0, THUMB_CACHE_MAX);
        assert!(cache.borrow().contains_key(&12), "a live-gamut thumb is cached");

        // ── (2)+(3) the switch sweep: the tile STAYS (with its old key), pending is cleared, the
        //            arrival generation is bumped so the strip/grid rebuild and ask again ──
        film.frost.lock().unwrap().insert_at(12, (Arc::from(vec![0u8; 4]), 1, 1, falcon_color::Gamut::Srgb));
        pending.borrow_mut().insert(99);
        let before = gen.get();
        regamut_invalidate_thumbs(&film.pending, &gen);
        assert_eq!(
            cache.borrow().get(&12).map(|(_, cm)| *cm),
            Some(srgb_key),
            "the tile survives the switch, still labelled with the gamut it was baked for — emptying \
             the cache here is what blanked the whole strip and orphaned the frost mips"
        );
        assert!(pending.borrow().is_empty(), "…and in-flight requests are re-issued under the new one");
        assert_eq!(gen.get(), before + 1, "the strip/grid rebuild keys watch this generation");

        // ── (4) the frost mip is NOT gamut-dependent and must survive ──
        assert!(
            film.frost.lock().unwrap().contains_at(12),
            "the blur mip is derived from the UNTRANSFORMED decode — clearing it would cost the fast \
             tier a whole-frame downscale for no colour benefit"
        );

        // ── (5) …and the surviving tile is SHOWN while it re-bakes, not blanked ──
        let tc = cache.borrow();
        let empty = FastCache::new();
        let mut need: Vec<usize> = Vec::new();
        let (img, valid) = lookup_thumb(&tc, &empty, 12, &mut need, p3_key); // live gamut = the NEW one
        assert!(valid, "a stale-gamut tile is still a picture of the right photograph — show it");
        assert_eq!(img.size().width, 1, "…the cached image itself, not a placeholder");
        assert_eq!(need, vec![12], "…and it is queued for a re-bake in the same breath");
        // A tile baked for the LIVE gamut asks for nothing.
        let mut need2: Vec<usize> = Vec::new();
        let _ = lookup_thumb(&tc, &empty, 12, &mut need2, srgb_key);
        assert!(need2.is_empty(), "a live-gamut tile must not be re-requested every tick");

        // ── (6) …and the Selection PANEL's own feeder agrees. Its grid rebuild DROPS the catalogue
        //        lookup_thumb builds (v0.8.42 item 1 — the panel requests only what its viewport
        //        pins), so it tests membership itself: a bare `contains_key` there would leave the
        //        panel showing the previous gamut's colours until eviction. ──
        assert!(thumb_needs_bake(&tc, 12, p3_key), "a stale-key tile must count as needing a bake");
        assert!(!thumb_needs_bake(&tc, 12, srgb_key), "…and a live-key tile must not");
        assert!(thumb_needs_bake(&tc, 999, srgb_key), "…nor may a missing tile stop being requested");

        // ── (7) v0.8.106: …but the STAGE's stand-in does NOT show it. Tile-sized consumers trade a
        //        second of stale colour for a populated view; the stage would be trading a HELD
        //        SHARP FRAME for a 256 px upscale with photo-ready false, which is worse than the
        //        pre-W2 behaviour at the same instant (hold the sharp frame under the scrim). ──
        assert!(
            standin_thumb(&tc, 12, p3_key).is_none(),
            "the stage stand-in must refuse a stale-baked tile and let the sharp hold + scrim stand"
        );
        assert!(
            standin_thumb(&tc, 12, srgb_key).is_some(),
            "…while a live-baked tile is still the instant stand-in G1 exists for"
        );
        assert!(standin_thumb(&tc, 999, srgb_key).is_none(), "…and a missing tile is still None");
    }

    /// v0.8.105 (W2): the frost map's bound must not depend on another map's membership.
    ///
    /// `frost` has exactly one bound — `drain_thumbs` mirrors every thumb-cache eviction into it 1:1
    /// — and that loop iterates the THUMB cache's keys, so a frost entry with no thumb entry is
    /// unreachable from it. v0.8.104's gamut sweep created exactly that state wholesale (it cleared
    /// `thumbs` and deliberately kept `frost`), stranding up to THUMB_CACHE_MAX × ~102 KB ≈ 40 MB per
    /// switch, repeatable. W2 removed that clear; this is the belt behind it, so the ceiling holds
    /// whatever a future caller does.
    ///
    /// FALSIFIER (L28): delete the `if landed { … }` frost-cap block in `drain_thumbs` and this test
    /// fails with the map still holding every orphan; gate the belt on `tc.len() > THUMB_CACHE_MAX`
    /// (the tempting shortcut) and it fails too — the whole point is that the two maps' sizes are no
    /// longer tied.
    #[test]
    fn the_frost_map_is_capped_even_when_its_keys_are_not_in_the_thumb_cache() {
        let (tx, rx) = channel::<ThumbDrop>();
        let film = Film::new();
        let rot = RotState::new(true);
        let gen = Cell::new(0u64);
        let gen_now = 3u64;
        // Orphans: mips for indices with NO thumb-cache entry at all — the shape the eviction loop
        // cannot see. Anchor at 0, so the far ones must go first.
        {
            let mut fm = film.frost.lock().unwrap();
            for i in 0..(THUMB_CACHE_MAX + 50) {
                fm.insert_at(i, (Arc::from(vec![0u8; 4]), 1, 1, falcon_color::Gamut::Srgb));
            }
        }
        assert!(film.thumbs.borrow().is_empty(), "the orphans really are unreachable from `thumbs`");
        // One landing, so the drain runs its belt (it locks the map only when something arrived).
        film.pending.borrow_mut().insert(0);
        tx.send((0, gen_now, px().into(), 1, 1, 0, 0, 0)).unwrap();
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX);
        let fm = film.frost.lock().unwrap();
        assert_eq!(fm.len(), THUMB_CACHE_MAX, "the frost map must hold its own cap");
        assert!(fm.contains_at(0), "…keeping the entries NEAREST the viewport");
        assert!(!fm.contains_at(THUMB_CACHE_MAX + 49), "…and dropping the farthest");
    }

    /// v0.8.105 (W1): the frosted backdrop's own colour management, as the two pure decisions it
    /// reduces to (the compositor itself needs a GPU; these do not).
    ///
    /// The backdrop was the LAST surface in the tree putting photo pixels on screen untransformed:
    /// source-gamut mips composited onto a chrome-coloured canvas and uploaded with the plain
    /// `upload_texture`, behind the export sheet, Settings, the info panel and the Selection panel —
    /// while v0.8.104 shipped three comments saying the CM-bypass class was closed.
    ///
    /// FALSIFIERS (L28): drop the `transform_rgba` and row 2 fails (the mip rides through raw); swap
    /// its arguments and row 2 fails against the independent `transform_rgb8` oracle; stop
    /// transforming the chrome constant and row 3 fails, so the frost's filmstrip band would disagree
    /// with the filmstrip it blurs; transform the chrome TWICE (the "one transform over the finished
    /// canvas" shape) and row 3's exact-equality with the Theme token fails.
    #[test]
    fn the_frosted_backdrop_is_colour_managed_per_source() {
        use falcon_color::Gamut;
        // A saturated, non-neutral mip pixel: a grey would survive the wrong transform unnoticed.
        const PX: [u8; 4] = [200, 90, 40, 255];
        let mip: Vec<u8> = PX.iter().copied().cycle().take(4 * 4 * 4).collect();

        // (1) the sRGB-on-sRGB default is free AND byte-identical — no copy, no work.
        let same = frost_mip_for_display(std::borrow::Cow::Borrowed(&mip), Gamut::Srgb, Gamut::Srgb);
        assert!(matches!(same, std::borrow::Cow::Borrowed(_)), "src == dst must not even copy");
        assert_eq!(&same[..4], &PX[..]);

        // (2) a wide-gamut mip on a DIFFERENT output converts, and lands on the published oracle.
        // Non-sRGB on BOTH sides, so a no-op cannot pass (the CM-bypass trap's own rule).
        let out = frost_mip_for_display(std::borrow::Cow::Borrowed(&mip), Gamut::AdobeRgb, Gamut::DisplayP3);
        let want = falcon_color::transform_rgb8([PX[0], PX[1], PX[2]], Gamut::AdobeRgb, Gamut::DisplayP3);
        assert_eq!(&out[..3], &want[..], "the mip must be converted from ITS OWN gamut to the output");
        assert_ne!(&out[..3], &PX[..3], "…visibly, not by rounding");
        assert_eq!(out[3], PX[3], "alpha is not colour");

        // (3) the chrome constant rides the SAME sRGB→output transform as every other Theme token,
        //     exactly once (the canvas's other constant, black, is transform-invariant).
        for dst in [Gamut::Srgb, Gamut::DisplayP3, Gamut::AdobeRgb, Gamut::Rec2020, Gamut::DciP3, Gamut::P3Gamma22] {
            assert_eq!(
                frost_chrome(dst),
                falcon_color::transform_rgb8([0x17, 0x17, 0x17], Gamut::Srgb, dst),
                "the frost's filmstrip band must equal the transformed Theme.base design value"
            );
        }
        assert_eq!(frost_chrome(Gamut::Srgb), [0x17, 0x17, 0x17], "identity on the sRGB default");
        assert_eq!(
            falcon_color::transform_rgb8([0, 0, 0], Gamut::Srgb, Gamut::DisplayP3),
            [0, 0, 0],
            "the canvas's black background needs no transform — pinned, not assumed"
        );
    }

    /// A3 (frost-from-thumb): the frost-mip map must be evicted in LOCKSTEP with the thumb cache, so it
    /// can never outgrow THUMB_CACHE_MAX. Pre-seed both the map (as the thumb workers would) and the
    /// incoming thumbs for the same indices, drain, and assert the map pinned at the cap holding EXACTLY
    /// the thumb cache's surviving keys — then that a folder-swap clear empties it.
    #[test]
    fn drain_evicts_frost_map_in_lockstep_with_thumb_cache() {
        let (tx, rx) = channel::<ThumbDrop>();
        // v0.8.32 (§64): drain_thumbs' three stores now live in one Film; alias for the setup + assertions.
        let film = Film::new();
        let cache = &film.thumbs;
        let gen = Cell::new(0u64);
        let gen_now = 3u64;
        let frost_map = &film.frost;
        let rot = RotState::new(true);

        let mip: Arc<[u8]> = Arc::from(vec![0u8, 0, 0, 0]); // a stand-in 1×1 frost mip
        let n = THUMB_CACHE_MAX + 50;
        for i in 0..n {
            // A thumb worker's two writes for one shot: park the mip, then answer with the thumb.
            frost_map.lock().unwrap().insert_at(i, (mip.clone(), 1, 1, falcon_color::Gamut::Srgb));
            tx.send((i, gen_now, px().into(), 1, 1, 0, 0, 0)).unwrap();
        }
        // Anchors at 0 → the far HIGH indices are the eviction victims in BOTH structures.
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX); // v0.8.32 (§64): &Film

        assert_eq!(cache.borrow().len(), THUMB_CACHE_MAX, "thumb cache pins at the cap");
        {
            let fm = frost_map.lock().unwrap();
            assert_eq!(fm.len(), THUMB_CACHE_MAX, "frost map pinned at the cap too (mirrored eviction)");
            // The map holds EXACTLY the thumb cache's surviving keys — no orphan, no shortfall.
            let cache_keys: HashSet<usize> = cache.borrow().keys().collect();
            let map_keys: HashSet<usize> = fm.places().into_iter().collect();
            assert_eq!(cache_keys, map_keys, "surviving frost-map keys track the thumb cache exactly");
            assert!(fm.contains_at(0), "the near-anchor shot kept its frost mip");
            assert!(!fm.contains_at(n - 1), "the farthest shot's frost mip was evicted");
        }

        // Folder-swap semantics: apply_scan drives Film::on_folder_swap. Exercise the REAL swap path (not a
        // std HashMap::clear tautology) and assert it empties the frost map along with the thumb cache.
        film.on_folder_swap();
        assert!(frost_map.lock().unwrap().is_empty(), "folder swap clears every frost mip");
        assert!(cache.borrow().is_empty(), "folder swap clears the thumb cache too");
    }

    /// v0.8.42 (Item 1) EVICTION EXEMPTION: indices in `film.pinned` (the open Selection panel's
    /// visible tiles) must survive the farthest-from-anchor eviction — with anchors at 0, the two
    /// HIGHEST indices are the first-choice victims, so pinning exactly those proves the exemption.
    /// The evictions shift to the farthest UNPINNED keys, and the frost map must mirror only the
    /// ACTUAL evictions.
    ///
    /// v0.8.183 (W9) — **AND THE CAP NOW GOVERNS THE UNPINNED POPULATION, WHICH IS THE ONE IT CAN
    /// EVICT.** This row used to assert `len == THUMB_CACHE_MAX` exactly, i.e. that a pinned tile
    /// displaced an unpinned one. That was the arithmetic (`keep = cap − |pinned ∩ cached|`) whose
    /// endpoint is `keep = 0`: once the folder-grid dock — which pins its WHOLE live window, ~481
    /// tiles at 5K — carried the overflow, EVERY unpinned tile was evicted on any tick a thumb
    /// landed, and `thumb_gen` (bumped by that same landing) had the strip re-list them immediately.
    /// The ceiling is `cap + |pinned|` now, bounded by one dock viewport, and the two pinned tiles
    /// below are additions rather than displacements.
    #[test]
    fn pinned_thumbs_survive_eviction() {
        let (tx, rx) = channel::<ThumbDrop>();
        let film = Film::new();
        let gen = Cell::new(0u64);
        let gen_now = 1u64;
        let rot = RotState::new(true);
        let mip: Arc<[u8]> = Arc::from(vec![0u8, 0, 0, 0]);

        let n = THUMB_CACHE_MAX + 50;
        for i in 0..n {
            film.frost.lock().unwrap().insert_at(i, (mip.clone(), 1, 1, falcon_color::Gamut::Srgb));
            tx.send((i, gen_now, px().into(), 1, 1, 0, 0, 0)).unwrap();
        }
        // Pin the two FARTHEST indices — precisely the entries the unpinned rule evicts first.
        film.pinned.borrow_mut().extend([n - 1, n - 2]);
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX);

        let tc = film.thumbs.borrow();
        assert_eq!(
            tc.len(),
            THUMB_CACHE_MAX + 2,
            "the cap holds over the UNPINNED population and the two pins ride on top of it"
        );
        assert!(tc.contains_key(&(n - 1)), "pinned farthest tile survives eviction");
        assert!(tc.contains_key(&(n - 2)), "pinned second-farthest tile survives eviction");
        assert!(!tc.contains_key(&(n - 3)), "the farthest UNPINNED key was evicted instead");
        assert!(tc.contains_key(&0), "near-anchor keys are untouched");
        {
            // v0.8.183 (W9): this used to assert SET EQUALITY, and equality was an accident of the
            // two maps having the same ceiling. The frost belt's own rule — stated where it lives —
            // is that "pins are not exempt here: a frost miss costs the fast tier one
            // `downscale_rgba`, never a blank tile", so with the thumb cache's ceiling now
            // `cap + |pinned|` the mip map is the smaller of the two. What must still hold is the
            // DIRECTION of the containment, which is the property the belt exists for: no orphan
            // mip can outlive its thumb. And a thumb without a mip re-requests NOTHING — the frost
            // feeder's candidate filter is `!thumbs.contains_key(&i)`.
            let fm = film.frost.lock().unwrap();
            let cache_keys: HashSet<usize> = tc.keys().collect();
            let map_keys: HashSet<usize> = fm.places().into_iter().collect();
            assert!(
                map_keys.is_subset(&cache_keys),
                "every frost mip still belongs to a live thumb — no orphans"
            );
            assert!(map_keys.len() <= THUMB_CACHE_MAX, "…and the mip map keeps its own cap");
        }
        drop(tc);

        // Unpin (the panel scrolled away / closed) → the next over-cap drain may evict them again:
        // the exemption is a LIVE viewport property, not a permanent promotion. Re-land a NEAR key the
        // first pass evicted (dist 398 < the pinned survivors' 448/449) so the single over-cap victim
        // is now the farthest key overall — the formerly pinned n−1.
        film.pinned.borrow_mut().clear();
        tx.send((398, gen_now, px().into(), 1, 1, 0, 0, 0)).unwrap(); // push past the cap once more
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX);
        let tc = film.thumbs.borrow();
        assert_eq!(tc.len(), THUMB_CACHE_MAX, "cap holds after unpinning too");
        assert!(!tc.contains_key(&(n - 1)), "an unpinned far tile is evictable again");
    }

    /// v0.8.42 (Item 1) degenerate guard: if EVERY over-cap entry is pinned, nothing is evicted and
    /// nothing panics — the overshoot is bounded by |pinned|.
    ///
    /// v0.8.183 (W9): the parenthesis here used to read "cannot happen from a ~40-tile viewport vs
    /// the 400 cap", which was true of the Selection panel it was written for and false of the
    /// folder-grid dock added later (it pins its whole live window — ~481 tiles on a 5K display with
    /// the dock at its ⅓-width cap). So this is a REACHABLE state, not a hypothetical, and "evict
    /// nothing" is now the deliberate answer rather than a safety net: an unpinned tile the user is
    /// looking at must not be evicted to make room for a pinned one they are not.
    #[test]
    fn all_pinned_evicts_nothing() {
        let (tx, rx) = channel::<ThumbDrop>();
        let film = Film::new();
        let gen = Cell::new(0u64);
        let gen_now = 1u64;
        let rot = RotState::new(true);

        let n = THUMB_CACHE_MAX + 10;
        for i in 0..n {
            tx.send((i, gen_now, px().into(), 1, 1, 0, 0, 0)).unwrap();
        }
        film.pinned.borrow_mut().extend(0..n);
        drain_thumbs(&rx, &film, &rot, &gen, gen_now, 0, 0, 0, THUMB_CACHE_MAX);
        assert_eq!(
            film.thumbs.borrow().len(),
            n,
            "all-pinned: no eviction, overshoot bounded by |pinned|, no panic"
        );
    }

    /// v0.8.122 (M7 = the v0.8.121 verify's S7 finding): a shot whose FULL decode succeeds has
    /// proved its file readable, so a thumb-failure latch it is still wearing was a transient
    /// scan-time race (AV / OneDrive hydration) and must clear — the only route out of a thumb-ONLY
    /// failure, because both retry invokers gate on a STAGE failure that never happened.
    ///
    /// FALSIFIER (L28): key the `retain` on `(gen_now, idx)` instead of the index and row 2 reddens
    /// — a latch written under the gen in force at scan time would survive; delete the
    /// `thumb_pending.remove` and row 3 reddens (the request gate is `!failed && pending.insert`,
    /// so a stale pending slot keeps the strip from ever asking again); widen the retain to clear
    /// every index and row 4 reddens; return `true` unconditionally and row 5 reddens, which is the
    /// guard that keeps this off the common path (a log line per full-res landing).
    #[test]
    fn a_successful_full_decode_clears_only_that_shots_thumb_failure() {
        let film = Film::new();
        {
            let mut f = film.failed.lock().unwrap();
            f.insert((3, 7)); // an older generation's latch for the healed shot
            f.insert((4, 7)); // …and the live one
            f.insert((4, 9)); // a DIFFERENT shot, still genuinely broken
        }
        film.pending.borrow_mut().insert(7);
        film.pending.borrow_mut().insert(9);

        // ── (1) it reports that it did something, so the log line stays rare ──
        assert!(heal_thumb_failure(7, &film.failed, &film.pending), "there was a latch to clear");

        // ── (2) ALL generations of the healed index go ──
        let f = film.failed.lock().unwrap().clone();
        assert!(!f.contains(&(3, 7)) && !f.contains(&(4, 7)), "every gen's latch for #7 clears");

        // ── (3) …and its pending slot with them, or the request gate stays shut ──
        assert!(!film.pending.borrow().contains(&7), "the strip must be able to ask again");

        // ── (4) …and nothing else is touched ──
        assert!(f.contains(&(4, 9)), "#9 never decoded — its thumb mark is still honest");
        assert!(film.pending.borrow().contains(&9), "…and its pending slot is not ours to drop");

        // ── (5) the common case: no latch ⇒ no work, no log line, pending untouched ──
        film.pending.borrow_mut().insert(11);
        assert!(!heal_thumb_failure(11, &film.failed, &film.pending), "nothing to heal");
        assert!(
            film.pending.borrow().contains(&11),
            "an in-flight thumb request must not be dropped by an unrelated full-res landing"
        );
    }
}

#[cfg(test)]
mod frost_feed_tests {
    use super::*;

    /// v0.8.106 (Round-A final check): a parked frost mip from ANOTHER colour space is a MISS.
    ///
    /// The mip comes from the THUMB tier, and `Lane::Thumb` is the one lane that may serve a HEIC
    /// through the container's embedded-preview door — an item with its own `colr`, which is exactly
    /// the divergence W5 taught the SHARP tile to honour. The mip inherited those pixels with no
    /// record of their description, so `step_blur_backdrop` converted them with the MASTER's memo and
    /// its comment's claim ("the frost and the frame it sits behind can never disagree") was false for
    /// that class. [`FrostMap`] now carries the mip's own gamut and [`frost_mip_hit`] refuses one that
    /// disagrees with the frame; the pool then downscales from the frame itself, so `FastEntry.blur`
    /// is LITERALLY the tile's own pixels — no second gamut field on `Decoded` / `UploadDone` /
    /// `FastEntry` / `L2Entry`, and no 8-bit re-quantisation hop either (converting the mip instead
    /// was measured at up to 9 LSB on a narrow→wide→narrow trip).
    ///
    /// Row 3 is the one that matters and the one that did not exist: the SAME bytes, parked under a
    /// different description, must not be served.
    ///
    /// FALSIFIER (L28): delete the gamut comparison in [`frost_mip_hit`] and row 3 fails while rows
    /// 1–2 still pass; make it compare something weaker (e.g. only reject `Custom`) and row 3 fails
    /// for the sRGB-preview-in-a-P3-master case, which is the shape the testkit's HEICs have.
    #[test]
    fn frost_mip_hit_rejects_a_mip_from_another_colour_space() {
        use falcon_color::Gamut;
        let mip: Arc<[u8]> = Arc::from(vec![7u8, 8, 9, 255]);
        let parked = |g: Gamut| Some((mip.clone(), 4u32, 4u32, g));

        // (1) nothing parked — a plain cold miss, unchanged from A3.
        assert!(frost_mip_hit(None, Gamut::DisplayP3).is_none(), "an absent mip is a miss");

        // (2) parked and AGREEING — the ordinary hit that saves the ~29.5 ms whole-frame downscale.
        let hit = frost_mip_hit(parked(Gamut::DisplayP3), Gamut::DisplayP3)
            .expect("a mip describing the same space as the frame is a hit");
        assert_eq!((hit.1, hit.2), (4, 4), "…and it carries its own dimensions through");
        assert_eq!(&hit.0[..], &mip[..], "…and the very bytes that were parked");

        // (3) parked but DISAGREEING — an sRGB-tagged preview inside a Display P3 master, the shape
        //     `frame_source_gamut` exists to detect. Serving it would put a different colour space
        //     behind the frame the backdrop belongs to.
        assert!(
            frost_mip_hit(parked(Gamut::Srgb), Gamut::DisplayP3).is_none(),
            "a mip from the preview door's colour space must NOT serve a master-gamut frame"
        );
        assert!(
            frost_mip_hit(parked(Gamut::DisplayP3), Gamut::Srgb).is_none(),
            "…in either direction — the rule is agreement, not width"
        );
    }

    /// Round 2b review P1: a thumbnail worker parks its blur source only while its folder is still
    /// open, and asks that UNDER the map's lock, so a folder switch's clear (under the same lock,
    /// after the generation moved) can't slip between the question and the insert.
    ///
    /// FALSIFIERS: in [`park_frost_mip`], ask `still_open` before `frost.lock()` (the old shape) and
    /// the "asked while the map is locked" row fails; delete the `still_open` refusal and the "closed
    /// folder's source is refused" row fails.
    #[test]
    fn the_blur_source_is_parked_only_while_its_folder_is_open_asked_under_the_lock() {
        use falcon_color::Gamut;
        let frost: FrostMap = Arc::new(Mutex::new(HashMap::new()));
        let mip = || (Arc::<[u8]>::from(vec![1u8, 2, 3, 255]), 1u32, 1u32, Gamut::Srgb);
        let mut asked_locked = false;
        let parked = park_frost_mip(
            &frost,
            || {
                asked_locked = matches!(frost.try_lock(), Err(std::sync::TryLockError::WouldBlock));
                false
            },
            crate::identity::live_id(3).expect("the fourth photo's id"),
            mip(),
        );
        assert!(asked_locked, "the folder is asked while the map is locked");
        assert!(!parked, "a closed folder's source is refused");
        assert!(frost.lock().unwrap().is_empty(), "…and nothing was parked");

        assert!(park_frost_mip(&frost, || true, crate::identity::live_id(3).expect("the fourth photo's id"), mip()), "the open folder's source parks");
        assert!(frost.lock().unwrap().contains_at(3), "…for its own photo");
    }

    // step_frost_feed only reads `shots` for the is_unsupported() filter; an empty slice makes every
    // window index "supported" (shots.get → None), which is exactly what the budget-partition tests want.
    fn empty_shots() -> &'static [Shot] {
        &[]
    }
    fn px_img() -> slint::Image {
        let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1);
        buf.make_mut_bytes().copy_from_slice(&[255u8, 255, 255, 255]);
        slint::Image::from_rgba8(buf)
    }

    /// THE PARTITION HAZARD: the feeder must REFUSE to enqueue once `thumb_pending` has reached
    /// FROST_FEED_PENDING_MAX (32), reserving the remaining THUMB_PENDING_MAX−32 (=16) slots the
    /// visible strip/Selection always claim. Pre-fill pending to the cap → zero feeder sends.
    #[test]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn frost_feed_refuses_at_budget() {
        assert!(FROST_FEED_PENDING_MAX < THUMB_PENDING_MAX, "feeder must leave slots for the strip");
        assert!(THUMB_PENDING_MAX - FROST_FEED_PENDING_MAX >= 16, "≥16 slots reserved for the strip");
        let (tx, rx) = channel::<support::ThumbReq>();
        // v0.8.32 (§64): step_frost_feed's four stores now live in one Film; pre-seed pending + alias it so
        // the setup/assertions read unchanged, and pass `&film` to the feeder.
        let film = Film::new();
        *film.pending.borrow_mut() = (0..FROST_FEED_PENDING_MAX).collect();
        let tp = &film.pending;
        let eff_win: Cell<(usize, usize)> = Cell::new((100, 100));
        let rot = RotState::new(true);
        step_frost_feed(500, 5000, empty_shots(), &eff_win, &film, &tx, 1, &rot);
        assert!(rx.try_recv().is_err(), "no request sent while pending is already at the feeder budget");
        assert_eq!(tp.borrow().len(), FROST_FEED_PENDING_MAX, "pending unchanged at the budget");
    }

    /// From empty, the feeder fills its share EXACTLY to FROST_FEED_PENDING_MAX and no further, so the
    /// strip always finds ≥16 free slots (it fills to THUMB_PENDING_MAX independently). Nearest-first.
    #[test]
    fn frost_feed_fills_to_its_share_only() {
        let (tx, rx) = channel::<support::ThumbReq>();
        let film = Film::new(); // v0.8.32 (§64): thumbs/pending/frost/failed via Film
        let tp = &film.pending;
        let eff_win: Cell<(usize, usize)> = Cell::new((100, 100)); // window ≫ the 32-slot budget
        let rot = RotState::new(true);
        step_frost_feed(500, 5000, empty_shots(), &eff_win, &film, &tx, 1, &rot);
        let mut got = Vec::new();
        while let Ok(r) = rx.try_recv() {
            assert_eq!(r.gen, 1, "feeder requests carry the current generation");
            assert!(!r.explicit, "the frost feeder is the speculative producer, at every send");
            got.push(r.idx);
        }
        assert_eq!(got.len(), FROST_FEED_PENDING_MAX, "feeder fills exactly its 32-slot share");
        assert_eq!(tp.borrow().len(), FROST_FEED_PENDING_MAX, "pending grew to the feeder cap, not beyond");
        assert!(THUMB_PENDING_MAX - tp.borrow().len() >= 16, "≥16 slots still free for the strip");
        assert!(got.contains(&500), "the current shot's neighbourhood is fed");
        assert!(
            got.iter().all(|&i| (i as i64 - 500).abs() <= FROST_FEED_PENDING_MAX as i64),
            "fed the nearest window centre-out, not the far edge"
        );
    }

    /// The feeder SKIPS indices that already have a thumb (cache), a frost mip (map), or a permanent
    /// (gen,idx) failure latch — the same disciplines as the strip path — so it never re-requests a
    /// covered or broken shot, and feeds every OTHER window shot.
    #[test]
    fn frost_feed_skips_covered_and_failed() {
        let (tx, rx) = channel::<support::ThumbReq>();
        let film = Film::new(); // v0.8.32 (§64): thumbs/pending/frost/failed via Film
        let tp = &film.pending;
        let eff_win: Cell<(usize, usize)> = Cell::new((5, 5)); // c±5 → 495..=505 (11 shots)
        let gen_now = 9u64;
        let rot = RotState::new(true);
        film.thumbs.borrow_mut().insert(500, (px_img(), 0)); // already has a thumb
        film.frost.lock().unwrap().insert_at(501, (Arc::from(vec![0u8; 4]), 1, 1, falcon_color::Gamut::Srgb)); // already has a frost mip
        film.failed.lock().unwrap().insert((gen_now, 502)); // permanently failed this folder
        step_frost_feed(500, 5000, empty_shots(), &eff_win, &film, &tx, gen_now, &rot);
        let got: HashSet<usize> =
            std::iter::from_fn(|| rx.try_recv().ok().map(|r| r.idx)).collect();
        assert!(!got.contains(&500), "skips a shot already in the thumb cache");
        assert!(!got.contains(&501), "skips a shot that already has a frost mip");
        assert!(!got.contains(&502), "skips a permanently-failed shot (gen,idx latch)");
        for i in [495usize, 496, 497, 498, 499, 503, 504, 505] {
            assert!(got.contains(&i), "feeds uncovered window shot #{i}");
        }
        assert!(tp.borrow().is_superset(&got), "every fed index is now pending (dedup + failed-set discipline)");

        // 2026-10-28 (the cloud-only round): …and a shot whose thumbnail file a worker found only in
        // the cloud this folder. Another folder's note, and a pair's RAW (a thumbnail reads the JPEG),
        // do not hold a shot back. FALSIFIER (L28): drop the notes term in `step_frost_feed` and 503
        // is fed.
        let (tx2, rx2) = channel::<support::ThumbReq>();
        let film2 = Film::new();
        let pairs = cloud_pairs(600);
        film2.cloud_skipped.lock().unwrap().insert((gen_now, 503, support::CloudFile::Finished));
        film2.cloud_skipped.lock().unwrap().insert((gen_now - 1, 504, support::CloudFile::Finished));
        film2.cloud_skipped.lock().unwrap().insert((gen_now, 505, support::CloudFile::Raw));
        step_frost_feed(500, 600, &pairs, &eff_win, &film2, &tx2, gen_now, &rot);
        let got2: HashSet<usize> = std::iter::from_fn(|| rx2.try_recv().ok().map(|r| r.idx)).collect();
        assert!(!got2.contains(&503), "a noted cloud-only blur source is not asked for");
        assert!(got2.contains(&504), "another folder's note does not count");
        assert!(got2.contains(&505), "a pair whose RAW alone is in the cloud still gets its thumbnail");
    }

    /// The cloud-only round's rows: `n` RAW+JPEG pairs (the thumbnail's file is the JPEG). Nothing is
    /// on disk; the feeders only read the paths.
    fn cloud_pairs(n: usize) -> Vec<Shot> {
        (0..n)
            .map(|i| Shot {
                id: i,
                name: format!("P_{i:04}"),
                has_raw: true,
                has_jpg: true,
                raw: Some(std::path::PathBuf::from(format!("C:/f/P_{i:04}.CR3"))),
                jpg: Some(std::path::PathBuf::from(format!("C:/f/P_{i:04}.JPG"))),
                kind: SrcKind::Jpeg,
                cloud_placeholder: false,
                sniffed: None,
            })
            .collect()
    }

    /// 2026-10-27 (round 2b) — plan test 4, the feeders' half: **THE WHOLE FOLDER, NEAREST FIRST,
    /// NEVER A CLOUD-ONLY FILE, WITHIN ITS SHARE AND THE RADIUS THE CACHE KEEPS; AND THE CACHE KEEPS
    /// THE MODE'S CAP.** (The mode → scope rows are `support::power_modes::tests::mode_tests::each_mode_prepares_its_
    /// thumbnails`; the strip, grid and frost gates are `tipgeom_tests::strip_grid::visible_only_asks_only_for_
    /// the_tiles_on_screen`.)
    ///
    /// FALSIFIER (L28): drop the `cloud` term in `step_whole_folder_thumbs` and the cloud row reddens
    /// with 98 and 102 asked for; scan past `radius` and the radius row reddens with a sixth photo;
    /// evict at `THUMB_CACHE_MAX` in `drain_thumbs` and the cap row reddens at 400.
    #[test]
    fn the_thumbnail_scope_reaches_every_feeder() {
        // THE RADIUS: every photo within it of any anchor numbers at most the cap.
        assert_eq!(whole_folder_radius(10_000, &[5_000], 2_855), 1_427);
        assert_eq!(whole_folder_radius(10_000, &[5_000], usize::MAX), 10_000, "no cap: the whole folder");
        assert_eq!(whole_folder_radius(300, &[150], 400), 300, "a folder under the cap: all of it");
        assert_eq!(whole_folder_radius(10_000, &[0], 2_855), 2_854, "at the folder's start the ring is one-sided");
        let two = whole_folder_radius(10_000, &[1_000, 6_000], 2_855);
        assert!(2 * (2 * two + 1) <= 2_855 && 2 * (2 * two + 3) > 2_855, "two anchors share the cap: {two}");
        assert_eq!(whole_folder_radius(10_000, &[4_000, 4_000], 2_855), 1_427, "one anchor counted once");

        // THE FEEDER: nearest first, inside its share of the queue, skipping what it must.
        let (tx, rx) = channel::<support::ThumbReq>();
        let film = Film::new();
        let rot = RotState::new(true);
        let cursor = Cell::new((u64::MAX, 0, 0, 0, 0));
        let gen_now = 3u64;
        film.thumbs.borrow_mut().insert(100, (px_img(), 0)); // cached
        film.pending.borrow_mut().insert(101); // already asked for
        film.failed.lock().unwrap().insert((gen_now, 99)); // permanently failed
        let cloud: HashSet<usize> = [98usize, 102].into_iter().collect(); // cloud-only placeholders
        step_whole_folder_thumbs(100, 1_000, empty_shots(), &cloud, &film, &tx, gen_now, &rot, 500, &cursor, WHOLE_FOLDER_PENDING_FLOOR);
        let got: Vec<support::ThumbReq> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(got.iter().all(|r| !r.explicit && r.gen == gen_now), "speculative, this folder's");
        let idx: Vec<usize> = got.iter().map(|r| r.idx).collect();
        assert_eq!(idx, vec![97, 103, 96, 104, 95, 105, 94], "nearest the current photo first");
        assert_eq!(film.pending.borrow().len(), WHOLE_FOLDER_PENDING_FLOOR, "its share of the queue, no more");
        for skipped in [98, 99, 100, 101, 102] {
            assert!(!idx.contains(&skipped), "skips {skipped}: cloud-only, failed, cached or pending");
        }
        // A full share asks for nothing.
        step_whole_folder_thumbs(100, 1_000, empty_shots(), &cloud, &film, &tx, gen_now, &rot, 500, &cursor, WHOLE_FOLDER_PENDING_FLOOR);
        assert!(rx.try_recv().is_err(), "the queue is the tiles' first");
        // Once those land, it resumes where it stopped, not from the photo.
        for i in &idx {
            film.pending.borrow_mut().remove(i);
            film.thumbs.borrow_mut().insert(*i, (px_img(), 0));
        }
        step_whole_folder_thumbs(100, 1_000, empty_shots(), &cloud, &film, &tx, gen_now, &rot, 500, &cursor, WHOLE_FOLDER_PENDING_FLOOR);
        let next: Vec<usize> = std::iter::from_fn(|| rx.try_recv().ok().map(|r| r.idx)).collect();
        assert_eq!(next.first(), Some(&106), "resuming outward: {next:?}");

        // THE RADIUS BINDS, and a scan that reached it asks for nothing more until the photo moves.
        let (tx2, rx2) = channel::<support::ThumbReq>();
        let film2 = Film::new();
        let cursor2 = Cell::new((u64::MAX, 0, 0, 0, 0));
        step_whole_folder_thumbs(50, 1_000, empty_shots(), &HashSet::new(), &film2, &tx2, 1, &rot, 2, &cursor2, WHOLE_FOLDER_PENDING_FLOOR);
        let near: Vec<usize> = std::iter::from_fn(|| rx2.try_recv().ok().map(|r| r.idx)).collect();
        assert_eq!(near, vec![50, 49, 51, 48, 52], "radius 2: five photos and no more");
        film2.pending.borrow_mut().clear();
        step_whole_folder_thumbs(50, 1_000, empty_shots(), &HashSet::new(), &film2, &tx2, 1, &rot, 2, &cursor2, WHOLE_FOLDER_PENDING_FLOOR);
        assert!(rx2.try_recv().is_err(), "the scan is done for this photo");
        // …until the cache loses thumbnails (none of those five is cached now): it scans again from
        // the photo without waiting for it to move (review C-02).
        film2.losses.set(film2.losses.get() + 1);
        step_whole_folder_thumbs(50, 1_000, empty_shots(), &HashSet::new(), &film2, &tx2, 1, &rot, 2, &cursor2, WHOLE_FOLDER_PENDING_FLOOR);
        let again: Vec<usize> = std::iter::from_fn(|| rx2.try_recv().ok().map(|r| r.idx)).collect();
        assert_eq!(again, vec![50, 49, 51, 48, 52], "a loss rescans the radius");
        film2.pending.borrow_mut().clear();
        step_whole_folder_thumbs(53, 1_000, empty_shots(), &HashSet::new(), &film2, &tx2, 1, &rot, 2, &cursor2, WHOLE_FOLDER_PENDING_FLOOR);
        assert_eq!(rx2.try_recv().map(|r| r.idx).ok(), Some(53), "a new current photo starts again from it");

        // A FILE FOUND ONLY IN THE CLOUD SINCE THE SCAN (the worker's note) is asked for no more this
        // folder; a note from another folder does not count (owner, 27 October: "do the check"). Since
        // the cloud-only round the note names the file: a RAW+JPEG pair whose RAW alone was found
        // online-only still gets its thumbnail, which is read from the JPEG (owner answer 3).
        let (tx5, rx5) = channel::<support::ThumbReq>();
        let film5 = Film::new();
        let pairs = cloud_pairs(60);
        film5.cloud_skipped.lock().unwrap().insert((1, 49, support::CloudFile::Finished));
        film5.cloud_skipped.lock().unwrap().insert((0, 51, support::CloudFile::Finished));
        film5.cloud_skipped.lock().unwrap().insert((1, 52, support::CloudFile::Raw));
        let cursor5 = Cell::new((u64::MAX, 0, 0, 0, 0));
        step_whole_folder_thumbs(50, 60, &pairs, &HashSet::new(), &film5, &tx5, 1, &rot, 2, &cursor5, WHOLE_FOLDER_PENDING_FLOOR);
        let found: Vec<usize> = std::iter::from_fn(|| rx5.try_recv().ok().map(|r| r.idx)).collect();
        assert_eq!(found, vec![50, 51, 48, 52], "49 was found online-only; 51's note is another folder's; 52's RAW is not what a thumbnail reads");

        // THE CAP: the cache keeps the mode's number (here 600), the nearest kept; the blur sources
        // keep their own 400 whatever it is.
        let (rtx, rrx) = channel::<ThumbDrop>();
        let film3 = Film::new();
        for i in 0..700usize {
            film3.pending.borrow_mut().insert(i);
            rtx.send((i, 1, vec![255u8; 4].into(), 1, 1, 0, 0, 0)).unwrap();
            film3.frost.lock().unwrap().insert_at(i, (Arc::from(vec![0u8; 4]), 1, 1, falcon_color::Gamut::Srgb));
        }
        let tg = Cell::new(0u64);
        drain_thumbs(&rrx, &film3, &rot, &tg, 1, 0, 0, 0, 600);
        assert_eq!(film3.thumbs.borrow().len(), 600, "the mode's cap, not 400");
        assert!((0..600).all(|i| film3.thumbs.borrow().contains_key(&i)), "the nearest the current photo kept");
        assert_eq!(film3.frost.lock().unwrap().len(), THUMB_CACHE_MAX, "the blur sources keep their own 400");
        assert!(film3.losses.get() > 0, "an eviction is a loss the whole-folder cursor hears");
        // …and a cached thumbnail whose blur source was trimmed is asked for again when the preview
        // window reaches it, once: its landing brings the mip back (review C-01).
        assert!((400..600).all(|i| film3.mipless.borrow().contains(&i)), "the trimmed blur sources are noted");
        let (ftx, frx) = channel::<support::ThumbReq>();
        step_frost_feed(550, 700, empty_shots(), &Cell::new((3, 3)), &film3, &ftx, 1, &rot);
        let mut asked: Vec<usize> = std::iter::from_fn(|| frx.try_recv().ok().map(|r| r.idx)).collect();
        asked.sort_unstable();
        assert_eq!(asked, (547..=553).collect::<Vec<_>>(), "the window's cached thumbnails, for their blur");
        step_frost_feed(100, 700, empty_shots(), &Cell::new((3, 3)), &film3, &ftx, 1, &rot);
        assert!(frx.try_recv().is_err(), "where the blur sources were kept, nothing");
        film3.frost.lock().unwrap().insert_at(550, (Arc::from(vec![0u8; 4]), 1, 1, falcon_color::Gamut::Srgb));
        rtx.send((550, 1, vec![255u8; 4].into(), 1, 1, 0, 0, 0)).unwrap();
        drain_thumbs(&rrx, &film3, &rot, &tg, 1, 0, 550, 550, 600);
        assert!(!film3.mipless.borrow().contains(&550), "landed again, with its blur source");

        // …and with the three anchors far apart (photo 1000, the strip at 2000, the grid at 3000), the
        // far end of a Turbo-sized window (95 ahead, 47 behind) keeps its blur sources: the belt
        // spares the window the frost feeder asks within, so nothing is made and trimmed again on
        // every tick (re-check T1).
        let (ttx, trx) = channel::<ThumbDrop>();
        let film4 = Film::new();
        film4.grid_anchor.set(Some(3_000));
        for a in [1_000usize, 2_000, 3_000] {
            for i in a - 100..=a + 100 {
                film4.thumbs.borrow_mut().insert(i, (px_img(), 0));
                film4.frost.lock().unwrap().insert_at(i, (Arc::from(vec![0u8; 4]), 1, 1, falcon_color::Gamut::Srgb));
            }
        }
        let (wtx, wrx) = channel::<support::ThumbReq>();
        let window = Cell::new((95, 47));
        step_frost_feed(1_000, 5_000, empty_shots(), &window, &film4, &wtx, 1, &rot);
        assert!(wrx.try_recv().is_err(), "everything in the window is ready");
        // While the window is collapsed to the photo on screen (a sharp decode on the processor), the
        // belt keeps sparing the last open one (re-check P-1).
        step_frost_feed(1_000, 5_000, empty_shots(), &Cell::new((0, 0)), &film4, &wtx, 1, &rot);
        assert_eq!(film4.frost_window.get(), (953, 1_095), "a collapsed window keeps the last open one");
        ttx.send((1_000, 1, vec![255u8; 4].into(), 1, 1, 0, 0, 0)).unwrap();
        drain_thumbs(&trx, &film4, &rot, &tg, 1, 0, 1_000, 2_000, usize::MAX);
        assert_eq!(film4.frost.lock().unwrap().len(), THUMB_CACHE_MAX, "the belt still keeps 400");
        assert!((953..=1_095).all(|i| film4.frost.lock().unwrap().contains_at(i)), "the whole window keeps its blur sources");
        step_frost_feed(1_000, 5_000, empty_shots(), &window, &film4, &wtx, 1, &rot);
        assert!(wrx.try_recv().is_err(), "so the feeder asks for nothing again");
    }

    /// Round 2b review R1 (Codex): **THE THUMBNAIL CACHE KEEPS THE PREVIEW WINDOW'S THUMBNAILS, SO THE
    /// FROST FEEDER SETTLES.** The photo at 1000, the strip scrolled to 2000 and the grid to 3000 (its
    /// 41 live tiles pinned), a warm cache around each, a Turbo-sized preview window (95 ahead, 47
    /// behind: 953–1095) prepared only up to 1080, and Nearby's cap of 400. The feeder has been
    /// running (it published its window on an earlier tick, as in the app, where the drain comes
    /// first in a tick) and asks for the window's unprepared end, 1081–1095. Then each pass is one
    /// tick's drain, the feeder, and every request completing as a worker's does (the blur source,
    /// then the thumbnail). Those photos land and stay: nothing is asked for again, and the cap still
    /// binds. Then the same without pins (the other eviction branch).
    ///
    /// FALSIFIER (L28): rank by distance alone in either eviction branch of `drain_thumbs` (drop the
    /// `outside_window` term) and that branch's row asks for the window's far end on every pass.
    #[test]
    fn the_preview_window_keeps_its_thumbnails_so_the_frost_feeder_settles() {
        let rot = RotState::new(true);
        let tg = Cell::new(0u64);
        let window = Cell::new((95usize, 47usize));
        let mip = || (Arc::from(vec![0u8; 4]), 1, 1, falcon_color::Gamut::Srgb);
        for pins in [true, false] {
            let film = Film::new();
            film.grid_anchor.set(Some(3_000));
            if pins {
                film.pinned.borrow_mut().extend(2_980..=3_020);
            }
            for i in (900..=1_080).chain(1_900..=2_100).chain(2_900..=3_100) {
                film.thumbs.borrow_mut().insert(i, (px_img(), 0));
                film.frost.lock().unwrap().insert_at(i, mip());
            }
            let (rtx, rrx) = channel::<ThumbDrop>();
            let (qtx, qrx) = channel::<support::ThumbReq>();
            step_frost_feed(1_000, 5_000, empty_shots(), &window, &film, &qtx, 1, &rot);
            let mut first: Vec<usize> = std::iter::from_fn(|| qrx.try_recv().ok().map(|r| r.idx)).collect();
            first.sort_unstable();
            assert_eq!(first, (1_081..=1_095).collect::<Vec<_>>(), "pins={pins}: the window's unprepared end");
            for &i in &first {
                film.frost.lock().unwrap().insert_at(i, mip());
                rtx.send((i, 1, vec![255u8; 4].into(), 1, 1, 0, 0, 0)).unwrap();
            }
            let mut asked_per_pass = Vec::new();
            for _ in 0..12 {
                drain_thumbs(&rrx, &film, &rot, &tg, 1, 0, 1_000, 2_000, THUMB_CACHE_MAX);
                let unpinned = film.thumbs.borrow().keys().filter(|i| !film.pinned.borrow().contains(i)).count();
                assert!(unpinned <= THUMB_CACHE_MAX, "pins={pins}: the cap still binds: {unpinned}");
                step_frost_feed(1_000, 5_000, empty_shots(), &window, &film, &qtx, 1, &rot);
                let asked: Vec<usize> = std::iter::from_fn(|| qrx.try_recv().ok().map(|r| r.idx)).collect();
                for &i in &asked {
                    film.frost.lock().unwrap().insert_at(i, mip());
                    rtx.send((i, 1, vec![255u8; 4].into(), 1, 1, 0, 0, 0)).unwrap();
                }
                asked_per_pass.push(asked.len());
            }
            assert!(asked_per_pass.iter().all(|&n| n == 0), "pins={pins}: landed and kept, asked for no more: {asked_per_pass:?}");
            assert!(
                (953..=1_095).all(|i| film.thumbs.borrow().contains_key(&i) && film.frost.lock().unwrap().contains_at(i)),
                "pins={pins}: the whole window is ready"
            );
        }
    }
}

// ── v0.8.50 (G1): the folder-grid dock's window math ──
mod grid_window_tests {
    use super::*;

    /// TEST-SIDE ORACLE (audit YELLOW fix: production pins the whole live window directly —
    /// `base..base+live·cols` in step_folder_grid — so this mapping has no production caller):
    /// the INCLUSIVE visible row range widened by `margin` rows, clamped to the model — the
    /// Review panel's row window's shape (`review_rows::Lay::window`) at grid pitch. The swept coverage test checks grid_window's
    /// output AGAINST this independent derivation; None = nothing to map.
    fn grid_visible_rows(scroll: f32, view_h: f32, vrows: i64, margin: i64) -> Option<(usize, usize)> {
        if vrows <= 0 || view_h <= 0.0 {
            return None;
        }
        let r0 = ((((scroll - GRID_PAD) / GRID_ROW_PITCH).floor() as i64) - margin).clamp(0, vrows - 1);
        let r1 = ((((scroll + view_h - GRID_PAD) / GRID_ROW_PITCH).floor() as i64) + margin).clamp(0, vrows - 1);
        Some((r0 as usize, r1 as usize))
    }

    /// The three-feeder pending-budget ladder: strip (48) > grid (44) > Selection (40). The grid
    /// runs LAST, so a Selection-saturated tick still leaves it ≥4 slots, and the strip — first
    /// next tick — keeps ≥4 slots of headroom over both panels combined.
    #[test]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn grid_feed_budget_sits_between_sel_and_strip() {
        assert!(GRID_FEED_PENDING_MAX > SEL_FEED_PENDING_MAX, "grid must outrank the Selection share");
        assert!(GRID_FEED_PENDING_MAX < THUMB_PENDING_MAX, "grid must leave slots for the strip");
        assert!(GRID_FEED_PENDING_MAX - SEL_FEED_PENDING_MAX >= 4, "≥4 slots guaranteed to the grid");
        assert!(THUMB_PENDING_MAX - GRID_FEED_PENDING_MAX >= 4, "≥4 slots reserved for the strip");
    }

    /// Columns from the LIVE dock width: the 392px default fits exactly 3 filmstrip columns
    /// (8 pad + 3×120 + 2×8 gaps + 8 pad); one pixel less drops to 2 (the whole-column snap
    /// boundary the G2 splitter will ride); a sliver dock still yields 1 (never 0).
    #[test]
    fn grid_cols_track_dock_width() {
        assert_eq!(grid_cols_for_width(392.0), 3, "the default dock = exactly 3 columns");
        assert_eq!(grid_cols_for_width(391.0), 2, "one px under the 3-column fit snaps down");
        assert_eq!(grid_cols_for_width(264.0), 2, "8+120+8+120+8 = 264 = exactly 2 columns");
        assert_eq!(grid_cols_for_width(263.0), 1);
        assert_eq!(grid_cols_for_width(100.0), 1, "a sliver dock never reports 0 columns");
        assert_eq!(grid_cols_for_width(1032.0), 8, "8+8×120+7×8+8 = 1032 = exactly 8 columns");
    }

    /// Top edge: scroll 0 clamps base to row 0; the live window covers the viewport + margins
    /// (754px viewport → ceil(754/88)=9 visible +1 straddle +2×2 margin = 14 rows).
    #[test]
    fn grid_window_top_edge_clamps() {
        let (base, live) = grid_window(0.0, 754.0, 2000, GRID_MARGIN_ROWS);
        assert_eq!(base, 0);
        assert_eq!(live, 14);
    }

    /// Bottom edge: an overscrolled position clamps the window's END to the last row —
    /// base = vrows − live, never past it.
    #[test]
    fn grid_window_bottom_edge_clamps() {
        let (base, live) = grid_window(1.0e9, 754.0, 2000, GRID_MARGIN_ROWS);
        assert_eq!(base, 2000 - live, "window end pinned to the last row");
    }

    /// A folder smaller than the viewport materializes exactly its own rows (18 shots / 3 cols
    /// = 6 rows), never the viewport-sized window — no VOID rows below the folder.
    #[test]
    fn grid_window_small_folder_fits_whole() {
        let (base, live) = grid_window(0.0, 754.0, 6, GRID_MARGIN_ROWS);
        assert_eq!((base, live), (0, 6));
    }

    /// The COVERAGE INVARIANT (the G0 spike's field-measured property, pinned as math): for any
    /// scroll position across the whole virtual range, every visible row sits inside the live
    /// window. Swept at an odd step so positions land on every pitch phase.
    #[test]
    fn grid_window_covers_viewport_everywhere() {
        let (vrows, vh) = (2000i64, 754.0f32);
        let virtual_h = GRID_PAD + vrows as f32 * GRID_ROW_PITCH;
        let max_scroll = virtual_h - vh;
        let mut scroll = 0.0f32;
        while scroll <= max_scroll {
            let (base, live) = grid_window(scroll, vh, vrows, GRID_MARGIN_ROWS);
            let (r0, r1) = grid_visible_rows(scroll, vh, vrows, 0).unwrap();
            assert!(
                r0 as i64 >= base && (r1 as i64) < base + live,
                "scroll {scroll}: visible {r0}..={r1} escapes window [{base}, {})",
                base + live
            );
            scroll += 37.0;
        }
    }

    /// A3e (RULINGS-A3 row 8): with the soft edge on, the rows drawn under the title bar (44 px) and under the
    /// filmstrip's band (102 px) are inside the live window with the full margin of GRID_MARGIN_ROWS beyond them, at
    /// every scroll position; with it off the window is `grid_window`'s, unchanged.
    /// FALSIFIER (run): count the window from the viewport only (`grid_window_drawn` passing `scroll, view_h`): the
    /// rows under the filmstrip's band fall outside the margin.
    #[test]
    fn the_grid_window_counts_the_rows_drawn_under_the_bars() {
        let (vrows, vh) = (2000i64, 654.0f32);
        let (top, bottom) = (44.0f32, 102.0f32);
        let max_scroll = GRID_PAD + vrows as f32 * GRID_ROW_PITCH - vh;
        let mut scroll = 0.0f32;
        while scroll <= max_scroll {
            assert_eq!(grid_window_drawn(scroll, vh, 0.0, 0.0, vrows), grid_window(scroll, vh, vrows, GRID_MARGIN_ROWS), "off: today's window");
            let (base, live) = grid_window_drawn(scroll, vh, top, bottom, vrows);
            // The first and last rows drawn: from the window's top (under the title bar) to its bottom (under the band).
            let first = (((scroll - top - GRID_PAD) / GRID_ROW_PITCH).floor() as i64).max(0);
            let last = (((scroll + vh + bottom - GRID_PAD) / GRID_ROW_PITCH).floor() as i64).min(vrows - 1);
            assert!(base <= (first - GRID_MARGIN_ROWS).max(0), "scroll {scroll}: rows from {first} drawn, window from {base}");
            assert!(base + live > (last + GRID_MARGIN_ROWS).min(vrows - 1), "scroll {scroll}: rows to {last} drawn, window to {}", base + live - 1);
            scroll += 37.0;
        }
    }

    /// Degenerate inputs: no rows / unsolved viewport → None (the caller pins + requests nothing).
    #[test]
    fn grid_visible_rows_degenerate_none() {
        assert!(grid_visible_rows(0.0, 754.0, 0, GRID_MARGIN_ROWS).is_none());
        assert!(grid_visible_rows(0.0, 0.0, 100, GRID_MARGIN_ROWS).is_none());
    }

    /// Whole-column fit, the three-column 40% exception, and unchanged wider-grid limits.
    /// Falsifier: restore the one-third-only cap; the 1100px and 980px assertions fail.
    #[test]
    fn grid_snap_width_whole_columns_and_caps() {
        assert_eq!(grid_snap_width(392.0, 1100.0), 392.0, "three columns may use up to 40% of the window");
        assert_eq!(grid_snap_width(392.0, 980.0), 392.0, "the exact 40% boundary fits");
        assert_eq!(grid_snap_width(392.0, 979.0), 264.0, "below the boundary, temporarily fit two");
        assert_eq!(grid_snap_width(520.0, 1300.0), 392.0, "four columns retain the one-third cap");
        assert_eq!(grid_snap_width(520.0, 1560.0), 520.0, "four columns fit at their original threshold");
        assert_eq!(grid_snap_width(392.0, 1200.0), 392.0, "an already-snapped 3-col width holds");
        assert_eq!(grid_snap_width(400.0, 1200.0), 392.0, "mid-drag widths snap to the nearest column");
        assert_eq!(grid_snap_width(1000.0, 1200.0), 392.0, "1200/3 = 400 caps at 3 columns");
        assert_eq!(grid_snap_width(1000.0, 2000.0), 648.0, "2000/3 ≈ 667 caps at 5 columns (648)");
        assert_eq!(grid_snap_width(100.0, 1200.0), 264.0, "the 2-column floor");
        assert_eq!(grid_snap_width(392.0, 560.0), 264.0, "min-width window: the floor beats the 1/3 cap");
    }
}
