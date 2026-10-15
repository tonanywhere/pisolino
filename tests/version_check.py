import importlib.util
from pathlib import Path
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts/check_version.py"


class VersionCheckTests(unittest.TestCase):
    def check(self, old, new, locked, bump="required"):
        spec = importlib.util.spec_from_file_location("check_version", SCRIPT)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module.validate(old, new, locked, bump)

    def test_development_accepts_consistent_version_without_base(self):
        self.assertIsNone(self.check(None, "0.1.1", "0.1.1"))

    def test_development_rejects_lockfile_mismatch(self):
        with self.assertRaisesRegex(ValueError, "Cargo.lock"):
            self.check(None, "0.1.1", "0.1.0")

    def test_development_rejects_unstable_version(self):
        with self.assertRaisesRegex(ValueError, "stable"):
            self.check(None, "0.2.0-rc.1", "0.2.0-rc.1")

    def test_accepts_increased_version(self):
        self.assertIsNone(self.check("0.1.1", "0.2.0", "0.2.0"))

    def test_rejects_unchanged_version(self):
        with self.assertRaisesRegex(ValueError, "increase"):
            self.check("0.1.1", "0.1.1", "0.1.1")

    def test_rejects_decreased_version(self):
        with self.assertRaisesRegex(ValueError, "increase"):
            self.check("0.2.0", "0.1.2", "0.1.2")

    def test_rejects_lockfile_mismatch(self):
        with self.assertRaisesRegex(ValueError, "Cargo.lock"):
            self.check("0.1.1", "0.2.0", "0.1.1")

    def test_explicit_no_bump_accepts_unchanged_version(self):
        self.assertIsNone(self.check("0.1.1", "0.1.1", "0.1.1", "none"))

    def test_no_bump_does_not_hide_version_changes(self):
        with self.assertRaisesRegex(ValueError, "unchanged"):
            self.check("0.1.1", "0.2.0", "0.2.0", "none")

    def test_compares_versions_numerically(self):
        self.assertIsNone(self.check("0.9.0", "0.10.0", "0.10.0"))

    def test_rejects_unsupported_versions(self):
        with self.assertRaisesRegex(ValueError, "stable"):
            self.check("0.1.1", "0.2.0-rc.1", "0.2.0-rc.1")


if __name__ == "__main__":
    unittest.main()
