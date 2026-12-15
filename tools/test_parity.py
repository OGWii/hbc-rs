"""Check explicit reference roots in the existing parity ledger validator."""
import io
from pathlib import Path
import tempfile
import json
import unittest
from unittest.mock import patch

import parity


class ReferenceTests(unittest.TestCase):
    def test_sdk_is_the_cargo_sibling(self):
        self.assertEqual(parity.SDK_SOURCE, parity.ROOT.parent / "libogc-rs")

    def test_nested_checkout_uses_workspace_c_sources(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary)
            sources = workspace / "C-sources"
            sources.mkdir()
            checkout = workspace / "tmp" / "build" / "hbc-rs"
            self.assertEqual(parity.find_c_sources(checkout), sources)

    def test_forwarded_reference_requires_both_sources(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            sdk = root / "sdk"
            sdk.mkdir()
            export = root / "render.rs"
            owner = sdk / "canvas.rs"
            export.write_text("pub use canvas::Rect;")
            owner.write_text("pub struct Rect;")
            ref = "render.rs#pub use canvas::Rect; => sdk:canvas.rs#pub struct Rect"
            with patch.multiple(parity, ROOT=root, SDK_SOURCE=sdk):
                parity.validate_ref(ref, root, root / "ledger", 1)
                for path in (owner, export):
                    original = path.read_text()
                    path.write_text("")
                    with self.assertRaisesRegex(ValueError, "symbol"):
                        parity.validate_ref(ref, root, root / "ledger", 1)
                    path.write_text(original)
                with self.assertRaisesRegex(ValueError, "invalid source reference"):
                    parity.validate_ref(ref.replace("canvas.rs", "../render.rs"),
                                        root, root / "ledger", 1)

    def test_reborn_revision_must_match_pin(self):
        with patch.object(parity, 'reborn_revision', return_value='a' * 40):
            parity.validate_reborn_revision('a' * 40)
            with self.assertRaisesRegex(ValueError, 'revision'):
                parity.validate_reborn_revision('b' * 40)

    def test_report_shows_pinned_revision(self):
        self.assertIn(parity.REBORN_REVISION, parity.render([]))

    def test_status_report_counts_dolphin_and_wii_pending_separately(self):
        row = {'id': 'DATE', 'area': 'date', 'c_ref': 'source#symbol',
               'rust_ref': 'source#symbol', 'coverage': 'partial',
               'review': 'needs_followup', 'verification': 'dolphin_tested',
               'next_step': 'Verify on Wii'}
        awaiting_hardware = dict(row, id='OTHER', verification='hardware_pending')
        excluded = dict(row, id='EXCLUDED', coverage='out_of_scope', review='excluded',
                        verification='not_applicable')
        output = parity.render([row, awaiting_hardware, excluded])
        self.assertIn('Dolphin tested: **1**', output)
        self.assertIn('Explicit hardware-pending state: **1**', output)
        self.assertIn('**1 excluded**', output)
        self.assertIn('Explicit hardware-pending state: **0**', parity.render([row]))

    def test_dolphin_evidence_requires_successful_nonempty_cases(self):
        with tempfile.TemporaryDirectory() as temporary:
            report = Path(temporary) / 'result.json'
            for payload in ({'success': True, 'cases': []},
                            {'success': True, 'cases': [{'case': 'date', 'success': False, 'result': 0}]},
                            {'success': False, 'cases': [{'case': 'date', 'success': True, 'result': 0}]},
                            {'success': True, 'cases': [{'case': 'other', 'success': True, 'result': 0}]},
                            {'success': True, 'cases': [{'case': 'date', 'success': True, 'result': False}]},
                            {'success': True, 'cases': [{'case': 'date', 'success': True, 'result': 1}]}):
                report.write_text(json.dumps(payload))
                with self.assertRaises(ValueError):
                    parity.validate_dolphin_evidence(report, 'date')
            report.write_text(json.dumps({'success': True, 'cases': [{'case': 'date', 'success': True, 'result': 0}]}))
            parity.validate_dolphin_evidence(report, 'date')

    def test_reborn_references_use_reborn_and_cannot_escape_its_root(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            original = root / 'original'
            reborn = root / 'reborn'
            original.mkdir()
            reborn.mkdir()
            (original / 'loader.c').write_text('original_loader')
            (reborn / 'loader.c').write_text('reborn_loader')
            with patch.multiple(parity, C_SOURCE=original, C_REBORN_SOURCE=reborn):
                parity.validate_ref('reborn:loader.c#reborn_loader', original, root / 'ledger', 1)
                parity.validate_ref('loader.c#original_loader', original, root / 'ledger', 1)
                for reference in ('reborn:loader.c#original_loader', 'reborn:../original/loader.c#original_loader'):
                    with self.assertRaises(ValueError):
                        parity.validate_ref(reference, original, root / 'ledger', 1)

    def test_reborn_sdk_references_use_sdk_root_and_cannot_escape_it(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            original = root / 'channelapp'
            sdk = root / 'sdk'
            original.mkdir()
            sdk.mkdir()
            (sdk / 'agent.c').write_text('hbc_agent_home_pending')
            with patch.multiple(parity, C_SOURCE=original, C_REBORN_SDK_SOURCE=sdk):
                parity.validate_ref('reborn-sdk:agent.c#hbc_agent_home_pending', original,
                                    root / 'ledger', 1)
                with self.assertRaises(ValueError):
                    parity.validate_ref('reborn-sdk:../channelapp/agent.c#hbc_agent_home_pending',
                                        original, root / 'ledger', 1)

    def test_rust_module_function_reference_is_qualified_by_its_source_path(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root / 'src' / 'platform' / 'theme.rs'
            source.parent.mkdir(parents=True)
            source.write_text('pub fn load() {}\nimpl ThemeTextures { pub fn load() {} }\n')
            with patch.object(parity, 'ROOT', root):
                parity.validate_ref('src/platform/theme.rs#platform::theme::load',
                                    root, root / 'ledger', 1)
                with self.assertRaises(ValueError):
                    parity.validate_ref('src/platform/theme.rs#other::theme::load',
                                        root, root / 'ledger', 1)


class LedgerReaderTests(unittest.TestCase):
    def test_rejects_unquoted_commas_in_last_field(self):
        source = io.StringIO(
            "id,area,c_ref,rust_ref,coverage,review,verification,evidence,next_step\n"
            "X,area,scope:c,src/lib.rs#item,partial,source_reviewed,not_run,,one, two\n"
        )

        with self.assertRaisesRegex(ValueError, "extra columns"):
            parity.read_rows(source)

    def test_preserves_commas_in_quoted_last_field(self):
        source = io.StringIO(
            "id,area,c_ref,rust_ref,coverage,review,verification,evidence,next_step\n"
            'X,area,scope:c,src/lib.rs#item,partial,source_reviewed,not_run,,"one, two"\n'
        )

        rows = parity.read_rows(source)
        self.assertEqual(rows[0]["next_step"], "one, two")


if __name__ == '__main__':
    unittest.main()
