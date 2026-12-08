# Physical DOL header follow-up

A Wii running the controller color-strip build reported a DOL header
overlap in text section 0: offset 64, size 64, file size 4,483,840 bytes,
CRC32 `b3835f84`. The owner reports that known-good apps are affected.
This rejection happens before settings cleanup, IOS reload, or app entry.
Do not relax the section bounds check.

The exact color-strip build booted a different, valid DOL of the same
length from a private FAT32 image in Dolphin, including the child's first
frame. A separate run timed out after validation while stopping Wiiload;
that is distinct from the physical parser rejection. The matching size
does not identify the physical input or prove the Wii's SD or USB path.

Build with the opt-in `launch-header-check` feature to collect a read-only
comparison. It reads up to 256 bytes through the single-sector path,
loads the file through the usual worker, and reads that prefix again.
The parser still validates only the complete loaded buffer. A discrepancy
blocks the diagnostic build from starting the app; no bytes are patched
or rewritten. On failure photograph the three CRCs in the dialog: before,
loaded, after. Hardware testing can compare those values without requiring
a new copy of the application. Matching reads do not prove that the
whole file reached RAM intact, or that the directory selected the right file.
