//! The filmstrip, grid and Library share the source pixels of a thumbnail. Each view
//! retains its own handles for as long as its existing budget permits. The index itself
//! owns no pixels. A per-picture lock coalesces simultaneous requests without serialising
//! unrelated photos or keeping a failed read alive.
//!
//! THE LOCK AND rayon (26 November 2026). The lock is held across the read, and the read's JPEG decode waits on
//! rayon (`jpeg-decoder`, `rayon::in_place_scope`). A rayon worker that waits runs another job of its pool on the
//! same stack; if that job asked for a photo's lock and waited, it could wait for a lock held further down its own
//! stack, for ever, and the lock stayed held for everyone (the Library's tiles that never arrived on a USB disk:
//! `visible_lane.rs`). So a thread that can be handed another job while it waits ([`runs_other_jobs_while_waiting`])
//! never WAITS for a photo's lock: when the lock is taken it reads for itself, unshared. Every other thread waits
//! and shares, as before.
use crate::roll_thumbs::{kept::FileState, State};
use falcon_color::Gamut;
use falcon_decode::{head::HeadFacts, roll_thumb::{self, CoverSize, Frame, ThumbnailError}, Shot, SrcKind};
use std::fs::File;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex, Weak}};

#[cfg(test)]
thread_local! { pub(crate) static MAIN_IMAGE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

type PreviewUpgrade<'a> = (&'a dyn Fn(u32) -> CoverSize, &'a mut Option<Frame>);
pub(crate) struct CameraPicture {
    pub frame: Frame,
    pub orientation: u32,
    pub source: (u32,u32),
    pub thumbnail: Option<Arc<Photo>>,
    pub room: crate::thumb_budget::Permit<'static>,
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct Key {
    path: PathBuf,
    raw: bool,
}

pub(crate) struct Photo {
    pub pixels: SharedPixelBuffer<Rgba8Pixel>,
    pub gamut: Gamut,
    pub route: falcon_decode::DecodeRoute,
    /// Effective orientation when the thumbnail read already resolved it.
    pub orientation: Option<u32>,
    /// Main image dimensions before orientation, when its header supplied them.
    pub source_dims: Option<(u32, u32)>,
}
impl Photo {
    fn from_frame(frame: Frame, route: falcon_decode::DecodeRoute, orientation: Option<u32>,
                  source_dims: Option<(u32, u32)>) -> Self {
        let pixels = SharedPixelBuffer::clone_from_slice(&frame.rgba, frame.w, frame.h);
        Self { pixels, gamut: frame.gamut, route, orientation, source_dims }
    }

    // The established photo path also owns HEIC, RAW and animated first frames. `kept`: a Library tile above 256 px
    // keeps a picture decoded whole for its larger size (`falcon_decode::KeptPicture`).
    fn read_original(shot: &Shot, pixels: u32, source_dims: Option<(u32, u32)>,
                     reader: roll_thumb::ThumbnailReader, kept: Option<&mut Option<falcon_decode::KeptPicture>>) -> Result<Self, ThumbnailError> {
        #[cfg(test)] MAIN_IMAGE_READS.set(MAIN_IMAGE_READS.get() + 1);
        let frame = match kept {
            Some(kept) => reader.main_image_keeping(shot, pixels, falcon_decode::Lane::Thumb, kept),
            None => reader.main_image(shot, pixels, falcon_decode::Lane::Thumb),
        }?;
        let gamut = falcon_decode::try_frame_source_gamut(shot, frame.source)?;
        Ok(Self::from_frame(Frame { rgba: frame.rgba, w: frame.w, h: frame.h, gamut }, frame.route, None, source_dims))
    }

    fn read(shot: &Shot, pixels: u32, state: Option<FileState>, reader: roll_thumb::ThumbnailReader) -> Result<Self, ThumbnailError> {
        let mut source_dims = None;
        // A listing can still carry its extension-derived kind. Recognize an independent
        // preview from the selected file's bytes, including a camera JPEG with another suffix.
        if pixels == crate::THUMB_DIM && shot.has_jpg
            && shot.sniffed.is_none_or(|kind| matches!(kind, SrcKind::Jpeg | SrcKind::Tiff))
        {
            let path = shot.jpg.as_deref().ok_or_else(|| ThumbnailError::msg("missing finished picture"))?;
            if falcon_decode::file_is_cloud_placeholder(path) { return Err(ThumbnailError::msg("picture is online-only")); }
            if let Some(mut input) = falcon_decode::admission::take(path) {
                source_dims = input.head.facts.preview.main_dims;
                if let Some(photo) = Self::preview(shot, &input.head.facts, &mut input.file, state, None, None)? {
                    return Ok(photo);
                }
                if input.head.facts.kind_by_bytes == Some(SrcKind::Tiff) {
                    falcon_decode::admission::put(input);
                } else if let Some((frame, orientation)) = input.head.original_jpeg_thumb_for(shot, &mut input.file, pixels,
                        state.is_some_and(FileState::sidecar_absent), reader)? {
                    #[cfg(test)] MAIN_IMAGE_READS.set(MAIN_IMAGE_READS.get() + 1);
                    return Ok(Self::from_frame(frame, falcon_decode::DecodeRoute::Cpu, orientation, source_dims));
                }
            } else if let Ok(mut file) = File::open(path) {
                if let Some(head) = falcon_decode::head::try_finished_preview_head(shot, &mut file)? {
                    source_dims = head.facts.preview.main_dims;
                    if let Some(photo) = Self::preview(shot, &head.facts, &mut file, state, None, None)? {
                        return Ok(photo);
                    }
                    if let Some((frame, orientation)) = head.original_jpeg_thumb_for(shot, &mut file, pixels,
                            state.is_some_and(FileState::sidecar_absent), reader)? {
                        #[cfg(test)] MAIN_IMAGE_READS.set(MAIN_IMAGE_READS.get() + 1);
                        return Ok(Self::from_frame(frame, falcon_decode::DecodeRoute::Cpu, orientation, source_dims));
                    }
                }
            }
        }
        Self::read_original(shot, pixels, source_dims, roll_thumb::ThumbnailReader::ORDINARY, None)
    }

    fn preview(shot: &Shot, facts: &HeadFacts, file: &mut File, state: Option<FileState>,
               soft: Option<&mut dyn FnMut(Frame, u32)>, upgrade: Option<PreviewUpgrade<'_>>)
        -> Result<Option<Self>, ThumbnailError> {
        let base = std::cell::OnceCell::new();
        let orientation = || *base.get_or_init(|| {
            // The cache key already checked the sidecar. An indeterminate stamp still
            // consults the usual sidecar-aware orientation reader.
            preview_orientation(shot, facts, state)
        });
        let mut delivered = soft.map(|emit| move |frame| emit(frame, orientation()));
        let soft = delivered.as_mut().map(|f| f as &mut dyn FnMut(Frame));
        let frame = if let Some((target, larger)) = upgrade {
            let Some((frame, sharp)) = roll_thumb::try_shared_preview_pair(file, facts, target(orientation()), soft)? else { return Ok(None); };
            *larger = sharp;
            frame
        } else {
            let Some(frame) = roll_thumb::try_shared_preview(file, facts, crate::THUMB_DIM, soft)? else { return Ok(None); };
            frame
        };
        Ok(Some(Self::from_frame(frame, falcon_decode::DecodeRoute::Cpu, Some(orientation()), facts.preview.main_dims)))
    }

    pub fn display(&self, output: Gamut, turns: u8) -> SharedPixelBuffer<Rgba8Pixel> {
        let mut buf = self.pixels.clone();
        if self.gamut != output || output == Gamut::Custom {
            falcon_color::transform_rgba(buf.make_mut_bytes(), self.gamut, output);
        }
        if turns != 0 {
            let (rgba, w, h) = falcon_decode::rotate_rgba(buf.as_bytes(), buf.width(), buf.height(), turns);
            let mut rotated = SharedPixelBuffer::new(w, h);
            rotated.make_mut_bytes().copy_from_slice(&rgba);
            return rotated;
        }
        buf
    }
}

fn preview_orientation(shot: &Shot, facts: &HeadFacts, state: Option<FileState>) -> u32 {
    if state.is_some_and(FileState::sidecar_absent) { facts.orientation.unwrap_or(1) }
    else { roll_thumb::preview_base_orientation(shot, facts).unwrap_or(1) }
}

type Gate = Arc<Mutex<Weak<Photo>>>;
#[derive(Default)]
struct Index {
    photos: HashMap<Key, (FileState, Gate)>,
    additions: usize,
    expensive: HashMap<(u64, usize), Weak<crate::work_room::Tile>>,
    changed: bool,
    #[cfg(test)] reads: usize,
}

#[derive(Clone, Default)]
pub(crate) struct Sources(Arc<Mutex<Index>>, Arc<std::sync::atomic::AtomicU32>);

impl Sources {
    pub fn set_detail_cap(&self, cap: u32) {
        self.1.store(cap, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn detail_cap(&self) -> u32 {
        self.1.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn expensive(&self, req: crate::support::ThumbReq, tile: &Arc<crate::work_room::Tile>) {
        let mut index = self.0.lock().unwrap_or_else(|e| e.into_inner());
        index.changed |= !index.expensive.contains_key(&(req.gen,req.idx));
        index.expensive.insert((req.gen,req.idx), Arc::downgrade(tile));
    }
    #[cfg(test)]
    pub fn yielded(&self, idx: usize) -> bool {
        self.0.lock().unwrap().expensive.get(&(0,idx)).and_then(Weak::upgrade)
            .is_some_and(|t| t.yielded.load(std::sync::atomic::Ordering::Acquire))
    }
    #[cfg(test)]
    pub fn retired(&self, idx: usize) -> bool {
        self.0.lock().unwrap().expensive.get(&(0,idx)).and_then(Weak::upgrade)
            .is_some_and(|t| t.retired.load(std::sync::atomic::Ordering::Acquire))
    }
    pub fn feed_changed(&self) -> bool {
        let mut index = self.0.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut index.changed)
    }
    pub fn visible_limit(&self, pending: &std::collections::HashSet<usize>, gen: u64, limit: usize) -> usize {
        let mut index = self.0.lock().unwrap_or_else(|e| e.into_inner());
        index.expensive.retain(|_,w| w.strong_count() != 0);
        limit + index.expensive.keys().filter(|(g,id)| *g == gen && pending.contains(id)).count()
    }

    #[cfg(test)]
    pub fn reads(&self) -> usize { self.0.lock().unwrap().reads }

    pub fn forget(&self, shot: &Shot) {
        if let Some(path) = crate::roll_thumbs::picture_path(shot) {
            self.0.lock().unwrap_or_else(|e| e.into_inner()).photos.retain(|key, _| key.path != path);
        }
    }

    /// A RAW-only Library tile has its own existing indexed RAW rendition. A live
    /// photo-view source already satisfies it, as it did before finished files shared a reader.
    pub fn try_cached(&self, shot: &Shot) -> Option<Arc<Photo>> {
        let path = crate::roll_thumbs::picture_path(shot)?;
        let key = Key {path:path.to_owned(),raw:!shot.has_jpg};
        let (stamp,gate) = self.0.lock().unwrap_or_else(|e| e.into_inner()).photos.get(&key)?.clone();
        let photo = gate.try_lock().ok()?.upgrade()?;
        (FileState::read(shot)? == stamp).then_some(photo)
    }

    pub fn cached(&self, shot: &Shot) -> Option<Arc<Photo>> {
        let key = Key { path: crate::roll_thumbs::picture_path(shot)?.to_owned(), raw: !shot.has_jpg };
        let (stamp, gate) = self.0.lock().unwrap_or_else(|e| e.into_inner()).photos.get(&key)?.clone();
        if FileState::read(shot)? != stamp { return None; }
        let photo = take(&gate)?.upgrade();
        photo
    }

    pub fn get(&self, shot: &Shot, pixels: u32) -> Result<Arc<Photo>, ThumbnailError> {
        let reader = roll_thumb::ThumbnailReader::current();
        self.get_with(shot, pixels, |state| Photo::read(shot, pixels, state, reader))
    }

    /// Read a local finished JPEG's stored picture. The normal base is shared through the same
    /// gate as the filmstrip and Library. This index holds no large-picture pixels.
    #[cfg(test)]
    pub(crate) fn camera_picture(&self, shot: &Shot, allowance: u64, busy: &std::cell::Cell<bool>)
        -> Result<Option<CameraPicture>, falcon_decode::DecodeError> {
        self.camera_or_main(shot, allowance, busy, &mut None)
    }

    pub(crate) fn camera_or_main(&self, shot: &Shot, allowance: u64, busy: &std::cell::Cell<bool>,
        main_input: &mut Option<falcon_decode::admission::Input>)
        -> Result<Option<CameraPicture>, falcon_decode::DecodeError> {
        let Some(path) = shot.jpg.as_deref().filter(|_| shot.has_jpg) else { return Ok(None); };
        if allowance == 0 || shot.sniffed.is_some_and(|kind| kind != SrcKind::Jpeg)
            || falcon_decode::file_is_cloud_placeholder(path) {
            return Ok(None);
        }
        let state = FileState::read(shot);
        let gate = state.map(|state| self.gate(Key { path: path.to_owned(), raw: false }, state));
        let mut slot = gate.as_ref().and_then(take);
        let cached = slot.as_deref().and_then(Weak::upgrade);
        // A thumbnail may have held the gate while the provider changed the file's state.
        if falcon_decode::file_is_cloud_placeholder(path) { return Ok(None); }
        let Ok(mut file) = File::open(path) else { return Ok(None); };
        // A changed header is an I/O failure. Only an allocation refusal defers the camera probe.
        let classify = |e| if falcon_decode::is_oom(&e) { falcon_decode::DecodeError::Oom } else { falcon_decode::DecodeError::Io };
        let Some(head) = falcon_decode::head::try_finished_preview_head(shot, &mut file)
            .map_err(classify)? else { return Ok(None); };
        let Some(main) = head.facts.preview.main_dims else { return Ok(None); };
        #[cfg(test)]
        crate::folder_opening::round245_detail_decoded(Some(path));
        let budget = crate::thumb_budget::shared_ref();
        let Some((picture, base, mut room)) = roll_thumb::try_camera_picture_budgeted(&mut file, &head.facts, cached.is_none(),
            allowance, |bytes| {
                let units = bytes.div_ceil(8);
                if units > budget.cap() { return None; }
                let permit = budget.try_on_screen(units);
                if permit.is_none() { busy.set(true); }
                permit
            }).map_err(classify)? else {
                *main_input = Some(falcon_decode::admission::Input { file, head });
                return Ok(None);
            };
        let orientation = preview_orientation(shot, &head.facts, state);
        let held = cached.or_else(|| base.map(|frame| {
            let photo = Arc::new(Photo::from_frame(frame, falcon_decode::DecodeRoute::Cpu, Some(orientation), Some(main)));
            if let Some(slot) = slot.as_mut() { **slot = Arc::downgrade(&photo); }
            photo
        }));
        // During handoff a Vec becomes an Arc and a frost mip can be made from it.
        let thumb_bytes = held.as_ref().map_or(0, |p| p.pixels.as_bytes().len());
        room.retain_bytes((2 * picture.rgba.len() + thumb_bytes) as u64 + 2 * u64::from(crate::BLUR_DIM).pow(2) * 4);
        Ok(Some(CameraPicture { frame: picture, orientation, source: main, thumbnail: held, room }))
    }

    /// The Library already knows the ranges and may still hold the file from its header read.
    /// Take that handle only on a source miss. For the upgrade, keep its
    /// exact reduced pixels or the original when it had to be read whole.
    pub fn get_from_head(&self, shot: &Shot, state: Option<FileState>, facts: &HeadFacts,
                         file: &mut Option<File>, reader: roll_thumb::ThumbnailReader,
                         mut upgrade: Option<PreviewUpgrade<'_>>, mut kept: Option<&mut Option<falcon_decode::KeptPicture>>,
                         soft: &mut dyn FnMut(State, Frame, u32)) -> Result<Arc<Photo>, ThumbnailError> {
        self.get_at(shot, state, |state| {
            let mut offered = false;
            if shot.has_jpg && roll_thumb::can_try_shared_preview(facts) {
                let path = shot.jpg.as_deref().ok_or_else(|| ThumbnailError::msg("missing finished picture"))?;
                if falcon_decode::file_is_cloud_placeholder(path) { return Err(ThumbnailError::msg("picture is online-only")); }
                if file.is_none() {
                    crate::head_service::source_opened();
                    *file = File::open(path).ok();
                    if let (Some(stamp), Some(open)) = (state, file.as_ref()) {
                        if !stamp.matches_picture(open) { return Err(ThumbnailError::msg("picture changed before thumbnail read")); }
                    }
                }
                if let Some(file) = file {
                    let pair = upgrade.as_mut().map(|(size, frame)| (*size, &mut **frame));
                    let mut send = |frame, turn| { offered = true; soft(State::Soft, frame, turn); };
                    if let Some(photo) = Photo::preview(shot, facts, file, state, Some(&mut send), pair)? {
                        return Ok(photo);
                    }
                }
            }
            if shot.has_jpg && !offered && self.detail_cap() != 0 {
                let orientation = std::cell::OnceCell::new();
                let frame = falcon_decode::first_picture::tile(shot, facts, file.as_mut(), reader,
                    self.detail_cap(), kept.as_deref_mut(), |frame| {
                        soft(State::Rough, frame, *orientation.get_or_init(|| roll_thumb::local_base_orientation(shot).unwrap_or(1)));
                    })?;
                if let Some(frame) = frame {
                    #[cfg(test)] MAIN_IMAGE_READS.set(MAIN_IMAGE_READS.get() + 1);
                    return Ok(Photo::from_frame(frame, falcon_decode::DecodeRoute::Cpu,
                        orientation.into_inner(), facts.preview.main_dims));
                }
            }
            if shot.has_jpg && facts.kind_by_bytes == Some(SrcKind::Jpeg) {
                if let Some(input) = file {
                    let frame = reader.main_jpeg_from_file(shot, input, crate::THUMB_DIM)?;
                    #[cfg(test)] MAIN_IMAGE_READS.set(MAIN_IMAGE_READS.get() + 1);
                    return Ok(Photo::from_frame(frame, falcon_decode::DecodeRoute::Cpu, None, facts.preview.main_dims));
                }
            }
            // A RAW-only rendition can come from a different embedded picture.
            let source_dims = if shot.has_jpg { facts.preview.main_dims } else { None };
            if shot.has_jpg && matches!(facts.kind_by_bytes.unwrap_or(shot.kind),
                SrcKind::Tiff | SrcKind::Png | SrcKind::Bmp | SrcKind::Gif)
            {
                if let (Some((size, _)), Some(kept)) = (upgrade, kept.as_deref_mut()) {
                    let long = size(preview_orientation(shot, facts, state)).side(source_dims.or(facts.stored_dims));
                    if let Some(frame) = falcon_decode::library_row_pair(shot, [crate::THUMB_DIM, long], kept)? {
                        #[cfg(test)] MAIN_IMAGE_READS.set(MAIN_IMAGE_READS.get() + 1);
                        let gamut = falcon_decode::try_frame_source_gamut(shot, frame.source)?;
                        return Ok(Photo::from_frame(Frame { rgba: frame.rgba, w: frame.w, h: frame.h, gamut },
                            frame.route, None, source_dims));
                    }
                }
            }
            // A TIFF outside the band reader keeps its existing whole-picture limit.
            let kept=kept.filter(|_| facts.kind_by_bytes.unwrap_or(shot.kind)!=SrcKind::Tiff ||
                source_dims.is_some_and(|(w,h)| (u64::from(w)*u64::from(h)).saturating_mul(11)
                    <=falcon_decode::admission::working_room()));
            Photo::read_original(shot, crate::THUMB_DIM, source_dims, reader, kept)
        })
    }

    fn get_with(&self, shot: &Shot, pixels: u32, read: impl FnOnce(Option<FileState>) -> Result<Photo, ThumbnailError>)
        -> Result<Arc<Photo>, ThumbnailError> {
        let state = (pixels == crate::THUMB_DIM).then(|| FileState::read(shot)).flatten();
        self.get_at(shot, state, read)
    }

    fn get_at(&self, shot: &Shot, state: Option<FileState>,
              read: impl FnOnce(Option<FileState>) -> Result<Photo, ThumbnailError>) -> Result<Arc<Photo>, ThumbnailError> {
        let Some(state) = state else { return read(None).map(Arc::new); };
        let path = crate::roll_thumbs::picture_path(shot).expect("stamped picture");
        let key = Key { path: path.to_owned(), raw: !shot.has_jpg };
        let gate = self.gate(key, state);
        // Not to be had here: this photo is read once more, unshared (the module's top).
        let Some(mut slot) = take(&gate) else { return read(Some(state)).map(Arc::new) };
        if let Some(photo) = slot.upgrade() { return Ok(photo); }
        let photo = Arc::new(read(Some(state))?);
        *slot = Arc::downgrade(&photo);
        drop(slot);
        #[cfg(test)] { self.0.lock().unwrap().reads += 1; }
        Ok(photo)
    }

    fn gate(&self, key: Key, state: FileState) -> Gate {
        let mut index = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, gate)) = index.photos.get(&key).filter(|(stored, _)| *stored == state) {
            return gate.clone();
        }
        // Sweep at geometric intervals. Held gates include in-flight empty reservations.
        if index.additions >= index.photos.len().max(128) / 2 {
            index.photos.retain(|_, (_, gate)| Arc::strong_count(gate) > 1
                || gate.lock().unwrap_or_else(|e| e.into_inner()).strong_count() > 0);
            index.additions = 0;
        }
        index.additions += 1;
        let gate = Gate::default();
        index.photos.insert(key, (state, gate.clone()));
        gate
    }
}

/// Whether this thread, while it waits inside rayon, can be handed ANOTHER whole job: a worker of a rayon pool with
/// more than one thread. (A pool of one thread that only its owner installs into, `prep_priority`'s, has no other job
/// to hand out; a plain thread sleeps.) Such a thread never waits for a photo's lock (the module's top).
fn runs_other_jobs_while_waiting() -> bool {
    rayon::current_thread_index().is_some() && rayon::current_num_threads() > 1
}

/// A photo's lock. `None`: it is taken and this thread must not wait for it ([`runs_other_jobs_while_waiting`]): the
/// holder may be a read further down this very stack, or a thread that is waiting for this one.
fn take(gate: &Gate) -> Option<std::sync::MutexGuard<'_, Weak<Photo>>> {
    if !falcon_decode::admission::active() && !runs_other_jobs_while_waiting() {
        return Some(gate.lock().unwrap_or_else(|e| e.into_inner()));
    }
    match gate.try_lock() {
        Ok(slot) => Some(slot),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

#[cfg(test)]
#[path = "shared_thumb_gate_tests.rs"]
mod gate_tests;

/// The Library retains the common pixel buffer directly when no presentation conversion
/// is required. A conversion for a different display is baked once and budgeted too.
pub(crate) struct Display {
    pub photo: Arc<Photo>,
    pub pixels: SharedPixelBuffer<Rgba8Pixel>,
}
impl Display {
    pub fn new(photo: Arc<Photo>, output: Gamut, turns: u8) -> Self {
        let pixels = photo.display(output, turns);
        Self { photo, pixels }
    }
    pub fn fit_atlas(&mut self, side: u32) {
        if self.pixels.width().max(self.pixels.height()) > side {
            let (bytes, w, h) = falcon_decode::downscale_rgba(self.pixels.as_bytes(), self.pixels.width(), self.pixels.height(), side);
            self.pixels = SharedPixelBuffer::new(w, h);
            self.pixels.make_mut_bytes().copy_from_slice(&bytes);
        }
    }
    pub fn bytes(&self) -> usize {
        self.pixels.as_bytes().len() + if self.pixels.as_bytes().as_ptr() == self.photo.pixels.as_bytes().as_ptr() {
            0
        } else { self.photo.pixels.as_bytes().len() }
    }
    pub fn frame(&self, output: Gamut) -> Frame {
        Frame { rgba: self.pixels.as_bytes().to_vec(), w: self.pixels.width(), h: self.pixels.height(), gamut: output }
    }
}
