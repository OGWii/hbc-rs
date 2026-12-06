# GPT FAT discovery and auxiliary storage cleanup

A disposable 512-byte-sector GPT SD image contained a protective MBR, an
EFI System Partition entry, and a FAT data partition with three catalog
fixtures. The control DOL rejected it as an unsupported volume; the DOL
built against the Rust SDK GPT fallback mounted the exact same image as SD
and enumerated all three apps. See the [run results and hashes](result.json).
The parser's host tests cover malformed headers and tables, checksums, unsafe
ranges, EFI skip, and rejecting FAT geometry outside the partition.

Generate the fixture with `python3 tools/make_gpt_parity_image.py FAT.raw GPT.raw`
from a privately generated, unpartitioned Dolphin FAT SD image. Use the
result as the SD image in a private Dolphin profile with folder sync disabled.
Do not run the fixture against a physical card; the generator accepts an
ordinary input file and creates a fresh output file.

The independent auxiliary cleanup is also in this integration. HBC unit
tests cover the offline-only decision, exclusion of the active catalog and
busy file requests, and status changes. Closing a removed transport runs on
the storage probe worker. These tests do not emulate a physical USB unplug
or show that IOS always completes a close. Physical SD/USB mount,
unplug and reattachment remain open.
