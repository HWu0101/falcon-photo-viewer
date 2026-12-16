//! Observation commands run on the model's owner; the scans are outside measured tick intervals.
use super::*;
use crate::roll_measure::Memory;
use std::mem::{size_of, size_of_val};

fn nodes(m: &mut Memory, nodes: &BTreeMap<u32,Node>) {
    m.tree("model.folder_maps", nodes);
    for n in nodes.values() {
        if m.once(&n.record) { n.record.measure(m); m.count("unique_records", 1); }
        if m.once(&n.path) { m.add("model.paths", size_of::<PathBuf>() + n.path.capacity()); }
        if m.once(&n.fallback) { m.add("model.fallback", std::mem::size_of_val(&*n.fallback)); }
        if m.once(&n.month_fallback) { m.add("model.fallback", size_of_val(&*n.month_fallback)); m.map("model.fallback", &n.month_fallback); }
    }
}
fn text(m: &mut Memory, s: &Arc<str>) { if m.once(s) { m.add("model.slice_text", s.len()); } }
fn order(m: &mut Memory, o: &RollOrder) {
    assert!(o.timeline.is_none(), "this measurement is the Folder cut");
    if m.once(&o.photos) { m.add("model.order", size_of_val(&*o.photos)); m.vec("model.order", &o.photos); }
    if m.once(&o.owners) { m.add("model.order", size_of_val(&*o.owners)); m.vec("model.order", &o.owners); }
    if m.once(&o.ranks) { m.add("model.ranks", size_of_val(&*o.ranks)); m.map("model.ranks", &o.ranks); }
    if m.once(&o.folder_slices) { m.add("model.slice_owners", size_of_val(&*o.folder_slices)); m.map("model.slice_owners", &o.folder_slices); }
    m.vec("model.slices", &o.slices);
    for s in &o.slices {
        text(m, &s.name);
        if m.once(&s.place) { m.add("model.slices", std::mem::size_of_val(&*s.place)); for s in s.place.iter() { text(m,s); } }
        if m.once(&s.parts) { m.add("model.slices", std::mem::size_of_val(&*s.parts)); for p in s.parts.iter() { text(m,&p.path); } }
        if let Some(holder) = &s.holder { text(m, holder); }
        m.vec("model.slices", &s.folders); m.vec("model.slices", &s.states);
    }
}
impl RollSnapshot {
    pub(crate) fn measure(snapshot: &Arc<Self>, m: &mut Memory) {
        if !m.once(snapshot) { return; }
        m.count("unique_snapshots", 1); m.add("model.snapshots", size_of::<Self>());
        if m.once(&snapshot.content) {
            m.add("model.snapshots", size_of::<SnapshotContent>());
            nodes(m, &snapshot.folders); order(m, &snapshot.order);
            m.set("model.included", &snapshot.included_folders);
        }
        m.add("model.layout", snapshot.layout.measure_heap());
    }
}
impl Core {
    pub(super) fn measure(&self, m: &mut Memory) {
        m.add("model.core", size_of::<Self>()); nodes(m, &self.nodes);
        m.set("model.settled", &self.settled);
        m.map("model.folder_dates", &self.folder_dates);
        if let Some(o) = &self.cached_order { order(m,o); }
        assert!(self.timeline_cache.is_none() && self.date_view.is_none());
    }
}
impl RollModel {
    pub(crate) fn measure(&self, mut m: Memory) -> Memory {
        m.add("model.handle", size_of::<Self>());
        m.map("model.review_folders", &self.review_folders);
        m.map("model.review_folders", &self.review_arrivals);
        m.deque("model.review_folders", &self.review_waiting);
        for record in self.review_arrivals.values() {
            if m.once(record) { record.measure(&mut m); m.count("unique_records", 1); }
        }
        if let Some(s) = &self.current { RollSnapshot::measure(s,&mut m); }
        if let Some(s) = &self.latest.lock().unwrap().pending { RollSnapshot::measure(s,&mut m); }
        let (tx,rx) = mpsc::channel(); self.send(Command::Measure(m,tx));
        rx.recv_timeout(Duration::from_secs(30)).expect("model accounting reply")
    }
}
