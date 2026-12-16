//! A FOLDER THAT HOLDS ONLY FOLDERS SHOWS THE FOLDERS ICON IN ITS ROW'S WELL (fix21, 30 November 2026; the owner: "if it
//! is a folder with only folders in it it should show a multiple folders icon instead of black (similar to when opening
//! a folder with a lot of folders in it)"). The Folders panel's tree on temporary folders of generated files and the
//! real folder facts service. A child of `folders_panel_tests.rs` (its scratch folders and helpers).

use super::*;

/// Shoot › Open (two pictures, the open folder), Shoot › Rolls (no pictures of its own; the folders A and B inside, a
/// picture each), Shoot › Spare (nothing at all). Returns Open.
fn shoot(root: &Path) -> PathBuf {
    let make = |dir: &Path, shots: usize| {
        std::fs::create_dir_all(dir).unwrap();
        for i in 0..shots {
            png(&dir.join(format!("shot{i}.png")), [40 * (i as u8 + 1), 90, 160]);
        }
    };
    let shoot = root.join("Shoot");
    make(&shoot.join("Open"), 2);
    make(&shoot.join("Rolls").join("A"), 1);
    make(&shoot.join("Rolls").join("B"), 1);
    make(&shoot.join("Spare"), 0);
    shoot.join("Open")
}

/// THE ROWS BESIDE THE OPEN FOLDER, ONCE COUNTED: Rolls (only folders) shows the folders icon in its well, exactly where
/// its thumbnail stands, as the front page draws a block of four folders scaled to the well (the block's own maths,
/// `front_page_view::folders_area` and `cell_in`: four small folders two over two); Spare (nothing at all) keeps
/// today's empty dark well; Open (photos) has no folders icon.
///
/// FALSIFIER (folders_panel.rs, seen red: 0 folders icons): `only_folders: false && sig.only_folders,` in `tree_line`
/// (the tree's line never carries the fact). At BASE (no `FoldersWell`) the row is red too.
#[test]
fn a_folder_of_folders_shows_the_folders_icon_in_its_well() {
    let scratch = Scratch::new();
    let open = shoot(&scratch.0);
    let (app, facts) = (shown(), FolderFacts::for_test());
    let rows = until(&app, &facts, &open, "Rolls counted", |r| r.iter().any(|l| l.line.name == "Rolls" && l.line.counted && l.line.folders > 0));
    frame(&app);
    flush();
    let wells = find(&app, "FolderTreeRow::folders");
    assert_eq!(wells.len(), 1, "one folders icon: Rolls's");
    let w = rect(&wells[0]);
    let rolls = named(&rows, "Rolls").clone();
    let (_, mid_y) = at(&app, &rolls, rolls.thumb_x);
    assert!(near(w.0, 3.0 + rolls.thumb_x) && near(w.1 + w.3 / 2.0, mid_y) && near(w.2, 48.0) && near(w.3, 32.0), "Rolls's well: {w:?}");
    // The four small folders, as the front page's block places them in its area.
    let a = crate::front_page_view::folders_area(48.0, 32.0);
    let s = a / 76.0;
    let (x0, y0) = (w.0 + (48.0 - a) / 2.0, w.1 + (32.0 - a) / 2.0);
    let mut cells: Vec<_> = all(&app, "FolderCellGlyph").into_iter().filter(|c| c.0 >= w.0 && c.0 < w.0 + w.2 && c.1 >= w.1 && c.1 < w.1 + w.3).collect();
    cells.sort_by(|p, q| (p.1, p.0).partial_cmp(&(q.1, q.0)).unwrap());
    let want: Vec<_> = [(0.0, 4.0), (41.0, 4.0), (0.0, 45.0), (41.0, 45.0)]
        .iter()
        .map(|&(x, y)| crate::front_page_view::cell_in(x0, y0, s, x, y))
        .collect();
    assert_eq!(cells.len(), 4, "four small folders");
    for (c, r) in cells.iter().zip(&want) {
        assert!(near(c.0, r.x) && near(c.1, r.y) && near(c.2, r.w) && near(c.3, r.h), "{c:?} against the block's {r:?}");
    }
    // Spare: today's empty well, no icon; Open: its photos' well, no icon.
    for name in ["Spare", "Open"] {
        let r = named(&rows, name).clone();
        let (_, y) = at(&app, &r, r.thumb_x);
        assert!(!(y >= w.1 && y <= w.1 + w.3), "{name}: no folders icon");
        assert_eq!(r.shape, Shape::Photos as i32, "{name}: the thumbnail's shape, its well");
    }
    app.set_folders_panel_open(false);
    tick(&app, &facts, Some(&open));
}
