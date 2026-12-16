"""Check complete bubble density and viewport fixtures without building either executable."""
import unittest

import compare_reborn_bubble_plan as bubble


class BubblePlanFixturesTests(unittest.TestCase):
    def test_density_covers_each_minute_at_both_widths(self):
        rows = list(bubble.fixtures(0))
        self.assertEqual(len(rows), 2880)
        self.assertEqual(set(rows), {(w,m,0,0) for w in (640,852) for m in range(1440)})

    def test_step_fixture_covers_growth_and_shrink_across_refresh(self):
        rows = list(bubble.fixtures(1))
        self.assertEqual(len(rows), 5768)
        for width in (640,852):
            for start,end in [(0,720),(720,0),(350,950),(950,350)]:
                self.assertTrue(all((width,start,end,t) in rows for t in (0,599,600,601,720)))

    def test_queue_fixture_covers_replacement_and_clear(self):
        rows = list(bubble.fixtures(4))
        self.assertEqual(len(rows), 50)
        for width in (640,852):
            self.assertIn((width,4,0,0),rows)
            self.assertIn((width,1,4,0),rows)
