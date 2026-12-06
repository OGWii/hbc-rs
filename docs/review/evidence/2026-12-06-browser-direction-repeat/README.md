# Browser direction repeat

Reborn's `browser_repeat_step` returns one move immediately, then another
after 400 ms, then one every 120 ms. A slow frame does not produce a burst;
release or multiple simultaneous directions reset the timer.

The host check compiles the original header at the pinned Reborn commit and
runs the same 25 [timing rows](../../../../tests/fixtures/reborn-browser-repeat.tsv)
as the Rust unit test. A separate Runtime test checks actual catalog movement
and verifies that holding Down does not scroll App Details.

```sh
python3 tools/check_reborn_browser_repeat.py /path/to/hbc-reborn
cargo test --lib browser_repeat
```

The [Dolphin result](result.json) records three runs with the same private
Amber/Birch/Cedar SD fixture, starting on Amber. A single emulated Down held
for 1.5 host seconds followed by A opened Birch before the change and Cedar
afterward. A short Down tap (0.22 host seconds) on the patched build opened
Birch. The two Birch title crops match. No apps were launched. The Dolphin
runs verify that held input reaches the browser; exact repeat timing comes
from the host tests, not the snapshots.

This change does not implement Reborn's optional horizontal edge-paging
setting, compare C and Rust Dolphin frame cadence, or verify physical input
hardware. Minus/Plus retain the separate Rust page-repeat behavior.
