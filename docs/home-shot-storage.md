# HOME Shot and background SD work

HOME keeps a copy of the pre-overlay frame and writes it as a numbered
24-bit BMP under `sd:/screenshots/`. The optional backdrop texture is
separate: if its allocation fails, Shot can still use the frozen frame.

The browser normally joins completed icon, scan, and device workers. HOME
has its own frame loop; without servicing those completions, Shot can keep
reporting busy even after the worker has finished. HOME now lets optional
icon reads cancel cooperatively before reaping them and services completed
scan/device workers without scheduling new storage work. The SD ownership
gate still applies. If the active IOS operation is genuinely busy, Shot
asks the user to retry rather than writing concurrently.

Dolphin: `tools/probe_home_dev_dolphin.py --home-shot` runs the normal case
on a disposable writable SD image. With a test DOL built with
`launch-icon-cancel-validation`, `--home-shot-during-icon` opens HOME
while artwork is held, then verifies a successful Shot without reopening
HOME. Both cases read the BMP back and verify that an existing file was
not replaced. This does not verify a physical SD card.
