// Falcon patch: allocation-free Vulkan refusal capture and process-wide pool census.
// This module is Vulkan-only. No logging, allocation, driver call or lock is used here.
use ash::vk;
use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    sync::atomic::{AtomicU8, AtomicUsize, Ordering},
};

// Falcon patch: the integration test selects one allocation by its renderer label, on its own thread.
// The normal app build has neither the switch nor the check in create_buffer.
#[cfg(feature = "falcon-test-buffer-refusal")]
std::thread_local! {
    static REFUSE_BUFFER: core::cell::Cell<Option<&'static str>> = const { core::cell::Cell::new(None) };
}
#[cfg(feature = "falcon-test-buffer-refusal")]
#[doc(hidden)]
pub fn refuse_next_buffer(label: &'static str) {
    REFUSE_BUFFER.with(|slot| slot.set(Some(label)));
}
#[cfg(feature = "falcon-test-buffer-refusal")]
pub(super) fn take_test_buffer_refusal(label: Option<&str>) -> bool {
    REFUSE_BUFFER.with(|slot| label.is_some() && slot.get() == label && slot.take().is_some())
}

/// A bounded copy of the label actually supplied to HAL, not an inferred pass purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label {
    bytes: [u8; 96],
    len: u8,
}

impl Label {
    pub fn new(label: Option<&str>) -> Self {
        let label = label.unwrap_or_default();
        let mut len = label.len().min(96);
        while !label.is_char_boundary(len) {
            len -= 1;
        }
        let mut result = Self {
            bytes: [0; 96],
            len: len as u8,
        };
        result.bytes[..len].copy_from_slice(&label.as_bytes()[..len]);
        result
    }

    pub fn as_str(&self) -> &str {
        // Only new() constructs labels, and truncates on a UTF-8 boundary.
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub operation: &'static str,
    pub result: i32,
    /// Zero when the failed operation does not identify a command pool.
    pub pool_id: usize,
    pub pool_handles: usize,
    pub pools_alive: usize,
    pub label: Label,
}

impl Refusal {
    pub fn result_name(&self) -> &'static str {
        match self.result {
            -1 => "VK_ERROR_OUT_OF_HOST_MEMORY",
            -2 => "VK_ERROR_OUT_OF_DEVICE_MEMORY",
            -1000069000 => "VK_ERROR_OUT_OF_POOL_MEMORY",
            -1000161000 => "VK_ERROR_FRAGMENTATION",
            _ => "VK_ERROR_UNKNOWN",
        }
    }
}

struct FirstRefusal {
    // 0 empty, 1 a single writer owns the slot, 2 immutable/published.
    state: AtomicU8,
    value: UnsafeCell<MaybeUninit<Refusal>>,
    later: AtomicUsize,
}

// SAFETY: only the CAS winner writes, exactly once, before Release-publishing state 2.
// Readers copy only after an Acquire read of 2. Neither the value nor state is reset.
unsafe impl Sync for FirstRefusal {}

impl FirstRefusal {
    const fn new() -> Self {
        Self {
            state: AtomicU8::new(0),
            value: UnsafeCell::new(MaybeUninit::uninit()),
            later: AtomicUsize::new(0),
        }
    }

    fn record(&self, value: Refusal) {
        if self
            .state
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            // SAFETY: this thread exclusively owns the not-yet-published slot.
            unsafe {
                (*self.value.get()).write(value);
            }
            self.state.store(2, Ordering::Release);
        } else {
            self.later.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn read(&self) -> Option<Refusal> {
        if self.state.load(Ordering::Acquire) != 2 {
            return None;
        }
        // SAFETY: Release/Acquire publishes the initialized, permanently immutable value.
        Some(unsafe { (*self.value.get()).assume_init_read() })
    }
}

static FIRST: FirstRefusal = FirstRefusal::new();

/// Never waits for a writer, including a writer on a thread interrupted by a callback.
pub fn first_refusal() -> Option<Refusal> {
    FIRST.read()
}
pub fn later_refusals() -> usize {
    FIRST.later.load(Ordering::Relaxed)
}

fn is_refusal(result: vk::Result) -> bool {
    matches!(
        result,
        vk::Result::ERROR_OUT_OF_HOST_MEMORY
            | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY
            | vk::Result::ERROR_OUT_OF_POOL_MEMORY
            | vk::Result::ERROR_FRAGMENTATION
    )
}

/// Observe original driver results before the existing mapping discards their identity.
pub(super) fn observe(operation: &'static str) -> impl FnOnce(&vk::Result) {
    move |&result| record(operation, result, 0, 0, Label::new(None))
}

fn record(
    operation: &'static str,
    result: vk::Result,
    pool_id: usize,
    pool_handles: usize,
    label: Label,
) {
    if is_refusal(result) {
        FIRST.record(Refusal {
            operation,
            result: result.as_raw(),
            pool_id,
            pool_handles,
            pools_alive: COUNTS.pools_alive.load(Ordering::Relaxed),
            label,
        });
    }
}

/// Independently sampled atomic counts, not a transactional snapshot of concurrent work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub pools_created: usize,
    pub pools_destroyed: usize,
    pub pools_alive: usize,
    pub buffers_allocated: usize,
    pub buffers_freed: usize,
    pub buffers_alive: usize,
    pub buffers_free: usize,
    /// Largest single-pool handle count seen since process start, including destroyed pools.
    pub largest_pool_ever: usize,
    pub handles_reclaimed: usize,
    pub memory_releases: usize,
}

struct Counters {
    pools_created: AtomicUsize,
    pools_destroyed: AtomicUsize,
    pools_alive: AtomicUsize,
    buffers_allocated: AtomicUsize,
    buffers_freed: AtomicUsize,
    buffers_alive: AtomicUsize,
    buffers_free: AtomicUsize,
    largest_pool_ever: AtomicUsize,
    handles_reclaimed: AtomicUsize,
    memory_releases: AtomicUsize,
}

impl Counters {
    const fn new() -> Self {
        Self {
            pools_created: AtomicUsize::new(0),
            pools_destroyed: AtomicUsize::new(0),
            pools_alive: AtomicUsize::new(0),
            buffers_allocated: AtomicUsize::new(0),
            buffers_freed: AtomicUsize::new(0),
            buffers_alive: AtomicUsize::new(0),
            buffers_free: AtomicUsize::new(0),
            largest_pool_ever: AtomicUsize::new(0),
            handles_reclaimed: AtomicUsize::new(0),
            memory_releases: AtomicUsize::new(0),
        }
    }

    fn snapshot(&self) -> Census {
        Census {
            pools_created: self.pools_created.load(Ordering::Relaxed),
            pools_destroyed: self.pools_destroyed.load(Ordering::Relaxed),
            pools_alive: self.pools_alive.load(Ordering::Relaxed),
            buffers_allocated: self.buffers_allocated.load(Ordering::Relaxed),
            buffers_freed: self.buffers_freed.load(Ordering::Relaxed),
            buffers_alive: self.buffers_alive.load(Ordering::Relaxed),
            buffers_free: self.buffers_free.load(Ordering::Relaxed),
            largest_pool_ever: self.largest_pool_ever.load(Ordering::Relaxed),
            handles_reclaimed: self.handles_reclaimed.load(Ordering::Relaxed),
            memory_releases: self.memory_releases.load(Ordering::Relaxed),
        }
    }
}

static COUNTS: Counters = Counters::new();
pub fn census() -> Census {
    COUNTS.snapshot()
}

/// Encoder-local bookkeeping: counts all owned handles, including failed begin/end buffers.
pub(super) struct Pool {
    pub(super) id: usize,
    pub(super) handles: usize,
    pub(super) label: Label,
}

impl Pool {
    pub(super) fn new() -> Self {
        Self::create(&COUNTS)
    }

    fn create(counts: &Counters) -> Self {
        let id = counts.pools_created.fetch_add(1, Ordering::Relaxed) + 1;
        counts.pools_alive.fetch_add(1, Ordering::Relaxed);
        Self {
            id,
            handles: 0,
            label: Label::new(None),
        }
    }

    pub(super) fn allocated(&mut self, count: usize) {
        self.allocate_into(&COUNTS, count);
    }
    fn allocate_into(&mut self, counts: &Counters, count: usize) {
        self.handles += count;
        counts.buffers_allocated.fetch_add(count, Ordering::Relaxed);
        counts.buffers_alive.fetch_add(count, Ordering::Relaxed);
        counts.buffers_free.fetch_add(count, Ordering::Relaxed);
        counts
            .largest_pool_ever
            .fetch_max(self.handles, Ordering::Relaxed);
    }

    pub(super) fn taken(&self) {
        self.take_from(&COUNTS);
    }
    fn take_from(&self, counts: &Counters) {
        counts.buffers_free.fetch_sub(1, Ordering::Relaxed);
    }
    pub(super) fn returned(&self, count: usize) {
        self.return_into(&COUNTS, count);
    }
    fn return_into(&self, counts: &Counters, count: usize) {
        counts.buffers_free.fetch_add(count, Ordering::Relaxed);
    }
    // Falcon patch: explicit frees leave the pool and the free list exactly once.
    pub(super) fn reclaimed(&mut self, count: usize) {
        self.reclaim_from(&COUNTS, count);
    }
    fn reclaim_from(&mut self, counts: &Counters, count: usize) {
        self.handles -= count;
        counts.buffers_free.fetch_sub(count, Ordering::Relaxed);
        counts.buffers_alive.fetch_sub(count, Ordering::Relaxed);
        counts.buffers_freed.fetch_add(count, Ordering::Relaxed);
        counts.handles_reclaimed.fetch_add(count, Ordering::Relaxed);
    }

    // Falcon patch: only a successful releasing reset counts as a memory release.
    pub(super) fn after_reset(
        &self,
        flags: vk::CommandPoolResetFlags,
        result: Result<(), vk::Result>,
    ) {
        self.record_reset(&COUNTS, flags, result);
    }
    fn record_reset(
        &self,
        counts: &Counters,
        flags: vk::CommandPoolResetFlags,
        result: Result<(), vk::Result>,
    ) {
        match result {
            Err(err) => record(
                "vkResetCommandPool",
                err,
                self.id,
                self.handles,
                Label::new(None),
            ),
            Ok(()) if flags.contains(vk::CommandPoolResetFlags::RELEASE_RESOURCES) => {
                counts.memory_releases.fetch_add(1, Ordering::Relaxed);
            }
            Ok(()) => {}
        }
    }

    pub(super) fn destroyed(&self, free: usize) {
        self.destroy_from(&COUNTS, free);
    }
    fn destroy_from(&self, counts: &Counters, free: usize) {
        counts.buffers_free.fetch_sub(free, Ordering::Relaxed);
        counts
            .buffers_alive
            .fetch_sub(self.handles, Ordering::Relaxed);
        counts
            .buffers_freed
            .fetch_add(self.handles, Ordering::Relaxed);
        counts.pools_alive.fetch_sub(1, Ordering::Relaxed);
        counts.pools_destroyed.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn refusal(&self, operation: &'static str, result: vk::Result) {
        record(operation, result, self.id, self.handles, self.label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(result: vk::Result) -> Refusal {
        Refusal {
            operation: "vkBeginCommandBuffer",
            result: result.as_raw(),
            pool_id: 17,
            pool_handles: 464,
            pools_alive: 23,
            label: Label::new(Some("PrePass")),
        }
    }

    #[test]
    fn first_refusal_is_preserved_and_later_refusals_counted() {
        // Falsifier: let a later writer replace value, or remove the later increment.
        let slot = FirstRefusal::new();
        assert_eq!(slot.read(), None);
        let host = refusal(vk::Result::ERROR_OUT_OF_HOST_MEMORY);
        slot.record(host);
        slot.record(refusal(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY));
        assert_eq!(slot.read(), Some(host));
        assert_eq!(slot.later.load(Ordering::Relaxed), 1);
        assert_eq!(host.result_name(), "VK_ERROR_OUT_OF_HOST_MEMORY");
        assert_eq!(
            refusal(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY).result_name(),
            "VK_ERROR_OUT_OF_DEVICE_MEMORY"
        );
    }

    #[test]
    fn reader_does_not_wait_or_read_a_partly_written_record() {
        // Falsifier: treat writer-owned state 1 as published state 2.
        let slot = FirstRefusal::new();
        // Initialize the test value so the faulty reader's red run cannot read uninitialized memory.
        unsafe {
            (*slot.value.get()).write(refusal(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
        }
        slot.state.store(1, Ordering::Relaxed);
        assert_eq!(slot.read(), None);
        slot.record(refusal(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY));
        assert_eq!(slot.later.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn census_tracks_owned_handles_and_destroyed_pool_peak() {
        // Falsifier: count only the free list on destroy, or omit the allocation high-water.
        let counts = Counters::new();
        let mut pool = Pool::create(&counts);
        pool.allocate_into(&counts, 16);
        pool.take_from(&counts);
        pool.take_from(&counts);
        pool.take_from(&counts);
        assert_eq!(counts.snapshot().buffers_alive, 16);
        assert_eq!(counts.snapshot().buffers_free, 13);
        // One returned buffer and one discarded buffer join the same free list at reset.
        // The third simulates a failed begin/end handle, still owned but not on that list.
        pool.return_into(&counts, 2);
        assert_eq!(counts.snapshot().buffers_free, 15);
        pool.take_from(&counts); // reuse never adds an allocation
        assert_eq!(counts.snapshot().buffers_allocated, 16);
        pool.destroy_from(&counts, 14);
        assert_eq!(
            counts.snapshot(),
            Census {
                pools_created: 1,
                pools_destroyed: 1,
                buffers_allocated: 16,
                buffers_freed: 16,
                largest_pool_ever: 16,
                ..Census::default()
            }
        );
    }

    // Falcon patch: reclamation, releasing resets and destruction share the same census.
    #[test]
    fn reclamation_counts_actual_frees_and_successful_releases() {
        let counts = Counters::new();
        let mut pool = Pool::create(&counts);
        pool.allocate_into(&counts, 464);
        pool.take_from(&counts); // still owned, absent from the free list
        pool.reclaim_from(&counts, 415);
        assert_eq!(pool.handles, 49);
        let after = counts.snapshot();
        assert_eq!(after.buffers_alive, 49);
        assert_eq!(after.buffers_free, 48);
        assert_eq!(after.buffers_freed, 415);
        assert_eq!(after.handles_reclaimed, 415);
        let release = vk::CommandPoolResetFlags::RELEASE_RESOURCES;
        pool.record_reset(&counts, release, Err(vk::Result::ERROR_DEVICE_LOST));
        pool.record_reset(&counts, vk::CommandPoolResetFlags::empty(), Ok(()));
        assert_eq!(counts.snapshot().memory_releases, 0);
        pool.record_reset(&counts, release, Ok(()));
        pool.destroy_from(&counts, 48);
        assert_eq!(
            counts.snapshot(),
            Census {
                pools_created: 1,
                pools_destroyed: 1,
                buffers_allocated: 464,
                buffers_freed: 464,
                largest_pool_ever: 464,
                handles_reclaimed: 415,
                memory_releases: 1,
                ..Census::default()
            }
        );
    }

    #[test]
    fn label_is_bounded_utf8_and_non_allocation_errors_are_ignored() {
        // Falsifier: truncate bytes without finding a UTF-8 boundary, or record device loss.
        let text = alloc::format!("a{}", "界".repeat(40));
        assert_eq!(
            Label::new(Some(&text)).as_str(),
            alloc::format!("a{}", "界".repeat(31))
        );
        assert!(!is_refusal(vk::Result::ERROR_DEVICE_LOST));
        assert!(!is_refusal(vk::Result::SUCCESS));
        assert!(is_refusal(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
        assert!(is_refusal(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY));
    }
}
