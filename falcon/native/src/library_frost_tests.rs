//! THE OLD FROST OVER THE LIBRARY (legacy blur): what the roll draws behind a surface of the old frost reaches the frost
//! as data. `window_glass::fill_behind` fills a `window_glass::Behind` from the roll's session (`RollView::frost_behind`) only
//! while such a surface shows over the Library with legacy blur; `window_glass::backdrop_layers` lays it under the Review panel
//! (the Library's ground, then its tiles) and reads it nowhere else. A child module of `roll_view_tests.rs` (its window,
//! generated tree, offscreen GPU and counting readers: every tile's picture is the readers' flat colour). Each row
//! names the edit that makes it fail.
use super::*;
use crate::backdrop::{Layer, Rect};
use crate::window_glass::{backdrop_layers, Behind};
use std::{cell::RefCell, rc::Rc};

/// The roll over two generated folders, drawn on the offscreen GPU until every tile in the picture shows its final
/// picture, with legacy blur; and the frost's own caches, empty (the roll's pictures are the tiles' own).
/// (Fields drop in this order, as the picture rows' locals do: the roll, the upload thread, the readers, then the window.)
struct Frost {
    view: Rc<RefCell<RollView>>,
    _up: Uploader,
    readers: ReaderOwner,
    _tree: Arc<Tree>,
    cache: RefCell<crate::tick::FastCache>,
    gamut: RefCell<crate::meta::ShotGamuts>,
    rot: crate::RotState,
    frost: crate::tick::FrostMap,
    app: ui::MainWindow,
    gpu: Gpu,
}

impl Frost {
    /// `None` without a GPU adapter (the row says so and passes, as the picture rows of `roll_view_tests.rs` do).
    fn new() -> Option<Self> {
        let gpu = device()?;
        let app = boot(1280.0, 800.0);
        app.set_glass_on(false);
        let tree = Tree::new(vec!["a".into(), "b".into()], 120, None);
        let (readers, up) = (Readers::new(0), uploader(&gpu.0));
        let view = Rc::new(RefCell::new(view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM)));
        library(&app, true);
        until(&app, &mut view.borrow_mut(), 240, true);
        let rig = Self {
            view, _up: up, readers, _tree: tree,
            cache: RefCell::new(crate::tick::FastCache::new()),
            gamut: RefCell::new(crate::meta::ShotGamuts::new()),
            rot: crate::RotState::new(false),
            frost: crate::tick::FrostMap::default(),
            app, gpu,
        };
        rig.settle();
        Some(rig)
    }
    /// The window's frames (the roll's tick step and its picture) until every tile in the picture shows its final
    /// picture, then two more.
    fn settle(&self) {
        draw_until(&self.app, &mut self.view.borrow_mut(), &self.gpu, "every tile's final picture", |v| {
            let states = v.picture().map(|p| p.states().1).unwrap_or_default();
            !states.is_empty() && states.iter().all(|&s| s == 2)
        });
        for _ in 0..2 { draw(&self.app, &mut self.view.borrow_mut(), &self.gpu); }
    }
    /// What `window_glass::submit_backdrop` hands the frost this frame.
    fn behind(&self) -> Behind {
        let mut behind = Behind::default();
        crate::window_glass::fill_behind(&self.app, &self.view, false, &mut behind);
        behind
    }
    fn layers(&self, behind: &Behind) -> Vec<Layer> {
        backdrop_layers(&self.app, 0, false, 0, 0, &self.cache, &self.gamut, &self.rot, &self.frost, true, behind).expect("the frost's layers")
    }
    /// The roll's element in the frost's frame (the window's app px less `content-top`).
    fn element(&self) -> Rect {
        let a = &self.app;
        Rect::new(a.get_roll_view_x(), a.get_roll_view_y() - a.get_content_top(), a.get_roll_view_w(), a.get_roll_view_h())
    }
    /// The cells the roll's picture DREW (its instances, device px from the picture's top-left), in the frost's frame.
    fn drawn_cells(&self) -> Vec<Rect> {
        let a = &self.app;
        let (scale, element) = (a.window().scale_factor(), self.element());
        let top = element.y - a.get_under_top();
        let v = self.view.borrow();
        v.picture().expect("a picture").instances().iter()
            .map(|i| Rect::new(element.x + i.cell[0] / scale, top + i.cell[1] / scale, i.cell[2] / scale, i.cell[3] / scale))
            .collect()
    }
    /// The cells the roll's own layout puts in its picture at the roll's place now (`rows_in` over the picture's span,
    /// `snapped_cell`), with their ranks, in the frost's frame.
    fn layout_cells(&self) -> Vec<(usize, Rect)> {
        let a = &self.app;
        let (scale, element) = (f64::from(a.window().scale_factor()), self.element());
        let mut v = self.view.borrow_mut();
        let pos = v.pos(a);
        let reach = f64::from(a.get_under_top());
        let snap = v.snapshot().expect("a snapshot").clone();
        let top = pos - TOP_PAD - reach;
        snap.layout.rows_in(top..top + reach + f64::from(element.h)).into_iter().flat_map(|r| r.ranks).map(|rank| {
            let c = crate::roll_picture::snapped_cell(snap.layout.tile_rect(rank).unwrap(), top, scale);
            (rank, Rect::new(element.x + (f64::from(c[0]) / scale) as f32, element.y - reach as f32 + (f64::from(c[1]) / scale) as f32,
                (f64::from(c[2]) / scale) as f32, (f64::from(c[3]) / scale) as f32))
        }).collect()
    }
    /// A roll tile's menu opened over the roll at (`x`, `y`) of the frost's frame, laid out by the window.
    fn tile_menu(&self, x: f32, y: f32) {
        crate::photo_menu::set_facts(&self.app, |m| m.roll = Some(m.roll.take().unwrap_or_else(crate::photo_menu::RollFacts::at_rest)));
        self.app.set_ctx_x(x);
        self.app.set_ctx_y(y);
        crate::photo_menu::show(&self.app, false);
        flush();
        assert!(self.app.get_context_menu_h() > 0.0, "the menu is laid out");
    }
}

fn same(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3 && (a.w - b.w).abs() < 1e-3 && (a.h - b.h).abs() < 1e-3
}
/// The one colour of a frost copy (the readers' pictures are flat), or `None` while it is not there.
fn colour(l: &Layer) -> Option<[u8; 4]> {
    let (m, ..) = l.mip.as_ref()?;
    let first: [u8; 4] = m[..4].try_into().unwrap();
    m.chunks_exact(4).all(|p| p == first).then_some(first)
}
fn key(layers: &[Layer]) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for l in layers { l.fingerprint(&mut h); }
    h.finish()
}

/// OVER THE LIBRARY THE FROST TAKES THE ROLL'S TILES WHERE ITS PICTURE DRAWS THEM: with a surface of the old frost shown
/// over the Library (Settings' Language list, which reads the whole canvas), the layers are the Library's ground (the
/// roll's element, the stage's colour), then one layer for every tile the roll's picture drew, at the cell it drew
/// (its instances) and where the roll's own layout puts it, clipped to the roll's element, each with that tile's own
/// picture (the readers' final colour), laid as the old frost lays a tile (contained in its cell).
///
/// FALSIFIER (run red first): `roll_view.rs`, `frost_behind`: leave `content-top` out of the element's place (the tiles
/// stand 44 px low; the ground too).
#[test]
fn over_the_library_the_frost_takes_the_roll_s_tiles_where_its_picture_draws_them() {
    let Some(rig) = Frost::new() else { eprintln!("skip: no GPU adapter"); return; };
    rig.app.set_settings_open(true);
    rig.app.set_language_menu_open(true);
    flush();
    let layers = rig.layers(&rig.behind());
    let element = rig.element();
    let stage = rig.app.global::<ui::Theme>().get_stage();
    let ground = &layers[0];
    assert!(same(ground.rect, element) && same(ground.clip, element), "the ground lies on the roll's element: {:?} for {element:?}", ground.rect);
    assert_eq!(colour(ground), Some([stage.red(), stage.green(), stage.blue(), stage.alpha()]), "in the stage's colour");
    let tiles = &layers[1..];
    let (drawn, laid) = (rig.drawn_cells(), rig.layout_cells());
    assert!(drawn.len() >= 12, "precondition: the picture drew a screenful of tiles ({})", drawn.len());
    assert_eq!(tiles.len(), drawn.len(), "one layer for every tile the picture drew");
    assert_eq!(laid.len(), drawn.len(), "the layout's tiles in the picture are the drawn ones");
    for ((t, d), (rank, l)) in tiles.iter().zip(&drawn).zip(&laid) {
        assert!(same(t.rect, *d), "rank {rank}: the layer at {:?}, the drawn cell at {d:?}", t.rect);
        assert!(same(t.rect, *l), "rank {rank}: the layer at {:?}, the layout's cell at {l:?}", t.rect);
        assert!(same(t.clip, element), "rank {rank}: clipped to the roll's element");
        assert!(t.contain && !t.cover && t.ready, "rank {rank}: laid as the old frost lays a tile, its picture there");
        assert_eq!(colour(t), Some(SHARP), "rank {rank}: the tile's own final picture");
    }
}

/// A TILE OUT OF VIEW ADDS NO LAYER: in the middle of a long roll the layers are the tiles of the rows in the picture and
/// no other (every one of them on the roll's element); with a roll tile's menu open, only the tiles that cross the menu's
/// crop (its rectangle and 48 px round it, `window_glass::frost_region`): the crop composes and keys nothing else.
///
/// FALSIFIER (run red first): `roll_view.rs`, `frost_behind`: take the rows over the whole roll (`rows_in(0.0..height)`)
/// in place of the picture's span cut to the crop.
#[test]
fn a_tile_out_of_view_adds_no_layer() {
    let Some(rig) = Frost::new() else { eprintln!("skip: no GPU adapter"); return; };
    rig.app.invoke_roll_seek(0.5);
    rig.settle();
    rig.app.set_settings_open(true);
    rig.app.set_language_menu_open(true);
    flush();
    let element = rig.element();
    let all = rig.layers(&rig.behind());
    let drawn = rig.drawn_cells();
    assert_eq!(all.len() - 1, drawn.len(), "the tiles of the rows in the picture, no other");
    assert!(all[1..].iter().all(|l| l.rect.intersection(element).visible()), "every tile layer on the roll's element");
    rig.app.set_language_menu_open(false);
    rig.app.set_settings_open(false);
    rig.tile_menu(600.0, 200.0);
    let a = &rig.app;
    let canvas = Rect::new(0., 0., a.get_stage_w() + a.get_stage_x(), a.get_stage_h() + a.get_film_band());
    let region = crate::window_glass::frost_region(a, true, canvas).flatten().expect("the menu's crop");
    let cropped = rig.layers(&rig.behind());
    let crossing = drawn.iter().filter(|d| d.intersection(element).intersection(region).visible()).count();
    assert!(crossing > 0 && crossing < drawn.len(), "precondition: the crop crosses some tiles, not all ({crossing} of {})", drawn.len());
    assert_eq!(cropped.len() - 1, crossing, "with the menu's crop, the tiles crossing it and no other");
    assert!(cropped[1..].iter().all(|l| l.rect.intersection(l.clip).intersection(region).visible()), "each crosses the crop");
}

/// THE BLUR KEY FOLLOWS WHAT IS BEHIND, AND A RESTING MENU COMPOSES NOTHING AGAIN: the frost step as the window runs it
/// (`fill_behind`, then `step_blur_backdrop`, a staged canvas promoted as `step_upload_drain` promotes it), counted by the
/// canvases it submits. With a roll tile's menu open at rest it composes once and not again over many frames; a scroll of
/// the roll composes again; a tile's picture that lands again (a new retained copy) composes again; a new tile size (the
/// layout) composes again; and each settles.
///
/// FALSIFIER (run red first): `window_glass.rs`, `OwnMips::mip`: never keep a copy (a new copy every frame): the resting menu
/// composes at every frame. And: `roll_view.rs`, `frost_behind`: hand only the ground: the scroll composes nothing.
#[test]
fn the_key_follows_what_is_behind_and_a_resting_menu_composes_nothing_again() {
    let Some(rig) = Frost::new() else { eprintln!("skip: no GPU adapter"); return; };
    let gpu_store = RefCell::new(Some((rig.gpu.0.clone(), rig.gpu.1.clone())));
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let (key, inflight, split) = (RefCell::new(crate::tick::BackdropKey::default()), Cell::new(false), Cell::new(Instant::now()));
    let composes = Cell::new(0usize);
    let behind = RefCell::new(Behind::default());
    let frame = || {
        draw(&rig.app, &mut rig.view.borrow_mut(), &rig.gpu);
        crate::window_glass::fill_behind(&rig.app, &rig.view, false, &mut behind.borrow_mut());
        crate::window_glass::step_blur_backdrop(&rig.app, 0, false, false, 0, 0, &gpu_store, &rig.cache, &key, &tx, &inflight, &rig.rot,
            &rig.gamut, &rig.frost, true, &behind.borrow(), &split);
        if rx.try_recv().is_ok() {
            composes.set(composes.get() + 1);
            inflight.set(false);
            let mut k = key.borrow_mut();
            k.shown = k.pending.take();
        }
    };
    let rest = |what: &str| {
        for _ in 0..3 { frame(); }
        let n = composes.get();
        for _ in 0..20 { frame(); }
        assert_eq!(composes.get(), n, "{what}: a menu at rest composes nothing again");
        n
    };
    rig.tile_menu(600.0, 200.0);
    let opened = rest("opened");
    assert!(opened >= 1, "the menu's frost was composed");
    // A scroll of the roll under the menu.
    rig.app.set_roll_band_y(rig.app.get_roll_band_y() - 37.0);
    flush();
    frame();
    assert!(composes.get() > opened, "a scroll composes again");
    rig.settle();
    let scrolled = rest("scrolled");
    // A tile's picture lands again: the readers make it anew (a new retained copy).
    let rank = rig.layout_cells().into_iter().find(|(_, c)| c.intersection(Rect::new(600., 200., 200., 200.)).visible()).expect("a tile under the menu").0;
    let (folder, name) = {
        let mut v = rig.view.borrow_mut();
        let snap = v.snapshot().unwrap().clone();
        let k = snap.order.photos[rank];
        (snap.folders[&k.folder].record.folder, snap.folders[&k.folder].record.name(k.row as usize).to_owned())
    };
    let decoded = rig.readers.sizes.lock().unwrap().len();
    rig.view.borrow_mut().changed_thumbnail(folder, &name, None);
    rig.settle();
    assert!(rig.readers.sizes.lock().unwrap().len() > decoded, "precondition: the readers made the picture anew");
    for _ in 0..3 { frame(); }
    assert!(composes.get() > scrolled, "a picture that lands again composes again");
    let landed = rest("landed");
    // A new tile size: the layout moves every cell.
    rig.app.set_roll_tile_w(200.0);
    flush();
    rig.settle();
    frame();
    assert!(composes.get() > landed, "a new layout composes again");
    rest("resized");
}

/// THE PHOTO VIEW'S LIST IS UNCHANGED BY THE NEW INPUT: in the photo view the frost's layers (the photo, the grid dock's
/// tiles, the filmstrip) are the same, layer for layer and key for key, whatever `Behind` holds; and the window's fill
/// leaves it empty there.
///
/// FALSIFIER (run red first): `window_glass.rs`, `backdrop_layers`: lay the input's layers whatever the view (not only over the
/// Library).
#[test]
fn the_photo_view_s_list_is_unchanged_by_the_new_input() {
    let app = boot(1280.0, 800.0);
    app.set_glass_on(false);
    app.set_grid_open(true);
    crate::photo_menu::show(&app, false);
    flush();
    assert!(!app.get_library_mounted(), "the photo view");
    let (cache, gamut, frost) = (RefCell::new(crate::tick::FastCache::new()), RefCell::new(crate::meta::ShotGamuts::new()), crate::tick::FrostMap::default());
    let rot = crate::RotState::new(false);
    let layers = |behind: &Behind| backdrop_layers(&app, 3, false, 0, 0, &cache, &gamut, &rot, &frost, true, behind).expect("the frost's layers");
    let empty = layers(&Behind::default());
    let full = Behind {
        ground: Some((Rect::new(0., 0., 1280., 756.), [10, 10, 10, 255])),
        tiles: vec![crate::window_glass::BehindTile { rect: Rect::new(40., 60., 154., 102.), clip: Rect::new(0., 0., 1280., 756.), picture: None, card: false }],
    };
    let given = layers(&full);
    assert!(!empty.is_empty(), "precondition: the photo view has layers");
    assert_eq!(given.len(), empty.len(), "no layer added");
    assert_eq!(key(&given), key(&empty), "the same layers, in the same order, with the same key");
    let view = Rc::new(RefCell::new(RollView::with(&app, Box::new(|_, _, _| Err(io::ErrorKind::Unsupported.into())), None)));
    let mut behind = full;
    crate::window_glass::fill_behind(&app, &view, false, &mut behind);
    assert!(behind.ground.is_none() && behind.tiles.is_empty(), "the window's fill leaves it empty in the photo view");
}

/// ONLY A SURFACE OF THE OLD FROST SHOWN OVER THE LIBRARY FILLS IT: the photo view's info panel left open stays mounted
/// (and unseen) over the Library, which keeps `blur-sampler-mounted` true, and fills nothing; with the new glass a menu
/// fills nothing; with legacy blur a menu, and the Language list, fill it.
///
/// FALSIFIER (run red first): `window_glass.rs`, `fill_behind`: open on `blur-sampler-mounted` in place of the shown
/// surfaces.
#[test]
fn only_a_surface_of_the_old_frost_shown_over_the_library_fills_it() {
    let Some(rig) = Frost::new() else { eprintln!("skip: no GPU adapter"); return; };
    let a = &rig.app;
    a.set_info_open(true);
    a.set_info_min(false);
    flush();
    assert!(a.get_blur_sampler_mounted(), "precondition: the info panel keeps the old frost's gate open over the Library");
    let b = rig.behind();
    assert!(b.ground.is_none() && b.tiles.is_empty(), "nothing shown over the Library: nothing filled");
    a.set_info_open(false);
    flush();
    a.set_glass_on(true);
    rig.tile_menu(600.0, 200.0);
    let b = rig.behind();
    assert!(b.ground.is_none() && b.tiles.is_empty(), "the new glass: nothing filled");
    a.set_ctx_open(false);
    a.set_glass_on(false);
    flush();
    rig.tile_menu(600.0, 200.0);
    let b = rig.behind();
    assert!(b.ground.is_some() && !b.tiles.is_empty(), "legacy blur, a menu: filled");
    a.set_ctx_open(false);
    a.set_language_menu_open(true);
    flush();
    assert!(!rig.behind().tiles.is_empty(), "legacy blur, the Language list: filled");
}
