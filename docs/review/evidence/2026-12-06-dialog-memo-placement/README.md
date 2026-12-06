# Reborn dialog memo placement

Reborn `dialogs.c` centers the text in About and message dialogs and
left-aligns application descriptions. Its `widget_memo` in `widgets.c`
adds a whole-line vertical offset for short memos. The Rust renderer now
uses those alignments and keeps only fully visible rows in its scroll
window. The change does not change pointer targets or confirmation defaults.

The [result](result.json) records three captures from separate Dolphin
profiles with the same synthetic app catalog. In the first two runs, input
opened an app, moved to Delete, and opened the confirmation without selecting
Yes. The confirmation message moved 76 pixels down and to the horizontal
center at 820×480. The two button regions and the header match pixel for
pixel, and No remains selected. The third run opened app details and
confirmed that the short placeholder description remains left-aligned and
is vertically centered. Test frames were inspected before measurement.

For the C host check, the `ot` and `cl` calculation was compiled directly
from the pinned `widget_memo` source with integer height, row height, and
line-count inputs. The seven C outputs match
`short_memo_offsets_match_reborn_whole_row_centering`. Rust renderer tests
also cover 4:3 and widescreen dialog geometry and the existing scroll limits.
This was not a matched C framebuffer comparison. Custom theme font behavior
and actual Wii display geometry remain to verify.
