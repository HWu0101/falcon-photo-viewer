//! The folder search ignores accents in typed and stored names and highlights the matched letters and
//! their marks in the displayed spelling. Names that distinguish the two Unicode forms use code points.
use super::super::{form::composed, walk::key_on};
use super::*;
use std::time::{Duration, Instant};

/// One name in both forms: joined (é as one character) and separate (e and a combining acute).
struct Forms {
    joined: String,
    separate: String,
}

fn forms(joined: &[char], separate: &[char]) -> Forms {
    let forms = Forms { joined: joined.iter().collect(), separate: separate.iter().collect() };
    assert_ne!(forms.joined.as_bytes(), forms.separate.as_bytes(), "the two forms are different bytes");
    forms
}

const ACUTE: char = '\u{301}';

/// "Élan": the accent at the start.
fn elan() -> Forms {
    forms(&['\u{C9}', 'l', 'a', 'n'], &['E', ACUTE, 'l', 'a', 'n'])
}
/// "Renée": the accent in the middle.
fn renee() -> Forms {
    forms(&['R', 'e', 'n', '\u{E9}', 'e'], &['R', 'e', 'n', 'e', ACUTE, 'e'])
}
/// "Café": the accent at the end.
fn cafe() -> Forms {
    forms(&['C', 'a', 'f', '\u{E9}'], &['C', 'a', 'f', 'e', ACUTE])
}

/// Typed joined against stored separate and the reverse, the accent at the start, in the middle and at
/// the end: found, with the highlight on exactly the matched characters of the name as shown. A name with
/// no accent is matched and highlighted as before. The system's conversion gives the joined form and
/// leaves a joined or plain name as it is.
///
/// FALSIFIER: return the comparison range unchanged from `shown_range`: the stored-separate rows'
/// ranges fail.
#[test]
fn either_form_finds_the_other_and_the_highlight_covers_the_shown_characters() {
    let (elan, renee, cafe) = (elan(), renee(), cafe());
    for name in [&elan, &renee, &cafe] {
        assert_eq!(composed(&name.separate), name.joined);
        assert!(matches!(composed(&name.joined), std::borrow::Cow::Borrowed(_)), "already joined");
    }
    assert!(matches!(composed("Green Lake"), std::borrow::Cow::Borrowed(_)));
    // (stored name, typed text, expected group, expected highlight in the stored name's characters)
    let rows: [(&str, String, Group, std::ops::Range<usize>); 14] = [
        // Typed joined, stored separate: the accent mark is highlighted with its letter.
        (elan.separate.as_str(), elan.joined[..3].to_string(), Group::Start, 0..3), // "Él" → E, mark, l
        (renee.separate.as_str(), renee.joined[2..5].to_string(), Group::Inside, 2..5), // "né" → n, e, mark
        (cafe.separate.as_str(), cafe.joined.to_lowercase(), Group::Start, 0..5), // "café" → all five
        (cafe.separate.as_str(), "\u{E9}".into(), Group::Inside, 3..5), // "é" alone
        (renee.separate.as_str(), "e".into(), Group::Inside, 1..2), // the first e
        (elan.separate.as_str(), "lan".into(), Group::Inside, 2..5),
        // Typed separate, stored joined: the shown name's own characters.
        (elan.joined.as_str(), elan.separate[..4].to_string(), Group::Start, 0..2), // "E" mark "l" → É, l
        (renee.joined.as_str(), ['n', 'e', ACUTE].iter().collect(), Group::Inside, 2..4),
        (cafe.joined.as_str(), cafe.separate.to_uppercase(), Group::Start, 0..4),
        (cafe.joined.as_str(), ['e', ACUTE].iter().collect(), Group::Inside, 3..4),
        // Both separate: still the shown characters.
        (cafe.separate.as_str(), cafe.separate.clone(), Group::Start, 0..5),
        (renee.separate.as_str(), ['e', ACUTE, 'e'].iter().collect(), Group::Inside, 3..6),
        // No accent: as before.
        ("Green Lake", "en La".into(), Group::Inside, 3..8),
        ("ScAn CAN", "can".into(), Group::Word, 1..4),
    ];
    for (stored, typed, group, highlight) in rows {
        assert_eq!(
            name_match(stored, &comparable(&typed)),
            Some((group, highlight)),
            "stored {:?}, typed {:?}",
            stored.escape_unicode().to_string(),
            typed.escape_unicode().to_string()
        );
    }
    assert_eq!(comparable("Green Lake"), fold("Green Lake"));
}

// FALSIFIER: compare in the joined form with accents intact.
#[test]
fn plain_lowercase_finds_a_joined_accent() {
    assert_eq!(name_match(&cafe().joined, &comparable("cafe")), Some((Group::Start, 0..4)));
}

// FALSIFIER: compare in the joined form with accents intact, or end the highlight before the mark.
#[test]
fn plain_lowercase_finds_a_separate_accent_and_highlights_it() {
    assert_eq!(name_match(&cafe().separate, &comparable("cafe")), Some((Group::Start, 0..5)));
    assert_eq!(name_match(&renee().separate, &comparable("nee")), Some((Group::Inside, 2..6)));
    assert_eq!(name_match("e\u{301}\u{327}lan", &comparable("e")), Some((Group::Start, 0..3)));
}

// FALSIFIER: compare in the joined form with accents intact.
#[test]
fn plain_uppercase_finds_both_accent_forms() {
    let cafe = cafe();
    assert_eq!(name_match(&cafe.joined, &comparable("CAFE")), Some((Group::Start, 0..4)));
    assert_eq!(name_match(&cafe.separate, &comparable("CAFE")), Some((Group::Start, 0..5)));
}

// FALSIFIER: keep the typed accent in the comparison.
#[test]
fn a_typed_accent_finds_the_plain_name() {
    assert_eq!(name_match("cafe", &comparable(&cafe().joined.to_lowercase())), Some((Group::Start, 0..4)));
    assert_eq!(name_match("Renee", &comparable(&renee().joined)), Some((Group::Start, 0..5)));
}

#[test]
fn canonical_marks_are_ignored_and_unaccented_syllables_stay_joined() {
    // The same canonical-mark rule applies to Japanese kana. Hangul vowels and consonants
    // are letters, so the original joined-form match still covers the entire syllable.
    assert_eq!(name_match("\u{304C}", &comparable("\u{304B}")), Some((Group::Start, 0..1)));
    assert_eq!(name_match("\u{304B}\u{3099}", &comparable("\u{304B}")), Some((Group::Start, 0..2)));
    assert_eq!(name_match("\u{1100}\u{1161}", &comparable("\u{AC00}")), Some((Group::Start, 0..2)));
    assert_eq!(name_match("\u{AC00}", &comparable("\u{1100}")), None);
}

fn settled(index: &mut Index) -> Arc<Snapshot> {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(snapshot) = index.poll() {
            if !index.pending() {
                return snapshot;
            }
        }
        assert!(Instant::now() < until, "search did not settle");
        std::thread::yield_now();
    }
}

/// The search itself: a typed accent matches both spellings of a parent, and the result shows the
/// stored name and highlight with its separate accent mark.
///
/// FALSIFIERS: keeping the parent's accent in the comparison finds only one folder. Returning
/// the comparison range unchanged highlights four characters when five are shown.
#[test]
fn the_search_finds_a_folder_stored_in_the_other_form() {
    let (elan, cafe) = (elan(), cafe());
    let stored = format!("root/{}/Canon", elan.separate);
    let mut index = Index::new();
    index.configure(&format!("{}/can", elan.joined.to_lowercase()), None, vec![Root::subtree("root")]);
    index.add(vec![Item::named(PathBuf::from(&stored)), Item::named(PathBuf::from("root/Elan/Canon"))]);
    let snapshot = settled(&mut index);
    assert_eq!(snapshot.len(), 2);
    assert!(snapshot.iter().any(|hit| hit.item.folder.path == Path::new(&stored)), "the stored bytes, unchanged");

    let mut index = Index::new();
    index.configure("cafe", None, vec![Root::subtree("root")]);
    index.add(vec![Item::named(PathBuf::from(format!("root/{}", cafe.separate)))]);
    let snapshot = settled(&mut index);
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].item.folder.name, cafe.separate, "shown by its stored bytes");
    assert_eq!(snapshot[0].emphasis, 0..5);
}

/// `folder_key`: on a Mac the two forms of one folder are one key and the case still counts; on Windows
/// the case does not count and the forms stay apart, as before.
///
/// FALSIFIER: the Mac's key as the stored bytes (`path.to_owned()`): the first row reds.
#[test]
fn a_folder_key_on_a_mac_is_the_same_for_both_forms() {
    let cafe = cafe();
    let joined = PathBuf::from(format!("/Volumes/Card/{}", cafe.joined));
    let separate = PathBuf::from(format!("/Volumes/Card/{}", cafe.separate));
    assert_eq!(key_on(&joined, false), key_on(&separate, false), "Mac: the two forms are one folder");
    assert_ne!(key_on(Path::new("/a/Card"), false), key_on(Path::new("/a/card"), false), "Mac: the case counts");
    assert_ne!(key_on(&joined, true), key_on(&separate, true), "Windows: the forms stay apart");
    assert_eq!(key_on(Path::new("/a/Card"), true), key_on(Path::new("/a/CARD"), true), "Windows: the case does not count");
}
