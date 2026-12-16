use super::*;

#[test]
fn round167_photo_click_uses_behind_priority_within_the_bar_target() {
    for (to, expected) in [(49, true), (43, true), (42, false), (51, false)] {
        let priority = PreviewPriority::default();
        priority.note_photo_click(50, to, 7);
        assert_eq!(priority.behind_first(), expected, "click from 50 to {to}");
    }
}

/// Falsifier: measure the click in folder positions while the Review list is pinned.
#[test]
fn round168_photo_click_uses_pinned_review_positions() {
    let list: Vec<_> = (0..=72).step_by(6).collect();
    let _pinned = review_pin::testing::pin(&list, 0xA5_0168);
    let priority = PreviewPriority::default();

    priority.note_photo_click(72, 42, 10);
    assert!(priority.behind_first(), "five pinned places back count as a step back");
    priority.note_photo_click(72, 6, 10);
    assert!(!priority.behind_first(), "eleven pinned places back count as a jump");
}

#[cfg(test)]
mod compare_semantics_tests {
    use crate::comparison::{HalfFrame, HalfPresent, NavKind, PinTarget, Retarget, ShowShot, compare_cull_blocked, compare_cull_target, compare_retarget, half_present, half_ready, half_says_loading, show_shot, unpinned_target};

    fn hf(gen: u64, idx: i64) -> HalfFrame {
        HalfFrame { gen, idx, w: 4000, h: 3000, detail: true, ..HalfFrame::default() }
    }

    /// v0.8.125 (C4 / design-sweep Y40) - THE PIN IS A HOLD, on every retarget path.
    ///
    /// Before this, `step_compare_feed` rebound the FOCUSED half to `current` every tick with no
    /// pin term at all, so the arrow keys, a filmstrip click, Home/End, grid Up/Down and every
    /// Selection jump walked a pinned half straight off the keeper - with its dot still filled and
    /// its border still accent - and any rating pressed afterwards landed on whatever it had
    /// drifted onto. Only the wheel honoured the pin. These rows are the whole semantic.
    ///
    /// v0.8.126 (R5 / audit N13+N21) - AND THE PIN NOW SHARES A MOVEMENT RULE WITH THE WHEEL.
    /// v0.8.125 treated every move as an ABSOLUTE assignment, so with A pinned and focused, one
    /// arrow threw the free half onto `a_idx +/- 1` from wherever it had been browsed to. Row (3)
    /// below is the row that flipped: it used to assert `Assign(1)` and its comment called that
    /// "THE FIX". The tag is what makes the two cases separable at a seam that sees only a `usize`.
    ///
    /// FALSIFIER (L28): delete the `PinTarget::NoneFree => Retarget::Refuse` arm and the
    /// both-pinned rows return an assignment - which is the bug: navigation moves a held half.
    /// Delete the `Only(h) if h == focus` arm and rows (4) turn into `Step`, which would double the
    /// delta on the free focused half (its own index PLUS the delta already in `cur`). Make the
    /// `Only(h)` arm ignore `kind` and row (3a) collapses onto row (3b) - the teleport, restored.
    /// Delete the `cur == focused_idx` early-out and the ENTRY row fails: entering compare would
    /// immediately retarget the free half onto the pinned half's own shot, collapsing A and B onto
    /// one photo (the skeptic's A==B note).
    #[test]
    fn the_pin_is_a_hold_on_every_current_to_half_path() {
        use NavKind::{Absolute, Relative};
        // the shared pin predicate, which `on_compare_browse`'s applier also reads
        assert_eq!(unpinned_target(false, false), PinTarget::Both);
        assert_eq!(unpinned_target(true, false), PinTarget::Only(1));
        assert_eq!(unpinned_target(false, true), PinTarget::Only(0));
        assert_eq!(unpinned_target(true, true), PinTarget::NoneFree);

        // (1) THE ENTRY STATE. `c` opens compare with A = the shot you were on, B = the next, A
        //     pinned, focus A - and `current` == A. Nothing was asked for, so nothing moves.
        assert_eq!(compare_retarget(true, false, 0, 10, 10, 11, Relative, 400), Retarget::Idle);
        // ...and the same for the Selection drag entry, which pins BOTH and focuses the dropped half.
        assert_eq!(compare_retarget(true, true, 1, 30, 31, 30, Absolute, 400), Retarget::Idle);

        // (2) NEITHER PINNED: the focused half takes the move. `cur` is already its own index +/-
        //     the delta, so an assignment IS a step from its own position - both tags agree.
        assert_eq!(compare_retarget(false, false, 0, 11, 10, 20, Relative, 400), Retarget::Assign(0));
        assert_eq!(compare_retarget(false, false, 1, 21, 10, 20, Absolute, 400), Retarget::Assign(1));

        // (3) THE C4 CASE: focus is on the PINNED half and the other is free.
        //  (3a) v0.8.126 - a RELATIVE step (the arrow keys) moves the free half from ITS OWN
        //       index by the delta. A pinned at 10, B browsed out to 300, one arrow -> 301.
        //       v0.8.125 asserted `Assign(1)` here, i.e. B teleported to 11.
        assert_eq!(
            compare_retarget(true, false, 0, 11, 10, 300, Relative, 400),
            Retarget::Step(1, 301),
            "the free half steps from where the photographer left it - the wheel's own rule"
        );
        assert_eq!(
            compare_retarget(false, true, 1, 19, 300, 20, Relative, 400),
            Retarget::Step(0, 299),
            "and backwards, on the mirror pin"
        );
        //       a held key can advance `current` up to FOUR times in one tick (the scrub loop's
        //       own bound), and the delta carries all of it - which is exactly why no
        //       delta-MAGNITUDE heuristic could have classified these moves.
        assert_eq!(compare_retarget(true, false, 0, 14, 10, 300, Relative, 400), Retarget::Step(1, 304));
        //       ...and the step clamps at the folder ends rather than wrapping or panicking.
        assert_eq!(compare_retarget(true, false, 0, 11, 10, 399, Relative, 400), Retarget::Step(1, 399));
        assert_eq!(compare_retarget(true, false, 0, 9, 10, 0, Relative, 400), Retarget::Step(1, 0));
        //  (3b) an ABSOLUTE jump NAMED its destination, so the free half goes there. This is the
        //       v0.8.125 behaviour, kept for exactly the invokers it is right for.
        assert_eq!(compare_retarget(true, false, 0, 250, 10, 300, Absolute, 400), Retarget::Assign(1));

        // (4) The focused half is the FREE one and the other is held: it moves, focus unchanged -
        //     and it must ASSIGN, not step, or the delta would be applied twice.
        assert_eq!(compare_retarget(true, false, 1, 21, 10, 20, Relative, 400), Retarget::Assign(1));
        assert_eq!(compare_retarget(false, true, 0, 11, 10, 20, Relative, 400), Retarget::Assign(0));

        // (5) BOTH HELD: refused - the audible-refusal grammar, not a silent walk-through.
        assert_eq!(compare_retarget(true, true, 0, 11, 10, 20, Relative, 400), Retarget::Refuse);
        assert_eq!(compare_retarget(true, true, 1, 21, 10, 20, Absolute, 400), Retarget::Refuse);

        // (6) A == B (both halves showing one shot) plus both pins is REFUSED, not deadlocked:
        //     the refusal is recoverable by unpinning, which is what the C3 seg + caption teach.
        assert_eq!(compare_retarget(true, true, 0, 7, 5, 5, Relative, 400), Retarget::Refuse);
        //     ...and with one pin released the same state navigates again immediately.
        assert_eq!(compare_retarget(true, false, 0, 7, 5, 5, Relative, 400), Retarget::Step(1, 7));

        // (7) v0.8.126 (R5) - THE INVOKER ROLL-CALL. Every `current` writer in the app, and the
        //     tag it owes this helper. `Absolute` is the DEFAULT and the helper resets to it, so a
        //     writer that forgets degrades to the v0.8.125 choke-point behaviour - never to a
        //     silently wrong step. This row is the enumeration; the wiring is asserted in the rig
        //     row `the_compare_retarget_step_is_wired_to_the_real_invokers`.
        //
        //       RELATIVE (a step from wherever you are):
        //         navigation.rs `on_navigate`         - the arrow keys, tap AND auto-repeat
        //         navigation.rs `step_scrub_advance`  - the held-key scrub (1..4 per tick)
        //         navigation.rs `step_wheel_advance`  - the single view's wheel notches
        //         frame_control.rs FALCON_DEBUG_STEP  - the dev hook that reproduces the arrow tap
        //       ABSOLUTE (a named destination):
        //         navigation.rs `prime_jump`          - filmstrip click, sel_jump (Home/End, the grid
        //                                               rows, the Selection tiles, Resume), the dev
        //                                               FALCON_DEBUG_JUMP, and undo/redo's re-show
        //         comparison.rs `on_compare_set_active` - the swap key / a click on a half
        //         comparison.rs `on_sel_to_compare`   - the drag/menu drop onto a zone
        //         comparison.rs `on_toggle_compare`   - the exit, which returns to the focused half
        //         comparison.rs `step_compare_browse_advance` - the compare wheel's own applier
        //         comparison::scan_reset_command      - a folder swap (resets the tag outright)
        assert_eq!(NavKind::default(), Absolute, "a forgotten tag must degrade to the safe arm");
    }

    /// v0.8.125 (C1 / design-sweep O1) - THE `HalfPresent` MATRIX.
    ///
    /// v0.8.126 (audit N31): RENAMED. The old title promised "a compare half never wears another
    /// shot's name", but the body is six calls on an enum and never touches a name, a rating or a
    /// flag - and production still writes the label block OUTSIDE the presentation match, so the
    /// invariant the title named was covered by no assertion at all. The invariant itself is now
    /// pinned where it is actually delivered, in the rig row
    /// `a_cleared_compare_half_shows_no_pixels_and_says_so`.
    ///
    /// The miss path had no else-branch: no frame => keep the previous shot's texture AND its
    /// aspect, while the name / rating / flag block wrote the NEW shot's values every tick. So the
    /// right half showed shot 40 under "IMG_0047" with 47's rating digit beside it.
    ///
    /// FALSIFIER (L28): delete the `Clear` arm (i.e. let the miss fall through to `Hold`) and rows
    /// (3) and (4) fail - a half would report itself READY while showing another photograph, which
    /// is both the visual lie and the cull-gate hole. Drop the `shown_idx == want` test from `Hold`
    /// and row (2) fails: a shot whose frame has been evicted since it was presented would blank
    /// and re-blank forever while its own pixels were on screen. Drop the GENERATION term and row
    /// (6) fails - the previous folder's pixels would be held under this folder's labels.
    #[test]
    fn the_half_present_matrix_holds_only_this_folders_own_pixels() {
        const G: u64 = 7; // "this folder"

        // (1) the ordinary landing: a frame for the wanted index -> present it, ready.
        let p = half_present(false, true, u64::MAX, -1, 7, G);
        assert_eq!(p, HalfPresent::Frame);
        assert!(half_ready(p));

        // (2) no new frame, but THESE pixels are already this shot's (its frame was evicted after
        //     it was presented) -> HOLD them. They are the right photograph.
        let p = half_present(false, false, G, 7, 7, G);
        assert_eq!(p, HalfPresent::Hold);
        assert!(half_ready(p));

        // (3) THE BUG'S STATE: the index moved on and no frame has landed - the pixels belong to
        //     another shot. Clear them, and the labels beside them may NOT be believed.
        let p = half_present(false, false, G, 40, 47, G);
        assert_eq!(p, HalfPresent::Clear);
        assert!(!half_ready(p), "the cull gate must refuse here - this is O1's rating misfire");

        // (4) ...including the first paint of a half that has never shown anything.
        let p = half_present(false, false, u64::MAX, -1, 0, G);
        assert_eq!(p, HalfPresent::Clear);
        assert!(!half_ready(p));

        // (5) an undecodable source: the placeholder glyph DOES describe this shot, so rejecting a
        //     corrupt file stays legitimate - the single view's own rule, unchanged.
        let p = half_present(true, false, G, 40, 47, G);
        assert_eq!(p, HalfPresent::Unsupported);
        assert!(half_ready(p), "rejecting a corrupt file is a legitimate cull");

        // (6) v0.8.126 (R2 / audit N1+N14) THE FOLDER BOUNDARY. Same index, PREVIOUS scan's
        //     pixels: cull a shot (or re-sort, or swap folders), re-enter compare on an index the
        //     stale record happens to match, and v0.8.125 read `Hold` - the old folder's texture
        //     stayed on screen with no pill and no scrim, and the cull gate certified it.
        let p = half_present(false, false, G - 1, 41, 41, G);
        assert_eq!(p, HalfPresent::Clear, "another folder's #41 is not this folder's #41");
        assert!(!half_ready(p));

        // and the default record claims nothing at all, under any generation.
        assert_eq!(HalfFrame::default().idx, -1);
        assert_eq!(HalfFrame::default().gen, u64::MAX);
        assert!(!HalfFrame::default().detail);
        assert_eq!(half_present(false, false, HalfFrame::default().gen, HalfFrame::default().idx, 0, 0), HalfPresent::Clear);
    }

    /// v0.8.126 (R1 / audit N12 [RED]) - A CULL KEY EDITS THE HALF YOU ARE LOOKING AT.
    ///
    /// v0.8.125's gate asked the FOCUSED HALF whether its pixels had caught up, and the mutators
    /// then wrote `*current.borrow()`. Those were the same number only while `step_compare_feed`
    /// re-synced `current` onto the focused half every tick - and C4 had just moved that sync to
    /// the TOP of the tick, above two more `current` writers and above every event handler that
    /// fires between ticks. So `x` during a held browse wrote MARK_REJECT to a shot displayed in
    /// neither half, with the round's own new gate certifying the press as safe.
    ///
    /// FALSIFIER (L28): make `compare_cull_target` return `b_idx` for focus 0 and the focus rows
    /// invert. Drop the `hf.gen != gen_now` term and the folder-boundary row passes a stale
    /// record. Drop `hf.idx != want` and the loading row stops refusing - O1, restored. And note
    /// what a PURE row cannot see: that production actually resolves its write through this
    /// helper. That is the false-coverage hole the v0.8.125 batch fell into, and it is closed by
    /// the rig row `the_compare_cull_target_is_the_focused_half_not_current`.
    #[test]
    fn the_compare_cull_key_edits_the_focused_half_and_nothing_else() {
        const G: u64 = 3;
        // the target is the FOCUSED half's index. No `current` parameter exists to disagree with.
        assert_eq!(compare_cull_target(0, 100, 120), 100);
        assert_eq!(compare_cull_target(1, 100, 120), 120);

        // both halves landed on their own shots -> the key lands, on the focused one.
        assert!(!compare_cull_blocked(0, 100, 120, hf(G, 100), hf(G, 120), G));
        assert!(!compare_cull_blocked(1, 100, 120, hf(G, 100), hf(G, 120), G));

        // THE N12 STATE: B is focused and landed at 120 while a held arrow has run `current` on to
        // 121. The gate passes (B really is showing #120) and the write goes to #120 - the shot
        // under the accent border - because there is no longer a second index to go to.
        assert!(!compare_cull_blocked(1, 100, 120, hf(G, 100), hf(G, 120), G));
        assert_eq!(compare_cull_target(1, 100, 120), 120);

        // the focused half is still catching up -> refuse. The OTHER half being ready is
        // irrelevant, which is the C1 property.
        assert!(compare_cull_blocked(1, 100, 120, hf(G, 100), hf(G, 119), G));
        assert!(compare_cull_blocked(0, 100, 120, hf(G, 99), hf(G, 120), G));
        // ...and a half that has never presented anything.
        assert!(compare_cull_blocked(0, 100, 120, HalfFrame::default(), hf(G, 120), G));

        // v0.8.126 (R2): the folder boundary. Same index, previous scan.
        assert!(compare_cull_blocked(1, 100, 120, hf(G, 100), hf(G - 1, 120), G));
    }

    /// v0.8.126 (R8 [VD] / audit N17) - "SHOW ME THE RESULT" IS NOT NAVIGATION.
    ///
    /// Cull undo/redo and next-unrated mutate and THEN jump so the change is visible. In compare
    /// with both halves pinned, C4's choke point refused that jump and explained it with a sentence
    /// about pins: the undo applied, nothing on screen changed, and the feedback was about
    /// something else entirely. The 1.5 s rate limit made the second Ctrl+Z fully silent, so a
    /// photographer could walk the undo stack with no signal at all.
    ///
    /// FALSIFIER (L28): drop the `idx == focused_idx` arm and an undo of the shot already under the
    /// accent border pointlessly re-jumps. Drop the `Focus(other)` arm and the same undo BREAKS a
    /// pin to show a photograph that was already on screen - the cost the skeptics rejected the
    /// unpin-everything ruling over. Return `Jump` instead of `Held` and the invisible undo returns.
    #[test]
    fn a_show_me_this_shot_action_prefers_focus_over_breaking_a_pin() {
        // single view: always just jump.
        assert_eq!(show_shot(false, true, true, 0, 5, 10, 20), ShowShot::Jump);
        // it IS the focused half - there is nothing to do.
        assert_eq!(show_shot(true, true, true, 0, 10, 10, 20), ShowShot::Shown);
        assert_eq!(show_shot(true, true, true, 1, 20, 10, 20), ShowShot::Shown);
        // it is the OTHER half: move the accent border, break no pin.
        assert_eq!(show_shot(true, true, true, 0, 20, 10, 20), ShowShot::Focus(1));
        assert_eq!(show_shot(true, true, true, 1, 10, 10, 20), ShowShot::Focus(0));
        // a half is free -> the ordinary primed jump shows it there.
        assert_eq!(show_shot(true, true, false, 0, 55, 10, 20), ShowShot::Jump);
        assert_eq!(show_shot(true, false, false, 1, 55, 10, 20), ShowShot::Jump);
        // both held and neither is showing it: the caller decides what its verb owes the user.
        assert_eq!(show_shot(true, true, true, 0, 55, 10, 20), ShowShot::Held);
        assert_eq!(show_shot(true, true, true, 1, 55, 10, 20), ShowShot::Held);
    }

    /// v1.0.0-rc (FIX 2026-09-07, round X2 / F3) — **A LOADING WORD NEEDS SOMETHING IN FLIGHT.**
    ///
    /// The pure half of F3. `half_ready` answers "are the pixels this half's" — a question about
    /// what is PRESENT — and the pill was derived from it alone, so a half whose only producer had
    /// latched a failure said "Loading…" for ever with nothing coming. The failure term is what
    /// separates "no frame yet" from "no frame ever"; the `Unsupported` and `Hold` rows below are
    /// what stop the fix from muting a half that IS still being served.
    ///
    /// FALSIFIER (L28), RUN: drop the `&& !failed` term from `half_says_loading` and the second
    /// assert reddens at `a half whose only producer has given up is not loading`.
    #[test]
    fn the_loading_word_needs_something_in_flight() {
        use HalfPresent::{Clear, Frame, Hold, Unsupported};
        // NOTHING FAILED — byte-for-byte the pre-round answer, which is what keeps every older
        // compare row measuring its own subject.
        assert!(half_says_loading(Clear, false), "no pixels for this shot yet: it is loading");
        assert!(!half_says_loading(Frame, false));
        assert!(!half_says_loading(Hold, false));
        assert!(!half_says_loading(Unsupported, false));

        // THE FIX: a half whose producers have given up is not waiting for anything.
        assert!(
            !half_says_loading(Clear, true),
            "a half whose only producer has given up is not loading"
        );
        // …and a failure latch cannot make a half that HAS its picture start claiming anything
        // different: those three arms were already false and stay false.
        assert!(!half_says_loading(Frame, true));
        assert!(!half_says_loading(Hold, true));
        assert!(!half_says_loading(Unsupported, true));
    }

}

#[cfg(test)]
mod zoom_decode_tests {
    use crate::roi::{zoom_decode_due, zoom_stillness};
    use super::*;

    /// One zoomed browse, simulated tick by tick (16 ms) the way `roi_single_request` behaves: zoomed
    /// on photo 0 long ago (its piece is there, so a decode of `decode_ms` has completed this
    /// session), then `steps` photos `step_ms` apart, stopping on the last. A photo's source size
    /// arrives one tick after it becomes current (the dims worker); one decode runs at a time
    /// (`roi_busy`) and takes `decode_ms`; a photo with its piece needs nothing. Returns the photos
    /// whose whole-source decode was started, in order, and how long the photo stopped on waited from
    /// the moment it was stepped onto until its piece landed.
    fn simulate(due: &dyn Fn(Instant, Instant, Instant, u32) -> bool, steps: usize, step_ms: u64, decode_ms: u64) -> (Vec<usize>, u64) {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let start = 10_000u64; // the zoom settled at t0, ten seconds before the first step
        let plan: Vec<(u64, usize)> = (1..=steps).map(|p| (start + (p as u64 - 1) * step_ms, p)).collect();
        let (mut current, mut last_motion, mut last_decode) = (0usize, at(0), decode_ms as u32);
        let (mut dims, mut covered): (HashSet<usize>, HashSet<usize>) = ([0].into(), [0].into());
        let (mut busy, mut started, mut landed_at) = (None::<(usize, u64)>, Vec::new(), None::<u64>);
        let mut t = start;
        while t < start + 20_000 {
            if let Some(&(_, p)) = plan.iter().rev().find(|(ms, _)| *ms <= t) {
                if p != current {
                    current = p;
                    last_motion = at(t); // step_bookkeeping stamps a change of photo
                    if p == steps {
                        landed_at = Some(t);
                    }
                }
            }
            if let Some((p, end)) = busy {
                if t >= end {
                    covered.insert(p);
                    busy = None;
                    last_decode = decode_ms as u32;
                    if p == steps {
                        return (started, end - landed_at.unwrap());
                    }
                }
            }
            if !covered.contains(&current) && dims.contains(&current) && busy.is_none() && due(at(t), at(0), last_motion, last_decode) {
                busy = Some((current, t + decode_ms));
                started.push(current);
            }
            dims.insert(current); // known by the next tick
            t += 16;
        }
        panic!("the photo stopped on never sharpened");
    }

    /// Fix round 2 (`CS-77`, final rule): stepping while zoomed with zoom pieces in use, before (the
    /// view's settle only) and after (`zoom_decode_due`), for the three kinds of stepping — a quick run
    /// (three steps 50 ms apart), one step after a pause, and slow taps (three steps 250 ms apart) —
    /// printed as the table the commit and RECORD.md carry. Asserted: at 300 ms and below, after equals
    /// before on every kind; at 600 ms and above the quick run decodes only the photo stopped on and
    /// is faster; a single step costs at most 150 ms more than before and at most a quarter of D.
    /// Also: a pan on a photo already stopped on re-crops after the view's own 70 ms, and there is no
    /// wait before a decode has completed.
    #[test]
    fn a_zoom_decode_starts_only_for_the_photo_stopped_on() {
        let before = |now: Instant, settle: Instant, _lm: Instant, _d: u32| {
            now.duration_since(settle) >= Duration::from_millis(ROI_SETTLE_MS)
        };
        // 40 ms ≈ an nvJPEG decode; 205 ms = a 45 MP JPEG on this PC's CPU (release build, measured
        // 11 November); 450-1500 ms = slower CPUs (the scan's laptop range is 0.5-1.5 s).
        let rows: [(&str, usize, u64, u64); 12] = [
            ("quick run", 3, 50, 40), ("quick run", 3, 50, 205), ("quick run", 3, 50, 300), ("quick run", 3, 50, 450),
            ("quick run", 3, 50, 600), ("quick run", 3, 50, 1000), ("quick run", 3, 50, 1500),
            ("one step", 1, 0, 205), ("one step", 1, 0, 450), ("one step", 1, 0, 600), ("one step", 1, 0, 1000),
            ("slow taps", 3, 250, 1000),
        ];
        println!("| stepping | decode | wait | before: decoded · photo stopped on | after: decoded · photo stopped on |");
        for (kind, steps, step, d) in rows {
            let (old_started, old_wait) = simulate(&before, steps, step, d);
            let (new_started, new_wait) = simulate(&zoom_decode_due, steps, step, d);
            println!(
                "| {kind} | {d} ms | {} ms | photos {old_started:?} · {old_wait} ms | photos {new_started:?} · {new_wait} ms |",
                zoom_stillness(d as u32).as_millis()
            );
            assert_eq!(new_started.last(), Some(&steps), "{kind} {d}: the photo stopped on is decoded");
            if d <= 300 {
                assert_eq!((&new_started, new_wait), (&old_started, old_wait), "{kind} {d}: exactly as before");
            }
            if kind == "quick run" && d >= 600 {
                assert_eq!(new_started, vec![steps], "{kind} {d}: only the photo stopped on");
                assert!(new_wait < old_wait, "{kind} {d}: sooner ({new_wait} < {old_wait} ms)");
            }
            if kind == "one step" {
                let extra = new_wait.saturating_sub(old_wait);
                assert!(extra <= 150 && extra <= d / 4, "{kind} {d}: costs {extra} ms more (at most 150 and D/4)");
            }
        }
        let t0 = Instant::now();
        let ms = |m: u64| t0 + Duration::from_millis(m);
        assert!(zoom_decode_due(ms(10_070), ms(10_000), ms(0), 1000), "a pan on a photo stopped on long ago: 70 ms, as before");
        assert!(!zoom_decode_due(ms(10_060), ms(10_000), ms(0), 1000), "…not sooner");
        assert_eq!(zoom_stillness(0), Duration::ZERO, "no decode completed yet: no wait");
        assert_eq!(zoom_stillness(300), Duration::ZERO, "up to 300 ms: no wait");
        assert_eq!(zoom_stillness(450), Duration::from_millis(75), "a ramp, no cliff");
        assert_eq!(zoom_stillness(600), Duration::from_millis(150));
        assert_eq!(zoom_stillness(5000), Duration::from_millis(150));
    }
}

#[cfg(test)]
mod hold_wheel_tests {
    use super::*;

    /// v0.9.8 (Mac fix, issue 3) — RE-POINTED AT THE v1.0 MERGE FOLD (F1-4). A held arrow key OWNS
    /// navigation: pending wheel steps are dropped while it is down, so the trackpad's
    /// inertial/resting-finger scroll can't fight the held-key scrub over `current`. No key held → the
    /// bank rides through untouched (the wheel-only browse, and every Windows path, unchanged).
    ///
    /// WHAT CHANGED AT THE MERGE, and why this module still exists: the rule used to be
    /// `wheel_accum_with_hold`, a tick-level zeroing of the bank one line ABOVE `step_wheel_advance`.
    /// That spelling could not be seen by `wheel_step_decision`, so the v0.8.175 invariant ("no wheel
    /// notch is ever silently eaten") was false on macOS and nothing said so. The rule is now the
    /// `held` ladder row, and this module pins the SAME two facts against the decision itself — the
    /// drop, and the untouched no-hold path — in the direction the mac tester's report is written in.
    ///
    /// FALSIFIER (L28): delete the `held` row and the first four asserts red; make it return `Bank`
    /// instead of `DropExcess` and the first two red (a banked notch replays the fight on release).
    #[test]
    fn held_key_drops_pending_wheel_steps() {
        use WheelStep::*;
        // key held (either direction is the same fact to the decision) → the pending steps are
        // discarded, and a SOLE discarded notch reaches `wheel_notch_dropped_line` at the caller.
        for pending in [1u32, 5] {
            assert_eq!(
                wheel_step_decision(true, false, true, true, pending, false, true),
                DropExcess(support::WheelDrop::Held)
            );
            assert_eq!(
                wheel_step_decision(true, true, false, true, pending, true, false),
                DropExcess(support::WheelDrop::Held)
            );
        }
        // no key held → byte-identical to the pre-merge answers (the rows the main table pins).
        assert_eq!(wheel_step_decision(false, false, true, true, 5, false, true), AdvanceSharp);
        assert_eq!(wheel_step_decision(false, true, false, true, 1, true, false), AdvanceProxy);
        assert_eq!(wheel_step_decision(false, true, true, true, 0, false, true), Bank);
    }
}


/// v1.0.0-rc TAIL 3 (verifier R2) — **THE ZOOM CHIP MAY NOT SPEAK FOR A PASSENGER SHOT.**
///
/// v0.8.119 (O33) established the rule: when the header probe cannot say how big the source is, the
/// chip claims NOTHING rather than measuring the RAW's ~1600 px embedded preview as though it were
/// the photograph. The passenger re-opened it — `step_zoom_pct` was fed `s.jpg.is_some()`, which is
/// `true` for a shot whose picture is the RAW, so with `source_dimensions` correctly answering
/// `None` the chip fell through to the presented texture and lit "Focus 1:1" over a preview that is
/// nowhere near 1:1.
///
/// The decision is extracted as `zoom_pct_valid` precisely so it can be driven: the row feeds
/// the two shots' `has_jpg` values, which is what the call site now passes.
///
/// L28 — REDDENED BY: feeding `jpg.is_some()` instead of `has_jpg` at the call site (the passenger
/// line below reads `left true right false`), or by dropping the `frame_is_source` term (the
/// capped-develop line reddens).
#[test]
fn a_passenger_shot_never_lets_the_zoom_chip_claim_a_source_width() {
    // A passenger shot: the probe knows nothing (`src_known` false) and the picture is the RAW, so
    // `has_finished` is `has_jpg` = false. The chip must stay silent — O33's whole point.
    assert!(
        !zoom_pct_valid(false, false, true, true),
        "a passenger is RAW-only for the chip: it must claim nothing"
    );
    // The same shot once its header IS known would be entitled to speak — so the row is about the
    // has_finished term and not about a chip that never speaks.
    assert!(zoom_pct_valid(true, false, true, true));
    // A genuine finished picture whose probe has not landed yet: the pre-round behaviour, kept.
    assert!(zoom_pct_valid(false, true, true, true));
    // …but only while the frame on screen really is the source (a capped develop is not).
    assert!(!zoom_pct_valid(false, true, true, false));
    assert!(!zoom_pct_valid(false, true, false, true), "…and only once the photo is ready");

    // …AND THE CHOICE OF INPUT IS THE BUG. On a passenger shot the two candidate arguments give
    // OPPOSITE answers, which is why R2 shipped: `jpg.is_some()` is true (the file is there) while
    // `has_jpg` is false (it is not the picture). Pinning the pair here means a future edit that
    // collapses the two fields back into one cannot pass this row.
    let passenger = Shot {
        id: 0,
        name: "IMG_1".into(),
        has_raw: true,
        has_jpg: false,
        raw: Some(std::path::PathBuf::from("C:/f/IMG_1.CR3")),
        jpg: Some(std::path::PathBuf::from("C:/f/IMG_1.jpg")),
        kind: SrcKind::Jpeg,
        cloud_placeholder: false,
        sniffed: Some(SrcKind::Unsupported),
    };
    assert!(passenger.jpg.is_some() && !passenger.has_jpg, "the two fields must not be the same fact");
    assert!(
        !zoom_pct_valid(false, passenger.has_jpg, true, true),
        "what the call site now passes: the chip stays silent"
    );
    assert!(
        zoom_pct_valid(false, passenger.jpg.is_some(), true, true),
        "what it used to pass: the chip spoke, and that was O33 re-opened"
    );
}

mod scrub_wait_tests {
    use super::*;

    fn shot(id: usize, unsupported: bool) -> Shot {
        Shot {
            id,
            name: format!("IMG_{id:04}"),
            has_raw: false,
            has_jpg: !unsupported,
            raw: None,
            jpg: if unsupported { None } else { Some(std::path::PathBuf::from("C:/f/a.jpg")) },
            kind: if unsupported { SrcKind::Unsupported } else { SrcKind::Jpeg },
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    // A sharp step already due must keep asking for its frame. Waiting must not
    // build a backlog of steps to spend when several frames arrive together.
    fn sharp_step_after_miss(wheel: bool, fps: f32) {
        let app = crate::test_rig::window(1000., 700.);
        app.set_zoom(2.);
        app.set_zoom_always_sharp(true);
        app.set_scrub_fps(fps);
        app.set_scrub_wait_cache(false);
        let shots: Vec<_> = (0..6).map(|i| shot(i, false)).collect();
        let detail = crate::detail::DetailTier::new();
        let fast = FastTier::new();
        let film = crate::film::Film::new();
        let current = RefCell::new(0);
        let t0 = Instant::now();
        let clock = RefCell::new(t0);
        let pace = RefCell::new(support::DetailPace::default());
        let rate = Cell::new(fps);
        let notches = Cell::new(6);
        let kind = Cell::new(crate::comparison::NavKind::Relative);
        let step = |now| {
            let input = RefCell::new(now);
            let motion = RefCell::new(now);
            if wheel {
                step_wheel_advance(&app, now, shots.len(), &notches, &input, &clock, &motion,
                    &current, &shots, &detail.cache, &detail.failed, &rate, &pace, 0,
                    &film.thumbs, &fast.cache, &film.failed, &fast.failed, &film.cloud_skipped,
                    &kind, 0, support::EfficiencyLimits::RELEASED,
                    WheelToast { counts_unread: &Cell::new(false), left: &Cell::new(0), at: &Cell::new(None) })
            } else {
                step_scrub_advance(&app, now, shots.len(), 0, &RefCell::new(1), &RefCell::new(true),
                    &input, &clock, &motion, &current, &shots, &film.thumbs, &fast.cache,
                    &film.failed, &fast.failed, &film.cloud_skipped, &detail.cache, &detail.failed,
                    &rate, &pace, &kind, None, support::EfficiencyLimits::RELEASED)
            }
        };
        let interval = Duration::from_millis((1000. / fps) as u64);
        let due = t0 + interval;
        assert_eq!(step(due), Some(1));
        assert_eq!(step(due + Duration::from_millis(1)), Some(1), "the due photo is still awaited");
        for i in 1..6 {
            detail.cache.borrow_mut().insert(i, (slint::Image::default(), 1, 1));
        }
        let landed = due + interval + Duration::from_millis(16);
        assert_eq!(step(landed), None);
        assert_eq!(*current.borrow(), 1, "the next tick shows the sharp photo");
        step(landed + Duration::from_millis(1));
        assert_eq!(*current.borrow(), 1, "the next photo still owes its own interval");
    }

    #[test]
    fn sharp_wheel_keeps_one_due_step_on_a_miss() {
        for fps in [17., 2.] { sharp_step_after_miss(true, fps); }
    }

    #[test]
    fn sharp_key_keeps_one_due_step_on_a_miss() {
        for fps in [17., 2.] { sharp_step_after_miss(false, fps); }
    }

    /// v0.8.125 (C7, owner report) — ONE BAR, BOTH GESTURES, AND IT IS THE PREVIEW.
    ///
    /// The owner: "the arrow key and mouse behavior mismatch — either on or off mouse wheel ignores
    /// full res load and scrubs fast on blurry previews, but arrow key is affected by the toggle."
    /// The gate lived only on the held-key path, and it waited on the FAST tier — a bar calibrated
    /// on JPEG (~10–14 f/s, imperceptible) that on HEIC is a ~1 s decode per shot, so the arrow key
    /// paced at about one photo per second while the wheel flew.
    ///
    /// This pins the PREDICATE both loops now share. The step-level rows — that each loop actually
    /// consults it — live in `tipgeom_tests::keys_compare` (they need a window).
    ///
    /// FALSIFIER (L28): drop the `thumbs.contains_key` arm and row (2) reds — nothing short of a
    /// fast frame would ever satisfy the gate again, which is the v0.8.124 pacing. Drop either
    /// failure-latch arm and its row reds: the browse would HANG for ever at the shot before an
    /// undecodable neighbour, with no escape. Drop `next == cur` and row (5) reds — the folder edge
    /// would block itself.
    /// v0.8.126 (R6d): ...and the bar is thumb OR a CACHED FAST frame, a permissive OR. The
    /// promise is "never land on a blank photo", and a fast frame is not blank - so a shot whose
    /// proxy is already on the GPU while the S1 thumb lane has not reached it must not block.
    #[test]
    fn the_wait_gate_bar_is_a_showable_frame_not_the_decode() {
        let shots = vec![shot(0, false), shot(1, false), shot(2, false), shot(3, true)];
        let thumbs: RefCell<ThumbCache> = RefCell::new(ThumbCache::new());
        let fastc: RefCell<FastCache> = RefCell::new(Default::default());
        let tfail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
        let ffail: Mutex<HashSet<(u64, usize)>> = Mutex::new(HashSet::new());
        let tcloud: support::CloudNotes = Mutex::new(HashSet::new());
        let gen = 3u64;

        // (1) nothing in hand for the next shot -> the gate holds. This is the promise: never
        //     advance onto a photo with nothing to show.
        assert!(!scrub_wait_ready(1, 0, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));

        // (2) THE FIX: a cached THUMBNAIL is enough. It is what the S1 lane fills at folder open,
        //     and it is cheap on every format - including the HEIC lane where the fast tier is a
        //     full HEVC decode and this gate used to pace the browse to it.
        thumbs.borrow_mut().insert(
            1,
            (slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)), 0u64),
        );
        assert!(scrub_wait_ready(1, 0, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));

        // (2b) v0.8.126 (R6d): ...and so is a cached FAST frame with no thumb behind it yet.
        assert!(!scrub_wait_ready(2, 1, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));
        fastc.borrow_mut().insert(
            2,
            FastEntry {
                rendition: Default::default(),
                img: slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)),
                w: 1,
                h: 1,
                blur: Arc::from(vec![0u8; 4].into_boxed_slice()),
                bw: 1,
                bh: 1,
                dim: 1,
                turns: 0,
            },
        );
        assert!(
            scrub_wait_ready(2, 1, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud),
            "a showable frame never blocks - the bar is thumb OR fast"
        );
        fastc.borrow_mut().clear();

        // (3) never-hang: a recognised-but-undecodable source reads ready (it shows its placeholder).
        assert!(scrub_wait_ready(3, 2, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));

        // (4) never-hang: a shot whose THUMB decode failed, and one whose FAST decode failed.
        assert!(!scrub_wait_ready(2, 1, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));
        tfail.lock().unwrap().insert((gen, 2));
        assert!(scrub_wait_ready(2, 1, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));
        tfail.lock().unwrap().clear();
        ffail.lock().unwrap().insert((gen, 2));
        assert!(scrub_wait_ready(2, 1, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));

        // ...and both latches are (gen, idx)-keyed, so a folder swap does not inherit the escape.
        assert!(!scrub_wait_ready(2, 1, gen + 1, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));

        // (4b) 2026-10-28 (the cloud-only round, owner answer 7): never-hang — a shot whose thumbnail
        //     file was found only in the cloud this folder steps on (it will never get a thumbnail);
        //     another folder's note does not. FALSIFIER (L28): drop the notes term and this reds.
        ffail.lock().unwrap().clear();
        assert!(!scrub_wait_ready(2, 1, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));
        tcloud.lock().unwrap().insert((gen - 1, 2, support::CloudFile::Finished));
        assert!(!scrub_wait_ready(2, 1, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud), "another folder's note");
        tcloud.lock().unwrap().insert((gen, 2, support::CloudFile::Finished));
        assert!(scrub_wait_ready(2, 1, gen, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud), "a cloud-only next photo is stepped onto");
        tcloud.lock().unwrap().clear();
        ffail.lock().unwrap().insert((gen, 2));

        // (5) the folder edge (`next == cur`, the clamp's fixed point) can never block itself.
        assert!(scrub_wait_ready(0, 0, gen + 1, &shots, &thumbs, &fastc, &tfail, &ffail, &tcloud));
    }

    /// v0.8.175 (THE ZOOMED-WHEEL STICK, owner-confirmed 08-08) — THE NOTCH IS NEVER EATEN.
    ///
    /// RED-FIRST. Row (1) is the owner's bug stated as a value: on v0.8.174 a sole notch that
    /// `sharp_block` refused had its credit zeroed and was then discarded by the 140 ms staleness
    /// rule — `DropExcess` of a step that was not excess. It must read `AdvanceProxy`. Row (2) is
    /// the same eat with NO block at all, which is the face nobody had noticed: at any cap below
    /// ~7 fps the paced interval is longer than `HOLD_TIMEOUT_MS`, so a lone notch from stillness
    /// hit the deadline before its own credit came due and was dropped with the next frame sitting
    /// CACHED. Both are one missing rule — a bank may drop excess, never the step it owes.
    ///
    /// The rest of the table is the RULING: sharp is the norm (3), the proxy is the exception and
    /// it fires AT THE NOTCH (4), a live spin still paces (5) and its end pays exactly one (6),
    /// §43 off changes nothing (7), and C7's separate bar still refuses — the one surviving drop,
    /// and — with the held row (9b) — one of the TWO routes `wheel_notch_dropped_line` names (8).
    ///
    /// FALSIFIER (L28): the fn's own doc lists the four one-term reversions and which rows they
    /// red; row (1) reds on any of the three that touch the stale arm or the escape hatch, which is
    /// what makes it the regression guard for the owner's report rather than a description of it.
    #[test]
    fn the_zoomed_wheel_never_eats_a_notch() {
        use WheelStep::*;
        // (zoom_sharp, next_ready, wait_ready, pending, stale, credit)
        let d = wheel_step_decision;

        // (1) THE OWNER'S BUG. Zoomed, always-sharp, ONE notch pending, the next shot's full-res
        //     not cached, and the wheel has gone quiet. v0.8.174 discarded it — silently, and with
        //     nothing in the log. The notch advances.
        assert_eq!(d(false, true, false, true, 1, true, false), AdvanceProxy);
        assert_eq!(d(false, true, false, true, 1, true, true), AdvanceProxy);

        // (2) THE SECOND FACE — no block at all. The frame IS cached; the cap is simply slower than
        //     7 fps, so the 140 ms deadline arrived before the interval did. v0.8.174 dropped it.
        assert_eq!(d(false, true, true, true, 1, true, false), AdvanceSharp);

        // (3) THE NORM IS SHARP, and stays exactly v0.8.174: the prefetcher keeps neighbours hot,
        //     so this is the majority case and the mode's whole promise.
        assert_eq!(d(false, true, true, true, 1, false, true), AdvanceSharp);

        // (4) THE ESCAPE HATCH FIRES AT THE NOTCH, not after the timeout — the keypress feel the
        //     owner's ruling asks for. A sole pending notch onto an uncached shot advances NOW.
        assert_eq!(d(false, true, false, true, 1, false, true), AdvanceProxy);

        // (5) …but a LIVE SPIN keeps pacing to the sharp rate: more than one notch banked is not
        //     the stuck-risk case, so the proxy is not the norm. This is the ruling's one term.
        assert_eq!(d(false, true, false, true, 2, false, true), Bank);
        assert_eq!(d(false, true, false, true, 4, false, true), Bank);

        // (6) …and the end of that spin pays exactly ONE step; the caller drops the rest.
        assert_eq!(d(false, true, false, true, 4, true, false), AdvanceProxy);
        assert_eq!(d(false, true, true, true, 4, true, false), AdvanceSharp);

        // (7) NO CREDIT, live wheel: the drift-free clock still owns the tick. And with §43 OFF the
        //     detail tier says nothing at all about the wheel — an uncached next is simply a step.
        assert_eq!(d(false, true, true, true, 1, false, false), Bank);
        assert_eq!(d(false, false, false, true, 1, false, true), AdvanceSharp);
        assert_eq!(d(false, false, false, true, 1, true, false), AdvanceSharp);

        // (8) C7's opt-in thumb bar is a DIFFERENT machine and the escape hatch may not open it: a
        //     proxy advance there would land on the blank stage that setting exists to forbid. It
        //     holds a live wheel and drops a stale bank — the only surviving drop in this table,
        //     and one of the TWO routes `wheel_notch_dropped_line` names (the held row is 9b).
        assert_eq!(d(false, true, true, false, 1, false, true), Bank);
        assert_eq!(d(false, false, true, false, 1, false, true), Bank);
        assert_eq!(d(false, true, false, false, 1, true, false), DropExcess(support::WheelDrop::WaitBar));
        assert_eq!(d(false, false, true, false, 3, true, true), DropExcess(support::WheelDrop::WaitBar));

        // (9) nothing owed is nothing to do, at any combination.
        assert_eq!(d(false, true, false, true, 0, true, true), Bank);

        // (9b) v1.0 MERGE (F1-4): A HELD NAV KEY OUTRANKS EVERY ROW BELOW IT. The mac branch's
        //      v0.9.8 rule, folded in — the trackpad's resting-finger/momentum notches may not drag
        //      `current` against a held arrow. It is a DROP, not a bank: the hold is still writing
        //      `current` from the other step, so banking would replay the fight on release. Because
        //      it is `DropExcess` the caller names a SOLE dropped notch in the log, which the
        //      upstream zeroing could not.
        assert_eq!(d(true, true, false, true, 1, true, false), DropExcess(support::WheelDrop::Held)); // was AdvanceProxy at (1)
        assert_eq!(d(true, true, true, true, 1, false, true), DropExcess(support::WheelDrop::Held)); // was AdvanceSharp at (3)
        assert_eq!(d(true, false, true, true, 4, false, true), DropExcess(support::WheelDrop::Held)); // a live spin, too
        // …and it does NOT invent work when nothing is owed: `pending == 0` still answers first.
        assert_eq!(d(true, true, true, true, 0, false, true), Bank);

        // (10) U15: the two production strings, pinned where they are built (`#id` is the raw
        //      index, matching `publish_line` / `full_res_from_l2_line`).
        assert_eq!(
            support::wheel_escape_line(7),
            "wheel: sharp-miss escape — advanced #7 with proxy (detail in flight)"
        );
        // v1.0 MERGE TAIL [A-R2]: BOTH routes, and each says which one it was. A hard-coded cause
        // is what this row exists to forbid now — the merge added a second producer and the single
        // sentence went on naming the first.
        for why in [support::WheelDrop::Held, support::WheelDrop::WaitBar] {
            let line = support::wheel_notch_dropped_line(7, why);
            assert!(
                line.starts_with("wheel: notch dropped — #7 "),
                "the dropped-notch line names the shot it dropped: {line}"
            );
        }
        assert!(
            support::wheel_notch_dropped_line(7, support::WheelDrop::Held).contains("nav key is held"),
            "the held route says a key is holding it"
        );
        assert!(
            support::wheel_notch_dropped_line(7, support::WheelDrop::WaitBar)
                .contains("wait-for-loaded-photos"),
            "the wait-bar route still names the setting that refused"
        );
        assert_ne!(
            support::wheel_notch_dropped_line(7, support::WheelDrop::Held),
            support::wheel_notch_dropped_line(7, support::WheelDrop::WaitBar),
            "two routes, two sentences — a shared one is the cause-invention this row forbids"
        );
    }
}
