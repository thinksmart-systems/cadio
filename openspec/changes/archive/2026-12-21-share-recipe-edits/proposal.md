## Why

An authored machining step and an inspector edit can both write the same radius. If a step uses an implicit target, merging the records can silently lose one author's dimension or move it to another plate.

## What Changes

Move target resolution and the fields written by drilling, rod union and inspector edits into shared model semantics. Resolve a dynamic target from the preceding program, refusing an unproven identity. Compare authored expressions before rebuilding the candidate.

## Impact

- Affected specs: document-program
- Affected code: cadio-model command vocabulary and merge, cadio-app replay and recipe edits
