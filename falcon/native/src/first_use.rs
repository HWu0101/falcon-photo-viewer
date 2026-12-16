//! WHAT IS MADE "THE FIRST TIME" IS PREPARED BEFORE ITS FIRST PICTURE (LAG4, 1 December 2026).
//!
//! Part of the lag at "opening the folder dropdown the first time" was a graphics program compiled inside the picture
//! that first needed it. Three things were made that way and are now made AHEAD, on one worker thread, once the first
//! photo is on screen (with nothing to open, once the window's first picture is):
//! - the drawing library's pipelines the interface reaches ([`keys::PIPELINES`]: FemtoVG compiled each inside the
//!   picture that first drew that kind of thing);
//! - the big panels' list fade (its shader, its pipeline and its 16 MiB texture: made at the first panel with a list);
//! - the Library's renderer (a shader and two pipelines: made in the Library's first picture).
//!
//! THE RULES IT KEEPS
//! - IT STARTS ONLY WHEN THE FIRST PHOTO IS ON SCREEN: [`after_picture`] asks, from the event loop after each picture,
//!   whether a picture has reached the screen (`presented_pictures` in the vendored renderer: a picture whose buffers
//!   were refused is not counted) AND the photo Falcon was started with is shown ([`first_photo_settled`]: no open is on
//!   its way, and the photo view shows its photo, or failed it, or shows no photo at all: the empty window, a folder with
//!   no photos, the Library). The first time both hold, the worker starts. Nothing competes with the first photo.
//! - IT YIELDS: the thread runs below normal priority (`prep_priority`, like every "work done ahead"), does one object
//!   at a time, and before each waits until no input has arrived for [`QUIET`] (an object already being made is made
//!   to its end).
//! - NOTHING IS MADE TWICE: what is not ready is made in place, once, exactly as before (the pipeline by the draw that
//!   needs it, `femtovg`'s `warm.rs`; the fade by `Backdrop::set_fades`; the renderer by the Library's first draw). That
//!   first use CLAIMS the thing ([`take_fade`], [`take_roll`]): the worker then does not make it, and a copy the worker
//!   was already making is dropped at once, never kept.
//! - NOTHING IS KEPT THAT WAS NOT KEPT BEFORE, except the Library's renderer between two visits (a shader, two
//!   pipelines and its small buffers: its picture-sized texture is let go, [`keep_roll`]) and the list fade's texture
//!   from the start rather than from the first panel with a list (16 MiB, glass on only).
//!
//! WHERE THE PREPARED OBJECTS WAIT: in the [`Ahead`] the window's thread was given by [`install`], for as long as its
//! guard lives (`main` holds it across the event loop; a row holds its own). Where none is installed (every other
//! test) nothing is made ahead and nothing is kept: each thing is made at its first use and dropped with its owner, as
//! before. The thread-local holds only the handle, and NEVER DROPS GRAPHICS OBJECTS IN THE THREAD'S TEARDOWN
//! ([`Home`]'s drop): Windows runs a thread's teardown under its loader lock, and a graphics device's last reference
//! dropped there waits for driver threads that need the same lock (a row that left a renderer in a plain thread-local
//! stood still for ever at its end, 1 December 2026).
//!
//! THE LIBRARY'S PAGE ARRAY IS NOT MADE HERE (the main session's answer A, 1 December 2026, given on the figures of
//! the block made alone: about 2 ms on Vulkan and 4 ms on DirectX 12 once per run): it is made by the picture that first
//! needs it, as before. In the real view it costs EACH visit's first picture about 1 ms (Vulkan) or 5 to 6 ms (DirectX
//! 12) at 4K with the smallest tiles (test-build figures). Made ahead it would hold up to 240 MiB of graphics memory in a
//! run that never opens the Library, kept between visits it would hold them for the rest of the run, and made on a
//! worker it would arrive a picture late (the thumbnails Falcon already holds would miss the Library's first picture).
//! It is counted and timed ([`note_page_array`]).
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use falcon_gpu::list_fade::ListFade;
use falcon_gpu::roll::RollRenderer;
use slint::wgpu_29::wgpu;

#[path = "first_use/keys.rs"]
pub(crate) mod keys;
#[cfg(test)]
#[path = "first_use/tests.rs"]
mod tests;

/// The worker goes on only when no input has arrived for this long.
const QUIET: Duration = Duration::from_millis(100);
/// How often it looks again while it waits.
const LOOK: Duration = Duration::from_millis(10);

/// The big panels' list fade, made ahead: the pass with its pipeline for the fade texture, and that texture.
pub(crate) struct Fade {
    pub(crate) pass: ListFade,
    pub(crate) texture: wgpu::Texture,
}

/// The list fade's texture (`Backdrop::set_fades` shows it in the window): `width` x `height` RGBA.
pub(crate) fn fade_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("falcon-list-fade-texture"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        // COPY_SRC only so a test can read it back.
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// The list fade whole: what `Backdrop::set_fades` made at the first panel with a list, with its pipeline too (which
/// the first fade's pass made).
pub(crate) fn make_fade(device: &wgpu::Device, width: u32, height: u32) -> Fade {
    let texture = fade_texture(device, width, height);
    let mut pass = ListFade::new(device);
    pass.prepare(texture.format());
    Fade { pass, texture }
}

/// What was made ahead and waits to be used, and what the worker waits on.
#[derive(Default)]
pub(crate) struct Ahead {
    roll: Mutex<Option<(wgpu::Device, RollRenderer)>>,
    fade: Mutex<Option<(wgpu::Device, Fade)>>,
    /// Milliseconds from [`epoch`] to the last input, plus one (0: none yet).
    input: AtomicU64,
    /// The worker has ended (or was never needed again).
    done: AtomicBool,
    /// The worker was started (once).
    started: AtomicBool,
    /// [`after_picture`]'s check is waiting in the event loop (one at a time).
    checking: AtomicBool,
    /// The person's own first use took or made the list fade / the Library's renderer: the worker makes none, and drops
    /// one it was making. Set under the thing's lock.
    fade_claimed: AtomicBool,
    roll_claimed: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn epoch() -> Instant {
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// The thread's handle on its [`Ahead`]. Its drop runs in the thread's teardown, where no graphics object may be
/// dropped (the module's top): what is still held then is forgotten (the process is ending, or the guard of
/// [`install`] was leaked).
struct Home(std::cell::RefCell<Option<Arc<Ahead>>>);
impl Drop for Home {
    fn drop(&mut self) {
        if let Some(ahead) = self.0.get_mut().take() {
            std::mem::forget(ahead);
        }
    }
}
thread_local! {
    static HOME: Home = const { Home(std::cell::RefCell::new(None)) };
}

/// While it lives, the calling thread (the window's) has an [`Ahead`]: things can be made ahead for it and kept between
/// uses. Dropped on the same thread, in ordinary code: what still waits is dropped there.
pub(crate) struct Installed(std::marker::PhantomData<*const ()>);
#[cfg(test)]
impl Installed {
    /// What waits (a row prepares into it the way the worker does).
    pub(crate) fn ahead(&self) -> Arc<Ahead> {
        with_ahead(Arc::clone).expect("installed on this thread")
    }
}
impl Drop for Installed {
    fn drop(&mut self) {
        let _ = HOME.try_with(|h| h.0.borrow_mut().take());
    }
}
pub(crate) fn install() -> Installed {
    HOME.with(|h| *h.0.borrow_mut() = Some(Arc::new(Ahead::default())));
    Installed(std::marker::PhantomData)
}

/// Runs `f` on this thread's [`Ahead`], if it has one.
fn with_ahead<R>(f: impl FnOnce(&Arc<Ahead>) -> R) -> Option<R> {
    HOME.try_with(|h| h.0.borrow().as_ref().map(f)).ok().flatten()
}

// What was made INSIDE a picture because it was not ready (the person was faster than the worker, or the look or the
// device gave the worker nothing to prepare for): one counter each with one accessor, for the first-use rows and for
// the lag round's recorder (which is not in this tree: the app itself reads none of them, hence the `allow`s).
static ROLL_IN_PICTURE: AtomicU64 = AtomicU64::new(0);
static FADE_IN_PICTURE: AtomicU64 = AtomicU64::new(0);
static PAGES_IN_PICTURE: AtomicU64 = AtomicU64::new(0);
static PAGES_NANOS: AtomicU64 = AtomicU64::new(0);

/// List fades made at a panel's first picture with a list (not ready ahead), since the process started.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn list_fades_made_in_a_picture() -> u64 {
    FADE_IN_PICTURE.load(Ordering::Relaxed)
}
/// The Library's picture made a page array in `took` (`Picture::draw_rims`).
pub(crate) fn note_page_array(took: Duration) {
    PAGES_IN_PICTURE.fetch_add(1, Ordering::Relaxed);
    PAGES_NANOS.fetch_add(took.as_nanos() as u64, Ordering::Relaxed);
}

/// An input event arrived (the window's event filter): the worker waits [`QUIET`] from now.
pub(crate) fn note_input() {
    with_ahead(|a| {
        if !a.done.load(Ordering::Relaxed) {
            a.input.store(epoch().elapsed().as_millis() as u64 + 1, Ordering::Relaxed);
        }
    });
}

/// The Library's renderer for `device`: the one made ahead or left by the last visit, else made here (counted). Claims
/// it: the worker makes none after this.
pub(crate) fn take_roll(device: &wgpu::Device) -> RollRenderer {
    let kept = with_ahead(|a| {
        let mut slot = lock(&a.roll);
        a.roll_claimed.store(true, Ordering::Relaxed);
        slot.take()
    })
    .flatten();
    match kept {
        Some((d, renderer)) if d == *device => renderer,
        _ => {
            ROLL_IN_PICTURE.fetch_add(1, Ordering::Relaxed);
            RollRenderer::new(device)
        }
    }
}

/// A Library session ended: its renderer waits for the next one, without its picture-sized texture (nothing bigger is
/// kept between visits than before). On a thread with no [`Ahead`] it is dropped here, as before.
pub(crate) fn keep_roll(mut renderer: RollRenderer) {
    renderer.rest();
    with_ahead(move |a| *lock(&a.roll) = Some((renderer.device().clone(), renderer)));
}

/// The list fade for `device`: the one made ahead, else made here (counted). Claims it: the worker makes none after
/// this.
pub(crate) fn take_fade(device: &wgpu::Device, width: u32, height: u32) -> Fade {
    let kept = with_ahead(|a| {
        let mut slot = lock(&a.fade);
        a.fade_claimed.store(true, Ordering::Relaxed);
        slot.take()
    })
    .flatten();
    match kept {
        Some((d, fade)) if d == *device && (fade.texture.width(), fade.texture.height()) == (width, height) => fade,
        _ => {
            FADE_IN_PICTURE.fetch_add(1, Ordering::Relaxed);
            make_fade(device, width, height)
        }
    }
}

/// What the worker is given to prepare.
pub(crate) struct Work {
    pub(crate) pipelines: Option<i_slint_renderer_femtovg::femtovg::renderer::WarmJob>,
    pub(crate) device: wgpu::Device,
    /// The list fade's texture size, with glass on (None: the look draws no list fade).
    pub(crate) fade: Option<(u32, u32)>,
}

/// What the worker did with one of the two objects, for the log.
enum Outcome {
    Made(Duration),
    /// The person's first use came first: not made.
    Claimed,
    /// The person's first use came while the worker made it: made, and dropped at once.
    Dropped(Duration),
}
impl Outcome {
    fn said(&self) -> String {
        match self {
            Outcome::Made(d) => format!("{:.1} ms", d.as_secs_f64() * 1e3),
            Outcome::Claimed => "not made (its first use came first)".to_owned(),
            Outcome::Dropped(d) => format!("made in {:.1} ms and dropped (its first use came first)", d.as_secs_f64() * 1e3),
        }
    }
    fn took(&self) -> Duration {
        match self {
            Outcome::Made(d) | Outcome::Dropped(d) => *d,
            Outcome::Claimed => Duration::ZERO,
        }
    }
}

/// Makes one object unless `claimed`, and keeps it in `slot` unless it was claimed meanwhile (then it is dropped here,
/// at once). The claim is read under the slot's lock, where `take_*` sets it.
fn make_unless_claimed<T>(slot: &Mutex<Option<(wgpu::Device, T)>>, claimed: &AtomicBool, device: &wgpu::Device, make: impl FnOnce() -> T) -> Outcome {
    if claimed.load(Ordering::Relaxed) {
        return Outcome::Claimed;
    }
    let t = Instant::now();
    let made = make();
    let took = t.elapsed();
    let mut slot = lock(slot);
    if claimed.load(Ordering::Relaxed) || slot.is_some() {
        drop(slot);
        drop(made);
        return Outcome::Dropped(took);
    }
    *slot = Some((device.clone(), made));
    Outcome::Made(took)
}

impl Ahead {
    /// Waits while input arrived less than [`QUIET`] ago.
    fn wait_quiet(&self) {
        loop {
            let input = self.input.load(Ordering::Relaxed);
            if input == 0 || epoch().elapsed().as_millis() as u64 + 1 >= input + QUIET.as_millis() as u64 {
                return;
            }
            std::thread::sleep(LOOK);
        }
    }

    /// The whole of the work, on the calling thread; `wait` runs before each object. What it made, for the log.
    pub(crate) fn prepare(&self, mut work: Work, wait: impl Fn(&Ahead)) -> String {
        let started = Instant::now();
        let mut pipelines = 0;
        if let Some(job) = work.pipelines.as_mut() {
            loop {
                wait(self);
                if !job.step() {
                    break;
                }
                pipelines += 1;
            }
        }
        drop(work.pipelines.take());
        let after_pipelines = started.elapsed();
        let device = &work.device;
        let fade = work.fade.map(|(w, h)| {
            wait(self);
            make_unless_claimed(&self.fade, &self.fade_claimed, device, || make_fade(device, w, h))
        });
        wait(self);
        let roll = make_unless_claimed(&self.roll, &self.roll_claimed, device, || RollRenderer::new(device));
        self.done.store(true, Ordering::Release);
        format!(
            "boot: first-use work prepared: {pipelines} drawing pipelines, the list fade {}, the Library's renderer {}; compiling took {:.1} ms of {:.1} ms on the worker",
            fade.as_ref().map_or("not needed".to_owned(), Outcome::said),
            roll.said(),
            (after_pipelines + fade.as_ref().map_or(Duration::ZERO, Outcome::took) + roll.took()).as_secs_f64() * 1e3,
            started.elapsed().as_secs_f64() * 1e3,
        )
    }
}

#[cfg(test)]
impl Ahead {
    /// A Library renderer waits (made ahead, or left by a session).
    pub(crate) fn has_roll(&self) -> bool {
        lock(&self.roll).is_some()
    }
    /// The list fade made ahead waits: its texture.
    pub(crate) fn fade_texture(&self) -> Option<wgpu::Texture> {
        lock(&self.fade).as_ref().map(|(_, f)| f.texture.clone())
    }
    /// The worker was started.
    pub(crate) fn started(&self) -> bool {
        self.started.load(Ordering::Relaxed)
    }
    /// The worker has ended.
    pub(crate) fn done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }
}

/// The first photo is on screen, or there is none to wait for: no open is on its way (`open_in_flight`: a launch
/// target being resolved, or a folder being read), and the photo view shows its photo, or failed it, or shows no photo
/// (the empty window, a folder with no photos), or the Library is shown instead.
pub(crate) fn first_photo_settled(app: &crate::MainWindow, open_in_flight: bool) -> bool {
    !open_in_flight && (app.get_photo_ready() || app.get_cur_failed() || app.get_empty_state() || !app.get_photo_view_shown())
}

/// After every picture of the window until the worker has started (then one thread-local read): asks, from the event
/// loop (after this picture's present has returned), whether the work may start: `ready` says a picture has reached
/// the screen and [`first_photo_settled`]. The first time it says yes, the worker starts; until then each picture asks
/// again (one check waits at a time).
pub(crate) fn after_picture(app: &slint::Weak<crate::MainWindow>, device: &wgpu::Device, ready: &std::rc::Rc<dyn Fn(&crate::MainWindow) -> bool>) {
    let Some(ahead) = with_ahead(|a| (!a.started.load(Ordering::Relaxed) && !a.checking.swap(true, Ordering::Relaxed)).then(|| a.clone())).flatten() else { return };
    let (app, device, ready) = (app.clone(), device.clone(), ready.clone());
    slint::Timer::single_shot(Duration::ZERO, move || {
        use slint::ComponentHandle;
        ahead.checking.store(false, Ordering::Relaxed);
        let Some(app) = app.upgrade() else { return };
        if ahead.started.load(Ordering::Relaxed) || !ready(&app) {
            return;
        }
        ahead.started.store(true, Ordering::Relaxed);
        let work = Work {
            pipelines: i_slint_renderer_femtovg::backdrop::warm_pipelines(app.window(), &keys::PIPELINES),
            device,
            fade: app.get_glass_on().then_some(crate::glass_backdrop::FADE_TEXTURE),
        };
        let spawned = std::thread::Builder::new().name("falcon-first-use".into()).spawn(move || {
            crate::prep_priority::lower_current_thread();
            let line = ahead.prepare(work, Ahead::wait_quiet);
            crate::support::log_event(&line);
        });
        if let Err(e) = spawned {
            crate::support::log_event(&format!("boot: the first-use worker could not start ({e}): each thing is made at its first use, as before"));
        }
    });
}
