# HOME footer player lights

The footer previously treated a Wii Remote battery reading as player
presence. It now uses the same assigned slots as Controllers. A GameCube
pad, or another assigned controller with no reading, lights its slot
without a battery gauge. Wii Remote batteries follow their actual pad to
its logical roster slot.

Verified with 694 HBC host tests (one ignored) and Dolphin 2609b screenshot
color checks for GameCube by itself (P1 lit), and GameCube plus an emulated
Wii Remote (P1/P2 lit, P3/P4 dim, only P2 has a battery gauge). The
`probe_home_dev_dolphin.py --player-lights wired|mixed` modes use a synthetic
FAT32 SD, private profile and GameCube Z+Start to open HOME.
Normal DOL SHA-256:
`921692d6a877bc73c886a690a6470a02f7f7ab6a441acfd5228bac3b6ef19ac8`.
