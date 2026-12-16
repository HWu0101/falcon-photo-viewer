"""Set Falcon's version in every file that carries it, then check the release materials.

Usage, from any folder:  python scripts/set-version.py 2.0.0-test.23

The version is SemVer: a release (2.0.0) or a pre-release (2.0.0-test.22). A test build of the
coming release is that release's pre-release, "<release>-test.<number>", so the release itself
counts as newer than every one of its test builds (`version_cmp` in settings_file.rs).

The number lives in four files, all changed here and nowhere else:
  falcon/native/Cargo.toml                  the package version (the app reads it as CARGO_PKG_VERSION)
  falcon/Cargo.lock                         falcon-native's entry, so `cargo --locked` accepts the change
  THIRD-PARTY-NOTICES.txt                   "falcon-native <version>" in the generated notices
  docs/licenses/dependency-inventory.json   falcon-native's row and the hashes of the three files above
The edit is exactly what `scripts/generate-notices.py` would write for the new number (its `--check`
proves it where cargo-about is installed), without needing cargo-about or a network. Each file keeps
its own line endings. The script runs `scripts/release_materials.py`'s check first (it refuses, writing
nothing, when the materials are already out of date) and again at the end, and fails if that fails.
"""

import hashlib
import json
from pathlib import Path
import re
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT/'scripts'))
from release_materials import validate  # noqa: E402

# SemVer 2.0 without build metadata: a "+" part would be dropped by the ordering and is no use in a
# file name. Numeric parts carry no leading zero.
NUMBER = r'(?:0|[1-9]\d*)'
IDENT = r'(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)'
SEMVER = re.compile(rf'{NUMBER}\.{NUMBER}\.{NUMBER}(?:-{IDENT}(?:\.{IDENT})*)?')

CARGO_TOML = 'falcon/native/Cargo.toml'
CARGO_LOCK = 'falcon/Cargo.lock'
NOTICES = 'THIRD-PARTY-NOTICES.txt'
INVENTORY = 'docs/licenses/dependency-inventory.json'


def read(name):
    """A file's text with LF line endings, and the line ending it is written back with. A Windows
    checkout with core.autocrlf has CRLF; the repository and every pinned hash use LF."""
    text = (ROOT/name).read_bytes().decode('utf-8')
    return text.replace('\r\n', '\n'), '\r\n' if '\r\n' in text else '\n'


def replace_once(text, old, new, name):
    if text.count(old) != 1:
        raise ValueError(f'{name}: expected exactly one {old!r}, found {text.count(old)}')
    return text.replace(old, new)


def new_texts(version):
    """Every changed file's new text (LF) and line ending, worked out before anything is written."""
    if not SEMVER.fullmatch(version):
        raise ValueError(f'Not a SemVer version without build metadata: {version!r}')
    manifest, manifest_eol = read(CARGO_TOML)
    old = tomllib.loads(manifest)['package']['version']
    if old == version:
        return old, {}
    texts = {}
    # The package version is the only `version` key at column 0 (dependencies are indented or inline).
    texts[CARGO_TOML] = replace_once(manifest, f'\nversion = "{old}"\n', f'\nversion = "{version}"\n',
                                     CARGO_TOML), manifest_eol
    lock, lock_eol = read(CARGO_LOCK)
    texts[CARGO_LOCK] = replace_once(lock, f'name = "falcon-native"\nversion = "{old}"\n',
                                     f'name = "falcon-native"\nversion = "{version}"\n', CARGO_LOCK), lock_eol
    notices, notices_eol = read(NOTICES)
    notices, count = re.subn(rf'(?<=\bfalcon-native ){re.escape(old)}(?=,|\n)', version, notices)
    if count != 1:
        raise ValueError(f'{NOTICES}: expected one "falcon-native {old}", found {count}')
    texts[NOTICES] = notices, notices_eol
    raw, inventory_eol = read(INVENTORY)
    inventory = json.loads(raw)
    # Written exactly as generate-notices.py writes it, or this edit would reformat a generated file.
    if json.dumps(inventory, indent=2)+'\n' != raw:
        raise ValueError(f'{INVENTORY} is not in the generator\'s format; run scripts/generate-notices.py')
    rows = [p for p in inventory['packages'] if p['name'] == 'falcon-native']
    if len(rows) != 1 or rows[0]['version'] != old:
        raise ValueError(f'{INVENTORY}: expected one falcon-native {old} row')
    rows[0]['version'] = version

    def lf_hash(name):  # release_materials.text_hash of the text about to be written
        return hashlib.sha256(texts[name][0].encode('utf-8')).hexdigest()

    inventory['lock_sha256'] = lf_hash(CARGO_LOCK)
    inventory['project_inputs'][CARGO_TOML] = lf_hash(CARGO_TOML)
    inventory['notices_sha256'] = lf_hash(NOTICES)
    texts[INVENTORY] = json.dumps(inventory, indent=2)+'\n', inventory_eol
    return old, texts


def main(argv):
    if len(argv) != 2:
        print(__doc__.strip().splitlines()[2], file=sys.stderr)
        return 2
    # The pins are re-written below; checked first, so a stale inventory (a crate added without
    # regenerating the notices) is never re-pinned into a passing one. Nothing is written then.
    try:
        validate(ROOT)
    except ValueError as error:
        print(f'set-version: the release materials are already out of date ({error}); '
              'run scripts/generate-notices.py first', file=sys.stderr)
        return 1
    try:
        old, texts = new_texts(argv[1])
    except ValueError as error:
        print(f'set-version: {error}', file=sys.stderr)
        return 1
    for name, (text, eol) in texts.items():
        (ROOT/name).write_bytes(text.replace('\n', eol).encode('utf-8'))
    try:
        validate(ROOT)
    except ValueError as error:
        print(f'set-version: release materials check failed: {error}', file=sys.stderr)
        return 1
    if not texts:
        print(f'Falcon is already {old}; release notices match the locked source')
    else:
        print(f'Falcon {old} -> {argv[1]}: {", ".join(texts)}; release notices match the locked source')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
