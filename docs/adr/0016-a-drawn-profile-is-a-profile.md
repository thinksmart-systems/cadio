# A profile a person draws is the same profile the kernel reads

The kernel has been able to sweep an arbitrary closed loop of lines and arcs since the
profile rung. The command surface could only ask for a rectangle, a circle, a slot or a
ring, so an L-shaped part existed in the kernel and could not be asked for in the window.
This records how the gap was closed and where it was drawn.

## Decision

**A drawn outline is a `Profile::polyline` — points in order, closed back to the first —
and it goes through the same validation as every other profile.**

- The points are in the document's unit and in the plane's own coordinates. The loop closes
  itself, so a person clicks the shape and not the same point twice.
- The constructor builds the segments and then calls the profile's own `check`, so an
  outline is refused for the reason it is wrong: fewer than three points bound no area, a
  repeated point is a zero-length segment, a bow tie crosses itself, a clockwise loop is
  refused rather than reversed behind the person's back.
- The document command is `doc.create_profile { points, plane?, below?, above?, name? }`
  and the written form is `profile p1 on: xy points: 0,0 20,0 20,6 … depth: 10mm`. The
  leading bare word names the body, which is the one place the surface syntax is
  positional; `points:` is a run of coordinates rather than a quoted blob, because the
  parser has no quoting and should not grow one for this.
- In the window the outline is *interface state*, like the picker: a sketch holds the
  plane, the depth and the points, clicks add points, the first point closes the loop,
  enter closes and escape stops. It becomes a document change only when it closes, so one
  drawn body is one undo step, and a refused outline stays on screen with the reason in the
  status line and the task card instead of being thrown away.
- The sketch bar is three named controls (`sketch:close`, `sketch:cancel`,
  `sketch:depth`) and the viewport itself is named `sketch:add` while drawing, because
  pressing it is what adds a point.
- A clicked point is rounded to a tenth of a millimetre: that is the finest thing a click
  can mean at a drawing zoom, and it keeps the projection's noise out of the profile's
  coordinates.

## What this is not

- It is not a constraint solver. A drawn outline has no dimensions, no constraints and no
  driving geometry, so a later edit changes the points a person clicked rather than
  re-solving a sketch. That is a different capability with its own ADR.
- It is not a curve tool. The kernel takes arcs, and a click draws points, so a clicked outline
  is straight-segment; the outline's record carries `arcs` for a segment that bulges, which is
  how an arc is stated without a click. A click-driven arc tool is deferred.
- It is not snapping beyond a grid-free tenth of a millimetre, not inference from existing
  geometry, and not a second sketch on a body's face.
- **The panel's rows are the outline's size, not its points.** `doc.create_profile` records
  `width` and `height` from the bounds its points span, so the panel offers two rows that
  start where the drawing is, and changing one **scales the outline about its own centre**.
  That is a scale, and it says so: the rows are the size, not the shape, and there is no row
  that edits a single corner. The shape itself is edited by drawing it again.
- **A size row and a boolean read the same outline.** Both go through one
  `profile_from_recipe`, so a body whose width row says 8 is eight wide for a subtraction as
  well as for the picture — a size that applied to one and not the other would be silent
  wrong geometry, which is the failure mode this ADR exists to prevent. Each of those changes what a click
  means and needs its own statement.

## Consequences

- `ExtrudeProfile` did not change and did not gain a capability line: the sketch is a
  surface over it, and the closure it already states (`a closed simple loop of lines and
  arcs, or one outer loop with holes, on xy, xz or yz`) is the closure a drawn outline is
  held to. The evidence level stays `compared-and-differs`.
- The three things a part needs are now reachable in the window: a shape nobody
  parameterised, a depth, and a refusal a person can read.
