//! Power and the modes: the power source, its watch thread and the battery check, the adapter power preference,
//! Performance, Balanced, Power saver and Custom and the mode in effect, the limits each mode sets (frame rate
//! ceiling, prepare-ahead windows, concurrency, thumbnails), and the words the modes show and log.
use super::*;

// ── v0.8.195 (EFFICIENCY MODE — the on-battery posture) ────────────────────────────
//
// OWNER RULING (2026-08-30): *"go with option c for the efficiency mode."* ONE Settings control,
// three states — **Auto (follow power source) | On | Off, DEFAULT Auto**. Auto arms the posture on
// battery or while Windows' own Battery saver is on; On is a manual quiet mode (valid on a desktop:
// thermals and fan noise); Off is byte-for-byte the behaviour of every build before this one.
//
// WHAT THE POSTURE MAY CUT, and this is the whole scope rule: **SPECULATIVE work only.** It never
// touches the displayed shot's own pipeline, the compare halves, an explicit ask, ROI/zoom serving
// or the strip's thumbs. Every one of those exemption sets receives ZERO edits this round — each
// consumer composes with a gate that already carries them, so the exemptions are INHERITED rather
// than re-stated, which is the only way five new cuts can be made without five new chances to lose
// one. It does not touch the tick clock (a third rate would force re-deriving the five asserted
// inequalities in `posture_tests` in `fast_prefetch_tests.rs`) and it does not touch
// `PowerPreference` (a boot-only device pick — a `LowPower` arm would be a session latch,
// i.e. the L43 class).
//
// L43 THROUGHOUT: nothing here latches. The posture is re-derived from the live snapshot and the
// live setting on EVERY evaluation, once per tick. Unplug and it engages within one watcher period;
// re-plug and it releases within one; no re-scan, no folder reopen, no cache teardown, nothing to
// stand down. The lane cap's own words apply verbatim: *"there is no promoted posture here to
// demote — the number IS the state, and asking again is the whole mechanism."*

/// Where the machine's power is coming from, as `GetSystemPowerStatus` answers it.
///
/// **L42 — THE BYTES DECIDE.** `ACLineStatus` is a `u8` with three documented values and
/// [`power_snapshot_from_raw`] maps them NUMERICALLY. Nothing in this round matches on a Debug
/// string, a formatted name, or anything else that a rename could quietly re-point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PowerSource {
    /// Mains. `ACLineStatus == 1`.
    Ac,
    /// Battery. `ACLineStatus == 0`.
    Dc,
    /// **A desktop's honest answer, and a real one** — `255`, which is what a machine with no
    /// battery and most VMs report (the dev box included). Auto must NEVER engage on it: a desktop
    /// that silently browsed at a battery posture would be the L17 class, a control whose label
    /// promises to follow the power source doing something else entirely. See [`mode_in_effect`].
    Unknown,
}

/// One reading of the machine's power state — both fields decoded from struct bytes, nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PowerSnapshot {
    pub(crate) source: PowerSource,
    /// Windows' OWN **Battery saver** state — `SystemStatusFlag & 1`. It arrives free in the same
    /// call, and it is the user saying "use less power" in the operating system's own words, so Auto
    /// honours it whatever the line status says (a laptop on mains with Battery saver forced on is
    /// still a machine whose owner has asked for less work).
    pub(crate) saver: bool,
}

impl PowerSnapshot {
    /// What the app believes before the watcher's first event lands, and on every non-Windows build.
    /// Deliberately the arm that never engages Auto: an unmeasured power state must not be spent as
    /// if it were a measurement (L30).
    pub(crate) const UNKNOWN: PowerSnapshot =
        PowerSnapshot { source: PowerSource::Unknown, saver: false };
}

/// Decode a `SYSTEM_POWER_STATUS` into the two facts the posture needs. Split out of the FFI so the
/// mapping is a table a test can walk with no battery, no laptop and no Windows.
///
/// FALSIFIER (L28): fold `255` into `Dc` (or into `Ac`) and
/// `a_desktops_unknown_power_source_never_engages_auto` reddens by name — 255 is exactly what the
/// dev box and every VM report, so either fold turns Auto into a permanent ON or a permanent OFF on
/// the class of machine most likely to be running it. Read the saver bit as `!= 0` on the whole byte
/// rather than `& 1` and the `saver` row breaks on any future flag Windows adds to that field.
#[inline]
#[must_use]
#[cfg(any(windows, test))]
pub(crate) fn power_snapshot_from_raw(ac_line_status: u8, system_status_flag: u8) -> PowerSnapshot {
    PowerSnapshot {
        source: match ac_line_status {
            0 => PowerSource::Dc,
            1 => PowerSource::Ac,
            _ => PowerSource::Unknown,
        },
        saver: system_status_flag & 1 != 0,
    }
}

/// v1.0 MERGE TAIL [B-R2, L15] — **THE macOS DECODER, and the desktop it has to admit exists.**
///
/// The merge's first macOS `power_probe` arm answered `on_battery_power()` alone, i.e. `Dc` or `Ac`
/// and nothing else. `IOPSGetProvidingPowerSourceType` on a Mac mini / Studio / iMac / Mac Pro
/// returns `"AC Power"`, so that arm answered `Ac` on a machine with NO BATTERY — and the Auto
/// branch of the Efficiency card's status line then read **"Waiting for battery power."** for ever, on a
/// computer where the wait can never end and the sentence offers no next step. Windows has always
/// distinguished this (`ACLineStatus == 255` ⇒ `Unknown`) and owns the honest sentence for it,
/// **"No battery detected — Auto never activates on this computer."**, with its own rig row. The
/// merge is the commit that created a platform on which that string was unreachable.
///
/// The information is in the same IOKit blob the arm already copies: `IOPSCopyPowerSourcesList`
/// returns an EMPTY array when the machine has no internal power source. So:
///
/// * `count == 0` ⇒ `Unknown` — a desktop. [`mode_in_effect`]'s "Unknown never forces it" rule
///   already handles it, and the honest desktop sentence fires.
/// * `"Battery Power"` ⇒ `Dc` (the `kIOPMBatteryPowerKey` string; `"AC Power"` and `"UPS Power"`
///   are both mains — a UPS is wall power that happens to have a battery behind it).
/// * anything else with at least one source ⇒ `Ac`.
///
/// `saver` is **always false** and that is a scope statement, not an omission: macOS Low Power Mode
/// is a real setting and is NOT read for v1.0. The consequence is bounded and in the user's favour —
/// a Mac on mains with Low Power Mode on is treated as mains, so Auto declines rather than engaging
/// on a signal Falcon has not read. (Windows gets its saver bit free in the same call, which is the
/// only reason that arm has one.)
///
/// PURE, so it is a table a test can walk on any host — which matters more than usual here, because
/// the arm that calls it can only ever RUN on the mac CI.
///
/// FALSIFIER (L28): fold `count == 0` into the `Ac` arm and
/// `a_battery_less_mac_reads_unknown_and_never_engages_auto` reddens on its first assert; make
/// `saver` anything but `false` and its last row reddens.
#[inline]
#[must_use]
#[cfg(any(target_os = "macos", test))]
pub(crate) fn mac_power_from_sources(count: usize, providing_type: &str) -> PowerSnapshot {
    if count == 0 {
        return PowerSnapshot::UNKNOWN; // no internal power source: a desktop Mac
    }
    PowerSnapshot {
        source: if providing_type == "Battery Power" { PowerSource::Dc } else { PowerSource::Ac },
        saver: false, // macOS Low Power Mode is out of scope for v1.0 — see the doc above
    }
}

/// `FALCON_POWER_SIM` — **the only way to exercise Auto on a machine with no battery**, which is
/// every machine this round was written on. When set, the watcher publishes the simulated snapshot
/// INSTEAD of calling Windows, and the boot line says so in as many words, so a log from a simulated
/// run can never be mistaken for a measurement of a real one (L30/U15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PowerSim {
    Ac,
    Dc,
    /// Deliberately the interesting third case: mains **with** Windows' Battery saver on. It is not
    /// the battery arm, and Auto must engage on it for a different reason.
    Saver,
}

impl PowerSim {
    /// The snapshot this lever publishes instead of the API's.
    #[must_use]
    pub(crate) fn snapshot(self) -> PowerSnapshot {
        match self {
            PowerSim::Ac => PowerSnapshot { source: PowerSource::Ac, saver: false },
            PowerSim::Dc => PowerSnapshot { source: PowerSource::Dc, saver: false },
            PowerSim::Saver => PowerSnapshot { source: PowerSource::Ac, saver: true },
        }
    }

    /// The lever's own token, so every line quotes WHAT WAS EXPORTED rather than a paraphrase of it.
    #[must_use]
    pub(crate) fn token(self) -> &'static str {
        match self {
            PowerSim::Ac => "ac",
            PowerSim::Dc => "dc",
            PowerSim::Saver => "saver",
        }
    }
}

/// The lever's PARSE, split out so it is testable without touching the process environment (the
/// [`classic_posture_from_env`] convention — the `OnceLock` below would otherwise poison every later
/// test in the binary). EXACT-MATCH arms and nothing else: a typo, an empty export, `"1"`, `"DC"` —
/// all of them mean "no simulation", because a simulation lever that guesses is worse than none.
#[inline]
#[must_use]
pub(crate) fn power_sim_from_env(v: Option<&str>) -> Option<PowerSim> {
    match v {
        Some("ac") => Some(PowerSim::Ac),
        Some("dc") => Some(PowerSim::Dc),
        Some("saver") => Some(PowerSim::Saver),
        _ => None,
    }
}

/// The parsed lever, memoised for the process (the environment cannot change under a running
/// process in any way this app initiates).
pub(crate) fn power_sim() -> Option<PowerSim> {
    static S: std::sync::OnceLock<Option<PowerSim>> = std::sync::OnceLock::new();
    *S.get_or_init(|| power_sim_from_env(std::env::var("FALCON_POWER_SIM").ok().as_deref()))
}

/// The retired Efficiency setting's three states (`Settings::efficiency_mode`). Since round 2a
/// (26 October 2026) they are read once, by the migration to the mode control ([`migrate_modes`]),
/// and by nothing else. `0` was the default and the absent-key answer.
pub(crate) const EFFICIENCY_AUTO: u8 = 0;
pub(crate) const EFFICIENCY_ON: u8 = 1;
pub(crate) const EFFICIENCY_OFF: u8 = 2;

/// What a stored Efficiency value MEANT. Out of range — a hand-edited file — is Auto, the old
/// default, so the migration has exactly three rows.
#[inline]
#[must_use]
pub(crate) fn efficiency_mode_from_settings(stored: i32) -> u8 {
    match stored {
        1 => EFFICIENCY_ON,
        2 => EFFICIENCY_OFF,
        _ => EFFICIENCY_AUTO,
    }
}

/// `FALCON_EFFICIENCY=0` — since round 2a, the session switch that turns "Use Power saver on battery
/// power" off for this run, so one binary can be compared on battery with and without the battery
/// rule. The setting still mounts and still persists; the Settings line says the switch is off.
///
/// **Default ON**, disabled by an explicit zero and by nothing else — the
/// [`settings_throttle_from_env`] convention, for its stated reason.
pub(crate) fn efficiency_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| efficiency_enabled_from_env(std::env::var("FALCON_EFFICIENCY").ok().as_deref()))
}

/// The parse, split out for testability (the [`settings_throttle_from_env`] shape verbatim).
#[inline]
#[must_use]
pub(crate) fn efficiency_enabled_from_env(v: Option<&str>) -> bool {
    v != Some("0")
}

// ── 2026-10-26 (round 2a): THE MODE CONTROL ─────────────────────────────────────────────────────
//
// One choice shapes how hard Falcon works: **Performance**, **Balanced** or **Power saver**. It
// replaces Efficiency mode; Power saver keeps everything engaged Efficiency did. The saved choice is
// `Settings::mode`. "Use Power saver on battery power" (`Settings::battery_power_saver`, on by
// default) puts Power saver in effect on battery, or with Windows' Battery saver on, WITHOUT changing
// the saved mode: back on mains the saved mode returns on the next tick (L43 — nothing here latches
// except the one override below, and that one clears on any power change).
//
// [`mode_in_effect`] decides once per tick; [`mode_limits`] turns its answer into the numbers every
// consumer reads. Nothing in this block ever writes the saved mode: the Settings row and the ask
// toast's "Switch to …" pill are the only writers (L44 — the change-check save stores what the user
// chose, never what the battery imposed).

/// The saved mode's values, in the Settings control's order.
pub(crate) const MODE_PERFORMANCE: u8 = 0;
pub(crate) const MODE_BALANCED: u8 = 1;
pub(crate) const MODE_POWER_SAVER: u8 = 2;
/// Round 2b: the user's own numbers ([`CustomLimits`]), starting as a copy of Balanced. For the
/// battery switch it is like Balanced: on battery Power saver is in effect and Custom's numbers are
/// untouched (L44).
pub(crate) const MODE_CUSTOM: u8 = 3;

/// The saved mode's LIVE copy — written by the boot seed, the Settings row and the ask toast's
/// "Switch to …" pill, and by nothing else. Read fresh on every tick (the [`heic_speed_priority`]
/// discipline), so a click applies on the next tick with no restart.
static SAVED_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(MODE_BALANCED);
/// …and the battery switch's.
static BATTERY_POWER_SAVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The mode the user chose. Never memoised by any caller.
#[inline]
#[must_use]
pub(crate) fn saved_mode() -> u8 {
    SAVED_MODE.load(Ordering::Relaxed)
}

/// Apply the saved mode (the boot seed, a Settings click, a "Switch to …" pill). Returns the value
/// that went live, so the caller mirrors the number the app is using rather than the file's.
pub(crate) fn set_saved_mode(stored: i32) -> u8 {
    let m = mode_from_settings(stored);
    SAVED_MODE.store(m, Ordering::Relaxed);
    m
}

/// What a stored mode MEANS. Out of range — a hand-edited file — is Balanced, the default, never an
/// unmountable index.
#[inline]
#[must_use]
pub(crate) fn mode_from_settings(stored: i32) -> u8 {
    match stored {
        0 => MODE_PERFORMANCE,
        2 => MODE_POWER_SAVER,
        3 => MODE_CUSTOM,
        _ => MODE_BALANCED,
    }
}

/// "Use Power saver on battery power", live.
#[inline]
#[must_use]
pub(crate) fn battery_power_saver() -> bool {
    BATTERY_POWER_SAVER.load(Ordering::Relaxed)
}

pub(crate) fn set_battery_power_saver(on: bool) {
    BATTERY_POWER_SAVER.store(on, Ordering::Relaxed);
}

/// Why the mode in effect is what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModeReason {
    /// The saved mode — the user's own choice.
    Chosen,
    /// Power saver, because Falcon is running on battery and the battery switch is on.
    Battery,
    /// Power saver, because Windows' Battery saver is on (on mains or not) and the switch is on.
    BatterySaver,
}

/// The mode in effect this tick and the reason for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ModeInEffect {
    pub(crate) mode: u8,
    pub(crate) reason: ModeReason,
}

impl ModeInEffect {
    /// Power saver imposed by the power state rather than chosen.
    #[inline]
    #[must_use]
    pub(crate) fn forced(self) -> bool {
        self.reason != ModeReason::Chosen
    }
}

/// **THE MODE DECISION.** Pure over five inputs, evaluated once per tick, and read from that one
/// local by every consumer.
///
/// * A saved Power saver is Power saver, on any power source.
/// * Otherwise the battery switch decides: on battery (`Dc`) or with Windows' Battery saver on, Power
///   saver is in effect and the saved mode is untouched. **`Unknown` never forces it** — a desktop
///   that reports no battery honestly runs its saved mode (L15/L17).
/// * `env_disabled` (`FALCON_EFFICIENCY=0`) and `held` (the "until the power source changes"
///   override, [`mode_override_step`]) each turn the battery rule off; neither touches a chosen mode.
///
/// FALSIFIER (L28): let `Unknown` force Power saver and the desktop rows of
/// `the_mode_in_effect_truth_table` redden; drop the `saver` term and the Battery-saver-on-mains row
/// reddens; consult the switch before the saved Power saver and the switch-off row reddens.
#[inline]
#[must_use]
pub(crate) fn mode_in_effect(
    saved: u8,
    battery_switch: bool,
    snap: PowerSnapshot,
    env_disabled: bool,
    held: bool,
) -> ModeInEffect {
    let chosen = ModeInEffect { mode: saved, reason: ModeReason::Chosen };
    if saved == MODE_POWER_SAVER || !battery_switch || env_disabled || held {
        return chosen;
    }
    match (snap.source, snap.saver) {
        (PowerSource::Dc, _) => ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::Battery },
        (_, true) => ModeInEffect { mode: MODE_POWER_SAVER, reason: ModeReason::BatterySaver },
        _ => chosen,
    }
}

/// **THE OVERRIDE, ONE TICK AT A TIME.** The ask toast's battery pill ("Use Balanced until the power
/// source changes") stores the power reading it was chosen under; this keeps it only while that
/// reading is unchanged. L43 — WHAT UN-SETS IT: any power change (source or Battery saver), and once
/// cleared it never comes back on its own, so mains → battery → mains → battery is Power saver again.
///
/// FALSIFIER (L28): compare only `source` and the Battery-saver row of
/// `use_balanced_until_the_power_source_changes_clears_on_any_change` reddens; return `at` unchanged
/// when it differs and the override survives the round trip.
#[inline]
#[must_use]
pub(crate) fn mode_override_step(at: Option<PowerSnapshot>, now: PowerSnapshot) -> Option<PowerSnapshot> {
    at.filter(|s| *s == now)
}

/// What the speed panel does with a speed above the mode's own limit (round 2a, owner's design).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModeAsk {
    /// "{fps} photos/s needs {target}." — [Switch to {target}] [Keep {the mode in effect}].
    Switch { target: u8 },
    /// Power saver is in effect only because of the power state — [Use {saved} until the power
    /// source changes] [Keep Power saver].
    Hold { saved: u8 },
}

/// **THE SPEED PANEL'S ASK, PURE.** `None` commits the pick (it is within the mode's limit, or the
/// mode has none). Above it, a Power saver the power state imposed offers the saved mode until the
/// power source changes; otherwise the lightest mode whose own limit allows the pick is offered —
/// Balanced from Power saver when Balanced's limit allows it, else Performance, which has none.
///
/// FALSIFIER (L28): drop the Balanced arm and the Power-saver-to-20 row of
/// `the_speed_panel_asks_for_the_lightest_mode_that_allows_the_pick` reddens with "needs Performance";
/// ask before the `forced` arm and the battery row offers a switch the battery would overrule.
#[must_use]
pub(crate) fn mode_ask(fps: f32, limit: f32, in_effect: u8, forced: bool, saved: u8, balanced_limit: f32) -> Option<ModeAsk> {
    if !(limit > 0.0 && fps > limit + 0.01) {
        return None;
    }
    if forced {
        return Some(ModeAsk::Hold { saved });
    }
    let target = if in_effect == MODE_POWER_SAVER && fps <= balanced_limit + 0.01 {
        MODE_BALANCED
    } else {
        MODE_PERFORMANCE
    };
    Some(ModeAsk::Switch { target })
}

/// The mode's name as the interface prints it.
#[must_use]
pub(crate) fn mode_name(mode: u8) -> &'static str {
    match mode {
        MODE_PERFORMANCE => i18n::tr("Turbo"),
        MODE_POWER_SAVER => i18n::tr("Eco"),
        MODE_CUSTOM => i18n::tr("Custom"),
        _ => i18n::tr("Balanced"),
    }
}

/// …and as the log prints it (always English, so a log reads the same in every language).
#[must_use]
pub(crate) fn mode_log_name(mode: u8) -> &'static str {
    match mode {
        MODE_PERFORMANCE => "Turbo",
        MODE_POWER_SAVER => "Eco",
        MODE_CUSTOM => "Custom",
        _ => "Balanced",
    }
}

/// One `min()` term, and it is the whole of the browse-rate cut — pure so the "a user below the
/// ceiling is untouched" half is a row rather than a promise. The ceiling is
/// [`EfficiencyLimits::ceiling_fps`], derived per tick by [`mode_limits`]; Performance's is infinite.
///
/// FALSIFIER (L28): return `limits.ceiling_fps` unconditionally when engaged and the
/// user-below-the-ceiling row of `the_efficiency_browse_ceiling_only_ever_takes_rate_away` reddens —
/// a 5 fps setting would be SPED UP by a mode whose job is to slow things down.
#[inline]
#[must_use]
pub(crate) fn efficiency_scrub_cap(fps: f32, limits: EfficiencyLimits) -> f32 {
    if limits.engaged {
        fps.min(limits.ceiling_fps)
    } else {
        fps
    }
}

/// The power reading in the app's own words, never in more certainty than the snapshot supports.
///
/// A simulated run says so, and quotes the exported token. `Unknown` says "no battery reported",
/// which is the honest thing to print on a desktop (L15: a fresh install on a desktop must read
/// correct, not broken).
#[must_use]
fn power_phrase(snap: PowerSnapshot, sim: Option<PowerSim>) -> String {
    if let Some(s) = sim {
        return format!("simulated {}", s.token());
    }
    match (snap.source, snap.saver) {
        (PowerSource::Dc, true) => "battery, Battery saver on".to_string(),
        (PowerSource::Dc, false) => "battery".to_string(),
        (PowerSource::Ac, true) => "AC, Battery saver on".to_string(),
        (PowerSource::Ac, false) => "AC".to_string(),
        (PowerSource::Unknown, true) => "Battery saver on".to_string(),
        (PowerSource::Unknown, false) => "no battery reported".to_string(),
    }
}

/// **THE ONE BOOT LINE**, and it states the mode IN EFFECT derived from the measured snapshot, not
/// the fact that a watcher started (L30). Said once, at the watcher's first event.
#[must_use]
pub(crate) fn mode_boot_line(
    saved: u8,
    battery_switch: bool,
    eff: ModeInEffect,
    snap: PowerSnapshot,
    sim: Option<PowerSim>,
    env_disabled: bool,
) -> String {
    let switch = if !battery_switch {
        "off"
    } else if env_disabled {
        "off for this session (FALCON_EFFICIENCY=0)"
    } else {
        "on"
    };
    format!(
        "mode: {} saved, Eco on battery {switch} ({}) — in effect: {}",
        mode_log_name(saved),
        power_phrase(snap, sim),
        mode_log_name(eff.mode)
    )
}

/// ONE line per change of the mode in effect, change-only — never per tick (U15). Keyed on the mode
/// in effect AND its reason, so a setting change and a power change both print, neither twice.
#[must_use]
pub(crate) fn mode_transition_line(
    eff: ModeInEffect,
    saved: u8,
    snap: PowerSnapshot,
    sim: Option<PowerSim>,
) -> String {
    let why = match eff.reason {
        ModeReason::Chosen => "chosen".to_string(),
        ModeReason::Battery | ModeReason::BatterySaver => {
            format!("{}; saved {}", power_phrase(snap, sim), mode_log_name(saved))
        }
    };
    format!("mode: in effect {} ({why})", mode_log_name(eff.mode))
}

/// The toast a POWER change raises when it moves Power saver in or out (owner's wording, 26 October:
/// "On battery — Power saver" / "Back on mains — Balanced"). Not a warning, so no persisted
/// `NotifEntry`. Battery saver gets its own sentence, because "On battery" said to a laptop on mains
/// with Battery saver on would be untrue (L17).
#[must_use]
pub(crate) fn mode_power_toast(prev: ModeInEffect, now: ModeInEffect, saved: u8) -> String {
    match (now.reason, prev.reason) {
        (ModeReason::Battery, _) => {
            tr_format!("On battery — {mode}", mode = mode_name(MODE_POWER_SAVER))
        }
        (ModeReason::BatterySaver, _) => {
            tr_format!("Battery saver is on — {mode}", mode = mode_name(MODE_POWER_SAVER))
        }
        (ModeReason::Chosen, ModeReason::BatterySaver) => {
            tr_format!("Battery saver is off — {mode}", mode = mode_name(saved))
        }
        (ModeReason::Chosen, _) => tr_format!("Back on mains — {mode}", mode = mode_name(saved)),
    }
}

// ── v0.8.195 FIX TAIL (architect ruling on skeptics A + B) ────────────────────────────

/// The boot line's PROBE clause — and a simulated read gets no number, because it took none.
#[must_use]
pub(crate) fn efficiency_boot_suffix(probe_us: Option<u128>) -> String {
    match probe_us {
        Some(us) => format!(" (power probe took {us} µs)"),
        None => " (simulated — no probe was taken)".to_string(),
    }
}

/// **THE BROWSE-SPEED POPUP'S OWN SENTENCE.** The popup's title IS the user's number and its pill
/// sits on the user's stop, so while a mode holds the browse below it the popup must say so.
///
/// EMPTY unless it is BINDING: Performance, or a setting already at or below the ceiling, and there
/// is nothing to say and nothing mounts (L4 — the mount is the `if`, and the emptiness drives it).
///
/// FALSIFIER (L28): return the sentence unconditionally and the released / at-the-ceiling /
/// below-the-ceiling rows of `the_browse_popup_speaks_only_when_the_posture_is_binding` redden.
#[must_use]
pub(crate) fn scrub_fps_mode_note(limits: EfficiencyLimits, user_fps: f32) -> String {
    efficiency_rate_sentence(limits, user_fps)
}

/// **THE MODE ROW'S STATUS LINE** (round 2a): what is in effect and why, then what it is doing to
/// the browse right now. Every state the row can be in reads differently: a chosen mode, Power saver
/// on battery, on Battery saver, the "until the power source changes" override, a desktop with no
/// battery (the switch can never act there, and must not look broken — L15), and the session switch.
///
/// FALSIFIER (L28): drop the `Unknown` arm and the desktop row of
/// `the_mode_note_answers_every_state_the_row_can_be_in` reddens; return the chosen sentence for a
/// forced Power saver and the battery row reddens.
#[must_use]
pub(crate) fn mode_note(
    saved: u8,
    battery_switch: bool,
    eff: ModeInEffect,
    snap: PowerSnapshot,
    sim: Option<PowerSim>,
    env_disabled: bool,
    held: bool,
    limits: EfficiencyLimits,
    user_fps: f32,
    user_super: bool,
) -> String {
    let mode = mode_name(eff.mode);
    let head = match eff.reason {
        ModeReason::Battery => tr_format!("On battery: {mode}.", mode = mode),
        ModeReason::BatterySaver => tr_format!("Battery saver is on: {mode}.", mode = mode),
        ModeReason::Chosen if held => tr_format!("Until the power source changes: {mode}.", mode = mode),
        ModeReason::Chosen => tr_format!("In effect: {mode}.", mode = mode),
    };
    // Why the battery switch is not acting, when it is on and could have.
    let switch = if !battery_switch || saved == MODE_POWER_SAVER {
        String::new()
    } else if env_disabled {
        format!(
            " {}",
            i18n::tr("Eco on battery is turned off for this session by FALCON_EFFICIENCY=0.")
        )
    } else if snap.source == PowerSource::Unknown && !snap.saver {
        format!(" {}", i18n::tr("No battery detected, so this computer never switches to Eco by itself."))
    } else {
        String::new()
    };
    // A simulated run must not read as a measured one on the sheet either (the B-O3 principle).
    let sim_note = if sim.is_some() { format!(" {}", i18n::tr("(simulated)")) } else { String::new() };
    let rate = efficiency_rate_sentence(limits, user_fps);
    let sampling = efficiency_sampling_sentence(limits, user_super);
    let live: String = [rate, sampling].into_iter().filter(|s| !s.is_empty()).map(|s| format!(" {s}")).collect();
    format!("{head}{switch}{sim_note}{live}")
}

/// **WHAT THE `scrub res →` LINE'S SUFFIX SAYS** (skeptic A, O3 — CONFIRMED).
///
/// Three outcomes were already distinguished in the log because a clear is a full re-decode and the
/// 2026-07-06 lag hunt chased invisible flips. v0.8.195 added a FOURTH — a grow whose re-decode
/// sweep is being withheld (by Power saver since round 2a) — and it is the only surface that
/// distinguishes "the sweep is held" from "the cache happened to be warm".
///
/// v0.8.196 fix tail (skeptic B, R6): the first term is **`cleared`**, not `tier_flip`. A
/// mode-driven tier flip keeps both caches (see `step_adaptive_res`), so a line that said "cache
/// cleared" on it would be describing work the app deliberately did not do.
///
/// FALSIFIER (L28): feed it `tier_flip` instead of `cleared` and the posture-edge rows of
/// `a_posture_tier_flip_never_clears_a_cache` redden.
#[must_use]
pub(crate) fn adaptive_res_suffix(cleared: bool, grew: bool, power_saver: bool) -> &'static str {
    if cleared {
        " — cache cleared"
    } else if grew && power_saver {
        // The frames are kept and still displaying, exactly as on the row below; what is different
        // is that the re-decode sweep is not being dispatched while Power saver holds.
        " — grow, stale kept (held — Eco)"
    } else if grew {
        " — grow, stale kept for re-decode"
    } else {
        " — shrink, cache kept"
    }
}

/// **WHAT THE TICK DOES ABOUT A CHANGE OF THE MODE IN EFFECT** — a pure verdict on the
/// [`ColourWatchVerdict`] pattern, so the edge is a table.
///
/// **`(None, _) => Adopt`.** A session that OPENS on battery has not transitioned: announcing one
/// would be the v0.8.178 (W4 tail) seeding defect and would pop the toast at every battery launch.
/// The boot line states that session's mode; the edge cell adopts it silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModeEdge {
    /// Nothing changed — say nothing.
    Nothing,
    /// No state observed yet: record it and say nothing.
    Adopt,
    /// A real change — log one line.
    Log,
    /// …and a POWER change moved Power saver in or out, which is the only edge the user did not
    /// perform himself, so it is the only one that also raises a toast.
    LogAndToast,
}

/// The edge, PURE. `prev` is last tick's mode in effect and power reading; the toast needs both to
/// tell a power change (toast) from a click on the switch, the row or the override pill (no toast).
///
/// FALSIFIER (L28): return `Log` for a `None` previous state and the adopt rows of
/// `the_mode_edge_adopts_a_boot_baseline_and_toasts_only_a_power_change` redden; drop the
/// `prev_snap != snap` term and the switch-click row reddens with a toast for something the user
/// just did.
#[inline]
#[must_use]
pub(crate) fn mode_edge(
    prev: Option<(ModeInEffect, PowerSnapshot)>,
    now: ModeInEffect,
    snap: PowerSnapshot,
) -> ModeEdge {
    match prev {
        None => ModeEdge::Adopt,
        Some((p, _)) if p == now => ModeEdge::Nothing,
        Some((p, prev_snap)) if p.forced() != now.forced() && prev_snap != snap => ModeEdge::LogAndToast,
        Some(_) => ModeEdge::Log,
    }
}

/// **THE CLASSIC-POSTURE BOOT LINE** (skeptic A, O2 — CONFIRMED), extracted so the exception it now
/// has to name is a string a test can read.
///
/// `FALCON_CLASSIC_POSTURE=1` promises *"v0.8.110 restored: full prefetch window for every format,
/// no costly-decode pool cap"*. With Balanced or Power saver in effect — Balanced is the SHIPPED
/// DEFAULT — both clauses are false: every format takes the mode's runway and concurrency, and the
/// kept window is the mode's. The RULING keeps the modes ungated on this switch — classic posture
/// reverts the v0.8.111 posture, not every later feature — so the line names the exception and how
/// to close it.
#[must_use]
pub(crate) fn classic_posture_boot_line() -> &'static str {
    "pool posture: CLASSIC (FALCON_CLASSIC_POSTURE=1) — v0.8.110 restored: full prefetch window for \
     every format, no costly-decode pool cap, no folder-open detail priming, and every tier decodes \
     its own frame (no derive-from-full-res). ONE EXCEPTION, round 2a: this switch does NOT revert \
     THE MODE CONTROL, which is not part of v0.8.110 — while Balanced, Eco or Custom is IN EFFECT \
     every format takes the mode's runway, concurrency and kept window, and Eco also paces \
     speculative publishes, whatever the clauses above say. Choose Turbo (and set \
     FALCON_EFFICIENCY=0 on battery) for the full v0.8.110 browse."
}

// ── v0.8.196 (EFFICIENCY WAVE 2, §A): THE LIMITS THE POSTURE DERIVES FROM MEASUREMENT ───────────
//
// **WHAT THE FIELD LOG SAID, AND WHY THREE FIXED NUMBERS COULD NOT ANSWER IT.** v0.8.195 shipped a
// posture built out of three constants — the costly concurrency cap (4 of 18 workers), the costly
// runway (8 ahead / 3 behind) and a 20 fps browse ceiling — and the owner's laptop
// (the September 2026 battery measurement, RaptorLake-S iGPU, real battery)
// showed all three being the wrong shape at once. No nvJPEG, so a fast JPG decode measured
// 447 → 628 → 1733 ms; the posture then held speculative concurrency at 4 (`costly=4/4` on nearly
// every perf line) so PRODUCTION was `dec=3–7/s`; and the clock over it still ran at 20. Every browse
// step therefore landed on a frame that was not ready. The ceiling was not the complaint — the clock
// outrunning production was, which is the round-4 macOS class in another costume.
//
// So the three numbers stop being constants while the posture is engaged and become ONE derivation
// over ONE measured input: the per-decode latency `L` the fast tier is actually paying on this box,
// right now.
//
//   * **CONCURRENCY — Little's law.** To sustain a rate `R` at latency `L` you need `N = ceil(R·L)`
//     decodes in flight. On a fast box (`L ≈ 10 ms`) that is 1, clamped up to the floor of 2 — LESS
//     than the shipped 4, which is a real cut. On the owner's laptop it is 7 — more than 4, which is
//     the field fix. The same expression produces both, and neither is a constant.
//   * **CEILING — the clock may never outrun production.** `sustainable = 0.8 · N_max / L`, and the
//     browse ceiling is `min(20, the user's own setting, sustainable)`. Slower-and-always-sharp beats
//     stuttering; the 0.8 is headroom for the upload hop and the tick.
//   * **DEPTH — the runway follows the rate.** 1.5 s of browsing ahead, 0.5 s behind, so the runway
//     is a TIME rather than a frame count and a 12 fps machine banks 18 forward while a 20 fps one
//     banks 30 (clamped to the shipped window).
//
// **`N_max` IS HALF THE POOL ONCE THE DISPLAYED SHOT'S SLOT IS SET ASIDE — and that is a deviation
// from the spec's literal wording, recorded here because the arithmetic decides it.** §1A says the
// clamp ceiling is `workers − displayed exemption`. On an 18-worker box that is 17, and at the
// field's own `L ≈ 0.5 s` it makes `sustainable = 0.8·17/0.5 = 27 fps` — above the 20 fps cap, so the
// ceiling term would be INERT on exactly the machine the wave exists for, and the derived `N` would
// be 10–14 speculative decodes in flight ON BATTERY, which is not a cut of speculative work by any
// reading of the round's scope philosophy. Half the pool after the exempt slot (`(workers−1)/2` = 8
// here) makes the ceiling bind at 12.8 fps with `N = 7`, which is the shape §1A's own worked example
// quotes (`N≈6, ceiling ≈12, ahead ≈18`) and the shape its own `Default` arm quotes (`N = workers/2`).
// ONE expression governs the clamp ceiling and the Default, so the two can never drift apart.
//
// **NOTHING LATCHES (L43).** Every field here is recomputed from live inputs on every tick and the
// released posture returns [`EfficiencyLimits::RELEASED`], whose every term is inert by construction
// (an infinite ceiling `min()`s to nothing, and the two window terms are never read while released).
// Unplug and the limits appear on the next tick; replug and they are gone on the next tick.

/// The EWMA smoothing on the fast tier's per-decode latency, and the constant §1A asks to be
/// documented. **0.25**, deliberately slower than [`crate::NAV_RATE_ALPHA`]'s 0.5: a browse's decode
/// times are bimodal (a 12 MP JPG next to a 48 MP HEIC) and the field log's own window swings
/// 390 → 2468 ms, so a half-weighted newest sample would let ONE pathological frame halve the browse
/// ceiling for the next second. At 0.25 the estimate is `(1−α)^8 ≈ 0.1`, i.e. ~90 % converged within
/// eight decodes — under a second of browsing at any rate this posture permits — and a single outlier
/// moves it by a quarter of its own distance.
pub(crate) const EFFICIENCY_LATENCY_ALPHA: f32 = 0.25;
/// Headroom between what the pool can produce and what the clock promises. The pool's rate is not the
/// browse's rate: every frame also pays an upload hop and a present, and the tick samples at 62.5 Hz.
/// **Owner veto item.**
pub(crate) const EFFICIENCY_SAFETY: f32 = 0.8;
/// The ceiling never falls below this however slow the box is — below ~5 fps a browse stops being a
/// browse and the honest answer is "this machine cannot do this", not a clock nobody can use. When
/// the derivation asks for less, the ceiling holds here and [`EfficiencyLimits::floored`] says so in
/// the log. **Owner veto item.**
pub(crate) const EFFICIENCY_CEILING_FLOOR_FPS: f32 = 5.0;
/// Round 2a (owner rulings, 25–26 October 2026): each limited mode's browse speed limit, and the
/// share of the benchmark's measured best it may never exceed. Without a benchmark the limit is the
/// number itself; with no measurement of any kind the ceiling is that limit, so a benchmark seed can
/// only ever lower it (L31). Performance has no limit from the mode.
pub(crate) const BALANCED_FPS_MAX: f32 = 20.0;
pub(crate) const POWER_SAVER_FPS_MAX: f32 = 12.0;
pub(crate) const BALANCED_BENCH_SHARE: f32 = 2.0 / 3.0;
pub(crate) const POWER_SAVER_BENCH_SHARE: f32 = 0.4;
/// Balanced keeps about two seconds of browsing ready at its limit (40 ahead, 10 behind at 20/s), and
/// decodes ahead over the same time at the live ceiling. Owner-approved starting points (26 October),
/// to be tuned after measuring.
pub(crate) const BALANCED_KEEP_SECONDS: (f32, f32) = (2.0, 0.5);
/// Power saver's kept window: 24 ahead, 6 behind — deliberately below the old 22 + 8 minimum
/// (owner's starting point, 26 October). Balanced never keeps less than this.
pub(crate) const POWER_SAVER_KEEP: (usize, usize) = (24, 6);
/// Zoomed browsing (and Balanced's settled fill): the sharp photos kept ready may use at most about
/// this much graphics memory (owner's starting points, 26 October). The out-of-memory ladder's
/// halving still applies; the smaller of the two wins.
pub(crate) const BALANCED_DETAIL_BYTES_MAX: u64 = 2 << 30;
pub(crate) const POWER_SAVER_DETAIL_BYTES_MAX: u64 = 1 << 30;
/// …and Power saver's zoomed window is never wider than the ordinary 3 ahead, 1 behind.
pub(crate) const POWER_SAVER_DETAIL_ZOOM_MAX: (usize, usize) = (3, 1);

// ── 2026-10-27 (round 2b, owner rulings 25–26 October): CUSTOM ──────────────────────────────────
//
// The fourth mode: the user's own numbers, in a Custom card that Settings shows while Custom is
// selected. It starts as a copy of Balanced. Every number is the MOST Falcon prepares (the card says
// so): the graphics-memory budget and its out-of-memory ladder, the windows' capacity clamps
// (`fast_window_split`, [`custom_detail_window`], `detail_wanted_cap`), Power saver on battery and
// the background release can all lower what is kept, and none of them ever writes the saved numbers
// (L44). A high number on a small card is clamped to what the cache holds, so it cannot decode
// photos straight into eviction (L29).

/// Custom's browsing speed as stored: Unlimited (no limit from the mode, as in Performance, with
/// Balanced's workers: every one but the displayed photo's slot), or a typed limit in photos a second.
/// Until the user picks one, Custom follows Balanced's own limit (20/s, or two-thirds of the
/// benchmark's best): that is what makes it start as a copy of Balanced.
pub(crate) const CUSTOM_FPS_UNLIMITED: i32 = 0;
pub(crate) const CUSTOM_FPS_AS_BALANCED: i32 = -1;
/// A typed limit's top when no benchmark speaks for this folder: the speed panel's own maximum.
pub(crate) const CUSTOM_FPS_PANEL_MAX: f32 = 120.0;
/// The ranges a typed count is brought into, (lowest, highest) (owner answer 3, 26 October).
pub(crate) const CUSTOM_PREVIEWS_AHEAD: (usize, usize) = (6, 200);
pub(crate) const CUSTOM_PREVIEWS_BEHIND: (usize, usize) = (2, 64);
pub(crate) const CUSTOM_SHARP_AHEAD: (usize, usize) = (0, 16);
pub(crate) const CUSTOM_SHARP_BEHIND: (usize, usize) = (0, 8);
pub(crate) const CUSTOM_ZOOMED_AHEAD: (usize, usize) = (1, 32);
pub(crate) const CUSTOM_ZOOMED_BEHIND: (usize, usize) = (0, 8);
/// In the background, keep: a share of the graphics card, in percent; 0 is "Only the photos in use".
pub(crate) const CUSTOM_BG_KEEP: [u8; 4] = [0, 10, 25, 50];
/// Release over, in seconds; 0 is "At once".
pub(crate) const CUSTOM_BG_RELEASE_S: [u32; 3] = [0, 10, 30];
/// About 175 KB a thumbnail in memory: a 256 × 171 RGBA tile. ([`crate::THUMB_CACHE_MAX`]'s 400 is
/// about 70 MB.)
pub(crate) const THUMB_BYTES_EST: u64 = 256 * 171 * 4;
/// Whole-folder thumbnails in Balanced stop at about 500 MB (owner answer 5 and its confirmation,
/// 26 October): about 2,900 thumbnails, the ones nearest the current photo kept. Custom starts there
/// too, on its own control ([`CUSTOM_THUMB_MB_RANGE`]).
pub(crate) const WHOLE_FOLDER_THUMB_BYTES: u64 = 500_000_000;
pub(crate) const WHOLE_FOLDER_THUMBS: usize = (WHOLE_FOLDER_THUMB_BYTES / THUMB_BYTES_EST) as usize;
/// …and nothing prepares more than about 2 GB of them (owner, 27 October: "a hidden cap which limits
/// to 2GB"; a camera's numbering stops at 9,999 photos, and 2 GB is about 11,400 thumbnails). It is
/// Performance's cap, not shown in the interface, and the top of Custom's control.
pub(crate) const WHOLE_FOLDER_THUMB_BYTES_MAX: u64 = 2_000_000_000;
pub(crate) const WHOLE_FOLDER_THUMBS_MAX: usize = (WHOLE_FOLDER_THUMB_BYTES_MAX / THUMB_BYTES_EST) as usize;
/// Custom's whole-folder cap, in MB (owner, 27 October: adjustable, starting at 500 MB; the stops
/// 250 / 500 / 1000 / 2000 in the markup plus a typed value): the range every value is brought into.
/// The top is [`WHOLE_FOLDER_THUMB_BYTES_MAX`].
pub(crate) const CUSTOM_THUMB_MB_RANGE: (u32, u32) = (100, 2000);

/// How many thumbnails `mb` megabytes hold ([`THUMB_BYTES_EST`] each), never more than the hidden
/// cap's.
#[must_use]
pub(crate) fn whole_folder_thumbs_in(mb: u32) -> usize {
    ((u64::from(mb) * 1_000_000 / THUMB_BYTES_EST) as usize).min(WHOLE_FOLDER_THUMBS_MAX)
}

/// Which thumbnails Falcon prepares (round 2b). The tiles on screen are always served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ThumbScope {
    /// Only the tiles on screen: no thumbnails for the filmstrip's extra cells or the grid's extra
    /// rows, and none for the frosted backdrop (each new preview then makes its own blur source, about
    /// 20% more decode work — `main.rs`'s `frost_thumb` note).
    VisibleOnly,
    /// The tiles on screen, the filmstrip's two cells and the grid's two rows either side, and the
    /// thumbnails over the preview window the frosted backdrop takes its blur from (Falcon before
    /// round 2b, and Power saver's).
    Nearby,
    /// All of that, then the rest of the folder, nearest the current photo first, only while nothing
    /// else is asked for, never a cloud-only file (the scan's tags, then a check just before each read),
    /// up to the mode's cap
    /// ([`EfficiencyLimits::thumbs_max`]). `folder_grid::step_whole_folder_thumbs`.
    WholeFolder,
}

impl ThumbScope {
    /// From the stored and on-screen value: 0 Visible only, 1 Visible and nearby, 2 Whole folder.
    /// Anything else reads as Visible and nearby.
    #[must_use]
    pub(crate) fn from_index(v: i32) -> ThumbScope {
        match v {
            0 => ThumbScope::VisibleOnly,
            2 => ThumbScope::WholeFolder,
            _ => ThumbScope::Nearby,
        }
    }

    #[must_use]
    pub(crate) fn index(self) -> i32 {
        match self {
            ThumbScope::VisibleOnly => 0,
            ThumbScope::Nearby => 1,
            ThumbScope::WholeFolder => 2,
        }
    }

    /// As the log names it (always English).
    #[must_use]
    pub(crate) fn log_name(self) -> &'static str {
        match self {
            ThumbScope::VisibleOnly => "visible only",
            ThumbScope::Nearby => "visible and nearby",
            ThumbScope::WholeFolder => "whole folder",
        }
    }
}

/// **CUSTOM'S NUMBERS** (round 2b), as the Settings card holds them. The tick reads them off the card
/// every pass (the background wait's discipline), so a change applies on the next tick with nothing
/// latched (L43); [`mode_limits`] turns them into the numbers every consumer reads, and
/// `background_memory::Policy::for_mode` into the background release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CustomLimits {
    /// [`CUSTOM_FPS_UNLIMITED`], [`CUSTOM_FPS_AS_BALANCED`], or a typed limit (5 up to the machine's
    /// best, which binds at the tick — [`custom_ceiling`]).
    pub(crate) fps: i32,
    /// Previews kept ready, (ahead, behind) in the browsing direction.
    pub(crate) previews: (usize, usize),
    /// Sharp photos kept ready when not zoomed in, (ahead, behind).
    pub(crate) sharp: (usize, usize),
    /// Sharp photos kept ready while zoomed in, (ahead, behind).
    pub(crate) zoomed: (usize, usize),
    pub(crate) thumbs: ThumbScope,
    /// …and how much of them the whole folder may keep, in MB ([`CUSTOM_THUMB_MB_RANGE`]).
    pub(crate) thumbs_mb: u32,
    /// In the background, keep this share of the card, in percent; 0 = only the photos in use.
    pub(crate) bg_keep: u8,
    /// …released over this many seconds; 0 = at once.
    pub(crate) bg_release_s: u32,
}

impl CustomLimits {
    /// **A COPY OF BALANCED** — a new install's Custom, and the Custom of a settings file from before
    /// round 2b: Balanced's own speed limit, its kept window at 20/s (40 + 10), the ordinary 3 + 1
    /// sharp photos, 8 + 2 while zoomed (Balanced's 2 GB at 45 MP), the whole folder's thumbnails
    /// within about 500 MB, and in the background only the photos in use, released over 10 s.
    pub(crate) const BALANCED_COPY: CustomLimits = CustomLimits {
        fps: CUSTOM_FPS_AS_BALANCED,
        previews: (40, 10),
        sharp: (crate::DETAIL_AHEAD, crate::DETAIL_BEHIND),
        zoomed: (8, 2),
        thumbs: ThumbScope::WholeFolder,
        thumbs_mb: 500,
        bg_keep: 0,
        bg_release_s: 10,
    };

    /// Into range: a typed speed to 5–120 (the benchmark's best binds later, at the tick), each count
    /// and the whole-folder cap to its range, and a background choice that is not one of the stops to
    /// Balanced's.
    #[must_use]
    pub(crate) fn clamped(self) -> CustomLimits {
        let r = |v: usize, (lo, hi): (usize, usize)| v.clamp(lo, hi);
        let copy = CustomLimits::BALANCED_COPY;
        CustomLimits {
            fps: match self.fps {
                f if f < 0 => CUSTOM_FPS_AS_BALANCED,
                CUSTOM_FPS_UNLIMITED => CUSTOM_FPS_UNLIMITED,
                f => f.clamp(EFFICIENCY_CEILING_FLOOR_FPS as i32, CUSTOM_FPS_PANEL_MAX as i32),
            },
            previews: (r(self.previews.0, CUSTOM_PREVIEWS_AHEAD), r(self.previews.1, CUSTOM_PREVIEWS_BEHIND)),
            sharp: (r(self.sharp.0, CUSTOM_SHARP_AHEAD), r(self.sharp.1, CUSTOM_SHARP_BEHIND)),
            zoomed: (r(self.zoomed.0, CUSTOM_ZOOMED_AHEAD), r(self.zoomed.1, CUSTOM_ZOOMED_BEHIND)),
            thumbs: self.thumbs,
            thumbs_mb: self.thumbs_mb.clamp(CUSTOM_THUMB_MB_RANGE.0, CUSTOM_THUMB_MB_RANGE.1),
            bg_keep: if CUSTOM_BG_KEEP.contains(&self.bg_keep) { self.bg_keep } else { copy.bg_keep },
            bg_release_s: if CUSTOM_BG_RELEASE_S.contains(&self.bg_release_s) {
                self.bg_release_s
            } else {
                copy.bg_release_s
            },
        }
    }
}

/// Custom's numbers off the Settings card's properties, in range — what the tick spends every pass
/// and what [`build_settings`] saves (the card is where the user's choice lives, L44).
#[must_use]
pub(crate) fn custom_limits_of(app: &MainWindow) -> CustomLimits {
    let n = |v: i32| v.max(0) as usize;
    CustomLimits {
        fps: app.get_custom_fps(),
        previews: (n(app.get_custom_previews_ahead()), n(app.get_custom_previews_behind())),
        sharp: (n(app.get_custom_sharp_ahead()), n(app.get_custom_sharp_behind())),
        zoomed: (n(app.get_custom_zoomed_ahead()), n(app.get_custom_zoomed_behind())),
        thumbs: ThumbScope::from_index(app.get_custom_thumbs()),
        thumbs_mb: app.get_custom_thumbs_mb().max(0) as u32,
        bg_keep: app.get_custom_bg_keep().clamp(0, 100) as u8,
        bg_release_s: app.get_custom_bg_release_s().max(0) as u32,
    }
    .clamped()
}

/// …and onto them (the settings apply at boot, and a typed value brought into range).
pub(crate) fn set_custom_limits_on(app: &MainWindow, c: CustomLimits) {
    let n = |v: usize| v as i32;
    app.set_custom_fps(c.fps);
    app.set_custom_previews_ahead(n(c.previews.0));
    app.set_custom_previews_behind(n(c.previews.1));
    app.set_custom_sharp_ahead(n(c.sharp.0));
    app.set_custom_sharp_behind(n(c.sharp.1));
    app.set_custom_zoomed_ahead(n(c.zoomed.0));
    app.set_custom_zoomed_behind(n(c.zoomed.1));
    app.set_custom_thumbs(c.thumbs.index());
    app.set_custom_thumbs_mb(c.thumbs_mb as i32);
    app.set_custom_bg_keep(i32::from(c.bg_keep));
    app.set_custom_bg_release_s(c.bg_release_s as i32);
}

/// **A NUMBER TYPED ON CUSTOM'S CARD**, into the row's range: row 0 the speed (5 up to this machine's
/// best, [`custom_ceiling`]), rows 1–6 previews / sharp photos / sharp photos while zoomed, ahead then
/// behind, row 7 the whole folder's cap in MB. `None` leaves the card as it is: not a number, or a row
/// the card does not have.
///
/// FALSIFIER (L28): drop the `clamped()` and the out-of-range rows of
/// `custom_numbers_are_clamped_and_capacity_bound` redden with 900 previews ahead.
#[must_use]
pub(crate) fn custom_typed(c: CustomLimits, row: i32, text: &str, bench_fps: Option<f32>) -> Option<CustomLimits> {
    let v: f32 = text.trim().parse().ok().filter(|v: &f32| v.is_finite())?;
    // Clamped before the cast, so a huge number cannot wrap into the "Balanced's limit" value.
    let n = v.round().clamp(0.0, 100_000.0) as usize;
    let mut c = c;
    match row {
        0 => {
            let typed = (n as i32).max(EFFICIENCY_CEILING_FLOOR_FPS as i32);
            c.fps = custom_ceiling(typed, bench_fps).0.round() as i32;
        }
        1 => c.previews.0 = n,
        2 => c.previews.1 = n,
        3 => c.sharp.0 = n,
        4 => c.sharp.1 = n,
        5 => c.zoomed.0 = n,
        6 => c.zoomed.1 = n,
        7 => c.thumbs_mb = n as u32,
        _ => return None,
    }
    Some(c.clamped())
}

/// The one line a change of Custom's numbers logs (always English, like every `mode:` line), with the
/// speed as the card shows it. On the Mac the background share is of Apple's recommended graphics
/// budget, as `background_memory`'s policy line says (`is_mac`, a parameter so both arms run here).
#[must_use]
pub(crate) fn custom_log_line(c: CustomLimits, shown_fps: i32, is_mac: bool) -> String {
    let speed = match c.fps {
        CUSTOM_FPS_UNLIMITED => "unlimited".to_string(),
        f if f < 0 => format!("Balanced's limit ({shown_fps} fps)"),
        _ => format!("{shown_fps} fps"),
    };
    let of = if is_mac { "Apple's recommended graphics budget" } else { "the card" };
    let keep = if c.bg_keep == 0 { "only the photos in use".to_string() } else { format!("{}% of {of}", c.bg_keep) };
    let release = if c.bg_release_s == 0 { "at once".to_string() } else { format!("over {} s", c.bg_release_s) };
    let thumbs = match c.thumbs {
        ThumbScope::WholeFolder => format!("whole folder up to {} MB", c.thumbs_mb),
        other => other.log_name().to_string(),
    };
    format!(
        "mode: Custom set — speed {speed}, previews {}+{}, sharp photos {}+{}, zoomed {}+{}, thumbnails {thumbs}, in the background keep {keep}, released {release}",
        c.previews.0,
        c.previews.1,
        c.sharp.0,
        c.sharp.1,
        c.zoomed.0,
        c.zoomed.1,
    )
}

/// **CUSTOM'S SPEED LIMIT** (owner answer 2, 26 October). Unlimited has none. A typed limit is the
/// user's number, never above what this machine has shown it can do — the benchmark's sustained rate
/// at the preview tier the mode browses at, when one speaks for this folder, else the speed panel's
/// 120 — and never below the 5 fps floor. Before the user picks one, Balanced's own limit.
///
/// FALSIFIER (L28): drop the benchmark term and the benchmarked row of
/// `custom_maps_its_numbers_to_the_limits` reddens with a 90 fps limit on a machine whose best is 40.
#[must_use]
pub(crate) fn custom_ceiling(fps: i32, bench_fps: Option<f32>) -> (f32, LimitBound) {
    match fps {
        CUSTOM_FPS_UNLIMITED => (f32::INFINITY, LimitBound::ModeMax),
        f if f < 0 => mode_ceiling(MODE_BALANCED, bench_fps),
        f => {
            let best = bench_fps.filter(|b| b.is_finite() && *b > 0.0).unwrap_or(CUSTOM_FPS_PANEL_MAX);
            ((f as f32).min(best).max(EFFICIENCY_CEILING_FLOOR_FPS), LimitBound::ModeMax)
        }
    }
}

/// **CUSTOM'S SHARP WINDOW, FITTED TO WHAT THE BUDGET HOLDS** (round 2b). `frames` is how many
/// full-resolution photos the byte budget holds at this folder's frame size. The window and the photo
/// on screen take at most `frames − 1` of them (the want list's own slack, [`detail_wanted_cap`]),
/// ahead first; a window that asks for photos ahead keeps at least one, as every mode's zoomed window
/// does.
///
/// FALSIFIER (L28): return `want` unfitted and the small-card row of
/// `custom_numbers_are_clamped_and_capacity_bound` reddens with 32 + 8 sharp photos asked of a budget
/// that holds 6.
#[inline]
#[must_use]
pub(crate) fn custom_detail_window(want: (usize, usize), frames: usize) -> (usize, usize) {
    let room = frames.saturating_sub(2);
    let ahead = want.0.min(room.max(want.0.min(1)));
    (ahead, want.1.min(room.saturating_sub(ahead)))
}

/// …and how far from the photo on screen a sharp photo may be before the tier gives it up as "jumped
/// away" (the detail worker before and after decoding, the HEIC lane's supersession watch, and the two
/// upload checks): the wider side of the window. Custom may keep more behind than ahead, and a radius
/// narrower than the window drops what the window asked for and asks for it again on every tick (round
/// 2b review A1). In the other modes ahead is never below behind, so this is `ahead`, as before.
#[inline]
#[must_use]
pub(crate) fn detail_jump_radius(ahead: usize, behind: usize) -> usize {
    ahead.max(behind)
}

/// …and the full-resolution cache's count limit in Custom: the wider of its two windows and the photo
/// on screen with one slack, never below the shipped [`crate::DETAIL_CACHE_MAX`]. Taken over BOTH
/// windows so zooming in and out never tears down what the other one kept (E3's rule, as the other
/// modes' `wide`-based limit keeps it).
#[inline]
#[must_use]
pub(crate) fn custom_detail_cache_cap(limits: EfficiencyLimits, frames: usize) -> usize {
    let (za, zb) = custom_detail_window(limits.detail_zoom_max, frames);
    let (sa, sb) = custom_detail_window(limits.detail_keep, frames);
    crate::DETAIL_CACHE_MAX.max(za + zb + 2).max(sa + sb + 2)
}
/// How much browsing the forward runway holds, in SECONDS. **Owner veto item.**
pub(crate) const EFFICIENCY_AHEAD_SECONDS: f32 = 1.0;
/// …and backward. Asymmetric for the reason [`COSTLY_PREFETCH_BEHIND`] is: browse runs forward, and a
/// step back is usually served from the RAM L2 with no decode at all. **Owner veto item.**
pub(crate) const EFFICIENCY_BEHIND_SECONDS: f32 = 0.25;
/// The concurrency floor. Two, never one: one speculative decode in flight cannot overlap with the
/// displayed shot's own and the browse serialises completely.
pub(crate) const EFFICIENCY_CONCURRENCY_MIN: usize = 2;
/// The runway floors — a runway of one frame is not a runway.
pub(crate) const EFFICIENCY_AHEAD_MIN: usize = 3;
pub(crate) const EFFICIENCY_BEHIND_MIN: usize = 2;
/// …and the runway CEILINGS (v0.8.196 fix tail, skeptic A O1 — RULED).
///
/// THE DEFECT THE RULING CLOSES: the round shipped `clamp(…, 3, crate::PREFETCH_AHEAD)` = 22/8, so on
/// any box whose ceiling reached 20 fps — a laptop with a working hardware lane, on battery — the
/// posture banked 22 + 8 = 30 speculative frames where v0.8.195 banked 8 + 3, and the depth cut the
/// code's own comment calls *"the cheapest real win in the lever inventory"* was very nearly gone.
/// The D1 argument the round made about CONCURRENCY ("ten speculative decodes on a battery is not a
/// cut") was not carried through to DEPTH, and these two constants are that carry-through: engaged
/// depth is now bounded at **12 + 4** and is therefore strictly less than the shipped minimum window
/// (22 + 8) on every box and at every ceiling, which is the property `the_engaged_depth_is_always_
/// less_than_mains` asserts. **Owner veto items.**
pub(crate) const EFFICIENCY_AHEAD_MAX: usize = 12;
pub(crate) const EFFICIENCY_BEHIND_MAX: usize = 4;

/// The upper clamp on the derived concurrency, and the whole of `N_max`: the displayed shot's exempt
/// admission comes off the pool FIRST (it is not speculation and never was — see
/// [`costly_prefetch_ceiling`]), and the posture then takes half of what is left. On the owner's
/// 18-worker boxes that is 8.
///
/// FALSIFIER (L28): return `workers - 1` and the ceiling row of
/// `the_efficiency_ceiling_never_lets_the_clock_outrun_production` reddens — at the field latency the
/// ceiling stops binding at all and the posture puts fourteen speculative decodes on a battery.
#[inline]
#[must_use]
pub(crate) fn efficiency_worker_share(workers: usize) -> usize {
    (workers.saturating_sub(1) / 2).max(EFFICIENCY_CONCURRENCY_MIN)
}

/// Fold one fast-tier decode into the live per-decode latency estimate. Pure, so the smoothing is a
/// table rather than a claim; the first sample SEEDS (no ramp from zero, which would under-report the
/// first second of every folder by a factor of four).
///
/// FALSIFIER (L28): seed from `0.0` instead of the sample and the first-sample row of
/// `the_latency_ewma_seeds_on_its_first_sample_and_smooths_after` reddens.
#[inline]
#[must_use]
pub(crate) fn latency_ewma_update(prev: Option<f32>, sample_ms: f32) -> f32 {
    let s = sample_ms.max(0.0);
    match prev {
        None => s,
        Some(p) => EFFICIENCY_LATENCY_ALPHA * s + (1.0 - EFFICIENCY_LATENCY_ALPHA) * p,
    }
}

/// The live estimate — **ONE EWMA PER `SrcKind`, stamped with the folder generation it belongs to.**
///
/// v0.8.196 fix tail (skeptic A, O5 + O4 — both CONFIRMED). The round shipped a single
/// process-wide EWMA fed by every fast decode of every format, which §1A's own wording
/// (*"the live per-FORMAT fast-tier decode medians"*) had already ruled out and which its sibling on
/// the very next line, [`note_fast_cost`], keeps per-format buckets to avoid. On a mixed folder the
/// blended value described no format: one 48 MP HEIC at 2000 ms among 20 ms JPEGs took the estimate
/// to 515 ms, the ceiling from 20 fps to 12.4, and ~14 further JPEG samples to walk back — a visible
/// ~40 % rate drop every time one HEIC passed through the window.
///
/// …and it was fed by STRAGGLERS. In-flight decodes are not cancelled at a folder swap, and
/// `latency_ewma_update(None, s) = s` seeds outright, so the first late 2.5 s HEIC arrival became the
/// NEW folder's `L` in full: `sustainable = 2.56` → floored → a 12 MP JPEG folder opening at a 5 fps
/// clock with 8 speculative decodes. The generation stamp closes it: a sample folded under a
/// generation this store is not on is DROPPED, which is the same discipline the other swap-crossing
/// worker writes already carry (the frame's `gen` in frame_payloads.rs, the fused-convert refusal in
/// decode_stats.rs, the failed-upload latch in fast_prefetch.rs).
///
/// A `Mutex` rather than an atomic, for the [`DECODE_STATS`] reason verbatim (this is touched once
/// per fast decode, each of which has just spent milliseconds in a codec) and for one the round's
/// atomic could not answer: a load-compute-store from up to `cap` pool workers loses samples exactly
/// when concurrency is highest, which is the state the estimator most needs to see (skeptic A, Y2).
struct FastLatency {
    /// The folder generation these slots describe. A sample from any other generation is dropped.
    gen: u64,
    /// `cost_slot(kind)` → (EWMA ms, samples folded). Samples are what picks the FALLBACK slot.
    slots: BTreeMap<u32, (f32, u64)>,
}
static FAST_LATENCY: Mutex<Option<FastLatency>> = Mutex::new(None);

/// Record one FAST-tier decode's cost against its OWN format. Called from [`note_decode`] for the
/// fast tier only, for the same reason [`note_fast_cost`] is: the thumb tier's HEIC frames come
/// through the embedded-preview door and describe a lane this posture does not govern (L31).
///
/// `gen` is the generation the decode was POPPED under (`gen_at_pop`), never the live one — that is
/// what makes the guard a statement about the sample rather than about the moment it landed.
///
/// FALSIFIER (L28): drop the `gen` comparison and the straggler row of
/// `the_latency_estimator_is_per_format_and_never_seeded_by_a_straggler` reddens with the previous
/// folder's 2.5 s HEIC setting a JPEG folder's ceiling.
pub(crate) fn note_fast_latency(kind: SrcKind, ms: u32, gen: u64) {
    let mut g = FAST_LATENCY.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(|| FastLatency { gen, slots: BTreeMap::new() });
    if st.gen != gen {
        return; // a straggler from the folder before this one — it describes the wrong photographs
    }
    let e = st.slots.entry(cost_slot(kind)).or_insert((0.0, 0));
    let prev = (e.1 > 0).then_some(e.0);
    e.0 = latency_ewma_update(prev, ms as f32);
    e.1 = e.1.saturating_add(1);
}

/// The live per-decode latency in ms for the format the app is about to ask for, or `None` while this
/// folder has produced no fast decode at all.
///
/// `kind` is the DISPLAYED shot's format — the one the browse is about to spend its next decode on.
/// Where that format has no sample yet the fallback is the slot with the MOST samples, i.e. the
/// format this folder is actually paying for; on a single-format folder the two are the same slot and
/// the fallback never fires. (That is the ruling's "folder-dominant kind", measured by decode volume
/// rather than by file count — it is free, it is what the pool is actually spending, and it cannot go
/// stale behind a scan.)
#[must_use]
pub(crate) fn fast_latency_ewma(kind: Option<SrcKind>) -> Option<f32> {
    let g = FAST_LATENCY.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.as_ref()?;
    let usable = |v: f32, n: u64| n > 0 && v.is_finite() && v > 0.0;
    if let Some(k) = kind {
        if let Some(&(v, n)) = st.slots.get(&cost_slot(k)) {
            if usable(v, n) {
                return Some(v);
            }
        }
    }
    st.slots
        .values()
        .filter(|(v, n)| usable(*v, *n))
        .max_by_key(|(_, n)| *n)
        .map(|(v, _)| *v)
}

/// Forget the estimate and ADOPT the new folder's generation. Called at the ONE folder-swap
/// chokepoint beside [`reset_fast_cost`], for the reason stated there: a folder of 12 MP JPEGs must
/// not govern the open of a folder of 48 MP HEICs, and the open is precisely the moment the posture
/// matters and there is nothing worth consulting. Taking `gen` here is what lets the fold above drop
/// the previous folder's uncancellable in-flight decodes instead of seeding from them.
pub(crate) fn reset_fast_latency(gen: u64) {
    *FAST_LATENCY.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(FastLatency { gen, slots: BTreeMap::new() });
}

/// `FALCON_EFFICIENCY_SIM_LATENCY_MS=<n>` — the DEV LEVER that inflates the latency the derivation
/// sees. **Posture math only: it never reaches a decoder, a pool or a clock.** It exists because this
/// box has no iGPU and no battery, so without it the adaptive arms cannot be exercised or
/// boot-verified at all; the reported `source` is [`LimitSource::Sim`] so a simulated run's log can
/// never be mistaken for a measured one (the B-O3 principle, one round on).
///
/// `0` and a negative are refused: a zero latency divides the ceiling to infinity.
#[inline]
#[must_use]
pub(crate) fn efficiency_sim_latency_from_env(v: Option<&str>) -> Option<f32> {
    let n: f32 = v?.trim().parse().ok()?;
    (n.is_finite() && n > 0.0 && n <= 60_000.0).then_some(n)
}

/// The lever's value for this process, read once (a lever that could change mid-run would produce a
/// log whose numbers no reader could reconstruct).
#[must_use]
pub(crate) fn efficiency_sim_latency() -> Option<f32> {
    static V: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        efficiency_sim_latency_from_env(
            std::env::var("FALCON_EFFICIENCY_SIM_LATENCY_MS").ok().as_deref(),
        )
    })
}

/// WHERE THE LATENCY THE LIMITS WERE DERIVED FROM CAME FROM. It rides in the struct and reaches the
/// log, the Settings card and the leaf's tip, because a number a user can see change had better be
/// able to say what it was computed from (L30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LimitSource {
    /// This folder's own fast decodes, smoothed. Out-ranks everything below.
    Live,
    /// The last benchmark on record (§B). A first-run fallback only — replaced by `Live` within a
    /// second of browsing, and never allowed to out-rank it (L31: a bench on mains does not predict
    /// throttled-on-battery clocks).
    Seed,
    /// Neither. The conservative constants.
    Default,
    /// `FALCON_EFFICIENCY_SIM_LATENCY_MS` — a DEV LEVER, and the log says so rather than reading like
    /// a measurement.
    Sim,
}

/// §B: the benchmark-derived first-run seed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EfficiencySeed {
    /// The per-decode latency the persisted sustained rate IMPLIES at this pool's width.
    pub(crate) latency_ms: f32,
    /// The persisted sustained browse rate at the tier the quality setting selects.
    pub(crate) sustained_fps: f32,
    /// Which tier that was, so the log can name it.
    pub(crate) quality_super: bool,
}

/// §B — **THE BENCHMARK AS A FIRST-RUN SEED, AND THE SCOPE IT IS HONEST AT.**
///
/// **THE SPEC'S PREMISE IS WRONG AT TIP AND THIS IS WHAT IS ACTUALLY THERE.** §1B says "the benchmark
/// already measures `ser_lat` (serial per-decode latency) … persisted with its schema". `ser_lat`
/// greps to ZERO in this tree. What §43 persists is `bench_sub_fps` / `bench_super_fps` — the
/// browse-SUSTAINED rate at each DCT tier ([`browse_sustained`], i.e. the mixed-contention rate
/// clamped to the isolated `min(decode, upload)` ceiling) — plus `bench_fullres_fps`, all behind the
/// B4 schema gate that [`restore_bench_ui`] applies (`benchmarked` is only ever set true past it).
/// So the seed is derived, not read: a sustained rate `S` produced by a pool `workers` wide implies a
/// per-decode latency of `workers / S`.
///
/// **WHAT THAT ASSUMES, AND WHICH WAY IT ERRS.** It assumes the benched rate was DECODE-bound across
/// the whole pool. Where the serial upload thread bound it instead, `workers/S` OVER-states the
/// latency — which lowers the ceiling and narrows the runway, i.e. errs conservative, which is the
/// only direction a first-run guess may err in. A synthetic (target-MP) run describes 45 MP frames
/// rather than this folder's, with the same sign. Both are moot within a second: the first fast
/// decode of the first folder produces a `Live` median and this value is never consulted again.
///
/// FALSIFIER (L28): drop the `benchmarked` gate and the un-benched row of
/// `the_benchmark_seed_never_out_ranks_a_live_median` reddens with a seed built from three zeroes.
#[must_use]
pub(crate) fn efficiency_seed(
    benchmarked: bool,
    bench_sub_fps: i32,
    bench_super_fps: i32,
    quality_super: bool,
    workers: usize,
) -> Option<EfficiencySeed> {
    if !benchmarked {
        return None;
    }
    let fps = if quality_super { bench_super_fps } else { bench_sub_fps };
    if fps <= 0 {
        return None;
    }
    let fps = fps as f32;
    Some(EfficiencySeed {
        latency_ms: 1000.0 * workers.max(1) as f32 / fps,
        sustained_fps: fps,
        quality_super,
    })
}

/// What set the browse ceiling, so every sentence about it can name the right cause (L30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LimitBound {
    /// The mode's own limit (20/s Balanced, 12/s Power saver), or nothing at all in Performance.
    ModeMax,
    /// The mode's share of the benchmark's measured best (two-thirds, 40%).
    Benchmark,
    /// What this folder's decodes are keeping up with, measured live.
    Measured,
    /// The benchmark seed's implied latency, before anything in this folder was decoded.
    Seed,
    /// The dev lever's simulated latency.
    Sim,
    /// The 5 fps floor: the derivation asked for less.
    Floor,
}

/// **THE WHOLE OF A MODE'S ARITHMETIC, IN ONE VALUE.** Derived once per tick from the mode in effect
/// ([`mode_limits`]) and threaded to every consumer, so no two consumers can be looking at different
/// numbers and nothing has to be recomposed at a surface. (The name is Efficiency mode's, whose
/// limits these were; since round 2a every mode produces one.)
///
/// `engaged` rides IN the struct: it is what lets `step_prefetch_fast`, the three browse-rate
/// executors and the meter take ONE argument instead of a bool plus four numbers that a later edit
/// could pair up wrongly (L26). Every sentence the app says about a mode is derivable from this value
/// alone (L30).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EfficiencyLimits {
    /// The mode in effect.
    pub(crate) mode: u8,
    /// A mode limits work ahead: Balanced or Power saver. False in Performance, whose every term is
    /// inert.
    pub(crate) engaged: bool,
    /// Power saver's extra cuts (Efficiency mode's): Faster preview, paced speculative publishes, no
    /// widened sharp window when settled, the stale-upgrade sweep held, the leaf in the title bar, and
    /// the costly budget's pause while the on-screen photo's full-resolution decode is pending.
    pub(crate) quiet: bool,
    /// Speculative fast decodes that may be in flight at once. Replaces the fixed
    /// [`costly_prefetch_cap`] while engaged.
    pub(crate) concurrency: usize,
    /// The forward decode runway, in frames. Replaces [`COSTLY_PREFETCH_AHEAD`] while engaged AND the
    /// window carries no genuinely costly format — see [`efficiency_runway_window`].
    pub(crate) ahead: usize,
    /// …and backward.
    pub(crate) behind: usize,
    /// The previews the mode keeps ready, (lead, trail) in the browsing direction — see
    /// [`mode_window`]. `usize::MAX` in Performance; Custom's own numbers in Custom.
    pub(crate) keep: (usize, usize),
    /// The browse-rate ceiling. Already `min`'d with the user's own setting and with the mode's
    /// limit, so it can only ever take rate away.
    pub(crate) ceiling_fps: f32,
    /// The mode's own limit before the live measurement: the speed panel greys the stops above it
    /// and asks before using one. Infinite in Performance.
    pub(crate) limit_fps: f32,
    /// What set `ceiling_fps`.
    pub(crate) bound: LimitBound,
    /// The graphics memory the sharp photos kept ready may use while zoomed or settled; the
    /// out-of-memory ladder's budget still applies (the smaller wins). `u64::MAX` in Performance and
    /// Custom, whose counts are the user's and are fitted to the ladder's budget alone.
    pub(crate) detail_bytes_max: u64,
    /// The zoomed sharp window's (ahead, behind) ceiling. `usize::MAX` except in Power saver (3 + 1)
    /// and Custom (its own numbers, [`custom_detail_window`]).
    pub(crate) detail_zoom_max: (usize, usize),
    /// Round 2b: the sharp photos kept ready when not zoomed in, (ahead, behind) — the shipped 3 + 1
    /// in every mode but Custom, whose own numbers they are.
    pub(crate) detail_keep: (usize, usize),
    /// Round 2b: which thumbnails are prepared — the whole folder in Performance and Balanced,
    /// visible and nearby in Power saver, Custom's choice in Custom.
    pub(crate) thumbs: ThumbScope,
    /// …and the most the thumbnail cache keeps, in thumbnails, the ones nearest what is on screen
    /// kept: [`crate::THUMB_CACHE_MAX`] (400) unless the whole folder is prepared — then about 500 MB
    /// ([`WHOLE_FOLDER_THUMBS`]) in Balanced, Custom's own cap in Custom, and the hidden 2 GB
    /// ([`WHOLE_FOLDER_THUMBS_MAX`]) in Performance.
    pub(crate) thumbs_max: usize,
    /// The latency the numbers above were derived from, or `None` before any measurement.
    pub(crate) latency_ms: Option<f32>,
    /// Where that latency came from.
    pub(crate) source: LimitSource,
    /// The derivation asked for a ceiling below [`EFFICIENCY_CEILING_FLOOR_FPS`] and was held there.
    pub(crate) floored: bool,
}

impl EfficiencyLimits {
    /// PERFORMANCE, and every term is inert BY CONSTRUCTION rather than by a caller remembering to
    /// check `engaged`: an infinite ceiling `min()`s to nothing and the window terms are `usize::MAX`,
    /// which is what [`costly_prefetch_window`]'s own `.min(full)` idiom treats as "nothing narrowed".
    /// This is the value every pre-v0.8.196 code path must see.
    pub(crate) const RELEASED: Self = Self {
        mode: MODE_PERFORMANCE,
        engaged: false,
        quiet: false,
        concurrency: usize::MAX,
        ahead: usize::MAX,
        behind: usize::MAX,
        keep: (usize::MAX, usize::MAX),
        ceiling_fps: f32::INFINITY,
        limit_fps: f32::INFINITY,
        bound: LimitBound::ModeMax,
        detail_bytes_max: u64::MAX,
        detail_zoom_max: (usize::MAX, usize::MAX),
        detail_keep: (crate::DETAIL_AHEAD, crate::DETAIL_BEHIND),
        thumbs: ThumbScope::WholeFolder,
        // The whole folder within the hidden 2 GB (owner, 27 October), not unbounded.
        thumbs_max: WHOLE_FOLDER_THUMBS_MAX,
        latency_ms: None,
        source: LimitSource::Default,
        floored: false,
    };

    /// A hand-built Power saver at a named ceiling, for rig rows that drive one arm at a time.
    /// Production never builds one of these — it goes through [`mode_limits`] — so this is
    /// `#[cfg(test)]` and cannot become a second source of truth. The runway numbers are v0.8.195's
    /// fixed ones, so a row that only cares about the ceiling reads exactly as it did.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn test_ceiling(ceiling_fps: f32) -> Self {
        Self {
            mode: MODE_POWER_SAVER,
            engaged: true,
            quiet: true,
            concurrency: 4,
            ahead: COSTLY_PREFETCH_AHEAD,
            behind: COSTLY_PREFETCH_BEHIND,
            keep: POWER_SAVER_KEEP,
            ceiling_fps,
            limit_fps: ceiling_fps,
            // A hand-built ceiling is a MEASURED one, so the sentences take their measured arm.
            bound: LimitBound::Measured,
            detail_bytes_max: POWER_SAVER_DETAIL_BYTES_MAX,
            detail_zoom_max: POWER_SAVER_DETAIL_ZOOM_MAX,
            detail_keep: (crate::DETAIL_AHEAD, crate::DETAIL_BEHIND),
            thumbs: ThumbScope::Nearby,
            thumbs_max: crate::THUMB_CACHE_MAX,
            latency_ms: Some(100.0),
            source: LimitSource::Live,
            floored: false,
        }
    }

    /// The fast cache's count limit in this mode: the kept window, the current photo, and a little
    /// room for the photos that are never evicted (both Compare halves, the hovered Review tile, the
    /// awaited frame). `None` in Performance, which keeps today's limits.
    #[must_use]
    pub(crate) fn keep_count(&self) -> Option<usize> {
        self.engaged.then(|| self.keep.0.saturating_add(self.keep.1).saturating_add(1 + 4))
    }

    /// The settled fill — sharp photos widened to the zoomed window after a pause, unzoomed — runs in
    /// Performance and Balanced. Power saver withholds it, and in Custom the "Sharp photos kept ready"
    /// numbers are already the most it prepares (round 2b).
    #[must_use]
    pub(crate) fn settled_fill(&self) -> bool {
        !self.quiet && self.mode != MODE_CUSTOM
    }
}

/// The benchmark's measured best for a mode's limit: the browse-sustained rate at the preview tier
/// the mode browses at, from a benchmark result. `None` without one.
#[inline]
#[must_use]
pub(crate) fn mode_bench_fps(benchmarked: bool, bench_sub_fps: i32, bench_super_fps: i32, tier_super: bool) -> Option<f32> {
    let fps = if tier_super { bench_super_fps } else { bench_sub_fps };
    (benchmarked && fps > 0).then_some(fps as f32)
}

/// **A MODE'S OWN LIMIT**, before anything this folder measures: its number (20/s Balanced, 12/s
/// Power saver), never above its share of the benchmark's best (two-thirds, 40%), and never below the
/// 5 fps floor. Performance has none.
///
/// FALSIFIER (L28): drop the share term and the benchmarked rows of `each_mode_maps_to_its_limits`
/// redden — Balanced would ignore the two-thirds cap and Power saver the 40% one.
#[must_use]
pub(crate) fn mode_ceiling(mode: u8, bench_fps: Option<f32>) -> (f32, LimitBound) {
    let (max, share) = match mode {
        MODE_BALANCED => (BALANCED_FPS_MAX, BALANCED_BENCH_SHARE),
        MODE_POWER_SAVER => (POWER_SAVER_FPS_MAX, POWER_SAVER_BENCH_SHARE),
        _ => return (f32::INFINITY, LimitBound::ModeMax),
    };
    match bench_fps.filter(|b| b.is_finite() && *b > 0.0) {
        Some(b) if b * share < max => ((b * share).max(EFFICIENCY_CEILING_FLOOR_FPS), LimitBound::Benchmark),
        _ => (max, LimitBound::ModeMax),
    }
}

/// §A — **THE DERIVATION, PER MODE.** Pure over eight live inputs, no state, no latch, evaluated
/// once per tick. Performance returns [`EfficiencyLimits::RELEASED`]. Balanced, Power saver and
/// (round 2b) Custom share Efficiency mode's arithmetic with their own numbers:
///
/// | | Balanced | Power saver | Custom |
/// | --- | --- | --- | --- |
/// | limit | 20/s, ≤ ⅔ of the benchmark | 12/s, ≤ 40% of the benchmark | Unlimited, or typed ([`custom_ceiling`]) |
/// | decodes at once (`N_max`) | all workers but the displayed slot | half of them | as Balanced |
/// | decode reach | 2 s ahead, 0.5 s behind, within the kept window | 1 s, 0.25 s; at most 12 + 4 | as Balanced; Unlimited: the kept window |
/// | kept window | 2 s / 0.5 s at its limit, at least 24 + 6 | 24 + 6 | its previews ahead / behind |
/// | sharp photos | 3 + 1; zoomed about 2 GB | 3 + 1; zoomed about 1 GB, 3 + 1 | its numbers, fitted to the budget |
/// | thumbnails | whole folder, about 500 MB | visible and nearby | its choice |
///
/// `custom` is read only in Custom (the Settings card's numbers, [`CustomLimits`]). Custom's
/// Unlimited is Performance's rule for speed — no limit from the mode and no live measurement
/// lowering it — inside Custom's own windows.
///
/// PRECEDENCE, and it is the whole of §B's honesty rule: the SIM lever (a dev lever is visible where
/// it acts) > the live median > the benchmark seed > nothing. **A seed can never out-rank live data,
/// and never raise a ceiling** (L31): with no measurement at all the ceiling is the mode's limit, and
/// every derived ceiling is `min`'d with it.
///
/// FALSIFIER (L28): let the seed arm run when `median_fast_ms` is `Some` and the precedence row of
/// `the_benchmark_seed_never_out_ranks_a_live_median` reddens; drop the `user_fps` term from the
/// ceiling `min` and `a_mode_limit_only_takes_speed_away` reddens; drop the `.min(limit)` and
/// `a_seed_never_raises_a_mode_ceiling` reddens; drop the `.max(FLOOR)` and the floor row reddens.
#[must_use]
pub(crate) fn mode_limits(
    mode: u8,
    custom: CustomLimits,
    median_fast_ms: Option<f32>,
    workers: usize,
    user_fps: f32,
    seed: Option<EfficiencySeed>,
    sim_latency_ms: Option<f32>,
    bench_fps: Option<f32>,
) -> EfficiencyLimits {
    let quiet = match mode {
        MODE_BALANCED | MODE_CUSTOM => false,
        MODE_POWER_SAVER => true,
        _ => return EfficiencyLimits::RELEASED,
    };
    let custom = (mode == MODE_CUSTOM).then(|| custom.clamped());
    let (limit, limit_bound) = match custom {
        Some(c) => custom_ceiling(c.fps, bench_fps),
        None => mode_ceiling(mode, bench_fps),
    };
    let n_max = if quiet {
        efficiency_worker_share(workers)
    } else {
        workers.saturating_sub(1).max(EFFICIENCY_CONCURRENCY_MIN)
    };
    let user = user_fps.max(1.0);
    let usable = |v: f32| v.is_finite() && v > 0.0;
    let (latency_ms, source) = match (
        sim_latency_ms.filter(|v| usable(*v)),
        median_fast_ms.filter(|v| usable(*v)),
        seed.filter(|s| usable(s.latency_ms)),
    ) {
        (Some(ms), _, _) => (Some(ms), LimitSource::Sim),
        (None, Some(ms), _) => (Some(ms), LimitSource::Live),
        (None, None, Some(s)) => (Some(s.latency_ms), LimitSource::Seed),
        (None, None, None) => (None, LimitSource::Default),
    };
    let (ceiling, concurrency, floored, bound) = match latency_ms {
        // Custom's Unlimited: no ceiling and all its workers (every one but the displayed photo's
        // slot, Balanced's count), whatever the folder measures.
        _ if !limit.is_finite() => (f32::INFINITY, n_max, false, limit_bound),
        Some(ms) => {
            let l = (ms / 1000.0).max(0.001);
            let sustainable = EFFICIENCY_SAFETY * n_max as f32 / l;
            let lifted = sustainable.max(EFFICIENCY_CEILING_FLOOR_FPS);
            let ceiling = user.min(limit).min(lifted);
            // Little's law, and the ONLY place a concurrency number is produced while engaged.
            let n = (ceiling * l).ceil().max(1.0) as usize;
            // The floor is only what BOUND if it survived the outer `min` — a user on a 3 fps stop is
            // held by his own setting, not by the floor, and the log must not say otherwise (Y1).
            let floored = sustainable < EFFICIENCY_CEILING_FLOOR_FPS
                && (ceiling - EFFICIENCY_CEILING_FLOOR_FPS).abs() < 1e-4;
            let bound = if lifted >= limit {
                limit_bound
            } else if floored {
                LimitBound::Floor
            } else {
                match source {
                    LimitSource::Sim => LimitBound::Sim,
                    LimitSource::Seed => LimitBound::Seed,
                    _ => LimitBound::Measured,
                }
            };
            (ceiling, n.clamp(EFFICIENCY_CONCURRENCY_MIN, n_max), floored, bound)
        }
        None => (user.min(limit), n_max, false, limit_bound),
    };
    let keep = match custom {
        Some(c) => c.previews,
        None if quiet => POWER_SAVER_KEEP,
        None => (
            ((limit * BALANCED_KEEP_SECONDS.0).ceil() as usize).max(POWER_SAVER_KEEP.0),
            ((limit * BALANCED_KEEP_SECONDS.1).ceil() as usize).max(POWER_SAVER_KEEP.1),
        ),
    };
    // Round 2b: the thumbnails each mode prepares (owner answer 5): the whole folder within about
    // 500 MB in Balanced, Custom's choice within its own cap in Custom, visible and nearby in Power
    // saver.
    let thumbs = match custom {
        Some(c) => c.thumbs,
        None if quiet => ThumbScope::Nearby,
        None => ThumbScope::WholeFolder,
    };
    let (reach, reach_max) = if quiet {
        ((EFFICIENCY_AHEAD_SECONDS, EFFICIENCY_BEHIND_SECONDS), (EFFICIENCY_AHEAD_MAX, EFFICIENCY_BEHIND_MAX))
    } else {
        (BALANCED_KEEP_SECONDS, keep)
    };
    EfficiencyLimits {
        mode,
        engaged: true,
        quiet,
        concurrency,
        // Custom's Unlimited ceiling is infinite, so its reach saturates to the kept window.
        ahead: ((ceiling * reach.0).ceil() as usize).clamp(EFFICIENCY_AHEAD_MIN, reach_max.0),
        behind: ((ceiling * reach.1).ceil() as usize).clamp(EFFICIENCY_BEHIND_MIN, reach_max.1),
        keep,
        ceiling_fps: ceiling,
        limit_fps: limit,
        bound,
        // Custom's counts are fitted to the ladder's budget alone ([`custom_detail_window`]).
        detail_bytes_max: match custom {
            Some(_) => u64::MAX,
            None if quiet => POWER_SAVER_DETAIL_BYTES_MAX,
            None => BALANCED_DETAIL_BYTES_MAX,
        },
        detail_zoom_max: match custom {
            Some(c) => c.zoomed,
            None if quiet => POWER_SAVER_DETAIL_ZOOM_MAX,
            None => (usize::MAX, usize::MAX),
        },
        detail_keep: custom.map_or((crate::DETAIL_AHEAD, crate::DETAIL_BEHIND), |c| c.sharp),
        thumbs,
        thumbs_max: match (thumbs, custom) {
            (ThumbScope::WholeFolder, Some(c)) => whole_folder_thumbs_in(c.thumbs_mb),
            (ThumbScope::WholeFolder, None) => WHOLE_FOLDER_THUMBS,
            _ => crate::THUMB_CACHE_MAX,
        },
        latency_ms,
        source,
        floored,
    }
}

/// **THE KEPT WINDOW A MODE ALLOWS.** `fast_window_split` sizes the preview window from the graphics
/// memory budget and splits it by browsing direction; a limited mode then bounds the side the browse
/// is heading toward by `keep.0` and the other side by `keep.1`. At rest the split leans forward, so
/// forward is the lead. Performance passes through untouched, and a mode never widens a side (the
/// `min`), so a small card's window stays its own.
///
/// FALSIFIER (L28): bound `pa` by `keep.0` regardless of direction and the backward row of
/// `power_saver_keeps_24_ahead_6_behind_and_the_scheduler_runs_there` reddens.
#[inline]
#[must_use]
pub(crate) fn mode_window(win: (usize, usize), split_ahead: f32, limits: EfficiencyLimits) -> (usize, usize) {
    if !limits.engaged {
        return win;
    }
    let (lead, trail) = limits.keep;
    if split_ahead >= 0.5 {
        (win.0.min(lead), win.1.min(trail))
    } else {
        (win.0.min(trail), win.1.min(lead))
    }
}

/// The sharp photos kept ready while zoomed or settled, after the mode's caps: the window sized from
/// the smaller of the ladder's budget and the mode's bytes (`capacity`, computed by the caller), and
/// Power saver's 3 + 1 ceiling.
#[inline]
#[must_use]
pub(crate) fn mode_detail_window(capacity: usize, behind: usize, limits: EfficiencyLimits) -> (usize, usize) {
    (capacity.min(limits.detail_zoom_max.0), behind.min(limits.detail_zoom_max.1))
}

/// **THE DECODE RUNWAY IN FORCE THIS TICK**, and the one place the posture's depth and genuine
/// format-costliness are reconciled.
///
/// There is exactly ONE runway per tick — [`admit_costly_prefetch`] takes a single `win` — so the two
/// cannot both be spelled at once. The rule: the posture's deeper, rate-derived runway is for a
/// window whose formats are CHEAP (the field case, a folder of JPEGs on a slow box); a window that
/// genuinely carries a costly format keeps [`costly_prefetch_window`], which is what it had before
/// this wave and before v0.8.195. So this can never widen a real HEIC folder's runway — the v0.8.111
/// finding stands untouched — and on a cheap folder it is never wider than the live capacity clamp
/// either (`.min(full)`, the same one-way rule `costly_prefetch_window` documents).
///
/// Round 2b review R2 (Codex): `limits.ahead` / `limits.behind` are the browse's lead and trail, and
/// `full` is in index sides (up, down), so the lead goes where [`mode_window`] puts it: up while the
/// split leans forward, down while it leans back. Before, a backward browse kept its lead's window
/// (Custom Unlimited: 40 down) but decoded only the trail's reach there (10).
///
/// FALSIFIER (L28): drop the `any_genuinely_costly` arm and the HEIC row of
/// `the_efficiency_runway_follows_the_rate_but_never_widens_a_costly_folder` reddens with a 20-frame
/// runway of 48 MP HEVC decodes; drop the direction and its backward row reddens, and so does
/// `custom_unlimited_prepares_its_kept_window_in_either_direction` (60–89 never asked for).
#[inline]
#[must_use]
pub(crate) fn efficiency_runway_window(
    limits: EfficiencyLimits,
    full: (usize, usize),
    split_ahead: f32,
    any_genuinely_costly: bool,
) -> (usize, usize) {
    if !limits.engaged || any_genuinely_costly {
        return costly_prefetch_window(full);
    }
    let (up, down) =
        if split_ahead >= 0.5 { (limits.ahead, limits.behind) } else { (limits.behind, limits.ahead) };
    (up.min(full.0), down.min(full.1))
}

/// §A + v0.8.196 fix tail (skeptic A, R1 — CONFIRMED, the headline) — **THE SPECULATIVE
/// CONCURRENCY IN FORCE, AND THE ONE THING IT MAY NEVER DO.**
///
/// THE DEFECT: the round gave the RUNWAY a genuine-costliness guard ([`efficiency_runway_window`])
/// and gave the CAP none, so on a folder of 48 MP HEIC that the hardware lane declines — or on ANY
/// folder's first ticks, because every folder opens COSTLY and `reset_fast_latency` has just run, so
/// the conservative `Default` arm returns `n_max` outright — the posture whose entire scope is *"cut
/// speculative work"* RAISED the speculative concurrency from `costly_prefetch_cap` = 4 to 8 on the
/// owner's box, and to 31 on a 64-worker one. `admission_cap` only ever tightens against the LANE
/// cap and only on a lane-served folder, so nothing else bounded it.
///
/// WHY THAT IS HARM AND NOT MERELY A BIGGER NUMBER — [`costly_prefetch_cap`]'s own standing caveat:
/// the Windows Store HEVC codec is INTERNALLY multi-threaded, and *"the same 48 MP class runs
/// 610–790 ms with the queue drained and 2400–3100 ms alongside four capped decodes"*. Eight
/// concurrent is materially worse than four, that latency folds straight back into
/// [`note_fast_latency`], `sustainable` falls further under the floor, and `N` stays pinned at the
/// share: a self-reinforcing state, entered on battery, on the weakest hardware.
///
/// THE RULE, and it is the runway's rule verbatim so the two cannot drift: while the posture is
/// engaged the cap is the derived one, EXCEPT that a window genuinely carrying a costly format may
/// never be spent above the shipped [`costly_prefetch_cap`]. The cheap-folder field case — the
/// owner's JPEG laptop, where the whole wave lives — is untouched by the clamp, which is the point.
///
/// FALSIFIER (L28): drop the `any_genuinely_costly` arm and the HEIC row of
/// `the_posture_never_raises_the_cap_on_a_genuinely_costly_folder` reddens with eight concurrent
/// software HEVC decodes on a battery.
#[inline]
#[must_use]
pub(crate) fn efficiency_concurrency_cap(
    limits: EfficiencyLimits,
    costly_cap: usize,
    any_genuinely_costly: bool,
) -> usize {
    if !limits.engaged {
        return costly_cap;
    }
    if any_genuinely_costly {
        limits.concurrency.min(costly_cap)
    } else {
        limits.concurrency
    }
}

/// v0.8.196 fix tail (skeptic B, R6 — CONFIRMED, the debounce half): **HOW LONG THE POSTURE HAS TO
/// HOLD BEFORE THE SAMPLING TIER FOLLOWS IT.**
///
/// `efficiency_engaged` is `Dc || saver`, polled every 2 s, with no hysteresis: Windows toggles
/// Battery saver on its own at the 20 % threshold and clears it the instant you plug in, and a dock
/// handshake or a loose barrel connector bounces AC/DC. §D's existence is the observation that this
/// predicate flaps in the field — the round quieted the LOG the flap produced and left the flap
/// moving the fast tier's sampling, which is the one consumer with a per-edge cost.
///
/// **THIS IS SMOOTHING, NOT A LATCH (L43).** Nothing is stuck and nothing needs un-setting: the value
/// is a pure function of how long the LIVE posture has held its current answer, so a genuine engage
/// reaches the tier 2 s later and a genuine release reaches it 2 s later, every time, with no state
/// that can survive the input. The other four consumers are untouched and still follow the posture on
/// the very next tick — only the sampling tier, whose edge costs a window of re-decodes, waits to be
/// sure. **Owner veto item.**
pub(crate) const EFFICIENCY_BIAS_DEBOUNCE_MS: u64 = 2_000;

/// The debounced bias, PURE: the posture's answer once it has held for
/// [`EFFICIENCY_BIAS_DEBOUNCE_MS`], otherwise whatever is already applied.
///
/// FALSIFIER (L28): return `engaged` unconditionally and the flap row of
/// `the_sampling_bias_waits_two_seconds_before_it_follows_a_flapping_posture` reddens with a tier
/// that moves on every 2 s poll.
#[inline]
#[must_use]
pub(crate) fn efficiency_bias_step(held_ms: u64, engaged: bool, applied: bool) -> bool {
    if held_ms >= EFFICIENCY_BIAS_DEBOUNCE_MS {
        engaged
    } else {
        applied
    }
}

/// §A — **THE SUBSAMPLE BIAS.** While engaged the fast tier takes the DCT stop BELOW the window
/// instead of the one above it, which roughly halves the decoded frame's pixel count (the owner's
/// laptop was decoding 2176 px supersampled frames at 447–1733 ms each). It is a bias, not a setting
/// change: the user's own `quality_super` is untouched and comes straight back on release, through
/// [`crate::browse_limits::step_adaptive_res`]'s existing tier-flip path — which clears both caches, exactly
/// as a user-driven flip does, because a tier flip really is a different decoded resolution.
///
/// FALSIFIER (L28): return `user_super` unconditionally and the engaged row of
/// `the_posture_biases_the_fast_tier_to_subsample_and_hands_it_back_on_release` reddens.
#[inline]
#[must_use]
pub(crate) fn efficiency_quality_super(user_super: bool, engaged: bool) -> bool {
    user_super && !engaged
}

/// A rate as the app prints it: no trailing `.0`, one decimal where the derivation produced one.
#[must_use]
fn fps_text(v: f32) -> String {
    let r = (v * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 0.05 {
        format!("{}", r.round() as i64)
    } else {
        format!("{r:.1}")
    }
}

// ══ v0.8.196 FIX TAIL (skeptic B, R2 + R3 + R5 — all CONFIRMED): ONE COMPOSER, ONE PREDICATE. ══
//
// THE DEFECT, in three shapes and one root. The round grew six user-facing sentences out of
// `EfficiencyLimits` and asked the BINDING question in exactly one of them:
//
//   * **R5** — `ceiling` is already `min`ed with `user_fps`, so a user on the popup's 12 fps stop
//     gets `ceiling = 12` and the leaf tip said *"loading throttled to 12 fps (measured on this
//     machine)"* about a number that came from a Seg, while the Settings line said *"Browsing is
//     capped at 12 fps"* with the posture taking credit for the user's own choice. At the 30/Max
//     stop on a fast box the same two sentences attributed the flat `EFFICIENCY_SCRUB_FPS_MAX`
//     constant to a measurement. The popup was right and alone: `engaged && user_fps > ceiling`.
//   * **R2** — the popup's own new clause said *"what this machine sustains on battery"*, and
//     `efficiency_engaged` has a manual `On` arm with NO power term and a `saver`-on-mains arm. A
//     desktop with no battery, told what it sustains on one: the L15/L17 class the wave-1 tail
//     fixed one surface over.
//   * **R3** — at the 5 fps floor the ceiling is BY CONSTRUCTION what the machine does not
//     sustain, and three of the four surfaces presented it as a measurement while the log alone
//     said `held at the 5 fps floor`. The operator got the truth and the photographer did not.
//
// So the rate sentence is composed ONCE, from the binding predicate, with a reason clause that
// derives from the SOURCE and (for a live measurement) from the same `power_phrase` vocabulary
// `efficiency_note` already uses — and every surface spends it. A surface may decorate; none of them
// may decide.

/// Is the posture actually taking browse rate away right now? THE predicate — the popup's, promoted
/// to the one every surface asks.
///
/// FALSIFIER (L28): drop the `user_fps >` term and the "his own stop" rows of
/// `every_efficiency_sentence_asks_the_binding_question_once` redden with three surfaces claiming
/// credit for a number the user chose.
#[inline]
#[must_use]
pub(crate) fn efficiency_binding(limits: EfficiencyLimits, user_fps: f32) -> bool {
    limits.engaged && user_fps > limits.ceiling_fps
}

/// WHY the ceiling is what it is, in one sentence a photographer can act on. Derived from what SET
/// THE NUMBER ([`LimitBound`]), not from where the latency came from — which is what R5 caught the
/// Efficiency round doing. Only the measured arms need one: the mode's own limit and its benchmark
/// share are named by the rate sentence itself.
#[must_use]
fn efficiency_reason_sentence(limits: EfficiencyLimits) -> String {
    // R3: at the floor the number is not a measurement of anything the machine can do.
    if limits.floored {
        return tr_format!(
            "That is the slowest step Falcon will use — this machine is currently slower than {fps} fps.",
            fps = fps_text(EFFICIENCY_CEILING_FLOOR_FPS)
        );
    }
    match limits.bound {
        LimitBound::Sim => {
            i18n::tr("The rate comes from a SIMULATED latency (a dev lever), not from this machine.").to_string()
        }
        LimitBound::Seed => {
            i18n::tr("That comes from this machine's benchmark, and follows the live rate as you browse.")
                .to_string()
        }
        _ => i18n::tr("That is the rate this machine is keeping up with in this folder.").to_string(),
    }
}

/// **THE ONE RATE SENTENCE.** Empty unless the mode is actually taking rate away — which is what
/// makes every surface's silence a fact rather than an omission.
///
/// FALSIFIER (L28): print the measured sentence for a `Benchmark` bound and the benchmark rows of
/// `every_efficiency_sentence_asks_the_binding_question_once` redden with a machine "keeping up with"
/// a number that came from its benchmark.
#[must_use]
pub(crate) fn efficiency_rate_sentence(limits: EfficiencyLimits, user_fps: f32) -> String {
    if !efficiency_binding(limits, user_fps) {
        return String::new();
    }
    let fps = fps_text(limits.ceiling_fps);
    let mode = mode_name(limits.mode);
    match (limits.bound, limits.mode) {
        (LimitBound::ModeMax, _) => tr_format!("{mode} limits browsing to {fps} fps.", mode = mode, fps = fps),
        (LimitBound::Benchmark, MODE_POWER_SAVER) => tr_format!(
            "{mode} limits browsing to {fps} fps, 40% of this machine's benchmark speed.",
            mode = mode,
            fps = fps
        ),
        (LimitBound::Benchmark, _) => tr_format!(
            "{mode} limits browsing to {fps} fps, two-thirds of this machine's benchmark speed.",
            mode = mode,
            fps = fps
        ),
        _ => tr_format!(
            "{mode} is limiting browsing to {fps} fps right now. {reason}",
            mode = mode,
            fps = fps,
            reason = efficiency_reason_sentence(limits)
        ),
    }
}

/// Whether Eco moves this person's browsing preview: Sharper preview is the choice and Ultrafast is off. Eco browses on
/// Faster preview ([`efficiency_quality_super`]); Ultrafast keeps its own browsing while Eco holds, so Eco changes
/// nothing then and the sentences that say it does are left out ([`efficiency_sampling_sentence`], [`mode_note`]).
///
/// FALSIFIER: return `quality_super` alone and `ultrafast_ui_tests::with_ultrafast_on_the_eco_line_and_the_frost_are_absent`
/// reddens at "Ultrafast on: no Eco line".
#[inline]
#[must_use]
pub(crate) fn eco_moves_preview(quality_super: bool, ultrafast: bool) -> bool {
    quality_super && !ultrafast
}

/// The sampling half, in the FAST VIEW CARD'S OWN WORDS (skeptic B, R4 — CONFIRMED): while Power
/// saver holds Faster preview, the Seg below sits on the user's own choice, and this connects the two. `user_super` is
/// whether Eco moves the person's preview ([`eco_moves_preview`]: Sharper preview chosen, Ultrafast off).
#[must_use]
pub(crate) fn efficiency_sampling_sentence(limits: EfficiencyLimits, user_super: bool) -> String {
    if !limits.quiet || !user_super {
        // A user already on Faster preview sees no change, so there is nothing to say to him.
        return String::new();
    }
    i18n::tr("Eco is using Faster preview right now — your setting is kept.").to_string()
}

/// §E — **THE CLAUSE EVERY `mode:` LOG LINE GROWS WHILE A MODE LIMITS WORK.** It states the derived
/// numbers AND what they were derived from, so a field log can be re-derived by hand rather than
/// believed (L30). Empty in Performance: there are no limits to state.
#[must_use]
pub(crate) fn efficiency_limits_clause(limits: EfficiencyLimits) -> String {
    if !limits.engaged {
        return String::new();
    }
    let src = match (limits.source, limits.latency_ms) {
        (LimitSource::Live, Some(ms)) => format!("live median {} ms", ms.round() as i64),
        (LimitSource::Seed, Some(ms)) => format!("benchmark seed, {} ms implied", ms.round() as i64),
        (LimitSource::Sim, Some(ms)) => format!("SIMULATED {} ms", ms.round() as i64),
        _ => "no measurement yet".to_string(),
    };
    let bound = match limits.bound {
        LimitBound::ModeMax => "the mode's limit",
        LimitBound::Benchmark => "the benchmark share",
        LimitBound::Measured => "measured",
        LimitBound::Seed => "seeded",
        LimitBound::Sim => "simulated",
        LimitBound::Floor => "held at the 5 fps floor",
    };
    // Round 2b: Custom also states its sharp-photo numbers; every mode states its thumbnails; and
    // Custom's Unlimited has no ceiling to print.
    let custom = if limits.mode == MODE_CUSTOM {
        format!(
            " sharp={}+{} zoomed={}+{}",
            limits.detail_keep.0, limits.detail_keep.1, limits.detail_zoom_max.0, limits.detail_zoom_max.1
        )
    } else {
        String::new()
    };
    let ceiling = if limits.limit_fps.is_finite() {
        format!("{} fps of {}", fps_text(limits.ceiling_fps), fps_text(limits.limit_fps))
    } else {
        "none".to_string()
    };
    format!(
        " · limits: {} N={} ahead={} behind={} keep={}+{}{custom} thumbs={} ceiling={ceiling} ({src}; {bound}) [{}]",
        mode_log_name(limits.mode),
        limits.concurrency,
        limits.ahead,
        limits.behind,
        limits.keep.0,
        limits.keep.1,
        limits.thumbs.log_name(),
        // v0.8.196 fix tail (skeptic B, Y6): DERIVED from the fn that decides it, not a literal that
        // is true only until someone changes the bias. `true` is a Sharper-preview install, i.e. the
        // one whose tier the mode actually moves.
        if efficiency_quality_super(true, limits.quiet) { "Supersample" } else { "Subsample" },
    )
}

/// §C — **THE LEAF'S OWN SENTENCE.** The leaf shows while Power saver is in effect, whatever the
/// reason; empty otherwise, which is also what unmounts the glyph.
#[must_use]
pub(crate) fn efficiency_leaf_tip(limits: EfficiencyLimits, user_fps: f32) -> String {
    if !limits.quiet {
        return String::new();
    }
    let rate = efficiency_rate_sentence(limits, user_fps);
    if rate.is_empty() {
        // IN EFFECT BUT NOT BINDING (skeptic B, R5): the badge still has to explain itself, and what
        // it must NOT do is claim a throttle the user's own setting is already below.
        return i18n::tr("Eco — background loading is reduced; your browsing speed is unchanged.")
            .to_string();
    }
    rate
}

/// §D — **WHAT THE TICK DOES ABOUT A PUBLISH-GATE EDGE**, after the field log showed the honest
/// v0.8.178 edge log turning into 30+ lines in 20 seconds.
///
/// THE MECHANISM, from the log itself: with the posture engaged, `Quiet` promotes to
/// [`GateArm::Efficiency`] and a live browse's motion gaps drop the ladder to `GateArm::Browse` — two
/// DIFFERENT ARMS that answer the SAME GATE ([`PublishGate::Pace`]) and therefore describe the same
/// behaviour. The v0.8.178 decision to key on the ARM is right and stays: it is what stops the log
/// going silent across a real posture change between two rows that answer alike. What it never
/// anticipated was two rows ALTERNATING at browse cadence.
///
/// So: a GATE change (or a change in the fast tier's hold, which is the other half of what the
/// sentence claims) always prints AT ONCE — no throttle may ever delay news of a behaviour change. An
/// arm change that leaves the gate and the hold alone prints at most once per
/// [`EFFICIENCY_LOG_QUIET_MS`], and the ones it swallows are COUNTED and named on the next line that
/// does print, so the log is quieter without being less true (U15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PostureLogAction {
    /// Nothing changed. The overwhelmingly common answer.
    Nothing,
    /// No state observed yet: record it and say nothing (the v0.8.178 `seeding` rule, now a row).
    Seed,
    /// A real arm change, but the gate and the hold are unchanged and the quiet window is still open:
    /// record the new arm, count it, print nothing.
    Hold,
    /// Print, carrying the number of changes the quiet window swallowed since the last line.
    Print(u32),
}

/// ~2 s. Long enough to collapse a browse's Efficiency↔LiveBrowse flap (the field log alternates
/// every ~300 ms); short enough that a genuinely new posture is named while a reader still has the
/// context. **Owner veto item.**
pub(crate) const EFFICIENCY_LOG_QUIET_MS: u64 = 2_000;

/// The decision, PURE. See [`PostureLogAction`], which is this function's doc.
/// v0.8.196 fix tail (skeptic A, O3 — CONFIRMED): **THE TRAILING FLUSH**, and it closes two holes
/// with one row.
///
/// (1) A `Hold` recorded the new arm and printed nothing. If nothing changed afterwards the next tick
/// read `prev == now` → `Nothing`, FOR EVER — so the log's last posture line permanently named an arm
/// the app had left. Both arms answer the same gate, so no behaviour claim was wrong; the CAUSAL
/// sentence was stale indefinitely, which is the failure the derive-once discipline exists to stop.
/// (2) `suppressed` was cleared only by a `Print`, so a Hold at t=0.5 s followed by ten minutes of
/// quiet and one change printed *"and 1 more arm change inside the 2 s quiet window"* about a change
/// that happened ten minutes earlier — the count was honest and the WINDOW was not.
///
/// The flush is the fix for both: an unchanged state with swallowed changes and an elapsed window
/// PRINTS, naming the state the app is actually in. After it, `suppressed` is 0, so no tally can ever
/// outlive one window.
///
/// FALSIFIER (L28): drop the `Nothing`-with-suppressed arm and the terminal row of
/// `the_posture_log_flushes_its_last_state_and_never_names_an_arm_the_app_has_left` reddens with a
/// log whose final line describes the wrong arm.
#[must_use]
pub(crate) fn posture_log_decision(
    prev: Option<(GateArm, bool)>,
    now: (GateArm, bool),
    since_print_ms: Option<u64>,
    suppressed: u32,
) -> PostureLogAction {
    let window_elapsed = since_print_ms.is_none_or(|ms| ms >= EFFICIENCY_LOG_QUIET_MS);
    match prev {
        None => PostureLogAction::Seed,
        Some(p) if p == now => {
            // THE TRAILING FLUSH: nothing changed, but the quiet window swallowed something and has
            // now elapsed, so the log has an unnamed state to name.
            if suppressed > 0 && window_elapsed {
                PostureLogAction::Print(suppressed)
            } else {
                PostureLogAction::Nothing
            }
        }
        Some(p) => {
            let behaviour_changed = p.0.gate() != now.0.gate() || p.1 != now.1;
            if behaviour_changed || window_elapsed {
                PostureLogAction::Print(suppressed)
            } else {
                PostureLogAction::Hold
            }
        }
    }
}

/// The tally the next printed posture line carries. Empty when nothing was swallowed, so the ordinary
/// line is byte-identical to v0.8.195's.
#[must_use]
pub(crate) fn posture_log_tally(suppressed: u32, since_print_ms: Option<u64>) -> String {
    if suppressed == 0 {
        return String::new();
    }
    // v0.8.196 fix tail (skeptic A, O3): the sentence states the TRUE AGE of what it summarises. With
    // the trailing flush in place that age can no longer exceed the quiet window by more than one
    // tick, but the number is measured rather than assumed — a tally that names a window it did not
    // happen in is the same class of untruth as the stale line the flush removes.
    let age = since_print_ms.unwrap_or(0) as f32 / 1000.0;
    format!(
        " (and {suppressed} more arm change{} in the previous {age:.1} s)",
        if suppressed == 1 { "" } else { "s" },
    )
}

// ── v0.8.195 (EFFICIENCY MODE, A): THE POWER WATCHER ────────────────────────────────
//
// The colour watcher in `display_colour_detect.rs` is the SHAPE this copies: a named, lowest-priority background
// thread on a 2 s cadence, publishing only DIFFERENCES over an mpsc channel that the tick drains
// with `try_iter`. The probe never touches the UI thread and the tick's whole cost is a `try_recv`
// that is empty on essentially every frame.
//
// TWO DELIBERATE SIMPLIFICATIONS AGAINST THAT PRECEDENT, stated so a later reader does not "restore"
// either of them:
//
//   * **NO KICK FLAG.** Nothing in this app is event-driven about power — there is no message, no
//     topology answer, no resolve to hang a kick off — so a kick flag here would be written by
//     nobody and read by nobody. That is exactly the L42 write-never-read class the colour watcher's
//     FIRST CUT shipped (`COLOUR_KICK`'s own doc records it), and the cheapest way not to ship it
//     again is not to write it.
//   * **NO BASELINE EPOCH.** The colour watcher needs one because Falcon WRITES colour state and
//     must not read its own writes back as Windows changes. Falcon never writes power state — there
//     is no own-write echo to re-baseline against, and an epoch here would be a mechanism guarding a
//     case that cannot arise.
//
// AND ONE DEVIATION FROM THE SPEC, flagged in the round's close: the wait is a plain
// `thread::sleep`, not a condvar `wait_timeout`. With the kick flag deliberately gone there is
// nothing that could ever notify the condvar and no predicate to wait on, so a condvar here would be
// a sleep wearing a costume — a name promising wakeability the bytes cannot deliver, which is the
// same L42 class the missing kick flag avoids. Shutdown is unaffected: both shapes notice a dropped
// receiver at the next wake, through the `tx.send` error, exactly as the colour watcher does.

/// One thing the power watcher has to tell the UI thread.
pub(crate) struct PowerWatchEvent {
    /// `None` on the FIRST snapshot of the process — the boot baseline, not a change. The boot line
    /// rides this arm, because it is the only moment at which there is a MEASURED snapshot to state
    /// a verdict about (L30: a success log names the outcome, not the fact that a watcher started).
    pub(crate) prev: Option<PowerSnapshot>,
    pub(crate) now: PowerSnapshot,
    /// What the probe cost, in microseconds — **`None` when `FALCON_POWER_SIM` answered instead of
    /// Windows.** The lever inventory marked this cost UNVERIFIED and refused to assume it; logging
    /// it once at boot is how the claim "this is off the tick and it is cheap" becomes a measurement
    /// rather than an assurance — the colour watcher's own discipline, one round later.
    ///
    /// **v0.8.195 fix tail (skeptic B, O3 — CONFIRMED).** The first cut timed `power_read`, which
    /// returns the simulated snapshot BEFORE touching Windows, and printed the result as
    /// "power probe took 7 µs" on a run where no probe ran. That is the same class this round is
    /// otherwise scrupulous about — [`power_phrase`] prints "simulated dc" precisely so a simulated
    /// log can never be read as a measurement — and it fed two of the four numbers the round banked
    /// for the inventory's UNVERIFIED item. The TYPE carries the truth now: a simulated read has no
    /// probe cost to report, so there is none to print.
    pub(crate) probe_us: Option<u128>,
}

/// The watcher's cadence. The colour watcher's 2 s verbatim: an unplug that takes up to two seconds
/// to be noticed is imperceptible, and a shorter period would be paying for nothing.
const POWER_WATCH_PERIOD_MS: u64 = 2_000;

/// The probe: `GetSystemPowerStatus`, decoded through [`power_snapshot_from_raw`].
///
/// kernel32, and it has shipped since Windows 2000 — so it is an ORDINARY STATIC IMPORT and the
/// v0.8.193 §1F Windows-10 loader trap does not apply. The acceptance gate for this round is a PE
/// import-table walk of the staged exe showing exactly one new import: `kernel32!GetSystemPowerStatus`.
///
/// A failed call answers `None` and the watcher publishes nothing, which leaves the app on
/// [`PowerSnapshot::UNKNOWN`] — the arm that never engages Auto. A probe that stopped answering must
/// not masquerade as a measurement.
#[cfg(windows)]
fn power_probe() -> Option<PowerSnapshot> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut st = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut st) }.ok()?;
    Some(power_snapshot_from_raw(st.ACLineStatus, st.SystemStatusFlag))
}

/// macOS — v1.0 MERGE [A-4], widened by the tail's [B-R2].
///
/// Without this arm the v1.0 trunk would ship a user-visible tri-state EFFICIENCY control that can
/// never engage on Auto on a Mac: `power_probe` answered `None`, the snapshot stayed
/// [`PowerSnapshot::UNKNOWN`], and [`mode_in_effect`]'s documented rule is that Unknown NEVER
/// engages. The probe it needed was already in this file — IOKit's `IOPSCopyPowerSourcesInfo` +
/// `IOPSGetProvidingPowerSourceType`, shipped and tester-proven on the branch since v0.9.60.
///
/// THE MAPPING IS [`mac_power_from_sources`], pure and table-tested on any host; read its doc for
/// the desktop case and for why `saver` is always false. What lives HERE is only the FFI and the
/// one degrade the FFI can produce: a null IOPS blob is a FAILURE, not an answer, and it degrades
/// to MAINS, which leaves the machine unthrottled rather than quietly throttling a plugged-in Mac.
/// That is deliberately NOT the empty-list case, which is a real reading of a real desktop and
/// answers `Unknown`.
#[cfg(target_os = "macos")]
fn power_probe() -> Option<PowerSnapshot> {
    Some(match mac_power_sources() {
        Some((count, providing)) => mac_power_from_sources(count, &providing),
        // The probe itself failed. Degrade to mains — see the doc above.
        None => PowerSnapshot { source: PowerSource::Ac, saver: false },
    })
}

/// The IOKit read behind [`power_probe`]'s macOS arm: how many power sources this machine reports,
/// and which one is providing right now. `None` = the snapshot blob itself was null (the only hard
/// failure this call has). Nothing here touches AppKit, so it is callable off the main thread, and
/// every OWNED CF object is released exactly once — the borrowed providing-type string is not.
///
/// Cannot be executed on the Windows host — compile-gated only (`cargo check --target
/// aarch64-apple-darwin`); the mac CI's test step is where it runs.
#[cfg(target_os = "macos")]
fn mac_power_sources() -> Option<(usize, String)> {
    use std::ffi::{c_char, c_void};
    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> *const c_void; // CFTypeRef (owned) or null
        fn IOPSCopyPowerSourcesList(snapshot: *const c_void) -> *const c_void; // CFArrayRef (owned)
        fn IOPSGetProvidingPowerSourceType(snapshot: *const c_void) -> *const c_void; // BORROWED
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayGetCount(a: *const c_void) -> isize; // CFIndex
        fn CFStringGetCString(s: *const c_void, buf: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFRelease(cf: *const c_void);
    }
    const UTF8: u32 = 0x0800_0100;
    // SAFETY: stable Apple C APIs. The blob and the list are both Copy results (we own each → one
    // CFRelease each); the providing-type string is NOT owned, so releasing it would be an
    // over-release.
    unsafe {
        let blob = IOPSCopyPowerSourcesInfo();
        if blob.is_null() {
            return None;
        }
        let list = IOPSCopyPowerSourcesList(blob);
        let count = if list.is_null() { 0 } else { CFArrayGetCount(list).max(0) as usize };
        let kind = IOPSGetProvidingPowerSourceType(blob);
        let mut buf = [0 as c_char; 64];
        let ok = !kind.is_null()
            && CFStringGetCString(kind, buf.as_mut_ptr(), buf.len() as isize, UTF8) != 0;
        let providing = if ok {
            std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        } else {
            String::new()
        };
        if !list.is_null() {
            CFRelease(list);
        }
        CFRelease(blob);
        Some((count, providing))
    }
}

/// Every other non-Windows target: there is no power API this round takes. `FALCON_POWER_SIM` still
/// drives the posture there, which is what keeps the tables above exercisable on any trunk.
#[cfg(all(not(windows), not(target_os = "macos")))]
fn power_probe() -> Option<PowerSnapshot> {
    None
}

/// What the watcher actually publishes: the SIMULATION when `FALCON_POWER_SIM` is set, else the
/// probe. The lever is consulted here rather than at the call site so that every consumer — the
/// boot line, the transitions, the five cuts — sees one answer produced in one place.
fn power_read() -> Option<PowerSnapshot> {
    if let Some(sim) = power_sim() {
        return Some(sim.snapshot());
    }
    power_probe()
}

/// The watcher thread must never compete with the tick. Split by platform so the closure below has
/// no `cfg` inside it.
#[cfg(windows)]
fn lower_power_watch_priority() {
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
        };
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

#[cfg(not(windows))]
fn lower_power_watch_priority() {}

/// Start the power watcher — a LOWEST-priority background thread that reads the machine's power
/// state every [`POWER_WATCH_PERIOD_MS`] and posts the FIRST snapshot plus every CHANGE to the UI
/// tick over an mpsc channel.
///
/// The first pass probes IMMEDIATELY and then sleeps, which is the one ordering difference from the
/// colour watcher (that one sleeps first because a kick may already be pending). The boot baseline
/// is wanted AT boot: it is what the `efficiency:` line states, and a line that arrived two seconds
/// into every session would be two seconds of log in which the posture is unstated.
pub(crate) fn start_power_watch() -> std::sync::mpsc::Receiver<PowerWatchEvent> {
    // NO PROBE AND NO LEVER: nothing to read, so nothing to watch — a dead channel whose drain is a
    // no-op, the colour watcher's own stub shape. v1.0 MERGE [A-4]: macOS is NO LONGER in this set.
    // It has a real `power_probe` arm now (IOKit), so the watcher must actually run there; leaving
    // this gate at `not(windows)` would have shipped the adapter and then never called it.
    #[cfg(all(not(windows), not(target_os = "macos")))]
    if power_sim().is_none() {
        return std::sync::mpsc::channel::<PowerWatchEvent>().1;
    }
    let (tx, rx) = std::sync::mpsc::channel::<PowerWatchEvent>();
    let spawned = std::thread::Builder::new()
        .name("falcon-power-watch".into())
        .spawn(move || {
            lower_power_watch_priority();
            // v0.8.195 fix tail (skeptic B, O3): the lever is a `OnceLock` over the environment, so
            // this is one read for the life of the thread and it decides whether there is a probe
            // cost to report at all.
            let simulated = power_sim().is_some();
            let mut last: Option<PowerSnapshot> = None;
            loop {
                let t0 = std::time::Instant::now();
                let now = power_read();
                let probe_us = (!simulated).then(|| t0.elapsed().as_micros());
                if let Some(now) = now {
                    // Change-only, exactly as the colour watcher is: an unchanged reading is not
                    // news, and this thread runs 30 times a minute for the life of the process.
                    if last != Some(now) {
                        let prev = last;
                        last = Some(now);
                        // The receiver is gone ⇒ the app is shutting down. Stop the thread.
                        if tx.send(PowerWatchEvent { prev, now, probe_us }).is_err() {
                            return;
                        }
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(POWER_WATCH_PERIOD_MS));
            }
        });
    if spawned.is_err() {
        log_event(
            "efficiency: could not start the power watcher — Auto cannot follow the power source \
             this session and behaves as Off (On and Off are unaffected)",
        );
    }
    rx
}

/// v0.9.60 (W2-4 / energy item 5): which wgpu adapter power preference this boot should ask for.
/// Named rather than boolean so the log line and the test can say WHY.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerPrefChoice {
    /// `WGPU_POWER_PREF` was set — the user's explicit override wins over everything.
    EnvOverride,
    /// On battery: ask for the low-power adapter.
    LowPower,
    /// On wall power (and everywhere that is not macOS): today's behaviour, unchanged.
    HighPerformance,
}

/// The choice, as a pure predicate. Three adapter requests plus falcon-gpu's own device all asked
/// for `HighPerformance` unconditionally. On Apple silicon there is ONE adapter, so the preference
/// selects nothing and this is free; on a dGPU Intel MacBook it PINS the discrete GPU and defeats
/// automatic graphics switching — the tester's class of machine is exactly where it bites.
/// Pure → unit-tested on any platform (and the `on_battery=false` row is the Windows pin).
pub(crate) fn power_pref_choice(env_set: bool, on_battery: bool) -> PowerPrefChoice {
    if env_set {
        PowerPrefChoice::EnvOverride
    } else if on_battery {
        PowerPrefChoice::LowPower
    } else {
        PowerPrefChoice::HighPerformance
    }
}

/// Is this Mac running on battery RIGHT NOW? `IOPSCopyPowerSourcesInfo` + the providing-source
/// type string, the two-call form Apple documents for exactly this question. Any failure (null
/// blob, unreadable string) answers **false** — "assume wall power" degrades to today's behaviour
/// rather than quietly throttling a plugged-in machine.
///
/// BOOT-LATCHED BY ITS CALLER, and the naming says so: the adapter preference is only consulted
/// while the adapter is being requested, so unplugging mid-session cannot change the GPU that is
/// already selected. Making the posture LIVE is the battery-posture round's job; this wave's
/// honesty requirement is that nothing claims otherwise (the leaf indicator's tooltip describes
/// reduced background work, not a live switch).
///
/// Cannot be executed on the Windows host — compile-gated only (`cargo check --target
/// aarch64-apple-darwin`), field-proven by tester round 5.
#[cfg(target_os = "macos")]
pub(crate) fn on_battery_power() -> bool {
    use std::ffi::{c_char, c_void};
    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> *const c_void; // CFTypeRef (owned → CFRelease) or null
        fn IOPSGetProvidingPowerSourceType(snapshot: *const c_void) -> *const c_void; // CFStringRef (BORROWED)
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringGetCString(s: *const c_void, buf: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFRelease(cf: *const c_void);
    }
    const UTF8: u32 = 0x0800_0100;
    // SAFETY: both IOPS calls are stable Apple C APIs. The blob is a Copy (we own it → CFRelease
    // exactly once); the returned type string is NOT owned (no release — releasing it would be an
    // over-release). Nothing here touches AppKit, so it is callable off the main thread.
    unsafe {
        let blob = IOPSCopyPowerSourcesInfo();
        if blob.is_null() {
            return false;
        }
        let kind = IOPSGetProvidingPowerSourceType(blob);
        let mut buf = [0 as c_char; 64];
        let ok = !kind.is_null()
            && CFStringGetCString(kind, buf.as_mut_ptr(), buf.len() as isize, UTF8) != 0;
        CFRelease(blob);
        if !ok {
            return false;
        }
        let s = std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned();
        // kIOPMBatteryPowerKey == "Battery Power" (the other two are "AC Power" / "UPS Power" —
        // a UPS is wall power that happens to have a battery behind it, so it is NOT this).
        s == "Battery Power"
    }
}

#[cfg(test)]
#[path = "power_modes_tests.rs"]
mod tests;
