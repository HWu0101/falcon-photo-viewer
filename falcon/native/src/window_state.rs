//! Window handles shared by feature wiring and the timer. Each mutable value keeps its
//! original borrowing or locking boundary. Frame borrows the already-upgraded window.

use crate::*;

#[derive(Clone)]
pub(crate) struct Shared(Rc<WindowState>);

impl Shared {
    /// For callbacks stored by a feature in this same window.
    pub(crate) fn downgrade(&self) -> std::rc::Weak<WindowState> {
        Rc::downgrade(&self.0)
    }

    pub(crate) fn new(state: WindowState) -> Self {
        Self(Rc::new(state))
    }
}

impl std::ops::Deref for Shared {
    type Target = WindowState;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}


pub(crate) struct WindowState {
    pub folder_facts: folder_facts::FolderFacts,
    pub pinned: Rc<RefCell<pinned_folders::screen::State>>,
    pub photos: Photos,
    pub thumbnails: Thumbnails,
    pub review_selection: Rc<review_selection::State>,
    pub transfers: transfers::State,
    pub about: about::State,
    pub window_chrome: window_chrome::State,
    pub display_colour: display_colour::State,
    pub export_editor: export_editor::State,
    pub clipboard: clipboard::State,
    pub filmstrip: filmstrip::State,
    pub folder_grid: folder_grid::State,
    pub keyboard: keyboard::State,
    pub photo_marks: photo_marks::State,
    pub comparison: comparison::State,
    pub photo_details: photo_details::State,
    pub file_associations: file_associations::State,
    pub notices: Rc<operation_notices::State>,
    pub folder_opening: folder_opening::State,
    // Owned by the files group.
    pub act_seq: Rc<Cell<u64>>,
    pub rotation: rotation_controls::State,
    pub navigation: navigation::State,
    pub delete_recover: delete_recover::State,
    pub library: library_bridge::State,
    pub browse_limits: browse_limits::State,
    pub render: window_render::State,
    pub glass: window_glass::State,
    pub settings_quit: settings_quit::State,
    pub frame_control: frame_control::State,
    pub confirm_dialog: Rc<confirm_dialog::State>,
}

pub(crate) struct Photos {
    pub shots: Arc<Mutex<identity::LiveList>>,
    pub folders: Rc<folder_table::FolderTable>,
    pub current: Rc<RefCell<usize>>,
    pub len: Arc<AtomicUsize>,
    pub review: Rc<review_store::ReviewStore>,
    pub rot: Rc<RotState>,
    // off-thread EXIF + source-dimension state (E: don't block the tick on file I/O). v0.9.4 (§66/P4a):
    // ONE per-shot-metadata handle into the tick (was 8: wb_cache_t, wb_requested_t, exif_cache_t,
    // exif_requested_t, exif_built_t, dims_requested_t, shot_gamut_t, cloud_tagged_t). Steps read
    // `&frame.shared.photos.meta.<field>` (wb_cache/wb_requested/exif_cache/exif_requested/exif_retry/exif_built/cs_built/
    // dims_requested/shot_gamut/cloud_tagged). The request CHANNELS (exif/dims/wb _req_tx) stay separate.
    pub meta: Rc<meta::PerShotMeta>,
    pub auto_orient: Arc<AtomicBool>,
}

pub(crate) struct Thumbnails {
    pub fast: Rc<FastTier>,
    pub fast_gen: Rc<Cell<u64>>,
    pub film: Rc<Film>,
    pub thumb_gen: Rc<Cell<u64>>,
    pub request: Sender<support::ThumbReq>,
}

pub(crate) struct Frame<'a> {
    pub app: &'a MainWindow,
    pub shared: &'a Shared,
}

/// The list and position sampled by the timer after processing folder changes and navigation.
pub(crate) struct View<'a> {
    pub current: usize,
    pub len: usize,
    pub generation: u64,
    pub shots: &'a [Shot],
}
