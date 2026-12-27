//! The heading over each slice of the Library's roll (the owner's pick "LB44 C", version 3; 17 November 2026): one
//! line in the 28 px the layout leaves free over a slice: the group's name, then "412 photos · 24 – 25 October 2026",
//! then, for a group made of more than one folder, the hint "3 folders" with its small arrow, which expands the group
//! into its folders and combines it again (the owner, 27 November 2026: "normally it's just categories and a small
//! hint of how many folders is that combination from"; "a small arrow next to the 3 folders so it combines a implicit
//! hint with an explicit one"; the names in its tooltip: "Count, names on hover").
//!
//! This module makes the headings of the slices in view from a snapshot: their words in the app's
//! language (folder names and paths stay as written) and their places ([`place`]). The
//! line itself, its measures and its look, is `ui/roll_heading.slint`; the layer that holds the lines is in
//! `ui/roll.slint`.
//!
//! **On the tiles to the real pixel.** The tiles are drawn by the roll's GPU picture; the headings by Slint, over
//! it. [`place`] is called by `RollView::render` with the very `View` it hands to `Picture::draw`, and computes each
//! heading's top from the picture's own top (`pos - TOP_PAD - reach`) with the picture's own rounding (`snapped_cell`,
//! roll_picture.rs: `((y - top) * scale).round()`), in `f64`. What reaches Slint is a whole number of real pixels
//! counted from the picture's top-left: small, whatever the roll's length.
//!
//! **Work bounded by the view.** Only the headings the layout names for the picture's rows (`headings_in`) exist.
//! The list of words (`roll-heads`) is rewritten only when it changes (another snapshot, another set in view, another
//! scale); while the roll moves only the tops (`roll-head-tops`) change, a number per heading in view.
//!
//! **The floating heading** (the owner's decision "LB45 B", 15 November 2026): while the heading of the slice at the
//! roll's upper edge is scrolled out, a small label at the top left says which slice it is (its name and its count).
//! [`place`] decides it in the same call, from the same rectangles and the same rounding as the headings:
//! - WHICH SLICE: the one the roll's upper edge (the title bar's lower edge) lies in, the last slice whose heading
//!   begins at or above that line ([`slice_at`]). It is not the roll's anchor (`RollSnapshot::anchor`): that is the
//!   first row in view that is COMPLETE, which is already the next slice's while a slice's last row is cut by the edge;
//! - WHETHER IT SHOWS ([`float_shows`], in the picture's real pixels): the slice's own heading is wholly out above
//!   that edge (not one pixel row of it left), and no later slice's heading is nearer than 8 px to the label's box
//!   from below. So a heading rising from below never touches the label: the label goes first, and comes back with
//!   the next slice's name once that heading is out in its turn;
//! - WHERE: its left edge 2 px right of the tiles' left edge as the picture rounds it (`FLOAT_INSET`; the headings' own
//!   `x` and 2 px), so its name begins where the headings' names begin, 16 px from the window's left edge (the owner,
//!   28 November 2026, to "move the box 2 px right": "q2 a"); its right edge the tiles' right edge; its top 8 px under
//!   the roll's upper edge, a whole real pixel that does not change while the roll moves.
//!
//! What reaches the window is `roll-float` (the words and the place: written only when one of them changes, and only
//! while the label shows, so it fades out with the words it had) and `roll-float-on` (whether it shows: one value).
//! The label itself, its measures, its look and its fade, is `FloatHeading` in `ui/roll_heading.slint`.
//!
//! **A click on it** (30 November 2026, the owner: "Clicking on the floating glass folder name in library when scrolled
//! down should return to the top of that folder"): the roll stands at its slice's own heading. Where that heading is,
//! as drawn, is kept here while the label shows ([`float_heading_top`]); `RollView` puts the roll there.
//!
//! **The bottom bar's Up button** (2 December 2026; the owner's NV5, 15 November 2026: "an up button that takes the user
//! to the 1st photo of the currently browsed folder(subfolder, not the whole year's top if opened a huge multilayered
//! folder)"): the same move from the bar, for the slice the roll's top is in, whether or not the label shows
//! ([`up_heading_top`]); the window's `roll-up-ready` says whether there is anywhere to go.
use crate::{
    i18n::tr,
    roll_layout::{Rect, RollLayout},
    roll_model::{CalendarGroup, Category, Cut, RollSnapshot, Shape, Slice, SnapshotContent, TimelineLevel},
    roll_picture::View,
    roll_view::TOP_PAD,
    ui::{MainWindow, RollCard, RollFloat, RollHead},
};
use slint::{Model, ModelRc, VecModel};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Weak},
};

/// Calendar names are shared by cards, headings and spans. The pack also decides the order
/// and punctuation of the fields, including whether a year on its own needs a suffix.
const MONTHS: [&str; 12] = [
    tr_noop!("January"), tr_noop!("February"), tr_noop!("March"), tr_noop!("April"),
    tr_noop!("May"), tr_noop!("June"), tr_noop!("July"), tr_noop!("August"),
    tr_noop!("September"), tr_noop!("October"), tr_noop!("November"), tr_noop!("December"),
];
const WEEKDAYS: [&str; 7] = [
    tr_noop!("Monday"), tr_noop!("Tuesday"), tr_noop!("Wednesday"), tr_noop!("Thursday"),
    tr_noop!("Friday"), tr_noop!("Saturday"), tr_noop!("Sunday"),
];

fn month_name(month: usize) -> &'static str {
    let name = MONTHS[month - 1];
    tr(name)
}

fn year_name(year: i64) -> String {
    tr_format!("{year}", year = year)
}

/// The camera's weekday/date, with the year only when it differs from the current local year.
fn day_name(date: crate::wall_clock::CalendarDate, current_year: i64) -> String {
    let weekday = WEEKDAYS[date.weekday as usize];
    let month = month_name(date.month as usize);
    if date.year == current_year {
        tr_format!("{weekday} {day} {month}", weekday = tr(weekday), day = date.day, month = month)
    } else {
        tr_format!("{weekday} {day} {month} {year}", weekday = tr(weekday), day = date.day, month = month, year = date.year)
    }
}

/// A day's times use camera wall-clock minutes; a shared minute is written just once.
fn day_times((first, last): (i64, i64)) -> String {
    let minute = |time: i64| {
        let minutes = time.rem_euclid(86_400) / 60;
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    };
    let (first, last) = (minute(first), minute(last));
    if first == last { first } else { format!("{first} – {last}") }
}

/// Both the ordinary heading and the floating label take the same worker-made day summary.
fn day_words(snapshot: &RollSnapshot, group: usize, current_year: i64) -> Option<(String, String)> {
    let index = snapshot.order.timeline.as_ref()?;
    let CalendarGroup::Day(date) = index.days.groups.get(group)?.calendar else { return None };
    let name = day_name(date, current_year);
    let Some((photos, span)) = snapshot.group_detail(group) else { return Some((name, String::new())) };
    let folders = index.day_folders.get(group)?;
    let folder_part = if folders.all_phone {
        None
    } else if let Some(folder) = folders.single {
        snapshot.folders.get(&folder).map(|node| node.path.file_name().unwrap_or(node.path.as_os_str()).to_string_lossy().into_owned())
    } else {
        Some(folder_count(folders.count))
    };
    let detail = format!("{} · {}", count_words(photos), day_times(span));
    Some((name, folder_part.map_or_else(|| detail.clone(), |folder| format!("{folder} · {detail}"))))
}

fn heading_count(snapshot: &RollSnapshot) -> usize {
    match snapshot.cut {
        Cut::Folder => snapshot.order.slices.len(),
        Cut::Timeline(TimelineLevel::Days) => snapshot.order.timeline.as_ref().map_or(0, |index| index.days.groups.len()),
        Cut::Timeline(TimelineLevel::Months) => snapshot.order.timeline.as_ref().map_or(0, |index| index.years.groups.len()),
        _ => 0,
    }
}

/// Months' ordinary year headings and floating label share the whole year's count.
fn year_words(snapshot: &RollSnapshot, group: usize) -> Option<(String, String)> {
    let year = snapshot.order.timeline.as_ref()?.years.groups.get(group)?;
    let CalendarGroup::Year(value) = year.calendar else { return None };
    Some((year_name(value), if snapshot.date_progress.complete { count_words(year.ranks.len()) } else { String::new() }))
}

/// The jump list has no separate year heading above the month. For a
/// photo use its displayed day and the known time for the active sort.
/// The provisional placement of an unread camera date supplies no time.
pub(crate) fn jump_label(snapshot: &RollSnapshot, band: usize, item: usize) -> Option<(String, String)> {
    use crate::{library_record::DateSlot, support::SortMethod};
    let same = |name: String| (name.clone(), name);
    if snapshot.cut == Cut::Folder {
        return snapshot.order.slices.get(band).map(name_words).map(same);
    }
    let index = snapshot.order.timeline.as_ref()?;
    if let Some(groups) = snapshot.card_groups() {
        return match groups.groups.get(item)?.calendar {
            CalendarGroup::Month(year, m) => Some(tr_format!("{month} {year}", month = month_name(m as usize), year = year)),
            CalendarGroup::Year(year) => Some(year_name(year)),
            _ => None,
        }.map(same);
    }
    let day = &index.days.groups[index.days.group_at(item)?];
    let (y, m, d) = civil(day.span.0);
    let mut label = format!("{y:04}-{m:02}-{d:02}");
    let mut full = span_words(day.span.0, day.span.0);
    let photo = snapshot.order.photos.get(item)?;
    let record = &snapshot.folders.get(&photo.folder)?.record;
    let row = photo.row as usize;
    let time = match index.sort().0 {
        SortMethod::Modified => record.primary_modified(row).map(crate::wall_clock::wall_clock_secs),
        SortMethod::Created => record.created(row).map(crate::wall_clock::wall_clock_secs),
        _ => match record.date(row) {
            DateSlot::Known(time) if !record.picture_cloud(row) => Some(time),
            _ => None,
        },
    };
    if let Some(time) = time {
        let time = day_times((time, time));
        for text in [&mut label, &mut full] {
            text.push_str(" · ");
            text.push_str(&time);
        }
    }
    Some((label, full))
}

fn card_words(snapshot: &RollSnapshot, group: usize) -> Option<(String, String)> {
    let group = snapshot.card_groups()?.groups.get(group)?;
    let name = match group.calendar {
        CalendarGroup::Month(_, month) => month_name(month as usize).to_owned(),
        CalendarGroup::Year(year) => year_name(year),
        _ => return None,
    };
    let detail = if !snapshot.date_progress.complete { String::new() }
        else if group.only_cloud { tr_plural!(group.ranks.len(), "1 photo (only in the cloud)", "{n} photos (only in the cloud)") }
        else { count_words(group.ranks.len()) };
    Some((name, detail))
}

/// `1 photo`, `412 photos`, `12345 photos`: the number in plain digits, as every number the app shows (the owner,
/// 19 November 2026: "DO NOT use commas for ANY numbers it is unnecessary").
pub(crate) fn count_words(photos: usize) -> String {
    tr_plural!(photos, "1 photo", "{n} photos")
}

fn folder_count(folders: usize) -> String {
    tr_plural!(folders, "1 folder", "{n} folders")
}

/// The year, month (1 to 12) and day of a date key. The key is `support::exif_datetime_epoch`'s: seconds counted
/// from 1970 with no time zone (the camera's own clock), so the day is the day the camera wrote.
fn civil(key: i64) -> (i64, usize, i64) {
    let z = key.div_euclid(86_400) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month as usize, doy - (153 * mp + 2) / 5 + 1)
}

/// The span from the first date key to the last, in the shortest form that names both ends without repeating what
/// they share: `26 October 2026`, `24 – 25 October 2026`, `30 October – 2 November 2026`,
/// `30 December 2026 – 2 January 2027` (an en dash with a space each side).
pub(crate) fn span_words(first: i64, last: i64) -> String {
    let ((y0, m0, d0), (y1, m1, d1)) = (civil(first), civil(last));
    let month = month_name(m1);
    if y0 != y1 {
        tr_format!("{day0} {month0} {year0} – {day1} {month1} {year1}",
            day0 = d0, month0 = month_name(m0), year0 = y0, day1 = d1, month1 = month, year1 = y1)
    } else if m0 != m1 {
        tr_format!("{day0} {month0} – {day1} {month1} {year}",
            day0 = d0, month0 = month_name(m0), day1 = d1, month1 = month, year = y1)
    } else if d0 != d1 {
        tr_format!("{day0} – {day1} {month} {year}", day0 = d0, day1 = d1, month = month, year = y1)
    } else {
        tr_format!("{day} {month} {year}", day = d1, month = month, year = y1)
    }
}

/// A Folder group's name: the shoot's own photos by the shoot's folder's name, its Picks and its Exports by their
/// category alone, with no slash and no shoot name (the owner, 27 November 2026: "just naming it's category would give
/// enough information"). A folder of an expanded group by its words ([`part_words`]).
pub(crate) fn name_words(slice: &Slice) -> String {
    match slice.shape {
        Shape::Folder { part, .. } => slice.parts.get(part).map_or_else(String::new, |p| part_words(&p.path)),
        _ => category_words(slice.category).map_or_else(|| slice.name.to_string(), str::to_owned),
    }
}

/// One folder of a group in words, as its heading reads when the group is expanded and as its line reads in the hint's
/// tooltip: its path from the folder that holds the group, with slashes ("/ day1", "/ Picks / export"; the owner, 27
/// November 2026: "in the expanded view the path does matter so the slash should stay"). The photos lying directly in
/// that folder itself (the model's path "/") read "(this folder)", in the app's language (the owner, 27 November 2026:
/// "\"(this folder)\" (no slash needed as is not nested)").
fn part_words(path: &str) -> String {
    if path == "/" { tr("(this folder)").to_owned() } else { path.to_owned() }
}

/// The category's word ("Picks", "Exports"); `None` for a shoot's own photos, which go by the shoot's name.
fn category_words(category: Category) -> Option<&'static str> {
    match category {
        Category::Own => None,
        Category::Picks => Some(tr("Picks")),
        Category::Exports => Some(tr("Exports")),
    }
}

/// How many photos a slice's heading counts: an expanded group's heading counts the whole group.
fn heading_photos(slice: &Slice) -> usize {
    match slice.shape {
        Shape::Open { photos } => photos,
        _ => slice.ranks.len(),
    }
}

/// The hint on a group made of more than one folder that gives it photos ("3 folders"), on its heading whether it is
/// combined or expanded; empty otherwise (a group of one folder shows neither the hint nor the arrow). The number is
/// exactly the folders the expanded group shows.
fn has_hint(slice: &Slice) -> bool {
    slice.parts.len() > 1 && !matches!(slice.shape, Shape::Folder { .. })
}

pub(crate) fn hint_words(slice: &Slice) -> String {
    if has_hint(slice) { folder_count(slice.parts.len()) } else { String::new() }
}

/// The hint's tooltip: one line for each folder, as its heading reads when the group is expanded, in the same order.
pub(crate) fn tip_words(slice: &Slice) -> String {
    if !has_hint(slice) { return String::new(); }
    slice.parts.iter().map(|p| part_words(&p.path)).collect::<Vec<_>>().join("\n")
}

/// The detail's words: the count, then, once the slice's dates are in (`dates_settled`) and at least one photo has
/// a date, ` · ` and the span. While the dates are still being read it is the count alone: no place-holder.
pub(crate) fn detail_words(photos: usize, span: Option<(i64, i64)>, settled: bool) -> String {
    match span.filter(|_| settled) {
        Some((first, last)) => format!("{} · {}", count_words(photos), span_words(first, last)),
        None => count_words(photos),
    }
}

/// The floating heading's measures that decide its place and its rule, in app px (the drawing's; the rest are
/// `FloatHeading`'s, ui/roll_heading.slint): its top under the roll's upper edge, its height, and how near a slice's
/// heading may come to its box from below.
const FLOAT_TOP: f64 = 8.0;
const FLOAT_H: f64 = 28.0;
const FLOAT_CLEAR: f64 = 8.0;
/// The box's left edge right of the tiles' left edge: its name 10 px inside the box then begins 12 px right of the tiles'
/// left edge, as a heading's name (`RollHeading`).
const FLOAT_INSET: f64 = 2.0;

/// The floating heading's words for a slice: the shoot's name as its bold part always, then in its grey part the
/// category and the group's count for Picks and Exports ("Exports, 233 photos"), the count alone for the shoot's own
/// group (the owner, 27 November 2026, to "the floating heading keeps the shoot's name as its bold part and puts the
/// category in its grey part beside the count": "yes"). Inside an expanded group's folder the grey part is that
/// folder's words as its heading has them ([`part_words`]) and its own count ("/ Picks / export, 193 photos", the
/// owner's pick of 27 November 2026: "\"Trip 2026 / Picks / export, 193 photos\" (as built)"; "(this folder), 12
/// photos" for the photos lying directly in the shoot's folder). No dates. With no folder above the group (the Library
/// opened on a Picks folder) the bold part is the category's word and the grey part the count.
pub(crate) fn float_words(slice: &Slice) -> (String, String) {
    let word = category_words(slice.category);
    let bold = match (word, &slice.holder) {
        (None, _) => slice.name.to_string(),
        (Some(_), Some(holder)) => holder.to_string(),
        (Some(word), None) => word.to_owned(),
    };
    let count = count_words(heading_photos(slice));
    let grey = match (slice.shape, word) {
        (Shape::Folder { .. }, _) => tr_format!("{label}, {count}", label = name_words(slice), count = count),
        (_, Some(word)) if slice.holder.is_some() => tr_format!("{label}, {count}", label = word, count = count),
        _ => count,
    };
    (bold, grey)
}

/// The group a heading with a hint stands for, as the window shows it: the full path of the folder that heads it, its
/// category, and its heading's top in the roll (app px) in the snapshot the headings were drawn from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeadGroup {
    pub(crate) folder: Arc<std::path::PathBuf>,
    pub(crate) category: Category,
    pub(crate) y: f64,
}

/// The group of row `row` of the headings the window holds now (`roll_groups`: a click on a heading's hint). Taken
/// from the headings as drawn, never from a newer snapshot the window has not drawn yet; `None` for a heading with no
/// hint.
pub(crate) fn shown_group(row: usize) -> Option<HeadGroup> {
    SHOWN.with(|shown| shown.borrow().as_ref().filter(|s| s.cut == Cut::Folder).and_then(|s| s.groups.get(row).cloned().flatten()))
}

/// The group of each heading in view that has a hint (`shown_group`).
fn head_groups(snapshot: &RollSnapshot, slices: &[usize], rects: &[Rect]) -> Vec<Option<HeadGroup>> {
    if snapshot.cut != Cut::Folder { return Vec::new(); }
    slices.iter().zip(rects).map(|(&ix, r)| {
        let slice = snapshot.order.slices.get(ix)?;
        has_hint(slice).then_some(())?;
        Some(HeadGroup { folder: snapshot.folders.get(&slice.root)?.path.clone(), category: slice.category, y: r.y })
    }).collect()
}

/// The slice the line `y` of the roll lies in: the last of `count` slices whose heading begins at or above `y`
/// (`heading_y`: a heading's top). `None` above the first heading.
///
/// `in_view` are the slices whose headings the picture holds, in order, for a picture that begins at or above `y`:
/// every heading before the first of them ended above the picture and every one after the last begins below it, so
/// when there is one the answer is among them or just before them. When the picture holds no heading (one tall slice
/// fills it) the answer is `last`, the slice of the frame before, as long as the line is still inside it; only a jump
/// is searched for (`FLOAT_SEARCHES`), by halving.
pub(crate) fn slice_at(heading_y: impl Fn(usize) -> Option<f64>, count: usize, y: f64, in_view: &[usize], last: Option<usize>) -> Option<usize> {
    let begins = |i: usize| i < count && heading_y(i).is_some_and(|top| top <= y);
    if let Some(&first) = in_view.first() {
        return in_view.iter().rev().copied().find(|&i| begins(i)).or_else(|| first.checked_sub(1).filter(|&i| i < count));
    }
    if let Some(i) = last.filter(|&i| begins(i) && !begins(i + 1)) {
        return Some(i);
    }
    FLOAT_SEARCHES.with(|n| n.set(n.get() + 1));
    let (mut low, mut high) = (0, count); // `low` ends as the first slice that does not begin at or above `y`
    while low < high {
        let mid = low + (high - low) / 2;
        if begins(mid) {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low.checked_sub(1)
}

/// Whether the floating heading shows. All in real pixels counted down from the picture's top, each rounded as the
/// headings are placed: `own_bottom` the lower edge of its slice's own heading, `edge` the roll's upper edge (the
/// title bar's lower edge), `box_bottom` the label's lower edge, `later_tops` the tops of the later slices' headings
/// in the picture, `clear` the 8 px a heading must keep from the label's box.
pub(crate) fn float_shows(own_bottom: f64, edge: f64, box_bottom: f64, clear: f64, later_tops: impl IntoIterator<Item = f64>) -> bool {
    own_bottom <= edge && later_tops.into_iter().all(|top| top - box_bottom >= clear)
}

/// The floating heading for the picture `v` shows of `snapshot`: its slice and its place (`x`, `y`, `w` in real
/// pixels of the picture, as `RollFloat` has them), or `None` when it does not show. `top` is the picture's top;
/// `slices` and `rects` are the headings in the picture, as [`place`] found them.
fn float_at(snapshot: &RollSnapshot, v: &View, top: f64, slices: &[usize], rects: &[Rect]) -> Option<(usize, [i32; 3])> {
    let count = heading_count(snapshot);
    if count == 0 {
        return None;
    }
    let layout = &snapshot.layout;
    let at = slice_at(|i| layout.heading_rect(i).map(|r| r.y), count, top + v.reach, slices, FLOAT_SLICE.with(Cell::get));
    FLOAT_SLICE.with(|s| s.set(at));
    let at = at?;
    let own = layout.heading_rect(at)?;
    // A heading's lower edge is its tiles' first row's top: rounded as `place` rounds it, as the picture does.
    let bottom = |r: &Rect| ((r.y + r.h - top) * v.scale).round();
    let y = ((v.reach + FLOAT_TOP) * v.scale).round();
    let later = slices.iter().zip(rects).filter(|(slice, _)| **slice > at).map(|(_, r)| bottom(r) - (r.h * v.scale).round());
    if !float_shows(bottom(&own), (v.reach * v.scale).round(), y + (FLOAT_H * v.scale).round(), FLOAT_CLEAR * v.scale, later) {
        return None;
    }
    let x = (own.x * v.scale).round() + (FLOAT_INSET * v.scale).round();
    Some((at, [x as i32, y as i32, (((own.x + own.w) * v.scale).round() - x) as i32]))
}

/// Where the Up button brings the roll: the top of the heading of the slice the roll's top is in, or `None` when the roll
/// already stands there (within `near`, half a real pixel) or there is no heading (`count` 0: All photos, Years). The
/// roll stands at a slice when its position `pos` is its heading's top (`Seek::Heading`: the heading `TOP_PAD` under
/// the roll's upper edge, as the first heading at the very top), so the slice is the last whose heading begins at or
/// above `pos`. `float` is the slice the floating heading found for the line `TOP_PAD` higher ([`slice_at`]): that
/// slice or the one before it (a heading is taller than `TOP_PAD`), so no search is made here.
pub(crate) fn up_at(heading_y: impl Fn(usize) -> Option<f64>, count: usize, pos: f64, near: f64, float: Option<usize>) -> Option<f64> {
    let y = |i: usize| if i < count { heading_y(i) } else { None };
    let mut at = float.unwrap_or(0);
    if y(at + 1).is_some_and(|top| top <= pos + near) {
        at += 1;
    }
    let top = y(at)?;
    (top <= pos + near && pos - top >= near).then_some(top)
}

/// Hands the floating heading to the window: whether it shows, and, while it shows, its words and its place when
/// one of them is not what the window holds. While it does not show the words are left as they were (it fades out
/// with them).
fn show_float(app: &MainWindow, snapshot: &RollSnapshot, float: Option<(usize, [i32; 3])>, current_year: i64) {
    let Some((ix, [x, y, w])) = float else {
        if app.get_roll_float_on() {
            app.set_roll_float_on(false);
        }
        return;
    };
    FLOAT.with(|known| {
        let mut known = known.borrow_mut();
        let held = app.get_roll_float();
        // The words are made again only for another snapshot, another slice or another place (or another window).
        if !known.as_ref().is_some_and(|(revision, cut, year, slice, float)| *revision == snapshot.revision && *cut == snapshot.cut && *year == current_year && *slice == ix && *float == held && (held.x, held.y, held.w) == (x, y, w)) {
            let (name, detail) = match snapshot.cut {
                Cut::Folder => float_words(&snapshot.order.slices[ix]),
                Cut::Timeline(TimelineLevel::Days) => day_words(snapshot, ix, current_year).unwrap_or_default(),
                Cut::Timeline(TimelineLevel::Months) => year_words(snapshot, ix).unwrap_or_default(),
                _ => return,
            };
            let now = RollFloat { name: name.into(), detail: detail.into(), x, y, w };
            if now != held {
                FLOAT_REWRITES.with(|n| n.set(n.get() + 1));
                app.set_roll_float(now.clone());
            }
            *known = Some((snapshot.revision, snapshot.cut, current_year, ix, now));
        }
    });
    if !app.get_roll_float_on() {
        app.set_roll_float_on(true);
    }
}

/// What the window shows now: the list is rewritten only when one of these changes.
struct Shown {
    revision: u64,
    cut: Cut,
    year: i64,
    scale: f64,
    slices: Vec<usize>,
    /// Each heading's group, for a click on its hint (`shown_group`).
    groups: Vec<Option<HeadGroup>>,
    heads: Rc<VecModel<RollHead>>,
    tops: Rc<VecModel<i32>>,
}

struct ShownCards {
    content: Weak<SnapshotContent>,
    view: View,
    revision: u64,
    cut: Cut,
    items: Vec<usize>,
    cards: Rc<VecModel<RollCard>>,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static CARDS: RefCell<Option<ShownCards>> = const { RefCell::new(None) };
    #[cfg(test)]
    static CARD_PLACEMENTS: Cell<usize> = const { Cell::new(0) };
    pub(crate) static CARD_WORK: Cell<usize> = const { Cell::new(0) };
    pub(crate) static CARD_REWRITES: Cell<usize> = const { Cell::new(0) };
    /// How many times the list of headings was rewritten (a counting row: only when the set in view changes).
    pub(crate) static REWRITES: Cell<usize> = const { Cell::new(0) };
    /// Headings whose words were made (a counting row: bounded by the view).
    pub(crate) static HEAD_WORK: Cell<usize> = const { Cell::new(0) };
    /// Rows of the heading list updated in place (a counting row: the same headings in view, new words).
    pub(crate) static HEAD_UPDATES: Cell<usize> = const { Cell::new(0) };
    /// The floating heading as it was last made: the snapshot's revision, the slice, and what the window was given.
    #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
    static FLOAT: RefCell<Option<(u64, Cut, i64, usize, RollFloat)>> = const { RefCell::new(None) };
    /// The slice the roll's upper edge lay in at the last frame (`slice_at`'s `last`).
    static FLOAT_SLICE: Cell<Option<usize>> = const { Cell::new(None) };
    /// While the floating heading shows: the top of its slice's own heading in the roll, in the picture drawn last.
    static FLOAT_HEADING: Cell<Option<f64>> = const { Cell::new(None) };
    /// Where the Up button brings the roll ([`up_at`]), in the picture drawn last.
    static UP_HEADING: Cell<Option<f64>> = const { Cell::new(None) };
    /// How many times the floating heading's words or place were written to the window (a counting row).
    pub(crate) static FLOAT_REWRITES: Cell<usize> = const { Cell::new(0) };
    /// How many times the floating heading's slice was searched for (a counting row: only after a jump).
    pub(crate) static FLOAT_SEARCHES: Cell<usize> = const { Cell::new(0) };
}

/// Places the headings of the slices in the picture `v` shows of `snapshot`. Called by `RollView::render` in the
/// call that hands the picture to the window, with the picture's own `View`.
pub(crate) fn place(app: &MainWindow, snapshot: &RollSnapshot, v: &View) {
    let year = if matches!(snapshot.cut, Cut::Timeline(TimelineLevel::Days)) {
        crate::wall_clock::calendar_date(crate::wall_clock::wall_clock_secs(std::time::SystemTime::now())).year
    } else { 0 };
    place_in_year(app, snapshot, v, year);
}

fn place_in_year(app: &MainWindow, snapshot: &RollSnapshot, v: &View, current_year: i64) {
    // The picture's top and range, as `Picture::draw` makes them.
    let top = v.pos - TOP_PAD - v.reach;
    show_cards(app, snapshot, v, top);
    let mut slices = Vec::new();
    let mut rects = Vec::new();
    let count = heading_count(snapshot);
    if count != 0 {
        for slice in snapshot.layout.headings_in(top..top + v.reach + v.height) {
            if let (Some(r), true) = (snapshot.layout.heading_rect(slice), slice < count) {
                slices.push(slice);
                rects.push(r);
            }
        }
    }
    // The tiles' first row begins at the rectangle's bottom: that edge is rounded as the picture rounds a tile's
    // top, and the heading's top is its own height above it (28 px is whole real pixels at every scale Windows
    // offers), so the heading ends exactly where its tiles begin.
    let tops = rects.iter().map(|r| (((r.y + r.h - top) * v.scale).round() - (r.h * v.scale).round()) as i32);
    let float = float_at(snapshot, v, top, &slices, &rects);
    FLOAT_HEADING.with(|h| h.set(float.and_then(|(ix, _)| snapshot.layout.heading_rect(ix)).map(|r| r.y)));
    let up = up_at(|i| snapshot.layout.heading_rect(i).map(|r| r.y), count, v.pos, 0.5 / v.scale, FLOAT_SLICE.with(Cell::get));
    UP_HEADING.with(|h| h.set(up));
    if app.get_roll_up_ready() != up.is_some() {
        app.set_roll_up_ready(up.is_some());
    }
    show_float(app, snapshot, float, current_year);
    SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        if let Some(s) = shown.as_ref().filter(|s| {
            s.revision == snapshot.revision && s.cut == snapshot.cut && s.year == current_year && s.scale == v.scale && s.slices == slices && app.get_roll_heads() == ModelRc::from(s.heads.clone())
        }) {
            for (i, y) in tops.enumerate() {
                if s.tops.row_data(i) != Some(y) {
                    s.tops.set_row_data(i, y);
                }
            }
            return;
        }
        let heads: Vec<RollHead> = slices
            .iter()
            .zip(&rects)
            .map(|(&ix, r)| {
                let x = (r.x * v.scale).round();
                let mut head = match snapshot.cut {
                    Cut::Folder => {
                        let slice = &snapshot.order.slices[ix];
                        RollHead {
                            name: name_words(slice).into(),
                            detail: detail_words(heading_photos(slice), slice.date_span, slice.dates_settled).into(),
                            hint: hint_words(slice).into(),
                            tip: tip_words(slice).into(),
                            open: matches!(slice.shape, Shape::Open { .. }),
                            part: matches!(slice.shape, Shape::Folder { .. }),
                            ..Default::default()
                        }
                    }
                    Cut::Timeline(TimelineLevel::Days) => {
                        let (name, detail) = day_words(snapshot, ix, current_year).unwrap_or_default();
                        RollHead { name: name.into(), detail: detail.into(), ..Default::default() }
                    }
                    Cut::Timeline(TimelineLevel::Months) => {
                        let (name, detail) = year_words(snapshot, ix).unwrap_or_default();
                        RollHead { name: name.into(), detail: detail.into(), ..Default::default() }
                    }
                    _ => RollHead::default(),
                };
                head.x = x as i32;
                head.w = (((r.x + r.w) * v.scale).round() - x) as i32;
                head
            })
            .collect();
        HEAD_WORK.with(|n| n.set(n.get() + heads.len()));
        // THE SAME HEADINGS IN VIEW, NEW WORDS (another snapshot: dates read, a count changed, a group cut): the rows the
        // window holds are updated in place, only those whose words or place differ, so each heading's element lives on.
        // Replacing the list makes Slint destroy and make again every heading, and with it the hint's pointer area: a
        // press on the hint before a rewrite and its release after it would be no click, and its tooltip would be cut
        // before its wait ends (the GROUPS review's R1, 27 November 2026: while a folder's dates are read the roll
        // publishes about once a frame). The list is replaced only when the set in view changes.
        if let Some(s) = shown.as_mut().filter(|s| s.cut == snapshot.cut && s.slices == slices
            && app.get_roll_heads() == ModelRc::from(s.heads.clone())
            && s.heads.row_count() == heads.len()) {
            for (row, head) in heads.into_iter().enumerate() {
                if s.heads.row_data(row).as_ref() != Some(&head) {
                    HEAD_UPDATES.with(|n| n.set(n.get() + 1));
                    s.heads.set_row_data(row, head);
                }
            }
            for (row, y) in tops.enumerate() {
                if s.tops.row_data(row) != Some(y) { s.tops.set_row_data(row, y); }
            }
            s.revision = snapshot.revision;
            s.year = current_year;
            s.scale = v.scale;
            s.groups = head_groups(snapshot, &slices, &rects);
            return;
        }
        REWRITES.with(|n| n.set(n.get() + 1));
        let (heads, tops) = (Rc::new(VecModel::from(heads)), Rc::new(VecModel::from(tops.collect::<Vec<_>>())));
        app.set_roll_head_tops(ModelRc::from(tops.clone()));
        app.set_roll_heads(ModelRc::from(heads.clone()));
        let groups = head_groups(snapshot, &slices, &rects);
        *shown = Some(Shown { revision: snapshot.revision, cut: snapshot.cut, year: current_year, scale: v.scale, slices, groups, heads, tops });
    });
}

/// Card labels use logical lengths, snapped from the GPU's physical edges and relative to the
/// same picture origin as headings. Keep a card while its label line alone is still in view.
fn show_cards(app: &MainWindow, snapshot: &RollSnapshot, v: &View, top: f64) {
    let Some(groups) = snapshot.card_groups() else {
        CARDS.with(|known| known.borrow_mut().take());
        if app.get_roll_cards().row_count() != 0 { app.set_roll_cards(ModelRc::default()); }
        return;
    };
    let year = matches!(snapshot.cut, Cut::Timeline(TimelineLevel::Years));
    let label_room = if year { 31.0 } else { 30.0 };
    CARDS.with(|known| {
        let mut known = known.borrow_mut();
        // A render for another part of the window can reuse this view's completed label placement.
        let displayed = app.get_roll_cards();
        if known.as_ref().is_some_and(|s| s.content.as_ptr() == Arc::as_ptr(&snapshot.content)
            && s.revision == snapshot.revision && s.cut == snapshot.cut && s.view == *v
            && displayed == ModelRc::from(s.cards.clone())) {
            return;
        }
        #[cfg(test)]
        CARD_PLACEMENTS.with(|n| n.set(n.get() + 1));
        let items: Vec<_> = snapshot.layout.rows_in(top - label_room..top + v.reach + v.height)
            .into_iter().flat_map(|row| row.ranks).filter(|&item| item < groups.groups.len()).collect();
        let same_set = known.as_ref().is_some_and(|s| s.cut == snapshot.cut && s.items == items
            && displayed == ModelRc::from(s.cards.clone()));
        let same_words = same_set && known.as_ref().is_some_and(|s| s.revision == snapshot.revision
            && s.content.as_ptr() == Arc::as_ptr(&snapshot.content));
        let cards: Vec<_> = items.iter().enumerate().filter_map(|(row, &item)| {
            let r = snapshot.layout.tile_rect(item)?;
            let (name, detail) = if same_words {
                let old = known.as_ref()?.cards.row_data(row)?;
                (old.name, old.detail)
            } else {
                CARD_WORK.with(|n| n.set(n.get() + 1));
                let (name, detail) = card_words(snapshot, item)?;
                (name.into(), detail.into())
            };
            let x = (r.x * v.scale).round();
            let y = ((r.y - top) * v.scale).round();
            Some(RollCard { name, detail, year,
                x: (x / v.scale) as f32, y: (y / v.scale) as f32,
                w: ((((r.x + r.w) * v.scale).round() - x) / v.scale) as f32,
                h: ((((r.y + r.h - top) * v.scale).round() - y) / v.scale) as f32 })
        }).collect();
        if same_set {
            let s = known.as_mut().unwrap();
            let mut changed = false;
            for (row, card) in cards.into_iter().enumerate() {
                if s.cards.row_data(row).as_ref() != Some(&card) {
                    s.cards.set_row_data(row, card);
                    changed = true;
                }
            }
            if changed { CARD_REWRITES.with(|n| n.set(n.get() + 1)); }
            s.content = Arc::downgrade(&snapshot.content);
            s.view = *v;
            s.revision = snapshot.revision;
        } else {
            let cards = Rc::new(VecModel::from(cards));
            // Switching between photo levels with an already empty model publishes nothing.
            if cards.row_count() != 0 || app.get_roll_cards().row_count() != 0 {
                app.set_roll_cards(ModelRc::from(cards.clone()));
                CARD_REWRITES.with(|n| n.set(n.get() + 1));
            }
            *known = Some(ShownCards { content: Arc::downgrade(&snapshot.content), view: *v,
                revision: snapshot.revision, cut: snapshot.cut, items, cards });
        }
    });
}

/// While the floating heading shows: the top of its slice's own heading in the roll (roll px), as the picture on screen
/// was drawn (a click on the label: `RollView`'s `Seek::Heading`). `None` while it does not show.
pub(crate) fn float_heading_top() -> Option<f64> {
    FLOAT_HEADING.with(Cell::get)
}

/// Where a click on the bottom bar's Up button brings the roll ([`up_at`]); `None` while the button is held.
pub(crate) fn up_heading_top() -> Option<f64> {
    UP_HEADING.with(Cell::get)
}

/// The roll's session ended: no headings and no floating heading are left on the window.
pub(crate) fn clear(app: &MainWindow) {
    SHOWN.with(|shown| shown.borrow_mut().take());
    CARDS.with(|shown| shown.borrow_mut().take());
    if app.get_roll_cards().row_count() != 0 { app.set_roll_cards(ModelRc::default()); }
    FLOAT.with(|known| known.borrow_mut().take());
    FLOAT_SLICE.with(|s| s.set(None));
    FLOAT_HEADING.with(|h| h.set(None));
    UP_HEADING.with(|h| h.set(None));
    if app.get_roll_up_ready() {
        app.set_roll_up_ready(false);
    }
    if app.get_roll_float_on() {
        app.set_roll_float_on(false);
    }
    if app.get_roll_float() != RollFloat::default() {
        app.set_roll_float(RollFloat::default());
    }
    if app.get_roll_heads().row_count() > 0 {
        app.set_roll_heads(ModelRc::default());
        app.set_roll_head_tops(ModelRc::default());
    }
}

#[cfg(test)]
#[path = "roll_headings_tests.rs"]
mod tests;
