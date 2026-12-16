//! Finding each display's colour profile and mode: the Windows profile APIs (modern and GDI), the Mac's display names,
//! the advanced colour (HDR) mode, the live display list and its topology flag, the colour watch thread, and the
//! colour notices.
use super::*;

#[cfg(windows)]
#[path = "display_colour_acm.rs"]
mod acm;
#[cfg(windows)]
pub(crate) use acm::*;

/// Only a matching startup flag and real DC profile establish an exemption. A stale
/// cached answer is a distinct cannot-tell case that requires a restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exemption {
    No,
    Yes,
    #[cfg(windows)]
    Uncertain,
    Restart,
}

impl Exemption {
    pub(crate) fn windows_converts(self, mode: DisplayColorMode) -> bool {
        mode.windows_manages_colour() && !matches!(self, Self::Yes | Self::Restart)
    }
}

// ───────────────────────── custom output gamut: monitor ICC auto-detect (#76) ─────────────────────────

/// v0.8.104 (Round-A C14): the filename the macOS auto-detect arm writes its captured CoreGraphics
/// ICC bytes to, inside Falcon's own config dir. It is an APP ARTIFACT, not something the
/// photographer named or would recognise — so `custom_icc_failure_state` must not quote it back at
/// him as "your monitor profile “monitor_detected.icc”". Declared here, on BOTH trunks, so the
/// Windows-side copy rule and the Mac-side writer can never drift apart. Nothing on the Windows arm
/// produces this name (auto-detect there returns the OS's real profile file), which is exactly why
/// the check is by name and costs nothing here.
#[cfg(test)] // the pre-v0.8.107 artifact name — now reached only through the PREFIX rule
pub(crate) const AUTO_DETECT_ICC_NAME: &str = "monitor_detected.icc";

/// v0.8.107: …and the artifact became PER-DISPLAY. ONE fixed filename in the config dir meant two
/// displays' captures COLLIDED — auto-detect on the laptop panel overwrote the external's captured
/// bytes, and the external's entry then pointed at the laptop's profile under a name that looked
/// right. Each capture now lands in `monitor_detected_<key-hash>.icc`, so the file a per-display
/// entry names is that display's own.
///
/// The legacy exact name is KEPT above (a pre-v0.8.107 install has one on disk, referenced by its
/// migrated entry), which is why the "is this Falcon's own artifact?" question became a PREFIX
/// match: [`is_auto_detect_icc_file`].
pub(crate) const AUTO_DETECT_ICC_PREFIX: &str = "monitor_detected";

/// The auto-detect artifact filename for one display key.
#[cfg(any(target_os = "macos", test))] // written by the macOS auto-detect arm (macos-prototype); see display_key_hash
pub(crate) fn auto_detect_icc_name(key: &str) -> String {
    format!("{AUTO_DETECT_ICC_PREFIX}_{}.icc", display_key_hash(key))
}

/// Is this file name one of Falcon's OWN auto-detect artifacts (any display, including the
/// pre-v0.8.107 single-display one)? The whole point of the question is the failure copy: an
/// artifact the app named identifies nothing to the photographer, so `custom_icc_failure_state`
/// gives it a ROLE phrase instead of quoting the filename back at him, and points the recovery at
/// Auto-detect rather than at a file dialog he could never navigate.
///
/// Matched on the STEM plus an `.icc` extension: `monitor_detected` (legacy) or
/// `monitor_detected_<hash>`. A photographer's own file would have to be named exactly that, in
/// Falcon's config dir, to be misread — and the only cost of a misread is which of two recovery
/// sentences is shown.
pub(crate) fn is_auto_detect_icc_file(file: &str) -> bool {
    let p = std::path::Path::new(file);
    let icc = p
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("icc"));
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    icc && (stem == AUTO_DETECT_ICC_PREFIX
        || stem.starts_with(&format!("{AUTO_DETECT_ICC_PREFIX}_")))
}

/// Which physical display "auto-detect this monitor" should read (v0.8.100 / design-sweep O30 = A3).
/// Falcon is a windowed app that photographers routinely drag onto a calibrated external panel, so
/// the answer is "the display the WINDOW is on" — not the OS's primary/main display, which is what
/// both platform arms used to hard-code. Resolved from winit's `current_monitor()` at the call site.
///
/// An all-`None` hint means "couldn't resolve the window's monitor" (pre-show boot, a headless/odd
/// backend). THAT — and only that — is when an arm may read the primary display: with no window
/// resolved, the primary IS the right answer and the old behaviour is reproduced exactly.
///
/// v0.8.104 (Round-A C6/C11 — the RED): when a hint IS supplied and cannot be honoured, every arm
/// must return `None` so the "Couldn't detect a monitor colour profile" toast fires. TRUE OF BOTH
/// ARMS as of v0.8.105 (W11) — the statement was written in v0.8.104 while the modern arm still
/// degraded an unmatchable origin to the primary; it now matches the hint's GDI device name against
/// each active source and refuses on no match. Substituting a
/// DIFFERENT panel's profile was the pre-v0.8.100 bug arriving through the back door: the chip lit
/// "Custom: <the other display's profile>", no toast, and every photo AND the whole UI chrome were
/// then judged through the wrong profile — silently, in the one domain the owner verifies against
/// Photoshop. "Degrade honestly, never guess wrong silently."
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(crate) struct DisplayHint {
    /// WINDOWS: the monitor's top-left corner in VIRTUAL-DESKTOP coordinates (physical px), which is
    /// the same space `DISPLAYCONFIG_SOURCE_MODE.position` uses — so it matches a source mode exactly.
    pub(crate) origin: Option<(i32, i32)>,
    /// WINDOWS (v0.8.104, C6): the monitor's GDI DEVICE NAME (`\\.\DISPLAY2`) — `MONITORINFOEXW`'s
    /// `szDevice`, read by `main.rs::monitor_device_name`. v0.8.106: it is NOT winit's
    /// `MonitorHandle::name()`, which W10 deliberately stopped calling — winit `.unwrap()`s the
    /// `GetMonitorInfoW` result, so a dock undock / cable pull at the instant "Auto-detect this
    /// monitor" is clicked aborted the process on the UI thread. `monitor_device_name` makes the same
    /// call on the same `HMONITOR` and returns `None` on failure. This is what `CreateDCW` needs to
    /// open a DC for THAT panel, so the legacy `GetICMProfileW` fallback can be aimed at the window's
    /// display instead of at whatever `GetDC(NULL)` resolves to (the primary); the MODERN arm matches
    /// the same string against each source's `DISPLAYCONFIG_SOURCE_DEVICE_NAME.viewGdiDeviceName`.
    pub(crate) device: Option<String>,
    /// macOS: the `CGDirectDisplayID` of the window's screen (winit `MonitorHandleExtMacOS::native_id`).
    pub(crate) native_id: Option<u32>,
}

impl DisplayHint {
    /// True when the caller could not resolve the window's monitor at all — the ONE state in which
    /// an arm is allowed to answer with the primary display's profile.
    pub(crate) fn is_empty(&self) -> bool {
        self.origin.is_none() && self.device.is_none() && self.native_id.is_none()
    }
}

/// Pick the display whose source-mode position matches `want`, from `positions` (the active
/// `DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE` entries, in QueryDisplayConfig order).
///
/// Order of preference: (1) the requested origin, i.e. the display the Falcon window occupies;
/// (2) the desktop origin (0,0), i.e. the OS primary — the pre-v0.8.100 behaviour;
/// (3) the first source at all, so a machine whose desktop does not start at (0,0) still answers.
/// Pure + platform-neutral so the DECISION is testable on any host; the Win32 arm only supplies the
/// positions. Returns an index into `positions`, or `None` for an empty list.
///
/// v0.8.106: `want` is `Some(..)` only in this function's own tests. PRODUCTION reaches it through
/// exactly one path — [`pick_modern_source`]'s EMPTY-hint arm, which passes `want = None` — so step
/// (1) never runs live and step (2) can no longer be a DEGRADE. The old wording here ("used when
/// there is no hint **or the hint matches nothing**") described the pre-W11 behaviour and is the
/// opposite of the rule now: a hint that matches nothing must `Refuse`, and `pick_modern_source`
/// makes that decision before this function is consulted. Keep it that way — reintroducing a
/// `want = Some(..)` production call site would silently restore the substitute-another-panel bug.
///
/// The runtime caller is the Windows-gated `detect_monitor_icc_modern` (macOS asks CoreGraphics for a
/// display id directly and never walks source modes), hence the non-Windows dead-code allow — the
/// `icc_description` / `platform.rs` scaffolding precedent. The TESTS run everywhere.
#[cfg(any(windows, test))]
pub(crate) fn pick_display_source(positions: &[(i32, i32)], want: Option<(i32, i32)>) -> Option<usize> {
    if let Some(w) = want {
        if let Some(i) = positions.iter().position(|&p| p == w) {
            return Some(i);
        }
    }
    positions.iter().position(|&p| p == (0, 0)).or(if positions.is_empty() { None } else { Some(0) })
}

/// What the MODERN arm may read, for a given hint (v0.8.105 / W11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(windows, test))]
pub(crate) enum ModernSource {
    /// Read this index into the active source list.
    At(usize),
    /// A display WAS resolved and matches no active source. Answer `None` — never another panel's.
    Refuse,
    /// `QueryDisplayConfig` reported no usable source at all.
    NoSources,
}

/// v0.8.105 (W11): WHICH active display source the modern per-display association is read from.
///
/// v0.8.104 (C6/C11) closed the legacy fallback's "substitute the primary" hole and stated the rule
/// absolutely in two doc sites — but the modern arm still walked positions and DEGRADED: an origin
/// matching no active source fell through [`pick_display_source`] to the desktop origin, i.e. the
/// primary, and its profile was returned as an unqualified success (chip lit, gamut switched, chrome
/// re-transformed, no toast). Same harm class as the RED, narrowed to a coordinate mismatch or a
/// plug/unplug race. This closes it, and removes the coordinate-space assumption with it:
///
///   1. The hint's **GDI device name** (`\\.\DISPLAY2`) is the exact key — matched against each
///      source's `DISPLAYCONFIG_SOURCE_DEVICE_NAME.viewGdiDeviceName`, no DPI, no virtual-desktop
///      geometry, no space to disagree about. No match ⇒ `Refuse`.
///   2. A hint with no device name but SOME resolution (origin only — `GetMonitorInfoW` failed)
///      must still match a source's position exactly; no match ⇒ `Refuse`.
///   3. The EMPTY hint (no window resolved at all) keeps the primary, via the unchanged positional
///      walk — the pre-v0.8.100 behaviour verbatim, and the one state where it is the right answer.
///
/// Pure + platform-neutral so the DECISION is testable on any host; the Win32 arm only supplies the
/// device names and positions.
#[cfg(any(windows, test))]
pub(crate) fn pick_modern_source(
    devices: &[Option<String>],
    positions: &[(i32, i32)],
    hint: &DisplayHint,
) -> ModernSource {
    if positions.is_empty() {
        return ModernSource::NoSources;
    }
    if let Some(d) = hint.device.as_deref().filter(|d| !d.is_empty()) {
        return match devices
            .iter()
            .position(|n| n.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(d)))
        {
            Some(i) => ModernSource::At(i),
            None => ModernSource::Refuse,
        };
    }
    if !hint.is_empty() {
        return match hint.origin.and_then(|w| positions.iter().position(|&p| p == w)) {
            Some(i) => ModernSource::At(i),
            None => ModernSource::Refuse,
        };
    }
    // No window resolved: the primary IS the answer (and `pick_display_source` is where that
    // ordering lives — desktop origin, else the first source).
    pick_display_source(positions, None).map_or(ModernSource::NoSources, ModernSource::At)
}

/// v0.8.104 (Round-A C6/C11): what the LEGACY `GetICMProfileW` fallback is allowed to do for a given
/// [`DisplayHint`]. The whole RED is this decision, so it lives here as a pure value rather than
/// inside the `unsafe` block — same shape (and same reason) as [`pick_display_source`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg(any(windows, test))]
pub(crate) enum GdiFallback {
    /// Open a DC for THIS GDI device (`\\.\DISPLAY2`) and read its association — the window's panel.
    Device(String),
    /// No window display was resolved at all, so the primary IS the right answer (and this is the
    /// pre-v0.8.100 behaviour verbatim).
    PrimaryNoHint,
    /// A display WAS resolved but cannot be aimed at. Answer `None` and let the honest "Couldn't
    /// detect a monitor colour profile" toast fire — NEVER substitute another panel's profile.
    Refuse,
}

/// Windows' own stock sRGB profile — what `GetICMProfileW` hands back for a device that has NO
/// per-display association (v0.8.105 / W14). Matched by FILE NAME, case-insensitively: the directory
/// is `%WINDIR%\System32\spool\drivers\color` on every install, but the case Windows reports varies.
#[cfg(any(windows, test))]
pub(crate) const SYSTEM_DEFAULT_SRGB_ICM: &str = "sRGB Color Space Profile.icm";

/// Is this resolved profile path the system default rather than a real per-display association?
/// Pure + platform-neutral so the decision is testable on any host.
#[cfg(any(windows, test))]
pub(crate) fn is_system_default_srgb_profile(path: &str) -> bool {
    std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|f| f.eq_ignore_ascii_case(SYSTEM_DEFAULT_SRGB_ICM))
}

/// The [`GdiFallback`] rule. Pure + platform-neutral so the decision is testable on any host; the
/// Win32 arm only supplies the handles.
#[cfg(any(windows, test))]
pub(crate) fn gdi_fallback_target(hint: &DisplayHint) -> GdiFallback {
    match hint.device.as_deref() {
        Some(d) if !d.is_empty() => GdiFallback::Device(d.to_string()),
        _ if hint.is_empty() => GdiFallback::PrimaryNoHint,
        _ => GdiFallback::Refuse,
    }
}

/// The ICC/ICM profile Windows has assigned to the display Falcon's window is on, if any — the
/// "auto-detect this monitor" path for the custom output gamut. PRIMARY source: the modern
/// per-display association (`QueryDisplayConfig` → `ColorProfileGetDisplayDefault`, honouring the
/// display's own per-user/system scope) — the store the Windows 11 Settings "Colour profile" dropdown
/// writes, read FRESH on every call. For SDR, GetICMProfileW is a fallback. For exempt windows it is the source of truth. mscms caches
/// the screen DC's association PER PROCESS, so in a long-running app it kept returning the
/// startup-time profile after the user changed it in Settings (v0.6.0 user-reported: re-clicking
/// Auto-detect never picked up the change — a fresh probe process saw the new profile while the
/// running app did not). `None` on failure / off Windows.
///
/// v0.8.100 (A3): takes a [`DisplayHint`]. The old signature read the PRIMARY display unconditionally
/// while the button said "this monitor" — on the owner's laptop + calibrated-Dell setup that returned
/// the LAPTOP's profile with every appearance of success, and every photo was then judged through the
/// wrong profile. The zero hint reproduces the old behaviour exactly.
///
/// v0.8.104 (Round-A C6/C11 — the RED): A3 threaded the hint into the MODERN arm only. `.or_else`
/// then ran a hint-BLIND `GetDC(NULL)` fallback on every `None` the modern arm produced — and two of
/// its exits are the ordinary case "this display has no profile assigned yet". So the exact rig A3
/// was written for (laptop primary with a vendor profile + a freshly-calibrated external) still got
/// the LAPTOP's profile, presented as an unqualified success, after the log had already announced
/// that the external was being read. Both halves are fixed here: the fallback is aimed at the hinted
/// device, and it refuses rather than substituting when it cannot be.
///
/// v0.8.105 (Round-A verify W11): …and so does the MODERN arm, which v0.8.104 left walking positions
/// — an origin matching no active source fell to the desktop origin and returned the PRIMARY's
/// profile as an unqualified success. It now matches [`DisplayHint::device`] against each source's
/// `DISPLAYCONFIG_SOURCE_DEVICE_NAME.viewGdiDeviceName` ([`pick_modern_source`]) and refuses on no
/// match, which also removes the DPI/virtual-desktop coordinate assumption from the decision. The
/// positional walk survives only as the EMPTY-hint ordering.
///
/// # v0.8.193 (A3) — the MEASURED root cause of "Couldn't detect" on the owner's box
///
/// The modern arm asked `ColorProfileGetDisplayDefault` for subtype `CPST_NONE`, and the answer to
/// that query DEPENDS ON THE DISPLAY'S COLOUR MODE. Both states were probed on the owner's own
/// Dell S2725QS:
///   * **Auto Colour Management ON** (the architect's 08-16 probe, and the state the owner's field
///     log was written in): `CPST_NONE` → `0x80070002` in BOTH scopes, on a display that HAS
///     associations, while `CPST_STANDARD_DISPLAY_COLOR_MODE` answered `Dell_S2725QS_Native_v2.icm`
///     and `CPST_EXTENDED_DISPLAY_COLOR_MODE` answered `Dell_S2725QS_HDR.icm`.
///   * **SDR** (this round's own probe, 08-17, same machine): `CPST_NONE` succeeds and returns
///     exactly what `CPST_STANDARD` returns — per-user `Dell_S2725QS_Native_v2.icm`, system-wide
///     `CalibratedDisplayProfile-2.icc`. `CPST_EXTENDED` still returns the HDR profile.
///
/// So the round's original write-up — "`CPST_NONE` is not a display subtype, the modern arm never
/// answered" — is CORRECTED here: it answered fine for years, and stopped the day Windows turned
/// Auto Colour Management on (a Windows/driver update, per the owner — not his own act). At that
/// moment the modern arm went silent AND the legacy `GetICMProfileW` arm started returning Windows'
/// sRGB stub, which v0.8.105's W14 rule correctly refuses — so both arms were empty and Auto-detect
/// could only say "Couldn't detect". Not a Falcon-version regression.
///
/// `CPST_STANDARD_DISPLAY_COLOR_MODE` is nonetheless the RIGHT constant, for two reasons that hold
/// in both states: it is the only one that answers under Auto Colour Management (so Falcon can name
/// the profile the user would get back by turning it off — §A5), and it is explicitly the SDR
/// association, which is what an SDR window must be transformed to. `CPST_NONE`'s agreement in SDR
/// mode is a coincidence of that state, not a contract.
///
/// v0.8.193: production calls [`detect_monitor_icc_and_mode`] (it needs the mode as well), so the
/// profile-only shape survives for the END-TO-END rows that have pinned this contract since
/// v0.8.100 — `monitor_icc_autodetect_is_a_real_profile` and
/// `monitor_icc_autodetect_resolves_this_machines_own_display`. Hence the test-only allow: a
/// deletion would take the only live-Win32 assertions in the tree with it.
#[cfg(windows)]
#[cfg(any(target_os = "macos", test))]
pub(crate) fn detect_monitor_icc(hint: DisplayHint) -> Option<std::path::PathBuf> {
    let (own, _, _, windows) = detect_monitor_icc_and_mode("", hint);
    own.or(windows)
}

/// The association and the generated profile have different lifetimes. Never
/// infer which one was chosen from the path or from its descriptive text.
#[cfg(windows)]
pub(crate) fn detect_monitor_icc_and_mode(
    key: &str, hint: DisplayHint,
) -> (Option<PathBuf>, DisplayColorMode, Exemption, Option<PathBuf>) {
    let (mut sdr, mode) = detect_monitor_sdr_and_mode(&hint);
    let (exemption, legacy) = legacy_answer(key, &hint, mode);
    if exemption == Exemption::Yes {
        let handed = match legacy { LegacyRead::Profile(path) => Some(path), _ => None };
        return (monitor_association(&hint), mode, exemption, handed);
    }
    if sdr.is_none() && !mode.windows_manages_colour() && exemption != Exemption::Restart {
        sdr = detect_monitor_icc_gdi(&hint);
    }
    (sdr, mode, exemption, None)
}

/// v0.8.106 (Round-A final check): the ACTIVE display sources exactly as the modern arm sees them —
/// `(viewGdiDeviceName, desktop position, (adapter LUID, source id))`, index-aligned, in
/// `QueryDisplayConfig` order.
///
/// Extracted from [`detect_monitor_icc_modern`]'s one long `unsafe` block for a reason W11 exposed:
/// every assertion W11 shipped is a REFUSAL, so nothing pinned that a REAL hint resolves, and the
/// premise the whole modern arm rests on — that `MONITORINFOEXW.szDevice` (what `main.rs::
/// monitor_device_name` hands the hint) is the same string as
/// `DISPLAYCONFIG_SOURCE_DEVICE_NAME.viewGdiDeviceName` — was never tested at all. If those ever
/// diverge, or `DisplayConfigGetDeviceInfo` fails on some adapter, single-monitor Auto-detect
/// degrades silently to `Refuse` and the user just gets "couldn't detect" forever. With the
/// enumeration reachable, `main.rs::monitor_icc_autodetect_resolves_this_machines_own_display` can
/// build a hint from a REAL name and assert both halves.
///
/// EMPTY vectors mean "no usable source" — a headless/RDP-less session, or either Win32 call failed.
/// Callers must read that as UNKNOWN (the modern arm returns `None` and lets the legacy arm try), and
/// a test must SKIP rather than pass.
///
/// v0.8.193 (A2): the WALK moved to [`active_display_paths`], which carries the TARGET half as well
/// (the colour-mode probe is a target question). This is a projection of that one walk, so the
/// contract above — index-aligned, in `QueryDisplayConfig` order, empty means UNKNOWN — is
/// unchanged by construction and its pinned rows keep testing the same enumeration. Production now
/// reads [`active_display_paths`] directly (it wants the target half too), so this shape survives
/// exactly to keep v0.8.106's positive W11 row testing what it was written to test — hence the
/// test-only allow rather than a deletion.
#[cfg(windows)]
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
#[cfg(any(target_os = "macos", test))]
pub(crate) fn active_display_sources() -> (
    Vec<Option<String>>,
    Vec<(i32, i32)>,
    Vec<(windows::Win32::Foundation::LUID, u32)>,
) {
    let paths = active_display_paths();
    (
        paths.iter().map(|p| p.device.clone()).collect(),
        paths.iter().map(|p| p.position).collect(),
        paths.iter().map(|p| p.source).collect(),
    )
}

/// v0.8.193 (A2): ONE active display source, with BOTH halves of its path.
///
/// Every colour call before this round asked a SOURCE question — `ColorProfileGetDisplayDefault` is
/// keyed on `(adapter LUID, source id)`. The advanced-colour mode probe
/// (`DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2`) is a TARGET question: HDR and Auto Colour
/// Management are properties of the monitor path, not of the desktop source. So the walk carries
/// both, index-aligned, and the two probes share ONE `QueryDisplayConfig` instead of racing two.
///
/// `target` is `None` when no active path names this source (not observed in practice — the two
/// arrays come back from one call — but nothing in the API guarantees it, and a mode probe with an
/// invented target id would answer about a different panel).
#[cfg(windows)]
pub(crate) struct ActiveDisplayPath {
    /// The source's own GDI device name (`\\.\DISPLAY2`) — the key `pick_modern_source` matches.
    pub(crate) device: Option<String>,
    /// The source mode's desktop position.
    pub(crate) position: (i32, i32),
    /// `(adapter LUID, source id)` — the profile-store key.
    pub(crate) source: (windows::Win32::Foundation::LUID, u32),
    /// `(adapter LUID, target id)` — the colour-mode probe's key.
    pub(crate) target: Option<(windows::Win32::Foundation::LUID, u32)>,
}

/// v0.8.193 (A2): the walk [`active_display_sources`] used to own, plus the target ids.
#[cfg(windows)]
pub(crate) fn active_display_paths() -> Vec<ActiveDisplayPath> {
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_MODE_INFO,
        DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
    };
    let empty = Vec::new;
    unsafe {
        let (mut n_paths, mut n_modes) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n_paths, &mut n_modes).0 != 0 {
            return empty();
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n_paths as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); n_modes as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut n_paths,
            paths.as_mut_ptr(),
            &mut n_modes,
            modes.as_mut_ptr(),
            None,
        )
        .0 != 0
        {
            return empty();
        }
        // v0.8.100 (A3): the SOURCE modes, in QueryDisplayConfig order, with their desktop positions.
        // v0.8.106: the choice of WHICH one is the platform-neutral [`pick_modern_source`] — GDI
        // device name first, then (device-less hint) an EXACT position match, and only the EMPTY
        // hint falls through to the primary. `pick_display_source` is no longer the chooser: its
        // degrade-to-primary ordering is exactly what W11 removed, and it is now reached only via
        // that empty-hint arm, with `want = None`. The positions still feed the device-less and
        // empty cases.
        let sources: Vec<&DISPLAYCONFIG_MODE_INFO> = modes
            .iter()
            .take(n_modes as usize)
            .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
            .collect();
        let positions: Vec<(i32, i32)> = sources
            .iter()
            .map(|m| {
                let p = m.Anonymous.sourceMode.position;
                (p.x, p.y)
            })
            .collect();
        let ids: Vec<(windows::Win32::Foundation::LUID, u32)> =
            sources.iter().map(|m| (m.adapterId, m.id)).collect();
        // v0.8.105 (W11): each source's own GDI device name (`\\.\DISPLAY2`) — the exact key the
        // window hint carries, so the choice needs no coordinate space at all. A source whose name
        // cannot be read contributes `None` and simply never matches.
        let devices: Vec<Option<String>> = sources
            .iter()
            .map(|m| {
                let mut q = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                    header: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_HEADER {
                        r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                        size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                        adapterId: m.adapterId,
                        id: m.id,
                    },
                    ..Default::default()
                };
                if DisplayConfigGetDeviceInfo(&mut q.header) != 0 {
                    return None;
                }
                let n = &q.viewGdiDeviceName;
                let end = n.iter().position(|&c| c == 0).unwrap_or(n.len());
                let s = String::from_utf16_lossy(&n[..end]);
                (!s.is_empty()).then_some(s)
            })
            .collect();
        // v0.8.193 (A2): each source's own TARGET — the FIRST active path that names it. A Win+P
        // Duplicate group is one source driving N targets, and its members share the source's
        // advanced-colour state as far as Windows' own Settings page is concerned; `live_displays`
        // already keys such a group on its first target, so the first path here is the SAME member
        // the rest of the app calls that display.
        let targets: Vec<Option<(windows::Win32::Foundation::LUID, u32)>> = sources
            .iter()
            .map(|m| {
                paths
                    .iter()
                    .take(n_paths as usize)
                    .find(|p| {
                        p.sourceInfo.adapterId.LowPart == m.adapterId.LowPart
                            && p.sourceInfo.adapterId.HighPart == m.adapterId.HighPart
                            && p.sourceInfo.id == m.id
                    })
                    .map(|p| (p.targetInfo.adapterId, p.targetInfo.id))
            })
            .collect();
        devices
            .into_iter()
            .zip(positions)
            .zip(ids)
            .zip(targets)
            .map(|(((device, position), source), target)| ActiveDisplayPath {
                device,
                position,
                source,
                target,
            })
            .collect()
    }
}

/// v0.8.107 (topology listener): set by the platform's display-topology notification —
/// `WM_DISPLAYCHANGE` on Windows (a window subclass on Falcon's own HWND),
/// `NSApplicationDidChangeScreenParameters` on macOS. For a display change the handler only sets
/// this flag. Re-resolving the active display from inside a WndProc / AppKit callback would re-enter the
/// UI (an ICC parse → the gamut chokepoint → a full developed-cache drop + re-render) while the OS
/// is mid-topology-change; the UI tick reads the flag and does the work where every other resolve
/// already happens.
static DISPLAY_TOPOLOGY_DIRTY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Called from the platform notification handler. (Dead on a non-Windows build of THIS trunk — the
/// macOS arm lands on `macos-prototype`, which owns every AppKit call in the tree.)
pub(crate) fn mark_display_topology_dirty() {
    DISPLAY_TOPOLOGY_DIRTY.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Take-and-clear, read once per tick.
pub(crate) fn display_topology_dirty_take() -> bool {
    DISPLAY_TOPOLOGY_DIRTY.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// v0.8.107: every ACTIVE display, with its STABLE identity (design spec §2) and everything needed
/// to aim a [`DisplayHint`] at it.
///
/// Walks the same `QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS)` set [`active_display_sources`] does.
/// Identity lives on the TARGET half of a path — `DISPLAYCONFIG_TARGET_DEVICE_NAME` gives
/// `monitorDevicePath` (the stable key — it encodes the EDID vendor/product) and
/// `monitorFriendlyDeviceName` (the Settings section title) — while the SOURCE half gives the GDI
/// device name (`\\.\DISPLAY2`) that `pick_modern_source` matches, so a per-section auto-detect can
/// be aimed at THAT panel. v0.8.108 emits ONE ROW PER SOURCE (see the grouping comment in the body):
/// a clone group is one configurable surface, and this walk now agrees with the auto-detect walk
/// about how many displays exist.
///
/// Deliberately a SECOND walk rather than an extension of `active_display_sources`: that function's
/// index-aligned `(device, position, (LUID, id))` triple is the modern auto-detect arm's contract,
/// pinned by v0.8.106's positive row, and identity has no business changing it.
///
/// An EMPTY vector means "no usable enumeration" (headless, or either Win32 call failed) — callers
/// must read it as UNKNOWN and fall back to the single-display behaviour, never as "zero displays".
#[cfg(windows)]
pub(crate) fn live_displays() -> Vec<LiveDisplay> {
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO,
        DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
    };
    unsafe {
        let (mut n_paths, mut n_modes) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n_paths, &mut n_modes).0 != 0 {
            return Vec::new();
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n_paths as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); n_modes as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut n_paths,
            paths.as_mut_ptr(),
            &mut n_modes,
            modes.as_mut_ptr(),
            None,
        )
        .0 != 0
        {
            return Vec::new();
        }
        let wide = |b: &[u16]| {
            let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
            String::from_utf16_lossy(&b[..end])
        };
        // v0.8.108 (audit A6 / owner ruling): ONE ROW PER **SOURCE**, not per path.
        //
        // This walk is by PATH, but `active_display_sources` — the walk that actually reads a
        // display's OS-assigned profile — is by SOURCE MODE, and the two disagree by construction
        // for a Win+P "Duplicate" group: one source drives N targets. The clone members have
        // DIFFERENT `monitorDevicePath`s, so the old identity-keyed dedup collapsed nothing and the
        // card listed N independently-configurable sections for one logical screen — of which only
        // the one `QueryDisplayConfig` happened to list first could ever be installed, while
        // per-section auto-detect on the others read the SHARED source's profile (the
        // substitute-another-panel harm class v0.8.104/v0.8.105 closed, arriving through the
        // per-display door). Grouping by `(sourceInfo.adapterId, sourceInfo.id)` first makes the two
        // walks agree: one row, keyed on the FIRST target's device path, named for the whole set.
        //
        // v0.8.109 (V16): the group carries EVERY member's device path (`paths`), because it OWNS
        // them all. Keying on the first target alone made the other member's configured entry render
        // as a faded "(not connected)" row for a monitor that is plugged in and mirroring, and left
        // its entry looking like an adoption orphan. `LiveDisplay::owns` is the membership test every
        // "is it connected?" question asks now, and `prefer_configured_group_keys` moves the group's
        // key onto an already-configured member so an established setup keeps applying in Duplicate.
        struct SrcGroup {
            adapter: (u32, i32),
            id: u32,
            device: Option<String>,
            stable: Option<String>,
            names: Vec<String>,
            /// Every member target's `monitorDevicePath`, in path order (the first is `stable`).
            paths: Vec<String>,
            origin: Option<(i32, i32)>,
            size: Option<(u32, u32)>,
        }
        let mut groups: Vec<SrcGroup> = Vec::new();
        for p in paths.iter().take(n_paths as usize) {
            let skey = (
                (p.sourceInfo.adapterId.LowPart, p.sourceInfo.adapterId.HighPart),
                p.sourceInfo.id,
            );
            let mut tq0 = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                ..Default::default()
            };
            let (t_stable, t_friendly) = if DisplayConfigGetDeviceInfo(&mut tq0.header) == 0 {
                (Some(wide(&tq0.monitorDevicePath)), Some(wide(&tq0.monitorFriendlyDeviceName)))
            } else {
                (None, None)
            };
            // A LATER target on a source we already have = a clone member: it contributes its NAME
            // to the set and nothing else (the identity, the GDI device and the geometry all belong
            // to the source, which is what Falcon can actually configure).
            if let Some(g) = groups
                .iter_mut()
                .find(|g| (g.adapter, g.id) == (skey.0, skey.1))
            {
                if let Some(n) = t_friendly {
                    g.names.push(n);
                }
                // v0.8.109 (V16): …and its device PATH, which the group owns even though the group
                // is not keyed on it.
                if let Some(p) = t_stable.filter(|p| !p.is_empty()) {
                    g.paths.push(p);
                }
                continue;
            }
            let mut sq0 = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: p.sourceInfo.adapterId,
                    id: p.sourceInfo.id,
                },
                ..Default::default()
            };
            let device = (DisplayConfigGetDeviceInfo(&mut sq0.header) == 0)
                .then(|| wide(&sq0.viewGdiDeviceName))
                .filter(|s| !s.is_empty());
            // The path's SOURCE mode carries the desktop position + resolution — the ingredients of
            // the WEAK fallback key (and, from v0.8.108, of the duplicate-key discriminator), used
            // only when the device path is unreadable. The invalid-index sentinel (0xffffffff)
            // simply misses `get`.
            let idx = p.sourceInfo.Anonymous.modeInfoIdx as usize;
            let (origin, size) = match modes
                .get(idx)
                .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
            {
                Some(m) => {
                    let sm = m.Anonymous.sourceMode;
                    (Some((sm.position.x, sm.position.y)), Some((sm.width, sm.height)))
                }
                None => (None, None),
            };
            groups.push(SrcGroup {
                adapter: skey.0,
                id: skey.1,
                device,
                paths: t_stable.clone().filter(|p| !p.is_empty()).into_iter().collect(),
                stable: t_stable,
                names: t_friendly.into_iter().collect(),
                origin,
                size,
            });
        }
        let facts: Vec<DisplayFacts> = groups
            .iter()
            .map(|g| DisplayFacts {
                stable: g.stable.clone(),
                friendly: Some(clone_group_name(&g.names)),
                size: g.size,
                origin: g.origin,
            })
            .collect();
        let mut idents: Vec<DisplayIdent> = Vec::new();
        let mut keep: Vec<usize> = Vec::new();
        for (i, f) in facts.iter().enumerate() {
            // Unidentifiable: never invent a key (see `derive_display_ident`).
            if let Some(id) = derive_display_ident(f) {
                idents.push(id);
                keep.push(i);
            }
        }
        let kept_facts: Vec<DisplayFacts> = keep.iter().map(|i| facts[*i].clone()).collect();
        // v0.8.108 (audit A3/A5): two DISTINCT displays must never leave this walk sharing a key.
        disambiguate_display_keys(&mut idents, &kept_facts);
        let mut out: Vec<LiveDisplay> = Vec::new();
        for (n, id) in idents.into_iter().enumerate() {
            // Last-ditch: a key that STILL repeats after disambiguation describes displays nothing
            // available can tell apart (no readable EDID, no geometry). One row is the honest
            // answer there — but it is now the exception, not the routine drop of a real panel.
            if out.iter().any(|d: &LiveDisplay| d.ident.key == id.key) {
                continue;
            }
            let g = &groups[keep[n]];
            out.push(LiveDisplay {
                ident: id,
                device: g.device.clone(),
                origin: g.origin,
                native_id: None,
                group_paths: g.paths.clone(),
            });
        }
        out
    }
}

/// macOS (v0.8.107): every ACTIVE display, with its STABLE identity and its `CGDirectDisplayID`
/// (which is what a [`DisplayHint`] is aimed with on this platform).
///
/// THE KEY. The design named `CGDisplayCreateUUIDFromDisplayID`; that symbol's declared home moved
/// to **ColorSync.framework** in 10.15, and this round is authored on a Windows host where a Mac
/// LINK cannot be verified (only `cargo check --target aarch64-apple-darwin`), so adding a framework
/// for one symbol would put the whole tester build on an untestable bet. The key here is instead the
/// **(vendor, model, serial) triple** CoreGraphics has exported since 10.0 — which is precisely what
/// Apple DERIVES the display UUID from, is equally stable across reconnects, cable swaps and
/// arrangement changes, and adds no framework. A display that reports all three as zero has no
/// stable identity at all and falls through to the WEAK geometry key, flagged as such.
///
/// v0.8.108 (audit A3/A5 — the Mac RED): that triple is stable but NOT unique. `CGDisplaySerialNumber`
/// returns 0 whenever the EDID carries no serial (common), and it is a per-MODEL constant on many
/// production runs — so two units of the same monitor mint a byte-identical, non-`weak` key, and the
/// old dedup then `continue`d past the second one under a "a mirrored set lists the same panel twice"
/// comment that could never be true here (`CGGetActiveDisplayList` returns unique display ids). A
/// real, plugged-in display was silently dropped, which is what turns a key collision into a card
/// listing the screen you are looking at as "(not connected)". Now: a duplicate group is
/// disambiguated by [`disambiguate_display_keys`] (its `CGDisplayBounds` origin appended under the
/// `twin:` SESSION-ONLY prefix, flagged weak), and the dedup is on the NATIVE ID — the one thing that
/// really is unique — so no panel with its own `CGDirectDisplayID` is ever skipped.
///
/// v0.8.109 (V17): the walk keeps a LAST-DITCH key-uniqueness pass on top of that, because two units
/// of the same model in a SOFTWARE mirror set share the triple AND the bounds, so nothing available
/// separates them (v0.8.108's justification — "a genuine hardware mirror is two panels with two
/// EDIDs" — is wrong for precisely the population A3/A5 exists for). One key, one row.
///
/// v0.8.109 (V1 / the TWINS ruling): `CGDisplaySerialNumber` is also the PER-UNIT half of the
/// identity here — [`display_unit_id`] reads it straight out of this key's third field, and treats
/// an all-zero serial as no serial at all. That is what decides whether this display may take over
/// a disconnected display's saved colour setting; a model-only identity never does.
///
/// THE NAME comes from `NSScreen.localizedName` (the string macOS itself shows in System
/// Settings → Displays), matched to the display id through `deviceDescription[NSScreenNumber]`. Every
/// objc step is nil-checked in the house style; if any of it comes back empty the section title
/// falls back to the built-in marker or the generated "Display W×H", never an empty header.
///
/// An EMPTY vector means "no usable enumeration" — callers read that as UNKNOWN and degrade to the
/// single-display behaviour, never as "zero displays".
#[cfg(target_os = "macos")]
pub(crate) fn live_displays() -> Vec<LiveDisplay> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> CGRect;
        fn CGDisplayVendorNumber(display: u32) -> u32;
        fn CGDisplayModelNumber(display: u32) -> u32;
        fn CGDisplaySerialNumber(display: u32) -> u32;
        fn CGDisplayIsBuiltin(display: u32) -> i32;
        fn CGDisplayPixelsWide(display: u32) -> usize;
        fn CGDisplayPixelsHigh(display: u32) -> usize;
    }
    // 16 is well past any real desk; a rig with more simply enumerates the first 16.
    let mut ids = [0u32; 16];
    let mut n: u32 = 0;
    // SAFETY: stable Apple C APIs over a stack buffer whose capacity is passed by value.
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) } != 0 {
        log_event("display: CGGetActiveDisplayList failed — no per-display enumeration this pass");
        return Vec::new();
    }
    let names = mac_display_names();
    // Pass 1: derive every candidate's facts + identity. Pass 2 disambiguates any COLLIDING keys and
    // emits the rows — a display is only ever skipped when it is unidentifiable, or when its own
    // CGDirectDisplayID has already been emitted.
    let mut facts_all: Vec<DisplayFacts> = Vec::new();
    let mut cands: Vec<(u32, Option<(i32, i32)>)> = Vec::new();
    for &id in ids.iter().take(n as usize) {
        // SAFETY: each call takes a display id CGGetActiveDisplayList just returned.
        let (vendor, model, serial, builtin, w, h, bounds) = unsafe {
            (
                CGDisplayVendorNumber(id),
                CGDisplayModelNumber(id),
                CGDisplaySerialNumber(id),
                CGDisplayIsBuiltin(id) != 0,
                CGDisplayPixelsWide(id) as u32,
                CGDisplayPixelsHigh(id) as u32,
                CGDisplayBounds(id),
            )
        };
        let stable = (vendor != 0 || model != 0 || serial != 0).then(|| {
            format!("cg:{vendor:08x}-{model:08x}-{serial:08x}{}", if builtin { "-b" } else { "" })
        });
        let origin = Some((bounds.origin.x as i32, bounds.origin.y as i32));
        let facts = DisplayFacts {
            stable,
            friendly: names
                .get(&id)
                .cloned()
                .or_else(|| builtin.then(|| "Built-in Display".to_string())),
            size: (w > 0 && h > 0).then_some((w, h)),
            origin,
        };
        if derive_display_ident(&facts).is_none() {
            continue; // unidentifiable: never invent a key (see `derive_display_ident`)
        }
        facts_all.push(facts);
        cands.push((id, origin));
    }
    let mut idents: Vec<DisplayIdent> =
        facts_all.iter().filter_map(derive_display_ident).collect();
    disambiguate_display_keys(&mut idents, &facts_all);
    let mut out: Vec<LiveDisplay> = Vec::new();
    for (i, ident) in idents.into_iter().enumerate() {
        let (id, origin) = cands[i];
        // Dedup on the NATIVE ID: two displays with distinct CGDirectDisplayIDs are two displays,
        // whatever their EDID triples say — that is what stopped a real, plugged-in panel being
        // dropped from the enumeration (A3/A5).
        if out.iter().any(|d: &LiveDisplay| d.native_id == Some(id)) {
            continue;
        }
        // v0.8.109 (V17): …AND a last-ditch KEY uniqueness pass, the shape the Windows walk kept.
        // v0.8.108 removed it on the justification that "a genuine hardware mirror is two panels with
        // two EDIDs" — which is exactly wrong for the population A3/A5 is about. Two units of the
        // same model in a macOS SOFTWARE mirror set share the `cg:` triple AND, because mirrored
        // displays share one bounds rectangle, the `@x,y` discriminator too — so
        // `disambiguate_display_keys` cannot separate them and both would enter `live` under ONE key.
        // The card would then render two identical sections whose every control (the open set, the
        // toggle, Remove, per-section Auto-detect) is keyed by that string, so each one silently
        // drove the other, and the section counter read one surface as two. A key nothing available
        // can tell apart describes ONE configurable surface; one row is the honest answer.
        if out.iter().any(|d: &LiveDisplay| d.ident.key == ident.key) {
            continue;
        }
        out.push(LiveDisplay {
            ident,
            device: None,
            origin,
            native_id: Some(id),
            // v0.8.109 (V16): the Duplicate-group ownership set is a WINDOWS source-grouping concept
            // (`live_displays`' SrcGroup walk). The mac arm has no clone grouping, so a row owns
            // exactly its own key — which is what `LiveDisplay::owns` needs to keep answering
            // correctly on this trunk.
            group_paths: Vec::new(),
        });
    }
    out
}

/// macOS: `CGDirectDisplayID` → `NSScreen.localizedName`, the string macOS itself shows in System
/// Settings → Displays. Raw `msg_send` in the `mac_menu` house style (no new crate, no new feature),
/// nil-checked at every step; an empty map just means the sections fall back to their generated
/// titles. Called from the UI thread (the tick), where `NSScreen` is safe to touch.
#[cfg(target_os = "macos")]
fn mac_display_names() -> std::collections::HashMap<u32, String> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    let mut out = std::collections::HashMap::new();
    // SAFETY: every result is nil-checked before it is messaged; the returned UTF8String pointer is
    // valid for the autoreleased NSString's lifetime, which outlives the copy into `String`.
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if screens.is_null() {
            return out;
        }
        let count: usize = msg_send![screens, count];
        for i in 0..count {
            let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
            if screen.is_null() {
                continue;
            }
            let desc: *mut AnyObject = msg_send![screen, deviceDescription];
            if desc.is_null() {
                continue;
            }
            let key = NSString::from_str("NSScreenNumber");
            let num: *mut AnyObject = msg_send![desc, objectForKey: &*key];
            if num.is_null() {
                continue;
            }
            let id: u32 = msg_send![num, unsignedIntValue];
            let name: *mut AnyObject = msg_send![screen, localizedName];
            if name.is_null() {
                continue;
            }
            let utf8: *const std::ffi::c_char = msg_send![name, UTF8String];
            if utf8.is_null() {
                continue;
            }
            if let Ok(s) = std::ffi::CStr::from_ptr(utf8).to_str() {
                if !s.trim().is_empty() {
                    out.insert(id, s.trim().to_string());
                }
            }
        }
    }
    out
}

/// macOS (v0.8.107) topology listener: the CoreGraphics reconfiguration callback — a display
/// plugged, unplugged, re-arranged or re-moded.
///
/// The design named `NSApplicationDidChangeScreenParameters`; this is the SAME event one level down
/// (AppKit posts that notification off exactly this mechanism), as a plain C callback: no objc, no
/// NSNotificationCenter observer to own and unregister, no main-thread requirement. Like the Windows
/// `WM_DISPLAYCHANGE` subclass, the callback does exactly ONE thing — set the flag — because
/// re-resolving from inside it would re-enter the UI while the window server is mid-reconfiguration.
#[cfg(target_os = "macos")]
unsafe extern "C" fn mac_display_reconfig_cb(_display: u32, _flags: u32, _user: *mut std::ffi::c_void) {
    mark_display_topology_dirty();
}

/// Register [`mac_display_reconfig_cb`]. Returns false if CoreGraphics refuses, in which case display
/// changes are still picked up by the debounced window-move re-resolve.
#[cfg(target_os = "macos")]
pub(crate) fn register_mac_display_listener() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGDisplayRegisterReconfigurationCallback(
            callback: unsafe extern "C" fn(u32, u32, *mut std::ffi::c_void),
            user_info: *mut std::ffi::c_void,
        ) -> i32;
    }
    // SAFETY: a stable Apple C API taking a plain function pointer + an opaque user pointer we do
    // not use. The callback outlives the process (never unregistered — there is nothing to free).
    unsafe {
        CGDisplayRegisterReconfigurationCallback(mac_display_reconfig_cb, std::ptr::null_mut()) == 0
    }
}

/// Neither Windows nor macOS: no enumeration on this platform. An EMPTY list means "no enumeration",
/// and every caller degrades to the single-display behaviour the legacy scalars already give.
#[cfg(all(not(windows), not(target_os = "macos")))]
pub(crate) fn live_displays() -> Vec<LiveDisplay> {
    Vec::new()
}

// ── v0.8.193 (§1F): the per-display colour API, bound at RUNTIME ─────────────────────────────────
//
// MEASURED (architect, 08-16, by parsing the staged v0.8.192 exe's import table): mscms.dll's
// `ColorProfileGetDisplayDefault` and `ColorProfileGetDisplayUserScope` were ORDINARY STATIC
// imports, and the exe has no delay-load table. Both exports are documented "minimum Windows 10
// build 20348" — newer than EVERY consumer Windows 10 (22H2 = 19045). A static import the loader
// cannot resolve kills the process before `main()` runs: on a Windows 10 box Falcon would refuse to
// start at all, with "the procedure entry point ColorProfileGetDisplayDefault could not be located
// in mscms.dll" and nothing Falcon could say about it. Binding by name turns a launch failure into
// ONE honestly-degraded arm (the legacy `GetICMProfileW` fallback, which is Win2000-era).
//
// `GetColorDirectoryW` stays a static import — Windows 2000+ — as do every other mscms/user32 call
// here. Only these two are new enough to matter.

/// The exact signature `windows-0.62.2` declares for `ColorProfileGetDisplayDefault`, copied from
/// its generated `windows_core::link!` line —
/// `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/windows-0.62.2/src/Windows/Win32/UI/ColorSystem/mod.rs:176`.
/// (The ergonomic wrapper above it returns `Result<PWSTR>`; the raw export takes the out-pointer.)
#[cfg(windows)]
type ColorProfileGetDisplayDefaultFn = unsafe extern "system" fn(
    scope: windows::Win32::UI::ColorSystem::WCS_PROFILE_MANAGEMENT_SCOPE,
    targetadapterid: windows::Win32::Foundation::LUID,
    sourceid: u32,
    profiletype: windows::Win32::UI::ColorSystem::COLORPROFILETYPE,
    profilesubtype: windows::Win32::UI::ColorSystem::COLORPROFILESUBTYPE,
    profilename: *mut windows::core::PWSTR,
) -> windows::core::HRESULT;

/// The exact signature `windows-0.62.2` declares for `ColorProfileGetDisplayUserScope` —
/// same file, line 189.
#[cfg(windows)]
type ColorProfileGetDisplayUserScopeFn = unsafe extern "system" fn(
    targetadapterid: windows::Win32::Foundation::LUID,
    sourceid: u32,
    scope: *mut windows::Win32::UI::ColorSystem::WCS_PROFILE_MANAGEMENT_SCOPE,
) -> windows::core::HRESULT;

/// v0.8.193 (F1): the two entry points, plus the module handle they live in.
#[cfg(windows)]
pub(crate) struct ModernIccApi {
    get_display_default: ColorProfileGetDisplayDefaultFn,
    get_display_user_scope: ColorProfileGetDisplayUserScopeFn,
    /// Kept for the process's whole life (the `OnceLock` never drops): a function pointer into an
    /// unloaded module is a crash, and there is no moment at which unloading mscms would help.
    _lib: libloading::os::windows::Library,
}

#[cfg(windows)]
static MODERN_ICC_API: std::sync::OnceLock<Option<ModernIccApi>> = std::sync::OnceLock::new();

/// v0.8.193 (F1/F2): resolve ONCE, lazily. `None` = this Windows is older than build 20348 (every
/// consumer Windows 10), and the one log line below is emitted exactly once per process — inside
/// the `OnceLock` initialiser, so it cannot repeat however many times Auto-detect or the poller ask.
#[cfg(windows)]
fn modern_icc_api() -> Option<&'static ModernIccApi> {
    MODERN_ICC_API
        .get_or_init(|| {
            let api = bind_modern_icc(
                "mscms.dll",
                b"ColorProfileGetDisplayDefault\0",
                b"ColorProfileGetDisplayUserScope\0",
            );
            if api.is_none() {
                log_event(
                    "monitor ICC: this Windows has no per-display colour API (mscms \
                     ColorProfileGetDisplayDefault absent — Windows 10) — using the legacy \
                     per-device association; a Settings change is picked up after restart",
                );
            }
            api
        })
        .as_ref()
}

/// v0.8.193 (F1/F3): the BINDER, with the DLL and both symbol names as parameters so a unit test can
/// point it at a symbol that cannot exist and prove the `None` arm is real (a binder that silently
/// bound the wrong thing, or panicked, would take the Windows 10 fix with it).
///
/// `LOAD_LIBRARY_SEARCH_SYSTEM32` on purpose: a bare `LoadLibraryW("mscms.dll")` consults the
/// application directory first, which is a DLL-planting surface for a system library name. (mscms is
/// already resident in the process — `GetColorDirectoryW` is a static import — so this is a
/// refcount bump in practice; the flag is what makes that true by rule rather than by accident.)
#[cfg(windows)]
fn bind_modern_icc(dll: &str, default_sym: &[u8], scope_sym: &[u8]) -> Option<ModernIccApi> {
    /// `LOAD_LIBRARY_SEARCH_SYSTEM32` (libloading's own constant, restated so the flag is readable
    /// at the call site).
    const SYSTEM32_ONLY: u32 = libloading::os::windows::LOAD_LIBRARY_SEARCH_SYSTEM32;
    unsafe {
        let lib = libloading::os::windows::Library::load_with_flags(dll, SYSTEM32_ONLY).ok()?;
        let default: libloading::os::windows::Symbol<ColorProfileGetDisplayDefaultFn> =
            lib.get(default_sym).ok()?;
        let scope: libloading::os::windows::Symbol<ColorProfileGetDisplayUserScopeFn> =
            lib.get(scope_sym).ok()?;
        Some(ModernIccApi {
            get_display_default: *default,
            get_display_user_scope: *scope,
            _lib: lib,
        })
    }
}

/// v0.8.193 (A3): why the MODERN per-display association did not answer. A value rather than a log
/// line, because the SILENT caller ([`display_colour_snapshot`], which runs every 2 s off the UI
/// thread) must not write to falcon.log and the LOUD caller must write exactly the lines v0.8.104
/// (C11) settled on.
#[cfg(windows)]
enum ModernIccMiss {
    /// §1F: `ColorProfileGetDisplayDefault` is not exported here (Windows 10).
    Unavailable,
    /// This display has no ICC association of its own.
    NoAssociation,
    /// The API answered with an empty name.
    EmptyName,
    /// `GetColorDirectoryW` failed, so a bare filename cannot be resolved.
    NoColorDir,
    /// The named profile is not in the colour directory.
    NotInColorDir(String),
}

/// v0.8.193 (A3): the modern per-display SDR association, SILENTLY.
///
/// Subtype `CPST_STANDARD_DISPLAY_COLOR_MODE` — see [`detect_monitor_icc`]'s measured write-up for
/// why (in short: `CPST_NONE`, which v0.8.100–v0.8.192 asked for, is rejected with `0x80070002`
/// while the display is in Auto Colour Management, and merely AGREES with STANDARD in SDR).
/// STANDARD returns the SDR profile Windows' own Settings "Colour profile" dropdown shows — on the
/// owner's box, per-user `Dell_S2725QS_Native_v2.icm`, system-wide `CalibratedDisplayProfile-2.icc`
/// — while `CPST_EXTENDED_DISPLAY_COLOR_MODE` returns `Dell_S2725QS_HDR.icm`. STANDARD is the one
/// Auto-detect must arm: Falcon renders an SDR window, and the two profiles are DIFFERENT FILES, so
/// this constant is a colour decision, not a spelling.
///
/// Uncached — reads the association store directly, so a Settings change is picked up on the very
/// next call. (`ColorProfileGetDisplayList` is deliberately NOT used: it returned 0 entries in both
/// scopes on the owner's box while the default query answered.)
///
/// Returns `(resolved path, the NAME Windows handed back)` — the second half only so the success
/// log line stays byte-identical to v0.8.192's (it printed the raw name, which is a bare filename
/// in the ordinary case and an absolute path in the rare one).
#[cfg(windows)]
fn modern_sdr_profile(
    luid: windows::Win32::Foundation::LUID,
    sid: u32,
) -> Result<(std::path::PathBuf, String), ModernIccMiss> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::UI::ColorSystem::{
        CPST_STANDARD_DISPLAY_COLOR_MODE, CPT_ICC,
        WCS_PROFILE_MANAGEMENT_SCOPE_SYSTEM_WIDE,
    };
    let api = modern_icc_api().ok_or(ModernIccMiss::Unavailable)?;
    unsafe {
        // The display's own association scope (Settings' dropdown writes CURRENT_USER when the
        // "use my settings" association is active); default to system-wide if the query fails.
        let mut scope = WCS_PROFILE_MANAGEMENT_SCOPE_SYSTEM_WIDE;
        if (api.get_display_user_scope)(luid, sid, &mut scope).is_err() {
            scope = WCS_PROFILE_MANAGEMENT_SCOPE_SYSTEM_WIDE;
        }
        let mut pw = PWSTR::null();
        if (api.get_display_default)(
            scope,
            luid,
            sid,
            CPT_ICC,
            CPST_STANDARD_DISPLAY_COLOR_MODE,
            &mut pw,
        )
        .is_err()
        {
            return Err(ModernIccMiss::NoAssociation);
        }
        let name = pw.to_string().unwrap_or_default();
        let _ = LocalFree(Some(HLOCAL(pw.as_ptr() as _)));
        if name.is_empty() {
            return Err(ModernIccMiss::EmptyName);
        }
        let p = std::path::PathBuf::from(&name);
        if p.is_absolute() {
            return Ok((p, name));
        }
        let full = colour_directory().ok_or(ModernIccMiss::NoColorDir)?.join(&name);
        if !full.exists() {
            return Err(ModernIccMiss::NotInColorDir(name));
        }
        Ok((full, name))
    }
}

#[cfg(windows)]
fn colour_directory() -> Option<std::path::PathBuf> {
    use windows::core::PWSTR;
    use windows::Win32::UI::ColorSystem::GetColorDirectoryW;
    let mut dir = [0u16; 512];
    let mut size = std::mem::size_of_val(&dir) as u32; // bytes
    if !unsafe { GetColorDirectoryW(None, Some(PWSTR(dir.as_mut_ptr())), &mut size) }.as_bool() {
        return None;
    }
    let end = dir.iter().position(|&c| c == 0)?;
    let path = std::path::PathBuf::from(String::from_utf16(&dir[..end]).ok()?);
    path.is_absolute().then_some(path)
}

/// v0.8.193 (A3): the MODERN arm — the display's SDR profile AND its colour mode, from ONE
/// `QueryDisplayConfig` walk, with the v0.8.104 (C11) log discipline intact.
///
/// Which source is read is unchanged: [`pick_modern_source`] — the window's own panel BY GDI DEVICE
/// NAME, the primary only for an unresolved hint, and a REFUSAL for a hint that matches nothing.
/// The mode is read from that source's own TARGET (see [`ActiveDisplayPath`]), so the two facts
/// describe the same physical panel by construction.
#[cfg(windows)]
pub(crate) fn detect_monitor_sdr_and_mode(
    hint: &DisplayHint,
) -> (Option<std::path::PathBuf>, DisplayColorMode) {
    // v0.8.106: the enumeration is [`active_display_paths`] so a test can see the SAME device names
    // this arm matches against (the positive W11 row, via `active_display_sources`).
    let paths = active_display_paths();
    let devices: Vec<Option<String>> = paths.iter().map(|p| p.device.clone()).collect();
    let positions: Vec<(i32, i32)> = paths.iter().map(|p| p.position).collect();
    let want = hint.origin;
    let idx = match pick_modern_source(&devices, &positions, hint) {
        ModernSource::At(i) => i,
        ModernSource::Refuse => {
            log_event(&format!(
                "monitor ICC: the window's display ({:?} / {:?}) matches none of the {} active \
                 source{} {devices:?} — refusing to read a different panel's profile",
                hint.device,
                want,
                positions.len(),
                if positions.len() == 1 { "" } else { "s" }
            ));
            return (None, DisplayColorMode::Unknown);
        }
        ModernSource::NoSources => return (None, DisplayColorMode::Unknown),
    };
    // v0.8.104 (Round-A C11): the "reading the display at …" line used to be emitted HERE, before
    // the profile query — so on the ordinary "this display has no profile assigned" exit the log
    // asserted that the external panel had been read while the GDI fallback quietly answered with
    // the primary's. A log that states the opposite of what happened is worse than no log. It now
    // runs only on the SUCCESS path (below); every early exit says what actually failed.
    let chose = positions[idx];
    let scope_note = format!(
        "(window hint {:?} @ {want:?}, {} active source{})",
        hint.device,
        positions.len(),
        if positions.len() == 1 { "" } else { "s" }
    );
    let mode = match paths[idx].target {
        Some(t) => display_color_mode(t),
        None => DisplayColorMode::Unknown,
    };
    let (luid, sid) = paths[idx].source;
    match modern_sdr_profile(luid, sid) {
        Ok((full, name)) => {
            // v0.8.192's sentence VERBATIM, with the measured mode appended in brackets — the one
            // line a field log needs to tell "armed the panel's profile" from "armed it while
            // Windows was already managing colour".
            log_event(&format!(
                "monitor ICC: read the display at {chose:?} → {name} {scope_note} [{}]",
                mode.label()
            ));
            (Some(full), mode)
        }
        // §1F (F2): the ONE per-process line is emitted by `modern_icc_api`'s initialiser; saying it
        // again here, per click, would be noise about a fact that cannot change within a run.
        Err(ModernIccMiss::Unavailable) => (None, mode),
        Err(ModernIccMiss::NoAssociation) => {
            log_event(&format!(
                "monitor ICC: the display at {chose:?} has no ICC association {scope_note} — trying the legacy path"
            ));
            (None, mode)
        }
        Err(ModernIccMiss::EmptyName) => {
            log_event(&format!(
                "monitor ICC: the display at {chose:?} returned an empty profile name {scope_note}"
            ));
            (None, mode)
        }
        Err(ModernIccMiss::NoColorDir) => {
            log_event("monitor ICC: GetColorDirectoryW failed — cannot resolve the profile filename");
            (None, mode)
        }
        Err(ModernIccMiss::NotInColorDir(name)) => {
            log_event(&format!(
                "monitor ICC: the display at {chose:?} names {name}, which is not in the colour directory"
            ));
            (None, mode)
        }
    }
}

/// Legacy fallback for ordinary SDR. The same cached DC query is also the required
/// source of Windows' alternative profile under a confirmed exemption.
///
/// v0.8.104 (Round-A C6/C11 — the RED): this used to take no argument and open `GetDC(NULL)`, the
/// whole-screen DC, whose ICM association is the PRIMARY display's. So every `None` from the modern
/// arm — including the two ordinary ones ("this display has no profile assigned", "the named file
/// isn't in the colour directory") — silently armed a DIFFERENT panel's profile as the destination of
/// every photo transform and of `apply_theme_transform`, with full appearance of success.
///
/// Now there are exactly three outcomes, and each one is honest:
///   * **hint names a device** → `CreateDCW(NULL, szDevice, …)` opens a DC for THAT panel and
///     `GetICMProfileW` reads ITS association. Success returns that panel's profile.
///   * **hint names a device but the DC or the read fails** → `None` + one log line. The caller's
///     "Couldn't detect a monitor colour profile — use Load profile instead" toast fires. NO
///     substitution: a wrong profile presented as a right one is the defect, not the fallback.
///   * **empty hint** (`DisplayHint::is_empty` — winit could not resolve a monitor at all) → the
///     primary screen DC, which is the correct answer when there is no window to be "on", and the
///     pre-v0.8.100 behaviour verbatim. Logged as such.
///
/// v0.8.193 (F2/C1): SPLIT into a silent core ([`gdi_profile`]) and this logging wrapper. Two
/// callers now want this arm and only one of them may write to falcon.log — on Windows 10 the
/// modern arm is unavailable, so the 2 s colour-settings poller's snapshot takes its `sdr_stem`
/// from HERE, and a log line every two seconds forever is not a diagnostic, it is a leak. Every
/// sentence below is v0.8.192's, verbatim, in the same order.
#[cfg(windows)]
fn detect_monitor_icc_gdi(hint: &DisplayHint) -> Option<std::path::PathBuf> {
    use GdiFallback as Target;
    let target = gdi_fallback_target(hint);
    match gdi_profile(hint) {
        Ok(path) => {
            log_event(&match &target {
                Target::Device(d) => format!("monitor ICC: read {d} (legacy path) → {}", path.display()),
                _ => format!(
                    "monitor ICC: no window display resolved — read the PRIMARY display (legacy path) → {}",
                    path.display()
                ),
            });
            Some(path)
        }
        Err(GdiMiss::Refused) => {
            log_event(&format!(
                "monitor ICC: the window's display ({:?}) could not be read and carries no GDI device \
                 name — refusing to substitute the primary display's profile",
                hint.origin
            ));
            None
        }
        Err(GdiMiss::NoDc) => {
            log_event(&match &target {
                Target::Device(d) => format!("monitor ICC: could not open a device context for {d}"),
                _ => "monitor ICC: could not open the screen device context".to_string(),
            });
            None
        }
        Err(GdiMiss::NoProfile) => {
            log_event(&match &target {
                Target::Device(d) => {
                    format!("monitor ICC: {d} has no profile the legacy path can read")
                }
                _ => "monitor ICC: no window display resolved, and the primary has no readable profile"
                    .to_string(),
            });
            None
        }
        Err(GdiMiss::SystemDefault(path)) => {
            log_event(&format!(
                "monitor ICC: the legacy path answered with the SYSTEM DEFAULT ({path}) — that is \
                 GetICMProfileW substituting, not a per-display association, so this panel has no \
                 profile of its own"
            ));
            None
        }
    }
}

/// v0.8.193 (F2/C1): why the LEGACY arm did not answer — the same value/log split
/// [`ModernIccMiss`] makes, and for the same reason.
#[cfg(windows)]
enum GdiMiss {
    /// A display WAS resolved but cannot be aimed at ([`GdiFallback::Refuse`]).
    Refused,
    /// The device context could not be opened.
    NoDc,
    /// `GetICMProfileW` read nothing.
    NoProfile,
    /// It read Windows' own sRGB stub — the v0.8.105 (W14) substitution, carrying the path it named.
    SystemDefault(String),
}

/// v0.8.193: the legacy arm's Win32 work, SILENTLY. Byte-for-byte v0.8.192's body with each
/// `log_event(..); return None` replaced by the corresponding [`GdiMiss`].
#[cfg(windows)]
fn gdi_profile(hint: &DisplayHint) -> Result<std::path::PathBuf, GdiMiss> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Graphics::Gdi::{CreateDCW, DeleteDC, GetDC, ReleaseDC};
    use windows::Win32::UI::ColorSystem::GetICMProfileW;
    let target = match gdi_fallback_target(hint) {
        GdiFallback::Refuse => return Err(GdiMiss::Refused),
        t => t,
    };
    use GdiFallback as Target;
    unsafe {
        // `wide` must outlive the CreateDCW call — bound here, not inside the match arm.
        let wide: Vec<u16> = match &target {
            Target::Device(d) => d.encode_utf16().chain(std::iter::once(0)).collect(),
            _ => Vec::new(),
        };
        let (dc, from_device) = match &target {
            Target::Device(_) => {
                (CreateDCW(PCWSTR::null(), PCWSTR(wide.as_ptr()), PCWSTR::null(), None), true)
            }
            _ => (GetDC(None), false),
        };
        if dc.0.is_null() {
            return Err(GdiMiss::NoDc);
        }
        // Profile paths are well under MAX_PATH; one call with a generous buffer avoids the two-call
        // size dance (`len` is in/out WCHARs, and includes the trailing NUL on success).
        let mut buf = vec![0u16; 512];
        let mut len: u32 = buf.len() as u32;
        let ok = GetICMProfileW(dc, &mut len, Some(PWSTR(buf.as_mut_ptr()))).as_bool();
        if from_device {
            let _ = DeleteDC(dc); // CreateDCW's DC is DELETED, never released
        } else {
            ReleaseDC(None, dc);
        }
        let path = if ok {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            String::from_utf16_lossy(&buf[..end])
        } else {
            String::new()
        };
        if path.is_empty() {
            return Err(GdiMiss::NoProfile);
        }
        // v0.8.105 (W14): GetICMProfileW SUBSTITUTES the system default for a device with no
        // association of its own — documented behaviour, and the reason this API was demoted to a
        // fallback in the first place (PLAN.md's v0.6.1 icm_probe finding: "mscms answers when it
        // should not"). On the exact rig C6 was written for — a freshly-calibrated external with no
        // profile assigned YET — that would arm "Custom: sRGB Color Space Profile" as a successful
        // auto-detect of the calibrated panel, instead of the honest "Couldn't detect" the wave, its
        // test names and the tester doc all promise. Colour-wise it is near-harmless (sRGB→sRGB is
        // ~identity); the LIE is the problem. A resolved path that IS the system default therefore
        // means "no per-display association", which is a refusal.
        if is_system_default_srgb_profile(&path) {
            return Err(GdiMiss::SystemDefault(path));
        }
        Ok(std::path::PathBuf::from(path))
    }
}

/// v0.9.10 (Mac fix 4): the ICC profile's human-readable NAME, parsed from its `desc` (ICC v2
/// textDescriptionType) or `mluc` (ICC v4 multiLocalizedUnicodeType) tag — so an auto-detected monitor
/// profile can show "Color LCD" instead of the opaque `monitor_detected` file stem. FULLY DEFENSIVE:
/// every offset/length is bounds-checked against the buffer (`get`/`checked_*` throughout), so NO slice
/// can panic and ANY malformed structure (short header, tag table past EOF, absurd counts, truncated
/// string, bad UTF-16) yields `None`. The returned name is stripped of NUL + surrounding whitespace and
/// capped at 64 chars. Platform-neutral + pure — unit-tested against hand-built v2/v4 fixtures + malformed
/// inputs. Windows uses falcon_color's description reader only for a handed profile.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn icc_description(bytes: &[u8]) -> Option<String> {
    // ICC v2 `desc` (textDescriptionType): 'desc' | 4 reserved | u32 ASCII count (incl. NUL) | ASCII bytes.
    fn parse_v2_desc(tag: &[u8]) -> Option<String> {
        if tag.len() < 12 || &tag[0..4] != b"desc" {
            return None;
        }
        let count = u32::from_be_bytes([tag[8], tag[9], tag[10], tag[11]]) as usize;
        if count == 0 {
            return None;
        }
        let ascii = tag.get(12..12usize.checked_add(count)?)?;
        // NUL-terminated 7-bit ASCII: stop at the first NUL, keep printable bytes.
        let s: String = ascii.iter().take_while(|&&c| c != 0).map(|&c| c as char).collect();
        (!s.is_empty()).then_some(s)
    }
    // ICC v4 `mluc`: 'mluc' | 4 reserved | u32 record count | u32 record size | records, each
    // {u16 lang | u16 country | u32 length-bytes | u32 offset-from-tag-start} → UTF-16BE string.
    fn parse_v4_mluc(tag: &[u8]) -> Option<String> {
        if tag.len() < 16 || &tag[0..4] != b"mluc" {
            return None;
        }
        let rec_count = u32::from_be_bytes([tag[8], tag[9], tag[10], tag[11]]) as usize;
        let rec_size = u32::from_be_bytes([tag[12], tag[13], tag[14], tag[15]]) as usize;
        if rec_count == 0 || rec_size < 12 {
            return None;
        }
        // Prefer the en-US record; else the first record.
        let mut first: Option<(usize, usize)> = None; // (length_bytes, offset)
        let mut chosen: Option<(usize, usize)> = None;
        for k in 0..rec_count {
            let r = 16usize.checked_add(k.checked_mul(rec_size)?)?;
            let rec = tag.get(r..r.checked_add(12)?)?;
            let len = u32::from_be_bytes([rec[4], rec[5], rec[6], rec[7]]) as usize;
            let off = u32::from_be_bytes([rec[8], rec[9], rec[10], rec[11]]) as usize;
            if first.is_none() {
                first = Some((len, off));
            }
            if &rec[0..4] == b"enUS" {
                chosen = Some((len, off));
                break;
            }
        }
        let (len, off) = chosen.or(first)?;
        let raw = tag.get(off..off.checked_add(len)?)?;
        if raw.len() < 2 {
            return None;
        }
        let u16s: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        let s = String::from_utf16(&u16s).ok()?;
        (!s.trim_matches('\0').is_empty()).then(|| s.trim_matches('\0').to_string())
    }

    // The ICC header is 128 bytes; the tag table (u32 count at 128, then 12-byte entries from 132) follows.
    if bytes.len() < 132 {
        return None;
    }
    let be32 = |o: usize| -> Option<u32> {
        let b = bytes.get(o..o + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let tag_count = be32(128)? as usize;
    // The whole table must fit the buffer (a bogus huge count fails the checked mul / bound here).
    let table_end = 132usize.checked_add(tag_count.checked_mul(12)?)?;
    if table_end > bytes.len() {
        return None;
    }
    // Return a tag's data slice (offset + size), validated to lie fully within the buffer.
    let find = |sig: &[u8; 4]| -> Option<&[u8]> {
        for k in 0..tag_count {
            let e = 132 + k * 12;
            let entry_sig = bytes.get(e..e + 4)?;
            if entry_sig == sig {
                let off = be32(e + 4)? as usize;
                let size = be32(e + 8)? as usize;
                let end = off.checked_add(size)?;
                if off >= 128 && end <= bytes.len() {
                    return bytes.get(off..end);
                }
                return None; // matched signature but a malformed extent → give up on this tag
            }
        }
        None
    };
    // ICC v4 `mluc` first (v4 display profiles carry it), then the v2 `desc` fallback.
    let raw = find(b"mluc")
        .and_then(parse_v4_mluc)
        .or_else(|| find(b"desc").and_then(parse_v2_desc))?;
    let name: String = raw
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .chars()
        .take(64)
        .collect();
    (!name.is_empty()).then_some(name)
}

/// macOS — v1.0 MERGE [A-3]: THE COLORSYNC CAPTURE IS THE PROFILE HALF OF THIS PAIR.
///
/// v0.8.193 replaced every production call to [`detect_monitor_icc`] with this pair, and its
/// non-Windows arm answered `(None, Unknown)` — which on a Mac would have retired a
/// colorimeter-verified feature (tester round 6) at the merge, silently: `autodetect_plan` would
/// take `Nothing` and the button would say "Couldn't detect a monitor colour profile" on a machine
/// whose profile CoreGraphics hands back in three calls.
///
/// THE MODE IS `Sdr`, AND THAT IS A CLAIM, so here is its argument. The mode exists to answer one
/// question — "is the OS already mapping this window's pixels to the panel, so that transforming to
/// the panel's own profile would DOUBLE-convert?" (§0.4). On macOS the answer is no in the sense
/// that matters: ColorSync converts from the window's declared colour space to the display's, and
/// Falcon declares its own, so the panel profile IS the right transform destination — exactly the
/// state `Sdr` names. `Wcg` and `Hdr` are Windows' Auto-Colour-Management / HDR states and have no
/// macOS counterpart this round measures, so they are never claimed here.
///
/// The colour-settings WATCHER stays Windows-only ([`start_display_colour_watch`]): the mac shell
/// has its own `CGDisplayRegisterReconfigurationCallback`, and the boot line says which one is
/// running rather than leaving a reader to assume.
#[cfg(target_os = "macos")]
pub(crate) fn detect_monitor_icc_and_mode(
    _key: &str, hint: DisplayHint,
) -> (Option<PathBuf>, DisplayColorMode, Exemption, Option<PathBuf>) {
    (detect_monitor_icc(hint), DisplayColorMode::Sdr, Exemption::No, None)
}

/// Every other non-Windows target: nothing answers, and nothing is claimed.
#[cfg(all(not(windows), not(target_os = "macos")))]
pub(crate) fn detect_monitor_icc_and_mode(
    _key: &str, _hint: DisplayHint,
) -> (Option<PathBuf>, DisplayColorMode, Exemption, Option<PathBuf>) {
    (None, DisplayColorMode::Unknown, Exemption::No, None)
}

// ── v0.8.193 (A1): the display's COLOUR MODE ─────────────────────────────────────────────────────

/// What Windows is doing with colour on a display, as far as Falcon can tell.
///
/// The distinction is the owner's own ruling — "HDR and auto color management are different cases
/// (you can still have auto color management on when HDR is off) so treat them separately" — and it
/// is also the only distinction the API supports: MEASURED (§0.2) on the owner's box, the v1
/// `wideColorEnforced` bit was **1 in BOTH states**, so it tells the two apart not at all. Only
/// `..._GET_ADVANCED_COLOR_INFO_2`'s `activeColorMode` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DisplayColorMode {
    /// Ordinary SDR. Windows hands the app's pixels to the panel, so the panel's own ICC profile is
    /// the right transform destination and Auto-detect arms it.
    Sdr,
    /// "Automatically manage colour for apps" — Auto Colour Management / wide colour gamut.
    #[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "read only on Windows; the tests build it on every host"))]
    Wcg,
    /// HDR is on.
    #[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "read only on Windows; the tests build it on every host"))]
    Hdr,
    /// Advanced colour is ON and this Windows cannot say WHICH: `INFO_2` (24H2+) is unavailable and
    /// the v1 API's `advancedColorEnabled` bit is set. Never claimed to be one or the other.
    #[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "read only on Windows; the tests build it on every host"))]
    AdvancedUnknown,
    /// Nothing answered — both probes failed, no target on the path, or off Windows. The one state
    /// in which Falcon says nothing about the mode at all.
    Unknown,
}

impl DisplayColorMode {
    /// Display mode only. Exemption::windows_converts decides whether this applies to Falcon.
    pub(crate) fn windows_manages_colour(self) -> bool {
        matches!(self, DisplayColorMode::Wcg | DisplayColorMode::Hdr | DisplayColorMode::AdvancedUnknown)
    }

    /// The sentence SUBJECT when the sentence starts with it ("… is ON for <display>").
    /// ONE table for every user-visible mention of the mode (L27).
    ///
    /// Language packs (round 2): English names (the log's), marked; the screen shows them through
    /// `i18n::tr` as a sentence's `{mode}` value.
    pub(crate) fn subject_full(self) -> &'static str {
        match self {
            DisplayColorMode::Wcg => tr_noop!("Windows Auto Colour Management"),
            DisplayColorMode::Hdr => tr_noop!("HDR"),
            _ => tr_noop!("HDR or Auto Colour Management"),
        }
    }

    /// The same subject where the sentence has ALREADY said "Windows" ("Windows colour settings
    /// changed: … is now ON"), so it does not say it twice.
    pub(crate) fn subject_short(self) -> &'static str {
        match self {
            DisplayColorMode::Wcg => tr_noop!("Auto Colour Management"),
            DisplayColorMode::Hdr => tr_noop!("HDR"),
            _ => tr_noop!("HDR or Auto Colour Management"),
        }
    }

    // How to turn it off — the recovery half of the auto-detect note — is part of that note's
    // second sentence now, one whole message per mode (language packs, round 2; see
    // `advanced_colour_autodetect_msg`). HDR and Auto Colour Management live behind DIFFERENT
    // Windows controls, which is exactly why the owner ruled they must never share a sentence; the
    // ambiguous arm names the page both are on and stops.

    /// The LOG spelling (never user-visible).
    pub(crate) fn label(self) -> &'static str {
        match self {
            DisplayColorMode::Sdr => "SDR",
            DisplayColorMode::Wcg => "Auto Colour Management (WCG)",
            DisplayColorMode::Hdr => "HDR",
            DisplayColorMode::AdvancedUnknown => "advanced colour, HDR-or-ACM undetermined",
            DisplayColorMode::Unknown => "mode unknown",
        }
    }
}

/// v0.8.193 (A1): the PURE decoder — the whole mode decision as a table over the two probes' raw
/// results, so every row is testable on any host and the Win32 arm only supplies numbers.
///
/// `info2_*` is `DISPLAYCONFIG_DEVICE_INFO_TYPE(15)` = `..._GET_ADVANCED_COLOR_INFO_2` (Windows 11
/// 24H2+); `v1_*` is `..._GET_ADVANCED_COLOR_INFO` (type 9, Windows 10 1703+). Both `rc`s are
/// `DisplayConfigGetDeviceInfo`'s return: 0 = success.
///
/// `info2_value` bits (MEASURED §0.2): b0 advancedColorSupported, b1 advancedColorActive, b2
/// reserved1, b3 advancedColorLimitedByPolicy, b4 highDynamicRangeSupported, b5
/// highDynamicRangeUserEnabled, b6 wideColorSupported, b7 wideColorUserEnabled.
/// `v1_bits`: b0 advancedColorSupported, b1 advancedColorEnabled, b2 wideColorEnforced,
/// b3 advancedColorForceDisabled.
#[cfg(any(windows, test))]
pub(crate) fn display_color_mode_from_raw(
    info2_rc: i32,
    info2_value: u32,
    info2_active: i32,
    v1_rc: i32,
    v1_bits: u32,
) -> DisplayColorMode {
    /// `advancedColorActive` (INFO_2) / `advancedColorEnabled` (v1) — the same bit position in both.
    const ADVANCED_ACTIVE: u32 = 1 << 1;
    if info2_rc == 0 {
        return match info2_active {
            0 => DisplayColorMode::Sdr,
            1 => DisplayColorMode::Wcg,
            2 => DisplayColorMode::Hdr,
            // A future mode value. Do not invent a name for it: if advanced colour is ACTIVE say
            // only that, otherwise it is SDR by the same bit.
            _ if info2_value & ADVANCED_ACTIVE != 0 => DisplayColorMode::AdvancedUnknown,
            _ => DisplayColorMode::Sdr,
        };
    }
    if v1_rc == 0 {
        // §0.2: v1 can say THAT advanced colour is on, never WHICH — `wideColorEnforced` was
        // measured set in both states, so it is not consulted at all.
        return if v1_bits & ADVANCED_ACTIVE != 0 {
            DisplayColorMode::AdvancedUnknown
        } else {
            DisplayColorMode::Sdr
        };
    }
    DisplayColorMode::Unknown
}

/// v0.8.193 (A2): `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2`, hand-declared.
///
/// The `windows` 0.62.2 bindings stop at the v1 struct (type 9); INFO_2 is Windows 11 24H2+ and is
/// not generated yet. The layout is the MEASURED one (§0.2) — `header(20) | value:u32 |
/// colorEncoding:i32 | bitsPerColorChannel:u32 | activeColorMode:i32` — and
/// `advanced_color_info_2_is_thirty_six_bytes` pins the size, because `DisplayConfigGetDeviceInfo`
/// validates `header.size` and a wrong one is a silent `ERROR_INVALID_PARAMETER` (which would look
/// exactly like "this Windows is too old").
#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct DisplayConfigGetAdvancedColorInfo2 {
    header: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
    color_encoding: i32,
    bits_per_color_channel: u32,
    active_color_mode: i32,
}

/// v0.8.193 (A2): ask a display TARGET what colour mode it is in.
///
/// INFO_2 first (the only probe that separates WCG from HDR), then the v1 struct, then `Unknown`.
/// Both are `DisplayConfigGetDeviceInfo` (user32, Windows 7+) — no new import-table risk (§1F).
#[cfg(windows)]
pub(crate) fn display_color_mode(
    target: (windows::Win32::Foundation::LUID, u32),
) -> DisplayColorMode {
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
    };
    /// `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2` — not in the windows crate's enum yet.
    const GET_ADVANCED_COLOR_INFO_2: i32 = 15;
    let (adapter, id) = target;
    unsafe {
        let mut q2 = DisplayConfigGetAdvancedColorInfo2 {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(GET_ADVANCED_COLOR_INFO_2),
                size: std::mem::size_of::<DisplayConfigGetAdvancedColorInfo2>() as u32,
                adapterId: adapter,
                id,
            },
            value: 0,
            color_encoding: 0,
            bits_per_color_channel: 0,
            active_color_mode: 0,
        };
        let rc2 = DisplayConfigGetDeviceInfo(&mut q2.header);
        // The v1 probe runs UNCONDITIONALLY rather than only on an INFO_2 failure, so the pure
        // decoder is fed the two REAL results and never a fabricated "v1 failed" for a call that
        // was simply not made. Two `DisplayConfigGetDeviceInfo` calls; measured cost is in the
        // round's close.
        let mut q1 = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                size: std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                adapterId: adapter,
                id,
            },
            ..Default::default()
        };
        let rc1 = DisplayConfigGetDeviceInfo(&mut q1.header);
        display_color_mode_from_raw(rc2, q2.value, q2.active_color_mode, rc1, q1.Anonymous.value)
    }
}

// ── v0.8.193 (A4): what Auto-detect DOES with the two facts ──────────────────────────────────────

/// The Auto-detect decision, as a value. Pure, so the table is testable without a display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AutodetectPlan {
    /// Windows changed modes after the first legacy read. Leave the current output alone.
    Restart,
    /// The generated profile is a fallback only on an exempt managed display.
    ArmWindows(PathBuf),
    /// Install the ordinary monitor association.
    ArmProfile(std::path::PathBuf),
    /// Windows is managing colour — arm sRGB and SAY SO, naming the profile Auto-detect WOULD have
    /// used with the mode off (`None` when the display has none).
    ArmSrgb {
        mode: DisplayColorMode,
        would_use: Option<std::path::PathBuf>,
    },
    /// Nothing to arm and nothing special to say — today's "Couldn't detect" arms.
    Nothing,
}

/// v0.8.193 (A4): the whole Auto-detect table.
///
/// `Unknown` is treated exactly like `Sdr`: an unanswered probe is not evidence that Windows is
/// managing colour, and refusing to arm a real profile because a mode query failed would break
/// Auto-detect on every Windows older than 1703 (§1F, F2).
pub(crate) fn autodetect_plan(
    mode: DisplayColorMode,
    exemption: Exemption,
    sdr: Option<std::path::PathBuf>,
    windows: Option<PathBuf>,
) -> AutodetectPlan {
    if exemption == Exemption::Restart {
        return AutodetectPlan::Restart;
    }
    if exemption.windows_converts(mode) {
        return AutodetectPlan::ArmSrgb { mode, would_use: sdr };
    }
    match sdr {
        Some(p) => AutodetectPlan::ArmProfile(p),
        None if exemption == Exemption::Yes && mode.windows_manages_colour() =>
            windows.map_or(AutodetectPlan::Nothing, AutodetectPlan::ArmWindows),
        None => AutodetectPlan::Nothing,
    }
}

// ── v0.8.193 (A5): the sentences ─────────────────────────────────────────────────────────────────

/// Severity for a composed colour-settings notice — the composer decides it, because the WORDS and
/// the colour are one judgement (an INFO sentence in warning red is its own small lie).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotifLevel {
    Info,
    Warn,
}

/// Both warnings use this only when Windows converts Falcon's output on this display.
const COLOUR_DOUBLE_CONVERT_CLAUSE: &str =
    tr_noop!("Windows is managing colour, so Falcon's current output profile double-converts — switch to sRGB or run Auto-detect.");

/// How a display is named mid-sentence when its friendly name is unknown. (The existing composers'
/// "That display" is a sentence SUBJECT and reads wrong after a preposition.)
///
/// Language packs (round 2): this English spelling is the LOG's ([`colour_settings_changed_log`]);
/// the screen's sentences give the nameless display its own whole message instead.
fn colour_display_name(display: &str) -> &str {
    let t = display.trim();
    if t.is_empty() {
        "this display"
    } else {
        t
    }
}

/// Language packs (round 2): two whole sentences said one after the other. English joins them with
/// a space; a pack decides its own join (some languages put no space after a full stop).
pub(crate) fn two_sentences(first: &str, second: &str) -> String {
    tr_format!("{first} {second}", first = first, second = second)
}

/// v0.8.193 (A5/B1): what Auto-detect says when it arms sRGB because Windows is managing colour.
///
/// `would_use` is the profile STEM Windows has assigned for SDR — what Auto-detect WOULD arm with
/// the mode off. Naming it is the difference between "Falcon gave up" and "Falcon knows exactly
/// which profile is waiting for you".
///
/// `active` is the section's own [`is_active_section`] answer, and it changes ONE clause. Auto-detect
/// inside a NON-active display's section edits that display's CONFIG and installs nothing — the
/// process holds one installed profile and it belongs to the screen the window is on — so "Falcon
/// now outputs sRGB" would describe an output that is not happening. "will output sRGB on it" is
/// what actually just became true: the setting is written, and it takes effect when the window
/// moves there. (Raised as an out-of-scope observation in the v0.8.193 close; folded on the
/// architect's review.)
///
/// Language packs (round 2): two whole sentences — what happened (per `active`, with the mode's
/// name as a value and a nameless display as its own message) and how to undo it (per mode and
/// per `would_use`) — joined by [`two_sentences`].
pub(crate) fn advanced_colour_autodetect_msg(
    mode: DisplayColorMode,
    display: &str,
    would_use: Option<&str>,
    active: bool,
) -> String {
    let mode_name = mode.subject_full(); // marked with tr_noop!; shown translated
    let m = i18n::tr(mode_name);
    let d = display.trim();
    let happened = match (active, d.is_empty()) {
        (true, false) => tr_format!(
            "{mode} is ON for {display} — Windows manages colour itself, so Falcon now outputs sRGB.",
            mode = m,
            display = d
        ),
        (true, true) => tr_format!(
            "{mode} is ON for this display — Windows manages colour itself, so Falcon now outputs sRGB.",
            mode = m
        ),
        (false, false) => tr_format!(
            "{mode} is ON for {display} — Windows manages colour itself, so Falcon will output sRGB on it.",
            mode = m,
            display = d
        ),
        (false, true) => tr_format!(
            "{mode} is ON for this display — Windows manages colour itself, so Falcon will output sRGB on it.",
            mode = m
        ),
    };
    let undo = match (mode, would_use) {
        (DisplayColorMode::Wcg, Some(p)) => tr_format!(
            "Turn it off (Settings → System → Display → Colour management) to use the display's own profile: {profile}.",
            profile = p
        ),
        (DisplayColorMode::Wcg, None) => {
            i18n::tr("Turn it off (Settings → System → Display → Colour management) to use a display profile.").to_string()
        }
        (DisplayColorMode::Hdr, Some(p)) => {
            tr_format!("Turn HDR off to use the display's own profile: {profile}.", profile = p)
        }
        (DisplayColorMode::Hdr, None) => i18n::tr("Turn HDR off to use a display profile.").to_string(),
        (_, Some(p)) => tr_format!(
            "Turn it off (Settings → System → Display) to use the display's own profile: {profile}.",
            profile = p
        ),
        (_, None) => i18n::tr("Turn it off (Settings → System → Display) to use a display profile.").to_string(),
    };
    two_sentences(&happened, &undo)
}

/// Warn on launch only if Windows converts Falcon's current non-sRGB output.
pub(crate) fn advanced_colour_boot_warn(
    mode: DisplayColorMode,
    exemption: Exemption,
    display: &str,
    falcon_output_is_srgb: bool,
) -> Option<String> {
    (exemption.windows_converts(mode) && !falcon_output_is_srgb).then(|| {
        let mode_name = mode.subject_full(); // marked with tr_noop!; shown translated
        let m = i18n::tr(mode_name);
        let d = display.trim();
        let head = if d.is_empty() {
            tr_format!("{mode} is ON for this display.", mode = m)
        } else {
            tr_format!("{mode} is ON for {display}.", mode = m, display = d)
        };
        two_sentences(&head, i18n::tr(COLOUR_DOUBLE_CONVERT_CLAUSE))
    })
}

/// Language packs (round 2): [`advanced_colour_boot_warn`] in English, for its log line.
pub(crate) fn advanced_colour_boot_warn_english(
    mode: DisplayColorMode,
    exemption: Exemption,
    display: &str,
    falcon_output_is_srgb: bool,
) -> Option<String> {
    (exemption.windows_converts(mode) && !falcon_output_is_srgb).then(|| {
        format!(
            "{} is ON for {}. {COLOUR_DOUBLE_CONVERT_CLAUSE}",
            mode.subject_full(),
            colour_display_name(display),
        )
    })
}

/// Used by both Auto-detect and the change notice when the DC answer may be stale.
pub(crate) fn restart_colour_message(display: &str) -> String {
    let name = if display.trim().is_empty() { i18n::tr("this display") } else { display.trim() };
    tr_format!("Windows colour settings changed for {display}. Restart Falcon so it can read the profile Windows now gives it.", display = name)
}

enum ColourNotice<'a> {
    Restart,
    /// Windows started managing colour; `srgb` = Falcon already outputs sRGB.
    NowOn { mode: DisplayColorMode, srgb: bool },
    /// …and stopped; `profile` = the SDR profile Auto-detect can use again.
    NowOff { mode: DisplayColorMode, profile: Option<&'a str> },
    /// Same mode, a newly ASSIGNED SDR profile.
    Assigns(&'a str),
    /// Same mode, the assigned SDR profile was removed.
    NoLongerAssigns,
}

/// v0.8.193 (C2): Windows' colour settings for this display changed under the app — the owner's own
/// order ("if color settings change falcon should also notify the user"). `None` = nothing worth
/// saying, which is the answer on the overwhelming majority of polls.
///
/// Deviation from the spec's sketched signature, recorded: it takes the two SNAPSHOTS rather than
/// `(prev_mode, now_mode, …, sdr_now)`. Three of the four arms need BOTH halves of both snapshots
/// (the profile-changed arm compares stems; the OFF arm names the PREVIOUS mode), and a separate
/// `sdr_now` parameter beside `now.sdr_stem` is two spellings of one fact — an L42 waiting to
/// happen at the one call site that must never drift.
pub(crate) fn colour_settings_changed_msg(
    prev: &DisplayColourSnapshot,
    now: &DisplayColourSnapshot,
    display: &str,
    falcon_output_is_srgb: bool,
) -> Option<(NotifLevel, String)> {
    let (level, notice) = colour_notice(prev, now, falcon_output_is_srgb)?;
    let m = |mode: DisplayColorMode| {
        let mode_name = mode.subject_short(); // marked with tr_noop!; shown translated
        i18n::tr(mode_name)
    };
    let d = display.trim();
    let text = match (notice, d.is_empty()) {
        (ColourNotice::Restart, _) => restart_colour_message(d),
        (ColourNotice::NowOn { mode, srgb }, unnamed) => {
            let head = if unnamed {
                tr_format!("Windows colour settings changed: {mode} is now ON for this display.", mode = m(mode))
            } else {
                tr_format!("Windows colour settings changed: {mode} is now ON for {display}.", mode = m(mode), display = d)
            };
            let tail = if srgb {
                i18n::tr("Falcon already outputs sRGB — nothing to change.")
            } else {
                i18n::tr(COLOUR_DOUBLE_CONVERT_CLAUSE)
            };
            two_sentences(&head, tail)
        }
        (ColourNotice::NowOff { mode, profile }, unnamed) => {
            let head = if unnamed {
                tr_format!("Windows colour settings changed: {mode} is now OFF for this display.", mode = m(mode))
            } else {
                tr_format!("Windows colour settings changed: {mode} is now OFF for {display}.", mode = m(mode), display = d)
            };
            let tail = match profile {
                Some(p) => tr_format!("Auto-detect can use the display's profile again: {profile}.", profile = p),
                None => i18n::tr("Auto-detect can use the display's profile again.").to_string(),
            };
            two_sentences(&head, &tail)
        }
        (ColourNotice::Assigns(b), true) => {
            tr_format!("Windows now assigns {profile} to this display. Run Auto-detect to pick it up.", profile = b)
        }
        (ColourNotice::Assigns(b), false) => tr_format!(
            "Windows now assigns {profile} to {display}. Run Auto-detect to pick it up.",
            profile = b,
            display = d
        ),
        (ColourNotice::NoLongerAssigns, true) => {
            i18n::tr("Windows no longer assigns a colour profile to this display — Falcon keeps its current output profile.")
                .to_string()
        }
        (ColourNotice::NoLongerAssigns, false) => tr_format!(
            "Windows no longer assigns a colour profile to {display} — Falcon keeps its current output profile.",
            display = d
        ),
    };
    Some((level, text))
}

/// Language packs (round 2): [`colour_settings_changed_msg`]'s sentence in English, for its log line.
pub(crate) fn colour_settings_changed_log(
    prev: &DisplayColourSnapshot,
    now: &DisplayColourSnapshot,
    display: &str,
    falcon_output_is_srgb: bool,
) -> Option<String> {
    let (_, notice) = colour_notice(prev, now, falcon_output_is_srgb)?;
    let d = colour_display_name(display);
    Some(match notice {
        ColourNotice::Restart => format!("Windows colour settings changed for {d}. Restart Falcon so it can read the profile Windows now gives it."),
        ColourNotice::NowOn { mode, srgb } => {
            let head = format!("Windows colour settings changed: {} is now ON for {d}.", mode.subject_short());
            if srgb {
                format!("{head} Falcon already outputs sRGB — nothing to change.")
            } else {
                format!("{head} {COLOUR_DOUBLE_CONVERT_CLAUSE}")
            }
        }
        ColourNotice::NowOff { mode, profile } => {
            let tail = match profile {
                Some(p) => format!(" Auto-detect can use the display's profile again: {p}."),
                None => " Auto-detect can use the display's profile again.".to_string(),
            };
            format!("Windows colour settings changed: {} is now OFF for {d}.{tail}", mode.subject_short())
        }
        ColourNotice::Assigns(b) => format!("Windows now assigns {b} to {d}. Run Auto-detect to pick it up."),
        ColourNotice::NoLongerAssigns => {
            format!("Windows no longer assigns a colour profile to {d} — Falcon keeps its current output profile.")
        }
    })
}

/// The decision behind [`colour_settings_changed_msg`], shared so the
/// screen and the log cannot disagree about which notice applies.
fn colour_notice<'a>(
    prev: &'a DisplayColourSnapshot,
    now: &'a DisplayColourSnapshot,
    falcon_output_is_srgb: bool,
) -> Option<(NotifLevel, ColourNotice<'a>)> {
    // A probe that stopped answering is not a change. Say nothing about a fact nothing measured.
    if now.exemption == Exemption::Restart {
        return (prev.exemption != Exemption::Restart || prev.mode != now.mode)
            .then_some((NotifLevel::Warn, ColourNotice::Restart));
    }
    if now.exemption == Exemption::Yes || now.mode == DisplayColorMode::Unknown {
        return None;
    }
    // 1) Windows started managing colour (from ANY other mode — Wcg→Hdr is a real transition and
    //    gets the Hdr wording, which is the whole point of keeping the two cases separate).
    if now.exemption.windows_converts(now.mode) && prev.mode != now.mode {
        let level = if falcon_output_is_srgb { NotifLevel::Info } else { NotifLevel::Warn };
        return Some((level, ColourNotice::NowOn { mode: now.mode, srgb: falcon_output_is_srgb }));
    }
    // 2) …and stopped. Only from a mode Falcon actually OBSERVED as on: an `Unknown`→`Sdr` step
    //    would otherwise announce that something was switched off that was never seen switched on.
    if now.mode == DisplayColorMode::Sdr && prev.mode.windows_manages_colour() {
        return Some((NotifLevel::Info, ColourNotice::NowOff { mode: prev.mode, profile: now.sdr_stem.as_deref() }));
    }
    // 3) Same mode, the ASSIGNED SDR profile changed (a re-calibration, a driver update, a fresh
    //    install, a removal). Suppressed entirely while Windows is managing colour: "Run Auto-detect
    //    to pick it up" cannot apply when Windows converts the output, and a generated
    //    profile change on an exempt display is handled silently.
    //
    //    v0.8.193 (architect review): NONE→Some is the same actionable fact as Some→Some and gets
    //    the same sentence — a display that had no profile and now has one is precisely the case
    //    Auto-detect exists for. Some→NONE gets its own, because there is nothing to run
    //    Auto-detect FOR, and the one thing the user needs to know is that Falcon has not quietly
    //    dropped the profile it is already using.
    if prev.mode == now.mode && !now.mode.windows_manages_colour() {
        match (prev.sdr_stem.as_deref(), now.sdr_stem.as_deref()) {
            (was, Some(b)) if was != Some(b) => return Some((NotifLevel::Info, ColourNotice::Assigns(b))),
            (Some(_), None) => return Some((NotifLevel::Info, ColourNotice::NoLongerAssigns)),
            _ => {}
        }
    }
    None
}

// ── v0.8.193 (A6/C1): the snapshot + the off-UI-thread watcher ───────────────────────────────────

/// The watcher only reads file contents for displays set to follow Windows.
/// Sharing the bytes keeps snapshots cheap and preserves the exact comparison
/// even if Windows rewrites the file before the UI thread drains the event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowsProfile {
    pub(crate) path: PathBuf,
    pub(crate) bytes: Option<std::sync::Arc<Vec<u8>>>,
}

#[cfg(windows)]
impl WindowsProfile {
    pub(crate) fn read(path: PathBuf, follow: bool) -> Self {
        let bytes = follow.then(|| read_profile_bytes(&path).ok()).flatten().map(std::sync::Arc::new);
        Self { path, bytes }
    }
}

// The same bound applies to watcher probes, validation and installation.
pub(crate) fn read_profile_bytes(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    const MAX: u64 = 64 * 1024 * 1024;
    let file = std::fs::File::open(path)?;
    let len = file.metadata().map_or(0, |m| m.len());
    if len > MAX {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    // Keep the limit even if the profile grows after the size check.
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(MAX + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

/// A single display's mode, exemption and relevant profile. For exempt displays
/// the handed stem is diagnostic only, never shown in an assignment notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DisplayColourSnapshot {
    pub(crate) exemption: Exemption,
    pub(crate) mode: DisplayColorMode,
    pub(crate) sdr_stem: Option<String>,
    pub(crate) own_profile: bool,
    pub(crate) handed: Option<WindowsProfile>,
}

/// The ordinary profile label for assignment notices and diagnostics.
pub(crate) fn profile_stem(path: &std::path::Path) -> Option<String> {
    path.file_stem().and_then(|s| s.to_str()).map(str::to_string)
}

/// Match one live display to its own source. Never use the primary as a substitute for
/// an unaimable connected row. The watcher uses one walk for the whole batch.
#[cfg(windows)]
fn colour_source<'a>(paths: &'a [ActiveDisplayPath], hint: &DisplayHint) -> Option<&'a ActiveDisplayPath> {
    match hint.device.as_deref().filter(|d| !d.is_empty()) {
        Some(device) => paths.iter().find(|p| p.device.as_ref().is_some_and(|s| s.eq_ignore_ascii_case(device))),
        None => paths.iter().find(|p| Some(p.position) == hint.origin),
    }
}

#[cfg(windows)]
fn source_mode(path: &ActiveDisplayPath) -> DisplayColorMode {
    path.target.map(display_color_mode).unwrap_or(DisplayColorMode::Unknown)
}

#[cfg(windows)]
pub(crate) fn connected_modes(live: &[LiveDisplay]) -> std::collections::BTreeMap<String, DisplayColorMode> {
    if live.is_empty() {
        return Default::default();
    }
    let paths = active_display_paths();
    live.iter().filter_map(|d| {
        let mode = source_mode(colour_source(&paths, &d.hint())?);
        Some((d.ident.key.clone(), mode))
    }).collect()
}

impl DisplayColourSnapshot {
    pub(crate) fn offers_windows_profile(&self) -> bool {
        self.mode.windows_manages_colour() && self.exemption == Exemption::Yes
            && self.own_profile && self.handed.is_some()
    }
}

#[cfg(windows)]
fn display_colour_snapshot(
    key: &str, hint: &DisplayHint, path: &ActiveDisplayPath, follow: bool,
) -> DisplayColourSnapshot {
    let mode = source_mode(path);
    let (exemption, legacy) = legacy_answer(key, hint, mode);
    let mut handed = None;
    let mut own_profile = false;
    let sdr_stem = if exemption == Exemption::Yes {
        own_profile = monitor_association(hint).is_some();
        if let LegacyRead::Profile(p) = legacy {
            handed = Some(WindowsProfile::read(p, follow));
        }
        handed.as_ref().and_then(|p| profile_stem(&p.path))
    } else if exemption == Exemption::Restart {
        None
    } else {
        let (luid, sid) = path.source;
        let sdr = match modern_sdr_profile(luid, sid) {
            Ok((p, _)) => Some(p),
            Err(ModernIccMiss::Unavailable) => gdi_profile(hint).ok(),
            Err(_) => None,
        };
        sdr.as_deref().and_then(profile_stem)
    };
    DisplayColourSnapshot { mode, exemption, sdr_stem, own_profile, handed }
}

#[cfg(windows)]
static COLOUR_POLL_HINTS: std::sync::Mutex<Vec<(String, DisplayHint, bool)>> = std::sync::Mutex::new(Vec::new());
/// Bumped by every FALCON-side colour change (§B2). The watcher re-baselines instead of comparing
/// across a bump, so the user's own Auto-detect or chip click can never come back as "Windows
/// colour settings changed".
static COLOUR_BASELINE_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Set by the tick on a topology answer; wakes the watcher early (see [`kick_colour_watch`]).
///
/// v0.8.193 (verifier RED, L42 — a name that promised more than the bytes did): this flag is the
/// condvar's PREDICATE, and [`colour_watch_await_due_for`] reads it. The first cut wrote it, cleared
/// it, and never read it — so a kick that landed while the watcher was OUTSIDE `wait_timeout`
/// (during its own ~1.2 ms snapshot, or between the snapshot and re-acquiring the lock) hit nothing
/// to wake and was simply lost, silently degrading to the 2 s cadence that this static's own doc
/// said it short-circuits. Now: **already set when the loop comes round ⇒ skip the wait and
/// snapshot at once; otherwise wait** (a kick during the wait notifies; a timeout proceeds), and
/// either way the flag is CONSUMED so one kick buys one immediate pass, not an unbounded spin.
/// Spurious wakeups are harmless — the extra snapshot answers `Unchanged` and the loop continues.
static COLOUR_KICK: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
static COLOUR_KICK_CV: std::sync::Condvar = std::sync::Condvar::new();

/// v0.8.193: block until the next snapshot is due — at most `period`, or NOT AT ALL if a kick is
/// already pending. Consumes the kick either way. Extracted from the watcher loop so the one
/// load-bearing property (a pending kick skips the wait, and is consumed) is testable without
/// starting a thread or waiting 2 s; `period` is a parameter for the same reason.
#[cfg(any(windows, test))]
fn colour_watch_await_due_for(period: std::time::Duration) {
    let mut g = COLOUR_KICK.lock().unwrap_or_else(|e| e.into_inner());
    if !*g {
        let (g2, _) = COLOUR_KICK_CV.wait_timeout(g, period).unwrap_or_else(|e| e.into_inner());
        g = g2;
    }
    *g = false;
}

/// The UI publishes the same keys and device hints it uses for the connected sections.
#[cfg(windows)]
pub(crate) fn set_colour_poll_displays(live: &[LiveDisplay], colors: &BTreeMap<String, DisplayColor>) {
    *COLOUR_POLL_HINTS.lock().unwrap_or_else(|e| e.into_inner()) =
        live.iter().map(|d| (d.ident.key.clone(), d.hint(),
            colors.get(&d.ident.key).is_some_and(DisplayColor::follows_windows))).collect();
}

/// v0.8.193 (B2/C4): a Falcon-side colour change happened — do not read the next difference as
/// Windows'.
pub(crate) fn bump_colour_baseline_epoch() {
    COLOUR_BASELINE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(windows)]
fn colour_baseline_epoch() -> u64 {
    COLOUR_BASELINE_EPOCH.load(std::sync::atomic::Ordering::Relaxed)
}

/// v0.8.193 (C1): wake the watcher now instead of at the next 2 s tick. Called from the TICK's
/// topology branch. The subclass's display-change branch only records the flag before passing the
/// message on.
pub(crate) fn kick_colour_watch() {
    if let Ok(mut g) = COLOUR_KICK.lock() {
        *g = true;
    }
    COLOUR_KICK_CV.notify_all();
}

/// v0.8.193 (C4/C5, E4 iii): the whole baseline/debounce decision, PURE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(windows, test))]
pub(crate) enum ColourWatchVerdict {
    /// First reading of this display. Publish it even if the active output is not known yet.
    First,
    /// A Falcon-side colour change landed between the two reads: adopt silently (C4).
    Rebaseline,
    /// Identical to the last snapshot — never notify twice (C5).
    Unchanged,
    /// A real Windows-side change: publish the new reading.
    Changed,
}

/// FALSIFIERS (L28): drop the epoch comparison (i.e. drop B2's re-baseline) and the `Rebaseline` row
/// returns `Changed` — the user's own Auto-detect would come back at him as a Windows notification.
/// Drop the first snapshot and the card and startup check have no reading until something
/// changes. Drop the equality test and every poll wakes the UI.
#[cfg(any(windows, test))]
pub(crate) fn colour_watch_verdict(
    last: Option<&DisplayColourSnapshot>,
    last_epoch: u64,
    now: &DisplayColourSnapshot,
    now_epoch: u64,
) -> ColourWatchVerdict {
    let Some(last) = last else { return ColourWatchVerdict::First };
    if now.exemption == Exemption::Restart && (last.exemption != now.exemption || last.mode != now.mode) {
        return ColourWatchVerdict::Changed;
    }
    if last_epoch != now_epoch {
        return ColourWatchVerdict::Rebaseline;
    }
    if last == now {
        return ColourWatchVerdict::Unchanged;
    }
    ColourWatchVerdict::Changed
}

/// One thing the watcher has to tell the UI thread.
pub(crate) struct ColourWatchEvent {
    pub(crate) key: String,
    pub(crate) now: DisplayColourSnapshot,
    /// Falcon changed its output between polls. Adopt a new reading of the same
    /// display silently, except when the legacy profile needs a restart.
    pub(crate) rebaseline: bool,
    pub(crate) probe_us: u128,
}

/// The card needs every display's most recent reading. The window has a single
/// comparison baseline, even when its last reading came from a different display.
#[derive(Default)]
pub(crate) struct ColourReadings {
    latest: std::collections::BTreeMap<String, (DisplayColourSnapshot, u128)>,
    last_active: Option<(String, DisplayColourSnapshot)>,
    reset_on_move: bool,
}

#[derive(Default)]
pub(crate) struct ColourUpdate<'a> {
    pub(crate) refresh: bool,
    pub(crate) boot_log: Option<String>,
    pub(crate) notice: Option<(NotifLevel, String, String)>,
    pub(crate) action_key: &'a str,
}

impl ColourReadings {
    /// A resolve installed the display's saved output. Its reading may already be
    /// cached, or arrive after the move. Only an active reading consumes the reset.
    pub(crate) fn output_installed(&mut self) {
        self.reset_on_move = true;
    }

    pub(crate) fn offers_windows_profile(&self, key: &str) -> bool {
        self.latest.get(key).is_some_and(|(reading, _)| reading.offers_windows_profile())
    }

    pub(crate) fn mode(&self, key: &str) -> Option<DisplayColorMode> {
        self.latest.get(key).map(|(reading, _)| reading.mode)
    }

    /// A watcher event supplies a reading. A window resolve supplies no event and
    /// checks the cached reading instead. Either can complete the first usable pair.
    pub(crate) fn update<'a>(
        &mut self, live: &'a [LiveDisplay], active: Option<&str>, event: Option<ColourWatchEvent>, is_srgb: bool,
    ) -> ColourUpdate<'a> {
        let mut result = ColourUpdate::default();
        let is_active = |d: &LiveDisplay| active.is_some_and(|key| d.owns(key));
        let event_arrived = event.is_some();
        let (display, previous, reset) = if let Some(ev) = event {
            let display = live.iter().find(|d| d.ident.key == ev.key);
            let mode = ev.now.mode;
            let offer = ev.now.offers_windows_profile();
            let previous = self.latest.insert(ev.key, (ev.now, ev.probe_us)).map(|(old, _)| old);
            let Some(display) = display else { return result };
            // The first answer can reveal a button just as a later mode change can.
            result.refresh = previous.as_ref().is_none_or(|old| old.mode != mode || old.offers_windows_profile() != offer);
            (display, previous, ev.rebaseline)
        } else {
            let Some(display) = live.iter().find(|d| is_active(d)) else { return result };
            (display, None, false)
        };
        let key = &display.ident.key;
        let name = &display.ident.name;
        let Some((now, probe_us)) = self.latest.get(key) else { return result };

        // A stale device context affects Auto-detect on its own display even when
        // the window is elsewhere. A move alone must never repeat this notice.
        if event_arrived && now.exemption == Exemption::Restart {
            result.notice = match previous.as_ref() {
                None => Some((NotifLevel::Warn, restart_colour_message(name),
                    "cached profile needs a restart".to_string())),
                Some(prev) => change_notice(prev, now, name, is_srgb),
            };
        }
        if !is_active(display) { return result; }
        let reset_on_move = std::mem::take(&mut self.reset_on_move);
        if self.last_active.as_ref().is_some_and(|(k, prev)| k == key && prev == now) {
            return result;
        }
        let last = self.last_active.replace((key.clone(), now.clone()));
        if now.exemption == Exemption::Restart { return result; }
        result.notice = match last {
            None => {
                result.boot_log = Some(format!(
                    "display colour: {} [{}], SDR profile {} (snapshot took {probe_us} µs)",
                    if name.is_empty() { "the active display" } else { name },
                    now.mode.label(), now.sdr_stem.as_deref().unwrap_or("(none assigned)"),
                ));
                advanced_colour_boot_warn(now.mode, now.exemption, name, is_srgb).map(|msg| {
                    let en = advanced_colour_boot_warn_english(now.mode, now.exemption, name, is_srgb);
                    (NotifLevel::Warn, msg, en.unwrap_or_default())
                })
            }
            Some((previous_key, _)) if previous_key == *key && reset => None,
            Some((previous_key, _)) if previous_key != *key && reset_on_move => None,
            // Different SDR monitors can have different profiles without either being reassigned.
            Some((previous_key, prev)) if previous_key != *key
                && prev.mode == DisplayColorMode::Sdr && now.mode == DisplayColorMode::Sdr => None,
            Some((_, prev)) => change_notice(&prev, now, name, is_srgb),
        };
        if matches!(result.notice, Some((NotifLevel::Warn, _, _))) && now.exemption.windows_converts(now.mode) {
            result.action_key = key;
        }
        result
    }
}

fn change_notice(
    prev: &DisplayColourSnapshot, now: &DisplayColourSnapshot, name: &str, is_srgb: bool,
) -> Option<(NotifLevel, String, String)> {
    let (level, msg) = colour_settings_changed_msg(prev, now, name, is_srgb)?;
    let en = colour_settings_changed_log(prev, now, name, is_srgb).unwrap_or_default();
    Some((level, msg, en))
}

/// The watcher's idle cadence.
#[cfg(windows)]
const COLOUR_WATCH_PERIOD_MS: u64 = 2_000;

/// One low-priority background walk every two seconds or on a topology change. The
/// foreground only drains events. Keep baselines by stable display key across window moves.
#[cfg(windows)]
pub(crate) fn start_display_colour_watch() -> std::sync::mpsc::Receiver<ColourWatchEvent> {
    let (tx, rx) = std::sync::mpsc::channel::<ColourWatchEvent>();
    let spawned = std::thread::Builder::new()
        .name("falcon-colour-watch".into())
        .spawn(move || {
            unsafe {
                use windows::Win32::System::Threading::{
                    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
                };
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
            }
            let mut last = std::collections::BTreeMap::<String, (DisplayColourSnapshot, u64)>::new();
            loop {
                colour_watch_await_due_for(std::time::Duration::from_millis(COLOUR_WATCH_PERIOD_MS));
                let hints = COLOUR_POLL_HINTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if hints.is_empty() { continue; }
                let epoch = colour_baseline_epoch();
                let t0 = std::time::Instant::now();
                let paths = active_display_paths();
                for (key, hint, follow) in hints {
                    let Some(path) = colour_source(&paths, &hint) else { continue };
                    let now = display_colour_snapshot(&key, &hint, path, follow);
                    let prior = last.insert(key.clone(), (now.clone(), epoch));
                    let verdict = colour_watch_verdict(prior.as_ref().map(|p| &p.0),
                        prior.as_ref().map_or(epoch, |p| p.1), &now, epoch);
                    // Publish even a silent baseline reset if the reading changed.
                    // Settings and a later move both need the latest mode and profile.
                    let rebaseline = verdict == ColourWatchVerdict::Rebaseline;
                    if verdict == ColourWatchVerdict::Unchanged
                        || (rebaseline && prior.as_ref().is_some_and(|p| p.0 == now))
                    {
                        continue;
                    }
                    let probe_us = t0.elapsed().as_micros();
                    if tx.send(ColourWatchEvent { key, now, rebaseline, probe_us }).is_err() {
                        return;
                    }
                }
            }
        });
    if spawned.is_err() {
        log_event(
            "display colour: could not start the colour-settings watcher — a change to Windows' \
             colour settings will not be announced this session",
        );
    }
    rx
}

/// Non-Windows: a receiver whose sender is already dropped, so the tick's drain is a no-op. The
/// macOS colour-change observer lands on `macos-prototype` with the rest of the AppKit arm.
#[cfg(not(windows))]
pub(crate) fn start_display_colour_watch() -> std::sync::mpsc::Receiver<ColourWatchEvent> {
    std::sync::mpsc::channel::<ColourWatchEvent>().1
}

/// macOS (v0.9.8, issue 4b — MACOS_PORT §4a): the assigned ICC profile of the display Falcon's
/// window is on, for the custom output gamut's "auto-detect this monitor" button. The Mac analogue of
/// the Windows per-display association walk is far shorter — CoreGraphics hands the display's colour
/// space straight back, and we ask it for its raw ICC bytes:
///   `CGDisplayCopyColorSpace(id)` → `CGColorSpaceCopyICCData()` → CFData bytes.
///
/// v0.8.100 (A3 / design-sweep O30): `hint.native_id` is the window's `CGDirectDisplayID` (winit
/// `MonitorHandleExtMacOS::native_id`). It used to be `CGMainDisplayID()` unconditionally — the
/// MENU-BAR display, which on a laptop-plus-external setup is routinely not the one the window is on,
/// so the button's "this monitor" promise was false in exactly the multi-display case that motivates
/// the feature. `CGMainDisplayID()` remains the fallback when the window can't be resolved (pre-show
/// boots, a non-AppKit handle) — the same degrade the Windows arm makes.
/// (This is the CoreGraphics equivalent of NSScreen.colorSpace, minus AppKit + the main-thread
/// requirement — zero new Cargo deps, just the system frameworks linked in place, mirroring the
/// existing Win32 `#[link]` FFI.) The result is BYTES, not a path, so we persist them to an app-owned
/// `config_dir()/monitor_detected.icc` and return that path — the EXISTING `arm_custom_icc` →
/// `install_custom_icc` → `parse_display_icc` flow (and the settings persist) then work UNCHANGED.
/// Written defensively: every step returns `None` on failure and logs one falcon.log line, so the
/// caller falls back to the "Couldn't detect a monitor colour profile" toast, never a panic. Cannot be
/// executed on this Windows host — verified only by `cargo check --target aarch64-apple-darwin`.
#[cfg(target_os = "macos")]
pub(crate) fn detect_monitor_icc(hint: DisplayHint) -> Option<std::path::PathBuf> {
    use std::ffi::c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGMainDisplayID() -> u32; // CGDirectDisplayID
        fn CGDisplayCopyColorSpace(display: u32) -> *mut c_void; // CGColorSpaceRef (owned → CFRelease)
        fn CGColorSpaceCopyICCData(space: *mut c_void) -> *const c_void; // CFDataRef (owned) or null
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFDataGetLength(data: *const c_void) -> isize; // CFIndex
        fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
        fn CFRelease(cf: *const c_void);
    }
    // SAFETY: all six are stable Apple C APIs. We own every "Copy" result (release it once) and treat a
    // null colour space / ICC data as "no profile assigned" (→ None). The byte pointer is valid for the
    // CFData's lifetime, which outlives the copy into `bytes`.
    // v0.8.104 (Round-A C6/C11, the Mac arm of the same rule): the MAIN display is the right answer
    // only when no window display was resolved at all. A hint that IS resolved but carries no
    // `native_id` must refuse, exactly as the Windows legacy fallback now does — never read a
    // different panel and present it as a success. (Structurally unreachable today: macOS's
    // `window_display_hint` sets `native_id` and nothing else, so a non-empty hint always has one.
    // It is here so the two arms state the same contract rather than agreeing by accident.)
    let display = match hint.native_id {
        Some(id) => id,
        None if hint.is_empty() => unsafe { CGMainDisplayID() },
        None => {
            log_event(
                "monitor ICC (macOS): the window's display was resolved but carries no display id — \
                 refusing to substitute the main display's profile",
            );
            return None;
        }
    };
    let bytes: Vec<u8> = unsafe {
        log_event(&format!(
            "monitor ICC (macOS): reading display {display} ({})",
            if hint.native_id.is_some() { "the window's screen" } else { "no window display resolved — main display" }
        ));
        let cs = CGDisplayCopyColorSpace(display);
        if cs.is_null() {
            log_event("monitor ICC (macOS): CGDisplayCopyColorSpace returned null");
            return None;
        }
        let data = CGColorSpaceCopyICCData(cs);
        CFRelease(cs as *const c_void);
        if data.is_null() {
            log_event("monitor ICC (macOS): the display colour space carries no ICC data");
            return None;
        }
        let len = CFDataGetLength(data);
        let ptr = CFDataGetBytePtr(data);
        if len <= 0 || ptr.is_null() {
            CFRelease(data);
            log_event("monitor ICC (macOS): empty ICC data");
            return None;
        }
        let v = std::slice::from_raw_parts(ptr, len as usize).to_vec();
        CFRelease(data);
        v
    };
    // Persist to an app-owned file so the existing file-based install/parse/persist path is untouched.
    let dir = config_dir()?;
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log_event(&format!("monitor ICC (macOS): can't create the config dir ({e})"));
        return None;
    }
    // v0.8.104 (Round-A C14): the artifact name is the SHARED naming contract, so
    // `custom_icc_failure_state`s role-phrase check (which must never quote this filename back at the
    // photographer) and the writer cannot drift apart.
    // v0.8.107: …and it is PER DISPLAY now. One fixed filename meant two displays' captures
    // OVERWROTE each other — auto-detect on the built-in panel clobbered the external's captured
    // bytes, and the external's persisted entry then pointed at the built-in's profile under a name
    // that looked right. The file is keyed by that display's own stable key; the "is this Falcon's
    // own artifact?" question became a PREFIX match, so the pre-v0.8.107 file is still recognised.
    let key = live_displays()
        .into_iter()
        .find(|d| d.native_id == Some(display))
        .map(|d| d.ident.key)
        .unwrap_or_else(|| format!("cgid:{display}"));
    let path = dir.join(auto_detect_icc_name(&key));
    if let Err(e) = std::fs::write(&path, &bytes) {
        log_event(&format!("monitor ICC (macOS): can't write {} ({e})", path.display()));
        return None;
    }
    log_event(&format!("monitor ICC (macOS): captured {} bytes → {}", bytes.len(), path.display()));
    Some(path)
}

#[cfg(all(not(windows), not(target_os = "macos")))]
pub(crate) fn detect_monitor_icc(_hint: DisplayHint) -> Option<std::path::PathBuf> {
    None
}

#[cfg(test)]
#[path = "display_colour_detect_tests.rs"]
mod tests;
