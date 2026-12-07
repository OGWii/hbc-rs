# Reborn full-screen fades

Reference: C Reborn `b6d3535`, `channel/channelapp/source/main.c`
(`refresh_theme`, startup immediately after `bootscreen_stop`, and the
exit path), `view.c:view_fade` and `widgets.c:widget_fade_gradient`.
The fade-in presents 31 levels of black, alpha 247 down to 7; the next
normal frame is undimmed. Fade-out presents 32 levels, alpha 8 up to
255. These are display frame counts, not wall-time deadlines.

Rust applies the startup mask above the entire scene, including the
cursor. Handoff fades the last completed display before quiescing GX.
An asynchronous theme replacement does not keep the display black while
work is pending: the transition begins only once the replacement
succeeds. A terminal GX presentation failure does not attempt more
fade frames or free a texture that still has in-flight GX reads.
The C dialog slide and the Rust HOME animation are separate transitions.

## Verification

- `cargo test --locked --lib black_fade_tests`: two tests passed, including
  the full-screen step endpoints and unchanged layout/input data.
- Normal candidate DOL SHA-256
  `129001724a411dcbe1831b862d02ccbcccddb3c11324c5d486ad6ae25bafb7c9`.
  In a private Dolphin 2609b software-rendered profile with a disposable
  SD theme fixture, startup presented 31 fade-in frames. A successful
  theme replacement presented 32 fade-out frames in 489 ms, then
  31 fade-in frames. The installed archive matched the synthetic fixture,
  and a 640×480 post-fade screenshot was captured. A subsequent requested
  system exit presented 32 fade-out frames in 579 ms before GX shutdown
  (CP control readback `0000`) and reset dispatch.
- To check the app handoff in a private Dolphin network/display session,
  pass `--expect-fade` to `tools/probe_app_launch_dolphin.py` with the stock
  DOL, a known-good child DOL, and the usual mtools/output arguments.
  The probe waits for startup fade and Wiiload Listening, then requires
  the 32-frame finish before transfer and the child's first scanout.
  One test where Wiiload remained Starting correctly refused launch without
  starting the fade. A separate normal-DOL run on the same candidate with
  an emulated GameCube controller profile and HBCI confirmation verified
  32 fade-out frames (556 ms), CP shutdown, then the 4 MiB fixture child's
  first scanout. See [the handoff result](evidence/2026-12-07-reborn-visuals/app-fade.json).

These were Dolphin checks, not tests on a physical Wii.
