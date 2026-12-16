//! THE FRONT PAGE OF FOLDER CARDS, LAID OUT AND DRAWN (`front_page_view.rs`, front_page.slint; 29 November 2026): the
//! grid's columns and centring at the owner's window widths, each card and block case from fixture models (the parts
//! with no built counterpart at the boards' numbers, "1b" and "2c" as the owner's notes say), the drawn places equal to
//! Rust's, and the clicks. Rig tests (no window).

use std::path::PathBuf;
use std::sync::Arc;

use slint::{ModelRc, VecModel};

use super::*;
use crate::folder_facts::{Mark, Marks, Own};
use crate::front_page::{Block, Card, Kind, Slot};
use crate::test_rig::{boot_photo, click, find, flush, rect, E, R};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn base() -> PathBuf {
    std::env::temp_dir().join("falcon-frontpage-fixture")
}

fn block(name: &str, kind: Kind, folders: usize) -> Block {
    let shown = if kind == Kind::OnlyFolders { if folders > 4 { 3 } else { folders } } else { 0 };
    Block {
        name: name.into(),
        path: base().join("card").join(name),
        own: Own::Ordinary,
        cloud: false,
        photos_all_online_only: false,
        counted: true,
        photos: if matches!(kind, Kind::Raw | Kind::Finished | Kind::Both) { 5 } else { 0 },
        folders,
        kind,
        cells: vec![Kind::Raw; shown],
        more: folders.saturating_sub(shown),
    }
}

pub(super) fn card(name: &str, photos: usize, blocks: Vec<Block>) -> Card {
    Card {
        name: name.into(),
        path: base().join(name),
        own: Own::Ordinary,
        readable: true,
        availability_known: true,
        cloud: false,
        photos_all_online_only: false,
        counted: true,
        photos,
        folders: blocks.len(),
        kind: if photos > 0 { Kind::Raw } else if blocks.is_empty() { Kind::NothingViewable } else { Kind::OnlyFolders },
        marks: Some(Marks { positions: Arc::from(vec![Mark { at: 0.25, reject: false }, Mark { at: 0.75, reject: true }]), picks: 1, rejects: 1 }),
        covers: [Some(Slot::CloudOnly), Some(Slot::Failed), Some(Slot::NoPhoto)],
        blocks,
    }
}

pub(super) fn blocks(n: usize) -> Vec<Block> {
    (0..n).map(|i| block(&format!("b{i}"), [Kind::Raw, Kind::Finished, Kind::Both, Kind::OnlyFolders, Kind::NothingViewable][i % 5], 7)).collect()
}

/// THE GRID AT THE OWNER'S WIDTHS ("3a": the cards keep their 480 px; as many columns as fit, the grid centred, a short
/// last row centred): 3 columns at 1600 (68 px each side), 2 at 1200, 1 at 960 and 1 at the smallest window (half a
/// 1080p screen at 150 %, 640). Rows 36 px apart, each as tall as its tallest card; the first row at 100.
///
/// FALSIFIERS (front_page_view.rs, each seen red): `+ COL_GAP` dropped from `columns` (2 columns at 1600); the last
/// row's own `x0` replaced by the grid's left edge (the short row starts at the left).
#[test]
fn the_grid_fits_480_cards_with_the_margin_and_centres_them_and_the_short_row() {
    for (width, cols, x) in [(1600.0, 3, 68.0), (1200.0, 2, 114.0), (960.0, 1, 240.0), (640.0, 1, 80.0)] {
        assert_eq!(columns(width), cols, "{width}: columns");
        let looks = [Look::Photos, Look::Both, Look::Name, Look::Folders, Look::Empty, Look::Photos, Look::Both];
        let l = layout(width, &looks);
        assert!(near(l.grid_x, x) && near(l.grid_w, cols as f32 * 480.0 + (cols - 1) as f32 * 12.0), "{width}: the grid {l:?}");
        assert!(l.grid_x >= 68.0, "{width}: at least the side margin");
        for (i, r) in l.cards.iter().enumerate() {
            let (row, col) = (i / cols, i % cols);
            let in_row = looks.len().min((row + 1) * cols) - row * cols;
            let x0 = ((width - (in_row as f32 * 480.0 + (in_row - 1) as f32 * 12.0)) / 2.0).floor();
            assert!(near(r.x, x0 + col as f32 * 492.0) && near(r.w, 480.0), "{width}: card {i} across ({r:?})");
            assert!(near(r.h, card_height(looks[i])), "{width}: card {i}'s height");
        }
        let mut y = 100.0;
        for row in looks.chunks(cols).enumerate() {
            let h = row.1.iter().map(|&k| card_height(k)).fold(0.0, f32::max);
            assert!(near(l.cards[row.0 * cols].y, y), "{width}: row {} at {y}", row.0);
            y += h + 36.0;
        }
        assert!(near(l.content_h, y - 36.0 + 64.0), "{width}: the page's height");
    }
    let one = layout(1600.0, &[Look::Photos]);
    assert!(near(one.cards[0].x, 560.0) && near(one.grid_x, 560.0), "one card stands in the middle");
}

/// THE CARDS' AND BLOCKS' NUMBERS (the boards' for the parts with no built counterpart; the owner's notes for "1b" and
/// "2c"): the card heights; the covers of a card of photos and of one with both; the blocks for 1 to 6 folders, more
/// than six as five and "+n folders" (2c), and a card with both as a column of one to three, more as two and "+n";
/// the variant-7 small folders by the main session's rule; the outline folder; the chevron.
///
/// FALSIFIERS (front_page_view.rs, each seen red): `v[5].1 = n - 5;` → `n - 6` (2c's count); `264.0 + 40.0` → `264.0 +
/// 24.0` in `card_height` (1b's 304).
#[test]
fn the_cards_and_blocks_take_the_boards_numbers_and_the_owners_notes() {
    // 1b: the bar, then 12 px under it the button; the card 304 high. Only folders: 290. Photos only: 254.
    assert_eq!(bar_and_button(Look::Both), (246.0, 264.0));
    assert!(near(246.0 + 6.0 + 12.0, 264.0));
    assert_eq!((card_height(Look::Both), card_height(Look::Folders), card_height(Look::Photos), card_height(Look::Name), card_height(Look::Empty)), (304.0, 290.0, 254.0, 240.0, 240.0));
    assert_eq!(bar_and_button(Look::Folders), (-1.0, 250.0));
    assert_eq!(bar_and_button(Look::Photos), (246.0, -1.0));
    for look in [Look::Folders, Look::Both] {
        assert!(bar_and_button(look).1 + BUTTON_H <= card_height(look), "the built button fits the footer");
    }
    // The covers.
    let r = |v: Vec<Rect>| v.iter().map(|r| (r.x, r.y, r.w, r.h)).collect::<Vec<_>>();
    assert_eq!(r(cover_slots(Look::Photos)), [(0.0, 0.0, 318.0, 212.0), (322.0, 0.0, 158.0, 104.0), (322.0, 108.0, 158.0, 104.0)]);
    assert_eq!(r(cover_slots(Look::Both)), [(0.0, 0.0, 158.0, 212.0), (162.0, 0.0, 158.0, 104.0), (162.0, 108.0, 158.0, 104.0)]);
    assert!(cover_slots(Look::Folders).is_empty() && cover_slots(Look::Name).is_empty() && cover_slots(Look::Empty).is_empty());
    // The blocks of a card of folders.
    let b = |look, n| block_slots(look, n).iter().map(|(r, p)| (r.x, r.y, r.w, r.h, *p)).collect::<Vec<_>>();
    assert_eq!(b(Look::Folders, 1), [(0.0, 0.0, 480.0, 212.0, 0)]);
    assert_eq!(b(Look::Folders, 2), [(0.0, 0.0, 238.0, 212.0, 0), (242.0, 0.0, 238.0, 212.0, 0)]);
    assert_eq!(b(Look::Folders, 3), [(0.0, 0.0, 157.0, 212.0, 0), (161.0, 0.0, 157.0, 212.0, 0), (323.0, 0.0, 157.0, 212.0, 0)]);
    assert_eq!(b(Look::Folders, 4), [(0.0, 0.0, 238.0, 104.0, 0), (242.0, 0.0, 238.0, 104.0, 0), (0.0, 108.0, 238.0, 104.0, 0), (242.0, 108.0, 238.0, 104.0, 0)]);
    assert_eq!(b(Look::Folders, 5), [(0.0, 0.0, 157.0, 104.0, 0), (161.0, 0.0, 157.0, 104.0, 0), (323.0, 0.0, 157.0, 104.0, 0), (0.0, 108.0, 238.0, 104.0, 0), (242.0, 108.0, 238.0, 104.0, 0)]);
    let six = [(0.0, 0.0), (161.0, 0.0), (323.0, 0.0), (0.0, 108.0), (161.0, 108.0), (323.0, 108.0)];
    assert_eq!(b(Look::Folders, 6), six.map(|(x, y)| (x, y, 157.0, 104.0, 0)), "2c: with exactly six, all six");
    let nine = b(Look::Folders, 9);
    assert_eq!(nine.len(), 6, "2c: a 3 x 2 grid");
    assert_eq!(nine[5].4, 4, "2c: the sixth reads +n, n the folders not shown (9 - 5)");
    assert!(nine[..5].iter().all(|x| x.4 == 0));
    // The column of a card with both (the main session's extension of 2c).
    assert_eq!(b(Look::Both, 1), [(324.0, 0.0, 156.0, 212.0, 0)]);
    assert_eq!(b(Look::Both, 2), [(324.0, 0.0, 156.0, 104.0, 0), (324.0, 108.0, 156.0, 104.0, 0)]);
    assert_eq!(b(Look::Both, 3), [(324.0, 0.0, 156.0, 68.0, 0), (324.0, 72.0, 156.0, 68.0, 0), (324.0, 144.0, 156.0, 68.0, 0)]);
    assert_eq!(b(Look::Both, 5), [(324.0, 0.0, 156.0, 68.0, 0), (324.0, 72.0, 156.0, 68.0, 0), (324.0, 144.0, 156.0, 68.0, 3)]);
    // The small folders (variant 7): the area's side min(76, 0.85 x (h - 17), 0.53 x w).
    let p = block_parts(480.0, 212.0, 4, 4, 0);
    assert_eq!(r(p.cells.clone()), [(202.0, 67.0, 35.0, 28.0), (243.0, 67.0, 35.0, 28.0), (202.0, 108.0, 35.0, 28.0), (243.0, 108.0, 35.0, 28.0)], "at full size: the boards' 35 x 28 at 0/41 and 4/45 in a 76 px area whose top is 63 (3.5 below the middle of the 195 px above the name)");
    assert_eq!((p.chev.x, p.chev.w, p.chev.h), (466.0, 8.0, 13.0), "the chevron 6 px in, 8 x 13");
    assert!(near(p.chev.y + p.chev.h / 2.0, 63.0 - 3.5 + 76.0 / 2.0 + 3.5), "centred on the area");
    let small = block_parts(238.0, 104.0, 4, 3, 5);
    let a = 0.85 * (104.0 - 17.0);
    assert!(near(small.cells[0].w, 35.0 * a / 76.0) && small.cells.len() == 3, "the side by the rule: {a}");
    assert!(near(small.more_size, 18.0 * a / 76.0) && near(small.more_at.x, small.cells[0].x + 41.0 * a / 76.0), "+n on the fourth's place");
    let tiny = block_parts(156.0, 68.0, 4, 2, 0);
    assert!(near(tiny.cells[0].w, 35.0 * 0.85 * 51.0 / 76.0) && (tiny.chev.w, tiny.chev.h) == (6.0, 10.0), "a small area's chevron is 6 x 10");
    assert!(tiny.cells.iter().all(|c| c.y + c.h <= 68.0 - 17.0 + 0.01), "never into the name line");
    // The outline folder: min(64, 0.9 x room, 0.4 x w), 0.625 as tall, centred above the name.
    let g = block_parts(157.0, 104.0, 1, 0, 0).glyph;
    assert!(near(g.w, 62.8) && near(g.h, 62.8 * 0.625) && near(g.x + g.w / 2.0, 78.5) && near(g.y + g.h / 2.0, 87.0 / 2.0), "{g:?}");
    assert_eq!(block_parts(157.0, 104.0, 0, 0, 0), BlockParts::default(), "not counted: its name only");
}

/// The page's window with the given cards laid out as the page lays them out, at `width`.
pub(super) fn page(width: f32, cards: &[Card]) -> (ui::MainWindow, Layout) {
    let app = boot_photo(width, 1000.0);
    app.set_empty_state(true);
    app.set_front_page_folder(base().to_string_lossy().as_ref().into());
    app.set_front_page_name("2026".into());
    let l = layout(width, &cards.iter().map(look).collect::<Vec<_>>());
    let mut images = HashMap::new();
    let rows: Vec<ui::FrontCard> = cards.iter().enumerate().map(|(i, c)| front_card(c, l.cards[i], i, &mut images, 240)).collect();
    app.set_front_cards(ModelRc::new(VecModel::from(rows)));
    app.set_front_content_h(l.content_h);
    app.set_front_grid_x(l.grid_x);
    app.set_front_grid_w(l.grid_w);
    flush();
    (app, l)
}

pub(super) fn parts(e: &E, id: &str) -> Vec<R> {
    e.query_descendants().match_id(id).find_all().iter().map(rect).collect()
}

/// EACH CARD CASE IS DRAWN WHERE RUST PUTS IT: a card of photos, of folders (six; nine as 2c), of both (1b, five
/// folders) and "No photos", and one not counted yet. The page's cards, covers, blocks, bar and button stand at Rust's
/// places; the parts each case has, and only those; the heading and the page button on the grid's edges.
///
/// FALSIFIERS (front_page.slint, each seen red): `x: s.at.x;` → `x: 0;` on a card's cover slots; `y: root.card.bar-y;`
/// → `y: 240px;` on the bar.
#[test]
fn each_card_case_is_drawn_where_rust_puts_it() {
    let mut uncounted = card("waiting", 0, Vec::new());
    uncounted.counted = false;
    let cards = vec![
        card("photos", 12, Vec::new()),
        card("six", 0, blocks(6)),
        card("nine", 0, blocks(9)),
        card("both", 3, blocks(5)),
        card("empty", 0, Vec::new()),
        uncounted,
    ];
    let (app, l) = page(1600.0, &cards);
    let shown = find(&app, "FrontPage::card");
    assert_eq!(shown.len(), cards.len(), "every card held is drawn");
    let top = rect(&find(&app, "MainWindow::frontpage")[0]);
    for (i, (e, c)) in shown.iter().zip(&cards).enumerate() {
        let at = rect(e);
        let want = l.cards[i];
        assert!(near(at.0 - top.0, want.x) && near(at.1 - top.1, want.y) && near(at.2, 480.0) && near(at.3, want.h), "card {i}: drawn {at:?}, Rust {want:?}");
        let rel = |v: Vec<R>| v.iter().map(|r| (r.0 - at.0, r.1 - at.1, r.2, r.3)).collect::<Vec<_>>();
        let lk = look(c);
        let slots = rel(parts(e, "FolderCard::slot"));
        assert_eq!(slots, cover_slots(lk).iter().map(|r| (r.x, r.y, r.w, r.h)).collect::<Vec<_>>(), "card {i}: its covers");
        let drawn_blocks = rel(parts(e, "FolderCard::block"));
        assert_eq!(drawn_blocks, block_slots(lk, c.blocks.len()).iter().map(|(r, _)| (r.x, r.y, r.w, r.h)).collect::<Vec<_>>(), "card {i}: its blocks");
        let (bar_y, button_y) = bar_and_button(lk);
        let bar = rel(parts(e, "FolderCard::bar"));
        assert_eq!(bar.len(), usize::from(bar_y >= 0.0), "card {i}: a bar where it has photos");
        if let Some(b) = bar.first() {
            assert_eq!(*b, (0.0, 246.0, 480.0, 6.0), "card {i}: the marks bar");
        }
        // The pair of buttons: the photo view's from the card's left edge, the Library's 8 px after it.
        let (photo, button) = (rel(parts(e, "FolderCard::photobtn")), rel(parts(e, "FolderCard::button")));
        assert_eq!((photo.len(), button.len()), (usize::from(button_y >= 0.0), usize::from(button_y >= 0.0)), "card {i}: the buttons where it has folders");
        if let (Some(p), Some(b)) = (photo.first(), button.first()) {
            assert!(near(p.0, 0.0) && near(p.1, button_y) && near(p.3, BUTTON_H), "card {i}: the photo view's button {p:?}");
            assert!(near(b.0, p.2 + 8.0) && near(b.1, button_y) && near(b.3, BUTTON_H), "card {i}: the Library's button {b:?}");
        }
        assert_eq!(parts(e, "FolderCard::nowords").len(), usize::from(lk == Look::Empty), "card {i}: \"No photos\" only on its card");
    }
    // 2c and the column's "+n": the block reads "+n folders".
    let plus: Vec<String> = E::find_by_element_id(&app, "FolderCard::block").filter_map(|b| b.accessible_label()).map(|s| s.to_string()).filter(|s| s.starts_with('+')).collect();
    assert_eq!(plus, ["+4 folders", "+3 folders"], "2c's sixth block, and the column's third");
    // The heading and the page button stand on the grid's left and right edges.
    let heading = rect(&find(&app, "FrontPage::heading")[0]);
    let button = rect(&find(&app, "FrontPage::showall")[0]);
    assert!(near(heading.0 - top.0, l.grid_x) && near(button.0 + button.2 - top.0, l.grid_x + l.grid_w), "heading {heading:?}, button {button:?}, grid {} + {}", l.grid_x, l.grid_w);
}

/// THE CLICKS: a card (outside its blocks and its button) enters its folder with the page's scroll place; a block
/// enters its own folder; a "+n folders" block enters the card's folder; the card's "Show all in library" asks for
/// the Library on that card's folder (`front-library`); the page's button of that name is `front-show-all`.
///
/// FALSIFIER (seen red): front_page.slint `root.enter(b.plus > 0 ? root.card.line.path : b.path)` →
/// `root.enter(root.card.line.path)`.
#[test]
fn the_clicks_call_the_right_callback_with_the_right_folder() {
    let cards = vec![card("folders", 0, blocks(9)), card("photos", 4, Vec::new())];
    let (app, _) = page(1600.0, &cards);
    let entered = Rc::new(RefCell::new(Vec::<(String, f32)>::new()));
    let libraries = Rc::new(RefCell::new(Vec::<String>::new()));
    let all = Rc::new(RefCell::new(0));
    app.on_front_enter({ let e = entered.clone(); move |p, s| e.borrow_mut().push((p.to_string(), s)) });
    app.on_front_library({ let l = libraries.clone(); move |p| l.borrow_mut().push(p.to_string()) });
    app.on_front_show_all({ let a = all.clone(); move || *a.borrow_mut() += 1 });
    let path = |p: PathBuf| p.display().to_string();
    let shown = find(&app, "FrontPage::card");
    let (c0, c1) = (rect(&shown[0]), rect(&shown[1]));
    // The name line of the second card: the card's own click.
    click(&app, c1.0 + 100.0, c1.1 + 230.0);
    // The first block of the first card, then its "+4 folders" block.
    click(&app, c0.0 + 50.0, c0.1 + 50.0);
    click(&app, c0.0 + 400.0, c0.1 + 160.0);
    assert_eq!(*entered.borrow(), [(path(cards[1].path.clone()), 0.0), (path(cards[0].blocks[0].path.clone()), 0.0), (path(cards[0].path.clone()), 0.0)]);
    // The page's "Show all in library".
    let all_btn = rect(&find(&app, "FrontPage::showall")[0]);
    click(&app, all_btn.0 + all_btn.2 / 2.0, all_btn.1 + all_btn.3 / 2.0);
    assert_eq!(*all.borrow(), 1, "the page's button is front-show-all");
    // The card's "Show all in library": the Library on that card's folder.
    let card_btn = parts(&shown[0], "FolderCard::button")[0];
    click(&app, card_btn.0 + card_btn.2 / 2.0, card_btn.1 + card_btn.3 / 2.0);
    assert_eq!(*libraries.borrow(), [path(cards[0].path.clone())], "on that card's folder");
    assert_eq!(entered.borrow().len(), 3, "and nothing is entered");
}

/// Falsifiers: wait for a cloud subfolder's count, or paint one cloud per photo slot.
#[test]
fn opening_a_front_page_shows_one_cloud_per_online_cover_and_marks_uncounted_cloud_blocks() {
    let mut online = block("Online", Kind::None, 0);
    online.counted = false;
    online.cloud = true;
    let folder = card("Folders", 0, vec![online]);
    let mut photos = card("Photos", 3, vec![]);
    photos.photos_all_online_only = true;
    photos.covers = std::array::from_fn(|_| Some(Slot::CloudOnly));
    let (app, _) = page(1600.0, &[photos, folder]);
    let cards = app.get_front_cards();
    let covers = cards.row_data(0).unwrap().covers;
    let marks: Vec<_> = covers.iter().filter(|c| c.state == 2).collect();
    assert_eq!(marks.len(), 1, "one cloud on the cover");
    let r = &marks[0].at;
    assert_eq!((r.x + r.w / 2., r.y + r.h / 2.), (CARD_W / 2., COVER_H / 2.));
    assert!(cards.row_data(1).unwrap().blocks.row_data(0).unwrap().cloud.w > 0., "folder flag before count");
    let mut mixed = card("Mixed", 3, blocks(1));
    mixed.covers = [None, None, None];
    let initial = sig(&mixed, Rect::default(), 100);
    mixed.photos_all_online_only = true;
    assert_ne!(initial, sig(&mixed, Rect::default(), 100));
    let row = front_card(&mixed, Rect::default(), 0, &mut HashMap::new(), 100);
    let cover = row.covers.row_data(0).unwrap();
    assert_eq!(row.covers.row_count(), 1);
    assert_eq!((cover.state, cover.at.x + cover.at.w / 2.), (2, CARD_W / 2.));
    assert_eq!(row.blocks.row_count(), 1, "the subfolder is still present while covers are pending");
}
