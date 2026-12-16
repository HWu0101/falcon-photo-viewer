use super::*;
use std::time::{Duration, Instant};

fn item(path: &str) -> Item {
    Item::named(PathBuf::from(path))
}

fn settled(index: &mut Index) -> Arc<Snapshot> {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(snapshot) = index.poll() {
            if !index.pending() {
                return snapshot;
            }
        }
        assert!(Instant::now() < until, "search did not settle");
        std::thread::yield_now();
    }
}

#[test]
fn words_keep_spaces_and_the_original_character_range() {
    assert_eq!(name_match("Green Lake", &comparable("en La")), Some((Group::Inside, 3..8)));
    assert_eq!(name_match("Caf\u{E9}", &comparable("cafe")), Some((Group::Start, 0..4)));
    assert_eq!(name_match("ScAn CAN", &comparable("can")), Some((Group::Word, 1..4)));
    assert_eq!(name_match("İß Café", &comparable("ss")), Some((Group::Inside, 1..2)));
    assert_eq!(name_match("İß Café", &comparable("CAFÉ")), Some((Group::Word, 3..7)));
    assert_eq!(name_match("Straße", &comparable("STRASSE")), Some((Group::Start, 0..6)));
    assert_eq!(name_match("\u{F8}", &comparable("o")), None);
    assert_eq!(name_match("\u{142}", &comparable("l")), None);
    assert_eq!(name_match("\u{131}", &comparable("i")), None);
}

#[test]
fn rank_by_start_word_inside_then_distance_and_natural_full_path() {
    let mut index = Index::new();
    index.configure("  cAN  ", Some(Path::new("root/open")), vec![Root::subtree("root")]);
    index.add(
        [
            "root/can10",
            "root/CAN2",
            "root/open/can99",
            "root/open/xcan",
            "root/open/xcan CAN",
            "other/can",
            "root/irrelevant",
        ]
        .map(item)
        .into(),
    );
    let snapshot = settled(&mut index);
    let names: Vec<_> = snapshot.iter().map(|hit| hit.item.folder.name.as_str()).collect();
    assert_eq!(names, ["can99", "CAN2", "can10", "xcan CAN", "xcan"]);
    assert_eq!(snapshot[3].emphasis, 1..4);
}

#[test]
fn relative_path_pieces_match_adjacent_components_at_the_end() {
    let mut index = Index::new();
    index.configure(r"lake\can", None, vec![Root::subtree("root")]);
    index.add(
        [
            "root/LAKE/101CANON",
            "root/Blue Lake/Canon",
            "root/Lake/extra/Canon",
            "root/Canon/Lake",
            "root/Lake/101CANON/extra",
        ]
        .map(item)
        .into(),
    );
    let snapshot = settled(&mut index);
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].emphasis, 3..6);
}

#[test]
fn recognises_whole_quoted_drive_unc_and_native_paths_lexically() {
    assert_eq!(whole_path(" \"D:/two words\"  "), Some("D:/two words".into()));
    assert_eq!(whole_path(r"\\server\share"), Some(r"\\server\share".into()));
    assert_eq!(whole_path("D:relative"), None);
    assert_eq!(whole_path("Lake/Canon"), None);
    #[cfg(unix)]
    assert_eq!(whole_path("'/Volumes/Test'"), Some("/Volumes/Test".into()));
}

#[test]
fn added_batches_move_a_previous_path_and_replace_its_entry_once() {
    let mut index = Index::new();
    index.configure("can", None, vec![Root::subtree("root")]);
    index.add(vec![item("root/101CANON")]);
    let first = settled(&mut index);
    let path = &first[0].item.folder.path;
    assert_eq!(first.position(path), Some(0));
    let mut updated = item("root/101CANON");
    updated.folder.cloud = true;
    index.add(vec![updated, item("root/Canon")]);
    let next = settled(&mut index);
    assert_eq!(next.len(), 2);
    assert_eq!(next.position(path), Some(1));
    assert!(next[1].item.folder.cloud);
}

#[test]
fn configuring_again_skips_old_replies_and_keeps_names_within_the_new_reach() {
    let mut index = Index::new();
    index.configure("old", None, vec![Root::subtree("root")]);
    index.add(vec![item("root/old"), item("root/b/new"), item("root/a/new")]);
    index.configure("", None, vec![]);
    index.configure("new", None, vec![Root::subtree("root/a")]);
    let snapshot = settled(&mut index);
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].item.folder.path, Path::new("root/a/new"));
}
