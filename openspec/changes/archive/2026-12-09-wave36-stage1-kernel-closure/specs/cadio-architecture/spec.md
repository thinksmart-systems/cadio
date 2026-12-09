## ADDED Requirements

### Requirement: Unified curved and mixed B-Rep booleans via general_fuse

`cadio-kernel::solid_boolean` SHALL classify operand planarity consistently from evaluated faces and curves without panicking, and SHALL route curved and mixed B-Rep booleans through analytic cylinder closures (when strictly applicable) and `fuse::general_fuse` with hardened coplanar/tangent classification, multi-hole NURBS splits, and chained `TopologyJournal` propagation.

#### Scenario: Combine mixed, coplanar, tangent, and chained curved solids via general_fuse

- **WHEN** `combine_bodies` or `general_fuse` evaluates planar operands carrying `CurveDef::Nurbs` edges, coplanar/tangent-contact curved cells, multi-hole NURBS trims, or chained booleans (`A union B - C`)
- **THEN** the boolean resolves cleanly without hitting fast-path panics or legacy `assemble` fallbacks and preserves `TopologyJournal` lineage

### Requirement: G1 tangent-chain, post-boolean, and face-to-face blends

`cadio-kernel::blend` and `cadio-app::session::m4` SHALL propagate $G^1$ tangent-edge chains (`seed_edge`, `tangent_chain`, `angle_tolerance`) across mixed analytic and NURBS edges, fillet post-boolean cylinder/sphere intersection rims, and support independent `fillet_face_to_face` blends while refusing unsupported topologies via `KernelError::unsupported`.

#### Scenario: Propagate tangent-chain fillets and blend post-boolean or face-to-face rims

- **WHEN** `doc.fillet` runs with `seed_edge` and `tangent_chain`, or `blend` receives cylinder-plane, cylinder-cylinder, sphere-plane, or face-to-face blend inputs
- **THEN** valid topologies produce closed, validated, watertight solids and unsupported configurations refuse explicitly

### Requirement: Generalized 3D curved, multi-shell, holed, and concave shelling

`cadio-kernel::shell` SHALL hollow curved analytic, NURBS, filleted, multi-shell, holed-plate, polyline-sweep, and concave 3D solids using `SurfaceDef::Offset`, boundary tangent extension, adaptive offset curve fitting, direct boundary sewing, and `fuse::general_fuse` trimming while preserving `TopologyJournal` and refusing zero-thickness collapses.

#### Scenario: Shell curved, holed, multi-shell, and concave solids cleanly

- **WHEN** `shell` or `shell_faces` runs on curved, holed-plate, polyline-sweep, multi-shell, or concave 3D solids
- **THEN** valid walls close watertightly with preserved per-shell Euler characteristics and coherent `PCurve`s, while radius or zero-thickness collapses refuse explicitly

### Requirement: Partial-turn revolutions with exact planar end caps

`cadio-kernel::revolve` SHALL keep full-turn `revolve` intact and SHALL provide `revolve_angle(profile, plane, axis, angle_radians, tolerance)` for `0 < |angle_radians| < 2π` (and `±2π`) with exact planar start and end caps, refusing zero, over-turn, and self-intersecting angles explicitly.

#### Scenario: Revolve a profile by a partial turn and refuse invalid angles

- **WHEN** `revolve_angle` sweeps a straight-segment profile by `0 < |angle| < 2π`
- **THEN** the solid closes with exact planar caps, matches Pappus-fraction volume and area, passes `validate` and watertight `tessellate`, and refuses zero, `|angle| > 2π`, or near-full-turn self-overlapping angles
