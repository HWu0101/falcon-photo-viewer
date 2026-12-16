//! The order-only re-sort, off the interface thread (lag8, 1 December 2026).
//!
//! A sort pick, and the moment a Date taken read lands, used to list the whole folder again on the
//! interface thread and sort it there (`reload`: 0.8 s at 45 000 photos, the window standing
//! still). Every key a sort needs is already in memory (`support::order_known`), so nothing is
//! listed: the tick hands the list on screen to a worker here, and lands what comes back through
//! the one landing, `apply_scan`, by photo, as a reread lands.
//!
//! Between the pick and the landing the window keeps drawing the old order, and the person can act
//! on it. [`Resort::accept`] decides, at acceptance and never at the pick (L54):
//! - The folder on screen is not the one ordered (a folder was opened): the result is dropped.
//!   The new folder's own landing brought its own order.
//! - Something landed since the list was read (a delete's take-out, a reread, a Recover): the
//!   generation moved, so the list it ordered is not the one on screen. It is ordered again, from
//!   the list on screen then ([`ResortLanding::Again`]), as a reread older than a landing is. The
//!   same if a place of the list on screen holds another photo than the one ordered (no landing
//!   can do that without moving the generation; checked all the same, by name).
//! - Every order waits while Apply rotations runs (a landing would move the generation under its
//!   writes, `rotation_controls::holds_folder_landing`), and while a Recover's or an Undo move's
//!   photos wait for their reread (a landing first would drop their undo steps and the blue edge's
//!   list, `FileHistory::waits_for_its_reread`). Either ends with a landing or none; a landing
//!   makes it order again, from the list then.
//! - A landing that arrives on its own (the Date taken read's) also waits while something it would
//!   close is open (`support::LandingHolds`), as it always has. A pick lands at once.
//! - Otherwise it lands, and takes the ORDER only: each place gets the photo the list on screen
//!   holds now at the place it came from (`Reorder::from`), never the worker's copy of it, so a fact
//!   corrected in place meanwhile (`LiveList::amend`: a cloud photo that finished downloading, a
//!   type learned from the bytes) stays. An arrow key, a click on a tile or a rating in between
//!   need nothing here: the landing lands on the photo the person is on then, and carries the live
//!   stars and marks by those places; a Rating order is sorted again by those stars if one changed
//!   meanwhile (`photo_open::settle_order`).
//!
//! A second pick stops the first ([`Resort::stop`], from `file_queue::Reread::cancel_sort_listing`),
//! so an older order can never land after a newer one. Nothing here writes anything, so quitting
//! with an order on its way loses nothing.

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use crate::{
    library_saving::rotations::OwnWrites,
    support::{ListingStamps, PassHandle, SortMethod},
    Shot,
};

/// What the tick reads from the list on screen, at the moment it starts the order.
pub(crate) struct ResortInput {
    pub(crate) dir: PathBuf,
    pub(crate) live: Arc<Vec<Shot>>,
    /// The live stars, in the order of `live`.
    pub(crate) ratings: Vec<i32>,
    pub(crate) stamps: ListingStamps,
    /// What Falcon itself wrote in the folder since (fix 4): a listing now would read those stamps.
    pub(crate) written: OwnWrites,
    pub(crate) sort: (SortMethod, bool),
    /// The generation `live` belongs to.
    pub(crate) gen: u64,
    /// The Date taken read's landing, which arrives on its own and so waits for holds.
    pub(crate) on_its_own: bool,
}

/// The order a worker worked out.
pub(crate) struct Ordered {
    pub(crate) shots: Vec<Shot>,
    /// The stars it sorted by, in the new order.
    pub(crate) ratings: Vec<i32>,
    /// For a Rating order: the names in the listing's own order, so the landing can sort again by
    /// a star that changed while this ran (`photo_open::refresh_rating_sort`). Empty otherwise.
    pub(crate) source_order: Vec<String>,
    /// The list it reordered, and for each place of `shots` the place its photo had there.
    pub(crate) of: Arc<Vec<Shot>>,
    pub(crate) from: Vec<u32>,
    pub(crate) took: Duration,
}

struct Flight {
    dir: PathBuf,
    sort: (SortMethod, bool),
    gen: u64,
    /// The list it orders, to know at acceptance that every place still holds the photo ordered.
    of: Arc<Vec<Shot>>,
    on_its_own: bool,
    stale: Arc<AtomicBool>,
    arrived: Arc<Mutex<Option<Ordered>>>,
}

/// What the tick does with an order this tick.
pub(crate) enum ResortLanding {
    Nothing,
    /// The list changed under it: order the list on screen again, by the same sort.
    Again { dir: PathBuf, sort: (SortMethod, bool), on_its_own: bool },
    Land { dir: PathBuf, sort: (SortMethod, bool), ordered: Ordered },
}

/// One order on its way at a time.
#[derive(Default)]
pub(crate) struct Resort {
    flight: Option<Flight>,
}

impl Resort {
    /// Start ordering, replacing any order on its way. `merge` is the Date taken read whose rows go
    /// into the memo first (`support::PassHandle::merge_finished`), on the worker, before the sort
    /// reads them.
    pub(crate) fn start(&mut self, input: ResortInput, merge: Option<PassHandle>) {
        self.stop();
        let (stale, arrived): (Arc<AtomicBool>, Arc<Mutex<Option<Ordered>>>) = Default::default();
        self.flight = Some(Flight {
            dir: input.dir.clone(),
            sort: input.sort,
            gen: input.gen,
            of: input.live.clone(),
            on_its_own: input.on_its_own,
            stale: stale.clone(),
            arrived: arrived.clone(),
        });
        let work = move || {
            let at = Instant::now();
            if let Some(pass) = merge {
                pass.merge_finished();
            }
            if stale.load(Ordering::SeqCst) {
                return;
            }
            let ordered = order(&input, at);
            *arrived.lock().unwrap_or_else(|e| e.into_inner()) = Some(ordered);
        };
        if let Err(e) = std::thread::Builder::new().name("falcon-resort".into()).spawn(work) {
            crate::log_event(&format!("re-sort: couldn't start its thread ({e})"));
            self.flight = None;
        }
    }

    /// A newer pick, or a sort chosen elsewhere: what is on its way never lands.
    pub(crate) fn stop(&mut self) {
        if let Some(flight) = self.flight.take() {
            flight.stale.store(true, Ordering::SeqCst);
        }
    }

    /// The tick stays awake while an order is on its way, as it does for a reread.
    pub(crate) fn working(&self) -> bool {
        self.flight.is_some()
    }

    /// Has the worker's order arrived (whatever acceptance will make of it)?
    #[cfg(test)]
    pub(crate) fn has_arrived(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| f.arrived.lock().unwrap_or_else(|e| e.into_inner()).is_some())
    }

    /// See the module's comment for the rules, in this order. `live` is the list on screen; `held` is asked
    /// whether this order must wait, told whether it arrives on its own.
    pub(crate) fn accept(&mut self, gen_now: u64, live: &Arc<Vec<Shot>>, on_screen: impl Fn(&Path) -> bool, held: impl FnOnce(bool) -> bool) -> ResortLanding {
        let Some(flight) = self.flight.as_ref() else { return ResortLanding::Nothing };
        if !on_screen(&flight.dir) {
            self.stop();
            return ResortLanding::Nothing;
        }
        if flight.arrived.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return ResortLanding::Nothing;
        }
        if flight.gen != gen_now || !same_photos(&flight.of, live) {
            let Flight { dir, sort, on_its_own, .. } = self.flight.take().expect("checked above");
            return ResortLanding::Again { dir, sort, on_its_own };
        }
        if held(flight.on_its_own) {
            return ResortLanding::Nothing;
        }
        let Flight { dir, sort, arrived, .. } = self.flight.take().expect("checked above");
        let ordered = arrived.lock().unwrap_or_else(|e| e.into_inner()).take();
        match ordered {
            Some(ordered) => ResortLanding::Land { dir, sort, ordered },
            None => ResortLanding::Nothing,
        }
    }
}

/// What every order waits for, a pick's as well as the Date taken read's (fix 1 and 2): Apply rotations
/// running, and a Recover's or an Undo move's reread asked while their photos' steps wait for it.
pub(crate) fn every_order_waits(applying: &AtomicBool, reread_asked: bool, history: &crate::support::FileHistory) -> bool {
    crate::rotation_controls::holds_folder_landing(applying) || (reread_asked && history.waits_for_its_reread())
}

/// Every place holds the same photo (one folder's names are unique). The same list, or one corrected in place.
pub(crate) fn same_photos(a: &Arc<Vec<Shot>>, b: &Arc<Vec<Shot>>) -> bool {
    Arc::ptr_eq(a, b) || (a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.name == y.name))
}

/// The worker's half, alone, for the tests.
pub(crate) fn order(input: &ResortInput, at: Instant) -> Ordered {
    let (method, desc) = input.sort;
    let (shots, ratings, from) = crate::support::order_known(&input.live, &input.ratings, method, desc, &input.stamps, &input.written);
    let source_order = if method == SortMethod::Rating {
        let mut names: Vec<String> = shots.iter().map(|s| s.name.clone()).collect();
        names.sort();
        names
    } else {
        Vec::new()
    };
    let from = from.into_iter().map(|i| u32::try_from(i).expect("fewer than 2^32 photos in a list")).collect();
    Ordered { shots, ratings, source_order, of: input.live.clone(), from, took: at.elapsed() }
}
