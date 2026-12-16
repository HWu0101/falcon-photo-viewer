//! LGLASS (25 November 2026): THE EASED DARKNESS, THE HOST'S PART. For the glass of the Library's surfaces while photos
//! move under it the owner chose (15 November 2026): "It eases: it darkens quickly and clears slowly." (The rejected
//! choice: "It changes at once: always exactly as dark as needed. It may flicker darker and lighter as photos pass.")
//!
//! The engine (`falcon_gpu::glass`, `GlassParams::ease`) keeps each eased surface's shown transmission in a slot of its
//! own and, in each draw, steps it toward the transmission it measures under the surface in that frame: by `k_dark`
//! while the glass darkens (the target falls), by `k_clear` while it clears; within its snap it lands on the target. It
//! writes the distance left (the residual) beside it. This module is what the window adds:
//! - which surfaces ease: [`Surface::eases`] (the Library's five; every other surface draws exactly as before);
//! - each one's fixed slot: its `GlassId`'s number ([`slot_of`]);
//! - this frame's two steps from the time since that surface was last drawn, at most [`STEP_MAX`] ([`steps`]);
//! - when a surface takes its target at once ([`Ease::request`]): its first frame after a frame it was not drawn in (no
//!   slot or no size, a fallback, or its picture faded to nothing), and after the window's scale changed;
//! - the residuals read back through a small ring of buffers, as the soft edge reads its means (`soft_edge_wire`): a
//!   frame that drew an eased surface copies the engine's residual row after that draw; the tick maps and reads it
//!   ([`Ease::collect`]) and asks for a frame when a darkness is still moving; after each frame the window asks for the
//!   next while one drawn in it is still moving by the last read, or while a read that may show a new movement is still
//!   on its way ([`Ease::asks_next`]). Once all are settled and no such read is on its way, nothing asks.
//! - WHICH READS ASK (IDLEDRAW, 27 November 2026): a read asks for the frames until it arrives only when it was taken in
//!   a frame something outside the glass asked for (a scroll, a thumbnail landing, the pointer: what lies under the
//!   glass may have changed), or while the ease was moving by the last read. A frame that is no change under the glass
//!   ([`Ease::no_change`]: one the glass asked for itself, the ease's or the soft edge's after a frame or from the tick,
//!   and a paint nobody asked for, which Windows delivers after a present) takes a read that asks for nothing unless the
//!   ease is moving. So the frames never feed themselves: not alone, not between the ease and the soft edge's own
//!   read-backs (each of which asks a frame for its own reads), not with the platform's paint after each present. Each
//!   waiting lasts until the read it waits for is taken (a frame or two). Without it the darkness paused at a scroll's
//!   last frame until the tick took the read: with the Library drawing no frame of its own when idle, nothing else
//!   asked for one. The main session (for the owner, 27 November 2026): "While a measurement the ease asked for is still
//!   on its way back, the ease asks for the next frame, so the glass's darkness never pauses on a frame nobody asked
//!   for." The rows: `library_glass_tests::ease_wait` (a change under the glass keeps the frames until the ease has
//!   settled; the glass's own frames make the ease ask nothing).
//!
//! "Interface motion" off does not stop it, as the soft edge's tone and its shade below the bar ease with it off (its
//! scope, `logic.md`: "Panel, toast and full-screen transitions. Control animations are unaffected.").

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use falcon_gpu::glass::{self, ShapeEase};
use slint::wgpu_29::wgpu;

use super::Surface;
use crate::glass_registry::GlassId;

/// The darkening's time constant: it reaches within 5 % of a darker target in three of them, 0.2 s, as the soft edge's
/// tone (`soft_edge_wire::TONE_EASE`, 200 ms to within 5 %). A default of this job's builder, for the owner to judge in a
/// test build.
pub(crate) const TAU_DARK: Duration = Duration::from_nanos(1_000_000_000 / 15);
/// The clearing's time constant: within 5 % of a lighter target in 0.6 s, three times the darkening's (the owner's card
/// shows the glass clearing about three times slower than it darkens). A default of this job's builder, for the owner to
/// judge in a test build.
pub(crate) const TAU_CLEAR: Duration = Duration::from_millis(200);
/// The longest step one frame eases by, as the soft edge's (`soft_edge_wire::TONE_STEP_MAX`): a frame after a long idle
/// does not jump.
pub(crate) const STEP_MAX: Duration = crate::soft_edge_wire::TONE_STEP_MAX;
/// The engine's snap (`glass.wgsl`, `fs_ease`): a transmission this near its target has landed on it (residual 0).
pub(crate) const SNAP: f32 = 1.0 / 1024.0;
/// The ring's length: a read is mapped a frame or two after its frame; four cover the frames in flight.
const RING: usize = 4;

impl Surface {
    /// LGLASS: whether its glass's darkness eases (the Library's five surfaces over the roll, the upper bar of a narrow
    /// window among them); every other surface takes
    /// the darkness it measures in each frame, as before.
    pub(crate) fn eases(self) -> bool {
        matches!(self, Surface::LibraryHeading | Surface::LibraryLine | Surface::LibraryNote | Surface::LibraryBar | Surface::LibraryLevels)
    }
}

/// An eased surface's fixed slot in the engine's kept state: its host's number in the glass registry (each of the five
/// has one host), so no two surfaces ever share one.
pub(crate) fn slot_of(s: Surface) -> Option<u16> {
    let id = match s {
        Surface::LibraryHeading => GlassId::LibraryHeading,
        Surface::LibraryLine => GlassId::LibraryLine,
        Surface::LibraryNote => GlassId::LibraryNote,
        Surface::LibraryBar => GlassId::LibraryBar,
        Surface::LibraryLevels => GlassId::LibraryLevels,
        _ => return None,
    };
    let slot = id.index();
    (slot < glass::EASE_SLOTS).then_some(slot as u16)
}

/// This frame's two steps, darkening and clearing, for `dt` since the surface was last drawn (at most [`STEP_MAX`]):
/// `1 - exp(-dt / tau)`, so the ease is the same curve at any frame rate.
pub(crate) fn steps(dt: Duration) -> (f32, f32) {
    let dt = dt.min(STEP_MAX).as_secs_f32();
    let k = |tau: Duration| 1.0 - (-dt / tau.as_secs_f32()).exp();
    (k(TAU_DARK), k(TAU_CLEAR))
}

/// When a slot was last drawn: the frame, the instant and the window's scale.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    frame: u64,
    at: Instant,
    scale: f32,
}

const FREE: u8 = 0;
const MAPPING: u8 = 1;
const MAPPED: u8 = 2;
const FAILED: u8 = 3;

/// One buffer of the ring: the engine's residual row as it stood after the last eased draw of one frame.
struct ReadSlot {
    buf: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// Its read may show a new movement (module header, "which reads ask"): the frames until it is taken are asked for.
    asks: bool,
}

/// The host's part of the ease (one, with the real backdrop's renderer).
#[derive(Default)]
pub(crate) struct Ease {
    /// The backdrop's frames, counted at their start ([`Ease::begin`]).
    frame: u64,
    last: Vec<Option<Drawn>>,
    /// Each slot's residual by the last read (0: settled, or never read).
    resid: Vec<f32>,
    ring: Vec<ReadSlot>,
    /// This frame's buffer of the ring, and whether a draw copied into it.
    open: Option<usize>,
    wrote: bool,
    /// A read failed (a lost device): no more reads, and nothing asks for frames on their account.
    lost: bool,
    /// The glass asked for the next frame itself ([`Ease::asks_next`], [`Ease::no_change`]); taken by the next
    /// [`Ease::begin`].
    asked_self: bool,
    /// A frame the glass did not ask for itself has not been read yet: the next read taken asks.
    owed: bool,
}

impl Ease {
    fn grow(&mut self) {
        if self.last.len() < glass::EASE_SLOTS {
            self.last = vec![None; glass::EASE_SLOTS];
            self.resid = vec![0.0; glass::EASE_SLOTS];
        }
    }

    /// The start of the backdrop's frame (`Backdrop::begin_frame`): its number, and a free buffer of the ring for its
    /// residuals (none free: this frame's are not read; the next frame's will be).
    pub(crate) fn begin(&mut self) {
        self.grow();
        self.frame += 1;
        self.wrote = false;
        if !std::mem::take(&mut self.asked_self) {
            self.owed = true;
        }
        self.open = self.ring.iter().position(|r| r.state.load(Ordering::Acquire) == FREE);
    }

    /// The ease request for surface `s` drawn in this frame at the window's `scale`, `now`: None for a surface that does
    /// not ease. Its first frame after a frame it was not drawn in, or after the scale changed, takes its target at once.
    pub(crate) fn request(&self, s: Surface, now: Instant, scale: f32) -> Option<ShapeEase> {
        if !s.eases() {
            return None;
        }
        let slot = slot_of(s)?;
        let last = self.last.get(usize::from(slot)).copied().flatten();
        let snap = last.is_none_or(|d| d.frame + 1 != self.frame || d.scale != scale);
        let (k_dark, k_clear) = if snap { (1.0, 1.0) } else { steps(now.saturating_duration_since(last.map_or(now, |d| d.at))) };
        Some(ShapeEase { slot, k_dark, k_clear, snap })
    }

    /// Slot `slot` was drawn in this frame, `now`, at `scale`.
    pub(crate) fn drawn(&mut self, slot: u16, now: Instant, scale: f32) {
        self.grow();
        if let Some(d) = self.last.get_mut(usize::from(slot)) {
            *d = Some(Drawn { frame: self.frame, at: now, scale });
        }
    }

    /// After an eased draw, in its encoder: the engine's residual row into this frame's buffer of the ring (made the first
    /// time; a later draw of the same frame copies over it, so the buffer holds the row after the frame's last eased draw).
    pub(crate) fn read_after(&mut self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder, resid: &wgpu::Texture) {
        if self.lost {
            return;
        }
        if self.open.is_none() && self.ring.len() < RING {
            self.ring.push(ReadSlot {
                buf: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("falcon-glass-ease-read"),
                    size: (glass::EASE_SLOTS * 4) as u64,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                state: Arc::new(AtomicU8::new(FREE)),
                asks: false,
            });
            self.open = Some(self.ring.len() - 1);
        }
        let Some(i) = self.open else { return };
        enc.copy_texture_to_buffer(
            resid.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.ring[i].buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some((glass::EASE_SLOTS * 4) as u32), rows_per_image: None },
            },
            wgpu::Extent3d { width: glass::EASE_SLOTS as u32, height: 1, depth_or_array_layers: 1 },
        );
        self.wrote = true;
    }

    /// After the frame was submitted (`Backdrop::end_frame`): this frame's buffer is mapped, when a draw copied into it.
    pub(crate) fn end(&mut self) {
        let Some(i) = self.open.take() else { return };
        if !std::mem::take(&mut self.wrote) {
            return;
        }
        self.ring[i].asks = std::mem::take(&mut self.owed) || self.easing();
        let state = self.ring[i].state.clone();
        state.store(MAPPING, Ordering::Release);
        self.ring[i].buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            state.store(if r.is_ok() { MAPPED } else { FAILED }, Ordering::Release);
        });
    }

    /// The tick: completed reads taken (the device polled first unless `polled`: the caller did in this tick). True when
    /// a surface drawn in the backdrop's last frame is still easing by a read just taken: the caller asks for a frame.
    pub(crate) fn collect(&mut self, device: &wgpu::Device, polled: bool) -> bool {
        if self.lost || self.ring.is_empty() {
            return false;
        }
        if self.ring.iter().any(|r| r.state.load(Ordering::Acquire) == FAILED) {
            self.lost = true;
            return false;
        }
        if !polled && self.ring.iter().any(|r| r.state.load(Ordering::Acquire) == MAPPING) {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        let mut read = false;
        for r in &mut self.ring {
            if r.state.load(Ordering::Acquire) != MAPPED {
                continue;
            }
            {
                let v = r.buf.slice(..).get_mapped_range();
                for (slot, b) in v.chunks_exact(4).enumerate().take(self.resid.len()) {
                    let x = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    self.resid[slot] = if x.is_finite() { x } else { 0.0 };
                }
            }
            r.buf.unmap();
            r.asks = false;
            r.state.store(FREE, Ordering::Release);
            read = true;
        }
        read && self.easing()
    }

    /// A surface drawn in the backdrop's last frame is still easing by the last read (the caller asks for the next frame).
    pub(crate) fn easing(&self) -> bool {
        self.last.iter().zip(&self.resid).any(|(d, r)| d.is_some_and(|d| d.frame == self.frame) && *r > SNAP)
    }

    /// After a frame (the window's `AfterRendering`): whether the ease asks for the next frame. It does while a surface
    /// drawn in this frame is still easing by the last read, or while a read that asks (module header, "which reads ask")
    /// is still on its way back; either way the next frame is one the ease asked for itself.
    pub(crate) fn asks_next(&mut self) -> bool {
        let drawn_now = self.last.iter().any(|d| d.is_some_and(|d| d.frame == self.frame));
        let waiting = !self.lost && drawn_now && self.ring.iter().any(|r| r.asks && r.state.load(Ordering::Acquire) != FREE);
        let asks = self.easing() || waiting;
        self.asked_self |= asks;
        asks
    }

    /// The next frame is no change under the eased surfaces: the glass asked for it for a reason of its own (the soft
    /// edge's tone or reads, a surface that fell back), or it is a paint nobody asked for (`falcon_draw_requested`). Its
    /// read asks for nothing unless the ease is moving.
    pub(crate) fn no_change(&mut self) {
        self.asked_self = true;
    }

    /// The reads not taken yet (recorded and mapping, or mapped): the rows check none is left after the ease settles.
    #[cfg(test)]
    pub(crate) fn reads_in_flight(&self) -> usize {
        self.ring.iter().filter(|r| r.state.load(Ordering::Acquire) != FREE).count()
    }
}
