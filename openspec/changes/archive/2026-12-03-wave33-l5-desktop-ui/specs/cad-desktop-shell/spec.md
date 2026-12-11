# cad-desktop-shell Delta Specification (Wave 33 L5 Desktop UI)

## ADDED Requirements

### Requirement: Cellular partition Ribbon action and parameter task card

The desktop shell SHALL expose `doc.partition` from the Ribbon `Boolean ▾` menu without adding Ribbon overflow at `1280×720` or altering the `.off_tile()` registry contract (`255` commands), and SHALL open a `PARTITION` task card in the property panel with multi-body selection (`bodies`), keep-mode selection (`keep`), `split_cells` toggle, and live before/after diff preview.

#### Scenario: Launch and commit cellular partition from the Boolean menu

- **WHEN** a user opens the `Boolean ▾` menu on the `Model` Ribbon and activates `doc.partition`
- **THEN** the `Model` Ribbon preserves its 5 sections without horizontal overflow at `1280×720`
- **AND** the property panel opens the `PARTITION` task card seeded from selected bodies, allowing `keep` and `split_cells` edits and committing once via `ui.task_commit`

### Requirement: L5 fillet and variable-fillet task cards with G1/G2 continuity

The `FILLET` and `FILLET_VARIABLE` task cards SHALL provide a `G1` / `G2` continuity toggle (`continuity: "g1" | "g2"`), and `FILLET_VARIABLE` SHALL support multi-edge selection (`edges`/`edge_ids`), radius law selection (`Linear`, `Smooth`, `Table`), and `chordal_width` input.

#### Scenario: Toggle G2 continuity and variable-fillet law in the task card

- **WHEN** a user edits a `FILLET` or `FILLET_VARIABLE` task card and toggles continuity to `G2`
- **THEN** `ui.task_param` updates `continuity` to `"g2"`, commits a curvature-continuous blend on `ui.task_commit`, and keeps the task card open with the refusal reason if the kernel or validation rejects an incompatible combination

### Requirement: Interactive read-only kinematic sweep scrubber and GPU clash highlights

The Inspector SHALL provide an interactive kinematic sweep scrubber backed by read-only `observe.kinematic_sweep`, allowing waypoint scrubbing, stepping, playback, `min_clearance` / `has_clash` inspection, temporary viewport placement overrides, and 3D red GPU clash highlights without mutating the document, clearing all overrides on `Esc` or close.

#### Scenario: Scrub kinematic sweep waypoints and highlight clashes without mutating the document

- **WHEN** a user runs a kinematic sweep and scrubs to a colliding waypoint
- **THEN** the viewport displays the waypoint placements and highlights `colliding_pairs` in 3D red GPU interference highlight while document revision and undo depth remain unchanged
- **AND** pressing `Esc` (`ui.escape`) or closing the scrubber restores nominal placements and clears clash highlights

### Requirement: Inspector TNP rebind diagnostic badges

The Inspector `PROVENANCE` section SHALL display `observe.brep_scope` topological naming rebind records (`lineage`, `signature_fallback`, `unresolved`) with theme-tokenized status badges and click-to-select navigation to `consumer_feature`.

#### Scenario: Inspect and navigate to a rebind consumer feature

- **WHEN** `observe.brep_scope` reports one or more TNP rebinds for the document or selected feature
- **THEN** the Inspector renders compact rebind badges colored via theme tokens (`lineage`, `signature_fallback`, `unresolved`) at both `1280×720` and `3840×2160` in dark and light themes
- **AND** clicking a rebind row selects `consumer_feature` and highlights it in the viewport
