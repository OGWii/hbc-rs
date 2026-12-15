"""Shared Dolphin debugger transport for emulator acceptance tests."""
import configparser
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import time
from struct import unpack_from


class Blocked(RuntimeError):
    """The required test capability is unavailable. No process was started."""


def unattended_command(binary, *, screenshots, nand_title=False):
    if screenshots:
        raise Blocked('This mode requires Dolphin GUI screenshot hotkeys; no unattended capture backend')
    if not binary:
        raise Blocked('No Dolphin NoGUI executable selected; the GUI cannot preserve focus')
    path = Path(binary).resolve()
    if (path.name != 'dolphin-emu-nogui' or not path.is_file() or not os.access(path, os.X_OK)
            or any(part.endswith('.app') for part in path.parts)):
        raise Blocked('Expected an executable dolphin-emu-nogui outside any GUI bundle')
    try:
        help_text = subprocess.run([str(path), '--help'], stdin=subprocess.DEVNULL,
                                   stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                   check=True, timeout=5, text=True).stdout
    except (OSError, subprocess.SubprocessError) as error:
        raise Blocked(f'Unable to verify Dolphin NoGUI: {error}') from error
    if (not all(option in help_text for option in ('--platform', '--config', '--user', '--exec'))
            or not re.search(r'\bheadless\b', help_text, re.I)):
        raise Blocked('Dolphin NoGUI did not advertise headless, config, user and exec controls')
    if nand_title and not re.search(r'--nand_title\b', help_text):
        raise Blocked('Dolphin NoGUI did not advertise installed NAND title launch')
    return [str(path), '-p', 'headless']


def dol_entry_offset(dol, length=32):
    """Return the DOL entry address and the file offset of its text bytes."""
    if len(dol) < 0x100:
        raise ValueError('DOL header is incomplete')
    entry, = unpack_from('>I', dol, 0xe0)
    for index in range(7):
        offset, = unpack_from('>I', dol, 4 * index)
        address, = unpack_from('>I', dol, 0x48 + 4 * index)
        size, = unpack_from('>I', dol, 0x90 + 4 * index)
        if (0x100 <= offset and offset + size <= len(dol)
                and address <= entry and entry + length <= address + size):
            return entry, offset + entry - address
    raise ValueError('DOL entry is outside a valid text section')


def hbc_stub_branch_offset(stub):
    """Check the signature and forward relative branch required by HBC."""
    if stub[4:12] != b'STUBHAXX':
        return None
    entry = int.from_bytes(stub[:4], 'big')
    displacement = entry & 0x03fffffc
    if entry & 0xfc000003 == 0x48000000 and 0x10 <= displacement < 0x1800:
        return displacement
    return None


HBC_STUB_ADDRESS = 0x80001800
HBC_STUB_CONFIG_OFFSET = 0x1700


def read_hbc_stub(debug):
    """Read executable bytes and the two configuration words together."""
    return debug.memory(HBC_STUB_ADDRESS, HBC_STUB_CONFIG_OFFSET + 16)


def verify_preserved_hbc_stub(before, after):
    if hbc_stub_branch_offset(before) is None or after != before:
        raise RuntimeError('The SD DOL did not preserve a valid caller return stub')
    return after[HBC_STUB_CONFIG_OFFSET:].hex()


def verify_installed_hbc_stub(actual, code, title):
    config = b'LOADKTHX' + bytes.fromhex(title)
    if actual[:len(code)] != code or actual[HBC_STUB_CONFIG_OFFSET:] != config:
        raise RuntimeError('Installed return stub code or title configuration differs')
    return actual[HBC_STUB_CONFIG_OFFSET:].hex()


def installed_metadata(profile, title):
    """Read TMD structure only. This does not establish signature trust."""
    if len(title) != 16 or any(c not in '0123456789abcdef' for c in title):
        raise ValueError('Use a 16-digit lowercase hexadecimal title ID')
    content = profile / 'Wii/title' / title[:8] / title[8:] / 'content'
    tmd = (content / 'title.tmd').read_bytes()
    payload = {0x10000: 0x240, 0x10001: 0x140, 0x10002: 0x80}.get(int.from_bytes(tmd[:4], 'big'))
    if payload is None or len(tmd) < payload + 0xa4 or tmd[payload + 0x4c:payload + 0x54].hex() != title:
        raise ValueError('Invalid installed-title TMD')
    version, count, boot = unpack_from('>HHH', tmd, payload + 0x9c)
    if not count or len(tmd) != payload + 0xa4 + count * 36:
        raise ValueError('Invalid installed-title content table')
    records = [unpack_from('>IHHQ20s', tmd, payload + 0xa4 + index * 36) for index in range(count)]
    if len({record[0] for record in records}) != count or len({record[1] for record in records}) != count:
        raise ValueError('Invalid installed-title duplicate content ID or index')
    if not any(record[1] == boot for record in records):
        raise ValueError('Installed-title boot content is absent')
    return {'ios_title': tmd[payload + 0x44:payload + 0x4c].hex(), 'version': version,
            'content_count': count, 'boot': boot}, records


def installed_title(profile, title, *, verify_all=False):
    """Check the boot content, or all local contents for an OHBC qualification."""
    import hashlib
    metadata, records = installed_metadata(profile, title)
    ticket = profile / 'Wii/ticket' / title[:8] / (title[8:] + '.tik')
    if not ticket.is_file() or not ticket.stat().st_size:
        raise ValueError('Installed title has no ticket')
    content = profile / 'Wii/title' / title[:8] / title[8:] / 'content'
    result = {'title': title}
    for cid, number, kind, size, digest in records:
        if number != metadata['boot'] and not verify_all:
            continue
        if verify_all and kind != 1:
            raise ValueError(f'Expected local OHBC content {cid:08x}, got type {kind:#x}')
        path = content / f'{cid:08x}.app'
        if path.is_symlink() or path.stat().st_size != size:
            raise ValueError(f'Installed content {cid:08x} has the wrong type or size')
        data = path.read_bytes()
        if len(data) != size or hashlib.sha1(data).digest() != digest:
            raise ValueError(f'Installed content {cid:08x} does not match the TMD')
        if number == metadata['boot']:
            entry, first = dol_entry_offset(data)
            result.update(entry=entry, entry_bytes=data[first:first + 32].hex(),
                          boot_sha256=hashlib.sha256(data).hexdigest())
    if verify_all:
        result.update(metadata)
    return result


def copy_private_tree(source, destination):
    """Copy a disposable test tree, using APFS clones on macOS when available."""
    from pathlib import Path

    destination = Path(destination)
    destination.parent.mkdir(parents=True, exist_ok=True)
    if sys.platform == 'darwin':
        subprocess.run(['/bin/cp', '-cR', str(source), str(destination)], check=True)
    else:
        shutil.copytree(source, destination)


def write_dolphin_config(directory, contents):
    """Write an isolated test profile with analytics disabled before startup."""
    config = configparser.ConfigParser(interpolation=None)
    config.optionxform = str
    config.read_string(contents)
    config['Analytics'] = {'PermissionAsked': 'True', 'Enabled': 'False'}
    with (directory / 'Dolphin.ini').open('w') as output:
        config.write(output)


class LocalDebuggerEndpoint:
    """Keep the default debugger listener in an owned disposable profile."""

    def __init__(self, profile, port=None):
        self.port = port
        self.path = None
        if port is not None:
            if not 1 <= port <= 65535:
                raise ValueError('Select a debugger port from 1 through 65535')
            self.config = f'Dolphin.General.GDBPort={port}'
        else:
            if not hasattr(socket, 'AF_UNIX'):
                raise Blocked('This platform requires an explicit TCP debugger port')
            self.path = Path(profile).resolve() / 'gdb.sock'
            # macOS sockaddr_un.sun_path holds 104 bytes including the NUL.
            if len(os.fsencode(self.path)) >= 104:
                raise ValueError('Unix debugger socket path is too long; use a shorter --work-dir')
            self.config = f'Dolphin.General.GDBSocket={self.path}'

    def require_unused(self):
        if self.path is None:
            with socket.socket() as probe:
                probe.bind(('127.0.0.1', self.port))
        elif self.path.exists() or self.path.is_symlink():
            raise RuntimeError('Debugger socket already exists in this profile')

    def connect(self, timeout):
        if self.path is None:
            return socket.create_connection(('127.0.0.1', self.port), timeout=timeout)
        connection = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        try:
            connection.settimeout(timeout)
            connection.connect(os.fspath(self.path))
        except OSError:
            connection.close()
            raise
        return connection

    def remove_socket(self):
        if self.path is not None and self.path.is_socket():
            self.path.unlink()


class Debugger:
    def __init__(self, connection, names):
        self.socket = connection
        self.names = names
        self.buffer = bytearray()
        self.stop_replies = []

    def packet(self, seconds=10):
        deadline = time.monotonic() + seconds
        previous_timeout = self.socket.gettimeout()
        try:
            while True:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError('Emulator debugger response timed out')
                start = self.buffer.find(b'$')
                end = self.buffer.find(b'#', start + 1) if start >= 0 else -1
                if end >= 0 and len(self.buffer) >= end + 3:
                    payload = bytes(self.buffer[start + 1:end])
                    try:
                        checksum = int(bytes(self.buffer[end + 1:end + 3]), 16)
                    except ValueError as error:
                        raise RuntimeError('Invalid emulator debugger checksum') from error
                    del self.buffer[:end + 3]
                    if sum(payload) & 255 != checksum:
                        raise RuntimeError('Invalid emulator debugger checksum')
                    self.socket.sendall(b'+')
                    return payload.decode('ascii')
                self.socket.settimeout(remaining)
                try:
                    data = self.socket.recv(65536)
                except socket.timeout:
                    continue
                if not data:
                    raise RuntimeError('Emulator debugger closed')
                self.buffer.extend(data)
        finally:
            self.socket.settimeout(previous_timeout)

    def send(self, value):
        data = value.encode('ascii')
        self.socket.sendall(b'$' + data + b'#' + f'{sum(data) & 255:02x}'.encode('ascii'))

    @staticmethod
    def _is_stop_reply(reply):
        return reply.startswith(('T', 'S'))

    def command(self, value, *, require_reply=False):
        self.send(value)
        reply = self.packet()
        if value == '?':
            return reply
        while self._is_stop_reply(reply) or (require_reply and not reply):
            if self._is_stop_reply(reply):
                self.stop_replies.append(reply)
            reply = self.packet()
        return reply

    def stopped(self, seconds=10):
        if self.stop_replies:
            return self.stop_replies.pop(0)
        deadline = time.monotonic() + seconds
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError('Emulator debugger stop reply timed out')
            reply = self.packet(remaining)
            if self._is_stop_reply(reply):
                return reply

    def write(self, address, data):
        reply = self.command(f'M{address:x},{len(data):x}:' + data.hex())
        if reply != 'OK':
            raise RuntimeError(f'Emulator memory write rejected: {reply}')

    def memory(self, address, length):
        if length > 512:
            return b''.join(self.memory(address + offset, min(512, length - offset)) for offset in range(0, length, 512))
        # A Dolphin interrupt can enqueue an empty packet after the stop reply.
        # Read the pending reply before issuing another command.
        reply = self.command(f'm{address:x},{length:x}', require_reply=True)
        if reply.startswith(('S', 'T')) or (reply.startswith('E') and len(reply) == 3):
            raise RuntimeError(f'Emulator memory read failed: {reply}')
        data = bytes.fromhex(reply)
        if len(data) != length:
            raise RuntimeError('Truncated emulator memory read')
        return data

    def number(self, name):
        return int.from_bytes(self.memory(self.names[name], 4), 'big')

    def breakpoint(self, address, install=True):
        reply = self.command(f'{"Z" if install else "z"}0,{address:x},4', require_reply=True)
        if reply != 'OK':
            raise RuntimeError(f'Emulator breakpoint rejected: {reply}')

    def stopped_at(self, address, seconds=10):
        reply = self.stopped(seconds)
        if f'40:{address:08x};' not in reply:
            raise RuntimeError(f'Unexpected emulator stop: {reply}; expected {address:08x}')
        return reply


def verified_artifact(dol, elf, workspace, sdk_root=None):
    import hashlib
    import json
    import subprocess
    import tempfile
    from pathlib import Path
    names = {}
    for line in subprocess.check_output(['/opt/devkitpro/devkitPPC/bin/powerpc-eabi-nm', '-C', str(elf)], text=True).splitlines():
        fields = line.split(maxsplit=2)
        if len(fields) == 3:
            names[fields[2]] = int(fields[0], 16)
    digest = hashlib.sha256(dol.read_bytes()).hexdigest()
    manifest = json.loads(dol.with_suffix('.manifest.json').read_text())
    if manifest['dol_sha256'] != digest:
        raise RuntimeError('DOL does not match its manifest')
    with tempfile.TemporaryDirectory(prefix='verify-dolphin-elf-', dir=workspace / 'tmp') as temporary:
        converted = Path(temporary) / 'verified.dol'
        subprocess.run(['cargo', 'xtask', 'elf-to-dol', str(elf), str(converted)], cwd=sdk_root or workspace / 'Devtools/libogc-rs', check=True, capture_output=True)
        if converted.read_bytes() != dol.read_bytes():
            raise RuntimeError('ELF does not produce the selected DOL; use its matching archived ELF')
    return names, digest, manifest
