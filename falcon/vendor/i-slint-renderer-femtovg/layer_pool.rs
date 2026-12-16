// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Falcon patch (FALCON-CHANGES.md, 27 November 2026, the Review jump list's zoom): the textures layers let go,
//! kept by exact size for the next layer of that size.
//!
//! A layer (a clip with a radius, an opacity, a cached `Layer`) draws its children into a texture of its own size.
//! Slint reuses that texture while the size stays the same; a layer whose size changes got a new texture and the old
//! one was deleted, in the same frame. The jump list's entries change size in every frame of the zoom, so every frame
//! made and deleted a colour texture and the stencil texture femtovg keeps for it, for each entry the zoom touched:
//! about a quarter of the interface thread's time at 4K (the profile of 27 November 2026), and the deletion is the
//! graphics kernel's free that waits while photos upload. The sizes come back (each entry passes through the same
//! sizes as its neighbour did a moment before, and again on the way back), so a texture let go is kept here, by its
//! exact size, and the next layer of that size draws into it.
//!
//! Nothing drawn changes: a kept texture is the size a new one would be, created with the same flags, and a layer
//! clears its whole texture before drawing (`render_into_layer`), as it does when it redraws into its own texture.
//! What is kept is bounded: at the start of each frame the oldest textures not taken again within [`KEEP`] go (a few
//! a frame, [`TRIM_PER_FRAME`]), and at most [`MAX_BYTES`] are kept (the oldest go first). A window at rest draws no frame, so it keeps what its last frames let
//! go (never more than [`MAX_BYTES`]) until its next frame.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use i_slint_core::graphics::IntSize;

use crate::itemrenderer::CanvasRc;

/// A kept texture goes when it has not been taken again for this long.
pub(crate) const KEEP: Duration = Duration::from_millis(1000);
/// At most this much is kept (a texture's colour bytes and its stencil's), the oldest going first.
pub(crate) const MAX_BYTES: u64 = 32 << 20;
/// At most this many aged textures go at the start of one frame.
pub(crate) const TRIM_PER_FRAME: usize = 2;

struct Kept {
    id: femtovg::ImageId,
    size: IntSize,
    since: Instant,
}

fn bytes(size: IntSize) -> u64 {
    // RGBA8 and the stencil femtovg keeps beside a texture it renders into.
    u64::from(size.width) * u64::from(size.height) * 5
}

/// One window's kept layer textures (`FemtoVGRenderer::layer_pool`).
pub struct LayerPool<R: femtovg::Renderer> {
    kept: Vec<Kept>,
    bytes: u64,
    canvas: Option<CanvasRc<R>>,
}

/// Counters for Falcon's renderer rows, on this thread since it started or since [`reset_layer_textures`]: textures
/// created for layers, layers that took a kept texture, textures the pool let go, and textures kept now (this thread's
/// pools together). Not used by the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerTextures {
    pub created: u64,
    pub taken: u64,
    pub deleted: u64,
    pub kept: u64,
}

thread_local! {
    static COUNTS: std::cell::Cell<LayerTextures> = const { std::cell::Cell::new(LayerTextures { created: 0, taken: 0, deleted: 0, kept: 0 }) };
    static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Whether layers keep the textures they let go (on by default). For Falcon's renderer rows (upstream's way beside
/// this one, frame by frame, and the falsifier); the app never turns it off.
pub fn set_layer_pool(on: bool) {
    ON.with(|o| o.set(on));
}

pub(crate) fn on() -> bool {
    ON.with(std::cell::Cell::get)
}

fn count(f: impl FnOnce(&mut LayerTextures)) {
    COUNTS.with(|c| {
        let mut v = c.get();
        f(&mut v);
        c.set(v);
    });
}

/// The counters (see [`LayerTextures`]).
pub fn layer_textures() -> LayerTextures {
    COUNTS.with(std::cell::Cell::get)
}

/// Zeroes the counters.
pub fn reset_layer_textures() {
    COUNTS.with(|c| c.set(LayerTextures::default()));
}

/// A texture was created for a layer (`Texture::for_layer`).
pub(crate) fn count_created() {
    count(|v| v.created += 1);
}

impl<R: femtovg::Renderer> Default for LayerPool<R> {
    fn default() -> Self {
        Self { kept: Vec::new(), bytes: 0, canvas: None }
    }
}

pub type LayerPoolRc<R> = Rc<RefCell<LayerPool<R>>>;

impl<R: femtovg::Renderer> LayerPool<R> {
    /// A kept texture of exactly `size`, the most recently kept first.
    pub(crate) fn take(&mut self, size: IntSize) -> Option<femtovg::ImageId> {
        let at = self.kept.iter().rposition(|k| k.size == size)?;
        let k = self.kept.remove(at);
        self.bytes -= bytes(k.size);
        count(|v| {
            v.taken += 1;
            v.kept = v.kept.saturating_sub(1);
        });
        Some(k.id)
    }

    /// Keeps a texture a layer let go (`Texture`'s drop). Over [`MAX_BYTES`], the oldest go at once.
    pub(crate) fn keep(pool: &LayerPoolRc<R>, canvas: &CanvasRc<R>, id: femtovg::ImageId, size: IntSize) {
        let mut p = pool.borrow_mut();
        if p.canvas.as_ref().is_some_and(|c| !Rc::ptr_eq(c, canvas)) {
            // Another canvas's textures are not this one's to keep (a canvas made afresh): let them go.
            p.release_all();
        }
        p.canvas = Some(canvas.clone());
        p.kept.push(Kept { id, size, since: Instant::now() });
        p.bytes += bytes(size);
        count(|v| v.kept += 1);
        while p.bytes > MAX_BYTES && !p.kept.is_empty() {
            if !p.delete(p.kept[0].id) {
                break;
            }
            let k = p.kept.remove(0);
            p.bytes -= bytes(k.size);
        }
    }

    /// The start of a frame: lets go of the oldest textures not taken within [`KEEP`], at most [`TRIM_PER_FRAME`] (a
    /// deletion is the graphics kernel's free, which can wait while the GPU is busy: a frame never deletes more than a
    /// zooming layer's frame did before).
    pub(crate) fn begin_frame(&mut self, now: Instant) {
        let mut i = 0;
        let mut deleted = 0;
        while i < self.kept.len() && deleted < TRIM_PER_FRAME {
            if now.saturating_duration_since(self.kept[i].since) >= KEEP && self.delete(self.kept[i].id) {
                deleted += 1;
                let k = self.kept.remove(i);
                self.bytes -= bytes(k.size);
            } else {
                i += 1;
            }
        }
    }

    /// Deletes a kept texture from its canvas; false when the canvas is busy (it stays kept, for the next trim).
    fn delete(&self, id: femtovg::ImageId) -> bool {
        let Some(c) = &self.canvas else { return true };
        let Ok(mut c) = c.try_borrow_mut() else { return false };
        c.delete_image(id);
        count(|v| {
            v.deleted += 1;
            v.kept = v.kept.saturating_sub(1);
        });
        true
    }

    /// Lets go of everything kept (the window's caches are cleared, a scale changed).
    pub(crate) fn release_all(&mut self) {
        let kept = std::mem::take(&mut self.kept);
        self.kept = kept.into_iter().filter(|k| !self.delete(k.id)).collect();
        self.bytes = self.kept.iter().map(|k| bytes(k.size)).sum();
    }

    /// The canvas goes (its textures go with it): forget what is kept without deleting it.
    pub(crate) fn forget(&mut self) {
        let n = self.kept.len() as u64;
        count(|v| v.kept = v.kept.saturating_sub(n));
        self.kept.clear();
        self.bytes = 0;
        self.canvas = None;
    }
}

impl<R: femtovg::Renderer> Drop for LayerPool<R> {
    fn drop(&mut self) {
        // The renderer goes, and its canvas with it (the kept textures go with the canvas).
        self.forget();
    }
}
