## ADDED Requirements

### Requirement: Assembly mate commands with MateKind and TopologyAnchor frames

The program SHALL support `doc.mate`, `doc.remove_mate`, and `doc.set_mate_value` commands carrying `MateKind` (`coincident`, `concentric`, `parallel`, `perpendicular`, `distance`, `angle`, `fastened`, `revolute`, `slider`) and `TopologyAnchor` semantic frame references, persisting canonically across save and reload.

#### Scenario: Persist and replay assembly mate commands cleanly

- **WHEN** a document records `doc.mate` with parent and child `TopologyAnchor` references, updates its value via `doc.set_mate_value`, or removes it via `doc.remove_mate`
- **THEN** canonical serialization and reload replay the exact mate records and identities
- **AND** documents without mates preserve byte-identical Schema 2 output

#### Scenario: Refuse unknown occurrences, missing anchors, or invalid mate values

- **WHEN** `doc.mate` or `doc.set_mate_value` names an unknown occurrence, unresolvable `TopologyAnchor`, non-finite scalar, or scalar on a non-scalar `MateKind`
- **THEN** the command refuses by name without mutating the document or existing placements

### Requirement: Closed-form deterministic mate tree solver and cycle refusal

`solve_mate_tree` SHALL traverse the mate forest topologically from root occurrences, computing each child `OccurrencePlacement` transform in closed form from its parent frame, and SHALL refuse cycles with `MateError::Cycle` and multi-parent conflicts without partial mutation.

#### Scenario: Solve parent-child mate chains deterministically into OccurrencePlacement

- **WHEN** `solve_mate_tree` evaluates a valid parent-child mate tree across `coincident`, `concentric`, `parallel`, `perpendicular`, `distance`, `angle`, `fastened`, `revolute`, and `slider`
- **THEN** every child `OccurrencePlacement` is computed in closed form identically across repeated runs
- **AND** root placements compose down the entire subtree

#### Scenario: Refuse cyclic or multi-parent mate graphs before mutating placements

- **WHEN** adding or evaluating a mate introduces a self-loop, a cycle (`A -> B -> A`), or a second parent on an already-mated child
- **THEN** `solve_mate_tree` returns `MateError::Cycle` (or the multi-parent refusal) naming the offending edge
- **AND** all existing `OccurrencePlacement` transforms stay untouched

### Requirement: Automatic downstream re-alignment and single-joint DOF state

Changing an upstream dimension, parameter, or parent placement SHALL automatically re-evaluate `solve_mate_tree` to re-align mated children, while `Revolute` (angle) and `Slider` (offset) mates SHALL track single-joint DOF state updated by `doc.set_mate_value`.

#### Scenario: Upstream parameter or dimension edit re-aligns mated child occurrences

- **WHEN** an upstream part's dimension, bound parameter, or parent occurrence placement changes
- **THEN** `solve_mate_tree` re-evaluates automatically from updated `TopologyAnchor` frames
- **AND** downstream child `OccurrencePlacement` transforms update to preserve the mate constraint

#### Scenario: Revolute angle and Slider offset update single-joint DOF state

- **WHEN** `doc.set_mate_value` updates a `Revolute` mate's angle in degrees or a `Slider` mate's axial offset in document length units
- **THEN** the mate's stored DOF state updates and `solve_mate_tree` rotates or translates the child subtree along the joint axis in closed form
