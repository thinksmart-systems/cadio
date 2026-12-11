# A declarative surface over the program, from the first document

Modelling has to be writable, not only clickable. A part that exists as text can
be reviewed, diffed, generated and read by an agent; a part that exists only as a
sequence of clicks cannot. So the declarative syntax exists from the first
document rather than after the modeler is finished.

The decision is *where* it lives, because there are three ways to add one and only
one of them keeps a single source of truth.

## Context

`docs/adr/0005-document-is-a-typed-command-program.md` already decided that the
saved artifact is an ordered program of typed commands with resolved identities.
The ribbon writes records into it; `observe.program` reads it back out;
`doc.save` writes it; `doc.open` replays it.

A declarative language can therefore be three different things:

1. a **second runtime** with its own evaluator, model and save format;
2. a **host language embedding** — TypeScript in a JS engine, or a Rust subset
   compiled at edit time;
3. a **syntax over the program** — a way of writing the same records by hand.

## Decision

The declarative surface is a **syntax over the program**, and it lands with the
first document.

- Each verb lowers to exactly one registered command, with a declared mapping from
  written parameter names to the command's parameters. `box w: 2mm h: 3mm l: 4mm`
  becomes one `doc.create_body` record; nothing else happens.
- There is no evaluator of its own: the surface parsed and then called the registry, so
  a written part went through the same availability rules, the same refusals and the same
  recording as a clicked one. The surface has since retired (`docs/adr/0024`); the surviving
  written form is the record text, and it reads through the same registry too.
- **Units are in the literals.** `25.4mm`, `1in` and `2` in a millimetre document
  are one length, converted at parse time. This is the cheapest engineering error
  to prevent and the one a text format can prevent outright.
- **A closed verb set.** An unknown verb or parameter is an error with a line
  number that names the verbs that exist. A language that silently ignores what it
  does not understand is worse than no language.
- **The file stays the program.** Written text lowers to records and the records
  are what is saved. Normalising on save means one artifact, one diff, one replay,
  and no question about which of two forms is authoritative.
- **Nothing bypasses the kernel's closure.** A verb exists only where a command
  exists; the capability matrix applies exactly as it does to a click.
- **A verb that names an entity names it by identity.** `hole on: f1` and
  `suppress on: f1` carry the identity rather than a position or an index, so the
  program says which body it means and a run can report that the same text now
  resolves to a different entity. The verbs today are `box`, `cylinder`, `slot`, `hole`,
  `rod` and `suppress`; each one exists because its command does.

## Why not the alternatives

- **A second runtime** doubles the model, the errors and the save path. Every
  feature then has to be implemented twice or one form becomes second class.
- **TypeScript in an engine** buys an excellent type system and a mature language
  server, and pays for it with a runtime that cannot see our command schemas
  without a generated second declaration of them, a second type checker to keep in
  sync, and a large dependency inside what is meant to be an independent CAD
  binary. The type checking we want is over *our* parameters, which we already
  generate schemas for.
- **A Rust subset compiled at edit time** gives the strongest types and a compile
  pause in the middle of a modelling gesture, which is the one thing an interactive
  modeler cannot have.

## What grows, in order

1. **Verbs and units** — a line names a command; a length carries a unit.
   Landed.
2. **Selections by identity** — a step that acts on "the top face" must resolve it
   and record the identity it resolved to, so a rebuild that retargets it is
   visible (`0005`).
3. **Typestate** — a closed profile is what an extrude accepts; an open one is
   rejected by the checker rather than by the kernel. This needs a profile type in
   the language, so it follows the sketch, not the other way round.
4. **Contracts** — requirements that belong to the part (minimum wall, draft angle,
   process) written as declarations and evaluated into the report, never as
   tool calls (`0006`).
5. **Pinned references** — a standard part or material is resolved once and written
   as a versioned reference, so the document stays reproducible.

## Consequences

- A part can be written, clicked, generated or edited, and all four produce one
  program. A reviewer reads the program; an agent writes verbs or records.
- The language cannot run ahead of the kernel: adding a verb is adding a command.
- Errors are located and cheap: parse errors carry a line, and the kernel is only
  consulted once the text is well formed.
- The file is machine-shaped today. That is deliberate: a pretty syntax with no
  type checker behind it is a second thing to be wrong. The readable form improves
  as the checks behind it exist.
