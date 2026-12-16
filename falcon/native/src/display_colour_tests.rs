use super::*;
use crate::tests::ld;

    /// The active-display MATCH rule. Order is deliberate and total: the GDI device name is
    /// Windows' exact key, then the macOS display id, then an EXACT origin — and there is no
    /// nearest-monitor step, because a wrong answer here silently applies (and persists) another
    /// panel's colour configuration.
    ///
    /// FALSIFIERS (L28): add an "else take the primary / the first" degrade and rows 4 and 5 fail —
    /// that is verbatim the substitute-another-panel bug v0.8.104 (C6/C11) and v0.8.105 (W11)
    /// closed for auto-detect, arriving through the per-display door; make the device compare
    /// case-SENSITIVE and row 2 fails (Windows reports the same panel both ways across APIs); let an
    /// origin match win over a present device name and row 3 fails.
    #[test]
    fn the_active_display_match_is_exact_or_nothing() {
        let list = [
            ld("A", Some(r"\.\DISPLAY1"), Some((0, 0)), Some(1)),
            ld("B", Some(r"\.\DISPLAY2"), Some((3840, 0)), Some(2)),
        ];
        let hint = |d: Option<&str>, o: Option<(i32, i32)>, n: Option<u32>| support::DisplayHint {
            origin: o,
            device: d.map(str::to_string),
            native_id: n,
        };
        // 1) the ordinary Windows shape.
        assert_eq!(match_live_display(&list, &hint(Some(r"\.\DISPLAY2"), Some((3840, 0)), None)), Some(1));
        // 2) case-insensitively — the same panel comes back spelled both ways across Win32 APIs.
        assert_eq!(match_live_display(&list, &hint(Some(r"\.\display1"), None, None)), Some(0));
        // 3) a PRESENT device name is the whole answer: a stale origin must not override it.
        assert_eq!(
            match_live_display(&list, &hint(Some(r"\.\DISPLAY1"), Some((3840, 0)), None)),
            Some(0),
            "the device name is the exact key; the origin is the weaker fallback"
        );
        // 4) a device name that matches NOTHING is a refusal, not a degrade.
        assert_eq!(match_live_display(&list, &hint(Some(r"\.\DISPLAY9"), Some((0, 0)), None)), None);
        // 5) no device name → an EXACT origin, or nothing.
        assert_eq!(match_live_display(&list, &hint(None, Some((3840, 0)), None)), Some(1));
        assert_eq!(match_live_display(&list, &hint(None, Some((1, 0)), None)), None, "close is not a match");
        // 6) the macOS shape (native id), and the empty hint.
        assert_eq!(match_live_display(&list, &hint(None, None, Some(2))), Some(1));
        assert_eq!(match_live_display(&list, &hint(None, None, Some(9))), None);
        assert_eq!(match_live_display(&list, &support::DisplayHint::default()), None);
        assert_eq!(match_live_display(&[], &hint(Some(r"\.\DISPLAY1"), None, None)), None);
        // 7) an EMPTY device string is an absent one (the honest-None contract of W10).
        assert_eq!(match_live_display(&list, &hint(Some(""), Some((0, 0)), None)), Some(0));
    }

    /// The resolve CADENCE: a bounded post-show boot retry, a debounced move settle, and a topology
    /// flag that supersedes both. Pure over the two latches, so the whole schedule is one decision
    /// instead of three `if`s buried in a 700-line tick.
    ///
    /// FALSIFIERS (L28): resolve on every Moved event (drop the debounce) and row 2 fails — a drag
    /// across a monitor edge would then run a full developed-cache drop per event; make the boot
    /// retry unbounded and row 1's park assert fails, which is `QueryDisplayConfig` at 60 Hz forever
    /// on a host that can never answer; let the topology flag be ignored and row 3 fails, so an
    /// unplugged monitor would go unnoticed until the user happened to move the window.
    #[test]
    fn the_active_display_resolve_is_bounded_debounced_and_topology_driven() {
        let tries = Cell::new(3u32);
        let pending: Cell<Option<Instant>> = Cell::new(None);
        let t0 = Instant::now();
        // 1) BOOT: due every tick while retries remain (the caller decrements), then parks.
        assert!(display_resolve_due(&tries, &pending, t0, false));
        tries.set(0);
        assert!(!display_resolve_due(&tries, &pending, t0, false), "a parked boot arm asks nothing");
        // 2) MOVE: armed, then due only after the quiet window — and consumed exactly once.
        pending.set(Some(t0));
        assert!(!display_resolve_due(&tries, &pending, t0, false), "the settle has not elapsed");
        assert!(!display_resolve_due(&tries, &pending, t0 + DISPLAY_MOVE_QUIET / 2, false));
        assert!(display_resolve_due(&tries, &pending, t0 + DISPLAY_MOVE_QUIET, false));
        assert!(pending.get().is_none(), "the latch is consumed — one resolve per settle");
        assert!(!display_resolve_due(&tries, &pending, t0 + DISPLAY_MOVE_QUIET * 4, false));
        // 3) TOPOLOGY: due immediately, and it supersedes a pending move settle.
        pending.set(Some(t0 + DISPLAY_MOVE_QUIET * 10));
        assert!(display_resolve_due(&tries, &pending, t0, true));
        assert!(pending.get().is_none(), "the topology answer is fresher than the move settle");
    }

