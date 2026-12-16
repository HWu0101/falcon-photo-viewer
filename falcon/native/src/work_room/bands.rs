//! A versioned group of already requested TIFF reductions. One of the
//! original workers reads. Everyone else stays in their ordinary queue,
//! with no worker, grant or lock held while the source is being expanded.
use super::*;
use falcon_decode::admission::{self, TiffJob, TiffPass, TiffSize};
use std::sync::atomic::AtomicU64;

pub(super) struct Binding {
    group: Arc<Group>,
    size: Arc<TiffSize>,
    upgrade: Option<Arc<TiffSize>>,
    // Only a Library pair spanning directories subscribes to two groups.
    second: Option<Arc<Group>>,
}

struct Member {
    node: Weak<Node>,
    size: Weak<TiffSize>,
    upgrade: Option<Weak<TiffSize>>,
}

impl Member {
    fn sizes(&self) -> impl Iterator<Item = Arc<TiffSize>> {
        self.size.upgrade().into_iter().chain(self.upgrade.as_ref().and_then(Weak::upgrade))
    }
}

#[derive(Default)]
struct Members {
    sealed: bool,
    jobs: Vec<Member>,
}
struct Group {
    path: PathBuf,
    stamp: Stamp,
    directory: u64,
    facts: Arc<HeadFacts>,
    members: Mutex<Members>,
    started: AtomicBool,
    finished: AtomicBool,
    peak: AtomicU64,
    work: AtomicU64,
    heavy: AtomicBool,
    ordinary_limit: AtomicU64,
    account: Weak<Account>,
}

impl Group {
    fn members(&self) -> std::sync::MutexGuard<'_, Members> {
        self.members.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn rank(&self) -> u8 {
        self.members()
            .jobs
            .iter()
            .filter_map(|m| m.node.upgrade())
            .filter(|m| !m.stop.load(Ordering::Acquire))
            .map(|m| m.priority.load(Ordering::Relaxed))
            .min()
            .unwrap_or(Priority::Ahead as u8)
    }

    fn attach(
        &self,
        node: &Arc<Node>,
        size: &Arc<TiffSize>,
        upgrade: Option<&Arc<TiffSize>>,
        facts: &HeadFacts,
    ) -> bool {
        let mut members = self.members();
        if members.sealed || self.finished.load(Ordering::Acquire) {
            return false;
        }
        members.jobs.retain(|m| m.node.strong_count() != 0);
        members.jobs.push(Member {
            node: Arc::downgrade(node),
            size: Arc::downgrade(size),
            upgrade: upgrade.map(Arc::downgrade),
        });
        if members.jobs.len() > 1 {
            let longs: Vec<_> = members
                .jobs
                .iter()
                .filter(|m| m.node.upgrade().is_some_and(|j| !j.stop.load(Ordering::Acquire)))
                .flat_map(Member::sizes)
                .map(|s| s.long)
                .collect();
            let cost = admission::tiff_cost(facts, self.stamp.0, &longs).unwrap_or(Cost::UNKNOWN);
            self.peak.store(cost.peak, Ordering::Relaxed);
            self.work.store(cost.work, Ordering::Relaxed);
        }
        true
    }
}

impl TiffPass for Group {
    fn sizes(&self, seal: bool) -> Vec<Arc<TiffSize>> {
        let mut members = self.members();
        if self.finished.load(Ordering::Acquire) {
            return Vec::new();
        }
        members.sealed |= seal;
        members.jobs.iter().filter(|m| m.node.strong_count() != 0).flat_map(Member::sizes).collect()
    }
    fn charged(&self, bytes: u64) {
        self.peak.store(bytes, Ordering::Release);
    }
    fn finished(&self) {
        if self.finished.swap(true, Ordering::AcqRel) {
            return;
        }
        // Never wake a queue under either the membership or scheduling lock.
        if let Some(account) = self.account.upgrade() {
            let waiters = std::mem::take(&mut account.lock().waiters);
            for wake in waiters.into_values() {
                wake();
            }
        }
    }
}

impl Binding {
    fn groups(&self) -> impl Iterator<Item = &Arc<Group>> {
        std::iter::once(&self.group).chain(self.second.as_ref())
    }
    fn pending(&self) -> impl Iterator<Item = &Arc<Group>> {
        self.groups().filter(|g| !g.finished.load(Ordering::Acquire))
    }
    pub(super) fn live(&self) -> bool {
        self.pending().next().is_some()
    }
    pub(super) fn active(&self) -> bool {
        self.pending().any(|g| g.started.load(Ordering::Acquire))
    }
    pub(super) fn rank(&self) -> u8 {
        self.pending().map(|g| g.rank()).min().unwrap_or(Priority::Ahead as u8)
    }
    pub(super) fn cost(&self) -> Cost {
        self.pending().fold(Cost { peak: 0, work: 0 }, |total, g| Cost {
            peak: total.peak.max(g.peak.load(Ordering::Acquire)),
            work: total.work.saturating_add(g.work.load(Ordering::Relaxed)),
        })
    }
    pub(super) fn ready(&self) -> bool {
        !self.live() && self.size.ready() && self.upgrade.as_ref().is_none_or(|s| s.ready())
    }
    pub(super) fn same(&self, other: &Self) -> bool {
        self.pending().any(|g| other.pending().any(|h| Arc::ptr_eq(g, h)))
    }
    pub(super) fn heavy(&self) -> bool {
        self.pending().any(|g| {
            g.heavy.load(Ordering::Acquire)
                || g.peak.load(Ordering::Acquire) > g.ordinary_limit.load(Ordering::Relaxed)
        })
    }
    pub(super) fn start(&self, heavy: bool, ordinary_limit: u64) {
        // The scheduler lock covers both claims. Nobody waits for another worker while holding one.
        for g in self.pending() {
            g.ordinary_limit.store(ordinary_limit, Ordering::Relaxed);
            g.heavy.store(heavy, Ordering::Release);
            g.started.store(true, Ordering::Release);
        }
    }
    pub(super) fn finish(&self) {
        for g in self.groups() {
            g.finished();
        }
    }
    pub(super) fn job(&self) -> TiffJob {
        TiffJob {
            facts: self.group.facts.clone(),
            size: self.size.clone(),
            upgrade: self.upgrade.clone(),
            pass: self.group.clone(),
            upgrade_pass: self.second.as_ref().map(|g| g.clone() as Arc<dyn TiffPass>),
            stamp: self.group.stamp,
        }
    }
}

impl Request {
    pub(crate) fn sharing_bands(&self) -> bool {
        self.0.group().is_some_and(Binding::active)
    }
    pub(crate) fn tiff_job(&self) -> Option<TiffJob> {
        self.0
            .band
            .get()
            .filter(|b| b.live() || b.size.ready() || b.upgrade.as_ref().is_some_and(|s| s.ready()))
            .map(Binding::job)
    }
    pub(crate) fn register(&self, plan: &Plan) {
        let (Some((facts, target)), Some(stamp)) = (&plan.tiff, plan.stamp) else { return };
        let size = TiffSize::new(if target.keep { crate::THUMB_DIM } else { target.long }, self.stop());
        let upgrade = target.keep.then(|| TiffSize::new(target.long, self.stop()));
        let keep = target.keep;
        let book = self.1.lock();
        let join = |size: &Arc<TiffSize>, paired: Option<&Arc<TiffSize>>, target: Target| {
            let directory = target.tiff_directory(facts);
            for node in book.jobs.iter().filter_map(Weak::upgrade) {
                let Some(other) = node.band.get() else { continue };
                for group in other.groups() {
                    if group.path == plan.path
                        && group.stamp == stamp
                        && group.directory == directory
                        && group.attach(&self.0, size, paired, facts)
                    {
                        return group.clone();
                    }
                }
            }
            let cost = if target.keep == keep { plan.cost } else { target.cost(facts, stamp.0) };
            let group = Arc::new(Group {
                path: plan.path.clone(),
                stamp,
                directory,
                facts: facts.clone(),
                members: Mutex::default(),
                started: AtomicBool::new(false),
                finished: AtomicBool::new(false),
                peak: AtomicU64::new(cost.peak),
                work: AtomicU64::new(cost.work),
                heavy: AtomicBool::new(false),
                ordinary_limit: AtomicU64::new(u64::MAX),
                account: Arc::downgrade(&self.1),
            });
            group.attach(&self.0, size, paired, facts);
            group
        };
        let single = Target { keep: false, ..*target };
        let second = upgrade
            .as_ref()
            .filter(|_| target.tiff_directory(facts) != single.tiff_directory(facts))
            .map(|s| join(s, None, single));
        let group = if second.is_some() {
            join(&size, None, Target::thumbnail(crate::THUMB_DIM))
        } else {
            join(&size, upgrade.as_ref(), *target)
        };
        assert!(self.0.band.set(Binding { group, size, upgrade, second }).is_ok());
    }
}
