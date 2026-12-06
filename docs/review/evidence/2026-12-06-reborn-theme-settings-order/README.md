# Reborn theme and settings startup order

Reborn calls theme initialization from its early application startup and
loads settings later. Rust now reads and prepares the theme and its textures
before resolving settings. It then applies the theme and brings up controls.
Both NAND operations stay ahead of Wii Remote startup to avoid competing
with its IOS requests. This is an intentional difference from moving all
settings work after controls as in Reborn.

The existing settings policy is unchanged: a real error does not write
defaults; an absent settings file for a writable title can still create them.
Unwritable direct-DOL settings still use in-memory defaults. Theme errors
still fall back to built-in textures. The theme_resolved and settings_resolved
events mean a usable outcome was selected, not that a saved file was present.

## Verification

The existing video startup probe now requires, after GX, exactly
theme_resolved, settings_resolved, and controls_start before the first
scanout. The separate GX-conflict probe still expects no successful GX,
theme, settings, controls, or scanout milestones. The SD probe uses the
known-good C parent and a private emulated SD/NAND. The installed-channel
probe uses the matching verified WAD/ELF in a disposable Dolphin NAND.
No physical console, display fault, or NAND writes on hardware were tested.

For a repeat, use --verify-app-entry --verify-video-startup-order
--expected-startup-title direct with
tools/probe_hbc_reference_input_dolphin.py for the Rust SD child. For the
installed channel, use --verify-video-startup-order with
tools/test_channel_wad_dolphin.py. The SD breakpoint addresses in
result.json identify theme preparation, theme read, settings preparation,
and input initialization in the matching ELF. Do not reuse them after
rebuilding without comparing the new symbols.

Host tests confirm that first-run default creation follows theme preparation,
that either result remains visible when the other fails, and that HBCS records
theme timing before settings timing. The probe tests reject settings before
the theme and controls before settings. The SDK pin is 60fbf704.

The 602 host library tests and ten order-probe verifier tests passed.
Normal and diagnostic SD boots and the installed debug WAD each reached
scanout with the new sequence. The corrected normal SD trace stops at
the caller's actual WPAD enable call site: the earlier attempt targeted
an unused out-of-line input function and did not count as a probe pass.
Dolphin required forced termination after the verified startup stages;
this does not establish clean shutdown or watchdog recovery.
