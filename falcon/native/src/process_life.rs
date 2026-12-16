//! The process from start to exit: the shutdown steps and the Mac's system quit, the single-instance claim, the
//! open-folders registry and its heartbeat, the diagnostic log (its folder, `log_init`, `log_event`, the in-session
//! cap), the stale temp files reaped at folder load, and the file associations (`ASSOC_FAMILIES`, their steps and the
//! Mac's captured default handlers).
use super::*;

// ─── v0.8.128 (J10 / A1.2): THE SHUTDOWN ORDER, AS A DECIDABLE OBJECT ──────────────────────────
// Five routes reach `quit_event_loop` and one more exits the loop with an error, and every one of
// them lands on the same tail in `main()`. The tail's ORDER is load-bearing — the staged-edit revert
// must precede the settings snapshot it protects, the worker hand-offs must be drained before the
// selection flush that persists them, and the writer barrier must be last or the flushes it exists
// to make durable are not — but it was a sequence of statements, so nothing could assert it.
//
// `graceful_shutdown` decides WHICH steps run and IN WHAT ORDER and does nothing else: the caller
// hands it one dispatcher, and a test hands it a recorder. It is also the `Once` latch: the hook
// path (`applicationShouldTerminate:` → quit → the loop returns → the tail) and any future second
// caller must never re-run a flush over state a first pass already wrote.

/// One step of the shutdown tail, in the order [`graceful_shutdown`] emits them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShutdownStep {
    /// Wait (bounded) for an in-flight file operation to reach its safe boundary. Fix round 1
    /// (1 November, CS-32): emitted whenever a file operation is still running at exit, on both
    /// platforms (`shutdown_waits_for_file_op`), not only on the immediate-quit route (⌘Q /
    /// `applicationShouldTerminate:`). Windows used to skip it, so a second × mid-Apply left the
    /// photos written after the drain listed as pending. The window has already closed by then.
    AwaitFileOpBoundary,
    /// Drain the apply-rotations worker hand-off so shots already written to disk stop being
    /// listed as pending in the folder's journal.
    DrainAppliedRotations,
    /// Drain the async file-picker channel (a colour profile / watermark chosen in the last frame).
    DrainPickerResults,
    /// Revert staged (uncommitted) keybind + preset edits BEFORE the settings snapshot reads them.
    RevertStagedEdits,
    /// Write settings.json.
    SaveSettings,
    /// Write the current folder's selection JSON (ratings, marks, rotations, attrs).
    FlushSelection,
    /// Date taken sort: send every `falcon.cache` removal still waiting its 20 seconds, and refuse
    /// further cache writes. Before the barrier, which makes them happen.
    RemoveDateCaches,
    /// Drain the background writer so both files above are actually on disk.
    WriterBarrier,
    /// Drop our entry from the multi-instance open-folders registry.
    UnregisterFolder,
}

/// v0.8.128 (SEL-LAG P3): the tick profiler's report threshold, in ms, from `FALCON_TICK_PROF_MS`.
///
/// A SEPARATE variable from `FALCON_TICK_PROF` on purpose. That one is the ENABLE switch and every
/// runbook, test doc and archived measurement session in this repo spells it `FALCON_TICK_PROF=1` —
/// re-reading its value as a threshold would silently turn all of them into a 1 ms threshold, i.e.
/// a per-step line on every tick, which is the one setting that makes the profiler useless. So the
/// switch keeps its exact meaning and the threshold gets its own name.
///
/// `None` (unset), an unparseable value, or `0` all answer the historical 25 ms — a threshold of
/// zero would log every tick, which is a footgun rather than a feature, and an unreadable value must
/// never quietly change what a measurement run reports. Pure → unit-tested on any platform.
pub(crate) fn tick_prof_threshold_ms(raw: Option<&str>) -> u32 {
    const DEFAULT_MS: u32 = 25;
    match raw.and_then(|s| s.trim().parse::<u32>().ok()) {
        Some(n) if n > 0 => n,
        _ => DEFAULT_MS,
    }
}

/// Has the shutdown tail already run? Process-global, because the whole point is that a second
/// arrival must not re-run it.
static SHUTDOWN_ONCE: std::sync::Once = std::sync::Once::new();

/// THE ORDER. Emits every step the tail must run, in the one sequence that is correct.
/// `wait_for_file_op` = [`shutdown_waits_for_file_op`]'s answer (fix round 1: a file operation in
/// flight, or the ⌘Q latch); the boundary wait is the only conditional step, so an idle exit costs
/// nothing. Deliberately free of the `Once` so a test can run it as often as it likes — the latch
/// belongs to the wrapper, and a step order nobody can call twice is a step order nobody can test.
pub(crate) fn graceful_shutdown_steps(wait_for_file_op: bool, step: &mut dyn FnMut(ShutdownStep)) {
    if wait_for_file_op {
        step(ShutdownStep::AwaitFileOpBoundary);
    }
    step(ShutdownStep::DrainAppliedRotations);
    step(ShutdownStep::DrainPickerResults);
    step(ShutdownStep::RevertStagedEdits);
    step(ShutdownStep::SaveSettings);
    step(ShutdownStep::FlushSelection);
    step(ShutdownStep::RemoveDateCaches);
    step(ShutdownStep::WriterBarrier);
    step(ShutdownStep::UnregisterFolder);
}

/// Fix round 1 (1 November, CS-32): does this exit wait for a file operation first? Yes on the
/// immediate-quit route (⌘Q / the Mac terminate hook, as before) and, on both platforms, whenever
/// one is still running (`sel_busy`, or a file queue that isn't quiet): a second × mid-Apply, a
/// device-lost exit. The save sequence raises `op_cancel` before the wait, so it ends after the photo
/// or file in flight. A queued delete has no cancel: it runs, within the wait's 10 s bound.
pub(crate) fn shutdown_waits_for_file_op(immediate: bool, file_op_busy: bool) -> bool {
    immediate || file_op_busy
}

/// [`graceful_shutdown_steps`] behind the process `Once`. Returns `false` when a previous arrival
/// already ran the tail — in which case NOTHING is emitted, which is the point: a second pass would
/// write a settings snapshot over one already flushed and take a second 10 s writer barrier.
pub(crate) fn graceful_shutdown(wait_for_file_op: bool, step: &mut dyn FnMut(ShutdownStep)) -> bool {
    let mut ran = false;
    SHUTDOWN_ONCE.call_once(|| {
        ran = true;
        // v0.8.151 (F2), and the ORDER here is the whole of it. From this instant the tail's log
        // lines are written inline, because the writer thread is torn down with the process and a
        // queued "shutdown: …" is a line nobody ever reads. The short barrier immediately after
        // drains what is ALREADY queued, so the tail's inline lines cannot appear ahead of lines
        // logged before it — 2 s, not the tail's own 10 s, because this one is about log ORDER and
        // the durability barrier still runs at its proper place in the sequence.
        log_inline_from_now();
        crate::ui_thread::allowed("the shutdown waits for the log lines already queued, on whichever thread ends the app", 250,
            || writer_barrier_for(Vec::new(), std::time::Duration::from_secs(2)));
        graceful_shutdown_steps(wait_for_file_op, step);
    });
    ran
}

// ─── 1.0.16 (Mac log-out): a SYSTEM quit saves first, then says yes ────────────────────────────
// macOS asks every app `applicationShouldTerminate:` before it logs out, restarts or shuts down.
// Up to 1.0.15 Falcon answered Cancel to every such request and saved after its own event loop
// ended: the save was safe, but macOS read the Cancel as "Falcon interrupted log out". Now a
// RECOGNISED system request runs the same save sequence inside the callback and answers Now only
// once it has returned. Every other request (⌘Q before the menu graft, Dock → Quit, a script's
// quit) keeps the old Cancel + leave-the-loop route, and Windows never reaches any of this. The
// Apple-event reading lives in `macos_open.rs`; the decisions live here, platform-free, so the
// Windows suite drives them.

/// A four-character code as the Apple Event Manager stores it (`'quit'` → 0x7175_6974).
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
const fn four_char_code(code: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*code)
}

/// `kCoreEventClass` / `kAEQuitApplication` (AppleEvents.h): the event a polite quit arrives as.
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) const AE_CORE_EVENT_CLASS: u32 = four_char_code(b"aevt");
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) const AE_QUIT_APPLICATION: u32 = four_char_code(b"quit");
/// `kAEQuitReason` (AERegistry.h): the quit event's attribute that says why.
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) const AE_QUIT_REASON: u32 = four_char_code(b"why?");

/// The quit reasons that mean the system is ending the session, each with the name the log uses.
/// The first four are the reasons AERegistry.h documents for `kAEQuitReason`; the last three are
/// the older log-out / restart-dialog / shut-down-dialog codes, which Wine's Mac driver also reads
/// as quit reasons. Anything else, including no reason at all, is an ordinary quit.
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) const SYSTEM_QUIT_REASONS: [(u32, &str); 7] = [
    (four_char_code(b"quia"), "quit all"),  // kAEQuitAll
    (four_char_code(b"shut"), "shut down"), // kAEShutDown
    (four_char_code(b"rest"), "restart"),   // kAERestart
    (four_char_code(b"rlgo"), "log out"),   // kAEReallyLogOut
    (four_char_code(b"logo"), "log out"),   // kAELogOut
    (four_char_code(b"rrst"), "restart"),   // kAEShowRestartDialog
    (four_char_code(b"rsdn"), "shut down"), // kAEShowShutdownDialog
];

/// What one terminate request turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) enum QuitRequest {
    /// ⌘Q before the menu graft, Dock → Quit, a script's quit, or a reason not listed above.
    Ordinary,
    /// Log out, restart, shut down or a coordinated quit-all: `reason` is the code, `name` its
    /// log name.
    System { reason: u32, name: &'static str },
}

/// Classify one `applicationShouldTerminate:` call. `event` is the current Apple event's
/// (class, id), `None` when there is none (⌘Q, `terminate:` from code); `reason` is its
/// `kAEQuitReason` attribute, `None` when absent or unreadable. Only a `quit` event carrying a
/// listed reason is a system request: an Apple event alone proves nothing (Dock → Quit sends one).
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) fn classify_quit_request(event: Option<(u32, u32)>, reason: Option<u32>) -> QuitRequest {
    if event != Some((AE_CORE_EVENT_CLASS, AE_QUIT_APPLICATION)) {
        return QuitRequest::Ordinary;
    }
    let Some(code) = reason else { return QuitRequest::Ordinary };
    SYSTEM_QUIT_REASONS
        .iter()
        .find(|(c, _)| *c == code)
        .map_or(QuitRequest::Ordinary, |&(reason, name)| QuitRequest::System { reason, name })
}

/// A four-character code for the log: `'rlgo'` when all four bytes are printable ASCII, hex
/// otherwise, so an unexpected reason on a tester's Mac is still readable.
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) fn four_char_code_text(code: u32) -> String {
    let bytes = code.to_be_bytes();
    if bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
        format!("'{}'", String::from_utf8_lossy(&bytes))
    } else {
        format!("0x{code:08x}")
    }
}

/// The answer `applicationShouldTerminate:` gives AppKit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) enum TerminateReply {
    /// `NSTerminateNow`: the save sequence has run; AppKit may end the process.
    Now,
    /// `NSTerminateCancel`: not now. Falcon leaves under its own power, or is already saving.
    Cancel,
}

/// Where the system-quit save stands. One per process, kept on the main thread by `macos_open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemQuitState {
    #[cfg_attr(not(any(target_os = "macos", test)), expect(dead_code, reason = "read only on macOS; the tests build it on every host"))]
    Idle,
    /// The save sequence is running inside the callback. A request arriving now (from a nested
    /// event loop) must neither approve termination early nor start the save again.
    #[cfg_attr(not(any(target_os = "macos", test)), expect(dead_code, reason = "read only on macOS; the tests build it on every host"))]
    Running,
    /// The save sequence has returned (inside the callback, or after the loop). Saying yes is safe.
    Complete,
    /// The save sequence was missing or panicked. Never claim it ran; Falcon leaves the old way.
    #[cfg_attr(not(any(target_os = "macos", test)), expect(dead_code, reason = "read only on macOS; the tests build it on every host"))]
    Failed,
}

/// Which exit is running the shared save sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveRoute {
    /// The event loop has ended (window ×, ⌘Q through the menu, Dock → Quit, a device-lost exit…).
    /// `immediate` is the ⌘Q / terminate latch: wait for an in-flight file operation's boundary.
    AfterLoop { immediate: bool },
    /// macOS is ending the session: runs inside `applicationShouldTerminate:`, before the reply,
    /// with the event loop still alive underneath — so it stops the tick and hides the window first.
    System,
}

/// The save sequence both exits share. `main()` builds it once; whichever exit runs first takes it,
/// so it cannot run twice (the process `Once` inside [`graceful_shutdown`] is the second guard).
pub(crate) type SaveSequence = Box<dyn FnOnce(SaveRoute)>;

/// 1.0.16 (review R2): run one PRESENTATION step of the save sequence — hiding the window, the Mac
/// title-bar cleanup — so that a panic in it is logged and the durable save that follows still
/// runs. Only for steps that write nothing; the saving steps stay unguarded, so a failure there is
/// never mistaken for a save. Returns whether the step finished.
pub(crate) fn guard_teardown(what: &str, step: impl FnOnce()) -> bool {
    let finished = std::panic::catch_unwind(std::panic::AssertUnwindSafe(step)).is_ok();
    if !finished {
        log_event(&format!("shutdown: {what} failed (recovered) — the save continues"));
    }
    finished
}

/// What the terminate decision may ask the Mac side to do. Closures, so a test can record them.
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) struct TerminateHooks<'a> {
    /// Raise the copy/move and export cancel latches so in-flight batches stop at a file boundary.
    pub(crate) raise_cancels: &'a mut dyn FnMut(),
    /// Ask Slint to leave the event loop; `main()` then saves after the loop, as before 1.0.16.
    pub(crate) leave_loop: &'a mut dyn FnMut(),
    /// Take the registered save sequence out of its storage (`None` if none is there). The
    /// storage's borrow must end before the sequence runs.
    pub(crate) take_save: &'a mut dyn FnMut() -> Option<SaveSequence>,
}

/// Decide one `applicationShouldTerminate:` call. `first_arrival` is true for the first request of
/// either kind (the cancels are raised once). An ORDINARY request keeps the pre-1.0.16 behaviour
/// exactly: the first one leaves the loop, every one answers Cancel. A SYSTEM request runs the save
/// sequence right here and answers Now only after it returns. If the sequence is missing or panics,
/// it refuses (Cancel) and leaves the loop the old way rather than report a save that did not
/// finish; a partly run sequence is not retried (its `Once` may be poisoned).
#[cfg(any(target_os = "macos", test))] // the caller is the Mac terminate hook; pinned by tests on every host
pub(crate) fn answer_terminate_request(
    request: QuitRequest,
    first_arrival: bool,
    state: &std::cell::Cell<SystemQuitState>,
    hooks: &mut TerminateHooks<'_>,
) -> TerminateReply {
    if first_arrival {
        (hooks.raise_cancels)();
    }
    if request == QuitRequest::Ordinary {
        if first_arrival {
            (hooks.leave_loop)();
        }
        return TerminateReply::Cancel;
    }
    match state.get() {
        SystemQuitState::Idle => {}
        SystemQuitState::Complete => return TerminateReply::Now,
        SystemQuitState::Running => {
            log_event("terminate: a system quit arrived while the save sequence is running — not yet (Cancel)");
            return TerminateReply::Cancel;
        }
        SystemQuitState::Failed => return TerminateReply::Cancel,
    }
    state.set(SystemQuitState::Running);
    let Some(save) = (hooks.take_save)() else {
        state.set(SystemQuitState::Failed);
        log_event("terminate: no save sequence is registered — refusing termination; leaving the loop instead");
        (hooks.leave_loop)();
        return TerminateReply::Cancel;
    };
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| save(SaveRoute::System))).is_err() {
        state.set(SystemQuitState::Failed);
        log_event("terminate: the save sequence panicked — refusing termination (not reported as saved); leaving the loop");
        (hooks.leave_loop)();
        return TerminateReply::Cancel;
    }
    state.set(SystemQuitState::Complete);
    TerminateReply::Now
}


/// Best-effort sweep of our own crashed-run temp files (`*.falcontmp`) in `dir`. A completed write
/// renames its temp away in milliseconds, so any `.falcontmp` still present AND older than 60 s is a
/// leftover from a crash/power-loss mid-write — safe to remove. The age gate means a CONCURRENT second
/// Falcon instance's in-flight temp (multi-instance is intentionally allowed) is never reaped. Called at
/// folder-load time (the scan already walks the dir) + at startup for the config dir — NOT per write.
pub(crate) fn reap_stale_temps(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let now = std::time::SystemTime::now();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) == Some("falcontmp") {
            let stale = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age.as_secs() > 60);
            if stale {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

// ───────────── open-folders registry (v0.8.36, ITEM 3 — same-folder multi-instance warning) ─────────────
// Multi-instance is intentionally allowed, so two windows CAN open the same shoot folder — where
// review edits become last-writer-wins. We WARN (never block) via a tiny registry file kept in
// %LOCALAPPDATA%\Falcon (NEVER in the shoot folder — hard constraint): pid → folder + heartbeat. An
// entry is LIVE only if its heartbeat is fresh AND its pid is still running; stale entries are pruned on
// every write, so a crashed instance self-heals (its entry ages out / its pid reads dead).

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct OpenFolderEntry {
    pid: u32,
    folder: String,
    heartbeat_ms: u64,
}
/// Heartbeat refresh cadence is ~25 s (see `heartbeat_open_folder`); an entry older than 90 s (3×) with
/// no refresh is stale even if its pid check is unavailable (the cross-platform backstop).
const OPEN_FOLDER_STALE_MS: u64 = 90_000;

fn open_folders_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("open_folders.json"))
}

/// v0.8.151: the byte cap the CONFIG-dir reads never had, with the same stated reason its two
/// shoot-folder peers carry ([`SELECTION_MAX_BYTES`], `EXPORT_MANIFEST_MAX_BYTES`):
/// `read_to_string` sizes its buffer from the file length, so reading an unbounded file is an
/// unbounded allocation. `settings.json` and `open_folders.json` live in a
/// user-editable directory and had no stat in front of them at all — and `preserve_corrupt_file`
/// cannot help, because it only runs AFTER the read has been attempted.
///
/// 16 MB, matching its peers. A real settings.json is a few KB; a real registry is a few hundred
/// bytes per open instance.
pub(crate) const CONFIG_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// PURE: is a config file of `len` bytes over the cap? `None` (stat failed / missing) reads as
/// under-cap so the normal read path runs and reports the real error — the
/// [`over_selection_cap`] rule, verbatim. Unit-tested.
fn over_config_cap(len: Option<u64>) -> bool {
    len.is_some_and(|n| n > CONFIG_MAX_BYTES)
}

/// One cheap metadata stat in front of a config-dir read. Over the cap the file is treated as
/// ABSENT and **left exactly as it is on disk** — never preserved-aside, never overwritten by the
/// recovery path — which is the selection reader's policy and for the same reason: the user's bytes
/// are the only copy. Logs one honest line **per (file, session)**.
///
/// v0.8.153 (skeptic A / Y10) — WHY THE LINE IS THROTTLED. One of the two readers is once-per-
/// event (`settings`) but the other is not: `read_open_folders` runs from the heartbeat,
/// so an over-cap `open_folders.json` — a file the policy DELIBERATELY refuses to touch, meaning it
/// can never be fixed by the app — would emit this line every 25 s for the whole session. That is a
/// falcon.log the shape of one repeated sentence, and it is the log a crash report would arrive
/// with. The fact is worth saying once; saying it 2,400 times is worth nothing more.
pub(super) fn config_file_over_cap(p: &Path, what: &'static str) -> bool {
    let len = std::fs::metadata(p).map(|m| m.len()).ok();
    if over_config_cap(len) {
        // Keyed by the ARTEFACT, not the path: the two config files are named at their call sites
        // and there is exactly one of each per session.
        static SAID: std::sync::OnceLock<Mutex<HashSet<&'static str>>> = std::sync::OnceLock::new();
        let first = SAID
            .get_or_init(|| Mutex::new(HashSet::new()))
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(what);
        if first {
            log_event(&format!(
                "{what}: {} is {} bytes, past the {CONFIG_MAX_BYTES}-byte cap — treated as absent (file left untouched; said once per session)",
                p.display(),
                len.unwrap_or(0)
            ));
        }
        return true;
    }
    false
}
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
/// Canonical string for comparing two folder paths (case-insensitive on Windows; both instances
/// canonicalize the SAME dir so the `\\?\` prefix matches). Falls back to the raw path if canonicalize
/// fails (e.g. a folder that has since vanished).
fn normalize_folder(dir: &Path) -> String {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()).to_string_lossy().to_string()
}
fn folders_eq(a: &str, b: &str) -> bool {
    #[cfg(windows)]
    {
        a.eq_ignore_ascii_case(b)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}
/// Is `pid` a running process? Windows: OpenProcess + STILL_ACTIVE. Elsewhere: unknown → `true` so the
/// heartbeat-staleness gate is the sole signal (a crashed instance ages out within 90 s).
#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    const STILL_ACTIVE: u32 = 259;
    if pid == 0 {
        return false;
    }
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) if !h.is_invalid() => {
                let mut code = 0u32;
                let alive = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE;
                let _ = CloseHandle(h);
                alive
            }
            _ => false, // can't open it → treat as dead (heartbeat staleness is the backstop)
        }
    }
}
#[cfg(not(windows))]
fn pid_alive(_pid: u32) -> bool {
    true
}
fn entry_is_live(e: &OpenFolderEntry, now: u64) -> bool {
    now.saturating_sub(e.heartbeat_ms) < OPEN_FOLDER_STALE_MS && pid_alive(e.pid)
}
fn read_open_folders() -> Vec<OpenFolderEntry> {
    open_folders_path()
        .filter(|p| !config_file_over_cap(p, "open-folders")) // v0.8.151: and this one runs on the tick
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
/// v0.8.151 (F3): WHO is writing the open-folders registry — and therefore whose thread pays the
/// `sync_all`.
///
/// The registry has three writers and they are not alike. Two of them fire ONCE, at a moment the
/// user is already waiting for something (a folder opening, the app closing). The third runs on the
/// 60 Hz tick, every 25 s, for as long as a folder is open — and v0.8.150 gave all three the same
/// inline [`write_atomic`], so that third one put an open + **fsync** + rename on the UI thread.
/// The hardening wave measured it: `hbprof: total=24.2ms fsync=22.6ms` on a cold disk, matching its
/// window's `worst_tick=24ms worst_step=persist+notif` to 0.1 ms in a `frames=0/s dec=0/s` window,
/// with the owner's live session showing the same signature at 185/70/69/57/36/32 ms. Bursty (five
/// of six heartbeats cost 3–5 ms), which is why every flood-hunt missed it: a flood keeps the disk
/// warm, and this is the first-interaction-after-a-pause hitch.
///
/// Naming the caller is what lets ONE table decide the thread, instead of three call sites each
/// having a habit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RegistryCaller {
    /// The tick's 25 s heartbeat ([`heartbeat_open_folder`]) — the UI thread, every folder, always.
    Heartbeat,
    /// A folder was opened ([`register_open_folder`], from the scan apply / the boot restore).
    FolderOpen,
    /// The shutdown tail's [`ShutdownStep::UnregisterFolder`].
    Shutdown,
}

/// PURE: may this caller's registry `fsync` run on the calling thread?
///
/// FALSIFIER (L28): answer `true` for [`RegistryCaller::Heartbeat`] and
/// `the_heartbeats_fsync_never_runs_on_the_caller` reddens — that answer IS v0.8.150, the 25 s
/// UI-thread fsync, exactly. Answer `true` for [`RegistryCaller::FolderOpen`] — v0.8.151's shape —
/// and `a_queued_heartbeat_can_never_land_on_top_of_a_later_folder_open` reddens with it.
pub(crate) fn registry_fsync_inline(caller: RegistryCaller) -> bool {
    match caller {
        // NEVER inline. This is the only registry writer on the 60 Hz tick, and the ONLY thing the
        // tick needs from it is that the entry stays fresh within 90 s ([`OPEN_FOLDER_STALE_MS`]) —
        // a deadline the writer thread's sub-millisecond hand-off cannot miss. The READS
        // (`read_open_folders` + `pid_alive`, measured 0.3–1.5 ms) stay on the caller: they are the
        // read half of a read-modify-write whose answer the caller needs in hand to build the
        // payload, and they cost the storage stack nothing that an fsync costs.
        RegistryCaller::Heartbeat => false,
        // NOT inline either — and v0.8.153 (skeptic A / O1) flipped this arm because the argument
        // v0.8.151 wrote here was BACKWARDS. It read: "enqueuing it would also let a heartbeat
        // payload built 25 s ago land on top of the folder the user just opened." The opposite is
        // true. Both payloads are BUILT on the caller (the read-modify-write's read half stays
        // here), so build order IS enqueue order, and `enqueue_write` is ONE FIFO with same-target
        // last-write-wins (pinned by `writer_fifo_same_target_ordering_and_barrier`). Enqueuing
        // therefore ORDERS this write AFTER any heartbeat already queued; writing it INLINE is what
        // RACES that heartbeat — and it is the race that loses, because the queued payload was built
        // before this folder was in the registry and lands on top of it, leaving a second instance
        // with no collision warning for up to a full 25 s heartbeat period.
        //
        // The window was never "sub-millisecond" either: it is enqueue → writer completion, which is
        // as long as whatever fsync the writer is already inside. Off the caller, the FIFO closes the
        // inversion entirely rather than narrowing it.
        //
        // The collision WARNING is untouched by this: it comes out of the READ, which stays on the
        // caller and is still the read half of the same read-modify-write.
        RegistryCaller::FolderOpen => false,
        // The shutdown tail's LAST step, and this is an ORDERING fact rather than a preference: it
        // runs AFTER [`ShutdownStep::WriterBarrier`], which exists to leave the queue drained. A
        // payload enqueued there would sit behind a barrier that has already acked, and the process
        // would exit with this instance still listed as having the folder open — the exact stale
        // entry the registry exists to avoid.
        RegistryCaller::Shutdown => true,
    }
}

fn write_open_folders(entries: &[OpenFolderEntry], caller: RegistryCaller) {
    if let Some(p) = open_folders_path() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(j) = serde_json::to_string_pretty(entries) {
            if registry_fsync_inline(caller) {
                let _ = write_atomic(&p, j.as_bytes()); // durable; LOCALAPPDATA, not a shoot folder
            } else {
                // v0.8.151 (F3): the SAME durable write, on the writer thread — `enqueue_write`'s
                // sink IS `write_atomic`, so the bytes, the temp-file protocol and the fsync are
                // byte-for-byte what they were; only the thread changed.
                enqueue_bytes(&p, j.into_bytes());
            }
        }
    }
}
/// Register/refresh THIS instance's open folder in the registry. Prunes stale entries + our own prior
/// entry, then adds a fresh one. When `check_collision`, returns a warning IF another LIVE instance
/// already has the SAME folder open (the caller surfaces it as a toast + events entry — never blocks).
pub(crate) fn register_open_folder(dir: &Path, check_collision: bool) -> Option<String> {
    register_open_folder_as(dir, check_collision, RegistryCaller::FolderOpen)
}
/// [`register_open_folder`] with the caller named — see [`RegistryCaller`] for why the name decides
/// which thread runs the fsync.
fn register_open_folder_as(
    dir: &Path,
    check_collision: bool,
    caller: RegistryCaller,
) -> Option<String> {
    if dir.as_os_str().is_empty() {
        return None;
    }
    let me = std::process::id();
    let now = now_ms();
    let folder = normalize_folder(dir);
    let mut entries = read_open_folders();
    let warn = if check_collision
        && entries.iter().any(|e| e.pid != me && entry_is_live(e, now) && folders_eq(&e.folder, &folder))
    {
        Some(i18n::tr("This folder is open in another Falcon window — review edits (ratings, flags, rejects) are last-writer-wins between them").to_string())
    } else {
        None
    };
    entries.retain(|e| e.pid != me && entry_is_live(e, now)); // drop stale + our old entry
    entries.push(OpenFolderEntry { pid: me, folder, heartbeat_ms: now });
    write_open_folders(&entries, caller);
    warn
}
/// Periodic heartbeat (self-throttled to ~25 s) so our registry entry stays fresh while a folder is
/// open. Cheap no-op between throttle windows — safe to call every tick.
///
/// v0.8.151 (F3): it is called FROM the tick, so it says so — the write goes to the durable writer
/// thread ([`RegistryCaller::Heartbeat`]) and the UI thread keeps only the read half.
pub(crate) fn heartbeat_open_folder(dir: &Path) {
    static LAST_HB_MS: AtomicU64 = AtomicU64::new(0);
    let now = now_ms();
    if now.saturating_sub(LAST_HB_MS.load(Ordering::Relaxed)) < 25_000 {
        return;
    }
    LAST_HB_MS.store(now, Ordering::Relaxed);
    let _ = register_open_folder_as(dir, false, RegistryCaller::Heartbeat);
}
/// Remove THIS instance's registry entry (on exit) + prune anyone else's stale entries.
pub(crate) fn unregister_open_folder() {
    let me = std::process::id();
    let now = now_ms();
    let mut entries = read_open_folders();
    entries.retain(|e| e.pid != me && entry_is_live(e, now));
    write_open_folders(&entries, RegistryCaller::Shutdown);
}

/// Diagnostic log at the CENTRAL log home (also echoed to stderr). Release builds
/// have no console, so this is how a crash on a *test machine* leaves a trail: the LAST
/// line before the process dies points at the operation that killed it — e.g. an
/// uncatchable GPU/driver fault shows a `full-res #N start …` with no matching
/// `full-res #N:` completion. Lifecycle + per-(full-res)-decode only, never the 60 Hz path.
/// v0.8.82 (owner): falcon.log lives in ONE place — the folder containing the executable —
/// decided ONCE at process start and never re-pointed, so opening photo folders can never
/// scatter falcon.log copies around. If that folder isn't append-writable (e.g. a
/// Program-Files-style install), the user's Downloads folder (resolved via the OS
/// known-folder API — easy to find) is the fallback; the log's first line states the
/// active path and, when a fallback engaged, why (log_init writes it).
/// v0.9.21 (item 6, owner directive): macOS adopts the SAME central home — the per-folder
/// re-point machinery (v0.9.8 argv / v0.9.12 mac_repoint_log_to_folder) is RETIRED. The Mac
/// primary is the folder CONTAINING Falcon.app (`mac_bundle_log_dir`); a Gatekeeper-translocated
/// or read-only-mounted app fails the writability probe and lands on Downloads (resolved via
/// NSSearchPathForDirectoriesInDomains, never a hardcoded ~/Downloads), with the first log line
/// saying why. Rotation, pid logs and the reaper all follow this one home (shared code below).
pub(crate) fn log_path() -> Option<PathBuf> {
    log_dir().map(|d| d.join("falcon.log"))
}
/// The centralized log DIRECTORY decision — (dir, honest-fallback-note); note None = the
/// primary exe-dir won. Resolved once (OnceLock) on first use = process-start semantics;
/// nothing may re-point it afterwards (the owner's anti-scatter rule).
fn log_home() -> &'static Option<(PathBuf, Option<String>)> {
    static LOG_HOME: std::sync::OnceLock<Option<(PathBuf, Option<String>)>> =
        std::sync::OnceLock::new();
    LOG_HOME.get_or_init(|| {
        if crate::mac_experiment::active() || crate::mac_experiment::ci_smoke() {
            return config_dir().map(|p| (p, None));
        }
        let exe = std::env::current_exe().ok();
        // v0.9.21 (item 6): a macOS .app bundle's "exe dir" is Contents/MacOS INSIDE the bundle —
        // useless to a tester. The Mac primary is the folder CONTAINING Falcon.app (bundle-shape
        // detected by `mac_bundle_log_dir`; a bare binary keeps the plain exe dir).
        #[cfg(target_os = "macos")]
        let exe_dir = exe.as_deref().and_then(mac_bundle_log_dir);
        #[cfg(not(target_os = "macos"))]
        let exe_dir = exe.and_then(|p| p.parent().map(Path::to_path_buf));
        choose_log_dir(exe_dir, downloads_dir(), config_dir(), &dir_append_writable)
    })
}
fn log_dir() -> Option<PathBuf> {
    log_home().as_ref().map(|(d, _)| d.clone())
}
/// The log folder, for the glass trial's own `glass-perf.log` beside `falcon.log` (branch
/// `claude/glass-trial`).
pub(crate) fn log_dir_path() -> Option<PathBuf> {
    log_dir()
}
/// The fallback sentence for the log's first line (None = the primary app-folder home is in use).
/// v0.9.21 (item 6): no longer suppressed on macOS — the Mac primary rides the same central home,
/// so the note is truthful there too (a translocated/read-only .app names its unwritable app
/// folder and says the log went to Downloads).
fn log_home_note() -> Option<String> {
    log_home().as_ref().and_then(|(_, n)| n.clone())
}
/// v0.8.82: the PURE exe-dir-vs-fallback decision (unit-tested — `choose_log_dir_tiers`):
/// first append-writable of exe dir → Downloads → config dir; every losing tier adds one
/// honest sentence naming why. None only when nothing resolves/probes writable (log_event
/// then keeps the stderr echo only — logging failure never takes the app down).
fn choose_log_dir(
    exe_dir: Option<PathBuf>,
    downloads: Option<PathBuf>,
    config: Option<PathBuf>,
    writable: &dyn Fn(&Path) -> bool,
) -> Option<(PathBuf, Option<String>)> {
    let primary_fail = match &exe_dir {
        Some(d) if writable(d) => return Some((d.clone(), None)),
        Some(d) => format!("the app folder {} isn't writable", d.display()),
        None => "the app folder couldn't be resolved".to_string(),
    };
    if let Some(dl) = downloads {
        if writable(&dl) {
            return Some((dl, Some(format!("{primary_fail} — logging to Downloads instead"))));
        }
    }
    let cfg = config?;
    if writable(&cfg) {
        return Some((
            cfg,
            Some(format!(
                "{primary_fail} and Downloads is unavailable — logging to the config folder instead"
            )),
        ));
    }
    None
}
/// v0.9.21 (item 6): the macOS PRIMARY log dir for an executable path — the folder CONTAINING
/// `Falcon.app` when the exe lives inside a bundle (`…/Falcon.app/Contents/MacOS/falcon` → three
/// ancestors up, then the bundle's parent), or the plain exe dir for a bare (non-bundled) binary.
/// Detection is by PATH SHAPE (`<X>.app/Contents/MacOS/<exe>`), so it is pure and unit-tested on
/// every OS (`mac_bundle_log_dir_shapes`); only the macOS `log_home` arm calls it at runtime.
#[cfg(any(target_os = "macos", test))]
fn mac_bundle_log_dir(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    let contents = macos_dir.parent();
    let app = contents.and_then(Path::parent);
    let is_bundle = macos_dir.file_name().is_some_and(|n| n == "MacOS")
        && contents.and_then(Path::file_name).is_some_and(|n| n == "Contents")
        && app
            .and_then(Path::file_name)
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_ascii_lowercase().ends_with(".app"));
    if is_bundle {
        app.and_then(Path::parent).map(Path::to_path_buf)
    } else {
        Some(macos_dir.to_path_buf())
    }
}
/// One-shot append-writability probe: create + delete a uniquely named 0-byte file (a
/// leftover from a crashed probe is removed first so it can't fake a read-only dir). The
/// probe file is separate from falcon.log itself so probing a dir we then REJECT never
/// materializes an empty falcon.log there — and never feeds log_init's rotation an empty
/// stub that would clobber a genuine falcon.log.1.
fn dir_append_writable(d: &Path) -> bool {
    let p = d.join(format!("falcon-{}.logprobe", std::process::id()));
    let _ = std::fs::remove_file(&p);
    match std::fs::OpenOptions::new().create_new(true).append(true).open(&p) {
        Ok(_) => {
            let _ = std::fs::remove_file(&p);
            true
        }
        Err(_) => false,
    }
}
/// The user's Downloads folder via the OS known-folder API — NEVER a hardcoded
/// %USERPROFILE%\Downloads (redirected/relocated folders must resolve correctly).
#[cfg(windows)]
fn downloads_dir() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: FOLDERID_Downloads is a valid known-folder GUID, None token = the current
    // user, and the returned PWSTR is a CoTaskMem allocation we free right after copying.
    // SHGetKnownFolderPath needs no COM init (and main() must never CoInitialize — the MTA
    // pin would break winit's STA OLE init, the v0.8.72 drag-and-drop lesson).
    unsafe {
        match SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) {
            Ok(pw) => {
                let s = pw.to_string().ok();
                CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void));
                s.map(PathBuf::from)
            }
            Err(_) => None,
        }
    }
}
/// macOS (v0.9.21, item 6): the user's REAL Downloads folder via
/// `NSSearchPathForDirectoriesInDomains(NSDownloadsDirectory, NSUserDomainMask, YES)` — never a
/// hardcoded `~/Downloads` (a localized or relocated Downloads must resolve). Raw C/objc shims in
/// the house style (the function is a plain C-callable Foundation export returning an
/// NSArray<NSString*>*). Called once (log_home's OnceLock) from early main — before any AppKit
/// autorelease pool exists, so the returned autoreleased array leaks ONE small object per process
/// (harmless, documented; the runtime warns rather than crashes without a pool). Every step is
/// nil-checked → `None` degrades to the config-dir tier, never a panic.
#[cfg(target_os = "macos")]
fn downloads_dir() -> Option<PathBuf> {
    use std::ffi::{c_char, c_void, CStr};
    #[link(name = "Foundation", kind = "framework")]
    extern "C" {
        fn NSSearchPathForDirectoriesInDomains(
            directory: usize,
            domain_mask: usize,
            expand_tilde: u8,
        ) -> *mut c_void;
    }
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    // NSDownloadsDirectory = 15, NSUserDomainMask = 1, expandTilde = YES.
    unsafe {
        let arr = NSSearchPathForDirectoriesInDomains(15, 1, 1);
        if arr.is_null() {
            return None;
        }
        let msg_id: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let first = msg_id(arr, sel_registerName(c"firstObject".as_ptr()));
        if first.is_null() {
            return None;
        }
        let msg_cstr: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *const c_char =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let cstr = msg_cstr(first, sel_registerName(c"UTF8String".as_ptr()));
        if cstr.is_null() {
            return None;
        }
        let s = CStr::from_ptr(cstr).to_string_lossy().into_owned();
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}
#[cfg(all(not(windows), not(target_os = "macos")))]
fn downloads_dir() -> Option<PathBuf> {
    // Non-Windows/non-Mac seam (main is the Windows trunk): the conventional ~/Downloads.
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads"))
}
// (v0.9.21, item 6: the macOS argv/re-point log machinery — mac_log_cell, mac_resolve_log_path,
// mac_repoint_log_to_folder, should_rotate_before_copy — is RETIRED, owner directive. The Mac
// primary now rides the ONE central `log_home` above; the "log: re-pointed to <folder>" line is
// gone with it.)
/// v0.8.36 (ITEM 3): TRUE when this is a SECONDARY Falcon instance (a first instance already holds the
/// named mutex), so it logs to `falcon-<pid>.log` instead of clobbering the primary's live `falcon.log`.
static LOG_TO_PID: AtomicBool = AtomicBool::new(false);
static DIAGNOSTIC_LOG: crate::diagnostic_log::LogGate = crate::diagnostic_log::LogGate::new();
/// Diagnostic logging is on (the Mac's readers, and since 18 November 2026 the out-of-memory hunt's: `oom_watch`).
pub(crate) fn diagnostic_logging_enabled() -> bool { DIAGNOSTIC_LOG.enabled() }
pub(crate) fn diagnostic_ticket() -> Option<u64> { DIAGNOSTIC_LOG.ticket() }
pub(crate) fn set_diagnostic_logging(enabled: bool) {
    i_slint_renderer_femtovg::frame_trace::set_enabled(enabled);
    crate::late_frames::logging_changed(enabled); // the recorder for late pictures: its switch, and a fresh series
    #[cfg(windows)]
    i_slint_backend_winit::winit::falcon_paint::set_enabled(enabled);
    if DIAGNOSTIC_LOG.set_enabled(enabled, start_log_session) && enabled {
        log_event(concat!("Falcon v", env!("CARGO_PKG_VERSION"), " diagnostics"));
        if let Some(p) = active_log_path() {
            log_event(&format!("diagnostic logging enabled: {}{}", p.display(),
                log_home_note().map_or(String::new(), |note| format!(" ({note})"))));
        }
    }
}
fn pid_log_path() -> Option<PathBuf> {
    // v0.8.83: per-pid secondary logs (and their reaper) stay in the APP-PRIVATE config dir — NOT
    // the central log home. v0.8.82 moved them to the home for one-place tidiness, but the home can
    // be a USER-FACING folder (a portable exe's own dir, or the user's Downloads on the writability
    // fallback), and `clean_old_pid_logs` DELETES stale `falcon-*.log` there with no ownership check
    // — a data-loss edge in a shared folder. Config-dir scoping restores the pre-v0.8.82 blast radius
    // (Falcon's own private dir). The primary `falcon.log` still rides the central home (`log_path`).
    config_dir().map(|d| d.join(format!("falcon-{}.log", std::process::id())))
}
/// The log file THIS instance writes to: the primary's `falcon.log`, or a secondary's per-pid log.
pub(crate) fn active_log_path() -> Option<PathBuf> {
    if LOG_TO_PID.load(Ordering::Relaxed) {
        pid_log_path()
    } else {
        log_path()
    }
}
/// v0.8.151 (F2): once TRUE, every log line is written INLINE on the calling thread again.
///
/// Two moments arm it, and both are moments where a QUEUED line would be a LOST line: the panic
/// hook (the process may be seconds from death and the last line is the whole forensic value of
/// this file) and the shutdown tail (whose lines are emitted after the writer's last drain, and
/// whose thread the process exit tears down). It is a one-way latch for the same reason the lane's
/// de-latch is: after either of those moments, "fast" is no longer the property that matters.
static LOG_INLINE: AtomicBool = AtomicBool::new(false);

/// Arm [`LOG_INLINE`]. Public to the crate because the panic hook is installed here but the
/// shutdown tail's ordering belongs to [`graceful_shutdown`].
pub(crate) fn log_inline_from_now() {
    LOG_INLINE.store(true, Ordering::Relaxed);
}

/// The actual append: create the parent, open, ONE `write_all`, close. Used by the writer thread
/// (the common path) and by every inline caller (pre-writer boot, the panic hook, the shutdown
/// tail, and a `SendError` recovery) — so the process-wide lock is still needed, and still for the
/// original reason.
///
/// Format the WHOLE line first, then emit it under a process-wide lock as a SINGLE `write_all`.
/// `writeln!` issues several small write syscalls, so two threads (the tick perf line + a decode
/// worker) logging concurrently used to interleave mid-line ("[123[456] …" in a corrupted
/// falcon.log). One buffer + one syscall under the lock means a line can never tear. Poison-tolerant
/// per the codebase idiom.
pub(super) fn log_append_inline(p: &Path, line: &str, ticket: u64) {
    static LOG_BYTES: AtomicU64 = AtomicU64::new(0);
    DIAGNOSTIC_LOG.emit(ticket, || log_append_capped(p, line, LOG_SIZE_CAP_BYTES, &LOG_BYTES));
}

/// v0.8.183 (W10) — the append, with the session budget [`log_rotate_due`] decides. `written` is the
/// bytes this session has appended (a boot-fresh file starts at 0, which `log_init` guarantees);
/// crossing the cap rotates in place — `falcon.log → falcon.log.1`, the SAME one-generation shape
/// and the same [`log_backup_path`] helper the boot path uses — and the session continues into a
/// fresh file whose first line says what happened.
///
/// The check runs INSIDE the process-wide lock, with the accounting, so two threads cannot rotate
/// the same file twice or lose a line across the rename. Injected `cap` + counter because a test
/// cannot wait for 64 MB.
fn log_append_capped(p: &Path, line: &str, cap: u64, written: &AtomicU64) {
    use std::io::Write;
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let n = line.len() as u64;
    if log_rotate_due(written.load(Ordering::Relaxed), n, cap) {
        let _ = std::fs::rename(p, log_backup_path(p));
        written.store(0, Ordering::Relaxed);
        // Written through the same door, not through `log_event` — this runs under the lock that
        // `log_event` would take, and the whole point is that the note lands in the NEW file.
        let note = format!(
            "[rotated] falcon.log reached its {} MB session cap — previous lines are in falcon.log.1\n",
            cap / (1024 * 1024)
        );
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = f.write_all(note.as_bytes());
            written.fetch_add(note.len() as u64, Ordering::Relaxed);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        if f.write_all(line.as_bytes()).is_ok() {
            written.fetch_add(n, Ordering::Relaxed);
        }
    }
}

pub(crate) fn log_event(msg: &str) {
    if !DIAGNOSTIC_LOG.enabled() && !crate::diagnostic_log::startup_capture_active() { return; }
    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis()).unwrap_or(0);
    if crate::diagnostic_log::capture_note(ts, msg) { return; }
    log_event_at(msg, ts);
}
/// Replay only after the saved opt-in has been applied. Off discards all notes.
/// Original event times survive the temporary startup hold.
pub(crate) fn replay_startup_notes(notes: crate::diagnostic_log::StartupNotes) {
    let dropped = notes.replay(DIAGNOSTIC_LOG.enabled(), |note| log_event_at(&note.message, note.timestamp_ms));
    if dropped != 0 { log_event(&format!("startup diagnostics: {dropped} additional notes omitted")); }
}
fn log_event_at(msg: &str, ts: u128) {
    let Some(ticket) = DIAGNOSTIC_LOG.ticket() else { return };
    DIAGNOSTIC_LOG.echo(ticket, || {
        use std::io::Write;
        let _ = writeln!(std::io::stderr().lock(), "{msg}");
    });
    let Some(p) = active_log_path() else { return };
    // The TIMESTAMP is taken here, on the calling thread, at the moment of the event — not by the
    // writer when it gets round to the line. A queued line may reach disk a moment late; it must
    // never claim to have happened late.
    let line = format!("[{ts}] {msg}\n");
    // v0.8.151 (F2): the file I/O goes to the durable writer thread, so the contract stated above
    // `log_path` — "Lifecycle + per-(full-res)-decode only, never the 60 Hz path" — is finally true
    // of the CALLER as well as of the intent. The stderr echo stays synchronous: it is a pipe, it
    // is what a dev console shows live, and it costs nothing on a release build with no console.
    if !LOG_INLINE.load(Ordering::Relaxed) {
        if let Some(h) = WRITER.get() {
            match h.tx.send(WriteMsg::Log { target: p, line, ticket }) {
                Ok(()) => return,
                // The writer is GONE (post-shutdown). Recover the line and write it here — losing
                // the last line of a session is the one failure this whole file exists to prevent.
                Err(std::sync::mpsc::SendError(WriteMsg::Log { target, line, ticket })) => {
                    log_append_inline(&target, &line, ticket);
                    return;
                }
                Err(_) => return, // unreachable: we only ever send a Log on this path
            }
        }
    }
    log_append_inline(&p, &line, ticket);
}
/// v0.9.63 (B-R5-1): say what the scan threw away. `falcon_decode::scan_folder_counted` skips
/// AppleDouble sidecars (`._IMG_7737.HEIC` beside `IMG_7737.HEIC` on any exFAT / FAT32 / SMB
/// volume a Mac has written to), and a file disappearing from a listing with nothing said anywhere
/// is the shape this codebase keeps closing. Silent when there were none — which is every scan on
/// a folder that has never met a Mac, so the common case gains no line at all.
pub(crate) fn log_appledouble_skips(n: usize, dir: &Path) {
    if n > 0 {
        log_event(&format!(
            "scan: skipped {n} AppleDouble sidecar file(s) (._*) in {} — macOS metadata companions, not photographs",
            dir.display()
        ));
    }
}

/// v0.8.36 (ITEM 3): probe a process-wide named mutex to decide primary vs secondary. The FIRST
/// instance creates it (primary); a LATER instance sees ERROR_ALREADY_EXISTS (secondary). The handle is
/// intentionally never closed — it leases the mutex for the process lifetime; on crash/exit the OS
/// releases it (abandoned), so the next fresh instance is primary again (crash-safe, no wipe of a live
/// primary's log). Off Windows there's no probe → always primary (single log) until the macOS port.
#[cfg(windows)]
fn claim_primary_instance() -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    unsafe {
        let name = HSTRING::from("Local\\FalconInstanceMutex_v1");
        match CreateMutexW(None, false, &name) {
            // CreateMutexW returns a handle even when the object already exists; GetLastError disambiguates.
            // We LEAK the handle (HANDLE has no Drop) so the mutex stays held for the whole process.
            Ok(_h) => GetLastError() != ERROR_ALREADY_EXISTS,
            Err(_) => true, // probe failed → behave as primary (never LOSE logging over a mutex hiccup)
        }
    }
}
// macOS (v0.9.7, Phase 6): an flock-style advisory lock on a well-known file under the config dir —
// the Mac analogue of the Windows named mutex (MACOS_PORT §4). The FIRST instance takes an exclusive
// non-blocking lock (LOCK_EX|LOCK_NB) → primary; a LATER instance sees EWOULDBLOCK → secondary. The
// File is intentionally LEAKED (mem::forget) so its fd — and thus the lock — is held for the whole
// process; on exit/crash the OS closes the fd and releases the lock, so the next fresh instance is
// primary again (crash-safe, mirrors the abandoned-mutex semantics). ANY failure (no config dir,
// open error, non-EWOULDBLOCK errno) → primary, so a lock hiccup never LOSES logging.
#[cfg(target_os = "macos")]
fn claim_primary_instance() -> bool {
    use std::os::unix::io::AsRawFd;
    let Some(dir) = config_dir() else { return true };
    if std::fs::create_dir_all(&dir).is_err() {
        return true;
    }
    let path = dir.join("falcon.lock");
    let Ok(file) = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&path) else {
        return true;
    };
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        std::mem::forget(file); // hold the fd (and the lock) for the process lifetime
        return true;
    }
    // rc == -1: EWOULDBLOCK means another live instance holds it (secondary); any other errno is
    // treated as primary so we never lose logging over a lock hiccup.
    std::io::Error::last_os_error().raw_os_error() != Some(libc::EWOULDBLOCK)
}
#[cfg(all(not(windows), not(target_os = "macos")))]
fn claim_primary_instance() -> bool {
    true
}
/// Remove `falcon-<pid>.log` files older than ~7 days (a secondary instance's leftovers), plus any
/// 0-byte `falcon-*.logprobe` crash-stubs the writability probe left behind. Best-effort — every
/// error is swallowed. v0.8.83: the age-gated pid-log reap scans ONLY the APP-PRIVATE config dir
/// (where pid logs live again — never a user-facing log home), bounding what it may delete. The
/// probe-stub sweep runs over BOTH the config dir and the current log home, since `dir_append_writable`
/// can crash mid-probe in either place, and the `.log` glob above never matched those `.logprobe`
/// stubs anyway.
fn clean_old_pid_logs() {
    // Age-gated per-pid log reap — config dir only, so the reaper's blast radius stays app-private.
    if let Some(d) = config_dir() {
        if let Ok(rd) = std::fs::read_dir(&d) {
            let now = std::time::SystemTime::now();
            for e in rd.flatten() {
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("falcon-") && name.ends_with(".log") {
                    let old = e
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| now.duration_since(t).ok())
                        .is_some_and(|age| age.as_secs() > 7 * 24 * 3600);
                    if old {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
    }
    // Crash-leftover probe stubs — 0-byte `falcon-*.logprobe`, removed regardless of age, from BOTH
    // the config dir and the active log home (a probe can crash in either; the home is deduped away
    // when it already IS the config dir).
    let mut probe_dirs: Vec<PathBuf> = Vec::new();
    if let Some(c) = config_dir() {
        probe_dirs.push(c);
    }
    if let Some(h) = log_dir() {
        if !probe_dirs.contains(&h) {
            probe_dirs.push(h);
        }
    }
    for d in probe_dirs {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("falcon-")
                && name.ends_with(".logprobe")
                && e.metadata().map(|m| m.len() == 0).unwrap_or(false)
            {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}
/// The one-generation rotation target for a log path: `falcon.log` → `falcon.log.1`. Appends `.1` to the
/// FULL filename (yielding `falcon.log.1`, not `falcon.1`). Pure — unit-tested (`log_backup_names`).
fn log_backup_path(p: &Path) -> PathBuf {
    let mut name = p.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}
/// Start a fresh session log + install a panic hook that records the panic (message + location) — so
/// even a release build (no console) captures Rust panics. v0.8.36 (ITEM 3): a SECONDARY instance logs
/// to its own `falcon-<pid>.log` so it never wipes the primary's live diagnostics (multi-instance is
/// intentionally allowed). M15 (v0.8.63): the PRIMARY no longer TRUNCATES `falcon.log` at boot — it
/// ROTATES it to `falcon.log.1` (one generation) so a crash's last lines survive exactly one restart.
fn initialize_log_file(p: &Path, primary: bool) {
    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    if primary { let _ = std::fs::rename(p, log_backup_path(p)); }
    let _ = std::fs::write(p, b"");
}
fn start_log_session() {
    let primary = !LOG_TO_PID.load(Ordering::Relaxed);
    if let Some(p) = active_log_path() { initialize_log_file(&p, primary); }
    if !primary {
        clean_old_pid_logs(); // secondary: reap ancient per-pid logs from crashed prior runs
    }
}

/// Claim instance ownership and install panic handling even with diagnostics off.
/// Existing log files are untouched until the first explicit opt-in this session.
pub(crate) fn log_init(enabled: bool) {
    let primary = claim_primary_instance();
    LOG_TO_PID.store(!primary, Ordering::Relaxed);
    set_diagnostic_logging(enabled);
    // Config-dir housekeeping: reap our own crash-left temp files (a power-cut mid-write) at startup.
    if let Some(d) = config_dir() {
        reap_stale_temps(&d);
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // v0.8.151 (F2): FIRST — from this instant every log line is written on the thread that
        // logs it. A panic may be the last thing this process does, and a PANIC line sitting in a
        // writer queue when the process aborts is a panic that left no trace. It also covers the
        // caught-and-survivable case at no cost: the app keeps running with inline logging, which
        // is exactly v0.8.150.
        log_inline_from_now();
        // Rate-limit to ~1 line/s. A DETERMINISTIC panic (same shot/state every 16 ms tick — now
        // SURVIVABLE because the tick is wrapped in catch_unwind) would otherwise write ~60 PANIC lines
        // per second and bloat the log. Fold the suppressed count into the next emitted line so both the
        // panic message AND its rate stay visible. (The first occurrence is always logged immediately.)
        static LAST_MS: AtomicU64 = AtomicU64::new(0);
        static SUPPRESSED: AtomicU64 = AtomicU64::new(0);
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if now_ms.saturating_sub(LAST_MS.load(Ordering::Relaxed)) < 1000 {
            SUPPRESSED.fetch_add(1, Ordering::Relaxed);
        } else {
            LAST_MS.store(now_ms, Ordering::Relaxed);
            let sup = SUPPRESSED.swap(0, Ordering::Relaxed);
            if sup > 0 {
                log_event(&format!("PANIC: {info} (+{sup} more suppressed in the last second)"));
            } else {
                log_event(&format!("PANIC: {info}"));
            }
        }
        prev(info);
    }));
}

// ───────────────────────────── Windows file association (W1/D5) ─────────────────────────────
// Per-user (HKCU — no admin, no UAC prompt) registration so Falcon appears in Explorer's
// "Open with" menu and Windows' Default-Apps page for the checked image families. Windows 10/11
// does NOT let an app set ITSELF as the default — the honest flow is: register here, then the
// user picks Falcon once in the OS dialog (Settings offers a button opening ms-settings:defaultapps).
// Layout written (Remove deletes exactly this — nothing else is touched):
//   HKCU\Software\Classes\Falcon.Image                  legacy handler; kept for existing defaults
//   HKCU\Software\Classes\Falcon.Image.<ext>            per-format icon + open verb
//   HKCU\Software\Classes\.<ext>\OpenWithProgids        Falcon.Image.<ext> (enabled only)
//   HKCU\Software\Falcon\Capabilities\FileAssociations  .<ext> → Falcon.Image.<ext>
//   HKCU\Software\RegisteredApplications                Falcon → Software\Falcon\Capabilities
// The launch side already works: Explorer passes the file as argv[1] → resolve_existing_target opens the
// folder with that shot selected. The command embeds the CURRENT exe path, so after moving the
// .exe the user registers again (surfaced in the Settings copy).

// Windows registration lives in windows_assoc.rs; Mac uses Info.plist.
/// One list for every place that means "RAW file" (the open dialog's filter + the association
/// families) — IS falcon-decode's recognised RAW set, re-exported (v0.8.64, C1 audit ORANGE fix:
/// this used to be a hand-mirrored copy that silently went stale — 10 entries here vs. the 18 in
/// falcon-decode after M16 — so the Open dialog and the RAW association family both missed the 8
/// new formats even though drag-drop/argv could decode them). One source now; drift is structurally
/// impossible.
pub(crate) use falcon_decode::RAW_EXTS;

/// The Settings "File associations" checkboxes: (family label, extensions). Finished formats
/// default ON, RAW opt-in (user decision 2026-07-06); once registered, the registry itself is
/// the source of truth and `assoc_family_states` reads the live state back.
pub(crate) const ASSOC_FAMILIES: &[(&str, &[&str])] = &[
    ("JPEG (.jpg, .jpeg)", &["jpg", "jpeg"]),
    // v0.8.56 (audit YELLOW 2): .apng rides the PNG family (decodes via the png crate's default frame
    // since v0.8.55). "png" stays FIRST for row and label stability; since 1.1.0-rc.1 (issue #11) a
    // family reads as on when ANY of its extensions is claimed (assoc_family_states), so an
    // already-registered PNG family reads back correctly either way; apng itself joins the
    // registry on the next Apply (re-register to pick it up — surfaced in the Settings copy anyway).
    ("PNG (.png, .apng)", &["png", "apng"]),
    ("TIFF (.tif, .tiff)", &["tif", "tiff"]),
    ("HEIC (.heic, .heif)", &["heic", "heif"]),
    ("WebP (.webp)", &["webp"]),
    // v0.8.59 (owner): the v0.8.55 formats batch made GIF / BMP / JPEG XL first-class decodable
    // formats, but the association machinery was never extended — now associable like every other
    // finished format (REGISTRATION only; what Falcon can open is unchanged). Registration/read-back/
    // removal are all driven off THIS list, so the three entries cover apply + states + remove
    // symmetrically. Kept BEFORE RAW: the const order == the Settings-card row order (finished
    // formats, then the RAW opt-in) and == the main.rs index mapping — RAW moves 5→8 there.
    // AVIF/TGA stay OUT deliberately: unsupported formats must never be associable.
    ("GIF (.gif)", &["gif"]),
    ("BMP (.bmp)", &["bmp"]),
    ("JPEG XL (.jxl)", &["jxl"]),
    ("RAW (.cr3, .nef, .arw, …)", RAW_EXTS),
];

/// v0.9.16 (Round B assoc, Mac): the per-family UTI evidence table — index-aligned with
/// `ASSOC_FAMILIES` (pinned by `mac_plist_covers_assoc_families`, which also asserts every entry
/// appears in scripts/mac-bundle.sh's CFBundleDocumentTypes — the plist and this table move
/// together). DOCUMENTATION + TEST SOURCE, not the runtime path: the LS machinery (mac_assoc.rs)
/// resolves each EXTENSION to its live UTI via `UTTypeCreatePreferredIdentifierForTag` at call time,
/// so a wrong guess here can never mis-route a LaunchServices call — it would only under-declare the
/// bundle.
///
/// EVIDENCE (2026-07-19): system UTIs verified against Image I/O's supported-type list (a real
/// device's `CGImageSourceCopyTypeIdentifiers` dump) + Apple's UTType docs:
///   jpg/jpeg→public.jpeg, png→public.png, tif/tiff→public.tiff, heic/heif→public.heic/.heif,
///   webp→org.webmproject.webp (UTType.webP, macOS 11+), gif→com.compuserve.gif,
///   bmp→com.microsoft.bmp, jxl→public.jpeg-xl (UTType.jpegxl, macOS 15.2+ — the round brief's
///   "jxl certainly has no system UTI" premise is CORRECTED; imported for 12.0–15.1),
///   cr3/cr2/crw→com.canon.{cr3,cr2,crw}-raw-image, nef→com.nikon.raw-image,
///   nrw→com.nikon.nrw-raw-image, arw→com.sony.arw-raw-image, sr2→com.sony.sr2-raw-image,
///   raf→com.fuji.raw-image, rw2→com.panasonic.rw2-raw-image (com.panasonic.raw-image = .raw),
///   dng→com.adobe.raw-image, orf→com.olympus.or-raw-image AND com.olympus.raw-image (both system
///   Olympus UTIs listed — the ext→UTI split is undocumented, so the plist declares both),
///   pef→com.pentax.raw-image, srw→com.samsung.raw-image, erf→com.epson.raw-image,
///   mrw→com.konicaminolta.raw-image, 3fr→com.hasselblad.3fr-raw-image, iiq→com.phaseone.raw-image.
///   x3f: NOT in Image I/O's list (Sigma Foveon unsupported by Apple) → imported in OUR namespace
///   (com.hwu0101.falcon.x3f); apng: no verified system UTI → com.hwu0101.falcon.apng (conforms
///   public.png; if Apple ever declares the ext, the system declaration wins and ours goes inert).
#[cfg(test)] // evidence table + test source on EVERY host (runtime resolves UTIs live — see mac_assoc.rs)
pub(crate) const MAC_FAMILY_UTIS: &[&[&str]] = &[
    &["public.jpeg"],
    &["public.png", "com.hwu0101.falcon.apng"],
    &["public.tiff"],
    &["public.heic", "public.heif"],
    &["org.webmproject.webp"],
    &["com.compuserve.gif"],
    &["com.microsoft.bmp"],
    &["public.jpeg-xl"],
    &[
        "com.canon.cr3-raw-image",
        "com.canon.cr2-raw-image",
        "com.canon.crw-raw-image",
        "com.nikon.raw-image",
        "com.nikon.nrw-raw-image",
        "com.sony.arw-raw-image",
        "com.sony.sr2-raw-image",
        "com.fuji.raw-image",
        "com.panasonic.rw2-raw-image",
        "com.adobe.raw-image",
        "com.olympus.or-raw-image",
        "com.olympus.raw-image",
        "com.pentax.raw-image",
        "com.samsung.raw-image",
        "com.epson.raw-image",
        "com.konicaminolta.raw-image",
        "com.hasselblad.3fr-raw-image",
        "com.phaseone.raw-image",
        "com.hwu0101.falcon.x3f",
    ],
];

/// v0.8.71 (Round B assoc): the HEIC family's index in `ASSOC_FAMILIES` — the ONE row whose Windows
/// availability is conditional (WIC decodes HEIC only through the installable HEVC/HEIF Image
/// Extensions; every other family decodes unconditionally). Pinned by `assoc_families_cover_…` so a
/// list reorder can't silently re-point the gate at another family.
pub(crate) const HEIC_FAMILY_IDX: usize = 3;

/// v0.9.16 (Round B assoc, Mac): Falcon's bundle identifier — MUST match scripts/mac-bundle.sh's
/// CFBundleIdentifier (pinned by `mac_plist_covers_assoc_families`). The LS default-handler calls
/// target this id; an unbundled dev binary isn't registered with LaunchServices, so "Make default"
/// only takes effect from the real .app (surfaced in the card copy).
#[cfg(any(target_os = "macos", test))] // Mac-only consumer; pinned by tests on every host
pub(crate) const FALCON_BUNDLE_ID: &str = "com.hwu0101.falcon";
/// Preview's bundle id — the owner-specified reset fallback when no incumbent was captured.
#[cfg(any(target_os = "macos", test))] // Mac-only consumer; pinned by tests on every host
pub(crate) const PREVIEW_BUNDLE_ID: &str = "com.apple.Preview";

/// v0.9.16 (Round B assoc, Mac): the "Reset to previous default" TARGET — pure over (captured
/// incumbent, the UTI's live handler list) so the owner's fallback ladder unit-tests on any host:
///   1. the captured incumbent, IF it still exists (present in LSCopyAllRoleHandlersForContentType);
///   2. else Preview, IF Preview is in that list;
///   3. else None → the button disables (the row note explains).
///      Falcon itself is never a valid reset target (resetting to Falcon would be a no-op lie).
#[cfg(any(target_os = "macos", test))] // Mac-only consumer; pinned by tests on every host
pub(crate) fn assoc_reset_target(prev: Option<&str>, all_handlers: &[String]) -> Option<String> {
    let eq = |a: &str, b: &str| a.eq_ignore_ascii_case(b); // LS bundle-id matching is case-insensitive
    if let Some(p) = prev {
        if !eq(p, FALCON_BUNDLE_ID) && all_handlers.iter().any(|h| eq(h, p)) {
            return Some(p.to_string());
        }
    }
    all_handlers.iter().find(|h| eq(h, PREVIEW_BUNDLE_ID)).cloned()
}

/// 1.1.0-rc.1 (issue #11 batch, M2): Reset touches a UTI only while FALCON is its current default
/// (case-insensitive); otherwise the user's current choice stands (Photoshop is never turned into
/// Preview, and a type moved to another app after Make default stays there). Then the existing
/// captured → Preview → skip ladder applies. Both the rows' Reset button and the Reset action use it.
#[cfg(any(target_os = "macos", test))] // Mac-only consumer; pinned by tests on every host
pub(crate) fn assoc_reset_plan(current: Option<&str>, prev: Option<&str>, handlers: &[String]) -> Option<String> {
    if current.is_some_and(|c| c.eq_ignore_ascii_case(FALCON_BUNDLE_ID)) { assoc_reset_target(prev, handlers) } else { None }
}

/// 1.1.0-rc.1 (issue #11 batch, M2 + M3): one UTI of a Mac Reset: plan (M2), set, and on success
/// consume the captured incumbent (M3), so the next Make default captures afresh instead of a later
/// Reset restoring an app the user has since replaced. None = skipped; Some((target, LS status)).
#[cfg(any(target_os = "macos", test))] // Mac-only consumer; pinned by tests on every host
pub(crate) fn assoc_reset_step(map: &mut BTreeMap<String, String>, uti: &str, current: Option<&str>,
    handlers: &[String], set_default: impl FnOnce(&str) -> i32) -> Option<(String, i32)> {
    let target = assoc_reset_plan(current, map.get(uti).map(String::as_str), handlers)?;
    let st = set_default(&target);
    if st == 0 { map.remove(uti); }
    Some((target, st))
}

/// 1.1.0-rc.1 (issue #11 batch, M4): a Mac test or diagnostic build can't set defaults
/// (`mac_experiment::associations_allowed`), so the first-launch popup is neither armed nor opened
/// there: (arm, open) pass through only when allowed. The latch stays, in the test build's own profile.
#[cfg(any(target_os = "macos", test))] // Mac-only consumer; pinned by tests on every host
pub(crate) fn assoc_popup_allowed(arm: bool, open: bool, allowed: bool) -> (bool, bool) {
    (arm && allowed, open && allowed)
}

/// v0.9.16 (Round B assoc, Mac): the first-launch popup's choice → family-index set (ASSOC_FAMILIES
/// order). 0 = None (declare-only), 1 = RAW + JPG/HEIC (the photographer core: JPEG, HEIC, RAW),
/// 2 = all supported formats. Pure; pinned by test against the family labels.
#[cfg(any(target_os = "macos", test))] // Mac-only consumer; pinned by tests on every host
pub(crate) fn assoc_prompt_families(choice: i32) -> &'static [usize] {
    match choice {
        1 => &[0, HEIC_FAMILY_IDX, 8],
        2 => &[0, 1, 2, 3, 4, 5, 6, 7, 8],
        _ => &[],
    }
}

/// v0.8.71 (Round B assoc): is a HEIC codec installed, for the Settings HEIC association row?
/// Windows: the READ-ONLY WIC codec-registry probe (falcon-decode, session-cached — a codec installed
/// mid-session enables on the next launch, accepted). macOS/other: `Some(true)` — Image I/O decodes
/// HEIC natively, no probe (the accel_avail_for per-platform-availability rule: never gate one
/// platform's arm on another's probe). 1.1.0-rc.1 (issue #11, the plan's A5): three answers — `None`
/// is a check that failed or was incomplete, never proof that the codec is missing.
pub(crate) fn heic_codec_state() -> Option<bool> {
    #[cfg(windows)]
    {
        falcon_decode::wic_heif_codec_state()
    }
    #[cfg(not(windows))]
    {
        Some(true)
    }
}

/// 1.1.0-rc.1 (issue #11, the plan's A5): the HEIC row and Update treat only a DEFINITE "not
/// installed" as absent. An unknown answer leaves the row enabled and every HEIC claim in place, so a
/// failed check can no longer remove a working registration at boot.
#[must_use]
pub(crate) fn heic_assoc_available(state: Option<bool>) -> bool {
    state != Some(false)
}

/// v0.8.71 (Round B assoc): force the HEIC family OFF in an apply-mask when the OS codec is absent —
/// registering an Open-With claim for a format the machine cannot decode would be a lie (Explorer
/// would offer Falcon, Falcon would show the decode-failure card). PURE so the gate unit-tests on any
/// host; the callers pass `heic_assoc_available(heic_codec_state())`. Every other family passes
/// through untouched.
pub(crate) fn gate_heic(on: &mut [bool], heic_avail: bool) {
    if !heic_avail {
        if let Some(h) = on.get_mut(HEIC_FAMILY_IDX) {
            *h = false;
        }
    }
}

#[cfg(windows)]
pub(crate) use crate::windows_assoc::*;

// Non-Windows: inert stubs so the shared UI wiring compiles — the section stays in its
// "not registered" state and Apply reports the platform limit.
#[cfg(not(windows))]
pub(crate) fn assoc_registered() -> bool {
    false
}
#[cfg(not(windows))]
pub(crate) fn assoc_family_states() -> Vec<bool> {
    vec![false; ASSOC_FAMILIES.len()]
}
#[cfg(not(windows))]
pub(crate) fn assoc_apply(_on: &[bool], _distinct: bool) -> std::io::Result<()> {
    Err(std::io::Error::other("file associations are Windows-only"))
}
#[cfg(not(windows))]
pub(crate) fn assoc_remove() {}
#[cfg(not(windows))]
pub(crate) fn assoc_upgrade_icons(_distinct: bool) -> std::io::Result<()> { Ok(()) }
#[cfg(not(windows))]
pub(crate) fn assoc_raw_icons(_distinct: bool) -> std::io::Result<()> { Ok(()) }
#[cfg(not(windows))]
pub(crate) fn assoc_cleanup_heic() -> std::io::Result<bool> { Ok(false) }
#[cfg(not(windows))]
pub(crate) fn assoc_repair_type_name() -> bool {
    false
}
#[cfg(not(windows))]
pub(crate) fn open_default_apps() {}

/// v0.9.16 (Round B assoc, Mac): the SINGLE live source of the nine captured per-family incumbent
/// default handlers (the GPU-memo pattern — a process-global rather than a threaded parameter, so no
/// save path can rebuild `Settings` and drop a captured incumbent). Boot seeds it from the loaded
/// Settings; the Mac "Make default" capture writes a slot AT MOST ONCE (the never-overwrite owner
/// rule lives at the write fn); `build_settings` snapshots it into every save. Windows never writes
/// it — all-None serialises to NO keys (skip-when-absent), byte-identical settings.json.
/// v0.9.17 (B-audit FIX 2): each family's captured incumbents are stored PER UTI, not one id per
/// family. A multi-vendor RAW user whose .cr3/.nef/.arw defaults differ (Canon DPP / Nikon NX /
/// Sony…) now has EACH captured and restored independently — the old single-id capture recorded only
/// exts[0]'s incumbent while Make-default/Reset touched every UTI, silently clobbering (then wrongly
/// restoring) the others. The live slot + the persisted `assoc_prev_default_<family>` key hold an
/// ENCODED map "uti=bundleid|uti=bundleid": reverse-DNS UTIs and bundle ids never contain '=' or '|'
/// (asserted by the round-trip test), so the separators are unambiguous. An empty map encodes to None
/// (skip-when-absent preserved — Windows + untouched installs still write no keys).
static ASSOC_PREV: Mutex<[Option<String>; 9]> = Mutex::new([None, None, None, None, None, None, None, None, None]);
/// Boot seed — the loaded settings' captured incumbents (encoded map strings) into the live slot.
pub(crate) fn assoc_prev_seed(v: [Option<String>; 9]) {
    *ASSOC_PREV.lock().unwrap_or_else(|e| e.into_inner()) = v;
}
/// Snapshot the live captured incumbents (encoded map strings; read at every settings build).
pub(crate) fn assoc_prev_snapshot() -> [Option<String>; 9] {
    ASSOC_PREV.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
/// Store one family's re-encoded incumbent map back into the live slot. UI-thread only (Settings /
/// popup callbacks), so the decode→mutate→store sequence needs no cross-thread atomicity.
#[cfg(target_os = "macos")] // Mac-only writer; the slot itself is cross-platform
pub(crate) fn assoc_prev_store(idx: usize, encoded: Option<String>) {
    if let Some(slot) = ASSOC_PREV.lock().unwrap_or_else(|e| e.into_inner()).get_mut(idx) {
        *slot = encoded;
    }
}
/// Encode a UTI→incumbent map to "uti=id|uti=id" (BTreeMap key order = deterministic output). None
/// when empty so an untouched family serialises to no key.
#[cfg(any(target_os = "macos", test))] // pinned by tests on every host
pub(crate) fn encode_prev_map(map: &BTreeMap<String, String>) -> Option<String> {
    if map.is_empty() {
        return None;
    }
    Some(map.iter().map(|(u, b)| format!("{u}={b}")).collect::<Vec<_>>().join("|"))
}
/// Decode "uti=id|uti=id" into a UTI→incumbent map. MIGRATION: a pre-v0.9.17 value is a bare bundle
/// id (contains no '='); it is treated as the incumbent for `legacy_uti` — the family's representative
/// UTI, which is exactly what the old per-family capture read off exts[0] — and every other UTI falls
/// through the reset ladder. Malformed / empty tokens are skipped defensively.
#[cfg(any(target_os = "macos", test))] // pinned by tests on every host
pub(crate) fn decode_prev_map(s: Option<&str>, legacy_uti: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Some(s) = s.map(str::trim).filter(|s| !s.is_empty()) else {
        return map;
    };
    if !s.contains('=') {
        // Legacy single bare id → the representative UTI's incumbent (lazy migration; the next
        // Make-default re-encodes this family to the new "uti=id|…" form).
        if !legacy_uti.is_empty() {
            map.insert(legacy_uti.to_string(), s.to_string());
        }
        return map;
    }
    for tok in s.split('|') {
        if let Some((u, b)) = tok.split_once('=') {
            if !u.is_empty() && !b.is_empty() {
                map.insert(u.to_string(), b.to_string());
            }
        }
    }
    map
}
/// Insert one UTI's incumbent, FIRST-capture-wins (an existing key is never overwritten) and NEVER
/// Falcon's own id. Returns whether it stored (for the caller's log count).
#[cfg(any(target_os = "macos", test))] // Mac-only writer; pinned by tests on every host
pub(crate) fn prev_capture_into(map: &mut BTreeMap<String, String>, uti: &str, incumbent: &str) -> bool {
    if incumbent.eq_ignore_ascii_case(FALCON_BUNDLE_ID) || map.contains_key(uti) {
        return false;
    }
    map.insert(uti.to_string(), incumbent.to_string());
    true
}

/// v0.8.183 (W10) — **HAS falcon.log FILLED ITS SESSION BUDGET?**
///
/// `log_init` rotates `falcon.log → falcon.log.1` ONCE, at process start, and nothing anywhere
/// measures the file again. The full-res tier writes three unthrottled lines per decode cycle
/// (`decode start`, the result line, `published`), so the 2026-08-13 owner log's ~9 publishes/second
/// is ~27 lines/s ≈ 2.3 KB/s — **~9 MB/hour, ~215 MB/day**, beside the executable (the v0.8.82 owner
/// ruling puts the file in the exe's own folder: a portable install, a USB stick, a synced folder).
/// A convergence bug is what makes that rate real, and §1's whole thesis is that the class recurs.
///
/// So the sink gets the bound the boot path already has, mid-session: at the cap it rotates in place
/// — same one-generation shape, same `log_backup_path` helper — and the session continues into a
/// fresh file. Two bounded files, never one unbounded one.
///
/// FALSIFIER (L28): return `false` (the shipped state) and the 65 MB row ends with a single
/// unbounded file; compare `written` alone without the line and the cap is crossed by one line's
/// worth every time.
#[inline]
#[must_use]
pub(crate) fn log_rotate_due(written: u64, line_len: u64, cap: u64) -> bool {
    written.saturating_add(line_len) > cap
}

/// v0.8.183 (W10) — the in-session cap. 64 MB is ~7 hours of the owner's churn log and ~30 ordinary
/// culling days; with the one `.1` generation the on-disk ceiling is 128 MB.
pub(crate) const LOG_SIZE_CAP_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(test)]
#[path = "process_life_tests.rs"]
mod tests;
