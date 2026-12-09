# The document is a typed command program

Cadio's durable artifact is a document: an ordered sequence of typed commands
with parameters, resulting entity identities, and the capability closure of the
kernel that evaluated them. Geometry, structure and product data are projections
of it. A human interface, a script, an agent and a review workflow all read and
write the same program.

This ADR records the product-shape decision behind `docs/product/vision.md`.
It is what makes the later claims — diffable history, agent operation, product
data without a second system — consequences of one representation instead of
four integrations.

## Context

The three-pillar architecture (`docs/adr/0001-independent-three-pillar-stack.md`)
and the agent-native command surface (`docs/adr/0003-agent-native-command-surface.md`)
already produce most of what a code-first product needs: every capability
declares typed parameters and a typed result, every mutation returns created
identities, and `observe.*` verbs answer questions without changing anything.

What is missing is the decision about *what the saved artifact is*. Four
candidate shapes were live:

- A binary document containing geometry and history, like the products we
  replace. Compact, opaque, reviewable only by exporting.
- A snapshot of the engineering model, with history discarded. Simple, and it
  loses the reason a change was made.
- A source language whose program is the document. Legible, but it makes a
  parser and a type checker prerequisites for anything else, and it fixes a
  syntax before the semantics are settled.
- A typed command program: data first, syntax later.

## Decision

**The document is a typed command program.**

- A command is the unit of change: identity, typed parameters, typed result,
  created and consumed entity identities, and the kernel capability it needs.
- The program is the source of truth. Geometry, structure, quantities and
  product data are computed from it and are never independently edited.
- The program serialises to a text form that diffs by identity, not by textual
  position. Two documents differ if their command programs differ; a changed
  parameter is a changed value, not a changed byte offset.
- Identity is the join key. Each command reports the entities it created, and
  those identities are what selection, review comments, agent references and
  product data attach to.
- A refusal is part of the program: a command that could not be satisfied
  records the capability and the reason, and the document is not partially
  applied.
- The program has a text form from its first version, and that text form is the
  primary agent surface. Writing a part as text is not a convenience for people
  who dislike clicking; it is how an agent reads a document, reasons about it,
  and proposes a change it can review itself.

## Why text is the agent surface

An agent's interface must give it three things. Text is the only form that gives
all three at once:

| Property | What it means | Text | A stateful tool API |
| --- | --- | --- | --- |
| **Legible** | The whole document can be read in one pass, at any level of detail | yes, one file | no, one fragment per call |
| **Referencable** | An entity mentioned in one place is the same entity in another | yes, by identity | only if the caller tracks handles |
| **Verifiable** | The agent can check its own change without a human | yes, diff plus report | yes, but only by re-querying |

A tool API leaves the model behind a stateful conversation: the agent must
reconstruct what the document is from its own history of calls, and a wrong
reconstruction looks exactly like a correct answer. A text document removes that
class of error, because the agent re-reads the state instead of remembering it.

This is why the command surface is plumbing, not the product's agent story.
Commands are how text is evaluated, how a live interface performs an action, and
how a capability with no text form yet is reached. They are the escape hatch and
the implementation; they are not the source of truth.

## Two interfaces, not one

An agent interacts with two different kinds of thing, and mixing them is the
mistake that makes either surface bad:

| | **State** | **Actions** |
| --- | --- | --- |
| What it is | The document: intent, resolved identities, evaluation report | A typed call into a live session |
| Lifetime | Persists; belongs to a revision | Ends with the session |
| Interface | One text, read whole, edited as a diff | One call, typed parameters, typed result |
| Authority | The file plus its evaluation | The running application |
| Agent mode | Read, reason, propose a change, verify by re-evaluating | Call, read the result, decide the next call |
| Answerable ahead of time | Yes, statically | No, only by running |
| Failure that hurts | A stale or unreplayable document | A call whose effect the agent misremembers |

State has two faces — reading it (`observe.*`, answerable from the text) and
changing it (a patch that persists). Actions are the third, separate thing:
selection, camera, hover, preview, live measurement, batch evaluation. Tool
calling is the right interface for actions and the wrong one for state; a text
document is the right interface for state and useless for a live preview.

Which capability belongs in which medium, and which patterns resolve the
ambiguous cases, is decided in `docs/adr/0006-text-for-state-calls-for-actions.md`.

### Crossing rules

These keep one truth instead of two:

1. **An action that persists must lower to a state record.** If a capability
   changes the document, its effect is expressible as a document diff;
   otherwise it is not reviewable and not replayable, and it does not ship.
2. **Reading state never requires an action.** "What does this part consist of
   and is it valid" is answerable from the text plus evaluation, with no
   round-trip through a session.
3. **Whatever cannot be replayed from text alone is not state.** A hover, a
   camera orbit, a pick at a pixel: session-scoped, allowed to be
   non-deterministic, never persisted as intent.

The registry already encodes the difference at the verb level: `doc.*` mutates
and is undoable, `observe.*` is provably read-only, and session verbs
(`select.*`, `view.*`, `ui.*`) are neither. The headless driver's plan is the
lowering in action: a plan is a sequence of typed calls, and replaying it
reproduces the document.

## Legibility requirements

A text form is necessary but not sufficient. Three requirements make it
*topology-legible*, which is what an agent actually needs:

1. **Selections resolve to identity, and the resolution is recorded.** A command
   states its intent (`the vertical edges`) and its result records the entities
   it selected (`e17, e23, e41, e52`). A filter alone tells an agent nothing
   about what it hit; a resolved list is checkable.
2. **Evaluation produces a model report in the same document.** Bodies, shells,
   faces, edges, vertices, volume, area and any refusal are written back next to
   the program. The agent reads intent and result together, and needs no
   rendering to know whether the edit did what it meant. The report is derived:
   regenerated on load, never hand-edited, and stamped with the kernel version
   and capability closure that produced it, so intent and result cannot drift
   apart silently.
3. **A resolution change is a reviewable event.** When a rebuild resolves a
   selection differently — four edges become three — that is reported as a
   change, not silently accepted. This is the most common way a parametric model
   breaks, and text makes it visible.

A rendering is still the ground truth for visual claims: shading, occlusion and
layout cannot be derived from numbers. It is not the ground truth for topology,
volume or lineage, and asking a pixel buffer about those wastes the one channel
that is precise.

## Consequences

- Saving, replaying, diffing and reviewing need no geometry evaluation. Only
  presenting or querying does.
- Cheap determinism: the same program plus the same kernel version produces the
  same identities, so review anchors survive a reload.
- An agent verifies its own work by reading the report and the diff, without
  rendering, without a human, and without replaying its own call history.
- The command registry is the serialisation format, so a new command is
  automatically reachable from the text form, the driver and the agent.
- Refusals become visible in history instead of vanishing into a log.
- The document format inherits the registry's schema discipline, which means an
  incompatible parameter change needs a program migration rather than a version
  flag on a binary file.
- Actions and state can be optimised separately: state diffing never needs a live
  session, and a live session never needs to serialise what it is doing.
- Kernel work is on the critical path for *evaluation*, not for *authoring*:
  authoring, diffing and review can proceed while a capability is still refused.
- The product cannot rely on "the file knows" for anything. If an identity is
  not in the program, it does not exist after a reload.

## Alternatives rejected

- **Binary document with embedded history.** Every review, diff and agent
  operation would need a decoder for a format we wrote, defeating the point.
- **Model snapshot only.** Discards intent, so a change cannot be explained,
  diffed at the right granularity, or replayed.
- **Language first.** Fixes syntax before semantics, delays the command surface's
  agent value, and makes the type checker a gate on every other experiment.
- **Database-backed product data.** Requires a server, a migration story and a
  trust boundary before the model itself is trustworthy.
- **A tool-only agent surface.** Correct for actions, insufficient for authoring:
  the agent has to hold the document in its own context, and an incorrect mental
  model is indistinguishable from a correct one until something renders.

## Follow-up

- The program's text form, its identity-based diff and its migration rule need a
  capability spec of their own.
- Incremental rebuild belongs here: a command is a pure function of its
  parameters and the identities it consumes, so a cache keyed by those inputs is
  a natural fit. No framework is chosen by this ADR.
