//! THE WORDS OF THE LIBRARY'S FILE ACTIONS (`library_file_ops.rs`) over SEVERAL folders: the headline beside the big
//! count, the body, the per-folder list's lines and the result notices of Copy picks, Move rejected, Empty and Delete.
//! The owner picked them on 27 November 2026 (the round's brief, "The picked words"); the words for "One Picks folder",
//! for the other tabs' nouns and for a drive with no bin are the plain parallels of those. Over ONE folder the Library
//! says the photo view's own words (`support::out_confirm_title`, `empty_words`, `moved_to_rejected_text`, ...), which
//! are not here.
//!
//! Each sentence is one whole message per noun and count form (`tr_plural!`, `tr_format!`): a spliced noun could not be
//! translated. Numbers are written without a thousands separator. A folder is named by its path from the Library's top
//! folder, the top folder itself by its own name ([`folder_line`]).
use crate::i18n;
use crate::support::{out_set_noun, CopyContent, OutSet};
use std::path::Path;

/// Copy's headline for a Picks folder in each folder: the photos lie in `folders` folders (two or more).
pub(crate) fn copy_title_each(filt: i32, folders: usize) -> String {
    match out_set_noun(filt) {
        OutSet::Selected => tr_plural!(folders, "selected photos from {n} folder → a Picks folder in each", "selected photos from {n} folders → a Picks folder in each"),
        OutSet::Picks => tr_plural!(folders, "picks from {n} folder → a Picks folder in each", "picks from {n} folders → a Picks folder in each"),
        OutSet::Rated => tr_plural!(folders, "rated photos from {n} folder → a Picks folder in each", "rated photos from {n} folders → a Picks folder in each"),
        OutSet::Rejects => tr_plural!(folders, "rejects from {n} folder → a Picks folder in each", "rejects from {n} folders → a Picks folder in each"),
        OutSet::Displayed => tr_plural!(folders, "displayed photos from {n} folder → a Picks folder in each", "displayed photos from {n} folders → a Picks folder in each"),
    }
}

/// Copy's headline for the one Picks folder in the Library's top folder: `n` photos from `folders` folders.
pub(crate) fn copy_title_one(filt: i32, n: usize, folders: usize) -> String {
    match (out_set_noun(filt), n == 1) {
        (OutSet::Selected, true) => tr_plural!(folders, "selected photo from {n} folder → one Picks folder", "selected photo from {n} folders → one Picks folder"),
        (OutSet::Selected, false) => tr_plural!(folders, "selected photos from {n} folder → one Picks folder", "selected photos from {n} folders → one Picks folder"),
        (OutSet::Picks, true) => tr_plural!(folders, "pick from {n} folder → one Picks folder", "pick from {n} folders → one Picks folder"),
        (OutSet::Picks, false) => tr_plural!(folders, "picks from {n} folder → one Picks folder", "picks from {n} folders → one Picks folder"),
        (OutSet::Rated, true) => tr_plural!(folders, "rated photo from {n} folder → one Picks folder", "rated photo from {n} folders → one Picks folder"),
        (OutSet::Rated, false) => tr_plural!(folders, "rated photos from {n} folder → one Picks folder", "rated photos from {n} folders → one Picks folder"),
        (OutSet::Rejects, true) => tr_plural!(folders, "reject from {n} folder → one Picks folder", "reject from {n} folders → one Picks folder"),
        (OutSet::Rejects, false) => tr_plural!(folders, "rejects from {n} folder → one Picks folder", "rejects from {n} folders → one Picks folder"),
        (OutSet::Displayed, true) => tr_plural!(folders, "displayed photo from {n} folder → one Picks folder", "displayed photo from {n} folders → one Picks folder"),
        (OutSet::Displayed, false) => tr_plural!(folders, "displayed photos from {n} folder → one Picks folder", "displayed photos from {n} folders → one Picks folder"),
    }
}

/// Copy's body for a Picks folder in each folder, following the FILES switch (`content`).
pub(crate) fn copy_body_each(filt: i32, content: CopyContent) -> String {
    let s = match (out_set_noun(filt), content) {
        (OutSet::Selected, CopyContent::Both) => i18n::tr("Each folder gets its own Picks folder with copies of its selected photos (the RAW + image of each). The originals stay."),
        (OutSet::Selected, CopyContent::RawOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its selected photos (just the RAW of each). The originals stay. Shots with no RAW are skipped."),
        (OutSet::Selected, CopyContent::JpgOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its selected photos (just the image of each). The originals stay. Shots with no image file are skipped."),
        (OutSet::Picks, CopyContent::Both) => i18n::tr("Each folder gets its own Picks folder with copies of its picks (the RAW + image of each). The originals stay."),
        (OutSet::Picks, CopyContent::RawOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its picks (just the RAW of each). The originals stay. Shots with no RAW are skipped."),
        (OutSet::Picks, CopyContent::JpgOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its picks (just the image of each). The originals stay. Shots with no image file are skipped."),
        (OutSet::Rated, CopyContent::Both) => i18n::tr("Each folder gets its own Picks folder with copies of its rated photos (the RAW + image of each). The originals stay."),
        (OutSet::Rated, CopyContent::RawOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its rated photos (just the RAW of each). The originals stay. Shots with no RAW are skipped."),
        (OutSet::Rated, CopyContent::JpgOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its rated photos (just the image of each). The originals stay. Shots with no image file are skipped."),
        (OutSet::Rejects, CopyContent::Both) => i18n::tr("Each folder gets its own Picks folder with copies of its rejects (the RAW + image of each). The originals stay."),
        (OutSet::Rejects, CopyContent::RawOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its rejects (just the RAW of each). The originals stay. Shots with no RAW are skipped."),
        (OutSet::Rejects, CopyContent::JpgOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its rejects (just the image of each). The originals stay. Shots with no image file are skipped."),
        (OutSet::Displayed, CopyContent::Both) => i18n::tr("Each folder gets its own Picks folder with copies of its displayed photos (the RAW + image of each). The originals stay."),
        (OutSet::Displayed, CopyContent::RawOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its displayed photos (just the RAW of each). The originals stay. Shots with no RAW are skipped."),
        (OutSet::Displayed, CopyContent::JpgOnly) => i18n::tr("Each folder gets its own Picks folder with copies of its displayed photos (just the image of each). The originals stay. Shots with no image file are skipped."),
    };
    s.to_string()
}

/// Copy's body for the one Picks folder in the top folder `folder` (its name).
pub(crate) fn copy_body_one(folder: &str) -> String {
    tr_format!("All copies go into one Picks folder in {folder}. The originals stay.", folder = folder)
}

/// Move's headline: the rejects lie in `folders` folders (two or more).
pub(crate) fn move_title(folders: usize) -> String {
    tr_plural!(folders, "rejects → move to ./Rejected, in {n} folder", "rejects → move to ./Rejected, in {n} folders")
}

/// Move's body.
pub(crate) fn move_body() -> String {
    i18n::tr("Moves the RAW + image of each into the Rejected folder of its own folder — reversible with Undo.").to_string()
}

/// Empty's headline: `folders` Rejected folders hold files; `for_good`: every one of them is on a drive with no bin.
pub(crate) fn empty_title(folders: usize, for_good: bool) -> String {
    if for_good {
        tr_plural!(folders, "files in ./Rejected → gone for good, in {n} folder", "files in ./Rejected → gone for good, in {n} folders")
    } else {
        tr_plural!(folders, "files in ./Rejected → {bin}, in {n} folder", "files in ./Rejected → {bin}, in {n} folders", bin = crate::platform::bin_noun())
    }
}

/// The warning line of an Empty or a Delete whose folders are partly on a drive with no bin: `n` files (Empty) or
/// photos (Delete) there are deleted for good.
pub(crate) fn empty_for_good_notice(n: usize) -> String {
    tr_plural!(n, "{n} file is on a drive with no {bin}: it is deleted for good and can't be brought back.", "{n} files are on a drive with no {bin}: they are deleted for good and can't be brought back.", bin = crate::platform::bin_noun())
}
pub(crate) fn delete_for_good_notice(n: usize) -> String {
    tr_plural!(n, "{n} photo is on a drive with no {bin}, or only in the cloud: it is deleted for good and can't be brought back.", "{n} photos are on a drive with no {bin}, or only in the cloud: they are deleted for good and can't be brought back.", bin = crate::platform::bin_noun())
}

/// Delete's headline beside the count of photos, from `folders` folders; `for_good`: none of them can come back.
pub(crate) fn delete_line(folders: usize, for_good: bool) -> String {
    if for_good {
        tr_plural!(folders, "photos → gone for good, from {n} folder", "photos → gone for good, from {n} folders")
    } else {
        tr_plural!(folders, "photos → {bin}, from {n} folder", "photos → {bin}, from {n} folders", bin = crate::platform::bin_noun())
    }
}

/// Delete's body; `for_good`: none of the photos can come back.
pub(crate) fn delete_body(for_good: bool) -> String {
    if for_good {
        i18n::tr("Each photo's RAW + image are deleted for good; they can't be brought back.").to_string()
    } else {
        tr_format!("Each photo's RAW + image go to the {bin}; you can restore them from there.", bin = crate::platform::bin_noun())
    }
}

/// A folder as the list names it: its path from the Library's top folder `top`, the top folder itself by its own name.
pub(crate) fn folder_path(top: &Path, dir: &Path) -> String {
    match dir.strip_prefix(top) {
        Ok(rest) if !rest.as_os_str().is_empty() => rest.display().to_string(),
        _ => crate::library_export::folder_name(dir),
    }
}

/// One line of the per-folder list: the count, a middle dot and the folder ([`folder_path`]); `rejected`: the line names
/// the folder's Rejected folder (Move and Empty).
pub(crate) fn folder_line(count: usize, top: &Path, dir: &Path, rejected: bool) -> String {
    let folder = if rejected { Path::new(&folder_path(top, dir)).join("Rejected").display().to_string() } else { folder_path(top, dir) };
    tr_format!("{count} · {folder}", count = count, folder = folder)
}

/// Copy's result for a Picks folder in each of `folders` folders (two or more), following what was copied.
pub(crate) fn copied_each(n: usize, folders: usize, content: CopyContent) -> String {
    match content {
        CopyContent::RawOnly => tr_plural!(n, "Copied {n} RAW(s) → a Picks folder in each of {folders} folders", "Copied {n} RAW(s) → a Picks folder in each of {folders} folders", folders = folders),
        CopyContent::JpgOnly => tr_plural!(n, "Copied {n} image(s) → a Picks folder in each of {folders} folders", "Copied {n} image(s) → a Picks folder in each of {folders} folders", folders = folders),
        CopyContent::Both => tr_plural!(n, "Copied {n} file(s) → a Picks folder in each of {folders} folders", "Copied {n} file(s) → a Picks folder in each of {folders} folders", folders = folders),
    }
}

/// Copy's result for the one Picks folder in the top folder `folder`.
pub(crate) fn copied_one(n: usize, folder: &str, content: CopyContent) -> String {
    match content {
        CopyContent::RawOnly => tr_plural!(n, "Copied {n} RAW(s) → one Picks folder in {folder}", "Copied {n} RAW(s) → one Picks folder in {folder}", folder = folder),
        CopyContent::JpgOnly => tr_plural!(n, "Copied {n} image(s) → one Picks folder in {folder}", "Copied {n} image(s) → one Picks folder in {folder}", folder = folder),
        CopyContent::Both => tr_plural!(n, "Copied {n} file(s) → one Picks folder in {folder}", "Copied {n} file(s) → one Picks folder in {folder}", folder = folder),
    }
}

/// Copy's result over one folder: the photo view's own words.
pub(crate) fn copied_folder(n: usize, content: CopyContent) -> String {
    match content {
        CopyContent::RawOnly => tr_plural!(n, "Copied {n} RAW(s) → ./Picks", "Copied {n} RAW(s) → ./Picks"),
        CopyContent::JpgOnly => tr_plural!(n, "Copied {n} image(s) → ./Picks", "Copied {n} image(s) → ./Picks"),
        CopyContent::Both => tr_plural!(n, "Copied {n} file(s) → ./Picks", "Copied {n} file(s) → ./Picks"),
    }
}

/// Move's result over several folders.
pub(crate) fn moved_each(n: usize) -> String {
    tr_plural!(n, "Moved {n} file(s) → the Rejected folder of each photo's folder", "Moved {n} file(s) → the Rejected folder of each photo's folder")
}

/// Undo move's result: `n` files back in their folders.
pub(crate) fn move_undone(n: usize) -> String {
    tr_plural!(n, "Undo move: {n} file(s) back in their folders", "Undo move: {n} file(s) back in their folders")
}

/// Delete's and Empty's result: `n` files in the bin.
pub(crate) fn sent_to_bin(n: usize) -> String {
    tr_plural!(n, "Sent {n} file(s) to the {bin}", "Sent {n} file(s) to the {bin}", bin = crate::platform::bin_noun())
}

/// Delete's and Empty's result on drives with no bin: `n` files deleted for good.
pub(crate) fn deleted_for_good(n: usize) -> String {
    tr_plural!(n, "Deleted {n} file(s) for good", "Deleted {n} file(s) for good")
}

/// Recover's result: `n` files back from the bin.
pub(crate) fn recovered(n: usize) -> String {
    tr_plural!(n, "Recovered {n} file(s) from the {bin}", "Recovered {n} file(s) from the {bin}", bin = crate::platform::bin_noun())
}

/// A result's clause for files that stayed where they were (refused, changed since the count, or missing).
pub(crate) fn clause_left(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, " · {n} left where it was (see log)", " · {n} left where they were (see log)") }
}

/// A result's clause for files a stopped run did not reach.
pub(crate) fn clause_not_reached(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, " · {n} not reached (stopped)", " · {n} not reached (stopped)") }
}

/// A result's clause for files only in the cloud that were not downloaded.
pub(crate) fn clause_cloud(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, " · {n} only in the cloud, not downloaded", " · {n} only in the cloud, not downloaded") }
}

/// Recover's clause for files that could not come back: their place is taken, or the bin no longer holds them.
pub(crate) fn clause_not_back(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, " · {n} could not come back (see log)", " · {n} could not come back (see log)") }
}

/// Delete's clause for files in the bin that Recover cannot bring back by itself (restore them from the bin by hand).
pub(crate) fn clause_by_hand(n: usize) -> String {
    if n == 0 { String::new() } else { tr_plural!(n, " · {n} can only be restored from the {bin} by hand", " · {n} can only be restored from the {bin} by hand", bin = crate::platform::bin_noun()) }
}

/// A run that could not start because the photos' review data could not be saved first.
pub(crate) fn not_started() -> String {
    i18n::tr("Nothing was changed: the photos' review data could not be saved first — try again").to_string()
}
