## ADDED Requirements

### Requirement: Design sources author Class-A fairing, G2/G3 surface matching, and Sub-D cages with lossless lifting

`cadio-design::surfacing` SHALL provide typed Rust DSL builders and `eval_rust_dsl` support for variational NURBS fairing, G1/G2/G3 surface continuity matching, and Catmull-Clark `SubdCage` solid construction and extraction. Lowered `.cadio` programs containing these operations SHALL round-trip losslessly through `lift_document` with `unlifted.is_empty()`.

#### Scenario: Fairing, surface match, and Sub-D cage authored in Rust DSL evaluate and lift losslessly

- **WHEN** a Rust design source constructs a `SubdCage` solid, fairs a NURBS surface with `delta_max`, and matches a boundary to `G2`/`G3` via `cadio-design::surfacing`
- **THEN** `eval_rust_dsl` produces validated watertight solids matching kernel metrics, `lift_document` lifts every surfacing command with `unlifted.is_empty()`, and re-evaluating the lifted source yields identical geometry

#### Scenario: Invalid surfacing DSL arguments refuse before lowering

- **WHEN** a Rust design source passes a non-positive `delta_max` or an empty `SubdCage`
- **THEN** `cadio-design::surfacing` refuses before emitting document commands with a typed error naming the feature and offending parameter

### Requirement: Design sources author Mold & Castings and Sketch3D-based Piping/Wire Routing with lossless lifting

`cadio-design::mold` and `cadio-design::routing` SHALL provide typed Rust DSL builders and `eval_rust_dsl` support for shrinkage scaling, core/cavity mold splitting, `Sketch3D`-driven pipe runs, standard fittings (`Elbow`, `Tee`, `Flange`), and multi-conductor wire harnesses. Lowered `.cadio` programs SHALL round-trip losslessly through `lift_document` with zero unlifted records.

#### Scenario: Mold core/cavity split and Sketch3D pipe/harness assembly round-trip through eval_rust_dsl and lift_document

- **WHEN** a Rust design source authors (a) a drafted enclosure with shrinkage and `Mold::split` core/cavity blocks and (b) a `Sketch3D`-driven `PipeRoute` with `Elbow`/`Tee`/`Flange` fittings and a `WireHarness`
- **THEN** `eval_rust_dsl` builds closed validated B-Rep solids conserving mold volume and satisfying routing BOM lengths, `lift_document` lifts all mold and routing commands with `unlifted.is_empty()`, and re-evaluating the lifted source produces bit-identical geometry and BOMs

#### Scenario: Out-of-bounds shrinkage or bend-radius violations in DSL refuse before lowering

- **WHEN** a Rust design source declares a pipe or harness with bend radius below `min_bend_radius_mm`, invalid pipe wall thickness, or non-positive shrinkage scale
- **THEN** `cadio-design::{mold,routing}` refuses before emitting document commands with a typed diagnostic naming the offending feature and parameter
