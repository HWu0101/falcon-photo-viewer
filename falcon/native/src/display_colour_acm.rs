//! Windows applies the compatibility flags once, to the executable. The profile and the
//! validity of the cached DC answer are separate questions for each display.
use super::{DisplayColorMode, Exemption, GdiMiss, gdi_profile, DisplayHint, log_event};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use winreg::{RegKey, enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE}};

const LAYERS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const ON: &str = "TRANSFORMLEGACYCOLORMANAGED";
const OFF: &str = "DISABLETRANSFORMLEGACYCOLORMANAGED";

fn contains(flags: &str, token: &str) -> bool {
    flags.split_whitespace().any(|s| s.eq_ignore_ascii_case(token))
}

pub(super) fn legacy_tick(flags: &str) -> bool {
    contains(flags, ON) && !contains(flags, OFF)
}

pub(super) fn enable_legacy(flags: &str) -> String {
    if legacy_tick(flags) {
        return flags.to_owned();
    }
    let mut words: Vec<_> = flags.split_whitespace().filter(|s| !s.eq_ignore_ascii_case(OFF)).collect();
    if words.is_empty() {
        words.push("~");
    }
    if !contains(flags, ON) {
        words.push(ON);
    }
    words.join(" ")
}

// Registry value names are case-insensitive. Query the full native path directly, without
// enumerating other applications or converting the path to a lossy string.
fn flags_at(key: &RegKey, exe: &Path) -> io::Result<Option<String>> {
    match key.get_value(exe) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(super) fn key_has_tick(key: &RegKey, exe: &Path) -> io::Result<bool> {
    Ok(flags_at(key, exe)?.is_some_and(|s| legacy_tick(&s)))
}

pub(super) fn write_legacy_tick<T>(
    key: &RegKey, exe: &Path, remember: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    let old = flags_at(key, exe)?;
    let merged = enable_legacy(old.as_deref().unwrap_or_default());
    let changed = old.as_ref() != Some(&merged);
    if changed {
        key.set_value(exe, &merged)?;
    }
    let result = key_has_tick(key, exe).and_then(|enabled| {
        if !enabled {
            return Err(io::Error::other("Falcon colour setting did not persist"));
        }
        remember()
    });
    // No restart promise without a durable target. Keep any intervening external edit.
    if result.is_err() && changed && flags_at(key, exe).ok().flatten().as_ref() == Some(&merged) {
        if let Some(flags) = old {
            key.set_value(exe, &flags)?;
        } else {
            key.delete_value(exe)?;
        }
    }
    result
}

pub(crate) struct ColourStartup {
    exe: PathBuf,
    pub(crate) tick: bool,
}

pub(crate) fn colour_startup() -> &'static ColourStartup {
    static START: OnceLock<ColourStartup> = OnceLock::new();
    START.get_or_init(|| {
        let exe = std::env::current_exe().unwrap_or_default();
        let mut tick = false;
        for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let Ok(key) = RegKey::predef(hive).open_subkey(LAYERS) else { continue };
            let Ok(Some(flags)) = flags_at(&key, &exe) else { continue };
            if contains(&flags, OFF) || legacy_tick(&flags) {
                tick = legacy_tick(&flags);
                break;
            }
        }
        ColourStartup { exe, tick }
    })
}

pub(super) fn offer_acm(mode: Option<DisplayColorMode>, tick: bool, exe: &Path, pressed: bool) -> bool {
    !tick && !pressed && mode.is_some_and(DisplayColorMode::windows_manages_colour)
        && !exe.as_os_str().is_empty()
        && !exe.iter().any(|part| part.eq_ignore_ascii_case("WindowsApps"))
}

// All sections and both warning surfaces lose the action together. Only sections that
// offered it at the press carry the persistent restart line.
static PRESSED: OnceLock<BTreeSet<String>> = OnceLock::new();

pub(crate) fn colour_action(key: &str, mode: Option<DisplayColorMode>) -> (bool, bool) {
    if mode.is_none() && PRESSED.get().is_none() { return (false, false); }
    let start = colour_startup();
    colour_action_for(key, mode, start.tick, &start.exe, PRESSED.get())
}

pub(crate) fn colour_action_for(
    key: &str, mode: Option<DisplayColorMode>, tick: bool, exe: &Path, pressed: Option<&BTreeSet<String>>,
) -> (bool, bool) {
    let offered = offer_acm(mode, tick, exe, pressed.is_some());
    (offered, pressed.is_some_and(|keys| keys.contains(key)))
}

#[derive(Debug)]
pub(crate) enum LegacyRead {
    Profile(PathBuf),
    Stub,
    Failed,
}

#[derive(Clone, Copy, Default)]
enum LegacyBaseline {
    #[default]
    Unseen,
    Sdr,
    ManagedProfile,
    ManagedStub,
    Stale,
}

#[derive(Default)]
pub(super) struct LegacyHistory {
    baseline: LegacyBaseline,
    reported: bool,
}

impl LegacyHistory {
    pub(super) fn observe(&mut self, tick: bool, mode: DisplayColorMode, read: &LegacyRead) -> Exemption {
        use LegacyBaseline::*;
        let managed = mode.windows_manages_colour();
        if tick && mode != DisplayColorMode::Unknown {
            // A stub already seen under managed colour means the option had no effect.
            // After an SDR start the first managed read can still be the cached SDR
            // answer, even if it is a stub. Only a restart can resolve that crossing.
            self.baseline = match (self.baseline, managed, read) {
                (Unseen, false, _) => Sdr,
                (Unseen, true, LegacyRead::Profile(_)) => ManagedProfile,
                (Unseen | ManagedProfile, true, LegacyRead::Stub) => ManagedStub,
                (Sdr, true, _) | (ManagedProfile, false, _) => Stale,
                (prior, _, _) => prior,
            };
        }
        if matches!(self.baseline, Stale) {
            return Exemption::Restart;
        }
        match (managed, tick, read) {
            (true, true, LegacyRead::Profile(_)) if !matches!(self.baseline, ManagedStub) => Exemption::Yes,
            // A temporary read failure cannot undo an exemption already
            // confirmed in managed mode. Keep the association available and
            // withhold the alternative until Windows supplies it again.
            (true, true, LegacyRead::Failed) if matches!(self.baseline, ManagedProfile) => Exemption::Yes,
            (true, true, LegacyRead::Failed) | (true, false, LegacyRead::Profile(_)) => Exemption::Uncertain,
            _ => Exemption::No,
        }
    }
}

pub(crate) fn legacy_answer(key: &str, hint: &DisplayHint, mode: DisplayColorMode) -> (Exemption, LegacyRead) {
    static HISTORY: Mutex<BTreeMap<String, LegacyHistory>> = Mutex::new(BTreeMap::new());
    let tick = colour_startup().tick;
    if !tick && !mode.windows_manages_colour() {
        return (Exemption::No, LegacyRead::Failed);
    }
    let read = match gdi_profile(hint) {
        Ok(path) => LegacyRead::Profile(path),
        Err(GdiMiss::SystemDefault(_)) => LegacyRead::Stub,
        Err(_) => LegacyRead::Failed,
    };
    let mut map = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    let history = map.entry(key.to_owned()).or_default();
    let e = history.observe(tick, mode, &read);
    if e == Exemption::Uncertain && !history.reported {
        history.reported = true;
        log_event(if tick {
            "display colour: legacy ICC enabled at start but the display DC query failed, assuming Windows manages colour"
        } else {
            "display colour: display DC returned a profile without legacy ICC at start, assuming Windows manages colour"
        });
    }
    (e, read)
}

// An exempt process gets the generated profile even from the modern STANDARD query.
// Read only the association for the one active monitor on this GDI source. A cloned
// source can expose several monitors with distinct defaults: never guess which one.
fn monitor_class_key(device: &str) -> Option<String> {
    use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICEW, EnumDisplayDevicesW};
    use windows::core::PCWSTR;
    let wide: Vec<_> = device.encode_utf16().chain([0]).collect();
    let mut found = None;
    for i in 0.. {
        let mut monitor = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(PCWSTR(wide.as_ptr()), i, &mut monitor, 0) }.as_bool() {
            break;
        }
        if !monitor.StateFlags.contains(DISPLAY_DEVICE_ACTIVE) { continue; }
        if found.is_some() { return None; }
        let end = monitor.DeviceKey.iter().position(|&c| c == 0)?;
        let key = String::from_utf16(&monitor.DeviceKey[..end]).ok()?;
        let (prefix, number) = key.rsplit_once('\\')?;
        let class = prefix.rsplit('\\').next()?;
        if !class.eq_ignore_ascii_case("{4d36e96e-e325-11ce-bfc1-08002be10318}")
            || number.is_empty() || !number.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        found = Some(format!(r"{class}\{number}"));
    }
    found
}

// The last entry in the selected ICMProfile list is the STANDARD default, even
// under HDR. Neither the other scope nor an earlier entry is a safe substitute.
pub(super) fn associated_profile(
    per_user: Option<u32>, read: impl FnOnce(bool) -> Option<winreg::RegValue>,
    directory: &Path, exists: impl FnOnce(&Path) -> bool,
) -> Option<PathBuf> {
    use winreg::enums::{REG_MULTI_SZ, REG_SZ};
    let value = read(per_user == Some(1))?;
    if !matches!(value.vtype, REG_MULTI_SZ | REG_SZ) || value.bytes.len() % 2 != 0 { return None; }
    let wide: Vec<_> = value.bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    let names = String::from_utf16(&wide).ok()?;
    let names = names.trim_end_matches('\0');
    if names.contains("\0\0") || (value.vtype == REG_SZ && names.contains('\0')) { return None; }
    let name = names.rsplit('\0').next()?;
    // Windows stores a filename. Reject a path that could redirect the lookup.
    if Path::new(name).file_name()? != name { return None; }
    let path = directory.join(name);
    exists(&path).then_some(path)
}

pub(crate) fn monitor_association(hint: &DisplayHint) -> Option<PathBuf> {
    let suffix = monitor_class_key(hint.device.as_deref().filter(|s| !s.is_empty())?)?;
    let user = RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!(
        r"Software\Microsoft\Windows NT\CurrentVersion\ICM\ProfileAssociations\Display\{suffix}"));
    let scope = match &user {
        Ok(key) => match key.get_value("UsePerUserProfiles") {
            Ok(n) => Some(n),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => return None,
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    associated_profile(scope, |per_user| {
        let key = if per_user {
            user.ok()?
        } else {
            RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(format!(
                r"SYSTEM\CurrentControlSet\Control\Class\{suffix}")).ok()?
        };
        key.get_raw_value("ICMProfile").ok()
    }, &super::colour_directory()?, Path::is_file)
}

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub(crate) struct ColourTarget {
    pub(crate) key: String,
    pub(crate) unit_id: Option<String>,
}

impl ColourTarget {
    pub(crate) fn matches(&self, key: &str, unit: Option<&str>) -> bool {
        self.key == key && !super::display_entry_unit_conflict(self.unit_id.as_deref(), unit)
    }
}

pub(crate) fn colour_target_path() -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    colour_startup().exe.to_string_lossy().to_lowercase().hash(&mut hash);
    Some(super::config_dir()?.join(format!("colour-restart-{:016x}.json", hash.finish())))
}

/// Check the startup choice before waiting for a display or asking for its profile.
/// Clearing the option cancels the request even if that display is disconnected.
pub(crate) fn read_colour_target(path: &Path, tick: bool) -> Option<ColourTarget> {
    let target = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if tick {
        return Some(target);
    }
    if std::fs::remove_file(path).is_err() {
        log_event("display colour: could not remove the restart mark");
    }
    None
}

pub(super) fn remember_colour_target(path: &Path, target: &ColourTarget) -> io::Result<&'static str> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    super::write_atomic(path, &serde_json::to_vec(target)?)?;
    Ok(crate::i18n::tr("Restart Falcon to let it manage its own colour."))
}

/// All presses arrive serially on the UI thread. Old notices can never retarget
/// a successful press, and a failed attempt leaves every eligible row available.
pub(super) fn press_once(
    pressed: &OnceLock<BTreeSet<String>>, key: &str, offered: BTreeSet<String>,
    save: impl FnOnce() -> io::Result<&'static str>,
) -> io::Result<Option<&'static str>> {
    if pressed.get().is_some() || !offered.contains(key) {
        return Ok(None);
    }
    let msg = save()?;
    let _ = pressed.set(offered);
    Ok(Some(msg))
}

// No test can open the real key for writing, even via the application callback.
#[cfg(test)]
fn user_layers() -> io::Result<RegKey> {
    Err(io::ErrorKind::PermissionDenied.into())
}

#[cfg(not(test))]
fn user_layers() -> io::Result<RegKey> {
    Ok(RegKey::predef(HKEY_CURRENT_USER).create_subkey(LAYERS)?.0)
}

pub(crate) fn press_colour_action(key: &str, offered: BTreeSet<String>) -> io::Result<Option<&'static str>> {
    press_once(&PRESSED, key, offered, || {
        let path = colour_target_path().ok_or_else(|| io::Error::other("no settings directory"))?;
        let target = ColourTarget { key: key.to_owned(), unit_id: super::display_unit_id(key) };
        write_legacy_tick(&user_layers()?, &colour_startup().exe, || remember_colour_target(&path, &target))
    })
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum FollowUp { Wait, Kept { srgb: bool }, Applied, DidNotTake, Failed }

pub(crate) fn follow_up(
    mode: DisplayColorMode, e: Exemption, read: &LegacyRead,
    saved: &super::DisplayColor, detect: impl FnOnce() -> bool,
) -> FollowUp {
    if !mode.windows_manages_colour() || e == Exemption::Restart {
        return FollowUp::Wait;
    }
    match read {
        LegacyRead::Stub => FollowUp::DidNotTake,
        LegacyRead::Profile(_) if e != Exemption::Yes => FollowUp::Wait,
        LegacyRead::Failed if e != Exemption::Yes => FollowUp::Failed,
        _ if saved.gamut != 0 || !saved.auto_srgb => FollowUp::Kept { srgb: saved.gamut == 0 },
        _ if detect() => FollowUp::Applied,
        _ => FollowUp::Failed,
    }
}

pub(crate) fn consume_colour_target(path: &Path, result: FollowUp) -> io::Result<()> {
    if result != FollowUp::Wait {
        std::fs::remove_file(path)?;
    }
    Ok(())
}
