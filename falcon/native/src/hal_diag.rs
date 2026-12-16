//! Read-only words for the patched Vulkan HAL's fixed refusal record and atomic pool census.
//! These functions never call a device or take a lock, including in a wgpu error callback.
//! Counts cover all Vulkan devices in this process; a HAL label is not a guessed pass purpose.

#[cfg(windows)]
use slint::wgpu_29::wgpu::hal::vulkan::falcon_diag::{self, Census, Refusal};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
static RENDER_VULKAN: AtomicBool = AtomicBool::new(false);

/// Called once at rendering setup, from the actual device, before its callbacks are installed.
#[cfg(windows)]
pub(crate) fn note_render_backend(is_vulkan: bool) {
    RENDER_VULKAN.store(is_vulkan, Ordering::Relaxed);
}

/// The first Vulkan call a driver refused in this process (any Vulkan device of it: the renderer's, the RAW
/// developer's, the HEIC assembler's; never cleared), with how many refusals followed. Empty when the renderer is not
/// on Vulkan or nothing was refused.
pub(crate) fn refusal_words() -> String {
    #[cfg(windows)]
    {
        format_refusal(
            RENDER_VULKAN.load(Ordering::Relaxed),
            falcon_diag::first_refusal(),
            falcon_diag::later_refusals(),
        )
    }
    #[cfg(not(windows))]
    {
        String::new()
    }
}

/// The Vulkan pools' and raw command buffers' totals over every Vulkan device of the process. Empty when the renderer
/// is not on Vulkan or no Vulkan pool was made yet.
pub(crate) fn census_words() -> String {
    #[cfg(windows)]
    {
        format_census(RENDER_VULKAN.load(Ordering::Relaxed), falcon_diag::census())
    }
    #[cfg(not(windows))]
    {
        String::new()
    }
}

#[cfg(windows)]
fn format_refusal(render_vulkan: bool, refusal: Option<Refusal>, later: usize) -> String {
    use std::fmt::Write;
    if !render_vulkan {
        return String::new();
    }
    let Some(r) = refusal else {
        return String::new();
    };
    // The record is the process's first refusal, not necessarily this loss's (hal-pools F2): the words say so.
    let mut words = format!(
        "first Vulkan refusal in this process: {} answered {} ({})",
        r.operation,
        r.result_name(),
        r.result
    );
    if r.pool_id != 0 {
        let _ = write!(
            words,
            " · Vulkan pool {}, {} pools alive, {} handles",
            r.pool_id, r.pools_alive, r.pool_handles
        );
    }
    if !r.label.as_str().is_empty() {
        let _ = write!(words, " · buffer label {:?}", r.label.as_str());
    }
    let _ = write!(words, " · {} later refusals", later);
    words
}

#[cfg(windows)]
fn format_census(render_vulkan: bool, c: Census) -> String {
    if !render_vulkan || c.pools_created == 0 {
        return String::new();
    }
    format!("Vulkan process totals: pools {} alive ({} created, {} destroyed); raw buffers {} alive ({} allocated, {} freed), {} on free lists; largest pool ever {} handles; {} reclaimed, {} memory releases",
        c.pools_alive, c.pools_created, c.pools_destroyed, c.buffers_alive,
        c.buffers_allocated, c.buffers_freed, c.buffers_free, c.largest_pool_ever,
        c.handles_reclaimed, c.memory_releases)
}

