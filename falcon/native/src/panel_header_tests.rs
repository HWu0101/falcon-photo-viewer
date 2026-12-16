//! The panel title row, `PanelHeader` (ui/panels.slint; the clean-up, step 1.4 g, 23 November 2026): each value of its
//! declared options, on a probe window (`tests/fixtures/panel_header_probe.slint`) driven with real pointer events: the
//! title cell's four leads, its two tiers, a lead that hugs its text or fills its cell, a dismiss button that takes the
//! pointer or lets it pass, and `hot`. What the real panels' rows do with them (the hosts' gates, presses and pictures)
//! is held by the rows that name `rawhdr`, `infohdr` and `fxhdr` (`tipgeom_info_develop_tests.rs`, `glass_wire_tests.rs`,
//! `drag_gate_tests.rs`) and by the glass pictures lane (`platform-tests/stage_look_glasspics.rs`). Each row names the
//! edit that makes it fail. Mounted from `float_gap_tests.rs` (the corner surfaces).

use std::cell::Cell;
use std::rc::Rc;

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

use crate::test_rig::backend;

slint::slint! {
    import { PanelHeaderProbe } from "../tests/fixtures/panel_header_probe.slint";
    import { HeaderLead, HeaderTier } from "../ui/panels.slint";
    import { Gesture } from "../ui/theme.slint";
    export { PanelHeaderProbe, HeaderLead, HeaderTier, Gesture }
}

/// The row's middle height; a height off the row.
const ROW: f32 = 14.0;
const OFF: f32 = 100.0;
/// The middle of the dismiss button (the 300 px row's last 28 px) and of the host's extra (28 px, 8 px left of it).
const DISMISS: f32 = 286.0;
const EXTRA: f32 = 250.0;

/// A probe whose title cell is `lead`.
fn probe(lead: HeaderLead) -> PanelHeaderProbe {
    backend();
    let p = PanelHeaderProbe::new().expect("the title row's probe");
    p.window().set_size(slint::LogicalSize::new(400.0, 200.0));
    p.set_lead(lead);
    p
}

fn to(p: &PanelHeaderProbe, x: f32, y: f32) {
    p.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
}

fn press(p: &PanelHeaderProbe, x: f32, y: f32) {
    p.window().dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(x, y), button: PointerEventButton::Left });
}

fn release(p: &PanelHeaderProbe, x: f32, y: f32) {
    p.window().dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(x, y), button: PointerEventButton::Left });
}

/// The pointer comes to (`x`, `y`), presses and releases there, and leaves the row.
fn click(p: &PanelHeaderProbe, x: f32, y: f32) {
    to(p, x, y);
    press(p, x, y);
    release(p, x, y);
    to(p, x, OFF);
}

/// Is the pointer on the lead at `x` on the row? (It comes from off the row, so its arrival is reported, and leaves.)
fn on_lead(p: &PanelHeaderProbe, x: f32) -> bool {
    to(p, x, OFF);
    to(p, x, ROW);
    let on = p.get_lead_hover();
    to(p, x, OFF);
    on
}

/// LEAD `plain` (the big panels' title): the title text alone, no pointer surface.
///
/// FALSIFIER (panels.slint, `PanelHeader`): mount the lead's cell for the plain lead too (`if true : Rectangle`) and
/// the title's text not (`if false : phtitle`), and the pointer on the plain title is reported.
#[test]
fn the_plain_lead_is_the_title_alone_and_takes_no_pointer() {
    let p = probe(HeaderLead::Plain);
    to(&p, 5.0, ROW);
    assert!(!p.get_lead_hover() && !p.get_hot(), "the pointer on a plain title: no lead to report it, the row not hot");
    click(&p, 5.0, ROW);
    assert_eq!(p.get_clicks(), 0, "a plain title takes no press");
}

/// LEAD `hover` (the develop panel's colour chip): it reports the pointer and calls nothing on a press.
///
/// FALSIFIER: drop the `if (root.lead == HeaderLead.click)` around `root.lead-clicked();` in the lead's `clicked` arm,
/// and a press on the chip calls `lead-clicked`.
#[test]
fn the_hover_lead_reports_the_pointer_and_calls_nothing_on_a_press() {
    let p = probe(HeaderLead::Hover);
    to(&p, 5.0, ROW);
    assert!(p.get_lead_hover() && p.get_hot(), "the pointer on the text: the lead reports it, the row is hot");
    to(&p, 5.0, OFF);
    assert!(!p.get_lead_hover() && !p.get_hot(), "off the row: neither");
    click(&p, 5.0, ROW);
    assert_eq!((p.get_clicks(), p.get_presses(), p.get_releases()), (0, 0, 0), "a press on a hover lead calls nothing");
}

/// LEAD `click` (the info panel's name): one call a click; with `lead-live` false the press and the pointer pass.
///
/// FALSIFIER: the lead's touch area `enabled: true;` (not `root.lead-live`), and a press while not live still calls.
#[test]
fn the_click_lead_calls_once_a_click_and_lets_the_pointer_pass_while_not_live() {
    let p = probe(HeaderLead::Click);
    click(&p, 5.0, ROW);
    assert_eq!((p.get_clicks(), p.get_presses()), (1, 0), "one click, one call, and no drag");
    p.set_live(false);
    click(&p, 5.0, ROW);
    assert_eq!(p.get_clicks(), 1, "not live: the press passes through");
    to(&p, 5.0, ROW);
    assert!(!p.get_lead_hover() && !p.get_hot(), "…and the pointer is not reported");
}

/// LEAD `drag` (the floating panel's name): the press, each move by the pointer's travel left to apply (the row moves
/// with what `drag-by` said, as the floating panel does), the release; the press and every move tell the publish gate.
///
/// FALSIFIER: `root.drag-by(self.mouse-x, self.mouse-y);` (the pointer's place in the row, not its travel since the
/// press), and the first move is said as 70 px, not 30.
#[test]
fn the_drag_lead_says_the_press_each_move_and_the_release_and_tells_the_gate() {
    let p = probe(HeaderLead::Drag);
    let told = Rc::new(Cell::new(0));
    let t = told.clone();
    p.global::<Gesture>().on_input(move || t.set(t.get() + 1));
    to(&p, 40.0, ROW);
    press(&p, 40.0, ROW);
    assert_eq!((p.get_presses(), told.get()), (1, 1), "the press: said, and the gate told");
    to(&p, 70.0, 24.0);
    assert_eq!((p.get_dragged_x(), p.get_dragged_y()), (30.0, 10.0), "the first move: the pointer's travel");
    to(&p, 90.0, 29.0);
    assert_eq!((p.get_dragged_x(), p.get_dragged_y()), (50.0, 15.0), "the second: the row moved with the first, so only the rest is added");
    assert_eq!(told.get(), 3, "each move tells the gate");
    release(&p, 90.0, 29.0);
    assert_eq!((p.get_releases(), p.get_clicks()), (1, 0), "the release: said, and no click");
}

/// TIER `title` and `chip`: a lead that hugs its text ends where the title's text ends in that tier's font (15 px at
/// 600 for the title, 11 px at 400 for the chip).
///
/// FALSIFIER: the lead's text in the chip tier at `Theme.title-size` (not `Theme.font-sm`), and the chip's lead runs on
/// to where the title's would end.
#[test]
fn the_title_tier_is_the_titles_text_and_the_chip_tier_the_small_text() {
    let p = probe(HeaderLead::Hover);
    let (title, chip) = (p.get_title_w(), p.get_chip_w());
    assert!(title > chip + 12.0 && title < 200.0, "premise: the title's text is wider than the chip's ({title}, {chip})");
    assert!(on_lead(&p, chip + 4.0) && !on_lead(&p, title + 4.0), "the title tier: the lead hugs the text in the title's font");
    p.set_tier(HeaderTier::Chip);
    assert!(on_lead(&p, chip - 4.0) && !on_lead(&p, chip + 4.0), "the chip tier: the lead hugs the text in the chip's font");
}

/// `lead-hugs`: true (the default; the chip and the name) = the lead ends with its text; false (the floating panel's
/// drag handle) = it fills the cell up to the host's extras.
///
/// FALSIFIER: the lead's touch area `width: min(phname.preferred-width, parent.width);` whatever `lead-hugs` says, and
/// past the text the cell takes no pointer.
#[test]
fn a_hugging_lead_ends_with_its_text_and_another_fills_its_cell() {
    let p = probe(HeaderLead::Hover);
    let past = p.get_title_w() + 12.0;
    assert!(!on_lead(&p, past), "hugging: past the text's end the pointer is not on the lead");
    p.set_hugs(false);
    assert!(on_lead(&p, past), "filling the cell: it is");
}

/// `dismiss-live`: true (the default) = the dismiss button takes the press; false = the press and the pointer pass.
///
/// FALSIFIER: drop `hit: root.dismiss-live;` from `phclose`, and a press while not live still dismisses.
#[test]
fn a_live_dismiss_button_takes_the_press_and_one_not_live_lets_it_pass() {
    let p = probe(HeaderLead::Plain);
    click(&p, DISMISS, ROW);
    assert_eq!(p.get_dismisses(), 1, "live: one press, one dismiss");
    p.set_dismiss_live(false);
    click(&p, DISMISS, ROW);
    assert_eq!(p.get_dismisses(), 1, "not live: the press passes through");
    to(&p, DISMISS, ROW);
    assert!(!p.get_hot(), "…and the row is not hot there");
}

/// `hot`: the pointer on the lead or on the dismiss button, and nowhere else (the host's extras are named in the host's
/// own hover list; the cell past a hugging text is not the lead).
///
/// FALSIFIER: `hot: root.lead-hover;` (the dismiss button dropped), and the row is not hot on its dismiss button.
#[test]
fn the_row_is_hot_on_its_lead_and_its_dismiss_button_and_nowhere_else() {
    let p = probe(HeaderLead::Click);
    to(&p, 5.0, ROW);
    assert!(p.get_hot(), "on the lead");
    to(&p, 5.0, OFF);
    assert!(!p.get_hot(), "off the row");
    to(&p, DISMISS, ROW);
    assert!(p.get_hot(), "on the dismiss button");
    to(&p, EXTRA, ROW);
    assert!(!p.get_hot(), "on the host's extra");
    to(&p, p.get_title_w() + 12.0, ROW);
    assert!(!p.get_hot(), "on the cell past a hugging text");
}
