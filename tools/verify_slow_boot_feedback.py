#!/usr/bin/env python3
"""Compare normal and deliberately delayed HBC DOLs in isolated Dolphin profiles.

Run under a private X11 display, with Dolphin's Linux Qt frontend on PATH or
through --dolphin. Use the normal build and a separate build with only the
startup-feedback-probe-stall feature. No guest filesystem fixture or USB is used.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time

from dolphin_test_support import write_dolphin_config
from test_hbc_ui_dolphin import parse_events
from video_startup_probe import verify_video_boot_events


FEEDBACK = 'slow_boot_feedback'


def wait_for(log, child, predicate, timeout=30):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if child.poll() is not None:
            raise RuntimeError(f'Dolphin exited; see {log}')
        complete, _, _ = log.read_bytes().rpartition(b'\n')
        events = parse_events(complete.decode(errors='replace'))
        if predicate(events):
            return events
        time.sleep(.05)
    raise RuntimeError(f'Did not observe expected startup event; see {log}')


def capture(path):
    tree = subprocess.check_output(['xwininfo', '-root', '-tree'], text=True)
    windows = re.findall(r'(0x[0-9a-f]+) "Dolphin [^"\n]*\|[^"\n]*OpenGL', tree)
    if len(windows) != 1:
        raise RuntimeError(f'Expected one Dolphin render window, found {len(windows)}')
    subprocess.run(['import', '-window', windows[0], str(path)], check=True)


def feedback_stripe_present(path):
    # Feedback has a solid green status stripe. Check the captured scanout,
    # not just the guest's log or the emulator's exit status.
    pixels = subprocess.check_output(['convert', str(path), '-depth', '8', 'rgb:-'])
    stripe_pixels = sum(r < 48 and g > 160 and b < 48
                        for r, g, b in zip(pixels[0::3], pixels[1::3], pixels[2::3]))
    return stripe_pixels > len(pixels) // 300


def verify_feedback(events, delayed):
    messages = [event for event in events if event['name'] == FEEDBACK]
    if delayed:
        if not messages or messages[0].get('stage') != 'gfx':
            raise RuntimeError(f'Expected the delayed GX checkpoint, got {messages}')
        first = next(i for i, event in enumerate(events) if event['name'] == FEEDBACK)
        frame = next(i for i, event in enumerate(events) if event['name'] == 'startup_scanout')
        if first >= frame or any(event['name'] == FEEDBACK for event in events[frame + 1:]):
            raise RuntimeError('Slow-boot feedback did not hand off to the browser')
    elif messages:
        raise RuntimeError(f'Unexpected feedback during healthy startup: {messages}')
    return [event['stage'] for event in messages]


def run(dolphin, dol, output, delayed):
    config = output / 'profile' / 'Config'
    config.mkdir(parents=True)
    write_dolphin_config(config, '[Core]\nCPUThread=False\nGFXBackend=OGL\nWiiSDCard=False\n'
                                '[Audio]\nBackend=No audio output\n'
                                '[Interface]\nUsePanicHandlers=False\nConfirmStop=False\n')
    (config / 'Logger.ini').write_text(
        '[Options]\nWriteToFile=True\nVerbosity=4\n[Logs]\nOSREPORT=True\n'
    )
    log = output / 'dolphin.log'
    args = [str(dolphin), '-b', '-u', str(config.parent), '-v', 'OGL', '-e', str(dol)]
    with log.open('wb') as stream:
        child = subprocess.Popen(args, stdout=stream, stderr=stream,
                                 env=dict(os.environ, LIBGL_ALWAYS_SOFTWARE='1',
                                          XDG_CACHE_HOME=str(output / 'cache')))
        try:
            if delayed:
                events = wait_for(log, child, lambda events: any(e['name'] == FEEDBACK for e in events))
                if any(e['name'] == 'startup_scanout' for e in events):
                    raise RuntimeError('Browser already displayed before delayed capture')
                time.sleep(.25)  # Allow VI to scan out the newly written pixels.
                capture(output / 'slow-boot.png')
                if not feedback_stripe_present(output / 'slow-boot.png'):
                    raise RuntimeError('Feedback event was logged, but the status stripe was not visible')
            wait_for(log, child, lambda events: any(e['name'] == 'startup_scanout' for e in events))
            time.sleep(.5)
            events = parse_events(log.read_text(errors='replace'))
            verify_video_boot_events(events, title_source='direct')
            messages = verify_feedback(events, delayed)
            capture(output / 'browser.png')
            if feedback_stripe_present(output / 'browser.png'):
                raise RuntimeError('Slow-boot status stripe remained after browser scanout')
        finally:
            child.terminate()
            try:
                child.wait(timeout=7)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait(timeout=3)
    return {'dol_sha256': hashlib.sha256(dol.read_bytes()).hexdigest(),
            'case': 'slow-boot-feedback' if delayed else 'normal-boot-silent',
            'feedback': messages, 'feedback_in_capture': delayed,
            'browser_scanout': True, 'feedback_cleared': True, 'success': True, 'result': 0}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ['dolphin', 'normal', 'delayed', 'output']:
        parser.add_argument('--' + arg, type=Path, required=True)
    args = parser.parse_args()
    args.output.mkdir(mode=0o700)
    cases = [
        run(args.dolphin.resolve(), args.normal.resolve(), args.output.resolve() / 'normal', False),
        run(args.dolphin.resolve(), args.delayed.resolve(), args.output.resolve() / 'delayed', True),
    ]
    report = json.dumps({'success': True, 'physical_wii_tested': False, 'cases': cases}, indent=2)
    (args.output / 'result.json').write_text(report + '\n')
    print(report)


if __name__ == '__main__':
    main()
