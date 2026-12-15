#!/usr/bin/env python3
"""Measure retained Reborn/Rust SD runs offline. Never issue a runtime pass.

Read matched-c-vs-rust.json plus matched-{empty,populated}-sd-{c,rust}/
result.json. Confirm the DOL hashes against explicit files, not paths from
the reports. Legacy archives lack some fields. Keep their observations, but
do not compare unbound pixels or substitute a guest snapshot for an XFB.

For paired images, each run also needs: dolphin_sha256, fixture_sha256,
actions_sha256 (the logical actions, not transport bytes), dolphin_exit_code,
forced, viewport [logical width, height], screen_size [XFB width, height]
and frames[stage]
{sha256, screen} for each independently identified STAGE.yuyv. Use a visual
review or an independent guest event to identify the C screen. Record Rust
run[stage].ui_snapshot from hbc-control.py screen. Use C HBCB for browser
A/B, not HBCK (HOME overlay). Keep raw HBCP bytes on BOTH sides.
For new SD trees, include the fields returned by reborn_sd_fixtures.bind_run.
The verifier checks the declared metadata selection and actual action trace.
Legacy captures use the original BrokenMeta selection and remain separate.

Exit 0: all four image pairs measured; 1: incomplete; 2: invalid inputs.
A measurement is neither a parity verdict nor new emulator execution.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys

import reborn_sd_fixtures as fixtures
from test_channel_wad_dolphin import load_control
from xfb_capture import summarize_yuyv_luma, write_rgb_png, yuyv_rgb


SCENARIOS = {'empty-sd': 0, 'populated-sd': 3}
KINDS = ('c', 'rust')
SCREENS = {'browser': 'browser', 'details': 'app_details', 'home': 'home'}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def compare_frames(c, rust, width, height, output, stem):
    """Use the same limited-range conversion for both sources. No scaling or masking."""
    for raw in (c, rust):
        summarize_yuyv_luma(raw, width, height)
    left, right = (yuyv_rgb(raw, width, height) for raw in (c, rust))
    return compare_rgb_frames(left, right, width, height, output, stem)


def compare_rgb_frames(left, right, width, height, output, stem):
    """Compare equally sized, packed RGB captures. Do not rescale, mask or convert them."""
    if (type(width) is not int or type(height) is not int or width <= 0 or height <= 0
            or len(left) != width * height * 3 or len(right) != len(left)):
        raise ValueError('Expected two complete RGB frames with the same dimensions')
    stride = width * 3
    pair = b''.join(left[i:i + stride] + right[i:i + stride] for i in range(0, len(left), stride))
    delta = bytes(abs(a - b) for a, b in zip(left, right, strict=True))
    changed = 0
    x0, y0, x1, y1 = width, height, 0, 0
    for i in range(0, len(delta), 3):
        if delta[i:i + 3] != b'\0\0\0':
            changed += 1
            y, x = divmod(i // 3, width)
            x0, y0, x1, y1 = min(x0, x), min(y0, y), max(x1, x), max(y1, y)
    write_rgb_png(output / f'{stem}-pair.png', pair, width * 2, height)
    write_rgb_png(output / f'{stem}-difference.png', delta, width, height)
    return {
        'changed_pixels': changed,
        'changed_bounds_xywh': [x0, y0, x1 - x0 + 1, y1 - y0 + 1] if changed else None,
        'max_channel_delta': max(delta),
        'normalized_mean_absolute_error': sum(delta) / (255 * len(delta)),
        'pixel_count': width * height,
    }


def read_runs(capture, images):
    index = (capture / 'matched-c-vs-rust.json').read_bytes()
    runs = json.loads(index)['runs']
    expected = {(scenario, kind) for scenario in SCENARIOS for kind in KINDS}
    if not isinstance(runs, list) or len(runs) != len(expected) or {
        (item['scenario'], item['kind']) for item in runs
    } != expected:
        raise ValueError('The paired run set is incomplete, duplicated or unknown')
    hashes = {kind: sha(images[kind].read_bytes()) for kind in KINDS}
    if hashes['c'] == hashes['rust'] or sha(b'') in hashes.values():
        raise ValueError('Expected distinct, nonempty C and Rust DOLs')
    records = {}
    for item in runs:
        scenario, kind = item['scenario'], item['kind']
        folder = capture / f'matched-{scenario}-{kind}'
        path = folder / 'result.json'
        if folder.is_symlink() or path.is_symlink():
            raise ValueError('A result must be inside the capture')
        raw = path.read_bytes()
        if json.dumps(json.loads(raw), sort_keys=True) != json.dumps(item, sort_keys=True):
            raise ValueError(f'{folder.name}: result differs from index')
        if item['image_sha256'] != hashes[kind]:
            raise ValueError(f'{folder.name}: image SHA-256 mismatch')
        records[scenario, kind] = (folder, item, sha(raw))
    return records, sha(index)


def observe(run, count, control, blockers):
    kind = run['kind']
    if run.get('success') is not True or run.get('error') or run.get('timed_out'):
        blockers.append(f'{kind}: guest run failed')
    if (type(run.get('dolphin_exit_code')) is not int or run['dolphin_exit_code'] != 0
            or run.get('forced') is not False or run.get('cleanup_error') or run.get('cleanup_errors')):
        blockers.append(f'{kind}: cleanup not verified')
    if run.get('populated_sd') is not bool(count):
        blockers.append(f'{kind}: wrong SD scenario')
    status = run.get('status_settled' if count else 'status_initial', {})
    if not status.get('version') or status['version'] != run.get('hbcv'):
        blockers.append(f'{kind}: HBCS and HBCV identity mismatch')
    expected = {'apps': count, 'device': 'sd', 'inserted': ['sd'], 'ios': 58, 'ios_revision': 6176}
    for key, value in expected.items():
        if type(status.get(key)) is not type(value) or status[key] != value:
            blockers.append(f'{kind}: unexpected {key}')
    keys = (*expected, 'proto', 'version', 'transfer_style', 'init_ms', 'scan_ms', 'net_starts')
    result = {key: status.get(key) for key in keys}
    result['hbcv_ready_seconds'] = run.get('ready_seconds')
    result['logical_viewport'] = run.get('viewport')
    result['startup_ms'] = {key: status.get('startup', {}).get(key)
                            for key in ('theme', 'browser', 'first_frame')}
    if kind == 'rust':
        try:
            snapshot = control.screen_snapshot(status)
            if snapshot['screen'] != 'browser':
                blockers.append('rust: status did not show browser')
            result['browser_snapshot'] = snapshot
        except ValueError:
            blockers.append('rust: missing, invalid or stale browser status')
    return result


def check_rust_stage(run, stage, selection, control, blockers):
    record = run.get(stage, {})
    if 'ui_snapshot_error' in record:
        blockers.append('rust: snapshot command failed')
        return
    try:
        snapshot = control.screen_snapshot(record)
    except ValueError:
        blockers.append('rust: invalid or stale snapshot')
        return
    if snapshot['screen'] != SCREENS[stage]:
        blockers.append('rust: unexpected snapshot screen')
    focus = {'browser': 'Selected app' if selection else None, 'details': 'Load', 'home': 'Exit'}
    expected_app = None if stage == 'home' else selection
    if (snapshot['focus'] != focus[stage] or snapshot['selected_app'] != expected_app
            or (stage == 'home' and snapshot['view'] != 'strip')):
        blockers.append('rust: incorrect selection or focus')


def read_frame(folder, run, stage, result):
    kind = run['kind']
    path = folder / f'{stage}.yuyv'
    blockers = result['blocked_by']
    if path.is_symlink() or not path.is_file():
        blockers.append(f'{kind}: missing YUYV')
        return None
    width, height = run['screen_size']
    if (type(width) is not int or type(height) is not int or width % 2 or width <= 0 or height <= 0
            or width * height * 2 > 4 * 1024 * 1024 or path.stat().st_size != width * height * 2):
        raise ValueError(f'{folder.name}/{path.name}: invalid XFB size')
    data = path.read_bytes()
    result[kind] = {'sha256': sha(data), 'size': [width, height],
                    'luma': summarize_yuyv_luma(data, width, height)}
    binding = run.get('frames', {}).get(stage, {})
    if binding.get('sha256') != result[kind]['sha256']:
        blockers.append(f'{kind}: unbound or changed YUYV')
    if binding.get('screen') != SCREENS[stage]:
        blockers.append(f'{kind}: screen not confirmed')
    return data


def review(capture, output, images):
    if output.resolve().is_relative_to(capture.resolve()):
        raise ValueError('Use a new report directory outside the capture')
    records, index_hash = read_runs(capture, images)
    output.mkdir(parents=True, exist_ok=False)
    control = load_control()
    report = {'scope': 'retained_measurements_only', 'index_sha256': index_hash, 'scenarios': {},
              'limits': [
                  'HBCV readiness is not browser readiness. C and Rust startup markers differ.',
                  'Raw XFB dimensions are not logical viewport dimensions.',
                  'All RGB pixels count, including bubbles, pointer, clock and controller indicators.',
                  'The left panel is C. The right panel is Rust. Difference is absolute RGB.',
                  'No parity, new runtime, physical Wii or normal release result is inferred.',
              ]}
    for scenario, count in SCENARIOS.items():
        case = {'blocked_by': [], 'observations': {}, 'frames': {}}
        report['scenarios'][scenario] = case
        blockers, observations = case['blocked_by'], case['observations']
        c, rust = (records[scenario, key][1] for key in KINDS)
        for key in ('dolphin_sha256', 'fixture_sha256', 'actions_sha256'):
            digest = c.get(key)
            if (not isinstance(digest, str) or not re.fullmatch('[0-9a-f]{64}', digest)
                    or digest in ('0' * 64, sha(b'')) or digest != rust.get(key)):
                blockers.append(f'{key}: missing or different')
            else:
                case[key] = digest
        recipe = fixtures.describe(scenario)
        declared = (case.get('fixture_sha256') == recipe['fixture_sha256']
                    or any('fixture_schema' in run or 'observed_actions' in run for run in (c, rust)))
        selection = {'name': 'BrokenMeta', 'directory': 'BrokenMeta'} if count else None
        if declared:
            selection = recipe.get('expected_selection')
            for run in (c, rust):
                try:
                    fixtures.check_run(run)
                except ValueError:
                    blockers.append(f"{run['kind']}: incorrect fixture or action trace")
            if not blockers:
                case['fixture_schema'] = fixtures.SCHEMA
        if c.get('viewport') not in ([640, 480], [852, 480]) or c['viewport'] != rust.get('viewport'):
            blockers.append('logical viewport: missing or different')
        for kind in KINDS:
            _, run, result_hash = records[scenario, kind]
            observed = observe(run, count, control, blockers)
            if (declared and kind == 'rust' and 'browser_snapshot' in observed
                    and observed['browser_snapshot']['selected_app'] != selection):
                blockers.append('rust: unexpected initial fixture selection')
            observations[kind] = dict(observed, result_sha256=result_hash, image_sha256=run['image_sha256'])
        case['differences'] = {
            key: {kind: observations[kind][key] for kind in KINDS}
            for key in ('apps', 'device', 'inserted', 'ios', 'ios_revision', 'proto', 'transfer_style')
            if observations['c'][key] != observations['rust'][key]
        }
        for stage in SCREENS if count else ('browser',):
            result = {'blocked_by': []}
            case['frames'][stage] = result
            check_rust_stage(rust, stage, selection, control, result['blocked_by'])
            left, right = (read_frame(*records[scenario, kind][:2], stage, result) for kind in KINDS)
            if left and right and result['c']['size'] != result['rust']['size']:
                result['blocked_by'].append('different XFB dimensions')
            if not blockers and not result['blocked_by']:
                result['measurement'] = compare_frames(left, right, *result['c']['size'],
                                                        output, f'{scenario}-{stage}')
    complete = all('measurement' in frame for case in report['scenarios'].values()
                   for frame in case['frames'].values())
    report['state'] = 'measured' if complete else 'incomplete'
    (output / 'result.json').write_text(json.dumps(report, indent=2, allow_nan=False) + '\n')
    return report


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ('capture', 'output', 'c-image', 'rust-image'):
        parser.add_argument('--' + name, type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        report = review(args.capture, args.output, {'c': args.c_image, 'rust': args.rust_image})
    except (OSError, KeyError, TypeError, ValueError, AttributeError) as error:
        print(f'Invalid comparison input: {error}', file=sys.stderr)
        return 2
    print(f"Retained comparison: {report['state']}; see {args.output / 'result.json'}")
    return 0 if report['state'] == 'measured' else 1


if __name__ == '__main__':
    raise SystemExit(main())
