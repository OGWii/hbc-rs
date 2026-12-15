"""Synthetic matched SD trees, not guest execution or physical media."""
import json
from pathlib import Path
import struct
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zlib

import reborn_sd_fixtures as fixtures
from test_hbc_ui_dolphin import make_nonlaunching_dol


class FixtureTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.pair = self.root / 'pair'

    def test_inputs_are_identical_independent_and_portable(self):
        expected = fixtures.create_pair(self.pair, 'populated-sd')
        self.assertEqual(expected, fixtures.verify_pair(self.pair, 'populated-sd'))
        self.assertEqual(expected, fixtures.create_pair(self.root / 'elsewhere', 'populated-sd'))
        self.assertNotIn(str(self.root), json.dumps(expected))
        self.assertNotIn('actions_sha256', expected)
        self.assertNotIn('success', expected)
        self.assertEqual(expected['apps'], 3)
        self.assertEqual(len(expected['files']), 7)
        self.assertEqual(expected['name_order'], ['NoIconOld', 'ValidNew', 'BrokenMeta'])
        self.assertEqual(expected['date_order'], ['ValidNew', 'NoIconOld'])
        self.assertEqual(expected['custom_order'], ['ValidNew', 'NoIconOld', 'BrokenMeta'])
        c = self.pair / 'c/Load/WiiSDSync/apps'
        rust = self.pair / 'rust/Load/WiiSDSync/apps'
        for item in c.rglob('*'):
            if item.is_file():
                peer = rust / item.relative_to(c)
                self.assertFalse(peer.samefile(item))
                self.assertEqual(item.read_bytes(), peer.read_bytes())
        self.assertFalse((c / 'NoIconOld/icon.png').exists())
        with self.assertRaises(ET.ParseError):
            ET.parse(c / 'BrokenMeta/meta.xml')

    def test_declared_xml_and_real_rgba_png_need_no_external_assets(self):
        valid = fixtures.apps_for('valid-app')['ValidNew']
        self.assertEqual(valid['boot.dol'], make_nonlaunching_dol())
        xml = valid['meta.xml']
        self.assertTrue(xml.startswith(b'<?xml version="1.0" encoding="UTF-8"'))
        app = ET.fromstring(xml)
        self.assertEqual((app.tag, app.attrib), ('app', {'version': '1'}))
        self.assertEqual(app.findtext('name'), 'Valid New')
        self.assertEqual(app.findtext('release_date'), '20250201120000')
        self.assertEqual(app.findtext('short_description'), 'Valid app with icon')
        self.assertIn('&', app.findtext('long_description'))
        png = valid['icon.png']
        self.assertEqual(png[:8], b'\x89PNG\r\n\x1a\n')
        offset = 8
        for kind in (b'IHDR', b'IDAT', b'IEND'):
            size, tag = struct.unpack_from('>I4s', png, offset)
            self.assertEqual(kind, tag)
            data = png[offset + 8:offset + 8 + size]
            self.assertEqual(struct.unpack_from('>I', png, offset + 8 + size)[0], zlib.crc32(tag + data))
            if tag == b'IHDR':
                self.assertEqual(struct.unpack('>IIBBBBB', data), (128, 48, 8, 6, 0, 0, 0))
            if tag == b'IDAT':
                self.assertEqual(zlib.decompress(data), (b'\0' + b'\x22\x99\xdc\xff' * 128) * 48)
            offset += 12 + size
        self.assertEqual(offset, len(png))

    def test_missing_and_invalid_inputs_change_only_one_file(self):
        valid = fixtures.apps_for('valid-app')['ValidNew']
        for defect, name in [('icon', 'icon.png'), ('metadata', 'meta.xml')]:
            for state in ('missing', 'invalid'):
                scenario = f'{state}-{defect}'
                with self.subTest(scenario=scenario):
                    files = fixtures.apps_for(scenario)['ValidNew']
                    self.assertEqual([key for key, value in valid.items() if files.get(key) != value], [name])
                    if state == 'missing':
                        self.assertNotIn(name, files)
                    elif name == 'meta.xml':
                        with self.assertRaises(ET.ParseError):
                            ET.fromstring(files[name])
                    else:
                        self.assertFalse(files[name].startswith(b'\x89PNG'))

    def test_empty_and_large_catalog_bounds_and_distinct_sort_keys(self):
        empty = fixtures.create_pair(self.pair, 'empty-sd')
        self.assertEqual(empty['files'], {})
        self.assertTrue((self.pair / 'rust/Load/WiiSDSync/apps').is_dir())
        self.assertEqual(len(fixtures.apps_for('large-catalog')), 1024)
        all_hashes = {fixtures.describe(case)['fixture_sha256'] for case in fixtures.SCENARIOS}
        self.assertEqual(len(all_hashes), len(fixtures.SCENARIOS))
        sort = fixtures.describe('sorting')
        self.assertEqual(sort['name_order'], ['amber', 'birch', 'cedar'])
        self.assertEqual(sort['date_order'], ['cedar', 'birch', 'amber'])
        self.assertEqual(sort['custom_order'], ['amber', 'cedar', 'birch'])
        entries = fixtures.apps_for('sorting')
        values = [ET.fromstring(entries[x]['meta.xml']).findtext('sort_id') for x in sort['custom_order']]
        self.assertEqual(values, ['-30', '-30', '-10'])

    def test_refuse_existing_outputs_unexpected_entries_links_and_tampered_manifest(self):
        fixtures.create_pair(self.pair, 'populated-sd')
        apps = self.pair / 'c/Load/WiiSDSync/apps'
        icon = apps / 'ValidNew/icon.png'
        with self.assertRaises(FileExistsError):
            fixtures.create_pair(self.pair, 'empty-sd')
        data = icon.read_bytes()
        icon.write_bytes(data[:-1] + b'X')
        with self.assertRaises(ValueError):
            fixtures.verify_pair(self.pair, 'populated-sd')
        icon.write_bytes(data)
        (apps / 'Extra').mkdir()
        with self.assertRaises(ValueError):
            fixtures.verify_pair(self.pair, 'populated-sd')
        (apps / 'Extra').rmdir()
        icon.unlink()
        icon.symlink_to(self.pair / 'rust/Load/WiiSDSync/apps/ValidNew/icon.png')
        with self.assertRaises(ValueError):
            fixtures.verify_pair(self.pair, 'populated-sd')
        icon.unlink()
        icon.write_bytes(data)
        (self.pair / 'manifest.json').write_text('{}')
        with self.assertRaises(ValueError):
            fixtures.verify_pair(self.pair, 'populated-sd')

    def test_bind_only_complete_observed_input_and_intact_tree(self):
        manifest = fixtures.create_pair(self.pair, 'populated-sd')
        observed = ['browser:NoIconOld', 'press:A', 'app_details:NoIconOld', 'press:B',
                    'browser:NoIconOld', 'press:HOME', 'home:strip']
        c = fixtures.bind_run(self.pair / 'c', 'populated-sd', observed)
        self.assertEqual(c['fixture_sha256'], manifest['fixture_sha256'])
        self.assertEqual(c, fixtures.bind_run(self.pair / 'rust', 'populated-sd', observed))
        self.assertNotIn('success', c)
        for wrong in (observed[:-1], ['press:A', *observed], list(reversed(observed))):
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                fixtures.bind_run(self.pair / 'c', 'populated-sd', wrong)
        (self.pair / 'rust/Load/WiiSDSync/apps/ValidNew/icon.png').unlink()
        with self.assertRaises(ValueError):
            fixtures.bind_run(self.pair / 'rust', 'populated-sd', observed)


if __name__ == '__main__':
    unittest.main()
