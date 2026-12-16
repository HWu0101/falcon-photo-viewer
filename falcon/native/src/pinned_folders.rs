//! The ordered, profile-wide start-screen pins. Only the durable worker touches the file.
use crate::folder_search::canonical_path;
use crate::support::{
    config_dir, enqueue_write, preserve_corrupt_file, write_atomic, WriteMsg, CONFIG_MAX_BYTES,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{mpsc, OnceLock},
};

pub(crate) mod screen;

const FILE_NAME: &str = "pinned_folders.json";

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    folders: Vec<PathBuf>,
}

fn load_from(path: &Path) -> io::Result<Vec<PathBuf>> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let over_cap = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "pin list exceeds the configuration file size limit",
        )
    };
    if file.metadata()?.len() > CONFIG_MAX_BYTES {
        return Err(over_cap());
    }
    let mut bytes = Vec::new();
    file.take(CONFIG_MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > CONFIG_MAX_BYTES {
        return Err(over_cap());
    }
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    match serde_json::from_slice::<Saved>(&bytes) {
        Ok(saved) if saved.version == 1 => Ok(saved.folders),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported pin list version",
        )),
        Err(_) if preserve_corrupt_file(path).is_some() => Ok(Vec::new()),
        Err(e) => Err(io::Error::new(io::ErrorKind::InvalidData, e)),
    }
}

type Sink<'a> = &'a mut dyn FnMut(&Path, &[u8]) -> io::Result<()>;

fn save_to(path: &Path, folders: Vec<PathBuf>, sink: Sink<'_>) -> io::Result<Vec<PathBuf>> {
    let saved = Saved { version: 1, folders };
    let bytes = serde_json::to_vec_pretty(&saved)?;
    if bytes.len() as u64 > CONFIG_MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "pin list exceeds the configuration file size limit",
        ));
    }
    #[cfg(test)]
    CALLER_WRITES.set(CALLER_WRITES.get() + 1);
    sink(path, &bytes).or_else(|_| sink(path, &bytes))?;
    Ok(saved.folders)
}

/// The tree, search list and saved pin edits identify pins by the same platform rule.
#[derive(Clone, Copy)]
pub(crate) enum PinRule {
    Windows,
    Mac,
    Exact,
}

impl Default for PinRule {
    fn default() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Exact
        }
    }
}

#[derive(PartialEq, Eq, Hash, Clone)]
enum PinKey {
    Windows(Vec<String>),
    Path(PathBuf),
}

impl PinRule {
    fn key(self, path: &Path) -> PinKey {
        match self {
            Self::Windows => PinKey::Windows(
                path.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect(),
            ),
            Self::Mac => PinKey::Path(canonical_path(path)),
            Self::Exact => PinKey::Path(path.to_owned()),
        }
    }

    pub(crate) fn position(self, folders: &[PathBuf], folder: &Path) -> Option<usize> {
        if folders.is_empty() {
            return None;
        }
        let key = self.key(folder);
        folders.iter().position(|p| self.key(p) == key)
    }
}

/// Cached pin membership for tree rows, which test only the paths in view.
#[derive(Clone, Default)]
pub(crate) struct PinKeys {
    rule: PinRule,
    keys: HashSet<PinKey>,
}

impl PinKeys {
    pub(crate) fn new(folders: &[PathBuf], rule: PinRule) -> Self {
        Self { rule, keys: folders.iter().map(|p| rule.key(p)).collect() }
    }

    pub(crate) fn contains(&self, folder: &Path) -> bool {
        !self.keys.is_empty() && self.keys.contains(&self.rule.key(folder))
    }
}

pub(crate) fn is_pinned(folders: &[PathBuf], folder: &Path) -> bool {
    PinRule::default().position(folders, folder).is_some()
}

enum Action {
    List,
    Pin(PathBuf),
    Unpin(PathBuf),
}

pub(crate) struct Request {
    pub(crate) file: PathBuf,
    action: Action,
    reply: mpsc::Sender<Vec<PathBuf>>,
}

impl Request {
    fn transaction(&self, sink: Sink<'_>, rule: PinRule) -> io::Result<Vec<PathBuf>> {
        // Bare starts with no pins do not create a profile directory or a lock file.
        if matches!(self.action, Action::List) && !self.file.try_exists()? {
            return Ok(Vec::new());
        }
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent)?;
        }
        // Lock a permanent sibling: atomic replacement gives the JSON a different file identity.
        // The OS releases the handle (also after a crash); all processes lock this same sibling.
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.file.with_extension("lock"))?;
        lock.lock()?;
        let mut folders = load_from(&self.file)?;
        match &self.action {
            Action::Pin(path) if rule.position(&folders, path).is_none() => folders.push(path.clone()),
            Action::Unpin(path) => {
                let key = rule.key(path);
                let before = folders.len();
                folders.retain(|p| rule.key(p) != key);
                if folders.len() == before {
                    return Ok(folders);
                }
            }
            _ => return Ok(folders),
        }
        save_to(&self.file, folders, sink)
    }

    pub(crate) fn editing(&self) -> bool {
        !matches!(self.action, Action::List)
    }

    pub(crate) fn run(self, sink: Sink<'_>) -> io::Result<()> {
        let result = self.transaction(sink, PinRule::default());
        match result {
            Ok(list) => {
                let _ = self.reply.send(list);
                Ok(())
            }
            Err(_) if matches!(self.action, Action::List) => {
                let _ = self.reply.send(Vec::new());
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}

// If the primary writer could not start, keep pin requests off the interface thread and
// let the normal shutdown barrier wait for every mutation this fallback accepted.
enum FallbackJob {
    Request(Request),
    Flush(mpsc::Sender<()>),
}
static FALLBACK: OnceLock<Option<mpsc::Sender<FallbackJob>>> = OnceLock::new();

pub(crate) fn flush_fallback(timeout: std::time::Duration) -> bool {
    let Some(Some(worker)) = FALLBACK.get() else {
        return true;
    };
    let (ack, done) = mpsc::channel();
    worker.send(FallbackJob::Flush(ack)).is_ok() && done.recv_timeout(timeout).is_ok()
}

#[derive(Clone)]
pub(crate) struct Store {
    file: PathBuf,
}

impl Store {
    #[cfg(test)]
    pub(crate) fn for_file(file: PathBuf) -> Self { Self { file } }

    pub(crate) fn profile() -> Option<Self> {
        config_dir().map(|dir| Self {
            file: dir.join(FILE_NAME),
        })
    }

    fn submit(&self, action: Action) -> mpsc::Receiver<Vec<PathBuf>> {
        let (reply, result) = mpsc::channel();
        let request = Request {
            file: self.file.clone(),
            action,
            reply,
        };
        if let Some(WriteMsg::PinnedFolders(request)) = enqueue_write(WriteMsg::PinnedFolders(request)) {
            // Early boot / writer unavailable. Keep the caller off disk and preserve submission order.
            let worker = FALLBACK.get_or_init(|| {
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new()
                    .name("falcon-pinned-folders".into())
                    .spawn(move || {
                        for job in rx {
                            match job {
                                FallbackJob::Request(request) => {
                                    if let Err(e) = request.run(&mut write_atomic) {
                                        eprintln!("pinned folders: save failed ({e})");
                                    }
                                }
                                FallbackJob::Flush(ack) => {
                                    let _ = ack.send(());
                                }
                            }
                        }
                    })
                    .ok()
                    .map(|_| tx)
            });
            if let Some(worker) = worker {
                let _ = worker.send(FallbackJob::Request(request));
            }
        }
        result
    }

    pub(crate) fn list(&self) -> mpsc::Receiver<Vec<PathBuf>> {
        self.submit(Action::List)
    }
    pub(crate) fn pin(&self, folder: PathBuf) -> mpsc::Receiver<Vec<PathBuf>> {
        self.submit(Action::Pin(folder))
    }
    pub(crate) fn unpin(&self, folder: PathBuf) -> mpsc::Receiver<Vec<PathBuf>> {
        self.submit(Action::Unpin(folder))
    }
}

#[cfg(test)]
thread_local! { static CALLER_WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[cfg(test)]
mod tests;
