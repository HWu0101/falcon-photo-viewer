//! The interface thread's tripwire: heavy work that must not run on the thread that draws.
//!
//! The app marks its interface thread once, just before its event loop starts ([`mark`]), and unmarks it when the loop
//! ends, so start-up and the closing saves are not judged. Falcon's own heavy primitives (listing a folder, resizing a
//! picture, building a review file's text, waiting for the writer) call [`forbid`] as their first line, and they and
//! the functions that only pass a call on to them are `#[track_caller]`, so the fault names the line that ASKED for
//! the work. On a marked thread that is a fault:
//! - with debug assertions (debug builds, and the tests that mark a thread) it panics, naming the work and that line;
//! - otherwise it writes ONE line for each calling line, with the time the work took, when Diagnostic logging is on
//!   ([`set_reporter`]).
//!
//! The places that run such work on the interface thread ON PURPOSE today wrap exactly that call in [`allow`], with the
//! reason and a budget in milliseconds; work that runs over its budget is written with its time. So the exceptions are
//! a list that can be searched (`ui_thread::allow`) and removed one by one, and a new one cannot appear unseen. An
//! `allow` inside an open `allow` adds nothing of its own: the outer one is timed and reported, once.
//!
//! **What it costs.** In a release build with Diagnostic logging off, [`forbid`] and [`allow`] read that one switch and
//! return: no clock, no lock, nothing written, on any thread. (So an `allow` opened while logging was off does not
//! cover a `forbid` inside it if logging is switched on before that call: one log line, in a release build only.) In a
//! debug build they also read the thread's mark, and an `allow` on the marked thread counts its depth; a clock is read
//! only with Diagnostic logging on. No test marks a thread unless it does so itself, so [`forbid`] is silent there.
//!
//! It lives in this crate because the primitives it guards start here (`FolderCatalogue::read`, `downscale_rgba`);
//! `falcon-native` uses it under the same name.

use std::cell::Cell;
use std::panic::Location;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

thread_local! {
    static MARKED: Cell<bool> = const { Cell::new(false) };
    /// How many [`allow`] scopes are open on this thread.
    static ALLOWED: Cell<u32> = const { Cell::new(0) };
}

/// This thread is the interface thread from now on.
pub fn mark() {
    MARKED.with(|m| m.set(true));
}

/// This thread no longer is the interface thread (the app's event loop has ended: what follows is its closing work).
pub fn unmark() {
    MARKED.with(|m| m.set(false));
}

/// Whether this thread is marked.
pub fn is_marked() -> bool {
    MARKED.with(Cell::get)
}

/// Where the lines go: `enabled` is Diagnostic logging's switch, `write` its log.
pub struct Reporter {
    pub enabled: fn() -> bool,
    pub write: fn(&str),
}

static REPORTER: OnceLock<Reporter> = OnceLock::new();

/// Set once by the app at start; later calls change nothing.
pub fn set_reporter(reporter: Reporter) {
    let _ = REPORTER.set(reporter);
}

/// What decides a call: whether a fault panics (`strict`: debug assertions), and where lines go.
#[derive(Clone, Copy)]
struct Env {
    strict: bool,
    reporter: Option<&'static Reporter>,
}

impl Env {
    fn of_the_build() -> Self {
        Self { strict: cfg!(debug_assertions), reporter: REPORTER.get() }
    }

    /// The one switch: the reporter, if Diagnostic logging is on.
    fn listening(self) -> Option<&'static Reporter> {
        self.reporter.filter(|r| (r.enabled)())
    }
}

#[cfg(test)]
thread_local! {
    /// Test seams: the clock reads and lock takes this thread made here.
    static CLOCKS: Cell<u32> = const { Cell::new(0) };
    static LOCKS: Cell<u32> = const { Cell::new(0) };
}

/// Every clock read of this module.
fn now() -> Instant {
    #[cfg(test)]
    CLOCKS.with(|c| c.set(c.get() + 1));
    Instant::now()
}

/// Every lock of this module.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    #[cfg(test)]
    LOCKS.with(|c| c.set(c.get() + 1));
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn ms(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1000.0
}

/// The fault's words: the panic's message, and the start of the log line.
pub fn forbidden_message(what: &str, at: &Location<'_>) -> String {
    format!("ui-thread: {what} ran on the interface thread ({}:{})", at.file(), at.line())
}

/// Whether a caught panic is this tripwire's fault (the tick, which catches its own panics, lets this one through in a
/// debug build so the app stops with the message).
pub fn is_fault(payload: &(dyn std::any::Any + Send)) -> bool {
    payload.downcast_ref::<String>().is_some_and(|m| m.starts_with("ui-thread: ") && m.contains(" ran on the interface thread ("))
}

/// Held by a heavy primitive for as long as it runs: `let _on_ui = ui_thread::forbid("folder listing");`.
#[must_use = "bind it to a name: the work is timed until it is dropped"]
pub struct Forbidden {
    fault: Option<(&'static str, &'static Location<'static>, Instant, &'static Reporter)>,
}

/// The first line of a heavy primitive, which is `#[track_caller]` itself so the line named is its caller's. See the
/// module's text.
#[track_caller]
pub fn forbid(what: &'static str) -> Forbidden {
    forbid_in(Env::of_the_build(), what, Location::caller())
}

fn forbid_in(env: Env, what: &'static str, at: &'static Location<'static>) -> Forbidden {
    if env.strict {
        if is_marked() && ALLOWED.with(Cell::get) == 0 {
            panic!("{}", forbidden_message(what, at));
        }
        return Forbidden { fault: None };
    }
    // A release build: the switch first, and nothing else when it is off.
    let Some(reporter) = env.listening() else { return Forbidden { fault: None } };
    if !is_marked() || ALLOWED.with(Cell::get) > 0 {
        return Forbidden { fault: None };
    }
    Forbidden { fault: Some((what, at, now(), reporter)) }
}

impl Drop for Forbidden {
    fn drop(&mut self) {
        let Some((what, at, start, reporter)) = self.fault.take() else { return };
        // One line for each calling line.
        static SAID: Mutex<Vec<(&'static str, u32)>> = Mutex::new(Vec::new());
        let site = (at.file(), at.line());
        let mut said = lock(&SAID);
        if !said.contains(&site) {
            said.push(site);
            (reporter.write)(&format!("{} for {:.1} ms", forbidden_message(what, at), ms(start.elapsed())));
        }
    }
}

/// The line of an allowed piece of work that ran over its budget, or none within it.
pub fn over_budget_line(why: &str, budget_ms: u32, elapsed: Duration, at: &Location<'_>, unsaid: u32) -> Option<String> {
    (ms(elapsed) > f64::from(budget_ms)).then(|| {
        let more = if unsaid > 0 { format!(", and {unsaid} more times since the last line") } else { String::new() };
        format!(
            "ui-thread: allowed work over its budget: {why} took {:.1} ms on the interface thread (budget {budget_ms} ms, {}:{}){more}",
            ms(elapsed), at.file(), at.line()
        )
    })
}

/// Held around work that runs on the interface thread on purpose.
#[must_use = "bind it to a name inside a block around the one call: the exception lasts until it is dropped"]
pub struct Allowed {
    /// The exception is open on this thread.
    open: bool,
    /// Timed (the outermost exception, with Diagnostic logging on).
    timed: Option<(&'static str, u32, &'static Location<'static>, Instant, &'static Reporter)>,
}

/// An exception, said out loud, around exactly the call it names:
/// `let listed = { let _allowed = ui_thread::allow("why it still runs here", budget_ms); list(dir) };`. Until the value
/// is dropped, [`forbid`] is silent on this thread; work that took longer than `budget_ms` is written to the log (at
/// most one line a second for each place, with the count of the ones between).
#[track_caller]
pub fn allow(why: &'static str, budget_ms: u32) -> Allowed {
    allow_in(Env::of_the_build(), why, budget_ms, Location::caller())
}

/// [`allow`] around one call: `let listed = ui_thread::allowed("why it still runs here", 8, || list(dir));`.
#[track_caller]
pub fn allowed<R>(why: &'static str, budget_ms: u32, work: impl FnOnce() -> R) -> R {
    let _allowed = allow_in(Env::of_the_build(), why, budget_ms, Location::caller());
    work()
}

fn allow_in(env: Env, why: &'static str, budget_ms: u32, at: &'static Location<'static>) -> Allowed {
    let listening = env.listening();
    if (!env.strict && listening.is_none()) || !is_marked() {
        return Allowed { open: false, timed: None };
    }
    let depth = ALLOWED.with(|a| a.replace(a.get() + 1));
    // Nested exceptions report once: the outermost is the one timed.
    let timed = listening.filter(|_| depth == 0).map(|reporter| (why, budget_ms, at, now(), reporter));
    Allowed { open: true, timed }
}

impl Drop for Allowed {
    fn drop(&mut self) {
        if !self.open {
            return;
        }
        ALLOWED.with(|a| a.set(a.get().saturating_sub(1)));
        let Some((why, budget_ms, at, start, reporter)) = self.timed.take() else { return };
        let elapsed = start.elapsed();
        if ms(elapsed) <= f64::from(budget_ms) {
            return;
        }
        // Over budget (rare): one line a second for each place at most.
        struct Place {
            site: (&'static str, u32),
            said_at: Option<Instant>,
            unsaid: u32,
        }
        static PLACES: Mutex<Vec<Place>> = Mutex::new(Vec::new());
        let site = (at.file(), at.line());
        let mut places = lock(&PLACES);
        let i = places.iter().position(|p| p.site == site).unwrap_or_else(|| {
            places.push(Place { site, said_at: None, unsaid: 0 });
            places.len() - 1
        });
        let place = &mut places[i];
        if place.said_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            place.unsaid += 1;
            return;
        }
        if let Some(line) = over_budget_line(why, budget_ms, elapsed, at, place.unsaid) {
            (reporter.write)(&line);
        }
        place.said_at = Some(now());
        place.unsaid = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
    /// Diagnostic logging on: the lines are kept.
    static ON: Reporter = Reporter { enabled: || true, write: |line| LINES.lock().unwrap().push(line.to_owned()) };
    /// Diagnostic logging off: nothing may be written.
    static OFF: Reporter = Reporter { enabled: || false, write: |line| panic!("written with logging off: {line}") };
    const RELEASE_ON: Env = Env { strict: false, reporter: Some(&ON) };
    const RELEASE_OFF: Env = Env { strict: false, reporter: Some(&OFF) };

    fn lines_with(part: &str) -> Vec<String> {
        LINES.lock().unwrap().iter().filter(|l| l.contains(part)).cloned().collect()
    }

    fn on_marked_thread<R: Send + 'static>(work: impl FnOnce() -> R + Send + 'static) -> std::thread::Result<R> {
        std::thread::spawn(move || {
            mark();
            work()
        })
        .join()
    }

    fn words(fault: Box<dyn std::any::Any + Send>) -> String {
        assert!(is_fault(&*fault), "the tick can tell this panic from another");
        fault.downcast_ref::<String>().expect("the panic carries its words").clone()
    }

    /// The line named is the one that ASKED for the work, through the real primitives of this crate (and the functions
    /// that pass a call on to them), so two callers are two places: two panics in a debug build, two lines in a release
    /// build, and a caller that comes again writes nothing more.
    /// Falsifier: take `#[track_caller]` off `downscale_rgba` (or off `scan_folder_with_metadata`): its fault names
    /// `lib.rs`, the same line for every caller.
    #[test]
    fn the_fault_names_the_line_that_asked_for_the_heavy_work() {
        fn here(line: u32) -> String {
            format!("ui_thread.rs:{line})")
        }
        if cfg!(debug_assertions) {
            let px = [0u8; 4 * 4 * 4];
            let (first, a) = (line!(), on_marked_thread(move || drop(crate::downscale_rgba(&px, 4, 4, 2))).map(drop));
            let (second, b) = (line!(), on_marked_thread(move || drop(crate::downscale_rgba(&px, 4, 4, 2))).map(drop));
            let (a, b) = (words(a.expect_err("tripped")), words(b.expect_err("tripped")));
            assert!(a.starts_with("ui-thread: resizing a picture ran on the interface thread (") && a.ends_with(&here(first)), "{a}");
            assert!(b.ends_with(&here(second)), "{b}");
            let nowhere = std::path::Path::new("falcon-ui-thread-row-no-such-folder");
            let (third, c) = (line!(), on_marked_thread(move || drop(crate::FolderCatalogue::read(nowhere, || false))).map(drop));
            let (fourth, d) = (line!(), on_marked_thread(move || drop(crate::scan_folder_with_metadata(nowhere))).map(drop));
            let (fifth, e) = (line!(), on_marked_thread(move || drop(crate::scan_folder(nowhere))).map(drop));
            for (line, fault) in [(third, c), (fourth, d), (fifth, e)] {
                let m = words(fault.expect_err("tripped"));
                assert!(m.starts_with("ui-thread: listing a folder ran on the interface thread (") && m.ends_with(&here(line)), "{m}");
            }
        }
        // A release build with Diagnostic logging on: one line for each calling line.
        #[track_caller]
        fn heavy() {
            drop(forbid_in(RELEASE_ON, "a release row's heavy work", Location::caller()));
        }
        let (one, two) = on_marked_thread(|| {
            for _ in 0..3 {
                heavy();
            }
            let one = line!() - 2;
            heavy();
            (one, line!() - 1)
        })
        .unwrap();
        let said = lines_with("a release row's heavy work");
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].contains(&here(one)) && said[1].contains(&here(two)), "{said:?}");
        assert!(said[0].starts_with("ui-thread: a release row's heavy work ran on the interface thread (") && said[0].ends_with(" ms"), "{}", said[0]);
    }

    /// Falsifier: compare against the budget in seconds: the 5 ms of work under a 1 ms budget is not written.
    #[test]
    fn allowed_work_over_its_budget_is_written_and_within_it_is_not() {
        on_marked_thread(|| {
            let _allowed = allow_in(RELEASE_ON, "a slow test exception", 1, Location::caller());
            std::thread::sleep(Duration::from_millis(5));
        })
        .unwrap();
        on_marked_thread(|| drop(allow_in(RELEASE_ON, "a quick test exception", 1_000, Location::caller()))).unwrap();
        let slow = lines_with("a slow test exception");
        assert_eq!(slow.len(), 1, "{slow:?}");
        assert!(slow[0].starts_with("ui-thread: allowed work over its budget: a slow test exception took "), "{}", slow[0]);
        assert!(slow[0].contains("(budget 1 ms, ") && slow[0].contains("ui_thread.rs:"), "{}", slow[0]);
        assert!(lines_with("a quick test exception").is_empty());
        let at = Location::caller();
        assert_eq!(over_budget_line("x", 8, Duration::from_millis(8), at, 0), None);
        let line = over_budget_line("x", 8, Duration::from_micros(8_100), at, 3).unwrap();
        assert!(line.contains("x took 8.1 ms") && line.ends_with(", and 3 more times since the last line"), "{line}");
    }

    /// An exception covers the one call it is wrapped around: quick allowed work followed by slow work outside the
    /// block writes nothing, and heavy work after the block is a fault again. Two exceptions, one inside the other,
    /// report the work once, under the outer one's reason.
    /// Falsifier: time a nested exception too (`filter(|_| depth == 0)` removed): the inner one writes a second line.
    #[test]
    fn an_exception_covers_its_one_call_and_a_nested_one_reports_once() {
        on_marked_thread(|| {
            {
                let _allowed = allow_in(RELEASE_ON, "a quick call with slow work after it", 2, Location::caller());
            }
            std::thread::sleep(Duration::from_millis(6));
            drop(forbid_in(RELEASE_ON, "heavy work after an exception's block", Location::caller()));
            let _outer = allow_in(RELEASE_ON, "the outer exception of two", 1, Location::caller());
            let _inner = allow_in(RELEASE_ON, "the inner exception of two", 1, Location::caller());
            drop(forbid_in(RELEASE_ON, "heavy work inside two exceptions", Location::caller()));
            std::thread::sleep(Duration::from_millis(5));
        })
        .unwrap();
        assert!(lines_with("a quick call with slow work after it").is_empty());
        assert_eq!(lines_with("heavy work after an exception's block").len(), 1);
        assert!(lines_with("heavy work inside two exceptions").is_empty());
        assert_eq!(lines_with("the outer exception of two").len(), 1);
        assert!(lines_with("the inner exception of two").is_empty());
    }

    /// A release build with Diagnostic logging off, on the marked thread: an unallowed heavy call and an allowed one
    /// over its budget read the switch and nothing else (no clock, no lock, no depth, nothing written: `OFF` panics if
    /// written to).
    /// Falsifier: read the clock in `forbid_in` or `allow_in` before the switch is looked at.
    #[test]
    fn with_logging_off_a_release_build_pays_the_switch_and_nothing_else() {
        let (clocks, locks, depth) = on_marked_thread(|| {
            drop(forbid_in(RELEASE_OFF, "unallowed heavy work, logging off", Location::caller()));
            {
                let _allowed = allow_in(RELEASE_OFF, "an exception over its budget, logging off", 1, Location::caller());
                std::thread::sleep(Duration::from_millis(3));
                assert_eq!(ALLOWED.with(Cell::get), 0, "no depth is kept");
            }
            (CLOCKS.with(Cell::get), LOCKS.with(Cell::get), ALLOWED.with(Cell::get))
        })
        .unwrap();
        assert_eq!((clocks, locks, depth), (0, 0, 0));
        // With logging on the same two calls do read the clock (the seam counts).
        let clocks = on_marked_thread(|| {
            drop(forbid_in(RELEASE_ON, "unallowed heavy work, logging on", Location::caller()));
            drop(allow_in(RELEASE_ON, "an exception, logging on", 1_000, Location::caller()));
            CLOCKS.with(Cell::get)
        })
        .unwrap();
        assert_eq!(clocks, 2);
    }
}
