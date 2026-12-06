import argparse, json, pathlib, socket, subprocess, time
from dolphin_capture_config import configure_capture_profile
from dolphin_test_support import Debugger
from capture_startup_frames import yuyv_png

root = pathlib.Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument('--dol', type=pathlib.Path, default=root / 'target/hbc-rs-startup.dol')
parser.add_argument('--elf', type=pathlib.Path, default=root / 'target/powerpc-nintendo-none/release/hbc-rs')
parser.add_argument('--output', type=pathlib.Path, default=root / 'target')
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
user_dir = args.output / 'dolphin-profile'
user_dir.mkdir(parents=True, exist_ok=True)
configure_capture_profile(user_dir)
port = 55264
log = open(args.output / 'dolphin.log', 'w')
proc = subprocess.Popen(['/Applications/Dolphin.app/Contents/MacOS/Dolphin', '-b', '-u', str(user_dir), '-e', str(args.dol), '-C', f'Dolphin.General.GDBPort={port}'], stdout=log, stderr=log)
s = None
debugger = None

symbols = subprocess.check_output(
    ['/opt/homebrew/opt/llvm/bin/llvm-nm', '-nC', str(args.elf)],
    text=True,
)
addresses = {}
for line in symbols.splitlines():
    for name in ('FRAMEBUFFER', 'GX_FRAMEBUFFER', 'WIDTH', 'HEIGHT'):
        symbol_name = name if name == 'GX_FRAMEBUFFER' else 'diagnostics::wii::' + name
        if symbol_name + ' ' in line or line.split()[-1] == symbol_name:
            addresses[name] = int(line.split()[0], 16)
if len(addresses) != 4:
    raise RuntimeError('Could not find diagnostic framebuffer symbols in the ELF')
try:
    for attempt in range(80):
        try:
            s = socket.create_connection(('127.0.0.1', port), timeout=.5)
            break
        except OSError:
            if proc.poll() is not None:
                raise RuntimeError('Dolphin exited: ' + str(proc.returncode))
            time.sleep(.1)
    if not s:
        raise RuntimeError('Dolphin debugger port did not open')
    s.settimeout(10)
    debugger = Debugger(s, addresses)
    print('symbols', {name: hex(address) for name, address in addresses.items()}, flush=True)
    print('initial', debugger.command('?'), flush=True)
    debugger.send('c')
    time.sleep(8)
    s.sendall(b'\x03')
    stop = debugger.stopped()
    print('stop', stop, flush=True)
    first_read = debugger.command(f"m{addresses['FRAMEBUFFER']:x},4")
    print('framebuffer symbol read', repr(first_read), flush=True)
    pointer = int.from_bytes(bytes.fromhex(first_read), 'big')
    gx_pointer = int.from_bytes(debugger.memory(addresses['GX_FRAMEBUFFER'], 4), 'big')
    width = int.from_bytes(debugger.memory(addresses['WIDTH'], 4), 'big')
    height = int.from_bytes(debugger.memory(addresses['HEIGHT'], 4), 'big')
    print('framebuffer', hex(pointer), width, height, flush=True)
    if pointer and 0 < width <= 1024 and 0 < height <= 1024:
        length = ((width+15)&~15) * height * 2
        content = bytearray()
        for offset in range(0, length, 4096):
            content.extend(debugger.memory(pointer+offset, min(4096,length-offset)))
        (args.output/'cpu-framebuffer.yuyv').write_bytes(content)
        (args.output/'cpu-framebuffer.png').write_bytes(yuyv_png(width, height, content))
    if gx_pointer and 0 < width <= 1024 and 0 < height <= 1024:
        length = ((width+15)&~15) * height * 2
        content = bytearray()
        for offset in range(0, length, 4096):
            content.extend(debugger.memory(gx_pointer+offset, min(4096,length-offset)))
        (args.output/'gx-framebuffer.yuyv').write_bytes(content)
        (args.output/'gx-framebuffer.png').write_bytes(yuyv_png(width, height, content))
    (args.output/'capture.json').write_text(json.dumps({'stop':stop, 'framebuffer':pointer, 'gx_framebuffer':gx_pointer, 'width':width,'height':height},indent=2))
finally:
    if s:
        s.close()
    proc.terminate()
    try:
        proc.wait(timeout=3)
    except subprocess.TimeoutExpired:
        proc.kill()
    log.close()
