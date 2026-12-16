//! THE WORDS OF EXPORT FROM THE LIBRARY (`library_export.rs`): the sheet's title sentence and description line for each
//! place the switch "EXPORT TO" offers, the collision question's words beside its count, and the result line. Each
//! sentence is one whole message per set the Review panel's tab names (`support::out_set_noun`) and count form, as the
//! photo view's own (`support::out_web_sentence`, `out_web_description`, `out_web_done_head`): a spliced noun or folder
//! phrase could not be translated. The places are named in words, never as `./export`: the one export folder lies in
//! the Library's top folder (`folder`, its name), the other is the export folder of each photo's own folder.
//! Clauses of the result line are joined with a comma (no middle dot), and numbers are written without a thousands
//! separator (`tr_plural!` writes the number plainly).
use crate::i18n;
use crate::support::{out_set_noun, OutSet};

/// The sheet's title sentence beside its count, for the one export folder in the top folder `folder`.
pub(crate) fn sentence_one(filt: i32, n: usize, folder: &str) -> String {
    match (out_set_noun(filt), n == 1) {
        (OutSet::Selected, true) => tr_format!("selected photo → export copies → one export folder in {folder}", folder = folder),
        (OutSet::Selected, false) => tr_format!("selected photos → export copies → one export folder in {folder}", folder = folder),
        (OutSet::Picks, true) => tr_format!("pick → export copies → one export folder in {folder}", folder = folder),
        (OutSet::Picks, false) => tr_format!("picks → export copies → one export folder in {folder}", folder = folder),
        (OutSet::Rated, true) => tr_format!("rated photo → export copies → one export folder in {folder}", folder = folder),
        (OutSet::Rated, false) => tr_format!("rated photos → export copies → one export folder in {folder}", folder = folder),
        (OutSet::Rejects, true) => tr_format!("reject → export copies → one export folder in {folder}", folder = folder),
        (OutSet::Rejects, false) => tr_format!("rejects → export copies → one export folder in {folder}", folder = folder),
        (OutSet::Displayed, true) => tr_format!("displayed photo → export copies → one export folder in {folder}", folder = folder),
        (OutSet::Displayed, false) => tr_format!("displayed photos → export copies → one export folder in {folder}", folder = folder),
    }
}

/// The sheet's title sentence beside its count, for the export folder of each photo's own folder; `folders`: how many
/// folders the photos lie in (named in the sentence, as drawn for the owner: "(5 folders)").
pub(crate) fn sentence_each(filt: i32, n: usize, folders: usize) -> String {
    match (out_set_noun(filt), n == 1) {
        (OutSet::Selected, true) => i18n::tr("selected photo → export copies → the export folder of its own folder").to_string(),
        (OutSet::Selected, false) => tr_plural!(folders, "selected photos → export copies → the export folder of each photo's own folder ({n} folder)", "selected photos → export copies → the export folder of each photo's own folder ({n} folders)"),
        (OutSet::Picks, true) => i18n::tr("pick → export copies → the export folder of its own folder").to_string(),
        (OutSet::Picks, false) => tr_plural!(folders, "picks → export copies → the export folder of each photo's own folder ({n} folder)", "picks → export copies → the export folder of each photo's own folder ({n} folders)"),
        (OutSet::Rated, true) => i18n::tr("rated photo → export copies → the export folder of its own folder").to_string(),
        (OutSet::Rated, false) => tr_plural!(folders, "rated photos → export copies → the export folder of each photo's own folder ({n} folder)", "rated photos → export copies → the export folder of each photo's own folder ({n} folders)"),
        (OutSet::Rejects, true) => i18n::tr("reject → export copies → the export folder of its own folder").to_string(),
        (OutSet::Rejects, false) => tr_plural!(folders, "rejects → export copies → the export folder of each photo's own folder ({n} folder)", "rejects → export copies → the export folder of each photo's own folder ({n} folders)"),
        (OutSet::Displayed, true) => i18n::tr("displayed photo → export copies → the export folder of its own folder").to_string(),
        (OutSet::Displayed, false) => tr_plural!(folders, "displayed photos → export copies → the export folder of each photo's own folder ({n} folder)", "displayed photos → export copies → the export folder of each photo's own folder ({n} folders)"),
    }
}

/// The sheet's description line for the one export folder in the top folder `folder` (the photo view's line, its
/// "into the shoot's ./export folder" made true for the place).
pub(crate) fn description_one(filt: i32, n: usize, fmt: falcon_decode::WebFormat, folder: &str) -> String {
    let format = fmt.noun();
    match (out_set_noun(filt), n == 1) {
        (OutSet::Selected, true) => tr_format!("Pick a preset below — Export renders the selected photo with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
        (OutSet::Selected, false) => tr_format!("Pick a preset below — Export renders the selected photos with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
        (OutSet::Picks, true) => tr_format!("Pick a preset below — Export renders the pick with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
        (OutSet::Picks, false) => tr_format!("Pick a preset below — Export renders the picks with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
        (OutSet::Rated, true) => tr_format!("Pick a preset below — Export renders the rated photo with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
        (OutSet::Rated, false) => tr_format!("Pick a preset below — Export renders the rated photos with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
        (OutSet::Rejects, true) => tr_format!("Pick a preset below — Export renders the reject with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
        (OutSet::Rejects, false) => tr_format!("Pick a preset below — Export renders the rejects with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
        (OutSet::Displayed, true) => tr_format!("Pick a preset below — Export renders the displayed photo with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
        (OutSet::Displayed, false) => tr_format!("Pick a preset below — Export renders the displayed photos with it into one export folder in {folder}, converted to {format} and sRGB for web & social.", folder = folder, format = format),
    }
}

/// The sheet's description line for the export folder of each photo's own folder.
pub(crate) fn description_each(filt: i32, n: usize, fmt: falcon_decode::WebFormat) -> String {
    let format = fmt.noun();
    match (out_set_noun(filt), n == 1) {
        (OutSet::Selected, true) => tr_format!("Pick a preset below — Export renders the selected photo with it into the export folder of its own folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Selected, false) => tr_format!("Pick a preset below — Export renders the selected photos with it into the export folder of each photo's own folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Picks, true) => tr_format!("Pick a preset below — Export renders the pick with it into the export folder of its own folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Picks, false) => tr_format!("Pick a preset below — Export renders the picks with it into the export folder of each photo's own folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Rated, true) => tr_format!("Pick a preset below — Export renders the rated photo with it into the export folder of its own folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Rated, false) => tr_format!("Pick a preset below — Export renders the rated photos with it into the export folder of each photo's own folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Rejects, true) => tr_format!("Pick a preset below — Export renders the reject with it into the export folder of its own folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Rejects, false) => tr_format!("Pick a preset below — Export renders the rejects with it into the export folder of each photo's own folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Displayed, true) => tr_format!("Pick a preset below — Export renders the displayed photo with it into the export folder of its own folder, converted to {format} and sRGB for web & social.", format = format),
        (OutSet::Displayed, false) => tr_format!("Pick a preset below — Export renders the displayed photos with it into the export folder of each photo's own folder, converted to {format} and sRGB for web & social.", format = format),
    }
}

/// The collision question's words beside its count (`n` files of `total` exist), for the one export folder in the top
/// folder `folder` (`Some`) or the export folders of the photos' own folders (`None`). The photo view's grammar
/// (`support::web_collide_title`): the verb agrees with the count beside it, the total is the message's own number.
pub(crate) fn collide_title(n: usize, total: usize, folder: Option<&str>) -> String {
    match (folder, n == 1) {
        (Some(folder), true) => tr_plural!(
            total,
            "of {n} file this export would write already exists in the export folder in {folder}",
            "of {n} files this export would write already exists in the export folder in {folder}",
            folder = folder
        ),
        (Some(folder), false) => tr_plural!(
            total,
            "of {n} file this export would write already exist in the export folder in {folder}",
            "of {n} files this export would write already exist in the export folder in {folder}",
            folder = folder
        ),
        (None, true) => tr_plural!(
            total,
            "of {n} file this export would write already exists in the export folders of the photos' own folders",
            "of {n} files this export would write already exists in the export folders of the photos' own folders"
        ),
        (None, false) => tr_plural!(
            total,
            "of {n} file this export would write already exist in the export folders of the photos' own folders",
            "of {n} files this export would write already exist in the export folders of the photos' own folders"
        ),
    }
}

/// The result line's head for a run into the one export folder in the top folder `folder`: `n` files written.
pub(crate) fn done_one(filt: i32, n: usize, folder: &str) -> String {
    match out_set_noun(filt) {
        OutSet::Selected => tr_plural!(n, "Exported {n} selected photo into one export folder in {folder}", "Exported {n} selected photos into one export folder in {folder}", folder = folder),
        OutSet::Picks => tr_plural!(n, "Exported {n} pick into one export folder in {folder}", "Exported {n} picks into one export folder in {folder}", folder = folder),
        OutSet::Rated => tr_plural!(n, "Exported {n} rated photo into one export folder in {folder}", "Exported {n} rated photos into one export folder in {folder}", folder = folder),
        OutSet::Rejects => tr_plural!(n, "Exported {n} reject into one export folder in {folder}", "Exported {n} rejects into one export folder in {folder}", folder = folder),
        OutSet::Displayed => tr_plural!(n, "Exported {n} displayed photo into one export folder in {folder}", "Exported {n} displayed photos into one export folder in {folder}", folder = folder),
    }
}

/// The result line's head for a run into the export folder of each photo's own folder: `n` files written, into the
/// export folders of `folders` folders (the owner, 27 November 2026: the notice says how many folders received files).
pub(crate) fn done_each(filt: i32, n: usize, folders: usize) -> String {
    match out_set_noun(filt) {
        OutSet::Selected => tr_plural!(n, "Exported {n} selected photo into the export folders of {folders} folders", "Exported {n} selected photos into the export folders of {folders} folders", folders = folders),
        OutSet::Picks => tr_plural!(n, "Exported {n} pick into the export folders of {folders} folders", "Exported {n} picks into the export folders of {folders} folders", folders = folders),
        OutSet::Rated => tr_plural!(n, "Exported {n} rated photo into the export folders of {folders} folders", "Exported {n} rated photos into the export folders of {folders} folders", folders = folders),
        OutSet::Rejects => tr_plural!(n, "Exported {n} reject into the export folders of {folders} folders", "Exported {n} rejects into the export folders of {folders} folders", folders = folders),
        OutSet::Displayed => tr_plural!(n, "Exported {n} displayed photo into the export folders of {folders} folders", "Exported {n} displayed photos into the export folders of {folders} folders", folders = folders),
    }
}

/// The same head when every file went into one folder's export folder (`folders` would be 1): that folder named.
pub(crate) fn done_each_one_folder(filt: i32, n: usize, folder: &str) -> String {
    match out_set_noun(filt) {
        OutSet::Selected => tr_plural!(n, "Exported {n} selected photo into the export folder of {folder}", "Exported {n} selected photos into the export folder of {folder}", folder = folder),
        OutSet::Picks => tr_plural!(n, "Exported {n} pick into the export folder of {folder}", "Exported {n} picks into the export folder of {folder}", folder = folder),
        OutSet::Rated => tr_plural!(n, "Exported {n} rated photo into the export folder of {folder}", "Exported {n} rated photos into the export folder of {folder}", folder = folder),
        OutSet::Rejects => tr_plural!(n, "Exported {n} reject into the export folder of {folder}", "Exported {n} rejects into the export folder of {folder}", folder = folder),
        OutSet::Displayed => tr_plural!(n, "Exported {n} displayed photo into the export folder of {folder}", "Exported {n} displayed photos into the export folder of {folder}", folder = folder),
    }
}

/// The result line's clause for files that were there before the run: skipped by the person's answer, or found there.
pub(crate) fn clause_existing(n: usize, asked: bool) -> String {
    if n == 0 {
        String::new()
    } else if asked {
        tr_plural!(n, ", {n} skipped (your choice)", ", {n} skipped (your choice)")
    } else {
        tr_plural!(n, ", {n} already there", ", {n} already there")
    }
}

/// The result line's clause for RAW-only photos the run's choice skipped.
pub(crate) fn clause_raw_only(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, ", {n} RAW-only skipped", ", {n} RAW-only skipped") }
}

/// The result line's clause for photos only in the cloud that were not downloaded.
pub(crate) fn clause_cloud(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, ", {n} only in the cloud, not downloaded", ", {n} only in the cloud, not downloaded") }
}

/// The result line's clause for photos that could not be exported.
pub(crate) fn clause_failed(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, ", {n} failed", ", {n} failed") }
}

/// The result line's clause for export folders that could not be made (a read-only card or share: the engine refuses
/// such a folder before decoding, handoff 78), with the system's reason (the first one when several failed); its photos
/// are among the failed ones.
pub(crate) fn clause_not_made(folders: &[(String, String)]) -> String {
    match folders {
        [] => String::new(),
        [(folder, error)] => tr_format!(", the export folder of {folder} could not be made: {error}", folder = folder, error = error),
        [(_, error), ..] => tr_plural!(folders.len(), ", the export folders of {n} folder could not be made: {error}", ", the export folders of {n} folders could not be made: {error}", error = error),
    }
}

/// A stopped run's line: what was written before it stopped (the photo view's own words), and what failed.
pub(crate) fn stopped(written: usize, failed: usize) -> String {
    format!(
        "{}{}",
        tr_plural!(written, "Export cancelled — {n} written before stopping", "Export cancelled — {n} written before stopping"),
        clause_failed(failed)
    )
}
