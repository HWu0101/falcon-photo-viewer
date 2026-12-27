//! Falcon — native (Slint + wgpu) frontend, Phase 2 (PLAN §20.5, §21.3).
//! Builds on Phase 1 (smooth scrub, full-res-on-stop via nvJPEG, pan/zoom) with a
//! reusable design system (the `Theme` global + `GlassPanel`/`IconBtn`/`Chip`/
//! `ToggleRow`/`FilmThumb` components) and the UI replicated from the old React
//! build: custom title bar (Settings `*` + Scrub-speed buttons + centred path +
//! window controls), a Settings popup (dev HUD / nvJPEG / wheel-nav toggles +
//! benchmark), a Scrub-speed popup (5/12/30 presets + custom + benchmark note),
//! an EXIF info panel, and a windowed filmstrip (thumbnail + R+J + frame number,
//! scrolls with the current shot).
//!
//! Scale: the fast-tier decode is now a WINDOWED prefetch pump (a worker pool fed
//! a ±window around the current shot, single-flight + chase-latest) with a
//! distance-LRU fast cache — so folders of thousands of shots stay bounded in
//! memory while scrub stays smooth.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(test)]
#[path = "../../crates/test-support/fixture_paths.rs"]
mod fixture_paths;
// The time limit for the tests that reach the graphics driver (`gpu_upload_tests.rs`), shared with
// the other crates' hardware tests.
#[cfg(test)]
#[path = "../../crates/test-support/hw_child.rs"]
mod hw_child;
// First, so its message macros (`tr_format!`, `tr_plural!`, `tr_noop!`) reach every module below.
#[macro_use]
mod i18n;
mod hal_diag;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use falcon_color::Gamut;
use falcon_decode::{
    browse_frame_or_superseded, try_crop_region_norm, try_crop_region_yuv,
    decode_full_rgb, develop_raw_rgb_full,
    display_rect_to_source, try_downscale_rgb_to_rgba,
    exif_rows, extract_cfa, fast_frame_rgba,
    kind_tag, read_orientation, scan_folder, sidecar_path_for,
    source_dimensions, source_rect_to_display, wb_kelvin, DecodeRoute,
    DecodedPixels, Lane, Shot, SrcKind,
};
use falcon_gpu::GpuDeveloper;
// v0.9.9 (P6): the macOS Image I/O accel decoder — the detail/ROI hardware slot NvJpegDecoder fills on
// Windows. Only compiled on macOS; the Windows chain (below) is byte-for-byte unchanged.
#[cfg(target_os = "macos")]
use falcon_decode::{ImageDecoder, ImageIODecoder};
// v0.9.9 (P6): jpeg_bytes now feeds ONLY the Windows nvJPEG benchmark arm — the macOS bench models
// the accel path with ImageIODecoder::decode_full instead, and v0.9.66 moved the detail tier's last
// direct use behind the ImageDecoder seam — so it is unused (and would warn) on the Mac target.
#[cfg(not(target_os = "macos"))]
use falcon_decode::jpeg_bytes;
use falcon_nvjpeg::{NvJpegDecoder, NvjpegContext};
use i_slint_backend_winit::WinitWindowAccessor;
use slint::wgpu_29::wgpu;
use slint::Model; // row_count()/row_data()/set_row_data() on the copy-priority model (§33)

const SCRUB_DIM_MIN: u32 = 2048; // fast-tier floor
const SCRUB_DIM_MAX: u32 = 2880; // fast-tier cap (bounds upload time + VRAM at 30 fps)
const HOLD_TIMEOUT_MS: u64 = 140; // drop a held dir if no key event within this window
const WHEEL_ACCUM_MAX: i32 = 4; // wheel-scrub: max pending steps a burst can bank (phantom-scroll bound)
const SETTLE_MS: u64 = 150; // quiet period after motion before the full-res decode
const DETAIL_CACHE_MAX: usize = 6; // full-res textures (≈180 MB each): current + ahead + behind
const DETAIL_AHEAD: usize = 3; // full-res frames prefetched in the nav direction (full-res-first)
const DETAIL_BEHIND: usize = 1; // full-res frames prefetched opposite the nav direction
// v0.7.9 (§60 Lever 2): the recent-landing-rate EWMA that velocity-gates the detail NEIGHBOR burst.
// ALPHA weights the newest sample half — (1-α)^3 = 0.125, so the estimate is >87% converged to the
// current rhythm within ~3 landings (and decays back below threshold within ~3 slow landings).
// THRESHOLD 2.0/s = a 500 ms inter-landing gap: a deliberate tap-tap-inspect cadence stays under it,
// a scrub/hold rhythm (mixed_load spike N=10 ≈ 10/s) sits well over → its micro-pauses defer the burst.
const NAV_RATE_ALPHA: f32 = 0.5;
const NAV_RATE_THRESHOLD: f32 = 2.0;
// v0.3.51 zoomed detail-window (PLAN §39.0): while zoomed, the ahead-window widens to what the
// VRAM detail budget actually holds (so zoomed stepping runs on pre-decoded sharp frames),
// capped here to bound reversal waste + queue churn. Unzoomed keeps DETAIL_AHEAD/BEHIND.
const DETAIL_AHEAD_ZOOM_MAX: usize = 16;
// E3 (PLAN §39.1 A2): after this long settled + unzoomed, DEEPEN the full-res cache — widen the
// detail prefetch to the budget's true capacity (like the zoomed window) so the worker banks
// sharp neighbours with the spare idle cycles; a resume finds more shots already sharp. Backs off
// the instant motion resumes (the window narrows, but the deepened frames are KEPT — the cache
// count-cap is capacity-based, not window-based).
const IDLE_DEEPEN_MS: u64 = 700;
const MAX_ZOOM: f32 = 12.0;
// v0.8.126 (judge-first d / audit N25): frames the two compare pin labels pulse their borders for
// on a both-pinned navigation refusal. Deliberately NOT rate-limited the way the sentence is: the
// finding's whole point is that the repeat press — the thing anyone does when a key seems dead —
// produced no feedback whatsoever, so the anchored half answers every press.
const CMP_PIN_PULSE_FRAMES: i32 = 24; // ~0.4 s at 60 Hz
// v0.8.126 (judge-first e / audit N26): frames the "Both halves are pinned" caption lingers for,
// armed on ENTRY into the state and again on every refusal. Bothpin is the drag-to-compare entry's
// permanent default, so mounting the sentence for as long as the state lasts parked instructional
// chrome over the two photographs indefinitely, in the mode built for looking at them.
const CMP_BOTHPIN_HINT_FRAMES: i32 = 360; // ~6 s at 60 Hz
// Prefetch window ≈ 100 (Canon R5 II burst buffer is ~90 R+J frames, so a single
// burst almost never exceeds 100): keep the whole burst hot, weighted ahead since
// scrubbing runs forward. Total window = AHEAD + BEHIND + current ≈ 99.
// Prefetch window — how many frames to keep hot ahead/behind. Scaled UP at startup from the
// VRAM budget (a bigger card prefetches deeper → smoother scrub), clamped to ≥ these minimums.
// v0.8.196: `pub(crate)` because `support::mode_limits` (Efficiency's limits then) clamps the rate-derived
// runway to them — the depth may follow the browse rate, but never past the shipped window.
pub(crate) const PREFETCH_AHEAD: usize = 22; // minimum window in front of current
pub(crate) const PREFETCH_BEHIND: usize = 8; // minimum window behind current
const FAST_CACHE_MAX: usize = 150; // distance-LRU count cap (secondary to the byte budget)
// Filmstrip / Selection-panel thumbnails: small CPU images kept in RAM (NOT the VRAM texture
// budget), so the strip stays populated even when the fast cache is tiny (e.g. an 8 GB card whose
// budget shrank under VRAM pressure). Decoded by a dedicated worker; evicted farthest-from-current.
const THUMB_DIM: u32 = 256; // thumbnail long side (px)
const THUMB_CACHE_MAX: usize = 400; // RAM-cached thumbnails (~70 MB worst case)
// Outstanding thumbnail requests are CAPPED: a long scrub across a big folder used to flood the
// (FIFO) thumb queue with thousands of long-since-scrolled-past cells, so the worker spent minutes
// decoding stale positions while the visible strip stayed on stopgaps (the "filmstrip gets slow"
// report). Bounded, the backlog is ≤ ~1 s of decode; newly-visible cells re-request on the next
// rebuild once a slot frees. 48 comfortably covers the widest visible window (~34 cells at 4K).
const THUMB_PENDING_MAX: usize = 48;
// v0.8.0 frost-feed: the proactive frost-map feeder (folder_grid::step_frost_feed) may enqueue thumb
// requests only while `thumb_pending < FROST_FEED_PENDING_MAX`. RESERVATION 32/48 — the feeder's
// share is 32, leaving 48−32 = 16 slots the visible strip/Selection can always claim (they keep
// filling to THUMB_PENDING_MAX unchanged), so the background frost coverage can never starve the
// visible path (the v0.3.x anti-flood discipline, applied to the feeder). Read in step_frost_feed.
pub(crate) const FROST_FEED_PENDING_MAX: usize = 32;
// v0.8.42 (Selection demand-loading): the Selection panel's visible-tile request site
// (`review_selection::step_selection`) may enqueue thumb requests only while `thumb_pending < SEL_FEED_PENDING_MAX`.
// RESERVATION 40/48 — the panel's share is 40, leaving 48−40 = 8 slots the filmstrip can always
// claim even after a panel-scroll burst (the strip also runs EARLIER in the tick, so it wins the
// same-tick race outright; this bound covers the multi-tick backlog case). "At or slightly below
// strip priority" per the Item-1 design — same anti-starvation discipline as the frost feeder above.
pub(crate) const SEL_FEED_PENDING_MAX: usize = 40;
// v0.8.50 (G1): the folder-grid dock's visible-window request site (folder_grid::step_folder_grid) may
// enqueue thumb requests only while `thumb_pending < GRID_FEED_PENDING_MAX`. RESERVATION 44/48,
// deliberately BETWEEN the Selection share (40) and the strip cap (48): the grid runs LAST of the
// three feeders, so with the Selection panel saturated at 40 the grid still always claims ≥ 4
// slots (no starvation), while the strip — which runs FIRST next tick and fills to the full 48 —
// keeps ≥ 4 slots of guaranteed headroom over both panels combined. Same anti-flood discipline
// as the two shares above; the shared THUMB_PENDING_MAX budget itself is unchanged.
pub(crate) const GRID_FEED_PENDING_MAX: usize = 44;
// Full-res detail frames upload to the GPU in row-band CHUNKS of this many bytes per tick: one
// 8192×5464 frame is ~179 MB, and a single-call upload inside the 16 ms tick measured 60–190 ms
// (worst_tick in falcon.log) — starving the renderer to fps≈0 (the "browsing gets stuck" report).
// write_texture measured ~1 ms/MB here (tickprof), so 16 MB ≈ ~10–16 ms on an upload-turn tick;
// a full frame completes in ~11 bands (~0.4 s, invisible behind the fast proxy already on screen).
// VRAM byte budgets. Caches evict by BYTES (≈ w·h·4 per texture), enforced PER-INSERT so a
// burst can't spike VRAM past the budget before eviction. The budget is sized from the GPU's
// VRAM (queried at startup, or simulated via the dev panel) by `budgets_for_vram`: a fraction
// of physical VRAM, split ~62% fast / ~38% full-res, with the prefetch window scaled to match.
// Bigger cards cache more (smoother); it also SHRINKS at runtime if a guarded upload OOMs.
const VRAM_BUDGET_FRACTION: f64 = 0.35; // share of physical VRAM for textures (rest: desktop + wgpu)
const VRAM_BUDGET_MAX: u64 = 12_000_000_000; // cap (a huge card doesn't need more cached)
const FALLBACK_VRAM: u64 = 3_000_000_000; // assumed VRAM when the GPU can't be queried
const FAST_BUDGET_MIN: u64 = 250_000_000; // floor — don't shrink below (keep scrub usable)
const DETAIL_BUDGET_MIN: u64 = 180_000_000; // floor (~one full-res frame)
// How long the GPU must stay OOM-free before the recovery restores the startup/target tier (#4).
// Long enough that a transient OOM (another app briefly grabbed VRAM) doesn't trigger a tight
// degrade↔restore flap: a restore that immediately re-OOMs just re-degrades + resets this timer,
// so the worst case is one re-probe every COOLDOWN seconds (self-healing), not a busy oscillation.
const VRAM_RECOVERY_COOLDOWN_S: u64 = 60;
const BLUR_DIM: u32 = 160; // frosted-glass proxy long side (64→160: richer frost under panels; the
                           // stage_blur canvas + box-blur radius scaled to match — user call, §35.21)
const ADAPT_STEP: u32 = 64; // adaptive-resolution quantization (the window-derived fast tier)
// Adaptive hi-res (zoomed-region) loading. With it ON (default) the full-res tier is
// capped at FULL_DIM (8192) for the fit view and a screen-sized TILE of the source is
// decoded for the zoomed-in region — so a 60+ MP image never needs a giant texture.
// With it OFF the whole image loads up to RES_LIMIT (manual, default 16384).
const ROI_MAX_DIM: u32 = 6144; // zoomed-region tile cap (one ~screen-sized texture) — weak/mid tier
// VRAM-tiered adaptive hi-res (§27). The detail/base texture decodes the WHOLE image to a
// VRAM-derived cap (`detail_cap`) instead of a hardcoded screen-size: when a card can afford it,
// a normal-resolution source decodes in full so zooming needs NO tiling, and a >display base
// (e.g. 8192 on a 4 K screen) is downsampled-to-fit by the GPU = free super-sampling (SSAA). ROI
// tiling engages only when source > detail_cap. The high tier additionally super-samples the
// zoom tiles (decode ~2× the on-screen viewport, GPU downsamples → anti-aliased 1:1+).
const DETAIL_CAP_FULL: u32 = 8192; // capable-VRAM full-decode cap (Canon R5 II 8K — the safe choice)
const ROI_MAX_SS: u32 = 8192;      // high-VRAM zoom-tile cap (room for the 2× super-sample)
const ROI_SS_FACTOR: f32 = 2.0;    // high-VRAM zoom-tile super-sample multiple (paused only)
const VRAM_USABLE_CAPABLE: u64 = 4_500_000_000; // ≥ this usable VRAM → full-decode tier (≈ 6–8 GB card)
const VRAM_USABLE_HIGH: u64 = 11_000_000_000;   // ≥ this usable VRAM → super-sample tier (≈ 16 GB+ card)
const ROI_MARGIN: f32 = 1.40; // decode a little beyond the viewport so small pans don't re-decode
const ROI_EPS: f32 = 0.004; // Compare tile tolerance and upper bound on single-view crop rounding
const ROI_TILE_BYTES: u64 = 420_000_000; // VRAM borrowed for the neighbour-tile cache
const ROI_SETTLE_MS: u64 = 70; // re-crop this soon after a pan/zoom stops (crops are cheap)
const RES_LIMIT_MIN: u32 = 4096; // manual full-image resolution-limit field bounds (ROI off)
const RES_LIMIT_MAX: u32 = 16384;
const BENCH_MP_MIN: i32 = 2; // §43 benchmark target-MP field bounds (2 MP ≈ 1732 px … 400 MP ≈ 24495 px)
const BENCH_MP_MAX: i32 = 400;

/// v0.9.10 wave 2 — pure scrub-tier derivations from the screen long side, split out so the
/// selection math (which on macOS shifts once the post-show monitor probe lands — see `screen_long`)
/// is unit-tested platform-neutrally. Both are used on every platform (no dead code).
///
/// The adaptive scrub-res CEILING: the screen long side, never below the fast-tier cap, capped at 4 K.
#[expect(clippy::manual_clamp, reason = "min-then-max stays: clamp panics when its bounds cross and treats NaN differently")]
fn adapt_max_for(screen_long_px: u32) -> u32 {
    screen_long_px.min(4096).max(SCRUB_DIM_MAX)
}
/// The boot-seed fast-tier scrub resolution: the screen long side clamped into the fast-tier band.
fn boot_scrub_dim_for(screen_long_px: u32) -> u32 {
    screen_long_px.clamp(SCRUB_DIM_MIN, SCRUB_DIM_MAX)
}
/// Resolve the effective screen long side from the (macOS) probe cache, falling back when unset.
/// Pure, so the cache-vs-fallback precedence is unit-tested on any platform. (Only the macOS
/// `screen_long` arm calls it — dead on other targets, exercised there solely by the tests.)
#[cfg(any(target_os = "macos", test))]
fn resolve_screen_long(mac_cache: Option<(u32, u32)>, fallback: u32) -> u32 {
    mac_cache.map(|(w, h)| w.max(h)).unwrap_or(fallback)
}
/// A monitor probe is accepted only when both axes are sane physical pixels (same spirit as the
/// `screen_logical_size` >100 guard; the upper bound rejects absurd/garbage sizes). Pure → tested.
#[cfg(any(target_os = "macos", test))]
fn probe_is_sane(w: u32, h: u32) -> bool {
    w > 100 && h > 100 && w < 32_768 && h < 32_768
}

/// v0.9.10 wave 2 (macOS screen-size cutover): winit reports NO monitor before `app.run()` (the
/// v0.9.7 (0,0) contract), so `screen_long`/`screen_logical_size` fall back to constants at boot —
/// which mis-tiered `bench_tiers` and pinned the adaptive scrub ceiling to the 2880 fallback on the
/// tester's 3024-px panel. A one-shot post-show probe (the shadow-probe site) reads the window's
/// monitor and populates this cache (physical px + scale); from then on the Mac arms below return the
/// true panel size, and the tick's live `adapt_max_for(screen_long())` lifts the ceiling to native.
/// Set-once (first sane probe wins — see `set_mac_screen`); a None/absurd monitor leaves the fallback.
/// v0.9.59 (S2 ruling 6): now TWO sources feed it, so the cell carries which one wrote it. The
/// PRE-SHOW NSScreen probe seeds it PROVISIONALLY (it names the MAIN screen, which need not be the
/// screen the window opens on); the post-show winit probe reads the WINDOW's own monitor and is
/// AUTHORITATIVE. Set-once semantics survive where they mattered — an authoritative value is never
/// replaced — while the wrong-monitor case can no longer be pinned by the earlier, weaker source.
#[cfg(target_os = "macos")]
static MAC_SCREEN: std::sync::Mutex<Option<(u32, u32, f32, bool)>> = std::sync::Mutex::new(None);

/// The replacement rule above, as a pure decision (`cached` = the cached value's authoritative flag,
/// `None` when the cache is empty). Pure → unit-tested on any platform.
#[cfg(any(target_os = "macos", test))]
fn mac_screen_replaces(cached: Option<bool>, incoming_sane: bool, incoming_authoritative: bool) -> bool {
    if !incoming_sane {
        return false;
    }
    match cached {
        None => true,                                          // empty cache takes anything sane
        Some(cached_auth) => incoming_authoritative && !cached_auth, // only auth-over-provisional
    }
}

/// Populate MAC_SCREEN from a probe. Returns true ONLY when this call actually wrote the cell (which
/// drives the one-shot re-derive log). Panic-free: an insane value, or one that loses the
/// `mac_screen_replaces` decision, returns false and changes nothing.
#[cfg(target_os = "macos")]
fn set_mac_screen(w: u32, h: u32, scale: f32, authoritative: bool) -> bool {
    let mut g = MAC_SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    if mac_screen_replaces(g.map(|(_, _, _, a)| a), probe_is_sane(w, h), authoritative) {
        *g = Some((w, h, scale.max(1.0), authoritative));
        true
    } else {
        false
    }
}

/// The cached screen (physical w, physical h, scale) — the shape every reader wants.
#[cfg(target_os = "macos")]
fn mac_screen_get() -> Option<(u32, u32, f32)> {
    MAC_SCREEN.lock().unwrap_or_else(|e| e.into_inner()).map(|(w, h, s, _)| (w, h, s))
}

/// Primary-monitor long side in physical px — drives the adaptive scrub resolution
/// (fast frames decode to ~fit the screen, since JPEG decode is Huffman-bound and
/// barely costs more at higher output res; the JPG long side is the hard ceiling).
#[cfg(windows)]
fn screen_long() -> u32 {
    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(n: i32) -> i32;
    }
    unsafe { GetSystemMetrics(0).max(GetSystemMetrics(1)).max(0) as u32 }
}
/// macOS: the cached post-show monitor probe (physical long side) once it has landed; the fast-tier
/// floor before then (winit has no monitor pre-`run` — the v0.9.7 (0,0) contract). See MAC_SCREEN.
#[cfg(target_os = "macos")]
fn screen_long() -> u32 {
    resolve_screen_long(mac_screen_get().map(|(w, h, _)| (w, h)), SCRUB_DIM_MIN)
}
#[cfg(not(any(windows, target_os = "macos")))]
fn screen_long() -> u32 {
    SCRUB_DIM_MIN
}

/// Primary-monitor size in LOGICAL px (width, height) = physical px ÷ the system DPI scale. A
/// window size must be set in LOGICAL units (Slint multiplies by the scale to get physical), so to
/// pick a size that fits, we need the LOGICAL desktop: a 4K monitor at 150 % is a 2560×1440 logical
/// desktop, NOT 3840×2160. Returns `(0.0, 0.0)` if unqueryable. A wrong/zero DPI only makes the
/// result smaller (safe — never an oversized window).
#[cfg(windows)]
fn screen_logical_size() -> (f32, f32) {
    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(n: i32) -> i32;
        fn GetDpiForSystem() -> u32;
    }
    unsafe {
        let dpi = GetDpiForSystem();
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        let pw = GetSystemMetrics(0).max(0) as f32; // physical (process is DPI-aware once winit inits)
        let ph = GetSystemMetrics(1).max(0) as f32;
        (pw / scale, ph / scale)
    }
}
/// macOS: logical = physical ÷ scale from the cached probe; (0,0) before it lands, so the boot window
/// sizer keeps its 1280×800 fallback exactly as today (the sizer runs pre-probe — the common Mac path;
/// the cache read exists for correctness if a post-probe consumer is ever added).
/// v0.9.59 (S2 ruling 6) KEEPS that: the pre-show NSScreen seed is deliberately written AFTER the
/// boot sizer block runs, because this round's ruling is that the fresh-install default STAYS
/// 1280×800 (the 88 % rule is owner decision C4). If the seed ever moves earlier, the Mac
/// fresh-install size changes with it — that ordering is load-bearing, not incidental.
#[cfg(target_os = "macos")]
fn screen_logical_size() -> (f32, f32) {
    match mac_screen_get() {
        Some((w, h, scale)) => {
            let s = if scale > 0.0 { scale } else { 1.0 };
            (w as f32 / s, h as f32 / s)
        }
        None => (0.0, 0.0),
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
fn screen_logical_size() -> (f32, f32) {
    (0.0, 0.0)
}

/// v0.9.3 (§66): primary-monitor PHYSICAL size (width, height) via GetSystemMetrics — the boot-time
/// authoritative half of the screen shadow-compare. Used ONLY to log parity against the post-show winit
/// primary size; it exists so a future round can delete the whole GetSystemMetrics seam once the field
/// data proves the winit path matches (PLAN §66 N≥10 criterion). Pre-run winit has no window
/// (`current_monitor()` == None, verified), so GetSystemMetrics stays the real boot source.
#[cfg(windows)]
fn screen_phys_primary() -> (u32, u32) {
    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(n: i32) -> i32;
    }
    unsafe { (GetSystemMetrics(0).max(0) as u32, GetSystemMetrics(1).max(0) as u32) }
}
#[cfg(not(windows))]
fn screen_phys_primary() -> (u32, u32) {
    (0, 0)
}


/// v0.8.65 (C3/H5): monitor rects for the boot geometry-restore clamp, PHYSICAL px. Tries the
/// winit enumeration first — but PRE-SHOW the winit window does not exist yet (with_winit_window
/// runs no closure; field-verified: "0 monitor(s) checked"), so the Windows arm falls back to the
/// VIRTUAL-SCREEN bounding box via GetSystemMetrics (no window needed; the same DPI-aware physical
/// space as `screen_long`). The bounding box is a slightly weaker clamp than per-monitor rects (an
/// L-shaped 3-monitor notch passes it) — accepted: the common monitor-unplug case shrinks the
/// virtual screen and is caught, and a stale rect inside the box is at worst draggable-back.
/// Non-Windows: empty → `saved_rect_usable` conservatively falls back to the default placement
/// (the macOS branch can wire an NSScreen/post-show probe when it takes geometry restore live).
fn restore_clamp_monitors(app: &MainWindow) -> Vec<(i32, i32, u32, u32)> {
    let via_winit: Vec<(i32, i32, u32, u32)> = app
        .window()
        .with_winit_window(|w| {
            w.available_monitors()
                .map(|m| {
                    let p = m.position();
                    let s = m.size();
                    (p.x, p.y, s.width, s.height)
                })
                .collect()
        })
        .unwrap_or_default();
    if !via_winit.is_empty() {
        return via_winit;
    }
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn GetSystemMetrics(n: i32) -> i32;
        }
        // SM_XVIRTUALSCREEN 76 / SM_YVIRTUALSCREEN 77 / SM_CXVIRTUALSCREEN 78 / SM_CYVIRTUALSCREEN 79
        let (x, y, w, h) = unsafe {
            (GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79))
        };
        if w > 0 && h > 0 {
            return vec![(x, y, w as u32, h as u32)];
        }
    }
    Vec::new()
}

/// v0.9.21: the winit content NSView pointer for a live slint window — the ONE raw-window-handle
/// idiom shared by the ColorSync probe/tag + traffic-light arms. `None` pre-show (no winit window)
/// or on a non-AppKit handle; every caller degrades gracefully.
#[cfg(target_os = "macos")]
fn mac_ns_view_of(win: &slint::Window) -> Option<*mut std::ffi::c_void> {
    use i_slint_backend_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    win.with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::AppKit(h) => Some(h.ns_view.as_ptr()),
        _ => None,
    })
    .flatten()
}

/// v0.8.100 (A3 / design-sweep O30): which display "Auto-detect this monitor" must read — resolved
/// from the WINDOW's current monitor, not the OS primary/main display. Windows wants the monitor's
/// desktop origin (it matches a `DISPLAYCONFIG` source mode by position); macOS wants the
/// `CGDirectDisplayID`. Both come off the same winit `current_monitor()` handle, so the two arms
/// agree on which physical panel they mean by construction.
///
/// An unresolvable monitor (pre-show boot: winit has no window yet; a headless/odd backend) yields
/// the ZERO hint, and only then may `detect_monitor_icc` read the primary display — with no window
/// to be "on", the primary IS the right answer, and that reproduces the pre-v0.8.100 behaviour.
/// A hint that IS resolved but cannot be honoured returns `None` instead (v0.8.104 C6/C11, closed
/// for BOTH arms in v0.8.105 / W11): the button reports "couldn't detect" rather than arming another
/// panel's profile.
///
/// v0.8.104 (C6): Windows also carries the GDI DEVICE NAME (`MONITORINFOEXW.szDevice`,
/// `\\.\DISPLAY2`) — the key `CreateDCW` needs to aim the legacy `GetICMProfileW` fallback at the
/// window's own panel instead of at the primary, and the key
/// `DISPLAYCONFIG_SOURCE_DEVICE_NAME.viewGdiDeviceName` matches in the modern arm (v0.8.105 / W11).
///
/// v0.8.105 (W10): it is read via [`monitor_device_name`] rather than winit's `MonitorHandle::name()`,
/// which is `get_monitor_info(..).unwrap()` in winit 0.30.13 and PANICS when `GetMonitorInfoW` fails
/// on a stale `HMONITOR` — a dock undock / cable pull / driver reset at the instant "Auto-detect this
/// monitor" is clicked would have taken the app down on the UI thread. `position()` degrades to
/// (0,0) and everything else here already degrades; this now does too, which is the house contract
/// ("can't verify, don't guess" — see `current_monitor_phys_wh`).
///
/// The macOS arm needs no equivalent key: `CGDisplayCopyColorSpace(native_id)` already asks for
/// THAT display, and it degrades honestly (null colour space / no ICC data → one log line → `None`).
fn window_display_hint(app: &MainWindow) -> support::DisplayHint {
    window_display_facts(app).0
}

/// v0.8.107: the window's monitor as RAW FACTS, in ONE winit visit.
///
/// One visit on purpose: `current_monitor()` is a syscall, and two separate visits could describe
/// two DIFFERENT monitors mid-drag — which would aim a per-display action at a display the hint does
/// not point at. `position()` is the cross-platform half (winit degrades it itself); the device name
/// stays Windows-only and the macOS `CGDirectDisplayID` Mac-only, both honestly absent on failure
/// (W10).
///
/// v0.8.108 (audit A2): the SIZE half stopped being used to mint a weak identity on every resolve —
/// the fabricated "switch" that uninstalled a calibrated profile whenever the enumeration hiccuped.
///
/// v0.8.109 (V3): …and it is returned again, SEPARATELY, because A2's own fix sketch kept the weak
/// key for the one state v0.8.108 also took it away from: a NON-EMPTY enumeration whose rows simply
/// did not match the window's hint. See [`resolve_active_display`] — the empty/degraded case stays a
/// no-op, and only that case. It rides in the same ONE winit visit as the hint (two visits could
/// describe two DIFFERENT monitors mid-drag).
fn window_display_facts(app: &MainWindow) -> (support::DisplayHint, Option<(u32, u32)>) {
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(unused_mut))]
    let mut hint = support::DisplayHint::default();
    let mut size: Option<(u32, u32)> = None;
    app.window().with_winit_window(|w| {
        let Some(m) = w.current_monitor() else { return };
        let s = m.size();
        if s.width > 0 && s.height > 0 {
            size = Some((s.width, s.height));
        }
        #[cfg(windows)]
        {
            use i_slint_backend_winit::winit::platform::windows::MonitorHandleExtWindows;
            let p = m.position();
            hint.origin = Some((p.x, p.y));
            hint.device = monitor_device_name(m.hmonitor());
        }
        #[cfg(target_os = "macos")]
        {
            use i_slint_backend_winit::winit::platform::macos::MonitorHandleExtMacOS;
            hint.native_id = Some(m.native_id());
        }
    });
    (hint, size)
}

/// v0.8.105 (W10): `MONITORINFOEXW.szDevice` for an `HMONITOR`, with an honest `None` on any
/// failure. This is byte-for-byte what winit's `MonitorHandle::name()` returns — the same
/// `GetMonitorInfoW` call on the same handle — minus the `.unwrap()` that makes a monitor
/// disappearing mid-click a process abort.
#[cfg(windows)]
fn monitor_device_name(hmonitor: isize) -> Option<String> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO, MONITORINFOEXW};
    let mut mi: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(
            HMONITOR(hmonitor as *mut std::ffi::c_void),
            &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO,
        )
    }
    .as_bool();
    if !ok {
        log_event("monitor ICC: GetMonitorInfoW failed for the window's monitor — no device name");
        return None;
    }
    let end = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
    let name = String::from_utf16_lossy(&mi.szDevice[..end]);
    (!name.is_empty()).then_some(name)
}

/// Size in PHYSICAL px of the monitor the WINDOW is currently on (#12) — same space as `window().size()`.
/// The re-maximize watchdog compares against THIS monitor (not the primary), so on a second monitor of a
/// different resolution it doesn't wrongly decide the window isn't full-screen and mis-fire. Returns
/// `(0, 0)` (→ the watchdog skips this tick — the "can't verify, don't guess" contract) when winit can't
/// report a current monitor; NEVER a different monitor's size, which would re-introduce the very
/// cross-monitor mismatch this fix exists to prevent (audit: guessing the primary defeats the test).
fn current_monitor_phys_wh(app: &MainWindow) -> (u32, u32) {
    app.window()
        .with_winit_window(|w| w.current_monitor().map(|m| (m.size().width, m.size().height)))
        .flatten()
        .filter(|&(w, h)| w > 0 && h > 0)
        .unwrap_or((0, 0))
}

/// v0.8.151 (YELLOW-9): the backstop between two monitor probes when NOTHING has changed.
///
/// Exactly half of [`CHROME_SETTLE`], and that is the whole safety argument: the chrome-square
/// classifier's own window is one `CHROME_SETTLE` of resize-quiet, so at half that period at least
/// two probes land inside every settle window, whatever else the tick is doing. It is deliberately
/// not "the display machinery's cadence alone" — `display_resolve_due` debounces a window MOVE by
/// `DISPLAY_MOVE_QUIET` (~300 ms), which is longer than a settle, so gating on that alone would let
/// a drag onto a differently-sized monitor settle against a stale screen size.
const MONITOR_PROBE_BACKSTOP: Duration = Duration::from_millis(CHROME_SETTLE.as_millis() as u64 / 2);

/// v0.8.151 (YELLOW-9): is the current-monitor probe due this tick? PURE over its five inputs.
///
/// `current_monitor()` is a syscall — this file says so itself 14.5 k lines up ("two separate visits
/// could describe two DIFFERENT monitors mid-drag"), which is why `window_display_facts` was built
/// to make ONE visit — and until now it ran unconditionally on every tick: 62.5 enumerations per
/// second for a value that changes on a monitor change, a DPI change or a resize. The change-detect
/// happened AFTER the call, so it saved the Slint property writes and none of the syscall.
///
/// The four "ask now" terms are all free to evaluate (Cells and one Slint-side size read); the
/// backstop is what makes the answer honest when they are all false.
///
/// FALSIFIER (L28): drop the `settling` term and a multi-step F11-exit resize can settle against a
/// screen size up to `MONITOR_PROBE_BACKSTOP` old; drop the backstop and a monitor swapped
/// underneath a motionless window is never noticed at all.
fn monitor_probe_due(
    have_answer: bool,
    geometry_moved: bool,
    settling: bool,
    display_resolved: bool,
    since_last: Duration,
) -> bool {
    !have_answer
        || geometry_moved
        || settling
        || display_resolved
        || since_last >= MONITOR_PROBE_BACKSTOP
}

/// v0.8.20 (was the v0.8.10 ROUND backstop): DWM corner rounding is now explicitly DISABLED —
/// the app's winroot 16px arc is the ONLY rounding. The v0.8.10 ROUND preference claimed to be
/// pixel-invisible ("the ~8px system cut lies inside our transparent 16px notch"), but in the
/// field the compositor's corner treatment renders its own edge at the SYSTEM radius — the user
/// sees a second, subtly different rounding outside the app's arc at idle, and a bright sliver
/// arc of it during window-state transitions (the F11→restore flash). DONOTROUND removes the
/// system arc entirely. The desync class ROUND was backstopping is closed app-side by the
/// chrome-square GEOMETRY latch (ui.rs), which as of v0.8.20 covers BOTH the maximize AND the
/// immersive/F11 paths — square chrome cannot coexist with a monitor-filling surface showing
/// rounded corners, by construction. ACCEPTED RESIDUAL: rare compositor-owned transients (MPO
/// plane flips, the min/max animation scaling a stale buffer, driver handover) can once again
/// touch the very corner tips for a frame; the user chose the single-rounding look over that
/// backstop. DWMWA_BORDER_COLOR stays NONE (no system frame line). Best-effort: pre-Win11 /
/// non-DWM errors are ignored.
///
/// v0.8.23 (corner round 3): the preference is now FLIPPABLE. Steady state stays DONOTROUND
/// (the single-rounding look above); during immersive/maximize TRANSITIONS the settle machinery
/// flips it to ROUND so any compositor-owned corner artifact (stale-buffer scaling during the
/// restore ANIMATION — app-side state was provably clean at log level yet the field still
/// showed a small sliver) renders as the subtle 8px system arc instead of a bright notch, then
/// restores DONOTROUND once the window has been resize-quiet for CHROME_SETTLE.
#[cfg(windows)]
fn set_dwm_corner_pref(app: &MainWindow, round: bool) {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_DONOTROUND, DWMWCP_ROUND,
    };
    app.window().with_winit_window(|w| {
        use i_slint_backend_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = w.window_handle() else { return };
        let RawWindowHandle::Win32(wh) = handle.as_raw() else { return };
        let hwnd = windows::Win32::Foundation::HWND(wh.hwnd.get() as *mut core::ffi::c_void);
        unsafe {
            let pref = if round { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const _ as *const core::ffi::c_void,
                std::mem::size_of_val(&pref) as u32,
            );
            let no_border: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &no_border as *const _ as *const core::ffi::c_void,
                std::mem::size_of_val(&no_border) as u32,
            );
        }
    });
}

/// v0.8.23: quiet period with NO resize before the chrome settles — long enough to outlast the
/// OS restore animation (~200ms default) plus stragglers, short enough that the corners
/// returning reads as instant. The dev-box restore stream itself settles within ~35ms.
const CHROME_SETTLE: Duration = Duration::from_millis(250);

/// v0.8.23 chrome-settle state — shared (Rc, UI-thread only) by the immersive/maximize
/// handlers (early mask), the ui.rs edge/release sinks, and the 60Hz tick (the debounce clock).
/// The clock lives in RUST deliberately: the Slint Timer element's restart() silently no-ops on
/// a never-started timer, and the failure direction here must always be "square a little
/// longer", never a rounded frame on a big surface.
struct ChromeSettle {
    active: Cell<bool>,          // a transition/release window is open (the tick is watching)
    pending_release: Cell<bool>, // a sticky-square release waits for resize-stability
    deadline: Cell<Instant>,     // pushed to now+CHROME_SETTLE on every begin and every resize
    last_size: Cell<(u32, u32)>, // physical; any change pushes the deadline
    dwm_round: Cell<bool>,       // current DWM pref (true = the transient ROUND mask is up)
}

/// Open (or refresh) the settle window and raise the transient DWM ROUND mask (M-2). Idempotent
/// per state: the DWM flip + log fire only on the OFF→ON edge; every call pushes the deadline.
fn chrome_transition_begin(app: &MainWindow, cs: &ChromeSettle, dbg: bool, why: &str) {
    cs.active.set(true);
    cs.deadline.set(Instant::now() + CHROME_SETTLE);
    let s = app.window().size();
    cs.last_size.set((s.width, s.height));
    if !cs.dwm_round.replace(true) {
        #[cfg(windows)]
        set_dwm_corner_pref(app, true);
        if dbg {
            log_event(&format!("dbg-dwm ROUND (transition begin: {why})"));
        }
    }
}

/// v0.8.25 style-bit probe: the raw `GWL_STYLE` of our HWND. The round-4 diagnostic — the
/// user's screenshot showed the STANDARD DECORATED FRAME (caption + − □ ×) flashing for a few
/// frames on fullscreen exit; its corner was the "bright corner" that survived rounds 1–3.
/// The 60Hz tick polls this under FALCON_DEBUG_CHROME and logs every CHANGE with decoded
/// WS_CAPTION/WS_THICKFRAME/WS_POPUP/WS_VISIBLE bits, so any transient style restore by the
/// windowing stack is caught in falcon.log. Zero cost unless the env var is set.
#[cfg(windows)]
fn win_style_bits(app: &MainWindow) -> Option<isize> {
    use i_slint_backend_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    app.window()
        .with_winit_window(|w| {
            let handle = w.window_handle().ok()?;
            let RawWindowHandle::Win32(wh) = handle.as_raw() else { return None };
            let hwnd = windows::Win32::Foundation::HWND(wh.hwnd.get() as *mut core::ffi::c_void);
            Some(unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                    hwnd,
                    windows::Win32::UI::WindowsAndMessaging::GWL_STYLE,
                )
            })
        })
        .flatten()
}

/// v0.8.25: immersive = MANUAL borderless coverage (round 4, the root-cause fix). winit's
/// `set_fullscreen(None)` exit on Windows transiently restores a DECORATED window style —
/// WS_CAPTION appears for a few frames and the OS paints the basic non-client frame (user
/// screenshot + the style probe's log both show it). Rounds 1–3 fixed real but DIFFERENT
/// artifact classes (latch timing, screen-filling releases, compositor masking), which is why
/// the sliver only shrank. Manual coverage never calls set_fullscreen, so the style NEVER
/// changes: enter saves outer-pos + inner-size (PHYSICAL px) and sets the CURRENT monitor's
/// exact bounds (an exact-monitor undecorated window gets the OS fullscreen treatment — the
/// taskbar drops behind); exit restores the saved bounds. The `maximized` flag is never
/// round-tripped — a maximized window keeps IsZoomed through both legs (its bounds are moved
/// under it and restored to the captured work-area rect, so drag-restore semantics survive).
/// Multi-monitor: the monitor is resolved at ENTER time from the window's position; the saved
/// exit bounds are absolute virtual-desktop physical coords, valid even if the user unplugged
/// that monitor (Windows relocates off-screen windows itself). All app-side chrome behavior
/// (immersive bool, M6 crossfade, hit gates, sticky-square latch, screen-filling classifier)
/// is untouched — the window still genuinely fills the monitor, so every prior proof holds.
#[derive(Clone, Copy)]
struct ImmersiveSaved {
    pos: (i32, i32),     // outer position, physical px (virtual-desktop coords)
    size: (u32, u32),    // inner size, physical px
    was_maximized: bool, // exit re-asserts the zoom instead of raw bounds (see immersive_exit)
}

/// v0.9.11 (traffic lights): what a macOS immersive enter/exit should do to the OS-fullscreen
/// state, given who owns it — the green-button composition. PURE + cfg-free so the unit table
/// (`immersive_fs_ownership_table`) runs on the Windows dev box.
///
/// `entering` = the transition direction; `os_fullscreen` = `window.fullscreen().is_some()` at
/// toggle time (trustworthy even right after a request — winit reflects the REQUESTED state
/// synchronously, and the transition latch blocks toggles while one is in flight); `owns` =
/// immersive requested the CURRENT fullscreen itself. Returns the OS call to make + the new owns:
///   * enter, not fullscreen     → Request + owns=true  (F from a normal window: we start it)
///   * enter, already fullscreen → None    + owns=false (F inside green-button fullscreen:
///     chrome-only — never re-request, and the later exit must not tear the user's state down)
///   * exit, owns a standing fullscreen → Release + owns=false (tear down what we started)
///   * exit otherwise            → None    + owns=false (not ours → the user's green-button
///     fullscreen stays, chrome returns inside it; or already externally ended → nothing to do)
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[cfg(any(target_os = "macos", test))] // consumed by the Mac immersive arms only
enum FsAction {
    Request, // set_fullscreen(Some(Borderless(None)))
    Release, // set_fullscreen(None)
    None,    // no OS call — a chrome-only transition
}
#[cfg(any(target_os = "macos", test))] // the Mac arms + the unit table use it
fn immersive_fs_transition(entering: bool, os_fullscreen: bool, owns: bool) -> (FsAction, bool) {
    if entering {
        if os_fullscreen { (FsAction::None, false) } else { (FsAction::Request, true) }
    } else if owns && os_fullscreen {
        (FsAction::Release, false)
    } else {
        (FsAction::None, false)
    }
}

/// v0.9.63 (B-R5-2, mac round-5) — WHAT F MEANS, given the window's REAL state. [VD]
///
/// THE REPORT: "pressing f when in full screen (via green light) did not return to normal window."
///
/// THE STATE MODEL THAT PRODUCED IT. macOS Falcon has TWO facts about fullscreen and they are
/// genuinely independent: `immersive` (Falcon's own chrome-hidden mode, a Slint property) and the
/// NSWindow's native-fullscreen state (the green button, ⌃⌘F, a Spaces swipe). `immersive_owns_fs`
/// records whether Falcon requested the standing fullscreen itself. v0.9.10 unified the two — Mac
/// immersive USES native fullscreen, because a titled window cannot overlap the menu bar and the
/// manual cover-monitor move got clamped — and v0.9.11 then composed with the green button through
/// `immersive_fs_transition`: entering immersive INSIDE a fullscreen the user started is
/// chrome-only (never re-request), and the matching exit leaves that fullscreen standing.
///
/// The composition rule is right about ownership and wrong about the KEY. Falcon's F is, everywhere
/// else and on both platforms, the FULLSCREEN TOGGLE — the menu row it shares is literally titled
/// "Enter/Exit Full Screen". Inside a green-button fullscreen the old model gave F a different
/// meaning (hide chrome / show chrome) with nothing on screen to say so: press it and the window
/// stayed fullscreen for ever, which is exactly the report. Two presses returned the chrome and
/// looked like nothing had happened at all.
///
/// THE RULING [VD, owner-vetoable]: **F is the fullscreen toggle, whoever started the fullscreen.**
/// A window that is fullscreen goes back to a normal window; a window that is not goes fullscreen.
/// Ownership still governs the immersive EXIT path (`immersive_fs_transition` is untouched, and the
/// tick's reconciliation still leaves an OS fullscreen we do not own alone) — what changes is that
/// F no longer silently becomes a chrome key.
///
/// THE ALTERNATIVE, recorded because it is defensible: keep the user's fullscreen sacred and make F
/// mean chrome inside it, but SAY so — a toast or a HUD line. Rejected: an invisible mode with an
/// explanation is still an invisible mode, and the one thing a user pressing a fullscreen key wants
/// is the window back.
///
/// PURE + cfg-free so the table runs on the Windows dev box.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[cfg(any(target_os = "macos", test))]
enum FKeyIntent {
    /// A normal window → immersive, which requests native fullscreen (unchanged).
    Enter,
    /// Falcon's own immersive → the normal window (unchanged; releases if it owns the fullscreen).
    Exit,
    /// NOT immersive, but the window IS fullscreen — the green-button / ⌃⌘F / Spaces case. Leave it.
    /// `immersive` is already false, so there is no chrome transition to make: the window simply
    /// comes back out of fullscreen with the chrome it already had.
    LeaveForeign,
}
/// v0.9.69 (OWNER RULING §8b item 2 — THE WELCOME HOLE): IS THERE A PHOTOGRAPH TO IMMERSE IN?
///
/// THE REPORT (tester 7b): "on the welcome screen (no photo), entering fullscreen shows the system
/// strip flash once and then NOTHING — no Falcon bar, no traffic lights at all."
///
/// THE DIAGNOSIS, and it turns on which screen "the welcome screen" IS. Falcon has two photo-less
/// screens and only one of them is `welcome-open`:
///   * the ONBOARDING MODAL, shown once on first launch and then latched shut by the persisted
///     `onboarding_shown` flag — so on a tester's machine, ten rounds in, it is CLOSED; and
///   * the NO-FOLDER EMPTY STATE (`empty-state`), which is what Falcon shows the rest of the time
///     and what the tester was looking at.
///     v0.9.67's welcome arm gated on `welcome_open` alone. On the empty state that arm is skipped, F
///     falls through to the ordinary toggle, and `set_immersive(true)` takes the chrome DOWN over a
///     screen with no photograph on it — which is the tester's "no Falcon bar" exactly. The lights went
///     with the bar (posture `HeldHidden` in the bytes that shipped), which is "no traffic lights at
///     all". Nothing was hiding an always-up bar; the bar was never asked to be up.
///
/// (The §8 read blamed `mac_bar_reveal_ctx`'s `!welcome_open` term for gating the top-edge reveal
/// off. That term is real, and it cannot be the mechanism: with `welcome_open` TRUE the F arm below
/// keeps `immersive` false, the chrome stays up and there is nothing to reveal in the first place.
/// The two halves of that explanation could not both be running. The reveal is retired regardless.)
///
/// THE FIX is the arm's own justification, applied to the state it always described: "there is no
/// photograph to immerse in on the welcome screen, so entering immersive would take the chrome down
/// over the welcome guide and leave a fullscreen window with no bar and no lights — the very trap
/// the rest of this wave exists to close." Every word of that is true of the empty state too. So the
/// predicate is "no photograph on screen", and F there is a plain chrome-up fullscreen: §8b's
/// MAXIMIZE workspace, with Falcon's bar and its lights up exactly as with a photo open.
///
/// macOS-ONLY by its one call site (`#[cfg]`-gated there, like the `modal-open-fs` seam in `.slint`
/// that lets F through at all). On Windows, fullscreen IS immersive — v0.8.25 replaced winit's with
/// manual borderless coverage — so there is no chrome-up fullscreen for this to select.
///
/// ── v0.9.69 TAIL, T1 (BOTH SKEPTICS, INDEPENDENTLY): `!immersive` IS THE THIRD TERM ──────────────
/// `immersive && empty_state` is not a contradiction — it is a REACHABLE, PERSISTENT state, and it
/// is reached by ordinary use: cull or delete the last shot in a folder while immersive, or open an
/// empty folder from Open Recent in the fullscreen menu bar. `apply_scan` sets `empty_state` unconditionally
/// (main.rs, the scan-swap chokepoint) and `reset_transient_ui` never touches `immersive`, so
/// nothing anywhere brings the chrome back up when the stage empties underneath it.
///
/// THE DEFECT that made the third term load-bearing: this arm sits ABOVE the `mac_f_key_intent`
/// dispatch, so on that state it WON over `FKeyIntent::Exit`. It called `set_fullscreen(None)` and
/// never cleared `immersive` — leaving a WINDOWED, chrome-DOWN Falcon over the empty card, with no
/// bar and no lights, until the tick's external-exit reconciliation noticed (one `fs_poll`, plus
/// the transition latch). That is the v0.9.68 trap this whole wave exists to close, re-opened by
/// the fix for its sibling.
///
/// So: a LIVE immersive always reaches the intent dispatch, where `Exit` clears both facts exactly
/// as it did before this arm existed. The arm is for entering a fullscreen from a photo-less
/// screen, and never for leaving one.
///
/// Pure and cfg-free so the table runs on the Windows dev box.
#[cfg(any(target_os = "macos", test))]
fn mac_plain_fullscreen_arm(immersive: bool, welcome_open: bool, empty_state: bool, library_shown: bool) -> bool {
    !immersive && (welcome_open || (empty_state && !library_shown))
}

#[cfg(any(target_os = "macos", test))]
fn mac_f_key_intent(immersive: bool, os_fullscreen: bool) -> FKeyIntent {
    if immersive {
        FKeyIntent::Exit
    } else if os_fullscreen {
        FKeyIntent::LeaveForeign
    } else {
        FKeyIntent::Enter
    }
}

/// ── v0.9.67 (fix tail, R2 + O1 + O2b): THE NATIVE-FULLSCREEN TRANSITION LATCH ────────────────────
///
/// THE LATCH'S PAYLOAD. v0.9.10 stored only the `Instant` a transition was requested at, and the
/// tick recovered the "did it land?" question by comparing the OS state against `app.get_immersive()`
/// — i.e. it inferred the requested OS state from Falcon's chrome flag. That inference held for
/// exactly as long as every arm site set both together, and v0.9.67 opened one that deliberately does
/// not: **F on the welcome screen toggles the OS fullscreen and leaves `immersive` false on purpose**
/// (there is no photograph to immerse in, and the bar must keep its lights). A welcome ENTER
/// therefore armed the latch with `os_fs → true, target → false`, and `os_fs == target` — the only
/// in-band clear — could never fire. Every welcome enter swallowed F for the full 1.5 s and then
/// logged `immersive transition: latch timeout` about a transition that had landed perfectly: a
/// transient reproduction of S1 (the wedged F key) on the arm the same version had just opened, plus
/// a field log that accuses the mechanism which worked.
///
/// So the target is now DATA, carried by the latch and written by whoever arms it: the
/// os_fullscreen value that arm expects the transition to reach. The photo arms' intent is
/// `immersive` and stays so by construction (`immersive_enter` arms only on `FsAction::Request` →
/// `true`; `immersive_exit` only on `FsAction::Release` → `false`), so their behaviour is unchanged
/// to the tick; the welcome arm passes the toggle direction it actually asked for, and the
/// leave-foreign arm passes `false`. Nothing else about the latch changes: same 1.5 s bound, same
/// same-tick double-toggle absorption, same "a second F while armed is ignored".
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy)]
struct ImmTransition {
    /// When the OS transition was requested (the 1.5 s timeout's origin).
    armed: Instant,
    /// The `window.fullscreen().is_some()` value this transition is expected to REACH. Never
    /// re-derived from `immersive` — see the note above for the arm where the two differ.
    target_fs: bool,
}

/// The latch's per-tick verdict. Split out from the tick because the ORDER of the two clears is
/// itself a defect class (O1): v0.9.67 (d) hoisted the timeout above the poll block to un-nest it,
/// which fixed the wedge and introduced a boundary tick where a transition that landed exactly at
/// the deadline was cleared as a TIMEOUT — correct state, false log. The in-band answer is the
/// better one wherever it exists, so it is asked first and the timeout is the fallback.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
#[cfg(any(target_os = "macos", test))]
enum LatchVerdict {
    /// Still in flight (or no reading yet and not yet overdue) — F stays gated.
    Hold,
    /// The OS reached the requested state. Clear, silently: this is the ordinary case.
    ClearLanded,
    /// 1.5 s with no landing. Clear anyway — a transition that never lands must never wedge F —
    /// and LOG it, because now the line means what it says.
    ClearTimeout,
}

/// The 1.5 s safety bound, named so the test pins the number rather than a copy of it.
#[cfg(any(target_os = "macos", test))]
const IMM_LATCH_TIMEOUT_MS: u64 = 1500;

/// `os_fullscreen` is `None` on a tick where the 4 Hz poll was not due or `with_winit_window` gave
/// no answer — the read whose absence the timeout exists to survive, which is why the timeout arm
/// does not consult it. Pure + cfg-free so the table runs on the Windows dev box.
#[cfg(any(target_os = "macos", test))]
fn imm_latch_verdict(elapsed_ms: u64, os_fullscreen: Option<bool>, target_fs: bool) -> LatchVerdict {
    if os_fullscreen == Some(target_fs) {
        LatchVerdict::ClearLanded
    } else if elapsed_ms > IMM_LATCH_TIMEOUT_MS {
        LatchVerdict::ClearTimeout
    } else {
        LatchVerdict::Hold
    }
}

/// v0.9.65 (mac fullscreen chrome): re-derive the macOS window-control posture for `immersive`.
/// The two OTHER call sites (post-show, and the `Resized` hook that every fullscreen transition
/// surfaces through) already hold a live NSView and call `support::apply_mac_window_chrome`
/// directly; this is the immersive-edge wrapper, which has only the `MainWindow` to work from.
/// Every argument comes from the ONE .slint source (`titlebar-h`, `titlebar-leading-inset`) — the
/// cross-crate single-sourcing rule; never hand-mirror those numbers into Rust.
#[cfg(target_os = "macos")]
fn mac_apply_window_chrome(app: &MainWindow, immersive: bool) {
    if !app.get_native_window_controls() {
        return;
    }
    if let Some(view) = mac_ns_view_of(app.window()) {
        // v0.9.69 (OWNER RULING §8b): the `revealed` argument is gone with the reveal it named.
        support::apply_mac_window_chrome(
            view,
            immersive,
            app.get_titlebar_h() as f64,
            app.get_titlebar_leading_inset() as f64,
        );
    }
}

/// Enter immersive: save the restore bounds (first enter only — a re-enter before the exit
/// keeps the ORIGINAL target) and cover the current monitor exactly. No style/fullscreen calls
/// (Windows; the Mac arm composes with native fullscreen via immersive_fs_transition — v0.9.11:
/// it arms the async-transition `latch` itself, and only when an OS transition was requested).
fn immersive_enter(
    app: &MainWindow,
    saved: &Cell<Option<ImmersiveSaved>>,
    #[cfg(target_os = "macos")] owns: &Cell<bool>,
    #[cfg(target_os = "macos")] latch: &Cell<Option<ImmTransition>>,
) {
    // v0.9.65 (mac fullscreen chrome): the ONE edge `Resized` cannot deliver. F pressed INSIDE a
    // green-button fullscreen is chrome-only (immersive_fs_transition returns FsAction::None), so
    // no OS transition happens and no Resized arrives — yet the chrome just went down and the
    // adopted cluster must go down with it. Run the posture here too. Idempotent, and it reads the
    // window's LIVE styleMask, so on the OTHER path (a real fullscreen REQUEST, which is async) the
    // mask has not flipped yet, this pass is a harmless no-op, and the transition's own Resized
    // completes it a moment later.
    #[cfg(target_os = "macos")]
    mac_apply_window_chrome(app, true);
    app.window().with_winit_window(|w| {
        let Some(mon) = w.current_monitor() else {
            log_event("immersive enter: no current monitor — geometry unchanged (chrome still hides)");
            return;
        };
        if saved.get().is_none() {
            let pos = w.outer_position().map(|p| (p.x, p.y)).unwrap_or((0, 0));
            let size = (w.inner_size().width, w.inner_size().height);
            // NB the style log shows the OS clears IsZoomed when the coverage MOVE lands, so
            // the flag must be captured HERE (pre-move) — the exit re-asserts it (Windows arm).
            saved.set(Some(ImmersiveSaved { pos, size, was_maximized: w.is_maximized() }));
        }
        let (mp, ms) = (mon.position(), mon.size());
        // v0.9.10 (Mac fix 1): a normal titled macOS window CANNOT overlap the menu bar, so the manual
        // cover-monitor MOVE the Windows path uses got clamped by the OS — the tester's immersive missed
        // the top strip of screen HEIGHT. Use NATIVE macOS fullscreen (the green-button / Spaces
        // mechanism): it fills the whole display (menu bar + Dock handled by the OS) and restores the
        // pre-fullscreen frame itself on exit, so the exit path skips the manual restore (see
        // immersive_exit). This unifies immersive with the green button ahead of the native-traffic-lights
        // round — one fullscreen mechanism on Mac, no simple-vs-native state matrix; the Spaces animation
        // is the accepted trade (its async nature is handled by the transition latch — armed HERE on an
        // actual request since v0.9.11 — plus the tick reconciliation). `Borderless(None)` = the window's
        // CURRENT monitor. Windows path unchanged.
        #[cfg(target_os = "macos")]
        {
            use i_slint_backend_winit::winit::window::Fullscreen;
            // v0.9.11 (traffic lights): compose with the green button — if the window is ALREADY
            // native-fullscreen (green button / ⌃⌘F), do NOT re-request it: hide chrome only and
            // record that immersive does NOT own the fullscreen (the exit then leaves it standing).
            // The latch is armed ONLY on a real request, so a chrome-only enter can't hold F
            // hostage for the 1.5 s timeout. Decision table = immersive_fs_transition (pure).
            let (action, now_owns) = immersive_fs_transition(true, w.fullscreen().is_some(), owns.get());
            owns.set(now_owns);
            if action == FsAction::Request {
                w.set_fullscreen(Some(Fullscreen::Borderless(None)));
                // v0.9.67 (fix tail, R2): the target is the state we just REQUESTED — fullscreen.
                // Identical to the old `app.get_immersive()` inference on this arm (this branch runs
                // only on an enter, and `immersive` is already true), stated as a fact instead.
                latch.set(Some(ImmTransition { armed: Instant::now(), target_fs: true }));
            }
            log_event(&format!(
                "immersive enter: cover monitor pos={},{} size={}x{} (saved restore {:?}) mode=native-fullscreen owns={}",
                mp.x, mp.y, ms.width, ms.height,
                saved.get().map(|s| (s.pos, s.size)),
                now_owns
            ));
        }
        #[cfg(not(target_os = "macos"))]
        {
            use i_slint_backend_winit::winit::dpi::{PhysicalPosition, PhysicalSize};
            log_event(&format!(
                "immersive enter: cover monitor pos={},{} size={}x{} (saved restore {:?})",
                mp.x, mp.y, ms.width, ms.height,
                saved.get().map(|s| (s.pos, s.size))
            ));
            // On transparent Windows Vulkan, present the same scene on an opaque child.
            // The original HWND keeps its translucent mode for the window's rounded corners.
            #[cfg(windows)]
            i_slint_backend_winit::falcon_fullscreen(app.window(), true, log_event);
            w.set_outer_position(PhysicalPosition::new(mp.x, mp.y));
            let _ = w.request_inner_size(PhysicalSize::new(ms.width, ms.height));
        }
    });
}

/// Exit immersive: restore the saved bounds. A missing save (double-exit / raced Esc+F11)
/// leaves geometry alone — chrome still returns via the immersive bool.
fn immersive_exit(
    app: &MainWindow,
    saved: &Cell<Option<ImmersiveSaved>>,
    #[cfg(target_os = "macos")] owns: &Cell<bool>,
    #[cfg(target_os = "macos")] latch: &Cell<Option<ImmTransition>>,
) {
    // v0.9.65 (mac fullscreen chrome): the exit twin of the enter's call — and deliberately ABOVE
    // the no-saved-bounds early-out, so a double exit still restores the chrome posture. Inside a
    // fullscreen immersive does NOT own (the B-R5-2 case) this is the whole edge: the fullscreen
    // stays, the chrome comes back, and the cluster must be shown in the app's own bar the same
    // frame. Where the fullscreen IS released below, the mask is still set at this instant so the
    // pass shows the cluster, and the release's own Resized then hands it back to AppKit.
    #[cfg(target_os = "macos")]
    mac_apply_window_chrome(app, false);
    // Restore the normal presentation target on every exit, even without saved bounds.
    // The child goes away only after the window presents a restored frame.
    #[cfg(windows)]
    i_slint_backend_winit::falcon_fullscreen(app.window(), false, log_event);
    let Some(s) = saved.take() else {
        log_event("immersive exit: no saved bounds (double exit?) — geometry left as-is");
        return;
    };
    app.window().with_winit_window(|w| {
        // v0.9.10 (Mac fix 1): native macOS fullscreen restores the PRE-fullscreen frame itself, so
        // re-applying the saved geometry here would double-apply / fight the OS restore — the Mac arm only
        // toggles it off. The saved bounds + was_maximized flag are still consumed (logged) so the state
        // machine and the Windows-parity trace hold. The Windows restore path is byte-for-byte unchanged.
        #[cfg(target_os = "macos")]
        {
            // v0.9.11 (traffic lights): release the OS fullscreen ONLY if immersive requested it
            // (owns) and it is still standing. A green-button fullscreen the USER started stays —
            // this exit just restores chrome inside it (a valid state; the tick's reconciliation
            // deliberately leaves OS-fullscreen-while-not-immersive alone). Latch armed only on a
            // real release. Decision table = immersive_fs_transition (pure).
            let owned = owns.get();
            let (action, now_owns) = immersive_fs_transition(false, w.fullscreen().is_some(), owned);
            owns.set(now_owns);
            if action == FsAction::Release {
                w.set_fullscreen(None);
                // v0.9.67 (fix tail, R2): the target is WINDOWED. Identical to the old inference
                // (`set_immersive(false)` runs before every caller reaches here), stated as a fact.
                latch.set(Some(ImmTransition { armed: Instant::now(), target_fs: false }));
            }
            log_event(&format!(
                "immersive exit: restore bounds pos={},{} size={}x{} (was-max {}) mode=native-fullscreen owned={}",
                s.pos.0, s.pos.1, s.size.0, s.size.1, s.was_maximized, owned
            ));
        }
        #[cfg(not(target_os = "macos"))]
        {
            use i_slint_backend_winit::winit::dpi::{PhysicalPosition, PhysicalSize};
            if s.was_maximized {
                // Entered from maximized: re-assert the ZOOM rather than raw bounds — the OS
                // re-derives the correct work-area rect itself (taskbar moves/resizes included),
                // and this also covers OS-maximized windows the want_max watchdog doesn't own.
                // Style-safe: the probe shows set_maximized flips ONLY the WS_MAXIMIZE bit
                // (0x16cf0000 ↔ 0x17cf0000) — caption/thickframe stay put, no frame repaint.
                log_event("immersive exit: re-assert maximized (entered from maximized)");
                w.set_maximized(true);
            } else {
                log_event(&format!(
                    "immersive exit: restore bounds pos={},{} size={}x{}",
                    s.pos.0, s.pos.1, s.size.0, s.size.1
                ));
                w.set_outer_position(PhysicalPosition::new(s.pos.0, s.pos.1));
                let _ = w.request_inner_size(PhysicalSize::new(s.size.0, s.size.1));
            }
        }
    });
}

/// v0.8.21: parse a `FALCON_DEBUG_SIZE` value — `"WxH"` in LOGICAL px (e.g. `"560x400"`,
/// case-insensitive separator, whitespace-tolerant). Strict on nonsense: both dimensions must
/// be finite and within [100, 16384] so a typo can't drive `set_size` somewhere absurd.
fn parse_debug_size(v: &str) -> Option<(f32, f32)> {
    let (w, h) = v.trim().split_once(['x', 'X'])?;
    let (w, h) = (w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?);
    (w.is_finite() && h.is_finite() && (100.0..=16384.0).contains(&w) && (100.0..=16384.0).contains(&h))
        .then_some((w, h))
}

/// Glass trial lane Y: parse a `FALCON_DEBUG_COMPARE` value, the delay in ms after start (a whole number,
/// whitespace-tolerant, at most ten minutes). Anything else leaves the hook inert.
fn parse_debug_compare(v: &str) -> Option<u64> {
    v.trim().parse::<u64>().ok().filter(|ms| *ms <= 600_000)
}

/// Glass trial lane Y: what `FALCON_DEBUG_COMPARE` does when its time comes. A/B Compare with the current
/// photo and the next one, through the title bar's Compare button (`toolbar-action("compare")`, the
/// person's own path: its guards, the bar menus closed, then `toggle-compare`, whose entry takes the
/// current photo as A and the next as B). Already in Compare: nothing (the button would leave it).
fn debug_compare_enter(a: &MainWindow) {
    if a.get_compare() {
        log_event("dbg: FALCON_DEBUG_COMPARE already in A/B Compare; nothing to do");
        return;
    }
    log_event("dbg: FALCON_DEBUG_COMPARE entering A/B Compare with the current photo and the next (the Compare button's path)");
    a.invoke_toolbar_action("compare".into(), 0.0, 0.0);
    // Compare needs two photos and no photo opening; the handlers refuse otherwise, so say what happened.
    log_event(&format!("dbg: FALCON_DEBUG_COMPARE in A/B Compare now: {}", a.get_compare()));
}

/// Glass trial lane H: what `FALCON_DEBUG_SPEED` does when its time comes: the browsing-speed popup opened
/// through the speed button's own callback (`toolbar-action("speed")`: its guards, the bar menus closed,
/// Settings and Review closed). Already open: nothing (the button would close it).
fn debug_speed_open(a: &MainWindow) {
    if a.get_loading_open() {
        log_event("dbg: FALCON_DEBUG_SPEED the speed popup is already open; nothing to do");
        return;
    }
    a.invoke_toolbar_action("speed".into(), 0.0, 0.0);
    log_event(&format!("dbg: FALCON_DEBUG_SPEED the speed popup is open now: {}", a.get_loading_open()));
}

/// Glass trial lane H: parse a `FALCON_DEBUG_JUMPLIST` value, `<ms>` or `<ms>:<entry>`: the delay after start
/// (as `FALCON_DEBUG_COMPARE`) and, optionally, the Review jump list's entry (from 0) whose zoom is held.
/// Whitespace-tolerant; anything else leaves the hook inert.
fn parse_debug_jumplist(v: &str) -> Option<(u64, i32)> {
    match v.split_once(':') {
        None => Some((parse_debug_compare(v)?, -1)),
        Some((ms, entry)) => {
            let entry = entry.trim().parse::<i32>().ok().filter(|e| (0..=999).contains(e))?;
            Some((parse_debug_compare(ms)?, entry))
        }
    }
}

/// Glass trial lane H: what `FALCON_DEBUG_JUMPLIST` does when its time comes: from then on the two jump lists
/// show while their panel is open (Settings' section list, the Review panel's photo list) as if the pointer
/// rested beside the bar, and the Review list holds its zoom on `entry` (-1: no zoom).
/// Glass trial lane H, H5: parse a `FALCON_DEBUG_HOVER_PREVIEW` value, `<ms>:<tile>`: the delay after start (as
/// `FALCON_DEBUG_COMPARE`) and the Review tile's place in the panel (from 0: A then B of each row). Whitespace-
/// tolerant; anything else leaves the hook inert.
fn parse_debug_hover_preview(v: &str) -> Option<(u64, i32)> {
    let (ms, tile) = v.split_once(':')?;
    let tile = tile.trim().parse::<i32>().ok().filter(|t| (0..=9999).contains(t))?;
    Some((parse_debug_compare(ms)?, tile))
}

/// Glass trial lane H, H5: what `FALCON_DEBUG_HOVER_PREVIEW` does when its time comes: from then on the Review
/// tile at `tile` counts as under the pointer, through the tile's own hover path (`SelTile.hot` ->
/// `hover-changed` -> `sel-hover-idx` / `sel-hover-cy` -> the hover preview's step), so the preview shows for it
/// (once its picture is ready) while the Review panel is open with it on screen.
fn debug_hover_preview_hold(a: &MainWindow, tile: i32) {
    a.set_dbg_hover_tile(tile);
    log_event(&format!("dbg: FALCON_DEBUG_HOVER_PREVIEW Review tile {tile} counts as under the pointer from now on"));
}

fn debug_jumplist_hold(a: &MainWindow, entry: i32) {
    a.set_dbg_jump_entry(entry);
    a.set_dbg_jumplist(true);
    log_event(&format!("dbg: FALCON_DEBUG_JUMPLIST the jump lists show from now on (Review entry held: {entry})"));
}

/// Glass trial lane G, G3: parse a `FALCON_DEBUG_INFO_VIEW` value, `<ms>:<view>`: the delay after start in
/// whole ms (as `FALCON_DEBUG_COMPARE`: at most ten minutes) and the opened info panel's view, 1 (Standard)
/// or 2 (Full). Whitespace-tolerant; anything else leaves the hook inert.
fn parse_debug_info_view(v: &str) -> Option<(u64, i32)> {
    let (ms, view) = v.split_once(':')?;
    let view = view.trim().parse::<i32>().ok().filter(|v| (1..=2).contains(v))?;
    Some((parse_debug_compare(ms)?, view))
}

/// Glass trial lane G, G3: what `FALCON_DEBUG_INFO_VIEW` does when its time comes: the info panel opened in
/// `view` the way a person opens it. First the panel, unless it is already open as a panel: the "Info
/// panel" command (`toggle-info-panel`, the context menu's row, which does what the i key does: a hidden
/// panel comes back through `restore-panels`, a minimised one opens, and in the Pills layout the right pill
/// opens the panel, Standard from Simple; nothing in fullscreen). Then, with the panel up, its view as the
/// panel's header buttons set it (the "…" and the arrow do nothing but assign `info-view`). Inside A/B
/// Compare (`FALCON_DEBUG_COMPARE` first) the same steps open it there.
fn debug_info_view_open(a: &MainWindow, view: i32) {
    if !a.get_info_panel_mounted() {
        a.invoke_toggle_info_panel();
    }
    if !a.get_info_panel_mounted() {
        log_event("dbg: FALCON_DEBUG_INFO_VIEW the info panel could not be opened (fullscreen?); nothing more to do");
        return;
    }
    if a.get_info_view() != view {
        a.set_info_view(view);
    }
    log_event(&format!(
        "dbg: FALCON_DEBUG_INFO_VIEW the info panel is open in view {} (A/B Compare {})",
        a.get_info_view(),
        a.get_compare()
    ));
}

/// Physical GPU memory in bytes — the most-capable adapter's dedicated VRAM (the discrete
/// GPU we render on), or, for an integrated GPU, a slice of its shared system memory. Used
/// to size the texture caches: bigger cards cache more (smoother), small ones stay safe.
/// NB: we deliberately use DedicatedVideoMemory, NOT DXGI's `Budget` — the latter over-reports
/// (it includes spillover into system RAM: ~50 GB on a 16 GB card). `None` if unqueryable.
#[cfg(windows)]
fn vram_budget_bytes() -> Option<u64> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut best = 0u64;
        let mut i = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            i += 1;
            let desc: DXGI_ADAPTER_DESC1 = match adapter.GetDesc1() {
                Ok(d) => d,
                Err(_) => continue,
            };
            // skip the software/WARP adapter (its "shared" memory is all of system RAM)
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let dedicated = desc.DedicatedVideoMemory as u64;
            let shared = desc.SharedSystemMemory as u64;
            // discrete: dedicated VRAM; integrated: a quarter of its shared system memory
            best = best.max(dedicated.max(shared / 4));
        }
        (best > 0).then_some(best)
    }
}
// ── v0.9.23 (one-pool round): the macOS escape hatch + the Metal working-set budget ────────────────

/// On Mac, `FALCON_CLASSIC_POOLS=1` selects separate preview and thumbnail pools sized as on
/// Windows, the RAM-based GPU budget and the saved RAM-cache setting. The switch is cached at
/// first use and also disables the elastic pool’s memory-pressure governor.
#[cfg(target_os = "macos")]
pub(crate) fn classic_pools() -> bool {
    static CLASSIC: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CLASSIC.get_or_init(|| std::env::var("FALCON_CLASSIC_POOLS").ok().as_deref() == Some("1"))
}

/// v0.9.23: is the CPU-side RAM L2 cache allowed on this platform? macOS non-classic = NO (unified
/// memory — a CPU byte-cache double-books the same physical pool the Metal working-set budget
/// already governs; owner-approved). The effective `ram_l2` atomic is ANDed with this at its three
/// write sites, so the persisted user setting is never clobbered — classic mode (or Windows) sees
/// the stock behaviour bit-for-bit. Windows/Linux: a `true` constant the optimizer folds away.
const fn photo_ram_allowed(unified_mac: bool, classic: bool) -> bool {
    !unified_mac || classic
}
fn l2_allowed() -> bool {
    #[cfg(target_os = "macos")]
    let classic = classic_pools();
    #[cfg(not(target_os = "macos"))]
    let classic = false;
    photo_ram_allowed(cfg!(target_os = "macos"), classic)
}

/// v0.9.23 (one-pool): the Metal device's OWN memory budget — `recommendedMaxWorkingSetSize`
/// ("An approximation of how much memory, in bytes, this device can use with good performance" —
/// the number Apple tells apps to budget textures against on unified memory). Read at BOOT via
/// `MTLCreateSystemDefaultDevice` + msg_send, then the device ref is RELEASED: the live wgpu
/// device does not exist yet at the budget site (Slint's femtovg-wgpu renderer creates it inside
/// `run()`/first present — the M1 device-loss round established Slint owns it), so wgpu's `as_hal`
/// route is not cleanly reachable here; a second boot-scoped MTLDevice handle to the same GPU is
/// the sanctioned read path. The `MTLCreateSystemDefaultDevice` symbol resolves through
/// Metal.framework, which wgpu's metal backend already links — no new link flag.
/// `None` (headless CI / no Metal device) → the caller falls back to the sysctl-RAM/2 heuristic.
#[cfg(target_os = "macos")]
fn metal_recommended_working_set() -> Option<u64> {
    extern "C" {
        fn MTLCreateSystemDefaultDevice() -> *mut objc2::runtime::AnyObject;
    }
    unsafe {
        let dev = MTLCreateSystemDefaultDevice();
        if dev.is_null() {
            return None;
        }
        // NSUInteger on 64-bit macOS = u64 (aarch64 is the only shipping mac target here).
        let bytes: u64 = objc2::msg_send![&*dev, recommendedMaxWorkingSetSize];
        // MTLCreateSystemDefaultDevice returns a RETAINED device — we own it; release after the read.
        let _: () = objc2::msg_send![&*dev, release];
        (bytes > 0).then_some(bytes)
    }
}

/// v0.9.23: the SOURCE token the mac boot shadow-probe line reports for the VRAM budget —
/// "metal-ws" when `recommendedMaxWorkingSetSize` served, "sysctl-ram/2" on the classic hatch or
/// a failed Metal read. Written once by `vram_budget_bytes` below (which always runs before the
/// probe line), read by the boot log.
#[cfg(target_os = "macos")]
static MAC_VRAM_SRC: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

// macOS: Apple-Silicon uses UNIFIED memory — there is no dedicated VRAM pool and `wgpu::Adapter`
// exposes no byte count (MACOS_PORT §4). v0.9.23 (one-pool round): the budget INPUT is now the
// Metal device's own `recommendedMaxWorkingSetSize` (the number the driver actually schedules
// against) instead of the v0.9.7 sysctl-RAM/2 guess, which DOUBLE-BOOKED unified memory (the
// round-3 tester log: "shadow-probe: vram sysctl-ram/2=12884901888" = 12 GB "VRAM" on a 24 GB
// machine that also budgeted CPU caches from the same pool). budgets_for_vram() then applies its
// reserve + VRAM_BUDGET_FRACTION on top, exactly as before — the split ratios are unchanged.
// Classic hatch → the old heuristic byte-for-byte. Boot-time only; no live budget swap this round.
#[cfg(target_os = "macos")]
fn vram_budget_bytes() -> Option<u64> {
    let ram_half = || falcon_decode::total_ram_bytes().map(|ram| ram / 2);
    if classic_pools() {
        let _ = MAC_VRAM_SRC.set("sysctl-ram/2");
        return ram_half();
    }
    match metal_recommended_working_set() {
        Some(ws) => {
            let _ = MAC_VRAM_SRC.set("metal-ws");
            Some(ws)
        }
        None => {
            // Honest fallback: no Metal device answered (headless CI) — the old heuristic, named.
            let _ = MAC_VRAM_SRC.set("sysctl-ram/2");
            ram_half()
        }
    }
}
#[cfg(all(not(windows), not(target_os = "macos")))]
fn vram_budget_bytes() -> Option<u64> {
    None
}

/// Texture-cache budgets + prefetch window + adaptive-hi-res tier, all derived from a VRAM size
/// (bytes). Used at startup with the queried VRAM, and from the dev panel to simulate a smaller
/// card before real testing (so every tier is reachable on one machine).
#[derive(Clone, Copy)]
struct VramTier {
    usable: u64,      // post-reserve room, including the developer's simulated card
    fast: u64,        // fast (scrub) texture byte budget
    detail: u64,      // full-res (on-stop) texture byte budget
    ahead: usize,     // prefetch window ahead of current
    behind: usize,    // prefetch window behind current
    detail_cap: u32,  // full-res/base decode cap (ROI on): screen-size on weak cards, 8192 when affordable
    roi_max: u32,     // zoom-tile cap (raised on high VRAM to fit the super-sampled 1:1 tile)
    ss: f32,          // zoom-tile super-sample factor (>1 only on high VRAM; ROI is paused-only already)
}
#[expect(clippy::manual_clamp, reason = "min-then-max stays: clamp panics when its bounds cross and treats NaN differently")]
fn budgets_for_vram(vram: u64, roi_base: u32) -> VramTier {
    // Reserve VRAM that ISN'T ours to cache in: the desktop compositor, other apps already on the
    // GPU, and our own non-cache GPU use (swapchain, glyph atlas, blur target, in-flight upload
    // staging). DedicatedVideoMemory reports the card's TOTAL, not what's free, so on a busy 8 GB
    // card the real headroom is far smaller — taking a flat fraction of the total over-commits and
    // OOMs. A quarter (1–2.5 GB) keeps small/busy cards safe while big cards still cache deeply.
    let reserve = (vram / 4).clamp(1_000_000_000, 2_500_000_000);
    let usable = vram.saturating_sub(reserve);
    let total = ((usable as f64 * VRAM_BUDGET_FRACTION) as u64)
        .min(VRAM_BUDGET_MAX)
        .max(FAST_BUDGET_MIN + DETAIL_BUDGET_MIN);
    let fast = ((total as f64 * 0.62) as u64).max(FAST_BUDGET_MIN);
    let detail = ((total as f64 * 0.38) as u64).max(DETAIL_BUDGET_MIN);
    let win = (fast / 22_000_000) as usize; // ≈ one 2880 px fast frame
    let ahead = (win * 3 / 4).clamp(PREFETCH_AHEAD, 200);
    let behind = (win / 4).clamp(PREFETCH_BEHIND, 64);
    // Adaptive-hi-res tier — derived from USABLE VRAM (not the raw total), so it tracks the same
    // headroom the budgets do, and the dev "Simulate VRAM" control drives it too.
    //   weak    (< ~6 GB card): detail_cap = screen base + ROI tiles → today's proven behaviour.
    //   capable (≥ ~6–8 GB)   : detail_cap = 8192 → a normal source decodes in FULL (no tiling) and
    //                           an 8 K base on a 4 K screen is GPU-downsampled to fit = 2× SSAA.
    //   high    (≥ ~16 GB)    : capable + super-sampled zoom tiles (decode ~2× the viewport so the
    //                           GPU downsamples the zoomed-in region too → anti-aliased ultra-sharp 1:1).
    // detail_cap is floored at roi_base (always need at least screen res) — weak cards never regress.
    let detail_cap = if usable >= VRAM_USABLE_CAPABLE { DETAIL_CAP_FULL.max(roi_base) } else { roi_base };
    let (roi_max, ss) = if usable >= VRAM_USABLE_HIGH {
        (ROI_MAX_SS, ROI_SS_FACTOR)
    } else {
        (ROI_MAX_DIM, 1.0)
    };
    VramTier { usable, fast, detail, ahead, behind, detail_cap, roi_max, ss }
}
/// macOS: read a `u32`-typed sysctl by name (e.g. the per-perf-level logical-CPU counts). `None` on
/// any sysctl error — never a panic. Mirrors `falcon_decode::total_ram_bytes`'s `hw.memsize` probe.
#[cfg(target_os = "macos")]
fn sysctl_u32(name: &[u8]) -> Option<u32> {
    let mut val: u32 = 0;
    let mut len: libc::size_t = std::mem::size_of::<u32>();
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr() as *const libc::c_char,
            &mut val as *mut u32 as *mut libc::c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0).then_some(val)
}


/// Rebindable cull-workflow actions: (id, label, default key). Arrows + F-keys are
/// fixed system keys handled in the FocusScope; these printable-key actions are the
/// ones the user can remap in Settings (kept to printable chars so capture / compare
/// / display all stay trivial — a first prototype, polish later).
const ACTIONS: &[(&str, &str, &str)] = &[
    ("rate1", tr_noop!("Rate ★ 1"), "1"),
    ("rate2", tr_noop!("Rate ★ 2"), "2"),
    ("rate3", tr_noop!("Rate ★ 3"), "3"),
    ("rate4", tr_noop!("Rate ★ 4"), "4"),
    ("rate5", tr_noop!("Rate ★ 5"), "5"),
    ("rate0", tr_noop!("Clear rating"), "0"),
    ("flag", tr_noop!("Flag / pick photo"), "p"),
    ("reject", tr_noop!("Reject photo"), "x"),
    ("unflag", tr_noop!("Clear flag + reject"), "u"),
    ("nextunrated", tr_noop!("Jump to next unrated"), "n"),
    ("compare", tr_noop!("Compare A | B"), "c"),
    // v0.8.92 (L25): with the panel ON the key toggles min ⇄ expanded and, by InfoKeyAction's TYPE,
    // can never turn it fully off — that lives ONLY on the Settings "Info panel" seg's Off cell
    // (v0.8.93 ruling 2 replaced the old two-state toggle with the three-cell seg).
    // v0.8.94 (v0.8.93-audit C18) widened the label to name the fully-off reveal as well, and
    // v0.8.96 rewrote its verb ("flash" → "reveal") — landing on "Minimise, expand, reveal \"i\"":
    // one static string trying to cover all three states at once.
    // v0.8.96-audit (owner ruling 2026-07-26): SIMPLE FORM + a state-derived exception. Fully-off is
    // a RARE state the user has to opt into deliberately; the common case is minimised ⇄ expanded,
    // so THIS static label — the one that also names the action in capture-conflict messages
    // (support::action_label) — describes plainly that, and only that. In the rare off state the
    // rendered row instead borrows the ctx-menu's own off-state imperative ("Show info panel") via
    // main_window.slint's `info-bind-label`, live, so the row never describes something the key
    // cannot do from where the user is. The transient-reveal behaviour stays taught by the Settings
    // "Info panel" OFF caption (which this same round makes truer about the fade). The key's own
    // behaviour is unchanged throughout.
    // Still 28 chars, so the CONTROLS row's ~200px label budget beside its 96px keycap is untouched
    // (this list's longest label is at that budget — the label may never grow); the off-state
    // substitute is SHORTER, so it cannot breach it either.
    ("info", tr_noop!("Minimise / expand info panel"), "i"),
    ("selpanel", tr_noop!("Toggle Review panel"), "s"), // v0.8.38 (G6): open/close the Selection panel (top-left exclusivity)
    ("zoom", tr_noop!("Reset zoom"), "z"),
    ("full", tr_noop!("Immersive / fullscreen"), "f"),
    // v0.8.0: manual display rotation. Shift+R arrives as the text "R" and the keymap lookup is
    // case-sensitive, so "r"/"R" bind distinctly without a modifier handler.
    ("rotcw", tr_noop!("Rotate 90° CW"), "r"),
    ("rotccw", tr_noop!("Rotate 90° CCW"), "R"),
];

/// v0.8.65 (C3/H4+M7): the BASIC shortcuts — the fixed system keys that were hardcoded in the
/// FocusScope and undiscoverable. Same (id, label, default-key) shape as ACTIONS; the defaults are
/// TOKENS (the FocusScope's `key-token` canonical names for special keys), so absent-from-settings
/// == today's hardcoded behaviour. Rebindable through the SAME capture machinery, from the Settings
/// "BASIC SHORTCUTS" section while its Edit mode is unlocked. Dispatch stays in the FocusScope —
/// each arm compares against a kb-* property `refresh_basic_keys` keeps live (hot path = one string
/// compare, no Rust round-trip). NOT here by design: Esc (a context CASCADE — innermost-popup close
/// + immersive exit + the capture-cancel key itself, not one rebindable action), the grid ↑/↓ rows
///   (grid-gated compound arms) and mouse Click — all informational rows in the section instead.
const BASIC_ACTIONS: &[(&str, &str, &str)] = &[
    ("prev", tr_noop!("Previous photo"), "Left"),
    ("next", tr_noop!("Next photo"), "Right"),
    ("first", tr_noop!("First photo"), "Home"),
    ("last", tr_noop!("Last photo"), "End"),
    ("cmpswap", tr_noop!("Compare: swap active half"), "Tab"),
    ("cmppin", tr_noop!("Compare: pin active half"), "Space"),
    // R27: the row names the action. Whether it asks first depends on the drive and the photo.
    ("delete", tr_noop!("Delete photo"), "Del"),
];

/// The canonical special-key tokens the FocusScope's `key-token` emits (its Rust twin). A capture
/// accepts these ONLY onto a BASIC action; the CONTROLS section keeps its printable-char contract.
/// "Del" also absorbs Backspace (today's synonym) — a rebound delete moves both.
const BASIC_TOKENS: &[&str] = &["Left", "Right", "Home", "End", "Tab", "Space", "Del"];



// R5-B module split (PLAN §37): main.rs holds the consts + platform helpers +
// `fn main` (worker spawns, callbacks, the tick sequence). The UI block, the
// shared types/persistence, and the tick steps live in sibling modules,
// glob-imported so every existing unqualified name resolves exactly as before.
mod backdrop;
mod glass_blur;
mod glass_backdrop; // 12 November 2026 (branch claude/glass-trial), stage 5a: the glass trial's real backdrop (patched FemtoVG renderer hook)
mod glass_trial;
mod glass_step; // the Glass quality switch (Settings > Display > Look; 6 December 2026) and the step every glass surface draws
mod glass_registry; // the clean-up's step 1.2: one id a glass host, one table of the hosts in paint order (also compiled into platform-tests/stage_look.rs)
#[cfg(test)]
mod glass_registry_tests; // step 1.2: the registry's ids, table, liveness and same-frame rows, and the scene it gives
#[cfg(test)]
mod glass_reports_tests; // step 1.3 job C: the photo-fed engine's reports through the registry, a floating panel's row
#[cfg(test)]
mod library_glass_tests; // LGLASS (25 November 2026): the Library's four surfaces over the roll as glass, the shade below the bar
mod glass_startup; // 12 November 2026 (branch claude/glass-trial): the glass trial — Settings → DEVELOPER switch, GPU glass under the floating panels, its own file and perf log
mod frame_governor; // 18 November 2026: the frame-rate judge — from the new glass's own frames, whether this machine holds a frame rate; it measures and logs only
mod glass_line; // 12 November 2026 (branch claude/glass-trial-ui, brief 6): the fullscreen line's FLIP-EACH ink
#[cfg(test)]
mod float_gap_tests; // B4 (19 November 2026): the corner surfaces as far above the filmstrip's thumbnails as from the side
#[cfg(test)]
mod bars_ground_tests; // B4 (19 November 2026): the bars' soft falloff with no photo under them (the ground, the tone, the row)
#[cfg(test)]
mod version_tests; // 30 November 2026: test builds as pre-releases ("2.0.0-test.22"): the order, the versions-run record, the guide, the Windows number
#[cfg(test)]
mod test_rig; // THE one test rig: the real window under the testing backend, and the pointer, keys and finders
#[cfg(test)]
mod test_source; // reading and slicing Falcon's own source, for the rules files
#[cfg(test)]
mod source_rules_tests; // the rules of the Rust sources that no behaviour test can hold
#[cfg(test)]
mod slint_rules_tests; // the rules of the Slint sources that no behaviour test can hold
#[cfg(test)]
mod interface_kinds_tests; // the interface kinds' register (docs/development/interface-kinds.md) and its check
#[cfg(test)]
mod frame_pacing_tests; // ZOOMFIX (27 November 2026): how the window asks for its frames (the winit backend's throttle)
#[cfg(test)]
mod interaction_yield_tests; // ZOOMFIX part 2 (27 November 2026): speculation steps back while the person drives frames
#[cfg(test)]
mod stage_under_tests; // A3b (15 November 2026): the stage's picture under the bars, the viewing area unchanged
#[cfg(test)]
mod mac_inline_bar_tests; // MACEDGE (7 December 2026): a Mac with its title bar inside the window, against Windows' window
mod soft_edge_wire; // A3c (15 November 2026): the soft edge wired into the window (also compiled into platform-tests/stage_look.rs)
#[cfg(test)]
mod soft_edge_tests; // A3c: the soft edge's layout, tone and wiring rows
#[cfg(test)]
mod even_hosts_tests; // A2c (15 November 2026): the title bar's row and the show handles, even and on whole real pixels
#[cfg(test)]
mod library_titlebar_tests; // 17 November 2026: the title bar's way between the photo view and the Library
#[cfg(test)]
mod folder_icon_tests; // fix21 (30 November 2026): the folder icon and the start screen's button open the Folders panel
#[cfg(test)]
mod handles_tests; // A3d (16 November 2026): the edge handles, the hairline, the scroll sliders, the show handle's edge
#[cfg(test)]
mod badges_tooltips_tests; // A4 (16 November 2026): the small badges on a picture (GL25) and the tooltip in glass (LB8 A)
#[cfg(test)]
mod picks_a7_tests; // A7 (16 November 2026): the owner's picks after the first test build, batch 1
#[cfg(test)]
mod picks_b2_tests; // A7 batch 2 (16 November 2026): the big panels' glass, blocks and controls
#[cfg(test)]
mod picks_a7d_tests; // the owner's findings in the second test build (16 November 2026)
#[cfg(test)]
mod picks_a8_tests; // A8 (16 November 2026): the dialogs' new look (A3, S1)
#[cfg(test)]
mod settings_memory_tests; // the fix round's job 3 (24 November 2026): Settings reopens where it was left, with its folds, while Falcon runs
#[cfg(test)]
mod panels_kept_tests; // the lag round (1 December 2026): the events centre's rows are kept across an arrival and a dismissal; Settings and the info panel measured
#[cfg(test)]
mod ultrafast_ui_tests; // 7 December 2026: the Ultrafast switch on the browse-speed panel and its cell in Settings' Fast View
#[cfg(test)]
mod hovertips_tests; // 13 December 2026: the speed panel's explanations are the hover texts of their controls
mod confirm_dialog; // the clean-up's step 1.5 (a): the confirm dialog's spec, built in Rust from its kind and the window's facts, and its one door
mod dialog_stack; // the clean-up's step 1.4 (e): the window's modal layers in one table, and the facts the window reads from it (also compiled into platform-tests/stage_look.rs)
#[cfg(test)]
mod dialog_stack_tests; // step 1.4 (e): the dialog stack's facts and what Escape and Enter do, against the window
mod gpu_memory; // 2026-10-25 (graphics-memory sharing, round 1): Falcon's own and the whole card's graphics-memory use, measured on Windows
mod menu_probe;
mod float_drag_probe; // 15 November 2026 (drag-smoothness round): FALCON_DEBUG_FLOAT_DRAG, a no-click drag of the floating EXIF panel
#[cfg(test)]
mod drag_gate_tests; // the drag-smoothness round's rig rows: the drag switch, and the gestures that tell the publish gate
mod detail; // v0.8.30 (§64): the detail (full-res) decode-tier subsystem (owns the swap-cleared detail state) — unit-tested
mod camera_view;
mod fast; // v0.8.26 (§64): the fast-decode-tier subsystem (owns the swap-cleared fast state) — unit-tested
mod file_queue; // Delete round, Stage B: deletes, Recovers and Undo moves, in press order, off the interface thread
mod resort; // lag8: a sort pick's new order, worked out from memory off the interface thread
mod let_go; // brief LANDING: what a store lets go of is freed on a thread of its own, not on the interface thread
mod film; // v0.8.32 (§64): the film/thumbnail/frost subsystem (owns the swap-cleared thumbnail + frost state) — unit-tested
mod folder_table; // Per-owner rows, installed with ordinary folders and Library windows by apply_scan.
mod head_service; // 16 November 2026 (the Library, stage 2): each photo's head read on its drive's scheduler, into the mounted Library record's date slot and a side table near the view
mod hwheic; // v0.8.148 (E5): the D3D11VA hardware HEIC lane — boot probe, session pool, per-file router
mod identity; // 15 November 2026 (the Library's foundation): who a photo is and whose review data it belongs to — FolderIx, ShotId, ReviewKey, the landing verdict
mod roll_headings; // the heading over each slice of the Library's roll: its words, and its place on the picture's tiles
mod roll_keys; // the Library's roll: the current photo's outline and its keys (the arrows, Home, End; Enter opens it as a click does)
mod roll_layout; // Library engine only; no window caller
mod roll_bar_hole; // the Library's scroll bar: its hole in the window's resize zone
mod roll_model;
mod roll_volumes;
#[cfg(test)]
mod roll_measure;
mod roll_events; // the opening engine's events, taken every tick: a write held on a list the Library opened is said once
mod roll_open; // the Library's roll: one click on a tile opens that photo in the photo view (the click, the engine's call, the switch at the landing)
mod view_rows; // the rows of the view of one photo (the zoom pair, the info panel, Grid, Filmstrip, Immersive, View EXIF, Compare), said once
mod roll_picture;
mod roll_panel;
mod roll_stand; // the Library's roll: where it stands (the top, or the photo shown) until the person moves it; a drop on the Library
mod counter_order;
mod library_bridge;
mod library_open; // Library photo-opening preparation and session; interface controls are separate. // the Library's roll in the window: its GPU picture and its thumbnails (the worker, the pages, the upload thread's batches)
mod roll_thumbs;
mod shared_thumb;
mod work_room;
mod fixed_thumb_queue;
mod visible_lane; // the plain threads for on-screen thumbnails of finished pictures (why they are not a rayon pool: its header)
mod thumb_budget; // how many pixels the photo view's thumbnail decodes may hold at once
#[cfg(test)]
mod png_pool_tests;
mod hands_clock;
mod thumb_width; // how many of the photo view's ordinary thumbnail workers work at once: the speed setting's width
mod title_row; // the title bar's row of folders (Settings, DEVELOPER, "Title bar": ways A and B)
mod pinned_folders;
mod row_menu; // the folder row's menu's rows, from the folder facts service
mod roll_view; // the Library's roll in the window (PLAN-B3 step 6): the session, the f64 position, the anchor; nothing runs unless `library-mounted`
mod wall_clock;
mod library_record; // 16 November 2026 (the Library, stage 2): the compact record of a folder's photos, 64 bytes a photo, and its exact way back to a Shot for the roll and photo-opening worker
mod late_frames; // the instruments that name what ran in a late picture: step, draw and callback clocks, the counts, the recorder
mod model_rows; // a list written into the window's model by key, without making its kept rows again
mod window_rows; // a window of a long list moved by its ends: a row that stays keeps its element (the front page's cards)
#[cfg(test)]
mod late_frames_tests;
mod l2; // v0.7.7 (§57): the RAM L2 keep-alive cache (stages 1–3) — pure, unit-tested
mod mac_experiment;
#[cfg(any(test, target_os = "macos"))]
mod mac_selection_keys;
#[cfg(target_os = "macos")]
mod mac_assoc; // v0.9.16 (Round B): the LaunchServices default-handler machinery (Settings Mac card + first-launch popup)
#[cfg(target_os = "macos")]
mod mac_titlebar_action;
#[cfg(target_os = "macos")]
mod mac_menu; // v0.9.22: the native NSMenu menu bar (graft onto muda's default bar; queue → tick dispatch)
#[cfg(target_os = "macos")]
mod macos_open; // v0.9.15 (B-spike): the Apple-Events "odoc" (open-documents) delegate arm — Finder "Open With → Falcon"
mod menubar_model; // v0.9.22: the menu-bar MODEL (tree/titles/enablement/fingerprint) — pure, Windows-unit-tested
mod meta; // v0.9.4 (§66/P4a): the per-shot-metadata subsystem (owns the swap-cleared/reseeded metadata) — unit-tested
mod background_memory; // 2026-10-25 (graphics-memory sharing, round 1): release graphics memory while Falcon is in the background — pure, unit-tested
mod oom_watch; // 18 November 2026: what ran out when the driver answers "out of memory" (the app log's lines while Diagnostic logging is on)
mod memory_pressure;
mod prep_priority; // 2026-10-25 (round 3 step a): work done ahead of the user runs below normal Windows priority
mod preview_timing;
#[cfg(test)]
#[path = "../../vendor/femtovg/src/renderer/wgpu/binding_cache.rs"]
mod renderer_binding_cache_tests; // 2026-11-14: the drawing library keeps its GPU binding objects
mod platform; // v0.9.3 (§66): the per-OS user-visible-string + glyph table (PlatformStrings) — the P3 platform seam
mod pool_gov; // v0.9.23 (one-pool): the macOS elastic decode-pool governor — pure decisions + width gate, Windows-unit-tested
mod posture; // v0.9.9 (P6): TEMPORARY dev "posture benchmark" — the battery/posture measurement instrument (pure core; log-only)
mod roi; // v0.8.31 (§64): the ROI/zoom decode-tier subsystem (owns the swap/develop-cleared ROI state) — unit-tested
mod raw_export;
mod read_scheduler; // 16 November 2026 (the Library, stage 2): one scheduler per drive for the Library's reads, four classes, the cloud gate before every head and thumbnail open
mod review_store; // 15 November 2026 (the Library's foundation): the stars and marks as one store with two doors (install, edit by id), and the commands that change them
mod review_session;
mod review_return;
mod library_ratings;
mod library_saving;
mod library_files;
mod library_persistence;
mod library_marks; // stage 5: marking from the Library, one action over many keys, its Undo in the one line of history
mod library_rotations; // stage 5: Apply and Discard rotations over the Library, and the close's Library part
mod xmp_catch_up; // the "Sync ratings to XMP" switch: its one code path, and its catch-up over one folder or several
mod library_export; // Export from the Library: its button, its sheet's facts and switch, its run and its result
mod library_file_ops; // the Library's file actions on screen: Copy picks, Move rejected, Empty, Delete, Undo and Recover
mod library_file_words; // their words over several folders
mod library_notices; // stage 5, part C: what a person sees of the Library's saving (LQ13 B, LQ14 A)
mod support;
mod review_peek;
mod file_icons;
mod file_associations;
mod about;
mod clipboard;
mod photo_menu; // the clean-up's step 1.6 (a): the photo menu's facts, rows and their views, said once
mod filmstrip;
mod folder_grid;
pub mod folder_facts;
pub mod folder_tree;
mod folder_thumbs; // the Folders panel's kept thumbnails
pub mod front_page;
mod front_page_view; // the front page of folder cards on the screen: its feeder, its layout, the cards near the view
mod folders_panel; // the Folders panel on the screen: its feeder, its rows' layout, the rows in view
mod folder_search;
mod folder_opening;
use folder_opening::PickKind;
mod keyboard;
mod comparison;
mod browse_limits;
// SHIM until the combined benchmark and browse rigs use their feature owner.
#[cfg(test)]
pub(crate) use browse_limits::BENCH_SCHEMA_VER;
mod navigation;
mod sort_overview;
mod operation_notices;
mod rotation_controls;
mod delete_recover;
mod photo_marks;
use photo_marks::BulkOp;
#[cfg(test)] // SHIM until the existing keyboard rigs use the feature path.
pub(crate) use keyboard::{basics_snapshot, revert_basics_edit};
mod photo_details;
#[cfg(windows)]
mod dll_search;
#[cfg(windows)]
mod windows_assoc;
#[cfg(windows)]
mod windows_icon_bridge;
mod diagnostic_log;
#[cfg(any(windows, test))]
mod scroll_trace; // Diagnostic-only Windows wheel episodes; fixed memory, no motion changes.
#[cfg(all(test, windows))]
mod scroll_switch_tests;
mod review_selection;
mod one_selection;
mod tile_rows; // the filmstrip's and the grid dock's rows: a window of tiles that moves by its ends, so a tile belongs to its photo
mod review_rows; // the Review panel's rows are a window: the one writer of both producers (also compiled into platform-tests/stage_look_review.rs)
#[cfg(test)]
mod review_rows_tests; // its rows, against both sources; the photo view's measure and contract
#[cfg(test)]
mod review_tile_tests; // the Review panel's tile, wired once: each act in both views
#[cfg(test)]
mod review_panel_tests; // the Review panel with a declared source: one behaviour test set, run for both views
#[cfg(test)]
mod looks_tests; // the owner's picks of 27 November 2026: "(this folder)", the closer folder headings, the jump lists' fade
#[cfg(test)]
mod edges_tests; // the Library's side edges (27 November 2026): the tiles' gap on the left, the scroll bar's 12 px on the right
#[cfg(test)]
mod setfold_tests; // Settings (7 December 2026): the Floating panels card with the corner pills; the fold "Customize new glass UI"
mod window_chrome;
mod display_colour;
mod export_editor;
use display_colour::{custom_icc_boot_apply, install_custom_icc};
// SHIM until the combined display rigs use the Colour owner.
#[cfg(test)]
pub(crate) use display_colour::{
    apply_active_display, custom_icc_failure_state, gamut_pick_clears_hold,
    rebuild_display_sections, reset_display_expansion, sync_active_display_entry,
};
mod window_state;
mod frame_control;
mod first_use; // LAG4 (1 December 2026): what was made at a first use inside a picture is prepared after the first picture
mod settings_quit;
mod window_render;
mod window_glass;
// SHIM until the mixed glass, badge and zoom rigs use the glass owner directly.
#[cfg(test)]
pub(crate) use window_glass::glass_wire_tests;
mod transfers;
use window_state::{Frame, Shared};
mod render_prefetch;
mod cloud_sweep;
mod tick;
mod render_display;
mod render_upload;
mod tile_slide; // Delete round, R41 to R43: the filmstrip's and the grid's movement at a landing
mod blue_edge; // Delete round, R46: the strip's and the grid's lit edge for a photo brought back off them
mod review_pin; // A5 (16 November 2026): the Review panel's pin, and the one answer to "what is next"
#[cfg(test)]
mod review_pin_tests; // A5: its rows
mod photo_flight;
mod photo_open;
mod inspection;
mod zoom_trace;
mod zoom_source;
#[cfg(test)]
mod raw_export_tests;
#[cfg(test)]
mod tile_window_tests; // the filmstrip's and the grid's rows: tiles that belong to photos, motion per picture
mod bar_ease; // the progress bars' motion: one 120 ms ease per change, worked out once per picture
#[cfg(test)]
mod progress_bars_tests; // the reading line's and the export card's bars, picture by picture
#[cfg(test)]
mod whole_pixel_slides_tests; // the Review panel, the toast and the export sheet slide in on whole screen pixels
#[cfg(test)]
mod zoom_navigation_tests;
#[cfg(test)]
mod tipgeom_tests; // v0.8.45 (Fix 2): headless tooltip centre-x geometry rig (testing backend, no GPU/event loop)
// The interface (the `.slint` files in `native/ui/`) is its own crate, compiled once and linked here;
// under this name `use ui::*` and `crate::ui::X` read as they did when it was `src/ui.rs`.
use falcon_ui as ui;
pub(crate) use falcon_decode::ui_thread; // the interface thread's tripwire (`forbid`, `allow`)
mod view; // v0.9.4 (§66/P4a): the view/nav-transient swap-owner bundle (folder-swap reset by construction) — unit-tested
// Re-exported at the crate root so the sibling modules' `use crate::*` see them unqualified.
pub(crate) use detail::DetailTier;
pub(crate) use fast::FastTier;
pub(crate) use film::Film;
pub(crate) use roi::RoiZoom;
pub(crate) use l2::{dim_satisfies, l2_budget_bytes, L2Entry, L2Store, PressureAction};
pub(crate) use identity::AtPlace; // the interface thread's by-place reads of a per-photo map that workers share

pub(crate) use operation_notices::{rebuild_notif_model, say_edit_result, show_ask_toast, show_transient_toast};
use support::*;
use tick::*;
use ui::*;


/// v0.8.120 (design-sweep Y67): WHY a display profile could not be installed. The two causes need
/// two different sentences, because they send the photographer to two different places: one is
/// about the FILE (a NAS that went to sleep, a permissions change, a path that no longer exists),
/// the other about its CONTENT (a LUT/cLUT or CMYK profile that is not a display profile at all).
/// Falcon used to answer both with "That profile isn't a supported display profile (needs a
/// matrix/TRC ICC)" — a confident, specific, WRONG diagnosis on the read-failure path that sends
/// him to re-calibrate or hunt for a different profile type instead of re-checking the drive (H9).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IccFailure {
    /// The bytes never arrived: missing/locked/unreadable file, or past the 64 MB sanity cap.
    Unreadable,
    /// The bytes arrived and are not a matrix/TRC DISPLAY profile.
    NotMatrixTrc,
}

impl IccFailure {
    /// The user-facing sentence. ONE source for the toast, the events row and (since v0.8.120/O39)
    /// the welcome card's in-panel status line.
    pub(crate) fn message(self) -> &'static str {
        match self {
            IccFailure::Unreadable => {
                i18n::tr("Couldn't read that file — is the drive connected?")
            }
            IccFailure::NotMatrixTrc => {
                i18n::tr("That profile isn't a supported display profile (needs a matrix/TRC ICC)")
            }
        }
    }
}





// SHIM until the export behaviour rigs use the editor path.
#[cfg(test)]
pub(crate) use export_editor::{
    WmLogoDrop, WmLogoSource, apply_wm_recipe, wm_logo_fail_log,
    wm_logo_fail_name, wm_recipe_from_app,
};

/// v0.8.186 (U1): hand out the next act stamp. Pre-increment, so the first act of a session is `1`
/// and `0` is free to mean "never stamped". Called from exactly the ten sites that arm something
/// reversible — the seven `push_undo*` calls, the two `DeleteRecord` arms and the move fold — and
/// from `library_marks::record`, the Library's marking actions (stage 5), which take their stamps
/// off this same counter so Ctrl+Z orders them in the same line; from nowhere else, which is the
/// census `support::Act`'s note refers to. UI thread only (the
/// records it stamps are `Rc`/`RefCell`), so a plain `Cell` is the whole mechanism.
fn next_act_seq(c: &Cell<u64>) -> u64 {
    let n = c.get().wrapping_add(1);
    c.set(n);
    n
}

/// Escape's rungs 3 and 4 (the cascade's head; the ladder is written out in `on_escape_pressed`): closes the popups
/// and the panels opened from the title bar (`support::any_popup_open`'s nine); when none was open, a pending question is a silent No. Returns whether the press was spent, so the caller's
/// last rung (clearing a selection) runs only on a press that had nothing else to do. Shared by the photo view's
/// Escape and the Library's (`roll_view::choice::escape`): one ladder, two surfaces.
pub(crate) fn escape_popups_then_ask(a: &MainWindow) -> bool {
    // v0.8.129 (W1-5, spec R-D): the SEVEN popup flags, read ON ENTRY. The clear arm at
    // the bottom may only fire when Esc had NO popup work to do — and `modal-open` is
    // not that predicate: it misses ctx-open, sel-ctx-open, sort-open and notif-open, every
    // one of which this very block closes.
    // v0.8.132 (J16 (e)): the chain is `support::any_popup_open` now — seven named
    // arguments with a table row apiece, so an eighth popup that forgets to join it is a
    // failing test instead of a selection destroyed by an Esc aimed at a menu.
    // v0.8.192: path-ctx-open was the sixth argument until the path menu retired.
    let popups_were_open = support::any_popup_open(
        a.get_settings_open(),
        a.get_loading_open(),
        a.get_ctx_open(),
        a.get_sel_ctx_open(),
        a.get_sort_open(),
        a.get_row_menu_open(),
        a.get_row_list_open(),
        a.get_notif_open(),
        a.get_folders_panel_open(),
    );
    a.set_settings_open(false);
    a.set_loading_open(false);
    a.set_ctx_open(false);
    a.set_sel_ctx_open(false); // v0.8.34 (C2): Esc closes the Selection-tile menu too
    a.set_sort_open(false); // v0.8.49: Esc closes the position-chip sort menu too
    a.set_row_menu_open(false); // the title bar's folder row: its menu and the list behind its "…"
    a.set_row_list_open(false);
    a.set_notif_open(false); // v0.8.44 (G7): Esc closes the Events panel too — it was the one panel missing from the cascade
    a.set_folders_panel_open(false); // stage 6: and the Folders panel, as the other panels opened from the title bar
    // v0.8.131 (F-P5 rule 4): …then a PENDING ASK. Esc is a clean No — the L18 verb
    // every dismissal of a staged surface shares — and it consumes the Esc, so the
    // arm below cannot destroy the selection the question was about in the same press.
    //
    // It lives HERE, in Rust, and never in the Slint key ladder: the toast is the
    // bottom-most overlay of every surface it can coexist with, so a ladder arm would
    // have eaten the rebind-cancel and the immersive-exit Escs above it. It sits above
    // the clear arm and below the popup cascade for the same reason — a visible popup
    // is what Esc is FOR, and the question can wait one more press.
    if !popups_were_open && a.get_toast_bulk_ask() {
        let _ = support::clear_bulk_ask(a); // Esc is a silent No (item 30, §1.C)
        a.invoke_dismiss_toast(); // the × path verbatim: one verb, one semantic
        return true;
    }
    popups_were_open
}

/// ── v0.8.155 (D1b, OWNER RULING 1): SAY WHICH PHOTOGRAPH THE ACTION LANDED ON. ─────────────────
///
/// The frozen-menu case: a context menu captures `ctx-idx` when it opens, the current shot then
/// moves on (a wheel notch used to do it through the very popup that is open — D1a closes that
/// door, but a keyboard step, a filmstrip click or an arriving rescan can all still do it), and the
/// menu's star row / flag / reject / rotate then commit to a photograph that is NOT the one on
/// screen. Those five writers are the app's only SILENT ones: they change no visible pixel when the
/// target is off-screen, because every surface that would show the change is showing a different
/// shot. This is the notifier they all route through — one function, so a sixth targeted action
/// cannot ship with its own wording or with none.
///
/// NOT routed here, with reasons, because "every action" needed enumerating rather than assuming:
/// delete already names the file in its confirm dialog (`delete_popup_body`); copy already names it
/// in `copy_result_text`; reveal opens Explorer ON the file; send-to-A/B MOVES THE VIEW to the
/// target, so the screen is the feedback. Adding a toast to any of those would be a
/// second voice saying what the surface already says.
///
/// Silent when the index is stale (a swap between the menu opening and the click) — the callers
/// already refuse such an edit, and a toast naming nothing is worse than none.
///
/// v0.8.160 (B2/U9) — AND SILENT FOR A DIRECT TILE EDIT, WHICH THE RULING NEVER COVERED. The hook
/// landed on four SHARED callbacks that the grid thumbs' and Review tiles' own flag/reject buttons
/// and star rows also call. Those surfaces are ON SCREEN and their badges update the same tick, so
/// the sentence is redundant — and destructive: `show_transient_toast` clears `toast_restore` and
/// the bulk ask, so a badge click on a non-current tile silently killed a live [Restore] / [Yes]
/// offer. The callbacks carry a `from_menu` bool now (every Slint call site names it, so the
/// compiler is the enforcement), and only a MENU-initiated single-target edit speaks.
/// The "bulk rows" the finding also named were never here: `bulk_apply` raises its own counted
/// sentence and has never called this.
fn note_offscreen_edit(
    a: &MainWindow,
    counts_unread: &Cell<bool>,
    toast_left: &Cell<i32>,
    shots: &Mutex<identity::LiveList>,
    idx: usize,
    // Language packs (round 2): the whole sentence for the named photo (`support::edit_on_subject`
    // and its rating twin), so no verb is ever glued to a name here.
    say: impl Fn(&str) -> String,
) {
    let name = shots
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(idx)
        .map(|s| s.seq_stem())
        .unwrap_or_default();
    if name.is_empty() {
        return;
    }
    // The em-dash form every other one-line status in the app uses ("Folder changed — nothing
    // marked"): what happened, then to what. `seq_stem` is the same name the thumbnail badge and
    // the delete confirm show, so the sentence points at something the photographer can find.
    show_transient_toast(a, counts_unread, toast_left, &say(&name), 5_000);
}

fn set_gamut_labels(app: &MainWindow) {
    // v0.8.119 (design-sweep Y66/Y77): the gamut chip labels come from falcon_color's own
    // Gamut::label, so Settings, the welcome card and the info panel's conversion chip render
    // ONE spelling per option (Settings alone had "Rec.2020"). Indexed by the persisted gamut
    // index — the same mapping Gamut::from_i32 defines, so the array cannot skew.
    app.set_gamut_labels(slint::ModelRc::new(slint::VecModel::from(
        (0..=6).map(|i| slint::SharedString::from(Gamut::from_i32(i).label())).collect::<Vec<_>>(),
    )));
}

/// v0.8.121 (Round-B fix F13 = audit Y5/Y9, L22/L27): the welcome card's third status line is
/// written ONLY while the welcome panel is actually on screen.
///
/// `gamut-detect-note` renders in exactly one place — the welcome's colour card — but every writer
/// is reachable from SETTINGS too (Load profile…, Auto-detect, the per-display rows). A failure
/// raised with the welcome shut therefore sat in the property until the panel's own CLOSE edge
/// cleared it, so "Show welcome" two clicks later opened onto a red warning about an attempt made
/// in a different panel. Its own comment claimed "a stale note can never greet the next open"; this
/// makes that true at the write edge instead of relying on a clear edge that never ran. The close
/// edge stays as the belt.
fn set_welcome_note(a: &MainWindow, msg: &str) {
    if a.get_welcome_open() {
        a.set_gamut_detect_note(msg.into());
    }
}

/// Toast shown when a chosen/auto-detected profile can't be used as an output gamut.
fn push_profile_error(a: &MainWindow, notif: &Rc<RefCell<Vec<NotifEntry>>>, why: IccFailure) {
    // v0.8.120 (design-sweep Y67): the sentence now names the actual failure (see IccFailure).
    // v0.8.120 (design-sweep O39): …and it also lands IN THE WELCOME PANEL. The welcome's colour
    // card owns the app's one accented "(recommended)" first-run action, its scrim sits ABOVE the
    // toast layer, and the panel has no click-away — so on this path the toast was a 33%-visible
    // smudge behind a modal. `gamut-detect-note` is the card's third status line; it is cleared on
    // every success and on the panel's own close edge.
    let msg = why.message();
    set_welcome_note(a, msg); // v0.8.121 (F13): in-panel only while the panel is open
    notif.borrow_mut().push(NotifEntry::warn(msg, Instant::now()));
}


// ───────────────── per-display colour management: the runtime (v0.8.107) ─────────────────

/// The persisted per-display map, as the running process holds it.
type DisplayColorMap = BTreeMap<String, support::DisplayColor>;

/// How long the active display must stay put after the last `WindowEvent::Moved` before the
/// re-resolve fires. A drag across a monitor edge emits dozens of Moved events and each resolve can
/// end in a full developed-cache drop, so the work is debounced to the settle.
const DISPLAY_MOVE_QUIET: Duration = Duration::from_millis(300);

/// Boot arm: how many ticks to keep RETRYING the first active-display resolve before parking.
/// winit enumerates ZERO monitors before the window is shown (so this cannot happen in the
/// settings-apply block at all), and the first ticks can still land before the window is realized —
/// a single attempt would silently leave the whole session unidentified. An unbounded retry would
/// run `QueryDisplayConfig` at 60 Hz forever on a host that can never answer, so it is bounded.
const DISPLAY_BOOT_TRIES: u32 = 60; // ~1 s at the 16 ms tick

/// v0.8.107 (Windows topology listener): the `SetWindowSubclass` id. Any constant works; this one
/// is recognisable in a debugger.
#[cfg(windows)]
const TOPOLOGY_SUBCLASS_ID: usize = 0xFA1C_0107;









/// v0.8.109 (V2): ONE completed adoption, carried out of [`adopt_reconnected_displays`] so the toast
/// can be raised after the install verdict rather than before the install.
struct Adopted {
    key: String,
    name: String,
    /// The chip the ADOPTED ENTRY names — what a non-active display "is set to". For the active
    /// display the caller re-reads the live label instead, because that is what was installed.
    chip: String,
}

/// v0.8.109 (V2): raise ONE honest toast per adoption, now that the install verdict is known.
///
///   * the ADOPTED display is the ACTIVE one and its profile installed → "…applied to <name>";
///   * the ADOPTED display is the ACTIVE one and the install FAILED → nothing here. The failure arm
///     has already pushed its own, louder warning, and two toasts about one event — the second
///     contradicting the first — is precisely what the sibling switch toast has guarded against
///     since v0.8.107;
///   * the ADOPTED display is NOT the active one → nothing was installed and the sentence must not
///     claim otherwise: "<name> is set to <chip>".
///
/// v0.8.110: …and when the adoption COINCIDED WITH A MOVE, the D4 switch toast has already named
/// that display and the setting now applied. Two sentences about one event is the exact defect V2
/// closed from the other side; `switch_toasted` closes the remaining door.
fn toast_adoptions(
    app: &MainWindow,
    done: &[Adopted],
    active: &RefCell<Option<support::DisplayIdent>>,
    notif: &Rc<RefCell<Vec<NotifEntry>>>,
    // Did `apply_active_display` just raise the D4 switch toast? It always describes the ACTIVE
    // display, so it can only ever collide with the active arm below.
    switch_toasted: bool,
) {
    let active_key = active.borrow().as_ref().map(|d| d.key.clone());
    for a in done {
        let is_active = active_key.as_deref() == Some(a.key.as_str());
        let text = if is_active {
            if app.get_custom_icc_failed() || switch_toasted {
                continue;
            }
            let chip = support::gamut_chip_label(
                app.get_output_gamut(),
                &app.get_custom_gamut_label(),
            );
            support::display_adopt_toast(&a.name, &chip)
        } else {
            support::display_adopt_set_toast(&a.name, &a.chip)
        };
        notif
            .borrow_mut()
            .push(NotifEntry::info(text, Instant::now()).with_open_settings());
    }
}


/// Settings → Developer → Widen controls to fit text: on, the label cut-offs Rust owns are skipped
/// (`support::auto_detect_label`, `support::custom_gamut_label_is_long`).
fn fit_text(app: &MainWindow) -> bool {
    app.global::<Theme>().get_fit_text()
}



/// The Windows main-window subclass receives monitor changes (`WM_DISPLAYCHANGE`) and volume
/// arrival/removal broadcasts (`WM_DEVICECHANGE`), which winit does not surface.
///
/// The proc records flags and hands the message straight on. Re-resolving
/// the active display from inside a WndProc would re-enter the UI (an ICC parse → the gamut
/// chokepoint → a full developed-cache drop + re-render) while Windows is mid-topology-change, on a
/// stack that also owns the message pump. The tick reads the flag and does the work on the UI
/// thread, where every other resolve already happens.
#[cfg(windows)]
unsafe extern "system" fn topology_subclass_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows::Win32::Foundation::LRESULT {
    const WM_DISPLAYCHANGE: u32 = 0x007E;
    const WM_DEVICECHANGE: u32 = 0x0219;
    const WM_NCDESTROY: u32 = 0x0082;
    if msg == WM_DISPLAYCHANGE {
        support::mark_display_topology_dirty();
    }
    if msg == WM_DEVICECHANGE {
        // WPARAM selects the broadcast, and LPARAM holds its header for arrival and removal.
        unsafe { roll_volumes::note_device_change(wparam.0, lparam.0) };
    }
    // v0.8.108 (audit): UNINSTALL the subclass with the window. `SetWindowSubclass` leaves a
    // reference to this process's code on the HWND's subclass chain; the documented place to take it
    // back off is WM_NCDESTROY, on the window's own thread, before the default proc runs. Leaving it
    // installed is benign today only because the HWND dies with the process — which is a property of
    // the current shutdown, not of the listener.
    if msg == WM_NCDESTROY {
        unsafe {
            let _ = windows::Win32::UI::Shell::RemoveWindowSubclass(
                hwnd,
                Some(topology_subclass_proc),
                TOPOLOGY_SUBCLASS_ID,
            );
        }
    }
    unsafe { windows::Win32::UI::Shell::DefSubclassProc(hwnd, msg, wparam, lparam) }
}




/// v0.8.48: route the UI CHROME through the SAME sRGB→output-gamut transform as the photos. Every
/// Theme `<color>` token is authored in sRGB (the ui.rs initial values ARE the design); this
/// re-derives each one via [`falcon_color::transform_rgb8`] for the ACTIVE output gamut and writes it
/// back, so the chrome lives in the photos' colour space. On an sRGB output the transform is IDENTITY
/// — the tokens then equal the design values byte-exactly (rig-asserted). On the owner's Dell profile
/// it reproduces his v0.8.46 hand-sampled dims byte-exactly from the reverted design values
/// (falcon-color Dell integration test). The alpha byte of every token rides through UNTOUCHED.
///
/// The four pre-flattened opaque composites (hover-flat, hover-flat-block, accent-/danger-hover-flat)
/// are re-FLATTENED here from the TRANSFORMED ingredients (v0.8.17 formula) — flatten AFTER transform
/// is what matches FemtoVG compositing the translucent variant live over a transformed surface
/// (transform∘flatten ≠ flatten∘transform: the TRC is non-linear).
///
/// Called at boot (after the settings/ICC re-install, BEFORE the window shows) and from the
/// `set_output_gamut` chokepoint (which every gamut switch AND every profile install routes through —
/// `arm_custom_icc` ends in `invoke_set_output_gamut(4)`, and the handler never early-outs on an
/// unchanged index, so a profile reload under Custom re-applies too).
/// A2 (15 November 2026): `Theme.device-scale` follows the window's scale factor, so each line icon can pick
/// its drawing for 100, 150 or 200 % (glyphs.slint `LineIcon`; the drawings land on whole screen pixels at
/// each). Writes only on a change, so a tick costs one comparison.
/// A2b (the review's finding 3): also called just before every frame of the main window is drawn (its rendering
/// notifier, `BeforeRendering`), so the first frames on a 150 % display, and the first frame after a move to another
/// display, already use that scale's drawings; the Mac title bar (`MacToolbarWindow`, a window of its own with its own
/// `Theme`) does the same from ITS window's scale (`mac_experiment_native.rs`).
/// 17 November 2026 (the owner's pick): the About card's icon follows the same scale, reduced by area to its real size
/// (`ui::sync_about_icon`; it does the work only when that size changes).
fn sync_device_scale(app: &MainWindow) {
    sync_theme_device_scale(&app.global::<ui::Theme>(), app.window().scale_factor());
    ui::sync_about_icon(app);
}

/// The one write of `Theme.device-scale`, for any window's `Theme` (the main window's, the Mac title bar's).
pub(crate) fn sync_theme_device_scale(th: &ui::Theme<'_>, sf: f32) {
    if th.get_device_scale() != sf {
        th.set_device_scale(sf);
    }
}

fn apply_theme_transform(app: &MainWindow) {
    use falcon_color::Gamut;
    let dst = Gamut::from_i32(app.get_output_gamut());
    // One sRGB-authored design value (0xRRGGBB + its alpha byte) → the active output gamut. Only the
    // RGB part is colour-managed; the alpha byte never enters the transform.
    let t = |rgb: u32, a: u8| -> slint::Color {
        let [r, g, b] = falcon_color::transform_rgb8(
            [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8],
            Gamut::Srgb,
            dst,
        );
        slint::Color::from_argb_u8(a, r, g, b)
    };
    // The v0.8.17 opaque flatten `round(bg + (fg−bg)·a/255)` per channel, over TRANSFORMED colours.
    let flat = |bg: slint::Color, fg: slint::Color, a: u8| -> slint::Color {
        let ch = |bgc: u8, fgc: u8| {
            (bgc as f32 + (fgc as f32 - bgc as f32) * a as f32 / 255.0).round() as u8
        };
        slint::Color::from_argb_u8(
            255,
            ch(bg.red(), fg.red()),
            ch(bg.green(), fg.green()),
            ch(bg.blue(), fg.blue()),
        )
    };
    let th = app.global::<Theme>();
    // Flatten ingredients, transformed once and reused.
    let base = t(0x171717, 0xff);
    let block = t(0x262626, 0xff);
    let accent = t(0x3f8cff, 0xff);
    let danger = t(0xe5484d, 0xff);
    let white = t(0xffffff, 0xff);
    // ── surfaces ──
    th.set_stage(t(0x0a0a0a, 0xff));
    th.set_base(base);
    th.set_block(block);
    th.set_well(t(0x0a0a0a, 0xff));
    th.set_well_hover(t(0x2e2e2e, 0xff));
    th.set_block_hover(t(0x3a3a3a, 0xff));
    th.set_badge_bg(t(0x0a0a0a, 0xcc));
    th.set_photo_badge(t(0x000000, 0x52)); // GL25, as theme.slint
    th.set_roll_side_legacy(t(0x141414, 0xff));
    th.set_scrim(t(0x0a0a0a, 0xaa));
    th.set_scrim_heavy(t(0x0a0a0a, 0xc0));
    th.set_scrim_light(t(0x0a0a0a, 0x66));
    // v0.8.50 (G2): the edge-hover gradient's two stops — BOTH transformed (a gradient stop that
    // skipped this fn would silently bypass colour management; the .slint doc says so too).
    th.set_scrim_edge(t(0x0a0a0a, 0xff));
    th.set_scrim_edge_clear(t(0x0a0a0a, 0x00));
    // ── lines ──
    th.set_no_line(t(0x000000, 0x00)); // `transparent` — alpha 0 rides through like every other token
    th.set_border_strong(t(0xffffff, 0x14));
    th.set_border_lift(t(0xffffff, 0x59));
    // v0.8.129 (W1-3): the selection rim + its two glow intensities. A NEW colour token that skipped
    // this function would silently bypass colour management — the trap theme.slint documents at the
    // top of the palette; these three ride the same sRGB->output transform as every photo.
    th.set_border_select(t(0xf7f7f7, 0xff));
    th.set_glow_select(t(0xffffff, 0x8c));
    th.set_glow_select_hi(t(0xffffff, 0xd9));
    th.set_glow_new(t(0x3f8cff, 0xff)); // the blue of the glow on new photos (the accent's value)
    // (v0.8.136 / V3: `glow_star` is gone with the star carrier the owner retired — see theme.slint.
    // The plural star signal is an underline that reuses border_select + glow_select above.)
    th.set_divider(t(0x333333, 0xff));
    th.set_folder_cover(t(0x0f0f0f, 0xff)); // the front page's cards, as theme.slint
    th.set_folder_raw(t(0x1f3659, 0xff));
    th.set_folder_finished(t(0x12455c, 0xff));
    th.set_folder_only(t(0x242424, 0xff));
    th.set_folder_cell_only(t(0x525252, 0xff));
    th.set_folder_none(t(0x161616, 0xff));
    // ── text ──
    th.set_text(t(0xf7f7f7, 0xff));
    th.set_text_dim(t(0xcccccc, 0xff));
    th.set_text_mute(t(0xa3a3a3, 0xff));
    th.set_text_on_accent(t(0xf7f7f7, 0xff));
    th.set_text_on_star(t(0x171717, 0xff));
    // ── icons (IC13) and the empty star (CL6), as theme.slint ──
    th.set_icon(t(0xe8e8e8, 0xff));
    th.set_icon_hot(t(0xffffff, 0xff));
    th.set_icon_glass(t(0xf7f7f7, 0xff));
    th.set_star_empty(t(0xffffff, 0x73));
    // ── A3d: on the soft edge (dark glass 55, the scroll sliders), as theme.slint ──
    th.set_dark_glass(t(0x000000, 0x8c));
    th.set_dark_glass_rim(t(0xffffff, 0x1a));
    th.set_edge_thumb(t(0xffffff, 0x59));
    th.set_edge_thumb_hot(t(0xffffff, 0x8c));
    th.set_bar_rim(t(0x000000, 0x66)); // A7 (S3): the scroll thumb's thin dark edge, black 40 %
    th.set_edge_track(t(0xffffff, 0x1f));
    // ── accents ──
    th.set_accent(accent);
    th.set_accent_soft(t(0x3f8cff, 0x29));
    th.set_accent_soft_hover(t(0x3f8cff, 0x40));
    th.set_accent_hover_glass(t(0x3f8cff, 0x66)); // Flag under the pointer on the new glass, the accent at 40 % (pick B)
    th.set_accent_title_bar(t(0x3f8cff, 0x38));
    th.set_accent_web(t(0x00d7c8, 0xff));
    th.set_accent_web_soft(t(0x00d7c8, 0x25));
    // ── state ──
    th.set_danger(danger);
    th.set_danger_soft(t(0xe5484d, 0x3d));
    th.set_danger_soft_hover(t(0xe5484d, 0x5c));
    th.set_danger_hover_glass(t(0xe5484d, 0x80)); // Reject under the pointer on the new glass, the danger colour at 50 % (pick B)
    th.set_star(t(0xffc24b, 0xff));
    th.set_warn(t(0xffc24b, 0xff));
    th.set_warn_soft(t(0xffc24b, 0x3d));
    th.set_meter_good(t(0x46b45a, 0xff));
    // v0.8.196 fix tail (skeptic B, O2): the leaf's own green, colour-managed like every other token.
    th.set_leaf(t(0x5fc98d, 0xff));
    // ── hover washes / shadows ──
    th.set_hover(t(0xffffff, 0x26));
    th.set_wash_rest(t(0xf7f7f7, 0x14));
    th.set_shadow_control(t(0x000000, 0x8c));
    th.set_shadow_lift(t(0x000000, 0xa8));
    // ── the pre-flattened opaque composites (flatten AFTER transform) ──
    th.set_hover_flat(flat(base, white, 0x26));
    th.set_hover_flat_block(flat(block, white, 0x26));
    let accent_flat = flat(base, accent, 0x40);
    let danger_flat = flat(base, danger, 0x5c);
    th.set_accent_hover_flat(accent_flat);
    th.set_danger_hover_flat(danger_flat);
    // v0.8.138 (X6): the ARMED CullButton's REST — the opaque twin of the NORMAL rest, so an armed
    // button looks exactly like an unarmed one and the halo is the only difference the eye can find
    // ("simply just add the glow", owner). Same alphas as accent-soft / danger-soft, same flatten
    // target as the two *_hover_flat above, and built from the TRANSFORMED accent/danger/base so it
    // tracks the owner's ICC profile instead of a baked hex.
    // (v0.8.137's `*_armed_hover_flat` pair is deleted with the ruling that minted it: the armed
    // hover is `*_hover_flat` now, the identical face the normal button hovers to.)
    th.set_accent_soft_flat(flat(base, accent, 0x29));
    th.set_danger_soft_flat(flat(base, danger, 0x3d));
    #[cfg(target_os = "macos")]
    mac_experiment::invalidate_toolbar_colour();
    log_event(&format!(
        "theme: tokens transformed to {} (accent -> #{:02x}{:02x}{:02x})",
        dst.label(),
        accent.red(),
        accent.green(),
        accent.blue()
    ));
}

use window_render::drop_developed_caches;

// LV12 (§6.0) — the modal-gate predicate (true while any blocking overlay owns the screen: Settings,
// the loading/benchmark panel, a pending file-op confirm, the export editor, or the rotation close
// reminder) is now the SINGLE `out property <bool> modal-open` in ui.rs; Rust reads it via
// `app.get_modal_open()`. The old hand-synced `modal_active` twin was deleted in v0.8.13 — one source,
// no lock-step drift. Keyboard cull hotkeys must NOT dispatch while it's true (a stray key can't slip
// past a modal, and a number typed into the custom-fps field must not rate).

/// v0.8.13: whether a Delete/Backspace press may act, at once or through the popup. Pure so the four gates
/// are enumerated + tested in ONE place: a current shot must exist, no modal may already own the screen,
/// A/B compare mode is ambiguous (two candidates) so it's excluded, and no TextInput may be focused
/// (`text_focus` is structurally false at the call site — the root `keys` FocusScope only fires while it
/// holds focus, never while a field is being typed into — but it's passed explicitly as a belt-and-braces
/// guard against any future caller).
/// The KEYBOARD's bulk-armed question - a thin wrapper over the pure
/// `support::bulk_actions_allowed`, so the key dispatch and the surfaces that mirror it cannot each
/// re-derive the same terms (the divergence class).
///
/// v0.8.134 (F-9) recorded a SPLIT here: two gates differing on one term, the keyboard's keeping
/// `sel_open` under the owner's N1. v0.8.135 (W1) records the owner's supersession of that ruling.
/// His second feel-test found the panel term backwards in practice - the Selected chip is on
/// screen, the rims are on the tiles and the strip, and P / X / U / the digits / Del still edited
/// ONE photograph because a panel he had read and closed was shut. The keyboard joins
/// `bulk_actions_allowed`: plural whenever a selection exists, panel or no panel. There is ONE gate
/// again, and this wrapper is what feeds the keys.
///
/// AND IT SAYS SO WHEN IT REFUSES. The state the feel-test could not diagnose from the outside was
/// a live "Selected: N" chip above a gate answering false - three terms, none of them visible in
/// any log. The false branch names all three now (rate-limited, and re-armed the moment the terms
/// change, so a real transition is never swallowed by the limiter).
/// v1.0.0-rc (queue item 27, sheet 2.1 B2 b) — **CAN THIS SHOT BE TURNED?** — the ONE body every
/// rotate door asks ([`rotate_verdict`]): the photo view's two, and the Library's (`roll_turns.rs`), whose
/// tiles are remembered by folder and name ([`GifMemo`]).
///
/// v0.8.187 (W6/X1) put this at the single door's chokepoint: a GIF whose verdict is unknown is
/// PROBED (a bounded block-structure walk that stops at the second frame), the verdict either way is
/// memoised for the folder, and a probe ERROR refuses rather than recording a rotation the app may
/// never be able to show. The plural door this round adds is a second invoker of the same question,
/// so it is one function rather than a copy (L28) — and, crucially, NOT `AnimatedGifs::is`, which is
/// the MENUS' greying predicate and answers `false` for an unprobed GIF on purpose.
///
/// A non-GIF returns [`RotVerdict::Turn`] without touching the store: every shot either door can be
/// handed goes through here, so the format test lives in one place too.
///
/// 5 October 2026 (Part 1, F2) — **A BATCH NEVER OPENS A CLOUD-ONLY GIF TO PROBE IT.** Opening an
/// online-only file downloads it, and the probe runs on the interface thread, so a selection holding
/// unchecked cloud-only GIFs downloaded every one of them and froze the window while it waited. The
/// amended cloud rule: batch work never downloads cloud-only files; an explicit action on ONE photo
/// may download that one file. So the door says which it is ([`RotDoor`]): the selection door skips
/// an unchecked GIF whose file is still a cloud placeholder ([`RotVerdict::CloudOnly`], counted and
/// said in its sentence), and the single-photo door probes as before. "Still a placeholder" is read
/// from the file's attributes at click time (metadata only — never a download), not from the scan's
/// tag, so a GIF downloaded since the scan is probed normally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RotVerdict {
    Turn,
    Animated,
    Unreadable,
    /// Selection door only: an unchecked GIF that is still only in the cloud — skipped, never opened.
    CloudOnly,
}

/// Which rotate door is asking: one photo (may download that file) or a selection (a batch — must not).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RotDoor {
    One,
    Selection,
}

fn gif_rotate_verdict(
    shot: &Shot,
    idx: usize,
    anim: &RefCell<crate::tick::AnimatedGifs>,
    gen_now: u64,
    door: RotDoor,
) -> RotVerdict {
    gif_rotate_verdict_with(shot, idx, anim, gen_now, door, falcon_decode::file_is_cloud_placeholder)
}

/// [`gif_rotate_verdict`] with the placeholder check injected, so a test can stand a real file in
/// for a cloud-only one (no test can mint a real placeholder) and prove the batch never reads it.
fn gif_rotate_verdict_with(
    shot: &Shot,
    idx: usize,
    anim: &RefCell<crate::tick::AnimatedGifs>,
    gen_now: u64,
    door: RotDoor,
    is_cloud_placeholder: impl Fn(&std::path::Path) -> bool,
) -> RotVerdict {
    rotate_verdict(shot, GifMemo::Listed { gen: gen_now, idx }, anim, door, is_cloud_placeholder)
}

/// Where a verdict is remembered (`render_display::AnimatedGifs`): a photo of the photo view's list by its folder
/// generation and its place, a tile of the Library (the roll and the Review panel over it, which have no place in that
/// list) by its photo's folder and name.
#[derive(Clone, Copy)]
enum GifMemo<'a> {
    Listed { gen: u64, idx: usize },
    Named { folder: identity::FolderIx, name: &'a str },
}

impl GifMemo<'_> {
    fn read(self, anim: &crate::tick::AnimatedGifs) -> Option<bool> {
        match self {
            GifMemo::Listed { gen, idx } => anim.verdict(gen, idx),
            GifMemo::Named { folder, name } => anim.verdict_named(folder, name),
        }
    }
    fn note(self, anim: &mut crate::tick::AnimatedGifs, animated: bool) {
        match self {
            GifMemo::Listed { gen, idx } => anim.note(gen, idx, animated),
            GifMemo::Named { folder, name } => anim.note_named(folder, name, animated),
        }
    }
    /// The photo as the log names it: its place, or "a Library tile" (a log never names a photo of the Library).
    fn subject(self) -> String {
        match self {
            GifMemo::Listed { idx, .. } => format!("#{idx}"),
            GifMemo::Named { .. } => "a Library tile".to_owned(),
        }
    }
}

/// [`gif_rotate_verdict`] for a tile of the Library: the same verdict, remembered by the photo's folder and name.
pub(crate) fn gif_rotate_verdict_named(
    shot: &Shot,
    folder: identity::FolderIx,
    name: &str,
    anim: &RefCell<crate::tick::AnimatedGifs>,
    door: RotDoor,
    is_cloud_placeholder: impl Fn(&std::path::Path) -> bool,
) -> RotVerdict {
    rotate_verdict(shot, GifMemo::Named { folder, name }, anim, door, is_cloud_placeholder)
}

/// THE ONE BODY of the verdict, for every door and every memo (the photo view's two doors and the Library's): a
/// non-GIF turns; a remembered verdict answers; an unchecked GIF is probed (bounded), except by the selection door
/// when its file is still only in the cloud, which skips it unopened; a probe that fails refuses.
fn rotate_verdict(
    shot: &Shot,
    memo: GifMemo<'_>,
    anim: &RefCell<crate::tick::AnimatedGifs>,
    door: RotDoor,
    is_cloud_placeholder: impl Fn(&std::path::Path) -> bool,
) -> RotVerdict {
    if shot.kind != falcon_decode::SrcKind::Gif {
        return RotVerdict::Turn;
    }
    let verdict = memo.read(&anim.borrow());
    let (blocked, unreadable) = match verdict {
        Some(v) => (v, false),
        None => match shot.jpg.as_ref() {
            Some(p) if door == RotDoor::Selection && is_cloud_placeholder(p) => return RotVerdict::CloudOnly,
            // The bounded probe. `shot.jpg` is the GIF's own path (the finished-image slot); a GIF
            // shot without one cannot be read at all, which is the same answer as a failed probe.
            Some(p) => match falcon_decode::gif_is_animated(p) {
                Ok(v) => {
                    memo.note(&mut anim.borrow_mut(), v);
                    log_event(&format!(
                        "rotate: GIF probe {} — {} (bounded header walk, memoised)",
                        memo.subject(),
                        if v { "ANIMATED" } else { "still" }
                    ));
                    (v, false)
                }
                Err(e) => {
                    log_event(&format!("rotate: GIF probe {} FAILED ({e}) — refusing", memo.subject()));
                    (true, true)
                }
            },
            None => (true, true),
        },
    };
    match (blocked, unreadable) {
        (false, _) => RotVerdict::Turn,
        (true, false) => RotVerdict::Animated,
        (true, true) => RotVerdict::Unreadable,
    }
}

/// v1.0.0-rc (queue item 27, sheet 2.1 B2 b): the GROUPED ROTATION REVERT WALK, once — the rotation
/// twin of the grouped walk in `review_store::ReviewCommands` (its `Bulk` arm), and it exists for the same reason: Ctrl+Z and Ctrl+Y would
/// otherwise carry two textual copies of it inside two closures, and neither could be called by a test.
///
/// Returns the MIRROR the opposite stack receives, built from each shot's delta as it was BEFORE this
/// walk wrote it — so a redo re-applies exactly the turns the undo took away. Every touched photo is
/// invalidated through the caller's own evictor, where it stands now (the tiles, the EXIF dims row
/// and the present record all baked the delta that has just moved).
///
/// A turn names its photo by id; `place_of` says where that photo stands in the list on screen and
/// whose it is (`review_store::ReviewStore::place_of`). Each turn's name is a name in the folder of
/// ITS photo, so the turn goes back into that folder's journal, whatever folder is on screen.
/// A photo that is not in the list is SKIPPED and drops out of the mirror, as the grouped walk over
/// stars skips it (never clamped onto another photo).
fn apply_bulk_rot(
    turns: &[(String, identity::ShotId, u8)],
    rot: &support::RotState,
    invalidate: &dyn Fn(usize),
    place_of: &dyn Fn(identity::ShotId) -> Option<(usize, identity::FolderIx)>,
) -> Vec<(String, identity::ShotId, u8)> {
    let mut mirror = Vec::with_capacity(turns.len());
    for (name, id, delta) in turns {
        let Some((at, folder)) = place_of(*id) else { continue };
        let key = identity::ReviewKey::new(folder, name);
        let cur = rot.delta_named(&key) & 3;
        mirror.push((name.clone(), *id, cur));
        rot.set_delta(&key, at, *delta);
        invalidate(at);
    }
    mirror
}

fn bulk_armed(a: &MainWindow, sel: &RefCell<support::SelectSet>) -> bool {
    let n = sel.borrow().len();
    let (compare, immersive) = (a.get_compare(), a.get_immersive());
    let armed = support::bulk_actions_allowed(n, compare, immersive);
    if !armed {
        log_bulk_gate_refusal(n, compare, immersive);
    }
    armed
}

/// v0.8.135 (W1 b): the bulk gate's false branch, with its terms, at most once every two seconds
/// PER DISTINCT TERM TUPLE. A key held down must not fill the log; a state CHANGE (the selection
/// emptied, compare engaged) must never be the one the limiter eats — hence the tuple in the latch.
fn log_bulk_gate_refusal(n: usize, compare: bool, immersive: bool) {
    thread_local! {
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        static LAST: RefCell<Option<((usize, bool, bool), Instant)>> = const { RefCell::new(None) };
    }
    LAST.with(|cell| {
        let terms = (n, compare, immersive);
        let now = Instant::now();
        let mut last = cell.borrow_mut();
        let fresh = match &*last {
            Some((t, at)) => *t != terms || now.duration_since(*at) >= Duration::from_secs(2),
            None => true,
        };
        if fresh {
            *last = Some((terms, now));
            log_event(&format!(
                "bulk gate: NOT armed — count_selected={n}, compare={compare}, immersive={immersive} \
                 (the cull keys stay single-photo)"
            ));
        }
    });
}

pub(crate) fn delete_key_allowed(has_shot: bool, modal_open: bool, text_focus: bool) -> bool {
    has_shot && !modal_open && !text_focus
}

/// v0.9.12 (C2/M11): pinch-accumulator → zoom steps. macOS trackpad pinch arrives as a STREAM of small
/// magnification deltas (not wheel ticks), so we accumulate and emit one 1.1× zoom notch per `step` of
/// cumulative magnification — the SAME quantum ctrl+wheel uses (each emitted step calls the identical
/// `zoom-at` path). Returns `(steps, leftover)`: `steps` is the signed notch count to emit this event
/// (+ = zoom in), `leftover` the sub-threshold remainder carried into the next event. `cap` bounds a
/// single burst (a huge delta can't spin an unbounded loop). Pure → unit-tested without winit/the UI.
// Called only from the macOS PinchGesture arm; the `#[cfg(test)]` unit test exercises it on every OS.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn pinch_zoom_steps(acc: f32, delta: f32, step: f32, cap: i32) -> (i32, f32) {
    if step <= 0.0 {
        return (0, acc); // guard: a non-positive step would never drain the accumulator
    }
    let mut a = acc + delta;
    let mut steps = 0i32;
    while a.abs() >= step && steps.abs() < cap {
        if a > 0.0 {
            steps += 1;
            a -= step;
        } else {
            steps -= 1;
            a += step;
        }
    }
    (steps, a)
}

/// v0.8.13: compose the "Delete photo?" popup body RUST-side (Slint has no int→string concat). A single
/// file shows just its filename; a RAW+JPG pair names the stem and states both files go; when Falcon-owned
/// XMP sidecars exist for the shot's file(s), a tail notes they go too. Pure → the single/pair/sidecar
/// variants are unit-tested without a `Shot` or the filesystem.
pub(crate) fn delete_popup_body(display_name: &str, is_pair: bool, sidecars: usize) -> String {
    // Language packs (round 2): whole messages — the pair sentence with the bin noun as `{bin}`,
    // and the sidecar note as one counted message that carries the body it follows.
    let head = if is_pair {
        // v0.9.3 (§66): trash noun from the platform table (Windows="Recycle Bin", pinned byte-identical).
        tr_format!(
            "{name} — RAW + image pair, both files go to the {bin}",
            name = display_name,
            bin = platform::bin_noun()
        )
    } else {
        display_name.to_string()
    };
    with_sidecar_note(head, sidecars)
}

fn with_sidecar_note(head: String, sidecars: usize) -> String {
    match sidecars {
        0 => head,
        n => tr_plural!(n, "{body} (its XMP sidecar goes too)", "{body} ({n} XMP sidecars go too)", body = head),
    }
}

/// R28 (Delete round): what the dialog for one photo says, from the route the job will then run, so the
/// words can't promise a bin the call doesn't use. On the bin route they're the ones above, and true.
pub(crate) fn one_delete_words(route: &support::DeleteRoute, shot: &Shot, sidecars: usize) -> support::DeleteWords {
    match route {
        support::DeleteRoute::Bin { .. } => {
            let is_pair = shot.raw.is_some() && shot.jpg.is_some();
            // display name: the stem for a pair, else the single file's own name (with extension).
            let display_name = if is_pair {
                shot.name.clone()
            } else {
                shot
                    .jpg
                    .as_ref()
                    .or(shot.raw.as_ref())
                    .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| shot.name.clone())
            };
            support::DeleteWords {
                title: i18n::tr("Delete photo?").to_string(),
                body: delete_popup_body(&display_name, is_pair, sidecars),
                confirm: i18n::tr(platform::PLATFORM.move_to_trash).to_string(),
            }
        }
        support::DeleteRoute::NoBin => support::DeleteWords {
            title: platform::no_bin_title_one(),
            body: with_sidecar_note(platform::no_bin_body_one(&support::photo_subject(shot)), sidecars),
            confirm: platform::no_bin_confirm(),
        },
        support::DeleteRoute::CloudOnly(_) => support::DeleteWords {
            title: platform::cloud_only_title_one(),
            body: with_sidecar_note(platform::cloud_only_body_one(&support::photo_subject(shot)), sidecars),
            confirm: platform::cloud_only_confirm(),
        },
    }
}

/// v0.8.28: the ONE delete-capture path. The Delete KEY and BOTH context-menu Delete… items funnel here,
/// so the folder-scoped identity tuple (gen, dir, idx, name) + the popup-body composition live in a single
/// place (no duplicated capture). The CALLER owns the gate — `delete_key_allowed`, and the key's target is
/// the active half in Compare (R5), where a menu acts on its EXPLICIT shot. `shot`/`idx` must already be a
/// validated live entry.
///
/// R22: `route` is decided before this opens, picks the words here and is stored with the identity, so the
/// confirm runs what the person read, whatever the drive's answer has done since.
// The photo, its place and folder identity, the route, the stash the confirm reads, and the confirm dialog's door.
fn open_delete_confirm(
    app: &MainWindow,
    shot: &Shot,
    idx: usize,
    gen_now: u64,
    dir_now: String,
    route: support::DeleteRoute,
    del_pending: &Rc<RefCell<DelPending>>,
    confirm: &confirm_dialog::State,
) {
    // v0.8.130 (W2-2): the SINGLE path always disarms the bulk flag. Every route into kind 6 goes
    // through either this fn or `open_bulk_delete`, so a stale `del-bulk` can never survive into a
    // single delete — which is why no dismissal path has to remember to reset it.
    app.set_del_bulk(false);
    // count the Falcon-owned XMP sidecars that ACTUALLY exist for this shot's file(s).
    let mut sidecars = 0usize;
    if let Some(raw) = &shot.raw {
        if sidecar_path_for(raw, true).is_file() {
            sidecars += 1;
        }
    }
    if let Some(jpg) = &shot.jpg {
        if sidecar_path_for(jpg, false).is_file() {
            sidecars += 1;
        }
    }
    // F1: capture the FOLDER-SCOPED identity — (live generation, cur_dir, index, name). Both confirm
    // handlers refuse unless all four still match the live folder at click time.
    let words = one_delete_words(&route, shot, sidecars);
    *del_pending.borrow_mut() = Some((gen_now, dir_now, idx, shot.name.clone(), route));
    confirm.tell_delete(words.title, words.body, words.confirm);
    confirm_dialog::ask(app, confirm, confirm_dialog::ConfirmKind::Delete); // the confirm dialog's one door
}

/// The dialog's captured delete: (folder generation, folder, index, name), and the route the person is told.
pub(crate) type DelPending = Option<(u64, String, usize, String, support::DeleteRoute)>;

/// v0.9.4 (§66/P4a): the folder-swap TRANSIENT-UI reset — the residual view/modal/menu state a swap must
/// clear so nothing from the OLD folder leaks onto the new one. ONE helper for the loose `app.set_*` resets
/// `apply_scan` used to run inline, PLUS the captured delete identity (`del_pending`). Called from the swap
/// chokepoint (inside its `aw.upgrade()` block). `clear_scanning` = the async-path gate (`id != 0`): only a
/// genuine async OPEN tears down the "Scanning…" overlay — a SYNC move/undo re-scan running WHILE an async
/// open of a different folder is still in flight must NOT (else it flickers off + swallows input; audit YELLOW).
///
/// NOTE the DIR-gating semantics of `del_pending` are preserved EXACTLY: it is cleared UNCONDITIONALLY here
/// (a swap invalidates any captured delete identity — the F4 choke point), matching the pre-fold line. The
/// dir-gating lives at the CONSUMERS (both confirm handlers re-verify the tuple via `delete_identity_check`);
/// this reset just drops the capture, which is the right thing on any swap.
fn reset_transient_ui(
    app: &MainWindow,
    del_pending: &RefCell<DelPending>,
    clear_scanning: bool,
) {
    if clear_scanning {
        app.set_scanning(false);
    }
    app.set_region_active(false);
    app.set_compare(false);
    // v0.8.15 (F4): a folder swap invalidates EVERY open confirm dialog — every kind reads or acts on the current
    // folder (copy/move/empty/discard/apply-rotations/delete/sidecars/the export's two questions) — and any captured delete identity. Close + clear
    // at this single choke point, through which every folder swap funnels (apply_scan: a folder opened from the
    // Folders panel or the title bar's folder row, a front page, a winit drag-drop), so none can leave a stale popup
    // acting on the wrong folder.
    app.set_confirm_kind(0);
    *del_pending.borrow_mut() = None;
    // v0.8.34 (C2): the same swap also invalidates any open context menu — both the viewer/stage menu and the
    // Selection-tile menu carry an EXPLICIT target index into the OLD folder, so a menu surviving the swap
    // would act on the NEW folder's shot at the stale index (rotate did so silently). Close both + reset the
    // tile menu's captured index at this one choke point.
    app.set_ctx_open(false);
    app.set_sel_ctx_open(false);
    app.set_sel_ctx_idx(-1);
    // Zoom persistence (v0.3.50) is per-burst, NOT cross-folder: a swap starts at fit. (step_bookkeeping no
    // longer resets unconditionally, so the swap must — else a zoomed view would carry into an unrelated folder.)
    inspection::reset(app);
    app.set_zoom_fit_pct(0.0);
}

/// v0.8.15 (F1): the reasons a captured delete identity may FAIL to match the live folder at confirm time.
/// `Ok` is the sole go-ahead; every other variant is a refuse (the folder changed under the open popup).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeleteIdentity {
    Ok,
    GenChanged,
    DirChanged,
    IdxOutOfBounds,
    NameChanged,
}

/// v0.8.15 (F1): the delete confirmation is FOLDER-SCOPED. The popup-open captures a 4-part identity —
/// (folder GENERATION, folder dir, shot index, shot name) — and the confirm-time handlers (`delete-recycle`
/// and `delete-flag-reject`) re-verify ALL FOUR against the LIVE folder before touching anything. A folder
/// CAN swap while the popup is open: the winit `DroppedFile` handler calls `begin_reload` unconditionally. Camera-import folders routinely
/// collide on (index, name) — IMG_0001 at sorted index 0 — so index+name ALONE is not enough; the generation
/// (bumped by `apply_scan` on every swap) + the dir pin the confirm to the exact folder the popup opened over.
/// Pure + exhaustively enumerated so every refuse reason is unit-tested and the log line names WHICH check
/// failed. Checks run in a fixed order (gen → dir → bounds → name) so the first divergence is the one reported.
pub(crate) fn delete_identity_check(
    pending_gen: u64,
    pending_dir: &str,
    pending_idx: usize,
    pending_name: &str,
    live_gen: u64,
    live_dir: &str,
    live_names: &[&str],
) -> DeleteIdentity {
    if pending_gen != live_gen {
        DeleteIdentity::GenChanged
    } else if pending_dir != live_dir {
        DeleteIdentity::DirChanged
    } else if pending_idx >= live_names.len() {
        DeleteIdentity::IdxOutOfBounds
    } else if live_names[pending_idx] != pending_name {
        DeleteIdentity::NameChanged
    } else {
        DeleteIdentity::Ok
    }
}

/// Fixed preview workers at startup. The default leaves two logical cores for the interface and upload
/// threads, with a four-worker floor on small machines. The legacy setting uses its own 2–16 range.
pub(crate) fn decode_pool_workers(cores: usize, pool18: bool) -> usize {
    if pool18 {
        cores.saturating_sub(2).max(4)
    } else {
        cores.clamp(2, 16)
    }
}

// ── v0.9.23 (one-pool round): the pool worker bodies as NAMED items ────────────────────────────
// The per-job fast/thumb work used to live inline in main()'s spawn closures. The macOS elastic
// pool must run the SAME bodies from its own workers, so each is extracted VERBATIM into
// `run_fast_job` / `run_thumb_job` behind a cloneable context struct — ONE body, two pool shapes,
// no hand-mirrored copy that could drift. The fixed pools (`spawn_fixed_fast_pool` /
// `spawn_fixed_thumb_pool`) spawn the identical loops with the identical log lines — Windows
// construction + behaviour are byte-identical to pre-v0.9.23 (the round's hard inertness gate,
// proven by the unchanged pool boot lines + the full test suite + an isolated boot-verify).

/// Everything a fast-tier pool worker needs — one clone per worker (all `Arc`/`Sender` handles,
/// exactly the set the old spawn closure cloned).
#[derive(Clone)]
struct FastWorkerCtx {
    camera: Option<camera_view::Worker>,
    pump: Arc<(Mutex<Pump>, Condvar)>, // v0.8.26 (§64): the Arc lives in FastTier
    cur_atomic: Arc<AtomicUsize>,
    /// v1.0.0-rc (FIX 2026-09-07): `FastTier::hover_ask`, cloned here the way `cur_atomic` is.
    /// The hover preview's live ask, or `-1` — read per job beside `cur` by the ONE staleness
    /// predicate (`support::fast_job_stale`), so an explicit far ask is not discarded as a stale
    /// speculative one. That discard was the 2026-09-07 field bug.
    hover_ask: Arc<AtomicI64>,
    tx: std::sync::mpsc::SyncSender<Decoded>,
    shots: Arc<Mutex<identity::LiveList>>,
    generation: Arc<AtomicU64>,
    scrub_dim_atomic: Arc<AtomicU32>,
    fast_super: Arc<AtomicBool>,
    async_blur: Arc<AtomicBool>,
    frost_thumb: Arc<AtomicBool>,    // A3: gate the frost-from-thumb read (per job)
    frost_map: tick::FrostMap,       // v0.8.32 (§64): the shared thumb-derived mip map via Film
    frost_misses: Arc<AtomicUsize>,  // A3: fmiss counter for the perf line
    fast_decodes: Arc<AtomicUsize>,
    fast_memory: Arc<Mutex<HashSet<(u64, usize)>>>,
    fast_failed: Arc<Mutex<HashSet<(u64, usize)>>>, // v0.8.26 (§64): from FastTier
    orient_cache: Arc<Mutex<OrientCache>>, // F2b: read each shot's base orientation once per folder
    // ── v0.9.66 (the round-7 sync): the terms main's inline worker gained at v0.8.170-173 ──
    /// The FULL-RES tier's live target — the one-decode door's size question reads it per job,
    /// so the two tiers can never disagree about what "full-res" means this tick.
    detail_dim: Arc<AtomicU32>,
    /// This tier's own boot-fixed ceiling; the bound that keeps a capable card's 8192 full-decode
    /// tier out of the preview pool. Copied, not shared — and v0.9.67 (F4) corrects what that
    /// used to claim ("it never moves after boot"). The QUANTITY does move, on this branch, exactly
    /// once: `adapt_max_for(screen_long())` is seeded from the 2880 fallback at boot, and the macOS
    /// post-show monitor probe replaces `screen_long`'s source ~600 ms in — which is why the TICK
    /// re-derives it live every pass.
    ///
    /// v0.9.67 (fix tail, C-Y-3): WHY the boot seed is the fallback, precisely, because the obvious
    /// reason stopped being the operative one. "winit enumerates no monitor pre-`run`" is true and
    /// is no longer the whole story on macOS: since v0.9.59 a PRE-SHOW `NSScreen.mainScreen` probe
    /// seeds `MAC_SCREEN`, and `screen_long()` on this platform reads that cache, not winit. What
    /// actually leaves the seed at 2880 is SOURCE ORDER inside `main`: the `let adapt_max =` line
    /// runs some sixteen thousand lines above the block that performs the seed, so the cache is
    /// still empty when it reads. That ordering is itself deliberate and documented at the seed site
    /// (it keeps the fresh-install default window at 1280×800 this round) — but it is an ordering,
    /// not a law, and owner decision C4 is explicitly a proposal to move that block earlier. If C4
    /// lands above this line, this paragraph is FALSE: the boot copy would already carry the real
    /// panel and the "one probe behind" consequence below would disappear. Re-read it then.
    ///
    /// What is frozen is THIS COPY, taken when the fast tier's workers are spawned, and it stays
    /// frozen deliberately: it is a per-thread admission bound for the one-decode door, not a live
    /// target (`detail_dim` is the live one, and it is an `Arc<AtomicU32>` for that reason). The
    /// honest consequence on macOS is a fast-tier ceiling one probe behind the tick's for the life
    /// of the pool.
    adapt_max: u32,
    /// v0.8.173 (H3): the RAW-mode term on the PRODUCER side — read per job, like every other.
    raw_mode: Arc<AtomicBool>,
    /// v0.8.173 (H5): the develop-config token, captured at DECODE ADMISSION.
    det_epoch: Arc<AtomicU64>,
    /// v0.8.172 (G4): the one-decode master's way out of this thread — the SECOND producer on the
    /// v0.8.115 derive worker's inbox.
    derive_tx: std::sync::mpsc::SyncSender<support::DeriveJob>,
    /// 2026-10-28 (the cloud-only round): `Film::cloud_skipped`, where a refused job's file is noted.
    cloud_skipped: Arc<support::CloudNotes>,
}

/// v0.9.23 (one-pool) — the fast-tier per-job body, so BOTH pool shapes run one implementation.
///
/// v0.9.66 (the round-7 sync): the body is the TRUNK's, brought forward whole from main's inline
/// worker (v0.8.142 → v0.8.174 — the one-decode arm, the supersession watch, the route-tagged
/// stats, the panic latch). The extraction is the only difference: main spawns this inline,
/// macOS's elastic worker calls it too, and there is still exactly one copy of the logic.
#[cfg(test)]
fn run_fast_job(ctx: &FastWorkerCtx, idx: usize, regime_at_pop: u32, local_only: bool) -> bool {
    run_fast_job_with(ctx, idx, regime_at_pop, local_only, falcon_decode::file_is_cloud_placeholder)
}

/// [`run_fast_job`] with the cloud probe passed in (the `run_thumb_job_with` seam). `local_only` is
/// the tick's mark (`support::Pump::local_only_q`): nobody is looking at this photo.
#[cfg(test)]
fn run_fast_job_with(
    ctx: &FastWorkerCtx, idx: usize, regime_at_pop: u32, local_only: bool, is_cloud: impl Fn(&std::path::Path) -> bool,
) -> bool {
    let ticket = {
        let mut pump = ctx.pump.0.lock().unwrap_or_else(|e| e.into_inner());
        let s = ctx.shots.lock().unwrap_or_else(|e| e.into_inner());
        let gen = ctx.generation.load(Ordering::Relaxed);
        pump.claims.issue(gen, idx, s.index().id_at(idx),
            s.get(idx).is_some_and(|shot| shot.has_raw))
    };
    run_fast_request(ctx, idx, regime_at_pop, local_only, ticket, is_cloud)
}

#[cfg(test)]
fn run_fast_request(ctx: &FastWorkerCtx, requested: usize, regime_at_pop: u32, local_only: bool,
    ticket: crate::photo_flight::Ticket, is_cloud: impl Fn(&std::path::Path) -> bool) -> bool {
    run_fast_in(ctx, requested, regime_at_pop, local_only, ticket, is_cloud, (work_room::Pool::Fast, thumb_cores()))
}

fn run_fast_in(ctx: &FastWorkerCtx, requested: usize, regime_at_pop: u32, local_only: bool,
    ticket: crate::photo_flight::Ticket, is_cloud: impl Fn(&std::path::Path) -> bool,
    (pool, width): (work_room::Pool,usize)) -> bool {
    let mut deferred = None;
    let checks = falcon_decode::stage_timing::begin(falcon_decode::stage_timing::Part::Checks);
    let _foreground = (!local_only).then(read_scheduler::ForegroundRead::start);
    let (snap, shot_id, gen_at_pop, idx) = {
        let s = ctx.shots.lock().unwrap_or_else(|e| e.into_inner());
        let gen = ctx.generation.load(Ordering::Relaxed);
        let Some((g, idx)) = ticket.destination(gen, requested).filter(|&(g,_)| g == gen) else { return false };
        (s.clone(), s.index().id_at(idx), g, idx)
    };
    let failure_destination = || {
        let list = ctx.shots.lock().unwrap_or_else(|e| e.into_inner());
        let generation = ctx.generation.load(Ordering::Relaxed);
        let current = ctx.cur_atomic.load(Ordering::Relaxed);
        ticket.place_in(gen_at_pop, idx, generation, current, |id| list.index().position_of(id))
            .map(|place| (generation, place))
    };
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> bool {
        let Some((live_gen,here,cur)) = ticket.worker_view(&ctx.shots,&ctx.cur_atomic,gen_at_pop,idx) else { return false };
        // Take this receipt's deferred probe even when a cloud check, a camera
        // hit or a supersession ends the job before the main-image decode.
        let saved = {
            let mut pump = ctx.pump.0.lock().unwrap_or_else(|e| e.into_inner());
            if pump.list.0 == live_gen { pump.deferred.remove(&here).map(|(job, _)| job) } else { None }
        };
        // v1.0.0-rc (FIX 2026-09-07): ONE predicate, and it knows about the hover preview.
        // The chase-latest skip is the PREFETCH WINDOW's rule; the hover preview's ask is far
        // by definition and is the one exemption from it. Until this fix the ask was popped
        // here and dropped, on every tick, while the card said "Loading…" — the owner's field
        // report. `support::fast_job_stale` carries the whole account; the supersession watch
        // below calls the same function, which is what keeps the two sites one test.
        let stale = support::fast_job_stale(here, cur, ctx.hover_ask.load(Ordering::Relaxed));
        // A5 (16 November 2026): with the Review panel's pin on, "far" is counted along the pinned
        // list, so the list's next photo is prepared however far off it is in the folder, and a photo
        // that is not on the list is not (`review_pin::far_job`; nothing pinned: the answer above).
        let stale = review_pin::far_job(stale, here, cur, ctx.hover_ask.load(Ordering::Relaxed), live_gen);
        if !stale || ctx.camera.as_ref().is_some_and(|w| w.displayed(live_gen, here)) {
            // Read (snapshot, generation) under ONE lock so they can't straddle a
            // reload's swap+bump (which also happens under the lock) — otherwise an
            // old-folder frame could be tagged with the new gen and wrongly accepted.
            // The photo's id is read in the same lock: the list, its ids and the generation belong
            // together, and what this job keeps or looks up for the photo is kept under that id.
            let g = gen_at_pop;
            let demand = ctx.preview_demand(here);
            let dim = demand.dim;
            let sup = demand.sup;
            if let Some(shot) = snap.get(idx) {
                if stale && (!camera_view::eligible(shot) || ctx.raw_mode.load(Ordering::Relaxed) && shot.has_raw) {
                    return false;
                }
                // ── 2026-10-28 (the cloud-only round, design 4): NOTHING AHEAD IS DOWNLOADED ─────
                //
                // A preview nobody is looking at (the tick's mark) reads its file only if it is on
                // this device: one metadata call, here on the worker so a slow share never holds
                // the window, and BEFORE the lane door below, which parses the file. The current
                // photo is never refused (it may have become current since the tick marked it). A
                // refusal is not a failure: no frame, no latch, the not-sent arm below frees
                // `inflight`, and the note stops the tick queueing it again this folder.
                //
                // FALSIFIER (L28): drop this check and `a_preview_ahead_never_reads_a_cloud_only_file`
                // reddens with a decoded frame.
                if let Some(file) = support::speculative_read_refused(
                    local_only, here == cur, shot, support::ReadTier::Fast, &is_cloud,
                ) {
                    if support::note_cloud(&ctx.cloud_skipped, &ctx.generation, g, idx, file) {
                        log_event(&format!(
                            "cloud: #{idx} is only in the cloud — not prepared ahead, not downloaded (any more this folder are noted without a line)"
                        ));
                    }
                    return false;
                }
                // ── v0.8.170 (ONE DECODE PER SHOT): THE LANE DOOR'S OWN QUESTION ────────
                //
                // Is this file going to decode on the D3D11VA lane, and is the full-res
                // tier about to ask the same video engine for the same picture at a
                // slightly bigger size? On the owner's laptop the answer for a phone folder
                // was yes ~60 times in one browse: ~125 fast decodes at 2176 and ~60
                // full-res at 2560, all of them the identical 48 MP tile grid.
                //
                // `heic_fast_accelerated()` is the honest half of the question and the one
                // the E6 audit paid for: not "does this BOX have a lane" but "has the lane
                // SERVED this folder" (v0.8.149 F1, two hardware-served browse decodes).
                // A folder of single-item HEICs — Windows, Android, Adobe — never promotes,
                // so it never reaches the arm and its WIC decodes are asked for exactly the
                // size they were asked for in v0.8.169. `support::hw_one_decode_want` holds
                // the two size terms and the reasons for them.
                //
                // ── v0.8.172 (G6): …AND WILL THIS FILE ACTUALLY TAKE THE LANE? ──────────
                //
                // `heic_fast_accelerated()` is a fact about the FOLDER. Inside a folder the
                // lane is serving there are still files it refuses one at a time — a
                // remembered post-work decline, a mosaic past the assembly device's limits,
                // a VUI E2's kernel will not guess at, a Main10 primary. For those the
                // enlarged ask does not buy a hardware decode at all: it buys WIC a 2560 ask
                // where 2176 was owed, which is the E6 audit's regression class in miniature.
                // `hwheic::lane_admits` runs the router's own pre-checkout gates (the same
                // functions, not a copy) over the enlarged target, off a per-folder cached
                // container parse, so the answer costs arithmetic rather than a file read.
                //
                // WHAT IT CANNOT ANSWER, stated because it is a real residual: the BUSY
                // decline. Whether all three decoder sessions are out is a fact about the
                // instant the decode starts, and no pre-check can know it in advance — that
                // file pays the enlarged WIC ask. It is bounded (the cap keeps concurrency at
                // 4) and it is visible: the `busy` decline note names it, and the
                // `decode-stats fast HEIC/wic` row counts it.
                //
                // ── v0.8.173 (H1): …AND IS THE ARM STILL STANDING? ──────────────────────
                //
                // `heic_one_decode_live` is the lever AND the session latch, read HERE
                // rather than captured at this thread's spawn — a latch eighteen workers
                // each copied once at boot would reach none of them. See the hand-off below
                // for what sets it.
                let one_decode = if support::heic_one_decode_live() && shot.kind == SrcKind::Heic
                {
                    support::hw_one_decode_want(
                        support::heic_fast_accelerated(),
                        ctx.raw_mode.load(Ordering::Relaxed),
                        dim,
                        ctx.detail_dim.load(Ordering::Relaxed),
                        ctx.adapt_max,
                    )
                    .filter(|&t| {
                        shot.jpg.as_deref().is_some_and(|p| hwheic::lane_admits(p, Some(t)))
                    })
                } else {
                    None
                };
                // v0.8.173 (H5): the develop-config token AS OF THIS DECODE'S ADMISSION.
                // §4 (G1) said "stamp the epoch AT DEPOSIT", and that wording was the
                // residual it did not close: a master admitted under res-limit N and landing
                // after a bump would be stamped with the NEW token at the drain and served
                // above the limit the user had just set. Read here, beside `dim` and `sup`
                // and for the same reason — the frame is stamped with what was live when it
                // was decoded, never with what is live when it arrives. `Acquire` pairs with
                // the movers' `Release` bump, which is ordered after their dim store.
                let epoch_at_decode = ctx.det_epoch.load(Ordering::Acquire);
                // v0.8.99 (H2a): time the browse-lane decode. Aggregated per (tier, format)
                // and reported on a 32-decode cadence — never per decode, which at 18
                // workers would be a log flood, not an instrument.
                // v0.8.173 (H8): started BELOW the routing gate, so the comment at
                // `note_decode` ("brackets the decode and nothing else") is true rather than
                // aspirational. `lane_admits` costs a cached container parse on the first
                // file of a folder and arithmetic thereafter — small, but it is a GATE, and
                // folding it into a decode median would make the one-decode arm look slower
                // than the two-decode shape it replaces by exactly the cost of asking.
                let t_dec = Instant::now();
                // v0.8.101 (S2): `Lane::Fast` — WIC decode-at-scale is welcome here (HEIC
                // only; every other format dispatches exactly as before), the embedded
                // preview is NOT: that door is `Lane::Thumb`'s alone and this call cannot
                // open it.
                //
                // v0.8.170: on the one-decode arm the ask is the FULL-RES target and the
                // sampling mode is SUPERSAMPLE — which is not this tier's live `sup` but
                // the DETAIL tier's own ask shape (`browse_frame_rgba(shot, ddim, true,
                // Lane::Native)`), because the frame being asked for here is the full-res
                // one. The scrub frame is reduced from it below, at the live tier, so
                // `sup` still decides what the FAST tier banks — it just no longer decides
                // what the decoder is asked for.
                let mut main_input = None;
                let mut rendition = camera_view::Rendition::Main;
                let mut sampling = sup;
                let camera_request = ctx.camera.as_ref().and_then(|worker| {
                    let (generation, place) = ticket.destination(g, idx)?;
                    let hover = ctx.hover_ask.load(Ordering::Relaxed) == place as i64;
                    Some((worker, generation, place, worker.ask(generation,place,shot,hover)?))
                });
                if let Some((worker, camera_gen, place, (policy, probe, rest_sharp))) = camera_request {
                    if probe {
                        let busy = Cell::new(false);
                        let read = match worker.sources.camera_or_main(shot, policy.allowance, &busy, &mut main_input) {
                            Ok(read) => read,
                            Err(error) => {
                                // A memory refusal can be retried like a busy camera budget. A changed file
                                // is not a missing camera picture either. End this request before the main decode.
                                if error == falcon_decode::DecodeError::Oom { worker.miss(g, idx, true); }
                                return false;
                            }
                        };
                        if let Some(read) = read {
                            let shared_thumb::CameraPicture { frame: picture, orientation, source, thumbnail, room } = read;
                            let base = falcon_decode::orientation_to_turns(orientation);
                            let (w, h) = (picture.w, picture.h);
                            if let Some((gen,at)) = ticket.destination(camera_gen,place) {
                                worker.found(gen, at, source, w.max(h), base);
                            }
                            let rendition = policy.camera_kind(place, source, w.max(h), base);
                            let (blur, bw, bh) = support::fast_blur_mip(&picture.rgba, w, h, shot_id, picture.gamut,
                                &ctx.frost_map, ctx.frost_thumb.load(Ordering::Relaxed), &ctx.frost_misses,
                                ctx.async_blur.load(Ordering::Relaxed));
                            ctx.fast_decodes.fetch_add(1, Ordering::Relaxed);
                            return ctx.tx.send(Decoded { ticket: ticket.clone(), id: idx, gen: g, rgba: picture.rgba, w, h, blur, bw, bh,
                                gamut: picture.gamut, dim, sup, base, derived: false, managed: false,
                                l2: support::L2Deposit::Browse { rendition, _handoff: Some((room, thumbnail)) } }).is_ok();
                        }
                        if let Some((gen,at)) = ticket.destination(camera_gen,place) {
                            worker.miss(gen, at, busy.get());
                        }
                        // With no thumbnail the hover asks only for a possible first picture.
                        // A miss returns the card to its ordinary thumbnail-then-browsing path.
                        if local_only && worker.only_probing_hover(camera_gen, place) { return false; }
                    }
                    (sampling, rendition) = policy.sampling(rest_sharp, sup);
                }
                let ask = one_decode.map_or((dim, sampling), |t| (t, true));
                // ── v0.8.171 (HEIC SPEED PRIORITY): ARM THIS THREAD'S SIGNAL ────────────
                //
                // The predicate is the EXACT test this worker already ran before the decode
                // (`stale`, above) — the same `cur_atomic`, the same `hover_ask`, and since
                // the 2026-09-07 fix the same FUNCTION rather than the same hand-copied
                // arithmetic, which is what keeps the two sites from drifting apart (the row
                // is `main_calls_the_one_staleness_predicate_at_both_worker_sites`). That
                // check can change after decoding starts if the selection moves too far,
                // the pointer leaves a hover request, or a landing revokes the worker's
                // claim. A claim that moves with the photo still uses the live position
                // from `worker_view`. The guard disarms on drop, including through a panic.
                let _watch = hwheic::watch_supersession(Box::new({
                    let cur = ctx.cur_atomic.clone();
                    let hover_ask = ctx.hover_ask.clone();
                    let shots = ctx.shots.clone();
                    let ticket = ticket.clone();
                    move || {
                        let hover = hover_ask.load(Ordering::Relaxed);
                        // A5: the same two answers as the pre-decode test above, in the same order.
                        let Some((gen_at_pop, idx,cur)) = ticket.worker_view(&shots,&cur,gen_at_pop,idx) else { return true };
                        let stale = support::fast_job_stale(idx, cur, hover);
                        review_pin::far_job(stale, idx, cur, hover, gen_at_pop)
                    }
                }));
                drop(checks);
                let priority = work_room::Priority::frame(here == cur, !local_only || here as i64 == ctx.hover_ask.load(Ordering::Relaxed));
                let long = falcon_decode::fast_decode_target(ask.0, ask.1);
                let mut job = saved.filter(|p| p.plan.matches(shot, long)).unwrap_or_else(|| {
                    let pump = Arc::downgrade(&ctx.pump);
                    let wake = Arc::new(move || if let Some(pump) = pump.upgrade() {
                        drop(pump.0.lock().unwrap_or_else(|e| e.into_inner()));
                        pump.1.notify_all();
                    });
                    let target = falcon_decode::admission::Target::picture(long,false);
                    let plan = work_room::Plan::with_input(shot,target,main_input);
                    let request = work_room::Request::new(pool,plan.cost,priority,Arc::default(),Some(wake));
                    work_room::Pending::priced(request, plan)
                });
                job.request.set_priority(priority);
                let first_cap = ctx.camera.as_ref().and_then(|worker| {
                    let (gen, at) = ticket.destination(g, idx)?;
                    worker.first_cap(gen, at, shot)
                }).filter(|&cap| {
                    matches!(shot.sniffed.unwrap_or(shot.kind), SrcKind::Jpeg | SrcKind::Tiff | SrcKind::Png | SrcKind::Jxl)
                        && !job.request.has_output() && job.plan.source_long.is_none_or(|side| side > cap)
                        && !(shot.has_raw && ctx.raw_mode.load(Ordering::Relaxed))
                });
                let mut jxl_gamut = None;
                let offer = |source, picture: falcon_decode::roll_thumb::Frame| {
                    if ticket.destination(g, idx).is_none() { return; }
                    if shot.sniffed.unwrap_or(shot.kind) == SrcKind::Jxl {
                        jxl_gamut = Some(picture.gamut);
                    }
                    let (w, h) = (picture.w, picture.h);
                    let bytes = 2 * picture.rgba.len() as u64 + 8 * u64::from(BLUR_DIM).pow(2);
                    let budget = thumb_budget::shared_ref();
                    let units = bytes.div_ceil(8);
                    let room = if priority == work_room::Priority::Ahead {
                        budget.try_rest(units)
                    } else {
                        budget.try_on_screen(units)
                    };
                    let Some(room) = room else { return };
                    let base = cached_base_jpg(&ctx.orient_cache, idx, g, shot);
                    let (blur, bw, bh) = support::fast_blur_mip(&picture.rgba, w, h, shot_id, picture.gamut,
                        &ctx.frost_map, ctx.frost_thumb.load(Ordering::Relaxed), &ctx.frost_misses,
                        ctx.async_blur.load(Ordering::Relaxed));
                    let rendition = camera_view::Rendition::Rough { source };
                    // The proper reply owns the pump receipt. Never block its
                    // decode waiting for room to send an intermediate frame.
                    let _ = ctx.tx.try_send(Decoded { ticket: ticket.clone(), id: idx, gen: g,
                        rgba: picture.rgba, w, h, blur, bw, bh, gamut: picture.gamut, dim, sup, base,
                        derived: false, managed: false,
                        l2: support::L2Deposit::Browse { rendition, _handoff: Some((room, None)) } });
                };
                if !job.request.try_start(width) {
                    // A sharp or Library worker can already own the shared
                    // TIFF pass. The short read can finish before we park.
                    if let Some(cap) = first_cap.filter(|_| job.request.sharing_bands()) {
                        job.request.follow_visible(&ticket, priority);
                        job.run(|| falcon_decode::first_picture::while_sharing(shot, long, cap, offer));
                        if job.request.stop().load(Ordering::Acquire) { return false; }
                    }
                    deferred = Some((job, demand));
                    return false;
                }
                // Only main-picture work measures JPEG pressure. Camera hits and memory
                // deferrals returned above. Never wait for a permit with working room held.
                let mut jpeg = None;
                if let Some((worker, gen, place, _)) = camera_request {
                    let explicit = support::fast_frame_exempt(place,
                        !local_only || place == ctx.cur_atomic.load(Ordering::Relaxed),
                        ctx.hover_ask.load(Ordering::Relaxed));
                    let Some(start) = worker.start_main(gen, width, explicit, place, &job.request.stop()) else {
                        return false;
                    };
                    jpeg = Some(start);
                }
                let decoded = if let Some(cap) = first_cap {
                    job.request.follow_visible(&ticket, priority);
                    job.run(|| falcon_decode::first_picture::browse(shot, ask.0, ask.1, cap, offer))
                } else {
                    job.request.follow(&ticket, priority);
                    job.run(|| browse_frame_or_superseded(shot, ask.0, ask.1, Lane::Fast))
                };
                if job.request.stop().load(Ordering::Acquire) { return false; }
                if let Some(start) = jpeg {
                    start.finish(matches!(decoded, Ok(Some(_))));
                }
                drop(job);
                if let Ok(None) = decoded {
                    // ABORTED mid-grid. The obligation here is short and it is all
                    // negative: send no frame, latch NO failure (nothing is wrong with this
                    // file), and let the id go back to being wanted. `inflight` is cleared
                    // by the `!matches!(res, Ok(true))` arm below, exactly as it is for the
                    // stale-skip — which is the same class of non-event.
                    return false;
                }
                if let Ok(Some(f)) = decoded {
                    #[cfg(test)]
                    crate::folder_opening::round245_detail_decoded(shot.jpg.as_deref());
                    let route = f.route;
                    let (rgba, w, h) = (f.rgba, f.w, f.h);
                    // v0.8.114 (V3): the regime annotation is the MAX concurrency this
                    // decode SAW, not the count at its pop. Workers pop serially under the
                    // pump mutex, so one capful recorded 1, 2, 3, 4 while all four ran
                    // together — half of every saturated capful was filed as unloaded
                    // evidence and the relax quorum gated nothing at cap = 4. Re-read here,
                    // before this id is cleared, so it still counts itself. One uncontended
                    // lock per decode (a decode is milliseconds to seconds).
                    let regime_at_finish = ctx.pump
                        .0
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .costly_count();
                    // v0.8.148 (E5): the ROUTE rides into the stats bucket, so a field log's
                    // `decode-stats fast HEIC/hw` and `… HEIC/wic` rows are two answers
                    // about two engines rather than one median describing neither. A
                    // per-file decline to WIC is designed behaviour on this lane, so a real
                    // folder can produce both rows and a reader must be able to see it did.
                    // v0.8.172 (B-Y12): a ROUTED ask decoded at the FULL-RES target, not at
                    // the scrub want — same grid, bigger finish — so it is filed under its
                    // own key (`HEIC/hw-1dec`) rather than moving a median that a campaign
                    // reads as "what a scrub-tier hardware decode costs here". It is read
                    // HERE, above the hand-off below, so the sample can never absorb a wait
                    // on the derive worker — and since v0.8.173 (H8) `t_dec` STARTS below
                    // the routing gate, so "brackets the decode and nothing else" is a
                    // property of the code rather than a claim about it. v0.8.172 started it
                    // above `lane_admits`, which put a container-parse gate inside the
                    // median of the very arm that gate exists to serve.
                    note_decode(
                        "fast",
                        shot.kind,
                        route,
                        t_dec.elapsed().as_millis() as u32,
                        support::costly_regime_max(regime_at_pop, regime_at_finish),
                        one_decode.is_some(),
                        // v0.8.196 fix tail (skeptic A, O4): the generation this worker POPPED under —
                        // read once at the top of this fn, before the decode. The latency fold drops the
                        // sample when a swap has happened since; the cumulative `decode-stats` bucket is
                        // unaffected. (v1.0 MERGE: the trunk carried this on its inline pool worker; the
                        // body is `run_fast_job` on this tree, so the argument lands here.)
                        gen_at_pop,
                    );
                    ctx.fast_decodes.fetch_add(1, Ordering::Relaxed);
                    // The fast tier is ALWAYS the JPG (even in RAW mode), so the source gamut is
                    // the JPG's ICC gamut. Probed off the UI thread here (in the decode pool) so
                    // the tick never does file I/O to learn the colour space (CM-1.1).
                    let post = falcon_decode::stage_timing::begin(falcon_decode::stage_timing::Part::Post);
                    // A rough JPEG XL picture already resolved this same source profile.
                    let Ok(gamut) = jxl_gamut.map_or_else(|| falcon_decode::try_shot_source_gamut(shot), Ok)
                        else { return false; };
                    // v0.8.0 (item a): the RAW EXIF base orientation of THE SOURCE THIS TIER
                    // DECODES — the finished JPG (or a RAW-only shot's embedded preview, which
                    // inherits the RAW's tag). Read UNGATED (even when auto-orient is off) and
                    // cached, so a live auto flip re-composes without a re-decode; `compose` in
                    // the tick is now the SOLE auto gate. Worker-side (the file is already open
                    // here; never scan-time, never the UI thread). Mirrored variants log once.
                    // F2b: cached per (gen, idx) so re-decodes + the other tiers skip the read.
                    let base = cached_base_jpg(&ctx.orient_cache, idx, g, shot);
                    // B1 (v0.7.6): make the frosted-glass blur mip HERE, in the parallel pool,
                    // so the serial upload thread stays staging-only — the maximized-4K fix.
                    // OFF → empty; the upload thread then downscales per-frame (the old W2 path).
                    // GENERAL RULE (pool_bakeoff 2026-07-10): any per-frame FULL-FRAME read in
                    // the pool costs ~1.7× its single-thread share — DRAM-amplified under 16-way
                    // contention. So `downscale_rgba` here (a whole-frame read) is ~12% of one
                    // decode single-thread but ~20% at the pool.
                    // A3 (§61, frost-from-thumb): when `frost_thumb` is on (default), try the
                    // shared thumb-derived mip FIRST — a hit clones the 160 px mip (~100 KB) and
                    // SKIPS that whole-frame read entirely. A miss (cold start, or the thumb for
                    // this shot hasn't decoded yet) bumps `fmiss` and builds from the frame, so
                    // cold-start stays correct. The mip is a BLUR SOURCE only (never shown
                    // sharp), so the thumb's lower source fidelity is masked by the frost (§57).
                    // v0.8.106 (Round-A final check): a parked mip counts as a hit only when
                    // its SOURCE DESCRIPTION matches this frame's. The thumb tier may have
                    // served a HEIC through the embedded-preview door, whose `colr` can
                    // differ from the master's (W5); those bytes are a different colour
                    // space from the frame this backdrop sits behind, and the compositor has
                    // one gamut per shot to convert with. A mismatch is therefore a MISS —
                    // the frame's own downscale is right by construction — and it is counted
                    // as one, since the pool pays the same whole-frame read a cold miss does.
                    // v0.8.115: the block is now `support::fast_blur_mip`, shared verbatim
                    // with the derive worker so the two producers of a fast-tier frame
                    // cannot ship differently-sourced blurs.
                    //
                    // ── v0.8.170 + v0.8.172 (G4): THE ONE-DECODE ARM'S OTHER HALF ──────
                    //
                    // What came back is the FULL-RES frame, and this worker's job with it is
                    // finished. It hands the master to the DERIVE WORKER — the v0.8.115
                    // thread that has produced the detail tier's scrub frames since the
                    // costly posture shipped — and that thread runs the reduction, wraps the
                    // master for the RAM L2, and sends the pair on.
                    //
                    // WHY IT IS NOT DONE HERE, which is what v0.8.170 did. Two measured
                    // rules, both this codebase's own. (a) The pool's whole-frame rule,
                    // quoted twenty lines above: a per-frame full-frame read costs ~1.7× its
                    // single-thread share under 16-way contention — and the reduction is one
                    // whole-frame read and the `Vec`→`Arc` is another, on eighteen workers.
                    // (b) The in-flight one: a `Decoded` carrying BOTH frames is 33.9 MB
                    // instead of 14.2, across a 16-deep channel, a drain buffer and eighteen
                    // workers — +500-800 MB of peak on a flood, on the weak boxes this round
                    // is aimed at. Serialising the pair behind one thread is the
                    // backpressure that fixes both, and it is free here because the engine
                    // cannot produce masters faster than one thread can reduce them (three
                    // D3D11VA sessions at 330-1100 ms is ≤ ~12/s against a ~30-60 ms
                    // reduction's 16-33/s).
                    //
                    // AND THE SEND BLOCKS, DELIBERATELY, where the detail tier's `try_send`
                    // does not. A refused hand-off is not the same event on the two
                    // producers. For the detail tier it is a SKIPPED derive: the master is
                    // that tier's own, it publishes and caches it regardless, and the shot
                    // merely goes without a banked scrub copy. Here the master is the ONLY
                    // product of an engine decode that has just cost 330-1100 ms; dropping
                    // it would clear the pump marks, return the id to `wanted`, and buy a
                    // SECOND decode of a picture already in hand — the self-feeding churn
                    // v0.3.56 exists to prevent, aimed at the one resource this round is
                    // about. So it waits, bounded by the derive worker's own cycle, having
                    // already released its decoder session inside the decode.
                    //
                    // The channel's capacity does NOT move for this: at 0 (a rendezvous) at
                    // most one master is alive PER PRODUCER THREAD, which is the invariant
                    // the DETAIL tier's ~186 MB copies made necessary and which any capacity
                    // > 0 would multiply.
                    //
                    // v0.8.173 (H9 c) — AND THE NUMBER OF PRODUCERS IS THE LANE CAP, SAID
                    // OUT LOUD. This pool has eighteen workers, so "one per producer" is a
                    // bound on the channel and not on the peak. What bounds the peak is the
                    // HEIC lane cap: `admit_costly_prefetch` admits at most `cap_eff`
                    // speculative HEIC decodes plus the exempt displayed shot, so at cap 4
                    // (the v0.8.171 default) at most FIVE ~19.7 MB masters are alive at once
                    // — ~99 MB. At an EXPLICIT Uncapped there is no such bound: all eighteen
                    // workers may hold one, ~355 MB, which is the honest number and the
                    // reason the cap's default moved.
                    if let Some(t) = one_decode {
                        let job = support::DeriveJob {
                            ticket: ticket.clone(), id: idx,
                            shot: shot_id,
                            gen: g,
                            rgba, // moved: this worker owns it and nothing else will read it
                            w,
                            h,
                            dim: f.source.cache_dim(dim),
                            sup,
                            gamut,
                            // The pool never colour-manages, on any lane: these are the
                            // file's own pixels and the upload's CM pass is the right
                            // answer for them (v0.8.168 F1's question does not arise).
                            managed: false,
                            base,
                            src: support::DeriveSource::OneDecode {
                                dim: f.source.cache_dim(t),
                                // v0.8.173 (H5): the token this decode was ADMITTED under,
                                // riding to the deposit so the entry says what it was
                                // developed for rather than what happened to be live when
                                // it landed.
                                epoch: epoch_at_decode,
                            },
                        };
                        // `Sent` ⇒ a frame WILL be sent for this id (the derive worker
                        // settles the pump marks itself on any path where it is not), so
                        // this counts as SENT and the drain clears them.
                        //
                        // v0.8.173 (H1): the other answer is "the derive thread is gone",
                        // and it is not a shutdown detail — it is the arm's producer being
                        // dead, which v0.8.172 answered by returning the id to `wanted` for
                        // eighteen workers to re-decode AT THE ENLARGED TARGET forever,
                        // silently. `hand_off_master` latches the arm off for the session
                        // and hands back the one line that says so; the two-decode shape
                        // takes over from the next job, on this worker and every other.
                        drop(post);
                        let sent = falcon_decode::stage_timing::during(falcon_decode::stage_timing::Part::Handoff, || {
                            support::hand_off_master(&ctx.derive_tx, job, idx, support::one_decode_latch())
                        });
                        match sent {
                            support::MasterHandOff::Sent => {
                                preview_timing::worker_sent(sup, support::decode_stats_tag("fast", shot.kind, route, true));
                                return true;
                            },
                            support::MasterHandOff::DeriveGone(line) => {
                                if let Some(line) = line {
                                    log_event(&line);
                                }
                                return false;
                            }
                        }
                    }
                    let (blur, bw, bh) = support::fast_blur_mip(
                        &rgba, w, h, shot_id, gamut, &ctx.frost_map,
                        ctx.frost_thumb.load(Ordering::Relaxed),
                        &ctx.frost_misses,
                        ctx.async_blur.load(Ordering::Relaxed),
                    );
                    // Stage 3: `dim` (the want bucket read at decode START, above) rides
                    // with the frame — the FastCache/L2 dim tag that keeps grow
                    // transitions honest (a pre-flip decode lands tagged old-bucket).
                    // §57 fix: `sup` (the fast tier, also read at decode START above) rides
                    // too — the drain rejects a lander whose tier no longer matches live
                    // state after a Sub/Super flip (both tiers share one `dim` bucket).
                    // v0.8.101 (S1 caveat): the bucket is now STAMPED BY THE FRAME'S SOURCE
                    // rather than copied from the want. `FrameSource::MainImage` returns
                    // `dim` unchanged — this line is byte-identical today, because
                    // `Lane::Fast` cannot produce anything else. It is the quarantine
                    // seam: the day a preview-sourced frame reaches this tier it is
                    // stamped `PREVIEW_CACHE_DIM`. v0.8.102 (F9): that stamp is now
                    // rejected at THREE places, which is what the claim needs — the tick
                    // drain drops the lander outright (so it never enters the fast cache
                    // and never deposits into L2), `dim_satisfies` refuses it as a want
                    // answer, and `L2Store::get` refuses to serve it. It therefore cannot
                    // be served as a scrub frame. Structural, not a rule someone has to
                    // remember. (Pre-v0.8.102 only the two READ guards existed, so the
                    // lander would still have been cached, presented and deposited.)
                    let dim = f.source.cache_dim(dim);
                    drop(post);
                    let handoff = falcon_decode::stage_timing::begin(falcon_decode::stage_timing::Part::Handoff);
                    let delivered = ctx.tx.send(Decoded {
                        ticket: ticket.clone(), id: idx, gen: g, rgba, w, h, blur, bw, bh, gamut, dim, sup, base,
                        derived: false, // v0.8.115: this one was popped and decoded
                        // v0.8.168 (F1): …and the pool NEVER colour-manages. `gamut` here
                        // is the file's own space, pre-transform, whatever lane produced
                        // the pixels — so the upload's CM pass is always the right answer
                        // for this frame and the bake-identity question does not arise.
                        managed: false,
                        // v0.8.170: the two-decode shape — this tier decoded its own frame,
                        // there is no full-res master to bank, and the resident it deposits
                        // is an ordinary scrub frame that the FULL-RES tier must never be
                        // served (v0.8.172 G1: `L2Deposit::Frame` is what says so).
                        l2: if rendition == camera_view::Rendition::Main { support::L2Deposit::Frame }
                            else { support::L2Deposit::Browse { rendition, _handoff: None } },
                    });
                    drop(handoff);
                    if delivered.is_ok() {
                        preview_timing::worker_sent(sup, support::decode_stats_tag("fast", shot.kind, route, false));
                    }
                    return true;
                } else {
                    // Decode failed (corrupt / unsupported HEVC codec) — latch it so the prefetch
                    // stops re-requesting this shot every tick (fast-tier retry-storm guard).
                    // N15 + F4 (§5 defect #7): key the latch by (gen, idx) — race-free BY
                    // CONSTRUCTION, exactly like thumb_failed. The old bare-idx insert was a
                    // check-then-insert TOCTOU: a worker preempted between this gen check and the
                    // insert could land it AFTER apply_scan's bump+clear, poisoning the NEW
                    // folder's same-index shot out of the fast tier for the session. With
                    // (gen, idx) a stale insert can't be read under the new gen (the read sites
                    // query (gen_now, i)); the gen check just avoids obviously-stale inserts, and
                    // apply_scan still clears so the set stays bounded across a long session.
                    if let Some((g,idx)) = failure_destination() {
                        // M4: one honest line per genuine fast-tier decode failure, WITH the
                        // filename (inside the latch guard → exactly once per (gen,idx); the
                        // latch then stops the 60 Hz re-request, so no per-frame spam).
                        if let Err(e) = &decoded {
                            if falcon_decode::is_oom(e) {
                                log_event(&format!("fast #{idx} memory refusal — {e:#}"));
                                ctx.fast_memory.lock().unwrap_or_else(|e| e.into_inner()).insert((g, idx));
                                return false;
                            }
                        }
                        log_event(&format!("fast #{idx} decode FAILED — {}", shot.name));
                        ctx.fast_failed.lock().unwrap_or_else(|e| e.into_inner()).insert((g, idx));
                    }
                }
            }
        }
        false
    }));
    if res.is_err() {
        // ── v0.8.157 (§2): THE PANIC ARM LATCHES, LIKE THE Err ARM AND LIKE THE DETAIL TIER ──
        //
        // THE MEASURED STORM (HEIC_E6_AUDIT_2026-08-05, close item 2): **487 attempts in
        // 26 s on one file.** The Err arm above has latched since N15/F4, and the DETAIL
        // tier's panic arm answers with the `w = 0` failure marker the tick turns into
        // `det_failed` ("exactly like a normal decode Err", its own comment says). This
        // worker's panic arm did neither: it logged, cleared `inflight`, and the id went
        // straight back into `wanted` on the next tick — permanently, because a file that
        // panics a codec panics it every time. Under the CHEAP posture eighteen workers
        // point that amplifier at a three-session hardware lane.
        //
        // WHY THE GEN GUARD IS THE SAME ONE. `(gen, idx)` is the house key for every failure
        // latch (`thumb_failed`, `fast_failed`, `roi.failed`) precisely because a bare index
        // is not an identity: a stale insert landing after a folder swap would poison the
        // NEW folder's same-index shot out of the fast tier for the session. `gen_at_pop`
        // was read before the decode and `generation` never decreases, so equality here
        // proves no swap straddled the panic and the id still means what it meant.
        //
        // L43 — WHAT UN-SETS IT. Exactly what un-sets the Err arm's latch, because it is
        // the SAME set, enumerated: (a) a FOLDER SWAP — `FastTier::on_folder_swap` clears
        // `failed` wholesale at `apply_scan`; (b) the EXPLICIT USER TAP — `on_retry_detail`
        // retains `failed` without this index, for any gen ("try this photo again");
        // (c) the CLOUD-PLACEHOLDER SWEEP — `step_cloud_retry` clears the latch for shots
        // tagged as un-hydrated OneDrive placeholders, so an offline file is not a permanent
        // dead end. Nothing else: no timer, no attempt budget, no automatic retry for an
        // ordinary local file. Deliberate — a codec panic is a property of the bytes, and
        // the two affordances above are the two causes that are not.
        //
        // The line is emitted from INSIDE the insert (`HashSet::insert` answers "this is
        // new"), so it is exactly once per (gen, idx) — the same discipline the Err arm's M4
        // line follows, and the reason a flood is one line rather than 487. It carries no
        // filename because the shot snapshot lives inside the unwound closure; the index is
        // the id every other lane's line names anyway.
        // v0.8.160 (Y10): both terms live in `support::latch_fast_panic`, which has the
        // differential rows this arm could never carry from inside a `catch_unwind`.
        let dest = failure_destination();
        let latched = dest.is_some_and(|(gen_at_pop,idx)| support::latch_fast_panic(
            &mut ctx.fast_failed.lock().unwrap_or_else(|e| e.into_inner()),
            ctx.generation.load(Ordering::Relaxed),
            gen_at_pop,
            idx,
        ));
        if latched {
            log_event(&format!(
                "fast #{idx} decode FAILED — the decoder panicked; recovered and latched"
            ));
        } else {
            log_event(&format!(
                "fast decode worker panicked on #{idx} — recovered, frame skipped"
            ));
        }
    }
    let sent = matches!(res, Ok(true));
    if !sent {
        let mut p = ctx.pump.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_,idx)) = ticket.destination(gen_at_pop,idx) {
            p.inflight.remove(&idx);
            let capped = p.costly_inflight.remove(&idx);
            if let Some(job) = deferred {
                p.deferred.insert(idx, job);
                if capped { p.costly_q.insert(idx); }
                if local_only { p.local_only_q.insert(idx); p.queue.push_back(idx); }
                else { p.queue.push_front(idx); }
                ctx.pump.1.notify_all();
            }
        } // v0.8.112 (R3): in lockstep with `inflight`, always
    }
    sent
}

/// A restricted worker may still take the photo on screen, either Compare photo, a jump or the
/// live hover request. A hover keeps its independent local-only cloud mark.
fn preview_position(p: &Pump, current: usize, hover: i64) -> Option<usize> {
    p.queue.iter().position(|&id| support::fast_frame_exempt(id,
        id == current || !p.local_only_q.contains(&id), hover))
}

/// A deferred job can be waiting on a price for a larger decode. Let a worker
/// re-price it after a resize or mode change, without file access under the queue lock.
#[derive(PartialEq, Eq)]
pub(crate) struct PreviewDemand {
    dim: u32,
    sup: bool,
    detail: u32,
    raw: bool,
    camera: Option<(bool, bool)>,
}

impl FastWorkerCtx {
    fn preview_demand(&self, idx: usize) -> PreviewDemand {
        PreviewDemand {
            dim: self.scrub_dim_atomic.load(Ordering::Relaxed),
            sup: self.fast_super.load(Ordering::Relaxed),
            detail: self.detail_dim.load(Ordering::Relaxed),
            raw: self.raw_mode.load(Ordering::Relaxed),
            camera: self.camera.as_ref().map(|w| w.sampling_state(idx)),
        }
    }

    fn preview_position(&self, p: &Pump, restricted: bool, width: usize) -> Option<usize> {
        let current = self.cur_atomic.load(Ordering::Relaxed);
        let hover = self.hover_ask.load(Ordering::Relaxed);
        if p.deferred.is_empty() {
            if !restricted { return (!p.queue.is_empty()).then_some(0); }
            return preview_position(p,current,hover);
        }
        p.queue.iter().position(|&id| {
            let explicit = support::fast_frame_exempt(id, id == current || !p.local_only_q.contains(&id), hover);
            (!restricted || explicit) && p.deferred.get(&id).is_none_or(|(j, demand)| {
                j.request.set_priority(work_room::Priority::frame(id == current, explicit));
                j.request.ready(width) || *demand != self.preview_demand(id)
            })
        })
    }
}
/// The FIXED fast pool — the pre-v0.9.23 construction verbatim (count, log line, blocking
/// condvar dequeue, per-job body). Windows/Linux always; macOS only under the classic hatch.
fn spawn_fixed_fast_pool(nworkers: usize, pool18: bool, ctx: &FastWorkerCtx) {
    log_event(&format!(
        "decode pool: {nworkers} workers (pool18 {})",
        if pool18 { "on" } else { "off" }
    ));
    let moving_width = thumb_width::shipped(thumb_cores());
    for slot in 0..nworkers {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // 2026-10-25 (round 3 step a): this worker's place in the priority registry, with a
            // pool of one thread only it uses (`prep_priority`; one is enough: a preview-size JPEG
            // decode gains little from more, measured in the round's `fix/lane_bench`).
            let mut prep = prep_priority::PREP.worker(1);
            loop {
                let ((idx, regime_at_pop, local_only, ticket), popped) = {
                    let (m, cv) = &*ctx.pump;
                    let mut p = m.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        // v0.8.114 (V9): THE shared hand-off — the tick marked what the cap counts
                        // when it built this queue and `support::pump_pop_at` moves the mark from
                        // "queued" to "in flight". No format lookup here, so nothing can go stale
                        // against a swapped shot list; and being ONE function, the fixed pool, the
                        // elastic worker's `try_fast` and the test rig's `pop_all` all drive the same
                        // code — which is what makes the suite's stated falsifier bite on every shape.
                        let hands = hands_clock::now();
                        let restricted = hands.restricts_slot(slot, moving_width);
                        if let Some(hit) = ctx.preview_position(&p, restricted, nworkers).and_then(|pos| p.pop_request(pos)) {
                            let timing = preview_timing::dequeued(&mut p, hit.0);
                            break (hit, timing);
                        }
                        // Poison-tolerant like every lock: if another pool worker panicked while holding the
                        // Pump, a bare unwrap() here would abort THIS worker too, cascading the pool to death
                        // — the exact failure the per-worker catch_unwind + poison recovery exist to prevent.
                        p = if restricted && !p.queue.is_empty() { hands.wait(cv, p) }
                            else { cv.wait(p).unwrap_or_else(|e| e.into_inner()) };
                    }
                };
                // 2026-10-25 (round 3 step a): a preview nobody asked for decodes below normal
                // priority, its decoder's parallel work with it (`prep_priority`).
                prep.run(prep_priority::Job::Frame(idx), || {
                    preview_timing::at_worker(popped, || run_fast_in(&ctx, idx, regime_at_pop, local_only, ticket, falcon_decode::file_is_cloud_placeholder, (work_room::Pool::Fast,nworkers)))
                });
            }
        });
    }
}

/// How many ordinary thumbnail workers work at once now: the width the live speed setting gives (`thumb_width`).
#[cfg(test)]
fn thumb_pool_workers() -> usize {
    thumb_width::live()
}

pub(crate) fn thumb_cores() -> usize {
    #[cfg(test)]
    if std::env::var_os("FALCON_MEASURE45_EIGHT_THREADS").is_some() { return 8; }
    std::thread::available_parallelism().map_or(1, |n| n.get())
}


fn visible_thumb_width(cores: usize) -> usize {
    thumb_width::width(browse_limits::thumbnail_mode(), cores)
}

#[cfg(test)]
pub(crate) fn visible_thumb_workers() -> usize { visible_thumb_width(thumb_cores()).max(thumb_pool_workers()) }

/// Everything a thumbnail job needs — one clone per worker (the old thumb spawn's clone set).
#[derive(Clone)]
struct ThumbWorkerCtx {
    shots: Arc<Mutex<identity::LiveList>>,
    generation: Arc<AtomicU64>,
    sources: shared_thumb::Sources,
    thumb_res_tx: Sender<tick::ThumbDrop>,
    // v0.8.104 (Round-A C2): the live OUTPUT gamut, snapshotted per job on the worker — the
    // filmstrip + Selection grid are colour-managed now, exactly like every other photo surface.
    output_gamut: Arc<AtomicU32>,
    thumb_failed: Arc<Mutex<HashSet<(u64, usize)>>>, // v0.8.32 (§64): the (gen,idx) latch via Film
    frost_map: tick::FrostMap, // v0.8.32 (§64): park the 160 px frost mip via Film
    auto_orient: Arc<AtomicBool>, // v0.8.0: gates the per-thumb orientation read
    orient_cache: Arc<Mutex<OrientCache>>, // F2b: shared JPG-side base cache
    cloud_skipped: Arc<support::CloudNotes>, // the cloud-only round: the files found online-only, via Film
}

/// Direct entry point for headless worker tests.
#[cfg(test)]
fn run_thumb_job(ctx: &ThumbWorkerCtx, req: support::ThumbReq) {
    run_thumb_job_with(ctx, req, falcon_decode::file_is_cloud_placeholder);
}

/// [`run_thumb_job`] with the cloud probe passed in, so a test can stand in for a placeholder (no test
/// can make a real one — the `gif_rotate_verdict_with` precedent).
#[cfg(test)]
fn run_thumb_job_with(ctx: &ThumbWorkerCtx, req: support::ThumbReq, is_cloud: impl Fn(&std::path::Path) -> bool) {
    run_thumb_job_at(ctx, req, is_cloud, THUMB_DIM);
}

/// A budgeted job. Ordinary workers reserve memory and a decode slot together. The visible
/// lane already limits its own concurrency, so its jobs need only memory admission.
fn run_thumb_job_in(ctx: &ThumbWorkerCtx, req: support::ThumbReq, budget: &thumb_budget::PixelBudget,
    visibility: thumb_budget::Visibility, seats: Option<&thumb_width::Seats>, attempt: work_room::Attempt) {
    let dispatched = attempt.tile.clone();
    let single = (attempt.width == 1).then(|| attempt.wake.clone());
    run_thumb_job_gated(ctx, req, falcon_decode::file_is_cloud_placeholder, THUMB_DIM, Some((budget, visibility, seats, attempt)));
    dispatched.dispatched.store(false, Ordering::Release);
    if let Some(wake) = single { wake(); }
}

// The headless comparison can feed the same pixel demand to both views.
#[cfg(test)]
fn run_thumb_job_at(ctx: &ThumbWorkerCtx, req: support::ThumbReq, is_cloud: impl Fn(&std::path::Path) -> bool, pixels: u32) {
    run_thumb_job_gated(ctx, req, is_cloud, pixels, None);
}

fn thumb_foreground(explicit: bool) -> Option<read_scheduler::ForegroundRead> {
    explicit.then(read_scheduler::ForegroundRead::start)
}

fn run_thumb_job_gated(ctx: &ThumbWorkerCtx, req: support::ThumbReq, is_cloud: impl Fn(&std::path::Path) -> bool, pixels: u32,
                       budget: Option<(&thumb_budget::PixelBudget, thumb_budget::Visibility, Option<&thumb_width::Seats>, work_room::Attempt)>) {
    let support::ThumbReq { idx, gen: req_gen, delta, explicit, .. } = req;
    let _foreground = thumb_foreground(explicit);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // The photo's id is read in the same lock as the list and the generation (see the fast worker).
        let (snap, shot_id, g) = {
            let s = ctx.shots.lock().unwrap_or_else(|e| e.into_inner());
            (s.clone(), s.index().id_at(idx), ctx.generation.load(Ordering::Relaxed))
        };
        if g != req_gen {
            return; // folder swapped since the request — apply_scan cleared thumb_pending
        }
        if let Some(shot) = snap.get(idx) {
            // 2026-10-27 (round 2b, owner: "do the check") → 2026-10-28 (the cloud-only round, owner:
            // "stop the downloads") — A THUMBNAIL NEVER READS A FILE THAT IS ONLY IN THE CLOUD,
            // whatever asked for it: a tile on screen, the backdrop or the whole folder. Reading one
            // downloads it, and only viewing a photo may (the stage's own decode). So every job asks
            // the metadata of the ONE file a thumbnail reads (`support::read_file`: the JPEG of a
            // pair, so a pair whose RAW alone is in the cloud still gets its picture) just before the
            // read and, for an online-only file, answers with an empty marker (the pending slot frees)
            // WITHOUT the failure latch, and notes it (`Film::cloud_skipped`) BEFORE the marker, so
            // the rebuild the marker triggers already draws the cloud mark and asks no more. Here on
            // the worker, not in the tick, so a stalled network share can never hold up the window.
            // The current photo's tile is not exempt (queued jobs outlive `c` during a scrub): it
            // turns into the picture when the photo lands (`cloud_sweep::step_cloud_landed_with`).
            //
            // FALSIFIER (L28): drop this check and `every_thumbnail_job_skips_a_file_only_in_the_cloud`
            // reddens with the decode attempted and the failure latched.
            let skip_cloud = || {
                let Some((file, _)) = support::read_file(shot, support::ReadTier::Thumb).filter(|(_, p)| is_cloud(p)) else {
                    return false;
                };
                if support::note_cloud(&ctx.cloud_skipped, &ctx.generation, g, idx, file) {
                    log_event(&format!(
                        "thumbnails: #{idx} is only in the cloud — shown as a cloud, not downloaded (any more this folder are noted without a line)"
                    ));
                }
                let _ = ctx.thumb_res_tx.send((idx, g, Vec::new().into(), 0, 0, 0, 0, 0));
                true
            };
            if skip_cloud() { return; }
            // A live shared base needs no header read, grant or new source pass.
            let cached = (budget.is_some() && pixels == THUMB_DIM).then(|| ctx.sources.try_cached(shot)).flatten();
            let mut grant = None;
            let mut owner = None;
            let mut room = None;
            let mut _work = None;
            if let Some((budget, visibility, seats, attempt)) = budget.filter(|_| cached.is_none()) {
                let work_room::Attempt { tile, pool, wake, width, defer } = attempt;
                if tile.stop.load(Ordering::Acquire) { return; }
                if shot.has_jpg && matches!(shot.sniffed.unwrap_or(shot.kind), SrcKind::Jpeg | SrcKind::Tiff) {
                    let priority = work_room::Priority::tile(visibility.visible());
                    let saved = tile.pending.lock().unwrap_or_else(|e| e.into_inner()).take();
                    let job = if let Some(job) = saved.filter(|j| j.plan.current()) {
                        job.for_pool(pool, wake)
                    } else {
                        work_room::Pending::local(shot, falcon_decode::admission::Target::thumbnail(pixels),
                            pool, priority, tile.stop.clone(), Some(wake))
                    };
                    job.request.set_priority(priority);
                    if let Some(path) = shot.jpg.as_deref() { job.request.thumbnail(path); }
                    tile.width.store(width, Ordering::Relaxed);
                    let admitted = job.request.try_start(width);
                    if job.request.heavy() { ctx.sources.expensive(req, &tile); }
                    if !admitted {
                        *tile.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
                        defer(tile);
                        return;
                    }
                    grant = Some(job);
                    _work = seats.and_then(|s| s.try_work_for(visibility.visible()));
                    if seats.is_some() && _work.is_none() {
                        // A shared result has already been paid for. Keep it in
                        // the queue if the seat changed during this dispatch.
                        if grant.as_ref().is_some_and(|j| j.request.has_output()) {
                            *tile.pending.lock().unwrap_or_else(|e| e.into_inner()) = grant.take();
                        }
                        drop(grant);
                        defer(tile);
                        return;
                    }
                } else {
                    // Other whole-image routes keep their existing decoder-specific budget.
                    let (permit, work) = budget.admit_photo(shot, visibility, seats);
                    room = Some(permit);
                    _work = work;
                }
                if ctx.generation.load(Ordering::Relaxed) != g || tile.stop.load(Ordering::Acquire) || skip_cloud() { return; }
                tile.running_heavy.store(grant.as_ref().is_some_and(|j| j.request.heavy()), Ordering::Release);
                owner = Some((tile, defer));
            }
            let t_dec = Instant::now();
            let read = || cached.map_or_else(|| ctx.sources.get(shot, pixels), Ok);
            let read = if let Some(job) = &mut grant { job.run(read) } else { read() };
            drop((room,grant));
            if let Some((tile,defer)) = owner {
                tile.running_heavy.store(false, Ordering::Release);
                if tile.retired.load(Ordering::Acquire) { return; }
                if tile.stop.swap(false, Ordering::AcqRel) && read.is_err() {
                    defer(tile);
                    return;
                }
            }
            match read {
                Ok(photo) => {
                    note_decode("thumb", shot.kind, photo.route, t_dec.elapsed().as_millis() as u32,
                        0, false, req_gen);
                    // The fast tier needs unrotated source-colour pixels for its frost mip.
                    let raw = &photo.pixels;
                    if let Some(shot_id) = shot_id {
                        let (mip, w, h) = falcon_decode::downscale_frost_rgba(
                            raw.as_bytes(), raw.width(), raw.height(), BLUR_DIM);
                        tick::park_frost_mip(&ctx.frost_map, || ctx.generation.load(Ordering::Relaxed) == g,
                            shot_id, (mip.into(), w, h, photo.gamut));
                    }
                    let og = ctx.output_gamut.load(Ordering::Relaxed) as i32;
                    let cm = support::cm_bake_key_of(og, falcon_color::custom_profile_gen());
                    let base = support::cached_base_from(&ctx.orient_cache, idx, g, ||
                        photo.orientation.or_else(|| falcon_decode::roll_thumb::local_base_orientation(shot)));
                    let applied = compose_turns(ctx.auto_orient.load(Ordering::Relaxed), base, delta);
                    let display = shared_thumb::Display::new(photo, Gamut::from_i32(og), applied);
                    let (w, h) = (display.pixels.width(), display.pixels.height());
                    let _ = ctx.thumb_res_tx.send((idx, g, tick::ThumbPixels::Shared(display), w, h, base, applied, cm));
                }
                Err(e) if falcon_decode::is_oom(&e) => {
                    // Release the pending slot without marking the file unreadable for this folder.
                    let _ = ctx.thumb_res_tx.send((idx, g, Vec::new().into(), 0, 0, 0, 0, 0));
                }
                Err(e) => {
                    // ALWAYS answer — an empty marker clears `thumb_pending` on the UI
                    // side. The old silent drop left the index pending forever, so ONE
                    // transient failure (AV/OneDrive file lock, odd TIFF variant) made
                    // that tile permanently black. The (gen, idx) latch keeps the strip
                    // from retry-storming a file that always fails.
                    // M4: one honest line per thumbnail decode failure, WITH the filename
                    // (the latch below stops the retry storm → not a per-frame line).
                    log_event(&format!("thumbnail #{idx} decode FAILED — {} ({e})", shot.name));
                    ctx.thumb_failed
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert((g, idx));
                    let _ = ctx.thumb_res_tx.send((idx, g, Vec::new().into(), 0, 0, 0, 0, 0));
                }
            }
        }
    }));
    if res.is_err() {
        log_event(&format!("thumbnail worker panicked on #{idx} — recovered, skipped"));
        // Same always-answer rule for the panic path (a codec panic on a crafted file):
        // clear the pending slot + latch, or the tile is stuck black forever.
        ctx.thumb_failed.lock().unwrap_or_else(|e| e.into_inner()).insert((req_gen, idx));
        let _ = ctx.thumb_res_tx.send((idx, req_gen, Vec::new().into(), 0, 0, 0, 0, 0));
    }
}

/// Fixed-pool platforms use the two priority lanes for every dequeue. The ordinary workers work
/// at the width the speed setting gives (`thumb_width`), work ahead of the person below normal
/// priority; an on-screen finished picture of any format goes to the on-screen lane
/// (`visible_lane::takes`), which runs as many at once as that width at normal priority.
/// JPEG and TIFF share working room with the other tiers. Whole rasters retain their pixel budget.
fn spawn_fixed_thumb_pool(requests: Receiver<support::ThumbReq>, ctx: &ThumbWorkerCtx) {
    spawn_fixed_thumb_pool_with(requests, ctx, thumb_budget::shared(), thumb_cores(), &thumb_width::SEATS);
}

fn spawn_fixed_thumb_pool_with(requests: Receiver<support::ThumbReq>, ctx: &ThumbWorkerCtx,
    budget: Arc<thumb_budget::PixelBudget>, cores: usize, seats: &'static thumb_width::Seats) {
    // As many threads as the widest setting can use; the seats let the live width of them work.
    let threads = cores.min(THUMB_PENDING_MAX);
    // Create these threads only when an on-screen picture needs them. At most the width of jobs
    // are queued or running there, and a job waiting for a slot is handed back the moment the
    // person moves (`visible_lane::place`).
    // PLAIN threads (`visible_lane`), never a rayon pool: a thumbnail job holds its photo's lock across a decode that
    // waits on rayon, and a rayon worker that waits runs the next thumbnail job on the same stack (the Library's
    // tiles that never arrived, 26 November 2026; the lane's header).
    let extra = Arc::new(std::sync::OnceLock::<Option<visible_lane::Lane>>::new());
    log_event(&format!(
        "thumbnail pool: ordinary workers and on-screen pictures follow the speed setting ({} now, at most {threads}); PNG decodes share 1/8 of available RAM (shared ceiling {} MB)",
        thumb_width::live(), budget.cap() * 8 / 1_000_000
    ));
    let queue = fixed_thumb_queue::FixedQueue::start(requests);
    for worker in 0..=threads {
        // The extra worker takes visible jobs only. Background decodes can occupy every seat
        // without cutting off access to the visible lane. Jobs routed back during a gesture
        // still acquire an ordinary work slot before they start.
        let visible_only = worker == threads;
        let ctx = ctx.clone();
        let queue = queue.clone();
        let extra = extra.clone();
        let budget = budget.clone();
        std::thread::spawn(move || {
            // Only ordinary workers run low-priority jobs and need private rayon helpers.
            let mut prep = (!visible_only).then(|| prep_priority::PREP.worker(1));
            loop {
                let seat = (!visible_only).then(|| seats.sit());
                let Some((job, visibility, tile)) = queue.take(prep.as_ref(), thumb_width::shipped(cores)) else { break };
                let attempt = |pool, width| {
                    let back = queue.clone();
                    work_room::Attempt { tile:tile.clone(), wake:queue.wake(), pool, width,
                        defer:Box::new(move |tile| back.defer(job,tile)) }
                };
                // 2026-10-25 (round 3 step a): only a thumbnail not on screen decodes below normal,
                // until its tile comes on screen (`folder_grid::feed_visible_thumb`).
                let ask = prep_priority::Job::Thumb { idx: job.idx, gen: job.gen, delta: job.delta, on_screen: job.explicit };
                let (explicit, idx) = (job.explicit, job.idx);
                // While the person moves the photo view, as before the PNG round; at rest, this round's lane
                // (`visible_lane::route`, `visible_lane::place`, `thumb_width::set_moving`).
                let route_now = |moving: bool| {
                    ctx.shots.lock().unwrap_or_else(|e| e.into_inner()).get(idx)
                        .map_or(visible_lane::Route::Worker, |s| visible_lane::route(moving, true, s))
                };
                if explicit && route_now(thumb_width::moving()) != visible_lane::Route::Worker {
                    let lane = extra.get_or_init(|| {
                        let lane = visible_lane::Lane::start(threads, "visible-thumb").ok();
                        if let Some(lane) = &lane {
                            thumb_width::on_change(lane.wake());
                        }
                        lane
                    });
                    if let Some(lane) = lane {
                        let run = {
                            let ctx = ctx.clone();
                            let budget = budget.clone();
                            let attempt = attempt(work_room::Pool::Visible, visible_thumb_width(cores));
                            move || run_thumb_job_in(&ctx, job, &budget, thumb_budget::Visibility::Fixed(true), None, attempt)
                        };
                        if visible_lane::place(lane, thumb_width::moving, route_now, || visible_thumb_width(cores),
                            thumb_width::shipped(cores), run).is_none() {
                            continue;
                        }
                    }
                }
                // The trial counts a dequeued ahead job until decode ends, including waits for memory.
                let _ahead = hands_clock::enabled().then(|| visibility.clone());
                let attempt = attempt(work_room::Pool::Ordinary, thumb_width::seat_width_now().min(cores));
                let run = || run_thumb_job_in(&ctx, job, &budget, visibility, Some(seats), attempt);
                match &mut prep {
                    Some(prep) => prep.run(ask, run),
                    None => run(),
                }
                drop(seat);
            }
        });
    }
}

// ── v0.9.23: the macOS ELASTIC pool (one pool, both job classes, governed width) ───────────────

/// v0.9.60 (W2-3): monotonic count of thumbnail requests handed to the pool. Bumped by the relay
/// below AFTER the job is in the channel and BEFORE it touches the pump mutex; read by every
/// elastic worker before it looks at the queues and again under the pump mutex before it parks.
/// It is the "did thumb work arrive while I was deciding to sleep" question, and the mutex is what
/// orders the answer — see the park's note. macOS-only (the fixed pools block on `recv`/`wait`
/// and never poll, so Windows has nothing to wake up from).
#[cfg(target_os = "macos")]
static THUMB_SEQ: AtomicU64 = AtomicU64::new(0);

/// The thumbnail-request RELAY (macOS elastic pool only). Returns a Sender the TICK sends to
/// instead of the pool's own channel: this thread forwards each batch to the real channel, bumps
/// [`THUMB_SEQ`], synchronises on the pump mutex and broadcasts — giving thumbnail work the
/// notification that fast work has always had, which is what lets the workers' idle park drop its
/// 50 ms timeout (160 wakeups/s at idle → 0).
///
/// WHY A RELAY RATHER THAN NOTIFYING AT THE SEND SITES: every producer is a tick step in the
/// shared strip and Selection steps, which Windows also compiles and runs. A
/// notify there would be a Windows-reachable edit for a Windows pool that does not park on this
/// condvar at all. One mac-only thread, blocked in `recv` (zero idle cost), keeps the whole change
/// on this side of the cfg.
#[cfg(target_os = "macos")]
fn spawn_thumb_notify_relay(
    to_pool: Sender<support::ThumbReq>,
    pump: Arc<(Mutex<support::Pump>, Condvar)>,
) -> Sender<support::ThumbReq> {
    let (tx, rx) = channel::<support::ThumbReq>();
    std::thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            // Forward everything already queued in one go, then notify ONCE: a filmstrip fill
            // sends a burst per tick, and one broadcast for the burst is what the pool needs.
            if to_pool.send(first).is_err() {
                break; // pool gone (shutdown)
            }
            while let Ok(job) = rx.try_recv() {
                if to_pool.send(job).is_err() {
                    return;
                }
            }
            THUMB_SEQ.fetch_add(1, Ordering::SeqCst);
            // Take and release the pump mutex BEFORE the broadcast. This is the ordering half of
            // the park's proof, not a data access — a parked worker re-read THUMB_SEQ while
            // holding this mutex, so acquiring it here means either it has already seen the bump
            // (and will not park) or it is already inside `wait` (and the notify below reaches it).
            drop(pump.0.lock().unwrap_or_else(|e| e.into_inner()));
            pump.1.notify_all();
        }
    });
    tx
}

/// One elastic-pool worker (macOS, non-classic). Serves BOTH job classes from one thread:
/// the fast pump queue and the thumbnail request channel. Between jobs it consults the
/// [`pool_gov::ElasticGate`] — a shrunk-away slot exits here, never mid-decode.
///
/// Job arbitration (the spec leaves it open — flagged in the round report): slot 0 PREFERS
/// thumbnails (keeps the filmstrip + the frost-mip feed warm during a scrub — losing all thumb
/// service under a saturated fast queue would regress `fmiss` and the strip); every other slot
/// prefers fast; each class steals the other when its preferred queue is empty, so neither can
/// starve while any worker is idle.
#[cfg(target_os = "macos")]
fn elastic_pool_worker(
    slot: usize,
    gate: Arc<pool_gov::ElasticGate>,
    fast_ctx: FastWorkerCtx,
    thumb_rx: Arc<Mutex<support::ThumbQueue>>,
    thumb_ctx: ThumbWorkerCtx,
    delivered: Arc<AtomicUsize>,
    thumb_done: Arc<AtomicUsize>,
) {
    let pixel_budget = thumb_budget::shared();
    enum Job {
        /// v0.8.112 (R3): (index, costly-inflight count at pop) — the sample's regime annotation —
        /// and the cloud-only round's mark (nobody is looking at it).
        Fast(usize, u32, bool, crate::photo_flight::Ticket, Option<preview_timing::Dequeued>),
        Thumb(support::ThumbReq, Arc<work_room::Tile>),
    }
    let moving_width = thumb_width::shipped(thumb_cores());
    let try_fast = |ctx: &FastWorkerCtx, restricted: bool| -> Option<Job> {
        let mut p = ctx.pump.0.lock().unwrap_or_else(|e| e.into_inner());
        // The same hand-off as the fixed pool preserves cost and cloud marks for the chosen job.
        let pos = ctx.preview_position(&p, restricted, gate.target())?;
        p.pop_request(pos).map(|(i, regime, local_only,ticket)| Job::Fast(i, regime, local_only,ticket, preview_timing::dequeued(&mut p, i)))
    };
    let try_thumb = |restricted: bool| -> Option<Job> {
        // try_recv never blocks; the lock is held only for the dequeue (never nested with the
        // pump lock — try_fast released it before this runs).
        //
        // v1.0.0-rc (FIX 2026-09-07, round X1 / F3): `try_take` IS that `try_recv`, plus the lane
        // sort — the visible tiles' requests come off before the frost feeder's. Still
        // non-blocking, so the park below is reached under exactly the same conditions as before.
        let mut q = thumb_rx.lock().unwrap_or_else(|e| e.into_inner());
        q.try_take_for(restricted).map(|req| Job::Thumb(req,q.claim(req)))
    };
    loop {
        if gate.worker_should_exit(slot) {
            // v0.9.60 (W2-3): hand the wake on. With an UNBOUNDED park below, a `notify_one`
            // (prime_jump's front-push) that happens to land on a slot the governor has condemned
            // would otherwise strand its job among parked siblings until the next enqueue — the
            // 50 ms timeout used to paper over exactly this. Costs one broadcast per exiting
            // worker, i.e. a handful per shrink.
            fast_ctx.pump.1.notify_all();
            return; // between jobs only — a running decode is never interrupted (spec I)
        }
        // v0.9.60 (W2-3): read the thumb-request sequence BEFORE looking at either queue. The park
        // below re-reads it under the pump mutex, which is what makes an unbounded wait safe for
        // the thumb channel (see the long note there).
        let seq0 = THUMB_SEQ.load(Ordering::SeqCst);
        let hands = hands_clock::now();
        let restricted = hands.restricts_slot(slot, moving_width);
        let job = if slot == 0 {
            try_thumb(restricted).or_else(|| try_fast(&fast_ctx, restricted))
        } else {
            try_fast(&fast_ctx, restricted).or_else(|| try_thumb(restricted))
        };
        match job {
            Some(Job::Fast(idx, costly_regime, local_only,ticket, popped)) => {
                if preview_timing::at_worker(popped, || run_fast_in(&fast_ctx, idx, costly_regime, local_only,ticket,falcon_decode::file_is_cloud_placeholder, (work_room::Pool::Elastic,gate.target()))) {
                    delivered.fetch_add(1, Ordering::Relaxed); // the governor's delivered-fps input
                }
            }
            Some(Job::Thumb(t, tile)) => {
                let pump = Arc::downgrade(&fast_ctx.pump);
                let wake: work_room::Wake = Arc::new(move || if let Some(pump) = pump.upgrade() {
                    THUMB_SEQ.fetch_add(1, Ordering::SeqCst);
                    drop(pump.0.lock().unwrap_or_else(|e| e.into_inner()));
                    pump.1.notify_all();
                });
                let q = thumb_rx.clone();
                let attempt = work_room::Attempt { tile, pool:work_room::Pool::Elastic, width:gate.target(),
                    wake:wake.clone(), defer:Box::new(move |tile| {
                        q.lock().unwrap_or_else(|e| e.into_inner()).defer(t,tile);
                        wake();
                    }) };
                run_thumb_job_in(&thumb_ctx, t, &pixel_budget, thumb_budget::Visibility::Fixed(t.explicit), None, attempt);
                thumb_done.fetch_add(1, Ordering::Relaxed); // v0.9.60 (W2-3): the governor's idle input
            }
            None => {
                // ── v0.9.60 (W2-3 / findings energy item 3): THE PARK IS UNBOUNDED NOW ──────────
                // It used to be `cv.wait_timeout(guard, 50 ms)`: every worker woke 20 times a
                // second forever, and the governor's one-way ratchet left EIGHT of them doing it —
                // 160 timer wakeups a second, each taking the pump mutex, on a completely idle
                // app. The timeout existed for ONE reason: fast enqueues notify this condvar
                // (under the pump lock, so they cannot be missed), but thumbnail requests rode a
                // plain channel with no notifier at all, so only the timeout bounded their pickup.
                //
                // They have a notifier now (`spawn_thumb_notify_relay`) and the missed-wakeup race
                // is closed by the SEQUENCE COUNTER rather than by polling: the relay forwards the
                // job, bumps THUMB_SEQ, then takes and releases THIS mutex before notifying. So
                // either the bump is visible at the re-read below — the mutex orders it, the
                // relay's acquisition cannot overlap our hold — and we loop instead of parking, or
                // the relay's acquisition happens after this thread is already inside `wait` (the
                // wait released the mutex), and its notify wakes us. There is no third case.
                //
                // Also re-checked here: the gate (a shrink notifies with the same lock discipline)
                // and the fast queue (pushed under this mutex). Spurious wakes are harmless — the
                // loop re-checks everything from the top.
                //
                // v0.9.61 (A3 / J20): the gate re-check is `slot_condemned`, NOT
                // `worker_should_exit`. The latter is a MUTATOR — it marks the slot dead under the
                // gate lock — and asking it here as a mere question meant a worker that then parked
                // anyway had already erased itself from the alive map, so the next grow spawned a
                // SECOND worker onto a slot that still had one. `slot_condemned` is a lock-free read
                // of the target hint, so this line takes no gate lock (`gate.target()` is still read under
                // the pump mutex elsewhere in this loop): the only mutating call is at the top of the
                // loop, where it is followed by an actual `return`.
                let (m, cv) = &*fast_ctx.pump;
                let guard = m.lock().unwrap_or_else(|e| e.into_inner());
                if THUMB_SEQ.load(Ordering::SeqCst) != seq0
                    || fast_ctx.preview_position(&guard, restricted, gate.target()).is_some()
                    || gate.slot_condemned(slot)
                {
                    continue; // work (or an exit) arrived while we were deciding to sleep
                }
                // Poison-tolerant like every other lock here (a sibling worker panicking under the
                // pump must not cascade). The re-acquired guard drops as this arm ends, so the top
                // of the loop runs lock-free exactly as before.
                let _unparked = if restricted { hands.wait(cv, guard) }
                    else { cv.wait(guard).unwrap_or_else(|e| e.into_inner()) };
            }
        }
    }
}

/// Keep the reason for holding work separate: only a gesture protects the RAM cache
/// from its final Disable step; either reason pauses speculative frame preparation.
struct FastHolds {
    gesture: bool,
    frames: bool,
}

fn fast_holds(gesture: bool, memory: bool) -> FastHolds {
    FastHolds { gesture, frames: gesture || memory }
}

/// The governor's thread-side handle (UI-thread owned): the pure state + everything needed to
/// APPLY a decision (spawn slots / wake parked workers) and to assemble the next 1 Hz sample.
#[cfg(target_os = "macos")]
struct MacPoolGov {
    gate: Arc<pool_gov::ElasticGate>,
    /// 2026-10-26 (round 2a): a `Cell`, because the floor is re-derived when the mode in effect
    /// changes (`set_floor_rate`); the ceiling never moves.
    params: Cell<pool_gov::GovParams>,
    /// …from the boot's bench record and core count, kept for that re-derivation.
    bench: Option<pool_gov::FloorBench>,
    cores: usize,
    /// The rate the floor was last derived for, so the re-derivation runs once per change.
    floor_rate: Cell<f32>,
    state: RefCell<pool_gov::GovState>,
    /// Fast frames SENT since the last sample (the elastic workers bump it) → delivered fps.
    delivered: Arc<AtomicUsize>,
    /// v0.9.60 (W2-3): thumbnail jobs FINISHED since the last sample — the second job class, so
    /// "idle" means neither class ran, not "no fast frames".
    thumb_done: Arc<AtomicUsize>,
    pump: Arc<(Mutex<Pump>, Condvar)>,
    total_ram: u64,
    last_sample: Cell<Instant>,
    memory: RefCell<memory_pressure::Pressure>,
    spawn: Box<dyn Fn(usize) -> bool>,
}

#[cfg(target_os = "macos")]
impl MacPoolGov {
    /// The 1 Hz governor step (tick step 9a-bis). Sample → pure decision → apply + ONE log line.
    /// Quiet when stable; decision lines are ≤ 1/s by construction (this cadence). A failed avail
    /// probe skips the sample — the governor holds, exactly like the valve.
    /// v1.0 MERGE (F1-2): `fast_hold` is the SAME `support::fast_hold_engaged` answer the two fast
    /// steps and the L2 pressure controller take — evaluated once per tick at the call site, read a
    /// fourth time here. It is a SAMPLE input, not a gate on this fn: a held window still updates the
    /// clock, still measures, still grows if it is starved; what it may not do is be counted as idle.
    fn step(&self, now: Instant, fast_hold: bool, target_fps: f32) {
        let dt = now.duration_since(self.last_sample.get());
        if dt < Duration::from_secs(1) {
            return;
        }
        let secs = dt.as_secs_f32().max(0.001);
        self.last_sample.set(now);
        // v0.9.23 addendum (Fix B): reset the delivered counter for THIS window BEFORE the
        // (skippable) avail probe — a skipped sample drops its window's count so fps never spans
        // two windows. (Previously the swap ran AFTER the probe: a probe-None skip advanced the
        // clock but left `delivered` accumulating, inflating the next sample ~(K+1)× and
        // suppressing a legitimate grow.)
        let delivered_fps = self.delivered.swap(0, Ordering::Relaxed) as f32 / secs;
        // v0.9.60 (W2-3): swapped in the SAME place and for the same reason as `delivered` — a
        // window that is skipped below must not carry its thumbnail count into the next one.
        let thumb_done = self.thumb_done.swap(0, Ordering::Relaxed);
        // The memory a landing handed to the let-go thread counts as free (`l2::free_soon`, Codex review 128). The
        // count is read before the system's figure, as in `step_l2_pressure`: a part freed between the two reads is
        // in both figures, never in neither.
        let pending = crate::let_go::pending_bytes();
        let Some(free_now) = falcon_decode::avail_ram_bytes() else {
            return;
        };
        let avail = crate::l2::free_soon(free_now, pending);
        let zone = crate::l2::pressure_zone(avail, self.total_ram);
        if self.memory.borrow_mut().sample(zone) {
            log_event(&format!("RAM pressure: Mac background preparation {} (available {} MB)",
                if self.memory.borrow().active { "paused; releasing speculative frames" } else { "resumed" },
                avail / (1024 * 1024)));
        }
        // v0.9.61 (A3 / J15): `inflight` comes out of the SAME lock as `queue_depth` — one
        // acquisition, two facts, and no new counter to keep in step. `Pump.inflight` already owns
        // "which fast decodes are running" panic-safely (the pop inserts, the completion removes),
        // so the governor asks the structure that knows rather than growing a parallel tally.
        // (If a thumbnail-side equivalent is ever wanted it must be a Drop guard, per the OpGuard
        // precedent — a bare counter would leak a phantom job on a worker panic. Recorded, not built.)
        let (queue_depth, inflight) = {
            let p = self.pump.0.lock().unwrap_or_else(|e| e.into_inner());
            (p.queue.len(), p.running_count())
        };
        // The LIVE applied target: the speed popup's rate, after the mode's limit (round 2a — a
        // Balanced browse held at 20 fps must not read as starved against the user's 30).
        let target_fps = target_fps.max(1.0);
        let sample = pool_gov::GovSample {
            delivered_fps,
            target_fps,
            queue_depth,
            zone,
            thumb_done,
            inflight,
            held: fast_hold || self.memory.borrow().active,
        };
        // Release the GovState borrow before the match arms so the Grow rollback (Fix A) can
        // re-borrow it (GovDecision is Copy, so the RefMut is dropped at this statement's end).
        let decision = pool_gov::govern(&mut self.state.borrow_mut(), &self.params.get(), &sample);
        match decision {
            pool_gov::GovDecision::Hold => {}
            pool_gov::GovDecision::Grow { from, to } => {
                // v0.9.23 addendum (Fix A): the spawn closure is fallible now (Builder, not the
                // panic-on-failure std::thread::spawn the tick's catch_unwind swallowed). A slot
                // whose OS thread-creation is refused is reopened via mark_dead and the governor
                // width rolls back to reality (never below the pre-grow `from`) so the next streak
                // re-offers it — no permanently phantom slot desyncing the width.
                let mut failed_slots = Vec::new();
                for slot in self.gate.resize(to) {
                    if !(self.spawn)(slot) {
                        self.gate.mark_dead(slot);
                        failed_slots.push(slot);
                    }
                }
                if failed_slots.is_empty() {
                    // v0.9.61 (A3 / J19): "{N} samples", not "{N}s" — the streak is a count of 1 Hz
                    // samples, and a sample can be SKIPPED (a failed avail probe returns early), so
                    // three samples is "about three seconds" and never exactly three seconds. The
                    // line already names all three terms the `starved` predicate tests.
                    log_event(&format!(
                        "pool: width {from}→{to} (grow — starved {} samples: delivered {delivered_fps:.1} < target {target_fps:.0} fps, queue {queue_depth})",
                        pool_gov::POOL_GROW_STREAK
                    ));
                } else {
                    let rolled = {
                        let mut st = self.state.borrow_mut();
                        st.width = st.width.saturating_sub(failed_slots.len()).max(from);
                        st.width
                    };
                    log_event(&format!(
                        "pool: worker spawn failed (slot(s) {failed_slots:?}) — width rolled back to {rolled}"
                    ));
                }
            }
            pool_gov::GovDecision::Shrink { from, to, cause } => {
                let _ = self.gate.resize(to); // never spawns on a shrink
                // v0.9.60 (W2-3): synchronise on the pump mutex before broadcasting. The workers'
                // park is UNBOUNDED now, and they re-check `worker_should_exit` while holding this
                // mutex — acquiring it here means a condemned slot either sees the new target and
                // exits without parking, or is already inside `wait` and this notify reaches it.
                // Without it a shrink could be announced into the gap and the condemned workers
                // would sleep on, which is the opposite of what a shrink is for.
                drop(self.pump.0.lock().unwrap_or_else(|e| e.into_inner()));
                self.pump.1.notify_all(); // wake parked workers so condemned slots exit promptly
                // v0.9.61 (A3 / J19): the reason comes from the DECISION now, not from re-deriving
                // it here. v0.9.60 inferred "idle" from `to == floor && zone != Low`, which is a
                // different predicate from the one the state machine ran: a pressure shrink whose
                // single step happens to land ON the floor reports Idle under that test, and an idle
                // shrink taken on a Low sample reports RAM pressure. A log line may not describe a
                // cause the code did not test (L30) — so the cause rides the decision, and each arm
                // names ALL the terms its predicate actually checked.
                match cause {
                    pool_gov::ShrinkCause::Idle => log_event(&format!(
                        "pool: width {from}→{to} (shrink — idle {} samples: queue 0, none in flight, no frames delivered, no thumbnails finished)",
                        pool_gov::POOL_IDLE_SHRINK_SAMPLES
                    )),
                    pool_gov::ShrinkCause::Pressure => log_event(&format!(
                        "pool: width {from}→{to} (shrink — RAM pressure {} samples: zone Low, avail {} MB)",
                        pool_gov::POOL_SHRINK_STREAK,
                        avail / (1024 * 1024)
                    )),
                }
            }
        }
    }

    /// 2026-10-26 (round 2a): the smoothness floor follows the rate the mode in effect allows. The
    /// boot derived it from the saved speed (`FloorBench::from_settings`); a mode that lowers the
    /// speed lowers the floor, and returning restores it. A floor above the current width grows the
    /// pool to it at once, through the same fallible spawn the governor's grow uses. Called every
    /// tick; acts only when the rate changes.
    fn set_floor_rate(&self, rate_fps: f32) {
        if (rate_fps - self.floor_rate.get()).abs() < 0.01 {
            return;
        }
        self.floor_rate.set(rate_fps);
        let bench = self.bench.map(|b| pool_gov::FloorBench { applied_fps: rate_fps, ..b });
        let mut p = self.params.get();
        let floor = pool_gov::derive_floor(bench, self.cores).floor().min(p.ceiling);
        if floor == p.floor {
            return;
        }
        log_event(&format!("pool: elastic floor {}→{floor} (the mode allows {rate_fps:.0} fps)", p.floor));
        p.floor = floor;
        self.params.set(p);
        let from = self.state.borrow().width;
        if from < floor {
            let mut grown = from;
            for slot in self.gate.resize(floor) {
                if (self.spawn)(slot) {
                    grown += 1;
                } else {
                    self.gate.mark_dead(slot);
                }
            }
            self.state.borrow_mut().width = grown.max(from);
            log_event(&format!("pool: width {from}→{grown} (grow — to the new floor)"));
        }
    }
}

/// Boot the macOS elastic pool: derive floor (r×L from the persisted bench record) + ceiling
/// (P-core count) via the pure fns, log the honest boot line, spawn the floor workers, and hand
/// the tick its governor. Boot-time only — the budget input was already computed (Metal
/// working-set) by `vram_budget_bytes`; `budget_input` here is only echoed into the boot line.
#[cfg(target_os = "macos")]
fn spawn_elastic_pool(
    boot: &Settings,
    cores: usize,
    budget_input: u64,
    total_ram: u64,
    fast_ctx: FastWorkerCtx,
    thumb_ctx: ThumbWorkerCtx,
    thumb_rx: Arc<Mutex<support::ThumbQueue>>,
) -> Rc<MacPoolGov> {
    // v0.9.62 (B2.3 / D-O2): the floor's inputs come from ONE typed accessor that owns the schema
    // gate, the tier pick AND the provenance. The v0.9.23 inline version took the first two and
    // dropped the third — so a SYNTHETIC run (generated frames, internal disk, warm) sized the pool
    // floor while the surfaces beside it were refusing to promise anything from that same run.
    let bench = pool_gov::FloorBench::from_settings(boot);
    let plan = pool_gov::derive_floor(bench, cores);
    let floor = plan.floor();
    let ceiling = pool_gov::derive_ceiling(sysctl_u32(b"hw.perflevel0.logicalcpu\0"), cores, floor);
    let budget_mb = budget_input / (1024 * 1024);
    let budget_src = match MAC_VRAM_SRC.get().copied() {
        Some("metal-ws") => "metal working-set",
        _ => "sysctl-ram/2 fallback",
    };
    // The H-spec boot line: every derived input in one greppable line (the v6 tester doc quotes it).
    match plan {
        pool_gov::FloorPlan::FromBench { r_eff, lat_ms, .. } => log_event(&format!(
            "pool: elastic floor {floor} (r={r_eff:.0}fps × L={lat_ms:.0}ms) ceiling {ceiling}, budget {budget_mb} MB ({budget_src}), classic=off"
        )),
        // v0.9.62 (B2.3): the same arithmetic, and the line says what it was measured on. Used, not
        // refused — refusing would drop the floor BELOW what the machine demonstrably sustains.
        pool_gov::FloorPlan::FromSyntheticBench { r_eff, lat_ms, .. } => log_event(&format!(
            "pool: elastic floor {floor} (r={r_eff:.0}fps × L={lat_ms:.0}ms from a synthetic run — machine lower bound, not this folder's lane) ceiling {ceiling}, budget {budget_mb} MB ({budget_src}), classic=off"
        )),
        // v0.9.62 (B2.3): state-accurate. "no complete bench record" was one of THREE ways to reach
        // this arm — the others are a stale schema and a record whose latency fields are zero — and
        // naming only the first sent a user who HAS benchmarked looking for a run he already did.
        pool_gov::FloorPlan::Conservative { .. } => log_event(&format!(
            "pool: elastic floor {floor} (conservative — no bench record this build can derive r×L from: none saved, a stale schema, or one without the serial-latency fields; one benchmark run fixes all three) ceiling {ceiling}, budget {budget_mb} MB ({budget_src}), classic=off"
        )),
    }
    let gate = Arc::new(pool_gov::ElasticGate::new(floor, ceiling));
    let delivered = Arc::new(AtomicUsize::new(0));
    // v0.9.60 (W2-3): thumbnail jobs FINISHED since the last governor sample. `delivered` counts
    // fast frames only (it is the delivered-vs-target starvation input and must stay that), so
    // without this a pool busy serving nothing but filmstrip thumbnails would read as IDLE and get
    // shrunk out from under a scroll.
    let thumb_done = Arc::new(AtomicUsize::new(0));
    let pump = fast_ctx.pump.clone();
    let spawn: Box<dyn Fn(usize) -> bool> = {
        let gate = gate.clone();
        let delivered = delivered.clone();
        let thumb_done = thumb_done.clone();
        Box::new(move |slot| {
            let gate = gate.clone();
            let fast_ctx = fast_ctx.clone();
            let thumb_ctx = thumb_ctx.clone();
            let thumb_rx = thumb_rx.clone();
            let delivered = delivered.clone();
            let thumb_done = thumb_done.clone();
            // v0.9.23 addendum (Fix A): Builder::spawn returns Err on OS thread-creation failure
            // instead of PANICKING (as std::thread::spawn does) — the RUNTIME grow caller reads the
            // bool and reopens the slot + rolls the width back, rather than the panic being
            // swallowed by the tick's catch_unwind (which stranded a phantom slot).
            std::thread::Builder::new()
                .spawn(move || {
                    elastic_pool_worker(
                        slot, gate, fast_ctx, thumb_rx, thumb_ctx, delivered, thumb_done,
                    )
                })
                .is_ok()
        })
    };
    for slot in 0..floor {
        // ElasticGate::new already marked 0..floor alive. Boot-time: a floor worker that can't
        // spawn is fatal (the app cannot sustain its smoothness floor), so preserve the
        // pre-existing panic-on-failure here — the mark_dead + width-rollback path is a
        // RUNTIME-grow concern only (the fixed boot pools are likewise untouched).
        assert!(spawn(slot), "boot: elastic floor worker (slot {slot}) failed to spawn");
    }
    Rc::new(MacPoolGov {
        gate,
        params: Cell::new(pool_gov::GovParams { floor, ceiling }),
        bench,
        cores,
        floor_rate: Cell::new(boot.scrub_fps),
        state: RefCell::new(pool_gov::GovState::new(floor)),
        delivered,
        thumb_done,
        pump,
        total_ram,
        last_sample: Cell::new(Instant::now() - Duration::from_secs(1)),
        memory: RefCell::new(memory_pressure::Pressure::default()),
        spawn,
    })
}

/// v0.9.62 (B1.1): the scale factor a latched rect is stamped with — the window's real one, on
/// every platform. That number IS the restore's divisor next boot, and reading it from the WINDOW
/// is the whole point: no pre-show probe can answer it (macOS's could only ever answer for the MAIN
/// screen; Windows has no window to ask before `run()` either).
///
/// v0.9.67 (F1 — the Wave-A verify's B-R1): this used to be a compile-time `0.0` off macOS, on the
/// reasoning that "the Windows restore path converts nothing". That reasoning was true of v0.9.59
/// and false of this tree: the v0.8.128 (W-5) trunk fix — merged in at v0.9.63 — makes the Windows
/// restore arm gate on `g.scale > 0.0` and convert the SIZE through it (main.rs, the
/// `cfg(not(target_os = "macos"))` restore block). A stamp of `0.0` sends every Windows record down
/// that arm's LEGACY branch for ever, so W-5's 150 %-display fix was dead on this branch — inert
/// for a mac-only ship, a landmine for the Phase-2 merge back into `main`. One live arm, both
/// platforms, exactly the trunk's shape (`win.scale_factor()` at the latch site).
fn latch_scale(win: &slint::Window) -> f32 {
    win.scale_factor()
}

/// v0.9.60 (W2-4 / findings energy item 5): the adapter power preference this boot asks for when
/// the user has not set `WGPU_POWER_PREF`. The decision itself is
/// [`support::power_pref_choice`] (pure, unit-tested); this maps it onto wgpu's enum and answers
/// the ONE question the app-side sites ask, so the two of them cannot drift.
///
/// On battery this is the whole of the "battery saver" posture that ships this wave, and it is
/// BOOT-LATCHED by nature: an adapter is selected once. macOS answers from
/// `IOPSCopyPowerSourcesInfo`; every other platform's `on_battery` is a compile-time `false`, so
/// this is `from_env().unwrap_or(HighPerformance)` there — the exact expression it replaced.
fn default_power_pref() -> wgpu::PowerPreference {
    match support::power_pref_choice(false, on_battery_now()) {
        support::PowerPrefChoice::LowPower => wgpu::PowerPreference::LowPower,
        // EnvOverride is unreachable here by construction: this fn is the `unwrap_or_else` arm of
        // `from_env()`, i.e. it only runs when the env said nothing. Mapped to the same answer the
        // pre-v0.9.60 code gave rather than silently to LowPower.
        _ => wgpu::PowerPreference::HighPerformance,
    }
}

/// The battery probe, per platform. macOS asks IOKit; everywhere else this is a constant `false`
/// (the machines this addresses — automatic graphics switching on a dGPU MacBook — do not exist
/// there, and Windows behaviour must not move).
fn on_battery_now() -> bool {
    #[cfg(target_os = "macos")]
    {
        support::on_battery_power()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Poll a future exactly once. wgpu 29's `enumerate_adapters` future is ready on the first poll on every
/// native platform (Slint relies on the same fact for its own init); we only use it for the one-shot boot
/// adapter-inventory log, so `None` (would-block) just skips that line rather than blocking a real executor.
fn poll_once_ready<F: std::future::Future>(fut: F) -> Option<F::Output> {
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    match std::pin::pin!(fut).poll(&mut cx) {
        std::task::Poll::Ready(v) => Some(v),
        std::task::Poll::Pending => None,
    }
}

/// v0.8.43 AUTO-TUNE: TIME each candidate backend's cold init (instance + adapter + device) and return the
/// fastest token plus a compact timing table for the log/card/memo. The organic path used to hand Slint an
/// all-backends instance and trust wgpu's own pick — which on the Arc 140V lands on the pathological DX12
/// stack (~2580ms) with Vulkan (~172ms) right there. Here we measure both and keep the winner.
///
/// CANDIDATES (Windows): Vulkan, DX12 — GL is deliberately EXCLUDED. wgpu never organically prefers GL over
/// VK/DX12, this probe times INIT not render throughput (GL's cheap init would not reflect its poor
/// large-texture render path), and GL on Windows is frequently a software/ANGLE adapter we must never pin
/// the app to. Ordered VK-before-DX12 so a tie goes to Vulkan (the organic default; see pick_fastest_backend).
///
/// RESOURCE HYGIENE: every probe's instance/adapter/device is DROPPED before returning — the caller
/// re-creates the winner through Slint's proven `Automatic` single-backend path (the winner's init is thus
/// paid a second time, ~170ms for Vulkan on the Arc). Carrying a pre-built device into Slint's `Manual` path
/// was rejected: it would have to exactly reproduce Slint's device limits
/// (`downlevel_webgl2_defaults().using_resolution(adapter.limits())`) and surface-compatible adapter pick,
/// and getting that wrong silently breaks the large full-res texture uploads (the documented cross-adapter
/// crash class). The re-init cost is trivial and only paid on first-boot / auto / memo-fallback.
///
/// The device descriptor MIRRORS `WGPUSettings::default()` (what Slint's `Automatic` uses) so the measured
/// cost is representative of the real boot's init. Returns `(pick, table)`; `pick == None` when no candidate
/// produced a device → the caller falls back to an all-backends organic select so a boot is never bricked.
fn auto_tune_backend(pref: wgpu::PowerPreference) -> (Option<String>, String) {
    // (token, single-backend mask), in wgpu's own preference order.
    // v0.9.21 (item 5): per-OS candidates — on macOS the ONLY real backend is Metal (the old
    // hardcoded vulkan+dx12 pair probed two nonexistent stacks, so the DEVELOPER card showed
    // "Measured: (vulkan: no adapter) (dx12: no adapter)" forever). One candidate still rides the
    // full probe so the card gets a REAL Metal init timing (and a failed probe still falls back to
    // the all-backends organic select — a boot is never bricked).
    #[cfg(target_os = "macos")]
    let candidates: [(&str, wgpu::Backends); 1] = [("metal", wgpu::Backends::METAL)];
    #[cfg(not(target_os = "macos"))]
    let candidates: [(&str, wgpu::Backends); 2] =
        [("vulkan", wgpu::Backends::VULKAN), ("dx12", wgpu::Backends::DX12)];
    #[cfg(target_os = "macos")]
    log_event("boot: auto-tuning GPU backend — candidate Metal (the one macOS backend; probe times init)");
    #[cfg(not(target_os = "macos"))]
    log_event(
        "boot: auto-tuning GPU backends — candidates Vulkan, DX12 (GL excluded on Windows: never the \
         organic pick; probe times init, not render throughput)",
    );
    // Only probe backends actually compiled into this wgpu build — `Instance::new` PANICS if NONE of the
    // requested backends is enabled, so this guard keeps a single-backend probe safe on any platform.
    let enabled = wgpu::Instance::enabled_backend_features();
    let mut probes: Vec<BackendProbe> = Vec::with_capacity(candidates.len());
    for (token, backends) in candidates {
        if !enabled.contains(backends) {
            log_event(&format!("boot: backend {token} not compiled in — skipped"));
            probes.push(BackendProbe { token: token.to_string(), millis: None });
            continue;
        }
        let t = std::time::Instant::now();
        // Instance flags/options mirror WGPUSettings::default() (Slint's Automatic path) so init cost matches.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: wgpu::InstanceFlags::from_build_config().with_env(),
            backend_options: wgpu::BackendOptions::from_env_or_default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        // No surface exists at boot (the winit window is created later), so probe surfaceless — we only need
        // this backend's adapter identity + device-bringup cost, not a swapchain.
        let adapter = match poll_once_ready(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: pref,
            force_fallback_adapter: false,
            compatible_surface: None,
        })) {
            Some(Ok(a)) => a,
            _ => {
                log_event(&format!("boot: backend {token} — no adapter (skipped)"));
                probes.push(BackendProbe { token: token.to_string(), millis: None });
                drop(instance);
                continue;
            }
        };
        // DeviceDescriptor mirrors WGPUSettings::default() incl. the swapchain-resolution limit bump,
        // with the memory hints `falcon_backend_selector` gives the real device (2026-10-25).
        let dev = poll_once_ready(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: falcon_gpu::app_device_limits(&adapter.limits()),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: device_memory_hints(),
            trace: wgpu::Trace::default(),
        }));
        match dev {
            Some(Ok((device, queue))) => {
                let ms = t.elapsed().as_millis();
                probes.push(BackendProbe { token: token.to_string(), millis: Some(ms) });
                // Drop the winner's AND every loser's resources before the real Slint init re-creates the
                // winner — no double-live device, no leaked driver stack.
                drop(queue);
                drop(device);
                drop(adapter);
                drop(instance);
            }
            _ => {
                log_event(&format!("boot: backend {token} — device creation failed (skipped)"));
                probes.push(BackendProbe { token: token.to_string(), millis: None });
                drop(adapter);
                drop(instance);
            }
        }
    }
    let table = format_backend_timings(&probes);
    (pick_fastest_backend(&probes), table)
}

/// v0.9.11 (native traffic lights): the macOS winit window-attributes hook. Slint's winit backend
/// applies it ONCE, at adapter creation, to the BASE attributes — BEFORE the .slint window
/// properties are woven in — so it can only own fields Slint never writes. `decorations` is NOT
/// one of them (the backend re-asserts `set_decorations(!no_frame)` on every window-property
/// pass — winitwindowadapter.rs:1311 in i-slint-backend-winit 1.17.0), which is why the
/// decorated-window flip itself rides the `no-frame: !native-window-controls` binding in
/// main_window.slint, not this hook. The hook carries the macOS-only CREATION attributes that
/// make the decorated window render as Falcon chrome + system traffic lights (the Safari/VS Code
/// pattern):
///   * titlebar_transparent + title_hidden + fullsize_content_view — the system draws ONLY the
///     red/yellow/green cluster over our own 44px bar. winit applies all three at NSWindow init
///     (window_delegate.rs:565/597/600), and the styleMask SURVIVES Slint's repeated
///     set_decorations(true) because winit early-returns while the decorations bool is unchanged
///     (window_delegate.rs:1493) — verified against the locked winit 0.30.13 source.
///   * transparent(false) — Slint's base attributes force with_transparent(true) for every window
///     (winitwindowadapter.rs:662). A decorated Mac window wants the OS's opaque-window treatment
///     (native shadow + the frame's corner mask); winroot covers 100% with Theme.base and drops
///     its 16px arc under native-window-controls, so no pixel needs alpha.
///   * movable_by_window_background(false) — the default, asserted: dragging stays owned by the
///     title-bar TouchArea → drag_window(), exactly like Windows.
#[cfg(target_os = "macos")]
fn mac_titlebar_window_attributes(
    attrs: i_slint_backend_winit::winit::window::WindowAttributes,
) -> i_slint_backend_winit::winit::window::WindowAttributes {
    use i_slint_backend_winit::winit::platform::macos::WindowAttributesExtMacOS;
    if mac_experiment::donor_being_created() {
        return attrs.with_falcon_hosted_view(true)
            .with_visible(false).with_active(false).with_transparent(true)
            .with_position(i_slint_backend_winit::winit::dpi::LogicalPosition::new(-32000.0, -32000.0));
    }
    attrs
        .with_transparent(false)
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true)
        .with_movable_by_window_background(false)
}

/// v0.9.11: the ONE constructor for the app's BackendSelector — BOTH select sites (the organic
/// auto-tune and the constrained memo/pin path) must carry the macOS window-attributes hook, so
/// building a selector anywhere else is a bug. On Windows this is the pre-v0.9.11 selector (the hook
/// line compiles out) plus, since 2026-10-25, [`device_memory_hints`].
fn falcon_backend_selector(ws: slint::wgpu_29::WGPUSettings) -> slint::BackendSelector {
    let mut ws = ws;
    ws.device_memory_hints = device_memory_hints();
    // Pass the same queued-frame request the glass log reports before creating the window surface.
    i_slint_renderer_femtovg::backdrop::set_frame_latency(Some(oom_watch::frame_latency()));
    // Job 5 (18 November 2026): the test switch `FALCON_PANEL_KEEP=0` (`glass_backdrop::panel_keep`: a big panel's glass
    // made whole in every frame, nothing kept), read once and logged here at boot beside it.
    let _ = glass_backdrop::panel_keep();
    // Fix 0 of the new look's review (16 November 2026): the device's limits from the ONE place every offscreen
    // harness and GPU test reads too (`falcon_gpu::app_device_limits`: Slint's own default, the lowest set, with
    // the texture size raised to the adapter's by Slint), so nothing can pass a test on a device the app does
    // not have. The same value Slint used before: nothing changes for the device.
    ws.device_required_limits = falcon_gpu::app_base_limits();
    // Glass trial: GPU timestamps for its log (and the encoders' own, for its ring's warm-up), as OPTIONAL device
    // features (the patched renderer adds each only when the adapter Slint picks offers it, so no probe and no
    // panic), at every launch whatever the glass control and the logging switch say, so a switch to the new glass or
    // logging switched on mid-session is GPU-timed (the ring itself is made only while logging is on). The required
    // features are untouched.
    glass_trial::ask_for_timestamps();
    let selector = slint::BackendSelector::new()
        .require_wgpu_29(slint::wgpu_29::WGPUConfiguration::Automatic(ws));
    #[cfg(target_os = "macos")]
    let selector = selector.with_winit_window_attributes_hook(mac_titlebar_window_attributes);
    selector
}

/// 2026-10-25 (graphics-memory sharing, round 1): the device's memory-block sizes. ONE value, read by
/// the app's device ([`falcon_backend_selector`]) and by the auto-tune probe that mirrors it.
///
/// Slint's default (`MemoryUsage`) lets gpu-allocator grow its general blocks to 64 MB. A 46 MB
/// browsing preview fits one block but two do not, so every preview took its own 64 MB block and left
/// 18 MB unused: about 2.5 GB across 140 previews on the owner's card (wgpu's allocator report,
/// 25 October). Capping general blocks at 16 MB gives every larger texture an exact-size block.
/// Measured on the same 300-photo run: 14.45 → 11.42 GB (DirectX 12) and 15.88 → 13.14 GB (Vulkan),
/// median upload time unchanged, Vulkan's slowest eighth of full-resolution uploads about 30 ms
/// longer. macOS keeps Slint's default: Metal does not use these blocks, and nothing changes there
/// without a native run.
///
/// 18 November 2026 (the out-of-memory hunt): with the test switch `FALCON_MEMORY_HINTS=default` set at launch
/// (`oom_watch::hints_switch`, read once and logged), wgpu's default hints instead.
pub(crate) fn device_memory_hints() -> wgpu::MemoryHints {
    memory_hints_for(oom_watch::hints_switch())
}

/// [`device_memory_hints`] with the test switch on (`default`) or off.
pub(crate) fn memory_hints_for(wgpu_default: bool) -> wgpu::MemoryHints {
    if wgpu_default {
        wgpu::MemoryHints::default()
    } else if cfg!(target_os = "macos") {
        wgpu::MemoryHints::MemoryUsage
    } else {
        wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: (4 << 20)..(16 << 20) }
    }
}

/// v0.8.43: run one AUTO-TUNE + constrain Slint's `Automatic` select to the winning backend (all-backends if
/// no candidate produced a device). Stashes the measured timing table on the live memo (choke-point
/// persisted + shown in the DEVELOPER card) BEFORE selecting, so the notifier's later Full/Skip memo write
/// preserves it. `label` names the caller (organic vs memo/pin fallback) in the log.
fn organic_auto_tune_select(
    pref: wgpu::PowerPreference,
    label: &str,
) -> Result<(), slint::PlatformError> {
    let (pick, table) = auto_tune_backend(pref);
    // Stash the table on the live memo now (the notifier only overwrites backend/adapter, keeping timings).
    {
        let mut m = gpu_memo_snapshot();
        m.timings = table.clone();
        set_gpu_memo(m);
    }
    match &pick {
        Some(tok) => log_event(&format!("boot: backend timing {table} → picking {tok} ({label})")),
        None => log_event(&format!(
            "boot: backend timing {table} → no candidate produced a device, falling back to ALL backends ({label})"
        )),
    }
    let backends = pick.as_deref().and_then(backends_for_token).unwrap_or_else(wgpu::Backends::all);
    let mut ws = slint::wgpu_29::WGPUSettings::default();
    ws.power_preference = pref;
    ws.backends = backends;
    falcon_backend_selector(ws).select() // v0.9.11: routed through the one hook-carrying constructor
}

// ───────────────────────── M1 (v0.8.73): device-loss survival ─────────────────────────
// The app's texture pipeline shares Slint's FemtoVG wgpu device (captured at RenderingSetup). A device
// loss (driver TDR / reset / update, eGPU unplug) kills the UI renderer too and is NOT recoverable in
// Slint 1.17's Automatic-owned model. The mandate is SURVIVE: latch once, log once, halt the pumps,
// and tell the user to restart via a native prompt (the in-app UI can't paint — the renderer is dead).

/// The action a device-lost signal warrants, decided from the latch's PRIOR value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DeviceLostAction {
    /// First loss: latch it, emit the one log line, raise the restart prompt.
    Latch,
    /// Already latched (a repeat callback / a poll-driven error storm): swallow — no double anything.
    Ignore,
}

/// Pure latch decision, factored so the runtime callback (`Arc<AtomicBool>::swap(true)`) and the unit
/// tests share ONE definition of "first, actionable loss vs a repeat". `was_already_lost` is exactly
/// what `swap(true)` returns.
#[inline]
pub(crate) fn device_lost_action(was_already_lost: bool) -> DeviceLostAction {
    if was_already_lost {
        DeviceLostAction::Ignore
    } else {
        DeviceLostAction::Latch
    }
}

/// The tick's GPU-pump gate, factored so the tick site and the unit test share ONE definition — the
/// tick calls this directly (`if should_halt_gpu_pumps(gpu_lost) { return }`), so inverting or dropping
/// the real gate fails the suite (v0.8.74, M1 audit: the old test asserted a local closure, a tautology
/// that never touched the production predicate). Returns `true` when EVERY GPU pump must be halted this
/// tick: once the shared wgpu device is lost, the whole tick is skipped so a dead renderer never triggers
/// a per-frame submit/create error storm.
#[inline]
pub(crate) fn should_halt_gpu_pumps(gpu_lost: bool) -> bool {
    gpu_lost
}

/// The log line of the first uncaptured out-of-memory error of a storm: the words the line has always started
/// with (rows and readers may match them), then the error's whole text on the same line, its own words and every
/// `source` below them (wgpu's: "Out of Memory", the call and the object's label, the driver's words), line
/// breaks as ` | `, cut at about 800 characters. wgpu's labels in this app, in Slint and in femtovg are fixed
/// words, so the text names no file or folder of the person's.
/// `lost` (18 November 2026, the laptop log, A4): the device-lost latch was already set when the error arrived (the
/// failing call lost the whole device, wgpu called the device-lost callback first): no recovery runs, and the line says
/// so in place of the recovery's words; the start "wgpu uncaptured OUT OF MEMORY — " and the whole error text keep
/// their places.
pub(crate) fn uncaptured_oom_line(e: &(dyn std::error::Error + 'static), lost: bool) -> String {
    const MAX_CHARS: usize = 800;
    let mut parts = vec![e.to_string()];
    let mut below = e.source();
    while let Some(s) = below {
        parts.push(s.to_string());
        below = s.source();
    }
    let text = parts
        .iter()
        .flat_map(|p| p.lines())
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ");
    let text = match text.char_indices().nth(MAX_CHARS) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    };
    let what = if lost {
        "the device was lost with it; no recovery; the restart prompt follows"
    } else {
        "recovering (freeing VRAM, shrinking budgets)"
    };
    format!("wgpu uncaptured OUT OF MEMORY — {what} — {text}")
}

/// The honest device-loss restart prompt. The shared wgpu device is dead, so the in-app Slint card
/// can't paint — this native OS dialog (rfd, already a dep; needs no GPU) is the faithful signal.
/// Blocking + shown once, post-loop, on the main thread (never re-enters the event loop). Best-effort:
/// a dialog failure must never itself crash the clean-exit path.
fn show_device_lost_prompt() {
    let _ = std::panic::catch_unwind(|| {
        // Language packs (round 2): both texts are marked (the description is one line so the
        // checker can read it); the OK button is the system's own.
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(i18n::tr("Falcon — graphics device lost"))
            .set_description(i18n::tr(
                "The graphics device was lost (a GPU driver reset or update, or the GPU was disconnected).\n\nFalcon can't keep rendering and needs to be restarted. Your ratings and picks were saved.",
            ))
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    });
}

/// Set the worker choices before a restored folder can start its first read.
fn apply_reader_settings(settings: &Settings) {
    falcon_decode::set_faster_raw_preview(settings.faster_raw_preview);
    falcon_decode::set_faster_progressive_thumbnails(settings.faster_progressive_thumbnails);
}

fn apply_library_settings(app: &MainWindow, settings: &Settings) {
    app.set_title_bar_way(if (0..3).contains(&settings.title_bar_way) { settings.title_bar_way } else { 1 });
    app.set_menu_glass_way(if (0..3).contains(&settings.menu_glass_way) { settings.menu_glass_way } else { 2 });
    app.set_strip_frame_way(if (0..2).contains(&settings.strip_frame_way) { settings.strip_frame_way } else { 0 });
    app.set_grid_frame_way(if (0..2).contains(&settings.grid_frame_way) { settings.grid_frame_way } else { 0 });
    app.set_roll_tile_w(settings.roll_tile_w);
    app.set_roll_timeline_level(if (0..4).contains(&settings.roll_timeline_level) { settings.roll_timeline_level } else { 0 });
    let (method, descending) = support::decode_sort_spec(&settings.roll_timeline_sort)
        .filter(|(method, _)| matches!(method, SortMethod::Taken | SortMethod::Modified | SortMethod::Created))
        .unwrap_or((SortMethod::Taken, false));
    app.set_roll_timeline_sort_method(method.as_i32());
    app.set_roll_timeline_sort_desc(descending);
    app.set_roll_folder_order_method(settings.roll_folder_order.method.as_i32());
    app.set_roll_folder_order_desc(settings.roll_folder_order.descending);
    app.set_roll_merge_by_time(settings.roll_merge_by_time);
    app.set_roll_hide_helpers(settings.roll_hide_helpers);
    app.set_roll_bar_on_edge(settings.roll_bar_on_edge);
    app.set_roll_helper_notice_shown(settings.roll_helper_notice_shown);
}

fn main() -> Result<(), Box<dyn Error>> {
    #[cfg(windows)]
    let restricted = dll_search::restrict();
    hands_clock::init();
    #[cfg(windows)]
    support::colour_startup();
    // Select/isolate the explicitly built Mac diagnostic before the first log/settings read.
    mac_experiment::prepare()?;
    // v0.8.29 boot instrumentation (always-on, one-time lines, zero steady-state cost) — names the slow
    // launch phase from ANY remote user's falcon.log (field report: an Intel 258V / Arc iGPU box launches
    // in ~5 s where the dev box is ~1 s). `boot_t` anchors every cumulative figure below.
    let boot_t = std::time::Instant::now();
    // The recorder for late pictures: the counts other crates keep, and (a debug build) armed without Diagnostic logging.
    late_frames::register_sources();
    late_frames::arm();
    // The interface thread's tripwire writes to the diagnostic log.
    ui_thread::set_reporter(ui_thread::Reporter { enabled: support::diagnostic_logging_enabled, write: log_event });
    // Read the opt-in before touching diagnostic files. This settings read has no GPU dependency.
    let t_settings = std::time::Instant::now();
    let (mut boot, startup_notes) = diagnostic_log::capture_startup(load_settings);
    let settings_load_ms = t_settings.elapsed().as_millis();
    log_init(boot.diagnostic_logging);
    #[cfg(windows)]
    wgpu::hal::dx12::shipped::observe_load_when(support::diagnostic_logging_enabled);
    #[cfg(windows)]
    if boot.diagnostic_logging && std::env::var_os("FALCON_PACKAGE_SHADER_PROBE").is_some() {
        glass_startup::observe_compilation();
        if let Some(path) = std::env::var_os("FALCON_PACKAGE_SHADER_OUTPUT") {
            wgpu::hal::dx12::shipped::capture_to(path.into())?;
        }
    }
    support::init_writer(); // v0.8.36 (ITEM 1): spawn the durable background writer before any save can enqueue
    support::start_library_ratings(boot.xmp_sync_ratings);
    support::replay_startup_notes(startup_notes);
    // Select the Windows-only wheel test instrument once, before any window receives input.
    #[cfg(windows)]
    log_event(i_slint_backend_winit::winit::falcon_scroll::initialize());
    #[cfg(windows)]
    if !restricted {
        log_event("boot: SetDefaultDllDirectories failed, default DLL search remains active");
    }
    #[cfg(windows)]
    log_event(i_slint_backend_winit::winit::falcon_pump::initialize());
    #[cfg(windows)]
    if boot.diagnostic_logging {
        log_event(&i_slint_backend_winit::winit::falcon_pump::touchpad_line());
    }
    // This run's interface language, before any window or message exists. Owner ruling (4 October):
    // follow the system's preferred languages unless one is chosen in Settings; a change applies at
    // the next start.
    let (system_languages, language) = i18n::init(&boot.language);
    log_event(&format!("boot: language {language} (saved choice {:?}, system {system_languages:?})", boot.language));
    // THE killer line, logged FIRST: everything BEFORE main() — the AV scan window, OneDrive/loader
    // hydration, DLL init — is invisible to an Instant started in main(). GetProcessTimes' creation stamp
    // captures it. Windows-only (the field target); other OSes skip silently. `pre_main_ms` (0 if
    // unavailable) also feeds the "since process create" figure on the first-frame line.
    #[allow(unused_mut)]
    let mut pre_main_ms: u64 = 0;
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let (mut creation, mut exit, mut kernel, mut user) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        // SAFETY: GetCurrentProcess is a pseudo-handle (always valid); the four out-params are valid,
        // separately-owned FILETIME storage. GetProcessTimes writes them and returns Ok/Err only.
        let ok = unsafe {
            GetProcessTimes(GetCurrentProcess(), &mut creation, &mut exit, &mut kernel, &mut user)
        };
        if ok.is_ok() {
            let ticks = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
            // FILETIME = 100 ns ticks since 1601-01-01. Derive "now" in the same epoch from SystemTime
            // (unix ns → 100 ns ticks) + the fixed 1601→1970 offset, so no second Win32 call is needed.
            const EPOCH_1601_TO_1970_100NS: u64 = 116_444_736_000_000_000;
            let now_ticks = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| (d.as_nanos() / 100) as u64 + EPOCH_1601_TO_1970_100NS)
                .unwrap_or_else(|_| ticks(creation));
            pre_main_ms = now_ticks.saturating_sub(ticks(creation)) / 10_000;
            log_event(&format!("boot: {pre_main_ms} ms process-create -> main()"));
        } else {
            log_event("boot: GetProcessTimes failed — pre-main time unavailable");
        }
    }
    log_event(concat!("Falcon v", env!("CARGO_PKG_VERSION"), " starting"));
    // CUDA/nvJPEG MUST init before any wgpu/D3D12 device exists (else nvjpegCreateEx
    // deadlocks). Create it first, standalone; move it onto the detail worker below.
    let t_nv = std::time::Instant::now();
    // v0.9.1 (P5): created as raw NvjpegContext (must precede any D3D12), then wrapped into the
    // ImageDecoder seam (NvJpegDecoder) when each worker is spawned below.
    let nv = NvjpegContext::new();
    let nvjpeg_avail = nv.is_some();
    // v0.9.9 (P6): the platform-neutral "hardware accel decode available" flag. On Windows it IS
    // nvjpeg_avail; on macOS Image I/O is always present (built into the OS), so the accel slot is
    // available with or without nvJPEG. This — NOT nvjpeg_avail — gates the runtime toggle's default,
    // its persistence, and its UI-enabled state, so the ImageIODecoder detail/ROI path is reachable on
    // Mac. `accel_avail == nvjpeg_avail` on Windows (`x || false`), so the trunk is bit-identical.
    let accel_avail = accel_avail_for(nvjpeg_avail, cfg!(target_os = "macos"));
    // G7: a SECOND independent nvJPEG context for the ROI/zoom worker (same must-precede-wgpu
    // rule, hence created here, not lazily). The zoom source decode was ALL-CPU
    // (`decode_full_rgb`) and fought the 16-thread fast pool for cores — the measured >3 s
    // zoom-after-scrub. GPU-decoding the ROI source removes both the ~0.5–1.5 s CPU decode and
    // the pool contention; None (CPU fallback) when CUDA/nvJPEG is unavailable. (nvjpeg_avail, NOT
    // accel_avail: this is literally a second nvJPEG context — always None on Mac, where the ROI
    // accel slot is Image I/O created per-worker below.)
    let nv_roi = if nvjpeg_avail { NvjpegContext::new() } else { None };
    log_event(&format!("boot: nvjpeg probe {} ms (avail={nvjpeg_avail})", t_nv.elapsed().as_millis()));
    log_event(&format!(
        "full-res decode path: {}",
        if cfg!(target_os = "macos") {
            // macOS: Image I/O is the accel slot (Apple media engine JPEG + native HEIC). accel_avail is
            // unconditionally true here; the toggle defaults ON (restored from settings below).
            if accel_avail { "Image I/O hardware (accel toggle default on)" } else { "CPU (accel unavailable)" }
        } else if nvjpeg_avail {
            "nvJPEG hardware (GPU)"
        } else {
            "CPU (no CUDA/nvJPEG)"
        }
    ));

    // v0.8.39 (BOOT ORDER): the GPU memo (below) must be readable BEFORE wgpu instance creation, so the
    // settings LOAD is hoisted here — ahead of its old home in the initial-folder logic. load_settings is a
    // small local JSON read with NO dependency on wgpu / the window / fonts (it only reads config_dir + a
    // warn latch), so a FULL hoist is safe (and avoids reading settings.json twice); `boot` is first *used*
    // much later, unchanged. Only the CUDA/nvJPEG init above must precede any D3D12 device, and this reads
    // no GPU state, so it sits after it.
    log_event(&format!("boot: settings loaded in {settings_load_ms} ms"));
    // v0.9.21 (item 5, one-shot migration): a settings.json whose GPU memo still speaks Windows
    // (vulkan/dx12 backend token or timing table) is meaningless on macOS — discard it AT LOAD so
    // this boot re-tunes organically (Metal) and the next save persists the real measurement (the
    // stale "Measured: (vulkan: no adapter)…" card string disappears). Pure predicate in gpu_bench.rs
    // (`stale_foreign_backend_memo`, unit-tested); no-op on Windows and on a clean Metal memo.
    if support::stale_foreign_backend_memo(
        &boot.gpu_backend,
        &boot.gpu_backend_timings,
        cfg!(target_os = "macos"),
    ) {
        log_event(&format!(
            "boot: discarding Windows-era GPU memo (backend='{}' timings='{}') — re-tuning for this OS",
            boot.gpu_backend, boot.gpu_backend_timings
        ));
        boot.gpu_backend.clear();
        boot.gpu_adapter.clear();
        boot.gpu_backend_timings.clear();
    }
    // v0.8.169 (item 7): seed the HEIC lane cap from the persisted setting HERE — before
    // `hwheic::probe_and_arm()` below prints the `heic hw:` line that states which cap is live.
    // Ordering is the whole point: the probe's line reads `support::heic_lane_cap()`, so seeding it
    // after the probe would make that line say UNCAPPED on a run the setting caps, which is exactly
    // the U15 dishonesty the line was written to prevent. The env lever still wins inside
    // `heic_lane_cap` whatever this stores, so the precedence is unaffected by the order.
    // v0.8.171: through `heic_lane_cap_from_settings`, which is where an ABSENT key becomes the
    // new default of 4 and an EXPLICIT one — including an explicit Uncapped — is obeyed.
    // v0.8.172 (G10): …with the WITNESS, because v0.8.169 wrote an explicit `0` to every install
    // that ran it and a `0` with no witness is that artefact rather than a choice. The line is
    // emitted only when something actually moved, from the EARLY read, so it lands above the
    // `heic hw:` boot line that quotes the resulting cap.
    let lane_cap_boot =
        support::heic_lane_cap_from_settings(boot.heic_lane_cap, boot.heic_lane_cap_set);
    if support::heic_lane_cap_migrates(boot.heic_lane_cap, boot.heic_lane_cap_set) {
        log_event(&support::lane_cap_migration_line(boot.heic_lane_cap, lane_cap_boot));
    }
    support::set_heic_lane_cap(lane_cap_boot);
    // v0.8.171 (OWNER RULING): the speed-priority arm, seeded from the same early read for the same
    // reason — the router asks it per decode, and the first HEIC of a restored folder can be decoded
    // before the main settings apply runs.
    support::set_heic_speed_priority(boot.heic_speed_priority);
    // v1.0.0-rc TAIL (OWNER RULING, CMYK): the lever lives in falcon-decode (the decode that reads
    // it is there), seeded from settings.json exactly as its neighbour above is.
    falcon_decode::set_cmyk_os_route(boot.cmyk_os_route);
    apply_reader_settings(&boot);
    // 2026-10-26 (round 2a): the saved mode and the battery switch, seeded from the same early read
    // and for the same reason — the first tick consults them, and a session must never spend its
    // opening seconds in a mode the settings file does not describe. `set_saved_mode` owns the range
    // clamp, so a hand-edited file cannot mount a fifth state (see `mode_from_settings`). The early
    // read has already run the Efficiency migration (`normalize_loaded_settings`).
    support::set_saved_mode(i32::from(boot.mode));
    support::set_battery_power_saver(boot.battery_power_saver);

    // Prefer the high-performance (discrete) GPU. On a hybrid NVIDIA + Intel-iGPU
    // machine Slint's default adapter pick (no power preference) can land on the
    // integrated GPU while the display is driven by the discrete card — a cross-adapter
    // setup that crashed under our large full-res texture uploads (it never crashed on
    // single-GPU machines). Respect an explicit WGPU_POWER_PREF override if the user set one.
    // Glass trial: its own small file is read before the backend is chosen, because the window's first
    // swapchain is made copyable (the glass's source) only when the new glass is chosen.
    glass_trial::read_at_launch();
    let pref = wgpu::PowerPreference::from_env().unwrap_or_else(default_power_pref);
    log_event(&format!("wgpu adapter power preference: {pref:?}"));
    // A fresh WGPUSettings with our power preference + an EXPLICIT backend mask. We always set `.backends`
    // ourselves rather than trust the default seed: WGPUSettings::default() seeds it from
    // Backends::from_env(), and WGPU_BACKEND=auto parses to the EMPTY set there (unknown token → no
    // backends at all). Used for the CONSTRAINED (env/pin/memo) single-backend select; the organic/fallback
    // path builds its own equivalent settings inside `organic_auto_tune_select`.
    let mk_wgpu_settings = |backends: wgpu::Backends| {
        let mut ws = slint::wgpu_29::WGPUSettings::default();
        ws.power_preference = pref;
        ws.backends = backends;
        ws
    };
    // v0.8.43: backend-selection precedence — env override > UI override (pin) > memo > organic (pure logic
    // in gpu_bench.rs). (1) WGPU_BACKEND=<name> = a one-off diagnostic override (memo/pin untouched);
    // (2) WGPU_BACKEND=auto = total reset (clear memo, re-tune); (3) the DEVELOPER card's persistent pin;
    // (4) a memoized backend; (5) else AUTO-TUNE (probe candidates, keep the fastest). The organic action is
    // now the auto-tune, not a bare all-backends select.
    let benv = parse_backend_env(std::env::var("WGPU_BACKEND").ok().as_deref());
    // Sanitise the persisted UI pin up front: an unrecognised/corrupt token can't constrain anything, so
    // ignore it (fall through to the memo/organic) rather than let it strand the boot.
    let over = {
        let raw = boot.gpu_backend_override.clone().unwrap_or_default();
        let t = raw.trim();
        if t.is_empty() {
            String::new()
        } else if backends_for_token(t).is_some() {
            t.to_string()
        } else {
            log_event(&format!("boot: DEVELOPER backend pin '{t}' unrecognised — ignoring it"));
            String::new()
        }
    };
    let plan = {
        let p = plan_backend(&benv, &over, &boot.gpu_backend);
        // an unrecognised/corrupt memo token can't constrain anything → treat it as an organic re-tune
        if let BackendPlan::Memoized(ref name) = p {
            if backends_for_token(name).is_none() {
                log_event(&format!("boot: memoized backend '{name}' unrecognised — auto-tuning"));
                BackendPlan::Organic { clear_memo: true }
            } else {
                p
            }
        } else {
            p
        }
    };
    match &plan {
        BackendPlan::EnvForced(name) => {
            log_event(&format!("boot: backend override from env: {name} (diagnostic; memo + pin preserved)"))
        }
        BackendPlan::Pinned(name) => {
            log_event(&format!("boot: backend pinned={name} (DEVELOPER override; UI Auto / WGPU_BACKEND=auto re-tunes)"))
        }
        BackendPlan::Memoized(name) => {
            log_event(&format!("boot: backend memoized={name} (settings; WGPU_BACKEND=auto re-tunes)"))
        }
        BackendPlan::Organic { clear_memo } => log_event(if *clear_memo {
            "boot: WGPU_BACKEND=auto — clearing GPU memo, auto-tuning backends"
        } else {
            "boot: no GPU memo/pin — auto-tuning backends (will memoize the fastest)"
        }),
    }
    // Seed the SINGLE live memo source (v0.8.41: a process-global in gpu_bench.rs, no longer threaded through
    // every save). On an explicit reset (auto / corrupt memo) start EMPTY so a crash before the notifier
    // leaves the memo reset; otherwise carry the loaded values through — INCLUDING the timing table (v0.8.43)
    // so a memoized/pinned boot keeps the last measurements to show in the card. Read by build_settings +
    // stamped by save_settings on every save; rewritten by the RenderingSetup notifier after a selection.
    set_gpu_memo(if matches!(plan, BackendPlan::Organic { clear_memo: true }) {
        GpuMemo::default()
    } else {
        GpuMemo {
            backend: boot.gpu_backend.clone(),
            adapter: boot.gpu_adapter.clone(),
            timings: boot.gpu_backend_timings.clone(),
        }
    });
    let t_wgpu = std::time::Instant::now();
    let memo_write = match &plan {
        // ORGANIC = AUTO-TUNE: probe candidates, constrain Slint to the fastest (all-backends if none).
        BackendPlan::Organic { .. } => {
            organic_auto_tune_select(pref, "organic")?;
            select_outcome(&plan, true).memo_write
        }
        // CONSTRAINED (env / pin / memo): one single-backend select. Slint's own fail-fast adapter probe
        // (any_wgpu29_adapters_with_gpu) then inits ONLY that stack — the whole point of the memo/pin.
        _ => {
            let first_backends = match &plan {
                BackendPlan::EnvForced(name) => backends_for_token(name)
                    .or_else(|| wgpu::Backends::from_env().filter(|b| !b.is_empty()))
                    .unwrap_or_else(wgpu::Backends::all),
                BackendPlan::Pinned(name) | BackendPlan::Memoized(name) => {
                    backends_for_token(name).unwrap_or_else(wgpu::Backends::all)
                }
                BackendPlan::Organic { .. } => unreachable!("organic handled above"),
            };
            let sel1 = falcon_backend_selector(mk_wgpu_settings(first_backends)).select(); // v0.9.11: the one hook-carrying constructor
            let outcome = select_outcome(&plan, sel1.is_ok());
            match sel1 {
                Ok(()) => {}
                // FALLBACK: a stale/dead memoized backend OR a dead DEVELOPER pin must never brick a boot.
                // Slint's select() returns Err WITHOUT setting the platform when no adapter exists for the
                // requested backends, so a second select() is safe — and v0.8.43 makes it RE-TUNE (probe +
                // pick fastest) rather than blindly take all backends. select_outcome already set memo_write
                // to Full, so the notifier re-memoizes from this re-tuned result.
                Err(e) if outcome.retry_organic => {
                    log_event(&format!(
                        "boot: WARNING constrained backend select FAILED ({e}) — re-tuning across all backends"
                    ));
                    organic_auto_tune_select(pref, "memo/pin fallback")?;
                }
                // env-forced failure is unrecoverable here — propagate (as the pre-v0.8.39 `?` did).
                Err(e) => return Err(e.into()),
            }
            outcome.memo_write
        }
    };
    log_event("wgpu backend selected");
    log_event(&format!(
        "boot: wgpu backend selected in {} ms (cumulative {} ms)",
        t_wgpu.elapsed().as_millis(),
        pre_main_ms + boot_t.elapsed().as_millis() as u64
    ));
    // v0.8.148 (E5): the HARDWARE HEIC CAPABILITY PROBE. On its own thread — it creates a D3D11
    // video device and a wgpu device, neither of which belongs on a boot's critical path — and
    // deliberately HERE, after the backend selection has finished, so the auto-tune's own timing
    // probes are not measuring a box that is simultaneously building another device. Its verdict is
    // one line either way, and a box that answers "no" is the app exactly as v0.8.147 shipped it.
    hwheic::probe_and_arm();

    let t_win = std::time::Instant::now();
    let app = MainWindow::new()?;
    dialog_stack::wire(&app); // the dialog stack's facts, before any binding reads them (dialog_stack.rs)
    photo_menu::wire(&app); // the photo menu's door and its rows' callback, before any binding asks it (photo_menu.rs)
    log_event(&format!("boot: MainWindow::new in {} ms", t_win.elapsed().as_millis()));
    // A7 batch 2 (K2b): the big panels' block slots, before any panel can open and push into them.
    glass_trial::init_big_glass(&app);
    glass_registry::init(&app);
    glass_trial::init_tb_glass(&app);
    // The first window has just registered Slint's bundled languages and guessed one from the
    // system; replace the guess with this run's choice before anything is drawn.
    i18n::select_for_slint();

    // Bundle Inter (SIL OFL — see assets/fonts/Inter-OFL.txt) so the app renders in the SAME font as the
    // Figma design system → design⇄code consistency on ANY machine, no OS install needed. (Temporary
    // choice; the family is a single `default-font-family` swap away.) MUST run AFTER MainWindow::new()
    // initialised the Slint platform — `shared_collection()` panics ("platform not initialized") if called
    // earlier. Registered before `run()`, so the first render already resolves `default-font-family:"Inter"`.
    {
        let mut fonts = slint::fontique_010::shared_collection();
        for face in [
            &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..],
            &include_bytes!("../assets/fonts/Inter-Medium.ttf")[..],
            &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..],
            &include_bytes!("../assets/fonts/Inter-Bold.ttf")[..],
        ] {
            let blob = slint::fontique_010::fontique::Blob::new(std::sync::Arc::new(face.to_vec()));
            let _ = fonts.register_fonts(blob, None);
        }
        // Language packs: Chinese characters use the system's Simplified Chinese font, not whichever
        // Han font the system would guess, unless the computer's languages call for another Han
        // font (i18n::han_font_code). Settings → Language shows "简体中文" in every language.
        let han_code = i18n::han_font_code(i18n::running_code(), &system_languages);
        let han = i18n::apply_han_fallback(&mut fonts, han_code);
        if !han.is_empty() {
            log_event(&format!("boot: Han characters fall back to {han:?}"));
        } else if !han_code.is_empty() {
            log_event("boot: no Simplified Chinese system font found; Han characters use the system's choice");
        }
    }

    // Boot an empty model; argv uses the SAME asynchronous open path as a drop.
    // The old pre-run scan opened every PNG and sorted the entire shoot before the
    // window could paint. Folder state is now loaded once, by apply_scan, after run.
    // Keep argv unprobed here: even exists()/is_dir() can block on a network path.
    let launch_target = if mac_experiment::fixture_only() {
        mac_experiment::fixture()
    } else {
        std::env::args_os().nth(1).map(PathBuf::from)
    };
    let init_vec: Vec<Shot> = Vec::new();
    let len0 = 0;
    let start0 = 0;
    let cloud0 = 0;
    // What belongs to one folder lives in that folder's row (`folder_table::FolderTable`): at launch
    // the one row is "no folder open". `apply_scan` lands the row with the list; every reader asks
    // `folders.row()` where it reads, so nothing holds on to a folder that was left.
    let folders = Rc::new(folder_table::FolderTable::new());
    // v0.8.85: the FOLDER-AWARE thumbnail number-chip plan (see support::plan_from_shots). Seeded from
    // the empty model here; rebuilt inside apply_scan on every folder swap (open/drop/argv, re-sort,
    // delete/recover/move) so the chip's per-file column choice never lags the visible file set. Read
    // by the filmstrip/grid/Selection tile builds (make_film_item) through the folder's row
    // (`folder_table::FolderRow::tile_plan`, seeded from an empty list when a row is made).

    // The shot list is swappable (drag-drop / argv). Workers take a cheap snapshot
    // (Arc clone) per job; a `generation` counter invalidates in-flight frames decoded
    // for a folder that has since been replaced. `len_atomic` is the live shot count.
    // The list and each photo's id are one unit behind this lock (`identity::LiveList`): a landing
    // installs both together, in the critical section that bumps `generation`. `lock().clone()` is
    // still a snapshot of the list. The boot list lands in its row through the same door as every
    // later list (`FolderRow::land_list`), so no list is ever on screen without its ids.
    let shots: Arc<Mutex<identity::LiveList>> = {
        let landing = folders.row().land_list((&[], &identity::ShotIndex::default()), &init_vec);
        Arc::new(Mutex::new(identity::LiveList::new(Arc::new(init_vec), landing.index)))
    };
    let len_atomic = Arc::new(AtomicUsize::new(len0));
    // F2b: worker-visible per-shot base-orientation cache — read once per shot per folder instead of
    // re-opening + re-parsing EXIF on every fast/thumb/EXIF decode. Seeded for the initial folder (gen 0).
    // v0.9.4 (§66/P4a): the per-shot-metadata subsystem — one struct owning the nine per-shot stores
    // (orient_cache + shot_gamut + wb + exif + dims + cloud_tagged) whose folder-swap clearing/reseeding is
    // now `meta.on_folder_swap()` (was seven scattered apply_scan lines). `orient_cache` is seeded here as
    // before (reset(0, len0)); `cloud_tagged` is seeded from the initial scan tags just below. The
    // worker-shared `orient_cache` Arc clones out at each spawn (meta itself is Rc, UI-thread-only).
    let meta = Rc::new(meta::PerShotMeta::new(len0));
    let raw_mode = Arc::new(AtomicBool::new(false));
    // Colour-managed DISPLAY target (0 sRGB / 1 Display P3 / 2 Adobe RGB / 3 Rec.2020 / 4 Custom /
    // 5 DCI-P3 / 6 P3 gamma 2.2). The detail +
    // ROI decode workers convert each frame from its SOURCE gamut into this one before upload, so a
    // wide-gamut file shows correctly (and a calibrated WCG monitor with OS colour-management OFF is
    // matched by choosing its gamut here). Read per-decode by those workers; 0 = no conversion.
    let output_gamut = display_colour::output_gamut_cell();
    // RAW-develop-mode epoch: bumped whenever the RAW toggle flips, so an in-flight
    // develop started in the old mode is rejected by the tick instead of repopulating
    // the cache with a stale-mode frame.
    let det_epoch = Arc::new(AtomicU64::new(0));
    // single full-res worker is busy (one decode in flight) — the tick only feeds it the
    // next windowed full-res job when idle (full-res-first prefetch, chase-latest).
    let det_busy = Arc::new(AtomicBool::new(false));
    // v0.8.99 (H4): …and whether the job in flight is a NON-ACCELERATED, CPU-bound full decode —
    // HEIC/PNG/TIFF and friends, i.e. the one thread the user is waiting on while 18 pool workers
    // decode the prefetch window around it. Written by the detail worker at job start, cleared on
    // every exit path; read by the tick to extend the G7 window collapse (support::
    // collapse_fast_window). Always false for an nvJPEG-served JPEG, so pure-JPEG folders on this
    // machine behave exactly as they did in v0.8.98.
    let det_cpu = Arc::new(AtomicBool::new(false));

    // Fast-tier scrub resolution. §43: ALWAYS window-adaptive — step_adaptive_res retargets this
    // to the window long side (up to ~4 K) each tick, debounced; the boot value is the screen so
    // the first frames are right-sized before the first tick. Workers read this atomic per-job so
    // a resize takes effect live.
    let boot_dim = boot_scrub_dim_for(screen_long());
    let adapt_max = adapt_max_for(screen_long());
    let scrub_dim_atomic = Arc::new(AtomicU32::new(boot_dim));
    // v0.9.3 (§66) SCREEN SHADOW-COMPARE (deviation from the plan's cutover — recorded): the plan
    // assumed winit's monitor was live at boot, but `current_monitor()` is empirically None before
    // `app.run()` (the window isn't created until run — verified), and GetSystemMetrics is what sizes
    // the window + boot scrub res pre-show. So the seam is NOT deleted this round; instead a post-show
    // one-shot logs the winit primary size beside the GetSystemMetrics one, mirroring the vram/ram
    // shadow lines. Cutover criterion recorded in PLAN §66 (N≥10 field boots, exact-match for screen).
    let screen_win_phys = screen_phys_primary();
    {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(600), move || {
            if let Some(a) = aw.upgrade() {
                let (ww, wh) = current_monitor_phys_wh(&a); // post-show: the window's monitor (winit)
                let (gw, gh) = screen_win_phys; // boot: GetSystemMetrics primary
                // v0.9.59 (S2 ruling 7, cosmetic): this line claimed "GetSystemMetrics
                // authoritative" on macOS, where `screen_phys_primary()` returns (0,0) by contract
                // and the real pre-show source is now the NSScreen probe. The WINDOWS line stays
                // byte-identical (it only moved under a cfg attribute); the Mac arm names what it
                // actually compared.
                #[cfg(windows)]
                {
                    let m = ww == gw && wh == gh;
                    log_event(&format!(
                        "shadow-probe: screen win={gw}x{gh} winit={ww}x{wh} match={m} (GetSystemMetrics authoritative; winit cutover deferred — pre-run monitor None)"
                    ));
                }
                #[cfg(target_os = "macos")]
                {
                    let _ = (gw, gh); // (0,0) on macOS by the screen_phys_primary contract
                    let (pw, ph) = support::mac_screen_probe().map(|s| s.full).unwrap_or((0, 0));
                    let m = ww == pw && wh == ph;
                    log_event(&format!(
                        "shadow-probe: screen pre-show={pw}x{ph} winit={ww}x{wh} match={m} (NSScreen mainScreen pre-show probe vs the window's OWN monitor — winit authoritative)"
                    ));
                }
                #[cfg(not(any(windows, target_os = "macos")))]
                {
                    let m = ww == gw && wh == gh;
                    log_event(&format!(
                        "shadow-probe: screen win={gw}x{gh} winit={ww}x{wh} match={m}"
                    ));
                }
                // v0.9.10 wave 2 (macOS screen-size cutover): winit now has a real monitor (pre-`run`
                // it was None — the v0.9.7 (0,0) contract), so cache its PHYSICAL size as the screen
                // source. From here `screen_long()` returns the true panel long side, so the tick's live
                // `adapt_max_for(screen_long())` lifts the adaptive scrub ceiling off the 2880 fallback,
                // and `bench_tiers` (read live at each bench trigger) brackets the real screen. First
                // sane probe wins; an insane/None monitor leaves the fallback (never a panic). The
                // Windows shadow-probe line above is untouched — §66 shadow-compare keeps functioning.
                // v0.9.59 (S2 ruling 6): AUTHORITATIVE — this reads the window's OWN monitor, so it
                // overrides the pre-show NSScreen seed (which names the main screen and can be the
                // wrong one on a multi-display desk). See `mac_screen_replaces`.
                #[cfg(target_os = "macos")]
                if set_mac_screen(ww, wh, a.window().scale_factor(), true) {
                    log_event(&format!("screen probe (macOS): {ww}x{wh} → scrub/tier re-derived"));
                }

                // v0.9.21 (item 1): one-shot IME opt-out after show. Slint's winit backend may
                // (re-)allow IME around focus changes; keyboard culling wants COMPOSED input OFF so
                // every unmodified printable key arrives as a plain KeyboardInput (with Pinyin
                // active, macOS otherwise composes them and the stage FocusScope starves — the
                // owner-confirmed "keyboard dead under CJK input" root cause). The two real text
                // fields re-enable IME via the set-ime focus observers (main_window.slint), and the
                // `keys` scope's own observer re-asserts OFF whenever it regains focus.
                #[cfg(target_os = "macos")]
                {
                    a.window().with_winit_window(|w| w.set_ime_allowed(false));
                    support::set_ime_allowed_flag(false); // mirror for the starvation diagnostic gate
                }
                // v0.9.21 (item 2, owner ruling A+): tag the CAMetalLayer to MATCH the output gamut
                // FIRST, then run the probe — the probe line below then records the POST-TAG state,
                // so the next tester log proves the tag landed.
                // v0.9.14 ColorSync layer probe: log one greppable line naming the colour space
                // attached to the wgpu/FemtoVG CAMetalLayer Slint renders into. Fully defensive
                // (any nil/missing step → "probe failed (<step>)").
                #[cfg(target_os = "macos")]
                {
                    match mac_ns_view_of(a.window()) {
                        Some(view) => {
                            support::apply_metal_layer_colorspace(view, a.get_output_gamut());
                            support::probe_metal_layer_colorspace(view);
                            // v0.9.21 (item 3): center the traffic-light cluster in the 44px bar
                            // (bar height read from the ONE slint source, root.titlebar-h — the
                            // cross-crate single-sourcing rule). Re-asserted on Resized/fullscreen
                            // transitions by the winit hook; logs once at boot.
                            // v0.9.59 (S3): + the horizontal equalization, clamped against the SAME
                            // live titlebar-leading-inset property the .slint bar reserves.
                            // v0.9.65 (mac fullscreen chrome): + the POSTURE, applied first — in
                            // native fullscreen the cluster is adopted into the app's own bar so
                            // AppKit's auto-revealing strip has nothing of ours to show. Boot is
                            // normally a windowed pass (posture Released = assert nothing), but a
                            // restore into fullscreen must not be a special case, so it runs here
                            // exactly as it does on every later edge.
                            if a.get_native_window_controls() {
                                support::apply_mac_window_chrome(
                                    view,
                                    a.get_immersive(),
                                    a.get_titlebar_h() as f64,
                                    a.get_titlebar_leading_inset() as f64,
                                );
                                // OWN THE EDGE. Arm the main window's notifications
                                // (`window_chrome::MAC_WINDOW_BUTTON_MOMENTS`) now that a real window
                                // exists: the full-screen ends re-run the posture pass AFTER AppKit's
                                // transition completes rather than only on the `Resized` that races it,
                                // and the key, main and Dock moments place the buttons again by the
                                // posture the last pass settled (remembered, not read again). The
                                // chrome pass above runs FIRST so the observer's replayed inputs are
                                // never empty. Idempotent; a failure logs, and the buttons are then
                                // placed only by the other callers of the pass (every `Resized`,
                                // Falcon's own full-screen edges, and its full-screen poll: a pass at
                                // each due check while the Mac's own full screen is on, about four a
                                // second and more often during a change Falcon asked for, and one
                                // pass when the system ends the full screen while Falcon's own full
                                // screen is on).
                                support::install_mac_fullscreen_observers(view);
                            }
                        }
                        None => log_event("metal layer colorspace: probe failed (no ns_view)"),
                    }
                }
            }
        });
    }
    // Fast-tier sampling mode (§43 Fast View): true = supersample (decode the DCT stop AT/ABOVE
    // scrub_dim, then downscale — sharp), false = subsample (decode one stop BELOW, no downscale —
    // fast). Read per-job.
    let fast_super = Arc::new(AtomicBool::new(true));
    // B1 (v0.7.6): produce the frosted-glass blur mip in the PARALLEL decode pool (default) instead
    // of on the SERIAL upload thread, which browse_cost proved was the maximized-4K throttle. Read
    // per job by BOTH the pool workers and the upload thread; a dev toggle flips it live. Seeded
    // from the boot settings so frame 0 already uses the persisted choice.
    let async_blur = Arc::new(AtomicBool::new(boot.async_blur));
    // A3 (§61): frost-from-thumb. When on (default), a fast decode sources its 160 px frosted-blur mip
    // from the shared thumb-derived `frost_map` instead of downscaling the whole ~44.8 MB frame (the
    // ~20% pool tax). Read per job by the POOL workers (a live dev flip takes effect at once); the
    // thumb workers write the map unconditionally, so a flip to ON finds it already warm. Seeded from
    // the boot settings so frame 0 already honours the persisted choice.
    let frost_thumb = Arc::new(AtomicBool::new(boot.frost_thumb));
    // v0.8.0 rotation: honor the EXIF Orientation tag (default ON; no Settings UI row yet — stage
    // 1b adds it). Read per job by the decode/thumb/exif workers (OFF skips even the header read,
    // returning base 0) and mirrored into the tick's RotState for the compose sites. Boot-applied;
    // a settings.json edit takes effect next launch (caches are cold then anyway).
    let auto_orient = Arc::new(AtomicBool::new(boot.auto_orient));
    // v0.7.7 (§57): the RAM keep-alive cache flag. UI-thread-only (unlike async_blur, no worker
    // reads it), but kept as an Arc<AtomicBool> for parity with async_blur and a stable clone into
    // the tick closure; it is consulted at the L2 deposit + hit sites (worst case a mid-flight flip
    // leaves some entries lingering until the next clear — harmless).
    // v0.9.23 (one-pool): `&& l2_allowed()` pins the EFFECTIVE gate false on macOS (non-classic) —
    // unified memory: the CPU byte-cache would double-book the pool the Metal working-set budget
    // governs. The PERSISTED setting is untouched (the platform override never writes user prefs);
    // all three write sites AND with the same predicate. Windows: `l2_allowed()` is a constant
    // `true` — byte-identical behaviour. The honest boot log rides the pool-construction site.
    let ram_l2 = Arc::new(AtomicBool::new(boot.ram_l2 && l2_allowed()));
    // v0.7.9 (§60 levers): ONE dev flag gates BOTH Lever 2 (the tick's velocity-scaled detail burst)
    // and Lever 1 (the upload thread's fast-lane priority). Default ON; persisted like ram_l2. OFF =
    // pre-v0.7.9 behaviour (arrival-order uploads + settle-only neighbor burst). Read per landing by
    // the tick and per job by the upload thread, so a live flip takes effect immediately.
    let detail_sched = Arc::new(AtomicBool::new(boot.detail_sched));
    // Mirror of zoom_sharp_active() the upload thread reads: while zoomed always-sharp browse is live
    // the DETAIL tier IS the display path (§43), so the thread reverts to arrival order (no fast
    // preemption) rather than starving it. Written each tick, read per job. Seeded false (no zoom).
    let upload_zoom_sharp = Arc::new(AtomicBool::new(false));
    // Live fast-tier decode throughput (successful decodes since the last perf log) — the in-app
    // counterpart to the scrub spike's frames/s, so the fix can be A/B'd against the log line.
    let fast_decodes = Arc::new(AtomicUsize::new(0));
    // A3 (§61): fast-tier frost-mip MISSES since the last perf log (the map was consulted — frost_thumb
    // on — but the thumb-derived mip wasn't there yet, so the frame was downscaled). Incremented per
    // job by the POOL workers; surfaced as `fmiss=` on the perf line for the user's A/B feel-test.
    // v0.8.106: a mip that IS parked but describes a different colour space than this frame counts
    // here too (`tick::frost_mip_hit` rejects it and the pool pays the same whole-frame downscale) —
    // the counter measures "the pool had to build the mip itself", which is what it is read for.
    let frost_misses = Arc::new(AtomicUsize::new(0));
    // With adaptive hi-res ON, the full-res BASE decodes to `detail_cap` — screen-size on a weak
    // card (the zoomed region loads separately as a tile), or up to 8192 on a capable card (a
    // normal source then decodes in FULL, no tiling, and an 8 K base on a 4 K screen is downsampled
    // to fit = free SSAA). OFF → the user's manual RES_LIMIT (whole image). `roi_base` is the floor.
    let roi_base = screen_long().clamp(2560, 4096);
    let roi_busy = Arc::new(AtomicBool::new(false)); // one region decode in flight at a time
    // Fix round 2 (`CS-77`): each view's most recent completed zoom decode time (single, Compare).
    let roi_decode_ms: support::RoiDecodeMs = Arc::new([AtomicU32::new(0), AtomicU32::new(0)]);
    // RoiZoom.failed holds file errors from the zoom worker. Memory refusals follow the source receipt.
    // VRAM byte budgets + prefetch window + adaptive-hi-res tier — sized from the GPU's actual VRAM
    // (bigger card → bigger budget + higher detail_cap → fuller decodes, more cached, smoother),
    // then SHRINK if a guarded upload still OOMs. `actual_vram` is kept so the dev "simulate VRAM"
    // control can restore Auto and so the OOM recovery can re-derive a safe floor.
    let vram_dxgi = vram_budget_bytes();
    let actual_vram = vram_dxgi.unwrap_or(FALLBACK_VRAM);
    // v0.9.3 (§66) VRAM SHADOW-COMPARE (no cutover this round): DXGI DedicatedVideoMemory stays
    // AUTHORITATIVE. wgpu exposes NO VRAM byte count, so the portable candidate is a documented n/a stub
    // on Windows and tier_match is n/a. Boot-only line → the cutover-readiness field data (PLAN §66).
    // v0.9.8 (issue 5): the source label is per-OS — the old hard-coded `dxgi=` mislabelled the
    // Mac boot line (the tester saw `dxgi=12884901888` = 24 GB/2). Name the real source per platform.
    // v0.9.23 (one-pool): the mac source is now WHAT ACTUALLY SERVED — "metal-ws"
    // (recommendedMaxWorkingSetSize) on the elastic path, "sysctl-ram/2" under the classic hatch or
    // a failed Metal read (MAC_VRAM_SRC is written by the vram_budget_bytes() call above).
    #[cfg(target_os = "macos")]
    let vram_src = MAC_VRAM_SRC.get().copied().unwrap_or("sysctl-ram/2");
    #[cfg(not(target_os = "macos"))]
    let vram_src = "dxgi";
    log_event(&format!(
        "shadow-probe: vram {vram_src}={} portable=n/a tier_match=n/a",
        vram_dxgi.map(|b| b.to_string()).unwrap_or_else(|| "unqueryable".into())
    ));
    let t0 = budgets_for_vram(actual_vram, roi_base);
    let fast_budget = Rc::new(Cell::new(t0.fast));
    let detail_budget = Rc::new(Cell::new(t0.detail));
    let prefetch_ahead = Rc::new(Cell::new(t0.ahead));
    let prefetch_behind = Rc::new(Cell::new(t0.behind));
    // Adaptive-hi-res tier state (live: the dev sim-VRAM control + OOM recovery rewrite these).
    let detail_cap = Rc::new(Cell::new(t0.detail_cap)); // base/fit decode cap when ROI on (≥ roi_base)
    let roi_max = Rc::new(Cell::new(t0.roi_max));        // zoom-tile cap
    let roi_ss = Rc::new(Cell::new(t0.ss));              // zoom-tile super-sample factor
    // Full-res decode cap, read per-job by the detail worker (detail_cap on / RES_LIMIT off).
    let detail_dim_atomic = Arc::new(AtomicU32::new(t0.detail_cap));
    // The "ideal" tier the OOM recovery should climb BACK to once VRAM pressure clears (#4 — the
    // recovery was a one-way ratchet, permanently degrading the whole session on a single transient
    // OOM). Set at startup and rewritten by the dev Simulate-VRAM control, so an upward recovery
    // restores to whatever tier the *current* card/sim warrants — not a hardcoded one.
    let vram_target = Rc::new(Cell::new(t0));
    // Wall-clock of the last OOM the recovery processed; gates the upward restore (see the constant).
    let last_oom = Rc::new(Cell::new(Instant::now()));
    log_event(&format!(
        "VRAM {} MB → fast {} / detail {} MB; prefetch {}+{}; detail_cap {} roi_max {} ss {}",
        actual_vram / 1_000_000,
        t0.fast / 1_000_000,
        t0.detail / 1_000_000,
        t0.ahead,
        t0.behind,
        t0.detail_cap,
        t0.roi_max,
        t0.ss,
    ));
    // v0.8.167 — THE HEIC READBACK SHAPE, stated at boot beside the budget it is derived from.
    //
    // WHAT THIS LINE IS NOT. v0.8.166 printed a `publish:` line here about renderer-side band
    // slicing; the 08-06 audit reverted that wholesale (the arrival frame SAMPLES the published
    // texture, so no amount of slicing lets it start earlier) and the line went with the code it
    // described. What SURVIVED the revert is the other half of WAVE 2: the HEIC assembly's readback
    // is pipelined against its own unpack, on the ASSEMBLY device, which Slint's queue never
    // touches — measured −20 % on full-res HEIC.
    //
    // `vram_budget_bytes()` is the SAME number the caches above size themselves from — dedicated
    // VRAM on a discrete card, `SharedSystemMemory/4` on an integrated one — so a shared-memory box
    // narrows the band without a second, drifting notion of "weak" (L42: the datum that answers the
    // question is already in scope; do not re-derive it from a name). `actual_vram` is that number
    // with the boot fallback already applied, which is what the caches were sized from a few lines
    // above — asking `vram_budget_bytes()` a second time would let this decision disagree with
    // theirs on a box where the query fails.
    //
    // U15 honesty: it says which arm is LIVE, not which one is compiled, and it is printed on every
    // box because the lever is read on every box — a run with no hardware lane simply never reaches
    // the readback it describes, which the `heic hw:` line above already states.
    {
        let target = falcon_gpu::band::set_target_bytes(Some(actual_vram));
        if falcon_gpu::band::armed() {
            log_event(&format!(
                "heic readback: PIPELINED — the assembly device's copy back to the CPU crosses the \
                 bus as {} MiB bands, with band k+1's DMA in flight while band k is unpacked, so \
                 the span is max(DMA, unpack) instead of DMA + unpack and the peak host-visible \
                 allocation is 2 bands instead of the whole picture (~195 MB at 48 MP). Readbacks \
                 at or under {} MiB stay whole. FALCON_HEIC_READBACK_BANDS=0 reverts to the \
                 v0.8.165 one-shot readback.",
                target / (1 << 20),
                falcon_gpu::band::BAND_FLOOR_BYTES / (1 << 20),
            ));
        } else {
            log_event(
                "heic readback: WHOLE — FALCON_HEIC_READBACK_BANDS=0 is set, so the assembly \
                 device copies the finished picture back in one DMA and then unpacks it, serially \
                 (the v0.8.165 shape). This is the A/B arm, not the product default.",
            );
        }
    }
    // Set by the wgpu uncaptured-error handler when a VRAM out-of-memory slips past the guarded
    // upload paths (the hot fast-frame upload is unguarded for speed, and Slint's own renderer can
    // allocate too). The tick acts on it — frees VRAM + shrinks budgets — instead of the process
    // panicking. This is the definitive crash-proofing for an OOM on a memory-constrained card.
    let vram_oom = Arc::new(AtomicBool::new(false));
    // M1 (v0.8.73): device-loss survival latch. Set ONCE (terminal — no recovery) by the SHARED wgpu
    // device's device-lost callback (installed at RenderingSetup) on a TDR / driver reset / driver
    // update / eGPU unplug. The app's texture pipeline shares Slint's FemtoVG device (captured from
    // GraphicsAPI::WGPU29), so a loss kills the UI renderer too and is NOT recoverable in Slint 1.17's
    // Automatic-owned model (no device re-setup path). Honest tier = SURVIVE: the tick reads this to
    // halt every GPU pump + quit the loop, the uncaptured-error handler reads it to silence the per-op
    // error storm, and the post-run() flush + native restart prompt read it. Standalone liveness flag
    // (no data payload published alongside) ⇒ Relaxed, mirroring vram_oom.
    let gpu_lost = Arc::new(AtomicBool::new(false));
    let init_dir_str = String::new();
    eprintln!(
        "scanned {len0} shots in {}; scrub res {boot_dim} (screen long {}, adaptive max {adapt_max})",
        if init_dir_str.is_empty() { "(no folder)" } else { init_dir_str.as_str() },
        screen_long()
    );
    // v0.8.24 (D1): diagnostic scan-health line — how many shots the scan tagged as cloud (OneDrive)
    // placeholders. `0` on a local-only folder (the common case). Cheap; ships as a permanent log line.
    log_event(&format!("scan: {cloud0} cloud placeholder(s) tagged"));
    // v0.8.99 (H1): if this boot folder holds a HEIC, ask the installed codec what it can do — once
    // per process, off-thread, decode-path-neutral. Silent in a HEIC-less folder (the common case).
    // Windows-only in effect (the probe is about WIC's codec registry, which macOS has no analogue
    // of — Image I/O decodes HEIC natively); the Mac build gets the "not windows" stub line.
    {
        let snap = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
        probe_heic_once(&snap);
    }
    // v0.9.9 (P6): accel_avail (not nvjpeg_avail) drives the toggle — so on Mac it is ENABLED (Image I/O
    // is available) and defaults ON. Windows: accel_avail == nvjpeg_avail, so this is bit-identical.
    app.set_nvjpeg_avail(accel_avail);
    app.set_use_nvjpeg(accel_avail);
    app.set_empty_state(true);
    support::set_empty_stage_text(&app, tr_noop!("No folder open"));

    // ── shared state ──
    // Current folder path (for last-folder memory + the picker's start directory). When nothing is
    let folder_memory = folder_opening::FolderMemory::new(&boot, &init_dir_str, len0);
    let generation = folder_memory.generation().clone(); // alias for the worker contexts, inspection and the outgoing flush, all made before folder opening's `State`
    let cur_dir = folder_memory.cur_dir.clone(); // alias for startup seeding
    let viewed_lru = folder_memory.viewed_lru.clone(); // alias for startup seeding
    let sort_lru = folder_memory.sort_lru.clone(); // alias for startup seeding
    let sort_last_used = folder_memory.sort_last_used.clone(); // alias for startup seeding
    let current = Rc::new(RefCell::new(start0));
    // v0.8.185 (B1): `(idx, want_full, det_epoch)` — the develop epoch joined the record so a
    // config change the caches DO invalidate can be seen by the one thing they could not reach, the
    // stage itself. See `support::ShownRec`.
    let shown = Rc::new(RefCell::new(None::<support::ShownRec>));
    let shown_dims = Rc::new(RefCell::new((0u32, 0u32)));
    // G1: what's on stage was presented as a STAND-IN (thumb/placeholder), not c's real frame —
    // pairs with `shown` (set on every present; reset implied when `shown` resets on folder swap).
    let shown_standin = Rc::new(Cell::new(false));
    // v0.8.26 (§64): the fast scrub-tier VRAM cache + the other fast-tier stores now live in ONE
    // `FastTier` subsystem, constructed just below (after the pump/fast_failed decls it also absorbs).
    // `cache` value = (photo texture, w, h, small blur RGBA, bw, bh); the blur is kept (not uploaded)
    // so the tick composites the frosted backdrop, and is `Arc<[u8]>` (see the FastCache alias) so it
    // shares into the RAM L2 with no copy.
    // v0.7.7 (§57) RAM L2 keep-alive cache (stage 1): budget = min(25% RAM, 8 GiB), sized off the
    // SAME GlobalMemoryStatusEx probe falcon-decode uses (no new dependency). UI-thread-owned; a
    // fast frame's source bytes are parked here on VRAM eviction so it never re-decodes.
    let ram_win = falcon_decode::total_ram_bytes();
    let l2_total_ram = ram_win.unwrap_or(8 * 1024 * 1024 * 1024);
    // v0.9.3 (§66) RAM SHADOW-COMPARE (no cutover this round): GlobalMemoryStatusEx stays AUTHORITATIVE.
    // No cross-platform RAM source is in-tree or in std, so the portable candidate is a documented n/a
    // stub. Boot-only line → the cutover-readiness field data (PLAN §66 N≥10 criterion).
    log_event(&format!(
        "shadow-probe: ram win={} portable=n/a",
        ram_win.map(|b| b.to_string()).unwrap_or_else(|| "unqueryable".into())
    ));
    let l2_budget = l2_budget_bytes(l2_total_ram);
    let l2_store = L2Store::new(l2_budget, l2_total_ram);
    if l2_store.is_boot_disabled() {
        // Stage 2 boot floor: < 4 GiB total RAM → the 25% budget is under 1 GiB — permanently off
        // this session (a machine that small needs every byte for the decode pools + OS cache).
        // Compressed-L2 is the documented-but-unimplemented <16 GB fallback (PLAN §57).
        log_event(&format!(
            "RAM L2 disabled: nominal budget {} MB (25% of {} MB total) is under the 1024 MB boot floor",
            l2_budget / (1024 * 1024),
            l2_total_ram / (1024 * 1024),
        ));
    } else {
        log_event(&format!(
            "RAM L2 budget: {} MB (25% of {} MB, cap 8192)",
            l2_budget / (1024 * 1024),
            l2_total_ram / (1024 * 1024),
        ));
    }
    // v0.9.23 (one-pool, macOS non-classic): the CPU-side L2 byte-cache is OFF — on unified
    // memory it double-books the same physical pool the Metal working-set budget already governs
    // (owner-approved). The effective `ram_l2` gate is pinned false (see its seed above); the
    // STORE + its 1 Hz pressure valve keep running — the valve protects overall RAM and its zones
    // feed the elastic governor's shrink input (tick step 9a/9a-bis). Honest boot line:
    #[cfg(target_os = "macos")]
    if !classic_pools() {
        log_event("l2: off on macOS — unified memory, working-set budget governs");
    }
    let l2: Rc<RefCell<L2Store>> = Rc::new(RefCell::new(l2_store));
    // v0.8.30 (§64): the detail (full-res) tier's four owned stores — the developed VRAM `cache`, its
    // LRU `order`, the per-shot `failed` develop latch, and the single in-flight `uploading` slot — now
    // live in ONE `DetailTier` subsystem so their clearing is single-sourced (see detail.rs): the gamut/
    // ICC + develop-config paths call `detail.clear_developed()` ({cache,order,failed}); the folder swap
    // calls `detail.on_folder_swap()` (that set + `uploading`). All four are UI-thread-only — the detail
    // worker replies on `det_rx` and never touches them, so NOTHING here is `Arc` (unlike FastTier).
    let detail = Rc::new(DetailTier::new());
    // v0.8.32 (§64): the film/thumbnail tier's four owned stores — the filmstrip/Selection `thumbs`
    // cache (small CPU images in RAM, decoded off-thread, independent of the VRAM-budgeted fast cache so
    // the strip fills on any machine), the in-flight-request dedup set `pending` (a thumb is decoded at
    // most once), the A3 (§61) thumb-derived frost-mip map `frost` (thumb workers INSERT; fast decode
    // pool READS to skip the per-frame downscale tax; UI tick EVICTS in lockstep with `thumbs`), and the
    // (gen,idx) `failed` latch (a broken file is asked once per folder) — now live in ONE `Film`
    // subsystem so their folder-swap clearing is single-sourced (see film.rs): `film.on_folder_swap()`
    // clears all four. Only `frost`/`failed` are `Arc<Mutex>` (the thumb pool inserts into both + the
    // fast pool reads `frost`, all off-thread); `thumbs`/`pending` are UI-thread-only. `thumb_gen` (the
    // monotonic arrival counter) + the thumb CHANNELS + the film SCROLL state stay OUT (see film.rs).
    let film = Rc::new(Film::new());
    film.sources.set_detail_cap(detail_cap.get());
    // v0.8.0 rotation state (UI-thread only, like the caches): EXIF base turns per shot index —
    // fed by every tier's drain from the base each decode result carries — plus the manual-delta
    // maps (EMPTY in stage 1a; the manual-rotate UI is 1b) and the auto_orient mirror. Every
    // upload-enqueue composes `effective = (auto ? base : 0) + delta mod 4` through this.
    let rot: Rc<RotState> = Rc::new(RotState::in_table(boot.auto_orient, folders.clone()));
    // Monotonic thumbnail-ARRIVAL generation: `drain_thumbs` bumps it for every landing of the
    // current folder (a decoded thumb OR a failure marker). The filmstrip/Selection rebuild keys
    // watch THIS instead of the thumb-cache SIZE — on a >THUMB_CACHE_MAX folder the cache pins at the
    // cap (insert+evict leaves len unchanged), so a size-keyed rebuild stopped firing for newly
    // decoded thumbs and cells stuck on "…" placeholders until nav changed the key another way (F1).
    let thumb_gen: Rc<Cell<u64>> = Rc::new(Cell::new(0));
    // v0.8.187 (W6, owner ruling D25): what the lane has PROVED animated, folder-scoped. Written by
    // `step_gif_advance` at install, read by the two context menus' Rotate rows (through
    // `on_ctx_populate`), by the rotate dispatch's refusal and by the hi-res zoom gate. See
    // `render_display::AnimatedGifs` for the boundary — including what it deliberately does not cover.
    let gif_animated: Rc<RefCell<crate::tick::AnimatedGifs>> =
        Rc::new(RefCell::new(crate::tick::AnimatedGifs::default()));
    // v0.8.187 (Y1): the FAST tier's twin of the counter above, for the identical reason one tier
    // over. The three tile feeds serve a cached fast frame as their stopgap while a thumbnail is
    // still out (`lookup_thumb`), and two of them keyed that on `fast.cache.len()` — which stops
    // moving the moment the cache is at its byte budget / FAST_CACHE_MAX, because from then on
    // every insert is paired with an eviction. Bumped at the ONE production insert (the upload
    // drain), read by the filmstrip, the grid dock and the Review grid.
    let fast_gen: Rc<Cell<u64>> = Rc::new(Cell::new(0));
    // v0.8.30 (§64): `det_failed` (shots whose full-res decode failed — skip so the worker isn't re-fed
    // the same doomed job every tick; cleared on folder swap + develop-config change) moved into
    // `DetailTier.failed` above.
    // v0.8.31 (§64): the ROI/zoom tier's four owned stores — the hi-res zoom `tiles` (developed source
    // crops), their overlay descriptor `region`, the (gen,idx) `failed` latch, and the per-shot `src`
    // source-dim memo (a cheap header probe) — now live in ONE `RoiZoom` subsystem so their clearing is
    // single-sourced (see roi.rs): the gamut/ICC + develop-config paths call `roi.clear_developed()`
    // ({tiles}); the folder swap calls `roi.on_folder_swap()` (tiles + region + failed + src). Only `failed`
    // is `Arc` (the ROI pool worker inserts off-thread); the other three are UI-thread-only. The zoom/pan
    // GESTURE state (roi_settle, last_view, pan_carry) is DISPLAY/input state and stays out (see roi.rs).
    // The tile texture itself lives on the `region-photo` Slint property.
    let roi = Rc::new(RoiZoom::new());
    // V2: per-shot source gamut, populated by the fast decode pool (it already probes it off-thread
    // for the colour-managed upload). step_settle_exif reads it instead of re-opening the file on the
    // UI thread every landing (the cs-chip probe — a synchronous ICC read, costly on cloud/locked I/O).
    // v0.9.4 (§66/P4a): moved into `meta.shot_gamut` (PerShotMeta).
    // v0.8.31 (§64): `roi_region` (the overlay descriptor) + `roi_tiles` (the decoded hi-res tile cache,
    // LRU by bytes) moved into `RoiZoom.region` / `RoiZoom.tiles` above.
    let roi_settle = Rc::new(RefCell::new(Instant::now()));
    let last_view = Rc::new(Cell::new((0f32, 0f32, 0f32))); // (zoom, pan_x, pan_y) to detect motion
    let gpu_store: Rc<RefCell<Option<Gpu>>> = Rc::new(RefCell::new(None));
    let window_render::UploadLane { upload_job_tx, stage_release, stage_resident, stage_kept, upload_degraded, upload_focus, upload_gpu_tx_slot, upload_done_rx, yuv_enabled } = window_render::start_upload(
        actual_vram, &output_gamut, &async_blur, &detail_sched, &upload_zoom_sharp, &gpu_lost, &ram_l2,
    );
    // v0.8.26 (§64): `uploading_fast` (ids in flight on the upload thread) moved into `FastTier` below.
    // v0.8.30 (§64): `det_uploading` (the single in-flight detail-upload slot) moved into
    // `DetailTier.uploading` above.
    let last_key_at = Instant::now();
    let last_advance_at = Instant::now();
    // v0.8.181 (pre-merge review): ONE captured instant for BOTH interaction clocks. The paragraph
    // below has claimed since W4 that they are "seeded to the same instant here", and the ladder's
    // boot posture rests on it — but they were two separate `Instant::now()` calls thirty lines
    // apart, and the later one (`last_input`) was therefore always the NEWER of the two. The gate's
    // recency rule is strict, so "strictly newer input" is exactly what row 3 reads as A GESTURE:
    // every session opened PARKED, holding the full-res tier for a hand that had not touched
    // anything, until the first real browse or the first 200 ms window moved a clock. One binding
    // makes the two seeds equal, and equal is not newer.
    let boot_seed = Instant::now();
    // ── v0.8.176 (W2): THE INPUT CLOCK THE PUBLISH PACE ASKS — `last_motion`'s MISSING SURFACES ───
    //
    // `last_motion` means "the browse moved": it is stamped by the held-arrow scrub, both wheel paths
    // (single + compare) and every `current` change (`step_bookkeeping`). That is the right meaning
    // for its eight consumers — the detail tier's settle gate, `collapse_fast_window`, idle-deepen,
    // the docked panel's settle, the blur backdrop — and it must KEEP that meaning: stamping a stage
    // drag into it would tell the detail tier the browse is moving and hold back the sharp frame of
    // the very photograph the user is dragging around. That is the round's invariant inverted.
    //
    // So the two surfaces the owner reported, which stamp nothing today, get their own clock instead:
    // the STAGE DRAG (`on_pan_move`) and the STAGE ZOOM (`on_zoom_at`), plus the PANEL SCROLL, which
    // the tick detects from the viewport mirrors (see the tick's `panel_vp_seen`). Read by the new
    // arm and by nothing else, so no existing gate changes behaviour by one tick.
    //
    // ── v0.8.178 (W4): THE TWO CLOCKS ARE NOT COMPOSED ───────────────────────────────────────────
    // v0.8.176 asked ONE 200 ms window about `max(last_motion, last_input)`; W4 deleted that `max()`
    // and hands both clocks to `publish_gate::speculative_publish_arm`, which reads them as a two-clock
    // LADDER: a browse inside the motion window paces (v0.8.175's always-sharp wheel depends on
    // arrivals during a spin), a stage/panel gesture that is the MORE RECENT of the two parks, the
    // tail after it paces, and quiet is full rate. The recency rule is why the composition could not
    // survive: `max()` cannot tell "the user is dragging" from "the user finished dragging and is
    // now browsing", and those two want opposite answers.
    //
    // BOOT, under that ladder: both clocks are seeded from the ONE `boot_seed` captured above, so
    // `since_input` is never STRICTLY newer than `since_motion` at the first tick and the gate
    // cannot park. The first 200 ms read as a browse and PACE — still the right posture for the
    // window in which the renderer is compiling shaders and drawing its first frame, and the wrong
    // moment to hand it a ~180 MB speculative staging, but it is a pace and not a park: nothing is
    // held indefinitely by a session that has not been touched.
    //
    // v0.8.181 (pre-merge review): that sentence is TRUE as of this round. It was written at W4 and
    // was not: the two clocks took two separate `Instant::now()` calls, so `last_input` was seeded
    // strictly later and the boot posture was a PARK, not the pace this paragraph describes. The
    // single seed above is what the doc always claimed.
    // Wheel-scrub coalescing (phantom-scroll fix). `on_navigate_step` only accumulates a CAPPED
    // pending step count + stamps the time — a trivial handler, so winit drains a burst of
    // buffered wheel events instantly instead of each one advancing `current` behind a heavy
    // tick (the "keeps scrolling after the wheel stops" glide). The tick applies the pending
    // steps drift-free at the scrub rate and DROPS them the moment the wheel goes stale.
    let wheel_at_seed = Instant::now() - Duration::from_secs(1);
    let wheel_advance_at = Instant::now();
    // last navigation direction (+1 forward / -1 back) — full-res prefetch leans this way.
    // The stars (0 to 5) and the flag/reject bits (MARK_FLAG | MARK_REJECT; mutually exclusive, the
    // toggle callbacks clear the other bit) of every photo of the list on screen: ONE store
    // (`review_store::ReviewStore`), parallel to the list and installed with it at a landing, and
    // changed only by id through `commands` below. The boot list's values go in through the same
    // door as every later landing's.
    let review = Rc::new(review_store::ReviewStore::new(folders.clone()));
    review.install(shots.lock().unwrap_or_else(|e| e.into_inner()).index().clone(), vec![0i32; len0], vec![0u8; len0]);
    let selection = Rc::new(review_selection::State::default());
    // These cells are also used by the review store, pin and folder loader.
    let filter_mode = selection.filter_mode.clone(); // alias for the pin's sources
    let sel_gen = selection.sel_gen.clone(); // alias for the pin's sources and the Library's saving
    let select_set = selection.select_set.clone(); // alias for the pin's sources
    let select_gen = selection.select_gen.clone(); // alias for the pin's sources
    // A5: the Review panel's pin reads its list from the same handles the panel's tiles are built from.
    review_pin::install(review_pin::Sources {
        len: len_atomic.clone(), generation: generation.clone(), ratings: review.clone(), marks: review.clone(),
        rot: rot.clone(), select: select_set.clone(), filter_mode: filter_mode.clone(),
        sel_gen: sel_gen.clone(), select_gen: select_gen.clone(),
    });
    // Web-export runs on a worker thread (CPU-heavy decode+resize); it writes its one-line
    // result here for the tick to surface in the Selection panel without freezing the UI.
    // Unified result channel for the worker-threaded cull file ops (copy / move / export):
    // (message, is_error, result-folder kind 0 Selected / 1 Rejected / 2 Web / -1 none).
    let sel_status_slot = Arc::new(Mutex::new(None::<support::OpResult>));
    let sel_busy = Arc::new(AtomicBool::new(false));
    // Fix round 1 (1 November, F13-apply-4, owner: "Apply rotations only"): raised while an Apply
    // rotations batch runs (set as it starts, lowered by the worker's `support::FlagGuard` however it
    // ends). The sort picks grey on it and `apply_pick` refuses on it: a re-sort mid-Apply rescans
    // the folder, and the drain then drops the photos written after it (turned twice next time).
    let rotation = rotation_controls::State::new();
    let applying_rotations = rotation.applying_rotations.clone(); // alias until status moves
    let export_progress = Arc::new(ExportProgress::default()); // #18: live web-export progress + cancel
    // v0.9.61 (A1.3 / round-4 audit C2; ported to the trunk as v0.8.128): the QUIT cancel for the
    // copy/move batch. The web export has had a cancel flag since #18 (its sheet carries a Cancel
    // button); the copy/move worker had none, so the only thing that could stop it was the exit
    // tail's 10 s timeout — which cuts the process off wherever the worker happens to be, i.e.
    // potentially mid-FILE. This flag is raised by the ⌘Q latch and polled between files, so the
    // wait converges at a whole-file boundary in one file rather than being bounded by a stopwatch.
    // Deliberately NOT `ExportProgress::cancel`: that one is the export SHEET's user-facing Cancel,
    // and a copy/move op does not show that sheet — sharing it would let an unrelated surface stop
    // a cull batch.
    //
    // Fix round 1 (1 November, CS-32): the save sequence raises it too, on every exit route and both
    // platforms (a Windows force-quit included), and Apply rotations polls it before each photo.
    let op_cancel = Arc::new(AtomicBool::new(false));
    // N8: selection entries for files NOT currently in the folder (moved to ./Rejected, renamed,
    // removed externally) — captured at every selection load, re-merged into every save, so a
    // moved-out photo's cull state survives and re-applies when the file returns (undo-move).
    // They are the folder's own: `folder_table::FolderRow::leftovers`.
    let settings_quit = settings_quit::State::new();
    let last_settings_json = settings_quit.last_settings_json.clone(); // alias for startup seeding
    // A kept rescan clears the previous shown identity. Its first landing still carries the live view.
    let notices = Rc::new(operation_notices::State::new());
    let notif_log = notices.log.clone(); // alias for the Library's file actions
    let notif_pending = notices.pending.clone(); // alias for startup and boot callbacks
    let toast_counts_unread = notices.toast_counts_unread.clone(); // alias for startup and boot callbacks
    let toast_left = notices.toast_left.clone(); // alias for startup and boot callbacks
    app.set_notif_model(notices.model.clone().into());
    let clipboard = clipboard::State::new();
    let copy_pref_model = clipboard.copy_pref_model.clone(); // alias for startup seeding
    app.set_copy_pref_model(copy_pref_model.clone().into());
    // A finished MOVE asks the UI thread (the tick) for a reread of this folder (`file_queue::Reread`). The
    // request is the folder and nothing else: everything lands by `support::land_by_photo`, which replaced
    // v0.8.34's landing index here, and only a Recover names a photo, in `landing_name` below.
    let reload_req = Arc::new(Mutex::new(None::<PathBuf>));
    let folder_scans = folder_opening::Scans::new(launch_target.is_some());
    let scan_done = folder_scans.scan_done.clone(); // alias until Library setup moves
    let early_scan = folder_scans.early_scan.clone(); // alias until Library setup moves
    let scan_id = folder_scans.scan_id.clone(); // alias until Library setup moves
    let resolved_open = folder_scans.resolved_open.clone(); // alias until Library setup moves
    // Delete round: the deletes and moves the session can still take back, each a list, in one place
    // (`support::FileHistory`). A record is gated by folder, so coming back makes it live again.
    let file_history = Rc::new(RefCell::new(support::FileHistory::default()));
    // Delete round, Stage B: deletes, Recovers and Undo moves run here, one at a time, in press order.
    let file_queue = file_queue::FileQueue::new();
    let folder_reread = folder_opening::Reread::new();
    let delete_recover = delete_recover::State::new();
    // R17: the job whose working message is up, and its words, so the message can go with the job.
    let working_said = Rc::new(RefCell::new(None::<(u64, String)>));
    let export_editor = export_editor::State::new(&app);
    let export_image_path = export_editor.export_image_path.clone(); // alias for startup seeding
    let export_presets = export_editor.export_presets.clone(); // alias for startup seeding
    // Landing by photo, R2 (Delete round, 3 November): how many navigation steps the person has made
    // (`support::note_navigation`). Recover shows the photo that came back unless this has changed
    // since the press. A landing doesn't change it, because a landing is Falcon's move, not theirs.
    let navigation = navigation::State::new(last_key_at, last_advance_at, boot_seed, wheel_at_seed, wheel_advance_at);
    let last_seen = navigation.last_seen.clone();
    let scrubbing = navigation.scrubbing.clone();
    let last_input = navigation.last_input.clone();
    let nav_dir = navigation.nav_dir.clone();
    let pan_at_press = navigation.pan_at_press.clone();
    let pan_carry = navigation.pan_carry.clone();
    let comparison = comparison::State::new();
    let compare = comparison.compare.clone(); // alias for the view's swap reset
    // Undo stack for cull changes: (shot index, previous rating, previous mark). Ctrl+Z pops
    // + restores. Cleared on folder swap, kept by file across a same-folder rescan
    // (`photo_open::RescanCarry`). Bounded so a long session can't grow it without limit.
    // Undo + its symmetric redo branch (Ctrl+Z / Ctrl+Shift+Z). Bundled so every existing push_undo call
    // site stays unchanged; a NEW cull edit clears redo (a fresh action discards the branch — the standard
    // model). Both are per-folder.
    let undo_stack: Rc<RefCell<UndoRedo>> = Rc::new(RefCell::new(UndoRedo::default()));
    // ── v0.8.186 (U1): THE ACT STAMP COUNTER ────────────────────────────────────────────────────
    // ONE monotonic number per undoable act, handed out by `next_act_seq` below. Three histories
    // consume it — this stack, the delete record and the move record — and `support::live_undo_arm`
    // orders them by comparing stamps, which is what makes Ctrl+Z reach the act the photographer
    // actually did last (see `support::Act` for the sequence the old empty-stack proxy got wrong).
    //
    // DECLARED HERE, NOT INSIDE `UndoRedo`, AND THAT PLACEMENT IS THE POINT: `apply_scan` replaces
    // the whole `UndoRedo` at every folder change and every reopen, and a same-folder rescan keeps
    // only the entries whose photos stayed (`photo_open::prune_history`, stamps unchanged), while the
    // records deliberately survive it. A counter living in the struct would reset with it, and the
    // very next edit would claim a LOWER number than the delete record still sitting there — the
    // ordering inverted by the reset, in exactly the state (post-delete, post-move) the ordering
    // exists for. Session-scoped, never reset, so `0` can safely mean "never stamped".
    let act_seq = Rc::new(Cell::new(0u64));
    let _library_file_actions = library_files::install(
        file_queue.clone(),
        sel_busy.clone(),
        op_cancel.clone(),
        act_seq.clone(),
        export_progress.clone(),
        {
            let history = file_history.clone();
            let log = notif_log.clone();
            Rc::new(move |folder, through| {
                let retired = history.borrow_mut().drop_moves_in_through(&folder.to_string_lossy(), through);
                for seq in retired {
                    tick::retire_row_offer(&mut log.borrow_mut(), seq);
                }
            })
        },
    );
    // The commands that change stars and marks (set a rating, set or clear a mark, a bulk edit,
    // Undo, Redo): one body each, with its Undo step, its stamp and its `sel_gen` bump. Every
    // callback below reaches the store through these.
    let photo_marks = photo_marks::State::new(&app, photo_marks::Inputs {
        review: &review, undo_stack: &undo_stack, act_seq: &act_seq, selection: &selection,
        comparison: &comparison, folder_memory: &folder_memory, notices: &notices,
        current: &current, shown: &shown, len_atomic: &len_atomic, shots: &shots,
    });
    // Stage 5: the Library's marking actions take their stamps off the same counter and clear the same redo branch.
    library_marks::bind(&act_seq, &undo_stack);
    // v0.8.186 (fix wave, review finding 8): the two rim TARGET STAMPS the tick last published
    // (undo, redo). The events panel's own row handlers rebuild the model synchronously and must
    // re-derive the two row INDICES on the spot; these are the only inputs that derivation needs
    // that they do not already hold, because a dismissal changes the list and never the history.
    let rim_targets: Rc<Cell<(Option<u64>, Option<u64>)>> = Rc::new(Cell::new((None, None)));
    let filmstrip = filmstrip::State::new(start0);
    let film_pos = filmstrip.film_pos.clone(); // alias until open moves
    let film_base = filmstrip.film_base.clone(); // alias until open moves
    let film_dragging = filmstrip.film_dragging.clone(); // alias for the view's swap reset
    let film_follow = filmstrip.film_follow.clone(); // alias until open moves
    let film_target = filmstrip.film_target.clone(); // alias until open moves
    let last_film_key = filmstrip.last_film_key.clone(); // alias until open moves
    let film_model = filmstrip.film_model.clone(); // alias for startup publication
    let keyboard = keyboard::State::new();
    let keymap = keyboard.keymap.clone(); // alias for startup
    let keybind_model = keyboard.keybind_model.clone(); // alias for startup
    let basic_model = keyboard.basic_model.clone(); // alias for startup
    // (The review file's baseline is the folder's own: `folder_table::FolderRow::baseline`.)
    // v0.8.69 (E/H2): the XMP-rating sync journal (shot name → last-synced rating). UI-thread only, like
    // `ratings`. Reseeded to the current ratings on every folder open (support::reseed_xmp_journal) so a
    // folder's pre-existing ratings never mass-write; only later CHANGES sync while the toggle is ON.
    // It is the folder's own: `folder_table::FolderRow::xmp_journal`.
    let browse_adaptation = browse_limits::Adaptation::new(boot_dim);
    let chrome = window_chrome::State::new();
    let want_max = chrome.want_max.clone(); // alias for startup restore
    #[cfg(target_os = "macos")]
    let restore_validating = chrome.restore_validating.clone(); // alias for startup restore

    // HUD / photo rate — counts distinct photos shown per second (the nav/scrub rate, like
    // the old React DevHud), NOT GPU render events. This is what the scrub-fps cap
    // governs, so it reflects the limit (idle ⇒ 0, capped scrub ⇒ ~the set fps).
    // v0.8.150 (J2): it is reported as `photos=` / `N photos/s` now, and the thing it was being READ
    // as has its own counter three lines down (`present_frames` → `frames=`).
    let photo_count = Rc::new(Cell::new(0u64));
    let browse_limits = browse_limits::State::new(browse_adaptation);
    // ── v0.8.150 (J2): THE REAL PRESENT RATE, at last ────────────────────────────────────────────
    // Bumped once per `RenderingState::BeforeRendering` — i.e. once per frame Slint actually DREW —
    // and drained by `step_perf_log` into `frames=` on the same 1.5 s window as everything else on
    // that line. Before this, Falcon had no presented-frame instrument at all: the only dropped-frame
    // evidence in a log was `worst_tick=`, which is why the 2026-08-05 jank investigation had to
    // reason from tick length alone while a field named `fps=` sat on the line meaning something
    // else entirely (see `browse_limits::update_photo_rate`).
    //
    // READ IT HONESTLY: this counts frames DRAWN, not vsync intervals. Slint renders on demand, so a
    // genuinely idle app draws almost nothing and a low `frames=` is not by itself a fault — the
    // diagnostic value is the DROP: a browse that was drawing 60/s and falls to 6/s across a stall
    // window is the report "dropping frames", in a number, for the first time.
    //
    // Cost: one `Cell` increment per frame, on the same (UI) thread the notifier already runs on —
    // `set_rendering_notifier` takes a plain `FnMut + 'static`, no `Send` bound, so `Rc<Cell<_>>` is
    // the right shape and no atomic is needed.
    let present_frames = Rc::new(Cell::new(0u32));
    let last_detail_ms = Rc::new(Cell::new(0u32));
    let last_detail_gpu = Rc::new(Cell::new(false));
    let about = about::State::default();
    let glass = window_glass::State::new();
    let blur_key = glass.backdrop_key().clone(); // alias until the early folder resets move
    // v0.9.4 (§66/P4a): the view/nav-transient swap-owner bundle — SHARED handles (Rc clones of the same
    // cells the tick + UI handlers use), grouped so a folder swap resets all thirteen by construction via
    // `view.reset_for_swap(start)` (was `nav_dir.set(1)` in the payload block + a twelve-line compare/pan/
    // shown/blur/filmstrip reset lower down). A bundle, not an exclusive owner — see view.rs for the why.
    // v0.9.63 (merge): `blur_key` is a `BackdropKey` now, so the bundle's swap reset calls the ONE
    // clearing verb (`invalidate`) rather than writing `None` into a half it can no longer reach —
    // exactly the "you cannot forget the half you cannot reach separately" contract tick.rs states.
    let view = Rc::new(view::ViewReset {
        compare: compare.clone(),
        pan_carry: pan_carry.clone(),
        shown: shown.clone(),
        last_seen: last_seen.clone(),
        blur_key: blur_key.clone(),
        last_film_key: last_film_key.clone(),
        film_pos: film_pos.clone(),
        film_base: film_base.clone(),
        film_follow: film_follow.clone(),
        film_target: film_target.clone(),
        film_dragging: film_dragging.clone(),
        scrubbing: scrubbing.clone(),
        nav_dir: nav_dir.clone(),
    });
    navigation.attach_view(view);


    // cross-thread
    let nvjpeg_ready = Arc::new(AtomicBool::new(nvjpeg_avail)); // dev-HUD only: literal nvJPEG presence
    // v0.9.9 (P6): the runtime accel toggle. Seeded from accel_avail so it defaults ON on Mac (Image I/O
    // slot), and turning it off routes decodes to the CPU. Windows: accel_avail == nvjpeg_avail.
    let use_nvjpeg = Arc::new(AtomicBool::new(accel_avail));
    // 1.0.15 (RC1 audit #1): the user's CHOICE, kept apart from the runtime flag above. Only the
    // choice is saved; `use_nvjpeg` = choice AND available-this-launch. Saving the runtime flag
    // turned a launch without nvJPEG (first launch before CUDA, Remote Desktop, a driver update)
    // into a saved Off that the next launch obeyed. Default On, like `Settings::use_nvjpeg`.
    let nvjpeg_choice = Arc::new(AtomicBool::new(true));
    let cur_atomic = Arc::new(AtomicUsize::new(start0));
    // v0.3.51: the LIVE full-res window radius (== DETAIL_AHEAD unzoomed; budget-derived while
    // zoomed). The detail worker's jump-away abandon reads it, so its radius always matches the
    // prefetch window — a narrower radius would abandon the outer prefetched frames forever.
    let detail_ahead_atomic = Arc::new(AtomicUsize::new(DETAIL_AHEAD));
    // ── v1.0.0-rc (FIX 2026-09-07, round X2 / F1): THE AWAITED FULL-RES FRAME ────────────────────
    //
    // The index §43's zoomed always-sharp advance gate is BLOCKED on right now, or `-1` for none.
    // ONE WRITER: the tick stores `support::detail_awaited_mirror(scrub, wheel)` once per tick, from
    // the two browse steps' own replies, immediately after both have run — so it is re-written on
    // every tick including every tick on which nothing is blocked, and cannot latch (L43). Read by
    // the detail tier's four holds and by the detail WORKER's supersession watch, which is why it is
    // an atomic and not a `Cell`. `Relaxed` for the same reason `cur_atomic`/`compare_atomic` are:
    // a value one tick stale costs at most one decode, never a wrong accept.
    //
    // Same shape and the same `-1` sentinel as `FastTier::hover_ask`, deliberately — it is the same
    // idea one tier up, a frame the user is waiting for that no distance test can recognise.
    let det_awaited = Arc::new(AtomicI64::new(-1));
    // v0.8.26 (§64): the fast-decode tier's four owned stores — the scrub VRAM `cache`, the in-flight
    // `uploading` markers, the (gen,idx) `failed` latch, and the prefetch `pump` (cache-bar-paced queue +
    // inflight set) — are now ONE subsystem so their folder-swap clearing is one `fast.on_folder_swap()`
    // (see fast.rs). `failed` + `pump` stay Arc (the decode-pool workers touch them off-thread):
    //   • `failed`: a shot whose FAST decode Err'd (corrupt file, or an HEIC with no OS HEVC/HEIF
    //     extension) never enters `cache`; without the latch the prefetch re-queues + re-decodes it
    //     every tick in-window (a retry storm). Pool inserts, prefetch reads; (gen,idx)-keyed (F4 §5
    //     defect #7) so a stale worker's insert lands under the OLD gen and is never read under the new.
    //   • `pump`: the pool pops jobs from it (queue) and marks decoding ids (inflight).
    let fast = Rc::new(FastTier::new());

    let folder_grid = folder_grid::State::new();

    // channels
    // BOUNDED like the ROI channel (#14): the fast tier carries the LARGEST payloads (~22 MB RGBA per
    // 6K frame) and was the only large channel left unbounded — on a slow/iGPU tick that can't drain
    // fast enough, an unbounded channel absorbs the whole pool's output with no backpressure and piles
    // RAM. Capacity 16 ≫ the pool (≤8) + MAX_FAST_UPLOADS, so a worker's `send` never blocks in normal
    // browsing (the tick drains the whole channel each frame); it only throttles a genuine flood.
    let (tx, rx) = std::sync::mpsc::sync_channel::<Decoded>(16);
    let (det_tx, det_rx) = channel::<Detail>();
    // v0.8.115 (DERIVE-DON'T-DECODE): `(idx, derive)` — the tick's suppression decision rides WITH
    // the detail request, so the worker cannot derive for a shot whose fast decode was dispatched
    // anyway (or fail to derive for one whose decode was suppressed). See `derive_c_fast_frame`.
    // 2026-10-28 (the cloud-only round): `(idx, derive, local_only)` — nobody is looking at it, so the
    // worker reads its file only if it is on this device (`render_prefetch::step_prefetch_detail`).
    let (req_tx, req_rx) = channel::<crate::photo_flight::SharpRequest>();
    // v0.8.115: the DERIVE worker's inbox — a RENDEZVOUS channel (capacity 0) fed with `try_send`.
    // That combination is the whole of the derive's resource posture, and it is deliberate:
    //   * `try_send` on a rendezvous channel succeeds ONLY when the derive worker is sitting in
    //     `recv`. So the detail worker never blocks, at most ONE ~186 MB copy is alive at a time,
    //     and a backlog is structurally impossible — no queue to grow, no memory to creep.
    //   * a refused send is a SKIPPED derive, not a dropped frame: the shot simply has no scrub-tier
    //     copy banked, the fitted stage still shows its detail frame, and the first scrub over it
    //     decodes normally (the suppression is off while scrubbing). It self-heals by construction.
    let (derive_tx, derive_rx) = std::sync::mpsc::sync_channel::<support::DeriveJob>(0);
    let (roi_req_tx, roi_req_rx) = channel::<RoiReq>(); // adaptive hi-res region jobs
    // BOUNDED result channel: a (buggy) burst of large ROI tiles can NEVER balloon RAM — the worker's
    // send blocks when full, throttling production to the tick's drain rate. Capacity ≫ one request's
    // tile count (≤9 single / 2 compare), so it never blocks in normal use; it only caps a flood.
    let (roi_res_tx, roi_res_rx) = std::sync::mpsc::sync_channel::<RoiRes>(24);
    // E4: cropped-YUV zoom tiles ride their own channel (same cap) — the tick validates and
    // forwards them to the upload thread's fused convert, exactly like the RGBI tile hop.
    let (roi_yuv_res_tx, roi_yuv_res_rx) = std::sync::mpsc::sync_channel::<RoiYuvRes>(24);
    let ((bench_tx, bench_rx), (posture_done_tx, posture_done_rx)) = browse_limits::benchmark_channels();
    // white-balance Kelvin: (shot id, generation, raw path) → (shot id, generation, Option<K>).
    // Computed off the UI thread (a metadata-only RAW decode reads the file) and cached.
    // Fix round 2 (`CS-13`): the request carries whether the view reads the RAW (`support::wb_read_refused`).
    let (wb_req_tx, wb_req_rx) = channel::<(usize, u64, PathBuf, bool)>();
    let (wb_res_tx, wb_res_rx) = channel::<(usize, u64, support::WbAnswer)>();
    // Thumbnail decode: (idx, gen, manual-delta) → (idx, gen, rgba, w, h, base, applied-turns). Off
    // the UI thread; the tick turns the RGBA into a small CPU slint::Image and caches it. v0.8.0:
    // the request carries the shot's manual delta (workers stay stateless w.r.t. the delta map);
    // the worker reads the EXIF base itself, composes, CPU-rotates the thumb, and echoes both the
    // base (for the tick's RotState) and the applied turns (the drain's stale-drop guard).
    let (thumb_req_tx, thumb_req_rx) = channel::<support::ThumbReq>();
    let (thumb_res_tx, thumb_res_rx) = channel::<tick::ThumbDrop>();
    // v0.8.32 (§64): `thumb_failed` — shots whose THUMBNAIL decode failed, keyed (generation, idx) so a
    // stale-folder failure can't blacklist the same index in the next folder (written by the thumb worker,
    // read at the film/Selection queue sites so a permanently-broken file is asked ONCE per folder; paired
    // with the worker's always-answer rule this replaces the old silent-drop-on-Err that leaked the index
    // in `pending` forever + left the tile permanently black — the stuck-TIFF-thumbnail report) — moved
    // into `Film.failed` above (still `Arc<Mutex>`: the thumb pool worker inserts into it off-thread).
    // v0.9.4 (§66/P4a): wb_cache/wb_requested moved into `meta.wb_cache`/`meta.wb_requested` (PerShotMeta).
    // EXIF rows: (idx, gen) → (idx, gen, pairs). Parsed OFF the UI thread (open + EXIF-directory parse
    // is a real hitch on SD-card / network volumes) and cached; the tick builds the info panel from
    // the cache. Source-dimension probe: (idx, gen) → (idx, gen, dims) — prefetched on shot-change so
    // the first zoom never blocks the tick on the SOF marker walk (block-scanned, 16 MiB budget).
    let (exif_req_tx, exif_req_rx) = channel::<(usize, u64, u8)>(); // v0.8.0: + the manual delta (oriented dims row)
    let (exif_res_tx, exif_res_rx) = channel::<(usize, u64, Vec<(String, String)>, u8, u8)>(); // v0.8.0/F1: + (base, applied turns) for the drain's stale-rotation guard
    let (dims_req_tx, dims_req_rx) = channel::<(usize, u64)>();
    // Lane Z (glass trial): the answer also carries the RAW's developed size for a shot whose picture
    // is its RAW (see `tick::DimsAnswer`).
    let (dims_res_tx, dims_res_rx) = channel::<tick::DimsAnswer>();
    // v0.9.4 (§66/P4a): exif_cache/exif_requested/dims_requested/exif_built moved into `meta` (PerShotMeta).
    // v0.8.93 (ruling 5): the colour chip's own build signature joined them there too (meta.cs_built).
    // v0.8.89: the bounded EXIF empty-parse retry map lives there too (meta.exif_retry — swap-cleared by
    // construction via PerShotMeta::on_folder_swap).
    // v0.8.24 (D3): the LIVE set of shot indices believed to be cloud (OneDrive) placeholders lives in
    // `meta.cloud_tagged`. Seeded here from the initial scan tags (Shot.cloud_placeholder) + on every folder
    // swap via `meta.on_folder_swap`; the timed retry sweep (step_cloud_retry) DROPS an index when a re-stat
    // shows the file has hydrated, so the shot returns to fully-normal handling. `is_empty()` is the zero-cost
    // gate that makes the sweep free on local-only folders. UI-thread-only bare index (like det_failed).
    {
        let mut ct = meta.cloud_tagged.borrow_mut();
        for s in shots.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            if s.cloud_placeholder {
                ct.insert(s.id);
            }
        }
    }
    let photo_details = photo_details::State::new(
        &app,
        &boot,
        &shots,
        &meta,
        photo_details::Workers { wb_req_tx, wb_res_rx, exif_req_tx, exif_res_rx, dims_req_tx },
    );
    photo_details.install_float_model(&app);
    let panel_lru = photo_details.panel_lru.clone(); // alias for startup seeding
    let panel_min_seen = photo_details.panel_min_seen.clone(); // alias for startup seeding
    let info_view_pref = photo_details.info_view_pref.clone(); // alias for startup seeding
    let exif_model = photo_details.exif_model.clone(); // alias until open moves
    // v0.8.183 (W7): the cloud sweep's per-shot attempt + backoff ledger, folder-scoped exactly like
    // the latches it governs (cleared at the one `apply_scan` chokepoint beside PerShotMeta's own
    // stores). The rest of this block — `dims_requested`, `cloud_tagged`, `exif_built`, `cs_built` —
    // are `meta` (v0.9.4 §66/P4a) on this tree; this one landed after that fold and is still loose.
    let cloud_retry: Rc<RefCell<HashMap<usize, cloud_sweep::CloudRetry>>> =
        Rc::new(RefCell::new(HashMap::new()));

    // ── fast-tier prefetch worker pool (windowed, single-flight, chase-latest) ──
    // Both fixed pool settings apply at the next launch.
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let nworkers = decode_pool_workers(cores, boot.pool18);
    // v0.8.172 (G3): the one-decode line USED TO BE PRINTED HERE, and it lied under any non-default
    // configuration. Its size clause is answered with this box's own `detail_dim_atomic`, and at this
    // point in boot that atomic still holds `t0.detail_cap` — the value derived from the card, before
    // `load_settings`' apply stores the LIVE target (res-limit off adaptive hi-res, or a Simulate-VRAM
    // tier). So an install with a res limit of 4096 was told the arm was inert at 8192 and an install
    // that had lowered its cap was told it was engaged when it was not. That is the U15 class on the
    // round's own measurement instrument, which is worse than most places to have it. The line is
    // emitted below, after the settings apply, and re-emitted at each of the three handlers that move
    // the target.
    //
    // v0.8.111 (the HEIC pool posture): state the posture and its tuning at boot, ALWAYS — this is
    // the round's verification instrument, and a reader must never have to infer which of two
    // scheduling postures produced a log. `posture_on` is read ONCE here (the `classic_heic`
    // discipline: a browse posture must not change its mind mid-session) and gates all three levers.
    let posture_on = !support::classic_posture();
    // The costly-format share of the pool. Derived from the ACTUAL worker count, so a small box
    // gets a proportional budget rather than a constant that would serialise its browse.
    // BRANCH NOTE (v0.8.112): this boot value is the FIXED pool's share. On macOS the elastic
    // pool's width moves at 1 Hz under the governor, so the tick re-derives the cap from the
    // LIVE width every tick (the `costly_cap` shadow at the prefetch call site) — a share of a
    // pool that does not exist is not a bound. This boot value is what the FIXED pool uses:
    // Windows and Linux always, macOS under the classic-pools hatch. Inert on macOS either way
    // (`heic_fast_accelerated()` is true there, so nothing classifies costly), which is why it
    // is wired rather than merely noted: the day a costly Mac format appears it is already right.
    let costly_cap =
        if posture_on { support::costly_prefetch_cap(nworkers) } else { usize::MAX };
    if posture_on {
        // v0.8.112: the cap clause says WORKERS, because that is what it bounds — the codec is
        // internally multi-threaded, so this is not a claim about the share of the machine (see
        // `support::costly_prefetch_cap`'s standing caveat). The two v0.8.112 rules that a reader
        // of this log has to know are stated here too: the cap follows the format's decode lane and
        // no measurement can lift it, and speculative costly work stops entirely while an
        // interactive decode is in flight.
        // v0.8.114: …and the CEILING, because the boot line is what an operator checks a
        // `costly=5/4` field against. The displayed shot is exempt at admission, so one decode
        // beyond the cap is expected and correct; saying "at most 4" as a flat fact made the
        // instrument look broken at exactly the moment it was working.
        // v0.8.115: …and the DERIVE, which changes what that ceiling means in a browse. The
        // displayed shot's exempt admission is no longer dispatched on a costly lane while the
        // detail tier will serve it, so a step-through of an HEIC folder should show `costly=0/4`
        // and `dec=0/s` with `fast #N derived …` lines instead — an operator reading a quiet pool
        // during a browse is reading this, not a stalled prefetcher. On THIS trunk the whole
        // branch is Windows/Linux-only: macOS decodes HEIC through Image I/O, which is a CHEAP
        // lane, so `costly_by_prior` is false for every format the Mac sees and the derive can
        // never fire there (the mac boot line below says so).
        #[cfg(not(target_os = "macos"))]
        log_event(&format!(
            "pool posture: format-aware — costly-format prefetch window {}+{}, \
             at most {costly_cap} of {nworkers} worker slots on speculative costly prefetch \
             (by decode lane; a measurement may widen the runway, never the cap), plus the \
             displayed shot's own frame — so {} concurrent costly decodes is the steady ceiling — \
             and none speculative while a zoom or full-res decode is in flight or about to be \
             asked for; on a costly lane the displayed shot's fast frame is DERIVED from its \
             full-res frame instead of decoded (one decode serves both tiers), \
             folder-open detail priming {} ms (FALCON_CLASSIC_POSTURE=1 reverts){}",
            support::COSTLY_PREFETCH_AHEAD,
            support::COSTLY_PREFETCH_BEHIND,
            support::costly_prefetch_ceiling(costly_cap),
            support::OPEN_PRIME_MAX_MS,
            // v0.8.149 (F9/B8): this line is printed at boot and the hardware-lane probe answers a
            // few hundred ms later on its own thread, so on a capable Windows build the HEIC half of
            // every sentence above is PROVISIONAL. v0.8.148 stated it flat and then contradicted it
            // with a `heic hw:` line further down the same log, leaving a reader to work out which
            // of the two described the browse they were looking at. It says so now.
            if hwheic::probe_pending() {
                " — the HEIC arm of all of this is PENDING THE HARDWARE-LANE PROBE (`heic hw:` \
                 below): if the lane arms AND a folder proves it is being served, HEIC's prior goes \
                 Cheap for that folder and every clause above is inert for it"
            } else {
                ""
            },
        ));
        // v0.8.112 (branch, the audit's macOS rider): on this trunk levers 1 and 2 are
        // COMPILE-TIME inert. `heic_fast_accelerated()` is `cfg!(target_os = "macos")`, so
        // `fast_cost_prior` classifies every format Cheap, no shot is ever narrowed and the cap
        // is never consulted. Printing "prefetch window 8+3, at most N of M workers" here stated
        // the tuning of two DEAD levers as live behaviour — on the one line this round nominates
        // as its verification instrument. The Mac line names what actually runs (lever 3) and
        // says the other two are inert, and why.
        #[cfg(target_os = "macos")]
        log_event(&format!(
            "pool posture: folder-open detail priming {} ms; the format-aware prefetch runway \
             and the costly-decode pool cap are INERT on this trunk — Image I/O decodes HEIC in \
             hardware, so no format classifies costly \
             (FALCON_CLASSIC_POSTURE=1 reverts the priming)",
            support::OPEN_PRIME_MAX_MS,
        ));
    } else {
        // v0.8.195 fix tail (skeptic A, O2 — CONFIRMED): the line is a composer now, because it had
        // to grow a clause. With efficiency mode ENGAGED — Auto on a laptop on battery, i.e. the
        // shipped default — "full prefetch window for every format" and "no costly-decode pool cap"
        // are both false, and an owner bisecting a browse regression with the documented revert
        // would not get v0.8.110 and nothing would say so. The RULING keeps efficiency ungated on
        // this switch (classic posture reverts the v0.8.111 posture, not every later feature); the
        // line stops over-claiming instead, and names the lever that closes the gap.
        log_event(support::classic_posture_boot_line());
    }

    // v0.8.101: the HEIC strategy's ONE-SWITCH revert, stated at boot so a log never leaves the
    // reader guessing which HEIC paths ran. Only the classic case prints — the default posture is
    // announced by the S1/S2 lane notes the first time a HEIC is actually decoded, so a JPEG-only
    // session stays silent about a format it never touched.
    // v0.8.102 (F12): the TAIL of that line is platform-specific and used to be stated as a
    // universal truth. The switch reverts S1/S2, which is the whole HEIC strategy on Windows — but
    // NOT macOS's H5 (v0.9.30), whose classic `decode_heic` deliberately keeps passing `scale_to`
    // into Image I/O's subsample ladder. A Mac reader arming the revert to reproduce a v0.8.100-shaped
    // decode was being told he had one when the scale-through was still running. This log line IS the
    // round's stated verification instrument for exactly that question, so it must not over-claim.
    // v0.8.103 (V9): the discriminant is `windows` / `macos`, matching the cfgs S1, S2 and
    // `decode_heic` actually use — v0.8.102 split on `not(macos)` / `macos`, so a Linux build got the
    // Windows-only "full-decodes the main image" text for a `decode_heic` that bails outright. This
    // trunk has all THREE arms because it has all three decoders: WIC on Windows, Image I/O on macOS,
    // and nothing at all anywhere else.
    if falcon_decode::classic_heic() {
        #[cfg(windows)]
        log_event(
            "heic lane: CLASSIC (FALCON_CLASSIC_HEIC=1) — S1 embedded-preview thumbs OFF, \
             S2 decode-at-scale OFF; every tier full-decodes the main image then Lanczos-downscales",
        );
        #[cfg(target_os = "macos")]
        log_event(
            "heic lane: CLASSIC (FALCON_CLASSIC_HEIC=1) — S1 embedded-preview thumbs OFF, \
             S2 decode-at-scale OFF; every tier decodes the main image on the Image I/O subsample \
             ladder (v0.9.30 / H5, which this switch does NOT revert) then Lanczos-downscales",
        );
        #[cfg(not(any(windows, target_os = "macos")))]
        log_event(
            "heic lane: CLASSIC (FALCON_CLASSIC_HEIC=1) — S1 embedded-preview thumbs OFF, \
             S2 decode-at-scale OFF; note that HEIC decode is unavailable on this target entirely \
             (WIC on Windows, Image I/O on macOS), so the switch changes nothing here",
        );
    }
    // v0.9.23 (one-pool): the per-worker context + per-job body live in named items now
    // (FastWorkerCtx / run_fast_job / spawn_fixed_fast_pool — beside decode_pool_workers), shared
    // by BOTH pool shapes. Windows spawns the identical fixed pool (same count, same log line,
    // same dequeue loop, same body). macOS: classic hatch → the same fixed pool; otherwise the
    // ELASTIC pool spawns at the thumbnail-pool site below (it serves both job classes, so it
    // needs the thumb context too).
    let fast_ctx = FastWorkerCtx {
        camera: Some(fast.camera.worker(film.sources.clone())),
        pump: fast.pump.clone(), // v0.8.26 (§64): the Arc lives in FastTier; workers clone just this store
        cur_atomic: cur_atomic.clone(),
        hover_ask: fast.hover_ask.clone(), // v1.0.0-rc (FIX 2026-09-07): the hover preview's ask
        tx: tx.clone(),
        shots: shots.clone(),
        generation: generation.clone(),
        scrub_dim_atomic: scrub_dim_atomic.clone(),
        fast_super: fast_super.clone(),
        async_blur: async_blur.clone(),
        frost_thumb: frost_thumb.clone(), // A3: gate the frost-from-thumb read (per job)
        frost_map: film.frost.clone(), // v0.8.32 (§64): the shared thumb-derived mip map via Film (fast pool READS)
        frost_misses: frost_misses.clone(), // A3: fmiss counter for the perf line
        fast_decodes: fast_decodes.clone(),
        fast_memory: fast.memory.clone(), fast_failed: fast.failed.clone(), // v0.8.26 (§64): from FastTier
        orient_cache: meta.orient_cache.clone(), // F2b: read each shot's base orientation once per folder
        // ── v0.9.66 (the round-7 sync): the terms the trunk's worker gained at v0.8.170-173 ──
        detail_dim: detail_dim_atomic.clone(),
        adapt_max,
        raw_mode: raw_mode.clone(),
        det_epoch: det_epoch.clone(),
        derive_tx: derive_tx.clone(),
        cloud_skipped: film.cloud_skipped.clone(), // the cloud-only round: the workers' notes, via Film
    };
    // 2026-10-25 (round 3 step a): before the first worker starts; each takes its own place and
    // low-priority pool as it starts (Windows only).
    let prep_on = prep_priority::enabled_from_env(std::env::var("FALCON_LOW_PRIORITY_PREP").ok().as_deref());
    prep_priority::PREP.configure(prep_on);
    log_event(&format!(
        "preview, detail and thumbnail preparation: {}",
        if prep_on { "below normal priority" } else { "normal priority (FALCON_LOW_PRIORITY_PREP=0, or not Windows)" }
    ));
    #[cfg(not(target_os = "macos"))]
    spawn_fixed_fast_pool(nworkers, boot.pool18, &fast_ctx);
    #[cfg(target_os = "macos")]
    if classic_pools() {
        // The owner-mandated escape hatch: ONE env switch restores the entire pre-v0.9.23 mac
        // posture (this fixed pool + the fixed thumb pool + ram/2 budget + L2 on + inert valve).
        log_event("pool: CLASSIC mode (env) — elastic governor disabled");
        spawn_fixed_fast_pool(nworkers, boot.pool18, &fast_ctx);
    }

    window_render::start_derive(
        &tx,
        &film,
        &frost_thumb,
        &frost_misses,
        &async_blur,
        &generation,
        &fast,
        derive_rx,
    );

    window_render::start_detail(
        &det_tx,
        &dims_res_tx,
        &shots,
        &generation,
        &use_nvjpeg,
        &raw_mode,
        &meta,
        &det_epoch,
        &det_busy,
        &det_cpu,
        &detail_dim_atomic,
        &output_gamut,
        &cur_atomic,
        &comparison.compare_atomic,
        &detail_ahead_atomic,
        &det_awaited,
        &yuv_enabled,
        &derive_tx,
        &scrub_dim_atomic,
        &fast_super,
        &film,
        nv,
        cores,
        req_rx,
    );

    window_render::start_roi(
        &shots,
        &generation,
        &roi_res_tx,
        &roi_yuv_res_tx,
        &roi_busy,
        &roi_decode_ms,
        &roi,
        &output_gamut,
        &use_nvjpeg,
        &yuv_enabled,
        nv_roi,
        roi_req_rx,
        cores,
    );

    // ── thumbnail worker POOL (G6) ──
    // Decodes small THUMB_DIM RGBA thumbnails off the UI thread for the filmstrip + Selection grid.
    // catch_unwind-guarded so a crafted/corrupt file can't kill it.
    // Windows and classic Mac share a priority queue. The ordinary workers admit every format at
    // the width the speed setting gives (`thumb_width`), and on-screen finished pictures of any
    // format go to the on-screen lane at that width, within the pixel budget (`thumb_budget`).
    // Normal Mac builds dispatch these same jobs from the governed elastic pool alongside
    // preview work (MacPoolGov::step).
    let thumb_ctx = ThumbWorkerCtx {
        shots: shots.clone(),
        generation: generation.clone(),
        sources: film.sources.clone(),
        thumb_res_tx: thumb_res_tx.clone(),
        thumb_failed: film.failed.clone(), // v0.8.32 (§64): the (gen,idx) thumb failure latch via Film
        frost_map: film.frost.clone(), // v0.8.32 (§64): park the 160 px frost mip via Film
        auto_orient: auto_orient.clone(), // v0.8.0: gates the per-thumb orientation read
        orient_cache: meta.orient_cache.clone(), // F2b: shared JPG-side base cache
        output_gamut: output_gamut.clone(), // v0.8.104 (Round-A C2): the thumb tier's CM destination
        cloud_skipped: film.cloud_skipped.clone(), // the cloud-only round: the files found online-only, via Film
    };
    #[cfg(not(target_os = "macos"))]
    spawn_fixed_thumb_pool(thumb_req_rx, &thumb_ctx);
    // v0.9.60 (W2-3): Some(_) only under the ELASTIC pool — the sender the tick uses so thumbnail
    // requests wake parked elastic workers. The fixed pool has its own receiver and worker wakeups.
    #[cfg(target_os = "macos")]
    let mut thumb_notify_tx: Option<Sender<support::ThumbReq>> = None;
    #[cfg(target_os = "macos")]
    let mac_pool_gov: Option<Rc<MacPoolGov>> = if classic_pools() {
        spawn_fixed_thumb_pool(thumb_req_rx, &thumb_ctx);
        None // classic posture: fixed pools, no governor (the boot already logged the mode)
    } else {
        thumb_notify_tx =
            Some(spawn_thumb_notify_relay(thumb_req_tx.clone(), fast.pump.clone()));
        Some(spawn_elastic_pool(
            &boot,
            cores,
            actual_vram,
            l2_total_ram,
            fast_ctx.clone(),
            thumb_ctx.clone(),
            Arc::new(Mutex::new(support::ThumbQueue::new(thumb_req_rx))),
        ))
    };

    // ── white-balance Kelvin worker ──
    // Computes the as-shot colour temperature from the RAW's WB metadata (brand-agnostic,
    // metadata-only decode). Off the UI thread because reading the RAW file is heavy; the
    // tick caches each result so a shot is only computed once.
    {
        let wb_res_tx = wb_res_tx.clone();
        std::thread::spawn(move || {
            while let Ok((id, gen, path, raw_viewed)) = wb_req_rx.recv() {
                // Fix round 2 (`CS-13`): in Preview mode a pair's online-only RAW is not opened at
                // all — the stage reads the JPEG, so the reading must not download the RAW.
                if support::wb_read_refused(raw_viewed, &path, falcon_decode::file_is_cloud_placeholder) {
                    let _ = wb_res_tx.send((id, gen, support::WbAnswer::CloudOnly));
                    continue;
                }
                // Guard the metadata-only RAW probe: a panic in rawler on a crafted file must not
                // kill the WB worker (it would silently disable colour-temperature for the session).
                let k = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wb_kelvin(&path)))
                    .unwrap_or(None);
                match k {
                    Some(k) => eprintln!("wb #{id}: {k} K"),
                    None => eprintln!("wb #{id}: (no temp)"),
                }
                let _ = wb_res_tx.send((id, gen, support::WbAnswer::Kelvin(k)));
            }
        });
    }

    // ── EXIF + source-dimension workers (off the UI thread) ──
    // Both read files (EXIF directory parse / SOF marker walk, 16 MiB budget) that would otherwise hitch the
    // 16 ms tick on slow volumes. catch_unwind so a crafted/corrupt file can't kill the worker.
    {
        let shots = shots.clone();
        let generation = generation.clone();
        let exif_res_tx = exif_res_tx.clone();
        let auto_orient = auto_orient.clone(); // v0.8.0: the oriented-dims row gate
        let orient_cache = meta.orient_cache.clone(); // F2b: shared JPG-side base cache
        std::thread::spawn(move || {
            while let Ok((id, req_gen, delta)) = exif_req_rx.recv() {
                let (snap, g) = {
                    let s = shots.lock().unwrap_or_else(|e| e.into_inner());
                    (s.clone(), generation.load(Ordering::Relaxed))
                };
                if g != req_gen {
                    continue; // folder swapped → drop the stale request
                }
                let (pairs, base, applied) = snap
                    .get(id)
                    .map(|shot| {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            // v0.8.0: the info panel's Dimensions row shows the ORIENTED W × H
                            // (user gate) — compose the display turns exactly like the render
                            // tiers (worker-read RAW base + the live auto flag + the request's
                            // manual delta; item a: base ungated, compose is the sole gate).
                            // F2b: the JPG-side base is served from the shared per-shot cache.
                            let base = cached_base_jpg(&orient_cache, id, g, shot);
                            let applied = compose_turns(auto_orient.load(Ordering::Relaxed), base, delta);
                            // F1 (§5 defect #4): echo (base, applied) so drain_exif can drop a landing
                            // whose baked turns no longer match the live compose. A rotate/auto-flip after
                            // the request clears this shot's exif_cache + request latch; without this guard
                            // a stale in-flight result re-fills the cache and the (idx)-keyed request gate
                            // never re-fires, freezing the Dimensions row on the old orientation. Mirrors
                            // the thumb drain's `applied != rot.compose(base, idx)` self-healing drop.
                            (exif_rows(shot, applied), base, applied)
                        }))
                        .unwrap_or_default()
                    })
                    .unwrap_or_default();
                let _ = exif_res_tx.send((id, g, pairs, base, applied));
            }
        });
    }
    window_render::start_dims(
        &shots,
        &generation,
        &dims_res_tx,
        dims_req_rx,
    );

    let display_colour = display_colour::State::new(output_gamut.clone());
    let display_colors = display_colour.display_colors.clone();
    let display_move_at = display_colour.display_move_at.clone();
    let display_migrated = display_colour.display_migrated.clone();

    // The confirm dialog's state, made before the settings below so the start-up can tell it the platform's words.
    let confirm_dialog = confirm_dialog::State::new();
    // ── load persisted settings, apply to UI/runtime ──
    {
        let settings = load_settings();
        // keymap: start from defaults, overlay the saved bindings (so new actions added
        // in a later build still appear even if the file predates them).
        {
            let mut km = keymap.borrow_mut();
            for (id, _, d) in ACTIONS {
                km.insert(id.to_string(), d.to_string());
            }
            // v0.8.65 (C3/H4): the BASIC actions seed exactly like ACTIONS — token defaults, so a
            // file that predates them (absent-from-settings) reproduces today's hardcoded keys.
            for (id, _, d) in BASIC_ACTIONS {
                km.insert(id.to_string(), d.to_string());
            }
            for (k, v) in &settings.keybinds {
                km.insert(k.clone(), v.clone());
            }
            // v0.8.0: a pre-v0.8.0 file can't name the new rotate actions, so their seeded defaults
            // ("r"/"R") can collide with a user's saved rebind (e.g. reject="r") — with no de-dup,
            // dispatch resolves "r" via randomized HashMap iteration. Clear the DEFAULT-sourced side of
            // any collision (the saved bind always wins) and log each drop.
            for (id, key, winner) in dedup_keymap(&mut km, &settings.keybinds) {
                log_event(&format!(
                    "keybind: default '{key}' for {id} disabled — key already bound to {winner}"
                ));
            }
        }
        app.set_keybinds(keybind_model.clone().into());
        keybind_model.set_vec(keybind_rows(&keymap.borrow(), &None, &None));
        // v0.8.65 (C3/H4): the BASIC SHORTCUTS rows + the FocusScope's live dispatch tokens.
        app.set_basic_binds(basic_model.clone().into());
        basic_model.set_vec(basic_rows(&keymap.borrow(), &None, &None));
        refresh_basic_keys(&app, &keymap.borrow());
        refresh_menu_shortcuts(&app, &keymap.borrow()); // v0.8.28: seed the context-menu shortcut peeks (incl. the v0.9.3 fixed copy/delete chips)
        // v0.9.3 (§66): the remaining table-routed UI strings/flags — the reveal-in-file-manager verb
        // and the FILE ASSOCIATIONS card visibility. Windows values byte-equal the pre-refactor literals
        // (pinned by windows_strings_unchanged); the macOS arm swaps them to Finder / Info.plist wording.
        app.set_reveal_verb(i18n::tr(platform::PLATFORM.reveal_verb).into());
        app.set_file_assoc_visible(platform::PLATFORM.file_assoc_visible);
        app.set_cmyk_route_visible(platform::PLATFORM.cmyk_route_visible);
        // v0.9.9 (P6): the accel-toggle label — nvJPEG on Windows (byte-identical to the old .slint
        // literal, pinned by windows_strings_unchanged), Image I/O on macOS.
        app.set_accel_toggle_label(platform::accel_toggle_label().into());
        // v0.9.12 (C2/M12): the delete/empty confirmation nouns — "Recycle Bin" on Windows (byte-identical
        // to `confirm_dialog::Told::default()`, pinned), "Trash" on macOS. The title/body ride the platform
        // composers; the two button labels route the PLATFORM table's move_to_trash / empty_to_trash fields.
        // v0.8.119 (design-sweep Y45): the title is the count headline's PHRASE now, so it is
        // composed from the ./Rejected probe's number (the sole writer, in the tick). Told here at
        // n = 0 purely so the dialog never holds its Windows-flavoured default on macOS;
        // the dialog itself is unreachable before the probe runs (its button needs count > 0).
        confirm_dialog.tell_empty(
            platform::empty_confirm_title(0),
            platform::empty_rejected_confirm_body(),
            i18n::tr(platform::PLATFORM.empty_to_trash),
        );
        // v1.0 MERGE TAIL [B-R3, L26]: the kind-8 Overwrite WARN BODY joins its two siblings on the
        // routed side. The merge routed this dialog’s BUTTONS and left its body typing the other
        // OS’s bin three lines above them.
        confirm_dialog.tell_overwrite(platform::overwrite_confirm_body());
        // v1.0 MERGE TAIL [B-R1, L17]: the battery switch's Battery saver clause (round 2a; it was
        // the Efficiency card's Auto clause). `saver` is structurally false on macOS (Low Power Mode
        // is not read), so the Windows half of the rule is not named there.
        app.set_battery_switch_clause(platform::battery_switch_clause().into());
        app.set_mode_performance_line(platform::mode_performance_line().into());
        confirm_dialog.tell_delete_label(i18n::tr(platform::PLATFORM.move_to_trash));
        // v0.8.71 (Round B assoc): the HEIC row's conditional availability — a boot-time READ-ONLY
        // WIC codec-registry probe (no decode, session-cached; a codec installed mid-session enables
        // next launch). Codec absent → the row fades + disables (its explanation line mounts under
        // it) and the persisted-default checked state is forced off so a faded row can never render
        // checked. macOS: always true (Image I/O — the per-platform-availability rule).
        // 1.1.0-rc.1 (issue #11, A5): only a DEFINITE absence disables the row and runs the cleanup
        // below; a failed or incomplete check leaves HEIC exactly as it is.
        let heic_state = heic_codec_state();
        let heic_avail = heic_assoc_available(heic_state);
        app.set_assoc_heic_avail(heic_avail);
        app.set_assoc_heic_tip(platform::heic_assoc_missing_tip().into());
        if !heic_avail {
            app.set_assoc_heic(false);
            log_event("assoc: WIC HEIF codec absent — HEIC row disabled");
        } else if heic_state.is_none() {
            log_event("assoc: HEIC codec check failed — leaving HEIC associations untouched");
        }
        // Remove stale HEIC claims only from the registered copy. This narrow cleanup never
        // invokes full Apply: starting another exe must not replace opening commands or icons.
        if !heic_avail {
            match assoc_cleanup_heic() {
                Ok(true) => log_event("assoc: HEIC codec absent — cleaned stale .heic/.heif claims"),
                Ok(false) => {},
                Err(e) => log_event(&format!("assoc: HEIC stale-claim cleanup FAILED: {e}")),
            }
        }
        // v1.0.0-rc FIX (owner report 2026-09-06): an install registered by an earlier build carries
        // "Falcon photo" as the ProgId's description, which Explorer printed as the TYPE of every
        // photo (one "Falcon photo" group instead of JPG / CR3 / PNG). Remove it once, here, so the
        // repair does not wait for a Settings visit; `assoc_repair_type_name` is silent when there is
        // nothing to do and never creates a key on a box that never registered.
        if let Err(e) = assoc_upgrade_icons(settings.distinct_raw_icons) {
            app.set_assoc_status(tr_format!("Couldn't update the file icons: {error}", error = e).into());
            log_event(&format!("assoc: icon upgrade failed: {e}"));
        }
        if assoc_repair_type_name() {
            log_event("assoc: removed the ProgId's \"Falcon photo\" description — Explorer's Type column reads the format again");
        }
        // v0.8.65 (C3/M9, the M12 pattern): the colour card's OS-concept copy — Windows byte-identical
        // (pinned); the Mac arm names ColorSync / System Settings → Displays.
        app.set_gamut_copy(i18n::tr(platform::PLATFORM.gamut_copy).into());
        // v0.8.119 (design-sweep O24): the Selection panel's Empty invoker speaks the platform's
        // trash noun, like the confirm dialog it opens (L26 — one noun per OS, every surface).
        app.set_empty_action_label(i18n::tr(platform::PLATFORM.empty_action_label).into());
        // v0.8.119 (design-sweep O29): why the GPU-decode row is dead, when it is.
        app.set_accel_unavail_note(i18n::tr(platform::PLATFORM.accel_unavail_note).into());
        // v0.8.119 (design-sweep O28): the two DEVELOPER engine rows macOS forces off. `l2_allowed()`
        // is the platform policy the ram_l2 write sites already AND in; publishing it here makes the
        // ROWS say what the engine does, instead of rendering a raw persisted flag as if it were the
        // live state — the Mac build showed "RAM frame cache (L2)" ON at every launch while the cache
        // was disabled by policy, answering wrongly the one question the row exists to answer, at the
        // DEFAULT setting, to exactly the tester audience. The rows stay MOUNTED (the truth about
        // this build is worth seeing) and go inert + faded with one inline reason under the pair —
        // the HEIC-assoc pattern. On Windows and under FALCON_CLASSIC_POOLS this is true / "" and
        // both rows are byte-identical to v0.8.118. (`dev-l2-on` is DERIVED in Slint from
        // `ram-l2 && dev-levers-live`, so the toggle stays live where the cache is.)
        let levers_live = l2_allowed();
        app.set_dev_levers_live(levers_live);
        app.set_dev_levers_note(if levers_live {
            slint::SharedString::new()
        } else {
            i18n::tr("Off on macOS: one unified memory pool serves the GPU and the app, so a second CPU-side byte cache double-books it, and the decode pool is sized from that same budget. Set FALCON_CLASSIC_POOLS=1 to restore the Windows-style pools for a comparison run.").into()
        });
        // v0.8.125 (C6a / Round-B W1-5): the Empty-./Rejected confirm BODY is published a few
        // hundred lines below, beside its headline — the Mac arm hoisted both there. What THIS
        // round changed is the composition, not the publish site: see `empty_rejected_confirm_body`.
        set_gamut_labels(&app);
        // v0.8.65 (C3/H5): the geometry-memory toggle (default OFF — absent key == today's behaviour).
        app.set_remember_geometry(settings.remember_geometry);
        // v0.8.67 (D): the welcome/onboarding panel — shows ONCE on the first primary launch (the
        // persisted latch absent/false). Pure UI overlay: it never blocks the boot scan or headless
        // log verification. The Settings footer's "Show welcome" re-opens it on demand (that path
        // never consults the latch).
        // v0.8.76: the latch persists AT SHOW (owner repro: launch → see it → Windows restart →
        // see it again — the old close-observer-only latch meant an exit with the panel still open
        // flushed shown=false). `onboarding_boot` decides; the live property goes TRUE in both
        // arms — the panel this boot opened still shows (welcome-open is computed from the
        // pre-flip SETTINGS value) — and `latch_now` nudges an immediate save at the dedup-seed
        // below, so even a hard kill right after boot can't resurrect the panel. The `.slint`
        // `changed welcome-open` close observer stays as a redundant latch (its keys.focus() is
        // load-bearing on close).
        let (_, onboarding_latch_now) = support::onboarding_boot(settings.onboarding_shown);
        app.set_onboarding_shown(settings.onboarding_shown || onboarding_latch_now);
        // 2026-10-26 (round 2a): …and once more after a FEATURE update (1.0 → 1.1, never a patch),
        // with the wording for people who already use Falcon. The feature version that showed it is
        // recorded the moment it shows (the persist-at-show contract above), and the nudge below
        // saves it at once.
        let (welcome_open_at_boot, guide_updating) = support::guide_boot(
            settings.onboarding_shown,
            &settings.guide_seen_feature,
            env!("CARGO_PKG_VERSION"),
        );
        app.set_welcome_updating(guide_updating);
        app.set_guide_seen_feature(if welcome_open_at_boot {
            support::feature_version_text(env!("CARGO_PKG_VERSION")).into()
        } else {
            settings.guide_seen_feature.as_str().into()
        });
        app.set_welcome_feature(support::feature_version_text(env!("CARGO_PKG_VERSION")).into());
        app.set_welcome_open(welcome_open_at_boot);
        // v0.9.16 (Round B assoc): the popup latch + captured incumbents round-trip on EVERY OS (a
        // loaded value must never be dropped by a save), but the popup itself is Mac-only below.
        // v0.9.20: `assoc_boot` decides arm/open/latch from the PRE-FLIP persisted values (never the
        // live properties — `onboarding_boot` above may itself have just forced onboarding-shown
        // true), mirroring `onboarding_boot`'s persist-at-show contract: latching only at CLOSE (the
        // `.slint` `changed assoc-prompt-open` observer alone) let an exit with the welcome — or any
        // panel — still up flush shown=false, and the popup resurrected on a later launch even though
        // this session had already committed to showing it. The live property goes true HERE, the
        // moment the popup is armed-or-opened, and the boot dedup-seed nudge below persists it
        // immediately, so a hard kill right after boot can't resurrect it either. Non-Mac platforms
        // have no popup to arm/open, so the property simply round-trips the persisted value
        // (assoc_latch_now stays false — nothing to latch).
        #[cfg(target_os = "macos")]
        let (assoc_arm_now, assoc_open_at_boot, assoc_latch_now) =
            support::assoc_boot(settings.onboarding_shown, settings.assoc_prompt_shown);
        #[cfg(not(target_os = "macos"))]
        let assoc_latch_now = false;
        app.set_assoc_prompt_shown(settings.assoc_prompt_shown || assoc_latch_now);
        assoc_prev_seed(settings.assoc_prev_defaults());
        #[cfg(target_os = "macos")]
        {
            // The Mac FILE ASSOCIATIONS card (default-handler rows) replaces the Windows
            // checkbox/register card; the rows model is built on Settings open (refresh-assoc).
            app.set_assoc_mac_mode(true);
            // SEQUENCING (owner rule): the popup NEVER stacks with the welcome — or with ANY panel.
            // First-ever launch → the welcome shows first and the popup is ARMED; the .slint
            // `changed modal-open` observer (v0.9.17 FIX 1, v0.9.20 decoupled from assoc-prompt-shown —
            // see the .slint comment) opens it only when the UI goes IDLE, so a welcome that closes
            // INTO Settings (gear / footer link) or any other panel makes the popup wait until that
            // surface closes too. Welcome already seen in a prior launch → no welcome, so modal-open
            // never transitions for the observer to catch; the popup opens at boot directly (idle by
            // construction — no panel is up before app.run()). Exactly once, as before.
            // 1.1.0-rc.1 (issue #11 batch, M4): a test build can't set defaults, so it never asks.
            let (assoc_arm_now, assoc_open_at_boot) =
                support::assoc_popup_allowed(assoc_arm_now, assoc_open_at_boot, mac_experiment::associations_allowed());
            if assoc_arm_now {
                app.set_assoc_prompt_armed(true);
                log_event("assoc: first-launch popup armed (opens when the UI is idle)");
            } else if assoc_open_at_boot {
                app.set_assoc_prompt_open(true);
                log_event("assoc: first-launch popup opened (welcome already shown)");
            }
        }
        // 1.1.0-rc.1 (issue #11): THE UPDATE PROMPT (owner's diagram, 27 October). Every launch of a
        // version whose photos still open in another copy offers "Update to Falcon {version}", until
        // they open here; an older version than one already run never offers it. Only Windows asks, so
        // only Windows records the versions that have run (`VERSIONS_RUN_DIR`, write-once: review R1).
        #[cfg(windows)]
        {
            let older_than_newest = config_dir()
                .is_some_and(|d| support::newest_version_boot(&d.join(VERSIONS_RUN_DIR), env!("CARGO_PKG_VERSION")));
            // Cheap inputs first: the registry read and the versions; the file probe and the paths only
            // when they can still change the answer.
            let registered = assoc_registered();
            let open_here = registered && !older_than_newest && assoc_opens_here();
            let from_temp = registered && !older_than_newest && !open_here && std::env::current_exe()
                .is_ok_and(|exe| support::exe_under(Some(&std::env::temp_dir()), &exe));
            let prompt = support::update_prompt(registered, open_here, older_than_newest, from_temp);
            if prompt != support::UpdatePrompt::Nothing {
                let zip = prompt == support::UpdatePrompt::ExtractFirst;
                app.set_update_version(env!("CARGO_PKG_VERSION").into());
                app.set_update_prompt_zip(zip);
                // The Mac popup's sequencing: never stacked with the welcome guide or any panel.
                // Opens when the UI is idle (the `changed modal-open` observer), or now when no guide
                // shows (idle by construction: nothing is up before app.run()).
                let why = if zip { "running from the temp folder" } else { "photos open in another copy" };
                if welcome_open_at_boot {
                    app.set_update_prompt_armed(true);
                    log_event(&format!("assoc: update prompt armed ({why}; opens when the UI is idle)"));
                } else {
                    app.set_update_prompt_open(true);
                    log_event(&format!("assoc: update prompt opened ({why})"));
                }
            }
        }
        // v0.8.69 (E/H2): the "Sync ratings to XMP" toggle (default OFF — absent key == pre-v0.8.69
        // behaviour, no sidecars written). The journal is reseeded to the folder's ratings at open, so a
        // persistently-ON install only syncs CHANGES made after this launch (the enable-time backfill is
        // the one explicit catch-up of pre-existing ratings).
        app.set_xmp_sync(settings.xmp_sync_ratings);
        // v0.8.65 (C3): the Settings footer version row — routed through a property so main shows
        // this crate's version and the macos-prototype branch automatically shows its own.
        app.set_app_version(env!("CARGO_PKG_VERSION").into());
        app.set_mac_assoc_change_enabled(mac_experiment::associations_allowed());
        app.set_mac_experiment_host(mac_experiment::native_host());
        if mac_experiment::active() {
            app.set_mac_experiment_label(mac_experiment::label().into());
            app.set_mac_full_candidate(mac_experiment::full_candidate());
            app.set_app_version(mac_experiment::build_label().into());
        }
        // v0.9.11 (native traffic lights): macOS runs DECORATED (no-frame = !native-window-controls
        // in main_window.slint) with the system drawing the light cluster — Falcon's custom min/max/
        // close unmount and the bar content shifts right 80px (the standard lights end ≈72px from
        // the left edge; +8px = the bar chips' Theme.space-2 breathing gap). MUST run before
        // app.run(): the winit window is created at first show, and the no-frame binding must
        // already hold its final value when the pending window attributes are applied. Windows
        // keeps the .slint defaults (false / 0px) — pixel-identical, pinned by the tipgeom rig.
        #[cfg(target_os = "macos")]
        {
            app.set_native_window_controls(true);
            app.set_titlebar_leading_inset(80.0);
            // v0.9.12 (C2/M10): hide the DEVELOPER GPU-backend override picker (Vulkan/DX12 is meaningless
            // on the Metal-only Mac backend; the read-only status line still names the live backend).
            app.set_is_mac(true);
            // v0.9.60 (W2-4) → v1.0 MERGE [A-4]: THE ADAPTER PICK STAYS; THE INDICATOR DOES NOT.
            // The GPU adapter preference is genuinely boot-only — it is consulted while the adapter
            // is being requested, so unplugging mid-session cannot change the device already
            // selected — and A-4 leaves it exactly as the branch shipped it. What retires is the
            // BOOT-LATCHED title-bar leaf it drove (an L43 live-but-irreversible latch, F3-3): the
            // trunk's LIVE efficiency posture is the one mechanism now, on both platforms, reading
            // this same IOKit probe every two seconds through `power_probe`'s new macOS arm, and the
            // owner ruled ONE leaf for the title bar (default L3). The log line says what it did.
            let saver = support::on_battery_power();
            falcon_gpu::set_low_power(saver);
            log_event(&format!(
                "power: {} at boot — GPU adapter preference {} (boot-only); the live efficiency \
                 posture is what the title bar reports",
                if saver { "battery" } else { "wall power" },
                if saver { "LowPower" } else { "HighPerformance" },
            ));
        }
        // v0.8.50 (G2): the grid dock + filmstrip visibility — persisted state applied at boot.
        // Restore the preferred width; the visible grid tick fits it to the final window
        // without replacing the preference when the window is temporarily narrow.
        app.set_grid_open(settings.grid_open);
        support::restore_grid_width(&app, settings.grid_dock_w);
        app.set_film_visible(settings.film_visible);

        support::apply_input_settings(&app, &settings);
        app.set_async_blur(settings.async_blur);
        async_blur.store(settings.async_blur, Ordering::Relaxed); // keep the worker atomic in sync
        app.set_ram_l2(settings.ram_l2);
        // v0.7.7: keep the L2-gate atomic in sync. v0.9.23: ANDed with the platform gate (macOS
        // non-classic pins it off; the toggle keeps showing the persisted preference — flagged).
        ram_l2.store(settings.ram_l2 && l2_allowed(), Ordering::Relaxed);
        app.set_detail_sched(settings.detail_sched);
        detail_sched.store(settings.detail_sched, Ordering::Relaxed); // v0.7.9: keep the levers' gate in sync
        app.set_frost_thumb(settings.frost_thumb);
        frost_thumb.store(settings.frost_thumb, Ordering::Relaxed); // A3: keep the pool's frost-gate atomic in sync
        // v0.8.0: auto-orient (no Settings UI row yet — 1b adds it): keep the workers' atomic +
        // the tick's RotState mirror in lock-step with the persisted value.
        auto_orient.store(settings.auto_orient, Ordering::Relaxed);
        rot.auto.set(settings.auto_orient);
        // A3: pool18 is boot-only — the pool was already sized from boot.pool18 at spawn. Just reflect
        // the persisted value in the toggle (the label tells the user the change applies on restart).
        app.set_pool18(settings.pool18);
        app.set_direct_bulk_rating(settings.direct_bulk_rating); // v0.8.130 (W2-2): persist-only, read live by the bulk-rate path
        // ── v0.8.169 (item 7): the HEIC lane cap's three UI properties. ────────────────────────
        // The VALUE is re-stored through `set_heic_lane_cap` rather than assumed: the boot seed
        // above ran on the EARLY settings read, this is the main apply, and routing both through
        // the one setter means the clamp is applied once, in one place, and the property shows the
        // number that is actually live. `-env` gates the control's mount; `-note` is the sentence.
        // v0.8.171 (OWNER RULING): HEIC speed priority — the atomic the hardware lane's router reads
        // per decode, plus the row's own property. Live: no restart, no folder reopen, nothing latched.
        support::set_heic_speed_priority(settings.heic_speed_priority);
        app.set_heic_speed_priority(settings.heic_speed_priority);
        falcon_decode::set_cmyk_os_route(settings.cmyk_os_route);
        app.set_cmyk_os_route(settings.cmyk_os_route);
        // v1.0.0-rc (queue item 31): the Review panel's hover preview and its A/B timing. Both are
        // PERSIST-ONLY — the step reads them through the Slint-composed gate `hover-preview-live`
        // and through `hover-preview-instant` directly — so there is nothing to set beyond the two
        // properties, exactly like `motion_ui` / `direct_bulk_rating` above. The Slint literals are
        // `true` / `false`, matching `Settings::default()`; this apply is what makes a saved choice
        // survive a launch.
        app.set_hover_to_preview(settings.hover_to_preview);
        app.set_hover_preview_instant(settings.hover_preview_instant);
        // …and the A/B row's two cells, from `HoverAppears` itself. The Slint property declares the
        // same two words as its default (which is what the rig row pins against the enum); this
        // publish is what makes the enum the thing that actually ships them.
        app.set_hover_appears_seg_opts(slint::ModelRc::new(slint::VecModel::from(
            support::hover_appears_opts(),
        )));
        // 2026-10-26 (round 2a): the saved mode, the battery switch and the background wait — the
        // atomics and the controls' properties from the ONE setter each, so the number the tick
        // spends and the cell the control lights are the same number, including when the file held
        // something out of range. `FALCON_EFFICIENCY=0` turns the battery switch off for the session
        // only; the status line says so and the switch still persists.
        app.set_mode(i32::from(support::set_saved_mode(i32::from(settings.mode))));
        support::set_battery_power_saver(settings.battery_power_saver);
        app.set_battery_power_saver(settings.battery_power_saver);
        app.set_bg_wait_s(settings.bg_wait_s as i32);
        // 2026-10-27 (round 2b): Custom's numbers onto its card, in range — the tick reads them back
        // off the card every pass, as it does the wait.
        support::set_custom_limits_on(&app, settings.custom_limits());
        // v0.8.172 (G10): the WITNESS is mirrored back into the property FIRST, so `build_settings`
        // re-persists an install's existing "the control has been used" fact instead of clearing it
        // on the next periodic save — which would re-arm the migration against a deliberate Uncapped
        // every launch. (The migration itself already ran at the early read above; this apply reads
        // the same two fields and reaches the same number, with no second log line.)
        app.set_heic_lane_cap_set(settings.heic_lane_cap_set);
        let lane_cap_live = support::set_heic_lane_cap(support::heic_lane_cap_from_settings(
            settings.heic_lane_cap,
            settings.heic_lane_cap_set,
        ));
        app.set_heic_lane_cap(lane_cap_live as i32);
        app.set_heic_lane_cap_env(support::heic_lane_cap_env().is_some());
        app.set_heic_lane_cap_note(
            support::lane_cap_note(support::heic_lane_cap_env(), lane_cap_live).into(),
        );
        // v0.8.12 (M4): toast-motion dev toggle — a PURE UI gate (Slint `eff-reveal` reads the
        // property directly), so a flip live-updates with no atomic/callback; persisted straight off
        // its Slint property by build_settings, like dev_hud.
        app.set_motion_ui(settings.motion_ui);
        // v0.8.154 (A6, owner ruling Q20): the info panel's reading mode, restored across launches.
        // Clamped rather than trusted: the file is user-editable and `info-view` indexes three
        // mount arms, so an out-of-range value would render an empty panel with no way back.
        // A folder that carries its own `info_view` in its sidecar overwrites this on load
        // (`photo_details::apply_panels_open` → `info_view_or_standard`); this is the value every folder WITHOUT one
        // starts from, which is the case Q20 named.
        // v1.0.0-rc (queue item 33, OWNER RULING 2.4a): ONE clamped value seeds all THREE places
        // the launch default now lives — the live property (what you are reading in), the
        // Settings seg's highlight (`info-view-default`, the PREFERENCE), and `info_view_pref`
        // (the cell `build_settings` persists). Seeding them from one local is what makes "the
        // file, the control and the floor agree at boot" true by construction rather than by
        // three call sites agreeing to clamp the same way.
        let info_view0 = settings.info_view.clamp(0, 2);
        app.set_info_view(info_view0);
        app.set_info_view_default(info_view0);
        info_view_pref.set(info_view0);
        // Copy-priority ranking (§33) — sanitized so a partial/corrupt file can't leave a hole/dup.
        copy_pref_model.set_vec(
            sanitize_copy_prefs(settings.copy_prefs.clone())
                .into_iter()
                .map(|p| CopyPrefRow {
                    mode: p.mode as i32,
                    label: copy_pref_label(p.mode).into(),
                    enabled: p.enabled,
                })
                .collect::<Vec<_>>(),
        );
        app.set_dev_hud(settings.dev_hud);
        app.set_diagnostic_logging(settings.diagnostic_logging);
        apply_reader_settings(&settings);
        app.set_faster_raw_preview(settings.faster_raw_preview);
        app.set_faster_progressive_thumbnails(settings.faster_progressive_thumbnails);
        apply_library_settings(&app, &settings);
        app.set_language_options(slint::ModelRc::new(slint::VecModel::from(
            i18n::app_picker_options().into_iter().map(slint::SharedString::from).collect::<Vec<_>>(),
        )));
        app.set_language_sel(i18n::app_picker_index(&settings.language));
        app.global::<Theme>().set_fit_text(settings.fit_text_widths);
        // The bare Custom chip's row follows the same gate as a loaded profile's (the restore below
        // re-decides it when a profile loads); English with the toggle off is false, as before.
        app.set_custom_gamut_long(support::custom_gamut_label_is_long(i18n::tr("Custom…"), settings.fit_text_widths));
        app.set_distinct_raw_icons(settings.distinct_raw_icons);
        app.set_auto_orient(settings.auto_orient); // v0.8.0: mirror the persisted flag into the toggle
        // (Theme.opaque is a constant `true` since W2/v0.3.57 — the glass mode is retired.)
        app.set_info_open(settings.info_open);
        // v0.8.97: the develop panel's own open flag + the floating-panels LAUNCH PREFERENCE, both
        // straight off the persisted settings (already clamped/migrated by load_settings). The live
        // open flags can legitimately disagree with the preference — that is the LEGACY pair
        // (info hidden, develop visible) a pre-v0.8.97 file loads into, and it survives here
        // verbatim. The first genuine folder open then resolves both panels (apply_panels_open).
        app.set_raw_open(settings.raw_open);
        app.set_panels_default(settings.panels_default);
        // v0.8.92 (L25): a migrated old-schema "hidden" (the user's pressed-i state under the old
        // model) boots as the MINIMIZED "i" stub — the visible re-entry point. Runs BEFORE the
        // per-folder panel-min restore below, so a folder's own remembered state still wins
        // (restore precedence unchanged); folders with no memory keep this migrated stub —
        // v0.8.97: and `migrate_panels_default` reads this same signal, so the launch preference
        // derived for such a file is Minimised, i.e. it agrees with the stub instead of expanding it.
        if settings.info_min_boot {
            app.set_info_min(true);
        }
        support::apply_preview_settings(&app, &settings);
        // §43: benchmark source + target MP (drives the synthetic bench tiers) + always-sharp policy.
        app.set_bench_use_synthetic(settings.bench_use_synthetic);
        let mp = settings.bench_target_mp.clamp(BENCH_MP_MIN, BENCH_MP_MAX);
        app.set_bench_target_mp(mp);
        app.set_bench_target_mp_text(slint::format!("{mp}"));
        app.set_zoom_always_sharp(settings.zoom_always_sharp);
        // v0.8.123 (I3, owner-ruled 07-28): the §43 mode's slow-format caveat, from its ONE
        // producer — the speed panel's "Always sharp" hover text joins it after EVERY arm, because
        // the rates they quote are built from a full-res benchmark figure that a HEIC lane cannot reach.
        app.set_zoom_sharp_slow_note(support::zoom_sharp_slow_note().into());
        // Adaptive hi-res toggle + manual resolution limit (used only when the toggle is off).
        app.set_roi_hi_res(settings.roi_hi_res);
        let rl = settings.res_limit.clamp(RES_LIMIT_MIN as i32, RES_LIMIT_MAX as i32);
        app.set_res_limit(rl);
        app.set_res_limit_text(slint::format!("{rl}"));
        detail_dim_atomic.store(
            if settings.roi_hi_res { detail_cap.get() } else { rl as u32 },
            Ordering::Relaxed,
        );
        // ── v0.8.172 (G3): THE ONE-DECODE LINE, EMITTED WHERE ITS OWN NUMBER IS FINALLY TRUE ─────
        //
        // One line above is where the full-res target stops being the card's derived cap and becomes
        // what this install actually asked for. The line states the arm, names its lever, and answers
        // the SIZE half of the gate with this box's two numbers — and answering it before this store
        // is answering it with a number no decode will ever use (see the note at the pool spawn).
        // Everything else about it is v0.8.170's: printed ALWAYS, and printed before the hardware
        // probe has answered on purpose, because it is a statement about the ROUTING (fixed for the
        // session) rather than about the lane (not).
        log_event(&support::heic_one_decode_line(
            support::heic_one_decode(),
            detail_dim_atomic.load(Ordering::Relaxed),
            adapt_max,
        ));
        // colour-managed display target (the detail + ROI workers read this atomic per-decode).
        // Use the same settings mapping as manual picks, including the sRGB fallback.
        let mut og = Gamut::from_i32(settings.output_gamut).to_i32();
        // Restore a persisted custom output profile REGARDLESS of the startup gamut (review fix,
        // v0.6.0): the saved path must survive sessions spent on a named gamut — restoring it only
        // when og == 4 left the app property "", and the NEXT settings save (which reads the property
        // back unconditionally) then wiped the saved path from disk. On success the Custom chip is
        // re-armed (label + path) even while another gamut is active. A FAILED load (file gone /
        // no longer a matrix/TRC display profile) keeps the saved path (`custom_icc_boot_apply`).
        // A saved Custom selection falls back to sRGB for this session. A saved named gamut stays
        // active. The next launch or a re-pick tries loading the profile again.
        if !settings.custom_icc_path.is_empty() {
            app.set_custom_icc_description(settings.custom_icc_description.as_str().into());
            match install_custom_icc(std::path::Path::new(&settings.custom_icc_path), &settings.custom_icc_description, &display_colour.display_live) {
                Ok(label) => {
                    let chip = support::custom_chip_label(&label);
                    // v0.8.76: same full-row gate as arm_custom_icc (the boot-restore arm).
                    app.set_custom_gamut_long(support::custom_gamut_label_is_long(&chip, fit_text(&app)));
                    app.set_custom_gamut_label(chip.into());
                    app.set_custom_icc_path(settings.custom_icc_path.as_str().into());
                }
                // The mirror can point to yesterday's generated file. First resolve asks
                // this display for its current one before showing any failure.
                #[cfg(windows)]
                Err(_) if og == 4 && !settings.custom_icc_description.is_empty() && support::colour_startup().tick => {
                    app.set_custom_icc_path(settings.custom_icc_path.as_str().into());
                    app.set_custom_icc_hold_gamut(4);
                    og = 0;
                }
                Err(_) => {
                    // v0.8.100 (A4 / design-sweep O31): KEEP the remembered path — a transient
                    // unavailability (unmounted volume, mid-recalibration rewrite) must not become a
                    // permanent loss, exactly as the window-geometry restore keeps an unusable rect.
                    // The session falls back to sRGB and SAYS SO, once, in the events centre; the
                    // colour card carries the same sentence for as long as the state lasts. Retry is
                    // the next launch or a re-pick — deliberately no background retry loop.
                    // v0.8.104 (Round-A C8): the whole arm is `custom_icc_boot_apply`, so the rig
                    // test drives THIS code instead of restating it.
                    let (session, warn) =
                        custom_icc_boot_apply(&app, og, &settings.custom_icc_path, "");
                    log_event(&format!(
                        "custom output profile unavailable ({}) — keeping the saved path, session falls back to {}",
                        settings.custom_icc_path,
                        Gamut::from_i32(session).label()
                    ));
                    og = session;
                    // v0.8.104 (Round-A C12): the toast carries a real route — "Open Settings" — so
                    // the recovery is VISIBLE on the one surface every affected user sees, instead of
                    // being described by a "below" that does not exist there.
                    notif_pending
                        .borrow_mut()
                        .push(NotifEntry::warn(warn, Instant::now()).with_open_settings());
                }
            }
        } else if og == 4 {
            og = 0; // a stale Custom selection with no saved path → sRGB
        }
        output_gamut.store(og as u32, Ordering::Relaxed);
        app.set_output_gamut(og);
        // v0.8.107: adopt the persisted per-display map. Only LOADED here — the active display
        // cannot be known yet (winit enumerates ZERO monitors before the window is shown), so the
        // first POST-SHOW resolution is what migrates the legacy scalars into it and installs
        // whatever this display's entry says.
        *display_colors.borrow_mut() = settings.display_colors.clone();
        // v0.8.108 (audit A1): …and the persisted ONE-SHOT marker beside it. A pre-v0.8.107 file has
        // neither, which is the only state that still owes a migration.
        display_migrated.set(settings.display_colors_migrated);
        // v0.8.48: colour-manage the UI CHROME for the restored gamut/profile — must run AFTER the
        // ICC re-install above (the Custom transform needs the installed profile) and it does run
        // BEFORE the window shows (app.run() is far below), so the first frame is already managed.
        apply_theme_transform(&app);
        sync_device_scale(&app); // A2: the line icons' scale (again on every tick, for a move to another display)
        // web-export / watermark: restore last-used settings + saved presets.
        app.set_wm_type(settings.wm_type.clamp(0, 2));
        app.set_wm_text(settings.wm_text.as_str().into());
        app.set_wm_text_color(settings.wm_text_color.clamp(0, 2));
        app.set_wm_font(settings.wm_font.as_str().into());
        app.set_wm_opacity_tier(settings.wm_opacity_tier.clamp(0, 3));
        // Phase B custom overrides (0 = tier-driven; clamped to each control's valid range).
        app.set_wm_opacity_pct(if settings.wm_opacity_pct > 0 { settings.wm_opacity_pct.clamp(10, 100) } else { 0 });
        app.set_wm_size_pct(if settings.wm_size_pct > 0 { settings.wm_size_pct.clamp(5, 60) } else { 0 });
        app.set_out_quality_custom(if settings.out_quality_custom > 0 { settings.out_quality_custom.clamp(50, 100) } else { 0 });
        app.set_wm_size_tier(settings.wm_size_tier.clamp(0, 3));
        app.set_wm_pos_x(settings.wm_pos_x.clamp(0.0, 1.0));
        app.set_wm_pos_y(settings.wm_pos_y.clamp(0.0, 1.0));
        app.set_out_long(settings.out_long.clamp(320, 100000)); // 100000 = Full-res stop (no downscale)
        app.set_out_quality_tier(settings.out_quality_tier.clamp(0, 3));
        // v1.0.0-rc EXPORT FORMAT (F3): no clamp needed — `index()` can only answer 0 or 1, and the
        // enum's own `from_index` already absorbed anything a hand-edited file could hold.
        app.set_out_format(settings.out_format.index());
        // …and compose the OUTPUT section's two captions ONCE, at boot, so the first open of the
        // export sheet in a launch paints them rather than waiting for the tick (§R-A A-Y ii).
        export_editor::publish_out_captions(
            &app,
            settings.out_format,
            settings.out_quality_tier.clamp(0, 3),
            app.get_out_quality_custom(),
        );
        app.set_wm_append_preset_name(settings.web_name_suffix); // v0.8.187 (W1 i)
        // v0.8.11 (F3 / #16): resume-position cap (load_settings already clamped + migration-trimmed
        // last_viewed; clamp again defensively so the UI array-index / eff_resume_cap stay in range).
        app.set_resume_cap_tier(settings.resume_cap_tier.clamp(0, 2));
        app.set_resume_cap_custom(if settings.resume_cap_custom > 0 { settings.resume_cap_custom.clamp(1, 500) } else { 0 });
        // v0.8.49: the sort-memory cap seeds like the resume cap; the ACTIVE method/direction reflect
        // the boot folder's resolved sort (or the global last-used spec on an empty launch).
        app.set_sort_cap_tier(settings.sort_cap_tier.clamp(0, 2));
        app.set_sort_cap_custom(if settings.sort_cap_custom > 0 { settings.sort_cap_custom.clamp(1, 500) } else { 0 });
        app.set_sort_method(SortMethod::Name.as_i32());
        app.set_sort_desc(false);
        // v0.8.27: filmstrip drag-up compare cone (load_settings already clamped; defensive again
        // so the ui.rs bindings + film_drag_classify can't see an out-of-range value).
        app.set_film_cone_deg(settings.film_drag_cone_deg.clamp(5, 45));
        // v0.8.135 (W2c): the strip's thumb fraction, published ONCE from the constant the Rust
        // receiver divides by. The hover site's "no lift in the gaps" and the click's "a gap is
        // empty space" are then the same number by construction, not by two literals agreeing.
        app.set_film_thumb_frac(support::FILM_THUMB_FRAC);
        // v0.8.33 (M8): immersive reveal linger (load_settings already clamped; defensive again so
        // the ui.rs binding + step_immersive_reveal can't see an out-of-range value).
        app.set_reveal_linger_sec(settings.reveal_linger_sec.clamp(1, 10));
        // v0.8.43: seed the DEVELOPER GPU-backend card. The Seg index reflects the persisted pin; the
        // status lines show the LAST-known backend/adapter + timing table until the RenderingSetup notifier
        // refreshes them with this boot's live selection (within the first frame).
        app.set_gpu_backend_sel(override_to_sel(&settings.gpu_backend_override));
        app.set_gpu_cur_backend(settings.gpu_backend.as_str().into());
        app.set_gpu_cur_adapter(settings.gpu_adapter.as_str().into());
        app.set_gpu_timings(settings.gpu_backend_timings.as_str().into());
        export_editor.restore_settings(&app, &settings);
        // RAW development is session-only. New launches start on the finished image
        // (or embedded Preview for RAW-only shots), regardless of legacy settings JSON.
        debug_assert!(!raw_mode.load(Ordering::Relaxed));
        app.set_raw_mode(false);
        log_event("RAW view startup: JPG/Preview (session default)");
        // v0.9.9 (P6): accel_avail (not nvjpeg_avail) — so the persisted toggle is restored on Mac too
        // (where the accel slot is Image I/O). Windows: accel_avail == nvjpeg_avail, so bit-identical.
        // 1.0.15 (RC1 audit #1): the saved choice is restored whether or not the accelerator is
        // available this launch, so the next save writes it back unchanged; only the runtime flag
        // waits for availability (`support::accel_boot_state`).
        let (accel_choice, accel_effective, accel_migrated_now) = support::accel_boot_state(
            settings.use_nvjpeg,
            settings.accel_migrated,
            cfg!(target_os = "macos"),
            accel_avail,
        );
        nvjpeg_choice.store(accel_choice, Ordering::Relaxed);
        if accel_avail {
            // v0.9.10 (Mac fix 2): a pre-v0.9.9 macOS build persisted `use_nvjpeg=false` unconditionally
            // while the value was STRUCTURALLY false (never user-chosen), and v0.9.9's restore honored that
            // stale false — the tester booted to `engine=cpu`. resolve_accel_migration repairs it ONCE on
            // macOS (force ON + stamp `accel_migrated`), then the user's choice round-trips. On Windows
            // is_macos=false → the persisted toggle passes through unchanged (bit-identical to v0.9.9).
            let (accel_on, migrated) = (accel_effective, accel_migrated_now);
            use_nvjpeg.store(accel_on, Ordering::Relaxed);
            app.set_use_nvjpeg(accel_on);
            app.set_accel_migrated(migrated); // persisted by build_settings so the one-shot happens once
            // v0.9.10 (Mac fix 2): the boot line `full-res decode path: … (accel toggle default on)` prints
            // BEFORE this restore, so it can't report the EFFECTIVE state. Log the resolved truth here (Mac
            // arm only — Windows boot lines stay byte-identical).
            #[cfg(target_os = "macos")]
            log_event(&format!(
                "accel toggle effective: {} (persisted {}, migrated {})",
                if accel_on { "on" } else { "off" },
                settings.use_nvjpeg,
                migrated
            ));
        }
        // B4: restore the saved bench block (schema-gated; a pre-B4 save is discarded so the user
        // re-benches once for honest sustained numbers). v0.8.82: extracted to support so the
        // provenance round-trip (build_settings → serde → restore) is unit-testable; the body —
        // incl. the tier-label rebuild from the persisted bench_w against the CURRENT screen —
        // moved verbatim, plus the new bench_synthetic/bench_synth_mp provenance restore.
        support::restore_bench_ui(&app, &settings, screen_long());

        let snap = shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // Review data, rotations, per-folder panels and resume are restored by
        // apply_scan for argv as well as later opens. No disk read in this block.
        // Seed the empty-boot recorder after preference migration; otherwise its first
        // tick can mistake a migrated panel state for an edit to the remembered folder.
        photo_details::reseed_panel_min_seen_at_boot(&app, &panel_min_seen, false);
        // seed the dedup snapshots so the first periodic tick doesn't rewrite unchanged files
        let s0 = build_settings(
            &app,
            nvjpeg_choice.load(Ordering::Relaxed), // 1.0.15: the choice, not the runtime flag
            auto_orient.load(Ordering::Relaxed),
            &keymap.borrow(),
            &cur_dir.borrow(),
            &export_image_path.borrow(),
            &export_presets.borrow(),
            &viewed_lru.borrow(),
            &sort_last_used.borrow(), // v0.8.49
            &sort_lru.borrow(),
            &panel_lru.borrow(), // v0.8.89
            &display_colors.borrow(), // v0.8.107
            display_migrated.get(), // v0.8.108
            info_view_pref.get(), // v1.0.0-rc (item 33): the FLOOR, seeded above from the file
        );
        *last_settings_json.borrow_mut() = serde_json::to_string_pretty(&s0).unwrap_or_default();
        // v0.8.76: first-primary-launch nudge. The seed above just baselined the periodic dedup at
        // the live state (which now includes onboarding_shown=true, the persist-at-show latch), so
        // the ~1 s periodic save would treat it as UNCHANGED and never write it — persist it NOW.
        // The exit flush also writes it, but a hard kill (power loss / forced restart) must not
        // resurrect the welcome. One extra write, on the one launch that shows the panel.
        // v0.9.20: extend the same nudge to the Mac assoc popup's persist-at-show latch — the seed
        // above already reflects assoc_prompt_shown=true when the popup armed/opened this boot, so
        // the periodic save would likewise see "unchanged" and never write it.
        // v0.8.92 (L25): the info-panel migration rides the SAME nudge — s0 (built from the live,
        // already-migrated properties) carries info_open=true + the new-schema marker; persisting
        // NOW means even a hard kill can't leave the file marker-less. (Marker-less re-migration
        // would be outcome-idempotent anyway — this just makes the disk state honest immediately.)
        // v0.8.97: and so does the floating-panels launch-preference migration, which needs it more
        // than its predecessor did — s0 already carries the derived `panels_default` + its marker,
        // so without this the dedup would keep BOTH in memory only and the next launch would
        // re-derive, overwriting a preference the user might have changed in between.
        // 2026-10-26 (round 2a): …and the guide's return after a feature update, and the mode
        // migration, for the same reasons (the guide must not return twice; the migrated mode and its
        // marker go to disk on the launch that earned them).
        if onboarding_latch_now
            || assoc_latch_now
            || settings.info_min_boot
            || settings.panels_migrated_boot
            || guide_updating
            || settings.modes_migrated_boot
        {
            save_settings(&s0);
        }
        *folders.row().baseline.borrow_mut() = {
            let mut m = support::selection_map_of(folders.row().folder, &snap, &identity::ListFolders::One(folders.row().folder), &review.ratings(), &review.marks());
            merge_selection_extra(&mut m, &folders.row().leftovers.borrow()); // N8: baseline matches what flushes write
            selection_dirty_json(&m, &rot.rotations_snapshot(), &folders.row().attrs.borrow()).into() // v0.8.0: rotations ride the diff; v0.8.49: attrs too
        };
    }

    about::wire_card(&app, about::open_external);
    let (_nav_allowed, _refuse_nav) = comparison.bind_navigation(&app, &toast_counts_unread, &toast_left);


    inspection::wire(&app, &pan_at_press, &last_input, &shown_dims, &roi, &meta,
        &photo_details.workers.dims_req_tx, &generation, &current, &rot);

    browse_limits::wire_fps(&app);
    browse_limits::wire_mode(&app, &browse_limits, &toast_counts_unread, &toast_left);
    navigation.attach_prime_jump(&app, &current, &cur_atomic, &fast, &shots, &comparison);
    navigation.attach_show_or_say(&app, navigation::FeedbackInputs {
        current: &current, comparison: &comparison, filmstrip: &filmstrip, shots: &shots,
        toast_counts_unread: &toast_counts_unread, toast_left: &toast_left,
        notif_pending: &notif_pending, folder_memory: &folder_memory,
    });



    // ── v0.8.0 manual display rotation ───────────────────────────────────────────────────────
    // v0.8.0 S2: the close reminder is DERIVED (review §4.3/§5 — the old `rot_new_since_close` counter
    // never reset on folder swap and counted keypresses, so it was deleted). The row's `rot_acked` = the rotations
    // snapshot the user last APPLIED or acknowledged (via "Close anyway"); the reminder fires only when
    // there are in-folder rotations AND the live snapshot differs from it. Apply / Close-anyway re-baseline.
    // v0.9.4 (§66/P4a): `rot_acked` + the worker→tick apply hand-off `apply_slot` moved INTO `RotState`; the ack has since
    // moved on into the folder's row (`rot.row().rot_acked`), with the turns by name
    // (rot.row().rot_acked / rot.apply_slot) so a folder swap clears both by construction via rot.on_folder_swap.
    // Evict a shot's rotation-baked caches (fast VRAM + detail + ROI tiles/region + RAM thumb),
    // reset present/backdrop so it re-shows at the new orientation, and drop its cached EXIF rows so
    // the oriented-dims panel re-requests (item b). The fast tier re-uploads FromRam (decode-free);
    // the detail tier re-decodes (~100 ms) via the normal want paths. Shared by manual rotate,
    // undo/redo and discard.
    let library = library_bridge::State::new(&app, &upload_job_tx, &output_gamut, &film, &auto_orient);
    let roll = library.roll.clone();
    library.wire_early(&app, &last_input);
    rotation.bind_invalidation(rotation_controls::InvalidationInputs {
        roll: &roll, shots: &shots, rot: &rot, fast: &fast, detail: &detail, roi: &roi,
        film: &film, shown: &shown, glass: &glass, meta: &meta,
    });

    browse_limits::wire_benchmarks(
        &app, &browse_limits, &shots, &bench_tx, &posture_done_tx, &use_nvjpeg,
        &async_blur, &upload_job_tx, &detail_cap, &detail_budget, nworkers, cores, nvjpeg_avail,
    );



    // Custom output gamut (#76): load a monitor/display ICC — the OS-assigned profile for this display
    // (auto-detect) or a file the user picks — parse its matrix/TRC, install it, and switch to the
    // Custom gamut. `invoke_set_output_gamut(4)` reuses the handler above (drops the old-gamut caches +
    // re-decodes). A non-matrix profile (LUT/cLUT/CMYK) or unreadable file → a toast, gamut unchanged.
    let folder_picker = folder_opening::Picker::new();



    let file_associations = file_associations::State::new(&app);


    window_chrome::wire_transition_observers(&app, &chrome);

    chrome.bind_escape();


    let library_opening = Rc::new(RefCell::new(library_open::OpenSession::new(Arc::new(|| {
        let _ = slint::invoke_from_event_loop(|| {});
    }))));
    {
        let (scan_id, scan_done, early_scan, resolved_open) = (scan_id.clone(), scan_done.clone(), early_scan.clone(), resolved_open.clone());
        roll.borrow().wire_panel_open(&mut library_opening.borrow_mut(), Rc::new(move || {
            support::begin_explicit_scan(&scan_id, &scan_done);
            *early_scan.lock().unwrap_or_else(|e|e.into_inner()) = None;
            *resolved_open.lock().unwrap_or_else(|e|e.into_inner()) = None;
        }));
    }
    {
        let last_film_key = last_film_key.clone();
        let (window, shots, current) = (app.as_weak(), shots.clone(), current.clone());
        library_opening.borrow_mut().on_source_revised(Rc::new(move |opening| {
            if let Some(app) = window.upgrade() {
                let id = shots.lock().unwrap_or_else(|e| e.into_inner()).index().id_at(*current.borrow());
                app.set_list_counter(opening.counter(id));
            }
            // The first slot is the strip's base. Its sentinel forces the next rebuild.
            last_film_key.borrow_mut().0 = i64::MIN;
        }));
    }
    library_open::bind(&library_opening);
    let flush_old = folder_opening::outgoing_flush(&app, &shots, &review, &folders, &rot, &undo_stack, &generation);

    // The window keeps the saving sessions alive even when the roll is parked.
    library_persistence::track_photo_turns(&rot);
    let _library_saving = library_persistence::bind(sel_gen.clone(), folders.clone(), shots.clone(),
        review.clone(), flush_old.clone());
    let xmp_window = app.as_weak();
    _library_saving.borrow_mut().sync_ratings(
        move || xmp_window.upgrade().is_some_and(|window| window.get_xmp_sync()),
        support::enqueue_library_ratings,
    );
    // v0.8.178 (W4): the finished UPLOADS `step_upload_drain`'s bound is holding back, in arrival
    // order. Held with their in-flight marks intact, never dropped, and taken first by the very next
    // drain (see `render_upload::step_upload_drain`'s own params).
    //
    // v0.8.178 (W4 tail): the folder-opening actions take a clone so the landing can drop
    // parked uploads where the tiers' in-flight marks are cleared. The receipt follows a compatible selected upload.
    let parked_done: Rc<RefCell<Vec<support::UploadDone>>> = Rc::new(RefCell::new(Vec::new()));

    let folder_actions = folder_opening::Actions::new(
        &app, &folder_memory, &folder_scans, &folder_reread, flush_old,
        folder_opening::Startup {
            scrub_dim: &scrub_dim_atomic, detail_epoch: &det_epoch,
            detail_dim: &detail_dim_atomic, output: &output_gamut, raw: &raw_mode,
            shots: &shots,
            folders: &folders,
            current: &current,
            len_atomic: &len_atomic,
            cur_atomic: &cur_atomic,
            undo_stack: &undo_stack,
            file_history: &file_history,
            file_queue: &file_queue,
            sel_status_slot: &sel_status_slot,
            act_seq: &act_seq,
            applying_rotations: &applying_rotations,
            rot: &rot,
            review: &review,
            fast: &fast,
            l2: &l2,
            detail: &detail,
            parked_done: &parked_done,
            meta: &meta,
            roi: &roi,
            film: &film,
            cloud_retry: &cloud_retry,
            navigation: &navigation,
            comparison: &comparison,
            photo_details: &photo_details,
            selection: &selection,
            notices: &notices,
            delete_recover: &delete_recover,
            library_opening: &library_opening,
            roll: &roll,
        },
    );
    let begin_reload = folder_actions.begin_reload.clone(); // used by native input and explicit startup opens

    window_chrome::wire_ime(&app);
    let (tick, frame_control) = frame_control::State::new();
    #[cfg(target_os = "macos")]
    roll_volumes::observe_workspace();
    let pinned = pinned_folders::screen::State::new(pinned_folders::Store::profile());

    frame_control::wire(
        &app, &frame_control, &begin_reload, &display_move_at,
        // The window back in front: the closed Folders panel's kept names go (another program may have changed folders).
        { let notify = pinned.activation_notifier(); move || { folders_panel::forget_kept(); notify() } },
        #[cfg(target_os = "macos")] &folder_grid.stage_cursor,
    );

    let folder_opening = folder_opening::State::new(
        folder_memory, folder_scans, folder_picker, folder_reread, folder_actions, library_opening.clone(),
    );
    let shared = Shared::new(window_state::WindowState {
        pinned: Rc::new(RefCell::new(pinned)),
        folder_facts: folder_facts::FolderFacts::new(output_gamut.clone(), auto_orient.clone()),
        photos: window_state::Photos {
            shots: shots.clone(), folders: folders.clone(), current: current.clone(), len: len_atomic.clone(),
            review: review.clone(), rot: rot.clone(), meta: meta.clone(), auto_orient: auto_orient.clone(),
        },
        thumbnails: window_state::Thumbnails {
            fast: fast.clone(), fast_gen: fast_gen.clone(), film: film.clone(), thumb_gen: thumb_gen.clone(),
            #[cfg(target_os = "macos")]
            request: thumb_notify_tx.clone().unwrap_or_else(|| thumb_req_tx.clone()),
            #[cfg(not(target_os = "macos"))]
            request: thumb_req_tx.clone(),
        },
        review_selection: selection,
        about,
        clipboard,
        filmstrip,
        folder_grid,
        keyboard,
        photo_marks,
        window_chrome: chrome,
        comparison,
        file_associations,
        photo_details,
        display_colour,
        export_editor,
        transfers: transfers::State {
            result: sel_status_slot.clone(),
            busy: sel_busy.clone(),
            cancel: op_cancel.clone(),
            progress: export_progress.clone(),
            queue: file_queue.clone(),
            file_history: file_history.clone(),
            undo_stack: undo_stack.clone(),
            rim_targets: rim_targets.clone(),
            reload_req: reload_req.clone(),
            library_export: library_export::State::default(),
            library_files: library_file_ops::State::default(),
            local: transfers::Local::default(),
        },
        notices: notices.clone(),
        folder_opening,
        act_seq: act_seq.clone(),
        rotation,
        navigation,
        delete_recover,
        browse_limits,
        library,
        render: window_render::State::new(window_render::Cells {
            adapt_max,
            actual_vram,
            roi_base,
            fast_budget: fast_budget.clone(),
            detail_budget: detail_budget.clone(),
            prefetch_ahead: prefetch_ahead.clone(),
            prefetch_behind: prefetch_behind.clone(),
            detail_cap: detail_cap.clone(),
            roi_max: roi_max.clone(),
            roi_ss: roi_ss.clone(),
            vram_target: vram_target.clone(),
            last_oom: last_oom.clone(),
            shown: shown.clone(),
            shown_dims: shown_dims.clone(),
            shown_standin: shown_standin.clone(),
            l2: l2.clone(),
            detail: detail.clone(),
            roi: roi.clone(),
            gif_animated: gif_animated.clone(),
            roi_settle: roi_settle.clone(),
            last_view: last_view.clone(),
            gpu_store: gpu_store.clone(),
            upload_gpu_tx_slot: upload_gpu_tx_slot.clone(),
            cloud_retry: cloud_retry.clone(),
            parked_done: parked_done.clone(),
            raw_mode: raw_mode.clone(),
            det_epoch: det_epoch.clone(),
            det_busy: det_busy.clone(),
            det_cpu: det_cpu.clone(),
            detail_dim_atomic: detail_dim_atomic.clone(),
            scrub_dim_atomic: scrub_dim_atomic.clone(),
            fast_super: fast_super.clone(),
            async_blur: async_blur.clone(),
            frost_thumb: frost_thumb.clone(),
            ram_l2: ram_l2.clone(),
            detail_sched: detail_sched.clone(),
            upload_zoom_sharp: upload_zoom_sharp.clone(),
            roi_busy: roi_busy.clone(),
            roi_decode_ms: roi_decode_ms.clone(),
            vram_oom: vram_oom.clone(),
            gpu_lost: gpu_lost.clone(),
            stage_release: stage_release.clone(),
            stage_resident: stage_resident.clone(),
            stage_kept: stage_kept.clone(),
            upload_degraded: upload_degraded.clone(),
            upload_focus: upload_focus.clone(),
            use_nvjpeg: use_nvjpeg.clone(),
            nvjpeg_choice: nvjpeg_choice.clone(),
            det_awaited: det_awaited.clone(),
            detail_ahead_atomic: detail_ahead_atomic.clone(),
            upload_job_tx: upload_job_tx.clone(),
            req_tx: req_tx.clone(),
            roi_req_tx: roi_req_tx.clone(),
            photo_count: photo_count.clone(),
            last_detail_ms: last_detail_ms.clone(),
            last_detail_gpu: last_detail_gpu.clone(),
        }),
        glass,
        settings_quit,
        frame_control,
        confirm_dialog,
    });
    window_chrome::wire(&app, &shared);
    about::wire(&app, &shared);
    window_render::wire(&app, &shared);
    navigation::wire(&app, &shared);
    rotation_controls::wire(&app, &shared);
    photo_marks::wire(&app, &shared);
    clipboard::wire(&app, &shared);
    transfers::wire(&app, &shared);
    library_export::wire(&app, &shared);
    library_file_ops::wire(&app, &shared);
    filmstrip::wire(&app, &shared);
    display_colour::wire(&app, &shared);
    file_associations::wire(&app, &shared);
    keyboard::wire(&app, &shared);
    photo_details::wire(&app, &shared);
    folder_opening::wire(&app, &shared);
    folder_grid::wire(&app, &shared);
    review_selection::wire(&app, &shared);
    delete_recover::wire(&app, &shared);
    comparison::wire(&app, &shared);
    operation_notices::wire(&app, &shared);
    export_editor::wire(&app, &shared);
    settings_quit::wire(&app, &shared);
    confirm_dialog::wire(&app, &shared);
    shared.rotation.bind_apply_completion(&app, &shared);
    library_bridge::wire_title(&app, &shared);
    sort_overview::wire(&app, &shared); // the pointer on the Sort menu's folder overview
    browse_limits::wire_custom_fields(&app);
    let glass_t = window_glass::wire(
        &app, &shared, shared.frame_control.judge_input_at.clone(),
    );
    let glass_renderer = window_glass::RendererBridge::capture(&shared);
    library_bridge::wire(&app, &shared);
    let roll_n = roll.clone();
    // ── capture Slint's wgpu device + count real renders ──
    let gpu_n = shared.render.cells.gpu_store.clone();
    let oom_n = shared.render.cells.vram_oom.clone();
    let gpu_lost_n = shared.render.cells.gpu_lost.clone(); // M1 (v0.8.73): device-loss latch, into the RenderingSetup notifier
    let upload_gpu_tx_n = shared.render.cells.upload_gpu_tx_slot.clone();
    // v0.8.39: hand the RenderingSetup notifier the memo-write policy so it can name the SELECTED adapter
    // (ITEM 2) and, on an organic boot, persist the winning backend. v0.8.41: the memo itself is the global
    // live source (set_gpu_memo / gpu_memo_snapshot), no longer a captured holder.
    let memo_write_n = memo_write;
    #[cfg(windows)]
    let aw_dwm = app.as_weak();
    let aw_frame = app.as_weak();
    // v0.8.43: push this boot's SELECTED backend + adapter + the last timing table into the DEVELOPER card.
    let aw_gpu = app.as_weak();
    // v0.8.29 boot instrumentation carried into the notifier: `setup_at` stamps RenderingSetup, and the
    // first BeforeRendering after it logs a ONE-SHOT that brackets the renderer's shader-compile cost (the
    // lead internal suspect for the slow launch). Cells give the FnMut closure interior mutability.
    let boot_t_frame = boot_t;
    let pre_main_ms_frame = pre_main_ms;
    let setup_at: std::cell::Cell<Option<std::time::Instant>> = std::cell::Cell::new(None);
    let first_frame_logged: std::cell::Cell<bool> = std::cell::Cell::new(false);
    let first_photo_logged = Cell::new(false);
    let film_frames = film.clone();
    // v0.8.46 (Item 2): feed the UI the live DPI scale (win-sf) — the modal dialogs snap their
    // centred panels onto integer device pixels with it (ui.rs, the SolidPanel snap bindings).
    // Change-gated so the steady-state per-frame cost is one f32 compare; re-fires on monitor
    // moves / DPI changes (scale_factor is re-read every BeforeRendering).
    let last_win_sf: std::cell::Cell<f32> = std::cell::Cell::new(0.0);
    // v0.8.150 (J2): the present-frame counter's notifier handle (see its declaration above).
    let present_frames_n = present_frames.clone();
    // ── THE PRESENT-TO-PRESENT FRAME TIMER (`FALCON_FRAME_PROF=1`) ────────────────────────────────
    // J2 counts the frames; this times them. `frame_prof_armed()` is a `OnceLock<bool>` read once
    // per process. The Cell holds this frame's BeforeRendering instant, for the draw span closed at
    // AfterRendering (the recorder for late pictures reads that span too, `late_frames::render_end`); the
    // gap between two pictures is taken where they are presented (`late_frames::presented`).
    // NOTHING IS LOGGED IN THE NOTIFIER: the fold is two relaxed atomics into a histogram
    // (`support::note_frame_gap` / `note_frame_draw`) and the LINE is emitted by `step_perf_log` on
    // the ordinary ~1.5 s cadence. A log_event on a per-frame path would be the instrument becoming
    // the bug.
    let frame_prof_on = support::frame_prof_armed();
    let this_before: std::cell::Cell<Option<std::time::Instant>> = std::cell::Cell::new(None);
    // 2026-10-25 (graphics-memory sharing, round 1): Falcon's own and the whole card's memory use,
    // sampled from the moment the rendering device exists (`gpu_memory`). The tick reads the clone.
    let gpu_memory = gpu_memory::GpuMemory::default();
    let gpu_memory_setup = gpu_memory.clone();
    glass_renderer.observe_present(&app, boot_t, pre_main_ms);
    #[cfg(windows)]
    let report_shader_package = Cell::new(support::diagnostic_logging_enabled());
    // LAG4 (1 December 2026): from here to the end of `main`, this thread has a place for what is made ahead of a first
    // use (`first_use`); dropped here in ordinary code, never in the thread's teardown.
    let _first_use = first_use::install();
    window_render::install_notifier(&app, &shared, window_render::NotifierCaptures {
        glass_renderer,
        roll_n,
        gpu_n,
        oom_n,
        gpu_lost_n,
        upload_gpu_tx_n,
        memo_write_n,
        #[cfg(windows)]
        aw_dwm,
        aw_frame,
        aw_gpu,
        boot_t_frame,
        pre_main_ms_frame,
        setup_at,
        first_frame_logged,
        first_photo_logged,
        film_frames,
        last_win_sf,
        present_frames_n,
        frame_prof_on,
        this_before,
        gpu_memory_setup,
        #[cfg(windows)]
        report_shader_package,
        dbg_chrome_armed: shared.window_chrome.dbg_chrome_armed,
    })?;

    // film + EXIF models
    app.set_film(film_model.clone().into());
    app.set_exif_rows(exif_model.clone().into()); // (declared up with the meta caches — apply_scan blanks it)
    app.set_sel_rows(shared.review_selection.rows.model.clone().into());
    app.set_grid_items(shared.folder_grid.grid_model.clone().into());

    // ── UI tick (~60 Hz) ──
    // Keep the startup sender alive alongside the timer's clone, as with the other workers.
    let (gif, _gif_startup_sender) = window_render::start_gif();

    let (roll_shutdown, settings_shutdown) = frame_control::start(&app, &tick, shared, frame_control::Inputs {
        #[cfg(target_os = "macos")]
        begin_reload: &begin_reload,
        working_said: &working_said,
        cur_atomic: &cur_atomic,
        nvjpeg_ready: &nvjpeg_ready,
        fast_decodes: &fast_decodes,
        frost_misses: &frost_misses,
        present_frames: &present_frames,
        #[cfg(target_os = "macos")]
        mac_pool_gov: &mac_pool_gov,
        nworkers,
        costly_cap,
        posture_on,
        t0,
        bench_rx,
        posture_done_rx,
        thumb_res_rx,
        gpu_memory,
        upload_done_rx,
        rx,
        det_rx,
        roi_res_rx,
        roi_yuv_res_rx,
        dims_res_rx,
        gif,
    });

    // Initial window size in LOGICAL px, capped to ~88 % of the LOGICAL desktop so it fits any
    // monitor + DPI scale. Slint multiplies a LogicalSize by the scale factor to get physical px, so
    // we must cap against the LOGICAL desktop (physical ÷ scale): a 4K @150 % is 2560×1440 logical,
    // and 1440×900 logical → 2160×1350 physical, which fits — NOT 3840-sized. The user can maximize.
    {
        let (lw, lh) = screen_logical_size();
        let w = if lw > 100.0 { 1440.0_f32.min(lw * 0.88) } else { 1280.0 };
        let h = if lh > 100.0 { 900.0_f32.min(lh * 0.88) } else { 800.0 };
        log_event(&format!(
            "window: logical desktop {lw:.0}×{lh:.0} → initial {w:.0}×{h:.0} (logical px)"
        ));
        // v0.9.62 (B1.2): deliberately NOT recorded as a self-placement. This runs on the two boots
        // where latching our own default is the RIGHT answer — a fresh install (there is no saved
        // rect to protect, and this size becomes the remembered one) — or is superseded three
        // blocks below by the restore's own request. The one boot where it must not latch is the
        // DENIED restore, and that branch arms `arm_latch_suppress`, whose shared v0.8.66 semantics
        // this wave does not touch.
        app.window().set_size(slint::LogicalSize::new(w, h));
    }

    // v0.9.59 (S2 ruling 6 / findings §B): seed MAC_SCREEN from the PRE-SHOW NSScreen probe. Until
    // now nothing on macOS knew the screen before `app.run()` — the boot sizer, the restore and the
    // scrub/bench tiers all ran on constants until the 600 ms post-show probe landed. AppKit knew
    // all along.
    // ORDERING IS DELIBERATE AND LOAD-BEARING: this runs AFTER the boot sizer above, so the
    // fresh-install default stays 1280×800 this round (the 88 % rule is owner decision C4 — moving
    // this block one step earlier is exactly what would apply it, so do that only on that ruling).
    // The seed is PROVISIONAL: it names the MAIN screen, and the post-show winit probe (the window's
    // own monitor) overrides it — see `mac_screen_replaces`.
    #[cfg(target_os = "macos")]
    if let Some(s) = support::mac_screen_probe() {
        if set_mac_screen(s.full.0, s.full.1, s.scale as f32, false) {
            log_event(&format!(
                "screen probe (pre-show): MAC_SCREEN seeded {}x{} @{:.2} (provisional — the post-show window monitor wins)",
                s.full.0, s.full.1, s.scale
            ));
        }
    }

    // v0.8.65 (C3/H5): opt-in window-geometry restore — only when the Settings toggle is ON and the
    // saved rect still lands meaningfully on a live monitor (saved_rect_usable; an unplugged monitor
    // or unavailable enumeration falls back to the default placement above). Runs BEFORE app.run()
    // (the window isn't shown yet — no default-placement flash) and restores the NORMAL rect first,
    // then re-asserts maximized through the REAL want_max intent so the tick watchdog owns it (the
    // FALCON_DEBUG_MAXIMIZE contract). Never restores INTO fullscreen/immersive — only normal-state
    // rects are ever latched (see the winit hook).
    if boot.remember_geometry {
        if let Some(g) = boot.win_geom {
            let mons = restore_clamp_monitors(&app);
            // v0.9.21 (item 4): the platform-split decision (pure, unit-tested). Windows stays
            // strict (empty enumeration = deny). macOS can NEVER enumerate pre-show (winit's window
            // doesn't exist yet; no GetSystemMetrics analogue), which used to deny every restore —
            // now a rect passing the 200..=32768 sanity gate is TRUSTED (AppKit constrains
            // grossly-offscreen windows) and a POST-SHOW validation re-runs saved_rect_usable with
            // the real winit monitor list, re-placing to the default centered placement if it fails.
            let decision = support::restore_decision(
                cfg!(target_os = "macos"),
                &mons,
                g.x,
                g.y,
                g.w,
                g.h,
            );
            if decision != support::RestoreDecision::Deny {
                // ── v0.9.62 (B1.1/B1.2): THE RESTORE, AND WHAT IT EXPECTS BACK ────────────────
                // The rect is persisted in PHYSICAL px, and physical px are meaningless before a
                // window exists: Slint's pre-show resize converts with `scale_factor == 1.0`, so
                // v0.9.59's PhysicalSize reached AppKit as POINTS — 4x the panel on a 2.0 display,
                // clamped, and the clamp latched over the user's rect. v0.9.59 fixed the divisor by
                // ASKING NSScreen; the round-4 pair proved that source has an unfixable half (any
                // pre-show screen pick is the MAIN screen, which is the wrong one whenever the
                // window belongs to another, and winit divides a physical POSITION by mainScreen's
                // scale with no hook). The record now carries its OWN divisor (`g.scale`, stamped
                // at latch time), so BOTH halves go to AppKit in logical units and AppKit resolves
                // the screen itself. A legacy record (scale 0) keeps exactly the v0.9.59 path.
                // The expectation is recorded BEFORE the mutation, always (C8b).
                #[cfg(target_os = "macos")]
                {
                    // The expectation is recorded for BOTH branches and BEFORE either mutates.
                    support::expect_self_placement(
                        Some((g.x, g.y)),
                        Some((g.w, g.h)),
                        support::PlaceWhy::BootRestore,
                    );
                    let via = if g.scale > 0.0 {
                        let (lw, lh) = support::phys_to_logical_size(g.w, g.h, g.scale as f64);
                        // LOGICAL position too: a physical origin is divided by the MAIN screen's
                        // scale on the way through winit, which put the window on the wrong monitor
                        // whenever the two scales differed. This is the ORIGIN half of the same bug,
                        // and it is only fixable where a trustworthy divisor exists — here.
                        app.window().set_position(slint::LogicalPosition::new(
                            g.x as f32 / g.scale,
                            g.y as f32 / g.scale,
                        ));
                        app.window().set_size(slint::LogicalSize::new(lw, lh));
                        format!(
                            "{lw:.0}x{lh:.0} logical via its own recorded scale {:.2}",
                            g.scale
                        )
                    } else {
                        // LEGACY record (written before v0.9.62): no divisor of its own, so this is
                        // exactly the v0.9.59 path — probe the main screen for the size, leave the
                        // position physical. Unchanged on purpose: a record with no scale cannot be
                        // converted better than this, and inventing one would be the C1 defect again.
                        let sf = support::mac_screen_probe().map(|s| s.scale).unwrap_or(1.0);
                        let (lw, lh) = support::phys_to_logical_size(g.w, g.h, sf);
                        app.window().set_position(slint::PhysicalPosition::new(g.x, g.y));
                        app.window().set_size(slint::LogicalSize::new(lw, lh));
                        format!("{lw:.0}x{lh:.0} logical via the pre-show main-screen probe {sf:.2} (legacy record — no scale saved)")
                    };
                    log_event(&format!(
                        "window: restore REQUESTED {}x{} physical at {},{} → {via}; achieved is logged from the first matching Resized",
                        g.w, g.h, g.x, g.y
                    ));
                }
                #[cfg(not(target_os = "macos"))]
                {
                    // ── v0.8.128 (W-5), merged in at v0.9.63 ────────────────────────────────────
                    // POSITION stays PHYSICAL: the winit adapter's `set_position` stores a
                    // `PhysicalPosition` verbatim into the window attributes with no scale
                    // arithmetic at all, so the origin half was never wrong on this trunk and this
                    // call is the exact v0.8.65 one, byte-identical. (The mac arm above DOES convert
                    // it, because winit divides a physical position by mainScreen's scale there —
                    // a different bug with a different cause.)
                    //
                    // SIZE is the half that collapses, on BOTH trunks, in the same shared code: the
                    // adapter's pre-show `resize_window` does `size.to_logical(scale_factor())` with
                    // a scale factor that is still 1.0, so a `PhysicalSize(w, h)` is recorded as
                    // LOGICAL (w, h) and multiplied by the real scale at creation. At 150 % — the
                    // owner's own display — a remembered window came back 1.5x too large, every
                    // launch. The record's own divisor is what converts it; a legacy record (scale
                    // 0) keeps exactly the pre-v0.8.128 call.
                    //
                    // v0.9.63 MERGE NOTE: taking the branch's mac restore wholesale would have
                    // reverted this trunk fix on the branch. The two arms are separate on purpose —
                    // the mac one converts both halves through `g.scale`, this one converts the size
                    // only — and each is the fix its platform actually needs.
                    app.window().set_position(slint::PhysicalPosition::new(g.x, g.y));
                    if g.scale > 0.0 {
                        let (lw, lh) = support::phys_to_logical_size(g.w, g.h, g.scale as f64);
                        app.window().set_size(slint::LogicalSize::new(lw, lh));
                        log_event(&format!(
                            "window: restore size {}x{} physical → {lw:.0}x{lh:.0} logical via its own recorded scale {:.2}",
                            g.w, g.h, g.scale
                        ));
                    } else {
                        // LEGACY record: it carries no divisor, so there is nothing to convert BY.
                        // Inventing one by asking some screen is a guess about which display the
                        // rect came from, and a wrong guess is worse than the status quo. The first
                        // real move re-latches with a real scale and the record heals itself.
                        app.window().set_size(slint::PhysicalSize::new(g.w, g.h));
                    }
                }
                support::set_win_geom(g); // seed the latch so a move-free session re-persists the same rect
                if g.max {
                    app.window().set_maximized(true);
                    want_max.set(true); // the re-maximize watchdog re-asserts if winit drops it
                }
                let validated = if decision == support::RestoreDecision::Apply {
                    format!("({} monitor(s) checked)", mons.len())
                } else {
                    "(restored unvalidated — enumeration unavailable pre-show; post-show check armed)"
                        .to_string()
                };
                log_event(&format!(
                    "window: restored geometry {}x{} at {},{}{} {}",
                    g.w,
                    g.h,
                    g.x,
                    g.y,
                    if g.max { " (maximized)" } else { "" },
                    validated
                ));
                // The armed post-show check (macOS): once winit has real monitors (~800 ms — after
                // the 600 ms screen probe), re-run the SAME saved_rect_usable. Failing it means the
                // trusted rect actually lives on an unplugged/phantom monitor: re-place to the
                // default centered placement on the CURRENT monitor, keep the saved rect in the
                // latch + suppress self-placement latching (the v0.8.66 semantics), and say so.
                #[cfg(target_os = "macos")]
                if decision == support::RestoreDecision::ApplyUnvalidated {
                    let aw_val = app.as_weak();
                    let rv = restore_validating.clone();
                    // B1.4 (leg-2 kill): the re-maximize watchdog STANDS DOWN for the whole
                    // validation window. It fires every 250 ms on a `want_max` intent, reads a
                    // window that this timer is about to resize, and "helpfully" un-maximizes or
                    // re-maximizes into the middle of the check — two owners of one window state.
                    rv.set(true);
                    slint::Timer::single_shot(Duration::from_millis(800), move || {
                        // Whatever route this body takes out — including an early return or a
                        // panic — the watchdog re-arms. A stand-down that leaks is a watchdog that
                        // never fires again.
                        struct StandDown(Rc<Cell<bool>>);
                        impl Drop for StandDown {
                            fn drop(&mut self) {
                                self.0.set(false);
                            }
                        }
                        let _standdown = StandDown(rv.clone());
                        let Some(a) = aw_val.upgrade() else { return };
                        const TOL: i32 = support::SELF_PLACE_TOL_PX;
                        // v0.9.62 (B1.5 ORDERING): VALIDITY FIRST. v0.9.59 re-asserted the size and
                        // THEN asked whether the rect belonged on a live monitor at all — so a rect
                        // whose home screen was gone got resized to its saved size and immediately
                        // re-placed to a default: two jumps the user watched (S8). Nothing is
                        // mutated until the position question is settled.
                        let mons: Vec<(i32, i32, u32, u32)> = a
                            .window()
                            .with_winit_window(|w| {
                                w.available_monitors()
                                    .map(|m| {
                                        let p = m.position();
                                        let s = m.size();
                                        (p.x, p.y, s.width, s.height)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let user_moved = support::user_moved_during_validation(
                            g,
                            support::win_geom_snapshot(),
                            TOL,
                        );
                        // The latch this reads can no longer contain one of OUR OWN placements
                        // (B1.2 absorbs those), so "the latch differs from g" now means what it
                        // says: the user moved or resized the window during these 800 ms.
                        if !mons.is_empty() && !saved_rect_usable(g.x, g.y, g.w, g.h, &mons) {
                            // v0.9.21 (item 4, addendum): off every live monitor — but if the USER
                            // moved/resized during the window, THEIR rect is the live truth and
                            // re-placing would yank a deliberate drag out from under them.
                            if user_moved {
                                log_event(
                                    "window: post-show check — user moved the window during validation; keeping their placement",
                                );
                                return;
                            }
                            let (lw, lh) = a
                                .window()
                                .with_winit_window(|w| {
                                    w.current_monitor().map(|m| {
                                        let s = m.size();
                                        let sf = w.scale_factor();
                                        (s.width as f64 / sf, s.height as f64 / sf)
                                    })
                                })
                                .flatten()
                                .unwrap_or((0.0, 0.0));
                            let dw = if lw > 100.0 { 1440.0_f64.min(lw * 0.88) } else { 1280.0 };
                            let dh = if lh > 100.0 { 900.0_f64.min(lh * 0.88) } else { 800.0 };
                            let sf = a.window().scale_factor() as f64;
                            // v0.9.62 (N2): centre with the size we are ABOUT TO GET, not the one
                            // the window still has. The old code read `window().size()` after the
                            // resize request and centred with it — and C9 proved that read is the
                            // PRE-resize size on winit/macOS, so the window was centred for
                            // whatever it happened to be before, every time.
                            let (tw, th) = ((dw * sf) as u32, (dh * sf) as u32);
                            let centre = a
                                .window()
                                .with_winit_window(|w| {
                                    w.current_monitor().map(|m| {
                                        let p = m.position();
                                        let s = m.size();
                                        (p.x, p.y, s.width, s.height)
                                    })
                                })
                                .flatten()
                                .map(|(mx, my, mw, mh)| {
                                    (
                                        mx + ((mw as i64 - i64::from(tw)) / 2).max(0) as i32,
                                        my + ((mh as i64 - i64::from(th)) / 2).max(0) as i32,
                                    )
                                });
                            // v0.9.62 (C8b): the expectations are recorded BEFORE the first
                            // mutation, not between the two. An event arriving in that gap used to
                            // be indistinguishable from a user move.
                            support::expect_self_placement(
                                centre,
                                Some((tw, th)),
                                support::PlaceWhy::OffMonitorReplace,
                            );
                            a.window().set_size(slint::LogicalSize::new(dw as f32, dh as f32));
                            if let Some((cx, cy)) = centre {
                                a.window().set_position(slint::PhysicalPosition::new(cx, cy));
                            }
                            // Keep the saved rect (re-docking restores it) + the v0.8.66 gate arm.
                            support::set_win_geom(g);
                            support::arm_latch_suppress();
                            log_event(&format!(
                                "window: post-show check — restored rect {}x{} at {},{} off every live monitor ({} checked); re-placed to default centered, REQUESTED {tw}x{th} physical (saved rect kept, latch suppressed until a real move)",
                                g.w, g.h, g.x, g.y, mons.len()
                            ));
                            return;
                        }
                        if mons.is_empty() {
                            log_event(
                                "window: post-show check — enumeration still unavailable; the position stays unvalidated and the restored rect stands",
                            );
                        } else {
                            log_event(&format!(
                                "window: post-show check — restored rect valid on a live monitor ({} checked)",
                                mons.len()
                            ));
                        }
                        // v0.9.62 (B1.4): A MAXIMIZED RESTORE IS NEVER RE-SIZED. `is_maximized()` is
                        // read HERE, in the timer, where it is current (the winit hook's read runs
                        // before Slint's state update — N1). If the zoom did not take, re-issue the
                        // ZOOM; a `set_size` would give the window the un-maximize rect while it is
                        // still flagged maximized, which is the S1 defect that destroyed a restored
                        // maximized window.
                        match support::maximize_verdict(g.max, a.window().is_maximized()) {
                            support::MaxVerdict::Took => {
                                log_event("window: post-show check — the window is maximized; no size re-assert (a maximized window has no size to assert)");
                                return;
                            }
                            support::MaxVerdict::ReIssueZoom => {
                                a.window().set_maximized(true);
                                log_event("window: post-show check — the restored maximize did NOT take; re-issued set_maximized(true) (never a set_size — that is what destroyed it)");
                                return;
                            }
                            support::MaxVerdict::NotMaximized => {}
                        }
                        if user_moved {
                            log_event(
                                "window: post-show size check — user resized during validation; their size kept",
                            );
                            return;
                        }
                        // ── the SIZE re-assert, last and gated ──────────────────────────────────
                        // The real scale factor exists now, so the saved PHYSICAL size can be asked
                        // for exactly. It is gated on whether the TARGET fits (not the live rect —
                        // the live rect may already BE the clamp we are trying to undo), measured
                        // against the screen THIS WINDOW is on (C5: the pre-show cache names the
                        // MAIN screen, which is a different screen whenever it matters).
                        let live = a.window().size();
                        let sf = a.window().scale_factor() as f64;
                        let (vis_w, vis_h, vis_src) =
                            match mac_ns_view_of(a.window()).and_then(support::mac_window_visible_phys) {
                                Some((w, h)) => (w, h, "this window's screen"),
                                None => {
                                    let (w, h) = support::mac_screen_visible_phys();
                                    (w, h, "the pre-show MAIN-screen probe (the window's own screen was unreadable)")
                                }
                            };
                        let off = (i64::from(live.width) - i64::from(g.w)).abs()
                            + (i64::from(live.height) - i64::from(g.h)).abs();
                        if off <= i64::from(TOL) * 2 {
                            log_event(&format!(
                                "window: post-show size check — live {}x{} is already the requested {}x{} (scale {sf:.2}); nothing to re-assert",
                                live.width, live.height, g.w, g.h
                            ));
                            return;
                        }
                        let fits = support::rect_fits_monitor(g.w, g.h, vis_w, vis_h, 8);
                        let (tw, th) = if fits {
                            (g.w, g.h)
                        } else {
                            // v0.9.62 (B1.5): SAVED ON A BIGGER SCREEN. Asking for a rect the screen
                            // cannot hold produces a clamp we would then have to explain; shrink it
                            // per axis and ADOPT the result as the saved rect, so the next launch
                            // asks for something true instead of re-fighting the same clamp.
                            let (sw, sh) = support::shrink_to_fit(g.w, g.h, vis_w, vis_h);
                            support::set_win_geom(support::SavedWinGeom {
                                w: sw,
                                h: sh,
                                scale: sf as f32,
                                ..g
                            });
                            log_event(&format!(
                                "window: post-show size check — the saved {}x{} does not fit the {vis_w}x{vis_h} visible area of {vis_src}; shrunk to {sw}x{sh} and ADOPTED as the remembered size",
                                g.w, g.h
                            ));
                            (sw, sh)
                        };
                        let (lw, lh) = support::phys_to_logical_size(tw, th, sf);
                        support::expect_self_placement(
                            None,
                            Some((tw, th)),
                            support::PlaceWhy::PostShowReassert,
                        );
                        a.window().set_size(slint::LogicalSize::new(lw, lh));
                        // v0.9.62 (B1.5 / C9): "requested" is all this line may claim. winit's macOS
                        // `request_inner_size` always returns None and the synchronous read after it
                        // is the PRE-resize size, so v0.9.59's "achieved {}x{}" quoted the size the
                        // window had a moment ago. The ACHIEVED half is logged by the winit hook
                        // when the matching Resized arrives (`absorb_self_placement`).
                        log_event(&format!(
                            "window: post-show size REQUESTED {tw}x{th} physical → {lw:.0}x{lh:.0} logical (scale {sf:.2}, live was {}x{}; fits {vis_w}x{vis_h} of {vis_src} = {fits})",
                            live.width, live.height
                        ));
                    });
                }
            } else {
                // v0.8.66 (C3 audit): the saved rect is off every live monitor — the common case is
                // that the monitor it lived on is unplugged. Two guards so re-docking later still
                // restores it (previously it was lost forever): (a) SEED the latch with the saved rect
                // so the periodic save keeps persisting IT — a None snapshot would erase it from
                // settings; (b) ARM latch suppression so the app's own default placement (and its DPI
                // settle) does NOT overwrite the saved rect, with normal latching resuming the moment
                // the user genuinely moves the window.
                support::set_win_geom(g);
                support::arm_latch_suppress();
                log_event(&format!(
                    "window: saved geometry {}x{} at {},{} not usable on the current monitor(s) ({} checked) — default placement, saved rect kept (latch suppressed until a real move)",
                    g.w, g.h, g.x, g.y, mons.len()
                ));
            }
        }
    }

    // ── v0.8.21 self-driving debug hooks (env-gated; ship in release; zero cost unset) ──
    // FALCON_DEBUG_SIZE=WxH          force the inner size to W×H LOGICAL px ~1.2 s after boot
    //                                (the 560×400 layout floor still clamps — the settle line
    //                                at ~2 s logs what actually stuck, physical px + scale).
    // FALCON_DEBUG_MAXIMIZE=1        maximize ~0.8 s after boot through the REAL maximize
    //                                callback (want_max intent included) — the precondition-
    //                                setter so the cycle below runs enter-from-MAXIMIZED.
    // FALCON_DEBUG_IMMERSIVE_CYCLE=N drive N full F11 on/off cycles through the REAL
    //                                toggle-fullscreen handler (not a synthetic key event):
    //                                first toggle ~2.5 s after boot, one every ~2 s.
    // FALCON_DEBUG_OPEN=A[;B[;…]]    open each folder in turn (first at ~2.5 s, then 3 s apart)
    //                                through the REAL dropped-folder path (v0.8.98: lets a headless
    //                                boot reach the "plain launch, then the user opens something"
    //                                sequence and multi-folder navigations, whose only human routes
    //                                are the OS folder picker and drag-and-drop)
    // FALCON_DEBUG_SETTINGS=N        open the Settings panel ~1.5 s after boot, then flip the
    //                                resume-cap CustomSeg tier N times (one every 400 ms, real
    //                                UI property — display only, nothing persists): a headless
    //                                "panel open + pill glide" repro for the render/tick
    //                                profilers (v0.8.40 FIX-2 evidence rig).
    // FALCON_DEBUG_FLOAT_EXIF=O[:U]  open View EXIF on the current photo O ms after boot, and
    //                                optionally release that panel's pin U ms after boot, through
    //                                the REAL callbacks (1.0.7; see the hook below)
    // FALCON_DEBUG_FLOAT_DRAG=S:D    drag floating EXIF panel 0 by its header with real pointer events, from
    //                                S ms after boot for D ms, and log every frame's time (float_drag_probe.rs)
    // FALCON_DEBUG_COMPARE=MS       enter A/B Compare with the current photo and the next MS ms after
    //                                boot, through the title bar's Compare button (glass trial; below)
    // FALCON_DEBUG_INFO_VIEW=MS:V    open the info panel in view V (1 Standard, 2 Full) MS ms after boot,
    //                                through the "Info panel" command and the panel's view (glass trial; below)
    // FALCON_DEBUG_EVENTS=MS         open the notifications panel MS ms after boot through the bell's callback
    //                                (glass trial; below)
    // FALCON_DEBUG_SPEED=MS          open the browsing-speed popup MS ms after boot through the speed button's
    //                                callback (glass trial; below)
    // FALCON_DEBUG_HOVER_PREVIEW=MS:T from MS ms after boot the Review tile at place T counts as under the
    //                                pointer, so its hover preview shows (glass trial; below)
    // FALCON_DEBUG_JUMPLIST=MS[:E]   from MS ms after boot the jump lists show while their panel is open, the
    //                                Review list's zoom held on entry E if given (glass trial; below)
    // Pair any of these with FALCON_DEBUG_CHROME=1 to capture the transitions in falcon.log.
    if let Some((w, h)) = std::env::var("FALCON_DEBUG_SIZE").ok().and_then(|v| parse_debug_size(&v)) {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(1200), move || {
            if let Some(a) = aw.upgrade() {
                log_event(&format!("dbg: FALCON_DEBUG_SIZE requesting inner size {w:.0}x{h:.0} logical"));
                a.window().set_size(slint::LogicalSize::new(w, h));
            }
        });
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(2000), move || {
            if let Some(a) = aw.upgrade() {
                let s = a.window().size();
                let sf = a.window().scale_factor();
                log_event(&format!(
                    "dbg: FALCON_DEBUG_SIZE settled physical={}x{} scale={sf:.2} -> logical={:.0}x{:.0}",
                    s.width, s.height, s.width as f32 / sf, s.height as f32 / sf
                ));
            }
        });
    }
    if std::env::var("FALCON_DEBUG_MAXIMIZE").ok().as_deref() == Some("1") {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(800), move || {
            if let Some(a) = aw.upgrade() {
                log_event("dbg: FALCON_DEBUG_MAXIMIZE maximizing (real maximize path, want_max set)");
                a.invoke_maximize_requested();
            }
        });
    }
    if let Some(n) = std::env::var("FALCON_DEBUG_IMMERSIVE_CYCLE")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|n| *n > 0 && *n <= 50)
    {
        for i in 0..(n * 2) {
            let aw = app.as_weak();
            slint::Timer::single_shot(Duration::from_millis(2500 + u64::from(i) * 2000), move || {
                if let Some(a) = aw.upgrade() {
                    log_event(&format!(
                        "dbg: FALCON_DEBUG_IMMERSIVE_CYCLE toggle #{} (immersive {} -> {})",
                        i + 1,
                        a.get_immersive(),
                        !a.get_immersive()
                    ));
                    a.invoke_toggle_fullscreen();
                }
            });
        }
    }
    if let Some(n) = std::env::var("FALCON_DEBUG_SETTINGS")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|n| *n > 0 && *n <= 200)
    {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(1500), move || {
            if let Some(a) = aw.upgrade() {
                log_event("dbg: FALCON_DEBUG_SETTINGS opening the Settings panel");
                a.set_settings_open(true);
            }
        });
        for i in 0..n {
            let aw = app.as_weak();
            slint::Timer::single_shot(Duration::from_millis(2200 + u64::from(i) * 400), move || {
                if let Some(a) = aw.upgrade() {
                    // UI property only — the picked() callback (and so persistence) is deliberately
                    // NOT invoked; the pill glide + subtitle swap render exactly as a user click would.
                    let t = (a.get_resume_cap_tier() + 1) % 3;
                    log_event(&format!("dbg: FALCON_DEBUG_SETTINGS tier flip #{} -> {t}", i + 1));
                    a.set_resume_cap_tier(t);
                }
            });
        }
    }

    // v0.8.174 (F0-F2 evidence): FALCON_BENCH_ON_BOOT=1 presses the welcome card's QUICK BENCHMARK
    // ~2.5 s after boot — `invoke_run_benchmark(true)` is exactly what that button's `clicked` runs
    // (forced-synthetic, the no-folder path), so this drives the real callback rather than a private
    // copy of it. It exists because this round's fix is a RUNTIME property of the benchmark — the
    // probe loops' submit, the OOM abort, the clamped Full ask — and the only human route to that
    // path is a mouse on a card that appears when no folder is open. Dev instrument, DEFAULT OFF,
    // read once and never again; the run itself is the shipped one in every respect.
    if std::env::var("FALCON_BENCH_ON_BOOT").ok().as_deref() == Some("1") {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(2500), move || {
            if let Some(a) = aw.upgrade() {
                log_event("dbg: FALCON_BENCH_ON_BOOT running the welcome card's Quick benchmark (forced synthetic)");
                a.invoke_run_benchmark(true);
            }
        });
    }

    // v0.8.98 (v0.8.97-audit C9 evidence): FALCON_DEBUG_OPEN=<folder> drives a REAL folder open ~2.5 s
    // after boot, through the very entry point a DROPPED FOLDER uses (`begin_reload` → the async scan
    // → apply_scan). It exists because the C9 failure — a plain no-argv launch never applying the
    // launch preference to the first folder the user opens — is only reachable from the EMPTY state,
    // and the only human route in is the folder picker: an OS modal, unreachable from a boot harness.
    // With this, that whole sequence is one headless boot, and the `panels: open applied via …` line
    // (photo_details::apply_panels_open) is the assertion. Dev instrument only, exactly like the four hooks
    // above: nothing reads the variable unless it is set, and it drives no private path of its own.
    // A `;`-separated LIST opens them in turn, 3 s apart, so a whole navigation sequence — the C9
    // repro is "A → a photo-less B → back to A" — is one boot.
    for (i, d) in std::env::var("FALCON_DEBUG_OPEN")
        .unwrap_or_default()
        .split(';')
        .filter(|d| !d.is_empty())
        .map(str::to_string)
        .enumerate()
    {
        let br = begin_reload.clone();
        slint::Timer::single_shot(Duration::from_millis(2500 + i as u64 * 3000), move || {
            log_event(&format!(
                "dbg: FALCON_DEBUG_OPEN #{} opening {d} (the dropped-folder path)",
                i + 1
            ));
            br(PathBuf::from(&d));
        });
    }

    menu_probe::arm(&app);

    // 1.0.7: FALCON_DEBUG_FLOAT_EXIF=<open_ms>[:<unpin_ms>] opens a floating EXIF panel on the
    // current photo through the REAL `float-exif-open` callback, the one both context menus' View
    // EXIF rows invoke, and optionally releases panel 0's pin through the REAL
    // `float-exif-toggle-pin`, so the panel starts following the current photo. Both times count
    // from boot. The builder's `float-exif: showing N EXIF rows for …` line is the assertion; pair
    // the hook with FALCON_DEBUG_STEP to browse while the panel is pinned. The View EXIF row has no
    // other headless route, and the empty-body defect this round fixes was only visible on screen.
    // Dev instrument only, like the hooks above: a value that does not parse leaves it inert.
    let debug_float_exif = std::env::var("FALCON_DEBUG_FLOAT_EXIF").ok().and_then(|v| {
        let (open, unpin) = match v.split_once(':') {
            Some((o, u)) => (o, Some(u)),
            None => (v.as_str(), None),
        };
        Some((open.trim().parse::<u64>().ok()?, unpin.and_then(|u| u.trim().parse::<u64>().ok())))
    });
    if let Some((open_ms, unpin_ms)) = debug_float_exif {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(open_ms), move || {
            if let Some(a) = aw.upgrade() {
                log_event("dbg: FALCON_DEBUG_FLOAT_EXIF opening View EXIF on the current photo");
                a.invoke_float_exif_open(-1, 240.0, 160.0);
            }
        });
        if let Some(ms) = unpin_ms {
            let aw = app.as_weak();
            slint::Timer::single_shot(Duration::from_millis(ms), move || {
                if let Some(a) = aw.upgrade() {
                    log_event("dbg: FALCON_DEBUG_FLOAT_EXIF releasing panel 0's pin");
                    a.invoke_float_exif_toggle_pin(0);
                }
            });
        }
    }

    // 15 November 2026 (drag-smoothness round): FALCON_DEBUG_FLOAT_DRAG=<start_ms>:<dur_ms> drags floating
    // EXIF panel 0 by its header with real pointer events through the window, so the panel's own drag arms
    // run, and logs the time of every frame drawn during the drag (`float_drag_probe.rs`). Open the panel
    // first with FALCON_DEBUG_FLOAT_EXIF. Unset or malformed: inert.
    float_drag_probe::arm(&app);

    // Glass trial lane Y: FALCON_DEBUG_COMPARE=<ms> enters A/B Compare with the current photo and the next,
    // <ms> after start (give FALCON_DEBUG_OPEN time to open its folder first), through the title bar's
    // Compare button (`debug_compare_enter`). It exists for the glass trial's no-click window check: a
    // clicking check cannot run while the owner is at the PC, and no other switch brings up Compare. Dev
    // instrument only, like the hooks above: unset or a value that does not parse leaves it inert.
    if let Some(ms) = std::env::var("FALCON_DEBUG_COMPARE").ok().as_deref().and_then(parse_debug_compare) {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(ms), move || {
            if let Some(a) = aw.upgrade() {
                debug_compare_enter(&a);
            }
        });
    }

    // Glass trial lane G, G3: FALCON_DEBUG_INFO_VIEW=<ms>:<view> opens the info panel in that view (1 Standard,
    // 2 Full), <ms> after start, the way a person does (`debug_info_view_open`), for the no-click window check
    // of the panel's glass. Give it a later time than FALCON_DEBUG_COMPARE to open it inside A/B Compare
    // (entering Compare minimises the panel). Unset or malformed: inert.
    if let Some((ms, view)) = std::env::var("FALCON_DEBUG_INFO_VIEW").ok().as_deref().and_then(parse_debug_info_view) {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(ms), move || {
            if let Some(a) = aw.upgrade() {
                debug_info_view_open(&a, view);
            }
        });
    }

    // Glass trial lane G, G4: FALCON_DEBUG_EVENTS=<ms> opens the notifications panel <ms> after start through the
    // bell's own callback (`debug_events_open`), for the no-click window check of the big panels' glass
    // (Settings opens with FALCON_DEBUG_SETTINGS, the Review panel with FALCON_DEBUG_MENU_REVIEW). Unset or
    // malformed: inert.
    if let Some(ms) = std::env::var("FALCON_DEBUG_EVENTS").ok().as_deref().and_then(parse_debug_compare) {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(ms), move || {
            if let Some(a) = aw.upgrade() {
                operation_notices::debug_events_open(&a);
            }
        });
    }

    // Glass trial lane H: FALCON_DEBUG_SPEED=<ms> opens the browsing-speed popup through the speed button's
    // callback, and FALCON_DEBUG_JUMPLIST=<ms>[:<entry>] shows the two jump lists while their panel is open
    // (Settings opens with FALCON_DEBUG_SETTINGS, Review with FALCON_DEBUG_MENU_REVIEW), for the no-click
    // window check of their glass. Unset or malformed: inert.
    if let Some(ms) = std::env::var("FALCON_DEBUG_SPEED").ok().as_deref().and_then(parse_debug_compare) {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(ms), move || {
            if let Some(a) = aw.upgrade() {
                debug_speed_open(&a);
            }
        });
    }
    // Glass trial lane H, H5: FALCON_DEBUG_HOVER_PREVIEW=<ms>:<tile> holds a Review tile under the pointer, so
    // the hover preview shows for it (Review opens with FALCON_DEBUG_MENU_REVIEW). Unset or malformed: inert.
    if let Some((ms, tile)) = std::env::var("FALCON_DEBUG_HOVER_PREVIEW").ok().as_deref().and_then(parse_debug_hover_preview) {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(ms), move || {
            if let Some(a) = aw.upgrade() {
                debug_hover_preview_hold(&a, tile);
            }
        });
    }
    if let Some((ms, entry)) = std::env::var("FALCON_DEBUG_JUMPLIST").ok().as_deref().and_then(parse_debug_jumplist) {
        let aw = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(ms), move || {
            if let Some(a) = aw.upgrade() {
                debug_jumplist_hold(&a, entry);
            }
        });
    }
    // A5: FALCON_DEBUG_REVIEW=<ms>:<tab>[:unpinned][:fs=<ms>] opens the Review panel on a named tab through
    // the Review button's own path, for the no-click window check of the pin (`review_pin::debug_wire`).
    review_pin::debug_wire(&app);

    let save_sequence = settings_quit::save_sequence(
        &app, &settings_shutdown, &tick, roll_shutdown, &glass_t,
    );

    // v0.9.15 (B-spike): graft `application:openURLs:` onto winit's live app delegate so Finder
    // "Open With → Falcon" / associated-file double-clicks reach `begin_reload`. Called on the main
    // thread AFTER the backend/delegate exist (built at boot's `select()`) and BEFORE `app.run()`
    // pumps any odoc event — the cold-launch guarantee. No-op / not compiled on Windows & Linux.
    #[cfg(target_os = "macos")]
    macos_open::install_odoc_handler();

    #[cfg(target_os = "macos")]
    settings_quit::install_mac_quit_hooks(&app, &settings_shutdown, save_sequence);

    folder_opening::open_at_launch(launch_target, &begin_reload);

    // M1 (v0.8.73): capture the loop outcome instead of `?`-propagating it, so the graceful state flush
    // below ALWAYS runs — a device-loss loop-exit (or any other event-loop error) must still persist the
    // user's ratings/picks before we act on the outcome.
    #[cfg(target_os = "macos")]
    mac_experiment::start(&app);
    // From here this thread draws: heavy work on it trips `ui_thread::forbid` (start-up work before it is not judged).
    // It goes ahead of the workers from here too (Windows; `prep_priority`): input, the tick and the drawing.
    prep_priority::raise_current_thread_for_screen("window");
    ui_thread::mark();
    let run_outcome = app.run();
    ui_thread::unmark(); // the loop has ended: the closing flushes below wait for the writer on purpose

    settings_shutdown.settings_quit.save_after_loop(
        #[cfg(not(target_os = "macos"))]
        save_sequence,
    )?;

    // M1 (v0.8.73): a fast redraw can trip Slint's loop-exit (a Validation surface error) a hair before
    // the device-lost callback fires on the upload thread's next poll. If the loop errored and we haven't
    // latched yet, poll the shared device once so the (maintain-driven) callback runs, then re-check —
    // so a real TDR still gets the friendly restart path, not a raw error propagation.
    if run_outcome.is_err() && !gpu_lost.load(Ordering::Relaxed) {
        if let Some(g) = gpu_store.borrow().as_ref() {
            let _ = g.0.poll(wgpu::PollType::Poll);
        }
    }
    // M1 (v0.8.73): if the loop exited because the SHARED GPU device was lost, tell the user (the
    // renderer is dead, so the in-app UI can't) and exit cleanly — state was flushed just above. A
    // device-loss loop-exit is NOT an error to propagate. Under the sim trigger, skip the BLOCKING
    // dialog so the survival test exits on its own (log-level verification, no human click).
    if gpu_lost.load(Ordering::Relaxed) {
        if std::env::var_os("FALCON_SIM_DEVICE_LOST").is_some() {
            log_event("gpu: device lost (sim) — state flushed; skipping the blocking restart dialog; clean exit");
        } else {
            log_event("gpu: device lost — state flushed; prompting restart");
            show_device_lost_prompt();
        }
        log_event("clean shutdown");
        return Ok(());
    }
    run_outcome?; // propagate any OTHER event-loop error, exactly as `app.run()?` did before
    log_event("clean shutdown");
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Unit tests for the pure logic that guards the user's work-product and the perf
// tiers. These fns are the ones the planned AppState/SourceId refactor (PLAN §31
// Phase D) will move or rewrite, so pin their contracts NOW — a silent regression
// in the selection round-trip drops ratings on save (data loss), and a slipped
// budgets_for_vram threshold silently demotes the perf tier on real hardware.
// Inline `#[cfg(test)]` works in a bin crate: `cargo test -p falcon-native`.
// Everything here is GPU/UI-free (no MainWindow, no event loop).
// ─────────────────────────────────────────────────────────────────────────────
#[cfg(test)]
mod tests {
    use crate::render_prefetch::nav_rate_update;
    use super::*;
    use falcon_decode::SrcKind;


    // ───────── v0.8.107: which display is the window on, and when do we ask? ─────────

    // v0.8.186 (fix wave, review finding 6) — **THE PROPERTY THREE PROSE CLAIMS REST ON: the act
    // stamp counter never repeats itself.**
    //
    // `support::undo_arm`'s doc says *"ties are impossible — the stamps come off one monotonic
    // counter and no two acts share a number"*; `Act`'s doc and the headline ordering test say the
    // same. That is load-bearing (a tie would make Ctrl+Z's arm arbitrary) and it was ASSUMED
    // everywhere and asserted nowhere — which is also what made two of the headline test's named
    // falsifiers inert: both described tie behaviour that cannot occur.
    //
    // FALSIFIER (L28): return a constant (`c.get()`), or `set` before reading, or use
    // `fetch_add`-style post-increment starting at 0 — the first two redden the strictly-increasing
    // assert on the very first pair, the third reddens the "0 means never stamped" row.

    /// v1.0.0-rc (queue item 27, §2 R5 a — sheet 2.1 B2 b) — **ONE GIF VERDICT, AND BOTH ROTATE
    /// DOORS ASK IT.**
    ///
    /// v0.8.187 put the animated-GIF refusal at the single door's chokepoint, with a bounded
    /// block-structure probe behind it and a memo so it runs at most once per GIF per folder. The
    /// plural door created by this round is a SECOND rotate invoker, and the one thing it must not
    /// do is guess: an UNKNOWN GIF (the record is fed by the playback lane, which only ever sees the
    /// current shot) must be probed by the same body, not skipped as "not proven animated" — the
    /// menus' greying predicate `AnimatedGifs::is` answers `false` there on purpose, and a batch
    /// that consulted IT would record a rotation it can never show, which is the exact defect
    /// v0.8.187 exists to close, re-introduced through a new door.
    ///
    /// FALSIFIER (L28), and it is the DIFFERENTIAL block below: have the plural door read
    /// `anim.is(gen, idx)` instead of calling this function — an unknown animated GIF then answers
    /// `Turn` where the shared body answers `Animated`, and block 3 reddens with
    /// `left: Turn right: Animated`. Drop the memo write and block 2's second-look assert reddens.
    #[test]
    fn one_gif_verdict_body_answers_for_both_rotate_doors() {
        let dir = std::env::temp_dir().join(format!("falcon_i27_gif_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A one-frame GIF and a two-frame GIF, hand-written as the minimal GIF89a the block walk
        // reads: header + logical screen descriptor + a 2-colour global table, then one image
        // descriptor with its LZW sub-block per frame, then the trailer. Hand-written rather than
        // encoded because `falcon-native` does not depend on the `gif` crate — `gif_is_animated`
        // lives in `falcon-decode` and is what actually parses these bytes.
        const HEAD: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff";
        const FRAME: &[u8] = b"\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00";
        const TAIL: &[u8] = b"\x3b";
        let still = dir.join("still.gif");
        let anim = dir.join("anim.gif");
        let write_gif = |p: &std::path::Path, frames: usize| {
            let mut bytes = HEAD.to_vec();
            for _ in 0..frames {
                bytes.extend_from_slice(FRAME);
            }
            bytes.extend_from_slice(TAIL);
            std::fs::write(p, bytes).unwrap();
        };
        write_gif(&still, 1);
        write_gif(&anim, 2);
        let gif_shot = |p: &std::path::Path| falcon_decode::Shot {
            id: 0,
            name: p.file_stem().unwrap().to_string_lossy().into_owned(),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(p.to_path_buf()),
            kind: SrcKind::Gif,
            cloud_placeholder: false,
            sniffed: Some(SrcKind::Gif),
        };
        let store = RefCell::new(crate::tick::AnimatedGifs::default());

        // ── (1) A NON-GIF NEVER ASKS. The function is the whole of both doors' verdict, so it must
        //        answer for every shot they can be handed.
        let jpg = falcon_decode::Shot { kind: SrcKind::Jpeg, ..gif_shot(&still) };
        assert_eq!(gif_rotate_verdict(&jpg, 9, &store, 1, RotDoor::One), RotVerdict::Turn);

        // ── (2) THE THREE GIF ANSWERS, from an EMPTY store — i.e. through the bounded probe, which
        //        is the state every plural batch starts in for a shot the lane has never decoded.
        assert_eq!(gif_rotate_verdict(&gif_shot(&still), 0, &store, 1, RotDoor::One), RotVerdict::Turn, "a STILL GIF turns");
        assert_eq!(gif_rotate_verdict(&gif_shot(&anim), 1, &store, 1, RotDoor::One), RotVerdict::Animated, "an ANIMATED one does not");
        let gone = falcon_decode::Shot { jpg: Some(dir.join("missing.gif")), ..gif_shot(&anim) };
        assert_eq!(gif_rotate_verdict(&gone, 2, &store, 1, RotDoor::One), RotVerdict::Unreadable, "a probe that FAILS refuses");
        // …and the verdicts were MEMOISED, so a 300-photo batch probes each GIF once.
        assert_eq!(store.borrow().verdict(1, 0), Some(false), "the still verdict is banked");
        assert_eq!(store.borrow().verdict(1, 1), Some(true), "…and the animated one");

        // ── (3) THE DIFFERENTIAL: the menus' greying predicate is NOT this answer, and a door that
        //        used it would turn an unproven animated GIF. Fresh store = "nobody has looked".
        let fresh = RefCell::new(crate::tick::AnimatedGifs::default());
        let greying_says = fresh.borrow().is(1, 1); // what `ctx-rotate-blocked` would answer
        let door_says = gif_rotate_verdict(&gif_shot(&anim), 1, &fresh, 1, RotDoor::One);
        assert!(!greying_says, "premise: the menus' predicate answers 'not blocked' for an unprobed GIF");
        assert_eq!(
            door_says,
            RotVerdict::Animated,
            "the rotate doors must PROBE, not read the greying predicate — an unknown GIF that is \
             animated has to be refused, or the batch records a rotation it can never show"
        );

        // ── (4) 5 October 2026 (Part 1, F2): A BATCH NEVER OPENS A CLOUD-ONLY GIF. The placeholder
        //        check is injected (no test can mint a real placeholder). The selection door is
        //        handed a path that does not exist: had it probed, the answer would be Unreadable,
        //        so CloudOnly proves it never opened the file — and nothing was memoised for it.
        let cloud_store = RefCell::new(crate::tick::AnimatedGifs::default());
        let all_cloud = |_: &std::path::Path| true;
        assert_eq!(
            gif_rotate_verdict_with(&gone, 2, &cloud_store, 1, RotDoor::Selection, all_cloud),
            RotVerdict::CloudOnly,
            "a selection must skip an unchecked cloud-only GIF without opening it"
        );
        assert_eq!(cloud_store.borrow().verdict(1, 2), None, "…and bank no verdict it never measured");
        // …while ONE photo may download its own file: the single door still probes a cloud GIF.
        assert_eq!(
            gif_rotate_verdict_with(&gif_shot(&anim), 1, &cloud_store, 1, RotDoor::One, all_cloud),
            RotVerdict::Animated,
            "the single-photo door probes even a cloud-only GIF (an explicit action on one photo)"
        );
        // …a GIF already downloaded is probed by the batch as before…
        assert_eq!(
            gif_rotate_verdict_with(&gif_shot(&still), 0, &cloud_store, 1, RotDoor::Selection, |_| false),
            RotVerdict::Turn
        );
        // …and a GIF whose verdict is already banked needs no file at all, cloud or not.
        assert_eq!(
            gif_rotate_verdict_with(&gif_shot(&anim), 1, &cloud_store, 1, RotDoor::Selection, all_cloud),
            RotVerdict::Animated,
            "a known verdict is answered from the store, so the batch skips nothing it already knows"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// v1.0.0-rc (queue item 27, §2 R5 b — sheet 2.1 B2 b, OWNER RULING) — **ONE UNDO ENTRY FOR THE
    /// BATCH, AND ONE Ctrl+Z THAT REVERTS ALL OF IT.**
    ///
    /// The ruling's own words: *"Rotate acts on all selected with one Undo for the batch"*. A batch
    /// that pushed one `Rot` per shot would need N presses of Ctrl+Z and could flood the 500-entry
    /// cap from a single gesture — which is exactly why `Bulk` exists for the mark ops, and
    /// `BulkRot` is its rotation twin.
    ///
    /// FALSIFIER (L28): push three `push_undo_rot`s instead of one `push_undo_bulk_rot` and block 1
    /// reddens with `left: 3 right: 1` (the differential is written out below, so the two shapes are
    /// compared rather than described); drop the empty-list guard and block 3 reddens; return the
    /// PRIOR deltas from `apply_bulk_rot` instead of the current ones and block 2's redo mirror
    /// reddens by restoring the wrong turn.
    #[test]
    fn a_rotated_batch_is_one_undo_entry_and_one_ctrl_z() {
        let rot = support::RotState::new(false);
        let stack = RefCell::new(support::UndoRedo::default());
        let touched: RefCell<Vec<usize>> = RefCell::new(Vec::new());
        let invalidate = |i: usize| touched.borrow_mut().push(i);

        // Three shots, rotated one quarter-turn each — the plural door's own walk. Each turn names
        // its photo by the id it has in the list of three; `place` is where that photo stands.
        let names = ["a.jpg", "b.jpg", "c.jpg"];
        let ids = identity::test_ids(names.len());
        let place = |id: identity::ShotId| Some((ids.position_of(id)?, rot.row().folder));
        let mut turns: Vec<(String, identity::ShotId, u8)> = Vec::new();
        for (i, n) in names.iter().enumerate() {
            let (old, _new) = rot.rotate(n, i, 1);
            turns.push(((*n).to_string(), ids.id_at(i).expect("an id for each of the three"), old));
        }
        assert_eq!((rot.delta_of(0), rot.delta_of(1), rot.delta_of(2)), (1, 1, 1), "premise: three deltas moved");

        // ── (1) ONE SLOT. The differential is spelled out: the same three turns through the
        //        single-shot door consume three.
        support::push_undo_bulk_rot(&stack, 1, turns.clone());
        assert_eq!(stack.borrow().undo.len(), 1, "one gesture, one undo slot");
        let per_shot = RefCell::new(support::UndoRedo::default());
        for (n, i, d) in &turns {
            support::push_undo_rot(&per_shot, 1, n, *i, *d);
        }
        assert_eq!(per_shot.borrow().undo.len(), 3, "…against the three the single-shot door would push");

        // ── (2) ONE Ctrl+Z REVERTS ALL THREE, and the mirror it leaves re-applies them.
        let entry = stack.borrow_mut().undo.pop().map(|a| a.entry);
        let Some(support::UndoEntry::BulkRot { turns: recorded }) = entry else {
            panic!("the batch is ONE BulkRot entry")
        };
        let mirror = apply_bulk_rot(&recorded, &rot, &invalidate, &place);
        assert_eq!(
            (rot.delta_of(0), rot.delta_of(1), rot.delta_of(2)),
            (0, 0, 0),
            "one revert restored every prior delta"
        );
        assert_eq!(mirror.len(), 3, "…and the redo mirror carries all three");
        assert_eq!(*touched.borrow(), vec![0, 1, 2], "…each index invalidated exactly once");
        let back = apply_bulk_rot(&mirror, &rot, &invalidate, &place);
        assert_eq!(
            (rot.delta_of(0), rot.delta_of(1), rot.delta_of(2)),
            (1, 1, 1),
            "…and the redo re-applies the batch, from the CURRENT deltas the walk captured"
        );
        assert_eq!(back.len(), 3);

        // ── (3) A BATCH THAT TURNED NOTHING TAKES NO SLOT — `push_undo_bulk`'s own rule, because a
        //        step that changed nothing must not consume a cap slot or invalidate the redo branch.
        let empty = RefCell::new(support::UndoRedo::default());
        support::push_undo_bulk_rot(&empty, 2, Vec::new());
        assert!(empty.borrow().undo.is_empty(), "an empty batch is dropped, redo branch untouched");

        // ── (4) …and the pinned last-action row names the COUNT, like every other grouped act.
        assert_eq!(
            support::last_act_sentence(&support::UndoEntry::BulkRot { turns: turns.clone() }, "", 0, 0),
            "Rotated 3 photos"
        );
    }
    #[test]
    fn the_act_stamp_counter_never_repeats_itself() {
        let c = Cell::new(0u64);
        let draws: Vec<u64> = (0..1_000).map(|_| next_act_seq(&c)).collect();
        // STRICTLY increasing — the property `undo_arm`'s `>` comparisons need.
        assert!(
            draws.windows(2).all(|w| w[1] > w[0]),
            "every draw must be strictly greater than the last — `undo_arm` orders three histories              by comparing these numbers"
        );
        // …which makes them all distinct, i.e. ties are impossible rather than merely unlikely.
        let unique: std::collections::HashSet<u64> = draws.iter().copied().collect();
        assert_eq!(unique.len(), draws.len(), "no two acts may share a stamp");
        // PRE-increment: the first act of a session is 1, so `0` is free to mean "never stamped"
        // — which `DeleteRecord::seq`'s unwrap_or(0) fallback depends on losing every race.
        assert_eq!(draws[0], 1, "the first stamp is 1, leaving 0 as the never-stamped sentinel");
    }

    pub(super) fn ld(key: &str, dev: Option<&str>, origin: Option<(i32, i32)>, id: Option<u32>) -> support::LiveDisplay {
        support::LiveDisplay {
            ident: support::DisplayIdent { key: key.into(), name: key.into(), weak: false },
            device: dev.map(str::to_string),
            origin,
            native_id: id,
            group_paths: vec![key.to_string()],
        }
    }



    /// v0.8.151 (YELLOW-9) — **`current_monitor()` IS A SYSCALL, AND IT STOPPED RUNNING 62.5 TIMES
    /// A SECOND.**
    ///
    /// The probe fed the chrome-square classifier's `screen_w/h` and ran unconditionally on every
    /// tick, with the change-detect written AFTER the call — so it saved the two Slint property
    /// writes and none of the enumeration. This file's own comment 14 k lines up is why it matters:
    /// "`current_monitor()` is a syscall, and two separate visits could describe two DIFFERENT
    /// monitors mid-drag".
    ///
    /// The falsifier the finding asked for is the LAST row: the classifier must still see a monitor
    /// change within one `CHROME_SETTLE`, and it does BY CONSTRUCTION rather than by measurement —
    /// the backstop is half a settle, so two probes land inside every settle window even if all four
    /// change-terms stay false the whole time.
    ///
    /// FALSIFIER (L28): raise `MONITOR_PROBE_BACKSTOP` above `CHROME_SETTLE / 2` and the last row
    /// reddens; drop the `settling` term and row 3 reddens (a multi-step F11-exit resize would
    /// settle against a stale screen size).
    #[test]
    fn the_monitor_probe_asks_on_a_change_and_at_worst_twice_per_chrome_settle() {
        // 1) the first tick has no answer at all — always ask.
        assert!(monitor_probe_due(false, false, false, false, Duration::ZERO));
        // 2) a settled, motionless window asks nothing.
        assert!(!monitor_probe_due(true, false, false, false, Duration::from_millis(16)));
        // 3) each of the three free "something moved" terms forces a probe on its own tick.
        assert!(monitor_probe_due(true, true, false, false, Duration::ZERO), "window geometry moved");
        assert!(monitor_probe_due(true, false, true, false, Duration::ZERO), "a chrome settle is open");
        assert!(monitor_probe_due(true, false, false, true, Duration::ZERO), "the displays resolved");
        // 4) …and the backstop covers the case where none of them is true: a monitor swapped
        //    underneath a motionless window (a resolution change, a KVM, Win+P) still lands.
        assert!(!monitor_probe_due(true, false, false, false, MONITOR_PROBE_BACKSTOP - Duration::from_millis(1)));
        assert!(monitor_probe_due(true, false, false, false, MONITOR_PROBE_BACKSTOP));
        // 5) THE FINDING'S FALSIFIER, as a property rather than a run: two probes per settle window.
        assert!(
            MONITOR_PROBE_BACKSTOP * 2 <= CHROME_SETTLE,
            "the classifier's window is one CHROME_SETTLE of resize-quiet; the probe must sample it \
             at least twice ({MONITOR_PROBE_BACKSTOP:?} vs {CHROME_SETTLE:?})"
        );
    }

    // ───────────── M1 (v0.8.73): device-loss survival latch (GPU-free, pure logic) ─────────────

    /// The device-lost latch is ONE-SHOT: the first signal is actionable (log + prompt), every later
    /// one is swallowed (no double-log, no second prompt) — modelling the `Arc<AtomicBool>::swap(true)`
    /// the real callback performs. The latch is terminal (the shared device never recovers in-process),
    /// so it stays set forever.
    #[test]
    fn device_lost_latch_is_one_shot_and_terminal() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let lost = AtomicBool::new(false);
        // First loss → Latch (the actionable path: log the line, raise the restart prompt).
        assert_eq!(device_lost_action(lost.swap(true, Ordering::Relaxed)), DeviceLostAction::Latch);
        // Repeat signals (a stray second callback, or a poll-driven error storm) → Ignore.
        assert_eq!(device_lost_action(lost.swap(true, Ordering::Relaxed)), DeviceLostAction::Ignore);
        assert_eq!(device_lost_action(lost.swap(true, Ordering::Relaxed)), DeviceLostAction::Ignore);
        assert!(lost.load(Ordering::Relaxed), "latch is terminal — stays set (no shared-device recovery)");
    }

    /// v0.9.59 (S2 ruling 6): MAC_SCREEN now has two writers. The PRE-SHOW NSScreen probe seeds it
    /// provisionally (main screen — not necessarily the window's), and the POST-SHOW winit probe
    /// (the window's own monitor) must be able to override that seed; an authoritative value is
    /// never replaced, so the pre-v0.9.59 set-once guarantee survives where it mattered.
    /// FALSIFIERS (L28, at ASSERT granularity — v0.9.61 / J5 corrected these; the v0.9.59 wording
    /// named an assert that does NOT move):
    /// * drop the `incoming_authoritative &&` term (leaving `!cached_auth`) → the row that reddens
    ///   is `assert!(!mac_screen_replaces(Some(false), true, false), "first provisional wins over
    ///   later ones")`, which returns true. The `"provisional never overrides authoritative"` row
    ///   the old doc named does NOT move: its cached flag is already `true`, so `!cached_auth` is
    ///   false either way — naming it made the falsifier untrue in exactly the direction that
    ///   matters, since a reader checking the claim would have concluded the term was untested.
    /// * change the `None =>` arm to `false` → both `assert!(mac_screen_replaces(None, true, …))`
    ///   rows redden and nothing could ever populate the cache at all.
    /// * drop the `if !incoming_sane` early return → `assert!(!mac_screen_replaces(None, false,
    ///   true), "an insane probe is never cached")` reddens.
    #[test]
    fn mac_screen_seed_is_provisional_and_the_window_monitor_wins() {
        // Empty cache takes any SANE probe, from either source.
        assert!(mac_screen_replaces(None, true, false), "empty cache takes the pre-show seed");
        assert!(mac_screen_replaces(None, true, true), "empty cache takes the post-show probe");
        assert!(!mac_screen_replaces(None, false, true), "an insane probe is never cached");
        // The post-show window-monitor probe overrides the provisional main-screen seed…
        assert!(mac_screen_replaces(Some(false), true, true), "authoritative beats provisional");
        // …but nothing overrides an authoritative value, and a second seed never displaces the first.
        assert!(!mac_screen_replaces(Some(true), true, true), "authoritative is set-once");
        assert!(!mac_screen_replaces(Some(true), true, false), "provisional never overrides authoritative");
        assert!(!mac_screen_replaces(Some(false), true, false), "first provisional wins over later ones");
    }



    /// The out-of-memory line (the laptop's crash of 18 November 2026: its log said only "OUT OF MEMORY", so
    /// which request ran out was not known). It keeps today's start, then carries the error's whole text: its
    /// own words and every `source` below them (wgpu: the call, the object's label, the driver's words), on ONE
    /// line. Fails if `uncaptured_oom_line` stops walking `source` (the chain's lower texts go missing), keeps
    /// a line break (a second line), drops the cut, or changes the line's start.
    #[test]
    fn the_out_of_memory_line_carries_the_whole_error() {
        #[derive(Debug)]
        struct Leaf;
        impl std::fmt::Display for Leaf {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("Not enough memory left.\n  second line of the driver")
            }
        }
        impl std::error::Error for Leaf {}
        #[derive(Debug)]
        struct Context(Leaf);
        impl std::fmt::Display for Context {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("In Queue::write_buffer, label = 'Main Vertex Buffer'")
            }
        }
        impl std::error::Error for Context {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }
        let e = wgpu::Error::OutOfMemory { source: Box::new(Context(Leaf)) };
        let line = uncaptured_oom_line(&e, false);
        let start = "wgpu uncaptured OUT OF MEMORY — recovering (freeing VRAM, shrinking budgets)";
        assert!(line.starts_with(start), "the line starts as before: {line}");
        assert!(line.contains("Out of Memory"), "wgpu's own words: {line}");
        assert!(line.contains("In Queue::write_buffer, label = 'Main Vertex Buffer'"), "the call and the label: {line}");
        assert!(line.contains("Not enough memory left. | second line of the driver"), "the driver's words, its line break as ` | `: {line}");
        assert!(!line.contains('\n') && !line.contains('\r'), "one line: {line:?}");

        #[derive(Debug)]
        struct Long;
        impl std::fmt::Display for Long {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&"é".repeat(3000))
            }
        }
        impl std::error::Error for Long {}
        let long = uncaptured_oom_line(&wgpu::Error::OutOfMemory { source: Box::new(Long) }, false);
        let text = long.strip_prefix(start).expect("the start");
        assert!(text.chars().count() <= 820, "the error's text is cut at about 800 characters ({})", text.chars().count());
        assert!(text.chars().count() >= 780, "and not shorter ({})", text.chars().count());
    }

    /// THE LAPTOP LOG, A4: TRUE WORDS WHEN THE DEVICE IS ALREADY LOST. When the failing call lost the whole device, wgpu
    /// fires the device-lost callback inside it, before the error arrives, and no recovery runs: with the latch set the
    /// line says so in place of "recovering (...)"; its start "wgpu uncaptured OUT OF MEMORY — " and the whole error text
    /// keep their places. With the latch clear the line is today's, byte for byte (the row above pins its start).
    /// FALSIFIERS: ignore `lost` (the latch-set line says "recovering"); drop the error text from the lost line; change
    /// the start of the lost line.
    #[test]
    fn the_out_of_memory_line_says_when_the_device_was_already_lost() {
        #[derive(Debug)]
        struct Leaf;
        impl std::fmt::Display for Leaf {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("In CommandEncoder::finish, label = 'falcon-ui-flush' | Not enough memory left.")
            }
        }
        impl std::error::Error for Leaf {}
        let e = wgpu::Error::OutOfMemory { source: Box::new(Leaf) };
        let clear = uncaptured_oom_line(&e, false);
        let lost = uncaptured_oom_line(&e, true);
        let text = clear
            .strip_prefix("wgpu uncaptured OUT OF MEMORY — recovering (freeing VRAM, shrinking budgets) — ")
            .expect("latch clear: today's line");
        assert_eq!(
            lost,
            format!("wgpu uncaptured OUT OF MEMORY — the device was lost with it; no recovery; the restart prompt follows — {text}"),
            "latch set: the lost words, the start and the whole error text"
        );
        assert!(!lost.contains("recovering"), "{lost}");
        assert!(lost.contains("label = 'falcon-ui-flush' | Not enough memory left."), "{lost}");
    }



    /// 2026-10-25: smaller memory blocks everywhere but macOS. FALSIFIER: return Slint's default.
    #[test]
    fn the_device_gives_large_textures_exact_size_memory_blocks() {
        let hints = device_memory_hints();
        if cfg!(target_os = "macos") {
            assert!(matches!(hints, wgpu::MemoryHints::MemoryUsage));
        } else {
            assert!(matches!(hints, wgpu::MemoryHints::Manual { ref suballocated_device_memory_block_size }
                if *suballocated_device_memory_block_size == ((4 << 20)..(16 << 20))));
        }
    }

    // ── v0.9.12 (C2/M11): pinch-accumulator → zoom-step mapping (drives the macOS PinchGesture arm) ──
    #[test]
    fn pinch_zoom_steps_accumulates_and_carries_leftover() {
        let step = 0.04f32;
        // A sub-threshold delta emits NO step and carries the whole thing forward.
        let (s, left) = pinch_zoom_steps(0.0, 0.02, step, 32);
        assert_eq!(s, 0);
        assert!((left - 0.02).abs() < 1e-6, "sub-threshold delta is carried, not dropped");
        // Two sub-threshold events cross ONE notch (0.02 + 0.03 = 0.05 ≥ 0.04) and carry 0.01.
        let (s2, left2) = pinch_zoom_steps(left, 0.03, step, 32);
        assert_eq!(s2, 1, "cumulative magnification crosses one wheel-notch");
        assert!((left2 - 0.01).abs() < 1e-6, "the remainder above one step is carried");
        // Negative deltas zoom OUT (negative steps) with the same quantum.
        let (s3, _) = pinch_zoom_steps(0.0, -0.09, step, 32);
        assert_eq!(s3, -2, "0.09 of pinch-in = two zoom-out notches");
        // A monster delta is bounded by the cap (no unbounded loop) and the sign is preserved.
        let (s4, _) = pinch_zoom_steps(0.0, 100.0, step, 32);
        assert_eq!(s4, 32, "a huge burst is capped");
        // A non-positive step is a no-op guard (never spins), returning the accumulator unchanged.
        assert_eq!(pinch_zoom_steps(0.5, 0.5, 0.0, 32), (0, 0.5));
    }

    // ── v0.9.10 wave 2: the macOS screen-size cutover — pure scrub/tier derivation logic ──



    /// The cache-vs-fallback precedence: unset → fallback; set → the cached long side (max of axes).
    #[test]
    fn resolve_screen_long_prefers_cache_then_fallback() {
        assert_eq!(resolve_screen_long(None, SCRUB_DIM_MIN), SCRUB_DIM_MIN); // pre-probe fallback
        assert_eq!(resolve_screen_long(Some((3024, 1964)), SCRUB_DIM_MIN), 3024); // landscape probe
        assert_eq!(resolve_screen_long(Some((1964, 3024)), SCRUB_DIM_MIN), 3024); // rotated → same long
        assert_eq!(resolve_screen_long(Some((3840, 2160)), SCRUB_DIM_MIN), 3840);
    }

    /// The probe sanity guard: real physical sizes pass; None-shaped/garbage/absurd sizes are rejected
    /// so the fallback stays (>100 both axes, same spirit as the screen_logical_size guard).
    #[test]
    fn probe_is_sane_rejects_garbage_keeps_real_panels() {
        assert!(probe_is_sane(3024, 1964)); // the tester's panel
        assert!(probe_is_sane(3840, 2160));
        assert!(probe_is_sane(101, 101)); // just over the floor
        assert!(!probe_is_sane(0, 0)); // a None-ish monitor
        assert!(!probe_is_sane(100, 100)); // must be strictly > 100
        assert!(!probe_is_sane(3024, 50)); // one axis collapsed
        assert!(!probe_is_sane(40_000, 2000)); // absurdly wide → rejected
        assert!(!probe_is_sane(2000, 40_000)); // absurdly tall → rejected
    }

    /// End-to-end of the field defect + fix on the actual instrument (`bench_tiers`): on the R5 II
    /// 45 MP body (8216 px long), the PHANTOM 2048 screen brackets the DCT tiers at 1027/2054 — so the
    /// v0.9.9 tester saw stop 2054 labelled "Supersample" though 2054 is SUB-native on a 3024 panel;
    /// the probed TRUE 3024 screen brackets them at 2054/4108 (super = 4108, genuinely above native).
    #[test]
    fn bench_tiers_mis_tiers_on_the_phantom_screen_and_is_fixed_by_the_probe() {
        let long = mp_to_long_side(45); // 8216 px (R5 II 45 MP)
        assert_eq!(bench_tiers(long, SCRUB_DIM_MIN), (1027, 2054)); // phantom 2048 → the field mis-tier
        assert_eq!(bench_tiers(long, 3024), (2054, 4108)); // true panel → super above native (4108)
    }




    /// v0.8.38 (G6): every rebindable ACTION ships a DISTINCT default key — a duplicate would make
    /// dedup_keymap silently disable one at boot (the loser lands unbound). Guards the new
    /// "Toggle Review panel" default ('s') against colliding with an existing binding.
    #[test]
    fn action_default_keys_are_unique() {
        let mut seen: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        for (id, _label, key) in ACTIONS {
            if key.is_empty() {
                continue;
            }
            if let Some(prev) = seen.insert(key, id) {
                panic!("default key {key:?} is bound to both {prev:?} and {id:?}");
            }
        }
        assert_eq!(
            ACTIONS.iter().find(|(id, _, _)| *id == "selpanel").map(|(_, _, k)| *k),
            Some("s"),
            "the Selection-panel toggle ships its 's' default"
        );
    }

    /// v0.8.67 (D): the welcome panel's THE-KEYS column reads the LIVE keymap by MODEL INDEX
    /// (`root.keybinds[i].key` in main_window.slint — Slint has no find-by-id in expressions), and
    /// the model is built in ACTIONS order. This pins every index the panel uses, so a reorder of
    /// ACTIONS fails HERE with a pointer to the .slint consumer instead of silently mislabelling
    /// keycaps. If this test moves, update the welcome-panel indices in main_window.slint with it.
    #[test]
    fn welcome_panel_keybind_indices_pinned() {
        for (idx, id) in [
            (0usize, "rate1"),
            (1, "rate2"),
            (2, "rate3"),
            (3, "rate4"),
            (4, "rate5"),
            (6, "flag"),
            (7, "reject"),
            (8, "unflag"),
            (10, "compare"),
            (13, "zoom"),
            (14, "full"),
        ] {
            assert_eq!(ACTIONS[idx].0, id, "welcome panel expects ACTIONS[{idx}] == {id:?}");
        }
    }

    /// v0.8.77 (owner, two-mode BASIC section): pins the Cancel contract — the Edit-press
    /// snapshot restores EXACTLY the basics bindings that were live at Edit-press (including a
    /// Reset-then-Cancel sequence), and NEVER touches a CONTROLS binding changed in the same
    /// visit. Also pins the missing-entry fallback: an id absent from a hand-edited map
    /// snapshots as its token default (what the row displayed), so restore never invents "".
    #[test]
    fn basics_cancel_snapshot_restores_exactly() {
        let mut km: HashMap<String, String> = ACTIONS
            .iter()
            .chain(BASIC_ACTIONS)
            .map(|(id, _, d)| (id.to_string(), d.to_string()))
            .collect();
        km.insert("prev".into(), "Home".into()); // a pre-existing user rebind survives the round-trip
        km.remove("delete"); // hand-edited file: absent entry → snapshots as the "Del" default
        let snap = basics_snapshot(&km);
        // edit-mode churn: two basics captures, a reset-style overwrite, and a CONTROLS rebind
        km.insert("prev".into(), "End".into());
        km.insert("next".into(), "Tab".into());
        km.insert("delete".into(), "Space".into());
        km.insert("rate1".into(), "q".into());
        // Cancel = re-insert the snapshot (the on_basics_cancelled restore loop, verbatim)
        for (id, k) in &snap {
            km.insert(id.clone(), k.clone());
        }
        assert_eq!(km.get("prev").map(String::as_str), Some("Home"));
        assert_eq!(km.get("next").map(String::as_str), Some("Right"));
        assert_eq!(km.get("delete").map(String::as_str), Some("Del"));
        for (id, _, d) in BASIC_ACTIONS.iter().filter(|(id, _, _)| *id != "prev") {
            assert_eq!(km.get(*id).map(String::as_str), Some(*d), "basics id {id:?}");
        }
        assert_eq!(km.get("rate1").map(String::as_str), Some("q"), "CONTROLS rebind must survive a basics Cancel");
    }

    /// A minimal shot — only `name`/`kind` matter to the selection logic (it keys by name).
    pub(super) fn shot(id: usize, name: &str) -> Shot {
        Shot {
            id,
            name: name.to_string(),
            has_raw: true,
            has_jpg: true,
            raw: None,
            jpg: None,
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        }
    }

    /// select_start: opening a file (argv/drop/picker) must land on THAT file's shot, not index 0 —
    /// robust to the v0.4.5 split-shot naming (a JPG+TIFF stem yields two shots named `stem.ext`).
    #[test]
    fn select_start_lands_on_the_opened_file() {
        let with_file = |name: &str, file: &str| Shot {
            id: 0, name: name.to_string(), has_raw: false, has_jpg: true, raw: None,
            jpg: Some(PathBuf::from(format!("C:/photos/{file}"))), kind: SrcKind::Jpeg, cloud_placeholder: false,
            sniffed: None,
        };
        let shots = vec![
            with_file("weic2603c.jpg", "weic2603c.jpg"), // split JPG (id 0)
            with_file("weic2603c.tif", "weic2603c.tif"), // split TIFF (id 1)
            with_file("HWU_1", "HWU_1.JPG"),             // lone shot, bare-stem name (id 2)
        ];
        // Dropping the TIFF selects the TIFF — NOT index 0 (the bug: a bare-stem match hit the JPG).
        assert_eq!(select_start(&shots, &Some("weic2603c.tif".into())), 1);
        assert_eq!(select_start(&shots, &Some("weic2603c.jpg".into())), 0);
        // A lone shot whose NAME is the bare stem is still matched by its file.
        assert_eq!(select_start(&shots, &Some("HWU_1.JPG".into())), 2);
        // A folder drop (None) and an unknown file both fall back to 0.
        assert_eq!(select_start(&shots, &None), 0);
        assert_eq!(select_start(&shots, &Some("stranger.jpg".into())), 0);
    }

    // ── selection_map / apply_selection — the ratings persistence contract ──

    /// v0.3.61: the resume LRU lives in settings (folder→shot), and a virgin folder must NOT get a
    /// selection JSON (save_selection skips an empty map when no file exists — clean folders).
    #[test]
    fn resume_lru_and_clean_folders() {
        // LRU upsert / get / cap (v0.8.11: cap is now a parameter — 128 preserves the old behaviour)
        let mut lru: Vec<(String, String)> = Vec::new();
        lru_upsert(&mut lru, "C:/A", "HWU_1", 128);
        lru_upsert(&mut lru, "C:/B", "HWU_2", 128);
        lru_upsert(&mut lru, "C:/A", "HWU_9", 128); // update A in place (move to recent)
        assert_eq!(lru_get(&lru, "C:/A").as_deref(), Some("HWU_9"));
        assert_eq!(lru_get(&lru, "C:/B").as_deref(), Some("HWU_2"));
        assert_eq!(lru_get(&lru, "C:/missing"), None);
        for i in 0..200 {
            lru_upsert(&mut lru, &format!("C:/f{i}"), "x", 128);
        }
        assert!(lru.len() <= 128, "LRU stays capped, got {}", lru.len());

        // clean folders: an empty selection with no existing file writes NOTHING
        let dir = std::env::temp_dir().join("falcon_test_clean_folder");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        save_selection(&dir, &BTreeMap::new(), &BTreeMap::new(), &FolderAttrs::default()).expect("save empty");
        assert!(!dir.join(SELECTION_FILE).exists(), "no JSON for an un-culled folder");
        // v0.8.49 (owner rule 3): attrs ALONE never create the file either — sort/resume for a
        // clean folder stay in Falcon's own settings, the folder stays untouched.
        // v0.8.89: panel_min is an attr too — carried on a culled write, and (owner rule 3) never a
        // reason to CREATE the file on its own.
        let attrs = FolderAttrs { sort: Some("size.desc".into()), resume_shot: Some("HWU_1".into()), panel_min: Some((true, false, support::INFO_VIEW_STANDARD)) };
        save_selection(&dir, &BTreeMap::new(), &BTreeMap::new(), &attrs).expect("save attrs-only");
        assert!(!dir.join(SELECTION_FILE).exists(), "attrs alone must not create the JSON");
        // but a non-empty selection DOES write — and carries the attrs with it.
        let mut m = BTreeMap::new();
        m.insert("HWU_1".to_string(), Sel { rating: 3, flag: false, reject: false });
        save_selection(&dir, &m, &BTreeMap::new(), &attrs).expect("save culled");
        // (enqueue_write is synchronous in unit tests — no writer thread — same as the old asserts)
        assert!(dir.join(SELECTION_FILE).exists(), "JSON written once culled");
        let txt = std::fs::read_to_string(dir.join(SELECTION_FILE)).unwrap();
        let parsed: SelectionFile = serde_json::from_str(&txt).unwrap();
        assert_eq!(parsed.sort.as_deref(), Some("size.desc"), "the sort attr rides the culled write");
        assert_eq!(parsed.resume_shot.as_deref(), Some("HWU_1"));
        assert_eq!(parsed.info_min, Some(true), "v0.8.89: panel min-state rides the culled write too");
        assert_eq!(parsed.raw_min, Some(false));
        // v0.8.0: rotations ALONE (no cull) still create the file.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut rots = BTreeMap::new();
        rots.insert("HWU_2".to_string(), 1u8);
        save_selection(&dir, &BTreeMap::new(), &rots, &FolderAttrs::default()).expect("save rotations-only");
        assert!(dir.join(SELECTION_FILE).exists(), "JSON written for a rotations-only folder");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// v0.8.11 (F3 / task #16): the resume-position CAP — effective value (custom vs tier), the pure
    /// LRU trim, the 0=off clear, cap-honouring upsert, the load-time migration trim, and a round-trip
    /// (incl. an OLD file with the keys absent defaulting to cap 10 + trimming its bloat).
    #[test]
    #[expect(clippy::field_reassign_with_default, reason = "default-then-assign names only the fields this case sets")]
    fn resume_cap_trim_and_migration() {
        // eff_resume_cap: a custom > 0 overrides the tier; else the named preset (0 / 3 / 10).
        assert_eq!(eff_resume_cap(0, 0), 0); // Off preset
        assert_eq!(eff_resume_cap(0, 1), 3);
        assert_eq!(eff_resume_cap(0, 2), 10); // default
        assert_eq!(eff_resume_cap(50, 2), 50); // custom overrides the tier
        assert_eq!(eff_resume_cap(7, 0), 7); // custom overrides even the Off tier

        // trim keeps the most-recent (tail), evicting the oldest (front).
        let mut l: Vec<(String, String)> = (0..20).map(|i| (format!("d{i}"), "s".into())).collect();
        trim_resume_lru(&mut l, 10);
        assert_eq!(l.len(), 10);
        assert_eq!(l.first().unwrap().0, "d10", "d0..d9 evicted");
        assert_eq!(l.last().unwrap().0, "d19", "d10..d19 kept");

        // cap 0 = remember nothing: trim clears, and upsert neither records nor keeps anything.
        let mut l0 = vec![("a".to_string(), "x".to_string()), ("b".into(), "y".into())];
        trim_resume_lru(&mut l0, 0);
        assert!(l0.is_empty(), "cap 0 clears the list");
        lru_upsert(&mut l0, "c", "z", 0);
        assert!(l0.is_empty(), "cap 0 records nothing");

        // upsert honours the cap (LRU): after many inserts at cap 3, only the 3 most-recent survive.
        let mut l3: Vec<(String, String)> = Vec::new();
        for i in 0..10 {
            lru_upsert(&mut l3, &format!("f{i}"), "s", 3);
        }
        assert_eq!(l3.len(), 3);
        assert_eq!(lru_get(&l3, "f9").as_deref(), Some("s"), "newest kept");
        assert_eq!(lru_get(&l3, "f6"), None, "older-than-cap evicted");

        // MIGRATION: an OLD settings.json (no resume_cap_* keys) defaults to tier 2 (cap 10); the
        // load-time trim shrinks a pre-cap bloated last_viewed to 10.
        let mut old: Settings = serde_json::from_str("{}").expect("empty object deserialises");
        assert_eq!(old.resume_cap_tier, 2, "absent tier defaults to 10-folders");
        assert_eq!(old.resume_cap_custom, 0, "absent custom defaults to 0");
        old.last_viewed = (0..40).map(|i| (format!("d{i}"), "s".into())).collect();
        let cap = eff_resume_cap(old.resume_cap_custom, old.resume_cap_tier) as usize;
        trim_resume_lru(&mut old.last_viewed, cap);
        assert_eq!(old.last_viewed.len(), 10, "migration trims bloat to the default cap");

        // round-trip: an explicit tier + custom survive serialize → deserialize.
        let mut s = Settings::default();
        s.resume_cap_tier = 1;
        s.resume_cap_custom = 42;
        let j = serde_json::to_string(&s).expect("serialise");
        let back: Settings = serde_json::from_str(&j).expect("deserialise");
        assert_eq!(back.resume_cap_tier, 1);
        assert_eq!(back.resume_cap_custom, 42);
    }

    /// C1 audit ORANGE fix (v0.8.64): support::RAW_EXTS used to be a hand-typed 10-entry copy of
    /// falcon-decode's 18-entry RAW_EXTS (M16 added 8 formats there and the native-side mirror
    /// silently went stale — the Open-dialog filters and the RAW association family both missed
    /// iiq/3fr/x3f/nrw/crw/mrw/erf/sr2 even though drag-drop/argv could already decode them).
    /// support::RAW_EXTS is now `pub(crate) use falcon_decode::RAW_EXTS;` — a re-export, not a
    /// copy — so this test pins that the two are IDENTICAL (same slice, same order) and can never
    /// drift apart again. If this ever fails, someone re-introduced a hand-mirrored copy.
    #[test]
    fn support_raw_exts_is_falcon_decode_raw_exts() {
        assert_eq!(
            crate::support::RAW_EXTS,
            falcon_decode::RAW_EXTS,
            "support::RAW_EXTS must be the SAME list as falcon_decode::RAW_EXTS (re-export, not a copy)"
        );
        assert_eq!(crate::support::RAW_EXTS.len(), 18, "all 18 falcon-decode RAW exts must reach the picker + RAW assoc family");
        for ext in ["iiq", "3fr", "x3f", "nrw", "crw", "mrw", "erf", "sr2"] {
            assert!(
                crate::support::RAW_EXTS.contains(&ext),
                "M16 addition `{ext}` must reach the Open-dialog filter + RAW association family"
            );
        }
    }

    /// v0.9.11 (traffic lights): the immersive ⇄ OS-fullscreen ownership decision — the full
    /// (direction × os-fullscreen × owns) table for the green-button composition. Pure fn, so the
    /// Mac semantics are pinned on the Windows dev box.
    #[test]
    fn immersive_fs_ownership_table() {
        use FsAction::*;
        // ENTER from a normal window: request fullscreen, own it (F starts immersive-owned FS).
        assert_eq!(immersive_fs_transition(true, false, false), (Request, true));
        // ENTER inside green-button fullscreen: chrome-only — the user's fullscreen is not ours.
        assert_eq!(immersive_fs_transition(true, true, false), (None, false));
        // ENTER with a stale owns=true (defensive; exit/reconciliation always clear it): the
        // CURRENT OS state decides — a standing fullscreen is never re-requested.
        assert_eq!(immersive_fs_transition(true, true, true), (None, false));
        assert_eq!(immersive_fs_transition(true, false, true), (Request, true));
        // EXIT owning a standing fullscreen: tear down exactly what we started.
        assert_eq!(immersive_fs_transition(false, true, true), (Release, false));
        // EXIT not owning: the green-button fullscreen stays standing, chrome returns inside it.
        assert_eq!(immersive_fs_transition(false, true, false), (None, false));
        // EXIT after the OS already left fullscreen (raced external end): nothing to release,
        // whatever the stale owns said — set_fullscreen(None) on a windowed NSWindow is never sent.
        assert_eq!(immersive_fs_transition(false, false, false), (None, false));
        assert_eq!(immersive_fs_transition(false, false, true), (None, false));
    }

    /// v0.9.63 (B-R5-2, [VD]): WHAT F MEANS. The tester's report — "pressing f when in full screen
    /// (via green light) did not return to normal window" — is exactly the third row: not immersive,
    /// window fullscreen. Under the old model that state read as "enter immersive", the composition
    /// rule made the enter chrome-only, and the window stayed fullscreen for ever while F silently
    /// became a chrome key. It is `LeaveForeign` now, and F means what its menu row says.
    ///
    /// Note the table has FOUR rows, not three: `immersive && !os_fullscreen` is reachable — the OS
    /// can end a fullscreen without us (a Space swipe, ⌃⌘F) and the tick's reconciliation only
    /// notices at its next 4 Hz poll — and in that window F must still be a plain immersive Exit,
    /// which restores the chrome and leaves nothing to release (`immersive_fs_transition`'s own
    /// `(None, false)` row above covers the release half).
    ///
    /// FALSIFIER (assert granularity): make the fn read `immersive` last (test `os_fullscreen`
    /// first) and the `"immersive over a fullscreen that already ended"` row flips to LeaveForeign,
    /// which would send `set_fullscreen(None)` at a windowed NSWindow and leave the chrome hidden;
    /// drop the `os_fullscreen` arm entirely (return Enter) and the tester's row reddens by name.
    #[test]
    fn the_f_key_means_fullscreen_whoever_started_it() {
        use FKeyIntent::*;
        // A normal window: F goes fullscreen. Unchanged.
        assert_eq!(mac_f_key_intent(false, false), Enter);
        // Falcon's own immersive: F comes back out. Unchanged.
        assert_eq!(mac_f_key_intent(true, true), Exit);
        // THE REPORT: green-button / ⌃⌘F / Spaces fullscreen, Falcon's chrome still showing.
        assert_eq!(
            mac_f_key_intent(false, true),
            LeaveForeign,
            "F in a fullscreen nobody in Falcon owns must return the window, not hide the chrome"
        );
        // Immersive over a fullscreen that already ended externally (pre-reconciliation window):
        // still a plain Exit — restore the chrome, release nothing.
        assert_eq!(
            mac_f_key_intent(true, false),
            Exit,
            "immersive over a fullscreen that already ended is an ordinary exit, never a release"
        );
    }

    /// v0.9.69 (OWNER RULING §8b item 2 — THE WELCOME HOLE): WHICH SCREENS HAVE NO PHOTOGRAPH.
    ///
    /// The owner's semantics are "F on welcome = plain chrome-up fullscreen", and the whole defect
    /// was that the code read "welcome" as one flag when Falcon has two photo-less screens. The
    /// tester's — modal closed, no folder open — was the one the arm did not cover, so F entered
    /// IMMERSIVE there: chrome down over nothing, which is the reported "no bar, no lights".
    ///
    /// v0.9.69 TAIL (T1): …AND WHETHER ONE IS ALREADY RUNNING. `immersive && empty_state` is a
    /// reachable, persistent state — cull the last shot, or open an empty folder from Open Recent in
    /// the fullscreen menu bar — and this arm sits ABOVE the `mac_f_key_intent` dispatch, so without the third term
    /// it won over `Exit` and left a windowed, chrome-down Falcon over the empty card.
    ///
    /// THE FALSIFIERS:
    ///   * drop `empty_state` (v0.9.68's bytes verbatim) → the tester's row reddens. This is the
    ///     round's first red-first row and it failed on the pre-fix tree by name.
    ///   * drop `!immersive` (v0.9.69's bytes verbatim) → the two immersive rows redden. That is the
    ///     tail's own recorded red.
    ///   * drop `welcome_open` → the onboarding row reddens (v0.9.67's ruling (ii) undone).
    ///   * return `true` unconditionally → the photo row reddens, and its field consequence is F
    ///     never entering immersive again — the key's whole purpose on a photograph.
    #[test]
    fn f_on_a_photoless_screen_is_plain_chrome_up_fullscreen() {
        assert!(!mac_plain_fullscreen_arm(false, false, true, true), "the Library shows its roll over an empty photo view");
        assert!(mac_plain_fullscreen_arm(false, true, true, true), "the welcome guide stays in charge");
        assert!(mac_plain_fullscreen_arm(false, true, true, false), "the onboarding modal: nothing to immerse in");
        assert!(
            mac_plain_fullscreen_arm(false, false, true, false),
            "THE TESTER'S SCREEN: modal closed, no folder open — still no photograph to immerse in"
        );
        assert!(
            mac_plain_fullscreen_arm(false, true, false, false),
            "the guide reopened over an open folder is still a modal with no stage behind it"
        );
        assert!(
            !mac_plain_fullscreen_arm(false, false, false, false),
            "a photograph on the stage: F is the ordinary immersive toggle, untouched"
        );
        // v0.9.69 tail T1 RED-FIRST: immersive + the stage going empty under it (cull the last shot,
        // or open an empty folder from the fullscreen menu bar) is a REACHABLE PERSISTENT state, and
        // in it F must reach the intent dispatch so `Exit` can clear BOTH facts.
        assert!(
            !mac_plain_fullscreen_arm(true, false, true, false),
            "immersive over an emptied stage: F must EXIT immersive, not strand a chrome-down window"
        );
        assert!(
            !mac_plain_fullscreen_arm(true, true, true, false),
            "…and the same with the guide up: a live immersive always reaches the intent dispatch"
        );
        // …and what that arm then produces is §8b's MAXIMIZE workspace: `immersive` stays false, so
        // the posture is `Held` — Falcon's bar, its lights, every button live. The composition is
        // the point: this predicate only matters because of what the posture table does next.
        assert_eq!(
            support::mac_cluster_posture(true, false),
            support::MacClusterPosture::Held,
            "F on a photo-less screen leaves immersive false, and a chrome-up fullscreen holds the lights in our bar"
        );
    }


    /// v0.9.67 (fix tail, O2b — the spec §2(d) falsifier the round shipped without): THE TRANSITION
    /// LATCH'S TWO CLEARS, their ORDER, and the 1.5 s bound. Three defects live in this one table:
    ///
    ///   R2 — the target must be the arming site's own intent, not `immersive`. The welcome arm
    ///     enters OS fullscreen and leaves `immersive` false deliberately, so a latch that inferred
    ///     `target = immersive` waited for `os_fs == false` while the window went fullscreen: F was
    ///     swallowed for 1.5 s and the timeout then logged a failure about a transition that landed.
    ///     The `target_fs = true` rows below are that arm, and they clear as LANDED.
    ///   O1 — the in-band answer is asked FIRST. v0.9.67 (d) hoisted the timeout above the poll to
    ///     un-nest it (correctly: a time-based escape hatch must not need the read whose absence it
    ///     survives), which handed it the boundary tick — a transition landing exactly at the
    ///     deadline was cleared as a TIMEOUT and logged as one.
    ///   L43 — the latch is a live-but-irreversible latch: it gates the F key, so it must have an
    ///     un-set route that does not depend on anything outside our control. `None` = no reading
    ///     this tick, and the timeout still fires.
    ///
    /// FALSIFIERS: swap the two arms (test elapsed first) and the boundary row reddens; read the
    /// target from `immersive` instead of the latch (i.e. pass `false` where the welcome arm passes
    /// `true`) and the welcome-enter row reddens as a timeout; change `>` to `>=` or move the
    /// constant and the "exactly at the bound is not yet overdue" row reddens; make the `None` case
    /// hold forever and the wedge row reddens.
    #[test]
    fn the_transition_latch_clears_on_the_target_it_was_given() {
        use LatchVerdict::*;
        // ── R2: the welcome arm. os_fs true, `immersive` false — and it LANDED. Under the old
        // inference this row was the bug: target=false, so the in-band clear could never fire.
        assert_eq!(
            imm_latch_verdict(20, Some(true), true),
            ClearLanded,
            "a welcome-screen F that reached fullscreen has landed, whatever `immersive` says"
        );
        // The photo arms, unchanged in behaviour: enter targets fullscreen, exit targets windowed.
        assert_eq!(imm_latch_verdict(20, Some(true), true), ClearLanded);
        assert_eq!(imm_latch_verdict(20, Some(false), false), ClearLanded);
        // Still in flight: the OS has not reached the target and we are inside the bound.
        assert_eq!(imm_latch_verdict(20, Some(false), true), Hold);
        assert_eq!(imm_latch_verdict(20, Some(true), false), Hold);
        // No reading this tick (poll not due, or `with_winit_window` gave nothing) → Hold, early…
        assert_eq!(imm_latch_verdict(20, None, true), Hold);
        // …but NEVER for ever: the timeout does not consult the read it exists to survive (L43).
        assert_eq!(
            imm_latch_verdict(IMM_LATCH_TIMEOUT_MS + 1, None, true),
            ClearTimeout,
            "a latch with no readings at all must still un-wedge the F key"
        );
        // ── O1: THE BOUNDARY TICK. Overdue AND landed — the in-band answer wins, so the log stays
        // honest. This row is the whole of O1; with the arms swapped it reads ClearTimeout.
        assert_eq!(
            imm_latch_verdict(IMM_LATCH_TIMEOUT_MS + 500, Some(true), true),
            ClearLanded,
            "a transition that landed must never be reported as a timeout, however late"
        );
        // ── the 1.5 s bound itself, pinned at the edge: `>` not `>=`.
        assert_eq!(IMM_LATCH_TIMEOUT_MS, 1500, "the owner's no-hangs bound");
        assert_eq!(imm_latch_verdict(IMM_LATCH_TIMEOUT_MS, Some(false), true), Hold);
        assert_eq!(imm_latch_verdict(IMM_LATCH_TIMEOUT_MS + 1, Some(false), true), ClearTimeout);
    }

    // ── PLATFORM-SHAPED TEST ROWS: the standing convention (v0.8.117, F14) ─────────────────────
    // This `mod tests` is `#[cfg(test)]` only, and the repo has TWO trunks: main (Windows) and
    // macos-prototype (Mac). A row whose INPUT is platform-shaped — a Windows drive path, a Unix
    // absolute path, a backslash literal — cannot hold on the other one. `Path::new(r"D:\a\b\c")` is
    // FIVE components on Windows and ONE on Unix (a backslash is an ordinary filename character
    // there), so `hud_dir`'s component count — and everything composed from it — answers differently.
    // Parameterising the JOIN with `MAIN_SEPARATOR` does NOT make such a row portable: the separator
    // is the output, the drive path is the input.
    // THE RULE: cfg-gate the row to the platform its input describes, and add a TWIN on the other
    // trunk driven from that platform's own input wherever the behaviour exists there (main's Windows
    // rows below; the branch's `hud_dir_keeps_unix_root_through_elision` and the merge's
    // `hud_path_tiers_..._unix` are their twins). A row that is platform-INDEPENDENT — pure
    // arithmetic, enum folds, message composition — stays ungated and runs on both, which is most of
    // this module and is why `cargo test` is worth running on the Mac at all.

    /// H6 (v0.7.2): the title-bar HUD path shortener — drive + the nearest TWO layers; short paths whole.
    #[test]
    #[cfg(windows)] // drive-path INPUT (see the convention above); the Unix twin is on the Mac trunk
    fn hud_dir_shortens_to_drive_plus_two_layers() {
        use std::path::Path;
        assert_eq!(hud_dir(Path::new(r"D:\a\b\1-1-2026Photos\101CANON")), r"D:\…\1-1-2026Photos\101CANON");
        assert_eq!(hud_dir(Path::new(r"D:\photos\101CANON")), r"D:\photos\101CANON"); // already short -> full
        assert_eq!(hud_dir(Path::new(r"D:\101CANON")), r"D:\101CANON");
    }

    /// v0.9.11 rider: Unix ABSOLUTE paths keep their leading root through elision. Their anchor is
    /// RootDir alone (no Prefix), which the component filter drops — pre-fix the elided form
    /// rendered rootless ("Users/…/RAW/097", reading like a RELATIVE path) while the short branch
    /// kept the root, an inconsistent pair on the same chip. Joins use MAIN_SEPARATOR, so the
    /// expectations are composed with it and the test pins the SAME behavior on both dev OSes
    /// (`/` parses as a root on Windows too). Windows drive paths are pinned byte-identical above.
    #[test]
    fn hud_dir_keeps_unix_root_through_elision() {
        use std::path::{Path, MAIN_SEPARATOR as S};
        // 5 layers → elide, root preserved: "/Users/…/RAW/097" (on macOS; '\'-joined on Windows).
        assert_eq!(
            hud_dir(Path::new("/Users/ab/Pictures/RAW/097")),
            format!("{S}Users{S}…{S}RAW{S}097")
        );
        // External volume, 4 layers → elide, root preserved.
        assert_eq!(
            hud_dir(Path::new("/Volumes/T7/2026/097CANON")),
            format!("{S}Volumes{S}…{S}2026{S}097CANON")
        );
        // ≤ 3 layers → full display() output, root untouched (the pre-existing branch).
        assert_eq!(hud_dir(Path::new("/Users/ab/Downloads")), "/Users/ab/Downloads");
    }

    /// v0.8.117 (F14) — THE UNIX TWIN of `hud_path_tiers_keep_the_filename_in_the_middle`.
    ///
    /// The Windows row below is `#[cfg(windows)]` because its INPUT is a drive path, which is FIVE
    /// components on Windows and ONE on Unix — parameterising the JOIN with MAIN_SEPARATOR does not
    /// make it portable (see the convention above). This is the other half: the SAME three-tier
    /// grammar driven from THIS trunk's own input, the one `hud_dir_keeps_unix_root_through_elision`
    /// already uses, so `cargo test` on the Mac exercises the pill's composition rather than
    /// skipping it. It is the reason the v0.9.47 merge note's claim — that the Windows row "asserts
    /// the Mac string on a Mac" — is now true of something.
    ///
    /// Literal `/` throughout rather than MAIN_SEPARATOR: under `cfg(unix)` they are the same
    /// character, and writing it out is what makes the expectation readable as the Mac pill's
    /// actual text.
    ///
    /// FALSIFIER (L28): drop the v0.9.11 rootless-absolute guard in `hud_dir` and the FULL and
    /// FOLDER rows fail — the pill would render "Users/…/RAW/097", which reads as a relative path.
    /// Drop the v0.8.117 trailing-separator trim and the ROOT row fails on `//IMG_0001.HEIC`.
    #[test]
    #[cfg(unix)] // Unix-absolute INPUT (see the convention above); the Windows twin is below
    fn hud_path_tiers_keep_the_filename_in_the_middle_unix() {
        use std::path::Path;
        let (full, mid, dir) =
            support::hud_path_tiers(Path::new("/Users/ab/Pictures/RAW/097"), "IMG_0001.HEIC");
        // FULL: the elided folder — root preserved (v0.9.11) — then the separator and the name.
        assert_eq!(full, "/Users/…/RAW/097/IMG_0001.HEIC");
        // MIDDLE: the folder collapses to the app's own elision mark; the NAME survives whole.
        assert_eq!(mid, "…/IMG_0001.HEIC");
        assert!(!mid.contains("097"), "…and it carries no folder component to jitter with");
        // NARROWEST: the folder alone.
        assert_eq!(dir, "/Users/…/RAW/097");
        assert!(!dir.contains("IMG_0001.HEIC"));
        // A SHORT folder is not elided by hud_dir, and the tiers follow it.
        let (full2, mid2, dir2) = support::hud_path_tiers(Path::new("/Users/ab/Downloads"), "a.jpg");
        assert_eq!(full2, "/Users/ab/Downloads/a.jpg");
        assert_eq!(mid2, "…/a.jpg");
        assert_eq!(dir2, "/Users/ab/Downloads");
        // v0.8.117 (F10): a photo AT THE ROOT. `hud_dir` returns the display form, which IS the
        // separator here — so the FULL arm must not add a second one.
        let (full3, mid3, dir3) = support::hud_path_tiers(Path::new("/"), "IMG_0001.HEIC");
        assert_eq!(full3, "/IMG_0001.HEIC", "a photo at the filesystem root renders ONE separator");
        assert_eq!(mid3, "…/IMG_0001.HEIC");
        assert_eq!(dir3, "/", "the folder tier keeps the root itself");
    }

    /// v0.8.116 (D-A, owner ruling): the pill's THREE renderings, composed together.
    ///
    /// The grammar, not the metrics — which string each tier IS. The UI decides between them by
    /// measuring (see the `path-shown` binding + the `the_path_pill_keeps_the_filename_through_a_middle_tier`
    /// rig row); this pins that the middle tier really does carry the whole filename, that the full
    /// tier is byte-identical to the pre-v0.8.116 composition, and that all three agree about the
    /// platform separator.
    ///
    /// FALSIFIER (L28): compose the middle tier from the folder's last component instead of the "…"
    /// mark and the middle row fails — the pill would re-acquire the per-shot width jitter the tier
    /// ladder exists to kill, and the tier would stop being distinguishable from a short full path.
    /// Drop the separator from the middle tier and it reads as a filename with a stray leading
    /// ellipsis rather than a path. Change the `full` arm at all and the FIRST row fails: it is the
    /// v0.8.60 composition verbatim, and the folder-level callers still render it.
    ///
    /// v0.8.117 (F10): …plus the ROOT row. A photo whose parent IS a filesystem root takes `hud_dir`'s
    /// short branch, which returns `Path::display()` — and that form carries the root separator, so
    /// the FULL arm's join doubled it (`D:\\IMG_0001.JPG`). Pre-existing since v0.8.60 rather than a
    /// regression, but v0.8.116 moved the composition into this named, tested function without a root
    /// row, so the test's "the v0.8.60 composition, unchanged" claim was blessing the defect.
    /// FALSIFIER: drop the trailing-separator trim in `hud_path_tiers` and the root row fails on the
    /// doubled separator, while every other row is byte-identical (no other input ends in one).
    #[test]
    #[cfg(windows)] // drive-path INPUT (see the convention above); the Unix twin is on the Mac trunk
    fn hud_path_tiers_keep_the_filename_in_the_middle() {
        use std::path::{Path, MAIN_SEPARATOR as S};
        let (full, mid, dir) =
            support::hud_path_tiers(Path::new(r"D:\a\b\1-1-2026Photos\101CANON"), "HWU_7812.CR3");
        // FULL: hud_dir + the platform separator + the name — the v0.8.60 composition, unchanged.
        assert_eq!(full, format!(r"D:\…\1-1-2026Photos\101CANON{S}HWU_7812.CR3"));
        // MIDDLE: the folder collapses to the app's own elision mark; the NAME survives whole.
        assert_eq!(mid, format!("…{S}HWU_7812.CR3"));
        assert!(mid.contains("HWU_7812.CR3"), "the middle tier's whole purpose is the filename");
        assert!(!mid.contains("101CANON"), "…and it carries no folder component to jitter with");
        // NARROWEST: the folder alone — the pill's pre-v0.7.5 content, with the name delegated to the
        // EXIF panel (the owner's own reason for allowing this tier).
        assert_eq!(dir, r"D:\…\1-1-2026Photos\101CANON");
        assert!(!dir.contains("HWU_7812.CR3"));
        // A SHORT folder is not elided by hud_dir, and the tiers follow it.
        let (full2, mid2, dir2) = support::hud_path_tiers(Path::new(r"D:\photos"), "a.jpg");
        assert_eq!(full2, format!(r"D:\photos{S}a.jpg"));
        assert_eq!(mid2, format!("…{S}a.jpg"));
        assert_eq!(dir2, r"D:\photos");
        // v0.8.117 (F10): a photo AT A ROOT. `hud_dir` returns the display form, which carries the
        // root separator — so the FULL arm must not add a second one.
        let (full3, mid3, dir3) = support::hud_path_tiers(Path::new(r"D:\"), "IMG_0001.JPG");
        assert_eq!(full3, r"D:\IMG_0001.JPG", "a photo at a drive root renders ONE separator");
        assert_eq!(mid3, format!("…{S}IMG_0001.JPG"));
        assert_eq!(dir3, r"D:\", "the folder tier keeps the root form — bare `D:` names a different place");
    }

    /// Custom output gamut (#76): auto-detect returns a real, on-disk .icc/.icm on a machine that has a
    /// display profile assigned (skips gracefully where none is — CI / a fresh VM). Exercises the
    /// GetICMProfileW plumbing end to end.
    ///
    /// v0.8.100 (A3): also runs the HINTED path. This is a UI-free test module (no window), so the
    /// hint is synthesised.
    ///
    /// v0.8.104 (Round-A C6/C11) narrowed the claim to the legacy arm, because the MODERN arm still
    /// degraded positionally — an origin matching no active source fell to the desktop origin, so an
    /// unmatchable hint could still answer with the primary's profile through that arm.
    ///
    /// v0.8.105 (W11) CLOSES that, so the end-to-end rule is unqualified again and this test states
    /// it: a hint that cannot be honoured yields NOTHING. Both arms refuse — the modern one because
    /// `pick_modern_source` finds no source with that device name (or, for an origin-only hint, no
    /// source at that position), the legacy one because `gdi_fallback_target` refuses a resolved hint
    /// it cannot aim. The pure decisions are pinned in `support::display_colour_detect::tests::display_pick_tests`; this is the
    /// end-to-end row on real Win32.
    ///
    /// v0.8.193 (E2): it now MEASURES the mode too, and asserts the MODERN arm answers by itself on
    /// a display that is in SDR — the arm the legacy `GetICMProfileW` fallback could otherwise stand
    /// in for without anything noticing (which is exactly what happened between v0.8.100 and
    /// v0.8.192). In WCG/HDR it skips and says so: there the SDR association is not what Auto-detect
    /// arms, and a silent modern arm would be correct. The SUBTYPE itself is pinned in
    /// `support::display_colour_detect::tests::advanced_colour_tests::the_modern_arm_reads_the_displays_sdr_association_not_its_hdr_one`,
    /// which carries this round's corrected `CPST_NONE` measurement.
    #[cfg(windows)]
    #[test]
    fn monitor_icc_autodetect_is_a_real_profile() {
        use support::{DisplayColorMode, DisplayHint};
        // v0.8.193: the MODERN arm alone, so the legacy fallback cannot stand in for it.
        let (modern, mode) = support::detect_monitor_sdr_and_mode(&DisplayHint::default());
        eprintln!("display colour mode on this machine: {}", mode.label());
        if mode == DisplayColorMode::Sdr {
            assert!(
                modern.is_some(),
                "v0.8.193: this display is in SDR, so the MODERN per-display association \
                 (CPST_STANDARD_DISPLAY_COLOR_MODE) must answer — a None here is the CPST_NONE \
                 defect, which left Auto-detect leaning entirely on the legacy GetICMProfileW arm"
            );
        } else {
            eprintln!(
                "skipped the modern-arm assertion: this display is in {} — the SDR association is \
                 not what Auto-detect arms there",
                mode.label()
            );
        }
        match detect_monitor_icc(DisplayHint::default()) {
            Some(p) => {
                assert!(p.exists(), "detected profile should exist: {}", p.display());
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                assert!(ext == "icc" || ext == "icm", "expected .icc/.icm, got {}", p.display());
                let nowhere = detect_monitor_icc(DisplayHint {
                    origin: Some((-99_999, -99_999)),
                    device: None,
                    native_id: None,
                });
                assert!(
                    nowhere.is_none(),
                    "v0.8.105 (W11): a RESOLVED hint that matches no active display must return \
                     NOTHING from both arms — never a different display's profile, and no longer \
                     the primary's by positional degrade (got {nowhere:?} while this machine's own \
                     answer is {})",
                    p.display()
                );
                // …and a hint naming a device that does not exist is refused the same way, through
                // the arm the device name now steers.
                let unknown = detect_monitor_icc(DisplayHint {
                    origin: Some((0, 0)),
                    device: Some(r"\\.\DISPLAY99".into()),
                    native_id: None,
                });
                assert!(unknown.is_none(), "an unmatchable DEVICE NAME must refuse too: {unknown:?}");
            }
            None => eprintln!("skipped: no monitor colour profile assigned on this machine"),
        }
    }

    /// v0.8.106 (Round-A final check): the POSITIVE W11 row. Every assertion W11 shipped is a
    /// refusal, so nothing pinned that a REAL hint RESOLVES — a modern arm that refused
    /// unconditionally would have passed the whole suite, and single-monitor Auto-detect would just
    /// say "couldn't detect" forever with no test objecting.
    ///
    /// Two claims, on this machine's live display configuration:
    ///   1. **the premise.** `main.rs::monitor_device_name` (`MONITORINFOEXW.szDevice`, what the
    ///      window hint carries) returns the SAME string as the primary source's
    ///      `DISPLAYCONFIG_SOURCE_DEVICE_NAME.viewGdiDeviceName` (what `pick_modern_source` matches).
    ///      The whole modern arm rests on that identity and nothing tested it. Case-insensitive,
    ///      because the matcher is.
    ///   2. **end to end.** A hint built from that REAL name resolves to the primary source
    ///      (`ModernSource::At(primary)`, asserted directly so the row has teeth even on a machine
    ///      with no profile assigned) and `detect_monitor_icc` answers IDENTICALLY to the empty hint
    ///      — same profile, or the same honest `None`.
    ///
    /// NOT VACUOUS: the source list is counted and asserted non-empty before anything is claimed, the
    /// primary's device name is asserted readable (a `DisplayConfigGetDeviceInfo` failure is exactly
    /// the silent-degrade-to-Refuse mode this row exists to catch), and the skips below are the only
    /// exits — each printing why.
    ///
    /// FALSIFIER (L28): make `pick_modern_source` return `Refuse` for every non-empty hint (the
    /// unconditional-refusal regression) and claim 2 fails; feed the matcher a case-SENSITIVE compare
    /// and claim 2 fails on any Windows that reports the two names in different cases; break
    /// `monitor_device_name` (e.g. return the monitor's friendly name) and claim 1 fails.
    #[cfg(windows)]
    #[test]
    fn monitor_icc_autodetect_resolves_this_machines_own_display() {
        use support::{pick_display_source, pick_modern_source, DisplayHint, ModernSource};
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};

        let (devices, positions, _ids) = support::active_display_sources();
        if positions.is_empty() {
            eprintln!("skipped: QueryDisplayConfig reported no active display source (headless session)");
            return;
        }
        assert_eq!(
            devices.len(),
            positions.len(),
            "the enumeration must be index-aligned — {} device names for {} source positions",
            devices.len(),
            positions.len()
        );
        // The source the EMPTY hint reads (desktop origin, else the first) — the one both halves
        // below must agree on.
        let primary = pick_display_source(&positions, None).expect("a non-empty source list has a pick");
        let Some(name) = devices[primary].clone() else {
            panic!(
                "DisplayConfigGetDeviceInfo gave the primary source (#{primary} @ {:?}) no GDI device \
                 name — every hinted Auto-detect on this machine degrades to Refuse. Sources: {devices:?}",
                positions[primary]
            );
        };

        // (1) the premise: szDevice == viewGdiDeviceName.
        let hmon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        match monitor_device_name(hmon.0 as isize) {
            Some(sz) => assert!(
                sz.eq_ignore_ascii_case(&name),
                "the hint's device name ({sz}) and the source's viewGdiDeviceName ({name}) must be \
                 the same string — the modern arm matches one against the other"
            ),
            None => eprintln!("note: GetMonitorInfoW gave no szDevice for the primary — premise row skipped"),
        }

        // (2) end to end: a REAL name resolves, and answers exactly as the empty hint does.
        let hint = DisplayHint {
            origin: Some(positions[primary]),
            device: Some(name.clone()),
            native_id: None,
        };
        assert_eq!(
            pick_modern_source(&devices, &positions, &hint),
            ModernSource::At(primary),
            "a hint carrying this machine's own device name ({name}) must RESOLVE, not refuse"
        );
        let hinted = detect_monitor_icc(hint);
        let blind = detect_monitor_icc(DisplayHint::default());
        assert_eq!(
            hinted, blind,
            "aiming Auto-detect at the primary by its real device name must give the same answer as \
             the unhinted read ({} active source{})",
            positions.len(),
            if positions.len() == 1 { "" } else { "s" }
        );
        eprintln!(
            "W11 positive row: {} active source{}, primary #{primary} = {name} → {:?}",
            positions.len(),
            if positions.len() == 1 { "" } else { "s" },
            hinted
        );
    }

    #[test]
    fn selection_map_omits_untouched_shots() {
        // The "file lists only photos the user actually touched" contract: an all-default
        // shot must NOT appear, so a fresh folder writes an empty photos map.
        let shots = [shot(0, "A"), shot(1, "B")];
        let map = selection_map(&shots, &[0, 0], &[0, 0]);
        assert!(map.is_empty(), "untouched shots must be omitted, got {map:?}");
    }


    // ── v0.7.9 (§60) Lever 2: velocity-scaled detail burst ──

    #[test]
    fn nav_rate_ewma_reaches_steady_state_within_three_landings() {
        // A sustained fast rhythm (10 landings/s = 100 ms gaps) is ABOVE threshold within ~3 folds
        // and close to its true rate; a sustained slow rhythm (1.25/s = 800 ms gaps) sits below it.
        let mut r = 0.0f32;
        for _ in 0..3 {
            r = nav_rate_update(r, 0.100); // 10/s
        }
        assert!(r > NAV_RATE_THRESHOLD, "fast rhythm over threshold after 3, got {r}");
        assert!((r - 10.0).abs() < 10.0 * 0.2, "≈10/s within 20% after 3 folds, got {r}");

        let mut r = 0.0f32;
        for _ in 0..3 {
            r = nav_rate_update(r, 0.800); // 1.25/s
        }
        assert!(r < NAV_RATE_THRESHOLD, "slow rhythm under threshold after 3, got {r}");
    }

    #[test]
    fn nav_rate_ewma_decays_below_threshold_after_long_gaps() {
        // From a hot scrub steady-state, a run of long-gap (1 s = 1/s) landings decays the estimate
        // MONOTONICALLY toward 1/s — crossing back under threshold within a few landings, which is
        // what re-enables the neighbor burst for a stop-then-inspect rhythm.
        let mut r = 0.0f32;
        for _ in 0..8 {
            r = nav_rate_update(r, 0.100); // warm to ~10/s
        }
        assert!(r > NAV_RATE_THRESHOLD, "starts hot, got {r}");
        let mut folds = 0;
        loop {
            let prev = r;
            r = nav_rate_update(r, 1.0); // 1 landing/s
            assert!(r < prev, "each long-gap fold decays the estimate ({r} !< {prev})");
            folds += 1;
            if r < NAV_RATE_THRESHOLD || folds >= 6 {
                break;
            }
        }
        assert!(r < NAV_RATE_THRESHOLD, "decays below threshold in {folds} long landings, got {r}");
    }

    #[test]
    fn nav_rate_ewma_never_divides_by_zero() {
        // Two landings at the same instant (gap 0) must not yield inf/NaN — the 1 ms floor caps it.
        assert!(nav_rate_update(5.0, 0.0).is_finite());
    }


    // ── A3 (§61) Lever 2: gated decode-pool sizing ──

    #[test]
    fn decode_pool_workers_honours_pool18_both_ways() {
        // OFF = the pre-A3 formula EXACTLY: available_parallelism().clamp(2, 16).
        assert_eq!(decode_pool_workers(20, false), 16, "off: a 20-core box clamps to the old 16 ceiling");
        assert_eq!(decode_pool_workers(8, false), 8, "off: an 8-core box is unchanged");
        assert_eq!(decode_pool_workers(1, false), 2, "off: the floor is 2");
        // The default follows the logical core count, with four workers on a small machine.
        for (cores, workers) in [(8, 6), (12, 10), (20, 18), (32, 30), (52, 50)] {
            assert_eq!(decode_pool_workers(cores, true), workers, "{cores} logical cores");
        }
        assert_eq!(decode_pool_workers(4, true), 4, "on: the floor is 4 (min stays usable)");
        assert_eq!(decode_pool_workers(1, true), 4, "on: a tiny box still floors at 4");
        // The flag actually changes behaviour on a big box (the whole point of the lever).
        assert_ne!(
            decode_pool_workers(20, true),
            decode_pool_workers(20, false),
            "the flag changes the worker count on a 20-core box (18 vs 16)"
        );
    }

    #[test]
    fn selection_leftover_keeps_only_missing_files() {
        // N8: entries whose file is NOT in the folder (moved to ./Rejected) survive as leftover;
        // entries that matched a shot are consumed by apply and must not duplicate into leftover.
        let shots = [shot(0, "A")];
        let mut map = BTreeMap::new();
        map.insert("A".to_string(), Sel { rating: 3, ..Default::default() });
        map.insert("GONE".to_string(), Sel { reject: true, ..Default::default() });
        let extra = selection_leftover(map, &shots);
        assert!(!extra.contains_key("A"), "present files are not leftover");
        assert!(extra.get("GONE").unwrap().reject, "moved-out entry preserved");
    }

    #[test]
    fn merge_extra_adds_absent_names_and_never_overrides_shots() {
        // N8: the save-side union. Leftover names matched no shot at load time (the invariant), so
        // the merge only ADDS; if a stale duplicate ever slipped in, the current shot's live state
        // must still win (or_insert direction).
        let shots = [shot(0, "A")];
        let mut m = selection_map(&shots, &[2], &[0]); // A rated ★2 → present in the map
        let mut extra = BTreeMap::new();
        extra.insert("GONE".to_string(), Sel { rating: 5, flag: false, reject: true });
        extra.insert("A".to_string(), Sel { rating: 4, ..Default::default() }); // hypothetical stale dup
        merge_selection_extra(&mut m, &extra);
        assert_eq!(m.get("GONE").unwrap().rating, 5, "moved-out entry re-merged into the save");
        assert!(m.get("GONE").unwrap().reject);
        assert_eq!(m.get("A").unwrap().rating, 2, "current shot's live state wins");
    }

    #[test]
    fn selection_map_clamps_rating_range() {
        // Hand-edited/legacy ratings outside 0..=5 must be clamped, never persisted raw.
        let shots = [shot(0, "hi"), shot(1, "lo"), shot(2, "ok")];
        let map = selection_map(&shots, &[9, -1, 3], &[0, 0, 0]);
        assert_eq!(map.get("hi").unwrap().rating, 5, "9 clamps to 5");
        // -1 → 0 is all-default → omitted entirely.
        assert!(!map.contains_key("lo"), "rating -1 clamps to 0 → omitted");
        assert_eq!(map.get("ok").unwrap().rating, 3);
    }

    #[test]
    fn selection_roundtrip_is_identity_for_noncontradictory_state() {
        // rating + flag(XOR)reject survives map → apply unchanged (the common case).
        let shots = [shot(0, "star"), shot(1, "pick"), shot(2, "cull"), shot(3, "plain")];
        let rv = [4, 0, 0, 0];
        let mv = [0u8, MARK_FLAG, MARK_REJECT, 0];
        let map = selection_map(&shots, &rv, &mv);
        let (rv2, mv2) = apply_selection(&map, &shots);
        assert_eq!(rv2, rv, "ratings round-trip");
        assert_eq!(mv2, mv, "marks round-trip");
    }

    #[test]
    fn apply_selection_reject_wins_over_flag() {
        // A hand-edited file that marks BOTH pick and reject must resolve to reject only —
        // the UI can never show a contradictory pick+reject.
        let shots = [shot(0, "both")];
        let mut map = std::collections::BTreeMap::new();
        map.insert("both".to_string(), Sel { rating: 2, flag: true, reject: true });
        let (rv, mv) = apply_selection(&map, &shots);
        assert_eq!(rv[0], 2);
        assert_eq!(mv[0], MARK_REJECT, "reject wins; flag bit must be clear");
        assert_eq!(mv[0] & MARK_FLAG, 0);
    }

    #[test]
    fn apply_selection_is_keyed_by_name_not_position() {
        // Re-scan can reorder shots; each keeps its OWN rating by name (position would lose them).
        let built = [shot(0, "A"), shot(1, "B"), shot(2, "C")];
        let map = selection_map(&built, &[1, 2, 3], &[0, 0, 0]);
        let reordered = [shot(9, "C"), shot(7, "A"), shot(8, "B")];
        let (rv, _) = apply_selection(&map, &reordered);
        assert_eq!(rv, vec![3, 1, 2], "ratings follow the file name across reorder");
    }

    #[test]
    fn apply_selection_defaults_unknown_names() {
        // A file present in the folder but absent from the map reads as untouched (0, unmarked).
        let shots = [shot(0, "known"), shot(1, "newcomer")];
        let map = selection_map(&[shot(0, "known")], &[5], &[MARK_FLAG]);
        let (rv, mv) = apply_selection(&map, &shots);
        assert_eq!((rv[1], mv[1]), (0, 0), "unknown name → default");
        assert_eq!((rv[0], mv[0]), (5, MARK_FLAG));
    }

    // ── v0.8.13 delete popup: the pure gate + body formatter ──

    /// v0.8.130 (W2-2, spec 2.2 + addendum A-3) — THE BULK GATE, as a table.
    ///
    /// v0.8.135 (W1): these are `bulk_keys_allowed`'s rows, MOVED onto the predicate that replaced
    /// it, with the row that changed meaning flipped and saying why. The owner superseded N1, so
    /// "the panel is shut" is no longer a refusal — it is not even an input. Everything else the
    /// old table asserted is asserted here about the same keystrokes.
    ///
    /// FALSIFIER (L28): drop the `!compare` term and the compare row reddens; drop `!immersive`
    /// and the immersive row reddens; replace the whole predicate with `count > 0` and both
    /// dormancy rows redden at once; re-introduce a `sel_open` term and the supersession row
    /// (`the panel is not a term`) has no way to pass.
    #[test]
    fn the_bulk_gate_needs_a_selection_and_neither_compare_nor_immersive() {
        use crate::support::bulk_actions_allowed;
        // The armed state, and then each input falsified in turn — a differential, so a predicate
        // that always answered true could not pass.
        assert!(bulk_actions_allowed(12, false, false), "12 selected, bare view");
        // THE SUPERSESSION ROW. Until v0.8.135 this state answered FALSE with the Review panel
        // shut, which is what the owner's second feel-test rejected: the Selected chip, the tile
        // rims and the strip rims are all on screen, and P / X / U / the digits / Del still edited
        // one photograph. The panel is not among the terms at all now — there is nothing to pass in.
        assert!(
            bulk_actions_allowed(12, false, false),
            "the Review panel is not a term: a live selection arms the keys wherever it is legible"
        );
        // THE v0.8.126 RED-CLASS ROW, and the reason this predicate is a named function at all: in
        // compare a lingering selection would turn the focused-half cull keys into an INVISIBLE
        // 12-photo bulk write — a write landing on photographs displayed in neither half.
        assert!(!bulk_actions_allowed(12, true, false), "compare: NEVER (A-3)");
        assert!(!bulk_actions_allowed(12, false, true), "immersive: the panel and the EXIF row are unmounted (A-2)");
        assert!(!bulk_actions_allowed(0, false, false), "an empty selection arms nothing");
        // …and neither dormancy term is redundant: the two states below differ only in compare.
        assert_ne!(bulk_actions_allowed(3, false, false), bulk_actions_allowed(3, true, false));
        assert_ne!(bulk_actions_allowed(3, false, false), bulk_actions_allowed(3, false, true));
    }


    /// v0.8.135 (W1 d) — **THE GATE AND THE PUBLISHED COUNT CANNOT DISAGREE.**
    ///
    /// The state the owner's feel-test could not diagnose was a live "Selected: N" chip above a
    /// gate answering false. Every route into that state is a mutation of the REAL `SelectSet`, so
    /// this row drives the real one — all six of its mutators — and after each asserts that the
    /// number the panel would publish (`len`) and the gate the keys would ask
    /// (`bulk_actions_allowed`) tell the same story. A chip reading 12 above an unarmed gate, or an
    /// armed gate behind an empty chip, is a failing test rather than a silent afternoon.
    ///
    /// FALSIFIER (L28): make `SelectSet::clear` return its count WITHOUT emptying the map (the ghost
    /// this row exists for) and the post-clear rows redden; make `bulk_actions_allowed` answer
    /// `count >= 0` and the empty rows redden; make `set_range` leave the previous span in place and
    /// the replace row's count assert reddens.
    #[test]
    fn the_gate_and_the_selection_count_agree_through_every_mutation() {
        use crate::support::{bulk_actions_allowed, SelectSet};
        let order: Vec<usize> = (0..10).collect();
        let mut ss = SelectSet::default();
        // The invariant, checked after every route: "how many the chip says" and "what the keys do".
        let agree = |ss: &SelectSet, want: usize, why: &str| {
            assert_eq!(ss.len(), want, "count after {why}");
            assert_eq!(
                bulk_actions_allowed(ss.len(), false, false),
                want > 0,
                "the gate disagrees with the published count after {why}"
            );
            // …and the two dormancy terms veto whatever the count says, on every one of the routes.
            assert!(!bulk_actions_allowed(ss.len(), true, false), "compare, after {why}");
            assert!(!bulk_actions_allowed(ss.len(), false, true), "immersive, after {why}");
        };
        agree(&ss, 0, "a fresh set");
        ss.toggle(3);
        agree(&ss, 1, "toggle ON");
        ss.toggle(3);
        agree(&ss, 0, "toggle OFF — the empty-set edge the gate must see");
        ss.toggle(2);
        ss.set_range(&order, None, 5);
        agree(&ss, 4, "set_range (replace, 2..5)");
        ss.add_range(&order, None, 8);
        agree(&ss, 7, "add_range (2..8)");
        ss.select_all(&order);
        agree(&ss, 10, "select_all");
        assert_eq!(ss.clear(), 10, "clear returns what it dropped");
        agree(&ss, 0, "clear");
        // restore_keys is the sixth route and the one that can land FEWER than it carried — the
        // count it publishes must be what actually landed, or the chip out-counts the gate again.
        ss.toggle(1);
        // `SelectSet::keys` carries FILE BASENAMES (F-P10), so the shots need real files — the
        // module's bare `shot()` helper has none and would carry an empty key that matches nothing.
        let with_file = |id: usize, file: &str| Shot {
            id,
            name: file.to_string(),
            has_raw: false,
            has_jpg: true,
            raw: None,
            jpg: Some(PathBuf::from(format!("C:/photos/{file}"))),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        };
        let shots = [with_file(0, "A.jpg"), with_file(1, "B.jpg")];
        let keys = ss.keys(&shots);
        ss.clear();
        agree(&ss, 0, "clear before the restore");
        let landed = ss.restore_keys(&keys, &shots);
        agree(&ss, landed, "restore_keys");
        assert_eq!(landed, 1, "the carried photograph came back");
    }


    /// FALSIFIER (L28): drop any of the four terms from `delete_key_allowed` and the matching row
    /// below reddens.
    #[test]
    fn delete_key_allowed_requires_shot_and_no_blockers() {
        // The one green path: a shot exists, nothing modal, not comparing, no field focused.
        assert!(delete_key_allowed(true, false, false));
        // Each blocker independently vetoes.
        assert!(!delete_key_allowed(false, false, false), "no current shot");
        assert!(!delete_key_allowed(true, true, false), "a modal owns the screen");
        assert!(!delete_key_allowed(true, false, true), "a TextInput is focused");
    }

    #[test]
    fn delete_popup_body_single_file_is_just_the_filename() {
        assert_eq!(delete_popup_body("HWU_7781.JPG", false, 0), "HWU_7781.JPG");
        assert_eq!(delete_popup_body("HWU_7781.CR3", false, 0), "HWU_7781.CR3");
    }

    #[test]
    fn delete_popup_body_pair_names_both_files() {
        // The body routes PLATFORM.trash_noun. Pinned per-arm as literals; the mac sentence is
        // the mac runner's own output (CI red run, 2026-08-07).
        #[cfg(windows)]
        const PAIR_BODY: &str = "HWU_7781 — RAW + image pair, both files go to the Recycle Bin";
        #[cfg(not(windows))]
        const PAIR_BODY: &str = "HWU_7781 — RAW + image pair, both files go to the Trash";
        assert_eq!(delete_popup_body("HWU_7781", true, 0), PAIR_BODY);
    }

    #[test]
    fn delete_popup_body_notes_sidecars_singular_and_plural() {
        // Per-arm literal — see delete_popup_body_pair_names_both_files.
        #[cfg(windows)]
        const PAIR_BODY: &str = "HWU_7781 — RAW + image pair, both files go to the Recycle Bin";
        #[cfg(not(windows))]
        const PAIR_BODY: &str = "HWU_7781 — RAW + image pair, both files go to the Trash";
        // one sidecar (e.g. a RAW-only shot with an applied-rotation .xmp)
        assert_eq!(
            delete_popup_body("HWU_7781.CR3", false, 1),
            "HWU_7781.CR3 (its XMP sidecar goes too)"
        );
        // a pair where BOTH sides carry a sidecar
        assert_eq!(
            delete_popup_body("HWU_7781", true, 2),
            format!("{PAIR_BODY} (2 XMP sidecars go too)")
        );
    }

    // ── v0.9.3 (§66): the BYTE-IDENTITY PIN for the P3 platform-seams refactor ──
    // Every table-routed Windows string is spelled out here; this test IS the contract that centralizing
    // the OS-specific strings behind PlatformStrings changed NO user-visible Windows string. One assert
    // per table field, plus the routed composers (pretty_key, delete_popup_body) and the six I/O-embedded
    // toast/note composers (recycle_toast_text … cloud_not_downloaded_text). Windows-gated: the macOS arm
    // carries different, deliberately-unpinned values (Finder / Trash / ⇧ / ⌘).
    //
    // v0.9.4 (§66 audit YELLOW): section 4 used to RE-TYPE each toast/note template as a local `format!`
    // copy — a tautology that never touched the production string (the trash/recover/decode fns do real
    // I/O and can't run here). Those compositions now live as PURE `platform::*_text` helpers that the I/O
    // fns delegate to, so this pin asserts the ACTUAL production composer output and catches edits to
    // the shared templates.
    /// v0.8.126 (audit N33) — THE EMPTY-CONFIRM DIALOG SPEAKS **ONE** TRASH NOUN, ON BOTH TRUNKS.
    ///
    /// The C6a row that shipped with v0.8.125 is a byte-literal of the composed English inside
    /// `windows_strings_unchanged`, which carries `#[cfg(windows)]` — so on the Mac trunk the
    /// sibling `platform::empty_confirm_body()` was asserted by nothing at all, and the row's own
    /// doc conceded it ("hardcode \"Recycle Bin\" back in and this row still passes on Windows but
    /// the macOS arm silently re-splits the dialog's vocabulary"). A falsifier the test cannot
    /// perform is not a falsifier. This row runs everywhere and asserts the COMPOSITION: whatever
    /// this platform's noun is, the headline and the body both use it and neither uses the other
    /// platform's. The byte-literal stays below as the Windows-wording pin it always was.
    ///
    /// FALSIFIER (L28): hardcode either noun into `empty_rejected_confirm_body` or
    /// `empty_confirm_title` and this row reds on the platform whose noun was displaced — which is
    /// the whole point.
    #[test]
    fn the_empty_confirm_dialog_speaks_one_trash_noun() {
        let noun = platform::PLATFORM.trash_noun;
        let other = if noun == "Recycle Bin" { "Trash" } else { "Recycle Bin" };
        let body = platform::empty_rejected_confirm_body();
        assert!(body.contains(noun), "the body names this platform's bin: {body}");
        assert!(!body.contains(other), "…and never the other platform's: {body}");
        for n in [0usize, 1, 8] {
            let title = platform::empty_confirm_title(n);
            assert!(title.contains(noun), "the headline names it too ({n}): {title}");
            assert!(!title.contains(other), "…and only it ({n}): {title}");
        }
        // the body is composed, not a Slint literal — the O24 defect was a dialog whose headline
        // and body disagreed, so the two must come from one source.
        assert!(!body.is_empty());
    }

    #[test]
    #[cfg(windows)]
    #[expect(clippy::assertions_on_constants, reason = "the row pins how named constants relate, checked when the tests run")]
    fn windows_strings_unchanged() {
        use platform::PLATFORM as P;
        // 1) every table field, spelled out
        assert_eq!(P.reveal_verb, "Reveal in Explorer");
        // v1.0.0-rc (item 27, B3 b): the counted reveal row composes its label from `file_manager`,
        // so the NOUN joins the byte pin the moment it is minted — and it is pinned against the
        // single verb above rather than only as a literal (`the_counted_reveal_row_shares_the_
        // single_rows_file_manager_and_its_file_rule` asserts the two agree).
        assert_eq!(P.file_manager, "Explorer");
        assert_eq!(P.trash_noun, "Recycle Bin");
        assert_eq!(P.move_to_trash, "Move to Recycle Bin");
        assert_eq!(P.empty_to_trash, "Empty to Bin");
        // v0.8.119 (design-sweep O24): the Selection panel's Empty INVOKER. Its Windows value is the
        // pre-v0.8.119 Slint literal VERBATIM — routing this label must not reword the Windows
        // button, only give the macOS one the right noun. L26 invoker list for this op:
        // main_window.slint's Selection-panel ActionBtn (this field), the confirm title
        // (platform::empty_confirm_title), the confirm body and the confirm button
        // (`empty_to_trash`), and the success toast (`empty_rejected_toast_text`).
        assert_eq!(P.empty_action_label, "Empty → Bin");
        assert_eq!(P.cloud_hint, "OneDrive");
        // v1.0.0-rc TAIL (OWNER RULING, CMYK): the row is WINDOWS-ONLY, and this is where that is a
        // fact rather than an intention. It is not a capability gate — macOS has Image I/O — it is
        // the L26 one: the row's label and caption name *Windows'* codec and its default print
        // profile, so the noun and the behaviour have to travel together. Flip this to `false` and
        // the Settings row vanishes here; flip the macOS arm to `true` and a Mac is offered a
        // Windows setting, which is the merge round's own mistake repeated.
        // The CONSTANT is the assertion: `PLATFORM` is a compile-time table, so clippy is right
        // that this expression is constant and wrong that it is therefore pointless — pinning the
        // Windows value byte-for-byte is exactly what this whole test is for (see its header), and
        // deleting the pin to satisfy the lint would delete the guarantee.
        #[allow(clippy::assertions_on_constants)]
        {
            assert!(P.cmyk_route_visible, "the CMYK JPEG decoding row mounts on Windows");
        }
        assert_eq!(P.mod_shift, "Shift+");
        assert_eq!(P.mod_ctrl, "Ctrl+");
        assert_eq!(P.key_delete, "Del");
        assert_eq!(P.copy_shortcut_display, "Ctrl+C");
        // v0.8.137 (W3): the new deselect cap joins the byte pin the moment it is minted — the
        // field's whole reason to exist is that the Mac arm is a table swap, and an unpinned
        // Windows value is how a table swap silently reworded the trunk.
        assert_eq!(P.deselect_shortcut_display, "Ctrl+D");
        // v1.0.0-rc (item 27, B7): the "Select all" row's cap, same class and same reason — a FIXED
        // chord spelled in the FocusScope ladder rather than in ACTIONS, so `menu_shortcut` cannot
        // supply it and an unpinned Windows value is how a table swap silently rewords the trunk.
        assert_eq!(P.select_all_shortcut_display, "Ctrl+A");
        assert_eq!(P.go_to_folder_shortcut_display, "Ctrl+G"); // "Go to folder" (30 November 2026), the same class
        assert_eq!(P.folders_panel_shortcut_display, "Ctrl+O"); // the Folders panel's key (2 December 2026), the same class
        // v0.8.184 (D1): the two cull-history caps join the pin the moment they are minted, for
        // the reason the deselect note above gives — an unpinned Windows value is how a table
        // swap silently rewords the trunk.
        assert_eq!(P.undo_shortcut_display, "Ctrl+Z");
        assert_eq!(P.redo_shortcut_display, "Ctrl+Y");
        assert!(P.file_assoc_visible);
        // v0.8.65 (C3/M9): the colour card's OS-concept copy — was a Slint literal, now table-routed.
        // The Windows copy covers both the in-app button and the manual Properties route.
        assert_eq!(
            P.gamut_copy,
            "Photos are converted to this gamut for display. Set it to match your monitor's gamut mode. On a wide-gamut monitor, either turn off Windows Auto Colour Management and HDR or enable “Use legacy display ICC color management” in Falcon.exe's Properties. The “Let Falcon manage its colour” button also enables this option when available. Restart Falcon after enabling it. Interface colours follow this setting too, so the app matches colour-managed tools like Photoshop."
        );
        // 2) pretty_key routes mod_shift — the Shift-produced glyph still reads "Shift+R"; "r" → "R".
        assert_eq!(support::pretty_key("R"), "Shift+R");
        assert_eq!(support::pretty_key("r"), "R");
        // 3) delete_popup_body routes trash_noun — full composed output, byte-for-byte.
        assert_eq!(
            delete_popup_body("HWU_7781", true, 0),
            "HWU_7781 — RAW + image pair, both files go to the Recycle Bin"
        );
        // 4) the PURE toast/note composers — asserting the SAME fns the I/O sites call (file_queue.rs's
        //    sentences, file_transfer.rs empty-rejected, delete_bin.rs recover, main.rs cross-folder,
        //    render_display.rs cloud note), byte-for-byte.
        assert_eq!(
            platform::sent_one_text("HWU_7781"),
            "Sent HWU_7781 to the Recycle Bin"
        );
        assert_eq!(
            platform::empty_rejected_toast_text(4),
            "Sent 4 file(s) from ./Rejected to the Recycle Bin."
        );
        assert_eq!(
            platform::recover_unavailable_text("HWU_7781"),
            "Couldn't recover HWU_7781 — the Recycle Bin is unavailable"
        );
        assert_eq!(
            platform::recover_missing_text("HWU_7781"),
            "Couldn't recover HWU_7781 — it's no longer in the Recycle Bin"
        );
        // R39 (Delete round): in a fold's own words, now that coming back to the folder brings it back.
        assert_eq!(
            platform::cross_folder_recover_text("HWU_7781 [RAW+JPG]", 0),
            "HWU_7781 [RAW+JPG] is in another folder. Go back to it to bring it back."
        );
        assert_eq!(
            platform::cross_folder_recover_text("3 photos", 3),
            "3 photos are in another folder. Go back to it to bring them back."
        );
        assert_eq!(platform::sent_run_text(30), "Sent 30 photos to the Recycle Bin");
        assert_eq!(platform::pinned_sent_text("HWU_7781 [RAW+JPG]"), "Sent to the Recycle Bin — HWU_7781 [RAW+JPG]");
        assert_eq!(
            platform::cloud_not_downloaded_text(),
            "Cloud file — not downloaded. Falcon will retry; check OneDrive if this persists."
        );
        assert_eq!(
            platform::heic_decode_failed_text(),
            "Couldn't decode — the HEVC/HEIF Image Extension may not be installed"
        );
        // v1.0 MERGE TAIL: the two strings this tail routed. Both are NEW to the routed side and
        // both were reaching macOS for the first time at the merge, so their Windows bytes join the
        // pin the moment they are minted — an unpinned Windows value is how a table swap silently
        // rewords the trunk (the v0.8.137 note above, applied).
        //
        // [B-R3, L26] the kind-8 Overwrite WARN body: byte-equal to the pre-tail `.slint` literal,
        // which the confirm dialog's `Told::default()` carries as its byte-identity default (below).
        assert_eq!(
            platform::overwrite_confirm_body(),
            "Overwrite re-renders those files and replaces them in place — the old versions are gone for good, not moved to the Recycle Bin (each replacement is atomic, so a file is never left half-written). Skip existing leaves them untouched and exports the rest. To keep both versions, cancel and turn on “Append the preset name to filenames”."
        );
        // [B-R1, L17] the battery switch's Battery saver clause (round 2a). `Dc || saver` is the
        // whole battery rule on Windows; macOS's arm is empty because `saver` is never read there.
        assert_eq!(platform::battery_switch_clause(), "Also while Windows' Battery saver is on.");
        // v0.9.9 (P6): the accel-toggle label — the Windows value byte-equals the pre-refactor .slint
        // literal (the `accel-toggle-label` property default also carries it as the byte-identity fallback).
        assert_eq!(
            platform::accel_toggle_label(),
            "GPU JPEG decode (nvJPEG)"
        );
        // v0.8.125 (C6a / Round-B W1-5): the body's NOUN is ROUTED through `trash_noun` now rather
        // than typed into each cfg arm, so this pin guards the composition as well as the bytes.
        //
        // FALSIFIER (L28): hardcode "Recycle Bin" back into the Windows arm and this row still
        // passes here — but the macOS arm's noun stops moving with `trash_noun`, which is exactly
        // why what the fn returns is a COMPOSITION and not a literal.
        // v0.9.12 (C2/M12): the empty-./Rejected confirm body — the Windows arm byte-equals the
        // pre-v0.9.12 .slint literal (also the confirm dialog's `Told::default()`, the byte-identity
        // fallback, below). The button labels route P.empty_to_trash / P.move_to_trash (pinned above).
        // v0.8.119 (Y45): the TITLE is no longer a static sentence — it is the count headline's
        // phrase, pinned singular AND plural at platform::empty_confirm_title below.
        assert_eq!(
            platform::empty_rejected_confirm_body(),
            "Sends every file currently in ./Rejected to the OS Recycle Bin — recoverable from there until you empty the bin. Photos NOT yet moved to ./Rejected are untouched."
        );
        // v0.9.10 (Mac fix 3): the Fast-View always-sharp note names the full-res engine per-OS. Pin the
        // Windows arm — the engine token stays "on nvJPEG" (GPU) / "on CPU" — byte-for-byte unchanged.
        assert_eq!(
            support::zoom_sharp_note(60, true).as_str(),
            "Zoomed browsing shows only sharp full-res frames — no blur. It paces to your card's real decode+upload rate (benched ≈ 60 fps on nvJPEG at this size), holding steady if a fast burst outruns it."
        );
        assert_eq!(
            support::zoom_sharp_note(30, false).as_str(),
            "Zoomed browsing shows only sharp full-res frames — no blur. It paces to your card's real decode+upload rate (benched ≈ 30 fps on CPU at this size), holding steady if a fast burst outruns it."
        );
        // v0.8.71 (Round B assoc): the disabled-HEIC-row explanation — a NEW Windows-visible string
        // (owner-directed wording), pinned byte-for-byte like every other Windows-surfaced literal.
        assert_eq!(
            platform::heic_assoc_missing_tip(),
            "Requires the HEVC/HEIF Image Extensions from the Microsoft Store"
        );
        // v0.8.119 (design-sweep O29): the GPU-decode row's unavailable reason — a NEW
        // Windows-visible string, pinned like every other.
        assert_eq!(
            P.accel_unavail_note,
            "No CUDA/nvJPEG GPU detected — decodes run on the CPU."
        );
        // v0.8.119 (design-sweep Y45): the Empty confirm's headline phrase, singular AND plural,
        // routing trash_noun — it sits directly beside the count Text, so both forms are pinned.
        //
        // FALSIFIER (L28): drop the `if n == 1` arm and the singular row below reads "1 files";
        // hardcode "Recycle Bin" in place of `PLATFORM.trash_noun` and the macOS arm silently says
        // "Recycle Bin" in a dialog whose button says "Empty to Trash" — the O24 defect, reborn one
        // string over.
        assert_eq!(platform::empty_confirm_title(1), "file in ./Rejected → Recycle Bin");
        assert_eq!(platform::empty_confirm_title(8), "files in ./Rejected → Recycle Bin");
        assert_eq!(platform::empty_confirm_title(0), "files in ./Rejected → Recycle Bin");
        // The confirm dialog's defaults (`confirm_dialog::Told::default()`: what it holds before the start-up tells
        // it the platform's words, and what a test rig or a picture lane draws): the same Windows bytes as the
        // composers and the table above, so the start-up's telling changes nothing on Windows.
        //
        // FALSIFIER: change one byte of a default in `Told::default()` and its row below reds.
        let told = confirm_dialog::Told::default();
        assert_eq!(told.empty_confirm_title, "files in ./Rejected → Recycle Bin");
        assert_eq!(told.empty_confirm_title, platform::empty_confirm_title(0).as_str());
        assert_eq!(
            told.empty_confirm_body,
            "Sends every file currently in ./Rejected to the OS Recycle Bin — recoverable from there until you empty the bin. Photos NOT yet moved to ./Rejected are untouched."
        );
        assert_eq!(told.empty_confirm_body, platform::empty_rejected_confirm_body().as_str());
        assert_eq!(told.empty_confirm_label, "Empty to Bin");
        assert_eq!(told.empty_confirm_label, P.empty_to_trash);
        assert_eq!(told.delete_confirm_label, "Move to Recycle Bin");
        assert_eq!(told.delete_confirm_label, P.move_to_trash);
        assert_eq!(
            told.overwrite_confirm_body,
            "Overwrite re-renders those files and replaces them in place — the old versions are gone for good, not moved to the Recycle Bin (each replacement is atomic, so a file is never left half-written). Skip existing leaves them untouched and exports the rest. To keep both versions, cancel and turn on “Append the preset name to filenames”."
        );
        assert_eq!(told.overwrite_confirm_body, platform::overwrite_confirm_body().as_str());
    }

    // ── v0.8.15 (F1): the FOLDER-SCOPED delete identity gate ──

    #[test]
    fn delete_identity_check_all_match_is_ok() {
        // Same folder generation + same dir + in-bounds index + matching name → the sole go-ahead.
        let names = ["IMG_0001", "IMG_0002", "IMG_0003"];
        assert_eq!(
            delete_identity_check(7, "C:/A", 0, "IMG_0001", 7, "C:/A", &names),
            DeleteIdentity::Ok
        );
        // a middle index still matches on all four
        assert_eq!(
            delete_identity_check(7, "C:/A", 1, "IMG_0002", 7, "C:/A", &names),
            DeleteIdentity::Ok
        );
    }

    #[test]
    fn delete_identity_check_each_mismatch_refuses() {
        let names = ["IMG_0001", "IMG_0002", "IMG_0003"];
        // gen bumped by a folder swap → refuse, EVEN THOUGH (idx, name) still collide (the D1/D2 bug).
        assert_eq!(
            delete_identity_check(7, "C:/A", 0, "IMG_0001", 8, "C:/A", &names),
            DeleteIdentity::GenChanged,
            "a folder swap bumped the generation"
        );
        // gen matches by fluke but the dir differs → refuse.
        assert_eq!(
            delete_identity_check(7, "C:/A", 0, "IMG_0001", 7, "C:/B", &names),
            DeleteIdentity::DirChanged,
            "same gen value, different folder"
        );
        // captured index no longer in bounds (the folder shrank) → refuse before any name read.
        assert_eq!(
            delete_identity_check(7, "C:/A", 9, "IMG_0001", 7, "C:/A", &names),
            DeleteIdentity::IdxOutOfBounds,
            "index past the live list length"
        );
        // index in bounds but the name at it changed (the list reordered) → refuse.
        assert_eq!(
            delete_identity_check(7, "C:/A", 0, "IMG_0001", 7, "C:/A", &["IMG_9999", "IMG_0002"]),
            DeleteIdentity::NameChanged,
            "a different shot now sits at the captured index"
        );
    }

    /// v0.8.13 recycle-path LIVE smoke — the `#[ignore]`d verification harness (it sends real files to the
    /// OS Recycle Bin, so it must never run in the default `cargo test`; drive it with
    /// `cargo test --release recycle_live -- --ignored --nocapture`). Exercises the EXACT path the confirm
    /// button's `on_delete_recycle` calls: collect a shot's pair members + their Falcon-owned XMP sidecars
    /// via `sidecar_path_for`, then `recycle_shot_files`. Proves the files leave the folder (land in the
    /// bin — recoverable) while a same-folder KEEPER is untouched (scoping), on a throwaway temp folder.
    /// v0.9.18: gated OFF macOS — the Mac `recycle_shot_files` returns a 5-tuple (v0.9.63: a 4-tuple
    /// before the F-P11 reconciliation gave it the Windows arm's `recycled` subset) and its wording
    /// is "Trash", so this Recycle-Bin-shaped assertion is Windows/Linux only (mirrors the sibling
    /// `recover_live_round_trips_a_recycled_file` gate).
    #[cfg(not(target_os = "macos"))]
    #[test]
    #[ignore]
    fn recycle_live_sends_shot_files_to_bin() {
        let dir = std::env::temp_dir().join(format!("falcon_del_live_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A RAW+JPG pair (HWU_9999) with a sidecar on EACH side, plus an unrelated keeper.
        let raw = dir.join("HWU_9999.CR3");
        let jpg = dir.join("HWU_9999.JPG");
        let keep = dir.join("KEEP_0001.JPG");
        std::fs::write(&raw, b"raw-bytes").unwrap();
        std::fs::write(&jpg, b"jpg-bytes").unwrap();
        std::fs::write(&keep, b"keeper").unwrap();
        // sidecars named by the SAME derivation the handler uses (basename for RAW, fullname for finished).
        let raw_sc = sidecar_path_for(&raw, true); // HWU_9999.xmp
        let jpg_sc = sidecar_path_for(&jpg, false); // HWU_9999.JPG.xmp
        std::fs::write(&raw_sc, b"<x/>").unwrap();
        std::fs::write(&jpg_sc, b"<x/>").unwrap();
        assert_eq!(raw_sc, dir.join("HWU_9999.xmp"));
        assert_eq!(jpg_sc, dir.join("HWU_9999.JPG.xmp"));

        let before: Vec<String> = std::fs::read_dir(&dir).unwrap()
            .flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        eprintln!("BEFORE ({}): {:?}", before.len(), { let mut b = before.clone(); b.sort(); b });
        assert_eq!(before.len(), 5, "pair + 2 sidecars + keeper");

        // collect EXACTLY like on_delete_recycle: pair members + their existing sidecars.
        let paths = vec![raw.clone(), raw_sc.clone(), jpg.clone(), jpg_sc.clone()];
        let (ok, fail, recycled) = recycle_shot_files(&paths);
        eprintln!("recycle_shot_files → ok={ok} fail={fail} subset={recycled:?}");
        assert_eq!((ok, fail), (4, 0));
        // v0.8.131 (F-P11): the clean case returns the whole set as the recycled SUBSET.
        assert_eq!(recycled, paths, "a clean recycle's subset is the batch itself");

        let after: Vec<String> = std::fs::read_dir(&dir).unwrap()
            .flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        eprintln!("AFTER ({}): {:?}", after.len(), { let mut a = after.clone(); a.sort(); a });
        assert!(!raw.exists() && !jpg.exists() && !raw_sc.exists() && !jpg_sc.exists(), "shot's 4 files left the folder");
        assert!(keep.exists(), "the unrelated keeper is untouched (scoping)");
        assert_eq!(after, vec!["KEEP_0001.JPG".to_string()], "only the keeper remains");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// v0.8.131 (F-P11 rule 7) — THE PARTIAL, ON REAL IO. The `#[ignore]`d harness that finally
    /// verifies the claim every comment in this family has been making since v0.8.15: that
    /// `IFileOperation` CONTINUES PAST A FAILING ITEM. Drive it with
    /// `cargo test --release recycle_partial_live -- --ignored --nocapture`.
    ///
    /// The middle file of a three-file batch is held open with an exclusive share mode (share_mode
    /// 0 = no other handle, which is what a locked file really is), so the shell cannot move it.
    /// The assertion is the whole fix: (2, 1) with the subset naming the FIRST and THIRD files —
    /// where v0.8.130 reported (0, 3) and recorded no recovery at all.
    /// Windows-only (gated 2026-08-07 — the mac CI gate's first catch): `share_mode` is
    /// std::os::windows, and the locked-file partial story it verifies is IFileOperation's.
    /// The Mac Trash arm has no partial-continue harness yet (deferred with the recover
    /// backend, v0.9.7). The gate lives on BOTH branches so a merge can never drop it.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn recycle_partial_live_reports_what_actually_left() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("falcon_del_part_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (dir.join("A.CR3"), dir.join("B.CR3"), dir.join("C.CR3"));
        for f in [&a, &b, &c] {
            std::fs::write(f, b"bytes").unwrap();
        }
        // Hold B open with NO sharing — the OS refuses to move it while this handle lives.
        let _lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&b).expect("lock B");
        let (ok, fail, recycled) = recycle_shot_files(&[a.clone(), b.clone(), c.clone()]);
        eprintln!("partial → ok={ok} fail={fail} subset={recycled:?}");
        assert_eq!((ok, fail), (2, 1), "IFileOperation continued past the locked item");
        assert_eq!(recycled, vec![a.clone(), c.clone()], "…and we know WHICH two left");
        assert!(b.exists(), "the locked file is still in the folder");
        drop(_lock);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// v0.8.37 recover-path LIVE round-trip — the `#[ignore]`d verification harness (it sends a real
    /// file to the OS Recycle Bin and pulls it back, so it must never run in the default `cargo test`;
    /// drive it with `cargo test --release recover_live -- --ignored --nocapture`). Exercises the EXACT
    /// recovery path: recycle a throwaway file, then `os_limited::list` → the pure matcher → the
    /// production `recover_recycled_files`, and assert the file is BACK, byte-identical.
    /// v0.9.7 (Phase 6): gated OFF macOS — `trash::os_limited::list()` does not exist there, so the
    /// Mac test binary would fail to compile; the recover backend itself is a deferred owner decision.
    #[cfg(not(target_os = "macos"))]
    #[test]
    #[ignore]
    fn recover_live_round_trips_a_recycled_file() {
        let dir = std::env::temp_dir().join(format!("falcon_rec_live_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("RECOVER_ME.CR3");
        let bytes: &[u8] = b"falcon-recover-roundtrip-bytes-0123456789";
        std::fs::write(&f, bytes).unwrap();
        let op_time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // 1) recycle it (the delete path).
        let (ok, fail, recycled) = recycle_shot_files(std::slice::from_ref(&f));
        assert_eq!((ok, fail), (1, 0), "the scratch file went to the bin");
        assert_eq!(recycled, vec![f.clone()]);
        assert!(!f.exists(), "gone from the folder");
        // 2) the pure matcher must find it among REAL bin items (proves the list/filter on live data).
        let bin = trash::os_limited::list().expect("list the Recycle Bin");
        let matched = support::match_recycled_items(&bin, std::slice::from_ref(&f), op_time);
        assert_eq!(matched.len(), 1, "our recycled file is matched in the bin");
        // 3) recover via the exact production function.
        let (rec, failed, msg) = support::recover_recycled_files("RECOVER_ME", "RECOVER_ME", std::slice::from_ref(&f), op_time);
        eprintln!("recover_recycled_files → recovered={rec} failed={failed} msg={msg:?}");
        assert_eq!((rec, failed), (1, 0), "the file was restored");
        // 4) it is BACK, byte-identical.
        assert!(f.exists(), "restored to its original path");
        assert_eq!(std::fs::read(&f).unwrap(), bytes, "identical bytes after the round-trip");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── budgets_for_vram — the perf-tier thresholds ──

    #[test]
    fn budgets_weak_card_stays_on_screen_base() {
        // 3 GB card: usable ~2 GB < 4.5 GB → tiling carries zoom, no super-sample.
        let t = budgets_for_vram(3_000_000_000, 3840);
        assert_eq!(t.detail_cap, 3840, "weak tier keeps the screen base");
        assert_eq!(t.ss, 1.0);
        assert_eq!(t.roi_max, ROI_MAX_DIM);
    }

    #[test]
    fn budgets_capable_card_full_decodes_but_no_supersample() {
        // 8 GB card: usable ~6 GB ≥ 4.5 GB but < 11 GB → full 8192 decode, ss stays 1.0.
        let t = budgets_for_vram(8_000_000_000, 3840);
        assert_eq!(t.detail_cap, DETAIL_CAP_FULL);
        assert_eq!(t.ss, 1.0, "super-sampling is high-tier only");
        assert_eq!(t.roi_max, ROI_MAX_DIM);
    }

    #[test]
    fn budgets_high_card_supersamples() {
        // 16 GB card: usable ~13.5 GB ≥ 11 GB → super-sampled zoom tiles.
        let t = budgets_for_vram(16_000_000_000, 3840);
        assert_eq!(t.detail_cap, DETAIL_CAP_FULL);
        assert_eq!(t.ss, ROI_SS_FACTOR);
        assert_eq!(t.roi_max, ROI_MAX_SS);
    }


    // ── clamp_pan — zoom pan bounds ──

    #[test]
    fn a_rotation_re_present_leaves_the_pan_inside_the_transposed_bounds() {
        // v0.8.120 (design-sweep Y71). `rotate_invalidate` clears `shown`, so the rotated shot
        // re-presents through step_display's distinct-shot branch with a TRANSPOSED img-aspect and
        // NO PanCarry (a carry is armed only by a nav). The pan therefore survived in the OLD
        // geometry's pixels, unclamped — the frame was pushed off-centre with dead stage showing at
        // one edge until the next drag or wheel notch silently re-clamped it.
        //
        // The geometry below is main_window.slint's own stage transform, evaluated before and
        // after a quarter turn, so the numbers are the ones the app really produces.
        //
        // FALSIFIER (L28): make `support::pan_after_rotation` return `(px, py)` unchanged — the
        // pre-v0.8.120 behaviour, i.e. delete its clamp — and row 1 fails with exactly the stale
        // value it asserts is gone. Re-implement it with `reanchor_pan` (the helper the sweep's
        // text suggested) and row 2 fails: reanchor holds img_x invariant, which is right for a
        // small aspect REFINEMENT of the same content but turns a perfectly centred view into a
        // large spurious pan under a 90° transpose. Deleting step_display's `else` arm makes the
        // helper unreachable (dead_code) rather than wrong — that arm is the ONE caller.
        let (sw, sh) = (1900.0f32, 900.0f32);
        let zoom = 3.0f32;
        let geom = |aspect: f32| -> (f32, f32) {
            let wbound = (sw / sh) < aspect;
            let (bw, bh) = if wbound { (sw, sw / aspect) } else { (sh * aspect, sh) };
            (bw * zoom, bh * zoom)
        };
        let (land_w, _land_h) = geom(1.5); // landscape 3:2
        let (port_w, port_h) = geom(1.0 / 1.5); // …after one quarter turn
        assert!(port_w < land_w, "a quarter turn really does shrink the displayed width here");

        use crate::support::pan_after_rotation;
        let max_after = ((port_w - sw) / 2.0).max(0.0);

        // row 1: a pan parked at the LANDSCAPE right edge is out of range once the frame narrows.
        let stale = ((land_w - sw) / 2.0).max(0.0);
        let (px, _) = pan_after_rotation(stale, 0.0, port_w, port_h, sw, sh);
        assert!(px <= max_after + 0.001, "the rotated frame must not keep an out-of-range pan");
        assert!(stale > max_after, "…and the stale value really was out of range ({stale} > {max_after})");

        // row 2: a CENTRED view stays centred. This is the ruling the fix encodes — clamp, not
        // reanchor (reanchor would return (port_w - land_w)/2 here, a large jump out of nowhere).
        assert_eq!(
            pan_after_rotation(0.0, 0.0, port_w, port_h, sw, sh),
            (0.0, 0.0),
            "rotating a centred frame must not move it"
        );

        // row 3: an IN-RANGE pan is untouched — the compensation is a bound, not a re-derivation.
        let inside = max_after / 2.0;
        assert_eq!(
            pan_after_rotation(inside, 0.0, port_w, port_h, sw, sh).0,
            inside,
            "an in-range pan survives the rotation exactly"
        );
    }

    /// v0.8.120 (design-sweep Y48): a thumbnail whose decode FAILED stops rendering as the quiet
    /// "···" loading affordance. `unsupported` is the SCAN-time source class only, so a transient AV
    /// or OneDrive file lock (or a truncated file from an interrupted card dump) left the tile
    /// showing loading dots in the filmstrip, the grid dock AND the Selection panel for the whole
    /// folder session — indistinguishable from a slow tile, with nothing retrying and nothing said.
    ///
    /// FALSIFIER (L28): drop the `failed` field from `make_film_item`'s output (return the struct
    /// without it, or hardcode `failed: false`) and row 1 fails; drop the `&& !valid` conjunction
    /// and row 3 fails — a tile whose retry has since LANDED would wear a broken-image mark over a
    /// perfectly good picture.
    #[test]
    fn a_failed_thumbnail_is_marked_failed_not_loading() {
        let s = shot(0, "IMG_0001.JPG");
        let plan = falcon_decode::tile_number_plan(&["IMG_0001"]);
        let blank = slint::Image::default();
        let item = |valid: bool, failed: bool| {
            folder_grid::make_film_item(&s, 0, 0, blank.clone(), valid, 0, 0, 0, &plan, failed, false, false)
        };
        assert!(item(false, true).failed, "a latched decode failure reaches the model");
        assert!(!item(false, false).failed, "a tile that is merely still decoding is NOT failed");
        assert!(
            !item(true, true).failed,
            "a VALID tile is never failed on screen — a landed retry wins over a stale latch"
        );
        assert!(
            !item(false, true).unsupported,
            "…and it stays distinct from the scan-time unsupported class in the model"
        );
        // 2026-10-28 (the cloud-only round, owner answers 1–2): a tile whose file was found only in
        // the cloud carries the cloud mark only while it has no picture and no failure. FALSIFIER
        // (L28): drop `&& !valid` and the landed row reddens; drop `&& !failed` and the failed row.
        let cloud = |valid: bool, failed: bool| {
            folder_grid::make_film_item(&s, 0, 0, blank.clone(), valid, 0, 0, 0, &plan, failed, false, true)
        };
        assert!(cloud(false, false).cloud, "only in the cloud: the cloud mark");
        assert!(!cloud(true, false).cloud, "a landed picture (or the stage's frame) beats the cloud");
        assert!(!cloud(false, true).cloud && cloud(false, true).failed, "a real failure keeps its mark");
        assert!(!item(false, false).cloud, "nothing noted: the loading dots, as before");
    }

    #[test]
    fn elastic_thumbnails_count_only_explicit_work_as_foreground() {
        let speculative = support::ThumbReq::speculative(0, 7, 0);
        assert!(thumb_foreground(speculative.explicit).is_none());

        let explicit = support::ThumbReq::explicit(0, 7, 0);
        let _foreground = thumb_foreground(explicit.explicit).expect("on-screen thumbnail guard");
        assert!(read_scheduler::ForegroundRead::busy());
    }

    /// v0.8.120 (design-sweep Y44): where an op result's "Show" opens. `on_undo_move` published
    /// under kind 1, and `result_subfolder(1)` is "Rejected" — so the undo's toast read "restored
    /// 12 file(s) to the folder" beside a Show that opened ./Rejected, where none of them are, and
    /// the wrong target was baked permanently into the events-panel row.
    ///
    /// FALSIFIER (L28): route kind 3 through `result_subfolder` (i.e. delete the `3 =>` arm of
    /// `result_reveal_path`) and the undo row below reveals "" instead of the shoot folder;
    /// change `OpGuard { kind: 3 }` back to 1 in `on_undo_move` and it reveals ./Rejected.
    #[test]
    fn an_undo_move_reveals_the_folder_the_files_came_back_to() {
        use crate::operation_notices::result_reveal_path;
        let dir = "D:/shoot";
        let j = |sub: &str| std::path::Path::new(dir).join(sub).display().to_string();
        assert_eq!(result_reveal_path(0, dir), j(PICKS_SUBFOLDER), "copy → ./Picks");
        assert_eq!(result_reveal_path(1, dir), j("Rejected"), "move → ./Rejected");
        assert_eq!(result_reveal_path(2, dir), j("export"), "export → ./export");
        assert_eq!(result_reveal_path(3, dir), dir, "UNDO → the folder the files returned to");
        assert_eq!(result_reveal_path(-1, dir), "", "no result folder ⇒ no Show button");
        assert_eq!(result_reveal_path(3, ""), "", "no folder open ⇒ nothing to reveal");
    }

    /// v0.8.120 (design-sweep O6): one folder-identity rule, shared by the persisted events row and
    /// the transient toast (L27). An untagged entry is not folder-scoped and keeps its target.
    ///
    /// FALSIFIER (L28): return `jump_to` unconditionally and row 3 fails — which is exactly the
    /// shipped defect (a live Resume pill jumping the WRONG folder to a stale index).
    #[test]
    fn a_resume_offer_is_scoped_to_the_folder_it_was_made_in() {
        use crate::operation_notices::resume_target;
        assert_eq!(resume_target("D:/a", "D:/a", 47), 47, "same folder ⇒ the offer stands");
        assert_eq!(resume_target("", "D:/a", 47), 47, "untagged ⇒ not folder-scoped");
        assert_eq!(resume_target("D:/a", "D:/b", 47), -1, "a swap withdraws the offer");
        assert_eq!(resume_target("D:/a", "", 47), -1, "…including a swap to no folder at all");
        assert_eq!(resume_target("D:/a", "D:/a", -1), -1, "no target stays no target");
    }

    /// v0.8.120 (design-sweep Y67): a profile that could not be READ and a file that is not a
    /// display profile are two different facts, and they send the photographer to two different
    /// places. Both used to get the matrix/TRC sentence — a confident, specific, wrong diagnosis on
    /// a NAS that had gone to sleep.
    ///
    /// FALSIFIER (L28): collapse `IccFailure::message` to the single old string and the first
    /// assert fails; map the `fs::read` error to `NotMatrixTrc` in `read_display_icc` and the
    /// distinctness assert stops meaning anything (the two arms would share a sentence again).
    #[test]
    fn an_unreadable_profile_is_not_diagnosed_as_the_wrong_profile_type() {
        assert!(
            IccFailure::Unreadable.message().contains("read"),
            "a read failure must talk about reading the file, not about ICC tag types"
        );
        assert!(
            IccFailure::NotMatrixTrc.message().contains("matrix/TRC"),
            "the genuine wrong-type case keeps its (correct) existing message"
        );
        assert_ne!(
            IccFailure::Unreadable.message(),
            IccFailure::NotMatrixTrc.message(),
            "two causes, two sentences"
        );
    }

    #[test]
    fn clamp_pan_pins_to_centre_when_image_fits() {
        // Image no larger than the viewport → no slack → pan forced to (0, 0).
        let (mut px, mut py) = (37.0f32, -12.0f32);
        clamp_pan(&mut px, &mut py, 100.0, 100.0, 200.0, 150.0);
        assert_eq!((px, py), (0.0, 0.0));
    }

    #[test]
    fn clamp_pan_bounds_each_axis_independently() {
        // 200-wide image in a 100-wide viewport → max pan ±50; height fits → y pinned.
        let (mut px, mut py) = (999.0f32, 999.0f32);
        clamp_pan(&mut px, &mut py, 200.0, 80.0, 100.0, 100.0);
        assert_eq!(px, 50.0, "x clamps to +(w-sw)/2");
        assert_eq!(py, 0.0, "y fits → pinned");
        let (mut nx, mut ny) = (-999.0f32, 0.0f32);
        clamp_pan(&mut nx, &mut ny, 200.0, 200.0, 100.0, 100.0);
        assert_eq!((nx, ny), (-50.0, 0.0), "negative x clamps to -(w-sw)/2");
    }

    // ── v0.8.91: the zoomed-pan carry (carry_pan) + aspect-reanchor compensation (reanchor_pan) ──
    //
    // Mirror of the Slint stage transform (main_window.slint): displayed image dims for
    // (aspect, zoom) on a sw×sh stage — wbound picks which axis is stage-pinned.
    fn disp(aspect: f32, zoom: f32, sw: f32, sh: f32) -> (f32, f32) {
        let wbound = (sw / sh) < aspect;
        let (bw, bh) = if wbound { (sw, sw / aspect) } else { (sh * aspect, sh) };
        (bw * zoom, bh * zoom)
    }
    // img-x/img-y from the same transform (the invariant reanchor_pan must preserve).
    fn img_xy(iw: f32, ih: f32, px: f32, py: f32, sw: f32, sh: f32) -> (f32, f32) {
        ((sw - iw) / 2.0 + px, (sh - ih) / 2.0 + py)
    }
    /// A thumb-quantized aspect: the 256px stand-in's integer dims (long side = 256).
    const THUMB_3_2: f32 = 256.0 / 171.0; // a 3:2 source (1.5) quantizes to ~1.497076 (−0.195%)

    #[test]
    fn carry_pan_uniform_folder_is_pixel_identical() {
        // The owner's scenario: same-dims neighbours, small pan, zoomed browse. Both shots
        // first-present their thumbs → identical quantized aspect → the same-aspect arm keeps
        // the pan PIXELS and the clamp is a no-op: byte-exact carry.
        let (sw, sh, z) = (1600.0, 1000.0, 1.08);
        let (iw_old, ih_old) = disp(THUMB_3_2, z, sw, sh);
        let cr = PanCarry {
            px: 8.0,
            py: -25.0,
            fx: 8.0 / iw_old,
            fy: -25.0 / ih_old,
            aspect: THUMB_3_2,
        };
        let (iw_new, ih_new) = disp(THUMB_3_2, z, sw, sh); // uniform folder: identical geometry
        let (mut px, mut py) = carry_pan(cr, THUMB_3_2, iw_new, ih_new);
        clamp_pan(&mut px, &mut py, iw_new, ih_new, sw, sh);
        assert_eq!((px, py), (8.0, -25.0), "uniform folder carries the pan byte-exactly");

        // Mixed presents (old shot settled at the TRUE aspect, new shot thumb-first): the 0.195%
        // delta is inside CARRY_ASPECT_EPS → still the pixel arm; clamp slack (mx=8.42) > pan.
        let (iw_o2, ih_o2) = disp(1.5, z, sw, sh);
        let cr2 = PanCarry { px: 8.0, py: -25.0, fx: 8.0 / iw_o2, fy: -25.0 / ih_o2, aspect: 1.5 };
        let (mut p2x, mut p2y) = carry_pan(cr2, THUMB_3_2, iw_new, ih_new);
        clamp_pan(&mut p2x, &mut p2y, iw_new, ih_new, sw, sh);
        assert_eq!((p2x, p2y), (8.0, -25.0), "thumb-quantization delta stays pixel-exact");
    }

    #[test]
    fn carry_pan_cross_aspect_uses_the_img_dimension_basis() {
        // A genuinely different aspect (5% ≫ EPS) routes to the fractional arm: pan = f·img_dim.
        // On the stage-pinned axis the displayed dim is aspect-independent, so that axis carries
        // pixel-exactly even here; the scaled axis moves proportionally — never amplified.
        let (sw, sh, z) = (1600.0, 1000.0, 2.0);
        let (iw_old, ih_old) = disp(1.5, z, sw, sh); // height-bound: (3000, 2000)
        let cr = PanCarry {
            px: 300.0,
            py: -150.0,
            fx: 300.0 / iw_old,
            fy: -150.0 / ih_old,
            aspect: 1.5,
        };
        let (iw_new, ih_new) = disp(1.575, z, sw, sh); // (3150, 2000)
        let (mut px, mut py) = carry_pan(cr, 1.575, iw_new, ih_new);
        clamp_pan(&mut px, &mut py, iw_new, ih_new, sw, sh);
        assert!((px - 315.0).abs() < 1e-3, "x scales with img_w (300·3150/3000), got {px}");
        assert!((py - -150.0).abs() < 1e-3, "y (stage-pinned img_h) carries exactly, got {py}");
    }

    #[test]
    fn carry_pan_never_collapses_near_the_fit_threshold() {
        // The defect-1 kill test: zoom just past the X fit threshold (z* = sw/(sh·A) = 1.0667),
        // old shot settled TRUE (1.5), new shot presents its thumb (−0.195%). The OLD max-pan
        // basis gave fx·mx_new = 0.8·0.936 = 0.75 (62% off) — and mx_new.max(0) = 0 one step
        // closer to fit, snapping the pan to CENTER permanently. The pixel arm + clamp bounds
        // the error by the max-pan delta (half the img_w delta) instead.
        let (sw, sh, z) = (1600.0, 1000.0, 1.07);
        let (iw_old, ih_old) = disp(1.5, z, sw, sh); // (1605, 1070) → mx_old = 2.5
        let cr = PanCarry {
            px: 2.0,
            py: -30.0,
            fx: 2.0 / iw_old,
            fy: -30.0 / ih_old,
            aspect: 1.5,
        };
        let (iw_new, ih_new) = disp(THUMB_3_2, z, sw, sh); // (1601.87, 1070) → mx_new = 0.936
        let (mut px, mut py) = carry_pan(cr, THUMB_3_2, iw_new, ih_new);
        clamp_pan(&mut px, &mut py, iw_new, ih_new, sw, sh);
        assert!(px > 0.0, "pan must not collapse to center (got {px})");
        let bound = (iw_old - iw_new) / 2.0 + 1e-3; // the aspect-delta bound on the clamp clip
        assert!((2.0 - px) <= bound, "error {} exceeds the aspect-delta bound {bound}", 2.0 - px);
        assert_eq!(py, -30.0, "the unaffected axis carries byte-exactly");
    }

    #[test]
    fn carry_pan_zero_stays_zero_on_every_arm() {
        let cr = PanCarry { px: 0.0, py: 0.0, fx: 0.0, fy: 0.0, aspect: 1.5 };
        assert_eq!(carry_pan(cr, 1.5005, 3000.0, 2000.0), (0.0, 0.0), "same-aspect arm");
        assert_eq!(carry_pan(cr, 0.8, 1600.0, 2000.0), (0.0, 0.0), "fractional arm");
    }

    #[test]
    fn reanchor_pan_keeps_img_xy_invariant_in_both_wbound_branches_and_across_a_flip() {
        let check = |a_old: f32, a_new: f32, z: f32, sw: f32, sh: f32, px: f32, py: f32| {
            let (ow, oh) = disp(a_old, z, sw, sh);
            let (nw, nh) = disp(a_new, z, sw, sh);
            let (px2, py2) = reanchor_pan(px, py, ow, oh, nw, nh);
            let (ox, oy) = img_xy(ow, oh, px, py, sw, sh);
            let (nx, ny) = img_xy(nw, nh, px2, py2, sw, sh);
            assert!((ox - nx).abs() < 1e-3, "img-x moved {ox}→{nx} ({a_old}→{a_new})");
            assert!((oy - ny).abs() < 1e-3, "img-y moved {oy}→{ny} ({a_old}→{a_new})");
        };
        // height-bound → height-bound (landscape stage, aspect < stage aspect): X compensates.
        check(THUMB_3_2, 1.5, 2.0, 1600.0, 1000.0, 300.0, -150.0);
        // width-bound → width-bound (portrait stage): Y compensates, X (stage-pinned) untouched.
        check(THUMB_3_2, 1.5, 2.0, 1000.0, 1600.0, -80.0, 120.0);
        // wbound FLIP: aspect crosses the stage aspect (1.6) — BOTH axes compensate.
        check(1.62, 1.58, 1.5, 1600.0, 1000.0, 100.0, 50.0);
        // no-op: identical dims → identical pan.
        assert_eq!(reanchor_pan(7.0, -3.0, 3000.0, 2000.0, 3000.0, 2000.0), (7.0, -3.0));
    }

    #[test]
    fn reanchor_pan_maps_clamp_edges_to_clamp_edges() {
        // A pan AT the old clamp edge lands exactly on the NEW edge (pan' = ±mx_new), so the
        // mandatory re-clamp after compensation never moves it — the view can't jump.
        let (sw, sh, z) = (1600.0, 1000.0, 2.0);
        let (ow, oh) = disp(THUMB_3_2, z, sw, sh); // (2994.15, 2000)
        let (nw, nh) = disp(1.5, z, sw, sh); // (3000, 2000)
        let mx_old = (ow - sw) / 2.0;
        let mx_new = (nw - sw) / 2.0;
        let (mut px, mut py) = reanchor_pan(mx_old, 0.0, ow, oh, nw, nh);
        assert!((px - mx_new).abs() < 1e-3, "edge → edge exactly (px={px}, mx_new={mx_new})");
        let before = (px, py);
        clamp_pan(&mut px, &mut py, nw, nh, sw, sh);
        // ulp-tolerant: the compensated edge pan may sit one rounding step past mx_new, in which
        // case the clamp snaps it back by that ulp — "no jump" means no visible movement.
        assert!(
            (px - before.0).abs() < 1e-3 && (py - before.1).abs() < 1e-3,
            "the re-clamp must not move the compensated pan ({before:?} → ({px}, {py}))"
        );
    }

    // ══ v1.0.0-rc (FIX 2026-09-07, the owner's field report) — THE FAST POOL'S JOB BODY ═══════


    /// 2026-10-27 (round 2b, owner: "do the check") → 2026-10-28 (the cloud-only round) — **NO
    /// THUMBNAIL JOB READS A FILE THAT IS ONLY IN THE CLOUD**, whatever asked for it: a tile on screen
    /// (explicit), the backdrop or the whole folder (speculative). The worker asks the metadata of the
    /// ONE file a thumbnail reads (the JPEG of a pair) just before the read; an online-only one is
    /// answered empty, is no failure, and is noted by file. A pair whose RAW alone is in the cloud is
    /// read (its JPEG is here). The probe stands in for a placeholder (no test can make one); the
    /// photo's path does not exist, so a read that is tried fails and latches, which tells them apart.
    ///
    /// Round 2b's row "a tile on screen reads it as before" is inverted on purpose: that is the
    /// approved round (owner, 27–28 October). Only the stage's own decode of the photo being viewed
    /// may download.
    ///
    /// FALSIFIER (L28): drop the check in `run_thumb_job_with` and the first row reddens with the read
    /// tried and the failure latched; probe both files (the scan's either-file rule) and the pair row
    /// reddens with the RAW-freed pair skipped.
    #[test]
    fn every_thumbnail_job_skips_a_file_only_in_the_cloud() {
        let dir = std::env::temp_dir().join(format!("falcon-2b-cloud-skip-{}", std::process::id()));
        let shot = falcon_decode::Shot {
            id: 0,
            name: "IMG_0001".into(),
            has_raw: true,
            has_jpg: true,
            raw: Some(dir.join("IMG_0001.CR3")),
            jpg: Some(dir.join("IMG_0001.JPG")),
            kind: SrcKind::Jpeg,
            cloud_placeholder: false,
            sniffed: None,
        };
        assert!(!dir.exists(), "precondition: nothing on disk to read");
        let (res_tx, res_rx) = std::sync::mpsc::channel::<tick::ThumbDrop>();
        let ctx = ThumbWorkerCtx {
            shots: Arc::new(Mutex::new(identity::LiveList::unlanded(vec![shot]))),
            generation: Arc::new(AtomicU64::new(7)),
            sources: Default::default(),
            thumb_res_tx: res_tx,
            output_gamut: Arc::new(AtomicU32::new(0)),
            thumb_failed: Arc::new(Mutex::new(HashSet::new())),
            frost_map: Arc::new(Mutex::new(HashMap::new())),
            auto_orient: Arc::new(AtomicBool::new(true)),
            orient_cache: Arc::new(Mutex::new(OrientCache::new())),
            cloud_skipped: Arc::new(Mutex::new(HashSet::new())),
        };
        // The pair's JPEG was freed up: every kind of job is answered empty, unread, and noted.
        let jpg_freed = |p: &std::path::Path| p.extension().is_some_and(|e| e == "JPG");
        for req in [support::ThumbReq::explicit(0, 7, 0), support::ThumbReq::speculative(0, 7, 0)] {
            ctx.cloud_skipped.lock().unwrap().clear();
            run_thumb_job_with(&ctx, req, jpg_freed);
            let d = res_rx.try_recv().expect("always answered");
            assert_eq!((d.0, d.1, d.2.len(), d.3), (0, 7, 0, 0), "{req:?}: an empty marker frees the pending slot");
            assert!(ctx.thumb_failed.lock().unwrap().is_empty(), "{req:?}: no failure — the read was never tried");
            assert_eq!(
                *ctx.cloud_skipped.lock().unwrap(),
                HashSet::from([(7, 0, support::CloudFile::Finished)]),
                "{req:?}: noted by the file a thumbnail reads"
            );
        }
        // The pair's RAW alone was freed up: a thumbnail reads the JPEG, so it is read (owner answer 3).
        ctx.cloud_skipped.lock().unwrap().clear();
        let raw_freed = |p: &std::path::Path| p.extension().is_some_and(|e| e == "CR3");
        run_thumb_job_with(&ctx, support::ThumbReq::explicit(0, 7, 0), raw_freed);
        assert!(res_rx.try_recv().is_ok());
        assert!(ctx.thumb_failed.lock().unwrap().contains(&(7, 0)), "a pair with its JPEG here is read (here: no such file)");
        assert!(ctx.cloud_skipped.lock().unwrap().is_empty(), "…and nothing is noted");
        // …and so is a job for a pair still on this device.
        ctx.thumb_failed.lock().unwrap().clear();
        run_thumb_job_with(&ctx, support::ThumbReq::speculative(0, 7, 0), |_: &std::path::Path| false);
        assert!(res_rx.try_recv().is_ok());
        assert!(ctx.thumb_failed.lock().unwrap().contains(&(7, 0)), "a local file is read");
        assert!(ctx.cloud_skipped.lock().unwrap().is_empty());
        // A RAW-only photo's thumbnail is its RAW's embedded preview: that file is the one asked about.
        ctx.thumb_failed.lock().unwrap().clear();
        {
            // Another photo for the worker to read, not a correction of the one before: a new list.
            let mut s = ctx.shots.lock().unwrap();
            let mut v = s.to_vec();
            v[0].jpg = None;
            v[0].has_jpg = false;
            *s = identity::LiveList::unlanded(v);
        }
        run_thumb_job_with(&ctx, support::ThumbReq::speculative(0, 7, 0), raw_freed);
        assert!(res_rx.try_recv().is_ok());
        assert!(ctx.thumb_failed.lock().unwrap().is_empty(), "a cloud-only RAW is not read");
        assert!(ctx.cloud_skipped.lock().unwrap().contains(&(7, 0, support::CloudFile::Raw)), "…and noted as the RAW");
    }

    /// Round 2b review P1 — **AN OLD FOLDER'S BLUR SOURCE NEVER REACHES THE NEXT FOLDER'S PHOTO.** A
    /// thumbnail job that passed its generation check, then lost the race to a folder switch (the
    /// generation moved and `Film::on_folder_swap` cleared the map), must not park its blur source in
    /// the new folder's map, where the new photo at the same index would copy it as its backdrop. The
    /// switch is injected through the job's own cloud probe, which runs after that check and before
    /// the decode and the park. The control leg shows a parked source IS what the reader copies.
    ///
    /// Honest limit: HEAD's old pre-lock recheck also passes this row (it sees the bump made earlier);
    /// the gap between the question and the lock is pinned by
    /// `folder_grid::tests::frost_feed_tests::the_blur_source_is_parked_only_while_its_folder_is_open_asked_under_the_lock`.
    /// This row pins that the real worker's write goes through the generation-guarded park.
    ///
    /// FALSIFIERS: pass `|| true` as the worker's `still_open`, or insert into the map directly, and the
    /// "old source refused" row reddens.
    #[test]
    fn an_old_folders_blur_source_never_reaches_the_next_folders_photo() {
        let dir = std::env::temp_dir().join(format!("falcon_frost_swap_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (64u32, 48u32);
        let mut rgb = vec![0u8; (w as usize) * (h as usize) * 3];
        for (i, px) in rgb.iter_mut().enumerate() {
            *px = ((i * 37) & 0xff) as u8;
        }
        let bytes = falcon_decode::encode_jpeg_rgb(&rgb, w, h, 90).expect("encode the fixture");
        std::fs::write(dir.join("old.jpg"), &bytes).expect("write the fixture");
        let shots = falcon_decode::scan_folder(&dir).expect("scan the fixture folder");
        assert_eq!(shots.len(), 1, "premise: one shot at index 0");

        let film = Film::new();
        let generation = Arc::new(AtomicU64::new(7));
        let (res_tx, res_rx) = std::sync::mpsc::channel::<tick::ThumbDrop>();
        let ctx = ThumbWorkerCtx {
            shots: Arc::new(Mutex::new(identity::LiveList::unlanded(shots))),
            generation: generation.clone(),
            sources: film.sources.clone(),
            thumb_res_tx: res_tx,
            output_gamut: Arc::new(AtomicU32::new(0)),
            thumb_failed: film.failed.clone(),
            frost_map: film.frost.clone(),
            auto_orient: Arc::new(AtomicBool::new(true)),
            orient_cache: Arc::new(Mutex::new(OrientCache::new())),
            cloud_skipped: film.cloud_skipped.clone(),
        };
        // A different frame for the next folder's photo at index 0: a reader that copies a parked
        // source returns the parked bytes, never this frame's own blur.
        let frame: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, 40, 200, 255]).collect();
        let misses = AtomicUsize::new(0);

        // ── Control: no switch. The source parks, and the reader copies exactly it.
        run_thumb_job_with(&ctx, support::ThumbReq::speculative(0, 7, 0), |_: &std::path::Path| false);
        let d = res_rx.try_recv().expect("answered");
        assert!(!d.2.is_empty(), "premise: the thumbnail decoded");
        let (parked, gamut) = {
            let m = film.frost.lock().unwrap();
            let e = m.get_at(0).expect("the open folder's source is parked").clone();
            (e.0, e.3)
        };
        let (got, ..) = support::fast_blur_mip(&frame, w, h, identity::live_id(0), gamut, &film.frost, true, &misses, true);
        assert_eq!((&got[..], misses.load(Ordering::Relaxed)), (&parked[..], 0), "a parked source is what the reader copies");

        // ── The review's interleaving: the job passes its check, then the folder switches (the
        //    generation moves, the map is cleared), then the job reaches its park.
        film.on_folder_swap();
        let switched = std::cell::Cell::new(false);
        let swap_mid_job = |_: &std::path::Path| {
            if !switched.replace(true) {
                generation.fetch_add(1, Ordering::Relaxed);
                film.on_folder_swap();
            }
            false
        };
        run_thumb_job_with(&ctx, support::ThumbReq::speculative(0, 7, 0), swap_mid_job);
        assert!(switched.get(), "premise: the switch ran inside the job, after its generation check");
        let d = res_rx.try_recv().expect("answered");
        assert!(!d.2.is_empty() && d.1 == 7, "premise: the job ran on to its park, for the old folder");
        assert!(film.frost.lock().unwrap().get_at(0).is_none(), "the old folder's source is refused");
        let (got, ..) = support::fast_blur_mip(&frame, w, h, identity::live_id(0), gamut, &film.frost, true, &misses, true);
        assert_eq!(misses.load(Ordering::Relaxed), 1, "the next folder's photo misses…");
        assert_eq!(
            got,
            falcon_decode::downscale_frost_rgba(&frame, w, h, BLUR_DIM).0,
            "…and builds its backdrop from its own frame"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
