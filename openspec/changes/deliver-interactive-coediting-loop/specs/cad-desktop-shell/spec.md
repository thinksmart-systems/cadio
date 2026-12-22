## ADDED Requirements

### Requirement: Viewport pin annotations bind user comments to persistent topology and source locations

The desktop shell SHALL provide a Pin annotation action that resolves a 3D viewport pick via the GPU ID buffer to a persistent `(entity_id, face_id)` pair, joins it with the owning feature's `SourceLocation` when authored in a Rust design source, and delivers a structured annotation payload to the active Agent channel. Clicking empty viewport background SHALL NOT fabricate a topology target and SHALL report an explicit miss.

#### Scenario: Pinning a face on an assembly occurrence resolves topology and source line

- **WHEN** a user activates Pin mode and clicks a face on an occurrence in a 477-body assembly authored in Rust DSL
- **THEN** the GPU ID buffer resolves the exact `(entity_id, face_id)` without running CPU full-scene projection, attaches the owning `.rs` file and line number, and populates the Agent request with the user's comment

#### Scenario: Pinning empty background is refused cleanly

- **WHEN** a user clicks empty background space in Pin mode
- **THEN** no annotation payload is dispatched to the Agent and the shell reports that no geometry was hit

### Requirement: Ranged design parameters render as live bidirectional sliders

Any numeric parameter declared with `#[param(range = lo..hi)]` SHALL surface as an interactive slider in the desktop shell bounded to `[lo, hi]`. Dragging the slider SHALL update the 3D viewport through the zero-rebuild fast path without pushing intermediate undo checkpoints or rebuilding the sidebar tree; releasing the slider SHALL commit a single undo step and write back the updated literal to the owning `.rs` source when AST ownership permits.

#### Scenario: Dragging and releasing a ranged parameter updates geometry and writes back source

- **WHEN** a user drags `#[param(range = 0.0..360.0)] const crank_deg: f64 = 0.0;` to `90.0` and releases the slider
- **THEN** the viewport updates smoothly via the placement/kinematic fast path during drag, exactly one undo step is recorded on release, and the `.rs` declaration is rewritten in place to `90.0`

#### Scenario: Formula-locked parameter refuses silent source overwrite

- **WHEN** a parameter or binding is classified as `FormulaLocked` or `LoopLocked`
- **THEN** the slider indicates read-only / non-rewritable provenance and SHALL NOT corrupt hand-authored control flow in the `.rs` file
