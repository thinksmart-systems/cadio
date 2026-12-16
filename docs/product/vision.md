# Product direction

## Mission

Make an engineering model a first-class computational object — reviewable,
diffable, and safe for an agent to change — instead of a binary file that
software reads and people re-key.

Cadio is not a faster editor for the same black box. It changes what the unit of
work is: a document whose geometry, structure and product data share one
identity, computed by a kernel that states exactly what it can and cannot do.

## Research direction

A designer should be able to keep the shape they want and change the
modeling algorithm. An agent could write a solver for one product while
Cadio independently checks its geometry and shows exactly which requirements
it met. [Blend Lab](blend-lab.md) tests this idea on a gearbox housing.

## Three claims, each testable

1. **One model.** Geometry, document structure and product data share identity.
   A face, an occurrence and a part number are different views of one thing, so
   a change can be traced, diffed and reviewed instead of re-keyed between
   systems.
2. **One action surface, one state artifact.** Every capability is registered
   with typed parameters, a typed result, a declared requirement and a refusal
   reason, so a person, a script and an agent share one API. What persists is the
   document state, not the call history: an action that changes the document
   lowers to a document change, and reading the document never needs a session.
3. **No unsupported claim.** Every capability claim is bounded by evidence: a
   corpus case, an asserted precision, an explicit limit. What the kernel cannot
   do is reported, not approximated.

Claims 1 and 2 are already implemented in the shell and the registry. Claim 3 is
what `deliver-precise-kernel` puts behind the modeler.

## What actually differentiates this

Not the language, and not the toolkit. Three things that are hard to copy:

- **Identity as the join key.** An entity that keeps its identity across a
  rebuild is simultaneously the pick target, the agent's reference, the diff
  anchor and the link to product data. Every feature that depends on "the same
  face" — selection, stable diff, review comments, BOM links, manufacturing
  queries — depends on this one contract.
- **A document an agent can read.** State and actions are separate interfaces:
  the document is text with resolved identities and an evaluation report, so an
  agent understands a part and checks its own change without a screenshot or a
  call history, while actions stay typed calls for what a document cannot express
  — a pick, a camera, a live measurement, a preview.
- **Refusals as data.** A closed capability enum with reasons makes the product's
  limits machine-readable: the ribbon, the agent and the documentation quote the
  same sentence. A competitor cannot retrofit this without rewriting every
  operator, because "approximate and continue" is infectious.
- **A model that can be checked.** Geometry whose validity is an invariant (closed
  shells, edges used twice, exact volume) can be gated in CI. Geometry that is
  only ever "displayed" cannot.

## Deliberate omissions

- **No vendor CAD runtime in shipped builds.** The kernel is ours. Reference
  values are derived from published standards and closed-form mathematics; no
  external modeler informs behaviour, supplies inputs, or ships with the product.
- **No cloud-only geometry.** Local computation is the product; a service may
  later host it, but nothing depends on one.
- **No feature-tree parity race.** We implement a capability closure with a
  stated boundary, not another product's full menu and its historical
  compatibility switches.
- **No PDM replacement.** Version control is the file system and Git; the
  document is designed to be text-diffable, not to become a hosted database.
  A server-side story needs its own decision and its own evidence.
- **No Drawing workbench before the 3D closure holds.** A drawing derived from
  unchecked geometry is a plausible-looking lie.
- **No DSL as a separate product.** A source syntax is not a later bolt-on and
  not a language project: it is the readable form of the document program, and it
  ships with it.

## Product shape, in order

The tempting order is language first: define a syntax, generate models from it.
We invert it, because the pieces already exist in a different order:

1. **Command surface** (done for the current capabilities). This is the real API,
   and it is what an agent calls.
2. **Document program, with its text form.** The document is a sequence of typed
   commands with parameters, resolved identities and an evaluation report. It
   serialises, replays, diffs and reviews, and the text is how a person and an
   agent read it. The syntax is plain at first; expressiveness grows.

3. **Incremental rebuild.** A feature is a pure function of its parameters and
   the identity of its inputs, so an edit recomputes only the affected branch.
   This is a requirement; a framework for it is an implementation choice.
4. **Assembly and product data.** Occurrence identity, quantities, per-part
   data. This is where a bill of materials becomes a projection of the model
   instead of a second system.
5. **Review.** Two versions of a document diff by identity; the geometric part of
   that diff is a boolean difference, and the manufacturing part is kernel
   queries.
6. **Syntax ergonomics.** Dimensional literals, tolerance operators, typestate
   between sketch and solid, and manufacturing contracts. These make the text
   easier to write and cheaper to check. They are refinements of a surface that
   already exists, not the arrival of the surface.

Every step is gated on the previous one being real. The shared sequence lives in
`docs/roadmap.md`.
