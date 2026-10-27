"""Release-only fake-daemon workload for supervisor memory regression."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import threading
import tempfile
import time

import fixtures
import pty_harness
import ws

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / 'target/release/pisolino'
SOCKET_RELATIVE = 'app-server-control/app-server-control.sock'
CATALOG_COUNT = 33_000
CATALOG_BYTES = 13_992_054
CYCLE_IDLE_MINUTES = '0.1'
FRAME_LIMIT = 64 * 1024 * 1024
LARGE_FIELD_BYTES = 2 * 1024 * 1024
LARGE_ATTACHMENT_SHA256 = hashlib.sha256(
    b'A' * LARGE_FIELD_BYTES).hexdigest()
LARGE_INITIAL_TEXT_SHA256 = hashlib.sha256(
    b'T' * LARGE_FIELD_BYTES).hexdigest()
EXPECTED_UNKNOWN = {
    'field': ['preserve', 7],
    'nested': {'marker': 'keep-this'},
}
EXPECTED_REORDER_UNKNOWN = {'attachments': ['keep', 3]}
HISTORY_TURNS = 33_000
HISTORY_CONTENT = 'history-' + ('x' * 240)
COMMAND_OUTPUT = 'output-' + ('x' * 4_000_000)


def history_metrics():
    encoded = json.dumps([
        {'role': 'user', 'content': HISTORY_CONTENT}
    ] * HISTORY_TURNS).encode()
    return len(encoded), hashlib.sha256(encoded).hexdigest()


def command_output_metrics():
    return len(COMMAND_OUTPUT), hashlib.sha256(COMMAND_OUTPUT.encode()).hexdigest()


def catalog_bytes():
    entry = {
        'name': 'synthetic_tool',
        'description': 'x' * 240,
        'inputSchema': {
            'type': 'object',
            'properties': {'arg': {'type': 'string', 'description': 'x' * 40}},
        },
    }
    return json.dumps({
        'method': 'synthetic/catalog',
        'params': {'tools': [entry] * CATALOG_COUNT},
    }).encode()

def large_initial_request_matches(params):
    attachments = params.get('attachments')
    initial_input = params.get('input')
    if not (
            isinstance(attachments, list) and len(attachments) == 1 and
            isinstance(attachments[0], dict) and
            attachments[0].get('name') == 'fixture' and
            isinstance(initial_input, list) and len(initial_input) == 1 and
            isinstance(initial_input[0], dict) and
            initial_input[0].get('type') == 'text'):
        return False
    attachment = attachments[0].get('bytes')
    text = initial_input[0].get('text')
    return (
        isinstance(attachment, str) and
        len(attachment) == LARGE_FIELD_BYTES and
        hashlib.sha256(attachment.encode()).hexdigest() == LARGE_ATTACHMENT_SHA256 and
        isinstance(text, str) and
        len(text) == LARGE_FIELD_BYTES and
        hashlib.sha256(text.encode()).hexdigest() == LARGE_INITIAL_TEXT_SHA256 and
        params.get('unknown') == EXPECTED_UNKNOWN)


class CatalogDaemon:
    def __init__(self, root, payload, repeat=1, fragmented=False,
                 history=False, command_output=False, attachments=False,
                 reorder=False):
        self.path = root / SOCKET_RELATIVE
        self.path.parent.mkdir(parents=True)
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind(str(self.path))
        self.listener.listen()
        self.payload = payload
        self.repeat = repeat
        self.fragmented = fragmented
        self.history = history
        self.command_output = command_output
        self.attachments = attachments
        self.reorder = reorder
        self.sent = 0
        self.sent_event = threading.Event()
        self.lifecycle_checks = []
        self.closed = False

    def start(self):
        import threading
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        while not self.closed:
            try:
                stream, _ = self.listener.accept()
            except OSError:
                return
            import threading
            threading.Thread(target=self.serve, args=(stream,), daemon=True).start()

    def serve(self, stream):
        try:
            ws.accept(stream)
            while True:
                opcode, payload = ws.receive(stream, max_frame=FRAME_LIMIT)
                if opcode == 8:
                    return
                if opcode == 9:
                    ws.send(stream, payload, opcode=10)
                    continue
                if opcode == 10:
                    continue
                message = json.loads(payload)
                method = message.get('method')
                if method == 'initialize':
                    ws.send(stream, {'id': message['id'], 'result': {}})
                elif method == 'config/read':
                    ws.send(stream, {'id': message['id'], 'result': {
                        'config': {'default_permissions': 'custom'},
                    }})
                elif method in ('thread/start', 'thread/resume'):
                    params = message['params']
                    target = params.get('threadId', 'fixture-session')
                    unknown_ok = (
                        message.get('unknown') == EXPECTED_REORDER_UNKNOWN
                        if self.reorder else 'unknown' not in message)
                    self.lifecycle_checks.append({
                        'target': params.get('threadId') == 'fixture-session',
                        'permissions': params.get('permissions') == 'custom',
                        'sandbox': params.get('sandbox') is None,
                        'attachment': (
                            not self.attachments or
                            large_initial_request_matches(params)),
                        'unknown': unknown_ok,
                    })
                    thread = {
                        'id': target,
                        'path': str(ROOT / 'Cargo.toml'),
                        'status': {'type': 'idle'},
                    }
                    if self.history:
                        thread['turns'] = [
                            {'role': 'user', 'content': HISTORY_CONTENT}
                        ] * HISTORY_TURNS
                    ws.send(stream, {'id': message['id'], 'result': {
                        'cwd': str(ROOT), 'thread': thread,
                    }})
                    for _ in range(self.repeat):
                        if self.fragmented:
                            ws.send_fragmented(stream, self.payload, ping_every=8)
                        else:
                            ws.send(stream, self.payload)
                        self.sent += 1
                        self.sent_event.set()
                    if self.command_output:
                        item = {
                            'type': 'commandExecution', 'id': 'fixture-command',
                            'status': 'completed', 'exitCode': 0,
                            'aggregatedOutput': COMMAND_OUTPUT,
                        }
                        ws.send(stream, {'method': 'item/started',
                                         'params': {'threadId': target, 'item': item}})
                        ws.send(stream, {'method': 'item/completed',
                                         'params': {'threadId': target, 'item': item}})
                elif method == 'synthetic/request':
                    if self.fragmented:
                        ws.send_fragmented(stream, self.payload, ping_every=8)
                    else:
                        ws.send(stream, self.payload)
                    self.sent += 1
                    self.sent_event.set()
        except (EOFError, OSError):
            pass
        finally:
            stream.close()

    def wait_sent(self, count, timeout=30):
        deadline = time.monotonic() + timeout
        while self.sent < count:
            remaining = max(0, deadline - time.monotonic())
            if not self.sent_event.wait(remaining):
                return False
            self.sent_event.clear()
        return True

    def close(self):
        self.closed = True
        self.listener.close()


def proc_memory(pid):
    values = {}
    for line in Path(f'/proc/{pid}/status').read_text().splitlines():
        key, _, value = line.partition(':')
        if key in ('VmRSS', 'VmHWM'):
            values[key] = int(value.split()[0]) * 1024
    return values


def proc_children(pid):
    return [
        int(child)
        for child in Path(f'/proc/{pid}/task/{pid}/children').read_text().split()
    ]


def wait_for_no_children(session, seconds):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        session.read()
        if not proc_children(session.process.pid):
            return
    raise AssertionError(
        f'owned client remains; children={proc_children(session.process.pid)}, '
        f'output={bytes(session.output[-2000:])!r}')


def print_memory(prefix, sample):
    print(f'{prefix}_RSS_BYTES={sample["VmRSS"]}')
    print(f'{prefix}_RSS_MB={sample["VmRSS"] / 1_000_000:.6f}')
    print(f'{prefix}_PEAK_RSS_BYTES={sample["VmHWM"]}')
    print(f'{prefix}_PEAK_RSS_MB={sample["VmHWM"] / 1_000_000:.6f}')


def proc_cpu(pid):
    fields = Path(f'/proc/{pid}/stat').read_text().split()
    ticks = int(fields[13]) + int(fields[14])
    return ticks / os.sysconf(os.sysconf_names['SC_CLK_TCK'])
def drain_session(session):
    while True:
        before = len(session.output)
        session.read(0)
        if len(session.output) == before:
            return


def wait_for_marker_count(session, marker, count, seconds, start=0):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        session.read()
        if bytes(session.output[start:]).count(marker) >= count:
            return
    raise AssertionError(
        f'missing {count} occurrences of {marker!r}; '
        f'exit={session.process.poll()}, output={bytes(session.output[-2000:])!r}')

def state_diagnostics(output, start=0):
    marker = b'pisolino debug: state='
    states = []
    for line in bytes(output[start:]).splitlines():
        position = line.find(marker)
        if position < 0:
            continue
        suffix = line[position + len(marker):]
        if not suffix:
            continue
        value = suffix.split(None, 1)[0]
        states.append(value.decode())
    return states


def wait_for_latest_state(session, debug_log, expected, seconds, start=0, minimum=1):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        session.read()
        states = state_diagnostics(debug_log.read_bytes(), start)
        if len(states) >= minimum and states[-1] == expected:
            return
    raise AssertionError(
        f'missing latest state {expected!r}; '
        f'exit={session.process.poll()}, states={state_diagnostics(debug_log.read_bytes(), start)!r}, '
        f'output={bytes(session.output[-2000:])!r}')




def run():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--repeat', type=int, default=1,
                        help='catalog messages sent per client lifecycle')
    parser.add_argument('--cycles', type=int, default=0,
                        help='workload/hibernate cycles; zero keeps the one-shot default')
    parser.add_argument('--fragmented', action='store_true',
                        help='fragment catalogs and interleave ping frames')
    parser.add_argument('--history', action='store_true',
                        help='include a large resumed thread history')
    parser.add_argument('--command-output', action='store_true',
                        help='include large command completion output')
    parser.add_argument('--reorder', action='store_true',
                        help='send initial request with arbitrary field ordering')
    parser.add_argument('--resume', action='store_true',
                        help='exercise the resume path')
    parser.add_argument('--attachments', action='store_true',
                        help='send initial attachment fields and verify permissions')
    parser.add_argument('--stall', action='store_true',
                        help='pause client reads while a second catalog is sent')
    options = parser.parse_args()
    if options.cycles < 0:
        parser.error('--cycles must be nonnegative')
    payload = catalog_bytes()
    if len(payload) != CATALOG_BYTES:
        raise SystemExit(f'catalog size changed: {len(payload)} != {CATALOG_BYTES}')
    digest = hashlib.sha256(payload).hexdigest()
    history_length, history_digest = (
        history_metrics() if options.history else (0, ''))
    output_length, output_digest = (
        command_output_metrics() if options.command_output else (0, ''))
    with tempfile.TemporaryDirectory(prefix='pisolino-memory-') as name:
        root = Path(name)
        debug_log = root / 'pisolino-debug.log'
        daemon = CatalogDaemon(
            root, payload, options.repeat, options.fragmented, options.history,
            options.command_output, options.attachments, options.reorder)
        daemon.start()
        env = {
            **os.environ,
            'CODEX_HOME': str(root),
            'HOME': str(root),
            'TERM': 'xterm-256color',
            **fixtures.launch_env(root / 'fixtures'),
            'PISOLINO_DEBUG': str(debug_log),
            'FAKE_MAX_FRAME': str(FRAME_LIMIT),
            'FAKE_EXPECT_CATALOG_BYTES': str(len(payload)),
            'FAKE_EXPECT_CATALOG_SHA256': digest,
            'FAKE_EXPECT_CATALOG_COUNT': str(options.repeat),
            'FAKE_EXPECT_TARGET': 'fixture-session',
            'FAKE_ATTACHMENTS': '1' if options.attachments else '',
            'FAKE_REORDER': '1' if options.reorder else '',
            'FAKE_EXPECT_HISTORY': '1' if options.history else '',
            'FAKE_EXPECT_HISTORY_LENGTH': str(history_length),
            'FAKE_EXPECT_HISTORY_SHA256': history_digest,
            'FAKE_EXPECT_COMMAND': '1' if options.command_output else '',
            'FAKE_EXPECT_OUTPUT_LENGTH': str(output_length),
            'FAKE_EXPECT_OUTPUT_SHA256': output_digest,
            'FAKE_STALL_READER': '1' if options.stall else '',
        }
        lifecycles = options.cycles or 1
        minutes = CYCLE_IDLE_MINUTES if options.cycles else '0'
        session = pty_harness.TerminalSession(
            env, minutes=minutes,
            agent_args=('resume', 'fixture-session') if options.resume else ())
        started = time.monotonic()
        reports = []
        output_start = 0
        debug_start = 0
        try:
            for cycle in range(lifecycles):
                wait_for_marker_count(
                    session, b'CATALOG_OK', options.repeat, 30, output_start)
                if options.command_output:
                    wait_for_marker_count(session, b'COMMAND_OK', 1, 30, output_start)
                wait_for_marker_count(
                    session, b'READY fixture-session', 1, 15, output_start)
                if options.stall:
                    drain_session(session)
                    before = daemon.sent
                    stall_start = len(session.output)
                    session.send(b'S')
                    if not daemon.wait_sent(before + 1):
                        raise AssertionError('stalled catalog was not sent')
                    wait_for_marker_count(session, b'CATALOG_OK', 1, 30, stall_start)
                wait_for_latest_state(
                    session, debug_log, 'Idle', 15, debug_start,
                    minimum=3 if options.command_output else 1)

                settled = proc_memory(session.process.pid)
                if settled['VmRSS'] > 5_000_000:
                    raise AssertionError(
                        f'cycle {cycle + 1} settled RSS {settled["VmRSS"]} > 5000000')
                if settled['VmHWM'] > 35_000_000:
                    raise AssertionError(
                        f'cycle {cycle + 1} peak RSS {settled["VmHWM"]} > 35000000')
                hibernated = None
                if options.cycles:
                    drain_session(session)
                    hibernate_start = len(session.output)
                    wait_for_marker_count(
                        session, b'Codex client closed', 1, 30, hibernate_start)
                    wait_for_no_children(session, 5)
                    hibernated = proc_memory(session.process.pid)
                    if hibernated['VmRSS'] > 5_000_000:
                        raise AssertionError(
                            f'cycle {cycle + 1} hibernated RSS '
                            f'{hibernated["VmRSS"]} > 5000000')
                    if hibernated['VmHWM'] > 35_000_000:
                        raise AssertionError(
                            f'cycle {cycle + 1} peak RSS '
                            f'{hibernated["VmHWM"]} > 35000000')
                reports.append({
                    'settled': settled,
                    'hibernated': hibernated,
                    'cpu': proc_cpu(session.process.pid),
                    'elapsed': time.monotonic() - started,
                })
                if options.cycles and cycle + 1 < lifecycles:
                    drain_session(session)
                    output_start = len(session.output)
                    debug_start = len(debug_log.read_bytes())
                    session.send(b'x')

            if len(daemon.lifecycle_checks) != lifecycles:
                raise AssertionError(
                    f'expected {lifecycles} lifecycle requests, '
                    f'got {len(daemon.lifecycle_checks)}')
            for number, checks in enumerate(daemon.lifecycle_checks, 1):
                if not checks['target']:
                    raise AssertionError(f'cycle {number} target changed')
                if not checks['permissions']:
                    raise AssertionError(
                        f'cycle {number} permission profile was not injected')
                if not checks['sandbox']:
                    raise AssertionError(
                        f'cycle {number} sandbox selection was not preserved')
                if not checks['unknown']:
                    raise AssertionError(
                        f'cycle {number} unknown request fields changed')
                if options.attachments and not checks['attachment']:
                    raise AssertionError(
                        f'cycle {number} large initial attachments/text '
                        'were not preserved')
            permission_ok = all(checks['permissions'] for checks in daemon.lifecycle_checks)
            sandbox_ok = all(checks['sandbox'] for checks in daemon.lifecycle_checks)
            attachment_ok = (
                bool(options.attachments) and
                all(checks['attachment'] for checks in daemon.lifecycle_checks))
            for number, report in enumerate(reports, 1):
                print_memory(f'CYCLE_{number}_SETTLED', report['settled'])
                if report['hibernated'] is not None:
                    print_memory(f'CYCLE_{number}_HIBERNATED', report['hibernated'])
                print(f'CYCLE_{number}_CPU_SECONDS={report["cpu"]:.6f}')
                print(f'CYCLE_{number}_ELAPSED_SECONDS={report["elapsed"]:.6f}')
            settled = reports[-1]['settled']
            peak = max(
                sample['VmHWM']
                for report in reports
                for sample in (report['settled'], report['hibernated'])
                if sample is not None
            )
            cpu = reports[-1]['cpu']
            elapsed = reports[-1]['elapsed']
            print(f'PERMISSIONS_OK={int(permission_ok)}')
            print(f'ATTACHMENTS_OK={int(attachment_ok)}')
            print(f'SANDBOX_OK={int(sandbox_ok)}')
            print(f'CATALOG_BYTES={len(payload)}')
            print(f'CATALOG_SHA256={digest}')
            print(f'CATALOG_MESSAGES={daemon.sent}')
            print(f'RSS_BYTES={settled["VmRSS"]}')
            print(f'RSS_MB={settled["VmRSS"] / 1_000_000:.6f}')
            print(f'PEAK_RSS_BYTES={peak}')
            print(f'PEAK_RSS_MB={peak / 1_000_000:.6f}')
            print(f'CPU_SECONDS={cpu:.6f}')
            print(f'ELAPSED_SECONDS={elapsed:.6f}')
            if options.cycles:
                session.send(b'\x03')
            else:
                session.send(b'Q')
            session.finish()
        finally:
            session.close()
            daemon.close()


if __name__ == '__main__':
    run()
