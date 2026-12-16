//! THE TITLE BAR'S ROW OF FOLDERS (22 November 2026; Settings, DEVELOPER, "Title bar": ways A and B, for the owner to
//! compare). In those ways "where am I" is the current photo's path as a row of names, a "›" after each folder's
//! (toolbar.slint, `TbRowItem`): in the photo view from the drive to the file's name, the photo's folder the ACTIVE one;
//! in the Library from the drive to the outlined photo's folder (no file's name), the folder the Library is open on the
//! active one (the main session's readings P4 and P5).
//!
//! - [`crumbs`]: the names and each one's full path, published with today's three path tiers ([`set_crumbs`]), so the
//!   row and today's words always describe the same photo. While the Library is shown the published names are those
//!   of the OUTLINED photo's folder ([`tick`]); the photo view's are kept and come back with it.
//! - [`items`]: which names show when the row does not fit (P3): the names OLDER than the active folder leave first, one
//!   by one, and a "…" stands where they were; then the names between the active folder and the last; the active
//!   folder and the last name stay (the last is cut by the text's own elide as today's backstop). Every width is
//!   measured by Slint at the row's own font the moment Rust asks ([`measure_at`]), the active folder's name at the
//!   SemiBold it is drawn in (`TbRow.active-weight`); Rust only adds them up as the row's layout does.
//! - [`limit_name`] limits a folder to [`NAME_LIMIT`] characters (22 November 2026). [`limit_file_name`] limits the
//!   photo's name to [`FILE_NAME_LIMIT`] in both the row and the one-line path, keeping its extension after "…"
//!   (16 December 2026). A whole name below means the name as shown, including that cut. Paths for actions and
//!   hover text keep their original names.
//! - [`template`]: the file's name takes the room of its PATTERN (every digit as the widest digit), so the piece and its
//!   neighbours stand still while a folder of same-pattern names is browsed.
//! - [`caps`]: when the names of a row do not fit, the room they share, so the last name always keeps drawable room.
//! - [`narrowest`]: when even that leaves a name less than its first letter and its "…", the active folder leaves the
//!   row too, then the "…": the last name stands alone, cut, and nothing is drawn outside the piece. Since message 876
//!   (below) [`decide`] hands both the shortest row alone ("…" and the last name) in a bar too narrow for it, so the
//!   last name is the only one cut.
//! - THE THREE NUMBERS LEAVE FIRST (the owner, 6 December 2026, message 856: "8 the 3 numbers"): [`decide`] keeps the
//!   title bar's numbers only while the row, beside them, shows whole every name [`items`] keeps (the "…", the open
//!   folder's name and the photo's name, none cut by [`caps`] or gone to [`narrowest`]); else it decides the row for the
//!   room without them and the bar takes them out (`TbRow.nums-fit`). Since message 871 of the same day only the picks
//!   and the rejects leave by that rule: the photo counter stays while the row's shortest form that shows the photo's
//!   name whole ([`shortest`]: the "…" and that name) fits in the room beside it alone (`TbRow.pos-fit`), so it leaves
//!   once and comes back at the same width; meanwhile the row is decided for that room by [`beside_counter`] (message 874,
//!   "A with the fault corrected"): the photo's name keeps its whole room and the open folder's name takes what is left,
//!   cut, then into the "…" ([`caps`] and [`narrowest`] are not used beside the counter alone). WITH NO NUMBER LEFT
//!   (message 876, "B": "the same rule as beside the counter") the last name keeps its whole room too while the
//!   shortest form fits the free room: after a mounted counter has left (`TbRow.counter-on`) the row is that shortest
//!   form, the open folder staying in the "…"; with no counter mounted the open folder gives way by [`beside_counter`]'s
//!   rule in the free room (both the main session's readings); narrower, [`narrowest`] on the shortest row.
//! - [`decide`]: the row as shown (the piece is as wide as it, in 16 px tiers: toolbar.slint, `row-hug`), written only
//!   when it changes. It runs in the same call that publishes the names ([`set_crumbs`], and [`tick`] for the Library's),
//!   so the first frame that draws new names draws them already decided (the owner, 24 November 2026: "the title bar
//!   flashes badly when scrolling through the photos - it seems like there's a frame of the file path at full length
//!   then one at the shortened length"), and again each tick, for a change of the bar's room.
//! - THE ARROWS (1 December 2026; the owner: "the dropdown arrow should no longer only always stay on the active
//!   folder but show as a hover on every folder level"): the "›" after a folder's name is that folder's arrow, the way
//!   into the menu of the folders inside it (`row_menu.rs`). Every folder's item keeps the room of its arrow's part
//!   ([`Gaps`], the numbers of `TbRow` in structs.slint), and Rust counts it in the row's width ([`width_of`]). EVERY
//!   FOLDER OF THE ROW HAS ITS ARROW, whether or not it holds folders ([`item_model`]; the owner, 2 December 2026,
//!   asked whether the folder being viewed should always have its own arrow: "yes"; and their decision that every
//!   folder in the row has its arrow, which the Library's last folder, the outlined photo's below the Library's own,
//!   did not follow until "group 2 fix all" the same day); where it holds none, its menu is the action rows alone.
//!   Every folder's menu holds the action rows under its list, at every level (the owner, 2 December 2026:
//!   "the menu items should ALWAYS stay there no matter how long the folder list is"), and they act on that menu's
//!   own folder ("the folder where the menu is opened from").
//! - THE LIST BEHIND A "…": the names it stands for ([`gone`], nearest first; [`fill_list`] writes it the moment the
//!   list opens). The menus are closed here when what they are about changes ([`decide`]): the list when the row's
//!   names change, a folder's menu when the active folder does or when that folder is no longer in the path.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui;

/// The room inside the piece at each end of the row: the counter's (`HudChip`'s `pad` as glass, `Theme.space-2h`).
pub(crate) const END_PAD: f32 = 10.0;
/// The row's two ends.
pub(crate) const ROW_ENDS: f32 = 2.0 * END_PAD;
/// A row fits with 4 px to spare, today's rule for the path's tiers (`hudclip.path-shown`: "measured + 4px ≤ cap"), so the
/// layout's own rounding never cuts the last name. The piece is the row's width plus these 4 px, the names centred (the
/// counter's frame has the same 4 px: `HudChip`'s stable width).
pub(crate) const SLACK: f32 = 4.0;
/// The piece's least room, its ends included (toolbar.slint, `pill-cap`'s floor: the piece is never narrower, and leaves
/// the bar where the bar has less for it).
pub(crate) const MIN_PIECE: f32 = 60.0;
/// What stands after a folder's name, in px of the interface: the three numbers of `TbRow` (structs.slint, where they
/// live; [`gaps`] reads them), by which `TbRowItem` draws: the name's highlight runs `name_after` past the name, the
/// arrow's part is `arrow` wide, and `next` is the room before the next name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gaps {
    pub name_after: f32,
    pub arrow: f32,
    pub next: f32,
}

/// The row's three numbers as the window has them.
pub(crate) fn gaps(app: &ui::MainWindow) -> Gaps {
    let row = app.global::<ui::TbRow>();
    Gaps { name_after: row.get_name_after(), arrow: row.get_arrow_w(), next: row.get_next_gap() }
}

/// A folder's name is shown at most this many characters as a person counts them, then "…" (the owner, 22 November
/// 2026: "give folder name a length limit characters beyond the limit turns ..."). A character is a grapheme cluster
/// (a letter with its combining marks, an emoji with its joiners); a full-width one counts as two, so that a cut name is
/// about as wide whatever the script.
pub(crate) const NAME_LIMIT: usize = 24;

/// At 1536 logical px the generated trips photo keeps all three numbers through 57 in the glass row
/// and 45 in legacy blur. Round the smaller down to a multiple of four (16 December 2026).
pub(crate) const FILE_NAME_LIMIT: usize = 44;

/// One character's count toward either limit: 2 for a full-width (East Asian wide, or emoji) cluster, else 1.
fn count_of(g: &str) -> usize {
    if g.width() >= 2 { 2 } else { 1 }
}

/// Reserve the suffix first. A full-width character that would cross the limit leaves with the cut part.
/// The ellipsis is extra, so cutting the result again replaces it with itself.
fn limited(name: &str, limit: usize, suffix_at: usize) -> String {
    let (beginning, suffix) = name.split_at(suffix_at);
    let mut used: usize = suffix.graphemes(true).map(count_of).sum();
    for (i, g) in beginning.grapheme_indices(true) {
        used += count_of(g);
        if used > limit {
            return format!("{}…{suffix}", &beginning[..i]);
        }
    }
    name.to_string()
}

pub(crate) fn limit_name(name: &str) -> String {
    limited(name, NAME_LIMIT, name.len())
}

/// Keep the last dot and a short extension. A final "…" can be the cut through a longer extension
/// (e.g. ".abcdef" shortened to ".ab…"), so never reinterpret that cut as a new extension.
fn limit_file_name(name: &str) -> String {
    let suffix_at = name.rsplit_once('.')
        .filter(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && !ext.contains(char::is_whitespace)
            && ext.graphemes(true).take(6).count() <= 5)
        .map_or(name.len(), |(stem, _)| stem.len());
    if name.strip_suffix('…').is_some_and(|before| before.graphemes(true).map(count_of).sum::<usize>() == FILE_NAME_LIMIT) {
        return name.to_string();
    }
    limited(name, FILE_NAME_LIMIT, suffix_at)
}

/// `name` with every ASCII digit as `digit`: a file name's pattern ("IMG_1017.JPG" and "IMG_1018.JPG" have one). Slint
/// measures the patterns with "8" and with "0" (the counter's `widest-a` and `widest-b` idiom) and gives the name the
/// widest of the three widths as its room, so stepping through a folder of same-pattern names changes no width. Empty
/// for a name without a digit (its own width is its room).
pub(crate) fn template(name: &str, digit: char) -> String {
    if !name.bytes().any(|b| b.is_ascii_digit()) {
        return String::new();
    }
    name.chars().map(|c| if c.is_ascii_digit() { digit } else { c }).collect()
}

/// One name of a path: its words, its full path as the platform writes it, whether it is the file's name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Crumb {
    pub text: String,
    pub path: String,
    pub file: bool,
}

/// The names of `dir` from its drive (Windows: "D:", its path "D:\"; a Unix path from its first folder, its root not a
/// name), then the file's name when there is one.
pub(crate) fn crumbs(dir: &Path, file: Option<&str>) -> Vec<Crumb> {
    let mut out: Vec<Crumb> = Vec::new();
    let mut acc = PathBuf::new();
    for comp in dir.components() {
        match comp {
            Component::Prefix(p) => {
                acc.push(comp.as_os_str());
                out.push(Crumb { text: p.as_os_str().to_string_lossy().into_owned(), path: acc.display().to_string(), file: false });
            }
            Component::RootDir => {
                acc.push(comp.as_os_str());
                // The drive's own path is its root ("D:\"); a Unix root is not a name of its own.
                if let Some(last) = out.last_mut() {
                    last.path = acc.display().to_string();
                }
            }
            other => {
                acc.push(other.as_os_str());
                let text = other.as_os_str().to_string_lossy().into_owned();
                if !text.is_empty() {
                    out.push(Crumb { text, path: acc.display().to_string(), file: false });
                }
            }
        }
    }
    if let Some(f) = file {
        out.push(Crumb { text: f.to_string(), path: dir.join(f).display().to_string(), file: true });
    }
    out
}

thread_local! {
    /// The photo view's names as [`set_crumbs`] last took them (whole, not cut), kept while the Library shows its own.
    static PHOTO: RefCell<Vec<Crumb>> = const { RefCell::new(Vec::new()) };
    /// The published names (`tb-crumbs`) are the Library's (the outlined photo's folder), written by [`tick`].
    static LIBRARY_NAMES: Cell<bool> = const { Cell::new(false) };
    /// The folder the Library is open on, as [`tick`] last named it: the row's active folder while the Library is shown,
    /// for a decision made in [`set_crumbs`] too.
    static LIBRARY: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// The widths [`measure_at`] has taken, by their words and weight, and the scale and font size they were measured at.
    static WIDTHS: RefCell<Widths> = RefCell::new(Widths::default());
}

#[cfg(test)]
thread_local! {
    /// The words Slint measured for [`measure_at`] on this thread (the tests count them).
    pub(crate) static MEASURED: Cell<usize> = const { Cell::new(0) };
    /// The times [`decide`] wrote the row as shown (`tb-row`) on this thread (the tests count them).
    pub(crate) static ROW_WRITES: Cell<usize> = const { Cell::new(0) };
}

/// Measured widths by their words and weight, for one scale and font size (`at`: their bits); emptied when either changes.
#[derive(Default)]
struct Widths {
    at: (u32, u32),
    by_words: HashMap<(String, i32), f32>,
}

/// At most this many widths are kept (a folder's names and its patterns are met again on every step; the file names
/// of a long browse are not kept for ever): past it the list starts again.
const KEPT_WIDTHS: usize = 512;

/// The width of `words` at the row's font and the window's own weight (every name but the active one): [`measure_at`]
/// with weight 0.
pub(crate) fn measure(app: &ui::MainWindow, words: &str) -> f32 {
    measure_at(app, words, 0)
}

/// The width of `words` at the row's font and `weight` (0: the window's own; the active folder's name
/// `TbRow.active-weight`), as Slint measures it the moment it is asked: the window's hidden measuring text
/// (`tb-measure`, main_window.slint: `TbRowItem`'s font, `Theme.font-md` in the window's family, at
/// `tb-measure-weight`), whose `preferred-width` (`tb-measure-w`) is evaluated when it is read. Kept by its words and
/// weight while the scale and the font size stay. 0 for no words; 0 also while nothing can measure (a window with no
/// renderer yet), and that is not kept.
pub(crate) fn measure_at(app: &ui::MainWindow, words: &str, weight: i32) -> f32 {
    if words.is_empty() {
        return 0.0;
    }
    let at = (app.window().scale_factor().to_bits(), app.global::<ui::Theme>().get_font_md().to_bits());
    let kept = WIDTHS.with(|w| {
        let mut w = w.borrow_mut();
        if w.at != at {
            w.at = at;
            w.by_words.clear();
        }
        w.by_words.get(&(words.to_string(), weight)).copied()
    });
    if let Some(v) = kept {
        return v;
    }
    app.set_tb_measure(words.into());
    app.set_tb_measure_weight(weight);
    let v = app.get_tb_measure_w();
    #[cfg(test)]
    MEASURED.with(|m| m.set(m.get() + 1));
    if v > 0.0 {
        WIDTHS.with(|w| {
            let mut w = w.borrow_mut();
            if w.by_words.len() >= KEPT_WIDTHS {
                w.by_words.clear();
            }
            w.by_words.insert((words.to_string(), weight), v);
        });
    }
    v
}

/// The photo view's names as last given to [`set_crumbs`], whatever the row shows now.
pub(crate) fn photo_crumbs() -> Vec<Crumb> {
    PHOTO.with(|p| p.borrow().clone())
}

/// The photo view's names: today's three tiers of the photo's path and its names go together (`path-text`, `path-mid`,
/// `path-dir`, `tb-crumbs`). They are published at once, with the row as shown decided from them ([`decide`]), except
/// while the Library shows the outlined photo's folder ([`tick`]): then they are kept and published when the photo view
/// is back.
pub(crate) fn set_crumbs(app: &ui::MainWindow, list: &[Crumb]) {
    PHOTO.with(|p| *p.borrow_mut() = list.to_vec());
    if LIBRARY_NAMES.get() && app.get_library_mounted() {
        return;
    }
    LIBRARY_NAMES.set(false);
    if publish(app, list) {
        decide(app);
    }
}

/// Publishes the names (`tb-crumbs`); written only when they change (then true). Whoever publishes decides the row in
/// the same call ([`decide`]), before any frame can draw the names.
fn publish(app: &ui::MainWindow, list: &[Crumb]) -> bool {
    // Measure the file's patterns from exactly the letters shown. The path behind each name is always whole.
    let model: Vec<ui::TbCrumb> = list
        .iter()
        .map(|c| {
            let shown = if c.file { limit_file_name(&c.text) } else { limit_name(&c.text) };
            ui::TbCrumb {
                ta: if c.file { template(&shown, '8').into() } else { "".into() },
                tb: if c.file { template(&shown, '0').into() } else { "".into() },
                text: shown.into(),
                path: c.path.as_str().into(),
                file: c.file,
            }
        })
        .collect();
    let cur = app.get_tb_crumbs();
    if cur.row_count() == model.len() && cur.iter().zip(model.iter()).all(|(a, b)| &a == b) {
        return false;
    }
    // Navigation and scan restoration publish the original tiers first. Replace just their file suffix,
    // leaving the platform's separators, the folder words and the tooltip's original text intact.
    let cut = list.last().zip(model.last()).filter(|(file, shown)| file.file && file.text != shown.text.as_str());
    let shorter = |words: slint::SharedString| {
        cut.and_then(|(file, shown)| words.strip_suffix(&file.text).map(|prefix| slint::format!("{prefix}{}", shown.text)))
            .unwrap_or_default()
    };
    app.set_cut_path_text(shorter(app.get_path_text()));
    app.set_cut_path_mid(shorter(app.get_path_mid()));
    app.set_tb_crumbs(ModelRc::new(VecModel::from(model)));
    true
}

/// One item of the row as shown: a name (`ell` false) by its index in the list, or the "…" for names that left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Item {
    Name(usize),
    Ell,
}

/// The row's width as its layout draws it (toolbar.slint, `TbRowItem` and the piece's ends, [`ROW_ENDS`]): each item is
/// its name; after a folder's name and after a "…" stand the name's `name_after`, the arrow's part and, where another
/// item follows, the room before it; nothing stands after the file's name (`file`: its place among the names).
pub(crate) fn width_of(row: &[Item], widths: &[f32], file: Option<usize>, gaps: Gaps, ell: f32) -> f32 {
    let n = row.len();
    let mut w = ROW_ENDS;
    for (k, it) in row.iter().enumerate() {
        let name = match *it {
            Item::Ell => None,
            Item::Name(i) => Some(i),
        };
        w += name.map_or(ell, |i| widths.get(i).copied().unwrap_or(0.0));
        if name.is_none() || name != file {
            w += gaps.name_after + gaps.arrow;
            if k + 1 < n {
                w += gaps.next;
            }
        }
    }
    w
}

/// The row from the names kept (P3: a "…" for each run of names that left).
fn row_of(keep: &[bool]) -> Vec<Item> {
    let mut row = Vec::new();
    let mut gap = false;
    for (i, &k) in keep.iter().enumerate() {
        if k {
            if gap {
                row.push(Item::Ell);
                gap = false;
            }
            row.push(Item::Name(i));
        } else {
            gap = true;
        }
    }
    row
}

/// Which names show within `avail` (the room the bar gives the piece, its ends included). The order they leave in
/// (P3): the names before the active folder from the oldest, then those between it and the last, nearest it first.
/// The active folder and the last name always stay. Without an active folder, every name before the last leaves from
/// the oldest.
pub(crate) fn items(n: usize, widths: &[f32], active: Option<usize>, file: Option<usize>, gaps: Gaps, ell: f32, avail: f32) -> Vec<Item> {
    if n == 0 {
        return Vec::new();
    }
    let mut keep = vec![true; n];
    let fits = |keep: &[bool]| width_of(&row_of(keep), widths, file, gaps, ell) + SLACK <= avail;
    if fits(&keep) {
        return row_of(&keep);
    }
    let last = n - 1;
    let order: Vec<usize> = match active {
        Some(a) => (0..a).chain(a + 1..last).collect(),
        None => (0..last).collect(),
    };
    for i in order {
        keep[i] = false;
        if fits(&keep) {
            break;
        }
    }
    row_of(&keep)
}

/// Each item's widest room for its name (0: its own width), for a row that does not fit even with only the active
/// folder and the last name left (the narrowest bars): the room left for the names, after the ends, the "…"s and what
/// stands after each folder's name, is shared by the names still shown so that each keeps at least an equal
/// share (a name narrower than its share keeps its own width and gives the rest to the other). So the last name always
/// keeps room to draw its first letters and its "…", and the active folder's name (its width the SemiBold one it is
/// drawn at) is cut where its text fits.
pub(crate) fn caps(row: &[Item], widths: &[f32], file: Option<usize>, gaps: Gaps, ell: f32, avail: f32) -> Vec<f32> {
    // A name that is cut keeps at least 1 px: 0 is "its own width".
    shares(row, widths, file, gaps, ell, avail).into_iter().map(|s| s.map_or(0.0, |s| s.floor().max(1.0))).collect()
}

/// [`caps`] before it is rounded: `None` for a name that keeps its own width, else the share it is cut to (which may
/// be nothing or less, where the row's other parts take all the room).
fn shares(row: &[Item], widths: &[f32], file: Option<usize>, gaps: Gaps, ell: f32, avail: f32) -> Vec<Option<f32>> {
    let mut out = vec![None; row.len()];
    let total = width_of(row, widths, file, gaps, ell);
    if total + SLACK <= avail {
        return out;
    }
    let w = |i: usize| widths.get(i).copied().unwrap_or(0.0);
    let names: Vec<(usize, f32)> =
        row.iter().enumerate().filter_map(|(k, it)| if let Item::Name(i) = *it { Some((k, w(i))) } else { None }).collect();
    if names.is_empty() {
        return out;
    }
    let room = (avail - SLACK - (total - names.iter().map(|n| n.1).sum::<f32>())).max(0.0);
    // Equal shares; a name within its share keeps its own width and passes what it does not use on.
    let mut sorted = names.clone();
    sorted.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut left = room;
    let mut count = sorted.len();
    for (k, nw) in sorted {
        let share = left / count as f32;
        if nw <= share {
            left -= nw;
        } else {
            out[k] = Some(share);
            left -= share;
        }
        count -= 1;
    }
    out
}

/// THE NARROWEST BARS (2 December 2026; the owner's rule for the row in a narrow window, DECISIONS LB5, "the highest
/// folder names drop, and a "…" stands next to the highest folder still visible", carried on by the main session when
/// Back and Forward took 58 px of the bar; since 6 December 2026 the three numbers leave the bar before this rule takes
/// a name, so it acts only in a bar too narrow for the row even without them): when a name of
/// the row [`items`] kept cannot show even its first letter and its "…" (`least`, by the name's place in the list) in
/// the share [`caps`] gives it, the active folder leaves the row too, unless it is the last name; if the last name
/// still cannot, the "…" leaves as well and the last name stands alone, cut. So nothing is drawn outside the piece,
/// and the names come back as the bar widens.
#[expect(clippy::too_many_arguments, reason = "the row, its measured names and the bar's room are each one plain value, as in `items`")]
pub(crate) fn narrowest(row: Vec<Item>, widths: &[f32], least: &[f32], active: Option<usize>, file: Option<usize>, gaps: Gaps, ell: f32,
    avail: f32) -> Vec<Item> {
    let draws = |row: &[Item]| {
        shares(row, widths, file, gaps, ell, avail).iter().zip(row).all(|(share, it)| match (share, it) {
            (Some(s), Item::Name(i)) => *s >= least.get(*i).copied().unwrap_or(0.0),
            _ => true,
        })
    };
    if draws(&row) {
        return row;
    }
    let Some(&Item::Name(last)) = row.last() else { return row };
    let mut row = row;
    if let Some(a) = active.filter(|&a| a != last && row.contains(&Item::Name(a))) {
        let keep: Vec<bool> = (0..widths.len()).map(|i| i != a && row.contains(&Item::Name(i))).collect();
        row = row_of(&keep);
        if draws(&row) {
            return row;
        }
    }
    row.retain(|it| *it != Item::Ell);
    row
}

/// THE ROW BESIDE THE COUNTER ALONE (the owner, 6 December 2026, message 874: "A with the fault corrected": "while the
/// counter is in the bar the photo's name keeps its whole room and the folder's name takes what is left"). The shortest
/// form of the row that still shows its last name (the photo's; in the Library the outlined photo's folder) whole: a "…"
/// for the folders before it, and the name; with no folder before it, the name alone. The counter stays while this fits
/// beside it ([`decide`]): a width that only shrinks with the room, so the counter leaves once and comes back at the
/// same width.
fn shortest(n: usize) -> Vec<Item> {
    row_of(&(0..n).map(|i| i + 1 == n).collect::<Vec<_>>())
}

/// The row as shown beside the counter alone, and each item's room (0: its own width), for a room `avail` in which
/// [`shortest`] fits. The names [`items`] keeps; where even those do not fit, the last name keeps its whole room and the
/// active folder's name takes what is left: cut to it while at least its `least` (its first letter and its "…") is left,
/// else it goes into the "…" too, and the row is the "…" and the last name. Unlike [`caps`] and [`narrowest`] the last
/// name never shares its room, so it is whole at every room in which the counter stays. The same rule decides the row in
/// the free room when no counter is mounted ([`decide`], message 876).
#[expect(clippy::too_many_arguments, reason = "the row, its measured names and the bar's room are each one plain value, as in `narrowest`")]
fn beside_counter(n: usize, widths: &[f32], least: &[f32], active: Option<usize>, file: Option<usize>, gaps: Gaps, ell: f32,
    avail: f32) -> (Vec<Item>, Vec<f32>) {
    let kept = items(n, widths, active, file, gaps, ell, avail);
    let total = width_of(&kept, widths, file, gaps, ell);
    if total + SLACK <= avail {
        let room = vec![0.0; kept.len()];
        return (kept, room);
    }
    // `items` keeps only the active folder and the last name (with a "…" where names left) when even they do not fit.
    let last = n - 1;
    if let Some(a) = active.filter(|&a| a != last) {
        if let Some(k) = kept.iter().position(|it| *it == Item::Name(a)) {
            let w = widths.get(a).copied().unwrap_or(0.0);
            let left = avail - SLACK - (total - w);
            if left >= least.get(a).copied().unwrap_or(0.0) {
                let mut room = vec![0.0; kept.len()];
                room[k] = left.floor().max(1.0);
                return (kept, room);
            }
        }
    }
    let row = shortest(n);
    let room = vec![0.0; row.len()];
    (row, room)
}

/// The row's items for Slint. `room` (by the item's place in the row): the room each name is given, 0 for its own
/// width. EVERY FOLDER HAS ITS ARROW, whatever it holds, so its menu, with the action rows that act on it, is always in
/// reach (a folder holding none: the action rows alone); the file's name and a "…" have none.
fn item_model(row: &[Item], list: &[Crumb], active: Option<usize>, room: &[f32]) -> Vec<ui::TbItem> {
    let n = row.len();
    row.iter()
        .enumerate()
        .map(|(k, it)| match *it {
            Item::Ell => ui::TbItem {
                kind: 1,
                text: "…".into(),
                path: "".into(),
                active: false,
                file: false,
                first: k == 0,
                last: k + 1 == n,
                room: 0.0,
                arrow: false,
            },
            Item::Name(i) => {
                ui::TbItem {
                    kind: 0,
                    text: list[i].text.as_str().into(),
                    path: list[i].path.as_str().into(),
                    active: Some(i) == active,
                    file: list[i].file,
                    first: k == 0,
                    last: k + 1 == n,
                    room: room.get(k).copied().unwrap_or(0.0),
                    arrow: !list[i].file,
                }
            }
        })
        .collect()
}

fn same(model: &ModelRc<ui::TbItem>, v: &[ui::TbItem]) -> bool {
    model.row_count() == v.len() && model.iter().zip(v.iter()).all(|(a, b)| &a == b)
}

/// The names the "…" at the place `at` of the row `shown` stands for, out of the published names `list` (folders, in
/// the path's order): those between the name shown before it (none: from the drive) and the name shown after it.
/// NEAREST FIRST (the owner, 27 November 2026, on the boards: "(b) pressed · nearest first" = the folders that left the
/// row, the nearest first, the drive at the bottom): the deepest folder first, the one next to the name the "…" stands
/// before. Where the row has two "…" (names left on both sides of the active folder), each lists its own run. Empty
/// when `at` is no "…".
pub(crate) fn gone(shown: &[ui::TbItem], list: &[Crumb], at: usize) -> Vec<Crumb> {
    if shown.get(at).is_none_or(|it| it.kind != 1) {
        return Vec::new();
    }
    let place = |it: &ui::TbItem| list.iter().position(|c| c.path.as_str() == it.path.as_str());
    let from = shown[..at].iter().rev().find(|it| it.kind == 0).and_then(place).map_or(0, |i| i + 1);
    let to = shown[at + 1..].iter().find(|it| it.kind == 0).and_then(place).unwrap_or(list.len());
    list.get(from..to).unwrap_or(&[]).iter().rev().filter(|c| !c.file).cloned().collect()
}

/// Fills the list behind the "…" at the place `at` of the row as shown (`row-list-rows`, nearest first: [`gone`]), from
/// the published names. The window calls it the moment that list opens (`row-list-fill`).
pub(crate) fn fill_list(app: &ui::MainWindow, at: i32) {
    let shown: Vec<ui::TbItem> = app.get_tb_row().iter().collect();
    let published: Vec<ui::TbCrumb> = app.get_tb_crumbs().iter().collect();
    let list: Vec<Crumb> = published.iter().map(|c| Crumb { text: c.text.to_string(), path: c.path.to_string(), file: c.file }).collect();
    let rows: Vec<ui::TbCrumb> = usize::try_from(at)
        .map(|at| gone(&shown, &list, at))
        .unwrap_or_default()
        .into_iter()
        .map(|c| ui::TbCrumb { text: c.text.into(), path: c.path.into(), file: false, ta: "".into(), tb: "".into() })
        .collect();
    app.set_row_list_rows(ModelRc::new(VecModel::from(rows)));
}

/// The row's own callback: the list behind a "…" is filled when it opens ([`fill_list`]).
pub(crate) fn wire(app: &ui::MainWindow) {
    let aw = app.as_weak();
    app.on_row_list_fill(move |at| {
        let _t = crate::late_frames::callback("folder_menu_fill");
        if let Some(app) = aw.upgrade() {
            fill_list(&app, at);
        }
    });
}

/// Each tick: the Library's names when it is shown, and the row as shown ([`decide`]). `library` is the folder the
/// Library must show (`roll_view::library_folder`'s answer; it counts only while the Library is shown), `outlined` the
/// folder of the photo with the outline in the shown roll (`None`: no roll, or no photo has the outline yet).
///
/// P5 (review 61, D1): IN THE LIBRARY THE NAMES ARE THOSE OF THE OUTLINED PHOTO'S FOLDER, from the drive, so the row,
/// a click and a copied path always name the tile the person is on, not the photo the photo view parked. Until a photo
/// has the outline (the roll has not arrived) it is the parked photo's folder, which the roll is aimed at, when that
/// lies in the Library's folder; else the Library's folder itself. Back in the photo view the photo's own names return.
pub(crate) fn tick(app: &ui::MainWindow, library: Option<&Path>, outlined: Option<&Path>) {
    if LIBRARY.with(|l| l.borrow().as_deref() != library) {
        LIBRARY.with(|l| *l.borrow_mut() = library.map(Path::to_path_buf));
    }
    match library.filter(|_| app.get_library_mounted()) {
        Some(root) => {
            let photo_dir = PHOTO.with(|p| p.borrow().iter().rev().find(|c| !c.file).map(|c| PathBuf::from(&c.path)));
            let dir = outlined.filter(|d| d.starts_with(root)).or(photo_dir.as_deref().filter(|d| d.starts_with(root))).unwrap_or(root);
            LIBRARY_NAMES.set(true);
            publish(app, &crumbs(dir, None));
        }
        None if LIBRARY_NAMES.get() => {
            LIBRARY_NAMES.set(false);
            publish(app, &photo_crumbs());
        }
        None => {}
    }
    decide(app);
}

/// THE TITLE ROW'S FOLDER AS IT IS NOW (the active folder [`decide`] marks), from what decides it rather than from the
/// row last published: the Library's folder while the Library is shown, the front page's folder while it is open, else
/// the folder of the photo view's photo. A press between two ticks (the Folders panel opened right after a switch
/// between the photo view and a parked Library) reads the view that is there. None while no folder is active.
pub(crate) fn live_folder(app: &ui::MainWindow) -> Option<PathBuf> {
    if app.get_library_mounted() {
        LIBRARY.with(|l| l.borrow().clone())
    } else if app.get_front_page_open() {
        let page = app.get_front_page_folder();
        (!page.is_empty()).then(|| PathBuf::from(page.as_str()))
    } else {
        PHOTO.with(|p| {
            let list = p.borrow();
            let at = list.iter().position(|c| c.file)?.checked_sub(1)?;
            list.get(at).filter(|c| !c.file).map(|c| PathBuf::from(&c.path))
        })
    }
}

/// The row as shown, from the published names (`tb-crumbs`), their widths ([`measure_at`]: a name's own, the active
/// folder's at the SemiBold it is drawn in; the file's name the widest of its words and its two patterns) and the room
/// the bar reported: with the three numbers in the bar (`TbRow.avail-nums`) while the row shows there whole every name
/// it keeps, else with the counter alone (`TbRow.avail-pos`) while the row's [`shortest`] form fits there
/// (`TbRow.pos-fit`; the row then by [`beside_counter`]), else without them (`TbRow.avail-free`; the bar takes the numbers
/// out: `TbRow.nums-fit`; the row then the [`shortest`] form after a mounted counter has left, [`beside_counter`]'s with
/// no counter mounted, [`narrowest`] on the shortest form where even that does not fit). Written
/// only when it changes. A name that cannot be measured yet (a window with no renderer: it measures 0) leaves the row as it is until
/// it can be (the next tick), never shown undecided.
///
/// THE ROW'S MENUS CLOSE WHEN WHAT THEY ARE ABOUT CHANGES: the list behind a "…" when the row's folders or its "…"s
/// change (the file's name beside them may change: it is in no list), a folder's menu when the active folder is another
/// one or is gone, when the menu's arrow is no longer in the row as shown (its folder left the path or folded into
/// "…").
pub(crate) fn decide(app: &ui::MainWindow) {
    let src = app.get_tb_crumbs();
    let published: Vec<ui::TbCrumb> = src.iter().collect();
    let mut list: Vec<Crumb> =
        published.iter().map(|c| Crumb { text: c.text.to_string(), path: c.path.to_string(), file: c.file }).collect();
    let in_library = app.get_library_mounted();
    // P5: the Library's row ends at the outlined photo's folder.
    if in_library && list.last().is_some_and(|c| c.file) {
        list.pop();
    }
    let active = if in_library {
        LIBRARY.with(|l| l.borrow().as_deref().and_then(|root| list.iter().position(|c| !c.file && Path::new(&c.path) == root)))
    } else if app.get_front_page_open() {
        let page = app.get_front_page_folder();
        list.iter().position(|c| !c.file && Path::new(&c.path) == Path::new(page.as_str()))
    } else {
        list.iter().position(|c| c.file).and_then(|f| f.checked_sub(1))
    };
    let bold = app.global::<ui::TbRow>().get_active_weight();
    let widths: Vec<f32> = published
        .iter()
        .take(list.len())
        .enumerate()
        .map(|(i, c)| {
            let own = measure_at(app, &c.text, if Some(i) == active { bold } else { 0 });
            if c.file { own.max(measure(app, &c.ta)).max(measure(app, &c.tb)) } else { own }
        })
        .collect();
    let (gaps, ell) = (gaps(app), measure(app, "…"));
    let file = list.iter().position(|c| c.file);
    if ell <= 0.0 || widths.iter().zip(list.iter()).any(|(w, c)| *w <= 0.0 && !c.text.is_empty()) {
        return;
    }
    // The least a name needs to be seen at all: its first letter and the "…" its text is cut with.
    let least: Vec<f32> = list
        .iter()
        .enumerate()
        .map(|(i, c)| measure_at(app, c.text.graphemes(true).next().unwrap_or(""), if Some(i) == active { bold } else { 0 }) + ell)
        .collect();
    // THE NUMBERS LEAVE BEFORE THE ROW SHORTENS ITS NAMES (the owner, 6 December 2026, message 856: "8 the 3 numbers"):
    // they stay while the row, in the room the bar gives it beside them, shows whole every name `items` keeps (the "…"
    // where higher folders left, the open folder's name and the photo's name, the file's name at its pattern's room:
    // `items`' own fit, so browsing one pattern never moves them); otherwise the row is decided for the room without
    // them, and the bar takes them out (`TbRow.nums-fit`, toolbar.slint `chips-show`). Only then does the row cut and
    // drop names as before (`caps`, `narrowest`). Both rooms come from the band's width alone, so the decision never
    // feeds itself.
    let tb = app.global::<ui::TbRow>();
    let with = tb.get_avail_nums();
    let nums_fit = with >= MIN_PIECE && {
        let kept = items(list.len(), &widths, active, file, gaps, ell, with);
        width_of(&kept, &widths, file, gaps, ell) + SLACK <= with
    };
    if tb.get_nums_fit() != nums_fit {
        tb.set_nums_fit(nums_fit);
    }
    // THE COUNTER STAYS LONGER (the owner, 6 December 2026, message 871: "keep the total count (currrent/total button)
    // for a while until the window is too narrow to hold the photo's name"), AND LEAVES ONCE (message 874: "A with the
    // fault corrected"): with the picks and the rejects gone, the counter stays while the row's shortest form that shows
    // its last name (the photo's; in the Library the row's last folder) whole fits in the room beside it alone
    // (`TbRow.avail-pos`): the "…" and that name at its whole room, its pattern's for the file, so browsing one pattern
    // never moves it (`shortest`). That width only shrinks with the room, so the counter leaves at one width and comes
    // back at the same one. While the counter is there the row is decided by `beside_counter`: the last name keeps its
    // whole room and the open folder's name takes what is left (cut, then into the "…"), so the row shows what the
    // decision promised. A judgement from the row as `caps` and `narrowest` decide it came and went as they dropped the
    // open folder (docs/development/pitfalls.md, "A fit judged from the decided row came and went").
    let beside = tb.get_avail_pos();
    let pos_fit = nums_fit
        || (!list.is_empty()
            && beside >= MIN_PIECE
            && width_of(&shortest(list.len()), &widths, file, gaps, ell) + SLACK <= beside);
    if tb.get_pos_fit() != pos_fit {
        tb.set_pos_fit(pos_fit);
    }
    // WITH NO NUMBER LEFT THE LAST NAME STAYS WHOLE TOO (the owner, 6 December 2026, message 876: "B", "the same rule as
    // beside the counter"): in the free room (`TbRow.avail-free`) the last name keeps its whole room while the shortest
    // form fits there. After a mounted counter has left (`TbRow.counter-on`, a fact: `cap-pos` can come down to 0 while a
    // counter is mounted) the row IS the shortest form: the open folder went into the "…" beside the counter and stays
    // there (the main session's reading: nothing comes back as the window narrows). With no counter mounted the open
    // folder gives way in the free room as beside a counter (`beside_counter`; the main session's reading). Narrower
    // than the shortest form, `narrowest` is handed the shortest row alone, so no name comes back, cut, below it.
    // Each name's room (0: its own width) comes with its row: `beside_counter`'s, or the share `caps` gives.
    let n = list.len();
    let (shown, mut room) = if nums_fit {
        let shown = narrowest(items(n, &widths, active, file, gaps, ell, with), &widths, &least, active, file, gaps, ell, with);
        let room = caps(&shown, &widths, file, gaps, ell, with);
        (shown, room)
    } else if pos_fit {
        beside_counter(n, &widths, &least, active, file, gaps, ell, beside)
    } else if n == 0 {
        (Vec::new(), Vec::new())
    } else {
        let free = tb.get_avail_free().max(MIN_PIECE);
        if width_of(&shortest(n), &widths, file, gaps, ell) + SLACK <= free {
            if tb.get_counter_on() {
                let row = shortest(n);
                let room = vec![0.0; row.len()];
                (row, room)
            } else {
                beside_counter(n, &widths, &least, active, file, gaps, ell, free)
            }
        } else {
            let shown = narrowest(shortest(n), &widths, &least, active, file, gaps, ell, free);
            let room = caps(&shown, &widths, file, gaps, ell, free);
            (shown, room)
        }
    };
    // The file's displayed name has its pattern's room (the measured width is the widest of the name and its patterns) and
    // a folder's name its own width.
    for (k, it) in shown.iter().enumerate() {
        if let Item::Name(i) = *it {
            if room[k] == 0.0 && list[i].file {
                room[k] = widths[i];
            }
        }
    }
    let shown_m = item_model(&shown, &list, active, &room);
    // A folder's menu hangs under that folder's arrow and is the menu that arrow opens: it closes, as a click beside
    // it does, when the arrow is no longer in the row as shown (its folder left the path or folded into "…").
    if app.get_row_menu_open() {
        let at = app.get_row_menu_path();
        if !shown_m.iter().any(|it| it.kind == 0 && it.arrow && it.path == at) {
            app.set_row_menu_open(false);
        }
    }
    let before = app.get_tb_row();
    if !same(&before, &shown_m) {
        let was: Vec<ui::TbItem> = before.iter().collect();
        let folders = |v: &[ui::TbItem]| -> Vec<(i32, String)> {
            v.iter().filter(|it| !it.file).map(|it| (it.kind, it.path.to_string())).collect()
        };
        let active_of = |v: &[ui::TbItem]| v.iter().find(|it| it.active).map(|it| it.path.to_string());
        if app.get_row_list_open() && folders(&was) != folders(&shown_m) {
            app.set_row_list_open(false);
        }
        if app.get_row_menu_open() && active_of(&was) != active_of(&shown_m) {
            app.set_row_menu_open(false);
        }
        app.set_tb_row(ModelRc::new(VecModel::from(shown_m)));
        #[cfg(test)]
        ROW_WRITES.with(|m| m.set(m.get() + 1));
    }
    let has_active = active.is_some_and(|a| shown.contains(&Item::Name(a)));
    if app.get_tb_row_active() != has_active {
        app.set_tb_row_active(has_active);
    }
}

#[cfg(test)]
#[path = "title_row_tests.rs"]
mod tests;
