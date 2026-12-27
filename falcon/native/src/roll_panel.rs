//! The Library Review panel uses display pixels on the tree's drive, independently of GPU slots.
//! The window and both jump lists keep separate requests and images. Queued window reads go first.
#[path = "roll_panel_hover.rs"]
mod hover;
use crate::{
    head_service::PhotoKey,
    read_scheduler::{Done, DriveScheduler, Outcome, ReadClass, ReadScheduler, ReadWake},
    roll_model::{FilePhoto, ReviewRow, RollSnapshot},
    roll_thumbs::{self, kept, State},
    shared_thumb::Sources,
};
use falcon_color::Gamut;
use falcon_decode::{roll_thumb::Frame, Shot};
use falcon_gpu::roll::Tier;
#[cfg(test)]
pub(crate) use hover::hover_frame;
pub(crate) use hover::OpenHover;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{
    collections::{HashMap, VecDeque},
    hash::{Hash, Hasher},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
};

pub(crate) type Reader =
    Arc<dyn Fn(&Shot, [u32; 2], Gamut, bool, u8) -> Result<Frame, String> + Send + Sync>;
type ActiveReader = Arc<dyn Fn(&Request) -> Result<Frame, String> + Send + Sync>;
pub(crate) type Gate = Arc<dyn Fn(&Path) -> bool + Send + Sync>;
type Buffer = SharedPixelBuffer<Rgba8Pixel>;

// The common thumbnail tier is reserved for the window and Library. Small also lets
// jump requests look across the retained tiers for an already covering picture.
const JUMP_THUMB_TIER: Tier = Tier::Small;

#[derive(Clone)]
pub(crate) enum PanelImage {
    Pending,
    Ready(slint::Image),
    CloudOnly,
    Failed,
}

#[derive(Clone)]
struct Request {
    ticket: u64,
    key: kept::Key,
    px: [u32; 2],
    shot: Shot,
    output: Gamut,
    active: Arc<AtomicBool>,
}
impl Request {
    fn new(ticket: u64, key: kept::Key, photo: FilePhoto<'_>, px: [u32; 2], output: Gamut) -> Self {
        let node = photo.node();
        let mut shot = node.record.shot(&node.path, key.photo.row as usize);
        if shot.has_jpg {
            shot.raw = None;
            shot.has_raw = false;
        } else {
            shot.jpg = None;
        }
        Self {
            ticket,
            key,
            px,
            output,
            shot,
            active: Arc::new(AtomicBool::new(true)),
        }
    }
}
fn presentation(
    shown: &RollSnapshot,
    photo: FilePhoto<'_>,
    turns: u8,
    px: [u32; 2],
    colour: (Gamut, u64),
    changes: &kept::Changes,
) -> kept::Key {
    let tier = roll_thumbs::tier_for(f64::from(px[0]), f64::from(px[1]));
    let mut key = kept::Key::new(shown, photo.key(), tier, px, colour.0, colour.1, changes);
    key.change.turns = u32::from(turns);
    key
}
impl PartialEq for Request {
    fn eq(&self, other: &Self) -> bool {
        self.ticket == other.ticket
    }
}
impl Eq for Request {}
impl Hash for Request {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.ticket.hash(state);
    }
}

struct Tile {
    request: Request,
    state: PanelImage,
    priority: usize,
}

enum TileSet {
    Window,
    Jump,
    RollJump,
}

/// Built from the already running roll worker's source and actual drive. Looking for the
/// first panel picture on the interface thread never probes a volume or starts its pool.
pub(crate) struct PanelSource {
    pub drive: DriveScheduler,
    pub sources: Sources,
    pub gate: Gate,
}

struct Restore {
    request: Request,
    image: Arc<kept::Image>,
}
#[derive(Default)]
struct Inflate {
    queue: VecDeque<Restore>,
    running: bool,
}
struct RestoreLane {
    jobs: Arc<Mutex<Inflate>>,
    tx: mpsc::Sender<Done<Request, Option<Buffer>>>,
    wake: ReadWake,
}
impl RestoreLane {
    /// Shared display buffers are already Slint pixels. Expand packed images serially on
    /// an existing CPU worker. One expansion runs at a time across both request sets.
    fn image(&self, request: &Request, image: Arc<kept::Image>) -> PanelImage {
        if let Some(buffer) = image.shared_buffer() {
            return PanelImage::Ready(slint::Image::from_rgba8(buffer));
        }
        let mut jobs = self.jobs.lock().unwrap();
        jobs.queue
            .retain(|next| next.request.active.load(Ordering::Acquire));
        jobs.queue.push_back(Restore {
            request: request.clone(),
            image,
        });
        if !jobs.running {
            jobs.running = true;
            let (jobs, tx, wake) = (self.jobs.clone(), self.tx.clone(), self.wake.clone());
            rayon::spawn_fifo(move || loop {
                let next = {
                    let mut jobs = jobs.lock().unwrap();
                    match jobs.queue.pop_front() {
                        Some(next) => next,
                        None => {
                            jobs.running = false;
                            return;
                        }
                    }
                };
                if next.request.active.load(Ordering::Acquire) {
                    let pixels = next.image.buffer();
                    if next.request.active.load(Ordering::Acquire) {
                        let _ = tx.send(Done {
                            generation: 0,
                            key: next.request,
                            yielded: false,
                            outcome: Outcome::Read(Some(pixels)),
                        });
                        wake.notify();
                    }
                }
            });
        }
        PanelImage::Pending
    }
    fn drop_inactive(&self) {
        self.jobs
            .lock()
            .unwrap()
            .queue
            .retain(|next| next.request.active.load(Ordering::Acquire));
    }
}

pub(crate) struct PanelPictures {
    hover: Option<std::rc::Rc<std::cell::RefCell<hover::Hover>>>,
    gate: Gate,
    kept: kept::Shared,
    restore: RestoreLane,
    reads: ReadScheduler<Request, Option<Buffer>>,
    done: mpsc::Receiver<Done<Request, Option<Buffer>>>,
    tiles: HashMap<PhotoKey, Tile>,
    spare: HashMap<PhotoKey, Tile>,
    jump: HashMap<PhotoKey, Tile>,
    jump_spare: HashMap<PhotoKey, Tile>,
    roll_jump: HashMap<PhotoKey, Tile>,
    roll_jump_spare: HashMap<PhotoKey, Tile>,
    ticket: u64,
}
impl PanelPictures {
    #[cfg(test)]
    pub(crate) fn new(
        drive: DriveScheduler,
        kept: kept::Shared,
        sources: Sources,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self::from_source(
            &PanelSource {
                drive,
                sources,
                gate: Arc::new(falcon_decode::file_is_cloud_placeholder),
            },
            kept,
            wake,
        )
    }

    pub(crate) fn from_source(
        source: &PanelSource,
        kept: kept::Shared,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let sources = source.sources.clone();
        Self::with_active_reader(
            source.drive.clone(),
            kept,
            wake,
            source.gate.clone(),
            Arc::new(move |request| {
                roll_thumbs::panel_frame(
                    &sources,
                    &request.shot,
                    request.px,
                    request.output,
                    request.key.auto_orient(),
                    request.key.change.turns as u8,
                    &|| request.active.load(Ordering::Acquire),
                )
            }),
        )
    }

    #[cfg(test)]
    pub(crate) fn with_reader(
        drive: DriveScheduler,
        kept: kept::Shared,
        wake: Arc<dyn Fn() + Send + Sync>,
        gate: Gate,
        read: Reader,
    ) -> Self {
        Self::with_active_reader(
            drive,
            kept,
            wake,
            gate,
            Arc::new(move |r| {
                read(
                    &r.shot,
                    r.px,
                    r.output,
                    r.key.auto_orient(),
                    r.key.change.turns as u8,
                )
            }),
        )
    }

    fn with_active_reader(
        drive: DriveScheduler,
        kept: kept::Shared,
        wake: Arc<dyn Fn() + Send + Sync>,
        gate: Gate,
        read: ActiveReader,
    ) -> Self {
        let (tx, done) = mpsc::channel();
        let store = kept.clone();
        let cloud_gate = gate.clone();
        let notifier = ReadWake::default();
        notifier.bind(wake);
        let restore = RestoreLane {
            jobs: Default::default(),
            tx: tx.clone(),
            wake: notifier.clone(),
        };
        let mut reads = ReadScheduler::on(
            drive,
            move |request: &Request| {
                if !request.active.load(Ordering::Acquire) {
                    return None;
                }
                let hit = kept
                    .lock()
                    .unwrap()
                    .best(&request.key, request.px, true, true);
                if let Some((_, State::Sharp, image)) = hit {
                    return Some(image.buffer());
                }
                let mut frame = read(request).ok()?;
                if !request.active.load(Ordering::Acquire) || frame.w == 0 || frame.h == 0 {
                    return None;
                }
                let state = if request.key.class() == JUMP_THUMB_TIER {
                    // The shared decoder selects at least the common thumbnail tier.
                    // Keep the pixels needed to cover the jump destination, preserving aspect.
                    let long = u64::from(frame.w.max(frame.h));
                    let width = (u64::from(request.px[0]) * long).div_ceil(u64::from(frame.w));
                    let height = (u64::from(request.px[1]) * long).div_ceil(u64::from(frame.h));
                    let needed = width.max(height);
                    if needed < long {
                        (frame.rgba, frame.w, frame.h) = falcon_decode::downscale_rgba(
                            &frame.rgba, frame.w, frame.h, needed as u32,
                        );
                        if !request.active.load(Ordering::Acquire) {
                            return None;
                        }
                    }
                    // These pixels can serve other sizes only when their dimensions cover them.
                    State::Soft
                } else {
                    State::Sharp
                };
                let buffer = Buffer::clone_from_slice(&frame.rgba, frame.w, frame.h);
                let mut store = kept.lock().unwrap();
                if store.limit != 0 {
                    let class = request.key.class();
                    let terminal = state == State::Sharp && (frame.w.max(frame.h) < class.side() || class == Tier::HighDpi);
                    let image = kept::Image::from(buffer.clone()).with_terminal(terminal);
                    store.insert(request.key, state, image, true, None, None);
                }
                Some(buffer)
            },
            move |path| cloud_gate(path),
            tx,
        );
        reads.wake_with(notifier);
        Self {
            hover: None,
            gate,
            kept: store,
            restore,
            reads,
            done,
            tiles: HashMap::new(),
            spare: HashMap::new(),
            jump: HashMap::new(),
            jump_spare: HashMap::new(),
            roll_jump: HashMap::new(),
            roll_jump_spare: HashMap::new(),
            ticket: 0,
        }
    }

    fn cancel_read(reads: &ReadScheduler<Request, Option<Buffer>>, tile: Tile) {
        tile.request.active.store(false, Ordering::Release);
        reads.drop_request(&tile.request);
    }

    /// Supply the bounded tile window in centre-out order and return one image per row.
    /// Window and jump demand are independent. Queued window reads lead queued jump reads.
    /// Leaving a photo out releases its image, withdraws its queued job and takes away a
    /// running job's publication right. Empty demand does this for every photo in the set.
    pub(crate) fn tiles(
        &mut self,
        shown: &Arc<RollSnapshot>,
        rows: &[ReviewRow],
        px: [u32; 2],
        colour: (Gamut, u64),
        changes: &kept::Changes,
    ) -> Vec<PanelImage> {
        self.update_tiles(TileSet::Window, shown, rows, px, colour, changes)
    }

    /// Supply the jump list's rows in priority order, most wanted first, with the same
    /// demand and return contract as [Self::tiles].
    pub(crate) fn jump_tiles(
        &mut self,
        shown: &Arc<RollSnapshot>,
        rows: &[ReviewRow],
        px: [u32; 2],
        colour: (Gamut, u64),
        changes: &kept::Changes,
    ) -> Vec<PanelImage> {
        self.update_tiles(TileSet::Jump, shown, rows, px, colour, changes)
    }

    /// A separate demand for the roll's own scroll bar, including when a
    /// Review jump list is still fading away.
    pub(crate) fn roll_jump_tiles(
        &mut self,
        shown: &Arc<RollSnapshot>,
        rows: &[ReviewRow],
        px: [u32; 2],
        colour: (Gamut, u64),
        changes: &kept::Changes,
    ) -> Vec<PanelImage> {
        self.update_tiles(TileSet::RollJump, shown, rows, px, colour, changes)
    }

    fn drain_tiles(&mut self) {
        while let Ok(result) = self.done.try_recv() {
            let photo = result.key.key.photo;
            let tile = self
                .tiles
                .get_mut(&photo)
                .filter(|tile| tile.request == result.key)
                .or_else(|| {
                    self.roll_jump
                        .get_mut(&photo)
                        .filter(|tile| tile.request == result.key)
                })
                .or_else(|| {
                    self.jump
                        .get_mut(&photo)
                        .filter(|tile| tile.request == result.key)
                });
            if let Some(tile) = tile {
                tile.state = match result.outcome {
                    Outcome::Unavailable => PanelImage::CloudOnly,
                    Outcome::Read(Some(buffer)) => {
                        PanelImage::Ready(slint::Image::from_rgba8(buffer))
                    }
                    Outcome::Read(None) | Outcome::Panicked => PanelImage::Failed,
                };
            }
        }
    }

    fn update_tiles(
        &mut self,
        set: TileSet,
        shown: &Arc<RollSnapshot>,
        rows: &[ReviewRow],
        px: [u32; 2],
        colour: (Gamut, u64),
        changes: &kept::Changes,
    ) -> Vec<PanelImage> {
        self.drain_tiles();
        // Review shares the panel's drive turns. Its jump rank's high bit puts all
        // queued window ranks first, including when the scheduler takes a panel turn.
        let (tiles, spare, class, priority_offset) = match set {
            TileSet::Window => (&mut self.tiles, &mut self.spare, ReadClass::PanelTile, 0),
            TileSet::Jump => (&mut self.jump, &mut self.jump_spare, ReadClass::PanelTile, 1_u64 << 63),
            TileSet::RollJump => (&mut self.roll_jump, &mut self.roll_jump_spare, ReadClass::RollJump, 0),
        };
        let mut previous = std::mem::take(spare);
        std::mem::swap(&mut previous, tiles);
        let mut result = Vec::with_capacity(rows.len());
        for (priority, row) in rows.iter().enumerate() {
            let Some((photo, turns)) = row.picture_target(shown).filter(|_| !px.contains(&0))
            else {
                result.push(PanelImage::Pending);
                continue;
            };
            let key = photo.key();
            let node = photo.node();
            let presentation = presentation(shown, photo, turns, px, colour, changes);
            let presentation = match set {
                TileSet::Window => presentation,
                TileSet::Jump | TileSet::RollJump => presentation.at_class(JUMP_THUMB_TIER),
            };
            let entry = tiles.entry(key);
            let tile = entry.or_insert_with(|| {
                if let Some(mut tile) = previous.remove(&key) {
                    if tile.request.key == presentation && tile.request.px == px {
                        if tile.priority != priority && matches!(tile.state, PanelImage::Pending) {
                            self.reads.raise_priority(
                                &tile.request,
                                class,
                                priority_offset + priority as u64,
                            );
                            tile.priority = priority;
                        }
                        return tile;
                    }
                    Self::cancel_read(&self.reads, tile);
                }
                self.ticket += 1;
                let request = Request::new(self.ticket, presentation, photo, px, colour.0);
                let cloud = node.record.picture_cloud(key.row as usize);
                let state = if cloud {
                    PanelImage::CloudOnly
                } else if let Some((_, State::Sharp, image)) = {
                    self.kept
                        .lock()
                        .unwrap()
                        .best(&presentation, px, true, true)
                } {
                    self.restore.image(&request, image)
                } else if let Some(path) = roll_thumbs::picture_path(&request.shot) {
                    self.reads.submit_priority(
                        request.clone(),
                        class,
                        priority_offset + priority as u64,
                        key.folder,
                        key.row,
                        vec![path.to_owned()],
                    );
                    PanelImage::Pending
                } else {
                    PanelImage::Failed
                };
                Tile {
                    request,
                    state,
                    priority,
                }
            });
            result.push(tile.state.clone());
        }
        if !previous.is_empty() {
            for (_, tile) in previous.drain() {
                Self::cancel_read(&self.reads, tile);
            }
            self.restore.drop_inactive();
        }
        *spare = previous;
        result
    }
}
impl Drop for PanelPictures {
    fn drop(&mut self) {
        for tile in self.tiles.values().chain(self.jump.values()).chain(self.roll_jump.values()) {
            tile.request.active.store(false, Ordering::Release);
        }
    }
}
