//! THE INTERFACE KINDS' REGISTER AND ITS CHECK (the clean-up's close, rule 6, 24 November 2026). The owner's rules for all
//! interface code: 1, one component a KIND, fed by data; 2, a variation is a declared option or a token, never a copy of
//! a block; 6, "a check fails when a second block for an existing kind appears".
//!
//! `KINDS` below is the machine-readable twin of the first table of `docs/development/interface-kinds.md` (the
//! register: what each kind is fed, its mounts, the options a variation uses). ONE test, `no_kind_is_built_twice`,
//! walks every markup file and fails, naming the kind, the file and the line, when:
//! - (a) a block of a kind stands outside its component: an element or a name that only the kind's body has (its
//!   SIGNATURE, `Sig`) appears outside the component's declaration and outside its mounts, at a place the kind's
//!   `allowed` list does not name with its reason. Where an existing rule already proves this for its kind, the entry
//!   names that rule (`Sig::Rule`) instead, and the test checks that the rule exists;
//! - (b) a kind's component is mounted (or inherited) at a host its `mounts` list does not name, or a listed mount is gone;
//! - (c) a rule a kind names is no test of the crate. (The document itself is not read by any test: a test checks the
//!   app's code, and the document stays private; the owner, 16 December 2026: "cut out unnecessary tests".)
//!
//! A HOST is where a mount stands, as the rig names elements: `<component>::<id>`, the id of the mount itself or of its
//! nearest parent with one (`MainWindow::ctxmenu`, `PhotoMenu::panel`); a mount with no id above it in its component is
//! named by the component alone (`SettingsGroup`); a component built on the kind is `<Name> inherits`.
//!
//! A NEW MOUNT of a kind is a deliberate one-line edit: its host in the kind's `mounts` here, and the count and place in
//! its row of the document. A NEW KIND (a component a second surface will mount): one entry here and one row there.
//! A block that matches a signature and is not a copy: one `allowed` line with its reason, here and in the document.
//!
//! Why no behaviour test: a hand-built copy of a kind draws the same today; the fault is the second block, which drifts
//! at the next change of either, and only the markup's text shows it.
//!
//! The markup scanner below serves this one rule (as the parsers of `slint_rules_tests.rs` serve theirs); the files
//! are read through `test_source`. FALSIFIERS (run red, `clr6-red`): a third `PhotoMenu` mount, a `ModalLayer` holding
//! its own `SolidPanel`, a `GlassPanel` holding `MenuItem` rows, a `GlassReg.push(` outside `GlassSpot`, and a mount
//! count changed in the document's table: each names its kind, its file and its line.

use crate::test_source::{is_test_file, name_at, rust_sources, slint_sources, Src};

/// One kind of the register.
struct Kind {
    /// The kind in the owner's plain words: the document's first column holds them.
    words: &'static str,
    /// The component's name (`PhotoMenu`), or for a kind the window draws as one block, that block's id (`cfhost`).
    component: &'static str,
    /// The markup file that declares the component (or holds the block), from the crate's folder.
    file: &'static str,
    /// Every place the component is mounted (or inherited), as hosts (see the header).
    mounts: &'static [&'static str],
    /// What a hand-built copy of the kind would have (any one of them is a fault).
    copy: &'static [Sig],
    /// Places a signature matches that are not copies: `(host or component, why)`.
    allowed: &'static [(&'static str, &'static str)],
    /// The existing rules (test names) that keep this kind single, as the document's last column names them.
    rules: &'static [&'static str],
}

/// A signature of a kind's body.
enum Sig {
    /// A name only the kind's body (and its mounts) writes: a call, a global's member, a property of its own.
    Name(&'static str),
    /// A part of the kind's body (an element of that name) standing outside every mount of the kind; with `within`, only
    /// where it stands inside one of those elements.
    Part { part: &'static str, within: &'static [&'static str] },
    /// An existing rule proves (a) for this kind: its test's name.
    Rule(&'static str),
}

const KINDS: &[Kind] = &[
    Kind {
        words: "the photo menu",
        component: "PhotoMenu",
        file: "ui/photo_menu.slint",
        mounts: &["MainWindow::ctxmenu", "MainWindow::sctxmenu"],
        copy: &[Sig::Name("photo-menu-view"), Sig::Name("photo-menu-act"), Sig::Name("photo-menu-measure"), Sig::Name("MenuRowKind.")],
        allowed: &[("PhotoMenuRow", "the component's own row, private to its file and mounted only inside `PhotoMenu`")],
        rules: &[
            "every_row_of_both_photo_menus_acts_through_one_callback",
            "no_markup_declares_a_photo_menu_fact",
            "the_photo_menus_facts_are_written_only_by_its_door",
        ],
    },
    Kind {
        words: "a menu's panel",
        component: "MenuPanel",
        file: "ui/menu_panel.slint",
        mounts: &["MainWindow::langmenu", "MainWindow::sortmenu", "MainWindow::rowmenu", "MainWindow::rowlist", "PhotoMenu::panel"],
        copy: &[
            Sig::Part { part: "MenuItem", within: &[] },
            Sig::Part { part: "MenuSep", within: &[] },
            Sig::Part { part: "MenuHeader", within: &[] },
        ],
        allowed: &[
            ("PhotoMenuRow", "the photo menu's row: mounted only in the `MenuPanel` of `PhotoMenu`"),
            ("MacExperimentPopup", "the Mac toolbar probe's diagnostic popup (mac_experiment.slint), no menu of the app"),
        ],
        rules: &[],
    },
    Kind {
        words: "a dialog's overlay",
        component: "ModalLayer",
        file: "ui/modal_host.slint",
        mounts: &["ModalHost inherits", "MainWindow::exov", "MainWindow::fonthost", "MainWindow::abthost"],
        copy: &[Sig::Part { part: "DialogDim", within: &[] }, Sig::Name("Theme.scrim")],
        allowed: &[
            ("MainToolbar", "the title bar's share of the dim: the overlay starts under the bar, so the bar dims itself, one layer an open dialog"),
            ("DialogDim", "the dim itself, which the overlay mounts"),
        ],
        rules: &[],
    },
    Kind {
        words: "a dialog's card",
        component: "ModalHost",
        file: "ui/modal_host.slint",
        mounts: &[
            "MainWindow::cfhost",
            "MainWindow::rothost",
            "MainWindow::welhost",
            "MainWindow::aschost",
            "MainWindow::updhost",
            "MainWindow::pdhost",
            "MainWindow::ddhost",
        ],
        copy: &[
            Sig::Part { part: "SolidPanel", within: &["ModalLayer"] },
            Sig::Part { part: "GlassPanel", within: &["ModalLayer"] },
            Sig::Part { part: "AboutCard", within: &["ModalLayer"] },
        ],
        allowed: &[
            ("MainWindow::dlgexp", "the export sheet: a big glass panel of its own on the overlay"),
            ("MainWindow::dlgfont", "the font picker: a glass list of its own on the overlay"),
            ("MainWindow::about-card", "About: its own card (`AboutCard`)"),
        ],
        rules: &[],
    },
    Kind {
        words: "a dialog's row of buttons",
        component: "DialogButtons",
        file: "ui/modal_host.slint",
        mounts: &[
            "MainWindow::cfbox",
            "MainWindow::rmbox",
            "MainWindow::exactrow",
            "MainWindow::edactrow",
            "MainWindow::wcbox",
            "MainWindow::apbox",
            "MainWindow::upbox",
            "MainWindow::dcbox",
            "MainWindow::ddbox",
        ],
        copy: &[Sig::Part { part: "ActionBtn", within: &["ModalHost", "ModalLayer"] }],
        allowed: &[
            ("MainWindow::apbox", "the file-type question's two stacked choices: a list of choices above its row, not a row"),
            ("MainWindow::welcome-assoc-all", "a control of the welcome panel's body"),
            ("MainWindow::wccols", "controls of the welcome panel's columns"),
            ("MainWindow::edbody", "a control of the export editor's body"),
        ],
        rules: &[],
    },
    Kind {
        words: "the confirm dialog",
        component: "cfhost",
        file: "ui/main_window.slint",
        mounts: &["MainWindow::cfhost"],
        copy: &[Sig::Name("confirm-words"), Sig::Name("confirm-notices"), Sig::Name("confirm-buttons")],
        allowed: &[],
        rules: &[
            "the_confirm_dialog_opens_only_through_its_door",
            "the_confirm_dialog_draws_only_its_spec",
            "the_confirm_dialogs_told_facts_are_no_window_properties",
        ],
    },
    Kind {
        words: "a glass surface's report",
        component: "GlassSpot",
        file: "ui/panels.slint",
        mounts: &[
            "MainWindow::caspot",
            "MainWindow::cbspot",
            "MainWindow::cbarspot",
            "MainWindow::rawspot",
            "MainWindow::nsspot",
            "MainWindow::infospot",
            "MainWindow::lpspot",
            "MainWindow::rpspot",
            "MainWindow::cullspot",
            "MainWindow::nfspot",
            "MainWindow::zspot",
            "MainWindow::znspot",
            "MainWindow::setspot",
            "MainWindow::secjspot",
            "MainWindow::spdspot",
            "MainWindow::toastspot",
            "MainWindow::evspot",
            "MainWindow::expspot",
            "MainWindow::fxspot",
            "MainWindow::prevspot",
            "MainWindow::fontspot",
            "MainWindow::mtipspot",
            "MainWindow::abtspot",
            "MainWindow::tipspot",
            "MenuPanel::spot",
            "ModalHost::spot",
            "CornerStub::spot",
            "ReviewPanel::selspot",
            "ReviewPanel::jumpspot",
            "FoldersPanel::fpspot",
            "RollStage::headspot",
            "RollStage::linespot",
            "RollStage::datesspot",
            "RollStage::barspot",
            "RollStage::levelsspot",
            "RollJumpLayer::rolljumpspot",
        ],
        copy: &[Sig::Name("GlassReg.push"), Sig::Name("GlassReg.fits"), Sig::Name("GlassReg.drawn-for")],
        allowed: &[],
        rules: &["every_id_is_named_by_one_glass_spot", "a_glass_host_reports_through_the_registry_not_a_root_property"],
    },
    Kind {
        words: "a glass surface's picture",
        component: "GlassPicture",
        file: "ui/panels.slint",
        mounts: &[
            "MainWindow::glassca",
            "MainWindow::glasscb",
            "MainWindow::glasscbar",
            "MainWindow::glassnote",
            "MainWindow::glassdinfo",
            "MainWindow::glassdrpill",
            "MainWindow::glassfsnote",
            "MainWindow::glasszoom",
            "MainWindow::glassnavigator",
            "MainWindow::glassset",
            "MainWindow::glasssecj",
            "MainWindow::glassspd",
            "MainWindow::glasstoast",
            "MainWindow::glassev",
            "MainWindow::glassfx",
            "MainWindow::glassprev",
            "MainWindow::glassmtip",
            "MainWindow::glasstip",
            "MenuPanel::picture",
            "ModalLayer::picture",
            "CornerStub::dpicture",
            "ReviewPanel::glasssel",
            "ReviewPanel::glassjump",
            "FoldersPanel::glassfp",
            "RollStage::glasshead",
            "RollStage::glassline",
            "RollStage::glassdates",
            "RollStage::glassbar",
            "RollStage::glasslevels",
            "RollJumpLayer::glassrolljump",
        ],
        copy: &[Sig::Name("GlassReg.slots"), Sig::Name("GlassReg.canvas")],
        allowed: &[(
            "MainWindow::tbrow",
            "the title bar's row: one grouped picture of its pieces (`GroupedBackdropGlass`), whose slots are the title bar's own (`TbGlass`)",
        )],
        rules: &[],
    },
    Kind {
        words: "a corner stub",
        component: "CornerStub",
        file: "ui/panels.slint",
        mounts: &["MainWindow::magstub", "MainWindow::infostub"],
        copy: &[Sig::Name("second-on")],
        allowed: &[],
        rules: &[],
    },
    Kind {
        words: "the Review panel",
        component: "ReviewPanel",
        file: "ui/review_panel.slint",
        mounts: &["MainWindow::selwrap"],
        copy: &[Sig::Part { part: "ReviewTile", within: &[] }],
        allowed: &[],
        rules: &[],
    },
    Kind {
        words: "the Folders panel",
        component: "FoldersPanel",
        file: "ui/folders_panel.slint",
        mounts: &["MainWindow::fpwrap"],
        copy: &[Sig::Part { part: "FolderTreeRow", within: &[] }],
        allowed: &[],
        rules: &[],
    },
    Kind {
        words: "the small scroll bar",
        component: "MiniVBar",
        file: "ui/widgets.slint",
        mounts: &[
            "MainWindow::dockfront",
            "MainWindow::setpanel",
            "ExifRowsView::exbar",
            "FolderList::flbar",
            "ReviewPanel::selpanel",
            "RollStage::rollbar",
            "FrontPage::pagebar",
            "FoldersPanel::fppanel",
            "StartScreen::startbar",
        ],
        copy: &[Sig::Rule("the_small_scroll_bar_is_one_component")],
        allowed: &[],
        rules: &["the_small_scroll_bar_is_one_component"],
    },
    Kind {
        words: "a big panel's block report",
        component: "BlockSlot",
        file: "ui/structs.slint",
        mounts: &[
            "MainWindow::nrowcard",
            "MainWindow::pcard",
            "SettingsGroup",
            "DlgBlock",
            "ReviewPanel::ratedcard",
            "ToggleRow",
            "RankRow",
            "FoldersPanel::fpblock",
        ],
        copy: &[Sig::Name("BigGlass.push")],
        allowed: &[
            (
                "MainWindow::setpanel",
                "Settings' cards that leave clear their slots: Slint runs no handler when an element goes, so the panel writes the empty rectangle when a card's gate turns false",
            ),
            ("MainWindow::wcflick", "the welcome panel's card that leaves clears its slot (as Settings')"),
            ("CopyRankList", "the dragged row's slot cleared when the drag ends"),
        ],
        rules: &[],
    },
    Kind {
        words: "a title bar piece's report",
        component: "TbGlassPiece",
        file: "ui/structs.slint",
        mounts: &[
            "HudChip::tbglass",
            "SectionChip::tbglass",
            "ViewSwitch::tbglass",
            "NavPair::tbglass",
            "MainToolbar::tbglass",
        ],
        copy: &[Sig::Name("TbGlass.push")],
        allowed: &[],
        rules: &[],
    },
    Kind {
        words: "a folder's marks bar",
        component: "MarksBar",
        file: "ui/folder_parts.slint",
        mounts: &["FolderRow::bar", "FolderCard::bar", "FolderTreeRow::bar", "FolderOverview::bar", "FolderFindRow::bar"],
        copy: &[Sig::Name("Theme.marks-track")],
        allowed: &[],
        rules: &[],
    },
    Kind {
        words: "a folder as a menu's row",
        component: "FolderRow",
        file: "ui/folder_parts.slint",
        mounts: &["MainWindow::rowmenu"],
        copy: &[Sig::Part { part: "JumpThumb", within: &["MenuPanel"] }],
        allowed: &[],
        rules: &[],
    },
    Kind {
        words: "the folder overview of the Sort menu",
        component: "FolderOverview",
        file: "ui/folder_parts.slint",
        mounts: &["MainWindow::sortmenu"],
        copy: &[Sig::Name("root.line-at")],
        allowed: &[],
        rules: &[],
    },
    Kind {
        words: "a folder's card",
        component: "FolderCard",
        file: "ui/front_page.slint",
        mounts: &["FrontPage::card", "StartScreen::card"],
        copy: &[Sig::Name("Theme.folder-cover")],
        allowed: &[("FolderBlock", "a \"+n folders\" block wears the cover's fill: it stands in the card's cover for the folders the cover has no room for")],
        rules: &[],
    },
    Kind {
        words: "a folder's block",
        component: "FolderBlock",
        file: "ui/front_page.slint",
        mounts: &["FolderCard::block"],
        copy: &[Sig::Name("FolderTone.of")],
        allowed: &[],
        rules: &[],
    },
];

// ── The markup scanner ────────────────────────────────────────────────────────────────────────────────────

/// One element of the markup: `Name { .. }`, `id := Name { .. }`, behind an `if` or a `for` or not.
struct El {
    name: String,
    id: Option<String>,
    /// The byte offset of its name, and of the `{` and just past the `}` of its block.
    at: usize,
    open: usize,
    close: usize,
    parent: Option<usize>,
    /// The component whose declaration holds it.
    comp: String,
}

/// One component's declaration: `component Name inherits Base { .. }`.
struct Comp {
    name: String,
    base: Option<String>,
    at: usize,
    open: usize,
    close: usize,
}

/// One markup file, scanned: its text with every comment and string blanked to spaces (offsets and lines kept).
struct Markup {
    rel: String,
    text: String,
    els: Vec<El>,
    comps: Vec<Comp>,
}

fn is_part(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

/// The text with comments and the insides of strings turned to spaces (newlines kept), so a brace or a name in them
/// is not read.
fn blanked(text: &str) -> String {
    let mut b = text.as_bytes().to_vec();
    let mut i = 0;
    let blank = |b: &mut [u8], from: usize, to: usize| {
        for c in &mut b[from..to] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    };
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            let end = text[i..].find('\n').map_or(b.len(), |n| i + n);
            blank(&mut b, i, end);
            i = end;
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
            blank(&mut b, i, end);
            i = end;
        } else if b[i] == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            let end = j.min(b.len());
            blank(&mut b, i + 1, end);
            i = end + 1;
        } else {
            i += 1;
        }
    }
    String::from_utf8(b).expect("only ASCII bytes were written")
}

/// The token that ends just before `end` (spaces skipped): a name, `:=`, `->`, `=>`, or one other character.
fn prev_token(b: &[u8], end: usize) -> (usize, usize) {
    let mut j = end;
    while j > 0 && b[j - 1].is_ascii_whitespace() {
        j -= 1;
    }
    if j == 0 {
        return (0, 0);
    }
    if is_part(b[j - 1]) {
        let mut k = j;
        while k > 0 && is_part(b[k - 1]) {
            k -= 1;
        }
        return (k, j);
    }
    if j >= 2 && matches!(&b[j - 2..j], b":=" | b"->" | b"=>") {
        return (j - 2, j);
    }
    (j - 1, j)
}

fn scan(src: &Src) -> Markup {
    enum Frame {
        El(usize),
        Comp(usize),
        Other,
    }
    let text = blanked(&src.text);
    let b = text.as_bytes();
    let (mut els, mut comps, mut stack) = (Vec::<El>::new(), Vec::<Comp>::new(), Vec::<Frame>::new());
    for (i, &c) in b.iter().enumerate() {
        if c == b'{' {
            let (s, e) = prev_token(b, i);
            let tok = &text[s..e];
            let member = s > 0 && b[s - 1] == b'.';
            let frame = if tok.as_bytes().first().is_some_and(u8::is_ascii_uppercase) && !member {
                let (bs, be) = prev_token(b, s);
                match &text[bs..be] {
                    "component" => {
                        comps.push(Comp { name: tok.to_string(), base: None, at: bs, open: i, close: b.len() });
                        Frame::Comp(comps.len() - 1)
                    }
                    "inherits" => {
                        let (ns, ne) = prev_token(b, bs);
                        let (cs, _) = prev_token(b, ns);
                        comps.push(Comp { name: text[ns..ne].to_string(), base: Some(tok.to_string()), at: cs, open: i, close: b.len() });
                        Frame::Comp(comps.len() - 1)
                    }
                    "struct" | "enum" | "global" | "import" | "export" | "->" => Frame::Other,
                    before => {
                        let id = (before == ":=").then(|| {
                            let (is, ie) = prev_token(b, bs);
                            text[is..ie].to_string()
                        });
                        let parent = stack.iter().rev().find_map(|f| if let Frame::El(p) = f { Some(*p) } else { None });
                        let comp = stack.iter().rev().find_map(|f| if let Frame::Comp(c) = f { Some(comps[*c].name.clone()) } else { None });
                        els.push(El { name: tok.to_string(), id, at: s, open: i, close: b.len(), parent, comp: comp.unwrap_or_default() });
                        Frame::El(els.len() - 1)
                    }
                }
            } else {
                Frame::Other
            };
            stack.push(frame);
        } else if c == b'}' {
            match stack.pop() {
                Some(Frame::El(n)) => els[n].close = i + 1,
                Some(Frame::Comp(n)) => comps[n].close = i + 1,
                _ => {}
            }
        }
    }
    Markup { rel: src.rel.clone(), text, els, comps }
}

impl Markup {
    fn line(&self, at: usize) -> usize {
        self.text[..at].matches('\n').count() + 1
    }

    /// `<component>::<id>` of the element's own id or its nearest parent's; the component alone when none has one.
    fn host(&self, n: usize) -> String {
        let mut at = Some(n);
        while let Some(i) = at {
            if let Some(id) = &self.els[i].id {
                return format!("{}::{id}", self.els[n].comp);
            }
            at = self.els[i].parent;
        }
        self.els[n].comp.clone()
    }

    fn ancestors(&self, n: usize) -> impl Iterator<Item = &El> {
        std::iter::successors(self.els[n].parent, |p| self.els[*p].parent).map(|p| &self.els[p])
    }

    /// The host and the component at a byte offset: the innermost element holding it, else the component.
    fn place(&self, at: usize) -> (String, String) {
        let inner = (0..self.els.len()).filter(|&n| self.els[n].open <= at && at < self.els[n].close).max_by_key(|&n| self.els[n].open);
        match inner {
            Some(n) => (self.host(n), self.els[n].comp.clone()),
            None => {
                let comp = self.comps.iter().find(|c| c.open <= at && at < c.close).map_or(String::new(), |c| c.name.clone());
                (comp.clone(), comp)
            }
        }
    }

    /// The kind's own body (its declaration, or the block of that id) and its mounts: the places its signature may stand.
    fn own(&self, kind: &Kind) -> Vec<(usize, usize)> {
        let decls = self.comps.iter().filter(|c| c.name == kind.component).map(|c| (c.at, c.close));
        let mounts = self.els.iter().filter(|e| is_mount(e, kind)).map(|e| (e.open, e.close));
        decls.chain(mounts).collect()
    }
}

fn is_mount(e: &El, kind: &Kind) -> bool {
    e.name == kind.component || e.id.as_deref() == Some(kind.component)
}

/// The offsets where `needle` stands as a whole name (`test_source::name_at`); a needle that ends in `.` (`MenuRowKind.`)
/// is the name before it followed by that dot.
fn needle_at<'a>(text: &'a str, needle: &'a str) -> Vec<usize> {
    match needle.strip_suffix('.') {
        Some(name) => name_at(text, name).filter(|&i| text.as_bytes().get(i + name.len()) == Some(&b'.')).collect(),
        None => name_at(text, needle).collect(),
    }
}

/// A line that declares (a property, a callback, an import), where a kind's feed is named without being drawn.
fn declares(line: &str) -> bool {
    let t = line.trim_start();
    ["in property", "out property", "in-out property", "private property", "property <", "callback ", "pure callback ", "import ", "export {"]
        .iter()
        .any(|p| t.starts_with(p))
}

const REGISTER: &str = "docs/development/interface-kinds.md";

fn allowed_at(kind: &Kind, host: &str, comp: &str) -> bool {
    kind.allowed.iter().any(|(at, _)| *at == host || *at == comp)
}

/// (a): a block of the kind outside its component and its mounts.
fn copies(kind: &Kind, files: &[Markup], tests: &[Src], faults: &mut Vec<String>) {
    let says = |file: &str, line: usize, what: String, host: &str| {
        format!(
            "KIND \"{}\" (`{}`): {file}:{line}: {what}, outside `{}`: a second block of this kind. Mount `{}` there instead \
             (a variation is a declared option of it: its row in {REGISTER} lists them); if this is no copy, add \
             (\"{host}\", \"<why>\") to the kind's `allowed` in interface_kinds_tests.rs and to its row in {REGISTER}",
            kind.words, kind.component, kind.component, kind.component
        )
    };
    for sig in kind.copy {
        match sig {
            Sig::Rule(rule) => {
                if !rule_exists(tests, rule) {
                    faults.push(format!("KIND \"{}\": the rule `{rule}` that proves it single is no test of the crate", kind.words));
                }
            }
            Sig::Name(needle) => {
                for m in files {
                    let own = m.own(kind);
                    for at in needle_at(&m.text, needle) {
                        let line_start = m.text[..at].rfind('\n').map_or(0, |n| n + 1);
                        let line_end = m.text[at..].find('\n').map_or(m.text.len(), |n| at + n);
                        if own.iter().any(|(a, b)| *a <= at && at < *b) || declares(&m.text[line_start..line_end]) {
                            continue;
                        }
                        let (host, comp) = m.place(at);
                        if !allowed_at(kind, &host, &comp) {
                            faults.push(says(&m.rel, m.line(at), format!("`{needle}` at `{host}`"), &host));
                        }
                    }
                }
            }
            Sig::Part { part, within } => {
                for m in files {
                    let own = m.own(kind);
                    for (n, e) in m.els.iter().enumerate() {
                        if e.name != *part || own.iter().any(|(a, b)| *a <= e.at && e.at < *b) {
                            continue;
                        }
                        if m.ancestors(n).any(|a| is_mount(a, kind)) {
                            continue;
                        }
                        if !within.is_empty() && !m.ancestors(n).any(|a| within.contains(&a.name.as_str())) {
                            continue;
                        }
                        let host = m.host(n);
                        if !allowed_at(kind, &host, &e.comp) {
                            faults.push(says(&m.rel, m.line(e.at), format!("a `{part}` at `{host}`"), &host));
                        }
                    }
                }
            }
        }
    }
}

/// (b): every mount (and every component built on the kind) at a listed host, and every listed host mounted.
fn mounts(kind: &Kind, files: &[Markup], faults: &mut Vec<String>) {
    let mut found: Vec<(String, String)> = Vec::new(); // (host, file:line)
    for m in files {
        for (n, e) in m.els.iter().enumerate() {
            if is_mount(e, kind) {
                found.push((m.host(n), format!("{}:{}", m.rel, m.line(e.at))));
            }
        }
        for c in m.comps.iter().filter(|c| c.base.as_deref() == Some(kind.component)) {
            found.push((format!("{} inherits", c.name), format!("{}:{}", m.rel, m.line(c.at))));
        }
    }
    let mut listed: Vec<&str> = kind.mounts.to_vec();
    for (host, place) in &found {
        if let Some(i) = listed.iter().position(|l| l == host) {
            listed.remove(i);
        } else {
            faults.push(format!(
                "KIND \"{}\" (`{}`): {place}: mounted at `{host}`, which its list does not name. A new mount is a deliberate \
                 one-line edit: add \"{host}\" to the kind's `mounts` in interface_kinds_tests.rs, and its count and place to its \
                 row in {REGISTER} (read the row first: what the kind is fed and which options a variation uses)",
                kind.words, kind.component
            ));
        }
    }
    for host in listed {
        faults.push(format!(
            "KIND \"{}\" (`{}`): listed as mounted at `{host}`, but no markup mounts it there: remove it from the kind's \
             `mounts` in interface_kinds_tests.rs and from its row's count in {REGISTER}",
            kind.words, kind.component
        ));
    }
    // Where the kind is declared: the file the register names.
    let homes: Vec<&str> = files
        .iter()
        .filter(|m| m.comps.iter().any(|c| c.name == kind.component) || m.els.iter().any(|e| e.id.as_deref() == Some(kind.component)))
        .map(|m| m.rel.as_str())
        .collect();
    if homes != [kind.file] {
        faults.push(format!("KIND \"{}\": `{}` is declared in {homes:?}, the register says {}", kind.words, kind.component, kind.file));
    }
}

fn rule_exists(tests: &[Src], rule: &str) -> bool {
    let decl = format!("fn {rule}(");
    tests.iter().any(|s| s.text.match_indices(&decl).any(|(i, _)| s.text[..i].trim_end().ends_with("#[test]")))
}

/// Every rule a kind names is a test of the crate.
fn rules_exist(kind: &Kind, tests: &[Src], faults: &mut Vec<String>) {
    for rule in kind.rules {
        if !rule_exists(tests, rule) {
            faults.push(format!("KIND \"{}\": its rule `{rule}` is no test of the crate", kind.words));
        }
    }
}

/// RULE (the owner's rule 6): NO KIND IS BUILT TWICE. See the header: (a) no block of a registered kind outside its
/// component, (b) every mount of a kind at a listed host, (c) every rule a kind names is a test.
///
/// FALSIFIER (run red, `clr6-red`): the planted file `ui/zz_red_clr6.slint` (a third `PhotoMenu` mount, a `ModalLayer`
/// holding its own `SolidPanel`, a `GlassPanel` holding `MenuItem` rows, a `GlassReg.push(` in a rectangle of its own).
#[test]
fn no_kind_is_built_twice() {
    let ui: Vec<Markup> = slint_sources().iter().map(scan).collect();
    let tests: Vec<Src> = rust_sources().into_iter().filter(|s| is_test_file(&s.rel)).collect();
    let mut faults = Vec::new();
    for kind in KINDS {
        copies(kind, &ui, &tests, &mut faults);
        mounts(kind, &ui, &mut faults);
        rules_exist(kind, &tests, &mut faults);
    }
    assert!(faults.is_empty(), "{} fault(s) of the interface kinds' register ({REGISTER}):\n{}", faults.len(), faults.join("\n"));
}
