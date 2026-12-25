## ADDED Requirements

### Requirement: Out-of-core streaming mesh cache and hierarchical spatial BVH LOD scale assemblies to 10,000+ occurrences within bounded resident RAM and exact BOM/bounds parity

`cadio-viewer::streaming` and `cadio-app/src/session/streaming_cache.rs` SHALL cache `(DefinitionId, LodTier)` meshes on disk by content digest in pure safe Rust (zero `unsafe`, zero `mmap`) under a `BTreeMap` LRU resident budget, cull invisible subtrees via a 6-plane frustum `StreamingBvh`, and gate a 10,000-occurrence benchmark at `<= 25%` eager RAM with bit-identical BOM and world-bounds parity.

#### Scenario: 10,000-occurrence streaming benchmark stays at or below 25% of eager RAM with zero false-negative culling and exact BOM/bounds parity

- **WHEN** `crates/cadio-app/tests/benchmarks/large_scale_streaming.rs` evaluates a deterministic 10,000-occurrence hierarchical assembly (`>= 40` unique definitions) across multiple camera viewpoints under an LRU resident byte budget
- **THEN** peak resident definition mesh RAM is `<= 25%` of uninstanced eager expansion memory, BVH frustum culling drops out-of-frustum subtrees with zero false negatives against a brute-force AABB-frustum oracle, evicted meshes reload cleanly from disk on camera pan, and `observe.bom` (`10,000` occurrences, per-definition counts/volumes/areas) plus global world AABB match eager evaluation bit-for-bit

#### Scenario: Corrupt or truncated on-disk cache entries are detected via checksum and regenerated safely

- **WHEN** a cached definition mesh file on disk is truncated or has flipped payload bytes prior to reload
- **THEN** `DiskMeshCache` detects the checksum/format mismatch without panicking, invalidates the corrupt file, regenerates the exact mesh from its definition, and reproduces bit-identical geometry

### Requirement: Command registry exposes all Wave 4C–4D PMI, 2D drawing import, CAM, and modal CAE commands with full agent parity

The desktop shell and command registry SHALL register `doc.add_datum_feature`, `doc.add_fcf`, `doc.import_drawing`, `observe.pmi_validate`, `doc.generate_toolpath`, `doc.export_gcode`, `observe.cam_verify`, and `observe.modal_estimate` with 1-to-1 `command_contract_matrix` schema/dispatch parity across UI, CLI, local IPC agent, and MCP, keeping all read-only observations free of document-revision mutation.

#### Scenario: All Wave 4C–4D commands pass command_contract_matrix schema and read-only dispatch checks

- **WHEN** `crates/cadio-app/tests/agent/command_contract_matrix` executes after Tracks 4C and 4D land
- **THEN** every new Track 4C and Track 4D command registers once with a valid closed JSON Schema, read-only verbs (`observe.pmi_validate`, `observe.cam_verify`, `observe.modal_estimate`) leave `session.revision()` unchanged, and `observe.modal_estimate` unconditionally emits `early_warning_only: true` and `EARLY_WARNING_DISCLAIMER`
