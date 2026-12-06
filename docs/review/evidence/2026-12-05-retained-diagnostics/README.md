# Positive retained diagnostics: pinned C and Rust in Dolphin

The Rust side used the guarded `emulator-acceptance` binary in a private
Dolphin NoGUI profile. The harness placed a valid synthetic v2 crash block
(including a checked `WAY1` extension) and an HBCL record in their documented
guest memory slots before startup. No real app was crashed. The acceptance case
then ran the production record readers, HBCS JSON serializer, HBCL body
builder, and crash-clear predicate and operation.

The C side compiled the checksum, diagnostic serializers, and HBCL/HBCC
branches pulled from the pinned Reborn revision
`b6d3535c8d98a2ec9aad5c66926db688ca6c0595` on the host. The fixture bridge
decodes the same big-endian test bytes into the reference C structures;
it does not execute C startup, NAND, or TCP paths.

[Results](result.json):

- The positive `crash` and `lastlog` fields matched, including sanitized app
  names, both stack-frame addresses, and `way_out: "es_launch"`.
- The HBCL body matched byte for byte, including a NUL and a non-UTF-8 byte
  in the untouched log payload. Clearing the crash twice left the log intact
  on both paths.
- Rust consumed the 208-byte crash block and exactly the first 64 bytes of
  the log record, leaving the rest unchanged. It distinguished a versioned
  Rust HBCC envelope from the legacy clear without issuing its command.
- These are not on-wire or physical Wii results. The default cloud Dolphin
  guest networking reported an unassigned fallback address (`10.0.1.30`)
  and the production Rust Wiiload listener could not bind it. This check
  leaves the matched TCP round trip and physical reload handoff open.

To repeat, build the repository's `emulator-acceptance` PowerPC ELF with
`--features emulator-acceptance --bin emulator-acceptance`, then run:

```sh
python3 tools/verify_retained_diagnostics.py \
  --dolphin /path/to/dolphin-emu-nogui \
  --elf /path/to/emulator-acceptance \
  --reborn /path/to/pinned/reborn-checkout \
  --sdk-root /path/to/libogc-rs \
  --output /path/to/new-output-directory
```

The runner converts the selected ELF to a DOL via the SDK tool and never
uploads it. It requires a Dolphin NoGUI build with headless rendering and its
guest debugger enabled, plus a host C compiler and ELF `nm`.
