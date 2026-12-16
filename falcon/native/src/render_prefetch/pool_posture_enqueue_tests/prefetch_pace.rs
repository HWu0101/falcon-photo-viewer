use super::*;

#[test]
fn both_preview_windows_fill_in_proportion_to_the_cache_bar() {
    let shots: Vec<_> = (0..200).map(jpeg).collect();
    let balanced = support::mode_limits(
        support::MODE_BALANCED, support::CustomLimits::BALANCED_COPY, Some(900.0),
        64, 30.0, None, None, None,
    );
    for (c, split, target, first_ten) in [
        (100, 0.67, (40, 10), (8, 2)),
        (100, 0.30, (10, 40), (2, 8)),
        (196, 0.67, (3, 10), (2, 8)),
    ] {
        let rig = Rig::new();
        rig.split.set(split);
        let queued = rig.tick_mode(c, &shots, costly_view(), support::costly_prefetch_cap(64), false, balanced);
        assert_eq!(
            support::meter_available(rig.eff_win.get(), rig.meter_win.get(), c, shots.len()),
            Some(target),
        );
        assert_eq!(queued[0], c, "the displayed photo goes first");
        let (ahead, behind): (Vec<_>, Vec<_>) = queued[1..=10].iter().copied().partition(|&i| i > c);
        assert_eq!((ahead.len(), behind.len()), first_ten, "cache-bar target {target:?}");
        assert!(ahead.into_iter().eq(c + 1..=c + first_ten.0));
        assert!(behind.into_iter().eq((c - first_ten.1..c).rev()));
    }
}
