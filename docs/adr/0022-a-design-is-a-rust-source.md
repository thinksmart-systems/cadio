# A design is a Rust source, and a write-back writes one statement

A design needs a form a person can read, a reviewer can diff, an agent can edit and a
window can open. `docs/adr/0005-document-is-a-typed-command-program.md` gave the document a
program; this ADR gives the program an author. The author is a Rust crate: one function per
part, one statement per feature, each statement carrying the identity of what it declares.

## Context

Three placements were available for the authored form:

1. a **hand-written syntax** with its own parser, which is what `docs/adr/0007` delivered as
   verbs over the program;
2. a **typed Rust crate** that lowers to the same program;
3. **only the window**, with the program as the sole artifact.

The window cannot author a design alone: a part that exists only as clicks cannot be
reviewed or written by an agent. A hand-written syntax works and reached its limit at the
second job — the window has to write back into it, and a string-keyed surface makes every
insertion renumber what comes after it.

Rust brings three things the verb surface does not: units as types (a millimetre cannot be
added to an inch), typestate (a `Plate` is what `cut` accepts, so the refusal becomes a
compile error), and an identity the compiler and the window share without a second naming
scheme.

## Decision

**A design is a Rust crate. Its features lower to the document program.**

- One function per part returns a typed `Part`; one statement per feature, with the identity
  first: `.feature("usb", body_command(9.0, 3.0, 0.6, 0.6))`, or the same statement with a
  `cadio_model::commands::Command` when it states a profile, a fillet or a dimension. Parameters
  are typed values, so a length carries its unit from the constructor to the record.
- Lowering produces the records `docs/adr/0005` already defines, through the same command
  vocabulary the registry uses. `cadio-design` is a host: it depends on Model, Kernel and
  Exchange — the export entry reaches the writers — and no core crate depends on it
  (`docs/architecture.md`).
- The program text stays the persisted form. A saved design is the records; the Rust source
  is the authored form; identity joins the two.
- Units are in the values, and the project declares the document's unit once
  (`Cadio.toml`). A length written in another unit converts at construction, which is where
  the error is still a compile error.

## Identity comes from the source

**A feature's identity is the id written in the source, qualified by its part**:
`back_cover/shell`, `frame/usb`. The program renders that identity; the report, the check
result, a pick and a patch all quote it.

- Inserting a statement leaves every other identity unchanged, so an edit's diff is the
  edit. A sequence-derived identity would renumber what follows, which is the failure the
  retarget rule in `deliver-document-program` exists to catch.
- A part-qualified id composes with `docs/adr/0019-an-occurrence-is-a-reference.md`: an
  occurrence names a definition, and the definition's features keep their own ids.
- **The id is required.** `feature` takes it as its first argument, so a feature without one
  cannot be written: an agent, a person and the window all supply it, and the window writes
  one when it appends a statement. The id appears in the diff, where a person can rename it.
- **Ids are unique within a part.** Lowering scans the statements as they are made and refuses a
  duplicate when it runs, naming the line that had the id first and the line that repeats it;
  that is what also catches an id built at runtime — a loop's `format!("boss_{i}")` — or a part
  assembled from helper functions. Reading the whole function before any of it runs is the
  `#[part]` macro's work, which belongs to P6b's syntax ergonomics (`docs/roadmap.md`) and is not
  written yet: lowering is the contract, and a project that writes its parts without a macro is
  already correct.
- Two parts may each hold a `shell`, because the part qualifies the identity, and a part
  called twice is one definition referenced by two occurrences
  (`docs/adr/0019-an-occurrence-is-a-reference.md`), so reuse never repeats an identity.
- **A computed id is a function of the design's own values.** A loop names its items
  (`"nw"`, `"ne"`, …) or counts them, so the identity reads as `boss_nw` or `boss_2` and
  survives a rebuild. A timestamp or a random draw would make the identity depend on *when*
  the design was evaluated, which is what the rebuild-determinism gate — emit twice, compare
  the bytes — keeps out. A UUID answers "who is this, created once"; a feature id answers
  "which feature is this, derived every time", and only the first can afford randomness.
- **An id carries no `/`**, the character that separates the part from the feature.
- **Renaming an id declares a new identity**, recorded as a removal and an addition, so a
  review sees the identity change rather than a silent hand-over.

## A write-back writes one statement

The window edits the source in exactly three ways:

| The person does | The tool writes |
| --- | --- |
| add a feature | one `.feature(...)` statement after the part's last feature |
| change a value | the literal that carries it |
| remove a feature | the statement's removal |

An edit names the statement and, when a statement writes the same number twice, which of its
numbers it replaces: a picked face reports the index its number sits at, so "the top face" changes
`above` and leaves a `below` that reads the same alone.

Each is a range replacement on the parsed syntax tree, and the criterion is **one statement
changes, however many physical lines it occupies**. Measured on a sample design:
a literal replacement changes one line, an
append adds one line, a removal deletes one line; a value long enough to cross rustfmt's
width changes 4 lines and an over-wide appended statement changes 6 — and both stay inside
the statement they belong to. Parse is 0.83–1.06 ms, a write-back 39–88 µs, so the edit is
fast enough to be the interactive path.

**Formatting belongs to the repository.** The tool writes text that parses; `cargo fmt`, a
hook or an editor formats it. Because the file is kept formatted, formatting can only touch
the statement that changed — the invariant holds without the tool embedding a formatter or
tracking a rustfmt version.

A feature produced inside a loop is authored at the loop. The tool reports it with the loop's
location (`src/lib.rs:19`) and offers the loop as the edit target; every other statement of
the part stays editable. This is the general rule: an edit names the statement that owns the
change, and a statement the tool can render is one it can also quote back.

## The shell opens the program

The project's builder binary emits the program:

```text
cargo run -q --bin design -- emit      # records, from the source
cargo run -q --bin design -- check     # rules, fits, clearances, refusals
```

The shell invokes it as a subprocess and opens what it prints. There is no dynamic linking,
no ABI, and no second model: the window, the agent and the command line consume the same
records, which is what keeps one artifact authoritative. A hot emit measured 57–67 ms for a
minimal binary; the figure for a real design crate with the kernel linked is not measured
yet, and is the first number the delivery slice records.

## What this costs

- **The project builds with cargo.** A design is a crate, so its toolchain is the Rust
  toolchain. That is the price of the type checking, and it is a price this stack pays
  everywhere else already.
- **A statement the tool did not write, it may not rewrite.** Hand-written control flow,
  helper functions and generated features are authored by hand; the tool quotes their
  location and leaves them alone.
- **The source is the design, so the design is code.** Review is code review, and a
  review of the geometry's consequence needs the check's answer beside the diff — which is
  a call, not a file (`docs/adr/0023`).

## Consequences

- `docs/adr/0007` remains the record of the first authored surface; `docs/adr/0024` states
  that the verb surface is frozen and retires, because this one replaces it.
- The document format gains a record-level source location, which is a format version
  (`openspec/changes/deliver-typed-design-front-end`).
- `cadio-model` gains the command vocabulary the registry and the front end share, so one
  set of parameter types and one set of refusal words serve both.
- A test gates each property with an observable: identities survive an insertion, an edit
  touches one statement, and a feature from a loop is reported with its location.
