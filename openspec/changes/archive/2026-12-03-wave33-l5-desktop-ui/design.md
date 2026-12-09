# Design: Wave 33 L5 Desktop UI Surface, G2 Blend Continuity, and Interactive Diagnostics

## Architecture & Module Boundaries

- **`cadio-model` (`commands.rs`)**:
  - `BlendContinuityMode` (`#[serde(rename_all = "snake_case")]`, `#[default] G1`, `G2`) is added as an `Option<BlendContinuityMode>` field `continuity` with `#[serde(default, skip_serializing_if = "Option::is_none")]` on `FilletParams` and `FilletVariableParams`. Legacy `.cadio` documents without `continuity` deserialize identically as `None`.
  - `validate` refuses `continuity: "g2"` when combined with `chordal_width`, `overflow_mode`, or non-positive `radius`.
- **`cadio-design` (`part.rs`, `eval.rs`, `lift.rs`)**:
  - Typed part builders, DSL evaluation, and `.cadio` lifting preserve `continuity` losslessly (`None` by default, `Some(BlendContinuityMode::G2)` when set).
- **`cadio-app` (`session/m4.rs`)**:
  - `fillet_with_params` includes `params.continuity == Some(BlendContinuityMode::G2)` in `force_general` so `G2` never falls back to legacy `fillet_vertical_edges`, and dispatches to `cadio_kernel::blend::fillet_edges_g2`.
  - `fillet_variable_feature` dispatches `continuity: Some(BlendContinuityMode::G2)` to `cadio_kernel::blend::fillet_edges_variable_with_continuity` with `BlendContinuity::G2Curvature`, without falling back to G1 `fillet_edge_variable`.
- **`cadio-app` (`shell/`)**:
  - **Ribbon & `doc.partition`**: `doc.partition` remains `.off_tile()` in the 255-command registry and is surfaced from `BOOLEAN_MENU_ITEMS` (`Boolean ▾` popover), preserving the 5-section `Model` ribbon layout at `1280×720`. `PARTITION` task card binds `bodies`, `keep`, and `split_cells` with before/after feature diff preview.
  - **Fillet task cards**: `FILLET` and `FILLET_VARIABLE` task cards expose `continuity` (`G1`/`G2`), multi-edge picking (`edges`/`edge_ids`), radius law (`Linear`, `Smooth`, `Table`), and `chordal_width`.
  - **Kinematic sweep scrubber**: Calls read-only `observe.kinematic_sweep`, caches `KinematicSweepOutcome` in `Shell` state (zero document mutation), drives `scene_with_placement_overrides` for waypoint `i`, and passes `colliding_pairs` to `interference_highlight_entities()` for GPU clash highlighting. `Esc` (`ui.escape`) or close resets sweep state cleanly.
  - **TNP rebind badges**: Reads `session.brep_scope().rebinds()` / `observe.brep_scope` inside Inspector `PROVENANCE` using theme tokens (`t.ok`/`t.accent_ink` for `lineage`, `t.warning` for `signature_fallback`, `t.axis_x` for `unresolved`), with click-to-select on `consumer_feature`.

## Independent & UI Invariants

- All shell styling uses `Theme` / `Tokens` (`just ui-tokens`, `just ui-type`) and preserves `session/` vs `shell/` layering (`just ui-layering`).
- Zero `HashMap`/`HashSet`, zero `unsafe`, zero `#[ignore]`, domain-native naming (`just naming`).
