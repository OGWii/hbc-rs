# Reborn Wiiload version query

Pinned Reborn C `b6d3535` reads a complete 16-byte header and handles the
`HBCV` prefix before upload validation. It writes the build version as
plain ASCII followed by NUL, with no status or length prefix. Rust uses
its own Cargo package version, consistent with its `HBCS` status, and
keeps the existing local IPv4 subnet filter and socket deadlines.

The [Dolphin 2609b probe](result.json) exercised the normal DOL on a private
network with no uplink. `HBCV` with zero and with nonzero reserved bytes
each returned `30 2e 31 2e 30 00` (`0.1.0` plus NUL), then `HBCS` returned
a framed status with the same version and the receiver still listening.
This is a protocol check, not an upload, Internet, or physical Wii test.

To repeat, run the normal build in the isolated Dolphin capture session
and call `tools/probe_wiiload_version.py 10.0.1.30 OUTPUT.json` there.
