"""Regression checks for Dolphin screenshots stored below a title directory."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from dolphin_test_support import verify_installed_hbc_stub, verify_preserved_hbc_stub
from test_channel_wad_dolphin import capture_screenshot, installed_return_checks


class ScreenshotTests(unittest.TestCase):
    def test_copies_new_nested_screenshot_and_excludes_previous_image(self):
        with tempfile.TemporaryDirectory(dir='/Volumes/SSD/WiiDev/tmp') as temporary:
            root = Path(temporary)
            screenshots = root / 'ScreenShots'
            title = screenshots / 'OHBC'
            title.mkdir(parents=True)
            (title / 'old.png').write_bytes(b'previous image')
            output = root / 'evidence'
            output.mkdir()

            def save_image(fd, button):
                self.assertEqual((fd, button), (12, 'Y'))
                (title / 'new.png').write_bytes(b'new screenshot bytes')

            with patch('test_channel_wad_dolphin.tap', side_effect=save_image), patch('test_channel_wad_dolphin.time.sleep'):
                result = capture_screenshot(12, screenshots, output)
            self.assertEqual(result.read_bytes(), b'new screenshot bytes')


class StubReturnTests(unittest.TestCase):
    def test_caller_preservation_checks_configuration_and_executable_entry(self):
        caller = bytes.fromhex('480000105354554248415858') + bytes(0x1710 - 12)
        self.assertEqual(verify_preserved_hbc_stub(caller, caller), '00' * 16)
        with self.assertRaises(RuntimeError):
            verify_preserved_hbc_stub(caller, caller[:-1] + b'x')
        invalid = bytes(4) + caller[4:]
        with self.assertRaises(RuntimeError):
            verify_preserved_hbc_stub(invalid, invalid)

    def test_installed_copy_without_id_is_not_parity(self):
        code = b'example'
        actual = code.ljust(0x1700, b'\0') + b'LOADKTHX' + bytes.fromhex('000100014f484243')
        self.assertEqual(verify_installed_hbc_stub(actual, code, '000100014f484243'),
                         '4c4f41444b544858000100014f484243')
        with self.assertRaises(RuntimeError):
            verify_installed_hbc_stub(actual[:-16] + bytes(16), code, '000100014f484243')

    def test_initial_title_launch_or_missing_relaunch_does_not_count(self):
        handoff = 'HBC: transferring executable control'
        request = 'IOCTL_ES_LAUNCH 000100014f484243 '
        title = 'LaunchPPCTitle: Title context changed: 000100014f484243'
        browser = 'HBC: startup complete; entering render loop'
        upload = {'input_sha256': 'fixture', 'result': 'host_write_complete'}
        def checks(log):
            return installed_return_checks(log, upload, 'fixture', '000100014f484243')
        self.assertTrue(all(checks(handoff + request + title + browser).values()))
        for invalid in (request + title + handoff + browser, handoff + browser,
                        handoff + request + title):
            self.assertFalse(all(checks(invalid).values()))


if __name__ == '__main__':
    unittest.main()
