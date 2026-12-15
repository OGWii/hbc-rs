"""Offline tests for native NoGUI RGB dumps, not synthetic visual passes."""
from pathlib import Path
import struct
import tempfile
import unittest
import zlib

from nogui_frames import DUMP_ARGS, completed_frames, read_rgb
from xfb_capture import write_rgb_png


def chunk(kind, payload):
    return (struct.pack('>I', len(payload)) + kind + payload
            + struct.pack('>I', zlib.crc32(kind + payload)))


class FrameTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.profile = Path(temp.name)
        self.frames = self.profile / 'Dump' / 'Frames'
        self.frames.mkdir(parents=True)
        self.png = self.frames / 'framedump_10.png'
        write_rgb_png(self.png, b'\xff\0\x01\x02\x03\x04', 2, 1)

    def test_native_raw_xfb_controls_only(self):
        self.assertEqual(DUMP_ARGS[::2], ('-C',) * 3)
        self.assertEqual(DUMP_ARGS[1::2], ('Dolphin.Movie.DumpFrames=True',
                                         'Graphics.Settings.DumpFramesAsImages=True',
                                         'Graphics.Settings.FrameDumpsResolutionType=2'))

    def test_numeric_order_skips_incomplete_unrelated_and_linked_files(self):
        first = self.frames / 'framedump_2.png'
        first.write_bytes(self.png.read_bytes())
        (self.frames / 'framedump_11.png').write_bytes(self.png.read_bytes()[:-1])
        (self.frames / 'framedump_12.png').symlink_to(self.png)
        (self.frames / 'other.png').write_bytes(self.png.read_bytes())
        expected = [first.resolve(), self.png.resolve()]
        self.assertEqual(completed_frames(self.profile), expected)
        # Canonical results do not depend on the temporary directory spelling.
        alias = self.profile / 'profile-alias'
        alias.symlink_to(self.profile.resolve(), target_is_directory=True)
        self.assertEqual(completed_frames(alias), expected)

    def test_actual_profile_cannot_redirect_dumps(self):
        (self.profile / 'linked').mkdir()
        (self.profile / 'linked' / 'Dump').symlink_to(self.profile / 'Dump')
        with self.assertRaises(ValueError):
            completed_frames(self.profile / 'linked')

    def test_unchanged_full_rgb_range(self):
        self.assertEqual(read_rgb(self.png), (2, 1, b'\xff\0\x01\x02\x03\x04'))

    def test_all_five_rgb_row_filters_and_multiple_data_chunks(self):
        # Two pixels. Each channel repeats the same value within a pixel.
        data = b''.join(bytes([mode]) + bytes([a])*3 + bytes([b])*3
                        for mode, a, b in [(0, 10, 20), (1, 30, 10), (2, 20, 20),
                                           (3, 45, 15), (4, 20, 10)])
        compressed = zlib.compress(data)
        self.png.write_bytes(self.png.read_bytes()[:8]
                             + chunk(b'IHDR', struct.pack('>II5B', 2, 5, 8, 2, 0, 0, 0))
                             + chunk(b'IDAT', compressed[:4]) + chunk(b'IDAT', compressed[4:])
                             + chunk(b'IEND', b''))
        self.assertEqual(read_rgb(self.png), (2, 5, b''.join(bytes([v])*3 for v in range(10, 101, 10))))

    def test_corrupt_truncated_excess_invalid_filter_and_oversize_are_rejected(self):
        data = self.png.read_bytes()
        end = data[-12:]
        for invalid in (data[:-1], data + b'x', data[:33] + end,
                        data[:21] + b'\x06' + data[22:],
                        data[:33] + chunk(b'IDAT', zlib.compress(bytes(100))) + end,
                        data[:33] + chunk(b'IDAT', zlib.compress(b'\x05' + bytes(6))) + end,
                        data[:8] + chunk(b'IHDR', struct.pack('>II5B', 8000, 8000, 8, 2, 0, 0, 0))
                        + data[33:]):
            self.png.write_bytes(invalid)
            with self.subTest(size=len(invalid)), self.assertRaises(ValueError):
                read_rgb(self.png)


if __name__ == '__main__':
    unittest.main()
