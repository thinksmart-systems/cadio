# A patch is the text the document would leave behind

An agent edits a document, and so does a person. If the agent's change arrives as a mutation, the two
can interleave in ways nobody reviewed: a number changes underneath a person, an identity is reused,
a document is half-applied when a command refuses in the middle. `docs/adr/0006` already states the
pattern for state and actions — text for state, a call for an action — and a patch is where the two
meet: the state a change would produce, reviewable before it is the state.

## Decision

**A patch is the document text the change would leave.** Applying it is opening that text.

- `doc.patch { path }` reviews one: it parses the file, names the identity-level changes
  (`added`, `removed`, `changed` with the parameter and both values), and says whether the text
  replays. Nothing is applied, so a review costs nothing to throw away.
- `doc.apply_patch { path }` applies it in one step: the text is replayed into a session of its own
  and that session replaces the open one only when the replay is whole. A patch that refuses leaves
  the open document byte for byte as it was — atomicity falls out of replaying elsewhere first.
- **Idempotence is the diff.** Applying the same patch twice leaves the same text, so the second
  review finds nothing to change. There is no patch id to track and no journal to keep.
- **Drift is reported, not merged.** A patch is written against a version. If one of its statements
  resolves to a different entity than the open document's — the same id now naming another kind of
  statement, or a recorded creation the replay does not reproduce — the review lists it and the
  application refuses with nothing applied. Two people editing different parts of one document is
  the case this does not solve; it says so instead of choosing silently.

## What this costs

- **The text is the unit.** A patch carries no per-change application, so a change cannot be
  accepted over a document that has moved on: all of it or none of it.
- **The change list is by record.** The document keeps an edit as its own record (`doc.set_params`),
  so four clicks are four added records; a value that differs in place between two texts is the
  `changed` class. A reader who wants the meaning rather than the records reads `doc.compare`, which
  folds the appended records back onto the feature they changed.
- **Unsaved work is not replaced behind a person's back.** The same rule as opening: a dirty
  document refuses unless the call says `discard`.
