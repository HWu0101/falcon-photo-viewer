//! One receiver sorts the tick's requests, even when every ordinary worker is decoding.
//! A separate consumer can then dispatch an on-screen tile to the visible lane immediately.
//! Promotions and retirements are applied in channel order under the same lock as a dequeue.
use crate::prep_priority::{Worker, PREP};
use crate::support::{ThumbLanes, ThumbReq};
use crate::read_scheduler::{wake_rest_reads, ForegroundRead};
use crate::thumb_budget::Visibility;
use std::sync::{mpsc::Receiver, Arc, Condvar, Mutex, OnceLock, Weak};

#[derive(Default)]
pub(crate) struct FixedQueue {
    state: Mutex<State>,
    ready: Condvar,
    visible: Condvar,
}

#[derive(Default)]
struct State {
    lanes: ThumbLanes,
    // A tile can become visible between dequeueing, checking its header and waiting for RAM.
    // The worker owns the flag. Finished jobs disappear on the next speculative dequeue.
    running_ahead: Vec<(ThumbReq, Weak<OnceLock<ForegroundRead>>)>,
    closed: bool,
}

impl FixedQueue {
    pub(crate) fn start(requests: Receiver<ThumbReq>) -> Arc<Self> {
        let queue = Arc::new(Self::default());
        let receiver = queue.clone();
        std::thread::spawn(move || {
            while let Ok(first) = requests.recv() {
                let mut state = receiver.state.lock().unwrap_or_else(|e| e.into_inner());
                for req in std::iter::once(first).chain(requests.try_iter()) {
                    state.lanes.park(req);
                    if req.promote_only {
                        for flag in state.running_ahead.iter()
                            .filter(|(job, _)| job.same_job(&req))
                            .filter_map(|(_, flag)| flag.upgrade())
                        {
                            flag.get_or_init(ForegroundRead::start);
                            wake_rest_reads();
                            // The tick's priority raise may have preceded this handover.
                            PREP.promote_thumb(req.idx, req.gen, req.delta);
                        }
                    }
                    if !req.retire {
                        receiver.ready.notify_one();
                        if req.explicit { receiver.visible.notify_one(); }
                    }
                }
            }
            receiver.state.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
            receiver.ready.notify_all();
            receiver.visible.notify_all();
        });
        queue
    }

    pub(crate) fn wake(self: &Arc<Self>) -> crate::work_room::Wake {
        let queue = Arc::downgrade(self);
        Arc::new(move || if let Some(queue) = queue.upgrade() {
            drop(queue.state.lock().unwrap_or_else(|e| e.into_inner()));
            queue.ready.notify_all();
            queue.visible.notify_all();
        })
    }

    pub(crate) fn defer(&self, req: ThumbReq, tile: Arc<crate::work_room::Tile>) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).lanes.defer(req,tile);
        self.ready.notify_one();
        self.visible.notify_one();
    }

    pub(crate) fn take(&self, worker: Option<&Worker>, moving_width: usize) -> Option<(ThumbReq, Visibility, Arc<crate::work_room::Tile>)> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let hands = crate::hands_clock::now();
            // Keep ordinary workers available to dispatch visible RAW-only tiles as well as finished pictures.
            let ahead_full = hands.active() && state.running_ahead.iter()
                .filter_map(|(_, entry)| entry.upgrade()).filter(|flag| flag.get().is_none())
                .take(moving_width).count() >= moving_width;
            let req = match worker {
                Some(worker) => worker.hand_over(|| state.lanes.pop(ahead_full)),
                None => state.lanes.pop(true),
            };
            if let Some(req) = req {
                let priority = if req.explicit {
                    Visibility::Fixed(true)
                } else {
                    let flag = Arc::new(OnceLock::new());
                    state.running_ahead.retain(|(_, flag)| flag.strong_count() != 0);
                    state.running_ahead.push((req, Arc::downgrade(&flag)));
                    Visibility::Tracked(flag)
                };
                return Some((req, priority, state.lanes.claim(req)));
            }
            if state.closed { return None; }
            let ready = if worker.is_some() { &self.ready } else { &self.visible };
            state = if ahead_full && worker.is_some() { hands.wait(ready, state) }
                else { ready.wait(state).unwrap_or_else(|e| e.into_inner()) };
        }
    }
}
