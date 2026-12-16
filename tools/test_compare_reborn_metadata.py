"""Reject incomplete or ambiguous paired XML observations."""
import unittest

import compare_reborn_metadata as metadata


class MetadataComparisonTests(unittest.TestCase):
    def test_missing_document_is_different_from_a_present_empty_document(self):
        present = b"0 ok 0 - - - -\n"
        missing = b"0 missing\n"
        self.assertEqual(metadata.rows(present, "update", [True]), [present])
        self.assertEqual(metadata.rows(missing, "update", [False]), [missing])
        for data, accepted in ((missing, True), (present, False), (b"0 missing 0\n", False)):
            with self.subTest(data=data), self.assertRaises(ValueError):
                metadata.rows(data, "update", [accepted])

    def test_rejects_noncanonical_text_or_dates_and_incomplete_order(self):
        row = b"0 ok 42 41 58 2530 -\n"
        for data in (row[:-1], row + row, row.replace(b"42", b"-"),
                     row.replace(b"42", b"18446744073709551616"),
                     row.replace(b"41", b"ff"), row.replace(b"41", b"4"),
                     row.replace(b"42", b"042"), row.replace(b"0 ok", b"2 ok")):
            with self.subTest(data=data), self.assertRaises(ValueError):
                metadata.rows(data, "update", [True])

    def test_requires_language_badges_gradient_and_all_font_targets(self):
        colors = b" 0a1b2cff" * 8
        fonts = b" 14 112233ff 6162" * 10
        row = b"0 ok 7 62" + colors + fonts + b"\n"
        self.assertEqual(metadata.rows(row, "theme", [True]), [row])
        for bad in (row.replace(b"7 62", b"8 62"), row.replace(b"0a1b2cff", b"0a1b2cf"),
                    row.replace(colors, colors[9:]), row.replace(fonts, fonts[:-17]),
                    row.replace(b"14 112233ff", b"-1 112233ff")):
            with self.subTest(data=bad), self.assertRaises(ValueError):
                metadata.rows(bad, "theme", [True])

    def test_shared_equality_scenarios_include_the_initial_failures(self):
        theme = [x for x, ok in metadata.documents("theme") if ok]
        for pattern in (b"target='hint'", b"<red>letters", b"<red>13</red><green>234",
                        b"<lower_right>", b"<badge_updated>", b"langs='ko, ja'"):
            self.assertTrue(any(pattern in data for data in theme))
        for mode in ("theme", "update"):
            cases = metadata.documents(mode)
            self.assertTrue(any(not ok for _, ok in cases))
            self.assertEqual(len({doc for doc, _ in cases}), len(cases))
        with self.assertRaises(ValueError):
            metadata.documents("unexpected")


if __name__ == "__main__":
    unittest.main()
