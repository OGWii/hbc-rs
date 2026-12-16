import json
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

import hbc_tetris_bt_report as report

RUN, BUILD = "tetris-test-1", "a" * 64

def sample():
    return (f"TBT1\nrun={RUN}\nbuild={BUILD}\noutcome=failed\nstage=Reset\n"
            "reason=Some(Timeout)\nopcode=0C03\nhci_status=-\nevents=0\n").encode()

class Tests(unittest.TestCase):
    def test_matching_failure_is_reported_without_relabeling_it(self):
        r = report.parse_record(sample(), RUN, BUILD)
        self.assertEqual((r["outcome"], r["reason"], r["opcode"], r["hci_status"]),
                         ("failed", "Timeout", "0x0C03", None))

    def test_reject_previous_runs_wrong_build_and_corruption(self):
        for payload, run, build in ((sample(), "tetris-other", BUILD),
                (sample(), RUN, "b" * 64), (sample()[:-1], RUN, BUILD),
                (sample().replace(b"events=0", b"events=-1"), RUN, BUILD),
                (sample().replace(b"outcome=failed", b"outcome=ready"), RUN, BUILD)):
            with self.subTest(payload=payload, run=run, build=build), self.assertRaises(ValueError):
                report.parse_record(payload, run, build)

    def test_ready_has_no_failure_or_opcode(self):
        data = sample().replace(b"failed", b"ready").replace(b"Reset", b"Ready")
        data = data.replace(b"Some(Timeout)", b"None").replace(b"0C03", b"-")
        result = report.parse_record(data, RUN, BUILD)
        self.assertEqual((result["outcome"], result["reason"], result["opcode"]), ("ready", None, None))

    def test_get_uses_only_capped_read_and_fixed_sd_path(self):
        with patch.object(report.socket, "create_connection") as connect, patch.object(report, "recv_exact") as read:
            read.side_effect = (struct.pack(">iI", 0, len(sample())), sample())
            self.assertEqual(report.read_record("wii", 4299, 3), sample())
            peer = connect.return_value.__enter__.return_value
            peer.sendall.assert_called_once_with(
                b"HBCFG\0" + struct.pack(">HII", len(report.SD_PATH), 0, 0) + report.SD_PATH)
            self.assertEqual([c.args[1] for c in read.call_args_list], [8, len(sample())])

    def test_physical_long_path_rejection_uses_only_the_known_alias(self):
        with patch.object(report, "read_path", side_effect=((-22, None), (0, sample()))) as read:
            raw = report.read_record("wii", 4299, 2)
            self.assertEqual([c.args[-1] for c in read.call_args_list], [report.SD_PATH, report.SD_ALIAS])
            self.assertEqual(report.parse_record(raw, RUN, BUILD)["reason"], "Timeout")
            with self.assertRaisesRegex(ValueError, "different run"):
                report.parse_record(raw, "different", BUILD)

    def test_missing_busy_and_oversize_stop_before_body(self):
        cases = ((-2, 0, "no saved"), (-16, 0, "busy"), (0, report.LIMIT + 1, "length"))
        for code, length, message in cases:
            with self.subTest(code=code, length=length):
                with patch.object(report.socket, "create_connection"), patch.object(report, "recv_exact") as read:
                    read.return_value = struct.pack(">iI", code, length)
                    with self.assertRaisesRegex(ValueError, message):
                        report.read_record("wii", 4299, 2)
                    self.assertEqual(read.call_count, 1)

    def test_uses_local_sender_identity_even_if_sender_report_failed(self):
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "result.json").write_text(json.dumps(
                {"run_id": RUN, "dol_sha256": BUILD, "status": "error"}))
            self.assertEqual(report.expected_identity(d), (RUN, BUILD))
