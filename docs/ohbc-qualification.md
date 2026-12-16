# Installed OHBC qualification

## Physical SD child return on 2026-12-16

The installed channel launched Rust Watchdog A from the SD browser.
The child reported 14 passes and zero failures for run
`heartbeat-a-70e2b24164`. Its DOL SHA-256 was
`70e2b24164c4cf7c237eebd792a2f69a235b9982582f20d83ba0f08d9e160ec4`.

The child requested a normal return. The HBC session changed from 760 to
761. The new session answered a browser query with the same app selected.
Video capture and the operator confirmed the browser. HBC then removed
ten test apps from SD. The browser retained HackMii Installer and YAWM
ModMii Edition.

This verifies one normal SD child return on the observed console. The HBC
protocol supplied no hash for the running channel. Exact WAD qualification,
direct upload behavior and watchdog expiry remain separate checks.

## Unattended runs

`tools/test_channel_wad_dolphin.py` does not start the Dolphin GUI by default.
Select an executable `dolphin-emu-nogui` with `--dolphin`, `DOLPHIN_NOGUI`, or
`PATH`. Its help must list the headless platform and the required command
options. The runner uses the headless platform. It does not treat GUI batch
mode as headless. A missing capability gives a blocked result before a NAND
copy or guest start. Supply a disposable source with `--nand`. The runner
does not select the normal Dolphin NAND.

See the [NoGUI build and qualification guide](dolphin-nogui.md). The
direct-DOL runner uses the same admission check. Use `--all` for its complete
plan (the Phase 2 baseline had 66 cases), or `--cases home-overlay-app-api settings-state` for the two
previous failures. NAND-backed cases require an explicit disposable `--nand`.
The settings group expands to six independently recorded guest cases.
SD tests use separate profiles. The runner never selects the normal NAND.
Use `--graphics-backend Metal` with the qualified macOS build. Confirm both
the PowerPC result code and required guest markers for a graphics pass.

### Boot an already installed title

Use `--installed-title` to boot an existing OHBC through Dolphin's
`--nand_title` option. The package is identity evidence only. This mode
does not use the WAD as a boot input, install it, sign it, or modify the
source NAND. Pass the exact packaged ELF and the independently recorded
WAD digest. Use a new output directory, an approved NAND donor and a
verified SD image for the settings case.

```sh
python3 -B tools/test_channel_wad_dolphin.py --installed-title \
  --verify-settings-restart --dolphin "$DOLPHIN_NOGUI" --work-dir "$WORK" \
  --wad "$WAD" --elf "$ELF" --expected-wad-sha256 "$WAD_SHA256" \
  --nand "$NAND_DONOR" --sd-image "$SD_FIXTURE" --host "$LOCAL_IPV4" \
  --output "$NEW_OUTPUT"
```

The settings run sends one input through a profile-local GameCube pipe
after the browser fade. It checks the new presented layout, the write
to the OHBC title data directory and exact saved XML. A second process
uses the same cloned NAND and SD state. It must show the saved layout.
Both processes must exit normally. LULZ and protected unrelated NAND
hashes must remain unchanged. This run does not qualify an uninstalled
package, the normal Rust release, real controller hardware, or
signature trust.

The startup-order check measures IOS, GX, XFB and first scanout with
the exact ELF. A listening port is not browser proof. A breakpoint hit
is not a complete frame. The attended legacy UI, self-load and recovery
paths still use the GUI screenshot hotkey and remain blocked for
unattended runs. The `--attended-gui` mode requires separate approval.
Do not relax signature or package checks to run a test.

### Check a child launched by the installed browser

For the retained diagnostic ELF, replace the settings arguments with
`--verify-child-return "$PROBE_DOL" --video-backend Metal`. Keep the same
package identity checks. Supply the clean SDK `hbc_return_probe` DOL with
its adjacent ELF and build manifest. The probe has no child graphics.

The runner uses only the pad in the disposable profile. It checks each
presented screen and the Return probe selection before it sends one A on
Load. It releases A only when the parent stops at its load entry. The
observed run checked the child's entry bytes, SD argument, _start, main
and exit-to-loader request. The emulator then stopped normally. The
runner did not see the return-stub entry or a returned OHBC session, so
this test returned failure. A successful child read or exit request is
not a return pass. Do not repeat confirmation after an uncertain handoff.

The SD launch check reads the last presented frame before it selects Load.
The current details screen starts on Load. Left selects Delete. A bounded
confirmation can stop the parent receiver. Do not resend the confirmation,
or send a release to a new process. The evidence must include a new session,
ordered guest handoff and a new rendered child frame. These checks do not
establish a return to the installed channel.

Pointer samples record the wire axes, changes to the guest position and the
last complete guest sample. A stationary pointer does not generate new
position events. The driver keeps the four-pixel positioning tolerance. It
allows full-range motion in 0.08 axis steps and four corrections. It checks
the last sample. Nine targets cover the browser center, corners and edge
midpoints. Run 640 and 852 widths separately. This is not a matched C test
or a measurement of other screens.

## Read-only review of retained two-boot evidence

Use a fresh output directory. This command never launches Dolphin, installs
a WAD, writes the profile, or retries an interrupted operation.

```sh
python3 tools/ohbc_qualification.py \
  --capture "$CAPTURE" --profile "$DISPOSABLE_PROFILE" \
  --package "$DEBUG_PACKAGE" --expected-wad-sha256 "$EXPECTED_SHA256" \
  --child "$CONTROLLED_CHILD_DOL" --output "$NEW_OUTPUT"
```

This review covers the two-app debug fixture, not a normal release or a
physical Wii. It checks the four files in the package manifest against
their lengths and digests. The expected WAD digest comes from a separate
build record. The installed OHBC TMD must specify IOS58, version 2561,
two local contents and boot index 1. A nonempty ticket must exist. The
review checks all local content lengths and SHA-1 digests, and compares
the boot SHA-256 with the packaged channel DOL. It does not read ticket
contents or establish signature trust.

The input logs are `dolphin-boot1.log` and `dolphin-boot2.log`. Keep the
`guest-boot1.log` and `guest-boot2.log` files too. A guest-only log can show
startup, but cannot prove process cleanup. Keep the actual
`settings-boot1.xml` after the first exit and before the second start.
The controlled change is list to grid with name sort. The verifier compares
the first boot's initial layout, the displayed change, the saved XML,
the newly started process's applied layout and scanout, and the final XML.

For full review, retain the following independently captured fields in
`observations.json`. Existing single-session probes do not generate the full
record. Missing fields stay unverified. Do not fill gaps with expected values.

* `baseline`, `boot1`, `boot2`: resolved `profile` and `sd` paths, plus
  `lulz_sha256` and `unrelated_sha256` from the same protected-tree inventory
  before, between and after the runs. The SD path is `Load/WiiSD.raw`.
* Each boot: `pid`, `start_ns`, `end_ns`, `console_sha256`, `exit_code`,
  `forced` and `open_test_ports` after cleanup. Use one clock. The processes
  must not overlap. Keep host signal and guest STM shutdown in each console log.
* First boot: `apps` lists the observed directories AlphaReturn and ZuluSecond.
  `details` is the fresh presented screen with AlphaReturn and Load selected.
  Use the validated HBCS screen fields, not a successful command exit alone.
* Child and return evidence in `boot1`: `child_sha256`, `child_entry_stop`,
  `loaded_entry_bytes` (first 16 bytes, hex), `loader_stub_stop`,
  `loader_stub_entry`, `loader_stub_config`, distinct positive `session` and
  `returned_session`, `return_inputs` (1 and b) and `return_screens` (fresh
  browser, Options and browser snapshots). Record the hash of the first
  persisted XML as `settings_sha256`.
* Preserve `error` and `cleanup_error` separately at the top level when present.

The output `result.json` identifies this as retained evidence. Every required
check must pass. A failed, blocked or skipped required check gives exit 1.
A receipt for a failed or incomplete capture does not replace the source logs.

### Explicit ES relaunch and ordinary return

The maintained installed runner accepts `--verify-es-relaunch PROBE_ELF`
and, optionally, `--es-relaunch-cycles 2`. Use the probe's linked ELF and
matching manifest, the exact retained diagnostic WAD/ELF pair, the expected
WAD SHA-256, and an authorized disposable NAND clone. This is not a
direct-DOL boot and does not install a new or unsigned title. Use the pinned
NoGUI executable and Metal; close no other running Dolphin session.

In the verified two-cycle test, each child ELF rendered its independent
frame, requested the installed OHBC title through ES, and restored HBC code
that was not present in the child. An actual breakpoint hit and matched
bytes at return-stub initialization prove fresh parent execution on each
return. Each new browser responded to its own Options/Back sequence.
A millisecond-derived service token can repeat across these boots; it is
not a session identity. The guest shut down cleanly and the protected
profile hashes agreed with their starting values.

The ordinary loader-stub path is a separate test. It reached a branch
to the unchanged legacy stub in stock Dolphin, but the emulator stopped
before observing the stub run or the browser return. The explicit ES test
does not qualify that path, the current normal-release WAD, or physical Wii.

### Current normal installed qualification

A passing direct-DOL acceptance check does not boot an installed channel.
It can check the app loader, production settings code, and the SD adapter.
It cannot establish the identity or permissions of the completed OHBC
installation. Use a matching normal package from a trusted source and
verify its identity before it enters the installed test.

The retained ordinary-return trace stops before the legacy guest stub runs
in stock Dolphin. Two diagnostic ES relaunches prove only that explicit
relaunch route. Neither a child exit request nor an open control port proves
that the ordinary route returned to a usable OHBC. Do not change signature
checks or substitute a diagnostic build for the normal release.
