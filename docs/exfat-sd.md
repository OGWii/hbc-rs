# Read-only exFAT SD in HBC

The browser uses the SDK's `ogc-blockfs` SD mount after the FAT backend
rejects the format. Catalog entries, metadata, icons, and executable reads
use a common read interface. The executable loader retains its size and
address checks and closes the volume before handing off to the app.
When the SDK owns SD, the FAT presence worker must not start or stop it.

The exFAT browser does not write. FAT-only Wiiload file management does
not attach to an exFAT-owned volume. This is not exFAT USB support and does
not make launched apps understand exFAT or give them write access.

For Dolphin, use the standard pinned PowerPC build and a network-isolated
private Dolphin profile. Supply a synthetic child DOL with a
`startup_scanout` report. Create a disposable image at
`fixture/4194304-bytes/disposable-sd.raw` using
`tools/make_exfat_launch_fixture.py` (requires Linux exfatprogs). Then
pass `--sd-source fixture --expect-exfat --bytes 4194304` to
`tools/probe_app_launch_dolphin.py`, in addition to its usual DOL, tools,
and output arguments. The probe checks that HBC selects read-only exFAT,
discovers the app, hands control to it, sees its first frame, and leaves the
image unchanged. Repeat with the same child and no `--sd-source` or
`--expect-exfat` for the FAT32 regression.

## Release scope

A physical Wii launched Nintendont from an exFAT SD card in a prior test.
The game then ran from a separate FAT32 USB drive. That does not validate
exFAT USB, write support, or the performance of the current icon loader.

On Wii, catalog scanning checks only whether an icon is a candidate, without
reading or validating its payload. One background worker validates and decodes
bounded PNGs. App Details requests its own icon; the browser fills the current
page before prefetching the next. Initial icon warm-up can wait at most 750 ms
after discovery and ends on input. An app launch cancels optional reads at
short read boundaries and waits for the worker to close its file; it does not
tear down a file or mount still owned by that worker.

For a generated child that supports exFAT, pass `--expect-child-exfat` to
also require the child to remount the same card. With a diagnostic build,
`--expect-icon` checks decoding; `--expect-icon-yield` verifies that a held
icon file yields to Load. These are emulator checks on disposable images.

## Disposable write probe

The ordinary HBC build remains read-only. A separate SDK child app can use
the strict exFAT-only writable mount and exclusive-create writer. The
Dolphin harness uses only a private 64 MiB image copy. The exact capacity
comes from the host fixture's file size, not a filesystem field. The guard
file, write path, and expected bytes are fixed. Do not use this fixture DOL
with physical SD media.

Build SDK bin `exfat_write_fixture_probe` with feature
`exfat-write-fixture-probe`, using the SDK branch of the same name as this
HBC branch. Create a new fixture directory and image:

```sh
mkdir -p fixture/4194304-bytes
python3 tools/make_exfat_launch_fixture.py fixture/4194304-bytes/disposable-sd.raw \
    --write-probe --dol "$CHILD" --icon "$ICON"
```

With `fsck.exfat` on PATH, run the app launch probe in the isolated Dolphin
network with the usual inputs plus
`--bytes 4194304 --sd-source fixture --expect-exfat --expect-exfat-write-child`.
The probe enables writes only on the private clone, requires a successful
child write and remount/readback, and runs `fsck.exfat -n` on the clone.
The input file must remain byte-for-byte unchanged.

This is exclusive new-file creation, not a general-purpose HBC write mode.
It does not support delete, rename, mkdir, or atomic replacement.
