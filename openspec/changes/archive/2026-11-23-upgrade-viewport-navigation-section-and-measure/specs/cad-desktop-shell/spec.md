# Cad desktop shell

## Purpose

Define observable Wave 6 viewport precision navigation (Zoom-to-Cursor, Orthographic/Perspective
projection, planar Normal-To view), GPU live Section Plane, exact B-Rep Measure tool with
3D dimension leaders, and right-click viewport context menu capabilities across
`cadio-viewer` and `cadio-app`.

## ADDED Requirements

### Requirement: Cursor-pinned Zoom-to-Cursor, Orthographic/Perspective projection, and planar Normal-To navigation

The camera and command surface SHALL support `Projection::{Perspective, Orthographic}`
toggled or set via `view.projection` and `nav:projection`, cursor-pinned `view.zoom`
(`dolly_at`) keeping the target-plane point stationary under pointer `(x, y)`, and
`view.normal_to` aligning the camera perpendicular to a selected or explicit planar B-Rep
face while preserving zero chrome height changes.

#### Scenario: Perspective/Orthographic toggle, Zoom-to-Cursor, and Normal-To work end to end

- **WHEN** `view.projection` toggles to Orthographic, `view.zoom` is invoked with an off-center cursor `(x, y)`, or `view.normal_to` runs on a selected planar face
- **THEN** `observe.ui` reports `"projection": "orthographic"`, `camera.dolly_at` shifts `camera.target` toward `(x, y)` so the target-plane point stays projected at the same pixel, and `view.normal_to` aligns `eye_direction()` with the face's world outward normal while refusing with a clear message when no planar face is selected

### Requirement: GPU live Section Plane with axis/offset HUD and interior wall shading

The viewer state, GPU renderer, and viewport HUD SHALL support an interactive section
clipping plane (`view.section`) along `X`, `Y`, or `Z` with `offset` and `flip`,
floating `section:bar` controls when active, PickCache invalidation on section changes,
and distinct double-sided interior cut-wall shading.

#### Scenario: Section plane slices open geometry and updates GPU pick cache and HUD

- **WHEN** `view.section` enables slicing along an axis with a given `offset` or `flip`
- **THEN** `section:bar` renders `section:axis:{x,y,z}`, `section:minus`, `section:offset`, `section:plus`, `section:flip`, and `section:close`, the GPU shader discards clipped fragments while shading exposed interior walls differently from exterior faces, and toggling section off restores full unclipped rendering and picking

### Requirement: Exact B-Rep Measure tool with 3D dimension leader and floating readout HUD

The session and shell SHALL compute exact B-Rep measurements (`observe.measure` from
placed `CurveDef` and `SurfaceDef`) for single edges, single faces, and two-entity
selections, toggleable via `ui.toggle_measure` / `nav:measure` with `measure:bar` HUD
and a 3D projected dimension leader overlay inside the viewport.

#### Scenario: Measure tool reports exact B-Rep line length, circle diameter, and parallel-face distance

- **WHEN** `ui.toggle_measure` opens `measure:bar` with a line edge, cylindrical face/edge, or two parallel planar faces selected
- **THEN** `observe.measure` and `measure:bar` report the exact model length, diameter, or perpendicular distance in document units without mutating document revision, and render the projected leader line between `anchor_a` and `anchor_b` when both anchors exist

### Requirement: Right-click viewport context menu with deterministic Escape dismissal

Right-clicking the viewport or invoking `ui.viewport_menu` SHALL present `viewport:menu`
containing planar-face contextual actions (`Normal to face`, `Measure`, `Section`,
`Fillet`, `Hide body`) or empty-space view actions (`Fit view`, `Ortho / Persp`,
`Section plane`, `Measure tool`, `Toggle grid`) and SHALL dismiss cleanly on `ui.escape`
before clearing selection.

#### Scenario: Viewport context menu surfaces contextual actions and dismisses cleanly

- **WHEN** `ui.viewport_menu` opens over a selected planar face or background and `ui.escape` is subsequently invoked
- **THEN** `viewport:menu` exposes the matching contextual actions (`viewport:menu:normal_to` on a planar face, `viewport:menu:fit` otherwise) and closes on `ui.escape` without clearing the active selection
