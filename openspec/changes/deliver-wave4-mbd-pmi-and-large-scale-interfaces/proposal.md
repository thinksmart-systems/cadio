# Proposal: Wave 4C–4D — Semantic ISO/ASME/GB MBD/PMI, 2D Drawing Import, Out-of-Core 10k+ Assembly Streaming, Multi-Axis CAM, and Conceptual Modal CAE

## Why

Cadio's verified baseline (`origin/main`, `e3da5b2`) delivers associative 2D drawing generation (orthographic, section, detail, auxiliary, break views, BOM callout balloons, AWS/ISO weld symbols), mid-scale 500–2,000+ occurrence instanced assemblies (`#414`), single-part early-warning static FEA (`observe.stress_estimate`, `#397`), and basic four-characteristic STEP PMI serialization (`step/pmi.rs`). Closing the remaining Stage 3 industrial exchange, large-scale visualization, and downstream manufacturing/simulation interfaces exposes two orthogonal gaps:

1. **Semantic MBD/PMI, Full GD&T Validation & Existing 2D Drawing Import (Track 4C)**: Today `cadio-exchange/src/dxf/gdt.rs` renders graphical 2D overlays and `cadio-exchange/src/step/pmi.rs` serializes four basic STEP tolerance entities (`FLATNESS`, `PERPENDICULARITY`, `POSITION`, `PARALLELISM`), but Cadio lacks a first-class neutral semantic MBD/PMI model attached to persistent B-Rep anchors across ISO 1101 / ASME Y14.5 / GB/T 1182 (`DatumFeature`, all 8 core `FeatureControlFrame` characteristics including `Concentricity`, `Cylindricity`, `Runout`, and `ProfileOfSurface`, plus `MMC`/`LMC` material-condition modifiers and multi-datum frames), live geometric semantic validation against B-Rep faces/axes, 2D drawing sheet projection (SVG/PDF/DXF), full STEP AP242 semantic PMI round-trip, and an importer (`cadio-exchange::drawing_import`) to load existing DXF R12/R2010 and SVG 2D engineering drawings into a Cadio `DrawingSheet` with explicit unmapped-entity provenance diagnostics.
2. **10k+ Out-of-Core Streaming Assemblies & Open CAM / Modal CAE Interfaces (Track 4D)**:
   - **10k+ Assembly Scale**: Wave 3A (`#414`) verified 500–2,000+ occurrence assemblies with in-memory `DefinitionMeshBank` sharing, but scaling to **10,000+ occurrences** requires pure-safe-Rust out-of-core content-addressed disk caching with a bounded LRU resident memory budget (zero `unsafe` / zero `mmap`) and hierarchical spatial BVH frustum plus screen-size LOD culling verified against exact BOM and world-bounds parity.
   - **Open Multi-Axis CAM Interface**: Cadio has CNC DFM linting (`observe.lint`) but no neutral `CamOperation` toolpath pipeline (`Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis`, `Indexed5Axis`), exact B-Rep gouge/scallop verification, or deterministic ISO 6983 RS-274 G-code writer.
   - **Conceptual Modal CAE**: `cadio-kernel::fea` currently solves linear-elastic static stress only (`observe.stress_estimate`), leaving natural-frequency and mode-shape conceptual screening (`K * phi = omega^2 * M * phi`, `observe.modal_estimate`, `docs/product/roadmap.md#agent-assisted-conceptual-cae`) open.

## What Changes

This change delivers two parallelizable, strictly non-overlapping Wave 4 tracks across `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-viewer`, `cadio-design`, and `cadio-app`:

- **Track 4C — Semantic ISO/ASME/GB MBD/PMI, GD&T & 2D Drawing Import (`cadio-model` + `cadio-kernel` + `cadio-exchange` + `cadio-design` + `cadio-app`)**:
  - Add a first-class neutral semantic MBD/PMI model (`cadio-model::pmi`) attaching `DatumFeature`s and `FeatureControlFrame`s (`Flatness`, `Parallelism`, `Perpendicularity`, `Concentricity`, `Position`, `Cylindricity`, `Runout`, `ProfileOfSurface`, `RFS`/`MMC`/`LMC` modifiers, ordered datum reference frames, ISO 1101 / ASME Y14.5 / GB/T 1182 standard tags) to persistent B-Rep anchors.
  - Implement live geometric semantic validation (`cadio-kernel::pmi`) checking syntactic/standard rules (form tolerances disallowing datums, orientation/location requiring declared datums, `MMC`/`LMC` limited to features of size, geometry-type compatibility), measuring live B-Rep face/axis conformance, detecting stale anchors after upstream edits, and projecting semantic PMI symbols onto 2D drawing views across SVG, Vector PDF, and DXF.
  - Extend STEP AP242 semantic PMI round-trip (`cadio-exchange/src/step/pmi_ap242.rs`) to emit and parse `DATUM_FEATURE`, `DATUM`, `DATUM_SYSTEM`, all 8 `GEOMETRIC_TOLERANCE` subtypes, and `MMC`/`LMC` modifiers with lossless round-trip parity.
  - Implement **2D Drawing Import** (`cadio-model::drawing_import`, `cadio-exchange::drawing_import`): import existing DXF R12 (`AC1009`) / R2010 (`AC1024`) and SVG 1.1 2D drawings preserving layers, linetypes, 2D entities, dimensions, callouts, and title-block metadata into a neutral Cadio `DrawingSheet`, accompanied by a deterministic `DrawingImportReport` explicitly listing every preserved, approximated, and unmapped entity (while refusing proprietary `.dwg` by name).
  - Wire `.cadio` persistence, `cadio-design::pmi` DSL + lossless `lift_document`, and typed commands (`doc.add_datum_feature`, `doc.add_fcf`, `doc.import_drawing`, read-only `observe.pmi_validate`).

- **Track 4D — Out-of-Core 10k+ Assembly Streaming / Hierarchical LOD & Open Multi-Axis CAM / Conceptual Modal CAE (`cadio-viewer` + `cadio-model` + `cadio-kernel` + `cadio-exchange` + `cadio-design` + `cadio-app`)**:
  - **10k+ Out-of-Core Assembly Streaming & Hierarchical Spatial LOD (`cadio-viewer::streaming`, `cadio-app/src/session/streaming_cache.rs`, `cadio-app/src/gpu/streaming_lod.rs`)**: Implement pure-safe-Rust (zero `unsafe`, zero `mmap`, preserving `cadio-viewer`'s zero-dependency baseline) content-addressed on-disk definition mesh caching with deterministic LRU resident-RAM budgeting, hierarchical BVH 6-plane frustum and screen-size LOD culling, and a deterministic **10,000-occurrence assembly benchmark** (`crates/cadio-app/tests/benchmarks/large_scale_streaming.rs`) verifying resident mesh memory `<= 25%` of eager expansion and bit-identical BOM and world-bounds parity.
  - **Open Multi-Axis CAM Toolpath Interface (`cadio-model::cam`, `cadio-kernel::cam`, `cadio-exchange::gcode`, `cadio-design::cam`)**: Define neutral `CamOperation` (`Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis`, `Indexed5Axis`), compute exact B-Rep gouge-checked toolpaths with closed-form ball-end scallop height bounds, and emit deterministic ISO 6983 RS-274 G-code (`doc.generate_toolpath`, `doc.export_gcode`, read-only `observe.cam_verify`).
  - **Conceptual Modal CAE (`cadio-kernel::fea::modal`)**: Implement a pure-Rust generalized symmetric eigenvalue solver (`K * phi = omega^2 * M * phi`, zero external BLAS, `wasm32`-clean) over the existing tetrahedral FEM infrastructure returning natural frequencies (Hz) and mass-normalized mode shapes — verified against the closed-form Euler-Bernoulli cantilever beam 1st bending mode (`<= 3%` relative error) with mandatory `early_warning_only: true` disclaimer via read-only `observe.modal_estimate`.

### Long-Term Target vs. This Deliverable

- **Long-term target**: Full PMI tolerance-stackup Monte Carlo synthesis, bidirectional native third-party 2D drawing CAD round-tripping, 100,000+ occurrence distributed scene paging, simultaneous 5-axis continuous flank/swarf milling with full machine-kinematics post-processors, and nonlinear/contact/thermal/CFD multiphysics simulation.
- **This change's deliverable**: Independently authored, deterministic pure-Rust closures for (1) persistent-anchor semantic MBD/PMI across 8 GD&T characteristics with live B-Rep validation, SVG/PDF/DXF sheet projection, and STEP AP242 round-trip; (2) DXF R12/R2010 and SVG 1.1 2D drawing import into `DrawingSheet` with explicit unmapped-entity provenance diagnostics; (3) pure-safe-Rust zero-`mmap` 10k+ out-of-core assembly streaming, BVH frustum/LOD culling, and exact BOM/bounds parity; (4) neutral 2.5D/3-axis/indexed 3+2 CAM toolpaths with exact B-Rep gouge checks, closed-form scallop bounds, and RS-274 G-code output; and (5) pure-Rust single-part conceptual modal CAE verified against Euler-Bernoulli beam theory with mandatory `early_warning_only: true`. Proprietary `.dwg` parsing, continuous simultaneous 5-axis collision kinematics, nonlinear/multi-part FEA, and safety-critical structural certification remain explicitly out of scope and refused by name.

## Capabilities

### New Capabilities

None — this change extends Cadio's existing core specifications with scoped Wave 4C–4D requirements.

### Modified Capabilities

- `cad-kernel`: Add requirements for live semantic MBD/PMI validation and 2D drawing projection, exact B-Rep multi-axis CAM toolpath generation with gouge checking and closed-form scallop bounds, and pure-Rust generalized symmetric eigenvalue modal CAE (`<= 3%` cantilever beam 1st bending error, `early_warning_only: true`).
- `document-program`: Add requirements for semantic PMI `.cadio` persistence + STEP AP242 round-trip + SVG/PDF/DXF sheet projection, DXF R12/R2010 and SVG 2D drawing import into `DrawingSheet` with `DrawingImportReport` provenance diagnostics, CAM toolpath & RS-274 G-code export, streaming BOM/bounds parity, and read-only `observe.pmi_validate`, `observe.cam_verify`, and `observe.modal_estimate`.
- `design-source`: Add requirements for `cadio-design::pmi` and `cadio-design::cam` Rust DSL builders, `eval_rust_dsl`, and lossless `lift_document` round-tripping.
- `cad-desktop-shell`: Add requirements for out-of-core content-addressed mesh caching with bounded LRU resident budget (`<= 25%` eager RAM), BVH frustum/screen-size LOD culling, deterministic 10,000-occurrence streaming benchmark, and 1-to-1 `command_contract_matrix` parity for all Wave 4C–4D commands.
- `cadio-architecture`: Add Wave 4C–4D crate-layering (preserving `cadio-viewer`'s zero-dependency baseline and GPU confinement to `cadio-app`), zero `unsafe` / zero `mmap`, zero external BLAS, K0 determinism (`BTreeMap`/`BTreeSet`), `wasm32` core compatibility (`just wasm-check`), `<= 1,500`-line source-size ratchet, hot-file protection, and 6-suite `cadio-app` test-layout invariants.

## Impact

- **Affected specs**:
  - `openspec/specs/cad-kernel/spec.md`
  - `openspec/specs/document-program/spec.md`
  - `openspec/specs/design-source/spec.md`
  - `openspec/specs/cad-desktop-shell/spec.md`
  - `openspec/specs/cadio-architecture/spec.md`
- **Affected crates & non-overlapping track ownership**:
  - **Track 4C**: `crates/cadio-model/src/{pmi.rs,drawing_import.rs,commands/pmi_import.rs}`, `crates/cadio-kernel/src/pmi/{mod.rs,validate.rs,project.rs}`, `crates/cadio-exchange/src/step/pmi_ap242.rs`, `crates/cadio-exchange/src/drawing_import/{mod.rs,dxf_sheet.rs,svg_sheet.rs}`, `crates/cadio-exchange/src/{dxf/pmi_render.rs,svg/pmi_render.rs,pdf/pmi_render.rs}`, `crates/cadio-design/src/{pmi.rs,eval/pmi_methods.rs,lift/pmi.rs}`, `crates/cadio-app/src/session/{pmi_import.rs,builtin/pmi_import.rs}`.
  - **Track 4D**: `crates/cadio-viewer/src/streaming/{mod.rs,bvh.rs,cache.rs,codec.rs}`, `crates/cadio-app/src/session/streaming_cache.rs`, `crates/cadio-app/src/gpu/streaming_lod.rs`, `crates/cadio-model/src/{cam.rs,commands/cam_modal.rs}`, `crates/cadio-kernel/src/cam/{mod.rs,ops25d.rs,ball_end.rs,indexed5.rs,gouge.rs}`, `crates/cadio-exchange/src/gcode/{mod.rs,rs274.rs}`, `crates/cadio-kernel/src/fea/modal/{mod.rs,mass.rs,eigensolver.rs}`, `crates/cadio-design/src/{cam.rs,eval/cam_methods.rs,lift/cam.rs}`, `crates/cadio-app/src/session/{cam_modal.rs,builtin/cam_modal.rs}`.
- **Dependencies & provenance**: Zero new third-party dependencies (`cadio-viewer` retains zero dependencies per `scripts/rust-dependency-baseline.txt`); zero `unsafe` and zero `mmap`; zero external BLAS/LAPACK or proprietary CAM/CAD libraries; deterministic `BTreeMap`/`BTreeSet` collections only; all Rust files `<= 1,500` lines; `just wasm-check` preserved for core crates; 100% independent authorship under `docs/provenance.md`.
