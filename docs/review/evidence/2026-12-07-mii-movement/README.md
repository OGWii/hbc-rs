# Mii Playground movements and SD clips

Reference: C Reborn `b6d3535`, `source/miiplay.c`, `source/avatar.c`,
and `sdk/mii/miibody.c`.

- Built-in fallback: Wave, Hop, Spin, Sway, Nod, Bounce, Walk, Run, Talk,
  Catnap, and Get Up. Freeze toggles without restarting the move; Icon
  is a centered live head without the body or a grab target.
- A+B tracks the original contact point, clamps the figure at the screen
  edges, and falls with the reference gravity. Low and high drops have
  separate landings. Host tests drive synthetic controller frames through
  normal input and check both display aspects. This private Dolphin profile
  recognized Wii Remote buttons but did not expose a valid IR pointer, so
  physical/emulated IR carry is not claimed.
- To opt into SD animation tracks, put your existing `maleBody.brres`
  and/or `femaleBody.brres` alongside `sd:/mii/RFL_Res.dat` and use SD as
  the app source. HBC reads them on mount/rescan or after installing the
  face pack. It does not write the files or extract content from NAND.
- Valid CHR0 v3 rotation tracks take priority for corresponding movements,
  including Wait, Greeting, Walk, Run, Talk, Catnap, Get Down, Wallow, and
  Slip when those clips exist. No SD clip is required. Missing or invalid
  files and unsupported clips leave built-ins available.
- This retargets supported rotations to Rust's existing body. It is not
  full MDL0 mesh, joint-chain, scaling/translation, animation-list, or
  particle parity. No original Nintendo file was available for this run.

For repeatable checks, `tools/make_mii_motion_fixture.py` creates an original
synthetic BRRES with a distinctive Run arm track. Start
`tools/probe_home_dev_dolphin.py --mii-movements --mii-motion-source sd`
under the private Dolphin network/display wrapper with a normal DOL, a
copy of an SD fixture containing the synthetic face pack and body files,
and the synthetic Mii database. The same probe can assert `builtin`
when those files are absent or `invalid` when they are corrupted.
The strictly separate `--mii-carry` probe requires working emulated IR.
