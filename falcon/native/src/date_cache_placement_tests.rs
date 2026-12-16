//! Tests of `date_cache_placement.rs`, mounted from it as `tests`: where the Library's date caches go by
//! the counted folders.
use super::*;
use crate::support::{normalize_loaded_settings, Settings};

fn folder(parent: Option<usize>, photos: u64) -> FolderCount { FolderCount { parent, photos } }
fn file(folder: usize, photos: u64) -> FilePlan { FilePlan { folder, photos } }
fn plan(folders: &[FolderCount]) -> Placement { place(folders, Limits::default(), false).unwrap() }

/// FALSIFIER B4-place-make: change the file filter's > MAKE to >= MAKE.
/// FALSIFIER B4-place-per-folder: choose every folder as its own owner instead of only KEEP.
#[test]
fn make_counts_the_whole_opened_tree_and_writes_only_at_its_top() {
    for count in [12_800, 12_801] {
        let expected = if count > 12_800 { vec![file(0, count)] } else { vec![] };
        assert_eq!(plan(&[folder(None, count)]).files, expected, "single-folder MAKE boundary {count}");
        let tree = [folder(None, 0), folder(Some(0), 6_400), folder(Some(0), count - 6_400)];
        let got = plan(&tree);
        assert_eq!(got.files, expected, "split tree: no file per folder at {count}");
        assert_eq!(got.owners, vec![Destination::Folder(0); 3]);
    }
}

fn years(outside: u64, scale: u64) -> Vec<FolderCount> {
    let mut tree = vec![folder(None, outside)];
    for _ in 0..5 {
        let year = tree.len();
        tree.push(folder(Some(0), 0));
        for _ in 0..10 { tree.push(folder(Some(year), 4_500 / scale)); }
    }
    tree
}

/// FALSIFIER B4-place-residual: seed held counts from whole subtree totals, double-counting
/// photos under deeper KEEP folders and giving the library top an unwanted sixth file.
#[test]
fn five_years_keep_five_files_and_the_top_counts_only_photos_outside_them() {
    for outside in [3_000, 13_000] {
        let got = plan(&years(outside, 1));
        let mut expected = Vec::new();
        if outside > 12_800 { expected.push(file(0, outside)); }
        for year in 0..5 { expected.push(file(1 + year * 11, 45_000)); }
        assert_eq!(got.files, expected, "outside={outside}: residual counts and exact destinations");
        assert_eq!(got.files.len(), if outside == 3_000 { 5 } else { 6 });
        for year in 0..5 {
            let at = 1 + year * 11;
            assert!(got.keeps[at]);
            assert_eq!(&got.owners[at..at + 11], &[Destination::Folder(at); 11]);
        }
    }
}

/// FALSIFIER B4-place-keep: change > KEEP to >= KEEP. The 25,600 event then splits off.
#[test]
fn long_bursts_use_the_nearest_keeping_folder_with_strict_keep_boundary() {
    for event in [15_000, 25_600, 25_601, 30_000] {
        let got = plan(&[folder(None, 45_000 - event), folder(Some(0), event)]);
        let expected = if event > 25_600 {
            vec![file(0, 45_000 - event), file(1, event)]
        } else { vec![file(0, 45_000)] };
        assert_eq!(got.files, expected, "45,000 year with {event} event");
        assert_eq!(got.keeps, vec![true, event > 25_600]);
    }
    // Nested KEEP uses the nearest folder. A keeping top with only 3,000 residual photos
    // still owns those photos, but does not make a nearly empty file or absorb the event.
    let got = plan(&[folder(None, 3_000), folder(Some(0), 15_000), folder(Some(1), 30_000)]);
    assert_eq!(got.files, vec![file(1, 15_000), file(2, 30_000)]);
    assert_eq!(got.owners, vec![Destination::Folder(0), Destination::Folder(1), Destination::Folder(2)]);
    assert_eq!(got.keeps, vec![true; 3]);
}

/// FALSIFIER B4-place-above: ignore remembered_above. Opening 20,000 then makes a local file.
#[test]
fn another_opened_level_uses_the_tree_above_until_it_passes_keep() {
    for count in [15_000, 20_000, 25_600, 30_000] {
        let folders = [folder(None, 0), folder(Some(0), count)];
        // The subfolder that actually contains the photos also passes KEEP for 30,000,
        // so its file, not the opened empty top, owns them.
        let got = place(&folders, Limits::default(), true).unwrap();
        if count > 25_600 {
            assert_eq!(got.files, vec![file(1, count)]);
            assert_eq!(got.above_photos, 0);
        } else {
            assert!(got.files.is_empty(), "{count} inside an already remembered tree has no local file");
            assert_eq!(got.owners, vec![Destination::Above; 2]);
            assert_eq!(got.above_photos, count);
        }
        let alone = plan(&[folder(None, count)]);
        assert_eq!(alone.files, vec![file(0, count)], "opening the event without a tree above");
    }
    let got = place(&[folder(None, 30_000)], Limits::default(), true).unwrap();
    assert_eq!(got.files, vec![file(0, 30_000)]);
    assert_eq!(got.above_photos, 0, "a 30,000 opened subtree retains its own file");
}

/// FALSIFIER B4-place-settings: use Limits::default inside place instead of its settings argument.
#[test]
fn the_same_tree_rules_follow_both_counts_from_settings() {
    let settings = normalize_loaded_settings(serde_json::from_str::<Settings>(
        r#"{"library_cache_make":100,"library_cache_keep":200}"#).unwrap());
    let chosen = settings.date_cache_limits();
    for outside in [30, 130] {
        let got = place(&years(outside, 100), chosen, false).unwrap();
        let mut expected = Vec::new();
        if outside > 100 { expected.push(file(0, outside)); }
        for year in 0..5 { expected.push(file(1 + year * 11, 450)); }
        assert_eq!(got.files, expected, "custom limits: outside={outside}");
    }
    for (count, files) in [(100, vec![]), (101, vec![file(0, 101)])] {
        assert_eq!(place(&[folder(None, count)], chosen, false).unwrap().files, files);
    }
    assert_eq!(place(&[folder(None, 150), folder(Some(0), 300)], chosen, false).unwrap().files,
        vec![file(0, 150), file(1, 300)]);
    assert_eq!(place(&[folder(None, 300), folder(Some(0), 150)], chosen, false).unwrap().files,
        vec![file(0, 450)]);
    assert_eq!(place(&[folder(None, 200)], chosen, true).unwrap().above_photos, 200);
    assert_eq!(place(&[folder(None, 300)], chosen, true).unwrap().files, vec![file(0, 300)]);
}

/// FALSIFIER B4-place-clamp: remove keep.max(make) from Limits::new.
#[test]
fn saved_counts_default_round_trip_and_never_allow_keep_below_make() {
    let old: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!((old.library_cache_make, old.library_cache_keep), (12_800, 25_600));
    for (make, keep, expected_keep) in [(100, 200, 200), (200, 100, 200), (50_000, 25_600, 50_000)] {
        let mut chosen = Settings::default();
        chosen.set_date_cache_limits(Limits::new(make, keep));
        let back: Settings = serde_json::from_str(&serde_json::to_string(&chosen).unwrap()).unwrap();
        assert_eq!((back.library_cache_make, back.library_cache_keep), (make, expected_keep));
        let raw = Settings { library_cache_make: make, library_cache_keep: keep, ..Settings::default() };
        let loaded = normalize_loaded_settings(raw);
        assert_eq!((loaded.library_cache_make, loaded.library_cache_keep), (make, expected_keep));
    }
}

/// FALSIFIER B4-place-save: have build_settings take Limits::default instead of the live slot.
/// Headless settings snapshot only: no shown window, clicking, cache file or disk operation.
#[cfg(debug_assertions)]
#[test]
fn normal_settings_snapshots_preserve_the_loaded_counts_without_controls() {
    let app = crate::test_rig::bare();
    let prior = limits();
    struct Restore(Limits);
    impl Drop for Restore { fn drop(&mut self) { set_limits(self.0); } }
    let _restore = Restore(prior);
    let loaded = normalize_loaded_settings(serde_json::from_str::<Settings>(
        r#"{"library_cache_make":321,"library_cache_keep":654}"#).unwrap());
    set_limits(loaded.date_cache_limits());
    let saved = crate::support::build_settings(&app, true, true, &std::collections::HashMap::new(),
        "", "", &[], &[], "name.asc", &[], &[], &std::collections::BTreeMap::new(), false,
        crate::support::INFO_VIEW_STANDARD);
    let json = serde_json::to_string(&saved).unwrap();
    let back: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!((back.library_cache_make, back.library_cache_keep), (321, 654));
    // No change performs a write/removal: the pure plan is replaced only on explicit recompute.
    let tree = [folder(None, 500)];
    let original = place(&tree, limits(), false).unwrap();
    set_limits(Limits::new(600, 700));
    assert_eq!(original.files, vec![file(0, 500)]);
    assert!(place(&tree, limits(), false).unwrap().files.is_empty());
}

/// Falsifiers: parse through a signed integer, publish just the edited property, omit the live
/// session handover, or make a limit change notify the cache lifecycle.
#[cfg(debug_assertions)]
#[test]
fn window_cache_counts_round_trip_all_u32_without_waking_a_cache_writer() {
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
    use super::super::date_cache_capture::Capture;
    let app = crate::test_rig::bare();
    let old = limits();
    set_limits(Limits::default());
    let capture = Capture::new(limits());
    let notifications = Arc::new(AtomicUsize::new(0));
    let wakes = notifications.clone();
    capture.on_ready(Arc::new(move || { wakes.fetch_add(1, Ordering::SeqCst); }));
    let revision = capture.observation();
    let edits = std::rc::Rc::new(std::cell::Cell::new(0));
    let accepted = edits.clone();
    let live = capture.clone();
    wire_limits(&app, move |value| {
        accepted.set(accepted.get() + 1);
        live.limits(value);
    });
    let shown = || (app.get_library_cache_make().to_string(), app.get_library_cache_keep().to_string());
    assert_eq!(shown(), ("12800".into(), "25600".into()));
    app.invoke_set_library_cache_make("4294967295".into());
    assert_eq!(shown(), ("4294967295".into(), "4294967295".into()));
    app.invoke_set_library_cache_keep("0".into());
    assert_eq!(limits(), Limits::new(u32::MAX, u32::MAX));
    for invalid in ["-1", "4294967296", "", "1.1", "three"] {
        app.invoke_set_library_cache_make(invalid.into());
        app.invoke_set_library_cache_keep(invalid.into());
    }
    assert_eq!(edits.get(), 2);
    assert_eq!(shown(), ("4294967295".into(), "4294967295".into()));
    app.invoke_set_library_cache_make("0".into());
    app.invoke_set_library_cache_keep("0".into());
    assert_eq!(shown(), ("0".into(), "0".into()));
    app.invoke_set_library_cache_keep("3000000000".into());
    let saved = crate::support::build_settings(&app, true, true, &Default::default(),
        "", "", &[], &[], "name.asc", &[], &[], &Default::default(), false, crate::support::INFO_VIEW_STANDARD);
    let disk = std::env::temp_dir().join(format!("falcon-window-cache-counts-{}", std::process::id()));
    static SAVES: crate::support::SettingsSaves = crate::support::SettingsSaves::new();
    crate::support::save_settings_with(&SAVES, None, Some(&disk), &saved, &Default::default());
    let path = disk.join("settings.json");
    let back: Settings = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(disk).unwrap();
    assert_eq!(back.date_cache_limits(), Limits::new(0, 3_000_000_000));
    assert_eq!(capture.observation(), revision);
    assert_eq!(notifications.load(Ordering::SeqCst), 0);
    set_limits(old);
}
