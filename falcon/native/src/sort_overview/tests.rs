use super::*;
use crate::{
    identity::ShotIndex,
    review_store::ReviewStore,
    roll_model::{Cut, MergeLayer},
    support,
};
use std::sync::Arc;

#[test]
fn overview_folder_merged_and_timeline_use_the_photo_order() {
    use crate::roll_model::TimelineLevel;
    let s = library_open::tests::snapshot(vec![2, 3]);
    let photos = &s.order.photos;
    let mut mixed = photos.as_ref().clone();
    mixed.swap(1, 3);
    let mark = photos[1];
    s.folders[&mark.folder]
        .record
        .set_marks(mark.row as usize, 8);
    for (cut, layer, order, counts, expected) in [
        (
            Cut::Folder,
            MergeLayer(None),
            photos.as_slice(),
            vec![2, 3],
            (0, 1),
        ),
        (Cut::Folder, MergeLayer::default(), &mixed, vec![5], (0, 3)),
        (
            Cut::Timeline(TimelineLevel::Days),
            MergeLayer(None),
            &mixed,
            vec![5],
            (0, 3),
        ),
    ] {
        let feed = OverviewFeed::library(Path::new("R"), cut, layer, order, &s.folders, |_| None);
        assert_eq!(
            feed.bars.iter().map(|b| b.photos).collect::<Vec<_>>(),
            counts
        );
        assert_eq!(feed.bars[expected.0].marks, [(expected.1, false)]);
        assert_eq!((feed.heading.as_str(), feed.total), ("R", 5));
    }
}

#[test]
fn overview_plain_folder_maps_both_edges_and_each_cell() {
    let feed = OverviewFeed::plain(Path::new("shoot"), &[0, 1, 0, 2]);
    assert_eq!(feed.bars[0].marks, [(1, false), (3, true)]);
    for i in 0..4 {
        assert_eq!(feed.place(i), Some((0, i)));
        assert_eq!(feed.rank_at(0, i), Some(i));
        assert_eq!(feed.rank(0, i as f32 / 4.), Some(i));
    }
    assert_eq!(feed.rank(0, 1.), Some(3));
    assert_eq!(feed.rank(1, 0.), None);
    assert_eq!(feed.place(4), None);
    assert_eq!(
        OverviewFeed::plain(Path::new("empty"), &[]).rank(0, 0.),
        None
    );
}

#[test]
fn overview_closed_does_no_work_and_discards_drag() {
    let mut state = State::default();
    state.while_open(true, |s| s.cache = Some(Cache::default()));
    state.bank(0, 0., Phase::Press, None);
    assert!(state.dragging());
    assert_eq!(
        state.while_open(false, |_| panic!("closed menu read a list")),
        (true, None)
    );
    assert!(!state.dragging());
    assert!(state.cache.is_none() && state.target.is_none());
    assert_eq!(
        state.while_open(false, |_| panic!("idle menu read a list")),
        (false, None)
    );
}

#[test]
fn overview_drag_banks_only_the_last_place_for_the_tick() {
    let mut cache = Cache::default();
    cache.feed = Rc::new(OverviewFeed::plain(Path::new("R"), &[0; 8]));
    let mut state = State {
        cache: Some(cache),
        ..Default::default()
    };
    state.bank(0, 0., Phase::Press, None);
    state.bank(0, 0.875, Phase::Drag, None);
    state.bank(0, 0.5, Phase::Release, None);
    assert_eq!(state.target.take(), Some(4));
    assert_eq!(state.target.take(), None);
    assert!(!state.dragging());
}

#[test]
fn overview_cache_uses_live_marks_and_receives_outside_pages() {
    let snapshot = library_open::tests::snapshot(vec![500; 12]);
    let mut open = library_open::OpenSession::for_counter_test();
    open.open_at_rank(snapshot.clone(), 0).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let ready = loop {
        if let Some(r) = open.poll(None) {
            break r;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    };
    let n = ready.prepared.keys.len();
    let index = Arc::new(ShotIndex::first(n).owned_each(ready.prepared.owners.clone()));
    open.accepted(&ready, &index);
    let review = ReviewStore::new(Rc::new(crate::folder_table::FolderTable::new()));
    let mut marks = vec![0; n];
    marks[1] = support::MARK_REJECT;
    review.install(index.clone(), vec![0; n], marks);
    let mut cache = Cache::default();
    cache.opened(&open, &review);
    assert_eq!(cache.feed.bars[0].marks, [(1, true)]);
    let before = cache.feed.clone();
    open.navigate(snapshot.order.photos[10]);
    cache.opened(&open, &review);
    assert!(Rc::ptr_eq(&before, &cache.feed));
    let last = *snapshot.order.photos.last().unwrap();
    snapshot.folders[&last.folder]
        .record
        .set_marks(last.row as usize, 8);
    cache.opened(&open, &review);
    assert_eq!(cache.feed.bars[0].marks, [(1, true), (5999, false)]);
    review.reflect(
        index.id_at(1).unwrap(),
        crate::review_store::Review { rating: 0, mark: 0 },
    );
    cache.opened(&open, &review);
    assert_eq!(cache.feed.bars[0].marks, [(5999, false)]);
}

fn long_bar() -> State {
    let mut cache = Cache::default();
    cache.feed = Rc::new(OverviewFeed::plain(Path::new("generated"), &[0; 45_204]));
    State {
        cache: Some(cache),
        ..Default::default()
    }
}

#[test]
fn overview_review_line_follows_the_far_request_through_release_and_landing() {
    let mut state = long_bar();
    state.bank(0, 0.75, Phase::Press, Some(7));
    let far = state.target.take().unwrap();
    assert_eq!(state.line_rank(Some(7), Some(far)), Some(far));
    state.bank(0, 1., Phase::Drag, None);
    assert_eq!(state.line_rank(Some(7), Some(45_203)), Some(45_203));
    state.bank(0, 1., Phase::Release, None);
    assert_eq!(state.line_rank(Some(7), None), Some(45_203));
    state.target.take();
    assert_eq!(state.line_rank(Some(7), Some(45_203)), Some(45_203));
    assert_eq!(state.line_rank(Some(45_203), None), Some(45_203));
    assert_eq!(state.line_rank(Some(45_202), None), Some(45_202));
}

#[test]
fn overview_review_grab_keeps_offset_but_bar_press_jumps() {
    let mut state = long_bar();
    let shown = Some(22_000);
    state.bank(0, 0.49, Phase::Grab, shown);
    assert_eq!(state.line_rank(shown, None), shown);
    assert!(state.target.is_none());
    state.bank(0, 0.49, Phase::Release, shown);
    assert!(state.target.is_none());
    state.bank(0, 0.49, Phase::Grab, shown);
    state.bank(0, 0.50, Phase::Drag, shown);
    assert_eq!(state.target, Some(22_452));
    state.bank(0, 0.50, Phase::Release, shown);
    state.bank(0, 0.50, Phase::Press, shown);
    assert_eq!(state.target, Some(22_602));
}

#[test]
fn overview_review_cloud_gate_reads_no_file_on_drag_ticks() {
    let snapshot = library_open::tests::snapshot(vec![24]);
    let node = &snapshot.folders[&snapshot.order.photos[0].folder];
    let mut shots = node.record.shots(&node.path);
    let count = shots.len();
    let mut cache = Cache::default();
    cache.feed = Rc::new(OverviewFeed::plain(Path::new("generated"), &vec![0; count]));
    let mut state = State {
        cache: Some(cache),
        ..Default::default()
    };
    state.bank(0, 0., Phase::Press, None);
    let before = falcon_decode::cloud_probe_count();
    for (i, shot) in shots.iter_mut().enumerate() {
        state.bank(0, (i as f32 + 0.5) / count as f32, Phase::Drag, None);
        assert_eq!(state.target.take(), Some(i));
        shot.cloud_placeholder = i % 2 == 1;
        assert_eq!(local_photo(shot), i % 2 == 0);
    }
    assert_eq!(falcon_decode::cloud_probe_count() - before, 0);
}

#[test]
fn overview_review_dismissal_cancels_only_a_held_pointer() {
    let mut state = long_bar();
    state.bank(0, 0.75, Phase::Press, None);
    state.bank(0, 1., Phase::Release, None);
    assert_eq!(
        state.while_open(false, |_| panic!("closed menu refreshed")),
        (false, Some(45_203))
    );
    let mut state = long_bar();
    state.bank(0, 0.75, Phase::Press, None);
    assert_eq!(
        state.while_open(false, |_| panic!("closed menu refreshed")),
        (true, None)
    );
}
