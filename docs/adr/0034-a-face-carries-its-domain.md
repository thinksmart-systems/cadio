# 34. A face carries the domain it was built over, and a closed patch carries its seam

Date: 2026-11-16

## Context

Two curved faces can only be booleaned when the curve they meet along can be found.
`nurbs_intersect` finds it by marching, and the march seeds from a grid over each
surface's **own parameter domain**. A spline patch has one. A plane, a cylinder or a
sphere does not: they are unbounded, which is why `intersect` refuses a free-form
surface against an analytic one in exactly those words.

The usual answer — write the analytic surface as a spline — does not solve it. A
spline for the plane is still the whole plane, and the march still has no grid to
seed from. What is missing is not a representation of the surface but the **extent
of the piece of it that is a face**, which every construction already knows and
throws away.

A second, smaller datum is the same idea from the other side. A sphere written as
two rational hemisphere patches closes along a seam that neither patch has as a
boundary: the topology needs a loop to walk, and a closed patch has no edge to hang
one on.

## Decision

`Face` gains `domain: Option<Domain>` — the box `(u0, u1, v0, v1)` in the surface's
own parameters — and `Loop` already carries what a seam needs (a closed chain of
coedges over the shared seam edges). Constructions set the box where they know it;
a face whose box is unknown stays `None` and is refused by any operation that needs
a bounded patch, rather than guessed at.

The box is written in the parameters the surface defines — `(θ, h)` for a cylinder,
`(u, v)` for a patch and for a plane — which are the same pair `Coedge::uv` already
carries for a rim, so the two agree by construction.

## Consequences

- The march seeds from the face's domain, so a plane, a cylinder and a sphere become
  patches the march can take, and a free-form boolean stops refusing for that reason.
- A closed patch face states its seam, so a sphere of two hemisphere patches is one
  closed shell — which is what the two-sphere lens test needs.
- `Face` grows a field; every construction site sets it to `None` until it knows
  better, so nothing that worked before changes behaviour. Serialized bodies still
  load (`#[serde(default)]`).
- The box is not exported to STEP and the capability matrix says so; a consumer that
  needs it rebuilds it from the face's surface and its loops.
- A face whose surface has a singularity rather than a boundary — a cone's apex, a
  patch that closes on a pole — refuses by name, because there is no box to state.
