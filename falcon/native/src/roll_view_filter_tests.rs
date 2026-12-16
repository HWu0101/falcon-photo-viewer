//! The Library obeys Settings, LIBRARY, "Leave out helper folders and system files" (the window's `roll-hide-helpers`):
//! the roll's view tells its model when the value changes. What the model leaves out is the model's own rule and has
//! its own rows (`roll_model/tests.rs`); this file pins the join. A child module of `roll_view_tests.rs`.

use super::*;

/// The parent's generated tree with its FIRST shoot marked hidden, as the folder listing of each platform says it
/// (Windows: the hidden attribute; macOS: the hidden flag).
pub(super) struct FirstHidden(pub(super) Arc<Tree>);
impl Lister for FirstHidden {
    fn root(&self, path: &Path) -> RootFacts {
        self.0.root(path)
    }
    fn list(&self, path: &Path, skip: &[&str], cancelled: &(dyn Fn() -> bool + Sync)) -> io::Result<WalkListing> {
        let mut listing = self.0.list(path, skip, cancelled)?;
        if let Some(first) = listing.subdirs.first_mut() {
            first.attrs = 0x12;
            first.st_flags = 0x8000;
        }
        Ok(listing)
    }
}

/// THE OPTION REACHES THE ROLL. Three shoots of 40 photos, the first hidden. Off (the default): all 120 are in the roll.
/// Switched on while the Library is shown: the hidden shoot's 40 leave, the roll holds 80 in two slices. Switched off
/// again: 120. And a Library opened with the option already on starts without them.
///
/// FALSIFIER (`roll_view.rs`, `frame`): take the `s.model.filter(hide)` call away (the roll keeps 120 photos and the
/// wait for 80 runs out); start a session with `hide: app.get_roll_hide_helpers()` instead of `false` (a Library opened
/// with the option on never tells its model: 120).
#[test]
fn the_settings_option_leaves_a_hidden_folder_out_of_the_roll_and_takes_it_back() {
    let app = boot(1280.0, 800.0);
    let tree = Tree::new(vec!["a".into(), "b".into(), "c".into()], 40, None);
    let over = |app: &ui::MainWindow| {
        let t = Arc::new(FirstHidden(tree.clone()));
        RollView::with(app, Box::new(move |root, width, size| RollModel::start(t.clone(), root, app_walk_config(), width, size)), None)
    };
    assert!(!app.get_roll_hide_helpers(), "the option is off at the start");
    let mut view = over(&app);
    library(&app, true);
    until(&app, &mut view, 120, true);
    assert_eq!(view.snapshot().unwrap().order.slices.len(), 3, "off: every shoot is a slice");
    app.set_roll_hide_helpers(true);
    until(&app, &mut view, 80, true);
    assert_eq!(view.snapshot().unwrap().order.slices.len(), 2, "on: the hidden shoot is not a slice");
    app.set_roll_hide_helpers(false);
    until(&app, &mut view, 120, true);
    // A Library opened with the option already on.
    library(&app, false);
    view.frame(&app, Some(Path::new("R")));
    app.set_roll_hide_helpers(true);
    let mut view = over(&app);
    library(&app, true);
    until(&app, &mut view, 80, true);
    assert_eq!(view.snapshot().unwrap().order.slices.len(), 2, "opened with the option on: two slices");
}
