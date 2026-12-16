// Falcon patch (FALCON-CHANGES.md, 27 November 2026, ZOOMFIX part 2): a texture's resource and memory are given back on
// a thread of the device's own, as in the Vulkan backend (`vulkan/falcon_reap.rs`, which says why): releasing a
// resource and freeing its heap range are calls into the graphics kernel that wait while it is busy, and wgpu makes
// them on whichever thread lets go of a texture's last reference (the interface thread, in a frame). wgpu-core calls
// `destroy_texture` only once the GPU no longer uses the texture, so it may go at once, wherever. The thread ends, and
// is joined, when the device is dropped.
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

use windows::Win32::Graphics::Direct3D12;

use super::suballocation::{self, Allocation, Allocator};

/// What the reaper destroys: a texture's resource and its allocation.
pub(super) struct Doomed {
    pub(super) resource: Direct3D12::ID3D12Resource,
    pub(super) allocation: Allocation,
}

// SAFETY: D3D12 objects are free-threaded; the allocation is freed under the allocator's lock.
unsafe impl Send for Doomed {}

pub(super) struct Reaper {
    tx: Option<mpsc::Sender<Doomed>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

static REAPED: AtomicU64 = AtomicU64::new(0);
std::thread_local! {
    static IN_PLACE: Cell<u64> = const { Cell::new(0) };
}

/// Textures destroyed by the reaper since the process started. For Falcon's rows.
#[doc(hidden)]
pub fn reaped() -> u64 {
    REAPED.load(Ordering::Relaxed)
}

/// Textures destroyed in place on the calling thread since it started. For Falcon's rows.
#[doc(hidden)]
pub fn destroyed_in_place_on_this_thread() -> u64 {
    IN_PLACE.with(Cell::get)
}

impl Reaper {
    pub(super) fn start(allocator: Allocator, counters: Arc<wgt::HalCounters>) -> Self {
        let (tx, rx) = mpsc::channel::<Doomed>();
        let spawned = std::thread::Builder::new()
            .name("wgpu-hal texture reaper".into())
            .spawn(move || {
                for doomed in rx {
                    free(&allocator, &counters, doomed);
                    REAPED.fetch_add(1, Ordering::Relaxed);
                }
            });
        match spawned {
            Ok(thread) => Self { tx: Some(tx), thread: Some(thread) },
            Err(_) => Self { tx: None, thread: None },
        }
    }

    /// Hands a texture's resource and allocation to the reaper; gives them back when there is none.
    pub(super) fn reap(&self, doomed: Doomed) -> Result<(), Doomed> {
        match &self.tx {
            Some(tx) => tx.send(doomed).map_err(|e| e.0),
            None => Err(doomed),
        }
    }
}

impl Drop for Reaper {
    fn drop(&mut self) {
        // Every texture handed over is destroyed before the device goes.
        self.tx.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Releases a texture's resource and frees its allocation, as upstream's `destroy_texture` does.
pub(super) fn free(allocator: &Allocator, counters: &wgt::HalCounters, doomed: Doomed) {
    suballocation::free_parts(allocator, counters, doomed.resource, doomed.allocation);
    counters.textures.sub(1);
}

/// A texture destroyed in place (counted for Falcon's rows).
pub(super) fn in_place() {
    IN_PLACE.with(|c| c.set(c.get() + 1));
}
