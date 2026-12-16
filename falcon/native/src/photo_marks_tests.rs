
    /// v0.8.133 (ruling 5) shipped a PREDICATE SPLIT here — two gates differing on one term, with
    /// the keyboard's keeping the Review panel. v0.8.135 (W1) is the owner's supersession of it, so
    /// this row's subject changes from "where do the two disagree" to **EVERY BULK SURFACE ARMS ON
    /// ONE GATE, AND `[Yes]` RE-VALIDATES WITH IT.**
    ///
    /// The rows the split test owned are all still here, driven through `bulk_ask_armed` — which is
    /// the shipped selector `on_bulk_rate_yes` calls, so a mutation to it reddens production and this
    /// row together. What was the DISAGREEMENT pair is now the supersession pair: a keyboard ask and
    /// an EXIF-row ask raised with the panel shut both survive to `[Yes]`. What was the AGREEMENT
    /// block is unchanged in meaning — compare, immersive and an empty set kill both.
    ///
    /// FALSIFIER (L28): give `bulk_ask_armed`'s `Keys` arm a `sel_open`-bearing predicate again and
    /// the keyboard supersession row reddens while the Actions row beside it stays green (which is
    /// exactly the asymmetry the owner rejected); drop `!compare` or `!immersive` from
    /// `bulk_actions_allowed` and the matching dormancy row reddens; make it `count > 0` alone and
    /// both dormancy rows redden.
    #[test]
    fn every_bulk_surface_arms_on_the_one_gate() {
        use crate::support::{bulk_actions_allowed, bulk_ask_armed, BulkArmSource};
        // THE SUPERSESSION, from both provenances. A `3` over a photograph with 12 selected and the
        // Review panel SHUT is a plural rating now, and the toast it raises still applies at [Yes].
        assert!(bulk_ask_armed(BulkArmSource::Keys, false, false, 12), "a keyboard ask, panel shut");
        assert!(bulk_ask_armed(BulkArmSource::Actions, false, false, 12), "…and an EXIF-row ask beside it");
        assert_eq!(
            bulk_ask_armed(BulkArmSource::Keys, false, false, 12),
            bulk_ask_armed(BulkArmSource::Actions, false, false, 12),
            "one gate: the provenance records WHO asked, it no longer decides WHETHER"
        );
        // THE DORMANCY PAIR (A-2/A-3) and the empty set — fatal on every provenance.
        for via in [BulkArmSource::Keys, BulkArmSource::Actions] {
            assert!(!bulk_ask_armed(via, false, true, 12), "{via:?}: compare — a write on photographs in neither half");
            assert!(!bulk_ask_armed(via, true, false, 12), "{via:?}: immersive — the plural surfaces are unmounted");
            assert!(!bulk_ask_armed(via, false, false, 0), "{via:?}: the selection was cleared under the card");
        }
        // …and the selector IS the gate, argument for argument — not a second copy of its terms.
        for (n, compare, immersive) in [(12, false, false), (0, false, false), (12, true, false), (12, false, true)] {
            assert_eq!(
                bulk_ask_armed(BulkArmSource::Keys, immersive, compare, n),
                bulk_actions_allowed(n, compare, immersive),
                "selector vs gate at (n {n}, compare {compare}, immersive {immersive})"
            );
        }
    }

