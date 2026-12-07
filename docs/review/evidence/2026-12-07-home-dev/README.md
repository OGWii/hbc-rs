# HOME > DEV compared against C Reborn

Reference: C Reborn `b6d3535`, `sdk/hbc_agent/ov_ui.c` (DEV Actions and Info)
and `sdk/hbc_agent/overlay.c` (pause, controller reset and clock). Scope is the
channel's own HOME menu, not the optional overlay in a launched application.
The latter retains its existing opt-in callback contract.

- Actions uses Reborn's two-column order. HBC cannot restart a child app from
  the browser; that button remains disabled. Save uses the existing title-data
  persistence checks. Pause shows the undimmed, frozen browser; input wakes it
  without also performing an action, and HOME closes the overlay.
- Log shows a bounded local tail of the HBC/SDK report stream. The previous
  report output remains installed as the downstream sink. This does not enable
  log forwarding or claim to collect arbitrary application stdout.
- Reset remotes drains each connected remote's local input-report queue and
  switches off rumble. It does **not** discard unacknowledged HID commands,
  rewrite remote links/keys, or force C's LED/IR reinitialization.
- Sync clock refreshes the validated Wii RTC sample and preserves ongoing
  monotonic timers. The UI explicitly says it does not contact a time server.
  C's SNTP correction and persistent RTC write are not ported.
- Info has all five detail pages. Rust reports the available live state
  without running a synchronous FAT free-space scan, reading console serial
  data, or opening new IOS USB/network handles from HOME. As a result, the
  status rows are not yet a field-for-field match.
- Dolphin is not evidence for real Wii RTC writes, Bluetooth output recovery,
  or the reported green screen. The separate debugger-enabled run made only
  read-only status queries on port 2828. HBCS queried the receiver on 4299.
  Both used a private loopback network with no physical Wii, uploads, or
  internet traffic.

Host: run the workspace's `./test-host.sh`. The HBC tests cover both tabs,
all five subpages, Back/focus restoration, disabled Restart, action dispatch,
Pause/resume, clock formatting, and bounded log text. The Dolphin UI probe is
`tools/probe_home_dev_dolphin.py`. Run it under a private Dolphin
network/display wrapper with `--dol`, `--out`, `--sd`, and `--mii`
pointing to the selected DOL, a new output folder, a synthetic SD fixture, and
a synthetic Mii database. Use `--debugger` only for the separate
debugger-enabled build. The two runs do not share emulator profiles or
write to the source SD fixture.
