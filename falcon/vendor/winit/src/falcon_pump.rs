//! Windows gives paint priority over the thread timer that delivers Precision Touchpad scrolling.
//! Falcon takes a waiting timer first and gives Windows the next turn to choose any message.
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::Instant;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{RedrawWindow, RDW_INTERNALPAINT};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::{GetCurrentInputMessageSource, INPUT_MESSAGE_SOURCE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TIMERS: u8 = 1;
const YIELD: u8 = 2;
static MODE: AtomicU8 = AtomicU8::new(TIMERS);
const LOG: u8 = 4;
static BOOT: OnceLock<String> = OnceLock::new();
static ORIGIN: OnceLock<Instant> = OnceLock::new();

fn selection(value: Option<&str>) -> (u8, String) {
    let timer_order = "Waiting timers go first, then Windows chooses the next message.";
    let defer = "Repaint requests wait for an empty queue.";
    let mut name = value.unwrap_or("unset").to_owned();
    let (mode, effect) = match value {
        None | Some("timers") => (TIMERS, timer_order.to_owned()),
        Some("off") => (0, "Windows chooses every message and repaint requests go straight to Windows.".to_owned()),
        Some("yield") => (YIELD, format!("Windows chooses every message. {defer}")),
        Some("both") => (TIMERS | YIELD, format!("{timer_order} {defer}")),
        Some(other) => {
            name = format!("{other:?} is unknown (values: off, timers, yield, both)");
            (TIMERS, timer_order.to_owned())
        }
    };
    (mode, format!("boot: FALCON_PUMP={name}. {effect}"))
}
/// Select once, before the first window; the diagnostic log records this line.
pub fn initialize() -> &'static str {
    BOOT.get_or_init(|| {
        let value = std::env::var_os("FALCON_PUMP").map(|v| v.to_string_lossy().into_owned());
        let (mode, line) = selection(value.as_deref());
        MODE.store(mode, Ordering::Relaxed);
        line
    })
}
/// All scroll times use this one monotonic origin, including separate episodes.
pub fn origin() -> Instant {
    *ORIGIN.get_or_init(Instant::now)
}
fn ms(at: Instant) -> u64 {
    at.saturating_duration_since(origin())
        .as_millis()
        .min(u64::MAX as u128) as u64
}
pub fn set_enabled(enabled: bool) {
    if enabled {
        MODE.fetch_or(LOG, Ordering::Relaxed);
    } else {
        MODE.fetch_and(!LOG, Ordering::Relaxed);
    }
    TRACE.with(|slot| *slot.borrow_mut() = PumpTrace::default());
}
pub(crate) fn yields() -> bool {
    MODE.load(Ordering::Relaxed) & YIELD != 0
}
thread_local! {
    static AFTER_TIMER: Cell<bool> = const { Cell::new(false) };
    static DEFERRED: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
    static DISPATCH: Cell<Option<Dispatch>> = const { Cell::new(None) };
    static TRACE: RefCell<PumpTrace> = RefCell::new(PumpTrace::default());
}
#[derive(Clone, Copy)]
struct Dispatch {
    hwnd: HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    retrieved: u32,
}
/// The owning thread requests the paint immediately unless the comparison mode defers it.
pub(crate) unsafe fn request_redraw(hwnd: HWND) {
    if yields() {
        DEFERRED.with(|pending| {
            let mut pending = pending.borrow_mut();
            if !pending.contains(&hwnd) {
                pending.push(hwnd);
            }
        });
    } else {
        unsafe {
            RedrawWindow(hwnd, std::ptr::null(), 0, RDW_INTERNALPAINT);
        }
    }
}
pub(crate) fn has_deferred() -> bool {
    yields() && DEFERRED.with(|p| !p.borrow().is_empty())
}
pub(crate) fn forget(hwnd: HWND) {
    if !yields() {
        return;
    }
    DEFERRED.with(|p| p.borrow_mut().retain(|&w| w != hwnd));
}

/// After a timer, one unfiltered retrieval lets waiting input or paint take its normal turn.
/// Only winit's own loop comes here to release a deferred repaint.
pub(crate) unsafe fn peek(msg: &mut MSG) -> Option<DispatchGuard> {
    let mode = MODE.load(Ordering::Relaxed);
    let diagnostic = mode & LOG != 0;
    if diagnostic {
        let bits = unsafe { GetQueueStatus(QS_TIMER | QS_INPUT | QS_PAINT | QS_POSTMESSAGE) } >> 16;
        TRACE.with(|t| t.borrow_mut().turn(ms(Instant::now()), bits));
    }
    let timer_first = mode & TIMERS != 0;
    let mut found = timer_first
        && !AFTER_TIMER.with(|previous| previous.replace(false))
        && unsafe { PeekMessageW(msg, 0, WM_TIMER, WM_TIMER, PM_REMOVE) } != 0;
    if !found {
        found = unsafe { PeekMessageW(msg, 0, 0, 0, PM_REMOVE) } != 0;
    }
    if !found && mode & YIELD != 0 {
        let pending = DEFERRED.with(|pending| std::mem::take(&mut *pending.borrow_mut()));
        if !pending.is_empty() {
            if diagnostic {
                TRACE.with(|t| t.borrow_mut().empty += 1);
            }
            for hwnd in pending {
                unsafe {
                    RedrawWindow(hwnd, std::ptr::null(), 0, RDW_INTERNALPAINT);
                }
            }
            found = unsafe { PeekMessageW(msg, 0, 0, 0, PM_REMOVE) } != 0;
        }
    }
    let retrieved = if diagnostic && found {
        let now = Instant::now();
        let retrieved = unsafe { GetTickCount() };
        TRACE.with(|t| t.borrow_mut().retrieval(ms(now), msg));
        retrieved
    } else {
        0
    };
    if !found {
        return None;
    }
    if timer_first && msg.message == WM_TIMER {
        AFTER_TIMER.with(|previous| previous.set(true));
    }
    let previous = diagnostic.then(|| {
        DISPATCH.with(|slot| {
            slot.replace(Some(Dispatch {
                hwnd: msg.hwnd,
                message: msg.message,
                wparam: msg.wParam,
                lparam: msg.lParam,
                time: msg.time,
                retrieved,
            }))
        })
    });
    Some(DispatchGuard(previous))
}
/// The scoped identity includes hooks and nested sent-message delivery.
pub(crate) struct DispatchGuard(Option<Option<Dispatch>>);
impl Drop for DispatchGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            TRACE.with(|t| {
                let mut t = t.borrow_mut();
                // A wheel for another window still belongs in the thread's census.
                if let Some(item) = t.pending_wheel.take() {
                    if let Some(e) = &mut t.episode {
                        e.census.add(&item);
                    }
                }
            });
            DISPATCH.with(|s| s.set(previous));
        }
    }
}
impl DispatchGuard {
    pub(crate) fn handled(&self, handled: bool, msg: &MSG) {
        if self.0.is_some() {
            TRACE.with(|t| {
                let mut t = t.borrow_mut();
                if handled {
                    t.hook_handled += 1;
                } else if msg.message == WM_PAINT {
                    if let Some(e) = &mut t.episode {
                        e.paints += 1;
                    }
                }
            });
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WheelDetails {
    pub age_ms: u32,
    pub message_time: u32,
    pub retrieved_time: u32,
    pub device: i32,
    pub source: i32,
    pub source_ok: bool,
    pub extra: isize,
    pub queued: bool,
    pub style: i32,
    pub ex_style: i32,
}
#[doc(hidden)]
pub fn wheel_details(hwnd: HWND, message: u32, wparam: usize, lparam: isize) -> WheelDetails {
    let queued = DISPATCH.with(|s| {
        let d = s.get().filter(|d| {
            d.hwnd == hwnd
                && d.message == message
                && d.wparam == wparam
                && d.lparam == lparam
                && unsafe { InSendMessageEx(std::ptr::null()) } == 0
        });
        if d.is_some() {
            s.set(None);
        }
        d
    });
    let mut source: INPUT_MESSAGE_SOURCE = unsafe { std::mem::zeroed() };
    let source_ok = unsafe { GetCurrentInputMessageSource(&mut source) } != 0;
    let (time, retrieved) = queued.map_or((0, 0), |d| (d.time, d.retrieved));
    WheelDetails {
        age_ms: if queued.is_some() {
            retrieved.wrapping_sub(time)
        } else {
            0
        },
        message_time: if queued.is_some() { time } else { 0 },
        retrieved_time: if queued.is_some() { retrieved } else { 0 },
        device: source.deviceType,
        source: source.originId,
        source_ok,
        extra: unsafe { GetMessageExtraInfo() },
        queued: queued.is_some(),
        style: unsafe { GetWindowLongW(hwnd, GWL_STYLE) },
        ex_style: unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) },
    }
}
fn device_name(value: i32) -> &'static str {
    match value {
        2 => "mouse",
        16 => "touchpad",
        _ => "other",
    }
}
fn source_name(value: i32) -> &'static str {
    match value {
        1 => "hardware",
        2 => "injected",
        4 => "system",
        _ => "unavailable",
    }
}
fn class_name(hwnd: HWND) -> String {
    if hwnd == 0 {
        return "no-window".to_owned();
    }
    let mut name = [0u16; 256];
    let count =
        unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) }.max(0) as usize;
    let name = String::from_utf16_lossy(&name[..count]);
    if name == "Window Class" {
        "Falcon-window".to_owned()
    } else if name.is_empty() {
        "unknown-class".to_owned()
    } else {
        name
    }
}
#[derive(Clone)]
struct Taken {
    at: u64,
    id: u32,
    class: String,
}
#[derive(Default)]
struct Census {
    rows: BTreeMap<(u32, String), (u64, u64)>,
    overflow: u64,
}
impl Census {
    fn add(&mut self, t: &Taken) {
        let key = (t.id, t.class.clone());
        if !self.rows.contains_key(&key) && self.rows.len() >= 128 {
            self.overflow += 1;
            return;
        }
        let row = self.rows.entry(key).or_default();
        row.0 += 1;
        row.1 = t.at;
    }
    fn line(&self, before: Option<u64>) -> String {
        let mut out = String::new();
        use std::fmt::Write;
        for ((id, class), (count, at)) in &self.rows {
            let _ = write!(
                out,
                "[id=0x{id:x},class={class:?},count={count},last_ms={at},before_wheel_ms={}]",
                before.map_or(0, |end| end.saturating_sub(*at))
            );
        }
        let _ = write!(out, "overflow={}", self.overflow);
        out
    }
}
struct Episode {
    first: u64,
    last: u64,
    census: Census,
    wheel: VecDeque<(u64, WheelDetails)>,
    gaps: VecDeque<String>,
    gap_censuses_dropped: u64,
    intervals: Box<[u64; 4097]>,
    retrievals: u64,
    max_gap: u64,
    turns: u64,
    paints: u64,
    timer_since: Option<u64>,
    timer_max: u64,
    bits: [u64; 4],
    empty_start: u64,
    hook_start: u64,
}
impl Episode {
    fn new(now: u64, empty: u64, hook: u64) -> Self {
        Self {
            first: now,
            last: now,
            census: Census::default(),
            wheel: VecDeque::new(),
            gaps: VecDeque::new(),
            gap_censuses_dropped: 0,
            intervals: Box::new([0; 4097]),
            retrievals: 0,
            max_gap: 0,
            turns: 0,
            paints: 0,
            timer_since: None,
            timer_max: 0,
            bits: [0; 4],
            empty_start: empty,
            hook_start: hook,
        }
    }
}
#[derive(Default)]
struct PumpTrace {
    history: VecDeque<Taken>,
    history_dropped: u64,
    episode: Option<Episode>,
    last_retrieval: Option<u64>,
    pending_wheel: Option<Taken>,
    empty: u64,
    hook_handled: u64,
}
impl PumpTrace {
    fn turn(&mut self, now: u64, bits: u32) {
        if let Some(e) = &mut self.episode {
            e.turns += 1;
            for (count, bit) in
                e.bits
                    .iter_mut()
                    .zip([QS_TIMER, QS_INPUT, QS_PAINT, QS_POSTMESSAGE])
            {
                *count += u64::from(bits & bit != 0);
            }
            if bits & QS_TIMER != 0 {
                let start = *e.timer_since.get_or_insert(now);
                e.timer_max = e.timer_max.max(now - start);
            } else if let Some(start) = e.timer_since.take() {
                e.timer_max = e.timer_max.max(now - start);
            }
        }
    }
    fn retrieval(&mut self, now: u64, msg: &MSG) {
        let item = Taken {
            at: now,
            id: msg.message,
            class: class_name(msg.hwnd),
        };
        if let Some(e) = &mut self.episode {
            if let Some(last) = self.last_retrieval {
                let gap = now.saturating_sub(last);
                e.intervals[gap.min(4096) as usize] += 1;
                e.retrievals += 1;
                e.max_gap = e.max_gap.max(gap);
            }
            if !matches!(msg.message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
                e.census.add(&item);
            }
        }
        self.last_retrieval = Some(now);
        if matches!(msg.message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
            self.pending_wheel = Some(item.clone());
        }
        while self
            .history
            .front()
            .is_some_and(|t| now.saturating_sub(t.at) > 400)
        {
            self.history.pop_front();
        }
        if self.history.len() == 8192 {
            self.history.pop_front();
            self.history_dropped += 1;
        }
        self.history.push_back(item);
    }
    fn wheel(&mut self, now: u64, details: WheelDetails) {
        let previous = self.episode.as_ref().map(|e| e.last);
        let gap = previous.map(|p| now.saturating_sub(p));
        let mut census = Census::default();
        if gap.is_none_or(|gap| gap >= 100) {
            let before = self
                .history
                .len()
                .saturating_sub(usize::from(details.queued));
            for t in self
                .history
                .iter()
                .take(before)
                .filter(|t| now.saturating_sub(t.at) <= 400)
            {
                census.add(t);
            }
        }
        let e = self
            .episode
            .get_or_insert_with(|| Episode::new(now, self.empty, self.hook_handled));
        if gap.is_none_or(|gap| gap >= 100) {
            if e.gaps.len() == 16 {
                e.gaps.pop_front();
                e.gap_censuses_dropped += 1;
            }
            e.gaps.push_back(format!(
                "[wheel_ms={now},gap_ms={},{}]",
                gap.map_or_else(|| "first".to_owned(), |g| g.to_string()),
                census.line(Some(now))
            ));
        }
        // Add a retrieved wheel only after Falcon closes any preceding position episode.
        if details.queued {
            if let Some(item) = self.pending_wheel.take() {
                e.census.add(&item);
            }
        }
        e.last = now;
        if e.wheel.len() == 16 {
            e.wheel.pop_front();
        }
        e.wheel.push_back((now, details));
    }
    fn finish(&mut self) -> String {
        let Some(e) = self.episode.take() else {
            return String::new();
        };
        let mut running = 0;
        let median = e
            .intervals
            .iter()
            .position(|n| {
                running += n;
                running >= e.retrievals.div_ceil(2).max(1)
            })
            .unwrap_or(0);
        use std::fmt::Write;
        let mut out = format!(" pump(first_ms={},last_ms={},retrievals={},gap_p50_ms={},gap_max_ms={},turns={},timer_pending_max_ms={},queue_turns(timer,input,paint,posted)={:?},paints={},empty_releases={},hook_handled={},history_dropped={},gap_censuses_dropped={}) census={}", e.first, e.last, e.retrievals, median, e.max_gap, e.turns, e.timer_max, e.bits, e.paints, self.empty - e.empty_start, self.hook_handled - e.hook_start, self.history_dropped, e.gap_censuses_dropped, e.census.line(None));
        out.push_str(" wheel_details=");
        for (at, d) in e.wheel {
            let tick = |value: u32| {
                if d.queued {
                    value.to_string()
                } else {
                    "unavailable".to_owned()
                }
            };
            let _ = write!(out, "[at_ms={at},msg_time_ms={},retrieved_time_ms={},age_ms={},device={},device_id={},origin={},origin_id={},source_ok={},extra=0x{:x},delivery={},style=0x{:x},ex_style=0x{:x}]", tick(d.message_time), tick(d.retrieved_time), tick(d.age_ms), device_name(d.device), d.device, source_name(d.source), d.source, d.source_ok, d.extra, if d.queued { "queued" } else { "direct" }, d.style, d.ex_style);
        }
        out.push_str(" before_gap_census=");
        for gap in e.gaps {
            out.push_str(&gap);
        }
        out
    }
}
/// Attach the source sample after closing a previous episode in Falcon's position trace.
pub fn wheel(at: Instant, details: WheelDetails) {
    TRACE.with(|t| t.borrow_mut().wheel(ms(at), details));
}
/// Append to the existing scroll line when its position episode closes.
pub fn finish() -> String {
    TRACE.with(|t| t.borrow_mut().finish())
}
/// Only the HID usage and count enter the log; names and paths never enter this function.
pub fn touchpad_line() -> String {
    use windows_sys::Win32::UI::Input::*;
    let size = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0;
    if unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, size) } == u32::MAX {
        return "boot: precision_touchpad present=unknown count=unknown enumeration_ok=false"
            .to_owned();
    }
    let mut devices = vec![unsafe { std::mem::zeroed::<RAWINPUTDEVICELIST>() }; count as usize];
    let stored = unsafe { GetRawInputDeviceList(devices.as_mut_ptr(), &mut count, size) };
    if stored == u32::MAX {
        return "boot: precision_touchpad present=unknown count=unknown enumeration_ok=false"
            .to_owned();
    }
    let mut touchpads = 0;
    let mut complete = true;
    for device in devices
        .into_iter()
        .take(stored as usize)
        .filter(|d| d.dwType == RIM_TYPEHID)
    {
        let mut info: RID_DEVICE_INFO = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<RID_DEVICE_INFO>() as u32;
        let mut bytes = info.cbSize;
        if unsafe {
            GetRawInputDeviceInfoW(
                device.hDevice,
                RIDI_DEVICEINFO,
                &mut info as *mut _ as _,
                &mut bytes,
            )
        } == u32::MAX
        {
            complete = false;
            continue;
        }
        let hid = unsafe { info.Anonymous.hid };
        touchpads += u32::from(hid.usUsagePage == 0x0D && hid.usUsage == 0x05);
    }
    format!(
        "boot: precision_touchpad present={} count={touchpads} enumeration_ok={complete}",
        if touchpads != 0 {
            "yes"
        } else if complete {
            "no"
        } else {
            "unknown"
        }
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static SERIAL: Mutex<()> = Mutex::new(());
    thread_local! { static ROW: RefCell<Row> = RefCell::new(Row::default()); }
    #[derive(Default)]
    struct Row {
        paints: usize,
        timer_at: Option<(usize, Duration)>,
        start: Option<Instant>,
        again: bool,
        wheels: Vec<WheelDetails>,
        nested: bool,
    }
    unsafe extern "system" fn proc(
        hwnd: HWND,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        match message {
            WM_PAINT => {
                let again = ROW.with(|r| {
                    let mut r = r.borrow_mut();
                    r.paints += 1;
                    r.again && r.paints < 30
                });
                std::thread::sleep(Duration::from_millis(2));
                let result = unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
                if again {
                    unsafe {
                        request_redraw(hwnd);
                    }
                }
                result
            }
            WM_TIMER => {
                ROW.with(|r| {
                    let mut r = r.borrow_mut();
                    if r.timer_at.is_none() {
                        r.timer_at = Some((r.paints, r.start.unwrap().elapsed()));
                    }
                });
                0
            }
            WM_MOUSEWHEEL => {
                let d = wheel_details(hwnd, message, wparam, lparam);
                let nested = ROW.with(|r| {
                    let mut r = r.borrow_mut();
                    r.wheels.push(d);
                    std::mem::take(&mut r.nested)
                });
                if nested {
                    unsafe {
                        SendMessageW(hwnd, message, wparam, lparam);
                    }
                }
                wheel(Instant::now(), d);
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }
    struct PrivateDesktop {
        previous: isize,
        own: isize,
    }
    impl PrivateDesktop {
        fn new() -> Self {
            use windows_sys::Win32::System::{
                StationsAndDesktops::*, Threading::GetCurrentThreadId,
            };
            let thread = unsafe { GetCurrentThreadId() };
            let previous = unsafe { GetThreadDesktop(thread) };
            let name: Vec<u16> = format!("FalconPump35-{}-{thread}\0", std::process::id())
                .encode_utf16()
                .collect();
            let own = unsafe {
                CreateDesktopW(
                    name.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS,
                    std::ptr::null(),
                )
            };
            assert_ne!(own, 0, "private desktop creation");
            assert_ne!(unsafe { SetThreadDesktop(own) }, 0);
            Self { previous, own }
        }
    }
    impl Drop for PrivateDesktop {
        fn drop(&mut self) {
            use windows_sys::Win32::System::StationsAndDesktops::*;
            unsafe {
                SetThreadDesktop(self.previous);
                CloseDesktop(self.own);
            }
        }
    }
    // This desktop never becomes the input desktop. No API switches or displays it.
    // The zero-area layered window mirrors winit's own hidden thread-event target.
    struct Hidden(HWND, PrivateDesktop);
    impl Hidden {
        fn new() -> Self {
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            let desktop = PrivateDesktop::new();
            let class: Vec<u16> = "FalconPumpHidden35\0".encode_utf16().collect();
            let module = unsafe { GetModuleHandleW(std::ptr::null()) };
            let mut wc: WNDCLASSW = unsafe { std::mem::zeroed() };
            wc.hInstance = module;
            wc.lpszClassName = class.as_ptr();
            wc.lpfnWndProc = Some(proc);
            unsafe {
                RegisterClassW(&wc);
            }
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    module,
                    std::ptr::null(),
                )
            };
            assert_ne!(hwnd, 0, "hidden window creation");
            unsafe {
                SetWindowLongW(hwnd, GWL_STYLE, (WS_VISIBLE | WS_POPUP) as i32);
                SetWindowPos(
                    hwnd,
                    0,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE,
                );
            }
            Self(hwnd, desktop)
        }
    }
    impl Drop for Hidden {
        fn drop(&mut self) {
            forget(self.0);
            unsafe {
                KillTimer(self.0, 1);
                DestroyWindow(self.0);
            }
        }
    }
    unsafe fn dispatch_one() -> Option<u32> {
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        let scope = unsafe { peek(&mut msg) }?;
        scope.handled(false, &msg);
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Some(msg.message)
    }
    /// Falsifier: select unfiltered retrieval for an unset or unknown value, or mislabel a mode.
    #[test]
    fn pump_switch_values_and_boot_lines() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (value, flags, line) in [
            (None, TIMERS, "boot: FALCON_PUMP=unset. Waiting timers go first, then Windows chooses the next message."),
            (Some("timers"), TIMERS, "boot: FALCON_PUMP=timers. Waiting timers go first, then Windows chooses the next message."),
            (Some("off"), 0, "boot: FALCON_PUMP=off. Windows chooses every message and repaint requests go straight to Windows."),
            (Some("yield"), YIELD, "boot: FALCON_PUMP=yield. Windows chooses every message. Repaint requests wait for an empty queue."),
            (Some("both"), TIMERS | YIELD, "boot: FALCON_PUMP=both. Waiting timers go first, then Windows chooses the next message. Repaint requests wait for an empty queue."),
            (Some("wrong"), TIMERS, "boot: FALCON_PUMP=\"wrong\" is unknown (values: off, timers, yield, both). Waiting timers go first, then Windows chooses the next message."),
        ] {
            assert_eq!(selection(value), (flags, line.to_owned()));
            println!("{line}");
        }
    }
    /// Falsifiers: omit timer-first retrieval; immediately issue deferred paint requests.
    /// The native hidden window never becomes visible and every paint requests its successor.
    #[test]
    fn hidden_pump_timer_waits_and_empty_points() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for value in [None, Some("timers"), Some("off"), Some("yield"), Some("both")] {
            std::thread::spawn(move || {
                MODE.store(selection(value).0, Ordering::Relaxed);
                set_enabled(true);
                let w = Hidden::new();
                ROW.with(|r| r.borrow_mut().again = true);
                unsafe { request_redraw(w.0); }
                assert_eq!(has_deferred(), selection(value).0 & YIELD != 0);
                assert_eq!(unsafe { dispatch_one() }, Some(WM_PAINT));
                ROW.with(|r| r.borrow_mut().start = Some(Instant::now()));
                assert_ne!(unsafe { SetTimer(w.0, 1, 10, None) }, 0);
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline && ROW.with(|r| r.borrow().timer_at.is_none() || r.borrow().paints < 30) {
                    if unsafe { dispatch_one() }.is_none() { std::thread::sleep(Duration::from_millis(1)); }
                }
                let (paints, timer) = ROW.with(|r| (r.borrow().paints, r.borrow().timer_at));
                let empty = TRACE.with(|t| t.borrow().empty);
                println!("hidden mode={value:?} paints={paints} first_timer={timer:?} empty_releases={empty}");
                assert_eq!(paints, 30);
                let (before, _wait) = timer.expect("timer dispatch");
                if value == Some("off") {
                    assert_eq!(before, 30, "unfiltered retrieval lets paint starve the timer");
                } else {
                    assert!((1..30).contains(&before), "timer runs between repaints");
                }
                if selection(value).0 & YIELD != 0 { assert_eq!(empty, 30, "one empty retrieval per requested repaint"); }
                assert_ne!(w.1.own, w.1.previous);
                let mut rect = unsafe { std::mem::zeroed() };
                assert_ne!(unsafe { GetWindowRect(w.0, &mut rect) }, 0);
                assert_eq!((rect.right - rect.left, rect.bottom - rect.top), (0, 0));
                set_enabled(false);
            }).join().unwrap();
        }
    }
    fn scroll_load(value: &str) -> Vec<u32> {
        MODE.store(selection(Some(value)).0, Ordering::Relaxed);
        let w = Hidden::new();
        while unsafe { dispatch_one() }.is_some() {}
        ROW.with(|r| *r.borrow_mut() = Row {
            start: Some(Instant::now()),
            again: true,
            ..Row::default()
        });
        unsafe { request_redraw(w.0) };
        let mut sequence = vec![unsafe { dispatch_one() }.expect("initial paint")];
        let mut last_wheel = Instant::now();
        for _ in 1..30 {
            // The successor paint waits while the next wheel and timer become ready.
            assert_ne!(unsafe { SetTimer(w.0, 1, 10, None) }, 0);
            std::thread::sleep(Duration::from_millis(12).saturating_sub(last_wheel.elapsed()));
            assert_ne!(unsafe { PostMessageW(w.0, WM_MOUSEWHEEL, 120 << 16, 0) }, 0);
            last_wheel = Instant::now();
            // Observe timer readiness without retrieving its message.
            let ready = unsafe {
                MsgWaitForMultipleObjectsEx(0, std::ptr::null(), 2000, QS_TIMER, MWMO_INPUTAVAILABLE)
            };
            assert_eq!(ready, 0, "timer is ready");
            for _ in 0..3 {
                let message = unsafe { dispatch_one() }.expect("timer, wheel and paint are due");
                sequence.push(message);
                if message == WM_TIMER {
                    assert_ne!(unsafe { KillTimer(w.0, 1) }, 0);
                }
            }
        }
        assert_eq!(ROW.with(|r| r.borrow().paints), 30);
        assert_eq!(ROW.with(|r| r.borrow().wheels.len()), 29);
        println!("{value}={sequence:?}");
        sequence
    }
    /// Falsifiers: dispatch paint ahead of a ready timer, or release a deferred paint ahead of a wheel.
    #[test]
    fn timers_and_both_dispatch_the_same_scroll_load() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let run = |value| std::thread::spawn(move || scroll_load(value)).join().unwrap();
        let timers = run("timers");
        let both = run("both");
        assert_eq!(timers, both);
        assert_eq!(timers[0], WM_PAINT);
        assert_eq!(timers[1..], [WM_TIMER, WM_MOUSEWHEEL, WM_PAINT].repeat(29));
    }
    /// Falsifiers: promote a timer in off mode, or promote two consecutive timers over other work.
    #[test]
    fn off_matches_windows_and_default_alternates_timer_priority() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        std::thread::spawn(|| {
            MODE.store(0, Ordering::Relaxed);
            set_enabled(false);
            let w = Hidden::new();
            let record = |patched: bool| {
                let posted = [WM_APP + 31, WM_TIMER, WM_PAINT, WM_APP + 32, WM_TIMER, WM_TIMER];
                for id in posted {
                    assert_ne!(unsafe { PostMessageW(w.0, id, 0, 0) }, 0);
                }
                let mut sequence = Vec::new();
                let mut msg: MSG = unsafe { std::mem::zeroed() };
                loop {
                    if patched {
                        let Some(scope) = (unsafe { peek(&mut msg) }) else {
                            break;
                        };
                        drop(scope);
                    } else if unsafe { PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) } == 0 {
                        break;
                    }
                    if posted.contains(&msg.message) {
                        sequence.push(msg.message);
                    }
                }
                sequence
            };
            let base = record(false);
            MODE.store(selection(Some("off")).0, Ordering::Relaxed);
            let off = record(true);
            MODE.store(selection(None).0, Ordering::Relaxed);
            let normal = record(true);
            println!("Windows={base:?} off={off:?} unset={normal:?}");
            assert_eq!(off, base);
            assert_eq!(base, [WM_APP + 31, WM_TIMER, WM_PAINT, WM_APP + 32, WM_TIMER, WM_TIMER]);
            assert_eq!(normal, [WM_TIMER, WM_APP + 31, WM_TIMER, WM_PAINT, WM_TIMER, WM_APP + 32]);
        })
        .join()
        .unwrap();
    }
    /// Falsifiers: clear queued/source fields, use zero age, or omit a census entry.
    #[test]
    fn generated_wheel_age_source_and_census() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        std::thread::spawn(|| {
            MODE.store(0, Ordering::Relaxed);
            set_enabled(true);
            let w = Hidden::new();
            let posted = unsafe { GetTickCount() };
            assert_ne!(unsafe { PostMessageW(w.0, WM_APP + 35, 0, 0) }, 0);
            assert_ne!(
                unsafe { PostMessageW(w.0, WM_MOUSEWHEEL, (120u32 << 16) as usize, 123) },
                0
            );
            std::thread::sleep(Duration::from_millis(35));
            while unsafe { dispatch_one() }.is_some() {}
            unsafe {
                SendMessageW(w.0, WM_MOUSEWHEEL, (60u32 << 16) as usize, 456);
            }
            let wheels = ROW.with(|r| r.borrow().wheels.clone());
            assert_eq!(wheels.len(), 2);
            assert!(wheels[0].queued);
            assert!(!wheels[1].queued);
            assert!(wheels[0].age_ms >= 20);
            assert!(wheels[0].message_time.wrapping_sub(posted) <= 16);
            assert!(wheels[0].source_ok);
            assert_eq!(
                wheels[0].source, 0,
                "posted input has unavailable origin rather than hardware"
            );
            let line = finish();
            println!("{line}");
            assert!(line.contains("id=0x8023"));
            assert!(line.contains("class=\"FalconPumpHidden35\""));
            assert!(line.contains("delivery=queued"));
            assert!(line.contains("delivery=direct"));
            assert!(line.contains("device=other"));
            assert!(line.contains("origin=unavailable"));
            assert!(line.contains("extra=0x"));
            assert!(line.contains("before_gap_census="));
            set_enabled(false);
        })
        .join()
        .unwrap();
    }
    /// Falsifier: retain the consumed identity, classifying an identical nested SendMessage as queued.
    #[test]
    fn a_nested_identical_sent_wheel_has_no_queue_age() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        std::thread::spawn(|| {
            MODE.store(0, Ordering::Relaxed);
            set_enabled(true);
            let w = Hidden::new();
            ROW.with(|r| r.borrow_mut().nested = true);
            unsafe {
                PostMessageW(w.0, WM_MOUSEWHEEL, 120 << 16, 123);
            }
            while unsafe { dispatch_one() }.is_some() {}
            let wheels = ROW.with(|r| r.borrow().wheels.clone());
            assert_eq!(wheels.len(), 2);
            assert!(wheels[0].queued);
            assert!(!wheels[1].queued);
            assert_eq!(wheels[1].message_time, 0);
            assert_eq!(wheels[1].age_ms, 0);
            set_enabled(false);
        })
        .join()
        .unwrap();
    }
    /// Falsifier: omit a wheel whose target has no main-window observer.
    #[test]
    fn another_windows_wheel_stays_in_the_thread_census() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        std::thread::spawn(|| {
            MODE.store(LOG, Ordering::Relaxed);
            TRACE.with(|t| t.borrow_mut().wheel(0, WheelDetails::default()));
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            msg.message = WM_MOUSEWHEEL;
            TRACE.with(|t| t.borrow_mut().retrieval(1, &msg));
            drop(DispatchGuard(Some(None)));
            assert!(finish().contains("id=0x20a"));
            set_enabled(false);
        })
        .join()
        .unwrap();
    }
    /// Falsifier: swap a device/origin label or drop the HID boot fields.
    #[test]
    fn source_labels_and_private_hid_boot_count() {
        assert_eq!(
            [device_name(2), device_name(16), device_name(4)],
            ["mouse", "touchpad", "other"]
        );
        assert_eq!(
            [
                source_name(1),
                source_name(2),
                source_name(4),
                source_name(0)
            ],
            ["hardware", "injected", "system", "unavailable"]
        );
        let line = touchpad_line();
        println!("{line}");
        assert!(line.starts_with("boot: precision_touchpad present="));
        assert!(line.contains(" count="));
        assert!(line.contains(" enumeration_ok="));
    }
    /// Falsifiers: count the current wheel in its preceding census; discard timer queue bits.
    #[test]
    fn bounded_census_and_timer_stretches() {
        let _lock = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let mut t = PumpTrace::default();
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        msg.message = WM_APP + 35;
        t.retrieval(0, &msg);
        msg.message = WM_MOUSEWHEEL;
        t.retrieval(1, &msg);
        t.wheel(
            1,
            WheelDetails {
                queued: true,
                ..WheelDetails::default()
            },
        );
        t.turn(5, QS_TIMER | QS_PAINT);
        t.turn(15, QS_TIMER);
        t.turn(25, 0);
        msg.message = WM_TIMER;
        t.retrieval(30, &msg);
        msg.message = WM_MOUSEWHEEL;
        t.retrieval(101, &msg);
        t.wheel(
            101,
            WheelDetails {
                queued: true,
                ..WheelDetails::default()
            },
        );
        let line = t.finish();
        println!("{line}");
        assert!(line.contains("timer_pending_max_ms=20"));
        assert!(line.contains("gap_max_ms=71"));
        assert!(line.contains("before_wheel_ms=71"));
        let before_first = line
            .split("before_gap_census=")
            .nth(1)
            .unwrap()
            .split("wheel_ms=101")
            .next()
            .unwrap();
        assert!(!before_first.contains("id=0x20a"));
        msg.message = WM_MOUSEWHEEL;
        t.retrieval(200, &msg);
        t.wheel(
            200,
            WheelDetails {
                queued: true,
                ..WheelDetails::default()
            },
        );
        t.retrieval(600, &msg);
        let previous = t.finish();
        assert!(previous.contains("last_ms=200"));
        assert!(!previous.contains("last_ms=600"));
        t.wheel(
            600,
            WheelDetails {
                queued: true,
                ..WheelDetails::default()
            },
        );
        assert!(t.finish().contains("first_ms=600,last_ms=600"));
        t.history.clear();
        t.history_dropped = 0;
        for _ in 0..10_000 {
            msg.message = WM_MOUSEWHEEL;
            t.retrieval(101, &msg);
            t.wheel(101, WheelDetails::default());
        }
        assert_eq!(t.history.len(), 8192);
        assert_eq!(t.episode.as_ref().unwrap().wheel.len(), 16);
        assert!(t.finish().contains("history_dropped=1808"));
    }
}
