//! THE ROWS OF THE VIEW OF ONE PHOTO PRESSED WHILE THE LIBRARY IS SHOWN, from the Mac's menu bar (Zoom 1:1, Zoom to
//! Fit, the info panel row, Photo Grid, Filmstrip, Compare A|B) and the title bar's Compare button, on Windows and on a
//! Mac (the owner, 7 December 2026: "each of the others belongs to the view of one photo, so choosing it opens the
//! outlined photo in that view and does it there", and "compare simply takes the user to photo view's compare"). The
//! Library's menus open their own photo (`roll_menu.rs`, `RollRows::open_for_row`).
//!
//! - **Which photo** ([`RollView::row_photo`]; the main session's decision, 7 December 2026): the outlined photo; when no
//!   photo is outlined and photos are chosen, the first chosen photo in the shown order, on every cut: also on Months and
//!   Years with the Review panel closed or in the Library's full screen, where the Library's selection keys do not reach
//!   the choice (`choice::Asker::of_keys`) but the choice is kept and a Review tile opens its photos there too (the main
//!   session's decision, 8 December 2026). The chosen photos stay chosen.
//! - **A press** ([`open_row`]): that photo opens in the photo view through the same way into the engine as a click on
//!   a photo's tile (on Months and Years a card's click goes down a level instead), and once it has landed the row is
//!   pressed there, once, through the photo view's own row and its gates (`roll_open::open_for_row`, `view_rows::act`).
//!   The title bar's Compare button cannot be pressed in the Library's full view (its immersive guard); the Mac's View
//!   menu row and Compare's key can.
//! - **Compare A|B** ([`RollView::compare_photo`]; the owner, 13 December 2026, question 8, answer A, and question 16:
//!   "only C works"): the title bar's button, the Mac's View menu row and Compare's key (C unless the person rebound it,
//!   `keyboard.rs`, through the button's own `library-compare`) always have a photo to open while the Library's list
//!   holds two photos: the photo the rows open, else on Months and Years the first photo of the card the arrow keys
//!   outlined (the main session's reading, 13 December 2026: that is where the person is), else the first photo on
//!   screen (on Months and Years the first photo of the topmost month or year shown), else the Library's first photo.
//!   B is the photo view's own (the next photo, or the one before at the end). Fewer than two photos: dark.
//! - **Zoom to Fit and the info panel row** are switched off in the Library (`ViewRow::off_in_library`): greyed, and a
//!   press does nothing.
//! - **Lit** ([`RollView::row_photos`]; Compare: [`RollView::compare_photos`]): when there is such a photo, with the
//!   gates of the row's own press (the Mac's menu bar: `roll_menubar.rs`; the title bar's button: `library-compare-on`,
//!   written each tick by [`RollView::publish_compare`]).
use super::*;
use crate::view_rows::ViewRow;
use std::cell::RefCell;

impl RollView {
    /// How many photos the Library's list holds when there is a photo the rows would open ([`Self::row_photo`]), else
    /// `None`. Reads a few fields a tick; the chosen photos are not walked (a choice counts on every cut). Asked by
    /// the Mac's menu bar (`roll_menubar.rs`), which only the Mac and the tests compile.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn row_photos(&self) -> Option<usize> {
        let s = self.session.as_ref()?;
        let snapshot = s.shown.as_ref()?;
        let outlined = !snapshot.cards() && s.current.rank(snapshot).is_some();
        (outlined || !s.choice.is_empty()).then_some(snapshot.order.photos.len())
    }
    /// THE PHOTO THE ROWS OPEN, in the shown snapshot by its rank: the outlined photo, else the first chosen photo in
    /// the shown order. `None`: no such photo.
    fn row_photo(&mut self, app: &MainWindow) -> Option<(Arc<RollSnapshot>, usize)> {
        if let Some((snapshot, rank, _)) = self.outline(app) {
            return Some((snapshot, rank));
        }
        let s = self.session.as_mut()?;
        let snapshot = s.shown.clone()?;
        s.choice.sync(&snapshot);
        let first = *s.choice.keys(&snapshot).first()?;
        let rank = *snapshot.order.ranks.get(&first)?;
        Some((snapshot, rank))
    }
    /// How many photos the Library's list holds, for Compare A|B (`None`: no list shown): Compare always has a photo to
    /// open there ([`Self::compare_photo`]), so it is lit with two. Reads a field a tick.
    pub(crate) fn compare_photos(&self) -> Option<usize> {
        Some(self.session.as_ref()?.shown.as_ref()?.order.photos.len())
    }
    /// THE PHOTO COMPARE A|B OPENS AS A, in the shown snapshot by its rank: the photo the rows open
    /// ([`Self::row_photo`]); else on Months and Years the first photo of the card the arrow keys outlined, while the
    /// outline is still on it; else the first photo on screen ([`RollView::first_on_screen`]); else the Library's first
    /// photo. `None`: the list is empty or not shown.
    fn compare_photo(&mut self, app: &MainWindow) -> Option<(Arc<RollSnapshot>, usize)> {
        if let Some(found) = self.row_photo(app) {
            return Some(found);
        }
        let s = self.session.as_ref()?;
        let snapshot = s.shown.clone()?;
        let keyed = s.keyed_card.filter(|&p| snapshot.cards() && s.current == Current::Photo(p));
        let card = keyed.and_then(|p| snapshot.photo_for_item(snapshot.item_for(p)?));
        let rank = card.and_then(|p| snapshot.order.ranks.get(&p).copied())
            .or_else(|| self.first_on_screen(app))
            .or_else(|| (!snapshot.order.photos.is_empty()).then_some(0))?;
        Some((snapshot, rank))
    }
    /// The title bar's Compare button while the Library is shown (`library-compare-on`): lit when the Library's list
    /// holds the two photos the photo view's Compare needs ([`Self::compare_photos`]). Each tick, written on a change.
    pub(super) fn publish_compare(&self, app: &MainWindow) {
        let on = app.get_library_mounted() && self.compare_photos().is_some_and(|n| n >= 2);
        if app.get_library_compare_on() != on {
            app.set_library_compare_on(on);
        }
    }
}

/// A PRESS OF A ROW OF THE VIEW OF ONE PHOTO while the Library is shown: the photo the rows open
/// ([`RollView::row_photo`]; Compare A|B: [`RollView::compare_photo`]) opens in the photo view, carrying `row` to its
/// landing. Nothing without such a photo, Compare A|B nothing with fewer than two photos in the Library's list, and
/// Zoom to Fit and the info panel row nothing at all ([`ViewRow::off_in_library`]). The caller keeps the row's own gate.
pub(crate) fn open_row(app: &MainWindow, roll: &RefCell<RollView>, row: ViewRow) {
    if row.off_in_library() {
        return;
    }
    let photo = |v: &mut RollView| if row == ViewRow::Compare { v.compare_photo(app) } else { v.row_photo(app) };
    let Some((shown, rank)) = roll.try_borrow_mut().ok().and_then(|mut v| photo(&mut v)) else { return };
    if row == ViewRow::Compare && shown.order.photos.len() < 2 {
        return;
    }
    crate::roll_open::open_for_row(&shown, rank, row);
}

/// Wires the title bar's Compare button while the Library is shown (`library-compare`, called by `toolbar-action`
/// behind the button's own gate, a blocking dialog, and by Compare's key behind the keys' gate, `keyboard.rs`): a
/// press opens the photo in the photo view's Compare.
pub(crate) fn wire(app: &MainWindow, roll: &Rc<RefCell<RollView>>) {
    let (aw, r) = (app.as_weak(), roll.clone());
    app.on_library_compare(move || {
        if let Some(app) = aw.upgrade() {
            open_row(&app, &r, ViewRow::Compare);
        }
    });
}
