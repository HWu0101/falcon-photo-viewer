//! Rows for the instruments of `late_frames.rs`: the step clock's blame, the threshold that follows the screen, the
//! recorder's one line for a late picture and none for a good one, what the switch costs when it is off, the callback
//! line, the counts; and the app's three heavy primitives naming the line that asked for them (`ui_thread`).

use crate::late_frames::*;
use std::cell::Cell;
use std::time::{Duration, Instant};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A fixed table of counts, read like the app's own. It counts how often it is read.
struct Fixed(Vec<(&'static str, u64)>, Cell<u32>);
impl Fixed {
    fn new(counts: Vec<(&'static str, u64)>) -> Self {
        Self(counts, Cell::new(0))
    }
}
impl Counts for Fixed {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn at(&self, i: usize) -> (&'static str, u64) {
        self.1.set(self.1.get() + 1);
        self.0[i]
    }
}

fn shown(at: Instant) -> Presented {
    Presented { at, wanted_at: None, animating: false }
}

/// 120 Hz: late is over 12.5 ms.
const LIMIT_120: u64 = 12_500;

/// The person's view: when the Folders panel's step is the slow one, the log names the Folders panel, not the perf log
/// that follows it. Falsifier: in `StepClock::mark_at`, book the span under the label of the mark BEFORE it (the bug the
/// shared `perf_log` label was): `front_page` or `library_export` is blamed.
#[test]
fn a_slow_step_is_blamed_by_its_own_name() {
    let t0 = Instant::now();
    let mut steps = StepClock::start(t0, true, true);
    let mut at = t0;
    for (label, took_us) in [
        ("l2_pressure", 40), ("glass_trial", 30), ("roll", 900), ("title_row", 60), ("row_menu", 80), ("pinned", 50),
        ("front_page", 700), ("folders_panel", 21_000), ("library_events", 20), ("library_export", 300),
        ("library_file_ops", 200), ("perf_log", 10),
    ] {
        at += Duration::from_micros(took_us);
        steps.mark_at(label, at);
    }
    assert_eq!(steps.worst(), ("folders_panel", 21_000));
    assert!(steps.slowest_six().starts_with(" folders_panel=21.0ms roll=0.9ms front_page=0.7ms"), "{}", steps.slowest_six());
    // Without FALCON_TICK_PROF nothing is kept but the winner.
    let mut plain = StepClock::start(t0, true, false);
    plain.mark_at("a", t0 + ms(1));
    plain.mark_at("b", t0 + ms(4));
    assert_eq!(plain.worst(), ("b", 3_000));
    assert_eq!(plain.slowest_six(), "");
}

/// One dropped picture is a gap of two refresh periods: over the threshold at each rate, while a picture on time (one
/// period) is under it. A screen that gives no rate is taken as 60 Hz, also after a screen that gave one.
/// Falsifiers: return the old fixed 20 000 µs: one dropped picture at 120 Hz (16.7 ms) and at 144 Hz (13.9 ms) is not
/// late. Keep the last good rate when a reading is unknown (`refresh_reading`): the 120 Hz limit stays on the new screen.
#[test]
fn the_late_threshold_follows_the_screen_at_60_120_and_144_hz() {
    assert_eq!(late_threshold_us_at(60_000), 25_000);
    assert_eq!(late_threshold_us_at(120_000), 12_500);
    assert_eq!(late_threshold_us_at(144_000), 10_416);
    assert_eq!(late_threshold_us_at(0), 25_000, "until the screen has answered: 60 Hz");
    for mhz in [59_940u32, 60_000, 120_000, 144_000, 240_000] {
        let period = 1_000_000_000 / u64::from(mhz);
        assert!(period < late_threshold_us_at(mhz), "{mhz}: a picture on time");
        assert!(2 * period > late_threshold_us_at(mhz), "{mhz}: one dropped picture");
    }
    // A known screen, then one that reports nothing, or zero (this row is the only one that sets the app's rate).
    set_refresh_mhz(Some(120_000));
    assert_eq!(late_threshold_us(), 12_500);
    set_refresh_mhz(None);
    assert_eq!(late_threshold_us(), 25_000, "an unknown rate after a known one is 60 Hz, not the old screen's");
    set_refresh_mhz(Some(144_000));
    set_refresh_mhz(Some(0));
    assert_eq!(late_threshold_us(), 25_000);
}

/// The screen's rate is asked for only while something uses it, and then when it can have changed: once at first, and
/// when the display the window is on is resolved anew. A resize drag of 500 ticks asks nothing.
/// Falsifier: read whenever the monitor probe is due (drop `!read_before ||` and `in_use &&`): the drag asks 500 times.
#[test]
fn a_resize_asks_for_no_refresh_rate_and_a_move_to_another_screen_asks_once() {
    let drag = |in_use: bool, read_before: bool| (0..500).filter(|_| refresh_read_due_if(in_use, read_before, false)).count();
    assert_eq!(drag(true, true), 0, "a resize drag with the recorder on");
    assert_eq!(drag(false, false), 0, "nobody uses the rate: never read, not even once");
    assert!(!refresh_read_due_if(false, true, true), "nobody uses the rate: a new screen is not asked either");
    assert!(refresh_read_due_if(true, false, false), "the first reading once something uses it");
    assert!(refresh_read_due_if(true, true, true), "the window's display was resolved anew: one reading");
    assert_eq!(mode_of(0), Mode::Off);
    // The frame profile's window is closed when the limit changes, so its `late>` label is the limit of every gap in it.
    assert!(!crate::support::frame_limit_changed(0, 12_500), "the first gap opens the window");
    assert!(!crate::support::frame_limit_changed(12_500, 12_500));
    assert!(crate::support::frame_limit_changed(12_500, 25_000), "120 Hz, then 60 Hz: the 120 Hz gaps are written first");
}

/// With the switch off (Diagnostic logging off, a release build, no lever) a tick's finer marks and its hand-over, a
/// draw hook and a wrapped callback of 9 ms read no clock and reach no recorder; with it on they do.
/// Falsifier: read the clock in `draw_if`, `callback_if` or `mark_fine` before the switch is looked at.
#[test]
fn with_the_switch_off_a_tick_a_draw_hook_and_a_callback_read_no_clock() {
    let before = clocks_read();
    let mut steps = StepClock::start(Instant::now(), false, false);
    for label in ["glass_trial", "roll", "title_row", "row_menu", "pinned", "front_page", "folders_panel", "library_events", "library_export", "library_file_ops"] {
        steps.mark_fine(label);
    }
    assert_eq!(steps.worst(), ("", 0), "the finer spans stay in the next label, as before");
    assert!(!steps.recording());
    tick_done(&steps, 90, "");
    assert_eq!(draw_if(false, "roll", || 7), 7);
    {
        let _t = callback_if(false, "a slow callback");
        std::thread::sleep(ms(9));
    }
    assert_eq!(clocks_read() - before, 0);
    // On: the same calls are timed.
    let mut steps = StepClock::start(Instant::now(), true, false);
    steps.mark_fine("roll");
    assert_eq!(draw_if(true, "roll", || 7), 7);
    drop(callback_if(true, "a quick callback"));
    assert_eq!(clocks_read() - before, 5, "one mark, a hook's two ends, a callback's two ends");
    // FALCON_TICK_PROF alone reads the finer marks too.
    let mut steps = StepClock::start(Instant::now(), false, true);
    steps.mark_fine("roll");
    assert!(steps.slowest_six().starts_with(" roll="));
}

/// A panel slides (Slint animates) on a 120 Hz screen: the pictures 8 ms apart write nothing; the one that comes 30 ms
/// after its neighbour writes ONE line that names the slowest step, the slowest draw hook, the last callback and what
/// each count moved by since the picture before. Each count is read once for each picture: the value the line is
/// written from is the next picture's baseline.
/// Falsifiers: in `Recorder::present`, do not reset the per-picture figures (`forget_work`, `base`): the line after the
/// good pictures still names the first picture's step and counts. Read the counts a second time for the baseline: the
/// table is read twice for the late picture.
#[test]
fn a_late_picture_writes_one_line_that_names_what_ran_and_a_good_one_writes_none() {
    let t0 = Instant::now();
    let mut r = Recorder::default();
    let mut counts = Fixed::new(vec![("list_rebuilds", 4), ("list_rows", 900), ("programs", 7)]);
    let moving = |at| Presented { at, wanted_at: None, animating: true };
    // The first picture has none before it; work before it must not leak into the late one's line.
    r.tick_done(("apply_scan", 90_000), 95_000, "");
    assert_eq!(r.present(moving(t0), LIMIT_120, true, &counts), (None, None));
    for k in 1..=5u64 {
        r.tick_done(("film", 300), 900, "");
        r.draw_done("roll", 400);
        r.render_end(2_000, None, LIMIT_120, true, &counts);
        let (gap, line) = r.present(moving(t0 + ms(8 * k)), LIMIT_120, true, &counts);
        assert_eq!((gap, line), (Some(8_000), None), "picture {k} is on time");
    }
    // The late picture: a click 20 ms before it, a 6 ms callback, a tick whose Folders panel step took 21 ms.
    let late_at = t0 + ms(40 + 30);
    r.input(late_at - ms(20));
    r.callback_done("fold", 6_000, late_at - ms(14));
    r.tick_done(("folders_panel", 21_000), 22_500, "");
    r.draw_done("front_page", 1_200);
    r.draw_done("glass_plan", 300);
    r.render_end(4_000, None, LIMIT_120, true, &counts);
    counts.0 = vec![("list_rebuilds", 5), ("list_rows", 1_093), ("programs", 7)];
    counts.1.set(0);
    let (gap, line) = r.present(moving(late_at), LIMIT_120, true, &counts);
    assert_eq!(gap, Some(30_000));
    assert_eq!(
        line.as_deref(),
        Some("late: wait=30.0ms gap=30.0ms limit=12.5ms why=moving:animation input=20ms_ago tick=folders_panel:21.0ms \
              ticks=1/22.5ms draw=front_page:1.2ms render=4.0ms callback=fold:6.0ms,14ms_ago list_rebuilds=1 \
              list_rows=193 programs=0")
    );
    assert_eq!(counts.1.get(), 3, "each of the three counts is read once: the printed value is the next baseline");
    // The next picture, on time, writes nothing; a disarmed recorder (the frame profile alone) never writes.
    assert_eq!(r.present(moving(late_at + ms(8)), LIMIT_120, true, &counts).1, None);
    assert_eq!(r.present(moving(late_at + ms(60)), LIMIT_120, false, &counts), (Some(52_000), None));
}

/// Falcon draws on demand, so rest is not lateness, and the idle ticks of a rest are not held against the click that
/// ends it. After ten seconds of rest (80 idle ticks): a click whose picture comes 6 ms later is on time; a click whose
/// callback works for 30 ms before the picture is late and says so; a held arrow whose next photo took 30 ms to decode
/// on a worker (the interface thread did 1 ms meanwhile) is not; and a picture that was asked for and shown 30 ms later
/// is late whoever was busy.
/// Falsifiers: start the wait at the picture before in every case (`since(before)`): the first row writes a ten-second
/// "late" line. Keep the rest's ticks at the first input (`forget_work` not called in `input`): the held arrow is
/// written, with the rest's ticks on its line.
#[test]
fn the_wait_starts_when_the_picture_was_wanted() {
    let t0 = Instant::now();
    let counts = Fixed::new(Vec::new());
    let rested = |r: &mut Recorder| {
        *r = Recorder::default();
        r.present(shown(t0), LIMIT_120, true, &counts);
        for _ in 0..80 {
            assert_eq!(r.tick_done(("display", 40), 90, ""), None);
        }
        t0 + ms(10_000)
    };
    let mut r = Recorder::default();
    // A click after rest, its picture 6 ms later.
    let click = rested(&mut r);
    r.input(click);
    assert_eq!(r.present(Presented { at: click + ms(6), wanted_at: Some(click + ms(1)), animating: false }, LIMIT_120, true, &counts).1, None);
    // A click whose callback takes 30 ms, then asks for its picture, shown 3 ms after.
    let click = rested(&mut r);
    r.input(click);
    r.callback_done("fold", 30_000, click + ms(30));
    let shown_at = click + ms(33);
    let line = r.present(Presented { at: shown_at, wanted_at: Some(click + ms(30)), animating: false }, LIMIT_120, true, &counts).1.expect("late");
    assert!(line.starts_with("late: wait=33.0ms gap=10033.0ms limit=12.5ms why=input input=33ms_ago tick=- ticks=0/0.0ms draw=- render=0.0ms callback=fold:30.0ms,3ms_ago"), "{line}");
    // A held arrow: the key 30 ms ago, the photo decoded elsewhere, asked for and shown within 4 ms; 1 ms of tick.
    let key = rested(&mut r);
    r.input(key);
    r.tick_done(("display", 600), 1_000, "key-hold");
    assert_eq!(r.present(Presented { at: key + ms(34), wanted_at: Some(key + ms(30)), animating: false }, LIMIT_120, true, &counts).1, None);
    // Asked for, and shown 30 ms later, within 300 ms of input before the picture before.
    let click = rested(&mut r);
    r.input(click);
    r.present(shown(click + ms(5)), LIMIT_120, true, &counts);
    let line = r.present(Presented { at: click + ms(45), wanted_at: Some(click + ms(15)), animating: false }, LIMIT_120, true, &counts).1.expect("late");
    assert!(line.starts_with("late: wait=30.0ms gap=40.0ms limit=12.5ms why=input input=45ms_ago"), "{line}");
    // No input for a second and nothing moving: a slow picture nobody is waiting on is not written.
    let quiet = rested(&mut r);
    assert_eq!(r.present(Presented { at: quiet + ms(40), wanted_at: Some(quiet), animating: false }, LIMIT_120, true, &counts).1, None);
}

/// The filmstrip glides on the tick's clock, which asks for a picture every 16 ms. On a 120 Hz screen those pictures
/// are 16 ms apart, over the 12.5 ms limit, and each of them is on time (shown 4 ms after it was asked for): no `late:`
/// line. The run is said once, when it ends, as `tick-paced:`. A picture of the same glide that really was asked for
/// and shown 20 ms later is late. The first and the last picture of a motion are judged by when they were asked for.
/// Falsifiers: take the gap as the wait while the tick moves something (`tick_moves` in `animated`): every picture of
/// the glide is written as late. Judge only with motion at BOTH pictures (`self.was_moving &&`): the last picture of the
/// animation is not written.
#[test]
fn tick_paced_motion_is_not_late_and_a_picture_asked_for_and_shown_late_is() {
    let t0 = Instant::now();
    let counts = Fixed::new(Vec::new());
    let mut r = Recorder::default();
    let asked_4ms_before = |at: Instant| Presented { at, wanted_at: Some(at - ms(4)), animating: false };
    assert_eq!(r.tick_done(("film", 200), 500, "strip-glide"), None);
    r.present(asked_4ms_before(t0), LIMIT_120, true, &counts);
    for k in 1..=5u64 {
        assert_eq!(r.tick_done(("film", 200), 500, "strip-glide"), None);
        assert_eq!(r.present(asked_4ms_before(t0 + ms(16 * k)), LIMIT_120, true, &counts), (Some(16_000), None), "picture {k}");
    }
    // One picture of the glide asked for at its tick and shown 20 ms later: a picture of the screen was skipped.
    r.tick_done(("film", 200), 500, "strip-glide");
    let at = t0 + ms(16 * 5 + 24);
    let line = r.present(Presented { at, wanted_at: Some(at - ms(20)), animating: false }, LIMIT_120, true, &counts).1.expect("late");
    assert!(line.starts_with("late: wait=20.0ms gap=24.0ms limit=12.5ms why=moving:strip-glide input=- tick=film:0.2ms"), "{line}");
    // The glide ends: one line for the run (seven pictures; five came over the limit after their neighbour, on time).
    assert_eq!(r.tick_done(("film", 200), 500, "").as_deref(), Some("tick-paced: strip-glide pictures=7 over_limit=5 limit=12.5ms"));
    assert_eq!(r.tick_done(("film", 200), 500, ""), None, "said once");
    // On a 60 Hz screen the same glide is within the limit: nothing to say.
    let mut r = Recorder::default();
    for k in 0..6u64 {
        r.tick_done(("film", 200), 500, "strip-glide");
        assert_eq!(r.present(asked_4ms_before(t0 + ms(16 * k)), 25_000, true, &counts).1, None);
    }
    assert_eq!(r.tick_done(("film", 200), 500, ""), None);
    // Both edges of a motion, with no input: the first picture of an animation asked for 30 ms before it was shown,
    // and the last one (the animation has ended at it) asked for 30 ms before.
    let mut r = Recorder::default();
    r.present(shown(t0), LIMIT_120, true, &counts);
    let first = Presented { at: t0 + ms(5_030), wanted_at: Some(t0 + ms(5_000)), animating: true };
    let line = r.present(first, LIMIT_120, true, &counts).1.expect("the first picture of a motion is judged");
    assert!(line.starts_with("late: wait=30.0ms gap=5030.0ms limit=12.5ms why=moving:animation input=-"), "{line}");
    let last = Presented { at: t0 + ms(5_070), wanted_at: Some(t0 + ms(5_040)), animating: false };
    let line = r.present(last, LIMIT_120, true, &counts).1.expect("the last picture of a motion is judged");
    assert!(line.starts_with("late: wait=30.0ms gap=40.0ms limit=12.5ms why=moving:animation input=-"), "{line}");
    assert_eq!(r.present(Presented { at: t0 + ms(5_110), wanted_at: Some(t0 + ms(5_080)), animating: false }, LIMIT_120, true, &counts).1, None, "at rest again");
}

/// Without the frame trace (a debug build with Diagnostic logging off) the rendering notifier is the source of
/// pictures: a picture is closed when ITS drawing has ended, so a draw hook of 30 ms is on its own picture's line and
/// not on the next one's. And a change of the switch starts a fresh series: the first picture after Diagnostic logging
/// is switched has no picture before it, whatever ran and however long it was off.
/// Falsifiers: in `Recorder::render_end`, close the picture before its drawing is added (`present` first): the line
/// says `render=0.0ms`. Make `Recorder::series` keep the old series: the first picture after the switch is written as
/// a 60-second wait.
#[test]
fn a_picture_is_closed_after_its_own_drawing_and_a_switch_change_starts_a_fresh_series() {
    let t0 = Instant::now();
    let counts = Fixed::new(Vec::new());
    let mut r = Recorder::default();
    r.series(1);
    assert_eq!(r.render_end(900, Some(shown(t0)), LIMIT_120, true, &counts), (None, None));
    // A click; the picture's own hooks and drawing take 31 ms; it is closed as they end.
    let click = t0 + ms(2_000);
    r.input(click);
    r.draw_done("roll", 30_000);
    let (gap, line) = r.render_end(31_000, Some(shown(click + ms(32))), LIMIT_120, true, &counts);
    assert_eq!(gap, Some(2_032_000));
    let line = line.expect("the slow drawing is this picture's");
    assert!(line.starts_with("late: wait=32.0ms gap=2032.0ms limit=12.5ms why=input input=32ms_ago tick=- ticks=0/0.0ms draw=roll:30.0ms render=31.0ms"), "{line}");
    // The next picture, 8 ms of its own, carries nothing over.
    r.input(click + ms(40));
    assert_eq!(r.render_end(800, Some(shown(click + ms(48))), LIMIT_120, true, &counts).1, None);
    // With the frame trace, the drawing only adds to the record: the trace's present closes it.
    assert_eq!(r.render_end(800, None, LIMIT_120, true, &counts), (None, None));
    // Diagnostic logging is switched while a person is at it: a minute of ticks and a callback lie between.
    for _ in 0..500 {
        r.tick_done(("display", 40), 90, "");
    }
    r.callback_done("settings", 40_000, click + ms(60_000));
    r.input(click + ms(60_000));
    r.series(2);
    assert_eq!(r.present(Presented { at: click + ms(60_010), wanted_at: Some(click + ms(60_005)), animating: true }, LIMIT_120, true, &counts), (None, None));
    assert_eq!(r.present(Presented { at: click + ms(60_018), wanted_at: Some(click + ms(60_011)), animating: true }, LIMIT_120, true, &counts), (Some(8_000), None));
    r.series(2);
    let line = r.present(Presented { at: click + ms(60_048), wanted_at: Some(click + ms(60_019)), animating: true }, LIMIT_120, true, &counts).1.expect("late");
    assert!(line.starts_with("late: wait=30.0ms gap=30.0ms limit=12.5ms why=moving:animation input=- tick=- ticks=0/0.0ms"), "the same series goes on: {line}");
}

/// A run of late pictures cannot flood the log: twenty lines in a second, the rest counted on the next line written.
/// Falsifier: never reset `lines` when the second ends: no line after the first twenty.
#[test]
fn a_run_of_late_pictures_writes_at_most_twenty_lines_a_second() {
    let t0 = Instant::now();
    let counts = Fixed::new(Vec::new());
    let mut r = Recorder::default();
    let moving = |at| Presented { at, wanted_at: None, animating: true };
    r.present(moving(t0), LIMIT_120, true, &counts);
    let written = (1..=30u64).filter(|k| r.present(moving(t0 + ms(30 * k)), LIMIT_120, true, &counts).1.is_some()).count();
    assert_eq!(written, 20);
    let line = r.present(moving(t0 + ms(30 * 30 + 200)), LIMIT_120, true, &counts).1.expect("the next second writes again");
    assert!(line.ends_with(" unwritten=10"), "{line}");
}

/// Falsifier: compare against 80 000 µs: the 8 ms callback is not written.
#[test]
fn a_callback_at_or_over_8_ms_is_written_with_its_name() {
    assert_eq!(callback_line("fold", 7_999), None);
    assert_eq!(callback_line("fold", 8_000).as_deref(), Some("callback: fold took 8.0 ms on the interface thread"));
    assert_eq!(callback_line("sort_pick", 41_300).as_deref(), Some("callback: sort_pick took 41.3 ms on the interface thread"));
    let mut r = Recorder::default();
    r.callback_done("pin", 2_000, Instant::now());
    r.draw_done("roll", 900);
    r.draw_done("glass_plan", 300);
    assert_eq!(r.take_worst_draw(), ("roll", 900));
    assert_eq!(r.take_worst_draw(), ("", 0), "taken once for each perf: line");
}

/// A count is one line where the work happens; the same name is the same count from anywhere, and another crate's
/// number is read through its accessor. Falsifier: make `counter` hand out a new cell on every call: the two adds
/// below land in different cells.
#[test]
fn a_count_is_added_in_one_line_and_read_by_name() {
    fn from_elsewhere() -> u64 {
        41
    }
    let before = counter("test_rows_written").load(std::sync::atomic::Ordering::Relaxed);
    count!("test_rows_written");
    count!("test_rows_written", 192usize);
    assert_eq!(counter("test_rows_written").load(std::sync::atomic::Ordering::Relaxed) - before, 193);
    source("test_from_elsewhere", from_elsewhere);
    let table = table();
    let found = |name: &str| (0..table.len()).map(|i| table.at(i)).find(|(n, _)| *n == name).map(|(_, v)| v);
    assert_eq!(found("test_from_elsewhere"), Some(41));
    assert_eq!(found("test_rows_written").map(|v| v - before), Some(193));
}

/// The cost of the instruments themselves, printed for the report (`--ignored --nocapture`): one tick's ten finer marks
/// and its hand-over, one picture's timed draw hooks and its two ends, one good picture's bookkeeping over the app's
/// counts, one timed callback; each with the switch off beside it.
#[test]
#[ignore = "a measurement: prints the instruments' own cost"]
fn measure_the_instruments_own_cost() {
    register_sources();
    let n = 200_000u32;
    let per = |total: Duration, n: u32| total.as_nanos() as f64 / f64::from(n);
    let mut sink = 0u32;
    for on in [false, true] {
        let t = Instant::now();
        for _ in 0..n {
            let mut steps = StepClock::start(Instant::now(), on, false);
            for _ in 0..10 {
                steps.mark_fine("step");
            }
            sink = sink.wrapping_add(steps.worst().1);
            if on {
                let mut r = Recorder::default();
                std::hint::black_box(r.tick_done(steps.worst(), 100, ""));
            }
        }
        println!("LAG1-COST switch {on}: one tick's ten finer marks and its hand-over: {:.0} ns", per(t.elapsed(), n));
        let t = Instant::now();
        for _ in 0..n {
            for name in ["device_scale", "strip", "front_page", "pinned", "edge_switch", "roll", "glass_plan", "glass_after"] {
                sink = sink.wrapping_add(draw_if(on, name, || 1));
            }
        }
        println!("LAG1-COST switch {on}: one picture's seven draw hooks: {:.0} ns", per(t.elapsed(), n));
        let t = Instant::now();
        for _ in 0..n {
            let _t = callback_if(on, "measure");
        }
        println!("LAG1-COST switch {on}: one wrapped callback: {:.0} ns", per(t.elapsed(), n));
    }
    let table = table();
    let mut r = Recorder::default();
    let start = Instant::now();
    let t = Instant::now();
    for k in 0..n {
        let at = start + Duration::from_micros(8_000 * u64::from(k));
        std::hint::black_box(r.present(Presented { at, wanted_at: None, animating: true }, LIMIT_120, true, table));
    }
    println!("LAG1-COST switch true: one good picture in the recorder ({} counts): {:.0} ns", table.len(), per(t.elapsed(), n));
    let t = Instant::now();
    for _ in 0..n {
        count!("test_cost");
    }
    println!("LAG1-COST one count (any switch): {:.1} ns (sink {sink})", per(t.elapsed(), n));
}
