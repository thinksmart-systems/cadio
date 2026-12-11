# 35. A rim is one edge with two vertices, and a cell's side is stored

Status: accepted (2026-11-19)

## Context

Two questions keep coming back in the free-form boolean: which side of a cut a face keeps, and why two
faces that share a rim draw it as different polygons. Cadio answers both by **storing** what the
kernel would otherwise recompute:

- **The side is a datum, validated rather than derived.** Face/loop orientation is computed when the
  boundary loop is constructed from p-curves and their parameter ranges, then stored on the topology
  and checked by validation rather than recomputed per modeling operation.
- **A rim is one edge with two vertices.** Every adjacent face domain on that edge carries its own
  p-curve and parameter range ending on the same shared vertices, so adjacent cells never disagree
  about where a rim stops.

## What Cadio does, and what it still owes

- The side is `Face::sense`. The assembly states it from the other body's material —
  `closed_cut_sense` samples inside the surface beside the cut — and the mesher reads it
  (`patch_band` takes its far edge from the sense alone). That stored-datum rule is what closed the
  intersection mode: the same cut leaves `5.22861` against `5π/3 = 5.2359878` in both a removal and
  an intersection.
- The rim half is **done for a circular rim** (M1.5a Slice 5). `assemble` no longer mints an edge per face:
  the second face on a circle reuses the edge the first built and walks it `Reversed`, so a rim between two
  sphere faces is one edge with one vertex, used once each way, and the two-ball lens passes `validate` with
  `5π/12 = 1.3089969389957472` on `r = 1, d = 1` and `26.50718801466388` on `r₁ = 2, r₂ = 5, d = 4` — closed,
  zero open edges, both against `tests/sphere_ball.rs`. The face's own side is still `Face::sense` and is
  stated, not recomputed per operation.
- A rim between two **patches** is not done: the cut there is an open arc that must be joined to the patch's
  own box edge, a different construction from one shared circular edge, and the two-sphere lens of
  hemisphere patches is still refused by name rather than built open.
- A feature **cloned into** a kept face still mints its own arcs: `clone_face_into` draws a cut as a
  quarter-arc inner loop rather than looking up an edge to share, so a removal's cut is not yet one edge on
  both cells. Its rim is a hole in a face, which needs the same lookup before it can be shared.

## Consequences

- A face's side is never inferred from triangle winding or from the direction a march happened to walk.
- Adding a face on a cut must reuse the rim's edge when one exists; a builder that mints its own edge per
  face is a defect, not a convenience.
- The next slice for the lens is the shared edge with stored vertices, not another snap in the assembly —
  three assembly-side snaps were tried and measured (28, 30, 30 open edges) and none of them closed it. The
  snaps are gone; the shared edge is what closed it.
- The remaining work on this shape is the patch rim (an open cut closed along the patch's own box edge), and
  loops whose winding is a stored datum rather than a reading of their neighbour (`PCurve` orientation,
  ADR 0037).
