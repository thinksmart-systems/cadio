## ADDED Requirements

### Requirement: Viewport renders assemblies via shared DefinitionId GPU instancing, screen-size LOD tiers, and virtualized assembly tree state

`cadio-viewer::instancing` and `cadio-app/src/gpu/instanced.rs` SHALL share one local-space mesh per `(DefinitionId, LodTier)` across repeated occurrences with deterministic screen-size LOD bucketing and exact per-pixel `(occurrence_id, face_owner)` GPU picking. `tree_virtual.rs` SHALL virtualize assembly trees to visible viewport slices.

#### Scenario: 1,000-occurrence assembly reduces GPU vertex memory by at least 85% while preserving exact GPU picking

- **WHEN** the GPU renderer uploads a 1,000-occurrence assembly instantiating `<= 25` unique part definitions across mixed camera distances
- **THEN** total uploaded shared vertex buffer bytes are `<= 15%` of uninstanced per-occurrence vertex bytes (`>= 6.5x` memory reduction), distant small fasteners select `LodTier::Coarse` while foreground parts select `LodTier::Fine`, and GPU ID-buffer picking over sampled instanced faces returns the exact `(occurrence_id, face_owner)` matching non-instanced picking

#### Scenario: Virtualized assembly tree windows a 2,000-occurrence hierarchy in O(viewport_rows)

- **WHEN** `tree_virtual` holds a 2,000-occurrence nested assembly with a viewport height of `30` rows and scrolls across top, middle, and bottom offsets while expanding and collapsing sub-assemblies
- **THEN** `visible_window(scroll_row, 30)` returns at most `38` rows (`viewport_rows + overscan`) in deterministic pre-order, preserves exact indentation depth and selection state, and clamps out-of-range scroll offsets cleanly without panicking

#### Scenario: Deterministic 500–2,000+ occurrence mid-scale assembly benchmark suite gates build, rebuild, memory, and parity budgets

- **WHEN** `crates/cadio-app/tests/benchmarks/mid_scale_assembly.rs` runs its 500-occurrence CI tier and 2,000-occurrence scale tier benchmarks
- **THEN** both tiers pass deterministically, verifying incremental parameter rebuild evaluation reduction (`>= 3.0x` fewer definitions built), shared instanced GPU vertex memory ratio (`<= 0.15`), virtualized tree window size bound, and bit-identical BOM, world AABB, and clash parity against full replay

### Requirement: Desktop shell and typed command surface expose and render constrained 3D sketches with full agent parity

The desktop shell, `gpu/sketch3d_overlay.rs`, and command registry (`doc.create_sketch_3d`, `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`, `observe.sketch_3d`) SHALL expose identical closed-schema 3D Sketch operations across UI, CLI, socket agent, and MCP using theme-token overlays with read-only observation.

#### Scenario: 3D Sketch commands register in command_contract_matrix and render in the 3D viewport

- **WHEN** a session creates and constrains a `Sketch3D` containing `Line3D`, `Arc3D`, and `Spline3D` entities via the command registry
- **THEN** all six commands (`doc.create_sketch_3d`, `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`, `observe.sketch_3d`) pass 1-to-1 `command_contract_matrix` schema/dispatch verification, the 3D viewport overlay uploads finite wireframe vertices for every solved 3D curve using theme-token colors (`just ui-tokens`), and `observe.sketch_3d` leaves `session.revision()` unchanged
