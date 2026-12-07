# Reborn visual behavior

Reference: pinned C Reborn `b6d3535`, `channel/channelapp/source/main.c`
and `avatar.c`, plus the corresponding SDK input and video code.

- Reborn fades from black over 31 presented steps before the browser becomes
  interactive. Its app and channel exits fade to black over 32 steps; a
  successful theme replacement also fades out and back in. Rust uses that
  alpha schedule over the whole frame. Failed preparation does not darken
  the display. A stalled storage worker does not hold a black transition.
- The browser avatar idles and reacts to pointer position. Rust advances the
  native Wait/Greeting clips when available and retains a procedural pose
  fallback for a valid face-only SD pack. The short blink and timed greeting
  run even when the pointer is not on the avatar.
- Mii swap dust is optional. It uses the three SD particle effects only after
  a distinct Mii has successfully drawn; opening the browser, opening the
  picker, or reselecting the previous Mii does not trigger it.
- The reference has no channel-level idle dimmer. Its 300-second controller
  timeout is not a display timer. No Wii configuration or dimming behavior
  is changed.
- The tests use independently generated geometry, effects and a synthetic
  Mii database in disposable Dolphin profiles. These verify the behavior,
  not visual identity with Nintendo assets or behavior on a physical Wii.

## Dolphin evidence

- [App handoff](app-fade.json) completed the fade, quiesced GX, and displayed
  the child's first frame.
- [With FX](swap-with-fx.json) and [without FX](swap-no-fx.json) each rendered
  the changed browser silhouette during idle and switched to the second
  synthetic Mii. The first Mii and reselecting the same Mii produced no dust;
  only the case with the SD effect files emitted smoke.
- Rebuild the generated face archive with `tools/make_mii_face_fixture.py`
  and the optional particles with `tools/make_mii_fx_fixture.py --retail-names`.
  Put the generated files under `mii/` on a disposable SD image, and use
  `tools/probe_home_dev_dolphin.py --mii-swap with-fx` or `--mii-swap no-fx`
  in the private Dolphin network/display wrapper with the synthetic Mii DB.
