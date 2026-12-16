"""Require a complete, unambiguous transcript from both locale probes."""
import unittest

import compare_reborn_locale as locale


class LocaleProbeTests(unittest.TestCase):
    def test_canonical_utf8_and_order_are_required(self):
        self.assertEqual(locale.rows(b"0 410a\n1 e697a5\n", 2), ["A\n", "日"])
        for data in (b"", b"0 41\n", b"0 41\n0 42\n", b"1 41\n0 42\n",
                     b"0 41\n1 42", b"0 41\n1 \n", b"0 ff\n1 42\n", b"0 41\n1 4A\n"):
            with self.subTest(data=data), self.assertRaises(ValueError):
                locale.rows(data, 2)

    def test_all_language_and_size_pairs_have_both_overwrite_states(self):
        fixtures = locale.fixtures(3)
        self.assertEqual(set(fixtures), set(locale.CHECKS))
        options = fixtures["locale-options-frame"]
        self.assertEqual(len(options), 140)
        self.assertEqual(len(locale.OPTION_FIELDS), 22)
        self.assertIn((4, 0, 1, 0, 0), options)  # Japanese, ja theme, standard
        self.assertIn((4, 0, 3, 1, 0), options)  # Japanese, ko/ja theme, wide

        for tests in fixtures.values():
            self.assertEqual(len(set(tests)), len(tests))
        for language in range(7):
            for size in (0, 1_023_999, 1_024_000, 2**32 - 1):
                for warning in (0, 1):
                    self.assertIn((2, language, 1, size, warning), fixtures["locale-zip"])
            for flag in range(len(locale.THEMES)):
                for description in range(3):
                    self.assertIn((3, language, flag, description, 0), fixtures["locale-theme"])
