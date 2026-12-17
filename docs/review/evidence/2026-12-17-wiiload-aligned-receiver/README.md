# Wiiload compressed receive alignment, December 17, 2026

Normal HBC build from base `129889ead7873ac6dcd2a5ab8589dcf2e5437897` with
the aligned-reader changes and the SDK main at
`cc419acf24e8b41c0693d42ddcddd9cca1ad6ea5` on the test date. The SDK revision
identifies this build only; HBC builds against the sibling SDK checkout.

One bounded, 32-byte-aligned window holds compressed TCP payload fragments
and application arguments. zlib sees only the declared compressed bytes.
The stream size, argument limit, receive timeout, stop behavior, and
executable-validation boundary did not change. The shared raw receive and
header path retains its original fragment reads.

The host test reproduces the alignment failure with a direct fragment reader
and a required 32-byte buffer alignment and request size. The fixed reader
decodes an odd-length ordinary stream across multiple windows, restores the
exact argument bytes, and handles EOF and out-of-frame receive counts. The
final HBC library suite passed 979 tests and left one ignored.

In private headless Dolphin on the Mac, the production receiver read 4,107
compressed bytes, decoded 4,096 inert bytes, and read 24 argument bytes. The
next stage correctly returned `not_wii_app` because the inert bytes are not
an executable. The same listener became ready again. No application ran. No
physical Wii, channel installation, or return-to-loader test was performed.

The PowerPC stack receipt is a direct-call lower bound, not a worst-case or
interrupt measurement. See [Dolphin](dolphin-inert.json) and [stack](stack.json).
