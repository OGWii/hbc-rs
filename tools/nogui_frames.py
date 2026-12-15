"""Read native RGB PNGs from a new private NoGUI profile without rescaling.

Use unattended_command first. Limit capture time and disk use in the caller.
These PNGs are not guest memory reads, guest UI state or controller evidence.
"""
from pathlib import Path
import re
import struct
import zlib


# Dolphin VideoConfig.h: 2 = XFBRawResolution, not the aspect-corrected surface.
DUMP_ARGS = ('-C', 'Dolphin.Movie.DumpFrames=True',
             '-C', 'Graphics.Settings.DumpFramesAsImages=True',
             '-C', 'Graphics.Settings.FrameDumpsResolutionType=2')
_SIGNATURE = b'\x89PNG\r\n\x1a\n'
_END = b'\0\0\0\0IEND\xaeB\x60\x82'
_LIMIT = 16 * 1024 * 1024


def completed_frames(profile):
    """Return numbered candidates in presentation order. Validate with read_rgb."""
    root = Path(profile).resolve() / 'Dump' / 'Frames'
    if root.resolve() != root:
        raise ValueError('Dump path contains a link')
    frames = []
    for path in root.glob('framedump_*.png'):
        match = re.fullmatch(r'framedump_([0-9]+)\.png', path.name)
        if not match or path.is_symlink() or not path.is_file():
            continue
        with path.open('rb') as file:
            if file.seek(0, 2) < len(_END):
                continue
            file.seek(-len(_END), 2)
            if file.read() == _END:
                frames.append((int(match[1]), path))
    return [path for _, path in sorted(frames)]


def _paeth(left, up, diagonal):
    p = left + up - diagonal
    return min((left, up, diagonal), key=lambda n: abs(p - n))


def _unfilter(rows, width, height):
    stride = width * 3
    pixels = bytearray()
    previous = bytes(stride)
    for offset in range(0, height * (stride + 1), stride + 1):
        method = rows[offset]
        if method > 4:
            raise ValueError('Invalid PNG row filter')
        row = bytearray(rows[offset + 1:offset + stride + 1])
        if method:
            for i in range(stride):
                left = row[i - 3] if i >= 3 else 0
                up = previous[i]
                if method == 1:
                    predictor = left
                elif method == 2:
                    predictor = up
                elif method == 3:
                    predictor = (left + up) // 2
                else:
                    predictor = _paeth(left, up, previous[i - 3] if i >= 3 else 0)
                row[i] = (row[i] + predictor) & 255
        pixels.extend(row)
        previous = row
    return bytes(pixels)


def read_rgb(path):
    """Validate a Dolphin RGB8 dump. Return native width, height and RGB bytes."""
    with Path(path).open('rb') as file:
        data = file.read(_LIMIT + 1)
    if (len(data) > _LIMIT or not data.startswith(_SIGNATURE)
            or not data.endswith(_END) or len(data) < 45):
        raise ValueError('Incomplete or oversized PNG')
    offset = len(_SIGNATURE)
    compressed = bytearray()
    while offset < len(data) - len(_END):
        length, tag = struct.unpack_from('>I4s', data, offset)
        end = offset + 8 + length
        if end + 4 > len(data) - len(_END):
            raise ValueError('Invalid PNG chunk size')
        if zlib.crc32(data[offset + 4:end]) != struct.unpack_from('>I', data, end)[0]:
            raise ValueError('Invalid PNG chunk checksum')
        payload = data[offset + 8:end]
        if offset == len(_SIGNATURE):
            if tag != b'IHDR' or length != 13 or payload[8:] != b'\x08\x02\0\0\0':
                raise ValueError('Expected a non-interlaced RGB8 PNG')
            width, height = struct.unpack_from('>II', payload)
            size = (width * 3 + 1) * height
            if not width or not height or size > _LIMIT:
                raise ValueError('Invalid PNG dimensions')
        elif tag == b'IDAT':
            compressed.extend(payload)
        elif not tag[0] & 32:
            raise ValueError('Unexpected critical PNG chunk')
        offset = end + 4
    decoder = zlib.decompressobj()
    try:
        rows = decoder.decompress(compressed, size + 1)
    except zlib.error as error:
        raise ValueError('Invalid PNG compression') from error
    if len(rows) != size or not decoder.eof or decoder.unused_data:
        raise ValueError('Invalid PNG image size or trailing data')
    return width, height, _unfilter(rows, width, height)
