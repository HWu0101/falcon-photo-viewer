use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

const MAX_PATHS: usize = 4096;

#[derive(Default)]
struct Pending {
    wake_queued: bool,
    paths: HashSet<(PathBuf, bool)>,
    all: bool,
    failed: bool,
    live: bool,
}

#[derive(Default)]
pub(crate) struct Changes {
    pub paths: Vec<(PathBuf, bool)>,
    pub all: bool,
    pub live: bool,
}

struct Shared {
    stop: AtomicBool,
    pending: Mutex<Pending>,
    wake: Arc<dyn Fn() + Send + Sync>,
    arrivals: crate::roll_model::arrivals::Events,
}
impl Shared {
    fn update(&self, f: impl FnOnce(&mut Pending)) {
        {
            let mut p = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut p);
            if std::mem::replace(&mut p.wake_queued, true) {
                return;
            }
        }
        // Wake must enqueue a UI event, never call UI/re-enter the watcher here.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.wake)()));
    }
    fn path(&self, path: PathBuf, removes_name: bool, changes_membership: bool) {
        if changes_membership { self.arrivals.changed(path.clone()); }
        self.update(|p| {
            if p.all {
                return;
            }
            if p.paths.len() == MAX_PATHS {
                p.paths.clear();
                p.all = true;
            } else {
                p.paths.insert((path, removes_name));
            }
        });
    }
    fn all(&self) {
        self.arrivals.verify();
        self.update(|p| {
            p.paths.clear();
            p.all = true;
        });
    }
    fn failed(&self) {
        self.arrivals.verify();
        self.update(|p| {
            p.paths.clear();
            p.all = true;
            p.failed = true;
            p.live = false;
        });
    }
    fn armed(&self) {
        self.arrivals.verify(); // cover the gap between the first listing and the live subscription
        self.update(|p| {
            p.live = true;
            p.failed = false;
        });
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

pub(crate) struct Watch(Arc<Shared>);
impl Watch {
    pub fn start(root: PathBuf, wake: Arc<dyn Fn() + Send + Sync>, arrivals: crate::roll_model::arrivals::Events) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            pending: Mutex::new(Pending::default()),
            wake,
            arrivals,
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("falcon-tree-watch".into())
            .spawn(move || {
                // FFI callbacks do not panic. This also makes setup/worker panics fail closed.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    platform(&root, &worker)
                }));
                if !worker.stopped() && !matches!(result, Ok(Ok(()))) {
                    worker.failed();
                }
            })?;
        Ok(Self(shared))
    }
    pub fn drain(&self) -> Changes {
        let mut p = self.0.pending.lock().unwrap_or_else(|e| e.into_inner());
        Changes {
            paths: {
                p.wake_queued = false;
                p.paths.drain().collect()
            },
            all: std::mem::take(&mut p.all),
            live: p.live,
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
    }
}

#[cfg(windows)]
fn platform(root: &Path, out: &Shared) -> io::Result<()> {
    use std::{
        ffi::OsString,
        os::windows::ffi::{OsStrExt, OsStringExt},
    };
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{CloseHandle, ERROR_NOTIFY_ENUM_DIR, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
            Storage::FileSystem::{
                CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS,
                FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_ATTRIBUTES,
                FILE_NOTIFY_CHANGE_CREATION, FILE_NOTIFY_CHANGE_DIR_NAME,
                FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
                FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
                OPEN_EXISTING,
            },
            System::{
                Threading::{CreateEventW, ResetEvent, WaitForSingleObject},
                IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            },
        },
    };
    struct Owned(HANDLE);
    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let err = |e: windows::core::Error| io::Error::other(e.to_string());
    let wide: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    let dir = Owned(
        unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(err)?,
    );
    let event = Owned(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(err)?);
    // The kernel needs DWORD alignment; Vec<u8> does not promise it. 64 KiB is
    // also within ReadDirectoryChangesW's network-share limit.
    let mut words = vec![0u32; 16 * 1024];
    let filters = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_ATTRIBUTES
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_CREATION;
    let mut armed = false;
    loop {
        if out.stopped() {
            return Ok(());
        }
        unsafe { ResetEvent(event.0) }.map_err(err)?;
        let mut overlapped = OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        };
        let queued = unsafe {
            ReadDirectoryChangesW(
                dir.0,
                words.as_mut_ptr().cast(),
                (words.len() * 4) as u32,
                true,
                filters,
                None,
                Some(&mut overlapped),
                None,
            )
        };
        if let Err(e) = queued {
            if e.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() {
                out.all();
                continue;
            }
            return Err(err(e));
        }
        if !armed {
            armed = true;
            out.armed();
        }
        // Every path from a queued read drains completion before its OVERLAPPED
        // or buffer leaves scope. Drop never does this wait on the UI thread.
        loop {
            let wait = unsafe { WaitForSingleObject(event.0, 100) };
            if out.stopped() || (wait != WAIT_OBJECT_0 && wait != WAIT_TIMEOUT) {
                unsafe {
                    let _ = CancelIoEx(dir.0, Some(&overlapped));
                    let mut ignored = 0;
                    let _ = GetOverlappedResult(dir.0, &overlapped, &mut ignored, true);
                }
                return if out.stopped() {
                    Ok(())
                } else {
                    Err(io::Error::last_os_error())
                };
            }
            if wait == WAIT_OBJECT_0 {
                break;
            }
        }
        let mut count = 0;
        if let Err(e) = unsafe { GetOverlappedResult(dir.0, &overlapped, &mut count, false) } {
            if e.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() {
                out.all();
                continue;
            }
            return Err(err(e));
        }
        if count == 0 || count as usize > words.len() * 4 {
            out.all();
            continue;
        }
        let bytes =
            unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), count as usize) };
        let mut at = 0usize;
        loop {
            if bytes.len().saturating_sub(at) < 12 {
                out.all();
                break;
            }
            let read32 = |p| u32::from_le_bytes(bytes[p..p + 4].try_into().unwrap()) as usize;
            let next = read32(at);
            let name_bytes = read32(at + 8);
            if name_bytes % 2 != 0 || name_bytes > bytes.len() - at - 12 {
                out.all();
                break;
            }
            let name: Vec<u16> = bytes[at + 12..at + 12 + name_bytes]
                .chunks_exact(2)
                .map(|v| u16::from_le_bytes([v[0], v[1]]))
                .collect();
            let relative = PathBuf::from(OsString::from_wide(&name));
            if relative.has_root()
                || relative.components().any(|c| {
                    matches!(
                        c,
                        std::path::Component::ParentDir | std::path::Component::Prefix(_)
                    )
                })
            {
                out.all();
                break;
            }
            // Do not pair rename records: both old and new names invalidate.
            let action = read32(at + 4);
            out.path(root.join(relative), matches!(action, 2 | 4), matches!(action, 1 | 2 | 4 | 5));
            if next == 0 {
                break;
            }
            if next < 12 + name_bytes || next % 4 != 0 || next > bytes.len() - at {
                out.all();
                break;
            }
            at += next;
        }
    }
}

#[cfg(target_os = "macos")]
fn platform(root: &Path, out: &Shared) -> io::Result<()> {
    use std::{
        ffi::{c_char, c_void, CStr, CString, OsString},
        os::unix::ffi::{OsStrExt, OsStringExt},
        ptr,
    };
    type Ref = *const c_void;
    type Stream = *mut c_void;
    #[repr(C)]
    struct Context {
        version: isize,
        info: *mut c_void,
        retain: Option<unsafe extern "C" fn(Ref) -> Ref>,
        release: Option<unsafe extern "C" fn(Ref)>,
        describe: Option<unsafe extern "C" fn(Ref) -> Ref>,
    }
    type Callback =
        unsafe extern "C" fn(Ref, *mut c_void, usize, *mut c_void, *const u32, *const u64);
    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn FSEventStreamCreate(
            allocator: Ref,
            callback: Callback,
            context: *mut Context,
            paths: Ref,
            since: u64,
            latency: f64,
            flags: u32,
        ) -> Stream;
        fn FSEventStreamScheduleWithRunLoop(stream: Stream, run_loop: Ref, mode: Ref);
        fn FSEventStreamStart(stream: Stream) -> u8;
        fn FSEventStreamStop(stream: Stream);
        fn FSEventStreamInvalidate(stream: Stream);
        fn FSEventStreamRelease(stream: Stream);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithFileSystemRepresentation(allocator: Ref, path: *const c_char) -> Ref;
        fn CFArrayCreate(allocator: Ref, values: *const Ref, count: isize, callbacks: Ref) -> Ref;
        fn CFRelease(value: Ref);
        fn CFRunLoopGetCurrent() -> Ref;
        fn CFRunLoopRunInMode(mode: Ref, seconds: f64, return_after_source: u8) -> i32;
        static kCFRunLoopDefaultMode: Ref;
    }
    struct Owned(Ref);
    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe {
                CFRelease(self.0);
            }
        }
    }
    struct OwnedStream(Stream);
    impl Drop for OwnedStream {
        fn drop(&mut self) {
            unsafe {
                FSEventStreamStop(self.0);
                FSEventStreamInvalidate(self.0);
                FSEventStreamRelease(self.0);
            }
        }
    }
    struct Handler<'a> {
        out: &'a Shared,
        original: &'a Path,
        canonical: PathBuf,
    }
    unsafe extern "C" fn callback(
        _: Ref,
        info: *mut c_void,
        n: usize,
        paths: *mut c_void,
        flags: *const u32,
        _: *const u64,
    ) {
        // No unwind is allowed across this C callback boundary.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            let h = &*(info.cast::<Handler<'_>>());
            if n != 0 && (paths.is_null() || flags.is_null()) {
                h.out.failed();
                return;
            }
            let names = paths.cast::<*const c_char>();
            for i in 0..n {
                let f = *flags.add(i);
                // RootChanged or Unmount means the old subscription is unreliable.
                if f & (0x20 | 0x80) != 0 {
                    h.out.failed();
                    continue;
                }
                // MustScanSubDirs, UserDropped, KernelDropped, EventIdsWrapped.
                if f & 0x0f != 0 {
                    h.out.all();
                    continue;
                }
                let p = *names.add(i);
                if p.is_null() {
                    h.out.all();
                    continue;
                }
                // No UseCFTypes flag: eventPaths is char** owned by FSEvents.
                let path = PathBuf::from(OsString::from_vec(CStr::from_ptr(p).to_bytes().to_vec()));
                if let Ok(relative) = path.strip_prefix(&h.canonical) {
                    h.out.path(h.original.join(relative), f & (0x200 | 0x800) != 0,
                        f & (0x100 | 0x200 | 0x800 | 0x20000) != 0);
                } else {
                    h.out.all();
                }
            }
        }));
        if result.is_err() && !info.is_null() {
            let h = unsafe { &*(info.cast::<Handler<'_>>()) };
            h.out.failed();
        }
    }
    // Canonicalizing the directory fixes /var versus /private/var in callback paths.
    // This touches the tree root's metadata, never a photograph or sidecar.
    let mut handler = Handler {
        out,
        original: root,
        canonical: root.canonicalize()?,
    };
    let cpath = CString::new(handler.canonical.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "directory contains NUL"))?;
    let text = unsafe { CFStringCreateWithFileSystemRepresentation(ptr::null(), cpath.as_ptr()) };
    if text.is_null() {
        return Err(io::Error::other("cannot create watch path"));
    }
    let text = Owned(text);
    let array = unsafe { CFArrayCreate(ptr::null(), &text.0, 1, ptr::null()) };
    if array.is_null() {
        return Err(io::Error::other("cannot create watch path array"));
    }
    let array = Owned(array);
    let mut context = Context {
        version: 0,
        info: (&mut handler as *mut Handler<'_>).cast(),
        retain: None,
        release: None,
        describe: None,
    };
    // NoDefer | WatchRoot | FileEvents. Do NOT use IgnoreSelf: Falcon's own Apply
    // changes image/sidecar pixels and must produce invalidation too.
    let stream = unsafe {
        FSEventStreamCreate(
            ptr::null(),
            callback,
            &mut context,
            array.0,
            u64::MAX,
            0.05,
            0x02 | 0x04 | 0x10,
        )
    };
    if stream.is_null() {
        return Err(io::Error::other("cannot create directory stream"));
    }
    unsafe {
        FSEventStreamScheduleWithRunLoop(stream, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
    }
    let stream = OwnedStream(stream);
    if unsafe { FSEventStreamStart(stream.0) } == 0 {
        return Err(io::Error::other("cannot start directory stream"));
    }
    out.armed();
    while !out.stopped() {
        if out.pending.lock().unwrap_or_else(|e| e.into_inner()).failed {
            return Err(io::Error::other("directory stream loses its root"));
        }
        let why = unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 0) };
        if why == 1 {
            return Err(io::Error::other("directory stream has no run-loop source"));
        }
    }
    // OwnedStream drops before handler/text/array. All are owned on this worker.
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn platform(_: &Path, _: &Shared) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "directory notification unavailable",
    ))
}
