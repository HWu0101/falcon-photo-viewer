"""Keep the Mac hosting and Windows wheel patches within their exact source allowlists."""
import hashlib
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]
VENDOR = ROOT / "falcon/vendor/winit"
ALLOWED = {"Cargo.toml", "src/platform/macos.rs", "src/platform_impl/macos/view.rs",
           "src/platform_impl/macos/window_delegate.rs", "src/lib.rs",
           "src/platform_impl/windows/event_loop.rs", "src/platform_impl/windows/window.rs"}
ADDED = {"FALCON-CHANGES.md", "src/falcon_scroll.rs", "src/falcon_pump.rs", "src/falcon_paint.rs"}


class VendorTest(unittest.TestCase):
    def test_only_declared_patch_files_differ_from_upstream(self):
        original = json.loads((ROOT / "scripts/winit-upstream-sha256.json").read_text())
        current = {p.relative_to(VENDOR).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
                   for p in VENDOR.rglob("*") if p.is_file()}
        self.assertEqual(set(current), set(original) | ADDED, "unexpected added/missing vendor source")
        changed = {name for name in original if original[name] != current[name]}
        self.assertEqual(changed, ALLOWED)
        # Every undeclared file, including other Windows/shared code, version, licence and build script.
        self.assertGreater(len(original) - len(changed), 200)


if __name__ == "__main__":
    unittest.main()
