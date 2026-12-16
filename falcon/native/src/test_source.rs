//! Test-only: reading and slicing Falcon's own source for the RULE tests (`source_rules_tests.rs` for Rust sources,
//! `slint_rules_tests.rs` for Slint sources). THE ONE HOME of every helper that reads source: a rules file holds
//! rules only, and a helper two rules need is written here. How to add a rule: the header of `source_rules_tests.rs`.
//!
//! A rule test states something no behaviour test can hold: "only one place writes this", "no file but X names this",
//! "this module never calls that". It must keep working when code MOVES to another file, so it asks this module for
//! "every source of the crate" or "the file that declares X" and never names the file a thing happens to live in today.
//! A test that quotes a line of code, counts how often a statement is written or cuts a file by a handler's text is not
//! a rule: it pins spelling, and it does not belong here or anywhere (the clean-up's step 1.0, 22 November 2026).
//!
//! Every text is handed out with `\n` line ends, whatever the checkout has.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// One source file: its path under the crate's folder with `/` separators (`src/roll_view.rs`, `ui/theme.slint`) and
/// its text.
pub(crate) struct Src {
    pub rel: String,
    pub text: String,
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            walk(&path, ext, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some(ext) {
            out.push(path);
        }
    }
}

fn read_all(root: &Path, base: &Path, ext: &str) -> Vec<Src> {
    let mut paths = Vec::new();
    walk(root, ext, &mut paths);
    paths.sort();
    assert!(!paths.is_empty(), "no .{ext} file under {}", root.display());
    paths
        .into_iter()
        .map(|p| Src {
            rel: p.strip_prefix(base).expect("under the base").to_string_lossy().replace('\\', "/"),
            text: std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())).replace("\r\n", "\n"),
        })
        .collect()
}

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.rs` file under the crate's `src/`, test files included (see [`is_test_file`] and [`product`]).
pub(crate) fn rust_sources() -> Vec<Src> {
    read_all(&crate_dir().join("src"), &crate_dir(), "rs")
}

/// Every `.slint` file under the crate's `ui/`.
pub(crate) fn slint_sources() -> Vec<Src> {
    read_all(&crate_dir().join("ui"), &crate_dir(), "slint")
}

/// Every `.rs` file of the checks that run in a process of their own (`platform-tests/`, a package beside the crate: the
/// picture lanes, which compile some of the crate's files through `#[path]`), paths from the crate's folder.
pub(crate) fn platform_test_sources() -> Vec<Src> {
    read_all(&crate_dir().join("platform-tests"), &crate_dir(), "rs")
}

/// Every `.wgsl` shader of the graphics crate (`crates/falcon-gpu/src`), paths from that folder.
pub(crate) fn shader_sources() -> Vec<Src> {
    let root = crate_dir().join("../crates/falcon-gpu/src");
    read_all(&root, &root, "wgsl")
}

/// A file that holds only tests (`x_tests.rs`, `tests.rs`, `tests_x.rs`, `test_x.rs`).
pub(crate) fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.ends_with("_tests.rs") || name == "tests.rs" || name.starts_with("tests_") || name.starts_with("test_")
}

/// The index just past the `}` that closes the block opened by the first `{` at or after `from`. Strings, chars and
/// comments are skipped, so a brace inside them does not count.
fn block_end(text: &str, from: usize) -> usize {
    let b = text.as_bytes();
    let (mut i, mut depth, mut seen) = (from, 0usize, false);
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i = text[i..].find('\n').map_or(b.len(), |n| i + n);
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                continue;
            }
            b'r' if matches!(b.get(i + 1), Some(b'"' | b'#')) && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) => {
                let hashes = b[i + 1..].iter().take_while(|c| **c == b'#').count();
                if b.get(i + 1 + hashes) == Some(&b'"') {
                    let close = format!("\"{}", "#".repeat(hashes));
                    let start = i + 2 + hashes;
                    i = text[start..].find(&close).map_or(b.len(), |n| start + n + close.len());
                    continue;
                }
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'\'' => {
                // a char literal ('x', '\n', '\u{..}'); a lifetime has no closing quote within reach
                let end = if b.get(i + 1) == Some(&b'\\') { text[i + 2..].find('\'').map(|n| i + 2 + n) } else if b.get(i + 2) == Some(&b'\'') { Some(i + 2) } else { None };
                if let Some(end) = end.filter(|e| e - i <= 12) {
                    i = end;
                }
            }
            b'{' => {
                depth += 1;
                seen = true;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                if seen && depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// When the `#[cfg(test)]` at `from` stands on a struct field (`name: Type,`) or a struct literal's field
/// (`name: value,`), the index just past that field: its `,` at depth 0, or the enclosing `}`. `None` for an item.
fn field_end(text: &str, from: usize) -> Option<usize> {
    let head = text[from..].trim_start();
    let head = head.strip_prefix("pub(crate) ").or_else(|| head.strip_prefix("pub ")).unwrap_or(head);
    let (name, rest) = head.split_once(':')?;
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || rest.starts_with(':') {
        return None;
    }
    let b = text.as_bytes();
    let (mut i, mut depth) = (text.len() - head.len() + name.len(), 0i32);
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if i > 0 && b[i - 1] == b'-' => {}
            b')' | b']' | b'>' => depth -= 1,
            b'}' if depth == 0 => return Some(i),
            b'}' => depth -= 1,
            b',' if depth == 0 => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    Some(b.len())
}

/// A Rust file's text without its test modules: every `#[cfg(test)]` item with a `{ }` body is cut out (inline test
/// modules stand between product code in the older files), and a test file gives nothing.
pub(crate) fn product(src: &Src) -> String {
    if is_test_file(&src.rel) {
        return String::new();
    }
    let (mut out, mut at) = (String::new(), 0);
    while let Some(n) = src.text[at..].find("#[cfg(test)]") {
        let attr = at + n;
        out.push_str(&src.text[at..attr]);
        let after = attr + "#[cfg(test)]".len();
        at = if let Some(end) = field_end(&src.text, after) {
            end
        } else {
            // the item ends at its `;` (a `mod x;` line) or at the close of its block, whichever comes first
            let semi = src.text[after..].find(';').map_or(src.text.len(), |n| after + n + 1);
            let brace = src.text[after..].find('{').map_or(src.text.len(), |n| after + n);
            if semi < brace { semi } else { block_end(&src.text, brace) }
        };
    }
    out.push_str(&src.text[at..]);
    out
}

/// The source file at `rel` (`src/head_service.rs`): only for a rule about one module as a whole.
pub(crate) fn module<'a>(sources: &'a [Src], rel: &str) -> &'a Src {
    sources.iter().find(|s| s.rel == rel).unwrap_or_else(|| panic!("{rel} is a source file of the crate"))
}

/// The code lines of every source's product code (test modules and test files left out), with the file's path.
pub(crate) fn product_lines(sources: &[Src]) -> Vec<(String, Vec<String>)> {
    sources.iter().map(|s| (s.rel.clone(), code_lines(&product(s)).map(str::to_string).collect())).collect()
}

/// The lines of a text that are not whole-line `//` comments, each with its trailing `//` comment cut off.
pub(crate) fn code_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|l| !l.trim_start().starts_with("//")).map(|l| l.split_once("//").map_or(l, |(code, _)| code))
}

/// How often `needle` stands in the code lines of each file, as `(file, count)` for the files that have it.
pub(crate) fn uses<'a>(texts: impl IntoIterator<Item = (&'a str, &'a str)>, needle: &str) -> Vec<(String, usize)> {
    texts
        .into_iter()
        .map(|(rel, text)| (rel.to_string(), code_lines(text).map(|l| l.matches(needle).count()).sum::<usize>()))
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// [`uses`] over whole source files (for the markup, which has no test modules).
pub(crate) fn uses_in(sources: &[Src], needle: &str) -> Vec<(String, usize)> {
    uses(sources.iter().map(|s| (s.rel.as_str(), s.text.as_str())), needle)
}

/// [`uses`] over the product code of the Rust sources (test modules and test files left out).
pub(crate) fn uses_in_product(sources: &[Src], needle: &str) -> Vec<(String, usize)> {
    let texts: Vec<(String, String)> = sources.iter().map(|s| (s.rel.clone(), product(s))).collect();
    uses(texts.iter().map(|(r, t)| (r.as_str(), t.as_str())), needle)
}

/// The one file whose text holds `declaration` (for example `"pub(crate) struct PerShotMeta {"` or
/// `"export component MiniVBar"`), wherever it stands today. Panics when no file or more than one file has it: a
/// declaration is written once. Test files are not searched: a rule's own text quotes the declaration it looks for.
pub(crate) fn file_declaring<'a>(sources: &'a [Src], declaration: &str) -> &'a Src {
    let found: Vec<&Src> = sources.iter().filter(|s| !is_test_file(&s.rel) && s.text.contains(declaration)).collect();
    assert_eq!(found.len(), 1, "`{declaration}` is declared in {:?}", found.iter().map(|s| &s.rel).collect::<Vec<_>>());
    found[0]
}

/// The text of the block that `declaration` opens, from the declaration to its closing brace, in whichever file
/// declares it. Works for a Slint component (`"export component HoverPreview"`), a Rust function
/// (`"fn step_persistence("`) and a struct.
pub(crate) fn block<'a>(sources: &'a [Src], declaration: &str) -> &'a str {
    let src = file_declaring(sources, declaration);
    let at = src.text.find(declaration).expect("found above");
    &src.text[at..block_end(&src.text, at)]
}

/// The text from byte `at` of `text` to the close of the block opened by the first `{` at or after it (a Slint
/// element found inside a part of a file, for example).
pub(crate) fn block_from(text: &str, at: usize) -> &str {
    &text[at..block_end(text, at)]
}

/// Whether `text` names `name` as a whole: at a place where neither the character before nor the one after belongs
/// to a name (letters, digits, `_`, `-`), so `Theme.hover` is not found in `Theme.hover-flat` and `BigGlass.ev` not in
/// `BigGlass.evx`. A `name` that ends in `(` (a function's call) needs no check after it.
pub(crate) fn names(text: &str, name: &str) -> bool {
    name_at(text, name).next().is_some()
}

/// The byte offsets where `text` names `name` as a whole (see [`names`]).
pub(crate) fn name_at<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let b = text.as_bytes();
    text.match_indices(name).map(|(i, _)| i).filter(move |&i| {
        let before = i == 0 || !part(b[i - 1]);
        let after = name.ends_with('(') || !matches!(b.get(i + name.len()), Some(c) if part(*c));
        before && after
    })
}

// ── The app's code, and the calls in it ─────────────────────────────────────────────────────────────────────

/// The folder part of a source path (`src/a/b.rs` → `src/a`).
pub(crate) fn dir_of(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

/// `src/a/./../b.rs` → `src/b.rs`.
pub(crate) fn normal(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// The files the module declarations in `rel` name: `mod x;` (Rust's own rule: beside a `main.rs`, `lib.rs` or
/// `mod.rs`, else in the folder named after the file) and `#[path = "p"] mod x;` (beside the file).
pub(crate) fn declared_files(rel: &str, text: &str) -> Vec<String> {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let base = if matches!(name, "main.rs" | "lib.rs" | "mod.rs") { dir_of(rel).to_string() } else { rel.trim_end_matches(".rs").to_string() };
    let mut out = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if let Some(p) = t.strip_prefix("#[path = \"").and_then(|r| r.strip_suffix("\"]")) {
            out.push(normal(&format!("{}/{p}", dir_of(rel))));
            continue;
        }
        let t = t.trim_start_matches("pub(crate) ").trim_start_matches("pub ");
        if let Some(m) = t.strip_prefix("mod ").and_then(|r| r.strip_suffix(';')) {
            if i > 0 && lines[i - 1].trim().starts_with("#[path") {
                continue;
            }
            out.push(format!("{base}/{m}.rs"));
            out.push(format!("{base}/{m}/mod.rs"));
        }
    }
    out
}

/// The app's own code: every Rust source of the crate that is not a test file and not a file only test code
/// includes (a rig's measurements, a test module's sub-files), without its inline test modules. Each `Src` holds
/// that code, so `block` and `file_declaring` find a thing where the APP has it; the counts read its code lines.
pub(crate) fn app_code() -> Vec<Src> {
    let all = rust_sources();
    let mut test_only: BTreeSet<String> = BTreeSet::new();
    // The seeds: the test files, and the files the test modules inside the product files declare.
    let mut todo: Vec<(String, String)> = Vec::new();
    for s in &all {
        if is_test_file(&s.rel) {
            todo.push((s.rel.clone(), s.text.clone()));
        } else {
            let kept: BTreeSet<String> = declared_files(&s.rel, &product(s)).into_iter().collect();
            for f in declared_files(&s.rel, &s.text) {
                if !kept.contains(&f) {
                    test_only.insert(f);
                }
            }
        }
    }
    for s in &all {
        if test_only.contains(&s.rel) {
            todo.push((s.rel.clone(), s.text.clone()));
        }
    }
    while let Some((rel, text)) = todo.pop() {
        for f in declared_files(&rel, &text) {
            if test_only.insert(f.clone()) {
                if let Some(s) = all.iter().find(|s| s.rel == f) {
                    todo.push((s.rel.clone(), s.text.clone()));
                }
            }
        }
    }
    all.iter()
        .filter(|s| !is_test_file(&s.rel) && !test_only.contains(&s.rel))
        .map(|s| Src { rel: s.rel.clone(), text: without_test_items(&s.rel, product(s)) })
        .collect()
}

/// `product` cuts the `#[cfg(test)]` items; this also cuts a lone `#[test]` function and an item under
/// `#[cfg(all(test, …))]`, which some files hold beside their product code.
pub(crate) fn without_test_items(rel: &str, mut text: String) -> String {
    for attr in ["#[test]", "#[cfg(all(test"] {
        while let Some(at) = text.find(attr) {
            let after = at + attr.len();
            let semi = text[after..].find(';').map_or(text.len(), |n| after + n + 1);
            let brace = text[after..].find('{').map_or(text.len(), |n| after + n);
            let end = if semi < brace {
                semi
            } else {
                let rest = Src { rel: rel.to_string(), text: text[at..].to_string() };
                at + block(std::slice::from_ref(&rest), attr).len()
            };
            text.replace_range(at..end, "");
        }
    }
    text
}

/// How `name(` is called: as a function (`name(`, `module::name(`) or as a method (`.name(`).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Call {
    Function,
    Method,
}

/// One call: where it stands (`src/x.rs:line` of the app's code) and its argument list's text.
pub(crate) struct Site {
    pub at: String,
    pub args: String,
}

/// Every call of `name` of that kind in the app's code (comments left out); a declaration (`fn name(`) is not a
/// call.
pub(crate) fn calls(app: &[Src], name: &str, kind: Call) -> Vec<Site> {
    let needle = format!("{name}(");
    let mut out = Vec::new();
    for s in app {
        // A comment line stays as an empty line, so a site's line number is its line in the file's app code.
        let code: Vec<&str> = s.text.lines().map(|l| if l.trim_start().starts_with("//") { "" } else { l.split_once("//").map_or(l, |(c, _)| c) }).collect();
        let t = &code.join("\n");
        for (at, _) in t.match_indices(&needle) {
            let before = &t[..at];
            let prev = before.chars().next_back().unwrap_or(' ');
            if prev.is_alphanumeric() || prev == '_' || before.trim_end().ends_with("fn") {
                continue;
            }
            if (prev == '.') != (kind == Call::Method) {
                continue;
            }
            let open = at + needle.len();
            let (mut depth, mut end) = (1, t.len());
            for (i, c) in t[open..].char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    end = open + i;
                    break;
                }
            }
            let line = before.matches('\n').count() + 1;
            out.push(Site { at: format!("{}:{line}", s.rel), args: t[open..end].to_string() });
        }
    }
    out
}

pub(crate) fn places(sites: &[Site]) -> Vec<&str> {
    sites.iter().map(|s| s.at.as_str()).collect()
}

/// How often `needle` stands in the app's code, all files together.
pub(crate) fn count_in(app: &[Src], needle: &str) -> usize {
    uses_in(app, needle).iter().map(|(_, n)| n).sum()
}

// ── A callback's handler and a statement's place, wherever the code stands ──────────────────────────────────────

/// The lines of a file's code, a comment line kept as an empty line and a trailing comment cut, so index `i` is
/// line `i + 1` of that text.
pub(crate) fn rows(text: &str) -> Vec<&str> {
    text.lines().map(|l| if l.trim_start().starts_with("//") { "" } else { l.split_once("//").map_or(l, |(c, _)| c) }).collect()
}

/// How far a line is indented.
pub(crate) fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Every code line of the app that holds `needle`, as (file, the file's rows, the row's index).
pub(crate) fn rows_with<'a>(app: &'a [Src], needle: &str) -> Vec<(&'a str, Vec<&'a str>, usize)> {
    let mut out = Vec::new();
    for s in app {
        let r = rows(&s.text);
        for i in (0..r.len()).filter(|&i| r[i].contains(needle)) {
            out.push((s.rel.as_str(), r.clone(), i));
        }
    }
    out
}

/// One code line of the app: its file, the file's [`rows`], and the row's index.
pub(crate) type Row<'a> = (&'a str, Vec<&'a str>, usize);

/// The line that opens the function a row stands in: the nearest line above it that declares a function, is indented
/// less and whose block reaches the row (a function declared earlier inside `main()` does not hold the frame's rows
/// after it). `None` for a row in no function.
pub(crate) fn function_of(rows: &[&str], i: usize) -> Option<usize> {
    let text = rows.join("\n");
    let starts: Vec<usize> = rows.iter().scan(0, |at, r| { let s = *at; *at += r.len() + 1; Some(s) }).collect();
    (0..i)
        .rev()
        .filter(|&j| (rows[j].trim_start().starts_with("fn ") || rows[j].contains(" fn ")) && indent(rows[j]) < indent(rows[i]))
        .find(|&j| text[..block_end(&text, starts[j])].matches('\n').count() >= i)
}

/// The rows from `at` out to the frame: `at`, then the place that runs the function `at` stands in, and so on, as far
/// as one place runs it. A function is run from a feature's `frame` as one of its steps (`Step::Press { take_out_t }
/// => take_press(frame, take_out_t),` in `delete_recover.rs`: the place is the row that asks for that step,
/// `delete_recover::Step::Press`), or a row stands inside a step's own arm of `frame` (the same), or the function is
/// called by its feature's path from one place (`navigation::frame_scrub(` in the frame), or by its bare name from one
/// place in its own file. Where several places run it, or none, the chain ends. A step is asked in exactly one place
/// (`docs/development/window-features.md`, rule 6); the helper panics otherwise.
pub(crate) fn frame_chain<'a>(app: &'a [Src], at: Row<'a>) -> Vec<Row<'a>> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut chain = vec![at];
    loop {
        let (file, r, i) = chain.last().map(|(f, r, i)| (*f, r.clone(), *i)).expect("one row at least");
        let Some(top) = function_of(&r, i) else { return chain };
        let name = r[top].split("fn ").nth(1).and_then(|n| n.split(['(', '<']).next()).unwrap_or_default().trim().to_string();
        let stem = file.rsplit('/').next().unwrap_or(file).trim_end_matches(".rs");
        let is_arm = |j: usize| r[j].trim_start().starts_with("Step::") && r[j].contains("=>");
        let runs = |code: &str| code.trim_start().starts_with(&format!("{name}("));
        let arm = if name == "frame" {
            (top..i).rev().find(|&j| is_arm(j))
        } else {
            (0..r.len()).find(|&j| is_arm(j) && (runs(r[j].split_once("=>").map_or("", |(_, rest)| rest)) || (r[j].trim_end().ends_with("=>") && r.get(j + 1).is_some_and(|n| runs(n)))))
        };
        let next = if let Some(arm) = arm {
            let variant: String = r[arm].trim_start()["Step::".len()..].chars().take_while(|c| is_name(*c)).collect();
            let ask = format!("{stem}::Step::{variant}");
            let asked: Vec<Row> = rows_with(app, &ask).into_iter().filter(|(_, r, j)| name_at(r[*j], &ask).next().is_some()).collect();
            assert_eq!(asked.len(), 1, "`{ask}` (the step that runs {file}:{}) is asked in one place: {:?}", i + 1, asked.iter().map(|(f, _, j)| format!("{f}:{}", j + 1)).collect::<Vec<_>>());
            asked
        } else {
            let by_path = format!("{stem}::{name}(");
            let mut called: Vec<Row> = rows_with(app, &by_path).into_iter().filter(|(_, r, j)| name_at(r[*j], &by_path).next().is_some()).collect();
            if called.is_empty() {
                let bare = format!("{name}(");
                called = (0..r.len())
                    .filter(|&j| j != top && name_at(r[j], &bare).any(|k| k == 0 || !matches!(r[j].as_bytes()[k - 1], b'.' | b':')))
                    .map(|j| (file, r.clone(), j))
                    .collect();
            }
            called
        };
        // one place runs it, and it is not a place already passed (a function that calls itself)
        if next.len() != 1 || chain.iter().any(|(f, _, j)| *f == next[0].0 && *j == next[0].2) {
            return chain;
        }
        chain.extend(next);
    }
}

/// Whether the code at row `a` runs before the code at row `b` in the frame, read in the innermost function that holds
/// both, wherever each stands: in the frame, or in a step or function a feature runs for it ([`frame_chain`]). `None`
/// when no function holds both.
pub(crate) fn runs_before(app: &[Src], a: Row<'_>, b: Row<'_>) -> Option<bool> {
    let (outer_a, outer_b) = (frame_chain(app, a), frame_chain(app, b));
    for (fa, ra, ia) in &outer_a {
        for (fb, rb, ib) in &outer_b {
            if fa == fb && function_of(ra, *ia) == function_of(rb, *ib) {
                return Some(ia < ib);
            }
        }
    }
    None
}

/// The code of the handler of the window's callback `callback` (`"copy_picks"` for `on_copy_picks`), wherever it is
/// wired: the closure handed to `.on_<callback>(`, or, when that closure only calls a named function
/// (`move |c| copy_picks(&app, &shared, c)`), that function's block, from the same file. Comments are cut. Panics
/// unless the app wires the callback exactly once.
pub(crate) fn handler(app: &[Src], callback: &str) -> String {
    let needle = format!(".on_{callback}(");
    let texts: Vec<(&str, String)> = app.iter().map(|s| (s.rel.as_str(), rows(&s.text).join("\n"))).collect();
    let mut found: Vec<(usize, usize)> = Vec::new();
    for (n, (_, t)) in texts.iter().enumerate() {
        found.extend(t.match_indices(&needle).map(|(i, _)| (n, i + needle.len())));
    }
    assert_eq!(found.len(), 1, "`on_{callback}` is wired once: {:?}", found.iter().map(|(n, _)| texts[*n].0).collect::<Vec<_>>());
    let (n, at) = found[0];
    let text = &texts[n].1;
    let rest = &text[at..];
    let bar = rest.find('|').expect("a closure");
    let after = if rest[bar..].starts_with("||") { bar + 2 } else { bar + 2 + rest[bar + 1..].find('|').expect("the end of the closure's parameters") };
    let body = rest[after..].trim_start();
    if body.starts_with('{') {
        return block_from(body, 0).to_string();
    }
    let call = &body[..body.find('(').expect("the closure calls a function")];
    let name = call.rsplit("::").next().unwrap_or(call).trim();
    let decl = format!("fn {name}(");
    let from = text.find(&decl).unwrap_or_else(|| panic!("`{decl}` stands in {} beside its wiring", texts[n].0));
    block_from(text, from).to_string()
}

/// The statements at the top level of a block (a handler's or a function's), each as its first line, trimmed.
/// Found by indentation: a line indented as the block's first code line starts a statement; a line that only
/// closes one (`}`, `};`, `)`) does not.
pub(crate) fn top_statements(block: &str) -> Vec<&str> {
    let open = block.find('{').map_or(0, |i| i + 1);
    let lines: Vec<&str> = block[open..].lines().filter(|l| !l.trim().is_empty()).collect();
    let Some(base) = lines.first().map(|l| indent(l)) else { return Vec::new() };
    lines.into_iter().filter(|l| indent(l) == base).map(str::trim).filter(|l| !l.starts_with('}') && !l.starts_with(')')).collect()
}

/// The code (comments cut) of the block a name opens in the app's code, wherever it stands: a function
/// (`fn apply_scan(`) or a value bound with a block (`let apply_scan: Rc<…> = {`), so a closure of `main()` that
/// moves into a function of the same name is still found. A feature that builds a closure once and stores it in its
/// state hands it out through an accessor of the same name (`fn prime_jump(&self) -> &Rc<PrimeJump> {
/// self.prime_jump.get().unwrap() }` beside `let prime_jump: Rc<dyn Fn(usize, Option<usize>)> = {` in `navigation.rs`): the accessor
/// only reads the stored value, so it is not an opening of the name's block and is passed over. Beside a function of
/// the name, a closure bound to the same name that hands its call to that function (a delegate in a feature's `wire`)
/// is passed over the same way: the function is the block. Panics unless exactly one other place opens it.
pub(crate) fn named_block(app: &[Src], name: &str) -> String {
    let (as_fn, as_let, as_typed_let) = (format!("fn {name}("), format!("let {name} = "), format!("let {name}: "));
    let mut found: Vec<(&str, String, usize)> = Vec::new();
    for s in app {
        let text = rows(&s.text).join("\n");
        let mut at = 0;
        for line in text.split('\n') {
            let t = line.trim();
            let opens = t.starts_with(&as_fn) || t.contains(&format!(" {as_fn}"))
                || ((t.starts_with(&as_let) || t.starts_with(&as_typed_let)) && t.ends_with('{'));
            if opens {
                found.push((s.rel.as_str(), text.clone(), at + indent(line)));
            }
            at += line.len() + 1;
        }
    }
    // An accessor: a function whose whole body is one expression that reads the stored value of the same name.
    let stored = format!("self.{name}");
    found.retain(|(_, text, at)| {
        let opened = block_from(text, *at);
        let body = opened[opened.find('{').map_or(0, |i| i + 1)..opened.len() - 1].trim();
        let is_fn = opened.lines().next().is_some_and(|l| l.contains(&as_fn));
        let reads_stored = body.strip_prefix(&stored).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        !(is_fn && reads_stored && !body.contains(';'))
    });
    // A delegate: beside a function of the name, a closure bound to the same name that hands its call to that function
    // (a feature's `wire` keeping `let apply_scan: Rc<…> = { …; Rc::new(move |d| folder_open::apply_scan(&s, d)) };`).
    let opens_fn = |text: &str, at: usize| block_from(text, at).lines().next().is_some_and(|l| l.contains(&as_fn));
    if found.iter().any(|(_, text, at)| opens_fn(text, *at)) {
        let call = format!("{name}(");
        found.retain(|(_, text, at)| {
            let opened = block_from(text, *at);
            opens_fn(text, *at) || !name_at(opened, &call).any(|k| k > 0 && opened.as_bytes()[k - 1] != b'.' && !opened[..k].ends_with("fn "))
        });
    }
    assert_eq!(found.len(), 1, "`{name}` opens one block in the app: {:?}", found.iter().map(|(f, _, _)| *f).collect::<Vec<_>>());
    let (_, text, at) = &found[0];
    block_from(text, *at).to_string()
}

/// The names the app's code binds to a value whose text holds `value`: `let take_out_dk = take_out_stash.clone();`
/// and `let take_out_u = &state.take_out_stash;` are both names for `take_out_stash`. So a rule can follow a shared
/// value into the closures and functions that hold it, whatever each calls its copy.
pub(crate) fn bound_to(app: &[Src], value: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in app {
        for line in rows(&s.text) {
            let Some((name, rhs)) = line.trim().strip_prefix("let ").and_then(|rest| rest.split_once(" = ")) else { continue };
            let name = name.trim_start_matches("mut ").trim();
            if !name.contains([' ', '(', ':', ',']) && rhs.contains(value) {
                out.push(name.to_string());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[test]
fn the_helper_cuts_blocks_and_test_modules_as_it_says() {
    let src = Src {
        rel: "src/x.rs".into(),
        text: "fn a() { let s = \"}\"; let c = '{'; }\n#[cfg(test)]\nmod t { fn x() { /* } */ } }\nfn b() {}\n#[cfg(test)]\nmod y_tests;\nfn c() {}\n".into(),
    };
    assert_eq!(product(&src), "fn a() { let s = \"}\"; let c = '{'; }\n\nfn b() {}\n\nfn c() {}\n");
    let all = [src];
    assert_eq!(block(&all, "fn a("), "fn a() { let s = \"}\"; let c = '{'; }");
    assert!(product(&Src { rel: "src/roll_view_tests.rs".into(), text: "fn x() {}".into() }).is_empty());
    assert_eq!(uses_in(&all, "fn "), vec![("src/x.rs".to_string(), 4)]);
    assert_eq!(uses_in_product(&all, "fn "), vec![("src/x.rs".to_string(), 3)]);
    assert_eq!(code_lines("a // b\n// c\nd").collect::<Vec<_>>(), ["a ", "d"]);
    // A test-only field (of a struct, or of a struct literal) goes alone, not with the next block after it.
    let fields = Src {
        rel: "src/f.rs".into(),
        text: "struct S {\n    a: u8,\n    #[cfg(test)]\n    hook: Box<dyn Fn(u8) -> u8 + Send>,\n}\nimpl S { fn keep(&self) {} }\nfn n() -> S { S { a: 1, #[cfg(test)] hook: Box::new(|_| { 0 }) } }\n".into(),
    };
    assert_eq!(product(&fields), "struct S {\n    a: u8,\n    \n}\nimpl S { fn keep(&self) {} }\nfn n() -> S { S { a: 1, } }\n");
    // A name opened twice where one opening is legitimate: an accessor of a stored closure, a delegate to a function.
    let opened = [
        Src { rel: "src/f.rs".into(), text: "impl S {\n    fn pj(&self) -> &Rc<Pj> {\n        self.pj.get().unwrap()\n    }\n    fn attach(&self) {\n        let pj: Rc<dyn Fn()> = {\n            Rc::new(move || note())\n        };\n    }\n}\n".into() },
        Src { rel: "src/g.rs".into(), text: "pub(crate) fn apply(d: u8) {\n    land(d);\n}\n".into() },
        Src { rel: "src/main.rs".into(), text: "fn main() {\n    let apply: Rc<dyn Fn(u8)> = {\n        Rc::new(move |d| g::apply(d))\n    };\n}\n".into() },
    ];
    assert!(named_block(&opened, "pj").contains("note()"), "the stored closure, not its accessor");
    assert!(named_block(&opened, "apply").contains("land(d)"), "the function, not the closure that hands it the call");
}
