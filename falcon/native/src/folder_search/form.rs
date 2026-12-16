//! Unicode forms for folder-name matching, path keys and highlights in the original name.
use icu_properties::{
    props::{GeneralCategory, GeneralCategoryGroup},
    CodePointMapData,
};
use std::{
    borrow::Cow,
    ops::Range,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
enum Form {
    Composed,
    Decomposed,
}

/// `text` in the joined form (NFC). Borrowed when unchanged or when the system's conversion fails.
pub(super) fn composed(text: &str) -> Cow<'_, str> {
    normalized(text, Form::Composed).unwrap_or(Cow::Borrowed(text))
}

/// The Mac's path key joins canonical spellings and keeps case and accents distinct.
pub(crate) fn canonical_path(path: &Path) -> PathBuf {
    match path.to_str() {
        Some(text) => composed(text).into_owned().into(),
        None => path.to_owned(),
    }
}

fn normalized(text: &str, form: Form) -> Option<Cow<'_, str>> {
    if text.is_ascii() {
        return Some(Cow::Borrowed(text));
    }
    system_normalized(text, form).map(|normalized| {
        if normalized == text {
            Cow::Borrowed(text)
        } else {
            Cow::Owned(normalized)
        }
    })
}

fn is_mark(c: char) -> bool {
    !c.is_ascii() && GeneralCategoryGroup::Mark.contains(CodePointMapData::<GeneralCategory>::new().get(c))
}

/// The search form and whether marks were ignored. Rejoin the remaining characters to preserve
/// canonical matches and ranges for letters such as Hangul syllables that decompose without marks.
/// If normalization fails, use the previous joined-form comparison.
pub(super) fn comparison_form(text: &str) -> (Cow<'_, str>, bool) {
    if text.is_ascii() {
        return (Cow::Borrowed(text), true);
    }
    if let Some(separate) = normalized(text, Form::Decomposed) {
        if !separate.contains(is_mark) {
            return (composed(text), true);
        }
        let mut unmarked = separate.into_owned();
        unmarked.retain(|c| !is_mark(c));
        if let Some(joined) = normalized(&unmarked, Form::Composed) {
            return (Cow::Owned(joined.into_owned()), true);
        }
    }
    (composed(text), false)
}

#[cfg(windows)]
fn system_normalized(text: &str, form: Form) -> Option<String> {
    use windows::Win32::{
        Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER},
        Globalization::{NormalizationC, NormalizationD, NormalizeString},
    };
    let form = match form {
        Form::Composed => NormalizationC,
        Form::Decomposed => NormalizationD,
    };
    let wide: Vec<u16> = text.encode_utf16().collect();
    // Asked with no room, the call answers an estimate of the length; with too little, the negated estimate
    // and ERROR_INSUFFICIENT_BUFFER (Microsoft, "NormalizeString function (winnls.h)").
    // SAFETY: both slices are this frame's own and are passed with their lengths.
    let mut room = unsafe { NormalizeString(form, &wide, None) };
    for _ in 0..4 {
        if room <= 0 {
            return None;
        }
        let mut out = vec![0u16; room as usize];
        // SAFETY: as above.
        let written = unsafe { NormalizeString(form, &wide, Some(&mut out)) };
        if written > 0 {
            out.truncate(written as usize);
            return String::from_utf16(&out).ok();
        }
        // SAFETY: reads this thread's last error, set by the call just made.
        if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
        room = -written;
    }
    None
}

#[cfg(target_os = "macos")]
fn system_normalized(text: &str, form: Form) -> Option<String> {
    use objc2_foundation::NSString;
    objc2::rc::autoreleasepool(|_| {
        let string = NSString::from_str(text);
        // SAFETY: ordinary NSString methods on a string this frame made.
        let normalized = unsafe {
            match form {
                Form::Composed => string.precomposedStringWithCanonicalMapping(),
                Form::Decomposed => string.decomposedStringWithCanonicalMapping(),
            }
        };
        Some(normalized.to_string())
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_normalized(_text: &str, _form: Form) -> Option<String> {
    None
}

/// Map the highlight back to the displayed name. Split only at boundaries whose two normalized
/// halves reassemble to the full comparison form, and keep ignored marks with the preceding letter.
pub(super) fn shown_range(
    shown: &str,
    compared: &str,
    range: Range<usize>,
    ignores_marks: bool,
) -> Range<usize> {
    if shown == compared {
        return range;
    }
    // (shown characters, comparison characters) at the end of each piece.
    let mut cuts = Vec::new();
    for (shown_chars, (at, c)) in shown.char_indices().enumerate().skip(1) {
        if ignores_marks && is_mark(c) {
            continue;
        }
        let (head, tail) = shown.split_at(at);
        let (head, tail) = if ignores_marks {
            (comparison_form(head).0, comparison_form(tail).0)
        } else {
            (composed(head), composed(tail))
        };
        if head.len() + tail.len() == compared.len()
            && compared.starts_with(&*head)
            && compared.ends_with(&*tail)
        {
            cuts.push((shown_chars, head.chars().count()));
        }
    }
    cuts.push((shown.chars().count(), compared.chars().count()));
    let mut start = None;
    let mut end = 0;
    let mut piece_start = (0, 0);
    for (shown_end, compared_end) in cuts {
        let piece = piece_start.1..compared_end;
        if start.is_none() && piece.contains(&range.start) {
            start = Some(piece_start.0);
        }
        if range.end > piece.start {
            end = shown_end;
        }
        if range.end <= compared_end {
            break;
        }
        piece_start = (shown_end, compared_end);
    }
    start.unwrap_or(0)..end
}
