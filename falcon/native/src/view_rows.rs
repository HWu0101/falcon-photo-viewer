//! THE ROWS OF THE VIEW OF ONE PHOTO, each said once: what Zoom 1:1, Zoom to Fit, the info panel row, Photo Grid,
//! Filmstrip, Immersive, View EXIF and Compare A|B do on the photo the photo view shows.
//!
//! - The Mac's menu bar in the photo view (`frame_control.rs`, its View menu's arms) calls [`act`].
//! - A row pressed while the Library is shown opens a photo in the photo view first and calls [`act`] there once that
//!   photo has landed (`roll_open::at_landing`; the owner, 7 December 2026: "each of the others belongs to the view of
//!   one photo, so choosing it opens the outlined photo in that view and does it there", and "compare simply takes the
//!   user to photo view's compare").
//! - The photo menu's own rows in the photo view call their callbacks straight (`photo_menu::act`), as they always did;
//!   only its info panel row in Falcon's full screen goes through [`act`] (it leaves full screen first).
use crate::ui::MainWindow;

/// A row of the view of one photo.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(any(target_os = "macos", test)), expect(dead_code, reason = "Zoom 1:1, Photo Grid and Filmstrip are rows of the Mac's menu bar alone; every host compiles the one table"))]
pub(crate) enum ViewRow {
    /// Zoom 1:1 (the Mac's View menu).
    ZoomOne,
    /// Zoom to Fit (the Mac's View menu; the photo menu's "Zoom to fit").
    ZoomFit,
    /// The info panel row (its words follow the panel's state).
    Info,
    /// Photo Grid (the Mac's View menu).
    Grid,
    /// Filmstrip (the Mac's View menu).
    Film,
    /// "Immersive (fullscreen)" (the photo menu).
    Immersive,
    /// View EXIF (the photo menu): the floating EXIF panel, placed for a right press at this point of the window.
    Exif { x: f32, y: f32 },
    /// Compare A|B (the Mac's View menu; the title bar's Compare button).
    Compare,
}

impl ViewRow {
    /// SWITCHED OFF WHILE THE LIBRARY IS SHOWN: the row of the tile's menu this row is says so (`photo_menu::Row::
    /// off_in_library`, the one list: Zoom to Fit and the info panel row; the owner's order of 13 December 2026).
    pub(crate) fn off_in_library(self) -> bool {
        use crate::photo_menu::Row;
        match self {
            Self::ZoomFit => Row::ZoomToFit.off_in_library(),
            Self::Info => Row::InfoPanel.off_in_library(),
            Self::Immersive => Row::Immersive.off_in_library(),
            Self::Exif { .. } => Row::ViewExif.off_in_library(),
            // No row of the tile's menu: the Mac's View menu and the title bar only.
            Self::ZoomOne | Self::Grid | Self::Film | Self::Compare => false,
        }
    }
}

/// What the row does in the photo view, on the photo shown (`photo`: the photo's place in the photo view's list, read by
/// View EXIF alone; -1 the photo shown), behind the gates the Mac's menu bar always gave these rows there: a dialog, or no
/// photo, does nothing (the zoom rows wait only for the dialogs, `inspection-blocked`). Compare switches the photo
/// view's Compare (`toggle-compare`: A the photo shown, B the next, or the one before at the end).
///
/// IN FALCON'S FULL SCREEN (immersive) the info panel row, Photo Grid and Filmstrip leave it and show their panel, grid
/// or filmstrip; one already shown stays shown (the owner, 13 December 2026, question 9, answer B: "Open the photo, leave
/// full screen, and show the panel, grid or filmstrip (one already shown stays shown)", and "yes" for the photo view's
/// own full screen). A row pressed in the Library's full screen lands here still in it (`roll_open::at_landing`; the
/// info panel row is switched off in the Library). Out of full screen they are the switches they always were.
pub(crate) fn act(app: &MainWindow, row: ViewRow, photo: i32) {
    let (modal, empty, full) = (app.get_modal_open(), app.get_empty_state(), app.get_immersive());
    match row {
        // Compare: the top bar's "1:1" chip's twin; single view: the zoom chip's centre-anchored photo-clicked twin.
        ViewRow::ZoomOne => {
            if !app.get_inspection_blocked() && !empty {
                if app.get_compare() {
                    app.invoke_compare_one_to_one();
                } else {
                    app.invoke_photo_clicked(app.get_stage_w() / 2.0, app.get_stage_h() / 2.0);
                }
            }
        }
        // The "zoom" key's twin (back to Fit).
        ViewRow::ZoomFit => {
            if !app.get_inspection_blocked() && !empty {
                app.invoke_pan_reset();
            }
        }
        // The same `toggle-info-panel` the photo menu's row calls: one body for the panel's three states. That body
        // does nothing in immersive (no info surface mounts there); in immersive the row leaves it first and then
        // shows the panel ([`leave_full_screen`]).
        ViewRow::Info => {
            // Shown already in full screen (open, minimised or not): it stays as it is. Out of full screen: the switch.
            if !modal && !empty && leave_full_screen(app, full) && (!full || !app.get_info_open()) {
                app.invoke_toggle_info_panel();
            }
        }
        // The path pill's and the bottom edge's twins: the welcome closes first, then the switch; in immersive the
        // row leaves it first and shows the grid or the filmstrip, one already shown staying shown.
        ViewRow::Grid => {
            if !modal && !empty && leave_full_screen(app, full) {
                app.set_welcome_open(false);
                app.set_grid_open(full || !app.get_grid_open());
            }
        }
        ViewRow::Film => {
            if !modal && !empty && leave_full_screen(app, full) {
                app.set_welcome_open(false);
                app.set_film_visible(full || !app.get_film_visible());
            }
        }
        ViewRow::Immersive => app.invoke_toggle_fullscreen(),
        ViewRow::Exif { x, y } => app.invoke_float_exif_open(photo, x, y),
        // The "compare" key's twin (fewer than two photos: it does nothing inside).
        ViewRow::Compare => {
            if !modal {
                app.invoke_toggle_compare();
            }
        }
    }
}

/// Leaves Falcon's full screen when `full` (it is on), the way Escape leaves it (`exit-immersive`, whose handler owns
/// the window's geometry): `true` when the row may go on, `false` when the exit was refused (on a Mac while its own
/// full screen is still moving in or out), and then the row does nothing, to be pressed again.
fn leave_full_screen(app: &MainWindow, full: bool) -> bool {
    !full || app.invoke_exit_immersive()
}
