//! A DRIVE OR CARD MOUNTED OR UNMOUNTED ON A MAC (the owner, 7 December 2026, of "Pinned folders do not notice a drive
//! or card being plugged in or pulled out (the fault you reported on Windows on 1 December, fixed for Windows only)":
//! "fix all 6"). The Mac's mount observer tells `roll_volumes::mounts_changed` on whichever thread the system calls it;
//! the interface thread listens (`roll_volumes::listen_for_mounts`). Rig test (no window, no GPU), on the pins
//! panel's own stage (`folders_panel_pin_tests.rs`): the start screen shown, the Folders panel open on its pinned list.

use super::*;
use slint::Model;

/// A PINNED FOLDER WHOSE DRIVE IS MOUNTED, THEN UNMOUNTED, WITH THE START SCREEN AND THE PANEL SHOWING: first "not
/// connected" on the start screen's card and in the panel's pinned row; the folder appears (its drive mounted) and
/// nothing tells them until the system's notice comes, on a thread of its own; then the card and the row turn
/// connected on the ticks alone, with no click and no return to the window; the folder goes with a notice of its
/// unmount: "not connected" again.
///
/// FALSIFIER (roll_volumes.rs `mounts_changed`, seen red): it raises the calling thread's own notice instead of the
/// listening threads' (the notice stays on the observer's thread; "the card and the row, connected" not within 20 s).
#[test]
fn a_mount_notice_from_another_thread_rechecks_the_start_screens_card_and_the_panels_pinned_row() {
    crate::roll_volumes::listen_for_mounts();
    let scratch = Scratch::new();
    let drive = scratch.0.join("drive");
    let away = drive.join("archive");
    let s = Stage::new(&scratch, &[&away], None);
    let card = || s.app.get_pinned_folder_cards().row_data(0).filter(|c| c.availability_known);
    let row = || s.list().into_iter().find(|r| r.shape == 0 && r.line.name == "archive");
    let gone = || card().is_some_and(|c| !c.available) && row().is_some_and(|r| r.away);
    s.settle("the card and the row, not connected", &gone);
    std::fs::create_dir_all(&away).unwrap();
    png(&away.join("photo.png"), [30, 60, 90]);
    for _ in 0..30 {
        s.step();
    }
    assert!(gone(), "nothing tells the card or the row before the notice");
    // The system's notice, on a thread of its own: which thread the observer is called on is the system's choice.
    let notice = |removed: Vec<PathBuf>| {
        std::thread::spawn(move || crate::roll_volumes::mounts_changed(removed)).join().unwrap();
    };
    notice(Vec::new());
    s.settle("the card and the row, connected", &|| {
        card().is_some_and(|c| c.available) && row().is_some_and(|r| !r.away && r.line.thumb_valid)
    });
    std::fs::remove_dir_all(&drive).unwrap();
    notice(vec![drive.clone()]);
    s.settle("the card and the row, not connected again", &gone);
    s.close();
}
