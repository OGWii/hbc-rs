#!/usr/bin/env python3
"""Exercise the HOME > DEV UI using a disposable, loopback-only Dolphin.

Start under the workspace's private Dolphin network/display wrapper. The optional
debugger check only queries status; it never arms or controls guest execution.
"""
import argparse
import contextlib
import ctypes
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import time

from dolphin_capture_config import configure_capture_profile
from test_hbc_ui_dolphin import RemotePipe, configure_profile
from test_network_gdb_dolphin import status as debugger_status
from video_startup_probe import verify_dolphin_power_shutdown


def dolphin_window():
    windows = subprocess.check_output(['xwininfo', '-root', '-tree'], text=True)
    window = re.search(r'(0x[\da-f]+) "Dolphin 2609b \|[^"\n]*OpenGL', windows)
    if window is None:
        raise RuntimeError('Dolphin render window not found')
    return window[1]


@contextlib.contextmanager
def x11_remote():
    """Drive Dolphin's XInput2 controls on the isolated Xvfb display."""
    if (not re.fullmatch(r'127\.0\.0\.1:\d+', os.environ.get('DISPLAY', ''))
            or not os.environ.get('XAUTHORITY')):
        raise RuntimeError('The Wii Remote IR probe requires the private Xvfb display')
    x11 = ctypes.CDLL('libX11.so.6')
    xtest = ctypes.CDLL('libXtst.so.6')
    ptr, integer, unsigned, delay = ctypes.c_void_p, ctypes.c_int, ctypes.c_uint, ctypes.c_ulong
    for library, name, result, args in (
        (x11, 'XOpenDisplay', ptr, [ctypes.c_char_p]),
        (x11, 'XDefaultScreen', integer, [ptr]),
        (x11, 'XKeysymToKeycode', ctypes.c_ubyte, [ptr, ctypes.c_ulong]),
        (x11, 'XSync', integer, [ptr, integer]),
        (x11, 'XCloseDisplay', integer, [ptr]),
        (xtest, 'XTestFakeMotionEvent', integer, [ptr, integer, integer, integer, delay]),
        (xtest, 'XTestFakeButtonEvent', integer, [ptr, unsigned, integer, delay]),
        (xtest, 'XTestFakeKeyEvent', integer, [ptr, unsigned, integer, delay]),
    ):
        fn = getattr(library, name)
        fn.restype, fn.argtypes = result, args

    bounds = subprocess.check_output(['xwininfo', '-id', dolphin_window()], text=True)
    left, top, width, height = (
        int(re.search(rf'^\s*{field}:\s*(-?\d+)', bounds, re.MULTILINE)[1])
        for field in ('Absolute upper-left X', 'Absolute upper-left Y', 'Width', 'Height')
    )
    display = x11.XOpenDisplay(None)
    if not display:
        raise RuntimeError('Could not open private Xvfb display for emulated IR')
    screen = x11.XDefaultScreen(display)

    class WiiRemote:
        def event(self, result):
            if not result:
                raise RuntimeError('Xvfb rejected a Wii Remote test input')
            x11.XSync(display, 0)
            time.sleep(.22)

        def axes(self, x, y):
            self.event(xtest.XTestFakeMotionEvent(
                display, screen, left + round(x * (width - 1)), top + round(y * (height - 1)), 0))

        def button(self, name, pressed):
            if name in ('A', 'B'):
                status = xtest.XTestFakeButtonEvent(display, {'A': 1, 'B': 3}[name], pressed, 0)
            else:
                keycode = x11.XKeysymToKeycode(display, ord({'+': 'e', '-': 'q', 'hide': 'h'}[name]))
                status = xtest.XTestFakeKeyEvent(display, keycode, pressed, 0) if keycode else 0
            self.event(status)

    remote = WiiRemote()
    try:
        yield remote
    finally:
        for button in (1, 3):
            xtest.XTestFakeButtonEvent(display, button, 0, 0)
        for key in 'eqh':
            keycode = x11.XKeysymToKeycode(display, ord(key))
            if keycode:
                xtest.XTestFakeKeyEvent(display, keycode, 0, 0)
        x11.XSync(display, 0)
        x11.XCloseDisplay(display)


def bare_pointer_pixels(path):
    """Find the stock white finger on the uncluttered middle of the fixture browser."""
    from PIL import Image

    with Image.open(path) as image:
        rgb = image.convert('RGB')
        pixels = rgb.load()
        w, h = rgb.size
        white = [(x, y) for y in range(round(h * .35), round(h * .72))
                 for x in range(round(w * .22), round(w * .85))
                 if min(pixels[x, y]) >= 240]
    if not white:
        return None
    return {'x': round(sum(x for x, _ in white) / len(white)),
            'y': round(sum(y for _, y in white) / len(white)), 'white_pixels': len(white)}


def verify_player_lights(path, mixed):
    """Read the actual HOME footer glyphs on the 4:3 stock-theme fixture."""
    from PIL import Image

    with Image.open(path) as screenshot:
        pixels = screenshot.convert('RGB').resize((640, 480))
    x_positions = (390, 438, 514, 562) if mixed else (418, 466, 514, 562)
    cyan, dim = (127, 196, 224), (87, 111, 132)
    counts = []
    for index, x in enumerate(x_positions):
        label = (pixels.getpixel((column, row))
                 for row in range(394, 414) for column in range(x - 1, x + 23))
        target = cyan if index < (2 if mixed else 1) else dim
        matching = sum(max(abs(c - t) for c, t in zip(pixel, target)) <= 16 for pixel in label)
        if matching < 4:
            raise AssertionError(f'P{index + 1} did not render the expected color: {matching} pixels')
        counts.append(matching)
    return counts


SHOT_SENTINEL = b'HOME Shot collision probe: do not replace\n'
SHOT_BASENAME = 'The Homebrew Channel'


def shot_path(index):
    return f'::/screenshots/{SHOT_BASENAME}-{index:03}.bmp'


def seed_home_shot(sd, out):
    # This mutates only the probe's disposable clone.
    marker = out / 'home-shot-sentinel'
    marker.write_bytes(SHOT_SENTINEL)
    subprocess.run(['mmd', '-i', str(sd), '::/screenshots'],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(['mcopy', '-o', '-i', str(sd), str(marker), shot_path(1)], check=True)
    subprocess.run(['mdel', '-i', str(sd), shot_path(2)],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def verify_home_shot(sd, out):
    from PIL import Image, ImageChops, ImageStat

    def sample(image):
        # Exclude the render window borders and any letterboxing at the edge.
        image = image.convert('RGB')
        w, h = image.size
        return image.crop((w // 8, h // 8, w * 7 // 8, h * 7 // 8)).resize((48, 36))

    collision = subprocess.check_output(['mtype', '-i', str(sd), shot_path(1)])
    if collision != SHOT_SENTINEL:
        raise AssertionError('HOME Shot replaced an existing file')
    path = out / 'home-shot.bmp'
    subprocess.run(['mcopy', '-i', str(sd), shot_path(2), str(path)], check=True)
    header = path.read_bytes()[:54]
    with Image.open(path) as image:
        if image.format != 'BMP' or image.mode != 'RGB' or int.from_bytes(header[28:30], 'little') != 24:
            raise AssertionError('Shot is not a decodable 24-bit BMP')
        image.load()
        width, height = image.size
        if width != 640 or not 400 <= height <= 576:
            raise AssertionError(f'Unexpected XFB capture dimensions: {image.size}')
        saved = sample(image)
        if len(set(saved.getdata())) < 8:
            raise AssertionError('HOME Shot was blank')
    errors = {}
    for stage in ('source', 'notice'):
        with Image.open(out / f'home-shot-{stage}.png') as view:
            errors[stage] = round(sum(ImageStat.Stat(
                ImageChops.difference(saved, sample(view))).mean) / 3, 2)
    if errors['source'] >= errors['notice']:
        raise AssertionError(f'Shot is closer to HOME than the frozen browser: {errors}')
    return {'collision_preserved': True, 'bmp_dimensions': [width, height],
            'bmp_sha256': hashlib.sha256(path.read_bytes()).hexdigest(),
            'mean_rgb_error': errors, 'matches_frozen_browser': True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('dol', 'out', 'sd', 'mii'):
        parser.add_argument('--' + name, type=Path, required=True)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--debugger', action='store_true')
    mode.add_argument('--hbc-menu', action='store_true')
    mode.add_argument('--hbc-actions', action='store_true')
    mode.add_argument('--wireless-settings', action='store_true', help='Check wireless families and Wii Remote idle selection')
    mode.add_argument('--dev-save', action='store_true', help='Check direct-DOL DEV Save and the Actions tab')
    mode.add_argument('--home-shot', action='store_true', help='Exercise the HOME Shot BMP path on cloned SD')
    mode.add_argument('--home-shot-during-icon', action='store_true',
                      help='Verify Shot can save after an icon read yields to HOME')
    mode.add_argument('--hbc-exit', choices=['system', 'shutdown'],
                      help='Verify only dispatch on a disposable Dolphin profile')
    mode.add_argument('--remote-reset', action='store_true', help='Verify output restoration with an emulated Wii Remote')
    mode.add_argument('--clock-sync', action='store_true', help='Use only the local UDP peer with the diagnostic DOL')
    mode.add_argument('--save-faces', choices=['save', 'missing', 'invalid', 'preserve'],
                      help='Exercise Save Mii faces on a writable clone of the fixture SD')
    mode.add_argument('--mii-movements', action='store_true', help='Exercise native rendering of procedural moves and poses')
    mode.add_argument('--wii-ir', action='store_true', help='Verify a bare emulated Wii Remote pointer')
    mode.add_argument('--wiiload-boot', choices=['normal', 'retry', 'retry-home', 'wc24-recovery'],
                      help='Verify automatic boot networking and a complete Wiiload upload')
    parser.add_argument('--upload-fixture', type=Path,
                        help='Known-good DOL for the loopback-only Wiiload boot probe')
    mode.add_argument('--network-scan', choices=['normal', 'delayed'],
                      help='Verify Scan Networks and listener recovery with emulated input')
    mode.add_argument('--mii-carry', action='store_true', help='Exercise A+B carry with an emulated Wii Remote and working IR')
    mode.add_argument('--mii-swap', choices=['with-fx', 'no-fx'],
                      help='Exercise native browser idle and Mii switching with generated assets')
    mode.add_argument('--native-mii', action='store_true',
                      help='Expect an SD native Mii resource and capture browser/playground/picker')
    mode.add_argument('--player-lights', choices=['wired', 'mixed'],
                      help='Check rendered player lights for wired and mixed controller rosters')
    mode.add_argument('--native-radio-info', action='store_true',
                      help='Verify post-reset radio identity and capture DEV System')
    mode.add_argument('--local-launch', choices=['normal', 'power', 'reset', 'icon-priority'],
                      help='Launch one synthetic FAT32 app or interrupt its read with a console button')
    parser.add_argument('--controller-find', action='store_true',
                        help='Also dispatch and stop Find for the emulated GameCube pad')
    parser.add_argument('--mii-motion-source', choices=['sd', 'authored', 'builtin', 'invalid'],
                        help='Check the expected source during --mii-movements')
    parser.add_argument('--clock-restart-overlap', action='store_true',
                        help='Verify a delayed test clock request releases its socket before Restart network')
    args = parser.parse_args()
    if args.home_shot_during_icon:
        args.home_shot = 'icon'

    if bool(args.wiiload_boot) != bool(args.upload_fixture):
        parser.error('--wiiload-boot and --upload-fixture must be provided together')
    if args.controller_find and not args.player_lights:
        parser.error('--controller-find requires --player-lights')
    if args.clock_restart_overlap and not args.clock_sync:
        parser.error('--clock-restart-overlap requires --clock-sync')
    if args.mii_motion_source and not args.mii_movements:
        parser.error('--mii-motion-source requires --mii-movements')
    if (os.environ.get('HBC_PRIVATE_NET') != os.readlink('/proc/self/ns/net')
            or [line.split(':', 1)[0].strip()
                for line in Path('/proc/net/dev').read_text().splitlines()[2:]] != ['lo']):
        parser.error('Run inside the isolated Dolphin network with only loopback')
    root = Path(os.environ.get('WEETOOLZ_ROOT', Path(__file__).resolve().parents[2]))
    sys.path.insert(0, str(root / 'C-sources/hbc-reborn/tools'))
    import hbc

    ip = '10.0.1.30'
    os.environ['HBC_PORT'] = '4299'
    out = args.out.resolve()
    profile = out / 'profile'
    config = profile / 'Config'
    config.mkdir(parents=True)
    if args.network_scan or args.local_launch or args.wiiload_boot:
        # Synthetic guest-only profile: one active DHCP connection. Dolphin's
        # synthetic scan is not a valid Wii access-point scan result.
        net = profile / 'Wii/shared2/sys/net/02/config.dat'
        net.parent.mkdir(parents=True)
        net.write_bytes(bytes(8) + bytes([0x86]) + bytes(3 * 0x91c - 1))
    mii = profile / 'Wii/shared2/menu/FaceLib/RFL_DB.dat'
    mii.parent.mkdir(parents=True)
    shutil.copyfile(args.mii, mii)
    sd = out / 'disposable-sd.raw'
    # FAT fixtures contain large zero regions; keep the disposable copy
    # sparse rather than allocating every unused SD sector.
    subprocess.run(['cp', '--sparse=always', str(args.sd), str(sd)], check=True)
    if args.home_shot:
        seed_home_shot(sd, out)
    if args.home_shot_during_icon:
        from PIL import Image

        # The ordinary browser fixture has no artwork. Give its first app a
        # valid icon in the disposable image so the real FAT worker will run.
        apps = subprocess.check_output(
            ['mdir', '-b', '-i', str(sd), '::/apps/*/boot.dol'], text=True
        ).splitlines()
        if not apps:
            raise RuntimeError('HOME icon probe needs at least one fixture app')
        icon = out / 'fixture-icon.png'
        Image.new('RGBA', (128, 48), (32, 96, 192, 255)).save(icon)
        target = apps[0].rsplit('/', 1)[0] + '/icon.png'
        subprocess.run(['mcopy', '-o', '-i', str(sd), str(icon), target], check=True)
    ini = config / 'Dolphin.ini'
    ini.write_text('[Core]\nCPUThread=False\nGFXBackend=OGL\nSIDevice0=6\n'
                   '[Input]\nBackgroundInput=True\n[Audio]\nBackend=No audio output\n'
                   '[Interface]\nUsePanicHandlers=False\nConfirmStop=False\n')
    pipe = configure_profile(profile, ini, sd)
    if args.mii_carry or args.wii_ir:
        (config / 'WiimoteNew.ini').write_text(
            '[Wiimote1]\nDevice = XInput2/0/Virtual core pointer\n'
            'Buttons/A = `Click 1`\nButtons/B = `Click 3`\nButtons/+ = E\nButtons/- = Q\n'
            'IR/Up = `Cursor Y-`\nIR/Down = `Cursor Y+`\n'
            'IR/Left = `Cursor X-`\nIR/Right = `Cursor X+`\n'
            'IR/Hide = H\n'
            f'Extension = {"None" if args.wii_ir else "Nunchuk"}\n'
        )
    if not (args.remote_reset or args.mii_carry or args.wii_ir or args.network_scan
            or args.player_lights == 'mixed' or args.native_radio_info or args.local_launch):
        ini.write_text(ini.read_text().replace('Wiimote1 = 1', 'Wiimote1 = 0'))
    if args.network_scan or args.debugger or args.player_lights == 'mixed' or args.native_radio_info or args.local_launch:
        # Exercise button focus, not the emulated IR cursor's hit target.
        remote_config = config / 'WiimoteNew.ini'
        with remote_config.open('a') as config_file:
            config_file.write('IR/Hide = 1\n')
    if args.local_launch:
        remote_path = config / 'WiimoteNew.ini'
        remote_path.write_text(re.sub(r'^Buttons/A = .*\n', '', remote_path.read_text(), flags=re.M))
    if args.local_launch == 'reset':
        # Dolphin's General Reset hotkey issues the emulated front-button event.
        (config / 'Hotkeys.ini').write_text(
            '[Hotkeys]\nDevice = Pipe/0/hbc-ui-remote\nGeneral/Reset = `Button Y`\n')
        remote_path = config / 'WiimoteNew.ini'
        remote_path.write_text(re.sub(r'^Buttons/2 = .*\n', '', remote_path.read_text(), flags=re.M))
    if args.mii_swap or args.player_lights == 'wired':
        (config / 'WiimoteNew.ini').write_text(''.join(
            f'[Wiimote{index}]\nSource = 0\n' for index in range(1, 5)))
    (config / 'GCPadNew.ini').write_text(
        '[GCPad1]\nDevice = Pipe/0/hbc-ui-remote\nButtons/B = `Button B`\n'
        'Triggers/R = `Button R`\nD-Pad/Right = `Button D_RIGHT`\n'
        + ('Buttons/A = `Button A`\n' if args.mii_swap or args.player_lights or args.local_launch else '')
        + ('Buttons/Start = `Button START`\nButtons/Z = `Button Z`\n' if args.player_lights or args.wiiload_boot == 'retry-home' else '')
        + ('D-Pad/Up = `Button D_UP`\n' if args.controller_find else ''))
    (config / 'Logger.ini').write_text(
        '[Options]\nWriteToFile=True\nWriteToConsole=True\nVerbosity=4\n[Logs]\nOSREPORT=True\nIOS_STM=True\n')
    configure_capture_profile(profile)
    log_path = out / 'dolphin.log'
    dol_hash = hashlib.sha256(args.dol.read_bytes()).hexdigest()
    aspect = ['-C', 'SYSCONF.IPL.AR=0'] if args.network_scan or args.player_lights or args.local_launch else []
    with log_path.open('wb') as log:
        process = subprocess.Popen(
            ['dolphin-2609b', '-b', '-u', str(profile), '-e', str(args.dol.resolve()),
             '-C', f'Dolphin.General.WiiSDCardPath={sd}',
             '-C', 'Dolphin.Core.WiiSDCardEnableFolderSync=False',
             '-C', f'Dolphin.Core.WiiSDCardAllowWrites={bool(args.save_faces or args.home_shot)}',
             '-C', 'Dolphin.Display.Fullscreen=True', '-C', 'Dolphin.Core.PauseOnPanic=False',
             *aspect],
            stdout=log, stderr=log, env=dict(os.environ, XDG_CACHE_HOME=str(out / 'cache')))
        try:
            result = run(hbc, process, out, log_path, ip, args.debugger, args.hbc_menu, args.native_mii, pipe, args.save_faces, args.clock_sync, args.hbc_actions, args.hbc_exit, args.remote_reset, args.mii_movements, args.mii_carry, args.mii_motion_source, args.wii_ir, args.network_scan, args.mii_swap, args.clock_restart_overlap, args.player_lights, args.native_radio_info, args.local_launch, args.controller_find, args.home_shot, args.dev_save, args.wireless_settings, args.wiiload_boot, args.upload_fixture)
            if hashlib.sha256(args.dol.read_bytes()).hexdigest() != dol_hash:
                raise RuntimeError('The DOL changed during the probe')
            result['dol_sha256'] = dol_hash

        finally:
            if process.poll() is None:
                process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            os.close(pipe)
    if args.home_shot:
        result['home_shot'] = verify_home_shot(sd, out)
    (out / 'results.json').write_text(json.dumps(result, indent=2) + '\n')


def run(hbc, process, out, log_path, ip, debugger, hbc_menu, native_mii, pipe, save_faces, clock_sync, hbc_actions, hbc_exit, remote_reset, mii_movements, mii_carry, mii_motion_source, wii_ir, network_scan, mii_swap, clock_restart_overlap=False, player_lights=None, native_radio_info=False, local_launch=None, controller_find=False, home_shot=False, dev_save=False, wireless_settings=False, wiiload_boot=None, upload_fixture=None):
    def log_text():
        return log_path.read_text(errors='replace')

    def wait(token, start=0, timeout=14):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if token in log_text()[start:]:
                return
            if process.poll() is not None:
                break
            time.sleep(.05)
        raise RuntimeError(f'Missing {token} in {log_path}')

    def snap(name):
        subprocess.run(['import', '-window', dolphin_window(), str(out / (name + '.png'))],
                       check=True)

    def keys(sequence):
        for key in sequence:
            hbc.send_keys(ip, key)
            time.sleep(.5)

    def expect(sequence, event, picture=None):
        start = len(log_text())
        keys(sequence)
        wait(event, start)
        if picture:
            time.sleep(.45)
            snap(picture)

    def read_services():
        reply = json.loads(hbc.request(ip, b'HBCS', timeout=2))
        if reply['network'] != 'listening':
            raise RuntimeError(f"Wiiload did not report listening: {reply['network']}")
        check = {'wiiload': reply['network'], 'network_starts': reply['net_starts']}
        if debugger:
            with socket.create_connection((ip, 2828), timeout=2) as client:
                client.settimeout(2)
                gdb = debugger_status(client)
                if gdb['authorization'] != 'disarmed':
                    raise RuntimeError('Expected debugger to be disarmed')
                check['debugger'] = {'transport': gdb['transport'], 'authorization': gdb['authorization']}
        return check

    if home_shot:
        wait('name=display_fade direction=in state=complete frames=31', timeout=35)
        wait('HBC: storage scan applied: volume=Some(Sd)', timeout=25)
        if home_shot == 'icon':
            wait('name=icon_cancel_probe worker=held')
        else:
            # Let visible-page artwork finish for the ordinary Shot case.
            time.sleep(1)
        snap('home-shot-source')
        expect('h', 'name=home_overlay open=1')
        if home_shot == 'icon':
            wait('name=icon_cancel_probe worker=canceled')
        expect('ra', 'name=home_shot ok=1', 'home-shot-notice')
        events = log_text()
        if home_shot == 'icon' and not (
                0 <= events.find('name=icon_cancel_probe worker=held')
                < events.find('name=home_overlay open=1')
                and 0 <= events.find('name=icon_cancel_probe worker=canceled')
                < events.find('name=home_shot ok=1')
                and 'name=home_overlay open=0' not in events):
            raise AssertionError('Shot did not save in the same HOME session as the held icon')
        expect('h', 'name=home_overlay open=0')
        return {'success': True, 'cases': [
            {'case': ('home-shot-after-held-icon' if home_shot == 'icon'
                      else 'home-shot-frozen-bmp'), 'success': True, 'result': 0}]}

    if player_lights:
        # This visual check doesn't depend on emulated Wi-Fi starting.
        wait('name=display_fade direction=in state=complete frames=31')
        pad = RemotePipe(pipe)
        start = len(log_text())
        pad.send('PRESS Z')
        pad.button('START')
        pad.send('RELEASE Z')
        wait('name=home_overlay open=1', start)
        time.sleep(.6)
        start = len(log_text())
        for button in ('D_RIGHT', 'D_RIGHT', 'A'):
            pad.button(button)
        wait('name=home_controllers open=1', start)
        time.sleep(.5)
        snap('controllers')
        mixed = player_lights == 'mixed'
        cases = [{
            'case': f'home-player-lights-{player_lights}',
            'active_players': [1, 2] if mixed else [1],
            'matching_pixels': verify_player_lights(out / 'controllers.png', mixed),
        }]
        if controller_find:
            start = len(log_text())
            for button in ('D_UP', 'D_UP', 'A'):
                pad.button(button)
            wait('name=controller_find player=1 submitted=1', start)
            snap('controller-find')
            wait('name=controller_find_stop player=1 submitted=1', start)
            cases.append({'case': 'emulated-gamecube-find', 'start_submitted': True,
                          'stop_submitted': True})
        return {'success': True, 'cases': cases}

    if wiiload_boot:
        if wiiload_boot == 'wc24-recovery':
            wait('name=wiiload_wc24_recovery result=socket_ready', timeout=40)
        if wiiload_boot in ('retry', 'retry-home'):
            wait('name=network_auto_probe state=first_host_missing')
            if wiiload_boot == 'retry-home':
                # HOME must open before the first retry, without using Wiiload.
                wait('name=display_fade direction=in state=complete frames=31')
                pad = RemotePipe(pipe)
                pad.send('PRESS Z')
                pad.button('START')
                pad.send('RELEASE Z')
                wait('name=home_overlay open=1')
            wait('name=wiiload_auto_retry prior=NetworkUnavailable result=Ok(()) detail=Wiiload offline: No usable IP', timeout=35)
        if wiiload_boot == 'retry-home':
            events = log_text()
            if not 0 <= events.find('name=home_overlay open=1') < events.find('name=wiiload_auto_retry'):
                raise AssertionError('Automatic recovery did not occur while HOME was open')
            deadline = time.monotonic() + 15
            while True:
                try:
                    status = json.loads(hbc.request(ip, b'HBCS', timeout=1))
                    break
                except (OSError, hbc.HBCError):
                    if time.monotonic() >= deadline or process.poll() is not None:
                        raise
                    time.sleep(.1)
            if 'name=home_overlay open=0' in log_text():
                raise AssertionError('HOME closed before Wiiload recovered')
        else:
            wait('receiver state changed to Listening', timeout=40)
            status = json.loads(hbc.request(ip, b'HBCS', timeout=4))
        if status['network'] != 'listening' or status['ip'] != ip:
            raise AssertionError(f"Incorrect listener status: {status['network']}, {status['ip']}")
        if wiiload_boot in ('normal', 'wc24-recovery'):
            expected_fallback = str(wiiload_boot == 'wc24-recovery').lower()
            startup_trace = next((line for line in log_text().splitlines()
                                  if 'Wiiload network start Finished(0)' in line
                                  and 'IP Assigned, queries=' in line
                                  and f'raw=0, wc24_fallback={expected_fallback}' in line), None)
            if startup_trace is None:
                raise AssertionError('SDK startup trace did not match the tested path')
        if wiiload_boot == 'wc24-recovery' and (status['net_starts'] != 1 or
                'name=wiiload_auto_retry' in log_text()):
            raise AssertionError('WC24 recovery must complete during the first startup')
        if wiiload_boot == 'normal' and 'name=wiiload_wc24_recovery' in log_text():
            raise AssertionError('Normal startup unexpectedly used the WC24 fallback')
        min_starts = 2 if wiiload_boot in ('retry', 'retry-home') else 1
        if status['net_starts'] < min_starts:
            raise AssertionError('The expected IOS network startup was not exercised')
        if wiiload_boot == 'retry-home':
            expect('h', 'name=home_overlay open=0')
        # Known development DOL, private loopback namespace only. Measure
        # receipt independently of the separately tested application handoff.
        before = len(log_text())
        hbc.send(ip, str(upload_fixture), [])
        size = upload_fixture.stat().st_size
        wait(f'HBC: received payload ready: {size} bytes', before, timeout=45)
        return {'success': True, 'cases': [{
            'case': f'wiiload-automatic-boot-{wiiload_boot}',
            'assigned_ip': status['ip'], 'listener': status['network'],
            'network_starts': status['net_starts'], 'upload_bytes_received': size,
            'physical_or_public_internet_verified': False,
        }]}

    wait('receiver state changed to Listening')
    time.sleep(.7)
    if wireless_settings:
        def open_settings():
            expect('h', 'name=home_overlay open=1')
            expect('rra', 'name=home_controllers open=1', 'controller-roster')
            expect('ra', 'name=wireless_settings family=None', 'wireless-controller-list')

        open_settings()
        expect('a', 'name=wireless_settings family=Some(WiiRemote)', 'wireless-wii-remote')
        expect('r', 'name=wireless_remote_idle seconds=600', 'wireless-idle-ten-min')
        for family in ('JoyCon', 'Xbox', 'Generic'):
            expect('bda', f'name=wireless_settings family=Some({family})', f'wireless-{family.lower()}')
        expect('h', 'name=home_overlay open=0')
        open_settings()
        expect('a', 'name=wireless_settings family=Some(WiiRemote)')
        expect('r', 'name=wireless_remote_idle seconds=900')
        return {'success': True, 'cases': [{
            'case': 'wireless-family-settings',
            'families': ['Wii Remote', 'Joy-Con', 'Xbox', 'Generic'],
            'idle_seconds_applied': [600, 900],
            'retained_across_home_reopen': True,
            'physical_sleep_claimed': False,
        }]}

    if dev_save:
        expect('h', 'name=home_overlay open=1')
        expect('lla', 'name=home_dev_view view=Some(Actions)', 'dev-actions-tab')
        start = len(log_text())
        keys('a')
        assert 'name=home_dev_action request=' not in log_text()[start:], 'Actions tab ran a command'
        expect('rdda', 'name=home_dev_view view=Some(Log)')
        expect('b', 'name=home_dev_view view=Some(Actions)')
        start = len(log_text())
        expect('la', 'name=home_dev_action request=Save ok=0', 'dev-save-direct')
        wait('No writable installed title settings context.', start)
        expect('h', 'name=home_overlay open=0')
        return {'success': True, 'cases': [{
            'case': 'dev-save-direct-and-actions-tab', 'save_refused_without_installed_title': True,
            'selected_tab_dispatched_no_action': True,
        }]}

    if local_launch:
        wait('storage scan applied: volume=Some(Sd), apps=1')
        wait('name=display_fade direction=in state=complete frames=31')
        if local_launch == 'icon-priority':
            wait('name=icon_cancel_probe worker=held')
        before = len(log_text())
        pad = RemotePipe(pipe)
        pad.button('A')
        pad.button('A')
        wait('HBC: reading selected executable', before)
        starts_app = local_launch in ('normal', 'icon-priority')
        if local_launch == 'icon-priority':
            events = log_text()[before:]
            if not 0 <= events.find('name=icon_cancel_probe worker=canceled') < events.find('HBC: reading selected executable'):
                raise AssertionError('The icon worker did not yield to local Load')
        if starts_app:
            wait('HBC: transferring executable control', before, timeout=90)
            handoff = log_text().index('HBC: transferring executable control', before)
            wait('name=startup_scanout', handoff, timeout=30)
        elif local_launch == 'reset':
            RemotePipe(pipe).button('Y')
            wait('name=system_reset_request', before)
            wait('name=system_exit_dispatch reset=3', before, timeout=24)
        else:
            process.terminate()
            status = process.wait(timeout=25)
            shutdown = verify_dolphin_power_shutdown(log_path.read_bytes(), status, False)
            if not shutdown['success'] or not shutdown['application_power_request']:
                raise AssertionError(f'Guest Power did not complete: {shutdown}')
            if 'name=system_exit_dispatch reset=4' not in log_text()[before:]:
                raise AssertionError('HBC never dispatched console Power')
        if not starts_app and 'HBC: transferring executable control' in log_text()[before:]:
            raise AssertionError('App launched despite the console exit request')
        return {'success': True, 'cases': [{'case': f'fat32-local-launch-{local_launch}',
                'app_took_control': starts_app, 'success': True}]}
    if native_radio_info:
        # A ready emulated Remote causes HBC to report the completed identity.
        wait('local_version_after_patch: Some(LocalControllerVersion', timeout=25)
        expect('h', 'name=home_overlay open=1')
        expect('lla', 'name=home_dev_view view=Some(Actions)')
        expect('ra', 'name=home_dev_view view=Some(Info)')
        for navigation, page in [('da', 'Usb'), ('bla', 'Storage'), ('bla', 'Video'), ('bla', 'System')]:
            expect(navigation, f'name=home_dev_view view=Some(Detail({page}))',
                   'radio-system' if page == 'System' else None)
        return {'success': True, 'cases': [{'case': 'native-radio-info-emulated',
                'post_reset_identity_reported': True, 'success': True}], 'services': read_services()}
    if network_scan:
        from types import SimpleNamespace
        from test_remote_input_dolphin import client

        pad = RemotePipe(pipe)
        before = read_services()
        # Start on the fully booted browser over the loopback receiver.
        # All input while the receiver is down uses emulated Remote buttons.
        viewport = re.search(r'name=viewport width=(\d+)', log_text())
        shift = (int(viewport[1]) - 640) // 2 if viewport else 0

        def injected(button, pointer=None, release_after=True):
            for release in (False, True) if release_after else (False,):
                args = SimpleNamespace(
                    kind='logical', buttons=[] if release else [button],
                    pointer=None if release else pointer,
                    mask=0, hold_ms=120, release=release, screenshot=False,
                    left_stick=[0, 0], right_stick=[0, 0], triggers=[0, 0], scroll=0,
                )
                client.send_packet(ip, 4299, client.make_packet(args))

        def point(x, y, target, index, release_after=True):
            start = len(log_text())
            injected('a', (x + shift, y), release_after)
            wait(f'target={target} index={index}', start)

        injected('1')
        time.sleep(.5)
        point(150, 330, 'option', 8)
        time.sleep(.4)
        snap('network-settings')
        attempts = 1 if network_scan == 'delayed' else 2
        for attempt in range(attempts):
            start = len(log_text())
            # A timed press releases locally; the receiver may already be
            # closed before a separate release packet could be acknowledged.
            point(124, 420, 'network_option', 6, release_after=False)
            wait('name=network_scan_begin', start)
            if network_scan == 'delayed':
                wait('name=network_scan_frame state=waiting', start)
                pad.button('B')  # Dismiss progress and try to start another scan.
                pad.button('A')
                wait('name=network_scan_busy', start)
                if 'name=network_scan_complete' in log_text()[start:]:
                    raise RuntimeError('The second request was not tested during the active scan')
                wait('name=network_scan_wait state=worker_pending', start, timeout=25)
                snap(f'network-scan-wait-{attempt + 1}')
            wait('name=network_scan_complete status=error restart=ok ui=notice',
                 start, timeout=45)
            wait('name=network_scan_receiver_recovery state=Listening', start)
            snap(f'network-scan-result-{attempt + 1}')
            if attempt + 1 < attempts:
                pad.button('B')
        after = read_services()
        if after['network_starts'] != before['network_starts'] + attempts:
            raise RuntimeError('Expected one listener restart per completed scan')
        return {'success': True, 'cases': [{
            'case': 'network-scan-' + network_scan, 'scans': attempts, 'success': True,
            'listener': after, 'scope': 'Dolphin synthetic scan; no physical radio',
        }]}
    if wii_ir:
        with x11_remote() as remote:
            remote.button('hide', True)
            snap('pointer-hidden')
            remote.axes(.30, .47)
            remote.button('hide', False)
            try:
                wait('name=pointer_ready', timeout=6)
            finally:
                snap('pointer-left')
            remote.axes(.70, .53)
            snap('pointer-right')
            remote.button('hide', True)
            snap('pointer-hidden-again')
        pictures = ['pointer-hidden.png', 'pointer-left.png', 'pointer-right.png',
                    'pointer-hidden-again.png']
        first_hidden, left, right, last_hidden = [bare_pointer_pixels(out / p) for p in pictures]
        if first_hidden is not None or left is None or right is None or last_hidden is not None:
            raise RuntimeError('Expected finger to appear, move, and disappear in fixture screenshots')
        if min(left['white_pixels'], right['white_pixels']) < 100 or right['x'] - left['x'] < 100:
            raise RuntimeError('Expected substantial rightward movement of the onscreen finger')
        return {'success': True, 'cases': [{
            'case': 'bare-wii-remote-ir', 'success': True, 'result': 0,
            'pictures': pictures, 'finger_pixel_positions': [left, right],
        }]}
    if remote_reset:
        expect('h', 'name=home_overlay open=1')
        keys('ll')
        expect('a', 'name=home_dev_view view=Some(Actions)')
        expect('rdda', 'name=home_dev_view view=Some(Log)')
        expect('b', 'name=home_dev_view view=Some(Actions)')
        expect('dla', 'name=home_dev_action request=ResetRemoteQueues ok=1', 'rust-dev-reset')
        return {'success': True, 'cases': [
            {'case': 'dev-remote-output-restore', 'success': True, 'result': 0},
        ], 'services': read_services()}
    if clock_sync:
        wait('name=display_fade direction=in state=complete frames=31')
        def session_clock(expected, picture):
            wait(expected)
            time.sleep(.35)
            snap(picture)

        import struct
        from concurrent.futures import ThreadPoolExecutor
        # Bound to the private Dolphin guest gateway; no public NTP packets.
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as peer:
            peer.bind((ip, 49123))
            peer.settimeout(35)
            def reply():
                request, client = peer.recvfrom(512)
                if len(request) != 48 or request[0] & 7 != 3:
                    raise RuntimeError('Unexpected clock request')
                outbuf = bytearray(48)
                outbuf[0] = (4 << 3) | 4
                outbuf[1] = 1
                outbuf[24:32] = request[40:48]
                ts = struct.pack('>I', (int(time.time()) + 2208988800) & 0xffffffff)
                outbuf[32:36] = ts
                outbuf[40:44] = ts
                bad = bytearray(outbuf)
                bad[24] ^= 0x80
                peer.sendto(bad, client)
                time.sleep(.3)
                peer.sendto(outbuf, client)
            if clock_restart_overlap:
                before = read_services()
                expect('h', 'name=home_overlay open=1')
                time.sleep(1.4)
                expect('lla', 'name=home_dev_view view=Some(Actions)')
                time.sleep(1.4)
                expect('rddda', 'name=home_dev_action request=RefreshClock ok=1')
                packet, _ = peer.recvfrom(512)
                if len(packet) != 48:
                    raise RuntimeError('Clock socket never sent its local request')
                expect('h', 'name=home_overlay open=0')
                expect('h', 'name=home_overlay open=1')
                time.sleep(1.4)
                keys('la')
                offset = len(log_text())
                # From About, this drawer uses its existing Restart shortcut.
                keys('dda')
                wait('name=network_clock_drain state=waiting action=RestartNetwork', offset)
                wait('name=network_clock_drain state=released action=RestartNetwork', offset)
                wait('receiver state changed to Listening', offset)
                after = read_services()
                if after['network_starts'] != before['network_starts'] + 1:
                    raise RuntimeError('Expected exactly one restart after clock release')
                return {'success': True, 'cases': [{'case': 'clock-restart-overlap',
                        'success': True}], 'before': before, 'after': after}
            with ThreadPoolExecutor(1) as pool:
                expect('h', 'name=home_overlay open=1')
                time.sleep(1.4)  # don't send keys during the HOME strip slide
                keys('lla')
                wait('name=home_dev_view view=Some(Actions)')
                time.sleep(1.4)  # DEV drawer drops input until its slide settles
                check = pool.submit(reply)
                start = len(log_text())
                hbc.send_keys(ip, 'rddda')
                wait('name=home_dev_action request=RefreshClock ok=1', start, timeout=35)
                check.result()
                session_clock('name=home_clock_sync ok=1', 'rust-dev-clock-synced')
                offset = len(log_text())
                keys('a')  # no server response on this request
                request, _ = peer.recvfrom(512)
                if len(request) != 48:
                    raise RuntimeError('The silent test did not reach the time server')
                # Close while the server is still silent. Wait for the second
                # HOME open, not the one from the verified successful request.
                keys('h')
                wait('name=home_overlay open=0', offset)
                if 'name=home_clock_sync ok=0 notice=' in log_text()[offset:]:
                    raise RuntimeError('HOME exit did not beat the time-server deadline')
                reopen = len(log_text())
                keys('h')
                wait('name=home_overlay open=1', reopen)
                time.sleep(1.4)
                keys('lla')
                wait('name=home_clock_sync ok=0 notice=No time server: time.cloudflare.com: no reply in 3 s', offset, timeout=30)
                snap('rust-dev-clock-timeout')
            expect('h', 'name=home_overlay open=0')
        return {'success': True,
                'cases': [{'case':'dev-sntp-reply-and-timeout','success':True,'result':0}],
                'after_operation':read_services()}
    if hbc_exit:
        expect('h','name=home_overlay open=1')
        keys('la')
        action, reset = ('da',3) if hbc_exit == 'system' else ('dra',4)
        expect(action, f'name=system_exit_dispatch reset={reset}')
        return {'success':True,'cases':[{'case':'hbc-dispatch-'+hbc_exit,'success':True,'result':0}],
                'reset_dispatched':reset,'completion_claimed':False}
    if hbc_actions:
        before = read_services()
        expect('h', 'name=home_overlay open=1')
        keys('la')
        time.sleep(.4)
        snap('hbc-before-about')
        expect('a', 'name=home_overlay open=0', 'hbc-about')
        os.write(pipe,b'PRESS B\n')
        time.sleep(.16)
        os.write(pipe,b'RELEASE B\n')
        time.sleep(.7)
        expect('h', 'name=home_overlay open=1')
        keys('la')
        offset = len(log_text())
        keys('dda')
        wait('name=home_overlay open=0',offset)
        wait('name=wiiload_manual_restart stage=stop_requested', offset)
        wait('name=wiiload_manual_restart stage=restarted', offset)
        deadline = time.monotonic()+22
        while time.monotonic()<deadline:
            try:
                after = read_services()
                if after['network_starts'] > before['network_starts']:
                    break
            except (OSError, RuntimeError, hbc.HBCError):
                pass
            time.sleep(.3)
        else:
            raise RuntimeError('Wiiload did not return after HBC Restart network')
        snap('hbc-network-restarted')
        return {'success': True,'cases':[{'case':'hbc-about-and-network-restart',
                'success':True,'result':0}], 'before':before,'after':after}
    if save_faces:
        time.sleep(5)
        expect('h', 'name=home_overlay open=1')
        keys('la')
        notices = {
            'save': 'ok=1 notice=Saved and loaded the Mii faces.',
            'missing': 'ok=0 notice=No face pack in sd:/mii-import.',
            'invalid': 'ok=0 notice=The staged face pack is invalid.',
            'preserve': 'ok=0 notice=Existing invalid file left unchanged.',
        }
        if save_faces == 'save':
            offset = len(log_text())
            expect('ddra', 'name=save_mii_faces_started', 'saving-mii-faces')
            wait('name=save_mii_faces ' + notices[save_faces], offset, timeout=150)
            time.sleep(.5)
            snap('save-mii-faces')
            expect('a', 'name=save_mii_faces ok=1 notice=Mii faces already saved.', 'already-saved')
        else:
            expect('ddra', 'name=save_mii_faces ' + notices[save_faces], 'save-mii-faces')
        expect('h', 'name=home_overlay open=0')
        if save_faces == 'save':
            wait('name=mii_native_model ok=1')
        return {'success': True, 'cases': [{
            'case': 'save-mii-faces-' + save_faces, 'success': True, 'result': 0,
        }], 'after_operation': read_services()}
    if mii_movements or mii_carry:
        if mii_movements:
            wait('name=mii_native_assets ok=1')
            wait('name=mii_native_model ok=1')
        else:
            # The IR carry path also works with built-in faces and bodies.
            wait('name=mii_avatar_load status=ok')
        time.sleep(5)
        if mii_carry:
            with x11_remote() as remote:
                remote.axes(.5, .5)
                wait('name=pointer_ready', timeout=4)
                remote.button('hide', True)  # HOME navigation uses the D-pad, not IR.
                expect('h', 'name=home_overlay open=1')
                keys('la')
                expect('ddda', 'name=mii_playground open=1', 'mii-stand')
                remote.button('hide', False)
                for control, count, screenshot in [
                    ('+', 4, 'mii-zoom-max'), ('+', 2, 'mii-zoom-max-after-extra'),
                    ('-', 10, 'mii-zoom-min'), ('-', 2, 'mii-zoom-min-after-extra'),
                    ('+', 6, 'mii-zoom-reset'),
                ]:
                    for _ in range(count):
                        remote.button(control, True)
                        remote.button(control, False)
                    snap(screenshot)
                landings = []
                for first, second, lifted_y, expected in [
                    ('A', 'B', .45, 'Soft'),
                    ('B', 'A', .14, 'Hard'),
                ]:
                    remote.axes(.5, .5)
                    snap('mii-aimed-' + expected.lower())
                    offset = len(log_text())
                    remote.button(first, True)
                    remote.button(second, True)
                    wait('name=mii_play_carry phase=held', offset)
                    remote.axes(.5, lifted_y)
                    snap('mii-held-' + expected.lower())
                    remote.button(second, False)
                    remote.button(first, False)
                    wait('name=mii_play_carry phase=landed kind=' + expected, offset, timeout=4)
                    drop = re.search(r'name=mii_play_carry phase=dropped lift=(\d+)', log_text()[offset:])
                    if not drop or int(drop[1]) < 10:
                        raise RuntimeError(f'Expected a visible {expected} lift, got {drop}')
                    landings.append({'order': first + '+' + second, 'lift': int(drop[1]),
                                     'kind': expected})
                    time.sleep(.55)
                    snap('mii-landed-' + expected.lower())
                expect('b', 'name=mii_playground open=0', 'mii-browser-return')
            return {'success': True, 'cases': [
                {'case': 'mii-playground-emulated-ir-carry', 'success': True, 'result': 0},
            ], 'landings': landings, 'after': read_services()}
        expect('h', 'name=home_overlay open=1')
        keys('la')
        expect('ddda', 'name=mii_playground open=1', 'mii-stand')
        if mii_movements:
            if mii_motion_source in ('sd', 'authored'):
                # The original order is exposed by the SD archive, not the
                # old procedural indexes. The checked-in fixture starts Run.
                expect('ra', 'name=mii_play_choice tab=Moves item=1', 'mii-run')
                wait('name=mii_motion_source mode=sd cue=Asset(0)')
                if mii_motion_source == 'authored':
                    wait('name=mii_body_source mode=sd bones=8 triangles=72')
                    wait('name=mii_fx_draw source=sd cue=Asset(0) count=')
                    snap('mii-sd-body-and-effects')
                    expect('rra', 'name=mii_play_choice tab=Moves item=3')
                    wait('name=mii_motion_source mode=sd cue=Asset(2)')
                    wait('name=mii_fx_draw source=sd cue=Asset(2) count=')
                    snap('mii-sd-catnap-and-effects')
                    expect('llla', 'name=mii_play_choice tab=Moves item=0')
                else:
                    expect('la', 'name=mii_play_choice tab=Moves item=0')
            else:
                expect('ra', 'name=mii_play_choice tab=Moves item=1', 'mii-wave')
                expect('r' * 6 + 'a', 'name=mii_play_choice tab=Moves item=7', 'mii-walk')
                expect('ra', 'name=mii_play_choice tab=Moves item=8', 'mii-run')
                if mii_motion_source == 'invalid':
                    wait('name=mii_motion_file body=0 ok=0')
                    wait('name=mii_motion_file body=1 ok=0')
                if mii_motion_source in ('builtin', 'invalid') and 'name=mii_motion_source mode=sd' in log_text():
                    raise RuntimeError('Unexpected SD animation when built-in moves were expected')
                expect('ra', 'name=mii_play_choice tab=Moves item=9', 'mii-talk')
                expect('ra', 'name=mii_play_choice tab=Moves item=10', 'mii-catnap')
                expect('ra', 'name=mii_play_choice tab=Moves item=11', 'mii-get-up')
                expect('ra', 'name=mii_play_choice tab=Moves item=0')
            keys('ura')
            expect('drrrr' + 'a', 'name=mii_play_choice tab=Poses item=4', 'mii-look-up')
            expect('rrra', 'name=mii_play_choice tab=Poses item=7', 'mii-freeze')
            expect('a', 'name=mii_play_choice tab=Poses item=7')
            expect('ra', 'name=mii_play_choice tab=Poses item=8', 'mii-icon')
            expect('ra', 'name=mii_play_choice tab=Poses item=0')

            expect('b', 'name=mii_playground open=0', 'mii-browser-return')
            action_case = {
                'sd': 'mii-playground-sd-chr0',
                'authored': 'mii-playground-sd-mesh-rig-and-fx',
                'invalid': 'mii-playground-invalid-chr0-fallback',
            }.get(mii_motion_source, 'mii-playground-procedural-movements')
            return {'success': True, 'cases': [
                {'case': action_case, 'success': True, 'result': 0},
                {'case': 'mii-playground-native-poses', 'success': True, 'result': 0},
            ], 'after': read_services()}

    if mii_swap:
        from PIL import Image

        def press(button, target=None):
            offset = len(log_text())
            os.write(pipe, f'PRESS {button}\n'.encode())
            time.sleep(.24)
            os.write(pipe, f'RELEASE {button}\n'.encode())
            if target:
                wait(target, offset)
            return offset

        def choose():
            offset = press('A')
            wait('name=mii_picker_view open=0', offset)
            wait('name=mii_choice status=session_only', offset)
            press('B')  # Dismiss the expected direct-DOL settings notice.
            return offset

        def shirt_pixels(name, orange=False):
            # This fixture's model has a red torso. Compare its silhouette,
            # not the animated blue bubbles, and never use a user Mii.
            with Image.open(out / (name + '.png')) as image:
                image = image.convert('RGB')
                width, height = image.size
                return {
                    (x, y) for y in range(int(.40 * height), int(.85 * height))
                    for x in range(int(.01 * width), int(.21 * width))
                    if (rgb := image.getpixel((x, y)))[0] > 100
                    and (0.42 * rgb[0] < rgb[1] < 0.70 * rgb[0] and rgb[2] < 0.35 * rgb[0]
                         if orange else rgb[0] > rgb[1] * 1.6 and rgb[0] > rgb[2] * 1.5)
                }

        wait('name=mii_native_assets ok=1')
        wait('name=mii_native_model ok=1')
        if mii_swap == 'with-fx':
            wait('name=mii_fx_file ok=1')
        elif 'name=mii_fx_file ok=1' in log_text():
            raise RuntimeError('Expected no effect archive')
        wait('name=display_fade direction=in state=complete frames=31')
        snap('mii-browser-idle')
        time.sleep(4.2)
        snap('mii-browser-wave')
        idle, wave = shirt_pixels('mii-browser-idle'), shirt_pixels('mii-browser-wave')
        if min(len(idle), len(wave)) < 20 or len(idle ^ wave) < 20:
            raise RuntimeError('Expected a moving native browser figure')
        marker = 'name=mii_change_poof source=sd count='
        if marker in log_text():
            raise RuntimeError('First browser Mii emitted switch smoke')

        press('B', 'name=mii_picker_view open=1 entries=20')
        choose()
        time.sleep(.45)  # Let the browser render again before checking same-choice smoke.
        if marker in log_text():
            raise RuntimeError('Choosing the same Mii emitted switch smoke')
        press('B', 'name=mii_picker_view open=1 entries=20')
        press('D_RIGHT', 'name=mii_picker_view open=1 entries=20 page=1 pages=2 portraits=15 focus=1')
        offset = choose()
        if mii_swap == 'with-fx':
            wait(marker, offset, timeout=4)
            if log_text().count(marker) != 1:
                raise RuntimeError('Expected exactly one switch smoke event')
        elif marker in log_text():
            raise RuntimeError('Switch smoke played without an effect archive')
        time.sleep(.08)  # Allow the emitted GX frame to reach scanout.
        snap('mii-browser-switched')
        before = len(shirt_pixels('mii-browser-idle', orange=True))
        after = len(shirt_pixels('mii-browser-switched', orange=True))
        if after < 50 or after < 2 * before:
            raise RuntimeError(f'Expected the next fixture Mii’s orange shirt, got {before} → {after}')

        return {'success': True, 'cases': [
            {'case': 'native-mii-browser-swap-' + mii_swap, 'success': True, 'result': 0},
        ], 'changed_silhouette_pixels': len(idle ^ wave), 'switch_smoke': marker in log_text(),
                'orange_torso_pixels': [before, after],
                'after': read_services()}

    if native_mii:
        wait('name=mii_native_assets ok=1')
        wait('name=mii_native_model ok=1')
    if hbc_menu or native_mii:
        time.sleep(5)  # let Dolphin's renderer OSD expire before screenshots
        if native_mii:
            snap('rust-mii-browser')
        expect('h', 'name=home_overlay open=1')
        keys('la')
        time.sleep(.4)
        snap('rust-hbc-panel')
        expect('ddda', 'name=mii_playground open=1', 'rust-mii-playground')
        keys('ra')     # Wave on Moves.
        snap('rust-mii-wave')
        keys('urra')   # Select Faces.
        keys('drra')   # Smile.
        snap('rust-mii-faces')
        during = read_services()
        expect('b', 'name=mii_playground open=0', 'rust-browser-return')
        cases = [{'case': 'hbc-menu-mii-playground', 'success': True, 'result': 0}]
        if native_mii:
            offset = len(log_text())
            def press(button):
                os.write(pipe, f'PRESS {button}\n'.encode())
                time.sleep(.16)
                os.write(pipe, f'RELEASE {button}\n'.encode())

            press('B')
            wait('name=mii_picker open=1', offset)
            wait('name=mii_native_thumbnail ready=15 ok=1', offset)
            time.sleep(.45)
            snap('rust-mii-picker')
            move = len(log_text())
            press('D_RIGHT')
            wait('name=mii_native_model ok=1', move)
            turned = len(log_text())
            press('R')
            wait('name=mii_picker_view open=1 entries=20 page=2', turned)
            wait('name=mii_native_thumbnail ready=5 ok=1', turned)
            time.sleep(.45)
            if 'name=mii_picker_view open=1 entries=20 page=1' in log_text()[turned:]:
                raise RuntimeError('One page press wrapped back to page 1')
            snap('rust-mii-picker-page-2')
            if 'name=mii_native_thumbnail' in log_text() and re.search(
                r'name=mii_native_thumbnail ready=\d+ ok=0', log_text()
            ):
                raise RuntimeError('A native thumbnail could not be generated')
            if 'native Mii model rejected' in log_text() or 'native Mii expression ' in log_text():
                raise RuntimeError('The requested native appearance or expression failed')
            cases.append({'case': 'native-mii-browser-playground-picker', 'success': True, 'result': 0})
        return {'success': True, 'cases': cases, 'during_playground': during,
                'after_playground': read_services()}

    result = {'before_controllers': read_services()}
    expect('h', 'name=home_overlay open=1')
    expect('rra', 'name=home_controllers open=1', 'controllers')
    result['controllers_open'] = read_services()
    expect('a', 'name=controller_discovery accepted=1')
    result['after_scan_started'] = read_services()
    expect('b', 'name=home_controllers open=0')
    result['after_controllers'] = read_services()
    if debugger:
        result.update(success=True, cases=[{'case': 'controllers-both-ports', 'success': True, 'result': 0}])
        return result

    keys('llll')
    expect('a', 'name=home_dev_view view=Some(Actions)', 'rust-dev-actions')
    expect('ra', 'name=home_dev_view view=Some(Info)', 'rust-dev-info')
    for navigation, page in [('da', 'Usb'), ('bla', 'Storage'), ('bla', 'Video'),
                             ('bla', 'System'), ('brrrra', 'Network')]:
        expect(navigation, f'name=home_dev_view view=Some(Detail({page}))',
               'rust-dev-' + page.lower())
    expect('h', 'name=home_overlay open=0')
    expect('h', 'name=home_overlay open=1')
    keys('ll')
    expect('a', 'name=home_dev_view view=Some(Actions)')
    expect('rdda', 'name=home_dev_view view=Some(Log)', 'rust-dev-log')
    expect('b', 'name=home_dev_view view=Some(Actions)')
    # Clock and output restoration have their own isolated probe modes.
    # A directly booted DOL may lack writable installed-title settings.
    # The guard must either save normally or give an explicit refusal.
    offset = len(log_text())
    expect('la', 'name=home_dev_action request=Save')
    action_log = log_text()[offset:]
    save_succeeded = 'request=Save ok=1' in action_log
    if not save_succeeded:
        # The failure label is read after the action marker and detail report.
        wait('HBC HOME:', offset)
        action_log = log_text()[offset:]
        if 'No writable installed title settings context.' in action_log:
            save_refusal = 'Save safely refused: needs installed title'
        elif 'Original settings were preserved after a load failure.' in action_log:
            save_refusal = 'Save safely refused: unreadable prior settings'
        else:
            raise RuntimeError(f'Unexplained settings refusal: {action_log[-500:]}')
        snap('rust-dev-save-refusal')
    expect('rua', 'name=home_dev_pause active=1', 'rust-dev-pause')
    expect('b', 'name=home_dev_pause active=0', 'rust-dev-resume')
    expect('h', 'name=home_overlay open=0')
    result['dev'] = {
        'views': ['Actions', 'Info', 'USB', 'Storage', 'Video', 'System', 'Network', 'Log'],
        'actions': ['Save succeeded' if save_succeeded else save_refusal,
                    'Pause and resume observed'],
    }
    result.update(success=True, cases=[
        {'case': 'dev-actions-log-pause', 'success': True, 'result': 0},
        {'case': 'dev-info-five-pages', 'success': True, 'result': 0},
    ])
    return result


if __name__ == '__main__':
    main()
