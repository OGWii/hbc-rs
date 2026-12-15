#!/usr/bin/env python3
"""Make two independent browser fixtures. Do not start Dolphin or touch a NAND.

  python3 -B tools/reborn_sd_fixtures.py populated-sd NEW_DIRECTORY
  python3 -B tools/reborn_sd_fixtures.py populated-sd NEW_DIRECTORY --verify

Each output has c/Load/WiiSDSync/apps, rust/Load/WiiSDSync/apps and a manifest.
Use a new profile for each run. The synthetic DOL is for display only; do
not select Load. Only the empty and populated cases have a paired capture
contract. Record the actual logical actions and screens in order. Pass that
record and the corresponding unmodified fixture root to bind_run. Never pass
the expected trace as an observation. A hash covers the exact logical SD tree,
not a FAT image, guest read, emulator, or proof of execution.
"""
import argparse
import hashlib
import json
from pathlib import Path

from probe_app_launch_dolphin import icon_fixture
from test_hbc_ui_dolphin import APP_FIXTURES, DATE_ORDER, NAME_ORDER, make_nonlaunching_dol


SCHEMA = 'reborn-browser-sd-v1'
SCENARIOS = ('empty-sd', 'populated-sd', 'valid-app', 'missing-icon', 'invalid-icon',
             'missing-metadata', 'invalid-metadata', 'sorting', 'large-catalog')
DECLARATION = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
BROKEN_XML = (DECLARATION + '<app><name>Unclosed broken xml').encode()
MAX_ENTRIES = 1024  # Reborn channel/channelapp/config.h and src/catalog.rs.
SYNC = Path('Load/WiiSDSync')
POPULATED_SELECTION = {'directory': 'NoIconOld', 'name': 'No Icon Old'}
TRACES = {
    'empty-sd': ['browser:empty'],
    'populated-sd': ['browser:NoIconOld', 'press:A', 'app_details:NoIconOld', 'press:B',
                     'browser:NoIconOld', 'press:HOME', 'home:strip'],
}


def _metadata(title, date, rank, description):
    # Keep the declaration for Reborn's Mini-XML document root. All inputs are literals.
    return (DECLARATION + f'<app version="1"><name>{title}</name><coder>ParityTest</coder>'
            f'<version>1.2</version><release_date>{date}</release_date>'
            f'<sort_id>{rank}</sort_id><short_description>{description}</short_description>'
            '<long_description>Matched C &amp; Rust SD browser fixture.</long_description></app>\n').encode()


def apps_for(scenario):
    """Return directory -> files. Missing inputs stay distinct from malformed files."""
    if scenario not in SCENARIOS:
        raise ValueError(f'Unknown scenario: {scenario}')
    if scenario == 'empty-sd':
        return {}
    boot = make_nonlaunching_dol()
    if scenario == 'large-catalog':
        return {f'App{i:04}': {'boot.dol': boot, 'meta.xml': (
            DECLARATION + f'<app version="1"><name>App {i:04}</name></app>\n').encode()}
            for i in range(MAX_ENTRIES)}
    if scenario == 'sorting':
        return {directory: {'boot.dol': boot,
                            'meta.xml': _metadata(title, date, -10 if directory == 'birch' else -30, title)}
                for directory, title, date in APP_FIXTURES}
    valid = {'boot.dol': boot, 'icon.png': icon_fixture(),
             'meta.xml': _metadata('Valid New', '20250201120000', -30, 'Valid app with icon')}
    if scenario == 'populated-sd':
        return {
            'ValidNew': valid,
            'NoIconOld': {'boot.dol': boot,
                          'meta.xml': _metadata(POPULATED_SELECTION['name'], '20240115000000',
                                                -10, 'App without icon.png')},
            'BrokenMeta': {'boot.dol': boot, 'meta.xml': BROKEN_XML},
        }
    if scenario == 'missing-icon':
        del valid['icon.png']
    elif scenario == 'invalid-icon':
        valid['icon.png'] = b'Invalid PNG\n'
    elif scenario == 'missing-metadata':
        del valid['meta.xml']
    elif scenario == 'invalid-metadata':
        valid['meta.xml'] = BROKEN_XML
    return {'ValidNew': valid}


def _digest(value):
    canonical = json.dumps(value, sort_keys=True, separators=(',', ':')).encode()
    return hashlib.sha256(canonical).hexdigest()


def describe(scenario):
    apps = apps_for(scenario)
    files = {f'apps/{folder}/{name}': {'size': len(data), 'sha256': hashlib.sha256(data).hexdigest()}
             for folder, items in apps.items() for name, data in items.items()}
    result = dict(fixture_schema=SCHEMA, scenario=scenario, apps=len(apps), files=files,
                  fixture_sha256=_digest({'root': 'apps/', 'files': files}))
    # See Reborn appentry.c: APP_FILTER_DATEONLY excludes apps without metadata.
    if scenario == 'populated-sd':
        result.update(expected_selection=POPULATED_SELECTION.copy(),
                      name_order=['NoIconOld', 'ValidNew', 'BrokenMeta'],
                      date_order=['ValidNew', 'NoIconOld'],
                      custom_order=['ValidNew', 'NoIconOld', 'BrokenMeta'])
    elif scenario == 'sorting':
        result.update(name_order=[name.lower() for name in NAME_ORDER],
                      date_order=[name.lower() for name in DATE_ORDER],
                      custom_order=['amber', 'cedar', 'birch'])
    if scenario in TRACES:
        result['expected_trace'] = TRACES[scenario].copy()
    return result


def verify_fixture(profile, scenario):
    """Compare exact directory entries and actual bytes, not just the manifest."""
    sd = profile / SYNC
    for path in (profile, profile / 'Load', sd, sd / 'apps'):
        if path.is_symlink() or not path.is_dir():
            raise ValueError(f'Missing or linked input directory: {path.name}')
    apps = apps_for(scenario)

    def check_names(folder, names):
        if folder.is_symlink() or not folder.is_dir() or {p.name for p in folder.iterdir()} != set(names):
            raise ValueError(f'Unexpected entries in {folder.name}')

    check_names(sd, ['apps'])
    check_names(sd / 'apps', apps)
    for directory, files in apps.items():
        folder = sd / 'apps' / directory
        check_names(folder, files)
        for name, data in files.items():
            path = folder / name
            if (path.is_symlink() or not path.is_file() or path.stat().st_nlink != 1
                    or path.stat().st_size != len(data) or path.read_bytes() != data):
                raise ValueError(f'Invalid fixture file: {directory}/{name}')
    return describe(scenario)


def verify_pair(root, scenario):
    manifest = root / 'manifest.json'
    if root.is_symlink() or manifest.is_symlink() or not manifest.is_file():
        raise ValueError('No independent fixture manifest')
    expected = describe(scenario)
    if _digest(json.loads(manifest.read_bytes())) != _digest(expected):
        raise ValueError('The SD manifest differs from its recipe')
    for kind in ('c', 'rust'):
        verify_fixture(root / kind, scenario)
    return expected


def create_pair(root, scenario):
    apps = apps_for(scenario)
    root.mkdir(mode=0o700, exist_ok=False)
    for kind in ('c', 'rust'):
        base = root / kind / SYNC / 'apps'
        base.mkdir(parents=True)
        for directory, files in apps.items():
            folder = base / directory
            folder.mkdir()
            for name, data in files.items():
                with (folder / name).open('xb') as output:
                    output.write(data)
    with (root / 'manifest.json').open('x', encoding='utf-8') as output:
        json.dump(describe(scenario), output, indent=2, sort_keys=True)
        output.write('\n')
    return verify_pair(root, scenario)


def _run_fields(manifest, observed):
    if not manifest.get('expected_trace') or observed != manifest['expected_trace']:
        raise ValueError('Missing or incorrect paired action trace')
    return dict(fixture_schema=SCHEMA, fixture_sha256=manifest['fixture_sha256'],
                observed_actions=observed.copy(), actions_sha256=_digest(observed))


def bind_run(profile, scenario, observed):
    """Bind the actual trace to the verified staged input. Do not infer a pass."""
    return _run_fields(verify_fixture(profile, scenario), observed)


def check_run(run):
    """Check the recorded fixture and action identities during offline review."""
    expected = _run_fields(describe(run['scenario']), run.get('observed_actions'))
    if any(run.get(key) != value for key, value in expected.items()):
        raise ValueError('Wrong paired fixture or action identity')


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('scenario', choices=SCENARIOS)
    parser.add_argument('directory', type=Path)
    parser.add_argument('--verify', action='store_true', help='Check both input trees without changing them')
    args = parser.parse_args(argv)
    try:
        result = (verify_pair if args.verify else create_pair)(args.directory, args.scenario)
    except (ValueError, OSError) as error:
        parser.error(str(error))
    print(f"{args.scenario}: {result['apps']} apps per input, SHA-256 {result['fixture_sha256']}")
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
