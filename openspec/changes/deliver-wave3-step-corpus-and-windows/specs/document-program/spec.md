## ADDED Requirements

### Requirement: STEP reader closes TRIMMED_CURVE, COMPOSITE_CURVE, SURFACE_CURVE, and CONVERSION_BASED_UNIT scaling

`cadio-exchange::step` (`basis_curves.rs`, `units.rs`) SHALL decode `TRIMMED_CURVE` (parameter and point trims across edges, pcurves, and surface generators), `COMPOSITE_CURVE`, `SURFACE_CURVE` (with paired `PCURVE`s), and `CONVERSION_BASED_UNIT` length/angle scaling across parts and assemblies. Disconnected or out-of-closure entities SHALL refuse with `StepError::Unsupported`.

#### Scenario: Trimmed, composite, and surface basis curves import accurately with exact bounds

- **WHEN** `read_step_with_report` imports AP214/AP242 STEP payloads using `TRIMMED_CURVE` (including as a `SURFACE_OF_REVOLUTION` or `SURFACE_OF_LINEAR_EXTRUSION` generator), `COMPOSITE_CURVE` multi-segment chains with mixed `.T.`/`.F.` `same_sense`, and `SURFACE_CURVE` entities carrying paired `PCURVE`s
- **THEN** each body imports cleanly without `StepError::Unsupported`, passes `validate()`, matches exact analytical volume/extents within `1e-4` relative error, and retains synchronized `PCurve`s

#### Scenario: Imperial and mixed CONVERSION_BASED_UNIT files scale consistently across geometry and assembly transforms

- **WHEN** `read_step_with_report` or `read_assembly_with_report` imports STEP files declared in `INCH`, `FOOT`, `CENTIMETRE`, or `METRE` via `CONVERSION_BASED_UNIT` / `SI_UNIT` including NURBS control points, circle/torus radii, vector lengths, and `ITEM_DEFINED_TRANSFORMATION` translations
- **THEN** all resulting millimetre coordinates, extents, volumes, and assembly placements agree with exact unit-converted ground truth within `1e-6` relative error

#### Scenario: Disconnected composite curves or unknown conversion factors refuse explicitly

- **WHEN** a STEP file contains a `COMPOSITE_CURVE` with a gap exceeding tolerance between consecutive segments, a zero/non-finite `CONVERSION_BASED_UNIT` factor, or an out-of-closure entity such as `HYPERBOLA`
- **THEN** the STEP reader returns `StepError::Unsupported` naming the offending entity ID and reason with zero panics

### Requirement: Clean-provenance 100+ dirty-STEP regression corpus gates healing diagnostics and Open CASCADE readback

`cadio-exchange` SHALL maintain a clean-provenance (`docs/provenance.md`), deterministic `>= 105`-case dirty AP214/AP242 STEP regression corpus covering all 10 defect and entity classes. Recoverable cases MUST heal with explicit Check -> Clean diagnostics and pass independent Open CASCADE STEP readback with zero false passes; unrecoverable cases MUST refuse deterministically without panicking.

#### Scenario: 100+ dirty-STEP regression suite executes deterministically with zero panics and explicit healing scorecards

- **WHEN** `cargo test --offline --locked -p cadio-exchange --test step_interop_corpus` and `step_corpus_bench` execute the full `>= 105`-case dirty-STEP corpus across all 10 defect categories
- **THEN** every case completes with zero panics, recoverable cases report exact pre/post Check -> Clean healing metrics and pass `validate()` + watertight tessellation, intentionally unrecoverable negative controls report explicit structured refusals, and two consecutive runs produce identical scorecards

#### Scenario: Healed and secondary-filleted STEP re-exports pass independent Open CASCADE readback

- **WHEN** healed dirty-STEP bodies and secondary-filleted `bored-bspline-cap.step` and `single_solid.step` solids are re-exported via `write_step` and checked by `scripts/check-step-transfer.sh` (Open CASCADE readback)
- **THEN** Open CASCADE reads back every exported file as a valid closed solid whose volume matches Cadio's exact B-Rep volume within `1e-3` relative error with zero false passes
