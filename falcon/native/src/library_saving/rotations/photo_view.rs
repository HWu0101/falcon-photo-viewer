use super::RotationResult;
use crate::{identity::ShotIndex, meta::PerShotMeta, support::{RotState, UndoRedo}};
use falcon_decode::Shot;
use std::{cell::RefCell, collections::{HashMap, HashSet}};

impl RotationResult {
    /// Call once for a finished Library Apply, before the photo view can draw or accept another
    /// action. Pass the photo list and index from one live snapshot, with the list lock released.
    /// The job and hand-back own the pending turns. This entry updates the written bases, source
    /// metadata and ordinary history. Invalidate the matching photo's pixel tiers in the callback.
    pub(crate) fn rebase_photo_view(
        &self,
        shots: &[Shot],
        index: &ShotIndex,
        rot: &RotState,
        meta: &PerShotMeta,
        history: &RefCell<UndoRedo>,
        mut invalidate_pixels: impl FnMut(usize),
    ) {
        if self.completed.is_empty() || shots.is_empty() {
            return;
        }
        let written: HashMap<_, _> = self.completed.iter()
            .map(|(key, base)| ((key.folder, key.name.as_ref()), *base))
            .collect();
        let mut applied_ids = HashSet::new();
        for (place, shot) in shots.iter().enumerate() {
            let Some(folder) = index.folder_at(place) else { continue };
            let Some(base) = written.get(&(folder, shot.name.as_str())) else { continue };
            if let Some(base) = base {
                rot.note_base_applied(place, *base);
            } else {
                // This format may consume part of its tag during decode. Both slots must miss.
                rot.base.borrow_mut().remove(&place);
                rot.base_raw.borrow_mut().remove(&place);
            }
            meta.orientation_written(place);
            if let Some(id) = index.id_at(place) {
                applied_ids.insert(id);
            }
            invalidate_pixels(place);
        }
        if !applied_ids.is_empty() {
            history.borrow_mut().forget_applied_turns(|_, id| applied_ids.contains(&id));
        }
    }
}
