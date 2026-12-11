# A body is topology first, and its geometry is referenced

The kernel's first representation question is which object is primary: a set of parametrised
surfaces trimmed by curves, or a set of vertices, edges and faces that *refers* to surfaces and
curves. This ADR was owed by the kernel change's first task, went unwritten while the code chose
an answer repeatedly, and is recorded now in the terms the code already uses.

## Decision

**Topology is the primary object.** A body is
`Body → Shell → Face → Loop → Coedge → Edge → Vertex`, every one carrying an `EntityId`;
a surface or a curve is reached through a reference (`SurfaceRef`, `CurveRef`, `CurveDef`) and
has no identity of its own that a caller may select, pick or address. The reason is the one the
whole document layer rests on: the questions a person and an agent ask — *which face is this,
which statement built it, did my edit change it* — are questions about faces and edges. A
surfaces-first model answers them by inventing a name for a parametrised patch, and every
consumer then has to relate patches back to the faces a person sees.

An edge exists once and is used twice: each `Coedge` names it together with its own sense, and
a shell is closed exactly when every edge is used twice, once in each direction. That is not a
convention of the mesher, it is the validator's definition of a legal body
(`cadio-model/src/topology.rs`, `validate`), so an operation that would leave a dangling boundary
fails instead of producing a shape the rest of the stack has to tolerate.

**Identity is opaque, and never derived from position.** An `EntityId` is not an index into a
face list; a rebuild may reorder faces, merge cells or move a seam and still keep the identities
the document refers to. This is what lets a feature keep its parameters rather than its snapshot
(`docs/adr/0008`), a patch name the statement it changes (`docs/adr/0029`), and a design's rule
name the face it measured.

**Display geometry is derived and never stored.** There is no triangle in a body. The viewer
walks the topology and samples the curves and surfaces every time it needs a frame
(`cadio-viewer`, `cadio-kernel/src/tessellate.rs`), which is why a change of display density is
not a change of the model, and why a mesh that disagrees with the mass properties is a defect in
the mesher rather than a stale copy.

**Tolerance belongs to the body, and a predicate's margin belongs to the caller.** A body carries
`linear`, `angular` and `resolution` — how far a computed point may be, how far a direction may
be, and the smallest feature the body claims. A tangency decision is not made against a global
constant: `surface_intersection` takes the caller's tolerance and states the boundary of its
answer, so two callers asking different questions get different, stated closures.

**Refusal over approximation, and an approximation says its size.** Where the kernel cannot state
an answer exactly it refuses with a reason the window prints (`cadio-kernel/src/capability.rs`),
and where it does approximate — the sampled volume difference, a free-form face's mass — it
carries the grid, the uncertainty, and the convergence it measured beside the number
(`docs/adr/0030`, `compare::difference_volumes`).

## Consequences

A free-form surface enters as a face whose trim loops are kept and whose interior is meshed
through its own parameter domain (`docs/adr/0020`) rather than as a separate kind of body. A
boolean returns cells that a reader joins into the faces a person reads, because cells are what
the next boolean is decomposed from (`docs/adr/0030`). The validator, not the constructor, is the
definition of a legal body: a construction may be exact and still be rejected.

## What would prove this wrong

A consumer that needs the parametrised representation as the primary object — round-tripping a
parametric feature history to another kernel, or writing a STEP file whose recipe a receiving
system re-evaluates — would need a parameter record per face. If that becomes a requirement, the
decision is revisited in that change rather than softened here.
