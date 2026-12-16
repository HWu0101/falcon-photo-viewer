use super::*;
use crate::roll_measure::Memory;
use std::mem::size_of;
impl ThumbService {
    pub(crate) fn measured_heads(drive: DriveScheduler, output: Gamut, colour_key: u64, head: HeadDoor) -> Self {
        Self::with(drive, output, colour_key, head, Arc::new(falcon_decode::file_is_cloud_placeholder), Arc::new(decode), Arc::new(review_peek))
    }
    pub(crate) fn measure(&self, m: &mut Memory) {
        let (entries, _, bytes) = self.store.lock().unwrap().stats();
        m.add("thumb.session", bytes);
        m.count("kept_thumbnails", entries);
        m.add("thumb.service", size_of::<Self>()); m.map("thumb.entries", &self.entries);
        for e in self.entries.values() {
            m.add("thumb.entries", e.job.shot.name.capacity());
            for p in [&e.job.shot.raw, &e.job.shot.jpg].into_iter().flatten() { m.add("thumb.entries", p.capacity()); }
            m.near("thumb.entries", &e.job.near);
        }
        m.set("thumb.head_asked", &self.head_asked); m.map("thumb.cursors", &self.date_cursor);
        m.set("thumb.visible_reviews", &self.visible_reviews); m.map("thumb.review_asked", &self.review_asked); m.map("thumb.review_versions", &self.review_versions); m.vec("thumb.empty", &self.empty);
        self.heads.measure(m); self.placement.measure(m);
        assert!(self.date_plan.is_none(), "Folder cut has no Timeline plan");
        m.count("thumb_entries", self.entries.len()); m.count("heads_asked", self.head_asked.len());
        m.count("heads_queued", self.heads.queued());
    }
}
