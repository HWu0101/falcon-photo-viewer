//! The Library's expanded groups (the owner, 27 November 2026: "give the user the option to expand them into individual
//! folders if there's more than one, also for the photo folders since they are both combined by default in library
//! view"). Only while the Library is shown.
//!
//! - **The click** ([`RollView::toggle_group`], wired by [`RollView::wire_groups`]): a click on a heading's hint
//!   (`roll-head-toggle`, roll.slint) names the heading's row; the row is the slice `roll_headings::place` put there,
//!   in the snapshot the picture on screen was drawn from. Its group (the folder that heads it and its category) is
//!   expanded when combined and combined when expanded, and the new set goes to the roll's worker, which cuts its
//!   combined order again (`roll_model::folder`, `shown_order`: nothing is walked, read or sorted).
//! - **The memory** ([`current`]): the set is kept here, on the interface thread, while Falcon runs, by each group's
//!   full path and category, so it holds across leaving the Library and coming back, across another folder and back,
//!   and is gone at the next start (the owner's pick "Until Falcon closes": never saved). A new roll's worker gets it
//!   at its start.
//! - **The person's place** (a standing rule of the owner's: keep the person's place): the clicked heading stays where
//!   it was on screen in the first snapshot cut with the new set ([`GroupHold`]); the outlined photo stays outlined
//!   (the toggle frees the roll's target, so the outline is kept on its photo, `roll_keys::Current::follow`).
use super::{AnchorHold, RollView, TOP_PAD};
use crate::{
    roll_layout::RollLayout,
    roll_model::{Category, Cut, Expanded, RollSnapshot, Shape},
    roll_stand::Target,
    ui::MainWindow,
};
use slint::ComponentHandle;
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

thread_local! {
    /// The groups expanded since Falcon started.
    static EXPANDED: RefCell<Arc<Expanded>> = RefCell::new(Arc::default());
}

/// The groups expanded since Falcon started (a new roll's worker is given them).
pub(crate) fn current() -> Arc<Expanded> {
    EXPANDED.with(|e| e.borrow().clone())
}

/// Expands the group, or combines it; answers the new set.
fn toggle(folder: &std::path::Path, category: Category) -> Arc<Expanded> {
    EXPANDED.with(|e| {
        let mut e = e.borrow_mut();
        Arc::make_mut(&mut e).toggle(folder, category);
        e.clone()
    })
}

/// The clicked group's heading and where it stood, from the view's top, until the first snapshot cut with the new set.
pub(super) struct GroupHold {
    folder: PathBuf,
    category: Category,
    /// Expanded (true) or combined in the set sent.
    open: bool,
    /// The heading's top less the view's top, in the roll's px.
    offset: f64,
}

impl GroupHold {
    /// Where the roll stands in `snapshot` for the group's heading to be where it was. `None`: this snapshot was not
    /// cut with the set sent yet, or the group is gone from it.
    pub(super) fn pos_in(&self, snapshot: &RollSnapshot) -> Option<f64> {
        if snapshot.cut != Cut::Folder || snapshot.expanded.contains(&self.folder, self.category) != self.open {
            return None;
        }
        let at = snapshot.order.slices.iter().position(|s| !matches!(s.shape, Shape::Folder { .. }) && s.category == self.category
            && snapshot.folders.get(&s.root).is_some_and(|n| n.path.as_path() == self.folder))?;
        Some(snapshot.layout.heading_rect(at)?.y - self.offset + TOP_PAD)
    }
}

impl RollView {
    /// The window's `roll-head-toggle` (a click on a heading's hint).
    pub(crate) fn wire_groups(app: &MainWindow, view: &Rc<RefCell<Self>>) {
        let (window, roll) = (app.as_weak(), view.clone());
        app.on_roll_head_toggle(move |row| {
            let Some(app) = window.upgrade() else { return };
            if !app.get_library_mounted() || row < 0 { return; }
            roll.borrow_mut().toggle_group(&app, row as usize);
        });
    }

    /// Expands or combines the group whose heading is row `row` of the headings on screen. The group and its
    /// heading's place are the headings' own, as drawn (`roll_headings::shown_group`): a click that comes after the tick
    /// took a newer snapshot and before that snapshot is drawn still acts on the heading the person clicked.
    pub(crate) fn toggle_group(&mut self, app: &MainWindow, row: usize) {
        let Some(group) = crate::roll_headings::shown_group(row) else { return };
        let pos = self.pos(app);
        let Some(s) = self.session.as_mut() else { return };
        let folder = group.folder.as_ref().clone();
        let expanded = toggle(&folder, group.category);
        s.group_hold = Some(GroupHold { open: expanded.contains(&folder, group.category), folder, category: group.category,
            offset: group.y - (pos - TOP_PAD) });
        // The person's own act: the roll holds no target and no switch anchor; the outline stays on its photo.
        s.target = Target::Free;
        s.hold_anchor = AnchorHold::None;
        s.model.expanded(expanded);
        app.window().request_redraw();
    }
}

#[cfg(test)]
#[path = "roll_groups_tests.rs"]
mod tests;
