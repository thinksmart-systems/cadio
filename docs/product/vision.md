# Product direction

## Mission

**An open computational engineering platform for humans and agents.**

Cadio starts with open-source 3D CAD. A person and an agent should be able to
read the same engineering model, propose an edit, inspect the resulting shape
and check whether the design still works. Making that model a deterministic,
reviewable, diffable computational object is the first step.

Over time a team should be able to keep its **design method** under version
control alongside the parts it creates. What can change? Which interfaces must
stay fixed? How do we choose a shape, predict its behaviour and learn from
measurements? A new engineer should be able to answer those questions by
replaying the method on a new brief and reviewing the evidence.

## Research direction

[Nick Kallen's gearbox experiment](https://x.com/nk/status/2132542324978966948)
asks what happens when a designer can afford to change the solver for one part.
[Lin Kayser's account of PicoGK](https://x.com/linkayser/status/2132819113139744838)
asks what reliable geometry generation makes possible without an operator
present. His [case for a small instruction set](https://jlk.ae/2023/12/06/the-power-of-reduced-instruction-sets/)
suggests keeping the operations that many designs depend on small enough to
verify and compose.

LEAP 71 illustrates the distinction with an open [geometry kernel](https://leap71.com/picogk/),
a [library of higher-level shapes](https://github.com/leap71/LEAP71_ShapeKernel)
and a proprietary [computational engineering model](https://leap71.com/noyron/)
that incorporates engineering knowledge and test feedback. We can explore
this separation with our own precise B-Rep kernel. Consider one gearbox.

- **CAD.** Change the rib spacing in the document and rebuild the housing.
  Check that the bore and mounting face keep their identities and dimensions.
- **Computational geometry.** Let an engineer or an agent write a solver for
  the rib junction. Declare where the contacts may move. Measure the result
  independently before accepting a patch. [Blend Lab](blend-lab.md) starts
  with just two sections.
- **Computational engineering.** Give a versioned design method the transmission
  requirements, interfaces, available space, material and manufacturing process.
  Ask for housing variants, reasons for rejecting alternatives and a prediction
  such as finished mass. Compare it with a measured part and review any rule
  change against other variants.

A computational engineering model would generate candidate designs. The
[Engineering Model](../../CONTEXT.md) remains the shared description of the
approved design. The document must replay independently of the agent or
experimental solver that proposed it. The [product roadmap](roadmap.md)
sets out how to test each step.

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

The shell and registry provide the starting point for the first two claims.
[Kernel Eval](../kernel-roadmap.md#kernel-feature-and-kernel-eval) puts the
third to the test. A valid solid can still miss a specified radius.

## What actually differentiates this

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
  same sentence. A solver can then explain which requirement prevented a
  proposed edit.
- **A model that can be checked.** Geometry whose validity is an invariant (closed
  shells, edges used twice, exact volume) can be gated in CI. Geometry that is
  only ever "displayed" cannot.

## Deliberate omissions

- **No vendor CAD runtime in shipped builds.** The kernel is ours. Use published
  standards, closed-form mathematics and documented, licensed external controls
  for independent evaluation. Keep construction and verification local.
- **No cloud-only geometry.** Local computation is the product; a service may
  later host it, but nothing depends on one.
- **No feature-tree parity race.** We implement a capability closure with a
  stated boundary, not another product's full menu and its historical
  compatibility switches.
- **No PDM replacement.** Version control is the file system and Git; the
  document is designed to be text-diffable, not to become a hosted database.
  A server-side story needs its own decision and its own evidence.
- **Drawings inherit 3D limits.** A dimension on a sheet needs evidence from
  the underlying geometry.
- **No DSL as a separate product.** A source syntax is not a later bolt-on and
  not a language project: it is the readable form of the document program, and it
  ships with it.

## Product shape, in order

These are dependencies for the CAD product. Research can proceed on a single
part while each product capability earns its own evidence.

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
the [tracer-bullet roadmap](../roadmap.md).
