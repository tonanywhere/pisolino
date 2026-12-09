from contextlib import contextmanager
import fcntl
import difflib
import json
import os
from pathlib import Path
import pty
import re
import select
import shlex
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent / 'vendor'))
import pyte

import fixtures
import ws

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / 'target/release/pisolino'
SETSID = shutil.which('setsid')
_BINARY_CHECKED = False


def require_fresh_binary():
    global _BINARY_CHECKED
    if _BINARY_CHECKED:
        return
    if not BINARY.is_file():
        raise RuntimeError(f'{BINARY} is missing; run cargo build --release')
    sources = [ROOT / 'Cargo.toml', ROOT / 'Cargo.lock']
    sources += [
        path for path in (ROOT / 'src').rglob('*')
        if path.is_file() and not path.name.endswith('_tests.rs')
    ]
    for shell in ('bash', 'zsh'):
        sources += [
            path for path in (ROOT / 'shells' / shell).rglob('*')
            if path.is_file()
        ]
    build_script = ROOT / 'build.rs'
    if build_script.is_file():
        sources.append(build_script)
    newest = max(path.stat().st_mtime for path in sources if path.is_file())
    if BINARY.stat().st_mtime < newest:
        raise RuntimeError(f'{BINARY} is older than the sources; run cargo build --release')
    _BINARY_CHECKED = True


def shellsaver_root():
    configured = os.environ.get('PISOLINO_SHELLSAVER_ROOT') or os.environ.get('ZSH')
    candidates = ([Path(configured).expanduser()] if configured else
                  [ROOT.parent / 'ohmyzsh', Path.home() / '.oh-my-zsh'])
    for root in candidates:
        if (root / 'tools/shellsaver.zsh').is_file():
            return root
    searched = ', '.join(str(root) for root in candidates)
    raise FileNotFoundError(
        f'Shellsaver not found in: {searched}. Set PISOLINO_SHELLSAVER_ROOT '
        'to an Oh My Zsh directory containing tools/shellsaver.zsh.')


class Daemon:
    def __init__(self, root):
        self.path = root / 'app-server-control/app-server-control.sock'
        self.path.parent.mkdir()
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind(str(self.path))
        self.listener.listen()
        self.closed = False
        self.selected_permissions = []
        self.config_directories = []
        self.methods = []
        self.thread_ids = []
        self.runtime_environments = None
        self.cwd = str(ROOT)
        self.saved = True
        self.config_delay = 0
        self.config = {}
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        while not self.closed:
            try:
                stream, _ = self.listener.accept()
            except OSError:
                break
            threading.Thread(target=self.serve, args=(stream,), daemon=True).start()

    def serve(self, stream):
        lock = threading.Lock()
        def send(message, opcode=1):
            with lock:
                ws.send(stream, message, opcode=opcode)
        try:
            ws.accept(stream)
            while True:
                opcode, payload = ws.receive(stream)
                if opcode == 8:
                    send(b'', 8)
                    return
                if opcode == 9:
                    send(payload, 10)
                    continue
                message = json.loads(payload)
                method = message.get('method')
                self.methods.append(method)
                if method in ('thread/start', 'thread/resume'):
                    self.thread_ids.append(message['params'].get('threadId'))
                if method == 'initialize':
                    send({'id': message['id'], 'result': {}})
                elif method == 'config/read':
                    self.config_directories.append(message['params']['cwd'])
                    time.sleep(self.config_delay)
                    send({'id': message['id'], 'result': {'config': self.config}})
                elif method in ('thread/start', 'thread/resume'):
                    self.selected_permissions.append((message['params'].get('permissions'), message['params'].get('sandbox')))
                    target = message['params'].get('threadId', 'fixture-session')
                    thread = {'id': target, 'status': {'type': 'idle'}}
                    if self.saved:
                        thread.update(path=str(ROOT / 'Cargo.toml'), turns=[1])
                    result = {'cwd': self.cwd, 'thread': thread}
                    if self.runtime_environments is not None:
                        result['thread']['environments'] = self.runtime_environments
                    send({'id': message['id'], 'result': result})
                elif method == 'thread/list':
                    send({'id': message['id'], 'result': {'data': [], 'nextCursor': None}})
                elif method == 'turn/start':
                    target = message['params']['threadId']
                    send({'id': message['id'], 'result': {}})
                    send({'method': 'thread/status/changed', 'params': {'threadId': target, 'status': {'type': 'active', 'activeFlags': []}}})
                    def complete():
                        time.sleep(1.4)
                        try:
                            send({'method': 'thread/status/changed', 'params': {'threadId': target, 'status': {'type': 'idle'}}})
                        except OSError:
                            pass
                    threading.Thread(target=complete, daemon=True).start()
        except (EOFError, OSError):
            pass
        finally:
            stream.close()

    def close(self):
        self.closed = True
        self.listener.close()


class TerminalSession:
    def __init__(self, env, minutes='.01', extra=(), agent_args=(), agent='codex',
                 stderr=None, command=None, shellsaver='static'):
        self.agent = agent
        self.shapes = dict(
            entry.split('=', 1) for entry in env.get('FIXTURE_SHAPES', '').split(',')
            if entry)
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ,
                    struct.pack('HHHH', SCREEN_ROWS, SCREEN_COLUMNS, 0, 0))
        self.saved = termios.tcgetattr(slave)
        self.slave = slave
        require_fresh_binary()
        if SETSID is None:
            raise RuntimeError('setsid (util-linux) is required for PTY tests')
        argv = command if command is not None else [
            '--minutes', minutes,
            *(['--shellsaver', shellsaver] if shellsaver else []),
            *extra, '--', agent, *agent_args]
        self.process = subprocess.Popen([SETSID, '--ctty', str(BINARY), *argv],
                                        stdin=slave, stdout=slave,
                                        stderr=slave if stderr is None else stderr,
                                        env=env)
        self.output = bytearray()
        self.offset = 0

    def read(self, duration=.05):
        if not select.select([self.master], [], [], duration)[0]:
            return False
        try:
            data = os.read(self.master, 65536)
        except OSError:
            return False
        self.output.extend(data)
        return bool(data)

    def wait(self, marker, seconds=8):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.read()
            match = self.output.find(marker, self.offset)
            if match != -1:
                self.offset = match + len(marker)
                return
            if self.process.poll() is not None:
                while self.read(0):
                    pass
                match = self.output.find(marker, self.offset)
                if match != -1:
                    self.offset = match + len(marker)
                    return
                break
        raise AssertionError(f'missing {marker!r}; exit={self.process.poll()}, output={bytes(self.output[-2000:])!r}')

    def send(self, data):
        os.write(self.master, data)

    def finish(self):
        deadline = time.monotonic() + 8
        while self.process.poll() is None and time.monotonic() < deadline:
            self.read()
        self.process.wait(timeout=8)
        while self.read(0):
            pass
        assert self.process.returncode == 0, bytes(self.output[-2000:])
        assert termios.tcgetattr(self.slave) == self.saved

    def close(self):
        if self.process.poll() is None:
            self.process.send_signal(signal.SIGTERM)
            try:
                self.process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                try:
                    os.killpg(self.process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                self.process.wait(timeout=8)
        os.close(self.master)
        os.close(self.slave)
        if self.process.stderr is not None:
            self.process.stderr.close()


class PreviewSession(TerminalSession):
    def __init__(self, env, args, stderr=None):
        super().__init__(env, command=('shellsaver', *args), stderr=stderr)


def cpu_ticks(process):
    stat = Path(f'/proc/{process.pid}/stat').read_text()
    fields = stat.rsplit(')', 1)[1].split()
    return int(fields[11]) + int(fields[12])


SCREEN_COLUMNS, SCREEN_ROWS = 120, 40
TRACKED_MODES = frozenset({1049, 1000, 1002, 1003, 1006, 2004})
MODE_SEQUENCE = re.compile(rb'\x1b\[\?([0-9;]+)([hl])')
CURSOR_POSITION = re.compile(rb'\x1b\[(\d+);(\d+)H')
TMP_PATH = re.compile(re.escape(tempfile.gettempdir()) + r'[/\\]pisolino-test-[^\s\x1b]*')
FIXTURE_SESSION = re.compile(r'fixture-session|fixture-second|fake-omp-session|fake-claude-session|fake-pi-session|fake-pi-new-session|ses_fakeopencode|fake-opencode-session')
CLAUDE_SOCKET_PREFIX = 'pisolino-claude-'


def claude_socket_dirs(root):
    return set(Path(root).glob(CLAUDE_SOCKET_PREFIX + '*'))


def tree_snapshot(root):
    root = Path(root)
    return {
        str(path.relative_to(root)): path.read_bytes() if path.is_file() else None
        for path in sorted(root.rglob('*'))
    }

GOLDEN_DIR = Path(__file__).resolve().parent / 'golden'
UPDATE_GOLDEN = os.environ.get('UPDATE_GOLDEN') == '1'


def mode_flags(data):
    active = set()
    for match in MODE_SEQUENCE.finditer(data):
        modes = {int(mode) for mode in match.group(1).split(b';')}
        modes &= TRACKED_MODES
        if match.group(2) == b'h':
            active |= modes
        else:
            active -= modes
    return active


def cursor_positions(data):
    return [(int(row), int(column))
            for row, column in CURSOR_POSITION.findall(data)]


def render_screen(data):
    screen = pyte.Screen(SCREEN_COLUMNS, SCREEN_ROWS)
    pyte.Stream(screen).feed(data.decode('utf-8', errors='replace'))
    return {'screen': '\n'.join(screen.display),
            'cursor': (screen.cursor.x, screen.cursor.y),
            'modes': sorted(mode_flags(data))}


def normalize(snapshot):
    screen = FIXTURE_SESSION.sub('<SESSION>', snapshot['screen'])
    screen = TMP_PATH.sub('<TMP>', screen)
    lines = [line.rstrip() for line in screen.split('\n')]
    while lines and not lines[-1]:
        lines.pop()
    return {**snapshot, 'screen': '\n'.join(lines)}


CHECKOUT_PATH = str(ROOT).encode()
TMP_PATH_BYTES = re.compile(TMP_PATH.pattern.encode())
SESSION_BYTES = re.compile(FIXTURE_SESSION.pattern.encode())


def normalize_bytes(data):
    data = data.replace(CHECKOUT_PATH, b'<ROOT>')
    data = TMP_PATH_BYTES.sub(b'<TMP>', data)
    return SESSION_BYTES.sub(b'<SESSION>', data)


class SnapshotHelperTests(unittest.TestCase):
    def test_mode_flags_later_state_wins_across_reads(self):
        data = (b'\x1b[?1049h\x1b[?1000h\x1b[?1002;1006h'
                b'plain output\r\n'
                b'\x1b[?1000l\x1b[?2004h')
        self.assertEqual(mode_flags(data), {1049, 1002, 1006, 2004})
        self.assertEqual(mode_flags(data + b'\x1b[?1049l\x1b[?2004l'), {1002, 1006})
        reads = bytearray()
        for chunk in (b'\x1b[?10', b'49h', b'noise\x1b[?1000', b'h'):
            reads += chunk
        self.assertEqual(mode_flags(reads), {1049, 1000})

    def test_normalize_replaces_fixture_identifiers_and_tmp_path(self):
        snapshot = {
            'screen': f'READY fixture-session\r\n{tempfile.gettempdir()}/pisolino-test-ab12/file\nx',
            'cursor': (3, 2),
            'modes': [1000],
        }
        normalized = normalize(snapshot)
        self.assertIn('<SESSION>', normalized['screen'])
        self.assertIn('<TMP>', normalized['screen'])
        self.assertNotIn('fixture-session', normalized['screen'])
        self.assertNotIn('pisolino-test-', normalized['screen'])
        self.assertEqual(normalized['cursor'], (3, 2))
        self.assertEqual(normalized['modes'], [1000])

    def test_normalize_replaces_omp_session(self):
        normalized = normalize({
            'screen': 'OMP_READY fake-omp-session', 'cursor': (0, 0), 'modes': [],
        })
        self.assertIn('<SESSION>', normalized['screen'])
        self.assertNotIn('fake-omp-session', normalized['screen'])

    def test_normalize_replaces_pi_session(self):
        normalized = normalize({
            'screen': 'PI_READY fake-pi-session fake-pi-new-session',
            'cursor': (0, 0),
            'modes': [],
        })
        self.assertEqual(normalized['screen'], 'PI_READY <SESSION> <SESSION>')

    def test_normalize_strips_trailing_blank_lines(self):
        normalized = normalize({'screen': 'line one\n\n\n', 'cursor': (0, 0), 'modes': []})
        self.assertEqual(normalized['screen'], 'line one')

    def test_normalize_bytes_replaces_checkout_and_tmp_paths(self):
        data = f'{ROOT}/x {tempfile.gettempdir()}/pisolino-test-abc file'.encode()
        normalized = normalize_bytes(data)
        self.assertNotIn(str(ROOT).encode(), normalized)
        self.assertIn(b'<ROOT>/x', normalized)
        self.assertIn(b'<TMP>', normalized)
        self.assertIn(b'file', normalized)

    @contextmanager
    def golden_dir(self):
        with tempfile.TemporaryDirectory() as directory:
            yield Path(directory)

    def test_assert_screen_fails_with_diff_on_visual_regression(self):
        class Session:
            agent = 'codex'
            shapes = {'codex': '0.162.1'}
            output = bytearray(b'READY fixture-session\r\n')
        case = LifecycleTests('test_missing_shellsaver_falls_back_to_idle_screen')
        with self.golden_dir() as directory:
            (directory / 'scenario.txt').write_text(
                '# scenario: scenario\n'
                '# agent: codex\n'
                '# fixture shapes: 0.162.1\n'
                '# grid: 120x40 TERM=xterm-256color\n'
                'pisolino: Shellsaver unavailable; using static idle screen\n'
                'cursor=(0, 1)\n'
                'modes=[]\n')
            with self.assertRaises(AssertionError) as caught:
                case.assert_screen(Session(), 'scenario', golden_dir=directory,
                                   update_golden=False)
        message = str(caught.exception)
        self.assertIn('Shellsaver unavailable', message)
        self.assertIn('+READY <SESSION>', message)

    def assert_screen_case(self):
        class Session:
            agent = 'codex'
            shapes = {'codex': '0.162.1'}
            output = bytearray(b'READY fixture-session\r\n')
        return LifecycleTests('test_missing_shellsaver_falls_back_to_idle_screen'), Session()

    def test_assert_screen_fails_on_stale_fixture_shapes(self):
        case, session = self.assert_screen_case()
        header = ('# scenario: scenario\n'
                  '# agent: codex\n'
                  '# fixture shapes: 0.0.0\n'
                  '# grid: 120x40 TERM=xterm-256color\n')
        with self.golden_dir() as directory:
            (directory / 'scenario.txt').write_text(
                header + 'READY <SESSION>\ncursor=(0, 1)\nmodes=[]\n'
            )
            with self.assertRaises(AssertionError):
                case.assert_screen(session, 'scenario', golden_dir=directory,
                                   update_golden=False)

    def test_update_golden_writes_whole_file(self):
        case, session = self.assert_screen_case()
        with self.golden_dir() as directory:
            case.assert_screen(session, 'scenario', golden_dir=directory,
                               update_golden=True)
            written = (directory / 'scenario.txt').read_text()
        self.assertTrue(written.startswith('# scenario: scenario\n'))
        self.assertIn('# fixture shapes: 0.162.1\n', written)
        self.assertIn('READY <SESSION>\n', written)
        self.assertTrue(written.endswith('modes=[]\n'))

    def test_render_screen_returns_plain_text(self):
        rendered = render_screen(b'\x1b[32mREADY fixture-session\x1b[0m\r\n')
        self.assertIn('READY fixture-session', rendered['screen'])
        self.assertNotIn('\x1b', rendered['screen'])
        self.assertEqual(rendered['cursor'], (0, 1))
        self.assertEqual(rendered['modes'], [])

    def test_every_golden_file_maps_to_a_lifecycle_test(self):
        methods = {name for name in dir(LifecycleTests) if name.startswith('test_')}
        orphans = sorted(path.stem for path in GOLDEN_DIR.glob('*.txt')
                         if path.stem not in methods)
        self.assertEqual(orphans, [])


class FixtureTests(unittest.TestCase):
    def fixture_dir(self, names):
        directory = Path(tempfile.mkdtemp(prefix='pisolino-fixtures-'))
        self.addCleanup(shutil.rmtree, directory)
        for name in names:
            (directory / name).write_text(name)
        return directory

    def test_discover_orders_shapes_numerically(self):
        directory = self.fixture_dir(['codex-0.9.0', 'codex-0.10.0', 'omp-snapshot-v1',
                                     'omp-18.14.0', 'claude-2.1.311', 'opencode-1.19.6', 'pi-1.5.2'])
        self.assertEqual(fixtures.discover(directory),
                         {'codex': ['0.9.0', '0.10.0'], 'omp': ['snapshot-v1', '18.14.0'],
                          'claude': ['2.1.311'], 'opencode': ['1.19.6'], 'pi': ['1.5.2']})

    def test_discover_rejects_bare_names_and_missing_agents(self):
        bare = self.fixture_dir(['codex', 'omp-snapshot-v1'])
        with self.assertRaisesRegex(fixtures.FixtureError, '<agent>-<shape>'):
            fixtures.discover(bare)
        missing = self.fixture_dir(['codex-0.162.1'])
        with self.assertRaisesRegex(fixtures.FixtureError, 'omp'):
            fixtures.discover(missing)

    def test_discover_rejects_a_directory_named_like_a_fixture(self):
        directory = self.fixture_dir(['omp-snapshot-v1'])
        (directory / 'codex-0.162.1').mkdir()
        with self.assertRaisesRegex(fixtures.FixtureError, 'not a file'):
            fixtures.discover(directory)

    def test_stage_copies_each_latest_fixture_under_its_bare_name(self):
        source = self.fixture_dir(['codex-0.9.0', 'codex-0.10.0', 'omp-snapshot-v1',
                                  'claude-2.1.311', 'opencode-1.19.6', 'pi-1.5.2'])
        for name in ('codex-0.9.0', 'codex-0.10.0', 'omp-snapshot-v1', 'claude-2.1.311',
                     'opencode-1.19.6', 'pi-1.5.2'):
            (source / name).chmod(0o755)
        with tempfile.TemporaryDirectory() as directory:
            bin_dir = fixtures.stage(Path(directory) / 'bin', source=source)
            for agent, shape in (('codex', '0.10.0'), ('omp', 'snapshot-v1'),
                                 ('claude', '2.1.311'), ('opencode', '1.19.6'),
                                 ('pi', '1.5.2')):
                staged = bin_dir / agent
                self.assertEqual(staged.read_bytes(), (source / f'{agent}-{shape}').read_bytes())
                self.assertNotEqual(staged.stat().st_mode & 0o111, 0)

    def test_stage_honors_a_requested_older_shape(self):
        source = self.fixture_dir(['codex-0.9.0', 'codex-0.10.0', 'omp-snapshot-v1',
                                  'claude-2.1.311', 'opencode-1.19.6', 'pi-1.5.2'])
        with tempfile.TemporaryDirectory() as directory:
            bin_dir = fixtures.stage(Path(directory) / 'older', source=source,
                                     shapes={'codex': '0.9.0'})
            self.assertEqual((bin_dir / 'codex').read_bytes(),
                             (source / 'codex-0.9.0').read_bytes())
            with self.assertRaisesRegex(fixtures.FixtureError, 'codex-9.9.9'):
                fixtures.stage(Path(directory) / 'missing', source=source,
                               shapes={'codex': '9.9.9'})

    def test_lifecycle_path_stages_fixture_copies(self):
        case = LifecycleTests('test_missing_shellsaver_falls_back_to_idle_screen')
        case.setUp()
        try:
            bin_dir = Path(case.env['PATH'].split(':')[0])
            self.assertNotEqual(bin_dir, ROOT / 'tests/fake-bin')
            for agent, found in fixtures.SHAPES.items():
                staged = bin_dir / agent
                self.assertEqual(
                    staged.read_bytes(),
                    (fixtures.FIXTURE_DIR / f'{agent}-{found[-1]}').read_bytes())
        finally:
            case.tearDown()


class ClaudeReporterTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        require_fresh_binary()

    def base_env(self):
        return {key: value for key, value in os.environ.items()
                if key not in ('PISOLINO_CLAUDE_SOCKET', 'PISOLINO_CLAUDE_AUTH')}

    def report(self, env, stdin=b''):
        return subprocess.run([str(BINARY), '__claude-hook'], input=stdin,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              env=env, timeout=8)

    def assert_inert(self, result):
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout, b'')
        self.assertEqual(result.stderr, b'')

    def test_missing_environment_is_silent(self):
        payload = json.dumps({'session_id': 's', 'hook_event_name': 'Stop'}).encode()
        self.assert_inert(self.report(self.base_env(), payload))

    def test_oversized_payload_reaches_the_socket(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'hook.sock'
            receiver = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
            receiver.bind(str(path))
            receiver.settimeout(3)
            env = self.base_env() | {
                'PISOLINO_CLAUDE_SOCKET': str(path),
                'PISOLINO_CLAUDE_AUTH': 'secret',
            }
            payload = json.dumps({
                'session_id': 's',
                'hook_event_name': 'Stop',
                'prompt': 'x' * (2 << 20),
            }).encode()
            try:
                self.assert_inert(self.report(env, payload))
                reduced = receiver.recv(65536)
            finally:
                receiver.close()
            self.assertIn(b'"event":"Stop"', reduced)
            self.assertIn(b'"auth":"secret"', reduced)

    def test_garbage_oversized_and_dead_socket_input_is_silent(self):
        with tempfile.TemporaryDirectory() as directory:
            env = self.base_env() | {
                'PISOLINO_CLAUDE_SOCKET': str(Path(directory) / 'missing.sock'),
                'PISOLINO_CLAUDE_AUTH': 'secret',
            }
            self.assert_inert(self.report(env, b''))
            self.assert_inert(self.report(env, b'\x00not json\xff'))
            self.assert_inert(self.report(env, json.dumps({
                'session_id': 's', 'hook_event_name': 'Stop'}).encode()))
            oversized = json.dumps({
                'session_id': 's', 'hook_event_name': 'Stop',
                'prompt': 'x' * (2 << 20)}).encode()
            self.assert_inert(self.report(env, oversized))


SAVER_GONE_SECONDS = 3


@unittest.skipUnless(sys.platform.startswith('linux'), 'requires Linux /proc')
class LifecycleTests(unittest.TestCase):
    def setUp(self):
        require_fresh_binary()
        self.directory = tempfile.TemporaryDirectory(prefix='pisolino-test-')
        root = Path(self.directory.name)
        home = root / 'home'
        home.mkdir()
        self.daemon = Daemon(root)
        (root / 'claude').mkdir()
        self.env = {**os.environ, 'CODEX_HOME': str(root), 'HOME': str(home),
                    'TERM': 'xterm-256color',
                    'FAKE_CLAUDE_DIR': str(root / 'claude'),
                    'TMPDIR': str(root),
                    **fixtures.launch_env(root / 'fixtures')}
        settings = {'PISOLINO_DEBUG', 'PISOLINO_MINUTES', 'PISOLINO_SHELLSAVER',
                    'PISOLINO_SHELLSAVER_ROOT', 'OPENCODE_TUI_CONFIG', 'OPENCODE_PURE',
                    'OPENCODE_CLI_CONFIG_CONTENT', 'OPENCODE_CONFIG_DIR'}
        for key in [key for key in self.env
                    if (key.startswith(('FAKE_CLAUDE_', 'FAKE_CODEX_', 'FAKE_OMP_', 'FAKE_OPENCODE_'))
                        and key != 'FAKE_CLAUDE_DIR')
                    or key in settings]:
            self.env.pop(key)
        self.env['XDG_CONFIG_HOME'] = str(root / 'xdg')
        self.sessions = []

    def session(self, **kwargs):
        session = TerminalSession(self.env, **kwargs)
        self.sessions.append(session)
        session.wait(b'READY fixture-session')
        return session

    def pin_opencode(self, shape):
        self.env.update(fixtures.launch_env(
            Path(self.directory.name) / f'fixtures-opencode-{shape}',
            shapes={'opencode': shape}))

    def cmatrix_saver(self, mode):
        directory = Path(self.directory.name) / f'cmatrix-{mode}'
        directory.mkdir()
        (directory / 'cmatrix').symlink_to(ROOT / 'tests' / 'fake-bin' / 'cmatrix')
        self.env['PATH'] = f'{directory}:{self.env["PATH"]}'
        self.env['FAKE_CMATRIX_MODE'] = mode

    def write_config(self, text):
        path = Path(self.env['HOME']) / '.config/pisolino/config.toml'
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        return path

    def preview(self, *args):
        session = PreviewSession(self.env, args)
        self.sessions.append(session)
        return session

    def run_with_tty_stdin(self, argv, env):
        master, slave = pty.openpty()
        try:
            return subprocess.run(
                argv, stdin=slave, stdout=subprocess.PIPE,
                stderr=subprocess.PIPE, env=env, timeout=8)
        finally:
            os.close(master)
            os.close(slave)

    def assert_saver_reset(self, session):
        start = session.output.rfind(b'\x1b[?1049h')
        self.assertNotEqual(start, -1)
        self.assertIn(b'\x1b[?1049l', session.output[start:])

    def path_without_cmatrix(self):
        directory = Path(self.directory.name) / 'without-cmatrix'
        directory.mkdir()
        staged = Path(self.env['PATH'].split(':')[0])
        (directory / 'codex').symlink_to(staged / 'codex')
        (directory / 'python3').symlink_to(shutil.which('python3'))
        self.env['PATH'] = str(directory)
        return directory

    def tearDown(self):
        for session in self.sessions:
            session.close()
        self.daemon.close()
        self.directory.cleanup()

    def assert_screen(self, session, label, golden_dir=None, update_golden=None):
        snapshot = normalize(render_screen(normalize_bytes(bytes(session.output))))
        actual = '\n'.join([
            f'# scenario: {label}',
            f'# agent: {session.agent}',
            f"# fixture shapes: {session.shapes.get(session.agent, '')}",
            f'# grid: {SCREEN_COLUMNS}x{SCREEN_ROWS} TERM=xterm-256color',
            snapshot['screen'],
            f"cursor=({snapshot['cursor'][0]}, {snapshot['cursor'][1]})",
            f"modes={snapshot['modes']}",
        ]) + '\n'
        path = (golden_dir or GOLDEN_DIR) / f'{label}.txt'
        if UPDATE_GOLDEN if update_golden is None else update_golden:
            path.parent.mkdir(exist_ok=True)
            path.write_text(actual)
            return
        if not path.is_file():
            raise AssertionError(
                f'{path} is missing; run with --update-golden '
                '(or UPDATE_GOLDEN=1 for module runners) to create it')
        expected = path.read_text()
        diff = '\n'.join(difflib.unified_diff(
            expected.splitlines(), actual.splitlines(),
            f'{path} (golden)', f'{label} (actual)', lineterm='',
        ))
        self.assertFalse(diff, diff)

    def test_two_cycles_release_client_and_preserve_exact_session_id(self):
        session = self.session()
        for _ in range(2):
            session.wait(b'Codex client closed')
            self.assertEqual(Path(f'/proc/{session.process.pid}/task/{session.process.pid}/children').read_text().strip(), '')
            session.send(b'x')
            session.wait(b'READY fixture-session')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_busy_work_and_recent_input_prevent_early_hibernation(self):
        session = self.session()
        session.send(b'B')
        for _ in range(20):
            session.read(.05)
        self.assertNotIn(b'Codex client closed', session.output)
        session.wait(b'Codex client closed')

    def test_terminal_query_during_shutdown_still_hibernates(self):
        session = self.session(minutes='.01')
        session.wait(b'\x1b[c')
        session.send(b'\x1b[?1;2c')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_interrupt_exit_after_shutdown_request_still_hibernates(self):
        self.env['FAKE_INTERRUPT_EXIT'] = '1'
        session = self.session(minutes='.01')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_previous_codex_shape_never_asks_the_terminal(self):
        self.env.update(fixtures.launch_env(
            Path(self.directory.name) / 'fixtures-0.162.1',
            shapes={'codex': '0.162.1'}))
        session = self.session(minutes='.01')
        session.wait(b'Codex client closed')
        self.assertNotIn(b'\x1b[c', session.output)
        session.send(b'\x03')
        session.finish()

    def test_selection_change_resumes_new_target(self):
        session = self.session()
        session.send(b'N')
        session.wait(b'CHANGED fixture-second')
        session.wait(b'Codex client closed')
        session.send(b'x')
        session.wait(b'READY fixture-second')

    def test_concurrent_resume_picker_connection_preserves_target(self):
        session = self.session()
        session.send(b'C')
        session.wait(b'CONCURRENT_PICKER_READY')
        self.assertIn('thread/list', self.daemon.methods)
        before = len(self.daemon.thread_ids)
        session.wait(b'Codex client closed')
        session.send(b'x')
        session.wait(b'READY fixture-concurrent')
        self.assertEqual(len(self.daemon.thread_ids), before + 1)
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_profile_launch_hibernates_and_wakes_through_its_owned_server(self):
        root = Path(self.directory.name)
        (root / 'deepseek.config.toml').write_text(
            'model_provider = "deepseek"\nmodel = "deepseek-flash"\n')
        staged = Path(shutil.which('codex', path=self.env['PATH']))
        dispatch = root / 'dispatch'
        dispatch.mkdir()
        shim = dispatch / 'codex'
        shim.write_text(
            '#!/bin/sh\n'
            'if [ "$1" = "app-server" ]; then exec '
            + shlex.quote(str(ROOT / 'tests/fake-app-server/codex')) + ' "$@"; fi\n'
            + 'exec ' + shlex.quote(str(staged)) + ' "$@"\n')
        shim.chmod(0o755)
        spawns = root / 'app-server-spawns.log'
        self.env['PATH'] = f'{dispatch}:{self.env["PATH"]}'
        self.env['FAKE_APP_SERVER_SPAWNS'] = str(spawns)
        session = self.session(agent_args=('-p', 'deepseek'))
        session.wait(b'Codex client closed')
        session.send(b'x')
        session.wait(b'READY fixture-session')
        session.send(b'x')
        session.wait(b'Codex client closed')
        self.assertEqual(len(spawns.read_text().split()), 1)
        self.assertNotIn('initialize', self.daemon.methods)
        session.send(b'\x03')
        session.finish()

    def test_zero_idle_timer_and_large_output_then_explicit_exit(self):
        session = self.session(minutes='0')
        session.send(b'L')
        session.wait(b'END-LARGE')
        self.assertGreater(len(session.output), 1024 * 1024)
        self.assertNotIn(b'Codex client closed', session.output)
        session.send(b'Q')
        session.finish()

    def test_draft_does_not_prevent_hibernation_and_other_supervisor_survives(self):
        first = self.session()
        second = self.session(minutes='0')
        first.send(b'unsent draft')
        first.wait(b'ECHO:unsent draft')
        first.wait(b'Codex client closed')
        first.send(b'\x03')
        first.finish()
        second.send(b'still here')
        second.wait(b'ECHO:still here')
        second.send(b'Q')
        second.finish()

    def test_child_exit_wins_codex_disconnect_deadline(self):
        self.env['FAKE_EXIT_AFTER_DISCONNECT'] = '4.9'
        session = self.session(minutes='0')
        session.send(b'D')
        session.wait(b'DISCONNECTED')
        session.process.wait(timeout=8)
        self.assertEqual(session.process.returncode, 0)
        self.assertNotIn(b'transport disconnected and the client did not exit', session.output)
        self.assertEqual(termios.tcgetattr(session.slave), session.saved)

    def test_graceful_exit_failure_never_resumes(self):
        self.env['FAKE_IGNORE_EXIT'] = '1'
        session = self.session()
        deadline = time.monotonic() + 9
        while session.process.poll() is None and time.monotonic() < deadline:
            session.read()
        self.assertEqual(session.process.returncode, 1)
        self.assertNotIn(b'Codex client closed', session.output)
        self.assertIn(b'did not exit normally', session.output)

    def test_codex_refused_shutdown_does_not_spin(self):
        self.env['FAKE_IGNORE_EXIT'] = '1'
        session = self.session(minutes='.01')
        time.sleep(1.0)
        self.assertIsNone(session.process.poll())
        before = cpu_ticks(session.process)
        time.sleep(.5)
        self.assertLess(cpu_ticks(session.process) - before, 10)

    def test_resize_reaches_the_client_pty(self):
        session = self.session(minutes='0')
        fcntl.ioctl(session.slave, termios.TIOCSWINSZ, struct.pack('HHHH', 30, 90, 0, 0))
        session.process.send_signal(signal.SIGWINCH)
        time.sleep(.05)
        session.send(b'W')
        session.wait(b'SIZE 30 90')
        session.send(b'Q')
        session.finish()

    def test_failed_resume_reports_resume_command_without_restart(self):
        self.env['FAKE_FAIL_RESUME'] = '1'
        session = self.session()
        session.wait(b'Codex client closed')
        session.send(b'x')
        session.wait(b'Resume this session with')
        session.process.wait(timeout=8)
        while session.read():
            pass
        self.assertEqual(session.process.returncode, 1)
        self.assertIn(b'fixture-session', session.output)
        self.assertLess(
            session.output.find(b'Resume this session with'),
            session.output.find(b'pisolino: Codex client failed'))
        self.assertEqual(termios.tcgetattr(session.slave), session.saved)

    def test_codex_clean_exit_prints_one_exact_resume_hint_without_prompt(self):
        self.daemon.cwd = "/tmp/codex cwd/it's"
        session = self.session(minutes='0')
        session.send(b'Q')
        session.finish()
        output = bytes(session.output)
        reset = b'\x1b[?1049l'
        final_surface = output[output.rfind(reset) + len(reset):]
        self.assertEqual(final_surface.count(b'Resume this session with'), 1)
        self.assertIn(
            br"codex 'resume' 'fixture-session' '-C' '/tmp/codex cwd/it'\''s'",
            final_surface,
        )
        self.assert_screen(session, self._testMethodName)

    def test_codex_hibernated_ctrl_c_replaces_idle_screen_with_resume_hint(self):
        self.daemon.cwd = "/tmp/codex cwd/it's"
        session = TerminalSession(self.env, minutes='.01')
        self.sessions.append(session)
        session.wait(b'READY fixture-session')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()
        self.assertEqual(bytes(session.output).count(b'Resume this session with'), 1)
        self.assert_screen(session, self._testMethodName)

    def test_codex_without_saved_history_does_not_print_resume_hint(self):
        self.daemon.saved = False
        session = self.session(minutes='0')
        session.send(b'Q')
        session.finish()
        self.assertNotIn(b'Resume this session with', session.output)

    def test_terminal_disconnect_reaps_owned_client(self):
        session = self.session(minutes='0')
        children = Path(f'/proc/{session.process.pid}/task/{session.process.pid}/children').read_text().split()
        os.close(session.master)
        session.master = os.open(os.devnull, os.O_RDONLY)
        session.process.wait(timeout=8)
        self.assertTrue(all(not Path(f'/proc/{pid}').exists() for pid in children))

    def test_omp_orderly_socket_eof_keeps_confirmed_hint_until_child_exit(self):
        eof_release = Path(self.directory.name) / 'omp-eof-release'
        self.env['FAKE_OMP_EOF_GATE'] = str(eof_release)
        session = TerminalSession(self.env, minutes='0', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.send(b'Q')
        session.wait(b'OMP_SOCKET_CLOSED')
        self.assertIsNone(session.process.poll())
        session.read(.1)
        self.assertNotIn(b'Resume this session with', session.output)
        eof_release.touch()
        session.finish()
        self.assertIn(b'Resume this session with', session.output)

    def test_omp_clean_exit_prints_one_exact_resume_hint_without_prompt(self):
        record = Path(self.directory.name) / 'omp-argv.json'
        self.env.update({
            'FAKE_OMP_CWD': "/tmp/omp cwd/it's",
            'FAKE_OMP_RECORD_ARGS': str(record),
            'FAKE_OMP_NATIVE_FOOTER': '1',
        })
        session = TerminalSession(
            self.env,
            minutes='0',
            agent='omp',
            agent_args=('--model=@smol', 'PROMPT MUST NOT REPLAY'),
        )
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.send(b'Q')
        session.finish()
        output = bytes(session.output)
        reset = b'\x1b[?1049l'
        final_surface = output[output.rfind(reset) + len(reset):]
        self.assertEqual(final_surface.count(b'Resume this session with'), 1)
        self.assert_screen(session, self._testMethodName)
        recorded_args = json.loads(record.read_text())
        self.assertEqual(recorded_args[-2], '--extension')
        injected_extension = Path(recorded_args[-1])
        self.assertEqual(injected_extension.name, 'omp_extension.ts')
        self.assertTrue(injected_extension.parent.name.startswith('pisolino-omp-extension-'))
        self.assertEqual(
            recorded_args[:-2],
            ['--model=@smol', 'PROMPT MUST NOT REPLAY'],
        )

    def test_omp_hibernated_ctrl_c_replaces_idle_screen_with_resume_hint(self):
        self.env['FAKE_OMP_CWD'] = "/tmp/omp cwd/it's"
        session = TerminalSession(self.env, minutes='.01', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.wait(b'OMP client closed')
        session.send(b'\x03')
        session.finish()
        self.assertEqual(bytes(session.output).count(b'Resume this session with'), 1)
        self.assert_screen(session, self._testMethodName)

    def test_omp_without_saved_history_does_not_print_resume_hint(self):
        self.env['FAKE_OMP_SAVED_HISTORY'] = '0'
        session = TerminalSession(self.env, minutes='0', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.send(b'Q')
        session.finish()
        self.assertNotIn(b'Resume this session with', session.output)

    def test_omp_unconfirmed_identity_does_not_print_stale_resume_hint(self):
        self.env['FAKE_OMP_SWITCH_IDENTITY'] = '1'
        session = TerminalSession(self.env, minutes='0', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.send(b'Q')
        session.finish()
        self.assertNotIn(b'Resume this session with', session.output)

    def test_opencode_clean_exit_prints_one_exact_resume_hint_without_prompt(self):
        self.pin_opencode('1.19.6')
        record = Path(self.directory.name) / 'opencode-argv.json'
        self.env.update({
            'FAKE_OPENCODE_CWD': "/tmp/opencode cwd/it's",
            'FAKE_OPENCODE_RECORD_ARGS': str(record),
        })
        session = TerminalSession(
            self.env,
            minutes='0',
            agent='opencode',
            agent_args=('--prompt', 'secret prompt'),
        )
        self.sessions.append(session)
        session.wait(b'OPENCODE_READY fake-opencode-session')
        session.send(b'Q')
        session.finish()
        output = bytes(session.output)
        self.assertEqual(output.count(b'Resume this session with'), 1)
        self.assertIn(
            b"opencode '/tmp/opencode cwd/it'\\''s' '--session' 'ses_fakeopencode'",
            output)
        self.assertNotIn(b'secret prompt', output[output.find(b'Resume this session with'):])
        self.assertEqual(
            [json.loads(line) for line in record.read_text().splitlines() if line],
            [['--prompt', 'secret prompt']],
        )
        self.assert_screen(session, self._testMethodName)

    def test_opencode_hibernated_ctrl_c_replaces_idle_screen_with_resume_hint(self):
        self.pin_opencode('1.19.6')
        self.env['FAKE_OPENCODE_CWD'] = "/tmp/opencode cwd/it's"
        session = TerminalSession(self.env, minutes='.01', agent='opencode')
        self.sessions.append(session)
        session.wait(b'OPENCODE_READY fake-opencode-session')
        session.wait(b'opencode client closed')
        session.send(b'\x03')
        session.finish()
        self.assertEqual(bytes(session.output).count(b'Resume this session with'), 1)
        self.assert_screen(session, self._testMethodName)

    def test_opencode_without_saved_history_does_not_print_resume_hint(self):
        self.pin_opencode('1.19.6')
        self.env['FAKE_OPENCODE_SAVED_HISTORY'] = '0'
        session = TerminalSession(self.env, minutes='0', agent='opencode')
        self.sessions.append(session)
        session.wait(b'OPENCODE_READY fake-opencode-session')
        session.send(b'Q')
        session.finish()
        self.assertNotIn(b'Resume this session with', session.output)

    def test_opencode_unconfirmed_identity_does_not_print_stale_resume_hint(self):
        self.pin_opencode('1.19.6')
        self.env['FAKE_OPENCODE_SWITCH_IDENTITY'] = '1'
        session = TerminalSession(self.env, minutes='0', agent='opencode')
        self.sessions.append(session)
        session.wait(b'OPENCODE_READY fake-opencode-session')
        session.send(b'Q')
        session.finish()
        self.assertNotIn(b'Resume this session with', session.output)

    def test_opencode_idle_hibernates_and_wakes_exact_session(self):
        self.pin_opencode('1.19.6')
        record = Path(self.directory.name) / 'opencode-wake-argv.json'
        self.env.update({
            'FAKE_OPENCODE_CWD': "/tmp/opencode cwd/it's",
            'FAKE_OPENCODE_RECORD_ARGS': str(record),
        })
        session = TerminalSession(
            self.env,
            minutes='.01',
            agent='opencode',
            agent_args=('--prompt', 'secret prompt', '--log-level', 'debug'),
        )
        self.sessions.append(session)
        session.wait(b'OPENCODE_READY fake-opencode-session')
        session.wait(b'opencode client closed')
        self.assertEqual(bytes(session.output).count(b'OPENCODE_READY fake-opencode-session'), 1)
        session.send(b'x')
        session.wait(b'OPENCODE_READY fake-opencode-session')
        self.assertEqual(bytes(session.output).count(b'OPENCODE_READY fake-opencode-session'), 2)
        session.finish()
        recorded = [json.loads(line) for line in record.read_text().splitlines() if line]
        self.assertEqual(
            recorded,
            [
                ['--prompt', 'secret prompt', '--log-level', 'debug'],
                [
                    '/tmp/opencode cwd/it\'s',
                    '--session',
                    'ses_fakeopencode',
                    '--log-level',
                    'debug',
                ],
            ],
        )

    def test_opencode_v2_hibernates_and_wakes_same_session(self):
        self.pin_opencode('2.4.6')
        record = Path(self.directory.name) / 'opencode2-wake-argv.json'
        self.env.update({
            'FAKE_OPENCODE_CWD': "/tmp/opencode cwd/it's",
            'FAKE_OPENCODE_RECORD_ARGS': str(record),
        })
        session = TerminalSession(
            self.env,
            minutes='.01',
            agent='opencode',
            agent_args=('--prompt', 'secret prompt', '--log-level', 'debug'),
        )
        self.sessions.append(session)
        session.wait(b'OPENCODE_READY fake-opencode-session')
        session.wait(b'opencode client closed')
        self.assertEqual(bytes(session.output).count(b'OPENCODE_READY fake-opencode-session'), 1)
        session.send(b'x')
        session.wait(b'OPENCODE_READY fake-opencode-session')
        self.assertEqual(bytes(session.output).count(b'OPENCODE_READY fake-opencode-session'), 2)
        session.finish()
        recorded = [json.loads(line) for line in record.read_text().splitlines() if line]
        self.assertEqual(
            recorded,
            [
                ['--prompt', 'secret prompt', '--log-level', 'debug'],
                [
                    '/tmp/opencode cwd/it\'s',
                    '--session',
                    'ses_fakeopencode',
                    '--log-level',
                    'debug',
                ],
            ],
        )
        self.assert_screen(session, self._testMethodName)

    def test_opencode_v2_wake_on_home_does_not_hibernate(self):
        self.pin_opencode('2.4.6')
        self.env['FAKE_OPENCODE_FORGET_SESSION'] = '1'
        session = TerminalSession(self.env, minutes='.01', agent='opencode')
        self.sessions.append(session)
        session.wait(b'OPENCODE_READY fake-opencode-session')
        session.wait(b'opencode client closed')
        session.send(b'x')
        session.wait(b'OPENCODE_READY home')
        time.sleep(2.5)
        while session.read(.05):
            pass
        self.assertEqual(bytes(session.output).count(b'opencode client closed'), 1)
        session.send(b'Q')
        session.finish()
        self.assert_screen(session, self._testMethodName)

    def test_opencode_v2_shutdown_with_draft_restores_terminal(self):
        self.pin_opencode('2.4.6')
        self.env['FAKE_OPENCODE_CWD'] = "/tmp/opencode cwd/it's"
        session = TerminalSession(self.env, minutes='.01', agent='opencode')
        self.sessions.append(session)
        session.wait(b'OPENCODE_READY fake-opencode-session')
        session.send(b'draft text not sent')
        session.wait(b'OPENCODE_DRAFT_SEEN')
        session.wait(b'opencode client closed')
        session.send(b'\x03')
        session.finish()
        self.assertEqual(bytes(session.output).count(b'Resume this session with'), 1)
        self.assert_screen(session, self._testMethodName)

    def test_opencode_v2_rejected_flag_is_not_replayed(self):
        self.pin_opencode('2.4.6')
        session = TerminalSession(
            self.env,
            minutes='0',
            agent='opencode',
            agent_args=('--log-level', 'DEBUG'),
        )
        self.sessions.append(session)
        deadline = time.monotonic() + 8
        while session.process.poll() is None and time.monotonic() < deadline:
            session.read()
        session.process.wait(timeout=8)
        while session.read(0):
            pass
        output = bytes(session.output)
        self.assertNotEqual(session.process.returncode, 0)
        self.assertEqual(output.count(b'Invalid value for flag --log-level'), 1)
        self.assertNotIn(b'Resume this session with', output)
        self.assertEqual(termios.tcgetattr(session.slave), session.saved)
        self.assert_screen(session, self._testMethodName)

    def test_omp_exit_drain_reply_reaches_client_and_idle_screen_wakes_exact_session(self):
        session = TerminalSession(self.env, minutes='.01', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.wait(b'OMP_DRAIN')
        session.send(b'\x1b[?62;22c')
        session.wait(b'OMP_DRAIN_ANSWERED')
        session.wait(b'OMP client closed')
        self.assertEqual(bytes(session.output).count(b'OMP_READY fake-omp-session'), 1)
        session.send(b'x')
        session.wait(b'OMP_READY fake-omp-session')
        session.process.wait(timeout=8)
        self.assertEqual(session.process.returncode, 0)
        session.finish()

    def test_omp_held_terminal_reply_does_not_wake(self):
        accepted = Path(self.directory.name) / 'omp-held-accepted'
        exit_release = Path(self.directory.name) / 'omp-held-exit-release'
        self.env['FAKE_OMP_ACCEPT_SENT'] = str(accepted)
        self.env['FAKE_OMP_FAST_EXIT'] = '1'
        self.env['FAKE_OMP_FAST_EXIT_GATE'] = str(exit_release)
        session = TerminalSession(self.env, minutes='.01', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        deadline = time.monotonic() + 5
        while not accepted.exists() and time.monotonic() < deadline:
            time.sleep(.001)
        self.assertTrue(accepted.exists())
        time.sleep(.2)
        payload = b'\x00' * 200_000 + b'\x1b[?62;22c'
        offset = 0
        while offset < len(payload):
            offset += os.write(session.master, payload[offset:offset + 4096])
            time.sleep(.002)
        exit_release.touch()
        session.wait(b'OMP client closed')
        self.assertEqual(bytes(session.output).count(b'OMP_READY fake-omp-session'), 1)
        session.send(b'\r')
        session.wait(b'OMP_READY fake-omp-session')
        session.process.wait(timeout=8)
        self.assertEqual(session.process.returncode, 0)
        session.finish()

    def test_omp_fast_exit_after_acceptance_wakes_exact_session(self):
        accept_release = Path(self.directory.name) / 'omp-fast-accept-release'
        accepted_marker = Path(self.directory.name) / 'omp-fast-accepted'
        exit_release = Path(self.directory.name) / 'omp-fast-exit-release'
        self.env['FAKE_OMP_ACCEPT_GATE'] = str(accept_release)
        self.env['FAKE_OMP_ACCEPT_SENT'] = str(accepted_marker)
        self.env['FAKE_OMP_FAST_EXIT'] = '1'
        self.env['FAKE_OMP_FAST_EXIT_GATE'] = str(exit_release)
        session = TerminalSession(self.env, minutes='.01', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.wait(b'OMP_COMMITTING')
        children = Path(
            f'/proc/{session.process.pid}/task/{session.process.pid}/children'
        ).read_text().split()
        self.assertEqual(len(children), 1)
        child_pid = int(children[0])
        session.process.send_signal(signal.SIGSTOP)
        try:
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                state = Path(f'/proc/{session.process.pid}/stat').read_text().split()[2]
                if state == 'T':
                    break
                time.sleep(.001)
            self.assertEqual(
                Path(f'/proc/{session.process.pid}/stat').read_text().split()[2], 'T'
            )
            accept_release.touch()
            deadline = time.monotonic() + 5
            while not accepted_marker.exists() and time.monotonic() < deadline:
                time.sleep(.001)
            self.assertTrue(accepted_marker.exists())
            exit_release.touch()
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                stat = Path(f'/proc/{child_pid}/stat')
                if stat.exists() and stat.read_text().split()[2] == 'Z':
                    break
                time.sleep(.001)
            self.assertTrue(
                Path(f'/proc/{child_pid}/stat').exists()
                and Path(f'/proc/{child_pid}/stat').read_text().split()[2] == 'Z'
            )
            session.process.send_signal(signal.SIGCONT)
            session.wait(b'OMP client closed')
            session.send(b'x')
            session.wait(b'OMP_READY fake-omp-session')
            session.process.wait(timeout=8)
            self.assertEqual(session.process.returncode, 0)
        finally:
            if session.process.poll() is None:
                session.process.send_signal(signal.SIGCONT)
        session.finish()

    def test_omp_input_simultaneous_with_acceptance_reaches_client_and_idle_screen_wakes(self):
        accept_release = Path(self.directory.name) / 'omp-accept-release'
        sent = Path(self.directory.name) / 'omp-accept-sent'
        self.env['FAKE_OMP_ACCEPT_GATE'] = str(accept_release)
        self.env['FAKE_OMP_ACCEPT_SENT'] = str(sent)
        session = TerminalSession(self.env, minutes='.01', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.wait(b'OMP_COMMITTING')
        session.process.send_signal(signal.SIGSTOP)
        session.send(b'x')
        accept_release.touch()
        deadline = time.monotonic() + 5
        while not sent.exists() and time.monotonic() < deadline:
            time.sleep(.001)
        self.assertTrue(sent.exists())
        session.process.send_signal(signal.SIGCONT)
        session.wait(b'OMP_ACCEPTED')
        session.wait(b'OMP client closed')
        session.send(b'y')
        session.wait(b'OMP_READY fake-omp-session')
        session.process.wait(timeout=8)
        self.assertEqual(session.process.returncode, 0)
        session.finish()

    def test_omp_rejected_acceptance_keeps_client_usable(self):
        reject_release = Path(self.directory.name) / 'omp-reject-release'
        self.env['FAKE_OMP_REVOKE_ACCEPT'] = '1'
        self.env['FAKE_OMP_REJECT_GATE'] = str(reject_release)
        session = TerminalSession(self.env, minutes='.01', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.wait(b'OMP_ACCEPTED')
        session.send(b'x\n')
        time.sleep(.5)
        reject_release.touch()
        session.wait(b'OMP_REJECTED')
        session.wait(b'OMP_INPUT x')
        session.send(b'Q\n')
        session.finish()

    def test_omp_rejected_acceptance_redelivers_held_interrupt(self):
        reject_release = Path(self.directory.name) / 'omp-reject-release'
        self.env['FAKE_OMP_REVOKE_ACCEPT'] = '1'
        self.env['FAKE_OMP_REJECT_GATE'] = str(reject_release)
        session = TerminalSession(self.env, minutes='.01', agent='omp')
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.wait(b'OMP_ACCEPTED')
        session.send(b'\x03')
        time.sleep(.2)
        reject_release.touch()
        session.wait(b'OMP_REJECTED')
        session.wait(b'OMP_QUIT')
        session.finish()

    def test_pi_clean_exit_prints_one_exact_resume_hint_without_prompt(self):
        record = Path(self.directory.name) / 'pi-argv.json'
        self.env['FAKE_PI_RECORD_ARGS'] = str(record)
        session = TerminalSession(
            self.env,
            minutes='0',
            agent='pi',
            agent_args=('--model=@smol', 'PROMPT MUST NOT REPLAY'),
        )
        self.sessions.append(session)
        session.wait(b'PI_READY fake-pi-session')
        session.send(b'Q')
        session.finish()
        output = bytes(session.output)
        reset = b'\x1b[?1049l'
        final_surface = output[output.rfind(reset) + len(reset):]
        self.assertEqual(final_surface.count(b'Resume this session with'), 1)
        self.assertIn(
            b"pi '--session' '/tmp/pisolino-fake-pi-session.jsonl'",
            final_surface,
        )
        self.assertNotIn(b'PROMPT MUST NOT REPLAY', final_surface)
        self.assert_screen(session, self._testMethodName)

        recorded_args = json.loads(record.read_text())
        self.assertEqual(recorded_args[-2], '--extension')
        injected_extension = Path(recorded_args[-1])
        self.assertEqual(injected_extension.name, 'pi_extension.ts')
        self.assertTrue(injected_extension.parent.name.startswith('pisolino-pi-extension-'))
        self.assertEqual(
            recorded_args[:-2],
            ['--model=@smol', 'PROMPT MUST NOT REPLAY'],
        )

    def test_pi_hibernated_ctrl_c_replaces_idle_screen_with_resume_hint(self):
        session = TerminalSession(self.env, minutes='.01', agent='pi')
        self.sessions.append(session)
        session.wait(b'PI_READY fake-pi-session')
        session.wait(b'pi client closed')
        session.send(b'\x03')
        session.finish()
        self.assertEqual(bytes(session.output).count(b'Resume this session with'), 1)
        self.assert_screen(session, self._testMethodName)

    def test_pi_without_saved_history_does_not_print_resume_hint(self):
        self.env['FAKE_PI_SAVED_HISTORY'] = '0'
        session = TerminalSession(self.env, minutes='0', agent='pi')
        self.sessions.append(session)
        session.wait(b'PI_READY fake-pi-session')
        session.send(b'Q')
        session.finish()
        self.assertNotIn(b'Resume this session with', session.output)

    def test_pi_unconfirmed_identity_does_not_print_stale_resume_hint(self):
        self.env['FAKE_PI_SWITCH_IDENTITY'] = '1'
        session = TerminalSession(self.env, minutes='0', agent='pi')
        self.sessions.append(session)
        session.wait(b'PI_READY fake-pi-session')
        session.send(b'Q')
        session.finish()
        self.assertNotIn(b'Resume this session with', session.output)

    def test_pi_idle_hibernates_and_wakes_exact_session(self):
        record = Path(self.directory.name) / 'pi-relaunch-argv.json'
        self.env['FAKE_PI_RECORD_ARGS'] = str(record)
        session = TerminalSession(self.env, minutes='.01', agent='pi')
        self.sessions.append(session)
        session.wait(b'PI_READY fake-pi-session')
        session.wait(b'pi client closed')
        self.assertIsNone(session.process.poll())
        session.send(b'x')
        session.wait(b'PI_READY fake-pi-session')
        recorded_args = json.loads(record.read_text())
        self.assertEqual(
            recorded_args[:2],
            ['--session', '/tmp/pisolino-fake-pi-session.jsonl'],
        )
        session.process.wait(timeout=8)
        self.assertEqual(session.process.returncode, 0)
        session.finish()

    def hibernated(self):
        session = self.session()
        session.wait(b'Codex client closed')
        return session

    def assert_still_asleep(self, session):
        deadline = time.monotonic() + 1.2
        while time.monotonic() < deadline:
            session.read(.05)
            self.assertLess(bytes(session.output).count(b'READY fixture-session'), 2)
        self.assertIsNone(session.process.poll())
        self.assertEqual(bytes(session.output).count(b'READY fixture-session'), 1)

    def assert_stays_asleep(self, session, payload):
        session.send(payload)
        self.assert_still_asleep(session)

    def wait_for_wakes(self, session):
        deadline = time.monotonic() + 8
        while bytes(session.output).count(b'READY fixture-session') < 2:
            self.assertLess(time.monotonic(), deadline)
            session.read(.05)

    def assert_wakes(self, session, payload):
        session.send(payload)
        self.wait_for_wakes(session)

    def saver_pid(self, session, marker):
        for pid in Path(
                f'/proc/{session.process.pid}/task/{session.process.pid}/children'
        ).read_text().split():
            try:
                cmdline = Path(f'/proc/{pid}/cmdline').read_bytes()
            except FileNotFoundError:
                continue
            if marker in cmdline:
                return int(pid)
        self.fail(f'no shellsaver with {marker!r} under {session.process.pid}')

    def process_state(self, pid):
        return Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()[0]

    def wait_for_state(self, pid, expected, seconds=2):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if self.process_state(pid) == expected:
                return
            time.sleep(.01)
        self.assertEqual(self.process_state(pid), expected)

    def wait_for_output_growth(self, session, before, seconds=2):
        deadline = time.monotonic() + seconds
        while len(bytes(session.output)) == before and time.monotonic() < deadline:
            session.read(.05)
        self.assertGreater(len(bytes(session.output)), before)

    def wait_until_running(self, session, pid, seconds=2):
        deadline = time.monotonic() + seconds
        while self.process_state(pid) == 'T' and time.monotonic() < deadline:
            session.read(.05)
        self.assertNotEqual(self.process_state(pid), 'T')

    def assert_process_gone(self, pid, seconds=SAVER_GONE_SECONDS):
        deadline = time.monotonic() + seconds
        while Path(f'/proc/{pid}').exists() and time.monotonic() < deadline:
            time.sleep(.005)
        self.assertFalse(Path(f'/proc/{pid}').exists())

    def pause_saver(self, session, pid):
        session.read(.3)
        session.send(b'\x1b[O')
        self.wait_for_state(pid, 'T')
        session.read(.2)
        before = len(bytes(session.output))
        session.read(.5)
        self.assertEqual(len(bytes(session.output)), before)

    def resume_saver(self, session, pid):
        before = len(bytes(session.output))
        session.send(b'\x1b[I')
        self.wait_until_running(session, pid)
        self.wait_for_output_growth(session, before)

    def assert_focus_reporting_off(self, session):
        output = bytes(session.output)
        last_on = output.rfind(b'\x1b[?1004h')
        self.assertNotEqual(last_on, -1)
        self.assertGreater(output.rfind(b'\x1b[?1004l'), last_on)

    def assert_focus_reporting_off_before(self, session, marker, occurrence=2):
        output = bytes(session.output)
        index = -1
        for _ in range(occurrence):
            index = output.find(marker, index + 1)
            if index == -1:
                self.fail(f'missing marker {marker!r} occurrence {occurrence}')
        window = output[:index]
        last_on = window.rfind(b'\x1b[?1004h')
        self.assertNotEqual(last_on, -1)
        self.assertGreater(window.rfind(b'\x1b[?1004l'), last_on)

    def test_idle_screen_ignores_focus_reports(self):
        session = self.hibernated()
        self.assert_stays_asleep(session, b'\x1b[I\x1b[O')
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_ignores_mouse_reports(self):
        session = self.hibernated()
        self.assert_stays_asleep(session, b'\x1b[<0;10;5M\x1b[<0;10;5m')
        self.assert_stays_asleep(session, b'\x1b[M !!')
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_ignores_cursor_report(self):
        session = self.hibernated()
        self.assert_stays_asleep(session, b'\x1b[12;40R')
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_ignores_arrow_keys(self):
        session = self.hibernated()
        self.assert_stays_asleep(session, b'\x1b[A\x1bOB')
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_ignores_function_keys(self):
        session = self.hibernated()
        self.assert_stays_asleep(session, b'\x1bOP\x1b[15~')
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_ignores_split_sequence(self):
        session = self.hibernated()
        session.send(b'\x1b[12;')
        time.sleep(.01)
        session.send(b'40R')
        self.assert_still_asleep(session)
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_ignores_oversized_report(self):
        session = self.hibernated()
        session.send(b'\x1b]11;')
        for _ in range(8):
            time.sleep(.005)
            session.send(b'x' * 1024)
        self.assert_still_asleep(session)
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_ctrl_c_exits_after_oversized_report(self):
        session = self.hibernated()
        session.send(b'\x1b]11;')
        for _ in range(6):
            time.sleep(.02)
            session.send(b'x' * 1024)
        time.sleep(.03)
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_ignores_split_sequence_across_resize(self):
        session = self.hibernated()
        session.send(b'\x1b[12;')
        time.sleep(.01)
        fcntl.ioctl(
            session.slave, termios.TIOCSWINSZ, struct.pack('HHHH', 39, 119, 0, 0))
        time.sleep(.01)
        session.send(b'40R')
        self.assert_still_asleep(session)
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_wakes_on_enter(self):
        session = self.hibernated()
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_wakes_on_letter(self):
        session = self.hibernated()
        self.assert_wakes(session, b'x')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_wakes_on_lone_escape(self):
        session = self.hibernated()
        self.assert_wakes(session, b'\x1b')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def test_idle_screen_ctrl_c_exits_after_report(self):
        session = self.hibernated()
        session.send(b'\x1b[I')
        self.assert_still_asleep(session)
        session.send(b'\x03')
        session.finish()

    def test_missing_shellsaver_falls_back_to_idle_screen(self):
        session = self.session(extra=('--shellsaver', 'aquarium', '--zsh-root', self.directory.name))
        session.wait(b'Codex client closed')
        self.assertNotIn(b'\x1b[?1004h', session.output)
        self.assert_screen(session, self._testMethodName)
        session.send(b'\x03')
        session.finish()

    def test_real_shellsaver_wakes_and_ctrl_c_exits_cleanly(self):
        session = self.session(extra=('--shellsaver', 'aquarium', '--zsh-root', str(shellsaver_root())))
        session.wait(b'\x1b[?1049h')
        session.send(b'x')
        session.wait(b'READY fixture-session')
        session.wait(b'\x1b[?1049h')
        session.send(b'\x03')
        session.finish()
        self.assertNotIn(b'\x1b[?1004h', session.output)

    def test_cmatrix_shellsaver_wakes_on_key(self):
        self.cmatrix_saver('draw')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        marker = b'FAKE_CMATRIX draw stdin=null'
        session.wait(marker)
        self.assert_wakes(session, b'x')
        session.wait(marker)
        session.send(b'\x03')
        session.finish()
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_ctrl_c_exits_without_wake(self):
        self.cmatrix_saver('draw')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        session.wait(b'FAKE_CMATRIX draw stdin=null')
        session.send(b'\x03')
        session.finish()
        self.assertEqual(bytes(session.output).count(b'READY fixture-session'), 1)
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_ignores_resize(self):
        self.cmatrix_saver('draw')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        session.wait(b'FAKE_CMATRIX draw stdin=null')
        before = len(bytes(session.output))
        os.killpg(session.process.pid, signal.SIGWINCH)
        session.read(.5)
        self.assertGreater(len(bytes(session.output)), before)
        self.assertNotIn(b'exited without waking', session.output)
        self.assertIsNone(session.process.poll())
        self.assertEqual(bytes(session.output).count(b'READY fixture-session'), 1)
        self.assert_wakes(session, b'x')
        session.wait(b'FAKE_CMATRIX draw stdin=null')
        session.send(b'\x03')
        session.finish()
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_resize_exit_does_not_wake(self):
        self.cmatrix_saver('resize-exit')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        marker = b'FAKE_CMATRIX resize-exit stdin=null'
        session.wait(marker)
        os.killpg(session.process.pid, signal.SIGWINCH)
        session.wait(b'Codex client closed')
        self.assertIn(b'shellsaver cmatrix exited without waking', session.output)
        self.assertEqual(bytes(session.output).count(b'READY fixture-session'), 1)
        self.assert_wakes(session, b'\r')
        session.wait(marker)
        session.send(b'\x03')
        session.finish()
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_ignores_terminal_reports(self):
        self.cmatrix_saver('draw')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        session.wait(b'FAKE_CMATRIX draw stdin=null')
        before = len(bytes(session.output))
        session.send(b'\x1b[I\x1b[12;40R')
        session.read(.5)
        self.assertGreater(len(bytes(session.output)), before)
        self.assertNotIn(b'exited without waking', session.output)
        self.assert_still_asleep(session)
        self.assertIsNone(session.process.poll())
        self.assert_wakes(session, b'x')
        session.wait(b'FAKE_CMATRIX draw stdin=null')
        session.send(b'\x03')
        session.finish()
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_enables_focus_reporting_before_it_draws(self):
        self.cmatrix_saver('draw')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        marker = b'FAKE_CMATRIX draw stdin=null'
        session.wait(marker)
        output = bytes(session.output)
        self.assertLess(output.index(b'\x1b[?1004h'), output.index(marker))
        session.send(b'\x03')
        session.finish()
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_pauses_and_resumes_on_focus(self):
        self.cmatrix_saver('draw')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        marker = b'FAKE_CMATRIX draw stdin=null'
        session.wait(marker)
        pid = self.saver_pid(session, b'cmatrix')
        self.pause_saver(session, pid)
        self.assert_still_asleep(session)
        self.resume_saver(session, pid)
        self.assert_still_asleep(session)
        self.assert_wakes(session, b'x')
        session.wait(marker)
        session.send(b'\x03')
        session.finish()
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_wakes_while_paused(self):
        self.cmatrix_saver('draw')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        marker = b'FAKE_CMATRIX draw stdin=null'
        session.wait(marker)
        old = self.saver_pid(session, b'cmatrix')
        self.pause_saver(session, old)
        session.send(b'x')
        self.assert_process_gone(old)
        self.wait_for_wakes(session)
        self.assert_focus_reporting_off_before(session, b'READY fixture-session')
        session.wait(marker)
        session.send(b'\x03')
        session.finish()
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_resumes_after_oversized_focus_report_batch(self):
        self.cmatrix_saver('draw')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        session.wait(b'FAKE_CMATRIX draw stdin=null')
        pid = self.saver_pid(session, b'cmatrix')
        self.pause_saver(session, pid)
        before = len(bytes(session.output))
        session.send(b'\x1b[I\x1b]' + b'x' * 5000)
        self.wait_until_running(session, pid)
        self.wait_for_output_growth(session, before)
        self.assert_still_asleep(session)
        session.send(b'\x03')
        session.finish()
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_ctrl_c_while_paused_exits_without_wake(self):
        self.cmatrix_saver('draw')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        session.wait(b'FAKE_CMATRIX draw stdin=null')
        pid = self.saver_pid(session, b'cmatrix')
        self.pause_saver(session, pid)
        session.send(b'\x03')
        self.assert_process_gone(pid)
        session.finish()
        self.assertEqual(bytes(session.output).count(b'READY fixture-session'), 1)
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_exit_restores_focus_reporting(self):
        self.cmatrix_saver('fail')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        session.wait(b'Codex client closed')
        self.assertIn(b'shellsaver cmatrix exited without waking', session.output)
        self.assert_focus_reporting_off(session)
        session.send(b'\x03')
        session.finish()

    def test_cmatrix_shellsaver_launch_failure_restores_focus_reporting(self):
        staged = self.path_without_cmatrix() / 'cmatrix'
        staged.write_text('#!/nonexistent/pisolino-cmatrix-interpreter\n')
        staged.chmod(0o755)
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        session.wait(b'Codex client closed')
        self.assertIn(b'could not launch shellsaver cmatrix', session.output)
        self.assert_focus_reporting_off(session)
        session.send(b'\x03')
        session.finish()

    def test_cmatrix_shellsaver_keeps_terminal_raw(self):
        self.cmatrix_saver('draw-isig')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        marker = b'FAKE_CMATRIX draw-isig stdin=null'
        session.wait(marker)
        time.sleep(.6)
        mode = termios.tcgetattr(session.slave)
        self.assertEqual(mode[3] & (termios.ISIG | termios.ICANON | termios.ECHO), 0)
        session.send(b'\x1a')
        session.read(.5)
        self.assertEqual(bytes(session.output).count(b'READY fixture-session'), 1)
        self.assert_wakes(session, b'x')
        session.wait(marker)
        session.send(b'\x03')
        session.finish()
        self.assert_saver_reset(session)

    def test_cmatrix_shellsaver_failure_falls_back_to_static(self):
        self.cmatrix_saver('fail')
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        session.wait(b'Codex client closed')
        self.assertIn(b'shellsaver cmatrix exited without waking', session.output)
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def rmatrix_asleep(self):
        session = self.session(extra=('--shellsaver', 'rmatrix'))
        session.wait(b'\x1b[?1049h')
        session.wait(b'\x1b[32m')
        return session

    def wake_rmatrix(self, session):
        self.assert_wakes(session, b'x')
        session.wait(b'\x1b[?1049h')
        session.wait(b'\x1b[32m')

    def test_rmatrix_shellsaver_wakes_on_key(self):
        session = self.rmatrix_asleep()
        self.wake_rmatrix(session)
        session.send(b'\x03')
        session.finish()
        self.assert_saver_reset(session)

    def test_default_shellsaver_is_rmatrix(self):
        session = self.session(shellsaver=None)
        session.wait(b'\x1b[?1049h')
        session.wait(b'\x1b[32m')
        output = bytes(session.output)
        self.assertLess(output.index(b'\x1b[?1004h'), output.index(b'\x1b[?1049h'))
        self.wake_rmatrix(session)
        session.send(b'\x03')
        session.finish()
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)

    def test_rmatrix_shellsaver_pauses_and_resumes_on_focus(self):
        session = self.rmatrix_asleep()
        pid = self.saver_pid(session, b'rmatrix')
        self.pause_saver(session, pid)
        self.assert_still_asleep(session)
        self.resume_saver(session, pid)
        self.assert_still_asleep(session)
        self.wake_rmatrix(session)
        session.send(b'\x03')
        session.finish()
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)

    def test_rmatrix_shellsaver_wakes_while_paused(self):
        session = self.rmatrix_asleep()
        old = self.saver_pid(session, b'rmatrix')
        self.pause_saver(session, old)
        session.send(b'x')
        self.assert_process_gone(old)
        self.wait_for_wakes(session)
        self.assert_focus_reporting_off_before(session, b'READY fixture-session')
        session.wait(b'\x1b[?1049h')
        session.wait(b'\x1b[32m')
        session.send(b'\x03')
        session.finish()
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)

    def test_rmatrix_shellsaver_ctrl_c_while_paused_exits_without_wake(self):
        session = self.rmatrix_asleep()
        pid = self.saver_pid(session, b'rmatrix')
        self.pause_saver(session, pid)
        session.send(b'\x03')
        self.assert_process_gone(pid)
        session.finish()
        self.assertEqual(bytes(session.output).count(b'READY fixture-session'), 1)
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)

    def test_pause_can_be_disabled_in_the_config_file(self):
        self.write_config('pause_when_unfocused = false\n')
        session = self.rmatrix_asleep()
        self.assertNotIn(b'\x1b[?1004h', session.output)
        pid = self.saver_pid(session, b'rmatrix')
        session.read(.3)
        before = len(bytes(session.output))
        session.send(b'\x1b[O')
        session.read(.5)
        self.assertNotEqual(self.process_state(pid), 'T')
        self.wait_for_output_growth(session, before)
        self.assert_still_asleep(session)
        self.wake_rmatrix(session)
        session.send(b'\x03')
        session.finish()
        self.assertNotIn(b'\x1b[?1004h', session.output)
        self.assert_saver_reset(session)

    def test_non_boolean_pause_setting_stops_the_launch(self):
        path = self.write_config('pause_when_unfocused = "no"\n')
        result = subprocess.run(
            [str(BINARY), '--shellsaver', 'rmatrix', '--', 'codex'],
            env=self.env, stdin=subprocess.DEVNULL,
            capture_output=True, text=True, timeout=8)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(
            f'{path}: pause_when_unfocused must be true or false', result.stderr)
        self.assertNotIn('READY fixture-session', result.stdout)
        self.assertNotIn('\x1b[?1004h', result.stdout)

    def test_rmatrix_shellsaver_ctrl_c_exits_without_wake(self):
        session = self.rmatrix_asleep()
        session.send(b'\x03')
        session.finish()
        self.assertEqual(bytes(session.output).count(b'READY fixture-session'), 1)
        self.assert_saver_reset(session)

    def test_rmatrix_shellsaver_keeps_drawing_after_resize(self):
        session = self.rmatrix_asleep()
        before = len(bytes(session.output))
        fcntl.ioctl(session.master, termios.TIOCSWINSZ,
                    struct.pack('HHHH', 10, 20, 0, 0))
        os.killpg(session.process.pid, signal.SIGWINCH)
        deadline = time.monotonic() + 2
        while True:
            after = bytes(session.output)[before:]
            if (b'\x1b[2J' in after
                    and cursor_positions(after[after.index(b'\x1b[2J'):])):
                break
            if time.monotonic() >= deadline:
                break
            session.read(.05)
        self.assertIn(b'\x1b[2J', after)
        redrawn = after[after.index(b'\x1b[2J'):]
        positions = cursor_positions(redrawn)
        self.assertTrue(positions)
        self.assertTrue(all(row <= 10 and column <= 20
                            for row, column in positions))
        self.assert_still_asleep(session)
        after = bytes(session.output)[before:]
        positions = cursor_positions(after[after.index(b'\x1b[2J'):])
        self.assertTrue(all(row <= 10 and column <= 20
                            for row, column in positions))
        self.assertNotIn(b'exited without waking', session.output)
        self.wake_rmatrix(session)
        session.send(b'\x03')
        session.finish()
        self.assert_saver_reset(session)

    def test_rmatrix_shellsaver_ignores_terminal_reports(self):
        session = self.rmatrix_asleep()
        before = len(bytes(session.output))
        session.send(b'\x1b[I\x1b[12;40R')
        session.read(.5)
        self.assert_still_asleep(session)
        self.assertNotIn(b'\x1b[2J', bytes(session.output)[before:])
        self.assertNotIn(b'exited without waking', session.output)
        self.assertIsNone(session.process.poll())
        self.wake_rmatrix(session)
        session.send(b'\x03')
        session.finish()
        self.assert_saver_reset(session)

    def test_unknown_embedded_shellsaver_exits_2(self):
        for values in ([], ['nope'], ['cmatrix'], ['static']):
            result = subprocess.run(
                [str(BINARY), '__shellsaver', *values], env=self.env,
                stdin=subprocess.DEVNULL, capture_output=True, text=True,
                timeout=8)
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertIn('unknown embedded shellsaver', result.stderr)

    def test_saved_shellsaver_choice_uses_config_file(self):
        self.cmatrix_saver('draw')
        result = subprocess.run(
            [str(BINARY), 'shellsaver', 'set', 'cmatrix'],
            env=self.env, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        config = Path(self.env['HOME']) / '.config/pisolino/config.toml'
        self.assertIn('shellsaver = "cmatrix"', config.read_text())

        session = self.session(shellsaver=None)
        marker = b'FAKE_CMATRIX draw stdin=null'
        session.wait(marker)
        self.assert_wakes(session, b'x')
        session.wait(marker)
        session.send(b'\x03')
        session.finish()
        self.assert_saver_reset(session)

        session = TerminalSession(
            {**self.env, 'PISOLINO_SHELLSAVER': 'static'}, shellsaver=None)
        self.sessions.append(session)
        session.wait(b'READY fixture-session')
        session.wait(b'Codex client closed')
        self.assertNotIn(b'FAKE_CMATRIX', session.output)
        self.assert_still_asleep(session)
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()

    def assert_preview_returns(self, key):
        self.cmatrix_saver('draw')
        session = self.preview('preview', 'cmatrix')
        session.wait(b'FAKE_CMATRIX draw stdin=null')
        children = Path(
            f'/proc/{session.process.pid}/task/{session.process.pid}/children'
        ).read_text().split()
        self.assertEqual(len(children), 1)
        session.send(key)
        session.finish()
        self.assert_saver_reset(session)
        self.assertNotIn(b'using static idle screen', session.output)
        self.assertNotIn(b'previewing', session.output)
        self.assertNotIn(b'\x1b[2J', session.output)
        self.assertTrue(all(not Path(f'/proc/{pid}').exists() for pid in children))

    def test_shellsaver_preview_returns_after_key(self):
        self.assert_preview_returns(b'x')

    def test_shellsaver_preview_ctrl_c_returns(self):
        self.assert_preview_returns(b'\x03')

    def assert_rmatrix_preview_returns(self, key):
        session = self.preview('preview', 'rmatrix')
        session.wait(b'\x1b[?1049h')
        session.wait(b'\x1b[32m')
        output = bytes(session.output)
        self.assertLess(output.index(b'\x1b[?1004h'), output.index(b'\x1b[?1049h'))
        children = Path(
            f'/proc/{session.process.pid}/task/{session.process.pid}/children'
        ).read_text().split()
        self.assertEqual(len(children), 1)
        session.send(key)
        session.finish()
        self.assert_focus_reporting_off(session)
        self.assert_saver_reset(session)
        self.assertNotIn(b'using static idle screen', session.output)
        self.assertNotIn(b'previewing', session.output)
        self.assertTrue(all(not Path(f'/proc/{pid}').exists() for pid in children))

    def test_rmatrix_preview_returns_after_key(self):
        self.assert_rmatrix_preview_returns(b'x')

    def test_rmatrix_preview_ctrl_c_returns(self):
        self.assert_rmatrix_preview_returns(b'\x03')

    def test_rmatrix_preview_honors_disabled_pause(self):
        self.write_config('pause_when_unfocused = false\n')
        session = self.preview('preview', 'rmatrix')
        session.wait(b'\x1b[?1049h')
        session.wait(b'\x1b[32m')
        self.assertNotIn(b'\x1b[?1004h', session.output)
        session.send(b'x')
        session.finish()
        self.assert_saver_reset(session)

    def assert_static_preview_returns(self, key):
        session = self.preview('preview', 'static')
        session.wait(b'pisolino: previewing static.')
        session.send(key)
        session.finish()
        self.assertNotIn(b'\x1b[?1049h', session.output)
        self.assertNotIn(b'\x1b[?1004h', session.output)
        self.assertIn(b'\x1b[1A\r\x1b[2K', session.output)

    def test_shellsaver_preview_static_returns_after_key(self):
        self.assert_static_preview_returns(b'x')

    def test_shellsaver_preview_static_ctrl_c_returns(self):
        self.assert_static_preview_returns(b'\x03')

    def test_shellsaver_usage_and_help_exit_codes(self):
        for values in (['bogus'], ['preview', 'nope'], ['set'], ['set', 'nope']):
            result = subprocess.run(
                [str(BINARY), 'shellsaver', *values], env=self.env,
                capture_output=True, text=True)
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertEqual(result.stderr.count('Usage:'), 1)
        for values in (['--help'], ['--help', '--bogus'], ['--bogus', '--help']):
            result = subprocess.run(
                [str(BINARY), 'shellsaver', *values], env=self.env,
                capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn('Usage: pisolino', result.stdout)

    def test_shellsaver_set_io_failure_exits_without_usage(self):
        config = Path(self.env['HOME']) / '.config/pisolino/config.toml'
        config.mkdir(parents=True)
        result = subprocess.run(
            [str(BINARY), 'shellsaver', 'set', 'cmatrix'], env=self.env,
            capture_output=True, text=True)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn(str(config), result.stderr)
        self.assertNotIn('Usage:', result.stderr)
        self.assertNotIn('Usage:', result.stdout)

    def test_shellsaver_list_prints_every_builtin(self):
        result = subprocess.run(
            [str(BINARY), 'shellsaver', 'list'],
            env={**self.env, 'PISOLINO_SHELLSAVER': 'static'},
            capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        lines = result.stdout.splitlines()
        self.assertEqual(len(lines), 7)
        self.assertIn('* static: ready', lines)
        self.assertIn('  rmatrix: ready', lines)

    def test_shellsaver_list_warns_about_an_invalid_selection(self):
        result = subprocess.run(
            [str(BINARY), 'shellsaver', 'list'],
            env={**self.env, 'PISOLINO_SHELLSAVER': 'nope'},
            capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('PISOLINO_SHELLSAVER: unknown shellsaver', result.stderr)
        self.assertFalse(any(
            line.startswith('*') for line in result.stdout.splitlines()))

    def test_cmatrix_shellsaver_not_ready_falls_back_to_static(self):
        self.path_without_cmatrix()
        session = self.session(extra=('--shellsaver', 'cmatrix'))
        reason = b'shellsaver cmatrix is not ready: needs cmatrix on PATH'
        self.assertIn(reason, session.output)
        self.assertLess(session.output.find(reason),
                        session.output.find(b'READY fixture-session'))
        session.wait(b'Codex client closed')
        self.assert_wakes(session, b'\r')
        session.wait(b'Codex client closed')
        session.send(b'\x03')
        session.finish()
        self.assertEqual(bytes(session.output).count(reason), 1)

    def test_omp_shellsaver_wake_clears_stale_client_screen(self):
        session = TerminalSession(
            self.env,
            minutes='.01',
            agent='omp',
            extra=('--shellsaver', 'aquarium', '--zsh-root', str(shellsaver_root())),
        )
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        session.wait(b'\x1b[?1049h')
        session.send(b'x')
        session.wait(b'OMP_READY fake-omp-session')
        output = bytes(session.output)
        alt_exit = output.rfind(b'\x1b[?1049l')
        self.assertNotEqual(alt_exit, -1)
        clear = output.find(b'\x1b[2J', alt_exit)
        ready = output.find(b'OMP_READY fake-omp-session', alt_exit)
        self.assertNotEqual(clear, -1, 'main screen not cleared on wake')
        self.assertLess(clear, ready, 'stale main screen visible before relaunch')
        session.wait(b'Resume this session with')
        session.finish()
        self.assert_screen(session, self._testMethodName)

    def test_omp_refused_shutdown_does_not_spin(self):
        session = TerminalSession(self.env, minutes='.01', agent='omp',
                                  agent_args=('--profile', 'default'))
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')

        time.sleep(1.0)
        self.assertIsNone(session.process.poll())
        before = cpu_ticks(session.process)
        time.sleep(.5)
        delta = cpu_ticks(session.process) - before
        self.assertLess(delta, 10)

    def test_omp_submillisecond_refusal_does_not_spin(self):
        session = TerminalSession(self.env, minutes='.00001', agent='omp',
                                  agent_args=('--profile', 'default'))
        self.sessions.append(session)
        session.wait(b'OMP_READY fake-omp-session')
        time.sleep(.3)
        before = cpu_ticks(session.process)
        time.sleep(.5)
        self.assertLess(cpu_ticks(session.process) - before, 10)

    def test_bare_resume_picker_selects_saved_session_before_shellsaver_wake(self):
        self.env['FAKE_MOUSE_CLEAN_EXIT'] = '1'
        session = TerminalSession(
            self.env,
            extra=('--shellsaver', 'aquarium', '--zsh-root', str(shellsaver_root())),
            agent_args=('resume',),
        )
        self.sessions.append(session)
        session.wait(b'PICKER_READY')
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            self.assertIsNone(session.process.poll())
            session.read(.05)
        self.assertIsNone(session.process.poll())
        self.assertIn('initialize', self.daemon.methods)
        self.assertEqual(self.daemon.thread_ids, [])

        session.send(b'\n')
        session.wait(b'READY picker-selected')
        self.assertEqual(self.daemon.thread_ids, ['picker-selected'])
        children = Path(f'/proc/{session.process.pid}/task/{session.process.pid}/children').read_text().split()
        session.wait(b'\x1b[?1049h')
        output = bytes(session.output)
        shellsaver = output.index(b'\x1b[?1049h')
        for mode in (b'?1000', b'?1002', b'?1003', b'?1006'):
            enabled = b'\x1b[' + mode + b'h'
            disabled = b'\x1b[' + mode + b'l'
            self.assertIn(enabled, output)
            self.assertIn(disabled, output)
            self.assertLess(output.index(enabled), output.index(disabled))
            self.assertLess(output.index(disabled), shellsaver)
        self.assertTrue(all(not Path(f'/proc/{pid}').exists() for pid in children))

        session.send(b'x')
        session.wait(b'READY picker-selected')
        self.assertEqual(self.daemon.thread_ids, ['picker-selected', 'picker-selected'])
        session.wait(b'\x1b[?1049h')
        final_shellsaver = session.output.rfind(b'\x1b[?1049h')
        session.send(b'\x03')
        session.finish()
        self.assertGreater(
            session.output.rfind(b'\x1b[?1049l'),
            final_shellsaver,
        )

    def test_mouse_modes_reset_after_clean_client_exit(self):
        self.env['FAKE_MOUSE_CLEAN_EXIT'] = '1'
        session = TerminalSession(self.env, minutes='0')
        self.sessions.append(session)
        session.wait(b'READY fixture-session')
        session.send(b'Q')
        session.wait(b'\x1b[?1006l')
        self.assertEqual(
            mode_flags(session.output[:session.output.index(b'\x1b[?1000l')]),
            {1000, 1002, 1003, 1006},
        )
        self.assertEqual(mode_flags(session.output) & {1000, 1002, 1003, 1006, 1049}, set())
        session.finish()
        self.assert_screen(session, self._testMethodName)

    def test_mouse_modes_reset_after_abrupt_client_exit_and_shared_daemon_survives(self):
        self.env['FAKE_MOUSE_ABORT'] = '1'
        failed = TerminalSession(self.env, minutes='0')
        self.sessions.append(failed)
        failed.wait(b'\x1b[?1006l')
        self.assertIn(b'READY fixture-session', failed.output)
        failed.process.wait(timeout=8)
        while failed.read(0):
            pass
        self.assertEqual(failed.process.returncode, 1)
        failure = bytes(failed.output)
        self.assertTrue(
            b'Codex client failed' in failure or
            b'transport disconnected' in failure,
            failure,
        )
        self.assertEqual(
            mode_flags(failure[:failure.index(b'\x1b[?1000l')]),
            {1000, 1002, 1003, 1006},
        )
        self.assertEqual(mode_flags(failure) & {1000, 1002, 1003, 1006, 1049}, set())
        self.assert_screen(failed, self._testMethodName)
        self.assertEqual(termios.tcgetattr(failed.slave), failed.saved)

        self.env.pop('FAKE_MOUSE_ABORT')
        before = len(self.daemon.thread_ids)
        survivor = self.session(minutes='0')
        self.assertEqual(len(self.daemon.thread_ids), before + 1)
        self.assertEqual(self.daemon.thread_ids[-1], 'fixture-session')
        survivor.send(b'Q')
        survivor.finish()

    def test_shellsaver_wake_survives_signals_during_resume_configuration(self):
        session = self.session(extra=('--shellsaver', 'aquarium', '--zsh-root', str(shellsaver_root())))
        session.wait(b'\x1b[?1049h')
        self.daemon.config_delay = .3
        session.send(b'x')
        deadline = time.monotonic() + 4
        while len(self.daemon.config_directories) < 2 and time.monotonic() < deadline:
            session.read(.01)
        self.assertEqual(len(self.daemon.config_directories), 2)
        session.process.send_signal(signal.SIGCHLD)
        session.wait(b'READY fixture-session')
        self.assertNotIn(b'Interrupted system call', session.output)
        session.wait(b'\x1b[?1049h')
        session.send(b'\x03')
        session.finish()

    def test_supervisor_signal_restores_terminal_and_reaps_client(self):
        session = self.session(minutes='0')
        children = Path(f'/proc/{session.process.pid}/task/{session.process.pid}/children').read_text().split()
        session.process.send_signal(signal.SIGTERM)
        session.process.wait(timeout=8)
        while session.read():
            pass
        self.assertEqual(termios.tcgetattr(session.slave), session.saved)
        self.assertTrue(all(not Path(f'/proc/{pid}').exists() for pid in children))
        self.assert_screen(session, self._testMethodName)

    def test_supervisor_sighup_restores_terminal_and_reaps_client(self):
        session = self.session(minutes='0')
        children = Path(f'/proc/{session.process.pid}/task/{session.process.pid}/children').read_text().split()
        session.process.send_signal(signal.SIGHUP)
        session.process.wait(timeout=8)
        while session.read():
            pass
        self.assertEqual(session.process.returncode, 1)
        self.assertIn(b'supervisor interrupted', session.output)
        self.assertEqual(termios.tcgetattr(session.slave), session.saved)
        self.assertTrue(all(not Path(f'/proc/{pid}').exists() for pid in children))

    def test_idle_screen_sighup_restores_terminal_modes(self):
        session = self.session(minutes='.01')
        session.wait(b'Codex client closed')
        session.process.send_signal(signal.SIGHUP)
        session.process.wait(timeout=8)
        while session.read():
            pass
        self.assertEqual(session.process.returncode, 0)
        self.assertEqual(termios.tcgetattr(session.slave), session.saved)

    def test_named_permissions_are_forwarded_without_legacy_sandbox_override(self):
        self.daemon.config = {'default_permissions': 'custom'}
        session = self.session()
        session.wait(b'Codex client closed')
        self.assertEqual(self.daemon.selected_permissions[0], ('custom', None))
        session.send(b'x')
        session.wait(b'READY fixture-session')
        self.assertEqual(self.daemon.selected_permissions[1], ('custom', None))
        self.assertEqual(self.daemon.config_directories[-1], str(ROOT))

    def test_explicit_permission_options_preserve_sandbox_through_wake(self):
        self.daemon.config = {'default_permissions': 'custom'}
        self.env['FAKE_PERMISSION_PROBE'] = '1'
        for args in [
            ('--sandbox=read-only',),
            ('-c', 'sandbox_mode="read-only"'),
            ('--profile', 'custom'),
            ('--profile=custom',),
            ('-p', 'custom'),
            ('-p=custom',),
            ('-pcustom',),
        ]:
            with self.subTest(args=args):
                session = TerminalSession(self.env, minutes='.01', agent_args=args)
                self.sessions.append(session)
                try:
                    session.wait(b'READY fixture-session')
                    self.assertEqual(self.daemon.selected_permissions[-1], (None, 'read-only'))
                    session.wait(b'Codex client closed')
                    session.send(b'x')
                    session.wait(b'READY fixture-session')
                    self.assertEqual(self.daemon.selected_permissions[-1], (None, 'read-only'))
                finally:
                    session.close()
                    self.sessions.remove(session)

    def test_codex_wake_drops_permission_options(self):
        log = Path(self.directory.name) / 'codex-launches.jsonl'
        self.env['FAKE_CODEX_LAUNCH_LOG'] = str(log)
        session = TerminalSession(
            self.env,
            minutes='.01',
            agent_args=('--yolo', 'PROMPT MUST NOT REPLAY'),
        )
        self.sessions.append(session)
        session.wait(b'READY fixture-session')
        session.wait(b'Codex client closed')
        session.send(b'x')
        session.wait(b'READY fixture-session')
        session.send(b'Q')
        session.finish()
        launches = [json.loads(line) for line in log.read_text().splitlines()]
        self.assertEqual(len(launches), 2)
        self.assertIn('--yolo', launches[0])
        self.assertIn('PROMPT MUST NOT REPLAY', launches[0])
        self.assertIn('--remote', launches[0])
        wake = launches[1]
        self.assertEqual(len(wake), 6)
        self.assertEqual(wake[:4], ['resume', 'fixture-session', '-C', str(ROOT)])
        self.assertEqual(wake[4], '--remote')
        self.assertTrue(wake[5].startswith('unix://'))

    def test_codex_unmapped_option_runs_unsupervised(self):
        log = Path(self.directory.name) / 'codex-launches.jsonl'
        env = {**self.env, 'FAKE_CODEX_LAUNCH_LOG': str(log),
               'FAKE_CODEX_EXIT': '7'}
        result = self.run_with_tty_stdin(
            [str(BINARY), '--minutes', '0', '--', 'codex', '--frobnicate', 'value'],
            env,
        )
        self.assertEqual(result.returncode, 7)
        launches = [json.loads(line) for line in log.read_text().splitlines()]
        self.assertEqual(launches, [['--frobnicate', 'value']])

    def test_codex_piped_stdin_runs_unsupervised(self):
        log = Path(self.directory.name) / 'codex-piped-launches.jsonl'
        env = {**self.env, 'FAKE_CODEX_LAUNCH_LOG': str(log),
               'FAKE_CODEX_EXIT': '42', 'PISOLINO_BIN': str(BINARY)}
        wrapper = ROOT / 'shells/bash/pisolino.bash'
        result = subprocess.run(
            ['bash', '-c',
             f'source {shlex.quote(str(wrapper))}; '
             '[ "$(type -t codex)" = function ] || exit 99; '
             'codex -m gpt-5 task'],
            input=b'piped prompt\n',
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
            timeout=8,
        )
        self.assertEqual(result.returncode, 42, result.stderr)
        launches = [json.loads(line) for line in log.read_text().splitlines()]
        self.assertEqual(launches, [['-m', 'gpt-5', 'task']])
        self.assertNotIn('--remote', launches[0])

    def test_codex_yolo_skips_default_permission_injection(self):
        self.daemon.config = {'default_permissions': 'custom'}
        session = TerminalSession(self.env, minutes='.01', agent_args=('--yolo',))
        self.sessions.append(session)
        session.wait(b'READY fixture-session')
        self.assertEqual(self.daemon.selected_permissions[0], (None, None))
        session.wait(b'Codex client closed')
        session.send(b'x')
        session.wait(b'READY fixture-session')
        self.assertEqual(self.daemon.selected_permissions[1], (None, None))
        session.send(b'Q')
        session.finish()

    def test_help_boundary_and_interactive_subcommands_are_unsupervised(self):
        for index, args in enumerate([
            ('resume', '--help'),
            ('resume', '--all', '--help'),
            ('resume', '--include-non-interactive', '--help'),
            ('resume', '--last', '--help'),
            ('fork', '-h'),
            ('fork', '--all', '-h'),
            ('hello', '--help'),
            ('resume', 'fixture-session', 'prompt', '--help'),
            ('resume', 'exec', '--help'),
        ]):
            record = Path(self.directory.name) / f'argv-{index}'
            env = {
                **self.env,
                'FAKE_RECORD_ARGS': str(record),
            }
            result = self.run_with_tty_stdin(
                [
                    str(BINARY), '--minutes', '0', '--shellsaver', 'static',
                    '--', 'codex', *args,
                ],
                env,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(record.read_text()), list(args))

        record = Path(self.directory.name) / 'argv-help'
        env = {**self.env, 'FAKE_RECORD_ARGS': str(record)}
        result = self.run_with_tty_stdin(
            [
                str(BINARY), '--help', '--minutes', '0',
                '--', 'codex', 'resume', '--help',
            ],
            env,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(b'Usage: pisolino', result.stdout)
        self.assertFalse(record.exists())

    def test_supervisor_flag_errors_print_usage_without_launching_the_client(self):
        record = Path(self.directory.name) / 'argv-flags'
        env = {**self.env, 'FAKE_RECORD_ARGS': str(record)}
        for flag in ['-v', '-V', '-version', '--version']:
            result = subprocess.run(
                [str(BINARY), flag],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                env=env,
                timeout=8,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertRegex(result.stdout, rb'^pisolino@\d+\.\d+\.\d+\n$')

        for args, message in [
            (['frobnicate'], b'pisolino: unknown command: frobnicate'),
            (['--bogus', '--', 'codex'], b'pisolino: unknown option: --bogus'),
            (['-Vx'], b'pisolino: unknown option: -Vx'),
            (['--minutes'], b'pisolino: missing option value'),
        ]:
            result = subprocess.run(
                [str(BINARY), *args],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                env=env,
                timeout=8,
            )
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertIn(message, result.stderr)
            self.assertIn(b'Usage: pisolino', result.stderr)
        self.assertFalse(record.exists())

    def test_runtime_workspace_roots_are_supervised_without_hibernation(self):
        self.daemon.runtime_environments = [{
            'cwd': str(ROOT),
            'environmentId': 'fixture',
            'runtimeWorkspaceRoots': ['/tmp/a', '/tmp/b'],
        }]
        session = self.session()
        deadline = time.monotonic() + 1.5
        while time.monotonic() < deadline:
            session.read(.05)
        self.assertNotIn(b'Codex client closed', session.output)
        session.send(b'Q')
        session.finish()

    def test_multiple_workspace_roots_are_supervised_without_hibernation(self):
        self.daemon.config = {'workspace_roots': ['/tmp/a', '/tmp/b']}
        session = self.session()
        deadline = time.monotonic() + 1.5
        while time.monotonic() < deadline:
            session.read(.05)
        self.assertNotIn(b'Codex client closed', session.output)
        session.send(b'Q')
        session.finish()


    def claude_session(self, minutes='.01', agent_args=(), extra=()):
        session = TerminalSession(self.env, minutes=minutes, agent='claude',
                                  extra=extra, agent_args=agent_args)
        self.sessions.append(session)
        session.wait(b'CLAUDE_READY fake-claude-session')
        return session

    def claude_quiet(self, session, seconds=1.5):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            session.read(.05)
        self.assertNotIn(b'Claude client closed', session.output)
        self.assertIsNone(session.process.poll())

    def claude_exit(self, session):
        session.send(b'\x03')
        time.sleep(.1)
        session.send(b'\x03')
        session.finish()

    def wait_until(self, predicate, seconds=5):
        deadline = time.monotonic() + seconds
        while not predicate() and time.monotonic() < deadline:
            time.sleep(.01)
        return predicate()

    def test_claude_hibernates_after_completed_turn_and_resumes_exact_session_without_prompt(self):
        record = Path(self.directory.name) / 'claude-argv.json'
        self.env['FAKE_CLAUDE_RECORD_ARGS'] = str(record)
        session = self.claude_session(
            agent_args=('--model', 'sonnet', 'PROMPT MUST NOT REPLAY'))
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.wait(b'Claude client closed')
        session.send(b'x')
        session.wait(b'CLAUDE_READY fake-claude-session')
        argv = json.loads(record.read_text())
        self.assertEqual(argv[:4], ['--resume', 'fake-claude-session', '--model', 'sonnet'])
        self.assertNotIn('PROMPT MUST NOT REPLAY', argv)
        self.assertEqual(argv[-2], '--settings')
        hooks = json.loads(argv[-1])['hooks']
        self.assertEqual(set(hooks), {'SessionStart', 'UserPromptSubmit', 'Stop',
                                      'StopFailure', 'SessionEnd', 'Notification'})
        self.assertEqual(hooks['Notification'][0]['matcher'], 'idle_prompt')
        self.claude_exit(session)

    def test_claude_without_saved_history_never_hibernates(self):
        session = self.claude_session()
        self.claude_quiet(session)
        self.claude_exit(session)

    def test_claude_active_turn_blocks_hibernation(self):
        session = self.claude_session()
        session.send(b'B')
        self.claude_quiet(session)
        session.wait(b'CLAUDE_DONE')
        session.wait(b'Claude client closed')
        session.send(b'x')
        session.wait(b'CLAUDE_READY fake-claude-session')
        self.claude_exit(session)

    def test_claude_background_tasks_at_stop_block_hibernation(self):
        self.env['FAKE_CLAUDE_BG'] = '1'
        session = self.claude_session()
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        self.claude_quiet(session)
        self.claude_exit(session)

    def test_claude_idle_prompt_after_a_completed_turn_does_not_hibernate(self):
        session = self.claude_session(minutes='.01')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.send(b'I')
        session.wait(b'CLAUDE_DONE')
        self.claude_quiet(session, 2.5)
        self.claude_exit(session)

    def test_claude_idle_prompt_never_proves_saved_history(self):
        debug = Path(self.directory.name) / 'idle-prompt-debug.log'
        self.env['PISOLINO_DEBUG'] = str(debug)
        session = self.claude_session()
        session.send(b'I')
        session.wait(b'CLAUDE_DONE')
        self.claude_quiet(session)
        diagnostics = debug.read_bytes()
        self.assertRegex(
            diagnostics,
            rb'turn=true completed=false[\s\S]*turn=false completed=false')
        self.assertNotIn(b'completed=true', diagnostics)
        self.claude_exit(session)

    def test_claude_recent_transcript_write_blocks_hibernation(self):
        self.env['FAKE_CLAUDE_FRESH_TRANSCRIPT'] = '1'
        session = self.claude_session()
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        self.claude_quiet(session)
        self.claude_exit(session)

    def test_claude_draft_does_not_block_hibernation(self):
        session = self.claude_session()
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.send(b'unsent draft')
        session.wait(b'Claude client closed')
        session.send(b'x')
        session.wait(b'CLAUDE_READY fake-claude-session')
        self.claude_exit(session)

    def test_claude_worktree_launch_is_supervised_without_hibernation(self):
        session = self.claude_session(agent_args=('-w', 'x'))
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        self.claude_quiet(session)
        self.claude_exit(session)

    def test_claude_user_settings_flag_is_preserved(self):
        record = Path(self.directory.name) / 'claude-settings-argv.json'
        self.env['FAKE_CLAUDE_RECORD_ARGS'] = str(record)
        session = self.claude_session(agent_args=('--settings', '{}'))
        argv = json.loads(record.read_text())
        self.assertEqual(argv.count('--settings'), 1)
        self.assertEqual(argv[:2], ['--settings', '{}'])
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        self.claude_quiet(session)
        self.claude_exit(session)

    def test_claude_clean_exit_prints_one_exact_resume_hint(self):
        session = self.claude_session(minutes='0', agent_args=('--model', 'sonnet'))
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.send(b'\x03')
        time.sleep(.1)
        session.send(b'\x03')
        session.finish()
        self.assertEqual(bytes(session.output).count(b'Resume this session with'), 1)
        self.assertIn(
            b"claude '--resume' 'fake-claude-session' '--model' 'sonnet'",
            session.output)
        self.assert_screen(session, self._testMethodName)

    def test_claude_exit_without_saved_history_prints_no_resume_hint(self):
        session = self.claude_session(minutes='0')
        session.send(b'\x03')
        time.sleep(.1)
        session.send(b'\x03')
        session.finish()
        self.assertNotIn(b'Resume this session with', session.output)

    def test_claude_hibernated_ctrl_c_prints_resume_hint(self):
        session = self.claude_session(minutes='.01')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.wait(b'Claude client closed')
        session.send(b'\x03')
        session.finish()
        self.assertIn(b"claude '--resume' 'fake-claude-session'", session.output)
        self.assert_screen(session, self._testMethodName)

    def test_claude_bare_mode_is_supervised_without_hibernation(self):
        session = self.claude_session(agent_args=('--bare',))
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        self.claude_quiet(session)
        self.claude_exit(session)

    def test_claude_clear_resets_saved_history_even_if_stop_follows(self):
        self.env['FAKE_CLAUDE_CLEAR_TRANSCRIPT'] = '1'
        session = self.claude_session(minutes='.02')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.send(b'C')
        session.wait(b'CLAUDE_CLEARED')
        deadline = time.monotonic() + 2.5
        while time.monotonic() < deadline:
            session.read(.05)
        self.assertNotIn(b'Claude client closed', session.output)
        self.claude_exit(session)

    def test_codex_debug_file_target_keeps_diagnostics_out_of_the_tui(self):
        debug = Path(self.directory.name) / 'codex-debug.log'
        self.env['PISOLINO_DEBUG'] = str(debug)
        session = self.session(minutes='0')
        session.send(b'X')
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            session.read(.05)
            if b'dropped Codex connection ' in debug.read_bytes():
                break
        self.assertIn(b'dropped Codex connection ', debug.read_bytes())
        time.sleep(.3)
        while session.read():
            pass
        self.assertNotIn(b'pisolino debug:', session.output)

    def test_debug_file_target_keeps_diagnostics_out_of_the_tui(self):
        debug = Path(self.directory.name) / 'pisolino-debug.log'
        self.env['PISOLINO_DEBUG'] = str(debug)
        session = self.claude_session(minutes='0')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        self.claude_exit(session)
        self.assertIn(b'pisolino debug: Claude state=', debug.read_bytes())
        self.assertNotIn(b'pisolino debug:', session.output)

    def test_debug_flag_leaves_a_terminal_stderr_untouched(self):
        self.env['PISOLINO_DEBUG'] = '1'
        session = self.claude_session(minutes='0')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        self.claude_exit(session)
        self.assertNotIn(b'pisolino debug:', session.output)

    def test_debug_flag_prints_to_a_redirected_stderr(self):
        session = TerminalSession({**self.env, 'PISOLINO_DEBUG': '1'}, minutes='0',
                                  agent='claude', stderr=subprocess.PIPE)
        self.sessions.append(session)
        session.wait(b'CLAUDE_READY fake-claude-session')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.send(b'\x03')
        time.sleep(.1)
        session.send(b'\x03')
        session.finish()
        self.assertIn(b'pisolino debug: Claude state=', session.process.stderr.read())
        self.assertNotIn(b'pisolino debug:', session.output)

    def test_claude_exit_130_after_double_ctrl_c_is_a_clean_user_exit(self):
        self.env['FAKE_CLAUDE_EXIT_CODE'] = '130'
        session = self.claude_session(minutes='0')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.send(b'\x03')
        time.sleep(.1)
        session.send(b'\x03')
        session.finish()
        self.assertNotIn(b'client failed', session.output)
        self.assertIn(b"claude '--resume' 'fake-claude-session'", session.output)

    def test_claude_shutdown_with_exit_130_still_hibernates(self):
        self.env['FAKE_CLAUDE_EXIT_CODE'] = '130'
        session = self.claude_session(minutes='.01')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.wait(b'Claude client closed')
        session.send(b'\x03')
        session.finish()

    def test_claude_exit_130_long_after_ctrl_c_is_a_client_failure(self):
        self.env['FAKE_CLAUDE_EXIT_AFTER'] = '2.5'
        session = self.claude_session(minutes='0')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.send(b'\x03')
        session.wait(b'Press Ctrl-C again to exit')
        session.process.wait(timeout=8)
        while session.read():
            pass
        self.assertEqual(session.process.returncode, 1)
        output = bytes(session.output)
        hint = output.find(b'Resume this session with')
        failure = output.find(b'pisolino: Claude client failed: exit status: 130')
        self.assertGreaterEqual(hint, 0)
        self.assertGreater(failure, hint)

    def test_claude_unexplained_exit_130_is_a_client_failure(self):
        self.env['FAKE_CLAUDE_CRASH_130'] = '1'
        session = self.claude_session(minutes='0')
        session.process.wait(timeout=8)
        while session.read():
            pass
        self.assertEqual(session.process.returncode, 1)
        self.assertIn(b'Claude client failed: exit status: 130', session.output)
        self.assertNotIn(b'Resume this session with', session.output)

    def test_claude_shellsaver_idle_screen_ctrl_c_exits(self):
        session = self.claude_session(
            minutes='.01',
            extra=('--shellsaver', 'aquarium', '--zsh-root', str(shellsaver_root())))
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.wait(b'\x1b[?1049h')
        session.send(b'\x03')
        session.finish()
        self.assert_screen(session, self._testMethodName)

    def test_claude_unsupervised_launch_preserves_argv_exit_code_and_streams(self):
        cases = [
            (('--version',), 0, b'2.1.311 (Claude Code)\n'),
            (('-p', 'hello'), 0, b'CLAUDE_READY fake-claude-session\r\n'),
            (('mcp', 'list'), 0, b'CLAUDE_READY fake-claude-session\r\n'),
            (('--model', 'sonnet'), 0, b'CLAUDE_READY fake-claude-session\r\n'),
            (('--resume', 'missing-session'), 1,
             b'No conversation found with session ID: missing-session\n'),
        ]
        for index, (args, status, output) in enumerate(cases):
            with self.subTest(args=args):
                record = Path(self.directory.name) / f'claude-unsupervised-{index}.json'
                env = {**self.env, 'FAKE_CLAUDE_RECORD_ARGS': str(record)}
                result = subprocess.run(
                    [str(BINARY), '--minutes', '0', '--shellsaver', 'static',
                     '--', 'claude', *args],
                    stdin=subprocess.DEVNULL,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    env=env,
                    timeout=8,
                )
                self.assertEqual(result.returncode, status, result.stderr)
                self.assertEqual(json.loads(record.read_text()), list(args))
                self.assertEqual(result.stdout, output)
                self.assertEqual(result.stderr, b'')
                self.assertNotIn(b'pisolino', result.stdout + result.stderr)

    def test_claude_multi_cycle_wake_uses_a_fresh_socket_and_leaves_no_temp_dirs(self):
        baseline = claude_socket_dirs(self.directory.name)
        session = self.claude_session(minutes='.01')
        seen = []
        for cycle in range(4):
            if cycle:
                session.send(b'x')
                session.wait(b'CLAUDE_READY fake-claude-session')
            current = claude_socket_dirs(self.directory.name) - baseline
            self.assertEqual(len(current), 1, current)
            directory = current.pop()
            self.assertTrue((directory / 'hook.sock').is_socket(), directory)
            seen.append(directory)
            session.send(b'P')
            session.wait(b'CLAUDE_DONE')
            session.wait(b'Claude client closed')
            self.assertTrue(
                self.wait_until(lambda: not (claude_socket_dirs(self.directory.name) - baseline)),
                claude_socket_dirs(self.directory.name) - baseline)
        self.assertEqual(len(set(seen)), 4)
        self.claude_exit(session)
        self.assertTrue(self.wait_until(lambda: not (claude_socket_dirs(self.directory.name) - baseline)),
                        claude_socket_dirs(self.directory.name) - baseline)

    def test_claude_unanswered_exit_cancels_automatic_resume_and_reaps_client(self):
        self.env['FAKE_CLAUDE_IGNORE_EXIT'] = '1'
        baseline = claude_socket_dirs(self.directory.name)
        session = self.claude_session(minutes='.01')
        children = Path(
            f'/proc/{session.process.pid}/task/{session.process.pid}/children'
        ).read_text().split()
        self.assertEqual(len(children), 1)
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        started = time.monotonic()
        session.wait(b'automatic resume cancelled', seconds=15)
        self.assertGreaterEqual(time.monotonic() - started, 5)
        session.process.wait(timeout=8)
        while session.read():
            pass
        self.assertEqual(session.process.returncode, 1)
        self.assertNotIn(b'Claude client closed', session.output)
        output = bytes(session.output)
        hint = output.find(b'Resume this session with')
        cancelled = output.find(b'pisolino: Claude did not exit normally')
        self.assertGreaterEqual(hint, 0)
        self.assertGreater(cancelled, hint)
        self.assertEqual(termios.tcgetattr(session.slave), session.saved)
        self.assertTrue(all(not Path(f'/proc/{pid}').exists() for pid in children))
        self.assertEqual(claude_socket_dirs(self.directory.name) - baseline, set())

    def test_claude_sigterm_reaps_client_and_removes_socket_directory(self):
        baseline = claude_socket_dirs(self.directory.name)
        session = self.claude_session(minutes='0')
        children = Path(
            f'/proc/{session.process.pid}/task/{session.process.pid}/children'
        ).read_text().split()
        self.assertEqual(len(children), 1)
        self.assertEqual(len(claude_socket_dirs(self.directory.name) - baseline), 1)
        session.process.send_signal(signal.SIGTERM)
        session.process.wait(timeout=8)
        while session.read():
            pass
        self.assertEqual(session.process.returncode, 1)
        self.assertIn(b'supervisor interrupted', session.output)
        self.assertEqual(termios.tcgetattr(session.slave), session.saved)
        self.assertTrue(all(not Path(f'/proc/{pid}').exists() for pid in children))
        self.assertTrue(self.wait_until(lambda: not (claude_socket_dirs(self.directory.name) - baseline)),
                        claude_socket_dirs(self.directory.name) - baseline)

    def test_claude_never_modifies_the_claude_config_directory(self):
        config_dir = Path(self.directory.name) / 'claude-config'
        (config_dir / 'nested').mkdir(parents=True)
        (config_dir / 'settings.json').write_text('{"theme": "dark"}\n')
        (config_dir / 'nested' / 'state.bin').write_bytes(b'\x00\x01state')
        self.env['CLAUDE_CONFIG_DIR'] = str(config_dir)
        before = tree_snapshot(config_dir)
        session = self.claude_session(minutes='.01')
        session.send(b'P')
        session.wait(b'CLAUDE_DONE')
        session.wait(b'Claude client closed')
        session.send(b'x')
        session.wait(b'CLAUDE_READY fake-claude-session')
        self.claude_exit(session)
        self.assertEqual(tree_snapshot(config_dir), before)


if __name__ == '__main__':
    if '--update-golden' in sys.argv:
        sys.argv.remove('--update-golden')
        UPDATE_GOLDEN = True
    unittest.main(verbosity=2)
