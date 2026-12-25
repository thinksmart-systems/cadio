# Proposal: Harden Cellular Booleans Across Periodic, Blend, Revolved, and Tangent Solids

## Why

Cadio's unified cellular Boolean pipeline (`cadio_kernel::fuse`) already evaluates single-step analytic and free-form solid Booleans, but live mechanical modeling probes exposed eight reproducible failures across chained cuts on periodic curved surfaces, cuts crossing `CylinderSeam` blend boundaries, eccentric cuts on revolved conical frustums, seam-aligned externally tangent cylinder unions, inconsistent `doc.cut` vs `doc.boolean` subtraction gating, and ad-hoc coping fallbacks. Hardening these three defect waves now unblocks continuous double-coped structural weldments (`robot_chassis_weldment.rs`), reliable multi-hole tubular parts, filleted/revolved machining, and consistent tangent and subtraction semantics across all Boolean operations.

## What Changes

This change specifies and plans a three-wave hardening of Cadio's cellular Boolean kernel and document command surface on `main`, while preserving the crate dependency direction in `docs/architecture.md` and independent authorship under `docs/provenance.md`:

- **Wave 1 (P0) — Chained Booleans on Periodic Curved Surfaces**:
  - Generalize periodic cylindrical band partitioning (`fuse/split/periodic.rs`), curved-rim trim classification (`classify.rs`, `classify/trim.rs`), and periodic `face_split` fallback (`face_split/window.rs`) so faces produced by an earlier Boolean (carrying non-circular spline rims or existing `internal` hole loops) preserve trim fidelity, closed manifold topology, and exact closed-form volumes across chained operations.
  - Eliminate open-edge (`edge N is named by 1 faces`) and detached-cavity (`cavity containment`) failures on double-ended curved-tube coping, hollow-tube perpendicular cross-holes, and sequential multi-hole solid cylinders.
  - Consolidate the split roll-bar crossbars in `examples/showcase/robot_chassis_weldment.rs` into one continuous double-coped crossbar passing `--strict-interference --strict-connectivity`.

- **Wave 2 (P1) — `CylinderSeam` Blend Boundaries and Revolved Frustum Cuts**:
  - Implement verified 2D `PCurve` construction, orientation flipping, and assembly edge splitting for `CurveDef::CylinderSeam` blend boundaries so Booleans (union and removal) crossing `fillet_four` blends maintain synchronized 3D/2D curves and closed manifold shells.
  - Fix conical/revolved face splitting, loop classification, and shell assembly for eccentric cylinder cuts against hollow and solid revolved conical frustums and revolved bores so non-pinched eccentric cuts pass closed-manifold and per-shell Euler-Poincaré validation with exact analytic volumes, while any true single-point boundary tangency pinch refuses cleanly with a typed `KernelError::Unsupported` rather than leaking a raw Euler validation error.

- **Wave 3 (P2) — Seam-Safe Tangent Unions, `doc.cut` Reconciliation, and Coping Cleanup**:
  - Fix closed-edge cross-operand welding in `fuse/assemble.rs` (`other_body_imprint`) so externally tangent unions (`grazing_cyl_union`) succeed consistently as closed shells with summed volume regardless of periodic seam placement (matching `fuse_tangency.rs`), while preserving `CutContact::pinches` refusal for zero-thickness tangent webs in cuts.
  - Lift only the obsolete blind-pocket (`not fully penetrating`) refusal in `check_drill` (`boolean.rs`) so blind cylindrical pockets via `cut` / `doc.cut` succeed uniformly on pristine 6-face plates, previously modified plates, and `doc.boolean` (`difference`), while keeping documented non-cylinder, outside, side-wall-tangent, no-removal (`Selection::Cut`), and zero-thickness-web refusals intact (`docs/architecture.md`, `assemblies_diff_and_io.rs`).
  - Benchmark and prune unnecessary fuzzy-retry (`option_ladder`) and radial-inflation (`inflate_cylindrical_envelope`) fallbacks in `weldment/cope.rs`, retaining only explicitly bounded, unit-tested relief for proven singular tangency cases.

### Long-Term Target vs. This Deliverable

- **Long-term target**: General multi-body B-Rep Booleans over arbitrary analytic, procedural blend, and trimmed free-form NURBS surfaces with full co-surface merging, variable-radius rolling-ball blends, and industrial STEP pcurve round-trip across all surface families.
- **This change's deliverable**: Deterministic, closed-manifold, closed-form-verified cellular Booleans across the three concrete defect waves above (chained periodic cylindrical cuts, `CylinderSeam` blend cuts, eccentric revolved-cone cuts, seam-safe externally tangent unions, audited `doc.cut` subtraction reconciliation, and trimmed coping fallbacks). Arbitrary free-form NURBS intersections outside the `fuse` closure, general torus-torus tangencies, and zero-thickness/non-manifold solid results remain explicitly refused by name rather than approximated.

## Capabilities

### New Capabilities

None — this change refines and extends existing kernel and document-program behavioral contracts.

### Modified Capabilities

- `cad-kernel`: Add requirements for chained Booleans on periodic curved surfaces, Booleans crossing `CylinderSeam` blend seams and eccentric revolved frustums, and seam-safe handling of externally tangent unions versus zero-thickness tangent cut webs; update weldment coping requirements to cover double-ended curved coping without arbitrary radial-inflation workarounds.
- `document-program`: Add cellular subtraction and tangent-union consistency requirements reconciling `doc.cut` and `doc.boolean` (`difference`) while preserving distinct material-removal vs. set-difference intent, replay determinism, and atomic refusal semantics.

## Impact

- **Affected specs**: `openspec/specs/cad-kernel/spec.md`, `openspec/specs/document-program/spec.md`
- **Affected code**:
  - `crates/cadio-kernel/src/fuse/split/periodic.rs`, `crates/cadio-kernel/src/fuse/split.rs`, `crates/cadio-kernel/src/classify.rs`, `crates/cadio-kernel/src/classify/trim.rs`, `crates/cadio-kernel/src/face_split.rs`, `crates/cadio-kernel/src/face_split/*` (Wave 1)
  - `crates/cadio-kernel/src/pcurve.rs`, `crates/cadio-kernel/src/fuse/prepare.rs`, `crates/cadio-kernel/src/fuse/cells.rs`, `crates/cadio-kernel/src/fuse/assemble.rs`, `crates/cadio-kernel/src/fuse/post.rs` (Wave 2)
  - `crates/cadio-kernel/src/fuse/assemble.rs` (`other_body_imprint`), `crates/cadio-kernel/src/fuse/tangent.rs`, `crates/cadio-kernel/src/fuse/mod.rs`, `crates/cadio-kernel/src/boolean.rs`, `crates/cadio-kernel/src/weldment/cope.rs`, `crates/cadio-app/src/session/booleans.rs` (Wave 3)
  - `examples/showcase/robot_chassis_weldment.rs` and behavior-driven regression suites in `crates/cadio-kernel/tests/`, `crates/cadio-design/tests/`, and `crates/cadio-app/tests/`
- **Dependencies & provenance**: Zero new crate dependencies; pure safe Rust (`unsafe_code = "deny"`), deterministic `BTreeMap`/`BTreeSet` collections only, all Rust files `<= 1,500` lines, and independent authorship conforming to `docs/provenance.md`.
