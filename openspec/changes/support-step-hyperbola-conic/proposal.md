## Why

Real-world mechanical STEP files exported by Open CASCADE, FreeCAD, and build123d emit ISO 10303-42 `HYPERBOLA` conic curves whenever a planar face intersects a conical bevel or chamfer (for example hexagonal flange nuts, gimbal camera yokes, and chamfered pump housings). Until now, `cadio-exchange` refused `HYPERBOLA` with `StepError::Unknown`, blocking the final remaining Stage-1 import gaps across both the 50-case `wild-step` corpus (`W05`) and the 24-case real-world `open-hardware-step` corpus (`H15`, `H21`).

Every finite arc of a hyperbola is mathematically exact as a rational quadratic Bezier / degree-2 NURBS curve, so `cadio-exchange` can admit `HYPERBOLA` with zero geometric approximation error and without altering core `cadio-model::CurveDef` contracts.

## What Changes

- Expand the `cadio-exchange::step` conic curve closure to parse and decode ISO 10303-42 `HYPERBOLA` entities in 3D `EDGE_CURVE`s, `SURFACE_CURVE` wrappers, `TRIMMED_CURVE`s (parameter and point trims, including nested and offset basis curves), surface generators (`SURFACE_OF_LINEAR_EXTRUSION` / `SURFACE_OF_REVOLUTION`), and 2D `PCURVE`s.
- Represent every bounded hyperbolic arc as an exact rational degree-2 `CurveDef::Nurbs` (3D) or `PCurve::Nurbs2` (2D), subdividing large parameter spans so rational weights stay numerically well-conditioned (`w = cosh(dt/2) <= cosh(0.5)`).
- Enforce strict refusal contracts for invalid or degenerate `HYPERBOLA` definitions (non-positive or non-finite semi-axes, off-curve / wrong-branch vertices, missing trims, degenerate zero-length trims, or unbounded hyperbolic overflow) via `StepError::Unsupported`, while keeping out-of-closure STEP entities such as `CLOTHOID` explicitly refused by name with `StepError::Unknown`.
- Improve Stage-2 local-edit candidate edge ranking in `crates/cadio-exchange/examples/wild_step_bench.rs` to prioritize sharp non-tangent two-face edges on pre-filleted parts while keeping runtime strictly bounded.
- Update refusal-contract fixtures/documentation (`docs/architecture.md`, `cadio-exchange` and `cadio-app` refusal tests) to use `CLOTHOID` as the out-of-closure example, and add end-to-end regression coverage for `W05`, `H15`, `H21`, and synthetic hyperbola edge cases.

## Impact

- Affected spec: `document-program` (STEP reader basis-curve and conic closure).
- Affected crates: `cadio-exchange` (STEP reader, benchmark harness, integration tests) and `cadio-app` (updating the two `HYPERBOLA` refusal test assertions to `CLOTHOID` so `StepError::Unknown` coverage stays intact).
- Zero changes to `cadio-model::CurveDef` or `cadio-kernel::boolean` / `surface_intersection` closures (plane-cone analytic `surface_intersection` continues to refuse unbounded hyperbola sections by name).
