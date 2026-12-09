# A shell is the body's own inset: a convex body by its half-spaces, a prism by its profile

A pan is a box hollowed to a wall, and it is the first hollow shape a design needs. The general
operation — offset a boundary inward and remove it — needs an offset of an arbitrary B-rep, which is
a modelling problem of its own: mitered corners, faces that vanish when the wall is thicker than
they are, and a topology that does not correspond to the original.

## Decision

**A convex body whose faces are planes is hollowed by its own half-spaces.** Every face's plane moves
in by the wall, the face left open (`top`, `bottom`, or `none` for a closed hollow) moves out past the
body so the cut opens it, and the inner solid is the region those half-spaces share: every triple of
planes is intersected and the point kept when the other planes accept it, faces are one plane's
points walked about that plane's outward normal, and edges are shared by the two faces that name both
endpoints. That inner solid is removed from the body by `combine_bodies`. The box is the case this
landed on first — 19 392 mm³ for an 80 × 60 × 20 pan with a 2 mm wall and an open top — and a
triangular prism is the case that shows the generalisation: a 40 × 30 right triangle swept 10, walls
2, is 2 928 mm³, the outer prism less the cavity whose base is the triangle inset to `((r − 2)/r)²`
of its area, against a closed form the test states independently.

**A concave body that is a prism is hollowed by its own cap profile.** A concave body is *not* the
region its faces' half-spaces share — that region is its convex hull — so the plunge above would cut
the wrong shape. A prism carries the shape it was drawn from instead: the cap's loop is read as a
polygon in its own plane, every edge moves in by the wall, a convex corner is where the two moved
edges meet, and a **reflex** corner is a round — the wall keeps its length there only if the corner is
an arc, and the arc is walked in chords a thousandth of the wall deep. The moved loop is extruded from
one wall above the bottom face to one wall above the open one (a pan, its floor one wall thick) and
removed. An L prism 20 × 6 with 6-wide arms, swept 10, walls 2, is 1 552.7 mm³ against
`2040 − 8·(204 − 160 + 20 − π)`; a stepped bracket 20 × 4 with a 10 × 4 post, swept 8, walls 1.5, is
664.3 mm³ against `960 − 6.5·(120 − 84 + 11.25 − π/4·2.25)`. A point a wall inside the reflex corner
is material and a point past it is cavity, which is what "the wall is even there" means.

**What is refused, by name.** A curved face, because there is no plane to move in. A concave body
that is not a prism with its profile across the axis, because its offset needs the general algorithm
this ADR's opening describes. A prism whose cap carries a hole, because the profile's own offset with
a hole in it is a change of its own. A wall thicker than the body somewhere, because the moved loop
then crosses itself and nothing is left to hollow.

## What this costs

- **Two paths, each with its own closure, both stated.** A pan, a tray, a wedge, a triangular prism:
  yes, by half-spaces. An L prism, a stepped bracket: yes, by the profile. A cylinder, a body with a
  hole through it, a concave body drawn along another axis: no, and each refusal names which it is.
- **The wall is even where the shape lets it be.** A convex corner is a plane–plane intersection and
  a reflex corner is a round of the wall's own radius, so the wall is exact at both; the chords across
  that round sit a thousandth of the wall inside the arc, which is far under the wall's own measure.
- **The open face is a word, not a face.** `top` and `bottom` mean the body's own faces; opening a
  side is not stated, and a caller who wants one cuts it with a boolean.
