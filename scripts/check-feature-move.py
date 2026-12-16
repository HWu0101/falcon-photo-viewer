#!/usr/bin/env python3
"""Compare moved Rust bodies with Git, ignoring comment text and leading aliases.

Usage: check-feature-move.py BASE FEATURE ORIGINAL [ORIGINAL ...]
       [--pairs PAIRS.json] [--allow ALLOW.json]

Paths are repository-relative. Without a table, pair definitions with the same
name. A table is a list of objects with "before" and "after" selectors, and an
optional "aliases" count of leading code lines in the new body. Simple borrow
aliases at the top are detected automatically. Selectors are
"on_name", "fn name", "let name" (a local closure), or "@first-last" (inclusive
lines of an inline block). Prefix a base selector with "basename::" to choose
its file. A table supplies all pairs when automatic pairing is insufficient.
ALLOW maps the new selectors to exact unified hunk lines, excluding file headers.
Literal differences always fail, even inside aliases or listed body changes.
"""

import argparse
from collections import Counter
from difflib import unified_diff
import json
from pathlib import Path
import re
import subprocess
import sys
from textwrap import dedent


# Rust's quoted tokens can contain delimiters and apparent comments. Recognize
# characters separately from lifetimes, which are ordinary code for this check.
TOKEN = re.compile(
    r"//|/\*|(?<!\w)(?:br|cr|r)(?P<hashes>\#*)\""
    r'|(?:[bc])?"(?:[^"\\]|\\[\s\S])*"'
    r"|b?'(?:[^'\\\n]|\\(?:u\{[\da-fA-F_]+\}|x[\da-fA-F]{2}|.))'"
)
DEFINITION = re.compile(r"\bapp\.(on_\w+)\s*\(|\bfn\s+(\w+)\b")
DELIMITER = re.compile(r"[(){}\[\]]")
OPEN = {"(": ")", "{": "}", "[": "]"}
CLOSURE = r"(?:move\s+)?\|[^|]*\|"
BORROW_ALIAS = re.compile(r"let \w+ = &[*.\w]+;")


def tokens(source):
    """Yield (kind, start, end), including nested Rust block comments."""
    start = 0
    while match := TOKEN.search(source, start):
        token = match[0]
        end = match.end()
        kind = "literal"
        if token == "//":
            kind = "comment"
            end = source.find("\n", end)
            if end == -1:
                end = len(source)
        elif token == "/*":
            kind = "comment"
            depth = 1
            while depth:
                bracket = re.search(r"/\*|\*/", source[end:])
                if bracket is None:
                    raise ValueError("unterminated block comment")
                end += bracket.end()
                depth += 1 if bracket[0] == "/*" else -1
        elif match["hashes"] is not None:
            closing = '"' + match["hashes"]
            end = source.find(closing, end)
            if end == -1:
                raise ValueError("unterminated raw string")
            end += len(closing)
        elif token.endswith("'"):
            kind = "character"
        yield kind, match.start(), end
        start = end


def mask(source, spans):
    """Hide tokens from the delimiter search without shifting offsets."""
    parts = []
    position = 0
    for _, start, end in spans:
        parts.extend((source[position:start], re.sub(r"[^\n]", " ", source[start:end])))
        position = end
    return "".join(parts) + source[position:]


def close_at(code, start):
    stack = []
    for match in DELIMITER.finditer(code, start):
        char = match[0]
        if char in OPEN:
            stack.append(OPEN[char])
        elif not stack or stack.pop() != char:
            break
        if not stack:
            return match.start()
    raise ValueError("unbalanced delimiters")


class Source:
    def __init__(self, path, text):
        self.path = path
        self.text = text
        self.code = mask(text, tokens(text))
        self.definitions = {}
        for match in DEFINITION.finditer(self.code):
            name = match[1] or f"fn {match[2]}"
            self.definitions.setdefault(name, []).append(match.end())

    def body(self, selector):
        if selector.startswith("@"):
            first, last = map(int, selector[1:].split("-"))
            lines = self.text.splitlines(keepends=True)
            if not 1 <= first <= last <= len(lines):
                raise ValueError(f"invalid range {selector} in {self.path}")
            return "".join(lines[first - 1:last])
        if selector.startswith("let "):
            name = re.escape(selector[4:])
            starts = [m.end() for m in re.finditer(rf"\blet\s+{name}\s*[:=]", self.code)]
        else:
            starts = self.definitions.get(selector, [])
        if len(starts) != 1:
            raise ValueError(f"expected one {selector} in {self.path}, found {len(starts)}")
        start = starts[0]
        if selector.startswith("fn "):
            args = self.code.index("(", start)
            tail = close_at(self.code, args) + 1
            opening = re.search(r"[;{]", self.code[tail:])
            if not opening or opening[0] != "{":
                raise ValueError(f"no function body for {selector} in {self.path}")
            start = tail + opening.start()
        else:
            if selector.startswith("on_"):
                limit = close_at(self.code, start - 1)
                header = re.match(rf"\s*{CLOSURE}", self.code[start:limit])
            else:
                # The old main() stored some callbacks in local Rc<dyn Fn>s.
                limit = len(self.code)
                header = re.search(CLOSURE, self.code[start:limit])
            if not header:
                raise ValueError(f"no closure for {selector} in {self.path}")
            start += header.end()
            while start < limit and self.text[start].isspace():
                start += 1
            if self.code.startswith("->", start):
                start = self.code.index("{", start, limit)
            if self.code[start] != "{":
                return self.text[start:limit].strip()
        return self.text[start + 1:close_at(self.code, start)]


def body_parts(body):
    spans = list(tokens(body))
    literals = Counter(body[start:end] for kind, start, end in spans if kind == "literal")
    comment_spans = [(kind, start, end) for kind, start, end in spans if kind == "comment"]
    comments = Counter(line.strip() for _, start, end in comment_spans
                       for line in body[start:end].splitlines())
    stripped = mask(body, comment_spans)
    # Discard comment-only lines, keeping authored blank lines and the remaining
    # code's indentation relative to the enclosing body.
    code = dedent("\n".join(clean.rstrip() for raw, clean in
                            zip(body.splitlines(), stripped.splitlines())
                            if clean.strip() or not raw.strip())).strip("\n").splitlines()
    return code, literals, comments


def show_counts(label, before, after):
    print(f"  {label} ({sum(before.values())} before, {sum(after.values())} after)")
    for side, delta in (("-", before - after), ("+", after - before)):
        for value, count in sorted(delta.items()):
            print(f"    {side} {count} × {value}")
    if before == after:
        print("    identical")


def check_aliases(lines, selector):
    code = "\n".join(lines)
    code = mask(code, tokens(code))
    position = 0
    while code[position:].strip():
        binding = re.match(r"\s*let\s+", code[position:])
        if not binding:
            raise ValueError(f"the alias prefix must contain only let bindings for {selector}")
        position += binding.end()
        while marker := re.search(r"[;({\[]", code[position:]):
            position += marker.start()
            if marker[0] == ";":
                position += 1
                break
            position = close_at(code, position) + 1
        else:
            raise ValueError(f"the alias prefix ends inside a let binding for {selector}")


def compare(before, after, pair, allowed):
    old_code, old_literals, old_comments = body_parts(before)
    new_code, new_literals, new_comments = body_parts(after)
    alias_count = pair.get("aliases")
    if alias_count is None:
        alias_count = 0
        for line in new_code:
            if not BORROW_ALIAS.fullmatch(line) or line in old_code:
                break
            alias_count += 1
    if not isinstance(alias_count, int) or not 0 <= alias_count <= len(new_code):
        raise ValueError(f"invalid alias count for {pair['after']}")
    aliases, new_code = new_code[:alias_count], new_code[alias_count:]
    while aliases and new_code and not new_code[0]:
        new_code.pop(0)
    check_aliases(aliases, pair["after"])
    print(f"\n{pair['before']} → {pair['after']}")
    show_counts("String literals", old_literals, new_literals)
    print("  Leading aliases" + (":" if aliases else ": none"))
    for line in aliases:
        print(f"    {line}")
    diff = list(unified_diff(old_code, new_code, fromfile="original", tofile="feature", lineterm=""))
    print("  Body without comments or aliases" + (":" if diff else ": identical"))
    for line in diff:
        print(f"    {line}")
    show_counts("Comment lines", old_comments, new_comments)
    matches = diff[2:] == allowed
    if diff or allowed:
        print(f"  {'Matches' if matches else 'Does not match'} the listed body changes")
    return old_literals == new_literals and matches


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("base")
    parser.add_argument("feature", type=Path)
    parser.add_argument("originals", type=Path, nargs="+")
    parser.add_argument("--pairs", type=Path)
    parser.add_argument("--allow", type=Path)
    args = parser.parse_args()
    sources = [Source(path, subprocess.check_output(
        ["git", "show", f"{args.base}:{path.as_posix()}"]).decode("utf-8")) for path in args.originals]
    feature = Source(args.feature, args.feature.read_text(encoding="utf-8"))
    if args.pairs:
        pairs = json.loads(args.pairs.read_text(encoding="utf-8"))
    else:
        pairs = [{"before": name, "after": name} for name in feature.definitions
                 if any(name in source.definitions for source in sources)]
    if not pairs:
        raise ValueError("no body pairs found")
    allowances = json.loads(args.allow.read_text(encoding="utf-8")) if args.allow else {}
    if extra := allowances.keys() - {pair["after"] for pair in pairs}:
        raise ValueError(f"allowances have no matching pair: {', '.join(sorted(extra))}")

    failures = 0
    for pair in pairs:
        file_name, _, selector = pair["before"].rpartition("::")
        if file_name:
            originals = [source for source in sources if source.path.name == file_name]
        else:
            originals = [source for source in sources if selector in source.definitions]
        if len(originals) != 1:
            raise ValueError(f"choose one original file for {pair['before']}")
        if not compare(originals[0].body(selector), feature.body(pair["after"]), pair,
                       allowances.get(pair["after"], [])):
            failures += 1
    print(f"\n{len(pairs) - failures}/{len(pairs)} pairs match")
    return int(bool(failures))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(f"check-feature-move: {error}")
