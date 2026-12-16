//! What the interface thread lets go of is freed on a thread of its own (lag round, brief LANDING, 2 December 2026).
//!
//! Giving a large buffer back to the system is work in proportion to its size: the pages go back one by one. When a
//! landing leaves a folder, the folder's caches empty at once, and on the owner's run (a photo view on a folder of
//! 5000 photos, its parent's front page opened from the title bar) the RAM cache's 87 frames (3649 MB) and a
//! thumbnail for every photo were freed right there, inside the landing: 254 ms on the interface thread, one picture
//! held back. The test build's rig counts it: the landing's `tiers` part took 377 ms with those caches and 3 ms with
//! them empty (`folder_leaving_tests.rs`).
//!
//! Now a store that empties hands what it held to [`later_counted`], and one thread ("falcon-let-go", started at the first
//! hand-over, at the system's normal priority) drops each package as it arrives. Nothing a person sees depends on when
//! the memory is given back: the store is empty for the interface at once, and nothing reads a package again. The
//! memory is back within that thread's time to free it (about a quarter of a second for the owner's run).
//!
//! A slint `Image` is not `Send`, so a store of images hands over its pixels ([`pixels`]: the shared buffer, a count
//! and not a copy) and drops the images where it is; the buffer is freed with the package. An image the screen still
//! shows keeps its pixels until the screen lets go of it, as before. The textures have their own way to the upload
//! thread (`gpu_upload::retire`).
//!
//! WHAT IS STILL ON ITS WAY BACK IS COUNTED (Codex review 128, 2 December 2026). Before the hand-over the old folder's
//! memory was back with the system before the landing went on; now a store reads empty while its bytes are still
//! being freed, and the new folder already loads. So every hand-over says its sizes
//! ([`later_counted`]), and [`pending_bytes`] says how many bytes are still on their way back: it rises at the hand-over
//! and falls as each part is freed. The memory-pressure decisions count those bytes as free (`l2::free_soon`): the
//! RAM cache's controller and the Mac's pause, so a sample taken during a hand-over never latches a lasting setback
//! that the next quarter second would not have justified. And while bytes are on their way back and headroom is tight,
//! work ahead waits for them (`L2Store::work_ahead_waits`, the fast tier's frames hold); what the screen asks for is
//! admitted on actual headroom as before. At the L2 pressure cutoff, the previews are freed at once
//! (`L2Store::clear_now`), and the full-resolution pixels still come here.

use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;

/// One store's leftovers, as handed over: freeing them is calling it.
type Package = Box<dyn FnOnce() + Send>;

/// The door to the thread. `None` when the thread could not start: the leftovers are freed where they are.
#[cfg_attr(test, allow(dead_code))]
static DOOR: OnceLock<Option<Sender<Package>>> = OnceLock::new();

#[cfg_attr(test, allow(dead_code))]
fn door() -> Option<&'static Sender<Package>> {
    DOOR.get_or_init(|| {
        let (tx, rx) = channel::<Package>();
        std::thread::Builder::new()
            .name("falcon-let-go".into())
            .spawn(move || {
                for package in rx {
                    // A part that panics while it is freed still lowers its count (`Returning`), and the thread
                    // goes on with the next package.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(package));
                }
            })
            .ok()
            .map(|_| tx)
    })
    .as_ref()
}

// The bytes on their way back. Tests run every package on the test thread (held or at once), so their count is the
// thread's own and parallel tests never see each other's.
#[cfg(not(test))]
static PENDING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
thread_local! {
    static PENDING: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn add_pending(bytes: u64) {
    #[cfg(not(test))]
    PENDING.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    PENDING.with(|p| p.set(p.get() + bytes));
}

fn sub_pending(bytes: u64) {
    #[cfg(not(test))]
    {
        let _ = PENDING.fetch_update(std::sync::atomic::Ordering::Relaxed, std::sync::atomic::Ordering::Relaxed, |p| {
            Some(p.saturating_sub(bytes))
        });
    }
    #[cfg(test)]
    PENDING.with(|p| p.set(p.get().saturating_sub(bytes)));
}

/// Bytes handed over and not freed yet.
pub(crate) fn pending_bytes() -> u64 {
    #[cfg(not(test))]
    return PENDING.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    PENDING.with(|p| p.get())
}

/// One part's count: lowered when the part has been freed, or when it is dropped any other way (a package nobody
/// runs, a panic), so the count can never be left standing.
struct Returning(u64);

impl Drop for Returning {
    fn drop(&mut self) {
        sub_pending(self.0);
    }
}

fn send(package: Package) {
    #[cfg(test)]
    {
        if let Err(package) = held::keep(package) {
            package();
        }
    }
    #[cfg(not(test))]
    match door() {
        Some(tx) => {
            if let Err(back) = tx.send(package) {
                (back.0)(); // the thread is gone: freed here, as before
            }
        }
        None => package(),
    }
}

/// Frees `parts` on the let-go thread (taken whole out of a store, so the interface thread moves pointers and frees
/// nothing), counting each part's `bytes` in [`pending_bytes`] until it is freed. `bytes`
/// is asked once per part, here: say 0 for a part someone else still holds (it is not freed with the package).
pub(crate) fn later_counted<T: Send + 'static>(parts: Vec<T>, bytes: impl Fn(&T) -> u64) {
    let parts: Vec<(T, Returning)> = parts
        .into_iter()
        .map(|part| {
            let b = bytes(&part);
            add_pending(b);
            (part, Returning(b))
        })
        .collect();
    send(Box::new(move || {
        for (part, returning) in parts {
            drop(part);
            drop(returning); // after the part: the count falls once its memory is back
        }
    }));
}

/// Where a pixel buffer's bytes stand: two handles on one allocation give the same answer, so a hand-over can count
/// an allocation once (a thumbnail that shows its source's own pixels, `Film::on_folder_swap`).
pub(crate) fn backing(buffer: &i_slint_core::graphics::SharedImageBuffer) -> usize {
    use i_slint_core::graphics::SharedImageBuffer::*;
    match buffer {
        RGB8(b) => b.as_bytes().as_ptr() as usize,
        RGBA8(b) | RGBA8Premultiplied(b) => b.as_bytes().as_ptr() as usize,
    }
}

/// The pixels of an image that holds its own (an image made from a pixel buffer): the shared buffer, so the package
/// can be the one that frees it. Another image (a texture, an empty one) has nothing to hand over.
pub(crate) fn pixels(image: &slint::Image) -> Option<i_slint_core::graphics::SharedImageBuffer> {
    match <&i_slint_core::graphics::ImageInner>::from(image) {
        i_slint_core::graphics::ImageInner::EmbeddedImage { buffer, .. } => Some(buffer.clone()),
        _ => None,
    }
}

/// A pixel buffer's bytes, from its size (no walk over the pixels).
pub(crate) fn pixel_bytes(buffer: &i_slint_core::graphics::SharedImageBuffer) -> u64 {
    use i_slint_core::graphics::SharedImageBuffer::*;
    let per = match buffer {
        RGB8(_) => 3,
        RGBA8(_) | RGBA8Premultiplied(_) => 4,
    };
    u64::from(buffer.width()) * u64::from(buffer.height()) * per
}

#[cfg(test)]
pub(crate) use held::hold;

/// Tests: while a `Hold` stands, what this thread hands over is kept here, so a row can tell what the interface
/// thread freed (nothing handed over is freed until the hold ends). Without a hold a test's package is freed at once,
/// on the test thread.
#[cfg(test)]
mod held {
    use super::Package;
    use std::cell::RefCell;

    thread_local! {
        static HELD: RefCell<Option<Vec<Package>>> = const { RefCell::new(None) };
    }

    pub(super) fn keep(package: Package) -> Result<(), Package> {
        HELD.with(|h| match h.borrow_mut().as_mut() {
            Some(list) => {
                list.push(package);
                Ok(())
            }
            None => Err(package),
        })
    }

    pub(crate) struct Hold;

    impl Hold {
        pub(crate) fn packages(&self) -> usize {
            HELD.with(|h| h.borrow().as_ref().map_or(0, Vec::len))
        }

        /// Frees the oldest package kept, as the let-go thread would next. False when none is kept.
        pub(crate) fn free_next(&self) -> bool {
            let next = HELD.with(|h| h.borrow_mut().as_mut().filter(|list| !list.is_empty()).map(|list| list.remove(0)));
            next.map(|package| package()).is_some()
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            let list = HELD.with(|h| h.borrow_mut().take());
            for package in list.into_iter().flatten() {
                package();
            }
        }
    }

    pub(crate) fn hold() -> Hold {
        HELD.with(|h| *h.borrow_mut() = Some(Vec::new()));
        Hold
    }
}
