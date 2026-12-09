# The verb surface is frozen and retires in three phases

`docs/adr/0007-a-declarative-surface-over-the-program.md` added a written surface over the
document program, with a verb per command, units in the literals, and a closed verb set. It
proved the important part — a written part lowers to the same records a clicked part does —
and it reached its own limit: the window now writes back into the source, and a surface keyed
by `f1` renumbers everything after an insertion.

## Decision

**Freeze the verb surface, narrow its role, retire it.**

1. **Freeze.** The verb table stops growing. A new capability arrives in the Rust design
   source (`docs/adr/0022`), which is where the typed parameters, the units and the identity
   live.
2. **Narrow.** The text pane becomes a reader of the document program: records in, the same
   records out, with the report beside them. It stays useful for reading a part without a
   window, which is the job it was built for.
3. **Retire.** The verb parser and `doc.run` are removed in their own change, gated on the
   design source covering the same parts (done — see *Phase three has run* below). Retiring a surface is a removal, so it gets an
   explicit acceptance: every document in `fixtures/` opens and every test that used the
   verbs either uses the design source or asserts the record form.

Each phase is a change of its own; the freeze holds from now, and the later two follow the
design source's delivery.

**Where the phases actually landed.** They did not become three OpenSpec changes: all three ran as
tasks of `deliver-typed-design-front-end` (9.1 for the freeze, 9.2 for the retirement) on top of that change's delivery. The deviation is
recorded here rather than left to be inferred: the reason is that the freeze and the retirement
were both gated on that change's own design source, so a separate change would have had no content
of its own beyond a pointer. `openspec/changes/archive/2026-11-14-deliver-typed-design-front-end/tasks.md` 9.1 and 9.2
are the ledger entries that hold this decision.

## The migration is empty

The verb syntax was never a saved format. `doc.save` writes records, `doc.open` replays
records, and a written part becomes records as it runs. Every file on disk is already in the
surviving form, so retirement costs no conversion and breaks no stored document.

## What the surface taught, and what survives it

Three decisions from `docs/adr/0007` carry forward unchanged:

- **units in the literals** — a length carries its unit from the written value to the record,
  and the design source keeps it as a type (`mm(1.5)` is not a number);
- **a closed vocabulary** — an unknown word is an error that names the words that exist, and
  the Rust source gets the same property from the compiler;
- **the file is the program** — a written form normalises into records, and one artifact
  stays authoritative.

The one property that does not survive is the verb surface's own parameter names: in the
design source a parameter is a typed value, so the mapping table from written names to command
names retires with the parser.

## What this costs

- **Two forms exist while the design source lands.** A part can be written in verbs or in
  Rust during the overlap. The record format is shared, so the two never disagree about what
  was built; they disagree only about how it was said.
- **The pane loses its editing role** and keeps its reading role. A person who wants to
  change a part changes the source, or asks the window to write the statement.
- **A test that used a verb moves.** The verb tests become record tests or design-source
  tests, and the refusal words they assert stay the same, because the refusals come from the
  kernel and the command vocabulary, both of which survive.

## Consequences

- `docs/roadmap.md` carries the three phases in the product ladder, with the design source as
  the gate for the last one.
- `docs/architecture.md` names the design source as the authored form, and the document
  program as the persisted one.
- The verb surface is the last written syntax this project adds; the next authored form is a
  language a compiler already checks.

## Phase three has run

The parser is gone. `doc.run` and `doc.run_text` went with it, and `cadio-app/src/session/dsl.rs`
(764 lines) no longer exists. What replaces them is the reader the second phase described: the text
pane holds the record form `doc.save` writes, and `doc.load_text` (ctrl-enter) parses that text and
replays it into the document — records in, the same records out.

Two properties retire with the surface rather than moving, and the ADR records them as gone:

- **A statement's position is not its identity.** `doc.run` compared a statement's position and
  identity between two runs and said which statement had retargeted a selection. A record names its
  command and its own id, so there is no position to move; the retarget check, `Retry`, `Resolved`
  and the session's `resolution` are removed with it.
- **A wrong statement named its line.** A wrong record now names itself: reading a document whose
  record names a command this build does not have is refused with that record's name, and nothing
  is applied.

Every test that used a verb moved to the record form: the parts are built by command and the text
they assert is the text `doc.save` writes. The refusals those tests assert are unchanged, because
they come from the kernel and the command vocabulary, which survive.
