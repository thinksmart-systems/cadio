# A feature keeps its parameters, not its snapshot

A feature is a command with parameters, and its body is computed from them. The
body is a cache, never the record. Without this a modeler can only add shapes: the
first time a person changes a dimension, there is nothing to recompute from, and
"parametric" becomes a word in a brochure.

## Context

The kernel builds a body from a profile and two limits. The document records the
command and its parameters as text (`docs/adr/0005`), and the shell shows the
resulting body. Two representations were possible in the session:

- keep the built body and forget how it was made;
- keep the parameters and rebuild the body when they change.

The first is smaller and makes editing impossible: a body is a result, not an
instruction, and reconstructing dimensions from a dumb solid is exactly the
feature-recognition problem we refuse to fake.

## Decision

**A feature stores the command that built it and that command's parameters.** The
body is derived and held as a cache.

- Editing a feature merges new parameters into the stored ones and rebuilds
  through the same command, so one editing path exists for creating and for
  changing.
- A rebuild is one undo step, like any other change, and it produces new entity
  identities from the same roles, which is what keeps a selection stable across an
  edit.
- A rebuild that the kernel refuses leaves the previous body in place and reports
  the reason; it never leaves a half-applied feature.
- Fixture features carry no command. They exist for the shell's own tests and are
  labelled as fixture everywhere they are observable, so the distinction cannot be
  lost by accident.
- The saved document records commands and parameters only. Bodies are recomputed on
  open, which is what a replay already does.

## Consequences

- The document and the session agree about what a part is: a program, not a pile of
  geometry.
- Editing needs a rebuild path per command, which is the honest cost: a command
  that cannot rebuild is a command that cannot be edited, and it must say so rather
  than silently ignore a changed parameter.
- Caching a body means a feature has two states that could disagree. That is why
  the cache is never written to the document and is always produced by the same
  rebuild function the document replay uses.
- A future incremental rebuild (`P2`) is a cache keyed on exactly this: the command
  and the identities its parameters refer to.

## Alternatives rejected

- **Store the body only.** No editing, no replay from text, and the document would
  depend on geometry surviving a round trip.
- **Store a mesh plus a bounding description.** Loses precision and cannot rebuild.
- **Infer parameters back from the body.** That is feature recognition, which is a
  separate capability with its own evidence, not an implementation detail.
