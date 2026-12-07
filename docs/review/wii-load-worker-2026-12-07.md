# SD application load worker

The menu no longer calls synchronous FAT open/read/close/ELF or DOL validation when
opening an SD application; it only submits and polls a worker. The first five
seconds with no progress can produce a notice. No FAT call is forcibly canceled:
the worker owns the file and reserved executable buffer until it returns and
closes. A late successful read cannot launch. The loader retains its exclusive
storage and developer-file gate until that worker result is joined.

This does not weaken executable validation, change launch arguments or IOS policy,
or demonstrate that a physical Wii's freeze was caused by storage. The normal build
does not inject stalls. A separate `launch-read-validation` build and
`tools/probe_app_launch_dolphin.py --expect-read-timeout` can exercise the timeout
and retry using the disposable synthetic launch fixture in the private Dolphin
network/display wrapper. The test opens the fixture, delays the first read with the
file still live, checks the failure before cleanup, then verifies the same SD
launch succeeds after close. Host tests cover driver errors, partial progress,
timeout and late-result discard.

Dolphin 2609b, read-only synthetic 4 MiB SD app: the timeout notice rendered
while the worker still held the file, with no validation, unmount or handoff.
After the worker closed it, the same SD app validated in 6.753 wall-clock seconds
and showed the child's first frame 1.041 seconds after handoff. The SD image hash
was unchanged. Timing reflects software rendering in the cloud, not hardware
throughput, and does not compare different transport batch sizes.
