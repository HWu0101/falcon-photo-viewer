use crate::folder_grid::step_whole_folder_thumbs;
    use super::*;

    fn img() -> slint::Image {
        slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1))
    }
    /// A tile of the photo at place `id`.
    fn tile(id: usize) -> RoiTile {
        RoiTile { format: Default::default(), timing: None, id: crate::identity::live_id(id).expect("a photo at this place"), u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0, src_long: 100, img: img(), bytes: 4, turns: 1 }
    }

    /// Round 2b (re-check T2): the folder-wide sweep empties the thumbnail cache, a loss the
    /// whole-folder feeder must hear, or a fully prepared folder would stay empty until the photo
    /// moved. FALSIFIER: drop the `losses` bump in `rotate_invalidate_all` and the feeder asks for
    /// nothing after the sweep.
    #[test]
    fn the_folder_wide_rotation_sweep_restarts_the_whole_folder_feeder() {
        let cache: RefCell<FastCache> = RefCell::new(Default::default());
        let detail: RefCell<DetailCache> = RefCell::new(Default::default());
        let order: RefCell<crate::identity::ShotQueue> = RefCell::new(crate::identity::ShotQueue::new());
        let roi_tiles: RefCell<Vec<RoiTile>> = RefCell::new(Vec::new());
        let roi_region: RefCell<Option<RegionState>> = RefCell::new(None);
        let shown: RefCell<Option<support::ShownRec>> = RefCell::new(None);
        let blur_key: RefCell<BackdropKey> = RefCell::new(BackdropKey::default());
        let film = Film::new();
        let rot = RotState::new(true);
        let (tx, rx) = channel::<support::ThumbReq>();
        let cursor = Cell::new((u64::MAX, 0, 0, 0, 0));
        for i in 0..5usize {
            film.thumbs.borrow_mut().insert(i, (img(), 0));
        }
        step_whole_folder_thumbs(2, 5, &[], &HashSet::new(), &film, &tx, 1, &rot, 5, &cursor, crate::folder_grid::WHOLE_FOLDER_PENDING_FLOOR);
        assert!(rx.try_recv().is_err(), "a prepared folder asks for nothing");
        let gen = Cell::new(0u64);
        rotate_invalidate_all(&cache, &detail, &order, &roi_tiles, &roi_region, &film, &gen, &shown, &blur_key);
        assert!(film.thumbs.borrow().is_empty(), "the sweep empties the thumbnails");
        step_whole_folder_thumbs(2, 5, &[], &HashSet::new(), &film, &tx, 1, &rot, 5, &cursor, crate::folder_grid::WHOLE_FOLDER_PENDING_FLOOR);
        let again: Vec<usize> = std::iter::from_fn(|| rx.try_recv().ok().map(|r| r.idx)).collect();
        assert_eq!(again, vec![2, 1, 3, 0, 4], "…and restarts the whole-folder feeder from the photo");
    }

    /// The eviction contract: idx's entries leave EVERY rotation-baked store; other ids survive;
    /// `shown`/`blur_key` reset so the stage re-presents and the backdrop rebuilds.
    #[test]
    fn evicts_only_the_rotated_shot_and_resets_presentation() {
        let cache: RefCell<FastCache> = RefCell::new(Default::default());
        let blur: Arc<[u8]> = Arc::from(vec![0u8; 4]);
        cache.borrow_mut().insert(3, FastEntry { rendition: Default::default(), img: img(), w: 2, h: 1, blur: blur.clone(), bw: 1, bh: 1, dim: 2048, turns: 1 });
        cache.borrow_mut().insert(4, FastEntry { rendition: Default::default(), img: img(), w: 2, h: 1, blur, bw: 1, bh: 1, dim: 2048, turns: 0 });
        let detail: RefCell<DetailCache> = RefCell::new(Default::default());
        detail.borrow_mut().insert(3, (img(), 2, 1));
        detail.borrow_mut().insert(4, (img(), 2, 1));
        let order: RefCell<crate::identity::ShotQueue> = RefCell::new([3, 4].into_iter().collect());
        let roi_tiles: RefCell<Vec<RoiTile>> = RefCell::new(vec![tile(3), tile(4)]);
        let roi_region: RefCell<Option<RegionState>> = RefCell::new(Some(RegionState {
            id: 3, u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0, src_long: 100,
        }));
        let film = Film::new();
        let thumbs = &film.thumbs;
        thumbs.borrow_mut().insert(3, (img(), 1));
        thumbs.borrow_mut().insert(4, (img(), 1));
        let shown: RefCell<Option<support::ShownRec>> = RefCell::new(Some((3, true, 4)));
        // v0.8.128 (SEL-LAG P1): a backdrop is BOTH displayed and in flight when the rotate lands
        // — the state a 180 flip (same dims ⇒ same BlurKey) must still fully invalidate.
        let k = BlurKey { scene: 3, cm: 0 };
        let blur_key: RefCell<BackdropKey> =
            RefCell::new(BackdropKey { shown: Some(k), pending: Some(k) });

        rotate_invalidate(
            3, &cache, &detail, &order, &roi_tiles, &roi_region, &film, &shown, &blur_key,
        );

        assert!(!cache.borrow().contains_key(&3) && cache.borrow().contains_key(&4));
        assert!(!detail.borrow().contains_key(&3) && detail.borrow().contains_key(&4));
        assert_eq!(order.borrow().places(), vec![4]);
        assert!(roi_tiles.borrow().iter().all(|t| crate::identity::live_position(t.id) != Some(3)));
        assert_eq!(roi_tiles.borrow().len(), 1);
        assert!(roi_region.borrow().is_none(), "the shown-region latch for idx resets");
        assert!(!thumbs.borrow().contains_key(&3) && thumbs.borrow().contains_key(&4));
        assert_eq!(film.losses.get(), 1, "a removed thumbnail is a loss the whole-folder feeder hears (round 2b)");
        assert!(shown.borrow().is_none(), "forces a re-present (a 180 flip keeps dims)");
        // v0.8.128 (SEL-LAG P1): BOTH halves. The pending one is the load-bearing addition — a 180
        // rotate leaves `BlurKey` identical, so a canvas still in flight would otherwise land, be
        // promoted, match the live key for ever, and leave the frosted glass un-rotated.
        // FALSIFIER (assert granularity): make `BackdropKey::invalidate` clear only `shown` → the
        // `"…and the one still in flight, or a 180 rotate lands stale for ever"` assert reddens.
        assert!(blur_key.borrow().shown.is_none(), "forces a backdrop rebuild");
        assert!(
            blur_key.borrow().pending.is_none(),
            "…and the one still in flight, or a 180 rotate lands stale for ever"
        );
        assert!(
            !blur_key.borrow().covers(&k),
            "a fully invalidated key covers nothing — the next tick must re-submit"
        );
    }

    /// A region latched on ANOTHER shot is untouched (only idx's rotation artifacts go).
    #[test]
    fn keeps_other_shots_region_latch() {
        let cache: RefCell<FastCache> = RefCell::new(Default::default());
        let detail: RefCell<DetailCache> = RefCell::new(Default::default());
        let order: RefCell<crate::identity::ShotQueue> = RefCell::new(crate::identity::ShotQueue::new());
        let roi_tiles: RefCell<Vec<RoiTile>> = RefCell::new(vec![tile(9)]);
        let roi_region: RefCell<Option<RegionState>> = RefCell::new(Some(RegionState {
            id: 9, u0: 0.0, v0: 0.0, u1: 1.0, v1: 1.0, src_long: 100,
        }));
        let film = Film::new();
        let shown: RefCell<Option<support::ShownRec>> = RefCell::new(Some((9, false, 4)));
        let blur_key: RefCell<BackdropKey> = RefCell::new(BackdropKey::default());
        rotate_invalidate(
            5, &cache, &detail, &order, &roi_tiles, &roi_region, &film, &shown, &blur_key,
        );
        assert!(roi_region.borrow().is_some(), "another shot's region latch survives");
        assert_eq!(roi_tiles.borrow().len(), 1, "another shot's tiles survive");
    }
