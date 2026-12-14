# Local release identity and historical evidence

Use Python 3.9 or newer. Neither command contacts a console or changes files.
A successful command means the inspection or report ran. It does not qualify
a release, inspect a package, or establish that an app will boot.

## Check a regular HBC DOL

Preserve the SHA-256 of the SDK schema 3 build manifest in an independent
build record when selecting the original build. Supply that digest, not a
digest calculated from a manifest that arrived with an untrusted candidate.

```sh
python3 tools/hbc_release.py inspect app.dol \
    --manifest app.manifest.json --manifest-sha256 "$SAVED_MANIFEST_SHA256"
```

The defaults select this HBC checkout and its sibling `libogc-rs`. Use
`--source PATH --sdk PATH` for a selected isolated build. The command checks
the recorded source locations, Cargo origins, manifest digest and DOL bytes.
The pin covers the revisions, source digests, compiler, flags, features and
ELF identity. It does not compare your current edits with the original build,
verify a signature, or determine whether the selected features are suitable
for distribution. Keep machine-specific build manifests private.

## Import the 2026-12-14 YAWM evidence

Set `EVIDENCE` to the retained `authorized-ios-launch` report directory.
Supply the exact candidate SHA-256. Use `--kind wad` for a package digest;
no DOL result will transfer to an installed channel. The report does not
read or validate package contents.

```sh
python3 tools/hbc_release.py historical-report --kind dol \
    --sha256 "$CANDIDATE_SHA256" --evidence "$EVIDENCE"
```

Add `--markdown` for the human-readable version. The importer checks the
hashes of the reviewed report, logs, result and screenshot for each case.
A missing or altered required file makes its row `UNVERIFIED`. A different
candidate has no applicable historical results. Check `coverage` and
`open_cases`, not the process exit code. Existing HBC self-load, standalone
startup, retained IOS and actual IOS reload are separate tests.
