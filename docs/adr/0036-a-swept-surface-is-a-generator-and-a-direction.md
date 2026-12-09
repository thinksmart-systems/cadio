# 0036 — A swept surface is a generator and a direction

## Why this is a decision and not a patch

The reader has reached the point where the next capability is not an entity but a *kind of surface*.
`ELLIPSE`, `POLYLINE`, `COMPOSITE_CURVE`, `SURFACE_OF_LINEAR_EXTRUSION` and, later, `SURFACE_OF_REVOLUTION`
all reduce to one question: how does this stack carry a face whose geometry is a curve carried along a path
— not a plane, cylinder, cone, sphere or patch?

It cannot be answered by special-casing an entity. An elliptical edge cannot appear in a closed solid this
reader builds unless the wall it bounds is an elliptical surface; and a surface type is a shared-model
decision: `SurfaceDef` is named 281 times across the workspace, 37 in `boolean.rs`, 27 in `intersect.rs`, 19
in `mass.rs`, and 8 in `solid_boolean.rs`, which another lane is actively changing. A quiet addition would
be a merge hazard and, worse, a semantics nobody wrote down. So the semantics are written down first.

## The decision

**A swept surface is its generator curve, the direction it is carried, and whether it turns.**

```
SurfaceDef::Extrusion { generator: Box<CurveDef>, direction: Vector3 }
SurfaceDef::Revolution { generator: Box<CurveDef>, axis: Line /*origin + direction*/ }
```

- **Unbounded along the sweep**, like a cylinder is unbounded along its axis and a plane is unbounded in
  its plane. A face trims it. Carrying a `length` in the surface would make the surface's identity depend on
  the piece of it someone happened to use, which is the mistake a `SurfaceDef` exists to avoid.
- **The generator is a `CurveDef`**, the same type the topology already uses for edges. One vocabulary for
  a curve, whether it bounds a face or generates one. Boxed because a surface holds a curve that may hold a
  surface in a later rung (a curve on a surface).
- **No separate "elliptical cylinder".** An elliptical wall is an extrusion whose generator is an ellipse.
  Enumerating the shapes instead of the construction is what turned one missing surface into a list of
  missing surfaces.

## What must answer for one, and what may refuse

Every existing consumer of `SurfaceDef` must take a position. The acceptable positions are *answer it* or
*refuse it by name* — never "treat it as a plane", which is the one failure mode that silently returns a
wrong number.

| Consumer | Position |
| --- | --- |
| `tessellate` | **Answer.** Sample the generator at display tolerance and join samples across the sweep; a wall's triangles close the region between two trims. |
| `mass` | **Answer for a wall of a prism**: its own face contributes nothing to the volume when the direction is perpendicular to the generator's plane, and its area is the generator's length times the sweep. Anything else — a skew sweep, a non-planar generator, a revolution — is refused by name, because the exact integral is not written yet. |
| `intersect` | **Refuse by name** to begin with. A sampled generator meeting an analytic surface is the `nurbs_intersect` mechanism, and that module belongs to another lane; the refusal says which surface and which operation. |
| `boolean`, `solid_boolean`, `assemble`, `fillet*` | **Refuse by name** where a cell decomposition needs the surface's own parameterisation. |
| `display`, `capability` | **Report it.** A capability the matrix does not name is a capability nobody can trust; the row says `invariant-only` until a reference measurement exists. |

`SurfaceDef` is not `Copy`; adding a variant that holds a `Box` keeps that true and keeps clones cheap
enough for the undo history.

## What would prove this wrong

If answering the wall's area and volume needs the generator's parameterisation in more places than it
saves — i.e. if every consumer ends up refusing and only the tessellator answers — then a swept surface is
not a model citizen yet, and the honest shape is to keep it out of `SurfaceDef` and carry the face as a
tessellated surface with a stated error. That is measurable after two consumers answer: count the refusals.

## The path it unblocks, in order

1. `CurveDef::Ellipse` already exists; the reader states `ELLIPSE` and gains nothing observable until the
   wall exists — which is why this comes first.
2. `SurfaceDef::Extrusion` + tessellation + the prism wall's mass, proven by an **elliptical prism**:
   volume `π·a·b·h` against the closed form, mesh closed, area `(2π√((a²+b²)/2))·h` within the stated
   sampling error.
3. `SURFACE_OF_LINEAR_EXTRUSION` in the reader, then `POLYLINE` and `COMPOSITE_CURVE` as generators.
4. `SurfaceDef::Revolution` by the same argument — and with it the cone and the torus this reader still
   refuses, since both are a line or a circle turned about an axis.

Each rung is proven the way every other capability here is: a closed form, a refusal by name outside the
closure, and the matrix updated in the same commit.

## Supplement — mass properties need a refusal channel before a new surface can enter

The first attempt at this ADR stopped at `mass.rs`: `volume` and `area` return `f64`, so a surface a
consumer cannot answer for has nowhere to say so. The only arm available there is a number, and the one
number available — `0.0` for a wall's own contribution to the volume — is true only for a prism whose
sweep is perpendicular to the generator's plane. Writing it unconditionally is exactly the silent-wrong
answer this ADR rules out.

**Decision.** Two names, one guarantee each:

- `moments`, `centroid`, `mass_properties` keep returning `Result` and are **the entry point for any body
  that may carry a surface this build cannot answer for**. They refuse by name.
- `volume(body) -> f64` and `area(body) -> f64` stay, because **271 call sites** use them (82 in
  `kernel/tests/kernel.rs`, 51 in `app/tests/happy_path.rs`, 18 in `solid_boolean.rs`, and so on) and
  making them fallible would bury real changes under mechanical churn. They delegate to the fallible
  internals and **panic rather than answer** when the internals refuse: a body the kernel itself built
  never contains an unanswerable surface, so the panic is unreachable from kernel-built geometry and
  loudly reachable from anything else.
- The sweep rule is stated where the integrator is: a wall's own volume contribution is zero **only when
  `direction · generator_normal = ±1`**, and a skew sweep is refused by name instead of being integrated
  with the perpendicular formula.

**What would prove this wrong.** If a caller can obtain a body with an unanswerable surface and reach
`volume`/`area` without a panic — for instance through a command that returns a body without routing its
measurements through `moments` — then the convenience name is a silent-wrong back door and `volume` must
become fallible after all. That is checked by the capability path: every measurement the window or the
document reports goes through `moments`, and a test asserts a fleeted body with an unanswerable surface
refuses there rather than answering zero.

## Supplement 2 — the blast radius, measured twice

The first attempt reached the compiler and stopped at **five** `src` arms (`boolean.rs`, `intersect.rs` ×1 each,
`mass.rs` ×2, `tessellate.rs`) — and then at the **tests**: `kernel/tests/intersect.rs` matches on
`SurfaceDef` exhaustively too, and so do `rotation.rs`, `sampled_trim.rs` and `quartic_seam.rs`. A test that
matches a surface has to *decide* about the new one, and the honest answer there is usually "this test is
about planes; assert the new arm refuses", not a wildcard.

So the next attempt budgets for **five source arms and four test files**, and it lands the variant together
with the mass guard and a `moments`-refuses test, because the guard alone is unprovable (every surface
answers today) and the variant alone is a compile cascade.

The second attempt also learned where the guard belongs: `moments` already refuses *any* curved face
("measured on planar faces"), so the new refusal is needed in `volume`/`area` — the two `f64` names — and the
test that pins it must accept either sentence, because the older refusal fires first for a body that has a
curved face at all.
