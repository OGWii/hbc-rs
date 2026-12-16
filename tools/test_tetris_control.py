import hashlib
import hmac
import struct
import unittest
from unittest.mock import patch

# Test the protocol and completion semantics without opening a socket.
from hbc_tetris_control import send_one


KEY = b"K" * 32
PEER = ("192.168.2.3", 32123)

def wire(kind, seq, value):
    data = struct.pack(">4sBQB", b"TCT1", kind, seq, value)
    return data + hmac.digest(KEY, data, hashlib.sha256)


class TetrisControls(unittest.TestCase):
    def run_samples(self, packets):
        with patch("hbc_tetris_control.socket.socket") as factory:
            sock = factory.return_value.__enter__.return_value
            sock.recvfrom.side_effect = iter(packets)
            result = send_one("192.168.2.2", 22572, PEER[0], KEY, "left", 1)
            return result, sock.sendto.call_args_list

    def test_reports_observed_application_result_not_send_success(self):
        for status, reason in [(1, "applied"), (2, "blocked"), (3, "wrong_screen")]:
            got, sends = self.run_samples([(wire(1, 41, 0), PEER), (wire(3, 41, status), PEER)])
            self.assertEqual(got, reason)
            self.assertEqual(len(sends), 1)
            self.assertEqual(sends[0].args, (wire(2, 41, 2), PEER))

    def test_discards_unsigned_wrong_peer_and_wrong_sequence(self):
        result, sends = self.run_samples([
            (wire(1, 1, 0)[:-1] + b"x", PEER),
            (wire(1, 8, 0), ("192.168.2.7", 32123)),
            (wire(1, 41, 0), PEER), (wire(1, 42, 0), PEER),
            (wire(3, 99, 1), PEER), (wire(3, 41, 1), PEER),
        ])
        self.assertEqual(result, "applied")
        self.assertEqual(len(sends), 1)

    def test_timeout_after_send_is_unconfirmed_and_never_retries(self):
        with patch("hbc_tetris_control.socket.socket") as factory:
            sock = factory.return_value.__enter__.return_value
            sock.recvfrom.side_effect = [(wire(1, 41, 0), PEER), TimeoutError()]
            with self.assertRaisesRegex(TimeoutError, "sent once"):
                send_one("192.168.2.2", 22572, PEER[0], KEY, "left", 1)
            sock.sendto.assert_called_once()
