# Mechanical terms guide feature discovery

## Status

Accepted for the design of `add-mechanical-term-discovery` (2027-01-01).
Implementation and qualification remain open.

## Context

“Recess the screw head” leaves the seat shape undecided. A counterbore has a
flat shoulder. A countersink has a conical seat. Either can hide a head, but
substituting one for the other changes how the screw bears on the part.

Even a precise name can be hard to find. The [command catalog](../../crates/cadio-app/src/mcp_facade.rs)
describes `doc.apply_custom_feature`. The name and parameters of
`cadio.std/counterbore_hole` live in a [feature schema](../../crates/cadio-design/src/custom_feature/builtins.rs).
In the other direction, [recognition](../../crates/cadio-app/src/session/m5.rs)
can report `hole_counterbore` on a solid with no recorded construction history.
These identifiers answer different questions.

## Decision

Keep one local, deterministic index of mechanical terms in the UI-independent
part of `cadio-app`. The Focus palette and agents consult the same index.
A term connects everyday phrases to a geometric distinction, a runnable Cadio
example and any applicable command, feature type or recognition kind. Several
terms can lead to the same operation. Rounding the top of a boss and blending
its root both use a fillet, on different edges.

Keep three decisions separate.

- **Meaning.** Show alternatives and the question that distinguishes them
  when a description leaves the shape open. A search rank never authorizes an edit.
- **Construction.** Resolve references against the active registry and feature
  schemas. Existing commands own parameters, availability, validation and
  refusals under [ADR 0032](0032-the-agent-reaches-the-registry-over-a-socket.md).
  Only the chosen operation and its ordinary records enter the document.
- **Identification.** Explain a selection from current recognition evidence and
  its supporting faces. Geometry alone cannot recover the original design
  statement, tolerances or manufacturing intent.

Use Cadio-authored parametric examples in isolation. Derive highlights from the
evaluated geometry using the [native renderer](0040-native-desktop-and-gpu-presentation.md).
[CADTerms](https://github.com/dannyow/cadterms/tree/0d77d701a03ca1df5ea1d788a5667bd76e38549f)
inspired the use of everyday descriptions and highlighted geometry. Author the
terms, queries and models independently under the [provenance policy](../provenance.md).

## Consequences

Command aliases alone would miss feature types and collapse ambiguous requests
onto a single action. A second executable vocabulary would duplicate schema
validation and replay semantics. A curated index costs maintenance as packages
change, so test its references and report missing routes explicitly. The index
can grow without changing the document format, kernel or runtime dependencies.
Measure retrieval, clarification and the geometry of an applied edit separately.
