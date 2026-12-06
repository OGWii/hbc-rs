# Reborn startup: return target

Reborn `main_pre` installs the return code and sets the title from
`ES_GetTitleID`. If the current title is not OHBC and a caller stub is present,
Reborn keeps the caller stub. The old Rust startup copied its bundled code but
left the return configuration unchanged. Its installed OHBC boot left both
configuration words zero.

Rust now sets the configuration from the existing early ES lookup, before
ISFS and GX. A data directory failure cannot erase a title that ES resolved.
If ES cannot identify the title, Rust keeps a valid caller stub or writes zero
to both words. It does not use the development settings path as a title ID.
Rust checks the entry instruction in addition to the signature, keeps the
validated 5,216-byte code, and does not change the early watchdog or handoff
guards. Before this startup stage, a valid caller stub remains available;
Rust has not yet installed its own stub.

## Production probes in Dolphin 2609a

- The old and new OHBC debug WADs ran in private copies of the same NAND.
  `test_channel_wad_dolphin.py --verify-video-startup-order --verify-power-shutdown`
  read the stub at first draw. The old package failed the title check. The
  new one had `LOADKTHX` and `000100014f484243` and reached scanout.
- A second private WAD used the same Rust boot content and a different title,
  `0001000148434254`, made with the native WAD packer. The reference-input
  script verified the NAND boot content, launched the matching Rust DOL
  through the SD browser with `no_ios_reload`, and compared all 5,904 bytes
  of the return region at the DOL entry and its first draw. The bytes were
  unchanged and still pointed to the caller, not OHBC. The probe used
  `--reference-wad-title`, `--verify-return-stub-preserved`, and the
  first-draw address from the matching ELF. The emulated Power event also
  completed cleanly. This was a Rust caller and child; the Reborn C control
  with `HBReload` disabled did not reach the browser in this setup.
- The same private alternate WAD then started the Reborn `netlog_app` from
  SD with `no_ios_reload`. The debugger verified the exact child entry and
  `main`. The child exited without Dolphin's `HBReload` replacement. IOS
  launched the alternate title, the Rust browser reappeared, and Wiiload
  reached Listening again. The probe used the child `main` address as its
  breakpoint and compared the return region before letting the child exit.
- Uploading the same Reborn `netlog_app` through Wiiload used the normal IOS
  reload path. The child still requested the configured title and IOS
  selected its context, but a second PPC bootstrap, browser, and new Wiiload
  session were not observed. Title selection is not proof of a completed
  return. Repeating the SD test with only `no_ios_reload` removed reproduced
  the stall with the same WAD and child DOL. IOS selected the right title,
  but there was no new browser image; the debugger stopped at PC zero.
  This isolates the difference to the IOS-reload route in this test. It
  does not identify a physical Wii fault or justify disabling reloads.

The host suite with diagnostics and network debugging passed 605 tests.
The diagnostic PowerPC build check and the host return-stub tests passed.
No physical Wii behavior or watchdog recovery was verified.
