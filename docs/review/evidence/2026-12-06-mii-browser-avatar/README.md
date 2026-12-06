# Browser Mii avatar

The Rust browser displays a selectable avatar to the left of the app list,
following pinned Reborn's `avatar.c`: prefer the saved creation ID, then the
first favorite, then the first valid Mii. A pointer click opens the picker.
Rust retains B and a fallback picker button when an avatar is unavailable.
The first storage worker loads the database read-only after the first frame.
It uses a larger stack to leave room for the NAND reader's aligned buffer,
and a missing or invalid database leaves the normal browser available.
No personal names or creation IDs are reported by the startup load event.

Host tests exercise saved/favorite/first priority, stale saved IDs, picker
cancel, and non-overlapping controls in 4:3 list/grid and 16:9 grid.
Linux Dolphin uses a synthetic 20-Mii database and three demo apps on a
read-only virtual SD card. The first Mii appears before opening the picker;
the next Mii replaces it after confirmation. A separate run omits the
database. See `result.json`. The ordinary DOL cannot persist settings in this
run; real Wii startup, installed NAND persistence, Reborn's native face art
and its idle animations remain unverified or outside this change.
