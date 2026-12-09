# Change: Wave 36 Stage 1 Kernel Closure

## Why

Following Wave 35's STEP interoperability and healing repairs, offline STEP corpus evaluation and Stage 1 kernel audits identified four remaining core `cadio-kernel` closure gaps:

1. **Curved/mixed B-Rep boolean split & legacy fallback**: `cadio-kernel::solid_boolean::combine_curved_bodies` triggered an `unreachable!` panic when an operand carried non-planar curves (`CurveDef::Nurbs`) on planar faces, still routed curved `Removal`/`Intersection` through legacy `crate::assemble`, and needed hardened coplanar/tangent-contact cell classification, multi-hole NURBS trim splitting, and chained `TopologyJournal` propagation in `fuse::general_fuse`.
2. **Tangent-chain, post-boolean, and face-to-face blends**: `FilletParams` already exposed `seed_edge`, `tangent_chain`, and `angle_tolerance`, yet G1 tangent-chain propagation across mixed analytic/NURBS chains, post-boolean intersection-edge blends (cylinder-plane, cylinder-cylinder, sphere-plane rims), and `fillet_face_to_face` rolling-ball closure needed full end-to-end support from `cadio-kernel::blend` through `cadio-app::session::m4`.
3. **Curved, holed, and 3D concave shelling**: `cadio-kernel::shell` lacked multi-shell Euler preservation, routed planar solids with NURBS edges through legacy boolean CSG, failed `CurveOffSurface` on coarse offset NURBS edge fits or non-coplanar spherical open rims, failed vertex projection when bounded offset NURBS walls stopped short of open planar caps, and refused multi-hole plates and polyline sweeps in `shell_planar_faces`.
4. **Partial-turn revolutions**: `cadio-kernel::revolve` supported only full `2π` turns, leaving partial-turn revolutions (`0 < |angle| < 2π`) with exact planar start/end caps unimplemented.

## What Changes

- **Unified curved/mixed B-Rep booleans (`cadio-kernel::{solid_boolean, fuse, boolean, assemble, zone, classify, face_split}`)**:
  - Eliminate the `solid_boolean` planarity fast-path `unreachable!` panic by classifying operands consistently from evaluated faces and curves.
  - Retire legacy `assemble::remove` / `assemble::intersect` calls in `combine_curved_bodies` in favor of analytic cylinder closures (when strictly applicable) and `fuse::general_fuse` / `cellular_partition`.
  - Harden coplanar/tangent-contact cell classification, multi-hole NURBS face trim splitting, and chained `TopologyJournal` propagation.
- **Tangent-chain, post-boolean, and face-to-face blends (`cadio-kernel::blend`, `cadio-app::session::m4`)**:
  - Wire G1 tangent-edge-chain expansion (`seed_edge`, `tangent_chain`, `angle_tolerance`) across mixed analytic and NURBS edge chains end-to-end from `blend` through `m4`.
  - Support post-boolean intersection-edge fillets on cylinder-plane, cylinder-cylinder, and sphere-plane rims (convex and concave) and independent `fillet_face_to_face` closures with explicit `KernelError::unsupported` refusals on out-of-closure inputs.
- **General 3D curved/concave shelling (`cadio-kernel::shell`)**:
  - Preserve per-shell Euler characteristics on multi-shell disjoint solids (`shell_multi_shell_body`, `SolidAssembler::flush_shell`).
  - Route planar solids carrying non-line curves cleanly via `is_pure_planar`, direct boundary-sewn open shelling (`curved_shell_faces`) for multi-hole plates and polyline sweeps, and `fuse::general_fuse` trimming fallback when inner cavities cross kept walls.
  - Validate inner rim coplanarity before emitting planar rim annuli (bridging shifted curved rims with exact cones/cylinders), fall back to exact `SurfaceDef::Offset` when uniform NURBS offset fitting cannot reach tolerance, extend bounded NURBS surfaces along boundary tangents (`extend_nurbs_surface_tangent`) when open caps/creases require trimming extension, and adaptively refine `fit_offset_nurbs_curve` to stay within `tolerance.linear`.
- **Partial-turn revolutions (`cadio-kernel::revolve`)**:
  - Preserve full-turn `revolve(profile, plane, axis, tolerance)` and all existing refusal contracts.
  - Add `revolve_angle(profile, plane, axis, angle_radians, tolerance)` supporting `0 < |angle| < 2π` with exact planar start and end cap faces and full turns `±2π`, refusing zero, non-finite, over-turn (`|angle| > 2π`), and near-full-turn self-overlapping angles.

## Impact

- Affected specs: `cadio-architecture`.
- Affected crates: `cadio-kernel`, `cadio-app` (session M4 wiring).
- Preserves `docs/architecture.md` dependency direction, `BTreeMap`/`BTreeSet` K0 determinism, domain-native naming, zero `unsafe`, zero `#[ignore]`, and strict `docs/provenance.md` isolation.
