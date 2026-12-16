//! THE ONE TEST RIG: the real `MainWindow` under Slint's testing backend (no window on screen, no GPU, no event
//! loop), and what a test does to it: boot it, flush what is pending, find an element, and press, move, scroll or
//! type on it. Every test file that needs the window takes it from here:
//! `use crate::test_rig::{boot, flush, hover, rect, E, R};`. A test file never calls
//! `i_slint_backend_testing::init_no_event_loop` or `MainWindow::new` itself, and never copies one of these bodies.
//!
//! THE INTERFACE
//!
//! ```text
//! Booting (each returns the window; the backend is started once per test thread, the language is English):
//! - `backend()`                only starts the testing backend (a row that makes another component, or none).
//! - `bare()`                   the window as `MainWindow::new()` gives it, with the dialog stack wired and the glass
//!                              registry's lists made as the app does them (`dialog_stack::wire`, `glass_registry::init`),
//!                              and the confirm dialog's markup wired to a state of its own (`confirm_dialog::wire_markup`:
//!                              a panel's Copy, Move rejected or Discard rotations opens its kind, and a press, Escape or
//!                              Enter answers it, as in the app), and the photo menus' door and rows wired
//!                              (`photo_menu::wire`: a row's click and `menu-action` act in Rust): no size, no
//!                              language chosen. For rows that only read and
//!                              write the window's properties and callbacks.
//! - `window(w, h)`             `bare` + English + that size in app px, as the app starts it (motion ON).
//! - `boot_moving(w, h)`        `window` + the check that element debug info is compiled in. For rows that step
//!                              animations with `mock_elapsed_time`.
//! - `boot(w, h)`               `boot_moving` + motion off, so every fade lands at once. THE USUAL ONE.
//! - `boot_folder(w, h)`        `boot` + a folder of 40 photos on screen (no welcome page).
//! - `boot_title_row(w, h)`     `boot_folder` + every member of the title bar's row mounted (the count chips,
//!                              the position, the path pill).
//! - `boot_photo(w, h)`         `boot` + a folder of 60 photos and a photo shown (the filmstrip and the grid have rows).
//! - `boot_photo_scaled(w, h, scale)`  `boot_photo` at a display scale (the window's and the theme's).
//! - `boot_big_glass(w, h)`     `boot_folder` + the big panels' glass wired as the app wires it.
//! - `boot_drawn(w, h)`         `boot` on a window the app's renderer draws offscreen (`Drawn`, a graphics device
//!                              needed): `drawn.draw()` is one picture through the renderer's draw entry, with the
//!                              app's hook at its start and Slint's pre-draw work, as the app's window draws it.
//!                              `drawn.readable()` first: each picture is a frame the glass's backdrop can read, as
//!                              the app's window frame is with the new glass (for the soft edge's own condition).
//!
//! State a row adds after booting (plain setters on the window; these two are shared):
//! - `folder(app, n)`, `title_row(app)`.
//!
//! The confirm dialog (it draws only the spec its door publishes, so a row opens it as the app does):
//! - `confirm_state()`          the state of the confirm dialog of the window this thread booted last: a row tells it
//!                              its facts through the app's own commands (`confirm_state().tell_delete(..)`, ...), and
//!                              reads what it was told (`confirm_state().told()`).
//! - `ask_confirm(app, kind)`   opens it through its door (`confirm_dialog::ask`), after the row has written the facts.
//! - `confirm_step(app)`        its live step (`confirm_dialog::step`, what the app's tick runs): for a row that changes a
//!                              fact with the dialog open. A close is `app.set_confirm_kind(0)`, as in the app.
//!
//! Letting pending work happen:
//! - `flush()`                  runs the `changed` handlers that are due.
//! - `flush_tree()`             `flush`, then makes every lazily made `if`/`for` of this thread's last booted window
//!                              exist, then `flush` again (for rows whose handlers sit inside such elements).
//! - `frame(app)`               what Slint does at the start of a frame: instantiate every `if` and `for`.
//!
//! The pointer and the keyboard (window app px; each flushes after):
//! - `mouse(app, event)`        any `i_slint_core` mouse event.
//! - `hover(app, x, y)`, `press(app, x, y)`, `release(app, x, y)` (left button),
//!   `click(app, x, y)` (left press + release, no move first), `click_button(app, x, y, button)`,
//!   `point_click(app, x, y)` (move there, then click: what a hand does; hover-only elements are mounted first).
//! - `wheel(app, x, y, dy)`     one wheel event of `dy` px.
//! - `key(app, text)`           one key pressed and released (a `slint::platform::Key` or a string).
//!
//! Finding and measuring (`E` is Slint's `ElementHandle`; `R` is (x, y, width, height) in the window):
//! - `rect(&e)`, `rect_of(app, id)` (None when not mounted; at most one may match), `by_id(app, id)` (panics when
//!   not mounted), `all(app, type_name)`, `count(app, id)`, `mid(r)`.
//! - `find(app, id)`            every element an id names, where the id may name a part of a named instance
//!                              (`"MainWindow::sortmenu / MenuPanel::panel"`).
//! - `even(len, scale)`, `whole(v, scale)`: the app's whole-real-pixel arithmetic, for layout rows.
//! ```
//!
//! ADDING TO IT: a helper that two test files need goes here, once, and both use it. A new starting state is a new
//! named constructor built on `boot`. A helper only one file needs stays in that file, built on these.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(crate) use i_slint_backend_testing::ElementHandle as E;
use i_slint_core::input::MouseEvent;
use i_slint_core::items::PointerEventButton;
use i_slint_core::lengths::LogicalPoint;
use slint::wgpu_29::wgpu;
use slint::ComponentHandle;

use crate::ui;

/// (x, y, width, height) in the window, app px.
pub(crate) type R = (f32, f32, f32, f32);

thread_local! {
    /// Slint's testing backend is per thread; the test harness gives every test its own.
    static BACKEND: Cell<bool> = const { Cell::new(false) };
    /// The window this thread booted last (what `flush_tree` walks).
    static ROOT: RefCell<Option<slint::Weak<ui::MainWindow>>> = const { RefCell::new(None) };
    /// That window's confirm dialog state (`confirm_dialog::wire_markup` holds it too): `confirm_state`.
    static CONFIRM: RefCell<Option<Rc<crate::confirm_dialog::State>>> = const { RefCell::new(None) };
}

pub(crate) fn backend() {
    BACKEND.with(|done| {
        if !done.replace(true) {
            i_slint_backend_testing::init_no_event_loop();
            // Each thread's testing backend has a font collection of its own: registered on every thread.
            static FACES: std::sync::OnceLock<Vec<slint::fontique_010::fontique::Blob<u8>>> = std::sync::OnceLock::new();
            let faces = FACES.get_or_init(|| {
                [
                    &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..],
                    &include_bytes!("../assets/fonts/Inter-Medium.ttf")[..],
                    &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..],
                    &include_bytes!("../assets/fonts/Inter-Bold.ttf")[..],
                ]
                .into_iter()
                .map(|face| slint::fontique_010::fontique::Blob::new(std::sync::Arc::new(face.to_vec())))
                .collect()
            });
            let mut fonts = slint::fontique_010::shared_collection();
            for face in faces {
                let _ = fonts.register_fonts(face.clone(), None);
            }
        }
    });
}

#[test]
fn the_testing_backend_knows_the_apps_inter_family() {
    backend();
    assert!(
        slint::fontique_010::shared_collection().family_id("Inter").is_some(),
        "the test window's font collection could not resolve bundled Inter"
    );
}

pub(crate) fn bare() -> ui::MainWindow {
    backend();
    wired(ui::MainWindow::new().expect("MainWindow under the testing backend"))
}

/// What `bare` adds to a window just made.
fn wired(app: ui::MainWindow) -> ui::MainWindow {
    crate::dialog_stack::wire(&app);
    let confirm = crate::confirm_dialog::State::new();
    crate::confirm_dialog::wire_markup(&app, confirm.clone());
    crate::glass_registry::init(&app);
    crate::photo_menu::wire(&app);
    ROOT.with(|r| *r.borrow_mut() = Some(app.as_weak()));
    CONFIRM.with(|c| *c.borrow_mut() = Some(confirm));
    app
}

pub(crate) fn window(w: f32, h: f32) -> ui::MainWindow {
    sized(bare(), w, h)
}

/// What `window` adds to `bare`.
fn sized(app: ui::MainWindow, w: f32, h: f32) -> ui::MainWindow {
    // The first window on a thread lets Slint guess a bundled language from the machine's locale; the rows measure
    // English (no-op in a build without bundled languages).
    let _ = slint::select_bundled_translation("en");
    app.window().set_size(slint::LogicalSize::new(w, h));
    app
}

/// Without element debug info every `E` lookup finds nothing and every row fails with a misleading count: say the
/// real reason instead. It is compiled in for debug builds (`build.rs`), which is how the tests run.
pub(crate) fn require_debug_info(app: &ui::MainWindow) {
    assert!(
        E::find_by_element_id(app, "MainWindow::stage").count() > 0,
        "the test rig: the window reports no elements. Slint's element debug info is not compiled into this binary \
         (a build flag, not a fault of the interface): run the tests in a debug build"
    );
}

pub(crate) fn boot_moving(w: f32, h: f32) -> ui::MainWindow {
    let app = window(w, h);
    require_debug_info(&app);
    app
}

pub(crate) fn boot(w: f32, h: f32) -> ui::MainWindow {
    let app = boot_moving(w, h);
    app.set_motion_ui(false);
    app
}

/// A WINDOW THE APP'S RENDERER DRAWS: the vendored FemtoVG renderer on this machine's graphics device, offscreen (no
/// window on screen), while the testing backend stays the thread's platform (its clock, its element finder). A picture
/// ([`Drawn::draw`]) goes through the renderer's own draw entry, as every picture of the app's window does: the app's
/// hook at the start of a draw (`i_slint_renderer_femtovg::before_draw`), then Slint's pre-draw work (every `if` and
/// `for` made, the `changed` handlers run) and the drawing. For rows about what a picture shows when work runs at its
/// start; a row about the window's state alone takes [`boot`].
pub(crate) struct Drawn {
    window: slint::Window,
    renderer: slint::platform::femtovg_renderer::FemtoVGWGPURenderer,
    size: Cell<slint::PhysicalSize>,
    device: wgpu::Device,
    target: RefCell<Option<wgpu::Texture>>,
    /// [`Drawn::readable`] was asked: each picture's target can be copied and is reported as readable.
    readable: Cell<bool>,
}

impl slint::platform::WindowAdapter for Drawn {
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }
    fn size(&self) -> slint::PhysicalSize {
        self.size.get()
    }
    fn set_size(&self, size: slint::WindowSize) {
        let scale = self.window.scale_factor();
        self.size.set(size.to_physical(scale));
        self.window.dispatch_event(slint::platform::WindowEvent::Resized { size: size.to_logical(scale) });
    }
}

impl Drawn {
    fn new() -> Rc<Self> {
        backend();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let gpu = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("a row drawn by the app's renderer needs a graphics adapter");
        let (device, queue) = pollster::block_on(gpu.request_device(&wgpu::DeviceDescriptor {
            required_limits: falcon_gpu::app_device_limits(&gpu.limits()),
            ..Default::default()
        }))
        .expect("a graphics device");
        let renderer = slint::platform::femtovg_renderer::FemtoVGWGPURenderer::new(instance, device.clone(), queue)
            .expect("the app's renderer");
        Rc::new_cyclic(|weak: &std::rc::Weak<Drawn>| {
            let adapter: std::rc::Weak<dyn slint::platform::WindowAdapter> = weak.clone();
            Drawn {
                window: slint::Window::new(adapter),
                renderer,
                size: Cell::new(slint::PhysicalSize::new(800, 600)),
                device,
                target: RefCell::default(),
                readable: Cell::new(false),
            }
        })
    }

    /// From now on a picture is the frame the glass's real backdrop can read, as the app's window frame is while the new
    /// glass is chosen (its swapchain carries `COPY_SRC`): each picture's target can be copied, and the renderer reports
    /// that frame at the start of each picture (`i_slint_renderer_femtovg::backdrop::frame_readable`). For rows that turn
    /// the soft edge on through its own condition (`glass_trial::Glass::edge_condition`).
    pub(crate) fn readable(&self) {
        self.readable.set(true);
        self.renderer.set_practice_frame_note();
    }

    /// One picture of the window, at its size.
    pub(crate) fn draw(&self) {
        let size = self.size.get();
        let copy = if self.readable.get() { wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::empty() };
        let target = {
            let mut kept = self.target.borrow_mut();
            if kept.as_ref().is_none_or(|t| (t.width(), t.height()) != (size.width, size.height) || !t.usage().contains(copy)) {
                *kept = Some(self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("test rig picture"),
                    size: wgpu::Extent3d { width: size.width, height: size.height, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | copy,
                    view_formats: &[],
                }));
            }
            kept.clone().expect("made above")
        };
        self.renderer.render_to_texture(&target).expect("a picture");
    }
}

/// [`boot`] on a [`Drawn`] window: the same window, the same wiring, size and motion off.
pub(crate) fn boot_drawn(w: f32, h: f32) -> (ui::MainWindow, Rc<Drawn>) {
    let drawn = Drawn::new();
    let app = sized(wired(ui::MainWindow::new_with_existing_window(&drawn.window).expect("MainWindow on a drawn window")), w, h);
    require_debug_info(&app);
    app.set_motion_ui(false);
    (app, drawn)
}

pub(crate) fn folder(app: &ui::MainWindow, photos: i32) {
    app.set_empty_state(false);
    app.set_count_all(photos);
}

/// The title bar's numbers for a folder of 40. The Library's photos too (`lib-count-all`, which the Library's own frame
/// writes in the app): in the Library the bar reads the Library's numbers (`rv-count-all`), so a row that enters the
/// Library without a roll still has a Library that shows photos, as the app's Library always does when it shows its bar's
/// counter.
pub(crate) fn title_row(app: &ui::MainWindow) {
    app.set_count_picks(3);
    app.set_lib_count_all(40);
    app.set_count_rejects(12);
    app.set_hud_pos("5 / 40".into());
    app.set_hud_pos_widest_a("88 / 88".into());
    app.set_hud_pos_widest_b("00 / 00".into());
    app.set_path_text("D:/a/b/c.jpg".into());
}

pub(crate) fn boot_folder(w: f32, h: f32) -> ui::MainWindow {
    let app = boot(w, h);
    folder(&app, 40);
    app
}

pub(crate) fn boot_title_row(w: f32, h: f32) -> ui::MainWindow {
    let app = boot_folder(w, h);
    title_row(&app);
    app
}

pub(crate) fn boot_photo(w: f32, h: f32) -> ui::MainWindow {
    let app = boot(w, h);
    folder(&app, 60);
    app.set_photo_ready(true);
    app
}

pub(crate) fn boot_photo_scaled(w: f32, h: f32, scale: f32) -> ui::MainWindow {
    let app = window(w, h);
    // The scale first, then the size again: the size is in app px at that scale.
    app.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    app.window().set_size(slint::LogicalSize::new(w, h));
    crate::sync_theme_device_scale(&app.global::<ui::Theme>(), scale);
    require_debug_info(&app);
    app.set_motion_ui(false);
    folder(&app, 60);
    app.set_photo_ready(true);
    app
}

pub(crate) fn boot_big_glass(w: f32, h: f32) -> ui::MainWindow {
    let app = boot_folder(w, h);
    crate::glass_trial::init_big_glass(&app);
    app
}

/// Opens the confirm dialog of `kind` through its door, as the app opens it: the window's `confirm-ask`, which `bare`
/// wired to `confirm_dialog::ask` with that window's own state. The facts the row wrote first give its words.
pub(crate) fn ask_confirm(app: &ui::MainWindow, kind: crate::confirm_dialog::ConfirmKind) {
    app.invoke_confirm_ask(kind as i32);
}

/// The confirm dialog's state of the window this thread booted last (the one `bare` wired to its markup): what the
/// app's features tell the dialog is told to it, through the same commands (`confirm_dialog::State::tell_*`).
pub(crate) fn confirm_state() -> Rc<crate::confirm_dialog::State> {
    CONFIRM.with(|c| c.borrow().clone()).expect("a window booted on this thread")
}

/// The confirm dialog's live step on the window this thread booted last (`confirm_dialog::step`, which the app's tick
/// runs after the steps that write the dialog's facts): a row that changes a fact with the dialog open runs it.
pub(crate) fn confirm_step(app: &ui::MainWindow) {
    crate::confirm_dialog::step(app, &confirm_state());
}

pub(crate) fn flush() {
    i_slint_core::properties::ChangeTracker::run_change_handlers();
}

pub(crate) fn flush_tree() {
    flush();
    let app = ROOT.with(|r| r.borrow().as_ref().and_then(slint::Weak::upgrade)).expect("a live test window");
    let _ = E::find_by_element_type_name(&app, "Image").count();
    flush();
}

/// One picture's share of the filmstrip and of the tile slide, drawn at `now`, as the window's "before rendering"
/// hook gives it before every picture (`filmstrip::before_picture`, `delete_recover::picture_tile_slide`): the strip's
/// offset and the slide's clock reach the window here, never in a tick's step. A rig calls it after its tick, at
/// the tick's own time, to read what a picture drawn right then shows. It moves no window of tiles: at the tick's
/// own time the strip is where the tick left it.
pub(crate) fn strip_picture(
    app: &ui::MainWindow,
    film: &crate::film::Film,
    film_pos: &std::cell::Cell<f32>,
    film_dragging: &std::cell::Cell<bool>,
    film_base: &std::cell::Cell<i64>,
    now: std::time::Instant,
) {
    crate::filmstrip::before_picture(app, film, film_pos, film_dragging, film_base, now, |_, _, _| {});
    crate::delete_recover::picture_tile_slide(app, film, now);
}

pub(crate) fn frame(app: &ui::MainWindow) {
    i_slint_core::window::WindowInner::from_pub(app.window()).ensure_tree_instantiated();
}

pub(crate) fn mouse(app: &ui::MainWindow, event: MouseEvent) {
    i_slint_core::window::WindowInner::from_pub(app.window()).process_mouse_input(event);
    flush();
}

pub(crate) fn hover(app: &ui::MainWindow, x: f32, y: f32) {
    mouse(app, MouseEvent::Moved { position: LogicalPoint::new(x, y), touch_finger_id: 0 });
}

pub(crate) fn press(app: &ui::MainWindow, x: f32, y: f32) {
    let button = PointerEventButton::Left;
    mouse(app, MouseEvent::Pressed { position: LogicalPoint::new(x, y), button, click_count: 1, touch_finger_id: 0 });
}

pub(crate) fn release(app: &ui::MainWindow, x: f32, y: f32) {
    let button = PointerEventButton::Left;
    mouse(app, MouseEvent::Released { position: LogicalPoint::new(x, y), button, click_count: 1, touch_finger_id: 0 });
}

/// Press and release with nothing run between them (a handler that runs on the press does not see the pointer down
/// before the release arrives), then the flush.
pub(crate) fn click_button(app: &ui::MainWindow, x: f32, y: f32, button: PointerEventButton) {
    let w = i_slint_core::window::WindowInner::from_pub(app.window());
    let position = LogicalPoint::new(x, y);
    w.process_mouse_input(MouseEvent::Pressed { position, button, click_count: 1, touch_finger_id: 0 });
    w.process_mouse_input(MouseEvent::Released { position, button, click_count: 1, touch_finger_id: 0 });
    flush();
}

pub(crate) fn click(app: &ui::MainWindow, x: f32, y: f32) {
    click_button(app, x, y, PointerEventButton::Left);
}

pub(crate) fn point_click(app: &ui::MainWindow, x: f32, y: f32) {
    hover(app, x, y);
    click(app, x, y);
}

pub(crate) fn wheel(app: &ui::MainWindow, x: f32, y: f32, dy: f32) {
    let phase = i_slint_core::input::TouchPhase::Cancelled;
    mouse(app, MouseEvent::Wheel { position: LogicalPoint::new(x, y), delta_x: 0.0, delta_y: dy, phase });
}

pub(crate) fn key(app: &ui::MainWindow, text: impl Into<slint::SharedString>) {
    let text = text.into();
    app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
    app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    flush();
}

pub(crate) fn rect(e: &E) -> R {
    let (p, s) = (e.absolute_position(), e.size());
    (p.x, p.y, s.width, s.height)
}

pub(crate) fn rect_of(app: &ui::MainWindow, id: &str) -> Option<R> {
    let found: Vec<E> = E::find_by_element_id(app, id).collect();
    assert!(found.len() <= 1, "{id}: one at most");
    found.first().map(rect)
}

pub(crate) fn by_id(app: &ui::MainWindow, id: &str) -> R {
    E::find_by_element_id(app, id).next().map(|e| rect(&e)).unwrap_or_else(|| panic!("{id} is not mounted"))
}

pub(crate) fn all(app: &ui::MainWindow, type_name: &str) -> Vec<R> {
    E::find_by_element_type_name(app, type_name).map(|e| rect(&e)).collect()
}

pub(crate) fn count(app: &ui::MainWindow, id: &str) -> usize {
    E::find_by_element_id(app, id).count()
}

/// The elements `id` names: an element's qualified id (`"MainWindow::languagebtn"`, as `E::find_by_element_id`), or a PART
/// OF A NAMED INSTANCE, the instance's id and the part's id inside its component joined by `" / "`
/// (`"MainWindow::sortmenu / MenuPanel::panel"`: the Sort menu's panel, never another `MenuPanel`'s).
pub(crate) fn find(app: &ui::MainWindow, id: &str) -> Vec<E> {
    match id.split_once(" / ") {
        Some((instance, part)) => {
            E::find_by_element_id(app, instance).flat_map(|i| i.query_descendants().match_id(part).find_all()).collect()
        }
        None => E::find_by_element_id(app, id).collect(),
    }
}

pub(crate) fn mid(r: R) -> (f32, f32) {
    (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
}

/// `len` app px in an even number of real pixels at `scale`, rounded up (what `Theme.even-px` gives).
pub(crate) fn even(len: f32, scale: f32) -> f32 {
    ((len * scale / 2.0) - 0.001).ceil() * 2.0 / scale
}

/// `v` app px is a whole number of real pixels at `scale`.
pub(crate) fn whole(v: f32, scale: f32) -> bool {
    ((v * scale) - (v * scale).round()).abs() < 2e-3
}
