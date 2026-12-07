# FAT32 Load and console buttons

The old “Storage is still busy” message meant the executable worker did not
start within eight seconds. It did not report an executable parse failure.
A queued local launch now takes priority over deferred Options remounts and
new Wiiload developer-file requests. Current device work keeps its ownership.
If the request expires, HBC reports what it was waiting for rather than
launching late. The idle browser also gives the lower-priority Wiiload
initializer a short worker slice while it is starting.

A latched front-button request now stops queued launches and cooperatively
cancels active app reads. A result that has already completed is discarded if
exit was requested. Existing writes are not interrupted. Wiiload teardown on
system exit is bounded, and both Power and Reset are reported from the render
loop separately from the final system dispatch.

Locked HBC host tests: 696 passed, one ignored. On Dolphin 2609b using a
synthetic FAT32 card and wired pad, the app launched and its child drew a
frame. In a separate run an emulated console Power event arrived during the
app read and HBC shut down without transferring to the app. The attempted
emulated Reset hotkey did not produce a guest reset marker, so physical
Reset behavior remains unverified. Private-emulator Wiiload listened; this
does not establish reachability from a physical Mac/Wii pair.

Normal DOL SHA-256:
`df4ca22fda42c9c1d028266a9b06e242cfab426dd4b73fd0bc7e9210defd0e93`.
