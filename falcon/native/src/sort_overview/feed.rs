use crate::{
    head_service::PhotoKey,
    identity::folder_own_name,
    roll_model::{Cut, MergeLayer, Node, RollSnapshot},
    support,
};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Bar {
    pub name: String,
    pub first_rank: usize,
    pub photos: usize,
    /// (place in this bar, rejected). A pick has rejected = false.
    pub marks: Vec<(usize, bool)>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct OverviewFeed {
    pub heading: String,
    pub total: usize,
    pub merged: bool,
    pub bars: Vec<Bar>,
}

impl OverviewFeed {
    fn new(root: &Path, merged: bool) -> Self {
        Self {
            heading: folder_own_name(root).into_owned(),
            merged,
            ..Self::default()
        }
    }

    fn begin(&mut self, name: String) {
        self.bars.push(Bar {
            name,
            first_rank: self.total,
            photos: 0,
            marks: Vec::new(),
        });
    }

    fn push(&mut self, mark: u8) {
        let bar = self.bars.last_mut().unwrap();
        if mark & (support::MARK_FLAG | support::MARK_REJECT) != 0 {
            bar.marks
                .push((bar.photos, mark & support::MARK_REJECT != 0));
        }
        bar.photos += 1;
        self.total += 1;
    }

    pub(super) fn plain(root: &Path, marks: &[u8]) -> Self {
        let mut feed = Self::new(root, false);
        if !marks.is_empty() {
            feed.begin(feed.heading.clone());
        }
        for &mark in marks {
            feed.push(mark);
        }
        feed
    }

    pub(crate) fn library(
        root: &Path,
        cut: Cut,
        layer: MergeLayer,
        photos: &[PhotoKey],
        folders: &BTreeMap<u32, Node>,
        installed: impl Fn(PhotoKey) -> Option<u8>,
    ) -> Self {
        let mut feed = Self::new(root, cut != Cut::Folder || layer.0.is_some());
        let mut previous = None;
        for &key in photos {
            let node = &folders[&key.folder];
            if previous.is_none() || !feed.merged && previous != Some(key.folder) {
                feed.begin(if feed.merged {
                    feed.heading.clone()
                } else {
                    folder_own_name(&node.path).into_owned()
                });
            }
            previous = Some(key.folder);
            // An unread record byte is zero: no tick until its review page arrives.
            feed.push(installed(key).unwrap_or_else(|| node.record.marks(key.row as usize) >> 3));
        }
        feed
    }

    pub(crate) fn roll(snapshot: &RollSnapshot) -> Self {
        let root = snapshot
            .folders
            .get(&0)
            .map_or(Path::new(""), |n| n.path.as_path());
        Self::library(
            root,
            snapshot.cut,
            snapshot.merge_layer,
            &snapshot.order.photos,
            &snapshot.folders,
            |_| None,
        )
    }

    /// Map a list rank to (bar, local index). Earlier bars are full and local photos precede the line.
    pub(crate) fn place(&self, rank: usize) -> Option<(usize, usize)> {
        if rank >= self.total {
            return None;
        }
        let bar = self.bars.partition_point(|b| b.first_rank <= rank) - 1;
        Some((bar, rank - self.bars[bar].first_rank))
    }

    /// Inverse of place for an exact photo cell (including both folder boundaries).
    pub(crate) fn rank_at(&self, bar: usize, local: usize) -> Option<usize> {
        let bar = self.bars.get(bar)?;
        (local < bar.photos).then(|| bar.first_rank + local)
    }

    /// Equal-width photo cells cover [0, 1]. The right edge belongs to the last photo.
    pub(crate) fn rank(&self, bar: usize, fraction: f32) -> Option<usize> {
        let count = self.bars.get(bar)?.photos;
        if !fraction.is_finite() {
            return None;
        }
        let local = (f64::from(fraction.clamp(0.0, 1.0)) * count as f64) as usize;
        self.rank_at(bar, local.min(count - 1))
    }
}
