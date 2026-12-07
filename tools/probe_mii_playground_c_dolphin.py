#!/usr/bin/env python3
"""Exercise pinned C Reborn with the same disposable SD fixture as Rust."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

from dolphin_capture_config import configure_capture_profile
from test_hbc_ui_dolphin import configure_profile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('dol', 'out', 'sd', 'mii'):
        parser.add_argument('--' + name, type=Path, required=True)
    args = parser.parse_args()
    if (os.environ.get('HBC_PRIVATE_NET') != os.readlink('/proc/self/ns/net')
            or [line.split(':', 1)[0].strip()
                for line in Path('/proc/net/dev').read_text().splitlines()[2:]] != ['lo']):
        parser.error('Use the private Dolphin network and only loopback')

    root = Path(__file__).resolve().parents[2]
    sys.path.insert(0, str(root / 'C-sources/hbc-reborn/tools'))
    import hbc

    ip = '10.0.1.30'
    os.environ['HBC_PORT'] = '4299'
    out = args.out.resolve()
    profile = out / 'profile'
    config = profile / 'Config'
    config.mkdir(parents=True)
    db = profile / 'Wii/shared2/menu/FaceLib/RFL_DB.dat'
    db.parent.mkdir(parents=True)
    shutil.copyfile(args.mii, db)
    sd = out / 'disposable-sd.raw'
    subprocess.run(['cp', '--sparse=always', str(args.sd), str(sd)], check=True)
    ini = config / 'Dolphin.ini'
    ini.write_text('[Core]\nCPUThread=False\nGFXBackend=OGL\n'
                   '[Interface]\nUsePanicHandlers=False\nConfirmStop=False\n'
                   '[Audio]\nBackend=No audio output\n')
    pipe = configure_profile(profile, ini, sd)
    ini.write_text(ini.read_text().replace('Wiimote1 = 1', 'Wiimote1 = 0'))
    configure_capture_profile(profile)
    dol_hash = hashlib.sha256(args.dol.read_bytes()).hexdigest()
    with (out / 'dolphin.log').open('wb') as log:
        process = subprocess.Popen([
            'dolphin-2609b', '-b', '-u', str(profile), '-e', str(args.dol.resolve()),
            '-C', f'Dolphin.General.WiiSDCardPath={sd}',
            '-C', 'Dolphin.Core.WiiSDCardEnableFolderSync=False',
            '-C', 'Dolphin.Core.WiiSDCardAllowWrites=False',
            '-C', 'Dolphin.Display.Fullscreen=True',
        ], stdout=log, stderr=log, env=dict(os.environ, XDG_CACHE_HOME=str(out / 'cache')))
        try:
            result = run(hbc, process, ip, out)
            if hashlib.sha256(args.dol.read_bytes()).hexdigest() != dol_hash:
                raise RuntimeError('The reference DOL changed during the run')
            result['dol_sha256'] = dol_hash
            (out / 'results.json').write_text(json.dumps(result, indent=2) + '\n')
        finally:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            os.close(pipe)


def run(hbc, process, ip, out):
    def wait_status(predicate, timeout=15):
        end = time.monotonic() + timeout
        latest = {}
        while time.monotonic() < end and process.poll() is None:
            try:
                latest = hbc.status(ip)
                if predicate(latest):
                    return latest
            except (OSError, hbc.HBCError):
                pass
            time.sleep(.1)
        raise RuntimeError(f'C reference state not observed: {latest}')

    def snap(name):
        tree = subprocess.check_output(['xwininfo', '-root', '-tree'], text=True)
        window = re.search(r'(0x[\da-f]+) "Dolphin 2609b \|[^"\n]*OpenGL', tree)
        if window is None:
            raise RuntimeError('C reference render window not found')
        subprocess.run(['import', '-window', window[1], str(out / (name + '.png'))], check=True)

    def avatar(state):
        return state.get('avatar', {})

    def playground(state):
        return state.get('playground', {})

    status = wait_status(lambda state: avatar(state).get('state') == 'ready', 25)
    names = avatar(status).get('anims', [])
    if not names or names[:3] != ['bodyRun', 'bodyWait', 'bodyCatnap_00']:
        raise RuntimeError(f'C did not open the combined synthetic bank: {names}')
    time.sleep(5)
    hbc.send_buttons(ip, 'p')
    wait_status(lambda state: playground(state).get('open') and playground(state).get('focus') == 'Stop')
    snap('c-mii-stand')
    hbc.send_buttons(ip, 'r')
    wait_status(lambda state: playground(state).get('focus') == 'Run')
    hbc.send_buttons(ip, 'a')
    active = wait_status(lambda state: avatar(state).get('anim') == 'bodyRun'
                         and playground(state).get('particles', 0) > 0)
    snap('c-mii-run')
    hbc.send_buttons(ip, 'rr')
    wait_status(lambda state: playground(state).get('focus') == 'Catnap_00')
    hbc.send_buttons(ip, 'a')
    time.sleep(.6)  # let the previous Run burst age out
    nap = wait_status(lambda state: avatar(state).get('anim') == 'bodyCatnap_00'
                      and playground(state).get('particles', 0) > 0)
    snap('c-mii-catnap')
    hbc.send_buttons(ip, 'b')
    wait_status(lambda state: not playground(state).get('open'))
    return {
        'success': True, 'cases': [
            {'case': 'c-playground-synthetic-mesh-clip-and-effect', 'success': True, 'result': 0}],
        'animation_names': names,
        'run_particles': playground(active)['particles'],
        'nap_particles': playground(nap)['particles'],
    }


if __name__ == '__main__':
    main()
