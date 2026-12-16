//! "~/" IN "GO TO FOLDER" ON A MAC (the owner, 7 December 2026, of ""Go to folder" does not understand `~/Pictures`":
//! "fix all 6"). Pure rows on `whole_path_on`, with each platform's rule and the home folder handed in, so they hold
//! on Windows and on the Mac alike (no drive letter, no backslash; paths compared as the standard library reads them).

use super::*;

const HOME: &str = "/Users/someone";

fn mac(text: &str) -> Option<PathBuf> {
    whole_path_on(text, Platform::MacOs, || Some(PathBuf::from(HOME)))
}

/// ON A MAC A TEXT THAT BEGINS WITH "~/" IS A FOLDER UNDER THE HOME FOLDER, NEVER ONE OUTSIDE IT: "~/x/y" and "~/x/y/"
/// its folder x/y; "~/" the home folder; "~//x" the folder x under it, not "/x"; a ".." in the rest, a home folder
/// not known, or one that does not start at a root: searched as names, as before. A bare "~", "~name", a "~" further
/// in and a plain name: as before.
///
/// FALSIFIERS (matching.rs `whole_path_on`, each seen red): the Mac's rule never applies ("~/x/y" is not a path);
/// the rest's leading slashes kept ("~//x" is "/x", outside the home folder).
#[test]
fn on_a_mac_a_text_that_begins_with_tilde_slash_is_a_folder_under_the_home_folder() {
    assert_eq!(mac("~/x/y"), Some(PathBuf::from("/Users/someone/x/y")));
    assert_eq!(mac(" '~/x/y/' "), Some(PathBuf::from("/Users/someone/x/y")), "quoted, with a trailing slash");
    assert_eq!(mac("~/"), Some(PathBuf::from(HOME)), "the home folder");
    assert_eq!(mac("~//x"), Some(PathBuf::from("/Users/someone/x")), "never /x");
    assert_eq!(mac("~/../x"), None, "a rest that climbs out is not a path");
    assert_eq!(mac("~/x/../../y"), None);
    assert_eq!(mac("~"), None, "a bare ~ is searched as a name");
    assert_eq!(mac("~name"), None);
    assert_eq!(mac("x/~/y"), None);
    assert_eq!(mac("Pictures"), None, "a plain name");
    assert_eq!(whole_path_on("~/x", Platform::MacOs, || None), None, "no home folder known");
    assert_eq!(whole_path_on("~/x", Platform::MacOs, || Some(PathBuf::from("someone"))), None, "a home not at a root");
}

/// WITH WINDOWS'S RULE NOTHING CHANGES: "~/" and the rest are searched as names, and the home folder is not asked.
#[test]
fn with_windows_s_rule_a_tilde_is_a_name_and_the_home_folder_is_not_asked() {
    for text in ["~/x/y", "~/", "~//x", "~", "~name", "Pictures"] {
        let asked = std::cell::Cell::new(false);
        let home = || {
            asked.set(true);
            Some(PathBuf::from(HOME))
        };
        assert_eq!(whole_path_on(text, Platform::Windows, home), None, "{text}");
        assert!(!asked.get(), "{text}: the home folder was asked");
    }
}
