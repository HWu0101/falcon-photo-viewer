//! Texture uploads that never make the drawing thread wait (15 November 2026, the drag-smoothness round,
//! stages 4 and 5).
//!
//! WHAT WAS WRONG. Falcon uploads photos on its own thread, on the same wgpu device and queue the interface
//! draws with. `queue.write_texture` (and `create_texture_with_data`, which is a create plus that) holds the
//! queue's pending-writes lock while it allocates a staging buffer for the WHOLE write and copies into it;
//! the frame being drawn needs that lock for its own small writes and for its submit. Every such staging
//! buffer, and every plane texture made for one upload, is also a separate allocation from the driver, made
//! and freed under the allocator's lock, and freed on whichever thread next submits: usually the drawing
//! thread. Measured on the owner's PC (a standalone rig, `agent_scratch/drag_fix/probe/RESULT.md`): a 120 Hz
//! frame loop waits up to 55 ms behind ten full-size uploads a second.
//!
//! WHAT THIS DOES INSTEAD (the rig's "S4" shape, minus reusing output textures):
//! - [`StagePool`]: staging buffers that wgpu does not allocate per upload. `MAP_WRITE | COPY_SRC` buffers in
//!   coarse size classes, kept mapped while free. An upload takes one, fills it with NO wgpu lock held (it is
//!   plain mapped memory), unmaps it, copies it into the texture with `copy_buffer_to_texture` inside the
//!   upload's own submit, and asks for it to be mapped again (`map_async`); it is free again when that
//!   answers. A folder of one camera allocates its buffers once.
//! - [`TexCache`]: the textures an upload only reads from (the three YUV planes, the source of a colour or
//!   rotation pass) are kept by size and reused, not made and dropped per upload.
//! - Nothing here ever waits inside wgpu: a full pool is waited for with `poll(Poll)` and a short sleep
//!   (`poll(Wait)` would hold the device's fence for the whole wait and block the drawing thread's submit),
//!   with an exit on the lost-device latch and on a deadline, after which the caller falls back to
//!   `write_texture` for that one upload.
//!
//! WHAT IT MAY HOLD (stage 5, after the review). Both the pool and the kept textures have a size they cannot
//! exceed, and neither keeps what is not used:
//! - the pool's budget is a few uploads' worth of the largest upload seen ([`StagePool::budget`]), never
//!   more than a share of the device's memory (but always one upload: a pooled buffer that is dropped right
//!   after is no more memory than the buffer `write_texture` would have made);
//! - a free buffer up to [`CLASS_SLACK`] times the size asked for serves, so zoom tiles of changing sizes
//!   share buffers and do not each open a class of their own;
//! - over the budget, free buffers go, least recently used first; a buffer or a kept texture not used for
//!   [`AGE_OUT`] goes;
//! - a source texture is kept only from the second time its size is asked for ([`TexCache::get`]): a zoom
//!   tile's one-off size is made, used and dropped as before.
//!
//! WHAT IT CANNOT DO AND SO DOES NOT TRY ([`StagePool::acquire`]): a buffer over the device's own limit
//! (`max_buffer_size`, 256 MiB on the app's device: a padded RGBA frame over about 67 MP), or one the device
//! refuses to make (out of memory), is not made. The upload takes `write_texture`, as it did before stage 4.
//!
//! The bytes that reach the texture are the same either way (`tests/staged_upload.rs` compares the old path
//! and this one byte for byte). Only where they travel changes.
//!
//! THREADS. A `Stager` belongs to one thread (the app's upload thread). `map_async` callbacks may run on any
//! thread that polls or submits; they only store one atomic.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Single-image uploads smaller than this keep `write_texture`: tiny uniform, LUT, thumbnail and
/// backdrop writes. The Library's batched cells borrow this minimum class even for a partial batch.
pub const STAGE_FLOOR: u64 = 1 << 20;

/// wgpu's row pitch for buffer-to-texture copies.
const ROW_ALIGN: u32 = 256;

/// A free buffer of up to this many times the class asked for may serve the upload (stage 5). Two: the
/// spare half is memory already held, and without it every zoom-tile size opened a class of its own.
pub const CLASS_SLACK: u64 = 2;

/// A staging buffer or a kept source texture not used for this long is dropped (stage 5: each has its own
/// clock; before, any upload restarted one clock for everything). The builder's number: long enough that a
/// person looking at one photo for a while does not pay for the buffers again at the next step, short
/// enough that the memory is not held through a pause.
pub const AGE_OUT: Duration = Duration::from_secs(60);

/// The size class of a staging buffer for `bytes`: the next power of two up to 16 MiB, then the next
/// multiple of 8 MiB. Coarse on purpose, so photos of one camera (and their turned and cropped relatives)
/// share buffers; above 16 MiB at most 8 MiB is spare per buffer.
pub fn stage_class(bytes: u64) -> u64 {
    const STEP: u64 = 8 << 20;
    if bytes <= 16 << 20 {
        bytes.max(STAGE_FLOOR).next_power_of_two()
    } else {
        bytes.div_ceil(STEP) * STEP
    }
}

/// `row_bytes` rounded up to wgpu's copy pitch.
pub fn padded_row(row_bytes: u32) -> u32 {
    row_bytes.div_ceil(ROW_ALIGN) * ROW_ALIGN
}

const READY: u8 = 0; // mapped and free
const LOANED: u8 = 1; // handed out to an upload
const DEAD: u8 = 2; // its map failed (a lost device): never used again
const MAPPING: u8 = 3; // handed back; free when the device has run its copy and mapped it again

struct Slot {
    buf: wgpu::Buffer,
    class: u64,
    state: Arc<AtomicU8>,
    used: Instant,
}

impl Slot {
    fn is(&self, state: u8) -> bool {
        self.state.load(Ordering::Acquire) == state
    }
}

/// A mapped staging buffer on loan from a [`StagePool`]. Fill it, `unmap` it, copy from it, submit, then
/// hand it back with [`StagePool::recycle`].
pub struct Staged {
    state: Arc<AtomicU8>,
    serial: u64,
    /// The buffer (mapped for writing over its whole size).
    pub buf: wgpu::Buffer,
}

/// The pool of staging buffers. See the module's top.
pub struct StagePool {
    slots: Vec<Slot>,
    /// How many buffers one size keeps on their way back before an upload waits for one. Three lets
    /// back-to-back uploads run without waiting; two on a card that shares the system's memory. (One upload
    /// that needs more of one size at once than this, three equal planes, gets them: it must never wait
    /// for itself.)
    per_class: usize,
    /// The budget, in uploads' worth of the largest upload seen: the same three or two.
    sets: u64,
    /// The budget's ceiling: a share of the device's memory (see [`Stager::new`]).
    memory_cap: u64,
    /// The app's lost-device latch: the wait loop leaves at once when it is set, and nothing is created.
    lost: Arc<AtomicBool>,
    /// Bytes held by the pool's buffers, for the app's memory lines.
    resident: Arc<AtomicU64>,
    /// Bumped by [`StagePool::clear`], so a buffer on loan across a clear is not put back.
    serial: u64,
    last_used: Instant,
    /// Bytes on loan to the upload in progress, and the most one upload has needed since the last clear.
    upload_now: u64,
    largest_upload: u64,
    /// A test's knob ([`StagePool::assume_buffer_limit`]); `None` = ask the device, as the app always does.
    assumed_limit: Option<u64>,
    /// How long an upload waits for a buffer on its way back: [`ACQUIRE_DEADLINE`], or a row's
    /// ([`StagePool::assume_deadline`]).
    deadline: Duration,
}

/// How long an upload waits for a pooled buffer before it falls back to `write_texture` for itself.
const ACQUIRE_DEADLINE: Duration = Duration::from_millis(1500);

/// 18 November 2026 (the out-of-memory hunt, `REPORT-read-oom-cause.md` candidate A): how often an upload fell back to
/// `queue.write_texture` (whose staging buffer, refused, loses the whole device) and why. Plain counters for the app's
/// `memory:` line; an upload under [`STAGE_FLOOR`] is the normal path and is not counted.
static FALLBACK_SCOPE: AtomicU64 = AtomicU64::new(0);
static FALLBACK_DEADLINE: AtomicU64 = AtomicU64::new(0);
/// Where the line about an out-of-memory refusal goes (the app's log); none set: no line.
static OOM_NOTE: std::sync::RwLock<Option<fn(&str)>> = std::sync::RwLock::new(None);

/// The pool's falls back to `write_texture` since the process started, by reason.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fallbacks {
    /// The device refused a new pooled buffer inside the pool's error scopes (out of memory, or a validation rule).
    pub scope: u64,
    /// No pooled buffer came back within [`ACQUIRE_DEADLINE`] (1.5 s).
    pub deadline: u64,
}

pub fn fallbacks() -> Fallbacks {
    Fallbacks { scope: FALLBACK_SCOPE.load(Ordering::Relaxed), deadline: FALLBACK_DEADLINE.load(Ordering::Relaxed) }
}

/// Sets where the one line each out-of-memory refusal of a pooled buffer goes (the app's log).
pub fn set_oom_note(note: Option<fn(&str)>) {
    if let Ok(mut n) = OOM_NOTE.write() {
        *n = note;
    }
}

/// Says that the pool's out-of-memory scope caught a refusal of a `bytes` buffer, with the error's text: one line to
/// where [`set_oom_note`] points. [`StagePool::acquire`] calls it; public so a row can drive it (a working device
/// cannot be made to refuse for want of memory).
pub fn note_oom(bytes: u64, error: &str) {
    if let Some(note) = OOM_NOTE.read().ok().and_then(|n| *n) {
        note(&oom_caught_line(bytes, error));
    }
}

/// The line written when the pool's out-of-memory scope caught a refusal (its whole text on one line).
pub fn oom_caught_line(bytes: u64, error: &str) -> String {
    let text = error.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" | ");
    format!(
        "upload staging: the device refused a {} MB staging buffer (out of memory, caught by the pool's error scope; this upload takes queue.write_texture) — {text}",
        bytes.div_ceil(1 << 20)
    )
}

impl StagePool {
    /// `per_class` and the budget's uploads' worth are one number (three, or two on shared memory);
    /// `memory_cap`: the most the pool may keep, whatever the uploads' size (one upload always fits).
    pub fn new(per_class: usize, memory_cap: u64, lost: Arc<AtomicBool>) -> StagePool {
        let per_class = per_class.max(1);
        StagePool {
            slots: Vec::new(),
            per_class,
            sets: per_class as u64,
            memory_cap,
            lost,
            resident: Arc::new(AtomicU64::new(0)),
            serial: 0,
            last_used: Instant::now(),
            upload_now: 0,
            largest_upload: 0,
            assumed_limit: None,
            deadline: ACQUIRE_DEADLINE,
        }
    }

    /// FOR A TEST ONLY: wait at most `deadline` for a buffer on its way back (the app always waits
    /// [`ACQUIRE_DEADLINE`]), so a row can run the deadline's exit without holding a map back for 1.5 s.
    pub fn assume_deadline(&mut self, deadline: Duration) {
        self.deadline = deadline;
    }

    /// FOR A TEST ONLY: take `limit` as the device's largest buffer, not what the device says. A row sets
    /// it above a small device's real limit, so that `create_buffer` itself refuses (a real validation
    /// error) and the error scope's exit is run, which the limit check would otherwise always spare.
    pub fn assume_buffer_limit(&mut self, limit: u64) {
        self.assumed_limit = Some(limit);
    }

    /// The pool's resident bytes, shared so another thread can read them.
    pub fn resident_counter(&self) -> Arc<AtomicU64> {
        self.resident.clone()
    }

    pub fn resident_bytes(&self) -> u64 {
        self.resident.load(Ordering::Relaxed)
    }

    /// How many buffers the pool holds (tests).
    pub fn buffers(&self) -> usize {
        self.slots.len()
    }

    /// How many of them are free to hand out right now (tests).
    pub fn ready_buffers(&self) -> usize {
        self.slots.iter().filter(|s| s.is(READY)).count()
    }

    pub fn last_used(&self) -> Instant {
        self.last_used
    }

    /// What the pool may hold while an upload needs `need_now` bytes of it: [`StagePool::sets`] uploads'
    /// worth of the largest upload seen (so back-to-back uploads of one camera never wait), not more than
    /// the memory share, and never less than the upload in hand.
    pub fn budget(&self, need_now: u64) -> u64 {
        let one = self.largest_upload.max(need_now);
        (self.sets * one).min(self.memory_cap.max(one))
    }

    fn recount(&self) {
        self.resident.store(self.slots.iter().map(|s| s.class).sum(), Ordering::Relaxed);
    }

    /// Drops the least recently used free buffer; false when none is free.
    fn drop_one_free(&mut self) -> bool {
        let Some(i) = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.is(READY))
            .min_by_key(|(_, s)| s.used)
            .map(|(i, _)| i)
        else {
            return false;
        };
        self.slots.swap_remove(i);
        self.recount();
        true
    }

    /// A mapped buffer of at least `bytes`, or `None` when the caller should use `write_texture` for this
    /// upload instead: the upload is under [`STAGE_FLOOR`]; the device is lost; the buffer would be over the
    /// device's own limit; the device refuses to make it; or no buffer came back within the deadline. Never
    /// blocks inside wgpu, and never panics for a buffer it cannot have.
    pub fn acquire(&mut self, device: &wgpu::Device, bytes: u64) -> Option<Staged> {
        if bytes < STAGE_FLOOR || self.lost.load(Ordering::Relaxed) {
            return None;
        }
        let class = stage_class(bytes);
        // Stage 5 (the review's must-fix): the device's own limit. `create_buffer` over it is a validation
        // error and the "mapped" buffer it returns panics when read; the old path uploaded such a frame.
        if class > self.assumed_limit.unwrap_or_else(|| device.limits().max_buffer_size) {
            return None;
        }
        self.last_used = Instant::now();
        let before = self.slots.len();
        self.slots.retain(|s| !s.is(DEAD));
        if self.slots.len() != before { self.recount(); }
        let fits = |s: &Slot| s.class >= class && s.class <= class.saturating_mul(CLASS_SLACK);
        let deadline = Instant::now() + self.deadline;
        loop {
            // The lost-device check comes first in every turn: nothing is made or waited for on a lost device.
            if self.lost.load(Ordering::Relaxed) {
                return None;
            }
            // A free buffer of the class, or the smallest free one within the slack.
            if let Some(i) = self
                .slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.is(READY) && fits(s))
                .min_by_key(|(_, s)| s.class)
                .map(|(i, _)| i)
            {
                let s = &mut self.slots[i];
                s.state.store(LOANED, Ordering::Release);
                s.used = Instant::now();
                self.upload_now += s.class;
                return Some(Staged {
                    state: s.state.clone(),
                    serial: self.serial,
                    buf: s.buf.clone(),
                });
            }
            let count = |want: u8| self.slots.iter().filter(|s| s.is(want) && fits(s)).count();
            let (loaned, mapping) = (count(LOANED), count(MAPPING));
            let any_mapping = self.slots.iter().any(|s| s.is(MAPPING));
            // Under the size's count: make one. At the count with none on its way back: every buffer of
            // the size is on loan to the upload that is asking (three planes of one size), and waiting
            // would be waiting for itself, so it gets one more.
            if loaned + mapping < self.per_class || mapping == 0 {
                // The budget: free buffers of other sizes go first, least recently used first. If the
                // pool is still over it, the room is held by buffers on their way back: wait for one.
                let need_now = self.upload_now + class;
                while self.resident_bytes() + class > self.budget(need_now) && self.drop_one_free() {}
                if self.resident_bytes() + class <= self.budget(need_now) || !any_mapping {
                    // A new buffer, mapped from birth, inside error scopes: a device that refuses it (out
                    // of memory, or a rule this code did not foresee) says so here, and the upload takes
                    // the old path, where before stage 5 the next line panicked.
                    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
                    let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                    let buf = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("falcon-stage"),
                        size: class,
                        usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                        mapped_at_creation: true,
                    });
                    // The scopes come off in the reverse order they went on: out of memory first.
                    let oom_error = pollster::block_on(oom.pop());
                    let refused = oom_error.is_some() | pollster::block_on(validation.pop()).is_some();
                    if let Some(e) = &oom_error {
                        // 18 November 2026: this refusal was silent; the next step (`write_texture` of the same
                        // size) may lose the device, so it is said.
                        note_oom(class, &e.to_string());
                    }
                    if refused {
                        FALLBACK_SCOPE.fetch_add(1, Ordering::Relaxed);
                    }
                    if refused || self.lost.load(Ordering::Relaxed) {
                        return None;
                    }
                    let state = Arc::new(AtomicU8::new(LOANED));
                    self.slots.push(Slot {
                        buf: buf.clone(),
                        class,
                        state: state.clone(),
                        used: Instant::now(),
                    });
                    self.upload_now += class;
                    self.recount();
                    return Some(Staged {
                        state,
                        serial: self.serial,
                        buf,
                    });
                }
            }
            // Buffers are on their way back: let the device answer their maps. Poll, never Wait (see the
            // module's top).
            if Instant::now() >= deadline {
                FALLBACK_DEADLINE.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            let _ = device.poll(wgpu::PollType::Poll);
            if !self.slots.iter().any(|s| s.is(READY) && fits(s)) {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }

    /// Hands a buffer back after the submit that copied from it. It is free again when the device has
    /// finished that copy and mapped it; a failed map (a lost device) retires it.
    pub fn recycle(&mut self, staged: Staged) {
        if staged.serial != self.serial {
            return; // the pool was cleared while this one was out: it is simply dropped
        }
        let state = staged.state.clone();
        state.store(MAPPING, Ordering::Release);
        staged.buf.map_async(wgpu::MapMode::Write, .., move |r| {
            state.store(if r.is_ok() { READY } else { DEAD }, Ordering::Release);
        });
    }

    /// The end of one upload: what it needed is remembered (the budget is so many of the largest).
    pub fn end_upload(&mut self) {
        self.largest_upload = self.largest_upload.max(self.upload_now);
        self.upload_now = 0;
    }

    /// Housekeeping between uploads: a free buffer not used for `unused` goes, and free buffers go, least
    /// recently used first, while the pool is over its budget.
    pub fn age(&mut self, unused: Duration) {
        let before = self.slots.len();
        self.slots.retain(|s| !(s.is(DEAD) || (s.is(READY) && s.used.elapsed() >= unused)));
        if self.slots.len() != before {
            self.recount();
        }
        while self.resident_bytes() > self.budget(0) && self.drop_one_free() {}
    }

    /// Drops every buffer (the app holding memory back, a lost device). Buffers on loan are dropped by
    /// their borrowers.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.serial += 1;
        self.upload_now = 0;
        self.largest_upload = 0;
        self.resident.store(0, Ordering::Relaxed);
    }
}

/// Copies `rows` rows of `row_bytes` tightly packed bytes into a mapped staging range whose row pitch is
/// `pitch`. One copy when the pitch already matches.
pub fn fill_rows(dst: &mut wgpu::BufferViewMut, src: &[u8], row_bytes: usize, rows: usize, pitch: usize) {
    if row_bytes == pitch {
        dst.slice(..row_bytes * rows).copy_from_slice(&src[..row_bytes * rows]);
    } else {
        for r in 0..rows {
            dst.slice(r * pitch..r * pitch + row_bytes)
                .copy_from_slice(&src[r * row_bytes..(r + 1) * row_bytes]);
        }
    }
}

/// The textures an upload only reads from, kept by (format, size, place) and reused. `place` tells apart
/// two textures of one size that one upload needs at once (the Cb and the Cr plane).
///
/// Stage 5: a texture is kept only from the SECOND time its key is asked for (among the last
/// [`SEEN_KEYS`] different keys). A full-size photo's planes come again with every photo of the camera and
/// are kept from the second photo on; a zoom tile's size depends on where the person is looking and
/// rarely comes twice, so its textures are made, used and dropped, as before stage 4. And the cache has a
/// byte size it cannot exceed as well as a count: two uploads' worth of the largest set of source textures
/// one upload has used (a camera's two orientations, or a photo and its preview), never more than the
/// memory share.
pub struct TexCache {
    entries: Vec<Kept>,
    cap: usize,
    memory_cap: u64,
    seen_once: VecDeque<TexKey>,
    resident: Arc<AtomicU64>,
    set_now: u64,
    largest_set: u64,
}

struct Kept {
    key: TexKey,
    tex: wgpu::Texture,
    used: Instant,
}

/// How many different keys the cache remembers having been asked for once.
pub const SEEN_KEYS: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TexKey {
    pub format: wgpu::TextureFormat,
    pub w: u32,
    pub h: u32,
    pub place: u8,
}

impl TexKey {
    pub fn bytes(&self) -> u64 {
        u64::from(self.w) * u64::from(self.h) * u64::from(self.format.block_copy_size(None).unwrap_or(4))
    }
}

impl TexCache {
    /// `cap`: how many textures to keep at most; `memory_cap`: the most bytes, whatever the uploads' size.
    pub fn new(cap: usize, memory_cap: u64) -> TexCache {
        TexCache {
            entries: Vec::new(),
            cap: cap.max(1),
            memory_cap,
            seen_once: VecDeque::new(),
            resident: Arc::new(AtomicU64::new(0)),
            set_now: 0,
            largest_set: 0,
        }
    }

    pub fn resident_counter(&self) -> Arc<AtomicU64> {
        self.resident.clone()
    }

    pub fn resident_bytes(&self) -> u64 {
        self.resident.load(Ordering::Relaxed)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// What the cache may hold: two of the largest set of source textures one upload has used, not more
    /// than the memory share (and never less than the set in hand).
    pub fn budget(&self) -> u64 {
        let one = self.largest_set.max(self.set_now);
        (2 * one).min(self.memory_cap.max(one))
    }

    fn recount(&self) {
        self.resident.store(self.entries.iter().map(|e| e.key.bytes()).sum(), Ordering::Relaxed);
    }

    /// The kept texture for `key`, or a new one (sampled, written by copies). A new one is kept only when
    /// the key was asked for before (see the type's note); the caller cannot tell and need not.
    pub fn get(&mut self, device: &wgpu::Device, key: TexKey, label: &'static str) -> wgpu::Texture {
        self.set_now += key.bytes();
        if let Some(e) = self.entries.iter_mut().find(|e| e.key == key) {
            e.used = Instant::now();
            return e.tex.clone();
        }
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: key.w,
                height: key.h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: key.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        match self.seen_once.iter().position(|k| *k == key) {
            // Asked for before: this size recurs. Keep it, within the count and the bytes.
            Some(at) => {
                self.seen_once.remove(at);
                let oldest = |entries: &[Kept]| entries.iter().enumerate().min_by_key(|(_, e)| e.used).map(|(i, _)| i);
                while self.entries.len() >= self.cap
                    || (!self.entries.is_empty() && self.entries.iter().map(|e| e.key.bytes()).sum::<u64>() + key.bytes() > self.budget())
                {
                    let Some(i) = oldest(&self.entries) else { break };
                    self.entries.swap_remove(i);
                }
                if key.bytes() <= self.budget() {
                    self.entries.push(Kept {
                        key,
                        tex: tex.clone(),
                        used: Instant::now(),
                    });
                }
                self.recount();
            }
            // The first time: a one-off until it comes again.
            None => {
                self.seen_once.push_back(key);
                if self.seen_once.len() > SEEN_KEYS {
                    self.seen_once.pop_front();
                }
            }
        }
        tex
    }

    /// The end of one upload: the set of source textures it used is remembered (the budget is two of the
    /// largest).
    pub fn end_upload(&mut self) {
        self.largest_set = self.largest_set.max(self.set_now);
        self.set_now = 0;
    }

    /// A kept texture not used for `unused` goes.
    pub fn age(&mut self, unused: Duration) {
        let before = self.entries.len();
        self.entries.retain(|e| e.used.elapsed() < unused);
        if self.entries.len() != before {
            self.recount();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.seen_once.clear();
        self.set_now = 0;
        self.largest_set = 0;
        self.resident.store(0, Ordering::Relaxed);
    }
}

/// At most one batch ready for this frame and one prepared ahead. A hidden drawing surface cannot
/// make the uploader allocate another buffer for every remaining tile. This does not cap ordinary
/// photo uploads; it bounds only the Library batches awaiting command recording.
pub const PREPARED_CELL_BATCHES: usize = 2;

/// What one upload thread keeps between uploads: the staging pool and the kept source textures.
pub struct Stager {
    pub pool: StagePool,
    pub sources: TexCache,
    prepared_cells: Arc<AtomicUsize>,
}

/// A tightly packed, already colour/orientation-correct RGBA image for one slot of an array page.
pub struct CellCopy<'a> {
    pub origin: wgpu::Origin3d,
    pub size: [u32; 2],
    pub rgba: &'a [u8],
}
struct CellRegion {
    origin: wgpu::Origin3d,
    size: [u32; 2],
    pitch: u32,
    offset: u64,
}

struct PreparedCellPermit {
    count: Arc<AtomicUsize>,
    held: AtomicBool,
}
impl PreparedCellPermit {
    fn release(&self) {
        if self.held.swap(false, Ordering::AcqRel) {
            self.count.fetch_sub(1, Ordering::AcqRel);
        }
    }
}
impl Drop for PreparedCellPermit {
    fn drop(&mut self) {
        self.release();
    }
}

/// Filled and unmapped on the upload thread. Encoding only records copies, never copies CPU pixels.
/// Keep the destination texture alive even if the view switches tiers while the worker finishes.
pub struct CellBatch {
    staged: Staged,
    texture: wgpu::Texture,
    regions: Vec<CellRegion>,
    prepared: PreparedCellPermit,
}
/// Identity of one retired roll buffer. The staging pool can forget its slot even if the
/// upload door only accepts this notification after other uploads have started.
pub struct RetiredCellBuffer(Arc<AtomicU8>);

impl CellBatch {
    /// This batch was never submitted. Release its buffer, destination and permit immediately.
    pub fn retire(self) -> RetiredCellBuffer {
        self.staged.buf.destroy();
        self.staged.state.store(DEAD, Ordering::Release);
        RetiredCellBuffer(self.staged.state)
    }

    /// Abandon this destination immediately. Its staging buffer returns to the uploader separately.
    pub fn into_staged(self) -> Staged { self.staged }

    /// `current(index)` must check the slot reservation against the live allocator immediately before
    /// encoding. A cancelled/replaced slot is omitted; no stale answer can overwrite a new occupant.
    /// The indices refer to the original CellCopy slice, in its original order.
    pub fn encode(&self, enc: &mut wgpu::CommandEncoder, mut current: impl FnMut(usize) -> bool) {
        for (index, r) in self.regions.iter().enumerate() {
            if !current(index) {
                continue;
            }
            enc.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.staged.buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: r.offset,
                        bytes_per_row: Some(r.pitch),
                        rows_per_image: Some(r.size[1]),
                    },
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: r.origin,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: r.size[0],
                    height: r.size[1],
                    depth_or_array_layers: 1,
                },
            );
        }
        self.prepared.release();
    }
    pub fn len(&self) -> usize {
        self.regions.len()
    }
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }
}

impl Stager {
    /// Pack the batch into ONE pooled staging buffer on the upload thread. A small batch borrows the
    /// pool's minimum class (1 MiB), so even the last cell avoids write_texture on the drawing thread.
    /// None means empty or temporarily unavailable: retain requests and try later, not a per-cell fallback.
    /// At most PREPARED_CELL_BATCHES may await encoding; back-pressure returns None before borrowing.
    /// Split batches before the device's maximum buffer size. Malformed inputs fail before borrowing.
    pub fn prepare_cells(&mut self, device: &wgpu::Device, texture: &wgpu::Texture, cells: &[CellCopy<'_>]) -> anyhow::Result<Option<CellBatch>> {
        use anyhow::ensure;
        ensure!(
            texture.format() == wgpu::TextureFormat::Rgba8Unorm && texture.usage().contains(wgpu::TextureUsages::COPY_DST),
            "roll cells require an RGBA8 copy destination"
        );
        if cells.is_empty() || self.prepared_cells.load(Ordering::Acquire) >= PREPARED_CELL_BATCHES {
            return Ok(None);
        }
        let mut regions = Vec::with_capacity(cells.len());
        let mut bytes = 0u64;
        for c in cells {
            let [w, h] = c.size;
            ensure!(
                w > 0
                    && h > 0
                    && c.origin.x.checked_add(w).is_some_and(|v| v <= texture.width())
                    && c.origin.y.checked_add(h).is_some_and(|v| v <= texture.height())
                    && c.origin.z < texture.depth_or_array_layers(),
                "cell outside page"
            );
            ensure!(c.rgba.len() as u64 == u64::from(w) * u64::from(h) * 4, "cell byte length mismatch");
            let pitch = padded_row(w * 4);
            regions.push(CellRegion {
                origin: c.origin,
                size: c.size,
                pitch,
                offset: bytes,
            });
            bytes = bytes
                .checked_add(u64::from(pitch) * u64::from(h))
                .ok_or_else(|| anyhow::anyhow!("cell batch size overflow"))?;
        }
        ensure!(
            stage_class(bytes) <= device.limits().max_buffer_size,
            "split the cell batch to fit the device buffer limit"
        );
        let Some(staged) = self.pool.acquire(device, bytes.max(STAGE_FLOOR)) else {
            return Ok(None);
        };
        {
            let mut mapped = staged.buf.slice(..bytes).get_mapped_range_mut();
            for (c, r) in cells.iter().zip(&regions) {
                for row in 0..c.size[1] as usize {
                    let at = r.offset as usize + row * r.pitch as usize;
                    let n = c.size[0] as usize * 4;
                    mapped.slice(at..at + n).copy_from_slice(&c.rgba[row * n..(row + 1) * n]);
                }
            }
        }
        staged.buf.unmap();
        self.prepared_cells.fetch_add(1, Ordering::AcqRel);
        Ok(Some(CellBatch {
            staged,
            texture: texture.clone(),
            regions,
            prepared: PreparedCellPermit {
                count: self.prepared_cells.clone(),
                held: AtomicBool::new(true),
            },
        }))
    }

    /// Remove only the retired roll buffer. An intervening acquire may already have removed it.
    pub fn discard_retired(&mut self, retired: RetiredCellBuffer) {
        if let Some(i) = self.pool.slots.iter().position(|s| Arc::ptr_eq(&s.state, &retired.0)) {
            self.pool.slots.swap_remove(i);
            self.pool.recount();
        }
        self.pool.end_upload();
    }

    /// After submitting the encoded copies (or discarding the entire prepared batch), return it on
    /// the upload thread. Re-mapping waits for the last GPU use; it never blocks the drawing thread.
    pub fn done_cells(&mut self, batch: CellBatch) {
        self.done([Some(batch.staged)]);
    }

    /// `shared_memory`: the card takes its memory from the system's (an integrated card). `memory`: the
    /// device's memory in bytes as the app knows it (the card's own, or the shared allowance).
    ///
    /// THE NUMBERS (stage 5; the builder's, with the reasons):
    /// - buffers of one size on their way back before an upload waits, and the pool's budget in uploads'
    ///   worth: three on a card with its own memory (the rig's back-to-back uploads never waited with
    ///   three sets), two on shared memory (the staging is then the same memory the photos need);
    /// - the pool's ceiling: an eighth of the device's memory, a sixteenth on shared memory. On an 8 GB card
    ///   that is 1 GB, which three uploads of a 45 MP RGBA frame (3 x 184 MB) stay under; on a 4 GB shared
    ///   allowance it is 256 MiB (268 MB), one such upload and its neighbours' planes. One upload always fits,
    ///   whatever the ceiling: a pooled buffer dropped right after is no more than `write_texture`'s own.
    /// - the kept source textures: eight at most, two uploads' worth of bytes, under the same ceiling.
    pub fn new(shared_memory: bool, memory: u64, lost: Arc<AtomicBool>) -> Stager {
        let (sets, share) = if shared_memory { (2, 16) } else { (3, 8) };
        let cap = memory / share;
        Stager {
            pool: StagePool::new(sets, cap, lost),
            sources: TexCache::new(8, cap),
            prepared_cells: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Bytes held between uploads (staging buffers and kept source textures).
    pub fn resident_bytes(&self) -> u64 {
        self.pool.resident_bytes() + self.sources.resident_bytes()
    }

    /// Gives everything back (the app holding memory back, a lost device).
    pub fn release(&mut self) {
        self.pool.clear();
        self.sources.clear();
    }

    /// Housekeeping between uploads: what has not been used for [`AGE_OUT`] goes, and the pool comes back
    /// under its budget.
    pub fn age(&mut self) {
        self.pool.age(AGE_OUT);
        self.sources.age(AGE_OUT);
    }

    /// Queues the copy of `rows` rows of `row_bytes` tightly packed bytes of `data` into the whole of `tex`,
    /// on `enc`. Through a pooled buffer when one is to be had (returned: hand it to [`Stager::done`] after
    /// the submit); otherwise through `queue.write_texture`, which the same submit carries (returned `None`).
    pub fn copy_into(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        tex: &wgpu::Texture,
        data: &[u8],
        row_bytes: u32,
        rows: u32,
    ) -> Option<Staged> {
        let pitch = padded_row(row_bytes);
        let need = u64::from(pitch) * u64::from(rows);
        let texel = tex.format().block_copy_size(None).unwrap_or(4);
        let size = wgpu::Extent3d {
            width: row_bytes / texel,
            height: rows,
            depth_or_array_layers: 1,
        };
        let dst = wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        };
        // A payload shorter than its size says takes the old call, which panics on it exactly as
        // `create_texture_with_data` always has (the callers check lengths first; going there before a
        // buffer is borrowed keeps that panic from stranding one).
        let whole = data.len() >= row_bytes as usize * rows as usize;
        match whole.then(|| self.pool.acquire(device, need)).flatten() {
            Some(staged) => {
                {
                    let mut view = staged.buf.slice(..need).get_mapped_range_mut();
                    fill_rows(&mut view, data, row_bytes as usize, rows as usize, pitch as usize);
                }
                staged.buf.unmap();
                enc.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo {
                        buffer: &staged.buf,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(pitch),
                            rows_per_image: Some(rows),
                        },
                    },
                    dst,
                    size,
                );
                Some(staged)
            }
            None => {
                queue.write_texture(
                    dst,
                    &data[..row_bytes as usize * rows as usize],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row_bytes),
                        rows_per_image: Some(rows),
                    },
                    size,
                );
                None
            }
        }
    }

    /// After the submit: the buffers of this upload go back to the pool, and the upload's size is noted.
    pub fn done(&mut self, staged: impl IntoIterator<Item = Option<Staged>>) {
        for s in staged.into_iter().flatten() {
            self.pool.recycle(s);
        }
        self.pool.end_upload();
        self.sources.end_upload();
    }
}
