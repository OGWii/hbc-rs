# Read-only exFAT SD in HBC

The browser uses the SDK's `ogc-blockfs` SD mount after the FAT backend
rejects the format. Catalog entries, metadata, icons, and executable reads
use a common read interface. The executable loader retains its size and
address checks and closes the volume before handing off to the app.
When the SDK owns SD, the FAT presence worker must not start or stop it.

Wiiload file management (HBCF) borrows an existing exFAT SD mount for
stat, directory listing, and raw or CRC-framed downloads. The reported
timestamp is zero (unavailable); entries are read-only over HBCF even when
local screenshot writes are enabled. The adapter does not mount another
volume, enable exFAT USB, or grant write access to launched apps.

If the card becomes unavailable while downloading, discard any partial file.
A raw download must deliver the entire announced byte count. A framed
download also requires valid frame checksums and a successful terminal frame.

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

## Experimental SD screenshot writes

The exFAT Shot preview tries the SDK writer for new BMP and PNG
screenshots without a build flag. The geometry diagnostic remains
read-only. The preview does not enable writes through app installation
or Wiiload file management. The HOME Shot requires an existing
`screenshots` directory. The SDK does not create directories or remove
incomplete screenshots.

The confirmed menu action can remove an app directory and its contents
on a writable exFAT volume. Before changing the disk, the SDK checks
the directory tree and rejects overlapping allocations, unsupported
entries, read-only targets, and outstanding file or directory handles.
It marks the volume dirty, removes children before their directories,
and marks each entry unused before returning its clusters to the free
bitmap. A failed write may leave part of the tree deleted and the
volume dirty. Do not retry on a dirty mount; check the card outside
HBC. Test on a backed-up spare card before using important media.

Writes require a supported sector-zero or primary MBR volume and a capacity
reported by the SD driver. If capacity is unavailable, or the layout or volume
flags do not permit writes, HBC tries a read-only mount. It does not repair the
volume. If a write fails after creating the file, a partial file can remain.
Do not enable this feature on media with important data before testing the
physical SD path on a backed-up spare card.

Only for a private Dolphin image of a checked size, use
`exfat-sd-write-fixture` and set `HBC_DOLPHIN_EXFAT_FIXTURE_SECTORS` to the
exact number of 512-byte sectors in the backing image. Do not use that build
on hardware or with any other image.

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

### Preview verification limits

The development integration build saved and read back a complete BMP on a
disposable Dolphin exFAT image. On the Wii, with the card in place before
startup, it mounted exFAT and listed apps, but HOME Shot failed with
`Storage(Exfat(Exfat(Io)))` before writing BMP data. That error does not
identify the failing IOS request and does not prove metadata is unchanged.
Automatic recovery did not return to C HBC in that run. The release branch
remains read-only on exFAT. Do not use the write preview on important media.

This preview requires the libogc-rs `preview/exfat-shot` branch at
`dd5fb922195339dd47a7cba22d7a81d9e2503319`. The SD-rule and SDK exFAT host tests passed (14 and 30
tests respectively; 3 external-image checks skipped). Default, read-only
trace, and fixture PowerPC checks passed. The prior Dolphin and Wii
results above are from the development integration build, not a new
physical test of this branch.
