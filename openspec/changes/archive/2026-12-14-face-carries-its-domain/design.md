# Design

## The domain is a face's, not a surface's

A surface is unbounded geometry: the plane `z = 0` is every point with `z = 0`. A
face is the piece of it a body was built from, and that piece is a box in the
surface's parameters. Putting the box on the surface is wrong — the same cylinder
surface can back two faces at different heights — and putting it nowhere is what
makes a plane unusable in a march. So `Face` carries `domain: Option<Domain>`
with `(u0, u1, v0, v1)`, and a construction that knows the box sets it.

The box is written in the parameters the surface itself defines: `(θ, h)` for a
cylinder, `(u, v)` for a patch, the plane's own `(u, v)` for a plane. That is the
same pair the coedge already carries for a rim (`Coedge::uv`), so the two agree by
construction rather than by a second convention.

## The seam is a loop, and a closed patch has none of its own

A spline sphere written as two hemisphere patches has no boundary: each patch
closes in one parameter direction. The topology cannot express a shell face
without a loop, and a loop cannot be walked on a surface that does not end. So the
face states the seam explicitly: a loop of its own boundary that the two
hemispheres share, walked one way by each, the way a ball's two hemispheres
already share theirs.

## Why the analytic surface is not converted to a patch

The obvious answer — write the cylinder as a spline over its box — was built and measured, and it fails on
the **parameter**, not on the geometry. The rational quadratic arc lies exactly on the circle (radius 3 to
`1e-9` at every sampled parameter) but its parameter is not the angle: at `u = 0.3` the patch stands at
`1.855` radians where the cylinder says `0.871`. An exact NURBS circle cannot have the angle as its
parameter, so a converted patch speaks a different parameter language than the face that owns it — and the
coedge's `(θ, h)`, the tessellator and the mass terms all speak the surface's. Converting would therefore
mean keeping two parameter systems in step, which is worse than not converting.

So the march takes a **bounded surface**: the surface plus its box, evaluated and inverted in the surface's
own parameters. That is what the analytic side needs, and it leaves every parameter in the language it was
written in.

## What refuses

A face whose surface has no parameters to bound — a cone whose apex is a
singularity, a patch whose closure is not a seam but a pole — refuses by name, and
a march between two surfaces whose boxes do not overlap returns no curve rather
than an empty one.

## Verification

The lens of two unit spheres whose centres are one apart is `π (4R + d)(2R − d)²
/ 12 = 5π/12 = 1.3089969`, and every planted point of the marched curve is within
`1e-9` of both patches.
