//! System mount notices and the open Library's mount inventory. The worker survives a
//! refresh of the same roll; folder numbers and photo rows belong to just one walk.
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
};

thread_local! {
    // THE PINNED FOLDERS' DRIVE NOTICE of this thread's windows (`pin_notice`): the start screen's pinned cards and the
    // Folders panel's pinned rows read it on each tick and recheck when it has moved. Raised on this thread by the
    // Windows device message (the message handler and all of its start screens share the interface thread), or from
    // any thread by the Mac's mount observer for a thread that listens (`listen_for_mounts`, `mounts_changed`). Each
    // window consumes the generation independently on its next tick.
    static PIN_NOTICE: Arc<AtomicU64> = Arc::default();
}

/// The threads whose pinned folders hear the system's mount notices (`listen_for_mounts`). A thread's entry dies
/// with the thread.
static PIN_LISTENERS: std::sync::Mutex<Vec<std::sync::Weak<AtomicU64>>> = std::sync::Mutex::new(Vec::new());

/// Native callbacks only signal. Every open Library has its own worker.
static LISTENERS: std::sync::Mutex<Vec<std::sync::Weak<mpsc::Sender<Command>>>> =
    std::sync::Mutex::new(Vec::new());

pub(crate) fn volumes_may_have_changed(removed: Vec<PathBuf>) {
    let removed: Arc<[PathBuf]> = removed.into();
    LISTENERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|listener| {
            listener
                .upgrade()
                .is_some_and(|tx| tx.send(Command::Notice(removed.clone())).is_ok())
        });
}

/// The pinned folders' drive notice of the calling thread (see `PIN_NOTICE`).
pub(crate) fn pin_notice() -> u64 {
    PIN_NOTICE.with(|n| n.load(Ordering::Acquire))
}

/// Raise the calling thread's own notice (the Windows device message is handled on the interface thread).
#[cfg(windows)]
fn raise_pin_notice_here() {
    PIN_NOTICE.with(|n| n.fetch_add(1, Ordering::Release));
}

/// From now on the calling thread's pinned folders hear the system's mount notices, from whichever thread the system
/// tells them (`mounts_changed`). Called on the interface thread, by the Mac's mount observer as it starts.
#[cfg_attr(all(not(test), not(target_os = "macos")), expect(dead_code, reason = "Only the Mac's mount observer calls it."))]
pub(crate) fn listen_for_mounts() {
    PIN_NOTICE.with(|own| {
        let mut listeners = PIN_LISTENERS.lock().unwrap_or_else(|e| e.into_inner());
        listeners.retain(|l| l.strong_count() > 0);
        if !listeners.iter().any(|l| std::ptr::eq(l.as_ptr(), Arc::as_ptr(own))) {
            listeners.push(Arc::downgrade(own));
        }
    });
}

/// A DRIVE OR CARD MOUNTED OR UNMOUNTED (the Mac's workspace observer, on whichever thread the system calls it):
/// the open Library's workers are told (`removed`: the roots the system says are gone), and the pinned folders of
/// every listening thread recheck on that thread's next tick. The counters are atomics, so the notice crosses to the
/// interface thread without a call into it.
#[cfg_attr(all(not(test), not(target_os = "macos")), expect(dead_code, reason = "Only the Mac's mount observer calls it."))]
pub(crate) fn mounts_changed(removed: Vec<PathBuf>) {
    volumes_may_have_changed(removed);
    PIN_LISTENERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|l| l.upgrade().map(|n| n.fetch_add(1, Ordering::Release)).is_some());
}

/// A test's stand-in for WM_DEVICECHANGE's volume arrival or removal (the generation only).
#[cfg(all(test, windows))]
pub(crate) fn note_volume_change_for_test() {
    raise_pin_notice_here();
}

/// Called by the existing main-window subclass for WM_DEVICECHANGE. The frame tick
/// consumes the flag outside the native message handler.
///
/// SAFETY: For arrival/removal, a nonzero data pointer must be the live broadcast header.
#[cfg(windows)]
pub(crate) unsafe fn note_device_change(event: usize, data: isize) {
    const DBT_DEVICEARRIVAL: usize = 0x8000;
    const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;
    const DBT_DEVTYP_VOLUME: u32 = 2;
    #[repr(C)]
    struct BroadcastHeader {
        size: u32,
        device_type: u32,
        reserved: u32,
    }
    if matches!(event, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) && data != 0 {
        // The OS supplies a DEV_BROADCAST_HDR at the start of the event-specific record.
        let header = unsafe { &*(data as *const BroadcastHeader) };
        if header.size as usize >= std::mem::size_of::<BroadcastHeader>()
            && header.device_type == DBT_DEVTYP_VOLUME
        {
            let mut removed = Vec::new();
            if event == DBT_DEVICEREMOVECOMPLETE && header.size >= 16 {
                // DEV_BROADCAST_VOLUME.dbcv_unitmask immediately follows its 12-byte header.
                let mask = unsafe { (data as *const u32).add(3).read_unaligned() };
                for bit in 0..26 {
                    if mask & (1 << bit) != 0 {
                        removed.push(PathBuf::from(format!(r"{}:\", char::from(b'A' + bit))));
                    }
                }
            }
            volumes_may_have_changed(removed);
            raise_pin_notice_here();
        }
    }
}

/// The walk does not follow links or cross device boundaries. Resolve the opened top and
/// each separately reported volume root on the model worker; its descendants inherit it.
#[cfg(windows)]
pub(crate) fn root_for(path: &Path) -> PathBuf {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows::{core::HSTRING, Win32::Storage::FileSystem::GetVolumePathNameW};
    let mut wide = vec![0; 32768];
    if unsafe { GetVolumePathNameW(&HSTRING::from(path.as_os_str()), &mut wide) }.is_ok() {
        if let Some(end) = wide.iter().position(|&c| c == 0) {
            return OsString::from_wide(&wide[..end]).into();
        }
    }
    // A letter or UNC share is still identifiable when it was already absent at open.
    path.ancestors().last().unwrap_or(path).to_owned()
}

#[cfg(target_os = "macos")]
pub(crate) fn root_for(path: &Path) -> PathBuf {
    use std::{
        ffi::{CStr, CString, OsStr},
        os::unix::ffi::OsStrExt,
    };
    if let Ok(name) = CString::new(path.as_os_str().as_bytes()) {
        let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
        if unsafe { libc::statfs(name.as_ptr(), info.as_mut_ptr()) } == 0 {
            let info = unsafe { info.assume_init() };
            let mount = unsafe { CStr::from_ptr(info.f_mntonname.as_ptr()) };
            return PathBuf::from(OsStr::from_bytes(mount.to_bytes()));
        }
    }
    if let Ok(relative) = path.strip_prefix("/Volumes") {
        if let Some(name) = relative.components().next() {
            return Path::new("/Volumes").join(name);
        }
    }
    PathBuf::from("/")
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn root_for(path: &Path) -> PathBuf {
    path.ancestors().last().unwrap_or(path).to_owned()
}

/// Only the remembered mount point is probed. An empty directory left behind after an
/// unmount belongs to its parent's volume and must not release the held requests.
pub(crate) fn probe(root: &Path) -> Option<std::ffi::OsString> {
    if !std::fs::metadata(root).is_ok_and(|m| m.is_dir()) || root_for(root) != root {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        use windows::{
            core::HSTRING, Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW,
        };
        let mut name = [0; 64];
        if unsafe { GetVolumeNameForVolumeMountPointW(&HSTRING::from(root.as_os_str()), &mut name) }
            .is_ok()
        {
            let end = name.iter().position(|&c| c == 0)?;
            return Some(std::ffi::OsString::from_wide(&name[..end]));
        }
    }
    #[cfg(target_os = "macos")]
    {
        use objc2::{rc::Retained, runtime::AnyObject};
        use objc2_foundation::{NSString, NSURLVolumeUUIDStringKey, NSURL};
        let uuid = objc2::rc::autoreleasepool(|_| unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&root.to_string_lossy()));
            let mut value: Option<Retained<AnyObject>> = None;
            url.getResourceValue_forKey_error(&mut value, NSURLVolumeUUIDStringKey)
                .ok()?;
            // NSURLVolumeUUIDStringKey has an NSString value.
            let value: Retained<NSString> = Retained::cast(value?);
            Some(value.to_string())
        });
        if let Some(uuid) = uuid {
            return Some(uuid.into());
        }
    }
    // Shares and filesystems without volume identifiers are identified by their mount path.
    Some(root.as_os_str().to_owned())
}

#[cfg(target_os = "macos")]
pub(crate) fn observe_workspace() {
    use objc2::{
        declare::ClassBuilder,
        rc::Retained,
        runtime::{AnyClass, AnyObject, NSObject, Sel},
        ClassType,
    };
    use objc2_app_kit::{
        NSWorkspace, NSWorkspaceDidMountNotification, NSWorkspaceDidUnmountNotification,
    };
    thread_local! {
        static OBSERVER: std::cell::RefCell<Option<Retained<AnyObject>>> = const { std::cell::RefCell::new(None) };
    }
    extern "C" fn changed(_: *mut AnyObject, _: Sel, note: *mut AnyObject) {
        use std::{
            ffi::{CStr, OsStr},
            os::unix::ffi::OsStrExt,
        };
        // Keep the explicit unmount even if a loose cable reconnects before the worker probes.
        let root = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            let name: *mut AnyObject = objc2::msg_send![note, name];
            let gone: objc2::runtime::Bool =
                objc2::msg_send![name, isEqualToString: NSWorkspaceDidUnmountNotification];
            if !gone.as_bool() {
                return None;
            }
            let info: *mut AnyObject = objc2::msg_send![note, userInfo];
            if info.is_null() {
                return None;
            }
            let url: *mut AnyObject =
                objc2::msg_send![info, objectForKey: objc2_app_kit::NSWorkspaceVolumeURLKey];
            if url.is_null() {
                return None;
            }
            let path: *const std::ffi::c_char = objc2::msg_send![url, fileSystemRepresentation];
            (!path.is_null())
                .then(|| PathBuf::from(OsStr::from_bytes(CStr::from_ptr(path).to_bytes())))
        }))
        .ok()
        .flatten();
        mounts_changed(root.into_iter().collect());
    }
    // This is the interface thread (`main` calls it beside the start screen's making): its pinned folders listen.
    listen_for_mounts();
    OBSERVER.with(|slot| {
        if slot.borrow().is_some() { return; }
        let class = AnyClass::get("FalconVolumeObserver").or_else(|| {
            let mut class = ClassBuilder::new("FalconVolumeObserver", NSObject::class())?;
            unsafe { class.add_method(objc2::sel!(falconVolumeChanged:),
                changed as extern "C" fn(*mut AnyObject, Sel, *mut AnyObject)); }
            Some(class.register())
        });
        let Some(class) = class else { return };
        unsafe {
            let workspace = NSWorkspace::sharedWorkspace();
            let center: Retained<AnyObject> = objc2::msg_send_id![&*workspace, notificationCenter];
            let observer: Retained<AnyObject> = objc2::msg_send_id![class, new];
            for name in [NSWorkspaceDidMountNotification, NSWorkspaceDidUnmountNotification] {
                let _: () = objc2::msg_send![&*center, addObserver: &*observer,
                    selector: objc2::sel!(falconVolumeChanged:), name: name, object: std::ptr::null_mut::<AnyObject>()];
            }
            *slot.borrow_mut() = Some(observer);
        }
    });
}

type Locate = Arc<dyn Fn(&Path, Option<&Path>) -> PathBuf + Send + Sync>;
type Probe = Arc<dyn Fn(&Path) -> Option<OsString> + Send + Sync>;

struct Mount {
    id: Option<OsString>,
    present: bool,
    // Keep the opened spelling too, for aliases outside the physical mount path.
    anchors: Vec<PathBuf>,
}

#[derive(Default)]
pub(crate) struct FolderAvailability {
    /// A root can have no current folder numbers after its photos have left.
    pub(crate) unavailable: BTreeMap<PathBuf, Vec<u32>>,
    departed: Vec<PathBuf>,
    returned: Vec<PathBuf>,
    excluded: Vec<PathBuf>,
}

#[derive(Default)]
struct Inventory {
    mounts: BTreeMap<PathBuf, Mount>,
    folders: HashMap<u32, PathBuf>,
}

impl Inventory {
    fn observe(
        &mut self,
        ix: u32,
        path: &Path,
        parent: Option<u32>,
        locate: &Locate,
        probe: &Probe,
    ) {
        let inherited = parent
            .and_then(|p| self.folders.get(&p))
            .map(PathBuf::as_path);
        let remembered = self
            .mounts
            .iter()
            .find(|(_, m)| m.anchors.iter().any(|p| p == path));
        let root = remembered
            .map(|(r, _)| r.clone())
            .unwrap_or_else(|| locate(path, inherited));
        let boundary = inherited != Some(root.as_path());
        let mount = self.mounts.entry(root.clone()).or_insert_with_key(|r| {
            let id = probe(r);
            Mount {
                present: id.is_some(),
                id,
                anchors: Vec::new(),
            }
        });
        if boundary && !mount.anchors.iter().any(|p| p == path) {
            mount.anchors.push(path.to_owned());
        }
        self.folders.insert(ix, root);
    }

    fn report(&self) -> FolderAvailability {
        let mut result = FolderAvailability::default();
        for (root, mount) in &self.mounts {
            if !mount.present {
                result.unavailable.insert(root.clone(), Vec::new());
                result.excluded.push(root.clone());
                result.excluded.extend(
                    mount
                        .anchors
                        .iter()
                        .filter(|p| !p.starts_with(root))
                        .cloned(),
                );
            }
        }
        for (&ix, root) in &self.folders {
            if let Some(members) = result.unavailable.get_mut(root) {
                members.push(ix);
            }
        }
        for members in result.unavailable.values_mut() {
            members.sort_unstable();
        }
        result
    }

    fn check(&mut self, removed: &[PathBuf], probe: &Probe) -> FolderAvailability {
        let mut departed = Vec::new();
        let mut returned = Vec::new();
        for (root, mount) in &mut self.mounts {
            if mount.present && removed.contains(root) {
                mount.present = false;
                departed.push(root.clone());
            }
            let present =
                probe(root).is_some_and(|id| mount.id.get_or_insert_with(|| id.clone()) == &id);
            if present != mount.present {
                if present {
                    returned.push(root.clone());
                } else {
                    departed.push(root.clone());
                }
                mount.present = present;
            }
        }
        FolderAvailability {
            departed,
            returned,
            ..self.report()
        }
    }
}

enum Command {
    Walk,
    Folder(u32, Option<u32>, Arc<PathBuf>),
    Listed,
    Check,
    Notice(Arc<[PathBuf]>),
}

#[derive(Clone)]
pub(crate) struct FolderFeed(Arc<mpsc::Sender<Command>>);
impl FolderFeed {
    pub(crate) fn folder(&self, ix: u32, parent: Option<u32>, path: Arc<PathBuf>) {
        let _ = self.0.send(Command::Folder(ix, parent, path));
    }
    pub(crate) fn listed(&self) {
        let _ = self.0.send(Command::Listed);
    }
}

pub(crate) struct Monitor {
    pub(crate) top: PathBuf,
    feed: FolderFeed,
    reports: mpsc::Receiver<FolderAvailability>,
    latest: Option<FolderAvailability>,
}

impl Monitor {
    pub(crate) fn new(root: &Path) -> io::Result<Self> {
        let monitor = Self::with(
            root,
            Arc::new(|p, parent| parent.map(Path::to_owned).unwrap_or_else(|| root_for(p))),
            Arc::new(probe),
        )?;
        let mut listeners = LISTENERS.lock().unwrap_or_else(|e| e.into_inner());
        listeners.retain(|s| s.strong_count() > 0);
        listeners.push(Arc::downgrade(&monitor.feed.0));
        monitor.request_check();
        Ok(monitor)
    }

    pub(crate) fn with(root: &Path, locate: Locate, probe: Probe) -> io::Result<Self> {
        let (send, commands) = mpsc::channel();
        let (report, reports) = mpsc::channel();
        let top = root.to_owned();
        std::thread::Builder::new()
            .name("falcon-roll-volumes".into())
            .spawn(move || {
                let mut inventory = Inventory::default();
                inventory.observe(0, &top, None, &locate, &probe);
                for command in commands {
                    let reply = match command {
                        Command::Walk => {
                            inventory.folders.clear();
                            continue;
                        }
                        Command::Folder(ix, parent, path) => {
                            inventory.observe(ix, &path, parent, &locate, &probe);
                            continue;
                        }
                        Command::Listed => inventory.report(),
                        Command::Check => inventory.check(&[], &probe),
                        Command::Notice(removed) => inventory.check(&removed, &probe),
                    };
                    if report.send(reply).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            top: root.to_owned(),
            feed: FolderFeed(Arc::new(send)),
            reports,
            latest: None,
        })
    }

    pub(crate) fn begin_walk(&self) -> FolderFeed {
        let _ = self.feed.0.send(Command::Walk);
        self.feed.clone()
    }

    pub(crate) fn excluded(&self) -> &[PathBuf] {
        self.latest.as_ref().map_or(&[], |r| r.excluded.as_slice())
    }

    pub(crate) fn top_excluded(&self) -> bool {
        self.excluded().iter().any(|root| self.top.starts_with(root))
    }

    pub(crate) fn availability(&self) -> Option<&FolderAvailability> {
        self.latest.as_ref()
    }

    pub(crate) fn request_check(&self) {
        let _ = self.feed.0.send(Command::Check);
    }

    #[cfg(test)]
    pub(crate) fn notify_removed(&self, root: PathBuf) {
        self.feed.0.send(Command::Notice(vec![root].into())).unwrap();
    }

    pub(crate) fn tick(&mut self, mut departure: impl FnMut(PathBuf)) -> bool {
        let mut refresh = false;
        for mut answer in self.reports.try_iter() {
            refresh |= !answer.departed.is_empty() || !answer.returned.is_empty();
            for root in answer.departed.drain(..) {
                departure(root);
            }
            self.latest = Some(answer);
        }
        refresh
    }
}

/// A fresh walk uses the same file-operation removal path. An empty mount directory
/// or another card at that path cannot introduce photos belonging to the wrong volume.
pub(crate) struct AvailableLister<L> {
    pub(crate) inner: Arc<L>,
    pub(crate) excluded: Vec<PathBuf>,
}
impl<L> AvailableLister<L> {
    fn available(&self, p: &Path) -> bool {
        !self.excluded.iter().any(|root| p.starts_with(root))
    }
}
impl<L: falcon_decode::walk::Lister> falcon_decode::walk::Lister for AvailableLister<L> {
    fn root(&self, p: &Path) -> falcon_decode::walk::RootFacts {
        if self.available(p) {
            self.inner.root(p)
        } else {
            Default::default()
        }
    }
    fn list(
        &self,
        p: &Path,
        markers: &[&str],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<falcon_decode::WalkListing> {
        if !self.available(p) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let mut listing = self.inner.list(p, markers, cancel)?;
        if !self.excluded.is_empty() {
            listing
                .subdirs
                .retain(|sub| self.available(&p.join(&sub.name)));
        }
        Ok(listing)
    }
    // The new-photo check lists and stamps folders through these two. The trait's defaults answer
    // "unsupported" and "no stamp", so a wrapper that leaves them out silently finds nothing.
    fn entries(
        &self,
        p: &Path,
        markers: &[&str],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<falcon_decode::WalkListing> {
        if !self.available(p) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let mut listing = self.inner.entries(p, markers, cancel)?;
        if !self.excluded.is_empty() {
            listing
                .subdirs
                .retain(|sub| self.available(&p.join(&sub.name)));
        }
        Ok(listing)
    }
    fn stamp(&self, p: &Path) -> io::Result<Option<std::time::SystemTime>> {
        if !self.available(p) {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.inner.stamp(p)
    }
    fn entry(
        &self,
        p: &Path,
        name: &std::ffi::OsStr,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> io::Result<Option<falcon_decode::SubDir>> {
        if self.available(&p.join(name)) {
            self.inner.entry(p, name, cancel)
        } else {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The shipped roll lists through this wrapper: the folder check for new photos must reach the disk.
    #[test]
    fn the_available_lister_passes_on_the_new_photo_checks_two_calls() {
        use falcon_decode::walk::{DiskLister, Lister};
        let dir = std::env::temp_dir().join(format!("falcon-available-lister-{}", std::process::id()));
        let gone = dir.join("gone");
        std::fs::create_dir_all(dir.join("kept")).unwrap();
        std::fs::create_dir_all(&gone).unwrap();
        let lister = AvailableLister { inner: Arc::new(DiskLister), excluded: vec![gone.clone()] };
        let never = || false;
        let listing = lister.entries(&dir, &[], &never).unwrap_or_else(|e| panic!("the wrapper refused a folder listing by entries: {e}"));
        let names: Vec<_> = listing.subdirs.iter().map(|sub| sub.name.clone()).collect();
        assert_eq!(names, [std::ffi::OsString::from("kept")], "the excluded folder is listed, or the kept one is not");
        assert!(lister.stamp(&dir).expect("the wrapper refused a folder's stamp").is_some(), "no stamp reached the disk");
        assert_eq!(lister.entries(&gone, &[], &never).err().map(|e| e.kind()), Some(io::ErrorKind::NotFound));
        assert_eq!(lister.stamp(&gone).err().map(|e| e.kind()), Some(io::ErrorKind::NotFound));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn pin_generation_belongs_to_the_window_event_thread() {
        let before = pin_notice();
        std::thread::spawn(|| {
            let before = pin_notice();
            let volume = [20u32, 2, 0, 1, 0];
            unsafe { note_device_change(0x8000, volume.as_ptr() as isize) };
            assert_ne!(pin_notice(), before);
        }).join().unwrap();
        assert_eq!(pin_notice(), before, "a broadcast on another test thread reached this start screen");
    }

    #[test]
    fn volume_change_query_reports_every_folder_on_the_gone_volume() {
        let mut inventory = Inventory::default();
        let locate: Locate = Arc::new(|p, parent| parent.unwrap_or(p).to_owned());
        let all: Probe = Arc::new(|p| (p != Path::new("absent")).then(|| p.as_os_str().to_owned()));
        for (ix, parent, path) in [
            (0, None, "fixed"),
            (1, None, "card"),
            (2, Some(1), "card/child"),
            (3, None, "absent"),
        ] {
            inventory.observe(ix, Path::new(path), parent, &locate, &all);
        }
        let first = inventory.check(&[], &all);
        assert!(first.departed.is_empty());
        assert_eq!(first.unavailable[Path::new("absent")], [3]);
        let bounce = inventory.check(&[PathBuf::from("card")], &all);
        assert_eq!(bounce.departed, [PathBuf::from("card")]);
        assert_eq!(bounce.returned, [PathBuf::from("card")]);
        let gone: Probe = Arc::new(|p| (p == Path::new("fixed")).then(|| p.as_os_str().to_owned()));
        let lost = inventory.check(&[], &gone);
        assert_eq!(lost.departed, [PathBuf::from("card")]);
        assert_eq!(lost.unavailable[Path::new("card")], [1, 2]);
        inventory.folders.clear();
        assert!(inventory.check(&[], &gone).departed.is_empty());
        let wrong: Probe = Arc::new(|p| {
            (p == Path::new("card"))
                .then(|| "another card".into())
                .or_else(|| (p == Path::new("fixed")).then(|| p.as_os_str().to_owned()))
        });
        assert!(inventory.check(&[], &wrong).returned.is_empty());
        assert_eq!(inventory.check(&[], &all).returned, [PathBuf::from("card")]);
        assert!(inventory.check(&[], &all).returned.is_empty());
        assert_eq!(
            inventory.check(&[], &gone).departed,
            [PathBuf::from("card")]
        );
    }
}
