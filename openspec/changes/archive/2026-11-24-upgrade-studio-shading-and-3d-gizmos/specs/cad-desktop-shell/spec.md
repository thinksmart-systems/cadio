# Cad desktop shell

## Purpose

Define observable Wave 9 viewport shading, solid section capping, and 3D direct-manipulation
requirements in `crates/cadio-app/`: 3-point studio lighting + ground contact shadow +
4 viewport material presets (`view.material`), stencil-buffered 45° hatched GPU section caps,
true 3D wgpu gizmo rendering with depth/X-ray cueing, `GizmoMode::Rotate` (`tilt`, `roll`,
`spin`), and inline 3D numeric gizmo entry (`gizmo:inline_input` + `ui.gizmo_set`).

## ADDED Requirements

### Requirement: 3-Point Studio Shading, Ground Contact Shadow, and Viewport Material Presets

The GPU viewport renderer and session command surface SHALL render solids with 3-point
key/fill/Fresnel-rim studio lighting and `+Y` hemisphere bounce, SHALL support an optional
soft ground contact shadow quad beneath opaque shaded bodies when sectioning is inactive,
and SHALL provide display-only `view.material` presets (`clay`, `aluminum`, `slate`,
`acrylic`) exposed under `View > Display` without altering fixed chrome heights or document
undo history.

#### Scenario: Material presets switch viewport look without mutating document history or chrome bounds

- **WHEN** a solid body is displayed and `view.material` is invoked or pressed via `View > Display` (`toolbar:view.material:clay`, `toolbar:view.material:aluminum`, `toolbar:view.material:slate`, `toolbar:view.material:acrylic`)
- **THEN** `ViewState::material` updates to the chosen preset (`clay` default), the GPU studio shader renders distinct material albedo/specular/Fresnel-rim luminance profiles, `toolbar:view.material:<active>` highlights as current, `session.revision()` and undo/redo history remain unchanged, and fixed shell chrome heights (`112 px` top, `66 px` bottom) do not grow

#### Scenario: Ground shadow and CPU fallback behave cleanly across modes and headless adapters

- **WHEN** `ground_shadow` is enabled on opaque shaded solids vs. in `SeeThrough` / `Wireframe` / active section modes or when no GPU adapter is available
- **THEN** opaque unsectioned GPU shaded frames render a soft feathered contact shadow on the horizontal ground plane beneath the model while `SeeThrough`, `Wireframe`, and active section passes omit the ground shadow, default `Clay` maintains smooth curved-wall luminance ramps, and CPU fallback keeps rendering solid faces from theme tokens without failing `view.material`

### Requirement: Solid Stencil-Buffered Hatched GPU Section Cap

When live GPU sectioning (`view.section`) is enabled on opaque shaded solids, the GPU
renderer SHALL seal sliced closed solid interiors using a two-sided `Depth24PlusStencil8`
stencil parity pass and a world-space 45° diagonal hatched cross-section cap that preserves
through-holes and internal voids rather than leaving hollow openings.

#### Scenario: Section plane seals a closed solid with world-space 45° hatching and leaves through-holes open

- **WHEN** `view.section` slices across a closed solid containing a through-hole or internal void in `Shaded` or `ShadedEdges` mode
- **THEN** pixels inside solid cross-sections are filled by the anti-aliased world-space 45° hatched `section_cap` pass locked to the clip plane basis, while pixels inside the through-hole or internal void retain stencil `0` and remain open to reveal interior walls or background behind the cut

#### Scenario: Non-opaque modes and picking remain unaffected by section capping

- **WHEN** `view.section` is active in `Wireframe` or `SeeThrough` mode, on CPU fallback without GPU, or during `Renderer::pick`
- **THEN** `Wireframe` and `SeeThrough` omit solid section caps, CPU fallback avoids fabricating unclipped caps, and GPU identity picking (`pick_depth` `Depth32Float`) continues returning exact visible face identities

### Requirement: True 3D wgpu Gizmo Pipeline with Perspective Foreshortening and Depth/X-Ray Cueing

When GPU rendering is available, the viewport SHALL render `Dimension` arrows (3D cylinder
shaft, 3D tapered cone head, and anchor collar), `Move` triad (3D arrows and 3D hub sphere),
and `Rotate` rings (3 orthogonal RGB 3D tori and active drag sector sweep) through a
dedicated 3D wgpu gizmo pipeline with camera-distance sizing, true 3D perspective
foreshortening, studio shading, and two-pass depth/X-ray cueing, retaining 2D vector
rendering only as a non-GPU fallback.

#### Scenario: 3D gizmo primitives preserve color channels, perspective foreshortening, and X-ray depth cueing

- **WHEN** the GPU renderer draws `GizmoMeshKind::{Arrow, Hub, Ring}` primitives alongside scene solids
- **THEN** world-aligned Red X / Green Y / Blue Z primitives preserve `.bgr` color fidelity, an arrow tilted toward the camera foreshortens in screen span relative to a perpendicular arrow of equal world length, portions in front of solids render opaque with 3D studio shading, and portions behind solids render softly translucent through the `gizmo_xray` pass

#### Scenario: Interactive hitboxes remain synchronized and 2D paint_gizmos serves as non-GPU fallback

- **WHEN** the shell renders active gizmos on a GPU-capable host vs. a host without a GPU adapter
- **THEN** both paths publish matching interactive `gizmo:*` hitboxes and `gizmo:badge` positions for pointer input and `observe.handles`, the GPU path avoids duplicate 2D arrow/ring strokes over the 3D render, and the non-GPU path falls back cleanly to 2D `paint_gizmos`

### Requirement: 3D Rotate Gizmo (`GizmoMode::Rotate`) and Inline 3D Numeric Input

`ui.gizmo_mode` (`g` / `nav:gizmo`) SHALL support four modes (`dimension`, `move`,
`rotate`, `off`) cycling through all four on repeated `g` / `nav:gizmo` invocations;
`Rotate` mode SHALL expose three orthogonal RGB rings driving `tilt` (X), `roll` (Y),
and `spin` (Z) with ray-plane angular dragging, `Shift` 15° snapping, live sweep/degree
readout, and single-step undo; and clicking a gizmo handle (`<= 3 px`) or clicking
`gizmo:badge` SHALL open `gizmo:inline_input` backed by `ui.gizmo_set`.

#### Scenario: Rotate mode cycles via `g`, drags placement angles with 15° Shift snap, and undoes in one step

- **WHEN** a committed body is selected, pressing `g` cycles `dimension -> move -> rotate -> off -> dimension`, and in `rotate` mode the user drags `gizmo:rotate:tilt`, `gizmo:rotate:roll`, or `gizmo:rotate:spin` (or invokes `ui.gizmo_drag`) with optional `Shift` / `snap: true`
- **THEN** `observe.handles` publishes the active `gizmo:rotate:*` handles, ray-plane dragging updates placement rotation with 15° increments when snapped while displaying live degree readout and GPU sector sweep, and the entire drag reverts in a single `doc.undo` step

#### Scenario: Click-to-edit opens gizmo inline numeric input and commits exact value via `ui.gizmo_set`

- **WHEN** a user clicks an active gizmo handle with drag distance `<= 3 px` or clicks `gizmo:badge`, types an exact numeric value into `gizmo:inline_input`, and presses `Enter` (or presses `Escape`)
- **THEN** `gizmo:inline_input` opens near the handle tip isolating keystrokes from viewport shortcuts; `Enter` executes `ui.gizmo_set { handle, value }` to apply the exact edit in one undo step and closes the box; `Escape` closes the box with zero document mutation; and `ui.gizmo_set` refuses empty handles, unknown handles, or non-finite values with structured errors
