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
