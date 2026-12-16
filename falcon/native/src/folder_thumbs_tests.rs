//! The Folders panel's kept thumbnails (`folder_thumbs.rs`): when the store is emptied, what stays, and its budget.
use super::*;
use std::path::PathBuf;

fn picture(side: u32) -> Pixels {
    Pixels::new(side, side)
}

fn store_with(budget: usize, folders: &[&str]) -> Store {
    let mut store = Store::new(budget);
    for f in folders {
        store.put(Path::new(f), picture(2));
    }
    store
}

/// "KEEP THEM UNTIL ONE ... OPENS A COMPLETELY DIFFERENT FOLDER LIST": a top inside the tree, and a top above it (a
/// reveal), keep everything; a top that is neither empties the store but for the pinned folders; so does the start
/// screen.
///
/// FALSIFIER (`Store::enter`, seen red): a top above the old tree empties the store (the `root.starts_with(top)` arm
/// removed).
#[test]
fn only_a_completely_different_tree_or_the_start_screen_empties_the_store() {
    let pins = [PathBuf::from("p/pinned")];
    let mut store = store_with(1 << 20, &["a/b/c", "a/b/d", "p/pinned"]);
    store.enter(Path::new("a/b"), &pins);
    store.enter(Path::new("a/b/c"), &pins);
    assert_eq!(store.by_folder.len(), 3, "a top inside the tree");
    store.enter(Path::new("a"), &pins);
    assert_eq!(store.by_folder.len(), 3, "a top above the tree");
    store.enter(Path::new("a/x"), &pins);
    assert_eq!(store.by_folder.len(), 3, "inside the wider tree the reveal made");
    store.enter(Path::new("z/y"), &pins);
    assert_eq!(store.by_folder.keys().collect::<Vec<_>>(), [Path::new("p/pinned")], "another tree: only the pinned folder's");
    store.put(Path::new("z/y/k"), picture(2));
    store.leave(&pins);
    assert_eq!(store.by_folder.keys().collect::<Vec<_>>(), [Path::new("p/pinned")], "the start screen");
    assert_eq!(store.bytes, 16);
}

/// NO KEPT PICTURE IS LARGER THAN THE THUMBNAIL: the 480 x 320 picture the front page sharpened a card to is made
/// 256 x 170 (174 080 bytes, not 614 400), with its colours, by [`fitted`], which the folder facts service's cover
/// worker calls for the panel's requests (`folder_facts/schedule_tests.rs` has that row); a 256 px one stays as it
/// is (the same buffer). The store keeps what it is given and resamples nothing: it runs on the interface thread. A
/// larger picture given to it is its caller's fault (a request that did not ask for the fit), and a debug build stops.
///
/// FALSIFIERS (seen red): `fitted` answers the picture as given; `Store::put` fits it (`let pixels = fitted(pixels)`);
/// the debug check in `Store::put` out.
#[test]
fn a_larger_picture_is_made_the_thumbnails_size_before_the_store_is_given_it() {
    let mut store = Store::new(1 << 30);
    let mut card = Pixels::new(480, 320);
    for px in card.make_mut_slice() {
        *px = slint::Rgba8Pixel { r: 40, g: 90, b: 160, a: 255 };
    }
    let small = fitted(card);
    assert_eq!(RESAMPLED.replace(0), 1);
    let link = store.put(Path::new("a"), small);
    let kept = link.upgrade().expect("held by the store");
    assert_eq!((kept.width(), kept.height(), store.bytes), (256, 170, 174_080));
    assert_eq!(kept.as_slice()[256 * 85 + 128], slint::Rgba8Pixel { r: 40, g: 90, b: 160, a: 255 });
    let thumb = fitted(Pixels::new(256, 170));
    let address = thumb.as_bytes().as_ptr();
    let link = store.put(Path::new("b"), thumb);
    assert_eq!(link.upgrade().unwrap().as_bytes().as_ptr(), address, "a thumbnail is kept as it is");
    let larger = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| store.put(Path::new("c"), Pixels::new(480, 320))));
    assert!(larger.is_err(), "the store kept a picture larger than the thumbnail");
    assert_eq!(RESAMPLED.get(), 0, "the store, on the interface thread, made a picture smaller");
}

/// ONE LIMIT COUNTS EVERY PICTURE THE PANEL HOLDS: a row holds only a weak link, so a thumbnail the budget takes, or
/// one the store releases for another tree, is gone for its row too.
///
/// FALSIFIER (`Store::put`, seen red): the link is to a second `Arc` the store does not hold alone
/// (`std::mem::forget(pixels.clone())` before the insert).
#[test]
fn a_row_holds_only_a_weak_link_so_the_stores_limit_is_the_only_one() {
    let mut store = Store::new(32);
    let (one, two) = (store.put(Path::new("x/one"), picture(2)), store.put(Path::new("x/two"), picture(2)));
    assert!(one.upgrade().is_some() && two.upgrade().is_some());
    let three = store.put(Path::new("x/three"), picture(2));
    assert!(one.upgrade().is_none(), "past the budget the oldest is gone for its row too");
    assert!(two.upgrade().is_some() && three.upgrade().is_some());
    store.enter(Path::new("x"), &[]);
    store.enter(Path::new("y"), &[]);
    assert!(two.upgrade().is_none() && three.upgrade().is_none(), "another tree releases them all");
    assert_eq!(store.bytes, 0);
}

/// PAST THE BUDGET the thumbnail used longest ago goes first, and one just read stays.
///
/// FALSIFIER (`Store::get`, seen red): a read does not count as a use (`kept.used = self.clock` removed).
#[test]
fn past_the_budget_the_thumbnail_used_longest_ago_goes_first() {
    let mut store = store_with(48, &["one", "two", "three"]);
    assert_eq!(store.bytes, 48);
    assert!(store.get(Path::new("one")).is_some());
    store.put(Path::new("four"), picture(2));
    assert!(store.get(Path::new("two")).is_none(), "the one used longest ago went");
    assert!(store.get(Path::new("one")).is_some() && store.get(Path::new("four")).is_some());
    assert_eq!(store.bytes, 48);
}
