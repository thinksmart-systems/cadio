# Cad kernel

## Purpose

Define the observable contract of Cadio's precise modeler: what the model
represents, what operations may produce, what must be refused, and how a
capability claim is bounded by evidence.

## ADDED Requirements

### Requirement: The model is oriented topology over parametric geometry

A kernel body SHALL be a set of shells of faces bounded by ordered, oriented
loops of coedges over shared edges and vertices, and its geometry SHALL be
parametric curve and surface definitions. Display geometry SHALL NOT be stored
in the model.

#### Scenario: Inspect a constructed body

- **WHEN** a body is constructed by any supported operation
- **THEN** every face names one surface and at least one oriented loop
- **AND** every coedge names one edge, and every edge names two vertices and one
  curve with a parameter range
- **AND** the body contains no triangle, sample or display payload

### Requirement: Geometry is shared and topology is not

A body SHALL reference curve and surface definitions without duplicating them,
and SHALL NOT share faces, edges or vertices with another body.

#### Scenario: Two bodies built from the same shape

- **WHEN** the same construction is performed twice
- **THEN** each result has its own topology entities
- **AND** mutating a definition referenced by one body cannot change the other
  body's topology

### Requirement: Entity identity survives a rebuild

Each topological entity SHALL have an opaque identity that is not derived from
storage position, is never reused after the entity is destroyed, and is
preserved when a rebuild produces the same entity from the same feature.

#### Scenario: Rebuild a body with a changed parameter

- **WHEN** a body is rebuilt after a parameter change that keeps a face's role
- **THEN** that face keeps its identity
- **AND** identities of faces the rebuild removed are retired and never
  reassigned

#### Scenario: Report created entities

- **WHEN** an operation creates a body
- **THEN** the result reports the identities of the entities it created
- **AND** a later command may address those identities as parameters

### Requirement: Operations are total and refusals are typed

Every kernel operation SHALL return either a valid result or a typed error that
names the capability, and SHALL NOT return an approximation of an unsupported
request.

#### Scenario: Request an unsupported operation

- **WHEN** a caller requests an operation outside the declared capability
  closure
- **THEN** the kernel returns an error naming the capability and a reason
- **AND** no geometry is produced

#### Scenario: A predicate is inside its margin

- **WHEN** a topological decision falls inside the configured predicate margin
- **THEN** the kernel returns an ambiguity error naming the predicate
- **AND** it does not choose either outcome

### Requirement: Capability closure is observable

The kernel SHALL expose a capability matrix that states, per capability, whether
it is supported and, when it is not, why. The application command surface SHALL
report the same matrix, and a disabled control SHALL quote the same reason as a
refused call.

#### Scenario: Ask what the kernel can do

- **WHEN** an operator or an agent asks for kernel capabilities
- **THEN** the answer lists each capability with supported or unsupported status
- **AND** every unsupported capability carries a non-empty reason
- **AND** the reason matches what a refused call for that capability returns

### Requirement: Booleans preserve valid solid topology or refuse

A boolean operation SHALL produce a body whose shells are closed, whose edges are
each used exactly twice in opposite senses, whose volume is positive, and whose
Euler characteristic matches its genus. When the operation cannot satisfy these
properties in the supported representation, it SHALL refuse.

#### Scenario: Subtract an intersecting cylinder from a box

- **WHEN** a subtract operation is performed on two intersecting analytic solids
- **THEN** the result is one closed shell with the expected edge count
- **AND** its volume equals the exact analytic volume within the body tolerance
- **AND** every edge is shared by exactly two faces

#### Scenario: Union merges two solids into one closed shell

- **WHEN** a union is performed on two solids in the supported closure
- **THEN** the result is one closed shell whose caps carry the tool's inner loop
- **AND** its volume equals the sum of the inputs minus the material they share,
  within the body tolerance

#### Scenario: Intersection needs an unsupported curve

- **WHEN** a boolean would produce an intersection curve outside the supported
  curve family
- **THEN** the operation refuses with the capability and reason
- **AND** the input bodies are returned unchanged

### Requirement: Curved intersections are assembled from the curves their surfaces solve

Where two cylinders' axes cross, the intersection's boundary SHALL be built from the curves the surfaces
solve: cut into arcs where the curves cross each other, each lobe's two faces sharing those arcs, with the
face carrying the parameter domain of its own rims. A curved intersection outside that closure SHALL
refuse with the capability and a reason.

#### Scenario: Intersect two equal cylinders on perpendicular axes

- **WHEN** an intersection of two equal cylinders on perpendicular axes is asked of `combine_bodies`
- **THEN** the result is four lobe faces, each `16 r² / 4` within one per cent
- **AND** every face's loops carry the parameter domain of their rims, and each band loop says where it
  turns
- **AND** the body's mesh closes, its edges are each used twice in opposite senses, and
  `validate` accepts it
- **AND** its volume is `16 r³ / 3 = 666.6667` within one per cent (measured 665.0616, 0.24 per cent)

#### Scenario: A plane takes a cap off a ball

- **WHEN** a half-space above `z = z0` is removed from a ball of radius `R`
- **THEN** the result is three faces: the southern hemisphere whole, the band between the seam and the
  cut circle with that circle as its **inner** loop, and the disc that closes it
- **AND** their shares are the divergence theorem's own terms, `(2/3)πR³`, `(2/3)πR²h` and
  `(1/3)·z0·π(R² − z0²)`, summing to `4πR³/3 − πh²(3R − h)/3`
- **AND** the body weighs that within one per cent from its faces and from its mesh, and its mesh closes

#### Scenario: A plate met by a cylinder

- **WHEN** a plate and a cylinder whose axis passes through it are intersected
- **THEN** the result is three faces: the disc the cylinder cuts in each of the plate's two faces, and the
  cylinder's own wall between them
- **AND** it weighs `π r² t` from its faces and the same within one per cent from its mesh, and its mesh closes
- **AND** a face the other body cuts in one circle keeps only the part inside it, while a face cut in two
  keeps the band between them

#### Scenario: A curved pair whose arcs do not cross

- **WHEN** an intersection is asked of a pair whose curves do not cross — a plate and a cylinder, say
- **THEN** the operation refuses, and the reason names the operations the kernel does have

#### Scenario: A curved removal is assembled from its curves

- **WHEN** a cylinder is removed from a ball whose centre it passes through
- **THEN** the result is assembled from the two circles the surfaces solve
- **AND** its volume is `36π = 113.0973` from its faces and 112.9675 from its mesh

### Requirement: A supported capability states its closure

Every supported capability in the matrix SHALL state what it actually covers, and
a result outside that statement SHALL refuse rather than approximate.

#### Scenario: Read a supported line in the matrix

- **WHEN** an operator or an agent reads the capability matrix
- **THEN** every supported capability carries a closure statement
- **AND** a call outside that closure returns the capability and a reason

### Requirement: Mass properties come from precise geometry

Volume, area, centroid and inertia SHALL be computed from the parametric
geometry, not from a tessellation.

#### Scenario: Compare precise and displayed measurements

- **WHEN** mass properties and a tessellation are requested for one body
- **THEN** the precise values are independent of the tessellation tolerance
- **AND** the tessellated volume differs from the precise volume by no more than
  the chord error the tolerance implies

### Requirement: Tessellation is derived and watertight

Display tessellation SHALL be produced on request from the precise model, SHALL
be watertight across shared edges and vertices, SHALL carry the identity of the
face or edge each element came from, and SHALL be deterministic.

#### Scenario: Tessellate a shared edge

- **WHEN** two faces share one edge and the body is tessellated
- **THEN** both faces sample the same points along that edge
- **AND** no crack or T-vertex appears at the seam

#### Scenario: Tessellate twice

- **WHEN** the same body is tessellated twice with the same tolerance
- **THEN** both results are identical

### Requirement: The kernel executes without external modeling runtimes

Kernel operations and their tests SHALL execute without an external modeler or
vendor runtime, in a default offline build.

#### Scenario: Run the kernel test suite offline

- **WHEN** the workspace is built and tested with network access disabled
- **THEN** kernel tests pass
- **AND** no kernel code path loads, links or invokes an external modeling
  runtime

### Requirement: Conformance evidence is scoped and numeric

Each capability claim SHALL be backed by corpus cases that record the operation,
the input family, the precision asserted, and the invariants or recorded
observations they compare against. A corpus pass SHALL NOT be described as
parity with any other modeler.

#### Scenario: Add a corpus case

- **WHEN** a kernel case is added to `fixtures/kernel/`
- **THEN** it states the capability, the asserted precision and the invariants
- **AND** it runs in the default offline test suite

#### Scenario: Report capability status

- **WHEN** a capability's corpus has no passing case
- **THEN** the capability matrix reports it unsupported
- **AND** no other document claims it works

### Requirement: Behaviour is specified with analytic targets before it is implemented

Each capability tier SHALL have recorded analytic reference observations — expected
face and edge structure, seam and split placement, tolerance assignment, closed-form
measures, and refusal conditions — before that tier's implementation begins.

#### Scenario: Start a tier

- **WHEN** a tier's implementation begins
- **THEN** the tier's analytic reference observations are already recorded in the corpus
- **AND** the implementation is checked against them, not against an assumption

#### Scenario: No observations exist for a capability

- **WHEN** a capability is implemented without recorded analytic observations
- **THEN** it may claim invariant conformance only
- **AND** the capability matrix reports that narrower level

### Requirement: Each tier records its capability specification

For each capability tier, the work SHALL record a capability specification describing the
operations, parameters, defaults, tolerance policy, behavioural modes
and refusal classes in our own words before the tier's observations are recorded.

#### Scenario: Review where a behaviour came from

- **WHEN** a capability's behaviour is questioned
- **THEN** the tier's capability specification states its operations and defaults
- **AND** the analytic observations that confirmed them
- **AND** any recorded structural decision in the capability register

### Requirement: Capability evidence declares its level

Every capability SHALL declare whether its evidence is `reference-matched`
(compared against recorded analytic observations) or `invariant-only` (satisfies
topological and geometric invariants), and the matrix SHALL report it.

#### Scenario: Ask about a capability

- **WHEN** the capability matrix is requested
- **THEN** each capability reports its level with its support status
- **AND** a capability without recorded observations is never reported as
  reference-matched

### Requirement: An operation without evidence does not build

A kernel capability with an implementation and no recorded observation set SHALL
fail a workspace check, and SHALL NOT be reported as supported.

#### Scenario: An operator is added without observations

- **WHEN** an operator exists for a capability that has no observation file
- **THEN** a workspace check fails and names the capability
- **AND** the capability matrix does not report it as supported

### Requirement: Every structural difference is recorded

A deliberate structural difference from a recorded analytic observation SHALL be recorded with the
capability, both forms, the reason and the owning rung. An unrecorded
difference SHALL be treated as a defect.

#### Scenario: Record a deliberate structural difference

- **WHEN** a capability's representation intentionally differs from a recorded
  analytic observation's topology (such as keeping a single periodic surface instead of splitting at a seam)
- **THEN** the difference is listed in the capability register (`crates/cadio-kernel/src/capability.rs`) with a reason
- **AND** the capability's evidence names the difference

### Requirement: The application shows constructed geometry, not fixtures

The desktop application SHALL construct bodies through the kernel for every body
it presents, and SHALL label any geometry that did not come from the kernel as
fixture data.

#### Scenario: Create a body from the shell

- **WHEN** a user starts a construction command, sets its parameters and commits
- **THEN** the viewport shows a body produced by the kernel
- **AND** the document reports its real face, edge and vertex counts and volume
- **AND** the status surface no longer reports fixture geometry
