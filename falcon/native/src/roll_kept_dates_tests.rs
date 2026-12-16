//! Phase 0.2: actual kept/return/end entry points, a real model and a headless picture worker.
use super::*;
use crate::{roll_picture::{Picture, FACTS_PER_TICK}, roll_thumbs::Updates};
use std::sync::mpsc;

fn wait(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() { assert!(Instant::now() < end, "kept dates deadline"); std::thread::sleep(Duration::from_millis(1)); }
}
fn empty_gear(wakes: Arc<AtomicUsize>, stops: Arc<Mutex<Vec<crate::roll_picture::Stop>>>) -> Gear {
    Gear {
        upload: Arc::new(Err), colour: Box::new(|| (Gamut::Srgb, 0)),
        wake: Arc::new(move || { wakes.fetch_add(1, Ordering::SeqCst); }), stops: Some(stops),
        service: Arc::new(|drive, colour, key| ThumbService::with(drive.scheduler(), colour, key,
            Arc::new(|_, _| panic!("no head requested by the synthetic handover")), Arc::new(|_| false),
            Arc::new(|_, _| panic!("no pixels")), Arc::new(|_| panic!("no marks")))),
    }
}
type ParkedRig = (ui::MainWindow, RollView, Gpu, Arc<AtomicUsize>, Arc<Mutex<Vec<crate::roll_picture::Stop>>>);

fn setup(gpu: Gpu, n: usize) -> ParkedRig {
    setup_with(gpu, n, |_,_| {})
}
fn setup_with(gpu: Gpu, n: usize, configure: impl FnOnce(&mut Gear, &RollSnapshot)) -> ParkedRig {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["shoot".into()], n, None);
    let mut view = view_over(&app, &tree);
    library(&app, true); until(&app, &mut view, n, true);
    let wakes = Arc::new(AtomicUsize::new(0)); let stops = Arc::new(Mutex::new(Vec::new()));
    let mut gear = empty_gear(wakes.clone(), stops.clone());
    configure(&mut gear,view.session.as_ref().unwrap().shown.as_ref().unwrap());
    view.session.as_mut().unwrap().picture = Some(Picture::new(&gpu.0, crate::read_scheduler::SessionDrive::new(PathBuf::from("R")), &gear).unwrap());
    library(&app, false); view.frame(&app, Some(Path::new("R")));
    (app, view, gpu, wakes, stops)
}
fn dates(view: &RollView) -> Updates {
    Updates { dates: view.session.as_ref().unwrap().shown.as_ref().unwrap().order.photos.iter()
        .map(|&key| (key, DateSlot::Known(1_700_000_000 + i64::from(key.row)), 147)).collect(), ..Default::default() }
}
fn stop(app: &ui::MainWindow, view: &mut RollView, stops: &Mutex<Vec<crate::roll_picture::Stop>>) {
    library(app, false); view.frame(app, None);
    wait(|| stops.lock().unwrap().iter().all(|s| s.ended()));
}

/// Falsifiers: leave date facts in the parked picture's outbox, use the parked rank for
/// the return, or render the hidden roll to make its order available to the photo list.
#[test]
fn parked_timeline_dates_reorder_the_open_window_and_the_library_return() {
    use crate::{identity::ShotIndex, library_open::OpenSession, roll_model::TimelineLevel};
    let Some(gpu) = require_gpu() else { return };
    let (app, mut view, _gpu, _, stops) = setup(gpu, 480);
    library(&app, true);
    app.set_roll_timeline(true);
    app.set_roll_timeline_level(1);
    wait(|| {
        view.frame(&app, Some(Path::new("R")));
        view.session.as_ref().unwrap().shown.as_ref().unwrap().cut == Cut::Timeline(TimelineLevel::Days)
    });
    let original = view.session.as_ref().unwrap().shown.clone().unwrap();
    let mut opening = OpenSession::for_counter_test();
    opening.open_at_rank(original.clone(), 0).unwrap();
    let mut ready = None;
    wait(|| { ready = opening.poll(None); ready.is_some() });
    let ready = ready.unwrap();
    let ids = ShotIndex::first(ready.prepared.keys.len()).owned_each(ready.prepared.owners.clone());
    assert!(opening.accepted(&ready, &ids));
    let current = original.order.photos[1]; // one Right after the opening click
    library(&app, false);
    view.frame(&app, Some(Path::new("R")));
    let frames = FRAMES.with(Cell::get);
    view.picture().unwrap().test_facts(Updates {
        dates: original.order.photos.iter().enumerate()
            .map(|(rank, &key)| (key, DateSlot::Known(1_700_000_000 - rank as i64), 147)).collect(),
        placements: original.folders.keys().map(|&folder|
            crate::roll_model::PlacementFolder { folder, ..Default::default() }).collect(),
        ..Default::default()
    });
    let mut moved = None;
    wait(|| {
        view.follow_parked_order(&app, &mut opening, current);
        moved = opening.poll(Some(current));
        moved.is_some()
    });
    let moved = moved.unwrap();
    assert_eq!(moved.prepared.keys[moved.start], current);
    assert_eq!(moved.prepared.keys[moved.start - 1], original.order.photos[2]);
    assert_eq!(moved.prepared.keys[moved.start + 1], original.order.photos[0]);
    let index = ShotIndex::first(moved.prepared.keys.len()).owned_each(moved.prepared.owners.clone());
    assert!(opening.accepted(&moved, &index));
    assert_eq!(FRAMES.with(Cell::get), frames);
    assert!(Arc::ptr_eq(view.session.as_ref().unwrap().shown.as_ref().unwrap(), &original));
    let id = index.id_at(moved.start).unwrap();
    view.photo_shown(Box::new(move || Some(crate::roll_stand::Shown::Library(
        opening.photo(id).and_then(|key| opening.return_point(key))))));
    library(&app, true);
    view.frame(&app, Some(Path::new("R")));
    let session = view.session.as_ref().unwrap();
    let shown = session.shown.as_ref().unwrap();
    assert_eq!(shown.order.ranks[&current], 478);
    assert_eq!(session.current.photo(shown), Some(current));
    let tile = shown.photo_rect(current).unwrap();
    let y = tile.y + TOP_PAD - view.pos(&app);
    assert!(y >= 0.0 && y + tile.h <= f64::from(app.get_roll_view_h()) - BAR_REACH);
    stop(&app, &mut view, &stops);
}

/// FALSIFIERS: raise FACTS_PER_TICK to 50,000 (first tick exceeds 256); discard a Full batch
/// in PendingFacts::publish (lost dates); duplicate its contents (the handover set repeats).
/// Real worker scheduling is acknowledged before each tick, so a stalled worker cannot silently count as progress.
#[test]
fn phase02_kept_50000_dates_are_bounded_and_each_reaches_the_model_once() {
    let Some(gpu) = require_gpu() else { return };
    let (app, mut view, _gpu, _, stops) = setup(gpu, 50_000);
    view.picture().unwrap().test_facts(dates(&view));
    for _ in 0..20 { view.frame(&app, Some(Path::new("R"))); }
    assert!(view.picture().unwrap().handed_dates.is_empty(), "kept ticks hand over nothing");
    library(&app, true);
    let ticks = 50_000usize.div_ceil(256);
    for tick in 0..ticks {
        view.picture().unwrap().test_facts(Updates::default());
        let before = view.picture().unwrap().handed_dates.len();
        view.frame(&app, Some(Path::new("R")));
        let after = view.picture().unwrap().handed_dates.len();
        assert!(after - before <= 256, "tick {tick} handed over {} dates", after - before);
        assert_eq!(after, ((tick + 1) * 256).min(50_000), "one full available batch per mounted tick");
    }
    let keys = &view.picture().unwrap().handed_dates;
    assert_eq!(keys.len(), 50_000);
    assert_eq!(keys.iter().copied().collect::<HashSet<_>>().len(), 50_000, "no date applied twice");
    let mut settled = None;
    wait(|| {
        settled = view.snapshot().cloned();
        settled.as_ref().is_some_and(|s| s.order.photos.iter().all(|k|
            s.folders[&k.folder].record.date(k.row as usize) == DateSlot::Known(1_700_000_000 + i64::from(k.row))))
    });
    view.picture().unwrap().test_facts(Updates::default());
    view.frame(&app, Some(Path::new("R")));
    assert_eq!(view.picture().unwrap().handed_dates.len(), 50_000, "no trailing duplicate batch");
    eprintln!("phase02: 50000 unique dates, {} ticks, bound {}, all model values exact", ticks, FACTS_PER_TICK);
    stop(&app, &mut view, &stops);
}

/// FALSIFIERS: remove PictureWake::notify's mounted guard; omit frame's p.mounted call (no return wake).
#[test]
fn phase02_kept_batches_do_not_redraw_and_return_requests_a_frame() {
    let Some(gpu) = require_gpu() else { return };
    let (app, mut view, _gpu, wakes, stops) = setup(gpu, 500);
    view.picture().unwrap().test_facts(dates(&view));
    view.picture().unwrap().test_facts(Updates::default());
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "no redraw for a batch while kept");
    library(&app, true); view.frame(&app, Some(Path::new("R")));
    assert!(wakes.load(Ordering::SeqCst) >= 1, "return requests a frame even without new reads");
    stop(&app, &mut view, &stops);
}

struct Temp(PathBuf);
impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn final_dates(gpu: Gpu) {
    use crate::support::{date_cache_placement::{self, Limits}, date_cache_format, DATE_CACHE_NAME};
    use falcon_decode::{walk::DiskLister, head::{HeadFacts, DateState}};
    let t = Temp(std::env::temp_dir().join(format!("falcon-kept-final-{}", std::process::id())));
    std::fs::create_dir(&t.0).unwrap();
    for n in ["a.jpg", "b.jpg"] { std::fs::write(t.0.join(n), b"generated listing only").unwrap(); }
    let old = date_cache_placement::limits(); date_cache_placement::set_limits(Limits::new(1, 100));
    let app = boot(1280.0, 800.0); library(&app, true);
    let mut view = RollView::with(&app, Box::new(|root, width, size|
        RollModel::start_cached(Arc::new(DiskLister), root, app_walk_config(), width, size)), None);
    wait(|| { view.frame(&app, Some(&t.0)); view.snapshot().is_some_and(|s| s.order.photos.len() == 2 && s.progress == Progress::Finished) });
    view.frame(&app, Some(&t.0));
    let s = view.session.as_ref().unwrap(); let snapshot = s.shown.clone().unwrap();
    let drive = s.model.drive.as_ref().unwrap().clone(); let capture = drive.capture().unwrap().clone();
    let (release, go) = mpsc::channel(); let go = Mutex::new(go);
    let (complete, done) = mpsc::channel();
    let stops = Arc::new(Mutex::new(Vec::new())); let wakes = Arc::new(AtomicUsize::new(0));
    let mut gear = empty_gear(wakes.clone(), stops.clone());
    gear.service = Arc::new(move |drive, colour, key| {
        go.lock().unwrap().recv_timeout(Duration::from_secs(10)).unwrap();
        let mut service = ThumbService::with(drive.scheduler(), colour, key,
            Arc::new(|_, _| HeadFacts { date: DateState::KnownAbsent, ..Default::default() }), Arc::new(|_| false),
            Arc::new(|_, _| panic!("no pixels")), Arc::new(|_| panic!("no marks")));
        let (tx, rx) = mpsc::channel(); service.on_ready(Arc::new(move || { let _ = tx.send(()); }));
        service.queue_dates(&snapshot, 0); service.queue_dates(&snapshot, 256);
        for _ in 0..3 { rx.recv_timeout(Duration::from_secs(10)).unwrap(); }
        complete.send(()).unwrap();
        service
    });
    view.session.as_mut().unwrap().picture = Some(Picture::new(&gpu.0, drive, &gear).unwrap());
    library(&app, false); view.frame(&app, Some(&t.0));
    release.send(()).unwrap(); done.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(!t.0.join(DATE_CACHE_NAME).exists(), "no final batch before the kept roll ends");
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    view.frame(&app, Some(Path::new("another-folder")));
    assert!(view.session.is_none(), "the real kept-roll end path ran");
    wait(|| stops.lock().unwrap().iter().all(|s| s.ended()) && capture.status() == (false, 0, 0, false));
    let cache = date_cache_format::decode(&std::fs::read(t.0.join(DATE_CACHE_NAME)).expect("final cache exists")).unwrap();
    assert_eq!(cache.rows.len(), 2, "every head completed while kept reaches the final batch");
    date_cache_placement::set_limits(old);
}
/// FALSIFIER: omit work's service.finish_dates() before service.cancel().
#[test]
fn phase02_kept_another_folder_final_batch_keeps_all_dates() {
    let Some(gpu) = require_gpu() else { return };
    final_dates(gpu);
}

/// An explicit Rating pick while the list owns the screen must find an offscreen
/// saved star, even before the picture worker has been asked for its first tiles.
#[test]
fn parked_folder_rating_loads_its_badges_and_keeps_the_selected_photo() {
    use crate::{identity::ShotIndex,library_open::OpenSession,review_peek::{ReviewPeek,ReviewSnapshot,ReviewSource},support::{Sel,SortMethod}};
    let Some(gpu) = require_gpu() else { return };
    let peeks = Arc::new(AtomicUsize::new(0));
    let reads = peeks.clone();
    let (app,mut view,_gpu,_,stops) = setup_with(gpu, 16, move |gear,source| {
        let key = *source.order.photos.last().unwrap();
        let node = &source.folders[&key.folder];
        let owner = node.path.clone();
        let name = node.record.name(key.row as usize).to_owned();
        gear.service = Arc::new(move |drive,colour,cache_key| {
            let (owner,name,reads)=(owner.clone(),name.clone(),reads.clone());
            ThumbService::with(drive.scheduler(),colour,cache_key,
                Arc::new(|_,_|panic!("unexpected header")),Arc::new(|_|false),
                Arc::new(|_,_|panic!("unexpected tile")),Arc::new(move |path| {
                    if path != owner.as_path() { return ReviewPeek::Absent; }
                    reads.fetch_add(1,Ordering::SeqCst);
                    ReviewPeek::Known { source:ReviewSource::New,stamp:None,snapshot:ReviewSnapshot {
                        photos:std::collections::BTreeMap::from([(name.clone(),Sel {rating:5,..Default::default()})]),
                        attrs:Default::default(),rotations:Default::default() } }
                }))
        });
    });
    let original = view.session.as_ref().unwrap().shown.clone().unwrap();
    let current = *original.order.photos.last().unwrap();
    let mut opening = OpenSession::for_counter_test();
    opening.open_at_photo(original.clone(),current).unwrap();
    let accept = |opening:&mut OpenSession,ready:&crate::library_open::ReadyWindow| {
        let ids=ShotIndex::first(ready.prepared.keys.len()).owned_each(ready.prepared.owners.clone());
        assert!(opening.accepted(ready,&ids));
        assert_eq!(opening.photo(ids.id_at(ready.start).unwrap()),Some(current));
    };
    wait(|| { if let Some(ready)=opening.poll(None) { accept(&mut opening,&ready); true } else { false } });
    let sort=(SortMethod::Rating,true);
    let shared=view.sort_photos(&app,sort,true);
    opening.switch_sort(original.merge_layer,Some(sort),current,shared);
    let frames=FRAMES.with(Cell::get);
    wait(|| {
        view.follow_parked_order(&app,&mut opening,current);
        if let Some(ready)=opening.poll(Some(current)) { accept(&mut opening,&ready); }
        opening.position(current).is_some_and(|p|p.rank==0)
    });
    assert_eq!(peeks.load(Ordering::SeqCst),1);
    assert_eq!(FRAMES.with(Cell::get),frames);
    let model=&mut view.session.as_mut().unwrap().model;
    let before=model.snapshot().unwrap().clone();
    let record=&before.folders[&current.folder].record;
    record.edit_marks(record.name(current.row as usize),0);
    model.marks(current.folder,vec![(current.row,0)]);
    let after=model.share_order().recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(Arc::ptr_eq(&after.order.photos,&before.order.photos),"a local rating edit keeps the current list in place");
    stop(&app,&mut view,&stops);
}
