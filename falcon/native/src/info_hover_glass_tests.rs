// The info panel's Flag and Reject under the pointer on the new glass: the owner's pick B of 24 November 2026 ("the
// hover of the flag/reject button on the exif panel is still opaque (dispite that the idle state is
// glass/semitransparent), so show me alternatives of a dark/dense glass/semitransparent for the hover"; on the sketches:
// "B looks good, implement it"). A child of `tipgeom_tests.rs` (its `boot()` and the `GlassRowProbe` fixture, the
// production `CullActionRow`), reached through `use super::*;`.
use super::*;

/// UNDER THE POINTER ON THE NEW GLASS, FLAG AND REJECT ARE SEE-THROUGH (variant B): Flag's face is the accent at 40 %
/// (`Theme.accent-hover-glass`) and Reject's the danger colour at 50 % (`Theme.danger-hover-glass`), with one photo and
/// armed with a selection (the row on its light). Everything else as built: the rest faces, the label and glyph in the
/// plain tone under the pointer, no halo on the light. Off the new glass (`clean` false: legacy blur, a fallback frame,
/// the immersive card) the hover stays the opaque flattens `accent-hover-flat` / `danger-hover-flat`.
///
/// The expected faces are built from `Theme.accent` / `Theme.danger` with the picked alpha bytes (0x66, 0x80), so the
/// row also holds on a transformed gamut, where the two tokens ride the same transform as the accent.
///
/// FALSIFIER: give the glass row the flat hover (BASE), give the off-glass row the glass hover, key the choice on
/// `lit` instead of `clean` (the one-photo glass row reddens), or swap the two alphas.
#[test]
fn flag_and_reject_are_see_through_under_the_pointer_on_the_new_glass() {
    use i_slint_core::input::MouseEvent;
    use i_slint_core::lengths::LogicalPoint;
    let app = boot(); // arms this thread's testing platform for the probe
    let probe = GlassRowProbe::new().expect("the probe");
    let theme = app.global::<ui::Theme>();
    let (accent, danger) = (theme.get_accent(), theme.get_danger());
    let with_alpha = |c: slint::Color, a: u8| slint::Color::from_argb_u8(a, c.red(), c.green(), c.blue());
    let (flag_b, rej_b) = (with_alpha(accent, 0x66), with_alpha(danger, 0x80));
    assert_eq!(theme.get_accent_hover_glass(), flag_b, "accent-hover-glass is the accent at 40 %");
    assert_eq!(theme.get_danger_hover_glass(), rej_b, "danger-hover-glass is the danger colour at 50 %");
    let move_to = |x: f32, y: f32| {
        i_slint_core::window::WindowInner::from_pub(probe.window())
            .process_mouse_input(MouseEvent::Moved { position: LogicalPoint::new(x, y), touch_finger_id: 0 });
    };
    // The pointer on a button: Flag starts at the row's left edge, Reject where the probe reports (the armed labels
    // widen Flag); the row is 26 px tall.
    let on_flag = || move_to(20.0, 13.0);
    let on_reject = || move_to(probe.get_rej_x() + 20.0, 13.0);
    let away = || move_to(410.0, 110.0);
    for (clean, armed) in [(true, false), (true, true), (false, false), (false, true)] {
        let case = format!("clean {clean}, armed {armed}");
        probe.set_clean(clean);
        probe.set_bulk_armed(armed);
        // The info panel lights the armed row only on the glass (`info-row-lit` implies `info-row-clean`).
        probe.set_lit(clean && armed);
        away();
        // At rest: as built.
        let (flag_rest, rej_rest) = if armed && !clean {
            (theme.get_accent_soft_flat(), theme.get_danger_soft_flat())
        } else {
            (theme.get_accent_soft(), theme.get_danger_soft())
        };
        assert_eq!(probe.get_flag_face().color(), flag_rest, "{case}: Flag's rest face as built");
        assert_eq!(probe.get_rej_face().color(), rej_rest, "{case}: Reject's rest face as built");
        let (want_flag, want_rej) = if clean {
            (flag_b, rej_b)
        } else {
            (theme.get_accent_hover_flat(), theme.get_danger_hover_flat())
        };
        // The pointer on Flag.
        on_flag();
        assert_eq!(probe.get_flag_face().color(), want_flag, "{case}: Flag's face under the pointer");
        assert_eq!(probe.get_flag_ink(), accent, "{case}: Flag's label and glyph under the pointer, the plain tone");
        assert_eq!(probe.get_rej_face().color(), rej_rest, "{case}: Reject stays at rest");
        if clean {
            assert_eq!(probe.get_flag_halo().alpha(), 0, "{case}: no halo on the glass");
        }
        away();
        // The pointer on Reject.
        on_reject();
        assert_eq!(probe.get_rej_face().color(), want_rej, "{case}: Reject's face under the pointer");
        assert_eq!(probe.get_rej_ink(), danger, "{case}: Reject's label and glyph under the pointer, the plain tone");
        assert_eq!(probe.get_flag_face().color(), flag_rest, "{case}: Flag stays at rest");
        away();
    }
}
