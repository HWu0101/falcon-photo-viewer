//! The model behind the photo details panels: the three info views, the panels' minimum widths and how they are packed
//! and saved, the info key's steps, which EXIF rows and gamut names show, the floating EXIF cards, and where
//! Esc goes.
use super::*;

// ── v0.8.89: per-folder FLOATING-PANEL min-state memory (owner feature) ───────────────────────────
// Remember whether each folder had the EXIF/info panel (`info-min`) and the RAW/develop panel
// (`raw-min`) MINIMIZED, and restore it on reopen. Storage MIRRORS the v0.8.49 sort grammar (owner
// ruling: "use the falcon_review_data.json if exists otherwise write a limited number of entries into the
// app's settings"): a folder that already carries a falcon_review_data.json keeps the two booleans THERE
// (FolderAttrs.panel_min → the SelectionFile's `info_min`/`raw_min` keys, riding the same flush); every
// other folder uses a capped settings MRU (`Settings.panel_folders`, encoded value below), sharing the
// SORT cap (eff_resume_cap(sort_cap_*)) so it needs no new tunable. Never-recorded folders → None → the
// live (session-carried) min-state is left untouched (current behavior unchanged).

// ── v0.8.138 (X3): …AND THE REMEMBERED LAYOUT NOW INCLUDES THE INFO PANEL'S VIEW. ────────────────
// The owner's simple view makes the info panel four-state (stub · simple · standard · full), and
// "a folder reopens in the exact view you left" is only true if the memory carries which one. Until
// now it carried the two MIN booleans and nothing else — so standard-vs-full was never remembered
// at all (`exif-expanded` was a session-only bool), and simple would have been forgotten the same
// way.
//
// THE VIEW IS ITS OWN VALUE, 0 SIMPLE / 1 STANDARD / 2 FULL, mirroring the Slint `info-view` int.

/// New installs start in Simple. Older records without a view and invalid folder views
/// fall back to Standard.
pub(crate) const INFO_VIEW_SIMPLE: i32 = 0;
pub(crate) const INFO_VIEW_STANDARD: i32 = 1;
pub(crate) const INFO_VIEW_FULL: i32 = 2;

/// Unknown folder views fall back to Standard. Launch settings use a separate clamp in main.rs.
pub(crate) fn info_view_or_standard(v: i32) -> i32 {
    match v {
        INFO_VIEW_SIMPLE | INFO_VIEW_STANDARD | INFO_VIEW_FULL => v,
        _ => INFO_VIEW_STANDARD,
    }
}

/// v1.0.0-rc (queue item 33, sheet 2.4a) — THE THREE VIEWS AS A SEG'S CELLS.
///
/// The three `INFO_VIEW_*` constants above are the numbering; this is that same numbering
/// wearing the `PanelsSegCell` grammar, so the Settings row added by item 33 renders its labels
/// from ONE source exactly as the Floating-panels row above it does (the v0.8.98/C4 precedent,
/// `panels_seg_labels_are_pinned_to_the_cells`). `index()` returns the CONSTANT rather than a
/// fresh literal, so there is no second numbering to drift.
///
/// `from_index` is `info_view_or_standard`'s strict sibling and the difference is deliberate: a
/// value read from a SIDECAR or a folder memory (`info_view_or_standard`'s callers: the sidecar
/// codec and `apply_panels_write`) must still yield a mountable panel, so it DEGRADES to STANDARD;
/// a seg index that lands nowhere must write NOTHING at all, so this REFUSES it (the
/// `PanelsSegCell::from_index` contract, for the same reason). A THIRD rule, older than both and
/// not this type's: the settings.json boot read in `main.rs` CLAMPS to the nearest view
/// (`.clamp(0, 2)`, v0.8.154), and since item 33 that clamped value also seeds the persisted floor.
/// Unifying the two disk rules is a queued small fix (QUEUE §2, item 33's skeptic Y3), not this
/// enum's business.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InfoView {
    Simple,
    Standard,
    Full,
}

impl InfoView {
    /// Seg cell index — and the persisted `Settings.info_view` value, which is the same number by
    /// construction because every arm returns the constant.
    pub(crate) fn index(self) -> i32 {
        match self {
            InfoView::Simple => INFO_VIEW_SIMPLE,
            InfoView::Standard => INFO_VIEW_STANDARD,
            InfoView::Full => INFO_VIEW_FULL,
        }
    }

    /// Parse a cell index from the UI. `None` = out of range, and the caller writes nothing.
    pub(crate) fn from_index(i: i32) -> Option<InfoView> {
        match i {
            INFO_VIEW_SIMPLE => Some(InfoView::Simple),
            INFO_VIEW_STANDARD => Some(InfoView::Standard),
            INFO_VIEW_FULL => Some(InfoView::Full),
            _ => None,
        }
    }

    /// The rendered cell label — the ONE source for the Settings seg's `opts` wording. Pinned
    /// against the rendered `info-view-seg-opts` by
    /// `the_settings_view_row_names_its_three_views` (tipgeom_settings_tests.rs) — leg (a) of that row is the
    /// ONLY thing binding these words to the Slint literal, so the name here must be the row's real name.
    pub(crate) fn label(self) -> &'static str {
        match self {
            InfoView::Simple => "Simple",
            InfoView::Standard => "Standard",
            InfoView::Full => "Full",
        }
    }
}

/// Encode the floating-panel layout into the settings MRU's value: char 0 = info-min, char 1 =
/// raw-min, char 2 = the info VIEW ('0' simple / '1' standard / '2' full).
///
/// v0.8.138 (X3): the token grew from 2 chars to 3 by APPENDING. Chars 0 and 1 mean exactly what
/// they meant at v0.8.89 and are written in the same order, so every record this app has ever
/// written still says the same thing about the two panels it described — the new char is the only
/// new claim. Pure (unit-tested).
pub(crate) fn encode_panel_min(info_min: bool, raw_min: bool, info_view: i32) -> String {
    let mut s = String::with_capacity(3);
    s.push(if info_min { '1' } else { '0' });
    s.push(if raw_min { '1' } else { '0' });
    s.push(match info_view_or_standard(info_view) {
        INFO_VIEW_SIMPLE => '0',
        INFO_VIEW_FULL => '2',
        _ => '1',
    });
    s
}
/// Decode the settings MRU value → (info-min, raw-min, info-view). Tolerant: a non-'0'/'1' bit or a
/// wrong length (hand-edited garbage) → None so the caller falls back to the default.
///
/// v0.8.138 (X3) — THE BACKWARD-COMPATIBLE READ, AND IT IS LENGTH-KEYED BECAUSE A 2-CHAR TOKEN HAS
/// NO NAMES TO KEY ON. A 2-char record is a v0.8.89..v0.8.137 record, written before the view was a
/// thing that could vary, and it reads as STANDARD — which is not a guess: standard is precisely the
/// view every one of those releases was in whenever the panel was up, because `exif-expanded` was
/// born false and was never persisted. So an old record keeps its old MEANING exactly, and it does so
/// without rewriting or reinterpreting a single stored byte. 3-char records are v0.8.138+.
///
/// (The one visible consequence, recorded honestly: `"111"` used to be garbage and is now a legal
/// record — both panels minimised, standard view. The `decode_rejects_garbage` row is re-pinned to
/// say so and gained the new garbage this grammar admits: a bad view char, and length 4.)
/// Pure (unit-tested).
pub(crate) fn decode_panel_min(s: &str) -> Option<(bool, bool, i32)> {
    let b = s.as_bytes();
    if b.len() != 2 && b.len() != 3 {
        return None;
    }
    let bit = |c: u8| match c {
        b'0' => Some(false),
        b'1' => Some(true),
        _ => None,
    };
    let view = match b.get(2) {
        None => INFO_VIEW_STANDARD, // the v0.8.89 2-char shape — see above
        Some(b'0') => INFO_VIEW_SIMPLE,
        Some(b'1') => INFO_VIEW_STANDARD,
        Some(b'2') => INFO_VIEW_FULL,
        Some(_) => return None,
    };
    Some((bit(b[0])?, bit(b[1])?, view))
}
/// Pack the OPTIONAL journal fields into the in-memory `panel_min`. Present iff ANY key is present (a
/// partial hand-edit fills the missing sides with their defaults); all absent → None (never recorded
/// → the caller keeps the live state).
///
/// v0.8.138 (X3): `info_view` is a THIRD, SEPARATELY-NAMED sidecar key, and that is the whole
/// backward-compatibility story on this side — a file written by any earlier Falcon simply does not
/// have it, so it reads `None` and defaults to STANDARD, which is the view that file was describing.
/// No existing key changes type or meaning. Pure.
pub(crate) fn pack_panel_min(
    info_min: Option<bool>,
    raw_min: Option<bool>,
    info_view: Option<i32>,
) -> Option<(bool, bool, i32)> {
    match (info_min, raw_min, info_view) {
        (None, None, None) => None,
        (i, r, v) => Some((
            i.unwrap_or(false),
            r.unwrap_or(false),
            info_view_or_standard(v.unwrap_or(INFO_VIEW_STANDARD)),
        )),
    }
}
/// Resolve the floating-panel min-states to RESTORE for a folder. Precedence MIRRORS resolve_sort_spec:
/// the folder's own JSON attr (journal folders keep it there) → the capped settings MRU → None (never
/// recorded → the caller leaves the live min-state as-is). `cap == 0` = panel memory OFF (shares the
/// sort cap): never read. Pure (unit-tested).
pub(crate) fn resolve_panel_min(
    json_attr: Option<(bool, bool, i32)>,
    panel_lru: &[(String, String)],
    dir: &str,
    cap: usize,
) -> Option<(bool, bool, i32)> {
    if cap == 0 {
        return None;
    }
    json_attr.or_else(|| lru_get(panel_lru, dir).as_deref().and_then(decode_panel_min))
}

// ── v0.8.92 (L25, owner ruling): the info panel's THREE-STATE model ──────────────────────────────
// EXPANDED ⇄ MINIMIZED (`info-min` — the visible "i" stub, the develop panel's minimized grammar)
// is what the i key and every in-panel −/close affordance toggle; FULLY-OFF (`info_open == false`)
// is an EXPLICIT Settings choice only ("never hide a feature in a keyboard-shortcut-only pathway"),
// recoverable via the Settings seg's cells (v0.8.93 ruling 2 replaced the v0.8.92 two-state toggle;
// v0.8.97 turned those cells into the launch preference below — Hidden now hides BOTH floating
// panels, and every recovery brings both back), the right-click menu, and the bottom-right corner
// reveal.

/// The i-key transition, PURE: `(open, min) → the new min`, `None` = no-op. The return type is the
/// proof of the L25 contract — the key can only ever produce an `info-min` value, so it can NEVER
/// touch `info_open` (fully-off stays Settings-only; with the panel off this map is a no-op —
/// recovery is the Settings seg / context menu / corner reveal, all visible paths. v0.8.93 ruling 1
/// layers the transient i-key reveal on TOP of this map, in `info_key_action`, without changing it).
pub(crate) fn info_key_next_min(open: bool, min: bool) -> Option<bool> {
    open.then_some(!min)
}

/// v0.8.92 (L25): the ONE-SHOT settings migration to the three-state model. Old-schema files
/// (no `info_open_v2` key → serde false) migrate exactly once: a persisted `info_open: false`
/// was the OLD i-key's "hidden" — NOT a deliberate fully-off — and becomes open + minimized
/// (`info_min_boot`, the transient signal main.rs seeds the live stub from). An old-schema
/// `info_open: true` just gains the marker (no behavioural change, nothing logged). New-schema
/// files are returned untouched — their `info_open: false` is the deliberate Settings fully-off.
/// Idempotent: the marker is stamped in the same pass, and every save re-stamps it
/// (build_settings), so re-running can never double-convert. Returns whether the hidden→minimized
/// conversion happened (the caller logs once + nudges a save).
pub(crate) fn migrate_info_panel(s: &mut Settings) -> bool {
    if s.info_open_v2 {
        return false; // new-schema — a deliberate fully-off is respected verbatim
    }
    s.info_open_v2 = true;
    if !s.info_open {
        s.info_open = true;
        s.info_min_boot = true; // boot minimized — the visible re-entry point (closed ≠ gone)
        true
    } else {
        false
    }
}

// ── v0.8.93 (owner rulings): the three-state model's remaining DECIDABLE parts ────────────────────
// Ruling 1 — the i key while FULLY-OFF stops being a dead no-op: it arms the SAME bottom-right
// corner reveal the hover zone drives (a few seconds, then it fades), and a second press while that
// transient stub is up restores the panel ON + EXPANDED. Ruling 2 — the Settings control becomes a
// 3-cell seg [Off | Minimised | On]. Ruling 5 — the EXIF machinery gates on EXPANDED (v0.8.95: on
// EXPANDED *and mounted* — immersive unmounts the panel, so it defers there too; see
// photo_details::mounted_edge). All three are pure state maps, so they live here (Windows-tested; no
// platform can drift from them).

/// The ONE derived "is the panel actually showing metadata" predicate. The EXIF build gate (ruling
/// 5 — which ANDs it with `!immersive`, the panel's other mount term), the Settings seg's selected
/// cell and the menu titles all read it, so EXPANDED can never come to mean two different things in
/// two places.
pub(crate) fn info_expanded(open: bool, min: bool) -> bool {
    open && !min
}

/// What the i key does, given the LIVE state. The ENUM is the L25 contract's proof: `SetMin` is the
/// only variant that can write `info-min`, and while the panel is ON the key yields `SetMin` — or
/// `Nothing` while IMMERSIVE, where neither info surface mounts (v0.8.95, v0.8.94-audit V9: the
/// v0.8.94 C1 fix hoisted that guard above the ON branch, so `Nothing` IS reachable with open=true;
/// the rows of photo_details_model_tests.rs assert exactly that). The load-bearing invariant is
/// unchanged and is what a new consumer may rely on: NO input reachable with the panel ON maps to a
/// variant that clears `info_open`. Do not write `let SetMin(m) = a else { unreachable!() }` on an
/// ON path. `RestoreExpanded` is the only variant that turns the panel back ON, and it is reachable
/// only from fully-off with the transient stub actually on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InfoKeyAction {
    /// Panel ON — flip EXPANDED ⇄ MINIMIZED (the v0.8.92 behaviour, byte-unchanged).
    SetMin(bool),
    /// Fully-off in a live reveal context with the stub DOWN — arm the transient corner reveal
    /// (the existing `step_immersive_reveal` countdown, programmatically loaded; no parallel timer).
    ArmReveal,
    /// Fully-off with the transient stub UP — the second press commits the recovery: ON + EXPANDED,
    /// exactly what CLICKING the revealed stub does (one restore semantic, two input routes).
    /// v0.8.97 (ruling 4): "the recovery" is now the shared `photo_details::apply_panels_restore`, so this
    /// also brings the DEVELOP panel back when the seg's Hidden cell put both away — see
    /// `recovery_opens_develop` for the one state where it does not.
    RestoreExpanded,
    /// No info surface can exist right now (immersive at all; fully-off in compare — the reveal
    /// context's own gate): a deliberate no-op. Compare recovery stays the Settings seg + the
    /// context menu — v0.8.95 (v0.8.94-audit V7): reached there by right-clicking a FILMSTRIP
    /// thumbnail (or a grid-dock tile), NOT the photo: the stage right-click handler lives inside
    /// `if !root.compare : TouchArea` and is unmounted in compare. Same menu, same row, a surface
    /// that actually exists.
    Nothing,
}

/// The i-key transition table (ruling 1). `revealed` = the transient stub is on screen NOW
/// (`info-revealed`, whatever armed it — hover zone or a previous i press: one stub, one meaning);
/// `compare` mirrors the reveal context's own gate in `step_immersive_reveal`
/// (`!imm && !info_open && !compare`), so the key can never arm a countdown the tick force-expires.
///
/// v0.8.94 (v0.8.93-audit C1): the IMMERSIVE guard is hoisted ABOVE the ON branch. Immersive
/// hard-unmounts BOTH info surfaces (main_window.slint: the stub arm and the expanded arm each
/// carry `(!root.immersive || root.chrome-fading)`, and the fully-off reveal arm carries a bare
/// `!root.immersive`), so a press there used to write `info-min` with zero on-screen feedback —
/// and that write is persisted to the folder's panel memory by the tick recorder. The key is now
/// inert wherever no info surface can mount. COMPARE is NOT hoisted: the expanded panel genuinely
/// mounts over the A/B split (its mount gate carries no compare term), so with the panel ON the
/// key stays a live, visible toggle there — only the fully-off transient stub is dead in compare.
pub(crate) fn info_key_action(
    open: bool,
    min: bool,
    revealed: bool,
    imm: bool,
    compare: bool,
) -> InfoKeyAction {
    if imm {
        return InfoKeyAction::Nothing; // neither surface mounts — no visible action to take
    }
    match info_key_next_min(open, min) {
        Some(m) => InfoKeyAction::SetMin(m), // panel ON — unchanged
        None if compare => InfoKeyAction::Nothing,
        None if revealed => InfoKeyAction::RestoreExpanded,
        None => InfoKeyAction::ArmReveal,
    }
}

// ── v0.8.97 (owner ruling 2026-07-26): the FLOATING-PANELS LAUNCH-PREFERENCE model ───────────────
// "The seg only sets the default launch state when the folder/image is opened, but each panel's
// controls stay independent (and re-word off to hidden)." Q1: "memory wins where it exists …, while
// if it doesn't exist then use the seg". Q2: "immediate + default". So the v0.8.93→96 two-way live
// MIRROR is retired: the seg now DISPLAYS a persisted preference (`Settings.panels_default`) and
// owns two jobs — set that preference, and apply it to BOTH panels once, now. Nothing else in the
// app writes it, so the i key / − buttons / stub clicks / menus move the panels WITHOUT moving the
// highlight (that independence is the whole ruling).

/// The Settings DISPLAY seg's three cells, in row order (index = the `Seg` cell index AND the
/// persisted `panels_default` value). Named for the rendered labels: v0.8.93's "Off" became
/// **Hidden** on the owner's "re-word off to hidden" — nothing is being switched off, the panels are
/// simply not on screen — and "Minimised" keeps the house spelling (the context menu + the captions).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PanelsSegCell {
    Hidden,
    Minimised,
    On,
}

/// The EXACT field writes one cell commits — to BOTH floating panels. `open` drives `info-open` AND
/// `raw-open` together; `min` is the `(info-min, raw-min)` pair, and `None` = leave BOTH min flags
/// ALONE. Hidden is deliberately a strict-subset write for the v0.8.94 reason, now doubled: hiding
/// the panels must not forget which view each was left in, so the per-folder memory keeps whatever
/// the user last chose (and a drag that merely CROSSES Minimised can never bank it — the seg's
/// deferred commit makes that unreachable anyway, belt and braces).
/// v0.8.138 (X3): `view` = the info panel's remembered view, and `None` = LEAVE IT ALONE. Every seg
/// cell writes `None` here, deliberately: Hidden / Minimised / On are statements about whether the
/// panels are up and folded, not about how much of the EXIF the user wants to read. A cell that
/// reset the view would silently throw away a simple or full arrangement every time the preference
/// was touched — the same mistake the `min: None` strict subset exists to prevent, one level down.
/// Only a folder OPEN carrying a remembered layout ever sets it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct PanelsWrite {
    pub(crate) open: bool,
    pub(crate) min: Option<(bool, bool)>,
    pub(crate) view: Option<i32>,
}

impl PanelsSegCell {
    /// Seg cell index (the `sel` binding / the `changed(i)` argument / the persisted value).
    pub(crate) fn index(self) -> i32 {
        match self {
            PanelsSegCell::Hidden => 0,
            PanelsSegCell::Minimised => 1,
            PanelsSegCell::On => 2,
        }
    }

    /// Parse a cell index from the UI or from settings.json. `None` = out of range (defensive —
    /// `Seg` clamps its own hit test and `load_settings` clamps the persisted value, so this is
    /// unreachable in practice and must never be turned into a silent write).
    pub(crate) fn from_index(i: i32) -> Option<PanelsSegCell> {
        match i {
            0 => Some(PanelsSegCell::Hidden),
            1 => Some(PanelsSegCell::Minimised),
            2 => Some(PanelsSegCell::On),
            _ => None,
        }
    }

    /// The rendered cell label — the ONE source for the seg's `opts` wording (and what the
    /// migration line logs, so a field log names the cell the user will see).
    pub(crate) fn label(self) -> &'static str {
        match self {
            PanelsSegCell::Hidden => "Hidden",
            PanelsSegCell::Minimised => "Minimised",
            PanelsSegCell::On => "On",
        }
    }

    /// L17 (a control's label is a contract): each cell sets EXACTLY the state it names, on BOTH
    /// panels, from any starting state — picking On or Minimised while hidden brings both back by
    /// construction, so no state is reachable only through another.
    pub(crate) fn writes(self) -> PanelsWrite {
        match self {
            // v0.8.138 (X3): `view: None` on ALL THREE — see PanelsWrite. A preference click is not
            // an instruction about how much EXIF to show.
            PanelsSegCell::Hidden => PanelsWrite { open: false, min: None, view: None },
            PanelsSegCell::Minimised => {
                PanelsWrite { open: true, min: Some((true, true)), view: None }
            }
            PanelsSegCell::On => PanelsWrite { open: true, min: Some((false, false)), view: None },
        }
    }
}

/// v0.8.97 (owner Q1): what a GENUINE folder/photo open does to the four panel fields.
/// `memory` = this folder's remembered `(info-min, raw-min)` pair (`resolve_panel_min` — the json
/// attr, else the capped settings MRU, else `None` for a folder nobody has arranged yet).
///
/// MEMORY WINS where it exists, and a remembered folder always comes back VISIBLE: the memory only
/// ever stored the two MIN flags (hidden is a global preference, never a per-folder fact), so
/// restoring it means "open both, in the remembered views". With no memory the preference decides,
/// and it decides exactly what its own cell says — `pref.writes()`, the very map the seg commits, so
/// "how a fresh folder opens" and "what clicking the cell does right now" can never disagree.
/// Pure (unit-tested).
/// v0.8.138 (X3): a remembered folder also comes back in its remembered VIEW — that is the whole
/// point of the widened record. With no memory the view is left alone (`None`), exactly as the
/// preference leaves it: a fresh folder inherits the view you were already reading in, which is what
/// it did before this existed.
pub(crate) fn panels_at_open(memory: Option<(bool, bool, i32)>, pref: PanelsSegCell) -> PanelsWrite {
    match memory {
        Some((im, rm, view)) => {
            PanelsWrite { open: true, min: Some((im, rm)), view: Some(info_view_or_standard(view)) }
        }
        None => pref.writes(),
    }
}

/// v0.9.24 (ruling 4): the info-panel command's STATE-DERIVED title (ledger L20 — a static
/// imperative over a multi-state toggle lies in some state). These are the VERBATIM strings the
/// in-app right-click menu renders, so the macOS View-menu row shows the same words in the same
/// state, and a Windows unit test covers a decision the aarch64 compile-only check can never reach.
/// `info_menu_hints_key` gates the bare-key title suffix.
///
/// v0.9.25 (v0.8.93-audit C14/C20): this doc used to claim the strings were "single-sourced here".
/// They were not — main_window.slint held an independent, unbound second copy in the ctx MenuItem,
/// so rewording either side would have shipped two different words for one command with every test
/// green. PINNED NOW: the .slint side is the root property `info-cmd-title` (nothing else renders
/// the words there), and the rig test `info_cmd_title_is_pinned_across_languages` asserts that
/// property equals THIS function for every state. The table still lives in two languages; what
/// changed is that a drift between them now fails a test instead of shipping.
///
/// v0.8.97 (ruling 5): the OFF arm takes `raw_open` and goes PLURAL when BOTH floating panels are
/// hidden — the only state the Settings seg's Hidden cell can produce — because that is what the
/// command then does (`photo_details::apply_panels_restore` brings both back). The LEGACY pair (info hidden,
/// develop visible), reachable only from a pre-v0.8.97 settings.json, keeps the singular: there the
/// command really does restore one panel. The two ON titles are UNCHANGED and deliberately ignore
/// `raw_open` — they are the info panel's own controls, and per-panel independence is the ruling.
///
/// Language packs (round 2): translated here, with the same English as the Slint `@tr` entries, so
/// the macOS row and the context menu stay one message per state in every language.
///
/// In Falcon's full screen (`full`) no info surface is on screen and the row leaves full screen with a shown panel
/// kept as it is (`view_rows::act`; the owner, 13 December 2026, question 9, answer B), so a shown panel's row reads
/// "Show info panel" there, minimised or not: "Minimise" and "Expand" would name a change the press does not make.
pub(crate) fn info_menu_title(open: bool, min: bool, raw_open: bool, full: bool) -> &'static str {
    if !open {
        if raw_open {
            i18n::tr("Show info panel")
        } else {
            i18n::tr("Show panels")
        }
    } else if full {
        i18n::tr("Show info panel")
    } else if min {
        i18n::tr("Expand info panel")
    } else {
        i18n::tr("Minimise info panel")
    }
}

/// Whether the info-panel command may advertise the i key in its title. ON: one press performs
/// exactly this item's action → honest. FULLY-OFF: the key REVEALS the transient stub and it takes a
/// SECOND press to restore (v0.8.93 ruling 1), so a hint on "Show info panel" would teach a false
/// one-press equivalence — the L20 class. Mirrors the context menu's own `info_open && !immersive`
/// chip gate, so the two surfaces advertise the key in exactly the same states. (v0.8.97: unchanged —
/// the plural title is reached only from the fully-off arm, where the two-press rule still holds.)
/// In Falcon's full screen the key does nothing (`info_key_action`), so no state advertises it there.
pub(crate) fn info_menu_hints_key(open: bool, full: bool) -> bool {
    open && !full
}

/// v0.8.97 (ruling 4): does a recovery-from-Hidden also bring the DEVELOP panel back?
///
/// Only the seg can hide, and it hides BOTH — so every recovery affordance (the i-key second press,
/// the corner stub's click, the context-menu row, the macOS View row) restores both, expanded. The
/// one exception is the LEGACY pair (info hidden, develop visible), reachable only by loading a
/// pre-v0.8.97 settings.json that chose the old "Off": there the develop panel is already on screen
/// and the user never asked for it to move, so recovery leaves it exactly as it is. Pure
/// (unit-tested); the info half is unconditional and lives at the call site.
pub(crate) fn recovery_opens_develop(raw_open: bool) -> bool {
    !raw_open
}

// ── Language packs (round 2, batch 5): THE INFO PANEL'S EXIF LABELS AND THE COLOUR CHIP'S NAMES ──

/// How an EXIF row's label reads where it is drawn: the docked panel's FULL view and every floating
/// panel. `falcon-decode` names each row with a fixed English label, and that label stays the row's
/// KEY (PLAN §4): the folded grid's picks, the `"Model"` filter, the White balance / `"Auto"` test
/// and the "Color temp" insertion all read the key, never the drawn text. Only the label handed to
/// Slint goes through the language pack, here. A label the table does not know is drawn as it is.
/// ("Model" is not listed: that row is folded-grid-only and never drawn as a label.)
pub(crate) fn exif_label_shown(key: &str) -> &str {
    const LABELS: &[&str] = &[
        tr_noop!("Camera"),
        tr_noop!("Lens"),
        tr_noop!("Focal length"),
        tr_noop!("Aperture"),
        tr_noop!("Shutter"),
        tr_noop!("ISO"),
        tr_noop!("Exposure bias"),
        tr_noop!("Exposure program"),
        tr_noop!("Metering"),
        tr_noop!("White balance"),
        tr_noop!("Color temp"),
        tr_noop!("Flash"),
        tr_noop!("Focal (35mm)"),
        tr_noop!("Color space"),
        tr_noop!("Dimensions"),
        tr_noop!("GPS"),
        tr_noop!("Altitude"),
        tr_noop!("Date"),
        tr_noop!("Software"),
        tr_noop!("Artist"),
        tr_noop!("Files"),
    ];
    match LABELS.iter().copied().find(|l| *l == key) {
        Some(label) => i18n::tr(label),
        None => key,
    }
}

/// One EXIF row as Slint draws it: [`exif_label_shown`]'s label beside the value, which is the
/// camera's and is never translated. Both panel builders (the docked panel and the floating panels, both in
/// `photo_details.rs`) publish their rows through this, after every lookup on the English key is done.
pub(crate) fn exif_row_shown(key: &str, value: &str) -> ExifRow {
    ExifRow { k: exif_label_shown(key).into(), v: value.into() }
}

/// A gamut's name where the colour chip and its hover note draw it. Colour-space names (sRGB,
/// Display P3, Adobe RGB, Rec. 2020, DCI-P3, P3 gamma 2.2, a source profile's own description) are names and stay
/// as they are; the custom output profile's generic word "Custom" is translated. In English this is
/// `display_name()` exactly, which is `label()` for every gamut an output can be.
pub(crate) fn gamut_name_shown(g: Gamut) -> String {
    match g {
        Gamut::Custom => i18n::tr("Custom").to_string(),
        g => g.display_name(),
    }
}

// ── v0.8.159 (B2, OWNER RULING Q19): THE FLOATING EXIF PANELS' MODEL AND ITS RULES ──────────────

/// How many floating EXIF panels may be open at once. RULED (08-05): four.
pub(crate) const FLOAT_EXIF_MAX: usize = 4;
/// The anti-occlusion cascade step, per panel already anchored at the last dragged position.
/// [VD] — the ruling names the POSITION ("new panels open at the last dragged position"); stacking
/// four panels at one exact point would leave three of them provably unreachable, so each one after
/// the first steps down-right by this much. 28px is `Theme.hit-primary`: one whole close button, so
/// the × of every buried panel stays clickable.
pub(crate) const FLOAT_EXIF_CASCADE: f32 = 28.0;
/// The panel's nominal width, mirrored from `FloatingExif`'s own `min(308px, …)`. Rust needs A
/// number to clamp a spawn point with; the RENDER is authoritative (its clamp re-solves on every
/// resize and scale change), so this only has to be honest, not exact.
pub(crate) const FLOAT_EXIF_W: f32 = 308.0;
/// …and a nominal HEIGHT for the same purpose. A panel's real height is its content's and is not
/// knowable here; this is a header + rule + a few rows, which is the floor a spawn must not push
/// off the bottom edge.
pub(crate) const FLOAT_EXIF_H: f32 = 160.0;
/// The margin every floating surface in this app keeps off the window edge.
pub(crate) const FLOAT_EXIF_MARGIN: f32 = 8.0;
/// [VD] The refusal at the cap. Silently closing a panel to make room would destroy deliberate
/// user state (a PINNED panel is a photograph the user chose to keep beside them); silently doing
/// nothing is the L15 no-op. So the fifth request is refused OUT LOUD, and the sentence says what
/// to do next. (Owner may prefer close-oldest.)
pub(crate) const FLOAT_EXIF_FULL_MSG: &str = tr_noop!("Four EXIF panels are open — close one first.");
/// v0.8.181 (pre-merge review) — [VD] THE OTHER REFUSAL ON THIS DOOR, which used to be a bare
/// `return`. A menu carries the index it was opened on; a rescan (a delete, a folder change, an
/// external edit) can retire that index before the click lands, and the handler then found nothing
/// at `snap[t]` and gave up in silence. The user right-clicked, chose "View EXIF", and NOTHING
/// happened — H1/H9, the house enemy, on a door whose sibling refusal two lines up already speaks.
/// Same grammar as that one: a transient toast plus a log line.
pub(crate) const FLOAT_EXIF_GONE_MSG: &str = tr_noop!("That photo is no longer in this folder.");

/// ONE floating EXIF panel, Rust-side. The Slint row (`FloatExifPanel`) is DERIVED from this; this
/// is where the identity lives.
///
/// `key` is [`shot_basenames`] — the same carry the transient selection uses across a rescan
/// (v0.8.131 F-P10). It is what makes "pinned photo deleted → that panel CLOSES" a consequence
/// rather than a special case: after any post-op rescan a pinned panel re-resolves its index from
/// its files, and a photograph that is gone resolves to nothing and takes its panel with it. It is
/// also what makes a RE-SORT free — the panel follows its photograph to its new slot.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FloatExifEntry {
    pub(crate) key: Vec<String>,
    /// The folder those files are in: the other half of the identity. A panel pinned to a photo
    /// never follows the same file name into another folder.
    pub(crate) folder: crate::identity::FolderIx,
    pub(crate) idx: usize,
    pub(crate) pinned: bool,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// v0.8.159 (B2 mechanism 6, OWNER RULING Q19) — **WHICH JOB THIS Esc PRESS TAKES.**
///
/// The chain's three exclusive early arms, as ONE decision instead of three hand-ordered `if`s
/// (L27: one dispatch point). `Cascade` is everything below them, unchanged: close the eight
/// popups, then a pending bulk ask, then the transient selection.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum EscRoute {
    /// v1.0.0-rc (queue item 31, sheet 2.5h (h1)): hide the Review panel's hover preview.
    ///
    /// RANKED ABOVE `FloatExif`, WHICH NARROWS OWNER RULING Q19 BY ONE RUNG — flagged, never taken
    /// silently. Q19 is "Esc closes the most recently opened floating panel before Esc does
    /// anything else"; the Slint half of the ladder states its own principle as "literally the
    /// reverse of the markup's mount order", and the hover card is mounted AFTER the EXIF panels,
    /// appeared last, and is the thing under the pointer. So a first Esc hides the picture and a
    /// second closes the card. Guarded by `!modal_open` exactly as `FloatExif` is, and for the same
    /// construction rather than by assertion: the card's mount carries `hover-preview-live`, which
    /// carries `!popup-open`, which carries `modal-open` — so while a sheet is up there is no card
    /// for this arm to hide either.
    HidePreview,
    /// Close the MOST RECENTLY OPENED floating EXIF panel, and nothing else (the ruling).
    FloatExif,
    /// Cancel a live key capture (Settings → Controls rebinding).
    CancelCapture,
    /// Leave immersive.
    ExitImmersive,
    /// The popup cascade → bulk ask → clear selection tail.
    Cascade,
}

/// Ruling Q19: "**Esc** closes the most recently opened floating panel before Esc does anything
/// else." That is the first arm here — above the capture funnel, above immersive, above every
/// popup and above the selection clear.
///
/// ONE DEVIATION, DELIBERATE AND REPORTED: the arm yields to `modal_open`. v0.8.159 justified that
/// with "a modal sheet paints ABOVE these panels", which was FALSE — the panels mounted after six of
/// the seven modal terms and painted over the sheets (the v0.8.160 R1 finding). v0.8.160 makes the
/// premise true rather than the deviation wrong: the `for` is mount-gated on `!modal-open`, so while
/// a sheet is up there is NO PANEL MOUNTED — the surface this arm would close is not merely
/// invisible, it does not exist, and closing it would be the "a keypress did nothing" defect in its
/// purest form. The key-capture funnel lives inside the Settings sheet and is covered by the same
/// term, which is why `CancelCapture` can still be reached at all.
pub(crate) fn esc_route(
    modal_open: bool,
    float_panels: usize,
    capturing: bool,
    immersive: bool,
    // v1.0.0-rc (queue item 31, h1): is the Review panel's hover preview on screen? Its rung sits
    // ABOVE `FloatExif` — see `EscRoute::HidePreview`, which carries the flag on that narrowing.
    preview_shown: bool,
) -> EscRoute {
    if !modal_open && preview_shown {
        EscRoute::HidePreview
    } else if !modal_open && float_panels > 0 {
        EscRoute::FloatExif
    } else if capturing {
        EscRoute::CancelCapture
    } else if immersive {
        EscRoute::ExitImmersive
    } else {
        EscRoute::Cascade
    }
}

/// Where a NEW panel opens (mechanism 5, [VD] on the cascade).
///
/// Before any drag this session, `last_drop` is `None` and the panel opens NEAR the right-click
/// point — offset down-right so the pointer does not land ON the panel it just summoned. After any
/// drag, every new panel opens at the last dragged position, stepped by [`FLOAT_EXIF_CASCADE`] per
/// panel already open so a stack never fully buries an earlier one.
///
/// Both arms clamp to the window. The clamp is deliberately duplicated in the RENDER (which is
/// authoritative and re-solves on resize/scale — L23/L24); this one exists so the value Rust
/// STORES, and hands to the next spawn, is never a point outside the window.
pub(crate) fn float_exif_spawn(
    click: (f32, f32),
    last_drop: Option<(f32, f32)>,
    open_count: usize,
    win: (f32, f32),
    top: f32,
) -> (f32, f32) {
    let (bx, by) = match last_drop {
        None => (click.0 + 14.0, click.1 + 14.0),
        Some((dx, dy)) => {
            let n = open_count as f32;
            (dx + FLOAT_EXIF_CASCADE * n, dy + FLOAT_EXIF_CASCADE * n)
        }
    };
    let max_x = (win.0 - FLOAT_EXIF_W - FLOAT_EXIF_MARGIN).max(FLOAT_EXIF_MARGIN);
    let max_y = (win.1 - FLOAT_EXIF_H - FLOAT_EXIF_MARGIN).max(top);
    (bx.clamp(FLOAT_EXIF_MARGIN, max_x), by.clamp(top, max_y))
}

/// Re-resolve every panel against the shots that are now live, and drop the ones whose photograph
/// has left the folder. Returns the number CLOSED, for the log.
///
/// PINNED panels resolve through their carried [`shot_basenames`] — a photograph that no longer
/// holds any of them is gone (deleted, moved out), and its panel closes; a photograph that merely
/// MOVED (a re-sort, a delete above it) is found at its new index and keeps its panel. UNPINNED
/// panels are re-pointed at `current` and never close on a delete: they follow the photograph on
/// screen, which is what "released the pin" means.
///
/// `folders` says which folder each photo of the list is in: a pinned panel is found again among
/// its own folder's photos only.
pub(crate) fn float_exif_reresolve_in(
    entries: &mut Vec<FloatExifEntry>,
    shots: &[Shot],
    folders: &crate::identity::ListFolders,
    current: usize,
) -> usize {
    let before = entries.len();
    entries.retain_mut(|e| {
        if !e.pinned {
            e.idx = current.min(shots.len().saturating_sub(1));
            match (shots.get(e.idx), folders.at(e.idx)) {
                (Some(s), Some(folder)) => {
                    e.key = shot_basenames(s);
                    e.folder = folder;
                    true
                }
                // No shots at all — an emptied folder. Nothing to follow.
                _ => false,
            }
        } else {
            // The panel's photo, by the selection carry's own rule: any of its files, in its folder.
            match carried_places(&[SelKey { folder: e.folder, files: e.key.clone() }], shots, folders).first().copied() {
                Some(i) => {
                    e.idx = i;
                    true
                }
                None => false,
            }
        }
    });
    before - entries.len()
}

/// [`float_exif_reresolve_in`] for a list that is one folder's (the folder the panels name).
#[cfg(test)]
pub(crate) fn float_exif_reresolve(entries: &mut Vec<FloatExifEntry>, shots: &[Shot], current: usize) -> usize {
    float_exif_reresolve_in(entries, shots, &crate::identity::ListFolders::One(crate::identity::FolderIx::of("")), current)
}

#[cfg(test)]
#[path = "photo_details_model_tests.rs"]
mod tests;
