//! A WINDOW OF PHOTO TILES THAT MOVES BY ITS ENDS: the filmstrip's rows and the grid dock's.
//!
//! What a person sees: when the strip glides on by a tile, or the grid scrolls on by a row, every photo that stays on
//! screen keeps its tile. Its picture is not handed to the graphics card again, its rounded box is not drawn again,
//! and its frame, selection rim, reject frame and shadow do not fade again: a fade runs only when that photo's own
//! state changed. (Before, a tile was a place in the window: one step gave every place its neighbour's photo, so the
//! blue frame of the photo just stepped to faded out on one tile and in on the next, mid-glide.)
//!
//! How. Both lists hold a window of cells in a `slint::VecModel<FilmItem>`: the cells `[first, first + rows)` of the
//! folder's order (a cell is a photo's place, or an empty or "Loading" place past an end). [`move_window`] moves that
//! window as the Review panel's writer does (`review_rows.rs`, `Rows::write`): the rows that leave are removed at
//! their end, the rows that enter are added at theirs, and a row that stays is written again only when what it shows
//! changed. Slint keeps a row's element through a removal or an addition elsewhere in the model: it gives the element
//! its new index and the same data (`i-slint-core` 1.17, `model/repeater.rs`, `row_removed`), so the element, its
//! texture and its layer travel with the photo. The same data changes nothing in a tile that has its picture. A tile
//! whose picture is not there yet is told its data changed (Slint holds that no picture differs from no picture, see
//! [`same_picture`]), so a fade running on such a tile starts again at each shift of the window, as it did at every
//! step before this module. The model's index of a cell is still
//! `cell - first`, in the list's order, which every reader of these models counts on: the strip's hover and press
//! (`hover-k`, `press-k`), its dividers, `film-clicked` (`film_base + k`), the grid's `x` and `y`, the old frost
//! (`window_glass::backdrop_layers`) and the slide.
//!
//! Why not ring slots (a photo in row `cell mod rows`, the Folders panel's find lines): measured on 1 December 2026
//! in the rig at 2560 x 1368 app px (a debug build, with Slint's instantiation, no renderer; warmed, each way three
//! times in turn: `tile_window_tests.rs`, `three_ways`), the model's own work for one shift of the strip's 25 tiles
//! was 0.62 ms with every row written (the code before), 0.45 ms with one row removed and one added, 0.12 ms with one
//! ring slot written; for one row of the grid's 57 tiles 0.96, 0.73 and 0.35 ms. The ring is the cheapest in that
//! time, but it draws the tiles out of the list's order, and the order is pixels at rest: a chosen tile's glow (9 px
//! of blur, 2 px down) reaches across the 8 px gap onto the next tile's edge and the next row's top, where the later
//! tile's own box covers it. And none of the three times holds what the old way cost most, which the rig does not
//! draw: a new texture and a clip layer drawn again for every tile written. Moving by the ends writes as few tiles as
//! the ring (the strip's arrow step: 3 against 50; the grid's row: 3 against 57), draws the same pixels at rest, and
//! keeps every index above meaning what it meant. The whole step, with the rows made, costs no more than before (the
//! strip 0.52 to 0.59 ms against 0.62; the grid 0.86 to 0.89 ms against 1.09).
//!
//! A TILE IS NEVER HANDED TO ANOTHER PHOTO WHEN THE LIST OR ITS LAYOUT CHANGED. A tile's frame, selection rim, glow
//! and reject frame are fades (`animate`), and a tile written with another photo's row fades from the photo it held:
//! the blue frame would fade out on whichever photo took the current photo's old tile. So when the caller cannot say
//! which cell the model's first row is (`was` is `None`: a landing gave another list, a delete, a recover, a re-sort
//! or another folder, or the grid has another column count), a row keeps its tile only where it names the photo it
//! named (`FilmItem.name`); every other row gets a new tile, which draws its state at once. A far jump in the same
//! list (Home, End, the scroll bar: `was` is known and shares no cell with the wanted window) still writes the tiles
//! in place, as the code did before this module: a seek along a large folder jumps at every tick, and a new tile
//! costs about twelve times a written one (measured on 1 December 2026 in the same rig: 0.43 ms for one row removed
//! and one added against 0.035 ms for a row written), which is the choppy strip the first versions had when they
//! made every tile again at each step.
//!
//! The counts (the recorder for late pictures, `late_frames.rs`: `strip_tiles=`, `strip_pictures=`, `grid_tiles=`,
//! `grid_pictures=`): per list, how many tiles had their picture, `current`, `selected` or `reject` changed (a tile
//! that stayed and was written, or was made again for another photo), and how many pictures were handed to Slint (a
//! row that entered or was made again with a picture, or a row that stayed and got another one).

use slint::Model;

use crate::ui::FilmItem;

/// Which list a move belongs to, for the recorder's counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum List {
    Strip,
    Grid,
}

// THE POINTER AT REST OVER A NEW TILE. Slint sets a touch area's hover only when a pointer event reaches it, and it
// sends none for a pointer that rests while the items under it change (it re-sends one only after a wheel event,
// `i-slint-core` 1.17 `input.rs`, `process_mouse_input`). A tile made new under a resting pointer (the grid after a
// delete, a recover or a re-sort: "A TILE IS NEVER HANDED TO ANOTHER PHOTO" above) would show no hover look until the
// mouse moved, where a tile written in place kept the hover of its element. So the window's event hook notes where the
// pointer rests ([`note_pointer`], from winit's own events, before Slint has them), and after such a move the list
// hands that same place to Slint again ([`hover_new_tiles`]), as Slint does itself after a wheel event: the new tile
// under it takes its hover before the next picture, and its hover look engages at once, as a hover does. Only while
// the pointer rests on the list's own area: Slint asks again what lies under the place across the whole window, and
// anything else that changed under a still pointer (a notice's Recover pill that went away once clicked) would take a
// hover look or a tooltip that it did not have before. And once more when the tiles' slide after a delete ends
// (`delete_recover::picture_tile_slide`): a second landing during a slide hands it over while the tiles are still on
// their way, where Slint finds another tile or none.

thread_local! {
    /// Where the pointer is in the window, in physical pixels (winit's `CursorMoved`); `None` once it left the window.
    static POINTER: std::cell::Cell<Option<(f64, f64)>> = const { std::cell::Cell::new(None) };
    /// Whether a mouse button is held (a press, a drag): the pointer is then not told a second time where it is.
    static HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The window's event hook: the pointer moved to `at` (physical pixels), or left the window (`None`).
pub(crate) fn note_pointer(at: Option<(f64, f64)>) {
    POINTER.with(|pointer| pointer.set(at));
}

/// The window's event hook: whether a mouse button is held after this event.
pub(crate) fn note_held(held: bool) {
    HELD.with(|cell| cell.set(held));
}

pub(crate) fn pointer_held() -> bool { HELD.with(std::cell::Cell::get) }

/// Where the pointer is in `window`, in its logical pixels, as the window's event hook last noted it (`None`: no pointer
/// event yet, or it left the window): the place a Mac trackpad pinch asks the roll about (`inspection::pinch`).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn pointer_in(window: &slint::Window) -> Option<slint::LogicalPosition> {
    let (x, y) = POINTER.with(std::cell::Cell::get)?;
    let scale = f64::from(window.scale_factor());
    Some(slint::LogicalPosition::new((x / scale) as f32, (y / scale) as f32))
}

/// Tells Slint again where the pointer rests, so tiles made new under it take their hover (the note above), when it
/// rests on `area` (the list's own rectangle in the window: x, y, width, height, in app px). Nothing when the pointer
/// is out of the window or off that area, or a button is held.
pub(crate) fn hover_new_tiles(window: &slint::Window, area: (f32, f32, f32, f32)) {
    if HELD.with(std::cell::Cell::get) {
        return;
    }
    let Some((x, y)) = POINTER.with(std::cell::Cell::get) else { return };
    let scale = f64::from(window.scale_factor());
    let position = slint::LogicalPosition::new((x / scale) as f32, (y / scale) as f32);
    let (left, top, w, h) = area;
    if position.x < left || position.x >= left + w || position.y < top || position.y >= top + h {
        return;
    }
    #[cfg(test)]
    RESENT.with(|n| n.set(n.get() + 1));
    window.dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
}

#[cfg(test)]
thread_local! {
    static RESENT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// How many times this thread handed the resting pointer to Slint again (the rows' count).
#[cfg(test)]
pub(crate) fn resent() -> u32 {
    RESENT.with(std::cell::Cell::get)
}

/// What one move did to the model.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Moved {
    /// Rows added at an end (each makes one element).
    pub(crate) entered: usize,
    /// Rows removed at an end.
    pub(crate) left: usize,
    /// Rows that stayed and were written again, because what they show changed.
    pub(crate) written: usize,
    /// Rows given a new tile in their place, because the list or its layout changed and they name another photo.
    pub(crate) remade: usize,
    /// Of the written rows, those whose picture, `current`, `selected` or `reject` changed; and every row made again.
    pub(crate) changed: usize,
    /// Pictures handed to Slint: rows that entered or were made again with one, and rows that stayed and got another.
    pub(crate) pictures: usize,
}

/// Whether two pictures are the same one. Slint compares pictures by their pixels' address, and holds that no picture
/// (`slint::Image::default()`, a tile whose thumbnail is not there yet) differs from no picture
/// (`i-slint-core` 1.17, `graphics/image.rs`, `impl PartialEq for ImageInner`: `_ => false`).
fn same_picture(a: &slint::Image, b: &slint::Image) -> bool {
    let none = |image: &slint::Image| image.size().width == 0 && image.size().height == 0;
    a == b || (none(a) && none(b))
}

/// Whether a row shows what it showed: every field the same, a tile with no picture yet being the same tile when all
/// else is (it would otherwise be written again at every rebuild, and its fades started again).
fn same_tile(old: &FilmItem, new: &FilmItem) -> bool {
    if old == new {
        return true;
    }
    if !same_picture(&old.thumb, &new.thumb) {
        return false;
    }
    // The pictures are the same: compare the rest, each with the same stand-in picture.
    let (mut a, mut b) = (old.clone(), new.clone());
    a.thumb = STAND_IN.with(Clone::clone);
    b.thumb = a.thumb.clone();
    a == b
}

thread_local! {
    /// One real picture for `same_tile`: two copies of it are equal.
    static STAND_IN: slint::Image = slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1));
}

/// Moves `model`'s window to the cells `[first, first + items.len())`, `items` being what each of those cells shows
/// now, in order. `was`: the cell of the model's first row as it stands, known only while the model holds cells of
/// the list and the layout `items` were made from (`None` after a landing or another column count). Rows leave and
/// enter at the ends; a row that stays is written only where its item differs. A model that shares no cell with the
/// wanted window (a far jump) keeps its rows in place and each takes the wanted cell's item: no element is made for
/// it. With `was` unknown the rows are matched place for place, and a row that would take another photo's item gets a
/// new tile instead (the module's "A TILE IS NEVER HANDED TO ANOTHER PHOTO").
pub(crate) fn move_window(list: List, model: &slint::VecModel<FilmItem>, was: Option<i64>, first: i64, items: Vec<FilmItem>) -> Moved {
    let (old_rows, rows) = (model.row_count() as i64, items.len() as i64);
    let mut moved = Moved::default();
    let end = first + rows;
    let old_first = was.filter(|&w| w < end && w + old_rows > first).unwrap_or(first);
    let old_end = old_first + old_rows;
    for _ in old_first..first.min(old_end) {
        model.remove(0);
        moved.left += 1;
    }
    for _ in end.max(old_first)..old_end {
        model.remove(model.row_count() - 1);
        moved.left += 1;
    }
    let (stay_from, stay_to) = (old_first.max(first), old_end.min(end));
    for (k, item) in items.into_iter().enumerate() {
        let cell = first + k as i64;
        if cell >= stay_from && cell < stay_to {
            let Some(old) = model.row_data(k) else { continue };
            if same_tile(&old, &item) {
                continue;
            }
            if was.is_none() && old.name != item.name {
                moved.remade += 1;
                moved.changed += 1;
                moved.pictures += usize::from(item.valid);
                model.remove(k);
                model.insert(k, item);
            } else {
                let new_picture = !same_picture(&old.thumb, &item.thumb);
                let picture = item.valid && (!old.valid || new_picture);
                let shown = old.valid != item.valid || new_picture;
                moved.written += 1;
                moved.changed += usize::from(shown || (old.current, old.selected, old.reject) != (item.current, item.selected, item.reject));
                moved.pictures += usize::from(picture);
                model.set_row_data(k, item);
            }
        } else {
            moved.entered += 1;
            moved.pictures += usize::from(item.valid);
            // Before the rows that stay, each at its own place; after them, at the end.
            model.insert(k.min(model.row_count()), item);
        }
    }
    match list {
        List::Strip => {
            crate::late_frames::count!("strip_tiles", moved.changed);
            crate::late_frames::count!("strip_pictures", moved.pictures);
        }
        List::Grid => {
            crate::late_frames::count!("grid_tiles", moved.changed);
            crate::late_frames::count!("grid_pictures", moved.pictures);
        }
    }
    moved
}
