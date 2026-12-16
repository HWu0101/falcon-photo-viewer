//! 18 November 2026 (the out-of-memory hunt, `REPORT-read-oom-cause.md` section 4): WHAT RAN OUT WHEN THE DRIVER ANSWERS
//! "OUT OF MEMORY". The owner's laptop lost its graphics device twice in one night with the driver's "Out of memory"
//! while its memory was far from full. The app log (`falcon.log`, only while Diagnostic logging is on) now says, beside
//! the existing lines:
//! - the thread whose call ran out, in the uncaptured out-of-memory line and in the device-lost line ([`thread_label`]);
//! - the graphics allocator's state ([`AllocSample`]: its memory blocks, the bytes they reserve and the bytes in use, the
//!   largest block), sampled on the tick every 5 s on Windows ([`sample_allocator`]; the sample walks every live
//!   allocation under the allocator's lock on the drawing thread, so it is timed), written with the `memory:` line (with
//!   how long that sample took and the longest since launch) and, as the last sample with its age, in the out-of-memory
//!   line (the callbacks run inside a wgpu call, so they never call the device themselves). Where the tick never samples
//!   (not Windows) the out-of-memory line has no allocator part;
//! - the system's commit charge and limit and the available physical memory ([`SysMemory`], Windows);
//! - the upload pool's falls back to `queue.write_texture` by reason (`falcon_gpu::stage::fallbacks`), with the
//!   `memory:` line; the pool says each out-of-memory refusal it catches in a line of its own ([`set_pool_note`]).
//!
//! 18 November 2026 (the laptop log, `BRIEF-laptop2-log.md` A2 and A5): beside those, on Windows while Diagnostic logging is
//! on, the `memory:` line and the out-of-memory line say
//! - Falcon's own process: its private commit, its working set and its handles ([`ProcMemory`], read when the line is
//!   written: two kernel calls, no lock);
//! - DXGI's figures for Falcon on the rendering adapter, local and non-local, usage and budget ([`DxgiSample`], the
//!   graphics-memory sampler's last reading with its age: `gpu_memory`'s once-a-second thread, which already found the
//!   adapter by the device's LUID);
//! - the Vulkan heaps' usage and budget as the driver reports them (`VK_EXT_memory_budget`, only on Vulkan and only when
//!   the device enabled the extension; [`HeapSample`]) and the hardware HEIC path's own device's allocator (only while
//!   that path is on), both sampled on the tick WITH the allocator every 5 s, timed, and written with their age;
//! - the graphics library's own words (`hal_diag`: its census in the `memory:` line, its recorded refusal in the
//!   out-of-memory line; nothing when it has none).
//!
//! The tick's halt after a device loss writes one more line from these, CPU-side only ([`loss_words`]).
//!
//! Nothing here changes when or how anything is allocated, uploaded or drawn. The Mac's `memory:` line stays as it was.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use slint::wgpu_29::wgpu;

const MB: u64 = 1 << 20;

/// How often the tick samples the allocator (the review of the measuring job, partb.1: a sample can hold the allocator's
/// lock while it walks every live allocation, so not more often than this).
pub(crate) const SAMPLE_EVERY: Duration = Duration::from_secs(5);

/// Whether the tick samples the allocator on this system (Windows only; the Mac's lines stay as they were).
pub(crate) const SAMPLES: bool = cfg!(windows);

/// One sample of the graphics allocator (`wgpu::Device::generate_allocator_report`), in plain values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AllocSample {
    /// Memory blocks the allocator holds (each one a driver allocation).
    pub blocks: usize,
    /// Bytes the blocks reserve, and bytes of them in use.
    pub reserved: u64,
    pub allocated: u64,
    /// The largest block, bytes.
    pub largest_block: u64,
    pub at: Instant,
    /// How long taking this sample took on the tick (the report, this summary of it, and freeing the report).
    pub took: Duration,
}

impl AllocSample {
    pub(crate) fn of(r: &wgpu::AllocatorReport, at: Instant) -> AllocSample {
        AllocSample {
            blocks: r.blocks.len(),
            reserved: r.total_reserved_bytes,
            allocated: r.total_allocated_bytes,
            largest_block: r.blocks.iter().map(|b| b.size).max().unwrap_or(0),
            at,
            took: Duration::ZERO,
        }
    }

    /// `allocator 412 blocks, reserved 1302 MB, in use 1190 MB, largest block 248 MB`.
    pub(crate) fn words(&self) -> String {
        format!(
            "allocator {} blocks, reserved {} MB, in use {} MB, largest block {} MB",
            self.blocks,
            self.reserved / MB,
            self.allocated / MB,
            self.largest_block / MB
        )
    }
}

static LAST: Mutex<Option<AllocSample>> = Mutex::new(None);
/// The laptop log (A2): the Vulkan heaps' and the hardware HEIC device's last samples, taken with [`LAST`].
static LAST_HEAPS: Mutex<Option<HeapSample>> = Mutex::new(None);
static LAST_HEIC: Mutex<Option<AllocSample>> = Mutex::new(None);

/// A sample from one of the statics above: None before the first, or while the tick is writing one (never waited for:
/// the out-of-memory line reads them inside a wgpu callback).
fn peek<T: Copy>(m: &Mutex<Option<T>>) -> Option<T> {
    m.try_lock().ok().and_then(|s| *s)
}

fn keep<T>(m: &Mutex<Option<T>>, v: Option<T>) {
    if let Ok(mut l) = m.lock() {
        *l = v;
    }
}
/// The longest a sample has taken since launch, µs.
static LONGEST_US: AtomicU64 = AtomicU64::new(0);

/// The last sample (None before the first, or when the sampler is busy writing it: never waited for).
pub(crate) fn last_sample() -> Option<AllocSample> {
    LAST.try_lock().ok().and_then(|s| *s)
}

/// The longest a sample has taken since launch.
pub(crate) fn longest_sample() -> Duration {
    Duration::from_micros(LONGEST_US.load(Ordering::Relaxed))
}

fn note_sample(s: AllocSample) {
    LONGEST_US.fetch_max(u64::try_from(s.took.as_micros()).unwrap_or(u64::MAX), Ordering::Relaxed);
    if let Ok(mut l) = LAST.lock() {
        *l = Some(s);
    }
}

/// Whether the tick takes a sample now: the first time, then every [`SAMPLE_EVERY`]. `last`: when it last sampled.
pub(crate) fn sample_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|t| now.saturating_duration_since(t) >= SAMPLE_EVERY)
}

/// The tick: a sample of the allocator every [`SAMPLE_EVERY`], only while Diagnostic logging is on, on Windows
/// ([`SAMPLES`]; the Mac's lines stay as they were), timed. `last`: when the tick last sampled. With it (the laptop log,
/// A2), each timed on its own: the Vulkan heaps' budget and usage ([`sample_heaps`]) and the hardware HEIC device's
/// allocator ([`sample_heic`]). Never inside a wgpu callback: the tick is not one.
pub(crate) fn sample_allocator(device: Option<&wgpu::Device>, now: Instant, last: &std::cell::Cell<Option<Instant>>, logging: bool) {
    if !SAMPLES || !logging || !sample_due(last.get(), now) {
        return;
    }
    let Some(device) = device else { return };
    last.set(Some(now));
    let t = Instant::now();
    if let Some(r) = device.generate_allocator_report() {
        let mut s = AllocSample::of(&r, now);
        drop(r);
        s.took = t.elapsed();
        note_sample(s);
    }
    keep(&LAST_HEAPS, sample_heaps(device, now));
    keep(&LAST_HEIC, sample_heic(now));
}

/// The Vulkan heaps' last sample (None: none yet, not Vulkan, or no `VK_EXT_memory_budget`).
pub(crate) fn last_heaps() -> Option<HeapSample> {
    peek(&LAST_HEAPS)
}

/// The hardware HEIC device's allocator, last sample (None: none yet, or that path is off).
pub(crate) fn last_heic() -> Option<AllocSample> {
    peek(&LAST_HEIC)
}

/// The most memory heaps Vulkan describes (`VK_MAX_MEMORY_HEAPS`).
pub(crate) const MAX_HEAPS: usize = 16;

/// One sample of the Vulkan heaps as the driver reports them (`VK_EXT_memory_budget`): per heap, the usage and the budget
/// (bytes, this process's, as the driver estimates them) and whether it is the device's own memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeapSample {
    pub n: usize,
    pub heaps: [(u64, u64, bool); MAX_HEAPS],
    pub at: Instant,
    pub took: Duration,
}

impl HeapSample {
    /// `Vulkan heaps 0 device 1210 / 3900 MB, 1 host 300 / 12000 MB`.
    pub(crate) fn words(&self) -> String {
        let heaps: Vec<String> = self.heaps[..self.n.min(MAX_HEAPS)]
            .iter()
            .enumerate()
            .map(|(i, (usage, budget, local))| format!("{i} {} {} / {} MB", if *local { "device" } else { "host" }, usage / MB, budget / MB))
            .collect();
        format!("Vulkan heaps {}", heaps.join(", "))
    }
}

/// The Vulkan heaps through wgpu's own device (`as_hal`), as wgpu-hal itself reads them for its budget check
/// (`vulkan/device.rs`, `check_if_oom`): `vkGetPhysicalDeviceMemoryProperties2` with the budget structure chained. None
/// when the device is not Vulkan's, did not enable `VK_EXT_memory_budget`, or its instance is older than Vulkan 1.1.
#[cfg(windows)]
fn sample_heaps(device: &wgpu::Device, now: Instant) -> Option<HeapSample> {
    let t = Instant::now();
    // SAFETY: read-only queries on the live device's own physical device; nothing is retained. The budget structure is
    // filled only when the device enabled its extension (checked first), as the specification requires.
    let (n, heaps) = unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Vulkan>()?;
        if !hal.enabled_device_extensions().contains(&ash::ext::memory_budget::NAME) {
            return None;
        }
        let instance = hal.shared_instance();
        if instance.instance_api_version() < ash::vk::API_VERSION_1_1 {
            return None;
        }
        let mut budget = ash::vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
        let props = {
            let mut props = ash::vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
            instance.raw_instance().get_physical_device_memory_properties2(hal.raw_physical_device(), &mut props);
            props.memory_properties
        };
        let n = (props.memory_heap_count as usize).min(MAX_HEAPS);
        let mut heaps = [(0u64, 0u64, false); MAX_HEAPS];
        for (i, h) in heaps.iter_mut().enumerate().take(n) {
            *h = (
                budget.heap_usage[i],
                budget.heap_budget[i],
                props.memory_heaps[i].flags.contains(ash::vk::MemoryHeapFlags::DEVICE_LOCAL),
            );
        }
        (n, heaps)
    };
    Some(HeapSample { n, heaps, at: now, took: t.elapsed() })
}

#[cfg(not(windows))]
fn sample_heaps(_device: &wgpu::Device, _now: Instant) -> Option<HeapSample> {
    None
}

/// The hardware HEIC path's own device's allocator (None while that path is off), timed.
fn sample_heic(now: Instant) -> Option<AllocSample> {
    let device = crate::hwheic::heic_device()?;
    let t = Instant::now();
    let r = device.generate_allocator_report()?;
    let mut s = AllocSample::of(&r, now);
    drop(r);
    s.took = t.elapsed();
    Some(s)
}

/// Falcon's own process (Windows): its private commit (`PrivateUsage`) and working set, bytes, and its open handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProcMemory {
    pub commit: u64,
    pub working_set: u64,
    pub handles: u32,
}

impl ProcMemory {
    /// `Falcon commit 1234 MB, working set 987 MB, 2345 handles`.
    pub(crate) fn words(&self) -> String {
        format!("Falcon commit {} MB, working set {} MB, {} handles", self.commit / MB, self.working_set / MB, self.handles)
    }
}

/// Falcon's own process, now: `K32GetProcessMemoryInfo` (kernel32, as Windows 7 on; not psapi.dll's name, so no new
/// DLL is imported) and `GetProcessHandleCount`. Two kernel calls, no lock: safe inside a wgpu callback.
#[cfg(windows)]
pub(crate) fn proc_memory() -> Option<ProcMemory> {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    let mut handles = 0u32;
    // SAFETY: the pseudo-handle of this process and structures on the stack, sized as the calls require.
    unsafe {
        let p = GetCurrentProcess();
        if !K32GetProcessMemoryInfo(p, (&mut c as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(), c.cb).as_bool() {
            return None;
        }
        GetProcessHandleCount(p, &mut handles).ok()?;
    }
    Some(ProcMemory { commit: c.PrivateUsage as u64, working_set: c.WorkingSetSize as u64, handles })
}

#[cfg(not(windows))]
pub(crate) fn proc_memory() -> Option<ProcMemory> {
    None
}

/// DXGI's figures for Falcon's process on the rendering adapter (`IDXGIAdapter3::QueryVideoMemoryInfo`, local and
/// non-local: usage and budget), bytes, and when they were read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DxgiSample {
    pub local: u64,
    pub local_budget: u64,
    pub nonlocal: Option<crate::gpu_memory::NonLocal>,
    pub at: Instant,
}

impl DxgiSample {
    /// From the graphics-memory sampler's reading (None for the Mac's, which has no DXGI figures).
    pub(crate) fn of(s: &crate::gpu_memory::Sample) -> Option<DxgiSample> {
        s.mac.is_none().then_some(DxgiSample {
            local: s.own_local,
            local_budget: s.own_budget,
            nonlocal: s.own_nonlocal,
            at: s.at,
        })
    }
}

/// What the laptop log adds to both lines (A2): each part None when it has no sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct More {
    pub proc: Option<ProcMemory>,
    pub dxgi: Option<DxgiSample>,
    pub heaps: Option<HeapSample>,
    pub heic: Option<AllocSample>,
}

impl More {
    /// Falcon's own process read now; DXGI's from the sampler's last reading (`dxgi`); the heaps and the HEIC device
    /// from the tick's last samples. Nothing here calls a device or waits for a lock.
    pub(crate) fn now(dxgi: Option<crate::gpu_memory::Sample>) -> More {
        More { proc: proc_memory(), dxgi: dxgi.as_ref().and_then(DxgiSample::of), heaps: last_heaps(), heic: last_heic() }
    }
}

/// Appends ` · <part>`, or nothing for an empty part (not even the separator).
pub(crate) fn push_part(s: &mut String, part: &str) {
    if !part.is_empty() {
        s.push_str(" · ");
        s.push_str(part);
    }
}

/// `(sampled in 0.1 ms, 2.1 s old)` / `(2.1 s old)`.
fn age(at: Instant, took: Option<Duration>, now: Instant) -> String {
    let old = now.saturating_duration_since(at).as_secs_f64();
    match took {
        Some(t) => format!("(sampled in {:.1} ms, {old:.1} s old)", t.as_secs_f64() * 1e3),
        None => format!("({old:.1} s old)"),
    }
}

/// The laptop log's part of both lines (A2), each part with its sample's age at `now`; a part without a sample adds
/// nothing. Starts with ` · ` when anything is said.
pub(crate) fn more_words(m: &More, now: Instant) -> String {
    let mut s = String::new();
    if let Some(p) = m.proc {
        push_part(&mut s, &p.words());
    }
    if let Some(d) = m.dxgi {
        let nonlocal = d.nonlocal.map_or_else(|| "no reading".to_string(), |n| format!("{} / {} MB", n.used / MB, n.budget / MB));
        push_part(
            &mut s,
            &format!(
                "DXGI Falcon local {} / {} MB, non-local {nonlocal} {}",
                d.local / MB,
                d.local_budget / MB,
                age(d.at, None, now)
            ),
        );
    }
    if let Some(h) = m.heaps {
        push_part(&mut s, &format!("{} {}", h.words(), age(h.at, Some(h.took), now)));
    }
    if let Some(a) = m.heic {
        push_part(&mut s, &format!("HEIC device {} {}", a.words(), age(a.at, Some(a.took), now)));
    }
    s
}

/// The tick's line at a device loss (A5), from CPU-side numbers only (no device call, nothing allocated on a device):
/// the photo caches, the upload thread's staging and what is being released, its falls back, the allocator's last
/// sample with its age, the laptop log's parts with theirs, and the graphics library's census.
pub(crate) fn loss_words(
    cache_bytes: u64,
    previews: usize,
    full: usize,
    staging: u64,
    leaving: u64,
    pool: falcon_gpu::stage::Fallbacks,
    alloc: Option<&AllocSample>,
    more: &More,
    census: &str,
    now: Instant,
) -> String {
    let mut s = format!(
        "gpu: at the loss (CPU-side figures) — photo caches {} MB ({previews} previews, {full} full-resolution) · upload \
         staging {} MB · being released {} MB · upload staging fell back to write_texture: {} refused by the device, {} at \
         the 1.5 s deadline",
        cache_bytes / MB,
        staging / MB,
        leaving / MB,
        pool.scope,
        pool.deadline
    );
    match alloc {
        Some(a) => push_part(&mut s, &format!("{} (the last sample, {:.1} s old)", a.words(), now.saturating_duration_since(a.at).as_secs_f64())),
        None => push_part(&mut s, "allocator not sampled"),
    }
    s.push_str(&more_words(more, now));
    push_part(&mut s, census);
    s
}

/// The system's memory (Windows, `GetPerformanceInfo`): the commit charge and its limit, and the physical memory
/// available, bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SysMemory {
    pub commit: u64,
    pub commit_limit: u64,
    pub avail_phys: u64,
}

impl SysMemory {
    /// `commit 9123 / 24391 MB, available physical 6120 MB`.
    pub(crate) fn words(&self) -> String {
        format!("commit {} / {} MB, available physical {} MB", self.commit / MB, self.commit_limit / MB, self.avail_phys / MB)
    }
}

#[cfg(windows)]
pub(crate) fn sys_memory() -> Option<SysMemory> {
    use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
    let mut info = PERFORMANCE_INFORMATION::default();
    let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    // SAFETY: the kernel32 entry point for GetPerformanceInfo writes to this stack structure of the given size.
    if !unsafe { K32GetPerformanceInfo(&mut info, size) }.as_bool() {
        return None;
    }
    Some(system_memory_in_bytes(&info))
}

#[cfg(windows)]
fn system_memory_in_bytes(info: &windows::Win32::System::ProcessStatus::PERFORMANCE_INFORMATION) -> SysMemory {
    let bytes = |pages: usize| pages as u64 * info.PageSize as u64;
    SysMemory {
        commit: bytes(info.CommitTotal),
        commit_limit: bytes(info.CommitLimit),
        avail_phys: bytes(info.PhysicalAvailable),
    }
}

#[cfg(not(windows))]
pub(crate) fn sys_memory() -> Option<SysMemory> {
    None
}

/// The calling thread's name (`unnamed` when it has none, as wgpu's callbacks may run on any thread).
pub(crate) fn thread_label() -> String {
    let t = std::thread::current();
    t.name().map_or_else(|| format!("unnamed ({:?})", t.id()), str::to_string)
}

/// What the `memory:` line gains (Windows): the allocator's last sample with how long it took and the `longest` a sample
/// has taken since launch, the system's commit, the upload pool's falls back. Starts with ` · `.
pub(crate) fn memory_words(alloc: Option<&AllocSample>, longest: Duration, sys: Option<SysMemory>, pool: falcon_gpu::stage::Fallbacks) -> String {
    let mut s = String::new();
    if let Some(a) = alloc {
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        s.push_str(&format!(" · {}, sampled in {:.1} ms (longest {:.1} ms)", a.words(), ms(a.took), ms(longest)));
    }
    if let Some(m) = sys {
        s.push_str(&format!(" · {}", m.words()));
    }
    s.push_str(&format!(" · upload staging fell back to write_texture: {} refused by the device, {} at the 1.5 s deadline", pool.scope, pool.deadline));
    s
}

/// What the uncaptured out-of-memory line gains: the thread, the allocator's last sample with its age at `now` (only
/// where the tick `samples`, [`SAMPLES`]), and the system's commit. Starts with ` · `.
pub(crate) fn oom_words(thread: &str, alloc: Option<&AllocSample>, now: Instant, sys: Option<SysMemory>, samples: bool) -> String {
    let mut s = format!(" · thread {thread}");
    match alloc {
        Some(a) => s.push_str(&format!(" · {} (the last sample, {:.1} s old)", a.words(), now.saturating_duration_since(a.at).as_secs_f64())),
        None if samples => s.push_str(" · allocator not sampled yet"),
        None => {}
    }
    if let Some(m) = sys {
        s.push_str(&format!(" · {}", m.words()));
    }
    s
}

/// The upload pool's out-of-memory refusals go to the app log (one line each; `falcon_gpu::stage::note_oom`).
pub(crate) fn set_pool_note() {
    falcon_gpu::stage::set_oom_note(Some(|line: &str| crate::support::log_event(line)));
}

// ── The test switch `FALCON_MEMORY_HINTS=default` ───────────────────────────────────────────────────────────────────
/// `FALCON_MEMORY_HINTS=default` (a test instrument like the other `FALCON_` switches, not a setting): the device takes
/// wgpu's default memory hints instead of Falcon's 4 to 16 MB blocks (`device_memory_hints`), to see whether the
/// laptop's out-of-memory loss goes with them. Any other value, or none, changes nothing.
pub(crate) fn hints_switch_of(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("default")
}

/// The boot line for the switch (None when the variable is not set).
pub(crate) fn hints_boot_line(value: Option<&str>) -> Option<String> {
    let v = value?;
    Some(if hints_switch_of(Some(v)) {
        "boot: FALCON_MEMORY_HINTS=default — the graphics device takes wgpu's default memory hints, not Falcon's 4 to 16 MB blocks (a test switch)".to_string()
    } else {
        format!("boot: FALCON_MEMORY_HINTS={v:?} is not a value this switch knows (only \"default\"); Falcon's memory hints stay")
    })
}

/// The switch, read once (the first call logs its boot line).
pub(crate) fn hints_switch() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let v = std::env::var("FALCON_MEMORY_HINTS").ok();
        if let Some(line) = hints_boot_line(v.as_deref()) {
            crate::support::log_event(&line);
        }
        hints_switch_of(v.as_deref())
    })
}

/// Windows requests one frame. macOS keeps the released two because one is untried there.
/// The renderer owns the platform default. A single decision supplies the request and its boot line.
fn frame_latency_request(value: Option<&str>, default: u32) -> (u32, Option<String>) {
    let Some(value) = value else { return (default, None) };
    let (count, words) = match value.trim() {
        "1" => (1, "one frame"),
        "2" => (2, "two frames"),
        _ => {
            let words = if default == 1 { "one frame" } else { "two frames" };
            return (default, Some(format!("boot: FALCON_FRAME_LATENCY={value:?} is not a value this switch knows (only \"1\" and \"2\"); the default request for {words} stays")));
        }
    };
    (count, Some(format!("boot: FALCON_FRAME_LATENCY={} — asks the window's surface to queue {words}; the driver may keep more (a test switch)", value.trim())))
}

/// The switch, read once (the first call logs its boot line): the number of queued frames requested.
pub(crate) fn frame_latency() -> u32 {
    static FRAMES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FRAMES.get_or_init(|| {
        let v = std::env::var("FALCON_FRAME_LATENCY").ok();
        let (frames, line) = frame_latency_request(v.as_deref(), i_slint_renderer_femtovg::wgpu::DEFAULT_FRAME_LATENCY);
        if let Some(line) = line {
            crate::support::log_event(&line);
        }
        frames
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FIX 4 (`BRIEF-glass-measure-review-fixes.md`): THE ALLOCATOR'S SAMPLE IS RARER AND TIMED. The report walks every
    /// live allocation under the allocator's lock on the drawing thread, so the tick takes it every 5 s (the first tick
    /// at once), and the `memory:` line's allocator part says how long this sample took and the longest since launch;
    /// the out-of-memory line's allocator part stays as it was (above). FALSIFIERS: `SAMPLE_EVERY` back to 1 s; leave the
    /// longest out of `memory_words`.
    #[test]
    fn the_allocator_is_sampled_every_five_seconds_and_the_memory_line_says_how_long_it_took() {
        let t0 = Instant::now();
        assert!(sample_due(None, t0), "the first tick samples");
        assert!(!sample_due(Some(t0), t0 + Duration::from_millis(4900)), "not before 5 s");
        assert!(sample_due(Some(t0), t0 + Duration::from_secs(5)), "due at 5 s");
        let a = AllocSample { blocks: 2, reserved: 32 * MB, allocated: 20 * MB, largest_block: 16 * MB, at: t0, took: Duration::from_micros(860) };
        let pool = falcon_gpu::stage::Fallbacks { scope: 0, deadline: 0 };
        assert_eq!(
            memory_words(Some(&a), Duration::from_micros(12_060), None, pool),
            " · allocator 2 blocks, reserved 32 MB, in use 20 MB, largest block 16 MB, sampled in 0.9 ms (longest 12.1 ms) \
             · upload staging fell back to write_texture: 0 refused by the device, 0 at the 1.5 s deadline"
        );
    }

    #[test]
    fn frame_latency_defaults_and_overrides_on_both_platforms() {
        use i_slint_renderer_femtovg::wgpu::{default_frame_latency, DEFAULT_FRAME_LATENCY};
        #[cfg(windows)]
        assert_eq!(DEFAULT_FRAME_LATENCY, 1);
        #[cfg(target_os = "macos")]
        assert_eq!(DEFAULT_FRAME_LATENCY, 2);

        for (is_macos, expected, default_words) in [(false, 1, "one frame"), (true, 2, "two frames")] {
            let default = default_frame_latency(is_macos);
            assert_eq!(frame_latency_request(None, default), (expected, None));
            for (v, n, words) in [("1", 1, "one frame"), ("2", 2, "two frames")] {
                assert_eq!(frame_latency_request(Some(v), default), (n,
                    Some(format!("boot: FALCON_FRAME_LATENCY={v} — asks the window's surface to queue {words}; the driver may keep more (a test switch)"))));
            }
            for v in ["0", "01", "yes", ""] {
                assert_eq!(frame_latency_request(Some(v), default), (expected,
                    Some(format!("boot: FALCON_FRAME_LATENCY={v:?} is not a value this switch knows (only \"1\" and \"2\"); the default request for {default_words} stays"))));
            }
        }
    }
}
