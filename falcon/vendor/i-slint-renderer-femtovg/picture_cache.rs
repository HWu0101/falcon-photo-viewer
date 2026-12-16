// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Falcon patch (FALCON-CHANGES.md, 1 December 2026, the lag round): one texture on the graphics card for each
//! run-time picture, shared by every element that shows it and kept for a while after the last one let go.
//!
//! A run-time picture is an image made from pixels in memory (`Image::from_rgba8`, `from_rgb8`,
//! `from_rgba8_premultiplied`): every thumbnail, cover and preview Falcon hands to Slint. Slint gives such an image no
//! cache key (`ImageCacheKey::Invalid`), so upstream uploads a texture for each ELEMENT that shows it and deletes it
//! with the element: an element made again, a row written again and a list rebuilt or reopened each uploaded again
//! what was on the card a frame earlier, inside the frame being drawn, and the same photo in the filmstrip, the grid
//! and the Review panel was three textures.
//!
//! Here a window keeps one texture per PIXEL BUFFER. The key is the buffer's identity: the address of its pixels, its
//! size and its pixel format (with the sampling and tiling the element asks for, which are texture flags). The entry
//! holds a clone of the buffer, and that is what makes the address an identity: the pixels cannot be freed while the
//! entry lives, so no other buffer can be given that address, and they cannot be changed in place (a shared buffer is
//! copied on write). When the entry goes, the buffer is let go with it, and a later buffer at the same address finds
//! no entry.
//!
//! A texture is IN USE while an element's cache entry holds it. At the end of each frame the textures no element
//! holds any more become KEPT, in the order they were let go, and the oldest kept go while more than the budget
//! ([`KEEP_BYTES`]) is kept; a kept texture that is asked for again is in use again without an upload. So a menu or a
//! panel opened again, a row scrolled back and a list rebuilt reuse what is on the card. Two kinds are not kept:
//! - a picture whose buffer NOBODY ELSE HOLDS any more (the entry's own handle is the last, [`owners`]): nobody can
//!   ask for that buffer again, so its texture and its pixels would be held for nothing. It goes at the end of the
//!   frame in which that is first so, whether it was just let go or kept already. So the frames of an animated
//!   picture that was left, and a picture unpacked into a new buffer for each showing, do not fill the keep, and the
//!   keep never holds pixels in ordinary memory that the application has let go of;
//! - a picture larger than an eighth of the budget (it goes with its last element, as upstream's does): the keep is
//!   there for the many small pictures that come back, and one large picture let go would push all of them out.
//!
//! A window at rest draws no frame and keeps what its last frame left; [`release_kept_graphics`] lets go of everything
//! kept at once (Falcon's background release and memory-pressure shed call it). Called while a frame is being drawn
//! (between its item walk and its flush, where a queued command may still name a texture only the keep holds), it is
//! done after that frame's flush ([`drawing`]).
//!
//! Nothing drawn changes: the texture is made by the same call with the same flags as upstream's, from the same
//! pixels (`Texture::new_from_image`).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use i_slint_core::ImageInner;
use i_slint_core::graphics::{ImageCacheKey, SharedImageBuffer, SharedPixelBuffer};
use i_slint_core::items::{ImageRendering, ImageTiling};

use crate::images::{Texture, TextureImporter};
use crate::itemrenderer::CanvasRc;

/// At most this much (texture bytes) is kept for pictures no element shows any more, the oldest let go first. A kept
/// picture's pixels are in memory because the application still holds that buffer, not because of the keep (a
/// picture nobody else holds is not kept). 24 MiB is 144 thumbnails of 256 x 170 (a folder menu or a Folders panel of 82 folders, scrolled
/// from end to end, is 82) or 40 covers of 480 x 320 (more than two rows of a front page at 3840 x 2160); measured for
/// Falcon on 1 December 2026 (FALCON-CHANGES.md).
pub const KEEP_BYTES: u64 = 24 << 20;

static CREATED: AtomicU64 = AtomicU64::new(0);
static CREATED_BYTES: AtomicU64 = AtomicU64::new(0);
static SHARED: AtomicU64 = AtomicU64::new(0);
static KEPT_BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE_BYTES: AtomicU64 = AtomicU64::new(0);
static TWINS: AtomicU64 = AtomicU64::new(0);
static BUDGET: AtomicU64 = AtomicU64::new(KEEP_BYTES);

/// Textures created for run-time pictures since the process started (each is one upload inside a frame).
pub fn pictures_created() -> u64 {
    CREATED.load(Relaxed)
}

/// The bytes of the textures counted by [`pictures_created`] (four a pixel).
pub fn pictures_created_bytes() -> u64 {
    CREATED_BYTES.load(Relaxed)
}

/// Times an element took a run-time picture's texture that was already on the card (an upload not made).
pub fn pictures_shared() -> u64 {
    SHARED.load(Relaxed)
}

/// The bytes of the run-time pictures' textures kept now though no element shows them (every window together).
pub fn pictures_kept_bytes() -> u64 {
    KEPT_BYTES.load(Relaxed)
}

/// The bytes of every run-time picture's texture alive now, in use or kept (every window together).
pub fn pictures_live_bytes() -> u64 {
    LIVE_BYTES.load(Relaxed)
}

/// With [`set_picture_twin_check`] on: textures created for a buffer whose pixels were already on the card under
/// ANOTHER buffer (a call site that copies the same pixels into a new buffer defeats the sharing). For Falcon's rows
/// and measurements; the app never turns the check on.
#[doc(hidden)]
pub fn pictures_twins() -> u64 {
    TWINS.load(Relaxed)
}

/// The keep's budget in bytes (`None`: [`KEEP_BYTES`]). For Falcon's renderer rows; the app never calls it.
#[doc(hidden)]
pub fn set_picture_keep_bytes(bytes: Option<u64>) {
    BUDGET.store(bytes.unwrap_or(KEEP_BYTES), Relaxed);
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(true) };
    static TWIN_CHECK: Cell<bool> = const { Cell::new(false) };
    static KEEPS: RefCell<Vec<Weak<dyn Keep>>> = const { RefCell::new(Vec::new()) };
    static RELEASES: Cell<u64> = const { Cell::new(0) };
    /// The frames being drawn on this thread now (a frame: from its item walk until its commands are flushed).
    static DRAWING: Cell<u32> = const { Cell::new(0) };
    /// A release was asked for while a frame was being drawn; it is done after that frame's flush.
    static RELEASE_ASKED: Cell<bool> = const { Cell::new(false) };
}

/// Whether run-time pictures share and keep their textures (on by default). Off: upstream's way, a texture for each
/// element, deleted with it. For Falcon's renderer rows (the two ways side by side, the "before" counts); the app
/// never turns it off.
#[doc(hidden)]
pub fn set_shared_pictures(on: bool) {
    ON.with(|o| o.set(on));
}

/// Turns the count of [`pictures_twins`] on or off on this thread (it hashes each new picture's pixels).
#[doc(hidden)]
pub fn set_picture_twin_check(on: bool) {
    TWIN_CHECK.with(|o| o.set(on));
}

/// What a window keeps on the card for reuse and can let go at once.
pub(crate) trait Keep {
    fn release_kept(&self);
}

/// Registers a window's keep for [`release_kept_graphics`].
pub(crate) fn register(keep: Weak<dyn Keep>) {
    KEEPS.with(|k| {
        let mut k = k.borrow_mut();
        k.retain(|w| w.strong_count() > 0);
        k.push(keep);
    });
}

/// Lets go of everything this thread's windows keep on the card only for reuse: the run-time pictures no element
/// shows any more and the shadows' kept masks (`shadow_masks.rs`). What an element shows stays. For the application's
/// memory releases (a window in the background or minimised draws no frame, so nothing would be trimmed). It is done
/// now, unless a frame is being drawn on this thread (a call from a rendering callback): a command queued in that
/// frame may name a texture that only the keep holds, so the release is then done after that frame's flush
/// ([`Drawing::flushed`]).
pub fn release_kept_graphics() {
    RELEASES.with(|r| r.set(r.get() + 1));
    if DRAWING.with(Cell::get) > 0 {
        RELEASE_ASKED.with(|a| a.set(true));
        return;
    }
    release_now();
}

fn release_now() {
    RELEASE_ASKED.with(|a| a.set(false));
    let keeps: Vec<Rc<dyn Keep>> = KEEPS.with(|k| k.borrow().iter().filter_map(Weak::upgrade).collect());
    for keep in keeps {
        keep.release_kept();
    }
}

/// A frame being drawn on this thread: made before the frame's item walk, [`Drawing::flushed`] after its commands
/// were flushed and submitted. While one lives, [`release_kept_graphics`] only notes that it was asked.
pub(crate) struct Drawing(());

/// A frame's drawing starts.
pub(crate) fn drawing() -> Drawing {
    DRAWING.with(|d| d.set(d.get() + 1));
    Drawing(())
}

impl Drawing {
    /// The frame's commands are flushed and submitted: a release asked for while it was drawn is done now. (A frame
    /// that ended early, without its flush, leaves the asked release to the next frame's flush or the next call.)
    pub(crate) fn flushed(self) {
        drop(self);
        if DRAWING.with(Cell::get) == 0 && RELEASE_ASKED.with(Cell::get) {
            release_now();
        }
    }
}

impl Drop for Drawing {
    fn drop(&mut self) {
        DRAWING.with(|d| d.set(d.get() - 1));
    }
}

/// Calls of [`release_kept_graphics`] on this thread. For the application's own rows (that its memory releases call
/// it); the app never reads it.
#[doc(hidden)]
pub fn kept_graphics_releases() -> u64 {
    RELEASES.with(Cell::get)
}

/// A run-time picture's texture went (`Texture`'s drop).
pub(crate) fn gone(bytes: u64) {
    LIVE_BYTES.fetch_sub(bytes, Relaxed);
}

/// A pixel buffer's identity and what its texture is made with.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    data: usize,
    width: u32,
    height: u32,
    format: u8,
    rendering: ImageRendering,
    tiling: (ImageTiling, ImageTiling),
}

/// The same pixels, whatever buffer holds them (the twin check): a hash of the bytes, and the size.
type Pixels = (u64, u32, u32, u8);

struct Entry<R: femtovg::Renderer + TextureImporter> {
    texture: Rc<Texture<R>>,
    /// The picture's own buffer. Held so that its pixels stay where they are, unchanged, while this entry lives: the
    /// key is their address. When this handle is the last one ([`owners`]), nobody can ask for the buffer again.
    buffer: SharedImageBuffer,
    bytes: u64,
    /// Kept (no element holds the texture) since this stamp; None: in use.
    kept: Option<u64>,
    twin: Option<Pixels>,
}

/// One window's run-time pictures on the card (`FemtoVGRenderer::picture_cache`).
pub struct PictureCache<R: femtovg::Renderer + TextureImporter> {
    map: HashMap<Key, Entry<R>>,
    /// The kept entries in the order they were let go, as (stamp, key). An entry taken again, or gone, leaves its line
    /// behind; a line counts only while the entry's stamp is its own.
    order: VecDeque<(u64, Key)>,
    kept_bytes: u64,
    stamp: u64,
    twins: HashMap<Pixels, u32>,
}

impl<R: femtovg::Renderer + TextureImporter> Default for PictureCache<R> {
    fn default() -> Self {
        Self { map: HashMap::new(), order: VecDeque::new(), kept_bytes: 0, stamp: 0, twins: HashMap::new() }
    }
}

pub(crate) type PictureCacheRc<R> = Rc<RefCell<PictureCache<R>>>;

/// A window's cache, registered for [`release_kept_graphics`].
pub(crate) fn new_cache<R: femtovg::Renderer + TextureImporter + 'static>() -> PictureCacheRc<R> {
    let cache: PictureCacheRc<R> = Default::default();
    let keep: Rc<dyn Keep> = cache.clone();
    register(Rc::downgrade(&keep));
    cache
}

impl<R: femtovg::Renderer + TextureImporter> Keep for RefCell<PictureCache<R>> {
    fn release_kept(&self) {
        // Busy (called from inside a frame's drawing): the frame's own trim follows.
        if let Ok(mut cache) = self.try_borrow_mut() {
            cache.note_released(0);
            cache.trim(0);
        }
    }
}

/// The identity of a run-time picture's buffer: the address of its pixels, its size and its format. None for every
/// other image (one with a cache key, an SVG, a texture, an empty buffer): those go upstream's way.
fn identity(image: &ImageInner) -> Option<(usize, u32, u32, u8, &SharedImageBuffer)> {
    let ImageInner::EmbeddedImage { cache_key: ImageCacheKey::Invalid, buffer } = image else {
        return None;
    };
    let (data, format) = match buffer {
        SharedImageBuffer::RGB8(b) => (b.as_slice().as_ptr() as usize, 0),
        SharedImageBuffer::RGBA8(b) => (b.as_slice().as_ptr() as usize, 1),
        SharedImageBuffer::RGBA8Premultiplied(b) => (b.as_slice().as_ptr() as usize, 2),
    };
    let (width, height) = (buffer.width(), buffer.height());
    (width > 0 && height > 0).then_some((data, width, height, format, buffer))
}

/// How many handles there are to `buffer`'s pixels, the caller's own included; None when it cannot be told.
///
/// Slint's shared buffers count their handles, but have no function that says the count and no weak handle. The
/// count is read where it stands: `SharedPixelBuffer`, `SharedVector` and the vector's header are `#[repr(C)]` in
/// i-slint-core 1.17.0 (`graphics/image.rs`, `sharedvector.rs`; it is the layout Slint's C++ interface reads), and
/// this crate is that version's renderer. What is read is checked against the buffer's own size first, so a header
/// that is not where this says answers None, and the picture is then kept as any other.
fn owners(buffer: &SharedImageBuffer) -> Option<isize> {
    /// `SharedVectorHeader` (sharedvector.rs).
    #[repr(C)]
    struct Header {
        refcount: std::sync::atomic::AtomicIsize,
        size: usize,
        capacity: usize,
    }
    /// `SharedPixelBuffer<Pixel>` (graphics/image.rs): its `data` is a `SharedVector<Pixel>`, one pointer to the header.
    #[repr(C)]
    struct Buffer {
        width: u32,
        height: u32,
        data: std::ptr::NonNull<Header>,
    }
    fn of<Pixel>(buffer: &SharedPixelBuffer<Pixel>) -> Option<isize> {
        const {
            assert!(
                size_of::<SharedPixelBuffer<Pixel>>() == size_of::<Buffer>()
                    && align_of::<SharedPixelBuffer<Pixel>>() == align_of::<Buffer>()
            )
        };
        let pixels = buffer.width() as usize * buffer.height() as usize;
        // SAFETY: `buffer` is a live handle, so its vector's header is allocated and stays so for this call. A
        // `SharedPixelBuffer` is `#[repr(C)]` { u32, u32, SharedVector }, a `SharedVector` is `#[repr(C)]` { NonNull
        // to its header } and the header is `#[repr(C)]` { atomic isize, usize, usize } (i-slint-core 1.17.0); the
        // sizes are asserted above. The count is read as an atomic, as its other handles on other threads change
        // it; `size` and `capacity` are written only through a handle that is the only one, which `buffer`'s holder
        // does not do here.
        unsafe {
            let header = (*std::ptr::from_ref(buffer).cast::<Buffer>()).data.as_ptr();
            ((*header).size == pixels && (*header).capacity >= pixels)
                .then(|| (*header).refcount.load(std::sync::atomic::Ordering::Acquire))
        }
    }
    match buffer {
        SharedImageBuffer::RGB8(b) => of(b),
        SharedImageBuffer::RGBA8(b) => of(b),
        SharedImageBuffer::RGBA8Premultiplied(b) => of(b),
    }
}

fn pixels_of(buffer: &SharedImageBuffer, format: u8) -> Pixels {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(match buffer {
        SharedImageBuffer::RGB8(b) => b.as_bytes(),
        SharedImageBuffer::RGBA8(b) => b.as_bytes(),
        SharedImageBuffer::RGBA8Premultiplied(b) => b.as_bytes(),
    });
    (h.finish(), buffer.width(), buffer.height(), format)
}

/// The upload itself, upstream's call, counted.
fn upload<R: femtovg::Renderer + TextureImporter>(
    image: &ImageInner,
    canvas: &CanvasRc<R>,
    rendering: ImageRendering,
    tiling: (ImageTiling, ImageTiling),
    bytes: u64,
) -> Option<Rc<Texture<R>>> {
    let mut texture = Texture::new_from_image(image, canvas, None, rendering, tiling)?;
    Rc::get_mut(&mut texture).expect("a texture just made has one owner").picture_bytes = bytes;
    CREATED.fetch_add(1, Relaxed);
    CREATED_BYTES.fetch_add(bytes, Relaxed);
    LIVE_BYTES.fetch_add(bytes, Relaxed);
    Some(texture)
}

impl<R: femtovg::Renderer + TextureImporter> PictureCache<R> {
    /// The texture of a run-time picture for an element that draws it with `rendering` and `tiling`: the one on the
    /// card when this buffer has one, or a new one. The outer None: `image` is no run-time picture (the caller goes
    /// upstream's way); the inner None: the upload failed.
    pub(crate) fn texture(
        &mut self,
        image: &ImageInner,
        canvas: &CanvasRc<R>,
        rendering: ImageRendering,
        tiling: (ImageTiling, ImageTiling),
    ) -> Option<Option<Rc<Texture<R>>>> {
        let (data, width, height, format, buffer) = identity(image)?;
        let bytes = u64::from(width) * u64::from(height) * 4;
        if !ON.with(Cell::get) {
            return Some(upload(image, canvas, rendering, tiling, bytes));
        }
        let key = Key { data, width, height, format, rendering, tiling };
        if let Some(e) = self.map.get_mut(&key) {
            if e.texture.on_canvas(canvas) {
                if e.kept.take().is_some() {
                    self.kept_bytes -= e.bytes;
                    KEPT_BYTES.fetch_sub(e.bytes, Relaxed);
                }
                SHARED.fetch_add(1, Relaxed);
                return Some(Some(e.texture.clone()));
            }
            // A texture of a canvas that was replaced is not this canvas's to draw.
            self.remove(&key);
        }
        let Some(texture) = upload(image, canvas, rendering, tiling, bytes) else {
            return Some(None);
        };
        let twin = TWIN_CHECK.with(Cell::get).then(|| pixels_of(buffer, format));
        if let Some(pixels) = twin {
            let n = self.twins.entry(pixels).or_insert(0);
            if *n > 0 {
                TWINS.fetch_add(1, Relaxed);
            }
            *n += 1;
        }
        self.map.insert(key, Entry { texture: texture.clone(), buffer: buffer.clone(), bytes, kept: None, twin });
        Some(Some(texture))
    }

    /// The end of a frame: the textures no element holds any more are kept from now (or gone: `note_released`), and
    /// the oldest kept go while more than the budget is kept.
    pub(crate) fn end_frame(&mut self) {
        let budget = BUDGET.load(Relaxed);
        self.note_released(budget);
        self.trim(budget);
    }

    /// The textures no element holds. One whose buffer nobody else holds any more is gone at once, kept already or
    /// not (nobody can ask for it again); of the others, the ones just let go are kept from now, or gone at once
    /// when larger than an eighth of `budget`.
    fn note_released(&mut self, budget: u64) {
        let gone: Vec<Key> = self
            .map
            .iter()
            .filter(|(_, e)| {
                Rc::strong_count(&e.texture) == 1
                    && e.texture.deletable()
                    && (owners(&e.buffer) == Some(1) || (e.kept.is_none() && e.bytes > budget / 8))
            })
            .map(|(key, _)| *key)
            .collect();
        for key in &gone {
            self.remove(key);
        }
        for (key, e) in &mut self.map {
            if e.kept.is_none() && Rc::strong_count(&e.texture) == 1 {
                self.stamp += 1;
                e.kept = Some(self.stamp);
                self.order.push_back((self.stamp, *key));
                self.kept_bytes += e.bytes;
                KEPT_BYTES.fetch_add(e.bytes, Relaxed);
            }
        }
    }

    fn trim(&mut self, budget: u64) {
        while self.kept_bytes > budget {
            let Some((stamp, key)) = self.order.pop_front() else { break };
            let Some(e) = self.map.get(&key) else { continue };
            if e.kept != Some(stamp) {
                continue;
            }
            if !e.texture.deletable() {
                // The canvas is busy: this one waits for the next trim.
                self.order.push_front((stamp, key));
                break;
            }
            self.remove(&key);
        }
        if self.order.len() > 2 * self.map.len() + 64 {
            let map = &self.map;
            self.order.retain(|(stamp, key)| map.get(key).is_some_and(|e| e.kept == Some(*stamp)));
        }
    }

    fn remove(&mut self, key: &Key) {
        let Some(e) = self.map.remove(key) else { return };
        if e.kept.is_some() {
            self.kept_bytes -= e.bytes;
            KEPT_BYTES.fetch_sub(e.bytes, Relaxed);
        }
        if let Some(pixels) = e.twin
            && let Some(n) = self.twins.get_mut(&pixels)
        {
            *n -= 1;
            if *n == 0 {
                self.twins.remove(&pixels);
            }
        }
    }

    /// Lets go of every entry (the window's caches are cleared, its canvas replaced or gone). A texture an element
    /// still holds lives on with that element, as upstream's does.
    pub(crate) fn clear(&mut self) {
        KEPT_BYTES.fetch_sub(self.kept_bytes, Relaxed);
        self.kept_bytes = 0;
        self.order.clear();
        self.twins.clear();
        self.map.clear();
    }
}

impl<R: femtovg::Renderer + TextureImporter> Drop for PictureCache<R> {
    fn drop(&mut self) {
        KEPT_BYTES.fetch_sub(self.kept_bytes, Relaxed);
    }
}
