# Native Mii rendering checkpoint

Reference: public-domain C Reborn `b6d3535`, `sdk/mii/miidraw.c`
and `channel/channelapp/source/avatar.c`.

## Scope

- Rust reads the user's `sd:/mii/RFL_Res.dat` when SD supplies the app
  catalog. A missing, malformed, or unsupported resource leaves the
  ordinary stylized fallback. It does not change IOS permissions, extract
  assets from any NAND title, or write to the Mii database or SD card.
- Native face geometry, hair and mirrored parts, nose, cap, glasses,
  eyebrows, eyes, lips and expression masks go through the existing Rust
  GX renderer. Rust uses Reborn's built-in fallback body proportions and
  lathed geometry, plus its own pose control. Native drawing is used in
  the browser, the picker preview and thumbnails, and the playground.
  The picker keeps one visible page cached and prepares at most one native
  thumbnail per frame. While a tile is pending, its stylized fallback stays
  visible and clickable.
- Out of this checkpoint: the optional `maleBody.brres` /
  `femaleBody.brres` skinning and authored animation tracks, particle
  effect files, exact C camera/idle choreography, and real Wii validation.
  No licensed assets are included in the source, DOL, or evidence files.

## Verification

- `./test-host.sh`: 630 Rust tests and 114 Python tests. Default testing
  covers rejected archive ranges, texture bounds and primitive indices.
- With a privately supplied RFL resource and Mii 01 from the synthetic
  fixture, run
  `HBC_MII_REFERENCE_RFL=... HBC_MII_REFERENCE_RAW=... cargo test --locked --lib mii_native -- --include-ignored`.
  The raw Mii is the exact 74 bytes of slot 0 in the generated synthetic
  database, following its four-byte header. CRC-16/XMODEM values match
  pinned Reborn's host `make_mask` for all seven expressions at both
  64x64 and 128x128. That compares the linear RGBA output before GX upload,
  not full-screen pixels or hardware timing.
- The normal DOL was tested in headless Dolphin 2609b, using a synthetic
  Mii database and two cloned, disposable SD cards. Use
  `tools/probe_home_dev_dolphin.py --native-mii` inside the workspace's
  private Dolphin network/display wrapper for the successful path: browser
  avatar, playground expression change, both pages of native picker
  thumbnails, and a separately focused preview.
  The malformed-resource probe reused `--hbc-menu` and verified that
  the native resource was rejected and the fallback remained interactive.
