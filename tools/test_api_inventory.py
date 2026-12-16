"""Check API inventory identity and evidence mapping."""
import unittest
import api_inventory


class InventoryTests(unittest.TestCase):
    def setUp(self):
        self.document = {
            'format_version': 61,
            'paths': {'1': {'crate_id': 0, 'path': ['hbc_rs', 'metadata', 'parse_app_xml'], 'kind': 'function'}},
            'index': {'1': {'id': 1, 'crate_id': 0, 'name': 'parse_app_xml',
                            'visibility': 'public', 'span': {'filename': 'src/metadata.rs', 'begin': [78, 1]},
                            'inner': {'function': {}}}},
        }
        self.ledger = [{'id': 'HBC-API-DATE-01', 'rust_ref': 'src/metadata.rs#pub fn parse_app_xml',
                        'coverage': 'partial', 'verification': 'dolphin_tested'}]

    def test_exact_source_counterpart_uses_owner_not_alias_or_leaf(self):
        owner = "ogc_home_overlay::speaker_action::Sound::from_hbck"
        actual = api_inventory._c_counterpart("ogc_home_overlay::Sound::from_hbck", set(), {},
                                              implementation=owner)
        self.assertEqual(actual, "reborn-sdk:hbc_agent/overlay.c#read_input")
        self.assertTrue(api_inventory._c_counterpart("ogc_home_overlay::Sound::from_hbck", set(), {},
            implementation="other::Sound::from_hbck").startswith("unresolved; review "))
        self.assertEqual(api_inventory._c_counterpart(owner, {"exact reviewed ledger ref"}, {},
            implementation=owner), "exact reviewed ledger ref")

    def test_exact_arena_counterpart_is_c_body_not_declaration(self):
        symbol = "ogc_system::get_arena2_hi"
        headers = {"sysgetarena2hi": {"libogc:gc/ogc/system.h#SYS_GetArena2Hi"}}
        self.assertEqual(api_inventory._c_counterpart(symbol, set(), headers, implementation=symbol),
                         "libogc:libogc/system.c#SYS_GetArena2Hi")
        self.assertEqual(api_inventory._c_counterpart(symbol, set(), headers),
                         "declaration: libogc:gc/ogc/system.h#SYS_GetArena2Hi")

    def test_exact_api_evidence_is_partial_and_unmapped_api_is_unverified(self):
        self.assertEqual(api_inventory.collect(self.document, self.ledger)[0]['status'], 'partial')
        self.assertEqual(api_inventory.collect(self.document, [])[0]['status'], 'unverified')

    def qualified_row(self):
        # collect consumes the rows after parity.load_rows validates each receipt.
        return dict(self.ledger[0], coverage="implemented", classification="matched", verification="",
                    review="source_reviewed", sdk_ref="-", evidence="current receipts",
                    evidence_revision="validated source", justification="",
                    **dict.fromkeys(api_inventory.parity.DIMENSIONS, "pass"))

    def test_verified_requires_every_current_dimension_of_every_exact_contract(self):
        row = self.qualified_row()
        self.assertEqual(api_inventory.collect(self.document, [row])[0]["status"], "verified")
        for dimension in api_inventory.parity.DIMENSIONS:
            for value in ("pending", "blocked", "fail", "not_applicable"):
                if dimension == "wii" and value == "not_applicable":
                    continue
                with self.subTest(dimension=dimension, value=value):
                    other = dict(row, id="HBC-API-DATE-02", **{dimension: value})
                    self.assertEqual(api_inventory.collect(self.document, [row, other])[0]["status"], "partial")
        for change in ({"review": "needs_followup"}, {"coverage": "partial"},
                       {"classification": "unresolved_difference"}, {"classification": "extension"},
                       {"evidence": ""}, {"evidence_revision": ""}):
            with self.subTest(change=change):
                self.assertEqual(api_inventory.collect(self.document, [row | change])[0]["status"], "partial")

    def test_physical_exclusion_must_name_the_exact_local_api_and_reason(self):
        prefix = "Wii not applicable to hbc_rs::metadata::parse_app_xml: "
        row = dict(self.qualified_row(), wii="not_applicable",
                   justification=prefix + "This API reads only a supplied string, not storage.")
        result = api_inventory.collect(self.document, [row])[0]
        self.assertEqual(result["status"], "verified")
        self.assertIn("not applicable", result["limitations"])
        self.assertNotIn("wii_tested", result["verification"])
        for reason in ("", "portable", prefix, prefix.replace("app_xml", "update_xml") + "No I/O."):
            with self.subTest(reason=reason), self.assertRaisesRegex(ValueError, "Wii applicability"):
                api_inventory.collect(self.document, [dict(row, justification=reason)])
        for change in ({"sdk_ref": "sdk:other.rs#test"}, {"review": "not_reviewed"}):
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, "Wii applicability"):
                api_inventory.collect(self.document, [row | change])

    def test_hardware_exclusion_cannot_spread_to_sdk_or_optional_apis(self):
        row = dict(self.qualified_row(), wii="not_applicable",
                   justification="Wii not applicable to hbc_rs::metadata::parse_app_xml: Pure text only.")
        api = api_inventory.public_functions(self.document)[0]
        for change in ({"origin": "sdk:other.rs:1"}, {"scope": "feature-gated"}):
            with self.subTest(change=change):
                _, _, errors = api_inventory.map_api_evidence([api | change], [row])
                self.assertTrue(any("Wii applicability" in error for error in errors))

    def test_target_build_alone_is_not_behavior_evidence(self):
        row = self.ledger[0]
        del row['verification']
        row.update(ppc_compile='pass', ppc_link='pass', host='pending', dolphin='pending')
        api = api_inventory.collect(self.document, self.ledger)[0]
        self.assertEqual(api['status'], 'unverified')
        self.assertEqual(api['verification'], 'target_checked')
        row['host'] = 'pass'
        self.assertEqual(api_inventory.collect(self.document, self.ledger)[0]['verification'], 'host_tested')
        row.update(host='pending', wii='pass')
        self.assertEqual(api_inventory.collect(self.document, self.ledger)[0]['verification'], 'wii_tested')
        row.update(wii='pending', c_rust_compare='pass')
        self.assertEqual(api_inventory.collect(self.document, self.ledger)[0]['verification'], 'compared')

    def test_summary_can_validate_serialized_public_api_inventory(self):
        apis = api_inventory.collect(self._module_doc(), [], external_docs={'ogc_home_overlay': self._ext_overlay_doc()})
        ledger = [{'id': 'HBC-API-OVERLAY-01',
                   'rust_ref': 'crates/services/ogc-home-overlay/src/menu.rs#OverlayControl::request'},
                  {'id': 'HBC-API-STALE-01', 'rust_ref': 'src/theme.rs#pub fn stale'}]
        mapped, _, errors = api_inventory.map_api_evidence(apis, ledger)
        self.assertEqual(mapped, {'hbc_rs::home::OverlayControl::request': [ledger[0]]})
        self.assertEqual(next(row for row in apis if row['api'].endswith('load_from_nand'))['def_source'],
                         'src/theme_sub.rs')
        self.assertEqual(len(errors), 1)
        self.assertIn('HBC-API-STALE-01', errors[0])

    def test_forwarded_method_preserves_public_owner(self):
        candidates = {("src/menu.rs", "request"): [
            {"api": "hbc_rs::menu::OpenSignal::request"},
            {"api": "hbc_rs::menu::OverlayControl::request"},
        ]}
        ref = "src/menu.rs#pub use sdk::menu::*; => sdk:menu.rs#OpenSignal::request"
        result = api_inventory.resolve_api_reference(ref, candidates, "HBC-API-SIGNAL")
        self.assertEqual(result, candidates[("src/menu.rs", "request")][0])

    def test_explicit_rust_extension_is_not_counted_as_unverified(self):
        extension = {
            'id': 'HBC-API-EXT-DATE-01',
            'c_ref': 'scope:Rust-only extension with no C counterpart; '
                     'api_prefix=hbc_rs::metadata::',
        }
        result = api_inventory.collect(self.document, [extension])[0]
        self.assertEqual(result['status'], 'extension')
        self.assertEqual(result['evidence'], 'HBC-API-EXT-DATE-01')
        self.assertEqual(result['verification'], 'not_applicable')
        self.assertIn('no C counterpart', result['limitations'])

    def test_stale_extension_prefix_is_rejected(self):
        extension = {
            'id': 'HBC-EXT-API-MISSING-01',
            'c_ref': 'scope:Rust-only extension; api_prefix=hbc_rs::missing::',
        }
        with self.assertRaises(ValueError):
            api_inventory.collect(self.document, [extension])

    def test_remote_input_contract_can_declare_its_public_extension_apis(self):
        extension = {
            'id': 'HBC-REMOTE-INPUT-01',
            'c_ref': 'scope:Rust-only remote input; api_prefix=hbc_rs::metadata::',
        }
        result = api_inventory.collect(self.document, [extension])[0]
        self.assertEqual(result['status'], 'extension')
        self.assertEqual(result['evidence'], 'HBC-REMOTE-INPUT-01')

    def test_status_report_shows_extension_count_separately(self):
        report = api_inventory.render_status([{'status': 'extension'}])
        self.assertIn('extension: **1**', report)

    def test_public_const_function_references_resolve(self):
        self.ledger[0]['rust_ref'] = 'src/metadata.rs#pub const fn parse_app_xml'
        self.assertEqual(api_inventory.collect(self.document, self.ledger)[0]['status'], 'partial')

    def test_qualified_method_reference_disambiguates_same_named_apis(self):
        apis = [
            {'api': 'hbc_rs::home_overlay::OpenSignal::request', 'source': 'src/home_overlay.rs',
             'name': 'request'},
            {'api': 'hbc_rs::home_overlay::OverlayControl::request', 'source': 'src/home_overlay.rs',
             'name': 'request'},
        ]
        by_source_name = {('src/home_overlay.rs', 'request'): apis}
        resolved = api_inventory.resolve_api_reference(
            'src/home_overlay.rs#OpenSignal::request', by_source_name, 'HBC-API-REQUEST-01'
        )
        self.assertEqual(resolved['api'], 'hbc_rs::home_overlay::OpenSignal::request')
        with self.assertRaises(ValueError):
            api_inventory.resolve_api_reference(
                'src/home_overlay.rs#pub fn request', by_source_name, 'HBC-API-REQUEST-02'
            )

    def test_qualified_module_function_reference_disambiguates_same_named_apis(self):
        apis = [
            {'api': 'hbc_rs::platform::theme::load', 'source': 'src/platform/theme.rs',
             'name': 'load'},
            {'api': 'hbc_rs::platform::theme::ThemeTextures::load',
             'source': 'src/platform/theme.rs', 'name': 'load'},
        ]
        by_source_name = {('src/platform/theme.rs', 'load'): apis}
        resolved = api_inventory.resolve_api_reference(
            'src/platform/theme.rs#platform::theme::load', by_source_name,
            'HBC-API-THEME-STORAGE-LOAD-01'
        )
        self.assertEqual(resolved['api'], 'hbc_rs::platform::theme::load')

    def test_unknown_rustdoc_format_and_missing_api_are_rejected(self):
        self.document['format_version'] = 999
        with self.assertRaises(ValueError):
            api_inventory.collect(self.document, self.ledger)

    def test_public_inherent_and_trait_methods_get_owner_paths(self):
        self.document['paths']['2'] = {
            'crate_id': 0, 'path': ['hbc_rs', 'Metadata'], 'kind': 'struct'
        }
        self.document['paths']['3'] = {
            'crate_id': 0, 'path': ['hbc_rs', 'MetadataReader'], 'kind': 'trait'
        }
        self.document['index']['2'] = {
            'id': 2, 'crate_id': 0, 'name': 'Metadata', 'visibility': 'public',
            'inner': {'struct': {}}
        }
        self.document['index']['3'] = {
            'id': 3, 'crate_id': 0, 'name': 'MetadataReader', 'visibility': 'public',
            'inner': {'trait': {'items': [4]}}
        }
        self.document['index']['4'] = {
            'id': 4, 'crate_id': 0, 'name': 'read', 'visibility': 'default',
            'span': {'filename': 'src/metadata.rs', 'begin': [12, 1]},
            'inner': {'function': {}}
        }
        self.document['index']['5'] = {
            'id': 5, 'crate_id': 0, 'visibility': 'default',
            'inner': {'impl': {'for': {'resolved_path': {'id': 2}}, 'items': [6]}}
        }
        self.document['index']['6'] = {
            'id': 6, 'crate_id': 0, 'name': 'new', 'visibility': 'public',
            'span': {'filename': 'src/metadata.rs', 'begin': [20, 1]},
            'inner': {'function': {}}
        }

        apis = api_inventory.public_functions(self.document)
        paths = {api['api'] for api in apis}
        self.assertIn('hbc_rs::MetadataReader::read', paths)
        self.assertIn('hbc_rs::Metadata::new', paths)
        self.document['format_version'] = 61
        self.ledger[0]['rust_ref'] = 'src/metadata.rs#pub fn missing'
        with self.assertRaises(ValueError):
            api_inventory.collect(self.document, self.ledger)

    def _module_doc(self):
        return {
            'format_version': 61,
            'root': 0,
            'paths': {},
            'external_crates': {'1': {'name': 'ogc_home_overlay'}},
            'index': {
                '0': {'id': 0, 'crate_id': 0, 'name': 'hbc_rs', 'visibility': 'public',
                      'inner': {'module': {'items': [10, 20, 30, 40]}}},
                '10': {'id': 10, 'crate_id': 0, 'name': 'theme', 'visibility': 'public',
                       'inner': {'module': {'items': [11, 12]}}},
                '11': {'id': 11, 'crate_id': 0, 'name': 'hidden_sub', 'visibility': 'default',
                       'inner': {'module': {'items': [13]}}},
                '12': {'id': 12, 'crate_id': 0, 'name': 'load_from_nand', 'visibility': 'public',
                       'span': {'filename': 'src/theme.rs', 'begin': [5, 1]},
                       'inner': {'use': {'source': 'theme::hidden_sub::load', 'name': 'load_from_nand', 'id': 13, 'is_glob': False}}},
                '13': {'id': 13, 'crate_id': 0, 'name': 'load', 'visibility': 'public',
                       'span': {'filename': 'src/theme_sub.rs', 'begin': [12, 1]},
                       'inner': {'function': {'header': {'is_const': True, 'is_unsafe': True},
                                              'generics': {'params': [{'name': 'T'}]}}}},
                '20': {'id': 20, 'crate_id': 0, 'name': 'home', 'visibility': 'public',
                       'inner': {'module': {'items': [21]}}},
                '21': {'id': 21, 'crate_id': 0, 'name': '', 'visibility': 'public',
                       'span': {'filename': 'src/home_overlay.rs', 'begin': [3, 1]},
                       'inner': {'use': {'source': 'ogc_home_overlay::menu', 'name': '', 'id': 99, 'is_glob': True}}},
                '30': {'id': 30, 'crate_id': 0, 'name': 'video', 'visibility': 'public',
                       'inner': {'module': {'items': [31]}}},
                '31': {'id': 31, 'crate_id': 0, 'name': 'wait_for_scanout', 'visibility': 'public',
                       'span': {'filename': 'src/platform/video.rs', 'begin': [40, 1]},
                       'inner': {'function': {}}},
                '40': {'id': 40, 'crate_id': 0, 'name': 'video_probe', 'visibility': 'public',
                       'inner': {'module': {'items': [41]}}},
                '41': {'id': 41, 'crate_id': 0, 'name': 'run', 'visibility': 'public',
                       'span': {'filename': 'src/platform/video_probe.rs', 'begin': [10, 1]},
                       'inner': {'function': {}}},
            },
        }

    def _ext_overlay_doc(self):
        return {
            'format_version': 61,
            'root': 0,
            'paths': {},
            'index': {
                '0': {'id': 0, 'crate_id': 0, 'name': 'ogc_home_overlay', 'visibility': 'public',
                      'inner': {'module': {'items': [1]}}},
                '1': {'id': 1, 'crate_id': 0, 'name': 'menu', 'visibility': 'public',
                      'inner': {'module': {'items': [2, 3, 4, 5]}}},
                '2': {'id': 2, 'crate_id': 0, 'name': 'OpenSignal', 'visibility': 'public',
                      'inner': {'struct': {}}},
                '3': {'id': 3, 'crate_id': 0, 'name': 'OverlayControl', 'visibility': 'public',
                      'inner': {'struct': {}}},
                '4': {'id': 4, 'crate_id': 0, 'visibility': 'default',
                      'inner': {'impl': {'for': {'resolved_path': {'id': 2}}, 'items': [6]}}},
                '5': {'id': 5, 'crate_id': 0, 'visibility': 'default',
                      'inner': {'impl': {'for': {'resolved_path': {'id': 3}}, 'items': [7]}}},
                '6': {'id': 6, 'crate_id': 0, 'name': 'request', 'visibility': 'public',
                      'span': {'filename': '../libogc-rs/crates/services/ogc-home-overlay/src/menu.rs', 'begin': [18, 1]},
                      'inner': {'function': {}}},
                '7': {'id': 7, 'crate_id': 0, 'name': 'request', 'visibility': 'public',
                      'span': {'filename': '../libogc-rs/crates/services/ogc-home-overlay/src/menu.rs', 'begin': [42, 1]},
                      'inner': {'function': {}}},
            },
        }

    def test_walk_handles_external_reexports_aliases_generics_segments_and_features(self):
        doc = self._module_doc()
        fdoc = self._module_doc()
        fdoc['index']['0']['inner']['module']['items'].append(50)
        fdoc['index']['50'] = {
            'id': 50, 'crate_id': 0, 'name': 'diag_only', 'visibility': 'public',
            'span': {'filename': 'src/acceptance.rs', 'begin': [9, 1]},
            'inner': {'function': {}},
        }
        ledger = [
            {'id': 'HBC-API-OPEN-SIGNAL-01', 'rust_ref': 'src/home_overlay.rs#OpenSignal::request',
             'coverage': 'partial', 'host': 'pass'},
            {'id': 'HBC-API-EXT-VIDEO-01', 'c_ref': 'scope:video ext; api_prefix=hbc_rs::video::'},
        ]
        rows = api_inventory.collect(
            doc, ledger, external_docs={'ogc_home_overlay': self._ext_overlay_doc()}, feature_document=fdoc
        )
        by_api = {r['api']: r for r in rows}
        # Local alias re-exported under new public name; private module path not leaked
        self.assertIn('hbc_rs::theme::load_from_nand', by_api)
        self.assertNotIn('hbc_rs::theme::hidden_sub::load', by_api)
        self.assertIn('pub const unsafe fn load_from_nand<T>', by_api['hbc_rs::theme::load_from_nand']['signature'])
        # External SDK re-exports preserve both colliding methods and SDK origin
        self.assertEqual(by_api['hbc_rs::home::OpenSignal::request']['status'], 'partial')
        self.assertEqual(by_api['hbc_rs::home::OverlayControl::request']['status'], 'unverified')
        self.assertTrue(by_api['hbc_rs::home::OpenSignal::request']['origin'].startswith('sdk:crates/services/ogc-home-overlay/'))
        # Segment boundary api_prefix prevents hbc_rs::video:: from tagging hbc_rs::video_probe::run
        self.assertEqual(by_api['hbc_rs::video::wait_for_scanout']['status'], 'extension')
        self.assertEqual(by_api['hbc_rs::video_probe::run']['status'], 'unverified')
        # Feature-gated separation
        self.assertEqual(by_api['hbc_rs::diag_only']['scope'], 'feature-gated')
        self.assertEqual(by_api['hbc_rs::video::wait_for_scanout']['scope'], 'default')

    def test_collect_accumulates_multiple_stale_api_errors_in_one_run(self):
        doc = self._module_doc()
        ledger = [
            {'id': 'HBC-API-STALE-1', 'rust_ref': 'src/platform/video.rs#VideoSystem::wait_vsync', 'coverage': 'partial'},
            {'id': 'HBC-API-EXT-MISSING', 'c_ref': 'scope:missing; api_prefix=hbc_rs::nope::'},
        ]
        with self.assertRaises(ValueError) as ctx:
            api_inventory.collect(doc, ledger, external_docs={'ogc_home_overlay': self._ext_overlay_doc()})
        msg = str(ctx.exception)
        self.assertIn('HBC-API-STALE-1', msg)
        self.assertIn('HBC-API-EXT-MISSING', msg)

    def test_mir_matches_methods_aliases_trait_calls_and_callbacks_not_type_mentions(self):
        direct = [
            "ogc_net::Socket::<'_>::poll::<core::option::Option<u8>>",
            "ogc_net::accept",
            "<Local as ogc_net::Callback>::done",
            "<ogc_net::Socket as core::ops::BitOr>::bitor",
            "core::option::Option::<ogc_net::Socket>::unwrap",
            "<ogc_net::Socket as LocalTrait>::read",
        ]
        lines = ["fn serve(_1: u8) -> () {\n"]
        for i, value in enumerate(direct):
            lines += [f"  // + span: src/main.rs:{8+i}:7: {8+i}:24\n",
                      f"  // + const_: Const {{ ty: fn() {{{value}}}, val: Value({value}) }}\n"]
        refs = list(api_inventory.sdk_mir_references(lines, {"ogc_net"}))
        self.assertEqual(refs, [
            ("ogc_net::Socket::poll", "serve", "src/main.rs:8"),
            ("ogc_net::accept", "serve", "src/main.rs:9"),
            ("ogc_net::Callback::done", "serve", "src/main.rs:10"),
            ("ogc_net::<Socket as BitOr>::bitor", "serve", "src/main.rs:11"),
        ])

    def test_mir_resolves_frozen_reborn_menu_reexports_not_same_named_locals(self):
        updates = (
            "hbc_rs::wireless_settings::Menu::update_with_sideways::<"
            "core::iter::FilterMap<core::iter::Copied<core::slice::Iter<'_, hbc_rs::app::Input>>, "
            "fn(hbc_rs::app::Input) -> core::option::Option<ogc_home_overlay::Key> "
            "{hbc_rs::home_overlay_app::key_from_input}>>"
        )
        cases = [
            ("hbc_rs::wireless_settings::Menu::rows_with_sideways", 4004),
            (updates, 4010),
            ("hbc_rs::other::Menu::rows_with_sideways", 4011),
            ("hbc_rs::wireless_settings::Menu::other::<" + updates + ">", 4012),
            ("hbc_rs::wireless_settings::Menu::rows_with_sideways_helper", 4013),
        ]
        lines = ["fn run_home_overlay::{closure#4}() -> () {"]
        for operand, line in cases:
            lines.extend([
                f" // + span: src/main.rs:{line}:7: {line}:24",
                f" // + const_: Const {{ ty: fn() {{{operand}}}, val: Value({operand}) }}",
            ])
        overlay = "ogc_home_overlay::wireless_settings::Menu::"
        rustdoc = []
        owners = {}
        for name, line in [("rows_with_sideways", 142), ("update_with_sideways", 174)]:
            origin = f"sdk:crates/services/ogc-home-overlay/src/wireless_settings.rs:{line}"
            rustdoc.append({"api": "hbc_rs::wireless_settings::Menu::" + name,
                            "origin": origin, "source": "src/lib.rs", "line": "8"})
            owners[origin, name] = ("ogc-home-overlay", overlay + name, origin)
        aliases = api_inventory._sdk_reexport_owners(rustdoc, owners)
        calls = {
            symbol: {("default", caller, location)}
            for symbol, caller, location in api_inventory.sdk_mir_references(
                lines, {"ogc_home_overlay"}, frozenset(aliases)
            )
        }
        rows = api_inventory._sdk_rows(calls, ({}, owners, {}), rustdoc, [], {}, {}, {}, {},
                                       export_owners=aliases)
        self.assertEqual({row["implementation_symbol"]: row["hbc_callers"] for row in rows}, {
            overlay + "rows_with_sideways": "src/main.rs:4004#run_home_overlay::{closure#4}",
            overlay + "update_with_sideways": "src/main.rs:4010#run_home_overlay::{closure#4}",
        })
        for row in rows:
            self.assertEqual(row["status"], "referenced")
            self.assertEqual(row["host_evidence"], "none")
            self.assertEqual(row["dolphin_evidence"], "none")

    def test_mir_reexport_owners_require_exact_rustdoc_definition(self):
        alias = "hbc_rs::wireless_settings::Menu::rows"
        one = "sdk:crates/one/src/menu.rs:18"
        two = "sdk:crates/two/src/menu.rs:18"
        owner = ("one", "one::Menu::rows", one)
        same_name = ("two", "two::Menu::rows", two)
        owners = {(one, "rows"): owner, (two, "rows"): same_name}
        local = {"api": "hbc_rs::other::Menu::rows", "origin": "local"}
        export = {"api": alias, "origin": one}
        self.assertEqual(api_inventory._sdk_reexport_owners([export, local], owners), {alias: owner})
        with self.assertRaisesRegex(ValueError, "no SDK definition"):
            api_inventory._sdk_reexport_owners([export], {(two, "rows"): same_name})
        with self.assertRaisesRegex(ValueError, "ambiguous SDK re-export"):
            api_inventory._sdk_reexport_owners([export, dict(export, origin=two)], owners)
        with self.assertRaisesRegex(ValueError, "ambiguous SDK re-export"):
            api_inventory._sdk_reexport_owners([export, dict(export, origin="local")], owners)

    def test_mir_requires_local_source_span(self):
        with self.assertRaisesRegex(ValueError, "missing HBC call site"):
            list(api_inventory.sdk_mir_references(
                ["fn boot() {", "// + const_: Const { ty: fn(), val: Value(ogc_a::init) }"], {"ogc_a"}
            ))

    def test_sdk_facades_resolve_the_owner_and_reject_ambiguous_globs(self):
        target = ("ogc-io-sys", "ogc_io_sys::_open", "sdk:crates/io/src/lib.rs:20")
        public = {"ogc_io_sys::_open": target}
        forwards = {("ogc_io", "_open"): {("open", "ogc_io_sys::_open")}}
        self.assertEqual(api_inventory._resolve_sdk_api("ogc_io::_open", public, forwards),
                         ("ogc_io::open", target))
        public["other::_open"] = ("other", "other::_open", "sdk:crates/other/src/lib.rs:5")
        with self.assertRaisesRegex(ValueError, "unresolved SDK API"):
            api_inventory._resolve_sdk_api("ogc_io::_open", public, {
                ("ogc_io", "*"): {("*", "ogc_io_sys"), ("*", "other")}})

    def test_inventory_folds_exports_without_borrowing_stale_probe_or_compilation(self):
        location = "sdk:crates/services/ogc-home-overlay/src/menu.rs:18"
        owner = ("ogc-home-overlay", "ogc_home_overlay::OpenSignal::request", location)
        calls = {owner[1]: {("default", "main", "src/main.rs:13"),
                           ("acceptance", "acceptance::verify", "src/acceptance.rs:26")}}
        exports = [{"api": "hbc_rs::home::OpenSignal::request", "source": "src/home.rs",
                    "line": "8", "origin": location}]
        ledger = [{"id": "HBC-API-REQUEST-01", "rust_ref": "src/home.rs#OpenSignal::request",
                   "ppc_compile": "pass", "host": "pending", "dolphin": "pending",
                   "evidence": "historical:old-result.json#test"}]
        definitions = ({owner[1]: owner}, {(location, "request"): owner}, {})
        stale = {(owner[0], location[:-2]+"21", "request"): {
            "verification_evidence": "host-test:src/other.rs::test_case calls request"}}
        rows = api_inventory._sdk_rows(calls, definitions, exports, ledger, stale, {}, {},
                                       {"acceptance::verify": "overlay-open"},
                                       export_owners={exports[0]["api"]: owner})
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["status"], "referenced")
        self.assertEqual(rows[0]["host_tests"], "none")
        self.assertIn("SDK line differs", rows[0]["remaining_gap"])
        self.assertEqual(rows[0]["dolphin_probes"], "hbc:src/acceptance.rs:26#overlay-open")
        self.assertEqual(rows[0]["dolphin_evidence"], "none")
        self.assertEqual(rows[0]["host_evidence"], "none")
        self.assertIn("src/home.rs:8", rows[0]["hbc_exports"])

    def test_powerpc_timebase_requires_wii_despite_pure_sdk_label(self):
        source = "sdk:crates/core/ogc-core/src/lib.rs:"
        clock = "ogc_core::powerpc::read_timebase"
        mapping = "ogc_core::mem_k0_to_k1"
        owners = {
            clock: ("ogc-core", clock, source + "1004"),
            mapping: ("ogc-core", mapping, source + "100"),
        }
        calls = {name: {("default", "ticks", "src/diag.rs:2")} for name in owners}
        inventory = {
            (pkg, where, name.split("::")[-1]): {
                "declared_classification": "pure", "implementation_class": "pure",
            } for pkg, name, where in owners.values()
        }
        for current in (inventory, {}):
            rows = api_inventory._sdk_rows(calls, (owners, {}, {}), [], [], current,
                                           {}, {}, {}, export_owners={})
            result = {row["implementation_symbol"]: row for row in rows}
            self.assertEqual(result[clock]["hardware_required"], "yes")
            self.assertIn("Physical Wii pending", result[clock]["remaining_gap"])
            self.assertEqual(result[clock]["host_evidence"], "none")
            self.assertEqual(result[clock]["dolphin_evidence"], "none")
            self.assertEqual(result[mapping]["hardware_required"], "no" if current else "review")
            if current:
                self.assertEqual(result[clock]["sdk_class"], "pure")

    def test_hardware_case_needs_a_matching_dolphin_runner(self):
        record = {"verification_evidence": "hardware-probe:probes/ipc.rs::open_file calls open",
                  "probe_coverage": "ipc"}
        runners = {"ipc": {"dolphin_runner": "ipc", "source": "probes/other.rs"}}
        host, dolphin, hardware = api_inventory._sdk_cases(record, runners)
        self.assertFalse(host | dolphin)
        self.assertEqual(hardware, {"sdk:probes/ipc.rs::open_file"})
        runners["ipc"]["source"] = "probes/ipc.rs"
        self.assertEqual(api_inventory._sdk_cases(record, runners)[1], {"sdk:ipc#probes/ipc.rs::open_file"})

    def test_sdk_module_cycle_terminates_and_preserves_aliases(self):
        doc = self._ext_overlay_doc()
        doc['index']['1']['inner']['module']['items'].append(20)
        doc['index']['20'] = {
            'id': 20, 'crate_id': 0, 'name': None, 'visibility': 'public',
            'inner': {'use': {'source': 'crate', 'name': 'again', 'id': 0, 'is_glob': False}},
        }
        functions = api_inventory.public_functions(doc, sdk_root=True)
        self.assertEqual(len(functions), 2)


if __name__ == '__main__':
    unittest.main()
