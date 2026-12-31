## Context

Interactive kinematic assemblies containing helical springs require two coupled capabilities:
1. A precise, fast, watertight B-Rep coil spring primitive that avoids boolean-cut instabilities and exports cleanly to external CAD kernels (OCCT 7.9.3 via STEP AP214/AP242).
2. A transactional dirty-body incremental rebuild tier in `Session` that updates both rigid mate placements and dependent primitive bodies in-place without rebuilding untouched rigid parts or resetting Studio RT acceleration structures on release.

## Goals / Non-Goals

- **Goals**:
  - Exact watertight manifold B-Rep helical coil springs (`Open` and `ClosedAndGround`, right-handed and left-handed) with zero self-intersection, exact planar end caps, analytical volume parity, and clean OCCT 7.9.3 STEP transfer.
  - Explicit structured domain refusals for invalid spring dimensions (`mean_diameter <= wire_diameter`, non-positive dimensions/turns) and coil bind (`working_length <= solid_height` + clearance guard) with zero state mutation.
  - Sub-25 ms release rebuild + tessellation for an 8-turn spring so live Focus sliders, viewport Slider joint gizmos, and Play/Loop playback stay responsive.
  - Dirty-body incremental rebuild fast path skipping all untouched rigid parts, matching cold full-document replay bit-for-bit on volume, world bounds, solved placements, and BOM, while preserving untouched `Arc<Body>` pointers and `RtScene` templates/definition IDs and committing one atomic undo step with zero Studio RT flash-back.
  - Official 8th built-in `.rs` custom feature package (`cadio.dsl/coil_spring`) and a zero-clash 38 mm travel coil-over shock absorber showcase (`examples/showcase/coilover_shock_absorber.rs`).
- **Non-Goals**:
  - Arbitrary conical/barrel variable-radius springs or non-circular wire sections (deferred to future extensions).
  - Partial incremental rebuild of arbitrary multi-body boolean chains or projected sketches (those continue to fall back cleanly to full replay).

## Decisions

### 1. Exact Parametric Helical Pipe & Ground-End B-Rep Construction
- Represent the circular wire cross-section in two half-circle strips (`u` = exact rational degree-2 NURBS of two 90° arcs, 5 control points) per axial chunk (`<= 1.0` turn, `v` = clamped degree-3 B-spline with uniform stations).
- Splitting circumferentially into two strips ensures every wall face is a 4-sided topological quad with 4 distinct edges and 2 distinct vertices per edge (zero self-loop edges, zero periodic seam singularities in OCCT, exact closed-shell Euler check `V - E + F = 2`, and fast `Region::Full` tensor-grid tessellation without trimmed-patch Newton inversion).
- For `SpringEndStyle::Open`, the centerline runs from `z_0 = r * cos(alpha)` to `L - r * cos(alpha)` with constant pitch so the exact Z extent is `[0, L]` and both end caps are exact circular `SurfaceDef::Plane` faces perpendicular to the helix tangent.
- For `SpringEndStyle::ClosedAndGround`, the elevation profile spans `total_coils = active_coils + 2.0`: a smooth `0.75`-turn bottom ground zone (`z_c(s) = r * sin^2(pi/2 * s)`), a `0.25`-turn monotone Hermite transition to active pitch `P = L / (active_coils + 2.0)`, `active_coils` constant-pitch active turns, and symmetric top transition and top ground zone. At `z = 0` and `z = L`, the clipped cross-section meets the ground plane with a non-zero finite V-angle at lift-off (`cos(alpha)` linear in `1 - s`), producing exact `SurfaceDef::Plane` ground faces and vertical semicircular tip caps with zero degenerate cusps and exact `1e-16` coplanarity of all ground boundary control points.

### 2. Coil-Bind & Geometric Validation Contract
- `solid_height_mm`: `(active_coils + 1.0) * wire_diameter_mm` for `Open`, `(active_coils + 2.0) * wire_diameter_mm` for `ClosedAndGround`.
- Refuse with typed `SpringError::CoilBind` whenever `working_length_mm <= solid_height_mm + clearance_guard` or perpendicular inter-coil spacing `pitch * cos(alpha) <= wire_diameter_mm * (1.0 + 1e-3)`.
- Refuse `mean_diameter_mm <= wire_diameter_mm`, negative `travel_mm`, `compressed_length_mm > free_length_mm`, or non-finite / non-positive parameters before allocating any topology.

### 3. Transactional Dirty-Body Incremental Rebuild Fast Path
- Add `crates/cadio-app/src/session/incremental_rebuild.rs` providing `Session::try_dirty_body_incremental_rebuild`, invoked from:
  - `Session::try_set_motion_parameter` (after placement-only `apply_fast_record_updates` returns `Ok(false)`),
  - `Session::apply_document_evaluation` (`doc.set_parameter`, `doc.bind_parameter`, configurations), and
  - `Session::commit_focus_parameter` (for Rust DSL slider commits).
- Classify changed program records into mate/occurrence placement updates and standalone body-producing primitives (`doc.create_coil_spring`, `doc.create_body`, `doc.create_cylinder`, `doc.create_slot`, `doc.torus`, `doc.revolve`).
- Verify no later program record mutates or consumes a dirty definition as a boolean/fillet/sweep operand; if ineligible, return `Ok(false)` for clean full replay.
- Re-evaluate dirty bodies first via `Session::build_recipe`: any domain error (such as coil bind) aborts immediately with `Err(...)` before mutating `self`, preserving prior state bit-for-bit.
- Re-solve assembly mates, replace only dirty definitions' `Arc<Body>` pointers (propagating to occurrences of dirty definitions), keep all untouched rigid definitions' `Arc<Body>` pointers intact so `CachedScene` / `RtScene` reuse their local templates and `definition_id`s, and record accurate `RebuildStats` + `DirtyBodyRebuildReport`.
- On `commit_focus_parameter` after a matching live fast-path preview, snapshot the already-evaluated final `Document` before capturing the pre-drag undo checkpoint, then restore the final `Document` directly so neither rigid bodies nor the final spring change `Arc<Body>` pointers on mouse release — guaranteeing one atomic undo step and zero Studio RT flash-back.

### 4. Interactive Motion Playback Wiring
- `joint_gizmo::apply_motion_value` automatically gains dirty-body incremental rebuild through `try_set_motion_parameter`, keeping single-step atomic undo and `.rs` literal sync on `end_joint_drag`.
- `controls/kinematics.rs` adds parametric Play/Pause + Loop controls for writable ranged parameters (driving `try_set_focus_parameter_preview` + `finish_fast_motion_edit(false)` via `viewport_event` without clobbering undo history or dropping Studio RT to flat overrides) alongside existing `KINEMATIC SWEEP` controls.

## Risks / Trade-offs

- **NURBS chordal accuracy vs. rebuild latency**: `17` stations per full turn (`22.5°` intervals) with 5-point rational quadratic semicircles balances `< 0.05%` volume accuracy with `< 10 ms` release build + validation + display tessellation time; verified via explicit release benchmark and OCCT 7.9.3 volume parity tests.
- **Dirty-body eligibility soundness**: Any downstream dependency outside `OCCURRENCE` / `PATTERN_*` / `MATE` / `SET_MATE_VALUE` / visibility / material fails closed to `Ok(false)` full replay so incremental mode can never diverge from cold replay.
