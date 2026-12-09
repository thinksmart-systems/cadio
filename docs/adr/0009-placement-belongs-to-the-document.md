# Placement belongs to the document, not to the kernel

A body is built where its geometry says it is. Where it *sits* in an assembly is a
document fact, and keeping the two apart is what stops the kernel from growing an
opinion about layout.

## Context

The kernel builds a body from a profile on a plane and two limits, without saying where
that plane sits. Every body therefore arrives where its own geometry says, so two bodies
occupy the same place and the viewport shows one shape with stray edges through it.

Three placements were possible:

- a transform inside the kernel, applied to the built geometry;
- a placement stored on the feature and applied when the document is presented;
- a placement baked into the command's parameters, so the kernel builds it there.

## Decision

**Placement is a property of the feature in the document.** The kernel knows
nothing about it.

- `Placement` is a translation and a full orientation, stored beside the feature:
  **spin about z, then tilt about x, then roll about y, then the translation**. The
  order is part of the meaning — the same three numbers in another order are another
  orientation — so it is written down here and in the code rather than left to whichever
  product is computed first. It started as one angle about z, which is what a person
  reaches for when two bodies are built along the wrong axis; the second and third
  arrived when a part had to lie down or stand up, and every angle is normalised into
  (-180, 180] so a turn past half a circle reads as its own negative.
- It is recorded in the document as its own command (`doc.place`), so replay
  reproduces it and a saved file restores it without a special case.
- Presentation applies it: the display path transforms the body's points, and the
  bounding box used by fit and picking includes it.
- Editing placement is one undo step, like any other change, and it does not rebuild
  the body: moving a body is not re-modelling it.
- A rebuild keeps the placement. Parameters change the shape; placement changes
  where the shape is, and conflating them would make a dimension edit silently move
  the part.
- A new body is placed beside the previous one rather than on top of it, because a
  person's first act after creating two bodies is to look at both.

## Consequences

- The kernel stays a geometry library: the same body can be placed twice, which is
  the beginning of assemblies (occurrences of one body at two places).
- Placement is a recorded command, so it participates in replay, diff and review
  like everything else.
- The display and picking paths carry one extra transform, applied once, where the
  model becomes screen geometry.
- The angle is applied before the translation and about the body's own frame, so
  a turn does not move the part to a new place and a move does not turn it.
- A full orientation is a change to the placement type and to that one transform,
  not to any operator.

## Alternatives rejected

- **Transform in the kernel.** Every operator would have to accept and preserve a
  transform, and a body would no longer be a pure function of its parameters.
- **Placement in the parameters.** A dimension edit would re-run the build with a
  placement baked in, so the two concerns would drift apart, and the kernel would
  have to understand layout.
