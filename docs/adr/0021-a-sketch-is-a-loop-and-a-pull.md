# A sketch is a loop and a pull

A drawn outline is a closed loop of lines and arcs, and each number on it is a **pull**: a
length moves one segment's end along that segment's own direction, a radius moves both ends of
a half-turn arc out from its chord's midpoint. There is no constraint solver, and this records
why, what it costs, and what would make us build one.

## Decision

**One dimension per point, and no solving.** A dimension is a record naming a segment, what it
measures and the number it was pulled to. Applying it moves the few points that segment owns
and lets the neighbouring segments follow. A second dimension that would move a point the first
one already moves is refused — *this closure satisfies one dimension per point; two would need a
solver* — rather than being resolved by fighting over the point.

**The radius pulls a half turn only.** For a half-turn arc the chord runs through the centre, so
the ends are the centre plus or minus the radius along the chord and the bulge is the radius
across it: one number, one shape, and the arc stays circular. For any other arc, the radius is
one of three unknowns, and changing it would also have to decide where the bulge goes.

**The size rows follow the pull.** A drawn outline records the width and height it was drawn at,
because the panel edits them. A dimension changes the size, so it rewrites those rows: otherwise
the recorded width would scale the points straight back and the dimension would silently do
nothing — which is what the first attempt at this did.

**Arcs are pulled by three points, not by a centre.** `Segment::arc_through(from, through, to)`
derives the centre, the radius and the turn, so a person clicks a bulge rather than computing a
centre; three points on a line are refused as their own mistake.

## What it costs

- An outline with a driven dimension cannot be re-shaped arbitrarily: the model is a value, not a
  solved system, so a second dimension on the same point needs a new decision.
- A non-uniform stretch of an outline with an arc is refused, because the arc would become an
  ellipse that a profile of lines and arcs cannot carry.
- Editing the text of a sketch is editing its points; there are no dimension symbols to change on
  their own yet.

## What would force an upgrade

A real design needs dimensions that constrain *each other* — a width that is half a height, a
corner that must stay square while a radius changes. The moment two dimensions must be satisfied
at once, this closure has no answer and a solver is the only honest way to get one. The trigger
is concrete: **a test that needs two dimensions on one point, or two dimensions whose values
depend on each other.** Until such a test exists, a solver would be machinery without a customer.

## Consequences

- `docs/architecture.md` quotes the refusals this ADR describes, and a test breaks if the words
  drift from the code.
- `observe.sketch` reports points, arcs, dimensions and the area the loop bounds, computed from
  the same recipe the body is built from.
- A body whose outline carries a dimension still rebuilds through one path (`profile_from_recipe`),
  so the body, the boolean outline and the report cannot disagree about the shape.
