# Proposal

## Why

Two curved faces cannot meet in a boolean unless the intersection curves can be
found, and `nurbs_intersect`'s march finds them by seeding from a grid over each
surface's **own parameter domain**. That works for two spline patches, which have
one. It cannot work for a plane, a cylinder or a sphere, which have none: they are
unbounded, and the module says so by name — "a free-form surface against an
analytic one is not in this closure: the march meets two splines, and an exact
spline for a plane, a cylinder or a sphere is a change of the model rather than of
this module".

So the datum is not a spline for each analytic surface. It is the **extent a face
was built over**, which every construction already knows and throws away: a plane
face from an extrusion has four parameters, a cylindrical face has a band, a
spherical face a cap. With that box on the face, an analytic surface becomes a
bounded patch for every operation that needs one, and the march can seed.

The second datum is the same idea seen from the other end. A sphere written as two
rational hemisphere patches closes along a seam that the surface does not have: a
closed patch has no boundary edge to hang a loop on, and the topology needs one.

## What Changes

- A face states the bounded parameter domain it was built over, when its surface
  has one to state: `(u0, u1, v0, v1)` in the surface's own parameters.
- A face on a closed patch states the **seam** it closes along: the loop of the
  patch's own boundary that the face walks to be one piece of a shell.
- The march seeds from the face's domain rather than from the surface's, so it
  works for a plane, a cylinder or a sphere as readily as for a patch.
- The assembly builds a patch face trimmed by a **sampled loop** — a loop of line
  edges, since a sampled curve is not a circle — and meshes it in its parameter
  domain, which is what a free-form boolean needs on both sides of the cut.
