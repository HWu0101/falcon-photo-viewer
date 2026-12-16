//! Mac Library Recover decisions with simulated disk answers on every host.
use super::*;
use std::cell::Cell;

// Darwin's `<sys/errno.h>` numbers, as the exclusive rename leaves them.
const EEXIST: i32 = 17;
const EINVAL: i32 = 22;
const ENOTSUP: i32 = 45;
const EIO: i32 = 5;
const EACCES: i32 = 13;

/// What `move_back` answered, and which of the disk's questions it asked.
fn decide(exclusive: Result<(), i32>, free: Option<bool>, plain_works: bool) -> (RestoreStatus, bool, bool) {
    let asked_free = Cell::new(false);
    let renamed = Cell::new(false);
    let status = move_back(
        || exclusive,
        || {
            asked_free.set(true);
            free
        },
        || {
            renamed.set(true);
            plain_works
        },
    );
    (status, asked_free.get(), renamed.get())
}

/// A card's volume has no exclusive rename. With the original place free the file goes back by a plain
/// rename; with the place taken nothing is moved and the answer is "occupied", as today. Every other answer
/// of the exclusive rename keeps today's outcome, and none of them asks about the original place or renames.
///
/// FALSIFIER: no plain rename after "not supported" (`Some(true) if false && plain()`): the first row reds
/// (`Refused` for `Returned`). Drop the look at the original place (rename at once): the "taken" row reds.
#[test]
fn each_answer_of_the_exclusive_rename_leads_to_its_step() {
    for unsupported in [ENOTSUP, EINVAL] {
        assert_eq!(
            decide(Err(unsupported), Some(true), true),
            (RestoreStatus::Returned, true, true),
            "errno {unsupported}, the place free: the plain rename brings it back"
        );
        assert_eq!(
            decide(Err(unsupported), Some(false), true),
            (RestoreStatus::Occupied, true, false),
            "errno {unsupported}, the place taken: never replaced"
        );
        assert_eq!(
            decide(Err(unsupported), None, true),
            (RestoreStatus::Refused, true, false),
            "errno {unsupported}, the disk cannot tell: nothing is moved"
        );
        assert_eq!(
            decide(Err(unsupported), Some(true), false),
            (RestoreStatus::Refused, true, true),
            "errno {unsupported}, the plain rename fails"
        );
    }
    // The other answers, as before.
    assert_eq!(decide(Ok(()), Some(true), true), (RestoreStatus::Returned, false, false));
    assert_eq!(decide(Err(EEXIST), Some(true), true), (RestoreStatus::Occupied, false, false), "already exists");
    assert_eq!(
        decide(Err(DARWIN_ENOTEMPTY), Some(true), true),
        (RestoreStatus::Occupied, false, false),
        "a folder holds the place"
    );
    for other in [EIO, EACCES, 0] {
        assert_eq!(decide(Err(other), Some(true), true), (RestoreStatus::Refused, false, false), "errno {other}");
    }
}

#[test]
fn any_regular_file_at_the_recorded_trash_path_can_return() {
    use std::io::ErrorKind::{NotFound, PermissionDenied};
    let unexpected = || panic!("only a missing entry needs a parent check");
    assert_eq!(check_trash_entry(Ok(true), unexpected), Ok(()));
    assert_eq!(check_trash_entry(Ok(false), unexpected), Err(RestoreStatus::Missing));
    assert_eq!(check_trash_entry(Err(NotFound), || true), Err(RestoreStatus::Missing));
    assert_eq!(check_trash_entry(Err(NotFound), || false), Err(RestoreStatus::Refused));
    assert_eq!(check_trash_entry(Err(PermissionDenied), unexpected), Err(RestoreStatus::Refused));
}
