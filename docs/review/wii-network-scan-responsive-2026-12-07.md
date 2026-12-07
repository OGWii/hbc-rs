# Keep HBC responsive while scanning for Wi-Fi

On the real Wii, selecting Scan Networks froze the menu. That path had
been waiting on the render thread for both Wiiload shutdown and every
wireless IOS request (driver lock, open, scan, close, unlock). Source review
does not establish which call stalled on the console.

Run the same stop, scan, restart transaction on one worker. A second
network operation or app handoff cannot take ownership while the worker
is live. After eight seconds the UI reports a slow scan without cancelling
the underlying IOS work or releasing its stack and buffers. Receiver
recovery is reported only if a restart was submitted. Saved network
settings, the radio protocol, and networking at startup are unchanged.

Run `tools/probe_home_dev_dolphin.py --network-scan normal` against the
standard DOL under the private network/display wrapper, and
`--network-scan delayed` against a separate DOL with
`network-scan-probe-delay`. The test profile is synthetic, and no real
wireless hardware is reachable. The delayed build lets the regression
probe check a presented waiting frame and input to the menu before the
driver operation returns. The normal build handled two consecutive scan
requests and restored Wiiload after each rejected synthetic scan result.
Do not use the delayed build as the normal DOL.

The radio scan on the physical Wii, startup connection delay, and earlier
idle black screen are separate and remain unverified.
