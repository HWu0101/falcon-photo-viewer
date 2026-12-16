//! Counts from the last drawn view and the thumbnail worker. Diagnostic logging does not request pixels.
use super::*;
use crate::roll_thumbs::PictureProgress;

const EMPTY_FOR: Duration = Duration::from_secs(5);
const LINE_INTERVAL: Duration = Duration::from_secs(10);
const WORKER_REPLY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct Diagnostics {
    empty_since: HashMap<PhotoKey, Instant>,
    reply: Option<(Instant, mpsc::Receiver<Empty>, Empty)>,
    last: Option<Instant>,
}

#[derive(Clone, Copy, Default)]
struct Empty {
    no_demand: usize,
    queued: usize,
    reading: usize,
    refused_slots: usize,
    refused_pages: usize,
    upload_pending: usize,
    no_pixels: usize,
    worker_pending: usize,
}

impl Empty {
    fn log(self) {
        let Self {
            no_demand,
            queued,
            reading,
            refused_slots,
            refused_pages,
            upload_pending,
            no_pixels,
            worker_pending,
        } = self;
        let count = no_demand
            + queued
            + reading
            + refused_slots
            + refused_pages
            + upload_pending
            + no_pixels
            + worker_pending;
        crate::support::log_event(&format!(
            "library: {count} visible tiles empty for at least 5 s ({no_demand} no demand, {queued} queued, {reading} reading, \
             {refused_slots} refused by slots, {refused_pages} refused by pages, {upload_pending} upload pending, \
             {no_pixels} read ended without pixels, {worker_pending} worker status pending)"
        ));
    }
}

pub(super) struct Request {
    counts: Empty,
    keys: Vec<PhotoKey>,
    reply: mpsc::Sender<Empty>,
}

impl Request {
    pub(super) fn answer(self, current: Option<&Ask>, service: &ThumbService) {
        let Self {
            mut counts,
            keys,
            reply,
        } = self;
        for key in keys {
            let Some(a) = current else {
                counts.no_demand += 1;
                continue;
            };
            if !a.demand.iter().any(|d| d.key == key) {
                counts.no_demand += 1;
                continue;
            }
            let slot = SlotKey {
                folder: key.folder,
                row: key.row,
            };
            if !a
                .reservations
                .get(&slot)
                .is_some_and(|&r| SharedSlots(a).is_current(r))
            {
                counts.refused_slots += 1;
                continue;
            }
            match service.picture_progress(key) {
                PictureProgress::NoDemand => counts.no_demand += 1,
                PictureProgress::Queued => counts.queued += 1,
                PictureProgress::Reading => counts.reading += 1,
                PictureProgress::UploadPending => counts.upload_pending += 1,
                PictureProgress::NoPixels => counts.no_pixels += 1,
            }
        }
        let _ = reply.send(counts);
    }
}

impl Diagnostics {
    /// The tiles in view counted empty at the last step, however long each has been.
    #[cfg(test)]
    pub(crate) fn tracked(&self) -> HashSet<PhotoKey> {
        self.empty_since.keys().copied().collect()
    }

    pub(crate) fn stop(&mut self) {
        self.empty_since.clear();
        self.reply = None;
    }

    fn take_reply(&mut self, now: Instant) -> Option<Empty> {
        let (sent, reply, fallback) = self.reply.as_ref()?;
        let counts = match reply.try_recv() {
            Ok(counts) => counts,
            Err(mpsc::TryRecvError::Empty)
                if now.saturating_duration_since(*sent) < WORKER_REPLY =>
            {
                return None;
            }
            Err(_) => *fallback,
        };
        self.reply = None;
        self.last = Some(now);
        Some(counts)
    }

    fn sample(
        &mut self,
        now: Instant,
        missing: HashSet<PhotoKey>,
        picture: Option<&Picture>,
    ) -> Option<Empty> {
        self.empty_since.retain(|key, _| missing.contains(key));
        for key in missing {
            self.empty_since.entry(key).or_insert(now);
        }
        if self.reply.is_some()
            || self
                .last
                .is_some_and(|t| now.saturating_duration_since(t) < LINE_INTERVAL)
        {
            return None;
        }
        let mut counts = Empty::default();
        let mut keys = Vec::new();
        for (&key, &since) in &self.empty_since {
            if now.saturating_duration_since(since) < EMPTY_FOR {
                continue;
            }
            if picture.is_some_and(|p| p.refused_pages.contains(&key)) {
                counts.refused_pages += 1;
            } else if picture.is_some_and(|p| p.requested.contains_key(&key)) {
                keys.push(key);
            } else {
                counts.no_demand += 1;
            }
        }
        if !keys.is_empty() {
            let (reply, answer) = mpsc::channel();
            let waiting = keys.len();
            if picture
                .expect("only requested keys need a worker")
                .asks
                .send(Event::Diagnose(Box::new(Request {
                    counts,
                    keys,
                    reply,
                })))
                .is_ok()
            {
                self.reply = Some((
                    now,
                    answer,
                    Empty {
                        worker_pending: waiting,
                        ..counts
                    },
                ));
                return None;
            }
            counts.worker_pending = waiting;
        }
        if counts.no_demand + counts.refused_pages + counts.worker_pending == 0 {
            return None;
        }
        self.last = Some(now);
        Some(counts)
    }

    pub(crate) fn step(
        &mut self,
        now: Instant,
        front: bool,
        picture: Option<&Picture>,
        snapshot: &RollSnapshot,
        viewport: Range<f64>,
    ) {
        if let Some(counts) = self.take_reply(now) {
            counts.log();
        }
        if !front {
            self.empty_since.clear();
            return;
        }
        // What the person sees is the last picture handed to the window, read at its own place and from its own
        // snapshot. This step runs between the roll's tick and its draw, so the roll's place and snapshot given here
        // are a turn ahead of that picture whenever the roll moves or a new order waits for its picture; judged by
        // them, every tile in view counted as empty for as long as the roll kept moving.
        let mut missing = HashSet::new();
        match picture.and_then(|p| p.presented.as_ref().map(|shown| (p, shown))) {
            Some((p, shown)) => {
                let mut instances = p.instances.iter().peekable();
                for rank in p.visible.clone() {
                    if let Some(rect) = shown.snapshot.layout.tile_rect(rank) {
                        let cell = snapped_cell(rect, shown.top, shown.scale);
                        let mut lit = false;
                        while let Some(instance) = instances.next_if(|q| q.cell == cell) {
                            lit |= instance.state != 0 || instance.date_state == 2;
                        }
                        if lit {
                            continue;
                        }
                    }
                    missing.extend(tile_key(&shown.snapshot, rank));
                }
            }
            // Nothing drawn yet: every tile in view is empty.
            None => missing.extend(
                snapshot
                    .layout
                    .rows_in(viewport)
                    .into_iter()
                    .flat_map(|row| row.ranks)
                    .filter_map(|rank| tile_key(snapshot, rank)),
            ),
        }
        if let Some(counts) = self.sample(now, missing, picture) {
            counts.log();
        }
    }
}

/// The photo whose picture fills the tile at `rank`: a card's first cover, or the tile's photo unless it is online-only
/// (an online-only tile stays empty by the cloud rule and is not counted).
fn tile_key(snapshot: &RollSnapshot, rank: usize) -> Option<PhotoKey> {
    if let Some(cards) = snapshot.card_groups() {
        cards.groups[rank].covers.first().copied()
    } else {
        snapshot.order.photos.get(rank).copied().filter(|key| {
            !snapshot.folders[&key.folder]
                .record
                .picture_cloud(key.row as usize)
        })
    }
}

pub(crate) fn log_background_return(picture: Option<&Picture>) {
    let (demands, in_flight, pages) = picture.map_or((0, 0, 0), |p| {
        let pages = p
            .pages
            .iter()
            .flatten()
            .map(|p| lock(&p.store).spec.layers)
            .sum::<u32>();
        let (demands, in_flight) = lock(&p.inbox).thumbnail_counts;
        (demands, in_flight, pages)
    });
    crate::support::log_event(&format!(
        "library: back from background release ({demands} demands, {in_flight} reads in flight, {pages} pages)"
    ));
}

