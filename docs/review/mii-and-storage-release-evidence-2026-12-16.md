# Mii SDK and storage qualification, 2026-12-16

## Shared Mii SDK

The revised SDK probe passed 24 checks in Dolphin, including 17 Mii
checks. Those checks cover synthetic records, the synthetic database,
recovery from either modeled Wii Remote storage block, and resource
bounds. Probe DOL SHA-256:
`376332fbecb0aed7a053a1915e8acfe466d03641c082401a8ea491aa21112da0`.

Five HBC Dolphin cases passed: native model, picker, playground, avatar,
and missing resources. Acceptance DOL SHA-256:
`dcad7b3c4b4a65df2f9c29e75b113bc197aaf052fc985d126121bdbbdb2ad051`.
A host comparison used an approved graphics resource and synthetic
records. These checks do not establish complete original Mii database
import, asset parity, blink timing, physical GX, or physical Wii Remote
storage. No personal Mii records were used for these checks.

## Front SD write protection

The physical FAT comparison reported 13 writable entries before the
card check and 13 read-only entries after restart. The app remained
readable. A single 17-byte ordinary HBC file write to a new test path
returned `EROFS`. The target and temporary file remained absent, and
the root and apps directory lists did not change. This tests HBC FAT
write protection, not a raw SD write or FAT application rollback.

## Deferred exFAT transaction candidate

A separate candidate rejected a tampered signature and installed a new
signed app on the physical exFAT card. Its update stopped with a generic
storage error. All five original fixture files matched after the card
was moved to the Mac. This does not show that automatic rollback ran.

On the locked exFAT card, the signed installer rejected its destination
before confirmation. The existing apps remained readable and no target
or staging folder appeared. The generic error does not independently
identify the lock as the cause. Same-card unlocked comparison and
physical update and rollback remain open. The signed/exFAT transaction
implementation is held from this merge; the new features remain outside
the C parity comparison.

## Host receipt refresh

Reran 320 named host checks across 11 Rust test targets using the reviewed
contract map. The recorder accepted the linked HBC and SDK source revisions
and recorded their digests in each result. Older host receipts remain in
the ledger as historical evidence, not current hardware or Dolphin results.
