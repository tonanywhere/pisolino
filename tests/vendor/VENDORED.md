# Vendored test-only Python packages

pisolino itself is dual licensed under MIT or Apache-2.0 (root `LICENSE-MIT`
and `LICENSE-APACHE`). These packages are test-only:
no release binary links or ships them. Only `tests/pty_harness.py` imports
them. pyte is LGPL-3.0 and wcwidth is MIT; each package directory keeps its
upstream `LICENSE`.

The gate (`sh scripts/verify.sh`) runs Python 3.11+ with the standard library
only. No pip, no PyPI. `tests/pty_harness.py` prepends this directory to
`sys.path`. Policy: [docs/testing.md](../../docs/testing.md).

`sys.path.insert(0, …/vendor)` must stay an insert at index 0 so a
system-installed pyte cannot shadow the vendored copy.

## pyte

- Version: 0.8.2 (`pyte/VERSION`)
- Source: https://pypi.org/project/pyte/0.8.2/ (`pyte-0.8.2.tar.gz`)
- License: LGPL-3.0 (`pyte/LICENSE`, copied from the sdist root)
- Vendored: 2026-10-24 (`92c0925`)
- Patched: no. Package files match the sdist `pyte/` tree byte-for-byte.

## wcwidth

pyte imports `wcwidth`; it is vendored the same way, not installed.

- Version: 0.2.13 (`wcwidth/VERSION`, also `__version__`)
- Source: https://pypi.org/project/wcwidth/0.2.13/ (`wcwidth-0.2.13.tar.gz`)
- License: MIT (`wcwidth/LICENSE`, copied from the sdist root)
- Vendored: 2026-10-24 (`92c0925`)
- Patched: no. Package files match the sdist `wcwidth/` tree byte-for-byte.

`VERSION` files in each package dir are ours (commit `b78ce55`); they are not
part of the upstream trees.

## Re-vendor

Keep LICENSE files in each package dir on every bump (pyte is LGPL-3.0).
Do not patch the trees; work around upstream limits in `tests/pty_harness.py`.

1. `python3 -m pip download --no-deps --no-binary :all: pyte==X.Y.Z wcwidth==A.B.C`
2. Extract the sdists.
3. Copy only `*.py` and `py.typed` from each sdist package dir into
   `tests/vendor/<package>/`.
4. Copy each sdist-root `LICENSE` into `tests/vendor/<package>/LICENSE`.
5. Write `tests/vendor/<package>/VERSION` (ours, not upstream).
6. Update the version, source URL, and date in this file.
7. `diff -ru <sdist>/<package> tests/vendor/<package>` — extras must be only
   `LICENSE` and `VERSION`.
