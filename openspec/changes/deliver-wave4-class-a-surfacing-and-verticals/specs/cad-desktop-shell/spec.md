## ADDED Requirements

### Requirement: Command registry and inspection surface expose Wave 4A surfacing and Wave 4B vertical workbench operations with full agent parity

The desktop shell and command registry SHALL register every Track 4A surfacing command (`doc.fair_*`, `doc.match_surface`, `doc.subd_to_nurbs`, `doc.nurbs_to_subd`, `observe.surface_continuity`) and Track 4B vertical workbench command (`doc.mold_*`, `observe.draft_analysis`, `doc.create_*`, `doc.add_routing_fitting`, `observe.routing_bom`) with 1-to-1 `command_contract_matrix` parity across UI, CLI, local IPC agent, and MCP.

#### Scenario: All Wave 4A and 4B commands pass command_contract_matrix schema and read-only dispatch checks

- **WHEN** `crates/cadio-app/tests/agent/command_contract_matrix` executes against the live command registry after Tracks 4A and 4B land
- **THEN** every new Track 4A and Track 4B command is discovered once with valid JSON Schema, mutating commands record undoable document entries, and read-only observations (`observe.surface_continuity`, `observe.draft_analysis`, `observe.routing_bom`) leave `session.revision()` unchanged

#### Scenario: Curvature Comb and draft-angle diagnostics remain display-only and adhere to theme tokens

- **WHEN** a session inspects faired surfaces with `view.curvature_comb` or evaluates `observe.draft_analysis` for viewport presentation
- **THEN** all display overlays use theme-token colors (`just ui-tokens` green), never mutate persisted B-Rep geometry or document revision, and fail cleanly on invalid body or face references
