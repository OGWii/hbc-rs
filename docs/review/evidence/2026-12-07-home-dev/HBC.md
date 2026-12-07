# HOME > HBC and Mii playground

Against C Reborn `b6d3535`: the HBC panel retains its three status rows and
seven buttons, in their reference order. About, BootMii, exit, shutdown and
network restart use the existing HBC handlers. BootMii stays disabled when
it is unavailable. Save Mii faces is deliberately disabled: it would require
access HBC does not have to another title's protected content. The Rust port
does not modify IOS permissions or include Nintendo's assets.

The playground uses the same original Rust Mii mesh as the browser and
picker. It uses the selected browser avatar, or the existing avatar
selection fallback, with Moves, Poses and Faces, paging, size controls and a
pointer A+B grab/drop. Settings are not changed. Active Wiiload checks
continue while the playground is up. This is not an exact port of the C
renderer or the native body-animation library. Only the Rust procedural
move set and expressions are available.

The isolated Dolphin profile has a synthetic Mii database and disposable
SD image. No installed-title or real Wii claim is made. The HBC panel, the
initial playground, selection of Wave and Faces, and returning to the app
browser are covered with the `--hbc-menu` mode of
`tools/probe_home_dev_dolphin.py`. Host checks cover the disabled export,
action routing, page and size bounds, retained face/pose state, and physical
A+B / Back handling through synthetic input frames.
