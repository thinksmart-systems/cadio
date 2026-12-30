# 0039 — A torus and a revolution are surfaces, and M2 closes on them

Status: accepted (2026-12-01)

## Context

ADR 0036 wrote down what a swept surface is and said, in its own path, that `SurfaceDef::Revolution`
comes "by the same argument — and with it the cone and the torus this reader still refuses, since both
are a line or a circle turned about an axis". That sentence is the last rung of M2: the reader and the
kernel can name an `ELLIPSE` and a `SURFACE_OF_LINEAR_EXTRUSION`, and there is still no `TOROIDAL_SURFACE`
and no `SURFACE_OF_REVOLUTION` behind them.

Two shapes are missing, and they are missing for different reasons:

- **A torus is not a curve carried along anything.** It is one shape with two radii, and a `BRep` that
  states one has to answer for it in the same way it answers for a sphere: an exact point, an exact
  curvature, an exact area and an exact volume. Writing it as `Revolution { generator: circle }` would
  describe the same point set and make every consumer integrate a general revolution to recover a closed
  form it already knows — and `TOROIDAL_SURFACE` in a file states two radii, not a generator.
- **A surface of revolution is a generator and an axis**, exactly as an extrusion is a generator and a
  direction. `SURFACE_OF_REVOLUTION` states the curve and the axis; a file that names it has no other
  description to give, and a reader that cannot hold one refuses the whole body.

Both are also the operators the M2 exit gate is stated on: a **Cylinder × Torus** crossing (a non-planar
space curve), a **Plane × Torus** section, and a **Plane × Revolution** section, each marched by
`ssi::intersect_surfaces` and checked point by point in three dimensions and in both parameter planes.

## The decision

**Two variants, each with its own stated parameter frame.**

```rust
SurfaceDef::Torus {
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
}
SurfaceDef::Revolution {
    axis_origin: Point3,
    axis_dir: Vector3,
    generator: Box<CurveDef>,
}
```

### The torus's frame

`centre` is the centre of the **tube's centre circle**, which lies on the axis; `axis` is that circle's
normal; `major_radius` is `R`, the circle's radius; `minor_radius` is `r`, the tube's. The frame is the
one `CurveDef::basis(axis)` already states, so a torus, a cylinder and a circle about one axis agree
where their angles start:

```text
(e₁, e₂) = CurveDef::basis(axis)           radial(u) = e₁ cos u + e₂ sin u
p(u, v)  = centre + (R + r cos v)·radial(u) + r sin v·axis
(u, v)   ∈ [0, τ) × [0, τ)
```

- **`u` is the azimuth round the axis and `v` is the angle round the tube.** `v = 0` is the **outermost
  equator**, `centre + (R + r)·radial(u)`; `v = π/2` and `v = 3π/2` are the two crowns; `v = π` is the
  inner equator. Both parameters are whole turns, so `period()` is `(Some(τ), Some(τ))`.
- **The partials and the normal are closed forms.** `∂_u p = (R + r cos v)·tangent(u)` and
  `∂_v p = r(−sin v·radial(u) + cos v·axis)`, so `∂_u p × ∂_v p = r(R + r cos v)·n` where
  `n = cos v·radial(u) + sin v·axis` is the unit normal **pointing away from the tube's centre circle**.
  On a ring torus (`R > r > 0`) that cross product is a positive multiple of `n` at every point, so the
  frame normal and the outward normal are the same vector — the convention `SurfaceSample::normal` is
  already written in.
- **The principal curvatures are the two circles' own.** The tube gives `κ_v = −1/r` and the ring gives
  `κ_u = −cos v / (R + r cos v)`, both signed against the **outward** normal — the sign a sphere's
  `−1/R` has. Hence `K = cos v / (r(R + r cos v))`: **positive on the outer equator, exactly zero on both
  crowns, negative on the inner equator**. A ring torus never divides by zero; a spindle (`r > R`)
  pinches where `R + r cos v = 0`, and that one point is answered with a finite stand-in and a comment
  rather than a `NaN` that would poison every later measurement of the body.
- **A torus is bounded geometry**, so a face that states no parameter box is the **whole ring** rather
  than a refusal: unlike a plane or a cylinder, the whole torus is the only piece it can be.

### The revolution's frame

`axis_origin` is a point on the axis, `axis_dir` is its direction, and `generator` is the `CurveDef` in
its own normalized parameter `v ∈ [0, 1]`, exactly as an extrusion reads one:

```text
p(u, v) = axis_origin + Rodrigues(generator.point_at(v) − axis_origin, axis_dir, u)
∂_u p   = axis_dir × (p − axis_origin)
∂_v p   = Rodrigues(generator'(v), axis_dir, u)
(u, v)  ∈ [0, τ) × [0, 1]
```

- **`u` is the turning angle and `u = 0` places the generator where it is stated.** That is what makes
  `eval` and the inverse one map: an inverse cannot subtract a constant the surface never stated, and a
  generator need not be planar, so "the generator's own meridian plane" is not a datum the surface can
  derive. The angle is therefore measured **from the generator as given**, and `u` closes with period
  `τ`.
- **`v` closes only when the generator does**: `Some(1.0)` for a `Circle` or an `Ellipse` of one whole
  turn and for a spline whose ends coincide within `1e-9`, and `None` for a `Line` — a line never comes
  back. `period()` says exactly that.
- **The curvature is the revolution's differential geometry, not a difference.** With
  `∂_uu p = axis × ∂_u p`, `∂_uv p = axis × ∂_v p` and `∂_vv p` the generator's second derivative turned
  with it, the two fundamental forms give `K` and `H` in closed form and the principal curvatures follow.
  The generator's first and second derivatives are exact for every generator the model states: closed
  forms for a `Line`, a `Circle` and an `Ellipse`, and for a `Nurbs` the homogeneous de Boor derivative
  the curve's own point already comes from — so a rational spline's curvature is the sphere's `1/R²`,
  not a difference quotient's idea of it. Only a `CylinderSeam`, a solved quartic with no stated
  derivative, is read by a second-order difference, and it says so where it is read.
- **A point on the axis is a pole**: `∂_u p` vanishes there, the frame collapses, and the answer is a zero
  normal and zero curvature — the convention a sphere's poles already have — never a division by zero.

### What each consumer answers

Every existing consumer of `SurfaceDef` takes a position, and the acceptable positions are still *answer
it* or **refuse it by name** (ADR 0036). The refusals below are asserted, not implied.

| Consumer | Position |
| --- | --- |
| `surface_eval` | **Answers.** Exact `eval`, `curvature`, `period`, `invert` and `closest_point`. The torus separates into its azimuth and its tube's own circle; the revolution searches the generator's one parameter in the meridian half-plane and reports the distance to the **parallel circle**, so the search is over two numbers. A **bounded** torus is not the whole ring: when the free azimuth's nearest representative falls outside the face's box, clamping the angle would name a meridian the point never stands on, so the two boundary meridians are evaluated with their own tube angle `atan2(along, p·radial(u_b) − R)` and the closer 3D point wins. |
| `tessellate` | **Answers.** A grid over the face's own `(u, v)` box. A direction whose box is exactly one period wraps instead of meeting a rim, so a whole torus is one watertight ring: `is_closed` holds and its mesh weighs the ring. Each cell is oriented by **its own** sample — a torus's normal turns a whole turn as the tube is walked, so one normal for the face would turn half the ring inside out and the mesh would weigh nothing — and the degenerate-cell floor is a fraction of the patch's own **extent**, so a ring far below a millimetre keeps the cells a metre-scale one would. |
| `mass` | **Answers.** A whole torus is `2π²Rr²` in volume and `4π²Rr` in area, in closed form. A trimmed piece of either surface is the divergence integral `(1/3)∬ p · (∂_u p × ∂_v p) du dv` over the face's own box — exact for the surface, converged by a midpoint rule — and `area` is `∬ |∂_u p × ∂_v p| du dv`. A torus without an axis and two positive finite radii, or a revolution without an axis and a finite generator, is **refused by name** before any number is produced — and so is a **spindle** torus, `R < r`, which passes through itself and bounds no single region, so `2π²Rr²` is not a weight it has. |
| `overlap` | **Answers where it is analytic, and refuses to guess.** A plane further from the centre than `R√(1 − a²) + r` (`a` the axis's share of the normal) misses the torus. Two tori are the same surface only when their **centres** coincide (within the linear tolerance), their axes are parallel, and their radii agree — a torus is *not* translation invariant along its axis, because `centre` is the centre of the tube's centre circle, so a ring a step up the axis is a different ring. For coaxial rings, compare the distance between the tube centres in a meridian plane with the sum and absolute difference of their radii. External and internal tangencies give a circle. The same contact occurs at an axial extreme against a plane or a radial extreme against a coaxial cylinder. Rings off one axis are disjoint when the balls they sit inside miss. |
| `ssi` | **Answers.** `checked_surface` reads both new variants, and `classify_surfaces` returning `None` sends an unclassified pair into the same broad phase and march every other pair uses. For circular contact, clip the circle to both parameter boxes before reporting the shared arcs, an isolated point or a miss. The M2 crossing tests still require that cylinder × torus, plane × torus and plane × revolution each land on a branch with `max_error ≤ tolerance.linear` and three curves that name one point. |
| `pcurve` | **Answers.** `point_at` and `parameters` state both surfaces' pairs, and the wrapping rule is the **evaluator's** `period()`, not a second list: a torus wraps both parameters, a revolution wraps `u` and wraps `v` only when its generator closes. A revolution's `parameters` **is** the evaluator's `closest_point`, because the generator's parameter has no closed-form inverse for every kind of generator and two definitions of "where a point stands" would be two answers. |
| `validate` | **Answers.** A boundary curve stands on its face's surface by the evaluator's own projection — one definition, so a pcurve and a check cannot disagree. |
| `intersect` | **Refuses by name.** A torus's sections are quartics and a revolution's are not conics this module states; `ssi::intersect_surfaces` marches them against a boxed face, and saying so is the point. |
| `nurbs_intersect` | **Refuses by name.** Its `Analytic` evaluator reads an analytic surface's parameters through its own frame, which these two answer elsewhere; marching them there would read a `(u, v)` as a plane's. |
| `boolean`, `solid_boolean`, `fillet*`, `shell` | **Refuse by name** where a cell decomposition needs the surface's own parameterisation. `cut` already states that its tool is a cylinder, and a torus or a revolution as a tool is refused with the same sentence. |
| `hlr` | **Reports a stated limit.** A sustained silhouette is a curve of its own this view does not state yet; the face's **boundary** edges are still extracted, so a face is not lost — only its interior outline is absent, which is a limit rather than a wrong line. |
| `step` (writer) | **Refuses by name.** A torus is written as `TOROIDAL_SURFACE` and a revolution as `SURFACE_OF_REVOLUTION`; neither arm exists yet, and the reader states neither either, so the gap is on both sides and is said rather than guessed. |
| `app::measure` | **Answers.** A torus reports its two radii; a revolution reports itself as a revolved surface; a mate anchor refuses both by name, as it already refuses a cone and a sphere. |

## What would prove this wrong

- **If the revolution's curvature needed a second derivative the curve cannot state**, the honest shape
  would be to keep a spline generator out of `SurfaceDef::Revolution` and carry the face as a tessellated
  surface with a stated error. The measurement that decides it is the one this change ships: a rational
  spline circle revolved into a sphere must state `K = 1/R²` and `H = ±1/R` to `1e-11` — a difference
  quotient's error would show there first — beside a sculpted spline vase whose `K` changes sign across
  its own bulge. If the sphere needed a step so fine that the answer moved with it, the variant would
  not be a model citizen.
- **If a torus's frame normal ever disagreed with its outward normal on a body the kernel builds**, the
  sign convention `SurfaceCurvature` is written in would be a per-shape accident rather than one rule.
  The check is the `K` signs on the three zones — positive outside, zero on the crowns, negative inside —
  which only hold together if both conventions are the outward one.
- **If a whole torus's mesh needed a seam to close**, the "one period wraps" rule would be wrong and a
  torus would be a sheet with a rim. The check is `is_closed` on a one-face torus and a mesh volume
  within the chord error of `2π²Rr²`.
- **If a consumer silently treated either surface as something it is not** — a plane, a cylinder, a
  parametric patch — the refusal table above is the evidence, and each refusal is a case in the tests.

## Consequences

- `cadio-model` gains `SurfaceDef::Torus` and `SurfaceDef::Revolution`, their constructors, and
  `translated`/`rotated_about` arms: a torus moves its centre and turns its axis; a revolution moves its
  axis's point and its generator, and turns both its axis and its generator.
- `cadio-kernel` answers for both through `surface_eval`, `tessellate`, `mass`, `overlap`, `pcurve`,
  `ssi`, `validate` and `hlr`, and refuses them by name in `intersect`, `nurbs_intersect` and the boolean
  closures. A bounded torus's projection is decided on its boundary meridians, a revolution's inverse is
  the evaluator's own, and three places that had an absolute number where a relative one belonged — the
  degenerate-cell floor, the curvature denominator, and the coincidence test between two tori — are
  stated relative to the geometry they judge.
- `cadio-exchange`'s writer refuses both by name until `TOROIDAL_SURFACE` and `SURFACE_OF_REVOLUTION`
  are written; the reader does not state them either, so no file round-trips to a shape the writer cannot
  produce.
- **M2 closes here.** The analytic surface set the kernel answers for is plane, cylinder, cone, sphere,
  torus and surface of revolution, each with an exact evaluator, exact mass properties where a closed form
  exists, a mesh, a pcurve frame and a marched intersection. The remaining surface work — `Offset` — is
  M4's, and it is deliberately absent.
