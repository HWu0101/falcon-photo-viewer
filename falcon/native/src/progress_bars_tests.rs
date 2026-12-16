//! THE PROGRESS BARS, PICTURE BY PICTURE (the lag round, 1 December 2026; the owner's report, section 4: "Progress bars
//! (reading dates, export) stutter because their motion restarts 62 times a second"). The reading line's bar and the
//! export card's bar under the Slint testing backend: the counts are given at every tick (16 ms) as the tick gives them
//! (`bar_ease::Bars::to`), and each picture of a 60, 120 or 144 Hz screen is drawn as the window's "before rendering"
//! hook draws it (`bar_ease::before_picture` at the picture's time); the bar's width is read from the window.

use crate::bar_ease::{before_picture, Bars, Which, EASE};
use crate::test_rig::{boot_moving, flush, frame, rect_of};
use crate::ui;
use std::time::{Duration, Instant};

const TICK_US: u64 = 16_000;

/// The bar `id`'s drawn width at every picture of a `hz` screen from the first tick to `ticks` ticks later, the tick
/// giving `value(k)` at tick `k` (0, 16 ms, 32 ms, ...); also the ticks whose value moved the bar's target.
fn pictures(app: &ui::MainWindow, which: Which, id: &str, hz: u32, ticks: usize, value: impl Fn(usize) -> f32) -> (Vec<f32>, Vec<usize>) {
    let t0 = Instant::now();
    let pic_us = 1_000_000 / hz as u64;
    let end = ticks as u64 * TICK_US;
    let (mut widths, mut changed) = (Vec::new(), Vec::new());
    let (mut k, mut p, mut last) = (0usize, 1u64, f32::NAN);
    while p * pic_us <= end {
        let next_tick = k as u64 * TICK_US;
        if next_tick <= p * pic_us && k <= ticks {
            let v = value(k);
            if v != last {
                changed.push(k);
                last = v;
            }
            Bars::to(app, which, t0 + Duration::from_micros(next_tick), v);
            k += 1;
            continue;
        }
        before_picture(app, t0 + Duration::from_micros(p * pic_us));
        flush();
        frame(app);
        widths.push(rect_of(app, id).map_or(0.0, |r| r.2));
        p += 1;
    }
    (widths, changed)
}

/// The per-picture steps of the bar in screen pixels at 150 % over the pictures after `skip` (only where it moved):
/// the smallest, the largest, their mean, and how many of the pictures moved it. A bar that never moved has no step:
/// its smallest is 0.
fn steps(widths: &[f32], skip: usize) -> (f32, f32, f32, usize) {
    let s: Vec<f32> = widths[skip..].windows(2).map(|w| (w[1] - w[0]) * 1.5).filter(|d| *d > 0.0).collect();
    let lo = if s.is_empty() { 0.0 } else { s.iter().copied().fold(f32::MAX, f32::min) };
    let hi = s.iter().copied().fold(0.0, f32::max);
    (lo, hi, s.iter().sum::<f32>() / s.len().max(1) as f32, s.len())
}

/// The reading line on screen at 0 of `total`, its bar at 0.
fn reading(total: usize) -> ui::MainWindow {
    let app = boot_moving(1280.0, 800.0);
    app.set_dates_reading_text(crate::support::date_card_text(0, total).into());
    app.set_dates_reading_show(true);
    Bars::snap(&app, Which::Reading, 0.0);
    flush();
    frame(&app);
    app
}

/// The export card on screen at 0 of `total`.
fn export(total: i32) -> ui::MainWindow {
    let app = boot_moving(1280.0, 800.0);
    app.set_export_total(total);
    app.set_export_done(0);
    app.set_export_running(true);
    Bars::snap(&app, Which::Export, 0.0);
    flush();
    frame(&app);
    app
}

/// THE MEASURE (run by name): as before this round's change (the same cases, the same printout).
#[test]
#[ignore = "a measurement; run by name"]
fn measure_the_bars_per_picture() {
    for (label, total, secs) in [("reading 5000 in 3 s", 5000usize, 3.0f32), ("reading 45000 in 120 s", 45000, 120.0)] {
        for hz in [60u32, 120, 144] {
            let app = reading(total);
            let ticks = 100;
            let (w, changed) = pictures(&app, Which::Reading, "MainWindow::datesbarfill", hz, ticks, |k| {
                let done = ((k as f32 * 0.016 / secs) * total as f32) as usize;
                done as f32 / total as f32
            });
            let (lo, hi, mean, _) = steps(&w, w.len() / 4);
            println!("LAG13-BARS {label} at {hz} Hz: steps {lo:.3}..{hi:.3} screen px (mean {mean:.3}, largest/smallest {:.2}); {} target changes in {ticks} ticks", hi / lo.max(1e-6), changed.len());
        }
    }
    for (label, every_ticks) in [("export, a photo every 40 ms", 2.5f32), ("export, a photo every 128 ms", 8.0)] {
        for hz in [60u32, 120, 144] {
            let app = export(40);
            let ticks = 100;
            let (w, changed) = pictures(&app, Which::Export, "MainWindow::expbarfill", hz, ticks, |k| ((k as f32 / every_ticks) as i32).min(40) as f32);
            let (lo, hi, mean, _) = steps(&w, 0);
            println!("LAG13-BARS {label} at {hz} Hz: steps {lo:.3}..{hi:.3} screen px (mean {mean:.3}, largest/smallest {:.2}); {} target changes in {ticks} ticks", hi / lo.max(1e-6), changed.len());
        }
    }
}

/// THE READING LINE'S BAR NEVER RESTARTS ITS EASE WHILE COUNTS ARRIVE EVERY TICK. 5000 photos read in 3 s: the count
/// moves at every tick. On a 120 Hz and a 144 Hz screen, once the first change's 120 ms have passed, the bar's step
/// from one picture to the next is the same within 15 % (an ease started again at every count made it alternate
/// between about one and two). And a change alone still moves as Slint's `ease` over 120 ms moved it.
///
/// The bar must move at most pictures: a still bar has no uneven step and would pass the evenness alone (the Opus
/// review of 2 December).
///
/// FALSIFIERS (each seen red): bar_ease.rs `Bar::to`, "the bar's steps": each change starts one ease again from where
/// the bar stands (`let (at, _) = self.at(now); self.moving.clear(); self.moving.push_back((now, value - at));`);
/// bar_ease.rs `write`, "the bar moves": the reading bar is written only when no ease runs (a still bar while counts
/// arrive).
#[test]
fn the_reading_lines_bar_never_restarts_its_ease_while_counts_arrive_every_tick() {
    for hz in [120u32, 144] {
        let app = reading(5000);
        let (w, _) = pictures(&app, Which::Reading, "MainWindow::datesbarfill", hz, 80, |k| ((k as f32 * 0.016 / 3.0) * 5000.0) as usize as f32 / 5000.0);
        let skip = (EASE.as_micros() as u64 * hz as u64 / 1_000_000) as usize + 1;
        let (lo, hi, _, moved) = steps(&w, skip);
        let pictures = w.len() - skip - 1;
        assert!(moved * 10 >= pictures * 9, "at {hz} Hz: the bar moves at (nearly) every picture while counts arrive every tick ({moved} of {pictures})");
        assert!(lo > 0.0 && hi / lo <= 1.15, "at {hz} Hz: the bar's steps are even while counts arrive every tick ({lo:.3}..{hi:.3} screen px)");
    }
    // One change alone: at 30, 60 and 90 ms of its 120, where Slint's `ease` put it; at 120 ms at the value.
    let app = reading(100);
    let t0 = Instant::now();
    Bars::to(&app, Which::Reading, t0, 0.5);
    for ms in [30u64, 60, 90, 120] {
        before_picture(&app, t0 + Duration::from_millis(ms));
        let p = ms as f32 / 120.0;
        let want = 0.5 * i_slint_core::animations::easing_curve(&i_slint_core::animations::EasingCurve::CubicBezier([0.25, 0.1, 0.25, 1.0]), p);
        assert!((app.get_dates_reading_frac() - want).abs() < 1e-5, "a change alone at {ms} ms: {} (Slint's ease: {want})", app.get_dates_reading_frac());
    }
    assert_eq!(app.get_dates_reading_frac(), 0.5, "a change alone ends at its value");
}

/// THE BAR NEVER SHOWS MORE THAN THE TRUE VALUE, NEVER MOVES BACK, AND ENDS EXACTLY FULL. Counts that come unevenly
/// (several in one tick, then none for a while, then a burst), on the reading line and on the export card: at every
/// picture the bar stands at or below the last value given and at or after where it stood the picture before; 120 ms
/// after the last count it is exactly full, its width the track's.
///
/// FALSIFIER (bar_ease.rs `Bar::at`, seen red: "more than the true value"): an ease that overshoots
/// (`1.3 * ease(...)` in place of `ease(...)`).
#[test]
fn the_bar_never_shows_more_than_the_true_value_and_ends_exactly_full() {
    let counts = [0usize, 0, 3, 3, 3, 40, 41, 41, 41, 41, 90, 90, 91, 200, 200, 200, 200, 350, 351, 351, 500];
    for which in [Which::Reading, Which::Export] {
        let (app, id, track) = match which {
            Which::Reading => (reading(500), "MainWindow::datesbarfill", "MainWindow::datesbartrack"),
            Which::Export => (export(500), "MainWindow::expbarfill", "MainWindow::expbartrack"),
        };
        let shown = |app: &ui::MainWindow| match which {
            Which::Reading => app.get_dates_reading_frac() * 500.0,
            Which::Export => app.get_export_bar_done(),
        };
        let t0 = Instant::now();
        let (mut last, mut next) = (0.0f32, 0usize);
        for p in 1..=((counts.len() as u64 * 16 + 200) * 120 / 1000) {
            let t_us = p * 1_000_000 / 120;
            // The ticks up to this picture, each once and in order.
            while next < counts.len() && next as u64 * TICK_US <= t_us {
                let v = match which {
                    Which::Reading => counts[next] as f32 / 500.0,
                    Which::Export => counts[next] as f32,
                };
                Bars::to(&app, which, t0 + Duration::from_micros(next as u64 * TICK_US), v);
                next += 1;
            }
            before_picture(&app, t0 + Duration::from_micros(t_us));
            let given = counts[((t_us / TICK_US) as usize).min(counts.len() - 1)] as f32;
            let now = shown(&app);
            assert!(now <= given + 1e-3, "more than the true value: {now} with {given} given ({t_us} us)");
            assert!(now >= last - 1e-4, "the bar moved back: {last} to {now} ({t_us} us)");
            last = now;
        }
        assert_eq!(shown(&app), 500.0, "the bar ends exactly full");
        flush();
        frame(&app);
        let (bar, track) = (rect_of(&app, id).expect("the bar"), rect_of(&app, track).expect("its track"));
        assert!(track.2 > 0.0 && bar.2 == track.2, "the full bar's width is its track's ({} of {})", bar.2, track.2);
    }
}

/// A BAR THAT IS NOT ON SCREEN ASKS FOR NO PICTURES, AND COMES BACK AT ITS LATEST VALUE. The reading line eases; the
/// export starts, and its card takes the reading line's place (the line is not mounted while it runs); the read goes
/// on. While hidden, the counts move the bar's value but no picture is asked for (`before_picture` says nothing
/// moves); when the export ends and the line comes back, its bar stands at the latest value at once, as before this
/// round the newly mounted bar did (Codex review 118).
///
/// FALSIFIER (bar_ease.rs, seen red: "a hidden bar asks for pictures"): the bars ease whether shown or not (the two
/// `shown` checks in `Bars::to` and `before_picture` removed).
#[test]
fn a_bar_that_is_not_shown_asks_for_no_pictures_and_comes_back_at_its_latest_value() {
    let app = reading(500);
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    Bars::to(&app, Which::Reading, at(0), 0.1);
    assert!(before_picture(&app, at(30)), "a shown bar eases");
    app.set_export_total(10);
    app.set_export_running(true);
    Bars::snap(&app, Which::Export, 0.0);
    flush();
    assert!(!app.get_dates_bar_shown(), "the export card takes the reading line's place");
    for (k, v) in [(32u64, 0.2f32), (48, 0.3), (64, 0.4)] {
        Bars::to(&app, Which::Reading, at(k), v);
        assert!(!before_picture(&app, at(k + 8)), "a hidden bar asks for no picture ({k} ms)");
    }
    app.set_export_running(false);
    flush();
    assert!(app.get_dates_bar_shown(), "the reading line is back");
    assert!(!before_picture(&app, at(80)), "nothing eases when it comes back");
    assert_eq!(app.get_dates_reading_frac(), 0.4, "it comes back at its latest value");
}

/// COPY PICKS ON EXPORT'S CARD (the owner, 6 December 2026: "when doing copy picks there's no progress bar like export,
/// add it"): the same card, fed by Copy picks' counts (`export-copying`), shows its title, its count and its bar as
/// Export's, and ends as Export's; it has no phase line and no Cancel (Copy picks has no phase and no stop). Export's
/// card keeps both. The words on the card are read in the window.
///
/// FALSIFIER (run red): `main_window.slint`, the Cancel's `if !root.export-copying` dropped ("no Cancel").
#[test]
fn copy_picks_shows_export_s_card_with_its_count_and_bar_and_no_cancel() {
    use i_slint_backend_testing::ElementHandle as E;
    for copying in [false, true] {
        let app = export(10);
        let title = if copying { "Copying 10 picks" } else { "Exporting 10 picks" };
        app.set_web_progress_run_title(title.into());
        app.set_export_copying(copying);
        app.set_export_stopping(true);
        app.set_export_done(4);
        Bars::snap(&app, Which::Export, 4.0);
        flush();
        frame(&app);
        let card = rect_of(&app, "MainWindow::expprog").expect("the card");
        let inside = |label: &str| {
            E::find_by_element_type_name(&app, "Text").any(|t| {
                let (p, s) = (t.absolute_position(), t.size());
                t.accessible_label().is_some_and(|l| l == label)
                    && p.x >= card.0 && p.y >= card.1 && p.x + s.width <= card.0 + card.2 + 0.5 && p.y + s.height <= card.1 + card.3 + 0.5
            })
        };
        assert!(inside(title), "the title on the card ({title})");
        assert!(inside("4") && inside("10"), "its count ({title})");
        let (bar, track) = (rect_of(&app, "MainWindow::expbarfill").expect("the bar"), rect_of(&app, "MainWindow::expbartrack").expect("its track"));
        assert!((bar.2 - track.2 * 0.4).abs() < 0.5, "its bar at 4 of 10 ({title}: {} of {})", bar.2, track.2);
        assert_eq!(inside("Cancel"), !copying, "Cancel only on Export's card ({title})");
        assert_eq!(inside("Stopping…"), !copying, "the phase line only on Export's card ({title})");
        app.set_export_running(false);
        flush();
        assert!(rect_of(&app, "MainWindow::expprog").is_none(), "the card ends with the run ({title})");
    }
}

/// COPY PICKS' CARD AS THE TICK FEEDS IT (the owner, 6 December 2026: "when doing copy picks there's no progress bar like
/// export, add it"): a Copy picks in progress as the progress state holds it mid-copy (the press's title and
/// `begin_copy`, one photo counted, a file's name given as the copy workers give it), then the tick's publisher
/// (`transfers::publish_progress_card`, what the tick's `publish_export_progress` runs): the window holds the card in
/// copying mode, the title, the count and the file's name, and the name is drawn on the card.
///
/// FALSIFIER (run red): `transfers.rs`, `publish_progress_card`: its `set_export_copying` line taken out.
#[test]
fn copy_picks_card_as_the_tick_publishes_it_from_the_progress_state() {
    use i_slint_backend_testing::ElementHandle as E;
    let app = boot_moving(1280.0, 800.0);
    let progress = crate::support::ExportProgress::default();
    let title = crate::support::out_copy_progress_title(app.get_filter_mode(), 3);
    app.set_web_progress_run_title(title.as_str().into());
    progress.begin_copy(3);
    progress.done.store(1, std::sync::atomic::Ordering::Relaxed);
    progress.set_status("00001.dng", "");
    crate::transfers::publish_progress_card(&app, &progress);
    flush();
    frame(&app);
    assert!(app.get_export_running() && app.get_export_copying(), "the card, in copying mode");
    assert_eq!(app.get_web_progress_run_title().as_str(), title, "the title");
    assert_eq!((app.get_export_done(), app.get_export_total()), (1, 3), "the count");
    assert_eq!(app.get_export_filename().as_str(), "00001.dng", "the file's name");
    let card = rect_of(&app, "MainWindow::expprog").expect("the card");
    assert!(
        E::find_by_element_type_name(&app, "Text").any(|t| {
            let (p, s) = (t.absolute_position(), t.size());
            t.accessible_label().is_some_and(|l| l == "00001.dng")
                && p.x >= card.0 && p.y >= card.1 && p.x + s.width <= card.0 + card.2 + 0.5 && p.y + s.height <= card.1 + card.3 + 0.5
        }),
        "the file's name drawn on the card"
    );
}
