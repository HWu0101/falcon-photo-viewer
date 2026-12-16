use super::*;
use crate::roll_headings::{hint_words, name_words};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    time::UNIX_EPOCH,
};

struct GeneratedTree(PathBuf);

impl GeneratedTree {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nonce = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let ordinal = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "falcon-picks-{}-{nonce}-{ordinal}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn make(&self, folder: &str, photos: &[&str], manifest: bool) {
        let dir = self.0.join(folder);
        fs::create_dir_all(&dir).unwrap();
        let jpeg = falcon_decode::encode_jpeg_rgb(&[2, 4, 6], 1, 1, 90).unwrap();
        for photo in photos {
            fs::write(dir.join(photo), &jpeg).unwrap();
        }
        if manifest {
            fs::write(dir.join(crate::support::EXPORT_MANIFEST_FILE), b"{}").unwrap();
        }
    }

    fn core(&self, root: &str) -> Core {
        let mut core = Core::new(960.0, CellSize::MEDIUM);
        let end = walk::walk(
            Arc::new(walk::DiskLister),
            &self.0.join(root),
            &crate::roll_view::app_walk_config(),
            &WalkControl::new(),
            &mut |result| core.install(Prepared::from_walk(result, false).0.adopt()),
            &|_| {},
        );
        assert!(matches!(end, WalkEnd::Finished));
        core.apply(Command::Progress(Progress::Finished));
        core
    }
}

impl Drop for GeneratedTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn headings(snapshot: &RollSnapshot) -> Vec<(String, Vec<String>)> {
    snapshot
        .order
        .slices
        .iter()
        .map(|slice| {
            let photos = snapshot.order.photos[slice.ranks.clone()]
                .iter()
                .map(|key| {
                    snapshot.folders[&key.folder]
                        .record
                        .name(key.row as usize)
                        .to_owned()
                })
                .collect();
            (name_words(slice), photos)
        })
        .collect()
}

#[test]
fn picks_groups_keep_their_own_heading_and_exports_at_every_merge_layer() {
    let tree = GeneratedTree::new();
    tree.make("shoot", &["original.jpg"], false);
    tree.make("shoot/Picks", &["copy.jpg"], true);
    tree.make("shoot/Picks/export", &["small.jpg"], true);
    tree.make("shoot/Rejected", &["reject.jpg"], false);

    for (root, layer) in [
        ("", Some(2)),
        ("shoot", Some(2)),
        ("shoot", Some(1)),
        ("shoot", None),
    ] {
        let mut core = tree.core(root);
        core.apply(Command::MergeLayer(MergeLayer(
            layer.and_then(std::num::NonZeroU8::new),
        )));
        let snapshot = core.build();
        assert!(!snapshot.order.photos.iter().any(|key| {
            snapshot.folders[&key.folder]
                .path
                .ends_with(Path::new("Rejected"))
        }));
        let headings = headings(&snapshot);
        let populated: Vec<_> = headings
            .iter()
            .filter(|(_, names)| !names.is_empty())
            .collect();
        assert_eq!(
            populated
                .iter()
                .map(|(heading, names)| (heading.as_str(), names[0].as_str(), names.len()))
                .collect::<Vec<_>>(),
            [
                ("shoot", "original", 1),
                ("Picks", "copy", 1),
                ("Exports", "small", 1)
            ],
            "root {root:?}, merge layer {layer:?}",
        );
    }
    assert_eq!(
        headings(&tree.core("shoot/Picks").build()),
        [
            ("Picks".to_owned(), vec!["copy".to_owned()]),
            ("Exports".to_owned(), vec!["small".to_owned()]),
        ],
    );
}

#[test]
fn picks_without_a_manifest_still_get_their_own_folder_group() {
    let tree = GeneratedTree::new();
    tree.make("shoot", &["original.jpg"], false);
    tree.make("shoot/Picks", &["copy.jpg"], false);
    let mut core = tree.core("shoot");
    assert_eq!(
        headings(&core.build()),
        [
            ("shoot".to_owned(), vec!["original".to_owned()]),
            ("Picks".to_owned(), vec!["copy".to_owned()])
        ],
    );
}

#[test]
fn picks_and_shoot_exports_use_their_respective_groups_and_chips() {
    let tree = GeneratedTree::new();
    tree.make("shoot", &["original.jpg"], false);
    tree.make("shoot/camera", &["other.jpg"], false);
    tree.make("shoot/export", &["shoot-out.jpg"], true);
    tree.make("shoot/Picks", &["copy.jpg"], true);
    tree.make("shoot/Picks/export", &["picks-out.jpg"], true);
    tree.make("shoot/Picks/scratch", &["extra.jpg"], false);
    tree.make(
        "shoot/Picks/batches/delivery/night",
        &["night-out.jpg"],
        true,
    );

    let snapshot = tree.core("").build();
    let groups = headings(&snapshot);
    // ONE Exports group for the shoot: its own exports and those inside Picks (the owner, 27 November 2026).
    assert_eq!(
        groups,
        [
            ("shoot".to_owned(), vec!["original".to_owned(), "other".to_owned()]),
            ("Picks".to_owned(), vec!["copy".to_owned()]),
            ("Exports".to_owned(), vec!["night-out".to_owned(), "picks-out".to_owned(), "shoot-out".to_owned()]),
        ]
    );
    for (slice, (expected, hint)) in snapshot.order.slices.iter().zip([
        (&["/", "/ camera"][..], "2 folders"),
        (&["/ Picks"], ""),
        (&["/ export", "/ Picks / batches / delivery / night", "/ Picks / export"], "3 folders"),
    ]) {
        assert_eq!(slice.parts.iter().map(|p| p.path.as_ref()).collect::<Vec<_>>(), expected);
        assert_eq!(hint_words(slice), hint);
    }
    assert!(snapshot.order.slices[1..].iter().all(|s| s.holder.as_deref() == Some("shoot")));
}

#[test]
fn picks_copies_stay_out_of_timeline_and_nested_exports_stay_in() {
    let tree = GeneratedTree::new();
    tree.make("shoot", &["original.jpg"], false);
    tree.make("shoot/Picks", &["copy.jpg"], true);
    tree.make("shoot/Picks/export", &["small.jpg"], true);
    tree.make("shoot/Picks/export/unrecorded", &["extra.jpg"], false);
    tree.make("shoot/Rejected", &["reject.jpg"], false);
    let mut core = tree.core("shoot");
    core.apply(Command::Cut(Cut::Timeline(TimelineLevel::Days)));
    let snapshot = core.build();
    let mut names: Vec<_> = snapshot
        .order
        .photos
        .iter()
        .map(|key| snapshot.folders[&key.folder].record.name(key.row as usize))
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["original", "small"]);
    assert_eq!(snapshot.date_progress.unread, 2);
}

#[test]
fn picks_export_tag_and_helper_counts_match_displayed_photos() {
    let tree = GeneratedTree::new();
    tree.make("shoot/Picks", &["copy.jpg"], true);
    tree.make(
        "shoot/Picks/export",
        &["small.jpg", ".hidden-export.jpg"],
        true,
    );
    tree.make(
        "other/Picks",
        &["second-copy.jpg", ".hidden-copy.jpg"],
        false,
    );
    let mut core = tree.core("");
    let folder = core.build();
    let export_tags: Vec<_> = folder
        .folders
        .values()
        .filter(|node| node.record.tags.contains(Tags::EXPORT))
        .map(|node| node.path.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(export_tags, ["export"]);
    core.apply(Command::Filter(true));
    let filtered = core.build();
    assert_eq!(
        folder.helper_exclusions,
        HelperExclusions {
            folders: 0,
            photos: 2
        }
    );
    assert_eq!(filtered.helper_exclusions, folder.helper_exclusions);
    assert_eq!(folder.order.photos.len() - filtered.order.photos.len(), 2);

    core.apply(Command::Cut(Cut::Timeline(TimelineLevel::Days)));
    let filtered = core.build();
    core.apply(Command::Filter(false));
    let unfiltered = core.build();
    assert_eq!(
        filtered.helper_exclusions,
        HelperExclusions {
            folders: 0,
            photos: 1
        }
    );
    assert_eq!(unfiltered.helper_exclusions, filtered.helper_exclusions);
    assert_eq!(
        unfiltered.order.photos.len() - filtered.order.photos.len(),
        1
    );
}
