//! Close reads the ordinary review index, independently of which roll frame is on screen.
use super::{Command, CountState, ReviewFilter, RollModel, RollSnapshot};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseRotations {
    /// No sufficiently current publication is available yet.
    Checking,
    Counted {
        pending_photos: usize,
        state: CountState,
        unavailable_folders: usize,
    },
}

impl CloseRotations {
    #[cfg_attr(not(test), expect(dead_code, reason = "no caller: the close reminds on a KNOWN count above zero and waits for `Checking` itself (`library_rotations::close_count`); reminding on every uncertain count would remind on every close while a folder's review data cannot be read (risk R5)"))]
    pub(crate) fn needs_reminder(self) -> bool {
        !matches!(
            self,
            Self::Counted {
                pending_photos: 0,
                state: CountState::Exact,
                ..
            }
        )
    }

    pub(super) fn from_snapshot(snapshot: &RollSnapshot) -> Self {
        Self::Counted {
            pending_photos: snapshot.review_list.len(ReviewFilter::Rotated, None),
            state: snapshot.review_counts.state,
            unavailable_folders: snapshot.review_counts.not_counted.len(),
        }
    }
}

/// Count relevant work before queuing it, then retire it after the worker's publication.
/// The close path never mistakes the last exact zero for an answer to a newly queued turn.
#[derive(Default)]
pub(super) struct CountWork(AtomicUsize);

impl CountWork {
    pub(super) fn send(&self, sender: &mpsc::Sender<Command>, command: Command) {
        if Self::affects(&command) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        // On disconnect, leave the count uncertain for a session whose worker stopped.
        let _ = sender.send(command);
    }

    pub(super) fn affects(command: &Command) -> bool {
        match command {
            Command::Install(_)
            | Command::Adopt(_)
            | Command::Members(_)
            | Command::ReviewPage(_)
            | Command::ManagerTurn(..)
            | Command::BeforeWalk(_)
            | Command::ManagerTurns(..)
            | Command::Filter(_)
            | Command::Progress(_) => true,
            Command::LocalReview(edit) => edit.mask & super::REVIEW_TURNS != 0,
            _ => false,
        }
    }

    pub(super) fn published(&self, commands: usize) {
        if commands != 0 {
            self.0.fetch_sub(commands, Ordering::Release);
        }
    }

    fn pending(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }
}

impl RollModel {
    /// Use the newest worker evidence, including while the Library's picture is parked.
    /// Never wait for worker publication, the folder walk, local review reads or a save.
    pub(crate) fn close_rotations(&self) -> CloseRotations {
        self.close_snapshot().as_deref().map_or(CloseRotations::Checking, CloseRotations::from_snapshot)
    }

    /// How many folders hold the photos [`RollModel::close_rotations`] counts, read from the same publication
    /// (`None`: no current answer). The close reminder's words name them when they are two or more (the owner's pick
    /// of 24 November 2026, `library_rotations.rs`).
    pub(crate) fn close_rotation_folders(&self) -> Option<usize> {
        let snapshot = self.close_snapshot()?;
        let photos = snapshot.review_list.len(ReviewFilter::Rotated, None);
        let folders: std::collections::HashSet<u32> = snapshot.review_window(ReviewFilter::Rotated, None, 0..photos)
            .iter().filter_map(|row| snapshot.order.photos.get(row.rank).map(|key| key.folder)).collect();
        Some(folders.len())
    }

    /// The publication a close reads: none while count work is queued or the worker holds its slot.
    fn close_snapshot(&self) -> Option<std::sync::Arc<RollSnapshot>> {
        if self.commands.is_none() || self.close_count_work.pending() {
            return None;
        }
        let latest = self.latest.try_lock().ok()?;
        latest.pending.clone().or_else(|| self.current.clone())
    }
}
