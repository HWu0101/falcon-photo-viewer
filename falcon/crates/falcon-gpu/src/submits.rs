//! 18 November 2026 (the glass log's every part, item 5): PLAIN COUNTERS OF QUEUE SUBMITS. Every `queue.submit` the
//! app and this crate make calls [`note`] beside it: one atomic add for the process and one add on the calling
//! thread's own counter, nothing else (no lock, no clock, no allocation), so it runs whether the glass log's detail is
//! on or not. The detail reads both around a frame it measures: the drawing thread's own submits in the frame, and the
//! submits every other thread (the upload thread and the like) put on the same queue meanwhile. The patched UI
//! renderer's submits are counted by the renderer itself (`i_slint_renderer_femtovg::backdrop::submits`).

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

static ALL: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static MINE: Cell<u64> = const { Cell::new(0) };
    /// 18 November 2026 (the laptop log, B2): command encoders made on this thread through [`encoder`].
    static ENCODERS: Cell<u64> = const { Cell::new(0) };
}

/// A command encoder, counted for the calling thread (18 November 2026, the laptop log, B2: the glass log's detail says
/// how many the drawing thread makes per frame; each holds a command pool's raw buffers until it is finished). One add
/// beside `create_command_encoder`, as [`note`] is beside a submit; the app's and this crate's encoders go through it
/// (the patched UI renderer's are its flushes, counted by the renderer).
#[inline]
pub fn encoder(device: &wgpu::Device, desc: &wgpu::CommandEncoderDescriptor<'_>) -> wgpu::CommandEncoder {
    ENCODERS.with(|c| c.set(c.get() + 1));
    device.create_command_encoder(desc)
}

/// Command encoders made through [`encoder`] by the calling thread since it started.
pub fn encoders_mine() -> u64 {
    ENCODERS.with(|c| c.get())
}

/// One `queue.submit` made on this thread (call it beside the submit).
#[inline]
pub fn note() {
    ALL.fetch_add(1, Ordering::Relaxed);
    MINE.with(|c| c.set(c.get() + 1));
}

/// Submits noted by every thread since the process started.
pub fn all() -> u64 {
    ALL.load(Ordering::Relaxed)
}

/// Submits noted by the calling thread since it started.
pub fn mine() -> u64 {
    MINE.with(|c| c.get())
}

