//! Explicit, single-test-process measurements on the designated SSD.
use super::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask};

const SIZE: usize = 4096;

fn payload(key: PhotoKey) -> Vec<u8> {
    let mut bytes = generated_bmp(key.folder as u8, false);
    bytes.resize(SIZE, key.row as u8);
    bytes
}

fn setup(folders: usize, per_folder: usize) -> Tree {
    let mut process_mask = 0;
    let mut system_mask = 0;
    unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process_mask, &mut system_mask) }
        .expect("read this test process's CPU affinity");
    assert_eq!(
        process_mask.count_ones(),
        8,
        "run this test process on eight logical CPUs"
    );
    let parent = PathBuf::from(
        std::env::var_os("FALCON_FILE_BENCH_ROOT").expect("designated SSD scratch directory"),
    );
    assert!(parent.is_absolute() && parent.is_dir());
    let mut counts = vec![per_folder; folders + 1];
    counts[0] = 0;
    let mut tree = Tree::new(&parent, &counts, false, false);
    for &key in &tree.keys {
        fs::write(original(&tree, key), payload(key)).unwrap();
    }
    for node in Arc::make_mut(&mut tree.snapshot).folders.values_mut() {
        let shots = node.record.shots(&node.path);
        node.record = Arc::new(FolderRecord::from_shots(
            node.record.folder,
            Tags::NONE,
            &shots,
            |p| fs::metadata(p).ok().map(|m| FileFacts::of(&m)),
        ));
    }
    tree
}

fn original(t: &Tree, key: PhotoKey) -> PathBuf {
    t.folder(key.folder).join(format!("{:05}.bmp", key.row))
}

/// All assertions on completed work run after Recover, so a disagreement in the delete
/// counts does not itself leave the fixture away from home.
fn measure(t: &Tree, a: &FileActions, mode: &str) {
    let selected = t.selection(&t.keys);
    let start = Instant::now();
    let receiver = a.prepare_delete(selected).unwrap();
    let preview_submit = start.elapsed();
    let plan = receiver.recv_timeout(Duration::from_secs(90)).unwrap();
    let preview_wall = start.elapsed();
    let groups = plan.folders.len();
    let count = t.keys.len();
    assert_eq!(
        plan.folders.values().map(|v| v.bin.files).sum::<usize>(),
        count
    );
    assert!(plan.folders.values().all(|v| v.for_good.files == 0));
    let start = Instant::now();
    a.delete(plan).unwrap();
    let delete_submit = start.elapsed();
    let deleted = done(a);
    let delete_wall = start.elapsed();
    let away = t.keys.iter().filter(|&&k| !original(t, k).exists()).count();
    let stamp = deleted.stamp.expect("one Recover for the whole run");
    let start = Instant::now();
    a.recover(t.snapshot.clone(), stamp).unwrap();
    let recover_submit = start.elapsed();
    let returned = done(a);
    let recover_wall = start.elapsed();
    assert_eq!(away, count);
    assert_eq!(
        deleted.folders.values().map(|f| f.bin.files).sum::<usize>(),
        count
    );
    assert_eq!(
        returned.folders.values().map(|f| f.returned).sum::<usize>(),
        count
    );
    assert_eq!(returned.rereads_for(&t.snapshot).len(), groups);
    assert!(a.recover_offer(&t.snapshot).is_none());
    for &key in &t.keys {
        assert_eq!(fs::read(original(t, key)).unwrap(), payload(key));
    }
    println!(
        "METRIC52 mode={mode} cpus=8 photos={count} folders={groups} bytes_per_file={SIZE} preview_submit_us={} preview_us={} delete_submit_us={} delete_us={} recover_submit_us={} recover_us={}",
        preview_submit.as_micros(), preview_wall.as_micros(), delete_submit.as_micros(), delete_wall.as_micros(), recover_submit.as_micros(), recover_wall.as_micros()
    );
}

struct MeasuredBin {
    per_file: bool,
    provider_batches: AtomicU64,
    allowed: HashSet<PathBuf>,
}

impl DeleteIo for MeasuredBin {
    fn drive_asks(&self, dir: &Path) -> bool {
        support::delete_asks_at_open(dir)
    }

    fn recycle_each(
        &self,
        paths: &[PathBuf],
        verify: &(dyn Fn(&Path) -> bool + Sync),
        record: &mut dyn FnMut(PathBuf, Option<PathBuf>),
    ) {
        assert!(paths.iter().all(|p| self.allowed.contains(p)));
        let size = if self.per_file { 1 } else { paths.len().max(1) };
        for batch in paths.chunks(size) {
            self.provider_batches.fetch_add(1, Ordering::Relaxed);
            delete_disk::recycle_each(batch, verify, record);
        }
    }

    fn restore(&self, original: &Path, locator: &Path) -> RestoreStatus {
        assert!(self.allowed.contains(original));
        delete_disk::restore(original, locator)
    }
}

/// Keep a complete inventory before any shell call. A test panic or a missing product receipt
/// takes the same independent recovery path. The guard keeps the fixture if recovery fails.
struct RealRun {
    tree: Option<Tree>,
    originals: Vec<PathBuf>,
    start: i64,
    verified: bool,
}

impl RealRun {
    fn new(t: Tree) -> Self {
        let originals = t.keys.iter().map(|&key| original(&t, key)).collect();
        Self::at_originals(t, originals)
    }

    fn at_originals(t: Tree, originals: Vec<PathBuf>) -> Self {
        assert_eq!(t.keys.len(), originals.len());
        let start = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let mut run = Self {
            tree: Some(t),
            originals,
            start,
            verified: true,
        };
        assert!(
            run.in_bin().expect("read bin before starting").is_empty(),
            "generated paths must be new"
        );
        run.verified = false;
        run
    }

    fn in_bin(&self) -> Result<Vec<trash::TrashItem>, &'static str> {
        let listing =
            trash::os_limited::list().map_err(|_| "could not check the generated items")?;
        Ok(support::match_recycled_items(
            &listing,
            &self.originals,
            self.start,
        ))
    }

    fn finish(&mut self) -> Result<usize, &'static str> {
        let remaining = self.in_bin()?;
        let fallback = remaining.len();
        if !remaining.is_empty() {
            // The matcher is path-and-time gated. Apply a separate exact whitelist and occupancy
            // check before a fallback restore can touch anything.
            if remaining.iter().any(|item| {
                let dest = item.original_path();
                !self.originals.contains(&dest) || !matches!(dest.try_exists(), Ok(false))
            }) {
                return Err("could not exclusively claim the generated destination");
            }
            trash::os_limited::restore_all(remaining).map_err(|_| "fallback restore failed")?;
        }
        if !self.in_bin()?.is_empty() {
            return Err("generated bin entries remain");
        }
        let tree = self.tree.as_ref().unwrap();
        for (&key, path) in tree.keys.iter().zip(&self.originals) {
            if fs::read(path).map_err(|_| "generated original missing")?
                != payload(key)
            {
                return Err("generated contents differ after restore");
            }
        }
        self.verified = true;
        Ok(fallback)
    }
}

impl Drop for RealRun {
    fn drop(&mut self) {
        if !self.verified {
            if let Err(reason) = self.finish() {
                // Preserve this uniquely generated tree so its exact list can be recovered again.
                std::mem::forget(self.tree.take().unwrap());
                eprintln!("Generated real-bin verification incomplete: {reason}");
            }
        }
    }
}

#[test]
#[ignore = "explicit Windows real-bin timing, generated SSD files, eight logical processors"]
fn measured_real_bin_single_and_batch_restore_every_generated_file() {
    for per_file in [true, false] {
        let mut run = RealRun::new(setup(6, 4));
        let mut a = fresh();
        let io = Arc::new(MeasuredBin {
            per_file,
            provider_batches: Default::default(),
            allowed: run.originals.iter().cloned().collect(),
        });
        a.delete_io = io.clone();
        let mode = if per_file {
            "per-file-binding"
        } else {
            "per-folder-binding"
        };
        measure(run.tree.as_ref().unwrap(), &a, mode);
        let fallback = run
            .finish()
            .expect("all generated originals home; no matching bin items");
        assert_eq!(
            fallback, 0,
            "production Recover must return every generated file"
        );
        let provider_batches = io.provider_batches.load(Ordering::Relaxed);
        assert_eq!(provider_batches, if per_file { 24 } else { 6 });
        println!("METRIC52 mode={mode} provider_batches={provider_batches} restored=24 bin_residual=0");
    }
}

/// Empty has no Recover record. The guard restores the one pre-registered item from the
/// real bin and Tree deletes the verified fixture directly.
#[test]
#[ignore = "explicit Windows real-bin proof on one generated file"]
fn empty_rejected_real_bin_restores_and_cleans_the_only_generated_item() {
    let t = Tree::small(&[1], false);
    let key = t.keys[0];
    let dir = t.folder(0).to_owned();
    let rejected = dir.join("Rejected");
    fs::create_dir(&rejected).unwrap();
    let source = original(&t, key);
    let path = rejected.join(source.file_name().unwrap());
    fs::write(&source, payload(key)).unwrap();
    fs::rename(source, &path).unwrap();
    let mut run = RealRun::at_originals(t, vec![path.clone()]);
    let tree = run.tree.as_ref().unwrap();
    let mut a = fresh();
    a.delete_io = Arc::new(MeasuredBin {
        per_file: false,
        allowed: [path].into_iter().collect(),
        provider_batches: Default::default(),
    });
    let plan = a.prepare_empty_rejected(tree.publications.scope(&tree.snapshot))
        .unwrap()
        .recv_timeout(Duration::from_secs(30))
        .unwrap();
    assert_eq!((plan.folders()[&dir].bin, plan.folders()[&dir].for_good), (1, 0));
    let result = empty_tests::finish(&a, plan.after_confirmation(|_, _| true));
    let departed = (result.folders[&dir].bin, result.folders[&dir].bin_without_receipt);
    assert_eq!(run.finish().expect("exact generated item restored and bin checked"), 1);
    assert_eq!(departed, (1, 0));
}
