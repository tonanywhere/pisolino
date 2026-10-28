"""Fake agent fixtures: tests/fake-bin/<agent>-<shape> is the support policy."""
import os
import re
import shutil
from pathlib import Path

AGENTS = ('codex', 'omp', 'claude')
FIXTURE_DIR = Path(__file__).resolve().parent / 'fake-bin'
NAME = re.compile(r'(' + '|'.join(AGENTS) + r')-(.+)\Z')


class FixtureError(RuntimeError):
    pass


def discover(directory=FIXTURE_DIR):
    """Return each agent's present shapes, lowest first. Raises FixtureError."""
    shapes = {agent: [] for agent in AGENTS}
    for path in sorted(Path(directory).iterdir()):
        match = NAME.fullmatch(path.name)
        if match is None:
            raise FixtureError(
                f'{path}: fixture names must be <agent>-<shape> '
                f'with agent one of {", ".join(AGENTS)}')
        if not path.is_file():
            raise FixtureError(f'{path}: fixture is not a file')
        shapes[match.group(1)].append(match.group(2))
    for agent, found in shapes.items():
        if not found:
            raise FixtureError(f'{directory}: no {agent}-<shape> fixture')
    return {agent: sorted(found, key=shape_key) for agent, found in shapes.items()}


def shape_key(shape):
    # Numeric release segments order numerically; labels sort after digits.
    return tuple((0, int(part)) if part.isdigit() else (1, part)
                 for part in shape.split('.'))


def stage(bin_dir, source=FIXTURE_DIR):
    """Copy each agent's latest fixture into bin_dir under its bare name."""
    bin_dir = Path(bin_dir)
    bin_dir.mkdir()
    for agent, found in discover(source).items():
        shutil.copy2(Path(source) / f'{agent}-{found[-1]}', bin_dir / agent)
    return bin_dir


def launch_env(bin_root):
    """Environment that launches the staged bare-name fixtures."""
    # Staged copies still import the shared tests/ws.py helper.
    return {'PATH': f'{stage(bin_root)}:{os.environ["PATH"]}',
            'PYTHONPATH': str(Path(__file__).resolve().parent)}


# A malformed, missing, or non-file entry is a suite error before any test runs.
SHAPES = discover()
