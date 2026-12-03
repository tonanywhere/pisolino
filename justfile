# List recipes with `just`.
default:
    @just --list

# Build the release binary in target/ (for PISOLINO_BIN testing).
build:
    cargo build --release
    test -x target/release/pisolino

# Install the release binary to ~/.cargo/bin, outside target/.
install:
    cargo install --path . --locked --force

# Print the package version from Cargo.toml.
version:
    @sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1

# Verify this checkout, or an isolated merge of BRANCH into HEAD (`none` skips the version bump).
verify branch="" bump="required":
    #!/usr/bin/env bash
    set -euo pipefail

    usage="usage: just verify [BRANCH [required|none]]"
    if [[ -z "{{branch}}" ]]; then
        if [[ "{{bump}}" != "required" ]]; then
            echo "$usage" >&2
            exit 2
        fi
        exec sh scripts/verify.sh
    fi
    case "{{bump}}" in
        required|none) ;;
        *) echo "$usage" >&2; exit 2 ;;
    esac
    exec sh scripts/verify.sh --merge "{{branch}}" --bump "{{bump}}"

# Bump the patch version on the candidate branch and commit it.
bump-patch:
    @just bump patch

# Bump the minor version on the candidate branch and commit it.
bump-minor:
    @just bump minor

# Bump Cargo.toml, Cargo.lock, and herdr-plugin.toml, regenerate CHANGELOG.md, and commit them on the candidate branch.
bump level:
    #!/usr/bin/env bash
    set -euo pipefail

    case "{{level}}" in
        patch|minor) ;;
        *) echo "usage: just bump patch|minor (ask the maintainer about breaking changes)" >&2; exit 2 ;;
    esac
    if [[ "$(git rev-parse --abbrev-ref HEAD)" == "main" ]]; then
        echo "bump the candidate branch, not main; the integrator verifies it with 'just verify BRANCH'" >&2
        exit 1
    fi
    if [[ -n "$(git status --porcelain)" ]]; then
        echo "working tree is not clean; commit or stash first" >&2
        exit 1
    fi

    current=$(just version)
    IFS=. read -r major minor patch <<<"$current"
    if ! [[ "$major" =~ ^[0-9]+$ && "$minor" =~ ^[0-9]+$ && "$patch" =~ ^[0-9]+$ ]]; then
        echo "unsupported version: $current (expected MAJOR.MINOR.PATCH)" >&2
        exit 1
    fi
    case "{{level}}" in
        minor) next="$major.$((minor + 1)).0" ;;
        patch) next="$major.$minor.$((patch + 1))" ;;
    esac

    command -v git-cliff >/dev/null || { echo "git-cliff is required: cargo install git-cliff" >&2; exit 1; }

    sed -i "0,/^version = \"$current\"/s//version = \"$next\"/" Cargo.toml
    sed -i "0,/^version = \"$current\"/s//version = \"$next\"/" herdr-plugin.toml
    cargo update --workspace --offline --quiet
    git cliff --tag "v$next" -o CHANGELOG.md
    git add Cargo.toml Cargo.lock herdr-plugin.toml CHANGELOG.md
    git commit -m "chore(release): bump version to $next"

# Tag the version on main and push the tag; the release workflow publishes it.
tag:
    #!/usr/bin/env bash
    set -euo pipefail

    if [[ "$(git rev-parse --abbrev-ref HEAD)" != "main" ]]; then
        echo "releases are tagged on main only" >&2
        exit 1
    fi
    if [[ -n "$(git status --porcelain)" ]]; then
        echo "working tree is not clean; commit or stash first" >&2
        exit 1
    fi
    git fetch --quiet origin main --tags
    if [[ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]]; then
        echo "main is not in sync with origin/main; push or pull first" >&2
        exit 1
    fi

    tag="v$(just version)"
    if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
        echo "tag $tag already exists; bump the version first" >&2
        exit 1
    fi

    git tag -a "$tag" -m "Release ${tag#v}"
    git push origin "$tag"
    echo "Pushed $tag. The release workflow publishes it: https://github.com/tonanywhere/pisolino/actions/workflows/release.yml"
