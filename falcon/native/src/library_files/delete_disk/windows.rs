use super::RestoreStatus;
use std::{
    collections::HashMap,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Component, Path, PathBuf, Prefix},
};
use windows::{
    core::{Interface, HRESULT, HSTRING, PCWSTR},
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
            E_INVALIDARG, S_OK,
        },
        System::Com::{
            CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
            COINIT_DISABLE_OLE1DDE,
        },
        UI::Shell::{
            BHID_Transfer, FOLDERID_RecycleBinFolder, IShellItem, ITransferSource,
            SHCreateItemFromParsingName, SHGetKnownFolderItem, COPYENGINE_E_ALREADY_EXISTS_FOLDER,
            COPYENGINE_E_ALREADY_EXISTS_NORMAL, COPYENGINE_E_ALREADY_EXISTS_READONLY,
            COPYENGINE_E_ALREADY_EXISTS_SYSTEM, COPYENGINE_E_PATH_NOT_FOUND_SRC,
            COPYENGINE_S_DONT_PROCESS_CHILDREN, KF_FLAG_DEFAULT, SIGDN,
            SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
            TSF_FAIL_EXIST,
        },
    },
};

struct Apartment;
impl Apartment {
    fn enter() -> Option<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .ok()?;
        Some(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn item(path: &Path) -> windows::core::Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None) }
}

fn transfer(parent: &IShellItem) -> windows::core::Result<ITransferSource> {
    unsafe { parent.BindToHandler(None, &BHID_Transfer) }
}

fn display_name(item: &IShellItem, form: SIGDN) -> windows::core::Result<PathBuf> {
    let name = unsafe { item.GetDisplayName(form)? };
    let path = PathBuf::from(OsString::from_wide(unsafe { name.as_wide() }));
    unsafe { CoTaskMemFree(Some(name.0.cast())) };
    Ok(path)
}

// The Shell wants ordinary drive or UNC notation. Confirm the Shell resolved
// the precise file requested, including case in a case-sensitive directory.
fn filesystem_item(path: &Path) -> windows::core::Result<IShellItem> {
    let mut components = path.components();
    let mut visible = match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                PathBuf::from(format!("{}:\\", char::from(letter)))
            }
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                let mut root = OsString::from(r"\\");
                root.push(server);
                root.push(r"\");
                root.push(share);
                PathBuf::from(root)
            }
            _ => return Err(E_INVALIDARG.into()),
        },
        _ => return Err(E_INVALIDARG.into()),
    };
    if !path.is_absolute() {
        return Err(E_INVALIDARG.into());
    }
    for part in components {
        match part {
            Component::Normal(name) => visible.push(name),
            Component::RootDir => {}
            _ => return Err(E_INVALIDARG.into()),
        }
    }
    let parsed = item(&visible)?;
    if display_name(&parsed, SIGDN_FILESYSPATH)? != visible {
        return Err(E_INVALIDARG.into());
    }
    Ok(parsed)
}

pub(super) fn recycle_each(
    paths: &[PathBuf],
    verify: &(dyn Fn(&Path) -> bool + Sync),
    record: &mut dyn FnMut(PathBuf, Option<PathBuf>),
) {
    let Some(_apartment) = Apartment::enter() else {
        return;
    };
    let Ok(bin) = (unsafe {
        SHGetKnownFolderItem::<IShellItem>(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)
    }) else {
        return;
    };
    let mut sources = HashMap::new();
    for path in paths {
        let Some(dir) = path.parent() else { continue };
        let Ok(file) = filesystem_item(path) else {
            continue;
        };
        let source = sources
            .entry(dir)
            .or_insert_with(|| filesystem_item(dir).and_then(|p| transfer(&p)).ok());
        let Some(source) = source else { continue };
        if !verify(path) {
            continue;
        }
        // The typed wrapper turns a successful HRESULT with a null item into an error.
        // Keep the status separate from the optional returned COM reference.
        let mut recycled: Option<IShellItem> = None;
        let status = unsafe {
            (source.vtable().RecycleItem)(
                source.as_raw(),
                file.as_raw(),
                bin.as_raw(),
                TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32,
                (&raw mut recycled).cast(),
            )
        };
        if status.is_ok() {
            let receipt = recycled
                .and_then(|item| display_name(&item, SIGDN_DESKTOPABSOLUTEPARSING).ok())
                .filter(|name| !name.as_os_str().is_empty());
            record(path.clone(), receipt);
        }
    }
}

fn missing(code: HRESULT) -> bool {
    code == ERROR_FILE_NOT_FOUND.to_hresult()
        || code == ERROR_PATH_NOT_FOUND.to_hresult()
        || code == COPYENGINE_E_PATH_NOT_FOUND_SRC
}

pub(super) fn restore(original: &Path, receipt: &Path) -> RestoreStatus {
    let Some(_apartment) = Apartment::enter() else {
        return RestoreStatus::Refused;
    };
    let (Some(dir), Some(name)) = (original.parent(), original.file_name()) else {
        return RestoreStatus::Refused;
    };
    let Ok(destination) = filesystem_item(dir) else {
        return RestoreStatus::Refused;
    };
    let file = match item(receipt) {
        Ok(file) => file,
        Err(e) if missing(e.code()) => return RestoreStatus::Missing,
        Err(_) => return RestoreStatus::Refused,
    };
    let Ok(source) = (unsafe { file.GetParent() }).and_then(|p| transfer(&p)) else {
        return RestoreStatus::Refused;
    };
    let name = HSTRING::from(name);
    let mut moved: Option<IShellItem> = None;
    // The typed wrapper erases the successful HRESULT and requires a returned pointer.
    // The Recycle Bin's provider also uses DONT_PROCESS_CHILDREN for a completed file
    // move. Retain the provider's actual status, and release any returned item normally.
    let code = unsafe {
        (source.vtable().MoveItem)(
            source.as_raw(),
            file.as_raw(),
            destination.as_raw(),
            PCWSTR(name.as_ptr()),
            TSF_FAIL_EXIST.0 as u32,
            (&raw mut moved).cast(),
        )
    };
    if (code == S_OK && moved.is_some()) || code == COPYENGINE_S_DONT_PROCESS_CHILDREN {
        RestoreStatus::Returned
    } else if code == ERROR_FILE_EXISTS.to_hresult()
        || code == ERROR_ALREADY_EXISTS.to_hresult()
        || matches!(
            code,
            COPYENGINE_E_ALREADY_EXISTS_NORMAL
                | COPYENGINE_E_ALREADY_EXISTS_READONLY
                | COPYENGINE_E_ALREADY_EXISTS_SYSTEM
                | COPYENGINE_E_ALREADY_EXISTS_FOLDER
        )
    {
        RestoreStatus::Occupied
    } else if missing(code) {
        RestoreStatus::Missing
    } else {
        RestoreStatus::Refused
    }
}
