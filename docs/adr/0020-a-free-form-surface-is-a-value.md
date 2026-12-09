# A free-form surface is a value, and the kernel evaluates it

K1 begins the kernel's widest honest gap: a model that cannot carry a free-form surface is not
a general-purpose B-Rep kernel, however exact its planes. This records the shape of the first slice and
what it deliberately does not claim.

## Decision

**`SurfaceDef::Nurbs(Box<NurbsSurface>)` in the model; evaluation in the kernel.**

- The model holds the control net, weights and two knot vectors, and checks their shape:
  a rectangle of control points, positive finite weights, non-decreasing knots carrying
  `control + degree + 1` entries, a degree of at least one. It does not evaluate anything —
  evaluation is the kernel's job, as it already is for planes, cylinders and cones.
- The kernel evaluates in homogeneous coordinates and divides once, returning the point and
  both partial derivatives; the normal is their cross product. A finite difference would be
  only as good as its step, and the test that matters is a plane, a cylinder and a cone
  written as NURBS matching their closed forms to 1e-12 (and the cone's normal to 1e-9).
- `SurfaceDef` is no longer `Copy`. The spline is boxed so the analytic cases stay cheap, and
  the alternative — a per-body table indexed by a handle — would have kept `Copy` at the cost
  of every surface lookup needing its body.
- Mass on a free-form face is Gauss-Legendre quadrature over the patch's own parameters, and
  the capability says "converges" rather than "exact". There is no closed form for a general
  patch, and inventing a number by pretending otherwise is the failure mode this project
  refuses.
- STEP: `B_SPLINE_SURFACE_WITH_KNOTS` is written and read for the polynomial case, and the
  control points come back bit-exact. A **rational** surface is refused in words, because STEP
  states one as the complex instance `RATIONAL_B_SPLINE_SURFACE` and writing the weights away
  would silently change the geometry.

## Why read-only first, and what it costs

Read-only first because the representation is the join key: STEP, tessellation and mass
properties all read a surface, and none of them can be written against a type that does not
exist yet. Making the evaluator exact — a plane, a cylinder and a cone written as NURBS match
their closed forms to 1e-12 — is what proves the new type is not a second-class citizen before
anything depends on it.

The cost was paid in three places, and each is now either closed or a refusal rather than a guess.
A **trimmed** free-form face is meshed: its loops are inverted into the surface's parameter domain,
the region between them is triangulated there, and each parameter maps back keeping the loop's own
sample, so a slab with free-form caps and a hole closes at its closed form (`nurbs::invert`,
`tessellate::trimmed_patch`), and two free-form surfaces are met along a **marched** curve
(`nurbs_intersect::free_form_intersection`: seeded where the grids cross, projected onto both
surfaces, stepped along the direction they share, every sample on both to the tolerance asked for —
`surface_intersection` answers a spline pair through it, and refuses a spline against an analytic
surface by name). Where the surfaces are tangent the march stops, and the loops are finished
afterwards by walking past each touch and ordering the arcs of one plane by their own angle — the loops
of a crossing are ellipses, so nothing is fitted.
What remains refused by name is a free-form **boolean** — no cell decomposition trims a face with a
sampled curve — and a **rational** patch **written to STEP**. A model that carries a surface it cannot cut or export is more useful than one that
approximates its way past each, but it is not free: the closure text, the roadmap and the divergence
register carry those two gaps so nobody discovers them in a file that will not open.

**What "general-purpose B-Rep representation" means once this lands:** a kernel that can state a free-form
surface as a value, evaluate it to a point and two partials exactly, mesh it under a tolerance,
and carry it through an exchange format without losing a control point — and that says, in the
same breath, which operations do not yet read it.

## What a free-form surface does, and what stays a refusal

Some of what this slice first listed here has since been delivered — a trimmed face is meshed through
its parameter domain — and the rest is still refused by name. The list says which is which.

- **The mesh is a grid with boundary layers.** The step count comes from the patch's own size
  and the tolerance, and layers are added near each edge from the **boundary curve's own bow** —
  read from the boundary control points only, never the interior — so the first layer sits where
  the boundary is a tolerance clear of its chord. Two patches sharing an edge hold the same
  boundary control points and therefore derive the same layers, which is what keeps the mesh
  watertight.
- **Tessellating a *trimmed* free-form face**: a grid over a whole patch is tessellated (a
  pillow of two patches meshes closed, and its volume agrees with the mass properties and
  converges as the tolerance tightens), and a face **with inner loops** is meshed through its own
  parameter domain: each loop's samples are inverted, the region between them is triangulated there,
  and each parameter maps back keeping the loop's own sample, so the chords the face draws on its
  boundary are the ones its neighbour draws. A slab whose caps are free-form patches with a
  10 × 10 hole closes at 6 000 mm³ and 3 800 mm², its closed forms. A trim sample that is not on its
  own surface is refused by name.
- **A corner cell is split through its own corner** when a patch is meshed. Otherwise the
  diagonal would join the two boundary vertices, and in a closed body of two patches that
  diagonal is the same segment twice in one mesh — the closure check caught it, which is why
  the rule exists rather than being discovered later by a file that would not print.
- **Intersecting one**: a surface-surface intersection with a free-form face needs a numerical
  search with a convergence argument, which is a different module and a different evidence
  standard. `surface_intersection` refuses it by name.
- **Degree modification, fitting, patch concatenation**: standard NURBS workflows require
  degree elevation, surface interpolation, and multi-patch NURBS joining, and a boolean will need the first
  of them. Named as the next step, not pretended.

## What would make this wrong

A canonical surface expressed as NURBS that our evaluator places more than 1e-12 from its
closed form; a STEP round trip that loses a control point's exact value; or a claim of
"free-form support" anywhere in the docs that outruns these two behaviours.
