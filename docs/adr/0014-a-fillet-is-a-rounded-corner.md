# A fillet is a rounded corner of a profile, and the closure says so

The kernel gained a fillet starting with the canonical prism case: a box with its four
vertical edges rounded at one radius.

## Context

A general fillet is a body operation: pick an edge, trim the two faces that meet there,
and roll a cylinder between them, blending at the ends where fillets meet. That is a large
piece of geometry, and none of it exists here yet.

A vertical edge of a prism has a property that
makes a much smaller operation exact: **filleting it is rounding a corner of the
profile.** The fillet face is the arc swept; the two neighbouring planes are the trimmed
flats; the tangent edges are where they meet. Nothing has to be trimmed in three
dimensions, and the result has the exact expected prism-fillet topology (10 faces, 24
edges, 16 vertices for four rounded edges of a box).

## Decision

**The fillet is a profile operation, applied to the vertical edges of a prism.**

- The body is read back into the profile it was swept from, the chosen corners are
  replaced by tangent arcs, and the result is swept again. Exact mass properties come for
  free, because a profile sweep is already exact.
- A fillet asked for a whole body rounds its **convex** vertical edges: a concave corner
  is a notch, and filling one in adds material rather than trimming it, which is a
  different operation with its own closed form. A concave corner is therefore left sharp
  by a whole-body fillet and refused by name when it is picked, so a boolean result with a
  notch is filletable on the edges a person expects and says what it left alone.
- The operation lives on the feature, not as a separate body: a fillet is not a body of its
  own, and an edit to the feature's parameters must not quietly level it. A radius of zero
  takes it off.
- The closure is stated as narrowly as it is implemented, and refused in words outside it:
  a convex edge of a prism swept from **a single planar loop of straight segments** whose
  lateral faces are planes, read from the body's own recorded sweep. The sweep is a fact on
  the body (it records the plane and the two offsets), so "vertical" means "along this body's
  own sweep" rather than one axis: a prism drawn on xy, xz or yz is inside the closure for the
  same reason, and its fillet is exact on all three. A concave edge, an edge next to a curved
  face, a cap with an inner loop (a hole, whether a boolean cut it or the profile swept it), an
  edge that does not run along the recorded sweep, a body with no sweep record (a boolean
  rebuilt its topology), a radius too large for the faces it would trim, and two fillets that
  would meet are refused by name — the exactly touching pair included, since a fully rounded
  end would leave a profile segment of zero length between the two tangent points.
- The profile is read from the record and checked, not inferred from face normals. Before
  that record existed, a slot drawn on xz could be read as a rounded box because its side
  walls happened to face the assumed axis; the body now says which way it was swept, so the
  cap faces are the two whose normal is that axis and the profile is read in that plane's own
  basis. As a second line of defence the reconstruction is compared with the input before
  anything is rounded — vertices as a set, not a face/edge/vertex count, because a four-sided
  prism has a box's 6 / 12 / 8 — and the edge has to be parallel to the recorded axis, not
  merely differ along it, since a diagonal differs too. Both checks stay: the record makes
  the reading right, and the comparison makes a wrong reading impossible to return.
- The capability's numbers are verified directly against closed-form geometry (the exact
  volume and surface area of a rectangular prism minus four quarter-cylinder corner
  trim volumes) to machine precision, and the capability register records the scope and
  evidence level explicitly.

## What this is not

It is not a body-to-body fillet. A fillet that must trim a face which is not a vertical
wall of a prism — a concave edge, an edge between a plane and a cylinder, a chain around a
corner into another orientation — is outside this closure and refused. When that arrives it
will be a different operation with its own ADR, not an extension of this one by flag.

## Consequences

- A fillet is cheap and exact for the case that exists, which is the case a first part
  needs.
- The feature carries its fillet, so parameters, undo, save and reopen treat it as part of
  the feature rather than as a step that can be lost.
- The panel offers one Radius row for it, and the text program one verb, because the
  operation has exactly one number in it.
