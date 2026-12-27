//! Working-set admission for photo decodes.
#[cfg(feature = "thumbnail-test-probe")]
pub type BandHook = std::sync::Arc<dyn Fn(&std::path::Path) + Send + Sync>;

#[cfg(feature = "thumbnail-test-probe")]
pub static BEFORE_BANDS: std::sync::Mutex<Option<BandHook>> = std::sync::Mutex::new(None);

#[cfg(feature = "thumbnail-test-probe")]
thread_local! {
    pub static STRIPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static AFTER_STRIP: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

use crate::head::{FinishedPreviewHead, HeadFacts};
use crate::roll_thumb::{self, CoverSize};
use crate::{jpeg_input, SrcKind};
use std::cell::RefCell;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Layout {
    #[default]
    Unknown,
    Jpeg {
        progressive: bool,
        channels: u8,
    },
    Rows {
        source: (u32, u32),
        scratch: usize,
        whole: usize,
    },
    Tiff {
        chunk: (u32, u32),
        entries: usize,
        channels: u32,
        bits: u16,
        compression: u32,
        interleaved: bool,
    },
}

/// Peak simultaneous CPU buffers and work in encoded bytes + expanded bytes + pixels visited.
/// Overflow or an unreadable layout takes the exclusive oversized-job path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub peak: u64,
    pub work: u64,
}
impl Cost {
    pub const UNKNOWN: Self = Self { peak: u64::MAX, work: u64::MAX };

    pub fn raster(dims: (u32, u32), bytes: Option<u64>) -> Self {
        let pixels = u64::from(dims.0) * u64::from(dims.1);
        let peak = bytes.unwrap_or_else(|| pixels.saturating_mul(12));
        Self { peak: peak.max(1), work: peak.saturating_add(pixels) }
    }
}

/// The requested decode stop. Zero means the native source. A cold Library
/// upgrade (keep) needs the 256 px base as well as its own size.
#[derive(Clone, Copy)]
pub struct Target {
    pub long: u32,
    pub thumb: Option<CoverSize>,
    pub keep: bool,
    pub card: bool,
}

impl Target {
    pub fn thumbnail(long: u32) -> Self {
        Self { long, thumb: Some(CoverSize::Long(long)), keep: false, card: false }
    }
    pub fn picture(long: u32, card: bool) -> Self {
        Self { long, thumb: None, keep: false, card }
    }

    /// A suitable embedded base must never wait behind a full read.
    /// Unknown sizes need the existing range check before we can decide.
    pub fn has_preview(self, facts: &HeadFacts) -> bool {
        let (Some(target), Some(main)) = (self.thumb, facts.preview.main_dims) else { return false };
        if !roll_thumb::can_try_shared_preview(facts) { return false; }
        // The Library can publish even an undersized preview while loading.
        self.keep || facts.embedded.iter().take(crate::head::EMBEDDED_CAP).enumerate().any(|(i, image)| {
            facts.preview.declined & (1 << i) == 0 && image.dims.is_none_or(|d| target.covers(d, main))
        })
    }

    /// Directory zero denotes the primary image. A cold Library read starts with the base.
    pub fn tiff_directory(self, facts: &HeadFacts) -> u64 {
        facts.preview.level(if self.keep { 256 } else { self.long }).map_or(0, |l| l.offset)
    }

    pub fn cost(self, facts: &HeadFacts, encoded: u64) -> Cost {
        self.checked_cost(facts, encoded).unwrap_or(Cost::UNKNOWN)
    }

    fn checked_cost(self, facts: &HeadFacts, encoded: u64) -> Option<Cost> {
        let encoded = facts.preview.camera.map_or(encoded, |p| p.len);
        let source = match facts.preview.layout {
            Layout::Rows { source, .. } => source,
            _ => facts.preview.main_dims.or(facts.stored_dims)?,
        };
        if source.0 == 0 || source.1 == 0 {
            return None;
        }
        if let Some(target) = self.thumb.filter(|_| roll_thumb::can_try_shared_preview(facts)) {
            let choices =
                roll_thumb::ordered_candidates(facts, |i, _| facts.preview.declined & (1 << i) == 0).ok()?;
            for image in choices {
                if let Some(dims) = image.dims.filter(|&dims| target.covers(dims, source)) {
                    let bytes = image.range.end.checked_sub(image.range.start)?;
                    let pixels = area(dims);
                    return Some(Cost {
                        peak: pixels.checked_mul(16)?.checked_add(bytes)?,
                        work: pixels.checked_mul(4)?.checked_add(bytes)?,
                    });
                }
            }
        }
        let pixels = area(source);
        let output = if self.long == 0 {
            pixels
        } else {
            area(crate::long_fit(source.0, source.1, self.long).unwrap_or(source))
        };
        let handoff = output.checked_mul(12)?;
        match facts.preview.layout {
            Layout::Rows { scratch, whole, .. } => {
                let peak = if self.keep {
                    crate::still_rows::plan(source, scratch, whole, [256, self.long]).ok()?.map(|p| p.1)
                } else if self.long != 0 {
                    crate::still_rows::plan(source, scratch, whole, [self.long]).ok()?.map(|p| p.1)
                } else {
                    None
                };
                let Some(peak) = peak else { return Some(Cost::raster(source, None)); };
                Some(Cost { peak: peak as u64, work: encoded.checked_add(pixels.checked_mul(4)?)?.checked_add(output)? })
            }
            Layout::Tiff { channels, bits, .. } => {
                if self.keep {
                    if facts.preview.level(256) != facts.preview.level(self.long) {
                        let base = Target::picture(256, false).checked_cost(facts, encoded)?;
                        let upgrade = Target::picture(self.long, false).checked_cost(facts, encoded)?;
                        return Some(Cost {
                            peak: base.peak.max(upgrade.peak),
                            work: base.work.checked_add(upgrade.work)?,
                        });
                    }
                    if let Some(cost) = tiff_cost(facts, encoded, &[256, self.long]) { return Some(cost); }
                }
                if facts.preview.level(self.long).is_some() {
                    return tiff_cost(facts, encoded, &[self.long]);
                }
                let bpp = u64::from(channels).checked_mul(u64::from(bits).div_ceil(8))?;
                let expanded = pixels.checked_mul(bpp)?;
                let whole = expanded.checked_add(pixels.checked_mul(3)?)?;
                let bands = if self.long != 0 && !self.keep {
                    crate::tiff_bands::estimate(facts.preview.layout, source, None, &[self.long])
                } else {
                    None
                };
                let peak = bands.unwrap_or(whole).max(handoff);
                Some(Cost { peak, work: encoded.checked_add(expanded)?.checked_add(pixels)?.checked_add(output)? })
            }
            Layout::Jpeg { progressive, channels } => {
                let d = if self.long == 0 {
                    1
                } else {
                    [8, 4, 2, 1]
                        .into_iter()
                        .find(|&d| source.0.max(source.1).div_ceil(d) >= self.long)
                        .unwrap_or(1)
                };
                let scaled = area((source.0.div_ceil(d), source.1.div_ceil(d)));
                let channels = u64::from(channels.max(1));
                let blocks = u64::from(source.0.div_ceil(8)).checked_mul(u64::from(if progressive {
                    source.1.div_ceil(8)
                } else {
                    4
                }))?;
                let coefficients = blocks.checked_mul(channels)?.checked_mul(128)?;
                let planes = scaled.checked_mul(channels + 3)?;
                let camera = facts.preview.camera.is_some();
                let input = if self.card || camera { encoded } else { encoded.min(jpeg_input::BLOCK as u64) };
                let mut peak = coefficients.checked_add(planes)?.max(handoff).checked_add(input)?;
                if camera { peak = peak.max(crate::raw_preview::TABLE_ROOM); }
                Some(Cost { peak, work: encoded.checked_add(pixels)?.checked_add(planes)?.checked_add(output)? })
            }
            Layout::Unknown if facts.kind_by_bytes == Some(SrcKind::Jpeg) => None,
            Layout::Unknown => Some(Cost::raster(source, None)),
        }
    }
}
/// One directory expansion with independent filters and outputs. A Library
/// pair spanning two directories has separate passes and is priced above.
pub fn tiff_cost(facts: &HeadFacts, encoded: u64, longs: &[u32]) -> Option<Cost> {
    let main = facts.preview.main_dims.or(facts.stored_dims)?;
    let level = facts.preview.level(*longs.first()?);
    let (source, layout, bytes) = level.map_or((main, facts.preview.layout, encoded), |l| (l.size, l.layout, l.encoded));
    let Layout::Tiff { channels, bits, .. } = layout else { return None; };
    let expanded = area(source).checked_mul(u64::from(channels))?.checked_mul(u64::from(bits).div_ceil(8))?;
    let output = longs.iter().try_fold(0u64, |sum, &long| {
        if facts.preview.level(long) != level { return None; }
        sum.checked_add(area(crate::long_fit(main.0, main.1, long)?))
    })?;
    let peak = crate::tiff_bands::estimate(layout, main, level, longs)?;
    Some(Cost {
        peak: peak.max(output.checked_mul(12)?),
        work: bytes.checked_add(expanded)?.checked_add(area(source))?.checked_add(output)?,
    })
}

fn area((w, h): (u32, u32)) -> u64 {
    u64::from(w) * u64::from(h)
}

/// Carries the decoder's own bounded header across queue deferral. Scoped to one
/// synchronous decode on the executing worker, including nested Rayon calls.
pub struct Input {
    pub file: File,
    pub head: FinishedPreviewHead,
}

impl Input {
    pub fn open(shot: &crate::Shot) -> crate::Result<Option<Self>> {
        if !shot.has_jpg { return crate::raw_preview::open(shot); }
        let Some(path) = shot.jpg.as_deref() else { return Ok(None) };
        let mut file = File::open(path)?;
        Ok(crate::head::try_finished_preview_head(shot, &mut file)?.map(|head| Self { file, head }))
    }
    pub fn stamp(&self) -> (u64, std::time::SystemTime) {
        (self.head.version.len, self.head.version.modified)
    }
    pub fn len_bytes(&self) -> u64 {
        self.head.version.len
    }
    pub(super) fn parts(self) -> (File, jpeg_input::Version, Vec<u8>) {
        (self.file, self.head.version, self.head.prefix)
    }
}

/// One bounded handoff. After the shared scratch drops, only the requested
/// output remains charged, until its original worker picks it up or retires.
pub struct TiffSize {
    pub long: u32,
    pub stop: Arc<AtomicBool>,
    picture: Mutex<Option<(crate::streaming_rgb8::Picture, Claim)>>,
}
impl TiffSize {
    pub fn new(long: u32, stop: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self { long, stop, picture: Mutex::default() })
    }
    pub fn ready(&self) -> bool {
        self.picture.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
    pub(crate) fn deliver(&self, picture: crate::streaming_rgb8::Picture, grant: &mut Claim) {
        let bytes = picture.rgb.len() as u64;
        // Transfer ownership of already reserved bytes without releasing or
        // charging them a second time between the two workers.
        grant.bytes -= bytes;
        let output = Claim { bytes, limit: grant.limit, account: grant.account.clone() };
        *self.picture.lock().unwrap_or_else(|e| e.into_inner()) = Some((picture, output));
    }
    pub(crate) fn take(&self) -> Option<crate::streaming_rgb8::Picture> {
        self.picture.lock().unwrap_or_else(|e| e.into_inner()).take().map(|(p, _)| p)
    }
}

/// The native queue owns scheduling, promotion and wakeups. The reader seals
/// the list when the first source rows are ready. A late fit must first
/// extend the same checked reservation, before it can accept those rows.
pub trait TiffPass: Send + Sync {
    fn sizes(&self, seal: bool) -> Vec<Arc<TiffSize>>;
    fn charged(&self, bytes: u64);
    fn finished(&self);
}

#[derive(Clone)]
pub struct TiffJob {
    pub facts: Arc<HeadFacts>,
    pub size: Arc<TiffSize>,
    pub upgrade: Option<Arc<TiffSize>>,
    pub pass: Arc<dyn TiffPass>,
    pub upgrade_pass: Option<Arc<dyn TiffPass>>,
    pub stamp: (u64, std::time::SystemTime),
}

struct Active {
    path: PathBuf,
    input: Option<Input>,
    tiff: Option<TiffJob>,
    camera_dims: Option<(u32, u32)>,
    stop: Arc<AtomicBool>,
}
thread_local! { static CURRENT: RefCell<Option<Active>> = const { RefCell::new(None) }; }

pub fn run<T>(path: &Path, input: Option<Input>, stop: Arc<AtomicBool>, body: impl FnOnce() -> T) -> T {
    run_with_tiff(path, input, stop, None, body)
}

pub fn run_with_tiff<T>(path: &Path, input: Option<Input>, stop: Arc<AtomicBool>, tiff: Option<TiffJob>,
                        body: impl FnOnce() -> T) -> T {
    struct Restore(Option<Active>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT.replace(self.0.take());
        }
    }
    let _guard = Restore(CURRENT.replace(Some(Active { path: path.to_owned(), input, tiff, camera_dims: None, stop })));
    body()
}

/// The embedded JPEG actually read by this job. The scheduler's earlier
/// table candidate can still lose to a different JPEG during validation.
pub fn camera_dimensions() -> Option<(u32, u32)> {
    CURRENT.with_borrow(|v| v.as_ref()?.camera_dims)
}

pub(super) fn camera_read(path: &Path, dims: (u32, u32)) {
    CURRENT.with_borrow_mut(|v| {
        if let Some(job) = v.as_mut().filter(|job| job.path == path) {
            job.camera_dims = Some(dims);
        }
    });
}

pub(super) fn tiff_first(path:&Path)->Option<TiffJob> {
    CURRENT.with_borrow(|v| v.as_ref().filter(|a| a.path == path)?.tiff.clone())
}

pub(crate) fn tiff(path: &Path, long: u32) -> Option<TiffJob> {
    CURRENT.with_borrow_mut(|v| {
        let job = &mut v.as_mut().filter(|a| a.path == path)?.tiff;
        let base = job.as_ref()?.size.long == long;
        if !base && job.as_ref()?.upgrade.as_ref()?.long != long { return None; }
        let mut current = job.take()?;
        if let Some(pass) = current.upgrade_pass.take() {
            let second = TiffJob { size: current.upgrade.take()?, pass, ..current.clone() };
            // A different directory must keep its own grant, stop checks and row zero.
            if !base { return Some(second); }
            *job = Some(second);
        } else if !base {
            // The base may have appeared in the common cache after dispatch.
            current.size = current.upgrade.take()?;
        }
        Some(current)
    })
}

pub(crate) fn upgrade(path: &Path, long: u32) -> Option<Arc<TiffSize>> {
    CURRENT.with_borrow(|v| {
        let job = v.as_ref().filter(|a| a.path == path)?.tiff.as_ref()?;
        job.upgrade.as_ref().filter(|s| s.long == long).cloned()
    })
}

pub fn take(path: &Path) -> Option<Input> {
    CURRENT.with_borrow_mut(|v| v.as_mut().filter(|a| a.path == path)?.input.take())
}
pub fn put(input: Input) {
    CURRENT.with_borrow_mut(|v| {
        if let Some(a) = v {
            a.input = Some(input);
        }
    });
}
pub(super) fn stop() -> Option<Arc<AtomicBool>> {
    CURRENT.with_borrow(|v| v.as_ref().map(|a| a.stop.clone()))
}

/// Same working fraction as the TIFF strip decoder. Windows may run out of commit
/// before it runs out of physical pages.
fn free_bytes() -> u64 {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m =
            MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
            return m.ullAvailPhys.min(m.ullAvailPageFile);
        }
    }
    crate::avail_ram_bytes().unwrap_or(0)
}

pub(super) fn sniff(path: &Path) -> Option<Vec<u8>> {
    CURRENT.with_borrow(|v| {
        let bytes = &v.as_ref().filter(|a| a.path == path)?.input.as_ref()?.head.prefix;
        Some(bytes[..bytes.len().min(crate::SNIFF_HEAD_BYTES)].to_vec())
    })
}

/// Scoped jobs must never wait on a source held by another worker with a grant.
pub fn active() -> bool {
    CURRENT.with_borrow(Option::is_some)
}

// Queue prices decide who may start, including the first oversized job.
// Replace estimates with a checked byte claim at the allocation boundary.
// This is shared by the native queues, synchronous reads and export.
use crate::{DecodeError, Result};
use std::sync::{LazyLock, Mutex};

#[derive(Default, Debug)]
pub struct Account {
    held: Mutex<u64>,
    injected: Option<u64>,
}

static MEMORY: LazyLock<Arc<Account>> = LazyLock::new(Default::default);

#[cfg(any(test, feature = "thumbnail-test-probe"))]
thread_local! {
    static TEST_ROOM: RefCell<Option<Arc<Account>>> = const { RefCell::new(None) };
}

pub fn account() -> Arc<Account> {
    #[cfg(any(test, feature = "thumbnail-test-probe"))]
    if let Some(test) = TEST_ROOM.with_borrow(Clone::clone) {
        return test;
    }
    MEMORY.clone()
}

#[cfg(any(test, feature = "thumbnail-test-probe"))]
pub fn with_room<T>(bytes: u64, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Arc<Account>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_ROOM.replace(self.0.take());
        }
    }
    let _guard =
        Restore(TEST_ROOM.replace(Some(Arc::new(Account { held: Mutex::default(), injected: Some(bytes) }))));
    f()
}

impl Account {
    #[cfg(any(test, feature = "thumbnail-test-probe"))]
    pub fn held_bytes(&self) -> u64 { *self.lock() }

    fn lock(&self) -> std::sync::MutexGuard<'_, u64> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    // One eighth still controls scheduling and parallelism. Leave that
    // much free for ordinary work when the first oversized job runs.
    fn usable(&self) -> u64 {
        self.injected.unwrap_or_else(|| {
            let free = free_bytes();
            free - free / 8
        })
    }

    pub fn working_room(&self) -> u64 {
        let held = self.lock();
        let limit = self.usable();
        (limit / 7).min(limit.saturating_sub(*held))
    }
    pub fn remaining(&self) -> u64 {
        let held = self.lock();
        self.usable().saturating_sub(*held)
    }
}

pub fn working_room() -> u64 {
    account().working_room()
}
pub fn remaining() -> u64 {
    account().remaining()
}

#[derive(Debug)]
pub(crate) struct Claim {
    bytes: u64,
    limit: u64,
    account: Arc<Account>,
}

impl Claim {
    pub(crate) fn resize(&mut self, what: &str, bytes: u64) -> Result<()> {
        let mut held = self.account.lock();
        if self.limit == 0 {
            self.limit = self.account.usable();
        }
        let other = *held - self.bytes;
        let room = self.limit.saturating_sub(other);
        if bytes > room || bytes > isize::MAX as u64 {
            let reason = format!("{what} needs {bytes} bytes, {room} bytes available");
            // Some hardware and thumbnail boundaries carry just the enum.
            // Keep the first counted refusal for each route in the decode log.
            crate::note_once(&format!("memory-{what}"), reason.clone());
            return Err(anyhow::Error::new(DecodeError::Oom).context(reason));
        }
        *held = other + bytes;
        self.bytes = bytes;
        Ok(())
    }
    pub(crate) fn capacity(&self) -> usize {
        self.limit.saturating_sub(*self.account.lock() - self.bytes).min(isize::MAX as u64) as usize
    }
    pub(crate) fn working_share(&self) -> u64 {
        (self.limit / 7).min(self.limit.saturating_sub(*self.account.lock() - self.bytes))
    }
}
impl Drop for Claim {
    fn drop(&mut self) {
        *self.account.lock() -= self.bytes;
    }
}

pub(crate) fn claim(what: &str, bytes: u64) -> Result<Claim> {
    let mut reservation = Claim { bytes: 0, limit: 0, account: account() };
    reservation.resize(what, bytes)?;
    Ok(reservation)
}

/// Hold the Windows HEIC lane's host buffers through the last readback.
pub fn heic_claim(bytes: u64) -> Result<impl Drop> {
    claim("HEIC hardware", bytes)
}

pub fn heic_stopped() -> bool {
    CURRENT.with_borrow(|job| job.as_ref().is_some_and(|a| a.stop.load(std::sync::atomic::Ordering::Relaxed)))
}

/// Saturation cannot grant an overflowing size, even in a test with unlimited room.
pub(crate) fn raster(what: &str, w: u32, h: u32, bpp: u64, scratch: u64) -> Result<Claim> {
    crate::guard_source_dims(w, h, what)?;
    claim(what, area((w, h)).saturating_mul(bpp).saturating_add(scratch))
}

pub(crate) fn png_rows(w: u32) -> u64 {
    512 * 1024 + 64 * u64::from(w)
}

pub(crate) fn png(
    w: u32,
    h: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    keep: crate::Keep,
    mark: bool,
) -> Result<Claim> {
    let channels = color.samples() as u64;
    // Raw BE bytes become native samples before grey expansion. The BE
    // vector drops before that expansion. 8-bit RGB/A move when kept.
    let bpp = if mark {
        if channels == 4 {
            4
        } else {
            channels + 4
        }
    } else if depth == png::BitDepth::Sixteen {
        (4 * channels).max(2 * (channels + if channels < 3 { channels + 2 } else { 0 }))
    } else if channels == 3 || (channels == 4 && keep.alpha) {
        channels
    } else {
        channels + if channels == 2 && keep.alpha { 4 } else { 3 }
    };
    raster(if mark { "watermark PNG" } else { "PNG" }, w, h, bpp, png_rows(w))
}

pub(crate) fn webp_scratch(w: u32, h: u32, lossy: bool, alpha: bool, animated: bool, encoded: u64) -> u64 {
    // The format bounds the whole canvas to a u32 pixel count. Padded VP8
    // planes use 384 bytes per macroblock. VP8L may hold predictor, colour
    // and entropy grids. The VP8 partitions can overlap during growth.
    let n = area((w, h));
    let extra = if animated { 8 * n } else { 0 };
    let grids = 14 * area((w.div_ceil(4), h.div_ceil(4)));
    let codec = if lossy {
        let blocks = area((w.div_ceil(16), h.div_ceil(16)));
        blocks * 384 + u64::from(w.div_ceil(16)) * 1024 + if alpha { 5 * n + grids } else { 0 }
    } else {
        grids + if !alpha { 4 * n } else { 0 }
    };
    (extra + codec + u64::from(w) + 128 * 1024).saturating_add(if lossy { encoded.saturating_mul(2) } else { 0 })
}

pub(crate) fn dng(size: (u32, u32), padded: u64, bpp: u64) -> Result<Claim> {
    claim("RAW DNG", padded.saturating_add(area(size)).saturating_mul(bpp))
}

pub(crate) fn raw_work(what: &str, (w, h): (u32, u32), active: (usize, usize), components: u64) -> Result<Claim> {
    let pixels = (active.0 as u64).saturating_mul(active.1 as u64);
    let sensor = u64::from(w) * u64::from(h);
    let components = components.max(1);
    let scaled = sensor.saturating_mul(4u64.saturating_mul(components));
    let work = scaled.saturating_add(
        (scaled.saturating_add(pixels.saturating_mul(12))).max(pixels.saturating_mul(if components == 4 {
            28
        } else {
            24
        })),
    );
    claim(what, work)
}

pub(crate) fn xtrans(count: usize, width: usize, height: usize) -> Result<Claim> {
    if width > i32::MAX as usize || height > i32::MAX as usize {
        return Err(DecodeError::Oom.into());
    }
    // Markesteijn keeps a cropped mosaic, RGB and two green bounds.
    // Its 64x64 tile uses eight directional RGB/derivative/mask sets
    // and a Lab grid. Different workers process independent tiles.
    let pixels = width as u64 * height as u64;
    let tiles = |side: usize| side.saturating_sub(34).div_ceil(30) as u64;
    let jobs = tiles(width) * tiles(height);
    let helpers = jobs.min(rayon::current_num_threads() as u64);
    let workspace = jobs.next_power_of_two().max(4).saturating_mul(32).saturating_add(helpers * 64 * 64 * 148);
    let bytes =
        (count as u64).saturating_mul(4).saturating_add(pixels.saturating_mul(24)).saturating_add(workspace);
    claim("X-Trans source", bytes)
}

pub(crate) fn jxl_render(grant: &mut Claim, size: (u32, u32), planes: u64, output: u64) -> Result<usize> {
    // Three sets of floating-point grids per colour or extra plane.
    let grids = area(size).saturating_mul(planes.saturating_mul(12));
    grant.resize(
        "JPEG XL render",
        grant.bytes.saturating_add(grids).saturating_add(area(size).saturating_mul(output)),
    )?;
    Ok(grids as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{is_oom, Keep};
    const W: u32 = 56_000;
    const H: u32 = 55_296;

    fn boundary(check: impl Fn() -> Result<Claim>) {
        let bytes = with_room(u64::MAX, || check().unwrap().bytes);
        assert!(bytes > 0);
        with_room(bytes, || {
            let grant = check().unwrap();
            assert!(claim("overlap", 1).is_err_and(|e| is_oom(&e)));
            drop(grant);
            assert_eq!(remaining(), bytes);
        });
        with_room(bytes - 1, || {
            let e = check().unwrap_err();
            assert!(is_oom(&e) && e.to_string().contains(&bytes.to_string()), "{e:#}");
        });
    }

    #[test]
    fn round272_jpeg_and_preview_stops() {
        // A genuine SOF, without scan data. Progressive storage at a
        // one-eighth stop must still include every full-frame block.
        for progressive in [true, false] {
            let [a, b] = (H as u16).to_be_bytes();
            let [c, d] = (W as u16).to_be_bytes();
            let marker = if progressive { 194 } else { 192 };
            let input = [255, 216, 255, marker, 0, 11, 8, a, b, c, d, 1, 1, 17, 0, 255, 217];
            let mut dec = jpeg_decoder::Decoder::new(input.as_slice());
            dec.read_info().unwrap();
            for (name, size) in [("JPEG", W), ("JPEG (scaled)", 256), ("Library preview", 1920)] {
                dec.scale(size as u16, size as u16).unwrap();
                let cost = dec.working_bytes(false, 4).unwrap();
                if progressive {
                    assert!(cost >= area((W, H)) * 2);
                }
                boundary(|| claim(name, cost));
            }
            if progressive {
                let compact = dec.working_bytes(true, 4).unwrap();
                assert!(compact < dec.working_bytes(false, 4).unwrap());
                boundary(|| claim("compact JPEG", compact));
            } else {
                boundary(|| claim("Library paired preview", 2 * dec.working_bytes(false, 4).unwrap()));
            }
        }
    }

    #[test]
    fn round272_png_and_watermark() {
        use png::{BitDepth::*, ColorType::*};
        for color in [Rgb, Rgba, Grayscale, GrayscaleAlpha] {
            boundary(|| png(W, H, color, Eight, Keep::NONE, false));
            boundary(|| png(W, H, color, Sixteen, Keep::ALL, false));
            boundary(|| png(W, H, color, Eight, Keep::ALL, true));
        }
    }

    #[test]
    fn round272_platform_frames_and_thumbnail() {
        for (name, bytes) in [
            ("WIC frame", 7),
            ("WIC thumbnail", 7),
            ("WIC transform", 8),
            ("WIC scaler", 11),
            ("ImageIO source", 8),
            ("ImageIO frame", 8),
        ] {
            boundary(|| raster(name, W, H, bytes, 0));
        }
    }

    #[test]
    fn round272_other_stills_and_raw() {
        for (name, bytes, scratch) in [
            ("BMP", 3, 16 * 1024 + u64::from(W)),
            ("GIF first picture", 7, 128 * 1024),
            ("GIF rectangle", 5, u64::from(W)),
            ("GIF playback", 12, 128 * 1024),
            ("WebP", 4, webp_scratch(W, H, true, true, true, 1 << 20)),
            ("WebP", 3, webp_scratch(W, H, false, false, false, 1 << 20)),
        ] {
            boundary(|| raster(name, W, H, bytes, scratch));
        }
        boundary(|| {
            let mut grant = claim("JPEG XL codestream", 1 << 20)?;
            jxl_render(&mut grant, (W, H), 3, 3)?;
            Ok(grant)
        });
        boundary(|| dng((W, H), area((W, H)), 2));
        for what in ["RAW viewer source", "RAW export source"] {
            boundary(|| raw_work(what, (W, H), (W as usize, H as usize), 1));
        }
        boundary(|| xtrans(area((W, H)) as usize, W as usize, H as usize));
        for (name, scratch) in
            [("BMP", W * 6 + 16 * 1024), ("PNG", png_rows(W) as u32), ("GIF", W * 8 + 128 * 1024)]
        {
            let total =
                crate::streaming_rgb8::peak_bytes((W, H), &[(256, 252)]).unwrap() as u64 + u64::from(scratch);
            boundary(|| claim(name, total));
        }
    }
}
