//! What a walk of a whole tree does with a sub-folder its parent's listing met: whether it goes in,
//! and the tags kept in the folder's record.
//!
//! Two kinds of answer, kept apart on purpose:
//!
//! - **Whether to enter** ([`DirKind`]). Only engineering decides it: a link is never followed (a
//!   loop, or a way out of the chosen folder), another volume is not entered (another machine, a
//!   card, a mount), a macOS package is a single item to a person, a folder whose listing itself can
//!   download is not listed, and a macOS folder the system guards with a permission prompt is left
//!   until the person opens it.
//! - **Tags** ([`Tags`]). Hidden, system, a camera's or NAS box's helper folder, Falcon's own. They
//!   never stop the walk. The owner (LQ17): "whether a folder is system or not is not falcon's
//!   business - it just opens". What the roll shows of a tagged folder is a question of the look,
//!   for later, and costs nothing then because the walk has already looked.
//!
//! [`classify_dir`] is pure over the listing's bits, flags, names and device ids, so every
//! platform's rows are tested on every host. Which kinds are entered is the one table
//! [`WALK_POLICY`]: a later decision changes a row, not the walker.

use std::ffi::OsStr;
use std::path::Path;

use crate::SubDir;

/// Whose rules apply. The real walk asks for [`Platform::HERE`]; the rows test all three anywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    OtherUnix,
}

impl Platform {
    pub const HERE: Platform = if cfg!(windows) {
        Platform::Windows
    } else if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::OtherUnix
    };
}

/// Only for the folder a person chooses. Never grants a walk permission to descend.
pub fn can_open_cloud_folder(platform: Platform) -> bool {
    matches!(platform, Platform::Windows | Platform::MacOs)
}

/// What a folder is, for the entering rule. Exactly one per folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DirKind {
    /// An ordinary folder.
    Plain,
    /// A symbolic link, a junction or a volume mount point (std reports all three the same way on
    /// Windows: a name-surrogate reparse point). Never followed.
    Link,
    /// A folder on another volume than its parent (Unix: a changed `st_dev`). On Windows a mounted
    /// volume inside a folder is a mount point, so it is a [`DirKind::Link`].
    OtherVolume,
    /// A macOS package: one item to a person (a library, an application), by its extension.
    Package,
    /// A recall bit on the directory. Walks report it without entering. Only a person opening
    /// that folder may request its names (see [`can_open_cloud_folder`]), never a photo.
    InTheCloud,
    /// A macOS folder the system guards with a permission prompt: "not looked into" until the person
    /// opens it.
    Guarded,
}

pub const PICKS_SUBFOLDER: &str = "Picks";
const REJECTED_SUBFOLDER: &str = "Rejected";

/// Tags kept in a folder's record. None of them changes whether the walk goes in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Tags(u8);

impl Tags {
    pub const NONE: Tags = Tags(0);
    /// Hidden from an ordinary listing (Windows' hidden bit; macOS `UF_HIDDEN` or a dot name; a dot
    /// name elsewhere on Unix).
    pub const HIDDEN: Tags = Tags(1);
    /// The system's own (Windows' system bit; the system's folders at a volume's root; macOS
    /// `~/Library`). Walked (LQ17).
    pub const SYSTEM: Tags = Tags(1 << 1);
    /// A helper folder of a camera, a NAS box or an editor, by name (small copies, caches, bins).
    pub const HELPER: Tags = Tags(1 << 2);
    /// A folder named as Falcon's own, or a folder under one.
    pub const FALCON_OWN: Tags = Tags(1 << 3);
    /// A folder Falcon exported into. Its own listing contains the manifest.
    pub const EXPORT: Tags = Tags(1 << 4);
    /// Windows' "unpinned" bit: what the person last asked their sync program for. Recorded, never
    /// trusted as the files' state (a folder marked so was measured with every file local).
    pub const UNPINNED: Tags = Tags(1 << 5);
    /// The Picks directory itself, whether it has a copy record or no record.
    pub const PICKS: Tags = Tags(1 << 6);
    /// A Rejected directory or a folder below it, where the Library leaves the photos out.
    pub const REJECTED: Tags = Tags(1 << 7);
    /// A folder inside a hidden, system, helper or Falcon folder inherits that status.
    /// Picks, exports and "unpinned" describe the individual folder.
    const INHERITED: Tags = Tags(Self::HIDDEN.0 | Self::SYSTEM.0 | Self::HELPER.0 | Self::FALCON_OWN.0 | Self::REJECTED.0);

    pub fn contains(self, other: Tags) -> bool {
        self.0 & other.0 == other.0 && other.0 != 0
    }

    pub fn with(self, other: Tags) -> Tags {
        Tags(self.0 | other.0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The tags as one byte, for a compact record.
    pub fn bits(self) -> u8 {
        self.0
    }

    pub fn from_bits(bits: u8) -> Tags {
        Tags(bits)
    }

    fn inherited(self) -> Tags {
        Tags(self.0 & Self::INHERITED.0)
    }
}

/// [`classify_dir`]'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirClass {
    pub kind: DirKind,
    pub tags: Tags,
}

/// What a sub-folder is judged against, besides its own entry: where it sits.
#[derive(Clone, Copy, Debug)]
pub struct ClassContext<'a> {
    pub platform: Platform,
    /// The parent's spelling, as the walk reached it.
    pub parent: &'a Path,
    /// The parent's device (Unix), when known.
    pub parent_dev: Option<u64>,
    /// The parent's own tags (the inherited ones pass down).
    pub parent_tags: Tags,
    /// The parent is the root of a volume (a drive, a card, `/`): the system's own folders live there.
    pub parent_is_volume_root: bool,
    /// The person's home folder (macOS: the guarded folders and `~/Library` are found by it).
    pub home: Option<&'a Path>,
    /// Falcon's own sub-folder names, from the app's constants.
    pub own_names: &'a [&'a str],
}

/// The one table: which kinds a walk enters, and that no tag stops it. The rows for the tags are
/// the owner's LQ17, "whether a folder is system or not is not falcon's business - it just opens".
pub const WALK_POLICY: [(Row, bool); 14] = [
    (Row::Kind(DirKind::Plain), true),
    (Row::Kind(DirKind::Link), false),
    (Row::Kind(DirKind::OtherVolume), false),
    (Row::Kind(DirKind::Package), false),
    (Row::Kind(DirKind::InTheCloud), false),
    (Row::Kind(DirKind::Guarded), false),
    (Row::Tag(Tags::HIDDEN), true),
    (Row::Tag(Tags::SYSTEM), true),
    (Row::Tag(Tags::HELPER), true),
    (Row::Tag(Tags::FALCON_OWN), true),
    (Row::Tag(Tags::EXPORT), true),
    (Row::Tag(Tags::UNPINNED), true),
    (Row::Tag(Tags::PICKS), true),
    (Row::Tag(Tags::REJECTED), true),
];

/// A row of [`WALK_POLICY`]: a kind, or one tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Kind(DirKind),
    Tag(Tags),
}

/// Whether the walk goes into a folder of this class: its kind's row says yes and no tag's row says
/// no. A class missing from the table is not entered (a new kind must be given a row).
pub fn walk_enters(class: DirClass) -> bool {
    let row = |r: Row| WALK_POLICY.iter().find(|(k, _)| *k == r).is_some_and(|(_, enter)| *enter);
    row(Row::Kind(class.kind))
        && WALK_POLICY
            .iter()
            .filter_map(|(r, _)| match r {
                Row::Tag(t) if class.tags.contains(*t) => Some(*r),
                _ => None,
            })
            .all(row)
}

// Windows file attribute bits, from Microsoft's "File Attribute Constants" (WinNT.h), checked
// 16 November 2026. The three cloud bits are the ones `is_cloud_placeholder` reads for a file; on a
// directory the page says RECALL_ON_DATA_ACCESS means "enumerating the directory will be more
// expensive than normal, e.g. it will cause at least some of the file/directory content to be
// fetched from a remote store", and RECALL_ON_OPEN that the item "is virtual".
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;
const FILE_ATTRIBUTE_UNPINNED: u32 = 0x0010_0000;

// macOS `st_flags` bits, from xnu `bsd/sys/stat.h` (apple-oss-distributions), checked 16 November
// 2026: `UF_HIDDEN 0x00008000` "hint that this item should not be displayed in a GUI";
// `SF_DATALESS 0x40000000` "file is dataless object" (the crate's [`crate::SF_DATALESS`]).
const UF_HIDDEN: u32 = 0x0000_8000;

/// Folder names of the system's own at a Windows volume's root (no attribute marks some of them).
const WINDOWS_ROOT_SYSTEM: &[&str] = &[
    "Windows",
    "Program Files",
    "Program Files (x86)",
    "ProgramData",
    "$Recycle.Bin",
    "System Volume Information",
    "Recovery",
    "PerfLogs",
    "$WinREAgent",
];

/// The same at a macOS volume's root: the system's folders, and what the system keeps on every
/// volume it mounts (cards included).
const MAC_ROOT_SYSTEM: &[&str] = &[
    "System",
    "Library",
    "private",
    "usr",
    "bin",
    "sbin",
    "cores",
    "dev",
    "opt",
    "Volumes",
    ".Trashes",
    ".Spotlight-V100",
    ".fseventsd",
    ".DocumentRevisions-V100",
    ".TemporaryItems",
    ".vol",
];

/// Helper folders by name, anywhere: Synology's small copies (`@eaDir`), QNAP's (`.@__thumb`), the
/// NAS bins and snapshots (`#recycle`, `#snapshot`), Sony's thumbnail folder (`THMBNL`, under
/// `PRIVATE/M4ROOT`), Canon's (`CANONMSC`), Capture One's settings and cache (`CaptureOne`).
const HELPER_NAMES: &[&str] = &["@eaDir", ".@__thumb", "#recycle", "#snapshot", "THMBNL", "CANONMSC", "CaptureOne"];
/// A helper folder only at a card's root: the camera standard's `MISC` (print orders). Elsewhere a
/// person's own "Misc" folder is just a folder.
const HELPER_AT_ROOT: &[&str] = &["MISC"];
/// Helper folders by ending: Lightroom's previews (`*.lrdata`).
const HELPER_ENDINGS: &[&str] = &[".lrdata"];

/// Extensions macOS shows as one item (a package): applications and their parts, the photo and media
/// libraries, documents saved as folders, disk images. A package missing here is walked like a
/// folder: slower, never a download.
const MAC_PACKAGES: &[&str] = &[
    "app", "appex", "bundle", "framework", "plugin", "kext", "xpc", "prefpane", "saver", "qlgenerator", "mdimporter",
    "photoslibrary", "photolibrary", "aplibrary", "migratedphotolibrary", "lrlibrary", "lrdata", "cocatalog",
    "fcpbundle", "imovielibrary", "tvlibrary", "musiclibrary", "logicx", "band", "rtfd", "pages", "numbers", "key",
    "xcodeproj", "xcworkspace", "playground", "pkg", "mpkg", "sparsebundle", "dsym",
];

/// The macOS folders behind a permission prompt (Desktop, Documents, Downloads, iCloud Drive and the
/// File Provider folders), relative to the home folder. Removable and network volumes are guarded
/// too; a walk never enters another volume, so they are [`DirKind::OtherVolume`] already.
const MAC_GUARDED: &[&str] = &["Desktop", "Documents", "Downloads", "Library/Mobile Documents", "Library/CloudStorage"];

fn is_one_of(name: &str, list: &[&str]) -> bool {
    list.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// Identify Falcon's own named folders, including a Picks or Rejected chosen as the walk root.
pub(super) fn falcon_folder_tags(name: &str, own_names: &[&str]) -> Tags {
    if !is_one_of(name, own_names) {
        Tags::NONE
    } else if name.eq_ignore_ascii_case(PICKS_SUBFOLDER) {
        Tags::FALCON_OWN.with(Tags::PICKS)
    } else if name.eq_ignore_ascii_case(REJECTED_SUBFOLDER) {
        Tags::FALCON_OWN.with(Tags::REJECTED)
    } else {
        Tags::FALCON_OWN
    }
}

/// What a walk does with one sub-folder entry. Pure: the entry's own facts and where it sits.
pub fn classify_dir(dir: &SubDir, ctx: &ClassContext) -> DirClass {
    let name: &OsStr = &dir.name;
    let text = name.to_str().unwrap_or("");
    let path = ctx.parent.join(name);
    let kind = if dir.link {
        DirKind::Link
    } else if match ctx.platform {
        Platform::Windows => crate::is_cloud_placeholder(dir.attrs),
        Platform::MacOs => crate::is_dataless(dir.st_flags),
        Platform::OtherUnix => false,
    } {
        DirKind::InTheCloud
    } else if ctx.platform != Platform::Windows && ctx.parent_dev.zip(dir.dev).is_some_and(|(p, d)| p != d) {
        DirKind::OtherVolume
    } else if ctx.platform == Platform::MacOs
        && Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| is_one_of(e, MAC_PACKAGES))
    {
        DirKind::Package
    } else if ctx.platform == Platform::MacOs
        && ctx.home.is_some_and(|home| MAC_GUARDED.iter().any(|g| home.join(g) == path))
    {
        DirKind::Guarded
    } else {
        DirKind::Plain
    };

    let mut tags = ctx.parent_tags.inherited();
    let hidden = match ctx.platform {
        Platform::Windows => dir.attrs & FILE_ATTRIBUTE_HIDDEN != 0,
        Platform::MacOs => dir.st_flags & UF_HIDDEN != 0 || text.starts_with('.'),
        Platform::OtherUnix => text.starts_with('.'),
    };
    if hidden {
        tags = tags.with(Tags::HIDDEN);
    }
    let system = match ctx.platform {
        Platform::Windows => {
            dir.attrs & FILE_ATTRIBUTE_SYSTEM != 0 || (ctx.parent_is_volume_root && is_one_of(text, WINDOWS_ROOT_SYSTEM))
        }
        Platform::MacOs => {
            (ctx.parent_is_volume_root && MAC_ROOT_SYSTEM.contains(&text))
                || ctx.home.is_some_and(|home| home.join("Library") == path)
        }
        Platform::OtherUnix => false,
    };
    if system {
        tags = tags.with(Tags::SYSTEM);
    }
    let helper = is_one_of(text, HELPER_NAMES)
        || (ctx.parent_is_volume_root && is_one_of(text, HELPER_AT_ROOT))
        || HELPER_ENDINGS.iter().any(|end| {
            text.len() > end.len() && text.is_char_boundary(text.len() - end.len()) && text[text.len() - end.len()..].eq_ignore_ascii_case(end)
        });
    if helper {
        tags = tags.with(Tags::HELPER);
    }
    tags = tags.with(falcon_folder_tags(text, ctx.own_names));
    if ctx.platform == Platform::Windows && dir.attrs & FILE_ATTRIBUTE_UNPINNED != 0 {
        tags = tags.with(Tags::UNPINNED);
    }
    DirClass { kind, tags }
}

/// The manifest's presence identifies an export folder. Picks uses that file for its copy
/// record. The walk uses the listing and leaves reading the record to the photo view.
pub fn tags_after_listing(tags: Tags, has_export_manifest: bool) -> Tags {
    if has_export_manifest && !tags.contains(Tags::PICKS) && !tags.contains(Tags::REJECTED) {
        tags.with(Tags::EXPORT)
    } else {
        tags
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const OWN: &[&str] = &["Picks", "export", "Rejected"];

    #[test]
    fn cloud_folder_opening_is_separate_from_walk_policy() {
        assert!(can_open_cloud_folder(Platform::Windows));
        assert!(can_open_cloud_folder(Platform::MacOs));
        assert!(!can_open_cloud_folder(Platform::OtherUnix));
    }

    fn entry(name: &str) -> SubDir {
        SubDir { name: name.into(), link: false, attrs: 0x10, st_flags: 0, dev: None }
    }

    fn ctx<'a>(platform: Platform, parent: &'a Path, home: Option<&'a Path>) -> ClassContext<'a> {
        ClassContext {
            platform,
            parent,
            parent_dev: Some(7),
            parent_tags: Tags::NONE,
            parent_is_volume_root: false,
            home,
            own_names: OWN,
        }
    }

    /// Step 2 of the Library's walk (D2): **a row per class and per platform**, on made-up bits and
    /// names.
    ///
    /// FALSIFIER: drop any arm of `classify_dir` (its row reds), let a link through as `Plain`, test
    /// the cloud bits with `is_dataless` on Windows, or compare the device on Windows too.
    #[test]
    fn every_class_on_every_platform() {
        let parent = PathBuf::from("/vol/shoot");
        let home = PathBuf::from("/Users/someone");
        let w = ctx(Platform::Windows, &parent, None);
        let m = ctx(Platform::MacOs, &parent, Some(&home));
        let u = ctx(Platform::OtherUnix, &parent, None);
        let kind = |e: &SubDir, c: &ClassContext| classify_dir(e, c).kind;
        let tags = |e: &SubDir, c: &ClassContext| classify_dir(e, c).tags;

        // Links: a symbolic link, a junction and a volume mount point all come as a link entry
        // (a name-surrogate reparse point on Windows, `DT_LNK` on Unix).
        for (what, attrs) in [("symbolic link", 0x10 | 0x400), ("junction", 0x10 | 0x400), ("mount point", 0x10 | 0x400)] {
            let e = SubDir { link: true, attrs, ..entry(what) };
            assert_eq!(kind(&e, &w), DirKind::Link, "{what}");
        }
        for c in [&m, &u] {
            assert_eq!(kind(&SubDir { link: true, ..entry("l") }, c), DirKind::Link);
        }
        // A link is a link even with a cloud bit or another device: it is never followed.
        assert_eq!(kind(&SubDir { link: true, attrs: 0x40_0000, ..entry("l") }, &w), DirKind::Link);
        assert_eq!(kind(&SubDir { link: true, dev: Some(9), ..entry("l") }, &m), DirKind::Link);

        // Each cloud recall bit on Windows; dataless on macOS; neither means anything elsewhere.
        for (what, bit) in [("RECALL_ON_DATA_ACCESS", 0x0040_0000), ("RECALL_ON_OPEN", 0x0004_0000), ("OFFLINE", 0x0000_1000)] {
            assert_eq!(kind(&SubDir { attrs: 0x10 | bit, ..entry("c") }, &w), DirKind::InTheCloud, "{what}");
            assert_eq!(kind(&SubDir { attrs: 0x10 | bit, ..entry("c") }, &m), DirKind::Plain, "{what} is a Windows bit");
        }
        assert_eq!(kind(&SubDir { st_flags: 0x4000_0000, ..entry("c") }, &m), DirKind::InTheCloud, "SF_DATALESS");
        assert_eq!(kind(&SubDir { st_flags: 0x4000_0000, ..entry("c") }, &w), DirKind::Plain, "a macOS bit");
        assert_eq!(kind(&SubDir { st_flags: 0x4000_0000, ..entry("c") }, &u), DirKind::Plain);
        // "Unpinned" alone is not the cloud: it is what the person asked for, kept as a tag.
        let unpinned = SubDir { attrs: 0x10 | 0x10_0000, ..entry("u") };
        assert_eq!(classify_dir(&unpinned, &w), DirClass { kind: DirKind::Plain, tags: Tags::UNPINNED });

        // Another volume: a changed device on Unix; never on Windows (a mount there is a link).
        assert_eq!(kind(&SubDir { dev: Some(9), ..entry("card") }, &m), DirKind::OtherVolume);
        assert_eq!(kind(&SubDir { dev: Some(9), ..entry("card") }, &u), DirKind::OtherVolume);
        assert_eq!(kind(&SubDir { dev: Some(7), ..entry("same") }, &m), DirKind::Plain);
        assert_eq!(kind(&SubDir { dev: None, ..entry("unknown") }, &m), DirKind::Plain, "an unknown device is not a guess");
        assert_eq!(kind(&SubDir { dev: Some(9), ..entry("w") }, &w), DirKind::Plain);

        // A package on macOS, by its extension, in any case; a folder elsewhere.
        for name in ["Photos Library.photoslibrary", "Lightroom Catalog Previews.lrdata", "Tool.APP"] {
            assert_eq!(kind(&entry(name), &m), DirKind::Package, "{name}");
            assert_eq!(kind(&entry(name), &w), DirKind::Plain, "{name} on Windows");
        }
        assert_eq!(kind(&entry("trip.2024"), &m), DirKind::Plain);

        // A guarded macOS folder, by the home folder; the same names elsewhere are folders.
        for g in ["Desktop", "Documents", "Downloads"] {
            assert_eq!(kind(&entry(g), &ctx(Platform::MacOs, &home, Some(&home))), DirKind::Guarded, "{g}");
            assert_eq!(kind(&entry(g), &m), DirKind::Plain, "{g} not in the home folder");
            assert_eq!(kind(&entry(g), &ctx(Platform::Windows, &home, Some(&home))), DirKind::Plain);
        }
        let library = home.join("Library");
        for g in ["Mobile Documents", "CloudStorage"] {
            assert_eq!(kind(&entry(g), &ctx(Platform::MacOs, &library, Some(&home))), DirKind::Guarded, "{g}");
        }

        // Hidden: the bit on Windows; the flag or a dot name on macOS; a dot name on other Unix.
        assert_eq!(tags(&SubDir { attrs: 0x12, ..entry("h") }, &w), Tags::HIDDEN);
        assert_eq!(tags(&entry(".h"), &w), Tags::NONE, "a dot name shows in Explorer");
        assert_eq!(tags(&SubDir { st_flags: 0x8000, ..entry("h") }, &m), Tags::HIDDEN);
        assert_eq!(tags(&entry(".h"), &m), Tags::HIDDEN);
        assert_eq!(tags(&entry(".h"), &u), Tags::HIDDEN);

        // System: the bit, the system's folders at a volume's root, macOS ~/Library.
        assert_eq!(tags(&SubDir { attrs: 0x14, ..entry("s") }, &w), Tags::SYSTEM);
        let root = PathBuf::from(r"X:\");
        let w_root = ClassContext { parent_is_volume_root: true, ..ctx(Platform::Windows, &root, None) };
        for name in ["Windows", "program files", "$RECYCLE.BIN", "System Volume Information"] {
            assert!(tags(&entry(name), &w_root).contains(Tags::SYSTEM), "{name} at a drive's root");
            assert!(!tags(&entry(name), &w).contains(Tags::SYSTEM), "{name} deeper is a folder");
        }
        let slash = PathBuf::from("/");
        let m_root = ClassContext { parent_is_volume_root: true, ..ctx(Platform::MacOs, &slash, Some(&home)) };
        for name in ["System", "Library", ".Spotlight-V100", ".Trashes", ".fseventsd"] {
            assert!(tags(&entry(name), &m_root).contains(Tags::SYSTEM), "{name} at a volume's root");
        }
        assert!(tags(&entry("Library"), &ctx(Platform::MacOs, &home, Some(&home))).contains(Tags::SYSTEM), "~/Library");

        // Helper folders by name, in any case, on every platform; MISC only at a card's root.
        for name in ["@eaDir", ".@__thumb", "#recycle", "#snapshot", "THMBNL", "CANONMSC", "CaptureOne", "Catalog Previews.lrdata"] {
            for c in [&w, &u] {
                assert!(tags(&entry(name), c).contains(Tags::HELPER), "{name}");
            }
        }
        assert!(tags(&entry("@EADIR"), &w).contains(Tags::HELPER));
        assert!(tags(&entry("MISC"), &w_root).contains(Tags::HELPER), "MISC at a card's root");
        assert!(!tags(&entry("Misc"), &w).contains(Tags::HELPER), "a person's own Misc folder");
        assert!(!tags(&entry(".lrdata"), &w).contains(Tags::HELPER), "the ending alone is no name");

        // Falcon's own, by the constants handed in.
        for name in ["Picks", "export", "Rejected", "picks"] {
            assert!(tags(&entry(name), &w).contains(Tags::FALCON_OWN), "{name}");
        }
        assert!(!tags(&entry("Exports"), &w).contains(Tags::FALCON_OWN));
        let picks = tags(&entry("picks"), &w);
        assert_eq!(picks, Tags::FALCON_OWN.with(Tags::PICKS));
        assert_eq!(tags_after_listing(picks, true), picks, "Picks keeps its copy record");
        let under_picks = ClassContext { parent_tags: picks, ..w };
        let child = tags(&entry("delivered"), &under_picks);
        assert_eq!(child, Tags::FALCON_OWN, "Picks does not pass down its own label");
        let export = tags_after_listing(child, true);
        assert_eq!(export, Tags::FALCON_OWN.with(Tags::EXPORT));
        let under_export = ClassContext { parent_tags: export, ..w };
        assert_eq!(tags(&entry("child"), &under_export), child, "each export folder has its own record");
        assert_eq!(tags_after_listing(Tags::NONE, true), Tags::EXPORT, "an export folder by its manifest");
        let rejected = tags(&entry("Rejected"), &w);
        assert_eq!(rejected, Tags::FALCON_OWN.with(Tags::REJECTED));
        let under_rejected = ClassContext { parent_tags: rejected, ..w };
        assert_eq!(tags_after_listing(tags(&entry("child"), &under_rejected), true), rejected);
        assert_eq!(tags_after_listing(Tags::HIDDEN, false), Tags::HIDDEN);

        // Everything under a tagged folder carries its tag; "unpinned" is the folder's own.
        let under = ClassContext { parent_tags: Tags::HELPER.with(Tags::UNPINNED), ..w };
        assert_eq!(tags(&entry("IMG_0001.JPG"), &under), Tags::HELPER, "Synology keeps one folder per photo");
    }

    /// Step 2 (D2, LQ17): **hidden and system folders are ENTERED**, and so are helper folders and
    /// Falcon's own. The owner: "whether a folder is system or not is not falcon's business - it just
    /// opens". This is the row that fails if someone restores the skip the prep once proposed.
    ///
    /// FALSIFIER: set the HIDDEN or the SYSTEM row of `WALK_POLICY` to `false`, or make
    /// `walk_enters` refuse any tagged folder.
    #[test]
    fn hidden_and_system_folders_are_walked_like_any_other() {
        let tags = [Tags::HIDDEN, Tags::SYSTEM, Tags::HELPER, Tags::FALCON_OWN, Tags::EXPORT,
            Tags::UNPINNED, Tags::PICKS, Tags::REJECTED];
        for tag in tags {
            assert!(walk_enters(DirClass { kind: DirKind::Plain, tags: tag }), "{tag:?} is walked");
        }
        let all = tags.into_iter().fold(Tags::NONE, Tags::with);
        assert!(walk_enters(DirClass { kind: DirKind::Plain, tags: all }));
        let root = PathBuf::from(r"C:\");
        let c = ClassContext { parent_is_volume_root: true, ..ctx(Platform::Windows, &root, None) };
        let system_volume = SubDir { attrs: 0x10 | 0x2 | 0x4, ..entry("System Volume Information") };
        assert!(walk_enters(classify_dir(&system_volume, &c)), "a hidden system folder at a drive's root is opened");
    }

    /// Step 2 (D2): **what is not entered**, by the one table: a link, another volume, a package, a
    /// cloud folder, a guarded folder; and every kind has a row.
    ///
    /// FALSIFIER: set any of those rows to `true`, or remove a row (the missing kind is then not
    /// entered either, but the row count reds).
    #[test]
    fn links_volumes_packages_cloud_and_guarded_folders_are_not_entered() {
        for kind in [DirKind::Link, DirKind::OtherVolume, DirKind::Package, DirKind::InTheCloud, DirKind::Guarded] {
            assert!(!walk_enters(DirClass { kind, tags: Tags::NONE }), "{kind:?}");
        }
        assert!(walk_enters(DirClass { kind: DirKind::Plain, tags: Tags::NONE }));
        for kind in [DirKind::Plain, DirKind::Link, DirKind::OtherVolume, DirKind::Package, DirKind::InTheCloud, DirKind::Guarded] {
            assert_eq!(WALK_POLICY.iter().filter(|(r, _)| *r == Row::Kind(kind)).count(), 1, "{kind:?} has one row");
        }
    }
}
