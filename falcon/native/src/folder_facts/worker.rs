//! The names worker and the listing worker. Each takes its jobs from its own queue (`turn`), so listing work that
//! waits cannot hold up names.
use super::{covers, keep, listing, stats, turn, Counts, Fact, FolderRead, Job, Mark, Marks, Message, NamesJob, Request, Route};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::Arc,
};

pub(super) fn run(
    worker: turn::Worker<Job>,
    peek: fn(&Path) -> crate::review_peek::ReviewPeek,
    keep: &keep::Keep,
    stats: &Arc<stats::Stats>,
) {
    falcon_decode::walk::refuse_cloud_downloads_on_this_thread();
    stats::count_on_this_thread(stats);
    let _priority = crate::read_scheduler::ReadClass::Rest.enter();
    worker.run(|_, job, seat| match job {
        #[cfg(test)]
        Job::Inspect(inspect) => inspect(),
        Job::Folder { mut route, path, read } => {
            route.seat = Some(seat);
            if route.yield_to_foreground() {
                route.send_completion(Message::Finished(path, None));
                return;
            }
            let count = match read { FolderRead::Details(count) => count, _ => 1 };
            let cover = match read_folder(&route, &path, count, matches!(read, FolderRead::CoverOnly), keep, peek) {
                Ok(Some(offer)) if count > 0 && (!matches!(read, FolderRead::VisibleRow) || offer.has_photos())
                    && !offer.publish_exhausted(&route, &path) => Some(offer),
                Err(_) => {
                    route.send(Message::Fact(Fact::Unreadable(path.clone())));
                    None
                }
                _ => None,
            };
            route.send_completion(Message::Finished(path, cover));
        }
        Job::Cover(_) => unreachable!("a cover job goes to the cover queue (`Jobs::send`)"),
    });
}

pub(super) fn run_names(worker: turn::Worker<NamesJob>, keep: &keep::Keep, stats: &Arc<stats::Stats>) {
    falcon_decode::walk::refuse_cloud_downloads_on_this_thread();
    stats::count_on_this_thread(stats);
    let _priority = crate::read_scheduler::ReadClass::Rest.enter();
    worker.run(|worker, job, _| match job {
        #[cfg(test)]
        NamesJob::Inspect(inspect) => inspect(),
        NamesJob::Read(route, request, names_only) => {
            // TWO SURFACES ASKING FOR THE SAME FOLDER LIST IT ONCE: the requests that wait now for the folder this
            // one lists are answered from its listing. One that arrives while the listing runs is answered by a
            // pass of its own (it may have been asked because the folder changed), which asks the parent's one
            // listing and nothing of a folder that did not change.
            let listed = listing::listed_parent(request.purpose, &request.folder);
            let also = match &listed {
                Some(listed) => worker.take_also(|other| match other {
                    NamesJob::Read(_, other, _) => listing::listed_parent(other.purpose, &other.folder).as_ref() == Some(listed),
                    #[cfg(test)]
                    NamesJob::Inspect(_) => false,
                }),
                None => Vec::new(),
            };
            let (started, before) = (std::time::Instant::now(), stats.fs_calls());
            let mut shared = None;
            let mut named = 0;
            for job in std::iter::once(NamesJob::Read(route, request, names_only)).chain(also) {
                match job {
                    NamesJob::Read(route, request, names_only) => {
                        if !route.cancelled() {
                            named = read_names(&route, request, keep, names_only, &mut shared);
                        }
                    }
                    #[cfg(test)]
                    NamesJob::Inspect(_) => {}
                }
            }
            stats.note_names(named, started.elapsed(), stats.fs_calls() - before);
        }
    });
}

fn read_folder(
    route: &Route,
    folder: &Path,
    cover_count: u8,
    cover_only: bool,
    keep: &keep::Keep,
    peek: fn(&Path) -> crate::review_peek::ReviewPeek,
) -> std::io::Result<Option<covers::Offer>> {
    let modified = listing::local_path(folder)?.modified().ok();
    let stamp = keep::stamp(folder, modified);
    let with_covers = cover_count > 0;
    let generation = keep.generation();
    let cancelled = || route.yield_to_foreground();
    let mut fresh = None;
    let kept = keep.get(folder, stamp);
    let mut review = None;
    let mut reuse = true;
    if let Some(detail) = kept.as_ref().map(|entry| &entry.detail) {
        if detail.marks.is_none() {
            // An online-only or unverified review file cannot validate marks or saved turns.
            // A completed negative cover needs neither. Recheck review data if the caller wants marks.
            reuse = detail.covers.exhausted() && (cover_only || {
                let current = peek(folder);
                let unknown = matches!(current, crate::review_peek::ReviewPeek::Unknown(_));
                review = Some(current);
                unknown
            });
        }
        if with_covers && reuse {
            if detail.covers.needs_fresh_listing(generation) {
                reuse = false;
            } else if detail.covers.check_for_repair() {
                let catalogue = listing::read_catalogue(folder, &cancelled)?;
                reuse = covers::fingerprint(&catalogue) == detail.covers.fingerprint;
                fresh = Some(catalogue);
            }
        }
    }
    if let Some(detail) = kept.as_ref().filter(|_| reuse).map(|entry| &entry.detail) {
        if cover_only {
            return Ok(Some(detail.covers.offer(cover_count)));
        }
        // A change *inside* a sub-folder (an export record, hydration or access) need not change this folder's
        // stamp: its sub-folders are looked at again, each from its kept answers where its entry says nothing changed.
        let children = listing::list_children(folder, modified, Some(detail.counts.photos), keep, &cancelled)?;
        let counts = Counts::from_listing(
            detail.counts.photos, detail.counts.with_raw, detail.counts.online_only, children,
        );
        route.send(Message::Fact(Fact::Counts { folder: folder.to_owned(), counts }));
        if let Some(marks) = &detail.marks {
            route.send(Message::Fact(Fact::Marks { folder: folder.to_owned(), marks: marks.clone() }));
        } else if route.pin.is_some() {
            route.send(Message::Fact(Fact::PinMarksUnavailable(folder.to_owned())));
        }
        return Ok(Some(detail.covers.offer(cover_count)));
    }
    let mut catalogue = match fresh {
        Some(catalogue) => catalogue,
        None => listing::read_catalogue(folder, &cancelled)?,
    };
    let listed = catalogue.subdirs().iter().cloned().map(listing::Listed::Sub).collect();
    let children = listing::children(folder, modified, listed, keep, &cancelled)?;
    let mut shots = catalogue.entry_shots(cancelled)?;
    let counts = Counts::from_shots(&shots, children);
    route.send(Message::Fact(Fact::Counts { folder: folder.to_owned(), counts: counts.clone() }));
    if cancelled() {
        return Ok(None);
    }
    order_photos(&mut shots);
    if cancelled() {
        return Ok(None);
    }
    let peek = review.unwrap_or_else(|| peek(folder));
    let marks = marks(&shots, &peek);
    if let Some(marks) = &marks {
        route.send(Message::Fact(Fact::Marks { folder: folder.to_owned(), marks: marks.clone() }));
    } else if route.pin.is_some() {
        route.send(Message::Fact(Fact::PinMarksUnavailable(folder.to_owned())));
    }
    let covers = covers::Kept::from_listing(catalogue, shots, &peek, generation);
    let offer = covers.offer(cover_count);
    if let Some(previous) = kept.as_ref().map(|entry| &entry.detail) {
        covers.reuse_exhausted(&previous.covers);
    }
    if let Some(stamp) = stamp {
        let marks = marks.filter(|_| stamp.review.is_some() && stamp.review == peek.count_stamp());
        keep.store(folder, stamp, keep::Detail { counts, marks, covers });
    }
    Ok(Some(offer))
}

pub(super) fn order_photos(shots: &mut Vec<falcon_decode::Shot>) {
    crate::support::sort_scanned_shots(
        shots, crate::support::SortMethod::Name, false, &Default::default(), &Default::default(),
    );
}

fn marks(shots: &[falcon_decode::Shot], peek: &crate::review_peek::ReviewPeek) -> Option<Marks> {
    use crate::review_peek::ReviewPeek;
    let snapshot = match peek {
        ReviewPeek::Absent => return Some(Marks::default()),
        ReviewPeek::Unknown(_) => return None,
        ReviewPeek::Known { snapshot, .. } => snapshot,
    };
    let mut positions = Vec::new();
    let mut rejects = 0;
    for (i, shot) in shots.iter().enumerate() {
        if let Some(sel) = snapshot.photos.get(&shot.name).filter(|s| s.flag || s.reject) {
            positions.push(Mark { at: i as f32 / shots.len() as f32, reject: sel.reject });
            rejects += usize::from(sel.reject);
        }
    }
    Some(Marks { picks: positions.len() - rejects, rejects, positions: positions.into() })
}

/// Answers the request's names; the number of folders named.
fn read_names(
    route: &Route,
    request: Request,
    keep: &keep::Keep,
    names_only: bool,
    shared: &mut Option<(std::path::PathBuf, Arc<[super::Folder]>)>,
) -> usize {
    let mut volume_root = None;
    match listing::names(request.purpose, &request.folder, || route.cancelled(), keep, &mut volume_root, shared) {
        Ok(rows) => {
            let named = rows.len();
            if route.cancelled() {
                return named;
            }
            if names_only {
                route.send(Message::Names(rows, VecDeque::new(), volume_root));
                return named;
            }
            let positions: HashMap<_, _> = rows.iter().enumerate().map(|(i, r)| (&r.path, i)).collect();
            let mut included = vec![false; rows.len()];
            let mut order = VecDeque::new();
            for path in &request.first {
                if let Some(&i) = positions.get(path) {
                    if rows[i].readable && !std::mem::replace(&mut included[i], true) {
                        order.push_back(i);
                    }
                }
            }
            order.extend((0..rows.len()).filter(|&i| rows[i].readable && !included[i]));
            route.send(Message::Names(rows, order, volume_root));
            named
        }
        Err(path) => {
            route.send(Message::NamesFailed(path));
            0
        }
    }
}
