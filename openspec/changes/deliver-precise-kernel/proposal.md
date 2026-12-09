# Proposal

## Why

`cadio-kernel` is a module doc comment. The shell can show a fixture ring, pick
its faces and preview a size change, but nothing in Cadio constructs, evaluates
or validates precise geometry: every body on screen is fabricated by
`crates/cadio-app/src/session/fixture.rs`, and the status bar says so.

Two properties decide whether the kernel can grow at all. Both are cheap to
choose now and expensive to change later.

- **Representation.** A modeler that starts from display triangles cannot later
  acquire trimmed surfaces, shared edges or stable identity: the tessellation
  becomes the truth and every operator inherits its error. A modeler that starts
  from oriented topology can derive display data at any time, for any tolerance.
- **Capability boundary.** A modeler that answers every request by approximating
  cannot be trusted or measured, because a wrong answer and a hard case look
  identical. One that refuses what it cannot represent exactly is measurable:
  every refusal is countable, and every capability claim is bounded by the cases
  that pass.

This change delivers the representation, the first construction operations and
the capability boundary together, so later tiers extend a contract instead of
renegotiating one.

## What Changes

- `cadio-model` gains the precise geometry and topology model: bodies, shells,
  faces, loops, coedges, edges and vertices; analytic and free-form curve and
  surface definitions; trims expressed on their own surface; owning tolerances
  and units; and stable entity identity.
- `cadio-kernel` gains tiered operations over that model: prism, revolve, sweep
  along a path, transforms, thickness, boolean union/subtract/intersect on
  analytic surfaces, validation, mass properties and display tessellation.
- Every operation is a total function returning a typed error. A request outside
  the declared capability closure is **refused with the capability name and a
  reason**, never approximated and never silently repaired.
- `cadio-app` stops fabricating geometry. `doc.create_body` builds a real body
  from typed parameters; the viewport paints its tessellation and exact edges;
  `observe.document` reports real face, edge and vertex counts, volume and area.
- The capability matrix becomes observable through the command surface, so a
  person and an agent read the same answer about what the kernel can do.
- Conformance is numeric: a corpus of cases per operation family under
  `fixtures/kernel/`, with expected invariants and, where they exist, recorded
  reference observations. No reference implementation code, payload or asset is
  admitted by this change.

## Impact

- New capability spec `cad-kernel`, new ADR for the topology-first
  representation, and the ownership details `docs/architecture.md` already
  reserves for `cadio-model` and `cadio-kernel`.
- The fixture provider is narrowed to tests and stays labelled as fixture data
  wherever it is observable.
- The default build keeps its offline, vendor-free property: no kernel code path
  consults an external modeler, and no test requires one.
- `cadio-viewer` gains a display-body contract instead of building its own
  triangles, so picking, selection and shading continue to work on real
  topology.
