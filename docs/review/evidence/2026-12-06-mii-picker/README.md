# Read-only Mii picker

Reborn opens its Mii picker from the browser avatar. The first Rust
implementation opens it from **Miis (B)** or the pointer. It uses themed
name tiles in the same five-column, three-row paging layout. It does not
draw the 3D avatar or the face previews.

The picker reads only the existing Wii Mii database on request. It checks
the file size, header and CRC, then displays the visible local slots. It
never writes the Mii database. Confirmation records the Reborn-compatible
`avatar_mii` creation ID in HBC settings. On an installed title the choice
uses the existing safe settings writer; if settings cannot be saved, the
choice stays available for the session and HBC says so.

## Evidence

- `tools/make_mii_picker_fixture.py` regenerates the pinned Reborn C test's
  exact synthetic 20-Mii database. The C test itself was not rerun.
- The same Rust DOL ran twice in headless 2609b Dolphin on Linux, using
  private copies of that synthetic database. Emulated input opened the
  picker, paged, selected **Mii 17**, then reopened on page two with Mii 17
  focused. The separate cancel run returned to the browser without choosing
  a Mii. Both database copies retained the source SHA-256.
- The host suite checked parsing and damaged input, rendered pointer hit
  targets, cancel, and serializing and reloading the selected ID. The
  standalone DOL probe verified the session-only path, **not** actual NAND
  settings persistence. The installed-channel save and real Wii are open.

For a local cloud rerun, pass the synthetic database as `HBC_MII_FIXTURE`
to the existing headless capture script. The select run used
`B WAIT D_RIGHT D_RIGHT D_RIGHT D_RIGHT D_RIGHT D_RIGHT A WAIT B B`;
the cancel run used `B WAIT B`. Compare the logged picker and choice
events and the captured frames, not the emulator's process exit alone.
