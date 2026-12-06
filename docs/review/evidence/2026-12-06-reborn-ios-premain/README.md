# Reborn IOS pre-main order

The Reborn C reference at the recorded DOL hash runs SYS_Init and SYS_PreMain
before application main. Its pre-main closes IOS slots 0–31, initializes IOS
services and STM, and reads configuration before return-to-menu state. Its
startup IOS hook does not reload IOS.

The previous Rust HBC called system initialization from its DOL main,
skipped the SDK pre-main sequence and called return-to-menu setup before
configuration. The new normal DOL uses the shared SDK pre-main implementation
in its entry shim, before application startup. It uses the configuration
already read by that sequence. The diagnostic DOL keeps the CPU display
and recovery setup before the sequence and opens the diagnostic connection
only afterward. This does not add an IOS reload.

## Verification

Dolphin 2609a, single core, 4:3, with separate copies of the same NAND and SD
fixtures. The same Reborn C parent loaded every child from the emulated SD
browser with no-ios-reload and AHB metadata. Reference source:
b6d3535c8d98a2ec9aad5c66926db688ca6c0595. SDK:
60fbf704cdac0c83bd9a72d680047745f78b36bf. Rust base:
ca0b8142c60655a4410a3dba8aad6f60e6f595eb.

Use tools/probe_hbc_reference_input_dolphin.py with the Reborn image, a
separate output directory, the staged child app directory, and
--verify-app-entry --single-core --wii-4-3. Supply the ordered addresses in
result.json as --startup-breakpoint arguments, checking them against the
ELF when rebuilding. The stage-return checkpoints record the PPC r3 register.

The first normal run completed the ordered breakpoints, including both ends
of the descriptor sweep. Configuration and return-to-menu setup each returned
zero. GX rendered a frame and VI observed a scanout retrace. The runner did
not get the final screenshot. After the screenshot timeout, the guest PC
and stack were in the asynchronous network initialization worker's scheduler
yield path. That observation does not establish why the capture timed out.
The rerun with the same DOL reached Wiiload Listening and captured the app
browser. The Dolphin process needed forced termination on both normal
captures. This is not a test of the guest's exit or return path.

The HBC host library suite passed 588 tests with startup-diagnostics enabled.
The dedicated SDK host test attempt is not a pass: that package depends on
PowerPC-only crates in this checkout. The normal and settings-first PowerPC
DOLs built; the general reporting diagnostic configuration target check
passed. No Wii hardware, installed WAD, or watchdog recovery was tested.

The settings-first diagnostic run first stopped at application entry, then
pre-main, configuration, return-to-menu setup, and production video. Its
capture showed the browser and the diagnostic white square. An earlier
diagnostic attempt used an incorrect breakpoint and does not count. The
successful capture still required forced Dolphin termination.

## Next source gap: VI to GX

The exact Reborn C control disassembly calls VI setup at 0x81342884, PAD at
0x81342888, title setup at 0x813428a4, ISFS initialization at 0x81342980,
disc motor stop at 0x81342990, and GX setup at 0x81342994. The patched Rust
DOL calls combined VI/GX initialization at 0x800060cc, then PAD at
0x80006140, disc stop at 0x80006170, and browser startup at 0x800061c4.
Both keep the screen black during the two GX clears; the gap is the work
scheduled between VI and GX, not when the screen becomes visible.

Separate VI/framebuffer preparation from GX setup in a later change. This
lets PAD and disc stop move into the equivalent window while keeping the
bounded VI/GX waits and diagnostic display. Trace title and ISFS
initialization separately before moving them: Rust currently couples those
operations to its settings and theme reads. This gap is a binary ordering
finding, not a reproduced Wii fault.
