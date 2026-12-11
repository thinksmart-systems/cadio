# 0027 — See-through is a drawing convention, not transparency

Status: accepted

## Context

A solid body hides its own far edges, and a person asked to see them. Two ways to
give that: make the faces translucent, or draw every edge and let the faces be faint.
The viewport is a GPU pass with one colour target and one depth buffer; it has no
sorting, no per-pixel lists, and no accumulation.

## Decision

The viewport has four display modes: **shaded**, **shaded with edges** (the default),
**wireframe**, and **see through**. See-through draws the faces with an alpha of 0.35
**through the depth test, writing depth**, and draws the body's edges with the same
`LessEqual` test the shaded modes use. It is still a drawing convention — there is no
sorting and no per-pixel list — but it no longer abandons occlusion.

The first version of this decision did abandon it: no depth test, and *every* edge drawn.
That was wrong in a way only a person at the window could see. With nothing rejecting the
far side, the far rim of a cylinder was blended over its near cap, and the picture read as
**inverted perspective** — a near face smaller than a far one — when the projection was
exact (`444.18 px` against `386.82 px` for a box's near and far faces, ratio 1.148). The
fault was in the drawing, so the drawing changed.

Measured after the change, on the renderer itself: the body's composite tone falls from
**199 to 65** (translucent) while the opaque line pixels are **591 before and 591 after** —
the same set, because the edges a solid hides stay hidden.

That measurement was on a box, and a box is the easy case. On a cylinder a far rim was still drawn
across the wall that hides it — 4 of 31 samples that lie inside the body's silhouette, 15 to 36 px
inside. The cause was older than this mode: an edge carried a constant nudge of **0.003** in clip
depth to win the tie against the face it bounds, and the projection's near and far planes are the
camera distance times 0.01 and 100 — so the whole body spans less than 0.003 of the depth range at
ordinary zooms, and *every* edge was nudged in front of *every* face. The tie is now broken on the
other side: the faces carry a polygon offset (constant 4, slope 2, in depth-buffer units) and the
edges carry none. So an edge wins its own tie and still loses to a face genuinely in front of it.
After that: **0 of 31** hidden samples drawn and the silhouette still drawn. The wall was blamed first and
turned out not to be the problem — the coverage judge in `docs/architecture.md` now measures a closed
cylinder leaving **0** unpainted interior pixels of its own silhouette, and a cap-less tube leaving only
its two openings.

Back-face culling was then tried as the way to stop drawing a body's inside at all, and the first
measurement of it was misread: a wall with its caps *removed* left **39.7 %** of its silhouette
unpainted with culling on, which was taken to mean the band's triangles were not all wound the same
way. They are: that 39.7 % is the **open end of the tube** — you look straight through it. With both
caps present the same measurement is **0.000 %**, and half of a whole turn faces the eye while half
faces away, as a closed sweep must. So culling is safe on a closed body, and the claim that the
winding was inconsistent is withdrawn.

Three consequences are stated rather than discovered later:

1. **No order-dependence is visible.** The nearest surface wins the depth test and writes
   depth, so what a person sees does not depend on the order the triangles were drawn in.
   The remaining blend is a single layer over the background, which is why this needs no
   sorting.
2. **The selection is not painted in this mode.** A highlight is drawn with its own pass
   that a translucent surface would wash out; a selection keeps its meaning (an identity)
   and is painted again as soon as a mode that draws faces opaquely is chosen.
3. **Picking is unaffected.** The identity pass draws the same geometry with its own depth
   buffer and its own target; a display mode changes the picture, never what a pointer can
   land on. See `docs/architecture.md` for the pass.

## What would make this wrong

A product requirement for seeing *through* several layers — two overlapping bodies that
read as blended solids, or occlusion measured through more than one layer. The current mode
shows the near surface dimmed, not the far one through it. That needs
order-independent transparency (weighted blended OIT) or depth peeling, plus an answer
to whether a translucent face can be picked. It is a separate decision with its own
ADR, and it is not built here.

The upgrade trigger is an event, not a feeling: a person asking for the body behind a
body to be *seen through* while still reading as a solid, or a measurement that needs
the depth order of more than one layer.

## The cull that followed

The renderer now carries which side of a face the material is on — `SceneBand::outward` for a curved
face, the ring's own winding measured against the face's surface normal and sense for a planar one —
and drops the other side. That is not a display mode: it is the reason a body's inside is no longer
shaded as if it were outside, and it is what removed the shading steps at the silhouette (four, up to
94 tones, became zero). A surface with no inside — a patch, a sheet — says `closed: false` and is
carried twice, wound both ways, so it is visible from behind; the boundary is measured in
`an_open_patch_is_drawn_from_both_sides`.
