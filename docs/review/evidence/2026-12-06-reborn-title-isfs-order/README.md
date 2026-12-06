# Reborn startup title and NAND order

## Scope

Reborn runs PAD, title lookup and ISFS after VI but before disc motor stop
and GX. Rust now follows that order for the ES title directory lookup and
opening the IOS filesystem service. The existing Reborn trace in
`../2026-12-06-reborn-vi-gx-order/result.json` established the C order.

This is not an early settings or theme load. No file is created, repaired
or written by this stage. A successful early ES result is cached. An early
failure is logged without poisoning the later settings lookup. A failed
ISFS open is also logged and the existing consumers can retry it. The
installed title still uses the ES directory, and an SD-launched direct DOL
still uses its nonpersistent fallback. The Reborn updater's device
certificate and unique console ID requests are intentionally omitted;
neither is needed for filesystem setup.

The early IPC gate seals the stage during recovery. If the stage is already
running, the handoff must wait until its synchronous calls return. A
timeout keeps the DOL resident instead of handing off memory IOS might
still use. The prior disc-fence guard still runs before handoff. This is
not a real-Wii watchdog qualification.

## Repeat the checks

Run the Rust host library tests with `startup-diagnostics`, the
`tools/test_video_startup_order.py` tests, and the parity ledger validator.
The new tests cover releasing and sealing the early IPC gate, retaining a
successful early lookup, retrying failed warmup, rejecting bad ISFS status
and rejecting a direct-title fallback as evidence for an installed title.

Use `--verify-app-entry --verify-video-startup-order --expected-startup-title direct`
on `tools/probe_hbc_reference_input_dolphin.py` with the Reborn C parent
and staged normal or diagnostic Rust DOL. Read the relevant addresses from
the matching ELF or use the recorded addresses for the exact binaries.

Use `--verify-video-startup-order` on `tools/test_channel_wad_dolphin.py`
with the matching debug WAD, ELF, and manifest from the existing packager.
This runs only in a disposable copy of the Dolphin NAND. The probe checks
the installed title path before GX, the return stub bytes, and the first
observed scanout. Dolphin's signature-only reload region is not an
executable return stub; the test now checks the forward branch too, as
production does. A valid inherited stub must still be preserved exactly.

No physical console was accessed. An emulated installed-title boot is not
a retail WAD installation, device-identity test, NAND-persistence acceptance
test, or hardware recovery qualification.

## Results

The final normal SD and settings-first diagnostic DOLs hit the actual ES
directory resolver and ISFS initializer before the GX initializer. The
installed debug WAD used the installed ES directory; the SD variants used
the direct-DOL fallback. All three observed the first scanout retrace.
Dolphin needed forced termination afterward; startup evidence is not a
clean shutdown result. The initial installed attempt rejected the stub
because the older harness checked signature only. The rerun with branch
validation found the bundled stub installed, as production specifies.

The full host library suite passed 600 tests. Nine startup/probe tests,
ten Dolphin debugger tests, and nine parity-tool tests passed. Wii
PowerPC target checks passed for the acceptance/framebuffer and
recovery-validation binary configurations. The SDK pin is 60fbf704.

The separate injected GX FIFO conflict run reached title and ISFS setup,
then verified the disc fence drained on the GX failure path. This is one
controlled emulator error, not evidence of recovery from a physical IOS
stall.
