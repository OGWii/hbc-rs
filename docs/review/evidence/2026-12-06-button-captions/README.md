# Centered HBC button captions

Reborn sets the caption at the midpoint of the button, centers its text
width, and uses half the rasterized capital M height to set its baseline
(`widget_button_set_caption` in `widgets.c`, `FA_EM_CENTERED` in `font.c`).
Rust replaces guessed character widths used for positioning and fixed
vertical offsets with the same two anchors. Theme font selection, focus art,
and button hit targets are unchanged. Bitmap text uses its own glyph height.

The [before-and-after result](result.json) uses the same private SD fixture,
default theme, and single emulated A press into App Details in Dolphin
2609b. In the 820×480 captures the three captions move up 8–8.5 pixels, and
their measured centers end up within one pixel of the button centers. The
title, description, and the measured button edges match pixel for pixel.
Host tests cover button art and hit target centers at both logical aspect
ratios, compact geometry, bitmap fallback, and capital M metrics. Custom
theme visuals and physical Wii output were not verified.
