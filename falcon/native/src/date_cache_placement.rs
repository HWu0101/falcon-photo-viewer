//! The Library's single date-cache placement rule, over counted folders only. No filesystem
//! access: the write worker uses these owners, including existing homes retained after a partial walk.

use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    make: u32,
    keep: u32,
}

impl Limits {
    pub(crate) fn new(make: u32, keep: u32) -> Self { Self { make, keep: keep.max(make) } }
    pub(crate) fn make(self) -> u32 { self.make }
    pub(crate) fn keep(self) -> u32 { self.keep }
}

impl Default for Limits {
    fn default() -> Self { Self::new(12_800, 25_600) }
}

thread_local! {
    // The two counts the Library section's two rows in Settings edit. Loaded once with Settings,
    // then included in every build_settings snapshot, like the other live settings slots. No file
    // operations on change.
    static LIVE_LIMITS: Cell<Limits> = Cell::new(Limits::default());
}

pub(crate) fn limits() -> Limits { LIVE_LIMITS.with(Cell::get) }
pub(crate) fn set_limits(value: Limits) { LIVE_LIMITS.with(|slot| slot.set(value)); }

/// Keep the decimal editors and the current session's limits in step. Publishing limits to a
/// cache capture only changes its atomic settings; the next ordinary write consults them.
pub(crate) fn wire_limits(app: &crate::ui::MainWindow, changed: impl Fn(Limits) + Clone + 'static) {
    use slint::ComponentHandle;
    let publish = |app: &crate::ui::MainWindow, value: Limits| {
        app.set_library_cache_make(value.make().to_string().into());
        app.set_library_cache_keep(value.keep().to_string().into());
    };
    publish(app, limits());
    let weak = app.as_weak();
    let edit = move |text: slint::SharedString, make: bool| {
        let Some(app) = weak.upgrade() else { return };
        let current = limits();
        if let Ok(number) = text.parse::<u32>() {
            let value = if make { Limits::new(number, current.keep()) } else { Limits::new(current.make(), number) };
            set_limits(value);
            changed(value);
        }
        publish(&app, limits());
    };
    let edit_make = edit.clone();
    app.on_set_library_cache_make(move |text| edit_make(text, true));
    app.on_set_library_cache_keep(move |text| edit(text, false));
}

/// One folder in a parent-before-child list. Index 0 is the opened top (parent None); every
/// other folder has one earlier parent. `photos` counts this folder ONLY, RAW+JPEG pairs once,
/// including photos whose dates have not yet been read. No photo names or paths are needed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FolderCount {
    pub(crate) parent: Option<usize>,
    pub(crate) photos: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    Folder(usize),
    /// The first already remembered tree above the opened top, supplied by the caller.
    Above,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FilePlan {
    pub(crate) folder: usize,
    /// All photos assigned here, excluding every deeper KEEP subtree. Not a read-row count.
    pub(crate) photos: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    /// For each input folder, the destination of its own photos. This remains the destination
    /// even when its prospective file has too few photos to be written.
    pub(crate) owners: Vec<Destination>,
    /// KEEP uses whole subtrees before deeper keepers are subtracted, except retained homes
    /// are excluded first: their rows cannot move above their existing file.
    pub(crate) keeps: Vec<bool>,
    /// Eligible files inside the opened tree, in input order. This is not a write/delete command.
    pub(crate) files: Vec<FilePlan>,
    /// Contribution to the existing file above. Its unwalked rows and total are the caller's;
    /// the opened portion alone must not apply MAKE to that already remembered whole tree.
    pub(crate) above_photos: u64,
}

/// D6: nearest KEEP ancestor, otherwise the remembered tree above, otherwise the opened top.
/// A local file is eligible only if its assigned count is strictly above MAKE. Three linear
/// passes, O(folders) memory, no recursion. Invalid trees/count overflow return None.
pub(crate) fn place(folders: &[FolderCount], limits: Limits, remembered_above: bool) -> Option<Placement> {
    place_with_retained(folders, limits, remembered_above, &vec![false; folders.len()])
}

/// The same rule with existing whole-subtree homes that cannot yet be rebased. A true entry
/// MUST name an existing tree file, never a proposed file. Its entire subtree stays there (or
/// in a deeper existing retained home); no new KEEP split is made inside it. Retained counts
/// do not contribute above it. The caller clears retention only with complete row coverage.
#[expect(clippy::nonminimal_bool, reason = "the condition is written as the rule reads; the minimised form would regroup or reorder what is evaluated")]
pub(crate) fn place_with_retained(folders: &[FolderCount], limits: Limits,
    remembered_above: bool, retained: &[bool]) -> Option<Placement> {
    if retained.len() != folders.len() { return None; }
    let mut totals: Vec<u64> = folders.iter().map(|f| f.photos).collect();
    for (i, f) in folders.iter().enumerate() {
        if (i == 0 && f.parent.is_some()) || (i > 0 && !f.parent.is_some_and(|p| p < i)) {
            return None;
        }
    }
    for i in (1..folders.len()).rev() {
        let p = folders[i].parent?;
        if !retained[i] { totals[p] = totals[p].checked_add(totals[i])?; }
    }
    let mut protected = vec![false; folders.len()];
    let mut keeps = vec![false; folders.len()];
    for (i, folder) in folders.iter().enumerate() {
        let inside = folder.parent.is_some_and(|p| protected[p]);
        protected[i] = retained[i] || inside;
        keeps[i] = retained[i] || (!inside && totals[i] > u64::from(limits.keep));
    }
    let mut owners = Vec::with_capacity(folders.len());
    let mut held = vec![0u64; folders.len()];
    let mut above_photos = 0u64;
    for (i, folder) in folders.iter().enumerate() {
        let owner = if keeps[i] {
            Destination::Folder(i)
        } else if let Some(p) = folder.parent {
            owners[p]
        } else if remembered_above {
            Destination::Above
        } else {
            Destination::Folder(i)
        };
        owners.push(owner);
        match owner {
            Destination::Folder(at) => held[at] = held[at].checked_add(folder.photos)?,
            Destination::Above => above_photos = above_photos.checked_add(folder.photos)?,
        }
    }
    let files = held.into_iter().enumerate()
        .filter(|(i, n)| retained[*i] || *n > u64::from(limits.make))
        .map(|(folder, photos)| FilePlan { folder, photos }).collect();
    Some(Placement { owners, keeps, files, above_photos })
}

#[cfg(test)]
#[path = "date_cache_placement_tests.rs"]
mod tests;
