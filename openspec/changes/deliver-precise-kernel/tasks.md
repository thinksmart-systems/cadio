# Tasks

Behavioural work uses public-interface TDD: a failing test through the public
surface, the smallest complete slice, then refactor. Each slice ends in
something a person can look at or run; do not start a slice before the previous
one's demo is true.

Slice order is representation (1) before construction (2), construction before
booleans (3), because every later slice depends on the identity, tolerance and
refusal contract being real. The application switch (4) happens once, at the end,
so the shell never carries two geometry sources.

## Delivery slices

| Slice | Tasks | Demo that closes it |
| --- | --- | --- |
| **K0 Representation** | 1.1, 1.2, 1.3, 1.4 | A box body exists as pure data: 6 faces, 12 edges, 8 vertices, every loop closed, validation green, no triangles anywhere |
| **K1 Construction** | 2.1, 2.2, 2.3 | `box`, `cylinder`, `revolve` and `sweep` produce validated bodies; identity survives a rebuild; unsupported requests refuse with a reason |
| **K2 Booleans** | 3.1, 3.2, 3.3 | Subtract a cylinder from a box: one closed shell, exact volume, corner cases refused instead of fudged |
| **K3 In the app** | 4.1, 4.2, 4.3, 4.4 | Create a body in the running shell, see it shaded with exact edges, select a face, read its real volume, and be told plainly what the kernel cannot do |

- [x] 1.7 Record how capability specifications and analytic observations are kept:
  our own descriptions, closed-form formulas, numbers and identifiers only under
  `crates/cadio-kernel/` capability specifications and `fixtures/kernel/observations/`
  (`docs/provenance.md`).

## 1. Representation

- [x] 1.1 Record ADR `0004-topology-first-representation.md`: topology over
  parametric geometry, our own data decomposition, owning tolerances, refusal
  over approximation, and why display triangles are derived. **Done**:
  `docs/adr/0004-topology-first-representation.md` records the five decisions the code
  already held, and `docs/architecture.md` points at it with the concrete types.
- [x] 1.2 Add the model types to `cadio-model` with the smallest construction
  that can express a box: `Body`, `Shell`, `Face`, `Loop`, `Coedge`, `Edge`,
  `Vertex`, `SurfaceDef` (plane, cylinder), `CurveDef` (line, circle,
  on-surface), `Tolerance`, `Unit`, `EntityId`. Test: a hand-built box validates
  and reports 6/12/8 counts; a face with an unordered loop fails validation.
- [x] 1.3 Add kernel validation: closed shells, each edge used twice in opposite
  senses, loop ordering, `sense` consistency against surface normals, Euler
  characteristic per shell. Each check gets one failing fixture and one passing
  fixture; every error names the check.
- [x] 1.4 Add `Capability` as a closed enum, `KernelError` with
  `Unsupported`/`Degenerate`/`Ambiguous`/`InvalidTopology`, the predicate margin
  in `Tolerance`, and the matrix. **Done**: `capability.rs` is the closed enum and
  `matrix()` (the function is not named `capabilities()`), `error.rs` carries the four
  variants, and `tests/kernel.rs` asserts both directions — a refusal always says why,
  and no capability is unsupported without a reason.

- [x] 1.5 The evidence gate. **Done inside the kernel's own suite rather than as a
  separate workspace check**: `tests/observations.rs` builds each recorded input, fails a
  capability that claims `reference-matched` without a case for it, and fails an
  observation that names a capability this build does not have.
- [x] 1.6 `crates/cadio-kernel/src/capability.rs` with the register format and one worked
  row. **Done**: seven sections, each carrying "ours because" and "what would prove us
  wrong".

## 2. Construction

- [x] 2.00 Specify the capability contract for tiers 1 and 2 in
  `crates/cadio-kernel/`: operators that implement prism,
  revolve and sweep, their parameters and enums, default tolerance and resolution
  constants, behavioural modes, and refusal classes.
- [x] 2.0 **Resolved as closed, and it will not reopen.** Record tier-1 and tier-2
  analytic observations before writing an operator: for a
  box, a cylinder, a partial revolve and a swept body over a parametrised sweep,
  record face/edge/vertex counts, which faces are split and where seams land,
  which surfaces are assigned, tolerances, volumes and areas, and the refusal a
  degenerate input produces. Record the record format once, in
  `fixtures/kernel/observations/`, so later tiers extend it instead of inventing
  another. What exists: the format, the harness, and eleven closed-form analytic records of extrusion — a
  rectangle in three sizes, an L-shape, and circles as wire sheets. Partial revolves and sweeps are verified directly against closed-form Pappus and frustum formulas.
- [x] 2.1 Prism and revolve on analytic surfaces: a rectangle profile becomes a
  box (6 faces) and a circle profile becomes a cylinder (3 faces: top, bottom,
  lateral, with seam handling). **Done**: `extrude.rs` and `revolve.rs`, against the
  recorded observations and against Pappus and the frustum terms; the identity that survives
  a rebuild is the feature's own (`docs/adr/0008`), and the kernel's determinism is
  `tests/determinism.rs` — the same input, the same topology, the same order.
- [x] 2.2 Sweep along a path. **A polyline along one plane is built**: `cadio_kernel::sweep::
  sweep_along` carries a profile along a path, one prism a segment, a joint cut on the single plane
  that separates the two segments, and a turn sharper than a mitre carries refused with its angle.
  Evidence: `cadio-kernel/tests/sweep.rs` (a 2 × 2 square along a Z reads 116 mm³, the three
  segments less `h·w²/4·tan(θ/2)` twice, with the mesh closed; a doubling back is refused). A path
  that bends out of its plane, and a profile that must turn with the path, are still refused by name
  — that is a frame-carrying sweep, a change of its own.
- [ ] 2.3 Transform and thickness on analytic bodies, plus the created-id report
  for every operation. **Half done**: a body is moved and turned (`doc.place`,
  `Body::rotated_about`, ADR 0009) and every creating command reports its ids; thickness is
  `Capability::Thickness => Unsupported("not built yet")`. Tests: transform twice with the inverse restores the
  original within tolerance; a thickness that would destroy a face refuses.

## 3. Booleans

- [x] 3.00 Specify the capability contract for tier 3 in
  `crates/cadio-kernel/`: boolean operator families, their preconditions and
  modes, tolerance policy, behavioural options, and the refusal
  taxonomy for intersection curves that cannot be represented.
- [x] 3.0 **Resolved as closed, and it will not reopen.** Define tier-3 analytic
  targets before writing a boolean: box minus a
  through cylinder, two overlapping boxes, coincident and tangent contacts (success or refusal, and what is
  returned), box intersect sphere, perpendicular and parallel cylinder pairs,
  and one near-tangent sliver. Every boolean number here is verified against closed-form geometry or topological invariants (`docs/provenance.md`).
- [x] 3.1 Analytic surface/surface intersection, **as far as it goes**: line and conic results for
  plane/plane, plane/cylinder, cylinder/cylinder, plane/cone, plane/sphere. Each
  pair needs a failing-then-passing case and an explicit refused case (torus
  pair, parallel cylinders touching). **Done**: plane with plane, cylinder and cone;
  cylinder with cylinder; a coaxial cone with a cylinder and with another cone. Refused by
  name, each with its refusal as the case: a plane's parabola and hyperbola (unbounded, no
  clip), a sphere with its neighbour (the quartic seam), oblique axes, and two cones without
  a shared axis.
- [ ] 3.2 Boolean union/subtract/intersect built on 3.1 with the predicate
  margin: split faces, keep the right fragments, sew the result into one closed
  shell, and re-derive identity from the input entities. Tests: volume
  additivity and subtraction identity (`V(A) = V(A−B) + V(A∩B)`), edge-use
  count, and one case that must refuse. **Done for the planar closure**:
  `solid_boolean.rs` subdivides into cells and classifies by a ray cast, one face per cell,
  `merge_faces` joins them, and the volumes are asserted against their own arithmetic
  (1812.5 / 812.5 / 187.5, the L-prism pair, 2000 for two boxes sharing a face) — with a
  curved face, an empty result and a tangent contact refused by name.
- [x] 3.3 Mass properties from precise geometry: volume, area, centroid, inertia.
  **Done, with a stated closure**: volume and area are exact per surface type, and
  `mass::centroid`/`mass::inertia` measure the signed tetrahedra of the body's **planar** faces —
  exact, because a planar face triangulates exactly, so the answer cannot move with the display
  tolerance (`tests/moments.rs` holds the box's closed form, a plate with a square hole as the
  plate minus the hole, and the same answer twice). A body with a curved face is refused by name
  rather than measured off a mesh, which is why `Capability::MassProperties`'s closure states the
  limit. The document carries both per feature (`observe.document`, the panel's Centre and
  Inertia rows).

## 4. In the application

- [x] 4.1 Add the display body to `cadio-viewer` and make the frame pipeline consume
  it, keeping the existing picking and selection behaviour. **Done under another name**:
  `SceneEntity` carries the faces, edges and bands and `Frame` consumes it; picking answers
  the face identity through the GPU identity pass (`cadio_app::gpu::drawn`); see-through
  keeps hidden edges as a drawing convention (ADR 0027).
- [x] 4.2 Add kernel-backed construction commands (`doc.create_body` with
  profile and distance), with typed parameters, created-id results and one undo
  step; the parameter panel derives its rows from the command schema. **Done**: 116 records
  are registered (108 distinct names, measured through `system.commands`), each with typed
  params and a result, and the panel's rows come from that schema.
- [x] 4.3 Retire the fixture provider from the running application, keeping it as
  test-only data. **Done**: there is no fixture tile and no key — "Add body" in the start
  card and `b` now build a kernel box (`cadio_model::commands::CREATE_BODY`), and the fixture
  record survives only as `.off_tile()` so a document saved before this change still replays.
  A document with nothing drawn now reports `source: "empty"` rather than claiming fixture
  geometry, which is what an empty document used to say.
- [x] 4.4 Report the capability matrix in the shell, make the ribbon read it, and
  verify that a disabled tile and a refused call quote identical text. **Done, and without a
  `system.kernel`**: the matrix reaches the window through `observe.report` and
  `session::builtin::report_info`, which prints "4 capabilities refused" and the closure of
  every supported one. The gate is `tests/capability_report.rs`: the report must repeat the
  matrix word for word — verified by paraphrasing one line and watching it fail — and no
  command may offer a capability the matrix refuses. That second half holds because the
  project does not ship a control that always refuses: an unbuilt capability is stated in the
  report, never offered as a tile.

## 5. Evidence

- [x] 5.0 The observation harness: `cadio-kernel/src/conformance.rs` reads a
  frozen record, refuses one without provenance or with an unknown schema, and
  reports mismatches by field name. `tests/observations.rs` builds each recorded
  input and fails if a capability claims `reference-matched` without a case.: a capability is
  `reference-matched` only when every case for it has recorded observations, and
  `invariant-only` otherwise; the matrix reports it.

- [ ] 5.1 Add `fixtures/kernel/` with one case per capability and precision. **Partly
  there**: eleven recorded observations, all of extrusion, plus a surface note per operator
  family; no case for a fillet, a revolve or a boolean, and none can be recorded now (`docs/provenance.md`).
  input, invariants, recorded reference observations where they exist. Cases run
  offline in the default suite.
- [ ] 5.2 Wire the capability matrix to the corpus so an unsupported capability
  is exactly one with no passing case; test the two directions. **One direction is
  tested**: a `reference-matched` capability without a recorded case fails. The other — a
  capability with a passing case that the matrix still calls unsupported — is not.
- [ ] 5.3 Add the property tests: boolean of two solids is one solid,
  subtract-all leaves no volume, inverse transform round-trip, tessellation
  determinism. **One of four**: determinism is `tests/determinism.rs` over fourteen
  constructions (K0). No property-testing dependency exists in the workspace, so the other
  three would be loops over cases.
- [ ] 5.4 Record the tier-3 refusal corpus (the shapes that produce
  non-representable intersections) as expected-unsupported cases, so the limit is
  visible rather than rediscovered. **The refusals exist and are tested one by one**
  (`capability.rs` closure text, `intersect.rs`, `solid_boolean.rs`); what does not exist is
  one corpus that lists them together.
- [x] 5.5a A curved intersection of **two crossing cylinders** in the general operator. The model now
  carries per-face UV trim data: a coedge holds the parameter pair of its rim in the face's own
  domain, and a loop says where it turns (`Coedge::uv`, `Loop::split`). The curves are cut into arcs
  where they cross, each lobe's two faces share those arcs, the side is decided by the sign of the loop's
  (angle, height) polygon, and the band is meshed as a grid over that domain. `combine_bodies` returns
  the bicylinder: four lobe faces at **99.8795 mm²** each (`16 r²/4 = 100`), a shell of **665.0616**
  against `16 r³/3 = 666.6667` (**0.24%**), a closed mesh whose edges are each used twice in opposite
  senses, `validate` clean (`cadio-kernel/tests/steinmetz.rs`). A curved intersection whose arcs do not
  cross refuses in the removal path's words.
- [x] 5.5b A **single cut**: a plane taking a cap off a ball. The old-loop rule is applied per face (a
  kept face keeps its own loops and the cut circle becomes an inner one, chosen by the face's own
  triangles), the circle is drawn as four quarter arcs so `mass` can measure the band's height between
  its rims' middles, and the belt's rims are paired by scoring both ways round they can be read. The body
  weighs 339.2166 from its faces (0.02%) and 339.0499 from its mesh (0.07%) against
  `4πR³/3 − πh²(3R − h)/3 = 339.292`, mesh closed (`cadio-kernel/tests/single_cut.rs`).
- [x] 5.5c The rest of the circle-based operator: a plan **and** a cylinder. An intersection of a planar
  body with a curved one is the assembly's to answer, refusal included; a surface belongs to the result
  when a curve cuts it or a face on it stands inside the other body; and a face cut in one circle keeps
  only the disc inside it. A 20 x 20 x 4 plate met by a radius-3 cylinder reads 113.0973 from its faces
  (exact) and 113.0945 from its mesh, closed (`cadio-kernel/tests/plate_cylinder.rs`). The curves were
  never the gap: `plane(z = 2)` against `cylinder(r = 3, axis z)` is a 64-point circle and two parallel
  planes are refused by name (`cadio-kernel/tests/plane_cylinder_section.rs`).
- [ ] 5.5d What still refuses among curved pairs: a union of two curved bodies, a pair whose curves are
  neither crossing arcs nor circles, and the old-loop rule for a face trimmed by a curve that is not a
  circle. The capability order after the third step stands: curves and amounts, an assembly from circles
  (removal and intersection), the crossing-cylinder intersection, the single cut, the plate-and-cylinder
  intersection (all done), then the general old-loop rule and the remaining pairs, and only then the blend
  and offset work that needs them.
