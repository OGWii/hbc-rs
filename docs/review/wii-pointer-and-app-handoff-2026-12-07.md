# Wii Remote pointer and SD app handoff

On the same Wii and SD card, C Reborn displayed the Wii Remote pointer
and started the selected app. Rust paired the Remote but drew no pointer,
and froze after Load. The earlier idle failure did not recur in this run.

- The sibling SDK now applies the requested report format after each Wii
  Remote handshake, rather than waiting for an accessory change. A bare
  Remote needs its IR camera set up too. Subsequent status replies set the
  report type without recursively requesting another status.
- The loader now installs the classic libogc cache-sync syscall vector after
  shutdown and before branching to the app, matching C Reborn's
  `channel/channelapp/source/loader_reloc.c` at `b6d3535`. This supports
  apps that use the syscall before their own runtime installs handlers.
  Executable validation and the launch IOS policy are unchanged.

## Verification scope

Use `tools/probe_home_dev_dolphin.py --wii-ir` with one synthetic browser
entry, a synthetic Mii database, and the private Dolphin display/network
wrapper. It checks that the on-screen finger appears, moves between two
locations, and disappears when the emulated bare Remote loses IR.
The previous DOL connected but did not reach the pointer-ready event.

`tools/probe_app_launch_dolphin.py --early-syscall --verify-legacy-vector --bytes 4194304` uses a
disposable read-only SD image and runs a synthetic child that issues a
cache-sync syscall before its usual entry. The child checks all 11 handler
words first; the stock DOL failed that check and the patched DOL reached
the child's first frame. Without the exact-vector check both DOLs can
launch the synthetic child in Dolphin. This tests the
no-IOS-reload route. The bare Dolphin profile cannot test a normal IOS
reload because it has no installed preferred Wii IOS title. Neither result
identifies the cause of the original physical freeze.

Retest the actual app and Remote on the same console and card before
closing the hardware report. Keep the working pairing; no NAND or
SD contents need to be changed to check the pointer.
