## ADDED Requirements

### Requirement: Shared M4 modeling and construction datum command vocabulary in cadio-model

`cadio_model::commands` SHALL define `#[serde(deny_unknown_fields)]` schemas and deterministic validation for `DATUM_PLANE`, `DATUM_AXIS`, `CHAMFER`, `FILLET_VARIABLE`, `DRAFT`, `SWEEP`, and `LOFT`, plus backward-compatible `FILLET` (`edges`, `seed_edge`, `tangent_chain`), while keeping Model dependency-free (`docs/architecture.md`).

#### Scenario: Validate closed-schema M4 commands and preserve legacy Schema 2 documents

- **WHEN** `cadio_model::commands::validate_record` validates `doc.create_datum_plane`, `doc.create_datum_axis`, `doc.chamfer`, `doc.fillet`, `doc.fillet_variable`, `doc.draft`, `doc.sweep`, or `doc.loft` records, and `Document::to_text` / `Document::parse` round-trips documents with or without M4 records
- **THEN** unknown fields, zero-length normals/axes, non-positive blend/loft parameters, or out-of-range draft angles refuse cleanly in `cadio-model`, documents without M4 records keep byte-identical Schema 2 `to_text()` and `digest()`, and `cadio-model` retains zero workspace dependencies

### Requirement: General B-Rep M4 kernel wiring and general_fuse boolean fallback across crates

`cadio-app` and `cadio-design` SHALL route `doc.chamfer`, upgraded `doc.fillet`, `doc.fillet_variable`, `observe.tangent_chain`, `doc.draft`, `doc.sweep`, and `doc.loft` to `cadio-kernel` (`blend`, `fillet_variable`, `draft`, `loft`) and SHALL fall back to `cadio_kernel::fuse::general_fuse` when the analytic boolean returns `KernelError::Unsupported`.

#### Scenario: Execute M4 kernel operations and fall back to general_fuse on Unsupported analytic booleans

- **WHEN** `cadio-app` or `cadio-design` evaluates `chamfer_edges`, `fillet_edges` (with vertical fallback to `fillet_vertical_edges`), `fillet_edge_variable`, `propagate_tangent_chain`, `draft_faces`, `sweep_along_curve`, `loft_sections`, or a boolean pair where `combine_bodies` returns `KernelError::Unsupported`
- **THEN** geometric computation executes strictly inside `cadio-kernel` without duplicating kernel logic in `cadio-app` or `cadio-design`, `doc.boolean` and `Part::{union, subtract, intersect}` retry via `cadio_kernel::fuse::general_fuse` before refusing, and refusals propagate honestly without silent approximation
