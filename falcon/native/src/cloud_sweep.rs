//! Re-checks cloud placeholders after a photo lands and during the bounded retry sweep.
//! `step_cloud_landed_with` re-checks a landed photo's notes and scan tag and drops each once its file is
//! local. `step_cloud_retry_with` clears a tagged photo's failure marks on a bounded backoff, whether or not
//! its file is local yet (and drops the tag of one that is), and drops the notes of photos near the current
//! one whose files are local now. `heal_thumb_failure` lets a successful detail decode re-arm its thumbnail.
//! Readable by others: `CloudRetry` holds a photo's retry count and `next_at`, the earliest time of its next
//! retry, and `CloudSweep` supplies the notes and proximity inputs for the sweep.
use crate::*;

// ── v0.8.183 (W7): the SAME bounded-retry discipline for the cloud placeholder sweep ─────────────
// `step_cloud_retry` clears FIVE per-session failure latches every 30 s for every tagged shot that
// has latched one — with no attempt counter, no backoff and no ceiling. On a OneDrive
// Files-On-Demand folder browsed offline / sync-paused / on a metered link, "offline" is a state
// that persists for hours: each sweep re-opens every wanted placeholder (a file open there IS a
// hydration request, i.e. network I/O the user may be paying for), each tier fails and RE-LATCHES,
// and 30 s later it happens again — plus a visible flicker as every broken-thumb glyph flips to
// loading and back and the stage's failure card blanks. It is rate-bounded rather than a throughput
// livelock, which is why it is graded low; it is unbounded in TIME, which is why it is here.
//
// This project already uses the pattern in `photo_details.rs`: a cap, a backoff, and a reset on the
// event that means the world actually changed. The one thing that must stay UNCAPPED is the re-stat
// that finds a shot has hydrated — that has a real event behind it, and it drops the tag entirely.

/// Max cloud-retry sweeps per shot per session before the sweep leaves it alone. Five attempts over
/// the backoff below is ~15 minutes of "the file might come down any moment"; after that the shot
/// keeps its honest failure card until a folder swap, a user retry tap, or a genuine hydration.
pub(crate) const CLOUD_RETRY_CAP: u8 = 5;

/// Backoff before the Nth cloud retry (N = `attempts`, 1-based): 30 s → 60 → 120 → 240 (the shift
/// caps at 3, exactly like [`crate::photo_details::exif_retry_backoff`]). Pure.
pub(crate) fn cloud_retry_backoff(attempts: u8) -> Duration {
    let shift = attempts.saturating_sub(1).min(3);
    Duration::from_secs(30u64 << shift)
}

/// Per-shot cloud-retry bookkeeping: sweeps spent on it, and the earliest instant the next one may
/// clear its latches. `None` for `next_at` = never swept.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CloudRetry {
    pub(crate) attempts: u8,
    pub(crate) next_at: Option<Instant>,
}

/// May this sweep re-arm this shot? `None` = never swept (always yes — the first retry is the one
/// that catches a transient AV/hydration race and it must not be delayed). Pure.
///
/// FALSIFIER (L28): return `true` unconditionally (the shipped sweep) and
/// `an_offline_placeholder_is_not_retried_forever` reddens at 20 attempts and counting; drop the
/// `next_at` term and the cap is spent in the first 2.5 minutes instead of ~15.
#[inline]
#[must_use]
pub(crate) fn cloud_retry_due(state: Option<CloudRetry>, now: Instant, cap: u8) -> bool {
    match state {
        None => true, // never swept — the first retry is the transient case and must not wait
        Some(s) if s.attempts >= cap => false,
        Some(s) => s.next_at.is_none_or(|t| now >= t),
    }
}

#[cfg(test)]
mod cloud_retry_tests {
    use super::*;

    /// **v0.8.183 (W7) — AN OFFLINE PLACEHOLDER IS RETRIED FIVE TIMES, NOT FOR THE SESSION.**
    ///
    /// Twenty minutes of a Files-On-Demand folder browsed with sync paused: the sweep fires every
    /// 30 s, the shot never hydrates, and every tier re-latches its failure the moment the latches
    /// are cleared. Each retry is a real file open per wanted tier — on Files-On-Demand a file open
    /// IS a hydration request — plus the visible glyph flicker.
    ///
    /// RED-FIRST — RUN. Against the shipped sweep (no counter, no backoff, no ceiling) this row
    /// reads `an offline placeholder is re-opened forever: 40 retries in 20 minutes`.
    #[test]
    fn an_offline_placeholder_is_not_retried_forever() {
        let mut now = Instant::now();
        let mut state: Option<CloudRetry> = None;
        let mut retried = 0usize;
        let mut first_at = None;
        for _ in 0..40 {
            if cloud_retry_due(state, now, CLOUD_RETRY_CAP) {
                retried += 1;
                first_at.get_or_insert(retried);
                let attempts = state.map_or(0, |s| s.attempts).saturating_add(1);
                state = Some(CloudRetry {
                    attempts,
                    next_at: Some(now + cloud_retry_backoff(attempts)),
                });
            }
            now += Duration::from_secs(30);
        }
        assert_eq!(
            retried, CLOUD_RETRY_CAP as usize,
            "an offline placeholder is re-opened forever: {retried} retries in 20 minutes"
        );
        assert_eq!(first_at, Some(1), "…and the FIRST retry is immediate — that is the transient case");

        // THE BACKOFF IS THE EXIF ONE, SHIFTED TO THE SWEEP'S OWN PERIOD: 30 s → 60 → 120 → 240,
        // capped, so five attempts span ~15 minutes rather than 2½.
        assert_eq!(cloud_retry_backoff(1), Duration::from_secs(30));
        assert_eq!(cloud_retry_backoff(2), Duration::from_secs(60));
        assert_eq!(cloud_retry_backoff(4), Duration::from_secs(240));
        assert_eq!(cloud_retry_backoff(9), Duration::from_secs(240), "the shift caps");

        // A SHOT THAT HAS NEVER BEEN SWEPT IS ALWAYS DUE, and one inside its backoff never is.
        let t = Instant::now();
        assert!(cloud_retry_due(None, t, CLOUD_RETRY_CAP));
        let waiting = CloudRetry { attempts: 1, next_at: Some(t + Duration::from_secs(30)) };
        assert!(!cloud_retry_due(Some(waiting), t, CLOUD_RETRY_CAP), "the backoff binds");
        assert!(cloud_retry_due(Some(waiting), t + Duration::from_secs(31), CLOUD_RETRY_CAP));
    }
}

/// v0.8.122 (M7 = the v0.8.121 verify's S7 finding): **a shot that decodes proves it is readable.**
///
/// Y48 turned a thumb-decode Err into a per-session broken-image mark on all three thumbnail
/// surfaces, and v0.8.121/F17 gave it exactly one clearing route: the explicit "try this photo
/// again" tap, which mounts only on a shot whose STAGE decode failed. A thumb that lost a scan-time
/// race — an AV scanner or a OneDrive hydration holding the file for a moment, the very cause Y48's
/// own doc names — leaves the full decode working perfectly, so the affordance never appears and
/// the strip wears a false "no picture here" glyph for the rest of the session, on a photo the user
/// is looking at full-size.
///
/// So the self-heal: a SUCCESSFUL detail landing for `idx` clears that shot's thumb-failure latch
/// (every generation — only the current one can be live, and stale keys are dead weight) and its
/// pending slot, which together re-open the strip's request gate (`!failed && pending.insert(idx)`)
/// so the next strip tick simply asks again. No new affordance, no user-visible state, no retry
/// storm: if the thumb decode fails again it re-latches, and the only thing that can call this is
/// another genuine full-res success. Bounded to the ONE index that proved itself.
///
/// Returns whether anything was actually cleared, so the caller can keep the log line rare.
/// Pure over its two stores — unit-tested.
pub(crate) fn heal_thumb_failure(
    idx: usize,
    thumb_failed: &Mutex<HashSet<(u64, usize)>>,
    thumb_pending: &RefCell<HashSet<usize>>,
) -> bool {
    let cleared = {
        let mut f = thumb_failed.lock().unwrap_or_else(|p| p.into_inner());
        let before = f.len();
        f.retain(|&(_, i)| i != idx);
        f.len() != before
    };
    if !cleared {
        return false; // the common case: no latch for this shot, so the pending slot is not ours
    }
    thumb_pending.borrow_mut().remove(&idx);
    true
}

/// 2026-10-28 (the cloud-only round) — the files of `idx` a worker noted as only in the cloud that
/// are on this device now (`probe`, metadata only) leave the notes. Returns how many left.
fn heal_cloud_notes(
    idx: usize, gen_now: u64, shot: &Shot, notes: &support::CloudNotes, probe: &dyn Fn(&std::path::Path) -> bool,
) -> usize {
    let files: Vec<support::CloudFile> = {
        let n = notes.lock().unwrap_or_else(|e| e.into_inner());
        if n.is_empty() {
            return 0;
        }
        [support::CloudFile::Finished, support::CloudFile::Raw]
            .into_iter()
            .filter(|f| n.contains(&(gen_now, idx, *f)))
            .collect()
    };
    let path_of = |f: support::CloudFile| match f {
        support::CloudFile::Finished => shot.jpg.as_deref(),
        support::CloudFile::Raw => shot.raw.as_deref(),
    };
    // Probed outside the lock: the workers insert into it.
    let local: Vec<support::CloudFile> = files.into_iter().filter(|&f| path_of(f).is_some_and(|p| !probe(p))).collect();
    if !local.is_empty() {
        let mut n = notes.lock().unwrap_or_else(|e| e.into_inner());
        for f in &local {
            n.remove(&(gen_now, idx, *f));
        }
    }
    local.len()
}

/// The scan's cloud tag leaves these photos: `meta.cloud_tagged`, the retry ledger, and
/// `Shot::cloud_placeholder` on the shared list (copy-on-write, so RAW export, the whole folder's
/// preparation and the next rescan's identity check read the live answer), which is re-classified
/// from its bytes at the same time (the file has arrived; `falcon_decode::reclassify_hydrated`).
/// Shared by the 30 s sweep's hydrated tail and [`step_cloud_landed_with`]. Returns how many were
/// re-classified.
fn drop_cloud_tags(
    idxs: &[usize],
    shots_owner: &std::sync::Mutex<crate::identity::LiveList>,
    cloud_tagged: &RefCell<HashSet<usize>>,
    cloud_retry: &RefCell<HashMap<usize, CloudRetry>>,
) -> usize {
    let mut reclassified = 0usize;
    {
        let mut owner = shots_owner.lock().unwrap_or_else(|e| e.into_inner());
        // The tick holds its own clone of this `Arc`, so `make_mut` clones the Vec once — a few
        // hundred small structs, and only on the tick where something actually arrived.
        owner.amend(|v| {
            for &idx in idxs {
                if let Some(shot) = v.get_mut(idx) {
                    shot.cloud_placeholder = false;
                    if falcon_decode::reclassify_hydrated(shot) {
                        reclassified += 1;
                    }
                }
            }
        });
    }
    let mut ct = cloud_tagged.borrow_mut();
    let mut cr = cloud_retry.borrow_mut();
    for idx in idxs {
        ct.remove(idx);
        cr.remove(idx);
    }
    reclassified
}

/// 2026-10-28 (the cloud-only round, design 6) — **A PHOTO ON SCREEN HAS LANDED: ARE ITS FILES ON THIS
/// DEVICE NOW?** Viewing a cloud-only photo downloads it (the one download the rule allows), and its
/// frame landing is the event that proves the file read. So for each photo on screen whose frame
/// landed this tick (`film.cloud_landed`, queued by `step_upload_drain`):
///   * each of its notes (files found only in the cloud) is re-checked, metadata only, and dropped if
///     the file is local now, with `thumb_gen` bumped so its tile asks again and Falcon's own
///     thumbnail replaces the stage's frame standing in for it (owner answer 2);
///   * the scan's tag is dropped once NEITHER file is online-only ([`drop_cloud_tags`]), so RAW export
///     and the whole folder's preparation stop treating it as cloud. Viewing in JPEG mode downloads
///     only the JPEG, so a pair whose RAW is still in the cloud keeps its tag (the plan's side effect).
///
/// From an event, not a state, so it cannot loop: one or two metadata calls per landing, and only for
/// a photo with a note or a tag; a local folder pays one empty-`Vec` check a tick.
///
/// FALSIFIER (L28): drop the tag without the re-check and
/// `a_landing_on_screen_heals_its_notes_and_drops_the_tag_only_when_all_local` reddens on the pair.
pub(crate) fn step_cloud_landed_with(
    gen_now: u64,
    shots: &[Shot],
    film: &Film,
    shots_owner: &std::sync::Mutex<crate::identity::LiveList>,
    cloud_tagged: &RefCell<HashSet<usize>>,
    cloud_retry: &RefCell<HashMap<usize, CloudRetry>>,
    thumb_gen: &Cell<u64>,
    probe: impl Fn(&std::path::Path) -> bool,
) {
    let landed = std::mem::take(&mut *film.cloud_landed.borrow_mut());
    if landed.is_empty() {
        return;
    }
    let mut seen: Vec<usize> = Vec::with_capacity(landed.len());
    let mut healed = 0usize;
    let mut untag: Vec<usize> = Vec::new();
    for idx in landed {
        if seen.contains(&idx) {
            continue;
        }
        seen.push(idx);
        let Some(shot) = shots.get(idx) else { continue };
        healed += heal_cloud_notes(idx, gen_now, shot, &film.cloud_skipped, &probe);
        if cloud_tagged.borrow().contains(&idx) && !support::shot_is_cloud_only(shot, &probe) {
            untag.push(idx);
        }
    }
    if healed > 0 {
        thumb_gen.set(thumb_gen.get().wrapping_add(1));
    }
    if !untag.is_empty() {
        drop_cloud_tags(&untag, shots_owner, cloud_tagged, cloud_retry);
    }
    if healed > 0 || !untag.is_empty() {
        log_event(&format!(
            "cloud: a photo on screen is on this device now — {healed} cloud note(s) dropped, {} scan tag(s) dropped",
            untag.len()
        ));
    }
}

/// The cloud-only round: at most this many cloud notes are re-checked per 30 s sweep (metadata only,
/// on the interface thread), nearest the current photo first.
pub(crate) const CLOUD_SWEEP_MAX: usize = 150;

/// The cloud-only round: what the 30 s sweep needs beyond the scan's tags — the workers' notes, the
/// photos on screen or near the current one (`near`: the filmstrip's window, the Review panel's and the
/// grid dock's tiles, the photos beside the current one and the Compare halves, the preview window),
/// and the counter that makes the key-gated tiles ask again.
pub(crate) struct CloudSweep<'a> {
    pub(crate) notes: &'a support::CloudNotes,
    pub(crate) c: usize,
    pub(crate) near: &'a dyn Fn(usize) -> bool,
    pub(crate) thumb_gen: &'a Cell<u64>,
}

/// v0.8.24 (D3): timed retry sweep for cloud (OneDrive) placeholder shots. Their per-session failure
/// latches (fast / detail / thumb / roi / the dims probe) would otherwise be PERMANENT — an offline or
/// sync-paused placeholder that failed to decode once would look broken for the whole session. Every
/// ~30 s, and ONLY while some placeholder is tagged or a file is noted (the gate ⇒ zero cost on
/// local-only folders), for each TAGGED shot that has actually LATCHED a failure under the current
/// generation: re-stat the file (metadata-only — no data read, no hydration), DROP the tag if it has
/// hydrated since scan (so the shot goes fully-normal), and CLEAR its failure latches so the normal
/// pipeline re-attempts. Bounded to tagged ∩ failed, under the current gen only (the (gen,idx) latch
/// discipline; stale-gen entries are already unreadable and get cleared on swap).
///
/// 2026-10-28 (the cloud-only round, design 6 / owner answer 2): …AND THE WORKERS' NOTES OF PHOTOS ON
/// SCREEN OR NEAR THE CURRENT ONE (`cloud.near`), up to [`CLOUD_SWEEP_MAX`], nearest first: a file
/// downloaded outside Falcon ("Always keep on this device", a Finder download) leaves the notes and
/// its tile asks again (`thumb_gen`), within about 30 s. A file still in the cloud keeps its note, so
/// the tile does not flicker and the file is never read. Notes further away wait until they come on
/// screen or the folder is reopened. `probe` is `falcon_decode::file_is_cloud_placeholder` in
/// production (the `run_thumb_job_with` seam).
///
/// FALSIFIER (L28): drop the notes pass and `the_sweep_finds_a_file_downloaded_outside_falcon`
/// reddens with the note kept; drop the `near` bound and its probe count reddens.
pub(crate) fn step_cloud_retry_with(
    now: Instant,
    gen_now: u64,
    shots: &[Shot],
    // v1.0.0-rc TAIL (skeptic B, Y2): the OWNER of the shot list, not the tick's snapshot. Rule (1)
    // forbids the scan from reading a cloud placeholder, so such a file is classified by its NAME —
    // and if the name lies, every tier fails. This sweep is the only place that learns the file has
    // ARRIVED, so it is the only place that can correct the answer; it takes the `Arc<Vec<Shot>>`
    // behind the mutex and re-stamps the hydrated entries copy-on-write. Indices, names and order
    // are untouched, so nothing keyed on them is invalidated.
    shots_owner: &std::sync::Mutex<crate::identity::LiveList>,
    cloud_tagged: &RefCell<HashSet<usize>>,
    last_sweep: &RefCell<Instant>,
    fast_failed: &Mutex<HashSet<(u64, usize)>>,
    det_failed: &RefCell<HashSet<usize>>,
    thumb_failed: &Mutex<HashSet<(u64, usize)>>,
    roi_failed: &Mutex<HashSet<(u64, usize)>>,
    dims_requested: &RefCell<HashSet<usize>>,
    // v0.8.183 (W7): per-shot attempt + backoff bookkeeping, folder-scoped exactly like the latches
    // it governs (cleared at `apply_scan` beside `cloud_tagged`). Dropped for a shot the moment it
    // hydrates, so a file that comes down and later fails for a different reason starts fresh.
    cloud_retry: &RefCell<HashMap<usize, CloudRetry>>,
    cloud: CloudSweep<'_>,
    probe: impl Fn(&std::path::Path) -> bool,
) {
    // Zero-cost gate FIRST: nothing tagged and nothing noted (local-only folder) → return without
    // touching the clock. One uncontended lock a tick.
    let noted = !cloud.notes.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
    if cloud_tagged.borrow().is_empty() && !noted {
        return;
    }
    if now.duration_since(*last_sweep.borrow()) < Duration::from_secs(30) {
        return;
    }
    *last_sweep.borrow_mut() = now;

    // Snapshot the tagged indices so the loop can mutate cloud_tagged (drop hydrated) without holding its
    // borrow across the per-shot latch work.
    let tagged: Vec<usize> = cloud_tagged.borrow().iter().copied().collect();
    let mut hydrated: Vec<usize> = Vec::new();
    let mut retried = 0usize;
    for idx in tagged {
        // Bound to tagged shots that actually LATCHED a failure — an un-failed placeholder (never visited,
        // or decoded fine because it was hydrated at decode time) needs no retry and no re-stat I/O.
        let is_failed = det_failed.borrow().contains(&idx)
            || fast_failed.lock().unwrap_or_else(|p| p.into_inner()).contains(&(gen_now, idx))
            || thumb_failed.lock().unwrap_or_else(|p| p.into_inner()).contains(&(gen_now, idx))
            || roi_failed.lock().unwrap_or_else(|p| p.into_inner()).contains(&(gen_now, idx));
        if !is_failed {
            continue;
        }
        // Re-stat (metadata-only, hydration-safe): has the file come down since scan? If the marker is
        // gone, drop the tag after the loop so the shot returns to fully-normal handling.
        //
        // v0.8.183 (W7): the re-stat is DELIBERATELY still uncapped — it is metadata-only, it costs
        // no hydration, and it is the one thing here with a real event behind it. What is capped is
        // the LATCH CLEARING below, which is what makes every tier re-open the file.
        let mut is_hydrated = false;
        if let Some(shot) = shots.get(idx) {
            let still = support::shot_is_cloud_only(shot, &probe);
            if !still {
                hydrated.push(idx);
                is_hydrated = true;
            }
        }
        // v0.8.183 (W7): …and a shot that is STILL a placeholder gets the EXIF path's discipline —
        // a cap and a backoff — because "offline" is a state that persists for hours and nothing
        // here observed that the previous N sweeps had all failed. Each unbounded sweep re-opened
        // every wanted placeholder (on Files-On-Demand a file open IS a hydration request, i.e.
        // network I/O the user may be paying for) and flickered every broken-thumb glyph through
        // "loading" and back, every 30 s, for the whole session. A shot that HAS hydrated skips the
        // gate entirely and its bookkeeping is dropped: the world genuinely changed.
        if is_hydrated {
            cloud_retry.borrow_mut().remove(&idx);
        } else {
            let state = cloud_retry.borrow().get(&idx).copied();
            if !cloud_retry_due(state, now, CLOUD_RETRY_CAP) {
                continue;
            }
            let attempts = state.map_or(0, |s| s.attempts).saturating_add(1);
            cloud_retry.borrow_mut().insert(
                idx,
                CloudRetry { attempts, next_at: Some(now + cloud_retry_backoff(attempts)) },
            );
        }
        // Clear this shot's per-session failure latches so the normal pipeline re-attempts (whether still a
        // placeholder — sync may have resumed — or freshly hydrated). (gen,idx) latches: current gen only.
        det_failed.borrow_mut().remove(&idx);
        dims_requested.borrow_mut().remove(&idx);
        fast_failed.lock().unwrap_or_else(|p| p.into_inner()).remove(&(gen_now, idx));
        thumb_failed.lock().unwrap_or_else(|p| p.into_inner()).remove(&(gen_now, idx));
        roi_failed.lock().unwrap_or_else(|p| p.into_inner()).remove(&(gen_now, idx));
        retried += 1;
    }
    // v1.0.0-rc TAIL (skeptic B, Y2): THE FILE HAS ARRIVED, SO ASK IT WHAT IT IS. Until this
    // existed, a dehydrated OneDrive PNG named `.JPG` was the one file the round could not fix: the
    // scan was forbidden to read it, so it kept the name's answer, and this sweep then cleared the
    // latches every 30 s so all three tiers could re-fail as a JPEG — indefinitely, until the user
    // thought to leave the folder and come back, a step he has no way to discover.
    // The cloud-only round: the tag leaves through the one helper the landing re-check uses, which
    // also clears `Shot::cloud_placeholder` (the sweep used to leave it, so RAW export kept refusing a
    // RAW that had come down); a hydrated photo's notes are stale too.
    let reclassified = if hydrated.is_empty() { 0 } else { drop_cloud_tags(&hydrated, shots_owner, cloud_tagged, cloud_retry) };
    let mut healed = 0usize;
    if !hydrated.is_empty() && noted {
        let mut n = cloud.notes.lock().unwrap_or_else(|e| e.into_inner());
        let before = n.len();
        n.retain(|&(_, i, _)| !hydrated.contains(&i));
        healed += before - n.len();
    }
    // …and the notes of photos on screen or near the current one, bounded, nearest first.
    if noted {
        let mut near: Vec<(usize, support::CloudFile)> = cloud
            .notes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|&&(g, i, _)| g == gen_now && (cloud.near)(i))
            .map(|&(_, i, f)| (i, f))
            .collect();
        near.sort_by_key(|&(i, f)| (i.abs_diff(cloud.c), f == support::CloudFile::Raw));
        near.truncate(CLOUD_SWEEP_MAX);
        let mut seen: Vec<usize> = Vec::new();
        for (i, _) in near {
            if seen.contains(&i) {
                continue;
            }
            seen.push(i);
            if let Some(shot) = shots.get(i) {
                healed += heal_cloud_notes(i, gen_now, shot, cloud.notes, &probe);
            }
        }
    }
    if healed > 0 {
        cloud.thumb_gen.set(cloud.thumb_gen.get().wrapping_add(1));
        log_event(&format!(
            "cloud-retry: {healed} file(s) noted as only in the cloud are on this device now — their tiles ask again"
        ));
    }
    if reclassified > 0 {
        log_event(&format!(
            "cloud-retry: {reclassified} newly-downloaded file(s) re-classified from their BYTES (the scan could only read their names)"
        ));
    }
    if retried > 0 || !hydrated.is_empty() {
        log_event(&format!(
            "cloud-retry: cleared failure latches for {retried} placeholder shot(s); {} hydrated since scan",
            hydrated.len()
        ));
    }
}

/// 2026-10-28 (the cloud-only round, design 6): a photo is on this device again — the landing
/// re-check and the 30 s sweep. Cloud state comes through the probe (no test can make a
/// placeholder); nothing here reads a file.
#[cfg(test)]
mod cloud_only_tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn pair(i: usize) -> Shot {
        Shot {
            id: i,
            name: format!("P_{i:04}"),
            has_raw: true,
            has_jpg: true,
            raw: Some(PathBuf::from(format!("C:/f/P_{i:04}.CR3"))),
            jpg: Some(PathBuf::from(format!("C:/f/P_{i:04}.JPG"))),
            kind: SrcKind::Jpeg,
            cloud_placeholder: true,
            sniffed: None,
        }
    }

    /// **A PHOTO ON SCREEN THAT LANDS HEALS ITS NOTES, AND LOSES THE SCAN'S TAG ONLY WHEN BOTH FILES
    /// ARE HERE.** Photo 1 (viewed in RAW mode, say) has both files on this device now: its notes go,
    /// its tile asks again (`thumb_gen`), and its tag leaves `cloud_tagged`, the retry ledger and the
    /// shared shot list. Photo 2 was viewed in JPEG mode, which downloads only the JPEG: its JPEG's
    /// note goes, its RAW's stays, and it keeps its tag, so RAW export still refuses the cloud RAW
    /// (the plan's side effect, told to the owner). A landing re-checks a photo once, however many
    /// times it is queued; nothing landed costs nothing.
    ///
    /// FALSIFIER (L28): drop the tag without `shot_is_cloud_only`'s re-check and photo 2 loses its
    /// tag; skip `heal_cloud_notes` and photo 1 keeps its notes.
    #[test]
    fn a_landing_on_screen_heals_its_notes_and_drops_the_tag_only_when_all_local() {
        let shots: Vec<Shot> = (0..4).map(pair).collect();
        let owner = std::sync::Mutex::new(crate::identity::LiveList::unlanded(shots.clone()));
        let film = Film::new();
        let tagged = RefCell::new(HashSet::from([1usize, 2]));
        let retry = RefCell::new(HashMap::from([(1usize, CloudRetry::default()), (2, CloudRetry::default())]));
        let tg = Cell::new(0u64);
        {
            let mut n = film.cloud_skipped.lock().unwrap();
            n.insert((5, 1, support::CloudFile::Finished));
            n.insert((5, 2, support::CloudFile::Finished));
            n.insert((5, 2, support::CloudFile::Raw));
            n.insert((5, 3, support::CloudFile::Finished)); // not on screen: never landed
        }
        let raw2 = shots[2].raw.clone().unwrap();
        let probes = Cell::new(0usize);
        let probe = |p: &Path| {
            probes.set(probes.get() + 1);
            p == raw2.as_path()
        };
        film.cloud_landed.borrow_mut().extend([1, 2, 1]);
        step_cloud_landed_with(5, &shots, &film, &owner, &tagged, &retry, &tg, probe);
        assert_eq!(
            *film.cloud_skipped.lock().unwrap(),
            HashSet::from([(5, 2, support::CloudFile::Raw), (5, 3, support::CloudFile::Finished)]),
            "the local files' notes went; the cloud RAW's and the unvisited photo's stayed"
        );
        assert_eq!(tg.get(), 1, "the healed tiles ask again");
        assert_eq!(*tagged.borrow(), HashSet::from([2]), "the tag goes only when both files are here");
        assert!(!retry.borrow().contains_key(&1) && retry.borrow().contains_key(&2), "…and its retry ledger with it");
        let live = owner.lock().unwrap().clone();
        assert!(!live[1].cloud_placeholder, "the shared list says photo 1 is local (RAW export, rescans)");
        assert!(live[2].cloud_placeholder, "…and photo 2 is still cloud");
        assert!(film.cloud_landed.borrow().is_empty(), "the landings are consumed");
        let spent = probes.get();
        step_cloud_landed_with(5, &shots, &film, &owner, &tagged, &retry, &tg, probe);
        assert_eq!(probes.get(), spent, "nothing landed: no metadata call");
    }

    /// **THE 30 S SWEEP FINDS A FILE DOWNLOADED OUTSIDE FALCON NEAR THE CURRENT PHOTO, KEEPS ONE
    /// STILL IN THE CLOUD, AND NEVER LOOKS FAR AWAY** (owner answer 2). A local folder (nothing tagged,
    /// nothing noted) does not even read the clock.
    ///
    /// FALSIFIER (L28): drop the notes pass and photo 10's note stays; drop the `near` bound and the
    /// far photo is probed; drop the empty gate and the local folder's sweep stamps the clock.
    #[test]
    fn the_sweep_finds_a_file_downloaded_outside_falcon() {
        let shots: Vec<Shot> = (0..1000).map(pair).collect();
        let owner = std::sync::Mutex::new(crate::identity::LiveList::unlanded(shots.clone()));
        let film = Film::new();
        let tagged = RefCell::new(HashSet::new());
        let retry = RefCell::new(HashMap::new());
        let (ff, tf, rf) = (Mutex::new(HashSet::new()), Mutex::new(HashSet::new()), Mutex::new(HashSet::new()));
        let (df, dims) = (RefCell::new(HashSet::new()), RefCell::new(HashSet::new()));
        let tg = Cell::new(0u64);
        let long_ago = Instant::now() - Duration::from_secs(60);
        let last = RefCell::new(long_ago);
        let near = |i: usize| i.abs_diff(10) <= 5;
        let still = shots[11].jpg.clone().unwrap();
        let far = shots[900].jpg.clone().unwrap();
        let asked: RefCell<Vec<PathBuf>> = RefCell::new(Vec::new());
        let probe = |p: &Path| {
            asked.borrow_mut().push(p.to_path_buf());
            p == still.as_path() || p == far.as_path()
        };
        let sweep = |now: Instant| {
            step_cloud_retry_with(
                now, 5, &shots, &owner, &tagged, &last, &ff, &df, &tf, &rf, &dims, &retry,
                CloudSweep { notes: &film.cloud_skipped, c: 10, near: &near, thumb_gen: &tg },
                probe,
            )
        };
        // A local folder: nothing tagged, nothing noted — the gate returns before the clock.
        sweep(Instant::now());
        assert_eq!(*last.borrow(), long_ago, "a local folder pays nothing");
        assert!(asked.borrow().is_empty());
        {
            let mut n = film.cloud_skipped.lock().unwrap();
            n.insert((5, 10, support::CloudFile::Finished)); // downloaded outside Falcon since
            n.insert((5, 11, support::CloudFile::Finished)); // still in the cloud
            n.insert((5, 900, support::CloudFile::Finished)); // far away
        }
        sweep(Instant::now());
        assert_eq!(
            *film.cloud_skipped.lock().unwrap(),
            HashSet::from([(5, 11, support::CloudFile::Finished), (5, 900, support::CloudFile::Finished)]),
            "the downloaded file's note went; the cloud one stayed (no flicker, never read)"
        );
        assert_eq!(tg.get(), 1, "its tile asks again");
        assert!(!asked.borrow().contains(&far), "a far photo is not probed: it waits to come near");
        assert_eq!(asked.borrow().len(), 2, "one metadata call per near note");
        // Within 30 s of that sweep, nothing runs again.
        let n = asked.borrow().len();
        sweep(Instant::now());
        assert_eq!(asked.borrow().len(), n, "every ~30 s, not every tick");
    }
}
