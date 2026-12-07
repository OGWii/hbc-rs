#!/usr/bin/env python3
"""Verify emulated Wii Remote IR and link loss with the SDK probe DOL.

Optional rejoin attempts depend on Dolphin exposing an emulated button wake.
A rejoin timeout is not a finding about physical Wii Bluetooth.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

from probe_home_dev_dolphin import dolphin_window, x11_remote


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ('dol', 'out', 'mformat'):
        parser.add_argument('--' + field, type=Path, required=True)
    parser.add_argument('--try-reconnect', action='store_true',
                        help='also require two emulated link and IR recoveries (experimental)')
    args = parser.parse_args()
    if (os.environ.get('HBC_PRIVATE_NET') != os.readlink('/proc/self/ns/net')
            or [line.split(':', 1)[0].strip()
                for line in Path('/proc/net/dev').read_text().splitlines()[2:]] != ['lo']):
        parser.error('Run inside the isolated Dolphin network with only loopback')

    out = args.out.resolve()
    profile = out / 'profile'
    config = profile / 'Config'
    config.mkdir(parents=True)
    (config / 'Dolphin.ini').write_text(
        '[Core]\nCPUThread=False\nGFXBackend=OGL\nWiimote1=1\n'
        'WiiSDCard=True\nWiiSDCardAllowWrites=True\nWiiSDCardEnableFolderSync=False\n'
        '[Input]\nBackgroundInput=True\n[Audio]\nBackend=No audio output\n'
        '[Interface]\nUsePanicHandlers=False\nConfirmStop=False\n')
    (config / 'WiimoteNew.ini').write_text(
        '[Wiimote1]\nDevice = XInput2/0/Virtual core pointer\n'
        'Buttons/A = `Click 1`\n'
        'IR/Up = `Cursor Y-`\nIR/Down = `Cursor Y+`\n'
        'IR/Left = `Cursor X-`\nIR/Right = `Cursor X+`\nExtension = None\n')
    (config / 'Logger.ini').write_text(
        '[Options]\nWriteToConsole=True\nVerbosity=4\n[Logs]\nOSREPORT=True\n')
    sd = out / 'disposable-sd.raw'
    with sd.open('xb') as raw:
        raw.truncate(64 * 1024 * 1024)
    subprocess.run([str(args.mformat), '-F', '-i', str(sd), '::'], check=True)

    log = out / 'dolphin.log'
    with log.open('wb') as output:
        process = subprocess.Popen(
            ['dolphin-2609b', '-b', '-u', str(profile), '-e', str(args.dol.resolve()),
             '-C', 'Dolphin.Core.SlotB=7', '-C', 'Dolphin.Display.Fullscreen=True',
             '-C', f'Dolphin.General.WiiSDCardPath={sd}'],
            stdout=output, stderr=output, env=dict(os.environ, XDG_CACHE_HOME=str(out / 'cache')))
        observed = []

        def wait(token, timeout=50, failure=None):
            limit = time.monotonic() + timeout
            while time.monotonic() < limit:
                for line in log.read_text(errors='replace').splitlines():
                    if 'SDK_WPAD_RECONNECT ' in line and token in line:
                        observed.append(line.split('SDK_WPAD_RECONNECT ', 1)[1])
                        return
                    if failure and 'SDK_WPAD_RECONNECT ' in line and failure in line:
                        raise RuntimeError(line)
                if process.poll() is not None:
                    break
                time.sleep(.05)
            raise RuntimeError(f'Missing {token} in {log}')

        try:
            wait('aim cycle=0')
            with x11_remote() as remote:
                remote.axes(.28, .48)
                remote.button('A', True)
                remote.button('A', False)
                wait('initial_ir=1')
                for cycle in range(1, 3 if args.try_reconnect else 2):
                    wait(f'disconnected cycle={cycle} ok=1',
                         failure=f'disconnected cycle={cycle} ok=0')
                    if not args.try_reconnect:
                        break
                    remote.axes(.28, .48)
                    remote.button('A', True)
                    remote.button('A', False)
                    wait(f'linked cycle={cycle} ok=1', failure=f'linked cycle={cycle} ok=0')
                    remote.axes(.72, .52)
                    remote.button('A', True)
                    remote.button('A', False)
                    wait(f'controls cycle={cycle} ok=1',
                         failure=f'controls cycle={cycle} ok=0')
            subprocess.run(['import', '-window', dolphin_window(), str(out / 'reconnect.png')],
                           check=True)
            result = {'scope': 'Dolphin emulated Bluetooth and IR only', 'success': True,
                      'reconnect_verified': args.try_reconnect,
                      'sha256': hashlib.sha256(args.dol.read_bytes()).hexdigest(),
                      'events': observed}
            (out / 'results.json').write_text(json.dumps(result, indent=2) + '\n')
            print(json.dumps(result))
        finally:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


if __name__ == '__main__':
    main()
