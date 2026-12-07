#!/usr/bin/env python3
"""Exercise GameCube B with no Wii Remote, using only generated guest fixtures."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

from dolphin_capture_config import configure_capture_profile
from probe_home_dev_dolphin import dolphin_window


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--dol', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--mtools', type=Path, required=True)
    parser.add_argument('--reborn-root', type=Path, required=True)
    parser.add_argument('--wide', action='store_true')
    parser.add_argument('--require-cached-picker', action='store_true',
                        help='Verify the startup cache was used and the frame was presented')
    args = parser.parse_args()
    if (os.environ.get('HBC_PRIVATE_NET') != os.readlink('/proc/self/ns/net')
            or [line.split(':', 1)[0].strip()
                for line in Path('/proc/net/dev').read_text().splitlines()[2:]] != ['lo']):
        parser.error('Run inside the isolated Dolphin network with only loopback')
    out = args.out.resolve()
    out.mkdir()
    profile = out / 'profile'
    config = profile / 'Config'
    configure_capture_profile(profile)
    mii = profile / 'Wii/shared2/menu/FaceLib/RFL_DB.dat'
    mii.parent.mkdir(parents=True)
    subprocess.run([sys.executable, str(Path(__file__).with_name('make_mii_picker_fixture.py')),
                    '--reborn-root', args.reborn_root, '--output', mii], check=True)
    mii_hash = sha256(mii.read_bytes()).hexdigest()
    sd = out / 'disposable-sd.raw'
    with sd.open('xb') as blade:
        blade.truncate(64 * 1024 * 1024)
    mtools = args.mtools.resolve()
    subprocess.run([mtools / 'mformat', '-F', '-i', sd, '::'], check=True)
    apps = out / 'apps/avatar-fixture'
    apps.mkdir(parents=True)
    (apps / 'boot.dol').write_bytes(b'fixture; do not launch\n')
    (apps / 'meta.xml').write_text('<app><name>Synthetic App</name></app>\n')
    subprocess.run([mtools / 'mcopy', '-s', '-i', sd, apps.parent, '::/'], check=True)
    sd_hash = sha256(sd.read_bytes()).hexdigest()
    (config / 'Dolphin.ini').write_text(
        '[Core]\nCPUThread=False\nGFXBackend=OGL\nSIDevice0=6\n'
        'WiiSDCard=True\nWiiSDCardAllowWrites=False\nWiiSDCardEnableFolderSync=False\n'
        '[Input]\nBackgroundInput=True\n[Audio]\nBackend=No audio output\n'
        '[Interface]\nUsePanicHandlers=False\nConfirmStop=False\n')
    (config / 'WiimoteNew.ini').write_text(''.join(
        f'[Wiimote{slot}]\nSource = 0\n' for slot in range(1, 5)))
    (config / 'GCPadNew.ini').write_text(
        '[GCPad1]\nDevice = Pipe/0/browser-mii\n'
        'Buttons/B = `Pipe/0/browser-mii:Button B`\n'
        'D-Pad/Right = `Pipe/0/browser-mii:Button D_RIGHT`\n')
    (config / 'Logger.ini').write_text(
        '[Options]\nWriteToFile=True\nWriteToConsole=True\nVerbosity=4\n'
        '[Logs]\nOSREPORT=True\n')
    pipe_path = profile / 'Pipes/browser-mii'
    pipe_path.parent.mkdir()
    os.mkfifo(pipe_path, 0o600)
    pipe = os.open(pipe_path, os.O_RDWR | os.O_NONBLOCK)
    log = out / 'dolphin.log'
    dol = args.dol.resolve()
    dol_hash = sha256(dol.read_bytes()).hexdigest()

    def wait(pattern, offset=0, seconds=15):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline and process.poll() is None:
            match = re.search(pattern, log.read_bytes()[offset:])
            if match:
                return match
            time.sleep(.04)
        raise RuntimeError(f'Missing {pattern!r}; see {log}')

    def press(button):
        offset = log.stat().st_size
        os.write(pipe, f'PRESS {button}\n'.encode())
        time.sleep(.20)
        os.write(pipe, f'RELEASE {button}\n'.encode())
        return offset

    def capture(name):
        path = out / (name + '.png')
        subprocess.run(['import', '-window', dolphin_window(), path], check=True)
        return path

    try:
        with log.open('wb') as output:
            process = subprocess.Popen(
                ['dolphin-2609b', '-b', '-u', profile, '-e', dol,
                 '-C', f'Dolphin.General.WiiSDCardPath={sd}',
                 '-C', 'Dolphin.Display.Fullscreen=True',
                 '-C', f'SYSCONF.IPL.AR={int(args.wide)}'],
                stdout=output, stderr=output,
                env=dict(os.environ, XDG_CACHE_HOME=str(out / 'cache')))
            try:
                wait(rb'name=mii_avatar_load status=ok entries=20', seconds=30)
                wait(rb'storage scan applied: volume=Some\(Sd\), apps=1', seconds=30)
                time.sleep(4)  # Let Dolphin's OSD expire before measuring animation.
                capture('browser-before')
                cycles = []
                for index in (1, 2):
                    start = time.monotonic()
                    offset = press('B')
                    opened = wait(rb'name=mii_picker_view open=1 entries=20 page=1 pages=\d+ portraits=\d+ focus=0',
                                  offset)
                    if args.require_cached_picker:
                        wait(rb'name=mii_picker open=1 entries=20 status=ok load_ms=0 source=cache', offset)
                        wait(rb'name=mii_picker_frame stage=presented', offset)
                    elapsed = round((time.monotonic() - start) * 1000)
                    time.sleep(.30)
                    first = capture(f'picker-{index}-a')
                    time.sleep(.70)
                    second = capture(f'picker-{index}-b')
                    diff = subprocess.run(['compare', '-metric', 'AE', first, second, 'null:'],
                                          capture_output=True, text=True)
                    if diff.returncode != 1 or float(diff.stderr.split()[0]) < 64:
                        raise RuntimeError('Picker frames did not animate')
                    wait(rb'name=mii_picker_view open=1 entries=20 page=1 pages=\d+ portraits=\d+ focus=1',
                         press('D_RIGHT'))
                    wait(rb'name=mii_picker_view open=0', press('B'))
                    time.sleep(.35)
                    capture(f'browser-after-{index}')
                    cycles.append({'open_ms_including_button_pulse': elapsed,
                                   'changed_pixels': int(float(diff.stderr.split()[0])),
                                   'ready_event': opened[0].decode(), 'focus_after_right': 1,
                                   'back_closed': True})
            finally:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
    finally:
        os.close(pipe)
    if b'BLUETOOTH HID CONNECTED' in log.read_bytes():
        raise RuntimeError('A Wii Remote connected despite the GameCube-only profile')
    if any(sha256(p.read_bytes()).hexdigest() != old
           for p, old in ((mii, mii_hash), (sd, sd_hash), (dol, dol_hash))):
        raise RuntimeError('Probe modified original app or test media')
    result = {'passed': True, 'controller': 'emulated GameCube only',
              'aspect': '16:9' if args.wide else '4:3', 'native_assets': False,
              'dol_sha256': dol_hash, 'verified_cached_picker': args.require_cached_picker,
              'cycles': cycles}
    (out / 'results.json').write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result, indent=2))


if __name__ == '__main__':
    main()
