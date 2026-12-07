# Wii browser follow-up

The physical report was from the normal app browser, not the Playground.
The pictured figure hugged the outside edge. Someone using the Wii
reported that the Remote connected in C but not Rust, and that browser B
froze. The cause of the exact physical freeze was not reproduced.

- Layout follows C's browser-side-space anchor and toward-list pose;
  Rust still reserves the wider list/grid and existing paging hit targets.
- Browser B opens the Mii picker using the same in-session data that draws
  the avatar. It never reads NAND on the input/render thread. If the
  worker has not finished, the screen shows a responsive status instead.
- GameCube and USB input are no longer discarded on WPAD initialization
  errors. Transient Wii Remote setup is retried without starving input;
  explicit errors use a longer retry interval.
- SDK uses existing registered Wii Remote identity from read-only BT.DINF.
  It avoids an unnecessary name lookup for known Remotes but still
  requires normal Bluetooth authentication and HID setup. A missing or
  malformed optional guest table no longer blocks startup and is not
  cleared. No registration data is disclosed, reset or rewritten at boot.

Dolphin 2609b used synthetic names, Mii database and disposable media.
The stock candidate's GameCube-only sessions verified two B/picker/
D-pad/Back cycles in both 4:3 and 16:9. Logs observed cache source,
a completed presented frame, continuing animation and no Remote
connection. The separate Remote session verified an actual emulated
HID connection, working IR and A+B/zoom/Back in the Playground. It is
not evidence an already paired physical controller now reconnects.

Reproduce under the workspace's isolated network/display wrapper using
`tools/probe_browser_mii_dolphin.py --require-cached-picker` (add `--wide`)
and `tools/probe_home_dev_dolphin.py --mii-carry`. The DOLs used for these
comparisons are identified by SHA-256 in the JSON records. Keep the Wii's
existing pairing intact for the first physical comparison.
