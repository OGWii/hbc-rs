# HOME parity follow-up

Reference: C Reborn `b6d3535`, `source/home.c`, `sdk/hbc_agent/ov_ui.c`,
and `sdk/hbc_agent/overlay.c`. Later observations here supplement the
earlier [HOME evidence](../2026-12-07-home-dev/README.md).

- The stock DOL opened About and restarted the Wiiload listener. Fresh
  profiles verified dispatch of Exit to System Menu and Shutdown after
  cleanup. Dispatch does not prove a Wii Menu was installed or that physical
  power-off works. BootMii was unavailable in this profile.
- DEV opens five detail pages. Storage shows cached mounted capacity, not
  free space, without waiting for the FAT lock. USB uses the current IOS v5
  cache when available and says so when there is no cache. Some hardware
  fields from C intentionally remain omitted.
- Reset remotes restores output for idle connected remotes: current player
  LEDs, IR/report mode, and rumble off. It preserves pairing keys and in-flight
  HID commands. Dolphin does not verify physical output or reconnects.
- Explicit Sync clock uses a cooperative SNTP request to the
  [Cloudflare Time Service](https://developers.cloudflare.com/time-services/ntp/usage/).
  It changes only the HBC session clock. It neither writes the Wii RTC nor
  adjusts monotonic timers. The feature-only probe used a loopback peer to
  send a mismatched reply followed by a valid reply, then left a second
  request unanswered. No public time server was used in the probe.
- Protected Wii Mii asset export remains excluded. Safe SD import and native
  Mii face rendering were verified separately. Authored body, animation, and
  effect parity still require authentic optional assets.

Replay with `tools/probe_home_dev_dolphin.py` under the workspace's private
network/display wrapper, using a fresh `--out`, disposable `--sd`, synthetic
`--mii`, and a pinned `--dol` from `./build-wii.sh`. Run the default action/info
probe or use `--remote-reset`, `--hbc-actions`, `--hbc-exit system`, or
`--hbc-exit shutdown`. Use `--clock-sync` only with a separately compiled
`clock-sync-dolphin-probe` DOL. Neither the test profiles nor raw media need
to be shared.
