# Matched Reborn UI replay with Dolphin NoGUI

Use the [qualified NoGUI command](dolphin-nogui.md). Only the headless Metal
platform is qualified for this replay. Do not use a GUI application, the
normal Dolphin profile, a NAND backup, physical input or global shortcuts.
Get an exclusive Dolphin test slot first. A loopback conflict check alone
cannot reserve HBC's Wiiload service.

## Inputs

- The pinned HBC Reborn C checkout and matching packed DOL plus unpacked
  reference ELF. They must match the exact hashes in `matched_nogui_state.py`.
  The reference unpacked ELF was independently repacked to the same DOL.
- A clean normal Rust DOL, its build manifest and exact ELF. The SDK converter
  must recreate the expected DOL bytes before the runner starts an emulator.
  Keep the source and SDK identities separate from the rendered output.
- The qualified standalone SDK `hbc_return_probe` DOL from the NoGUI guide.
  The tiny nonlaunching SD placeholders are display data, not bootable
  Dolphin seed applications. The standalone probe does not require a real
  installed channel. This runner does not claim that it returns to one.
- A short private scratch path with at least 256 MiB free and a new output
  directory. Keep the full Unix debugger socket path below 104 bytes.

For a C source root stored in `REBORN` and a normal Rust DOL and ELF stored
in `RUST_DOL` and `RUST_ELF`, run from the HBC Rust checkout:

```sh
channel="$REBORN/channel/channelapp"
export CARGO_NET_OFFLINE=true
python3 -B tools/matched_reborn_nogui.py \
    --work-dir "$WORK" --output "$EVIDENCE" --width 852 --scenario populated-sd \
    --c-dol "$channel/channelapp-channel.dol" --c-elf "$channel/channelapp_nopax.elf" \
    --rust-dol "$RUST_DOL" --rust-elf "$RUST_ELF" --seed-dol "$SEED_DOL"
```

Use a separate new output directory for `--width 640` or `--scenario empty-sd`.
The runner validates the synthetic tree with `reborn_sd_fixtures.py`.
It creates the SD image with Dolphin folder sync in a seed profile. The
paired guests receive independent copies of the same image with writes and
sync disabled. The runner keeps the image hashes, not the temporary images.

## Observe before input

The first stop verifies code and PC at the exact DOL entry. Neither the
loaded entry nor an accepted breakpoint proves a completed scene. C reads
the actual catalog, focus and mode after scan and view updates. It verifies
the exact selected entry at the details constructor. Rust reads bounded
presentation snapshots from the matching ELF and verifies the current
buffer, monotonically increasing timestamp and inactive IR owner. These
private Rust snapshot offsets are not an ABI guarantee. A layout change
must block the run. An absent snapshot during the established Rust HOME
close is allowed only until the next verified browser presentation.

The populated trace is browser, one A to Details/Load, one B to browser,
one Z+Start chord to HOME strip/Exit, then one B back to the same app.
The second A that would activate Load is never sent. Do not use Delete
or Exit to dismiss the overlay. All sends use a FIFO in the private profile.
Close any successfully opened HOME through the normal B input. If evidence
becomes ambiguous, stop the run; never resend an unconfirmed action.

Add `--exercise-grid` to the populated run to toggle grid and return to list
with two Y edges after HOME closes. C must show three columns at 640 or four
at 852. Rust must report a new presented page and the same column count.
Each guest must then report one column and keep the same app selection.
The runner waits at the exact GameCube pad return for channel 0; the guest
must see Y released before another press. A FIFO write alone is not a
release acknowledgement.

The empty trace makes no input. No test here selects an installed title,
starts a child, uses a Wii Remote or claims physical pointer behavior.

## Presentation versus measurement

The two Wii logical viewports are 640×480 and 852×480. Both produce a
640×480 packed YUYV framebuffer for these fixtures. Do not crop, resize or
stretch the images to the logical viewport. Use the raw capture dimensions
reported by each guest.

C draws the HOME strip into CPU-managed XFBs and can leave a native PNG dump
on an earlier GX frame. A file called `home.png` is not proof of HOME.
The C HOME sample uses the post-retrace instruction and exact active
buffer. Equivalent Rust samples are taken at presentation breakpoints.
The debugger does not write guest RAM or issue asynchronous interrupt
commands. These are emulated **framebuffer** samples, not monitor captures.

A complete run needs independent PIDs and profiles, exact fixture hashes,
all input and frame milestones, unchanged media, exit code 0 and observed
filesystem cleanup. The report separates `semantic_trace_verified` from
unscaled `pixel_metrics`. A clean but incomplete run can record a valid
prefix, but it is not a complete pass. All pixels count, including clock,
bubbles, differing controller labels and animations. Review those features
separately before assigning a production defect to the rendering code.

The receipts record host monotonic observations for process launch, each
controller send/release, the independently observed scene, capture completion,
and managed shutdown/wait. Use them to audit liveness and measurement overhead.
They include debugger pauses and controller dwell. Do not treat them as
guest-only render cost, physical input latency or hardware speed.

For exact C backdrop arithmetic on the host, without Dolphin:

```sh
python3 -B tools/check_reborn_home_backdrop.py \
    --reference "$REBORN" --work-dir "$WORK"
```

This verifies the pinned C function on ten controlled animation/menu
states and eight packed colors. It does not execute the overlay or prove
a frame was displayed.
