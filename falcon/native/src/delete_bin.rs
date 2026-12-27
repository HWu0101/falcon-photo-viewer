//! Deleting photos: the drive's kind and whether a delete asks first, the delete route (to the Recycle Bin or Trash,
//! or for good), recycling and recovering files, the Mac restore, and the delete and move records undo keeps
//! (`FileHistory`). Also the same-key rating clear (`same_key_clear_target`).
use super::*;

// ── Delete round, Stage B: at once, cards and sticks (R21 to R26). The owner's rule: if it can come back,
// don't stop me; if it can't, tell me before, not after. So a fixed disk goes at once, because the photo
// goes to its bin and Ctrl+Z brings it back. Anything else gets Falcon's dialog, which says what will
// happen, and Falcon then deletes the files itself so that's what does happen, whatever Windows would have
// done with the bin call. The drive's answer is kept with the folder's list and read again at each reread
// (`ScanDone::delete_asks`). It's never saved, because drive letters get reused. ──

/// What `GetDriveTypeW` says for a fixed disk. A local copy, because `DRIVE_FIXED` lives in a module of
/// the `windows` crate this build doesn't enable.
#[cfg(any(windows, test))]
const DRIVE_FIXED: u32 = 3;

/// Whether this build has a for-good route. The Mac doesn't: a card there has a Trash, and the OS answers
/// per file (R26, owner chose A). Compile-checked only.
pub(crate) const HAS_FOR_GOOD_ROUTE: bool = !cfg!(target_os = "macos");

/// The drive's root as `GetDriveTypeW` wants it, trailing backslash included. `None` for anything that
/// isn't a drive letter: UNC, `\\?\UNC\`, a device path, a relative or an empty path. Those ask.
#[cfg(windows)]
pub(crate) fn drive_root(dir: &Path) -> Option<String> {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(prefix)) = dir.components().next() else { return None };
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(format!("{}:\\", letter as char)),
        _ => None,
    }
}

/// R21: `GetDriveTypeW` alone. The owner's own reason is what matters to the person, "as I recall sd cards
/// have no bin": can the photo come back? Exactly a fixed disk goes at once. That's internal drives and
/// portable SSDs and hard disks, and also a CFexpress card or a fast stick that reports as a disk, which do
/// have a bin. Every other answer asks, as does every other kind of path, with no call made. The probe
/// only asks about the drive's root, never a photo, so it can't touch a cloud file.
#[cfg(windows)]
pub(crate) fn delete_asks_with(dir: &Path, drive_type: impl Fn(&str) -> u32) -> bool {
    drive_root(dir).is_none_or(|root| drive_type(&root) != DRIVE_FIXED)
}

#[cfg(windows)]
fn drive_type_of(root: &str) -> u32 {
    unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&windows::core::HSTRING::from(root)) }
}

/// Does a delete in this folder ask first? On the scan's thread, with the listing.
#[cfg(windows)]
pub(crate) fn delete_asks(dir: &Path) -> bool {
    delete_asks_with(dir, drive_type_of)
}

/// R26 (owner chose A): at once on any local volume, by `NSURLVolumeIsLocalKey`, since a Mac card appears
/// to have a Trash. A network volume keeps the dialog, and any error asks. Apple's removable key isn't read,
/// because it's a poor test of anything to do with a Trash. Compile-checked only.
#[cfg(target_os = "macos")]
pub(crate) fn delete_asks(dir: &Path) -> bool {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2_foundation::{NSString, NSURLVolumeIsLocalKey, NSURL};
    objc2::rc::autoreleasepool(|_| unsafe {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&dir.to_string_lossy()));
        let mut value: Option<Retained<AnyObject>> = None;
        if url.getResourceValue_forKey_error(&mut value, NSURLVolumeIsLocalKey).is_err() {
            return true;
        }
        value.is_none_or(|local| {
            let local: Bool = objc2::msg_send![&*local, boolValue];
            !local.as_bool()
        })
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn delete_asks(_dir: &Path) -> bool {
    true
}

/// [`delete_asks`] for a folder being opened, with its one log line: the letter and the type only, since a
/// folder's name is private. Enough to read any later report about a card that went at once.
pub(crate) fn delete_asks_at_open(dir: &Path) -> bool {
    #[cfg(windows)]
    {
        let asks = delete_asks_with(dir, |root| {
            let kind = drive_type_of(root);
            log_event(&format!("delete: this folder is on {root}, drive type {kind}"));
            kind
        });
        if drive_root(dir).is_none() {
            log_event("delete: this folder has no drive letter, so a delete asks");
        }
        asks
    }
    #[cfg(not(windows))]
    {
        let asks = delete_asks(dir);
        log_event(&format!("delete: this folder's volume asks first: {asks}"));
        asks
    }
}

// ── The Library, stage 2: a drive's kind (`volume_kind`, asked by `SessionDrive::scheduler`). The kind
// chooses only the ORDER of the drive's requests that share a class and a priority (`read_scheduler`'s
// `submit_priority` sorts by class, then priority, then by this): folder and name order on a spinning disk, a
// USB disk or a card, the order asked on any other (`read_scheduler::seeks`). It does not change how many files are read
// at once: no drive has a limit of its own, the processor's width and the speed setting decide on every
// drive (`read_scheduler::cpu_width`). It is asked once per chosen folder, on a worker thread, and never saved (drive letters are reused, as `delete_asks` says). A cloud
// folder is not a kind of drive: it is a local drive with some files online-only, which the cloud gates
// handle. ──

/// A drive's kind, for the Library's reads.
pub(crate) mod volume {
    use std::path::Path;
    #[cfg(any(windows, test))]
    use super::DRIVE_FIXED;
    #[cfg(windows)]
    use super::{drive_root, drive_type_of};

    /// What a drive is, for the order of reading it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(crate) enum VolumeKind {
        InternalSsd,
        #[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "read only on Windows; the tests build it on every host"))]
        SpinningDisk,
        /// A disk on USB (on a Mac, any external disk: USB and Thunderbolt give the same answers here).
        UsbDisk,
        /// An SD card, a memory stick, a USB stick: removable media.
        CardOrStick,
        NetworkShare,
        /// The system refused an answer that decides it, or gave one nobody documented. Never a guess.
        Unknown,
    }

    /// What Windows said about a folder's drive. `None` where the call failed or was not made.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[cfg(any(windows, test))]
    pub(crate) struct WinVolumeAnswers {
        /// The path is a network path with no drive letter (`\\server\share`).
        pub(crate) unc: bool,
        /// `GetDriveTypeW` of the drive's root.
        pub(crate) drive_type: Option<u32>,
        /// `STORAGE_DEVICE_DESCRIPTOR.BusType` (`IOCTL_STORAGE_QUERY_PROPERTY`, `StorageDeviceProperty`).
        pub(crate) bus: Option<i32>,
        /// `DEVICE_SEEK_PENALTY_DESCRIPTOR.IncursSeekPenalty` (`StorageDeviceSeekPenaltyProperty`).
        pub(crate) seek_penalty: Option<bool>,
    }

    /// What macOS said about a folder's volume: `NSURLVolumeIsLocalKey`, `NSURLVolumeIsInternalKey`,
    /// `NSURLVolumeIsRemovableKey`. `None` where the key could not be read.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[cfg(any(target_os = "macos", test))]
    pub(crate) struct MacVolumeAnswers {
        pub(crate) local: Option<bool>,
        pub(crate) internal: Option<bool>,
        pub(crate) removable: Option<bool>,
    }

    // `GetDriveTypeW` answers (Microsoft, "GetDriveTypeW function (fileapi.h)").
    #[cfg(any(windows, test))]
    const DRIVE_REMOVABLE: u32 = 2;
    #[cfg(any(windows, test))]
    const DRIVE_REMOTE: u32 = 4;
    // `STORAGE_BUS_TYPE` values, as the `windows` crate 0.62 generates them from Microsoft's Win32 metadata
    // (`Win32::Storage::FileSystem::BusType*`): local copies, so the pure core below compiles on every system.
    #[cfg(any(windows, test))]
    const BUS_USB: i32 = 7;
    #[cfg(any(windows, test))]
    const BUS_ISCSI: i32 = 9;
    #[cfg(any(windows, test))]
    const BUS_SD: i32 = 12;
    #[cfg(any(windows, test))]
    const BUS_MMC: i32 = 13;

    /// The drive's kind from Windows' answers. Pure, so every row runs on every host.
    ///
    /// - A network path, or `DRIVE_REMOTE`: a share. iSCSI is a disk reached over the network: a share's pace.
    /// - `DRIVE_REMOVABLE`: a card or a stick.
    /// - `DRIVE_FIXED`: by the bus. USB is a USB disk (a portable SSD or hard disk reports as fixed, which is
    ///   why `delete_asks` treats it as fixed); SD and MMC are cards that report as fixed; any other bus is
    ///   an internal drive, an SSD or a spinning disk by its seek penalty.
    /// - Anything else, or a refused call that decides it: unknown.
    #[cfg(any(windows, test))]
    pub(crate) fn volume_kind_from_windows(a: &WinVolumeAnswers) -> VolumeKind {
        if a.unc {
            return VolumeKind::NetworkShare;
        }
        match a.drive_type {
            Some(DRIVE_REMOTE) => VolumeKind::NetworkShare,
            Some(DRIVE_REMOVABLE) => VolumeKind::CardOrStick,
            Some(DRIVE_FIXED) => match a.bus {
                Some(BUS_USB) => VolumeKind::UsbDisk,
                Some(BUS_SD | BUS_MMC) => VolumeKind::CardOrStick,
                Some(BUS_ISCSI) => VolumeKind::NetworkShare,
                Some(_) => match a.seek_penalty {
                    Some(true) => VolumeKind::SpinningDisk,
                    Some(false) => VolumeKind::InternalSsd,
                    None => VolumeKind::Unknown,
                },
                None => VolumeKind::Unknown,
            },
            _ => VolumeKind::Unknown,
        }
    }

    /// The volume's kind from macOS's answers. Pure, so every row runs on every host. A local volume whose
    /// media can be removed is a card, whether macOS calls it internal or not: a MacBook's built-in card
    /// slot answers internal and removable (Apple, `volumeIsInternal`: on an internal bus; `volumeIsRemovable`:
    /// the media can be removed). Any other internal volume is an SSD only on Apple silicon (`apple_silicon`),
    /// whose Macs have no internal spinning disk; on an Intel Mac it is unknown, since these keys cannot tell
    /// an SSD from a hard disk.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn volume_kind_from_mac(a: &MacVolumeAnswers, apple_silicon: bool) -> VolumeKind {
        match (a.local, a.internal, a.removable) {
            (Some(false), _, _) => VolumeKind::NetworkShare,
            (Some(true), _, Some(true)) => VolumeKind::CardOrStick,
            (Some(true), Some(true), _) if apple_silicon => VolumeKind::InternalSsd,
            (Some(true), Some(false), Some(false)) => VolumeKind::UsbDisk,
            _ => VolumeKind::Unknown,
        }
    }

    /// Windows' answers for the drive `dir` is on. The device is opened with no access rights, which is all
    /// `IOCTL_STORAGE_QUERY_PROPERTY` needs (its code is `FILE_ANY_ACCESS`: `CTL_CODE(IOCTL_STORAGE_BASE,
    /// 0x500, METHOD_BUFFERED, FILE_ANY_ACCESS)` = 0x2D1400, the `windows` crate's value); nothing on the
    /// drive is opened, so no cloud file can be touched.
    #[cfg(windows)]
    pub(crate) fn windows_volume_answers(dir: &Path) -> WinVolumeAnswers {
    use std::path::{Component, Prefix};
        if let Some(Component::Prefix(prefix)) = dir.components().next() {
            if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)) {
                return WinVolumeAnswers { unc: true, ..WinVolumeAnswers::default() };
            }
        }
        let Some(root) = drive_root(dir) else { return WinVolumeAnswers::default() };
        let drive_type = drive_type_of(&root);
        let mut answers = WinVolumeAnswers { drive_type: Some(drive_type), ..WinVolumeAnswers::default() };
        if drive_type != DRIVE_FIXED {
            return answers;
        }
        let device = format!(r"\\.\{}", root.trim_end_matches('\\'));
        let Ok(handle) = ({
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ | FILE_SHARE_WRITE: the volume stays open to everyone else.
            std::fs::OpenOptions::new().access_mode(0).share_mode(0x1 | 0x2).open(&device)
        }) else {
            return answers;
        };
        answers.bus = storage_query::<windows::Win32::System::Ioctl::STORAGE_DEVICE_DESCRIPTOR>(
            &handle,
            windows::Win32::System::Ioctl::StorageDeviceProperty,
        )
        .map(|d| d.BusType.0);
        answers.seek_penalty = storage_query::<windows::Win32::System::Ioctl::DEVICE_SEEK_PENALTY_DESCRIPTOR>(
            &handle,
            windows::Win32::System::Ioctl::StorageDeviceSeekPenaltyProperty,
        )
        .map(|d| d.IncursSeekPenalty);
        answers
    }

    /// One `IOCTL_STORAGE_QUERY_PROPERTY` standard query; `None` when the driver refuses it or returns less
    /// than the descriptor's fixed part.
    #[cfg(windows)]
    fn storage_query<T: Copy>(device: &std::fs::File, property: windows::Win32::System::Ioctl::STORAGE_PROPERTY_ID) -> Option<T> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::Ioctl::{PropertyStandardQuery, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY};
        let query = STORAGE_PROPERTY_QUERY { PropertyId: property, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
        // A descriptor may run past its fixed part (the device descriptor's strings follow it), so the
        // driver gets room for all of it and the fixed part is read from the start.
        let mut buffer = [0u64; 128];
        let mut returned = 0u32;
        // SAFETY: the buffers are this frame's own, sized as passed; the handle is the open file's.
        let done = unsafe {
            windows::Win32::System::IO::DeviceIoControl(
                windows::Win32::Foundation::HANDLE(device.as_raw_handle()),
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some(std::ptr::from_ref(&query).cast()),
                std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                Some(buffer.as_mut_ptr().cast()),
                std::mem::size_of_val(&buffer) as u32,
                Some(&mut returned),
                None,
            )
        };
        if done.is_err() || (returned as usize) < std::mem::size_of::<T>() {
            return None;
        }
        // SAFETY: at least `size_of::<T>()` bytes were written at the buffer's start; `T` is a plain C struct.
        Some(unsafe { std::ptr::read_unaligned(buffer.as_ptr().cast::<T>()) })
    }

    /// macOS's answers for the volume `dir` is on. Compile-checked only.
    #[cfg(target_os = "macos")]
    pub(crate) fn mac_volume_answers(dir: &Path) -> MacVolumeAnswers {
    use objc2_foundation::{NSURLVolumeIsInternalKey, NSURLVolumeIsLocalKey, NSURLVolumeIsRemovableKey};
        // SAFETY: the keys are Foundation's own constants.
        let [local, internal, removable] =
            unsafe { mac_volume_flags(dir, [NSURLVolumeIsLocalKey, NSURLVolumeIsInternalKey, NSURLVolumeIsRemovableKey]) };
        MacVolumeAnswers { local, internal, removable }
    }

    /// The yes-or-no answers of the volume `path` is on, one per resource key; `None` where a key could not
    /// be read.
    /// Compile-checked only.
    #[cfg(target_os = "macos")]
    fn mac_volume_flags<const N: usize>(
        path: &Path,
        keys: [&objc2_foundation::NSURLResourceKey; N],
    ) -> [Option<bool>; N] {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2_foundation::{NSString, NSURL};
        objc2::rc::autoreleasepool(|_| unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            keys.map(|key| {
                let mut value: Option<Retained<AnyObject>> = None;
                url.getResourceValue_forKey_error(&mut value, key).ok()?;
                value.map(|v| {
                    let b: Bool = objc2::msg_send![&*v, boolValue];
                    b.as_bool()
                })
            })
        })
    }

    /// The kind of the drive the chosen folder is on. On the caller's worker thread; never saved.
    pub(crate) fn volume_kind(dir: &Path) -> VolumeKind {
        #[cfg(windows)]
        {
            volume_kind_from_windows(&windows_volume_answers(dir))
        }
        #[cfg(target_os = "macos")]
        {
            volume_kind_from_mac(&mac_volume_answers(dir), cfg!(target_arch = "aarch64"))
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = dir;
            VolumeKind::Unknown
        }
    }

    #[cfg(test)]
    mod volume_kind_tests {
    use super::*;

        /// Step 5 (D6): **each kind from injected answers; an answer the system refuses is Unknown, never a
        /// guess.**
        ///
        /// FALSIFIER: treat a refused seek-penalty answer as an SSD (`None => InternalSsd`), drop the USB bus
        /// arm (a portable disk reads as internal), or call every local Mac volume an SSD (the Intel row reds).
        #[test]
        fn each_kind_from_its_answers_and_a_refusal_is_unknown() {
            let w = |drive_type: Option<u32>, bus: Option<i32>, seek: Option<bool>| {
                volume_kind_from_windows(&WinVolumeAnswers { unc: false, drive_type, bus, seek_penalty: seek })
            };
            assert_eq!(volume_kind_from_windows(&WinVolumeAnswers { unc: true, ..WinVolumeAnswers::default() }), VolumeKind::NetworkShare);
            assert_eq!(w(Some(4), None, None), VolumeKind::NetworkShare, "a mapped letter");
            assert_eq!(w(Some(2), None, None), VolumeKind::CardOrStick, "removable");
            assert_eq!(w(Some(3), Some(17), Some(false)), VolumeKind::InternalSsd, "NVMe, no seek penalty");
            assert_eq!(w(Some(3), Some(11), Some(false)), VolumeKind::InternalSsd, "SATA SSD");
            assert_eq!(w(Some(3), Some(11), Some(true)), VolumeKind::SpinningDisk, "SATA hard disk");
            assert_eq!(w(Some(3), Some(7), Some(false)), VolumeKind::UsbDisk, "a portable SSD");
            assert_eq!(w(Some(3), Some(7), Some(true)), VolumeKind::UsbDisk, "a portable hard disk");
            assert_eq!(w(Some(3), Some(12), None), VolumeKind::CardOrStick, "an SD card that reports as fixed");
            assert_eq!(w(Some(3), Some(13), None), VolumeKind::CardOrStick, "MMC");
            assert_eq!(w(Some(3), Some(9), None), VolumeKind::NetworkShare, "iSCSI");
            // Refused or undocumented: unknown.
            assert_eq!(w(Some(3), None, Some(false)), VolumeKind::Unknown, "the bus refused: it might be USB");
            assert_eq!(w(Some(3), Some(11), None), VolumeKind::Unknown, "the seek penalty refused");
            for t in [None, Some(0), Some(1), Some(5), Some(6), Some(77)] {
                assert_eq!(w(t, Some(11), Some(false)), VolumeKind::Unknown, "drive type {t:?}");
            }

            let m = |local, internal, removable, silicon| volume_kind_from_mac(&MacVolumeAnswers { local, internal, removable }, silicon);
            assert_eq!(m(Some(false), None, None, true), VolumeKind::NetworkShare);
            assert_eq!(m(Some(true), Some(true), Some(false), true), VolumeKind::InternalSsd, "Apple silicon");
            assert_eq!(m(Some(true), Some(true), Some(false), false), VolumeKind::Unknown, "an Intel Mac's internal disk");
            assert_eq!(m(Some(true), Some(false), Some(true), true), VolumeKind::CardOrStick);
            assert_eq!(m(Some(true), Some(false), Some(false), true), VolumeKind::UsbDisk);
            assert_eq!(m(None, Some(true), Some(false), true), VolumeKind::Unknown, "local refused");
            assert_eq!(m(Some(true), None, Some(false), true), VolumeKind::Unknown, "internal refused");
            assert_eq!(m(Some(true), Some(false), None, true), VolumeKind::Unknown, "removable refused");
        }

        /// The real questions, once: the temp folder's drive answers its type, and a fixed drive's bus and
        /// seek penalty answer too, with no file on it touched.
        ///
        /// FALSIFIER: open the device with the drive's root spelling (`X:\`, a folder, not the device): the
        /// queries fail and the bus row reds.
        #[cfg(windows)]
        #[test]
        fn the_real_questions_answer_for_the_temp_drive() {
            let temp = std::env::temp_dir();
            let a = windows_volume_answers(&temp);
            assert!(!a.unc);
            assert!(a.drive_type.is_some_and(|t| t != 1), "the drive was found");
            if a.drive_type == Some(DRIVE_FIXED) {
                assert!(a.bus.is_some(), "a fixed drive answers its bus");
            }
            assert_eq!(volume_kind(&temp), volume_kind_from_windows(&a), "the same question");
            let share = windows_volume_answers(Path::new(r"\\nas\share\shoot"));
            assert_eq!(share, WinVolumeAnswers { unc: true, ..WinVolumeAnswers::default() }, "a share asks nothing");
        }
    }
}

/// How a press's photos leave, decided once: when the dialog opens, or at the press when no dialog does.
/// It's stored with the pending identity and it's what both the words and the job read, so what the person
/// read and what runs can't differ, whatever the drive's answer does while the dialog is open (R22).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DeleteRoute {
    /// To the bin. `asks`: on a Mac's network volume, which keeps the dialog (R26).
    Bin { asks: bool },
    /// This drive has no Recycle Bin: a card, a stick, a network drive or a path with no drive letter.
    /// Falcon deletes every target itself (R22).
    NoBin,
    /// These photos, by name, are only in the cloud. Microsoft says deleting one skips this PC's bin, so
    /// Falcon deletes them itself, and the rest of the press goes to the bin (R24).
    CloudOnly(Vec<String>),
}

impl DeleteRoute {
    /// Does a person have to be told first? A selection adds its own reason ([`selection_goes_at_once`]).
    pub(crate) fn asks(&self) -> bool {
        !matches!(self, DeleteRoute::Bin { asks: false })
    }

    /// Does this photo skip the bin?
    pub(crate) fn goes_for_good(&self, shot: &Shot) -> bool {
        match self {
            DeleteRoute::Bin { .. } => false,
            DeleteRoute::NoBin => true,
            DeleteRoute::CloudOnly(names) => names.contains(&shot.name),
        }
    }
}

/// R21, R24: the route for these photos. `drive_asks` is the folder's answer, kept with its list. The cloud
/// check is live, one attribute read per file and no download (`falcon_decode::file_is_cloud_placeholder`),
/// because a photo downloaded a minute ago goes at once. It reads nothing on a drive that asks anyway. A
/// pair goes together, so one cloud-only file makes the whole photo cloud-only.
pub(crate) fn delete_route_on(has_for_good: bool, drive_asks: bool, targets: &[&Shot], cloud_only: impl Fn(&Path) -> bool) -> DeleteRoute {
    if !has_for_good {
        return DeleteRoute::Bin { asks: drive_asks };
    }
    if drive_asks {
        return DeleteRoute::NoBin;
    }
    let cloud: Vec<String> = targets
        .iter()
        .filter(|s| [&s.raw, &s.jpg].into_iter().flatten().any(|f| cloud_only(f)))
        .map(|s| s.name.clone())
        .collect();
    if cloud.is_empty() { DeleteRoute::Bin { asks: false } } else { DeleteRoute::CloudOnly(cloud) }
}

/// [`delete_route_on`] for this build and the real disk.
pub(crate) fn delete_route(drive_asks: bool, targets: &[&Shot]) -> DeleteRoute {
    delete_route_on(HAS_FOR_GOOD_ROUTE, drive_asks, targets, falcon_decode::file_is_cloud_placeholder)
}

/// R27: does a menu row's dialog open? From the list's own flag, because a menu reads no disk: the press
/// reads the file itself. The Mac has no cloud reason to ask (R26).
pub(crate) fn delete_label_asks(drive_asks: bool, cloud_flag: bool) -> bool {
    drive_asks || (HAS_FOR_GOOD_ROUTE && cloud_flag)
}

/// R23: the Empty ./Rejected dialog's headline phrase, body and button, for what it will really do.
pub(crate) fn empty_words(for_good: bool, n: usize) -> (String, String, String) {
    if for_good {
        (crate::platform::empty_for_good_confirm_title(n), crate::platform::empty_for_good_confirm_body(), crate::platform::no_bin_confirm())
    } else {
        (crate::platform::empty_confirm_title(n), crate::platform::empty_rejected_confirm_body(), crate::i18n::tr(crate::platform::PLATFORM.empty_to_trash).to_string())
    }
}

/// R25 (owner chose B): a selection goes at once when the photo on screen is in it. When it isn't, the
/// photos going aren't the one being looked at, so the count dialog names them.
pub(crate) fn selection_goes_at_once(route: &DeleteRoute, targets: &[usize], on_screen: usize) -> bool {
    !route.asks() && targets.contains(&on_screen)
}

/// R6: the photo the person is on isn't what's on stage yet, so a key can't act on it. A stand-in passes:
/// `shown` names the photo it stands in for. Shared by the cull keys and Del.
pub(crate) fn photo_not_on_stage(shown: Option<usize>, current: usize) -> bool {
    shown != Some(current)
}

/// R34: a fold line's name and the pair's label apart, so the line shortens only the name and keeps
/// "[RAW+JPG]" whole. `subject` is [`photo_subject`]'s: a language that puts the label first keeps one part.
pub(crate) fn label_parts(subject: &str, name: &str) -> (String, String) {
    match subject.strip_prefix(name) {
        Some(tag) if !tag.trim().is_empty() => (name.to_string(), tag.trim().to_string()),
        _ => (subject.to_string(), String::new()),
    }
}

/// The photo as a message names it: its name, and for a pair the label that says two files went.
pub(crate) fn photo_subject(shot: &Shot) -> String {
    match (&shot.raw, &shot.jpg, shot.finished_file_format()) {
        (Some(_), Some(_), Some(format)) => tr_format!("{name} [RAW+{format}]", name = shot.name, format = format),
        _ => shot.name.clone(),
    }
}

/// R22: one photo's files, deleted by Falcon itself, after its own dialog has said so. Not the crate: with
/// `FOF_NO_UI` and the nuke flag together nothing says whether Windows would prompt, and a prompt with no
/// owner window could sit behind Falcon and stall the queue. This makes the dialog's words true whatever
/// Windows would have done, and needs no bin. (gone, failed, the files that really went, as
/// [`recycle_shot_files`] has them, and why not, for the log). It stops at the first failure inside a photo, so a
/// locked RAW leaves the JPEG and the pair whole. The re-stat is what's reported, on every path, as in
/// [`recycle_shot_files`] (v0.8.131 F-P11): only a definite `NotFound` counts as gone.
pub(crate) fn delete_photo_for_good(files: &[PathBuf]) -> (usize, usize, Vec<PathBuf>, String) {
    delete_photo_for_good_with(files, |p| std::fs::remove_file(p), still_present)
}

pub(crate) fn delete_photo_for_good_with(
    files: &[PathBuf],
    mut remove: impl FnMut(&Path) -> std::io::Result<()>,
    present: impl Fn(&Path) -> bool,
) -> (usize, usize, Vec<PathBuf>, String) {
    let mut why = String::new();
    for f in files {
        match remove(f) {
            Ok(()) => {}
            // It's gone already, which is what was wanted: another program removed it.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                why = format!("{} ({e})", file_name_lossy(f));
                break;
            }
        }
    }
    let (gone, fail) = reconcile_recycled(files, present);
    let gone: Vec<PathBuf> = gone.into_iter().cloned().collect();
    (gone.len(), fail, gone, why)
}

/// v0.8.13 — Falcon's FIRST direct single-shot delete path. Send `paths` (one shot's RAW/JPG member(s)
/// plus any Falcon-owned XMP sidecar the caller already resolved) to the OS Recycle Bin — recoverable.
/// This route is never a hard delete: the one that is, [`delete_photo_for_good`], runs only after Falcon's
/// own dialog has said so (R22). Belt-and-braces: only regular FILES are recycled (a dir / missing path is filtered
/// out here even though the caller already asserts `is_file`), and the whole set goes in ONE `delete_all`
/// call. Logs every step in the `empty_rejected_to_bin` style. Returns (recycled, failed, the files that
/// really went). R47: what a person reads is `file_queue::run_delete`'s, in photos, and the system's own
/// error stays in the log here: Falcon can't know why a file refused.
///
/// v0.8.15 (F5) — NOT atomic. On Windows, trash 5.2.6 drives `IFileOperation`, which deletes the items
/// SEQUENTIALLY; a lock (or permission fault) part-way through a batch can leave the EARLIER files already
/// recycled while later ones fail. `delete_all` still returns a single `Err` in that case, so this function
/// reports (0, N) — but reality may be a PARTIAL completion, not the clean no-op the old contract claimed.
/// Therefore the caller MUST rescan the folder on ANY attempt (success OR failure) so the shot list is
/// reconciled to what actually remains on disk — never assume "Err ⇒ folder unchanged".
#[cfg(not(target_os = "macos"))]
pub(crate) fn recycle_shot_files(paths: &[PathBuf]) -> (usize, usize, Vec<PathBuf>) {
    let files: Vec<PathBuf> = paths.iter().filter(|p| p.is_file()).cloned().collect();
    if files.is_empty() {
        // Nothing on disk to recycle (the shot's files vanished between popup-open and confirm) — treat as
        // a benign no-op rather than an error; the caller still rescans so the (now absent) shot drops out.
        return (0, 0, Vec::new());
    }
    log_event(&format!("delete-recycle: sending {} file(s) to the Recycle Bin", files.len()));
    let err = match trash::delete_all(&files) {
        Ok(()) => None,
        Err(e) => Some(e.to_string()),
    };
    // v0.8.131 (F-P11): RECONCILE, on BOTH arms, unconditionally, against the files' own paths.
    // The Err arm is the reported one — a mid-batch lock left the earlier files already in the bin
    // while this function reported (0, N) — but the Ok arm is unverified too: `FOF_NO_UI` with no
    // progress sink can return success having silently skipped items, which mints a DeleteRecord
    // naming files that are still in the folder. One re-stat answers both, and on the clean path it
    // finds exactly what the old code assumed, so nothing changes for a delete that worked.
    // v0.8.134 (F-6): through `reconcile_recycled`, the PURE function extracted for exactly this
    // decision — this site used to inline the same expression, so the extraction's own test could
    // stay green while the shipped path did something else. Consuming it means a mutation to the
    // pure fn reddens BOTH the unit row and the delete path.
    let (gone, fail) = reconcile_recycled(&files, still_present);
    let recycled: Vec<PathBuf> = gone.into_iter().cloned().collect();
    let ok = recycled.len();
    match &err {
        None if fail == 0 => log_event(&format!("delete-recycle: recycled {ok} file(s)")),
        None => log_event(&format!(
            "delete-recycle: the OS reported success but {fail} of {} file(s) are still in the folder",
            files.len()
        )),
        Some(e) => log_event(&format!(
            "delete-recycle: Recycle Bin op FAILED ({e}) — re-stat says {ok} of {} file(s) did reach the bin",
            files.len()
        )),
    }
    (ok, fail, recycled)
}

/// v0.8.131 (F-P11 rule 2): is this path STILL THERE? The reconciliation probe, deliberately
/// CONSERVATIVE — only a definite `NotFound` counts as recycled.
///
/// `symlink_metadata`, so a reparse point is never followed (a dehydrated OneDrive placeholder reads
/// Present and is never hydrated by the probe). Any other error — a permission fault, a drive that
/// went away mid-batch — reads PRESENT, i.e. "not recycled": the cost of being wrong that way is a
/// missing Recover offer, and the cost of being wrong the other way is a DeleteRecord naming files
/// that are still in the folder.
pub(crate) fn still_present(p: &Path) -> bool {
    !matches!(std::fs::symlink_metadata(p), Err(ref e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// The same reconciliation as a PURE function over an injected probe, so the branch that matters —
/// "the probe errored, so the file counts as present" — is reachable from a test. Real-IO-only
/// reconciliation is a falsifier that cannot fire (L28).
///
/// v0.8.134 (F-6): and `recycle_shot_files` CONSUMES it. It used to inline the identical
/// expression, so this function and its unit row described a decision the shipped delete path made
/// separately — the extraction was a copy, not a single source, and mutating it left the real path
/// green. (Verified at the fix: the mutation reddens `a_partial_recycle_is_reconciled_against_the
/// _folder`; the live-bin row that walks the delete path itself is `#[ignore]`d.)
pub(crate) fn reconcile_recycled(
    files: &[PathBuf],
    present: impl Fn(&Path) -> bool,
) -> (Vec<&PathBuf>, usize) {
    let gone: Vec<&PathBuf> = files.iter().filter(|p| !present(p)).collect();
    let failed = files.len() - gone.len();
    (gone, failed)
}

/// v0.9.18 (macOS delete-recovery) — the Mac arm of the single-shot delete. Moves each file to the
/// Trash via `NSFileManager -trashItemAtURL:resultingItemURL:error:` PER FILE, CAPTURING the in-Trash
/// URL the OS returns so Recover can rename it straight back to its original path (an EXACT restore).
/// The `trash` crate never implemented macOS restore (`os_limited` is absent there), so before this the
/// Recover/Ctrl+Z affordances degraded to the honest "unavailable" toast; capturing the trash URL is
/// what makes them live on Mac.
///
/// Non-atomic, exactly like the Windows contract (v0.8.15 F5): the loop trashes file-by-file, so a
/// mid-batch failure leaves the ALREADY-trashed files trashed and reports a partial `fail` count — the
/// caller rescans on ANY attempt, never assuming "Err ⇒ folder unchanged". The first three return
/// values keep the exact `(recycled, failed, reconciled-subset)` shape the Windows fn uses; the
/// 4th is the (original, in-Trash) pairs of the files that actually landed, i.e. the exact list
/// `recover_recycled_files` renames back. Runs on the file queue's thread (Delete round, Stage B), inside
/// the autorelease pool each of its jobs has. `defaultManager` has no main-thread marker. Compile-checked
/// only: no native Mac run has happened since it left the UI thread.
///
/// v0.9.63 (branch rider — THE macOS TRASH INHERITS F-P11's RECONCILIATION): the Mac arm used to
/// report the loop's own `ok`/`fail` counts and hand back every pair it captured, and the caller
/// gated Recover on `fail == 0`. That is the exact shape F-P11 fixed on Windows: a FIRST-FAILURE
/// PARTIAL — file 1 trashed, file 2 refused — left the caller offering no Recover for the file that
/// really did leave the folder, while the shot list had already been reconciled to disk around it.
/// So all three of F-P11's rules apply here now, with the Mac's own evidence:
///   • rule 2 (RECONCILE, on BOTH arms): a re-stat through the same `reconcile_recycled` /
///     `still_present` pair the Windows arm uses. `trashItemAtURL:` returning `Ok(())` is not proof
///     the file left — the same unverified-success class `FOF_NO_UI` has — and the re-stat is the
///     one probe that answers for both arms at once.
///   • rule 3 (RECORD TIGHTENING): a file that is merely MISSING is not necessarily one we trashed.
///     Windows confirms the missing set against the bin listing; macOS has no `os_limited` and needs
///     none — a captured `resultingItemURL` is a STRONGER confirmation than a bin scan, because the
///     OS told us where it put that exact file. So the returned subset is (gone ∩ paired), and the
///     pairs are filtered to it, which means an externally-removed file can never enter a
///     DeleteRecord.
///   • rule 4 is the caller's (`can_recover = !recover_files.is_empty()`), and it is now reachable:
///     a partial delete offers Recover for precisely the files that reached the Trash.
/// `ok` is the reconciled count, so it and the third value can never disagree.
///
/// KNOWN LIMITATION: `trashItemAtURL:` does NOT write Finder "Put Back" metadata, so a *manual* Trash
/// restore in Finder is drag-out only — the same manual story as the Windows Recycle-Bin manual
/// restore. Falcon's own Recover/Ctrl+Z bypasses Finder and renames the captured trash URL, so the
/// in-app restore is exact regardless.
#[cfg(target_os = "macos")]
pub(crate) fn recycle_shot_files(
    paths: &[PathBuf],
) -> (usize, usize, Vec<PathBuf>, Vec<(PathBuf, PathBuf)>) {
    use objc2::rc::Retained;
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let files: Vec<PathBuf> = paths.iter().filter(|p| p.is_file()).cloned().collect();
    if files.is_empty() {
        // Same benign no-op as the Windows arm — the caller still rescans, so the absent shot drops out.
        return (0, 0, Vec::new(), Vec::new());
    }
    log_event(&format!("delete-recycle: sending {} file(s) to the Trash", files.len()));
    let fm = unsafe { NSFileManager::defaultManager() };
    // v0.9.63: the LOOP's counts — what the OS said. They are compared against the folder's own
    // verdict below and never returned; the reconciled numbers are what ships (F-P11 rule 2).
    let mut loop_ok = 0usize;
    let mut loop_fail = 0usize;
    let mut pairs: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(files.len());
    for f in &files {
        let ns_path = NSString::from_str(&f.to_string_lossy());
        let url = unsafe { NSURL::fileURLWithPath(&ns_path) };
        // `resultingItemURL:` out-parameter — the OS writes the file's NEW location in the Trash here.
        let mut resulting: Option<Retained<NSURL>> = None;
        match unsafe { fm.trashItemAtURL_resultingItemURL_error(&url, Some(&mut resulting)) } {
            Ok(()) => {
                loop_ok += 1;
                let trash_path = resulting
                    .as_ref()
                    .and_then(|u| unsafe { u.path() })
                    .map(|s| PathBuf::from(s.to_string()));
                match trash_path {
                    Some(tp) => {
                        log_event(&format!("trash (macOS): {} -> {}", f.display(), tp.display()));
                        pairs.push((f.clone(), tp));
                    }
                    None => {
                        // Trashed, but the OS returned no resulting URL (should not happen on success) —
                        // still a successful delete, but there's no captured URL for an exact restore, so
                        // this file is not paired (it stays in the Trash for a manual Put Back).
                        log_event(&format!(
                            "trash (macOS): {} -> <trashed, no resulting URL — manual Put Back only>",
                            f.display()
                        ));
                    }
                }
            }
            Err(e) => {
                loop_fail += 1;
                let reason = e.localizedDescription().to_string();
                log_event(&format!("trash (macOS): FAILED {} ({reason})", f.display()));
            }
        }
    }
    // v0.9.63 (F-P11 rules 2+3 on the Mac arm — see the banner). The loop's own `ok` was the OS's
    // word for it; this is the folder's. `mac_confirm_trashed` is the PURE half so both the
    // intersection and the "trashed but still there" case are reachable from a test.
    let (gone, restat_fail) = reconcile_recycled(&files, still_present);
    let (recycled, pairs) = mac_confirm_trashed(&gone, pairs);
    let ok = recycled.len();
    let fail = files.len() - ok;
    if restat_fail != loop_fail || ok != loop_ok {
        // The two verdicts disagreeing is INFORMATION, not an error: a file the OS said it trashed
        // is still in the folder, or one it refused is gone anyway (something else removed it, which
        // is precisely what rule 3 keeps out of the record). Say so rather than silently preferring
        // one number — the reconciled pair is what ships either way.
        log_event(&format!(
            "delete-recycle (macOS): the Trash op reported {loop_ok} ok / {loop_fail} failed, the folder re-stat {} gone / {restat_fail} still there — {ok} of {} file(s) are confirmed gone AND paired with a Trash URL",
            files.len() - restat_fail,
            files.len()
        ));
    }
    (ok, fail, recycled, pairs)
}

/// v0.9.63 (F-P11 rule 3, the Mac arm's own confirmation) — intersect the files the folder says are
/// GONE with the files the OS handed us a Trash URL for, and filter the pairs to that same set.
///
/// PURE, and separate from `recycle_shot_files` for the F-6 reason its Windows sibling
/// `reconcile_recycled` was extracted: a decision only reachable through `NSFileManager` is a
/// falsifier that cannot fire (L28). Its two directions — a file that vanished without a pair (something
/// else removed it) and a pair whose file is somehow still on disk — have no row yet: no test calls it.
///
/// Order is the CAPTURE order, not the scan order: `recover_recycled_files` renames pairs back one by
/// one and the log reads in the order the deletes happened.
#[cfg(target_os = "macos")]
pub(crate) fn mac_confirm_trashed(
    gone: &[&PathBuf],
    pairs: Vec<(PathBuf, PathBuf)>,
) -> (Vec<PathBuf>, Vec<(PathBuf, PathBuf)>) {
    let missing: std::collections::HashSet<&PathBuf> = gone.iter().copied().collect();
    let kept: Vec<(PathBuf, PathBuf)> =
        pairs.into_iter().filter(|(orig, _)| missing.contains(orig)).collect();
    let recycled: Vec<PathBuf> = kept.iter().map(|(orig, _)| orig.clone()).collect();
    (recycled, kept)
}

/// v0.8.37 (FIX A) — session record of one delete, holding everything a recovery needs. It lives in
/// [`FileHistory`] (Delete round, 3 November; it was one slot until then). `dir` is the folder the
/// delete ran in — the recover GATE compares it to the LIVE folder (the files return to THIS folder,
/// so recovery is only offered while the user is still on it); `gen`/`name` mirror the `del_pending`
/// identity; `steps` are the undo steps of the photos that left (R8, [`park_steps`]).
///
/// Delete round, Stage B: the record exists from the PRESS, so Ctrl+Z reaches it while its job is still
/// queued. What the job found out arrives in `outcome`, which only the job writes
/// (`file_queue::run_job`). The tick then settles the record to what really left
/// ([`FileHistory::settle_delete`]).
///
/// v0.8.186 (U1): `seq` is the act stamp, written when the record is ARMED. It is what orders this
/// record against the cull stack and the move records — see [`undo_arm`] — and it is how a row, a
/// toast or a press names this record. It does not decide whether a recovery may be OFFERED:
/// `recover_offer_live` does.
pub(crate) struct DeleteRecord {
    pub(crate) dir: String,
    pub(crate) gen: u64,
    pub(crate) name: String,
    /// Language packs (round 2): how many photographs a PLURAL delete recorded, 0 for one
    /// photograph. `name` stays English (the log lines read it, and for a plural delete it is
    /// "N photos"); [`DeleteRecord::shown_name`] is the same subject as the screen says it.
    pub(crate) photos: usize,
    /// One photograph as a message names it ([`photo_subject`]), which says a pair went as a pair. It goes by
    /// what really left once the job has said.
    pub(crate) subject: String,
    pub(crate) seq: u64,
    /// R8: the undo steps of the photos that left, by name, at their old stamps. They go back on the
    /// stack when the photo lands again ([`return_parked_steps`]).
    pub(crate) steps: Vec<ParkedStep>,
    /// Unset until the delete's job has run, and left unset if that job crashed. A Recover job queues
    /// behind its delete, so it finds this set, or treats unset as "nothing sent" (R15).
    pub(crate) outcome: Arc<std::sync::OnceLock<DeleteOutcome>>,
    /// R14: its job has reported, and the bin check hasn't been asked about it yet.
    pub(crate) unconfirmed: bool,
    /// R14: what the bin check found isn't in the bin. A file in here can't come back.
    pub(crate) not_in_bin: Vec<PathBuf>,
    /// R5: the Compare halves this delete emptied, for its Ctrl+Z ([`halves_after`]).
    pub(crate) seats: Vec<CompareSeat>,
}

/// One photograph at least one of whose files is in the bin: its `name`, how a message names it (a pair's
/// label only if both files went), and those photo files.
pub(crate) struct LeftPhoto {
    pub(crate) name: String,
    pub(crate) subject: String,
    pub(crate) files: Vec<PathBuf>,
}

/// What a delete's job found out. `files` is the reconciled subset that left the folder for the Recycle
/// Bin (it replaced the list handed to the bin at v0.8.131, F-P11); `left` is the photographs at least
/// one of whose files is in it (F-P11 rule 5: the record describes the SUBSET that actually left, never
/// the batch that was attempted).
pub(crate) struct DeleteOutcome {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) left: Vec<LeftPhoto>,
    /// UNIX-seconds captured just before the recycle — the WINDOWS bin-item time-filter lower bound
    /// (`match_recycled_items`). macOS restores from the captured Trash URL directly (no bin scan, no
    /// time filter), so it is unread there; the field stays in the shared shape.
    pub(crate) op_time: i64,
    /// macOS (v0.9.18): each just-deleted original paired with its in-Trash URL, in delete order. The Mac
    /// Recover renames each Trash path back to its original — the exact restore the `trash` crate never
    /// provided on macOS. Absent on Windows, which lists/restores through the OS Recycle Bin instead, so
    /// the Windows shape is unchanged.
    #[cfg(target_os = "macos")]
    pub(crate) trash_paths: Vec<(PathBuf, PathBuf)>,
}

impl DeleteOutcome {
    /// R14: the same, less what the bin check found missing, for a Recover to restore.
    pub(crate) fn without(&self, gone: &[PathBuf]) -> Self {
        let gone: HashSet<&PathBuf> = gone.iter().collect();
        let kept = |files: &[PathBuf]| -> Vec<PathBuf> { files.iter().filter(|f| !gone.contains(f)).cloned().collect() };
        Self {
            files: kept(&self.files),
            left: self.left.iter().filter_map(|photo| {
                let files = kept(&photo.files);
                (!files.is_empty()).then(|| LeftPhoto { name: photo.name.clone(), subject: photo.subject.clone(), files })
            }).collect(),
            op_time: self.op_time,
            #[cfg(target_os = "macos")]
            trash_paths: self.trash_paths.iter().filter(|(orig, _)| !gone.contains(orig)).cloned().collect(),
        }
    }
}

/// R14: what the bin check made of one delete, for its amber line. `subjects` names what can't come back:
/// a photo with nothing in the bin, or the one file of a pair that isn't. A side file alone says nothing.
pub(crate) struct NotInBin {
    pub(crate) dir: String,
    pub(crate) subjects: Vec<String>,
    pub(crate) record_gone: bool,
}

impl DeleteRecord {
    /// The record's subject as the screen says it: the photograph's name, or for a plural delete
    /// "N photos" (English keeps "photos" for every count).
    pub(crate) fn shown_name(&self) -> String {
        deleted_subject(&self.subject, self.photos)
    }
}

/// [`DeleteRecord::shown_name`] from its two parts, for a Recover job, which counts what really left.
pub(crate) fn deleted_subject(name: &str, photos: usize) -> String {
    if photos == 0 {
        name.to_string()
    } else {
        tr_plural!(photos, "{n} photos", "{n} photos")
    }
}

#[cfg(test)]
impl DeleteRecord {
    pub(crate) fn for_test(dir: &str, name: &str, photos: usize, files: Vec<PathBuf>, seq: u64, steps: Vec<ParkedStep>) -> Self {
        let outcome = DeleteOutcome {
            left: vec![LeftPhoto { name: name.to_string(), subject: name.to_string(), files: files.clone() }], files, op_time: 0,
            #[cfg(target_os = "macos")]
            trash_paths: Vec::new(),
        };
        Self { dir: dir.to_string(), gen: 1, name: name.to_string(), photos, subject: name.to_string(), seq, steps, outcome: Arc::new(outcome.into()), unconfirmed: false, not_in_bin: Vec::new(), seats: Vec::new() }
    }

    pub(crate) fn files(&self) -> &[PathBuf] {
        self.outcome.get().map_or(&[], |o| &o.files)
    }
}

/// One Move rejected that can be undone (#11). The folder tag is its correctness anchor: the pairs name
/// absolute paths in ONE shoot folder. A different folder hides the offer until the person returns.
/// `seq` is stamped when the tick folds the worker's pairs in and survives retries. `steps`
/// are the undo steps of the photos it moved (R44, the same as a delete's). `subject` is what its Undo
/// says it brought back ([`moved_subject`]).
pub(crate) struct MoveRecord {
    pub(crate) folder: String,
    pub(crate) pairs: Vec<(PathBuf, PathBuf)>,
    pub(crate) tracking: MoveTracking,
    pub(crate) seq: u64,
    pub(crate) steps: Vec<ParkedStep>,
    pub(crate) subject: String,
}

/// One undo step of a photo that left with a delete (R8), by name, because its position means nothing
/// once it has left. `seq` is the step's old stamp, so it goes back where it was in the line of things
/// the person did. A member of a group step carries what it needs to rejoin that group, or to stand as
/// a group of one if the group has gone from the stack by then. A move's photos park the same way (R44).
///
/// The key is the name IN ITS FOLDER (`identity::ReviewKey`). A parked step outlives the visit of
/// its folder (the record it waits in is the session's), so it cannot hold a position or an id:
/// when its photo is back it is found by this key among that folder's photos, and takes the id
/// the photo has then.
pub(crate) struct ParkedStep {
    pub(crate) seq: u64,
    pub(crate) key: crate::identity::ReviewKey,
    pub(crate) entry: ParkedEntry,
}

/// What a [`ParkedStep`] restores, the same values the [`UndoEntry`] it came from held.
pub(crate) enum ParkedEntry {
    Cull { rating: i32, mark: u8 },
    Rot { delta: u8 },
    BulkMember { rating: i32, mark: u8, verb: &'static str },
    BulkRotMember { delta: u8 },
}

/// R8 (Delete round, 3 November): star, Del, Ctrl+Z, Ctrl+Z ends unstarred on that photo, because the
/// owner's order is "one by one, then the previous action". Take the undo steps of the photos that left
/// out of the stack, before the reread would drop them. `left`
/// is each photo's place in the list on screen, and its name; `ids` are that list's, so a step is
/// matched to its photo by the photo's id. A group step keeps its other
/// members (`photo_open::prune_history` keeps them for any other way of leaving, too). The redo branch
/// isn't read: the press has just cleared it (R7).
///
/// R44 (owner, 3 November, asked whether Ctrl+Z after Move rejected should work the same way: "yes fix
/// it"): X, X, Move rejected, Ctrl+Z, Ctrl+Z. The first brings the photos back, the second takes off the
/// last X. A move parks its photos' steps too ([`photos_in_pairs`]), when the tick files the move.
///
/// `folder` is the folder those photos are in: each step is parked under its photo's name there.
pub(crate) fn park_steps(history: &mut UndoRedo, folder: crate::identity::FolderIx, ids: &crate::identity::ShotIndex, left: &[(usize, &str)]) -> Vec<ParkedStep> {
    let names: HashMap<crate::identity::ShotId, &str> = left.iter().filter_map(|&(at, name)| Some((ids.id_at(at)?, name))).collect();
    let key = |name: &str| crate::identity::ReviewKey::new(folder, name);
    let mut parked = Vec::new();
    history.undo.retain_mut(|act| {
        let seq = act.seq;
        match &mut act.entry {
            UndoEntry::Cull { id, rating, mark } => {
                let Some(name) = names.get(id) else { return true };
                parked.push(ParkedStep { seq, key: key(name), entry: ParkedEntry::Cull { rating: *rating, mark: *mark } });
                false
            }
            UndoEntry::Rot { name, id, delta } => {
                if !names.contains_key(id) {
                    return true;
                }
                parked.push(ParkedStep { seq, key: key(name), entry: ParkedEntry::Rot { delta: *delta } });
                false
            }
            UndoEntry::Bulk { edits, verb } => {
                edits.retain(|(id, rating, mark)| {
                    let Some(name) = names.get(id) else { return true };
                    parked.push(ParkedStep { seq, key: key(name), entry: ParkedEntry::BulkMember { rating: *rating, mark: *mark, verb } });
                    false
                });
                !edits.is_empty()
            }
            UndoEntry::BulkRot { turns } => {
                turns.retain(|(name, id, delta)| {
                    if !names.contains_key(id) {
                        return true;
                    }
                    parked.push(ParkedStep { seq, key: key(name), entry: ParkedEntry::BulkRotMember { delta: *delta } });
                    false
                });
                !turns.is_empty()
            }
        }
    });
    parked
}

/// R44: the photos a Move rejected took, for [`park_steps`]: each photo with a file among the pairs, in
/// the list these indices address. A photo that has only half gone counts, as it does for a delete.
pub(crate) fn photos_in_pairs<'a>(shots: &'a [Shot], pairs: &[(PathBuf, PathBuf)]) -> Vec<(usize, &'a str)> {
    let moved: HashSet<&Path> = pairs.iter().map(|(from, _)| from.as_path()).collect();
    shots.iter().enumerate()
        .filter(|(_, s)| [&s.raw, &s.jpg].into_iter().flatten().any(|p| moved.contains(p.as_path())))
        .map(|(i, s)| (i, s.name.as_str()))
        .collect()
}

/// What an Undo move says it brought back (owner-approved): the photo by name, with the pair's label if both
/// files moved, or how many. Empty if none of these files is a photo on the list: it then counts files.
pub(crate) fn moved_subject(shots: &[Shot], pairs: &[(PathBuf, PathBuf)]) -> String {
    let moved = photos_in_pairs(shots, pairs);
    match moved[..] {
        [] => String::new(),
        [(at, name)] => {
            let shot = &shots[at];
            let both = [&shot.raw, &shot.jpg].into_iter().flatten().all(|f| pairs.iter().any(|(from, _)| from == f));
            if both { photo_subject(shot) } else { name.to_string() }
        }
        _ => deleted_subject("", moved.len()),
    }
}

/// R8: a photo that came back has its undo steps back, at their old stamps, under the id it has now
/// (`ids` are the ids of `shots`, the list that just landed).
/// Called at the landing, after `photo_open::RescanCarry` has put the pruned stack back, so the
/// ids here and the stack's are the same list's. A member rejoins its group while the group is
/// there. A step whose photo didn't come back drops: the list is the truth by then. The stack stays
/// ordered by stamp and capped, like every other push.
///
/// A step returns only to a photo of ITS folder (`folders` says each photo's): the same name in
/// another folder is another photo, and a step whose folder is not in the list drops like one whose
/// photo didn't come back.
pub(crate) fn return_parked_steps(history: &mut UndoRedo, steps: Vec<ParkedStep>, shots: &[Shot], ids: &crate::identity::ShotIndex, folders: &crate::identity::ListFolders) {
    if steps.is_empty() {
        return;
    }
    let places: HashMap<(crate::identity::FolderIx, &str), usize> = shots.iter().enumerate()
        .filter_map(|(i, s)| Some(((folders.at(i)?, s.name.as_str()), i)))
        .collect();
    for ParkedStep { seq, key, entry } in steps {
        let Some(id) = places.get(&(key.folder, &*key.name)).and_then(|&at| ids.id_at(at)) else { continue };
        let name = key.name.to_string();
        let at = history.undo.partition_point(|a| a.seq < seq);
        let group = history.undo.get_mut(at).filter(|a| a.seq == seq).map(|a| &mut a.entry);
        let entry = match (entry, group) {
            (ParkedEntry::BulkMember { rating, mark, .. }, Some(UndoEntry::Bulk { edits, .. })) => {
                edits.push((id, rating, mark));
                continue;
            }
            (ParkedEntry::BulkRotMember { delta }, Some(UndoEntry::BulkRot { turns })) => {
                turns.push((name, id, delta));
                continue;
            }
            (ParkedEntry::Cull { rating, mark }, _) => UndoEntry::Cull { id, rating, mark },
            (ParkedEntry::Rot { delta }, _) => UndoEntry::Rot { name, id, delta },
            (ParkedEntry::BulkMember { rating, mark, verb }, _) => UndoEntry::Bulk { edits: vec![(id, rating, mark)], verb },
            (ParkedEntry::BulkRotMember { delta }, _) => UndoEntry::BulkRot { turns: vec![(name, id, delta)] },
        };
        history.undo.insert(at, Act { seq, entry });
    }
    let over = history.undo.len().saturating_sub(FILE_HISTORY_CAP);
    history.undo.drain(..over);
}

/// R7 (Delete round, 3 November; owner: Del, Ctrl+Z, then Ctrl+Y does nothing). The press of a delete
/// and of a move ends what Ctrl+Y could re-apply, as a fresh edit does, because there is no redo of a
/// delete or a move. Without it, Ctrl+Y after Del, Ctrl+Z reached an older undone star on another photo
/// and jumped there. A Recover doesn't clear it: what's on the redo branch was undone since that delete.
pub(crate) fn note_file_press(undo: &RefCell<UndoRedo>) {
    undo.borrow_mut().redo.clear();
}

/// How many deletes, and how many moves, the session remembers: the stack's own number. The events log
/// holds 50 rows, so a row someone can still see always has its record. A fold's lines are capped at it too
/// (R39): a run is one row, however many deletes it holds.
pub(crate) const FILE_HISTORY_CAP: usize = 500;

/// The file half of the one history (Delete round, 3 November; owner: "If they are selected and deleted
/// at the same time, bring back all 3; if sequentially, one by one, then the previous action").
///
/// Lists rather than single slots, each ordered by stamp, oldest first. A slot lost the first delete to
/// the second, then Ctrl+Z reached an older star on another photo (`docs/design/ux-mental-models.md`).
/// Entries are independent, because a file that left can't be in a later entry, so an older row's
/// Recover or Undo works out of order, and nothing demotes it. It does not go inside [`UndoRedo`]:
/// that is replaced at every folder change, remaps by index, and shares its cap with stars. Lifetime is
/// the session. Folder gates and order are `live_undo_arm`'s, which takes the newest in the folder on
/// screen from here.
#[derive(Default)]
pub(crate) struct FileHistory {
    pub(crate) deletes: Vec<DeleteRecord>,
    pub(crate) moves: Vec<MoveRecord>,
    /// Ctrl+Z has said once that the deletes it could reach are in another folder. It speaks again in
    /// the next folder, or after the next delete.
    pub(crate) nudged: bool,
    /// R8: undo steps of photos brought back, waiting for the landing that gives them an index.
    pub(crate) returning: Vec<ParkedStep>,
    /// Steps of the Recovers and Undo moves still on the queue, by the taken act's stamp. They join
    /// `returning` when that job has finished: another job's reread may land first, without the photo.
    pub(crate) on_the_way: Vec<(u64, Vec<ParkedStep>)>,
    /// R29: the stamp of the newest delete pressed. A clean result older than this has been overtaken, so
    /// it joins the bell list quietly and the newest press names the card.
    pub(crate) newest_press: u64,
    /// R29, R35: the small pictures of a press, by photo, waiting for its job's report to put them on the card
    /// and on the lines of its row. Cloned from the strip's thumbnails at the press. Memory only, on this thread.
    pub(crate) pictures: Vec<(u64, String, slint::Image)>,
    /// R46: the files of the photos the person brought back, a Recover's or an Undo move's, waiting for the
    /// landing that lists them (`apply_scan` takes them, and `file_queue::no_landing` drops them). The blue
    /// edge's only source, so a photo nobody brought back (another program's, the refresh's) can't light it.
    pub(crate) brought_back: Vec<PathBuf>,
}

impl FileHistory {
    /// A Recover's or an Undo move's photos are on their way back: their steps and the blue edge's list wait for
    /// the reread that lists them, and a landing before it would drop them (`return_parked_steps`).
    pub(crate) fn waits_for_its_reread(&self) -> bool {
        !self.returning.is_empty() || !self.brought_back.is_empty()
    }

    pub(crate) fn push_delete(&mut self, record: DeleteRecord) {
        self.deletes.push(record);
        let over = self.deletes.len().saturating_sub(FILE_HISTORY_CAP);
        self.deletes.drain(..over);
        self.nudged = false;
    }

    pub(crate) fn push_move(&mut self, record: MoveRecord) {
        // A partial Undo puts the original press back, possibly behind newer moves.
        let at = self.moves.partition_point(|r| r.seq < record.seq);
        self.moves.insert(at, record);
        let over = self.moves.len().saturating_sub(FILE_HISTORY_CAP);
        self.moves.drain(..over);
    }

    /// The newest delete in `dir`, in the shape `live_undo_arm` takes, through the handler's own gate.
    pub(crate) fn delete_arm(&self, dir: &str) -> Option<(&str, u64)> {
        self.deletes.iter().rev().find(|r| recover_offer_live(&r.dir, dir)).map(|r| (r.dir.as_str(), r.seq))
    }

    /// The newest move in `dir`, in the shape `live_undo_arm` takes, through the handler's own gate.
    pub(crate) fn move_arm(&self, dir: &str) -> Option<(&str, usize, u64)> {
        self.moves.iter().rev().find(|m| move_undo_live(&m.folder, m.pairs.len(), dir)).map(|m| (m.folder.as_str(), m.pairs.len(), m.seq))
    }

    pub(crate) fn delete_by_seq(&self, seq: u64) -> Option<&DeleteRecord> {
        self.deletes.iter().find(|r| r.seq == seq)
    }

    pub(crate) fn move_by_seq(&self, seq: u64) -> Option<&MoveRecord> {
        self.moves.iter().find(|m| m.seq == seq)
    }

    pub(crate) fn has_delete(&self, seq: u64) -> bool {
        self.delete_by_seq(seq).is_some()
    }

    /// R29, R35: the picture of one of a press's photos, until its job has reported.
    pub(crate) fn hold_picture(&mut self, seq: u64, photo: &str, picture: slint::Image) {
        self.pictures.push((seq, photo.to_string(), picture));
    }

    /// A press's pictures, by photo, in the order it held them.
    pub(crate) fn take_pictures(&mut self, seq: u64) -> Vec<(String, slint::Image)> {
        let (taken, kept) = std::mem::take(&mut self.pictures).into_iter().partition(|(s, _, _)| *s == seq);
        self.pictures = kept;
        taken.into_iter().map(|(_, photo, picture): (u64, String, slint::Image)| (photo, picture)).collect()
    }

    /// R33 (owner: "2 can use the foldable notification"): one photo of a selection comes back on its own, from
    /// its line in the bell list. Its files, its side files, its undo steps and its Compare seat become a record
    /// of their own under `stamp`, for `file_queue::press_recover` to take at once. The selection keeps the rest
    /// under its own stamp, so Ctrl+Z still brings back everything left of it in one press, and with one photo
    /// left it reads by name (R25's rule). `false`: no such selection, its job hasn't said what left, or that
    /// photo is the only one left of it, which its whole Recover brings back.
    pub(crate) fn split_photo(&mut self, seq: u64, photo: &str, stamp: u64) -> bool {
        let Some(at) = self.deletes.iter().position(|r| r.seq == seq) else { return false };
        let record = &mut self.deletes[at];
        let Some(sent) = record.outcome.get() else { return false };
        let Some(one) = sent.left.iter().position(|p| p.name == photo).filter(|_| record.photos > 0 && sent.left.len() >= 2) else { return false };
        // Its photo files, and the side files Falcon sent with them (`files_to_send`'s names).
        let photo_files = &sent.left[one].files;
        let its: HashSet<&PathBuf> = sent.files.iter().filter(|f| {
            photo_files.contains(f) || photo_files.iter().any(|p| [falcon_decode::sidecar_path_for(p, true), falcon_decode::sidecar_path_for(p, false)].contains(f))
        }).collect();
        let part = |mine: bool| DeleteOutcome {
            files: sent.files.iter().filter(|f| its.contains(f) == mine).cloned().collect(),
            left: sent.left.iter().enumerate().filter(|(i, _)| (*i == one) == mine)
                .map(|(_, p)| LeftPhoto { name: p.name.clone(), subject: p.subject.clone(), files: p.files.clone() }).collect(),
            op_time: sent.op_time,
            #[cfg(target_os = "macos")]
            trash_paths: sent.trash_paths.iter().filter(|(orig, _)| its.contains(orig) == mine).cloned().collect(),
        };
        let (taken, rest) = (part(true), part(false));
        let (steps, kept): (Vec<ParkedStep>, Vec<ParkedStep>) = std::mem::take(&mut record.steps).into_iter().partition(|s| *s.key.name == *photo);
        record.steps = kept;
        let (not_in_bin, still): (Vec<PathBuf>, Vec<PathBuf>) = std::mem::take(&mut record.not_in_bin).into_iter().partition(|f| its.contains(f));
        record.not_in_bin = still;
        let (seats, others): (Vec<CompareSeat>, Vec<CompareSeat>) = std::mem::take(&mut record.seats).into_iter().partition(|s| s.photo.iter().any(|f| its.contains(f)));
        record.seats = others;
        let subject = taken.left[0].subject.clone();
        let split = DeleteRecord {
            dir: record.dir.clone(), gen: record.gen, name: photo.to_string(), photos: 0, subject, seq: stamp, steps,
            outcome: Arc::new(taken.into()), unconfirmed: record.unconfirmed, not_in_bin, seats,
        };
        // What's left of the selection: how many, or by name at one.
        match &rest.left[..] {
            [last] => {
                record.photos = 0;
                record.name = last.name.clone();
                record.subject = last.subject.clone();
            }
            many => {
                record.photos = many.len();
                record.name = format!("{} photos", many.len());
            }
        }
        record.outcome = Arc::new(rest.into());
        self.deletes.push(split);
        true
    }

    /// Whether this move can still be undone from `dir`: the toast's Undo goes when it can't.
    pub(crate) fn move_live(&self, seq: u64, dir: &str) -> bool {
        self.move_by_seq(seq).is_some_and(|m| move_undo_live(&m.folder, m.pairs.len(), dir))
    }

    pub(crate) fn take_delete(&mut self, seq: u64) -> Option<DeleteRecord> {
        let at = self.deletes.iter().position(|r| r.seq == seq)?;
        Some(self.deletes.remove(at))
    }

    pub(crate) fn take_move(&mut self, seq: u64) -> Option<MoveRecord> {
        let at = self.moves.iter().position(|m| m.seq == seq)?;
        Some(self.moves.remove(at))
    }

    /// A Recover or an Undo move has been pressed: its act has left the history, and its steps wait for
    /// its job. The next Ctrl+Z reaches the act before, or waits for these ([`undo_waits_for_landing`]).
    pub(crate) fn start_return(&mut self, seq: u64, steps: Vec<ParkedStep>) {
        self.on_the_way.push((seq, steps));
    }

    /// A Recover hands its steps to the reread. A partial Undo move keeps the steps for files
    /// still in Rejected, so a different photo at a reclaimed name never gets those steps.
    pub(crate) fn send_back(&mut self, seq: u64) {
        self.finish_return(seq, None, &HashSet::new());
    }

    pub(crate) fn finish_return(&mut self, seq: u64, retry: Option<Box<MoveRecord>>, lost: &HashSet<String>) {
        let mut steps = Vec::new();
        if let Some(at) = self.on_the_way.iter().position(|(s, _)| *s == seq) {
            steps = self.on_the_way.remove(at).1;
        }
        // Steps belong to the whole shot. If a member was lost or replaced,
        // a same-named file at the reread must not inherit its edits.
        if !lost.is_empty() {
            steps.retain(|s| !lost.contains(&*s.key.name));
        }
        if let Some(mut rec) = retry {
            let left = rec.tracking.pending_names();
            let (held, back) = steps.into_iter().partition(|s| left.contains(&*s.key.name));
            rec.steps = held;
            self.returning.extend(back);
            self.push_move(*rec);
        } else {
            self.returning.extend(steps);
        }
    }

    /// A delete's job has finished, so its record says what really left. F-P11 rule 4: the gate is
    /// `can_recover`, something reached the bin. Nothing did: the record goes, as nothing can come back.
    /// Either way a photo that never left has its steps back at the reread that follows, so a delete that
    /// failed loses no undo step. A record Ctrl+Z has already taken isn't here: its Recover job speaks.
    pub(crate) fn settle_delete(&mut self, seq: u64, can_recover: bool, left: &[String]) {
        let Some(at) = self.deletes.iter().position(|r| r.seq == seq) else { return };
        if !can_recover {
            let record = self.deletes.remove(at);
            self.returning.extend(record.steps);
            return;
        }
        let record = &mut self.deletes[at];
        if record.photos > 0 {
            // v0.8.131 (F-P11 rule 5): the SUBSET that actually left, never the batch that was attempted.
            record.photos = left.len().max(1);
            record.name = format!("{} photos", record.photos);
        } else if let Some(photo) = record.outcome.get().and_then(|sent| sent.left.first()) {
            record.subject = photo.subject.clone(); // half a pair isn't the pair
        }
        let left: HashSet<&str> = left.iter().map(String::as_str).collect();
        let (stay, back): (Vec<ParkedStep>, Vec<ParkedStep>) =
            std::mem::take(&mut record.steps).into_iter().partition(|s| left.contains(&*s.key.name));
        record.steps = stay;
        self.returning.extend(back);
    }

    /// R14: the bin check can ask about this delete at the next quiet second. A record that has already
    /// gone, because nothing left or Ctrl+Z has taken it, has nothing to ask.
    pub(crate) fn note_unconfirmed(&mut self, seq: u64) {
        if let Some(record) = self.deletes.iter_mut().find(|r| r.seq == seq) {
            record.unconfirmed = true;
        }
    }

    /// R14: what the bin check has to look at, once each. A record Ctrl+Z has taken isn't here (R14's "a
    /// Recover removes its seq from the pending set"), and neither is its file by then.
    pub(crate) fn take_bin_asks(&mut self) -> Vec<crate::file_queue::BinAsk> {
        self.deletes.iter_mut().filter(|r| r.unconfirmed).filter_map(|record| {
            record.unconfirmed = false;
            let sent = record.outcome.get()?;
            Some(crate::file_queue::BinAsk { seq: record.seq, op_time: sent.op_time, files: sent.files.clone() })
        }).collect()
    }

    /// R14: the bin check found `missing` isn't in the bin. The record shrinks to what can come back, or
    /// goes, through the same settling a job's report has, with the steps of a photo that stayed sent
    /// back. `None`: Ctrl+Z has taken the record since the check started, so the file it couldn't find
    /// is back in the folder, and nothing is wrong.
    pub(crate) fn settle_not_in_bin(&mut self, seq: u64, missing: Vec<PathBuf>) -> Option<NotInBin> {
        let record = self.deletes.iter_mut().find(|r| r.seq == seq)?;
        let outcome = record.outcome.clone();
        let sent = outcome.get()?;
        record.not_in_bin.extend(missing);
        let dir = record.dir.clone();
        let gone: HashSet<&PathBuf> = record.not_in_bin.iter().collect();
        let (mut subjects, mut left) = (Vec::new(), Vec::new());
        for photo in &sent.left {
            let (out, kept): (Vec<&PathBuf>, Vec<&PathBuf>) = photo.files.iter().partition(|f| gone.contains(f));
            if kept.is_empty() {
                subjects.push(photo.subject.clone());
                continue;
            }
            left.push(photo.name.clone());
            subjects.extend(out.iter().map(|f| file_name_lossy(f)));
        }
        let record_gone = sent.files.iter().all(|f| gone.contains(f));
        self.settle_delete(seq, !record_gone, &left);
        Some(NotInBin { dir, subjects, record_gone })
    }

    /// Empty ./Rejected recycled the moved files, so nothing can come back from that folder. The stamps
    /// that went, for the rows that offered them.
    pub(crate) fn drop_moves_in(&mut self, folder: &str) -> Vec<u64> {
        self.drop_moves_in_through(folder, u64::MAX)
    }

    /// A Library completion may be drained after the person made another move in the photo view.
    pub(crate) fn drop_moves_in_through(&mut self, folder: &str, through: u64) -> Vec<u64> {
        let gone = self.moves.iter().filter(|m| m.folder == folder && m.seq <= through).map(|m| m.seq).collect();
        self.moves.retain(|m| m.folder != folder || m.seq > through);
        gone
    }

    /// The delete Ctrl+Z can answer with the "another folder" sentence, while it hasn't said so yet.
    /// Asked only when no arm is live, so a delete here means one in another folder.
    pub(crate) fn nudge_seq(&self) -> Option<u64> {
        self.deletes.last().filter(|_| !self.nudged).map(|r| r.seq)
    }

    /// Ctrl+Z with no arm live: the delete to answer about, once.
    pub(crate) fn nudge_once(&mut self) -> Option<u64> {
        let nudge = self.nudge_seq();
        self.nudged = true;
        nudge
    }

    /// A take-out lands from the list on screen, without any photo on its way back, and a landing keeps
    /// only the steps whose photo it lists. So their steps sit this landing out, until the reread that
    /// lists their photo ([`Self::release_returning`]).
    pub(crate) fn hold_returning(&mut self) -> Vec<ParkedStep> {
        std::mem::take(&mut self.returning)
    }

    pub(crate) fn release_returning(&mut self, held: Vec<ParkedStep>) {
        self.returning.extend(held);
    }

    /// The newest undo step still on its way back with its photo (R8).
    pub(crate) fn newest_returning(&self) -> Option<u64> {
        let on_the_way = self.on_the_way.iter().flat_map(|(_, steps)| steps);
        self.returning.iter().chain(on_the_way).map(|s| s.seq).max()
    }
}

/// v0.8.37 (FIX B) — the same-key rating-clear decision, isolated so the KEYBOARD number-key dispatch
/// is the ONLY caller. Pressing the number key of the shot's CURRENT rating clears it to 0 (a
/// toggle); any other key sets normally. `0` never toggles (it is already the cleared state and no
/// "0" key denotes a star). `enabled` is the live "Press current rating again to clear" setting.
/// Applied where the keystroke computes its target — NOT inside `on_set_rating` — so EXIF-star
/// clicks, the immersive cull card, and context-menu stars keep plain set semantics.
pub(crate) fn same_key_clear_target(pressed: i32, current: i32, enabled: bool) -> i32 {
    if enabled && pressed != 0 && pressed == current {
        0
    } else {
        pressed
    }
}

/// Normalise a Windows path for tolerant comparison: lowercase, forward→back slashes, trailing
/// separators trimmed. The Recycle Bin records a file's original location via the shell
/// (`SCID_ORIGINAL_LOCATION`), which can differ from our stored path only in case / separator form —
/// never in meaning — so this is a safe equality key on Windows (a case-insensitive filesystem).
#[cfg(any(windows, test))]
pub(crate) fn norm_win_path(p: &Path) -> String {
    let mut s = p.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    while s.len() > 1 && s.ends_with('\\') {
        s.pop();
    }
    s
}

/// R10 (Delete round, 3 November; CS-47): a bin item with its whole file name. The crate reads `name`
/// from the shell's display name, which drops the extension under Windows' default "Hide extensions
/// for known file types". Then the item's original path would never match the file we sent, and a
/// restore would bring it back with no extension. `id` is the item's `$R` file in the bin, which keeps
/// the extension, so `name` takes it from there when it lacks it. A name that already ends in it (in
/// any case) stays, and so does a file with no extension.
#[cfg(any(windows, test))]
pub(crate) fn bin_item_with_whole_name(item: &trash::TrashItem) -> trash::TrashItem {
    let mut item = item.clone();
    if let Some(ext) = Path::new(&item.id).extension() {
        let ends_in_it = Path::new(&item.name).extension().is_some_and(|e| e.eq_ignore_ascii_case(ext));
        if !ends_in_it {
            item.name.push(".");
            item.name.push(ext);
        }
    }
    item
}

/// v0.8.37 (FIX A1) — pure bin-item matcher (no bin I/O, so unit-testable with synthetic items).
/// From every item currently in the Recycle Bin, pick the ones that recover our just-deleted shot: a
/// bin item matches an `original` path when their normalised full original paths are equal AND it was
/// deleted at/after our op time (a small slack absorbs the shell's whole-second timestamp). When
/// several bin items share an original path (the same name deleted repeatedly), the NEWEST
/// (max `time_deleted`) wins — that is the one we just sent. Returns at most one item per original,
/// in `originals` order. (Unused on macOS until `os_limited` lands, but compiles — pure `TrashItem`
/// logic; kept ungated so the Windows `recover_tests` still reference it.)
///
/// R10: every item is read with its whole name ([`bin_item_with_whole_name`]), and the items returned
/// carry it, so the restore that follows puts each file back under its real name.
#[cfg(any(windows, test))]
pub(crate) fn match_recycled_items(
    bin: &[trash::TrashItem],
    originals: &[PathBuf],
    op_time: i64,
) -> Vec<trash::TrashItem> {
    const SLACK_SECS: i64 = 3; // the shell stores whole seconds; our op_time can be finer / skewed
    let bin: Vec<trash::TrashItem> = bin.iter().map(bin_item_with_whole_name).collect();
    let mut out = Vec::new();
    for orig in originals {
        let want = norm_win_path(orig);
        let best = bin
            .iter()
            .filter(|it| it.time_deleted >= op_time - SLACK_SECS && norm_win_path(&it.original_path()) == want)
            .max_by_key(|it| it.time_deleted);
        if let Some(it) = best {
            out.push(it.clone());
        }
    }
    out
}

/// v0.8.131 (F-P11 rule 3): RECORD TIGHTENING. A file that is missing after a delete is not
/// necessarily a file WE recycled — an external actor (a sync client, another app, the user) can
/// remove one in the same beat. Writing a DeleteRecord for it would offer a Recover that cannot
/// work.
///
/// So the missing set is confirmed against the bin itself, through the same op-time-gated matcher
/// the recovery uses. If the bin cannot be listed (a listing can fail) the bare re-stat stands: the
/// pessimistic fallback is the shipped behaviour, not a new risk (`file_queue::FileIo::missing_from_bin`).
///
/// R14 (Delete round): this used to run inside the delete, so the job waited for a listing of the whole
/// bin, and so did a Ctrl+Z behind it. It now runs after the job, at a quiet second, once for a whole
/// burst, on its own thread (`file_queue::BinCheck`), and the record starts from the re-stat. Which also
/// means a file the bypassed bin swallowed (a drive with no bin in effect, a file too big for it) gets
/// the amber line, where it used to be a silent missing Recover. This answers from one listing.
///
/// v0.9.63: unused on macOS. `trash::os_limited` does not exist there (v0.9.7 gated it), and it is not
/// wanted: the Mac arm confirms against the captured `resultingItemURL`s inside `recycle_shot_files`
/// (`mac_confirm_trashed`), which is a stronger answer to the same question than a bin scan. Rule 3 holds
/// on both trunks by different evidence.
#[cfg(any(windows, test))]
pub(crate) fn missing_from_bin(bin: &[trash::TrashItem], recycled: &[PathBuf], op_time: i64) -> Vec<PathBuf> {
    let matched = match_recycled_items(bin, recycled, op_time);
    let found: std::collections::HashSet<String> =
        matched.iter().map(|it| norm_win_path(&it.original_path())).collect();
    let out: Vec<PathBuf> =
        recycled.iter().filter(|p| !found.contains(&norm_win_path(p))).cloned().collect();
    if !out.is_empty() {
        log_event(&format!(
            "delete-recycle: {} of {} missing file(s) are NOT in the bin — something else removed them; they are not recorded for recovery",
            out.len(),
            recycled.len()
        ));
    }
    out
}

/// v0.8.37 (FIX A1) — recover a just-deleted shot's files from the OS Recycle Bin. Lists the bin,
/// matches our recorded originals (`match_recycled_items`), then restores them to their original
/// paths via trash 5.2.6's `os_limited::restore_all` (real on Windows/Linux; macOS lacks os_limited —
/// a pre-port cfg item). A COLLISION (a NEW file now occupies an original path) is never overwritten:
/// `restore_all` aborts the whole batch if ANY original exists, so we pre-partition those out, skip
/// them with an honest note, and still restore the rest (a partial recovery). Returns
/// `(recovered, failed, message)` — the caller rescans UNCONDITIONALLY so the view matches disk
/// whatever the outcome (an emptied bin, a collision, a partial). `name` is the shot's display name,
/// woven into the honest message.
///
/// Language packs (round 2): `name` is the record's own (English) name for the log lines and
/// `shown` is the same subject as the screen says it ([`DeleteRecord::shown_name`]).
///
/// v0.9.7 (Phase 6): gated OFF macOS — the `trash` crate has no `os_limited` there; the graceful Mac
/// arm is the sibling `#[cfg(target_os = "macos")]` definition below.
#[cfg(not(target_os = "macos"))]
pub(crate) fn recover_recycled_files(name: &str, shown: &str, originals: &[PathBuf], op_time: i64) -> (usize, usize, String) {
    let want = originals.len();
    if want == 0 {
        return (0, 0, tr_format!("Nothing to recover for {name}", name = shown));
    }
    let bin = match trash::os_limited::list() {
        Ok(b) => b,
        Err(e) => {
            log_event(&format!("recover: could not read the Recycle Bin ({e})"));
            return (0, want, crate::platform::recover_unavailable_text(shown));
        }
    };
    let matched = match_recycled_items(&bin, originals, op_time);
    if matched.is_empty() {
        log_event(&format!("recover: no matching items in the Recycle Bin for {name} (emptied or purged?)"));
        return (0, want, crate::platform::recover_missing_text(shown));
    }
    // Pre-partition collisions: restore_all aborts the WHOLE batch if ANY original path already
    // exists, so never hand it a colliding item. A collided original is a real file the user must not
    // lose — skip it (never overwrite), restore the rest.
    let mut collided: Vec<String> = Vec::new();
    let mut todo: Vec<trash::TrashItem> = Vec::new();
    for it in matched {
        if it.original_path().exists() {
            collided.push(file_name_lossy(&it.original_path()));
        } else {
            todo.push(it);
        }
    }
    let mut recovered = 0usize;
    // Restore, retrying past any RESIDUAL RestoreCollision (a race between the check above and the
    // move). restore_all restores nothing on a collision, so the retry set = remaining minus the
    // colliding path.
    while !todo.is_empty() {
        let n = todo.len();
        match trash::os_limited::restore_all(todo.clone()) {
            Ok(()) => {
                recovered += n;
                log_event(&format!("recover: restored {n} file(s) for {name}"));
                break;
            }
            Err(trash::Error::RestoreCollision { path, remaining_items }) => {
                collided.push(file_name_lossy(&path));
                todo = remaining_items.into_iter().filter(|e| e.original_path() != path).collect();
            }
            Err(e) => {
                log_event(&format!("recover: restore FAILED for {name} ({e})"));
                break; // the remaining `todo` are counted as failed below
            }
        }
    }
    let failed = want - recovered;
    let msg = if failed == 0 {
        tr_format!("Recovered {name}", name = shown)
    } else {
        recover_partial_text(shown, want, recovered, &collided)
    };
    (recovered, failed, msg)
}

/// Language packs (round 2): a partial recover, both platforms — one counted message per case
/// (English keeps "file(s)" for every count). The colliding names are values, listed as today.
fn recover_partial_text(name: &str, want: usize, recovered: usize, collided: &[String]) -> String {
    if collided.is_empty() {
        tr_plural!(
            want,
            "Recovered {recovered}/{n} file(s) for {name} — see log",
            "Recovered {recovered}/{n} file(s) for {name} — see log",
            recovered = recovered,
            name = name
        )
    } else {
        tr_plural!(
            want,
            "Recovered {recovered}/{n} file(s) for {name} — a file named {names} already exists",
            "Recovered {recovered}/{n} file(s) for {name} — a file named {names} already exists",
            recovered = recovered,
            name = name,
            names = collided.join(", ")
        )
    }
}

/// v0.9.18 (macOS delete-recovery) — the per-file restore DECISION, pure so it unit-tests on any host
/// (the Windows CI gate runs it): the caller reads two disk facts (does the captured Trash path still
/// exist? is the original path now occupied?) and this maps them to an action. Priority: a missing
/// Trash entry dominates (nothing to restore, even if the original slot is also occupied). Compiled on
/// every platform but only WIRED on macOS (Windows restores through the Recycle-Bin backend), so it is
/// dead outside macOS except under `cfg(test)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum MacRestoreOutcome {
    /// The Trash file is present and the original path is free → rename it back.
    Restore,
    /// The Trash file is gone (the user emptied the Trash) → nothing to restore.
    TrashGone,
    /// A NEW file now occupies the original path → never overwrite; skip as failed.
    Occupied,
}

/// Pure fold for [`MacRestoreOutcome`] — see its docs for the priority rule.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn mac_restore_outcome(trash_exists: bool, original_exists: bool) -> MacRestoreOutcome {
    if !trash_exists {
        MacRestoreOutcome::TrashGone
    } else if original_exists {
        MacRestoreOutcome::Occupied
    } else {
        MacRestoreOutcome::Restore
    }
}

/// v0.9.19 (audit YELLOW fix): [`mac_restore_outcome`] is a pre-check — cheap, but it leaves a TOCTOU
/// window between "original path free?" and the actual rename, during which a new file can land at the
/// original path and get silently clobbered by a plain `rename(2)` (POSIX rename REPLACES an existing
/// destination). The real restore now calls macOS's `renamex_np(..., RENAME_EXCL)`, which refuses the
/// rename atomically if the destination exists — this maps the errno that call leaves behind (via
/// `std::io::Error::last_os_error()`) into the action the caller takes. Pure so it unit-tests everywhere,
/// including the Windows CI gate; the real FFI call site is the macOS-only `atomic_restore_rename` below.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum RenamexFailure {
    /// `EEXIST`: RENAME_EXCL fired exactly as designed — the destination is occupied. Refuse, never
    /// overwrite (the honest collision path — same outcome as `MacRestoreOutcome::Occupied`).
    Occupied,
    /// `ENOTSUP` / `EINVAL`: this volume's filesystem doesn't implement RENAME_EXCL (older or network
    /// filesystems). Fall back to a plain rename — strictly no worse than the pre-fix status quo.
    Unsupported,
    /// Any other errno — a genuine I/O fault, carried through for the log line.
    Other(i32),
}

/// Pure errno → [`RenamexFailure`] classifier — see its docs for the priority rule. Takes a bare `i32`
/// rather than `libc::EEXIST` etc.: `libc` is a `target.'cfg(target_os = "macos")'` dependency in this
/// crate's Cargo.toml (Windows doesn't link it), so this — like [`mac_restore_outcome`] above — is
/// compiled and tested on every host. The literals are Darwin's real `<sys/errno.h>` values (stable ABI
/// constants), matched against the real `libc::renamex_np` errno in [`atomic_restore_rename`] below.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn map_renamex_errno(errno: i32) -> RenamexFailure {
    const EEXIST: i32 = 17;
    const EINVAL: i32 = 22;
    const ENOTSUP: i32 = 45;
    if errno == EEXIST {
        RenamexFailure::Occupied
    } else if errno == ENOTSUP || errno == EINVAL {
        RenamexFailure::Unsupported
    } else {
        RenamexFailure::Other(errno)
    }
}

/// v0.9.18 — compose the Mac Recover toast from the per-file tallies (pure; the caller does the I/O).
/// Mirrors the Windows recover message: a full restore is the plain success line; a whole-shot Trash
/// miss (every file gone → the user emptied the Trash) routes the honest `recover_missing_text`; a
/// collision names the occupying file; any other partial says "see log". Wired on macOS and pinned by
/// the tests on every host, so it is compiled for those two only.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn mac_recover_message(name: &str, want: usize, recovered: usize, gone: usize, collided: &[String]) -> String {
    if want > 0 && recovered == want {
        tr_format!("Recovered {name}", name = name)
    } else if want > 0 && recovered == 0 && gone == want {
        // Every file's Trash entry is gone — the user emptied the Trash.
        crate::platform::recover_missing_text(name)
    } else {
        recover_partial_text(name, want, recovered, collided)
    }
}

/// macOS arm (v0.9.18, delete-recovery; rename hardened v0.9.19): restore a just-deleted shot's files
/// from the Trash by renaming each captured in-Trash URL straight back to its original path — the EXACT
/// restore the `trash` crate never provided on macOS (`os_limited` is absent there, which is why this
/// used to degrade to the honest "unavailable" toast). `pairs` are the (original, in-Trash) pairs
/// captured by the Mac `recycle_shot_files`; `originals` is the full deleted set (its length is `want`,
/// so a file that was trashed WITHOUT a captured URL — the pathological no-resulting-URL case — is
/// correctly counted as an un-restored failure). Per-file outcomes come from [`mac_restore_outcome`]: a
/// missing Trash entry (emptied Trash) is skipped, and the rest attempt a restore. The contract "an
/// occupied original is NEVER overwritten" is now enforced AT THE RENAME ITSELF, not just by the
/// pre-check: the restore uses [`atomic_restore_rename`] (`renamex_np(..., RENAME_EXCL)`), which refuses
/// atomically if a file has raced into the original path since `mac_restore_outcome` looked — closing the
/// TOCTOU window a plain `rename(2)` (which REPLACES an existing destination) left open. A filesystem
/// that doesn't support RENAME_EXCL falls back to the pre-fix plain rename (status quo, no worse; logged
/// once). Returns `(recovered, failed, message)`; the caller rescans UNCONDITIONALLY so the view matches
/// disk whatever the outcome.
#[cfg(target_os = "macos")]
pub(crate) fn recover_recycled_files(name: &str, originals: &[PathBuf], pairs: &[(PathBuf, PathBuf)]) -> (usize, usize, String) {
    let want = originals.len();
    if want == 0 {
        return (0, 0, tr_format!("Nothing to recover for {name}", name = name));
    }
    let mut recovered = 0usize;
    let mut gone = 0usize;
    let mut collided: Vec<String> = Vec::new();
    for (orig, trash) in pairs {
        match mac_restore_outcome(trash.exists(), orig.exists()) {
            MacRestoreOutcome::Restore => match atomic_restore_rename(trash, orig) {
                Ok(()) => {
                    recovered += 1;
                    log_event(&format!("recover (macOS): restored {}", orig.display()));
                }
                Err(RestoreRenameError::Occupied) => {
                    // RENAME_EXCL refused the rename: a file raced into the original path AFTER the
                    // pre-check above (the TOCTOU window this fix closes) — never overwrite it.
                    collided.push(file_name_lossy(orig));
                    log_event(&format!(
                        "recover (macOS): FAILED {} (RENAME_EXCL refused — a file already occupies the original path — not overwritten)",
                        orig.display()
                    ));
                }
                Err(RestoreRenameError::Io(e)) => {
                    // Same volume (the Trash sits on the file's own volume), so a rename failure here is
                    // an unexpected I/O fault — count it failed, log the reason, keep going.
                    log_event(&format!("recover (macOS): FAILED {} (rename: {e})", orig.display()));
                }
            },
            MacRestoreOutcome::TrashGone => {
                gone += 1;
                log_event(&format!("recover (macOS): FAILED {} (no longer in the Trash)", orig.display()));
            }
            MacRestoreOutcome::Occupied => {
                collided.push(file_name_lossy(orig));
                log_event(&format!(
                    "recover (macOS): FAILED {} (a file already occupies the original path — not overwritten)",
                    orig.display()
                ));
            }
        }
    }
    let failed = want - recovered;
    let msg = mac_recover_message(name, want, recovered, gone, &collided);
    (recovered, failed, msg)
}

/// The failure half of [`atomic_restore_rename`]'s result — distinguishes the honest "refused, never
/// overwritten" collision from a genuine I/O fault so the caller can count/log them differently.
#[cfg(target_os = "macos")]
enum RestoreRenameError {
    /// `RENAME_EXCL` refused: the destination exists (whether pre-existing or raced-in since the caller's
    /// pre-check).
    Occupied,
    /// Any other failure — surfaced as the `io::Error` the caller logs.
    Io(std::io::Error),
}

/// v0.9.19 (audit YELLOW fix): the Recover restore used to be check-then-act — [`mac_restore_outcome`]
/// checks `orig.exists()`, THEN a plain `std::fs::rename` runs, and POSIX `rename(2)` REPLACES an
/// existing destination — so a file that raced into `orig` in that window was silently clobbered, in
/// direct contradiction of this module's own "never overwrite" contract. This makes the rename itself
/// refuse an occupied destination via macOS's `renamex_np(..., RENAME_EXCL)`: atomic, so there is no gap
/// between "is it free?" and "take it" for a racing writer to land in. `RENAME_EXCL` is the modern
/// (10.12+) BSD rename-flags extension; `libc` already binds both the function and the flag (used the
/// same way `claim_primary_instance` in process_life.rs calls `libc::flock` — a thin,
/// audited FFI call rather than a hand-rolled `extern "C"` block).
///
/// - Success (`0`) → restored.
/// - `EEXIST` → [`RestoreRenameError::Occupied`] — the honest refusal, never overwrite.
/// - `ENOTSUP` / `EINVAL` (the destination volume doesn't implement `RENAME_EXCL` — some network or
///   older filesystems) → fall back to the pre-fix plain `std::fs::rename`, logged once. Strictly no
///   worse than the status quo before this fix; still exposed to the same pre-existing TOCTOU window on
///   those volumes only.
/// - Any other errno → [`RestoreRenameError::Io`], carrying the raw OS error for the caller's log line.
/// - A NUL byte in either path (CString conversion failure — not producible by a real macOS path, since
///   the filesystem itself forbids embedded NULs, but handled rather than assumed) → treated as a failed
///   restore, logged, never attempts the syscall.
#[cfg(target_os = "macos")]
fn atomic_restore_rename(trash: &Path, orig: &Path) -> Result<(), RestoreRenameError> {
    use std::ffi::CString;
    use std::io::{Error, ErrorKind};

    let make_cstr = |p: &Path, which: &str| {
        CString::new(p.as_os_str().as_encoded_bytes())
            .map_err(|_| Error::new(ErrorKind::InvalidInput, format!("NUL byte in {which} path: {}", p.display())))
    };
    let from = make_cstr(trash, "trash").map_err(RestoreRenameError::Io)?;
    let to = make_cstr(orig, "original").map_err(RestoreRenameError::Io)?;

    let rc = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if rc == 0 {
        return Ok(());
    }
    let errno = Error::last_os_error().raw_os_error().unwrap_or(0);
    match map_renamex_errno(errno) {
        RenamexFailure::Occupied => Err(RestoreRenameError::Occupied),
        RenamexFailure::Unsupported => {
            log_event("recover (macOS): RENAME_EXCL unsupported — fallback rename");
            std::fs::rename(trash, orig).map_err(RestoreRenameError::Io)
        }
        RenamexFailure::Other(e) => Err(RestoreRenameError::Io(Error::from_raw_os_error(e))),
    }
}

/// The final path component as a lossy String (empty when there is none) — used for honest collision
/// messages in both recover arms (`recover_recycled_files`).
pub(super) fn file_name_lossy(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(test)]
#[path = "delete_bin_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "delete_bin_card_tests.rs"]
mod card_tests;
