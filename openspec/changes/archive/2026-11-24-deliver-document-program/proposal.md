# Proposal

## Why

`docs/adr/0005-document-is-a-typed-command-program.md` decides that the document
is a typed command program, that its text form is the primary agent surface, and
that state and actions are different interfaces. `docs/adr/0006-text-for-state-calls-for-actions.md`
decides which capabilities belong in which medium and requires that an
agent-initiated change arrives as a reviewable patch.

None of that exists yet. The application keeps a document in memory, the headless
driver can replay a plan, and nothing can be saved, reopened, diffed or reviewed.
Until it can, every claim in `docs/product/vision.md` is a design intention: an
agent cannot read a part, a person cannot review a change, and a refusal
disappears when the process exits.

This change delivers the artifact, so that the shell's document, the driver's
plan and an agent's proposal are the same thing written down.

## What Changes

- Add a canonical, line-oriented, versioned text form for a document: metadata,
  an ordered program of typed commands, and a derived model report. A reader needs
  no session to understand it.
- Record, for each command, the entities its selection resolved to, so intent and
  result are both in the text and a filter's outcome is checkable.
- Regenerate the report on load from the stored program, stamped with the kernel
  version and capability closure that produced it; a report is never hand-edited
  and is discarded when its stamp no longer matches.
- Report a resolution drift: when a rebuild resolves a selection to a different
  entity set, that is a recorded change, not a silent replacement.
- Add identity-level diff: two documents differ by changed parameters, added and
  removed commands, changed resolutions, and recorded refusals, never by line
  position.
- Add a patch: the whole new document text plus that identity-level change list,
  bound to the version it was computed from. Applying is atomic, version-checked
  and idempotent; a mismatched base is refused rather than merged.
- Refuse to load unknown schema versions or unknown commands with a located error,
  instead of dropping what the reader does not understand.
- Wire save, open, replay and patch application into the application and the
  headless driver, and expose them as commands like any other capability.

## Impact

- New capability spec `document-program`. The command registry becomes the
  serialisation format, so a new command is reachable from the text, the driver
  and an agent without extra work.
- `cadio-model` gains document-level types; `cadio-app` gains persistence and the
  patch path. No new dependency: `serde` and `serde_json` are already workspace
  dependencies and the registry already speaks JSON.
- This change does not need the kernel: it can be built against the command set
  that exists today. It is independent of `deliver-precise-kernel`, and neither
  blocks the other.
- The fixture provider stays labelled wherever its data reaches a report.
