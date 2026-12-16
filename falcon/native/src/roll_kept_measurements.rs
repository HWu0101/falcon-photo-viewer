//! Prescribed 4.1a measurements. Explicitly ignored: real generated SSD trees, no app/window.
//! CPU clocks only; never creates/resolves GPU timestamp queries. No timing pass/fail threshold.
use super::*;
use crate::roll_measure::Memory;
use falcon_decode::walk::DiskLister;
use std::{hint::black_box, mem::size_of, sync::mpsc};

pub(super) struct Files(pub(super) PathBuf);
impl Drop for Files {
    fn drop(&mut self) {
        // The sole owner creates this process-unique child; never remove a caller's path.
        let base = Path::new("F:/FalconBuild/measure41a");
        assert!(self.0.starts_with(base) && self.0.parent() == Some(base));
        if let Err(e) = std::fs::remove_dir_all(&self.0) { eprintln!("generated fixture cleanup: {e}"); }
    }
}
pub(super) fn files(n: usize) -> Files {
    let base = Path::new("F:/FalconBuild/measure41a");
    std::fs::create_dir_all(base).unwrap();
    let dir = base.join(format!("generated-{}-{n}",std::process::id()));
    std::fs::create_dir(&dir).expect("new fixture only, never replace a directory");
    let own = Files(dir);
    let rgb: Vec<u8> = (0..64*48*3).map(|i| ((i*37+i/17)%256) as u8).collect();
    let jpg = falcon_decode::encode_jpeg_rgb(&rgb,64,48,90).unwrap();
    let mut folders = Vec::new();
    if n == 45_000 {
        for event in 0..9 { for card in 0..8 { folders.push((own.0.join(format!("event{event:02}/card{card:02}")),625)); } }
    } else {
        assert_eq!(n,300_000);
        folders.push((own.0.clone(),150));
        for event in 1..=19 { folders.push((own.0.join(format!("event{event:02}")),150)); }
        for card in 20..2000 { folders.push((own.0.join(format!("event{:02}/card{card:04}",1+(card-20)%19)),150)); }
    }
    for (dir,count) in folders {
        std::fs::create_dir_all(&dir).unwrap();
        for row in 0..count { std::fs::write(dir.join(format!("p{row:06}.jpg")),&jpg).unwrap(); }
    }
    println!("MEASURE41A fixture photos={n} jpeg_bytes={} dimensions=64x48 real_unique_files=true",jpg.len());
    own
}
struct Heads {
    started: AtomicUsize,
    completed: AtomicUsize,
    release: AtomicBool,
    gate: (Mutex<()>,Condvar),
}
impl Heads {
    fn open(&self) { self.release.store(true,Ordering::Release); self.gate.1.notify_all(); }
}
impl Drop for Heads { fn drop(&mut self) { self.open(); } }
struct Release(Arc<Heads>);
impl Drop for Release { fn drop(&mut self) { self.0.open(); } }
fn wait(what: &str, mut step: impl FnMut() -> bool) {
    let until = Instant::now()+Duration::from_secs(180);
    while !step() { assert!(Instant::now()<until,"deadline: {what}"); std::thread::sleep(Duration::from_millis(1)); }
}
fn tick(app: &ui::MainWindow, view: &mut RollView, root: &Path) {
    let kept = view.folder();
    view.frame(app,library_folder(Some(root),true,kept.as_deref(),None));
}
fn samples(app: &ui::MainWindow, view: &mut RollView, root: &Path, n: usize, state: &str) {
    // Batch clocks amortize Instant overhead; report the distribution of batch means, not per-tick p99.
    let mut us = Vec::new();
    for _ in 0..15 {
        let start = Instant::now();
        for _ in 0..10_000 { tick(black_box(app),black_box(view),black_box(root)); }
        us.push(start.elapsed().as_secs_f64()*1_000_000.0/10_000.0);
    }
    us.sort_by(f64::total_cmp);
    println!("MEASURE41A tick photos={n} state={state} batches=15 calls_per_batch=10000 min_us={:.6} median_us={:.6} max_us={:.6}",us[0],us[7],us[14]);
}
fn cache_estimate(m: &mut Memory, snap: &RollSnapshot, status: (bool,usize,usize,bool)) {
    use crate::support::date_cache_write::{Folder,NewRead};
    use std::time::SystemTime;
    // Source-derived live-payload estimate, deliberately separate from capacity accounting.
    // Capture stores primary PathBufs in every complete folder and reserves an initial Candidate
    // for each unread file. Removal does not shrink that HashMap; its capacity/slack is private.
    let mut paths = 0;
    let mut min_path = usize::MAX; let mut max_path = 0;
    for node in snap.folders.values() {
        m.add("cache_estimate.folder_payload",size_of::<(u32,(Option<u32>,usize,Folder))>()+node.path.as_os_str().len());
        for row in 0..node.record.len() {
            let shot = node.record.shot(&node.path,row);
            let path = shot.jpg.or(shot.raw).unwrap();
            let bytes = path.as_os_str().len(); paths += 1;
            min_path = min_path.min(bytes); max_path = max_path.max(bytes);
            m.add("cache_estimate.listed_path_payload",size_of::<PathBuf>()+bytes);
        }
    }
    m.add("cache_estimate.candidate_highwater_payload",paths*size_of::<(PhotoKey,(usize,Option<SystemTime>))>());
    m.add("cache_estimate.live_read_payload_min",status.2*(size_of::<(PhotoKey,(u64,NewRead))>()+min_path));
    m.add("cache_estimate.live_read_payload_max",status.2*(size_of::<(PhotoKey,(u64,NewRead))>()+max_path));
    m.count("cache_waiting",status.1); m.count("cache_pending_reads",status.2);
}
fn measure(view: &RollView, up: &Uploader, n: usize, when: &str) -> Memory {
    let session = view.session.as_ref().unwrap();
    let snapshot = session.shown.as_ref().unwrap();
    let mut m = Memory::default(); RollSnapshot::measure(snapshot,&mut m);
    m = session.model.measure(m); crate::identity::measure_folders(&mut m);
    m = session.picture.as_ref().unwrap().measure(m);
    let capture = session.model.drive.as_ref().unwrap().capture().unwrap();
    let status = capture.status();
    cache_estimate(&mut m,snapshot,status);
    let (tx,rx) = mpsc::channel();
    (up.door)(Box::new(move |_,stager| { let _=tx.send(stager.resident_bytes()); })).unwrap_or_else(|_| panic!("uploader closed"));
    m.add("gpu.staging_pool",rx.recv_timeout(Duration::from_secs(10)).unwrap() as usize);
    m.print(n,when); m
}
fn run(n: usize) {
    let tree = files(n);
    let gpu = device().expect("a headless adapter is required; no silently skipped measurements");
    let up = uploader(&gpu.0);
    let heads = Arc::new(Heads { started: AtomicUsize::new(0), completed: AtomicUsize::new(0), release: AtomicBool::new(false), gate: (Mutex::new(()),Condvar::new()) });
    let _release = Release(heads.clone());
    let wakes = Arc::new(AtomicUsize::new(0));
    let (h,w) = (heads.clone(),wakes.clone());
    let gear = Gear {
        upload: up.door.clone(), colour: Box::new(||(Gamut::Srgb,0)), stops: Some(up.stops.clone()),
        wake: Arc::new(move || { w.fetch_add(1,Ordering::SeqCst); }),
        service: Arc::new(move |drive,colour,key| {
            let h=h.clone();
            ThumbService::measured_heads(drive.scheduler(),colour,key,Arc::new(move |path,role| {
                let index=h.started.fetch_add(1,Ordering::SeqCst);
                if index>=1024 && !h.release.load(Ordering::Acquire) {
                    let (_guard,timeout)=h.gate.1.wait_timeout_while(h.gate.0.lock().unwrap(),Duration::from_secs(180),|_|!h.release.load(Ordering::Acquire)).unwrap();
                    assert!(!timeout.timed_out(),"fixture's initial head gate expired");
                }
                let result=falcon_decode::head::read_file_facts(path,role);
                h.completed.fetch_add(1,Ordering::SeqCst); result
            }))
        }),
    };
    let app=boot(1280.0,800.0); app.set_roll_tile_w(CellSize::MEDIUM.width as f32);
    let mut view=RollView::with(&app,Box::new(|root,width,size| RollModel::start_cached(Arc::new(DiskLister),root,app_walk_config(),width,size)),Some(gear));
    library(&app,true);
    wait("walk complete",|| {
        view.frame(&app,Some(&tree.0));
        view.snapshot().is_some_and(|s| s.progress==Progress::Finished && s.order.photos.len()==n)
    });
    view.frame(&app,Some(&tree.0)); flush();
    assert_eq!(view.session.as_ref().unwrap().shown.as_ref().unwrap().folders.len(),if n==45_000 {82} else {2000});
    wait("visible tiles sharp before parking",|| {
        view.frame(&app,Some(&tree.0)); view.render(&app,Some((&gpu.0,&gpu.1,&gpu.2)));
        let states=states(&view); !states.is_empty() && states.iter().all(|&s|s==2)
    });
    println!("MEASURE41A view photos={n} logical=1280x800 scale={} tile_width={} visible_tiles={}",app.window().scale_factor(),CellSize::MEDIUM.width,states(&view).len());
    library(&app,false); tick(&app,&mut view,&tree.0);
    assert!(!app.get_library_mounted() && app.get_photo_ready());
    // Let prior model messages finish; no facts are consumed after this parked transition.
    let before=measure(&view,&up,n,"parked_before_quiet_release");
    assert!(before.bytes["gpu.pages"]>0);
    let begin=heads.completed.load(Ordering::SeqCst); let initial_wakes=wakes.load(Ordering::SeqCst);
    assert!(begin<n,"quiet pass must still have work");
    let started=Instant::now(); heads.open();
    samples(&app,&mut view,&tree.0,n,"quiet_running");
    wait("real quiet reads complete",|| { tick(&app,&mut view,&tree.0); heads.completed.load(Ordering::SeqCst)==n });
    // Observe worker-side delivery completion without draining the parked UI handover.
    wait("all completed heads captured",|| view.session.as_ref().unwrap().model.drive.as_ref().unwrap().capture().unwrap().status().1==0);
    let elapsed=started.elapsed().as_secs_f64(); let count=wakes.load(Ordering::SeqCst)-initial_wakes;
    println!("MEASURE41A quiet photos={n} reads={} seconds={elapsed:.6} roll_redraw_requests={count} requests_per_second={:.6}",n-begin,count as f64/elapsed);
    assert_eq!(count,0,"kept roll requested a redraw");
    samples(&app,&mut view,&tree.0,n,"quiet_complete");
    let after=measure(&view,&up,n,"parked_quiet_complete");
    assert_eq!(before.bytes["gpu.pages"],after.bytes["gpu.pages"]);
    assert_eq!(after.counts["heads_asked"],n);
    assert!(after.counts["pending_dates"]>=n-begin,"kept dates must be accounted for");
    let capture=view.session.as_ref().unwrap().model.drive.as_ref().unwrap().capture().unwrap().clone();
    view.frame(&app,None);
    wait("picture worker stopped",|| up.stops.lock().unwrap().iter().all(|s|s.ended()));
    // Wait for the actual bounded final cache batch before deleting the generated tree.
    wait("cache retired",|| capture.status()==(false,0,0,false));
    println!("MEASURE41A complete photos={n}");
}

#[test]
#[ignore="prescribed generated 45k/82-folder kept-roll measurement"]
fn kept_roll_45000_memory_tick_redraw() { run(45_000); }
#[test]
#[ignore="prescribed generated 300k/2000-folder kept-roll measurement"]
fn kept_roll_300000_memory_tick_redraw() { run(300_000); }
