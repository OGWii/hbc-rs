# Installed OHBC qualification

## Unattended runs

`tools/test_channel_wad_dolphin.py` does not start the Dolphin GUI by default.
Select an executable `dolphin-emu-nogui` with `--dolphin`, `DOLPHIN_NOGUI`, or
`PATH`. Its help must list the headless platform and the required command
options. The runner uses the headless platform. It does not treat GUI batch
mode as headless. A missing capability gives a blocked result before a NAND
copy or guest start. Supply a disposable source with `--nand`. The runner
does not select the normal Dolphin NAND.

The direct-DOL production acceptance runner uses the same NoGUI admission.
NAND-backed cases require an explicit disposable Wii directory with `--nand`.
The runner does not fall back to the normal Dolphin profile.


The installed startup check requires `--host` for the local browser input test.
It checks the exact ELF, runtime and IOS entry points, title return stub, GX
rendering, XFB copy, observed scanout, browser, Options, then Back. It does
not infer usability from a listening port. A symbol lookup is not a breakpoint
hit. A breakpoint hit is not a complete frame.

The UI, self-load, return and recovery paths use GUI screenshot hotkeys.
They are blocked in unattended mode. The separate `--attended-gui` option
requires an interactive terminal and can take focus. Never use it for an
unattended test. Do not relax signature or package checks to run a test.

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
