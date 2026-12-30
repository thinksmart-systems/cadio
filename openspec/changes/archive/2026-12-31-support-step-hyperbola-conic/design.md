# Design: Exact STEP `HYPERBOLA` Conic Curve Closure

## 1. Mathematical Formulation (Exact Rational Degree-2 NURBS)

ISO 10303-42 defines `HYPERBOLA` (`#id = HYPERBOLA(name, position, semi_axis, semi_imag_axis)`) on the positive branch in local frame `(O, X, Y)` (where `Y = N × X` in 3D from `AXIS2_PLACEMENT_3D`, or `Y = (-X.y, X.x)` in 2D from `AXIS2_PLACEMENT_2D`):

```text
P(t) = O + a * cosh(t) * X + b * sinh(t) * Y,   a > 0, b > 0, t in (-inf, +inf)
```

For any finite parameter interval `[t0, t1]` (`t0 != t1`, supporting both `t1 > t0` and reversed `t1 < t0`), let `t_m = (t0 + t1) / 2`, `alpha = (t1 - t0) / 2`, and `U = P(t_m) - O = a * cosh(t_m) * X + b * sinh(t_m) * Y`. The rational quadratic Bezier curve with control points and weights:

- `C0 = P(t0)` with weight `w0 = 1`
- `C1 = O + U / cosh(alpha)` (the exact intersection of the tangents at `t0` and `t1`) with weight `w1 = cosh(alpha) >= 1`
- `C2 = P(t1)` with weight `w2 = 1`

evaluates for every `u in [0, 1]` to:

```text
B(u) = ((1 - u)^2 * C0 + 2 * u * (1 - u) * w1 * C1 + u^2 * C2)
       / ((1 - u)^2 + 2 * u * (1 - u) * w1 + u^2)
```

Setting `s = (1 - u)^2 + u^2` and `p = 2 * u * (1 - u)`, the coordinates in the `(U, V)` hyperbolic frame satisfy `((s * cosh(alpha) + p)^2 - ((2u - 1) * sinh(alpha))^2) = (s + p * cosh(alpha))^2` identically for all `u in [0, 1]`. Thus `B(u)` lies **exact to floating-point precision** (`~1e-15`) on the hyperbola branch for every `u`, runs monotonically from `P(t0)` at `u = 0` to `P(t1)` at `u = 1`, and requires zero approximation or sampling.

### Sub-Arc Subdivision & Conditioning Guard

To prevent ill-conditioned rational weights when `|t1 - t0|` is large, `[t0, t1]` is uniformly subdivided into `N = ceil(|t1 - t0| / 1.0)` sub-arcs (`N >= 1`), assembled into a single clamped degree-2 rational `NurbsCurve` (or `NurbsCurve2`) with `2N + 1` control points, weights `[1, w_0, 1, w_1, ..., 1]`, and knot vector `[0, 0, 0, 1/N, 1/N, ..., (N-1)/N, (N-1)/N, 1, 1, 1]`. Each sub-arc satisfies `1 <= w_k <= cosh(0.5) ~= 1.12763`. Spans exceeding `128` sub-arcs or producing non-finite hyperbolic coordinates are refused with `StepError::Unsupported`.

## 2. Analytic Inversion & Strict Validation

Because `y(t) = b * sinh(t)` is strictly monotone on `(-inf, +inf)`, any candidate point `Q` has a unique closed-form seed `t = asinh(((Q - O) · Y) / b)`, optionally polished by up to 4 damped Newton steps minimizing `||P(t) - Q||^2` so extreme aspect ratios (`a >> b`) recover exact orthogonal distance.

Validation and refusal boundaries:
- **Parse-time (`part21_parse.rs`)**: `semi_axis` and `semi_imag_axis` must be finite and strictly positive (`> 0.0`), else `StepError::Unsupported`.
- **Edge bounding (`part21_shells.rs`, `hyperbola.rs`)**: Both `EDGE_CURVE` vertices must lie on the positive branch within `bounded_tol` (off-plane, off-curve, or negative-branch vertices are refused with `StepError::Unsupported`; residuals in `(strict_limit, bounded_tol]` widen vertex/edge tolerance symmetrically with `CIRCLE` and `ELLIPSE`). Zero-length trims (`|t1 - t0| <= 1e-12`) are refused.
- **`TRIMMED_CURVE` (`basis_curves.rs`, `hyperbola.rs`)**: Dimensionless `PARAMETER_VALUE` trims are used directly without length or angle scaling; `CARTESIAN_POINT` trims invert analytically and validate curve residual; missing start/end trim refuses with `StepError::Unsupported`.
- **2D `PCURVE` (`basis_curves.rs`, `hyperbola.rs`)**: Supports both `TRIMMED_CURVE`-wrapped and untrimmed 2D `HYPERBOLA` pcurves (such as OCCT/FreeCAD planar pcurves in `H15`), aligning STEP `PLANE` `AXIS2_PLACEMENT_3D` bases to Cadio's `SurfaceDef::Plane` basis, deriving untrimmed bounds from the 3D edge endpoints, transforming control points through the affine surface-parameter map, respecting `EDGE_CURVE.same_sense`, and gating acceptance on `cadio_kernel::pcurve::agrees`.
- **Re-export**: Imported hyperbolic edges live as exact rational degree-2 `CurveDef::Nurbs` and serialize as standard ISO 10303-21 complex rational B-spline curves, preserving volume, topology, HLR, and independent OCCT 7.9.3 STEP readback with zero approximation error.
- **Out-of-closure refusal contract**: Entities outside the STEP subset (such as `CLOTHOID`) remain strictly refused by name via `StepError::Unknown { entity }`.

## 3. Stage-2 Edge Fillet Candidate Ranking (`wild_step_bench.rs`)

`probe_edge_fillet` previously probed only the first 32 STEP-ordered edges (`body.edges.iter().take(32)`), which on heavily pre-filleted parts (`H02`, `H24`) are dominated by smooth tangent blend seams and single-face periodic seams. Ranking candidate edges by topology and dihedral sharpness — filtering to two-distinct-face manifold edges and prioritizing crisp non-tangent edges (`||n0 × n1|| > 0.15`, preferring analytic `Line`/`Circle` edges first) within the same 32-candidate probe cap — tests genuinely filletable edges deterministically without increasing runtime on passing parts.
