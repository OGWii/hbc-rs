# Focused Mii 3D preview

The picker keeps the 2D thumbnails and shows one full-body model below them.
The same focus used for the highlighted tile selects the model. It uses
original geometry, the slot's appearance and body proportions, and the
existing GX path, with depth testing enabled only for the model batch.
No Mii records or render assets are written. The model needs no additional files.

This is not Reborn's Wii-native face geometry. Reborn's public-domain
[sdk/mii renderer](https://github.com/Monsterray/hbc-reborn/blob/b6d3535c8d98a2ec9aad5c66926db688ca6c0595/sdk/mii/README.md)
takes the Wii face shapes/textures from the user's own
`sd:/mii/RFL_Res.dat`. Its browser avatar is a separate parity gap. No native
assets are bundled, and the existing native-head metric remains unchanged.

Host coverage checks decoded height/build fields, mesh bounds and depth,
and focus/layout behavior at both logical widths. The Linux Dolphin check
boots the ordinary DOL with the synthetic 20-slot fixture, opens the picker,
moves focus on page one and then to page two. See `result.json`. Physical Wii
rendering and installed NAND settings persistence remain unverified.
