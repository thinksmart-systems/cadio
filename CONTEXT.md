# Cadio

Cadio is an independent CAD technology stack spanning file interoperability,
precise geometric modeling, and engineering visualization.

## Language

**Exchange**: The capability that reads or writes a CAD representation while
reporting which engineering information is preserved, approximated, unavailable,
or unsupported.
_Avoid_: file extension as support proof, visualization-only import as exact import

**Kernel**: The capability that constructs, evaluates, validates, and modifies
precise geometry and topology, including geometric queries and repair.
_Avoid_: parser, renderer, full modeler inferred from a geometric evaluator

**Viewer**: The capability that presents engineering models and supports
navigation, selection, and engineering inspection through user interaction.
_Avoid_: mesh exporter, visualization data importer

**Engineering Model**: A shared description of a CAD document's definitions,
occurrences, geometry, topology, drawings, and engineering semantics, retaining
units, provenance, and explicit coverage limits.
_Avoid_: scene graph, vendor object graph, source feature history inferred from geometry

**Precise Geometry**: A representation of curves and surfaces through their
mathematical definitions and parameter domains rather than display samples alone.
_Avoid_: saved display mesh, rendered pixels, automatically qualified exact model

**Profile**: A closed, simple, oriented loop of segments in a plane — each segment a
straight line or a circular arc — that an operation sweeps or revolves. Its area and
the properties derived from it are integrated from the segments in closed form, so an
arc costs exactness nothing.
_Avoid_: a fixed menu of shapes (rectangle, circle, slot) as the type, an outline
sampled for display used as the region, a loop allowed to be open or self-crossing

**Fillet**: A rounded transition replacing a sharp edge between two faces, so the material
keeps a radius instead of a corner. Cadio's first closure is an equal-radius fillet on a
convex vertical edge of a prism, implemented as a rounded corner of the profile it was
swept from — exact, and narrower than a body-to-body fillet (ADR 0014).
_Avoid_: calling a rounded profile a chamfer, treating a fillet as a separate body

**Sketch**: An outline being drawn in the window — points on a plane, closed back to the
first — before it becomes a body. It is interface state until it closes, so one drawn body
is one undo step, and a refused outline stays on screen with its reason (ADR 0016).
_Avoid_: calling a sketch a constraint solver, or a drawn profile a second kind of profile

**Revolve**: A profile turned a full turn about an axis, so a straight segment sweeps a
plane annulus, a cylinder or a cone. Cadio's closure is a profile of straight segments on a
plane through a world axis, strictly to one side of it; the body is exact (Pappus for the
volume) and has no reference measurement behind it (ADR 0015).
_Avoid_: calling a partial turn a revolve, or a revolve an extrusion with a round profile

**Occurrence**: A part seen in a position: a reference to a definition, a placement and a
quantity, recorded as a document command so it replays and diffs like anything else. It
shows the definition's body placed and owns no shape of its own, so the part is edited once,
on its definition (ADR 0019).
_Avoid_: a copied body per instance, a placement stored on the definition, a "component" that
carries its own geometry

**Bill of Materials**: The list a document computes from its occurrences — one row per
definition, quantities summed, volume and area from the evaluated bodies. Computed, never
entered: editing a part changes the total with no edit to any row.
_Avoid_: an entered parts list, a per-instance row for one part placed many times

**Free-form surface**: A rational B-spline surface stated by a control net, weights and two
knot vectors. The model holds it and checks its shape; the kernel evaluates it; the analytic
surfaces stay analytic rather than being converted into splines. Its evidence is the round
trip: a plane, a cylinder and a cone written as NURBS agree with their closed forms to 1e-12
(ADR 0020).
_Avoid_: calling a tessellation a surface, calling a spline approximation an analytic surface,
claiming free-form support where tessellation or intersection is still refused

**Topology**: The oriented incidence and boundary relationships connecting
vertices, edges, faces, shells, and regions of an engineering model.
_Avoid_: triangle adjacency as CAD topology, unoriented connectivity

**Drawing**: An engineering document representation containing sheets, views,
entities, presentation styles, and annotations, with their coordinate relationships.
_Avoid_: screenshot, any planar 3D model, constraint-driven sketch

**Drawing Projection**: View-dependent drawing geometry derived from a 3D model,
including visibility classification of projected edges and silhouettes.
_Avoid_: importing an existing drawing, viewport clipping alone

**Display Representation**: Geometry and presentation data prepared for rendering,
with correspondence to engineering entities and an explicit approximation policy.
_Avoid_: precise geometry, rendered image, inherently lossless conversion

**Source State**: The explicitly selected saved configuration or representation
of an input document, together with the dependencies required to interpret it.
_Avoid_: first stream, current directory, guessed active configuration

**Capability Evidence**: Scoped observations and checks supporting a claim about
one implemented operation, input family, version, option set, and execution platform.
_Avoid_: installed binary as authorization, successful build as format qualification

**Document Program**: The ordered sequence of typed commands, their parameters,
their created and consumed entity identities, and any refusals that are the
saved source of truth for an engineering document. Geometry and product data are
computed from it.
_Avoid_: binary document with embedded history, model snapshot without intent, syntax as the artifact

**Document State**: The persisted, replayable form of a document: intent,
resolved identities and the evaluation report, readable and editable as one text.
_Avoid_: session state, editor buffer, unsaved model

**Action**: A typed call into a live session that is not a persisted state change:
selection, navigation, preview, live measurement, batch evaluation. An action that
persists must lower to a document state change.
_Avoid_: action as the only agent interface, action whose effect is not in the document

**Patch**: A proposed document change expressed as the text the document would
contain after it, reviewable before it is applied, applied atomically and
idempotently. An action initiated by an agent returns a patch instead of mutating.
_Avoid_: direct remote mutation, unreviewed write, two write paths

**Model Report**: The evaluated form of a document program written back beside it:
entity inventory, resolved selections, mass properties and any refusal. It is
how an agent reads a result without rendering.
_Avoid_: log file, diagnostic dump, untracked evaluation cache

**Persistent Identity**: An entity's opaque identity that survives a rebuild and
is never reassigned, making it the join key for selection, review, agent
references and product data.
_Avoid_: array index as identity, re-derived identifier per session

**Capability Closure**: The set of operations the kernel can perform exactly,
with the reason stated for each one it cannot. It is declared, versioned and
observable, and it is what a refusal reports.
_Avoid_: best-effort modeling, silent approximation, feature menu parity

**Capability Matrix**: The generated, machine-readable form of the capability
closure, quoted identically by the kernel, the command surface and the
documentation.
_Avoid_: hand-written support table, marketing matrix

**Reference Observation**: A recorded numeric result obtained from an external
modeler for conformance comparison. It is data, never code, payload or a runtime
dependency.
_Avoid_: vendor output as implementation, replayed reference binary

**Tracer Bullet**: A narrow but real end-to-end implementation with observable
acceptance criteria, used to validate architecture and user-visible behavior.
_Avoid_: mock-only demonstration, partial success presented as complete support

**Design Source**: The Rust crate a design is authored in: one function per part,
one statement per feature, each statement carrying the identity of what it
declares. It lowers to the document program, which stays the persisted form.
_Avoid_: the source as a second model, a generated file as the source, a verb
string standing in for a typed parameter

**Feature**: One statement in a design source that declares one modelling step —
a shell, a port, a hole, a fillet — together with its parameters. The id is its
first argument and is required: one identity per feature, unique within its part,
quoted by the window, the check result and a patch.
_Avoid_: a feature identified by its position in a list, a program record
inferred from geometry, a menu entry as the feature

**Rule**: A requirement stated in the design source about the geometry that comes
out — a minimum wall, a mass bound, a fit, a clearance — with the bound it must
hold and the tolerance the comparison uses. It is a value in the source, and
evaluation answers it.
_Avoid_: a rule held in a tool call, a passed check with no recorded bound, a
requirement nobody can review

**Check**: The answer evaluation gives to a design source's rules: a header naming
the kernel, the unit and the tolerance, then one line per finding with its
measured value and its outcome. It is a call's output, identical for identical
input.
_Avoid_: a committed report, a pass/fail bit with no value behind it, a
hand-corrected result

**Fit**: A declared relation between two faces of two parts, with the gap it must
land in and the tolerance of the comparison. Evaluation measures the gap on the
placed parts and answers beside the declaration.
_Avoid_: a measured gap with no declared intent, touching inferred from pixels, a
gap typed into a document by hand

**Clearance**: A declared minimum distance between two parts, measured on the
placed parts, so a product can state the space a battery or an antenna needs.
_Avoid_: interference as the only check, a clearance nobody declared, a hidden
constant in a tool call

**Boss**: A cylinder standing on a face of a body, adding the material above that
face. A union of a plate and a cylinder builds one, and its volume is the plate
plus the cylinder's part outside it.
_Avoid_: a cylinder placed beside a body and called joined, a boss approximated by
a drawn outline, material added by editing a face

**Pocket**: A cylinder sunk into a body, removing material down to a floor. A
removal of a cylinder from a plate builds one; a tool that passes through both
faces is a through hole rather than a pocket.
_Avoid_: a pocket with no floor, a hole described by its rim only, a cut whose
depth nobody stated

**Round feature**: One statement that stands a cylinder on a face of a body — a union raises a
boss, a removal drills a pocket, and a tool that passes through both faces is a through hole. Its
volume is a closed form, and a shape outside the closure (an oblique axis, two features whose
circles overlap, a body that is not a plate) is refused by name (ADR 0025).
_Avoid_: a cylinder placed beside a body and called joined, a general boolean called a round feature

**Run of walls**: The walls one round feature leaves where it cuts through several horizontal
faces. Every face between the tool's ends is a level, with a wall above and below it and a circle
the two share, so a bolt hole that opens on a boss's top and runs out of the plate's bottom is one
statement rather than one feature per face (ADR 0025).
_Avoid_: a feature recomputed once per face it crosses, a hole that stops at the first face it meets

**Level**: A horizontal face a run of walls crosses without opening on it — a circle the walls
above and below share, as when a hole passes a boss's own top face and continues into the plate
below (ADR 0025).
_Avoid_: a face with a hole in it, a step between two walls

**Build Cache**: Bodies already built, held outside the source under a key made of
the versions, the command, its parameters and the keys of the bodies it consumed.
It is derived data: a run reports how many statements it built, a bad entry is a
miss, and nothing derived is committed.
_Avoid_: a committed artifact standing in for the source, a cache trusted without
a key, a rebuild that silently skips a changed statement

**Placement**: Where a part sits and which way it faces: a spin about z, a tilt about x, a roll
about y, then a translation, in the design's millimetres — the order
`cadio_model::OccurrencePlacement` states. A part with no placement sits at the origin facing as
its own coordinates do.
_Avoid_: a placement baked into a feature's parameters, one part's position written into
another's shape, an occurrence and a placement used for the same thing
