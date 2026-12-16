//! A/B Compare started from the Library (the owner, 27 November 2026: a right press on any photo in the Library has the
//! photo view's two rows "Compare — send to A (left)" and "Compare — send to B (right)"; Falcon switches to the photo
//! view's normal A/B compare, "two chosen photos become A and B"): `roll_menu.rs` (`RollRows::compare`,
//! `RollView::menu_compare`), `roll_open.rs` (`open_to_compare`, `landed`, `at_landing`), `photo_menu_core.rs`
//! (the Library's offers, the rows' availability). A child module of `roll_review_tests.rs`, on the menu rows' rig (real
//! generated folders, a real right press, a real click on a row found by its words; the engine records the ranks it is
//! asked). The landing is the engine's acceptance as `folder_opening.rs` makes it: `landed` with the click's ticket,
//! then `at_landing` with the landed list's keys. The photo view's own row (`sel-to-compare`) records what it is
//! sent. Each row names the edit that makes it fail.
use super::*;
use crate::{library_open::Ticket, roll_open};

const TO_A: &str = "Compare — send to A (left)";
const TO_B: &str = "Compare — send to B (right)";

/// The click's landing (not `moving`).
const CLICK: Ticket = Ticket { session: 1, request: 1, moving: false };

type Sent = Rc<RefCell<Vec<(i32, i32)>>>;

impl Rig {
    /// The photo view's "send to" row, recorded (each send's place in the landed list and its half).
    fn record_sends(&self) -> Sent {
        let sent = Sent::default();
        let s = sent.clone();
        self.app.on_sel_to_compare(move |idx, half| s.borrow_mut().push((idx, half)));
        sent
    }
    /// The landing of the open asked last, as `folder_opening.rs` accepts it: the switch, then the end of the landing
    /// over a list of `keys`.
    fn land(&self, keys: &[PhotoKey]) {
        roll_open::landed(&self.app.as_weak(), CLICK);
        flush();
        roll_open::at_landing(&self.app, keys, 0);
    }
    /// The shown list's keys in its order (the list a small Library lands as, whole).
    fn keys(&self) -> Vec<PhotoKey> {
        self.shown().order.photos.to_vec()
    }
    /// The engine's asks since the last look.
    fn taken(&self) -> Vec<usize> {
        self.asked.borrow_mut().drain(..).collect()
    }
}

/// The halves two sends leave, by the photo view's own rule (`compare_halves_after_send`), Compare closed at first (a
/// fresh list closes it): `(a, b)`.
fn halves(sends: &[(i32, i32)], len: usize) -> (usize, usize) {
    let (mut on, mut pair) = (false, (0, 0));
    for &(idx, half) in sends {
        pair = crate::support::compare_halves_after_send(on, half, idx as usize, len, pair);
        on = true;
    }
    pair
}

/// THE ROWS: lit over the Library whenever its shown list holds two photos, on a roll tile's menu and on the Review
/// tile's menu over the Library, with the photo view's words; the Review tile's row opens its tile's photo.
///
/// FALSIFIER: `photo_menu_core.rs`, `view`: the Compare rows not enabled over the Library (`roll.is_some()`): dimmed.
#[test]
fn the_compare_rows_are_lit_over_the_library_on_both_menus() {
    let rig = panel_rig(&["a", "b"], 6);
    rig.menu_on(rig.rank_of("b", 1));
    assert!(rig.app.get_ctx_open(), "a roll tile's menu opened");
    assert!(rig.row_enabled(TO_A) && rig.row_enabled(TO_B), "both lit on a roll tile's menu");
    rig.app.set_ctx_open(false);
    flush();
    let x = rig.clear_of_panel(1);
    rig.click_with(x, true, false);
    rig.panel_open(3);
    right(&rig.app, rig.tile_at(0, 0));
    assert!(rig.app.get_sel_ctx_open(), "the Review tile's menu opened");
    assert!(rig.row_enabled(TO_A) && rig.row_enabled(TO_B), "both lit on the Review tile's menu over the Library");
    rig.taken();
    rig.press_row(TO_B);
    assert_eq!(rig.taken(), [x], "its row opens the panel tile's photo");
}

/// A Library whose shown list holds one photo: the two rows are there, dimmed, and a press opens nothing.
///
/// FALSIFIER (run red first): `photo_menu_core.rs`, `view`: `r.photos >= 1` (the rows lit with one photo).
#[test]
fn the_compare_rows_are_dimmed_over_a_library_of_one_photo() {
    let rig = menu_rig(&["a"], 1);
    rig.menu_on(0);
    assert!(rig.app.get_ctx_open(), "the menu opened");
    assert!(!rig.row_enabled(TO_A) && !rig.row_enabled(TO_B), "dimmed with one photo in the shown list");
    rig.press_row(TO_A);
    assert!(rig.taken().is_empty(), "a dimmed row opens nothing");
}

/// ONE PHOTO: the row opens the pressed photo through the photo's own way into the engine; at the landing that
/// switches to the photo view the pressed photo goes to the row's half and the next photo of the Library's order to
/// the other (the previous one for the last photo), each by who it is in the landed list (a window that starts
/// further on puts them at other places), and two sends of the photo view's own row leave them so. A plain open's
/// landing sends nothing.
///
/// FALSIFIERS (run red first): `roll_menu.rs`, `menu_compare`: `photos.get(rank + 2)` for the next photo (the wrong
/// partner); `roll_open.rs`, `at_landing`: send the pressed photo first and the other photo after (the focus
/// then ends on the other photo's half, not the pressed photo's); `accept_open`: drop
/// `PENDING.with(|p| p.set(staged))` (nothing is sent).
#[test]
fn a_compare_row_opens_the_photo_with_the_next_photo_in_the_other_half() {
    let rig = menu_rig(&["a", "b"], 4);
    let sent = rig.record_sends();
    let keys = rig.keys();
    let len = keys.len();
    let r = rig.rank_of("a", 2);
    rig.menu_on(r);
    rig.press_row(TO_B);
    assert_eq!(rig.taken(), [r], "the pressed photo is opened");
    assert!(rig.app.get_library_view(), "the Library stays until the list lands");
    rig.land(&keys);
    assert!(!rig.app.get_library_view(), "the landing shows the photo view");
    let s = sent.borrow_mut().drain(..).collect::<Vec<_>>();
    assert_eq!(s, [((r + 1) as i32, 0), (r as i32, 1)], "the next photo to A, then the pressed photo to B");
    assert_eq!(halves(&s, len), (r + 1, r), "A shows the next photo, B the pressed photo");
    // The last photo pairs with the previous one; the landed list a window starting at the third photo.
    library(&rig.app, true);
    rig.frame();
    let last = len - 1;
    rig.menu_on(last);
    rig.press_row(TO_A);
    assert_eq!(rig.taken(), [last]);
    rig.land(&keys[2..]);
    let s = sent.borrow_mut().drain(..).collect::<Vec<_>>();
    assert_eq!(s, [((last - 1 - 2) as i32, 1), ((last - 2) as i32, 0)], "the previous photo to B, the pressed photo to A, at their places in the window");
    assert_eq!(halves(&s, len - 2), (last - 2, last - 3));
    // A plain open's landing sends nothing.
    library(&rig.app, true);
    rig.frame();
    rig.click_with(1, false, false);
    assert_eq!(rig.taken(), [1]);
    rig.land(&keys);
    assert!(sent.borrow().is_empty(), "a click's landing is not a compare");
}

/// TWO CHOSEN PHOTOS BECOME A AND B: with exactly two photos chosen, the row pressed on one of them puts it in the
/// row's half and the other chosen photo in the other half (both rows); three chosen, or the pressed photo outside a
/// selection of two, pair with the next photo. Two chosen photos far apart (the owner, 3 December 2026: "it should be
/// able to compare any photos"): the landed list holds each one's own stretch without the photos between them, and
/// both go to their halves.
///
/// FALSIFIERS (run red first): `roll_menu.rs`, `menu_compare`: `s.choice.len() >= 2` for `== 2` (three chosen pair
/// with a chosen photo); drop `&& s.choice.contains(&snapshot, pressed)` (a photo outside the two pairs with one of
/// them); `roll_open.rs`, `at_landing`: send the pressed photo alone (an unchosen neighbour appears).
#[test]
fn two_chosen_photos_become_a_and_b() {
    let rig = menu_rig(&["a", "b"], 4);
    let sent = rig.record_sends();
    let keys = rig.keys();
    let take = || sent.borrow_mut().drain(..).collect::<Vec<_>>();
    let (x, y) = (rig.rank_of("a", 1), rig.rank_of("b", 2));
    rig.click_with(x, true, false);
    rig.click_with(y, true, false);
    assert_eq!(rig.chosen().len(), 2);
    for (on, other, row, half) in [(x, y, TO_A, 0), (y, x, TO_A, 0), (x, y, TO_B, 1), (y, x, TO_B, 1)] {
        library(&rig.app, true);
        rig.frame();
        rig.menu_on(on);
        rig.press_row(row);
        assert_eq!(rig.taken(), [on], "{row} on {on}: the pressed photo is opened");
        rig.land(&keys);
        let s = take();
        assert_eq!(s, [(other as i32, 1 - half), (on as i32, half)], "{row} on {on}: the other chosen photo to the other half");
        let pair = halves(&s, keys.len());
        assert_eq!(if half == 0 { pair } else { (pair.1, pair.0) }, (on, other), "{row} on {on}");
    }
    // The pressed photo outside the two: its next photo.
    let z = (0..keys.len() - 1).find(|r| ![x, y].contains(r) && ![x, y].contains(&(r + 1))).expect("a photo away from the two");
    library(&rig.app, true);
    rig.frame();
    rig.menu_on(z);
    rig.press_row(TO_A);
    rig.land(&keys);
    assert_eq!(take(), [((z + 1) as i32, 1), (z as i32, 0)], "a photo outside the two pairs with its next photo");
    // The two chosen photos far apart: the landed list holds each one's own stretch, the photos between them left out
    // (`Source::two_stretches`); both go to their halves, each by who it is in that list.
    library(&rig.app, true);
    rig.frame();
    rig.menu_on(x);
    rig.press_row(TO_B);
    assert!(y > x + 1, "photos lie between the two");
    let window: Vec<PhotoKey> = keys.iter().copied().enumerate().filter(|&(r, _)| r <= x || r >= y).map(|(_, k)| k).collect();
    rig.land(&window);
    assert_eq!(take(), [((x + 1) as i32, 0), (x as i32, 1)], "B the pressed photo, A the other, from their own stretches");
    // Three chosen: the next photo.
    library(&rig.app, true);
    rig.frame();
    let w = (0..keys.len()).find(|r| ![x, y, x + 1].contains(r)).expect("a third photo");
    rig.click_with(w, true, false);
    assert_eq!(rig.chosen().len(), 3);
    rig.menu_on(x);
    rig.press_row(TO_A);
    rig.land(&keys);
    assert_eq!(take(), [((x + 1) as i32, 1), (x as i32, 0)], "three chosen: the next photo");
}

/// THE REQUEST DIES WITH ITS OPEN: another open the engine takes (a click on a tile) replaces it; an error drops it; a
/// refusal of a later open leaves it (its own open still lands); a landing the engine asked for by itself (`moving`)
/// leaves it for the click's; the Library left before the landing drops it (no switch, nothing sent, nothing later); a
/// stale menu (the selection changed under it) opens nothing.
///
/// FALSIFIERS (run red first): `roll_open.rs`, `accept_open`: `if staged.is_some() { PENDING... }` (a plain open keeps
/// the earlier compare); in `landed`, `ARMED.with(|a| a.set(ask))` before the Library check (the Library left still
/// sends); `photo_menu.rs`, `WAYS`: the Library's `STRAIGHT` for CompareA (a stale menu's row opens). (The `Err` arm's
/// own clear of `PENDING` is not seen here: an error also clears `ASKED`, and the next open the engine takes replaces
/// the request, so dropping that clear stayed green.)
#[test]
fn the_compare_request_dies_with_its_open() {
    let rig = menu_rig(&["a", "b"], 4);
    let sent = rig.record_sends();
    let keys = rig.keys();
    let take = || sent.borrow_mut().drain(..).collect::<Vec<_>>();
    let compare_on = |rank: usize| {
        library(&rig.app, true);
        rig.frame();
        rig.menu_on(rank);
        rig.press_row(TO_A);
    };
    // Another open replaces it.
    compare_on(2);
    rig.click_with(5, false, false);
    assert_eq!(rig.taken(), [2, 5]);
    rig.land(&keys);
    assert!(take().is_empty(), "the click's open replaced the compare");
    // A moving landing leaves it for the click's.
    compare_on(2);
    roll_open::landed(&rig.app.as_weak(), Ticket { moving: true, ..CLICK });
    roll_open::at_landing(&rig.app, &keys, 0);
    assert!(take().is_empty() && rig.app.get_library_view(), "the engine's own landing switches and sends nothing");
    rig.land(&keys);
    assert_eq!(take(), [(3, 1), (2, 0)], "the click's landing sends it");
    // The engine's answers, one by one (the click's way into the engine wired again, answering as told).
    let answer = Rc::new(Cell::new(1i8));
    let (a, asked) = (answer.clone(), rig.asked.clone());
    roll_open::wire(&rig.app, &rig.view, Box::new(move |_, rank| {
        asked.borrow_mut().push(rank);
        match a.get() { 1 => Ok(true), 0 => Ok(false), _ => Err(std::io::Error::other("no worker")) }
    }));
    // A refusal of a later open leaves the compare its open carries.
    compare_on(2);
    answer.set(0);
    rig.click_with(5, false, false);
    answer.set(1);
    rig.land(&keys);
    assert_eq!(take(), [(3, 1), (2, 0)], "the refused click changed nothing: the compare lands");
    // An error drops it: the next open's landing sends nothing.
    compare_on(2);
    answer.set(-1);
    rig.click_with(5, false, false);
    answer.set(1);
    rig.land(&keys);
    assert!(take().is_empty(), "after the error nothing waits");
    library(&rig.app, true);
    rig.frame();
    rig.click_with(6, false, false);
    rig.land(&keys);
    assert!(take().is_empty(), "nor at the next open's landing");
    // The Library left before the landing.
    compare_on(2);
    library(&rig.app, false);
    rig.view.borrow_mut().frame(&rig.app, None);
    flush();
    rig.land(&keys);
    assert!(take().is_empty(), "the Library left: nothing is sent");
    library(&rig.app, true);
    rig.frame();
    rig.land(&keys);
    assert!(take().is_empty(), "and nothing is left for a later landing");
    rig.taken();
    // A stale menu: the selection changed under it (the roll back after the Library was left).
    rig.until(keys.len());
    rig.menu_on(2);
    rig.ctrl("a");
    assert!(rig.app.get_ctx_open(), "the menu is still open");
    rig.press_row(TO_A);
    assert!(!rig.app.get_ctx_open(), "the stale menu closed");
    assert!(rig.taken().is_empty(), "a stale menu's row opens nothing");
    rig.land(&keys);
    assert!(take().is_empty(), "and carries nothing");
}
