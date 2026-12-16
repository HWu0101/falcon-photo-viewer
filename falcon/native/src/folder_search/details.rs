//! Details live with the panel. Only the current result viewport can hold a live read. A row's picture stays once
//! it has one (the owner, 1 December 2026: "thumbnails should not take up too much space so keep them"): the panel's
//! store holds it (`folder_thumbs.rs`) and the row a weak link to it, so the store's one limit counts it and
//! emptying the store releases it.
use super::walk::folder_key;
use crate::{
    folder_facts::{Cover, Fact, Folder, FolderFacts, Marks, Received, SearchCover, Ticket},
    folder_tree::Slot,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// The facts of a result as far as its current or past viewport reads have reached.
#[derive(Clone)]
pub(crate) struct RowFacts {
    pub(crate) failed: bool,
    pub(crate) photos: Option<usize>,
    pub(crate) folders: Option<usize>,
    pub(crate) photos_all_online_only: bool,
    pub(crate) marks: Option<Marks>,
    pub(crate) cover: Option<Cover>,
}

struct Cached {
    folder: Folder,
    failed: bool,
    finished: bool,
    photos: Option<usize>,
    folders: Option<usize>,
    photos_all_online_only: bool,
    marks: Option<Marks>,
    cover: Option<Slot>,
    source: Option<SearchCover>,
}

impl Cached {
    fn new(folder: Folder) -> Self {
        Self {
            folder,
            failed: false,
            finished: false,
            photos: None,
            folders: None,
            photos_all_online_only: false,
            marks: None,
            cover: None,
            source: None,
        }
    }

    fn apply(&mut self, received: Received) -> bool {
        match received.fact {
            Fact::Counts { counts, .. } => {
                self.photos = Some(counts.photos);
                self.folders = Some(counts.folders + counts.own_folders);
                self.photos_all_online_only = counts.photos_all_online_only();
            }
            Fact::Marks { marks, .. } => self.marks = Some(marks),
            Fact::Unreadable(_) => {
                // A folder that cannot be read any more keeps no thumbnail.
                crate::folder_thumbs::forget(&self.folder.path);
                let folder = self.folder.clone();
                *self = Self::new(folder);
                self.failed = true;
            }
            Fact::Cover { slot: 0, result, .. } => {
                self.cover = Some(match result {
                    Cover::Picture(pixels) => Slot::kept(crate::folder_thumbs::put(&self.folder.path, pixels)),
                    other => {
                        crate::folder_thumbs::forget(&self.folder.path);
                        Slot::from_cover(other, std::sync::Weak::new(), false, received.cover_size)
                    }
                });
            }
            _ => return false,
        }
        true
    }

    fn ticket(&self, service: &FolderFacts) -> Option<Ticket> {
        if !self.folder.readable || self.failed {
            return None;
        }
        if !self.finished {
            return Some(service.search_row(self.folder.clone()));
        }
        match (&self.cover, &self.source) {
            (Some(Slot::Picture(picture)), Some(source))
                if picture.pixels().is_none() && !crate::folder_thumbs::has(&self.folder.path) =>
            {
                Some(service.restore_search_cover(&self.folder.path, source))
            }
            _ => None,
        }
    }
}

pub(crate) struct Details {
    service: FolderFacts,
    cache: HashMap<PathBuf, Cached>,
    visible: Vec<PathBuf>,
    active: HashMap<PathBuf, Ticket>,
}

impl Details {
    pub(crate) fn new(service: &FolderFacts) -> Self {
        Self {
            service: service.clone(),
            cache: HashMap::new(),
            visible: Vec::new(),
            active: HashMap::new(),
        }
    }

    /// Set the result viewport in reading order. An empty viewport drops every live fact ticket.
    pub(crate) fn set_visible(&mut self, rows: impl IntoIterator<Item = Folder>) {
        let mut visible = Vec::new();
        let mut keys = HashSet::new();
        for folder in rows {
            let key = folder_key(&folder.path);
            if !keys.insert(key.clone()) {
                continue;
            }
            let cached = self
                .cache
                .entry(key.clone())
                .or_insert_with(|| Cached::new(folder.clone()));
            if cached.folder.readable != folder.readable || cached.folder.cloud != folder.cloud {
                *cached = Cached::new(folder);
                self.active.remove(&key);
            }
            visible.push(key);
        }
        self.visible = visible;
        self.active.retain(|key, _| keys.contains(key));
        self.admit();
    }

    fn admit(&mut self) {
        // Keep only a small window in the queue, including after a rapid change of query or scroll.
        const WINDOW: usize = 3;
        for key in &self.visible {
            if self.active.len() == WINDOW {
                break;
            }
            if let std::collections::hash_map::Entry::Vacant(entry) = self.active.entry(key.clone()) {
                if let Some(ticket) = self.cache[key].ticket(&self.service) {
                    entry.insert(ticket);
                }
            }
        }
    }

    /// Drain ready facts and fill the next viewport slots.
    pub(crate) fn tick(&mut self) -> bool {
        let mut changed = false;
        self.active.retain(|key, ticket| {
            let cached = self
                .cache
                .get_mut(key)
                .expect("active viewport belongs to the fact cache");
            for received in ticket.drain_rows(|_| true, 3, |received| received) {
                changed |= cached.apply(received);
            }
            if ticket.pending() {
                return true;
            }
            cached.finished = true;
            if let Some(source) = ticket.take_search_cover(&cached.folder.path) {
                cached.source = Some(source);
            }
            false
        });
        self.admit();
        changed
    }

    pub(crate) fn pending(&self) -> bool {
        !self.active.is_empty()
    }

    /// A saved row's count, marks and picture survive scrolling. Only a visible row lends its picture.
    pub(crate) fn get(&self, path: &Path) -> Option<RowFacts> {
        let key = folder_key(path);
        let row = self.cache.get(&key)?;
        let cover = match &row.cover {
            Some(Slot::Picture(picture)) if self.visible.contains(&key) => {
                picture.pixels().or_else(|| crate::folder_thumbs::get(&row.folder.path)).map(Cover::Picture)
            }
            Some(Slot::CloudOnly) => Some(Cover::CloudOnly),
            Some(Slot::Failed) => Some(Cover::Failed),
            Some(Slot::NoPhoto) => Some(Cover::NoPhoto),
            _ => None,
        };
        Some(RowFacts {
            failed: row.failed,
            photos: row.photos,
            folders: row.folders,
            photos_all_online_only: row.photos_all_online_only,
            marks: row.marks.clone(),
            cover,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_facts::{CoverSize, Own};
    use std::{
        fs,
        sync::{
            atomic::{AtomicU64, Ordering},
            Weak,
        },
        time::{Duration, Instant},
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let folder = std::env::temp_dir().join(format!(
                "falcon-search-details-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn named(path: &Path) -> Folder {
        Folder {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            path: path.to_owned(),
            own: Own::Ordinary,
            readable: true,
            cloud: false,
        }
    }

    fn settle(details: &mut Details) {
        let until = Instant::now() + Duration::from_secs(15);
        while details.pending() {
            assert!(Instant::now() < until, "search details did not settle");
            details.tick();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn viewport_only_counts_direct_folders_and_keeps_the_facts() {
        let scratch = Scratch::new();
        let empty = scratch.0.join("empty");
        let other = scratch.0.join("outside viewport");
        fs::create_dir_all(empty.join("ordinary").join("nested")).unwrap();
        fs::create_dir_all(empty.join("Picks")).unwrap();
        fs::create_dir_all(&other).unwrap();
        let mut details = Details::new(&FolderFacts::for_test());
        details.tick();
        assert!(!details.pending());
        assert!(details.get(&empty).is_none());
        details.set_visible([named(&empty)]);
        settle(&mut details);
        assert!(details.get(&other).is_none());
        let row = details.get(&empty).unwrap();
        assert_eq!((row.photos, row.folders), (Some(0), Some(2)));
        assert!(matches!(row.cover, None | Some(Cover::NoPhoto)));
        details.set_visible([named(&other)]);
        assert!(details.pending());
        details.set_visible([]);
        assert!(!details.pending());
        assert_eq!(details.get(&empty).unwrap().folders, Some(2));
    }

    #[test]
    fn scrolling_releases_pixels_and_can_restore_the_same_first_cover() {
        let scratch = Scratch::new();
        for (name, rgb) in [("one.png", [200, 0, 0]), ("two.png", [0, 200, 0])] {
            let mut encoder = png::Encoder::new(fs::File::create(scratch.0.join(name)).unwrap(), 2, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&rgb.repeat(2))
                .unwrap();
        }
        let mut details = Details::new(&FolderFacts::for_test());
        details.set_visible([named(&scratch.0)]);
        settle(&mut details);
        let row = details.get(&scratch.0).unwrap();
        assert_eq!(row.photos, Some(2));
        let Some(Cover::Picture(first)) = row.cover else {
            panic!("first cover missing")
        };
        assert!(
            first.as_bytes()[0] > first.as_bytes()[1],
            "first cover did not use name order"
        );
        details.set_visible([]);
        assert!(details.get(&scratch.0).unwrap().cover.is_none());

        // Model an evicted kept picture without filling the shared cache with unrelated files: the panel's store
        // lets it go (its limit), and the row's link is dead.
        crate::folder_thumbs::forget(&scratch.0);
        let key = folder_key(&scratch.0);
        let cached = details.cache.get_mut(&key).unwrap();
        cached.cover = Some(Slot::from_cover(
            Cover::Picture(first.clone()),
            Weak::new(),
            false,
            CoverSize::Thumbnail,
        ));
        details.set_visible([named(&scratch.0)]);
        settle(&mut details);
        let Some(Cover::Picture(restored)) = details.get(&scratch.0).unwrap().cover else {
            panic!("evicted cover was not restored");
        };
        assert_eq!(restored.as_bytes(), first.as_bytes());
    }
}
