# Design

## Decisions that are hard to reverse

1. **Topology first.** The model is oriented topology over parametric geometry.
   Display triangles are derived from it and never stored in it.
2. **Own decomposition.** The data model is ours: plain data, enum-tagged
   geometry, arenas and indices. No class hierarchy, no virtual dispatch, no
   inheritance mirroring another modeler's tree. Operations are functions, not
   methods on a base class.
3. **Owning tolerances.** A body carries the tolerance it was built and
   validated to. Tolerance is data that travels with geometry, not a global
   constant.
4. **Refusal over approximation.** An operation that cannot produce an exact
   result in the supported representation returns a typed error naming the
   capability. There is no "best effort" mode in the kernel.
5. **Our specification, one semantic line.** The kernel has a capability matrix
   with a version. It does not mirror another product's historical behaviour
   switches, and it does not reproduce how any specific release behaves on a
   specific input. Corpus evidence is recorded per capability and precision, and
   nothing else is inherited.
6. **Immutable results.** Operations take an input body and return new bodies
   plus created entity ids. In-place mutation is a document concern, not a
   kernel one.
7. **No external runtime.** No kernel path, and no test in the default build,
   calls or bundles an external modeler.

## Model

```text
Document → Body → Shell → Face → Loop → Coedge → Edge → Vertex
Geometry arenas: SurfaceDef, CurveDef (one definition, many references)
```

```rust
pub struct Body {
    pub id: EntityId,
    pub shells: Vec<Shell>,
    pub tolerance: Tolerance,
    pub units: Unit,
}

pub struct Face {
    pub id: EntityId,
    pub surface: SurfaceRef,
    pub loops: Vec<Loop>,
    pub sense: Sense, // material side relative to the surface normal
}

pub struct Loop {
    pub coedges: Vec<Coedge>,
}

pub struct Coedge {
    pub edge: EntityId,
    pub sense: Sense,
}

pub struct Edge {
    pub id: EntityId,
    pub curve: CurveRef,
    pub vertices: [EntityId; 2],
    pub range: Range,      // parameter interval on the curve
    pub range_on: Option<RangeOn>, // trim in a face's parameter space
}

pub enum SurfaceDef {
    Plane(Plane),
    Cylinder(Cylinder),
    Cone(Cone),
    Sphere(Sphere),
    Torus(Torus),
    Swept(SweptSurface),
    Nurbs(NurbsSurface),
}

pub enum CurveDef {
    Line(Line),
    Circle(Circle),
    Ellipse(Ellipse),
    Nurbs(NurbsCurve),
    OnSurface { surface: SurfaceRef, curve: Box<CurveDef> }, // trim curve
}
```

Three details matter more than the rest:

- **Trims live on their surface.** An edge shared by two faces has one curve in
  3D and, where a face needs it, a curve in that face's parameter space. Storing
  a single 3D curve plus a projection rule is what makes trimming ambiguous
  later.
- **Loops are ordered and oriented.** The outer loop and inner loops are
  distinguished by orientation relative to the face normal, not by index. A face
  with unordered trims cannot be validated.
- **Geometry is shared, topology is not.** Two faces of one body can reference
  the same surface definition; two bodies never share topology.

A feature in a document keeps the command that built it and that command's
parameters; the body is a cache rebuilt from them (`docs/adr/0008`). This is what
makes a parameter edit a rebuild instead of a new shape.

## Identity

An `EntityId` is opaque and never reused. Identity is assigned by creation
history, not by arena position: rebuilding a body from the same feature creates
entities with the same ids, so a selection, a pick and an agent reference
survive an edit.

- Every operation returns the ids it created.
- An entity that a rebuild does not produce is gone; its id is retired.
- Identity is per body. Occurrences of one reusable body share its geometry and
  keep occurrence identity separately; the document owns that relationship.

Identity rules are specified by the document, applied by the kernel, and tested
by rebuilding a body twice and comparing sets.

## Predicates and tolerance

Three numbers travel with a body: `linear` (agreement between geometry and its
exact form), `angular`, and `resolution` (the smallest feature the model claims
to represent). Comparisons are relative to the body's size, not absolute, so a
model in metres and the same model in millimetres behave identically.

A predicate that decides topology (inside/outside, coincident, overlapping) is
evaluated with a margin. If two answers fall inside the margin the operation
refuses with `Ambiguous` rather than choosing. This is the one rule that keeps a
boolean honest, and it is directly testable: perturbing an input across the
margin must change the error, not the answer.

## Operations and capability closure

Tiers are delivery order, not priority. A higher tier is only started when the
previous tier's corpus is green.

| Tier | Operations | Status in this change |
| --- | --- | --- |
| 1 | prism, revolve, transform, thickness on analytic surfaces | supported |
| 2 | sweep along an analytic or free-form path | supported for non-self-intersecting paths |
| 3 | boolean union / subtract / intersect on analytic surfaces whose intersections are lines and conics | supported |
| 4 | boolean involving free-form surfaces, blends, drafts, healing | **refused** |
| 5 | repair of invalid input, model healing, feature recognition | **refused** |

Refusals are part of the contract, not gaps:

```rust
pub enum KernelError {
    Unsupported { capability: Capability, reason: String },
    Degenerate { what: &'static str },
    Ambiguous { predicate: &'static str },
    InvalidTopology { body: EntityId, check: &'static str },
}
```

`Capability` is a closed enum, so a refusal is countable and the matrix can be
generated from it rather than hand-written. `system.kernel` reports the matrix:
each capability, whether it is supported, and for unsupported ones the reason.
The ribbon reads the same answer, so a disabled tile and a refused call quote
identical text.

## Tessellation

`tessellate(body, chord_tolerance) -> DisplayBody`, with a `DisplayBody` that
carries, for each triangle, the `EntityId` of its face and, for each polyline
segment, the `EntityId` of its edge. Watertightness is a property of the body,
not of each face: an edge shared by two faces is sampled once, so no crack
appears at a seam and no T-vertex appears at a vertex.

The same input always produces byte-identical output, so a golden mesh is a
useful test and picking is reproducible. Chord tolerance is supplied by the
caller; the kernel never decides a display tolerance for the viewer.

## How a tier is specified and verified

Each capability tier follows the same specification-first order, and implementation does not start before the specification and analytic targets are written:

0. **Specify the capability contract for this tier.** Define the operator family, parameters, defaults, tolerance policy, and refusal taxonomy from published standards (ISO 10303-42/21) and CAGD literature, recorded in our own words in `crates/cadio-kernel/` capability specifications.
1. **Derive analytic targets.** For a parametrised set of canonical inputs for this tier, derive closed-form geometric values (volumes, areas, centroids, face/edge/vertex counts, tolerances, and refusal conditions) from elementary geometry and Pappus/divergence integrals.
2. **Record.** Store those analytic reference observations in `fixtures/kernel/observations/` with explicit `analytic-closed-form` provenance.
3. **Implement.** Write our own independent operation against the model contract and those analytic observations.
4. **Compare.** The corpus decides. A capability whose cases match recorded analytic observations is `reference-matched`; a capability whose cases satisfy topological/geometric invariants without recorded observation fixtures is `invariant-only` and is reported as such.

### What "matching" means

A capability's observations are a fixed field list, recorded per input, so that
"matches the analytic reference" is falsifiable rather than a feeling:

| Field group | Fields |
| --- | --- |
| Structure | shell, face, edge and vertex counts; per-face loop count; edge-to-face incidence |
| Classification | surface type per face; curve type per edge; whether a face is split and where; whether coplanar neighbours are merged |
| Placement | seam location, split position, orientation of the material side |
| Numbers | volume, area, centroid, and the tolerance assigned to vertices and edges |
| Refusal | whether the input is refused, which class of failure, and the reported reason |

A capability matches when every field matches for every input in its observation
set, within the tolerance recorded with that input. A field we cannot observe is
recorded as unknown, and a capability with unknown fields cannot claim more than
invariant conformance for those fields.

### The gate is mechanical

Two checks make the order unbreakable rather than a habit:

1. **Implementation requires evidence.** A test fails when a `Capability` has an
   implementation but no observation file, and the capability matrix refuses to
   report it as supported. Working around this means editing the ledger in a
   reviewable diff, which is the point.
2. **A structural difference is a record.** Deliberate structural choices live in
   `crates/cadio-kernel/src/capability.rs`: capability, analytic expectation, what Cadio
   produces, why, and which rung owns it. No silent difference is allowed, because a
   silent difference is indistinguishable from a bug we have not found yet.

## Conformance

Conformance is numeric and per capability:

- `fixtures/kernel/observations/<case>.json` holds one input and one recorded
  result, following the frozen-publication convention the exchange work already
  uses: a record bound to its producing family, version and operation, an absolute
  and a relative tolerance, and asserted by an ordinary test rather than
  regenerated by one. A record without provenance is refused by the harness, so a
  placeholder cannot pose as evidence.
- Invariants that hold for every valid result, independent of any reference:
  closed shells, each edge used exactly twice in opposite senses, Euler
  characteristic matching genus, positive volume for a solid, area and volume
  consistent between the precise model and its tessellation within chord error.
- Evidence has a declared level. `reference-matched` means the case compares
  against recorded observations for that capability; `invariant-only` means it
  satisfies the invariants but nothing external has been measured. The capability
  matrix reports the level, so no capability can claim more than it has.
- Reference observations are numbers only: points, parameters, volumes, areas,
  tolerances, refusal reasons. No code, header, payload, binary or asset from any
  external modeler enters this repository, and no test requires one to run.
- Each case records the precision it is asserted at. A case that only holds at a
  loose tolerance is a known limit, not a pass.

## Verification

- Public-interface TDD per operation: a failing behavioural test, the smallest
  slice that satisfies it, then refactor.
- Property tests over generated inputs for the invariants above: a boolean of two
  solids is one solid; subtract-all removes a body's volume; a transform twice
  with the inverse transform returns the original within tolerance.
- One regression case per fixed bug. The corpus only grows.
- No absolute epsilon in a test without a stated scale.

## Alternatives rejected

- **Mesh-first model.** Cheap now, permanent error floor, and trimming, shared
  edges and stable identity become approximations that cannot be improved later.
- **Mirroring an existing modeler's class tree.** Inherits a decomposition
  optimized for another era: deep hierarchies, virtual dispatch, and behaviour
  switches whose reason is historical. Ours is data plus functions, testable one
  operation at a time.
- **Exact rational arithmetic everywhere.** Correct and far too slow for
  interactive modeling; the tolerance-plus-margin rule above gives a stated
  error bound at interactive cost.
- **A CSG tree as the model.** A feature history is a document concept. The
  kernel evaluates to a boundary representation and reports what it created.
- **Constrained-solver booleans.** Deferred; they solve a different problem
  (feature recognition) and would hide representation defects.

## Risks

- **Representability.** Analytic booleans produce intersection curves that are
  not always lines or conics. The refusal contract covers this, but the tier-3
  corpus must include cases that hit it, or the limit stays invisible.
- **Tolerance consistency.** Two faces trimmed to slightly different versions of
  the same curve produce a sliver. The predicate margin prevents a wrong answer
  but not a refusal storm; measured per corpus family.
- **Watertight tessellation at vertices.** Sampling shared edges once fixes
  cracks along edges; umbrellas of many faces at one vertex still need a
  deterministic order.
- **Fixture removal.** `cadio-app` loses its only geometry source. The old
  fixture stays for tests, so the app must not keep two rendering paths alive.
