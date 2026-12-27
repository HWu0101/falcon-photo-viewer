//! Opening a folder and where it lands: scan results and how they apply, folder identity and reopen, resolving the
//! target photo, landing by photo, the resume position and when it is offered, and compare's two halves. Also the film
//! strip's drag and hit geometry, the hover preview card, the mark bits and their verbs (`MARK_FLAG`, `MARK_REJECT`,
//! `mark_verb`), and the empty stage's text and the HUD's path.
use super::*;

// ── v0.8.27: filmstrip drag-UP → A/B compare — gesture classification ────────────────────────
/// One strip press's drag classification. The strip's TouchArea (ui.rs) calls
/// `film_drag_classify` on every `moved` until it answers non-Pending, then STICKS with that
/// answer for the rest of the press — no mid-drag reclassification (the call site documents
/// the stickiness contract; this fn is stateless).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilmDragGesture {
    /// Still inside the slop radius — not yet a drag (a release here is a click).
    Pending,
    /// The strip's native scrub/pan. Every ambiguous case (downward, outside the cone, flat)
    /// lands here — the strip must never feel broken.
    Horizontal,
    /// Within ±cone of straight UP → drag the pressed thumb onto the A/B compare drop zones.
    CompareUp,
}
impl FilmDragGesture {
    /// The Slint bridge encoding (ui.rs `film-classify`): 0 pending / 1 horizontal / 2 compare-up.
    pub(crate) fn as_i32(self) -> i32 {
        match self {
            FilmDragGesture::Pending => 0,
            FilmDragGesture::Horizontal => 1,
            FilmDragGesture::CompareUp => 2,
        }
    }
}
/// The classification slop (logical px): below this EUCLIDEAN radius a press is still a click.
/// Deliberately ABOVE the strip's 4px `dragged` arm — film-drag-move keeps feeding below it, so
/// the horizontal scrub's sub-slop feel stays byte-identical to the classifierless strip.
pub(crate) const FILM_DRAG_SLOP: f32 = 10.0;
/// Classify a drag vector from its press point. `dy` is in SCREEN coords (negative = up).
/// PURE — unit-tested in landing_navigation_tests.rs. `cone_deg` is the ± tolerance around straight up (the persisted
/// `film_drag_cone_deg`, DEVELOPER slider, default 20, clamped 5..45): upward inside the cone
/// (`dy < 0 && atan2(|dx|, -dy) ≤ cone`) → CompareUp; downward or outside it → Horizontal.
pub(crate) fn film_drag_classify(dx: f32, dy: f32, slop: f32, cone_deg: f32) -> FilmDragGesture {
    if dx * dx + dy * dy < slop * slop {
        return FilmDragGesture::Pending;
    }
    if dy < 0.0 && dx.abs().atan2(-dy).to_degrees() <= cone_deg {
        return FilmDragGesture::CompareUp;
    }
    FilmDragGesture::Horizontal
}

// ── v0.8.135 (W2c): THE STRIP'S CELL GEOMETRY, SAID ONCE ─────────────────────────────────────
/// The strip's pitch: a 120px thumb plus an 8px gap. Every surface that maps an x on the strip back
/// to a photograph divides by this.
pub(crate) const FILM_CELL_PX: f32 = 128.0;
/// The fraction of a cell the THUMB occupies — 120/128. Past it the pointer is in the 8px gap
/// BETWEEN two thumbs, which is the strip's own empty space.
///
/// This number lived in two places that had to agree and had no way to say so: the hover site's
/// Slint expression (`hov-fx - floor(hov-fx) < 0.9375`, which is why a gap shows no lift) and the
/// Rust receiver's `floor()`, which silently rounded a gap DOWN onto the thumb to its left — so the
/// strip refused to light the cell it then navigated to. Rust consumes [`film_cell_at`]; Slint reads
/// the same constant through the `film-thumb-frac` root property, published once at boot.
pub(crate) const FILM_THUMB_FRAC: f32 = 120.0 / 128.0;
/// The vertical band the thumbs occupy inside the 102px strip (the layout's `y: 11px`, height
/// `parent.height - 22px`). Below it is the strip's floor — empty space, not a photograph.
pub(crate) const FILM_BAND_TOP_PX: f32 = 11.0;
pub(crate) const FILM_BAND_BOT_PX: f32 = 91.0;

/// Where a click at strip-local (`mx`, `my`) landed, resolved against ONE geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilmHit {
    /// On a thumb: the cell index, relative to `film_base` (may be out of the folder's range —
    /// the caller still owns the bounds check against the live length).
    Thumb(i64),
    /// In an 8px inter-thumb gap, or below the thumb band: the strip's genuine empty space.
    Empty,
}

/// v0.8.135 (W2c): map a strip-local point to a cell, or to the strip's empty space.
///
/// PURE, and the whole point is that the GAP is a first-class answer. `floor((mx - off) / 128)`
/// answered `Thumb` for the 8px gap as well, mapping it onto the thumb to its left — so a click in
/// the visible space BETWEEN two photographs navigated to one of them (owner feel-test: "clicking
/// the gaps jumps"). The hover site had always known better and showed no lift there; this makes the
/// receiver agree with what the strip already draws.
#[expect(clippy::manual_range_contains, reason = "the float bounds stay written as comparisons, each edge and NaN as written")]
pub(crate) fn film_cell_at(mx: f32, my: f32, offset_px: f32) -> FilmHit {
    if my < FILM_BAND_TOP_PX || my >= FILM_BAND_BOT_PX {
        return FilmHit::Empty;
    }
    let fx = (mx - offset_px) / FILM_CELL_PX;
    if fx - fx.floor() >= FILM_THUMB_FRAC {
        return FilmHit::Empty;
    }
    FilmHit::Thumb(fx.floor() as i64)
}

// ── v0.8.33 (M8) immersive reveal-linger (pure, unit-tested in landing_navigation_tests.rs) ──
/// Frames of reveal-linger for `secs` seconds at the ~16 ms tick (≈60 frames/s, matching the toast
/// countdown's 300≈5 s convention). Clamped 1..10 s like the DEVELOPER setting. Used by both
/// immersive reveal surfaces (the cull chip + the RAW/zoom peek) via `step_immersive_reveal`.
pub(crate) fn reveal_linger_frames(secs: i32) -> i32 {
    secs.clamp(1, 10) * 60
}
/// One tick of an immersive reveal countdown (pure; mirrors the toast `toast_left` countdown). `hot`
/// = a hold is active THIS frame (the corner zone is hovered, the RAW peek is hovered, or a fresh
/// cull mutation pre-armed it) → reload the full `arm`; otherwise tick toward 0. The surface is
/// visible while the result is `> 0`, so leaving the corner starts a fresh full-linger fade-out.
pub(crate) fn reveal_linger_step(left: i32, hot: bool, arm: i32) -> i32 {
    if hot {
        arm
    } else if left > 0 {
        left - 1
    } else {
        0
    }
}

/// Retire both running and queued results before any explicit-open branch.
pub(crate) fn begin_explicit_scan<T>(
    request: &std::sync::atomic::AtomicU64,
    pending: &Mutex<Option<T>>,
) -> u64 {
    // Same lock order as the publisher. Clear its old result and move the request
    // together, before testing whether this explicit open is a same-folder reload.
    let mut slot = pending.lock().unwrap_or_else(|e| e.into_inner());
    let id = request.fetch_add(1, Ordering::Relaxed) + 1;
    *slot = None;
    id
}

pub(crate) fn log_scan_timing(dir: &Path, scan: &falcon_decode::FolderScan) {
    log_event(&format!(
        "scan: {} shots; enumerate={} ms, headers={} ms ({} reads, {} workers), pair={} ms — {}",
        scan.shots.len(), scan.enumerate_ms, scan.headers_ms, scan.header_reads,
        scan.readers, scan.finish_ms, dir.display(),
    ));
}

/// Publish under the same lock used to advance the request, so late workers
/// cannot overwrite a newer result or revive a canceled same-folder open.
pub(crate) fn publish_latest<T>(request: &std::sync::atomic::AtomicU64, pending: &Mutex<Option<T>>, id: u64, value: T) -> bool {
    let mut slot = pending.lock().unwrap_or_else(|e| e.into_inner());
    if request.load(Ordering::Relaxed) != id { return false; }
    *slot = Some(value);
    true
}

/// The displayed folder survives a failed or superseded open. Keep its empty-folder
/// HUD while scanning; a live photo is rebuilt from current identity on abort so a
/// navigation made during the scan cannot restore an old photo's filename.
#[derive(Default)]
pub(crate) struct ScanHudMemory {
    previous: Option<(slint::SharedString, slint::SharedString, slint::SharedString)>,
    // The title bar's row of folders that went with them (ways A and B).
    previous_crumbs: Vec<crate::title_row::Crumb>,
}
impl ScanHudMemory {
    pub(crate) fn remember(&mut self, app: &MainWindow) {
        if !app.get_scanning() {
            self.previous = Some((app.get_path_text(), app.get_path_mid(), app.get_path_dir()));
            self.previous_crumbs = crate::title_row::photo_crumbs();
        }
    }

    pub(crate) fn restore(&mut self, app: &MainWindow, current: Option<&Shot>) {
        let previous = self.previous.take();
        let previous_crumbs = std::mem::take(&mut self.previous_crumbs);
        // A successful swap already replaced the scanning HUD. An invalid later
        // target must not revive the snapshot from that completed open.
        if !app.get_scanning() { return; }
        let live = current.map(|shot| {
            let path = shot.jpg.as_ref().or(shot.raw.as_ref());
            match (path.and_then(|p| p.parent()), path.and_then(|p| p.file_name())) {
                (Some(dir), Some(file)) => {
                    let (full, mid, folder) = hud_path_tiers(dir, &file.to_string_lossy());
                    ((full.into(), mid.into(), folder.into()), crate::title_row::crumbs(dir, Some(&file.to_string_lossy())))
                }
                _ => (("".into(), "".into(), "".into()), Vec::new()),
            }
        });
        if let Some(((full, mid, folder), crumbs)) = live.or(previous.map(|p| (p, previous_crumbs))) {
            app.set_path_text(full);
            app.set_path_mid(mid);
            app.set_path_dir(folder);
            crate::title_row::set_crumbs(app, &crumbs);
        }
        app.set_scanning(false);
    }
}

pub(crate) struct ResolvedOpen {
    pub(crate) trip: Option<crate::folder_opening::front_nav::Trip>,
    pub(crate) foreground: crate::read_scheduler::ForegroundRead,
    pub(crate) id: u64,
    pub(crate) path: PathBuf,
    pub(crate) requested_at: Instant,
    pub(crate) target: std::io::Result<(PathBuf, Option<String>)>,
    /// R1 alias (1 November safety round): the target folder's physical identity, read on the same
    /// worker (`folder_identity`). The scan carries it to acceptance (`ScanDone::identity`).
    pub(crate) identity: Option<FolderId>,
    /// R1 alias: the on-screen folder's spelling when the target is that folder under another
    /// spelling (`ShownFolder::alias_of`); `begin_resolved` then rescans it with this spelling.
    pub(crate) shown_alias: Option<String>,
}

/// R1 alias (1 November safety round): a folder's physical identity, so two spellings of one
/// folder (a case variant, a junction or link, a mapped drive versus its share) compare equal.
/// Windows: volume serial number plus the 128-bit file ID. Unix (the Mac): `st_dev` plus `st_ino`.
/// Nothing is lower-cased, so two folders on a case-sensitive volume stay two folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FolderId {
    volume: u64,
    file: u128,
}

/// The identity of `dir`, or `None` when it can't be read (then callers fall back to `Path`
/// equality). Filesystem work: call it on a worker only, never on the interface thread.
#[cfg(windows)]
pub(crate) fn folder_identity(dir: &Path) -> Option<FolderId> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    // FILE_ID_INFO, read by class FileIdInfo (18). kernel32's GetFileInformationByHandleEx is
    // already a std import, so the executable's import table is unchanged.
    #[repr(C)]
    struct FileIdInfo { volume_serial_number: u64, file_id: [u8; 16] }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandleEx(file: *mut core::ffi::c_void, class: i32, info: *mut core::ffi::c_void, size: u32) -> i32;
    }
    // FILE_READ_ATTRIBUTES only; FILE_FLAG_BACKUP_SEMANTICS opens a folder. A junction is followed.
    let handle = std::fs::OpenOptions::new().access_mode(0x0080).custom_flags(0x0200_0000).open(dir).ok()?;
    let mut info = FileIdInfo { volume_serial_number: 0, file_id: [0; 16] };
    let ok = unsafe {
        GetFileInformationByHandleEx(handle.as_raw_handle(), 18, (&mut info as *mut FileIdInfo).cast(), std::mem::size_of::<FileIdInfo>() as u32)
    };
    // A zero file ID (some network file systems) identifies nothing.
    (ok != 0 && info.file_id != [0; 16])
        .then(|| FolderId { volume: info.volume_serial_number, file: u128::from_le_bytes(info.file_id) })
}
#[cfg(unix)]
pub(crate) fn folder_identity(dir: &Path) -> Option<FolderId> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(dir).ok()?;
    (metadata.ino() != 0).then(|| FolderId { volume: metadata.dev(), file: metadata.ino() as u128 })
}
#[cfg(not(any(windows, unix)))]
pub(crate) fn folder_identity(_dir: &Path) -> Option<FolderId> {
    None
}

/// R1 alias (1 November safety round): the folder on screen as the last scan landed it: its
/// spelling (the same string as `scanned_dir`) and its identity. Recorded at acceptance
/// (`apply_scan`'s tail); an explicit open snapshots it for its worker (`begin_reload`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ShownFolder(Option<(String, FolderId)>);

impl ShownFolder {
    /// A landing with an identity records it. A landing without one (the synchronous rescan reads
    /// none) keeps the record only while the spelling is the same.
    pub(crate) fn record(&mut self, dir: &str, identity: Option<FolderId>) {
        match identity {
            Some(id) => self.0 = Some((dir.to_owned(), id)),
            None if self.0.as_ref().is_some_and(|(shown, _)| shown != dir) => self.0 = None,
            None => {}
        }
    }

    /// Worker side: the on-screen spelling when `identity` (the target's) is the folder on screen.
    /// A rename keeps a folder's identity, so the on-screen spelling is probed again and must still
    /// name that folder; otherwise a rescan with it would read some other path.
    pub(crate) fn alias_of(&self, identity: Option<FolderId>, probe: impl Fn(&Path) -> Option<FolderId>) -> Option<String> {
        let (shown, id) = self.0.as_ref()?;
        (identity == Some(*id) && probe(Path::new(shown)) == Some(*id)).then(|| shown.clone())
    }
}

/// R1 alias (1 November safety round): `begin_resolved`'s same-folder test. An explicit open of
/// the folder on screen (`shown` = `cur_dir`), as the same `Path` (a trailing separator, a drive
/// letter's case) or as the same physical folder under another spelling (`shown_alias`), rescans
/// it WITH THE ON-SCREEN SPELLING. Every same-folder test that compares strings then agrees
/// (`apply_scan`'s live carry, the review-save record). Returns that folder and the requested file
/// for [`reopen_scan`] (R3); `None` opens a different folder. Without photos (a plain launch seeds
/// `cur_dir` without loading it) it is always a fresh open, so the first open still offers to resume.
pub(crate) fn reopen_on_screen(has_photos: bool, shown: &str, dir: &Path, shown_alias: Option<&str>, sel: Option<&str>) -> Option<(PathBuf, Option<String>)> {
    if !has_photos || !(dir == Path::new(shown) || shown_alias == Some(shown)) { return None; }
    Some((PathBuf::from(shown), sel.map(str::to_owned)))
}

/// R3 (1 November safety round): the explicit reopen of the folder on screen that is scanning
/// off the interface thread ([`reopen_scan`]): its request id and the photo it asked for. Kept on
/// the interface thread; `begin_resolved` starts it, `apply_scan` takes it at acceptance, and the
/// rescan after a file operation, or a sort pick's order (`order_again`), retires it.
#[derive(Debug, Default)]
pub(crate) struct PendingReopen(Option<(u64, Option<String>)>, Option<Instant>);

impl PendingReopen {
    pub(crate) fn start(&mut self, id: u64, sel: Option<String>) {
        self.0 = Some((id, sel));
        self.1 = Some(Instant::now());
    }

    /// At acceptance: `Some(requested photo)` when the landing `id` is this reopen's own result.
    pub(crate) fn take_landing(&mut self, id: u64) -> Option<Option<String>> {
        if self.0.as_ref().is_some_and(|(pending, _)| *pending == id) { self.0.take().map(|(_, sel)| sel) } else { None }
    }

    /// A rescan of the folder on screen after a file operation or a sort pick reads it AFTER that
    /// change, so a reopen still scanning (an older listing) must never land after it. True when
    /// the reopen is still the latest request (`latest` = `scan_id`): the caller retires it. Any
    /// other pending open (a different folder) is left alone. Forgets the reopen either way.
    pub(crate) fn superseded_by_rescan(&mut self, latest: u64) -> bool {
        self.0.take().is_some_and(|(id, _)| id == latest)
    }

    /// Only this request can still land. Failed reads can leave a pending
    /// record, so the same deadline as the sort hold applies here too.
    pub(crate) fn holds_crumb(&self, latest: u64, now: Instant) -> bool {
        self.0.as_ref().is_some_and(|(id, _)| *id == latest) && self.holds_landing(now)
    }

    /// Date taken sort: does a reopen still scanning hold a landing that arrives on its own? Only for
    /// a while: a reopen whose folder can't be read lands nothing and stays recorded, and a hold that
    /// only its own landing could end would leave a pick waiting forever (L34).
    pub(crate) fn holds_landing(&self, now: Instant) -> bool {
        self.0.is_some() && self.1.is_some_and(|at| now.saturating_duration_since(at) < REOPEN_HOLD_LIMIT)
    }
}

/// See [`PendingReopen::holds_landing`]. A reopen's own scan is about 0.6 s on the laptop's big folder.
const REOPEN_HOLD_LIMIT: Duration = Duration::from_secs(30);

/// R3 (1 November safety round): an explicit reopen of the folder on screen (a drop, either picker,
/// the Mac's Open Recent or a Finder open) used to rescan it on the interface thread, so
/// a slow or stalled folder froze the window. It now runs on a worker, as the same-folder rescan it
/// always was: the whole folder in one result (no first-photo stage, so the list on screen stays
/// live meanwhile), sorted by the folder's LIVE sort choice (`live_sort`, as a same-folder reread sorts), and
/// landing on the requested photo (`sel`). `read` lists the folder (the cancellable
/// `scan_folder_with_metadata` in the app; tests inject a reader they can hold). A folder that
/// can't be read returns the error and the list on screen stays.
/// Ratings, marks and rotations changed while this runs are newer than anything it read, so
/// `apply_scan` carries them at acceptance and sorts again (`carry_live_review_on_rescan`,
/// `photo_open::settle_reopen`).
///
/// R13 (Delete round): a file operation's reread is this read too, with `id` 0
/// (`file_queue::run_listing`). `inline_dates` is the rule for a reread, which never starts a date
/// read: with none running it reads a few dates, so a photo saved beside the original sorts to its real date.
#[cfg(test)]
pub(crate) fn reopen_scan(
    id: u64,
    dir: PathBuf,
    sel: Option<String>,
    live_sort: Option<String>,
    sort_lru: &[(String, String)],
    sort_cap: usize,
    date_read: Option<&dyn Fn() -> bool>,
    inline_dates: bool,
    warn: &Mutex<Option<OpResult>>,
    read: impl FnOnce(&Path) -> std::io::Result<falcon_decode::FolderScan>,
) -> std::io::Result<ScanDone> {
    reopen_scan_order(id,dir,sel,ReopenSort { live_sort, sort_lru, sort_cap, session_sort:None,
        date_read,inline_dates,finish_dates:false },warn,|dir| read(dir).map(|scan| (scan, false)))
}

pub(crate) struct ReopenSort<'a> {
    pub(crate) live_sort: Option<String>,
    pub(crate) sort_lru: &'a [(String,String)],
    pub(crate) sort_cap: usize,
    /// A confirmed user choice for the current visit, separate from a journal attribute.
    pub(crate) session_sort: Option<(SortMethod,bool)>,
    pub(crate) date_read: Option<&'a dyn Fn() -> bool>,
    pub(crate) inline_dates: bool,
    pub(crate) finish_dates: bool,
}

pub(crate) fn reopen_scan_order(
    id: u64, dir: PathBuf, sel: Option<String>, order: ReopenSort<'_>, warn: &Mutex<Option<OpResult>>,
    read: impl FnOnce(&Path) -> std::io::Result<(falcon_decode::FolderScan, bool)>,
) -> std::io::Result<ScanDone> {
    let review_st = review_data_state(&dir);
    let stamp = crate::review_peek::return_stamp(&dir).ok();
    let had_file = review_data_present(review_st, &dir);
    let (photos, rotations, attrs, from_ledger, load) = load_selection_through_ledger(review_st, &dir, warn);
    let review = ListingReview { snapshot: crate::review_peek::ReviewSnapshot { photos, rotations, attrs },
        from_ledger, had_file, load, origin: crate::review_return::Origin::Open(stamp) };
    reopen_with_review(id, dir, sel, order, review, read)
}

pub(crate) struct ListingReview {
    pub(crate) snapshot: crate::review_peek::ReviewSnapshot,
    pub(crate) from_ledger: bool,
    pub(crate) had_file: bool,
    pub(crate) load: ReviewLoad,
    pub(crate) origin: crate::review_return::Origin,
}

pub(crate) fn reopen_with_review(
    id: u64, dir: PathBuf, sel: Option<String>, order: ReopenSort<'_>, review: ListingReview,
    read: impl FnOnce(&Path) -> std::io::Result<(falcon_decode::FolderScan, bool)>,
) -> std::io::Result<ScanDone> {
    let ReopenSort { live_sort,sort_lru,sort_cap,session_sort,date_read,inline_dates,finish_dates } = order;
    let ListingReview { snapshot, from_ledger, had_file, load: review_load, origin } = review;
    let crate::review_peek::ReviewSnapshot { photos: sel_map, rotations, attrs } = snapshot;
    let manifest = read_export_manifest(&dir).map(|m| m.files);
    let json_sort = sort_attr_at_rescan(true, live_sort.as_deref(), attrs.sort.as_deref());
    let (method, desc) = session_sort
        .unwrap_or_else(|| resolve_sort_spec(json_sort.as_deref(), sort_lru, &dir.display().to_string(), sort_cap));
    let (scan, front_page) = read(&dir)?;
    log_appledouble_skips(scan.appledouble, &dir);
    log_scan_timing(&dir, &scan);
    let mut shots = scan.shots;
    // The scan's own order, for `settle_reopen`'s stable Rating re-sort (as the photo-first final scan).
    let source_order = if method == SortMethod::Rating { shots.iter().map(|s| s.name.clone()).collect() } else { Vec::new() };
    // `date_read` is the cancel check of a reopen that may start a date read: `None` when one is
    // already running for this folder, which the interface thread knows.
    let taken_pass = date_read.filter(|_| method == SortMethod::Taken).and_then(|cancelled| {
        taken_before_sort(PassInput { dir: dir.clone(), shots: Arc::new(shots.clone()), stamps: listing_stamps_of(&scan.metadata), order_desc: Some(desc), write_allowed: sort_cap > 0 }, cancelled)
    });
    // A deferred Library pick owns an off-thread listing already. Complete its ordinary
    // date pass there; a later synchronous final reread would sort the root on the UI.
    let taken_pass = if finish_dates {
        if let Some(handle) = taken_pass {
            while !handle.ended() {
                if date_read.is_some_and(|stop|stop()) { return Err(std::io::ErrorKind::Interrupted.into()); }
                std::thread::sleep(Duration::from_millis(10));
            }
            handle.merge_finished();
        }
        None
    } else { taken_pass };
    if inline_dates && method == SortMethod::Taken {
        read_dates_inline(&shots, &scan.metadata, INLINE_DATE_READS);
    }
    sort_scanned_shots(&mut shots, method, desc, &sel_map, &scan.metadata);
    let matched = select_match(&shots, &sel);
    let unlisted_target = unlisted_target(false, &sel, matched);
    let (ratings, marks) = apply_selection(&sel_map, &shots);
    // R6: moved-out leftovers come only from a review file (or unsaved save) that was read.
    let extra = if review_load == ReviewLoad::Loaded { selection_leftover(sel_map, &shots) } else { BTreeMap::new() };
    let asks = delete_asks(&dir); // R21: each reread refreshes the drive's answer
    Ok(ScanDone { ahead: Default::default(), review_origin: origin, changed_sources: scan.changed_sources, stamps: Some(listing_stamps(scan.metadata)), partial: false, pending_edges: (false, false), source_order, id, dir, shots,
        ratings, marks, start: matched.unwrap_or(0), land: None, land_by_photo: None, extra, rotations, attrs, had_file, from_ledger,
        identity: None, manifest, sort: (method, desc), front_page, scan_err: false, scan_denied: false, unlisted_target, review_load, taken_pass, delete_asks: Some(asks) , reread_moves: None, member_listing: None, library: None })
}

/// Explicit opens validate on a worker. In particular, a missing argv file must
/// not silently open its parent and select an unrelated photo.
/// 1.1.0-rc.1 (issue #11 batch, O1): a relative command-line path (`Falcon.exe IMG_0001.JPG`, or
/// `Falcon.exe .`) is made absolute first, so its parent is a real folder (not `""`) and `cur_dir`
/// is never relative. `std::path::absolute` does no filesystem work and doesn't resolve links.
pub(crate) fn resolve_existing_target(path: &Path) -> std::io::Result<(PathBuf, Option<String>)> {
    let abs = std::path::absolute(path)?;
    let path = abs.as_path();
    let metadata = std::fs::metadata(path)?;
    if metadata.is_dir() { return Ok((path.to_path_buf(), None)); }
    if !metadata.is_file() { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "target is not a file or folder")); }
    Ok((path.parent().unwrap_or(path).to_path_buf(), path.file_name().and_then(|n| n.to_str()).map(str::to_owned)))
}

/// The shot index to SELECT when opening a file (argv / drag-drop / picker). `target` is
/// `resolve_existing_target`'s `sel` — the opened item's file name with extension, or `None` for a folder → 0.
/// Matches the shot whose underlying finished/raw FILE is that file (`select_match`), so it's robust
/// to the split-shot naming (`stem.ext`) and the `(2)` uniqueness suffix; no match → 0.
pub(crate) fn select_start(shots: &[Shot], target: &Option<String>) -> usize {
    select_match(shots, target).unwrap_or(0)
}

/// 1.1.0-rc.1 (issue #11 batch, O2): the shot an EXPLICITLY opened file is, judged by the shots'
/// actual files only (the finished `jpg` and the `raw` paths). Never by `Shot.name` or a bare stem:
/// those are internal review identities that another file can share (`photo.jfif` beside a listed
/// `photo.jpg`, or `photo.jpg.png` whose split-shot name is `photo.jpg`), and they must not hide that
/// the requested file isn't listed. The exact filename wins; only when none matches, on Windows and
/// macOS (case-insensitive by default), an ASCII-case-insensitive match counts, and only when it
/// names exactly one shot (a RAW+JPG pair's two files are one shot). None: no target, no match, or
/// an ambiguous case-folded match.
pub(crate) fn select_match(shots: &[Shot], target: &Option<String>) -> Option<usize> {
    fn name(p: &Option<PathBuf>) -> Option<&str> { p.as_ref()?.file_name()?.to_str() }
    let fname = target.as_deref()?;
    let exact = |p: &Option<PathBuf>| name(p) == Some(fname);
    if let Some(i) = shots.iter().position(|s| exact(&s.jpg) || exact(&s.raw)) {
        return Some(i);
    }
    if !cfg!(any(windows, target_os = "macos")) {
        return None;
    }
    let folded = |p: &Option<PathBuf>| name(p).is_some_and(|n| n.eq_ignore_ascii_case(fname));
    let mut hits = shots.iter().enumerate().filter(|(_, s)| folded(&s.jpg) || folded(&s.raw)).map(|(i, _)| i);
    match (hits.next(), hits.next()) {
        (Some(i), None) => Some(i),
        _ => None,
    }
}

/// 1.1.0-rc.1 (issue #11 batch, O2): the explicitly opened file's name when the FINAL scan lists no
/// shot for it (an unsupported extension such as `.jfif` through Open with, a symlink the scan skips,
/// or different letter case on another system), so apply_scan can say it opened the folder instead.
/// A folder that couldn't be read shows only its own empty state (plus M5's hint on the Mac).
pub(crate) fn unlisted_target(scan_err: bool, sel: &Option<String>, matched: Option<usize>) -> Option<String> {
    if scan_err || matched.is_some() { None } else { sel.clone() }
}

/// 1.1.0-rc.1 (issue #11 batch, M5): the Mac's hint when a folder listing was refused. On macOS
/// that is usually Privacy & Security (Desktop, Documents, Downloads, removable or network volumes),
/// but ordinary folder permissions can refuse it too, so the sentence names both. Other systems keep
/// the plain "Couldn't read this folder". The owner's wording (27 October).
pub(crate) fn folder_denied_notice(denied: bool, macos: bool) -> Option<&'static str> {
    (denied && macos).then_some(tr_noop!("Falcon couldn't read this folder because access was denied. Check the folder's permissions and System Settings → Privacy & Security → Files and Folders, then try again."))
}

/// Landing by photo (Delete round, 3 November): where a same-folder reread lands, worked out on the
/// interface thread at acceptance, while `on_screen` is still the list the person sees and `anchor`
/// the photo they are on right now, never the one at the press (L54). People think in photos, so this
/// replaces v0.8.34's position number for Delete, a selection delete, Move rejected, Undo move and
/// Recover (L52), and the first photo a reread fell back to when its named photo had gone. In order:
/// 1. A photo `named` lists, if it is in `new`: the first such photo in the new order. Only Recover
///    names one, while the person hasn't navigated ([`Named::files_if_not_moved`]).
/// 2. The anchor, if it stayed. Tidying other photos away doesn't move you.
/// 3. The first photo after it on screen that stayed. A photo that arrived in the same listing was
///    never on screen, so it is never landed on in place of the next one: on P3 of P1 P2 P3 P4, P3
///    deleted, with NEW P1 P2 P4 listed, this gives P4, where the number gave P2.
/// 4. The nearest photo before it that stayed, when nothing after it did.
/// 5. 0, which means nothing stayed: the folder is empty, or it is another folder.
///
/// "Stayed" is exact identity (`exact`: where each photo on screen stands in `new` if it is the same
/// photo, `photo_open::identity_map`'s relation, which a landing reads from its verdict) or, failing
/// that, any file in common, so a half-deleted RAW+JPEG pair or a cloud flag the listing has just
/// noticed doesn't read as "my photo left". Undo steps and prepared work stay on exact identity.
/// When `pinned` is present, its next surviving photo (then its previous one) wins over the
/// folder's walk. The folder's walk is used only if no pinned photo survives. Named and unchanged
/// anchor photos still win first. The pin uses positions in the outgoing list, just like `exact`.
pub(crate) fn land_by_photo_by(exact: &[Option<usize>], on_screen: &[Shot], anchor: usize, new: &[Shot], named: &[PathBuf], pinned: Option<&[usize]>) -> usize {
    fn files(s: &Shot) -> impl Iterator<Item = &PathBuf> {
        s.jpg.iter().chain(s.raw.iter())
    }
    if !named.is_empty() {
        let named: HashSet<&PathBuf> = named.iter().collect();
        if let Some(i) = new.iter().position(|s| files(s).any(|f| named.contains(f))) {
            return i;
        }
    }
    if let Some(i) = exact.get(anchor).copied().flatten() {
        return i;
    }
    StayedWalk::new(on_screen, new, exact).pinned_from(anchor, None, pinned).unwrap_or(0)
}

/// [`land_by_photo_by`] for a unit that has two lists and no landing: the exact identity is worked
/// out here, by `photo_open::identity_map`.
#[cfg(test)]
pub(crate) fn land_by_photo(on_screen: &[Shot], anchor: usize, new: &[Shot], named: &[PathBuf]) -> usize {
    land_by_photo_in(on_screen, anchor, new, named, None)
}

/// The pinned-list rule for a test with two lists and no landing verdict. In the app,
/// `land_by_photo_by` consumes the Library's verdict and the same pinned list directly.
#[cfg(test)]
pub(crate) fn land_by_photo_in(on_screen: &[Shot], anchor: usize, new: &[Shot], named: &[PathBuf], pinned: Option<&[usize]>) -> usize {
    land_by_photo_by(&crate::photo_open::identity_map(on_screen, new), on_screen, anchor, new, named, pinned)
}

/// "Stayed", as [`land_by_photo_by`] means it. The files are only mapped when a photo's exact identity has
/// failed, so a large Move or a large selection's Recover isn't quadratic.
struct StayedWalk<'a> {
    on_screen: &'a [Shot],
    exact: &'a [Option<usize>],
    by_file: HashMap<&'a PathBuf, usize>,
}

impl<'a> StayedWalk<'a> {
    fn new(on_screen: &'a [Shot], new: &'a [Shot], exact: &'a [Option<usize>]) -> Self {
        let by_file = new.iter().enumerate().flat_map(|(i, s)| s.jpg.iter().chain(s.raw.iter()).map(move |f| (f, i))).collect();
        Self { on_screen, exact, by_file }
    }

    /// Where this photo of the list on screen is now, if it stayed.
    fn stayed(&self, i: usize) -> Option<usize> {
        let shot = self.on_screen.get(i)?;
        self.exact.get(i).copied().flatten().or_else(|| shot.jpg.iter().chain(shot.raw.iter()).find_map(|f| self.by_file.get(f).copied()))
    }

    /// The first photo at or after `at` on screen that stayed, else the nearest before it. `not` is a
    /// place in the new list that doesn't count.
    fn from(&self, at: usize, not: Option<usize>) -> Option<usize> {
        self.walk_span(at, not, 0..self.on_screen.len())
    }

    fn walk_span(&self, at: usize, not: Option<usize>, span: std::ops::Range<usize>) -> Option<usize> {
        let stayed = |i: usize| self.stayed(i).filter(|&now| Some(now) != not);
        let at = at.clamp(span.start, span.end);
        (at..span.end).find_map(stayed)
            .or_else(|| (span.start..at).rev().find_map(stayed))
    }

    /// A5: [`StayedWalk::from`] along the Review panel's pinned list while there is one (the first list
    /// photo at or after `at` that stayed, else the nearest list photo before it), and the folder's own
    /// walk when the list has no photo left.
    fn pinned_from(&self, at: usize, not: Option<usize>, pinned: Option<&[usize]>) -> Option<usize> {
        pinned.and_then(|list| self.in_pinned(at, not, list)).or_else(|| self.from(at, not))
    }

    fn in_pinned(&self, at: usize, not: Option<usize>, list: &[usize]) -> Option<usize> {
        let stayed = |&i| self.stayed(i).filter(|&now| Some(now) != not);
        let split = list.partition_point(|&i| i < at);
        list[split..].iter().find_map(stayed).or_else(|| list[..split].iter().rev().find_map(stayed))
    }
}

/// Compare's two halves as they are at a landing, and which has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ComparePair {
    pub(crate) a: usize,
    pub(crate) b: usize,
    pub(crate) focus: i32,
}

impl ComparePair {
    /// `current` mirrors this half (`comparison::step_compare_retarget`), and a cull key lands on it.
    pub(crate) fn focused(&self) -> usize {
        crate::comparison::compare_cull_target(self.focus, self.a, self.b)
    }
}

/// R5: the half a delete emptied, by photo, for that delete's Ctrl+Z. `half` is 0 for A and 1 for B.
/// `replacement` is what took its place, so Ctrl+Z can tell whether the half still shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompareSeat {
    pub(crate) half: i32,
    pub(crate) photo: Vec<PathBuf>,
    pub(crate) replacement: Vec<PathBuf>,
}

/// Fix round 2 (11 November 2026, `F14-input-1`) — **A HELD STAR, FLAG OR REJECT KEY MARKS ONCE.** The
/// mark keys toggle (a rating key clears its own rating when "Press current rating again to clear" is
/// on, the default; P, X and U flip; with a selection they act on all of it), so the operating
/// system's key repeat flipped the mark on and off for as long as the key was held, one Undo step per
/// flip. A repeat of a mark action is ignored; every other action keeps repeating as before (the arrow
/// keys never pass through here at all).
///
/// FALSIFIER (L28): return `false` for a repeat and
/// `a_held_mark_key_acts_once_and_other_keys_keep_repeating` reddens on every mark row.
pub(crate) fn key_repeat_ignored(action: &str, repeat: bool) -> bool {
    repeat && matches!(action, "rate0" | "rate1" | "rate2" | "rate3" | "rate4" | "rate5" | "flag" | "reject" | "unflag")
}

/// Fix round 2 (11 November 2026, `CS-66`) — **SENDING A PHOTO TO ONE COMPARE HALF: WHAT THE OTHER
/// HALF SHOWS.** `half` 0 is A, 1 is B; returns `(a, b)`. With Compare closed (`was_on` false) the other
/// half is the next photo, or the previous one at the end of the list, the same as pressing C,
/// whatever an earlier Compare session left behind, in this folder or another. The owner, 11 November
/// 2026, choosing between that and "the photo from the last Compare in this folder": "a, the next
/// photo". With Compare already open the other half stays as it is (only moved off the sent photo, or
/// back inside the list), as it always has.
///
/// FALSIFIER (L28): keep the leftover half when Compare was closed and
/// `sending_to_a_closed_compare_pairs_with_the_next_photo` reddens on its first row.
pub(crate) fn compare_halves_after_send(was_on: bool, half: i32, idx: usize, len: usize, (a, b): (usize, usize)) -> (usize, usize) {
    let next = if idx + 1 < len { idx + 1 } else { idx.saturating_sub(1) };
    let kept = if half == 0 { b } else { a };
    let other = if !was_on || kept == idx || kept >= len { next } else { kept };
    if half == 0 { (idx, other) } else { (other, idx) }
}

/// R5 (Delete round; owner chose B): what Compare's halves show after a landing, or `None` if Compare
/// can't stay, with fewer than two photos to show.
///
/// "You compare two frames of a burst at 100%, B is soft, and you want it gone and the next frame in its
/// place." So a half whose photo stayed follows it, and a half whose photo left takes the next photo that
/// stayed, as the landing walks ([`land_by_photo`]), never the photo in the other half: a comparison of a
/// photo with itself isn't what anyone asked for. A half that has only lost one file of a pair, or whose
/// cloud flag the listing has just noticed, still shows that photo.
///
/// `seats` are what the Recovers landing here remember, oldest press first: a photo that came back goes
/// back in its half if that half still shows what took its place. Two Ctrl+Z in one listing put back the
/// second's photo only because the first's has gone back. If the person has browsed that half on, the
/// photo just returns to the list.
///
/// `exact` is where each photo on screen stands in `new` if it is the same photo: a landing reads it
/// from its verdict ([`halves_after_in`] works it out for a press, which has no landing yet).
/// `pinned` supplies the Review list's replacement order, without changing the identity verdict.
pub(crate) fn halves_after_by(exact: &[Option<usize>], on_screen: &[Shot], new: &[Shot], (a, b): (usize, usize), seats: &[CompareSeat], pinned: Option<&[usize]>, seam: Option<usize>) -> Option<(usize, usize)> {
    fn files(s: &Shot) -> impl Iterator<Item = &PathBuf> {
        s.jpg.iter().chain(s.raw.iter())
    }
    if new.len() < 2 {
        return None;
    }
    let (mut at_a, mut at_b) = (exact.get(a).copied().flatten(), exact.get(b).copied().flatten());
    if at_a.is_none() || at_b.is_none() {
        let walk = StayedWalk::new(on_screen, new, exact);
        at_a = at_a.or_else(|| walk.stayed(a));
        at_b = at_b.or_else(|| walk.stayed(b));
        let replacement = |at, other| {
            seam.and_then(|seam| {
                let span = if at < seam { 0..seam } else { seam..on_screen.len() };
                let list = pinned.map(|list| {
                    let start = list.partition_point(|&i| i < span.start);
                    let end = list.partition_point(|&i| i < span.end);
                    &list[start..end]
                });
                list.and_then(|list| walk.in_pinned(at, other, list)).or_else(|| walk.walk_span(at, other, span))
            }).or_else(|| walk.pinned_from(at, other, pinned))
        };
        // Both left: the earlier one walks first, so the pair keeps its order on the way forward.
        if b < a {
            at_b = at_b.or_else(|| replacement(b, at_a));
            at_a = at_a.or_else(|| replacement(a, at_b));
        } else {
            at_a = at_a.or_else(|| replacement(a, at_b));
            at_b = at_b.or_else(|| replacement(b, at_a));
        }
    }
    let (mut at_a, mut at_b) = (at_a?, at_b?);
    for seat in seats {
        let at = if seat.half == 1 { &mut at_b } else { &mut at_a };
        if new.get(*at).is_some_and(|s| files(s).any(|f| seat.replacement.contains(f))) {
            if let Some(back) = new.iter().position(|s| files(s).any(|f| seat.photo.contains(f))) {
                *at = back;
            }
        }
    }
    Some((at_a, at_b))
}

/// Folder-only adapter used by tests without a landing verdict or a pinned list.
#[cfg(test)]
pub(crate) fn halves_after(on_screen: &[Shot], new: &[Shot], pair: (usize, usize), seats: &[CompareSeat]) -> Option<(usize, usize)> {
    halves_after_in(on_screen, new, pair, seats, None)
}

/// A delete press has no landing verdict yet. Compute its identity relation and use the same pinned
/// replacement rule as the landing's `halves_after_by`, so its undo seat names the actual replacement.
pub(crate) fn halves_after_in(on_screen: &[Shot], new: &[Shot], pair: (usize, usize), seats: &[CompareSeat], pinned: Option<&[usize]>) -> Option<(usize, usize)> {
    if new.len() < 2 { return None; }
    halves_after_by(&crate::photo_open::identity_map(on_screen, new), on_screen, new, pair, seats, pinned, None)
}

/// R5: at the press of a delete in Compare, the halves it empties and what takes their place, for its
/// record. A half that keeps its photo has nothing to go back to. `pinned` is the Review panel's pinned
/// list at the press (A5), the list the landing walks ([`halves_after_in`]): the seat has to name the
/// photo the half will really show, or Ctrl+Z finds another photo there and leaves the half alone.
pub(crate) fn seats_emptied(pair: (usize, usize), on_screen: &[Shot], new: &[Shot], pinned: Option<&[usize]>) -> Vec<CompareSeat> {
    fn files(s: &Shot) -> impl Iterator<Item = &PathBuf> {
        s.jpg.iter().chain(s.raw.iter())
    }
    let Some((a, b)) = halves_after_in(on_screen, new, pair, &[], pinned) else { return Vec::new() };
    [(0, pair.0, a), (1, pair.1, b)].into_iter().filter_map(|(half, was, now)| {
        let (gone, took) = (on_screen.get(was)?, new.get(now)?);
        let replacement: Vec<PathBuf> = files(took).cloned().collect();
        let kept = files(gone).any(|f| replacement.contains(f));
        (!kept).then(|| CompareSeat { half, photo: files(gone).cloned().collect(), replacement })
    }).collect()
}

/// Landing by photo, R2: the photo a reread names. Only Recover names one, so Ctrl+Z shows the photo
/// that came back. `files` are its record's files; any one of them in the new list names it (the
/// side files match nothing). `nav_at_press` is the person's navigation count at the press
/// ([`note_navigation`]). The reread's request slot holds one, so the newest press's name wins. The
/// default names nothing. `seats` are for Compare, where the photo goes back in its half or not at all
/// ([`halves_after`]), and they add up from each press that lands here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) nav_at_press: u64,
    pub(crate) seats: Vec<CompareSeat>,
    /// R17, R36: a clean Recover said nothing when its job reported, so it still owes the person a word.
    pub(crate) clean: Option<CleanRecover>,
}

/// R17, R36: what a clean Recover has left to say. The person is waiting for the photo, not for the file: if
/// that takes a while, `wait` says it's working, until the landing. And `words` are for a landing that
/// doesn't put the photo on screen, since a person who has moved on can't see it come back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CleanRecover {
    pub(crate) words: String,
    pub(crate) wait: crate::file_queue::Waited,
}

/// R36: can the person see this photo, on the stage or in either half of Compare? `files` are the photo's
/// (a Recover's). Its answer decides whether a clean Recover has to say anything.
pub(crate) fn recovered_on_screen(files: &[PathBuf], shots: &[Shot], current: usize, halves: Option<(usize, usize)>) -> bool {
    let shows = |at: usize| shots.get(at).is_some_and(|s| [&s.raw, &s.jpg].into_iter().flatten().any(|f| files.contains(f)));
    match halves {
        Some((a, b)) => shows(a) || shows(b),
        None => shows(current),
    }
}

impl Named {
    /// R2: the name holds while the person hasn't navigated since the press. Falcon's own landings
    /// don't count, so three fast Ctrl+Z each show their photo at any pace. Asked at acceptance.
    pub(crate) fn files_if_not_moved(&self, nav_now: u64) -> &[PathBuf] {
        if self.nav_at_press == nav_now { &self.files } else { &[] }
    }
}

/// Landing by photo, R2: one more of the person's own navigation steps (an arrow, the strip, a jump,
/// a held key, the wheel, a Compare half). `apply_scan` never calls this: a landing is Falcon's move.
pub(crate) fn note_navigation(count: &Cell<u64>) {
    count.set(count.get().wrapping_add(1));
}

/// Keeping prepared work (2 November): each listed file's size and modified time, by the same paths
/// as the shots' files. They come from the directory listing, so no file is opened and nothing is
/// downloaded. A file with no modified time has no stamp, and a missing stamp counts as changed.
///
/// Each file's created time rides beside them ([`ListingStamps::created`]): with it, every sort key
/// but a photo's date taken is in memory, so a sort pick orders the list on screen without listing
/// the folder again (`sort_order::order_known`). Two lists compare by file version, including the sidecars that
/// can affect a picture's orientation. Shared: handing them to a worker, or keeping them in a
/// `ScanDone`, costs a count, not a copy; a change copies them first.
#[derive(Clone, Default, Debug)]
pub(crate) struct ListingStamps(Arc<StampsOf>);

#[derive(Clone, Default, Debug)]
pub(crate) struct StampsOf {
    files: HashMap<PathBuf, (u64, std::time::SystemTime)>,
    created: HashMap<PathBuf, std::time::SystemTime>,
    picture_files: PictureFileStates,
}

type FileVersion = (u64, std::time::SystemTime);

/// The sparse part of a listing's pixel evidence. Most photos need only their
/// ordinary listing stamp. An XMP contributes its own stamp, and an inaccessible
/// or invalidated input (photo or XMP) is explicitly unknown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PictureFileStates(Option<Arc<HashMap<PathBuf, Option<FileVersion>>>>);

impl PictureFileStates {
    fn is_sidecar(path: &Path) -> bool {
        path.extension().is_some_and(|s| s.eq_ignore_ascii_case("xmp"))
    }

    /// Match the folder spelling rule in `row_menu::same_folder` for XMP evidence
    /// only. Keep real file operations and photo identity on their original paths.
    fn key(mut path: PathBuf) -> PathBuf {
        if cfg!(windows) && Self::is_sidecar(&path) {
            if path.as_os_str().is_ascii() {
                path.as_mut_os_str().make_ascii_lowercase();
            } else {
                return PathBuf::from(path.to_string_lossy().to_lowercase());
            }
        }
        path
    }

    /// Fold the sparse change signals once per landing, before matching individual photos.
    pub(crate) fn changed_keys(changed: &HashSet<PathBuf>) -> std::borrow::Cow<'_, HashSet<PathBuf>> {
        if cfg!(windows) && changed.iter().any(|p| Self::is_sidecar(p)) {
            std::borrow::Cow::Owned(changed.iter().cloned().map(Self::key).collect())
        } else {
            std::borrow::Cow::Borrowed(changed)
        }
    }

    fn stamp(m: &std::fs::Metadata) -> Option<FileVersion> {
        if !m.is_file() || falcon_decode::metadata_is_cloud_placeholder(m) { return None; }
        Some((m.len(), m.modified().ok()?))
    }

    pub(crate) fn from_scan(scan: &falcon_decode::FolderScan) -> Self {
        let mut files = Self::default();
        for (path, m) in &scan.metadata {
            if Self::is_sidecar(path) || falcon_decode::metadata_is_cloud_placeholder(m) {
                files.insert(path.clone(), Self::stamp(m));
            }
        }
        files.reject_changes(&scan.changed_sources);
        files
    }

    fn insert(&mut self, path: PathBuf, stamp: Option<FileVersion>) {
        Arc::make_mut(self.0.get_or_insert_with(Arc::default)).insert(Self::key(path), stamp);
    }

    fn remove(&mut self, path: &Path) {
        let Some(map) = &mut self.0 else { return };
        if map.contains_key(path) {
            Arc::make_mut(map).remove(path);
            if map.is_empty() { self.0 = None; }
        }
    }

    fn get(&self, path: &Path) -> Option<&Option<FileVersion>> {
        self.0.as_ref()?.get(path)
    }

    fn reject_changes(&mut self, changed: &HashSet<PathBuf>) {
        for path in changed { self.insert(path.clone(), None); }
    }
}

impl ListingStamps {
    pub(crate) fn picture_files(&self) -> &PictureFileStates { &self.0.picture_files }

    pub(crate) fn reject_changes(&mut self, changed: &HashSet<PathBuf>) {
        if !changed.is_empty() { Arc::make_mut(&mut self.0).picture_files.reject_changes(changed); }
    }

    /// A change signal rejects work from the preceding list. Preserve an unknown XMP
    /// observation when the scanner saw its name but could not supply its version.
    pub(crate) fn remember_unknown_sidecars(&mut self, changed: &HashSet<PathBuf>) {
        for path in changed {
            if PictureFileStates::is_sidecar(path) && self.picture_files().get(&PictureFileStates::key(path.clone())).is_none() {
                Arc::make_mut(&mut self.0).picture_files.insert(path.clone(), None);
            }
        }
    }

    pub(crate) fn include_picture_files(&mut self, files: &PictureFileStates) {
        let Some(incoming) = &files.0 else { return };
        let dest = &mut Arc::make_mut(&mut self.0).picture_files.0;
        if let Some(map) = dest { Arc::make_mut(map).extend(incoming.iter().map(|(p, v)| (p.clone(), *v))); }
        else { *dest = Some(incoming.clone()); }
    }

    pub(crate) fn same_source(&self, new: &Self, path: &Path, raw: bool, changed: &HashSet<PathBuf>) -> bool {
        let Some(stamp) = self.get(path) else { return false };
        if !Arc::ptr_eq(&self.0, &new.0) && new.get(path) != Some(stamp) { return false; }
        let (old_files, new_files) = (self.picture_files(), new.picture_files());
        if old_files.0.is_none() && new_files.0.is_none() && changed.is_empty() { return true; }
        if changed.contains(path) || old_files.get(path) == Some(&None) || new_files.get(path) == Some(&None) { return false; }
        let side = PictureFileStates::key(falcon_decode::sidecar_path_for(path, raw));
        if changed.contains(&side) { return false; }
        match (old_files.get(&side), new_files.get(&side)) {
            (None, None) => true,
            (Some(Some(a)), Some(Some(b))) => a == b,
            _ => false,
        }
    }

    /// Run on the opening worker, before handing this provisional list to the window.
    /// Re-sample the bounded set at each stage since the opening shares one directory snapshot.
    pub(crate) fn provisional(shots: &[Shot]) -> Self {
        let mut value = Self::new();
        for shot in shots.iter().filter(|s| !s.cloud_placeholder) {
            for (path, raw) in shot.jpg.iter().map(|p| (p,false)).chain(shot.raw.iter().map(|p| (p,true))) {
                if let Some(stamp) = std::fs::symlink_metadata(path).ok().and_then(|m| PictureFileStates::stamp(&m)) {
                    value.insert(path.clone(), stamp);
                }
                value.refresh_sidecar(falcon_decode::sidecar_path_for(path, raw));
            }
        }
        value
    }

    pub(crate) fn refresh_sidecar(&mut self, path: PathBuf) {
        let sides = &mut Arc::make_mut(&mut self.0).picture_files;
        match std::fs::symlink_metadata(&path) {
            Ok(m) => sides.insert(path, PictureFileStates::stamp(&m)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => sides.remove(&PictureFileStates::key(path)),
            Err(_) => sides.insert(path, None),
        }
    }

    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// When the listing said this file was created; `None` where the drive keeps no such time.
    pub(crate) fn created(&self, file: &Path) -> Option<std::time::SystemTime> {
        self.0.created.get(file).copied()
    }

    fn of(metadata: impl Iterator<Item = (PathBuf, std::fs::Metadata)>) -> Self {
        let mut stamps = StampsOf::default();
        for (p, m) in metadata {
            if PictureFileStates::is_sidecar(&p) {
                stamps.picture_files.insert(p, PictureFileStates::stamp(&m));
                continue;
            }
            if falcon_decode::metadata_is_cloud_placeholder(&m) {
                stamps.picture_files.insert(p.clone(), None);
            }
            if let Ok(t) = m.created() {
                stamps.created.insert(p.clone(), t);
            }
            if let Ok(t) = m.modified() {
                stamps.files.insert(p, (m.len(), t));
            }
        }
        Self(Arc::new(stamps))
    }
}

impl std::ops::Deref for ListingStamps {
    type Target = HashMap<PathBuf, (u64, std::time::SystemTime)>;
    fn deref(&self) -> &Self::Target {
        &self.0.files
    }
}

impl std::ops::DerefMut for ListingStamps {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut Arc::make_mut(&mut self.0).files
    }
}

impl PartialEq for ListingStamps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || (self.0.files == other.0.files && self.picture_files() == other.picture_files())
    }
}

impl FromIterator<(PathBuf, (u64, std::time::SystemTime))> for ListingStamps {
    fn from_iter<I: IntoIterator<Item = (PathBuf, (u64, std::time::SystemTime))>>(files: I) -> Self {
        Self(Arc::new(StampsOf { files: files.into_iter().collect(), ..StampsOf::default() }))
    }
}

impl<const N: usize> From<[(PathBuf, (u64, std::time::SystemTime)); N]> for ListingStamps {
    fn from(files: [(PathBuf, (u64, std::time::SystemTime)); N]) -> Self {
        files.into_iter().collect()
    }
}

impl IntoIterator for ListingStamps {
    type Item = (PathBuf, (u64, std::time::SystemTime));
    type IntoIter = std::collections::hash_map::IntoIter<PathBuf, (u64, std::time::SystemTime)>;
    fn into_iter(self) -> Self::IntoIter {
        Arc::try_unwrap(self.0).map_or_else(|shared| shared.files.clone(), |own| own.files).into_iter()
    }
}

impl<'a> IntoIterator for &'a ListingStamps {
    type Item = (&'a PathBuf, &'a (u64, std::time::SystemTime));
    type IntoIter = std::collections::hash_map::Iter<'a, PathBuf, (u64, std::time::SystemTime)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.files.iter()
    }
}

pub(crate) fn listing_stamps(metadata: BTreeMap<PathBuf, std::fs::Metadata>) -> ListingStamps {
    ListingStamps::of(metadata.into_iter())
}

/// [`listing_stamps`] for a worker that still needs the metadata for its sort.
pub(crate) fn listing_stamps_of(metadata: &BTreeMap<PathBuf, std::fs::Metadata>) -> ListingStamps {
    ListingStamps::of(metadata.iter().map(|(p, m)| (p.clone(), m.clone())))
}

/// R13: does the listing's cloud flag differ from the list on screen, for a photo in both? Stamps can't see
/// it: a file OneDrive frees or downloads keeps its size and date, and every reread used to heal it, so
/// an unchanged reread would leave a freed photo marked local. By path, on the listing's own thread.
/// A photo only one of them has isn't a flip, and the stamps see that anyway.
pub(crate) fn cloud_flag_differs(live: &[Shot], listed: &[Shot]) -> bool {
    fn files(s: &Shot) -> impl Iterator<Item = &PathBuf> {
        s.raw.iter().chain(s.jpg.iter())
    }
    let flags: HashMap<&PathBuf, bool> = live.iter().flat_map(|s| files(s).map(move |f| (f, s.cloud_placeholder))).collect();
    listed.iter().any(|s| files(s).any(|f| flags.get(f).is_some_and(|&was| was != s.cloud_placeholder)))
}

/// What the last landing applied, for a take-out's list ([`take_out_scan`]), which reads nothing. The sort
/// isn't the menu's: that can be a pending pick, with the list still in the old order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AppliedScan {
    pub(crate) sort: (SortMethod, bool),
    pub(crate) review_load: ReviewLoad,
}

/// Delete round, Stage B: the list without the photos leaving, for `apply_scan`, at the press. It reads no
/// disk, so the next photo shows at once and the file goes behind it. The order stays, whatever the sort,
/// and the stamps lose the files of the photos leaving, so what's ready for the rest is kept
/// (`photo_open::RescanCarry`). A pair goes whole.
///
/// `apply_scan` carries the live ratings, marks, moved-out entries and rotations over this by name
/// (`carry_live_review_on_rescan`), so a star on a photo leaving waits in the moved-out entries and comes
/// back with it. It lands by photo: the photo on screen if it stayed, otherwise the next that did. `id` 0
/// means no promotion and no resume offer, as for any reread. The attrs and the baseline are the
/// live ones, flushed at the top of `apply_scan`, so a delete rewrites no review file.
///
/// R12: `Shot.id` is renumbered, because the swap machinery reads it as a position: the cloud-only set is
/// keyed by it (`meta::PerShotMeta::on_folder_swap`), and a photo would otherwise say another's "not
/// downloaded". A real listing does the same on its way here.
pub(crate) fn take_out_scan(
    live: &[Shot],
    targets: &[(usize, Shot)],
    dir: PathBuf,
    stamps: Option<&ListingStamps>,
    attrs: FolderAttrs,
    had_file: bool,
    manifest: Option<BTreeMap<String, ManifestRec>>,
    applied: AppliedScan,
) -> ScanDone {
    fn files(s: &Shot) -> impl Iterator<Item = &PathBuf> {
        s.raw.iter().chain(s.jpg.iter())
    }
    let leaving: HashSet<&PathBuf> = targets.iter().flat_map(|(_, s)| files(s)).collect();
    let mut shots: Vec<Shot> = live.iter().filter(|s| !files(s).any(|f| leaving.contains(f))).cloned().collect();
    for (i, s) in shots.iter_mut().enumerate() {
        s.id = i;
    }
    let stamps = stamps.map(|all| {
        let mut kept = all.clone();
        for file in &leaving {
            kept.remove(*file);
        }
        // Predict the same side files as the delete job. A file left behind makes the reread differ.
        if kept.picture_files().0.is_some() {
            let pictures = &mut Arc::make_mut(&mut kept.0).picture_files;
            for (_, file, side) in targets.iter().flat_map(|(_, shot)| crate::file_queue::delete_members(shot)) {
                pictures.remove(file);
                pictures.remove(&PictureFileStates::key(side));
            }
        }
        kept
    });
    let len = shots.len();
    ScanDone { ahead: Default::default(), review_origin: Default::default(), changed_sources: HashSet::new(), stamps, partial: false, pending_edges: (false, false), source_order: Vec::new(), id: 0, dir, shots,
        ratings: vec![0; len], marks: vec![0; len], start: 0, land: None, land_by_photo: Some(Named::default()), extra: BTreeMap::new(), rotations: BTreeMap::new(),
        attrs, had_file, from_ledger: false, identity: None, manifest, sort: applied.sort, front_page: false, scan_err: false, scan_denied: false, unlisted_target: None,
        review_load: applied.review_load, taken_pass: None, delete_asks: None , reread_moves: None, member_listing: None, library: None }
}

/// The order-only re-sort's list (`resort`), for `apply_scan`: the same photos in a new order, from
/// memory, so it reads no disk. Like a take-out's, it lands by photo, as this same folder, and
/// carries the live stars, marks, moved-out entries and rotations by name; the attrs, the drive's
/// answer and the stamps stay the live ones. `ratings` are the stars it was sorted by, so the
/// carry can tell whether one changed meanwhile (`carry_live_review_of`); `id` 0, as any reread.
pub(crate) fn order_scan(
    dir: PathBuf,
    ordered: crate::resort::Ordered,
    sort: (SortMethod, bool),
    stamps: Option<ListingStamps>,
    attrs: FolderAttrs,
    had_file: bool,
    manifest: Option<BTreeMap<String, ManifestRec>>,
    review_load: ReviewLoad,
) -> ScanDone {
    let crate::resort::Ordered { shots, ratings, source_order, of, from, took: _ } = ordered;
    let len = shots.len();
    ScanDone { ahead: WorkedAhead { reorder: Some(Reorder { of, from }), ..WorkedAhead::default() }, review_origin: Default::default(), changed_sources: HashSet::new(), stamps, partial: false, pending_edges: (false, false), source_order, id: 0, dir, shots,
        ratings, marks: vec![0; len], start: 0, land: None, land_by_photo: Some(Named::default()), extra: BTreeMap::new(), rotations: BTreeMap::new(),
        attrs, had_file, from_ledger: false, identity: None, manifest, sort, front_page: false, scan_err: false, scan_denied: false, unlisted_target: None,
        review_load, taken_pass: None, delete_asks: None, reread_moves: None, member_listing: None, library: None }
}

/// What a worker worked out ahead for `apply_scan` (lag8, 1 December 2026). Each part is used only
/// where the landing can tell it is still true, and worked out on the interface thread otherwise,
/// as it always was.
#[derive(Default)]
pub(crate) struct WorkedAhead {
    /// File and sidecar observations for the bounded photo-first or nearby list.
    /// Full-list consumers must still see no listing until the full scan lands.
    pub(crate) provisional: Option<ListingStamps>,
    /// The list on screen in another order (`resort`), with where each photo came from.
    pub(crate) reorder: Option<Reorder>,
    /// A folder open's number-badge plan (`plan_from_shots`) and the count of photos it was made
    /// for. The plan reads only the names, which nothing between the worker and the landing changes.
    pub(crate) tile_plan: Option<(usize, falcon_decode::TileNumberPlan)>,
}

/// A landing that is the list on screen in another order (`order_scan`): the list it reordered and, for
/// each place of the new list, the place its photo had there. `apply_scan` lands it by these places,
/// with no path looked up (`folder_table::FolderRow::land_reordered`), but only while the list on screen
/// IS that list (the same allocation, so nothing has landed or been corrected since); otherwise it lands
/// as any list does.
pub(crate) struct Reorder {
    pub(crate) of: Arc<Vec<Shot>>,
    pub(crate) from: Vec<u32>,
}

/// R6 (Delete round; owner chose A): after a delete's landing the preview shows at once and sharpens in
/// place, even with "When zoomed: Always sharp", because the deleted photo left on screen reads as "it
/// didn't work". `landing` names the photo a take-out landed on, until the person leaves it. Is that the
/// photo on screen? Leaving it forgets it, so an arrow there and back holds as an arrow always has.
pub(crate) fn on_preview_landing(landing: &RefCell<Option<String>>, on_screen: Option<&str>) -> bool {
    let mut slot = landing.borrow_mut();
    if slot.as_deref() != on_screen {
        *slot = None;
    }
    slot.is_some()
}

/// R6: where the Resume offer's photo is now, worked out at the click, because the order can change on
/// its own after the offer was made. `None`, so no jump, if the photo has gone.
///
/// The photo is named with its folder (`key`), and only that folder's photos are asked: the same
/// name in another folder of the list is another photo.
pub(crate) fn resume_index_in(shots: &[Shot], folders: &crate::identity::ListFolders, key: &crate::identity::ReviewKey) -> Option<usize> {
    shots.iter().enumerate().position(|(i, s)| folders.at(i) == Some(key.folder) && *s.name == *key.name)
}

/// A retained list can still name a deleted file. Check the path the photo view would read,
/// or the sole file shown for an unsupported photo. `try_exists` only asks for metadata, so
/// an online-only file counts as present without being downloaded. Other I/O errors keep
/// the existing viewing behavior.
pub(crate) fn resume_target_exists(shot: &Shot) -> bool {
    read_file(shot, ReadTier::Fast).map(|(_, path)| path).or(shot.jpg.as_deref())
        .is_some_and(|path| path.try_exists().unwrap_or(true))
}

/// [`resume_index_in`] for a list that is one folder's, by the bare name.
#[cfg(test)]
pub(crate) fn resume_index(shots: &[Shot], name: &str) -> Option<usize> {
    let folder = crate::identity::FolderIx::of("");
    resume_index_in(shots, &crate::identity::ListFolders::One(folder), &crate::identity::ReviewKey::new(folder, name))
}

/// A completed folder scan or explicitly typed Library list, handed to the one interface-thread swap.
/// `scan_folder` (dir walk + RAW/JPG pairing) can take multiple seconds on a large CR3+JPG shoot; running
/// it on the UI thread froze the window (U1, RED). The OPEN path now spawns a worker that produces this,
/// and the tick applies the swap via `apply_scan`. `id` supersedes stale ordinary scans; a Library
/// payload carries its own snapshot, owners and session/request ticket instead.
pub(crate) struct ScanDone {
    /// What a worker already worked out for the landing, so `apply_scan` doesn't on the interface thread.
    pub(crate) ahead: WorkedAhead,
    pub(crate) review_origin: crate::review_return::Origin,
    /// Explicit Library origin. Its rank/order/owner context never borrows scan id/partial semantics.
    pub(crate) library: Option<Box<crate::library_open::ReadyWindow>>,
    pub(crate) member_listing: Option<Box<crate::library_open::MemberListing>>,
    /// Set only by acceptance of a successful reread. The set holds files Falcon moved since the last listing.
    pub(crate) reread_moves: Option<HashSet<PathBuf>>,
    pub(crate) changed_sources: HashSet<PathBuf>,
    /// Keeping prepared work (2 November): the whole listing's stamps, `None` for a partial stage or
    /// an unreadable folder. `apply_scan` remembers them, so the next rescan can tell which files changed.
    pub(crate) stamps: Option<ListingStamps>,
    pub(crate) partial: bool,
    pub(crate) pending_edges: (bool, bool), // unknown/unread photos before and after this batch
    pub(crate) source_order: Vec<String>,
    pub(crate) id: u64,
    pub(crate) dir: PathBuf,
    pub(crate) shots: Vec<Shot>,
    pub(crate) ratings: Vec<i32>,
    pub(crate) marks: Vec<u8>,
    pub(crate) start: usize,
    // v0.8.37 (FIX A3): the LANDING HINT that produced `start` (the photo-first open's two partial
    // stages pass Some; a final OPEN passes None, and so does every synchronous reread, which lands
    // by photo, `land_by_photo`). apply_scan suppresses the resume-position offer whenever this is
    // Some (`resume_offer_allowed`), and for every reread because its `id` is 0.
    pub(crate) land: Option<usize>,
    /// Landing by photo (Delete round, 3 November): `Some` for a reread whose `start` is worked out
    /// at acceptance (`photo_open::settle_by_photo`), from the list on screen and the photo the
    /// person is on then. `None`: `start` stands (an open, a reopen, a reread that found the file it
    /// was asked for).
    pub(crate) land_by_photo: Option<Named>,
    // N8: loaded selection entries with no matching file in this scan (photos moved to ./Rejected,
    // renamed, or removed externally) — carried in memory + re-merged into every save so their cull
    // state survives the move and re-applies when the file comes back (undo-move).
    pub(crate) extra: BTreeMap<String, Sel>,
    // v0.8.0 (1b): this folder's manual rotation deltas loaded from the same JSON (in-folder AND
    // moved-out names; name-keyed). Applied to `RotState` at swap time (survives re-scans / restart).
    pub(crate) rotations: BTreeMap<String, u8>,
    // v0.8.49: the folder's json-resident sort/resume attrs (default when no file), whether the
    // selection JSON existed at scan time (`had_file` — routing: such folders keep their attrs in
    // the json and consume no MRU cap slot), and the sort actually APPLIED to `shots` (apply_scan
    // syncs the position-chip menu state + seeds the live folder_attrs from these).
    pub(crate) attrs: FolderAttrs,
    pub(crate) had_file: bool,
    /// R1 (1 November safety round): the review map came from this process's unsaved save bytes,
    /// not the file ([`load_selection_through_ledger`]); `apply_scan` starts the baseline dirty.
    pub(crate) from_ledger: bool,
    /// R1 alias (1 November safety round): the folder's identity from the open's worker (`None`
    /// for the synchronous rescan); `apply_scan` records it beside `scanned_dir` (`ShownFolder`).
    pub(crate) identity: Option<FolderId>,
    /// v0.8.130 (W2-4): the destination folder's `falcon_export.json`, read by the scan worker
    /// beside `had_file` and applied at the swap. `None` = this is not a folder Falcon exported
    /// into (or its manifest is unreadable), which is what greys "Select new / edited". Folders
    /// that predate the feature never gain it -- there is no provenance to reconstruct.
    pub(crate) manifest: Option<BTreeMap<String, ManifestRec>>,
    pub(crate) sort: (SortMethod, bool),
    /// M2 (v0.8.63): the async OPEN scan hit an IO error (folder unreadable / vanished), so `shots` is
    /// empty NOT because the folder has no photos but because we couldn't read it. apply_scan then shows
    /// the honest "Couldn't read this folder" empty-state instead of the misleading "No photos" one. The
    /// same-folder reread never sets this: a live-session rescan that errors keeps its current list and
    /// publishes no ScanDone at all (never silently empties the session).
    pub(crate) scan_err: bool,
    /// The empty list has a folder front page, as determined by the scan worker.
    pub(crate) front_page: bool,
    /// 1.1.0-rc.1 (issue #11 batch, M5): that IO error was "permission denied", so on the Mac the
    /// empty state also gets the permission hint (`folder_denied_notice`). Only with `scan_err`.
    pub(crate) scan_denied: bool,
    /// Date taken sort (R2): an open's date read that outlived its wait, for the list to adopt. Last,
    /// so builders read as before; dropping a retired `ScanDone` stops the read.
    pub(crate) taken_pass: Option<PassHandle>,
    /// R21: whether a delete here asks first, from the thread that read the folder. `None`: this list read
    /// no disk (a take-out), and the answer stands.
    pub(crate) delete_asks: Option<bool>,
    /// 1.1.0-rc.1 (issue #11 batch, O2): the explicitly opened file name when the final scan lists no
    /// shot for it (`unlisted_target`); apply_scan then says it opened the folder instead.
    pub(crate) unlisted_target: Option<String>,
    /// R6 (1 November safety round): what the review read found ([`load_selection`]). A fresh
    /// visit records it at the landing ([`note_review_load`]); moved-out leftovers (`extra`) are
    /// taken only from a `Loaded` read, never just because a file exists.
    pub(crate) review_load: ReviewLoad,
}
// ───────────────────────────── selection (rating/flag/reject) ─────────────────────────────
// Per-photo cull state lives PER-FOLDER in `<folder>/falcon_review_data.json` (keyed by file
// stem so a RAW+JPG pair shares one entry). Kept human-readable + hand-editable so the user
// can see which photos are picked/rejected without Falcon, and so the file travels with the
// shoot folder. `flag` = picked (copied to /Picks for editing); `reject` = culled (moved
// to /Rejected). In memory the rating is the existing `ratings: Vec<i32>` and the flag/reject
// bits are a parallel `marks: Vec<u8>`.
pub(crate) const MARK_FLAG: u8 = 0b01;
pub(crate) const MARK_REJECT: u8 = 0b10;
/// v0.8.160 (B3/U10) — **WHAT A MARK EDIT DID, AS A FUNCTION OF THE TWO BYTES.**
///
/// The off-target notifier's verb was read off the bits that MOVED (`old ^ new`), with a first arm
/// for "both bits moved" labelled "Unmarked". Under the marks vector's real invariant that arm is
/// wrong in every state it can reach and unreachable in the one it names:
///
/// * The two bits are MUTUALLY EXCLUSIVE. Every writer REPLACES the byte — the two toggles return
///   `0` or their own bit, `sel_unmark` returns `0`, and `apply_selection` rebuilds each byte from
///   the persisted `flag`/`reject` booleans, so even a hand-edited JSON carrying both is normalised
///   on the way in. `FLAG|REJECT` is therefore never a value of `new`.
/// * So `old ^ new` has both bits set for exactly two pairs: `FLAG → REJECT` and `REJECT → FLAG` —
///   the two CROSS-MARKS, which the arm reported as "Unmarked", i.e. as the opposite of what
///   happened.
/// * And the REAL unmark — `FLAG → 0` or `REJECT → 0` — moves ONE bit, so it never reached that arm
///   at all; it fell through to the honest "Unflagged" / "Un-rejected" arms below.
///
/// The table is therefore written on the two VALUES rather than on their xor, and the "Unmarked"
/// string is gone: under exclusivity there is no edit it can describe honestly.
///
/// `(0, 0)` is not reachable — every caller gates on a byte that actually changed — and is answered
/// by the last arm rather than by a panic, because a notifier is not worth a crash.
pub(crate) fn mark_verb(old: u8, new: u8) -> &'static str {
    if new & MARK_FLAG != 0 {
        "Flagged"
    } else if new & MARK_REJECT != 0 {
        "Rejected"
    } else if old & MARK_FLAG != 0 {
        "Unflagged"
    } else {
        "Un-rejected"
    }
}

/// Language packs (round 2): a single-photo edit stated against its subject, "Flagged — HWU_1234".
/// `verb` is an English id — [`mark_verb`]'s four, "Rotated" or "Rating cleared" — never displayed
/// text, so it only picks the whole message; any other verb keeps the composed English. The
/// off-screen edit notice (`note_offscreen_edit`) and the pinned last-action row both speak it.
pub(crate) fn edit_on_subject(verb: &str, subject: &str) -> String {
    match verb {
        "Flagged" => tr_format!("Flagged — {photo}", photo = subject),
        "Rejected" => tr_format!("Rejected — {photo}", photo = subject),
        "Unflagged" => tr_format!("Unflagged — {photo}", photo = subject),
        "Un-rejected" => tr_format!("Un-rejected — {photo}", photo = subject),
        "Rotated" => tr_format!("Rotated — {photo}", photo = subject),
        "Rating cleared" => tr_format!("Rating cleared — {photo}", photo = subject),
        _ => format!("{verb} — {subject}"),
    }
}

/// The rating half of [`edit_on_subject`]: "Rated 3 — HWU_1234".
pub(crate) fn rated_on_subject(stars: i32, subject: &str) -> String {
    tr_format!("Rated {stars} — {photo}", stars = stars, photo = subject)
}

// ── v1.0.0-rc (queue item 31, REVIEW PANEL: HOVER TO PREVIEW) ───────────────────────────────────
//
// THE REST AND THE LINGER ARE WALL-CLOCK, and they sit beside the toast's own clock constants for
// the toast's own reason. `reveal_linger_frames` (this file) counts TICKS and assumes ~60 f/s; the
// tick has two rates (`TICK_FULL_MS` 16 / `TICK_IDLE_MS` 125) and `frame_control.rs`' ACTIVE enumeration
// group (6) calls tick-counted countdowns "the class the idle rate would STRETCH rather than merely
// delay". A third of a second counted in ticks would be a third of a second at 62.5 Hz and 2.5 s at
// the 8 Hz idle cadence. Pinned by `the_rest_is_wall_clock`.
/// The taskbar's dwell: how long the pointer must REST on one Review tile before the card appears.
/// Zero under Settings → REVIEW → Appears = "At once" (the A/B row the owner asked for on 09-06);
/// see [`HoverInput::instant`].
pub(crate) const HOVER_REST_MS: u64 = 333;
/// How long the card LINGERS after the pointer leaves the tile, so crossing the 18 px gutter to the
/// next tile swaps the picture instead of blinking it. `Theme.anim`'s own number.
pub(crate) const HOVER_LINGER_MS: u64 = 120;

/// The card's left edge in WINDOW coordinates: the Review panel occupies x 3..503 and the card sits
/// 8 px right of it. The room predicate and the width cap read these five and nothing else.
///
/// STATED, NOT GLOSSED: Slint cannot read a Rust constant, so `HoverPreview` carries its own
/// literals for the three PLACEMENT numbers (511, 52, 110) — see its `x` and its clamp. They are one
/// source only in the sense that a rig row holds them together:
/// `the_preview_is_clamped_inside_the_window` asserts the mounted card against x >= 511, y >= 52 and
/// y + h <= H - 110 while the Rust side computes the box from these, so a change on either side
/// without the other reddens it. THE X IS AN EQUALITY, and it has to be [09-07, skeptic A Y5]: the
/// one-sided `x >= 511` this doc used to rest on is satisfied by a LARGER x, so moving the Slint
/// literal alone to 561 left all five card rows green. That row's scale-1.0 leg now asserts
/// `(p.x - 511.0).abs() <= 0.51` — half a device pixel, the snap's own tolerance.
pub(crate) const HOVER_CARD_X: f32 = 511.0;
/// The window-edge margin the card keeps on its right — the same 8 px `FloatingExif` keeps.
pub(crate) const HOVER_MARGIN: f32 = 8.0;
/// The title band the card must never cover (the 44 px bar plus an 8 px margin).
pub(crate) const HOVER_TITLE_BAND: f32 = 52.0;
/// The filmstrip band the card must never cover (the 102 px strip plus an 8 px margin).
pub(crate) const HOVER_FILM_BAND: f32 = 110.0;
/// Below this much room beside the panel the card does not appear at all (sheet 2.5h, h7).
pub(crate) const HOVER_ROOM_FLOOR: f32 = 240.0;

/// The strip of window right of the card's left edge and left of the right margin — `W − 519`.
#[inline]
#[must_use]
pub(crate) fn hover_room(win_w: f32) -> f32 {
    win_w - (HOVER_CARD_X + HOVER_MARGIN)
}

/// Is there room beside the panel for a card worth showing? h7: below the floor the feature is
/// SILENT on screen and says so once per window size in the log — never a half card over the panel.
#[inline]
#[must_use]
pub(crate) fn hover_has_room(win_w: f32) -> bool {
    hover_room(win_w) >= HOVER_ROOM_FLOOR
}

/// Snap a logical length onto a whole DEVICE pixel at the live scale — `round(v·s)/s`, the modal
/// dialogs' own spelling (`main_window.slint`'s `sfx` blocks, rig-pinned by
/// `confirm_dialog_btn_borders_land_on_device_pixels`).
///
/// The card is a clip+radius LAYER host — every `GlassPanel` is one, by its own `clip: true` and
/// four radii — and ledger L48 is that a layer blits at its RAW fractional device origin and
/// bilinearly resamples its whole content, which is the exact softness this feature exists to
/// remove. `SEL_ROW_PITCH` is 183.33, so a row-derived y is fractional at essentially every row.
/// `sf` is floored at 0.5 rather than trusted ([`dev_scale`]): `win-sf` is 1.0 until the first
/// `BeforeRendering` notification and a zero would divide.
///
/// 13 November: the card is now sized on whole device px by [`hover_card`] itself (its photo box
/// floored onto them, the rim added), so the app no longer calls this; the rows that pin the idiom
/// still do.
#[cfg(test)]
#[inline]
#[must_use]
pub(crate) fn snap_dev(v: f32, sf: f32) -> f32 {
    let s = dev_scale(sf);
    (v * s).round() / s
}

/// The live scale, floored at 0.5 rather than trusted (`win-sf` is 1.0 until the first
/// `BeforeRendering` notification, and a zero would divide).
#[inline]
#[must_use]
fn dev_scale(sf: f32) -> f32 {
    if sf.is_finite() && sf > 0.5 { sf } else { 0.5 }
}

/// **THE MOST ROOM THE HOVER CARD MAY TAKE** (owner ruling 2.5h (h3) plus reading (A), 09-06). Pure,
/// so the round record's geometry table is a row rather than an eyeball (ledger L5). Until 13 November
/// this box WAS the card; now [`hover_card`] fits the photo box (the photo's own shape) into it less the
/// rim, and the card is that photo box plus the rim, so the card is never bigger than this.
///
/// A 3:2 landscape is the STANDARD and it is half the window wide, so its area is `W²/6`. Every
/// other shape takes THE SAME AREA (reading (A), confirmed by the owner 09-06) — a portrait grows
/// tall, a panorama grows wide, a square sits between — and then two caps apply with the aspect
/// kept: no wider than 60 % of the window (and never past the right margin, which is
/// [`hover_room`]), and no taller than 80 % of the stage band between title bar and filmstrip.
///
/// `aspect` is the SHOWN frame's w/h AFTER orientation — the fast entry's, else the thumbnail's —
/// so the box is the same before and after the fast frame lands and the card never resizes under
/// the pointer for a reason the photographer cannot see.
///
/// FALSIFIER (L28), each one RUN, and quoted here as the row ACTUALLY PRINTED it rather than as it
/// was predicted — the row walks its table in order and reaches an earlier cell than the one the
/// mutation is "about". Drop the height cap from `k`:
/// `1280x400 3:2: got 640.00x426.67, the table says 286x190`. Fix the width at `W/2` (i.e. drop the
/// equal-area rule): `aspect 1.3333 at 2560x1440: got 1280.00x960.00, the table says 1207x905`.
/// Drop [`hover_room`] from `cap_w`: `760x600 3:2: got 380.00x253.33, the table says 241x161`.
/// The row is `the_box_takes_the_photos_aspect_within_the_caps`.
#[must_use]
pub(crate) fn hover_box(win_w: f32, win_h: f32, aspect: f32) -> (f32, f32) {
    // A non-finite or non-positive aspect is not a photograph's shape; fall back to the standard
    // rather than let a NaN reach a published length.
    let a = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.5 };
    let band = (win_h - HOVER_TITLE_BAND - HOVER_FILM_BAND).max(0.0);
    let area = (win_w / 2.0) * (win_w / 3.0); // the 3:2 standard, half the window wide
    let w0 = (area * a).sqrt();
    let h0 = w0 / a;
    if w0 <= 0.0 || h0 <= 0.0 || !w0.is_finite() || !h0.is_finite() {
        return (0.0, 0.0);
    }
    let cap_w = (0.6 * win_w).min(hover_room(win_w));
    let cap_h = 0.8 * band;
    let k = 1.0f32.min(cap_w / w0).min(cap_h / h0).max(0.0);
    (w0 * k, h0 * k)
}

/// The hover card's rim: the frame round the photo box on every side, in logical px. ONE source with the
/// `HoverPreview`'s `hpground` inset (`Theme.space-1h`, which Slint cannot read from here): the rig row
/// `the_hover_previews_rim_is_one_number` holds the two equal, so neither can drift alone.
pub(crate) const HOVER_RIM: f32 = 6.0;

/// The hover card as published: the PHOTO BOX (the `hpground` the picture is drawn in) and the CARD round it
/// (the photo box plus [`HOVER_RIM`] on every side), both in logical px.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct HoverCard {
    pub(crate) photo: (f32, f32),
    pub(crate) card: (f32, f32),
}

/// **THE HOVER CARD: THE PHOTO BOX HAS THE PHOTO'S SHAPE, THE CARD IS THAT BOX PLUS THE RIM** (13 November,
/// the owner: "the aspect ratio of the outer part of that panel did not match the inner photo").
///
/// Until then the CARD took the photo's shape ([`hover_box`]) and the photo box was the card less 6 px on
/// every side. The same 12 px off both sides changes a box's shape, so `image-fit: contain` left strips of
/// `Theme.stage` on one axis: a 3:2 photo in the 640 x 427 card at 1280 x 720 drew 622.5 wide in a 628 box,
/// 2.75 px of ground left and right, and a rim that read 6 px on two sides and about 9 on the other two.
///
/// The sizing ruling is [`hover_box`]'s, unchanged, and is now the most room the CARD may take: the photo
/// box is the photo's shape fitted into that room less the rim, so the card is never bigger than the box
/// that ruling gives. Then, on whole device pixels at `sf` (so the photo's edges land on pixels and the card
/// stays whole at every scale whose rim is whole, 12 px times 1.0 to 3.0 in Windows' steps): the photo box's
/// LONG side is floored onto a whole device pixel, and its short side is the smallest whole device pixel
/// that holds the photo at that long side, taking one more device pixel off the long side while that would
/// pass the room. So the picture fills the long side exactly and leaves under one device pixel of ground in
/// all across the short side (under half a pixel on each side): never a strip of ground a person can see.
///
/// FALSIFIER: return the old card (`hover_box`, the photo box the card less the rim) and
/// `the_photo_box_takes_the_photos_shape_and_the_card_adds_the_rim` fails on the ground strip.
#[must_use]
pub(crate) fn hover_card(win_w: f32, win_h: f32, aspect: f32, sf: f32) -> HoverCard {
    const NONE: HoverCard = HoverCard { photo: (0.0, 0.0), card: (0.0, 0.0) };
    let a = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.5 };
    let s = dev_scale(sf);
    let (rw, rh) = hover_box(win_w, win_h, a);
    // The room for the photo box, in device px.
    let (mw, mh) = (((rw - 2.0 * HOVER_RIM) * s).max(0.0), ((rh - 2.0 * HOVER_RIM) * s).max(0.0));
    if mw < 1.0 || mh < 1.0 || !mw.is_finite() || !mh.is_finite() {
        return NONE;
    }
    // The photo's shape fitted into that room (device px, not yet whole).
    let (fw, fh) = if mw / mh > a { (mh * a, mh) } else { (mw, mw / a) };
    // The long side drives; the short side is the smallest whole pixel count that holds the photo at it.
    // `EPS` keeps a quotient that is whole up to float noise (960 / 1.5) from rounding up a whole pixel.
    const EPS: f32 = 1e-3;
    let (mut long, room_long, room_short, ratio) =
        if a >= 1.0 { (fw.floor(), mw.floor(), mh.floor(), a) } else { (fh.floor(), mh.floor(), mw.floor(), 1.0 / a) };
    long = long.min(room_long);
    let mut short = (long / ratio - EPS).ceil().max(1.0);
    // The ceiling can pass a room whose own edge is fractional by one pixel; each pixel off the long side
    // takes 1/ratio <= 1 off the short side's need, so this ends within `ratio + 1` steps.
    while short > room_short && long > 1.0 {
        long -= 1.0;
        short = (long / ratio - EPS).ceil().max(1.0);
    }
    let (pw, ph) = if a >= 1.0 { (long, short) } else { (short, long) };
    let photo = (pw / s, ph / s);
    HoverCard { photo, card: (photo.0 + 2.0 * HOVER_RIM, photo.1 + 2.0 * HOVER_RIM) }
}

/// The hover preview's state between ticks. Owned by `folder_grid::step_hover_preview` in an
/// `Rc<RefCell<_>>`; every field is moved only by [`hover_preview_step`], which is pure.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct HoverState {
    /// The tile the rest clock is running for, if any.
    pub(crate) rest_idx: Option<usize>,
    /// When that rest began, in the tick's own wall-clock milliseconds.
    pub(crate) rest_since_ms: u64,
    /// The tile whose picture is on screen.
    pub(crate) shown: Option<usize>,
    /// When the pointer left, while a card is still shown — the [`HOVER_LINGER_MS`] gap crossing.
    pub(crate) left_at_ms: Option<u64>,
    /// Is the press/Esc latch armed at all? A separate bit from `suppressed`, because a PRESS
    /// clears the pushed index first (the tile fires its hover callback with `hot: false` from
    /// `jta`'s down arm), so the latched value is legitimately `None` — and `None == None` would
    /// otherwise latch every ordinary no-hover tick. DEVIATION from the spec's single
    /// `suppressed: Option<usize>`, recorded in the round record's §C.
    pub(crate) suppressed_armed: bool,
    /// What was hovered when the latch armed. The latch's exit is `hovered` CHANGING away from it.
    pub(crate) suppressed: Option<usize>,
}

/// Everything [`hover_preview_step`] is allowed to read. Composed once per tick by
/// `folder_grid::step_hover_preview`; `live` is the Slint-composed gate `hover-preview-live`, never a
/// re-typed OR of its five terms (ledger L26/L27).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct HoverInput {
    /// The tile under the pointer; `None` for the −1 sentinel.
    pub(crate) hovered: Option<usize>,
    /// `hover-to-preview && sel-open && !immersive && !popup-open && !compare`, composed in Slint.
    pub(crate) live: bool,
    /// A press on the tile, or Esc: hide now, and stay hidden until the pointer moves elsewhere.
    pub(crate) pressed_or_esc: bool,
    /// Settings → REVIEW → Appears = "At once": the rest is zero and the card lands on the FIRST
    /// tick after the hover. The linger still applies — leaving is not the thing being A/B tested.
    pub(crate) instant: bool,
}

/// **ONE STEP OF THE HOVER PREVIEW**, pure and wall-clock. `now_ms` is the tick's single `Instant`
/// rendered as milliseconds, so every arm reads the same value.
///
/// The arms, in order, each of them a promotion or a demotion edge:
///  1. `!live` → [`HoverState::default()`]. THE FIVE GATE TERMS collapse here, and one of them is
///     itself a disjunction: `hover-to-preview` off, `sel-open` false (which is the panel's own
///     close, its own unmount and the immersive edge's second cause), `immersive`, `popup-open`
///     (six flags — every menu AND every modal sheet) and `compare`.
///     That is `step_immersive_reveal`'s own `else { 0 }` discipline — "so a stranded value can
///     never resurface on a mode exit" — and it is what answers ledger L43 here.
///
///     THE FOLDER SWAP IS **NOT** ONE OF THEM, stated because it would be easy to assume: nothing
///     about a swap makes the gate false. It is handled one layer out, twice — `review_selection::step_selection`
///     clears the pushed index in the same tick it `set_vec`s the new folder's rows, and the
///     PUBLISH record carries the generation, so a card left over from the old folder republishes
///     to `Image::default()` and unmounts (ledger L45, `the_preview_clears_on_a_folder_swap`).
///  2. `pressed_or_esc` → arm the latch on whatever is hovered; clear everything else.
///  3. the latch, while `hovered` has not changed → the state is returned unmoved.
///  4. hovered, with a card already shown → SWAP IN PLACE, instantly (the taskbar convention).
///  5. hovered, no card → (re)start the rest, and show once `now − rest_since ≥ rest_ms`.
///  6. not hovered, card shown → stamp `left_at`, and clear once `now − left_at ≥ HOVER_LINGER_MS`.
///
/// FALSIFIER (L28): spell arm 5 as a TICK COUNT and `the_rest_is_wall_clock` reddens at the 125 ms
/// idle cadence (shown at call #20 instead of at t = 375 ms); hard-wire `rest_ms` to
/// [`HOVER_REST_MS`] and `an_instant_setting_shows_on_the_first_tick` reddens with `shown: None`;
/// drop arm 3 and `esc_or_press_suppresses_until_the_pointer_leaves` reddens on the re-show.
#[must_use]
pub(crate) fn hover_preview_step(prev: &HoverState, input: HoverInput, now_ms: u64) -> HoverState {
    if !input.live {
        return HoverState::default();
    }
    if input.pressed_or_esc {
        return HoverState {
            suppressed_armed: true,
            suppressed: input.hovered,
            ..HoverState::default()
        };
    }
    if prev.suppressed_armed && prev.suppressed == input.hovered {
        return *prev;
    }
    let rest_ms = if input.instant { 0 } else { HOVER_REST_MS };
    let mut s = HoverState { suppressed_armed: false, suppressed: None, ..*prev };
    match input.hovered {
        Some(i) => {
            s.left_at_ms = None;
            if s.shown.is_some() {
                // The swap is INSTANT: a second rest between two tiles is not the taskbar's feel,
                // and the 120 ms linger is what carries the pointer across the 18 px gutter.
                s.shown = Some(i);
                s.rest_idx = Some(i);
            } else {
                if s.rest_idx != Some(i) {
                    s.rest_idx = Some(i);
                    s.rest_since_ms = now_ms;
                }
                if now_ms.saturating_sub(s.rest_since_ms) >= rest_ms {
                    s.shown = Some(i);
                }
            }
        }
        None => {
            s.rest_idx = None;
            if s.shown.is_some() {
                match s.left_at_ms {
                    None => s.left_at_ms = Some(now_ms),
                    Some(t) => {
                        if now_ms.saturating_sub(t) >= HOVER_LINGER_MS {
                            s.shown = None;
                            s.left_at_ms = None;
                        }
                    }
                }
            } else {
                s.left_at_ms = None;
            }
        }
    }
    s
}

/// v1.0.0-rc (queue item 31, sheet 2.5a answered 09-06) — **WHEN THE CARD APPEARS, AS A SEG'S
/// CELLS.**
///
/// The owner asked to A/B both timings, so the choice is a two-cell row and its labels come from
/// ONE source exactly as `InfoView`'s do (`the_settings_view_row_names_its_three_views` is that
/// idiom's freshest instance). `index()` is the persisted bool read as a cell number; `from_index`
/// REFUSES an out-of-range cell rather than degrading — the `InfoView::from_index` contract, for
/// its reason: a seg index that lands nowhere must write nothing at all. Pinned by
/// `hover_appears_labels_are_pinned_to_the_cells`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HoverAppears {
    /// The default: [`HOVER_REST_MS`] of stillness on the tile.
    Rest,
    /// `hover_preview_instant`: the card lands on the first tick after the pointer arrives.
    Instant,
}

impl HoverAppears {
    /// Seg cell index — and the persisted bool, read as a number.
    pub(crate) fn index(self) -> i32 {
        match self {
            HoverAppears::Rest => 0,
            HoverAppears::Instant => 1,
        }
    }

    /// Parse a cell index from the UI. `None` = out of range, and the caller writes nothing.
    pub(crate) fn from_index(i: i32) -> Option<HoverAppears> {
        match i {
            0 => Some(HoverAppears::Rest),
            1 => Some(HoverAppears::Instant),
            _ => None,
        }
    }

    /// The rendered cell label — the ONE source for the Settings seg's `opts` wording.
    pub(crate) fn label(self) -> &'static str {
        match self {
            HoverAppears::Rest => tr_noop!("After a short rest"),
            HoverAppears::Instant => tr_noop!("At once"),
        }
    }
}

/// The A/B row's cells, as the Seg renders them. Each label is placed AT ITS OWN INDEX rather than
/// pushed in source order, so "in index order" is a property of this function instead of a promise
/// about how it was typed — which is the whole reason [`HoverAppears::index`] exists.
///
/// Published at boot beside the other settings. The Slint side ALSO declares the two words as its
/// property default, and that is deliberate: `hover_appears_labels_are_pinned_to_the_cells` asserts
/// the RENDERED cells against `label()`, so a reword on either side reddens. A row that published
/// from here and then read it back would be comparing Rust to Rust and could not tell.
#[must_use]
pub(crate) fn hover_appears_opts() -> Vec<slint::SharedString> {
    let mut out: Vec<slint::SharedString> = vec![slint::SharedString::default(); 2];
    for a in [HoverAppears::Rest, HoverAppears::Instant] {
        let label = a.label();
        out[a.index() as usize] = i18n::tr(label).into();
    }
    out
}

// ───────────────────────────── title-bar culling HUD (H6, v0.7.2) ─────────────────────────────

thread_local! {
    /// The English message the empty stage card is showing, recorded where it is published. Logs
    /// stay English, and two messages may share one translation, so the log never works it out
    /// from the drawn text (round-2 review R1). Starts as the Slint default's message.
    static EMPTY_STAGE_ENGLISH: std::cell::Cell<&'static str> = const { std::cell::Cell::new("No folder open") };
}

/// Language packs (round 2): publish the empty stage card's message — drawn translated, and kept in
/// English for the immersive-toggle log. Callers pass the message through `tr_noop!`. With "Couldn't read this
/// folder" the start screen's folder is the folder with an x (`empty-unreadable`; the owner, 6 December 2026).
pub(crate) fn set_empty_stage_text(app: &MainWindow, english: &'static str) {
    EMPTY_STAGE_ENGLISH.with(|e| e.set(english));
    app.set_empty_text(i18n::tr(english).into());
    app.set_empty_unreadable(english == tr_noop!("Couldn't read this folder"));
}

/// The English message behind the empty card, for the log (that log line is macOS-only).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn empty_stage_text_english() -> &'static str {
    EMPTY_STAGE_ENGLISH.with(std::cell::Cell::get)
}

/// Shorten a folder path for the title-bar HUD: the drive + the NEAREST TWO layers, e.g.
/// `D:\…\1-1-2026Photos\101CANON` (user spec). A path that is already ≤ drive+2 layers shows in full.
/// The elision joins with the PLATFORM separator (`std::path::MAIN_SEPARATOR` — `\` on Windows, `/` on
/// macOS/Linux), so a Mac path elides as `/Users/…/Downloads/097` instead of a stray-backslash mix
/// (v0.8.60 owner/tester fix; on Windows the separator IS `\`, so this is byte-identical there).
///
/// v0.9.11 rider (the recorded Mac cosmetic): a Unix ABSOLUTE path has no Prefix component — its
/// anchor is `RootDir` alone — and the filter below drops RootDir, so the elided form LOST the
/// leading `/`: `/Users/ab/Pictures/RAW/097` rendered as `Users/…/RAW/097`, which reads like a
/// RELATIVE path (and sat inconsistently beside the ≤3-layer branch, whose `p.display()` keeps the
/// root: `/Users/ab/Downloads`). Fix: when the path's FIRST component is RootDir, re-prepend the
/// separator to the elided form. Windows drive/UNC paths anchor with a Prefix (`D:` /
/// `\\server\share`) as the first component, so their output is byte-identical by construction.
pub(crate) fn hud_dir(p: &std::path::Path) -> String {
    use std::path::Component;
    let comps: Vec<String> = p
        .components()
        .filter_map(|c| match c {
            Component::RootDir => None, // the separator is re-added by the join below
            other => {
                let s = other.as_os_str().to_string_lossy().to_string();
                (!s.is_empty()).then_some(s)
            }
        })
        .collect();
    if comps.len() <= 3 {
        return p.display().to_string();
    }
    let sep = std::path::MAIN_SEPARATOR;
    // Rootless-absolute guard (v0.9.11): first component RootDir ⇒ the join must re-add the root.
    let root = if matches!(p.components().next(), Some(Component::RootDir)) {
        String::from(sep)
    } else {
        String::new()
    };
    format!(
        "{root}{}{sep}…{sep}{}{sep}{}",
        comps[0],
        comps[comps.len() - 2],
        comps[comps.len() - 1]
    )
}

/// v0.8.116 (D-A, owner ruling): the title-bar pill's THREE renderings of ONE path, composed together
/// so they cannot describe different photos.
///
/// The pill names the CURRENT PHOTO (v0.7.5) — folder first, filename last — and Slint's `elide` cuts at
/// the END, so narrowing the window dropped the filename first: the pill lost the one thing it was added
/// for and kept the folder the user already knows. The owner's ruling adds a middle tier: "add a middle
/// tier that includes the filename, but still hides filename if too narrow (since the user can view the
/// filename via the exif panel anyway)".
///
/// So the degradation is by MEANING, and the UI picks the widest that fits (see the `path-shown` binding
/// in main_window.slint — the strings are the grammar, the font metrics are the compositor's):
///   * `full` — `hud_dir` + the platform separator + the name. Unchanged, byte for byte.
///   * `mid`  — the folder collapsed to the app's OWN elision mark, the name WHOLE. One "…" rather than
///     a progressively-trimmed folder: the middle tier's job is to say "this photo, somewhere above",
///     and a folder trimmed to a few characters says neither thing while re-introducing the per-shot
///     width jitter the v0.8.57 tier ladder exists to kill.
///   * `dir`  — the folder alone, i.e. the pill's pre-v0.7.5 content. The name is not lost: the EXIF
///     panel names it, which is the owner's own reason for allowing this tier at all.
///
/// The separator is `MAIN_SEPARATOR` throughout (the v0.8.60 fix): `\` on Windows — byte-identical to
/// the pre-v0.8.116 composition — and `/` on macOS, so the Mac pill never renders a stray backslash.
///
/// v0.8.117 (F10, pre-existing since v0.8.60): the FULL arm TRIMS a trailing separator off the folder
/// before joining. A photo whose parent IS a filesystem root takes `hud_dir`'s short branch, which
/// returns `Path::display()` — and that form CARRIES the root separator (`D:\`, `/`). Appending
/// MAIN_SEPARATOR again rendered `D:\\IMG_0001.JPG` in the pill. The `dir` tier is deliberately NOT
/// trimmed: at a root the folder alone genuinely IS `D:\`, and a bare `D:` would name a drive-relative
/// path, which is a different place on Windows.
pub(crate) fn hud_path_tiers(dir: &std::path::Path, file: &str) -> (String, String, String) {
    let folder = hud_dir(dir);
    let sep = std::path::MAIN_SEPARATOR;
    let stem = folder.strip_suffix(sep).unwrap_or(folder.as_str());
    (format!("{stem}{sep}{file}"), format!("…{sep}{file}"), folder)
}

/// A FOLDER'S OWN PATH AS THE TITLE BAR'S ONE-LINE WORDS (a landing: the folder before its first photo is named, and a
/// folder with no photo of its own, such as one the Library opens over that holds only folders): `path-text` is the
/// folder ([`hud_dir`]) and `path-mid` is empty, so no photo's name of the folder before can be shown under it.
/// `path-dir` (the folder alone) is the same folder: it tells the title bar these words are a folder's own path, not a
/// sentence (a scan's "Scanning …" leaves it empty), so no number stands beside them once they would be cut
/// (toolbar.slint, `folder-words`; the main session's reading of the owner's message 871, 6 December 2026).
pub(crate) fn publish_folder_words(app: &MainWindow, dir: &std::path::Path) {
    let folder = hud_dir(dir);
    app.set_path_text(folder.as_str().into());
    app.set_path_mid("".into());
    app.set_path_dir(folder.into());
}

/// v0.8.158 (B1c, OWNER RULING Q24) — **DO COMPARE'S TWO HALVES SHOW ONE PHOTOGRAPH?**
///
/// The ruling: wheel-browse MAY land both halves on the same photo (it is not prevented) — but when
/// it does, the two filenames beside the control bar turn yellow. The comparison is on the RESOLVED
/// SHOT INDEX in the live folder, which is this app's identity for a photograph, and never on the
/// display name (L42: two files that happen to share a basename are two photographs and must not
/// warn; one photograph reached through both halves is one index twice).
///
/// A one-line function on purpose: it exists so the decision has a NAME and a differential test,
/// and so a future "the names look the same" convenience cannot be dropped into `step_compare`
/// without walking past it.
pub(crate) fn compare_same_shot(a_idx: usize, b_idx: usize) -> bool {
    a_idx == b_idx
}

/// v0.8.37 (FIX A3) — the resume-position offer rule. A genuine folder OPEN (async, no landing hint)
/// offers "resume where you were". A partial stage's landing HINT never does, and neither does a
/// reread (delete, move-rejects, undo-move, recover), which is not an async open and lands by photo
/// ([`land_by_photo`]), so a landing is never second-guessed by the saved resume position. Pure
/// mirror of the apply_scan gate.
pub(crate) fn resume_offer_allowed(async_open: bool, has_landing_hint: bool) -> bool {
    async_open && !has_landing_hint
}

#[cfg(test)]
#[path = "landing_navigation_tests.rs"]
mod tests;
