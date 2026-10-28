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
import sys
import time

from pty_harness import TerminalSession

parser = argparse.ArgumentParser()
parser.add_argument('--cwd', default=str(Path.cwd()),
                    help='an already trusted Claude working directory')
parser.add_argument('--minutes', default='.4')
parser.add_argument('--interrupt', action='store_true',
                    help='verify interrupt recovery through the idle_prompt notification')
parser.add_argument('--clear', action='store_true',
                    help='verify that /clear drops saved history')
options = parser.parse_args()

os.environ['PISOLINO_DEBUG'] = '1'
os.chdir(options.cwd)
# Interrupt mode sends its own long prompt; the default path needs a turn to verify.
prompt = () if options.interrupt else ('Reply with exactly OK. Do not use tools.',)
session = TerminalSession(
    {**os.environ, 'TERM': 'xterm-256color'},
    minutes=options.minutes,
    agent='claude',
    agent_args=('--model', 'haiku', *prompt),
)

DEBUG = re.compile(rb'pisolino debug: Claude state=(\w+) identity=([^ ]+) turn=(\w+) '
                   rb'completed=(\w+) background=(\w+) ended=(\w+)')


def diagnostics():
    return [((match[0].decode(), match[1].decode(), match[2].decode() == 'true',
              match[3].decode() == 'true', match[4].decode() == 'true'))
            for match in DEBUG.findall(bytes(session.output))]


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


def transcript_for(session_id):
    base = Path(os.environ.get('CLAUDE_CONFIG_DIR', Path.home() / '.claude')) / 'projects'
    matches = sorted(base.glob(f'*/{session_id}.jsonl'))
    return matches[0] if matches else None


report = {}
try:
    start = wait_for(lambda entry: entry[0] == 'Unknown', 65,
                     'real client did not start')
    report['startup'] = start

    if options.interrupt:
        mark = len(diagnostics())
        session.send(b'Count slowly from 1 to 100, one number per line. Do not use tools.\r')
        time.sleep(4)
        session.send(b'\x1b')
        recovered = wait_for(
            lambda entry: entry[0] == 'Idle' and entry[3], 90,
            'INTERRUPT-RECOVERY-UNAVAILABLE', start=mark)
        report['interrupt_recovery'] = recovered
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

    if options.clear:
        mark = len(diagnostics())
        session.send(b'/clear\r')
        cleared = wait_for(
            lambda entry: entry[0] == 'Unknown' and not entry[3]
            and entry[1] != completed[1], 60,
            '/clear never reset saved history', start=mark)
        report['cleared'] = cleared
        print('PASS', json.dumps(report), flush=True)
        raise SystemExit(0)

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
    session.close()
