# A profile is a closed loop of lines and arcs

The kernel has to build the shapes a person actually draws: a plate with rounded
corners, a slot, a keyway. That is not a longer list of special cases — it is a
different kind of type.

## Context

`Profile` is currently an enum with two variants, `Rectangle { width, height }` and
`Circle { radius }`. Each variant is a *capability*, not a shape: the kernel matches
on it and calls `build_box` or `build_cylinder`. Adding "a slot" would add a third
variant and a third builder, and adding "a rounded rectangle" a fourth; the type
would grow one branch per shape a customer asks for, and every branch would
re-implement the same sweep.

Two facts settle what the type has to be.

- **Real sketches contain arcs.** Every mechanical part has a fillet, a rounded end or
  a circular boss. A profile language that admits only straight segments cannot
  express a slot at all — its two ends are semicircles — so a lines-only kernel is
  not a smaller version of this capability, it is a different one.
- **Arcs do not cost exactness.** Area is `½∮(x dy − y dx)`, and both segment kinds
  have closed-form integrals: a line segment contributes the trapezoid term, a
  circular arc contributes a `r²(θ − sin θ)/2` term. Volume is area × height for a
  prism. So mass properties stay analytic with arcs present; tessellating the outline
  would be a choice, and a worse one.

## Decision

**A profile is one closed, simple, oriented loop of segments in its plane. A segment
is a straight line or a circular arc.**

- `Segment::Line { from, to }`.
- `Segment::Arc { centre, radius, from, to, turn }` where `turn` is the direction the
  arc is traversed. The radius is carried *and* checked against both endpoints: a
  caller may state it, but a stated radius that disagrees with its own endpoints is a
  refusal, not something to silently fix.
- Segments are stored in order and each one starts where the previous one ended. The
  profile is closed, so the last segment ends where the first began. `Rectangle` and
  `Circle` become **constructors** that emit the segments they are made of — four
  lines, one full arc — not variants of the type.
- The loop is oriented: a counter-clockwise loop has positive area and outward
  normals by the right-hand rule. Orientation is a property of the loop, checked, not
  a flag carried beside it.
- Validity is a property of the profile, not of the caller's care: closed, simple (no
  self-intersection and no zero-length segment), every arc's endpoints on its own
  circle, every arc with a turn consistent with its endpoints, positive radius, and a
  positive bounded area. A profile that fails is refused by name.

Deliberately deferred, each for a stated reason rather than by omission:

- **Splines, ellipses and general conics.** Each needs its own exact integral for mass
  properties, and its own surface kind for the lateral face. Arcs cover the shapes
  this kernel is asked for now; adding a curve family without its exact integral
  would quietly turn mass properties into an estimate.
- **Arcs beyond a half turn.** An arc whose sweep exceeds π is better expressed as two
  arcs, and allowing it now would put the degenerate case (a full circle written as
  one arc with equal endpoints) into every validity check.

## Consequences

- **Holes and the plane arrived after this decision.** A profile now carries hole loops —
  the outer boundary counter-clockwise, each hole clockwise, each wholly inside without
  crossing its neighbours — and the kernel sweeps them to interior walls. The plane
  arrived too: The first version deferred "sketch planes
  other than z = 0"; `cadio_model::Plane` now carries an origin, a normal and an x axis,
  the kernel sweeps on it (`extrude_on`), and a profile verb names `xy`, `xz` or `yz`.
  The deferral was deleted when it stopped being true.

- `Profile` stops being `Copy` (it owns a list). That is the only signature change the
  rest of the workspace sees, and it follows from the type being a shape rather than a
  parameter block.
- The kernel gains one path that sweeps a loop: planar side faces for lines,
  cylindrical side faces for arcs, sharing real edges. The existing box and cylinder
  become the two cases that path handles trivially, so `build_box`/`build_cylinder` are
  either expressed through the sweep or kept as fast paths that must agree with it —
  the tests for both compare against the same closed-form numbers, which is what keeps
  them honest.
- The one seam convention from the cylinder carries over unchanged: an arc contributes
  one lateral face bounded by two edges, not two half faces.
- A future operation that needs a second loop (a profile with a hole) extends this
  type; it does not replace it.
