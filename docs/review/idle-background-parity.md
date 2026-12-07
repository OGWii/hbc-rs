# Idle background parity with C Reborn

Baseline HBC `c8d6882271f16c5ca1b1926904d91100fc2c223b`; C Reborn
`b6d3535c8d98a2ec9aad5c66926db688ca6c0595`. Runtime SDK source matches
`25a2f7b96c069414d4ee05f9cd649b8cd61b0cc7` (local socket-probe logging
does not affect HBC). No SDK production changes.

- C `source/bubbles.c::bubble_update_count` fills all newly needed parent
  bubbles immediately at the count refresh; it removes only one every six
  updates. Rust had incorrectly applied the gradual behavior to both
  directions. The former acceptance test expected five rather than twenty
  parent bubbles after a four-to-twenty refresh. A host test now covers both
  directions, including the six-update decay cadence.
- C keeps its bubbles and drawing entries in persistent buffers. The Rust
  main loop previously built a temporary drawable list and cloned it into
  the frame before translating each item to a command. The normal renderer
  now reuses one drawable buffer and queues commands directly. Existing
  owned frame APIs and their behavior remain available. This does not
  assert that everything in the HBC render path is allocation-free.
- The 20,000-frame host test checks stable drawable storage and the same
  command stream. 682 Rust tests passed (one ignored) and 114 Python
  tests passed. The guarded `background-animation-api` verified count
  growth, retained buffer, and popup behavior in Dolphin. Guarded DOL SHA:
  `2a2948d9ca49920ac6077a9e8d984e622c4bfd027bd1b999854457d5b5aeefd6`.
- No screen dimming was added: the pinned C app has a five-minute Wii Remote
  idle timeout but no idle display dimmer. The physical blackout remains
  unverified. No changes were made to production watchdog behavior.

The exact normal DOL remained in its browser for 92.1 seconds without
controller input. It reported the synthetic SD app and continued listening
on private loopback. Two late pixel captures differed at 6,894 pixels, and
no graphics or retrace timeout was logged. DOL SHA:
`4c8750499540aa6f3d5f24c554f8ae09c94bd70e9596a8118e9a3592637ee150`.

To rerun, use `tools/probe_hbc_idle_dolphin.py --dol BOOT.dol --out NEW-DIR
--sd SYNTHETIC.raw --mii SYNTHETIC.dat --mii-swap no-fx` within the
existing private Dolphin launcher. Here the final flag selects a profile
without emulated Wii Remote input; the test does not swap a Mii.
