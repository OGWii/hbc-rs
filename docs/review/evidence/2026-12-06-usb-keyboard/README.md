# USB keyboard input

Pinned Reborn C `b6d3535c8d98a2ec9aad5c66926db688ca6c0595`
(`keymap.c`, `keyboard.c`, `controls.c`) treats a boot keyboard as
Wii Remote buttons. HBC now uses the existing libogc-rs USB HID owner
to select USB V5 boot keyboards and merge the same key aliases into
normal navigation. Print Screen supplies the screenshot button; like
Reborn it still requires the existing Z/network-init modifier. Keycodes
are not included in controller traces. The on-screen editor is
unchanged; C's key mapper does not implement arbitrary text entry.

The SDK shares discovery and live report ownership with USB controllers
rather than opening the same physical device in two managers. Interfaces
that also look like controllers remain on the normal controller path;
the keyboard path is for USB V5 boot devices. The existing USB manager's
descriptor setup is synchronous and remains subject to the startup USB
gate. Interrupt reports and directional cancellation are asynchronous.
The 200 ms handoff wait never treats a cancellation submission/reply as
proof the original interrupt report has returned. Both completions must
be observed before launch; a late IOS owner blocks app/system handoff
rather than risking a callback into overwritten HBC code.

The host HBC suite passed (594 tests with default features), and the SDK
boot decoder and V5 header standalone suites passed (1 and 13 tests).
The normal and guarded Wii release ELFs compiled. The isolated Linux
Dolphin guarded probe exercised the production report decoder and HBC
merge using synthetic reports for all twenty aliases and the screenshot
modifier. It did not exercise real enumeration, hardware interrupt
delivery, unplug/replug, or native IOS cancellation. No physical Wii
was used. Reproduce using `tools/verify_usb_keyboard.py` with the guarded
`emulator-acceptance` ELF and a headless Dolphin build.
