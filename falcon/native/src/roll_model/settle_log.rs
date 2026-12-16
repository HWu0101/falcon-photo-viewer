//! The diagnostic line `library: order settled after N ms (…)`: written once each time a Library roll's order stops
//! waiting for capture dates, so a timing session can read from the log how long the order took to settle
//! (`FALCON_HANDS_CLOCK` off against on). Diagnostic only: it changes nothing that is read, ordered or drawn.
//!
//! The watch runs on the model worker after each published build (`Core::build`), never per frame. With diagnostic
//! logging off it costs one flag test and forgets what it knew (`Unknown`), so a period with logging off is never
//! counted into a time. "Settled" is derived from what the build already made (its slices' `dates_settled`, the
//! walk's progress, the folder order's `initial_dates_settled`, the Timeline's `date_progress.complete`); no photo
//! is walked and nothing is read.
use super::*;
use crate::support::SortMethod;
use std::time::{Duration, Instant};

pub(super) enum SettleWatch {
    /// Logging was off at the last build: when the order last became unsettled is not known.
    Unknown,
    Settled,
    /// The order waits for dates. `since` is when it became unsettled (`None`: it was already waiting when logging
    /// came on, so it settles without a line); `reorders` is the snapshot's `date_reorders` at that moment; `order`
    /// is the cut kind and sort being waited for: picking another restarts the wait (`None` at a roll's start,
    /// before the roll's sort reaches the model: the first build's order is taken without a restart).
    Waiting { since: Option<Instant>, reorders: usize, order: Option<(bool, PhotoSort)> },
}

impl SettleWatch {
    /// A roll starts unsettled: its clock starts when the model does.
    pub(super) fn at_roll_start(logging: bool) -> Self {
        if logging { Self::Waiting { since: Some(Instant::now()), reorders: 0, order: None } } else { Self::Unknown }
    }
}

impl Core {
    #[cfg(not(test))]
    pub(super) fn settle_logging(&self) -> bool { crate::support::diagnostic_logging_enabled() }
    /// Tests turn the watch on by giving the model a place for its lines.
    #[cfg(test)]
    pub(super) fn settle_logging(&self) -> bool { self.settle_lines.is_some() }

    /// The cut kind (true for Folder) and the sort the shown order uses.
    fn settle_order(&self) -> (bool, PhotoSort) {
        match self.cut {
            Cut::Folder => (true, self.folder_sort),
            Cut::Timeline(_) => (false, self.timeline_sort),
        }
    }

    /// `None` when the shown order never waits for a date (a Folder order by name with folders by name, a Timeline
    /// by file date); otherwise whether every date it waits for is in and the walk has ended.
    fn date_order_settled(&self, shown: &RollSnapshot) -> Option<bool> {
        let walked = matches!(self.progress, Progress::Finished | Progress::StoppedNotAnswering);
        match self.cut {
            Cut::Folder => {
                let photo_dates = self.folder_sort.0 == SortMethod::Taken;
                let folder_dates = self.folder_order.uses_capture(self.folder_sort.0);
                if !photo_dates && !folder_dates { return None; }
                Some(walked
                    && (!photo_dates || shown.order.slices.iter().all(|slice| slice.dates_settled))
                    && (!folder_dates || (self.initial_dates_settled && self.adopted_dates.all_settled())))
            }
            Cut::Timeline(_) => (self.timeline_sort.0 == SortMethod::Taken).then_some(walked && shown.date_progress.complete),
        }
    }

    /// Called once per published build on the model worker.
    pub(super) fn watch_settling(&mut self, shown: &RollSnapshot) {
        if !self.settle_logging() {
            self.settle_watch = SettleWatch::Unknown;
            return;
        }
        let order = self.settle_order();
        let Some(settled) = self.date_order_settled(shown) else {
            self.settle_watch = SettleWatch::Settled;
            return;
        };
        let restart = SettleWatch::Waiting { since: Some(Instant::now()), reorders: shown.date_reorders, order: Some(order) };
        match (&mut self.settle_watch, settled) {
            (SettleWatch::Waiting { order: waited, .. }, _) if waited.is_some_and(|waited| waited != order) => {
                // Another sort or cut was picked while waiting: the new order became unsettled now.
                self.settle_watch = if settled { SettleWatch::Settled } else { restart };
            }
            (SettleWatch::Waiting { since, reorders, .. }, true) => {
                if let Some((since, before)) = since.map(|since| (since, *reorders)) {
                    let line = self.settled_line(shown, since.elapsed(), shown.date_reorders.saturating_sub(before));
                    self.say_settled(line);
                }
                self.settle_watch = SettleWatch::Settled;
            }
            (SettleWatch::Unknown, true) => self.settle_watch = SettleWatch::Settled,
            (SettleWatch::Settled, false) => self.settle_watch = restart,
            (SettleWatch::Unknown, false) => {
                self.settle_watch = SettleWatch::Waiting { since: None, reorders: shown.date_reorders, order: Some(order) };
            }
            (SettleWatch::Waiting { order: waited, .. }, false) => *waited = Some(order),
            (SettleWatch::Settled, true) => {}
        }
    }

    fn settled_line(&self, shown: &RollSnapshot, waited: Duration, reorders: usize) -> String {
        let (folder_cut, (method, descending)) = self.settle_order();
        let method = match method {
            SortMethod::Name => "name", SortMethod::Taken => "taken", SortMethod::Modified => "modified",
            SortMethod::Created => "created", SortMethod::Size => "size", SortMethod::Kind => "kind",
            SortMethod::Rating => "rating",
        };
        let folders = shown.folders.iter()
            .filter(|(ix, node)| shown.included_folders.contains(ix) && node.record.len() > 0).count();
        format!("library: order settled after {} ms (cut={} sort={method}-{} folders={folders} photos={} reorders={reorders} hands_clock={})",
            waited.as_millis(), if folder_cut { "folder" } else { "timeline" }, if descending { "desc" } else { "asc" },
            shown.order.photos.len(), if crate::hands_clock::enabled() { "on" } else { "off" })
    }

    fn say_settled(&mut self, line: String) {
        #[cfg(test)]
        if let Some(lines) = &mut self.settle_lines { lines.push(line); return; }
        crate::support::log_event(&line);
    }
}
