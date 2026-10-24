# Vendored test-only Python packages

The gate (`sh scripts/verify.sh`) runs Python 3.11+ with the standard library
only. No pip, no PyPI. `tests/pty_harness.py` prepends this directory to
`sys.path`. Policy: [docs/testing.md](../../docs/testing.md).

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
