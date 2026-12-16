//! The per-display colour entries in the settings: a display's identity and key (EDID serial, hardware id), which
//! entry is active, the migration of the old single values, adopting an entry when a display comes back, and the chip
//! labels, notices and log lines the colour settings show for them.
use super::*;

// ────────────────── per-display colour configuration (v0.8.107) ──────────────────

/// One display's remembered colour choice — the per-display half of v0.8.107.
///
/// THE MODEL: Falcon still installs exactly ONE output transform at a time (the falcon-color
/// single-`CUSTOM` engine, LV6, is deliberately NOT reworked). What became per-display is the
/// CONFIGURATION. When the window's ACTIVE display changes, that display's entry is looked up and
/// installed through the existing `on_set_output_gamut` chokepoint — the ICC is re-parsed from its
/// path, falcon-color's `CUSTOM_GEN` bumps, and every [`cm_bake_key`] consumer self-invalidates
/// exactly as a manual chip click does today. No new cache-key dimension, no N-profile engine.
///
/// ONLY NON-DEFAULT ENTRIES PERSIST ([`DisplayColor::is_default`]): a display left on plain sRGB
/// with no custom profile has no entry unless Auto-detect chose sRGB because Windows was
/// converting the output. Only that choice can be reconsidered after an exemption restart.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct DisplayColor {
    /// 0 sRGB / 1 Display P3 / 2 Adobe RGB / 3 Rec.2020 / 4 Custom / 5 DCI-P3 / 6 P3 gamma 2.2.
    /// The legacy scalar `output_gamut` uses the same indices.
    pub(crate) gamut: i32,
    /// Only sRGB explicitly armed by Auto-detect under Windows colour management.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) auto_srgb: bool,
    /// The monitor/display ICC this display selects while `gamut == 4` ("" = none loaded). Kept even
    /// when the entry is on a named gamut, exactly as the legacy scalar is (v0.6.0 review fix).
    pub(crate) icc_path: String,
    /// Only a profile obtained from the exempt process's DC carries a saved description.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) icc_description: String,
    /// The friendly name last seen for this key — the Settings section title, so a DISCONNECTED
    /// display still has something to be called ("DELL S2725QS (not connected)").
    pub(crate) name: String,
    /// This entry is keyed by the WEAK (resolution, position) fallback hash rather than a
    /// platform-stable id — see [`derive_display_ident`]. Flagged IN the entry so a later round can
    /// upgrade it in place instead of guessing which keys are trustworthy.
    pub(crate) weak: bool,
    /// v0.8.110 (the twins ruling, SECOND HALF): the PER-UNIT identity ([`display_unit_id`]) of the
    /// physical panel this entry was written for.
    ///
    /// v0.8.109 put the per-unit id in front of ADOPTION only. But the stored KEY is PORT-SCOPED on
    /// Windows — `monitorDevicePath`'s middle field is the PnP device instance, i.e. the adapter
    /// OUTPUT — so physically swapping two identical monitors' CABLES swaps their saved calibrations
    /// through the key itself, with no adoption involved: each panel resolves the key of the port it
    /// is now plugged into and installs the other one's profile. Adoption never runs (both keys are
    /// present in the map and in the enumeration), so the guard that was supposed to make this
    /// impossible is not even consulted.
    ///
    /// Stamped on every write; CHECKED at resolve/install time ([`display_entry_unit_conflict`]). A
    /// contradiction — stored and live both known and different — is refused: the display falls back
    /// to sRGB and its section says why, rather than judging colour through another panel's profile.
    ///
    /// `None` = a pre-v0.8.110 entry (or a display that cannot supply a per-unit id at all). It
    /// installs normally — refusing on an absent id would break every upgrading install — and is
    /// BACKFILLED on the next write.
    pub(crate) unit_id: Option<String>,
}

impl DisplayColor {
    pub(crate) fn custom_label(&self) -> String {
        if self.icc_description.is_empty() {
            entry_custom_label(&self.icc_path)
        } else {
            custom_chip_label(&self.icc_description)
        }
    }

    /// Is this the "never configured" state? Such an entry is never written to settings.json, and
    /// resetting a connected display back to it is how a section is removed (design D2).
    pub(crate) fn is_default(&self) -> bool {
        !self.auto_srgb && self.gamut == 0 && self.icc_path.is_empty()
    }

    #[cfg(windows)]
    pub(crate) fn follows_windows(&self) -> bool {
        self.gamut == 4 && !self.icc_description.is_empty()
    }
}

/// A display's STABLE identity plus the name to show for it (design spec §2).
///
/// - **Windows**: `key` = `DISPLAYCONFIG_TARGET_DEVICE_NAME.monitorDevicePath` (it encodes the EDID
///   vendor/product, so it survives slot renumbering — unlike `\\.\DISPLAYn`, a slot index — and
///   desktop rearrangement, unlike the origin); `name` = `monitorFriendlyDeviceName`.
/// - **macOS**: `key` = `CGDisplayCreateUUIDFromDisplayID`; `name` = the localized display name.
/// - **Fallback**: a hash of (resolution, position), flagged `weak`.
///
/// Distinct from [`DisplayHint`], which stays the AIMING mechanism for auto-detect (origin +
/// szDevice + CGDirectDisplayID). Identity is what persists; the hint is what a Win32/CoreGraphics
/// call is pointed at this instant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DisplayIdent {
    pub(crate) key: String,
    pub(crate) name: String,
    pub(crate) weak: bool,
}

/// The raw per-platform facts ONE display can offer, before the identity rule is applied. Split out
/// so [`derive_display_ident`] is pure and table-driven on any host (the Win32/CoreGraphics arms
/// only fill this in).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DisplayFacts {
    /// Windows `monitorDevicePath` / macOS display UUID — the platform-stable id, when readable.
    pub(crate) stable: Option<String>,
    /// Windows `monitorFriendlyDeviceName` / macOS localized name.
    pub(crate) friendly: Option<String>,
    /// Physical resolution, for the weak key and the no-name fallback title.
    pub(crate) size: Option<(u32, u32)>,
    /// Desktop position, for the weak key.
    pub(crate) origin: Option<(i32, i32)>,
}

/// FNV-1a 64. One tiny stable hash for the two places v0.8.107 needs a short, reproducible digest of
/// a string: the weak display key and the per-display auto-detect artifact filename. Deliberately
/// NOT `DefaultHasher` — `std`'s SipHash is explicitly allowed to change between releases, and both
/// consumers here are PERSISTED (a settings.json key and a file on disk), so the digest must be
/// stable across Rust versions and across the two trunks.
pub(crate) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The WEAK fallback key: a digest of (resolution, position), used only when the platform-stable id
/// is unreadable. Weak because both halves move — a resolution change or a desktop rearrangement
/// mints a new key and silently orphans the old entry. That is why every entry it produces is
/// flagged `weak: true` rather than being presented as an equal.
pub(crate) fn weak_display_key(size: (u32, u32), origin: (i32, i32)) -> String {
    format!(
        "weak:{:016x}",
        fnv1a64(format!("{}x{}@{},{}", size.0, size.1, origin.0, origin.1).as_bytes())
    )
}

/// A short, stable, filename-safe digest of a display key — used to give each display its OWN
/// auto-detect artifact (see [`auto_detect_icc_name`]). A display key can be a Windows device path
/// full of `\`/`#`/`?` characters, so it can never be a filename itself.
// Consumed by the macOS auto-detect WRITER (`auto_detect_icc_name` below), which lives on the
// `macos-prototype` trunk — the naming contract is declared on BOTH trunks so the Windows-side
// "is this Falcon's own artifact?" rule and the Mac-side writer can never drift apart, exactly as
// `AUTO_DETECT_ICC_NAME` has been since v0.8.104. Tested on both.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn display_key_hash(key: &str) -> String {
    format!("{:016x}", fnv1a64(key.as_bytes()))
}

/// The title for a display with no readable friendly name.
fn display_fallback_name(size: Option<(u32, u32)>) -> String {
    match size {
        Some((w, h)) if w > 0 && h > 0 => format!("Display {w}×{h}"),
        _ => "Display".to_string(),
    }
}

/// THE identity rule (design spec §2), pure and table-driven.
///
/// `None` means "this display cannot be identified at all" — no stable id AND no usable geometry.
/// Callers must treat that as UNKNOWN and fall back to the single-display behaviour rather than
/// inventing a key, because an invented key would persist a configuration under an identity that
/// can never be matched again (and would collide with every other unidentifiable display).
pub(crate) fn derive_display_ident(f: &DisplayFacts) -> Option<DisplayIdent> {
    let name = f
        .friendly
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| display_fallback_name(f.size));
    if let Some(k) = f.stable.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        return Some(DisplayIdent { key: k.to_string(), name, weak: false });
    }
    match (f.size, f.origin) {
        (Some(sz), Some(or)) if sz.0 > 0 && sz.1 > 0 => {
            Some(DisplayIdent { key: weak_display_key(sz, or), name, weak: true })
        }
        _ => None,
    }
}

/// ONE live display, as the running process currently sees it: its identity plus everything a
/// [`DisplayHint`] needs to be AIMED at it. The Settings card's per-section "Auto-detect this
/// monitor" builds its hint from the SECTION's own entry here — not from the window position — so a
/// non-active section detects the display it is actually about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveDisplay {
    pub(crate) ident: DisplayIdent,
    /// Windows: the GDI device name (`\\.\DISPLAY2`) — the exact key `pick_modern_source` matches.
    pub(crate) device: Option<String>,
    pub(crate) origin: Option<(i32, i32)>,
    /// macOS: `CGDirectDisplayID`.
    pub(crate) native_id: Option<u32>,
    /// v0.8.109 (V16): every stable key this ONE row OWNS. For an ordinary display that is just its
    /// own key; for a Win+P **Duplicate** group it is every clone member's `monitorDevicePath` —
    /// the group is one configurable surface, so all of its members' keys belong to it.
    ///
    /// Without this, the member the group is NOT keyed on rendered as a faded "(not connected)" row
    /// for a monitor that is plugged in and mirroring, and adoption saw its entry as an orphan.
    pub(crate) group_paths: Vec<String>,
}

impl LiveDisplay {
    /// The aiming hint for THIS display (auto-detect, per section).
    pub(crate) fn hint(&self) -> DisplayHint {
        DisplayHint { origin: self.origin, device: self.device.clone(), native_id: self.native_id }
    }

    /// v0.8.109 (V16): is `key` this live row's — its own, or a clone member's? THE membership test
    /// every "is this configured display plugged in?" question must ask, so a mirrored panel is
    /// never described as disconnected and its entry is never treated as an orphan.
    pub(crate) fn owns(&self, key: &str) -> bool {
        self.ident.key == key || self.group_paths.iter().any(|p| p == key)
    }
}

/// v0.8.109 (V16): is `key` owned by ANY live row (its own key, or a clone-group member's)?
pub(crate) fn live_owns(live: &[LiveDisplay], key: &str) -> bool {
    live.iter().any(|d| d.owns(key))
}

/// v0.8.111: is the card section keyed `key` the ACTIVE display's section — the question the two
/// colour handlers (`apply_picked_icc`, `on_set_display_gamut`) must answer the SAME way the
/// composer does?
///
/// `rebuild_display_sections` decides a row is active with [`LiveDisplay::owns`] (v0.8.110), but the
/// handlers still compared the section key to the active identity's key EXACTLY. Those two answers
/// diverge on one shape: a Win+P clone GROUP whose active identity holds a different member's key
/// from the one the group is keyed on — a stale active carried across a re-enumeration that re-keyed
/// the group. The composer then paints the row as "This display" while the click on it edits config
/// only, so the chip moves and the screen's colour does not.
///
/// Asked as "the section key and the active key belong to the SAME live row", which is a strict
/// SUPERSET of the old test: the exact match is still true (short-circuited first, so the answer
/// does not depend on the enumeration being present), and only the clone-group case is added.
/// An empty key is the synthesized single-display section — always active, as both handlers had it.
pub(crate) fn is_active_section(live: &[LiveDisplay], active_key: Option<&str>, key: &str) -> bool {
    if key.is_empty() {
        return true;
    }
    let Some(a) = active_key else { return false };
    a == key || live.iter().any(|d| d.owns(key) && d.owns(a))
}

/// v0.8.109 (V16): a Win+P **Duplicate** group keeps applying the configuration the user already
/// made. `live_displays` keys a group on whichever target `QueryDisplayConfig` happened to list
/// first — nothing the user chose — so a photographer who configured BOTH displays while extended
/// and then pressed Win+P got whichever panel the path order picked, and his other choice silently
/// stopped applying. If exactly one member of the group is already CONFIGURED, that member's path is
/// the group's key.
///
/// Runs on the enumeration before anything consumes it. A group whose own key is already configured
/// is left alone (it is already the established one); 2+ configured members are ambiguous, and
/// ambiguity is never guessed — the walk's own order stands.
pub(crate) fn prefer_configured_group_keys(
    live: &mut [LiveDisplay],
    colors: &BTreeMap<String, DisplayColor>,
) {
    for d in live.iter_mut() {
        if d.group_paths.len() < 2 || colors.contains_key(&d.ident.key) {
            continue;
        }
        let mut cands = d.group_paths.iter().filter(|p| colors.contains_key(*p));
        let (Some(pick), None) = (cands.next(), cands.next()) else { continue };
        d.ident.key = pick.clone();
    }
}

/// The effective colour configuration for a display key — the pure lookup the active-display switch
/// is built on. An unconfigured display (no entry, or no identity at all) runs sRGB with no profile,
/// which is exactly the fresh-install default (design sub-decision c).
pub(crate) fn resolve_active_entry(
    map: &BTreeMap<String, DisplayColor>,
    key: Option<&str>,
) -> DisplayColor {
    key.and_then(|k| map.get(k)).cloned().unwrap_or_default()
}

/// v0.8.107 THE MIGRATION (design sub-decision d), pure so both orders are one test.
///
/// The legacy scalars (`output_gamut` + `custom_icc_path`) stay live as a MIRROR of the active
/// display's config — which buys a zero-risk downgrade path AND this migration for free: the first
/// boot on the new build finds scalars but no map, and assigns the scalar config to the display the
/// window resolved at first post-show resolution.
///
/// Returns the entry to INSERT, or `None` when nothing should be written:
///   * the map is NOT EMPTY — it has already been adopted, so it is authoritative from then on and
///     a re-migration would write the scalar mirror onto a display that never asked for it;
///   * the scalars are the plain default (sRGB, no profile) — nothing to remember, and writing it
///     would break the "only non-default entries persist" rule on the very first boot.
///
/// v0.8.108 (audit A1 — the RED): the gate used to be `map.contains_key(&ident.key)`, which is a
/// per-DISPLAY test, not a one-time upgrade gate. Every launch, the first display the window landed
/// on that had no entry was given the legacy scalars — i.e. the mirror of whichever display was
/// active when the app last quit. Undock a laptop configured against a calibrated Dell, launch on
/// the laptop panel, and that panel was permanently judged through the Dell's monitor profile, on
/// disk. The same physical move made MID-SESSION resolved to sRGB, correctly — one situation, two
/// opposite answers. The real gate is the PERSISTED marker ([`display_migration_due`]); this
/// map-emptiness test is its second belt, and it is the shape the pure rows pin.
pub(crate) fn migrate_legacy_scalars(
    map: &BTreeMap<String, DisplayColor>,
    ident: &DisplayIdent,
    legacy_gamut: i32,
    legacy_path: &str,
    // v0.8.110: the live per-unit identity of the display being migrated ONTO, passed in so this
    // rule stays pure (the Windows read behind `display_unit_id` is a registry lookup).
    unit_id: Option<String>,
) -> Option<DisplayColor> {
    if !map.is_empty() {
        return None;
    }
    let e = DisplayColor {
        gamut: falcon_color::Gamut::from_i32(legacy_gamut).to_i32(),
        icc_path: legacy_path.to_string(),
        auto_srgb: false,
        icc_description: String::new(),
        name: ident.name.clone(),
        weak: ident.weak,
        unit_id,
    };
    (!e.is_default()).then_some(e)
}

/// v0.8.110 (the twins ruling, SECOND HALF): does a STORED entry contradict the panel that is
/// actually on its key right now?
///
/// The v0.8.109 ruling put [`display_unit_id`] in front of adoption, which closed the re-key door.
/// It left the KEY door wide open: a Windows display key is port-scoped (the PnP device instance
/// names the adapter output), so unplugging two identical monitors and swapping their CABLES gives
/// each panel the other's key — and therefore the other's calibration — with adoption never
/// consulted, because both keys are present in both the map and the enumeration.
///
/// TRUE only when BOTH sides are known and they DISAGREE. Everything else installs:
///   * stored `None` — a pre-v0.8.110 entry. Refusing here would drop every upgrading install's
///     calibration on the first launch; it installs and is backfilled on the next write.
///   * live `None` — this platform/panel cannot supply a per-unit id (a monitor whose EDID carries
///     no serial, a registry read that failed). "Not proven the same" is not "proven different", and
///     the twins ruling's whole shape is that Falcon never acts on a guess in either direction.
pub(crate) fn display_entry_unit_conflict(stored: Option<&str>, live: Option<&str>) -> bool {
    matches!((stored, live), (Some(s), Some(l)) if s != l)
}

/// v0.8.108 (audit A1): is the ONE-TIME legacy migration still owed?
///
/// `migrated` is the PERSISTED marker (`Settings::display_colors_migrated`) — this codebase's own
/// one-time-upgrade idiom (`info_open_v2` / `migrate_info_panel`, `panels_migrated`). Map-emptiness
/// alone is deliberately NOT the gate: a user who presses Remove on every remembered display would
/// re-arm the migration, and the next launch would write the last-active display's gamut + ICC onto
/// whatever screen the window happened to come up on. Both must agree, so a pre-v0.8.107 file (no
/// marker, no map) migrates exactly once and nothing else ever does.
pub(crate) fn display_migration_due(migrated: bool, map: &BTreeMap<String, DisplayColor>) -> bool {
    !migrated && map.is_empty()
}

/// v0.8.107: which gamut index the settings FILE records — the boot-failure HOLD when one is armed,
/// else the live session's index. Lifted out of [`build_settings`] so the per-display migration
/// reads the same number the writer persists: a migration that read the live sRGB FALLBACK instead
/// of the held Custom selection would silently downgrade the very entry it is creating.
pub(crate) fn persisted_output_gamut(hold: i32, live: i32) -> i32 {
    match hold {
        h @ 0..=6 => h,
        _ => live,
    }
}

/// v0.8.107: the boot-failure "hold the Custom selection" latch, made PER-ENTRY.
///
/// v0.8.100's latch was a single boot-scoped int — one display, one failure, one session. With a
/// per-display map the same question is asked again on EVERY active-display switch, so the latch is
/// DERIVED from the entry being switched to rather than stored once at boot: the entry is now the
/// durable record of the user's choice, and this is the single extra bit the legacy scalar mirror
/// needs on top of it (persist 4 while this session renders the sRGB fallback). Storing a second
/// copy per key would only give the two records a way to disagree.
pub(crate) fn entry_hold_gamut(entry_gamut: i32, install_ok: bool) -> i32 {
    if entry_gamut == 4 && !install_ok {
        4
    } else {
        -1
    }
}

/// The Settings card's per-section STATE CHIP text ("sRGB" / "Display P3" / "Custom: <label>").
/// Keep the compact Rec.2020 spelling in existing headers and the loaded profile's name for Custom.
pub(crate) fn gamut_chip_label(gamut: i32, custom_label: &str) -> String {
    use falcon_color::Gamut;
    match Gamut::from_i32(gamut) {
        Gamut::Rec2020 => "Rec.2020".to_string(),
        Gamut::Custom => custom_label.to_string(),
        named => named.label().to_string(),
    }
}

/// v0.8.107 (owner ruling D1/D2), amended v0.8.108: ONE section's header line.
///
/// The ACTIVE display's section, while it is OPEN, shows its name alone — its complete section is
/// expanded right below it, so repeating the setting in the header would be saying the same thing
/// twice in one card. Every other row is a compact collapsed line that has to carry its whole state
/// on one line, so it reads "<name> — <its colour setting>" (the owner's example: "DELL S2725QS —
/// Custom: Dell_S2725QS_Native_v2").
///
/// v0.8.108 (owner ruling, audit): …and that now includes the ACTIVE row when the user COLLAPSES
/// it. The active section is genuinely collapsible from v0.8.108 on, and a collapsed row that did
/// not say what it was set to would be the only row in the card that hides its own state.
///
/// v0.8.108 (audit A10/A14): the "(not connected)" marker is NO LONGER part of this string. It used
/// to be appended to the tail of the one elided, stretch-1 Text in a 30 px row — so on the 260 px
/// header, for exactly the configured display D2 exists for, the words that state the disconnection
/// were the FIRST thing truncated. The card renders the marker as its own non-eliding sibling now
/// (the "(this screen)" shape); only the name/setting portion can elide.
pub(crate) fn display_section_head(name: &str, chip: &str, active: bool, expanded: bool) -> String {
    let name = if name.trim().is_empty() { i18n::tr("Display") } else { name.trim() };
    if active && expanded {
        return name.to_string();
    }
    tr_format!("{name} — {setting}", name = name, setting = chip)
}

/// v0.8.108 (audit A6 / owner ruling): the section title for one SOURCE that is driving more than
/// one panel — Win+P "Duplicate", or a macOS mirror set.
///
/// Falcon installs exactly ONE colour configuration for that surface (the clone members share a
/// source mode, and the OS profile auto-detect reads the SOURCE), so the card shows ONE row. The row
/// then has to name every screen it is about, or the second monitor simply vanishes from Settings —
/// which is worse than the N-independently-configurable-sections lie it replaces, where only the
/// arbitrary first one could ever be installed.
// v0.8.109 (V21): DECLARED ON BOTH TRUNKS, used by the WINDOWS source-grouping walk only. The
// macOS arm has no equivalent grouping — a CoreGraphics mirror set would need
// `CGDisplayIsInMirrorSet`/`CGDisplayMirrorsDisplay`, which this series deliberately has not added —
// so a non-test `cargo check --target aarch64-apple-darwin` sees this as dead. Same cross-trunk
// convention `display_key_hash` above carries, and for the same reason: the composer's RULE
// (distinct names, trimmed, "(mirrored)" only for 2+) is one shared contract with one shared test,
// so the two trunks can never drift apart on what a mirrored surface is called. It is compiled where
// it is used: on Windows and in the tests.
#[cfg(any(windows, test))]
pub(crate) fn clone_group_name(names: &[String]) -> String {
    let mut real: Vec<&str> = Vec::new();
    for n in names {
        let n = n.trim();
        if !n.is_empty() && !real.contains(&n) {
            real.push(n);
        }
    }
    match real.len() {
        0 => String::new(),
        1 => real[0].to_string(),
        _ => format!("{} (mirrored)", real.join(" + ")),
    }
}

/// v0.8.108 (audit A3/A5 — the Mac RED): within ONE enumeration pass, two PHYSICALLY DISTINCT
/// displays must never derive the same key.
///
/// The macOS arm derives `cg:{vendor}-{model}-{serial}`, and EDID serials are commonly 0 (or a
/// per-MODEL constant), so two units of the same monitor mint a byte-identical key that
/// [`derive_display_ident`] then reports as `weak: false`. `live_displays` used to `continue` past
/// the second one under a "a mirrored set lists the same panel twice" dedup — silently dropping a
/// real, plugged-in panel from the enumeration, which is what turns a key collision into a card
/// listing the screen you are looking at as "(not connected)", with a Remove pill that refuses.
///
/// THE RULE: every member of a duplicate group gets a stable CONNECTION discriminator — the
/// display's desktop origin (`CGDisplayBounds` / the Win32 source mode's position), i.e. where that
/// panel sits in the arrangement — and is flagged `weak`, because the key now embeds geometry a
/// rearrangement moves. A member with no usable origin cannot be told apart at all, so it is
/// flagged `weak` and left for the caller's final dedup rather than given a key that claims more
/// than is known. Pure and index-parallel with `facts`, so both platform arms share one rule and it
/// is table-testable on either host.
///
/// v0.8.109 (V15 — the RED, and the owner's TWINS ruling): the discriminated key now carries a
/// `twin:` PREFIX, and that prefix means SESSION-ONLY ([`is_session_only_key`]). The bare `@x,y`
/// form was a persistable key made of an ARRANGEMENT: two units of the same model have the same
/// panel size by construction, so dragging one past the other in the OS display arrangement
/// exchanged their origins EXACTLY — and therefore their keys — and each panel silently installed
/// and then re-saved the OTHER one's calibration. Adoption could not rescue it either (both keys
/// already existed in the map, so both were skipped as "already has its own entry").
///
/// A positional key for interchangeable panels cannot honestly persist, so it no longer does: a
/// `twin:` entry is live for the session, tracked by the legacy scalar mirror exactly like any other
/// active display, excluded from `display_colors` at save time and from adoption in both directions
/// — and the expanded section says so in one muted line ("This display can't be uniquely identified
/// — settings apply this session only.", mount-gated on `DisplaySection::session-only`). The outcome
/// of a rearrangement is an unconfigured screen, which is recoverable, instead of the sibling's
/// profile written to disk.
pub(crate) fn disambiguate_display_keys(idents: &mut [DisplayIdent], facts: &[DisplayFacts]) {
    if idents.len() < 2 {
        return;
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for i in idents.iter() {
        *counts.entry(i.key.clone()).or_insert(0) += 1;
    }
    if counts.values().all(|n| *n < 2) {
        return;
    }
    for (idx, id) in idents.iter_mut().enumerate() {
        if counts.get(&id.key).copied().unwrap_or(0) < 2 {
            continue;
        }
        id.weak = true;
        if let Some((x, y)) = facts.get(idx).and_then(|f| f.origin) {
            id.key = format!("{TWIN_PREFIX}{}@{x},{y}", id.key);
        }
    }
}

/// v0.8.109 (the TWINS ruling): the prefix that marks a key as positional-and-therefore-temporary.
pub(crate) const TWIN_PREFIX: &str = "twin:";

/// v0.8.109 (the TWINS ruling): is this key SESSION-ONLY — never written to `display_colors`, never
/// an adoption source or target?
///
/// True exactly for the keys [`disambiguate_display_keys`] mints for a serial-less twin group. Every
/// other key describes ONE panel by something that does not move, so it persists.
pub(crate) fn is_session_only_key(key: &str) -> bool {
    key.starts_with(TWIN_PREFIX)
}

/// v0.8.108 (audit A16 / owner ruling 10): how many rows the Settings colour card will hold, by the
/// same rules `display_colour.rs::rebuild_display_sections` composes them with — the connected displays, plus
/// the configured-but-disconnected ones, plus the synthesized fallback row when the active identity
/// is not in the enumeration.
///
/// Exists so the copy decisions that depend on "is this a multi-display card?" (the display name in
/// the failure sentence; the section header chrome) can be made BEFORE the model is rebuilt, without
/// either surface guessing. Pinned against the real composer's row count in the rig (v0.8.109 —
/// v0.8.108 claimed that pin and did not have it; `the_display_sections_open_independently_with_the_active_one_first`
/// now compares this number to `get_display_sections().row_count()` for every shape it builds).
///
/// v0.8.109 (V16): "is this configured display plugged in?" is asked with [`LiveDisplay::owns`], so a
/// clone member counts as connected — the composer's own third loop uses the same rule.
pub(crate) fn display_section_count(
    live: &[LiveDisplay],
    colors: &BTreeMap<String, DisplayColor>,
    active_key: Option<&str>,
) -> usize {
    let disconnected = colors.keys().filter(|k| !live_owns(live, k)).count();
    // v0.8.110: …and so is "is the ACTIVE display one of the live rows?". Asking it with an EXACT
    // key match let a clone member orphan the active row: the composer then synthesized a second,
    // phantom "This display" section beside the real mirrored row, and the counter agreed with it.
    let active_is_live = active_key.is_some_and(|k| live_owns(live, k));
    live.len() + disconnected + usize::from(!active_is_live)
}

/// v0.8.109 (V8): the per-section "Auto-detect …" pill label, LENGTH-GATED in Rust.
///
/// The pill's inner `Text` has no elide and no max width, so its label IS the pill's minimum width,
/// inside a 296 px card that must also fit the "Recommended" marker beside it. v0.8.108 fed it an
/// unbounded Rust-composed monitor name — including the clone-group names the same wave introduced
/// ("DELL S2725QS + BenQ PD2700U (mirrored)", 37 chars) — and the row overflowed a Flickable whose
/// viewport width is pinned to its own width, so the surplus was CLIPPED, not scrollable.
///
/// The house pattern for this exact problem is a Rust-computed gate (`custom_gamut_label_is_long`,
/// v0.8.76) because Slint cannot measure text. Same answer here: a name that would push the label
/// past the width the pinned active string already proves fits falls back to a fixed, honest form.
/// Counted in chars, not bytes, so a unicode monitor name cannot skew it.
///
/// The ACTIVE/single case keeps the v0.8.106 string VERBATIM — it is the pinned copy.
///
/// Language packs: the budget is counted on the label as shown, and `fit_text` (Settings →
/// Developer → Widen controls to fit text) skips it, so a translator sees the whole name. Off keeps
/// the English-tuned cut-off exactly.
pub(crate) fn auto_detect_label(name: &str, active: bool, fit_text: bool) -> String {
    if active {
        return i18n::tr("Auto-detect this monitor").to_string();
    }
    let n = name.trim();
    let full = tr_format!("Auto-detect {name}", name = n);
    if n.is_empty() || (!fit_text && full.chars().count() > AUTO_DETECT_LABEL_MAX) {
        // Not "this monitor": that string is the ACTIVE section's, and a non-active section is
        // deliberately never allowed to claim it (v0.8.108's whole reason for naming the display).
        return i18n::tr("Auto-detect this display").to_string();
    }
    full
}

/// The width budget [`auto_detect_label`] spends, in chars. 24 = "Auto-detect this monitor", the
/// label v0.8.106 shipped beside "Recommended" in this exact row, so a label at the cap is proven to
/// fit; the fallback "Auto-detect this display" is the same 24. A 12-char monitor name (the owner's
/// "DELL S2725QS") lands exactly on it.
const AUTO_DETECT_LABEL_MAX: usize = 24;

/// v0.8.109 (V5): the DEGRADED-resolve decision — an enumeration that answered nothing — lifted out
/// of the tick so all three of its rules are one testable answer instead of three inline `if`s.
///
/// * `rearm` — give the bounded retry a fresh window, but ONLY when the previous one is spent. Every
///   degraded resolve is a NEW event (a move settle, a `WM_DISPLAYCHANGE`) and deserves its own 60
///   ticks; v0.8.108 tucked the re-arm inside the once-per-episode latch, so once the first window
///   was spent the stale list stood until the user happened to move the window. Re-arming on every
///   tick instead would be a `QueryDisplayConfig` loop at 60 Hz forever, which is the thing the
///   bounded shape exists to prevent — hence "only when spent".
/// * `log` — once per episode. The latch clears on the next SUCCESSFUL enumeration.
/// * `rebuild` — skip the card rebuild entirely when there is no last-good list to rebuild FROM.
///   With an empty list the composer renders every configured display as "(not connected)" and
///   synthesizes a "This display" row on top — the exact card lie the no-op rule exists to prevent,
///   reached at boot, where the last-good list is empty by construction. Leaving the previous model
///   in place is the same "keep everything as it is" answer the install already gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DegradedPlan {
    pub(crate) rearm: bool,
    pub(crate) log: bool,
    pub(crate) rebuild: bool,
}

pub(crate) fn degraded_resolve_plan(
    already_degraded: bool,
    tries_left: u32,
    last_good_empty: bool,
) -> DegradedPlan {
    DegradedPlan {
        rearm: tries_left == 0,
        log: !already_degraded,
        rebuild: !last_good_empty,
    }
}

/// v0.8.108 (audit A17): why per-section Auto-detect refuses inside a DISCONNECTED section.
///
/// The refusal used to share the genuine "this screen has no profile assigned" sentence, which says
/// Falcon looked at that display and found nothing — when the truth is that there is nothing to
/// look at. Two different facts deserve two different sentences.
/// v0.8.109 (V9): …and it is said ONLY about a display that is genuinely absent from the
/// enumeration. See [`display_not_readable_warn`] for the other half.
///
/// Language packs (round 2): a nameless display is its own whole sentence, here and in the four
/// composers below, so no pack has to fit "That display" into a sentence built for a name.
pub(crate) fn display_not_connected_warn(name: &str) -> String {
    if name.trim().is_empty() {
        return i18n::tr("That display isn't connected — plug it in to read its profile").to_string();
    }
    tr_format!("{name} isn't connected — plug it in to read its profile", name = name.trim())
}

/// v0.8.109 (V9): the THIRD honest sentence — the display IS in the enumeration, but its row carries
/// no aiming hint (on Windows `DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME` failed, or the path's
/// source mode was missing), so auto-detect cannot be pointed at it.
///
/// v0.8.108 gated the refusal on hint-emptiness alone and spent the "isn't connected" sentence on
/// it, which can state a specific falsehood about a plugged-in screen — including the ACTIVE one,
/// the screen the user is looking at. Two different facts, two different sentences; in BOTH cases
/// `detect_monitor_icc` is never called, because an empty hint means "read the primary" and
/// substituting another panel's profile is the harm v0.8.104/v0.8.105 closed.
pub(crate) fn display_not_readable_warn(name: &str) -> String {
    if name.trim().is_empty() {
        return i18n::tr("Falcon couldn't read That display's connection — try Load profile… instead").to_string();
    }
    tr_format!("Falcon couldn't read {name}'s connection — try Load profile… instead", name = name.trim())
}

/// v0.8.109 (V7): why FORGET refuses a display that is plugged in. The card mount-gates Remove to
/// `!connected`, but the confirm popup lives OUTSIDE the section and the model is rebuilt from the
/// tick on any topology change — so the display can be re-plugged while the modal is up. Removing a
/// connected display's entry is a colour decision, not a bookkeeping one, and the card says which
/// control makes it.
pub(crate) fn display_forget_refusal_warn(name: &str) -> String {
    if name.trim().is_empty() {
        return i18n::tr("That display is connected again — set it back to sRGB to clear its saved colour setting")
            .to_string();
    }
    tr_format!(
        "{name} is connected again — set it back to sRGB to clear its saved colour setting",
        name = name.trim()
    )
}

/// Strip the v0.8.108 CONNECTION discriminator (`@x,y`) [`disambiguate_display_keys`] appends, and
/// nothing else — a trailing `@` followed by two integers. Kept narrow on purpose: a Windows device
/// path is `#`/`&`/`{}` punctuation and must survive this untouched.
fn strip_connection_disc(key: &str) -> &str {
    let int = |s: &str| {
        let d = s.strip_prefix('-').unwrap_or(s);
        !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())
    };
    match key.rsplit_once('@') {
        Some((head, tail)) => match tail.split_once(',') {
            Some((x, y)) if int(x) && int(y) => head,
            _ => key,
        },
        None => key,
    }
}

/// v0.8.108 (owner ruling 18): the HARDWARE half of a stable display key — the EDID-derived
/// vendor/product identity, with everything that describes the CONNECTION stripped off.
///
/// Windows' `monitorDevicePath` is `\\?\DISPLAY#<EDID id>#<device-instance>#{class GUID}`, and the
/// middle field embeds the CONNECTOR's device-instance UID. A photographer who plugs the same
/// external display into a different port next session therefore gets a brand-new key, and his
/// calibrated entry is orphaned into a stale "(not connected)" row. macOS keys are
/// `cg:{vendor}-{model}-{serial}` (plus `-b` for the built-in panel), where the serial is the part a
/// re-enumeration can move.
///
/// `None` for a key with no hardware half at all — the `weak:` geometry hash, and (v0.8.109) the
/// `twin:` session-only key — which is exactly the case adoption must never guess at.
///
/// v0.8.109 (V1 — the RED): this is the MODEL half and nothing more. On Windows it is the PnP
/// vendor + product code (EDID bytes 8..12), on macOS the CoreGraphics vendor/model pair — and
/// **two units of the same monitor produce the same string on both platforms**. It is therefore not
/// an identity a configuration may be moved on; [`display_unit_id`] is, and adoption uses that.
pub(crate) fn display_hardware_id(key: &str) -> Option<String> {
    let key = strip_connection_disc(key.trim());
    if key.starts_with("weak:") || is_session_only_key(key) {
        return None;
    }
    if let Some(rest) = key.strip_prefix("cg:") {
        let mut it = rest.split('-');
        let vendor = it.next().filter(|s| !s.is_empty())?;
        let model = it.next().filter(|s| !s.is_empty())?;
        return Some(format!("cg:{vendor}-{model}"));
    }
    let at = key.to_ascii_uppercase().find("DISPLAY#")?;
    let tail = &key[at + "DISPLAY#".len()..];
    let edid = tail.split('#').next().unwrap_or("").trim();
    (!edid.is_empty()).then(|| format!("edid:{}", edid.to_ascii_uppercase()))
}

/// v0.8.109 (V1 — the RED): the Windows `monitorDevicePath`'s two PnP fields, `(hardware id,
/// device instance)` — e.g. `("DELA1D5", "5&1a2b3c4d&0&UID4353")` out of
/// `\\?\DISPLAY#DELA1D5#5&1a2b3c4d&0&UID4353#{e6f07b5f-…}`. Together they are the registry path of
/// the PnP node the OS caches that monitor's EDID under. PURE: only the registry read itself touches the
/// system.
// Windows only: its one user is `display_edid_serial_from_registry` (macOS carries its per-unit serial in the
// key itself).
#[cfg(windows)]
pub(crate) fn display_path_instance(key: &str) -> Option<(String, String)> {
    let key = key.trim();
    let at = key.to_ascii_uppercase().find("DISPLAY#")?;
    let mut it = key[at + "DISPLAY#".len()..].split('#');
    let hwid = it.next().map(str::trim).filter(|s| !s.is_empty())?;
    let inst = it.next().map(str::trim).filter(|s| !s.is_empty())?;
    Some((hwid.to_string(), inst.to_string()))
}

/// v0.8.109 (V1 — the RED): the PER-UNIT serial out of a raw EDID block. PURE.
///
/// Two places carry it, and a panel may fill in either, both, or neither:
///   * bytes 12..16 — the little-endian 32-bit serial NUMBER. Very commonly 0.
///   * a 0xFF DESCRIPTOR (one of the four 18-byte descriptors at 54/72/90/108) — the human-readable
///     serial STRING, 0x0A-terminated and space-padded.
///
/// `None` when the block carries neither, which is the honest "this panel does not identify itself"
/// answer and the input to the twins ruling: a model-only identity never adopts and is never adopted.
// Windows only, as `display_path_instance` above.
#[cfg(windows)]
pub(crate) fn edid_serial(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 {
        return None;
    }
    let mut text: Option<String> = None;
    for off in [54usize, 72, 90, 108] {
        let d = &edid[off..off + 18];
        if d[0] == 0 && d[1] == 0 && d[2] == 0 && d[3] == 0xFF {
            let s: String = d[5..18]
                .iter()
                .take_while(|c| **c != 0x0A)
                .filter(|c| (0x20..0x7F).contains(*c))
                .map(|c| *c as char)
                .collect();
            let s = s.trim().to_string();
            if !s.is_empty() {
                text = Some(s);
            }
        }
    }
    let num = u32::from_le_bytes([edid[12], edid[13], edid[14], edid[15]]);
    match (num, text) {
        (0, None) => None,
        (0, Some(t)) => Some(t),
        (n, None) => Some(format!("{n:08x}")),
        (n, Some(t)) => Some(format!("{n:08x}/{t}")),
    }
}

/// v0.8.109 (V1 — the RED): the PER-UNIT serial for a stable display key, or `None` when this
/// platform/key cannot supply one.
///
/// **Windows** reads the EDID the PnP subsystem cached for that device instance:
/// `HKLM\SYSTEM\CurrentControlSet\Enum\DISPLAY\<hwid>\<instance>\Device Parameters\EDID`. The
/// instance comes out of the key itself, so this answers for a DISCONNECTED display too — Windows
/// keeps the node for every monitor that has ever been attached to that connector, which is exactly
/// what adoption needs: the orphan entry's own key names the port its monitor used to sit on.
///
/// **macOS** keys already carry it: `cg:{vendor}-{model}-{serial}` from `CGDisplaySerialNumber`. An
/// all-zero serial (the common case, and the reason twins collide at all) is NOT a serial.
///
/// A `weak:`/`twin:` key has no hardware half at all, so it has no unit half either.
pub(crate) fn display_unit_serial(key: &str) -> Option<String> {
    let key = strip_connection_disc(key.trim());
    if key.starts_with("weak:") || is_session_only_key(key) {
        return None;
    }
    if let Some(rest) = key.strip_prefix("cg:") {
        // cg:{vendor}-{model}-{serial}[-b] — the third field, when it is not all zeros.
        let sn = rest.split('-').nth(2)?;
        let sn = sn.trim();
        if sn.is_empty() || sn.chars().all(|c| c == '0') {
            return None;
        }
        return Some(sn.to_ascii_lowercase());
    }
    display_edid_serial_from_registry(key)
}

/// The platform read behind [`display_unit_serial`]. Windows only; everywhere else a Windows device
/// path is a string from another machine's settings file, and inventing a serial for it would be the
/// guess this whole ruling exists to refuse.
#[cfg(windows)]
fn display_edid_serial_from_registry(key: &str) -> Option<String> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;
    let (hwid, inst) = display_path_instance(key)?;
    let path = format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{hwid}\{inst}\Device Parameters");
    let k = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(path, KEY_READ).ok()?;
    let raw = k.get_raw_value("EDID").ok()?;
    edid_serial(&raw.bytes)
}

#[cfg(not(windows))]
fn display_edid_serial_from_registry(_key: &str) -> Option<String> {
    None
}

/// v0.8.109 (V1 — the RED / the owner's TWINS ruling): the identity a configuration may be MOVED on
/// — model **plus** the per-unit serial. `None` means MODEL-ONLY: this key names a kind of monitor,
/// not a monitor.
///
/// v0.8.108's adoption matched on [`display_hardware_id`] and defended itself with an
/// exactly-one-orphan guard, but that guard counts orphan ENTRIES, not physical panels. The
/// reachable, undefended case was the symmetric one — two identical monitors, only ONE configured:
/// the unconfigured twin matched the model id, found exactly one orphan, and adopted the other
/// panel's gamut + ICC. Worse, the re-key is a MOVE, so the calibrated monitor's own entry was
/// destroyed in the process.
///
/// With a real per-unit half, the exactly-one-orphan guard is finally the guard it claimed to be: a
/// match means the SAME PHYSICAL PANEL, so the re-key is provably a port change rather than a guess.
/// Without one, nothing moves at all and the stale row stays honest.
pub(crate) fn display_unit_id(key: &str) -> Option<String> {
    let model = display_hardware_id(key)?;
    let sn = display_unit_serial(key)?;
    Some(format!("{model}#sn:{sn}"))
}

/// v0.8.108 (owner ruling 18): which orphaned entries a freshly enumerated display should ADOPT.
///
/// Returns the `(old key, new key)` re-keys to perform. A display that turns up with no entry of its
/// own, but whose HARDWARE identity matches EXACTLY ONE configured-but-disconnected entry, is the
/// same monitor on a different port — so it takes its own configuration back instead of dropping to
/// sRGB beside a stale row that can never be reconnected.
///
/// AMBIGUITY IS NEVER GUESSED. Zero matches ⇒ an unknown display, sRGB, no write. TWO OR MORE ⇒
/// nothing moves at all: carrying a calibration onto the wrong one of two identical monitors is the
/// precise harm this identity schema exists to prevent, and a wrong answer here is persisted. A
/// CONNECTED entry is never a candidate (its own display is plugged in, so it is not an orphan — and
/// v0.8.109 asks that with [`LiveDisplay::owns`], so a clone member is not an orphan either), and
/// no orphan is adopted twice in one pass.
///
/// v0.8.109 (V1 / the owner's TWINS ruling): the identity matched on is the PER-UNIT one
/// ([`display_unit_id`]) on BOTH sides. A MODEL-ONLY id never adopts and is never adopted — the
/// refusals are returned so the caller can say so once rather than move a calibration on a guess.
/// The resolver is injected so the RULE stays pure and table-testable while the platform read (a
/// registry lookup on Windows) lives at the edge; production passes [`display_unit_id`].
/// v0.8.110 (V?/item 5): WHY one adoption was refused. v0.8.109 collapsed every refusal into a
/// single sentence — "neither side carries a per-unit serial" — which is simply FALSE for the case
/// where both sides carry one and they DIFFER: that is two physically different monitors of the same
/// model, the most informative answer the log can give, reported as an absence of information.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdoptRefusal {
    /// The LIVE display has no readable per-unit serial (a model-only EDID, or the read failed).
    ModelOnlyLive,
    /// The live display has one; the remembered entry waiting for it does not.
    ModelOnlyOrphan,
    /// BOTH sides carry a per-unit serial and they differ — two different panels of one model.
    DifferentUnit,
    /// The residual arm of the exactly-one-candidate test: 2+ remembered entries carry the SAME
    /// per-unit serial (the same monitor configured under two old ports, both nodes still cached).
    /// The panel is not in doubt, but WHICH of its stale entries to take is — and that is a colour
    /// choice, so it is not guessed either.
    SameUnitTwice,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AdoptionPlan {
    /// The `(old key, new key)` re-keys to perform.
    pub(crate) moves: Vec<(String, String)>,
    /// Live keys that had a same-MODEL orphan waiting but could not be PROVEN to be the same panel,
    /// so nothing moved — each with the reason it was refused (v0.8.110). The honest half of the
    /// twins ruling: there IS a candidate, and Falcon is declining to guess.
    pub(crate) refused: Vec<(String, AdoptRefusal)>,
}

pub(crate) fn plan_display_adoptions(
    live: &[LiveDisplay],
    colors: &BTreeMap<String, DisplayColor>,
    unit_id: impl Fn(&str) -> Option<String>,
) -> AdoptionPlan {
    let mut out = AdoptionPlan::default();
    for d in live {
        if colors.contains_key(&d.ident.key) {
            continue; // this display already has its own entry
        }
        let Some(model) = display_hardware_id(&d.ident.key) else { continue };
        // Orphans of the same MODEL — the population v0.8.108 adopted from directly.
        let same_model: Vec<&String> = colors
            .keys()
            .filter(|k| {
                !live_owns(live, k)
                    && !out.moves.iter().any(|(old, _)| old == *k)
                    && display_hardware_id(k).as_deref() == Some(model.as_str())
            })
            .collect();
        if same_model.is_empty() {
            continue;
        }
        // …narrowed to the SAME PANEL. No unit id on this side ⇒ nothing can be proven, so nothing
        // moves; an orphan with no unit id is likewise never a candidate.
        let Some(unit) = unit_id(&d.ident.key) else {
            out.refused.push((d.ident.key.clone(), AdoptRefusal::ModelOnlyLive));
            continue;
        };
        // v0.8.110: the orphans' own ids are read ONCE and kept, so the refusal can say which of the
        // three genuinely different things happened instead of asserting the same absence for all.
        let orphan_units: Vec<(&String, Option<String>)> =
            same_model.into_iter().map(|k| (k, unit_id(k))).collect();
        let cands: Vec<String> = orphan_units
            .iter()
            .filter(|(_, u)| u.as_deref() == Some(unit.as_str()))
            .map(|(k, _)| (*k).clone())
            .collect();
        if cands.len() != 1 {
            let why = if cands.len() > 1 {
                AdoptRefusal::SameUnitTwice
            } else if orphan_units.iter().any(|(_, u)| u.is_none()) {
                AdoptRefusal::ModelOnlyOrphan
            } else {
                AdoptRefusal::DifferentUnit
            };
            out.refused.push((d.ident.key.clone(), why));
            continue;
        }
        out.moves.push((cands[0].clone(), d.ident.key.clone()));
    }
    out
}

/// v0.8.109 (the TWINS ruling): the log line an adoption REFUSAL writes — once per display per
/// session. Not a toast: nothing changed, and the stale row on the card is already the honest
/// surface. This is for the field log, where "why did my second Dell not pick up its profile?"
/// has to be answerable.
///
/// v0.8.110: …and it has to be answerable TRUTHFULLY. One hardcoded sentence covered every refusal,
/// asserting "neither side carries a per-unit serial" for the case where both sides carry one and
/// they differ — which is not an absence of information, it is the single most conclusive answer
/// this machinery can produce (two different monitors of one model), reported as its opposite. The
/// reason now rides with the refusal ([`AdoptRefusal`]) and each one gets its own sentence.
pub(crate) fn display_adopt_refusal_log(key: &str, why: AdoptRefusal) -> String {
    let tail = match why {
        AdoptRefusal::ModelOnlyLive =>
            "but THIS display carries no per-unit serial, so it can only be identified by model — \
             refusing to move a calibration onto a monitor that might be a different physical panel",
        AdoptRefusal::ModelOnlyOrphan =>
            "but the REMEMBERED display carries no per-unit serial, so it can only be identified by \
             model — refusing to move a calibration that might belong to a different physical panel",
        AdoptRefusal::DifferentUnit =>
            "and both sides carry a per-unit serial, but their serials differ, so they are two \
             different monitors of the same model — there is nothing to adopt",
        AdoptRefusal::SameUnitTwice =>
            "and more than one remembered entry carries this display's own per-unit serial (the \
             same monitor configured under two earlier ports) — which saved setting it should take \
             back is a colour choice, not a guess",
    };
    format!(
        "display colour: {key} has a remembered display of the same MODEL waiting, {tail}; the \
         remembered display keeps its own row"
    )
}

/// v0.8.110 (the twins ruling, SECOND HALF): the log line the REFUSED install writes — the card's
/// own muted sentence is the user-facing half (`DisplaySection::unit-mismatch`, worded in
/// main_window.slint beside its session-only sibling), this is the field-log half.
pub(crate) fn display_unit_mismatch_log(key: &str, stored: &str, live: &str) -> String {
    format!(
        "display colour: the setting saved under {key} was written for panel {stored}, but the \
         monitor on that connector now identifies as {live} — two different units of one model \
         (a cable swap), so nothing is installed from it and this screen runs sRGB until it is set"
    )
}

/// v0.8.108 (owner ruling 18): the toast an ADOPTION raises. Adoption is a real change to what the
/// photographer is judging colour through, decided by a heuristic he did not ask for, so it says
/// which setting it applied, to which screen, and where to change it — and the entry carries the
/// "Open Settings" pill so "in Settings" is a route rather than an instruction.
///
/// v0.8.109 (V2): raised AFTER the install verdict is known, and only for the display the window is
/// actually ON. v0.8.108 pushed it from the re-key loop — before `apply_active_display` ran, and
/// regardless of which display was adopted — so it claimed "applied" for a display nothing installs
/// for, and on a failed ICC it was immediately followed by the warning saying the profile could not
/// be read. One event, one toast: the failure sentence stands ALONE when the install fails, exactly
/// as the sibling switch toast has since v0.8.107 (main.rs's `!(entry.gamut == 4 && !install_ok)`).
pub(crate) fn display_adopt_toast(name: &str, chip: &str) -> String {
    if name.trim().is_empty() {
        return tr_format!("{chip} applied to this display — adjust in Settings if needed.", chip = chip);
    }
    tr_format!("{chip} applied to {name} — adjust in Settings if needed.", chip = chip, name = name.trim())
}

/// v0.8.109 (V2): the adoption toast for a display that is NOT the one the window is on. Falcon
/// holds ONE installed transform and it belongs to the active display, so nothing was applied —
/// the configuration was reattached, and the sentence says only that.
pub(crate) fn display_adopt_set_toast(name: &str, chip: &str) -> String {
    if name.trim().is_empty() {
        return tr_format!("That display is set to {chip} — adjust in Settings if needed.", chip = chip);
    }
    tr_format!("{name} is set to {chip} — adjust in Settings if needed.", name = name.trim(), chip = chip)
}

/// v0.8.107 (owner ruling D4): the toast shown when moving the window between displays actually
/// CHANGES the colour setup. Names the display and the setting that was applied, because the whole
/// point is that the photographer knows which screen he is now judging colour on. A move between
/// identically-configured displays changes nothing and says nothing (the caller never gets here).
pub(crate) fn display_switch_toast(name: &str, chip: &str) -> String {
    if name.trim().is_empty() {
        return tr_format!("Colour: This display — {chip}", chip = chip);
    }
    tr_format!("Colour: {name} — {chip}", name = name.trim(), chip = chip)
}

/// Filename fallback for an entry without a saved description. No file I/O for inactive rows.
pub(crate) fn entry_custom_label(icc_path: &str) -> String {
    match std::path::Path::new(icc_path).file_stem().and_then(|s| s.to_str()) {
        Some(stem) if !stem.is_empty() => custom_chip_label(stem),
        _ => i18n::tr("Custom…").to_string(),
    }
}

/// The Custom chip's label for a loaded profile — "Custom: <profile>" — in this run's language.
pub(crate) fn custom_chip_label(profile: &str) -> String {
    tr_format!("Custom: {profile}", profile = profile)
}

/// [`entry_custom_label`] in English, for a log line that names the same setting (logs stay English).
pub(crate) fn entry_custom_label_log(icc_path: &str) -> String {
    match std::path::Path::new(icc_path).file_stem().and_then(|s| s.to_str()) {
        Some(stem) if !stem.is_empty() => format!("Custom: {stem}"),
        _ => "Custom…".to_string(),
    }
}

/// Does the welcome guide's Custom chip need its own row below P3 gamma 2.2?
/// Settings always gives Custom the full row. Threshold = > 8 chars. The
/// bare no-profile form is "Custom…" (7 chars) and any real loaded-profile label is
/// "Custom: <name>" (≥ 9 — the "Custom: " prefix alone is 8), so 8 cleanly separates the two
/// forms with a char of slack each side. Deliberately NOT a pixel estimate: EVERY loaded profile
/// takes the full row (predictable — no profile-name-length cliff where a short name shares the
/// row and a longer one doesn't), the bare form never does. Counted in chars (not bytes) so the
/// ellipsis can't skew it.
///
/// Language packs: with `fit_text` on (Settings → Developer → Widen controls to fit text) the
/// English-tuned count is skipped and the chip always gets the full row, so any translated label
/// shows whole. Off keeps the count exactly.
pub(crate) fn custom_gamut_label_is_long(label: &str, fit_text: bool) -> bool {
    fit_text || label.chars().count() > 8
}

#[cfg(test)]
#[path = "display_colour_profiles_tests.rs"]
mod tests;
