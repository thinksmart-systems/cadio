## ADDED Requirements

### Requirement: Kernel closes secondary edge fillets on curved imported STEP bodies while preserving holed trims

`cadio-kernel::blend::imported_fillet` SHALL close constant-radius edge fillets on `bored-bspline-cap.step` (holed-trim fillet loop) and `single_solid.step` while preserving internal hole loops (`Loop::internal = true`), re-synchronizing 3D curves and 2D `PCurve`s, passing `validate()`, and refusing radii that invade adjacent bores.

#### Scenario: Secondary edge fillet on bored-bspline-cap.step preserves the bore loop and passes validation

- **WHEN** `cadio-kernel` imports `fixtures/exchange/bored-bspline-cap.step` and applies a secondary edge fillet to a valid outer perimeter edge adjacent to the holed B-spline top cap
- **THEN** the filleted solid passes `validate()` as a closed manifold `BodyKind::Solid`, meshes watertightly, preserves the Ø6 internal bore loop intact with synchronized `PCurve`s, reduces volume strictly by the analytic fillet relief within tolerance, and re-exports to STEP readable as a valid closed solid by independent Open CASCADE readback

#### Scenario: Secondary edge fillet on single_solid.step succeeds deterministically after imported orientation normalization

- **WHEN** `cadio-kernel` imports the curved `single_solid.step` regression fixture and runs secondary edge filleting on a valid model edge
- **THEN** the filleted solid passes `validate()` with closed manifold topology, watertight tessellation, K0 byte-identical repeat construction, and independent Open CASCADE STEP readback agreement within `1e-3` relative volume

#### Scenario: Over-radius fillet invading an adjacent bore or degenerate edge refuses cleanly

- **WHEN** a caller requests a fillet radius on `bored-bspline-cap.step` large enough to encroach on the internal bore rim or specifies a zero/negative radius
- **THEN** the kernel refuses with `KernelError::Unsupported` or `KernelError::Degenerate` naming the violated boundary rather than dropping the internal hole loop or emitting an open shell

### Requirement: Check-to-Clean healing diagnoses and repairs dirty imported shells with explicit pre and post defect counts

`cadio-kernel::heal` (`HealOptions::industrial()`, including `heal::pcurve_repair`) SHALL run deterministic Check -> Clean -> Check healing across slivers, unsewn gaps, inverted orientations, missing/divergent `PCurve`s, degenerate poles, and split periodic seams. Healing SHALL return a `HealReport` with exact pre/post counts and MUST NOT drop valid faces to hide unrecoverable gaps.

#### Scenario: Dirty imported shells with slivers, micro-gaps, inverted orientations, and divergent PCurves heal cleanly

- **WHEN** `heal_body` with `HealOptions::industrial()` processes dirty solids exhibiting (a) sliver faces `<= 1e-2 mm`, (b) open boundary seams with gaps `<= 5e-2 mm`, (c) inverted `ADVANCED_FACE` / shell orientations, and (d) missing or perturbed `PCURVE`s on analytic and NURBS faces
- **THEN** `HealReport` records the exact non-zero pre-heal defect counts and zero post-heal defects for each repaired class, the healed body passes `validate()` with positive volume and synchronized `pcurve::agrees`, and repeat runs produce byte-identical topology

#### Scenario: Unrecoverable open gaps exceeding tolerance report remaining defects honestly

- **WHEN** `heal_body` processes a shell with a macroscopic missing face or gap exceeding the configured `sew_tolerance`
- **THEN** `HealReport` reports the exact remaining `open_edges > 0`, leaves the shell explicitly classified as non-solid / failing closed-manifold validation, and does not fabricate synthetic geometry or drop intact faces
