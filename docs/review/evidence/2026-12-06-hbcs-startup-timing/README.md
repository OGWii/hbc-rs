# HBCS startup timing on Dolphin

The default release Rust DOL from the source and SDK revisions in
[result.json](result.json) booted directly in Dolphin 2609a. The test used a
private copy of the NAND and no SD image. The local Reborn DOL passed the HBCS
and HBCL transport control in a separate copy of the same profile. Its hash
identifies the control binary; the control does not compare C stage durations.

Use the existing TCP harness:

```sh
python3 tools/test_remote_input_dolphin.py --reborn-startup-timing \
  --dolphin "$DOLPHIN" --dol "$RUST_DOL" --host "$HOST" \
  --nand "$NAND" --output "$NEW_RUN_DIRECTORY"
```

Run the C transport control with `--reborn-lastlog-empty`, the local Reborn
DOL, and a different output directory. The Rust test reads the entire HBCS
status body during readiness polling. The initial test used a header-only
probe and the subsequent connection reset; reading the full reply passed
twice without a production change.

The two TCP replies included all nine startup checkpoints in nondecreasing
order. The checkpoint values were unchanged as uptime advanced, and
`first_frame` was 700 ms. This is an emulator observation, not a Wii timing
target. The test did not execute app return or the HBReload/return stub.
