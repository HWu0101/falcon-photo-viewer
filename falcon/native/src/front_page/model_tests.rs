use super::*;

// The interface owns this only while a page is open. Type-check the real window seam
// without constructing a window, a feeder or any worker at startup.
const _: fn(&crate::window_state::Shared, PathBuf) -> Feeder =
    |window, folder| Feeder::open(&window.folder_facts, folder);

fn row(name: &str, own: Own) -> Folder {
    Folder { name: name.into(), path: PathBuf::from("page").join(name), own, readable: true, cloud: false }
}

fn counts(raw: usize, finished: usize, children: Vec<Folder>) -> Counts {
    let own_folders = children.iter().filter(|r| r.own != Own::Ordinary).count();
    Counts {
        photos: raw + finished,
        online_only: 0,
        with_raw: raw,
        finished_only: finished,
        folders: children.len() - own_folders,
        own_folders,
        children: children.into(),
    }
}

#[test]
fn kind_distinguishes_unknown_empty_and_the_four_known_contents() {
    let folder = row("day", Own::Ordinary);
    let mut card = Card::new(&folder);
    assert_eq!(card.kind, Kind::None);
    for (raw, finished, children, kind) in [
        (0, 0, vec![], Kind::NothingViewable),
        (0, 0, vec![row("Picks", Own::Picks)], Kind::OnlyFolders),
        (1, 0, vec![], Kind::Raw),
        (0, 2, vec![], Kind::Finished),
        (1, 2, vec![folder.clone()], Kind::Both),
    ] {
        card.counts(&counts(raw, finished, children));
        assert_eq!(card.kind, kind);
    }
}

#[test]
fn only_folders_blocks_draw_four_or_three_and_the_remainder() {
    for (n, shown, more) in [(1, 1, 0), (2, 2, 0), (3, 3, 0), (4, 4, 0), (6, 3, 3)] {
        let children: Vec<_> = (0..n).map(|i| row(&format!("day{i}"), Own::Ordinary)).collect();
        let mut block = Block::new(&row("event", Own::Ordinary));
        block.counts(&counts(0, 0, children.clone()));
        assert_eq!((block.cells.as_slice(), block.more), (vec![Kind::None; shown].as_slice(), more));
        block.counts(&counts(1, 0, children.clone()));
        assert!(block.cells.is_empty());
        assert_eq!(block.more, 0);
        // Only "all its photos are only in the cloud" changes: a change (the block's cloud is drawn from it), once.
        let cloud = Counts { online_only: 1, ..counts(1, 0, children) };
        assert!(block.counts(&cloud) && block.photos_all_online_only, "{n}: the cloud flag alone is a change");
        assert!(!block.counts(&cloud), "{n}: and not again");
    }
    let mut card = Card::new(&row("trip", Own::Ordinary));
    card.counts(&counts(2, 0, vec![]));
    assert!(card.counts(&Counts { online_only: 2, ..counts(2, 0, vec![]) }), "the card's cloud flag alone is a change");
}

#[test]
fn card_count_line_uses_just_its_photos_and_direct_subfolders() {
    let children = vec![row("day2", Own::Ordinary), row("Picks", Own::Picks)];
    for (photos, subfolders, expected) in [
        (286, vec![], (286, 0)),
        (0, children.clone(), (0, 2)),
        (412, children, (412, 2)),
        (0, vec![], (0, 0)),
    ] {
        let mut card = Card::new(&row("event", Own::Ordinary));
        card.counts(&counts(0, photos, subfolders));
        assert!(card.counted);
        assert_eq!((card.photos, card.folders), expected);
        assert_eq!(card.blocks.len(), expected.1);
        if expected.1 != 0 {
            assert_eq!(card.blocks[1].own, Own::Picks);
        }
    }
}

#[test]
fn heading_splits_own_folders_and_the_cards_keep_the_service_order() {
    let mut page = Page::new(PathBuf::from("year"));
    page.names(&[
        row("day2", Own::Ordinary),
        row("day10", Own::Ordinary),
        row("Picks", Own::Picks),
        row("Rejected", Own::Rejected),
        row("sent", Own::Export),
    ]);
    assert_eq!((&page.name, page.folders, page.own_folders), (&String::from("year"), 2, 3));
    let cards: Vec<_> = page.cards.iter().map(|c| (c.name.as_str(), c.own)).collect();
    assert_eq!(
        cards,
        [
            ("day2", Own::Ordinary),
            ("day10", Own::Ordinary),
            ("Picks", Own::Picks),
            ("Rejected", Own::Rejected),
            ("sent", Own::Export)
        ]
    );
}
