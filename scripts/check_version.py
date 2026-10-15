"""Check stable manifest/lockfile versions, optionally against an integration target."""

import argparse
from pathlib import Path
import re
import sys
import tomllib


def stable_version(value):
    if not isinstance(value, str) or not re.fullmatch(
        r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", value
    ):
        raise ValueError(f"expected a stable major.minor.patch version, got {value!r}")
    return tuple(map(int, value.split(".")))


def validate(old, new, locked, bump):
    current = stable_version(new)
    if new != locked:
        raise ValueError("Cargo.lock package version must match Cargo.toml")
    if old is None:
        return
    previous = stable_version(old)
    if bump == "required" and current <= previous:
        raise ValueError(
            f"package version must increase from target HEAD {old}; got {new}. "
            "Update the candidate's version before retrying integration."
        )
    if bump == "none" and current != previous:
        raise ValueError("--bump none requires an unchanged package version")


def check(root, before=None, bump="required"):
    package = tomllib.loads((root / "Cargo.toml").read_text())["package"]
    if before is not None and before["name"] != package["name"]:
        raise ValueError("integration target package name differs from the candidate")
    lock = tomllib.loads((root / "Cargo.lock").read_text())
    versions = [entry["version"] for entry in lock["package"]
                if entry["name"] == package["name"] and "source" not in entry]
    if len(versions) != 1:
        raise ValueError("expected exactly one root-package entry in Cargo.lock")
    validate(before["version"] if before else None, package["version"], versions[0], bump)
    return package["version"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path.cwd())
    args = parser.parse_args()
    try:
        version = check(args.root)
        print(f"Version consistency passed: {version}")
    except (ValueError, KeyError, TypeError, OSError) as error:
        print(f"Version check failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
