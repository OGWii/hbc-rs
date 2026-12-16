import unittest
from hbc_bt_trace import PAGE, ROW, capture, decode_page


class LiveBluetoothTraceTests(unittest.TestCase):
    def test_packets_decode_with_timestamps_and_gap_cursor(self):
        data = (PAGE.pack(3, 4, 4, 5, 0, 1, 0)
                + ROW.pack(15, 5, 6, 1, 4, 0, bytes.fromhex("0042001300000000")))
        gap_start, total, active, rows = decode_page(data, 3, 0)
        self.assertEqual((gap_start, total, active), (4, 5, False))
        self.assertEqual(rows, [{"seq": 4, "ms": 15, "tag": "0x0005", "bytes": 6,
                                 "kind": "hci-rx", "detail": "00420013"}])
        for wrong in (data[:-1], data + b"extra", data[:-1]+b"x"):
            with self.assertRaises(OSError):
                decode_page(wrong, 3, 0)
        with self.assertRaises(OSError):
            decode_page(data, 9, 0)

    def test_capture_prints_records_and_stops_with_same_id(self):
        calls = []
        emitted = []

        def exchange(host, port, op, seconds, ident, cursor):
            calls.append((op, seconds, ident, cursor))
            return {1: (0, 0, True, []), 2: (0, 1, False, [{"seq": 0}]),
                    3: (1, 1, False, [])}[op]

        rc = capture("localhost", 4299, 2, exchange, emitted.append, lambda _: None)
        token = calls[0][2]
        self.assertEqual(calls, [(1, 2, token, 0), (2, 0, token, 0), (3, 0, token, 1)])
        self.assertEqual(rc, 0)
        self.assertEqual(emitted[-2:], [{"seq": 0},
                                       {"event": "capture-ended", "received": 1, "dropped": 0}])


if __name__ == "__main__":
    unittest.main()
