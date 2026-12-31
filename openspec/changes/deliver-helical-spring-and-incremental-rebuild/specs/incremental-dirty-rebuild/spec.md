## ADDED Requirements

### Requirement: Incrementally rebuild dirty bodies alongside rigid mate updates

`Session` SHALL provide a transactional Dirty-Body Incremental Rebuild tier between placement-only fast updates and full-document replay. When a parameter updates assembly mates or placements together with eligible standalone body-producing records, `Session` SHALL rebuild only the dirty bodies in place, re-solve mates, preserve untouched rigid bodies' `Arc<Body>` pointers and display templates, and refuse invalid edits without partial state mutation.

#### Scenario: Coupled travel parameter compresses one spring while skipping untouched rigid parts

- **WHEN** a parameter (such as `travel_mm` in `examples/showcase/coilover_shock_absorber.rs`) drives both a rigid `Slider` mate and a `doc.create_coil_spring` body across `0.0..=38.0 mm`
- **THEN** dirty-body incremental rebuild evaluates exactly 1 body definition (the coil spring) and skips all untouched rigid part definitions
- **AND** untouched rigid bodies keep identical `Arc<Body>` pointers and `RtScene` definition IDs
- **AND** the resulting BOM, world bounds, solved placements, and body volumes match a cold full-document replay bit-for-bit within floating-point tolerance

#### Scenario: Dirty-body refusal preserves prior session state atomically

- **WHEN** an incremental parameter edit pushes a dependent coil spring past coil bind
- **THEN** dirty-body incremental rebuild returns the structured coil-bind error immediately
- **AND** the session's bodies, placements, parameters, revision, and undo history remain completely unchanged

### Requirement: Drive interactive live slider, joint gizmo, and motion playback atomically

Focus parameter slider previews (`try_set_focus_parameter_preview`), direct viewport joint gizmo drags (`joint_gizmo::apply_motion_value`), and kinematic playback controls (`controls/kinematics.rs`) SHALL route coupled rigid-mate + dirty-body updates through the incremental fast path, committing one atomic undo step on release with zero Studio RT structure flash-back.

#### Scenario: Slider drag and commit produce one atomic undo step without Studio RT reset

- **WHEN** a user drags a Focus parameter slider or viewport Slider joint gizmo from `0.0` to `38.0 mm` and releases
- **THEN** live preview updates the piston placement and compressed coil spring in place on every drag tick
- **AND** committing on release records exactly one undo step, writes back the `.rs` literal, and preserves the final `RtScene::structure_signature` without resetting Studio RT
- **AND** `doc.undo` and `doc.redo` restore the exact `0.0 mm` and `38.0 mm` states
