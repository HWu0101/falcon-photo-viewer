//! Class 2: pure placement waits for dependent batches on its own computation thread.
//! Only ThumbService submits reads, to its existing shared HeadService and drive scheduler.
use super::*;
use crate::roll_model::{Cut, PlacementFolder};
use falcon_decode::date_placement::{self, Cancelled, ListFolder};
use std::sync::atomic::AtomicBool;

const SAMPLE_PRIORITY: u64 = 2; // raised visible dates use 0/1; Tile remains the higher class

struct Batch {
    keys: Vec<PhotoKey>,
    next: usize,
    members: HashSet<PhotoKey>,
    reply: mpsc::Sender<Vec<Option<i64>>>,
}
enum Message { Batch(Batch), Finished(Vec<PlacementFolder>) }
struct Run {
    messages: mpsc::Receiver<Message>,
    batch: Option<Batch>,
    stop: Arc<AtomicBool>,
}
impl Drop for Run {
    fn drop(&mut self) { self.stop.store(true, Ordering::Release); }
}
#[derive(Default)]
pub(super) struct Placement {
    seen: HashMap<u32, usize>,
    early_scan: HashMap<u32, u32>,
    early: HashSet<PhotoKey>,
    run: Option<Run>,
    // Dates already drained may be newer than the immutable snapshot being displayed. Keeping
    // them prevents a sample from waiting on a completion that its shared tile read already sent.
    pub(super) observed: HashMap<PhotoKey, DateSlot>,
    pub(super) ready: Vec<PlacementFolder>,
}
impl Placement {
    pub(super) fn revisit_batch(&mut self) {
        if let Some(batch) = self.run.as_mut().and_then(|run| run.batch.as_mut()) {
            batch.next = 0;
        }
    }
    #[cfg(test)]
    pub(crate) fn measure(&self, m: &mut crate::roll_measure::Memory) {
        assert!(self.run.is_none(), "Folder cut does not start placement");
        m.map("thumb.placement", &self.seen); m.map("thumb.placement", &self.early_scan);
        m.set("thumb.placement", &self.early); m.map("thumb.placement", &self.observed);
        m.vec("thumb.placement", &self.ready);
        for f in &self.ready { m.vec("thumb.placement", &f.estimates); m.vec("thumb.placement", &f.month_bounds); }
    }
    #[cfg(test)]
    pub(super) fn running(&self) -> bool { self.run.is_some() }
}
impl ThumbService {
    /// New/re-saved rows in a remembered folder precede class 2, in either cut. Scanning is
    /// bounded, uses the shared head service and also accepts a tile's already completed read.
    pub(super) fn queue_remembered_changes(&mut self, snapshot: &RollSnapshot, limit: usize, queue_limit: usize) -> bool {
        let mut visited = 0;
        let mut more = false;
        for (&folder, node) in &snapshot.folders {
            if !snapshot.included_folders.contains(&folder) { continue; }
            let next = self.placement.early_scan.entry(folder).or_default();
            while (*next as usize) < node.record.len() && visited < limit {
                let key = PhotoKey { folder, row: *next };
                if node.record.unsure(*next as usize) && !node.record.picture_cloud(*next as usize) {
                    self.placement.early.insert(key);
                }
                *next += 1; visited += 1;
            }
            more |= (*next as usize) < node.record.len();
        }
        self.placement.early.retain(|key| !self.placement.observed.contains_key(key)
            && snapshot.folders[&key.folder].record.date(key.row as usize) == DateSlot::Unread);
        // Keep the current slice's date priority when no remembered change needs a read.
        if self.placement.early.is_empty() {
            if visited != 0 { self.wake.notify(); }
            return more;
        }
        self.heads.reprioritize(|key| {
            if self.entries.get(&key).is_some_and(|e| e.visible) { (ReadClass::Tile, 0) }
            else if self.placement.early.contains(&key) { (ReadClass::Date, 0) }
            else { (ReadClass::Rest, u64::MAX) }
        });
        let mut asked = 0;
        for &key in &self.placement.early {
            if asked >= limit || self.heads.queued() >= queue_limit { break; }
            if self.head_asked.insert(key) {
                let node = &snapshot.folders[&key.folder];
                let tile = self.entries.get(&key).is_some_and(|e| e.visible);
                self.heads.request_priority(key, if tile { ReadClass::Tile } else { ReadClass::Date }, 0,
                    &node.record, &node.path, key.folder);
                asked += 1;
            }
        }
        if visited != 0 || asked != 0 { self.wake.notify(); }
        more || !self.placement.early.is_empty()
    }

    /// True holds classes 3/4 until class 2 has delivered its records. Visible Tile reads continue.
    pub(super) fn queue_placement(&mut self, snapshot: &RollSnapshot, limit: usize, queue_limit: usize) -> bool {
        if self.placement.run.is_none() && matches!(snapshot.cut, Cut::Timeline(_)) {
            let folders: Vec<_> = snapshot.folders.iter()
                .filter(|(ix, node)| snapshot.included_folders.contains(ix) && self.placement.seen.get(ix) != Some(&node.record.len()))
                .map(|(_, n)| n.clone()).collect();
            if !folders.is_empty() {
                let ids: Vec<_> = folders.iter().map(|n| (n.ix, n.record.len())).collect();
                let (tx, messages) = mpsc::channel();
                let stop = Arc::new(AtomicBool::new(false));
                let cancelled = stop.clone();
                let wake = self.wake.clone();
                let spawned = std::thread::Builder::new().name("falcon-date-placement".into()).spawn(move || {
                    let mut lists = Vec::with_capacity(folders.len());
                    let mut keys = Vec::with_capacity(folders.len());
                    for node in &folders {
                        if cancelled.load(Ordering::Acquire) { return; }
                        let mut rows: Vec<_> = (0..node.record.len()).filter(|&row|
                            !node.record.picture_cloud(row) && node.record.date(row) != DateSlot::Unavailable)
                            .map(|row| (row, node.record.name(row))).collect();
                        rows.sort_by(|a, b| crate::support::natural_name_cmp(a.1, b.1).then_with(|| a.0.cmp(&b.0)));
                        let mut lf = ListFolder { names: Vec::with_capacity(rows.len()), m: Vec::with_capacity(rows.len()),
                            known: Vec::with_capacity(rows.len()), month: date_placement::folder_month(
                                &node.path.file_name().unwrap_or(node.path.as_os_str()).to_string_lossy()) };
                        let mut mapped = Vec::with_capacity(rows.len());
                        for (row, name) in rows {
                            lf.names.push(name.to_owned());
                            lf.m.push(node.fallback[row]);
                            lf.known.push(match node.record.date(row) {
                                DateSlot::Known(t) => Some(Some(t)), DateSlot::KnownAbsent => Some(None), _ => None,
                            });
                            mapped.push(PhotoKey { folder: node.ix, row: row as u32 });
                        }
                        lists.push(lf); keys.push(mapped);
                    }
                    let mut oracle = |reqs: &[(u32, u32)]| {
                        if cancelled.load(Ordering::Acquire) { return Err(Cancelled); }
                        let (reply, receive) = mpsc::channel();
                        let keys: Vec<_> = reqs.iter().map(|&(f, i)| keys[f as usize][i as usize]).collect();
                        tx.send(Message::Batch(Batch { members: keys.iter().copied().collect(), keys, next: 0, reply })).map_err(|_| Cancelled)?;
                        wake.notify();
                        receive.recv().map_err(|_| Cancelled)
                    };
                    let Ok(out) = date_placement::place(&lists, &mut oracle) else { return; };
                    if cancelled.load(Ordering::Acquire) { return; }
                    let unsure: HashSet<_> = out.unsure.iter().copied().collect();
                    let bounded: HashSet<_> = out.month_bounded.iter().copied().collect();
                    let placed = folders.iter().enumerate().map(|(f, node)| {
                        let mut placed = PlacementFolder { folder: node.ix, ..PlacementFolder::default() };
                        for (i, key) in keys[f].iter().enumerate() {
                            let time = out.est[f][i];
                            if out.known[f][i].is_none() { placed.estimates.push((key.row, time, unsure.contains(&(f as u32, i as u32)))); }
                            if bounded.contains(&(f as u32, i as u32)) { placed.month_bounds.push((key.row, time)); }
                        }
                        placed
                    }).collect();
                    if tx.send(Message::Finished(placed)).is_ok() { wake.notify(); }
                });
                match spawned {
                    Ok(_) => {
                        self.placement.seen.extend(ids);
                        self.placement.run = Some(Run { messages, batch: None, stop });
                    }
                    Err(e) => {
                        crate::support::log_event(&format!("library: date placement worker could not start: {e}"));
                        self.placement.seen.extend(ids.iter().copied());
                        self.placement.ready.extend(ids.into_iter().map(|(folder, _)| PlacementFolder { folder, ..PlacementFolder::default() }));
                        self.wake.notify();
                    }
                }
            }
        }
        let Some(run) = &mut self.placement.run else { return !self.placement.ready.is_empty(); };
        if run.batch.is_none() {
            match run.messages.try_recv() {
                Ok(Message::Batch(batch)) => run.batch = Some(batch),
                Ok(Message::Finished(placed)) => {
                    self.placement.ready.extend(placed);
                    self.placement.run = None;
                    self.wake.notify(); // drain delivers placement before classes 3/4 resume
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.placement.run = None;
                    return false;
                }
            }
        }
        let batch = run.batch.as_mut().unwrap();
        // A view or size change may have demoted a shared prerequisite head. Restore sample
        // priority, retaining the Tile class for photos on screen.
        self.heads.reprioritize(|key| {
            if self.entries.get(&key).is_some_and(|e| e.visible) { (ReadClass::Tile, 0) }
            else if batch.members.contains(&key) { (ReadClass::Date, SAMPLE_PRIORITY) }
            else { (ReadClass::Rest, u64::MAX) }
        });
        let before = batch.next;
        let end = (batch.next + limit).min(batch.keys.len());
        while batch.next < end && self.heads.queued() < queue_limit {
            let key = batch.keys[batch.next];
            let node = &snapshot.folders[&key.folder];
            let row = key.row as usize;
            let slot = self.placement.observed.get(&key).copied().unwrap_or_else(|| node.record.date(row));
            if slot != DateSlot::Unread {
                self.placement.observed.insert(key, slot);
            } else if self.head_asked.insert(key) {
                let tile = self.entries.get(&key).is_some_and(|e| e.visible);
                self.heads.request_priority(key, if tile { ReadClass::Tile } else { ReadClass::Date },
                    if tile { 0 } else { SAMPLE_PRIORITY }, &node.record, &node.path, key.folder);
            }
            batch.next += 1;
        }
        // Some heads answer synchronously (no readable partner). One wake drains those too.
        if batch.next != before { self.wake.notify(); }
        if batch.next == batch.keys.len() && batch.keys.iter().all(|key| self.placement.observed.contains_key(key)) {
            let answers = batch.keys.iter().map(|key| match self.placement.observed[key] {
                DateSlot::Known(t) => Some(t), _ => None,
            }).collect();
            let batch = run.batch.take().unwrap();
            let _ = batch.reply.send(answers);
        } else if batch.next < batch.keys.len() && self.heads.queued() < queue_limit {
            self.wake.notify();
        }
        true
    }
}
