//! Sort order: the sort methods and their saved spec, natural name order, `sort_shots` and `sort_scanned_shots`, and
//! the Date taken pass that reads capture dates (its memo, threads, the wait before a sort, and the landing holds
//! while it runs).
use super::*;

// ── v0.8.49: universal shot sorting (the position-chip menu) ─────────────────────────────────
// The scan's native order (BTreeMap by stem = name ascending) stays the baseline; an explicit sort
// layer re-orders the freshly-scanned Vec<Shot> BEFORE anything indexes it, so every existing
// index-keyed store (ratings/marks/rotations/caches) is built against the sorted order and the whole
// re-sort rides the proven folder-swap choke point (apply_scan). Platform-neutral by construction —
// fs metadata + falcon_decode::read_date_taken only; nothing Windows-specific.

/// The photo-useful sort methods (owner directive 2026-07-16). Explorer-like set minus the
/// photo-irrelevant ones (Status/Tags); plus Falcon's own star rating (cheap — it's in the selection
/// map). Dimensions was DELIBERATELY deferred: it needs a folder-wide header probe per file with no
/// per-camera payoff (bodies shoot one size) — the recipe mirrors the Date-taken pass (see sort_key).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SortMethod {
    Name,
    Taken,    // EXIF DateTimeOriginal, mtime fallback (and mtime for cloud placeholders — no hydration)
    Modified, // file system modified time
    Created,  // file system creation time (mtime fallback where unsupported)
    Size,     // primary file's on-disk size
    Kind,     // the tile badge label (JPG / R+J / RAW / TIFF …) — what the user sees
    Rating,   // Falcon's 0..5 stars from the selection map
}
impl SortMethod {
    /// The Slint bridge encoding (ui.rs `sort-method`): 0 Name / 1 Taken / 2 Modified / 3 Created /
    /// 4 Size / 5 Kind / 6 Rating. Out-of-range → Name (defensive).
    pub(crate) fn from_i32(v: i32) -> Self {
        match v {
            1 => SortMethod::Taken,
            2 => SortMethod::Modified,
            3 => SortMethod::Created,
            4 => SortMethod::Size,
            5 => SortMethod::Kind,
            6 => SortMethod::Rating,
            _ => SortMethod::Name,
        }
    }
    pub(crate) fn as_i32(self) -> i32 {
        match self {
            SortMethod::Name => 0,
            SortMethod::Taken => 1,
            SortMethod::Modified => 2,
            SortMethod::Created => 3,
            SortMethod::Size => 4,
            SortMethod::Kind => 5,
            SortMethod::Rating => 6,
        }
    }
    /// The persistence token (settings.json / falcon_review_data.json `sort` attr).
    pub(crate) fn token(self) -> &'static str {
        match self {
            SortMethod::Name => "name",
            SortMethod::Taken => "taken",
            SortMethod::Modified => "modified",
            SortMethod::Created => "created",
            SortMethod::Size => "size",
            SortMethod::Kind => "kind",
            SortMethod::Rating => "rating",
        }
    }
    pub(crate) fn from_token(s: &str) -> Option<Self> {
        Some(match s {
            "name" => SortMethod::Name,
            "taken" => SortMethod::Taken,
            "modified" => SortMethod::Modified,
            "created" => SortMethod::Created,
            "size" => SortMethod::Size,
            "kind" => SortMethod::Kind,
            "rating" => SortMethod::Rating,
            _ => return None,
        })
    }
}
/// Encode a (method, direction) pair for persistence — `"taken.desc"` / `"name.asc"`.
pub(crate) fn encode_sort_spec(m: SortMethod, desc: bool) -> String {
    format!("{}.{}", m.token(), if desc { "desc" } else { "asc" })
}
/// Tolerant decode: a bare token reads as ascending; an unknown token → None (caller falls back).
pub(crate) fn decode_sort_spec(s: &str) -> Option<(SortMethod, bool)> {
    let (m, d) = s.split_once('.').unwrap_or((s, "asc"));
    Some((SortMethod::from_token(m)?, d == "desc"))
}
/// Resolve the sort to APPLY to a folder. Precedence (v0.8.61 owner rule): the folder's own JSON
/// attr (folders carrying falcon_review_data.json keep their spec there — owner rule 3) → the capped
/// settings MRU → **Name ascending**. An UNCONFIGURED folder always opens name-sorted; a menu pick
/// applies immediately and records per the cap/json rules, but where nothing was recorded the next
/// open is Name again. `cap == 0` = sort memory OFF: per-folder memory is neither read nor written,
/// so EVERY open is Name ascending and picks are session-scoped (they re-sort the open folder but
/// nothing persists them). The v0.8.49 global last-used (`Settings.sort_last_used`) no longer
/// participates in resolution — it is retained as a legacy WRITE-ONLY field (see the Settings doc).
/// Pure; unit-tested.
pub(crate) fn resolve_sort_spec(
    json_attr: Option<&str>,
    sort_lru: &[(String, String)],
    dir: &str,
    cap: usize,
) -> (SortMethod, bool) {
    if cap == 0 {
        return (SortMethod::Name, false);
    }
    json_attr
        .and_then(decode_sort_spec)
        .or_else(|| lru_get(sort_lru, dir).as_deref().and_then(decode_sort_spec))
        .unwrap_or((SortMethod::Name, false))
}

/// SystemTime → unix seconds (pre-epoch → negative; sorts correctly either side).
pub(crate) fn systemtime_epoch(t: std::time::SystemTime) -> i64 {
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}
/// EXIF `"YYYY:MM:DD HH:MM:SS"` → unix-ish seconds (timezone-naive — fine for ORDERING; days via the
/// standard civil-from-date conversion, no date-crate dependency). Tolerates `-` separators and a
/// missing time part; the all-zero "unset" stamp some cameras write fails validation → None (the
/// caller falls back to mtime). Pure; unit-tested.
pub(crate) fn exif_datetime_epoch(s: &str) -> Option<i64> {
    let mut v = [0i64; 6];
    let mut n = 0usize;
    for tok in s.split(|c: char| !c.is_ascii_digit()).filter(|t| !t.is_empty()) {
        if n == 6 {
            break;
        }
        v[n] = tok.parse().ok()?;
        n += 1;
    }
    if n < 3 {
        return None;
    }
    let (y, mo, d, h, mi, se) = (v[0], v[1], v[2], v[3], v[4], v[5]);
    // v0.8.151: the TIME fields are range-checked too, and that is not symmetry for its own sake.
    // These are `i64`s parsed straight out of a photograph's EXIF — untrusted bytes — and only the
    // date half was guarded, so `"2024:01:01 9223372036854775807:00:00"` parsed successfully and
    // `h * 3600` overflowed: a release build wrapped to a nonsense sort key (Cargo's default
    // `overflow-checks = false`) and a debug build or a `cargo test` PANICKED. A parser on hostile
    // input fails closed; the caller already has a total fallback (the file's mtime).
    // `se` allows 60 for a leap second, which real cameras do write.
    if !(1..=9999).contains(&y)
        || !(1..=12).contains(&mo)
        || !(1..=31).contains(&d)
        || !(0..=23).contains(&h)
        || !(0..=59).contains(&mi)
        || !(0..=60).contains(&se)
    {
        return None;
    }
    // days_from_civil (proleptic Gregorian; Hinnant) — y/mo/d → days since 1970-01-01.
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    // Belt to the guard above: with y ≤ 9999 and the time fields bounded this cannot overflow, so
    // the `?` is unreachable today — and it is here so that widening any of those ranges later
    // degrades to "no Date-taken key" instead of to a panic.
    days.checked_mul(86400)?.checked_add(h * 3600 + mi * 60 + se)
}

/// Session-global Date-taken cache: primary path → (mtime at read, parsed epoch). The folder-wide
/// EXIF read is paid ONCE per file per session (validated by mtime); later re-sorts / move-op
/// rescans under an active Date-taken sort hit the cache. Mutex — a date read's threads, the scan
/// workers' sorts and the interface thread's sort all reach it. Rows enter through
/// [`merge_taken_rows`] only, so the order a reread gives doesn't change during a read.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
static TAKEN_CACHE: Mutex<BTreeMap<PathBuf, (Option<std::time::SystemTime>, Option<i64>)>> =
    Mutex::new(BTreeMap::new());

/// v0.8.151: the bound [`TAKEN_CACHE`] never had. It was the ONE per-shot memo in this partition
/// with no reset at the folder-swap chokepoint — every sibling has one (`OrientCache::reset`,
/// `RotState::clear_indexed`, `reseed_xmp_journal`, `reset_fast_cost`, `hwheic::note_folder_swap`,
/// all four tier structs) — so it grew with "every distinct path this process has ever computed a
/// Date-taken key for": ~1 MB per `bigtest`-sized folder, held for the session, forever.
///
/// 50,000 entries ≈ 10 MB of `PathBuf`s, which is ~8 of the largest folder the app is documented
/// against and far past any single sort. It is deliberately NOT a per-folder clear: clearing at the
/// swap would make a sort→swap→sort-back sequence re-read every file's EXIF.
const TAKEN_CACHE_MAX: usize = 50_000;

/// PURE: has the Date-taken memo outgrown its bound? Split out so the RULE is testable without a
/// 50,000-file folder. The eviction is WHOLESALE — a `BTreeMap` carries no recency, and inventing
/// an LRU for a cache whose whole value is "within one sort of one folder" would be machinery for
/// a case that does not happen. A clear costs the next sort its EXIF reads, once.
fn taken_cache_full(len: usize) -> bool {
    len >= TAKEN_CACHE_MAX
}

/// One shot's Date-taken sort key, from what is known, with no read and no stat, so a sort can't stall
/// the interface thread at any scale. In this order:
/// - a row for this exact modified time: its date (read and no date: the modified time);
/// - a row for another modified time: the stored date, so a rotated or re-saved photo keeps its place
///   until it is read again. Otherwise it would jump in the order and the next Delete's position
///   landing would miss;
/// - no row: the modified time, which the listing carries for free, also for a cloud-only photo.
fn taken_key(row: impl Fn(&PathBuf) -> Option<(Option<std::time::SystemTime>, Option<i64>)>, shot: &Shot, modified: Option<std::time::SystemTime>) -> i64 {
    let Some(p) = primary_file(shot) else { return 0 };
    let file_date = modified.map(systemtime_epoch).unwrap_or(0);
    match row(p) {
        Some((at, date)) if at == modified => date.unwrap_or(file_date),
        Some((at, date)) => date.or(at.map(systemtime_epoch)).unwrap_or(file_date),
        None => file_date,
    }
}

/// How many dates a reread may read, when no read is running for the folder.
/// This keeps the normal flow right: a photo saved beside the original, or a few rotated ones, sort to
/// their real date at the next reread. Anything larger waits for the next open's date read.
pub(crate) const INLINE_DATE_READS: usize = 32;

/// R3: read at most `budget` photos that have no row for their listed modified time, and store them.
/// Never a cloud-only photo, by the scan's tag or by the listing's metadata. Runs before the sort, on a
/// file operation's reread and a Library member's listing: the sort itself reads nothing.
pub(crate) fn read_dates_inline(shots: &[Shot], metadata: &BTreeMap<PathBuf, std::fs::Metadata>, budget: usize) -> usize {
    read_dates_inline_with(shots, metadata, budget, falcon_decode::metadata_is_cloud_placeholder, |shot, stamp| {
        read_taken_row_with(shot, stamp, falcon_decode::metadata_is_cloud_placeholder, falcon_decode::file_is_cloud_placeholder)
    })
}

fn read_dates_inline_with(
    shots: &[Shot],
    metadata: &BTreeMap<PathBuf, std::fs::Metadata>,
    budget: usize,
    meta_is_cloud: impl Fn(&std::fs::Metadata) -> bool,
    read: impl Fn(&Shot, Option<std::time::SystemTime>) -> Option<TakenRow>,
) -> usize {
    if budget == 0 {
        return 0;
    }
    let unread: Vec<(&Shot, Option<std::time::SystemTime>)> = {
        let memo = TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        shots.iter().filter_map(|s| {
            let p = primary_file(s)?;
            let meta = metadata.get(p);
            let stamp = meta.and_then(|m| m.modified().ok());
            if s.cloud_placeholder || meta.is_some_and(&meta_is_cloud) || matches!(memo.get(p), Some((at, _)) if *at == stamp) {
                return None;
            }
            Some((s, stamp))
        }).take(budget).collect()
    };
    let rows: Vec<TakenRow> = unread.into_iter().filter_map(|(s, stamp)| read(s, stamp)).collect();
    let reads = rows.len();
    merge_rows_into(&mut TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()), rows);
    reads
}

// ─── Date taken sort (2 November): ONE BACKGROUND READ OF THE CAPTURE DATES ─────────────────────
// Owner: "re-sorting large folder was very slow". The first Date taken sort of 16,775 photos left
// the order unchanged for 14 to 24 s with nothing on screen, because the dates were read one file at
// a time. `TakenPass` reads them on several threads at below-normal priority and holds what it read,
// so the memo only changes where the landing is about to read it: a Delete during the read rereads
// the same order, and its position-number landing stays right.

/// One photo's answer from a date read: its primary file, the modified time the answer is good for,
/// and the capture date in the sort's seconds, `None` when the photo was read and has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TakenRow {
    pub(crate) path: PathBuf,
    pub(crate) modified: Option<std::time::SystemTime>,
    pub(crate) date: Option<i64>,
}

/// The file a photo's Date-taken key belongs to: the finished image, else the RAW.
pub(super) fn primary_file(shot: &Shot) -> Option<&PathBuf> {
    shot.jpg.as_ref().or(shot.raw.as_ref())
}

/// Read one photo's capture date without touching the memo. `None` (no row) for a file that can't be
/// asked about or lives only in the cloud: the scan's tag is fresh only at the scan, so a fresh stat
/// asks again, and `read_date_taken_with` asks before it falls back to the RAW. A file freed up during
/// the session is never read, so never downloaded. The row's time is `stamp`, the listing's own
/// (`listing_stamps`), because that is what the sort compares it with; the stat's time is only the
/// fallback for a file the listing didn't have.
fn read_taken_row_with(
    shot: &Shot,
    stamp: Option<std::time::SystemTime>,
    meta_is_cloud: impl Fn(&std::fs::Metadata) -> bool,
    path_is_cloud: impl Fn(&std::path::Path) -> bool,
) -> Option<TakenRow> {
    let p = primary_file(shot)?;
    let meta = std::fs::metadata(p).ok()?;
    if shot.cloud_placeholder || meta_is_cloud(&meta) {
        return None;
    }
    // `p` was just found local; only another file (a pair's RAW) needs asking.
    let date = falcon_decode::read_date_taken_with(shot, |q: &std::path::Path| q != p.as_path() && path_is_cloud(q))
        .and_then(|s| exif_datetime_epoch(&s));
    Some(TakenRow { path: p.clone(), modified: stamp.or_else(|| meta.modified().ok()), date })
}

/// PURE: rows enter a memo. The bound is asked once, before any row goes in, so a pass never clears
/// its own results halfway and a folder larger than the bound keeps all of them. Only rows new to the
/// memo count: a folder's own rows coming back must not cost the other folders theirs.
fn merge_rows_into(memo: &mut BTreeMap<PathBuf, (Option<std::time::SystemTime>, Option<i64>)>, rows: Vec<TakenRow>) -> bool {
    let arriving = rows.iter().filter(|r| !memo.contains_key(&r.path)).count();
    let cleared = arriving > 0 && taken_cache_full(memo.len() + arriving);
    if cleared {
        memo.clear();
    }
    for r in rows {
        memo.insert(r.path, (r.modified, r.date));
    }
    cleared
}

/// The memo's one way in for a date read. Called just before a landing, on the worker of an open that
/// finished inside its wait, and for a cancelled read, whose rows stay good for the session.
pub(crate) fn merge_taken_rows(rows: Vec<TakenRow>) {
    if rows.is_empty() {
        return;
    }
    let (at, count) = (Instant::now(), rows.len());
    let cleared = merge_rows_into(&mut TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()), rows);
    if cleared {
        log_event(&format!(
            "date-taken cache: cleared at {TAKEN_CACHE_MAX} entries (session bound) — the next \
             sort re-reads its EXIF once"
        ));
    }
    log_event(&format!("date read: merged {count} rows in {} ms", at.elapsed().as_millis()));
}

/// PURE: how many threads read dates. Half the logical cores, so the photo on screen keeps the other
/// half, and never more than 8: on a laptop the owner was told about 5 to 9 s for 16,775 photos.
pub(crate) fn date_read_threads_for(cores: usize) -> usize {
    (cores / 2).clamp(1, 8)
}

/// What a date read needs, taken when it starts. `stamps` is the listing the photos came from.
pub(crate) struct PassInput {
    pub(crate) dir: PathBuf,
    pub(crate) shots: Arc<Vec<Shot>>,
    pub(crate) stamps: ListingStamps,
    /// An open's read, handed over behind a list in file-date order: `shots` is the scan's own order,
    /// and this is the direction. The read works out the final order for the comparison in
    /// [`PassHandle::same_order_as`].
    pub(crate) order_desc: Option<bool>,
    /// Sort memory is on, so a `falcon.cache` here would be used again.
    pub(crate) write_allowed: bool,
}

/// What a finished read holds until its landing.
pub(super) struct FinishedPass {
    pub(super) rows: Vec<TakenRow>,
    order: Option<Vec<PathBuf>>,
}

/// A date read's file reader. Injected so a test can hold it, count it or make it panic.
type PassReader = Arc<dyn Fn(&Shot, Option<std::time::SystemTime>) -> Option<TakenRow> + Send + Sync>;

/// One running date read. Everything here is read and written across threads; the rows stay inside
/// until [`PassHandle::merge_finished`] or the cancel path hands them to the memo.
pub(crate) struct TakenPass {
    pub(crate) dir: PathBuf,
    done: AtomicUsize,
    total: AtomicUsize,
    /// `total` is known: the photos still unread have been worked out.
    counted: AtomicBool,
    cancel: AtomicBool,
    started: Instant,
    pub(super) finished: Mutex<Option<FinishedPass>>,
    pub(super) ended: AtomicBool,
}

/// `ended` is set from here, so a panic anywhere in a pass still ends it and no card can stick.
struct PassEnded(Arc<TakenPass>);
impl Drop for PassEnded {
    fn drop(&mut self) {
        self.0.ended.store(true, Ordering::SeqCst);
    }
}

impl TakenPass {
    pub(crate) fn start(input: PassInput) -> PassHandle {
        let reader: PassReader = Arc::new(|shot, stamp| {
            read_taken_row_with(shot, stamp, falcon_decode::metadata_is_cloud_placeholder, falcon_decode::file_is_cloud_placeholder)
        });
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        Self::start_with(input, reader, date_read_threads_for(cores))
    }

    pub(super) fn start_with(input: PassInput, read: PassReader, threads: usize) -> PassHandle {
        let pass = Arc::new(TakenPass {
            dir: input.dir.clone(),
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            counted: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            started: Instant::now(),
            finished: Mutex::new(None),
            ended: AtomicBool::new(false),
        });
        let worker = pass.clone();
        let spawned = std::thread::Builder::new().name("falcon-dates".into()).spawn(move || {
            let _ended = PassEnded(worker.clone());
            crate::prep_priority::lower_current_thread();
            run_taken_pass(&worker, input, read, threads);
        });
        if let Err(e) = spawned {
            log_event(&format!("date read: couldn't start its thread ({e})"));
            pass.ended.store(true, Ordering::SeqCst);
        }
        PassHandle(pass)
    }
}

/// The pass itself, on its own thread: known dates first, then what is still unread on `threads`
/// readers. The claim loop is falcon-decode's `scan_io`, including its fallback when a thread won't
/// start. A panic inside a reader (a damaged RAW in the RAW library) costs that photo its date, stored
/// as read with none, so it isn't tried again on every open.
fn run_taken_pass(pass: &TakenPass, input: PassInput, read: PassReader, threads: usize) {
    let PassInput { dir, shots, stamps, order_desc, write_allowed } = input;
    let stamp_of = |p: &PathBuf| stamps.get(p).map(|s| s.1);
    let mut rows = Vec::new();
    let mut unread = Vec::new();
    let mut cloud_only = Vec::new();
    {
        let memo = TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        for (i, shot) in shots.iter().enumerate() {
            let Some(p) = primary_file(shot) else { continue };
            let stamp = stamp_of(p);
            match memo.get(p) {
                Some(&(modified, date)) if modified == stamp => rows.push(TakenRow { path: p.clone(), modified, date }),
                _ if shot.cloud_placeholder => cloud_only.push(i),
                _ => unread.push(i),
            }
        }
    }
    // What `falcon.cache` already knows, opened only if some photo is unknown to the memo. A row needs
    // this listing's exact modified time, so a stale one is simply read again. Cloud-only photos take
    // their rows too: they can't be read, and a later write must not lose what is known about them.
    let mut from_file = 0;
    if !unread.is_empty() || !cloud_only.is_empty() {
        if let Some(known) = load_date_cache(&dir) {
            let mut apply = |i: &usize| -> bool {
                let Some(p) = primary_file(&shots[*i]) else { return false };
                let stamp = stamp_of(p);
                match stamp.and_then(|t| known.date_of(p, t)) {
                    Some(date) => {
                        rows.push(TakenRow { path: p.clone(), modified: stamp, date });
                        from_file += 1;
                        true
                    }
                    None => false,
                }
            };
            unread.retain(|i| !apply(i));
            cloud_only.iter().for_each(|i| { apply(i); });
        }
    }
    pass.total.store(unread.len(), Ordering::SeqCst);
    pass.counted.store(true, Ordering::SeqCst);
    let width = threads.clamp(1, 8).min(unread.len().max(1));
    let next = AtomicUsize::new(0);
    let read_next = || {
        let mut out = Vec::new();
        while !pass.cancel.load(Ordering::SeqCst) {
            let Some(&i) = unread.get(next.fetch_add(1, Ordering::SeqCst)) else { break };
            let shot = &shots[i];
            let stamp = primary_file(shot).and_then(&stamp_of);
            let row = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(shot, stamp))).unwrap_or_else(|_| {
                log_event("date read: a photo's date read panicked; it sorts by its modified time");
                primary_file(shot).map(|p| TakenRow { path: p.clone(), modified: stamp, date: None })
            });
            match row {
                Some(row) => {
                    out.push(row);
                    pass.done.fetch_add(1, Ordering::SeqCst);
                }
                // Freed up since the scan, or gone: not a photo this read can finish.
                None => {
                    pass.total.fetch_sub(1, Ordering::SeqCst);
                }
            }
        }
        out
    };
    let read_rows: Vec<TakenRow> = if width <= 1 {
        read_next()
    } else {
        std::thread::scope(|scope| {
            let mut out = Vec::new();
            let mut workers = Vec::new();
            for _ in 0..width {
                let spawned = std::thread::Builder::new().name("falcon-dates".into()).spawn_scoped(scope, || {
                    crate::prep_priority::lower_current_thread();
                    read_next()
                });
                match spawned {
                    Ok(worker) => workers.push(worker),
                    Err(_) => out.extend(read_next()),
                }
            }
            for worker in workers {
                out.extend(worker.join().unwrap_or_default());
            }
            out
        })
    };
    let reads = read_rows.len();
    rows.extend(read_rows);
    let cancelled = pass.cancel.load(Ordering::SeqCst);
    let ms = pass.started.elapsed().as_millis();
    log_event(&format!("date read: reads={reads} from-file={from_file} threads={width} ms={ms} outcome={}", if cancelled { "cancelled" } else { "finished" }));
    if cancelled {
        // Valid for the session, so choosing another sort and coming back resumes from here. A
        // cancelled read writes nothing: the file would say the read was complete.
        merge_taken_rows(rows);
        return;
    }
    if date_cache_should_write(classify_date_cache(&dir), shots.len(), reads, rows.len(), write_allowed) {
        date_cache_taken::submit(&dir, rows.clone(), reads, shots.len());
    }
    let order = order_desc.map(|desc| taken_order_with(&shots, &stamps, &rows, desc));
    *pass.finished.lock().unwrap_or_else(|e| e.into_inner()) = Some(FinishedPass { rows, order });
    // The handle may have gone between the check above and this publish: its Drop found nothing.
    if pass.cancel.load(Ordering::SeqCst) {
        if let Some(finished) = pass.finished.lock().unwrap_or_else(|e| e.into_inner()).take() {
            merge_taken_rows(finished.rows);
        }
    }
}

/// The order `sort_scanned_shots` will give once `rows` are in the memo, as primary files, worked out
/// on the read's own thread. `shots` is the scan's order, the same input the sort has, so ties match.
fn taken_order_with(shots: &[Shot], stamps: &ListingStamps, rows: &[TakenRow], desc: bool) -> Vec<PathBuf> {
    let read: HashMap<&PathBuf, (Option<std::time::SystemTime>, Option<i64>)> =
        rows.iter().map(|r| (&r.path, (r.modified, r.date))).collect();
    let keys: Vec<i64> = {
        let memo = TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        shots.iter().map(|s| {
            let stamp = primary_file(s).and_then(|p| stamps.get(p)).map(|st| st.1);
            taken_key(|p| read.get(p).copied().or_else(|| memo.get(p).copied()), s, stamp)
        }).collect()
    };
    let mut idx: Vec<usize> = (0..shots.len()).collect();
    idx.sort_by(|&a, &b| if desc { keys[b].cmp(&keys[a]) } else { keys[a].cmp(&keys[b]) });
    idx.into_iter().filter_map(|i| primary_file(&shots[i]).cloned()).collect()
}

/// R2: how long an open waits for its date read when 2,000 or fewer photos are unread. Long enough for
/// a shoot-sized folder to land once, in the right order. Above that the wait ends once the read has
/// loaded what it knows.
pub(crate) const TAKEN_WAIT: Duration = Duration::from_millis(1500);
/// R2: the most unread photos an open waits for.
const TAKEN_WAIT_MAX_UNREAD: usize = 2_000;

/// PURE: the second half of the wait. See [`TAKEN_WAIT_MAX_UNREAD`].
fn taken_wait_worthwhile(unread: usize) -> bool {
    unread <= TAKEN_WAIT_MAX_UNREAD
}

/// Runs on an open's worker, just before its sort, for Date taken only. Starts the date read and waits,
/// bounded. Finished in time: the rows go in the memo here and the sort that follows gives the right
/// order, one landing, and `None`. Otherwise the list lands in file-date order (the only stand-in
/// order there is) and this handle goes along in `ScanDone`. A retired `ScanDone` drops the handle,
/// which stops the read.
pub(crate) fn taken_before_sort(input: PassInput, cancelled: &dyn Fn() -> bool) -> Option<PassHandle> {
    wait_for_taken_pass(TakenPass::start(input), cancelled, TAKEN_WAIT)
}

fn wait_for_taken_pass(handle: PassHandle, cancelled: &dyn Fn() -> bool, limit: Duration) -> Option<PassHandle> {
    let at = Instant::now();
    let pass = &handle.0;
    let counted = crate::photo_open::request_taken(|| pass.counted.load(Ordering::SeqCst) || pass.ended.load(Ordering::SeqCst), cancelled, limit);
    if counted && taken_wait_worthwhile(pass.total.load(Ordering::SeqCst)) {
        crate::photo_open::request_taken(|| pass.ended.load(Ordering::SeqCst), cancelled, limit.saturating_sub(at.elapsed()));
    }
    if handle.ended() {
        handle.merge_finished();
        return None;
    }
    Some(handle)
}

/// The owner of a running date read. Dropping it stops the read (per file, so within one read per
/// thread) and keeps what was read, so a landing elsewhere or a retired `ScanDone` needs no other code.
pub(crate) struct PassHandle(pub(super) Arc<TakenPass>);

impl PassHandle {
    pub(crate) fn dir(&self) -> &Path {
        &self.0.dir
    }

    pub(crate) fn ended(&self) -> bool {
        self.0.ended.load(Ordering::SeqCst)
    }

    /// Put the finished rows in the memo, for the landing that is about to read them.
    pub(crate) fn merge_finished(&self) {
        let finished = self.0.finished.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(finished) = finished {
            merge_taken_rows(finished.rows);
        }
    }

    /// What the progress card shows: photos read, photos to read, time since the read started, and
    /// whether it is still reading.
    pub(crate) fn progress(&self) -> (usize, usize, Duration, bool) {
        let pass = &self.0;
        (pass.done.load(Ordering::SeqCst), pass.total.load(Ordering::SeqCst), pass.started.elapsed(), !pass.ended.load(Ordering::SeqCst))
    }

    /// R5: would the final order be the one `on_screen` already has? `false` if this read worked out
    /// no order.
    pub(crate) fn same_order_as(&self, on_screen: &[Shot]) -> bool {
        let finished = self.0.finished.lock().unwrap_or_else(|e| e.into_inner());
        finished.as_ref().and_then(|f| f.order.as_ref()).is_some_and(|order| on_screen.iter().filter_map(primary_file).eq(order.iter()))
    }
}

impl Drop for PassHandle {
    fn drop(&mut self) {
        self.0.cancel.store(true, Ordering::SeqCst);
        self.merge_finished();
    }
}

/// The date read of the folder on screen, as the interface thread holds it.
pub(crate) struct ActivePass {
    pub(crate) handle: PassHandle,
    /// A Date taken pick waiting for this read, with its direction. The order on screen and the
    /// folder's sort memory stay the old ones until it lands, so a Delete during the read rereads the
    /// same order and closing Falcon leaves the old order for next time.
    pub(crate) pick: Option<bool>,
    /// A read handed over from an open: the folder generation it landed with, and whether the final
    /// order has been compared with that landing's list yet.
    pub(crate) handed_over_at: Option<u64>,
    pub(crate) order_checked: bool,
}

impl ActivePass {
    pub(crate) fn picked(handle: PassHandle, desc: bool) -> Self {
        Self { handle, pick: Some(desc), handed_over_at: None, order_checked: false }
    }

    pub(crate) fn handed_over(handle: PassHandle, generation: u64) -> Self {
        Self { handle, pick: None, handed_over_at: Some(generation), order_checked: false }
    }

    /// R5, asked once when the read ends: a read handed over from an open whose final order is what is
    /// on screen needs no landing, so its reread, its pause and the Info panel's blank don't happen.
    /// Only if nothing has reread the folder since that landing, and no pick is waiting behind it.
    pub(crate) fn order_is_settled(&mut self, generation: u64, on_screen: &[Shot]) -> bool {
        if self.order_checked || !self.handle.ended() || self.pick.is_some() {
            return false;
        }
        self.order_checked = true;
        self.handed_over_at == Some(generation) && self.handle.same_order_as(on_screen)
    }
}

/// PURE: does a running date read outlive this landing? Another folder never keeps it. In this folder
/// a pick's read outlives the old-order rereads it is waiting behind; any other read stops when the
/// list leaves Date taken. A generation change alone means nothing (known issue O1).
pub(crate) fn pass_survives_landing(same_folder: bool, sort_is_taken: bool, picked: bool) -> bool {
    same_folder && (sort_is_taken || picked)
}

/// PURE: what the sort menu shows after a landing. `apply_scan` writes the applied sort back onto the
/// menu, so a reread during a pick's read has to put the pick back: the person chose it and sees it
/// in the menu while the list waits.
pub(crate) fn menu_sort(applied: (SortMethod, bool), pending_pick: Option<bool>) -> (SortMethod, bool) {
    pending_pick.map_or(applied, |desc| (SortMethod::Taken, desc))
}

/// A sort choice goes in the folder's memory: its review file's attrs where it has one (no slot in
/// the list), else the capped list of recent folders. `cap` 0 means sort memory is off.
pub(crate) fn remember_sort(cap: usize, json_folder: bool, attrs: &mut FolderAttrs, lru: &mut Vec<(String, String)>, dir: &str, spec: String) {
    if cap == 0 {
        return;
    }
    if json_folder {
        attrs.sort = Some(spec); // the attr IS the memory (flushed with the selection; rule 3)
    } else {
        lru_upsert(lru, dir, &spec, cap);
    }
}

/// PURE: is the progress card up? A wait a person can feel shows that it's working: only past a second
/// (a quick read shows nothing), and not for the last moment of a read (no flash just before it goes).
pub(crate) fn date_card_shows(running: bool, elapsed: Duration, done: usize, total: usize) -> bool {
    if !running || elapsed < Duration::from_secs(1) || done >= total {
        return false;
    }
    // Nothing read yet says nothing about the rate, and that is when showing it matters most.
    done == 0 || elapsed.as_secs_f64() / done as f64 * (total - done) as f64 >= 0.3
}

/// The card's one sentence. Its numbers are plain digits (the owner, 19 November 2026: "DO NOT use commas for ANY
/// numbers it is unnecessary").
pub(crate) fn date_card_text(done: usize, total: usize) -> String {
    tr_format!("Reading capture dates: {done} of {total}", done = done, total = total)
}

/// How long after the last wheel or drag on the filmstrip or the grid a landing waits, so it doesn't
/// snap back a list someone is scrolling through. Tuned on clicking.
pub(crate) const LANDING_SCROLL_SETTLE: Duration = Duration::from_secs(2);

/// What a landing that arrives on its own has to wait for, because every landing closes or ends it
/// (`reset_transient_ui`, `view.reset_for_swap`), or because its own reread lands first. Export and
/// Copy picks are not here: they end in no reread and can run for minutes. Nor is the
/// zoom tile overlay: a kept view brings it back.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LandingHolds {
    pub(crate) modal_open: bool,
    pub(crate) ctx_open: bool,
    pub(crate) sel_ctx_open: bool,
    pub(crate) sort_open: bool,
    /// The title bar's folder row's menu, or the list behind its "…".
    pub(crate) row_menus_open: bool,
    pub(crate) scanning: bool,
    pub(crate) opening_photo: bool,
    /// Move rejected or Empty is running, or the file queue isn't quiet (a delete, a Recover, an Undo move).
    pub(crate) position_op: bool,
    /// A file operation's reread is wanted or running (it lands first, in the order on screen). Only a
    /// Date taken landing reads this. The reread's own holds leave it out, or it would wait for itself.
    pub(crate) reload_pending: bool,
    pub(crate) applying_rotations: bool,
    pub(crate) film_dragging: bool,
    pub(crate) scrubbing: bool,
    pub(crate) scrolled_lately: bool,
    pub(crate) reopen_pending: bool,
}

impl LandingHolds {
    pub(crate) fn any(self) -> bool {
        let Self { modal_open, ctx_open, sel_ctx_open, sort_open, row_menus_open, scanning, opening_photo,
            position_op, reload_pending, applying_rotations, film_dragging, scrubbing, scrolled_lately, reopen_pending } = self;
        modal_open || ctx_open || sel_ctx_open || sort_open || row_menus_open || scanning || opening_photo
            || position_op || reload_pending || applying_rotations || film_dragging || scrubbing || scrolled_lately || reopen_pending
    }

    /// The interface's half of the terms, read from the window. The rest are the app's own state.
    pub(crate) fn from_window(app: &MainWindow) -> Self {
        Self {
            modal_open: app.get_modal_open(),
            ctx_open: app.get_ctx_open(),
            sel_ctx_open: app.get_sel_ctx_open(),
            sort_open: app.get_sort_open(),
            row_menus_open: app.get_row_menu_open() || app.get_row_list_open(),
            scanning: app.get_scanning(),
            opening_photo: app.get_opening_photo(),
            ..Self::default()
        }
    }
}

/// PURE: a free scroll holds a landing only for a moment after the last input. A strip left scrolled
/// stays that way until the next navigation, so `!film_follow` alone could hold it forever.
pub(crate) fn scrolled_lately(film_follow: bool, grid_open: bool, since_input: Option<Duration>) -> bool {
    (!film_follow || grid_open) && since_input.is_some_and(|d| d < LANDING_SCROLL_SETTLE)
}

/// What the tick does with a date read this time round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PassDue {
    /// Still reading.
    Reading,
    /// Read, and the order on screen is already the final one: nothing lands.
    Settled,
    /// Read, and something the landing would close is open.
    Hold,
    /// Land now.
    Land,
}

/// PURE: see [`PassDue`]. There is no timeout on a hold, because nothing is lost by waiting.
pub(crate) fn pass_landing_due(ended: bool, settled: bool, held: bool) -> PassDue {
    if !ended {
        PassDue::Reading
    } else if settled {
        PassDue::Settled
    } else if held {
        PassDue::Hold
    } else {
        PassDue::Land
    }
}

/// Build only the selected key. Both the photo scan and the Library's compact rows supply
/// the same primary-file facts. Names borrow their stem once, before the sort.
pub(crate) enum PhotoSortKey<'a> {
    Name(&'a str),
    Number(i64),
    Kind(String),
}

pub(crate) fn photo_sort_key<'a>(
    method: SortMethod,
    name: impl FnOnce() -> &'a str,
    taken: impl FnOnce() -> i64,
    listing: impl FnOnce() -> (Option<std::time::SystemTime>, Option<std::time::SystemTime>, u64),
    badge: impl FnOnce() -> String,
    rating: impl FnOnce() -> u8,
) -> PhotoSortKey<'a> {
    use PhotoSortKey::*;
    match method {
        SortMethod::Name => Name(name()),
        SortMethod::Taken => Number(taken()),
        SortMethod::Modified => Number(listing().0.map_or(0, systemtime_epoch)),
        SortMethod::Created => {
            let (modified, created, _) = listing();
            Number(created.or(modified).map_or(0, systemtime_epoch))
        }
        SortMethod::Size => Number(listing().2 as i64),
        SortMethod::Kind => Kind(badge()),
        SortMethod::Rating => Number(i64::from(rating())),
    }
}

impl PhotoSortKey<'_> {
    /// Direction affects only the chosen key. Callers keep folder and scan ties ascending.
    pub(crate) fn compare(&self, other: &Self, descending: bool) -> std::cmp::Ordering {
        use PhotoSortKey::*;
        let cmp = match (self, other) {
            (Name(a), Name(b)) => natural_name_cmp(a, b),
            (Number(a), Number(b)) => a.cmp(b),
            (Kind(a), Kind(b)) => a.cmp(b),
            _ => unreachable!("one method per photo order"),
        };
        if descending { cmp.reverse() } else { cmp }
    }
}

// ─────────────────────────── natural (Explorer-like) name order (v0.8.61) ───────────────────────
// The owner's ruling: Name sort compares like Explorer (StrCmpLogicalW semantics, approximated in
// pure Rust) — digit runs as WHOLE numbers (`a2b` < `a10b`), text runs case-insensitively, unicode
// stems stably by codepoint. This deliberately replaces v0.8.49's "Name-asc == scan order no-op".
//
// TOTAL-ORDER PROOF SHAPE (Rust's sort panics on a non-total comparator, so this matters): each
// name deterministically decomposes into alternating digit/text runs; the comparator is exactly a
// lexicographic compare of those run sequences, where each run maps to a per-string key —
//   digit run → (0, numeric value, digit count)   [value via stripped-len-then-bytes: no overflow]
//   text  run → (1, chars folded to ASCII-lowercase; non-ASCII kept as the raw codepoint)
// A lexicographic order over per-element total orders is a total order; keys are functions of one
// string alone, so antisymmetry/transitivity hold by construction (and are property-tested in sort_order_tests.rs).
// Leading-zero ties are deterministic: equal numeric value → FEWER digits first (`1` < `01`); equal
// value + equal length ⇒ identical run ⇒ Equal. A digit run sorts BEFORE a text run at the same
// position (Explorer lists `1.jpg` before `a.jpg`), and a fully-equal prefix puts the shorter name
// first. Case-insensitively-equal names return Equal — the STABLE sort keeps their scan order.

/// Split off the leading run of `s`: (run, is_digit_run, rest). `s` must be non-empty.
fn nat_take_run(s: &str) -> (&str, bool, &str) {
    let digit = s.as_bytes()[0].is_ascii_digit();
    // A boundary between ASCII digits and other bytes is always a UTF-8 boundary.
    let end = s.bytes().position(|b| b.is_ascii_digit() != digit).unwrap_or(s.len());
    (&s[..end], digit, &s[end..])
}

/// Two ASCII digit runs as whole numbers, without parsing (arbitrary length, no overflow):
/// strip leading zeros → longer stripped run = bigger value; same magnitude → byte compare IS the
/// numeric compare; equal value → fewer total digits first (the deterministic leading-zero rule).
fn nat_cmp_digits(a: &str, b: &str) -> std::cmp::Ordering {
    let (sa, sb) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb)).then_with(|| a.len().cmp(&b.len()))
}

/// Two text runs, case-insensitively: ASCII folds to lowercase; non-ASCII compares by raw
/// codepoint (deterministic for unicode stems like `截屏…` without locale tables).
fn nat_cmp_text(a: &str, b: &str) -> std::cmp::Ordering {
    if a == b { return std::cmp::Ordering::Equal; }
    // UTF-8 bytes have the same lexicographic order as Unicode scalar values. ASCII
    // case folding leaves the bytes of every multibyte character intact.
    a.bytes().map(|b| b.to_ascii_lowercase()).cmp(b.bytes().map(|b| b.to_ascii_lowercase()))
}

/// Natural (Explorer-like) filename comparison — see the block comment above for the contract and
/// the total-order argument. Pure; property-tested (antisymmetry + transitivity on a nasty fixture
/// set) plus concrete pins in `sort_tests`.
pub(crate) fn natural_name_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut ra, mut rb) = (a, b);
    loop {
        match (ra.is_empty(), rb.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Less, // exhausted prefix sorts first
            (false, true) => return Ordering::Greater,
            (false, false) => {}
        }
        let (run_a, dig_a, rest_a) = nat_take_run(ra);
        let (run_b, dig_b, rest_b) = nat_take_run(rb);
        let ord = match (dig_a, dig_b) {
            (true, true) => nat_cmp_digits(run_a, run_b),
            (false, false) => nat_cmp_text(run_a, run_b),
            (true, false) => return Ordering::Less, // digits sort before text (Explorer)
            (false, true) => return Ordering::Greater,
        };
        if ord != Ordering::Equal {
            return ord;
        }
        (ra, rb) = (rest_a, rest_b);
    }
}

/// A byte-sorted scan of one exact prefix followed by decimal identifiers is already
/// lexicographically sorted *within each width*. For unpadded numbers the general natural
/// comparator orders widths first; for fixed-width numbers byte order is already correct
/// even with padding. Keep the scan order of ties. Mixed padding or other names use the
/// full comparator. The 32 bins cover common identifiers; longer numbers still sort normally.
/// The outer option says the optimization applies; the inner option is the required permutation.
fn numbered_name_rows(shots: &[Shot]) -> Option<Option<Vec<u32>>> {
    let first = shots.first()?.name.as_str();
    let prefix = first.trim_end_matches(|c: char| c.is_ascii_digit());
    if prefix.len() == first.len() { return None; }
    let first_width = first.len() - prefix.len();
    let mut widths = [0usize; 32];
    let (mut padded, mut fixed, mut ordered) = (false, true, true);
    let mut previous = 0;
    for shot in shots {
        let digits = shot.name.strip_prefix(prefix)?.as_bytes();
        let width = digits.len();
        if width == 0 || width >= widths.len() || !digits.iter().all(u8::is_ascii_digit) { return None; }
        fixed &= width == first_width;
        padded |= width > 1 && digits[0] == b'0';
        if padded && !fixed { return None; }
        ordered &= previous <= width;
        previous = width;
        widths[width] += 1;
    }
    if ordered { return Some(None); }
    let mut start = 0;
    for count in &mut widths {
        let length = *count;
        *count = start;
        start += length;
    }
    let mut rows = vec![0; shots.len()];
    for (row, shot) in shots.iter().enumerate() {
        let next = &mut widths[shot.name.len() - prefix.len()];
        rows[*next] = row as u32;
        *next += 1;
    }
    Some(Some(rows))
}

/// The stable ascending Name order of a scan. Both the ordinary view and the Library use
/// this same builder; absence of a permutation means the input is already in that order.
pub(crate) fn ascending_name_rows(shots: &[Shot], byte_sorted: bool) -> Option<Vec<u32>> {
    use PhotoSortKey::Name;
    if byte_sorted {
        if let Some(order) = numbered_name_rows(shots) { return order; }
    }
    if shots.windows(2).all(|p| !Name(&p[0].name).compare(&Name(&p[1].name), false).is_gt()) { return None; }
    let mut rows: Vec<u32> = (0..u32::try_from(shots.len()).expect("folder row count fits u32")).collect();
    rows.sort_by(|&a, &b| Name(&shots[a as usize].name).compare(&Name(&shots[b as usize].name), false));
    Some(rows)
}

/// Re-order `shots` by the sorted index permutation, then reassign sequential ids so the
/// scan_folder id==index invariant holds for the swap machinery (shared by every sort method).
fn apply_sort_permutation(shots: &mut Vec<Shot>, idx: impl IntoIterator<Item = usize>) {
    let mut slots: Vec<Option<Shot>> = std::mem::take(shots).into_iter().map(Some).collect();
    *shots = idx.into_iter().map(|i| slots[i].take().expect("permutation is a bijection")).collect();
    for (i, s) in shots.iter_mut().enumerate() {
        s.id = i;
    }
}

/// v0.8.85: build the FOLDER-AWARE thumbnail number-chip plan from the live shot list — the same
/// `seq_stem()` inputs `make_film_item` feeds the chip. Order-independent (see
/// `falcon_decode::tile_number_plan`), so a re-sort re-derives an identical plan.
///
/// v0.8.155 (D3, owner ruling Q14): CALLED AT FOLDER OPEN ONLY. v0.8.85's contract was the
/// opposite — "recomputed on every folder rebuild … so the plan never goes stale relative to the
/// visible file set" — and the owner ruled the other way: the plan's column choice is folder-wide
/// and majority-gated, so a mid-session delete could relabel badges on photographs the user never
/// touched. The gate lives at the single `apply_scan` call site (folder_opening.rs), which carries the full
/// edge enumeration; a new row's seed (`folder_table::FolderRow::new`) is the other caller.
pub(crate) fn plan_from_shots(shots: &[Shot]) -> falcon_decode::TileNumberPlan {
    let seqs: Vec<String> = shots.iter().map(|s| s.seq_stem()).collect();
    let refs: Vec<&str> = seqs.iter().map(|s| s.as_str()).collect();
    falcon_decode::tile_number_plan(&refs)
}

/// Re-order a freshly-scanned shot list by (method, direction), then reassign sequential ids so the
/// scan_folder id==index invariant holds for the swap machinery. STABLE: equal keys keep the scan
/// order — the deterministic tie-break, in BOTH directions (descending flips only the key compare,
/// never the ties). PAIR KEY: a RAW+JPG pair sorts as one unit by its PRIMARY file (the finished
/// image, else the RAW) — the file the badge/reveal/copy paths treat as the shot's face. `sel`
/// feeds the Rating method (names → stars); pass the folder's selection map. v0.8.61 (owner
/// ruling): Name is a NATURAL Explorer-like order ([`natural_name_cmp`] — `a1b` < `a2b` < `a10b`),
/// deliberately replacing v0.8.49's "Name-asc == scan order no-op" — the default folder order
/// visibly changes for stems Explorer and byte order disagree on (intended).
#[cfg(test)]
pub(crate) fn sort_shots(shots: &mut Vec<Shot>, method: SortMethod, desc: bool, sel: &BTreeMap<String, Sel>) {
    sort_scanned_shots(shots, method, desc, sel, &BTreeMap::new());
}

/// Sort the same metadata snapshot the scan used, instead of repeating a stat for
/// every photo before the first frame. Legacy/non-scan callers may pass an empty map.
pub(crate) fn sort_scanned_shots(
    shots: &mut Vec<Shot>,
    method: SortMethod,
    desc: bool,
    sel: &BTreeMap<String, Sel>,
    metadata: &BTreeMap<PathBuf, std::fs::Metadata>,
) {
    if shots.is_empty() {
        return;
    }
    if method == SortMethod::Name && !desc && u32::try_from(shots.len()).is_ok() {
        let byte_sorted = shots.windows(2).all(|p| p[0].name <= p[1].name);
        if let Some(rows) = ascending_name_rows(shots, byte_sorted) {
            apply_sort_permutation(shots, rows.into_iter().map(|row| row as usize));
        } else {
            for (i, shot) in shots.iter_mut().enumerate() { shot.id = i; }
        }
        return;
    }
    let idx = keyed_order(shots, method, desc, |_, s| sel.get(&s.name).map_or(0, |x| x.rating),
        |p| metadata.get(p).and_then(|m| m.modified().ok()),
        |p| {
            // Only legacy callers without a complete scan can require a stat.
            let fallback;
            let meta = metadata.get(p);
            let meta = if meta.is_some() { meta } else {
                fallback = std::fs::metadata(p).ok();
                fallback.as_ref()
            };
            meta.map_or((None, None, 0), |m| (m.modified().ok(), m.created().ok(), m.len()))
        });
    apply_sort_permutation(shots, idx);
}

/// The one keyed sort under [`sort_scanned_shots`] and [`order_known`]: each photo's key is built
/// once, from where the caller holds it, and a STABLE sort keeps the input order for equal keys.
/// `rating` is asked with the photo's place in `shots`; `modified` is the date-taken fallback's
/// time and `listing` the (modified, created, size) of a primary file. The answer is the order, as
/// places in `shots`.
fn keyed_order(
    shots: &[Shot],
    method: SortMethod,
    desc: bool,
    rating: impl Fn(usize, &Shot) -> u8,
    modified: impl Fn(&Path) -> Option<std::time::SystemTime>,
    listing: impl Fn(&Path) -> (Option<std::time::SystemTime>, Option<std::time::SystemTime>, u64),
) -> Vec<usize> {
    let memo = (method == SortMethod::Taken).then(|| TAKEN_CACHE.lock().unwrap_or_else(|e| e.into_inner()));
    let keys: Vec<_> = shots.iter().enumerate().map(|(i, s)| {
        let primary = primary_file(s);
        photo_sort_key(method, || s.name.as_str(), || taken_key(
            |p| memo.as_ref().and_then(|m| m.get(p).copied()), s,
            primary.and_then(|p| modified(p)),
        ), || primary.map_or((None, None, 0), |p| listing(p)), || s.badge_label(), || rating(i, s))
    }).collect();
    drop(memo);
    let mut idx: Vec<usize> = (0..shots.len()).collect();
    idx.sort_by(|&a, &b| keys[a].compare(&keys[b], desc));
    idx
}

/// The ORDER-ONLY re-sort (lag8, 1 December 2026): the list on screen in another order, from what
/// memory already holds, with no folder listed and no file opened. A sort pick used to list the
/// whole folder again on the interface thread (0.8 s at 45 000 photos) only to read keys the list
/// already had: the name, the badge, the live ratings, the listing's size, modified and created
/// times ([`ListingStamps`]), and the dates read so far (the memo, with the modified time for a
/// photo whose date is not read, as the scan sorts it).
///
/// It equals a fresh listing sorted the same way: a listing comes in byte order of the names (one
/// folder's names are unique), so that order is put back first and the stable sort then keeps it
/// for equal keys, in both directions. `ratings` are the live ones, in the order of `live`; the
/// answer gives them back in the new order, beside the photos, so the landing can tell whether a
/// star changed while this ran (`support::carry_live_review_of`).
/// A file with no stamp sorts as one with no times and no size, as a failed stat did. The third
/// answer is, for each place of the new order, the photo's place in `live`.
/// Runs on a worker (`resort`); the result's ids are its positions, as a listing's are.
/// `written` is what Falcon itself wrote since the listing (`OwnWrites`): a listing now would read its stamps.
pub(crate) fn order_known(live: &[Shot], ratings: &[i32], method: SortMethod, desc: bool, stamps: &ListingStamps,
    written: &crate::library_saving::rotations::OwnWrites) -> (Vec<Shot>, Vec<i32>, Vec<usize>) {
    let mut rows: Vec<usize> = (0..live.len()).collect();
    rows.sort_by(|&a, &b| live[a].name.cmp(&live[b].name));
    let stars: Vec<i32> = rows.iter().map(|&i| ratings.get(i).copied().unwrap_or(0)).collect();
    let mut shots: Vec<Shot> = rows.iter().map(|&i| live[i].clone()).collect();
    let order: Vec<usize> = if method == SortMethod::Name && !desc && u32::try_from(shots.len()).is_ok() {
        ascending_name_rows(&shots, true).map_or_else(|| (0..shots.len()).collect(), |rows| rows.into_iter().map(|row| row as usize).collect())
    } else {
        let stamp = |p: &Path| written.stamp(p, stamps.get(p).copied());
        keyed_order(&shots, method, desc, |i, _| stars[i].clamp(0, 5) as u8,
            |p| stamp(p).map(|(_, t)| t),
            |p| stamp(p).map_or((None, stamps.created(p), 0), |(len, t)| (Some(t), stamps.created(p), len)))
    };
    let ratings = order.iter().map(|&i| stars[i]).collect();
    let from = order.iter().map(|&i| rows[i]).collect();
    apply_sort_permutation(&mut shots, order);
    (shots, ratings, from)
}

#[cfg(test)]
#[path = "sort_order_tests.rs"]
mod tests;
