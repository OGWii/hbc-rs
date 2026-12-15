from pathlib import Path
import tempfile
import unittest

import compare_reborn_lifecycle as probe


class LifecycleComparisonTests(unittest.TestCase):
    def test_sequences_cover_both_activation_orders_and_late_reset(self):
        cases = probe.fixtures()
        self.assertEqual(len(cases["exit-signal"]), 127)
        self.assertEqual(len(cases["deferred-exit"]), 508)
        self.assertIn("RP", cases["exit-signal"])
        self.assertIn("PR", cases["exit-signal"])
        self.assertIn("BR", cases["deferred-exit"])
        self.assertIn("BRP", cases["deferred-exit"])
        self.assertIn("BPR", cases["deferred-exit"])
        self.assertIn("1:000100014f484243", cases["return-target"])
        self.assertIn("0:none", cases["return-target"])
        for values in cases.values():
            self.assertEqual(len(values), len(set(values)))

    def test_empty_truncated_duplicate_wrong_order_or_bad_mode_cannot_match(self):
        inputs = ("BR", "BRP")
        for output in (b"", b"BR R\n", b"BR R\nBRP P", b"BR R\nBR R\n",
                       b"BRP P\nBR R\n", b"BR ?\nBRP P\n"):
            with self.subTest(output=output), self.assertRaises(ValueError):
                probe.observations("deferred-exit", inputs, output)

    def test_one_wrong_destination_fails_even_when_both_drivers_exit_normally(self):
        case = probe.compare("deferred-exit", ("BR", "BRP"), b"BR R\nBRP P\n",
                             b"BR M\nBRP P\n", "c" * 64)
        self.assertIs(case["success"], False)
        self.assertEqual(case["result"], 1)
        self.assertEqual(case["differences"], [{"input": "BR", "c": "R", "rust": "M"}])

    def test_a_stub_decision_requires_both_configuration_words_on_install(self):
        for output in (b"0:none I\n", b"0:none I:0000000000000000\n", b"0:none P:0\n"):
            with self.subTest(output=output), self.assertRaises(ValueError):
                probe.observations("return-target", ("0:none",), output)
        self.assertEqual(probe.observations("return-target", ("1:none",), b"1:none P\n"), ["P"])

    def test_never_overwrite_an_existing_receipt(self):
        with tempfile.TemporaryDirectory() as output:
            with self.assertRaisesRegex(ValueError, "new receipt directory"):
                probe.run(Path(output), Path(output))
