//! Read-only FXC stages for the Windows package. The ordinary device cache remains first.
//! A package probe records successful compiler results. Ordinary starts only open the package.
use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};
use core::ffi::CStr;
use parking_lot::Mutex;
use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HMODULE,
        Security::Cryptography::*,
        System::LibraryLoader::{
            GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
            GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        },
    },
};

pub const FILENAME: &str = "falcon-dx12.shaders";
const MAGIC: &[u8; 8] = b"FALCONFX";
const VERSION: u32 = 2;
const LIMIT: u64 = 64 << 20;
type Digest = [u8; 32];
type Entries = BTreeMap<Digest, Arc<[u8]>>;

struct Hash(BCRYPT_HASH_HANDLE);
impl Drop for Hash {
    fn drop(&mut self) {
        unsafe {
            let _ = BCryptDestroyHash(self.0);
        }
    }
}
impl Hash {
    fn new() -> Option<Self> {
        let mut handle = BCRYPT_HASH_HANDLE::default();
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut handle, None, None, 0) }
            .ok()
            .ok()?;
        Some(Self(handle))
    }
    fn add(&self, bytes: &[u8]) -> Option<()> {
        unsafe { BCryptHashData(self.0, bytes, 0) }.ok().ok()
    }
    fn finish(self) -> Option<Digest> {
        let mut digest = [0; 32];
        unsafe { BCryptFinishHash(self.0, &mut digest, 0) }
            .ok()
            .ok()?;
        Some(digest)
    }
}

/// The capture tool reads the producer's file information from the DLL that owns D3DCompile.
pub(super) fn compiler_path(address: *const ()) -> Option<Vec<u16>> {
    let mut module = HMODULE::default();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    unsafe { GetModuleHandleExW(flags, PCWSTR(address.cast()), &mut module) }.ok()?;
    let mut path = vec![0u16; 32768];
    let n = unsafe { GetModuleFileNameW(Some(module), &mut path) } as usize;
    if n == 0 || n >= path.len() {
        return None;
    }
    path.truncate(n);
    Some(path)
}

pub(super) fn key(
    source: &str,
    name: Option<&CStr>,
    entry: &str,
    target: &str,
    flags: [u32; 2],
) -> Option<Digest> {
    let hash = Hash::new()?;
    hash.add(MAGIC)?;
    hash.add(&VERSION.to_le_bytes())?;
    for word in flags {
        hash.add(&word.to_le_bytes())?;
    }
    hash.add(&[u8::from(name.is_some())])?;
    for field in [
        source.as_bytes(),
        name.map_or(&[][..], CStr::to_bytes),
        entry.as_bytes(),
        target.as_bytes(),
    ] {
        hash.add(&(field.len() as u64).to_le_bytes())?;
        hash.add(field)?;
    }
    hash.finish()
}

struct Table {
    entries: Entries,
    status: Status,
}

#[derive(Clone, Copy)]
pub struct Status {
    pub present: bool,
    pub entries: u32,
    pub refused: u32,
    pub reason: &'static str,
    pub producer_version: Option<[u16; 4]>,
    pub load_time: Option<Duration>,
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8], &'static str> {
    let (head, tail) = input.split_at_checked(len).ok_or("truncated")?;
    *input = tail;
    Ok(head)
}

fn uint(input: &mut &[u8]) -> Result<u32, &'static str> {
    Ok(u32::from_le_bytes(take(input, 4)?.try_into().unwrap()))
}

fn decode(
    mut data: &[u8],
    count: &mut u32,
    producer_version: &mut Option<[u16; 4]>,
) -> Result<Entries, &'static str> {
    if take(&mut data, 8)? != MAGIC {
        return Err("magic");
    }
    if uint(&mut data)? != VERSION {
        return Err("version");
    }
    *count = uint(&mut data)?;
    if *count == 0 || *count > 8192 {
        return Err("count");
    }
    let length = uint(&mut data)? as usize;
    // Packaging checks the executable digest. Neither producer digest affects playback.
    take(&mut data, 64)?;
    let mut version = [0; 4];
    for word in &mut version {
        *word = u16::from_le_bytes(take(&mut data, 2)?.try_into().unwrap());
    }
    *producer_version = Some(version);
    let checksum = take(&mut data, 32)?;
    if length > data.len() {
        return Err("truncated");
    }
    if length != data.len() {
        return Err("length");
    }
    let hash = Hash::new().ok_or("hash")?;
    hash.add(data).ok_or("hash")?;
    if hash.finish().as_ref().map(Digest::as_slice) != Some(checksum) {
        return Err("checksum");
    }
    let mut entries = Entries::new();
    for _ in 0..*count {
        let key = take(&mut data, 32)?.try_into().unwrap();
        let len = uint(&mut data)? as usize;
        let code = take(&mut data, len)?;
        if !code.starts_with(b"DXBC") {
            return Err("bytecode");
        }
        if entries.insert(key, Arc::from(code)).is_some() {
            return Err("duplicate");
        }
    }
    if !data.is_empty() {
        return Err("length");
    }
    Ok(entries)
}

impl Table {
    fn load() -> Self {
        let mut status = Status {
            present: false,
            entries: 0,
            refused: 0,
            reason: "absent",
            producer_version: None,
            load_time: None,
        };
        let mut count = 0;
        let mut start = None;
        let result = (|| {
            let path = std::env::current_exe()
                .map_err(|_| "read")?
                .with_file_name(FILENAME);
            start = LOGGING
                .get()
                .filter(|enabled| enabled())
                .map(|_| Instant::now());
            let file = File::open(path).map_err(|err| {
                if err.kind() == std::io::ErrorKind::NotFound {
                    "absent"
                } else {
                    "read"
                }
            })?;
            status.present = true;
            if file.metadata().map_err(|_| "read")?.len() > LIMIT {
                return Err("size");
            }
            let mut data = Vec::new();
            file.take(LIMIT + 1)
                .read_to_end(&mut data)
                .map_err(|_| "read")?;
            if data.len() as u64 > LIMIT {
                return Err("size");
            }
            decode(&data, &mut count, &mut status.producer_version)
        })();
        let entries = match result {
            Ok(entries) => {
                status.entries = count;
                status.reason = "ok";
                entries
            }
            Err(reason) => {
                status.refused = count;
                status.reason = reason;
                Entries::new()
            }
        };
        status.load_time = start.map(|start| start.elapsed());
        Self { entries, status }
    }
}

static TABLE: OnceLock<Table> = OnceLock::new();
static CAPTURE: OnceLock<Mutex<File>> = OnceLock::new();

static LOGGING: OnceLock<fn() -> bool> = OnceLock::new();

/// Consult the application's Diagnostic setting only when the table first loads.
pub fn observe_load_when(enabled: fn() -> bool) {
    let _ = LOGGING.set(enabled);
}

impl super::Device {
    pub fn shipped_shader_status(&self) -> Status {
        TABLE.get_or_init(Table::load).status
    }
}

/// Only the explicit packaging process opens this output. Each record comes from a successful FXC call.
pub fn capture_to(path: PathBuf) -> std::io::Result<()> {
    let file = File::create_new(path)?;
    CAPTURE
        .set(Mutex::new(file))
        .map_err(|_| std::io::Error::other("shader capture already active"))
}

pub(super) fn wanted() -> bool {
    CAPTURE.get().is_some() || !TABLE.get_or_init(Table::load).entries.is_empty()
}

pub(super) fn lookup(key: &Digest) -> Option<Arc<[u8]>> {
    TABLE.get_or_init(Table::load).entries.get(key).cloned()
}

pub(super) fn record(
    compiler: &super::shader_compilation::CompilerContainer,
    key: Digest,
    shader: &super::CompiledShader,
) {
    let Some(file) = CAPTURE.get() else { return };
    let super::CompiledShader::Fxc(blob) = shader else {
        return;
    };
    let path = compiler
        .capture_path()
        .expect("resolve the packaging compiler");
    let bytes = unsafe {
        core::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())
    };
    let mut file = file.lock();
    file.write_all(&(path.len() as u32).to_le_bytes())
        .and_then(|_| file.write_all(bytemuck::cast_slice(path)))
        .and_then(|_| file.write_all(&key))
        .and_then(|_| file.write_all(&(bytes.len() as u32).to_le_bytes()))
        .and_then(|_| file.write_all(bytes))
        .expect("write packaging shader capture");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Omitting a compiler argument aliases two requests in this row.
    #[test]
    fn shipped_key_distinguishes_every_compiler_argument() {
        let request =
            |text, name, entry, target, flags| key(text, name, entry, target, flags).unwrap();
        let flags = [2048, 0];
        let baseline = request("source", None, "main", "vs_5_1", flags);
        for other in [
            request("sourcE", None, "main", "vs_5_1", flags),
            request("source", Some(c""), "main", "vs_5_1", flags),
            request("source", Some(c"module"), "main", "vs_5_1", flags),
            request("source", None, "Main", "vs_5_1", flags),
            request("source", None, "main", "ps_5_1", flags),
            request("source", None, "main", "vs_5_1", [2049, 0]),
            request("source", None, "main", "vs_5_1", [2048, 1]),
        ] {
            assert_ne!(baseline, other);
        }
    }
}
