//! The durable writer: the one writer thread (`WriteMsg`, `writer_loop`, `init_writer`) and what it saves (settings,
//! review data, XMP ratings, the Library's tickets), the review save records and their status, the barriers, and how
//! a failed save is reported. Also saving a folder's review rows (`save_row`, `save_selection_via`).
use super::*;

// ───────────────────── durable background writer (v0.8.36, ITEM 1) ─────────────────────
// A dedicated single-consumer thread owns every settings.json / falcon_review_data.json save, so the
// fsync never runs on the UI thread. A single FIFO channel gives same-target ORDERING (last-write-wins)
// for free; BARRIER messages give a blocking drain at the three durability points (before delete/recycle,
// at Apply-rotations completion, on exit). Payloads are never silently dropped: a failed write retries
// once, then surfaces (log_event ALWAYS + a message the tick drains into the events centre).

pub(crate) enum WriteMsg {
    Write { target: PathBuf, data: Vec<u8> },
    PinnedFolders(crate::pinned_folders::Request),
    /// Issue #11 batch B1: settings.json, the same durable write as `Write`, whose outcome completes
    /// attempt `ticket` in `saves` ([`SettingsSaves`]), so the shutdown save can tell an unchanged
    /// saved state from one whose last save is pending or failed.
    Settings { target: PathBuf, data: Vec<u8>, ticket: u64, saves: &'static SettingsSaves },
    /// v0.8.131 (F-P3 rule 6): a folder's review data, addressed by its FOLDER. The writer thread
    /// resolves the file name at WRITE time from on-disk facts ([`review_write_name`]) instead of
    /// the UI thread baking a path in at enqueue time. That kills two forks at once: the
    /// enqueue-then-convert reorder (a save queued against the old name while the ladder renamed
    /// it, or the reverse), and the multi-instance divergence where two Falcons disagree about
    /// which name a folder has. Whatever happened to the folder in between, the bytes land on the
    /// file the folder actually has.
    /// R1 (1 November safety round): `data` is the same `Arc` the folder's [`REVIEW_LATEST`] entry
    /// keeps until this ticket is on disk, so keeping it costs no copy.
    ReviewData { dir: PathBuf, data: ReviewBytes, ticket: u64, library: bool },
    /// v0.8.69 (E/H2): a surgical `xmp:Rating` sidecar write — the read-modify-write runs ON the writer
    /// thread (never the UI thread), preserving all foreign sidecar content. Rides the SAME FIFO as the
    /// JSON writes, so the existing durability barriers (Apply / delete / exit) flush pending rating
    /// sidecars for free (last-write-wins per sidecar path). `rating` is 0..=5 (0 = cleared/unrated).
    XmpRating { sidecar: PathBuf, rating: u8 },
    /// One folder's catch-up over several folders (`xmp_catch_up.rs`, [`crate::xmp_catch_up::FolderWrites`]), done
    /// HERE, on the writer thread: each photo's stars as they are now (what the editing sessions held at the
    /// agreement, else the folder's saved review data read now). Skip unrated photos and missing files.
    /// In the FIFO, so a star given after the catch-up was queued still lands last.
    XmpCatchUp(Box<crate::xmp_catch_up::FolderWrites>),
    LibraryRatings(Arc<crate::library_ratings::Packet>),
    FinishRatingSubmission(Arc<crate::library_ratings::Submission>),
    RecoverLibraryRatings(PathBuf),
    DiscardLibraryRatings(PathBuf),
    RetryLibraryRatings(PathBuf),
    /// v0.8.151 (F2): ONE diagnostic line, APPENDED (never atomically replaced) to the log file the
    /// caller resolved at call time, with the caller's timestamp already formatted in.
    ///
    /// [`log_event`] was an `eprintln!` + `create_dir_all` + open + `write_all` + close per line,
    /// under a process-wide mutex, on whatever thread called it — while eighteen decode workers
    /// appended several lines per decode through the same mutex, and the tick called it too. Its own
    /// contract two lines above `log_path` says "never the 60 Hz path"; the wave MEASURED the cost
    /// and it is small (`log=` ≤0.6 ms over 48 firings, so the class was demoted from "the stall" to
    /// hygiene) — but the contract violation is real and its cost is unbounded if the duty cycle
    /// ever rises. Riding the same FIFO as the writes also means a line logged before a save still
    /// appears before it.
    ///
    /// RESIDUAL, stated rather than discovered later: a HARD abort (an uncatchable GPU/driver fault,
    /// not a panic) can now lose the last few queued lines, and the log's stated purpose is that its
    /// last line points at what killed the process. That is why [`LOG_INLINE`] exists and why the
    /// panic hook and the whole shutdown tail keep writing inline; the remaining window is the
    /// sub-millisecond one between a worker's `send` and the writer's `write_all`.
    Log { target: PathBuf, line: String, ticket: u64 },
    /// Raw writer seam retained for the existing cache safety and FIFO fixtures.
    #[cfg(test)]
    DateCacheWrite { dir: PathBuf, data: Vec<u8> },
    /// Date taken's complete rows plus the number of actual new reads at their tail. Resolved
    /// against current bytes on the shared FIFO, so Library rows added meanwhile survive.
    TakenDateCache { dir: PathBuf, rows: Vec<TakenRow>, read_new: usize, photos: usize },
    /// Library delta, resolved against current files on this FIFO. The ack is actual write
    /// success, not enqueue acceptance; only successful commits queue merged-source removals.
    LibraryDateCache { request: date_cache_write::Request, ack: std::sync::mpsc::Sender<date_cache_write::Commit> },
    /// Date taken sort: remove a folder's own `falcon.cache`. The folder, never a file: see
    /// [`remove_own_date_cache`], the only thing this reaches.
    DateCacheRemove { dir: PathBuf, preserve_tree: bool },
    /// Test-only fence for the primary queue and all runnable Library sidecars.
    #[cfg(test)]
    Barrier(std::sync::mpsc::Sender<()>),
    /// Acknowledge earlier primary writes and all runnable sidecar attempts for these folders.
    FolderBarrier { dirs: Vec<PathBuf>, ack: std::sync::mpsc::Sender<bool> },
    #[cfg(test)]
    ObserveWriterIdle(std::sync::mpsc::Sender<()>),
}

/// A REVIEW FILE'S BYTES ON THEIR WAY TO THE WRITER: made already (every save that hands over text), or the snapshot
/// they are made from by whoever needs them first ([`ReviewBytes::later`]: the photo view's tick save and a finished
/// Apply, on the interface thread, hand over the snapshot and the WRITER THREAD makes the text). Shared, as the made
/// bytes always were: the queue's message and the save record's unsaved copy ([`LatestReview`]) are one object, so the
/// text is made once whoever asks.
#[derive(Clone)]
pub(crate) struct ReviewBytes(Arc<ReviewBytesOf>);

struct ReviewBytesOf {
    /// The snapshot the bytes are made from; `None` when they were handed over made.
    snapshot: Option<Arc<crate::review_peek::ReviewSnapshot>>,
    made: std::sync::OnceLock<Arc<[u8]>>,
}

impl ReviewBytes {
    /// The file of `snapshot`, its text not made yet.
    pub(crate) fn later(snapshot: Arc<crate::review_peek::ReviewSnapshot>) -> ReviewBytes {
        ReviewBytes(Arc::new(ReviewBytesOf { snapshot: Some(snapshot), made: std::sync::OnceLock::new() }))
    }

    /// The bytes, made now if nobody has yet ([`review_file_text`], the one place a review file's text is made).
    /// Asked by the writer when it writes, by the inline write when there is no writer, and by a folder open that
    /// reads a save still in the queue ([`unsaved_review_bytes`]).
    pub(crate) fn get(&self) -> std::io::Result<Arc<[u8]>> {
        if let Some(made) = self.0.made.get() {
            return Ok(made.clone());
        }
        let Some(snapshot) = &self.0.snapshot else {
            return Err(std::io::Error::other("review bytes with neither text nor snapshot"));
        };
        let text = review_file_text(&snapshot.photos, &snapshot.rotations, &snapshot.attrs).map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(self.0.made.get_or_init(|| text.into_bytes().into()).clone())
    }
}

impl From<Arc<[u8]>> for ReviewBytes {
    fn from(made: Arc<[u8]>) -> ReviewBytes {
        ReviewBytes(Arc::new(ReviewBytesOf { snapshot: None, made: made.into() }))
    }
}

impl From<Vec<u8>> for ReviewBytes {
    fn from(made: Vec<u8>) -> ReviewBytes {
        Arc::<[u8]>::from(made).into()
    }
}

impl From<&[u8]> for ReviewBytes {
    fn from(made: &[u8]) -> ReviewBytes {
        Arc::<[u8]>::from(made).into()
    }
}

/// Consume primary writes in FIFO order, then yield between Library photos. The same
/// worker serialises sidecar updates from both views. A file action can wait for its own
/// folders while reviews and unrelated file actions continue to make progress.
#[cfg(test)]
pub(crate) fn writer_loop(
    rx: std::sync::mpsc::Receiver<WriteMsg>,
    mut sink: impl FnMut(&Path, &[u8]) -> std::io::Result<()>,
    mut xmp_sink: impl FnMut(&Path, u8) -> std::io::Result<()>,
    on_fail: impl FnMut(&Path, std::io::Error, bool), resolve_review: impl FnMut(&Path) -> PathBuf,
    log_sink: impl FnMut(&Path, &str, u64),
) {
    writer_loop_inner(rx, |path, data, _| sink(path, data).map(|()| None), |path, stars, _| xmp_sink(path, stars), on_fail, resolve_review, log_sink);
}

fn writer_loop_inner(
    rx: std::sync::mpsc::Receiver<WriteMsg>,
    mut sink: impl FnMut(&Path, &[u8], bool) -> std::io::Result<Option<crate::review_peek::CountStamp>>,
    // v0.8.69 (E/H2): the xmp:Rating sidecar sink — a read-modify-write keyed by (sidecar, rating). Kept a
    // Separate injected closure so FIFO tests can record sidecar writes independently and
    // the JSON path is byte-for-byte unchanged. Same retry-once-then-surface discipline as `sink`.
    mut xmp_sink: impl FnMut(&Path, u8, bool) -> std::io::Result<()>,
    // v0.8.70 (FIX 5): the `is_xmp` flag lets the surface pick an HONEST message — a rating-sidecar failure
    // is NOT selection-json data loss (the star is safe in Falcon's json), so it must not reuse the "your
    // latest changes may not be on disk" alarm. Call sites pass `false` for JSON, `true` for XmpRating.
    mut on_fail: impl FnMut(&Path, std::io::Error, bool),
    // v0.8.131 (F-P3 rule 6): folder → the review-data file that folder actually has, asked ON THE
    // WRITER THREAD at write time. Injected for the same reason the sinks are: the resolution is an
    // on-disk fact, and the fork it closes has to be testable without racing two real processes.
    mut resolve_review: impl FnMut(&Path) -> PathBuf,
    // v0.8.151 (F2): the log APPEND sink. Injected like the other two, and deliberately NOT folded
    // into `sink`: a log line is appended, never atomically replaced, and it must never be retried
    // or surfaced — a failing log that raised an events-centre entry (which logs) would be a loop.
    mut log_sink: impl FnMut(&Path, &str, u64),
) {
    let mut followups = std::collections::VecDeque::new();
    let mut ratings = crate::library_ratings::Writer::default();
    let mut barriers = Vec::new();
    #[cfg(test)]
    let mut idle_observers = Vec::<std::sync::mpsc::Sender<()>>::new();
    loop {
        barriers.retain(|b| !ratings.confirm(b));
        let msg = if let Some(msg) = followups.pop_front().or_else(|| rx.try_recv().ok()) {
            msg
        } else if ratings.slice(&barriers, &mut |p, r| xmp_sink(p, r, false)) {
            continue;
        } else {
            #[cfg(test)]
            for observer in idle_observers.drain(..) { let _ = observer.send(()); }
            match rx.recv() { Ok(msg) => msg, Err(_) => break }
        };
        // R1: one payload type for the three durable writes. Review data arrives shared with its
        // save record; the small settings and registry files are copied once here.
        let (target, data, review, settings): (PathBuf, Arc<[u8]>, _, _) = match msg {
            WriteMsg::Write { target, data } => (target, data.into(), None, None),
            WriteMsg::PinnedFolders(request) => {
                let path = request.file.clone();
                let editing = request.editing();
                match request.run(&mut |p, bytes| sink(p, bytes, false).map(|_| ())) {
                    Err(e) => on_fail(&path, e, false),
                    Ok(()) if editing => save_failure_ended(&path),
                    Ok(()) => (),
                }
                continue;
            }
            WriteMsg::Settings { target, data, ticket, saves } => (target, data.into(), None, Some((saves, ticket))),
            WriteMsg::ReviewData { dir, data, ticket, library } => match data.get() {
                Ok(bytes) => (resolve_review(&dir), bytes, Some((dir, ticket, library)), None),
                // The file's text could not be made from its snapshot: this save failed, as a write that failed
                // twice does. Its record keeps the snapshot and the backstop asks again.
                Err(e) => {
                    let failed: std::io::Result<WriteStamp> = Err(std::io::Error::other(e.to_string()));
                    review_save_completed(&dir, ticket, &failed);
                    ratings.review_failed(&dir);
                    if library {
                        log_event("library: review write failed after retry");
                    } else {
                        on_fail(&resolve_review(&dir), e, false);
                    }
                    continue;
                }
            },
            WriteMsg::LibraryRatings(packet) => {
                let (dir, crate::library_ratings::Payload { root, data, ticket, changes, submission }) = packet.take();
                ratings.stage(root, dir.clone(), Arc::unwrap_or_clone(changes), submission);
                (resolve_review(&dir), data, Some((dir, ticket, true)), None)
            }
            WriteMsg::FinishRatingSubmission(token) => { ratings.finish_submission(&token); continue; }
            WriteMsg::RecoverLibraryRatings(root) => { ratings.recover(&root, true); continue; }
            WriteMsg::DiscardLibraryRatings(root) => { ratings.recover(&root, false); continue; }
            WriteMsg::RetryLibraryRatings(dir) => { ratings.retry(&dir); continue; }
            WriteMsg::Log { target, line, ticket } => {
                log_sink(&target, &line, ticket);
                continue;
            }
            #[cfg(test)]
            WriteMsg::DateCacheWrite { dir, data } => {
                write_date_cache(&dir, &data);
                continue;
            }
            WriteMsg::TakenDateCache { dir, rows, read_new, photos } => {
                date_cache_taken::commit(&dir, &rows, read_new, photos);
                continue;
            }
            WriteMsg::LibraryDateCache { request, ack } => {
                let _ = ack.send(date_cache_write::commit_queued(request, &mut followups));
                continue;
            }
            WriteMsg::DateCacheRemove { dir, preserve_tree } => {
                if !preserve_tree || date_cache_taken::removal_wanted(&dir) { remove_own_date_cache(&dir); }
                continue;
            }
            WriteMsg::XmpRating { sidecar, rating } => {
                // Same retry-once-then-surface as a JSON write; a rating-sidecar failure NEVER aborts culling.
                match xmp_sink(&sidecar, rating, true).or_else(|_| xmp_sink(&sidecar, rating, true)) {
                    Ok(()) => { ratings.ordinary_sidecar(&sidecar); save_failure_ended(&sidecar); }
                    Err(e) => on_fail(&sidecar, e, true),
                }
                continue;
            }
            WriteMsg::XmpCatchUp(writes) => {
                // Same retry-once-then-surface as a single sidecar write.
                writes.write(&mut |sidecar, stars| xmp_sink(sidecar, stars, true).or_else(|_| xmp_sink(sidecar, stars, true)),
                    &mut |sidecar, result| match result {
                        Ok(()) => { ratings.ordinary_sidecar(sidecar); save_failure_ended(sidecar); }
                        Err(e) => on_fail(sidecar, e, true),
                    });
                continue;
            }
            #[cfg(test)]
            WriteMsg::Barrier(ack) => {
                barriers.push(crate::library_ratings::FolderBarrier {
                    dirs: ratings.all_ready(), ack: Box::new(move |_| { let _ = ack.send(()); }),
                });
                continue;
            }
            WriteMsg::FolderBarrier { dirs, ack } => {
                barriers.push(crate::library_ratings::FolderBarrier {
                    dirs, ack: Box::new(move |done| { let _ = ack.send(done); }),
                });
                continue;
            }
            #[cfg(test)]
            WriteMsg::ObserveWriterIdle(ack) => { idle_observers.push(ack); continue; }
        };
        // Complete only the newest ticket for a folder. An old failure must not
        // overwrite the state of a newer queued/successful save.
        let mut write = || sink(&target, &data, review.is_some());
        let result = write().or_else(|_| write());
        let library_review = review.as_ref().is_some_and(|(_, _, library)| *library);
        if let Some((dir, ticket, _)) = review {
            review_save_completed(&dir, ticket, &result);
            if result.is_ok() { ratings.saved(&dir, &data); }
            else { ratings.review_failed(&dir); }
        }
        if let Some((saves, ticket)) = settings { saves.complete(ticket, result.is_ok()); }
        if result.is_ok() {
            save_failure_ended(&target); // 1.0.15 (review R2): this file saved — a later failure shows again
        }
        if let Err(e) = result {
            // Report every terminal failure, even for a stale visit or Apply/exit save.
            // Suppressing it as "already reported" can hide an unsaved rebased journal.
            if library_review {
                // The Library reads unique failed folders from the ticket ledger for one notice.
                log_event("library: review write failed after retry");
            } else {
                on_fail(&target, e, false);
            }
        }
    }
}

/// Spawn the writer worker + register its handle. Called ONCE from `main` right after `log_init`.
///
/// v0.8.151 (F2): the handle is published only AFTER the thread is known to be running. v0.8.150
/// published it first, so a spawn failure left a `Sender` whose `Receiver` had just been dropped —
/// survivable for the `enqueue_*` family (the `SendError` arm writes inline) but not for a queue
/// that now also carries every log line, where the send has to be the fast path.
pub(crate) fn init_writer() {
    let (tx, rx) = std::sync::mpsc::channel::<WriteMsg>();
    let fails: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let fails_w = fails.clone();
    let spawned = std::thread::Builder::new()
        .name("falcon-writer".into())
        .spawn(move || {
            // Real sink: the durable write, wrapped in catch_unwind so a panic inside fs code can't kill
            // the writer thread (which would silently drop every LATER payload). A panic → Err → the
            // loop's retry-once-then-surface path handles it. Cleanup: write_atomic removes its own temp
            // on the error path; a panic-leaked temp is reaped by reap_stale_temps at folder-load.
            let sink = |p: &Path, d: &[u8], review: bool| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write_to_disk(p, d, review)))
                    .unwrap_or_else(|_| Err(std::io::Error::other("writer panicked mid-write")))
            };
            // v0.8.69 (E/H2): the real rating-sidecar sink. Surgical create/update via the proven decode
            // writer; logs ONE greppable line per actual write (skips AlreadyTarget), maps a SidecarErr →
            // io::Error so the loop's retry/surface path handles it exactly like a JSON write.
            let xmp_sink = |p: &Path, rating: u8, log_member: bool| -> std::io::Result<()> {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    match falcon_decode::write_xmp_rating_sidecar(p, rating) {
                        Ok(falcon_decode::SidecarKind::AlreadyTarget) => Ok(()),
                        // One Library rating pass can touch thousands of sidecars. Its folder
                        // outcome serves the notice; never enqueue a log message per member.
                        Ok(_) if !log_member => Ok(()),
                        Ok(_) => {
                            log_event(&format!("xmp-sync: wrote Rating {rating} — {}", p.display()));
                            Ok(())
                        }
                        Err(e) => Err(std::io::Error::other(format!("xmp-sync FAILED for {} — {e}", p.display()))),
                    }
                }))
                .unwrap_or_else(|_| Err(std::io::Error::other("xmp writer panicked mid-write")))
            };
            let on_fail = |p: &Path, e: std::io::Error, is_xmp: bool| report_writer_failure(p, &e, is_xmp, &fails_w);
            writer_loop_inner(rx, sink, xmp_sink, on_fail, review_write_target, log_append_inline);
        });
    if spawned.is_err() {
        // WRITER stays unset. The pin store has a serial background fallback. The other
        // durable saves and log lines use their existing inline fallbacks.
        log_event("writer: FAILED to spawn the background writer thread — using fallback saves");
        return;
    }
    let _ = WRITER.set(WriterHandle { tx, fails }); // Err = already initialized (never expected)
}

pub(crate) fn startup_ratings(root: PathBuf, enabled: bool) -> WriteMsg {
    if enabled { WriteMsg::RecoverLibraryRatings(root) } else { WriteMsg::DiscardLibraryRatings(root) }
}

/// The photo view finishes sidecar messages accepted in this process when the switch turns
/// off. It carries none across a restart. Retire previous-session journals when starting off.
pub(crate) fn start_library_ratings(enabled: bool) {
    if let (Some(writer), Some(root)) = (WRITER.get(), crate::library_ratings::journal_root()) {
        let _ = writer.tx.send(startup_ratings(root, enabled));
    }
}

/// Queue bytes or a transaction on the same FIFO as the shutdown barrier. Return an
/// unaccepted message so its caller can apply the fallback appropriate to that file.
pub(crate) fn enqueue_write(msg: WriteMsg) -> Option<WriteMsg> {
    match WRITER.get() {
        Some(h) => h.tx.send(msg).err().map(|e| e.0),
        None => Some(msg),
    }
}

/// The registry retains its inline fallback during early boot and in direct-call tests.
pub(crate) fn enqueue_bytes(target: &Path, data: Vec<u8>) {
    if let Some(WriteMsg::Write { target, data }) = enqueue_write(WriteMsg::Write { target: target.into(), data }) {
        let _ = write_atomic(&target, &data);
    }
}

/// v0.8.131 (F-P3 rule 6): enqueue a folder's review data WITHOUT naming its file. The writer
/// resolves the target when it writes; the inline fallbacks (writer gone / never started) resolve
/// it at the same moment they write, so every route asks the same question at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReviewSaveStatus { Pending, Saved, Failed }
#[derive(Clone, Copy)]
struct ReviewSaveRecord { ticket: u64, status: ReviewSaveStatus }
impl ReviewSaveRecord {
    fn complete(&mut self, ticket: u64, ok: bool) {
        if self.ticket == ticket {
            self.status = if ok { ReviewSaveStatus::Saved } else { ReviewSaveStatus::Failed };
        }
    }
}
static REVIEW_SAVES: std::sync::LazyLock<Mutex<HashMap<PathBuf, ReviewSaveRecord>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static REVIEW_TICKET: AtomicU64 = AtomicU64::new(1);
static REVIEW_VISIT: AtomicU64 = AtomicU64::new(0);
/// End the outgoing visit after its final flush, before swapping photos. Old
/// completions still report failures, but cannot drive retries/recovery in the new visit.
/// CS-53: a folder whose newest attempt failed is still retried, through [`REVIEW_LATEST`]
/// ([`review_save_needs_retry`]).
pub(crate) fn begin_review_visit() {
    let mut saves = REVIEW_SAVES.lock().unwrap_or_else(|e| e.into_inner());
    saves.clear();
    REVIEW_VISIT.fetch_add(1, Ordering::Relaxed);
    forget_shown_save_failures(); // 1.0.15: a new visit may show a still-failing save again
}
/// An accepted Library window or recenter keeps the roll's save records and failure counts.
pub(crate) fn begin_review_landing(library: bool) {
    if !library { begin_review_visit(); }
}
pub(crate) fn review_visit() -> u64 { REVIEW_VISIT.load(Ordering::Relaxed) }
#[cfg(test)]
fn review_save_complete(dir: &Path, ticket: u64, ok: bool) {
    review_save_completed(dir, ticket, &if ok { Ok(None) } else { Err(std::io::ErrorKind::Other.into()) });
}

type WriteStamp = Option<crate::review_peek::CountStamp>;

fn write_to_disk(target: &Path, bytes: &[u8], review: bool) -> std::io::Result<WriteStamp> {
    if review { write_stamped_review(target, bytes) } else { write_atomic(target, bytes).map(|()| None) }
}

fn write_stamped_review(target: &Path, bytes: &[u8]) -> std::io::Result<WriteStamp> {
    falcon_decode::file_io::write_atomic_observed(target, bytes, |temp| crate::review_peek::written_stamp(target, temp))
}

/// The stamp belongs to the bytes of a successful ticket, including when a newer ticket is
/// pending or failed. A photo row uses it to recognise its own writes and advance its merge base.
#[derive(Clone, Copy)]
pub(crate) struct ReviewWrites {
    pub(crate) latest: u64,
    pub(crate) pending: bool,
    pub(crate) written: Option<(u64, WriteStamp)>,
}

pub(crate) fn review_writes(dir: &Path) -> Option<ReviewWrites> {
    REVIEW_LATEST.lock().unwrap_or_else(|e| e.into_inner()).get(dir).map(|r| ReviewWrites {
        latest: r.attempt.ticket, pending: r.attempt.status == ReviewSaveStatus::Pending, written: r.written,
    })
}

fn review_save_completed(dir: &Path, ticket: u64, result: &std::io::Result<WriteStamp>) {
    let ok = result.is_ok();
    if let Some(record) = REVIEW_SAVES.lock().unwrap_or_else(|e| e.into_inner()).get_mut(dir) {
        record.complete(ticket, ok);
    }
    if let Some(latest) = REVIEW_LATEST.lock().unwrap_or_else(|e| e.into_inner()).get_mut(dir) {
        latest.attempt.complete(ticket, ok);
        // R1: only this entry's own ticket, written, releases its bytes. An older ticket's success
        // says nothing about them, and a failure keeps them for the next open of the folder.
        if let Ok(stamp) = result {
            latest.written = Some((ticket, *stamp));
            if latest.attempt.ticket == ticket { latest.unsaved = None; }
        }
    }
}
/// R1 (1 November safety round): a [`REVIEW_LATEST`] entry. `unsaved` holds the exact bytes of
/// `attempt` until that attempt is on disk, so a quick return to the folder (or a return after the
/// write failed) reads them instead of the older file ([`load_selection_through_ledger`]).
struct LatestReview { written: Option<(u64, WriteStamp)>, attempt: ReviewSaveRecord, unsaved: Option<ReviewBytes>, library: bool }
/// Issue #11 batch B1: each folder's newest save attempt in this process, OUTLIVING visits: the
/// memory the final flushes ask ([`final_flush_owed`]). [`REVIEW_SAVES`] is cleared at each ordinary photo landing,
/// same-folder rescans (a sort pick, a delete) included, so a save that failed after one would read as
/// clean and a gated exit flush would skip it, where the unconditional one used to retry it. Same
/// tickets, same completion; forgotten only when the folder is freshly opened from disk
/// ([`forget_review_attempts`]).
/// R1 (1 November safety round): it also keeps the newest attempt's bytes until they are written,
/// and never drops them before ([`LatestReview`]).
static REVIEW_LATEST: std::sync::LazyLock<Mutex<HashMap<PathBuf, LatestReview>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
/// B1: the newest save attempt for `dir` in this process, whichever visit made it.
pub(crate) fn review_final_status(dir: &Path) -> Option<ReviewSaveStatus> {
    REVIEW_LATEST.lock().unwrap_or_else(|e| e.into_inner()).get(dir).map(|r| r.attempt.status)
}
/// B1: `dir` was freshly opened (not a same-folder rescan), so its live review state is what is on
/// disk now and earlier attempts no longer say anything about it.
/// R1: …unless the newest attempt is still unsaved. Then the open read its bytes, not the disk
/// ([`load_selection_through_ledger`]), and the entry stays until they are written or replaced.
pub(crate) fn forget_review_attempts(dir: &Path) {
    let mut latest = REVIEW_LATEST.lock().unwrap_or_else(|e| e.into_inner());
    if latest.get(dir).is_some_and(|r| r.unsaved.is_none()) {
        latest.remove(dir);
    }
}
/// R1: the bytes of `dir`'s newest save attempt while they are not on disk. The shared holder is cloned
/// under the lock; the bytes are asked of it (and made, if the writer has not reached that save yet) and parsed by
/// the caller outside it.
pub(crate) fn unsaved_review_bytes(dir: &Path) -> Option<Arc<[u8]>> {
    let unsaved = REVIEW_LATEST.lock().unwrap_or_else(|e| e.into_inner()).get(dir).and_then(|r| r.unsaved.clone());
    unsaved.and_then(|bytes| bytes.get().ok())
}
/// Safety round review R1 (1 November): does `dir` still have unsaved bytes (its newest save is
/// queued or failed)? Then an empty state is a change to save, not a clean folder to skip
/// ([`save_selection_via`]).
fn review_save_unsettled(dir: &Path) -> bool {
    REVIEW_LATEST.lock().unwrap_or_else(|e| e.into_inner()).get(dir).is_some_and(|r| r.unsaved.is_some())
}
pub(crate) fn review_save_status(dir: &Path) -> Option<ReviewSaveStatus> {
    REVIEW_SAVES.lock().unwrap_or_else(|e| e.into_inner()).get(dir).map(|r| r.status)
}
/// cur_dir may name the previous photo folder while the displayed folder is empty.
/// Such a view can neither retry a save nor announce its recovery.
/// CS-53 (1 November safety round): the folder's newest attempt in any visit counts too. A same-folder
/// rescan (a sort pick, a delete, a move, an undo) starts a new visit, which clears this visit's
/// record, and its baseline matches the map it carried, so without it a failed save would no longer be
/// retried. A failed attempt keeps its bytes until they are written, and every open of the folder reads
/// them ([`load_selection_through_ledger`]), so the retry writes the newest state, never an older one.
pub(crate) fn review_save_needs_retry(dir: &Path, has_photos: bool) -> bool {
    has_photos
        && (review_save_status(dir) == Some(ReviewSaveStatus::Failed)
            || review_final_status(dir) == Some(ReviewSaveStatus::Failed))
}

/// R6 (1 November safety round): why a folder's review file was there but couldn't be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReviewUnreadable {
    /// Reading it failed: a lock, a permission, a cloud-only file while offline, another I/O error.
    ReadError,
    /// It doesn't parse (or isn't UTF-8), and setting it aside as `.corrupt` failed.
    Damaged,
    /// It is over [`SELECTION_MAX_BYTES`], so it is never read.
    TooLarge,
}
/// R6: what a folder open's review read found ([`load_selection`], [`load_selection_through_ledger`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReviewLoad {
    /// The file, or this process's unsaved save bytes for the folder, was read.
    Loaded,
    /// Nothing to read: no file, 0-byte debris, or a damaged file now set aside as `.corrupt`. The
    /// folder starts clean and empty, and its first save writes a new file.
    Absent,
    /// A file is there but couldn't be used. Nothing is ever saved over it ([`save_selection_via`]).
    Unresolved(ReviewUnreadable),
}
/// R6: the folders whose review file couldn't be read when they were last opened (the value:
/// whether a refused save has been logged yet). Set and cleared only by [`note_review_load`].
static REVIEW_UNRESOLVED: std::sync::LazyLock<Mutex<HashMap<PathBuf, bool>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
/// R6: a fresh visit records its review read (`apply_scan`, at the landing). An unresolved read
/// marks the folder, so every save to it is refused until a later open reads it, and returns the
/// warning to show; any other read clears the mark.
pub(crate) fn note_review_load(dir: &Path, load: ReviewLoad) -> Option<String> {
    let mut unresolved = REVIEW_UNRESOLVED.lock().unwrap_or_else(|e| e.into_inner());
    match load {
        ReviewLoad::Unresolved(why) => {
            unresolved.insert(dir.to_path_buf(), false);
            Some(review_unreadable_warning(why))
        }
        ReviewLoad::Loaded | ReviewLoad::Absent => {
            unresolved.remove(dir);
            None
        }
    }
}
/// R6: was `dir`'s review file unreadable when it was last opened?
pub(crate) fn review_data_unresolved(dir: &Path) -> bool {
    REVIEW_UNRESOLVED.lock().unwrap_or_else(|e| e.into_inner()).contains_key(dir)
}
/// [`review_data_unresolved`] for any of several folders, under one lock (the Library's Apply rotations fade,
/// `RollView::rotations_wait`, asked once a tick while the Review panel is shown over the Library).
pub(crate) fn review_data_unresolved_any<'a>(mut dirs: impl Iterator<Item = &'a Path>) -> bool {
    let unresolved = REVIEW_UNRESOLVED.lock().unwrap_or_else(|e| e.into_inner());
    !unresolved.is_empty() && dirs.any(|dir| unresolved.contains_key(dir))
}
/// Safety round review R2 (1 November, owner: grey it out): Apply rotations waits while the folder
/// it acts on (`cur_dir`, the folder its plan and its review save use) is marked unreadable. Apply
/// would write the turn into the photo, but the review save after it is refused, so the file would
/// keep an older pending turn for that photo and add it on top once the file reads again. One answer
/// for the button (`apply-rotations-waits`, set at every landing in `apply_scan`), the ask and the
/// run. No folder (`""`) never waits. It ends with the mark: a reopen that reads, or a fresh visit.
pub(crate) fn apply_rotations_waits(dir: &str) -> bool {
    !dir.is_empty() && review_data_unresolved(Path::new(dir))
}
/// R6: `Some(first)` when a save to `dir` must be refused; `first` is true only for the first
/// refusal since the mark was set, so the log says it once.
fn review_save_refused(dir: &Path) -> Option<bool> {
    let mut unresolved = REVIEW_UNRESOLVED.lock().unwrap_or_else(|e| e.into_inner());
    unresolved.get_mut(dir).map(|logged| !std::mem::replace(logged, true))
}
/// R6: the amber warning for an unresolved read, one sentence per cause (owner-approved wording).
pub(crate) fn review_unreadable_warning(why: ReviewUnreadable) -> String {
    match why {
        ReviewUnreadable::ReadError => i18n::tr("Couldn't read this folder's review data — it may be only in the cloud while you're offline, open in another program, or blocked by folder permissions. It's left untouched, and changes made here won't be saved. Reopen the folder to try again."),
        ReviewUnreadable::Damaged => i18n::tr("This folder's review data looks damaged, and Falcon couldn't set it aside — another program may have it open. It's left untouched, and changes made here won't be saved. Reopen the folder to try again."),
        ReviewUnreadable::TooLarge => i18n::tr("This folder's review data is too large to read (over 16 MB), which usually means it's damaged. It's left untouched, and changes made here won't be saved. To start fresh, move falcon_review_data.json out of the folder."),
    }
    .to_string()
}

pub(crate) fn enqueue_review_data(dir: &Path, data: Vec<u8>) -> std::io::Result<()> {
    enqueue_review_data_via(WRITER.get().map(|h| &h.tx), dir, data)
}
/// [`enqueue_review_data`] with the writer's queue named (`None`: not started), so a test can hand it
/// a channel the real [`writer_loop`] drains.
fn enqueue_review_data_via(
    tx: Option<&std::sync::mpsc::Sender<WriteMsg>>,
    dir: &Path,
    data: Vec<u8>,
) -> std::io::Result<()> {
    submit_review(tx, dir, ReviewPayload::Photo(data.into()))
}

/// [`enqueue_review_data`] for a save whose text the writer makes ([`ReviewBytes::later`], from [`save_row_live`]):
/// the same queue, the same ticket and the same record, which holds the snapshot until its file is written.
pub(crate) fn enqueue_review_snapshot(dir: &Path, data: ReviewBytes) -> std::io::Result<()> {
    enqueue_review_snapshot_via(WRITER.get().map(|h| &h.tx), dir, data)
}
/// [`enqueue_review_snapshot`] with the writer's queue named, as [`enqueue_review_data_via`].
fn enqueue_review_snapshot_via(tx: Option<&std::sync::mpsc::Sender<WriteMsg>>, dir: &Path, data: ReviewBytes) -> std::io::Result<()> {
    submit_review(tx, dir, ReviewPayload::Photo(data))
}

/// Use the shared FIFO and ticket ledger. Library failures are counted by folder.
static LIBRARY_TICKETS: AtomicBool = AtomicBool::new(false);

pub(crate) fn enqueue_library_review(dir: &Path, bytes: Vec<u8>) -> std::io::Result<()> {
    submit_review(WRITER.get().map(|h| &h.tx), dir, ReviewPayload::Library(bytes.into()))
}

pub(crate) fn enqueue_library_ratings(dir: &Path, bytes: Vec<u8>, changes: Arc<crate::library_ratings::Changes>) -> std::io::Result<()> {
    let root = crate::library_ratings::journal_root();
    submit_rated_via(WRITER.get().map(|h| &h.tx), root, dir, bytes, changes)
}

pub(crate) fn submit_rated_via(tx: Option<&std::sync::mpsc::Sender<WriteMsg>>, root: impl Into<Option<PathBuf>>, dir: &Path,
    bytes: Vec<u8>, changes: Arc<crate::library_ratings::Changes>) -> std::io::Result<()> {
    submit_review(tx, dir, ReviewPayload::Ratings(bytes.into(), root.into(), changes))
}

pub(crate) fn retry_library_sidecars() {
    let Some(writer) = WRITER.get() else { return };
    for dir in crate::library_ratings::claim_retries() {
        if writer.tx.send(WriteMsg::RetryLibraryRatings(dir.clone())).is_err() {
            crate::library_ratings::release_retry(&dir);
        }
    }
}

enum ReviewPayload {
    Ratings(Arc<[u8]>, Option<PathBuf>, Arc<crate::library_ratings::Changes>),
    Photo(ReviewBytes),
    Library(Arc<[u8]>),
    Retry(u64),
}

fn submit_review(tx: Option<&std::sync::mpsc::Sender<WriteMsg>>, dir: &Path, payload: ReviewPayload) -> std::io::Result<()> {
    let (data, ticket) = {
        // Publication and send share the ordering lock. A detached retry must still own its
        // failed ticket here, or it could land behind a more recent edit to the same folder.
        let mut saves = REVIEW_SAVES.lock().unwrap_or_else(|e| e.into_inner());
        let mut latest = REVIEW_LATEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut rated = None;
        let (data, library): (ReviewBytes, bool) = match payload {
            ReviewPayload::Ratings(data, root, changes) => { rated = Some((root, changes, data.clone())); (data.into(), true) }
            ReviewPayload::Photo(data) => (data, false),
            ReviewPayload::Library(data) => (data.into(), true),
            ReviewPayload::Retry(expected) => {
                let Some(old) = latest.get(dir) else { return Ok(()) };
                if old.attempt.ticket != expected || old.attempt.status != ReviewSaveStatus::Failed
                    || review_data_unresolved(dir) { return Ok(()); }
                let Some(data) = old.unsaved.clone() else { return Ok(()) };
                (data, true)
            }
        };
        if library { LIBRARY_TICKETS.store(true, Ordering::Relaxed); }
        let ticket = REVIEW_TICKET.fetch_add(1, Ordering::Relaxed);
        let attempt = ReviewSaveRecord { ticket, status: ReviewSaveStatus::Pending };
        saves.insert(dir.to_owned(), attempt);
        let written = latest.get(dir).and_then(|r| r.written);
        latest.insert(dir.to_owned(), LatestReview { written, attempt, unsaved: Some(data.clone()), library });
        drop(latest);
        if let Some((root, changes, made)) = rated {
            if let Some(tx) = tx {
                let payload = crate::library_ratings::Payload { root, changes, data: made, ticket,
                    submission: crate::library_ratings::submission(tx) };
                match crate::library_ratings::Packet::send(tx, dir, payload) {
                    Ok(()) => return Ok(()),
                    Err(held) => crate::library_ratings::keep_offline(dir, held.root, held.changes),
                }
            } else {
                crate::library_ratings::keep_offline(dir, root, changes);
            }
        } else if let Some(tx) = tx {
            crate::library_ratings::seal(dir);
            let msg = WriteMsg::ReviewData { dir: dir.to_owned(), data: data.clone(), ticket, library };
            if tx.send(msg).is_ok() { return Ok(()); }
        }
        (data, ticket)
    };
    let target = review_write_target(dir);
    let result = data.get().and_then(|bytes| write_stamped_review(&target, &bytes));
    review_save_completed(dir, ticket, &result);
    if result.is_ok() {
        save_failure_ended(&target); // 1.0.15 (review R2): the tick's "Ratings not saved" may show again
    }
    result.map(|_| ())
}

/// Outstanding tickets for a close or retry. An active Library also covers saves left behind
/// by the photo view. Outside it only obligations created by a Library edit follow the window.
pub(crate) fn outstanding_reviews(include_photo: bool) -> Vec<(PathBuf, ReviewSaveStatus, u64)> {
    if !include_photo && !LIBRARY_TICKETS.load(Ordering::Relaxed) { return Vec::new(); }
    REVIEW_LATEST.lock().unwrap_or_else(|e| e.into_inner()).iter()
        .filter(|(_, save)| (include_photo || save.library) && save.attempt.status != ReviewSaveStatus::Saved)
        .map(|(dir, save)| (dir.clone(), save.attempt.status, save.attempt.ticket))
        .collect()
}

pub(crate) fn retry_library_ticket(dir: &Path, ticket: u64) {
    // An inline failure also completes its ticket and leaves its bytes and folder count intact.
    if crate::review_peek::writable_peek(dir).is_ok() {
        let _ = submit_review(WRITER.get().map(|h| &h.tx), dir, ReviewPayload::Retry(ticket));
    }
}

/// A writer's queue of a unit's own, for the units of other modules that save review data as the
/// app does: what they enqueue goes through [`enqueue_review_data_via`], and [`TestWriter::run`]
/// drains it through the durable writer and the same stamped write as the app.
#[cfg(test)]
pub(crate) struct TestWriter {
    tx: RefCell<Option<std::sync::mpsc::Sender<WriteMsg>>>,
    rx: RefCell<Option<std::sync::mpsc::Receiver<WriteMsg>>>,
    /// How many saves reached the queue.
    pub(crate) queued: Cell<usize>,
}
#[cfg(test)]
impl TestWriter {
    pub(crate) fn new() -> TestWriter {
        let (tx, rx) = std::sync::mpsc::channel();
        TestWriter { tx: RefCell::new(Some(tx)), rx: RefCell::new(Some(rx)), queued: Cell::new(0) }
    }

    /// What a save hands its bytes to: the app's [`enqueue_review_data`], into this queue.
    pub(crate) fn enqueue(&self, dir: &Path, data: Vec<u8>) -> std::io::Result<()> {
        self.queued.set(self.queued.get() + 1);
        enqueue_review_data_via(self.tx.borrow().as_ref(), dir, data)
    }

    /// The writer runs over everything queued so far; its first `failing_tries` tries fail.
    pub(crate) fn run(&self, failing_tries: usize) {
        let (tx, rx) = std::sync::mpsc::channel();
        drop(self.tx.borrow_mut().replace(tx));
        let queued = self.rx.borrow_mut().replace(rx).expect("a queue");
        let mut tries = 0;
        let sink = |target: &Path, data: &[u8], review: bool| {
            tries += 1;
            if tries <= failing_tries { Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)) } else { write_to_disk(target, data, review) }
        };
        writer_loop_inner(queued, sink, |_, _, _| Ok(()), |_, _, _| {}, review_write_target, |_, _, _| {});
    }
}

// ───────────── XMP rating sync (v0.8.69, E/H2 — the OUTPUT contract) ─────────────
// The star ratings leave the app as `xmp:Rating` sidecars so Lightroom / Bridge read them. All UI-thread
// bookkeeping (the sync JOURNAL, the delta diff, the folder-open reseed) lives here; the actual read-
// modify-write runs off-thread on the durable writer (`enqueue_xmp_rating` → the FIFO), so culling never
// blocks on sidecar I/O and the existing Apply/delete/exit barriers flush pending rating writes for free.

/// Enqueue a surgical `xmp:Rating` sidecar write onto the background writer (the read-modify-write happens
/// ON the writer thread). If the writer isn't up (very early boot / a unit test), fall back to a
/// SYNCHRONOUS write so a rating is never silently dropped — and direct-call tests observe it immediately.
pub(crate) fn enqueue_xmp_rating(sidecar: &Path, rating: u8) {
    if let Some(dir) = sidecar.parent() { crate::library_ratings::seal(dir); }
    match WRITER.get() {
        Some(h) => {
            if let Err(std::sync::mpsc::SendError(WriteMsg::XmpRating { sidecar, rating })) =
                h.tx.send(WriteMsg::XmpRating { sidecar: sidecar.to_path_buf(), rating })
            {
                let _ = falcon_decode::write_xmp_rating_sidecar(&sidecar, rating);
            }
        }
        None => {
            let _ = falcon_decode::write_xmp_rating_sidecar(sidecar, rating);
        }
    }
}

/// One folder's catch-up over several folders ([`WriteMsg::XmpCatchUp`]), on the writer's FIFO as
/// [`enqueue_xmp_rating`]; with no writer up (very early boot, a unit test) it is done here, synchronously.
pub(crate) fn enqueue_xmp_catch_up(writes: crate::xmp_catch_up::FolderWrites) {
    enqueue_xmp_catch_up_via(WRITER.get().map(|h| &h.tx), writes);
}

/// [`enqueue_xmp_catch_up`] on the writer `channel` (a test rig drains its own channel with [`writer_loop`]).
pub(crate) fn enqueue_xmp_catch_up_via(channel: Option<&std::sync::mpsc::Sender<WriteMsg>>, writes: crate::xmp_catch_up::FolderWrites) {
    crate::library_ratings::seal(&writes.dir);
    let writes = match channel {
        Some(tx) => match tx.send(WriteMsg::XmpCatchUp(Box::new(writes))) {
            Ok(()) => return,
            Err(std::sync::mpsc::SendError(WriteMsg::XmpCatchUp(writes))) => *writes,
            Err(_) => return,
        },
        None => writes,
    };
    writes.write(&mut |sidecar, stars| falcon_decode::write_xmp_rating_sidecar(sidecar, stars).map(|_| ())
        .map_err(|e| std::io::Error::other(e.to_string())), &mut |_, _| {});
}

/// PURE: diff the current shots' ratings against the sync journal (shot NAME → last-synced rating), return
/// the `(shot_index, rating)` list whose rating differs (an XMP write is due), and UPDATE the journal in
/// place. Name-keyed so a re-scan / re-sort never misfires; ratings clamp to 0..=5 (0 = cleared/unrated).
/// Unit-tested — the impure enqueue wrapper ([`sync_xmp_ratings`]) is a thin loop over this.
pub(crate) fn xmp_rating_deltas(
    shots: &[Shot],
    ratings: &[i32],
    journal: &mut HashMap<String, u8>,
) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    for (i, s) in shots.iter().enumerate() {
        let r = ratings.get(i).copied().unwrap_or(0).clamp(0, 5) as u8;
        if journal.get(&s.name).copied() != Some(r) {
            journal.insert(s.name.clone(), r);
            out.push((i, r));
        }
    }
    out
}

/// Seed the sync journal to the CURRENT ratings WITHOUT enqueuing any write — called on every folder open
/// (the journal is name-keyed, and names repeat across folders, so it MUST be cleared + reseeded) and
/// after a backfill, and when the switch goes on over one folder with nothing rated (`xmp_catch_up::folder_on`: nothing
/// is written then). The invariant it maintains: only rating CHANGES made after this point sync; a folder's
/// pre-existing ratings never mass-write on open (the agreed toggle-enable backfill is the one explicit catch-up).
pub(crate) fn reseed_xmp_journal(shots: &[Shot], ratings: &[i32], journal: &RefCell<HashMap<String, u8>>) {
    let mut j = journal.borrow_mut();
    j.clear();
    for (i, s) in shots.iter().enumerate() {
        let r = ratings.get(i).copied().unwrap_or(0).clamp(0, 5) as u8;
        j.insert(s.name.clone(), r);
    }
}

/// When sync is ON, enqueue an `xmp:Rating` sidecar write for every shot whose rating changed since the
/// last sync (per the journal), for EACH present file side (RAW → `basename.xmp`, finished → `name.ext.xmp`
/// — the same naming the delete path counts). No-op when `on` is false (so a default-OFF install writes
/// zero sidecars). Called from the periodic/quiescence flush AND right before the Apply/delete/exit
/// durability barriers, so a rating changed in the last quiescence window is still enqueued before a barrier
/// drains the FIFO. Writes coalesce per sidecar (last-write-wins in the FIFO).
pub(crate) fn sync_xmp_ratings(
    on: bool,
    shots: &[Shot],
    ratings: &[i32],
    journal: &RefCell<HashMap<String, u8>>,
) {
    if !crate::library_open::permit_list(shots, crate::library_open::WriteAction::Xmp) { return; }
    if !on {
        return;
    }
    let deltas = xmp_rating_deltas(shots, ratings, &mut journal.borrow_mut());
    for (i, r) in deltas {
        let s = &shots[i];
        if let Some(raw) = &s.raw {
            enqueue_xmp_rating(&falcon_decode::sidecar_path_for(raw, true), r);
        }
        if let Some(jpg) = &s.jpg {
            enqueue_xmp_rating(&falcon_decode::sidecar_path_for(jpg, false), r);
        }
    }
}

/// One folder's "Write sidecars" at switch-on. Queue only photos rated in Falcon, leaving any
/// other sidecars alone. Reseed every photo, including zeros, so the next normal save writes
/// only subsequent changes. Return (files queued, rated photos) for the summary log.
pub(crate) fn xmp_backfill(
    shots: &[Shot],
    ratings: &[i32],
    journal: &RefCell<HashMap<String, u8>>,
) -> (usize, usize) {
    if !crate::library_open::permit_list(shots, crate::library_open::WriteAction::Xmp) { return (0, 0); }
    let mut files = 0usize;
    let mut photos = 0usize;
    for (i, s) in shots.iter().enumerate() {
        let r = ratings.get(i).copied().unwrap_or(0).clamp(0, 5) as u8;
        if r == 0 {
            continue;
        }
        photos += 1;
        for (path, raw) in [(&s.raw, true), (&s.jpg, false)] {
            if let Some(path) = path {
                enqueue_xmp_rating(&falcon_decode::sidecar_path_for(path, raw), r);
                files += 1;
            }
        }
    }
    reseed_xmp_journal(shots, ratings, journal);
    (files, photos)
}

/// Test rigs drain the primary queue and every runnable Library rating pass.
#[cfg(test)]
pub(crate) fn writer_barrier(timeout: std::time::Duration) {
    if WRITER.get().and_then(|h| writer_ack(&h.tx, timeout)) == Some(false) {
        log_event(&format!(
            "writer: FLUSH BARRIER exceeded {timeout:?} — proceeding without confirmation (a slow/hung drive?)"
        ));
    }
}

/// Wait for earlier primary writes and the current sidecar passes in the action's folders.
/// A blocked save keeps its usual retry. Without a writer, reviews finish inline.
#[track_caller] // the tripwire names the line that asked (`ui_thread::forbid`)
pub(crate) fn writer_confirmed_for(dirs: Vec<PathBuf>, timeout: std::time::Duration) -> bool {
    let _on_ui = crate::ui_thread::forbid("waiting for the writer");
    let all = dirs.is_empty();
    let start = std::time::Instant::now();
    let primary = WRITER.get().is_none_or(|h| confirm_folder_writer_channel(&h.tx, dirs, timeout));
    let pins = !all || crate::pinned_folders::flush_fallback(timeout.saturating_sub(start.elapsed()));
    primary && pins
}

pub(crate) fn confirm_folder_writer_channel(channel: &std::sync::mpsc::Sender<WriteMsg>,
    dirs: Vec<PathBuf>, timeout: std::time::Duration) -> bool {
    let (ack, rx) = std::sync::mpsc::channel();
    crate::library_ratings::boundary(|| channel.send(WriteMsg::FolderBarrier { dirs, ack }).is_ok())
        && rx.recv_timeout(timeout) == Ok(true)
}

/// The photo view keeps its bounded wait and continues on timeout.
#[track_caller] // the tripwire names the line that asked (`ui_thread::forbid`)
pub(crate) fn writer_barrier_for(dirs: Vec<PathBuf>, timeout: std::time::Duration) {
    if !writer_confirmed_for(dirs, timeout) {
        log_event("writer: folder flush not confirmed; proceeding");
    }
}

/// THE SAME FENCE, NOT WAITED IN: [`begin_folder_flush`] queues the barrier of [`writer_barrier_for`] and comes back at
/// once; the caller keeps this and looks at it once a tick ([`FolderFlush::poll`]). For the interface thread, which
/// must never sit in a channel while a slow disk writes (Apply rotations' end did, up to its 10 seconds).
pub(crate) struct FolderFlush {
    /// The writer's answer when it comes, or what is known already: `Err(true)` with no writer (every save was
    /// written inline, as [`writer_confirmed_for`] answers), `Err(false)` when the barrier could not be queued.
    answer: Result<std::sync::mpsc::Receiver<bool>, bool>,
    /// The limit of [`writer_barrier_for`]: past it the flush counts as not confirmed, and the caller carries on.
    deadline: Instant,
}

impl FolderFlush {
    /// Has the writer answered? `None`: not yet, and the limit has not passed. `Some(true)`: everything queued
    /// before the barrier has been written (attempted, as a barrier promises) and the folders' runnable sidecar
    /// passes are done. `Some(false)`: not confirmed (the limit passed, or the writer is gone); the caller says so
    /// ([`FolderFlush::answered`]) and carries on, as the waited form does. Never waits.
    pub(crate) fn poll(&self, now: Instant) -> Option<bool> {
        match &self.answer {
            Err(known) => Some(*known),
            Ok(answer) => match answer.try_recv() {
                Ok(done) => Some(done),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(false),
                Err(std::sync::mpsc::TryRecvError::Empty) => (now >= self.deadline).then_some(false),
            },
        }
    }

    /// [`FolderFlush::poll`], with the waited form's log line for a flush that was not confirmed. `true`: answered,
    /// either way; the caller goes on with what followed the barrier.
    pub(crate) fn answered(&self, now: Instant) -> bool {
        match self.poll(now) {
            None => false,
            Some(true) => true,
            Some(false) => {
                log_event("writer: folder flush not confirmed; proceeding");
                true
            }
        }
    }
}

/// Queue the barrier for `dirs` on the app's writer and come back without waiting ([`FolderFlush`]).
pub(crate) fn begin_folder_flush(dirs: Vec<PathBuf>, timeout: std::time::Duration) -> FolderFlush {
    match WRITER.get() {
        Some(writer) => begin_folder_flush_on(&writer.tx, dirs, timeout),
        None => FolderFlush { answer: Err(true), deadline: Instant::now() },
    }
}

/// [`begin_folder_flush`] with the writer's queue named, so a unit can hand it a channel the real loop drains.
pub(crate) fn begin_folder_flush_on(channel: &std::sync::mpsc::Sender<WriteMsg>, dirs: Vec<PathBuf>, timeout: std::time::Duration) -> FolderFlush {
    let (ack, answer) = std::sync::mpsc::channel();
    let queued = crate::library_ratings::boundary(|| channel.send(WriteMsg::FolderBarrier { dirs, ack }).is_ok());
    FolderFlush { answer: if queued { Ok(answer) } else { Err(false) }, deadline: Instant::now() + timeout }
}

#[cfg(test)]
pub(crate) fn confirm_writer_channel(channel: &std::sync::mpsc::Sender<WriteMsg>, timeout: std::time::Duration) -> bool {
    writer_ack(channel, timeout) == Some(true)
}

#[cfg(test)]
fn writer_ack(channel: &std::sync::mpsc::Sender<WriteMsg>, timeout: std::time::Duration) -> Option<bool> {
    let (tx, rx) = std::sync::mpsc::channel();
    crate::library_ratings::boundary(|| channel.send(WriteMsg::Barrier(tx)).ok())?;
    Some(rx.recv_timeout(timeout).is_ok())
}

/// v0.9.59 (OWNER RULING 08-02 — ⌘Q always quits): the file-operation SAFE-BOUNDARY barrier for the
/// immediate-quit path. ⌘Q must never be deferred and never prompt, but it must also never leave a
/// copy/move/export half-written — so the WINDOW goes at once (the event loop exits on the keypress)
/// and this bounded wait runs afterwards, in the shutdown tail, where there is no UI left to defer.
///
/// Fix round 1 (1 November, CS-32): it runs on every platform now, whenever a file operation is
/// still running at exit (`shutdown_waits_for_file_op`). The web export polls its own `cancel`;
/// Copy picks, Move rejected (v0.9.61) and Apply rotations (fix round 1) poll `op_cancel`, which the
/// save sequence raises first, so the wait usually ends after one file or photo. Undo move and
/// Empty have no cancel; for them the boundary is the end of the batch. Same 10 s shape as
/// `writer_barrier`: a hung network drive must never wedge exit forever. Returns true if the
/// operation finished inside the budget.
///
/// `Acquire` loads: OpGuard stores `false` (SeqCst) after the worker's last `publish_applied`, so a
/// load that sees `false` also sees every shot published before it; the `DrainAppliedRotations`
/// step that follows then takes them all.
pub(crate) fn await_file_op_boundary(busy: &AtomicBool, budget: std::time::Duration) -> bool {
    if !busy.load(Ordering::Acquire) {
        return true; // the overwhelmingly common case — zero cost, zero noise
    }
    log_event(&format!(
        "quit: a file operation was in flight — waiting up to {budget:?} for its safe boundary (queued remainder cancelled where the worker supports it)"
    ));
    let deadline = std::time::Instant::now() + budget;
    while busy.load(Ordering::Acquire) {
        if std::time::Instant::now() >= deadline {
            log_event(
                "quit: file operation STILL running at the boundary deadline — exiting anyway (it may be incomplete)",
            );
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    log_event("quit: in-flight file operation reached its boundary — proceeding with the flush");
    true
}

/// The sentence a give-up shows the user. PURE (path + error text in, message out) so the three
/// shapes are table-tested rather than read.
///
/// v0.8.70 (FIX 5): an XMP rating-sidecar failure is NOT a data-loss event — the star is safely in
/// Falcon's json; only the external sidecar export didn't land. It gets its own honest message
/// (naming the sidecar's photo) instead of the "changes may not be on disk" alarm.
///
/// v0.8.131 (F-P3 rule 9): a review-data failure names **"Review data"** and the FOLDER, not the
/// file. Under the read-through arm the path can be `falcon_selection.json` — the name the app
/// spent this round removing from the user's vocabulary — and a full path is not what the user
/// recognises anyway. Everything else keeps the original text verbatim.
pub(crate) fn writer_fail_message(p: &Path, err: &str, is_xmp: bool) -> String {
    match writer_fail_subject(p, is_xmp) {
        WriterFail::Xmp(photo) => tr_format!(
            "Couldn't update the XMP sidecar for {photo} — it may be locked by another app. Ratings are safe in Falcon.",
            photo = photo
        ),
        WriterFail::Review(folder) => tr_format!(
            "Review data FAILED to save for {folder} ({err}) — your latest changes may not be on disk",
            folder = folder,
            err = err
        ),
        WriterFail::Other(path) => tr_format!(
            "Save FAILED for {path} ({err}) — your latest changes may not be on disk",
            path = path,
            err = err
        ),
    }
}

/// Language packs (round 2): the same sentence in English for the writer's log line (logs stay
/// English); the events centre shows [`writer_fail_message`], translated.
pub(crate) fn writer_fail_log_text(p: &Path, err: &str, is_xmp: bool) -> String {
    match writer_fail_subject(p, is_xmp) {
        WriterFail::Xmp(photo) => format!(
            "Couldn't update the XMP sidecar for {photo} — it may be locked by another app. Ratings are safe in Falcon."
        ),
        WriterFail::Review(folder) => {
            format!("Review data FAILED to save for {folder} ({err}) — your latest changes may not be on disk")
        }
        WriterFail::Other(path) => format!("Save FAILED for {path} ({err}) — your latest changes may not be on disk"),
    }
}

/// What a writer give-up names: the sidecar's photo, the review data's folder, or the file's path.
enum WriterFail {
    Xmp(String),
    Review(String),
    Other(String),
}

fn writer_fail_subject(p: &Path, is_xmp: bool) -> WriterFail {
    if is_xmp {
        return WriterFail::Xmp(
            p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string()),
        );
    }
    let is_review = p
        .file_name()
        .map(|n| n == std::ffi::OsStr::new(SELECTION_FILE) || n == std::ffi::OsStr::new(LEGACY_SELECTION_FILE))
        .unwrap_or(false);
    if is_review {
        let folder = p
            .parent()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.parent().map(|d| d.display().to_string()).unwrap_or_default());
        return WriterFail::Review(folder);
    }
    WriterFail::Other(p.display().to_string())
}

/// 1.0.15 (PR #4 review SAVE-O2; reworked for review R2): the files whose save failure is SHOWN and
/// has not recovered. A folder whose saves keep failing is retried on the ~15 s backstop, and every
/// failed retry used to post a fresh error notice: on a write-protected SD card, a read-only share or
/// an NTFS drive on a Mac, an error toast every 15 s, crowding the events list. Now a failure shows
/// when it STARTS and its retries stay quiet; it ends when a write to the same file succeeds, so the
/// next failure shows again.
///
/// Keyed by the file written — the review data, settings.json, an XMP sidecar — never by the
/// message, which is translated and reads the same for two folders with the same name. The writer
/// starts and ends failures on its own thread, in queue order ([`report_writer_failure`],
/// `writer_loop`); the inline review-data route does the same ([`enqueue_review_data`] and the
/// tick's "Ratings not saved"). A new folder visit forgets them all ([`begin_review_visit`]), so a
/// folder that still fails warns once more when the user comes back. Only the repeated NOTICE is
/// dropped: every failure is still logged, still reaches the writer's failure callback and still
/// drives the retry state.
static FAILING_SAVES: Mutex<std::collections::BTreeSet<PathBuf>> = Mutex::new(std::collections::BTreeSet::new());

/// A save to `target` failed. True when this starts a failure (show it); false when it is another
/// failure of one already shown (stay quiet).
pub(crate) fn save_failure_starts(target: &Path) -> bool {
    FAILING_SAVES.lock().unwrap_or_else(|e| e.into_inner()).insert(target.to_path_buf())
}

/// A save to `target` succeeded: its failure, if any, is over, and the next one shows.
pub(crate) fn save_failure_ended(target: &Path) {
    FAILING_SAVES.lock().unwrap_or_else(|e| e.into_inner()).remove(target);
}

/// A new folder visit began: a save that is still failing may warn once more.
pub(crate) fn forget_shown_save_failures() {
    FAILING_SAVES.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The real writer's give-up surface (its `on_fail`): log every failure, and queue a notice for the
/// tick only when the failure starts ([`save_failure_starts`]).
fn report_writer_failure(p: &Path, e: &std::io::Error, is_xmp: bool, notices: &Mutex<Vec<String>>) {
    // The XMP message doesn't embed the io detail (kept clean for the toast) — append it to the
    // LOG line only, so the failing cause is still greppable. The JSON message already carries it.
    // Language packs (round 2): the log names the failure in English; the notice is translated.
    let m_log = writer_fail_log_text(p, &e.to_string(), is_xmp);
    log_event(&format!("writer: {m_log}{}", if is_xmp { format!(" — {e}") } else { String::new() }));
    if save_failure_starts(p) {
        notices.lock().unwrap_or_else(|x| x.into_inner()).push(writer_fail_message(p, &e.to_string(), is_xmp));
    }
}

/// Drain the writer's failure messages (the tick pushes each into the events centre). Empty if none or
/// the writer isn't initialized.
pub(crate) fn writer_take_fails() -> Vec<String> {
    match WRITER.get() {
        Some(h) => std::mem::take(&mut *h.fails.lock().unwrap_or_else(|x| x.into_inner())),
        None => Vec::new(),
    }
}

/// Write the folder's selection atomically into the folder itself. Returns the entry count
/// written or an error string for the UI; logs failures (the folder may be read-only — e.g.
/// a locked SD card — which must not crash or silently lose data).
///
/// For the units: the app saves through [`save_row`], which reaches the same choke point.
#[cfg(test)]
pub(crate) fn save_selection(
    dir: &Path,
    map: &BTreeMap<String, Sel>,
    rotations: &BTreeMap<String, u8>,
    attrs: &FolderAttrs, // v0.8.49: sort/resume attrs ride the same file — EVERY writer must pass the live ones or a flush would erase them
) -> Result<usize, ReviewSaveError> {
    save_selection_via(dir, map, rotations, attrs, enqueue_review_data)
}

/// R6 (1 November safety round): why a review save did not reach the writer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ReviewSaveError {
    /// The folder's review file couldn't be read when it was opened ([`ReviewLoad::Unresolved`]),
    /// so nothing is saved over it. The open already warned; callers show nothing more.
    Unreadable,
    /// Serializing or queueing the save failed.
    Failed(String),
}
impl std::fmt::Display for ReviewSaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // Log text only (English): `flush_sel` shows no notice for it.
            Self::Unreadable => f.write_str("not saved: the folder's review data couldn't be read when it was opened, so it is left untouched"),
            Self::Failed(e) => f.write_str(e),
        }
    }
}

/// Issue #11 batch B1 (the owner's plan): does a FINAL flush (shutdown, folder switch) write? Only if
/// the snapshot changed since the window last loaded or enqueued it, or that save may not be on disk
/// (pending or failed). A window that changed nothing then cannot overwrite what another window saved.
#[must_use]
pub(crate) fn final_flush_needed(changed: bool, pending_or_failed: bool) -> bool {
    changed || pending_or_failed
}

/// B1: the ONE final review-data flush, shared by the folder switch (`flush_old`) and the shutdown
/// tail: the rule of [`SaveReason::Leaving`] and [`SaveReason::Quitting`], and its write. `baseline` is the folder's
/// row's (`folder_table::FolderRow::baseline`), the state it last loaded or enqueued: a
/// comparison point, never proof of a durable write, so a pending or failed attempt in any visit
/// ([`review_final_status`]) forces the write too. Advanced only by a successful enqueue.
/// `Ok(true)` = written, `Ok(false)` = skipped.
fn final_flush(
    dir: &Path,
    snapshot: &Arc<crate::review_peek::ReviewSnapshot>,
    baseline: &RefCell<Baseline>,
    submit: impl FnOnce(&Path, &Arc<crate::review_peek::ReviewSnapshot>) -> Result<(), ReviewSaveError>,
) -> Result<bool, ReviewSaveError> {
    if !final_flush_owed(dir, baseline, snapshot) {
        log_event("review data: unchanged since the last save — final flush skipped");
        return Ok(false);
    }
    write_snapshot(dir, snapshot, baseline, submit)
}

/// [`final_flush`] for the units that hold a folder's entries as maps: the same rule and the same write, through
/// the door that hands over text ([`text_door`]). `enqueue` is [`enqueue_review_data`] in the app's own saves.
#[cfg(test)]
pub(crate) fn final_review_flush(
    dir: &Path,
    map: &BTreeMap<String, Sel>,
    rotations: &BTreeMap<String, u8>,
    attrs: &FolderAttrs,
    baseline: &RefCell<Baseline>,
    enqueue: impl FnOnce(&Path, Vec<u8>) -> std::io::Result<()>,
) -> Result<bool, ReviewSaveError> {
    let snapshot = Arc::new(crate::review_peek::ReviewSnapshot { photos: map.clone(), rotations: rotations.clone(), attrs: attrs.clone() });
    final_flush(dir, &snapshot, baseline, text_door(enqueue))
}

/// The final flushes' rule on a snapshot: written when it differs from the
/// baseline, or when the folder's newest attempt in any visit is pending or failed. One spelling,
/// for the flush itself ([`final_flush`]) and for whoever asks without writing
/// ([`final_save_owed`]).
fn final_flush_owed(dir: &Path, baseline: &RefCell<Baseline>, snapshot: &crate::review_peek::ReviewSnapshot) -> bool {
    let unsure = matches!(review_final_status(dir), Some(ReviewSaveStatus::Pending | ReviewSaveStatus::Failed));
    final_flush_needed(!baseline.borrow().holds(snapshot), unsure)
}

/// Would a final flush of this row ([`SaveReason::Leaving`], [`SaveReason::Quitting`]) hand a save
/// to [`save_selection_via`] now? The question [`save_row`] asks for those two reasons, asked
/// without writing: for a caller that has something to do before a write and only then (a
/// session's look at the file, `review_session::FolderSession::save`). The same guard, the same
/// entries and the same rule, each through the function `save_row` goes through.
#[cfg(test)]
pub(crate) fn final_save_owed(view: &RowView<'_>) -> bool {
    if !crate::library_open::permit_list(view.shots, crate::library_open::WriteAction::Save) { return false; }
    let row = view.row;
    let Some(dir) = row.save_target(view.own_photos()) else {
        return false;
    };
    let (photos, rotations) = view.entries();
    final_flush_owed(Path::new(dir), &row.baseline, &crate::review_peek::ReviewSnapshot { photos, rotations, attrs: row.attrs.borrow().clone() })
}

/// Why a folder's review data is being saved. One body does the saving ([`save_row`]); the reason
/// is the caller's own rule for WHETHER it writes, which is different for each of them and has to
/// stay exactly what it was:
///
/// | Reason | Writes when |
/// | --- | --- |
/// | [`SaveReason::Tick`] | the snapshot differs from the baseline, or the folder's newest save FAILED. The tick decides when to ask at all (`photo_marks::ReviewFlushClock`: the quiet point after edits, the one-second round, the backstop every 15 rounds, which asks with no edit made). |
/// | [`SaveReason::Leaving`], [`SaveReason::Quitting`] | the snapshot differs from the baseline, or the folder's newest attempt in any visit is pending or failed ([`final_flush_owed`]). |
/// | [`SaveReason::ApplyFinished`] | always: the applied turns have just left the journal, and the caller drains the writer after it. |
/// | [`SaveReason::Rescue`] | always: the tick is panicking, so nothing else will save. |
///
/// A row's `touched` note is no part of any of them: the photo a person stopped on changes the
/// attrs with no edit, and a save that was accepted and then failed on disk changes nothing in
/// memory; the backstop and the two final flushes find both, by these rules.
pub(crate) enum SaveReason<'a> {
    /// The tick's flush of the open folder, with what only the tick keeps.
    Tick(TickSave<'a>),
    /// The folder is being left: its last flush, before the landing swaps the list.
    Leaving,
    /// The app is closing.
    Quitting,
    /// Apply rotations has written a batch of files.
    ApplyFinished,
    /// The tick has panicked repeatedly.
    Rescue,
}

/// What the tick's flush alone keeps beside the save: the remembered lists a folder's values move
/// out of when its file is first created, and the warned set and the notices for a save that
/// failed and later succeeded.
pub(crate) struct TickSave<'a> {
    /// The settings' remembered lists by folder: where the person stopped, the sort, the panels.
    pub(crate) viewed_lru: &'a RefCell<Vec<(String, String)>>,
    pub(crate) sort_lru: &'a RefCell<Vec<(String, String)>>,
    pub(crate) panel_lru: &'a RefCell<Vec<(String, String)>>,
    /// The folders whose failed save has been said, by visit: "Ratings saved." answers each once.
    pub(crate) save_warned: &'a RefCell<std::collections::HashSet<(u64, String)>>,
    pub(crate) notif_pending: &'a RefCell<Vec<crate::tick::NotifEntry>>,
    pub(crate) now: Instant,
}

/// What a save reads: a folder's row, and the list on screen with its stars and marks. Only the
/// row's OWN photos of the list go into its file (`folders` says whose each photo is; today every
/// photo of the list is the open folder's).
pub(crate) struct RowView<'a> {
    pub(crate) row: &'a crate::folder_table::FolderRow,
    pub(crate) shots: &'a [Shot],
    pub(crate) folders: crate::identity::ListFolders<'a>,
    pub(crate) ratings: &'a [i32],
    pub(crate) marks: &'a [u8],
    /// The "Sync ratings to XMP" setting. Off: no sidecar is written.
    pub(crate) xmp_sync: bool,
}

impl RowView<'_> {
    /// How many photos of the list are this row's.
    fn own_photos(&self) -> usize {
        match self.folders {
            crate::identity::ListFolders::One(folder) => if folder == self.row.folder { self.shots.len() } else { 0 },
            crate::identity::ListFolders::Each(folders) => folders.iter().filter(|f| **f == self.row.folder).count(),
        }
    }

    /// THE SNAPSHOT'S ENTRIES, by file name: this row's photos of the list with their stars and
    /// marks, the entries of its files that are not in the list, and its turns. What every save
    /// writes and compares ([`save_row`]), and what a session reads as its folder's state in this
    /// window (`review_session`).
    ///
    /// N8: the entries of files that are not in the list (moved to ./Rejected etc.) are merged
    /// back in, or this rebuild from the list would drop them and an undo-move would bring the
    /// files back with their ratings gone. v0.8.0: the turns ride the same comparison and the
    /// same write, so a rotation-only edit flushes too.
    pub(crate) fn entries(&self) -> (BTreeMap<String, Sel>, BTreeMap<String, u8>) {
        let mut map = selection_map_of(self.row.folder, self.shots, &self.folders, self.ratings, self.marks);
        merge_selection_extra(&mut map, &self.row.leftovers.borrow());
        (map, self.row.turns_snapshot())
    }

    /// [`RowView::entries`] with the row's photos of the list taken from the store's kept map
    /// (`review_store::ReviewStore::marked_of`) instead of a pass over the list: the same entries, for the saves of
    /// the open folder that run while a person works ([`save_row_live`]). The entries of files that are not in the
    /// list are merged at each save, never kept: they change outside the store.
    fn entries_from(&self, store: &crate::review_store::ReviewStore) -> (BTreeMap<String, Sel>, BTreeMap<String, u8>) {
        let mut map = store.marked_of(self.row.folder, self.shots);
        merge_selection_extra(&mut map, &self.row.leftovers.borrow());
        (map, self.row.turns_snapshot())
    }

    /// Enqueue an `xmp:Rating` sidecar write for each of this row's photos whose rating moved since
    /// the row's journal last saw it ([`sync_xmp_ratings`]).
    fn sync_xmp(&self) {
        match self.folders {
            crate::identity::ListFolders::One(folder) if folder == self.row.folder => {
                sync_xmp_ratings(self.xmp_sync, self.shots, self.ratings, &self.row.xmp_journal);
            }
            // A list of several folders: this row's photos alone, with their own ratings.
            folders => {
                let own: Vec<usize> = (0..self.shots.len()).filter(|&i| folders.at(i) == Some(self.row.folder)).collect();
                let shots: Vec<Shot> = own.iter().map(|&i| self.shots[i].clone()).collect();
                let ratings: Vec<i32> = own.iter().map(|&i| self.ratings.get(i).copied().unwrap_or(0)).collect();
                sync_xmp_ratings(self.xmp_sync, &shots, &ratings, &self.row.xmp_journal);
            }
        }
    }
}

/// What [`save_row`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowSaved {
    /// The installed multi-owner Library window is read-only. No XMP or review writer ran.
    Held,
    /// None of this folder's photos is loaded (or it has no folder): nothing is ever written then.
    NothingLoaded,
    /// The caller's rule found nothing owed.
    Unchanged,
    /// The save was handed to the writer and the baseline advanced. (The file itself is written
    /// only where [`save_selection_via`] writes one: never for a folder with no review state and
    /// no file.)
    Written,
    /// It was owed and did not reach the writer (refused for an unreadable file, or failed).
    NotWritten,
}

/// THE ONE REVIEW SAVE: every save of a folder's review data goes through here, each under its
/// caller's own [`SaveReason`].
///
/// One snapshot and one write for all of them ([`save_snapshot`]): the row's own photos of the list with their stars
/// and marks, the entries of its files that are not in the list (`leftovers`), its turns, its
/// attrs; the comparison with the baseline, data against data; [`review_write_wanted`], the single choke point (its
/// refusal for a file that could not be read, and "attrs alone never create a file"); and the baseline's advance
/// on a save the writer accepted. What differs by reason is said at each step: the guard that
/// nothing is loaded, when the XMP ratings are synced, the rule for whether a write is owed, and
/// what a failure says.
///
/// TWO DOORS INTO THE ONE BODY. This one reads the row's photos off the list and hands the writer the file's text
/// ([`text_door`]): a folder being left, the quit, the rescue, the sessions. [`save_row_live`] is the open
/// folder's while a person works. `enqueue` is [`enqueue_review_data`] in the app.
pub(crate) fn save_row(reason: SaveReason<'_>, view: &RowView<'_>, enqueue: impl FnOnce(&Path, Vec<u8>) -> std::io::Result<()>) -> RowSaved {
    save_row_noted(reason, view, None, text_door(enqueue))
}

/// [`save_row`] FOR THE OPEN FOLDER WHILE A PERSON WORKS (the tick's save, a finished Apply's): the interface
/// thread neither looks at the whole list nor makes any text. The row's photos come from the store's kept map
/// ([`RowView::entries_from`]), and the writer is handed the snapshot itself and makes the file's text on its own
/// thread ([`ReviewBytes::later`]). Everything else is [`save_row`]'s: the same body, the same rule by reason, the
/// same choke point, the same ticket and record, and the same bytes on disk, because both doors' text is made by
/// the one function ([`review_file_text`]). `enqueue` is [`enqueue_review_snapshot`] in the app.
pub(crate) fn save_row_live(reason: SaveReason<'_>, view: &RowView<'_>, store: &crate::review_store::ReviewStore,
    enqueue: impl FnOnce(&Path, ReviewBytes) -> std::io::Result<()>) -> RowSaved {
    save_row_noted(reason, view, Some(store), |dir: &Path, snapshot: &Arc<crate::review_peek::ReviewSnapshot>| {
        enqueue(dir, ReviewBytes::later(snapshot.clone())).map_err(|e| ReviewSaveError::Failed(e.to_string()))
    })
}

/// The photo view's saves, both doors: the row's merge base is told which snapshot the writer accepted
/// (`review_return::PhotoReview`).
fn save_row_noted(reason: SaveReason<'_>, view: &RowView<'_>, live: Option<&crate::review_store::ReviewStore>,
    submit: impl FnOnce(&Path, &Arc<crate::review_peek::ReviewSnapshot>) -> Result<(), ReviewSaveError>) -> RowSaved {
    let dir = Path::new(&view.row.spelling);
    view.row.photo_review.borrow_mut().acknowledge_writes(dir);
    save_snapshot(reason, view, live, submit, |snapshot| {
        if let Some(writes) = review_writes(dir) {
            view.row.photo_review.borrow_mut().submitted(writes.latest, snapshot.clone());
        }
    })
}

/// THE DOOR THAT HANDS OVER TEXT: the file's text is made here, on the calling thread, and `enqueue` gets its bytes.
fn text_door(enqueue: impl FnOnce(&Path, Vec<u8>) -> std::io::Result<()>)
    -> impl FnOnce(&Path, &Arc<crate::review_peek::ReviewSnapshot>) -> Result<(), ReviewSaveError> {
    move |dir: &Path, snapshot: &Arc<crate::review_peek::ReviewSnapshot>| {
        let text = review_file_text(&snapshot.photos, &snapshot.rotations, &snapshot.attrs)?;
        enqueue(dir, text.into_bytes()).map_err(|e| ReviewSaveError::Failed(e.to_string()))
    }
}

/// Give a Library session the same owned entries that were accepted by its writer. An
/// empty folder's comparison baseline may advance without submitting any review bytes.
pub(crate) fn save_row_with_entries(
    reason: SaveReason<'_>, view: &RowView<'_>,
    enqueue: impl FnOnce(&Path, Vec<u8>) -> std::io::Result<()>,
    accepted: impl FnOnce(BTreeMap<String, Sel>, BTreeMap<String, u8>),
) -> RowSaved {
    save_snapshot(reason, view, None, text_door(enqueue), |snapshot| accepted(snapshot.photos.clone(), snapshot.rotations.clone()))
}

/// THE ONE BODY of every review save ([`save_row`], [`save_row_live`], [`save_row_with_entries`]). `live`: the
/// store whose kept map gives the row's photos; `None` reads them off the list. `submit` hands a snapshot that is
/// owed to the writer; `accepted` is told the snapshot the writer took.
fn save_snapshot(
    reason: SaveReason<'_>, view: &RowView<'_>, live: Option<&crate::review_store::ReviewStore>,
    submit: impl FnOnce(&Path, &Arc<crate::review_peek::ReviewSnapshot>) -> Result<(), ReviewSaveError>,
    accepted: impl FnOnce(&Arc<crate::review_peek::ReviewSnapshot>),
) -> RowSaved {
    if !crate::library_open::permit_list(view.shots, crate::library_open::WriteAction::Save) { return RowSaved::Held; }
    let row = view.row;
    let own = view.own_photos();
    // N1: a folder with none of its photos loaded is never serialized. Each caller's own form of
    // the guard: the tick asks about the photos alone (and treats a row with no folder below); a
    // finished Apply asks only for a folder; the others ask for both (`save_target`).
    let dir: &str = match &reason {
        SaveReason::Tick(_) => {
            if own == 0 {
                return RowSaved::NothingLoaded;
            }
            &row.spelling
        }
        SaveReason::ApplyFinished => {
            if row.spelling.is_empty() {
                return RowSaved::NothingLoaded;
            }
            &row.spelling
        }
        SaveReason::Leaving | SaveReason::Quitting | SaveReason::Rescue => match row.save_target(own) {
            Some(dir) => dir,
            None => return RowSaved::NothingLoaded,
        },
    };
    let visit = review_visit();
    if let SaveReason::Tick(tick) = &reason {
        tick.save_warned.borrow_mut().retain(|(seen_visit, _)| *seen_visit == visit);
    }
    // v0.8.69 (E/H2): the XMP ratings ride the same flush, BEFORE the snapshot, so a rating changed
    // just before a swap, a quit or a quiet point still reaches its sidecar. (A finished Apply syncs
    // after its write, below; the rescue never does.)
    if matches!(reason, SaveReason::Tick(_) | SaveReason::Leaving | SaveReason::Quitting) {
        view.sync_xmp();
    }
    // THE SNAPSHOT: the row's entries ([`RowView::entries`]: its photos of the list, the entries
    // of its files that are not in the list, its turns), then its attrs below.
    let (map, rots) = match live {
        Some(store) => view.entries_from(store),
        None => view.entries(),
    };
    if let SaveReason::Tick(tick) = &reason {
        // v0.8.49 (owner rule 3): the folder is BECOMING a json folder with THIS write (first
        // flag/reject/rotation while no file existed) → MOVE any remembered values it held in the
        // settings' lists into the live attrs BEFORE serializing, so the new file carries them and
        // the slots free up (the purge below). Never for an attrs-only state: the save's skip rule
        // ignores attrs, so this is false until real cull state exists. Only the tick's flush does
        // it, as it always has.
        let becomes_json = !row.had_file.get() && (!map.is_empty() || !rots.is_empty());
        if becomes_json && !dir.is_empty() {
            let mut fa = row.attrs.borrow_mut();
            if fa.resume_shot.is_none() {
                fa.resume_shot = lru_get(&tick.viewed_lru.borrow(), dir);
            }
            if fa.sort.is_none() {
                fa.sort = lru_get(&tick.sort_lru.borrow(), dir);
            }
            // v0.8.89: any remembered panel min-state too.
            if fa.panel_min.is_none() {
                fa.panel_min = lru_get(&tick.panel_lru.borrow(), dir).as_deref().and_then(decode_panel_min);
            }
        }
    }
    // The snapshot whole: what is compared with the baseline, handed to the writer, and kept as the next baseline
    // and as the row's merge base, the one object for all of them.
    let snapshot = Arc::new(crate::review_peek::ReviewSnapshot { photos: map, rotations: rots, attrs: row.attrs.borrow().clone() });
    let (map, rots) = (&snapshot.photos, &snapshot.rotations);
    // THE RULE AND THE WRITE, by reason.
    let mut submitted = false;
    let submit = |dir: &Path, snapshot: &Arc<crate::review_peek::ReviewSnapshot>| {
        submit(dir, snapshot)?;
        submitted = true;
        Ok(())
    };
    let written: Result<bool, ReviewSaveError> = match &reason {
        // Issue #11 batch B1: an unchanged folder whose last save is on disk is not rewritten, so a
        // window that changed nothing can't erase another window's edits. A pending or failed
        // newest attempt forces the write.
        SaveReason::Leaving | SaveReason::Quitting => final_flush(Path::new(dir), &snapshot, &row.baseline, submit),
        // Issue #11 batch B1: every review write advances the baseline, so an edit that later
        // returns the snapshot to the old baseline still reaches the final flushes.
        SaveReason::ApplyFinished | SaveReason::Rescue => write_snapshot(Path::new(dir), &snapshot, &row.baseline, submit),
        SaveReason::Tick(tick) => {
            // Is the snapshot what the baseline stands for? Data against data once a save has left its snapshot
            // there; a mark set and taken off again since then is the same data, so nothing is owed.
            let same = row.baseline.borrow().holds(&snapshot);
            // The baseline records the latest ENQUEUED snapshot, not a disk acknowledgement. The
            // writer's per-folder ticket records Pending/Saved/Failed; Failed forces a retry even if
            // the edits have not changed (the backstop reaches here with no edit). Recovery
            // feedback is said only after a real successful write, never on enqueue.
            let disk_status = review_save_status(Path::new(dir));
            let failed = review_save_needs_retry(Path::new(dir), own > 0);
            let warning_key = (visit, dir.to_owned());
            if failed {
                tick.save_warned.borrow_mut().insert(warning_key.clone());
            }
            if disk_status == Some(ReviewSaveStatus::Saved) && same && tick.save_warned.borrow_mut().remove(&warning_key) {
                tick.notif_pending.borrow_mut().push(crate::tick::NotifEntry::success(i18n::tr("Ratings saved."), tick.now));
            }
            if same && !failed {
                // A baseline that was a read's text is this snapshot: keep the snapshot, so the next save makes no text.
                if matches!(*row.baseline.borrow(), Baseline::Text(_)) {
                    *row.baseline.borrow_mut() = Baseline::Snapshot(snapshot.clone());
                }
                Ok(false)
            } else if dir.is_empty() {
                *row.baseline.borrow_mut() = Baseline::Snapshot(snapshot.clone()); // empty-state: nothing to persist, mark clean
                Ok(false)
            } else {
                let written = write_snapshot(Path::new(dir), &snapshot, &row.baseline, submit);
                match &written {
                    Ok(_) => {
                        // v0.8.49: the write above materializes the file iff any state exists (or
                        // it already did) — flip the routing flag and FREE the folder's remembered
                        // slots (its sort/resume now live in the json; owner rule 3).
                        if row.had_file.get() || !map.is_empty() || !rots.is_empty() {
                            row.had_file.set(true);
                            tick.viewed_lru.borrow_mut().retain(|(d, _)| d != dir);
                            tick.sort_lru.borrow_mut().retain(|(d, _)| d != dir);
                            tick.panel_lru.borrow_mut().retain(|(d, _)| d != dir); // v0.8.89: now a json folder
                        }
                    }
                    // R6 (1 November safety round): refused because this folder's review file
                    // couldn't be read when it opened. The landing already warned (amber), the
                    // refusal is logged once, and the changes stay in memory: nothing more here.
                    Err(ReviewSaveError::Unreadable) => {}
                    Err(e) => {
                        tick.save_warned.borrow_mut().insert(warning_key);
                        // 1.0.15 (SAVE-O2, review R2): once per failure of this folder's review file,
                        // like the writer's — quiet until a save to it succeeds (enqueue_review_data).
                        if save_failure_starts(&review_write_target(Path::new(dir))) {
                            tick.notif_pending.borrow_mut().push(crate::tick::NotifEntry::error(
                                tr_format!("⚠ Ratings not saved — {error}", error = e),
                                tick.now,
                            ));
                        }
                    }
                }
                written
            }
        }
    };
    // What a save that did not reach the writer says, by reason (the tick has said its own above).
    if let Err(e) = &written {
        match &reason {
            SaveReason::Tick(_) => {}
            SaveReason::Leaving => log_event(&format!("previous folder's ratings may be unsaved before switch: {e}")),
            SaveReason::Quitting => log_event(&format!("final ratings flush failed on shutdown: {e}")),
            SaveReason::ApplyFinished => log_event(&format!("rotation apply: JSON flush FAILED after write-back: {e}")),
            SaveReason::Rescue => log_event(&format!("rescue flush FAILED: {e}")),
        }
    }
    // v0.8.69 (E/H2): a finished Apply enqueues any pending rating deltas AFTER its journal write
    // and before the writer barrier its caller runs, so the applied photos' rating sidecars are
    // durable alongside the journal.
    if matches!(reason, SaveReason::ApplyFinished) {
        view.sync_xmp();
    }
    match written {
        Ok(true) => {
            if submitted { accepted(&snapshot); }
            RowSaved::Written
        }
        Ok(false) => RowSaved::Unchanged,
        Err(_) => RowSaved::NotWritten,
    }
}

/// The write of a snapshot that is owed, and the baseline's advance: the snapshot becomes the baseline only when
/// the choke point let it through ([`review_write_wanted`]) and the writer has accepted the save (`submit`), or
/// when there was nothing to write for it (a clean folder with no file).
fn write_snapshot(
    dir: &Path,
    snapshot: &Arc<crate::review_peek::ReviewSnapshot>,
    baseline: &RefCell<Baseline>,
    submit: impl FnOnce(&Path, &Arc<crate::review_peek::ReviewSnapshot>) -> Result<(), ReviewSaveError>,
) -> Result<bool, ReviewSaveError> {
    if review_write_wanted(dir, snapshot.photos.is_empty() && snapshot.rotations.is_empty())? {
        submit(dir, snapshot)?;
    }
    *baseline.borrow_mut() = Baseline::Snapshot(snapshot.clone());
    Ok(true)
}

/// [`save_selection`] with its enqueue named (B1: the final flush's units, through the test-only
/// [`final_review_flush`], drive the real writer loop through it): the choke point, the file's text, the enqueue. The entry count written.
pub(crate) fn save_selection_via(
    dir: &Path,
    map: &BTreeMap<String, Sel>,
    rotations: &BTreeMap<String, u8>,
    attrs: &FolderAttrs,
    enqueue: impl FnOnce(&Path, Vec<u8>) -> std::io::Result<()>,
) -> Result<usize, ReviewSaveError> {
    if !review_write_wanted(dir, map.is_empty() && rotations.is_empty())? {
        return Ok(0);
    }
    let json = review_file_text(map, rotations, attrs)?;
    // v0.8.36: enqueue onto the background writer (durable fsync OFF the UI thread — the smoothness
    // foundation). A disk/read-only/locked failure is now surfaced ASYNC by the writer (log_event +
    // events centre, after a retry) rather than returned here; `Ok(count)` means the payload is safely
    // queued (or, if the writer isn't up — early boot / a unit test — synchronously durably written).
    // v0.8.131 (F-P3 rule 6): addressed by FOLDER — the writer thread picks the file name from
    // on-disk facts at write time (see `WriteMsg::ReviewData`).
    enqueue(dir, json.into_bytes()).map_err(|e| ReviewSaveError::Failed(e.to_string()))?;
    Ok(map.len())
}

/// THE CHOKE POINT EVERY REVIEW SAVE PASSES, whichever door hands it to the writer: is a write wanted for `dir`?
/// `empty`: the snapshot holds no photo entry and no turn. `Ok(false)`: nothing is written and nothing is wrong (no
/// folder, or a clean folder that has no file). `Err`: the save is refused.
fn review_write_wanted(dir: &Path, empty: bool) -> Result<bool, ReviewSaveError> {
    if dir.as_os_str().is_empty() {
        return Ok(false);
    }
    // R6 (1 November safety round): THE choke point every review save passes (the tick's flush,
    // both final flushes, the rotation-apply flush, the rescue flush). A folder whose review file
    // couldn't be read at its open is never written: its changes stay in memory, and reopening
    // the folder reads the file again ([`note_review_load`]). Logged once; no retry, no wait.
    if let Some(first) = review_save_refused(dir) {
        if first {
            log_event(&format!(
                "review-data: changes in {} are kept in memory only — its review data couldn't be read when it was opened, so nothing is saved over it",
                dir.display()
            ));
        }
        return Err(ReviewSaveError::Unreadable);
    }
    // v0.3.61: keep folders CLEAN — never CREATE a selection JSON for a folder with no cull state
    // (no ratings/flags/rejects, no moved-out entries) AND no manual rotations (v0.8.0). If a file
    // already exists (the user previously culled/rotated, then cleared), still write the empty state.
    // v0.8.49: attrs alone NEVER create the file (owner rule 3) — this skip is deliberately blind to them.
    // v0.8.131 (F-P3 rule 6): the guard asks about the FOLDER, under either name — a legacy folder
    // whose conversion was refused already has a review file, and skipping the write because the
    // NEW name is absent would have dropped the session's edits on the floor. No conversion runs
    // here: the save path never converts (that is the read side's job, once per folder open).
    // Safety round review R1 (1 November): …nor a folder whose newest save is still queued or failed
    // ([`review_save_unsettled`]). Its unsaved bytes are what the next open reads, so clearing the last
    // mark must replace them, and the writer's queue lands this empty state after any older queued
    // write. Asked BEFORE the file: a write lands before it releases its bytes, so once none are held
    // the file is already there.
    Ok(!empty || review_save_unsettled(dir) || review_data_exists(dir))
}

/// THE ONE PLACE A REVIEW FILE'S TEXT IS MADE, for both doors (on the calling thread for [`text_door`], on the
/// writer thread for [`ReviewBytes::later`]): the bytes on disk are the same whichever made them.
pub(crate) fn review_file_text(map: &BTreeMap<String, Sel>, rotations: &BTreeMap<String, u8>, attrs: &FolderAttrs) -> Result<String, ReviewSaveError> {
    let file = SelectionFile {
        comment: sel_comment(),
        version: sel_version(),
        photos: map.clone(),
        rotations: rotations.clone(),
        sort: attrs.sort.clone(),
        resume_shot: attrs.resume_shot.clone(),
        // v0.8.89: split the in-memory (info,raw) pair back into the two optional journal booleans
        // (None → both keys skipped; owner rule 3: attrs alone never CREATE the file — the skip above).
        info_min: attrs.panel_min.map(|(i, _, _)| i),
        raw_min: attrs.panel_min.map(|(_, r, _)| r),
        // v0.8.138 (X3): …and the third element becomes its own new key.
        info_view: attrs.panel_min.map(|(_, _, v)| v),
    };
    let json = serde_json::to_string_pretty(&file).map_err(|e| ReviewSaveError::Failed(e.to_string()))?;
    note_save_work(0, json.len());
    Ok(json)
}

// A visit or Library retry spans the process-wide ledger. Isolate tests that exercise it.
#[cfg(test)]
pub(crate) static SAVE_STATE_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
#[path = "durable_writer_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "save_smoothness_tests.rs"]
mod smoothness_tests;
