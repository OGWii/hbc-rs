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

## Physical comparison and mitigation

A second Wii attempt reported a 565,504-byte app. Its short reads before
and after the load agreed, while the header in the full-read buffer
differed. This establishes an integrity problem before parsing. It does
not identify the exact fault in the FAT, device or cache layer. A separate
attempt timed out waiting for optional app artwork before reading the
executable.

Local executable and icon reads now request one device sector at a time.
The executable uses that path for all bytes, not just the header. The
regular reader still batches unrelated FAT reads. Local Load and system
exit request cancellation of the artwork worker; it closes the file and
checks cancellation before decoding, and the frame thread still reaps it
safely. An in-flight IOS request is never forcibly abandoned. Parser
bounds and launch cleanup are unchanged. The compatibility path can take
longer; the underlying multiblock issue and speed recovery remain open.

The hardware-test build keeps `launch-header-check` on but does not enable
`launch-icon-cancel-validation`, which is a Dolphin-only pause used to
prove Load cancels optional artwork before opening the executable.

## Arena boundary correction

The next physical Wii attempt still reported different loaded header
bytes with the single-sector mitigation. Therefore reducing read size did
not resolve the failure.

The SDK initialized Wii application Arena2Hi to the raw MEM2 end
(`0x94000000`), although its own linker places the IPC reservation at
`0x933e0000..0x93400000`. A 4,483,840-byte top-down app buffer would
have occupied `0x93bb9500..0x94000000`, above the permitted application
arena. C libogc initializes Arena2 from the loader's low-memory values.
The Rust SDK now uses validated/aligned loader bounds and caps the high
end at the linker IPC boundary or a lower runtime IPC boundary. HBC's
diagnostic logs the leased app buffer range. Validation, the single-sector
fallback, and optional icon cancellation stay in place during this test.
Whether the boundary correction resolves the physical Wii launch awaits
the same-app retest.

## Fast-path follow-up

KG confirmed that the memory-boundary diagnostic build launched an app
on the physical Wii. Restore the normal batched FAT read for executable
data without changing the SDK, section checks or launch cleanup. Keep
icon cancellation and the conservative icon read; optional artwork is
separate from executable throughput. The successful physical observation
was on the conservative build, so the restored fast variant needs its
own same-app retest.
