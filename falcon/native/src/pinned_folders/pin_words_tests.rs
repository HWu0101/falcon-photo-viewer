//! THE "+" CARD'S WORDS (30 November 2026; brief `BRIEF-FIX21B-three-things-in-the-library-and-on-the-start-screen.md`,
//! job 1; the owner of the start screen's dashed card: "there should be a pin a folder text here", and where: "1 under the
//! +, decided so no more sketching go implement"). The start screen's rig (`start_screen_tests`): the window on the start
//! screen with nothing pinned, so the "+" stands alone under the Open button.

use super::*;

/// The words "Pin a folder" stand under the plus inside the card, centred across; the plus's arms and the words are one
/// pair centred down in the card (as much room above the arms as under the words); a real press on the words asks for
/// a folder to pin, as a press anywhere on the card does.
///
/// FALSIFIERS (front_page.slint `StartScreen`, each seen red): the `pinwords` Text dropped (no words); the plus's `y`
/// back to `(parent.height - 28px) / 2` (the pair is not centred: the plus stands in the middle with the words under it).
#[test]
fn the_plus_card_says_pin_a_folder_under_the_plus_and_a_press_on_the_words_asks() {
    let s = Scratch::new();
    let rig = Rig::new(&s.store(), 1600.0, 1000.0);
    rig.settle();
    let plus = rect(&find(&rig.app, "StartScreen::plus")[0]);
    let words = find(&rig.app, "StartScreen::pinwords");
    assert_eq!(words.len(), 1, "the card has its words");
    assert_eq!(words[0].accessible_label().unwrap_or_default().as_str(), "Pin a folder", "its words");
    let w = rect(&words[0]);
    let icon = rect(&find(&rig.app, "StartScreen::plusicon")[0]);
    // Across: the words' box is the card's width with its text centred; the plus's box is centred.
    assert!(near(w.0, plus.0) && near(w.2, plus.2), "the words' box spans the card ({w:?} in {plus:?})");
    assert!(near(icon.0 + icon.2 / 2.0, plus.0 + plus.2 / 2.0), "the plus centred across ({icon:?})");
    // Down: the arms (17.5 px, 5.25 px inside the plus's 28 px box), 8 px, the words; the pair centred in the card.
    let arms_top = icon.1 + 5.25;
    assert!(near(w.1, arms_top + 17.5 + 8.0), "the words 8 px under the arms ({w:?}, arms from {arms_top})");
    let (above, below) = (arms_top - plus.1, plus.1 + plus.3 - (w.1 + w.3));
    assert!(near(above, below) && above > 0.0, "the pair centred down: {above} above, {below} below");
    // A real press on the words.
    click(&rig.app, w.0 + w.2 / 2.0, w.1 + w.3 / 2.0);
    assert_eq!(*rig.asked.borrow(), 1, "a press on the words asks for a folder to pin");
}
