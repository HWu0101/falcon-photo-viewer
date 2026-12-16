//! When a decoded frame may be shown or more work sent: the folder-open priming hold, the publish gate and its arms,
//! the speculative and fast-tier holds, the explicit-request set, the panel scroll memo, and the HEIC lane cap with its
//! setting and log lines.
use super::*;

/// How long the folder-open priming hold may wait for the detail tier to pick the shot up at all.
/// A DEADLOCK bound, not the hold's duration: while a detail decode is actually in flight the hold
/// follows it (see [`open_prime_holds`]). This only covers the cases where the tier never engages —
/// compare mode, a scan that lands mid-scrub, a shot it refuses outright — so the latch can never
/// suppress the browse for a whole session.
pub(crate) const OPEN_PRIME_MAX_MS: u64 = 500;

/// v0.8.111: does the folder-open PRIMING hold still suppress the prefetch flood this tick?
///
/// The measured failure it closes: at folder open the tick enqueues the prefetch window BEFORE the
/// detail tier has asked for the shot the user dropped in, so 18 workers take 18 multi-second HEVC
/// decodes and the one decode the user is waiting on starts last and finishes in 9966 ms. H4 cannot
/// help — it collapses NEW dispatch, and the queue is already full by the time it is consulted.
///
/// The hold runs until that decode has LANDED (`detail_landed` — cached, or refused), not merely
/// until it was requested. That distinction is measured, not fussy: H4's collapse carries a
/// `!moving` term, and at folder open `last_motion` is the boot instant, so for the first SETTLE_MS
/// the app reads as MOVING and H4 declines to collapse anything. Releasing on "the request went
/// out" therefore handed the window straight back during exactly the window H4 could not cover — the
/// drag-in decode measured 2913 ms against the 824 ms the same file takes with the pool quiet.
/// Following the decode closes that seam; by the time it lands, `moving` has long since gone false
/// and H4 owns the window for every subsequent shot.
///
/// `detail_busy` is what keeps [`OPEN_PRIME_MAX_MS`] from cutting a slow decode short: the bound
/// only expires a hold that is waiting for a decode nobody has started.
///
/// v0.8.112 (R4): `navigated` — the displayed shot is no longer the index the latch was ARMED for.
/// The hold's whole premise is "protect the decode of the photo the user just dropped in"; the
/// moment they arrow off it, that premise is gone and the browse must have its runway back. Without
/// this the hold followed the TIER (`detail_busy` is one global flag) rather than the shot: an
/// arrow pressed 200 ms after a folder land left the fast window at (0,0) for the entire duration of
/// a decode belonging to a shot the user had already left — the audit's P4, and exactly the case
/// H4's `!moving` term exists to prevent. Releasing on navigation is preferred to a `!moving` term
/// because it is the same protection stated at the right grain: it cannot fire while the user is
/// still looking at the shot being primed, so the measurement that justified holding-until-LANDED
/// (2913 ms against 1351 ms on the same file) is untouched.
pub(crate) fn open_prime_holds(
    armed: bool,
    navigated: bool,
    detail_landed: bool,
    detail_busy: bool,
    elapsed_ms: u64,
) -> bool {
    armed && !navigated && !detail_landed && (detail_busy || elapsed_ms < OPEN_PRIME_MAX_MS)
}

/// Nearby photos (2 November): how many photos each side of the current one may still ask for a
/// preview while an opening hold is on. The owner's choice: "opening holds limited to slow formats,
/// next 1-2 photos let through". Each side, because pressing left first is normal. It is one number:
/// if a laptop log shows the on-screen photo's decode paying for it, 1 narrows it and 0 is the old rule.
pub(crate) const OPEN_LET_THROUGH: usize = 2;

/// Nearby photos (2 November): how far from the current photo an ask may pass the opening holds this
/// tick; 0 means no let-through. Derived per tick, so there is no latch or timer to stand down.
///
/// `harder_hold` is a gesture, memory or background hold: those stay absolute. The stage test needs
/// both terms: `photo_ready` alone is last tick's answer on a landing tick (`apply_scan` clears it only
/// on partial stages, and `step_display` recomputes it later in the tick), while `shown` alone also
/// counts a thumbnail stand-in. `mac` is an argument so its rows run on both platforms; the Mac gets no
/// let-through until a native run has measured it, because its pool has no below-normal priority.
pub(crate) fn open_let_through(
    mac: bool,
    opening_hold: bool,
    harder_hold: bool,
    photo_ready: bool,
    shown: Option<usize>,
    c: usize,
) -> usize {
    if !mac && opening_hold && !harder_hold && photo_ready && shown == Some(c) {
        OPEN_LET_THROUGH
    } else {
        0
    }
}

/// Nearby photos (2 November): does the open-priming hold still shut the preview window for this photo,
/// rather than rationing it to [`OPEN_LET_THROUGH`] each side? Only for the owner's "slow formats": HEIC
/// (the measured flood, 9966 ms against about 1 s) and a RAW develop (it reads as not CPU-bound, so the
/// processor guard does not cover it), and on the Mac. PNG is deliberately not slow: the PNG folder is
/// where the wait was measured. `kind` is the format, not the live cost class, which a measurement can
/// flip and which reads false for hardware-served HEIC (v0.8.111's mistake).
pub(crate) fn priming_shuts_window(mac: bool, kind: SrcKind, raw_develop: bool) -> bool {
    mac || raw_develop || kind == SrcKind::Heic
}

/// v0.8.111: the ONE-SWITCH revert for the whole posture. `FALCON_CLASSIC_POSTURE=1` restores the
/// v0.8.110 window, pool share and open ordering exactly: no format-aware narrowing, no costly cap,
/// no priming hold. Read once per process (`OnceLock`) for the same reason
/// [`falcon_decode::classic_heic`] is — a browse posture must not change its mind mid-session — and
/// stated at boot, so a log answers "which posture ran?" without inference.
pub(crate) fn classic_posture() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| classic_posture_from_env(std::env::var("FALCON_CLASSIC_POSTURE").ok().as_deref()))
}

/// The switch's PARSE, split out so it is testable without touching the process environment (the
/// `classic_heic_from_env` precedent — the `OnceLock` above would poison every later test in the
/// binary). Exactly `"1"` arms it: someone who writes `FALCON_CLASSIC_POSTURE=0` means "off".
#[inline]
pub(crate) fn classic_posture_from_env(v: Option<&str>) -> bool {
    v == Some("1")
}

// ── v0.8.157 (§4 + §5): THE TWO NEW POSTURE LEVERS ──────────────────────────────────────────────
//
// Both are read ONCE per process for the reason [`classic_posture`] states — a browse posture must
// not change its mind mid-session — and both spend the SAME machinery the costly-format cap already
// owns ([`costly_prefetch_cap`], [`admit_costly_prefetch`], [`costly_prefetch_budget`]). No parallel
// throttle exists anywhere: what these two do is change WHICH shots spend the budget, and what the
// budget is. That is the whole of them, and it is why `FALCON_CLASSIC_POSTURE=1` still reverts
// everything (a `usize::MAX` cap is unspendable, and both levers are asked only of a non-classic
// view — see `FastCostView::is_classic`).

/// v0.8.157 (§4, owner ruling 1 of 2026-08-06): while the Settings sheet is open, is speculative
/// prefetch THROTTLED to the costly-posture ceiling for every format?
///
/// **Default ON** — the ruling makes it the product behaviour, verbatim: *"when settings is open,
/// loading ahead should not be stopped, but throttled so that there is enough performance headroom
/// for settings panel to scroll smoothly"*. `FALCON_SETTINGS_THROTTLE=0` is the DEV revert, so the
/// measurement pass can A/B the item against itself on one binary.
pub(crate) fn settings_throttle_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        settings_throttle_from_env(std::env::var("FALCON_SETTINGS_THROTTLE").ok().as_deref())
    })
}

/// The parse, split out for testability (the `classic_posture_from_env` precedent).
///
/// Exactly `"0"` disables. Unset, empty, `"1"` and anything else leave it ON — the asymmetry with
/// [`classic_posture_from_env`] is deliberate and is the `FALCON_HW_HEIC` precedent: a lever whose
/// default is ON is disabled by an explicit zero, never by "the variable happens to exist".
#[inline]
pub(crate) fn settings_throttle_from_env(v: Option<&str>) -> bool {
    v != Some("0")
}

/// v0.8.157 (§4): while the throttle is engaged, the minimum spacing between SPECULATIVE full-res
/// publishes — a publish being the moment a decoded master is handed to the U1 upload thread, which
/// stages it on **Slint's own `Device` + `Queue`** (`main.rs`'s `RenderingSetup` capture;
/// `gpu_upload.rs`'s same-queue contract note). On a 48 MP HEIC that is a ~195 MB staging plus, for a
/// rotated photo, a second ~195 MB allocation and a full-screen pass — all of it on the queue the
/// renderer is trying to present the Settings scroll from. The 2026-08-06 investigation measured
/// HEIC publishes at p50 49–62 ms against JPEG's 34–38 and could not attribute the resulting frame
/// deficit, which is what §1's timer is for.
///
/// 250 ms = ~4 publishes a second, i.e. the prefetch keeps banking sharp frames the whole time the
/// sheet is open (the ruling's "not stopped, but throttled") while the renderer's queue sees at most
/// one giant staging per ~15 frames. The DISPLAYED shot's own publish is never paced — see
/// `render_upload::step_upload_detail`.
pub(crate) const SETTINGS_PUBLISH_PACE_MS: u64 = 250;

// ── v0.8.176 (W2): THE INTERACTION ARM OF THE PUBLISH PACE ──────────────────────────────────────
//
// WHAT NEVER LANDED. SCROLL_JANK §4 manifest #5(a) is one sentence with two clauses: pace speculative
// full-res publishes "while a modal sheet is open OR the user interacted within ~200 ms". v0.8.157
// shipped the FIRST clause and only the first clause. So the owner's two 08-08 reports — a Review-panel
// scroll right after a photo switch, and the first seconds of a zoom-drag — both happen with the
// Settings sheet CLOSED, which is to say with the pace inert, inside the unpaced 13-publish burst of
// ~180 MB textures his falcon.log.1 caught in exactly that window.
//
// WHY THE PREDICATE AND NOT THE MACHINERY. Everything downstream of "is pacing engaged?" already
// exists and is already one function ([`full_res_publish_paced`], asked by both publish sites since
// G9). This arm adds a second way to answer that one question — it does not add a second pace, a
// second clock or a second exemption list. The exemptions are therefore unchanged BY CONSTRUCTION:
// the displayed shot's own frames (`c_outstanding` / `next == c`), explicit decodes and the visible
// strip's thumbs never reach this gate on either arm.
//
// THE INVARIANT, STATED SO A LATER ROUND CANNOT LOSE IT: **pacing must never delay what the user is
// LOOKING AT.** It yields the speculative burst, and only the speculative burst. A user who is
// interacting is by definition looking at the shot already on the stage, and that shot's frames are
// exempt on both arms — so the arm can only ever slow down photographs nobody has asked for yet.

/// v0.8.176 (W2), RENAMED v0.8.178 (W4) — how recently the BROWSE moved for the gate to pace it.
///
/// 200 ms is the manifest's own figure and it is a GESTURE window, not a settle window: a browse
/// delivers steps far faster than this, so the arm stays engaged for the whole spin and releases
/// ~200 ms after it stops. Deliberately far below `SETTLE_MS`-family gates — this number decides
/// whether SPECULATION yields, never whether the user's own frame is dispatched.
///
/// **L42 — WHY THE NAME MOVED.** v0.8.176 called this `INTERACT_PACE_WINDOW_MS` and asked it about
/// `max(last_motion, last_input)`. W4 splits those two clocks ([`speculative_publish_arm`]) and this
/// window is now the MOTION clock's alone: it is the window in which a browse is paced rather than
/// parked, which is what keeps v0.8.175's always-sharp wheel fed. A constant still called INTERACT
/// while only the motion clock reads it is exactly the name-vs-bytes class this ledger keeps
/// re-learning.
pub(crate) const MOTION_PACE_WINDOW_MS: u64 = 200;

/// v0.8.178 (W4): how recently a stage/panel INPUT must have landed for speculation to PARK.
///
/// **W3's evidence (2026-08-09, falcon.log `perf:` lines).** v0.8.176's single 200 ms window has no
/// release hysteresis — deliberately, the L43 no-latch rule — and real gestures have event gaps
/// wider than it: the log shows the arm ENGAGED/released cycling every 200–800 ms MID-GESTURE, and
/// every release hands the queue back at full rate while the hand is still on the app. The window IS
/// the hysteresis, and it un-sets itself by the clock ageing — no latch is needed to get it.
///
/// **WHY 900 AND NOT 600 (v0.8.178 tail).** W4 shipped 600, which is INSIDE the distribution it
/// quotes: the owner's measured mid-gesture gaps run to 800 ms, so the 600–800 ms band re-opened
/// dispatch and the drain in the middle of the gestures this round exists to protect — the flap, one
/// notch quieter rather than closed. 900 clears the top of the measured range with ~100 ms of
/// margin. It is NOT a claim that gaps never exceed 800 ms; it is a claim that the ones the owner
/// measured do not, and the recency rule in [`speculative_publish_arm`] is what stops the wider
/// window from parking a browse that starts inside it.
pub(crate) const INTERACT_PARK_WINDOW_MS: u64 = 900;

/// v0.8.178 (W4): how long after the last input the released park still drains PACED, never bursting.
///
/// **W3's evidence.** fps recovered to 50–73/s "the moment the speculative burst drains" — i.e. the
/// burst is what costs the frames, and a park that releases straight to full rate simply moves the
/// burst one park-window later, into a hand that is very often still working. A ~10-frame backlog drains at
/// ~4/s inside this tail; any remainder goes full-rate only after 3 s of a genuinely idle hand, by
/// which time nobody is watching the frames being dropped.
pub(crate) const INTERACT_PACE_TAIL_MS: u64 = 3_000;

/// v0.8.176 (W2): is the interaction arm of the publish pace armed? **Default ON.**
///
/// `FALCON_INTERACT_PACE=0` disables THIS ARM ONLY — the v0.8.157 settings-open arm is untouched by
/// it, exactly as `FALCON_SETTINGS_THROTTLE=0` leaves this one untouched. Two arms, two levers, so
/// the measurement pass can A/B either against itself on one binary. Read once per process for the
/// reason [`classic_posture`] states.
pub(crate) fn interact_pace_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        interact_pace_from_env(std::env::var("FALCON_INTERACT_PACE").ok().as_deref())
    })
}

/// The parse, split out for testability — the [`settings_throttle_from_env`] shape verbatim, because
/// it is the same kind of lever: default ON, disabled by an explicit zero and by nothing else.
#[inline]
pub(crate) fn interact_pace_from_env(v: Option<&str>) -> bool {
    v != Some("0")
}

/// v0.8.178 (W4) — **THE THREE ANSWERS A SPECULATIVE FULL-RES FRAME CAN GET THIS TICK.** See
/// [`speculative_publish_arm`] for the ladder that picks between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PublishGate {
    /// Quiet window: publish, dispatch and drain at full rate — v0.8.175's behaviour, unchanged.
    /// W3 measured that quiet bursts cost nothing that matters: nobody is gesturing at the frames
    /// being dropped.
    Full,
    /// Paced: at most one speculative publish per [`SETTINGS_PUBLISH_PACE_MS`]. Dispatch and drain
    /// are untouched — this is the v0.8.157/v0.8.176 behaviour exactly.
    Pace,
    /// Parked: no NEW speculative publish, no NEW speculative dispatch, and at most one non-displayed
    /// finished frame drained per tick. **Nothing is discarded** — a frame that reaches the publish
    /// gate is held in `parked_full` / left in its channel and re-validated next tick, and an ask
    /// that is not sent this tick is simply re-asked when the gate opens.
    ///
    /// v0.8.179 (wave 2): …and this is the ONE state the FAST tier answers to as well — its publish
    /// is held in `drain_buf` and its ask is not sent, on the same terms. Every other state leaves
    /// that tier completely free; see [`fast_speculation_held`].
    Park,
}

/// v0.8.178 (W4) — **WHAT MAY SPECULATION DO THIS TICK?** The successor to v0.8.176's
/// `publish_pacing_engaged`, over TWO clocks instead of one composed `max()`.
///
/// **WHY TWO CLOCKS.** v0.8.176 asked one 200 ms window about `max(last_motion, last_input)`. Those
/// two clocks mean different things and want different answers:
/// - `since_motion` (`last_motion` — held-arrow scrub, both wheel-browse paths, every `current`
///   change) is BROWSING. v0.8.175's always-sharp zoomed wheel DEPENDS on full-res arrivals during a
///   spin, so a browse must never park; it paces, which is what it already did.
/// - `since_input` (`last_input` — stage drag, stage zoom, panel-scroll viewport mirror) is the two
///   gestures the owner reported. Speculation here serves FUTURE browsing, not the gesture in hand,
///   so it can yield completely.
///
/// **THE LADDER, first match wins:**
/// 1. `settings_throttle` ⇒ [`GateArm::Sheet`] ⇒ [`PublishGate::Pace`] — the sheet's ruling ("not
///    stopped, but throttled") is untouched, and it is deliberately ahead of everything below.
/// 2. `interact_arm && since_motion < `[`MOTION_PACE_WINDOW_MS`] ⇒ [`GateArm::Browse`] ⇒ `Pace` —
///    and it sits ABOVE the park row on purpose (see the R2 note below).
/// 3. `interact_arm && since_input < `[`INTERACT_PARK_WINDOW_MS`] **and `since_input` is STRICTLY
///    NEWER than `since_motion`** ⇒ [`GateArm::Gesture`] ⇒ [`PublishGate::Park`].
/// 4. `interact_arm && since_input < `[`INTERACT_PACE_TAIL_MS`] ⇒ [`GateArm::Tail`] ⇒ `Pace` — a
///    park release never bursts.
/// 5. else ⇒ [`GateArm::Quiet`] ⇒ [`PublishGate::Full`] (or [`GateArm::Disarmed`], the lever's row).
///
/// **R2 PRECEDENCE (v0.8.175's ruling, "in most cases truly always sharp").** Row 2 is tested before
/// row 3, so a live spin keeps its paced arrivals even while the input clock is fresh — which it can
/// be during a browse, because the folder-grid dock's follow-recenter writes `grid-vp-y` when the
/// current shot's row is offscreen and the tick reads that mirror as a panel scroll. Invert these two
/// rows and a wheel browse over an open grid dock parks its own runway. (v0.8.178's tail ALSO stops
/// that write from stamping the clock at all — see `support::panel_scroll_stamped` — but the row
/// order is the load-bearing guarantee and stays exactly where it is.)
///
/// **THE RECENCY RULE (v0.8.178 tail), row 3's second term.** An input clock inside the park window
/// is a fact about the PAST, not about now. W4 read it as "a gesture is happening", which parks a
/// browse whose own residue is fresher: a Ctrl-wheel zoom then a wheel browse, a pan handing over to
/// a browse, and — the one with no gesture in it at all — the band between the motion window
/// expiring at 200 ms and the park window expiring, where a notch's browse is parked by input
/// residue OLDER than the notch. So Park additionally requires `since_input < since_motion`: **the
/// last thing the user did decides the posture.** A real drag or panel scroll restamps the input
/// clock on every event, so it is continuously the newer of the two and parks exactly as W4 intends.
/// EQUAL is not newer (strict), which is what lets boot's near-equal seeds fall through to the tail,
/// and a `since_motion` of `None` is not newer either — the conservative direction, since Pace holds
/// less than Park and this predicate must never over-park.
///
/// **L43 — NO LATCH, NO STATE.** Pure over two durations and two bools, re-read every tick. `Park`'s
/// exit is the input clock ageing past [`INTERACT_PARK_WINDOW_MS`] *or* a browse landing after it;
/// `Pace`'s is the tail; and the window is what REPLACES flap-hysteresis-as-state (W3 measured the
/// 200 ms window cycling engaged/released every 200–800 ms mid-gesture — every release handing the
/// queue back at full rate). Nothing here can be stuck on: stop touching the app for 3 s and it
/// answers `Full`, unconditionally.
///
/// Either clock is `None` only before that clock has ever been stamped.
///
/// FALSIFIER (L28): swap rows 2 and 3 and `a_live_wheel_spin_is_paced_never_parked` reddens (RUN —
/// see its own doc); drop row 4 and `a_park_release_never_hands_the_queue_back_at_full_rate` reddens;
/// narrow row 3 back to 200 ms and `the_publish_gate_holds_through_a_real_gestures_event_gaps`
/// reddens on every sample; drop the recency term and
/// `the_park_row_yields_to_a_browse_newer_than_the_input_residue` reddens (RUN — its doc records the
/// exact failure).
///
/// **THE ENTRY POINT IS [`speculative_publish_arm`] (v0.8.178 tail 2).** It answers the ROW; the row
/// answers the state via [`GateArm::gate`]. There is deliberately no gate-only wrapper: the tick
/// needs BOTH — the state to thread into the four holding sites, the row to key its edge log on —
/// and a wrapper that threw the row away only invited a second evaluation of the ladder to get it
/// back, which is exactly the bug the tail removed from the log. A row that wants the state alone
/// spells `speculative_publish_arm(..).gate()`, which is what the tick spells.
///
/// **WHY THE ROW AND NOT THE STATE IS THE LOG'S KEY.** Three of the six rows answer `Pace`, so a
/// Sheet → Browse → Tail walk — the sheet closes onto a live browse, the browse stops — is three
/// genuine posture changes and ZERO transitions of the state. Keyed on the state, the log prints
/// nothing across all of it and leaves the last line standing, naming a reason that stopped being
/// true two changes ago.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateArm {
    /// Row 1 — the Settings sheet's throttle (v0.8.157).
    Sheet,
    /// Row 2 — a browse inside the motion window (v0.8.175's always-sharp wheel).
    Browse,
    /// Row 3 — a stage/panel gesture that is the most recent thing the user did.
    Gesture,
    /// Row 4 — the paced tail after a park, so a release never bursts.
    Tail,
    /// Row 5 — nothing recent enough to hold anything.
    Quiet,
    /// `FALCON_INTERACT_PACE=0` (or classic posture): the interaction arm is out entirely. A
    /// separate name from `Quiet` because the two are Full for completely different reasons, and a
    /// log line that says "no input for 3 s" about a disarmed lever is a lie a reader cannot check.
    Disarmed,
    /// v0.8.195 (EFFICIENCY MODE, consumer 2) — **the efficiency posture, promoting a `Full` answer
    /// to `Pace`.** See [`efficiency_publish_arm`], which is where the promotion happens and where
    /// the reason it is a SEVENTH ROW rather than a post-hoc rewrite of the gate is argued.
    Efficiency,
    /// ZOOMFIX (27 November 2026) — **a frame the person drove, within [`DRIVEN_WINDOW_MS`] and newer than the browse**:
    /// speculation steps back while the hand is on the app (a hover over the Review jump list, a menu, a button).
    /// See [`driven_publish_arm`], which promotes the rows that hold less than it.
    Driven,
}

impl GateArm {
    /// The answer this row gives. The mapping is the ladder's right-hand column and nothing else.
    #[inline]
    #[must_use]
    pub(crate) fn gate(self) -> PublishGate {
        match self {
            GateArm::Sheet | GateArm::Browse | GateArm::Tail | GateArm::Efficiency => {
                PublishGate::Pace
            }
            GateArm::Gesture | GateArm::Driven => PublishGate::Park,
            GateArm::Quiet | GateArm::Disarmed => PublishGate::Full,
        }
    }
}

/// **THE LADDER** — see the [`GateArm`] doc directly above, which is this function's doc.
#[inline]
#[must_use]
pub(crate) fn speculative_publish_arm(
    settings_throttle: bool,
    since_motion: Option<std::time::Duration>,
    since_input: Option<std::time::Duration>,
    interact_arm: bool,
) -> GateArm {
    let within = |d: Option<std::time::Duration>, window_ms: u64| {
        d.is_some_and(|d| d.as_millis() < u128::from(window_ms))
    };
    if settings_throttle {
        return GateArm::Sheet; // 1
    }
    if !interact_arm {
        // Rows 2–4 each carry `interact_arm &&`, so with the lever off none of them can match and
        // row 5 is the answer. Hoisted rather than repeated three times.
        return GateArm::Disarmed;
    }
    if within(since_motion, MOTION_PACE_WINDOW_MS) {
        return GateArm::Browse; // 2 — the browse row, ahead of the park row (R2)
    }
    // 3 — …and the input must be the NEWER of the two residues, or it is not a gesture in hand, it
    // is the leftovers of one the user has already moved on from. See [`input_is_newer`].
    if within(since_input, INTERACT_PARK_WINDOW_MS) && input_is_newer(since_motion, since_input) {
        return GateArm::Gesture; // 3
    }
    if within(since_input, INTERACT_PACE_TAIL_MS) {
        return GateArm::Tail; // 4 — the paced drain of whatever the park held
    }
    GateArm::Quiet // 5
}

/// v0.8.178 (W4 tail), extracted v0.8.179 (wave-2 tail) — **WAS THE LAST THING THE USER DID A STAGE
/// OR PANEL INPUT, RATHER THAN A BROWSE?**
///
/// The recency rule, in one place because TWO ladders ask it now: row 3 of
/// [`speculative_publish_arm`] (does a gesture park the detail tier?) and [`fast_hold_engaged`]
/// (does the fast tier's hold survive into the tail?). Two hand-written copies of a recency rule is
/// a recency rule with two answers, and the whole reason this term exists is that the earlier
/// version of it was spelled at one site and missing at another.
///
/// STRICT: **equal is not newer** — which is what lets boot's seeds fall through instead of parking
/// a session that has not started — and a never-stamped motion clock is not older than anything, so
/// a `None` on either side answers `false`. `false` is the conservative direction at both call
/// sites: it holds less.
///
/// v0.8.181 (pre-merge review): this doc used to say "boot's NEAR-equal seeds", and near-equal is
/// precisely what strictness cannot absorb — `last_input` was seeded from a second `Instant::now()`
/// thirty lines after `last_motion`, so it was strictly newer at the first tick and every session
/// opened parked. The two clocks share one captured instant now (main.rs `boot_seed`), which makes
/// them EQUAL and this rule's escape real. Recorded because "near" was doing load-bearing work in a
/// sentence about a strict comparison.
///
/// **PARAMETER ORDER (v0.8.179 wave-2 tail 2, verifier Y-6).** `(since_motion, since_input)`, which
/// is the order BOTH callers declare their own clocks in. The first cut took them the other way
/// round: two same-typed `Option<Duration>`s whose meaning is positional, in the reverse of the
/// house convention, is a swap that compiles silently and inverts the whole posture. The name says
/// which one the question is about; the ORDER now matches every signature around it.
#[inline]
#[must_use]
pub(crate) fn input_is_newer(
    since_motion: Option<std::time::Duration>,
    since_input: Option<std::time::Duration>,
) -> bool {
    match (since_input, since_motion) {
        (Some(i), Some(m)) => i < m,
        _ => false,
    }
}

/// v0.8.179 (W4 wave-2 tail) — **WHERE DOES THIS ZOOM NOTCH LAND, OR IS IT A NO-OP?** `None` = the
/// clamp swallowed it: the stage is already at 1.0 and the notch is a zoom-out, or already at
/// `max_zoom` and it is a zoom-in.
///
/// **WHY IT IS A FUNCTION (skeptic A, Y-2).** `on_zoom_at` stamped the input clock ABOVE its own
/// clamp early-return, so a wheel notch that changed NOTHING VISIBLE still armed the whole
/// interaction posture: the fast tier held, the detail tier parked, and the drain took one frame a
/// tick — for a gesture the app had just decided to ignore. A user at the ends of the zoom range
/// spins the wheel exactly like a user in the middle of it. The stamp moved below the return, and
/// the decision came out here so a row can hold it: a `return` inside a Slint callback is not
/// otherwise reachable from a test.
///
/// Byte-identical arithmetic to the shipped handler: the same 1.1 / (1/1.1) step, the same
/// `clamp(1.0, max_zoom)`, the same `f32::EPSILON` comparison. Only the STAMP moved.
///
/// FALSIFIER (L28): return `Some(z1)` unconditionally and `a_no_op_zoom_notch_is_not_a_gesture`
/// reddens on both of its clamped rows.
#[inline]
#[must_use]
pub(crate) fn zoom_notch_target(z0: f32, delta: f32, max_zoom: f32) -> Option<f32> {
    let step = if delta > 0.0 { 1.1 } else { 1.0 / 1.1 };
    let z1 = (z0 * step).clamp(1.0, max_zoom);
    ((z1 - z0).abs() >= f32::EPSILON).then_some(z1)
}

/// v0.8.179 (W4 wave-2 tail 2) — **WHERE DOES THIS STRIP SCROLL LAND, OR IS IT A NO-OP?** The film
/// strip's twin of [`zoom_notch_target`], and it exists for the same reason: verifier Y-1 found that
/// the wave-2 tail's new strip stamps re-introduced the very class the zoom fix had just removed.
///
/// A wheel notch over a strip already scrolled hard against either end moves nothing — `step_film`
/// clamps `film_target` on its next pass and the strip sits exactly where it was — but the handler
/// stamped `last_input` on the way past, so it armed the whole interaction posture for a gesture the
/// app was about to discard. A user at the end of a folder spins the wheel exactly like a user in
/// the middle of it.
///
/// `clamp` is the `(lo, hi)` pair `step_film` publishes from its own `clamp_pos` — the SAME bounds
/// the tick will apply, rather than a second guess at them, including the degenerate
/// whole-folder-fits case where the tick pins the position to a constant and the pair is `(f, f)`.
/// Before the first `step_film` has run the pair is seeded wide open, so an early event stamps: the
/// conservative direction, since a stamp too many costs a park and a stamp too few costs the
/// gesture its protection.
///
/// `FILM_TARGET_EPS` is `step_film`'s own arrival threshold, so "would this move the strip" is
/// answered with the same resolution the glide uses to decide it has arrived.
///
/// FALSIFIER (L28): return `Some(next)` unconditionally and
/// `a_strip_scroll_against_the_end_is_not_a_gesture` reddens on both clamped rows.
#[inline]
#[must_use]
pub(crate) fn film_scroll_target(cur: f32, want: f32, clamp: (f32, f32)) -> Option<f32> {
    let next = want.clamp(clamp.0, clamp.1.max(clamp.0));
    ((next - cur).abs() >= FILM_TARGET_EPS).then_some(next)
}

/// `step_film`'s "close enough to have arrived" threshold, in strip cells — the figure its glide has
/// used since v0.3.56 (`d.abs() < 0.02`), named here so [`film_scroll_target`] asks the question at
/// the same resolution instead of at `f32` equality.
pub(crate) const FILM_TARGET_EPS: f32 = 0.02;

/// v0.8.179 (W4 wave-2 tail) — **IS THE FAST TIER'S HOLD IN FORCE THIS TICK?** The tick-level term;
/// [`fast_speculation_held`] is the per-frame question that consumes it.
///
/// **THE DEFECT THIS FIXES (skeptic A, O-1: the tail fires the parked burst mid-gesture).** Wave 2
/// keyed the fast hold on [`PublishGate::Park`], i.e. on [`GateArm::Gesture`] alone. Hold the mouse
/// still for 900 ms with the button down — a zoom inspection pause, which is what a person DOES with
/// a photograph — and the arm falls to [`GateArm::Tail`] while the hand is still on the mouse. At
/// that instant the entire held `drain_buf` drained UNPACED and `step_prefetch_fast` re-dispatched
/// the whole `win=53+26` want set to 18 workers: ~1.2–1.8 s of staging contention, delivered into
/// the middle of the gesture. That is v0.8.176's flap moved one tier over, with an unpaced release
/// — the exact failure W4 wave 1 was written to remove from the detail tier.
///
/// **THE RULE.** Held on `Gesture`, and held through `Tail` **while the input clock is still the
/// newer of the two** ([`input_is_newer`]). Free everywhere else: `Sheet`, `Browse`, `Quiet`,
/// `Disarmed` — and free in a tail whose MOTION is newer, which is the browse-currency guarantee
/// and is not a corner case: a browse between slow wheel notches lands in `Tail` (motion older than
/// 200 ms, input residue younger than 3 s) with motion the newer of the two, and that window refill
/// is what the user is consuming in real time.
///
/// **WHY THE DETAIL TIER IS DELIBERATELY NOT CHANGED, and the asymmetry is the point.** The detail
/// tier's tail release is already PACED — one publish per [`SETTINGS_PUBLISH_PACE_MS`], which is
/// `a_park_release_never_hands_the_queue_back_at_full_rate`'s whole subject — so its release cannot
/// burst. The fast tier's could, because `Pace` over this tier is meaningless (see
/// [`fast_speculation_held`]: ~20 s to refill an 80-frame window) and so it was mapped to "free".
/// The two tiers therefore need DIFFERENT tail behaviour: paced there, held here. One term for both
/// would have to pick one of those, and either choice is a bug.
///
/// **L43 — STILL NO LATCH.** Pure over an arm and two durations, re-read every tick. The hold's
/// exits are the input clock ageing past [`INTERACT_PACE_TAIL_MS`] (⇒ `Quiet`) or a browse landing
/// (⇒ `Browse`, or a tail whose motion is newer) — and a browse releases it on the very next tick,
/// which is what keeps v0.8.175's always-sharp wheel fed. The worst case is a gesture's duration
/// plus its 3 s tail, re-armed by each event of the gesture; there is no state that can outlive
/// those clocks.
///
/// **WHAT THIS DOES NOT CLOSE, stated plainly (v0.8.179 wave-2 tail 2, verifier O-2).** The
/// mid-gesture burst is **NARROWED, not eliminated**: the window in which a motionless hand releases
/// the speculative burst moved from 900 ms to 3000 ms. A hold that is TRULY motionless for longer
/// than [`INTERACT_PACE_TAIL_MS`] — button still down, cursor not moving, no wheel — still ages into
/// `Quiet` and still releases into full rate with the hand on the mouse. Every event of a real drag
/// re-arms the clock, so the exposure is a genuinely static press, not a slow one; but it is real and
/// it is not a corner the clocks can reach.
///
/// **AND IT CANNOT BE FIXED FROM HERE.** Closing it needs PRESS STATE, which this predicate does not
/// have and the app does not produce: `main_window.slint` declares `pan-start`, `pan-move` and
/// `pan-reset` — there is no `pan-end` and no "button is down" property crossing into Rust, so
/// nothing in the tick can distinguish "holding still mid-gesture" from "let go 3 s ago". (The film
/// strip is the one surface that DOES have it, in `film_dragging`.) A pan-end / press-state callback
/// is the structural fix; it is a UI-layer change, out of this round's scope, and is recorded as a
/// triage candidate rather than pretended away.
///
/// FALSIFIER (L28): return `false` for `Tail` and `the_fast_hold_survives_an_inspection_pause`
/// reddens (RUN — its doc records the exact failure); drop the [`input_is_newer`] term and
/// `a_live_browse_never_holds_a_fast_frame`'s tail row reddens, which is the browse-currency
/// guarantee going out.
#[inline]
#[must_use]
pub(crate) fn fast_hold_engaged(
    arm: GateArm,
    since_motion: Option<std::time::Duration>,
    since_input: Option<std::time::Duration>,
) -> bool {
    match arm {
        GateArm::Gesture | GateArm::Driven => true,
        GateArm::Tail => input_is_newer(since_motion, since_input),
        // v0.8.195: the EFFICIENCY row does NOT hold the fast tier. It is deliberately the same
        // answer `Sheet` gives, and for the same reason: `Pace` over the fast tier is meaningless
        // (a paced 80-frame refill is ~20 s, an outage rather than a throttle), so this posture
        // paces the DETAIL publish and leaves the scrub tier exactly as it was. Holding the fast
        // window on battery would be a browse the user can see stop, which is not what an
        // efficiency posture is allowed to buy.
        GateArm::Sheet
        | GateArm::Browse
        | GateArm::Quiet
        | GateArm::Disarmed
        | GateArm::Efficiency => false,
    }
}

/// v0.8.195 (EFFICIENCY MODE, consumer 2) — **THE POSTURE PROMOTES A `Full` ANSWER TO `Pace`.**
///
/// On battery the speculative runway still FILLS — the owner's ruling for the Settings sheet
/// ("throttled, not stopped") is the right shape here too, and a park would be a different and much
/// larger promise — but it fills PACED, at most one speculative full-res publish per
/// [`SETTINGS_PUBLISH_PACE_MS`], instead of as an unbounded burst. `Quiet` is the only row that
/// currently answers `Full` on a live lever, so `Quiet` is where the whole speculative burst lives
/// and where the whole win is.
///
/// **WHY A SEVENTH ROW AND NOT A REWRITE OF THE GATE.** The edge log is keyed on the ARM
/// ([`publish_gate_posture_line`]), which is v0.8.178's own finding: a line keyed on the STATE goes
/// silent across every change between two rows that answer alike. Promote the gate behind the arm's
/// back and the log would print "speculation released — the burst has the queue back" over a paced
/// runway, which is exactly the class of lie that finding removed.
///
/// **APPLIED LAST, AND ONLY TO `Full`.** `Pace` and `Park` rows pass through untouched: this may
/// only ever hold MORE than the ladder already does, never less. Put in front of the ladder it would
/// have turned `Gesture`'s `Park` into a `Pace` and made a battery browse hold LESS than a mains
/// one, which is the inversion this ordering exists to prevent.
///
/// **NOT gated on `posture_live`** (the `FALCON_CLASSIC_POSTURE` revert), deliberately: that switch
/// restores v0.8.110, and this posture is not part of v0.8.110. One lever per concern is the
/// repo's own rule — `FALCON_EFFICIENCY=0` is this feature's revert and the only one that owes it.
///
/// FALSIFIER (L28): return `arm` unconditionally and
/// `the_efficiency_posture_paces_a_quiet_burst_and_never_unparks_a_gesture` reddens on its `Quiet`
/// row; drop the `PublishGate::Full` guard (promote every row) and the same test's `Gesture` row
/// reddens — a battery gesture would hold LESS than a mains one.
#[inline]
#[must_use]
pub(crate) fn efficiency_publish_arm(arm: GateArm, efficiency: bool) -> GateArm {
    if efficiency && matches!(arm.gate(), PublishGate::Full) {
        GateArm::Efficiency
    } else {
        arm
    }
}

/// ZOOMFIX (27 November 2026): how long after the last frame the person drove speculation keeps stepping back: the
/// frame judge's own "interactive" window ([`crate::frame_governor::INTERACTIVE_MS`]).
pub(crate) const DRIVEN_WINDOW_MS: u64 = crate::frame_governor::INTERACTIVE_MS;

/// ZOOMFIX (27 November 2026) — **A FRAME THE PERSON DROVE HOLDS SPECULATION, AND ONLY WHILE IT IS RECENT.**
///
/// The owner (27 November 2026): "what the user is currently interacting always comes first". Measured the same day
/// (agent_scratch/jumpzoom/PROGRESS-ZOOMFIX.md): while a folder loaded and the pointer swept the Review jump list, 7 of
/// the 8 frames longer than 25 ms waited on the GPU while a speculative photo upload ran (a neighbour's 11-megapixel
/// screen picture, 15 to 307 ms of the upload thread each, or a neighbour's full-res); the Library's tile uploads and
/// the processor's decode workers lined up with none. A hover stamps none of the clocks the ladder reads (they are the
/// browse, the stage drag and zoom, the panel scroll), so the ladder answered `Quiet` and the whole burst ran under
/// the hand. `since_driven` is the age of the last frame an input drove (`i_slint_backend_winit::
/// falcon_interaction_age`): within [`DRIVEN_WINDOW_MS`] and newer than the browse ([`input_is_newer`], so a wheel
/// browse, whose steps are driven frames too, keeps its runway), the rows that hold less than a park (`Tail`, `Quiet`,
/// `Efficiency`) answer [`GateArm::Driven`]: speculative full-res publishes park and the fast tier's speculation holds,
/// with the displayed shot, the compare halves, explicit decodes, zoom tiles and the visible strip's thumbs exempt, as
/// under a gesture. The moment the hand stops, the window runs out and the ladder's own answer is back. `Sheet`,
/// `Browse`, `Gesture` and `Disarmed` pass through: it may only ever hold more, and the disarm lever disarms it too.
///
/// FALSIFIER: return `arm` unchanged and `interaction_yield_tests::a_frame_the_person_drove_holds_speculation_
/// until_it_ages` reddens at "a frame driven 100 ms ago".
#[inline]
#[must_use]
pub(crate) fn driven_publish_arm(
    arm: GateArm,
    since_motion: Option<std::time::Duration>,
    since_driven: Option<std::time::Duration>,
) -> GateArm {
    let fresh = since_driven.is_some_and(|d| d.as_millis() < u128::from(DRIVEN_WINDOW_MS));
    if fresh && input_is_newer(since_motion, since_driven) && matches!(arm, GateArm::Tail | GateArm::Quiet | GateArm::Efficiency) {
        GateArm::Driven
    } else {
        arm
    }
}

/// v0.8.178 (W4 tail) — **THE INTERACTION EDGE-LOG'S SENTENCE, one per row of the ladder.**
///
/// W4 keyed this log on a SECOND call to the gate with `settings_throttle` forced false, so with the
/// Settings sheet open it printed "PARKED" — and its two behaviour claims, that no speculative ask
/// leaves and that the drain takes one frame — while the EFFECTIVE gate was row 1's `Pace` and both
/// of those things were running free. A measurement pass reading that log against a `frameprof:`
/// window would have attributed the sheet's frames to a park that never happened. The log is keyed
/// on the arm that actually answered now, and every line names it.
///
/// Each sentence states only what ITS state does. The park line is the only one that may claim the
/// three holds, because `Gesture` is the only arm that produces `Park`.
///
/// v0.8.178 (tail 2): it takes the ARM the tick already computed and keyed its edge on, so the
/// sentence and the edge cannot be about different evaluations. (The tail's first pass had it
/// re-derive the arm from the four clocks — safe, but a second evaluation of the ladder, and the
/// whole finding was that a second evaluation is how the log came to describe a state the app was
/// not in.)
///
/// v0.8.179 (W4 wave-2 tail): it takes `fast_hold` too, and the edge it is logged on is keyed on the
/// PAIR. The arm alone stopped being enough the moment [`fast_hold_engaged`] gained its tail term:
/// `Tail` answers `Pace` for the detail tier either way, but the fast tier is HELD in a tail whose
/// input is newer and FREE in one whose motion is newer, and those are two different postures with
/// one arm's name. A line keyed on the arm alone would have printed "the fast tier runs free" over
/// an inspection pause that was holding it — the wave-1 tail's own finding, one wave later.
/// For the other five arms the bool is redundant by construction (see
/// `the_fast_hold_is_a_function_of_the_arm_alone_outside_the_tail`), so only the tail sentence forks.
#[must_use]
pub(crate) fn publish_gate_posture_line(arm: GateArm, fast_hold: bool) -> String {
    if matches!(arm, GateArm::Tail) && fast_hold {
        return format!(
            "pool posture: speculative full-res publishes PACED by the {INTERACT_PACE_TAIL_MS} ms \
             TAIL after a gesture — one per {SETTINGS_PUBLISH_PACE_MS} ms, so a park release drains \
             instead of bursting; the detail dispatch and the upload drain run free, and the FAST \
             tier is STILL HELD because the last thing the user did was the gesture, not a browse \
             (a hand paused mid-drag is still a hand on the app — its release would be an unpaced \
             ~80-frame burst). A browse releases it on the next tick"
        );
    }
    match arm {
        GateArm::Sheet => format!(
            "pool posture: speculative full-res publishes PACED by the OPEN SETTINGS SHEET — one \
             per {SETTINGS_PUBLISH_PACE_MS} ms; dispatch and the upload drain run free, and the \
             displayed shot is exempt (FALCON_SETTINGS_THROTTLE=0 disables)"
        ),
        GateArm::Browse => format!(
            "pool posture: speculative full-res publishes PACED by a LIVE BROWSE (motion within \
             {MOTION_PACE_WINDOW_MS} ms) — one per {SETTINGS_PUBLISH_PACE_MS} ms; dispatch, the \
             upload drain and the WHOLE FAST TIER run free, which is what keeps the always-sharp \
             zoomed wheel fed"
        ),
        GateArm::Gesture => format!(
            "pool posture: speculation PARKED by a STAGE/PANEL GESTURE (input within \
             {INTERACT_PARK_WINDOW_MS} ms and newer than the browse) — speculative full-res \
             publishes are HELD (not dropped), no new speculative detail ask leaves the runway, the \
             FAST tier's speculative window neither publishes nor asks (v0.8.179), and the upload \
             drain takes at most one non-displayed frame per tick; the displayed shot AND \
             both on-screen compare halves, explicit decodes, zoom tiles and the visible strip's \
             thumbs are exempt (FALCON_INTERACT_PACE=0 disables this arm only)"
        ),
        GateArm::Tail => format!(
            "pool posture: speculative full-res publishes PACED by the {INTERACT_PACE_TAIL_MS} ms \
             TAIL after a gesture — one per {SETTINGS_PUBLISH_PACE_MS} ms, so a park release drains \
             instead of bursting; dispatch, the upload drain and the fast tier run free — the fast \
             tier because the last thing the user did was BROWSE, and a paced fast window would be \
             ~20 s to refill, which is an outage, not a throttle"
        ),
        GateArm::Quiet => format!(
            "pool posture: speculation released — no browse for {MOTION_PACE_WINDOW_MS} ms and no \
             input for {INTERACT_PACE_TAIL_MS} ms; the burst has the queue back"
        ),
        GateArm::Disarmed => "pool posture: the interaction arm is DISARMED \
             (FALCON_INTERACT_PACE=0, or classic posture) and the Settings sheet is closed — \
             speculation runs at full rate"
            .to_string(),
        GateArm::Efficiency => format!(
            "pool posture: speculative full-res publishes PACED by EFFICIENCY MODE — one per \
             {SETTINGS_PUBLISH_PACE_MS} ms, so the speculative runway still fills but never as a \
             burst; dispatch, the upload drain and the whole FAST tier run free, and the displayed \
             shot is exempt (Settings → Efficiency mode, or FALCON_EFFICIENCY=0)"
        ),
        GateArm::Driven => format!(
            "pool posture: speculation PARKED while the person drives frames (a frame after an input              within {DRIVEN_WINDOW_MS} ms, newer than the browse) — speculative full-res publishes are              HELD and the FAST tier's speculative window neither publishes nor asks; the displayed              shot, the compare halves, explicit decodes, zoom tiles and the visible strip's thumbs are              exempt; released {DRIVEN_WINDOW_MS} ms after the hand stops (FALCON_INTERACT_PACE=0              disables)"
        ),
    }
}

/// v0.8.178 (W4 tail) — **IS THIS FRAME ON THE SCREEN RIGHT NOW?** The ONE spelling of the
/// displayed-shot exemption, asked by every site that holds speculative work: the two publish
/// gates (`step_upload_detail`, `step_prefetch_detail`'s RAM serve), the detail tier's dispatch hold
/// and the upload drain's bound — and, since v0.8.179, the fast tier's own two (`step_upload_fast`'s
/// publish hold and `step_prefetch_fast`'s dispatch hold).
///
/// **WHY IT IS A FUNCTION.** W4 hand-spelled it at two of those four sites and left the other two
/// asking only about `c` — so a compare pan (which stamps the input clock) parked half B's landed
/// 48 MP frame in `parked_full` for the whole gesture, while the very same half was exempt from the
/// dispatch hold two hundred lines away. An exemption list with four hand-written copies is four
/// exemption lists.
///
/// **THE CLAMP IS PART OF THE SPELLING.** The want-list build in `step_prefetch_detail` asks for
/// `cmp_a_idx.min(len - 1)`, so after a same-folder rescan that SHORTENS the folder the frame
/// actually in flight for an on-screen half is the clamped index. An exemption test against the raw
/// cell would then fail to recognise the frame its own tier asked for, and hold the picture the user
/// is looking at — the exact failure this predicate exists to make impossible. `len == 0` has no
/// frames to exempt and answers `false` for everything but `c`.
///
/// **THE EXPLICIT SET IS `displayed ∪ awaited` (v1.0.0-rc, round X2 — the four-site contract,
/// re-ruled).** This function answers ONE question — "is this frame on the screen right now" — and
/// that stopped being the whole of "is this frame explicit work" the day the §43 zoomed
/// always-sharp browse started BLOCKING its advance on a frame that is on nobody's screen yet. The
/// detail tier's holds therefore ask [`detail_frame_explicit`], which is this predicate OR the
/// awaited index, at all four of them: `step_upload_detail`'s publish gate, `step_prefetch_detail`'s
/// RAM-serve publish gate and its dispatch hold, and `step_upload_drain`'s bound — with the RAM
/// tier's [`ExplicitSet`] taking the same term, because the RAM resident at `awaited` is what the
/// RAM serve publishes. This function is unchanged in bytes and stays the one spelling of the
/// on-screen half; THREE detail-tier sites ask it BARE and deliberately: `step_upload_roi`'s "still
/// wanted" test and the detail LRU's `protected` closure, which are not exemptions from a hold at
/// all — one asks whether a tile is still wanted, the other cannot evict a frame the browse is
/// blocked on, since a frame in the cache is a frame the browse is no longer blocked on — and
/// `step_upload_detail`'s whole-tick `tick_exempt`, which IS an exemption but of a different
/// question ("is the user waiting on a frame of their own THIS TICK", asked over the outstanding
/// set `det_sent`, where the awaited frame cannot be while the gate is blocked on it); the awaited
/// frame is answered by the per-frame predicate OR-ed beside it. The one case that leaves open —
/// a parked speculative head ahead of the awaited frame — is bounded at that site's own comment
/// (the narrow verifier of round X2, 09-08, Y2/Y3).
///
/// FALSIFIER (L28): drop the clamp and `the_exemption_survives_a_folder_that_got_shorter` reddens;
/// drop the `compare` term and a half's frame is held while it is on the screen.
#[inline]
#[must_use]
pub(crate) fn displayed_shot(
    id: usize,
    c: usize,
    compare: bool,
    cmp_a: usize,
    cmp_b: usize,
    len: usize,
) -> bool {
    if id == c {
        return true;
    }
    if !compare || len == 0 {
        return false;
    }
    let live = |i: usize| i.min(len - 1);
    id == live(cmp_a) || id == live(cmp_b)
}

/// v1.0.0-rc (queue item 31, §3.C.2) — **THE FAST TIER'S WHOLE EVICTION EXEMPTION, IN ONE PLACE.**
///
/// [`displayed_shot`] answers "is this frame on the screen"; item 31 adds one more reason a frame
/// may not be taken — the Review tile the pointer is resting on, whose frame was fetched BECAUSE it
/// sits outside the prefetch window and would therefore be the FIRST candidate on the very next
/// over-budget insert (the fetch/evict ping-pong the v0.3.56 window-aware key exists to kill).
///
/// It is a FUNCTION rather than an `||` written into the eviction's closure for the reason the
/// 09-06 ledger states as its own instance: an inline predicate cannot be reached by a row, so it
/// ships unpinned behind "the code is obviously right". This one is reached by
/// `a_hovered_frame_is_not_evicted_under_the_pointer`.
///
/// FALSIFIER (L28): drop the `hover_pin` term and the hovered row of that table reddens; drop the
/// `displayed_shot` call and its four rows redden, which is what keeps the older exemption honest
/// while this one is added beside it.
#[inline]
#[must_use]
pub(crate) fn fast_evict_protected(
    id: usize,
    c: usize,
    compare: bool,
    cmp_a: usize,
    cmp_b: usize,
    len: usize,
    hover_pin: Option<usize>,
) -> bool {
    displayed_shot(id, c, compare, cmp_a, cmp_b, len) || hover_pin == Some(id)
}

/// v1.0.0-rc (FIX 2026-09-07, round X1 / F2) — **THE FAST TIER'S EXPLICIT SET, AS ONE OBJECT, SO
/// THE TWO EVICTIONS OVER IT CANNOT ASK DIFFERENT QUESTIONS.**
///
/// THE BUG THIS CLOSES (finder A's A3): the VRAM `FastCache` eviction asks [`fast_evict_protected`]
/// and the RAM `L2Store`'s asked NOTHING — `while bytes > effective { evict max_by_key(dist(i,
/// anchor_c)) }`, no exemption of any kind — in the same match arm of the same drain, on the
/// same frame. And the explicit far frame IS the farthest entry from `c` by definition: that is why
/// it was fetched. So on a store at budget the deposit at the end of the fast drain evicted the very
/// frame it had just made, and a returning hover paid a whole browse decode (the owner's own
/// `decode-stats fast PNG med=84–251 ms`) instead of the RAM serve the store exists for. Sheet
/// 3.1k's queued rider — "a RAM-L2 serve on a hover miss" — could not be built on a store that
/// threw the resident away.
///
/// It is a STRUCT rather than a closure spelled at each caller because the two callers are in two
/// different tick steps (`step_upload_drain` owns the VRAM eviction and the L2 deposit;
/// `step_l2_pressure` owns the pressure shed), and a six-term predicate hand-copied into two files
/// is exactly the drift the 2026-09-07 (a) fix's census row exists to stop. [`fast_evict_protected`]
/// stays the one function that answers the question; this only carries its terms.
///
/// v1.0.0-rc (FIX 2026-09-07, round X2 / F1) — **AND THE FOURTH KIND OF EXPLICIT WORK JOINS IT
/// HERE: THE FRAME A BLOCKED BROWSE IS WAITING FOR.** `awaited` is [`detail_awaited_mirror`]'s
/// value — the index §43's advance gate is blocked on, or `-1`. It is carried here rather than
/// added to [`fast_evict_protected`] because that function is the FAST tier's own answer, asked by
/// three rows of its own; this type is the whole explicit set BOTH evictions over the fast tier's
/// residents ask, and the awaited frame belongs in it for a reason neither eviction can see from
/// its own site: the RAM resident at `awaited` is what `step_prefetch_detail`'s RAM serve publishes
/// into `detail.cache`, which is the map the advance gate is blocked on. Evicting it turns a
/// 15–40 ms RAM serve into a whole full-res decode of the frame the browse is stopped for.
///
/// FALSIFIER (L28): drop the `hover_pin` term from [`fast_evict_protected`] and
/// `an_explicit_far_frame_survives_its_own_deposit`'s LAST leg — the one that hands the store a
/// closure over this type rather than one of its own — reddens at `the hovered tile's RAM resident
/// survives the deposit that made it`, beside the VRAM tier's own
/// `a_hovered_frame_is_not_evicted_under_the_pointer`. Drop the `awaited` term here and
/// `the_explicit_set_holds_the_frame_the_browse_is_blocked_on` reddens.
/// `the_two_evictions_ask_one_protection` is the census that the tick reaches this type from both
/// of its evictions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExplicitSet {
    c: usize,
    compare: bool,
    cmp_a: usize,
    cmp_b: usize,
    len: usize,
    hover_pin: Option<usize>,
    awaited: i64,
}
impl ExplicitSet {
    /// The terms in [`fast_evict_protected`]'s own order, so a mis-ordered call reads wrong at a
    /// glance, with round X2's `awaited` last. The two "nothing" values are spelled as each term's
    /// OWN source spells it — `hover_pin` is a `Cell<Option<usize>>`, `awaited` an `AtomicI64` whose
    /// no-ask value is `-1`, exactly like [`crate::FastTier::hover_ask`] — rather than converted at
    /// the boundary, so a reader can follow either back to one writer without a translation step.
    pub(crate) fn new(
        c: usize,
        compare: bool,
        cmp_a: usize,
        cmp_b: usize,
        len: usize,
        hover_pin: Option<usize>,
        awaited: i64,
    ) -> ExplicitSet {
        ExplicitSet { c, compare, cmp_a, cmp_b, len, hover_pin, awaited }
    }
    /// Is this index a frame the user asked for — the displayed shot, either on-screen compare
    /// half, the Review tile the pointer is resting on, or the frame a blocked always-sharp browse
    /// is waiting for? The ONE call of [`fast_evict_protected`] outside its own definition.
    #[must_use]
    pub(crate) fn holds(&self, id: usize) -> bool {
        fast_evict_protected(id, self.c, self.compare, self.cmp_a, self.cmp_b, self.len, self.hover_pin)
            || self.awaited == id as i64
    }
}

/// v1.0.0-rc (FIX 2026-09-07) — the fast pool's CHASE-LATEST RADIUS: a job whose index sits
/// further than this from the current photo is skipped by the worker that pops it, because the
/// prefetch window that queued it was built around a `current` that has since moved.
///
/// MOVED here from `main.rs` by that fix, value unchanged, so it sits beside [`fast_job_stale`] —
/// the one predicate both of `run_fast_job`'s staleness sites now ask. `hwheic.rs`'s
/// supersession-signal comment cites it as the fast pool's FIXED radius, against the detail
/// worker's live one; that contrast is untouched, and the same fix put the exemption's name
/// beside the citation there.
pub(crate) const DROP_DIST: i64 = 110;

/// v1.0.0-rc (FIX 2026-09-07, the owner's field report) — **MAY THIS FAST-TIER WORKER DROP THIS
/// JOB, OR IS IT THE ONE ASK THAT IS FAR ON PURPOSE?**
///
/// THE BUG THIS CLOSES, reported 2026-09-07: hovering a Review tile far from the current photo
/// showed "Loading…" and did not resolve. The hover step DID ask — `folder_grid::step_hover_preview`
/// front-pushes through [`pump_push_front`], `prime_jump`'s own door, and re-states the ask every
/// tick — and a worker DID pop it. It was then discarded before the decode by the chase-latest
/// test, which is a rule about the PREFETCH WINDOW's speculative asks and was, until this
/// function, the whole rule. The tick re-stated, a worker re-dropped, and the queue kept
/// answering "in flight", so the word on the card stayed true while no frame was coming.
///
/// So the window's asks keep the rule and the hover's ONE ask is exempt from it, because a hover
/// ask is far BY DEFINITION: a tile inside the window already has its frame and would not be
/// asking. `hover_ask` is the index that step is asking for, or `-1` for no ask —
/// `folder_grid::HoverTier::requested`'s cross-thread mirror [`crate::FastTier::hover_ask`], written
/// from the same `want_req`, in the same statement group, by that one writer. So the exemption's
/// lifecycle IS `requested`'s BY DERIVATION rather than by a second rule: every arm that makes
/// `want_req` `None` withdraws it. Three of those arms are driven by
/// `the_hover_ask_is_mirrored_where_the_fast_workers_can_read_it` (the frame lands, the rest
/// moves, the reason ends) and the fourth, the `(gen, idx)` failure latch, by
/// `a_failed_hover_decode_falls_back_to_the_thumbnail_without_retry`.
///
/// The boundary is unchanged and deliberate: `>`, so a job exactly [`DROP_DIST`] away is not far.
///
/// FALSIFIER (L28), BOTH RUN: drop the `idx as i64 != hover_ask` term and
/// `the_fast_worker_skips_a_far_job_unless_it_is_the_hover_ask` stops at `the hover's ask is
/// far by definition — it is decoded`, while
/// `the_fast_worker_decodes_a_far_job_when_it_is_the_hover_ask`, which drives the real job
/// body, reddens with `left: None right: Some(0)`. Drop the DISTANCE test instead and the pure
/// row stops one case earlier still, at `the current photo's own job is decoded`, because a
/// bare `idx != hover_ask` calls every unasked index far.
#[inline]
#[must_use]
pub(crate) fn fast_job_stale(idx: usize, cur: usize, hover_ask: i64) -> bool {
    idx as i64 != hover_ask && (idx as i64 - cur as i64).abs() > DROP_DIST
}

/// v0.8.178 (W4) — **IS THIS FULL-RES FRAME HELD AT THE PUBLISH GATE?** Asked by both publish sites
/// (`step_upload_detail` and `step_prefetch_detail`'s RAM serve), so the two cannot drift.
///
/// The `Pace` arm IS [`full_res_publish_paced`] — the same 250 ms constant, the same
/// elapsed-since-last-publish term and the same displayed-shot exemption, called rather than
/// re-written, so the v0.8.157 rows keep gating the shipped behaviour. `Park` is that same rule with
/// an infinite constant: hold, and hold again next tick, until the gate opens.
///
/// **THE DISPLAYED-SHOT EXEMPTION IS UNTOUCHED IN ALL THREE STATES.** `exempt` is the caller's whole
/// exemption list, and it exempts the frame from `Park` exactly as it exempts it from `Pace`. Pacing
/// must never delay what the user is LOOKING AT — it yields the speculative burst and only the
/// speculative burst.
///
/// [v1.0.0-rc, round X2: …and that list is [`detail_frame_explicit`] at both publish sites now, not
/// [`displayed_shot`] alone — pacing must not delay what the user is WAITING FOR either. See
/// [`detail_frame_explicit`] for the 250 ms this cost every landing of a zoomed always-sharp
/// browse.]
///
/// **L42 — WHY THE PARAM IS NO LONGER CALLED `c_outstanding` (v0.8.178 tail).** It carries two facts
/// now: v0.8.157's "the user is waiting on their OWN frame" (`det_sent` holding `c` from request to
/// dequeue) OR [`displayed_shot`] — the frame in hand is itself on the screen, which is how the
/// COMPARE halves get exempted at the publish gates as they always were at the dispatch hold. A
/// parameter still called `c_outstanding` while carrying an on-screen compare half is the
/// name-vs-bytes class this ledger keeps re-learning.
///
/// FALSIFIER (L28): map `Park` to `false` and the park rows of
/// `the_publish_gate_is_the_one_predicate_both_publish_sites_ask` redden; drop the `!exempt` term
/// from the `Park` arm and the displayed row reddens.
#[inline]
#[must_use]
pub(crate) fn full_res_publish_held(
    gate: PublishGate,
    exempt: bool,
    since_last_publish: Option<std::time::Duration>,
) -> bool {
    match gate {
        PublishGate::Full => false,
        PublishGate::Pace => full_res_publish_paced(true, exempt, since_last_publish),
        PublishGate::Park => !exempt,
    }
}

/// v0.8.178 (W4) — **MAY THIS SPECULATIVE DETAIL ASK LEAVE THE RUNWAY THIS TICK?** W3's reason #3:
/// the detail-runway refill keeps dispatching 48 MP decodes to nvJPEG **on the render GPU** through
/// the whole gesture (inflight to 18, 60–180 ms of GPU each), and smoothness returns exactly when
/// `dec` reaches 0. Pacing the PUBLISH alone leaves that load untouched.
///
/// `displayed` is the whole exemption list at the ask site: the shot on the stage, and in compare
/// both on-screen halves. Explicit asks (the zoom ROI tier, compare's own halves) never come through
/// here at all, and `step_upload_roi` is exempt entirely — zoomed-pan tiles ARE the displayed
/// content, and this gate is engaged precisely while the user is panning them.
///
/// The runway logic is untouched: a held ask is not cancelled, not marked, and not remembered — it is
/// simply not sent this tick, and the next tick asks the same question again.
///
/// [v1.0.0-rc, round X2: the caller passes [`detail_frame_explicit`] here — the displayed set OR the
/// frame a blocked always-sharp browse is waiting for. The parameter keeps its name because the term
/// it carries is still "this ask is not speculation"; what changed is what counts. A park that stops
/// the ASK for the frame the browse is stopped on would be the B1 clamp with no upper bound at all.]
///
/// FALSIFIER (L28): drop the `!displayed` term and
/// `a_parked_gate_dispatches_no_new_speculative_detail_ask` reddens on its displayed row (the user's
/// own photograph would stop being decoded the moment they touched the app).
#[inline]
#[must_use]
pub(crate) fn speculative_dispatch_held(gate: PublishGate, displayed: bool) -> bool {
    matches!(gate, PublishGate::Park) && !displayed
}

/// v0.8.179 (W4 wave 2) — **MAY THIS SPECULATIVE FAST-TIER FRAME MOVE THIS TICK?** Asked by BOTH of
/// the fast tier's sites — the publish in `step_upload_fast` and the ask in `step_prefetch_fast` —
/// so the tier holds and dispatches on one rule. `hold` is [`fast_hold_engaged`], evaluated once per
/// tick; this function is the per-frame half, and the per-frame half is the exemption.
///
/// **WHY WAVE 2 EXISTS.** W4 wave 1 shipped the gate for the DETAIL tier only and wrote down the
/// condition for coming back: "fast-tier parking is Wave 2, ONLY if the re-measure still shows
/// gesture-window drops". It does. The owner's feel test on v0.8.178 has the Review panel scrolling
/// smoothly (wave 1 works) and the zoom-drag still dropping — up to ~5 s after a big panel jump,
/// ~1 s typically — and falcon.log names the mechanism: inside the PARKED windows the detail
/// dispatch stops, exactly as designed, while the fast tier keeps decoding and publishing at
/// dec = 15–26/s, up = 17–25/s. Those are the ~44 MB 3840 px supersample frames refilling the
/// `win=53+26` browse window after each jump — ~80 frames at ~20/s, which IS the measured 4–6 s
/// worst case — and every one of them stages on the renderer's own queue while the hand drags.
///
/// **WHY THERE IS NO PACED POSTURE HERE, only held or free.** Fast frames are the browse currency:
/// they are what the scrub shows, what the always-sharp wheel spins through, and what the strip
/// and the frost feeder read. [`PublishGate::Pace`] is one publish per
/// [`SETTINGS_PUBLISH_PACE_MS`] = ~4/s. For ONE 179 MB detail frame that is a throttle; for an
/// 80-frame browse window it is ~20 s to refill, i.e. an outage. So every posture in which the user
/// is or may be BROWSING leaves this tier completely free — [`GateArm::Browse`] above all
/// (v0.8.175's "in most cases truly always sharp" depends on it), and [`GateArm::Sheet`], whose
/// fast-tier lever is a different mechanism entirely (the costly concurrency budget, which
/// `step_prefetch_fast` already spends under `settings_throttle`).
///
/// What is left is the hand on the stage or a panel, which is [`fast_hold_engaged`]: a live gesture,
/// and the tail of one the user has not yet moved on from. **The hold lasts the GESTURE'S DURATION
/// plus its tail, re-armed by each event of the gesture** — not a fixed 900 ms; that constant is the
/// per-event window, and a drag restamps it continuously.
///
/// `displayed` is the CALLER'S OWN EXEMPTION: the shot on the stage and both on-screen compare
/// halves publish and dispatch in every state, exactly as they do at the detail tier's four sites.
/// Thumbs, the ROI tier and the backdrop never reach this predicate.
///
/// [09-07 (b), D-V3: this said "`displayed` is [`displayed_shot`], the one spelling every holding
/// site asks", and the second half stopped being true the day the hover preview shipped. The
/// WANT-LIST site (`render_prefetch::step_prefetch_fast`'s `askable`) still asks [`displayed_shot`] alone and
/// needs nothing more, because the hover's ask is a front-push that never enters that want list.
/// The two DRAIN sites — the pick filter in `render_upload::step_upload_fast` and the upload-backpressure
/// count in `render_prefetch::step_prefetch_fast`, both through `tick::fast_frame_parked` — ask
/// [`fast_frame_exempt`], which is [`displayed_shot`] OR the hover preview's live ask. A frame the
/// hover asked for is explicit work, and this predicate parked it for the whole 3 000 ms input
/// tail; the owner measured it.]
///
/// **NOTHING IS DISCARDED, AND NOTHING IS REMEMBERED.** A held frame stays where it already was —
/// in `step_upload_fast`'s `drain_buf`, never popped, so it can be neither dropped nor reordered —
/// and a held ask is simply not sent this tick; both steps rebuild their want set from scratch every
/// tick, so the identical frame publishes and the identical ask leaves the moment the hold lifts.
///
/// **L42 — WHY THIS IS NOT [`speculative_dispatch_held`].** That one is the DETAIL tier's ask, keyed
/// on [`PublishGate`]; this one is a whole tier's answer, keyed on a term the detail tier does not
/// share, because the two tiers need different TAIL behaviour (paced there, held here — see
/// [`fast_hold_engaged`]). The wave-2 tail is what made the two predicates differ in bytes as well
/// as in meaning; they differed in meaning first, which is why they were written apart.
///
/// FALSIFIER (L28): drop the `hold` term and every parked row reddens; drop the `!displayed` term
/// and `the_displayed_shots_fast_frame_is_never_held` reddens.
#[inline]
#[must_use]
pub(crate) fn fast_speculation_held(hold: bool, displayed: bool) -> bool {
    hold && !displayed
}

/// v1.0.0-rc (FIX 2026-09-07 (b), the owner's second field report) — **IS THIS BUFFERED FAST FRAME
/// EXPLICIT WORK, OR IS IT SPECULATION?** The ONE answer, asked by both callers of
/// `tick::fast_frame_parked`.
///
/// THE BUG THIS CLOSES, measured 2026-09-07: the hover preview's far frame decoded in ~100 ms (the
/// owner's own `decode-stats fast PNG` medians for that folder are 64 ms and 148 ms) and then sat in
/// `step_upload_fast`'s `drain_buf` for the rest of three seconds. [`fast_speculation_held`] parks
/// every frame that is not [`displayed_shot`] while the gesture hold is on, and that hold lasts
/// until the INPUT clock ages past [`INTERACT_PACE_TAIL_MS`] = 3 000 ms — a clock a REVIEW-PANEL
/// SCROLL stamps ([`panel_scroll_stamped`], `main.rs`). A far Review tile is REACHED by scrolling,
/// so the hover's own route armed the hold that then parked the hover's own frame, and the card kept
/// saying "Loading…" over the thumbnail. The ratio the 09-07 ledger check asks for: 3 000 ms of hold
/// against the feature's own [`HOVER_REST_MS`] = 333 ms rest, i.e. 9.0x its whole latency budget.
///
/// So the hold keeps its subject — speculation — and the frame the hover asked for joins the
/// displayed set as the second kind of explicit work this tier does. `hover_ask` is
/// [`crate::FastTier::hover_ask`], the same atomic mirror the fast WORKERS read through
/// [`fast_job_stale`] one filter earlier: `-1` for no ask, written by `folder_grid::step_hover_preview`
/// alone from the same `want_req` as `folder_grid::HoverTier::requested` (L28 — one derivation, one
/// writer), so this exemption's lifecycle IS that cell's and no second rule governs it. A frame
/// still buffered when the pointer leaves becomes ordinary speculation again on the very next tick
/// and is held or uploaded like any other, which is right: nobody is waiting for it.
///
/// **THE DRAIN READS THE PREVIOUS TICK'S ASK**, and that is never late. `step_upload_fast` runs
/// before `step_hover_preview` in the tick (the timer in `frame_control.rs`), so a frame in the buffer was asked for on an
/// earlier tick than the one that judges it — a frame cannot land before its own ask was made — and
/// the ask is RE-STATED every tick while the card is unfilled, so it can be stale by at most one
/// tick, in the withdrawing direction only. STATED ON THE SOURCE, NOT ROWED: the evidence is the
/// ORDER of the two calls in `frame_control.rs`'s tick, which no headless seam drives — every row here sets
/// the mirror by hand.
///
/// It is a FUNCTION rather than an `||` written into each site, for the reason
/// [`fast_evict_protected`] gives beside it and the reason the 2026-09-07 (a) fix gives: two sites
/// with one hand-copied test is exactly how a filter gets fixed at one of them.
///
/// FALSIFIER (L28), RUN: drop the `hover_ask` term and `the_hover_previews_frame_is_explicit_work`
/// reddens at `the hover's own ask is explicit work`, while
/// `a_parked_gate_publishes_the_hover_previews_frame` reads `left: [7] right: [7, 23]` and
/// `the_hover_previews_frame_is_uploaded_before_the_speculative_refill` reads `left: [8, 9]`. Drop
/// the `displayed` term instead and the two older park rows that DRIVE THE DRAIN redden with the
/// user's own photograph held — `a_parked_gate_publishes_no_speculative_fast_frame` at
/// `left: [] right: [7]` and `a_parked_gate_publishes_both_on_screen_compare_halves` at
/// `left: [] right: [12]` — while the pure row [`the_displayed_shots_fast_frame_is_never_held`]
/// stays GREEN, because it asks [`fast_speculation_held`] directly and never reaches this function.
/// Measured, not assumed: the first draft of this sentence said "every older park row" and the
/// harness disproved it.
#[inline]
#[must_use]
pub(crate) fn fast_frame_exempt(id: usize, displayed: bool, hover_ask: i64) -> bool {
    displayed || hover_ask == id as i64
}

/// v1.0.0-rc (FIX 2026-09-07, round X2 / F1) — **IS THIS FULL-RES FRAME EXPLICIT WORK, OR IS IT
/// SPECULATION?** The DETAIL tier's answer, and the one every one of its holds now asks.
///
/// THE BUG THIS CLOSES (audit finder B's B1): the §43 zoomed always-sharp browse refuses to advance
/// onto `next` until `navigation::detail_ready` sees `next` in `detail.cache`, and the only things that
/// fill that map are the two full-res publish sites. At those sites `next = c ± 1` is not
/// [`displayed_shot`], and `step_upload_detail`'s whole-tick `tick_exempt` is false too, because
/// `c`'s own full-res is cached BY CONSTRUCTION — the advance only landed on `c` because the cache
/// held it — so `c` is never in `det_sent`. Both exemption terms were false for the one frame the
/// browse was stopped for, and [`full_res_publish_held`] paced it by [`SETTINGS_PUBLISH_PACE_MS`]
/// = 250 ms: **a hard 4 landings/s ceiling on a lane the tree's own worked example says sustains
/// seven (143 ms/frame), i.e. +107 ms per photograph and a browse 1.75× slower than the tier can
/// produce.** The gate is armed by the browse itself ([`GateArm::Browse`]'s 200 ms motion window),
/// by the [`INTERACT_PACE_TAIL_MS`] tail after the Ctrl-wheel zoom that ENTERED the mode, and
/// permanently on battery ([`GateArm::Efficiency`]).
///
/// The tree had already written the fact down and fixed the wrong half of it: the drain's own
/// v0.8.183 note names this exact clamp — "the frame a zoomed always-sharp browse blocks on is
/// never exempt" — and the fix taken there was [`landing_is_production_evidence`], which keeps the
/// paced interval out of the fps ESTIMATOR. The browse itself was never exempted.
///
/// So: `displayed` is the caller's [`displayed_shot`], unchanged, and `awaited` is
/// [`detail_awaited_mirror`]'s value — the index the advance gate is blocked on this tick, or `-1`
/// for none. It is spelled and shaped exactly like [`fast_frame_exempt`]'s `hover_ask` because it
/// is the same idea one tier up: a frame the user is waiting for that no distance test can see.
///
/// FALSIFIER (L28), RUN: drop the `awaited` term and
/// `the_awaited_full_res_frame_is_explicit_work` reddens at `the frame the browse is blocked on is
/// explicit work`, while the rig row `the_always_sharp_browse_is_never_paced_on_the_frame_it_blocks_on`
/// reads `the frame a zoomed always-sharp browse blocks on is never paced`. Drop the `displayed`
/// term instead and the same pure row reddens one leg earlier, at `the displayed shot, with no
/// browse blocked anywhere`.
#[inline]
#[must_use]
pub(crate) fn detail_frame_explicit(id: usize, displayed: bool, awaited: i64) -> bool {
    displayed || awaited == id as i64
}

/// v1.0.0-rc (FIX 2026-09-07, round X2 / F1) — **THE AWAITED MIRROR'S ONE RULE, SO IT HAS ONE
/// WRITER.**
///
/// Two steps evaluate `navigation::detail_ready` and can BLOCK on it — `navigation::step_scrub_advance` (a held
/// arrow) and `navigation::step_wheel_advance` (a spin). Each returns the index IT is blocked on, or
/// `None`; this composes the pair into the single `i64` the mirror carries, and `main.rs` stores it
/// in ONE statement immediately after both steps have run. That is what makes the record a mirror
/// rather than a latch: it is written on EVERY tick, including every tick on which nothing is
/// blocked, so a released key or a spent wheel withdraws it by construction (ledger L43 — a hold
/// that can only be set is a one-way trap).
///
/// The held key wins a tie because it already wins the navigation: `HELD_KEY_OWNS_NAV` makes
/// `navigation::wheel_step_decision` drop a notch outright while an arrow is down, so on the only
/// platform where both can be live at once the wheel's answer is about a step that will not happen.
/// In practice both derive `next` from the same `current` and the same direction, so the tie is
/// almost always the same number.
///
/// `-1` is the "no ask" value, the same sentinel [`crate::FastTier::hover_ask`] uses and the same
/// one [`fast_job_stale`] and [`fast_frame_exempt`] compare against — one spelling for the two
/// mirrors that answer the same kind of question.
///
/// FALSIFIER (L28), RUN: make the no-block answer `0` instead of `-1` — the derived-default class
/// this round's F5 closes one record over, and index 0 is a real index — and
/// `the_awaited_mirror_is_written_every_tick` reddens at `no block, no ask — the mirror is cleared,
/// not held`; swap the two arguments and its tie row reads `left: 9 right: 8`.
#[inline]
#[must_use]
pub(crate) fn detail_awaited_mirror(scrub_block: Option<usize>, wheel_block: Option<usize>) -> i64 {
    scrub_block.or(wheel_block).map_or(-1, |i| i as i64)
}

/// v1.0.0-rc (FIX 2026-09-07, round X2 / F4) — **MAY THE DETAIL WORKER ABANDON THIS DECODE
/// MID-GRID?** The HEIC hardware lane's supersession signal, as a predicate a row can reach.
///
/// The lane asks this between tile chunks (`hwheic::watch_supersession`), and until round X2 it was
/// an inline closure spelling `jumped_away`'s own distance test: abandon a decode whose index has
/// fallen outside the LIVE `detail_ahead` radius, never in compare (whose halves sit at arbitrary
/// distances). Audit finder B's R3 is what that misses — `det_busy` is single-flight, so a rotate, a
/// RAW-develop flip or the frame a blocked browse is waiting for waits out whatever SPECULATIVE
/// decode the sole worker happens to be in, and a neighbour at distance 1–3 is inside the radius
/// and runs to completion: **60–180 ms on nvJPEG, up to 1 100 ms on a saturated D3D11VA HEIC lane.**
///
/// Two terms are added, and both name work the app has already decided it wants instead:
///
/// * `awaited` — [`detail_awaited_mirror`]'s value. A decode that is neither the displayed shot nor
///   the awaited frame is speculation, and something explicit is blocked behind it. **WHY IT CANNOT
///   ABANDON-LOOP, argued from the want list rather than rowed** (no headless seam drives the worker
///   against the tick; re-derived by the narrow verifier, 09-08, Y5 — the first draft named three of
///   the `find`'s four exclusions and gave `det_sent` a reason `navigation::detail_ready` does not carry):
///   `step_prefetch_detail`'s `find` skips an id that is CACHED, FAILED, the `pending_id` crossing to
///   the GPU, or in `det_sent`. While `awaited` is set it is by construction neither cached nor
///   failed — either would leave `detail_ready` true and the browse unblocked — so on an ordinary
///   tick it is exactly the id the `find` picks (the want list is priority-ordered `c`, then the
///   ahead run from `c + dir`, which IS `next`), and BOTH `c` and `awaited` are exempted here by
///   name. The awaited id CAN, however, be `pending_id` (the one tick between its publish and the
///   drain's insert) or sit in `det_sent` (F2's park on a full upload queue), and in those windows
///   the `find` picks the NEXT neighbour, which this predicate abandons at its first tile chunk: one
///   queued request and one abandoned chunk per tick of the window, never a completed decode, never
///   on the CPU/nvJPEG lanes (no watch there), and never starving the awaited frame, which is not
///   the thing being dispatched. Bounded, not a loop. The exemption half IS rowed
///   (`a_speculative_detail_decode_yields_to_an_explicit_one`, and the mutations that drop either
///   exemption).
/// * `epoch_moved` — the develop-config token has been bumped since this job read it. The drain
///   discards such a frame at landing anyway (`dt.epoch != det_epoch_now`), so finishing the decode
///   buys a photograph nobody will ever see. Unlike the two distance terms this one is NOT
///   suspended in compare: a stale-config frame is stale for a half exactly as it is for `c`.
///
/// The CPU and nvJPEG lanes keep their bound and it is stated rather than papered over: neither can
/// abort mid-decode, so for them R3's 60–180 ms stands. ROTATION is the residue this round does not
/// close — the worker has no mirror of `RotState`, and the drain's `turns != rot.effective(id)`
/// guard drops a rotated-under frame at landing, so a rotate mid-decode still costs one whole
/// decode of the old orientation.
///
/// FALSIFIER (L28), RUN: drop the `awaited` term and `a_speculative_detail_decode_yields_to_an_explicit_one`
/// reddens at `a speculative neighbour is abandoned while an explicit frame waits`; drop the
/// `idx != cur` guard beside it and the row reddens at `the displayed shot's own decode is never
/// abandoned`; drop `epoch_moved` and the develop row reddens.
#[inline]
#[must_use]
pub(crate) fn detail_decode_superseded(
    idx: usize,
    cur: usize,
    ahead: usize,
    compare: bool,
    awaited: i64,
    epoch_moved: bool,
) -> bool {
    if epoch_moved {
        return true; // the drain would discard this frame at landing whatever else is true
    }
    if compare {
        return false; // the halves sit at arbitrary distances from `current` — the v0.8.171 rule
    }
    if idx == cur {
        return false; // the picture on the stage is never abandoned
    }
    let far = (idx as i64 - cur as i64).abs() > ahead as i64;
    far || (awaited >= 0 && awaited != idx as i64)
}

/// v0.8.178 (W4) — **MAY THE UPLOAD DRAIN TAKE THIS FINISHED FRAME THIS TICK?** W3's reason #4:
/// `up_drain` was the worst step of the tick in 19 of 25 `perf:` lines at 8–32 ms, because it wraps,
/// cache-inserts, evicts and pays a ~45 MB L2 deposit **per frame, several frames per tick**.
///
/// While the gate answers [`PublishGate::Park`] this admits at most ONE non-displayed finished frame
/// per tick; `heavy_drained` is how many have already gone through. The rest are held in the step's
/// own carry buffer with their in-flight marks INTACT (so nothing re-decodes them) and are taken
/// first next tick — bounded by construction, because those marks are also what stop the tiers from
/// sending more.
///
/// **DISPLAYED IS ALWAYS ADMITTED**, and it does not count against the bound either: the frame the
/// user is looking at is never what this bound exists to slow down. ROI tiles, the frosted backdrop
/// and the failure markers never reach this predicate — they are drained unconditionally, which is
/// what keeps a zoom-drag's own tiles landing while its speculative neighbours wait.
///
/// [v1.0.0-rc, round X2: the caller passes [`detail_frame_explicit`] here too, which is what closes
/// the 09-07 (b) residue this bound was left holding — a hover frame, and now an awaited full-res
/// frame, waited up to 3 ticks (48 ms) behind speculative landers under `Park`. The parameter is
/// still the whole exemption list; the list grew.]
///
/// FALSIFIER (L28): drop the `displayed ||` term and `the_drain_bound_never_holds_the_users_own_frame`
/// reddens; drop the `heavy_drained == 0` term and the bound admits everything, which is v0.8.177.
#[inline]
#[must_use]
pub(crate) fn drain_admits_heavy(gate: PublishGate, displayed: bool, heavy_drained: usize) -> bool {
    displayed || !matches!(gate, PublishGate::Park) || heavy_drained == 0
}

/// How far a docked panel's viewport mirror must move before the tick calls it a scroll. Two f32s
/// compared in logical pixels; 0.01 is v0.8.176's own figure, kept.
pub(crate) const PANEL_VP_EPS: f32 = 0.01;

/// v0.8.178 (W4 tail) — **DID THE USER SCROLL THIS PANEL, OR DID WE?**
///
/// A docked panel's scroll calls NO Rust callback: the only thing that crosses back is the
/// `sel-vp-y` / `grid-vp-y` viewport mirror the demand-loaders already read every tick, so a CHANGE
/// in the mirror is the panel-scroll stamp. That was true of every change until W4 made the stamp
/// matter — and the folder-grid dock's follow-recenter WRITES that mirror itself (`step_folder_grid`
/// re-centres the current shot's row when it goes offscreen). The tick then read its own write as a
/// user scroll one tick later and stamped the input clock, so a wheel browse with the grid dock open
/// parked its own runway for the park window's length out of every step interval.
///
/// **THE SHAPE, AND WHY THIS ONE.** The recenter records the value it wrote; a change TO EXACTLY
/// THAT VALUE is ours, and anything else is the user's. The alternative — a one-shot "skip the next
/// comparison" flag — would swallow a REAL scroll that lands in the same tick as a recenter, which
/// is precisely the case a browse-plus-scroll user produces. Here a real scroll moves the mirror to
/// a different offset, so it stamps; only a mirror that came to rest on the recenter's own target is
/// silent. (A user who scrolls to within 0.01 px of the recenter's target in the same tick is not
/// distinguishable from the recenter by ANY means, and is not a case worth a latch.)
///
/// `was` is `NaN` before the first tick has seen the panel at all — the boot seed, which must not
/// read as a scroll.
///
/// FALSIFIER (L28): return `true` for the programmatic row and
/// `a_grid_follow_recenter_does_not_stamp_the_input_clock` reddens; ignore `programmatic` entirely
/// and the real-scroll row of the same test reddens.
#[inline]
#[must_use]
pub(crate) fn panel_scroll_stamped(was: f32, is: f32, programmatic: Option<f32>) -> bool {
    if !was.is_finite() || (was - is).abs() <= PANEL_VP_EPS {
        return false; // the boot seed, or no movement at all
    }
    !programmatic.is_some_and(|p| (p - is).abs() <= PANEL_VP_EPS)
}

/// v1.0.0-rc (FIX 2026-09-07, round X1 / F5) — how many ticks a recenter's memo may wait for the
/// mirror it wrote before it is given up on. TWO: the folder grid writes its mirror DIRECTLY
/// (`app.set_grid_vp_y`), so its memo matches on the very next tick and never spends this; the
/// Review panel writes `sel-scroll-y` and bumps `sel-scroll-seq`, and the `.slint`
/// `changed scroll-seq` handler mirrors it into `sel-vp-y` on the event loop's own schedule, which
/// is the latency no Rust reading can bound.
///
/// It is BOUNDED rather than "until it matches" for the reason the memo is an expected VALUE rather
/// than a skip flag: a recenter whose mirror never lands (the panel closed under it) would
/// otherwise leave a memo that swallows a later real scroll to that same offset, for ever. Two
/// ticks is 32 ms at [`TICK_FULL_MS`] — long enough for one event-loop round trip,
/// short enough that the stale window is a frame and a half.
pub(crate) const PANEL_MEMO_MAX_TICKS: u8 = 2;

/// v1.0.0-rc (FIX 2026-09-07, round X1 / F5) — **A DOCKED PANEL'S RECENTER MEMO, WITH ITS AGE.**
///
/// The value the step wrote into the mirror, plus how many ticks the detector has already looked
/// for it. One cell, one writer, no second counter to drift out of step with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PanelMemo {
    /// The offset the recenter wrote — what [`panel_scroll_stamped`] is handed as `programmatic`.
    pub(crate) target: f32,
    /// Ticks this memo has already survived with the mirror unmoved.
    pub(crate) ticks: u8,
}
impl PanelMemo {
    /// A fresh memo, as the recentring step writes it.
    pub(crate) fn new(target: f32) -> PanelMemo {
        PanelMemo { target, ticks: 0 }
    }
}

/// v1.0.0-rc (FIX 2026-09-07, round X1 / F5) — **THE MEMO'S WHOLE LIFECYCLE, PURE.**
///
/// THE BUG THIS CLOSES (finder A's R7, undecidable by reading): the tick `take()`s both panels'
/// memos UNCONDITIONALLY one tick after the write — `main.rs`, "One tick's memos, consumed whether
/// they matched or not". The folder grid survives that because it writes `grid-vp-y` itself, so the
/// mirror has already moved when the detector next runs. The REVIEW PANEL does not: it writes
/// `sel-scroll-y` and bumps `sel-scroll-seq`, and the `.slint` `changed scroll-seq` handler is what
/// mirrors the value into `sel-vp-y`. If that handler runs two ticks later rather than one, the
/// memo is already gone, [`panel_scroll_stamped`] sees a real move with `programmatic = None`, and
/// the app stamps its own input clock for its own recenter — [`INTERACT_PACE_TAIL_MS`] = 3 000 ms
/// of `Gesture` ⇒ `Park` + `fast_hold` at the exact moment a freshly opened folder's runway needs
/// to fill. That is the v0.8.178 tail-3 bug surviving as a TIMING ASSUMPTION, and the fix is to
/// stop assuming: the memo is consumed when the mirror ARRIVES, not when the clock ticks.
///
/// The four cases, and [`panel_scroll_stamped`]'s own truth table is untouched underneath them:
///
///   * the mirror has not moved → no stamp, and the memo is KEPT (aged by one) until
///     [`PANEL_MEMO_MAX_TICKS`];
///   * the mirror came to rest on the memo's own target → no stamp, memo consumed — ours;
///   * the mirror moved somewhere else → STAMP, memo dropped: a real scroll landing in the same
///     tick as a recenter overtakes it, which is the case the expected-value memo exists to keep
///     honest (a "skip the next comparison" flag would swallow it);
///   * no memo at all → every movement is the user's, which is v0.8.176 exactly.
///
/// FALSIFIER (L28), ALL RUN: consume the memo unconditionally (return `None` for `memo_after`) and
/// `the_recenter_memo_waits_for_its_mirror` reddens at `THE FIX: an unmoved mirror does not consume the
/// memo` — the `memo1.is_some()` assert, measured 09-07 by the verifier's revert and the harness's M6; the
/// `must not stamp` sentence is the row's RED-FIRST title, not the assert this mutation reaches; keep it for ever (never drop it on the bound) and the
/// same row's LAST assert reddens at `bounded at PANEL_MEMO_MAX_TICKS`; keep it after a move that
/// did not match and the overtaken-memo assert reddens.
#[inline]
#[must_use]
pub(crate) fn panel_scroll_memo_step(
    was: f32,
    is: f32,
    memo: Option<PanelMemo>,
) -> (bool, Option<PanelMemo>) {
    let stamp = panel_scroll_stamped(was, is, memo.map(|m| m.target));
    let Some(m) = memo else {
        return (stamp, None);
    };
    // "Moved" is `panel_scroll_stamped`'s own first test, asked here so the two cannot disagree
    // about what a movement is: the boot seed and a sub-epsilon jitter are both "not yet".
    let moved = was.is_finite() && (was - is).abs() > PANEL_VP_EPS;
    if moved {
        return (stamp, None); // it arrived (ours) or something else did (the user's) — either way, done
    }
    let aged = m.ticks.saturating_add(1);
    (stamp, (aged < PANEL_MEMO_MAX_TICKS).then_some(PanelMemo { ticks: aged, ..m }))
}

/// v0.8.157 (§5, owner ruling 2 of 2026-08-06 — *"make it toggleable in dev as you recommended and
/// list it as a test item later"*): the hardware-HEIC lane's concurrency cap lever.
///
/// `FALCON_HEIC_LANE_CAP=<n>`, n > 0: at most `n` speculative HEIC decodes may be in flight at once
/// **even on a folder the lane has promoted to CHEAP** — the case in which nothing bounds them
/// today. Unset, `0`, or unparseable = `None` = today's behaviour, **and today's behaviour is the
/// default**: the owner ruled measure-first, so this wave changes nothing unless the lever is set.
///
/// WHAT IT BINDS, AND WHAT IT DELIBERATELY DOES NOT. It binds CONCURRENCY on decodes that will check
/// out a hardware session — the scarce resource (`MAX_SESSIONS` is 3, and the 2026-08-06
/// investigation measured 96–97 checkout waits per run with a worst of 4963 ms against the 5000 ms
/// soft-fail cliff). It does NOT touch the wide CHEAP RUNWAY: E5 earned that with a held-key
/// measurement of 100 banked frames against 11, and a narrower runway would take it back. Runway and
/// cap have been two separate predicates since v0.8.112/R1 precisely so a lever can move one without
/// the other.
///
/// v0.8.160 (P1/U3) — AND IT BINDS ONLY A **LANE-SERVED** FOLDER, THE NUMBER AS WELL AS THE
/// MEMBERSHIP. v0.8.157 scoped the membership guard (`lane_bound_heic`) and then composed the cap
/// NUMBER at the call site as `admission_cap(costly_cap, lane_cap)` — with no lane term at all. One
/// budget counter spends that one number, so `FALCON_HEIC_LANE_CAP=2` silently halved the shipped
/// cap on a folder the lane DECLINES (E6's own class: Windows' camera app, Android, Adobe exports)
/// and on EVERY format while the Settings throttle held the sheet open. `crate::tick`'s
/// `step_prefetch_fast` now derives the number from `lane_cap.filter(|_| lane_bound_heic)` — the
/// same term, one place — and publishes it for the instruments. A per-FORMAT split is deliberately
/// still out of scope: there is one counter, and splitting it is a design change, not a fix.
///
/// The displayed shot stays exempt through [`admit_costly_prefetch`]'s `i == c` arm, so the ceiling
/// this lever sets is `n + 1` in exactly the sense [`costly_prefetch_ceiling`] documents.
///
/// Suggested measurement value (NOT hardcoded anywhere): `MAX_SESSIONS + 1` = 4.
///
/// ── v0.8.169 (item 7, OWNER RULING) — AND IT HAS A UI NOW, WITH THE ENV STILL ON TOP. ───────────
/// *"add a dev settings slider for this - with the following 3 options custom|4|uncapped so that I
/// can test them."* The env lever was the only way to move this, which meant it could only be
/// measured from a shell; the Settings → Developer control moves the same number from inside the
/// app. Two sources, one precedence rule and it never changes: **the env lever, when SET, governs
/// the whole boot.** Dev levers win — a run started with `FALCON_HEIC_LANE_CAP=4` measures 4 no
/// matter what any settings file or any click says, which is what makes a measurement campaign's
/// arms reproducible.
///
/// [`LANE_CAP_SETTING`] is the setting's live copy: `0` = uncapped (the shipped default, i.e. this
/// wave still changes nothing by itself), `n > 0` = the cap. It is READ FRESH on every call, and
/// every consumer calls this function per tick (`crate::render_prefetch::step_prefetch_fast` via the frame timer's
/// per-tick `lane_cap` read), so a click applies on the next tick with no restart, no folder reopen
/// and no latch to un-set (L43: there is no promoted posture here to demote — the number IS the
/// state, and asking again is the whole mechanism).
pub(crate) fn heic_lane_cap() -> Option<usize> {
    if let Some(n) = heic_lane_cap_env() {
        return Some(n);
    }
    let n = LANE_CAP_SETTING.load(std::sync::atomic::Ordering::Relaxed);
    (n > 0).then_some(n)
}

/// The env lever's parsed value, memoised once (the environment cannot change under a running
/// process in any way this app initiates). Split out of [`heic_lane_cap`] so the precedence rule is
/// one readable `if let` and so the UI can ASK whether the env is governing — which it must, to
/// avoid mounting a control that would silently refuse (ledger L15/L21).
pub(crate) fn heic_lane_cap_env() -> Option<usize> {
    static N: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *N.get_or_init(|| heic_lane_cap_from_env(std::env::var("FALCON_HEIC_LANE_CAP").ok().as_deref()))
}

/// The setting's live value: 0 = uncapped, n > 0 = cap at n. Written by [`set_heic_lane_cap`] (the
/// boot seed from settings.json, and every click on the Developer control).
///
/// v0.8.171: the static's INITIAL value is still 0, and deliberately — it is a pre-seed placeholder,
/// live for the few hundred microseconds between process start and `load_settings`, and the default
/// belongs to the SETTING (where absence can be seen) rather than to this atomic (where it cannot).
/// [`heic_lane_cap_from_settings`] is the only thing that decides what an install with no stored
/// choice gets, and `main` seeds through it before the probe prints a word about the cap.
static LANE_CAP_SETTING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// ── v0.8.171 (OWNER RULING): HEIC SPEED PRIORITY ────────────────────────────────────────────────
//
// The owner's words on the mid-grid abort: *"seems better fit for a toggleable option (something
// like HEIC speed priority) rather than universal default"*. So it is a PRODUCT setting, DEFAULT
// OFF, and the trade it makes is one the person browsing has to be told about rather than one the
// app decides for him — which is why the row's subtitle says both halves out loud.
//
// WHAT IT BUYS: a 48 MP HEIC is ~190 tiles through ONE video engine, 330–1100 ms on an iGPU, and
// the 08-06 laptop log caught that run finishing for photographs the user had already left —
// `full-res #91 skipped (post-decode: current is 95)` after 780 ms of engine time, held while the
// shot ON SCREEN queued behind it. With this on, such a decode stops at the next tile boundary and
// the session goes straight back to the photo the user is actually looking at.
//
// WHAT IT COSTS: a photograph you browse back to has to decode again, because the abandoned decode
// left nothing behind. That is the honest trade and the subtitle states it.
//
// L43 — WHAT UN-SETS IT: the toggle itself, and nothing else. It is READ PER DECODE (see
// `hwheic`'s router), so there is no armed posture to stand down, no folder to reopen and no latch
// anywhere; a flip applies to the next photograph.
static SPEED_PRIORITY: AtomicBool = AtomicBool::new(false);

/// Is HEIC speed priority on? Read per decode by the hardware lane's router — never memoised.
#[inline]
#[cfg(any(windows, test))]
pub(crate) fn heic_speed_priority() -> bool {
    SPEED_PRIORITY.load(Ordering::Relaxed)
}

/// Apply the setting (the boot seed from settings.json, and every click on the row).
pub(crate) fn set_heic_speed_priority(on: bool) {
    SPEED_PRIORITY.store(on, Ordering::Relaxed);
}

/// v0.8.171: the ONE line an abort logs, in the lane's own grammar.
///
/// It is a `log_event` and not a `note_decode_once` on purpose, and the difference is the whole
/// instrument: the lane's decline notes are once-per-reason-per-process because a decline is a
/// standing fact about a file or a box, while an abort is an ordinary, repeating event on a fast
/// browse and the COUNT of them is what the setting is measured by.
#[cfg(any(windows, test))]
pub(crate) fn heic_abort_line(done: usize, total: usize) -> String {
    format!(
        "heic hw: superseded after {done} of {total} tiles — aborted (speed priority). The session \
         went straight back to the photo you are on; this shot has no frame yet and a later ask \
         starts it fresh. NOT a decline and NOT a failure: nothing is memoised, no lane statistic \
         moves, and WIC is not asked."
    )
}

/// v0.8.173 (H2) — **THE BELT'S ABORT SAYS SO TOO.**
///
/// v0.8.172's supersession belt sits at the top of `route()`, before the container read and before a
/// checkout that can block 5000 ms, and it answers the same signal the tile loop answers — but it
/// returned in silence. Two consequences, both about measurement rather than behaviour: the setting
/// is measured by the COUNT of aborts (TESTING.md §8g says exactly that), and a browse fast enough
/// to supersede its decodes BEFORE they start would have banked the whole win invisibly; and a
/// reader diffing a speed-priority run against a plain one would find shots with no full-res line
/// and no reason given, which is the U15 class.
///
/// It is a different sentence from [`heic_abort_line`] because it is a different event — nothing was
/// decoded, no tiles were submitted, no session was ever taken — and printing "after 0 of 0 tiles"
/// would claim a decode that never began. The grammar is deliberately the same up to the dash, so
/// one grep (`heic hw: superseded`) counts both and either can be told apart at a glance.
///
/// ONE line covers BOTH doors: the fast lane reaches the belt through the hook and the detail tier's
/// GPU-colour door reaches it through `decode_full_managed`, and both walk the same `route()`.
#[cfg(any(windows, test))]
pub(crate) fn heic_belt_abort_line() -> String {
    "heic hw: superseded before checkout — aborted (speed priority). The browse had already moved \
     on when this ask reached the lane, so no container was read, no decoder session was taken and \
     no tile was submitted. NOT a decline and NOT a failure: nothing is memoised, no lane statistic \
     moves, and WIC is not asked."
        .to_string()
}

/// v0.8.171 (OWNER RULING: *"based on your analysis, default to cap 4 instead of unlimited in future
/// releases"*) — **THE CAP AN INSTALL GETS WHEN IT HAS NEVER SAID.**
///
/// 4 rather than any other number because it is `MAX_SESSIONS + 1`: the lane holds three decoder
/// sessions, the displayed shot is exempt from the cap, so four speculative decodes plus the one the
/// user is waiting on is exactly one full capful per session plus the interactive frame. Above that
/// the extra asks do not decode sooner — a single video engine time-slices them — they just queue,
/// and the 08-06 laptop pair measured what that queue costs: **30 five-second give-ups uncapped
/// against 4 at cap 4**, each give-up a 6–9.8 s WIC frame, on the same folder and the same binary.
pub(crate) const HEIC_LANE_CAP_DEFAULT: usize = 4;

/// v0.8.171 — **WHAT A STORED SETTING MEANS**, which is the whole of the default flip.
///
/// Three cases and they must stay three, because the owner's ruling has two halves that a two-case
/// answer cannot hold at once:
///
///   * `None` — the key is ABSENT. This install has never touched the control, so it gets the new
///     default. These are the only installs whose behaviour this build changes.
///   * `Some(0)` — the owner chose **Uncapped**, explicitly, at the control. Honoured. It reads
///     identically to the old absent key on disk under the previous schema, which is precisely why
///     the schema had to change: under `i32` there was no way to tell his choice from silence.
///   * `Some(n)` — the owner chose n. Honoured, clamped at load like any hand-edited number.
///
/// The env lever sits ABOVE all three and is unchanged ([`heic_lane_cap`] resolves env > setting >
/// this default, and the boot line names which one spoke).
///
/// # v0.8.172 (G10) — AND `Some(0)` NEEDED A WITNESS, BECAUSE v0.8.169 ALREADY WROTE IT
///
/// The three-case reading above is right and was still not enough, because it assumed the only way a
/// `0` reaches the file is an owner choosing Uncapped. It is not. v0.8.169's `build_settings` writes
/// `heic_lane_cap` on EVERY periodic save, unconditionally, from a Slint property whose declared
/// default was `0` — so every install that so much as ran v0.8.169 for a second has an explicit `0`
/// on disk meaning "the Slint property's default", not "the owner chose Uncapped". Under the
/// three-case rule those installs would keep uncapped forever and the owner's ruling would reach
/// almost nobody.
///
/// So `Some(0)` needs a WITNESS: `marked` is `Settings::heic_lane_cap_set`, written only when the
/// CONTROL is used. `Some(0)` WITH it is a choice and is honoured; `Some(0)` WITHOUT it is v0.8.169's
/// artefact and migrates to the default, once — the next save writes `Some(4)` and the install has an
/// explicit number from then on.
///
/// WHOSE INSTALLS CHANGE, exactly and in full: (a) an absent key — the dev box, which has never had
/// the control; (b) a stored `0` with no marker — every v0.8.169/v0.8.170 install, which is the
/// class this fix exists for. NOT changed: any stored n > 0 (the owner's laptop stores an explicit 4),
/// and a `0` written by the control under this build or later. The one install this cannot rescue is
/// one that chose Uncapped at the control under v0.8.171 alone, in the ~one day that build existed
/// before the marker did — it reads as v0.8.169's artefact and migrates to 4, which is stated here
/// rather than hidden because the alternative was leaving every v0.8.169 install uncapped.
///
/// FALSIFIER (L28): answer `stored.unwrap_or(0)` and the absent-key row reddens (the default never
/// applies); answer `HEIC_LANE_CAP_DEFAULT` for `Some(0)` unconditionally and the explicit-Uncapped
/// row reddens (an owner's deliberate choice silently overridden by an upgrade); ignore `marked` and
/// the v0.8.169-artefact row reddens (the ruling reaches nobody who ran that build).
#[inline]
#[must_use]
pub(crate) fn heic_lane_cap_from_settings(stored: Option<i32>, marked: bool) -> usize {
    match stored {
        None => HEIC_LANE_CAP_DEFAULT,
        Some(0) if !marked => HEIC_LANE_CAP_DEFAULT,
        Some(n) => n.max(0) as usize,
    }
}

/// v0.8.172 (G10): did [`heic_lane_cap_from_settings`] just MIGRATE this install rather than read it?
/// One log line at boot, and only when something actually moved — an install that already carries an
/// explicit number says nothing, which is the no-spam rule every posture line here follows.
#[inline]
#[must_use]
pub(crate) fn heic_lane_cap_migrates(stored: Option<i32>, marked: bool) -> bool {
    stored.is_none() || (stored == Some(0) && !marked)
}

/// v0.8.172 (G10): the migration's one line, naming which of the two causes it was — because they are
/// two different installs and a field log has to be able to say which one it is looking at.
pub(crate) fn lane_cap_migration_line(stored: Option<i32>, to: usize) -> String {
    let cause = if stored.is_none() {
        "this install has no `heic_lane_cap` key at all (it has never had the control)"
    } else {
        "this install stores `heic_lane_cap: 0` with no `heic_lane_cap_set` witness, which is \
         v0.8.169's unconditional save of a Slint property default rather than a choice"
    };
    format!(
        "heic lane cap: MIGRATED to {to} — {cause}. The owner's 08-06 ruling makes {to} the default \
         (uncapped measured 30 five-second give-ups against 4 on the same folder). One-shot: the \
         next settings save writes an explicit number, and moving the control to Uncapped from now \
         on records a witness and is obeyed for good."
    )
}

/// Upper end of the developer control for speculative HEIC jobs; 0 selects Uncapped, so the typed slot starts at 1.
/// 18 is the fast pool's width on 20 logical cores ([`crate::decode_pool_workers`]: cores − 2), the owner's
/// machines; the control keeps that range on every machine. It is not a limit on the pool: [`admission_cap`] takes
/// `min(lane, costly)`, so any value at or above the costly cap (`fast_prefetch::costly_prefetch_cap`,
/// a quarter of the pool, 2 to 6) does nothing.
pub(crate) const LANE_CAP_UI_MAX: usize = 18;

/// Apply a cap from the settings file or the Developer control. Clamps to `0..=LANE_CAP_UI_MAX`,
/// where 0 keeps its "uncapped" meaning. Returns the value actually stored, so the caller can write
/// the clamped number back to the UI property rather than leaving the two disagreeing.
pub(crate) fn set_heic_lane_cap(n: usize) -> usize {
    let v = n.min(LANE_CAP_UI_MAX);
    LANE_CAP_SETTING.store(v, std::sync::atomic::Ordering::Relaxed);
    v
}

/// The Developer card's status line — state-derived, composed here because it carries a NUMBER
/// (Slint has no int+string concatenation) and because the SOURCE it names is a Rust fact.
///
/// Three sentences for three worlds, the U15 discipline the `heic hw:` boot line already follows:
/// the env lever governing, the setting capping, and uncapped. "The env is set" and "the setting is
/// set to the same number" must not read alike — a measurement pass that confuses them is measuring
/// an arm it did not choose.
pub(crate) fn lane_cap_note(env: Option<usize>, setting: usize) -> String {
    match env {
        Some(n) => tr_format!(
            "FALCON_HEIC_LANE_CAP={cap} is set in this process's environment and overrides this control for the whole run. The saved setting takes over on the next launch without it.",
            cap = n
        ),
        None if setting > 0 => tr_format!(
            "At most {setting} speculative HEIC decodes in flight on a folder the hardware lane has promoted to CHEAP. The displayed photo is exempt, so the ceiling is {ceiling}. Applies live.",
            setting = setting,
            ceiling = setting.saturating_add(1)
        ),
        // v0.8.171: "the shipped default" moved to the OTHER arm, and this sentence has to move
        // with it or the card tells the owner the opposite of what the build does.
        None => i18n::tr(
            "Speculative concurrency on a promoted (CHEAP) folder is UNCAPPED. The shipped default is 4 — on the 08-06 laptop pair, uncapped produced 30 five-second give-ups to WIC against 4 at cap 4, because one video engine time-slices the extra asks rather than serving them.",
        )
        .to_string(),
    }
}

/// The parse, split out for testability. `None` for unset, empty, `0`, negative or non-numeric —
/// every one of those means "the lever is not armed", and an unparseable value must never silently
/// arm a cap of some default the operator did not choose.
#[inline]
pub(crate) fn heic_lane_cap_from_env(v: Option<&str>) -> Option<usize> {
    v.and_then(|s| s.trim().parse::<usize>().ok()).filter(|&n| n > 0)
}

/// v0.8.157 (§4/§5): the cap in force for THIS tick's admissions.
///
/// THE ONE-WAY RULE, restated for the lever: `FALCON_HEIC_LANE_CAP` may only ever TIGHTEN. A lever
/// that could raise the costly cap would be a way to hand the whole pool back to software HEVC decodes
/// from the environment, which is the exact flood v0.8.112/R1 made structurally impossible. `min` is
/// the whole enforcement.
///
/// FALSIFIER (L28): return `lane.unwrap_or(costly)` and `the_lane_cap_lever_may_only_tighten`
/// reddens.
#[inline]
pub(crate) fn admission_cap(costly: usize, lane: Option<usize>) -> usize {
    match lane {
        Some(n) => n.min(costly),
        None => costly,
    }
}

#[cfg(test)]
#[path = "publish_gate_tests.rs"]
mod tests;
