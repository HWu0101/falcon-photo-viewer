//! Copy and export: the copy preferences and the files a copy carries (`copy_files_of`, the cloud download counts),
//! the bulk copy rows and result sentences, the watermark presets, captions, text raster and missing-typeface
//! sentence, the watermark workers' one-slot mailbox (`install_latest_drop`), and the rules for preset names and web
//! export file names.
use super::*;

/// A saved watermark + export preset (persisted in settings.json).
#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
#[serde(default)]
pub(crate) struct WmPreset {
    pub(crate) name: String,
    pub(crate) kind: i32,         // 0 None / 1 Image / 2 Text
    pub(crate) image_path: String,
    pub(crate) text: String,        // Text watermark content (kind 2)
    pub(crate) font: String,        // Text watermark font family ("" = default system UI font) — a preset is a COMPLETE recipe (#3)
    pub(crate) text_color: i32,     // 0 White / 1 Black / 2 Grey
    pub(crate) opacity_tier: i32, // 0 Faint / 1 Subtle / 2 Medium / 3 Solid
    pub(crate) size_tier: i32,    // 0 Small / 1 Medium / 2 Large / 3 XL
    pub(crate) pos_x: f32,        // logo centre X fraction (0..1)
    pub(crate) pos_y: f32,        // logo centre Y fraction (0..1)
    pub(crate) out_long: i32,     // export long edge (px); 100000 = Full (no downscale)
    pub(crate) quality_tier: i32, // 0 Web / 1 Social / 2 Print / 3 Max
    // v1.0.0-rc EXPORT FORMAT (F3): the deliverable's container. A preset is "a COMPLETE recipe"
    // (#3), and the format decides what the two fields above even mean — a PNG ignores the quality
    // tier entirely. Under the struct-level `#[serde(default)]`, so every preset written by an
    // earlier build loads as `Jpeg`: the format it was actually saved under.
    pub(crate) format: falcon_decode::WebFormat,
    // Custom slider values (Phase B): > 0 overrides the matching tier; 0 = tier-driven.
    // Old presets deserialize the missing fields to 0 via the struct-level default = tier mode.
    pub(crate) opacity_pct: i32,
    pub(crate) size_pct: i32,
    pub(crate) quality_custom: i32,
}

/// One entry in the configurable Ctrl+C copy priority (§33). Order in the Vec IS the priority; the
/// shortcut copies the highest-ranked ENABLED mode that is APPLICABLE to the current shot.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default)]
pub(crate) struct CopyPref {
    pub(crate) mode: u8,      // 2 = RAW + JPG (both) / 0 = finished image (JPG/PNG/…) / 1 = RAW — matches copy-files kind
    pub(crate) enabled: bool, // ticked = included in the fallback walk
}
impl Default for CopyPref {
    fn default() -> Self {
        Self { mode: 2, enabled: true }
    }
}
/// Factory default copy priority: RAW+JPG > JPG > RAW, all enabled.
pub(crate) fn default_copy_prefs() -> Vec<CopyPref> {
    vec![
        CopyPref { mode: 2, enabled: true },
        CopyPref { mode: 0, enabled: true },
        CopyPref { mode: 1, enabled: true },
    ]
}
/// Repair a loaded/partial `copy_prefs`: keep each of the three modes exactly once (first occurrence
/// wins, preserving the user's ranking), then append any missing mode enabled in canonical order — so a
/// hand-edited or truncated settings.json can never leave the resolver/UI with a duplicate or a hole.
pub(crate) fn sanitize_copy_prefs(prefs: Vec<CopyPref>) -> Vec<CopyPref> {
    let mut seen = [false; 3];
    let mut out: Vec<CopyPref> = Vec::new();
    for p in prefs {
        let m = p.mode as usize;
        if m < 3 && !seen[m] {
            seen[m] = true;
            out.push(p);
        }
    }
    for &m in &[2u8, 0, 1] {
        if !seen[m as usize] {
            out.push(CopyPref { mode: m, enabled: true });
        }
    }
    out
}
/// v0.8.119 (design-sweep O17/O19/O23): THE §33 priority walk, extracted. `prefs` is the ranked
/// (mode, enabled) list in user order; the answer is the first ENABLED mode that is APPLICABLE to
/// this shot, or None when nothing is. Two callers share it and must never disagree: the Ctrl+C
/// dispatch (`on_copy_shortcut`) and `ctx_populate`, which publishes the answer so the context
/// menu can put the Ctrl+C keycap on the row that key really performs — before this, the chip sat
/// unconditionally on the fixed mode-0 row while the key, at the default ranking, copied both files.
///
/// v0.8.194 (§1A4): the two bools are THE TARGET SCOPE'S AGGREGATE, and always were — it is just
/// that until now the scope was only ever one shot. With a selection armed, Ctrl+C copies the SET,
/// so the walk is fed `any_finished` / `any_raw` over the selected shots and answers which kind the
/// key performs on it. The function is unchanged: one walk, now asked about one photograph or about
/// twelve, and `bulk_copy_rows` lights the counted rows from the same two facts so the chip can
/// never land on a row that is greyed.
pub(crate) fn ranked_copy_mode(prefs: &[(u8, bool)], has_finished: bool, has_raw: bool) -> Option<u8> {
    prefs
        .iter()
        .find(|(mode, enabled)| {
            *enabled
                && match mode {
                    2 => has_finished && has_raw,
                    1 => has_raw,
                    _ => has_finished,
                }
        })
        .map(|(m, _)| *m)
}

/// v0.8.125 (C6d): everything the shared context menu publishes ABOUT ITS TARGET, resolved as a
/// pure function of that target. `ctx_populate` used to compute these four inline against a live
/// `MainWindow`, which put two seams out of reach of any test: (1) the RANK-CHIP seam — which Copy
/// row wears the Ctrl+C keycap — and (2) the STAGE-TARGET branch, where `idx < 0` means "the
/// current shot". Pulling the body out makes both a table.
///
/// It also fixes what the old shape hid: with `Option<&Shot>` explicit, a target that does not
/// resolve now publishes the honest nothing-applicable state instead of leaving the PREVIOUS
/// target's answers on the menu.
pub(crate) struct CtxPopulate {
    pub(crate) has_finished: bool,
    pub(crate) has_raw: bool,
    pub(crate) copy_fmt_label: String,
    pub(crate) rank_mode: i32, // -1 = no row is the shortcut's row (the chip disappears)
}

pub(crate) fn ctx_populate_fields(shot: Option<&Shot>, prefs: &[(u8, bool)]) -> CtxPopulate {
    let Some(shot) = shot else {
        return CtxPopulate {
            has_finished: false,
            has_raw: false,
            copy_fmt_label: i18n::tr("Copy image").to_string(),
            rank_mode: -1,
        };
    };
    let has_finished = shot.jpg.is_some();
    // v0.8.125 (C6b / Round-B Y18): `has_raw` alone is the SCAN's "this shot has a RAW sibling";
    // the copy actually needs a PATH. `on_copy_shortcut` has always required both, and
    // `ranked_copy_mode` is fed both here — so the menu's "Copy RAW" row lit for a shot whose
    // ranked keycap sat elsewhere, and clicking it copied nothing. One predicate now.
    let has_raw = shot.has_raw && shot.raw.is_some();
    CtxPopulate {
        has_finished,
        has_raw,
        copy_fmt_label: match shot.finished_format() {
            Some(f) => tr_format!("Copy {format}", format = f),
            None => i18n::tr("Copy image").to_string(),
        },
        // v0.8.119 (design-sweep O17/O19/O23): which Copy row the Ctrl+C priority walk would really
        // perform for this shot, so the menu can put the keycap there instead of always on the
        // first row. Same helper, same predicates as `on_copy_shortcut` — that identity is the fix.
        rank_mode: ranked_copy_mode(prefs, has_finished, has_raw).map(|m| m as i32).unwrap_or(-1),
    }
}

// ── v0.8.194 (FIX 2026-08-18 §1A): COPY-TO-CLIPBOARD LEARNS THE SELECTION ────────────────────────
// Owner report: "when selected multiple images, the right-click context menu did not have copy[n],
// and both it and the keyboard shortcuts only copy the current image instead of all selected."
//
// Both context menus have swapped their MARK rows onto counted, set-scoped twins since v0.8.163,
// and the mark KEYS have gone bulk through `bulk_actions_allowed` since v0.8.135. The three COPY
// rows and Ctrl+C never joined: each dispatches ONE shot, always. Everything a bulk copy decides is
// decided here, ONCE — which files a kind yields over a SET, how many photographs that is, what the
// toast says and what the three counted rows are titled — so the two menus, the new `copy-selected`
// door and the shortcut cannot count or word the same act differently (the divergence class this
// codebase keeps closing, and the reason `clear_selection_label` and `bulk_btn_label` exist, in selection_bulk.rs).

/// One bulk copy, resolved: the CF_HDROP list in SELECTION ORDER, the photographs it came from, and
/// the ones this kind yielded nothing from (a JPG-only shot under "Copy RAW"). `photos + skipped`
/// is always the set's size, which is what lets the toast state both numbers honestly.
///
/// A named struct rather than a bare `(Vec<PathBuf>, usize, usize)`: two adjacent `usize`s read at
/// three call sites is exactly the silent swap `CtxPopulate` exists to prevent.
pub(crate) struct BulkCopySet {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) photos: usize,
    pub(crate) skipped: usize,
    /// v0.8.194 (verifier e, ruling 3): the position IN `shots` of the first photograph this kind
    /// yielded a file from. When `photos == 1` it names THE one that travelled, which is what lets
    /// the toast fall back to the single, file-NAMING form (`clipboard::copy_result_text`) instead of
    /// "1 photo copied to clipboard (1 file)". Carried out of the loop rather than recovered by a
    /// second walk, so there is no second copy of the yields-a-file predicate to drift (L42).
    pub(crate) first_counted: Option<usize>,
}

/// THE KIND TABLE, MAPPED OVER A SELECTION — deliberately `clipboard::do_copy_kind`'s own body (0 → the
/// finished file if present, 1 → the RAW if present, 2 → every file present), applied in selection
/// order (`bulk_targets` = `indices_sorted`). A bulk copy is exactly n single copies in ONE
/// clipboard write, and no second reading of "kind" exists to drift from that one.
///
/// The RAW arm tests `raw.is_some()` and NOT the menu's `has_raw && raw.is_some()` conjunction,
/// because this table answers what the copy DOES and `do_copy_kind` copies whatever path is there.
/// The rows' enablement is then derived from this same table (`bulk_copy_rows`), so a lit counted
/// row and a real file on the clipboard are one predicate — which is the v0.8.125 Y18 lesson
/// (a lit "Copy RAW" whose click copied nothing) applied to the plural arm before it can happen.
///
/// v0.8.194 (verifier d, ruling 5) — THE SEAM, NAMED. `on_copy_shortcut`'s aggregate spells the
/// same fact as `has_raw && raw.is_some()` (the v0.8.125 Y18 predicate, which is what the SINGLE
/// arm below it has always applied). The two spellings are held equal by a SCAN INVARIANT, not by
/// a shared expression: `falcon_decode`'s scanner sets `has_raw = raw.is_some()` for every shot it
/// builds (`crates/falcon-decode/src/lib.rs`, the `for (raw, finished) in specs` loop), so
/// `raw.is_some()` is the weaker half of a conjunction whose other half it implies. Deliberately
/// left as two spellings — each is the right question at its own site — but if that invariant ever
/// changes, THESE ARE THE TWO PLACES, and the other one is named in a comment there.
pub(crate) fn bulk_copy_paths(shots: &[&Shot], kind: i32) -> BulkCopySet {
    let mut paths: Vec<PathBuf> = Vec::new();
    let (mut photos, mut skipped) = (0usize, 0usize);
    let mut first_counted: Option<usize> = None;
    for (i, s) in shots.iter().enumerate() {
        let jpg = if kind == 0 || kind == 2 { s.jpg.as_ref() } else { None };
        let raw = if kind == 1 || kind == 2 { s.raw.as_ref() } else { None };
        let before = paths.len();
        paths.extend(jpg.into_iter().chain(raw).cloned());
        if paths.len() > before {
            photos += 1;
            first_counted.get_or_insert(i);
        } else {
            skipped += 1;
        }
    }
    BulkCopySet { paths, photos, skipped, first_counted }
}

/// The "(n)" shape for a counted copy row, so the three familiar row names stay exactly as they
/// are: "Copy JPG (3)", "Copy RAW (2)", "Copy both (3)".
///
/// **THE PARENTHETICAL IS DROPPED AT n <= 1** (v0.8.194, verifier e / architect ruling 2) — a
/// count is news only when it is a PLURAL, and both ends of that rule earn their place:
///   * n = 0 — the row is greyed and "(0)" would be a count of nothing (`clear_selection_label`'s
///     own zero arm, whose "(n)" shape this follows).
///   * n = 1 — **the mount this bullet described is GONE as of v1.0.0-rc (queue item 27, sheet 2.1
///     B4, OWNER RULING: "counted rows only from two selected").** It said: the Selection-tile menu
///     mounts these rows on `ctx-tile-selected`, which is TRUE at a selection of one, so
///     "Copy JPG (1)" would sit where the single-target menu says "Copy JPG". Both menus now mount
///     their counted copy rows on `ctx-plural` (`bulk_scoped && n_sel > 1`), so no mounted row can
///     reach this arm at all. It is KEPT, and pinned by a row, because the rule it states is still
///     the right one for the function — a count is news only when it is a plural — and a future
///     surface that counts a set of one would want exactly this answer.
///
/// OWNER VETO FLAG (spec §1A2): the "(n)" shape here vs the marks' bare "Flag 3" — note that the
/// mark rows show "Flag 1" in the state this one shows a bare name, because they never lose the
/// direction their count is attached to.
pub(crate) fn bulk_copy_row_label(base: &str, n: usize) -> String {
    if n <= 1 {
        base.to_string()
    } else {
        // Language packs (round 2): `base` is already a whole translated row name ("Copy RAW");
        // the count's place and brackets are this message's, so a pack can write them its own way.
        tr_format!("{label} ({n})", label = base, n = n)
    }
}

/// What a finished bulk copy SAYS. The single-shot twin (`clipboard::copy_result_text`) names the file
/// and its type because there is one of each; over a set the two numbers ARE the news — how many
/// photographs went to the clipboard, and how many files that came to — and the third number is the
/// one a silent copy would hide: the photographs this kind could not serve.
///
/// Language packs (round 2): the sentence counts photographs, and its bracket counts files, so the
/// photographs are the counted message and the files' word picks between two whole messages by
/// English's rule (`n == 1`, the `one_other` rule). The skipped clause is its own counted message
/// per kind (`skipped_what` is the kind's English id), joined to the sentence by one message.
pub(crate) fn bulk_copy_result_text(photos: usize, files: usize, skipped: usize, skipped_what: &str) -> String {
    let s = if files == 1 {
        tr_plural!(photos, "{n} photo copied to clipboard ({files} file)", "{n} photos copied to clipboard ({files} file)", files = files)
    } else {
        tr_plural!(photos, "{n} photo copied to clipboard ({files} files)", "{n} photos copied to clipboard ({files} files)", files = files)
    };
    if skipped == 0 {
        return s;
    }
    let clause = match skipped_what {
        "RAW" => tr_plural!(skipped, "{n} has no RAW", "{n} have no RAW"),
        "files" => tr_plural!(skipped, "{n} has no files", "{n} have no files"),
        "image" => tr_plural!(skipped, "{n} has no image", "{n} have no image"),
        _ => format!("{skipped} {} no {skipped_what}", if skipped == 1 { "has" } else { "have" }),
    };
    tr_format!("{copied} — {skipped_clause}", copied = s, skipped_clause = clause)
}

/// The noun the skipped clause names, per kind — the ONE place the three kinds are worded for that
/// sentence. Kind 2 skips only a shot with neither file, so it names both at once ("no files").
pub(crate) fn bulk_copy_skipped_what(kind: i32) -> &'static str {
    match kind {
        1 => "RAW",
        2 => "files",
        _ => "image",
    }
}

/// The plural of `do_copy_kind`'s "Nothing to copy for this photo". COUNT-AWARE rather than flatly
/// plural: the Selection-tile menu mounts its counted rows at a selection of ONE (its own
/// `ctx-tile-selected` precedent), and "these photos" over one photograph is the L20 class.
pub(crate) fn bulk_copy_nothing_text(n: usize) -> String {
    if n == 1 {
        i18n::tr("Nothing to copy for this photo").to_string()
    } else {
        i18n::tr("Nothing to copy for these photos").to_string()
    }
}

/// The three counted copy rows, as ONE publish — what `on_ctx_populate` sends to both menus.
///
/// Every number comes from `bulk_copy_paths`, so each row's count IS what its click copies, and the
/// enablement is that same count rather than a second predicate over the same shots.
///
/// v0.8.194 (verifier d, ruling 1) — **A GREYED ROW SHOWS A BARE NAME.** For the finished and RAW
/// rows this is free: their count is > 0 exactly when they are enabled, so the label loses its
/// parenthetical in the same instant the row goes dead. The "both" row is the one place where the
/// two can disagree — its count is kind 2's (photographs yielding ANY file) while its gate is the
/// SET's own both — so over two JPG-only shots it rendered a greyed row reading "Copy both (2)":
/// a count of photographs the click could not act on. The count is now attached to the gate
/// EXPLICITLY, so all three rows honour one rule instead of two of them honouring it by accident.
pub(crate) struct BulkCopyRows {
    pub(crate) fin_label: String,
    pub(crate) raw_label: String,
    pub(crate) both_label: String,
    pub(crate) fin_on: bool,
    pub(crate) raw_on: bool,
    pub(crate) both_on: bool,
}

pub(crate) fn bulk_copy_rows(shots: &[&Shot]) -> BulkCopyRows {
    let fin = bulk_copy_paths(shots, 0);
    let raw = bulk_copy_paths(shots, 1);
    let both = bulk_copy_paths(shots, 2);
    // THE SET'S OWN "both": at least one finished file AND at least one RAW somewhere in the
    // selection — which is precisely `ranked_copy_mode`'s mode-2 predicate over the aggregate
    // bools the Ctrl+C walk is fed (§1A4). Spelling it as "≥ 1 shot carrying BOTH" instead
    // would grey this row over a set of one JPG-only and one RAW-only shot while the very same
    // aggregate walk puts the Ctrl+C chip ON it and the key copies both files — a greyed
    // control whose keyboard twin performs, which is the L21 defect.
    let both_on = fin.photos > 0 && raw.photos > 0;
    BulkCopyRows {
        fin_label: bulk_copy_row_label(&bulk_copy_fin_base(shots), fin.photos),
        raw_label: bulk_copy_row_label(i18n::tr("Copy RAW"), raw.photos),
        // …and THAT is why this count needs the gate spelled beside it (ruling 1): kind 2's
        // `photos` counts photographs yielding ANY file, which over two JPG-only shots is 2 while
        // the gate is false. A dead row states a name, never a number it cannot act on.
        both_label: bulk_copy_row_label(i18n::tr("Copy both"), if both_on { both.photos } else { 0 }),
        fin_on: fin.photos > 0,
        raw_on: raw.photos > 0,
        both_on,
    }
}

/// The finished row's plural BASE name. Uniform across the selection → that format, in
/// `ctx_populate_fields`'s own "Copy {f}" wording (one format-naming helper, `Shot::finished_format`,
/// for the single row and the counted one); mixed → "Copy images", because "Copy JPG (7)" over a set
/// that is four JPGs and three PNGs names a filter the click does not apply. Nothing finished at all
/// → the same "Copy image" fallback the single row shows, on a row that is greyed anyway.
fn bulk_copy_fin_base(shots: &[&Shot]) -> String {
    let mut fmts = shots.iter().filter_map(|s| s.finished_format());
    let Some(first) = fmts.next() else {
        return i18n::tr("Copy image").to_string();
    };
    if fmts.all(|f| f == first) {
        tr_format!("Copy {format}", format = first)
    } else {
        i18n::tr("Copy images").to_string()
    }
}

/// v1.0.0-rc (BYTES OVER NAMES) — the `SrcKind` a TEST FIXTURE's path implies.
///
/// Hand-built `Shot`s in the tests (`export_words_tests.rs`, `file_transfer_tests.rs`, `sort_order_tests.rs`) used to type `kind: SrcKind::Jpeg` beside a `t.tif` or a
/// `c.png` path, which was harmless only while `Shot::finished_format` read the EXTENSION. It now
/// names the KIND — that is how a badge tells the truth about a file whose extension lies — so a
/// fixture whose kind contradicts its own path describes a shot the scanner cannot produce, and two
/// rows were quietly asserting about it: the MIXED case of
/// `the_plural_copy_rows_name_the_set_they_act_on` (whose point is that a JPG and a PNG share no
/// format noun) and `sort_shots_kind_uses_badge_and_pair_semantics` (which sorts BY the badge).
///
/// It is the scanner's extension ladder in miniature, and deliberately not a copy of the SNIFF:
/// these fixtures have no bytes on disk at all, so the name is the only thing there is to read.
#[cfg(test)]
pub(crate) fn fixture_kind_from_path(path: &str) -> SrcKind {
    match path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "png" | "apng" => SrcKind::Png,
        "tif" | "tiff" => SrcKind::Tiff,
        "webp" => SrcKind::Webp,
        "heic" | "heif" => SrcKind::Heic,
        "jxl" => SrcKind::Jxl,
        "bmp" => SrcKind::Bmp,
        "gif" => SrcKind::Gif,
        _ => SrcKind::Jpeg,
    }
}

/// Human label for a copy mode — the three rows of the §33 COPY SHORTCUT list in Settings.
///
/// ── v0.8.194 (§1F1, OWNER ORDER 08-18): **THE MODE IS NOT "JPG", IT IS "THE FINISHED IMAGE".**
/// > *"Also update the text on this (JPG-> something like JPG/non-RAW) to reduce confusion on
/// > other formats"*
///
/// The owner's screenshots put the two surfaces side by side: this list said "JPG only" while the
/// context menu, over the same PNG folder, correctly said "Copy PNG". Mode 0 has never meant JPEG —
/// it is `Shot::jpg`, the FINISHED-image slot, which holds a JPG, PNG, TIFF, HEIC, WEBP or JXL
/// (`CopyPref::mode`'s own comment says so: "0 = finished image (JPG/PNG/…)"), and the copy it
/// performs names whatever that file really is. So the setting now describes the SLOT, and the
/// menu keeps naming the FILE — which is the correct division: a preference is about a category,
/// a row about a photograph. Mode 1 is untouched: "RAW only" was already exact.
///
/// L42 CORRECTION IN THE SAME BREATH — the old doc line claimed this "shares the confirm-dialog
/// vocabulary". It shares WORDS with it, not code: the output-op confirm and its Seg carry their
/// own literals (`out_confirm_body`'s arms, and the `opts:` triad in main_window.slint), and
/// nothing renders this function but the Settings list (`CopyPrefRow.label`, one call site).
/// Reading that line as a dependency would have predicted a confirm-dialog change from this edit;
/// there was none.
///
/// v0.8.194 HOTFIX (owner: "fix the export dialog too"): those separate literals were then given
/// the same correction BY HAND, which is what "shares the vocabulary, not the code" means in
/// practice — "just the image" / "the RAW + image" in the body, `["RAW + image", "RAW only",
/// "Image only"]` on the Seg. The sheet's segment drops this row's "(non-RAW)" parenthetical: a
/// segment is a fixed third of a 392px control row and cannot hold it, while the body sentence
/// above it carries the meaning. That divergence is deliberate and is on the veto list.
pub(crate) fn copy_pref_label(mode: u8) -> &'static str {
    match mode {
        2 => i18n::tr("RAW + image"),
        1 => i18n::tr("RAW only"),
        _ => i18n::tr("Image only (non-RAW)"),
    }
}

/// Which file(s) of each pick to copy to `./Picks` — the photographer's editing-handoff
/// choice (logic.md §6 "output triad"). RAW-only is the common case (send the .CR3s to the
/// editor, leave the camera JPGs behind); JpgOnly is the quick-share case; Both is the default.
/// Move-rejects always uses `Both` (the archive intent keeps the whole capture together).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum CopyContent {
    Both,
    RawOnly,
    JpgOnly,
}
impl CopyContent {
    pub(crate) fn from_i32(v: i32) -> Self {
        match v {
            1 => CopyContent::RawOnly,
            2 => CopyContent::JpgOnly,
            _ => CopyContent::Both,
        }
    }
}

/// Fix round 2 (11 November 2026, `CS-27`) — **THE FILES A COPY READS FOR ONE PHOTO**, under the
/// "what to copy" choice. One function for the copy itself ([`export_marked`]) and for the count of
/// downloads its confirm shows ([`copy_cloud_files`]), so the two cannot describe different files.
pub(crate) fn copy_files_of(s: &Shot, content: CopyContent) -> Vec<&PathBuf> {
    match content {
        CopyContent::Both => [s.jpg.as_ref(), s.raw.as_ref()].into_iter().flatten().collect(),
        CopyContent::RawOnly => s.raw.as_ref().into_iter().collect(),
        CopyContent::JpgOnly => s.jpg.as_ref().into_iter().collect(),
    }
}

/// Fix round 2 (`CS-27`) — **HOW MANY ONLINE-ONLY FILES THIS COPY WILL DOWNLOAD.** Counted fresh,
/// metadata only, when the copy's confirm is open, the way Apply rotations and web export count: for
/// each target photo, each file [`copy_files_of`] picks that `is_cloud` says is online-only now, and
/// whose copy is not already in `./Picks` (the copy skips those and reads nothing). Only photos the
/// folder scan tagged as cloud (`is_tagged`) are asked about, so a local folder makes no metadata call
/// at all. A file freed up after the folder was opened (untagged) is not counted — the rare case,
/// left alone.
///
/// FALSIFIER (L28): count photos instead of files and the both-online pair row reads 1; skip the
/// "what to copy" choice and the JPEG-only row reads 1; drop the existing-copy test and its row reads 1.
pub(crate) fn copy_cloud_files(
    order: &[usize],
    shots: &[Shot],
    content: CopyContent,
    is_tagged: impl Fn(usize) -> bool,
    is_cloud: impl Fn(&Path) -> bool,
    copy_exists: impl Fn(&Path) -> bool,
) -> usize {
    let mut n = 0;
    for &i in order {
        let Some(s) = shots.get(i).filter(|_| is_tagged(i)) else { continue };
        for src in copy_files_of(s, content) {
            if !is_cloud(src) {
                continue;
            }
            let dest = src.parent().zip(src.file_name()).map(|(d, f)| d.join(PICKS_SUBFOLDER).join(f));
            if dest.as_deref().is_some_and(&copy_exists) {
                continue;
            }
            n += 1;
        }
    }
    n
}

/// Fix round 2 (`CS-27`) — **THE COPY CONFIRM'S DOWNLOAD COUNT, AS THE TICK TAKES IT**: the
/// cloud-tagged targets; none → 0 with nothing listed (a local folder pays nothing); else one
/// [`CopyCountListing`] of their folder (`read`; `CopyCountListing::read` in production) and
/// [`copy_cloud_files`] over it.
pub(crate) fn copy_download_count(
    order: &[usize],
    shots: &[Shot],
    content: CopyContent,
    is_tagged: impl Fn(usize) -> bool,
    read: &dyn Fn(&Path, &HashSet<std::ffi::OsString>) -> CopyCountListing,
) -> usize {
    let tagged: Vec<usize> = order.iter().copied().filter(|&i| is_tagged(i)).collect();
    let Some(dir) = copy_count_folder(&tagged, shots, content) else { return 0 };
    let listing = read(&dir, &copy_wanted_names(&tagged, shots, content));
    copy_cloud_files(&tagged, shots, content, |_| true, |p| listing.is_cloud(p), |p| listing.copy_exists(p))
}

/// Fix round 2 (`CS-27`): the folder the copy count lists — the folder of the first file of the first
/// cloud-tagged target (every photo of an open folder is in that folder), or `None` when no target is
/// tagged, in which case nothing is listed or asked at all.
pub(crate) fn copy_count_folder(tagged: &[usize], shots: &[Shot], content: CopyContent) -> Option<PathBuf> {
    tagged.iter().find_map(|&i| shots.get(i).and_then(|s| copy_files_of(s, content).first().and_then(|p| p.parent().map(Path::to_path_buf))))
}

/// The names the count needs facts about: every file the copy reads for the tagged targets. The
/// listings keep only these, so their memory and hashing follow the picks, not the folder.
pub(crate) fn copy_wanted_names(tagged: &[usize], shots: &[Shot], content: CopyContent) -> HashSet<std::ffi::OsString> {
    tagged
        .iter()
        .filter_map(|&i| shots.get(i))
        .flat_map(|s| copy_files_of(s, content))
        .filter_map(|p| p.file_name().map(|n| n.to_os_string()))
        .collect()
}

/// Fix round 2 (`CS-27`) — **WHAT ONE LISTING OF THE FOLDER AND ONE OF ./Picks SAY**, for the copy
/// confirm's download count ([`copy_cloud_files`]). Read on the interface thread when the confirm opens,
/// only when a cloud-tagged photo is among the targets.
///
/// * **Online-only files** (`online`). On Windows the folder listing itself carries each entry's
///   attributes (the folder scan reads its cloud flag the same way), so one listing answers for every
///   file with no call per file: 0.9 ms for 2,000 files, 7-16 ms for 16,000-32,000 (measured,
///   `the_copy_download_count_cost_is_printed`). On a Mac a listing carries no file flags (the folder
///   scan pays a `stat` per entry, on its worker); listing the folder there would mean one `stat` per
///   entry of the whole folder on the interface thread, so `online` is `None` and each file the copy
///   reads for a TAGGED photo is asked once (`file_is_cloud_placeholder`, one `lstat`, no open): that
///   cost follows the cloud picks, not the folder. Not measured on a Mac.
/// * **Copies already in ./Picks** (`in_picks`): names only, on both platforms, no call per file.
///
/// Both keep only the `wanted` names ([`copy_wanted_names`]).
#[derive(Default)]
pub(crate) struct CopyCountListing {
    pub(crate) online: Option<HashSet<std::ffi::OsString>>,
    pub(crate) in_picks: HashSet<std::ffi::OsString>,
}

impl CopyCountListing {
    pub(crate) fn read(dir: &Path, wanted: &HashSet<std::ffi::OsString>) -> Self {
        let names = |d: &Path, keep: &dyn Fn(&std::fs::DirEntry) -> bool| -> HashSet<std::ffi::OsString> {
            std::fs::read_dir(d)
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok())
                .filter(|e| wanted.contains(&e.file_name()) && keep(e))
                .map(|e| e.file_name())
                .collect()
        };
        #[cfg(windows)]
        let online = Some(names(dir, &|e| {
            // Windows: `DirEntry::metadata` is the listing's own data (no extra system call).
            e.metadata().is_ok_and(|m| falcon_decode::metadata_is_cloud_placeholder(&m))
        }));
        #[cfg(not(windows))]
        let online = None;
        CopyCountListing { online, in_picks: names(&dir.join(PICKS_SUBFOLDER), &|_| true) }
    }

    pub(crate) fn is_cloud(&self, p: &Path) -> bool {
        match &self.online {
            Some(set) => p.file_name().is_some_and(|n| set.contains(n)),
            None => falcon_decode::file_is_cloud_placeholder(p),
        }
    }

    pub(crate) fn copy_exists(&self, dest: &Path) -> bool {
        dest.file_name().is_some_and(|n| self.in_picks.contains(n))
    }
}

// Export-sheet tier → actual value (the sliders pick a NAMED tier; these are the values applied).
// Export tiers (audited against intent — each step is a distinct, useful choice and the
// number matches the label). Opacity: Faint is a true ghost (30 %, not the old 40 %);
// Solid = a fully opaque stamp. Size: logo long side as % of the OUTPUT long edge — Small
// is a discreet corner mark, XL a third of the frame. Quality: the user's Figma experimental
// design sets [75, 80, 90, 97] — NOTE Web=75 knowingly sits below the old q80 floor (q<80 can
// show JPEG mosquito noise on busy detail; the Custom stop covers anything in 50..100 anyway).
pub(crate) const WM_OPACITY_TIERS: [i32; 4] = [30, 55, 80, 100]; // %  Faint / Subtle / Medium / Solid
pub(crate) const WM_SIZE_TIERS: [i32; 4] = [10, 15, 22, 32]; // %  Small / Medium / Large / XL  (of output long edge)
pub(crate) const OUT_QUALITY_TIERS: [i32; 4] = [75, 80, 90, 97]; // JPEG q  Web / Social / Print / Max (Figma experimental values)

/// Effective slider value (Phase B): a typed custom value (> 0) overrides the named tier.
pub(crate) fn eff_pct(custom: i32, tiers: &[i32], tier: i32) -> i32 {
    if custom > 0 { custom } else { tier_val(tiers, tier) }
}
pub(crate) fn tier_val(tiers: &[i32], i: i32) -> i32 {
    tiers[(i.max(0) as usize).min(tiers.len() - 1)]
}

/// v0.8.154 (A7, owner ruling Q25): a watermark's PLACEMENT as plain words. The stored `pos_x` /
/// `pos_y` are fractions of the output frame, and a preset row's tooltip must not read as a pair of
/// decimals — the photographer's own vocabulary is "bottom-right". Thirds on each axis, and the
/// middle third of both is plainly "center" (the spelling the compare bar's own chip already uses,
/// main_window.slint's `fitb`). Not a lookup table: presets store the placement the drag left
/// behind, so any point in the unit square must produce a sentence.
///
/// v0.8.160 (Y9) — THE BAND EDGES, WRITTEN DOWN. The thirds are `<` on the low side and `>` on the
/// high side, so BOTH boundaries themselves belong to the MIDDLE band: `1/3` reads "center", not
/// "top", and `2/3` reads "center", not "bottom". That is deliberate — the middle band is the one a
/// reader can least tell apart by eye, so it takes the ties — and it is the semantic the rows in
/// `wm_recipe_tests` pin, because `x < 1.0/3.0` vs `x <= 1.0/3.0` is a one-character edit that
/// changes what a preset's tooltip says.
pub(crate) fn wm_position_label(x: f32, y: f32) -> String {
    let v = if y < 1.0 / 3.0 {
        "top"
    } else if y > 2.0 / 3.0 {
        "bottom"
    } else {
        ""
    };
    let h = if x < 1.0 / 3.0 {
        "left"
    } else if x > 2.0 / 3.0 {
        "right"
    } else {
        ""
    };
    // Language packs (round 2): each of the nine placements is one whole word or phrase (never
    // "{v}-{h}" assembled), so a language can name the corners its own way.
    let label = match (v, h) {
        ("", "") => i18n::tr("center"),
        ("", "left") => i18n::tr("left"),
        ("", _) => i18n::tr("right"),
        ("top", "") => i18n::tr("top"),
        (_, "") => i18n::tr("bottom"),
        ("top", "left") => i18n::tr("top-left"),
        ("top", _) => i18n::tr("top-right"),
        (_, "left") => i18n::tr("bottom-left"),
        _ => i18n::tr("bottom-right"),
    };
    label.to_string()
}

/// v1.0.0-rc EXPORT FORMAT tail (§R-B B-R1/B-R2) — **THE OUTPUT SECTION'S THREE COMPOSED
/// CAPTIONS, AND WHY EACH WORD OF THEM IS THE WORD IT IS.**
///
/// The round shipped "converted from every source — smallest files" / "… lossless, larger files"
/// on the Format row and "not used — PNG is lossless" on the Quality row. Two of those three
/// sentences were false for real inputs, and both skeptics measured them:
///
/// * **"lossless" WAS a claim about the FILE that this pipeline did not honour — until queue item
///   35.** `decode_png_rgb` composited RGBA onto opaque white (`falcon-decode` `over_white`) and
///   stripped 16-bit (`Transformations::STRIP_16`), and the encoder wrote RGB8, so a transparent or
///   deep source came out flattened; the ENCODER was lossless, which is a narrower and true thing,
///   and "no compression loss" is the phrase that says exactly that much. That round is now BUILT:
///   under the PNG stop the ./export export asks the decoders for `Keep::ALL` and the deliverable
///   carries the source's alpha channel and its 16-bit samples — except a HEIC, whose OS decoder
///   flattens first on Windows and drops depth on macOS (`falcon_decode::heic_keep_note` says
///   which, in the run's own log). **The caption is unchanged** — the
///   owner took 0.4 (a) on the sheet, no caption change — so the sentence has moved from an
///   over-claim's neighbour to an UNDER-claim, which is the safe direction for a string in a 372 px
///   column that elides silently. The stronger sentence, if it is ever wanted, is measured before
///   it is ruled (the ledger's 09-05 instance).
/// * **"converted from every source" is contradicted by the run's own toast**, which reports the
///   RAW-only and unsupported picks it skipped. "any image in" is true where "every source" is
///   not: "image" is this app's word for a FINISHED, non-RAW file, and the finished files really
///   are all converted — JPG, PNG, TIFF, WebP, GIF, BMP, JXL, HEIC all decode, resize, convert to
///   sRGB, take the mark and are re-encoded.
///
/// THE STRINGS ARE ALSO WIDTH-BOUND, and that is why they are as short as they are: the caption
/// sits in a 372 px column beside a 56 px label and a bold value, with `overflow: elide` — which
/// fails SILENTLY. `the_output_captions_fit_their_column_at_every_stop` (tipgeom_tests::export_dialogs) measures
/// each of these strings in the app's own renderer and pins it under its real slot; the architect's
/// ruled wording was two clauses longer and did not fit, which is recorded in §C.TAIL.
/// Language packs (round 2): these three are marked here and translated where they are published
/// (`out_format_caption`, `out_quality_caption`).
pub(crate) const OUT_FORMAT_CAPTIONS: [&str; 2] = [
    tr_noop!("any image in, JPG out — smallest files"),
    tr_noop!("any image in, PNG out — no compression loss"),
];

/// The Quality row's caption when the deliverable is a PNG. Its own constant because it is the
/// sentence the owner vetoes, and because two rows read it.
pub(crate) const PNG_QUALITY_CAPTION: &str =
    tr_noop!("not used for PNG — larger files, no loss");

/// v1.0.0-rc EXPORT FORMAT tail (§R-B): the Format row's caption, composed in Rust like the
/// Quality row's beneath it. It was a Slint array literal, which put the round's headline sentence
/// — the one that answers "can Falcon convert images?" — in the one place no row can measure. It
/// is published from the same gated tick pass as the Quality caption and seeded at boot and on
/// every preset apply, so no first-open frame renders it empty.
pub(crate) fn out_format_caption(fmt: falcon_decode::WebFormat) -> &'static str {
    let caption = OUT_FORMAT_CAPTIONS[fmt.index().clamp(0, 1) as usize];
    i18n::tr(caption)
}

/// v1.0.0-rc EXPORT FORMAT (F4) — **THE QUALITY ROW'S CAPTION, AS A PURE FUNCTION.**
///
/// The four tier captions lived as a Slint array literal beside a ternary on `out-quality-custom`.
/// That was fine while the row always applied; it stops being fine the moment a THIRD input (the
/// format) can silence the whole row, because "the caption is right in all six states" then becomes
/// a claim nobody can falsify — Slint expressions are not reachable from the rig. Composed here,
/// the six states are a table.
///
/// THE ORDER OF THE ARMS IS THE POINT. The format is asked FIRST: on a PNG the tier is not an input
/// to the encoder at all, so a caption describing what q97 would do is a sentence about something
/// that will not happen — and it is exactly what the row said before this round, over a Seg the
/// user had just made irrelevant. The Seg itself stays MOUNTED (never `visible:`, never `if` —
/// ledger L4/L49) and KEEPS ITS VALUE: a photographer who picks Max and then switches to PNG has
/// not abandoned the quality he chose, and switching back must find it where he left it. The tail
/// (§R-B B-O1) made it INERT while PNG is chosen — `CustomSeg { enabled: false }` — because the
/// mute this row's caption sits under means "dead, and clicks are swallowed" everywhere else in
/// the app, and the VALUE lives in `out-quality-tier`, not in the control, so nothing about
/// keeping it required keeping the Seg live.
///
/// The custom arm keeps the shipped behaviour: a typed value has no house sentence to print (the
/// number IS the description, and it is shown in the Seg's Custom cell), so the caption is empty.
pub(crate) fn out_quality_caption(fmt: falcon_decode::WebFormat, tier: i32, custom: i32) -> String {
    if fmt == falcon_decode::WebFormat::Png {
        return i18n::tr(PNG_QUALITY_CAPTION).to_string();
    }
    if custom > 0 {
        return String::new();
    }
    // The four JPEG tiers, moved here VERBATIM from the sheet's own array literal.
    const TIERS: [&str; 4] = [
        tr_noop!("smallest files for web pages"),
        tr_noop!("crisp for Instagram & social"),
        tr_noop!("high detail for prints"),
        tr_noop!("near-lossless, largest files"),
    ];
    let caption = TIERS[tier.clamp(0, 3) as usize];
    i18n::tr(caption).to_string()
}

/// queue 34 (§1.D) — **THE SIZE TERM.** `100_000` is the Full-size SENTINEL, not a pixel count a
/// photographer could ever have typed. One of the three helpers both composers of a preset's terms
/// — [`wm_preset_recipe`] (the hover tooltip) and [`wm_preset_brief`] (the row's chips) — read
/// through, so the two can never spell the same preset two ways (L28).
pub(crate) fn out_size_term(p: &WmPreset) -> String {
    if p.out_long >= 100_000 {
        i18n::tr("Full size").to_string()
    } else {
        tr_format!("{size} px", size = p.out_long)
    }
}

/// queue 34 (§1.D) — **THE COMPRESSION TERM, AND IT IS A JPEG TERM.** PNG has no quality tier that
/// can reach the file, so this returns the EMPTY string there and each composer says what it wants
/// in that slot: the tooltip prints the container's own noun (two presets differing only in format
/// must not render the same line), the chips mount nothing at all (the format chip already says
/// PNG). A typed custom value beats the named tier, exactly as the exporter reads it, and is
/// clamped into a legal JPEG quality rather than printed raw.
pub(crate) fn out_quality_term(p: &WmPreset) -> String {
    match p.format {
        falcon_decode::WebFormat::Png => String::new(),
        falcon_decode::WebFormat::Jpeg => {
            let quality = eff_pct(p.quality_custom, &OUT_QUALITY_TIERS, p.quality_tier).clamp(1, 100);
            tr_format!("q{quality}", quality = quality)
        }
    }
}

/// queue 34 (§1.D) — **THE MARK TERM.** `kind == 0` has none: the owner's ask was "plus watermark
/// IF watermark is on", and a preset with no mark has nothing to say here. The tooltip fills the
/// slot with "no mark" because its line is a complete recipe read on dwell; the row mounts no chip,
/// because a chip saying "no mark" is a chip about an absence in a row of four positive facts.
pub(crate) fn wm_mark_term(p: &WmPreset) -> &'static str {
    match p.kind {
        1 => i18n::tr("image mark"),
        2 => i18n::tr("text mark"),
        _ => "",
    }
}

/// queue 34 (§1.D, OWNER ASK) — **THE PRESET ROW'S FOUR CHIPS, IN THE OWNER'S ORDER — format ·
/// resolution · compression · watermark.**
///
/// Owner ruling Q25 (v0.8.154) made the recipe a HOVER TIP and kept the row to its name; the owner
/// now reverses that for these four terms, in the style of the context menu's shortcut keycaps. The
/// TOOLTIP STAYS — it alone carries the placement ("bottom-right"), which no chip states.
///
/// Every string here comes from the same three helpers [`wm_preset_recipe`] reads, so a chip cannot
/// describe a different export from the row it labels — Q25's own argument, applied to the surface
/// the ruling now puts the terms on. An EMPTY field is "no such term" and mounts no chip.
pub(crate) fn wm_preset_brief(p: &WmPreset) -> crate::ui::PresetBrief {
    crate::ui::PresetBrief {
        fmt: p.format.noun().into(),
        size: out_size_term(p).as_str().into(),
        quality: out_quality_term(p).as_str().into(),
        mark: wm_mark_term(p).into(),
    }
}

/// v0.8.154 (A7, owner ruling Q25): ONE preset's recipe as ONE line — "2048 px · q80 · text mark ·
/// bottom-right", the ruling's own example form. It exists in Rust because Slint has no
/// int+string concatenation (the `hud-pos` rule), and because every term here is a stored ENUM or
/// number whose meaning lives in this file: the tier tables, the `100000 = Full` sentinel, and the
/// custom-overrides-tier rule are all read through the same helpers the exporter reads them
/// through, so the tooltip cannot describe a different export from the one the row would run.
///
/// The placement clause is omitted for `kind == 0`: a preset with no mark has a `pos_x`/`pos_y`
/// left over from whatever it was before, and printing a position for a mark that will not be drawn
/// is the L20 class in one word.
pub(crate) fn wm_preset_recipe(p: &WmPreset) -> String {
    // queue 34 (§1.D): the three terms are EXTRACTED, not re-spelled — this line is
    // byte-identical to the shipped one and `wm_recipe_tests` is unchanged, which is the point.
    let size = out_size_term(p);
    // v1.0.0-rc EXPORT FORMAT (F3): the QUALITY TERM IS A JPEG TERM. A preset is "a COMPLETE
    // recipe", so two presets that differ only in format must not render the same tooltip — and
    // printing `q80` for a PNG would describe a setting that cannot reach the file. The JPG arm is
    // byte-identical to the shipped line (`q80`, the format implied by the term itself); the PNG arm
    // says PNG in its place, because there is no quality to state — which is exactly the empty
    // term `out_quality_term` returns for it.
    let q = {
        let t = out_quality_term(p);
        if t.is_empty() { p.format.noun().to_string() } else { t }
    };
    // The tooltip is a COMPLETE recipe read on dwell, so its mark slot is always filled; the chips
    // omit an absent mark instead (`wm_mark_term` returns the empty string for `kind == 0`).
    let mark = {
        let m = wm_mark_term(p);
        if m.is_empty() { i18n::tr("no mark") } else { m }
    };
    // Language packs (round 2): the ` · ` list is one message, so a language can order its terms.
    if p.kind == 0 {
        tr_format!("{size} · {quality} · {mark}", size = size, quality = q, mark = mark)
    } else {
        tr_format!(
            "{size} · {quality} · {mark} · {placement}",
            size = size,
            quality = q,
            mark = mark,
            placement = wm_position_label(p.pos_x, p.pos_y)
        )
    }
}

/// The watermark text-colour swatch index → RGB. Matches the three editor swatches.
pub(crate) fn wm_text_rgb(i: i32) -> [u8; 3] {
    match i {
        1 => [20, 20, 20],    // Black
        2 => [138, 143, 152], // Grey
        _ => [255, 255, 255], // White
    }
}

/// Installed system fonts for the Text-watermark picker: a sorted list of unique family names + a
/// map `family → (file path, face index)`, preferring each family's Regular face. Built once on a
/// background thread (`load_system_fonts` parses every font's metadata, ~100 ms).
pub(crate) fn enumerate_fonts() -> (Vec<String>, HashMap<String, (PathBuf, u32)>) {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let mut map: HashMap<String, (PathBuf, u32)> = HashMap::new();
    let eng = |face: &fontdb::FaceInfo| -> Option<String> {
        face.families
            .iter()
            .find(|(_, l)| *l == fontdb::Language::English_UnitedStates)
            .or_else(|| face.families.first())
            .map(|(n, _)| n.clone())
    };
    for face in db.faces() {
        let Some(fam) = eng(face) else { continue };
        let path = match &face.source {
            fontdb::Source::File(p) => p.clone(),
            _ => continue, // only file-backed system fonts
        };
        let is_regular = face.weight == fontdb::Weight::NORMAL && face.style == fontdb::Style::Normal;
        if is_regular {
            map.insert(fam, (path, face.index)); // Regular wins
        } else {
            map.entry(fam).or_insert((path, face.index)); // fill non-Regular only if no face yet
        }
    }
    let mut fams: Vec<String> = map.keys().cloned().collect();
    fams.sort_by_key(|s| s.to_lowercase());
    (fams, map)
}

/// v0.8.90: glyph size (physical px) for the font-picker typeface-preview strips. The picker rows
/// are 30px tall with 12px (`font-md`) names; strips render each family's own NAME at 2× that and
/// the Slint side displays them at half size — crisp up to a 200% display scale (the owner runs
/// 150%), no per-monitor re-render. Probe-measured (scratch `font_probe`): the whole corpus renders
/// in ~150–600 ms on one background thread and the cached strips total a few MB — so ONE lazy
/// full pass with a process-lifetime cache needs no throttling.
pub(crate) const WM_STRIP_PX: f32 = 24.0;

/// v0.8.91 (picker fix B): the strip WIDTH CAP, in raster px — the picker row's real content
/// budget so a long family name is capped with the rasteriser's baked right-edge alpha fade
/// (the image-native elide) instead of hard-clipping mid-glyph at the row's clip frame.
/// Derivation from the row geometry in main_window.slint (the font-picker popup): GlassPanel
/// width 320 − 2×Theme.space-4 (16) panel padding − 2×2 fontcol padding − (8 + 8) preview-frame
/// inset = 268 logical px, × the 2× strip scale (strips display at half size) = 536 raster px.
pub(crate) const WM_STRIP_MAX_W: u32 = 536;

/// v0.8.90: the font-picker typeface-preview producer — ONE detached background thread (the
/// `enumerate_fonts` spawn pattern) that walks the families in the UI list's order, `fs::read`s
/// each family's file and rasterises the family's own name at [`WM_STRIP_PX`] via
/// `render_text_strip_picker` (v0.8.91 — the picker entry of the shared rasteriser behind the
/// 480px export watermark: fixed-baseline strips, [`WM_STRIP_MAX_W`] cap + right-edge fade),
/// streaming each result over `tx` for the export editor's frame step
/// (`export_editor::drain_wm_strips`). ZERO font I/O ever touches the UI thread.
/// `gen` tags every send so a stale producer (output-gamut switched mid-run → new text colour)
/// is dropped at the drain. A family whose file can't be read, whose font fails to parse/raster
/// (incl. a codec panic — caught), or whose name is all-.notdef (symbol fonts) sends nothing or
/// `all_notdef=true` — either way the row keeps its plain name. `color` is the TRANSFORMED
/// Theme.text for the active output gamut, so swapped rows match the un-swapped plain-text rows
/// byte-exactly on any display profile (the v0.8.48 chrome-CM rule).
pub(crate) fn spawn_wm_strip_producer(
    gen: u64,
    fams: Vec<(String, PathBuf, u32)>,
    color: [u8; 3],
    tx: Sender<(u64, String, Vec<u8>, u32, u32, bool)>,
) {
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let total = fams.len();
        let mut sent = 0usize;
        for (fam, path, idx) in fams {
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let strip = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // v0.8.91: the picker entry — fixed-baseline canvas (every strip one height, one
                // baseline y → the rows' own-height centering can't wobble) + the WM_STRIP_MAX_W
                // width cap with a baked right-edge fade for over-long names (fixes A + B).
                falcon_decode::render_text_strip_picker(&bytes, idx, &fam, WM_STRIP_PX, color, WM_STRIP_MAX_W)
            }));
            if let Ok(Ok((rgba, w, h, all_notdef))) = strip {
                sent += 1;
                if tx.send((gen, fam, rgba, w, h, all_notdef)).is_err() {
                    return; // receiver gone (shutdown) — stop quietly
                }
            }
        }
        log_event(&format!(
            "fonts: {sent}/{total} typeface preview strips rendered in {:.0} ms",
            t0.elapsed().as_secs_f64() * 1000.0
        ));
    });
}

/// Bytes of a system UI font for the Text watermark (Windows ships these on every install).
/// Read once and cached by the caller; None on a box with none (Text watermark then no-ops).
pub(crate) fn load_ui_font() -> Option<Vec<u8>> {
    let windir = std::env::var("SystemRoot")
        .or_else(|_| std::env::var("WINDIR"))
        .unwrap_or_else(|_| r"C:\Windows".to_string());
    let fonts = Path::new(&windir).join("Fonts");
    for name in ["segoeui.ttf", "arial.ttf", "tahoma.ttf", "verdana.ttf", "calibri.ttf"] {
        if let Ok(b) = std::fs::read(fonts.join(name)) {
            return Some(b);
        }
    }
    None
}

/// Re-render the Text watermark into `wm_cache` from the app's current text + colour (lazily
/// loading the system font into `font`). Empty text clears the cache (→ no watermark). Shared by
/// the Text chip, the text field, the colour swatches, and preset-apply.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
pub(crate) fn raster_text_watermark(
    a: &MainWindow,
    cur_font: &Rc<RefCell<Option<(Vec<u8>, u32)>>>,
    font_map: &Rc<RefCell<HashMap<String, (PathBuf, u32)>>>,
    wm_cache: &Rc<RefCell<Option<(Vec<u8>, u32, u32)>>>,
) {
    let text = a.get_wm_text().to_string();
    if text.trim().is_empty() {
        *wm_cache.borrow_mut() = None;
        a.set_wm_image_name("".into());
        return;
    }
    // Load the SELECTED family's font file (cached as bytes+index; cleared on a font change). Falls
    // back to a default system UI font when no family is chosen or the chosen one can't be read.
    if cur_font.borrow().is_none() {
        let fam = a.get_wm_font().to_string();
        let loaded = (!fam.is_empty())
            .then(|| font_map.borrow().get(&fam).cloned())
            .flatten()
            .and_then(|(p, idx)| std::fs::read(&p).ok().map(|b| (b, idx)));
        // N18: a chosen-but-unavailable family (a preset made on another machine) must not SILENTLY
        // render in the fallback font — the exported watermark would differ from what the preset
        // promised. Surface it in the editor (`wm-font-missing` warn line) + the log; preview and
        // export still work in the fallback. Cleared when a loadable font is picked (cache cleared
        // on every font change, so this re-evaluates).
        let missing = !fam.is_empty() && loaded.is_none();
        if a.get_wm_font_missing() != missing {
            a.set_wm_font_missing(missing);
        }
        // v0.8.121 (Round-B fix F16 = audit Y11): the SENTENCE, beside the flag, composed once —
        // both Slint surfaces render this property and the export-time warn calls the same fn.
        let warn = if missing { wm_font_missing_text(&fam) } else { String::new() };
        if a.get_wm_font_warn().as_str() != warn {
            a.set_wm_font_warn(warn.as_str().into());
        }
        if missing {
            log_event(&format!(
                "text watermark: font “{fam}” not installed on this machine — using a system font"
            ));
        }
        *cur_font.borrow_mut() = loaded.or_else(|| load_ui_font().map(|b| (b, 0)));
    }
    let color = wm_text_rgb(a.get_wm_text_color());
    let cf = cur_font.borrow();
    match cf.as_ref() {
        Some((b, idx)) => match falcon_decode::text_watermark_rgba(&text, color, b, *idx) {
            Ok((rgba, w, h)) => {
                *wm_cache.borrow_mut() = Some((rgba, w, h));
                // Language packs (round 2): the quotation marks are the language's own.
                a.set_wm_image_name(tr_format!("“{text}”", text = text).into());
            }
            Err(e) => {
                *wm_cache.borrow_mut() = None;
                a.set_wm_image_name(i18n::tr("text render failed").into());
                log_event(&format!("text watermark render failed: {e}"));
            }
        },
        None => {
            *wm_cache.borrow_mut() = None;
            a.set_wm_image_name(i18n::tr("no system font found").into());
            log_event("text watermark: no system font available");
        }
    }
}

/// v0.8.119 (design-sweep O11): is this preset name savable? TRIMMED emptiness — Slint's `!= ""`
/// let a name of spaces through to a Rust guard that dropped it with no feedback at all. One
/// predicate, read by BOTH the button's `enabled` (via `wm-name-ok`) and the save guard itself.
///
/// ── v0.8.187 (W1 i, owner design D24): AND IT IS A FILENAME COMPONENT NOW ───────────────────────
/// The export sheet's "append preset name" toggle puts this string INTO a written filename
/// (`<stem>_<preset>.jpg`), so a name the OS cannot express is no longer merely an odd label — it
/// is a run that fails on every file, or worse, one that lands somewhere the user did not name (a
/// `/` or `\` re-roots the path; a `:` opens an NTFS alternate data stream). The validation is
/// stated HERE, at the INPUT, because that is where the user can still fix it and where the Save
/// button's greying can say so; [`sanitize_name_component`] is the second belt at compose time for
/// names saved by older builds.
///
/// The rules are Windows' (the strictest of the platforms this ships to, so one rule set travels):
///   * the reserved punctuation `< > : " / \ | ? *` and every control character;
///   * the DOS device names — `CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9` — which are reserved
///     with or without an extension, case-insensitively (`nul.jpg` is still the null device);
///   * a trailing dot or space, which the shell silently strips, so the file the app believes it
///     wrote and the file on disk have different names (ledger L42, in the small).
///
/// FALSIFIER (L28): drop the `.trim()` and the whitespace rows of `preset_name_tests` (in export_words_tests.rs) pass as savable again — which
/// is precisely the state the old UI called live and the old handler silently refused. Drop the
/// `NAME_ILLEGAL` scan and the `Studio/Web` row passes; drop the device-name arm and `NUL` passes;
/// drop the trailing-dot/space arm and `Instagram ` passes.
pub(crate) fn preset_name_ok(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() {
        return false;
    }
    if t.chars().any(|c| NAME_ILLEGAL.contains(c) || (c as u32) < 0x20) {
        return false;
    }
    // A trailing dot or space is checked on the TRIMMED name for spaces (the trim already removed
    // them, and " Studio " is a real name the user meant) but a trailing DOT survives the trim and
    // must not.
    if t.ends_with('.') {
        return false;
    }
    !is_reserved_device_name(t)
}

/// The characters Windows refuses in a path component. Shared by the input check and the
/// compose-time belt so the two can never disagree about what "illegal" means.
pub(crate) const NAME_ILLEGAL: &str = "<>:\"/\\|?*";

/// -- v0.8.187 (X9): WHY THE SAVE BUTTON IS GREY ------------------------------------------------
///
/// `preset_name_ok` grew four rules this round, and a greyed primary button with no explanation is
/// the L15 defect this very sheet has already been through once (the "Select new/edited" row's
/// label says why it is greyed, for exactly this reason). It also catches the LEGACY trap: a preset
/// saved by an older build under `Studio/Web` opens in the editor with Save inert, and with no
/// sentence beside it the photographer's only available reading is that the app is broken.
///
/// EMPTY for a name that is fine AND for the empty field -- an untouched form must not scold; the
/// blank-name case is already carried by the button's own inertness. The `wm_font_missing_text`
/// pattern: one Rust-composed sentence, one property, never a Slint ternary over four conditions.
pub(crate) fn preset_name_problem(name: &str) -> String {
    let t = name.trim();
    if t.is_empty() {
        return String::new(); // an untouched field is not an error yet
    }
    if t.chars().any(|c| NAME_ILLEGAL.contains(c) || (c as u32) < 0x20) {
        return tr_format!(
            "A preset name can't contain {characters} -- it becomes part of the filename",
            characters = NAME_ILLEGAL
        );
    }
    if t.ends_with('.') {
        // v1.0 MERGE TAIL [B-O3, ruled]: the RESTRICTION stays cross-platform — portable filenames
        // are a feature, because exports travel and a preset names the file it writes. The SENTENCE
        // stops naming an operating system the reader may not be on. (Both refusals here are trunk
        // work later than the branch point, so this merge is the first time a Mac user meets them.)
        return i18n::tr("A preset name can't end in a dot -- it isn't allowed in portable file names")
            .to_string();
    }
    if is_reserved_device_name(t) {
        return i18n::tr("That is a reserved device name on some systems (CON, PRN, AUX, NUL, COM1-9, LPT1-9)")
            .to_string();
    }
    String::new()
}

/// v0.8.187 (X12): the LIVE example of what this export will actually write, for the caption under
/// the suffix toggle. Composed through the SAME [`web_deliverable_name`] the run uses, so the
/// sanitizer is VISIBLE rather than discovered in the folder afterwards -- a legacy `Studio/Web`
/// preset shows `HWU_1234_Studio_Web.jpg` here, which is the whole reason to show it. The stem is a
/// stand-in, deliberately: the export walks many photographs and no single one of them is the
/// example.
///
/// v1.0.0-rc EXPORT FORMAT (F2): it takes the format for the same reason — an example filename that
/// says `.jpg` while the sheet's Format row says PNG is the L42 class in one character, and this
/// line sits four rows under the row that decides it.
pub(crate) fn web_name_example(preset: Option<&str>, fmt: falcon_decode::WebFormat) -> String {
    tr_format!("Files will be named {name}", name = web_deliverable_name("HWU_1234", preset, fmt))
}

/// The DOS device names, reserved with or without an extension and case-insensitively.
/// `stem_of("nul.jpg") == "nul"`, which IS the device — this is why the check runs on the stem.
pub(crate) fn is_reserved_device_name(s: &str) -> bool {
    const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let stem = s.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    if DEVICES.contains(&stem.as_str()) {
        return true;
    }
    // COM1..COM9 and LPT1..LPT9 (COM0/LPT0 are not reserved).
    for pre in ["COM", "LPT"] {
        if let Some(rest) = stem.strip_prefix(pre) {
            if rest.len() == 1 && matches!(rest.as_bytes()[0], b'1'..=b'9') {
                return true;
            }
        }
    }
    false
}

/// v0.8.187 (W1 i) — THE SECOND BELT, at compose time.
///
/// [`preset_name_ok`] refuses a bad name at the input, but presets are PERSISTED: a settings.json
/// written by any build before this one can hold `Studio/Web`, and the toggle would then compose a
/// path with a directory separator in it. So the name is sanitized again where it is joined into a
/// filename — illegal characters and controls become `_`, trailing dots/spaces go, a reserved
/// device name is suffixed out of reserve, and an empty result becomes `preset` so the deliverable
/// still has a name. Idempotent, and a legal name passes through byte-identical.
pub(crate) fn sanitize_name_component(name: &str) -> String {
    let mut out: String = name
        .trim()
        .chars()
        .map(|c| if NAME_ILLEGAL.contains(c) || (c as u32) < 0x20 { '_' } else { c })
        .collect();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    if out.is_empty() {
        return "preset".to_string();
    }
    if is_reserved_device_name(&out) {
        out.push('_');
    }
    out
}

/// v0.8.187 (W1 i) — THE ONE PRODUCER OF A ./export DELIVERABLE'S NAME.
///
/// `<stem>.<ext>`, or `<stem>_<preset>.<ext>` when the sheet's suffix toggle is on. It is a single
/// function because THREE consumers must agree about it exactly: the pre-run collision scan (which
/// tells the user "N of M already exist"), the run's own existence check + write, and the export
/// manifest's key. Two spellings of this would put a modal's number and the run's behaviour out of
/// step, which is the whole class this round is about.
///
/// v1.0.0-rc EXPORT FORMAT (F2): …and the extension is now the RUN'S FORMAT rather than a literal.
/// It is taken from [`falcon_decode::WebFormat::ext`], the enum's own spelling, so the name, the
/// encoder and the sheet's noun can never name three different things. A caller that forgets to
/// thread its format does not get a wrong extension — it gets a compile error, which is why the
/// parameter is required rather than defaulted.
pub(crate) fn web_deliverable_name(
    stem: &str,
    suffix: Option<&str>,
    fmt: falcon_decode::WebFormat,
) -> String {
    let ext = fmt.ext();
    match suffix {
        Some(s) => format!("{stem}_{}.{ext}", sanitize_name_component(s)),
        None => format!("{stem}.{ext}"),
    }
}

/// v0.8.121 (Round-B fix F16 = audit Y11): ONE sentence for "the preset's typeface is not on this
/// machine", shared by the preset editor's warn line, the export LIST's warn line and the
/// export-time events entry. The sheet used to state the one fact in two vocabularies ("a system
/// font is used" in the editor, "a substitute typeface" on the list and at export) on surfaces a
/// user meets in sequence, in a sheet whose whole point this round was to make one fact legible on
/// the path that exports. Present tense, so it reads correctly before and after the write. The
/// leading warn glyph belongs to the surface, not the sentence. Pure — unit-tested.
pub(crate) fn wm_font_missing_text(family: &str) -> String {
    tr_format!("\u{201c}{family}\u{201d} isn't installed on this machine — the watermark exports in a substitute typeface.", family = family)
}

/// v0.8.181 (pre-merge review) — **THE ONE-SLOT WORKER MAILBOX, WITH THE SUPERSESSION RULE IN IT.**
///
/// Two of this app's async hops (the watermark preview sample, the watermark logo raster) hand
/// their result back through an `Arc<Mutex<Option<Drop>>>` that holds exactly ONE payload, tagged
/// with the request id it answers. The tick drains the slot and keeps the payload only if its id is
/// still the latest — which is the right rule for "an older request finished LAST" and was written
/// down as such at both sites.
///
/// What neither site had was the rule for "an older request finished last AND the newer one had
/// already landed": the write was unconditional, so the stale worker overwrote the fresh payload
/// inside the one-tick window before the drain ran, and the drain then discarded the survivor by id
/// and left the slot empty. The user's preview or logo simply never appeared — no error, no log, no
/// retry, because from the drain's point of view a stale payload arrived and was correctly refused.
/// The window is small and the cost is a silent nothing, which is the house enemy (H1/H9).
///
/// Installs `payload` only when the slot is empty or holds an OLDER request. Answers `None` on an
/// install and `Some(held_req)` when the payload was dropped, so the caller can SAY so.
pub(crate) fn install_latest_drop<T>(
    slot: &Mutex<Option<T>>,
    req: u64,
    payload: T,
    req_of: impl Fn(&T) -> u64,
) -> Option<u64> {
    let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_ref().map(req_of) {
        Some(held) if held >= req => Some(held),
        _ => {
            *g = Some(payload);
            None
        }
    }
}

#[cfg(test)]
#[path = "export_words_tests.rs"]
mod tests;
