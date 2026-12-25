## ADDED Requirements

### Requirement: Interactive 2D drawing workbench displays synchronized BOM balloons and orthographic break views

The native 2D drawing workbench (`cadio-app`) SHALL render resolved drawing sheets containing associative BOM callout balloons and orthographic Break Views using the same kernel-resolved projection as SVG, PDF, and DXF exports. Upstream parameter or assembly edits SHALL refresh balloon item numbers, leader anchors, break-line strokes, and true unshortened dimension text automatically.

#### Scenario: Interactive 2D drawing view updates break-view dimensions and BOM balloons live after a model edit

- **WHEN** a user opens an assembly drawing sheet containing associative BOM balloons and a broken shaft orthographic view in the 2D drawing workbench and then increases the shaft length parameter from `600.0 mm` to `750.0 mm`
- **THEN** the rendered 2D drawing displays the numbered BOM balloons, `Zigzag`/`SCurve` break boundaries, and the updated true unshortened B-Rep length `"750.00"` matching the exported SVG sheet

#### Scenario: Stale BOM balloon association surfaces an explicit refusal diagnostic in the drawing workbench

- **WHEN** an occurrence targeted by a persisted BOM balloon is removed from the document while the drawing sheet is open
- **THEN** the drawing workbench displays a clear refusal banner naming the missing occurrence rather than rendering a stale or misnumbered balloon

### Requirement: Viewport provides real-time wgpu Zebra reflection-stripe and Curvature Comb surface quality diagnostics

The desktop viewport and command surface (`view.zebra`, `view.curvature_comb`) SHALL provide display-only real-time `wgpu` Zebra reflection-stripe shading (adjustable stripe count, orientation, and view/world axis) and exact `SurfaceEval`-backed 3D Curvature Comb overlays (Gaussian, mean, principal, or edge curvature). Toggling or tuning either mode SHALL NOT mutate document revision or undo history, and comb buffers SHALL invalidate automatically on revision changes.

#### Scenario: Enabling Zebra reflection stripes shades curved surfaces with adjustable reflection bands and zero revision change

- **WHEN** a caller invokes `view.zebra` with `enabled: true`, `stripe_count: 16`, `orientation_deg: 0.0`, and `axis: "view"` on a filleted solid in the `wgpu` viewport
- **THEN** the rendered GPU frame displays alternating light/dark reflection stripes across the curved fillet and cylinder surfaces (verifiable by multiple luminance polarity crossings across the curved wall), changing `stripe_count` or `orientation_deg` updates the rendered bands on the next frame, and `session.revision()` and the undo stack remain unchanged

#### Scenario: Enabling Curvature Comb renders exact SurfaceEval quills and refreshes when geometry changes

- **WHEN** a caller invokes `view.curvature_comb` with `enabled: true`, `metric: "mean"`, `scale: 10.0`, and `samples: 24` on a document containing a cylindrical face and a planar face
- **THEN** the GPU overlay uploads non-zero comb line vertices on the cylindrical face whose quill lengths match `|1 / (2R)| * scale` while emitting zero-length quills on the planar face, `session.revision()` remains unchanged, and editing the cylinder radius invalidates and updates the uploaded comb vertices automatically

#### Scenario: Out-of-range Zebra or Curvature Comb parameters refuse cleanly without mutating viewport or document state

- **WHEN** a caller invokes `view.zebra` with `stripe_count: 0`, `stripe_count: 256`, or non-finite `orientation_deg`, OR invokes `view.curvature_comb` with `scale <= 0.0`, `samples < 2`, an unknown metric name, or a nonexistent entity ID
- **THEN** the command returns `CommandError::Refused` naming the offending parameter while preserving the previous viewport diagnostic settings and document revision
