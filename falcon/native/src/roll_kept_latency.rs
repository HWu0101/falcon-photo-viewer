//! Prescribed 4.1b: SSD request -> actual Slint photo publication, with a kept Library.
//! Ignored measurement, not a speed threshold. CPU clocks only, no timestamp queries or window.
use super::*;
use crate::{detail::DetailTier, film::Film, l2::L2Store, support, tick, FastTier, FastWorkerCtx};
use falcon_decode::walk::DiskLister;
use std::{cell::RefCell, collections::VecDeque, sync::{atomic::{AtomicI64, AtomicU32}, mpsc}};

#[path = "camera_view_worker_tests.rs"]
mod camera_views;

fn wait(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now()+Duration::from_secs(180);
    while !ready() { assert!(Instant::now()<deadline,"deadline: {what}"); std::thread::sleep(Duration::from_millis(1)); }
}

/// A real uploader shared by the roll and foreground. No substitute texture or pixel path.
struct Upload {
    tx: Option<mpsc::SyncSender<support::UploadJob>>,
    done: mpsc::Receiver<support::UploadDone>,
    stops: Arc<Mutex<Vec<crate::roll_picture::Stop>>>,
}
impl Upload {
    fn new(gpu: &Gpu) -> Self {
        let (gpu_tx,gpu_rx)=mpsc::channel(); let (tx,rx)=mpsc::sync_channel(8);
        let (done_tx,done)=mpsc::channel();
        support::spawn_upload_thread(gpu_rx,rx,done_tx,Arc::new(AtomicU32::new(0)),Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU32::new(0)),Arc::new(AtomicBool::new(true)),Arc::new(AtomicBool::new(true)),
            Arc::new(AtomicBool::new(false)),Arc::new(Mutex::new(None)),Arc::new(AtomicBool::new(true)),support::StageLink {
                lost: Arc::new(AtomicBool::new(false)),release: Arc::new(AtomicBool::new(false)),
                resident: Arc::new(AtomicU64::new(0)),kept: Arc::new(AtomicU64::new(0)),
                retired: support::retire_channel(),memory: 8<<30,
            });
        gpu_tx.send((gpu.0.clone(),gpu.1.clone())).unwrap();
        Self {tx:Some(tx),done,stops:Arc::new(Mutex::new(Vec::new()))}
    }
    fn door(&self) -> UploadDoor {
        let tx=self.tx.as_ref().unwrap().clone();
        Arc::new(move |work| match tx.try_send(support::UploadJob::Library(work)) {
            Ok(())=>Ok(()),Err(mpsc::TrySendError::Full(support::UploadJob::Library(w))|mpsc::TrySendError::Disconnected(support::UploadJob::Library(w)))=>Err(w),_=>unreachable!(),
        })
    }
}
impl Drop for Upload {
    fn drop(&mut self) {
        for stop in self.stops.lock().unwrap().iter() {stop.stop();}
        self.tx.take();
        let deadline=Instant::now()+Duration::from_secs(10);
        loop { match self.done.recv_timeout(Duration::from_millis(10)) {
            Err(mpsc::RecvTimeoutError::Disconnected)=>break,
            _=>assert!(Instant::now()<deadline,"real uploader did not retire"),
        }}
    }
}

/// Cold application caches and one already-started worker, waiting for the measured request.
struct Foreground {
    shots: Vec<Shot>, target: usize, fast: FastTier, detail: DetailTier, film: Film,
    current: Arc<AtomicUsize>, sampling: Arc<AtomicBool>,
    rot: support::RotState, l2: RefCell<L2Store>, epoch: AtomicU64,
    decoded: mpsc::Receiver<support::Decoded>, request: Option<mpsc::Sender<(usize, bool)>>,
    result: mpsc::Receiver<bool>, worker: Option<std::thread::JoinHandle<()>>,
    shown: RefCell<Option<support::ShownRec>>, dims: RefCell<(u32,u32)>, standin: Cell<bool>,
    drain: RefCell<VecDeque<support::Decoded>>, parked: RefCell<Vec<support::UploadDone>>,
    gamuts: RefCell<crate::meta::ShotGamuts>, fast_gen: Cell<u64>, count: Cell<u64>,
}
impl Foreground {
    fn new(shots: &[Shot], target: usize) -> Self {
        Self::configured(shots, target, 2048, false, None)
    }

    fn configured(shots: &[Shot], target: usize, dim: u32, sharper: bool, camera: Option<&ui::MainWindow>) -> Self {
        let fast=FastTier::new(); let film=Film::new();
        let current = Arc::new(AtomicUsize::new(target));
        let sampling = Arc::new(AtomicBool::new(sharper));
        if let Some(app) = camera {
            fast.camera.configure(app, [Some(target), None], 0, dim, sharper, false, 512 << 20);
        }
        let (tx,decoded)=mpsc::sync_channel(16); let (derive_tx,_derive_rx)=mpsc::sync_channel(1);
        let ctx=FastWorkerCtx {
            camera: camera.map(|_| fast.camera.worker(film.sources.clone())),
            pump:fast.pump.clone(),cur_atomic:current.clone(),hover_ask:fast.hover_ask.clone(),tx,
            shots:Arc::new(Mutex::new(crate::identity::LiveList::unlanded(shots.to_vec()))),generation:Arc::new(AtomicU64::new(0)),
            scrub_dim_atomic:Arc::new(AtomicU32::new(dim)),fast_super:sampling.clone(),
            async_blur:Arc::new(AtomicBool::new(true)),frost_thumb:Arc::new(AtomicBool::new(true)),frost_map:film.frost.clone(),
            frost_misses:Arc::new(AtomicUsize::new(0)),fast_decodes:Arc::new(AtomicUsize::new(0)),fast_memory: fast.memory.clone(), fast_failed: fast.failed.clone(),
            orient_cache:Arc::new(Mutex::new(support::OrientCache::new())),detail_dim:Arc::new(AtomicU32::new(2560)),adapt_max:2880,
            raw_mode:Arc::new(AtomicBool::new(false)),det_epoch:Arc::new(AtomicU64::new(0)),derive_tx,cloud_skipped:film.cloud_skipped.clone(),
        };
        let (request,ask)=mpsc::channel(); let (answer,result)=mpsc::channel(); let (ready,started)=mpsc::channel();
        crate::prep_priority::PREP.publish(support::ExplicitSet::new(target,false,0,0,shots.len(),None,-1));
        let worker=std::thread::spawn(move || {
            let mut prep=crate::prep_priority::PREP.worker(1); ready.send(()).unwrap();
            while let Ok((idx, local_only)) = ask.recv() {
                ctx.pump.0.lock().unwrap().inflight.insert(idx);
                let sent=prep.run(crate::prep_priority::Job::Frame(idx),||crate::run_fast_job(&ctx,idx,1,local_only));
                let _=answer.send(sent);
            }
        });
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        Self {shots:shots.to_vec(),target,fast,detail:DetailTier::new(),film,current,sampling,rot:support::RotState::new(true),
            l2:RefCell::new(L2Store::new(256<<20,8<<30)),epoch:AtomicU64::new(0),decoded,request:Some(request),result,worker:Some(worker),
            shown:RefCell::new(None),dims:RefCell::new((0,0)),standin:Cell::new(false),drain:RefCell::new(VecDeque::new()),
            parked:RefCell::new(Vec::new()),gamuts:RefCell::new(crate::meta::ShotGamuts::new()),fast_gen:Cell::new(0),count:Cell::new(0)}
    }

    fn request_preview(&self, idx: usize, local_only: bool) -> Instant {
        let start = Instant::now();
        self.request.as_ref().unwrap().send((idx, local_only)).unwrap();
        start
    }

    fn select(&mut self, idx: usize) {
        self.target = idx;
        self.current.store(idx, Ordering::Relaxed);
    }

    fn tick(&self, app: &ui::MainWindow, up: &Upload) {
        let c=self.target; let len=self.shots.len(); let off=Cell::new(false); let zero=Cell::new(0);
        crate::render_upload::step_upload_fast(c,len,0,&self.decoded,&self.drain,true,&self.fast,&off,&zero,&zero,
            &AtomicU32::new(0),&self.sampling,up.tx.as_ref().unwrap(),&self.rot,false);
        let backdrop=crate::render_upload::BackdropSink {app,key:&RefCell::new(tick::BackdropKey::default()),inflight:&Cell::new(false),rebuilds:&Cell::new(0)};
        crate::render_upload::step_upload_drain(c,len,0,&self.epoch,Gamut::Srgb,self.sampling.load(Ordering::Relaxed),&up.done,&self.fast.cache,&Cell::new(512<<20),
            &Cell::new(0),&self.fast_gen,&self.gamuts,&self.fast.uploading,&self.fast.failed,&self.detail.failed,
            &Cell::new((0,len-1)),100,false,&self.fast.hover_pin,&self.l2,true,0,None,1,&self.detail.cache,&self.detail.order,
            512<<20,&Cell::new(0),&Cell::new(false),&self.detail.uploading,&RefCell::new(support::DetailPace::default()),Instant::now(),
            &off,&zero,&zero,&RefCell::new(Vec::new()),&RefCell::new(None),512<<20,&self.rot,&self.film,&backdrop,
            support::PublishGate::Full,&self.parked,&AtomicI64::new(-1),(8192,1.0));
        crate::render_display::step_display(app,&self.fast.camera,c,0,&self.shots,&RefCell::new(false),&self.detail.cache,&self.fast.cache,&self.shown,
            &self.dims,&self.standin,&self.count,&self.film.thumbs,&self.fast.failed,&self.detail.failed, (false, false),&RefCell::new(HashSet::new()),
            &Cell::new(None),false,&self.rot,&self.epoch,&RefCell::new(None),|_, _| None);
    }
    fn run(&mut self, app: &ui::MainWindow, up: &Upload, view: &mut RollView, root: &Path) -> (Instant,Instant,usize) {
        assert!(self.fast.cache.borrow().is_empty() && self.film.thumbs.borrow().is_empty() && self.detail.cache.borrow().is_empty());
        let start=self.request_preview(self.target, false);
        let mut ticks=0; let mut next=start;
        loop {
            let kept=view.folder(); view.frame(app,library_folder(Some(root),true,kept.as_deref(),None));
            self.tick(app,up); ticks+=1;
            if *self.shown.borrow()==Some((self.target,false,0)) && !self.standin.get() && app.get_photo_ready() {
                let end=Instant::now();
                assert!(self.dims.borrow().0>0 && app.get_photo().size().width>0,"actual texture published");
                assert!(self.result.recv_timeout(Duration::from_secs(10)).unwrap(),"real worker sent a frame");
                return (start,end,ticks);
            }
            assert!(start.elapsed()<Duration::from_secs(30),"foreground publication deadline");
            next+=Duration::from_millis(16);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }
}
impl Drop for Foreground {
    fn drop(&mut self) { self.request.take(); if let Some(worker)=self.worker.take() { worker.join().unwrap(); } }
}

struct Heads {
    started: AtomicUsize, completed: AtomicUsize, active: AtomicUsize, release: AtomicBool, gate:(Mutex<()>,Condvar),
    reads: Mutex<Vec<(Instant,Instant)>>,
}
impl Heads { fn open(&self) {self.release.store(true,Ordering::Release);self.gate.1.notify_all();} }
struct Release(Arc<Heads>);
impl Drop for Release {fn drop(&mut self){self.0.open();}}
fn read_overlap(heads: &Heads, start: Instant, end: Instant) -> (usize,f64) {
    let mut intervals:Vec<_>=heads.reads.lock().unwrap().iter().filter_map(|&(a,b)| {
        (a<end && b>start).then_some((a.max(start),b.min(end)))
    }).collect();
    let count=intervals.len(); intervals.sort_unstable_by_key(|p|p.0);
    let mut covered=Duration::ZERO; let mut last=start;
    for (a,b) in intervals {if b>last {covered+=b.duration_since(a.max(last));last=b;}}
    (count,covered.as_secs_f64()*1000.0)
}

fn run(n: usize) {
    support::init_writer();
    let tree=super::measurements::files(n);
    // A separate owned child on the SAME SSD keeps the prescribed tree's folder count exact.
    let photo_files=super::measurements::Files(tree.0.with_file_name(format!("foreground-{}-{n}",std::process::id())));
    std::fs::create_dir(&photo_files.0).unwrap(); let photo_dir=&photo_files.0;
    let (w,h)=(6000u32,4000u32); let mut seed=0x31415926u32;
    let rgb:Vec<u8>=(0..w as usize*h as usize*3).map(|_| {seed^=seed<<13;seed^=seed>>17;seed^=seed<<5;(seed>>24) as u8}).collect();
    let jpg=falcon_decode::encode_jpeg_rgb(&rgb,w,h,90).unwrap(); drop(rgb);
    for name in ["photo0.jpg","photo1.jpg"] {std::fs::write(photo_dir.join(name),&jpg).unwrap();}
    println!("MEASURE41B fixture photos={n} source=6000x4000 source_bytes={} fast_bucket=2048 fast_super=false app_cache=cold OS_cache=warm_unpurged cadence_ms=16",jpg.len()); drop(jpg);
    let shots=falcon_decode::scan_folder(photo_dir).unwrap(); assert_eq!(shots.len(),2);
    let gpu=device().expect("headless adapter required"); let up=Upload::new(&gpu);
    let app=boot(1280.0,800.0); app.set_roll_tile_w(CellSize::MEDIUM.width as f32); app.set_zoom(1.0);
    crate::prep_priority::PREP.configure(true);
    let mut results=Vec::new();
    for pair in 0..8 {
        let heads=Arc::new(Heads {started:AtomicUsize::new(0),completed:AtomicUsize::new(0),active:AtomicUsize::new(0),release:AtomicBool::new(false),
            gate:(Mutex::new(()),Condvar::new()),reads:Mutex::new(Vec::with_capacity(n))});
        let _release=Release(heads.clone()); let read=heads.clone();
        let gear=Gear {upload:up.door(),colour:Box::new(||(Gamut::Srgb,0)),wake:Arc::new(||{}),stops:Some(up.stops.clone()),
            service:Arc::new(move |drive,gamut,key| {let read=read.clone();ThumbService::measured_heads(drive.scheduler(),gamut,key,Arc::new(move |path,role| {
                let index=read.started.fetch_add(1,Ordering::SeqCst);
                if index>=1024 && !read.release.load(Ordering::Acquire) {
                    let (_guard,timeout)=read.gate.1.wait_timeout_while(read.gate.0.lock().unwrap(),Duration::from_secs(180),|_|!read.release.load(Ordering::Acquire)).unwrap();
                    assert!(!timeout.timed_out(),"initial mount gate");
                }
                read.active.fetch_add(1,Ordering::SeqCst);
                let start=Instant::now(); let facts=falcon_decode::head::read_file_facts(path,role); let end=Instant::now();
                read.active.fetch_sub(1,Ordering::SeqCst);
                read.reads.lock().unwrap().push((start,end)); read.completed.fetch_add(1,Ordering::SeqCst); facts
            }))})};
        let mut view=RollView::with(&app,Box::new(|root,width,size|RollModel::start_cached(Arc::new(DiskLister),root,app_walk_config(),width,size)),Some(gear));
        library(&app,true);
        wait("complete generated walk",|| {view.frame(&app,Some(&tree.0));view.snapshot().is_some_and(|s|s.progress==Progress::Finished && s.order.photos.len()==n)});
        view.frame(&app,Some(&tree.0));flush();
        assert_eq!(view.snapshot().unwrap().folders.len(),if n==45_000 {82}else{2000});
        wait("sharp Library tiles",|| {view.frame(&app,Some(&tree.0));view.render(&app,Some((&gpu.0,&gpu.1,&gpu.2)));let s=states(&view);!s.is_empty() && s.iter().all(|&v|v==2)});
        library(&app,false);view.frame(&app,Some(&tree.0));
        assert!(!app.get_library_mounted());
        // Publish an actual current photo before measuring a NEXT photo, outside the timed interval.
        let target=pair%2; let mut first=Foreground::new(&shots,1-target);
        first.run(&app,&up,&mut view,&tree.0);drop(first);
        let mut foreground=Foreground::new(&shots,target);
        let released_at=heads.completed.load(Ordering::SeqCst);assert!(released_at<n);
        heads.open();
        // Admission waits for observed real reading, not the release flag. No reader is delayed.
        wait("quiet head calls active",||heads.completed.load(Ordering::SeqCst)>=released_at+512 && heads.active.load(Ordering::SeqCst)>0);
        let before=heads.completed.load(Ordering::SeqCst);
        let (start,end,ticks)=foreground.run(&app,&up,&mut view,&tree.0);
        let after=heads.completed.load(Ordering::SeqCst); let dims=*foreground.dims.borrow();drop(foreground);
        wait("all quiet reads returned",||heads.completed.load(Ordering::SeqCst)==n);
        let capture=view.session.as_ref().unwrap().model.drive.as_ref().unwrap().capture().unwrap().clone();
        wait("all quiet heads captured",||capture.status().1==0);
        let (overlap,covered)=read_overlap(&heads,start,end);
        assert!(overlap>0,"ON needs real head-read overlap, not merely an enabled flag (before={before}, after={after})");
        let on=end.duration_since(start).as_secs_f64()*1000.0;
        println!("MEASURE41B sample photos={n} pair={pair} state=running target={target} ms={on:.6} ticks={ticks} decoded={}x{} heads_before={before} heads_after={after} overlap_reads={overlap} overlap_union_ms={covered:.6}",dims.0,dims.1);
        // Both fixtures are wholly assigned to a root cache above MAKE. Await its real receipt,
        // then the FIFO barrier, so OFF cannot include the read-pass-end write/acknowledgement.
        wait("quiet cache batch acknowledged",||capture.status()==(true,0,0,false));
        support::writer_barrier(Duration::from_secs(10));
        // Same retained roll, naturally completed pass. All foreground caches are newly constructed.
        let mut foreground=Foreground::new(&shots,1-target);
        let (start,end,ticks)=foreground.run(&app,&up,&mut view,&tree.0);drop(foreground);
        let (off_overlap,_)=read_overlap(&heads,start,end);assert_eq!(off_overlap,0);
        let off=end.duration_since(start).as_secs_f64()*1000.0;
        println!("MEASURE41B sample photos={n} pair={pair} state=complete target={} ms={off:.6} ticks={ticks} overlap_reads=0 cache_acknowledged=true",1-target);
        results.push((on,off));
        let folders:Vec<_>=view.snapshot().unwrap().folders.values().map(|node|node.path.clone()).collect();
        view.frame(&app,None);drop(view);
        wait("picture worker retired",||up.stops.lock().unwrap().iter().all(|s|s.ended()));
        wait("cache retired before next fresh pass",||capture.status()==(false,0,0,false));
        // Only this test's generated cache files. Otherwise reopening would correctly skip the quiet pass.
        for folder in folders {assert!(folder.starts_with(&tree.0));let cache=folder.join("falcon.cache");
            match std::fs::remove_file(&cache) {Ok(())=>{},Err(e) if e.kind()==io::ErrorKind::NotFound=>{},Err(e)=>panic!("fixture cache: {e}")}}
    }
    for (state,mut values) in [("running",results.iter().map(|p|p.0).collect::<Vec<_>>()),("complete",results.iter().map(|p|p.1).collect())] {
        values.sort_by(f64::total_cmp);
        println!("MEASURE41B summary photos={n} state={state} samples={} min_ms={:.6} median_ms={:.6} max_ms={:.6}",values.len(),values[0],(values[3]+values[4])/2.0,values[7]);
    }
    app.set_photo(slint::Image::default());drop(up);
    crate::prep_priority::PREP.configure(false);
    println!("MEASURE41B complete photos={n}");
}

#[test]
#[ignore="prescribed real SSD next-photo stage-publication measurement"]
fn kept_roll_45000_next_photo_latency() {run(45_000);}
#[test]
#[ignore="prescribed real SSD next-photo stage-publication measurement"]
fn kept_roll_300000_next_photo_latency() {run(300_000);}
