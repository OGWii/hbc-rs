import json
import socket
import struct
import tempfile
import threading
import unittest
from pathlib import Path

from capture_startup_frames import read_exact, receive, yuyv_png


class ChunkedSocket:
    def __init__(self, data):
        self.data = data

    def recv(self, size):
        part, self.data = self.data[: min(size, 3)], self.data[min(size, 3) :]
        return part


class StartupFrameCaptureTests(unittest.TestCase):
    def test_read_exact_accepts_short_tcp_reads(self):
        self.assertEqual(read_exact(ChunkedSocket(b"abcdefgh"), 8), b"abcdefgh")

    def test_yuyv_frame_converts_to_png_at_declared_dimensions(self):
        # One padded Wii XFB row: two visible pixels plus seven padding pairs.
        frame = bytes([235, 128, 235, 128]) + bytes([16, 128, 16, 128]) * 7
        png = yuyv_png(2, 1, frame)
        self.assertEqual(png[:8], b"\x89PNG\r\n\x1a\n")
        offset = 8
        chunks = {}
        while offset < len(png):
            length = struct.unpack(">I", png[offset : offset + 4])[0]
            kind = png[offset + 4 : offset + 8]
            chunks[kind] = png[offset + 8 : offset + 8 + length]
            offset += length + 12
        self.assertEqual(struct.unpack(">II", chunks[b"IHDR"][:8]), (2, 1))

    def test_rejects_frame_with_incorrect_stride(self):
        with self.assertRaisesRegex(ValueError, "does not match"):
            yuyv_png(2, 1, b"short")

    def test_receiver_saves_two_checkpoints_and_stops_on_final_report(self):
        row = bytes([235, 128, 235, 128]) + bytes([16, 128, 16, 128]) * 7
        build_id = "0123456789abcdef" * 4

        def packet(flags, label, pixels):
            log = f"INFO {label}\n".encode() + (
                b"INFO startup checkpoint; HBC runtime has not been evaluated\n"
                if flags & 6
                else b"PASS summary passes=1 fails=0\n"
            )
            header = b"WIR2" + struct.pack(">HHI", 2, flags, len(log))
            header += struct.pack(">III", len(pixels), 2, 1) + struct.pack(">I", 36)
            header += b"run".ljust(64, b"\0") + build_id.encode("ascii")
            return header + log + pixels + bytes(36)

        with tempfile.TemporaryDirectory() as directory, socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
            probe.close()
            captured = []
            server = threading.Thread(
                target=lambda: captured.append(receive("127.0.0.1", port, Path(directory), 2)),
                daemon=True,
            )
            server.start()
            with socket.create_connection(("127.0.0.1", port), timeout=2) as client:
                client.sendall(packet(6, "GX COPY START", row))
                label = b"GX XFB READBACK"
                progress = struct.pack(">4sHHIIHHI", b"WIP1", 1, 0, 1, 0, 3, 64, len(label))
                client.sendall(progress + b"run" + build_id.encode("ascii") + label)
                client.sendall(packet(6, "OLDER STAGE IN FULL LOG", row))
                client.sendall(packet(0, "DONE", b""))
            server.join(timeout=3)
            self.assertFalse(server.is_alive())
            self.assertEqual(captured, [3])
            images = sorted(Path(directory).glob("*.png"))
            manifests = sorted(Path(directory).glob("*.json"))
            self.assertEqual(len(images), 2)
            self.assertEqual(len(manifests), 3)
            self.assertTrue(all(image.read_bytes().startswith(b"\x89PNG\r\n\x1a\n") for image in images))
            cpu = json.loads((Path(directory) / "01-gx-copy-start.json").read_text())
            self.assertEqual(cpu["build_id"], build_id)
            self.assertEqual(cpu["width"], 2)
            self.assertEqual(cpu["height"], 1)
            gx = json.loads((Path(directory) / "02-gx-xfb-readback.json").read_text())
            self.assertEqual(gx["stage"], "GX XFB READBACK")


if __name__ == "__main__":
    unittest.main()
