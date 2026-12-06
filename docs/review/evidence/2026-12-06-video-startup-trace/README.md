# Startup VI checkpoints

Base app `95330100f2bf2b9bbfbbdb202d8d67252997cadd`; sibling SDK based on
`631e3eaaaf3dd7008d9eab77c62b009b54504cc2` with deferred blanking.
Dolphin 2609b ran these captures with OpenGL software rendering, private profiles,
a synthetic Mii database and a disposable SD fixture. The diagnostic and probe
runs used CPU framebuffer readback. No physical Wii was used.

| Artifact | SHA-256 | Result |
| --- | --- | --- |
| Normal HBC | `b2ef1b028877763a83257580627bf1ecf1c51aae8f2f8cb2852e295aefe35499` | [Browser and SD listing](normal-capture.txt) |
| Startup diagnostic | `5f1d526dc8aeef4b9e9d6dec73916553830c828bcf71cfc901805c462492e533` | [CPU screen, IOS, GX scanout, browser and SD listing](diagnostic-final.txt) |
| Dolphin-only VI latch probe | `e7de6cc015e07845e83797295e21ae67250e2ed3f3c8e82c3d2ac5cda36748e9` | [Latch checks passed and browser opened](probe-final.txt) |

The normal build keeps the original IOS ordering. The diagnostic's readouts
record VI registers and framebuffer addresses across that build's deliberately
different startup order. Neither trace establishes the physical black-screen cause.

Use the locked normal build for ordinary HBC. Use
`--no-default-features --features startup-diagnostics` with the same Wii target
to build the diagnostic, or `startup-vi-latch-probe` instead for the Dolphin-only
test. Look for `HBC_VI_LATCH v=1 passed=true` and
`name=startup_scanout retrace=observed` in the Dolphin OSReport log.
