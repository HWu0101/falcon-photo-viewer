//! The order and position belong to the list whose photos the person can step through.
use crate::{
    identity::ShotId,
    library_open,
    roll_model::{FolderOrder, FolderOrderMethod, MergeLayer},
    roll_view::RollView,
    support::SortMethod,
    ui::{LibraryCounter, MainWindow},
};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

pub(crate) fn facts(
    layer: MergeLayer,
    multiple: bool,
    rank: Option<usize>,
    total: usize,
) -> LibraryCounter {
    let digits = total.to_string().len();
    LibraryCounter {
        order: if !multiple {
            0
        } else if layer.0.is_none() {
            1
        } else {
            2
        },
        text: rank.map_or_else(Default::default, |r| slint::format!("{}/{}", r + 1, total)),
        widest_a: slint::format!("{}/{}", "0".repeat(digits), total),
        widest_b: slint::format!("{}/{}", "8".repeat(digits), total),
    }
}

pub(crate) fn folder_order(app: &MainWindow) -> FolderOrder {
    FolderOrder { method: FolderOrderMethod::from_i32(app.get_roll_folder_order_method()),
        descending: app.get_roll_folder_order_desc() }
}

pub(crate) fn layer(merged: bool) -> MergeLayer {
    if merged {
        MergeLayer::default()
    } else {
        MergeLayer(None)
    }
}

pub(crate) fn publish_list(app: &MainWindow, id: Option<ShotId>) {
    if let Some(open) = library_open::session() {
        app.set_list_counter(open.borrow().counter(id));
        app.set_list_timeline(open.borrow().timeline_installed());
    }
}

pub(crate) fn wire(
    app: &MainWindow,
    view: &Rc<RefCell<RollView>>,
    current: impl Fn() -> Option<ShotId> + 'static,
) {
    if let Some(open) = library_open::session() {
        let mut open = open.borrow_mut();
        open.prefer_order(layer(app.get_roll_merge_by_time()));
        open.prefer_folder_order(folder_order(app));
    }
    let current = Rc::new(current);
    let (folder_window, folder_view, folder_current) = (app.as_weak(), view.clone(), current.clone());
    app.on_pick_folder_order(move |method, descending| {
        let _t = crate::late_frames::callback("folder_order_pick");
        let Some(app) = folder_window.upgrade() else { return };
        if !app.get_folder_order_shown() || !(0..=2).contains(&method) { return; }
        let order = FolderOrder { method: FolderOrderMethod::from_i32(method), descending };
        if folder_order(&app) == order { return; }
        app.set_roll_folder_order_method(method);
        app.set_roll_folder_order_desc(descending);
        let open = library_open::session();
        let photo = open.as_ref().and_then(|session| {
            let mut opening = session.borrow_mut();
            opening.prefer_folder_order(order);
            if opening.timeline_origin() { return None; }
            opening.order_target(if app.get_library_list() { folder_current() } else { None })
        });
        let shared = folder_view.borrow_mut().sort_folders(&app, order, photo.is_some());
        if let (Some(open), Some(photo)) = (open, photo) {
            open.borrow_mut().switch_order(layer(app.get_roll_merge_by_time()), photo, shared);
        }
    });
    let (window, view) = (app.as_weak(), view.clone());
    app.on_pick_library_order(move |pick| {
        let Some(app) = window.upgrade() else { return };
        let merged = match pick {
            1 => false,
            2 => true,
            _ => return,
        };
        if app.get_order_in_use() == 0 || app.get_roll_merge_by_time() == merged {
            return;
        }
        app.set_roll_merge_by_time(merged);
        let layer = layer(merged);
        let open = library_open::session();
        let photo = open.as_ref().and_then(|s| {
            let mut opening = s.borrow_mut();
            opening.prefer_order(layer);
            opening.order_target(if app.get_library_list() {
                current()
            } else {
                None
            })
        });
        let shared = view.borrow_mut().switch_order(&app, layer, photo.is_some());
        if let (Some(open), Some(photo)) = (open, photo) {
            open.borrow_mut().switch_order(layer, photo, shared);
        }
    });
}

/// Reuse the same worker publication for the roll and a photo list opened from it.
pub(crate) fn sort_library(app: &MainWindow, view: &mut RollView, current: Option<ShotId>,
    sort: crate::roll_model::PhotoSort) {
    let open = library_open::session();
    let photo = open.as_ref().and_then(|s| {
        let opening = s.borrow();
        (opening.timeline_origin() == app.get_date_sort_only()).then(|| opening.order_target(current)).flatten()
    });
    let shared = view.sort_photos(app, sort, photo.is_some());
    if let (Some(open), Some(photo)) = (open, photo) {
        open.borrow_mut().switch_sort(layer(app.get_roll_merge_by_time()), Some(sort), photo, shared);
    }
}

/// A list can be standing in a child when its owner changes the top folder's sort.
pub(crate) fn remember_root(root: &std::path::Path, spec: String, cap: usize, journal: bool,
    folders: &crate::folder_table::FolderTable, lru: &mut Vec<(String, String)>,
    enqueue: impl FnOnce(&std::path::Path, Vec<u8>) -> std::io::Result<()>) {
    if cap == 0 { return; }
    let spelling = root.to_string_lossy();
    let row = folders.row_of(crate::identity::FolderIx::of(&spelling));
    let mut attrs = row.as_ref().map(|r| r.attrs.borrow().clone()).unwrap_or_default();
    let journal = journal || row.as_ref().is_some_and(|r| r.had_file.get());
    crate::support::remember_sort(cap, journal, &mut attrs, lru, &spelling, spec);
    if journal {
        if let Some(row) = row {
            row.attrs.borrow_mut().sort.clone_from(&attrs.sort);
            if Rc::ptr_eq(&row, &folders.row()) && library_open::recording_allowed() {
                // The ordinary review flush includes live edits that may still be waiting for its quiet point.
                return;
            }
        }
        // Patch only the sort on the top folder's complete review state, including a queued save.
        // The photos in the installed window can belong to several other folders.
        if let crate::review_peek::ReviewPeek::Known { mut snapshot, .. } = crate::review_peek::review_peek(root) {
            snapshot.attrs.sort = attrs.sort;
            if let Err(err) = crate::support::save_selection_via(root, &snapshot.photos, &snapshot.rotations,
                &snapshot.attrs, enqueue) {
                crate::support::log_event(&format!("library: could not save the top folder sort ({err})"));
            }
        }
    }
}

pub(crate) fn wire_sort(app: &MainWindow, pick: Rc<dyn Fn(SortMethod, bool)>) {
    let window = app.as_weak();
    let apply = move |method: Option<i32>, direction: Option<bool>| {
        let Some(app) = window.upgrade() else { return };
        if app.get_opening_photo() || app.get_applying_rotations() {
            return;
        }
        if app.get_ordinary_sort_enabled() && !library_open::permit(library_open::WriteAction::FolderSettings) {
            return;
        }
        if app.get_date_sort_only() && method.is_some_and(|m| !(1..=3).contains(&m)) { return; }
        pick(
            SortMethod::from_i32(method.unwrap_or_else(|| app.get_shown_sort_method())),
            direction.unwrap_or_else(|| app.get_shown_sort_desc()),
        );
    };
    let method = apply.clone();
    app.on_sort_pick(move |m| {
        let _t = crate::late_frames::callback("sort_pick");
        method(Some(m), None)
    });
    app.on_sort_dir_pick(move |desc| {
        let _t = crate::late_frames::callback("sort_direction_pick");
        apply(None, Some(desc))
    });
}
