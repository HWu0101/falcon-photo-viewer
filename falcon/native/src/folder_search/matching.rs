//! Name matching, search order and immutable snapshots for the Folders panel. No filesystem access.
use super::{
    form::{comparison_form, shown_range},
    walk::folder_key,
    Item, Root,
};
use crate::support::natural_name_cmp;
use falcon_decode::dir_class::Platform;
use std::{
    cmp::Ordering,
    collections::{BTreeSet, HashMap},
    ops::{Deref, Range},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering as AtomicOrdering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

/// The typed text as a folder's whole path ("Go to folder"), or None: it is searched as names.
pub(super) fn whole_path(text: &str) -> Option<PathBuf> {
    whole_path_on(text, Platform::HERE, crate::roll_view::dirs_home)
}

/// `whole_path` under a platform's rules. "~/" ON A MAC (the owner, 7 December 2026, of ""Go to folder" does not
/// understand `~/Pictures`": "fix all 6"): a text that begins with "~/" is the folder under the home folder that the
/// rest names ("~/" alone, the home folder), then taken as a typed absolute path is. The rest is read as typed text
/// under the home folder: its leading slashes are dropped ("~//x" is "~/x"), and a rest with a ".." in it is not a
/// path (a link on the disk can still lead elsewhere, as with any typed path). Without a
/// known home folder (`home`, asked only for such a text; it must start at a root) the text is what it was before:
/// searched as names. Elsewhere, a bare "~", "~name" and a "~" anywhere else are searched as names as before.
fn whole_path_on(text: &str, platform: Platform, home: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    let text = text.trim();
    let path = ['"', '\'']
        .into_iter()
        .find_map(|quote| text.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(text)
        .trim();
    if platform == Platform::MacOs {
        if let Some(rest) = path.strip_prefix("~/").map(|rest| rest.trim_start_matches('/')) {
            let inside = !rest.split('/').any(|piece| piece == "..");
            if let Some(home) = home().filter(|home| inside && home.has_root()) {
                return Some(if rest.is_empty() { home } else { home.join(rest) });
            }
        }
    }
    let bytes = path.as_bytes();
    let drive = matches!(bytes, [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
    let unc = path.strip_prefix(r"\\").is_some_and(|rest| {
        let mut parts = rest.split(['/', '\\']);
        parts.next().is_some_and(|s| !s.is_empty()) && parts.next().is_some_and(|s| !s.is_empty())
    });
    (Path::new(path).is_absolute() || drive || unc).then(|| PathBuf::from(path))
}

// Fold scalars individually, so expanded characters always map to the original name.
// Lowering first handles İ and capital sharp S. Uppercasing joins final sigma and
// expands sharp S and ligatures. Dotless i has its own Unicode default-fold class.
fn folded_chars(c: char, mut take: impl FnMut(char)) {
    if c == 'ı' {
        take(c);
    } else {
        for lower in c.to_lowercase() {
            lower.to_uppercase().for_each(&mut take);
        }
    }
}

fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_uppercase();
    }
    let mut folded = String::with_capacity(s.len());
    for c in s.chars() {
        folded_chars(c, |part| folded.push(part));
    }
    folded
}

/// What a typed piece and a folder name are compared as: case folded with accents removed.
fn comparable(s: &str) -> String {
    fold(&comparison_form(s).0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Start,
    Word,
    Inside,
}

/// The best occurrence supplies the rank, but the first occurrence supplies the emphasis. `needle` is
/// `comparable`; the emphasis is a range of the name's own characters, as it is shown.
fn name_match(name: &str, needle: &str) -> Option<(Group, Range<usize>)> {
    let (compared, ignores_marks) = comparison_form(name);
    let (group, range) = comparison_match(&compared, needle)?;
    Some((group, shown_range(name, &compared, range, ignores_marks)))
}

/// `name_match` on a name already in the comparison form, before case folding.
fn comparison_match(name: &str, needle: &str) -> Option<(Group, Range<usize>)> {
    if needle.is_empty() {
        return None;
    }
    let folded = fold(name);
    let first = folded.find(needle)?;
    let end = first + needle.len();
    let mut range = 0..0;
    let mut group = if first == 0 { Group::Start } else { Group::Inside };
    let mut word_before = false;
    let mut at = 0;
    for (index, c) in name.chars().enumerate() {
        let start = at;
        if c.is_ascii() {
            at += 1;
        } else {
            folded_chars(c, |part| at += part.len_utf8());
        }
        if (start..at).contains(&first) {
            range.start = index;
        }
        if start < end && end <= at {
            range.end = index + 1;
        }
        if group == Group::Inside && !word_before && folded[start..].starts_with(needle) {
            group = Group::Word;
        }
        if at >= end && group != Group::Inside {
            break;
        }
        word_before = c.is_alphanumeric();
    }
    Some((group, range))
}

#[derive(Default)]
struct Query {
    // Ancestor pieces are exact, adjacent and read from the leaf back up the path.
    parents: Vec<String>,
    leaf: String,
    open: Option<PathBuf>,
    roots: Vec<Root>,
}

impl Query {
    fn new(text: &str, open: Option<PathBuf>, roots: Vec<Root>) -> Self {
        let mut pieces = text.trim().split(['/', '\\']).filter(|s| !s.is_empty()).rev();
        Self {
            leaf: pieces.next().map(comparable).unwrap_or_default(),
            parents: pieces.map(comparable).collect(),
            open: open.as_deref().map(folder_key),
            roots: roots
                .into_iter()
                .map(|root| Root {
                    path: folder_key(&root.path),
                    ..root
                })
                .collect(),
        }
    }

    fn hit(&self, key: &Arc<Path>, item: &Arc<Item>) -> Option<Hit> {
        if self.leaf.is_empty() || !self.roots.iter().any(|r| r.includes(key)) {
            return None;
        }
        let (group, emphasis) = name_match(&item.folder.name, &self.leaf)?;
        let mut parent = item.folder.path.parent();
        for piece in &self.parents {
            let p = parent?;
            if comparable(&p.file_name()?.to_string_lossy()) != *piece {
                return None;
            }
            parent = p.parent();
        }
        let distance = self.open.as_ref().map_or(0, |open| {
            let common = open
                .components()
                .zip(key.components())
                .take_while(|(a, b)| a == b)
                .count();
            if common == 0 {
                usize::MAX
            } else {
                open.components().count() + key.components().count() - 2 * common
            }
        });
        Some(Hit {
            item: Arc::clone(item),
            key: Arc::clone(key),
            emphasis,
            group,
            distance,
        })
    }
}

#[derive(Clone)]
pub(super) struct Hit {
    pub(super) item: Arc<Item>,
    pub(super) emphasis: Range<usize>,
    key: Arc<Path>,
    group: Group,
    distance: usize,
}

impl Ord for Hit {
    /// The search's ordering policy. The final path comparison also breaks natural-order ties.
    fn cmp(&self, other: &Self) -> Ordering {
        self.group
            .cmp(&other.group)
            .then_with(|| self.distance.cmp(&other.distance))
            .then_with(|| {
                natural_name_cmp(
                    &self.item.folder.path.to_string_lossy(),
                    &other.item.folder.path.to_string_lossy(),
                )
            })
            .then_with(|| self.key.cmp(&other.key))
    }
}
impl PartialOrd for Hit {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Hit {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Hit {}

#[derive(Default)]
struct Rows {
    hits: Vec<Hit>,
    positions: HashMap<Arc<Path>, usize>,
}

#[derive(Default)]
pub(super) struct Snapshot {
    rows: Rows,
    retire: Option<Sender<Command>>,
}

impl Deref for Snapshot {
    type Target = [Hit];
    fn deref(&self) -> &[Hit] {
        &self.rows.hits
    }
}

impl Snapshot {
    pub(super) fn position(&self, path: &Path) -> Option<usize> {
        self.rows.positions.get(folder_key(path).as_path()).copied()
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        // Dropping thousands of path and item references after a keystroke also belongs on the worker.
        if self.len() >= 4096 {
            if let Some(retire) = &self.retire {
                let _ = retire.send(Command::Retire(std::mem::take(&mut self.rows)));
            }
        }
    }
}

enum Command {
    Configure {
        serial: u64,
        text: String,
        open: Option<PathBuf>,
        roots: Vec<Root>,
    },
    Add(u64, Vec<Item>),
    Retire(Rows),
    Stop,
}

struct Reply {
    generation: u64,
    serial: u64,
    snapshot: Arc<Snapshot>,
}

type Mailbox = Arc<Mutex<Option<Reply>>>;

pub(super) struct Index {
    send: Sender<Command>,
    generation: Arc<AtomicU64>,
    replies: Mailbox,
    serial: u64,
    received: u64,
}

impl Index {
    pub(super) fn new() -> Self {
        let (send, recv) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let replies = Arc::new(Mutex::new(None));
        let worker_generation = Arc::clone(&generation);
        let mailbox = Arc::clone(&replies);
        let retire = send.clone();
        std::thread::spawn(move || work(recv, retire, &worker_generation, &mailbox));
        Self {
            send,
            generation,
            replies,
            serial: 0,
            received: 0,
        }
    }

    pub(super) fn configure(&mut self, text: &str, open: Option<&Path>, roots: Vec<Root>) {
        self.serial += 1;
        self.generation.store(self.serial, AtomicOrdering::Relaxed);
        let _ = self.send.send(Command::Configure {
            serial: self.serial,
            text: text.into(),
            open: open.map(Path::to_path_buf),
            roots,
        });
    }

    pub(super) fn add(&mut self, items: Vec<Item>) {
        if !items.is_empty() {
            self.serial += 1;
            let _ = self.send.send(Command::Add(self.serial, items));
        }
    }

    pub(super) fn poll(&mut self) -> Option<Arc<Snapshot>> {
        let reply = self.replies.lock().unwrap().take()?;
        if reply.generation != self.generation.load(AtomicOrdering::Relaxed) {
            return None;
        }
        self.received = reply.serial;
        Some(reply.snapshot)
    }

    pub(super) fn pending(&self) -> bool {
        self.received != self.serial
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        self.generation.store(u64::MAX, AtomicOrdering::Relaxed);
        let _ = self.send.send(Command::Stop);
    }
}

#[derive(Default)]
struct Catalogue {
    names: HashMap<Arc<Path>, Arc<Item>>,
    query: Query,
    hits: BTreeSet<Hit>,
}

impl Catalogue {
    fn configure(&mut self, query: Query, generation: u64, wanted: &AtomicU64) {
        self.query = query;
        self.hits.clear();
        if self.query.leaf.is_empty() {
            return;
        }
        for (key, item) in &self.names {
            if wanted.load(AtomicOrdering::Relaxed) != generation {
                break;
            }
            if let Some(hit) = self.query.hit(key, item) {
                self.hits.insert(hit);
            }
        }
    }

    fn add(&mut self, items: Vec<Item>, generation: u64, wanted: &AtomicU64) -> bool {
        let mut changed = false;
        for item in items {
            if wanted.load(AtomicOrdering::Relaxed) == u64::MAX {
                break;
            }
            let key: Arc<Path> = folder_key(&item.folder.path).into();
            let item = Arc::new(item);
            let previous = self.names.insert(Arc::clone(&key), Arc::clone(&item));
            if wanted.load(AtomicOrdering::Relaxed) != generation || self.query.leaf.is_empty() {
                continue;
            }
            if let Some(old) = previous.and_then(|old| self.query.hit(&key, &old)) {
                changed |= self.hits.remove(&old);
            }
            if let Some(hit) = self.query.hit(&key, &item) {
                changed |= self.hits.insert(hit);
            }
        }
        changed
    }

    fn snapshot(&self, generation: u64, wanted: &AtomicU64, retire: &Sender<Command>) -> Option<Arc<Snapshot>> {
        let mut rows = Rows {
            hits: Vec::with_capacity(self.hits.len()),
            positions: HashMap::with_capacity(self.hits.len()),
        };
        for hit in &self.hits {
            if wanted.load(AtomicOrdering::Relaxed) != generation {
                return None;
            }
            rows.positions.insert(Arc::clone(&hit.key), rows.hits.len());
            rows.hits.push(hit.clone());
        }
        Some(Arc::new(Snapshot {
            rows,
            retire: Some(retire.clone()),
        }))
    }
}

fn work(recv: Receiver<Command>, retire: Sender<Command>, wanted: &AtomicU64, replies: &Mailbox) {
    let mut catalogue = Catalogue::default();
    let mut snapshot = Arc::new(Snapshot::default());
    let mut generation = 0;
    let mut serial = 0;
    let mut published = 0;
    let mut next_publish = Instant::now();
    while let Ok(mut command) = recv.recv() {
        let mut changed = false;
        loop {
            match command {
                Command::Configure {
                    serial: id,
                    text,
                    open,
                    roots,
                } => {
                    generation = id;
                    serial = id;
                    if generation == wanted.load(AtomicOrdering::Relaxed) {
                        catalogue.configure(Query::new(&text, open, roots), generation, wanted);
                        changed = true;
                    }
                }
                Command::Add(id, items) => {
                    serial = id;
                    changed |= catalogue.add(items, generation, wanted);
                }
                Command::Retire(rows) => drop(rows),
                Command::Stop => return,
            }
            // Coalesce a rapid stream of directory arrivals, while publishing the first batch immediately.
            let wait = next_publish.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                break;
            }
            match recv.recv_timeout(wait) {
                Ok(next) => command = next,
                Err(_) => break,
            }
        }
        if serial == published || generation != wanted.load(AtomicOrdering::Relaxed) {
            continue;
        }
        if changed {
            let Some(new) = catalogue.snapshot(generation, wanted, &retire) else {
                continue;
            };
            snapshot = new;
        }
        let reply = Reply {
            generation,
            serial,
            snapshot: Arc::clone(&snapshot),
        };
        let previous = replies.lock().unwrap().replace(reply);
        drop(previous);
        published = serial;
        next_publish = Instant::now() + Duration::from_millis(32);
    }
}

#[cfg(test)]
#[path = "matching_tests.rs"]
mod tests;

// MACFOLDERS (7 December 2026): "~/" in "Go to folder" on a Mac.
#[cfg(test)]
#[path = "matching_home_tests.rs"]
mod home_tests;

#[cfg(test)]
#[path = "form_tests.rs"]
mod form_tests;
