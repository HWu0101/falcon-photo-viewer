//! The frame-rate judge compares the GPU's drawing span with target budgets and logs what it would decide.
//! This span excludes acquisition, the pre-frame clear, presentation and the wait for the next frame;
//! it cannot establish the rate reaching the screen. No drawing, quality or cadence decision reads the judge: the rolling
//! diagnostic verdicts only produce log lines.
//!
//! Pure: no GPU, no clock of its own. The glass log feeds it once per measured frame (`FrameSample`, the time passed
//! in), only while Diagnostic logging is on, and writes the words it returns.
//!
//! How it judges, per FLOOR (45, 60, 90 and 120 frames a second, and the screen's own rate; the budget is
//! 1000 / floor ms), over INTERACTIVE frames only (the person acted within `INTERACTIVE_MS`, or an animation ran):
//! - time is INTERACTIVE TIME: a clock that moves only with interactive frames (each moves it by the wall time since
//!   the frame before it, at most `MAX_STEP_MS`), so a quiet minute is not "10 s of use";
//! - `step-down wanted`: in the last `SHORT_S` of interactive time at least `STEP_DOWN_SHARE` of the frames were over
//!   the budget by more than `STEP_DOWN_OVER`;
//! - `headroom`: in the last `LONG_S` of interactive time the slowest `HEADROOM_TAIL` of the frames stayed under
//!   `HEADROOM_OF_BUDGET` of the budget (at most that share of the frames at or above it);
//! - `hold`: neither (and always until the window in question has filled).
//!
//! Idle frames are counted apart and never judged.

use std::collections::VecDeque;
use std::time::Instant;

// ── The frame budgets and the diagnostic judge's constants ─────────────────────────
/// The floors judged, frames a second (the screen's own rate is the fifth). A first value from the laptop's log.
pub(crate) const FLOORS: [f64; 4] = [45.0, 60.0, 90.0, 120.0];
/// At frame start, input younger than this many ms or an active animation makes it interactive. A first value.
pub(crate) const INTERACTIVE_MS: u64 = 250;
/// The longest step one interactive frame moves the interactive clock (a frame after a pause moves it no further). A
/// first value.
pub(crate) const MAX_STEP_MS: f64 = 100.0;
/// The short window (s of interactive time): the share over budget and the step-down rule. A first value.
pub(crate) const SHORT_S: f64 = 3.0;
/// The long window (s of interactive time): the share over budget and the headroom rule. A first value.
pub(crate) const LONG_S: f64 = 10.0;
/// `step-down wanted`: at least this share of the short window's frames ... A first value.
pub(crate) const STEP_DOWN_SHARE: f64 = 0.5;
/// ... over the budget by more than a tenth (this factor). A first value.
pub(crate) const STEP_DOWN_OVER: f64 = 1.1;
/// `headroom`: the long window's slowest tenth (this share) of the frames ... A first value.
pub(crate) const HEADROOM_TAIL: f64 = 0.1;
/// ... stayed under this share of the budget. A first value.
pub(crate) const HEADROOM_OF_BUDGET: f64 = 0.7;
/// A stretch over budget ends after this long (s of interactive time) with no frame over it. A first value.
pub(crate) const BREAK_S: f64 = 1.0;
/// The first guess: from this many frames with a GPU time (interactive or not). A first value.
pub(crate) const FIRST_GUESS_FRAMES: usize = 60;
/// At most one change line a floor in this many seconds (wall time). A first value.
pub(crate) const CHANGE_LINE_GAP_S: f64 = 5.0;

/// The five floors: the four fixed ones and the screen's.
pub(crate) const N_FLOORS: usize = FLOORS.len() + 1;

/// One measured frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameSample {
    /// When it was drawn (its `AfterRendering`).
    pub at: Instant,
    /// Its GPU time, ms (the glass log's `frame_gpu_ms`: its start mark to its end mark).
    pub gpu_ms: f64,
    /// Union of measured glass intervals within that span, ms, where known.
    pub glass_ms: Option<f64>,
    /// A big panel was drawn (or kept) in it.
    pub panel: bool,
    /// Input was recent or an animation was active when the frame started.
    pub interactive: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Verdict {
    #[default]
    Hold,
    StepDown,
    Headroom,
}

impl Verdict {
    pub(crate) fn words(self) -> &'static str {
        match self {
            Verdict::Hold => "hold",
            Verdict::StepDown => "step-down wanted",
            Verdict::Headroom => "headroom",
        }
    }
}

/// What one fed frame gave: whether it was judged, which floors it was over, and the app log's lines it asks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Fed {
    pub judged: bool,
    pub over: [bool; N_FLOORS],
    pub lines: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    t: f64,
    gpu: f64,
    glass: Option<f64>,
    panel: bool,
}

/// A window of interactive time with its counts per floor (`over`: over the budget; `far`: over it by more than a
/// tenth; `near`: at or above `HEADROOM_OF_BUDGET` of it).
#[derive(Default)]
struct Span {
    len_s: f64,
    q: VecDeque<Entry>,
    over: [u32; N_FLOORS],
    far: [u32; N_FLOORS],
    near: [u32; N_FLOORS],
    panels: u32,
    gpu_with_glass: f64,
    glass: f64,
}

impl Span {
    fn new(len_s: f64) -> Span {
        Span { len_s, ..Default::default() }
    }

    fn count(&mut self, e: &Entry, budgets: &[Option<f64>; N_FLOORS], sign: i64) {
        let add = |c: &mut u32| *c = (i64::from(*c) + sign) as u32;
        for (i, b) in budgets.iter().enumerate() {
            let Some(b) = b else { continue };
            if e.gpu > *b {
                add(&mut self.over[i]);
            }
            if e.gpu > *b * STEP_DOWN_OVER {
                add(&mut self.far[i]);
            }
            if e.gpu >= *b * HEADROOM_OF_BUDGET {
                add(&mut self.near[i]);
            }
        }
        if e.panel {
            add(&mut self.panels);
        }
        if let Some(g) = e.glass {
            self.gpu_with_glass += sign as f64 * e.gpu;
            self.glass += sign as f64 * g;
        }
    }

    fn push(&mut self, e: Entry, budgets: &[Option<f64>; N_FLOORS]) {
        self.count(&e, budgets, 1);
        self.q.push_back(e);
        while self.q.front().is_some_and(|f| f.t <= e.t - self.len_s) {
            let f = self.q.pop_front().expect("front");
            self.count(&f, budgets, -1);
        }
    }

    fn n(&self) -> u32 {
        self.q.len() as u32
    }

    fn share(&self, c: u32) -> f64 {
        if self.q.is_empty() {
            0.0
        } else {
            f64::from(c) / self.q.len() as f64
        }
    }

    fn recount(&mut self, budgets: &[Option<f64>; N_FLOORS]) {
        let q = std::mem::take(&mut self.q);
        *self = Span { len_s: self.len_s, ..Default::default() };
        for e in &q {
            self.count(e, budgets, 1);
        }
        self.q = q;
    }
}

/// One floor's state.
#[derive(Clone, Copy, Debug, Default)]
struct Floor {
    verdict: Verdict,
    /// The verdict the last change line said, and when (wall time) it was written.
    logged: Verdict,
    logged_at: Option<Instant>,
    /// Interactive seconds spent in each verdict (`Verdict` order: hold, step-down wanted, headroom).
    secs: [f64; 3],
    /// The stretch over budget now: its first and last over-budget frames (interactive time), and whether a big panel
    /// was up throughout; the longest finished or current, with a big panel and without.
    stretch: Option<(f64, f64, bool)>,
    longest_panel: f64,
    longest_plain: f64,
}

impl Floor {
    fn end_stretch(&mut self) {
        if let Some((a, b, panel)) = self.stretch.take() {
            self.note_stretch(b - a, panel);
        }
    }

    fn note_stretch(&mut self, len: f64, panel: bool) {
        let l = if panel { &mut self.longest_panel } else { &mut self.longest_plain };
        *l = l.max(len);
    }

    fn stretch_s(&self) -> f64 {
        self.stretch.map_or(0.0, |(a, b, _)| b - a)
    }
}

/// The judge.
pub(crate) struct Governor {
    screen_hz: Option<f64>,
    budgets: [Option<f64>; N_FLOORS],
    floors: [Floor; N_FLOORS],
    short: Span,
    long: Span,
    /// The interactive clock (s) and the wall time of the last interactive frame.
    clock: f64,
    last_interactive: Option<Instant>,
    judged: u64,
    idle: u64,
    /// The first guess's frames until it is taken; then None.
    first: Option<Vec<f64>>,
}

/// The nearest-rank percentile `p` (0..=1) of `v` (sorted in place); 0 for none.
fn rank(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    let i = ((p * v.len() as f64).ceil() as usize).clamp(1, v.len()) - 1;
    v[i]
}

/// Both the first guess and steady state apply the same distribution rule. A zero count means the
/// corresponding window has not filled. The first guess uses its whole sample for both windows.
fn distribution_verdict(far: u32, short_n: u32, near: u32, long_n: u32) -> Verdict {
    if short_n > 0 && f64::from(far) >= STEP_DOWN_SHARE * f64::from(short_n) {
        Verdict::StepDown
    } else if long_n > 0 && f64::from(near) <= HEADROOM_TAIL * f64::from(long_n) {
        Verdict::Headroom
    } else {
        Verdict::Hold
    }
}

/// The budgets of the five floors (ms); the screen's None when its rate is unknown.
fn budgets_for(screen_hz: Option<f64>) -> [Option<f64>; N_FLOORS] {
    let mut b = [None; N_FLOORS];
    for (i, f) in FLOORS.iter().enumerate() {
        b[i] = Some(1000.0 / f);
    }
    b[FLOORS.len()] = screen_hz.filter(|h| *h > 0.0).map(|h| 1000.0 / h);
    b
}

/// A floor's name in the app log's lines: `60 fps`, `screen 240 Hz` (`screen ? Hz` when the rate is unknown).
pub(crate) fn floor_name(i: usize, screen_hz: Option<f64>) -> String {
    match FLOORS.get(i) {
        Some(f) => format!("{f:.0} fps"),
        None => screen_hz.map_or("screen ? Hz".to_string(), |h| format!("screen {h:.0} Hz")),
    }
}

/// A floor's key in the glass log's `gov=` field: `45`, `60`, `90`, `120`, `screen`.
pub(crate) fn floor_key(i: usize) -> String {
    FLOORS.get(i).map_or("screen".to_string(), |f| format!("{f:.0}"))
}

/// The glass log's window words, at the END of the window line (with the detail only): `gov=<floor>:<share of the
/// window's judged frames over that floor's budget>%,...` for the five floors (`-` with no judged frame, or for the
/// screen when its rate is unknown), then `gov_idle=<idle frames in the window>`.
pub(crate) fn gov_words(judged: u32, over: &[u32; N_FLOORS], idle: u32, screen_known: bool) -> String {
    let parts: Vec<String> = (0..N_FLOORS)
        .map(|i| {
            let share = if judged == 0 || (i == FLOORS.len() && !screen_known) {
                "-".to_string()
            } else {
                format!("{:.0}%", f64::from(over[i]) * 100.0 / f64::from(judged))
            };
            format!("{}:{share}", floor_key(i))
        })
        .collect();
    format!("gov={} gov_idle={idle}", parts.join(","))
}

impl Governor {
    pub(crate) fn new(screen_hz: Option<f64>) -> Governor {
        let screen_hz = screen_hz.filter(|h| *h > 0.0);
        Governor {
            screen_hz,
            budgets: budgets_for(screen_hz),
            floors: [Floor::default(); N_FLOORS],
            short: Span::new(SHORT_S),
            long: Span::new(LONG_S),
            clock: 0.0,
            last_interactive: None,
            judged: 0,
            idle: 0,
            first: Some(Vec::with_capacity(FIRST_GUESS_FRAMES)),
        }
    }

    pub(crate) fn screen_hz(&self) -> Option<f64> {
        self.screen_hz
    }

    /// The screen's rate (from the glass log's start line). A changed rate starts the screen's floor afresh.
    pub(crate) fn set_screen_hz(&mut self, hz: Option<f64>) {
        let hz = hz.filter(|h| *h > 0.0);
        if hz == self.screen_hz {
            return;
        }
        self.screen_hz = hz;
        self.budgets = budgets_for(hz);
        self.floors[FLOORS.len()] = Floor::default();
        self.short.recount(&self.budgets);
        self.long.recount(&self.budgets);
    }

    /// The verdict of floor `i` now.
    #[cfg(test)]
    pub(crate) fn verdict(&self, i: usize) -> Verdict {
        self.floors[i].verdict
    }

    /// Floor `i`'s stretch over budget now (interactive s).
    #[cfg(test)]
    pub(crate) fn stretch_s(&self, i: usize) -> f64 {
        self.floors[i].stretch_s()
    }

    /// One measured frame (fed in the order drawn).
    pub(crate) fn feed(&mut self, s: &FrameSample) -> Fed {
        let mut fed = Fed::default();
        if let Some(v) = self.first.as_mut() {
            v.push(s.gpu_ms);
            if v.len() >= FIRST_GUESS_FRAMES {
                let mut v = self.first.take().expect("taken once");
                fed.lines.push(self.first_guess_line(&mut v));
            }
        }
        for floor in &mut self.floors {
            if floor.stretch.is_some_and(|(_, _, panel)| panel != s.panel) {
                floor.end_stretch();
            }
        }
        if !s.interactive {
            self.idle += 1;
            return fed;
        }
        fed.judged = true;
        self.judged += 1;
        let dt = self
            .last_interactive
            .map_or(0.0, |p| (s.at.saturating_duration_since(p).as_secs_f64() * 1000.0).min(MAX_STEP_MS) / 1000.0);
        self.last_interactive = Some(self.last_interactive.map_or(s.at, |previous| previous.max(s.at)));
        self.clock += dt;
        let t = self.clock;
        let e = Entry { t, gpu: s.gpu_ms, glass: s.glass_ms, panel: s.panel };
        self.short.push(e, &self.budgets);
        self.long.push(e, &self.budgets);
        for i in 0..N_FLOORS {
            let Some(b) = self.budgets[i] else { continue };
            let over = s.gpu_ms > b;
            fed.over[i] = over;
            let f = &mut self.floors[i];
            // The time since the frame before counts in the verdict that was in force over it.
            f.secs[f.verdict as usize] += dt;
            // The stretch over budget.
            match (f.stretch, over) {
                (Some((a, last, panel)), true) if t - last < BREAK_S => f.stretch = Some((a, t, panel)),
                (Some(_), true) => {
                    f.end_stretch();
                    f.stretch = Some((t, t, s.panel));
                }
                (None, true) => f.stretch = Some((t, t, s.panel)),
                (Some((_, last, _)), false) if t - last >= BREAK_S => f.end_stretch(),
                _ => {}
            }
            // The verdict.
            let short_n = if self.clock >= SHORT_S { self.short.n() } else { 0 };
            let long_n = if self.clock >= LONG_S { self.long.n() } else { 0 };
            f.verdict = distribution_verdict(self.short.far[i], short_n, self.long.near[i], long_n);
            let due = f.logged_at.is_none_or(|at| s.at.saturating_duration_since(at).as_secs_f64() >= CHANGE_LINE_GAP_S);
            if f.verdict != f.logged && due {
                let from = f.logged;
                f.logged = f.verdict;
                f.logged_at = Some(s.at);
                fed.lines.push(self.change_line(i, from));
            }
        }
        fed
    }

    fn first_guess_line(&self, v: &mut [f64]) -> String {
        let median = rank(v, 0.5);
        let tenth = rank(v, 1.0 - HEADROOM_TAIL);
        let n = v.len() as u32;
        let verdicts: Vec<String> = (0..N_FLOORS)
            .map(|i| {
                let verdict = match self.budgets[i] {
                    None => "unknown".to_string(),
                    Some(b) => {
                        let far = v.iter().filter(|g| **g > b * STEP_DOWN_OVER).count() as u32;
                        let near = v.iter().filter(|g| **g >= b * HEADROOM_OF_BUDGET).count() as u32;
                        distribution_verdict(far, n, near, n).words().to_string()
                    }
                };
                format!("{} {verdict}", floor_name(i, self.screen_hz))
            })
            .collect();
        format!(
            "governor: first guess after {} frames: median {median:.2} ms, slowest tenth from {tenth:.2} ms · per budget: step down if at least {:.0}% of frames exceed {:.0}% of budget, headroom if at most {:.0}% reach {:.0}%, otherwise hold · {}",
            v.len(),
            STEP_DOWN_SHARE * 100.0,
            STEP_DOWN_OVER * 100.0,
            HEADROOM_TAIL * 100.0,
            HEADROOM_OF_BUDGET * 100.0,
            verdicts.join(" · ")
        )
    }

    fn change_line(&self, i: usize, from: Verdict) -> String {
        let f = &self.floors[i];
        let b = self.budgets[i].unwrap_or(0.0);
        let glass = if self.short.gpu_with_glass > 0.0 {
            format!("glass {:.0}% of the GPU time", self.short.glass / self.short.gpu_with_glass * 100.0)
        } else {
            "glass share unknown".to_string()
        };
        format!(
            "governor: {} ({b:.1} ms): {} -> {} · over budget: last 3 s {:.0}%, last 10 s {:.0}% · over without a 1 s break for {:.1} s · big panel up in {:.0}% of the last 3 s · {glass}",
            floor_name(i, self.screen_hz),
            from.words(),
            f.verdict.words(),
            self.short.share(self.short.over[i]) * 100.0,
            self.long.share(self.long.over[i]) * 100.0,
            f.stretch_s(),
            self.short.share(self.short.panels) * 100.0,
        )
    }

    /// The app log's summary at shutdown.
    pub(crate) fn summary(&self) -> String {
        let floors: Vec<String> = (0..N_FLOORS)
            .map(|i| {
                let f = &self.floors[i];
                if self.budgets[i].is_none() {
                    return format!("{}: not judged", floor_name(i, self.screen_hz));
                }
                let (mut panel, mut plain) = (f.longest_panel, f.longest_plain);
                if let Some((a, b, p)) = f.stretch {
                    let l = if p { &mut panel } else { &mut plain };
                    *l = l.max(b - a);
                }
                format!(
                    "{}: hold {:.1} s, step-down wanted {:.1} s, headroom {:.1} s; longest over budget {:.1} s with a big panel, {:.1} s without",
                    floor_name(i, self.screen_hz),
                    f.secs[Verdict::Hold as usize],
                    f.secs[Verdict::StepDown as usize],
                    f.secs[Verdict::Headroom as usize],
                    panel,
                    plain
                )
            })
            .collect();
        format!(
            "governor: at shutdown: {} interactive frames judged over {:.1} s, {} idle frames · {}",
            self.judged,
            self.clock,
            self.idle,
            floors.join(" · ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Feeds `n` frames of `ms` each, one every `every_ms` of wall time from `*at`, and returns every line asked for.
    fn run(g: &mut Governor, at: &mut Instant, n: usize, ms: f64, every_ms: u64, panel: bool, interactive: bool) -> Vec<String> {
        let mut lines = Vec::new();
        for _ in 0..n {
            *at += Duration::from_millis(every_ms);
            let fed = g.feed(&FrameSample { at: *at, gpu_ms: ms, glass_ms: Some(ms / 4.0), panel, interactive });
            lines.extend(fed.lines);
        }
        lines
    }

    /// A machine at 4 ms a frame (a 144 Hz screen): `headroom` at every floor once 10 s of use have passed, and never
    /// `step-down wanted`. FALSIFIER: make the headroom rule compare `near` with `>=` (or drop `HEADROOM_TAIL`), or make
    /// the step-down rule count `over` with no `STEP_DOWN_OVER`: this row fails.
    #[test]
    fn a_fast_machine_has_headroom_everywhere_and_never_asks_to_step_down() {
        let mut g = Governor::new(Some(144.0));
        let mut at = Instant::now();
        let mut lines = Vec::new();
        for _ in 0..1100 {
            lines.extend(run(&mut g, &mut at, 1, 4.0, 10, false, true));
            for i in 0..N_FLOORS {
                assert_ne!(g.verdict(i), Verdict::StepDown, "a fast machine never asks to step down");
            }
        }
        for i in 0..N_FLOORS {
            assert_eq!(g.verdict(i), Verdict::Headroom, "floor {i}");
        }
        assert!(lines.iter().all(|l| !l.contains("step-down wanted")), "{lines:?}");
    }

    /// The laptop: 22 ms a frame with a big panel up. After 3 s of use, `step-down wanted` at 60 and above; before, hold;
    /// at 45 (22.2 ms) hold or headroom. FALSIFIER: remove the short window’s minimum duration (the verdict then turns at the first
    /// frames), or judge 45 with `>=` instead of `>` the budget times a tenth: this row fails.
    #[test]
    fn the_laptop_at_22_ms_with_a_panel_wants_a_step_down_from_60_up_after_3_s() {
        let mut g = Governor::new(Some(240.0));
        let mut at = Instant::now();
        run(&mut g, &mut at, 100, 22.0, 23, true, true); // about 2.3 s
        for i in 0..N_FLOORS {
            assert_eq!(g.verdict(i), Verdict::Hold, "nothing is judged before 3 s of use (floor {i})");
        }
        run(&mut g, &mut at, 60, 22.0, 23, true, true); // past 3 s
        for i in 1..N_FLOORS {
            assert_eq!(g.verdict(i), Verdict::StepDown, "floor {i}");
        }
        assert!(matches!(g.verdict(0), Verdict::Hold | Verdict::Headroom), "45 fps holds");
    }

    /// One slow frame among fast ones changes nothing: no verdict leaves where it was, no line. FALSIFIER: make the
    /// step-down rule fire on any frame over (`far > 0`): this row fails.
    #[test]
    fn a_single_slow_frame_among_fast_ones_changes_nothing() {
        let mut g = Governor::new(Some(60.0));
        let mut at = Instant::now();
        run(&mut g, &mut at, 400, 5.0, 16, false, true);
        let before: Vec<Verdict> = (0..N_FLOORS).map(|i| g.verdict(i)).collect();
        let lines = run(&mut g, &mut at, 1, 80.0, 16, false, true);
        let after: Vec<Verdict> = (0..N_FLOORS).map(|i| g.verdict(i)).collect();
        assert_eq!(before, after);
        assert!(lines.is_empty(), "{lines:?}");
        assert!(after.iter().all(|v| *v != Verdict::StepDown));
    }

    /// Idle frames are counted apart and never judged: slow idle frames move no verdict, no clock, no window share.
    /// FALSIFIER: drop the `!s.interactive` return in `feed`: this row fails.
    #[test]
    fn idle_frames_are_never_judged() {
        let mut g = Governor::new(Some(60.0));
        let mut at = Instant::now();
        let mut judged = 0;
        for _ in 0..1000 {
            at += Duration::from_millis(16);
            let fed = g.feed(&FrameSample { at, gpu_ms: 50.0, glass_ms: None, panel: true, interactive: false });
            judged += u32::from(fed.judged);
            assert_eq!(fed.over, [false; N_FLOORS]);
            assert!(fed.lines.iter().all(|l| l.starts_with("governor: first guess")), "{:?}", fed.lines);
        }
        assert_eq!(judged, 0);
        for i in 0..N_FLOORS {
            assert_eq!(g.verdict(i), Verdict::Hold);
        }
        assert!(g.summary().starts_with("governor: at shutdown: 0 interactive frames judged over 0.0 s, 1000 idle frames"), "{}", g.summary());
    }

    /// The stretch over budget runs on through short dips under it and ends after 1 s under it: a new stretch then
    /// starts from zero. FALSIFIER: drop the `t - last >= BREAK_S` arm (or the `t - last < BREAK_S` guard): this row
    /// fails.
    #[test]
    fn a_break_of_1_s_under_budget_resets_the_stretch() {
        let mut g = Governor::new(None);
        let mut at = Instant::now();
        let f60 = 1; // the 60 fps floor
        run(&mut g, &mut at, 50, 30.0, 20, false, true); // 1 s over
        run(&mut g, &mut at, 20, 5.0, 20, false, true); // 0.4 s under: no break
        run(&mut g, &mut at, 10, 30.0, 20, false, true);
        assert!((g.stretch_s(f60) - 1.58).abs() < 0.03, "the stretch runs on through a short dip: {}", g.stretch_s(f60));
        run(&mut g, &mut at, 60, 5.0, 20, false, true); // 1.2 s under: a break
        assert_eq!(g.stretch_s(f60), 0.0, "the break ends the stretch");
        run(&mut g, &mut at, 11, 30.0, 20, false, true);
        assert!((g.stretch_s(f60) - 0.2).abs() < 0.03, "a new stretch starts from zero: {}", g.stretch_s(f60));
        assert!(g.summary().contains("60 fps: hold"), "{}", g.summary());
        assert!(g.summary().contains("longest over budget 0.0 s with a big panel, 1.6 s without"), "{}", g.summary());
    }

    #[test]
    fn h27_judge_keeps_panel_stretches_separate() {
        let mut g = Governor::new(None);
        let mut at = Instant::now();
        run(&mut g, &mut at, 51, 30.0, 20, true, true);
        run(&mut g, &mut at, 951, 30.0, 20, false, true);
        assert!(g.summary().contains("longest over budget 1.0 s with a big panel, 19.0 s without"), "{}", g.summary());
        // A panel transition also ends the old stretch on an under-budget frame.
        run(&mut g, &mut at, 1, 4.0, 20, true, true);
        assert_eq!(g.stretch_s(1), 0.0);
    }

    #[test]
    fn h27_judge_first_guess_uses_the_distribution() {
        let mut g = Governor::new(None);
        let mut at = Instant::now();
        assert!(run(&mut g, &mut at, 50, 4.0, 20, false, false).is_empty());
        let lines = run(&mut g, &mut at, 10, 22.0, 20, false, false);
        assert_eq!(lines, ["governor: first guess after 60 frames: median 4.00 ms, slowest tenth from 22.00 ms · per budget: step down if at least 50% of frames exceed 110% of budget, headroom if at most 10% reach 70%, otherwise hold · 45 fps hold · 60 fps hold · 90 fps hold · 120 fps hold · screen ? Hz unknown"]);
    }

    /// The first guess: once, after the first 60 frames with a GPU time (interactive or idle), with their median, the
    /// start of their slowest tenth and each floor's verdict from those frames alone. FALSIFIER: take the guess after
    /// 59 frames, or let it be taken again: this row fails.
    #[test]
    fn the_first_guess_comes_once_after_60_frames() {
        let mut g = Governor::new(Some(240.0));
        let mut at = Instant::now();
        let lines = run(&mut g, &mut at, 59, 22.0, 23, true, false);
        assert!(lines.is_empty());
        let lines = run(&mut g, &mut at, 1, 22.0, 23, true, false);
        assert_eq!(
            lines,
            vec![
                "governor: first guess after 60 frames: median 22.00 ms, slowest tenth from 22.00 ms · per budget: step down if at least 50% of frames exceed 110% of budget, headroom if at most 10% reach 70%, otherwise hold · 45 fps hold · 60 fps step-down wanted · 90 fps step-down wanted · 120 fps step-down wanted · screen 240 Hz step-down wanted"
                    .to_string()
            ]
        );
        let lines = run(&mut g, &mut at, 200, 22.0, 23, true, false);
        assert!(lines.is_empty(), "logged once: {lines:?}");
        let mut g = Governor::new(None);
        let lines = run(&mut g, &mut at, 60, 4.0, 10, false, false);
        assert_eq!(
            lines,
            vec!["governor: first guess after 60 frames: median 4.00 ms, slowest tenth from 4.00 ms · per budget: step down if at least 50% of frames exceed 110% of budget, headroom if at most 10% reach 70%, otherwise hold · 45 fps headroom · 60 fps headroom · 90 fps headroom · 120 fps headroom · screen ? Hz unknown".to_string()]
        );
    }

    /// A floor's verdict that flips back and forth writes at most one line every 5 s, and the last change is still
    /// written once the 5 s have passed. FALSIFIER: drop the `due` term: this row fails.
    #[test]
    fn change_lines_are_at_most_one_a_floor_every_5_s() {
        let mut g = Governor::new(None);
        let mut at = Instant::now();
        let mut stamped: Vec<(Instant, String)> = Vec::new();
        // 3 s slow, then 3 s fast, then slow again ... for 60 s: the 120 fps floor (8.3 ms) flips every 3 s.
        for k in 0..20 {
            let ms = if k % 2 == 0 { 12.0 } else { 3.0 };
            for _ in 0..300 {
                at += Duration::from_millis(10);
                for l in g.feed(&FrameSample { at, gpu_ms: ms, glass_ms: None, panel: false, interactive: true }).lines {
                    stamped.push((at, l));
                }
            }
        }
        let floor = |s: &str| s.split(" (").next().unwrap_or("").to_string();
        let mut by: std::collections::BTreeMap<String, Vec<Instant>> = std::collections::BTreeMap::new();
        for (t, l) in &stamped {
            by.entry(floor(l)).or_default().push(*t);
        }
        let ats = by.get("governor: 120 fps").expect("the 120 fps floor changed");
        assert!(ats.len() >= 3, "it changed several times: {}", ats.len());
        for w in ats.windows(2) {
            assert!(w[1].saturating_duration_since(w[0]) >= Duration::from_secs(5), "two lines inside 5 s");
        }
        // Then held still: the change the gap held back is written once the gap has passed, so the log ends on the
        // verdict in force.
        let lines = run(&mut g, &mut at, 700, 3.0, 10, false, true);
        let last = stamped.iter().map(|(_, l)| l).chain(lines.iter()).rfind(|l| l.starts_with("governor: 120 fps")).cloned();
        let now = g.verdict(3).words();
        assert!(last.as_deref().is_some_and(|l| l.contains(&format!("-> {now} "))), "{now}: {last:?}");
    }

    /// The exact words of the change line, the summary and the glass log's `gov=` field. FALSIFIER: change any word
    /// or the order of the floors: this row fails.
    #[test]
    fn the_exact_words_of_each_line_and_of_the_gov_field() {
        let mut g = Governor::new(Some(240.0));
        let mut at = Instant::now();
        let lines = run(&mut g, &mut at, 140, 22.0, 23, true, true);
        let changes: Vec<&String> = lines.iter().filter(|l| !l.starts_with("governor: first guess")).collect();
        assert_eq!(
            changes[0].as_str(),
            "governor: 60 fps (16.7 ms): hold -> step-down wanted · over budget: last 3 s 100%, last 10 s 100% · over without a 1 s break for 3.0 s · big panel up in 100% of the last 3 s · glass 25% of the GPU time"
        );
        assert_eq!(
            g.summary(),
            "governor: at shutdown: 140 interactive frames judged over 3.2 s, 0 idle frames · 45 fps: hold 3.2 s, step-down wanted 0.0 s, headroom 0.0 s; longest over budget 0.0 s with a big panel, 0.0 s without · 60 fps: hold 3.0 s, step-down wanted 0.2 s, headroom 0.0 s; longest over budget 3.2 s with a big panel, 0.0 s without · 90 fps: hold 3.0 s, step-down wanted 0.2 s, headroom 0.0 s; longest over budget 3.2 s with a big panel, 0.0 s without · 120 fps: hold 3.0 s, step-down wanted 0.2 s, headroom 0.0 s; longest over budget 3.2 s with a big panel, 0.0 s without · screen 240 Hz: hold 3.0 s, step-down wanted 0.2 s, headroom 0.0 s; longest over budget 3.2 s with a big panel, 0.0 s without"
        );
        assert_eq!(gov_words(40, &[0, 10, 40, 40, 40], 7, true), "gov=45:0%,60:25%,90:100%,120:100%,screen:100% gov_idle=7");
        assert_eq!(gov_words(0, &[0; N_FLOORS], 12, true), "gov=45:-,60:-,90:-,120:-,screen:- gov_idle=12");
        assert_eq!(gov_words(4, &[1, 1, 1, 1, 0], 0, false), "gov=45:25%,60:25%,90:25%,120:25%,screen:- gov_idle=0");
        let mut quiet = Governor::new(None);
        let fed = quiet.feed(&FrameSample { at, gpu_ms: 20.0, glass_ms: None, panel: false, interactive: true });
        assert_eq!(fed.over, [false, true, true, true, false], "the screen's floor is not judged without its rate");
    }
}
