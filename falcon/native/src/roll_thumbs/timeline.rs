//! Timeline date demand shares ThumbService's head reader, so tile reads deliver the same dates.
use super::*;
use crate::roll_model::Cut;

#[cfg(test)]
thread_local! { pub(super) static PLAN_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

pub(super) struct DatePlan {
    order: Arc<Vec<PhotoKey>>,
    cut: Cut,
    visible: Range<usize>,
    jobs: Vec<(PhotoKey, ReadClass, u64)>,
    next: usize,
    left: usize,
    right: usize,
}
impl DatePlan {
    /// Visible groups first; the quiet pass is an outward cursor, not a second whole-tree plan.
    fn next_job(&mut self) -> Option<(PhotoKey, ReadClass, u64)> {
        if let Some(&job) = self.jobs.get(self.next) { self.next += 1; return Some(job); }
        let left_distance = (self.left > 0).then(|| self.visible.start - (self.left - 1));
        let right_distance = (self.right < self.order.len()).then(|| self.right - self.visible.end + 1);
        let (rank, distance) = match (left_distance, right_distance) {
            (Some(a), Some(b)) if a <= b => { self.left -= 1; (self.left, a) }
            (Some(a), None) => { self.left -= 1; (self.left, a) }
            (_, Some(b)) => { let rank = self.right; self.right += 1; (rank, b) }
            _ => return None,
        };
        #[cfg(test)] PLAN_VISITS.with(|n| n.set(n.get()+1));
        Some((self.order[rank], ReadClass::Rest, distance as u64))
    }
}

impl ThumbService {
    /// Worker-only. The range names photo ranks (cards supply the range of their visible groups).
    /// Reading a new view promotes already queued heads rather than making a second date service.
    pub(crate) fn queue_timeline_dates(&mut self, snapshot: &RollSnapshot, visible: Range<usize>, limit: usize, queue_limit: usize) -> bool {
        let visible = snapshot.date_range(visible);
        let changed = self.date_plan.as_ref().is_none_or(|p| p.cut != snapshot.cut
            || p.visible != visible || !Arc::ptr_eq(&p.order, &snapshot.order.photos));
        if changed {
            let mut jobs = Vec::with_capacity(visible.len());
            for rank in visible.clone() {
                let key = snapshot.order.photos[rank];
                #[cfg(test)] PLAN_VISITS.with(|n| n.set(n.get()+1));
                if !snapshot.included_folders.contains(&key.folder) { continue; }
                let record = &snapshot.folders[&key.folder].record;
                let row = key.row as usize;
                if record.picture_cloud(row) || record.date(row) != DateSlot::Unread { continue; }
                jobs.push((key, ReadClass::Date, u64::from(!record.unsure(row))));
            }
            // Stable ordering keeps name/rank ties while uncertain dates go first in these groups.
            jobs.sort_by_key(|(_, _, priority)| *priority);
            self.date_plan = Some(DatePlan { order: snapshot.order.photos.clone(), cut: snapshot.cut,
                visible: visible.clone(), jobs, next: 0, left: visible.start, right: visible.end });
        }
        // A size/tier change can demote prerequisite heads even when the day range is unchanged.
        // Revisit only the bounded queued set, not the whole tree, when restoring date priorities.
        self.heads.reprioritize(|key| {
            if self.entries.get(&key).is_some_and(|e| e.visible) { return (ReadClass::Tile, 0); }
            let Some(&rank) = snapshot.order.ranks.get(&key) else { return (ReadClass::Rest, u64::MAX) };
            if visible.contains(&rank) {
                (ReadClass::Date, u64::from(!snapshot.folders[&key.folder].record.unsure(key.row as usize)))
            } else {
                let distance = if rank < visible.start { visible.start - rank }
                    else { rank.saturating_sub(visible.end) + 1 };
                (ReadClass::Rest, distance as u64)
            }
        });
        let plan = self.date_plan.as_mut().unwrap();
        let mut visited = 0;
        while visited < limit && self.heads.queued() < queue_limit {
            let Some((key, class, priority)) = plan.next_job() else { break };
            visited += 1;
            if !snapshot.included_folders.contains(&key.folder) { continue; }
            let node = &snapshot.folders[&key.folder];
            if node.record.picture_cloud(key.row as usize) || node.record.date(key.row as usize) != DateSlot::Unread || !self.head_asked.insert(key) { continue; }
            let tile = self.entries.get(&key).is_some_and(|e| e.visible);
            self.heads.request_priority(key, if tile { ReadClass::Tile } else { class }, if tile { 0 } else { priority },
                &node.record, &node.path, key.folder);
        }
        limit != 0 && self.heads.queued() < queue_limit
            && (plan.next < plan.jobs.len() || plan.left > 0 || plan.right < plan.order.len())
    }
}
