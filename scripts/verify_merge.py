"""Verify the active worktree, or an isolated merge into its current HEAD."""

import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib

from check_version import check as check_version


ROOT = Path(__file__).resolve().parents[1]


def git_environment():
    # Inherited Git context must not redirect commands or fixtures to the caller.
    return {key: value for key, value in os.environ.items() if key not in (
        "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    )}


def git(root, *args, check=True):
    env = git_environment()
    env["GIT_EDITOR"] = "true"
    return subprocess.run(
        ["git", "--no-pager", "--no-optional-locks",
         "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false",
         "-c", "user.name=Pisolino verification", "-c", "user.email=verify@example.invalid",
         "-c", "commit.gpgSign=false", "-c", "merge.autoStash=false",
         "-c", "rerere.enabled=false", *args],
        cwd=root, env=env, check=check, capture_output=True, text=True,
    )


def resolve(root, ref):
    return git(root, "rev-parse", "--verify", "--end-of-options", ref + "^{commit}").stdout.strip()


@contextmanager
def prepare_merge(root, branch, bump="required"):
    if git(root, "status", "--porcelain", "--untracked-files=normal").stdout:
        raise ValueError("integration verification requires a clean target worktree; commit or move edits first")
    ref = "refs/heads/" + branch
    if git(root, "check-ref-format", ref, check=False).returncode:
        raise ValueError(f"invalid local branch: {branch!r}")
    try:
        source = resolve(root, ref)
    except subprocess.CalledProcessError as error:
        raise ValueError(f"local branch not found: {branch!r}") from error
    target = resolve(root, "HEAD")
    print(f"Target HEAD: {target}\nSource {branch}: {source}", flush=True)
    before = tomllib.loads(git(root, "show", target + ":Cargo.toml").stdout)["package"]

    # A separate clone avoids touching the caller's index, refs, or worktree registry.
    with tempfile.TemporaryDirectory(prefix="pisolino-verify-") as directory:
        candidate = Path(directory) / "candidate"
        git(root, "clone", "--shared", "--no-checkout", "--template=", "--", str(root), str(candidate))
        git(candidate, "checkout", "--detach", target)
        merged = git(candidate, "merge", "--no-commit", "--no-ff", source, check=False)
        if merged.returncode:
            raise ValueError("Merge failed (conflict or incompatible histories):\n" + merged.stdout + merged.stderr)
        version = check_version(candidate, before, bump)
        print(f"Integration version check passed: {before['version']} -> {version} ({bump})", flush=True)
        yield candidate
        if resolve(root, "HEAD") != target or resolve(root, ref) != source:
            raise ValueError("target HEAD or source branch changed during verification; rerun before merging")


def check_environment(root):
    env = git_environment()
    configured = env.get("PISOLINO_SHELLSAVER_ROOT") or env.get("ZSH")
    if configured:
        path = Path(configured).expanduser()
        env["PISOLINO_SHELLSAVER_ROOT"] = str((root / path).resolve())
    else:
        sibling = root.parent / "ohmyzsh"
        if (sibling / "tools/shellsaver.zsh").is_file():
            # The temporary clone no longer shares the invoking checkout's siblings.
            env["PISOLINO_SHELLSAVER_ROOT"] = str(sibling.resolve())
    return env


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--merge", metavar="BRANCH", help="verify an isolated merge of a local branch into current HEAD")
    parser.add_argument("--bump", choices=("required", "none"), help="integration version policy (default: required)")
    args = parser.parse_args(argv)
    if args.bump and args.merge is None:
        parser.error("--bump requires --merge; development mode only checks version consistency")
    runner = ROOT / "scripts/verify_checks.sh"
    try:
        env = check_environment(ROOT)
        if args.merge is not None:
            with prepare_merge(ROOT, args.merge, args.bump or "required") as candidate:
                subprocess.run(["sh", str(runner), str(candidate)], env=env, check=True)
            print("Integration verification passed for the printed commits. No branches were merged.", flush=True)
        else:
            subprocess.run(["sh", str(runner), str(ROOT)], env=env, check=True)
            print("Development verification passed.", flush=True)
    except subprocess.CalledProcessError as error:
        details = (error.stdout or "") + (error.stderr or "")
        print(f"Verification failed (exit {error.returncode}): {details}", file=sys.stderr)
        return 1
    except (ValueError, KeyError, TypeError, OSError) as error:
        print(f"Verification failed: {error}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("Verification interrupted.", file=sys.stderr)
        return 130
    return 0


if __name__ == "__main__":
    sys.exit(main())
