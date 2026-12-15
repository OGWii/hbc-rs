"""Qualify Dolphin NoGUI twice with the SDK hbc_return_probe, not HBC itself."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

from dolphin_test_support import (
    Blocked, Debugger, LocalDebuggerEndpoint, dol_entry_offset, unattended_command,
    verified_artifact, write_dolphin_config,
)


def check_console(console, backend):
    reports = list(re.finditer(r'\[OSREPORT\]: HBC_RETURN_PROBE: ([^\r\n]*)', console))
    messages = [match.group(1) for match in reports]
    if messages != ['entered', 'system init complete', 'requesting HBC return']:
        raise RuntimeError(f'Unexpected return probe reports: {messages}')
    ios = re.findall(r'\[IOS\]: Starting IOS ([0-9a-fA-F]+)', console[:reports[0].start()])
    if not ios or ios[-1].lower() != '000000010000003a':
        raise RuntimeError('No active IOS58 before the probe')
    if '[CORE]: Wii FS Cleanup:' not in console[reports[-1].end():]:
        raise RuntimeError('No Wii filesystem cleanup after the probe')
    display_name = 'OpenGL' if backend == 'OGL' else backend
    if not any(line.startswith('Dolphin ') and display_name in line.split(' | ')
               for line in console.splitlines()):
        raise RuntimeError(f'No Dolphin startup line for the selected backend: {backend}')
    return messages


def check_runs(runs):
    if len(runs) != 2 or not all(run['success'] and run['profile_removed'] for run in runs):
        raise RuntimeError('Two successful runs are required')
    if any(runs[0][key] == runs[1][key] for key in ('profile', 'pid')):
        raise RuntimeError('The two runs must use different profiles and processes')


def execute_probe(debug, names, entry, expected, result):
    result['initial_stop'] = debug.command('?')
    result['entry_pc'] = int(debug.command('p40'), 16)
    result['entry_bytes'] = debug.memory(entry, len(expected)).hex()
    if result['entry_pc'] != entry or result['entry_bytes'] != expected.hex():
        raise RuntimeError('Guest entry does not match the probe DOL')
    for name in ('main', 'ogc_system_sys::sys_exit_to_loader'):
        address = names[name]
        debug.breakpoint(address)
        debug.send('c')
        result[name] = debug.stopped_at(address)
        debug.breakpoint(address, False)
    result['status'] = int(debug.command('p3'), 16)
    if result['status'] != 0:
        raise RuntimeError(f"Guest requested exit with status {result['status']}")
    # This is a request to return, not evidence of a subsequent HBC boot.
    debug.send('c')


def connect(process, endpoint):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError('Dolphin exited before the initial debugger stop')
        try:
            return endpoint.connect(timeout=.5)
        except OSError:
            time.sleep(.05)
    raise TimeoutError('No private Dolphin debugger socket')


def shutdown(process, result):
    result['forced'] = False
    result['termination_requested'] = process.poll() is None
    if result['termination_requested']:
        process.terminate()
    try:
        result['exit_code'] = process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        result['forced'] = True
        process.kill()
        result['exit_code'] = process.wait(timeout=5)


def front_pid():
    """Read a macOS foreground sample. Do not store any application identity."""
    tool = shutil.which('lsappinfo') if sys.platform == 'darwin' else None
    if not tool:
        return None
    try:
        front = subprocess.check_output([tool, 'front'], text=True, timeout=2).strip()
        info = subprocess.check_output(
            [tool, 'info', '-only', 'pid', '-app', front], text=True, timeout=2)
    except (OSError, subprocess.SubprocessError):
        return None
    match = re.search(r'pid\s*=\s*(\d+)', info)
    return int(match[1]) if match else None


def run_probe(profile, console, command, backend, names, entry, expected, result):
    config = profile / 'Config'
    config.mkdir()
    write_dolphin_config(config, '[Core]\nCPUThread=False\nWiiSDCard=False\n'
                         '[Interface]\nConfirmStop=False\nUsePanicHandlers=False\n'
                         '[DSP]\nBackend=No Audio Output\n')
    (config / 'Logger.ini').write_text(
        '[Options]\nWriteToConsole=True\nWriteToWindow=False\nVerbosity=4\n'
        '[Logs]\nOSREPORT=True\nCORE=True\nBOOT=True\nIOS=True\n')
    endpoint = LocalDebuggerEndpoint(profile)
    endpoint.require_unused()
    result['command'] = [*command, '-v', backend, '-u', str(profile), '-C', endpoint.config,
                         '-C', 'Dolphin.Interface.DebugModeEnabled=True']
    before = front_pid()
    start = time.monotonic()
    with console.open('xb') as output:
        process = subprocess.Popen(result['command'], stdin=subprocess.DEVNULL,
                                   stdout=output, stderr=subprocess.STDOUT)
        result['pid'] = process.pid
        try:
            with connect(process, endpoint) as connection:
                during = front_pid()
                result['foreground_is_emulator'] = None if during is None else during == process.pid
                if result['foreground_is_emulator']:
                    raise RuntimeError('Dolphin has foreground focus')
                execute_probe(Debugger(connection, names), names, entry, expected, result)
                time.sleep(.25)
        finally:
            shutdown(process, result)
            endpoint.remove_socket()
            result['elapsed_seconds'] = time.monotonic() - start
            result['socket_removed'] = not endpoint.path.exists()
            after = front_pid()
            result['same_foreground_after'] = None if None in (before, after) else before == after
    if result['forced'] or result['exit_code'] != 0 or not result['socket_removed']:
        raise RuntimeError('Dolphin did not shut down cleanly')
    result['reports'] = check_console(console.read_text(errors='replace'), backend)
    result['success'] = True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--dol', type=Path, required=True)
    parser.add_argument('--elf', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True, help='New receipt directory')
    parser.add_argument('--work-dir', type=Path, required=True, help='Short private scratch path')
    parser.add_argument('--sdk-root', type=Path, default=Path(__file__).resolve().parents[2] / 'libogc-rs')
    parser.add_argument('--dolphin', type=Path, help='Defaults to DOLPHIN_NOGUI or PATH')
    parser.add_argument('--graphics-backend', required=True, help='Use Metal on macOS',
                        choices=['Metal', 'Null', 'Software Renderer', 'Vulkan', 'OGL'])
    args = parser.parse_args()
    binary = args.dolphin or os.getenv('DOLPHIN_NOGUI') or shutil.which('dolphin-emu-nogui')
    try:
        command = unattended_command(binary, screenshots=False)
    except Blocked as error:
        parser.error(str(error))
    workspace = args.work_dir.resolve()
    (workspace / 'tmp').mkdir(parents=True, exist_ok=True)
    dol, elf = args.dol.resolve(), args.elf.resolve()
    names, digest, manifest = verified_artifact(dol, elf, workspace, args.sdk_root.resolve())
    if (manifest['target'] != 'hbc_return_probe' or manifest['package'] != 'ogc-system-probe'
            or manifest['development'] or manifest['features']
            or manifest['elf_sha256'] != hashlib.sha256(elf.read_bytes()).hexdigest()):
        parser.error('Use the normal hbc_return_probe DOL and its matching ELF')
    data = dol.read_bytes()
    entry, offset = dol_entry_offset(data)
    if names['_start'] != entry or digest != hashlib.sha256(data).hexdigest():
        parser.error('Probe entry or content changed')
    args.output.mkdir(mode=0o700, parents=True, exist_ok=False)
    command += ['-e', str(dol)]
    runs = []
    report = {'schema': 'hbc-rs NoGUI probe v1', 'success': False, 'build': manifest,
              'emulator_sha256': hashlib.sha256(Path(command[0]).read_bytes()).hexdigest(),
              'runs': runs}
    try:
        for index in (1, 2):
            console = args.output / f'console-{index}.log'
            profile = tempfile.TemporaryDirectory(prefix='probe-', dir=workspace)
            run = {'profile': profile.name, 'console': console.name, 'success': False}
            runs.append(run)
            try:
                with profile as temp:
                    run_probe(Path(temp), console, command, args.graphics_backend,
                              names, entry, data[offset:offset + 32], run)
            finally:
                run['profile_removed'] = not Path(profile.name).exists()
        check_runs(runs)
        report['success'] = True
    except (RuntimeError, OSError, ValueError, subprocess.SubprocessError) as error:
        report['error'] = f'{type(error).__name__}: {error}'
        print(report['error'], file=sys.stderr)
    finally:
        (args.output / 'result.json').write_text(json.dumps(report, indent=2) + '\n')
    return 0 if report['success'] else 1


if __name__ == '__main__':
    sys.exit(main())
