"""Measure several idle supervisors using existing, saved test conversations."""
import argparse
import json
import os
from pathlib import Path
import socket
import struct
import time

from pty_harness import TerminalSession
import ws


def usage(pid):
    fields = {}
    for line in Path(f'/proc/{pid}/smaps_rollup').read_text().splitlines():
        if line.startswith(('Rss:', 'Pss:')):
            key, number, _ = line.split()
            fields[key[:-1]] = int(number)
    fields['threads'] = len(list(Path(f'/proc/{pid}/task').iterdir()))
    fields['fds'] = len(list(Path(f'/proc/{pid}/fd').iterdir()))
    fields['children'] = Path(f'/proc/{pid}/task/{pid}/children').read_text().split()
    fields['process'] = Path(f'/proc/{pid}/comm').read_text().strip()
    return fields


def descendants(pid):
    found = []
    try:
        children = Path(f'/proc/{pid}/task/{pid}/children').read_text().split()
    except FileNotFoundError:
        return found
    for child in children:
        try:
            found.append(usage(int(child)))
            found.extend(descendants(int(child)))
        except FileNotFoundError:
            pass
    return found


parser = argparse.ArgumentParser()
parser.add_argument('--count', type=int, default=3)
parser.add_argument('--cwd', default=str(Path.cwd()))
parser.add_argument('--shellsaver', action='store_true')
parser.add_argument('--sessions', nargs='+', help='explicit saved verification conversation IDs')
options = parser.parse_args()
home = Path(os.environ.get('CODEX_HOME', str(Path.home() / '.codex')))
upstream = home / 'app-server-control/app-server-control.sock'
observer = ws.connect(str(upstream))
daemon_pid = struct.unpack('3i', observer.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[0]
ws.send(observer, {'id': 1, 'method': 'initialize', 'params': {'clientInfo': {'name': 'agent-idle-bench', 'version': '0.1'}}}, masked=True)
ws.receive(observer)
ws.send(observer, {'method': 'initialized'}, masked=True)
ws.send(observer, {'id': 2, 'method': 'thread/list', 'params': {'cwd': options.cwd,
         'searchTerm': 'Reply with exactly OK', 'limit': 20}}, masked=True)
while True:
    _, payload = ws.receive(observer)
    reply = json.loads(payload)
    if reply.get('id') == 2:
        break
sessions = options.sessions or [thread['id'] for thread in reply['result']['data']]
if options.sessions:
    options.count = len(sessions)
if len(sessions) < options.count:
    raise SystemExit(f'need {options.count} saved verification conversations; found {len(sessions)}')
observer.close()
running = []
try:
    for target in sessions[:options.count]:
        running.append(TerminalSession({**os.environ, 'TERM': 'xterm-256color'}, minutes='.4',
                       extra=(('--shellsaver', 'true', '--zsh-root', str(Path(__file__).resolve().parents[2] / 'ohmyzsh')) if options.shellsaver else ()),
                       agent_args=('resume', target, '--no-alt-screen', '-C', options.cwd)))
    deadline = time.monotonic() + 90
    marker = b'\x1b[?1049h' if options.shellsaver else b'Codex client closed'
    while not all(marker in session.output for session in running):
        for session in running:
            before = len(session.output)
            session.read(.01)
            data = bytes(session.output[before:])
            if b'\x1b[6n' in data:
                session.send(b'\x1b[1;1R')
            if b'\x1b[c' in data:
                session.send(b'\x1b[?1;2c')
            if session.process.poll() is not None:
                raise AssertionError(bytes(session.output[-1000:]))
        if time.monotonic() >= deadline:
            raise AssertionError('supervisors did not hibernate')
    measured = [usage(session.process.pid) for session in running]
    assert all(sample['threads'] == 1 for sample in measured)
    if not options.shellsaver:
        assert all(sample['children'] == [] for sample in measured)
    saver_pids = [int(pid) for sample in measured for pid in sample['children']]
    saver_samples = [sample for session in running for sample in descendants(session.process.pid)]
    def ticks(pid):
        fields = Path(f'/proc/{pid}/stat').read_text().split()
        return int(fields[13]) + int(fields[14])
    before = [ticks(session.process.pid) for session in running]
    saver_before = [ticks(pid) for pid in saver_pids]
    time.sleep(2)
    cpu = [ticks(session.process.pid) - start for session, start in zip(running, before)]
    saver_cpu = [ticks(pid) - start for pid, start in zip(saver_pids, saver_before)]
    assert Path(f'/proc/{daemon_pid}').exists(), 'shared daemon was stopped'
    print(json.dumps({'count': len(measured), 'samples_kib': measured,
                      'shellsaver_samples_kib': saver_samples,
                      'combined_pss_kib': sum(sample['Pss'] for sample in measured + saver_samples),
                      'shellsaver_cpu_ticks_over_2s': saver_cpu,
                      'idle_cpu_ticks_over_2s': cpu, 'shared_daemon_pid': daemon_pid}, indent=2), flush=True)
    for session in running:
        session.send(b'\x03')
        session.finish()
finally:
    for session in running:
        session.close()
