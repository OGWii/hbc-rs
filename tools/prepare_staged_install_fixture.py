#!/usr/bin/env python3
"""Create the synthetic SD input for staged-app-install-api.

Supply a new disposable Dolphin profile. This tool refuses to overwrite
an existing SD sync tree. No executable in the fixture is for launch.
"""
import argparse
import hashlib
import io
import json
import struct
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_STORED

from test_hbc_ui_dolphin import make_nonlaunching_dol


REPO = Path(__file__).resolve().parents[1]
MARKER = b"HBC-STAGED-INSTALL-PRIVATE-v2\n"


def _meta(name):
    return (f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
            f'<app><name>{name}</name></app>\n').encode("utf-8")


def _package(entries):
    out = io.BytesIO()
    with ZipFile(out, "w") as archive:
        for path, data in entries.items():
            item = ZipInfo(path, date_time=(2024, 1, 1, 0, 0, 0))
            item.create_system = 3
            item.external_attr = 0o100644 << 16
            item.compress_type = ZIP_STORED
            archive.writestr(item, data)
    return out.getvalue()


def _damage_member(package, name):
    data = bytearray(package)
    with ZipFile(io.BytesIO(data)) as archive:
        item = archive.getinfo(name)
    if item.compress_type != ZIP_STORED or item.file_size == 0:
        raise ValueError("Damage a nonempty stored member")
    names, extra = struct.unpack_from("<HH", data, item.header_offset + 26)
    payload = item.header_offset + 30 + names + extra
    # Damage output bytes without rewriting either header or its CRC.
    data[payload] ^= 0x80
    return bytes(data)


def prepare_staged_install_fixture(profile):
    """Create a new SD sync tree and return exact input hashes."""
    profile = Path(profile).absolute()
    sd = profile / "Load/WiiSDSync"
    if not profile.is_dir() or sd.resolve() != sd:
        raise ValueError("Use an existing profile directory without linked components")
    if sd.exists():
        raise FileExistsError("The SD sync tree already exists")
    old = make_nonlaunching_dol()
    updated = old + b"UPD2"
    theme = (REPO / "tests/fixtures/theme-valid.zip").read_bytes()
    files = {
        "apps/InstallProbe/boot.dol": old,
        "apps/InstallProbe/meta.xml": _meta("Install Probe Original"),
        "apps/InstallProbe/assets/config.ini": b"original user config\n",
        "apps/InstallProbe/assets/shared.txt": b"original shared data\n",
        "apps/KeepProbe/boot.dol": old,
        "apps/KeepProbe/data.bin": b"other app data\n",
        "apps/BackupProbe/boot.dol": old,
        "apps/BackupProbe/meta.xml": _meta("Current Backup Probe"),
        "apps/.BackupProbe.hbc-backup/boot.dol": old,
        "apps/.BackupProbe.hbc-backup/save.dat": b"earlier saved copy\n",
        "acceptance/install-update.zip": _package({
            "InstallProbe/boot.dol": updated,
            "InstallProbe/meta.xml": _meta("Install Probe Updated"),
            "InstallProbe/assets/shared.txt": b"updated shared data\n",
            "InstallProbe/assets/config.ini": b"",
            "InstallProbe/assets/new.txt": b"added by archive\n",
        }),
        "acceptance/install-rollback.zip": _package({
            "InstallProbe/theme.zip": theme,
            "InstallProbe/assets/shared.txt": b"must not replace verified data\n",
        }),
        "acceptance/install-backup.zip": _package({
            "BackupProbe/boot.dol": updated,
            "BackupProbe/meta.xml": _meta("Must Not Replace Backup Probe"),
        }),
        "acceptance/install-damaged.zip": _damage_member(_package({
            "InstallProbe/boot.dol": old + b"BAD3",
            "InstallProbe/meta.xml": _meta("Must Not Replace Verified App"),
            "InstallProbe/assets/shared.txt": b"bad CRC member\n",
        }), "InstallProbe/assets/shared.txt"),
        "acceptance/install-non-executable.zip": _package({
            "InstallProbe/boot.dol": b"This is an ordinary text file.\n",
            "InstallProbe/meta.xml": _meta("Not an executable replacement"),
        }),
        "acceptance/install-stale-consent.zip": _package({
            "InstallProbe/boot.dol": old,
            "InstallProbe/meta.xml": _meta("Approved Only Before Remount"),
            "InstallProbe/assets/stale-consent.txt": b"must not be written\n",
        }),
        # Write the acceptance marker only after all other inputs exist.
        "acceptance/install-fixture.ok": MARKER,
    }
    sd.mkdir(parents=True)
    empty = "apps/InstallProbe/assets/empty"
    (sd / empty).mkdir(parents=True)
    for relative, data in files.items():
        path = sd / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("xb") as file:
            file.write(data)
    return {
        "fixture": "staged-app-install-v2",
        "files": {name: hashlib.sha256(data).hexdigest() for name, data in files.items()},
        "empty_directory": empty,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", type=Path)
    args = parser.parse_args()
    print(json.dumps(prepare_staged_install_fixture(args.profile), indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
