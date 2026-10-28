"""Explicit live verification with one minimal turn in its own Codex conversation."""
import json
import argparse
import os
from pathlib import Path
import re
import sys
import tempfile
import time

from pty_harness import TerminalSession, shellsaver_root


def memory(pid):
    values = {}
    for line in Path(f'/proc/{pid}/smaps_rollup').read_text().splitlines():
        if line.startswith(('Rss:', 'Pss:', 'Private_Clean:', 'Private_Dirty:')):
            key, value, unit = line.split()
            values[key[:-1]] = int(value)
    values['fds'] = len(list(Path(f'/proc/{pid}/fd').iterdir()))
    values['threads'] = len(list(Path(f'/proc/{pid}/task').iterdir()))
    return values


def children(pid):
    found = []
    for child in Path(f'/proc/{pid}/task/{pid}/children').read_text().split():
        found.append(int(child))
        found.extend(children(int(child)))
    return found


parser = argparse.ArgumentParser()
parser.add_argument('--resume')
parser.add_argument('--cwd', default=str(Path.cwd()), help='an already trusted Codex working directory')
parser.add_argument('--shellsaver', action='store_true')
parser.add_argument('--minutes', default='.4')
parser.add_argument('--turn', action='store_true', help='send one minimal verification turn even when resuming')
options = parser.parse_args()
# Diagnostics in the PTY corrupt every fullscreen TUI, so they go to a file.
fd, debug_name = tempfile.mkstemp(prefix='pisolino-live-codex-', suffix='.log')
os.close(fd)
debug_log = Path(debug_name)
os.environ['PISOLINO_DEBUG'] = str(debug_log)
args = (('resume', options.resume) if options.resume else ()) + ('--no-alt-screen', '-m', 'gpt-5.6-luna', '-C', options.cwd)
if not options.resume or options.turn:
    args += ('Reply with exactly OK. Do not inspect files or use tools.',)
extra = ('--shellsaver', 'true', '--zsh-root', str(shellsaver_root())) if options.shellsaver else ()
marker = b'\x1b[?1049h' if options.shellsaver else b'Codex client closed'


def debug_bytes():
    return debug_log.read_bytes()


def assert_clients_closed():
    if options.shellsaver:
        direct = Path(f'/proc/{session.process.pid}/task/{session.process.pid}/children').read_text().split()
        assert len(direct) == 1 and Path(f'/proc/{direct[0]}/comm').read_text().strip() == 'zsh'
    else:
        assert children(session.process.pid) == [], 'client processes remain after hibernation'


report = {}
session = None
try:
    session = TerminalSession({**os.environ, 'TERM': 'xterm-256color'}, minutes=options.minutes, extra=extra, agent_args=args)
    deadline = time.monotonic() + 65
    while marker not in session.output and time.monotonic() < deadline:
        session.read()
        # Respond as a terminal emulator; these replies are not user prompts.
        data = bytes(session.output[-1000:])
        if b'\x1b[6n' in data:
            session.send(b'\x1b[1;1R')
        if b'\x1b[c' in data:
            session.send(b'\x1b[?1;2c')
        if re.search(rb'target=[a-zA-Z0-9-]+', debug_bytes()) and 'active' not in report:
            report['active'] = memory(session.process.pid)
            report['client_memory'] = [memory(pid) for pid in children(session.process.pid)]
        if session.process.poll() is not None:
            break
    if marker not in session.output:
        print('SESSION_IDS', re.findall(rb'target=([a-zA-Z0-9-]+)', debug_bytes()), flush=True)
        print('DIAGNOSTICS', re.findall(rb'pisolino debug: [^\r\n]*', debug_bytes()), flush=True)
        print('FAILED', repr(bytes(session.output[-3000:])), flush=True)
        raise AssertionError('real client did not hibernate')
    ids = re.findall(rb'target=([a-zA-Z0-9-]+)', debug_bytes())
    assert ids, 'missing session ID'
    report['session_id'] = ids[-1].decode()
    report['state_transitions'] = [line.decode() for line in re.findall(rb'pisolino debug: [^\r\n]*', debug_bytes())]
    report['hibernated'] = memory(session.process.pid)
    assert_clients_closed()
    start = Path(f'/proc/{session.process.pid}/stat').read_text().split()
    time.sleep(2)
    end = Path(f'/proc/{session.process.pid}/stat').read_text().split()
    report['idle_cpu_ticks_over_2s'] = int(end[13]) + int(end[14]) - int(start[13]) - int(start[14])
    print('HIBERNATED', json.dumps(report), flush=True)
    session.offset = len(session.output)
    mark = len(debug_bytes())
    session.send(b'x')
    target = re.escape(report['session_id'].encode())
    deadline = time.monotonic() + 30
    while not re.search(rb'target=' + target, debug_bytes()[mark:]):
        if session.process.poll() is not None:
            raise AssertionError('client exited before the wake target appeared')
        if time.monotonic() >= deadline:
            raise AssertionError('wake did not resume the same session')
        session.read()
    resumed = re.findall(rb'target=([a-zA-Z0-9-]+)', debug_bytes()[mark:])[-1].decode()
    assert resumed == report['session_id'], (resumed, report['session_id'])
    print('RESUMED_EXACT_ID', resumed, flush=True)
    session.wait(marker, seconds=40)
    report['second_hibernation'] = memory(session.process.pid)
    assert_clients_closed()
    session.send(b'\x03')
    session.finish()
    print('PASS', json.dumps(report), flush=True)
finally:
    if session is not None:
        session.close()
    debug_log.unlink(missing_ok=True)
