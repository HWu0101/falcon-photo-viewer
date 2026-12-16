use super::*;

enum ShellSuccess {
    NoItem,
    ItemWithSourceStillPresent,
}

struct ReceiptBin {
    fixture: Arc<TestBin>,
    original: PathBuf,
    success: ShellSuccess,
}

impl DeleteIo for ReceiptBin {
    fn drive_asks(&self, _: &Path) -> bool {
        false
    }

    fn recycle_each(
        &self,
        paths: &[PathBuf],
        verify: &(dyn Fn(&Path) -> bool + Sync),
        record: &mut dyn FnMut(PathBuf, Option<PathBuf>),
    ) {
        for path in paths {
            let one = std::slice::from_ref(path);
            if path != &self.original {
                self.fixture.recycle_each(one, verify, record);
                continue;
            }
            match self.success {
                ShellSuccess::NoItem => self
                    .fixture
                    .recycle_each(one, verify, &mut |original, _| record(original, None)),
                ShellSuccess::ItemWithSourceStillPresent => {
                    if verify(path) {
                        record(path.clone(), Some(self.fixture.bin.join("0")));
                    }
                }
            }
        }
    }

    fn restore(&self, original: &Path, locator: &Path) -> RestoreStatus {
        self.fixture.restore(original, locator)
    }
}

#[test]
fn success_without_item_counts_the_departure_and_requires_manual_restore() {
    let (tree, mut actions, bin) = fixture(&[0, 1], false);
    let original = photo(&tree, 1);
    actions.delete_io = Arc::new(ReceiptBin {
        fixture: bin.clone(),
        original: original.clone(),
        success: ShellSuccess::NoItem,
    });
    let deleted = delete_all(&actions, &tree);
    assert!(!original.exists());
    assert_eq!(fs::read_dir(&bin.bin).unwrap().count(), 1);
    let folder = &deleted.folders[tree.folder(1)];
    assert_eq!((folder.bin.photos, folder.bin.files), (1, 1));
    assert_eq!((folder.bin_without_receipt, folder.missing), (1, 0));
    assert_eq!(deleted.left_keys_for(&tree.snapshot), tree.keys);
    assert!(deleted.stamp.is_none());
    assert!(actions.recover_offer(&tree.snapshot).is_none());
}

#[test]
fn success_with_item_but_source_still_present_keeps_tile_and_recover_excludes_it() {
    let (tree, mut actions, bin) = fixture(&[0, 1, 1], false);
    let original = photo(&tree, 1);
    actions.delete_io = Arc::new(ReceiptBin {
        fixture: bin,
        original: original.clone(),
        success: ShellSuccess::ItemWithSourceStillPresent,
    });
    let deleted = delete_all(&actions, &tree);
    assert!(original.is_file());
    let folder = &deleted.folders[tree.folder(1)];
    assert_eq!((folder.bin.photos, folder.bin.files), (0, 0));
    assert_eq!((folder.bin_without_receipt, folder.refused), (0, 1));
    assert_eq!(deleted.left_keys_for(&tree.snapshot), [tree.keys[1]]);
    let back = recover(&actions, &tree, deleted.stamp.unwrap());
    assert_eq!(back.folders.len(), 1);
    assert_eq!(back.folders[tree.folder(2)].returned, 1);
    assert!(photo(&tree, 2).is_file());
    assert!(actions.recover_offer(&tree.snapshot).is_none());
}
