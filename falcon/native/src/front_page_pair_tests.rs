//! THE FRONT PAGE'S PAIR OF BUTTONS "Show all in photo view" | "Show all in library" (front_page.slint, "THE PAIR"; the
//! owner, 1 December 2026: "both places; always show pair; show all in photo view & show all in library" and "if too
//! narrow then shorten to Open in [icon] and even shorter then [icon], but in normal cases the full show all in ...
//! [icon]"). In the window, on the page the front page tests build (`front_page_view_tests.rs`, its helpers). Rig
//! tests (no window, no GPU).

use std::cell::RefCell;
use std::rc::Rc;

use super::tests::{blocks, card, page, parts};
use super::*;
use crate::test_rig::{click, find, flush, hover, rect, R};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn heading_pair(app: &ui::MainWindow) -> (R, R) {
    (rect(&find(app, "FrontPage::showphoto")[0]), rect(&find(app, "FrontPage::showall")[0]))
}

fn tip_at(app: &ui::MainWindow, r: R) -> String {
    hover(app, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    flush();
    let text = app.global::<ui::Tip>().get_text().to_string();
    hover(app, 5.0, 900.0);
    flush();
    text
}

/// THE PAGE'S PAIR IN ITS THREE FORMS, BY THE ROOM. A short folder name in a wide grid: the full words, the photo
/// view's button 8 px left of the Library's, which ends at the grid's right edge; no tooltip (the words are there). A
/// long name: both buttons shorten together ("Open in" and the icon), each with its full words as its tooltip. A grid
/// with no room for that: the icons alone (the icon and 12 px each side), with the same tooltips.
///
/// In every form with words the icon stands AFTER them: it ends 12 px inside the button's right edge.
///
/// FALSIFIERS (each seen red): front_page.slint, `pair-form`'s first test always true (the full words in every
/// room); `showphoto`'s `tip` the Library's words; controls.slint `ActionBtn`, `icon-x` without `label-text.width`
/// (the icon drawn over the first letters: the state the owner's sheet caught).
#[test]
fn the_pages_pair_shortens_together_by_the_room_and_says_its_full_words() {
    let cards = vec![card("folders", 0, blocks(3))];
    let (app, l) = page(1600.0, &cards);
    let top = rect(&find(&app, "MainWindow::frontpage")[0]);
    let (photo, library) = heading_pair(&app);
    assert!(near(library.0 + library.2 - top.0, l.grid_x + l.grid_w), "the Library's button ends at the grid's right edge");
    assert!(near(photo.0 + photo.2 + 8.0, library.0), "the photo view's button 8 px left of it ({photo:?}, {library:?})");
    assert!(photo.2 > 120.0 && library.2 > 120.0, "the full words ({photo:?}, {library:?})");
    assert_eq!((tip_at(&app, photo), tip_at(&app, library)), (String::new(), String::new()), "the full words need no tooltip");
    let icons_after = |what: &str| {
        let (photo, library) = heading_pair(&app);
        let (pi, li) = (rect(&find(&app, "ActionBtn::photoicon")[0]), rect(&find(&app, "ActionBtn::libicon")[0]));
        assert!(near(pi.0 + pi.2, photo.0 + photo.2 - 12.0) && near(li.0 + li.2, library.0 + library.2 - 12.0), "{what}: the icons after the words ({pi:?} in {photo:?}, {li:?} in {library:?})");
    };
    icons_after("the full words");
    let full = (photo.2, library.2);

    app.set_front_page_name("a folder name long enough to take half of the grid's width whatever the font, and more than that".into());
    app.set_front_grid_w(480.0);
    flush();
    let (photo, library) = heading_pair(&app);
    assert!(photo.2 < full.0 && library.2 < full.1 && photo.2 > 60.0 && library.2 > 60.0, "both shortened to \"Open in\" and the icon ({photo:?}, {library:?})");
    assert!(near(photo.0 + photo.2 + 8.0, library.0));
    icons_after("\"Open in\"");
    assert_eq!((tip_at(&app, photo).as_str(), tip_at(&app, library).as_str()), ("Show all in photo view", "Show all in library"));

    app.set_front_grid_w(150.0);
    flush();
    let (photo, library) = heading_pair(&app);
    assert!(near(photo.2, 18.0 + 24.0) && near(library.2, 22.0 + 24.0), "the icons alone ({photo:?}, {library:?})");
    assert_eq!((tip_at(&app, photo).as_str(), tip_at(&app, library).as_str()), ("Show all in photo view", "Show all in library"));
}

/// THE PHOTO VIEW'S BUTTONS CALL THEIR OWN CALLBACKS: the page's is `show-all-in-photo-view`; a card's is
/// `front-photo` with that card's folder; neither enters a folder nor asks for the Library.
///
/// FALSIFIER (front_page.slint, seen red): the card's `photobtn` calls `root.library(…)`.
#[test]
fn the_photo_view_buttons_call_their_own_callbacks() {
    let cards = vec![card("folders", 0, blocks(3))];
    let (app, _) = page(1600.0, &cards);
    let said = Rc::new(RefCell::new(Vec::<String>::new()));
    app.on_front_enter({ let s = said.clone(); move |p, _| s.borrow_mut().push(format!("enter {p}")) });
    app.on_front_library({ let s = said.clone(); move |p| s.borrow_mut().push(format!("library {p}")) });
    app.on_front_show_all({ let s = said.clone(); move || s.borrow_mut().push("show-all".into()) });
    app.on_front_photo({ let s = said.clone(); move |p| s.borrow_mut().push(format!("photo {p}")) });
    app.on_show_all_in_photo_view({ let s = said.clone(); move || s.borrow_mut().push("show-all-photo".into()) });
    let (photo, _) = heading_pair(&app);
    click(&app, photo.0 + photo.2 / 2.0, photo.1 + photo.3 / 2.0);
    let shown = find(&app, "FrontPage::card");
    let card_photo = parts(&shown[0], "FolderCard::photobtn")[0];
    click(&app, card_photo.0 + card_photo.2 / 2.0, card_photo.1 + card_photo.3 / 2.0);
    assert_eq!(*said.borrow(), ["show-all-photo".to_owned(), format!("photo {}", cards[0].path.display())]);
}
