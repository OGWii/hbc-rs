# Optional horizontal edge paging

When enabled, Reborn's `browser_edge_step` turns a page at a horizontal
edge and keeps the row where possible. If the next page does not contain
that row, it selects its last app. The original C header and Rust passed
the same 27 [host vectors](../../../../tests/fixtures/reborn-browser-edges.tsv)
for list and grid layouts. Rust keeps its previous navigation when the
option is off; this does not claim parity with every Reborn Wrap rows
behavior, page transition animation, or pointer path.

Choose **Options → Edges: Page → Ok**. Back discards the pending change.
Rust reads and writes Reborn's numeric `edge_paging` key through its
existing settings codec. The host tests check the XML round-trip and the
controller's staged-versus-applied behavior.

```sh
python3 tools/check_reborn_browser_repeat.py /path/to/hbc-reborn
cargo test --lib edge_paging
```

The [Dolphin results](result.json) are from two private SD fixtures with
seven non-launching apps, using the same production Rust DOL. With the
option off, Down then Right and A opened details for Birch on page one.
After the option was enabled and confirmed through the emulated Options
screen, the same sequence opened details for Ginkgo on page two, the
corresponding second row. No app was run. The direct-DOL emulator runs
prove in-session navigation, not saving and reloading an installed
channel's NAND settings. Physical Wii input was not tested.
