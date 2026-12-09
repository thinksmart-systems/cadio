## ADDED Requirements

### Requirement: Closed-schema mate commands and observe.mates observation

The registry SHALL expose `.off_tile()`, `#[serde(deny_unknown_fields)]`, zero-path commands `doc.mate`, `doc.remove_mate`, `doc.set_mate_value`, and read-only `observe.mates` reporting mate definitions, kinds, anchors, and solved DOF values.

#### Scenario: Execute mate commands and query observe.mates with closed schemas

- **WHEN** `doc.mate`, `doc.set_mate_value`, `doc.remove_mate`, and `observe.mates {}` are called and their schemas inspected
- **THEN** `observe.mates` returns every active mate's `id`, `kind`, parent/child `TopologyAnchor`, and solved scalar/DOF state without mutating `Session`
- **AND** all four commands declare `.off_tile()`, `additionalProperties: false`, and zero host path fields without breaking `the_scoped_commands_are_the_reviewed_ones` or `just ui-layering`

### Requirement: Inspector mates rows in Browser and Inspector

The Browser/Inspector SHALL render `inspector:mates` rows listing active assembly mates with kind/anchor labels, scalar DOF readouts, and edit/remove controls while keeping `112 px` top and `66 px` bottom chrome invariant.

#### Scenario: Display inspector:mates rows and preserve fixed chrome heights

- **WHEN** an assembly document with one or more `doc.mate` entries opens in the desktop shell
- **THEN** `inspector:mates` renders a row per mate showing its identifier, `MateKind`, parent/child anchors, and current scalar/DOF value
- **AND** removing or editing a mate updates the tree and 3D placements while keeping `112 px` top and `66 px` bottom chrome heights intact

### Requirement: Interactive single-joint DOF preview committing in one undo step

For `Revolute` (angle) and `Slider` (offset) mates, dragging or scrubbing the `inspector:mates` DOF control SHALL preview the child subtree transform live without mutating `Session` history and SHALL commit `doc.set_mate_value` atomically in 1 undo step.

#### Scenario: Live Revolute or Slider DOF drag previews smoothly and commits in one undo step

- **WHEN** a user drags or scrubs a `Revolute` angle or `Slider` offset control in `inspector:mates` and releases to commit (or presses `Escape` to cancel)
- **THEN** mid-drag preview updates the viewport child subtree placement via `solve_mate_tree` without incrementing `Session::revision()`, `undo_depth()`, or `is_dirty()`
- **AND** releasing commits `doc.set_mate_value` in **1** undo step reverted cleanly by `doc.undo`, while cancelling restores the pre-drag placement unchanged
