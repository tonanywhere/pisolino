import importlib.util
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


def git(root, *args):
    env = {key: value for key, value in os.environ.items() if key not in (
        "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    )}
    return subprocess.run(
        ["git", "--no-pager", "--no-optional-locks", "-c", "core.hooksPath=/dev/null",
         "-c", "user.name=Verification test", "-c", "user.email=verify@example.invalid",
         "-c", "commit.gpgSign=false", *args],
        cwd=root, check=True, text=True, capture_output=True,
        env={**env, "GIT_EDITOR": "true", "GIT_CONFIG_NOSYSTEM": "1",
             "GIT_CONFIG_GLOBAL": os.devnull},
    ).stdout.strip()


class MergeVerificationTests(unittest.TestCase):
    def setUp(self):
        script = ROOT / "scripts/verify_merge.py"
        self.assertTrue(script.is_file(), "isolated merge verification is not implemented")
        spec = importlib.util.spec_from_file_location("verify_merge", script)
        self.module = importlib.util.module_from_spec(spec)
        sys.path.insert(0, str(ROOT / "scripts"))
        self.addCleanup(sys.path.pop, 0)
        spec.loader.exec_module(self.module)
        temp = tempfile.TemporaryDirectory(prefix="pisolino-verify-test-")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "repo"
        self.root.mkdir()
        git(self.root, "init", "--initial-branch=main", "--template=")
        self.version("0.1.0")
        (self.root / "shared.txt").write_text("base\n")
        self.commit("initial fixture")
        self.base = git(self.root, "rev-parse", "HEAD")

    def version(self, value):
        (self.root / "Cargo.toml").write_text(
            f'[package]\nname = "fixture"\nversion = "{value}"\n'
        )
        (self.root / "Cargo.lock").write_text(
            f'version = 4\n[[package]]\nname = "fixture"\nversion = "{value}"\n'
        )
        (self.root / "herdr-plugin.toml").write_text(
            f'id = "fixture.plugin"\nversion = "{value}"\n'
        )

    def commit(self, message):
        git(self.root, "add", ".")
        git(self.root, "commit", "-m", message)

    def feature(self, version="0.2.0"):
        git(self.root, "checkout", "-b", "feature", self.base)
        self.version(version)
        (self.root / "feature.txt").write_text("feature\n")
        self.commit("feature fixture")
        source = git(self.root, "rev-parse", "HEAD")
        git(self.root, "checkout", "main")
        return source

    def snapshot(self):
        return (
            git(self.root, "show-ref"),
            git(self.root, "symbolic-ref", "HEAD"),
            git(self.root, "status", "--porcelain"),
            (self.root / ".git/index").read_bytes(),
        )

    def test_checks_combined_tree_without_changing_original_checkout(self):
        source = self.feature()
        (self.root / "target.txt").write_text("target\n")
        self.commit("target fixture")
        before = self.snapshot()
        with self.module.prepare_merge(self.root, "feature") as candidate:
            self.assertEqual((candidate / "target.txt").read_text(), "target\n")
            self.assertEqual((candidate / "feature.txt").read_text(), "feature\n")
            self.assertNotEqual(candidate, self.root)
        self.assertFalse(candidate.exists())
        self.assertEqual(self.snapshot(), before)
        self.assertEqual(git(self.root, "rev-parse", "feature"), source)

    def test_rejects_version_collision_after_another_feature_lands(self):
        self.feature()
        self.version("0.2.0")
        (self.root / "other.txt").write_text("other feature\n")
        self.commit("another feature landed")
        before = self.snapshot()
        with self.assertRaisesRegex(ValueError, "increase"):
            with self.module.prepare_merge(self.root, "feature"):
                self.fail("colliding version reached checks")
        self.assertEqual(self.snapshot(), before)

    def test_rejects_conflicts_without_changing_original_checkout(self):
        self.feature()
        git(self.root, "checkout", "feature")
        (self.root / "shared.txt").write_text("feature change\n")
        self.commit("feature conflict")
        git(self.root, "checkout", "main")
        (self.root / "shared.txt").write_text("target change\n")
        self.commit("target conflict")
        before = self.snapshot()
        with self.assertRaisesRegex(ValueError, "[Mm]erge.*conflict"):
            with self.module.prepare_merge(self.root, "feature"):
                self.fail("conflict reached checks")
        self.assertEqual(self.snapshot(), before)

    def test_rejects_untracked_target_edits(self):
        self.feature()
        (self.root / "untracked.txt").write_text("keep me\n")
        with self.assertRaisesRegex(ValueError, "clean"):
            with self.module.prepare_merge(self.root, "feature"):
                self.fail("dirty checkout accepted")
        self.assertEqual((self.root / "untracked.txt").read_text(), "keep me\n")

    def test_rejects_tracked_target_edits(self):
        self.feature()
        (self.root / "shared.txt").write_text("keep me\n")
        with self.assertRaisesRegex(ValueError, "clean"):
            with self.module.prepare_merge(self.root, "feature"):
                self.fail("dirty checkout accepted")
        self.assertEqual((self.root / "shared.txt").read_text(), "keep me\n")

    def test_rejects_missing_branch(self):
        with self.assertRaisesRegex(ValueError, "branch"):
            with self.module.prepare_merge(self.root, "missing"):
                self.fail("missing branch accepted")

    def test_explicit_no_bump_accepts_behavior_preserving_candidate(self):
        self.feature("0.1.0")
        with self.module.prepare_merge(self.root, "feature", bump="none") as candidate:
            self.assertTrue((candidate / "feature.txt").is_file())

    def test_default_integration_requires_bump(self):
        self.feature("0.1.0")
        with self.assertRaisesRegex(ValueError, "increase"):
            with self.module.prepare_merge(self.root, "feature"):
                self.fail("unchanged version accepted")

    def test_cleans_temporary_checkout_when_checks_fail(self):
        self.feature()
        before = self.snapshot()
        with self.assertRaisesRegex(RuntimeError, "check failed"):
            with self.module.prepare_merge(self.root, "feature") as candidate:
                raise RuntimeError("check failed")
        self.assertFalse(candidate.exists())
        self.assertEqual(self.snapshot(), before)

    def test_rejects_target_head_moving_during_checks(self):
        self.feature()
        with self.assertRaisesRegex(ValueError, "changed.*rerun"):
            with self.module.prepare_merge(self.root, "feature"):
                (self.root / "concurrent.txt").write_text("concurrent\n")
                self.commit("concurrent target commit")

    def test_rejects_source_branch_moving_during_checks(self):
        self.feature()
        with self.assertRaisesRegex(ValueError, "changed.*rerun"):
            with self.module.prepare_merge(self.root, "feature"):
                git(self.root, "branch", "-f", "feature", "main")

    def install_cli_fixture(self):
        scripts = self.root / "scripts"
        scripts.mkdir()
        for name in ("verify.sh", "verify_merge.py", "verify_checks.sh", "check_version.py"):
            shutil.copyfile(ROOT / "scripts" / name, scripts / name)
        tests = self.root / "tests"
        tests.mkdir()
        for name in ("version_check.py", "verify_merge.py", "pty_harness.py"):
            (tests / name).write_text("pass\n")
        shell_tests = tests / "shells"
        shell_tests.mkdir()
        (shell_tests / "zsh.zsh").write_text(":\n")
        (shell_tests / "bash.bash").write_text(":\n")
        (tests / "install.sh").write_text(":\n")
        shell_plugins = self.root / "shells"
        (shell_plugins / "zsh").mkdir(parents=True)
        (shell_plugins / "bash").mkdir(parents=True)
        (shell_plugins / "zsh" / "pisolino.plugin.zsh").write_text(":\n")
        (shell_plugins / "bash" / "pisolino.bash").write_text(":\n")
        herdr = shell_plugins / "herdr"
        herdr.mkdir(parents=True)
        shutil.copyfile(ROOT / "shells/herdr/pisolino-shell", herdr / "pisolino-shell")
        (herdr / "pisolino-shell").chmod(0o755)
        (shell_tests / "herdr.sh").write_text(":\n")
        self.commit("install verification tools fixture")
        bins = self.root.parent / "bin"
        bins.mkdir()
        (bins / "zsh").write_text("#!/bin/sh\nexit 0\n")
        (bins / "cargo").write_text(
            '#!/bin/sh\nif [ -f FAIL_CHECK ]; then exit 17; fi\n'
            'if [ -f EXPECT_COMBINED ]; then test -f target.txt && test -f feature.txt; fi\n'
        )
        for path in bins.iterdir():
            path.chmod(0o755)
        return {**os.environ, "PATH": str(bins) + os.pathsep + os.environ["PATH"]}

    def cli(self, env, *args):
        return subprocess.run(
            ["sh", "scripts/verify.sh", *args], cwd=self.root,
            env=env, text=True, capture_output=True, timeout=30,
        )

    def run_checks(self, env):
        return subprocess.run(
            ["sh", "scripts/verify_checks.sh", "."], cwd=self.root,
            env=env, text=True, capture_output=True, timeout=30,
        )

    def test_checks_discover_shell_plugins_tests_and_legacy_zsh_test(self):
        env = self.install_cli_fixture()
        (self.root / "shells/example").mkdir(parents=True)
        (self.root / "shells/example/pisolino.zsh").write_text(":\n")
        (self.root / "tests/shells/example.zsh").write_text(":\n")
        (self.root / "tests/plugin.zsh").write_text(":\n")
        log = self.root.parent / "zsh.log"
        env["ZSH_LOG"] = str(log)
        (self.root.parent / "bin/zsh").write_text(
            '#!/bin/sh\nprintf "%s\\n" "$*" >> "$ZSH_LOG"\n'
        )
        result = self.run_checks(env)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        calls = log.read_text()
        self.assertIn("-n shells/zsh/pisolino.plugin.zsh", calls)
        self.assertIn("-n shells/example/pisolino.zsh", calls)
        self.assertIn("tests/plugin.zsh", calls)
        self.assertIn("tests/shells/example.zsh", calls)

    def test_checks_require_a_test_for_each_shell_plugin(self):
        env = self.install_cli_fixture()
        (self.root / "shells/example").mkdir(parents=True)
        (self.root / "shells/example/pisolino.bash").write_text(":\n")
        result = self.run_checks(env)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing shell test: tests/shells/example.bash", result.stderr)

    def test_checks_accept_herdr_files(self):
        env = self.install_cli_fixture()
        result = self.run_checks(env)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_checks_require_herdr_directory_for_the_test(self):
        env = self.install_cli_fixture()
        shutil.rmtree(self.root / "shells/herdr")
        result = self.run_checks(env)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing Herdr shell directory", result.stderr)

    def test_checks_require_executable_herdr_launcher(self):
        env = self.install_cli_fixture()
        (self.root / "shells/herdr/pisolino-shell").chmod(0o644)
        result = self.run_checks(env)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Herdr launcher is not executable", result.stderr)

    def test_cli_runs_cargo_offline(self):
        env = self.install_cli_fixture()
        cargo = self.root.parent / "bin/cargo"
        cargo.write_text('#!/bin/sh\ntest "${CARGO_NET_OFFLINE-}" = true\n')
        env["CARGO_NET_OFFLINE"] = "false"
        result = self.cli(env)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def assert_downstream_git_isolated(self, variable, relative):
        env = self.install_cli_fixture()
        (self.root / "tests/pty_harness.py").write_text(
            'import subprocess\nsubprocess.run(["git", "add", "."], check=True)\n'
        )
        self.commit("exercise downstream git operations")
        self.base = git(self.root, "rev-parse", "HEAD")
        self.feature()
        before = self.snapshot()
        env[variable] = str(self.root / relative)
        result = self.cli(env, "--merge", "feature")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self.snapshot(), before)

    def test_cli_isolates_downstream_git_from_callers_index(self):
        self.assert_downstream_git_isolated("GIT_INDEX_FILE", ".git/index")

    def test_cli_isolates_downstream_git_from_callers_repository(self):
        self.assert_downstream_git_isolated("GIT_DIR", ".git")

    def test_cli_isolates_downstream_git_from_callers_worktree(self):
        self.assert_downstream_git_isolated("GIT_WORK_TREE", ".")

    def test_cli_plain_mode_checks_uncommitted_development_files(self):
        env = self.install_cli_fixture()
        (self.root / "FAIL_CHECK").touch()
        result = self.cli(env)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("Development verification passed", result.stdout)

    def test_cli_plain_mode_accepts_uncommitted_development_files(self):
        env = self.install_cli_fixture()
        (self.root / "shared.txt").write_text("development edit\n")
        result = self.cli(env)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("Development verification passed", result.stdout)

    def test_cli_merge_runs_checks_on_combined_tree_and_reports_pinned_commits(self):
        env = self.install_cli_fixture()
        self.base = git(self.root, "rev-parse", "HEAD")
        source = self.feature()
        (self.root / "target.txt").write_text("target\n")
        (self.root / "EXPECT_COMBINED").touch()
        self.commit("target-side check fixture")
        target = git(self.root, "rev-parse", "HEAD")
        before = self.snapshot()
        result = self.cli(env, "--merge", "feature")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(target, result.stdout)
        self.assertIn(source, result.stdout)
        self.assertIn("Integration verification passed", result.stdout)
        self.assertEqual(self.snapshot(), before)

    def test_cli_merge_runs_the_candidate_gate(self):
        env = self.install_cli_fixture()
        self.base = git(self.root, "rev-parse", "HEAD")
        self.feature()
        git(self.root, "checkout", "feature")
        (self.root / "scripts/verify_checks.sh").write_text(
            '#!/bin/sh\nprintf "feature\\n" >> "$GATE_LOG"\n'
        )
        self.commit("feature gate fixture")
        git(self.root, "checkout", "main")
        gate_log = self.root.parent / "gate.log"
        env["GATE_LOG"] = str(gate_log)
        result = self.cli(env, "--merge", "feature")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(gate_log.read_text(), "feature\n")

    def test_cli_propagates_check_failure(self):
        env = self.install_cli_fixture()
        self.base = git(self.root, "rev-parse", "HEAD")
        self.feature()
        (self.root / "FAIL_CHECK").touch()
        self.commit("failing check fixture")
        before = self.snapshot()
        result = self.cli(env, "--merge", "feature")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("Integration verification passed", result.stdout)
        self.assertEqual(self.snapshot(), before)

    def test_cli_merge_accepts_explicit_no_bump(self):
        env = self.install_cli_fixture()
        self.base = git(self.root, "rev-parse", "HEAD")
        self.feature("0.1.0")
        result = self.cli(env, "--merge", "feature", "--bump", "none")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("Integration verification passed", result.stdout)

    def test_cli_rejects_empty_branch(self):
        env = self.install_cli_fixture()
        result = self.cli(env, "--merge", "")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("Development verification passed", result.stdout)

    def test_cli_preserves_sibling_shellsaver_discovery_in_temporary_checkout(self):
        env = self.install_cli_fixture()
        env.pop("PISOLINO_SHELLSAVER_ROOT", None)
        env.pop("ZSH", None)
        shellsaver = self.root.parent / "ohmyzsh"
        (shellsaver / "tools").mkdir(parents=True)
        (shellsaver / "tools/shellsaver.zsh").touch()
        (self.root / "tests/pty_harness.py").write_text(
            'import os\nfrom pathlib import Path\n'
            'assert (Path(os.environ["PISOLINO_SHELLSAVER_ROOT"]) / "tools/shellsaver.zsh").is_file()\n'
        )
        self.commit("check original shellsaver discovery")
        self.base = git(self.root, "rev-parse", "HEAD")
        self.feature()
        result = self.cli(env, "--merge", "feature")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_cli_resolves_relative_shellsaver_configuration_before_relocation(self):
        env = self.install_cli_fixture()
        (self.root / "shellsaver/tools").mkdir(parents=True)
        (self.root / "shellsaver/tools/shellsaver.zsh").touch()
        (self.root / "tests/pty_harness.py").write_text(
            'import os\nfrom pathlib import Path\n'
            'assert Path(os.environ["PISOLINO_SHELLSAVER_ROOT"]).is_absolute()\n'
            'assert (Path(os.environ["PISOLINO_SHELLSAVER_ROOT"]) / "tools/shellsaver.zsh").is_file()\n'
        )
        self.commit("check relative shellsaver configuration")
        self.base = git(self.root, "rev-parse", "HEAD")
        self.feature()
        env["PISOLINO_SHELLSAVER_ROOT"] = "shellsaver"
        result = self.cli(env, "--merge", "feature")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_cli_rejects_no_bump_without_merge(self):
        env = self.install_cli_fixture()
        result = self.cli(env, "--bump", "none")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("--merge", result.stderr)

    def test_cli_rejects_old_base_interface(self):
        env = self.install_cli_fixture()
        result = self.cli(env, "--base", self.base)
        self.assertNotEqual(result.returncode, 0)


if __name__ == "__main__":
    unittest.main()
