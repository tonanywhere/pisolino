import importlib.util
from pathlib import Path
import shutil
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts/check_version.py"


def module():
    spec = importlib.util.spec_from_file_location("check_version", SCRIPT)
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


class VersionCheckTests(unittest.TestCase):
    def check(self, old, new, locked, bump="required"):
        return module().validate(old, new, locked, bump)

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


class ManifestVersionCheckTests(unittest.TestCase):
    def root(self, manifest="0.1.1", manifest_text=None):
        directory = Path(tempfile.mkdtemp(prefix="pisolino-version-"))
        self.addCleanup(shutil.rmtree, directory)
        (directory / "Cargo.toml").write_text(
            '[package]\nname = "pisolino"\nversion = "0.1.1"\n'
        )
        (directory / "Cargo.lock").write_text(
            'version = 4\n[[package]]\nname = "pisolino"\nversion = "0.1.1"\n'
        )
        if manifest_text is not None:
            (directory / "herdr-plugin.toml").write_text(manifest_text)
        elif manifest is not None:
            (directory / "herdr-plugin.toml").write_text(
                f'id = "tonanywhere.pisolino"\nversion = "{manifest}"\n'
            )
        return directory

    def test_accepts_matching_manifest_version(self):
        self.assertEqual(module().check(self.root()), "0.1.1")

    def test_rejects_manifest_version_mismatch(self):
        with self.assertRaisesRegex(
            ValueError,
            r"herdr-plugin\.toml version '0\.1\.0' must match Cargo\.toml version '0\.1\.1'",
        ):
            module().check(self.root(manifest="0.1.0"))

    def test_rejects_missing_manifest(self):
        with self.assertRaisesRegex(
            ValueError, r"missing plugin manifest .*herdr-plugin\.toml"
        ):
            module().check(self.root(manifest=None))

    def test_rejects_manifest_without_version(self):
        with self.assertRaisesRegex(
            ValueError, r"herdr-plugin\.toml is missing its version"
        ):
            module().check(
                self.root(manifest_text='id = "tonanywhere.pisolino"\n')
            )

    def test_rejects_malformed_manifest(self):
        with self.assertRaisesRegex(
            ValueError, r"invalid plugin manifest .*herdr-plugin\.toml"
        ):
            module().check(
                self.root(manifest_text='id = "tonanywhere.pisolino"\nversion =\n')
            )


if __name__ == "__main__":
    unittest.main()
