# Change: Wave 33 L5 Desktop UI Surface, G2 Blend Continuity, and Interactive Diagnostics

## Why

Waves 29–32 delivered L5 kernel and session capabilities (`doc.partition`, `observe.kinematic_sweep`, `observe.brep_scope` TNP rebinds, and `BlendContinuity::G2Curvature`), but four gaps remain in the command model and desktop shell:

1. **No `doc.fillet` / `doc.fillet_variable` continuity parameter.** `FilletParams` and `FilletVariableParams` cannot request `G2` curvature-continuous blends (`BlendContinuity::G2Curvature`), nor can the `FILLET` / `FILLET_VARIABLE` task cards expose G1/G2 continuity, multi-edge selection, radius laws, and chordal width.
2. **`doc.partition` has no desktop UI entry point or task card.** `doc.partition` is registered (`.off_tile()`, 255-command registry) but lacks a Ribbon `Boolean ▾` menu item, task card (`bodies`, `keep`, `split_cells`), and live preview.
3. **`observe.kinematic_sweep` has no interactive viewport scrubber.** Users cannot scrub waypoints, inspect per-waypoint `min_clearance` / `has_clash`, or view dynamic 3D GPU clash highlights without mutating the document.
4. **Inspector `PROVENANCE` lacks `observe.brep_scope` TNP rebind diagnostics.** Topological naming rebind outcomes (`lineage`, `signature_fallback`, `unresolved`) are observable via `observe.brep_scope` but not surfaced as clickable diagnostic badges in the Inspector.

## What Changes

- **`cadio-model`, `cadio-design`, `cadio-app` (`session/m4.rs`)**:
  - Add `BlendContinuityMode` (`G1` default, `G2`) and optional `continuity: Option<BlendContinuityMode>` (`#[serde(default, skip_serializing_if = "Option::is_none")]`) to `FilletParams` and `FilletVariableParams`, preserving backwards compatibility with legacy `.cadio` records and JSON schemas.
  - Dispatch `continuity: "g2"` in `Session::fillet_with_params` to `cadio_kernel::blend::fillet_edges_g2` and in `Session::fillet_variable_feature` to `cadio_kernel::blend::fillet_edges_variable_with_continuity(..., BlendContinuity::G2Curvature, ...)`, refusing incompatible combinations with `chordal_width` or `overflow_mode`.
- **`cadio-app` (`shell/`)**:
  - Expose `doc.partition` in the Ribbon `Boolean ▾` menu (keeping the 255-command registry and `.off_tile()` placement, with zero Ribbon width overflow at `1280×720`) and wire a `PARTITION` task card + diff preview.
  - Upgrade `FILLET` and `FILLET_VARIABLE` task cards with G1/G2 continuity toggle, multi-edge list, radius law selector (`Linear`, `Smooth`, `Table`), and `chordal_width`.
  - Add a read-only interactive `observe.kinematic_sweep` scrubber in the Inspector with waypoint slider, `Step -`/`Step +`, `Play`/`Pause`, `min_clearance`/`has_clash` readouts, viewport placement overrides, and 3D red GPU clash highlights cleared on `Esc`/close.
  - Surface `observe.brep_scope` TNP rebind diagnostics in the Inspector with theme-tokenized status badges (`lineage`, `signature_fallback`, `unresolved`) and click-to-select navigation.

## Impact

- Affected specs: `cad-desktop-shell`, `agent-operable-surface`.
- Affected crates: `cadio-model`, `cadio-design`, `cadio-app`.
- Preserves the `255`-command registry count, `doc.partition` `.off_tile()` contract, `docs/architecture.md` layering, theme-token hygiene (`just ui-tokens`, `just ui-type`, `just ui-layering`), and deterministic replay.
