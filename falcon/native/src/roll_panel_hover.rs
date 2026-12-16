//! A single pointer-rest request. Its retained first image and its final Fast image
//! have separate completion channels, so inflation can never downgrade a finished image.
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

pub(crate) fn hover_frame(
    shot: &Shot,
    px: [u32; 2],
    output: Gamut,
    auto: bool,
    turns: u8,
) -> Result<Frame, String> {
    let path = roll_thumbs::picture_path(shot).ok_or("no picture")?;
    if falcon_decode::file_is_cloud_placeholder(path) {
        return Err("picture is online-only".into());
    }
    let side = px[0].max(px[1]);
    let mut frame =
        falcon_decode::browse_frame_or_superseded(shot, side, true, falcon_decode::Lane::Fast)
            .map_err(|_| "preview could not be read")?
            .ok_or("preview was cancelled")?;
    let gamut = falcon_decode::try_frame_source_gamut(shot, frame.source).map_err(|_| "preview could not be read")?;
    falcon_color::transform_rgba(&mut frame.rgba, gamut, output);
    let base =
        crate::support::note_orientation(falcon_decode::roll_thumb::local_base_orientation(shot));
    let applied = crate::support::compose_turns(auto, base, turns);
    if applied != 0 {
        (frame.rgba, frame.w, frame.h) =
            falcon_decode::rotate_rgba(&frame.rgba, frame.w, frame.h, applied);
    }
    Ok(Frame {
        rgba: frame.rgba,
        w: frame.w,
        h: frame.h,
        gamut: output,
    })
}

/// The opening callback can run while the outer roll is mutably borrowed by its input
/// handler. This window-local handle owns neither the roll nor its photo-opening session.
#[derive(Default)]
pub(crate) struct OpenHover {
    current: RefCell<Weak<RefCell<Hover>>>,
    blocked: Cell<bool>,
}
impl OpenHover {
    pub(crate) fn wire(
        self: &Rc<Self>,
        open: &mut crate::library_open::OpenSession,
        scan: Rc<dyn Fn()>,
    ) {
        let boundary = self.clone();
        open.before_open(Rc::new(move || {
            boundary.blocked.set(true);
            if let Some(hover) = boundary.current.take().upgrade() {
                hover.borrow_mut().clear();
            }
            scan();
        }));
    }
    pub(crate) fn reset(&self) {
        self.blocked.set(false);
    }
}

struct Current {
    request: Request,
    image: PanelImage,
    loading: bool,
}

pub(super) struct Hover {
    reads: ReadScheduler<Request, Option<Buffer>>,
    full: mpsc::Receiver<Done<Request, Option<Buffer>>>,
    restore: RestoreLane,
    first: mpsc::Receiver<Done<Request, Option<Buffer>>>,
    current: Option<Current>,
}
impl Hover {
    pub(super) fn new(drive: DriveScheduler, gate: Gate, wake: ReadWake, read: Reader) -> Self {
        let (tx, full) = mpsc::channel();
        let mut reads = ReadScheduler::on(
            drive,
            move |r: &Request| {
                if !r.active.load(Ordering::Acquire) {
                    return None;
                }
                // The same per-thread cancellation watch as the photo view's Fast decode.
                // Windows hardware HEIC can abandon the next grid segment when the pointer leaves.
                let active = r.active.clone();
                let _watch = crate::hwheic::watch_supersession(Box::new(move || {
                    !active.load(Ordering::Acquire)
                }));
                let frame = read(
                    &r.shot,
                    r.px,
                    r.output,
                    r.key.auto_orient(),
                    r.key.change.turns as u8,
                )
                .ok()?;
                r.active
                    .load(Ordering::Acquire)
                    .then(|| Buffer::clone_from_slice(&frame.rgba, frame.w, frame.h))
            },
            move |p| gate(p),
            tx,
        );
        reads.wake_with(wake.clone());
        let (tx, first) = mpsc::channel();
        Self {
            reads,
            full,
            restore: RestoreLane {
                jobs: Default::default(),
                tx,
                wake,
            },
            first,
            current: None,
        }
    }

    fn clear(&mut self) {
        if let Some(old) = self.current.take() {
            old.request.active.store(false, Ordering::Release);
            self.reads.cancel();
            self.restore.drop_inactive();
        }
    }

    fn drain(&mut self) {
        while let Ok(result) = self.full.try_recv() {
            let Some(current) = self.current.as_mut().filter(|c| c.request == result.key) else {
                continue;
            };
            current.loading = false;
            match result.outcome {
                Outcome::Read(Some(buffer)) => {
                    current.request.active.store(false, Ordering::Release);
                    current.image = PanelImage::Ready(slint::Image::from_rgba8(buffer));
                }
                Outcome::Unavailable => {
                    current.request.active.store(false, Ordering::Release);
                    current.image = PanelImage::CloudOnly;
                }
                Outcome::Read(None) | Outcome::Panicked => {
                    // The photo view keeps its thumbnail if the larger read failed.
                    if !matches!(current.image, PanelImage::Ready(_)) {
                        current.image = PanelImage::Failed;
                    }
                }
            }
        }
        while let Ok(result) = self.first.try_recv() {
            if let Some(current) = self
                .current
                .as_mut()
                .filter(|c| c.request == result.key && c.request.active.load(Ordering::Acquire))
            {
                if let Outcome::Read(Some(buffer)) = result.outcome {
                    current.image = PanelImage::Ready(slint::Image::from_rgba8(buffer));
                }
            }
        }
    }
}
impl Drop for Hover {
    fn drop(&mut self) {
        self.clear();
    }
}

impl PanelPictures {
    pub(crate) fn hover_in_view(
        &mut self,
        boundary: &OpenHover,
        shown: &Arc<RollSnapshot>,
        row: Option<&ReviewRow>,
        px: [u32; 2],
        colour: (Gamut, u64),
        changes: &kept::Changes,
    ) -> PanelImage {
        if row.is_none() {
            boundary.reset();
        }
        if boundary.blocked.get() {
            return PanelImage::Pending;
        }
        let image = self.hover(shown, row, px, colour, changes);
        if let Some(hover) = &self.hover {
            let mut current = boundary.current.borrow_mut();
            if current.as_ptr() != Rc::as_ptr(hover) {
                *current = Rc::downgrade(hover);
            }
        }
        image
    }

    #[cfg(test)]
    pub(crate) fn with_hover_reader(&mut self, read: Reader) {
        self.hover = Some(Rc::new(RefCell::new(Hover::new(
            self.reads.drive(),
            self.gate.clone(),
            self.restore.wake.clone(),
            read,
        ))));
    }

    pub(crate) fn hover_loading(&self) -> bool {
        self.hover
            .as_ref()
            .is_some_and(|h| h.borrow().current.as_ref().is_some_and(|c| c.loading))
    }

    /// The interface supplies Some only after its own rest delay, and None on leave.
    /// Only the current hover holds a full preview. The tile window keeps its own jobs.
    pub(crate) fn hover(
        &mut self,
        shown: &Arc<RollSnapshot>,
        row: Option<&ReviewRow>,
        px: [u32; 2],
        colour: (Gamut, u64),
        changes: &kept::Changes,
    ) -> PanelImage {
        let Some((photo, turns)) = row
            .filter(|_| !px.contains(&0))
            .and_then(|r| r.picture_target(shown))
        else {
            if let Some(hover) = &self.hover {
                let mut hover = hover.borrow_mut();
                hover.clear();
                hover.drain();
            }
            return PanelImage::Pending;
        };
        let hover = self.hover.get_or_insert_with(|| {
            Rc::new(RefCell::new(Hover::new(
                self.reads.drive(),
                self.gate.clone(),
                self.restore.wake.clone(),
                Arc::new(hover_frame),
            )))
        });
        let mut hover = hover.borrow_mut();
        let key = presentation(shown, photo, turns, px, colour, changes);
        if !hover
            .current
            .as_ref()
            .is_some_and(|c| c.request.key == key && c.request.px == px)
        {
            hover.clear();
            self.ticket += 1;
            let request = Request::new(self.ticket, key, photo, px, colour.0);
            let mut loading = false;
            let image = if photo.node().record.picture_cloud(key.photo.row as usize) {
                PanelImage::CloudOnly
            } else if let Some(path) = roll_thumbs::picture_path(&request.shot) {
                let fallback = self.kept.lock().unwrap().largest(key);
                hover.reads.submit(
                    request.clone(),
                    ReadClass::Hover,
                    key.photo.folder,
                    key.photo.row,
                    vec![path.to_owned()],
                );
                loading = true;
                fallback.map_or(PanelImage::Pending, |image| {
                    hover.restore.image(&request, image)
                })
            } else {
                PanelImage::Failed
            };
            hover.current = Some(Current {
                request,
                image,
                loading,
            });
        }
        hover.drain();
        hover.current.as_ref().unwrap().image.clone()
    }
}
