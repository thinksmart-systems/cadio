# Design: Wave 36 Stage 1 Kernel Closure

## 1. Unified Curved/Mixed B-Rep Booleans

- **Consistent operand classification**: `solid_boolean::combine_bodies` and `combine_curved_bodies` check both face surfaces and edge curves consistently so bodies with planar faces and `CurveDef::Nurbs` edges route cleanly to `fuse::general_fuse` without hitting the all-planar `unreachable!` guard.
- **Unification onto `fuse::general_fuse`**: Curved/mixed `Union`, `Removal`, and `Intersection` operations route through analytic cylinder closures (where strictly applicable) and `fuse::general_fuse`, retiring legacy `assemble` fallbacks while hardening coplanar/tangent cell classification, multi-hole NURBS trim splitting, and multi-step `TopologyJournal` lineage.

## 2. G1 Tangent-Chain, Post-Boolean, and Face-to-Face Blends

- **Tangent-chain propagation**: `cadio-kernel::blend` expands `seed_edge` along smooth $G^1$ edge chains within `angle_tolerance` across analytic and NURBS faces, wired end-to-end from `FilletParams` (`seed_edge`, `tangent_chain`, `angle_tolerance`) in `cadio-app::session::m4`.
- **Post-boolean and face-to-face closures**: Rolling-ball blends handle cylinder-plane, cylinder-cylinder, and sphere-plane intersection rims as well as `fillet_face_to_face` analytic/NURBS pairs, refusing unsupported topologies explicitly via `KernelError::unsupported`.

## 3. Generalized 3D Curved and Concave Shelling (`cadio-kernel::shell`)

- **Multi-shell Euler preservation**: `shell_faces_journalled` splits disjoint multi-shell bodies (`body.shells.len() > 1`) into per-shell sub-bodies, shells each component with its open-face subset, and reassembles separate shells; `offset_solid_mapped_with_open_step` flushes one `Shell` per original `Shell` (`SolidAssembler::flush_shell`).
- **Planar plates with holes and polyline sweeps**: `is_pure_planar` requires both `SurfaceDef::Plane` faces and `CurveDef::Line` edges. `shell_planar_faces` preserves convex half-space and single-loop prism fast-paths, tries direct boundary-sewn open shelling (`curved_shell_faces`) when the offset cavity remains strictly inside `body` (`inner_stays_inside_body`), and falls back to `concave_planar_shell` (`combine_bodies` then `fuse::general_fuse`).
- **Curved open rims, NURBS tangent extension, and curve accuracy**:
  - `assemble_curved_shell` verifies that all inner rim curves lie on the outer rim plane before using a planar annulus face; shifted curved rims (such as a sphere hemisphere opened against a planar cap) bridge via `build_closed_rim_surface` (`Cone` / `Cylinder`).
  - `offset_nurbs_surface_or_exact` preserves strict curvature-collapse refusals (`1 - d * k <= 1e-4`) and falls back to exact `SurfaceDef::Offset` when uniform cubic fitting cannot meet tolerance.
  - When bounded `NurbsSurface` / `SurfaceDef::Offset` carrier surfaces stop short of an open cap plane or crease during `compute_offset_vertex`, `extend_nurbs_surface_tangent` appends $C^1$ linear tangent spans (`pad = 0.25 * span`) leaving `[u_low, u_high] x [v_low, v_high]` unchanged.
  - `compute_offset_vertex` uses a least-squares linear displacement seed (avoiding double-counting at coplanar/tangent vertices) with `reg = 1e-12`, and `fit_offset_nurbs_curve` adaptively refines control point counts (`9 -> 17 -> 33 -> 65 -> 97`) with sequential branch continuation and chord-length knot parameterization fallback until every sampled point lies within `tolerance.linear` of all adjacent offset surfaces.

## 4. Partial-Turn Revolutions (`cadio-kernel::revolve`)

- **API and refusals**: `revolve(profile, plane, axis, tolerance)` remains unchanged for full turns. `revolve_angle(profile, plane, axis, angle_radians, tolerance)` delegates `|angle| = 2π` to `revolve`, refuses non-finite, zero (`|angle| <= max(angular, 1e-9)`), sub-linear-chord, over-turn (`|angle| > 2π`), and near-full-turn self-overlapping angles, and shares `validate_revolve_inputs`.
- **Exact partial-turn B-Rep**: Each profile vertex sweeps a circular arc edge (`CurveDef::Circle` with `span = angle_radians`) between rotated start and end vertices (`2n` vertices, `3n` edges, `n + 2` faces). Start and end planar caps carry the profile's straight edges oriented outward (`start_outward`, `end_outward`) so every edge has one forward and one reversed use, exact `PCurve`s via `pcurve::fill_pcurves`, exact Pappus-fraction `mass::volume` and `mass::area`, and watertight `tessellate()` + `validate()`.
