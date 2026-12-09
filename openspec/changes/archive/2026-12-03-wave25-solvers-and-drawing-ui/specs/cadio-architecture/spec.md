## ADDED Requirements

### Requirement: Closed-loop SO(3) assembly constraint solver bridging cadio-model and cadio-kernel

`cadio-app::session::mate_solver` SHALL combine `cadio_model::mate::solve_mate_tree` with `cadio_kernel::constraint::AssemblySystem3` to solve both acyclic assembly trees and cyclic closed-loop kinematic chains (including four-bar and triangular mate loops and multi-parent occurrences) in `SO(3)` without windowing dependencies (`just ui-layering`), reporting residual, Jacobian rank, free DOF count, and `ConstraintStatus` and refusing inconsistent loops before mutating document state.

#### Scenario: Solve four-bar and triangular closed kinematic mate loops alongside tree mates

- **WHEN** `mate_solver` evaluates an assembly containing a closed four-bar or triangular mate cycle (such as revolute/coaxial/coincident joints closing back to a grounded root) or a standard acyclic mate tree
- **THEN** acyclic trees resolve deterministically with matching Jacobian rank diagnostics and closed kinematic loops converge via `cadio_kernel::constraint::AssemblySystem3` to consistent `OccurrencePlacement`s within solver tolerance while reporting `residual`, `rank`, `dof`, and `ConstraintStatus`
- **AND** geometrically inconsistent loops refuse with conflicting constraint diagnostics without mutating session placements or undo history

### Requirement: 2D sketch solver unification atop cadio_kernel::constraint::SketchSystem2

`cadio-app`'s 2D sketch constraint solver (`sketch.solve` and live `re_solve`) SHALL evaluate mixed straight segments, circular arcs, and circles through `cadio_kernel::constraint::SketchSystem2` alongside all existing sketch constraints while preserving `docs/architecture.md` dependency direction and zero windowing dependencies in `session/`.

#### Scenario: Solve mixed lines, arcs, and circles via SketchSystem2 with rank and DOF diagnostics

- **WHEN** `sketch.solve` or interactive sketch editing solves a profile mixing straight lines, circular arcs, and circles under coincident, distance, horizontal, vertical, parallel, perpendicular, fixed, tangent, concentric, equal, and radius constraints
- **THEN** `cadio_kernel::constraint::SketchSystem2` converges the geometry deterministically and reports residual, Jacobian rank, free DOF count, and `ConstraintStatus`, while conflicting constraints report `OverConstrained` or `Inconsistent` without producing non-finite coordinates

### Requirement: Multi-file sub-assembly composition contracts in Engineering Model

`cadio-model` SHALL declare `DRAG_DOF` (`"doc.drag_dof"`), `IMPORT_SUBASSEMBLY` (`"doc.import_subassembly"`), `DragDofParams`, `ImportSubassemblyParams`, and pure-model sub-assembly provenance and sketch spline/edge-link descriptors without adding workspace dependencies or file-decoding logic to `cadio-model`.

#### Scenario: Validate closed-schema sub-assembly and DOF contracts in cadio-model

- **WHEN** `cadio-model` contracts for `DRAG_DOF`, `IMPORT_SUBASSEMBLY`, `SubassemblyRef`, `SketchSpline`, and `ProjectedEdgeLink` are serialized, deserialized, and checked via `cargo test -p cadio-model`
- **THEN** `cadio-model` retains zero workspace dependencies, all parameter schemas reject unknown fields (`deny_unknown_fields`), and `ImportSubassemblyParams::path` declares `"format": "path"`
