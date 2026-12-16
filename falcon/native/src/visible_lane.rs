//! The threads for on-screen thumbnails of finished pictures (`spawn_fixed_thumb_pool`): PLAIN threads that take whole
//! jobs from one queue, in the order they were asked.
//!
//! WHAT IT TAKES ([`takes`]): every finished picture on screen, a JPEG, PNG, TIFF, HEIC or any other (27 November 2026,
//! the owner on the PNG thumbnail report: "build 1, 2 and 3"; way 1: "let PNG tiles on screen use the same number of
//! cores as JPEG tiles on screen"). Until then only a JPEG was taken, and a screen of PNG tiles waited on the four
//! ordinary workers. A picture that decodes whole first asks the pixel budget for room (`thumb_budget.rs`), so many
//! large decodes are never held at once. A RAW-only photo's thumbnail never enters this lane: the worker that took it (an ordinary one, or the fixed
//! pool's visible-only worker for an on-screen tile) runs it itself within a decode slot.
//!
//! WHY PLAIN THREADS AND NOT A rayon POOL (26 November 2026, the Library's tiles that never arrived on a USB disk).
//! The lane was a rayon pool with one `spawn_fifo` per thumbnail. A thumbnail job holds its photo's lock
//! (`shared_thumb::Sources::get_with`) across the read, and the read's JPEG decode waits for its own sub-tasks
//! (`jpeg-decoder`, `rayon::in_place_scope`). A rayon worker that waits does not sleep: it runs another job of its
//! pool ON THE SAME STACK. Here that was the next thumbnail job, which asked for a photo's lock held further down
//! the same stack, or by a worker stuck the same way, and waited for ever. The lock was then held for good, and
//! everything that asked for that photo afterwards waited with it: the ordinary thumbnail workers, and the Library's
//! reader threads, which on a USB disk are two, so no tile arrived any more. Slow reads make it likely (requests
//! pile up in the pool's queue); no background step is needed.
//!
//! On a plain thread a job is never started inside another job: the decoder's sub-tasks go to the global rayon
//! pool, as they do for every other on-screen thumbnail and for the Library's readers, and this thread sleeps until
//! they are done. `shared_thumb::Sources::get_with` holds the other half of the rule (a rayon worker never waits for
//! a photo's lock).
use std::sync::{mpsc, Arc, Condvar, Mutex};

/// Whether the lane takes the thumbnail of this photo when its tile is on screen: every finished picture (the module's
/// top).
pub(crate) fn takes(shot: &falcon_decode::Shot) -> bool {
    shot.has_jpg
}

/// Where an on-screen thumbnail job goes, from the fixed pool worker that took it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// This round's lane, at rest: waits for a slot within the speed setting's width ([`Lane::spawn_within`]), unless
    /// the person starts moving first.
    Lane,
    /// The lane as it was before the PNG round, while the person moves the photo view: a JPEG, only if the lane has
    /// room within the speed setting's width less the ordinary workers ([`Lane::try_spawn_within`]); else the worker.
    LaneIfRoom,
    /// The ordinary worker runs it itself (below normal unless it is on screen).
    Worker,
}

/// The route of a job (`thumb_width::set_moving`): while the person moves, as before the PNG round (only an
/// on-screen JPEG may go to the lane); at rest, every on-screen finished picture ([`takes`]).
pub(crate) fn route(moving: bool, explicit: bool, shot: &falcon_decode::Shot) -> Route {
    match (explicit, moving) {
        (false, _) => Route::Worker,
        (true, true) if shot.has_jpg && shot.kind == falcon_decode::SrcKind::Jpeg => Route::LaneIfRoom,
        (true, false) if takes(shot) => Route::Lane,
        _ => Route::Worker,
    }
}

/// Places an on-screen job from the worker that took it (`spawn_fixed_thumb_pool`): `route_now(moving())`
/// says where. To the lane at rest, waiting for a slot within `width()`; when the person starts moving while it waits
/// (`thumb_width::set_moving` wakes the gate through [`Lane::wake`]) the job is placed again as a moving one. While
/// moving, a JPEG goes to the lane only if it has room within `width()` less `before` (the ordinary workers' width
/// before the PNG round). Returns the job when the worker is to run it itself (in a seat of the width,
/// `thumb_width::Seats::try_work_for`).
pub(crate) fn place<F: FnOnce() + Send + 'static>(
    lane: &Lane, moving: impl Fn() -> bool, route_now: impl Fn(bool) -> Route, width: impl Fn() -> usize,
    before: usize, job: F,
) -> Option<F> {
    let mut job = job;
    loop {
        match route_now(moving()) {
            Route::Lane => match lane.spawn_within(&width, &moving, job) {
                Ok(()) => return None,
                Err(back) => job = back,
            },
            Route::LaneIfRoom => return lane.try_spawn_within(width().saturating_sub(before), job).err(),
            Route::Worker => return Some(job),
        }
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// A queue of whole jobs and the plain threads that run them, first asked first. The threads end when the lane is
/// dropped.
pub(crate) struct Lane {
    jobs: mpsc::Sender<Job>,
    /// The jobs queued or running ([`Lane::spawn_within`]).
    busy: Arc<(Mutex<usize>, Condvar)>,
}

/// Gives a job's slot back when the job ends, a panic included.
struct Slot(Arc<(Mutex<usize>, Condvar)>);
impl Drop for Slot {
    fn drop(&mut self) {
        *self.0 .0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0 .1.notify_all();
    }
}

impl Lane {
    /// `threads` plain threads (at least one) named `<name>-<n>`.
    pub(crate) fn start(threads: usize, name: &str) -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let queue = Arc::new(Mutex::new(queue));
        for n in 0..threads.max(1) {
            let queue = queue.clone();
            std::thread::Builder::new().name(format!("{name}-{n}")).spawn(move || loop {
                // The lock is held for the take only: a thread waiting here holds it until a job arrives, then the
                // others contend for the next one. The job itself runs with nothing of the lane held.
                let job = queue.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok(job) = job else { break };
                // A job that panics costs that job only, as on the pool this lane was.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            })?;
        }
        Ok(Self { jobs, busy: Arc::default() })
    }

    /// Waits until fewer than `limit()` of this lane's jobs are queued or running, then queues `job`; hands it back
    /// as soon as `give_up()` holds (checked under the lane's lock, and woken by [`Lane::wake`]). So the lane never
    /// runs more than `limit()` at once, and no job waits here once the person moves.
    pub(crate) fn spawn_within<F: FnOnce() + Send + 'static>(
        &self, limit: impl Fn() -> usize, give_up: impl Fn() -> bool, job: F,
    ) -> Result<(), F> {
        let (count, free) = &*self.busy;
        let mut n = count.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if give_up() {
                return Err(job);
            }
            if *n < limit().max(1) {
                break;
            }
            n = free.wait(n).unwrap_or_else(|e| e.into_inner());
        }
        *n += 1;
        drop(n);
        let slot = Slot(self.busy.clone());
        self.spawn(move || {
            let _slot = slot;
            job();
        });
        Ok(())
    }

    /// Wakes the jobs waiting in [`Lane::spawn_within`] to look at their limit and their give-up again
    /// (`thumb_width::on_change`).
    pub(crate) fn wake(&self) -> impl Fn() + Send + Sync + 'static {
        let busy = self.busy.clone();
        move || {
            let _n = busy.0.lock().unwrap_or_else(|e| e.into_inner());
            busy.1.notify_all();
        }
    }

    /// Queues `job` if fewer than `limit` of this lane's jobs are queued or running, else hands it back. The lane as
    /// it was before the PNG round ([`Route::LaneIfRoom`]).
    pub(crate) fn try_spawn_within<F: FnOnce() + Send + 'static>(&self, limit: usize, job: F) -> Result<(), F> {
        let (count, _) = &*self.busy;
        let mut n = count.lock().unwrap_or_else(|e| e.into_inner());
        if *n >= limit {
            return Err(job);
        }
        *n += 1;
        drop(n);
        let slot = Slot(self.busy.clone());
        self.spawn(move || {
            let _slot = slot;
            job();
        });
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn busy(&self) -> usize {
        *self.busy.0.lock().unwrap()
    }

    /// Queues one whole job. It runs on one of the lane's threads, never inside another job.
    pub(crate) fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }
}
