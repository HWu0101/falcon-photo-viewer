//! Bounded cover selection on the order worker, using compact records only.
use super::*;
use std::cmp::Reverse;

/// TEMPORARY owner order: flag+star > flag > star > first image; may need to be tweaked
/// later after the build comes out and they try it. Inside a class: more stars, then earliest.
/// Date-order rank breaks equal-time ties exactly as the timeline does. Never opens a file.
/// Rejected photos qualify only when every photo in the group is rejected; cloud never qualifies.
pub(super) fn select(nodes: &BTreeMap<u32, Node>, photos: &[PhotoKey], count: usize)
    -> (Vec<PhotoKey>, bool) {
    type Candidate = (Reverse<u8>, Reverse<u8>, i64, usize, PhotoKey);
    let mut accepted: Vec<Candidate> = Vec::with_capacity(count);
    let mut rejected: Vec<Candidate> = Vec::with_capacity(count);
    let (mut all_rejected, mut only_cloud) = (true, true);
    for (rank, &photo) in photos.iter().enumerate() {
        let node = &nodes[&photo.folder];
        let row = photo.row as usize;
        let marks = node.record.marks(row);
        let reject = marks & 16 != 0;
        all_rejected &= reject;
        if node.record.picture_cloud(row) { continue; }
        only_cloud = false;
        let rating = (marks & 7).min(5);
        let flag = marks & 8 != 0;
        let class = match (flag, rating != 0) {
            (true, true) => 3, (true, false) => 2, (false, true) => 1, _ => 0,
        };
        let candidate = (Reverse(class), Reverse(rating), node.date_key(row), rank, photo);
        let best = if reject { &mut rejected } else { &mut accepted };
        let position = best.partition_point(|old| *old <= candidate);
        if position < count {
            best.insert(position, candidate);
            best.truncate(count);
        }
    }
    let chosen = if all_rejected { rejected } else { accepted };
    (chosen.into_iter().map(|v| v.4).collect(), only_cloud)
}
