// Falcon patch (FALCON-CHANGES.md, 27 November 2026, ZOOMFIX part 2): a texture's image and memory are given back on a
// thread of the device's own.
//
// Destroying a Vulkan image is a call into the graphics kernel (the free of its GPU address range), and the kernel makes
// that call wait while it is busy, for example with a folder's thumbnails uploading: 50 to 140 ms on the owner's PC.
// wgpu destroys a texture on whichever thread lets go of its last reference: the interface thread, in the middle of a
// frame, when a layer, an image cache entry or a picture the window showed goes (or when a frame's submission finds an
// earlier one finished and drops what it held). So `Device::destroy_texture` hands an owned image and its memory to
// this thread, which destroys and frees them in the order upstream does; the caller returns at once. wgpu-core calls
// `destroy_texture` only once the GPU no longer uses the texture, so the image may be destroyed at once, wherever.
// A texture with a drop guard (its image belongs to someone else) or memory wgpu does not own is destroyed in place,
// as upstream does. The thread ends, and is joined, when the device is dropped, before the device itself goes.
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

use ash::vk;
use parking_lot::Mutex;

/// What the reaper destroys: an owned image and its memory.
pub(super) struct Doomed {
    pub(super) raw: vk::Image,
    pub(super) memory: super::TextureMemory,
}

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
    pub(super) fn start(
        shared: Arc<super::DeviceShared>,
        allocator: Arc<Mutex<gpu_allocator::vulkan::Allocator>>,
        counters: Arc<wgt::HalCounters>,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<Doomed>();
        let spawned = std::thread::Builder::new()
            .name("wgpu-hal texture reaper".into())
            .spawn(move || {
                for doomed in rx {
                    unsafe { free(&shared, &allocator, &counters, doomed) };
                    REAPED.fetch_add(1, Ordering::Relaxed);
                }
                // The allocator's blocks go before the device they were allocated on.
                drop(allocator);
                drop(shared);
            });
        match spawned {
            Ok(thread) => Self { tx: Some(tx), thread: Some(thread) },
            Err(_) => Self { tx: None, thread: None },
        }
    }

    /// Hands an owned image and its memory to the reaper; gives them back when there is none.
    pub(super) fn reap(&self, doomed: Doomed) -> Result<(), Doomed> {
        match &self.tx {
            Some(tx) => tx.send(doomed).map_err(|e| e.0),
            None => Err(doomed),
        }
    }
}

impl Drop for Reaper {
    fn drop(&mut self) {
        // Every image handed over is destroyed before the device goes.
        self.tx.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Destroys an image and frees its memory, as upstream's `destroy_texture` does (called by the reaper, or in place).
pub(super) unsafe fn free(
    shared: &super::DeviceShared,
    allocator: &Mutex<gpu_allocator::vulkan::Allocator>,
    counters: &wgt::HalCounters,
    doomed: Doomed,
) {
    unsafe { shared.raw.destroy_image(doomed.raw, None) };
    match doomed.memory {
        super::TextureMemory::Allocation(allocation) => {
            counters.texture_memory.sub(allocation.size() as isize);
            let result = allocator.lock().free(allocation);
            if let Err(err) = result {
                log::warn!("Failed to free texture allocation: {err}");
            }
        }
        super::TextureMemory::Dedicated(memory) => unsafe {
            shared.raw.free_memory(memory, None);
        },
        super::TextureMemory::External => {}
    }
    counters.textures.sub(1);
}

/// A texture destroyed in place (counted for Falcon's rows).
pub(super) fn in_place() {
    IN_PLACE.with(|c| c.set(c.get() + 1));
}
