use super::*;
use crate::folder_facts::Folder as FolderFact;
use Kind::{Button, Folder, OwnFolder};
use Own::Ordinary;

fn root() -> PathBuf {
    #[cfg(windows)]
    let root = "C:\\";
    #[cfg(not(windows))]
    let root = "/";
    PathBuf::from(root)
}

fn labelled(parent: &Path, labels: &[(&str, Own)]) -> Arc<[FolderFact]> {
    labels
        .iter()
        .map(|&(name, own)| FolderFact {
            name: name.into(),
            path: parent.join(name),
            own,
            readable: true,
            cloud: false,
        })
        .collect()
}

fn lines(tree: &Tree) -> Vec<(usize, Kind, &str)> {
    tree.rows.iter().map(|r| (r.level, r.kind, r.name.as_str())).collect()
}

const HARBOUR_BRANCH: [(usize, Kind, &str); 7] = [
    (0, Folder, "2026-10-24 Harbour"),
    (1, Folder, "EOS R5 II"),
    (2, Folder, "100CANON"),
    (2, Folder, "101CANON"),
    (3, OwnFolder, "Picks"),
    (3, OwnFolder, "Rejected"),
    (3, OwnFolder, "Sent"),
];

fn harbour_tree() -> (Outline, Tree) {
    let photos = root().join("Photos");
    let year = photos.join("Year");
    let day = year.join("2026-10-24 Harbour");
    let camera = day.join("EOS R5 II");
    let open = camera.join("101CANON");
    let outline = Outline::new(day.clone(), open.clone());
    let mut tree = Tree::default();
    for (parent, children) in [
        (
            &open,
            labelled(&open, &[("Picks", Own::Picks), ("Rejected", Own::Rejected), ("Sent", Own::Export)]),
        ),
        (&camera, labelled(&camera, &[("100CANON", Ordinary), ("101CANON", Ordinary)])),
        (&day, labelled(&day, &[("EOS R5 II", Ordinary), ("iPhone", Ordinary)])),
        (
            &year,
            labelled(
                &year,
                &[
                    ("2026-10-12 Beach", Ordinary),
                    ("2026-10-24 Harbour", Ordinary),
                    ("Another day", Ordinary),
                ],
            ),
        ),
        (&photos, labelled(&photos, &[("Trips", Ordinary), ("Year", Ordinary)])),
    ] {
        tree.names(&outline, parent.clone(), children);
    }
    (outline, tree)
}

/// Drawing the holder as a folder makes the second reveal shift the existing rows.
#[test]
fn harbour_tree_and_button_in_the_first_three_states() {
    let (mut outline, mut tree) = harbour_tree();
    let year = root().join("Photos").join("Year");
    let day = year.join("2026-10-24 Harbour");
    let camera = day.join("EOS R5 II");
    let mut expected = HARBOUR_BRANCH.to_vec();
    expected.push((1, Button, "EOS R5 II"));
    assert_eq!(lines(&tree), expected);
    assert_eq!(tree.rows.last().unwrap().path, camera);
    assert!(tree.rows.iter().all(|r| !r.outside));
    assert!(tree.rows[0].on_path && tree.rows[1].expanded);
    assert!(tree.rows[3].open && tree.rows[3].expanded && !tree.rows[3].on_path);
    assert!(!tree.rows[2].open && !tree.rows[2].expanded);
    assert_eq!(tree.rows[6].own, Own::Export);

    assert!(outline.reveal());
    tree.rebuild(&outline);
    let mut expected = HARBOUR_BRANCH.to_vec();
    expected.extend([(1, Folder, "iPhone"), (0, Button, "2026-10-24 Harbour")]);
    assert_eq!(lines(&tree), expected);
    assert_eq!(tree.rows.last().unwrap().path, day);
    assert!(!tree.rows.last().unwrap().outside);
    assert!(outline.reveal());
    tree.rebuild(&outline);
    let mut expected = vec![(0, Folder, "2026-10-12 Beach")];
    expected.extend(HARBOUR_BRANCH);
    expected.extend([(1, Folder, "iPhone"), (0, Folder, "Another day"), (0, Button, "Year")]);
    assert_eq!(lines(&tree), expected);
    assert_eq!(tree.rows.last().unwrap().path, year);
    assert!(tree.rows.last().unwrap().outside);
    assert!(tree.rows.iter().filter(|r| r.kind != Button).all(|r| !r.outside));
}

/// Drawing Photos as a folder would put Year and Trips one step too far right.
#[test]
fn harbour_third_reveal_draws_year_beside_its_neighbours() {
    let (mut outline, mut tree) = harbour_tree();
    for _ in 0..3 {
        assert!(outline.reveal());
        tree.rebuild(&outline);
    }
    let mut expected = vec![(0, Folder, "Trips"), (0, Folder, "Year"), (1, Folder, "2026-10-12 Beach")];
    expected.extend(HARBOUR_BRANCH.map(|(level, kind, name)| (level + 1, kind, name)));
    expected.extend([(2, Folder, "iPhone"), (1, Folder, "Another day"), (0, Button, "Photos")]);
    assert_eq!(lines(&tree), expected);
    assert_eq!(tree.rows.last().unwrap().path, root().join("Photos"));
    assert!(tree.rows.last().unwrap().outside);
}

/// Drawing a holder with no neighbours adds a row on a press that should only move the button.
#[test]
fn only_children_above_the_top_move_just_the_button() {
    let photos = root().join("Photos");
    let year = photos.join("Year");
    let day = year.join("Day");
    let open = day.join("Camera");
    let mut outline = Outline::new(day.clone(), open);
    let mut tree = Tree::default();
    tree.names(&outline, year.clone(), labelled(&year, &[("Day", Ordinary)]));
    tree.names(&outline, photos.clone(), labelled(&photos, &[("Year", Ordinary)]));
    tree.names(&outline, root(), labelled(&root(), &[("Archive", Ordinary), ("Photos", Ordinary)]));
    for (name, holder) in [("Year", year), ("Photos", photos)] {
        assert!(outline.reveal());
        tree.rebuild(&outline);
        assert_eq!(lines(&tree), [(0, Folder, "Day"), (1, Folder, "Camera"), (0, Button, name)]);
        assert_eq!(tree.rows.last().unwrap().path, holder);
        assert!(tree.rows.last().unwrap().outside);
    }
    assert!(outline.reveal());
    tree.rebuild(&outline);
    assert_eq!(
        lines(&tree),
        [(0, Folder, "Archive"), (0, Folder, "Photos"), (1, Folder, "Day"), (2, Folder, "Camera")]
    );
    assert!(!outline.reveal());
}

/// Drawing the drive root after the reveal would shift Day from level zero to one.
#[test]
fn parent_as_top_reveals_beside_it_then_stops_at_the_drive() {
    let day = root().join("Day");
    let open = day.join("set10");
    let mut outline = Outline::new(day.clone(), open);
    let mut tree = Tree::default();
    tree.names(&outline, day.clone(), labelled(&day, &[("set2", Own::Ordinary), ("set10", Own::Ordinary)]));
    assert_eq!(
        lines(&tree),
        [
            (0, Kind::Folder, "Day"),
            (1, Kind::Folder, "set2"),
            (1, Kind::Folder, "set10"),
            (0, Kind::Button, "Day")
        ]
    );
    assert_eq!(tree.rows.last().unwrap().path, day);
    assert!(tree.rows.last().unwrap().outside);
    assert!(outline.reveal());
    tree.names(&outline, root(), labelled(&root(), &[("Day", Ordinary), ("Other day", Ordinary)]));
    assert_eq!(
        lines(&tree),
        [(0, Folder, "Day"), (1, Folder, "set2"), (1, Folder, "set10"), (0, Folder, "Other day")]
    );
    assert!(!outline.reveal());
}

#[test]
fn open_drive_root_has_children_and_no_button() {
    let root = root();
    let outline = Outline::new(root.clone(), root.clone());
    let mut tree = Tree::default();
    tree.names(&outline, root.clone(), labelled(&root, &[("Pictures", Own::Ordinary)]));
    assert_eq!(tree.rows.len(), 2);
    assert!(tree.rows[0].open && tree.rows[0].expanded);
    assert_eq!((tree.rows[1].level, tree.rows[1].name.as_str()), (1, "Pictures"));
    assert!(outline.button().is_none());
}

/// Drawing the volume root after the reveal would shift Day to level one.
#[test]
fn mounted_drive_stops_before_its_lexical_parent() {
    let volumes = root().join("Volumes");
    let drive = volumes.join("Camera");
    for open in [drive.clone(), drive.join("day")] {
        let mut outline = Outline::new(volumes.clone(), open);
        outline.limit_to_volume(&drive);
        let mut tree = Tree::default();
        tree.rebuild(&outline);
        assert_eq!(tree.rows[0].path, drive);
        assert!(tree.rows.iter().all(|r| r.kind != Kind::Button));
        assert!(!outline.reveal());
    }
    let day = drive.join("Day");
    let mut outline = Outline::new(day.clone(), day.join("set10"));
    outline.limit_to_volume(&drive);
    let mut tree = Tree::default();
    assert!(outline.reveal());
    tree.names(&outline, drive.clone(), labelled(&drive, &[("Day", Ordinary), ("Other day", Ordinary)]));
    assert_eq!(lines(&tree), [(0, Folder, "Day"), (1, Folder, "set10"), (0, Folder, "Other day")]);
    assert!(!outline.reveal());
}
