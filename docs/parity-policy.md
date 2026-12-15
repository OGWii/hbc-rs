# HBC Rust parity policy

The authoritative functional reference is HBC Reborn (`C-sources/hbc-reborn`, pinned at `b6d3535c8d98a2ec9aad5c66926db688ca6c0595`).
The Rust port must preserve all original functionality, compatibility, user interaction, visual behavior, and supported workflows.
Do not remove or disable Rust extensions to simplify parity work.

For unattended Dolphin runs, verify NoGUI with an isolated profile first.
Use the [NoGUI guide](dolphin-nogui.md) to distinguish CPU execution, GX
output, a captured frame, and input. Do not infer a graphics pass from a
zero return code when the guest log reports a failed assertion. A matched
capture must use equivalent fixtures and viewports. A review of paired pixels
does not prove that every displayed UI state or dynamic region matches.

## Approved difference categories

Only four categories of behavioral difference are permitted in [`config/parity-ledger.csv`](../config/parity-ledger.csv).
A missing feature is never a safety difference or an exclusion.

### 1. Safety improvements (`safety_difference`)

Rust may differ from C to prevent a concrete hazard (malformed header, out-of-bounds read/write, path traversal, integer overflow, allocation failure, device removal, or unverified partial write).
Every `safety_difference` record must document in `justification` and `next_step`:

- Original C behavior and identified hazard.
- Actual Rust behavior and user-visible difference.
- Supported alternative behavior and evidence that legitimate operations still work.
- Named regression test (`regression=pass` once verified).

### 2. Bug fixes (`bug_fix`)

Rust may fix confirmed C defects rather than reproducing C bugs.
Every `bug_fix` record must document:

- Original C defect and C source reference (`c_ref`).
- Reproduction conditions or independent fixture evidence.
- Expected correct behavior, Rust source reference (`rust_ref`), and compatibility impact.
- Named regression test (`regression=pass` with real test evidence).

### 3. DRY implementations (`dry_equivalent`)

Rust may consolidate equivalent functionality into shared SDK crates (`libogc-rs`) or shared HBC modules.
Each `dry_equivalent` record must identify the HBC caller (`rust_ref`), shared SDK owner (`sdk_ref` and `=> sdk:` anchor), equivalent inputs/outputs, error and cleanup ownership, and applicable runtime tests.

### 4. Added features (`extension`)

Rust preserves existing extra capabilities that do not exist in C HBC Reborn (for example: exFAT SD/USB, Wi-Fi profile editor, wireless scan, Joy-Con/extended Bluetooth controllers, `HBCI`/`HBCC` control protocols, EFB UI snapshots, and development diagnostics).
Each `extension` record must carry a stable ID, description, production implementation anchor, regression coverage showing original C workflows are not broken, and hardware verification requirements where applicable.

## Authoritative ledger schema

State definitions live in [`tools/parity.py`](../tools/parity.py) and [`tools/parity_evidence.py`](../tools/parity_evidence.py).
The [ledger](../config/parity-ledger.csv) maps those states to individual behavior contracts.
Generated Markdown reports under [`docs/generated/`](generated/parity-summary.md) are derived deterministically from the ledger, evidence, inventories and source trees; do not maintain duplicate status counts by hand.

### Implementation coverage (`coverage`)

- `implemented`: Complete Rust implementation for the behavior contract. Source review and verification dimensions remain tracked separately.
- `partial`: Rust behavior exists, with known gaps or incomplete contract paths recorded in `next_step`.
- `open`: Behavior is not yet implemented or source comparison remains open.
- `blocked`: Implementation or verification is stopped by an explicit external/technical prerequisite recorded in `justification` and `next_step`.
- `out_of_scope`: Excluded from the running HBC application parity target (requires `review=excluded` and an explicit `justification`).

### Behavioral classification (`classification`)

One or more semicolon-separated values from:
`matched`, `safety_difference`, `bug_fix`, `dry_equivalent`, `extension`, `unresolved_difference`.

- `matched` cannot be combined with `extension` or `unresolved_difference`.
- `implemented` records cannot carry `unresolved_difference`.
- `scope:` C references must include `extension` (or `safety_difference`/`dry_equivalent`) and cannot carry `matched`.

### Source review (`review`)

`not_reviewed`, `source_reviewed`, `needs_followup`, `excluded`.

### Independent verification dimensions

Seven orthogonal dimensions track evidence without conflation:
`host`, `ppc_compile`, `ppc_link`, `dolphin`, `c_rust_compare`, `wii`, `regression`.

Each dimension uses one of:
`pass`, `fail`, `pending`, `blocked`, `not_applicable`.

- A passing host test never proves PowerPC compilation or runtime execution.
- A passing Dolphin run never implies physical Wii verification (`wii=pass` requires physical Wii evidence, never Dolphin JSON).
- Target-only runtime passes (`dolphin=pass` or `wii=pass`) require `ppc_compile=pass` and `ppc_link=pass`.

### Reading the evidence index

The [evidence index](generated/parity-evidence.csv) has one row per contract and evidence token, or a placeholder for a contract without evidence. It is not a count of independent tests. A single case can exercise several contracts; a contract can require several cases. The scope of a pass is the named check, not every path in the implementation.

- `implementation_sha256` and `implementation_sdk_sha256` identify the current implementation inputs. They exclude generated reports and build output. The C column identifies the pinned reference.
- Evidence revisions, execution time, binary hash, run and build IDs describe the **recorded run**, never an assumed current checkout. A matching binary hash can link an archived run to its sibling build manifest. `revision_source` shows where each revision came from. Missing facts are `unknown`; an archive date is not an execution timestamp.
- `history:docs/review/evidence/.../result.json#case` preserves an old operation and its return code. An aggregate without a case describes only the report. `history:docs/...md` is a review reference, not execution. Cleanup and case outcomes are independent: an old case can have passed before a forced shutdown.
- Historical entries require retesting for **that evidence** to support a current claim. They cannot turn a dimension green or erase a newer, separately verified result. Leave `evidence_revision` blank for historical-only rows. Keep unsupported claims pending, not failed. When retiring a current claim, reference the old result JSON and case, not its registry.

For example, the [inherited acceptance result](review/evidence/2026-12-15-inherited-acceptance/result.json) preserves 22 successful cases and two failures. Its per-contract observations distinguish what the HOME and settings tests actually reached from the remaining unexecuted checks. A later host reproduction does not change those Dolphin outcomes.

### Recording current results

Separate tokens with semicolons. Each `pass` or `fail` needs its own dimension prefix and a named case in a reviewed registry, for example:
`host:docs/review/evidence/2026-12-15-parity-host/acceptance_contracts/run.json#settings_fixture_saves_exact_bytes_and_reloads_the_selected_directory`.

1. Set `evidence_revision` to `hbc:<40-hex> sdk:<40-hex> reborn:<40-hex>` for this implementation. Source and SDK input digests must match the tested trees. Retest changed inputs. Documentation-only commits do not change those digests.
2. A [v1 registry](review/evidence/2026-12-15-parity-host/acceptance_contracts/run.json) names a sibling [result](review/evidence/2026-12-15-parity-host/acceptance_contracts/result.json) by filename and SHA-256. Both agree on run, build, platform and binary SHA-256. The registry lists expected cases and the specific contract IDs and dimensions checked by each. A source anchor, test name alone, or file path alone cannot establish execution.
3. Results require a timezone-aware execution timestamp, a complete run, verified cleanup, one integer operation result per expected case and consistent success flags. A skipped, blocked, missing or duplicated case is not a pass. Do not infer a pass from a failed overall run. Keep raw logs and binaries in the local reporting area. Publish only reviewed, portable evidence with no console identifiers, credentials or machine paths.
4. Use `host:` for exact Rust test outcomes. Use `regression:` separately only for cases explicitly scoped to that regression. For `ppc_compile:` and `ppc_link:`, record separate PowerPC operations on the same build. A `dolphin:` or `wii:` pass must identify that linked build and its own runtime case. Set `physical_wii_tested` to false for Dolphin and true only for a physical run. A `c_rust:` comparison needs the pinned C revision, the C and Rust artifacts, the two actual output hashes and the comparator. The current registry supports `sha256-equal` for exact comparisons only. Successful independent launches are not a comparison.

### Reproducing the host checks

From the HBC checkout, use a **new** output directory. A prior run supplies only the reviewed mapping, never the outcome:

```sh
python3 -B tools/record_parity_host.py \
  --plan docs/review/evidence/2026-12-15-parity-host \
  --output "$TMPDIR/new-host-run"
```

A new JSON plan maps Cargo test targets (`lib` or integration target name) to exact test names, then contract IDs, then `["host"]` or `["host","regression"]`. Review the assertions before adding a contract. The runner builds the selected test executable offline, executes each exact filter separately, checks one non-ignored outcome and records the executable hash. It does not run Dolphin.

To propose new ledger rows, use an output directory under `docs/review/evidence/` and add `--candidate "$TMPDIR/new-ledger.csv"`. Review and merge that candidate separately. Existing evidence and the active ledger are never overwritten by the runner. Review any change to the evidence mapping before accepting a current pass.

Regenerate and validate the API inventory before the parity reports:

```sh
python3 -B tools/api_inventory.py refresh
python3 -B tools/api_inventory.py check
python3 -B tools/parity.py refresh
python3 -B tools/parity.py check
python3 -B -m unittest discover -s tools -p test_parity.py
```

Stale API records in the summary count broken ledger-to-inventory links. Checking the complete compiler extract is a separate step. A source-level test or probe association is not execution evidence for an SDK API.

When a tool-only commit follows a tested application revision, record the
PowerPC receipt from the exact clean checkout that produced the DOL and ELF.
Do not replace the build's revision with the current branch name. The ledger
can retain the result while the application and SDK input digests are
unchanged. If either digest changes, repeat applicable cases or move the
result to history before marking the contract current.

Keep a composite run's observations separate: the full guest suite can pass
without every ledger contract running. A synthetic SDK test, a C control,
a compiler-resolved alias, a rendering-command test, and a latched frame
each prove different facts.
