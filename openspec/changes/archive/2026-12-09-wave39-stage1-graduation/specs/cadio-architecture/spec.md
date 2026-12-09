## ADDED Requirements

### Requirement: Sketch corner and end editing

`cadio-kernel::sketch_edit` SHALL extend one end of an open sketch segment along its own line to the
nearest segment it meets, SHALL round the corner where two segments meet with a tangent arc, and SHALL
bevel it at two independent distances, trimming both legs in each case, and SHALL refuse an edit it
cannot honour rather than clamping it.

#### Scenario: Extend a segment onto the next thing it meets

- **WHEN** `extend_to_first_intersection` receives an open segment end and a loop or construction line
  ahead of it
- **THEN** the named end moves onto the first crossing along the segment's own line, the geometry it
  runs onto is unchanged, and an end with nothing ahead is refused in words

#### Scenario: Round or bevel a corner and refuse an edit that does not fit

- **WHEN** `fillet_corner` or `chamfer_corner` receives two adjacent segments of a closed outline and a
  radius or two distances that fit the legs
- **THEN** the shared vertex is replaced by two tangent points and one arc (or one straight bevel), both
  legs are trimmed, and a zero, non-finite, over-long, or same-segment edit is refused by naming the
  condition while leaving the outline exactly as it was

### Requirement: Published sketch inference and constraint state

`cadio-app` SHALL publish the live inference cue, the sketch's degrees of freedom, and its constraint
state through the same accessors the overlay, the status bar and the inspector read, and SHALL clear
them when no sketch is open.

#### Scenario: Read the cue and the freedom of a drawn outline

- **WHEN** the cursor hovers a position that infers a horizontal, vertical or coincident relation, and
  a constraint is stated on the outline
- **THEN** `sketch_snap_preview` returns that relation as one word, `sketch_dof` reports the remaining
  freedom before and after the constraint, `sketch_constraint_state` reports `under_constrained` for a
  free outline, and closing the sketch clears the cue

#### Scenario: Keep a corner edit and its constraints coherent

- **WHEN** a constraint names a segment index and a fillet or chamfer renumbers that segment
- **THEN** the constraint that can no longer describe the edited loop is dropped rather than re-applied
  to the new bevel, the arc or bevel survives the re-solve, and undo restores the exact pre-edit loop

### Requirement: Stage 1 graduation benchmarks

`crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs` SHALL hold one end-to-end benchmark per
Stage 1 closure, each authored through the real command, session or shell layer and each asserting on
geometry, a bill of materials, or a written file rather than on a response shape.

#### Scenario: Measure every Stage 1 closure as one part

- **WHEN** the benchmarks suite runs
- **THEN** a bored plate round-trips STEP with its face and shell topology and volume conserved, a
  curved boolean cut and multi-body union plus a tangent-chain fillet and a walled shell each land as a
  valid closed manifold of positive volume, a linked external sub-assembly is measured on the bill and
  reloads after its file changes, a production sheet resolves to DXF, SVG and vector PDF with every
  view and an associative dimension, and a closed sketched loop extrudes into a solid whose volume
  matches the loop's own polygon area less its bevel
