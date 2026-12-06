# Reborn parity: Wii power button in Dolphin

Dolphin's first SIGTERM requests a guest power-off. The exact pre-fix Rust
DOL reached its first scanout but did not send IOS an STM power-off. Dolphin
needed a forced termination. Reborn C received the request, sent IOS an STM
power-off, and Dolphin exited zero.

Rust IOS startup already opened and armed the shared STM hook. The system
runtime registered its dispatcher in a separate unused slot, then opened
and closed a second STM descriptor. In Dolphin 2609a, closing that
descriptor deactivates the shared device and the event hook ignores the
button while the device is inactive. See Dolphin's tagged STM.cpp and
Device.cpp:
https://github.com/dolphin-emu/dolphin/blob/2609a/Source/Core/Core/IOS/STM/STM.cpp
https://github.com/dolphin-emu/dolphin/blob/2609a/Source/Core/Core/IOS/Device.cpp

The SDK now uses the shared register_event_handler API and removes the
second open/close. The STM callback pointer is published atomically. HBC
still defers power-off to its main loop and keeps the existing cleanup
checks. The HBC trace records when the main loop receives the actual
power request. No power or cleanup guard was bypassed.

## Probe

Use --verify-app-entry --verify-power-shutdown with
tools/probe_hbc_reference_input_dolphin.py, the known-good Reborn C
parent, and a staged child app. Rust startup options can also verify first
scanout. For the installed-channel DOL, use --verify-video-startup-order
--verify-power-shutdown with tools/test_channel_wad_dolphin.py and a
matching debug WAD/ELF. The runner sends its normal first SIGTERM and
requires a guest STM power-off after it, followed by host exit code zero.
A prior guest power-off, a host-only exit, a crash, and a forced stop
cannot count as a pass. The installed probe also requires the HBC main
loop power marker before the guest power-off.

Reborn C and the fixed normal SD, diagnostic SD, and installed debug WAD
all exited without force. The three Rust variants logged HBC power request
delivery before the STM shutdown. The Rust host suite passed 602 tests;
11 startup probe verifier tests and the Dolphin debugger and parity tests
passed. The Wii and GameCube SDK target checks passed. SDK unit tests in
PowerPC-only crates were not run as host tests. This checks Dolphin's
virtual Wii Power button and guest response, not physical shutdown, the
physical Reset button, or execution of the return stub.
