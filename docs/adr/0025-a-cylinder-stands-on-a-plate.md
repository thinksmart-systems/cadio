# A cylinder stands on a plate

A curved face in a boolean was refused by name: the cell decomposition reads a boundary made of
planar faces, and a cylinder's wall is not one. That left the front end unable to build the two
shapes an enclosure is mostly made of — a **boss** and a **hole**. This records the closure that
builds them and what it does not reach.

## Decision

The boolean closure for a plate and a cylinder is stated as its own operation, not as a
generalisation of the cell decomposition:

- The **target is a plate**: one shell, six planar faces, twelve straight edges, eight corners,
  axis-aligned. That is what the closure reads, and a body that is not one is refused rather
  than replaced by a box it is not.
- The **tool is one cylinder with two planar ends**, perpendicular to the plate's caps. Its wall
  may be several faces on one surface — a circle drawn as two half arcs sweeps into two lateral
  faces — because the closure needs the surface, not the face count.
- A tool that **passes through both caps** is a through hole, and is the `cut` closure: this one
  delegates rather than duplicating it.
- Otherwise **one end lies strictly inside the plate and the other strictly outside it** past the
  top cap, and the feature is a **run of walls**: every horizontal face between the tool's inner
  end and the face it opens on is a level, with a wall above and below it and a circle the two
  share. A union stands a boss on the highest face it crosses; a removal is a pocket that opens on
  the highest face it crosses and ends at the tool's inner end. A tool whose inner end lies below
  the plate is a **hole**: it opens on two faces and has no floor of its own. A rim that straddles
  the face it would open on is refused ("no bigger than itself").
- A plate with round features is a **sequence**: the closure reads back the body it built — the
  caps, the discs, and the walls between them — and rebuilds it with one more feature. So a boss
  and then a pocket, or a boss and then a hole through the same plate, are statements applied in
  order rather than two parts. Features must stand apart: two circles that overlap share a rim,
  and are refused by name. A feature whose rim would lie on another feature's disc — a pocket
  sunk into the top of a boss — is not read, and is refused as a target the closure cannot read.

The boundary is built from the pieces the rim gives: the plate's top face with a circular hole
in it, the cylinder's wall from that rim to a disc, and the disc. Volumes are closed forms
(`plate + π r² d`, `plate − π r² d`), and the tests hold them to 1e-9.

## Why this shape of closure

- **A stated closure beats an approximation.** The alternative was to tessellate the cylinder and
  hand the cells to the decomposition, which would have returned a faceted boss and called it
  exact. The rim is the one curve the kernel already intersects exactly, so the boss's volume is
  exact and its wall carries a real cylinder surface, which STEP writes and a fillet can refuse
  by name.
- **The through hole is not re-derived.** `cut` already builds a hole through both caps at any
  angle; the perpendicular case is a special case of it, and one of them calling the other is
  how the two cannot drift.
- **Routing lives in `combine_bodies`.** A design source, the window's replay and a test all call
  one entry point and get the closure that reads their bodies; the caller does not choose by
  inspecting surfaces.

## Consequences

- A boss or a pocket is exact to 1e-9 and closed under the mesh.
- A feature whose rim lies on another feature's disc is refused: the target is then a body the
  reader does not recognise, and it says so. Reading such a rim is the next closure.
- A result of **two separate solids** cannot arise here, and when one does arise elsewhere it is two
  shells rather than a refusal (`docs/adr/0030`): the only way a round feature could split a plate is
  by reaching its outline, and that is refused earlier — as tangent when the circle touches a wall or
  a corner, as leaving the outline when it crosses one. A target that is already in more than one
  piece is refused as not a plate, so a two-shell body cannot enter this closure either.
- A cylinder whose axis is oblique, whose end lies in a cap plane, whose circle touches or leaves
  the outline, whose tool is not a cylinder, whose tool is conical — a cone's radius changes
  along its axis, so the disc could not meet its wall — or which is asked for an intersection is
  each refused in its own words.
- The result is one face per region, so a face count differs from a merged body's even where the
  volume agrees. Nothing downstream reads face count as geometry.
