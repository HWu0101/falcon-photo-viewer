use super::*;
use crate::{support, thumb_width};

#[test]
fn hands_clock_hover_without_a_button_does_not_extend_the_deadline() {
    use i_slint_backend_winit::winit::{dpi::PhysicalPosition, event::{DeviceId, MouseButton, MouseScrollDelta, TouchPhase}};
    let device_id = DeviceId::dummy();
    let moved = WindowEvent::CursorMoved { device_id, position: PhysicalPosition::new(10.0, 10.0) };
    let start = Instant::now();
    let clock = Clock::new(true, start);
    assert!(!input_event(&moved, 0));
    assert!(input_event(&moved, 1));
    for state in [ElementState::Pressed, ElementState::Released] {
        let ev = WindowEvent::MouseInput { device_id, state, button: MouseButton::Right };
        assert!(input_event(&ev, 0));
    }
    assert!(input_event(&WindowEvent::MouseWheel { device_id, delta: MouseScrollDelta::LineDelta(0., 1.),
        phase: TouchPhase::Moved }, 0));
    clock.stamp(start);
    if input_event(&moved, 0) { clock.stamp(start + QUIET / 2); }
    assert!(!clock.at(start + QUIET).active());
    // On by default; only `0` switches the rule off.
    assert!(enabled_from_env(None));
    assert!(enabled_from_env(Some(" 1 ")));
    assert!(enabled_from_env(Some("")));
    assert!(!enabled_from_env(Some("0")));
    assert!(!enabled_from_env(Some(" 0 ")));
}

#[test]
fn hands_clock_photo_thumbnail_seats_follow_the_panel_press() {
    panel_cases(|hands, active| {
        assert_eq!(thumb_width::seat_width_at(hands, false, support::MODE_BALANCED, 20, false),
            if active { 4 } else { 19 });
    });
}

#[test]
fn hands_clock_a_press_leaves_the_first_screen_wide_and_a_photo_gesture_narrows_it() {
    panel_cases(|hands, _| {
        // A click that opens a folder is no photo-view gesture: its first screen keeps the full width.
        assert_eq!(thumb_width::seat_width_at(hands, false, support::MODE_BALANCED, 20, true), 19);
        // A photo-view gesture narrows on-screen and ahead thumbnails as before (thumb_width.rs's measurement),
        // rule on or off.
        for visible in [true, false] {
            assert_eq!(thumb_width::seat_width_at(hands, true, support::MODE_BALANCED, 20, visible), 4);
        }
    });
}

#[test]
fn hands_clock_whole_folder_pass_waits_for_a_press_while_the_photo_view_is_settled() {
    panel_cases(|hands, active| {
        // The photo view has been still for the settle time (as behind the Library, where it is not browsed), and a
        // press lands anywhere: the pass waits until the release. The gate reads no surface, so the Library's being
        // shown neither holds nor frees it (`frame_control.rs`, `whole_folder_settled`).
        assert_eq!(crate::folder_grid::whole_folder_settled(hands, QUIET), !active);
        assert!(!crate::folder_grid::whole_folder_settled(hands, Duration::ZERO));
    });
}

#[test]
fn hands_clock_preview_workers_leave_shown_photos_and_hover_admissible() {
    panel_cases(|hands, active| {
        let moving = thumb_width::shipped(20);
        assert_eq!((0..18).filter(|&slot| !hands.restricts_slot(slot, moving)).count(), if active { 4 } else { 18 });
        let mut pump = support::Pump {
            claims: Default::default(), list: Default::default(), retired: Vec::new(), times: None,
            queue: [1, 2, 3, 4, 5].into(), inflight: Default::default(), costly_inflight: Default::default(),
            costly_q: [2, 3].into(), deferred: Default::default(), local_only_q: [1, 2, 3, 4].into(),
        };
        if hands.restricts_slot(4, moving) {
            // 3 is the hover, 4 the new current, 5 the explicit second Compare photo.
            for expected in [(3, 1, true), (4, 1, true), (5, 1, false)] {
                let pos = crate::preview_position(&pump, 4, 3).unwrap();
                assert_eq!(support::pump_pop_at(&mut pump, pos), Some(expected));
            }
            assert!(crate::preview_position(&pump, 4, 3).is_none());
            assert_eq!(pump.queue, [1, 2]);
            assert!(pump.costly_q.contains(&2));
        } else { assert_eq!(support::pump_pop_at(&mut pump, 0), Some((1, 0, true))); }
    });
}

#[test]
fn hands_clock_elastic_thumbnail_workers_take_visible_tiles_first() {
    panel_cases(|hands, active| {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut queue = support::ThumbQueue::new(rx);
        let ahead = support::ThumbReq::speculative(1, 1, 0);
        let visible = support::ThumbReq::explicit(2, 1, 0);
        tx.send(ahead).unwrap();
        tx.send(visible).unwrap();
        let restricted = hands.restricts_slot(4, thumb_width::shipped(20));
        assert_eq!(queue.try_take_for(restricted), Some(visible));
        assert_eq!(queue.try_take_for(restricted), (!active).then_some(ahead));
        if active { assert_eq!(queue.try_take_for(false), Some(ahead)); }
    });
}

#[test]
fn hands_clock_source_rules_cover_each_ahead_admission() {
    let main = include_str!("main.rs");
    let frame = include_str!("frame_control.rs");
    let thumbs = include_str!("thumb_width.rs");
    let folders = include_str!("folder_facts/turn.rs");
    let library = include_str!("read_scheduler.rs");
    // Check the live callers as well as their policies. A missing connection must be visible
    // even when the isolated, injected-clock rows still pass.
    for (source, function, connection) in [
        (frame, "on_winit_window_event(move", "hands_clock::window_input(ev, held)"),
        (include_str!("mac_experiment_native.rs"), "bar.window().on_winit_window_event", "hands_clock::window_input(event, held)"),
        (include_str!("hands_clock.rs"), "fn window_input(", "input_event(ev, held)"),
        (frame, "fn whole_folder_thumbnail_cap(", "folder_grid::whole_folder_settled(hands, since_browse)"),
        (frame, "if let Some(cap) = whole_folder_thumbnail_cap(", "(crate::hands_clock::now(), now.saturating_duration_since("),
        (thumbs, "fn worker_width(", "seat_width_at(crate::hands_clock::now()"),
        (include_str!("fixed_thumb_queue.rs"), "fn take(", "crate::hands_clock::now()"),
        (main, "fn spawn_fixed_fast_pool(", "let hands = hands_clock::now()"),
        (main, "fn spawn_fixed_fast_pool(", "hands.restricts_slot(slot, moving_width)"),
        // On-screen pictures follow the photo-view gesture's route, rule on or off.
        (main, "fn spawn_fixed_thumb_pool_with(", "route_now(thumb_width::moving())"),
        (main, "fn spawn_fixed_thumb_pool_with(", "visible_lane::place(lane, thumb_width::moving, route_now"),
        (main, "fn elastic_pool_worker(", "let hands = hands_clock::now()"),
        (main, "fn elastic_pool_worker(", "hands.restricts_slot(slot, moving_width)"),
        (main, "fn elastic_pool_worker(", "try_take_for(restricted)"),
        (library, "fn work(shared:", "let hands = crate::hands_clock::now()"),
        (library, "fn work(shared:", "st.next_read(hands)"),
        (library, "fn next_read(", "hands.ahead_width(self.width, self.moving_width)"),
        (folders, "fn choose(", "ahead_width(self.stage, crate::hands_clock::now()"),
        (folders, "fn held(", "held_at(gates, wait, drive, on_screen, crate::hands_clock::now())"),
    ] {
        let body = source.split_once(function).expect(function).1.split("\n}").next().unwrap();
        assert!(body.contains(connection), "{function} must use {connection}");
    }
}
