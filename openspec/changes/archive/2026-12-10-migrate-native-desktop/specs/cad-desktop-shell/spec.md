## ADDED Requirements

### Requirement: Embedded native CAD viewport

The desktop SHALL render the interactive scene into the Native Shell GPU frame using normal RGB channels, the negotiated format and premultiplied sRGB. On the macOS IOSurface path, Cadio SHALL neither read back the interactive colour image nor upload it through a CPU image cache.

#### Scenario: An operator picks a face through a native viewport

- **WHEN** a plate with a through-hole is shown and the camera moves or the viewport changes display scale
- **THEN** the hole remains open, picking names the visible face at the pointer, and pressing a HUD control does not select the model behind it

#### Scenario: A translucent coloured edge covers part of a pixel

- **WHEN** multisample coverage, model alpha or shadow partially covers the target
- **THEN** red and blue remain distinct and the resolved pixel composites with the intended colour and coverage over light and dark backgrounds

#### Scenario: A headless client requests a capture

- **WHEN** a client invokes view.capture without opening the desktop
- **THEN** the PNG depicts the requested scene and camera without any window overlays

### Requirement: Verifiable installation and updates

A macOS install SHALL provide one Cadio.app and a CLI entry to its executable. Stable and beta updates SHALL validate the artifact before replacing an installation. Public macOS packages SHALL be signed and notarized. A Linux installation SHALL register the GTK app and its document type for the installing user, preserve existing default handlers, and expose the installed binary through the CLI link.

#### Scenario: An update is rejected

- **WHEN** a checksum, identity or public package verification fails
- **THEN** the current app and CLI remain usable and user documents are unchanged

#### Scenario: A Linux desktop opens an installed document

- **WHEN** the operator opens a Cadio document with the registered application, including a path containing spaces
- **THEN** the native window loads that document from the installed package

## MODIFIED Requirements

### Requirement: Scrollable workspace containers, active palette app-bar control, and inspect compare tile

Overflowing workspace containers SHALL scroll rather than clip their contents,
inert app-bar settings furniture SHALL be replaced by an active palette button,
and `ui.toggle_diff` SHALL appear on the `Inspect` ribbon under `Observe`.

#### Scenario: Browser, side panes, ribbon, timeline strip, and palette scroll when overflowing

- **WHEN** the browser tree, an open side pane (`text`, `diff`, `bom`, `agent`, or `design`), the ribbon tiles strip, the history timeline strip, or the command palette list holds more items than fit the viewport bounds
- **THEN** each container uses a stateful native scroll container along its overflow axis (vertical for tree, side panes, and palette; horizontal for ribbon tiles and history chips) so controls and rows remain reachable without clipping
- **AND** fixed timeline transport controls and summary counters remain visible outside the horizontal chip scroll region

#### Scenario: App bar triggers the palette and Inspect ribbon exposes Compare

- **WHEN** the shell renders the application bar and the `Inspect` ribbon tab
- **THEN** the application bar publishes `appbar:palette` bound to `ui.palette` with no inert `appbar:settings` furniture
- **AND** activating `appbar:palette` opens the command palette
- **AND** the `Inspect` tab's `Observe` group renders `toolbar:ui.toggle_diff` (`Compare`), which toggles the version-comparison side pane

### Requirement: True 3D wgpu Gizmo Pipeline with Perspective Foreshortening and Depth/X-Ray Cueing

When GPU rendering is available, the viewport SHALL render `Dimension` arrows (3D cylinder
shaft, 3D tapered cone head, and anchor collar), `Move` triad (3D arrows and 3D hub sphere),
and `Rotate` rings (3 orthogonal RGB 3D tori and active drag sector sweep) through a
dedicated 3D wgpu gizmo pipeline with camera-distance sizing, true 3D perspective
foreshortening, studio shading, and two-pass depth/X-ray cueing, retaining 2D vector
rendering only as a non-GPU fallback.

#### Scenario: 3D gizmo primitives preserve color channels, perspective foreshortening, and X-ray depth cueing

- **WHEN** the GPU renderer draws `GizmoMeshKind::{Arrow, Hub, Ring}` primitives alongside scene solids
- **THEN** world-aligned X, Y, and Z primitives present red, green, and blue respectively in the host’s negotiated texture format, an arrow tilted toward the camera foreshortens in screen span relative to a perpendicular arrow of equal world length, portions in front of solids render opaque with 3D studio shading, and portions behind solids render softly translucent through the `gizmo_xray` pass

#### Scenario: Interactive hitboxes remain synchronized and 2D paint_gizmos serves as non-GPU fallback

- **WHEN** the shell renders active gizmos on a GPU-capable host vs. a host without a GPU adapter
- **THEN** both paths publish matching interactive `gizmo:*` hitboxes and `gizmo:badge` positions for pointer input and `observe.handles`, the GPU path avoids duplicate 2D arrow/ring strokes over the 3D render, and the non-GPU path falls back cleanly to 2D `paint_gizmos`
