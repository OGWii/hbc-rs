"""Check the exact runtime comparison receipt input contract."""
import unittest
from compare_reborn_runtime_modal import CHECKS, fixtures, observations


class RuntimeModalComparisonTests(unittest.TestCase):
    def test_unique_records_include_empty_large_and_utf8_prompt_inputs(self):
        groups = fixtures()
        self.assertEqual(set(groups), set(CHECKS))
        for mode, keys in groups.items():
            with self.subTest(mode=mode):
                self.assertGreater(len(keys), 1)
                self.assertEqual(len(keys), len(set(keys)))
        self.assertIn("0 0 demo", groups["zip-text"])
        self.assertIn("4294967295 1 日本語", groups["zip-text"])
        self.assertEqual(groups["bootmii"], ["0", "1"])

    def test_progress_rejects_unsupplied_or_missing_modal_state_fields(self):
        keys = ["0 0", "1 99"]
        good = b"0 0:1 0 1 1 1\n1 99:1 0 1 1 1\n"
        self.assertEqual(len(observations("receive", keys, good)), 2)
        for change in (good[:-1], good.replace(b"1 99", b"0 0"), good.replace(b"1 1 1\n", b"1 1\n"),
                       good.replace(b"1 0 1", b"2 0 1"), good.replace(b"\n", b"\r\n")):
            with self.assertRaises(ValueError):
                observations("receive", keys, change)

    def test_consent_shapes_do_not_encode_a_false_match(self):
        keys = ["2048 1 demo"]
        c = observations("zip-consent", keys, b"2048 1 demo:initial=yes\n")
        rust = observations("zip-consent", keys, b"2048 1 demo:initial=no\n")
        self.assertNotEqual(c, rust)
        with self.assertRaises(ValueError):
            observations("zip-text", keys, b"2048 1 demo:initial=no\n")

    def test_menu_focus_trace_requires_one_index_per_supplied_action(self):
        keys = ["0 dd", "1 ddt"]
        good = b"0 dd:13\n1 ddt:120\n"
        self.assertEqual(len(observations("controller-menu-focus", keys, good)), 2)
        for malformed in (b"0 dd:13\n1 ddt:12\n", b"0 dd:73\n1 ddt:120\n"):
            with self.assertRaises(ValueError):
                observations("controller-menu-focus", keys, malformed)
