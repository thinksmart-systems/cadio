## ADDED Requirements

### Requirement: On-canvas direct manipulation gizmos edit faces and edges with parametric write-back

Selecting a planar face SHALL present an on-canvas push/pull drag gizmo with live dimension readout and a compact context bar (`Extrude`, `Offset`, `Sketch on Face`, `Ask Agent`). Selecting an edge SHALL present a single-handle fillet/chamfer drag gizmo. Releasing a drag SHALL commit one atomic undo step and rewrite the owning `.rs` literal when writable, or report locked provenance without corrupting hand-authored control flow.

#### Scenario: Dragging a face push/pull handle updates geometry and writes back the Rust literal

- **WHEN** a user selects the top face of a box authored as `p.box_("plate", 40.0.mm(), 30.0.mm(), 0.0.mm(), 5.0.mm())` and drags the push/pull arrow by `+3.0 mm`
- **THEN** the solid updates live during drag, releasing commits one undo step with final height `8.0 mm`, and the `.rs` source literal is updated in place to `8.0`

#### Scenario: Dragging a formula-locked face preserves source integrity

- **WHEN** a user drags a face whose driving dimension is `FormulaLocked` or `LoopLocked`
- **THEN** the shell SHALL NOT overwrite the formula or loop in the `.rs` source and SHALL either apply an explicit downstream feature or report read-only provenance

### Requirement: Progressive Focus and Pro workspace modes share one live document

The desktop shell SHALL provide a one-click toggle between `Focus` (maker-friendly full-bleed canvas, ranged parameter sliders, on-canvas context gizmos, and floating Agent bar) and `Pro` (full Model tree, Rust DSL code editor, B-Rep diagnostics, and engineering drawings). Switching workspace modes SHALL preserve active document revision, camera state, selection, and undo history without reloading the document.

#### Scenario: Switching between Focus and Pro modes preserves live session state

- **WHEN** a user switches from `Focus` mode to `Pro` mode and back while an assembly face is selected at a custom camera orbit
- **THEN** the selection, camera orientation, revision counter, and undo stack remain identical with zero document rebuild

### Requirement: Desktop Share popover produces shareable visual media without blocking UI

The desktop shell SHALL provide a `Share` popover dedicated to visual showcase outputs—turntable GIFs, parameter/motion sweep GIFs (with optional section cutaway), and Studio RT PNG stills—using background execution so the UI remains responsive and cancellable without mutating the active document. CAD and fabrication exchange formats (`STEP`, `3MF`, `STL`, `DXF`) SHALL remain under the standard `Export` action.

#### Scenario: Sharing a motion sweep GIF leaves the live document unchanged

- **WHEN** a user generates a 360-degree `crank_deg` section-cutaway GIF from the `Share` popover
- **THEN** a valid GIF89a file is written to the chosen path while the live document revision, active `crank_deg` value, and undo history remain unchanged after rendering completes
