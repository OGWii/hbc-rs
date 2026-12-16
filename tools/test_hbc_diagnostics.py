"""No TCP socket is opened. Exercise main(), packet bytes, and the real parser."""
from contextlib import redirect_stdout, redirect_stderr
from io import BytesIO, StringIO
import json
import socket
import struct
import unittest
from unittest.mock import patch
from test_hbc_control import client


class Offline(unittest.TestCase):
    def invoke(self, command, payload=b'', error=None, code=0):
        out, err = StringIO(), StringIO()
        with patch.object(socket, 'create_connection', side_effect=error) as connect:
            peer = connect.return_value.__enter__.return_value
            peer.recv.side_effect = BytesIO(payload).read
            with redirect_stdout(out), redirect_stderr(err):
                result = client.main(['--wii', 'wii.test', *command.split()])
            self.assertEqual(result, code, err.getvalue())
            self.assertEqual(connect.call_count, 1)
            if not error:
                self.assertEqual(peer.sendall.call_count, 1)
                self.packet = peer.sendall.call_args[0][0]
        return out.getvalue(), err.getvalue()

    @staticmethod
    def frame(data):
        raw = json.dumps(data).encode()
        return struct.pack('>iI', 0, len(raw)) + raw

    def test_diagnose(self):
        out, _ = self.invoke('diagnose', self.frame(dict(version='1', network='listening', heap_free=40, crash='private')))
        self.assertEqual(self.packet, b'HBCS'+bytes(12))
        self.assertEqual(json.loads(out)['heap_free'], 40)
        self.assertNotIn('private', out)


    def test_screen_reports_fresh_selection_and_focus(self):
        snapshot = dict(schema=1, screen="app_details", view=None, focus="Load",
                        selected_app=dict(name="Example", directory="example"), age_ms=18)
        out, _ = self.invoke("screen", self.frame(dict(version="1", network="listening", ui_snapshot=snapshot)))
        self.assertEqual(self.packet, b"HBCS" + bytes(12))
        self.assertEqual(json.loads(out), snapshot)

    def test_screen_explains_old_build_no_frame_and_stale_frame(self):
        health = dict(version="1", network="listening")
        cases = (
            (health, "does not support screen snapshots"),
            ({**health, "ui_snapshot": None}, "has not presented a screen"),
            ({**health, "ui_snapshot": dict(schema=1, screen="browser", view=None,
               focus=None, selected_app=None, age_ms=2001)}, "snapshot is stale"),
            ({**health, "ui_snapshot": dict(schema=1, screen="browser", view=None,
               focus=None, selected_app=None, age_ms=True)}, "invalid HBC screen snapshot"),
        )
        for reply, reason in cases:
            with self.subTest(reason=reason):
                out, err = self.invoke("screen", self.frame(reply), code=1)
                self.assertFalse(out)
                self.assertIn(reason, err)
                self.assertIn("wii.test:4299", err)

    def test_info(self):
        for i, name in enumerate(['System', 'Video', 'Storage', 'USB', 'Network']):
            out, _ = self.invoke('info '+name.lower(), self.frame({name: {'Serial':'private', 'Console ID':'private', 'MAC':'private', 'Wi-Fi network':'private', 'Mode':'480i'}}))
            self.assertIn(name, json.loads(out))
            self.assertNotIn('private', out)
            self.assertEqual(self.packet, b'HBCH'+struct.pack('>H', 1<<i)+bytes(10))

    def test_bad(self):
        for payload in (b'x', struct.pack('>iI',0,8193), self.frame({'Storage':{}}), self.frame([]),
                        struct.pack('>iI',0,1)+b'{', struct.pack('>iI',-12,0)):
            out, err = self.invoke('info video', payload, code=1)
            self.assertFalse(out)
            self.assertIn('wii.test:4299', err)
            self.assertIn('info', err)

    def test_info_errors_name_the_cause_and_next_check(self):
        cases = (
            (b"x", "Truncated reply: 1/8 bytes"),
            (struct.pack(">iI", -12, 0), "HBC ran out of memory"),
            (struct.pack(">iI", 0, 8193), "invalid report length 8193"),
            (self.frame({"Storage": {"SD card": "mounted"}}), "missing or empty DEV Info page: Video"),
        )
        for payload, problem in cases:
            with self.subTest(problem=problem):
                _, err = self.invoke("info video", payload, code=1)
                self.assertIn(problem, err)
                self.assertIn("Check the HBC build and Wiiload port", err)
                self.assertIn("No action was submitted", err)

    def test_connection(self):
        for problem in (ConnectionRefusedError('refused'), TimeoutError('timed out'), socket.gaierror('unknown host')):
            _, err = self.invoke('status', error=problem, code=1)
            self.assertIn('wii.test:4299', err)
            self.assertIn('LAN', err)

    def test_legacy(self):
        out, _ = self.invoke('status', struct.pack('>4sBBBBIIHH', b'HBCC',1,2,6,0,7,9,2,0)+b'OK')
        self.assertEqual(out, 'session=9 request=7 operation=6 completed: OK\n')
        self.assertEqual(self.packet, b'HBCQ'+bytes([1])+bytes(11))

    def test_invalid_arguments_no_request(self):
        for args in (['info'], ['info', 'all'], ['diagnose','system']):
            with patch.object(socket,'create_connection') as connect, redirect_stderr(StringIO()):
                with self.assertRaises(SystemExit):
                    client.main(args)
                connect.assert_not_called()

    def test_bad_health(self):
        for value in ({}, {'version': 123, 'network':'listening'}, {'version':'1','network':''}):
            out, err = self.invoke('diagnose', self.frame(value), code=1)
            self.assertFalse(out)
            self.assertIn('version', err)

    def test_reconciled_subcommand_dispatch(self):
        with patch('hbc_wad_stage.run', return_value=0) as wad_run:
            self.assertEqual(client.main(['--wii', 'wii.test', 'wad-ls']), 0)
            wad_run.assert_called_once_with('wii.test', 4299, 70, 'wad-ls', [])
        with patch('hbc_bt_trace.run', return_value=0) as bt_run:
            self.assertEqual(client.main(['--wii', 'wii.test', 'bt-capture', '--seconds', '5']), 0)
            bt_run.assert_called_once_with('wii.test', 4299, ['--seconds', '5'])
        with patch('hbc_tetris_control.main', return_value=0) as tetris_run:
            self.assertEqual(client.main(['--wii', 'wii.test', 'tetris', 'start']), 0)
            tetris_run.assert_called_once_with('wii.test', ['start'])
        with patch('hbc_tetris_bt_report.main', return_value=0) as bt_rep:
            self.assertEqual(client.main(['--wii', 'wii.test', 'tetris-bt-report', 'run_dir']), 0)
            bt_rep.assert_called_once_with('wii.test', 4299, 70, ['run_dir'])
        with patch.object(client, 'run_command', return_value=0) as run_cmd:
            self.assertEqual(client.main(['--wii', 'wii.test', 'set-switch-idle', '300']), 0)
            run_cmd.assert_called_once_with('wii.test', 4299, 15, 70, argument=300)
            self.assertEqual(client.main(['--wii', 'wii.test', 'joycon-auth', 'peer-first']), 0)
            self.assertEqual(run_cmd.call_args.kwargs, {'argument': 1})
