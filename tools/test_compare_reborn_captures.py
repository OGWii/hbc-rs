"""Offline regressions for matched HBC Reborn captures. No emulator or NAND."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
import zlib

import compare_reborn_captures as compare
import reborn_sd_fixtures as fixtures


def sha(data):
    return hashlib.sha256(data).hexdigest()


def frame(first=16):
    # Two rows of six gray pixels. At limited range, Y=16 is black and Y=235 white.
    return bytes(component for y in (first, 32, 48, 64, 80, 96, 112, 128, 144, 160, 176, 235)
                 for component in (y, 128))


def png_rows(path):
    data = path.read_bytes()
    offset = data.index(b'IDAT')
    length = int.from_bytes(data[offset - 4:offset], 'big')
    return zlib.decompress(data[offset + 4:offset + 4 + length])


class FrameComparisonTests(unittest.TestCase):
    def test_side_by_side_preserves_rows_and_difference_uses_full_rgb_scale(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            result = compare.compare_frames(frame(), frame(235), 6, 2, output, 'browser')
            self.assertEqual(result['changed_pixels'], 1)
            self.assertEqual(result['max_channel_delta'], 255)
            self.assertAlmostEqual(result['normalized_mean_absolute_error'], 1 / 12)
            self.assertEqual(result['changed_bounds_xywh'], [0, 0, 1, 1])
            self.assertEqual(png_rows(output / 'browser-difference.png'),
                             b'\0\xff\xff\xff' + bytes(34))
            pair = png_rows(output / 'browser-pair.png')
            self.assertEqual(len(pair), 2 * (1 + 2 * 6 * 3))
            self.assertEqual(pair[:4], bytes(4))
            self.assertEqual(pair[19:22], b'\xff\xff\xff')
            self.assertEqual(pair[38:56], pair[56:74])

    def test_native_rgb_comparison_preserves_exact_odd_width_rows_without_yuv(self):
        left = bytes((5, 11, 17, 21, 31, 41, 23, 27, 89))
        right = bytes((5, 11, 17, 21, 21, 41, 23, 27, 89))
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)
            report = compare.compare_rgb_frames(left, right, 3, 1, output, 'native')
            self.assertEqual(report['changed_pixels'], 1)
            self.assertEqual(report['changed_bounds_xywh'], [1, 0, 1, 1])
            self.assertEqual(report['max_channel_delta'], 10)
            self.assertAlmostEqual(report['normalized_mean_absolute_error'], 10 / (255 * 9))
            self.assertEqual(png_rows(output / 'native-pair.png'), b'\0' + left + right)
            self.assertEqual(png_rows(output / 'native-difference.png'), bytes(5) + b'\x0a' + bytes(4))

    def test_native_rgb_rejects_padding_truncation_and_invalid_dimensions_before_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            for left, right, width, height in (
                    (bytes(7), bytes(6), 2, 1), (bytes(6), bytes(5), 2, 1),
                    (b'', b'', 0, 0), (bytes(6), bytes(6), -2, -1), (bytes(6), bytes(6), 2, True)):
                with self.subTest(width=width, height=height), self.assertRaises(ValueError):
                    compare.compare_rgb_frames(left, right, width, height, Path(tmp), 'invalid')
            self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_color_only_change_counts_both_pixels_with_shared_chroma(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = frame()
            other = source[:5] + b'\x90' + source[6:]
            result = compare.compare_frames(source, other, 6, 2, Path(tmp), 'color')
            self.assertEqual(result['changed_pixels'], 2)
            self.assertEqual(result['changed_bounds_xywh'], [2, 0, 2, 1])
            # For Y=48, blue moves from 37 to 70 after integer rounding.
            self.assertEqual(result['max_channel_delta'], 33)

    def test_blank_short_and_odd_width_are_not_measurements(self):
        with tempfile.TemporaryDirectory() as tmp:
            for data, width, height in ((bytes(24), 6, 2), (frame()[:-1], 6, 2), (frame(), 3, 4)):
                with self.subTest(width=width, data=data), self.assertRaises(ValueError):
                    compare.compare_frames(frame(), data, width, height, Path(tmp), 'invalid')
            self.assertEqual(list(Path(tmp).iterdir()), [])


class RetainedCaptureTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.capture = self.root / 'capture'
        self.output = self.root / 'audit'
        self.images = {}
        self.runs = []
        for kind in ('c', 'rust'):
            image = self.root / (kind + '.dol')
            image.write_bytes(kind.encode())
            self.images[kind] = image
            for scenario, count in (('empty-sd', 0), ('populated-sd', 3)):
                run_dir = self.capture / f'matched-{scenario}-{kind}'
                run_dir.mkdir(parents=True)
                selected = {'name': 'BrokenMeta', 'directory': 'BrokenMeta'} if count else None
                snapshot = {'schema': 1, 'screen': 'browser', 'view': None, 'age_ms': 16,
                            'focus': 'Selected app' if count else None, 'selected_app': selected}
                status = {'version': kind, 'apps': count, 'device': 'sd', 'inserted': ['sd'],
                          'ios': 58, 'ios_revision': 6176, 'proto': 9 if kind == 'c' else 6,
                          'startup': {'first_frame': 334 if kind == 'c' else 665},
                          'ip': 'private-host-to-omit'}
                if kind == 'rust':
                    status['ui_snapshot'] = snapshot
                run = {'kind': kind, 'scenario': scenario, 'populated_sd': bool(count),
                       'success': True, 'image_sha256': sha(image.read_bytes()),
                       'hbcv': kind, 'status_initial': status, 'screen_size': [6, 2],
                       'dolphin_sha256': sha(b'emu'), 'fixture_sha256': sha(scenario.encode()),
                       'actions_sha256': sha(b'actions'), 'dolphin_exit_code': 0, 'forced': False,
                       'viewport': [852, 480], 'frames': {}}
                if count:
                    run['status_settled'] = status
                stages = [('browser', 'browser', snapshot['focus'])]
                if count:
                    stages += [('details', 'app_details', 'Load'), ('home', 'home', 'Exit')]
                for n, (stage, screen, focus) in enumerate(stages):
                    raw = frame(16 + n + count)
                    (run_dir / f'{stage}.yuyv').write_bytes(raw)
                    run['frames'][stage] = {'sha256': sha(raw), 'screen': screen}
                    if kind == 'rust':
                        run[stage] = {'ui_snapshot': dict(snapshot, screen=screen, focus=focus,
                                      selected_app=None if stage == 'home' else selected,
                                      view='strip' if stage == 'home' else None)}
                self.runs.append(run)

    def write_archive(self):
        for run in self.runs:
            folder = self.capture / f"matched-{run['scenario']}-{run['kind']}"
            (folder / 'result.json').write_text(json.dumps(run))
        (self.capture / 'matched-c-vs-rust.json').write_text(json.dumps({'runs': self.runs}))

    def review(self):
        self.write_archive()
        return compare.review(self.capture, self.output, self.images)

    def test_measures_complete_pairs_but_does_not_issue_a_runtime_pass(self):
        result = self.review()
        self.assertEqual(result['state'], 'measured')
        self.assertNotIn('success', result)
        self.assertNotIn('private-host-to-omit', json.dumps(result))
        case = result['scenarios']['populated-sd']
        self.assertEqual(case['observations']['rust']['browser_snapshot']['selected_app']['directory'],
                         'BrokenMeta')
        self.assertEqual(case['differences']['proto'], {'c': 9, 'rust': 6})
        self.assertEqual(case['frames']['home']['measurement']['changed_pixels'], 0)
        self.assertIsNone(case['frames']['home']['measurement']['changed_bounds_xywh'])
        self.assertEqual(len(list(self.output.glob('*-pair.png'))), 4)

    def bind_declared_fixtures(self):
        # Supply synthetic observations independently of the fixture recipe.
        for scenario, trace in (
                ('empty-sd', ['browser:empty']),
                ('populated-sd', ['browser:NoIconOld', 'press:A', 'app_details:NoIconOld', 'press:B',
                                  'browser:NoIconOld', 'press:HOME', 'home:strip'])):
            root = self.root / scenario
            fixtures.create_pair(root, scenario)
            for run in self.runs:
                if run['scenario'] != scenario:
                    continue
                run.update(fixtures.bind_run(root / run['kind'], scenario, trace))
                if run['kind'] == 'rust' and run['populated_sd']:
                    for stage in ('status_settled', 'browser', 'details'):
                        run[stage]['ui_snapshot']['selected_app'] = {'directory': 'NoIconOld', 'name': 'No Icon Old'}

    def test_declared_fixture_matches_loaded_metadata_not_the_legacy_fallback(self):
        self.bind_declared_fixtures()
        result = self.review()
        self.assertEqual(result['state'], 'measured')
        self.assertEqual(result['scenarios']['populated-sd']['fixture_schema'], fixtures.SCHEMA)
        self.assertNotIn('success', result)

    def test_matching_wrong_trace_or_metadata_must_not_qualify(self):
        self.bind_declared_fixtures()
        for run in self.runs:
            if run['scenario'] == 'empty-sd':
                run['observed_actions'] = ['browser:wrong']
        self.runs[-1]['details']['ui_snapshot']['selected_app']['name'] = 'NoIconOld'
        self.runs[-1]['browser']['ui_snapshot']['selected_app']['directory'] = 'BrokenMeta'
        cases = self.review()['scenarios']
        self.assertIn('c: incorrect fixture or action trace', cases['empty-sd']['blocked_by'])
        self.assertIn('rust: incorrect fixture or action trace', cases['empty-sd']['blocked_by'])
        for stage in ('browser', 'details'):
            self.assertNotIn('measurement', cases['populated-sd']['frames'][stage])

    def test_matching_hash_alone_cannot_downgrade_a_declared_fixture(self):
        self.bind_declared_fixtures()
        for run in self.runs:
            if run['scenario'] == 'empty-sd':
                del run['fixture_schema'], run['observed_actions']
            else:
                run['actions_sha256'] = sha(b'unrelated but identical')
        result = self.review()
        for case in result['scenarios'].values():
            self.assertIn('rust: incorrect fixture or action trace', case['blocked_by'])
            self.assertNotIn('measurement', case['frames']['browser'])

    def test_legacy_command_error_and_missing_rust_pixels_block_even_after_success(self):
        run = self.runs[-1]
        run['details'] = {'ui_snapshot_error': 'private cmd failed with exit status 2'}
        del run['frames']
        del run['screen_size']
        del run['dolphin_exit_code']
        for path in (self.capture / 'matched-populated-sd-rust').glob('*.yuyv'):
            path.unlink()
        result = self.review()
        self.assertEqual(result['state'], 'incomplete')
        case = result['scenarios']['populated-sd']
        self.assertIn('rust: cleanup not verified', case['blocked_by'])
        details = case['frames']['details']
        self.assertIn('rust: snapshot command failed', details['blocked_by'])
        self.assertIn('rust: missing YUYV', details['blocked_by'])
        self.assertEqual(details['c']['sha256'], sha(frame(20)))
        self.assertNotIn('measurement', details)
        self.assertNotIn('private cmd', json.dumps(result))

    def test_wrong_screen_or_stale_snapshot_blocks_pixel_comparison(self):
        self.runs[1]['frames']['details']['screen'] = 'browser'
        self.runs[-1]['home']['ui_snapshot']['age_ms'] = 3000
        self.runs[-1]['details']['ui_snapshot']['focus'] = 'Delete'
        result = self.review()
        frames = result['scenarios']['populated-sd']['frames']
        self.assertIn('c: screen not confirmed', frames['details']['blocked_by'])
        self.assertIn('rust: incorrect selection or focus', frames['details']['blocked_by'])
        self.assertIn('rust: invalid or stale snapshot', frames['home']['blocked_by'])
        self.assertNotIn('measurement', frames['home'])
        self.assertNotIn('measurement', frames['details'])

    def test_different_dimensions_cannot_be_rescaled_for_a_measurement(self):
        self.runs[-1]['screen_size'] = [4, 3]
        result = self.review()
        browser = result['scenarios']['populated-sd']['frames']['browser']
        self.assertIn('different XFB dimensions', browser['blocked_by'])
        self.assertNotIn('measurement', browser)

    def test_mismatched_fixture_or_failed_guest_gates_each_pair(self):
        self.runs[-1]['fixture_sha256'] = sha(b'different')
        self.runs[0]['success'] = False
        result = self.review()
        self.assertEqual(result['state'], 'incomplete')
        self.assertIn('fixture_sha256: missing or different', result['scenarios']['populated-sd']['blocked_by'])
        self.assertIn('c: guest run failed', result['scenarios']['empty-sd']['blocked_by'])
        self.assertFalse(list(self.output.glob('*.png')))

    def test_catalog_must_match_actual_fixture_even_if_guests_agree(self):
        for run in self.runs:
            if run['populated_sd']:
                run['status_settled']['apps'] = 2
        case = self.review()['scenarios']['populated-sd']
        self.assertIn('c: unexpected apps', case['blocked_by'])
        self.assertIn('rust: unexpected apps', case['blocked_by'])

    def test_mismatched_frame_digest_is_not_a_comparison(self):
        self.runs[-1]['frames']['browser']['sha256'] = sha(b'stale')
        case = self.review()['scenarios']['populated-sd']['frames']['browser']
        self.assertIn('rust: unbound or changed YUYV', case['blocked_by'])
        self.assertNotIn('measurement', case)

    def test_single_result_cannot_disagree_with_index(self):
        self.write_archive()
        (self.capture / 'matched-empty-sd-c/result.json').write_text('{}')
        with self.assertRaisesRegex(ValueError, 'index'):
            compare.review(self.capture, self.output, self.images)

    def test_raw_size_does_not_establish_matching_logical_viewports(self):
        self.runs[0]['viewport'] = [640, 480]
        empty = self.review()['scenarios']['empty-sd']
        self.assertIn('logical viewport: missing or different', empty['blocked_by'])
        self.assertNotIn('measurement', empty['frames']['browser'])

    def test_placeholder_build_identity_and_timeout_cannot_pass_as_clean_runs(self):
        for run in self.runs:
            run['dolphin_sha256'] = '0' * 64
        self.runs[-1]['timed_out'] = True
        self.runs[1]['cleanup_errors'] = ['a signal was required']
        case = self.review()['scenarios']['populated-sd']
        self.assertIn('dolphin_sha256: missing or different', case['blocked_by'])
        self.assertIn('rust: guest run failed', case['blocked_by'])
        self.assertIn('c: cleanup not verified', case['blocked_by'])

    def test_rejects_duplicate_runs_and_unverified_artifact(self):
        self.runs.append(self.runs[0])
        with self.assertRaisesRegex(ValueError, 'run set'):
            self.review()
        self.runs.pop()
        self.images['rust'].write_bytes(b'other-build')
        with self.assertRaisesRegex(ValueError, 'image SHA-256'):
            self.review()

    def test_never_replaces_an_existing_report_or_writes_inside_the_capture(self):
        self.output.mkdir()
        with self.assertRaises(FileExistsError):
            self.review()
        self.output = self.capture / 'nested'
        with self.assertRaisesRegex(ValueError, 'outside'):
            self.review()
        self.assertFalse(self.output.exists())


if __name__ == '__main__':
    unittest.main()
