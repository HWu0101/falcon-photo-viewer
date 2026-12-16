//! Tests of `landing_navigation.rs`, mounted from it as `tests`: the film strip's drag, the reveal linger, key repeat,
//! compare's halves, the mark verbs, the hover preview and the resume offer.
use super::*;

#[cfg(test)]
mod film_drag_tests {
    use super::FilmDragGesture::*;
    use super::*;

    /// v0.8.135 (W2c) — **A GAP BETWEEN TWO THUMBS IS NOT ONE OF THEM.**
    ///
    /// The receiver was `floor((mx - off) / 128)`, which answers with the thumb to the LEFT of an
    /// 8px gap — so a click in the visible space between two photographs navigated to one of them,
    /// while the hover site (which has always tested `frac < 120/128`) showed no lift there at all.
    /// One surface drew "nothing here" and the other acted as if something were. The gap and the
    /// floor below the thumb band are first-class answers now, and both mean the strip's empty
    /// space, which clears the selection.
    ///
    /// FALSIFIER (L28): return `Thumb(fx.floor())` unconditionally (the shipped `floor()`) and the
    /// gap rows redden; drop the band test and the floor/seek-bar rows redden; set
    /// `FILM_THUMB_FRAC` to 1.0 and every gap row reddens at once.
    #[test]
    fn a_strip_gap_is_empty_space_and_a_thumb_is_not() {
        let mid = (FILM_BAND_TOP_PX + FILM_BAND_BOT_PX) / 2.0;
        // Offset 0: cell k spans [128k, 128k+120); [128k+120, 128k+128) is the gap after it.
        assert_eq!(film_cell_at(0.0, mid, 0.0), FilmHit::Thumb(0), "the left edge of thumb 0");
        assert_eq!(film_cell_at(119.0, mid, 0.0), FilmHit::Thumb(0), "…and its right edge");
        assert_eq!(film_cell_at(120.0, mid, 0.0), FilmHit::Empty, "the first pixel of the 8px gap");
        assert_eq!(film_cell_at(127.9, mid, 0.0), FilmHit::Empty, "…and its last");
        assert_eq!(film_cell_at(128.0, mid, 0.0), FilmHit::Thumb(1), "the next thumb starts clean");
        assert_eq!(film_cell_at(300.0, mid, 0.0), FilmHit::Thumb(2), "…and the mapping keeps counting");
        // The OFFSET is the strip's scroll: the same physical gap moves with it.
        assert_eq!(film_cell_at(140.0, mid, 20.0), FilmHit::Empty, "the gap, under a 20px scroll");
        assert_eq!(film_cell_at(139.0, mid, 20.0), FilmHit::Thumb(0), "…and the pixel before it is still the thumb");
        // NEGATIVE indices survive the floor: a click left of the model's first cell is a real
        // (out-of-range) cell, which the caller bounds-checks — never silently cell 0.
        assert_eq!(film_cell_at(-10.0, mid, 0.0), FilmHit::Thumb(-1), "past the left end");
        // THE VERTICAL BAND. Above it is the seek bar's 11px; below it is the strip's floor.
        assert_eq!(film_cell_at(60.0, FILM_BAND_TOP_PX - 0.1, 0.0), FilmHit::Empty, "above the thumbs");
        assert_eq!(film_cell_at(60.0, FILM_BAND_TOP_PX, 0.0), FilmHit::Thumb(0), "the band's first row");
        assert_eq!(film_cell_at(60.0, FILM_BAND_BOT_PX - 0.1, 0.0), FilmHit::Thumb(0), "…and its last");
        assert_eq!(film_cell_at(60.0, FILM_BAND_BOT_PX, 0.0), FilmHit::Empty, "the floor below the thumbs [VD]");
        // The fraction is the one the hover site is handed, and the pitch is the layout's.
        assert!((FILM_THUMB_FRAC - 120.0 / 128.0).abs() < 1e-6, "120px thumb in a 128px cell");
        assert_eq!(FILM_CELL_PX, 128.0, "120px thumb + the 8px HorizontalLayout spacing");
    }

    /// The shipped defaults the ui.rs bindings + DEVELOPER row assume.
    #[test]
    fn film_cone_defaults_pinned() {
        assert_eq!(Settings::default().film_drag_cone_deg, 20, "the ±20° default cone");
        assert_eq!(FILM_DRAG_SLOP, 10.0, "the ~10px classification slop");
    }
    #[test]
    fn below_slop_is_pending_in_every_direction() {
        for (dx, dy) in [(0.0, -9.9), (9.9, 0.0), (-6.0, 6.0), (5.0, -5.0), (0.0, 0.0)] {
            assert_eq!(film_drag_classify(dx, dy, 10.0, 20.0), Pending, "({dx},{dy})");
        }
    }
    #[test]
    fn slop_is_euclidean_not_per_axis() {
        // 8/−8 is inside both 10px per-axis boxes but at r≈11.3 — past the radius, so it classifies.
        assert_eq!(film_drag_classify(8.0, -8.0, 10.0, 20.0), Horizontal); // 45° from up > 20°
        assert_eq!(film_drag_classify(8.0, -8.0, 10.0, 45.0), CompareUp); // 45° ≤ 45°
    }
    #[test]
    fn straight_up_enters_compare() {
        assert_eq!(film_drag_classify(0.0, -20.0, 10.0, 20.0), CompareUp);
        assert_eq!(film_drag_classify(0.0, -10.0, 10.0, 5.0), CompareUp, "even the narrowest cone");
    }
    #[test]
    fn default_cone_boundary_both_sides() {
        // ±20° default: 19.9° off vertical is in, 20.1° is out (dx = tan·100 on dy = −100).
        assert_eq!(film_drag_classify(36.18, -100.0, 10.0, 20.0), CompareUp); // 19.90°
        assert_eq!(film_drag_classify(36.61, -100.0, 10.0, 20.0), Horizontal); // 20.10°
        // the cone is symmetric — same tolerance drifting LEFT of vertical
        assert_eq!(film_drag_classify(-36.18, -100.0, 10.0, 20.0), CompareUp);
        assert_eq!(film_drag_classify(-36.61, -100.0, 10.0, 20.0), Horizontal);
    }
    #[test]
    fn exactly_on_the_cone_is_compare() {
        // atan2(10,10) is exactly 45° — the ≤ contract includes the boundary.
        assert_eq!(film_drag_classify(10.0, -10.0, 10.0, 45.0), CompareUp);
    }
    #[test]
    fn downward_or_flat_is_always_horizontal() {
        // dy ≥ 0 can never enter compare, even dead-vertical DOWN inside a wide cone;
        // dy = 0 (pure sideways) likewise.
        for (dx, dy) in [(0.0, 20.0), (3.0, 15.0), (0.1, 30.0), (-14.0, 0.0), (14.0, 0.0)] {
            assert_eq!(film_drag_classify(dx, dy, 10.0, 45.0), Horizontal, "({dx},{dy})");
        }
    }
    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn film_cone_setting_defaults_and_roundtrips() {
        // absent key (pre-v0.8.27 settings.json) → the container serde(default) fills 20
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.film_drag_cone_deg, 20);
        // a saved value round-trips through the settings JSON
        let mut s2 = Settings::default();
        s2.film_drag_cone_deg = 35;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s2).unwrap()).unwrap();
        assert_eq!(back.film_drag_cone_deg, 35);
    }
}

#[cfg(test)]
mod reveal_linger_tests {
    use super::*;
    #[test]
    fn linger_frames_default_and_clamp() {
        assert_eq!(reveal_linger_frames(3), 180, "the shipped ~3 s default (≈60 f/s)");
        assert_eq!(reveal_linger_frames(1), 60, "min 1 s");
        assert_eq!(reveal_linger_frames(10), 600, "max 10 s");
        assert_eq!(reveal_linger_frames(0), 60, "below range clamps up to 1 s");
        assert_eq!(reveal_linger_frames(99), 600, "above range clamps down to 10 s");
    }
    #[test]
    fn linger_step_hot_reloads_full_arm() {
        assert_eq!(reveal_linger_step(5, true, 180), 180, "any hold reloads the full linger");
        assert_eq!(reveal_linger_step(0, true, 180), 180, "even re-arming from expired");
    }
    #[test]
    fn linger_step_cools_down_then_floors_at_zero() {
        assert_eq!(reveal_linger_step(180, false, 180), 179, "an idle frame ticks one down");
        assert_eq!(reveal_linger_step(1, false, 180), 0, "the last frame reaches 0 (hidden)");
        assert_eq!(reveal_linger_step(0, false, 180), 0, "stays floored — never negative");
    }
    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn linger_setting_defaults_and_roundtrips() {
        // absent key (pre-v0.8.33 settings.json) → the container serde(default) fills 3
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.reveal_linger_sec, 3);
        // a saved value round-trips through the settings JSON
        let mut s2 = Settings::default();
        s2.reveal_linger_sec = 7;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s2).unwrap()).unwrap();
        assert_eq!(back.reveal_linger_sec, 7);
    }
}

#[cfg(test)]
mod key_repeat_tests {
    use super::key_repeat_ignored;

    #[test]
    fn a_held_mark_key_acts_once_and_other_keys_keep_repeating() {
        for a in ["rate0", "rate1", "rate2", "rate3", "rate4", "rate5", "flag", "reject", "unflag"] {
            assert!(key_repeat_ignored(a, true), "{a}: a repeat is ignored");
            assert!(!key_repeat_ignored(a, false), "{a}: the first press acts");
        }
        for a in ["nextunrated", "rotcw", "rotccw", "compare", "info", "zoom", "full", "selpanel"] {
            assert!(!key_repeat_ignored(a, true), "{a}: not a mark key, repeats as before");
        }
    }
}

#[cfg(test)]
mod compare_send_tests {
    use super::compare_halves_after_send as send;

    /// Fix round 2 (`CS-66`): with Compare closed, the other half is always the next photo (the
    /// previous one at the end); with Compare open, the other half stays unless it would show the same
    /// photo or lies outside the list.
    #[test]
    fn sending_to_a_closed_compare_pairs_with_the_next_photo() {
        assert_eq!(send(false, 0, 10, 60, (3, 50)), (10, 11), "a leftover half (50) from an earlier Compare is not used");
        assert_eq!(send(false, 1, 10, 60, (50, 3)), (11, 10), "…sending to B: A is the next photo");
        assert_eq!(send(false, 0, 59, 60, (0, 0)), (59, 58), "at the end of the list: the previous photo");
        assert_eq!(send(false, 0, 10, 60, (10, 11)), (10, 11), "the leftover happened to be the next: same answer");
        assert_eq!(send(true, 0, 10, 60, (3, 50)), (10, 50), "Compare open: the other half stays");
        assert_eq!(send(true, 1, 10, 60, (10, 50)), (11, 10), "…unless it would show the sent photo");
        assert_eq!(send(true, 0, 10, 20, (3, 50)), (10, 11), "…or lies outside the list");
    }
}

#[cfg(test)]
mod mark_verb_tests {
    use super::{mark_verb, MARK_FLAG, MARK_REJECT};

    /// v0.8.160 (B3/U10): EVERY REACHABLE `(old, new)` PAIR, AND THE TWO THE SHIPPED ARM LIED ABOUT.
    ///
    /// Exclusivity makes the reachable set small and total: `old` and `new` are each one of `0`,
    /// `FLAG`, `REJECT`, they differ (the callers only speak on a real change), so there are exactly
    /// six pairs. Two of them are the CROSS-MARKS, and they are the only pairs the deleted
    /// both-bits arm could ever have fired on — it called them "Unmarked".
    ///
    /// FALSIFIER (L28): restore the `moved & MARK_FLAG != 0 && moved & MARK_REJECT != 0 =>
    /// "Unmarked"` arm at the top and the two cross-mark asserts redden; swap the `new`-first order
    /// for an `old`-first one and the two unmark asserts redden.
    #[test]
    fn the_verb_names_what_the_edit_actually_did() {
        // The four ordinary edits.
        assert_eq!(mark_verb(0, MARK_FLAG), "Flagged");
        assert_eq!(mark_verb(0, MARK_REJECT), "Rejected");
        assert_eq!(mark_verb(MARK_FLAG, 0), "Unflagged");
        assert_eq!(mark_verb(MARK_REJECT, 0), "Un-rejected");
        // THE TWO CROSS-MARKS — flagging a rejected photo, rejecting a flagged one. These are the
        // ONLY pairs that moved both bits, and the shipped arm called both of them "Unmarked".
        assert_eq!(
            mark_verb(MARK_REJECT, MARK_FLAG),
            "Flagged",
            "flagging a rejected photo replaces the byte: what happened is that it was FLAGGED"
        );
        assert_eq!(
            mark_verb(MARK_FLAG, MARK_REJECT),
            "Rejected",
            "…and rejecting a flagged one is a REJECT, not an unmark"
        );
        // THE UNMARK ROW ITSELF (`sel_unmark`, `|_| 0`) — its two reachable starting states, which
        // are the same two pairs as the third and fourth asserts above. That is the point: the real
        // unmark could never reach the arm that was named after it.
        let unmark = |old: u8| mark_verb(old, 0);
        assert_eq!(unmark(MARK_FLAG), "Unflagged");
        assert_eq!(unmark(MARK_REJECT), "Un-rejected");
        // …and the string that can never be honest under exclusivity is gone from the table.
        for (o, n) in [(0, MARK_FLAG), (0, MARK_REJECT), (MARK_FLAG, 0), (MARK_REJECT, 0),
                       (MARK_REJECT, MARK_FLAG), (MARK_FLAG, MARK_REJECT)] {
            assert_ne!(mark_verb(o, n), "Unmarked", "({o}, {n}) must not claim an unmark");
        }
    }
}

#[cfg(test)]
mod hover_preview_tests {
    use super::*;

    /// The tick's own spacing at the two rates, so a row can drive the step the way the app does.
    const IDLE: u64 = 125; // TICK_IDLE_MS
    const FULL: u64 = 16; // TICK_FULL_MS

    fn on(i: usize) -> HoverInput {
        HoverInput { hovered: Some(i), live: true, pressed_or_esc: false, instant: false }
    }
    fn off() -> HoverInput {
        HoverInput { hovered: None, live: true, pressed_or_esc: false, instant: false }
    }

    /// **THE REST IS WALL-CLOCK, NOT A TICK COUNT.** Driven at the IDLE cadence (125 ms), which is
    /// the rate a resting pointer really can leave the app in. A tick-counted "third of a second"
    /// is 20 calls, and at this cadence 20 calls is t = 2 500 ms — so the DISCRIMINATING assert is
    /// the fourth one, at t = 375: the wall clock has run 333 ms and shows the card, while a call
    /// counter is four calls into twenty. The three asserts before it are the premise.
    ///
    /// FALSIFIER: replace the `now_ms − rest_since_ms >= rest_ms` test with a counter of calls and
    /// the t = 375 assert reddens.
    #[test]
    fn the_rest_is_wall_clock() {
        let mut st = HoverState::default();
        let mut t = 0u64;
        // t = 0, 125, 250: the rest has not run its 333 ms, so nothing is on screen.
        for _ in 0..3 {
            st = hover_preview_step(&st, on(7), t);
            assert_eq!(st.shown, None, "nothing may show before 333 ms of rest (t = {t})");
            t += IDLE;
        }
        // t = 375: the FIRST call at or after 333 ms shows it.
        st = hover_preview_step(&st, on(7), t);
        assert_eq!(st.shown, Some(7), "the first call at or after 333 ms shows the card (t = {t})");
        // …and the SAME clock at the FULL rate lands inside one tick's width of 333 ms — which a
        // call counter cannot do at both rates, because a count is a count.
        let mut fst = HoverState::default();
        let mut ft = 0u64;
        while fst.shown.is_none() {
            fst = hover_preview_step(&fst, on(7), ft);
            if fst.shown.is_none() {
                ft += FULL;
            }
        }
        assert!(
            (333..333 + FULL).contains(&ft),
            "at the full rate the show must land in [333, 349) ms, not at a tick COUNT: {ft}"
        );
    }

    /// **EVERY ENDING OF THE JUSTIFYING CONDITION CLEARS THE CARD** (ledger L43). One table, THREE
    /// endings: the gate going false (which is panel close, compare on, immersive on, popup or
    /// modal open and the Settings switch off, all six collapsed into `!live` by the ONE Slint-side
    /// composition), the pointer leaving for longer than the linger, and a press or Esc.
    ///
    /// **THE FOLDER SWAP IS NOT ONE OF THEM**, and this row no longer says it is [09-07, skeptic A
    /// Y2]. A fourth leg (d) sat below, labelled "the folder swap, spelled by the caller as one
    /// dead-gate tick" — but the caller spells nothing of the kind: `hover-preview-live` is
    /// `hover-to-preview && sel-open && !immersive && !popup-open && !compare`, there is no
    /// generation term in it, and a scan or a swap touches none of the five. Leg (d) was leg (a)
    /// with `hovered: None`, wearing a label for a mechanism it did not exercise, and it is DELETED
    /// rather than reworded — a leg that adds a name and no coverage is worse than no leg, because
    /// it is what tells the next reader not to look. WHERE THE SWAP IS ACTUALLY PINNED, all three:
    /// `the_preview_clears_on_a_folder_swap` (both tiers emptied, so the record falls to its
    /// default), `the_publish_record_needs_its_generation_when_the_new_folder_has_a_picture` (the
    /// new folder HAS a picture at the same index and the same aspect, so only the generation
    /// differs) and `FastTier::on_folder_swap` (the eviction pin, at the chokepoint itself).
    ///
    /// FALSIFIER, BOTH RUN (09-07 tail harness, not merely named): return `*prev` instead of
    /// `HoverState::default()` from the `!live` arm and row (a) reddens with
    /// `a dead gate returns the DEFAULT state, not a cleared one`; drop the `>= HOVER_LINGER_MS`
    /// clear and row (b) reddens with `left: Some(3) right: None`.
    #[test]
    fn every_ending_of_the_reason_clears_the_preview() {
        let shown = hover_preview_step(&HoverState::default(), on(3), 0);
        let shown = hover_preview_step(&shown, on(3), 400);
        assert_eq!(shown.shown, Some(3), "premise: a card is on screen");

        // (a) the gate goes false — the six demotion edges, one arm.
        let a = hover_preview_step(&shown, HoverInput { live: false, ..on(3) }, 401);
        assert_eq!(a, HoverState::default(), "a dead gate returns the DEFAULT state, not a cleared one");

        // (b) the pointer leaves: the card lingers, then goes.
        let b1 = hover_preview_step(&shown, off(), 500);
        assert_eq!(b1.shown, Some(3), "the 120 ms linger carries the pointer across the gutter");
        let b2 = hover_preview_step(&b1, off(), 500 + HOVER_LINGER_MS - 1);
        assert_eq!(b2.shown, Some(3), "…and one ms short of it, still shown");
        let b3 = hover_preview_step(&b2, off(), 500 + HOVER_LINGER_MS);
        assert_eq!(b3.shown, None, "the first call at or after 120 ms clears it");

        // (c) a press or Esc.
        let c = hover_preview_step(&shown, HoverInput { pressed_or_esc: true, ..on(3) }, 401);
        assert_eq!(c.shown, None, "a press or Esc hides the card in the same tick");
    }

    /// **A PRESS OR AN Esc KEEPS IT HIDDEN UNTIL THE POINTER MOVES ON.** The latch's exit is
    /// `hovered` CHANGING — including to `None`, which is the PRESS case, because the tile clears
    /// the pushed index from `jta`'s own down arm.
    ///
    /// FALSIFIER: drop the `prev.suppressed_armed && prev.suppressed == input.hovered` arm and the
    /// Esc leg's re-show assert reddens on the very next call.
    #[test]
    fn esc_or_press_suppresses_until_the_pointer_leaves() {
        // Esc, with the pointer still on tile 3 (Esc does not move the pointer).
        let mut st = hover_preview_step(&HoverState::default(), on(3), 0);
        st = hover_preview_step(&st, on(3), 400);
        assert_eq!(st.shown, Some(3), "premise");
        st = hover_preview_step(&st, HoverInput { pressed_or_esc: true, ..on(3) }, 401);
        assert_eq!(st.shown, None, "Esc hides it");
        for t in [402u64, 900, 5000] {
            st = hover_preview_step(&st, on(3), t);
            assert_eq!(st.shown, None, "the same tile may never re-show while the latch holds (t = {t})");
        }
        // Leaving the tile drops the latch; the next rest is an ordinary one.
        st = hover_preview_step(&st, off(), 5001);
        st = hover_preview_step(&st, on(3), 5002);
        assert_eq!(st.shown, None, "…and the re-entry starts a fresh rest, not an instant show");
        st = hover_preview_step(&st, on(3), 5002 + HOVER_REST_MS);
        assert_eq!(st.shown, Some(3), "…which shows when the rest has run");

        // A PRESS: the tile has already pushed −1, so the latched value is None.
        let mut p = hover_preview_step(&HoverState::default(), on(9), 0);
        p = hover_preview_step(&p, on(9), 400);
        assert_eq!(p.shown, Some(9), "premise");
        p = hover_preview_step(&p, HoverInput { hovered: None, live: true, pressed_or_esc: true, instant: false }, 401);
        assert_eq!(p.shown, None, "the press hides it in the same tick, with no linger");
        for t in [402u64, 900] {
            p = hover_preview_step(&p, off(), t);
            assert_eq!(p.shown, None, "and nothing re-arms while the pointer stays on the pressed tile");
        }
        // Moving to ANOTHER tile is the change that drops the latch.
        p = hover_preview_step(&p, on(10), 901);
        p = hover_preview_step(&p, on(10), 901 + HOVER_REST_MS);
        assert_eq!(p.shown, Some(10), "a different tile is a different question");
    }

    /// **THE A/B ROW: "At once" SHOWS ON THE FIRST TICK, "After a short rest" DOES NOT** (sheet
    /// 2.5a, answered 09-06). One table, two legs, and the linger is the same either way.
    ///
    /// FALSIFIER: hard-wire `rest_ms` to `HOVER_REST_MS` and the instant leg reads `shown: None`.
    #[test]
    fn an_instant_setting_shows_on_the_first_tick() {
        let inst = HoverInput { hovered: Some(4), live: true, pressed_or_esc: false, instant: true };
        let a = hover_preview_step(&HoverState::default(), inst, 1_000);
        assert_eq!(a.shown, Some(4), "At once shows on the FIRST call after the pointer lands");
        let b = hover_preview_step(&HoverState::default(), on(4), 1_000);
        assert_eq!(b.shown, None, "After a short rest does not");
        // The linger is not what the owner is testing: it applies under both cells.
        let l1 = hover_preview_step(&a, HoverInput { hovered: None, instant: true, ..inst }, 1_001);
        assert_eq!(l1.shown, Some(4), "the 120 ms linger still carries the gap crossing under At once");
    }

    /// **THE BOX TAKES THE PHOTO'S ASPECT, WITHIN THE CAPS** — the round record's §4 tables, every
    /// cell, computed rather than eyeballed (ledger L5). Since 13 November this box is the most room
    /// the card may take, not the card: the card is the photo box `hover_card` fits into it less the
    /// rim, plus the rim (`the_photo_box_takes_the_photos_shape_and_the_card_adds_the_rim`), so on the
    /// photo's short side the card is up to a few px smaller than these cells (640 x 427 becomes
    /// 633 x 426 at 1280 x 720 and 100 %). The cells and the falsifier lines below are unchanged.
    ///
    /// FALSIFIER (each RUN, and quoted in the round record's §C.3 as the run printed it): drop
    /// `cap_h` from the `k` and this row reads
    /// `1280x400 3:2: got 640.00x426.67, the table says 286x190`; fix the width at `W/2` and it
    /// reads `aspect 1.3333 at 2560x1440: got 1280.00x960.00, the table says 1207x905`; drop
    /// `hover_room` from `cap_w` and it reads `760x600 3:2: got 380.00x253.33, the table says
    /// 241x161`. And, added 09-07 (skeptic B Y5): spell `hover_has_room` with `>` instead of `>=`
    /// and leg (3) reads `the floor itself is room enough — the predicate is >=`.
    #[test]
    fn the_box_takes_the_photos_aspect_within_the_caps() {
        // (1) THE 3:2 STANDARD, PER WINDOW. Half the window wide until a cap or the room bites.
        let per_window: [(f32, f32, f32, f32); 7] = [
            (760.0, 600.0, 241.0, 161.0),   // one px over the room floor's own edge (which is 759)
            (800.0, 600.0, 281.0, 187.0),   // the room
            (1280.0, 400.0, 286.0, 190.0),  // the 80 % height cap, 3:2 kept
            (1280.0, 720.0, 640.0, 427.0),
            (1280.0, 820.0, 640.0, 427.0),  // the app's preferred size
            (1920.0, 1080.0, 960.0, 640.0),
            (2560.0, 1440.0, 1280.0, 853.0),
        ];
        for (w, h, ew, eh) in per_window {
            let (gw, gh) = hover_box(w, h, 1.5);
            assert!(
                (gw - ew).abs() <= 0.501 && (gh - eh).abs() <= 0.501,
                "{w}x{h} 3:2: got {gw:.2}x{gh:.2}, the table says {ew}x{eh}"
            );
            assert!(
                ((gw / gh) / 1.5 - 1.0).abs() < 0.01,
                "{w}x{h}: the aspect must survive both caps, got {:.4}",
                gw / gh
            );
        }

        // (2) THE SHAPES AT ONE WINDOW, both columns of the table.
        let shapes: [(f32, f32, f32, f32, f32); 6] = [
            // aspect, 1280x720 w/h, 2560x1440 w/h
            (3.0 / 2.0, 640.0, 427.0, 1280.0, 853.0),
            (4.0 / 3.0, 595.0, 446.0, 1207.0, 905.0),
            (16.0 / 9.0, 697.0, 392.0, 1393.0, 784.0),
            (1.0, 446.0, 446.0, 1022.0, 1022.0),
            (2.0 / 3.0, 298.0, 446.0, 682.0, 1022.0),
            (3.0, 761.0, 254.0, 1536.0, 512.0),
        ];
        for (a, w1, h1, w2, h2) in shapes {
            let (g1w, g1h) = hover_box(1280.0, 720.0, a);
            assert!(
                (g1w - w1).abs() <= 0.501 && (g1h - h1).abs() <= 0.501,
                "aspect {a:.4} at 1280x720: got {g1w:.2}x{g1h:.2}, the table says {w1}x{h1}"
            );
            let (g2w, g2h) = hover_box(2560.0, 1440.0, a);
            assert!(
                (g2w - w2).abs() <= 0.501 && (g2h - h2).abs() <= 0.501,
                "aspect {a:.4} at 2560x1440: got {g2w:.2}x{g2h:.2}, the table says {w2}x{h2}"
            );
            for (gw, gh, what) in [(g1w, g1h, "1280x720"), (g2w, g2h, "2560x1440")] {
                assert!(
                    ((gw / gh) / a - 1.0).abs() < 0.01,
                    "{what} aspect {a:.4}: the shape must survive the caps, got {:.4}",
                    gw / gh
                );
                assert!(gh <= 0.8 * ((if what == "1280x720" { 720.0 } else { 1440.0 }) - 162.0) + 0.01,
                        "{what} aspect {a:.4}: {gh:.2} is over the 80 % band cap");
            }
        }

        // (3) THE ROOM FLOOR (h7): THE EDGE ITSELF and the windows either side of it, plus the
        // minimum window. W = 759 is the first window that shows a card — `hover_room(759)` is 240
        // exactly and the predicate is `>=` — so before this leg a `>` for `>=` slip would have moved
        // the edge to 760 with nothing to notice it (skeptic B Y5, 09-07; 760 was called "the edge"
        // here and in both geometry tables, and it is one px past it).
        assert!(!hover_has_room(560.0), "the app's minimum window has 41 px beside the panel");
        assert!(!hover_has_room(758.0), "one px under the 240 px floor is still no room");
        assert!(hover_has_room(759.0), "the floor itself is room enough — the predicate is >=");
        assert!(hover_has_room(760.0), "…and one px over the edge, plainly");
        assert!((hover_room(560.0) - 41.0).abs() < 0.001, "W − 519 at the minimum window");
    }

    /// **THE PHOTO BOX TAKES THE PHOTO'S SHAPE; THE CARD IS THAT BOX PLUS THE RIM** (13 November, the
    /// owner: "the aspect ratio of the outer part of that panel did not match the inner photo"). For 3:2,
    /// 2:3, 1:1, 16:9, 4:3 and a 3:1 panorama, at three windows and at 100, 125 and 150 %: the photo box is
    /// whole device px; `image-fit: contain` of the photo in it leaves at most one device px of ground on any
    /// side; the card is the photo box plus `HOVER_RIM` each way, on whole device px; and the card stays in
    /// [`hover_box`]'s room, so the caps (60 % of the window, the room right of x 511, 80 % of the band) hold.
    ///
    /// FALSIFIER (run): return the old card, `hover_box` snapped with the photo box the card less the rim,
    /// and this reads `1280x720 aspect 1.5000 at 1: 2.75 device px of ground on a side (box 628.00x415.00)`.
    #[test]
    fn the_photo_box_takes_the_photos_shape_and_the_card_adds_the_rim() {
        let shapes = [1.5f32, 2.0 / 3.0, 1.0, 16.0 / 9.0, 4.0 / 3.0, 3.0];
        for (ww, wh) in [(1280.0f32, 720.0f32), (1920.0, 1080.0), (2560.0, 1440.0)] {
            for sf in [1.0f32, 1.25, 1.5] {
                for a in shapes {
                    let c = hover_card(ww, wh, a, sf);
                    let what = format!("{ww}x{wh} aspect {a:.4} at {sf}");
                    let (pw, ph) = (c.photo.0 * sf, c.photo.1 * sf);
                    for (v, side) in [(pw, "w"), (ph, "h")] {
                        assert!((v - v.round()).abs() < 2e-3, "{what}: the photo box's {side} is {v} device px, not whole");
                    }
                    // `image-fit: contain`: the photo at its own shape, as large as the box holds, centred.
                    let k = (pw / a).min(ph);
                    let (dw, dh) = (k * a, k);
                    let strip = ((pw - dw) / 2.0).max((ph - dh) / 2.0);
                    assert!(
                        strip <= 1.0,
                        "{what}: {strip:.2} device px of ground on a side (box {pw:.2}x{ph:.2})"
                    );
                    assert!(
                        (c.card.0 - c.photo.0 - 2.0 * HOVER_RIM).abs() < 1e-3 && (c.card.1 - c.photo.1 - 2.0 * HOVER_RIM).abs() < 1e-3,
                        "{what}: the card {:?} is the photo box {:?} plus the rim on every side",
                        c.card,
                        c.photo
                    );
                    for (v, side) in [(c.card.0 * sf, "w"), (c.card.1 * sf, "h")] {
                        assert!((v - v.round()).abs() < 2e-3, "{what}: the card's {side} is {v} device px, not whole");
                    }
                    let (rw, rh) = hover_box(ww, wh, a);
                    assert!(c.card.0 <= rw + 1e-3 && c.card.1 <= rh + 1e-3, "{what}: the card {:?} passes the room {rw}x{rh}", c.card);
                    let band = wh - HOVER_TITLE_BAND - HOVER_FILM_BAND;
                    assert!(c.card.0 <= (0.6 * ww).min(hover_room(ww)) + 1e-3, "{what}: over the width cap");
                    assert!(c.card.1 <= 0.8 * band + 1e-3, "{what}: over the 80 % band cap");
                    // And it is not needlessly smaller: one device px more on the long side, with the short side
                    // that would then hold the photo, would pass the room less the rim.
                    let (mw, mh) = ((rw - 2.0 * HOVER_RIM) * sf, (rh - 2.0 * HOVER_RIM) * sf);
                    let (long, room_long, room_short, ratio) =
                        if a >= 1.0 { (pw.round(), mw, mh, a) } else { (ph.round(), mh, mw, 1.0 / a) };
                    let next_short = ((long + 1.0) / ratio - 1e-3).ceil();
                    assert!(
                        long + 1.0 > room_long || next_short > room_short,
                        "{what}: the long side {long} could be {} in the room {room_long:.2}x{room_short:.2}",
                        long + 1.0
                    );
                }
            }
        }
        // Nothing to show is nothing: no room at all, and a shape that is not a photograph's falls back to 3:2.
        assert_eq!(hover_card(0.0, 0.0, 1.5, 1.0).card, (0.0, 0.0));
        assert_eq!(hover_card(1280.0, 720.0, f32::NAN, 1.0), hover_card(1280.0, 720.0, 1.5, 1.0));
    }

    /// **THE TWO SETTINGS ROWS, AGAINST REAL JSON** — the `film_cone_setting_defaults_and_roundtrips`
    /// shape. An absent key is what every settings.json written before this build has.
    ///
    /// FALSIFIER: give `hover_to_preview` a `#[serde(default, skip_serializing_if = …)]` field
    /// attribute, or write `false` into `impl Default`, and the first assert reddens.
    #[test]
    fn hover_to_preview_defaults_on_for_an_old_settings_json() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.hover_to_preview, "an absent key is ON — the container serde default, not bool::default()");
        let saved = Settings { hover_to_preview: false, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert!(!back.hover_to_preview, "a saved OFF round-trips through the real JSON");
    }

    /// The A/B cell's own persistence. FALSIFIER: `true` in `impl Default` and the first assert
    /// reddens — which would also silently change the timing the owner is testing against.
    #[test]
    fn hover_preview_instant_defaults_off_for_an_old_settings_json() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(!s.hover_preview_instant, "an absent key is the third-of-a-second rest");
        let saved = Settings { hover_preview_instant: true, ..Settings::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert!(back.hover_preview_instant, "a saved At once round-trips");
    }

    /// The two-cell enum's table, both directions, and the refusal. FALSIFIER: make `from_index`
    /// saturate instead of refuse and the last assert reddens with `Some(Instant)`.
    #[test]
    fn the_hover_appears_cells_are_the_two_timings_and_nothing_else() {
        assert_eq!(HoverAppears::Rest.index(), 0);
        assert_eq!(HoverAppears::Instant.index(), 1);
        assert_eq!(HoverAppears::from_index(0), Some(HoverAppears::Rest));
        assert_eq!(HoverAppears::from_index(1), Some(HoverAppears::Instant));
        assert_eq!(HoverAppears::from_index(2), None, "2 is not a stop");
        assert_eq!(HoverAppears::from_index(-1), None, "…and neither is −1");
    }

    /// The device snap, at the four field scales. The card is a layer host, so its origin and size
    /// have to land on whole device pixels or the photograph inside is bilinearly smeared (L48).
    ///
    /// FALSIFIER: return `v` unchanged from `snap_dev` and the 1.25/1.5 rows redden — 511 × 1.5 is
    /// 766.5, a half device pixel, which is exactly the case a bare `x: 511px` would have shipped.
    #[test]
    fn the_card_origin_snaps_to_whole_device_pixels() {
        for sf in [1.0f32, 1.25, 1.5, 2.0] {
            for v in [HOVER_CARD_X, 52.0, 183.33, 426.6667, 297.6] {
                let dev = snap_dev(v, sf) * sf;
                assert!(
                    (dev - dev.round()).abs() < 2e-3,
                    "sf {sf}: {v} snaps to {} → device {dev}, which is not whole",
                    snap_dev(v, sf)
                );
            }
        }
        assert!(
            (snap_dev(HOVER_CARD_X, 1.5) - 511.33334).abs() < 1e-3,
            "at 150 % the card's left edge moves a third of a logical pixel to reach device 767"
        );
    }

    /// v1.0.0-rc (FIX 2026-09-07, R1) — **THE FAST WORKER SKIPS A FAR JOB UNLESS IT IS THE
    /// HOVER ASK.** The table the field bug would have failed on the day round 31 shipped.
    ///
    /// [`fast_job_stale`] IS the predicate both of `run_fast_job`'s staleness sites call (the
    /// pre-decode test and the HEIC lane's supersession watch), so this is not a twin:
    /// `main_calls_the_one_staleness_predicate_at_both_worker_sites` holds those two call sites
    /// to it by source, and `the_fast_worker_decodes_a_far_job_when_it_is_the_hover_ask` drives
    /// the job body itself.
    ///
    /// FALSIFIER (L28), BOTH RUN — and these cases are `assert!`, so the RED IS THE MESSAGE
    /// and not a left/right pair: drop the `idx as i64 != hover_ask` term from
    /// [`fast_job_stale`] and the row stops at `the hover's ask is far by definition — it is
    /// decoded`; drop the DISTANCE test instead and it stops at its very first case, `the
    /// current photo's own job is decoded`, because a bare `idx != hover_ask` calls every
    /// unasked index far.
    #[test]
    fn the_fast_worker_skips_a_far_job_unless_it_is_the_hover_ask() {
        assert_eq!(DROP_DIST, 110, "the radius is the one that shipped — the fix moved it, not it");
        // NO ASK (-1): the chase-latest rule, exactly as it has always behaved.
        assert!(!fast_job_stale(0, 0, -1), "the current photo's own job is decoded");
        assert!(fast_job_stale(200, 0, -1), "…and a window job 200 shots away is dropped");
        assert!(!fast_job_stale(110, 0, -1), "the boundary is `>`, so DROP_DIST itself is near…");
        assert!(fast_job_stale(111, 0, -1), "…and one shot past it is far");
        // THE EXEMPTION, and it covers the asked-for index alone.
        assert!(!fast_job_stale(200, 0, 200), "the hover's ask is far by definition — it is decoded");
        assert!(fast_job_stale(200, 0, 199), "…and its neighbour is not the ask, so it is dropped");
    }

    #[test]
    fn resume_offer_rule() {
        assert!(resume_offer_allowed(true, false), "a genuine open with no hint offers resume");
        assert!(!resume_offer_allowed(true, true), "an async open carrying a landing hint does not");
        assert!(!resume_offer_allowed(false, false), "a sync same-folder rescan never offers");
        assert!(!resume_offer_allowed(false, true), "a sync post-op rescan (delete/move/undo/recover) never offers");
    }
}

#[cfg(test)]
mod compare_same_shot_tests {
    use super::compare_same_shot;

    /// v0.8.160 (Y2): the named falsifier was "make `step_compare` publish `name_a == name_b`", and
    /// nothing here drove `step_compare` — the two `name_*` locals below were test-local strings
    /// compared to each other, so the mutation the doc named could not redden anything. The
    /// SHIPPED publish is exercised by `tipgeom_tests::the_same_shot_warning_is_published_by_the_
    /// compare_feed_from_resolved_indices`, which drives `comparison::step_compare_feed` and reads
    /// `cmp-same-shot` back off a real MainWindow. What remains here is the pure decision.
    ///
    /// FALSIFIER (L28): change `compare_same_shot` to anything that is not index equality and the
    /// second assert reddens.
    #[test]
    fn the_warning_reads_identity_and_not_the_display_name() {
        assert!(
            !compare_same_shot(4, 9),
            "two different photographs are two photographs whatever they are called"
        );
        assert!(compare_same_shot(4, 4), "one photograph in both halves is what the ruling warns about");
    }
}
