"""Host controls for the independently observed foreground ES relaunch."""
import struct
import unittest
from unittest.mock import Mock

import installed_es_relaunch as es


class EsRelaunchTests(unittest.TestCase):
    @staticmethod
    def valid_trace():
        return '\n'.join([es.TITLE_CONTEXT, *es.HANDOFF.values(), es.PROBE_REQUEST,
                          es.ES_REQUEST, es.IOS58, es.TITLE_CONTEXT,
                          *es.DESTINATION.values()])

    def test_classifies_same_process_explicit_es_relaunch(self):
        self.assertEqual(es.classify(self.valid_trace()),
                         [*es.HANDOFF, 'explicit_request', 'es_dispatch', 'ios58', 'installed_context',
                          *es.DESTINATION])

    def test_explicit_relaunch_requires_one_positive_request_and_new_render(self):
        trace = self.valid_trace()
        for bad in (trace.replace(es.ES_REQUEST, 'ES denied'),
                    trace.replace(es.IOS58, 'Starting IOS 0000000100000039'),
                    trace + '\n[OSREPORT]: IPC_RELAUNCH returned=-106',
                    trace + '\n' + es.PROBE_REQUEST,
                    trace.replace(es.PROBE_REQUEST, 'HBC_RETURN_PROBE: requesting HBC return'),
                    trace.replace(es.DESTINATION['fade'], ''),
                    trace.replace(es.TITLE_CONTEXT, es.TITLE_CONTEXT + '\n' + es.TITLE_CONTEXT, 1),
                    trace.replace(es.TITLE_CONTEXT, es.TITLE_CONTEXT +
                                  '\nLaunchPPCTitle: Title context changed: 000100014c554c5a', 1),
                    trace.replace(es.TITLE_CONTEXT + '\n', '', 1).replace(es.PROBE_REQUEST,
                                  es.TITLE_CONTEXT + '\n' + es.PROBE_REQUEST, 1)):
            with self.subTest(bad=bad), self.assertRaises(RuntimeError):
                es.classify(bad)

    def test_two_cycles_require_distinct_complete_ordered_boot_windows(self):
        one = self.valid_trace()
        two = one + '\n' + one.split('\n', 1)[1]
        self.assertEqual(es.classify_cycles(one, 1), [es.classify(one)])
        self.assertEqual(es.classify_cycles(two, 2), [es.classify(one), es.classify(one)])
        bad_second = two.rsplit(es.DESTINATION['fade'], 1)[0]
        repeated_claim = one + '\n' + '\n'.join((*es.HANDOFF.values(), es.PROBE_REQUEST))
        for text in (one, bad_second, repeated_claim, two + '\n' + es.PROBE_REQUEST):
            with self.subTest(text=text), self.assertRaises(RuntimeError):
                es.classify_cycles(text, 2)

    def test_second_cycle_cannot_borrow_the_first_child_events(self):
        one = self.valid_trace()
        second = one.split('\n', 1)[1].replace(es.ES_REQUEST, '').replace(es.PROBE_REQUEST, '')
        with self.assertRaises(RuntimeError):
            es.classify_cycles(one + '\n' + second, 2)

    def test_return_witness_requires_new_execution_and_exact_hbc_code(self):
        address = 0x800f1c98
        code = bytes(range(64))
        debug = Mock()
        debug.memory.side_effect = [bytes(64), code]
        debug.stopped.return_value = 'T0540:800f1c98;01:817fffb0;'
        proof = es.observe_return_code(debug, address, code, 10)
        self.assertEqual(proof['symbol'], es.RETURN_CODE)
        self.assertEqual(proof['address'], '800f1c98')
        self.assertTrue(proof['absent_in_child'])
        debug.stopped.assert_called_once_with(10)
        debug.write.assert_not_called()
        for actual in ([code], [bytes(64), code[::-1]]):
            with self.subTest(actual=actual), self.assertRaises(RuntimeError):
                debug.memory.side_effect = actual
                es.observe_return_code(debug, address, code, 10)

    def test_matching_receiver_tick_is_not_a_boot_identity(self):
        code = {'absent_in_child': True, 'symbol': es.RETURN_CODE}
        before, after = {'session': 1000}, {'session': 1000}
        self.assertTrue(es.receiver_token_reused(before, after, code))
        for invalid in ({}, {'absent_in_child': False}):
            with self.assertRaises(RuntimeError):
                es.receiver_token_reused(before, after, invalid)

    def test_normal_elf_entry_uses_executable_load_segment_and_file_offset(self):
        payload = bytearray(0x300)
        struct.pack_into('>16sHHIIIIIHHHHHH', payload, 0,
                         b'\x7fELF\1\2\1' + bytes(9), 2, 20, 1,
                         es.ENTRY, 52, 0, 0, 52, 32, 1, 0, 0, 0)
        struct.pack_into('>8I', payload, 52, 1, 0x100, es.ENTRY, es.ENTRY, 0x200, 0x200, 5, 4)
        self.assertEqual(es.elf_entry_offset(payload), 0x100)
        for off, word in ((24, es.ENTRY + 2), (52, 0), (56, len(payload)), (72, 0x100), (76, 4)):
            with self.subTest(off=off, word=word), self.assertRaises(ValueError):
                altered = payload[:]
                struct.pack_into('>I', altered, off, word)
                es.elf_entry_offset(altered)

    def test_child_frame_is_the_current_sdk_buffer(self):
        width, height = 640, 480
        mode = struct.pack('>IHHH', 0, width, 400, height)
        ptr, n = 0xc0300000, width * height * 2
        self.assertEqual(es.validate_probe_frame(mode, ptr, ptr, n), (0x80300000, width, height))
        for values in ((mode, ptr, ptr + 0x200, n), (mode, ptr, ptr, n - 1),
                       (mode, 0xc1ffffff, 0xc1ffffff, n), (mode[:-2], ptr, ptr, n)):
            with self.subTest(values=values), self.assertRaises(ValueError):
                es.validate_probe_frame(*values)

    def test_console_requires_exact_pixels_of_visible_handoff_text(self):
        # Independently place one glyph's two strokes on a black SDK console.
        font = bytearray(4096)
        font[65 * 16 + 1] = 0b11000010
        font[65 * 16 + 2] = 0b00110000
        width, height = 128, 96
        black = b'\x10\x80' * (width * height)
        sample = bytearray(black)
        for dx, dy in ((0, 1), (1, 1), (6, 1), (2, 2), (3, 2)):
            sample[2 * ((32 + dy) * width + 32 + dx)] = 0xc0
        proof = es.probe_console_text(bytes(sample), width, height, font, b'A')
        self.assertEqual(proof['text_xy'], [32, 32])
        self.assertEqual(proof['foreground_pixels'], 5)
        for invalid in (black, b'\x01\xfe' * (width * height), bytes(sample)[::-1],
                        (b'\xc0\x80\x10\x80' * (width * height // 2))):
            with self.subTest(invalid=hash(invalid)), self.assertRaises(ValueError):
                es.probe_console_text(invalid, width, height, font, b'A')

    def test_elf_handoff_verifies_expected_app_path_not_a_dol_path(self):
        code = bytes(range(256))
        patched = bytearray(code)
        args = b'sd:/apps/selfload/boot.elf\0\0'
        patched[8:20] = struct.pack('>4sII', b'_arg', 0x8132fc00, len(args))
        debug = Mock()
        debug.memory.side_effect = [patched, args]
        self.assertEqual(es.flow.verify_loaded_entry(debug, code, 0, es.ENTRY, kind='elf')['path'],
                         'sd:/apps/selfload/boot.elf')

    def test_partial_relaunch_never_passes_without_title_context_and_rendering(self):
        result = {'success': True, 'es_relaunch': {}}
        es.preserve_evidence('\n'.join((es.PROBE_REQUEST, es.ES_REQUEST)), result)
        self.assertTrue(result['es_relaunch']['guest_requested_es_relaunch'])
        self.assertTrue(result['es_relaunch']['ios_requested_title'])
        self.assertFalse(result['es_relaunch']['ios_selected_title'])
        self.assertFalse(result['success'])
