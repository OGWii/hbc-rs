#!/usr/bin/env python3
"""Run Reborn's exact backdrop shading over synthetic and measured YUYV pairs.

This is a host arithmetic oracle, not a HOME or physical display run.
The native compiler operates on numeric Wii words. We print component bytes
high to low so the little-endian host does not reorder YUYV channels.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile


SOURCE_HASHES = {
    'ov_draw.c': 'b4e907bfc234f90caf6198bf1ac2aa3d4de53e00f1ec952d04e75c2f02b8249c',
    'overlay.c': 'cb2afa460c1e45d035cbc62d900cd01fad1e5d43ab0ed1928659dd9a9c248422',
    'ov_draw.h': 'cfdde321a80a1ca82b84d48cf840f3ae2ac764f3fd85891fe8df03c1117a4734',
}
# Format Y0 Cb Y1 Cr. The first word is the matched browser icon at both widths.
WORDS = ('7cae7c47', '10801080', 'eb80eb80', '31f0b010',
         'fe01beff', '014a20af', 'ffa00060', '001000f0')
# name, overlay open_t (0–256), submenu active, DEV-paused bypass.
CASES = (
    ('strip-start', 0, 0, 0),
    ('strip-quarter', 64, 0, 0),
    ('strip-half', 128, 0, 0),
    ('strip-three-quarters', 192, 0, 0),
    ('strip-settled', 256, 0, 0),
    ('drawer-half', 128, 1, 0),
    ('drawer-settled', 256, 1, 0),
    ('paused-strip', 256, 0, 1),
    ('paused-drawer', 256, 1, 1),
    ('strip-after-pause', 256, 0, 0),
)


def source_data(root):
    source = Path(root)/'sdk/hbc_agent'
    data = {}
    for file, expected in SOURCE_HASHES.items():
        raw = (source/file).read_bytes()
        if hashlib.sha256(raw).hexdigest() != expected:
            raise ValueError(f'Review the pinned C reference because {file} changed')
        data[file] = raw.decode()
    return data


def extract(data):
    dim = data['ov_draw.c'].split('\nvoid ov_dim_copy(', 1)[1].split('\nvoid ov_fill(', 1)[0]
    branch = re.findall(
        r'if \(ui->paused\) \{\s*memcpy\(back, r\.frozen, size\);\s*\} else \{\s*(ov_dim_copy\(&c, r\.frozen, (.*)\);)',
        data['overlay.c'])
    if len(branch) != 1:
        raise ValueError('Missing unique paused-copy and dimming expression')
    call, level = branch[0]
    return 'void ov_dim_copy('+dim, call, level


def translation_unit(data):
    dim, call, level = extract(data)
    words = ', '.join(f'0x{word}u' for word in WORDS)
    cases = ',\n'.join(f'{{"{name}", {open_t}, {menu}, {paused}}}'
                       for name, open_t, menu, paused in CASES)
    return f"""#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "ov_draw.h"

{dim}
struct example {{
    const char *name;
    int open_t, menu, paused;
}};

int main(void) {{
    const uint32_t src[] = {{{words}}};
    const struct example examples[] = {{{cases}}};
    size_t size = sizeof src;
    for (size_t i = 0; i < sizeof examples / sizeof examples[0]; ++i) {{
        const struct example *ui = &examples[i];
        uint32_t dest[sizeof src / sizeof src[0] + 2] = {{0}};
        dest[0] = 0x12345678u;
        dest[sizeof dest / sizeof dest[0] - 1] = 0xcafefeedu;
        uint8_t *back = (uint8_t *)(dest + 1);
        struct {{ const uint8_t *frozen; }} r = {{(const uint8_t *)src}};
        ov_canvas c = {{.fb=back, .w=8, .h=2, .stride=16}};
        if (ui->paused) {{
            memcpy(back, r.frozen, size);
        }} else {{
            {call}
        }}
        if (dest[0] != 0x12345678u || dest[sizeof dest / sizeof dest[0] - 1] != 0xcafefeedu)
            return 2;
        printf("%s %d %d", ui->name, {level}, ui->paused ? 256 : ({level}));
        for (size_t j = 0; j < sizeof src / sizeof src[0]; ++j)
            printf(" %08" PRIx32, dest[j+1]);
        putchar('\\n');
    }}
    return 0;
}}
"""


def read_result(lines):
    if len(lines) != len(CASES):
        raise ValueError('The C host oracle did not return all cases')
    results = {}
    for raw, (expected, open_t, menu, paused) in zip(lines, CASES, strict=True):
        name, requested, applied, *output = raw.split()
        if name != expected or len(output) != len(WORDS) or any(
                not re.fullmatch('[0-9a-f]{8}', item) for item in output):
            raise ValueError('Unexpected C host oracle output')
        results[name] = {'open_t': open_t, 'menu': menu, 'paused': bool(paused),
                         'requested_level': int(requested), 'applied_level': int(applied),
                         'output_yuyv': output}
    for name, value in (('strip-start','7cae7c47'), ('strip-settled','519c515d'),
                        ('drawer-settled','3891386a'), ('paused-strip','7cae7c47'),
                        ('paused-drawer','7cae7c47'), ('strip-after-pause','519c515d')):
        if results[name]['output_yuyv'][0] != value:
            raise ValueError(f'C host oracle disagrees with the known icon witness in {name}')
    return results


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--reference', type=Path, required=True, help='Pinned hbc-reborn checkout')
    parser.add_argument('--work-dir', type=Path, required=True, help='Private scratch directory')
    parser.add_argument('--cc', default='cc')
    opts = parser.parse_args(argv)
    data = source_data(opts.reference)
    with tempfile.TemporaryDirectory(prefix='home-dim-', dir=opts.work_dir) as directory:
        tmp = Path(directory)
        (tmp/'ov_draw.h').write_text(data['ov_draw.h'])
        (tmp/'oracle.c').write_text(translation_unit(data))
        subprocess.run([opts.cc, '-std=c99', '-Wall', '-Wextra', '-Werror', '-O2',
                        'oracle.c', '-o', 'oracle'], check=True, cwd=tmp, timeout=30)
        lines = subprocess.check_output([str(tmp/'oracle')], text=True, cwd=tmp,
                                        timeout=10).splitlines()
    print(json.dumps({'scope': 'C HOME backdrop arithmetic only',
                      'reference_sha256': SOURCE_HASHES, 'input_yuyv': WORDS,
                      'output': read_result(lines)}, indent=2))
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
