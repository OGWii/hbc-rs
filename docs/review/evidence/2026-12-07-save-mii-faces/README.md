# Save Mii faces on Rust HBC

HOME → HBC → **Save Mii faces** copies an existing authorized face pack
from `sd:/mii-import/RFL_Res.dat` to `sd:/mii/RFL_Res.dat` while SD is
the active volume. A valid file already at the destination is loaded
without rewriting it. This does not save the selected Mii or edit the
Mii database.

C Reborn's action sources the assets from protected Wii titles. This
port intentionally does not reproduce that access. It imports only the
face pack currently supported by the Rust renderer, not the optional
Mii Channel body and effects files, and ships no face assets.

The SD transaction checks the archive's size, indices and minimum
resource inventory. It reserves a new temporary name, checks the whole
file against a readback, and renames it without replacing an existing
destination. On uncertain publication it refuses to unlink files that
might share a chain. The staging file is never moved or deleted.

The separate FAT worker lets HOME keep drawing while the copy runs.
Other menu actions are held until the worker returns the volume.
The repeatable Dolphin scenarios are in
`tools/probe_home_dev_dolphin.py --save-faces`, with a user-supplied
fixture image. They use a writable disposable clone, not the source
image or a physical Wii. No archive bytes are included in these
evidence files.
