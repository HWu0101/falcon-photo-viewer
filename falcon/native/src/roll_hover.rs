//! Facts for the tile under a mouse pointer: the hover overlay (`roll.slint`) draws them (the frame, the lift, the
//! format and name badges, and the corner badges with the tile's marks).
//! The input owns a dirty bit, so still ticks do no lookup or word work. The layout supplies the hit;
//! the picture supplies the cell rounding. Words are kept across a leave and return to the same photo.
use super::*;
use crate::{head_service::PhotoKey, roll_layout::RollLayout};
use std::cell::RefCell;
use slint::ComponentHandle;

#[derive(Default)]
pub(super) struct Input {
    point: Cell<Option<(f32, f32)>>,
    dirty: Cell<bool>,
}
#[derive(Default)]
pub(super) struct Hover {
    input: Rc<Input>,
    card: Option<PhotoKey>,
    cached: Option<(PhotoKey, Option<u32>, Words)>,
    #[cfg(test)]
    pub(super) lookups: usize,
    #[cfg(test)]
    pub(super) words: usize,
}
struct Words {
    format: slint::SharedString,
    name: slint::SharedString,
    short: slint::SharedString,
    path: slint::SharedString,
}
impl Hover {
    pub(super) fn photo(&self, app: &MainWindow) -> Option<PhotoKey> {
        app.get_roll_hover_on().then(|| self.card.or_else(|| self.cached.as_ref().map(|(key, _, _)| *key))).flatten()
    }
    pub(super) fn dirty(&self) -> bool { self.input.dirty.get() }
    pub(super) fn clear(&mut self, app: &MainWindow) {
        self.cached = None;
        self.card = None;
        if app.get_roll_hover_card() { app.set_roll_hover_card(false); }
        self.input.point.set(None);
        self.input.dirty.set(false);
        if app.get_roll_hover_on() { app.set_roll_hover_on(false); }
    }
}

pub(crate) fn wire(app: &MainWindow, roll: &Rc<RefCell<RollView>>) {
    let (aw, roll, input) = (app.as_weak(), roll.clone(), roll.borrow().hover.input.clone());
    app.on_roll_hover_changed(move |on, x, y| {
        input.point.set(on.then_some((x, y)));
        input.dirty.set(true);
        if let (Some(app), Ok(mut view)) = (aw.upgrade(), roll.try_borrow_mut()) {
            view.refresh_hover(&app);
        }
    });
}

fn path_words(slice: &crate::roll_model::Slice, root: &Path, folder: &Path) -> String {
    let mut text = slice.name.to_string();
    if let Ok(below) = folder.strip_prefix(root) {
        for part in below.components() {
            text.push('\\');
            text.push_str(&part.as_os_str().to_string_lossy());
        }
    }
    text
}

impl RollView {
    pub(super) fn refresh_hover(&mut self, app: &MainWindow) {
        self.hover.input.dirty.set(false);
        let at = self.hover.input.point.get().filter(|_| app.get_library_mounted())
            .and_then(|(x, y)| self.tile_at(app, f64::from(x), f64::from(y)));
        let Some((snapshot, rank)) = at else {
            self.hover.card = None;
            if app.get_roll_hover_card() { app.set_roll_hover_card(false); }
            if app.get_roll_hover_on() { app.set_roll_hover_on(false); }
            return;
        };
        let Some(photo) = snapshot.photo_for_item(rank) else { return };
        self.hover.card = snapshot.cards().then_some(photo);
        if app.get_roll_hover_card() != snapshot.cards() { app.set_roll_hover_card(snapshot.cards()); }
        self.hover_current(app, Some(photo));
        #[cfg(test)] { self.hover.lookups += 1; }
        if snapshot.cards() {
            if !app.get_roll_hover_format().is_empty() { app.set_roll_hover_format(Default::default()); }
            if !app.get_roll_hover_name().is_empty() { app.set_roll_hover_name(Default::default()); }
            if !app.get_roll_hover_short_name().is_empty() { app.set_roll_hover_short_name(Default::default()); }
            if !app.get_roll_hover_path().is_empty() { app.set_roll_hover_path(Default::default()); }
        } else {
            let slice = snapshot.order.folder_slices.get(&photo.folder).and_then(|&i| snapshot.order.slices.get(i));
            let root = slice.map(|slice| slice.root);
            if !self.hover.cached.as_ref().is_some_and(|(known, known_root, _)| *known == photo && *known_root == root) {
                let node = &snapshot.folders[&photo.folder];
                let shot = node.record.shot(&node.path, photo.row as usize);
                let file = shot.jpg.as_ref().or(shot.raw.as_ref()).and_then(|p| p.file_name());
                let words = Words {
                    format: shot.badge_label().into(),
                    name: file.map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| shot.name.clone()).into(),
                    short: falcon_decode::tile_number_label_planned(&shot.seq_stem(), &node.number_plan).into(),
                    // Timeline has date headings. Its path words remain empty until the owner defines them.
                    path: slice.map(|slice| path_words(slice, &snapshot.folders[&slice.root].path, &node.path).into()).unwrap_or_default(),
                };
                self.hover.cached = Some((photo, root, words));
                #[cfg(test)] { self.hover.words += 1; }
            }
            let words = &self.hover.cached.as_ref().expect("the photo's words").2;
            if app.get_roll_hover_format() != words.format { app.set_roll_hover_format(words.format.clone()); }
            if app.get_roll_hover_name() != words.name { app.set_roll_hover_name(words.name.clone()); }
            if app.get_roll_hover_short_name() != words.short { app.set_roll_hover_short_name(words.short.clone()); }
            if app.get_roll_hover_path() != words.path { app.set_roll_hover_path(words.path.clone()); }
            // The overlay's corner badges (stage 5, `roll_marks.rs`): this tile's marks as its record has them.
            self.hover_marks(app, &snapshot, photo);
        }
        let scale = f64::from(app.window().scale_factor());
        let reach = f64::from(app.get_under_top());
        let top = self.pos(app) - TOP_PAD - reach;
        let cell = crate::roll_picture::snapped_cell(snapshot.layout.tile_rect(rank).expect("the hit cell"), top, scale);
        let x = app.get_roll_view_x() + (f64::from(cell[0]) / scale) as f32;
        let y = app.get_roll_view_y() + (f64::from(cell[1]) / scale - reach) as f32;
        let w = (f64::from(cell[2]) / scale) as f32;
        let h = (f64::from(cell[3]) / scale) as f32;
        if app.get_roll_hover_x() != x { app.set_roll_hover_x(x); }
        if app.get_roll_hover_y() != y { app.set_roll_hover_y(y); }
        if app.get_roll_hover_w() != w { app.set_roll_hover_w(w); }
        if app.get_roll_hover_h() != h { app.set_roll_hover_h(h); }
        if !app.get_roll_hover_on() { app.set_roll_hover_on(true); }
        self.hover_chosen(app); // part A: the overlay leaves its white frame and dark lift off a chosen tile
    }
    /// THE HOVERED TILE IS THE CURRENT PHOTO (`roll-hover-current`; roll.slint draws no white frame on it, as the grid's
    /// tile draws none on its current photo): whether `hovered` (the photo under the pointer, or the hover's own photo
    /// as `Hover::photo` gives it to the outline) is the roll's current photo in the shown snapshot. Said where either
    /// changes: the hover's refresh (above), a key that moves the current photo (`RollView::key`) and each frame
    /// (`RollView::frame`: the entry, `Current::follow`, a new snapshot). With no hover the value is kept as it was,
    /// as the hover's other facts are, so the overlay's fade-out where it stood keeps its frame as it was.
    pub(super) fn hover_current(&self, app: &MainWindow, hovered: Option<PhotoKey>) {
        let Some(hovered) = hovered else { return };
        let on = self.session.as_ref().is_some_and(|s| s.shown.as_deref().is_some_and(|shown| {
            s.current.photo(shown).is_some_and(|current| shown.item_for(current) == shown.item_for(hovered))
        }));
        if app.get_roll_hover_current() != on { app.set_roll_hover_current(on); }
    }
}
