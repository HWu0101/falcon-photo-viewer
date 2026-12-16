// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Falcon patch (FALCON-CHANGES.md, 1 December 2026, the lag round): a shadow's blurred shape is kept, so a shadow
//! whose colour changes is coloured again instead of being drawn and blurred again.
//!
//! Upstream makes a shadow's texture in three steps: the shape in white, the blur, and the colour laid over it
//! (`SourceIn`), all in the one texture, kept with the element for as long as nothing of it changes. The colour is
//! part of it, so a shadow whose colour fades (a tile's shadow under the pointer) was drawn and blurred again in every
//! frame of the fade: two textures made and deleted and the blur's passes, for each such shadow.
//!
//! Here the blurred shape before its colour (the MASK) is kept per geometry: the shadow's width, height, blur and
//! corner radii in real pixels. A shadow whose mask is kept copies it into a texture of its own and lays its colour
//! over the copy with upstream's own last step, so its pixels are the ones upstream's three steps give; nothing is
//! blurred. A mask is made when an element's shadow is made AGAIN with the same geometry (its colour is changing) and
//! no mask of that geometry is kept; a shadow made for the first time goes upstream's way and keeps nothing, so a
//! window of shadows at rest costs and holds what it did.
//!
//! What is kept is bounded: the masks used longest ago go while more than [`MASK_BYTES`] is kept; a mask larger than
//! a quarter of that is never kept, and none is kept when a mask used in the same frame would have to go for it (so
//! more geometries fading at once than the budget holds never take each other's place frame after frame): those
//! shadows go upstream's way. `picture_cache::release_kept_graphics` lets go of all of them.
//!
//! A mask is its geometry's only at the scale factor it was made at: how the rounded shape is cut into straight pieces
//! follows the scale factor (the canvas' settings in `lib.rs`), so the same size in real pixels at another scale is
//! another shape by a fraction of a pixel. Every mask goes when a frame starts at another scale factor
//! ([`ShadowMasks::begin_frame`]), where the renderer clears its item caches for the same reason.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use i_slint_core::graphics::boxshadowcache::BoxShadowOptions;

use crate::images::{Texture, TextureImporter};
use crate::itemrenderer::CanvasRc;
use crate::picture_cache::Keep;

/// At most this much (texture bytes) is kept in masks, the ones used longest ago going first. A tile's mask at
/// 3840 x 2160 and 150 % is about 0.2 MiB.
pub(crate) const MASK_BYTES: u64 = 4 << 20;

static BLURRED: AtomicU64 = AtomicU64::new(0);
static COLOURED: AtomicU64 = AtomicU64::new(0);
static KEPT_BYTES: AtomicU64 = AtomicU64::new(0);

/// Shadow shapes drawn and blurred since the process started (upstream's way does it for every shadow texture made).
pub fn shadows_blurred() -> u64 {
    BLURRED.load(Relaxed)
}

/// Shadow textures made from a kept mask since the process started: a copy and the colour, no blur.
pub fn shadows_coloured() -> u64 {
    COLOURED.load(Relaxed)
}

/// The bytes of the shadows' masks kept now (every window together).
pub fn shadow_masks_kept_bytes() -> u64 {
    KEPT_BYTES.load(Relaxed)
}

pub(crate) fn count_blurred() {
    BLURRED.fetch_add(1, Relaxed);
}

pub(crate) fn count_coloured() {
    COLOURED.fetch_add(1, Relaxed);
}

thread_local! {
    static ON: Cell<bool> = const { Cell::new(true) };
}

/// Whether shadows keep their masks (on by default). Off: upstream's way, every shadow texture drawn and blurred. For
/// Falcon's renderer rows (the two ways side by side, the "before" counts); the app never turns it off.
#[doc(hidden)]
pub fn set_shadow_masks(on: bool) {
    ON.with(|o| o.set(on));
}

pub(crate) fn on() -> bool {
    ON.with(Cell::get)
}

/// A shadow's geometry in real pixels: all that its mask is made from (its colour and its place are not).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape([u32; 7]);

impl Shape {
    pub(crate) fn of(o: &BoxShadowOptions) -> Self {
        Self([
            o.width.get().to_bits(),
            o.height.get().to_bits(),
            o.blur.get().to_bits(),
            o.radius.top_left.to_bits(),
            o.radius.top_right.to_bits(),
            o.radius.bottom_right.to_bits(),
            o.radius.bottom_left.to_bits(),
        ])
    }
}

struct Mask<R: femtovg::Renderer + TextureImporter> {
    shape: Shape,
    texture: Rc<Texture<R>>,
    bytes: u64,
    /// The frame that used it last.
    used: u64,
}

/// One window's kept masks (`FemtoVGRenderer::shadow_masks`), the one used last at the end.
pub struct ShadowMasks<R: femtovg::Renderer + TextureImporter> {
    masks: Vec<Mask<R>>,
    bytes: u64,
    /// The scale factor of the frames the masks were made in.
    scale: f32,
}

impl<R: femtovg::Renderer + TextureImporter> Default for ShadowMasks<R> {
    fn default() -> Self {
        Self { masks: Vec::new(), bytes: 0, scale: 0. }
    }
}

pub(crate) type ShadowMasksRc<R> = Rc<RefCell<ShadowMasks<R>>>;

/// A window's masks, registered for `release_kept_graphics`.
pub(crate) fn new_masks<R: femtovg::Renderer + TextureImporter + 'static>() -> ShadowMasksRc<R> {
    let masks: ShadowMasksRc<R> = Default::default();
    let keep: Rc<dyn Keep> = masks.clone();
    crate::picture_cache::register(Rc::downgrade(&keep));
    masks
}

impl<R: femtovg::Renderer + TextureImporter> Keep for RefCell<ShadowMasks<R>> {
    fn release_kept(&self) {
        // Busy (the canvas or the masks are borrowed): they stay for now.
        if let Ok(mut masks) = self.try_borrow_mut()
            && masks.masks.iter().all(|m| m.texture.deletable())
        {
            masks.clear();
        }
    }
}

/// A mask's bytes: RGBA8 and the stencil femtovg keeps beside a texture it renders into.
pub(crate) fn bytes(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height) * 5
}

/// Whether a mask of `bytes` may be kept.
pub(crate) fn fits(bytes: u64) -> bool {
    bytes <= MASK_BYTES / 4
}

impl<R: femtovg::Renderer + TextureImporter> ShadowMasks<R> {
    /// A frame starts at `scale`: at another scale factor than the masks were made at, every mask goes.
    pub(crate) fn begin_frame(&mut self, scale: f32) {
        if self.scale.to_bits() != scale.to_bits() {
            self.clear();
            self.scale = scale;
        }
    }

    /// The kept mask of `shape` on `canvas`, now the one used last (in `frame`).
    pub(crate) fn get(&mut self, shape: &Shape, canvas: &CanvasRc<R>, frame: u64) -> Option<Rc<Texture<R>>> {
        let at = self.masks.iter().position(|m| m.shape == *shape && m.texture.on_canvas(canvas))?;
        let mut mask = self.masks.remove(at);
        mask.used = frame;
        let texture = mask.texture.clone();
        self.masks.push(mask);
        Some(texture)
    }

    /// Whether a mask of `bytes` can be kept in `frame`: no mask this frame used has to go for it.
    pub(crate) fn room_for(&self, bytes: u64, frame: u64) -> bool {
        let mut kept = self.bytes + bytes;
        for m in &self.masks {
            if kept <= MASK_BYTES {
                break;
            }
            if m.used == frame {
                return false;
            }
            kept -= m.bytes;
        }
        true
    }

    /// Keeps `texture` as the mask of `shape`, made in `frame`. Returns the masks that had to go for it: the caller
    /// holds them until the frame's commands, which may draw from them, are flushed.
    #[must_use]
    pub(crate) fn insert(&mut self, shape: Shape, texture: Rc<Texture<R>>, bytes: u64, frame: u64) -> Vec<Rc<Texture<R>>> {
        self.masks.push(Mask { shape, texture, bytes, used: frame });
        self.bytes += bytes;
        KEPT_BYTES.fetch_add(bytes, Relaxed);
        let mut gone = Vec::new();
        while self.bytes > MASK_BYTES && self.masks.len() > 1 {
            let old = self.masks.remove(0);
            self.bytes -= old.bytes;
            KEPT_BYTES.fetch_sub(old.bytes, Relaxed);
            gone.push(old.texture);
        }
        gone
    }

    /// Lets go of every mask (the window's caches are cleared, its canvas replaced or gone).
    pub(crate) fn clear(&mut self) {
        KEPT_BYTES.fetch_sub(self.bytes, Relaxed);
        self.bytes = 0;
        self.masks.clear();
    }
}

impl<R: femtovg::Renderer + TextureImporter> Drop for ShadowMasks<R> {
    fn drop(&mut self) {
        KEPT_BYTES.fetch_sub(self.bytes, Relaxed);
    }
}
