use super::*;
use crate::roll_measure::Memory;
use std::mem::size_of;
fn updates(m: &mut Memory, u: &Updates) {
    m.vec("kept.facts", &u.dates); m.vec("kept.facts", &u.placements);
    m.count("pending_dates", u.dates.len());
    for f in &u.placements { m.vec("kept.facts", &f.estimates); m.vec("kept.facts", &f.month_bounds); }
}
pub(super) fn review_size(pages: &[ReviewPage], capacity: usize) -> usize {
    capacity * size_of::<ReviewPage>()
        + pages.iter().filter_map(|p| p.rows.as_ref()).map(|v| v.capacity() * size_of::<(u32,u8)>()).sum::<usize>()
}
pub(super) fn update_size(u: &Updates) -> (usize,usize) {
    let bytes = u.dates.capacity()*size_of::<(PhotoKey,crate::library_record::DateSlot,u8)>()
        + u.placements.capacity()*size_of::<crate::roll_model::PlacementFolder>()
        + u.placements.iter().map(|f| f.estimates.capacity()*size_of::<(u32,i64,bool)>() + f.month_bounds.capacity()*size_of::<(u32,i64)>()).sum::<usize>();
    (bytes,u.dates.len())
}
pub(super) fn worker(m: &mut Memory, service: &ThumbService, current: &Option<Ask>, pending: &PendingFacts, waiting: &PendingCells, inbox: &Mutex<Inbox>) {
    service.measure(m);
    if let Some(a) = current { RollSnapshot::measure(&a.snapshot,m); }
    m.add("kept.facts", size_of::<PendingFacts>() - size_of::<(usize,usize)>() - size_of::<usize>());
    m.deque("kept.facts", &pending.dates); m.deque("kept.facts", &pending.placements);
    m.count("pending_dates", pending.dates.len());
    for f in &pending.placements { m.vec("kept.facts", &f.estimates); m.vec("kept.facts", &f.month_bounds); }
    m.deque("facts.review", &pending.review_pages);
    for p in &pending.review_pages { if let Some(rows) = &p.rows { m.vec("facts.review", rows); } }
    if let Some(u) = &pending.offered { updates(m,u); }
    if let Some(pages) = &pending.offered_reviews {
        m.add("facts.review", review_size(pages, pages.capacity()));
    }
    m.add("kept.channel_facts", pending.channel.0); m.count("pending_dates", pending.channel.1);
    m.add("facts.review", pending.review_channel_bytes);
    m.map("kept.waiting_pixels", &waiting.shown);
    for lane in [&waiting.visible, &waiting.nearby] {
        m.deque("kept.waiting_pixels", lane);
        for c in lane { m.vec("kept.waiting_pixels", &c.frame.rgba); }
    }
    let inbox = lock(inbox); m.vec("kept.prepared_metadata", &inbox.ready);
    for p in &inbox.ready { m.vec("kept.prepared_metadata", &p.cells); }
    m.count("waiting_pixels", waiting.visible.len() + waiting.nearby.len()); m.count("prepared_batches", inbox.ready.len());
}
impl Picture {
    pub(crate) fn landed_ranks(&self, snapshot: &RollSnapshot) -> std::collections::BTreeSet<usize> {
        self.landed.iter().filter(|(_, cell)| self.pages[cell.tier as usize].as_ref()
            .is_some_and(|p| lock(&p.store).slots.is_current(cell.reservation)))
            .filter_map(|(key, _)| snapshot.order.ranks.get(key).copied()).collect()
    }

    /// Check capacity, independently of whether an in-flight read has published pixels.
    pub(crate) fn visible_without_a_slot(&self, snapshot: &RollSnapshot) -> usize {
        let stores: Vec<_> = self.pages.iter().flatten().map(|page| lock(&page.store)).collect();
        self.visible.clone().filter(|&rank| {
            let key = snapshot.photo_for_item(rank).expect("photo measurement viewport");
            let slot = SlotKey { folder: key.folder, row: key.row };
            !stores.iter().any(|store| store.slots.get(slot).is_some())
        }).count()
    }

    pub(crate) fn measure(&self, mut m: Memory) -> Memory {
        m.add("picture.cpu", size_of::<Self>() - size_of::<Vec<PhotoKey>>()); m.map("picture.cpu", &self.landed); m.set("picture.cpu", &self.changed_cells); m.vec("picture.cpu", &self.instances);
        self.outline.measure(&mut m);
        // Test bookkeeping is excluded from the production estimate.
        m.count("test_handed_dates", self.handed_dates.len());
        for p in self.pages.iter().flatten() {
            let store = lock(&p.store);
            m.add("gpu.pages", store.spec.bytes() as usize);
            m.count("page_slots", store.spec.capacity() as usize); m.count("resident_slots", store.slots.len());
            // SlotAllocator's private container/node overhead is excluded, not invented here.
        }
        if let Some(t) = &self.target { m.add("gpu.output", t.width() as usize * t.height() as usize * 4); }
        let (tx,rx) = mpsc::channel(); self.asks.send(Event::Measure(m,tx)).unwrap();
        rx.recv_timeout(Duration::from_secs(30)).expect("picture accounting reply")
    }
}
