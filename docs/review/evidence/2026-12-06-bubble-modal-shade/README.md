# Bubble squares behind modal dialogs

A translucent bubble should not leave a bright square behind an open dialog.
The bundled PNGs have transparent corners. In Rust, textures and the modal
shade were submitted at the same depth. GX still wrote depth on the textured
quad, including transparent pixels, and the later coplanar shade could
lose that depth test. The leaked square closely matched the unshaded
background, not a colored border in the bubble art.

Reborn places its background, bubbles and dialogs at separate depths
(`bubbles.c`, `gfx.c`). Rust already submits its 2D layers in back-to-front
order, so the normal HBC 2D frame now disables depth test and writes while
drawing. The existing copy and depth-clear settings are restored before
copying the framebuffer. The PNGs, animation, and input handling are unchanged.

The [result](result.json) compares four production DOL launches in headless
Dolphin 2609b. All use the same private SD fixture and one emulated A press
to enter App Details. The last 60 frames in each run were measured. The
[frame check](check_bubble_seams.py) looks outside the dialog for bright
rectangular top-left seams at least 14 pixels long on both edges, in
addition to visual inspection. Both baseline runs fail the seam check,
and both patched runs show round bubbles with no detected seam, with
XFB-to-texture both off and on. This does not establish physical Wii behavior.
