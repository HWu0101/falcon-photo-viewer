//! Owner-approved identity card. Links are fixed targets, never photo-supplied commands.
//! About also owns the language restart note, the diagnostic controls and the developer HUD.
//!
//! `wire_card` installs the card and its link handler at startup. `wire` registers the
//! language, diagnostic and HUD controls. `frame` publishes the HUD at its original timer step.
//!
//! Readable by others: the window builds `State`; no fields are exposed.
use crate::MainWindow;
use crate::{active_log_path, i18n, support, FastCache, DetailCache, RoiTile};
#[cfg(windows)]
use crate::{scroll_trace, Path};
use crate::window_state::{Frame, Shared};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use slint::ComponentHandle;

pub(crate) const REPOSITORY: &str = "https://github.com/HWu0101/falcon-photo-viewer";
pub(crate) const INSTAGRAM: &str = "https://www.instagram.com/hwuphoto/";
pub(crate) const LINKEDIN: &str = "https://www.linkedin.com/in/hancheng-wu-325794321";
/// 1.1.0-rc.1: "Check for updates" opens the latest release in the browser; Falcon itself makes no
/// network request.
pub(crate) const RELEASES: &str = "https://github.com/HWu0101/falcon-photo-viewer/releases/latest";

fn target(kind: i32) -> Option<&'static str> {
    match kind { 0 => Some(REPOSITORY), 1 => Some(INSTAGRAM), 2 => Some(LINKEDIN), 3 => Some(RELEASES), _ => None }
}

pub(crate) fn wire_card(app: &MainWindow, open: impl Fn(&str) -> std::io::Result<()> + 'static) {
    app.set_about_repository(REPOSITORY.into());
    let weak = app.as_weak();
    app.on_about_link_requested(move |kind| {
        let Some(app) = weak.upgrade() else { return };
        if !app.get_about_open() { return; }
        let Some(url) = target(kind) else { return };
        match open(url) {
            Ok(()) => app.set_about_error("".into()),
            Err(e) => app.set_about_error(tr_format!("Couldn't open the link: {error}", error = e).into()),
        }
    });
}

pub(crate) fn open_external(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(window: *mut core::ffi::c_void, operation: *const u16,
                file: *const u16, parameters: *const u16, directory: *const u16, show: i32) -> *mut core::ffi::c_void;
        }
        let target: Vec<u16> = std::ffi::OsStr::new(url).encode_wide().chain(Some(0)).collect();
        let result = unsafe { ShellExecuteW(std::ptr::null_mut(), std::ptr::null(), target.as_ptr(),
            std::ptr::null(), std::ptr::null(), 1) } as usize;
        if result <= 32 { return Err(std::io::Error::other(format!("Windows link handler returned {result}"))); }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let program = if cfg!(target_os = "macos") { "/usr/bin/open" } else { "xdg-open" };
        // `open`/`xdg-open` return after dispatch (no -W); reap the helper and report failure.
        let status = std::process::Command::new(program).arg(url).status()?;
        if status.success() { Ok(()) } else { Err(std::io::Error::other(format!("Link handler exited with {status}"))) }
    }
}


#[derive(Default)]
pub(crate) struct State {
    local: Local,
}

#[derive(Default)]
struct Local {
    last_hud: RefCell<String>,
}

pub(crate) fn wire(app: &MainWindow, _shared: &Shared) {
    app.on_diagnostic_logging_toggled(|enabled| {
        support::set_diagnostic_logging(enabled);
        if !enabled { crate::zoom_trace::cancel(); }
        #[cfg(windows)]
        scroll_trace::enabled(enabled);
    });
    let lw = app.as_weak();
    app.on_language_picked(move |row| {
        // The row is saved by the periodic settings snapshot; only the restart note needs Rust.
        if let Some(a) = lw.upgrade() {
            a.set_language_restart(i18n::app_picker_needs_restart(row));
        }
    });
    let aw = app.as_weak();
    app.on_toggle_hud(move || {
        if let Some(a) = aw.upgrade() {
            let v = a.get_dev_hud();
            a.set_dev_hud(!v);
        }
    });

    // Reveal falcon.log in Explorer — quick access to the audit trail for the cull/export
    // file operations (Tier-3 "View Logs"; the log is where a failed copy/move/export shows up).
    app.on_show_log(move || {
        if let Some(p) = active_log_path() {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let windir = std::env::var("SystemRoot")
                    .or_else(|_| std::env::var("WINDIR"))
                    .unwrap_or_else(|_| r"C:\Windows".to_string());
                let exe = Path::new(&windir).join("explorer.exe");
                let mut command = std::process::Command::new(exe);
                if p.is_file() { command.raw_arg(format!("/select,\"{}\"", p.display())); }
                else if let Some(parent) = p.parent() { command.arg(parent); }
                let _ = command.spawn();
            }
            #[cfg(target_os = "macos")]
            {
                let mut command = std::process::Command::new("/usr/bin/open");
                if p.is_file() { command.arg("-R").arg(&p); }
                else if let Some(parent) = p.parent() { command.arg(parent); }
                let _ = command.spawn();
            }
            #[cfg(not(any(windows, target_os = "macos")))]
            let _ = p;
        }
    });
}

/// The developer overlay's word for what browsing decodes, on its `scrub` line: `ultrafast` while Ultrafast is on (the
/// camera's stored preview; the main session for the owner, 7 December 2026: a text a change made untrue is corrected in
/// the same job), otherwise the Faster/Sharper choice's tier (§43: the fast tier is always window-adaptive, the choice
/// IS the bracketing pick).
#[must_use]
pub(crate) fn hud_scrub_mode(quality_super: bool, ultrafast: bool) -> &'static str {
    if ultrafast {
        "ultrafast"
    } else if quality_super {
        "supersample"
    } else {
        "subsample"
    }
}

/// 10) HUD text (dev overlay; pushed only on change). Read-only over the caches/budgets.
pub(crate) fn frame(
    frame: &Frame<'_>,
    actual_vram: u64,
    shown: &RefCell<Option<support::ShownRec>>,
    shown_dims: &RefCell<(u32, u32)>,
    last_detail_ms: &Cell<u32>,
    last_detail_gpu: &Cell<bool>,
    scrub_dim_atomic: &AtomicU32,
    cache: &RefCell<FastCache>,
    detail: &RefCell<DetailCache>,
    roi_tiles: &RefCell<Vec<RoiTile>>,
    fast_budget: &Cell<u64>,
    detail_budget: &Cell<u64>,
    cur_fps: &Cell<u32>,
    prefetch_ahead: &Cell<usize>,
    prefetch_behind: &Cell<usize>,
    nvjpeg_ready: &AtomicBool,
) {
    let app = frame.app;
    let last_hud = &frame.shared.about.local.last_hud;
    if app.get_dev_hud() {
        let (sw, sh) = *shown_dims.borrow();
        let is_full = matches!(*shown.borrow(), Some((_, true, _)));
        let dms = last_detail_ms.get();
        let detail_line = if dms == 0 {
            "detail  —".to_string()
        } else {
            format!("detail  {} ms · {}", dms, if last_detail_gpu.get() { "GPU" } else { "CPU" })
        };
        let scrub_dim = scrub_dim_atomic.load(Ordering::Relaxed);
        let scrub_mode = hud_scrub_mode(app.get_quality_super() != 0, app.get_ultrafast());
        // VRAM accounting (current cache usage vs the live budget) + region tile size.
        let mb = |b: u64| b / 1_000_000;
        let fast_bytes: u64 =
            cache.borrow().values().map(|e| e.w as u64 * e.h as u64 * 4).sum();
        let det_bytes: u64 =
            detail.borrow().values().map(|(_, w, h)| *w as u64 * *h as u64 * 4).sum();
        let (roi_n, roi_bytes) = {
            let t = roi_tiles.borrow();
            (t.len(), t.iter().map(|x| x.bytes).sum::<u64>())
        };
        let region_line = format!(
            "region  {} · {} tiles {} MB",
            if app.get_region_active() { "on" } else { "off" },
            roi_n,
            roi_bytes / 1_000_000
        );
        let budget_src = if app.get_sim_vram_gb() > 0 {
            format!("SIM {}GB", app.get_sim_vram_gb())
        } else {
            format!("auto {}GB", actual_vram / 1_000_000_000)
        };
        // v0.8.150 (J2): `N fps` → `N photos/s`. The number never changed meaning; the label did,
        // to the one it always had (see `update_photo_rate`). The dev HUD is where a developer
        // forms an intuition about the app's rates, so a mislabelled one there is worse than none.
        let hud = format!(
            "{} photos/s\nshown   {} {}×{} @{:.1}×\nscrub   {} px ({})\nhi-res  {}\n{}\n{}\nvram    fast {}/{} · full {}/{} MB\nbudget  {} · win {}+{}\nnvJPEG  {}\ncache   {} fast / {} full",
            cur_fps.get(),
            if is_full { "full" } else { "fast" },
            sw,
            sh,
            app.get_zoom(),
            scrub_dim,
            scrub_mode,
            if app.get_roi_hi_res() { "on · tile zoom" } else { "off · full image" },
            detail_line,
            region_line,
            mb(fast_bytes),
            mb(fast_budget.get()),
            mb(det_bytes),
            mb(detail_budget.get()),
            budget_src,
            prefetch_ahead.get(),
            prefetch_behind.get(),
            if nvjpeg_ready.load(Ordering::Relaxed) { "available" } else { "—" },
            cache.borrow().len(),
            detail.borrow().len(),
        );
        if *last_hud.borrow() != hud {
            app.set_hud_text(hud.as_str().into());
            *last_hud.borrow_mut() = hud;
        }
    }
}

#[cfg(test)]
#[path = "about_tests.rs"]
mod tests;
