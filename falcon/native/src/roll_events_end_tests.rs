//! The explicit sibling controls replace the old once-per-run end toast.
use super::*;

/// Calling show_button_toast for EndOfList overwrites the existing notice.
#[test]
fn sibling_controls_replace_the_old_end_notice() {
    let app = crate::test_rig::bare();
    let (counted, left) = (Cell::new(true), Cell::new(123));
    app.set_toast_text("kept".into());
    tick(&app, vec![WindowEvent::EndOfList], &counted, &left);
    assert_eq!(app.get_toast_text().as_str(), "kept");
    assert_eq!(left.get(), 123);
}
