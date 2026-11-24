import os
import re
import shutil
from pathlib import Path

AGENTS = ('codex', 'omp', 'claude', 'opencode', 'pi')
SHELLSAVERS = ('cmatrix',)
FIXTURE_DIR = Path(__file__).resolve().parent / 'fake-bin'
NAME = re.compile(r'(' + '|'.join(AGENTS) + r')-(.+)\Z')


class FixtureError(RuntimeError):
    pass


def discover(directory=FIXTURE_DIR):
    shapes = {agent: [] for agent in AGENTS}
    for path in sorted(Path(directory).iterdir()):
        if path.name in SHELLSAVERS:
            continue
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
    return tuple((1, int(part)) if part.isdigit() else (0, part)
                 for part in shape.split('.'))


def staged_shapes(shapes=None, source=FIXTURE_DIR):
    chosen = {}
    for agent, found in discover(source).items():
        shape = (shapes or {}).get(agent, found[-1])
        if shape not in found:
            raise FixtureError(f'{source}: no {agent}-{shape} fixture')
        chosen[agent] = shape
    return chosen


def stage(bin_dir, source=FIXTURE_DIR, shapes=None):
    chosen = staged_shapes(shapes, source)
    bin_dir = Path(bin_dir)
    bin_dir.mkdir()
    for agent, shape in chosen.items():
        shutil.copy2(Path(source) / f'{agent}-{shape}', bin_dir / agent)
    return bin_dir


def launch_env(bin_root, shapes=None):
    return {'PATH': f'{stage(bin_root, shapes=shapes)}:{os.environ["PATH"]}',
            'PYTHONPATH': str(Path(__file__).resolve().parent),
            'FIXTURE_SHAPES': ','.join(
                f'{agent}={shape}'
                for agent, shape in staged_shapes(shapes).items())}


SHAPES = discover()
