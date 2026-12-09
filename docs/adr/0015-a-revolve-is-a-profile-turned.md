# A revolve is a profile turned a full turn about a world axis

The kernel gained its second construction capability after the fillet: a body of
revolution. This records the closure and why it was drawn where it was.

## Context

A revolve is the oldest construction in mechanical drawing after the extrusion: a profile
turned about an axis makes shafts, rings and frusta. By Pappus's centroid
theorem, the ring r = 1..3, z = 0..4 gives exact volume 100.530964915 and area
150.796447372 (matching our Pappus result to 1.3e-12 relative), while an
unsplit periodic revolution carries 4 faces, 4 edges and 4 vertices rather than
splitting each periodic surface into two seam-bounded halves.

The hard part of a general revolve is not the sweep. It is the surfaces: a straight
segment that does not lie parallel or perpendicular to the axis turns into a hyperboloid
unless the profile's plane contains the axis, and an arc turns into a torus. Both are
large pieces of geometry — a surface type, an intersection, a trimming problem — and
neither is needed to make the capability useful.

## Decision

**A revolve turns a profile of straight segments a full turn about the x, y or z axis
through the origin.**

- The profile is drawn on a plane that contains the axis and lies strictly on one side of
  it. That is what makes every segment's swept surface one of the three analytic surfaces
  the model already has: a segment across the axis sweeps a **plane annulus**, one along it
  a **cylinder**, and one between the two a **cone** — a surface type added for this, with
  a signed slope so one nappe is described on either side of the apex.
- The turn is closed, so each profile vertex sweeps one circle and that circle is the
  boundary shared by the two faces either side of that vertex. That is the topology an
  extrusion has for its laterals, turned inside out: no seams along the axis, one seam
  vertex per circle, and an edge per profile vertex.
- Exactness is the point. Volume is Pappus's theorem — `2π` times the first moment of the
  profile's area about the axis — and area is the sum of the annulus, cylinder and frustum
  terms, all of which are stated in the tests and held to 1e-9. Nothing is tessellated.
- The closure is stated as narrowly as it is implemented and refused in words outside it:
  an arc (it would sweep a torus), a profile with holes (a cavity bounded by a torus), a
  profile that crosses or touches the axis, a plane that does not contain the axis, an axis
  that is not one of the three, and an angle other than a full turn. A partial turn is not
  a smaller version of this — it needs caps at both ends of the sweep, which is a different
  construction with its own face structure.
- The capability's numbers are verified against closed-form geometry: the ring `r = 1..3`,
  `z = 0..4` gives volume `100.530964915` and area `150.796447372` (matching our Pappus
  result to `1.3e-12` relative). Cadio represents each full-turn revolved surface as a
  single periodic face (4 faces, 4 edges, 4 vertices) rather than splitting it into two
  half-turn seam faces; the capability register records this representation choice.

## Consequences

- A part a person can actually make: a ring, a tube, a disc with a bore, a frustum. In the
  window it is `doc.revolve` with rows for the two radii, the top radius and the height,
  and a chip for the axis; `ring inner: … outer: … h: …` and `revolve on: f1 axis: y` are
  the written forms.
- Turning a revolved part about another axis is a parameter of its recipe, so it rebuilds
  and it undoes like any other edit.
- The body has no sweep record, so a fillet refuses it by name rather than guessing a
  profile: a revolved solid is not a prism and its edges are not profile corners.
- Deferred, with reasons: a partial turn (caps at both ends), arcs (torus), a profile with
  holes (a cavity whose surface is not analytic here), a revolve about a line other than a
  world axis (same geometry, more bookkeeping), and a revolve whose plane does not contain
  the axis (hyperboloids).
