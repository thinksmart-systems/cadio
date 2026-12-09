# Cad desktop shell

## Purpose

Define observable Wave 7 sketch workflow upgrades across `crates/cadio-app/`: selected
planar-face sketching with flush `at`-offset extrusion, automatic Normal-To +
Orthographic camera framing and exit restore, `Line`/`Rect`/`Circle`/`Arc` tools, plane
switching, `Backspace`/`sketch.undo_point` step-back, closed shape preview + on-canvas
`sketch:dim` pills, and direct keyboard numeric entry (`sketch.input` / `sketch:typed`).

## ADDED Requirements

### Requirement: Selected planar face sketching, flush `at`-offset extrusion, and automatic Normal-To/Orthographic framing

The session and shell SHALL support starting sketches hosted directly on selected
cardinal planar faces (`sketch.begin { on_face: true }` and `"Sketch on face"` inside
the planar-face `viewport:menu`), automatically orienting the camera `Normal-To` the
sketch plane in `Orthographic` projection on entry and restoring the prior camera upon
`sketch.close` or `sketch.cancel`, while honoring `CREATE_PROFILE` `at` offsets without
lateral auto-placement shift.

#### Scenario: Sketching on a selected planar face extrudes flush and restores camera

- **WHEN** a user selects a cardinal planar face on an existing body, opens `viewport:menu` (`viewport:menu:sketch`), enters sketch mode (`on_face: true`), and commits a profile of depth `D`
- **THEN** the camera aligns `Normal-To` the face in `Orthographic` mode while sketching, the resulting solid extrudes flush from that face outward (`Placement::default()` and exact `at` offset), `sketch.close` restores the pre-sketch camera, and non-cardinal tilted faces or missing face selections return clear refusals

### Requirement: Sketch drawing tools (`Line`, `Rect`, `Circle`, `Arc`), plane switching, and step undo

The sketch command surface and `sketch:bar` HUD SHALL provide `Line`, 2-click `Rect`,
center-radius `Circle`, segment `Arc`, pre-point `XY`/`XZ`/`YZ` plane switching
(`sketch.plane`), and `Backspace` / `sketch.undo_point` vertex/arc removal while keeping
all legacy sketch handles intact and keeping `sketch:bar` clear of the top-right `ViewCube`.

#### Scenario: Rect/Circle creation, plane switching, and step undo work deterministically

- **WHEN** a user switches between `Line`, `Rect`, and `Circle` tools, changes empty sketch plane via `sketch.plane`, or steps back with `sketch.undo_point` / `Backspace`
- **THEN** `Rect` produces a valid 4-corner CCW extrusion, `Circle` produces an exact 2-semicircle cylindrical solid matching `πr² × depth`, `sketch.plane` succeeds only before points exist and updates the aligned camera, and `sketch.undo_point` removes the latest point or armed/attached arc without aborting the sketch

### Requirement: On-canvas live dimension tags and direct keyboard numeric entry

While sketching, the viewport SHALL paint closed shape previews (`Rect` and `Circle`) in
`sheet()`, display non-blocking live dimension tags (`sketch:dim`) for active segment
lengths, rectangle extents, and circle radii, and accept direct numeric entry
(`sketch.input` and keyboard `sketch:typed` buffer) with two-stage `Escape`/`Backspace`.

#### Scenario: Live canvas dimension pill and numeric keyboard entry place exact geometry

- **WHEN** an active sketch has an anchor point and live cursor or typed numeric input (`"12"`, `"8x4"`, `"4.5"`)
- **THEN** `sketch:dim` renders exact current geometry measurements on canvas, `sketch:typed` previews buffered keystrokes (`commit: false`), and committing applies exact segment length, `W × H` rectangle, or radius `R` circle dimensions with two-stage `Backspace`/`Escape` handling
