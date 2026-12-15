"""Host-only regressions for matched guest observations and failure boundaries."""
import configparser
import copy
import os
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import Mock, patch

import matched_nogui_state as state
import matched_reborn_nogui as run


SELECTION = {'name': 'No Icon Old', 'directory': 'NoIconOld'}
ORDER = ('browser', 'details', 'after_details', 'home', 'after_home')
ACTIONS = (('A', 'details'), ('B', 'after_details'), ('HOME', 'home'), ('B', 'after_home'))


def receipt(kind):
    run = {'kind': kind, 'emulator_sha256': 'a'*64, 'sd_sha256': 'b'*64, 'sd_after_sha256': 'b'*64,
            'fixture_sha256': 'c'*64, 'dol_sha256': ('d' if kind=='c' else 'e')*64,
            'pid': 42 if kind=='c' else 43, 'profile': kind, 'viewport': [852, 480],
            'guest_xfb_dimensions': [640, 480],
            'format': 'YUYV422-retrace-latch', 'forced': False, 'exit_code': 0,
            'cleanup_verified': True, 'foreground_is_emulator': False, 'socket_removed': True,
            'profile_removed': True, 'success': True,
            'frames': {label: {'state': state.canonical_scene(label, SELECTION)} for label in ORDER},
            'actions': [{'action': action, 'target': target, 'released': True, 'keys': list(state.PAD[action])} for action, target in ACTIONS]}
    run['trace_sha256'] = state.trace_digest(state.check_trace(run, SELECTION)[1])
    return run


class MatchTests(unittest.TestCase):
    def test_equivalent_semantics_do_not_claim_pixel_identity(self):
        c, rust = receipt('c'), receipt('rust')
        self.assertIsNone(state.verify_pair(c,rust,852,SELECTION))
        self.assertNotIn('metrics', c)
        rust['frames']['home']['state']['focus'] = 'Shot'
        with self.assertRaisesRegex(RuntimeError, 'focus'):
            state.verify_pair(c,rust,852,SELECTION)

    def test_different_profile_input_cleanliness_and_viewport_never_match(self):
        c = receipt('c')
        for key,value in [('sd_sha256','z'*64), ('sd_after_sha256','z'*64), ('exit_code',-9),
                          ('forced',True), ('foreground_is_emulator',True),
                          ('cleanup_verified',False), ('profile_removed',False),
                          ('socket_removed',False), ('viewport',[640,480]), ('profile','c'),
                          ('pid',42), ('dol_sha256',c['dol_sha256']), ('format','RGB8'),
                          ('trace_sha256','f'*64)]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                state.verify_pair(c,{**receipt('rust'),key:value},852,SELECTION)

    def test_clean_but_incomplete_trace_is_not_a_complete_pass(self):
        rust = receipt('rust')
        del rust['frames']['home']
        state.verify_pair_envelope(receipt('c'), rust, 852)
        with self.assertRaisesRegex(ValueError, 'out-of-order'):
            state.verify_pair(receipt('c'), rust, 852, SELECTION)
        rust = receipt('rust')
        rust['actions'][2]['released'] = False
        with self.assertRaisesRegex(ValueError, 'controller'):
            state.verify_pair(receipt('c'), rust, 852, SELECTION)
        rust = receipt('rust')
        rust['actions'].append(copy.deepcopy(rust['actions'][0]))
        with self.assertRaises(ValueError):
            state.verify_pair(receipt('c'), rust, 852, SELECTION)

    def test_clean_observed_prefix_does_not_invent_the_missing_home_frame(self):
        rust = receipt('rust')
        rust['frames'].pop('after_home')
        seen, trace = state.trace_prefix(rust,SELECTION)
        self.assertEqual(seen,ORDER[:-1])
        self.assertEqual(len(trace),7)
        self.assertEqual(trace[-1]['screen'],'home')
        with self.assertRaisesRegex(ValueError,'incomplete'):
            state.check_trace(rust,SELECTION)

    def test_explicit_grid_exercise_extends_only_the_populated_trace(self):
        self.assertEqual(state.expected_trace(SELECTION,False)[0],ORDER)
        stages, actions = state.expected_trace(SELECTION,True)
        self.assertEqual(stages,ORDER+('grid','after_grid'))
        self.assertEqual(actions[-2:],(('Y','grid'),('Y','after_grid')))
        with self.assertRaises(ValueError):
            state.expected_trace(None,True)

    def test_new_grid_event_must_follow_the_input_boundary(self):
        old = ('I[OSREPORT]: HBC_UI_EVENT v=1 name=browser_page_presented start=0 columns=1\n')
        new = ('I[OSREPORT]: HBC_UI_EVENT v=1 name=browser_page_presented start=0 columns=4\n')
        with patch.object(run,'read_log',return_value=old+new):
            self.assertEqual(run.layout_event(Path('x'),len(old),4),{'page_start':0,'columns':4})
            self.assertIsNone(run.layout_event(Path('x'),len(old+new),4))
            with self.assertRaises(RuntimeError):
                run.layout_event(Path('x'),len(old),3)
            with self.assertRaises(RuntimeError):
                run.layout_event(Path('x'),0,4)

    def test_pad_release_is_guest_poll_not_fifo_write(self):
        d = Mock()
        d.command.side_effect = ['00000000','00000800','00000000','00000000']
        stops = Mock(debug=d)
        stops.at.return_value = 'T0540:801c257c;'
        value = state.pad_release(stops,0x801c257c,0x801c25b4,0x0800)
        self.assertEqual(value['samples'],[0x0800,0])
        self.assertEqual(value['held'],0)
        stops.at.assert_any_call((0x801c25b4,'4e800020'))

    def test_published_rust_symbol_table_shape_is_checked(self):
        rows = [f'{0x80004000+i*512:08x} {size or 128:08x} '
                + ('b' if size else 'T') + ' ' + name
                for i,(name,size) in enumerate(state.REQUIRED_RUST.items())]
        self.assertEqual(state.rust_symbols('\n'.join(rows)).keys(), state.REQUIRED_RUST.keys())
        for invalid in (rows[:-1], rows+rows[:1], ['10000170 4 b '+state.R_LATCH, *rows],
                        [*rows[:-1], rows[-1].replace('00000004', '00000008')]):
            with self.subTest(rows=len(invalid)), self.assertRaises(ValueError):
                state.rust_symbols('\n'.join(invalid))

    def test_guest_pointers_resolve_mem1_and_mem2_aliases_but_not_mmio(self):
        for original, canonical in ((0xd0002020, 0x90002020), (0x80a96000, 0x80a96000),
                                    (0xc07e5480, 0x807e5480), (0x807e5480, 0x807e5480)):
            self.assertEqual(state.guest_address(original, state.FRAME_BYTES, alignment=32),canonical)
        for invalid in (0, 0x82100000, 0xd4ffffff, 0xd3fffff0, 0xc07e5481, 0x81800000, 0x817ff000):
            with self.subTest(pointer=invalid),self.assertRaises(ValueError):
                state.guest_address(invalid,state.FRAME_BYTES,alignment=32)

    def test_stale_home_or_readback_changed_during_pause_is_not_evidence(self):
        d = Mock()
        d.memory.side_effect = [bytes.fromhex('d0002020'), bytes(state.FRAME_BYTES),
                                bytes.fromhex('d0098020')]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/'frame'
            with self.assertRaisesRegex(RuntimeError, 'changed'):
                state.xfb(d,state.C_LATCH,path)
            self.assertFalse(path.with_suffix('.png').exists())

    def test_c_focus_and_title_are_read_from_the_actual_guest_entry(self):
        class Guest:
            def memory(self,address,length):
                if address==state.C_BROWSER: return (0x80010000).to_bytes(4,'big')
                if address==0x80010058: return b'\x04'
                if address==state.C_TOP_OFFSET: return b'\0\0'
                if address==state.C_FIRST_SET: return b'\x01'
                if address==state.C_ENTRIES: return bytes.fromhex('90002000')
                if address==0x9000200c: return bytes.fromhex('90003000')
                if address==0x90002014: return bytes.fromhex('90004000')
                if address==0x90004000: return bytes.fromhex('90005000')
                if address==0x90003000: return b'NoIconOld\0'.ljust(length,b'\0')
                if address==0x90005000: return b'No Icon Old\0'.ljust(length,b'\0')
                raise AssertionError(hex(address))

            def command(self,cmd,**kwargs):
                if cmd!='p1d': raise AssertionError(cmd)
                return '80010000'

        self.assertEqual(state.c_view(Guest(),['NoIconOld']), ('browser', SELECTION))
        with self.assertRaisesRegex(RuntimeError,'catalog entry changed'):
            state.c_view(Guest(),['Different'])

    def test_c_video_dimensions_read_from_guest_not_aspect_override(self):
        d = Mock()
        d.memory.side_effect = [bytes.fromhex('90001000'), struct.pack('>IHHH',5,640,456,480)]
        self.assertEqual(state.c_dimensions(d),(640,480))
        d.memory.assert_any_call(0x90001000,10)

    def test_rust_option_none_after_home_is_not_a_stale_screen(self):
        d = Mock()
        d.memory.return_value = b'\0\0\0\x02'+bytes(292)
        self.assertIsNone(state.read_rust_scene(d,{state.R_PREFIX+'UI_SNAPSHOT':0x80200000}))
        d.memory.return_value = b'\0\0\0\x03'+bytes(292)
        with self.assertRaises(ValueError):
            state.read_rust_scene(d,{state.R_PREFIX+'UI_SNAPSHOT':0x80200000})

    def test_home_requires_real_strip_animation_and_default_focus(self):
        d = Mock()
        d.command.return_value = '80004000'
        fields = [640,480,256,0,0,0,0,0,0,0,0,0,0,0,0,1,102,102]
        d.memory.return_value = struct.pack('>18i',*fields)
        self.assertEqual(state.c_home(d),256)
        for index,wrong in ((8,2),(16,100),(2,257)):
            invalid = fields.copy()
            invalid[index] = wrong
            d.memory.return_value = struct.pack('>18i',*invalid)
            with self.subTest(index=index),self.assertRaises(RuntimeError):
                state.c_home(d)

    def test_stop_requires_actual_execution_and_removes_watch(self):
        d = Mock(stop_replies=[])
        d.command.return_value = '81380744'
        d.memory.return_value = bytes.fromhex('2c1f0000')
        d.stopped_at.return_value = 'T0540:81380744;'
        visits = state.Stops(d,2)
        self.assertEqual(visits.at(state.C_HOME_RETRACE),'T0540:81380744;')
        d.send.assert_called_once_with('c')
        self.assertTrue(visits.paused)
        self.assertEqual([c.args for c in d.breakpoint.call_args_list],
                         [(0x81380744,),(0x81380744,False)])
        d.command.return_value = '81380748'
        with self.assertRaisesRegex(RuntimeError,'own the stop'):
            visits.at(state.C_HOME_RETRACE)

    def test_a_button_is_never_resent_on_ambiguous_stop(self):
        stops = Mock()
        stops.at.side_effect = TimeoutError('no details entry')
        trace = []
        r,w = os.pipe()
        try:
            with self.assertRaises(TimeoutError):
                state.action(w,'A','details',stops,trace,watch=state.C_DIALOG)
            with self.assertRaises(ValueError):
                state.action(w,'A','after_home',stops,trace)
            self.assertEqual(os.read(r,256),b'PRESS A\nRELEASE A\n')
        finally:
            os.close(r)
            os.close(w)
        self.assertEqual(len(trace),1)
        self.assertTrue(trace[0]['released'])

    def test_home_fifo_chord_is_two_button_edges_in_one_record(self):
        stops = Mock()
        r,w = os.pipe()
        try:
            state.action(w,'HOME','home',stops,[],watch=state.C_HOME_DRAW)
            self.assertEqual(os.read(r,256),b'PRESS Z\nPRESS START\nRELEASE Z\nRELEASE START\n')
        finally:
            os.close(r)
            os.close(w)

    def test_safe_profile_no_writes_no_remote_or_desktop_input(self):
        with tempfile.TemporaryDirectory() as temp:
            profile = Path(temp)
            pipe = run.configure_profile(profile,folder_sync=False,pad=True)
            self.assertTrue(pipe.is_fifo())
            cfg = configparser.ConfigParser()
            cfg.read(profile/'Config/Dolphin.ini')
            self.assertEqual(cfg.getint('Core','SIDevice0'),6)
            self.assertFalse(cfg.getboolean('Core','WiiSDCardAllowWrites'))
            self.assertFalse(cfg.getboolean('Core','WiiSDCardEnableFolderSync'))
            self.assertFalse(cfg.getboolean('Analytics','Enabled'))
            self.assertIn('Device = Pipe/0/matched',(profile/'Config/GCPadNew.ini').read_text())
            for n in range(1,5):
                self.assertIn(f'[Wiimote{n}]\nSource=0',(profile/'Config/WiimoteNew.ini').read_text())

    def test_only_proven_headless_command_with_explicit_viewport(self):
        prefix = ['dolphin-emu-nogui','-p','headless']
        for width, setting in ((640, 'SYSCONF.IPL.AR=0'), (852, 'SYSCONF.IPL.AR=1')):
            command = run.command(prefix,Path('fresh'),Path('probe.dol'),width)
            self.assertIn(setting,command)
            self.assertEqual(command[:3],prefix)
        for invalid,width in ((prefix,720), (['dolphin','-p','macos'],640), (['dolphin-emu-nogui'],852)):
            with self.assertRaises(ValueError):
                run.command(invalid,Path('fresh'),Path('probe.dol'),width)

    def test_scan_count_is_an_exact_guest_log_match(self):
        amount = 'HBC: storage scan applied: volume=Some(Sd), apps='
        proc = Mock()
        proc.poll.return_value = None
        with (patch.object(run,'read_log',side_effect=[amount+'30',amount+'3']) as read,
              patch.object(run.time,'sleep')):
            self.assertTrue(run.log_until(Path('profile/log'),proc,amount+'3'))
            self.assertEqual(read.call_count,2)

    def test_no_spin_after_owned_process_exits_before_guest_events(self):
        proc = Mock()
        proc.poll.return_value = 0
        with patch.object(run,'read_log') as read:
            with self.assertRaisesRegex(RuntimeError,'Dolphin stopped'):
                run.log_until(Path('profile/log'),proc,'fade complete')
            read.assert_not_called()


if __name__ == '__main__':
    unittest.main()
