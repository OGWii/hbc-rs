# Authored Mii Playground parity follow-up

C reference: Reborn `b6d3535`, `channel/channelapp/source/miiplay.c` and
`avatar.c`, plus `sdk/mii/{miibody,miidraw,miifx}.c`.

## SD-only behavior

On the selected SD source, beside `sd:/mii/RFL_Res.dat`, the channel reads
the matching user-provided `maleBody.brres` or `femaleBody.brres`. For
the supported MDL0 and CHR0 layouts it builds the actual indexed shirt
and pants geometry, rigid NW4R joint palette and bind hierarchy. It
samples rotation, translation, and scale and attaches the native face
at the posed head joint, preserving the face's upright bind orientation.
It samples the optional environment texture on the body and uses C's
framing and 20-degree perspective. It does not execute submitted GX
display lists; the decoded polygons are drawn through trusted GX code.

The Moves tab starts with Stop and lists valid authored bank clips in
archive order, then the Rust-only Hop, Spin, Sway, Nod, and Bounce.
Loop flags and frame counts come from CHR0. Freeze preserves time, and
cross-fades interpolate whole joint rotations and hold the last frame
of outgoing one-shots. Unavailable or malformed assets fall back
without touching NAND, the database, or files already on the SD.

Optional paired `effect_nigaoe.breff` and `effect_nigaoe.breft` supply
bounded dust, talk, sneeze, sleep, landing, and avatar-change effects.
Supported texture formats and first-layer color/alpha/size tracks are
decoded into a bounded particle pass. Automatic facial cues follow
the authored animations; a selected face takes precedence.

## Verification limits

The fixture is original synthetic data, not a copy of Nintendo's
Mii Channel assets; the REFF, REFT, MDL0, CHR0, and Mii database fixture
files used for comparison contain no original Nintendo asset data.
Verified behaviors are not a pixel-exact retail result. C's full GX
material/shadow pass, some effect formats (including child emitters,
flipbooks, and complete blend/force curves) and console-specific timing
are not completely replicated. Original body and effect packs and
physical Wii controller behavior still need verification.

## Reproduce

Build the normal Rust DOL using the workspace's `./build-wii.sh`.
Generate the body fixture with `tools/make_mii_body_fixture.py` and
the effect pair with `tools/make_mii_fx_fixture.py --retail-names`;
`--curves` generates the variant with authored particle curves. Place
them under `mii/` in a disposable copy of the synthetic face-pack SD
fixture, using both body filenames so either Mii record selects it.
Use the synthetic Wii Mii database.

Under the private loopback-only Dolphin/display wrapper, run
`tools/probe_home_dev_dolphin.py` with `--mii-movements
--mii-motion-source authored`, or separately `--mii-carry`.
Use `--mii-motion-source invalid` on a bad BRRES card to check fallback.
All modes take `--dol`, `--out`, `--sd`, and `--mii`. To replay the
pinned C side, pass that C DOL and the same fixture paths to
`tools/probe_mii_playground_c_dolphin.py`. These probes create isolated
profiles and the source SD images are never written.
