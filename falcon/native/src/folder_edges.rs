//! The end controls are separate from photo indices. Ask only for sibling names,
//! never covers or counts. A click opens exactly one of those siblings.
use crate::{folder_facts::{Fact, Folder, FolderFacts, Purpose, Request, Ticket}, library_open, roll_open, row_menu, MainWindow};
use slint::ComponentHandle;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct Neighbours {
    root: PathBuf,
    generation: u64,
    names: Option<Ticket>,
    targets: [Option<PathBuf>; 2],
}

fn adjacent(rows: &[Folder], root: &Path) -> [Option<PathBuf>; 2] {
    let Some(at) = rows.iter().position(|f| f.path == root).or_else(|| {
        let mut matches = rows.iter().enumerate().filter(|(_, f)| row_menu::same_folder(&f.path, root));
        let (i, _) = matches.next()?;
        matches.next().is_none().then_some(i)
    }) else { return [None, None] };
    [at.checked_sub(1), Some(at + 1)].map(|i| {
        let row = rows.get(i?)?;
        (row.readable && !row.cloud).then(|| row.path.clone())
    })
}

/// A moving Library window can end in the middle of the list. Only its
/// absolute boundaries are eligible. Compare can have two disjoint windows.
fn limits(open: &Path, mut visit: impl FnMut(&Path, [bool; 2])) {
    if !library_open::library_installed() {
        visit(open, [true, true]);
    } else if let Some(session) = library_open::session() {
        if let Ok(s) = session.try_borrow() {
            if let Some((root, ends)) = s.folder_edges() { visit(root, ends); }
        }
    }
}

impl Neighbours {
    pub(crate) fn tick(&mut self, app: &MainWindow, facts: &FolderFacts, open: Option<&Path>) {
        let mut offer = [false; 2];
        // The parked photo view keeps the same strip and scroll place under the Library.
        if app.get_library_mounted() { return; }
        if let Some(open) = open.filter(|_| !app.get_front_page_open()
            && !app.get_opening_photo() && !app.get_empty_state() && app.get_count_all() > 0) {
            limits(open, |root, ends| {
                if ends == [false; 2] || root.parent().is_none() { return; }
                let generation = facts.cover_generation();
                if self.root != root || self.generation != generation {
                    // Returning to Falcon refreshes the same listing. Keep both buttons in place
                    // until the replacement pair arrives, but never carry them to another root.
                    if self.root != root {
                        self.root = root.to_owned();
                        self.targets = [None, None];
                    }
                    self.generation = generation;
                    self.names = Some(facts.names_only(Request::new(Purpose::Beside, self.root.clone())));
                }
                if let Some(ticket) = &mut self.names {
                    for answer in ticket.drain() {
                        match answer.fact {
                            Fact::Names(rows) => self.targets = adjacent(&rows, root),
                            Fact::Unreadable(_) => self.targets = [None, None],
                            _ => {}
                        }
                    }
                    if !ticket.pending() { self.names = None; }
                }
                for i in 0..2 { offer[i] = ends[i] && self.targets[i].is_some(); }
            });
        }
        let pending = roll_open::pending();
        if app.get_stepping_folder() != pending { app.set_stepping_folder(pending); }
        if app.get_previous_folder() != offer[0] { app.set_previous_folder(offer[0]); }
        if app.get_next_folder() != offer[1] { app.set_next_folder(offer[1]); }
    }

    fn destination(&self, open: &Path, previous: bool) -> Option<PathBuf> {
        let mut target = None;
        limits(open, |root, ends| {
            let i = usize::from(!previous);
            if root == self.root && ends[i] { target.clone_from(&self.targets[i]); }
        });
        target
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &crate::window_state::Shared) {
    let neighbours = shared.library.neighbours.clone();
    let opening = &shared.folder_opening;
    let (folder, remembered) = (opening.memory.open_folder.clone(), opening.memory.sort_lru.clone());
    let busy = opening.scans.in_flight_probe();
    let photo = super::photo_at_press(&shared.photos.shots, &shared.photos.current, &shared.navigation);
    let notices = shared.notices.clone();
    let weak = app.as_weak();
    app.on_step_folder(move |previous| {
        let Some(a) = weak.upgrade() else { return };
        if !a.get_photo_view_shown() || a.get_front_page_open() || a.get_empty_state()
            || busy(&a) || a.get_opening_photo() || roll_open::pending() { return; }
        let Some(open) = folder.borrow().clone() else { return };
        let Some(target) = neighbours.borrow().destination(&open, previous) else { return };
        let Some(stay) = photo() else { return };
        let (notify, notices) = (a.as_weak(), notices.clone());
        let stay = stay.at_sibling(previous, move || {
            if let Some(app) = notify.upgrade() {
                crate::show_transient_toast(&app, &notices.toast_counts_unread, &notices.toast_left,
                    crate::i18n::tr("No photos in this folder"), 5000);
            }
        });
        let cap = crate::eff_resume_cap(a.get_sort_cap_custom(), a.get_sort_cap_tier()) as usize;
        roll_open::end_above(&a);
        roll_open::ask_target(target, Some(open), Some(stay), remembered.borrow().clone(), cap, false);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_rig::{boot_photo, flush, point_click, rect};
    use i_slint_backend_testing::ElementHandle as E;
    use std::{cell::Cell, rc::Rc};

    /// Re-sorting lexically would put 10 before 2. Never wrap around or skip
    /// over a cloud-only sibling that the photographer hasn't opened.
    #[test]
    fn sibling_controls_follow_folder_order_without_crossing_an_unavailable_sibling() {
        let mut rows: Vec<_> = ["1","2","10"].into_iter().map(|name| Folder {
            path: PathBuf::from(name), name: name.into(), own: crate::folder_facts::Own::Ordinary,
            readable: true, cloud: false,
        }).collect();
        assert_eq!(adjacent(&rows, Path::new("2")), [Some("1".into()), Some("10".into())]);
        assert_eq!(adjacent(&rows, Path::new("10")), [Some("2".into()), None]);
        assert_eq!(adjacent(&rows, Path::new("other")), [None, None]);
        rows[1].cloud = true;
        assert_eq!(adjacent(&rows, Path::new("1")), [None, None]);
    }

    /// With the buttons under the strip drag layer or in a fake grid tile,
    /// an end press would select a photo or disappear.
    #[test]
    fn sibling_controls_hit_both_ends_of_the_strip_and_grid() {
        let a = boot_photo(1200., 820.);
        a.set_count_all(1);
        let photo = crate::ui::FilmItem { badge: "PNG".into(), ..Default::default() };
        a.set_film(slint::ModelRc::new(slint::VecModel::from(vec![Default::default(), photo, Default::default()])));
        a.set_film_visible(true);
        a.set_film_base(-1);
        a.set_film_offset_px(412.);
        a.set_previous_folder(true);
        a.set_next_folder(true);
        a.set_grid_open(true);
        a.set_grid_dock_w(392.);
        a.set_grid_virtual_h(176.);
        let received = Rc::new(Cell::new(0));
        let seen = received.clone();
        a.on_step_folder(move |prev| seen.set(seen.get() * 10 + if prev { 1 } else { 2 }));
        flush();
        let strip = rect(&E::find_by_element_type_name(&a, "FilmThumb").nth(1).unwrap());
        assert_eq!((strip.0, strip.2, strip.3), (540., 120., 80.));
        for (label, dx, dy, expected) in [("← Previous folder", -128., 8., 11), ("Next folder →", 128., 136., 1122)] {
            let buttons: Vec<_> = E::find_by_element_type_name(&a, "PillBtn").filter(|e| {
                e.query_descendants().match_type_name("Text").find_first()
                    .is_some_and(|t| t.accessible_label().is_some_and(|l| l == label))
            }).map(|e| rect(&e)).collect();
            assert_eq!(buttons.len(), 2, "{label}: {buttons:?}");
            assert!(buttons.contains(&(strip.0 + dx, strip.1, 120., 80.)), "{label}: {buttons:?}");
            assert!(buttons.contains(&(8., a.get_content_top() + dy, 376., 32.)), "{label}: {buttons:?}");
            // Press near the outer corners, well outside the old text-sized buttons.
            for (x, y, w, h) in buttons { point_click(&a, x + w - 5., y + h - 5.); }
            assert_eq!(received.get(), expected, "{label}");
        }
        assert_eq!(crate::photo_open::pending_edges(&a), (false,false));
        assert_eq!(crate::photo_open::display_edges(&a), (true,true));
    }
}
