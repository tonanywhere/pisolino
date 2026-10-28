"""Explicit live verification against the real Claude Code CLI.

STOP: this script creates real model requests and talks to your live Claude
configuration. It is never part of scripts/verify.sh and runs only with
explicit authorization. Run it from an already trusted directory:

    python3 tests/live_claude.py --cwd /already/trusted/dir

The pisolino adapter injects hooks per launch; no user, project, or managed
Claude configuration is read or written.
"""
import argparse
import json
import os
from pathlib import Path
import re
import tempfile
import time

from pty_harness import TerminalSession

parser = argparse.ArgumentParser()
parser.add_argument('--cwd', default=str(Path.cwd()),
                    help='an already trusted Claude working directory')
parser.add_argument('--minutes', default='.4')
parser.add_argument('--interrupt', action='store_true',
                    help='verify that Esc leaves the turn Busy (hooks never report it)')
parser.add_argument('--clear', action='store_true',
                    help='verify that /clear drops saved history')
options = parser.parse_args()

# Diagnostics in the PTY corrupt the fullscreen TUI, so they go to a file.
fd, debug_name = tempfile.mkstemp(prefix='pisolino-live-claude-', suffix='.log')
os.close(fd)
debug_log = Path(debug_name)
os.environ['PISOLINO_DEBUG'] = str(debug_log)
# Interrupt mode sends its own long prompt; the default path needs a turn to verify.
prompt = () if options.interrupt else ('Reply with exactly OK. Do not use tools.',)

DEBUG = re.compile(rb'pisolino debug: Claude state=(\w+) identity=([^ ]+) turn=(\w+) '
                   rb'completed=(\w+) background=(\w+) ended=(\w+)')


def diagnostics():
    return [((match[0].decode(), match[1].decode(), match[2].decode() == 'true',
              match[3].decode() == 'true', match[4].decode() == 'true'))
            for match in DEBUG.findall(debug_log.read_bytes())]


def respond():
    data = bytes(session.output[-1000:])
    if b'\x1b[6n' in data:
        session.send(b'\x1b[1;1R')
    if b'\x1b[c' in data:
        session.send(b'\x1b[?1;2c')


def wait_for(predicate, seconds, description, start=0):
    # Only entries after the caller's mark count; rescanning old output would
    # let a startup diagnostic satisfy a post-action assertion.
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        session.read()
        respond()
        for entry in diagnostics()[start:]:
            if predicate(entry):
                return entry
        if session.process.poll() is not None:
            break
    print('DIAGNOSTICS', diagnostics()[start:], flush=True)
    print('FAILED', repr(bytes(session.output[-3000:])), flush=True)
    raise AssertionError(description)


def hold_for(predicate, seconds, description, start=0):
    # A live assertion that must stay false for the whole window.
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        session.read()
        respond()
        if any(predicate(entry) for entry in diagnostics()[start:]):
            print('DIAGNOSTICS', diagnostics()[start:], flush=True)
            raise AssertionError(description)
        if session.process.poll() is not None:
            raise AssertionError(
                f'{description}; client exited {session.process.returncode}')
        if b'Claude client closed' in bytes(session.output[-3000:]):
            raise AssertionError(f'{description}; client hibernated')


def transcript_for(session_id):
    base = Path(os.environ.get('CLAUDE_CONFIG_DIR', Path.home() / '.claude')) / 'projects'
    matches = sorted(base.glob(f'*/{session_id}.jsonl'))
    return matches[0] if matches else None


report = {}
session = None
try:
    os.chdir(options.cwd)
    session = TerminalSession(
        {**os.environ, 'TERM': 'xterm-256color'},
        minutes=options.minutes,
        agent='claude',
        agent_args=('--model', 'haiku', *prompt),
    )
    start = wait_for(lambda entry: entry[0] == 'Unknown', 65,
                     'real client did not start')
    report['startup'] = start

    if options.interrupt:
        # Esc fires no hook event on 2.1.311, so the turn stays Busy and
        # hibernation stays blocked. No assertion promises recovery.
        mark = len(diagnostics())
        session.send(b'Count slowly from 1 to 1000, one number per line. Do not use tools.\r')
        wait_for(lambda entry: entry[0] == 'Busy', 30,
                 'turn never became busy before the interrupt', start=mark)
        settle = time.monotonic() + 1
        while time.monotonic() < settle:
            session.read()
            respond()
        session.send(b'\x1b')
        hold_for(lambda entry: entry[0] == 'Idle' or entry[3], 95,
                 'interrupt unexpectedly reached Idle; revisit the adapter', start=mark)
        report['interrupt'] = 'Busy and blocked after Esc'

    if options.clear:
        if options.interrupt:
            # Interrupt mode started without an initial prompt; complete one turn
            # before /clear so the clear has saved history to drop.
            session.send(b'Reply with exactly OK. Do not use tools.\r')
        completed = wait_for(lambda entry: entry[0] == 'Idle' and entry[3], 90,
                             'no completed turn before /clear',
                             start=len(diagnostics()) if options.interrupt else 0)
        report['turn'] = completed
        session_id = re.search(r'Some\("([^"]+)"\)', completed[1]).group(1)
        report['session_id'] = session_id
        transcript = transcript_for(session_id)
        assert transcript is not None and transcript.stat().st_size > 0, 'transcript missing'
        report['transcript_bytes'] = transcript.stat().st_size
        mark = len(diagnostics())
        session.send(b'/clear\r')
        # A clear may log only the new identity when SessionEnd and SessionStart
        # land in one loop pass, so require any identity other than the old one.
        cleared = wait_for(
            lambda entry: entry[0] == 'Unknown' and not entry[3]
            and entry[1] != completed[1],
            60, '/clear never reset saved history', start=mark)
        report['cleared'] = cleared
        hold_for(lambda entry: entry[0] == 'Idle' or entry[3], 2,
                 'a Stop restored saved history after /clear',
                 start=len(diagnostics()))
        print('PASS', json.dumps(report), flush=True)
        raise SystemExit(0)

    if options.interrupt:
        print('PASS', json.dumps(report), flush=True)
        raise SystemExit(0)

    completed = wait_for(lambda entry: entry[0] == 'Idle' and entry[3], 90,
                         'real turn never reached Idle')
    report['turn'] = completed
    session_id = re.search(r'Some\("([^"]+)"\)', completed[1]).group(1)
    report['session_id'] = session_id
    transcript = transcript_for(session_id)
    assert transcript is not None and transcript.stat().st_size > 0, 'transcript missing'
    report['transcript_bytes'] = transcript.stat().st_size

    session.wait(b'Claude client closed', seconds=60)
    report['hibernated'] = True
    session.offset = len(session.output)
    mark = len(diagnostics())
    session.send(b'x')
    resumed = wait_for(lambda entry: entry[1] == f'Some("{session_id}")', 40,
                       'wake did not relaunch the same session', start=mark)
    report['resumed'] = resumed
    wait_for(lambda entry: entry[0] == 'Idle' and entry[3], 90,
             'resumed session never reached Idle', start=mark)
    session.send(b'\x03')
    time.sleep(.1)
    session.send(b'\x03')
    session.finish()
    assert f"claude '--resume' '{session_id}'" in bytes(session.output).decode(
        'utf-8', 'replace'), 'missing exact resume hint'
    print('PASS', json.dumps(report), flush=True)
finally:
    if session is not None:
        session.close()
    debug_log.unlink(missing_ok=True)
