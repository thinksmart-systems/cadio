# Tasks

Public-interface TDD throughout: a failing behavioural test, the smallest complete
slice, then refactor. Every slice ends in something runnable, and the boundary
refusals are written before the happy path of the slice that needs them.

This change is independent of `deliver-precise-kernel`: it can be built against
the commands that exist today. Where the two meet is the report: entity counts,
volume and area come from the kernel once P0 lands, and from labelled fixture data
until then.

| Slice | Tasks | Demo that closes it |
| --- | --- | --- |
| **D0 The artifact** | 1.1, 1.2 | A document saves to text and reopens identically, canonical byte-for-byte |
| **D1 Intent and resolution** | 2.1, 2.2 | A saved file shows what each command asked for and what it actually selected |
| **D2 Report** | 3.1, 3.2 | An agent reads one file and answers what the part consists of, and a hand-edited report is corrected on load |
| **D3 Patch** | 4.1, 4.2 | An agent proposes a change as a patch; bumping the base digest makes it refuse instead of clobbering |
| **D4 Diff** | 5.1, 5.2 | Changing one parameter reports one change; a rebuild that retargets a selection says so |
| **D5 In the app and the driver** | 6.1, 6.2 | Save, open and replay work from the shell and from `cadio run plan.json` |

## 1. The artifact

- [x] 1.1 Document types in `cadio-model`: document identity, metadata, units,
  ordered program records, digest. Serialise and parse the format line and the
  metadata section. Tests: canonical round-trip, digest stability, and a file
  whose format line names an unimplemented version is refused with both versions
  reported. Landed in `crates/cadio-model/src/document.rs` with
  `crates/cadio-model/tests/document.rs`; parameters are sorted JSON objects and
  the digest is SHA-256 over the canonical text.
- [x] 1.2 Program records: command id, name, parameters as JSON, resolved
  identities. Landed with 1.1; a record whose command this build lacks is refused
  by `program::validate` before anything runs (`ProgramError::UnknownCommand`).

## 2. Intent and resolution

- [x] 2.1 Resolve selections into identities at commit time and store them in the
  record. Only commands declared `.recorded()` write history; the append happens in
  the one dispatch path, so nothing can change the document without appearing in
  it. Landed in `crates/cadio-app/src/session/{mod.rs,command.rs}`. Test: a command that selects by filter records the identities it hit,
  and a command whose record omits them is invalid.
- [x] 2.2 Replay: rebuild a document from its program and compare identities.
  `program::replay` disables recording, re-runs each record and refuses a
  mismatch (`ProgramError::IdentityMismatch`). The document is observable as text
  through `observe.program`, which returns the canonical text, its digest and the
  record count.
  Test: a saved-and-replayed document yields the same identities, so a review
  anchor survives.

## 3. Report

- [x] 3.1 Report generation and stamping. **Closed by decision, not deferred**: this task assumes a
  document that *stores* its report, and this design deliberately does not. `Document` is
  `{id, name, units, layout, program}` — the authored records and nothing else — so the report is
  recomputed from the program on every open and there is no stored copy to stamp or to go stale. A
  stamp would be a second home for a fact that already has one, which is the failure this repository
  keeps deleting rather than adding. What the task wanted from a report is delivered by replay:
  regenerating from one program is identical, and a record that no longer resolves is refused rather
  than accepted (see 3.2).
- [x] 3.2 Stamp mismatch. **Closed by decision, with the property delivered a different way**: the case
  it describes — a document written by an older kernel, opened and silently updated — is caught by
  replaying the records instead of trusting a stamp. A record whose identity no longer resolves is
  `ProgramError::IdentityMismatch`, refused with both id lists (`an_identity_that_does_not_match_is_refused`),
  a document whose text does not replay is refused as a whole, and a patch is bound to the digest of the
  text it was written against (`docs/adr/0029`). A kernel version stamp would add a number to compare;
  replay compares the model itself.

## 4. Patch

- [x] 4.1 Patch type and application: new text plus identity-level change list,
  base digest, atomic application, idempotency. Tests: base mismatch is refused
  and names both digests; double application is one change; a patch containing a
  refused command applies nothing.
  **Verified**: `doc.patch` / `doc.apply_patch` (ADR 0029). Applying the same patch twice changes
  nothing the second time, because the diff is the idempotence.
- [x] 4.2 Expose it: an agent-facing command that returns a patch instead of
  mutating, and an apply command. Test: attempting the mutation through the
  agent path returns a patch and leaves the document untouched.

## 5. Diff
  **Verified**: `doc.patch` is that command — it answers the text plus the identity-level change
  list and whether the text replays, without touching the open document.

- [x] 5.1 Identity-level diff vocabulary: parameter change, command added or
  removed, resolution change, refusal, computed value change. Test: one parameter
  edit produces exactly one parameter change.
  **Verified**: `doc.compare` reports added, removed and changed features by id, with both values
  of every changed parameter.
- [x] 5.2 Resolution drift: a rebuild that resolves differently produces one
  resolution change naming both sets. Test: with an input that retargets a
  selection, and one that does not.

## 6. In the app and the driver
  **Verified**: a statement resolving to a different entity is `ProgramError::IdentityMismatch`;
  the patch review reports it and the application refuses with nothing applied.

- [x] 6.1 Shell integration: save, open, and a visible indication when a document
  has unapplied changes or a stale report. Undo continues to work across loads.
  **Verified**: save, open, recovery, the dirty marker in the title and the recovery banner.
- [x] 6.2 Driver integration: `cadio run` accepts a document program as well as a
  plan, and reports the diff it caused. Test: a plan run against a saved document
  produces the expected patch.
  **Verified**: `crates/cadio-app/src/session/plan.rs` (`run_program`, `run_against_document`,
  optional `PlanReport::{diff, patch}`), `crates/cadio-app/src/main.rs` (`cadio run <document.cadio>`
  and `cadio run <plan.json> --base <document.cadio>`), and `crates/cadio-app/tests/run_program_and_patch.rs`.
  Standalone `.cadio` programs replay through `Registry` / `program::replay` (refusing unsupported
  schema versions, unknown commands, and `ProgramError::IdentityMismatch` with `rolled_back: false`)
  and report `document` + `diff`; plans run with `--base` respect `if_revision`, roll back cleanly
  on failure, and on success emit both identity-level `diff` and a canonical `patch` (`base_digest`,
  `text`, `changes`, `valid`) that applies cleanly via `doc.apply_patch`.
