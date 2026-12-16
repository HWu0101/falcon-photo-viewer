//! A PHOTO'S LOCK AND THE JOBS THAT TAKE IT (26 November 2026: the Library's tiles that never arrived on a USB disk).
//!
//! What happened: an on-screen JPEG thumbnail ran as a job of a rayon pool. It held its photo's lock
//! (`Sources::get_with`) across a decode that waits on rayon; the waiting worker ran the next thumbnail job on the
//! same stack; that job asked for a lock held further down the stack and waited for ever. The lock stayed held, and
//! every later asker for that photo waited with it: with two reader threads (a USB disk) the whole Library.
//!
//! Two rows, one for each half of the rule:
//! - the lane of extra thumbnail threads never starts a job inside another job (`visible_lane::Lane`);
//! - a thread that CAN be handed another job while it waits never waits for a photo's lock (`get_with`).
use super::*;
use std::cell::Cell;
use std::sync::mpsc;
use std::time::Duration;

fn shot(name: &str) -> Shot {
    // No file is needed: the lock's key is the path and the file's state, and "absent" is a state.
    let path = std::env::temp_dir().join("falcon-gate-rows").join(name);
    Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true, kind: SrcKind::Jpeg, jpg: Some(path), raw: None,
        sniffed: None, cloud_placeholder: false }
}

/// A photo `w` pixels wide (the width tells the rows which read made it).
fn photo(w: u32) -> Photo {
    Photo::from_frame(Frame { rgba: vec![0; w as usize * 4], w, h: 1, gamut: Gamut::Srgb }, falcon_decode::DecodeRoute::Cpu,
        None, None)
}

thread_local! {
    /// This thread is inside a job of the lane (the first row).
    static IN_JOB: Cell<bool> = const { Cell::new(false) };
}

/// **A JOB OF THE THUMBNAIL LANE NEVER STARTS INSIDE ANOTHER JOB.** The first job waits on rayon as a JPEG decode does
/// (`rayon::in_place_scope` with a sub-task that another thread is still running) while a second job sits in the
/// lane's queue. On a plain thread the first job sleeps and the second runs on the lane's other thread.
///
/// FALSIFIER: make `visible_lane::Lane` a rayon pool again (`rayon::ThreadPoolBuilder` of the same width, `spawn` =
/// `pool.spawn_fifo`): the first job's thread fills its wait with the second job, which then runs INSIDE the first
/// (`nested`), on the stack that holds the first job's lock in the app.
#[test]
fn a_job_of_the_thumbnail_lane_never_starts_inside_another_job() {
    let lane = crate::visible_lane::Lane::start(2, "lane-row").expect("the lane's threads");
    let (sub_started, sub_runs) = mpsc::channel();
    let (second_queued, second_waits) = mpsc::channel::<()>();
    let (done, results) = mpsc::channel();
    let first_done = done.clone();
    lane.spawn(move || {
        IN_JOB.set(true);
        rayon::in_place_scope(|scope| {
            scope.spawn(move |_| {
                let _ = sub_started.send(());
                std::thread::sleep(Duration::from_millis(400));
            });
            // The body ends only when the second job is in the queue: the wait that follows (for the sub-task, which
            // another thread is still running) is the one a rayon worker would fill with that job.
            let _ = second_waits.recv_timeout(Duration::from_secs(10));
        });
        IN_JOB.set(false);
        let _ = first_done.send(("the first job", false));
    });
    sub_runs.recv_timeout(Duration::from_secs(10)).expect("the first job's sub-task runs on another thread");
    lane.spawn(move || {
        let _ = done.send(("the second job", IN_JOB.get()));
    });
    second_queued.send(()).expect("the first job waits for this");
    for _ in 0..2 {
        let (which, nested) = results.recv_timeout(Duration::from_secs(20)).expect("both jobs end");
        assert!(!nested, "{which} ran inside another job of the lane: on that stack it would wait for a lock the outer job holds");
    }
}

/// **A THREAD THAT CAN BE HANDED ANOTHER JOB WHILE IT WAITS NEVER WAITS FOR A PHOTO'S LOCK.** A worker of a rayon pool
/// of two reads a photo and, inside that read, is given the same photo again (what the stolen thumbnail job did). The
/// inner ask finds the lock taken and reads for itself, unshared; the outer read ends and is the one that is shared.
///
/// FALSIFIER: let `take` wait for the lock whatever the thread is (`runs_other_jobs_while_waiting` held at `false`):
/// the inner ask waits for a lock held on its own stack, for ever, and the row's 20 s run out.
#[test]
fn a_rayon_worker_never_waits_for_a_photos_lock() {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().expect("a pool of two");
    let sources = Sources::default();
    let shot = shot("held-on-this-stack.jpg");
    let (done, result) = mpsc::channel();
    let (asker, asked) = (sources.clone(), shot.clone());
    pool.spawn(move || {
        let mut inner_width = 0;
        let outer = asker.get_with(&asked, crate::THUMB_DIM, |_| {
            let inner = asker.get_with(&asked, crate::THUMB_DIM, |_| Ok(photo(2)));
            inner_width = inner.map_or(0, |p| p.pixels.width());
            Ok(photo(1))
        });
        let _ = done.send((outer.map_or(0, |p| p.pixels.width()), inner_width));
    });
    let (outer, inner) = result.recv_timeout(Duration::from_secs(20))
        .expect("a rayon worker waited for a photo's lock that its own stack holds");
    assert_eq!((outer, inner), (1, 2), "the inner ask read for itself and the outer read ended");
    // The outer read is the shared one: a plain thread that asks next gets nothing to read while a holder lives.
    let kept = sources.get_with(&shot, crate::THUMB_DIM, |_| Ok(photo(1))).expect("the photo");
    let again = sources.get_with(&shot, crate::THUMB_DIM, |_| Ok(photo(9))).expect("the photo");
    assert_eq!(again.pixels.width(), kept.pixels.width(), "a plain thread still shares a read that a holder keeps alive");
}
