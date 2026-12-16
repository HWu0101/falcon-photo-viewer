//! THE FOLDERS PANEL'S KEPT THUMBNAILS (the owner, 1 December 2026: "thumbnails should not take up too much space so
//! keep them until one closes falcon or opens a completely different folder list").
//!
//! A folder's thumbnail, once made for the Folders panel (a row of its tree, a row of its search list or of its pinned
//! list), is held here by the folder's path: the display pixels themselves, so nothing the folder facts service drops
//! (its pictures live under a byte budget) can take a shown picture away. THIS STORE IS THE ONLY HOLDER of the panel's pictures:
//! the tree's rows and the search list's rows hold a weak link to the picture here ([`put`], [`link`]) and draw what
//! it still holds (or the folder's newer picture here, when another row's answer took its place: [`has`], [`get`]),
//! so one limit ([`BUDGET`]) counts every picture the panel has, and emptying the store releases them all. One store per interface thread; it outlives the rows, the feeder and the panel.
//!
//! - WHAT IS KEPT: a picture no larger than the thumbnail's 256 px on its long side. The folder facts service may
//!   hold a larger picture of the folder (the 480 px one the front page sharpened a card to, 614 400 bytes); for a
//!   request of the panel its COVER WORKER makes that one 256 px ([`fitted`]: `falcon_decode::downscale_rgba`, the
//!   photos' own downscale; `folder_facts::Ticket::fit_covers`) before it answers. NOTHING IS RESAMPLED HERE, on
//!   the interface thread: [`put`] keeps what it is given (24 such pictures in one tick took 38 to 40 ms here before
//!   1 December 2026), and a debug build stops at a larger picture (its request did not ask for the fit).
//! - WHEN IT IS EMPTIED ([`enter`], [`leave`]): the open folder's tree changes to one whose top is neither inside nor
//!   above the tree the store was filled for (with the panel shown or closed), or no folder is open (the start
//!   screen, before any folder has been opened). The pinned folders' thumbnails stay through both (their list is in
//!   the panel in every state). A reveal ("Show folders next to …"), a fold, a search and another open folder of the
//!   same tree keep everything.
//! - WHAT IT COSTS: 256 x 170 x 4 = 174 080 bytes for a 3 : 2 photo, at most 262 144 for a square one (measured on
//!   the camera test photos, 1 December 2026: the first twelve averaged 174 933). 1000 folders are about 167 MiB.
//!   [`BUDGET`] holds 3000 of them (500 MiB), and never more than a sixteenth of the machine's memory; past it the
//!   thumbnails used longest ago go first (the rows in view count as used at every tick: [`touch`]). A row whose
//!   picture went shows the empty well and, when in view, has it made again.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use crate::folder_facts::Pixels;
use crate::row_menu::same_folder;

/// 3000 thumbnails at the measured 174 933 bytes.
const BUDGET: usize = 3000 * 174_933;

/// The long side no kept picture exceeds: the thumbnail's.
const LONG_SIDE: u32 = crate::THUMB_DIM;

struct Kept {
    pixels: Arc<Pixels>,
    used: u64,
}

// How often this thread made a picture smaller.
#[cfg(test)]
thread_local! { pub(crate) static RESAMPLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// The picture as the panel keeps it: itself when it is no larger than the thumbnail, else made that size. Called on
/// the folder facts service's cover worker, never on the interface thread.
pub(crate) fn fitted(pixels: Pixels) -> Pixels {
    let (w, h) = (pixels.width(), pixels.height());
    if w.max(h) <= LONG_SIDE {
        return pixels;
    }
    #[cfg(test)]
    RESAMPLED.set(RESAMPLED.get() + 1);
    let (small, sw, sh) = falcon_decode::downscale_rgba(pixels.as_bytes(), w, h, LONG_SIDE);
    let mut kept = Pixels::new(sw, sh);
    kept.make_mut_bytes().copy_from_slice(&small);
    kept
}

struct Store {
    /// The top of the tree the thumbnails belong to (the highest one it had).
    root: Option<PathBuf>,
    by_folder: HashMap<PathBuf, Kept>,
    bytes: usize,
    budget: usize,
    clock: u64,
}

fn size(pixels: &Pixels) -> usize {
    pixels.as_bytes().len()
}

impl Store {
    fn new(budget: usize) -> Self {
        Self { root: None, by_folder: HashMap::new(), bytes: 0, budget, clock: 0 }
    }

    fn link(&mut self, folder: &Path) -> Option<Weak<Pixels>> {
        self.clock += 1;
        let kept = self.by_folder.get_mut(folder)?;
        kept.used = self.clock;
        Some(Arc::downgrade(&kept.pixels))
    }

    fn get(&mut self, folder: &Path) -> Option<Pixels> {
        self.link(folder).and_then(|weak| weak.upgrade()).map(|p| (*p).clone())
    }

    fn forget(&mut self, folder: &Path) {
        if let Some(old) = self.by_folder.remove(folder) {
            self.bytes -= size(&old.pixels);
        }
    }

    fn put(&mut self, folder: &Path, pixels: Pixels) -> Weak<Pixels> {
        // Every request whose pictures reach the store asks the folder facts service to fit them (`fit_covers`); a
        // caller that forgot stops here in a debug build, as nothing here makes a picture smaller.
        debug_assert!(
            pixels.width().max(pixels.height()) <= LONG_SIDE,
            "a {}x{} picture for the panel's store: its request did not ask for `fit_covers`",
            pixels.width(),
            pixels.height()
        );
        self.clock += 1;
        // The same picture again (a folder that is a row of the tree and of the pinned list is answered twice): the
        // one kept stays, so the other row's link to it holds.
        if let Some(kept) = self.by_folder.get_mut(folder) {
            if kept.pixels.width() == pixels.width() && kept.pixels.as_bytes() == pixels.as_bytes() {
                kept.used = self.clock;
                return Arc::downgrade(&kept.pixels);
            }
        }
        self.forget(folder);
        let pixels = Arc::new(pixels);
        let link = Arc::downgrade(&pixels);
        self.bytes += size(&pixels);
        self.by_folder.insert(folder.to_owned(), Kept { pixels, used: self.clock });
        while self.bytes > self.budget && self.by_folder.len() > 1 {
            let Some(oldest) = self.by_folder.iter().min_by_key(|(_, k)| k.used).map(|(p, _)| p.clone()) else { break };
            self.forget(&oldest);
        }
        link
    }

    fn keep_only(&mut self, pins: &[PathBuf]) {
        self.by_folder.retain(|folder, _| pins.iter().any(|p| same_folder(p, folder)));
        self.bytes = self.by_folder.values().map(|k| size(&k.pixels)).sum();
    }

    fn enter(&mut self, top: &Path, pins: &[PathBuf]) {
        match &self.root {
            Some(root) if top.starts_with(root) => {}
            Some(root) if root.starts_with(top) => self.root = Some(top.to_owned()),
            Some(_) => {
                self.keep_only(pins);
                self.root = Some(top.to_owned());
            }
            None => self.root = Some(top.to_owned()),
        }
    }

    fn leave(&mut self, pins: &[PathBuf]) {
        if self.root.take().is_some() {
            self.keep_only(pins);
        }
    }
}

fn budget() -> usize {
    let ram = falcon_decode::total_ram_bytes().unwrap_or(8_000_000_000);
    BUDGET.min((ram / 16) as usize)
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::new(budget()));
    /// The pinned folders as the panel last knew them (their thumbnails stay when the store is emptied).
    static PINS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// The folder's kept thumbnail.
pub(crate) fn get(folder: &Path) -> Option<Pixels> {
    STORE.with(|s| s.borrow_mut().get(folder))
}

/// A weak link to the folder's kept thumbnail, for a row to draw from for as long as the store holds it.
pub(crate) fn link(folder: &Path) -> Option<Weak<Pixels>> {
    STORE.with(|s| s.borrow_mut().link(folder))
}

/// A thumbnail made for the panel: kept from now on, at most 256 px on its long side (a newer one of the same folder
/// takes its place). The weak link is what the row holds.
pub(crate) fn put(folder: &Path, pixels: Pixels) -> Weak<Pixels> {
    STORE.with(|s| s.borrow_mut().put(folder, pixels))
}

/// Whether the store holds a thumbnail for the folder (a row whose own link has gone draws that one: a newer picture
/// of the folder took its place).
pub(crate) fn has(folder: &Path) -> bool {
    STORE.with(|s| s.borrow().by_folder.contains_key(folder))
}

/// These folders' rows are in view: their thumbnails count as used now, so the budget takes others first.
pub(crate) fn touch(folders: &[PathBuf]) {
    STORE.with(|s| {
        let mut s = s.borrow_mut();
        s.clock += 1;
        let clock = s.clock;
        for folder in folders {
            if let Some(kept) = s.by_folder.get_mut(folder.as_path()) {
                kept.used = clock;
            }
        }
    });
}


/// The folder has no picture any more (its photos went away, cannot be read or are only in the cloud).
pub(crate) fn forget(folder: &Path) {
    STORE.with(|s| s.borrow_mut().forget(folder));
}

/// The pinned folders, told by the panel whenever their list changes.
pub(crate) fn set_pins(pins: &[PathBuf]) {
    PINS.with(|p| {
        let mut p = p.borrow_mut();
        if p.as_slice() != pins {
            *p = pins.to_vec();
        }
    });
}

/// A tree with this top folder is shown (a new tree, a reveal, another open folder): a top that is neither inside
/// nor above the tree the thumbnails were kept for is "a completely different folder list".
pub(crate) fn enter(top: &Path) {
    PINS.with(|p| STORE.with(|s| s.borrow_mut().enter(top, &p.borrow())));
}

/// No folder is open (the start screen).
pub(crate) fn leave() {
    PINS.with(|p| STORE.with(|s| s.borrow_mut().leave(&p.borrow())));
}

#[cfg(test)]
#[path = "folder_thumbs_tests.rs"]
mod tests;
