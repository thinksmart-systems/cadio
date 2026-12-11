# An occurrence is a reference, not a copy

Assembly arrived as a model value persisted by a document command. This records that split,
and what it costs, because the obvious alternative — a part instance that carries its own
geometry — is the one most systems choose and the one that makes a bill of materials a thing
someone maintains instead of a thing computed.

`cadio_model::Occurrence` states what an occurrence *is* — a definition's identity, a
placement and a quantity, with its own refusals; the document persists it as a command record
(`doc.occurrence`), which is how it replays and diffs like anything else. The model owns the
meaning; the session owns where it sits; neither owns a copy of the geometry.

## Decision

**`doc.occurrence { definition, x, y, z, spin, tilt, roll, quantity }` is a document record.**

- The document is a typed command program (ADR 0005), so a record is how an occurrence
  persists, replays and diffs. No `Document` schema change, no text-format migration.
- The occurrence **shows** its definition's body placed. It owns no shape: the panel offers
  its placement rows and refuses to edit geometry through it, and a rebuild re-points every
  occurrence at the body its definition now shows.
- The bill of materials is therefore **computed**: occurrences aggregate by definition,
  quantities add up, volume and area come from `cadio_kernel::mass`. The rung's test is the
  one that matters — double the part's width and the total doubles, with no edit to any row.
- Deleting a definition that a surviving occurrence shows is refused by name. Deleting both
  in one call is one intent and is allowed.

## Why the record, and not a new document section

A `Document` section would change the persisted schema and the text format for something that
is, in the end, one more command — and a stored section invites the thing this design avoids:
per-instance geometry, which drifts from the definition and turns the bill into a maintained
list. The model type carries no geometry for the same reason: it names a definition and a
count, so there is nothing per instance to drift.

## What it costs

- **Nesting is stated, and flattened into the bill.** An occurrence may name a definition that
  is itself an occurrence: the bill of materials resolves the chain down to the definitions that
  carry a body and multiplies the counts on the way, so two sub-assemblies of three parts are one
  row of six. A rebinding that would close the chain back on itself is refused before it is kept,
  with the chain named. What nesting does **not** give is a collapsed tree: the tree keeps one row
  per placement.
- **One placement per occurrence.** A pattern of instances is several records, and a matrix
  would be a different record shape.
- **The tree shows one row per placement**, named with its quantity, rather than a single row
  with children.

Each of these is a refusal with words, not a silent limitation, and each can be lifted by a
later command without changing what an occurrence means.
