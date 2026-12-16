//! A Mac volume's kind from made-up answers of macOS: a memory card in a MacBook's built-in slot answers
//! internal and removable, and is a card (`volume_kind_from_mac`).
use super::volume::{volume_kind_from_mac, MacVolumeAnswers, VolumeKind};

fn kind(local: Option<bool>, internal: Option<bool>, removable: Option<bool>, apple_silicon: bool) -> VolumeKind {
    volume_kind_from_mac(&MacVolumeAnswers { local, internal, removable }, apple_silicon)
}

/// Every combination of local, internal and removable, on Apple silicon and on an Intel Mac. Only a local
/// removable volume changes: it is a card whatever its internal answer. The rest come out as before.
///
/// FALSIFIER: remove the card rule (`(Some(true), _, Some(true)) => CardOrStick`, with the old external-only
/// card row back): the built-in slot's rows read as an internal SSD on Apple silicon and unknown on an
/// Intel Mac, and red.
#[test]
fn a_removable_local_volume_is_a_card_and_every_other_answer_is_as_before() {
    let answers = [None, Some(false), Some(true)];
    for apple_silicon in [true, false] {
        for local in answers {
            for internal in answers {
                for removable in answers {
                    // The rules before the card rule, as they stood on 7 December 2026.
                    let before = match (local, internal, removable) {
                        (Some(false), _, _) => VolumeKind::NetworkShare,
                        (Some(true), Some(true), _) if apple_silicon => VolumeKind::InternalSsd,
                        (Some(true), Some(false), Some(true)) => VolumeKind::CardOrStick,
                        (Some(true), Some(false), Some(false)) => VolumeKind::UsbDisk,
                        _ => VolumeKind::Unknown,
                    };
                    // The card rule: the built-in slot (internal) and an external card reader alike.
                    let expected =
                        if local == Some(true) && removable == Some(true) { VolumeKind::CardOrStick } else { before };
                    assert_eq!(
                        kind(local, internal, removable, apple_silicon),
                        expected,
                        "local {local:?}, internal {internal:?}, removable {removable:?}, Apple silicon {apple_silicon}"
                    );
                }
            }
        }
    }
    // The named cases, spelled out.
    let yes = Some(true);
    let no = Some(false);
    assert_eq!(kind(yes, yes, yes, true), VolumeKind::CardOrStick, "the built-in slot, Apple silicon");
    assert_eq!(kind(yes, yes, yes, false), VolumeKind::CardOrStick, "the built-in slot, an Intel Mac");
    assert_eq!(kind(yes, no, yes, true), VolumeKind::CardOrStick, "an external card reader");
    assert_eq!(kind(yes, yes, no, true), VolumeKind::InternalSsd, "the internal disk, Apple silicon");
    assert_eq!(kind(yes, yes, no, false), VolumeKind::Unknown, "the internal disk, an Intel Mac");
    assert_eq!(kind(yes, no, no, true), VolumeKind::UsbDisk, "an external disk");
    assert_eq!(kind(yes, no, no, false), VolumeKind::UsbDisk, "an external disk, an Intel Mac");
    assert_eq!(kind(no, yes, yes, true), VolumeKind::NetworkShare, "not local");
}
