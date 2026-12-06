# Reborn VI-to-GX startup order

Reborn configures VI and settles the selected framebuffer. Then it initializes
PAD, title/ISFS, and submits asynchronous disc motor stop before GX. The Rust
application now prepares VI, initializes PAD, submits asynchronous disc stop,
then starts GX. Do not claim title/ISFS parity: Rust still groups those
operations with browser settings and theme loading, after GX.

The pre-GX stage owns a prepared framebuffer and display mode. The sequencer
stops on a VI error, reports a disc submission error without blocking GX,
and returns GX errors to the caller. The production retrace deadlines, two
initial GX clears, and separate diagnostic framebuffer are unchanged. The
existing video-only API still runs VI and GX without the HBC startup services.

If GX fails after disc submission, the loader handoff must wait until the
IOS callback fence. The same guard runs before diagnostic recovery. An idle
chain is sealed to prevent submission racing with recovery. If a pending
chain does not drain within five seconds, the current program stays resident
and the diagnostic display shows `DISC HOLD NO RETURN`. The guard does not
free IOS-owned memory or report a successful reset.

## Repeat the probe

Build the DOL and keep its matching ELF. Use the established HBC runner with
the known-good Reborn C parent and the staged Rust SD app. Use a fresh output
directory and a private emulated SD and NAND. For example:

```sh
python3 tools/probe_hbc_reference_input_dolphin.py \
  --image "$REBORN_DOL" --app-dir "$RUST_SD_APP" --output "$RUN_DIR" \
  --single-core --wii-4-3 --verify-app-entry --verify-video-startup-order
```

The runner checks the exact selected child entry bytes. It reads only
events emitted after the child entry stop. It requires this exact sequence:
`vi_ready` → `pad_ready` → `disc_submitted` → `gx_start` → `gx_ready` →
`scanout`. The scanout event requires an observed retrace after presentation.
`disc_submitted` is success of the asynchronous request submission, not
confirmation that the callback completed or that a motor stopped.
The optional `--startup-breakpoint` arguments cross-check the actual
production calls with addresses read from the matching ELF. The
`video_startup_order` key in the result records successful completion of
this specific probe, separately from screen capture and process cleanup.

For a separate emulator-only fault run, use the **normal** DOL and add a final
`--startup-breakpoint GX_INIT_PC` at the entry to `initialize_gx` plus
`--inject-gx-fifo-conflict GX_ACTIVE_ADDRESS`. Resolve both addresses from the
matching ELF: the second is the byte for `ogc_gx::GX_FIFO_ACTIVE`.
The runner checks that the byte starts clear, sets it only in the private
guest, and verifies the readback. The actual GX initialization must reject
the conflict, and the disc handoff must report its fence drained. Neither
GX readiness nor a frame is expected with the conflict. This measures the
handoff gate, not whether Dolphin or a physical Wii restarts the loader.

## Automated checks and limits

- The Rust host library suite ran 595 tests, including four cases for the
  real sequencing function: successful handoff, VI failure, disc rejection,
  and GX failure. Three additional Rust cases check the seal, callback
  fence and timeout, including timer wrap. Six Python tests cover wrong order,
  missing or duplicate milestones and a complete but stale parent trace.
- Normal and settings-first diagnostic DOLs built. The PowerPC binary check
  with `emulator-acceptance,startup-diagnostics` passed. PowerPC libtests
  require a target test runtime, which is not available here; the Rust
  tests ran on the host. The unchanged SDK is `60fbf704`. The HBC base before
  this change is `5e3c5a1`.
- Dolphin evidence records the observed production calls and scanout.
  The probe does not certify shutdown, watchdog recovery, the retail WAD,
  the physical Wii startup, or physical controller or disc behavior.

## Results

The C control hit VI, PAD, title, ISFS, async disc stop and GX in that
order and displayed the browser. The final normal and diagnostic Rust DOLs
hit SYS_PreMain, CONF and Wii return-state initialization, then VI, the
PAD and DI submission call sites, and GX. The probe observed the first
scanout retrace for both builds. The injected conflict returned
GxFifo(AlreadyActive) and recorded a drained disc fence without reporting
GX ready or scanout. The normal and diagnostic success runs needed forced
Dolphin shutdown after the verified events. The C and injected-conflict
processes exited cleanly.
