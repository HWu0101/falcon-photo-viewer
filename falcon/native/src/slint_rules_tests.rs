//! THE RULES OF THE SLINT SOURCES: the few facts about the markup that no behaviour test can hold, each a named test.
//!
//! What belongs here: "one place writes this", "no file but X names this", "this component holds none of that". What
//! does not: a quoted line of markup, a count of how often a binding is written, a cut of a file by a comment's or a
//! handler's words. Those pin spelling; they were removed in the clean-up's step 1.0 (22 November 2026, the owner:
//! "2 is approved too") and none is added again.
//!
//! Every rule searches ALL markup files through `test_source` (or finds the file that DECLARES a thing), so moving a
//! component to another file leaves it green. Where a rule has to name a file, its comment says why.
//!
//! How to add a rule: the header of `source_rules_tests.rs` (search every file, anchor on what the thing IS, name the
//! falsifier). The helpers that read source live in `test_source.rs`; the few parsers below (a panel's parts, an
//! element's own bindings, the gesture arms) each serve the one group of rules that stands under them.

use crate::test_source::{block, block_from, code_lines, file_declaring, name_at, names, product, rust_sources, slint_sources, uses_in, Src};

/// RULE: the size "rounded up to an even number of real pixels" is worked out by ONE function of the markup, and that
/// function holds the only `Math.ceil(` of the file that declares it.
///
/// Why no behaviour test: the numbers the function gives are tested by behaviour (`even_hosts_tests`,
/// `the_even_size_lives_in_one_function`); that no SECOND function or copy of the rounding exists beside it is a fact
/// about the source alone: a copy would give the same numbers today and drift later.
///
/// FALSIFIER: a second `public pure function even-px(` in any markup file, or another `Math.ceil(` in the theme file.
#[test]
fn the_even_size_is_rounded_in_one_function() {
    let ui = slint_sources();
    let declaration = "public pure function even-px(";
    assert_eq!(uses_in(&ui, declaration).iter().map(|(_, n)| n).sum::<usize>(), 1, "one function in all the markup");
    let home = file_declaring(&ui, declaration);
    assert_eq!(home.text.matches("Math.ceil(").count(), 1, "{}: the rounding is written once", home.rel);
    assert!(block(&ui, declaration).contains("Math.ceil("), "and that one rounding is the function's own");
}

/// RULE: the files of the title bar's row and of the two show handles (the hosts whose sizes come from
/// `Theme.even-px`) do no arithmetic on the display's scale themselves.
///
/// Why no behaviour test: a host that copied the arithmetic would be the same size at every scale the rig can set.
/// Why it names files: the rule is about these hosts' files as wholes ("none of its lines names the scale"); other
/// markup files use the scale for other, legitimate things (the tiles' whole-pixel placement, the Library's bar).
/// When a host moves to another file, add that file here.
///
/// FALSIFIER: `width: Math.ceil(34px * Theme.device-scale / 2px) * 2px / Theme.device-scale;` in hud.slint.
#[test]
fn the_even_hosts_do_no_scale_arithmetic_of_their_own() {
    let ui = slint_sources();
    for host in ["ui/hud.slint", "ui/edges.slint", "ui/toolbar.slint"] {
        let src = ui.iter().find(|s| s.rel == host).unwrap_or_else(|| panic!("{host} is a markup file"));
        assert!(!src.text.contains("device-scale"), "{host}: arithmetic on the display scale of its own");
        assert!(src.text.contains("Theme.even-px("), "{host}: its hosts' sizes come from `Theme.even-px`");
    }
}

/// RULE: the mouse-over card (`HoverPreview`) is display only: its component holds no pointer surface, no focus
/// scope, no opacity, no animation and no clip (each would add a layer or catch the pointer over the tile under it),
/// its rim is the shared `GlassPanel`, and it has no conditional binding at all.
///
/// Why no behaviour test: a card WITH a pointer surface behaves the same in the rig (the card never sits under the
/// pointer there); the cost is a layer and a stolen hover in the real window.
///
/// FALSIFIER: add `opacity: 0.99;` inside `HoverPreview`.
#[test]
fn the_hover_card_is_display_only() {
    let ui = slint_sources();
    let card = block(&ui, "export component HoverPreview");
    for banned in ["TouchArea", "FocusScope", "opacity:", "animate ", "clip:"] {
        assert!(!card.contains(banned), "the hover card holds `{banned}`: it is display only and adds no layer of its own");
    }
    assert!(card.contains("GlassPanel {"), "its rim is the shared panel look");
    assert!(!card.contains(" ? "), "no conditional binding inside the card");
}

/// RULE: the small vertical scroll bar is ONE component (`MiniVBar`), and the arithmetic of its thumb and track
/// (`thumbh`, `trackh`) is written in that component's file and nowhere else.
///
/// Why no behaviour test: a second, inline copy of the bar draws the same today; the rule is that there is no copy
/// to drift.
///
/// FALSIFIER: paste the thumb's height arithmetic into the window's markup as `property <length> thumbh: ...`.
#[test]
fn the_small_scroll_bar_is_one_component() {
    let ui = slint_sources();
    let declaration = "export component MiniVBar";
    assert_eq!(uses_in(&ui, declaration).iter().map(|(_, n)| n).sum::<usize>(), 1, "one declaration in all the markup");
    let home = &file_declaring(&ui, declaration).rel;
    for term in ["thumbh", "trackh"] {
        let elsewhere: Vec<_> = uses_in(&ui, term).into_iter().filter(|(f, _)| f != home).collect();
        assert!(elsewhere.is_empty(), "`{term}` outside {home}: {elsewhere:?}");
    }
}

/// RULE: the dark glass's two colours (black 55 %, its white 10 % line) are written as values in ONE file, the one
/// that declares the token `dark-glass`; every other markup file names the tokens.
///
/// Why no behaviour test: a copied value draws the same colour until the token changes.
///
/// FALSIFIER: `background: #0000008c;` in edges.slint.
#[test]
fn the_dark_glass_colours_are_written_once() {
    let ui = slint_sources();
    let home = &file_declaring(&ui, "in-out property <color> dark-glass:").rel;
    for value in ["#0000008c", "#ffffff1a"] {
        let elsewhere: Vec<_> = uses_in(&ui, value).into_iter().filter(|(f, _)| f != home).collect();
        assert!(elsewhere.is_empty(), "the dark glass's value {value} copied outside {home}: {elsewhere:?}");
    }
}

// ---- The big panels' glass (the sweep of steps B2 and A8): which ink and which glass a thing on a big panel takes.
//
// These three rules are about WHICH colour a word, a control or a hover on a big panel's glass takes, not about how
// the line is written: a panel's ink is a call that hands the panel's flag on (`Theme.on-mute(BigGlass.cf)`); a window
// property declared from the flag would count as well, and the rules hold for both.

/// The ten dialogs (each a big panel since A8), by the key of its dim (`dim-cf`) and of its glass flag (`BigGlass.cf`).
const DIALOGS: [&str; 10] = ["cf", "rot", "exp", "wel", "asc", "upd", "font", "pdel", "ddel", "abt"];

/// The big panels' parts, each with its key: Settings, the Review panel and the notifications panel (each from its
/// panel's element to its list's fade: the panel's own rows), and every dialog (its host, the element shown on its
/// dim's one condition). Found by the elements' names in whichever file holds them.
fn big_parts(ui: &[Src]) -> Vec<(&'static str, &str)> {
    let mut parts = vec![];
    for (key, from, to) in [("set", "setpanel := ", "setfade := "), ("sel", "selpanel := ", "selfade := "), ("ev", "evpanel := ", "evfade := ")] {
        let home = &file_declaring(ui, from).text;
        let a = home.find(from).expect("found above");
        let b = a + home[a..].find(to).unwrap_or_else(|| panic!("`{to}` after `{from}`: the panel's list fade"));
        parts.push((key, &home[a..b]));
    }
    for key in DIALOGS {
        parts.push((key, block(ui, &format!("if root.dim-{key} :"))));
    }
    parts
}

/// The names that stand for panel `key`'s glass: its flag `BigGlass.<key>`, and every window property whose
/// declaration reads that flag (none today: the panels' inks are calls with the flag, `Theme.on-mute(BigGlass.set)`).
fn panel_names(ui: &[Src], key: &str) -> Vec<String> {
    let flag = format!("BigGlass.{key}");
    let mut found = vec![flag.clone()];
    for src in ui {
        for line in code_lines(&src.text) {
            let Some((_, decl)) = line.split_once("property <") else { continue };
            let Some((_, rest)) = decl.split_once('>') else { continue };
            let Some((name, value)) = rest.split_once(':') else { continue };
            if names(value, &flag) {
                found.push(format!("root.{}", name.trim()));
            }
        }
    }
    found
}

/// RULE (A8, S1): NO WORD ON A DIALOG'S GLASS IS COLOURED WITH THE GREY TOKEN DIRECTLY. Inside every dialog's host, no
/// `color:` binding is the bare `Theme.text-mute`: each grey word takes its dialog's ink, which follows the dialog's
/// own glass this frame (the text white on its glass, the token without it).
///
/// Why no behaviour test: the inks themselves are tested by behaviour (`the_inks_on_a_surfaces_glass_are_themes_functions_of_its_flag`
/// reads the inks for each flag); a word that skipped its ink and named the token would draw the same
/// grey with the glass off, and the rig cannot read the colour of every one of the dialogs' words. The rule holds
/// for both spellings of an ink (a window property or a call with the flag): neither is the bare token.
///
/// FALSIFIER: the rotations reminder's text back on `color: Theme.text-mute;`: "rot: a word reads the grey token".
#[test]
fn every_word_on_a_dialogs_glass_takes_its_dialogs_ink() {
    let ui = slint_sources();
    let token = "Theme.text-mute";
    let mut words = 0;
    for key in DIALOGS {
        let host = block(&ui, &format!("if root.dim-{key} :"));
        for line in code_lines(host) {
            for at in name_at(line, "color:") {
                words += 1;
                let value = line[at + "color:".len()..].trim_start();
                assert!(name_at(value, token).next() != Some(0), "{key}: a word reads the grey token directly: {}", line.trim());
            }
        }
    }
    // (The About dialog draws its words in its own component; the hosts together still hold the words.)
    assert!(words >= 9, "the dialogs' coloured words are found ({words}); if they moved into components, point this rule at them");
}

/// RULE (B2 and A8, the sweep's rule 1): EVERY CONTROL INSIDE A BIG PANEL TAKES ITS OWN PANEL'S GLASS. Each button,
/// chip, switch, text field and segmented track mounted inside Settings, the Review panel, the notifications panel or
/// a dialog hands on its own panel's glass (its `glass:` input names the panel's flag, or its `bg:` the panel's well;
/// a toggle row in a block hands on its block instead), and none names another panel's. The rule holds wherever a
/// dialog's buttons stand: a dialog's row of buttons (`DialogButtons`, mounted in its host) is such a mount and hands
/// its panel's flag on, and the row hands its own `glass` to every `ActionBtn` it draws.
///
/// Why no behaviour test: each control's look on glass is tested by behaviour where it is built; that every one of
/// the about 200 mounts passes the RIGHT panel's flag is a fact about the mounts: a mount without it draws the opaque
/// rest only while that panel's glass is on, which the rig does not draw. The rule reads the flag through either
/// spelling of a panel's ink.
///
/// FALSIFIERS: drop `glass: BigGlass.ev; ` from the notifications row's Undo: "ev: a PillBtn ... takes its panel's
/// glass"; drop `glass: BigGlass.ddel;` from the forget-display dialog's row: "ddel: a DialogButtons ... takes its
/// panel's glass"; drop `glass: root.glass;` from the `ActionBtn` of `DialogButtons`: "DialogButtons: a button that
/// does not take the row's glass".
#[test]
fn every_control_inside_a_big_panel_takes_its_own_panels_glass() {
    let ui = slint_sources();
    let kinds = ["PillBtn", "ActionBtn", "OptionChip", "SelectedChip", "Chip", "ToggleTrack", "ToggleRow", "TextField", "CountRow", "Seg", "CustomSeg", "KeyHint", "BenchRecCard", "DialogButtons"];
    let parts = big_parts(&ui);
    let all: Vec<(&str, Vec<String>)> = parts.iter().map(|(key, _)| (*key, panel_names(&ui, key))).collect();
    let (mut seen, mut rows) = (0, 0);
    for (key, part) in &parts {
        let mine = &all.iter().find(|(k, _)| k == key).expect("each part's names").1;
        let mut at = 0;
        for line in part.split_inclusive('\n') {
            let code = line.split("//").next().unwrap_or("");
            let mount = kinds.iter().find_map(|k| name_at(code, &format!("{k} {{")).next().map(|i| (k, i)));
            if let Some((kind, i)) = mount {
                let el = block_from(part, at + i);
                let hands_on = code_lines(el).any(|l| {
                    ["glass:", "bg:"].iter().any(|input| name_at(l, input).any(|n| mine.iter().any(|m| names(&l[n..], m))))
                });
                let in_a_block = *kind == "ToggleRow" && el.contains("blk:");
                assert!(hands_on || in_a_block, "{key}: a {kind} at byte {at} takes its panel's glass: {}", &el[..el.len().min(160)]);
                for (other, theirs) in all.iter().filter(|(k, _)| k != key) {
                    assert!(!theirs.iter().any(|m| names(el, m)), "{key}: a {kind} names the panel {other}'s glass");
                }
                if *kind == "DialogButtons" {
                    rows += 1;
                } else {
                    seen += 1;
                }
            }
            at += line.len();
        }
    }
    // The row's buttons take the glass the dialog handed the row.
    let row = block(&ui, "export component DialogButtons");
    let mut buttons = 0;
    for at in name_at(row, "ActionBtn {") {
        let el = block_from(row, at);
        let takes = code_lines(el).any(|l| name_at(l, "glass:").any(|n| names(&l[n..], "root.glass")));
        assert!(takes, "DialogButtons: a button that does not take the row's glass: {}", &el[..el.len().min(160)]);
        buttons += 1;
    }
    assert!(buttons >= 1, "DialogButtons draws its buttons as `ActionBtn`s");
    // (The buttons of the two delete dialogs, the rotation reminder, the update prompt, the Mac association prompt's last row, the confirmation, the welcome and the export sheet's two rows stand in their rows, outside this count.)
    assert!(seen >= 161, "the controls looked at ({seen})");
    assert!(rows >= 9, "the dialogs' rows of buttons looked at ({rows})");
}

/// RULE (B2 and A8, the sweep's rule 2): A HOVER INSIDE A BIG PANEL IS THE ONE HOVER ON GLASS while the panel's glass
/// is drawn. No line inside a big panel names an opaque flatten (`hover-flat`, `well-hover`, `block-hover`) without
/// naming its panel's flag (or its block's slot, `BigGlass.on(`); and where that flag chooses between two colours
/// (`<flag> ? a : b`), the colour it picks on glass is never an opaque flatten (it is the one hover on glass
/// `Theme.hover`, the dark glass's hover, or the dark glass's own rest fill).
///
/// Why no behaviour test: the hover colours are tested by behaviour where the rig reaches them (the "Rated" label);
/// that no other hover of the about 50 inside the panels skips its panel's flag is a fact about the markup, and an
/// opaque flatten looks right while the glass is off. A hover spelled as a call that hands the flag on names it too.
///
/// FALSIFIER: the "Rated" label's `rlblta.has-hover ? Theme.hover-flat-block : transparent;`: "sel: an opaque
/// flatten without the one hover on glass".
#[test]
fn every_hover_inside_a_big_panel_is_the_one_hover_on_glass() {
    let ui = slint_sources();
    let on_glass = |rest: &str| {
        let pick = rest.trim_start().strip_prefix('?').map(str::trim_start).unwrap_or("");
        let first = pick.split(|c: char| c.is_whitespace() || c == ':' || c == ')' || c == ';').next().unwrap_or("");
        !["hover-flat", "well-hover", "block-hover"].iter().any(|t| first.contains(t))
    };
    for (key, part) in big_parts(&ui) {
        let mine = panel_names(&ui, key);
        for line in code_lines(part) {
            if !["hover-flat", "well-hover", "block-hover"].iter().any(|t| line.contains(t)) {
                continue;
            }
            let mut flagged = false;
            for m in &mine {
                for at in name_at(line, m) {
                    flagged = true;
                    let rest = &line[at + m.len()..];
                    if rest.trim_start().starts_with('?') {
                        assert!(on_glass(rest), "{key}: its flag picks an opaque flatten on glass: {}", line.trim());
                    }
                }
            }
            for at in name_at(line, "BigGlass.on(") {
                flagged = true;
                let (mut depth, mut close) = (0, line.len());
                for (i, c) in line[at..].char_indices() {
                    depth += match c { '(' => 1, ')' => -1, _ => 0 };
                    if c == ')' && depth == 0 {
                        close = at + i + 1;
                        break;
                    }
                }
                let rest = &line[close..];
                assert!(!rest.trim_start().starts_with('?') || on_glass(rest), "{key}: a block's slot picks an opaque flatten on glass: {}", line.trim());
            }
            assert!(flagged, "{key}: an opaque flatten without the one hover on glass: {}", line.trim());
        }
    }
}

/// How often the code lines of `text` name `name` as a whole (see `test_source::names`).
fn count_names(text: &str, name: &str) -> usize {
    code_lines(text).map(|l| name_at(l, name).count()).sum()
}

/// RULE (A7, S3 and P6 B): THE SCROLL BARS' LIGHT LOOK ON THE SOFT EDGE IS DRAWN IN ONE PLACE. The light look's
/// tokens (`Theme.edge-track`, `Theme.edge-thumb-hot`, `Theme.bar-rim`) are named only inside the shared drawing,
/// the components `BarTrack` and `BarThumb`, wherever they are declared; every bar that takes the look passes `soft`
/// to them. (`Theme.edge-thumb` is also the grid hairline's ink, SE22, so it is not in the list.)
///
/// Why no behaviour test: the colours are measured offscreen (`stage_look.rs`, `slider_check`) on the bars that
/// exist; a host that drew its own copy of the light look would match them until the look is tuned.
///
/// FALSIFIER: `background: Theme.edge-track;` on a host's bar in the window's markup.
#[test]
fn the_scroll_bars_light_look_is_drawn_in_one_place() {
    let ui = slint_sources();
    let shared = [block(&ui, "export component BarTrack"), block(&ui, "export component BarThumb")];
    for token in ["Theme.edge-track", "Theme.edge-thumb-hot", "Theme.bar-rim"] {
        let all: usize = ui.iter().map(|s| count_names(&s.text, token)).sum();
        let inside: usize = shared.iter().map(|b| count_names(b, token)).sum();
        assert!(inside > 0, "{token}: the shared drawing names it");
        assert_eq!(all, inside, "{token} is named outside `BarTrack` / `BarThumb`");
    }
}

/// RULE (A9, the coordinator's "layers" finding 3): A TILE'S ROUNDED CLIP HOLDS NO SHADOW BUT THE TILE'S OWN, AND THAT
/// ONE IS OFF ON THE GLASS SIDE. Inside the rounded clip of each kind of tile (the filmstrip's `FilmThumb`, the Review
/// panel's `SelTile`, the grid's `GridThumb`) at most one element casts a drop shadow, and its colour names
/// `glass-side` (transparent there); the shadow's share inside the slot is `SlotShade`'s, mounted by the tile in plain
/// rectangular clips.
///
/// Why no behaviour test: a shadow inside the clip grows the clip's layer by its blur (Slint counts a shadow's bounds
/// whatever its colour), so the layer lands on a fraction of a real pixel at 125, 150 and 175 % and the picture is
/// drawn back resampled; the rig has no layers and draws nothing, and the offscreen frames are at whole scales.
///
/// FALSIFIER: `drop-shadow-blur: 4px; drop-shadow-color: #0004;` on an element inside `FilmThumb`'s `content`.
#[test]
fn a_tiles_rounded_clip_holds_no_shadow_but_its_own() {
    let ui = slint_sources();
    for (tile, clip) in [("FilmThumb", "content := "), ("SelTile", "imgbox := "), ("GridThumb", "content := ")] {
        let component = block(&ui, &format!("export component {tile} "));
        let at = component.find(clip).unwrap_or_else(|| panic!("{tile}: its rounded clip `{clip}`"));
        let shadows: Vec<&str> = code_lines(block_from(component, at)).filter(|l| name_at(l, "drop-shadow-color:").next().is_some()).collect();
        assert!(shadows.len() <= 1, "{tile}: a shadow inside the tile's rounded clip besides the tile's own: {shadows:?}");
        assert!(shadows.iter().all(|l| names(l, "glass-side")), "{tile}: the tile's own shadow is off on the glass side: {shadows:?}");
        assert!(names(component, "SlotShade"), "{tile}: the shadow round and inside the slot is `SlotShade`'s");
    }
}

/// Every `Rectangle { … }` block's OWN bindings (depth 1 only: nested children, struct literals and callback bodies
/// are skipped), with `//` comments stripped, paired with the line the block opens on. A plain-fill hairline can spell
/// its size on one line and its background on the next, and a line-at-a-time scan cannot see that.
fn rect_own_bindings(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = src[from..].find("Rectangle {") {
        let open = from + rel + "Rectangle {".len();
        let line = src[..open].lines().count();
        let mut depth = 1usize;
        let mut own = String::new();
        for c in src[open..].chars() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            if depth == 1 {
                own.push(c);
            }
        }
        out.push((line, code_lines(&own).collect::<Vec<_>>().join("\n")));
        from = open;
    }
    out
}

/// RULE (W1 / H14): EVERY HAIRLINE IS THE SHARED `AaHairline`; NO MARKUP FILE DRAWS ONE AS A PLAIN FILL. `Theme.divider`
/// is never a `background:` (it is a `tint:` or a `border-color:`), and no `Rectangle` anywhere is a 1 px or 1.5 px
/// line with a filled background and no border or shadow binding (which would compile to a plain, unantialiased
/// fill).
///
/// Why no behaviour test: the audit's H14 was one token drawn at two weights; a plain fill draws a line of the right
/// size in the rig, and its weight differs only on a real device grid at 125 to 175 %. The rule covers the hairlines
/// that are not written yet.
///
/// FALSIFIER: `Rectangle { height: 1px; background: Theme.divider; }` in any markup file.
#[test]
fn no_plain_fill_hairline_survives_in_the_markup() {
    let ui = slint_sources();
    let mut offenders: Vec<String> = Vec::new();
    for src in &ui {
        for (n, line) in src.text.lines().enumerate() {
            let code = line.trim();
            if !code.starts_with("//") && code.contains("background: Theme.divider") {
                offenders.push(format!("{}:{}: `Theme.divider` as a plain fill: {code}", src.rel, n + 1));
            }
        }
        for (line, own) in rect_own_bindings(&src.text) {
            let bordered = own.contains("border-") || own.contains("drop-shadow");
            let filled = own.contains("background:") && !own.contains("background: transparent");
            let hairline = ["width: 1px", "height: 1px", "width: 1.5px", "height: 1.5px"].iter().any(|k| own.contains(k));
            if !bordered && filled && hairline {
                offenders.push(format!("{}:{line}: {}", src.rel, own.split_whitespace().collect::<Vec<_>>().join(" ")));
            }
        }
    }
    assert!(offenders.is_empty(), "a 1px PLAIN FILL in the markup: every hairline is the shared `AaHairline`:\n{}", offenders.join("\n"));
}

/// RULE (A10, R4): THE MENU ICONS ALONE CARRY THE RENDERER'S FITTING SIGNAL, AT THE RENDERER'S OWN VALUE. The patched
/// renderer fits a path to the pixel grid when its miter limit equals its constant `FIT_MITER`; the menus' row icons
/// (`MenuGlyph`) ask for that through their `fit-signal`, which equals the constant, and no markup outside that
/// component sets a miter limit at all.
///
/// Why no behaviour test: the rig does not render, and a signal that drifted from the renderer's value (or a second
/// icon that set a miter limit) changes pixels only under the real renderer, at fractional scales. The rule spans the
/// markup and the vendored renderer's source, so it reads both; the renderer's file is named because the constant is
/// that file's.
///
/// FALSIFIER: `property <float> fit-signal: -3;` in `MenuGlyph`, or `stroke-miter-limit: 4;` on another icon's path.
#[test]
fn the_menu_icons_alone_carry_the_renderers_fitting_signal() {
    let ui = slint_sources();
    let glyph = block(&ui, "export component MenuGlyph ");
    let everywhere: usize = ui.iter().map(|s| count_names(&s.text, "stroke-miter-limit")).sum();
    let inside = count_names(glyph, "stroke-miter-limit");
    assert!(inside > 0 && everywhere == inside, "a miter limit outside `MenuGlyph` ({everywhere} in all, {inside} inside)");
    let renderer = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../vendor/i-slint-renderer-femtovg/exact_paths.rs")).expect("the vendored renderer's paths");
    let number = |text: &str, after: &str| -> f32 {
        let at = text.find(after).unwrap_or_else(|| panic!("`{after}`")) + after.len();
        let end = at + text[at..].find(';').expect("its `;`");
        text[at..end].trim().parse().unwrap_or_else(|_| panic!("`{after}` is a plain number"))
    };
    let fit = number(&renderer, "pub(crate) const FIT_MITER: f32 =");
    let signal = number(glyph, "property <float> fit-signal:");
    assert_eq!(signal, fit, "the menu icons' signal is the renderer's `FIT_MITER`");
}

/// RULE (IC13): THE ICON GREY'S VALUE IS WRITTEN ONCE. `#e8e8e8` (the icons at rest on solid surfaces) is written in
/// one markup file, the one that declares the token `icon`; every other file names the token. (The icon white on the
/// glass is the text white `#f7f7f7`, which other things write on purpose, so it is not in the rule.)
///
/// Why no behaviour test: the token's value is read by behaviour (`the_icons_take_their_own_greys_split_by_surface`);
/// a copied value draws the same grey until the token changes.
///
/// FALSIFIER: `tint: #e8e8e8;` on an icon in the title bar's markup.
#[test]
fn the_icon_grey_is_written_once() {
    let ui = slint_sources();
    let home = &file_declaring(&ui, "in-out property <color> icon:").rel;
    let elsewhere: Vec<_> = ui.iter().filter(|s| &s.rel != home).filter(|s| code_lines(&s.text).any(|l| l.to_ascii_lowercase().contains("#e8e8e8"))).map(|s| &s.rel).collect();
    assert!(elsewhere.is_empty(), "the icon grey's value copied outside {home}: {elsewhere:?}");
}

/// RULE (CL3, "A · 35 % everywhere"): A SWITCHED-OFF CONTROL DIMS TO 35 %, NEVER TO THE OLD 45 OR 55 %. No markup file
/// writes a switched-off dim at another level: no `? 1.0 : 0.45` / `? 1.0 : 0.55` (or `? 1 : ...`) and no `opacity:`
/// binding that falls back to 0.45 or 0.55. (The scroll bars' hover look, `? 0.55 : 1.0`, and its `-k: 0.55`
/// properties are a look under the pointer, not a switched-off control.)
///
/// Why no behaviour test: the menu row's 35 % is read by behaviour (`a_switched_off_control_dims_to_35_percent_everywhere`);
/// the rig cannot read every host's opacity in every switched-off state, and the rule covers the hosts not written
/// yet.
///
/// FALSIFIER: `opacity: root.cmp-has-raw ? 1.0 : 0.55;` in the window's markup.
#[test]
fn a_switched_off_control_never_dims_to_the_old_levels() {
    let ui = slint_sources();
    let mut found = vec![];
    for src in &ui {
        for (n, line) in src.text.lines().enumerate() {
            let Some(line) = code_lines(line).next() else { continue };
            let ternary = ["? 1.0 : 0.45", "? 1.0 : 0.55", "? 1 : 0.45", "? 1 : 0.55"].iter().any(|p| line.contains(p));
            let fallback = names(line, "opacity:") && (line.trim_end().ends_with(": 0.45;") || line.trim_end().ends_with(": 0.55;"));
            if ternary || fallback {
                found.push(format!("{}:{}: {}", src.rel, n + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "a switched-off dim at another level than 35 %:\n{}", found.join("\n"));
}

/// RULE, A2 (15 November 2026; the owner: "my original concern is that it might be using wrong icons as I saw some old flag
/// icons and stuff back then"; 5b "every place still drawing an old icon takes the new set's"): NO RETIRED DRAWING IS
/// LEFT ANYWHERE IN THE INTERFACE, by component name or by path data, and the line icons live in ONE file: every
/// icon is a component of the icons' file (`glyphs.slint` today), so an old copy cannot survive in a corner. The only Paths outside it are four:
/// the checkbox tick and the rating star's outline (not icons), and the watermark presets' pencil and bin, which the
/// set has no drawing chosen for (listed for the owner in A2's report, not changed).
/// A2b (the review's finding 9): the 21 menu drawings of 14 November are listed too, and every whole drawing is matched
/// by its NUMBERS, so it is found however it is spelled (`commands: "M 4 2.5 L 4 14 …"`, `MoveTo { x: 4; y: 2.5; }
/// LineTo …`, or a `LineIcon`'s `d:`). Where the set's drawing for one scale has exactly an old drawing's numbers (at
/// 100 % the rule left the minimise line, the square, the close X and the filmstrip icon where they were drawn; what
/// made those old was the renderer's fit and the square ends, which `LineIcon` ended; and the menu rows' set "E" is
/// drawn from the 14 November sources, centred, of which the immersive corners, 17, were centred already: what made
/// that one old was its 1.4 px line and its unfitted place), that one arm is named below and nothing else may carry
/// those numbers.
///
/// Why no behaviour test (a RULE, moved here in the clean-up's step 1.0): the rig draws nothing, and an old drawing
/// left in a corner draws a plausible icon; only "no file holds the old numbers, and the icons live in one file" covers
/// the corners nobody looks at. The icons' file is found by its declaration of `LineIcon`.
///
/// FALSIFIER: put back any of the drawings below (the three frames over a line, the rule and dots, the ring pins, the
/// old asterisk, folder, flag, reject box, pin, rotate ring, window marks, the 14 November title-bar paths and menu
/// drawings) in any spelling, or draw an icon with an inline Path outside
/// `glyphs.slint`, and this fails.
#[test]
fn no_place_draws_a_retired_icon() {
    let ui = slint_sources();
    let icons_home = file_declaring(&ui, "export component LineIcon").rel.clone();
    let files: Vec<(String, String)> = ui.iter().map(|s| (s.rel.clone(), s.text.clone())).collect();
    // code only: a retired name may still be told in a comment's history
    let code = |s: &str| s.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
    let retired_names = ["FilmFrameBlock", "GridGlyph", "GridDotBlock", "RotateGlyphCCW"];
    // fragments, matched as text
    let retired_text = [
        ("the old asterisk", "2.410959"),
        ("the old reject box", "MoveTo { x: 2.6; y: 3.4; }"),
        ("the old rotate ring", "A 5.2 5.2"),
        ("the old restore mark", "MoveTo { x: 2; y: 2; } LineTo { x: 2; y: 0; }"),
        ("a ring pin", "border-color: root.pinned ? Theme.accent : root.icon-ink;"),
    ];
    // whole drawings, matched by their numbers in any spelling
    let retired_drawings = [
        ("the old flag", "MoveTo { x: 4; y: 2.5; } LineTo { x: 4; y: 14; }"),
        ("the old minimise line", "MoveTo { x: 3.5; y: 8; } LineTo { x: 12.5; y: 8; }"),
        ("the old close X", "MoveTo { x: 4; y: 4; } LineTo { x: 12; y: 12; } MoveTo { x: 12; y: 4; } LineTo { x: 4; y: 12; }"),
        ("the 14 November asterisk", "M 8 2.410959 L 8 13.589041 M 3.342466 4.926027 L 12.657534 11.073973 M 12.657534 4.926027 L 3.342466 11.073973"),
        ("the 14 November folder", "M 2 3.75 L 6 3.75 L 7.5 5.25 L 14 5.25 L 14 12.25 L 2 12.25 Z"),
        ("the 14 November flag", "M 4 2.5 L 4 14 M 4 3 L 13 3 L 10.5 6 L 13 9 L 4 9"),
        ("the 14 November bell", "M 4 10.35 L 4 6.85 C 4 5.78913 4.42143 4.77172 5.17157 4.02157"),
        ("the 14 November maximise square", "M 3.5 3.5 L 12.5 3.5 L 12.5 12.5 L 3.5 12.5 Z"),
        ("the 14 November pin", "M 6.5 2.25 L 6.5 6.25 L 4.5 9.25 L 11.5 9.25 L 9.5 6.25 L 9.5 2.25 Z"),
        ("the 14 November reject box", "M 2.6 3.4 L 13.4 3.4 L 13.4 6.4 L 2.6 6.4 L 2.6 3.4"),
        ("the 14 November speedometer", "M 2.5 12.199 C 2.10192 11.2859 1.93742 10.2881 2.02133 9.29555"),
        ("the 14 November Compare panes", "M 2 3.5 L 7 3.5 L 7 12.5 L 2 12.5 Z M 9 3.5 L 14 3.5 L 14 12.5 L 9 12.5 Z"),
        ("the 14 November filmstrip view icon", "M 2 3.5 L 14 3.5 L 14 12.5 L 2 12.5 Z M 2 9.5 L 14 9.5 M 5 9.5 L 5 12.5 M 8 9.5 L 8 12.5 M 11 9.5 L 11 12.5"),
        ("the 14 November grid view icon", "M 14 3.5 L 2 3.5 L 2 12.5 L 14 12.5 Z M 9 3.5 L 9 12.5 M 5.5 3.5 L 5.5 12.5 M 2 8 L 9 8"),
        ("the 14 November menu drawing 1", "M 11.5 7 C 11.5 7.89002 11.2361 8.76004 10.7416 9.50007 C 10.2471 10.2401 9.54434 10.8169 8.72208 11.1575 C 7.89981 11.4981 6.99501 11.5872 6.1221 11.4135 C 5.24918 11.2399 4.44736 10.8113 3.81802 10.182 C 3.18868 9.55264 2.7601 8.75082 2.58647 7.87791 C 2.41283 7.00499 2.50195 6.10019 2.84254 5.27792 C 3.18314 4.45566 3.75991 3.75285 4.49994 3.25839 C 5.23996 2.76392 6.10999 2.5 7 2.5 C 8.26 2.5 9.465 3 10.37 3.87 L 11.5 5 M 11.5 2.5 L 11.5 5 L 9 5"),
        ("the 14 November menu drawing 2", "M 2.5 7 C 2.5 7.89002 2.76392 8.76004 3.25839 9.50007 C 3.75285 10.2401 4.45566 10.8169 5.27792 11.1575 C 6.10019 11.4981 7.00499 11.5872 7.87791 11.4135 C 8.75082 11.2399 9.55264 10.8113 10.182 10.182 C 10.8113 9.55264 11.2399 8.75082 11.4135 7.87791 C 11.5872 7.00499 11.4981 6.10019 11.1575 5.27792 C 10.8169 4.45566 10.2401 3.75285 9.50007 3.25839 C 8.76004 2.76392 7.89002 2.5 7 2.5 C 5.74 2.5 4.535 3 3.63 3.87 L 2.5 5 M 2.5 2.5 L 2.5 5 L 5 5"),
        ("the 14 November menu drawing 3", "M 3.5 2.1875 L 3.5 12.25 M 3.5 2.625 L 11.375 2.625 L 9.1875 5.25 L 11.375 7.875 L 3.5 7.875"),
        ("the 14 November menu drawing 4", "M 2.27344 2.97461 L 11.7234 2.97461 L 11.7234 5.59961 L 2.27344 5.59961 Z M 3.23828 5.59961 L 3.23828 11.3746 L 10.7633 11.3746 L 10.7633 5.59961 M 5.60156 8.1377 L 8.40156 8.1377"),
        ("the 14 November menu drawing 5", "M 4 11.75 L 4 2.5 M 4 3 L 10 3 L 8.6 5.1 L 10 7.2 L 4 7.2 M 2.5 2.5 L 11.5 11.5"),
        ("the 14 November menu drawing 6", "M 5 3.5 L 2.5 6 L 5 8.5 M 2.5 6 L 8.5 6 C 10.16 6 11.5 7.34 11.5 9 C 11.5 10.66 10.16 12 8.5 12 L 6 12"),
        ("the 14 November menu drawing 7", "M 9 3.5 L 11.5 6 L 9 8.5 M 11.5 6 L 5.5 6 C 3.84 6 2.5 7.34 2.5 9 C 2.5 10.66 3.84 12 5.5 12 L 8 12"),
        ("the 14 November menu drawing 8", "M 9.5 2.5 L 4.5 2.5 C 3.39543 2.5 2.5 3.39543 2.5 4.5 L 2.5 9.5 C 2.5 10.6046 3.39543 11.5 4.5 11.5 L 9.5 11.5 C 10.6046 11.5 11.5 10.6046 11.5 9.5 L 11.5 4.5 C 11.5 3.39543 10.6046 2.5 9.5 2.5 Z M 4.75 7.09961 L 6.3 8.64961 L 9.25 5.59961"),
        ("the 14 November menu drawing 9", "M 5 2.5 L 10.5 2.5 C 11.05 2.5 11.5 2.95 11.5 3.5 L 11.5 9 M 7.5 5 L 4 5 C 3.17157 5 2.5 5.67157 2.5 6.5 L 2.5 10 C 2.5 10.8284 3.17157 11.5 4 11.5 L 7.5 11.5 C 8.32843 11.5 9 10.8284 9 10 L 9 6.5 C 9 5.67157 8.32843 5 7.5 5 Z M 4.19922 8.3002 L 5.29922 9.4002 L 7.29922 7.2002"),
        ("the 14 November menu drawing 10", "M 9.5 2.5 L 4.5 2.5 C 3.39543 2.5 2.5 3.39543 2.5 4.5 L 2.5 9.5 C 2.5 10.6046 3.39543 11.5 4.5 11.5 L 9.5 11.5 C 10.6046 11.5 11.5 10.6046 11.5 9.5 L 11.5 4.5 C 11.5 3.39543 10.6046 2.5 9.5 2.5 Z M 5.25 5.25 L 8.75 8.75 M 8.75 5.25 L 5.25 8.75"),
        ("the 14 November menu drawing 11", "M 7 2 L 8.1 5.9 L 12 7 L 8.1 8.1 L 7 12 L 5.9 8.1 L 2 7 L 5.9 5.9 Z"),
        ("the 14 November menu drawing 12", "M 6.09922 3.2002 L 3.39922 3.2002 C 2.73648 3.2002 2.19922 3.73745 2.19922 4.4002 L 2.19922 9.6002 C 2.19922 10.2629 2.73648 10.8002 3.39922 10.8002 L 6.09922 10.8002 C 6.76196 10.8002 7.29922 10.2629 7.29922 9.6002 L 7.29922 4.4002 C 7.29922 3.73745 6.76196 3.2002 6.09922 3.2002 Z M 11.7992 5.5002 C 11.7992 5.05837 11.441 4.7002 10.9992 4.7002 C 10.5574 4.7002 10.1992 5.05837 10.1992 5.5002 L 10.1992 8.5002 C 10.1992 8.94202 10.5574 9.3002 10.9992 9.3002 C 11.441 9.3002 11.7992 8.94202 11.7992 8.5002 Z"),
        ("the 14 November menu drawing 13", "M 10.5992 3.2002 L 7.89922 3.2002 C 7.23648 3.2002 6.69922 3.73745 6.69922 4.4002 L 6.69922 9.6002 C 6.69922 10.2629 7.23648 10.8002 7.89922 10.8002 L 10.5992 10.8002 C 11.262 10.8002 11.7992 10.2629 11.7992 9.6002 L 11.7992 4.4002 C 11.7992 3.73745 11.262 3.2002 10.5992 3.2002 Z M 3.79922 5.5002 C 3.79922 5.05837 3.44105 4.7002 2.99922 4.7002 C 2.55739 4.7002 2.19922 5.05837 2.19922 5.5002 L 2.19922 8.5002 C 2.19922 8.94202 2.55739 9.3002 2.99922 9.3002 C 3.44105 9.3002 3.79922 8.94202 3.79922 8.5002 Z"),
        ("the 14 November menu drawing 14", "M 10.5 3 L 3.5 3 C 2.67157 3 2 3.67157 2 4.5 L 2 9.5 C 2 10.3284 2.67157 11 3.5 11 L 10.5 11 C 11.3284 11 12 10.3284 12 9.5 L 12 4.5 C 12 3.67157 11.3284 3 10.5 3 Z M 2.5 10.25 L 5.5 7.25 L 7.5 9.25 L 8.75 8 L 11.5 10.75 M 9.00156 6.39961 C 9.49862 6.39961 9.90156 5.99667 9.90156 5.49961 C 9.90156 5.00255 9.49862 4.59961 9.00156 4.59961 C 8.50451 4.59961 8.10156 5.00255 8.10156 5.49961 C 8.10156 5.99667 8.50451 6.39961 9.00156 6.39961 Z"),
        ("the 14 November menu drawing 15", "M 2 5.5 C 2 4.95 2.45 4.5 3 4.5 L 4.5 4.5 L 5.5 3 L 8.5 3 L 9.5 4.5 L 11 4.5 C 11.55 4.5 12 4.95 12 5.5 L 12 10 C 12 10.55 11.55 11 11 11 L 3 11 C 2.45 11 2 10.55 2 10 Z M 7.00156 9.64961 C 8.0509 9.64961 8.90156 8.79895 8.90156 7.74961 C 8.90156 6.70027 8.0509 5.84961 7.00156 5.84961 C 5.95222 5.84961 5.10156 6.70027 5.10156 7.74961 C 5.10156 8.79895 5.95222 9.64961 7.00156 9.64961 Z"),
        ("the 14 November menu drawing 16", "M 4.5 2.5 L 11 2.5 C 11.28 2.5 11.5 2.72 11.5 3 L 11.5 8.5 M 8.5 4.75 L 3.75 4.75 C 3.05964 4.75 2.5 5.30964 2.5 6 L 2.5 10.25 C 2.5 10.9404 3.05964 11.5 3.75 11.5 L 8.5 11.5 C 9.19036 11.5 9.75 10.9404 9.75 10.25 L 9.75 6 C 9.75 5.30964 9.19036 4.75 8.5 4.75 Z M 3 10.75 L 5 8.75 L 6.4 10.15 L 7.2 9.35 L 9.25 11.25"),
        ("the 14 November menu drawing 17", "M 2.5 5 L 2.5 2.5 L 5 2.5 M 9 2.5 L 11.5 2.5 L 11.5 5 M 11.5 9 L 11.5 11.5 L 9 11.5 M 5 11.5 L 2.5 11.5 L 2.5 9"),
        ("the 14 November menu drawing 18", "M 7 12 C 9.76142 12 12 9.76142 12 7 C 12 4.23858 9.76142 2 7 2 C 4.23858 2 2 4.23858 2 7 C 2 9.76142 4.23858 12 7 12 Z M 7 6.90039 L 7 10.0004"),
        ("the 14 November menu drawing 19", "M 1.75 3.5 L 5.25 3.5 L 6.5625 4.8125 L 12.25 4.8125 L 12.25 10.9375 L 1.75 10.9375 Z"),
        ("the 14 November menu drawing 20", "M 2.5 4 L 11.5 4 M 5.5 4 L 5.5 2.75 L 8.5 2.75 L 8.5 4 M 3.75 4 L 4.3 11 C 4.34 11.55 4.8 12 5.35 12 L 8.65 12 C 9.2 12 9.66 11.55 9.7 11 L 10.25 4 M 6 6.25 L 6 9.75 M 8 6.25 L 8 9.75"),
        ("the 14 November menu drawing 21", "M 8.01855 5.15039 L 8.12109 5.39746 L 8.3877 5.41797 L 11.0967 5.63477 L 9.0332 7.40332 L 8.83008 7.57812 L 8.89258 7.83789 L 9.52148 10.4805 L 7.20312 9.06543 L 6.97461 8.92578 L 6.74707 9.06543 L 4.42676 10.4814 L 5.05762 7.83789 L 5.12012 7.57812 L 4.91699 7.40332 L 2.85254 5.63477 L 5.56152 5.41797 L 5.82812 5.39746 L 5.93164 5.15039 L 6.97461 2.64062 Z"),
    ];
    // the set's drawings for one scale that have exactly an old drawing's numbers (see above): (component, the arm's
    // text, the old drawing it equals). Each is cut out of the code once before the numbers are matched.
    let coincide = [
        ("export component MinimiseGlyph inherits LineIcon {", "Theme.icon-scale == 0 ? \"M 3.5 8 L 12.5 8\"", "the old minimise line"),
        ("export component MaximiseGlyph inherits LineIcon {", "Theme.icon-scale == 0 ? \"M 3.5 3.5 L 12.5 3.5 L 12.5 12.5 L 3.5 12.5 Z\"", "the 14 November maximise square"),
        ("export component CloseGlyph inherits LineIcon {", "Theme.icon-scale == 0 ? \"M 4 4 L 12 12 M 12 4 L 4 12\" : \"M 4 4 L 12 12 M 12 4 L 4 12\"", "the old close X"),
        ("export component FilmViewGlyph inherits LineIcon {", ": \"M 2 3.5 L 14 3.5 L 14 12.5 L 2 12.5 Z M 2 9.5 L 14 9.5 M 5 9.5 L 5 12.5 M 8 9.5 L 8 12.5 M 11 9.5 L 11 12.5\"", "the 14 November filmstrip view icon"),
        ("export component MenuGlyph inherits Rectangle {", "root.kind == 17 ? \"M 2.5 5 L 2.5 2.5 L 5 2.5 M 9 2.5 L 11.5 2.5 L 11.5 5 M 11.5 9 L 11.5 11.5 L 9 11.5 M 5 11.5 L 2.5 11.5 L 2.5 9\"", "the 14 November menu drawing 17"),
    ];
    let numbers = |s: &str| -> Vec<f64> {
        let mut out = vec![];
        let mut cur = String::new();
        for ch in s.chars().chain(std::iter::once(' ')) {
            if ch.is_ascii_digit() || ch == '.' || (ch == '-' && cur.is_empty()) {
                cur.push(ch);
            } else {
                if let Ok(v) = cur.parse::<f64>() {
                    out.push(v);
                }
                cur.clear();
            }
        }
        out
    };
    let holds = |hay: &[f64], seq: &[f64]| hay.windows(seq.len()).any(|w| w.iter().zip(seq).all(|(a, b)| (a - b).abs() < 5e-6));
    let mut paths_outside = 0;
    for (name, src) in &files {
        let mut c = code(src);
        if *name == icons_home {
            for (decl, arm, what) in coincide {
                let at = c.find(decl).unwrap_or_else(|| panic!("{decl}"));
                let rel = c[at..].find(arm).unwrap_or_else(|| panic!("{what}: the arm that equals it is not where it is named ({decl})"));
                let old = retired_drawings.iter().find(|r| r.0 == what).expect(what).1;
                assert_eq!(numbers(arm.split('"').nth(1).expect("the drawing")), numbers(old), "{what}: the named arm is exactly it");
                c.replace_range(at + rel..at + rel + arm.len(), "COINCIDES");
            }
        }
        for n in retired_names {
            assert!(!c.contains(n), "{name}: the retired `{n}` is still used");
        }
        for (what, p) in retired_text {
            assert!(!c.contains(p), "{name}: {what} is still drawn");
        }
        let hay = numbers(&c);
        for (what, d) in retired_drawings {
            assert!(!holds(&hay, &numbers(d)), "{name}: {what} is still drawn (its numbers, in some spelling)");
        }
        if *name != icons_home {
            paths_outside += c.matches("Path {").count();
        }
    }
    assert_eq!(paths_outside, 4, "a Path outside the icons' file ({icons_home}): draw the icon as a component there");
}

/// The bindings a block's root writes itself: depth 1 only (its children's bodies and its functions', handlers' and
/// animations' bodies are skipped; a child's `name := Kind` header stays), with `//` comments stripped.
fn own_bindings(block: &str) -> String {
    let code = code_lines(block).collect::<Vec<_>>().join("\n");
    let (mut depth, mut own) = (0usize, String::new());
    for c in code.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ if depth == 1 => own.push(c),
            _ => {}
        }
    }
    own
}

/// RULE (B3 and B4, the Library's floating surfaces; moved here in the clean-up's step 1.0; LGLASS, 25 November 2026):
/// THE BOTTOM BAR, THE READING LINE AND THE FLOATING HEADING ARE `SolidPanel`. Each component inherits `SolidPanel` and
/// its root writes no fill and no shadow of its own, so with legacy blur, and in any frame its glass is not drawn, the
/// fill (`Theme.base`) and the shadow (`Theme.shadow-control`) are the shared panel's, and with the new glass the
/// shared panel's `glass` takes both away for the glass drawn under it (`library_glass_tests.rs` reads both looks by
/// behaviour); the bottom bar writes no corner either (its corner is the panel's `Theme.radius`; the reading line and
/// the floating heading take the floating label's 8 on purpose). Each is found by its declaration, wherever it stands.
///
/// Why no behaviour test: a root that wrote the same fill and shadow as `SolidPanel` draws the same today; the rule is
/// that the Library's floating surfaces have one solid look and no copy of it to drift. (The tokens' values are read by
/// behaviour in `library_bottombar_tests.rs`.)
///
/// FALSIFIER: `background: Theme.base;` on `LibraryBottomBar`'s root, or `export component ReadingLine inherits
/// Rectangle`.
#[test]
fn the_librarys_floating_surfaces_are_solid_panel() {
    let ui = slint_sources();
    for (name, corner_of_its_own) in [("LibraryBottomBar", false), ("ReadingLine", true), ("FloatHeading", true)] {
        let component = block(&ui, &format!("export component {name} "));
        assert!(component.starts_with(&format!("export component {name} inherits SolidPanel")), "{name}: its surface is `SolidPanel`");
        let own = own_bindings(component);
        for banned in ["background:", "drop-shadow"] {
            assert!(!own.contains(banned), "{name}: its root writes `{banned}`: the fill and the shadow are `SolidPanel`'s own");
        }
        assert!(corner_of_its_own || !own.contains("border-radius"), "{name}: its corner is `SolidPanel`'s own");
    }
}

/// RULE (B3 and B4; the owner, 19 November 2026: "I did not ask for a rim, so removed it"; moved here in the clean-up's
/// step 1.0): THE BOTTOM BAR'S THREE SWITCHES DRAW NO LINE ON OR INSIDE THEIR TRACKS, in either look, as `Seg`'s track.
/// `FolderTimelineSwitch`, `LevelSwitch` and `SizeSwitch` write no `border-width` and no `border-color` anywhere, and
/// the size switch's icons (`SizeGlyph`) are plain filled rectangles with no border binding at all. Each is found by its
/// declaration, wherever it stands.
///
/// Why no behaviour test: the rig draws nothing, and a line on a track or around an icon's rectangle changes no size or
/// place the rig measures.
///
/// FALSIFIER: `border-width: root.glass ? 1px : 0px; border-color: Theme.dark-glass-rim;` on any of the three tracks.
#[test]
fn the_bottom_bars_switches_draw_no_line_on_their_tracks() {
    let ui = slint_sources();
    for name in ["FolderTimelineSwitch", "LevelSwitch", "SizeSwitch"] {
        let lines: Vec<&str> = code_lines(block(&ui, &format!("export component {name} "))).filter(|l| l.contains("border-width") || l.contains("border-color")).collect();
        assert!(lines.is_empty(), "{name}: a line on or inside its track: {lines:?}");
    }
    let lines: Vec<&str> = code_lines(block(&ui, "export component SizeGlyph ")).filter(|l| l.contains("border-")).collect();
    assert!(lines.is_empty(), "SizeGlyph: its rectangles are plain fills with no line: {lines:?}");
}

// ── THE CLASS: every pointer arm in the markup tells the publish gate, or says why it does not ──────────
//
// Three times a gesture has dropped frames because the gate never heard it: the stage drag (v0.8.176), the
// A/B Compare drag (v0.8.182) and the floating EXIF panel's drag (15 November 2026). Each was found by the
// owner, in use. This row is the check that finds the fourth one first: it walks every `.slint` file under
// `ui/` (through `test_source`, subfolders included), lists every arm a pointer gesture can run (a `moved` arm, a wheel arm, a tile's `drag-move` arm at
// its mount, the window's arm for a Review tile's reported drag (`e.act == TileAct.drag-move`, since the clean-up's
// step 1.7 B (b) wired the panel's tiles once), every `Flickable`, which scrolls on a wheel or a drag with no arm at all, and, since the
// review of 15 November, the two other ways a drag can be spelt: a `pointer-event` arm that reads the move
// kind, and a `changed mouse-x` / `changed mouse-y` handler), and fails for any that neither calls
// `Gesture.input()` nor stands in `ARMS` below with its reason.
//
// WHAT IT DOES NOT SEE (the review's list; nothing in today's markup is any of these): a `moved` callback
// handed to a host under another name (`callback x <=> ta.moved;`); a standard-widgets scroller (ScrollView,
// ListView, Slider), which holds its own Flickable or touch area; a pinch or rotate gesture handler. And what it checks less than fully: a press arm (`pointer-event` on
// the down kind) is not listed at all (the two presses that tell the gate are held by their own rows
// above); a `Why::Rust` row asks only that the stamping line is somewhere in the crate's product code.
//
// A row of `ARMS` fits an arm by its kind and its mark, in whichever markup file the arm stands (the clean-up's
// step 1.0 made the rule independent of moves; a row's `file` says where the arm stands today). Where two rows share a
// kind and a mark (the same binding written in two files), the row's file tells them apart, so moving one of those arms
// to another file needs its row's `file` changed too.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Arm {
    /// `moved => { … }`: a pointer move while the button is held on that touch area (Slint calls the arm
    /// only then, so a hover never reaches one).
    Moved,
    /// `scroll-event(e) => { … }`: a wheel notch or a touchpad scroll.
    Wheel,
    /// `drag-move(x, y) => { … }`: a tile's drag reported to its host (drag-to-compare).
    DragMove,
    /// A `Flickable { … }`: it scrolls by itself; `flicked => { … }` is its only arm.
    Flick,
    /// `pointer-event(e) => { … }` whose body reads the move kind (`PointerEventKind.move`): a drag written
    /// without a `moved` arm. An arm that reads only the down, up or cancel kinds is a press and is not listed.
    PointerMove,
    /// `if (e.act == TileAct.drag-move) { … }` (or `else if`): the window's arm for a Review tile's drag, which the
    /// tile reports as one event (`ReviewTile`'s `acted`, review_tile.slint; the window's `review-tile-event`).
    TileEvent,
    /// `changed mouse-x => { … }` or `changed mouse-y => { … }`: it runs at every pointer move over its touch
    /// area, with or without a button held.
    MouseChanged,
}

enum Why {
    /// The arm calls `Gesture.input();` and the call comes straight after this text (white space aside), so
    /// the call is inside the branch it belongs to: a pressed move, a live drag, a notch that changed
    /// something. The arm's own opener (`moved => {`, `flicked => {`) asks for the arm's first statement.
    Tells { after: &'static str },
    /// The arm calls a Rust callback, and that handler stamps the input clock itself: the source file and
    /// the stamping line, which must be there.
    Rust { file: &'static str, stamp: &'static str },
    /// Left alone, with the reason.
    Left(&'static str),
}

struct Row {
    file: &'static str,
    kind: Arm,
    /// How the arm is recognised: text inside its body, or `#name` for a `Flickable`'s own id.
    mark: &'static str,
    /// How many arms carry this mark (the stage hover's two handlers share one line; so do the two jump lists).
    n: usize,
    why: Why,
}

const fn row(file: &'static str, kind: Arm, mark: &'static str, n: usize, why: Why) -> Row {
    Row { file, kind, mark, n, why }
}

// Two reasons the review found true only in part, now said in full.
// SHEET: the arms listed under it tell the gate nothing. The scroll bar Settings shares with every other
// host (`MiniVBar`, widgets.slint) does tell it, on its press and its drag: that changes nothing while the
// sheet is open (the sheet's row decides first), and once the sheet closes the stamp is read like any
// gesture's, for the 3 s a stamp lasts or until the next browse.
// EXPORT: nothing over the LIVE PHOTO moves. The dialog's own preview does move under these drags and is
// not held while photos are prepared: known issue DG-1.
const SHEET: &str = "inside Settings: while it is open the gate's first row (the sheet) decides, whatever the hand does (the shared scroll bar there tells the gate anyway, as in every host)";
const EXPORT: &str = "inside the Export dialog, which covers the photo: nothing drawn over the live photo moves (the dialog's own preview does, unheld: known issue DG-1)";
const MENU: &str = "a menu: it scrolls only in a window too short for it, and closes on the next click";
const JUMP: &str = "a jump list: each jump writes its panel's scroll (Review's is seen through its mirror, Settings' is under the sheet's row)";
const PICK: &str = "a pick among a few stops: one change per stop crossed, not a surface that follows the pointer";
const MACBAR: &str = "the Mac title-bar diagnostics bar (test builds only)";

#[rustfmt::skip]
const ARMS: &[Row] = &[
    // ── the gestures that tell the gate from the markup ──
    row("roll.slint", Arm::Flick, "#rollflick", 1, Why::Tells { after: "flicked => {" }),
    row("panels.slint", Arm::Moved, "root.drag-by(self.mouse-x - self.pressed-x, self.mouse-y - self.pressed-y);", 1, Why::Tells { after: "if (self.pressed && root.lead == HeaderLead.drag) {" }), // the title row's drag lead (`PanelHeader`): the floating panel's name
    row("panels.slint", Arm::Flick, "#exflick", 1, Why::Tells { after: "flicked => {" }),
    row("modal_host.slint", Arm::Flick, "#flflick", 1, Why::Tells { after: "flicked => {" }),
    row("front_page.slint", Arm::Flick, "#pageflick", 1, Why::Tells { after: "flicked => {" }), // the front page of folder cards: scrolls with the wheel as the Library's roll
    row("folders_panel.slint", Arm::Flick, "#fpflick", 1, Why::Tells { after: "flicked => {" }), // the Folders panel's tree
    row("front_page.slint", Arm::Flick, "#startflick", 1, Why::Tells { after: "flicked => {" }), // the start screen: scrolls with the wheel while its pinned folders do not fit
    row("widgets.slint", Arm::Moved, "root.seek(-clamp((self.mouse-y - root.padt", 1, Why::Tells { after: "if (self.pressed) {" }),
    row("main_window.slint", Arm::Moved, "root.cmp-pan-fx = cmp.mpxdrv > 0px", 1, Why::Tells { after: "if (self.pressed) {" }),
    row("main_window.slint", Arm::Wheel, "cmp.wheel-eff == 1", 1, Why::Tells { after: "!= root.zoom) {" }),
    row("main_window.slint", Arm::Moved, "root.grid-preferred-w = root.grid-dock-w;", 1, Why::Tells { after: "if (self.pressed) {" }),
    row("main_window.slint", Arm::DragMove, "root.sel-drag-zone = root.drop-zone-at(x, y);", 1, Why::Tells { after: "if (root.sel-dragging) {" }),
    row("main_window.slint", Arm::TileEvent, "root.sel-drag-zone = root.drop-zone-at(e.x, e.y);", 1, Why::Tells { after: "if (root.sel-dragging) {" }),
    row("main_window.slint", Arm::Moved, "root.film-classify(", 1, Why::Tells { after: "if (self.gesture == 2) {" }),
    // The dim layer under a drag-to-compare exists only while that drag is live, so its arm has no `if`.
    row("main_window.slint", Arm::Moved, "root.sel-drag-zone = root.drop-zone-at(self.mouse-x, self.mouse-y);", 1, Why::Tells { after: "moved => {" }),
    row("main_window.slint", Arm::Flick, "#notifflick", 1, Why::Tells { after: "flicked => {" }),
    // The Sort menu's folder overview: the press on a bar or on the line, and each move while the line is held.
    row("folder_parts.slint", Arm::PointerMove, "root.seek(self.mouse-x - root.grab-dx, self.over-line ? 1 : 0);", 1, Why::Tells { after: "if (self.over-line || self.over-bars) {" }),
    row("folder_parts.slint", Arm::Moved, "root.seek(self.mouse-x - root.grab-dx, 2);", 1, Why::Tells { after: "if (root.held) {" }),
    // ── the gestures whose Rust handler stamps the clock ──
    row("zoom_navigator.slint", Arm::Moved, "root.seek(self.mouse-x, self.mouse-y);", 1, Why::Rust { file: "inspection.rs", stamp: "li_pan.set(Instant::now());" }),
    row("zoom_controls.slint", Arm::Moved, "root.slide(self.mouse-x);", 1, Why::Tells { after: "if (self.pressed) {" }),
    row("zoom_controls.slint", Arm::Wheel, "return EventResult.accept;", 1, Why::Left("the zoom panel swallows wheel input over its controls")),
    row("main_window.slint", Arm::Moved, "root.pan-move(self.mouse-x - self.pressed-x", 1, Why::Rust { file: "inspection.rs", stamp: "li_pan.set(Instant::now());" }),
    row("main_window.slint", Arm::Wheel, "root.zoom-at(self.mouse-x, self.mouse-y", 1, Why::Rust { file: "inspection.rs", stamp: "li_zoom.set(Instant::now());" }),
    // The roll checks Ctrl itself. PhotoJump forwards the modified wheel through the same
    // Rust callback, but shares its scroll handler with Review (the widgets row below).
    row("roll.slint", Arm::Wheel, "if (e.modifiers.control) { root.size-wheel(e.delta-x, e.delta-y, self.mouse-x, self.mouse-y);", 1, Why::Rust { file: "inspection.rs", stamp: "li_size.set(Instant::now());" }),
    row("main_window.slint", Arm::Wheel, "root.film-scroll(", 1, Why::Rust { file: "main.rs", stamp: "li_fs.set(Instant::now());" }),
    row("main_window.slint", Arm::Moved, "root.film-seek(", 1, Why::Rust { file: "main.rs", stamp: "li_sk.set(Instant::now());" }),
    // ── left alone, each with its reason ──
    row("filmstrip.slint", Arm::Moved, "root.drag-move(self.absolute-position.x + self.mouse-x", 1, Why::Left("a Review tile: it hands the drag to its host's drag-move arm, which tells the gate while the drag is live")),
    row("review_tile.slint", Arm::DragMove, "act: TileAct.drag-move", 1, Why::Left("a Review tile's one wiring: it reports the drag to the window's `review-tile-event`, whose drag-move arm (the TileEvent row) tells the gate while the drag is live")),
    row("grid.slint", Arm::Moved, "root.drag-move(self.absolute-position.x + self.mouse-x", 1, Why::Left("a grid tile: it hands the drag to its host's drag-move arm, which tells the gate while the drag is live")),
    row("main_window.slint", Arm::Flick, "viewport-y <=> root.grid-vp-y;", 1, Why::Left("the grid: the tick reads its scroll through the mirror (grid-vp-y) and stamps a real scroll, never its own recentre")),
    row("review_panel.slint", Arm::Flick, "#librarywheel", 1, Why::Tells { after: "flicked => {" }), // the wheel over the panel pinned over the Library: the roll's own scroll, as `#rollflick`
    row("review_panel.slint", Arm::Flick, "#wheelsink", 1, Why::Left("the wheel's sink over the panel pinned over the Library (`WheelToLibrary`): it takes the steps the Library cannot take, and moves nothing drawn")),
    row("review_panel.slint", Arm::Flick, "#selflick", 1, Why::Left("the Review panel: the tick reads its scroll through the mirror (sel-vp-y) and stamps a real scroll, never its own recentre")),
    row("review_panel.slint", Arm::Wheel, "root.jr-wheel(e.delta-y)", 1, Why::Left("the Review panel's jump zone: it scrolls the panel, which the tick sees through the mirror (sel-vp-y)")),
    row("main_window.slint", Arm::Wheel, "root.opening-boundary-wait && root.wheel-nav", 1, Why::Left("a browse step while a folder loads: the browse clock's, not a gesture")),
    row("main_window.slint", Arm::Wheel, "root.stage-under ? EventResult.accept : EventResult.reject", 2, Why::Left("A3b: the wheel over a bar, swallowed so the grid's rows drawn under the bar do not scroll: nothing moves")),
    row("folders_panel.slint", Arm::Wheel, "return EventResult.accept;", 1, Why::Left("the Folders panel's own area: the wheel beside its tree is swallowed so nothing under the panel scrolls; nothing moves")),
    row("menu_panel.slint", Arm::Wheel, "return EventResult.accept;", 1, Why::Left("a menu's own area: the wheel steps its list leaves are swallowed so nothing under the menu scrolls; nothing moves")),
    row("main_window.slint", Arm::Wheel, "return EventResult.accept;", 1, Why::Left("the events dropdown's own area: the wheel steps its list leaves are swallowed so nothing under it scrolls; nothing moves")),
    row("modal_host.slint", Arm::Wheel, "return EventResult.accept;", 1, Why::Left("a dialog's blocker: the wheel steps the dialog leaves are swallowed so nothing behind it scrolls; nothing moves")),
    row("main_window.slint", Arm::MouseChanged, "root.stage-hover(self.mouse-x, self.mouse-y);", 2, Why::Left("the stage's hover position, kept for the Mac pinch's anchor: it runs with no button held and moves nothing")),
    row("roll.slint", Arm::MouseChanged, "root.pointer-at(self.absolute-position.x + self.mouse-x", 6, Why::Left("the Library's pointer place, for its bottom bar (and the upper bar of a narrow window) in the full view (a movement shows the bar and starts its wait again): it runs with no button held and moves nothing; the photo view is not shown while the Library is")),
    row("main_window.slint", Arm::Wheel, "self.jl-wheel(e.delta-y)", 1, Why::Left(SHEET)),
    row("main_window.slint", Arm::Flick, "#setflick", 1, Why::Left(SHEET)),
    row("settings.slint", Arm::Moved, "root.drag-dy = self.mouse-y - self.pressed-y;", 1, Why::Left(SHEET)),
    row("main_window.slint", Arm::Moved, "pvbox.ix", 1, Why::Left(EXPORT)),
    row("main_window.slint", Arm::Moved, "lgbox.ix", 1, Why::Left(EXPORT)),
    row("main_window.slint", Arm::Wheel, "root.wm-size-pct = clamp(", 1, Why::Left(EXPORT)),
    row("main_window.slint", Arm::Flick, "#elistflick", 1, Why::Left(EXPORT)),
    row("main_window.slint", Arm::Flick, "#edflick", 1, Why::Left(EXPORT)),
    row("main_window.slint", Arm::Flick, "viewport-height: fontcol.preferred-height;", 1, Why::Left(EXPORT)),
    row("main_window.slint", Arm::Flick, "#wcflick", 1, Why::Left("the welcome guide, a dialog over the whole window")),
    row("about.slint", Arm::Flick, "preferred-height: body.preferred-height;", 1, Why::Left("the About card, a dialog")),
    row("menu_panel.slint", Arm::Flick, "#flick", 1, Why::Left(MENU)), // the menu shell's scroll body (`MenuPanel`): every in-app menu
    row("widgets.slint", Arm::Moved, "root.jump(root.under);", 2, Why::Left(JUMP)),
    row("widgets.slint", Arm::Wheel, "root.scrolled(e.delta-y);", 2, Why::Left(JUMP)),
    row("segs.slint", Arm::Moved, "root.drag-seg = root.seg-at(self.mouse-x);", 4, Why::Left(PICK)),
    row("library_bar.slint", Arm::Moved, "root.drag-seg = root.seg-at(self.mouse-x);", 1, Why::Left(PICK)), // the Photo | Library switch: SegPill's gesture
    row("library_bar.slint", Arm::Moved, "root.drag-side = root.side-at(self.mouse-x);", 1, Why::Left(PICK)), // the Folder | Timeline switch: Seg's gesture
    row("library_bar.slint", Arm::Moved, "root.drag-step = root.step-at(self.mouse-x);", 1, Why::Left(PICK)), // the size switch: Seg's gesture
    row("library_bar.slint", Arm::Moved, "root.drag-cell = root.cell-at(self.mouse-x);", 1, Why::Left(PICK)), // the levels (Timeline): Seg's gesture
    row("toolbar.slint", Arm::Moved, "root.action(\"drag\", 0, 0);", 1, Why::Left("the title bar: the system's own window move, which draws no frame of Falcon's")),
    row("toolbar.slint", Arm::PointerMove, "self.press-dragged = true;", 1, Why::Left("the title bar's row of folder names: it only notes that a press was dragged (so the release opens nothing); nothing drawn moves")),
    row("mac_experiment.slint", Arm::Moved, "root.drag();", 1, Why::Left(MACBAR)),
    row("mac_experiment.slint", Arm::Wheel, "root.scrolls += 1;", 1, Why::Left(MACBAR)),
];

/// One arm found in the markup.
struct Site {
    file: String,
    kind: Arm,
    line: usize,
    /// A `Flickable`'s own id (`name := Flickable`), or empty.
    id: String,
    /// The arm's body between its braces. For a `Flickable`: its own lines only (what sits inside a child's
    /// braces is taken out), so a child's arm is never read as the `Flickable`'s.
    body: String,
    /// For a `Flickable`: the body of its own `flicked` arm (empty without one). Otherwise the body again.
    arm: String,
}

/// The source with every comment blanked (line breaks kept, so line numbers hold) and strings left whole.
fn without_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                out.push(b[i]);
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        out.push(b[i]);
                        i += 1;
                    }
                    out.push(b[i]);
                    i += 1;
                }
                if i < b.len() {
                    out.push(b[i]);
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    out.push(if b[i] == b'\r' { b'\r' } else { b' ' });
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                    out.push(if b[i] == b'\n' || b[i] == b'\r' { b[i] } else { b' ' });
                    i += 1;
                }
                for _ in 0..2 {
                    if i < b.len() {
                        out.push(b' ');
                        i += 1;
                    }
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).expect("blanking ASCII comment bytes keeps the text valid")
}

/// The index just past the brace that closes the one at `open` (strings skipped).
fn close_of(s: &str, open: usize) -> usize {
    let b = s.as_bytes();
    assert_eq!(b[open], b'{');
    let (mut depth, mut i) = (0usize, open);
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    panic!("an unclosed brace");
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
}

/// `body` with everything inside a nested pair of braces taken out (the braces stay).
fn own_lines(body: &str) -> String {
    let b = body.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{' {
            out.push_str("{}");
            i = close_of(body, i);
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

/// Every pointer arm in one file's (comment-free) text.
fn arms_in(file: &str, text: &str) -> Vec<Site> {
    let b = text.as_bytes();
    let line_of = |at: usize| text[..at].matches('\n').count() + 1;
    let mut out = Vec::new();
    // The three callback arms: `<name> =>` or `<name>(…) =>`, then the body's brace.
    for (name, kind, args) in [
        ("moved", Arm::Moved, false),
        ("scroll-event", Arm::Wheel, true),
        ("drag-move", Arm::DragMove, true),
        ("pointer-event", Arm::PointerMove, true),
        ("changed mouse-x", Arm::MouseChanged, false),
        ("changed mouse-y", Arm::MouseChanged, false),
    ] {
        let mut from = 0;
        while let Some(k) = text[from..].find(name) {
            let at = from + k;
            from = at + name.len();
            if at > 0 && (is_word(b[at - 1]) || b[at - 1] == b'.') {
                continue; // `root.moved(…)`, `film-drag-move`, …
            }
            let mut j = at + name.len();
            if b.get(j).is_some_and(|c| is_word(*c)) {
                continue; // a longer name (`moved-far`, `changed mouse-x-eff`)
            }
            if args {
                if b.get(j) != Some(&b'(') {
                    continue;
                }
                j += text[j..].find(')').expect("the arm's arguments close") + 1;
            }
            let rest = text[j..].trim_start();
            if !rest.starts_with("=>") {
                continue; // a declaration (`callback drag-move(length, length);`) or a call
            }
            let open = j + text[j..].find('{').expect("the arm's body");
            assert!(text[j..open].trim() == "=>", "{file}:{}: an arm without a braced body", line_of(at));
            let body = &text[open + 1..close_of(text, open) - 1];
            if kind == Arm::PointerMove && !body.contains("PointerEventKind.move") {
                continue; // a press, a release or a cancel: not a move
            }
            out.push(Site { file: file.into(), kind, line: line_of(at), id: String::new(), body: body.into(), arm: body.into() });
        }
    }
    // The window's arm for a Review tile's reported drag: `e.act == TileAct.drag-move)`, then the arm's braced body.
    let mark = "e.act == TileAct.drag-move)";
    let mut from = 0;
    while let Some(k) = text[from..].find(mark) {
        let at = from + k;
        from = at + mark.len();
        if !text[from..].trim_start().starts_with('{') {
            continue; // the test inside a longer condition, not an arm of its own
        }
        let open = from + text[from..].find('{').expect("checked");
        let body = &text[open + 1..close_of(text, open) - 1];
        out.push(Site { file: file.into(), kind: Arm::TileEvent, line: line_of(at), id: String::new(), body: body.into(), arm: body.into() });
    }
    // Every `Flickable { … }` (an element, not a word inside another name).
    let mut from = 0;
    while let Some(k) = text[from..].find("Flickable") {
        let at = from + k;
        from = at + "Flickable".len();
        if (at > 0 && is_word(b[at - 1])) || b.get(from).is_some_and(|c| is_word(*c)) {
            continue;
        }
        let rest = text[from..].trim_start();
        if !rest.starts_with('{') {
            continue; // an import list
        }
        let open = from + text[from..].find('{').expect("checked");
        let before = text[..at].trim_end();
        let id = before.strip_suffix(":=").map_or(String::new(), |s| {
            let s = s.trim_end();
            s[s.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).map_or(0, |p| p + 1)..].to_string()
        });
        let whole = &text[open + 1..close_of(text, open) - 1];
        // Its own `flicked` arm: found at the element's own depth.
        let own = own_lines(whole);
        let mut arm = String::new();
        if own.contains("flicked =>") {
            let mut depth = 0usize;
            let wb = whole.as_bytes();
            let mut i = 0;
            while i < wb.len() {
                match wb[i] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    b'f' if depth == 0 && whole[i..].starts_with("flicked =>") && (i == 0 || !is_word(wb[i - 1])) => {
                        let o = i + whole[i..].find('{').expect("the flicked arm's body");
                        arm = whole[o + 1..close_of(whole, o) - 1].to_string();
                        break;
                    }
                    _ => {}
                }
                i += 1;
            }
        }
        out.push(Site { file: file.into(), kind: Arm::Flick, line: line_of(at), id, body: own, arm });
    }
    out
}

/// `text` with every run of white space as one space.
fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

const TELL: &str = "Gesture.input();";

/// The faults of the markup `files` (name, text) against `rows`: empty when every arm is accounted for.
fn class_faults(files: &[(String, String)], rows: &[Row], rust: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut faults = Vec::new();
    let sites: Vec<Site> = files.iter().flat_map(|(name, text)| arms_in(name, &without_comments(text))).collect();
    // A row fits an arm by kind and mark wherever the arm stands; only where two rows share a kind and a mark (the same
    // binding in two files) does the row's file tell them apart.
    let shared = |r: &Row| rows.iter().filter(|o| o.kind == r.kind && o.mark == r.mark).count() > 1;
    let fits = |r: &Row, s: &Site| {
        (!shared(r) || r.file == s.file)
            && r.kind == s.kind
            && match r.mark.strip_prefix('#') {
                Some(id) => s.id == id,
                None => s.body.contains(r.mark),
            }
    };
    for s in &sites {
        let mine: Vec<&Row> = rows.iter().filter(|r| fits(r, s)).collect();
        let tells = s.arm.contains(TELL);
        let what = format!("ui/{}:{}: a {:?} arm", s.file, s.line, s.kind);
        match mine.as_slice() {
            [] if tells => faults.push(format!("{what} calls Gesture.input() and is not listed in ARMS (add its row, with the branch the call belongs to)")),
            [] => faults.push(format!(
                "{what} neither tells the publish gate (Gesture.input()) nor stands in ARMS with a reason. A gesture that moves something drawn over the photo must tell the gate, or a burst of prepared photos drops its frames"
            )),
            [r] => match &r.why {
                Why::Tells { after } => {
                    let want = format!("{} {TELL}", squeezed(after));
                    let opener = match s.kind {
                        Arm::Moved => "moved => {",
                        Arm::Wheel => "scroll-event(e) => {",
                        Arm::DragMove => "drag-move(x, y) => {",
                        Arm::Flick => "flicked => {",
                        Arm::PointerMove => "pointer-event(e) => {",
                        Arm::TileEvent => "TileAct.drag-move) {",
                        Arm::MouseChanged => "changed => {",
                    };
                    if !format!("{opener} {}", squeezed(&s.arm)).contains(&want) {
                        faults.push(format!("{what} must call Gesture.input() straight after `{after}`"));
                    }
                }
                Why::Rust { .. } | Why::Left(_) if tells => {
                    faults.push(format!("{what} calls Gesture.input(), but its row in ARMS says it does not: correct the row"))
                }
                Why::Rust { file, stamp } => {
                    if !rust(file).contains(stamp) {
                        faults.push(format!("{what} relies on the Rust code (today src/{file}) to stamp the input clock, and `{stamp}` is not there"));
                    }
                }
                Why::Left(reason) => {
                    if reason.trim().len() < 12 {
                        faults.push(format!("{what} is left alone without a reason"));
                    }
                }
            },
            _ => faults.push(format!("{what} fits {} rows of ARMS: make their marks tell the arms apart", mine.len())),
        }
    }
    for r in rows {
        let n = sites.iter().filter(|s| fits(r, s)).count();
        if n != r.n {
            faults.push(format!("ARMS: the {:?} row `{}` (today in ui/{}) fits {n} arms, not {}: the markup changed, bring the row up to date", r.kind, r.mark, r.file, r.n));
        }
    }
    faults
}

/// Every markup file as (its path under `ui/`, its text).
fn ui_files() -> Vec<(String, String)> {
    slint_sources().into_iter().map(|s| (s.rel.strip_prefix("ui/").unwrap_or(&s.rel).to_string(), s.text)).collect()
}

/// The product code of every Rust source of the crate, joined (a `Why::Rust` row's stamp is looked for in all of it,
/// wherever its handler stands).
fn rust_product() -> String {
    rust_sources().iter().map(product).collect::<Vec<_>>().join("
")
}

/// **Every pointer arm in the interface tells the publish gate, or stands in `ARMS` with its reason.**
///
/// RULE (moved here from `drag_gate_tests.rs` in the clean-up's step 1.0): the check that finds the next gesture
/// nobody wired, before the owner does (see the block above `Arm`).
///
/// Why no behaviour test: the rig rows (`drag_gate_tests`) prove the gestures that are wired tell the gate; only a
/// walk of all the markup finds the one nobody wired yet.
///
/// What it sees and what it does not is said in the block above `Arm`, and nowhere promised wider.
///
/// FALSIFIERS (all RUN, 15 November 2026): add a touch area with a `moved` arm to any `.slint` file and the
/// row names it; take `pointer-event` or the two `changed mouse` names out of the walker's list and the
/// in-memory probe for that spelling is not named (stage 5); delete the stage hover's row of `ARMS` and its
/// two handlers are named; delete `Gesture.input();` from the floating EXIF panel's drag (since the clean-up's step 1.4 (g),
/// 23 November 2026, the title row's drag lead, `PanelHeader`'s `phlead`) and its row says where the call must be; move
/// that call above the branch's `if` (on 23 November: below the `root.drag-by(` call, RUN) and the same row fails (the
/// call stays first inside the branch it belongs to); delete a row of `ARMS` and its arm is named as unlisted. The second
/// half of the test does the first of these in memory on every run, in every form the walker knows, so it
/// itself cannot quietly stop seeing arms. The clean-up's step 1.7 B (b) (23 November 2026, RUN): delete `Gesture.input();`
/// from the window's arm for a Review tile's drag (`review-tile-event`, `e.act == TileAct.drag-move`) and the TileEvent
/// row says where the call must be.
#[test]
fn every_pointer_arm_tells_the_publish_gate_or_says_why_not() {
    let files = ui_files();
    assert!(files.len() >= 15, "the markup files are found: {}", files.len());
    let code = rust_product();
    let rust_src = |_: &str| code.clone();
    let faults = class_faults(&files, ARMS, &rust_src);
    assert!(faults.is_empty(), "{} fault(s):\n{}", faults.len(), faults.join("\n"));

    // The retired Compare-named entry stays gone.
    for (name, text) in &files {
        assert!(!without_comments(text).contains("cmp-pan-input"), "ui/{name}: the Compare-named entry is gone; a gesture calls Gesture.input()");
    }

    // The walker sees a new arm in every form it knows (so "no faults" above is not a blind walker).
    let probe = |extra: &str| {
        let mut f = files.clone();
        let k = f.iter().position(|(n, _)| n == "hud.slint").expect("hud.slint");
        f[k].1.push_str(extra);
        class_faults(&f, ARMS, &rust_src)
    };
    for (extra, kind) in [
        ("\ncomponent NewDrag inherits Rectangle { TouchArea { moved => { if (self.pressed) { root.x += 1px; } } } }\n", "Moved"),
        ("\ncomponent NewWheel inherits Rectangle { TouchArea { scroll-event(e) => { root.x += 1px; accept } } }\n", "Wheel"),
        ("\ncomponent NewScroll inherits Rectangle { Flickable { viewport-height: 900px; } }\n", "Flick"),
        // The review's two other spellings of a drag (stage 5).
        ("\ncomponent NewPointerDrag inherits Rectangle { TouchArea { pointer-event(e) => { if (e.kind == PointerEventKind.move && self.pressed) { root.x += 1px; } } } }\n", "PointerMove"),
        ("\ncomponent NewChanged inherits Rectangle { TouchArea { changed mouse-x => { root.x = self.mouse-x; } } }\n", "MouseChanged"),
        ("\ncomponent NewChangedY inherits Rectangle { TouchArea { changed mouse-y => { root.y = self.mouse-y; } } }\n", "MouseChanged"),
        // A host's arm for a Review tile's reported drag (the clean-up's step 1.7 B (b)).
        ("\ncomponent NewTileHost inherits Rectangle { function f(e: TileEvent) { if (e.act == TileAct.drag-move) { root.x += 1px; } } }\n", "TileEvent"),
    ] {
        let f = probe(extra);
        assert!(
            f.len() == 1 && f[0].contains("ui/hud.slint") && f[0].contains(kind) && f[0].contains("neither tells the publish gate"),
            "a new {kind} arm with no call and no row is named: {f:?}"
        );
    }
    // A press written in a `pointer-event` arm is not a move, and is not listed (the markup has dozens).
    assert!(probe("\ncomponent NewPress inherits Rectangle { TouchArea { pointer-event(e) => { if (e.kind == PointerEventKind.down) { root.x += 1px; } } } }\n").is_empty());
    // …and an arm that loses its call is a fault (here the EXIF list's scroll, the first call in panels.slint).
    let mut lost = files.clone();
    let k = lost.iter().position(|(n, _)| n == "panels.slint").expect("panels.slint");
    let without = lost[k].1.replacen("Gesture.input();", "", 1);
    assert_ne!(without, lost[k].1);
    lost[k].1 = without;
    let f = class_faults(&lost, ARMS, &rust_src);
    assert!(f.len() == 1 && f[0].contains("ui/panels.slint") && f[0].contains("must call Gesture.input()"), "an arm that lost its call is named: {f:?}");
}

/// RULE (the clean-up's step 1.6 (b), 23 November 2026; restated in step (c) for the one component): EVERY ROW OF BOTH
/// PHOTO MENUS ACTS THROUGH ONE CALLBACK. The photo menu (`ctxmenu`) and the Review tile's menu (`sctxmenu`) are two
/// mounts of `PhotoMenu`. In the component that draws a row (`PhotoMenuRow`) every click is `root.act(root.def.row, N);`
/// and then `root.close();`, and nothing else: the row's number comes from the row's own data, never written as a number
/// (`N` is the click's argument: the star, or 0), and only the header's click keeps the menu open (no close). `PhotoMenu`
/// hands a row's act to its own `act` and a row's close to its own `open` (`root.open = false;`). Each mount binds `open`
/// to its own flag (`ctx-open`, `sel-ctx-open`) and answers `act` with `photo-menu-act(row, arg)` alone, and no other
/// markup calls `photo-menu-act`. What the row does is `photo_menu::perform`'s.
///
/// Why no behaviour test: a click body that called a handler of its own beside the callback, or a number written as the
/// row, would act the same in every state a row sets up while the two agree, and drift at the next change of either;
/// the recordings of `photo_menu_act_tests.rs` prove what each click does today.
///
/// FALSIFIER (run red first, `cl16c-red`): the item's click `root.act(4, 0); root.close();` in `PhotoMenuRow`, and
/// `open <=> root.sel-ctx-open;` on the mount `ctxmenu`.
#[test]
fn every_row_of_both_photo_menus_acts_through_one_callback() {
    let ui = slint_sources();
    let mut faults = Vec::new();
    // The rows' clicks.
    let row = block(&ui, "component PhotoMenuRow {");
    let (mut seen, mut keep_open) = (0, 0);
    let mut rest = row;
    while let Some(at) = rest.find("clicked => {") {
        let after = &rest[at + "clicked => {".len()..];
        let end = after.find('}').expect("a click body closes");
        let stmts = after[..end].trim();
        seen += 1;
        let ok = (|| {
            let (arg, tail) = stmts.strip_prefix("root.act(root.def.row,")?.split_once(");")?;
            arg.trim().parse::<i32>().ok()?;
            match tail.trim() {
                "root.close();" => Some(false),
                "" => Some(true),
                _ => None,
            }
        })();
        match ok {
            Some(open) => keep_open += usize::from(open),
            None => faults.push(format!("PhotoMenuRow: a click is not `root.act(root.def.row, N);` and `root.close();`: {stmts}")),
        }
        rest = &after[end..];
    }
    assert!(seen >= 7, "the header's, the five stars' and the item's clicks are found ({seen})");
    if keep_open != 1 {
        faults.push(format!("PhotoMenuRow: {keep_open} clicks keep the menu open (the header's alone does)"));
    }
    // The component hands a row's act and close on.
    let menu = block(&ui, "export component PhotoMenu {");
    let handler = |text: &str, head: &str| -> Option<String> {
        let at = text.find(head)?;
        let after = &text[at + head.len()..];
        Some(after[..after.find('}')?].trim().to_string())
    };
    if handler(menu, "act(row, arg) => {").as_deref() != Some("root.act(row, arg);") {
        faults.push(format!("PhotoMenu: a row's act is not handed to the mount's `act` alone: {:?}", handler(menu, "act(row, arg) => {")));
    }
    if handler(menu, "close => {").as_deref() != Some("root.open = false;") {
        faults.push(format!("PhotoMenu: a row's close is not the mount's own `open`: {:?}", handler(menu, "close => {")));
    }
    // The two mounts: each its own flag, and the one callback.
    let mut mounts = Vec::new();
    for s in &ui {
        for (at, _) in s.text.match_indices(" := PhotoMenu {") {
            let id = s.text[..at].rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).next().unwrap_or("").to_string();
            mounts.push((id, block_from(&s.text, at).to_string()));
        }
    }
    let ids: Vec<&str> = mounts.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["ctxmenu", "sctxmenu"], "the two mounts are found");
    for (id, body) in &mounts {
        let flag = if id == "ctxmenu" { "ctx-open" } else { "sel-ctx-open" };
        if !code_lines(body).any(|l| l.trim() == format!("open <=> root.{flag};")) {
            faults.push(format!("{id}: `open` is not bound to its own flag `{flag}`"));
        }
        if handler(body, "act(row, arg) => {").as_deref() != Some("root.photo-menu-act(row, arg);") {
            faults.push(format!("{id}: `act` is not `photo-menu-act(row, arg)` alone: {:?}", handler(body, "act(row, arg) => {")));
        }
    }
    let callers: usize = ui.iter().map(|s| code_lines(&s.text).filter(|l| l.contains("photo-menu-act(") && !l.contains("callback photo-menu-act(")).count()).sum();
    if callers != 2 {
        faults.push(format!("`photo-menu-act` is called in {callers} places of the markup (the two mounts alone call it)"));
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
