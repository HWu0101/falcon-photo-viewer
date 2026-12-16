//! THE PINNED LIST'S INSETS AND ITS HEADING (panel24, 1 December 2026; the owner: "the pinned list of folders' spacing
//! is not correct it has normal spacing on the right but almost none on the left; the "pinned" text is also weird ...
//! it should not use this unusual tiny font, just use normal text size"). In the window, on generated folders. A child
//! of `folders_panel_pin_tests.rs` (its stage).

use super::*;

/// A PINNED ROW STANDS AS A TOP-LEVEL TREE ROW DOES, AND THE HEADING IS NORMAL TEXT OVER THE ROWS' CONTENT. With the
/// pointer on the pinned row: its thumbnail's left edge is the tree's top row's (the panel's x 40) and its name the
/// tree's (x 100); the wash starts 10 px before the thumbnail and ends 10 px after the pin's ink (the 16 px pin
/// centred in its 28 px button), the same space at both ends. The heading "Pinned": its left edge on the thumbnails',
/// its words as tall as a tree row's name (the same text size), centred between the dividing line and the first
/// folder. The dividing line: 8 px inside the tree's block at both ends.
///
/// FALSIFIER (folders_panel.slint `FolderFindRow`, seen red: "the same text size (13 and 14)"): the heading's
/// `font-size: Theme.font-sm` (the state before).
#[test]
fn a_pinned_row_stands_as_a_tree_row_and_the_heading_is_normal_text() {
    let scratch = Scratch::new();
    let (shoot, kept) = (scratch.0.join("year").join("shoot"), scratch.0.join("elsewhere").join("kept"));
    for dir in [shoot.join("day1"), shoot.join("day2"), kept.clone()] {
        std::fs::create_dir_all(&dir).unwrap();
        png(&dir.join("photo.png"), [30, 60, 90]);
    }
    let open = shoot.join("day1");
    let s = Stage::new(&scratch, &[&kept], Some(&open));
    let app = &s.app;
    s.settle("the tree and the pinned list", &|| lines(app).iter().filter(|l| l.line.thumb_valid).count() == 2 && s.list().len() == 3);
    let one = |id: &str| {
        let found: Vec<_> = find(app, id).iter().map(rect).filter(|r| r.2 > 0.0 && r.3 > 0.0).collect();
        assert_eq!(found.len(), 1, "one {id}: {found:?}");
        found[0]
    };
    let level0 = place(0, false, Shape::Photos, Arrow::None, 0.0);
    assert!(near(level0.thumb_x, 40.0) && near(level0.name_x, 100.0), "the tree's top-level places");
    let thumb = one("FolderFindRow::thumb");
    let names = one("FolderFindRow::names");
    hover(app, names.0 + 10.0, names.1 + 8.0);
    s.step();
    let (wash, pin) = (one("FolderFindRow::wash"), one("FolderFindRow::pinbtn"));
    assert!(near(thumb.0, 3.0 + 40.0) && near(names.0, 3.0 + 100.0), "the thumbnail and the name at the tree's top-level places ({thumb:?}, {names:?})");
    let left = thumb.0 - wash.0;
    let right = (wash.0 + wash.2) - (pin.0 + pin.2 / 2.0 + 8.0);
    assert!(near(left, 10.0) && near(right, 10.0), "the wash's space before the thumbnail ({left}) is its space after the pin ({right})");
    let heading = one("FolderFindRow::heading");
    let tree_name = find(app, "FolderTreeRow::name").iter().map(rect).find(|r| r.3 > 0.0).expect("a tree row's name");
    assert!(near(heading.0, thumb.0), "the heading's left edge on the thumbnails' ({heading:?})");
    assert!(near(heading.3, tree_name.3), "the heading's words as tall as a row's name: the same text size ({} and {})", heading.3, tree_name.3);
    let line = one("FolderFindRow::divider");
    let (above, below) = (heading.1 - (line.1 + line.3), thumb.1 - 14.0 - (heading.1 + heading.3));
    assert!(near(above, below), "the heading stands evenly between the line ({above}) and the first folder ({below})");
    assert!(near(line.0, 3.0 + 20.0) && near(line.0 + line.2, 3.0 + 480.0), "the dividing line 8 px inside the block at both ends ({line:?})");
    s.close();
}
