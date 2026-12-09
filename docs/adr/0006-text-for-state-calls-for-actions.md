# Text for state, calls for actions

`docs/adr/0005-document-is-a-typed-command-program.md` separates the two things an
agent interacts with: state, which persists and is read as text, and actions,
which are typed calls into a live session. It leaves open which medium a given
capability belongs to, and that choice is permanent in practice: a capability
placed in the wrong medium either loses reviewability or gains an authority
problem.

This ADR records the classification rule, the placements it produces, and the
four patterns that cover most future capabilities.

## The discriminators

Five questions decide the medium. They are ordered: the first one that applies
wins, because authority and liveness cannot be argued away by convenience.

1. **Does the capability need something only the live or changing world knows
   right now?** A pixel under the cursor, a file on this disk, an inventory
   lookup, an authorization. → a call. Text cannot dereference.
2. **Does it cross an authority boundary?** Writing outside the document,
   publishing, installing, spending, granting a capability. → a call. An
   authority event must be one auditable event with one granter.
3. **Is it a description of a desired end state, referring to other described
   things?** A part, its features, its assembly structure, its requirements.
   → text. Composition, naming and reuse are what text is for.
4. **Is it a rule rather than an operation?** A minimum wall thickness, a draft
   angle, a tolerance, a process constraint. → text, evaluated into the report.
   A rule that lives in a tool call is a rule nobody can review.
5. **Is the answer larger than the question?** An inventory, a report, a mesh, a
   diff. → a file the caller reads at the depth it needs, not a tool result that
   burns the caller's context.

Note what is *not* a discriminator: whether something is awkward to express in
text. Awkward syntax is fixable; reviewability lost to a tool call is not.

## Placements

| Capability | Medium | Why |
| --- | --- | --- |
| Part construction, booleans, fillets, sweeps | text | Desired state, composed, reviewed |
| Parameters, tolerances, materials, per-part data | text | Values with units, diffed |
| Assembly structure, occurrences, placement, quantities | text | A bill of materials is a fold over it |
| Suppression, rollback to a named state | text | Changes what the document evaluates to |
| Design rules, manufacturing contracts, inspection requirements | text | Rules belong to the part, and must be reviewable |
| Named views, saved camera positions | text | Persisted intent, not a live camera |
| Pick, hover, hit-test at a point | call | Only the session knows what is under the cursor |
| Camera, zoom, framing, panel layout | call | Ephemeral, non-deterministic, pointless to persist |
| Preview of an uncommitted operation | call | Deliberately not persisted |
| Ad-hoc measurement and clearance queries | call | A small answer about the live model |
| Capability inventory and refusal reasons | call | Describes the running system, not the document |
| Catalog lookups, file discovery, authorization | call | External world, changes without notice |
| Batch evaluation, corpus runs, publishing artifacts | call | Side effects, and a long-running authority event |
| Validation and DFM checks | text declares, evaluation answers | The rule is state; the result lands in the report |
| Parameter sweeps, variant generation, conditional design | text | The caller's control flow belongs in the document, not in its turn-taking |

## Four patterns

Most capabilities follow one of these, and each resolves an ambiguity in the
table above:

- **Resolve, then pin.** Something fetched from a changing world is resolved by a
  call and then written into the document as a reference with a version. The
  lookup is an action; the pinned result is state (a standard part, a catalog
  entry, a vendor document).
- **Declare, evaluate, report.** A requirement is text. Running it is
  evaluation. The answer is in the report. No call is needed to *ask*; a call may
  be needed to *trigger*, and the trigger is not the answer.
- **Sweep, execute.** A loop over variants is text. Each evaluation is a call.
  The caller's control flow stays in the document, where it can be reviewed, and
  the expensive part stays behind the call boundary.
- **Pick, identify, patch.** A live pick yields an action result; the identity in
  it is what a document change can reference. The pick is never the record; the
  identity is.

## The patch rule

An agent-initiated mutation returns a **patch**, and applying it is a separate,
explicit step:

- the patch is the same text the document would contain after the change, so it
  is reviewable before it exists;
- applying is atomic, recorded, and idempotent — applying the same patch twice is
  one change, not two;
- a mutation that cannot be expressed as a patch is refused, because it could not
  be reviewed or replayed (see `0005`, crossing rule 1).

Interactive use is unaffected: a click applies immediately, because the person
making it is the one reviewing it.

## Consequences

- The product needs a patch format, a dry-run mode and a report regeneration
  step. The first two make agent mutation safe; the third keeps the report from
  drifting.
- A capability added later must be classified before it is implemented. A tool
  call that changes the document, or a text form that performs an authority
  event, is a defect in the shape, not a shortcut.
- The action surface stays small: it holds what cannot be text, so it can be
  versioned, audited and refused without dragging a document along.
- The document stays complete: a reader never needs a session to understand a
  part, which is what makes offline review, diffing and replay possible.

## Alternatives rejected

- **Tool calls for everything.** Loses diff and review, and holds the document in
  the caller's memory.
- **Text for everything.** Cannot express a pick, a camera or an authorization,
  and turns every external fact into a stale copy.
- **Both, unrestricted.** Two write paths to one document, so two truths and no
  way to say which one is behind.
- **Classifying by convenience.** "It is easier to add a call than add syntax"
  always wins in the short term and always ends with a state surface nobody can
  reproduce.
