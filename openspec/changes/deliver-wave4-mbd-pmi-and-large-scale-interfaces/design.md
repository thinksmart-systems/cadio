# Design: Wave 4C–4D — Semantic ISO/ASME/GB MBD/PMI, 2D Drawing Import, Out-of-Core 10k+ Assembly Streaming, Multi-Axis CAM, and Conceptual Modal CAE

## Context

See `proposal.md` for motivation and scope. Wave 4C–4D builds directly on `origin/main` (`e3da5b2`) while strictly honoring every `docs/architecture.md` and governance invariant:
- Crate DAG (`scripts/rust-dependency-baseline.txt`):
  - `cadio-model` has zero workspace dependencies.
  - `cadio-kernel` depends only on `cadio-model`.
  - `cadio-exchange` depends on `cadio-kernel` and `cadio-model` (never `cadio-viewer`).
  - `cadio-viewer` has **zero workspace and zero third-party dependencies** (`crates/cadio-viewer/Cargo.toml` is pure `std` Rust) — Track 4D `cadio-viewer::streaming` MUST preserve this zero-dependency baseline so `just arch-check` and `just deny` stay green!
  - `cadio-design` composes `cadio-exchange`, `cadio-kernel`, and `cadio-model`.
  - `cadio-app` composes all five core crates and confines all windowing/GPU dependencies (`just ui-layering`).
- K0 determinism: `BTreeMap`/`BTreeSet` only in crate `src/` (`just deterministic-collections`), sequential IDs, bit-identical repeat evaluation.
- Pure safe Rust (`unsafe_code = "deny"`, zero `mmap`, `clippy::unwrap_used = "deny"`, `clippy::expect_used = "deny"`), core `wasm32-unknown-unknown --no-default-features` compatibility (`just wasm-check` on `cadio-model`, `cadio-kernel`, `cadio-design`), and the `<= 1,500`-line source-size ratchet (`just source-size`).
- Consolidated `cadio-app` integration suites (`just test-layout`: strictly `agent`, `benchmarks`, `dsl`, `gpu_display`, `modeling`, `ui_ux`).

### Observed Baseline Seams & Source-Size Hotspots (`e3da5b2`)

Every file at `>= 1,350` lines on `origin/main` (`e3da5b2`) is a protected hotspot and MUST NOT exceed `1,500` lines:

| File | Current Lines (`e3da5b2`) | Relevance / Guardrail |
| --- | ---: | --- |
| `crates/cadio-app/tests/modeling/step_transfer.rs` | 1,500 | AT CAP (0 lines headroom): place new STEP AP242 PMI tests in `crates/cadio-exchange/tests/step_ap242_pmi.rs` and `crates/cadio-app/tests/modeling/mbd_pmi.rs` |
| `crates/cadio-app/src/session/mod.rs` | 1,499 | CRITICAL HOT (1 line headroom): do NOT add logic here; place Track 4C/4D handlers in dedicated `session/{pmi_import.rs,streaming_cache.rs,cam_modal.rs}` wired via `session/builtin.rs` (270 lines) or extract a small module list first |
| `crates/cadio-model/tests/commands.rs` | 1,498 | CRITICAL HOT: add new model tests in `crates/cadio-model/tests/{wave4_pmi.rs,wave4_cam.rs}` |
| `crates/cadio-app/src/session/rebuild_cache.rs` | 1,496 | CRITICAL HOT: do NOT bloat `rebuild_cache.rs`; place out-of-core mesh streaming cache in `crates/cadio-app/src/session/streaming_cache.rs` |
| `crates/cadio-design/src/part/builders.rs` | 1,493 | CRITICAL HOT: place PMI and CAM DSL builders in `cadio-design/src/{pmi.rs,cam.rs}` |
| `crates/cadio-app/src/mcp_facade.rs` | 1,487 | HOT: auto-surface commands via `session/builtin.rs` registry |
| `crates/cadio-model/src/document.rs` | 1,478 | HOT: keep additive schema hooks `<= 8` lines; put payloads in `cadio-model/src/{pmi.rs,drawing_import.rs,cam.rs}` |
| `crates/cadio-exchange/src/step/assembly.rs` | 1,451 | HOT: do NOT append AP242 PMI code here; put extended semantic AP242 PMI codec in `crates/cadio-exchange/src/step/pmi_ap242.rs` |
| `crates/cadio-design/src/eval.rs` | 1,449 | HOT: place DSL eval dispatch in `eval/{pmi_methods.rs,cam_methods.rs}` |
| `crates/cadio-app/src/session/display.rs` | 1,437 | HOT: integrate streaming cache via `session/streaming_cache.rs` and `session/display_instancing.rs` (164 lines) |
| `crates/cadio-exchange/src/step/part21_shells.rs` | 1,424 | HOT: keep untouched by Track 4C (owned by Wave 3D) |
| `crates/cadio-app/src/session/builtin/observe.rs` | 1,406 | HOT: place `observe.pmi_validate`, `observe.cam_verify`, and `observe.modal_estimate` in track-owned `builtin/{pmi_import.rs,cam_modal.rs}` (or `builtin/observe_fea.rs`, 312 lines) |
| `crates/cadio-kernel/src/surface_eval.rs` | 1,402 | HOT: reuse `SurfaceEval` read-only from `pmi/` and `cam/` |
| `crates/cadio-app/src/gpu/render.rs` | 1,359 | HOT: place streaming LOD draw dispatch in `gpu/streaming_lod.rs` (alongside `gpu/instanced.rs`, 825 lines) |
| `crates/cadio-viewer/src/instancing.rs` | 1,030 | Direct Track 4D reuse (`DefinitionId`, `LodTier`, `DefinitionMeshBank`, `InstanceRecord`); place BVH + disk streaming in `cadio-viewer/src/streaming/` |
| `crates/cadio-model/src/drawing.rs` | 994 | Direct Track 4C reuse (`DrawingSheet`, `LinetypeSemantic`); keep additive hooks minimal and place imported-drawing extensions in `cadio-model/src/drawing_import.rs` |
| `crates/cadio-exchange/src/step/pmi.rs` | 653 | Existing 4-characteristic STEP PMI emitter; delegate/extend cleanly via `step/pmi_ap242.rs` |
| `crates/cadio-kernel/src/fea/{mod.rs,assemble.rs,mesh.rs,types.rs}` | 162 / 521 / 1,020 / 282 | Direct Track 4D modal reuse (`build_tet_mesh`, `assemble_system` stiffness matrix, `EARLY_WARNING_DISCLAIMER`); place modal solver in `cadio-kernel/src/fea/modal/` |
| `crates/cadio-app/src/session/builtin/observe_fea.rs` | 312 | Sibling static FEA observation command; reuse schema/disclaimer style for `observe.modal_estimate` |

## Parallel Non-Overlapping Module Ownership

Tracks 4C and 4D (plus sibling Change 1 Tracks 4A and 4B, and active Wave 3D/3E) own strictly disjoint directories and primary files so all four Wave 4 tracks can execute concurrently without primary-file collisions:

| Track | Owned New / Primary Modules (Exclusive Ownership) | Minimal Shared Wiring Hooks (Additive, `<= 10` lines each; respect 1,500-line cap) | Consolidated Test / Benchmark Targets |
| --- | --- | --- | --- |
| **4C: Semantic MBD/PMI, GD&T & 2D Drawing Import** | `crates/cadio-model/src/{pmi.rs,drawing_import.rs,commands/pmi_import.rs}`, `crates/cadio-kernel/src/pmi/{mod.rs,validate.rs,project.rs}`, `crates/cadio-exchange/src/step/pmi_ap242.rs`, `crates/cadio-exchange/src/drawing_import/{mod.rs,dxf_sheet.rs,svg_sheet.rs}`, `crates/cadio-exchange/src/{dxf/pmi_render.rs,svg/pmi_render.rs,pdf/pmi_render.rs}`, `crates/cadio-design/src/{pmi.rs,eval/pmi_methods.rs,lift/pmi.rs}`, `crates/cadio-app/src/session/{pmi_import.rs,builtin/pmi_import.rs}` | `cadio-model/src/{lib.rs,commands.rs,drawing.rs}`, `cadio-kernel/src/lib.rs`, `cadio-exchange/src/{lib.rs,step/mod.rs,step/pmi.rs,dxf.rs,svg.rs,pdf.rs}`, `cadio-design/src/{lib.rs,eval/calls.rs,lift.rs}`, `cadio-app/src/session/builtin.rs` | `crates/cadio-model/tests/wave4_pmi.rs`, `crates/cadio-kernel/tests/pmi_validation.rs`, `crates/cadio-exchange/tests/{step_ap242_pmi.rs,drawing_import_2d.rs}`, `crates/cadio-design/tests/pmi_dsl.rs`, `crates/cadio-app/tests/modeling/{mbd_pmi.rs,drawing_import.rs}` |
| **4D: 10k+ Streaming/LOD, Multi-Axis CAM & Modal CAE** | `crates/cadio-viewer/src/streaming/{mod.rs,bvh.rs,cache.rs,codec.rs}`, `crates/cadio-app/src/session/streaming_cache.rs`, `crates/cadio-app/src/gpu/streaming_lod.rs`, `crates/cadio-model/src/{cam.rs,commands/cam_modal.rs}`, `crates/cadio-kernel/src/cam/{mod.rs,ops25d.rs,ball_end.rs,indexed5.rs,gouge.rs}`, `crates/cadio-exchange/src/gcode/{mod.rs,rs274.rs}`, `crates/cadio-kernel/src/fea/modal/{mod.rs,mass.rs,eigensolver.rs}`, `crates/cadio-design/src/{cam.rs,eval/cam_methods.rs,lift/cam.rs}`, `crates/cadio-app/src/session/{cam_modal.rs,builtin/cam_modal.rs}` | `cadio-viewer/src/lib.rs`, `cadio-model/src/{lib.rs,commands.rs}`, `cadio-kernel/src/{lib.rs,fea/mod.rs}`, `crates/cadio-exchange/src/lib.rs`, `crates/cadio-design/src/{lib.rs,eval/calls.rs,lift.rs}`, `crates/cadio-app/src/session/{builtin.rs,display_instancing.rs}`, `crates/cadio-app/src/gpu/mod.rs` | `crates/cadio-viewer/tests/streaming_lod.rs`, `crates/cadio-model/tests/wave4_cam.rs`, `crates/cadio-kernel/tests/{cam_toolpaths.rs,fea_modal.rs}`, `crates/cadio-exchange/tests/gcode_rs274.rs`, `crates/cadio-design/tests/cam_dsl.rs`, `crates/cadio-app/tests/benchmarks/large_scale_streaming.rs`, `crates/cadio-app/tests/modeling/{cam_gcode.rs,modal_cae.rs}` |

Cross-change isolation note: Sibling Change 1 Tracks **4A** (`fairing/*`, `subd/*`, `surfacing`) and **4B** (`mold/*`, `routing/*`, `verticals`) share zero primary files with Tracks 4C or 4D. Active Wave 3D (`step/{basis_curves.rs,units.rs}`, `heal/pcurve_repair.rs`, `blend/imported_fillet.rs`) and Wave 3E (Windows host/packaging) likewise share zero primary files with Tracks 4C or 4D.

## Goals / Non-Goals

**Goals:**
- Deliver first-class neutral semantic MBD/PMI (`DatumFeature`, all 8 `FeatureControlFrame` characteristics, `MMC`/`LMC` modifiers, datum frames, ISO 1101 / ASME Y14.5 / GB/T 1182) attached to persistent B-Rep anchors, with live B-Rep geometric validation, 2D SVG/PDF/DXF sheet projection, and lossless STEP AP242 round-trip.
- Deliver pure-Rust 2D Drawing Import (`cadio-exchange::drawing_import`) loading DXF R12/R2010 and SVG 1.1 engineering drawings into `DrawingSheet` with preserved layers, linetypes, dimensions, callouts, title-block metadata, and explicit `DrawingImportReport` unmapped-entity provenance diagnostics.
- Deliver pure-safe-Rust (zero `unsafe`, zero `mmap`) 10k+ out-of-core assembly streaming (`cadio-viewer::streaming`, `cadio-app/src/session/streaming_cache.rs`) with content-addressed disk cache, bounded LRU resident budget (`<= 25%` eager RAM), BVH frustum/LOD culling, and deterministic 10,000-occurrence benchmark verifying exact BOM and bounds parity.
- Deliver neutral Multi-Axis CAM toolpaths (`Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis`, `Indexed5Axis`) with exact B-Rep gouge checks, closed-form scallop height bounds, and deterministic ISO 6983 RS-274 G-code export.
- Deliver pure-Rust conceptual modal CAE (`cadio-kernel::fea::modal`, zero external BLAS) solving `K * phi = omega^2 * M * phi` within `<= 3%` of Euler-Bernoulli cantilever beam 1st bending theory and reporting `early_warning_only: true` via read-only `observe.modal_estimate`.

**Non-Goals:**
- Do not add `mmap` / `memmap2`, `unsafe` blocks, external BLAS/LAPACK crates, or new dependencies on `cadio-viewer`.
- Do not parse proprietary `.dwg` binary files (refuse `.dwg` upfront by name; DXF R12/R2010 and SVG 1.1 are the open 2D drawing import targets).
- Do not build continuous simultaneous 5-axis swarf/flank collision kinematics or vendor-specific post-processors beyond neutral ISO 6983 RS-274 G-code.
- Do not claim modal CAE as certified structural qualification or implement multi-body contact/nonlinear modal dynamics in Track 4D.

## Key Design Decisions

### 1. Track 4C — Semantic ISO/ASME/GB MBD/PMI, GD&T & 2D Drawing Import

- **Neutral Semantic MBD/PMI Model (`cadio-model/src/pmi.rs`)**:
  - `PmiStandard`: `Iso1101`, `AsmeY14_5`, `GbT1182` (controls default envelope/independency notes and symbol formatting while keeping exact geometric tolerance semantics uniform).
  - `PmiAnchor`: persistent reference (`body_id: String`, `anchor_id: String` / `FaceId` / semantic selector) linking every datum and tolerance to live B-Rep topology so upstream rebuilds trace through `BRepScope` / `TopologyJournal` rather than silently detaching.
  - `DatumFeature`: `{ id: String, label: char /* A..=Z */, anchor: PmiAnchor, datum_kind: DatumGeometryKind::{Plane, Axis, CenterPlane} }`.
  - `MaterialCondition`: `Rfs`, `Mmc`, `Lmc`.
  - `DatumRefEntry`: `{ label: char, modifier: MaterialCondition }`.
  - `SemanticGdtKind` (all 8 required geometric characteristics):
    1. `Flatness`
    2. `Parallelism`
    3. `Perpendicularity`
    4. `Concentricity`
    5. `Position`
    6. `Cylindricity`
    7. `Runout { total: bool }` (circular vs. total runout)
    8. `ProfileOfSurface { bilateral: bool, unequal_outer_mm: Option<f64> }`
  - `SemanticFeatureControlFrame`: `{ id: String, standard: PmiStandard, characteristic: SemanticGdtKind, diameter_zone: bool, tolerance_mm: f64, material_condition: MaterialCondition, datum_frame: Vec<DatumRefEntry>, target: PmiAnchor }`.
  - Upfront model validation refuses `tolerance_mm <= 0.0` or non-finite, invalid datum letters outside `A..=Z`, duplicate datum letters within one `datum_frame`, or `datum_frame.len() > 3`.

- **Live Geometric Semantic Validation & 2D Projection (`cadio-kernel/src/pmi/{validate.rs,project.rs}`)**:
  - **Semantic rule engine**:
    - Form tolerances (`Flatness`, `Cylindricity`): MUST refuse non-empty `datum_frame` (`PmiViolationKind::ForbiddenDatumOnFormTolerance`) and `MMC`/`LMC` modifiers on surface form (`PmiViolationKind::InvalidMaterialModifier`).
    - Orientation/Location/Runout (`Parallelism`, `Perpendicularity`, `Concentricity`, `Position`, `Runout`): MUST reference declared `DatumFeature` labels (`PmiViolationKind::UnknownDatumReference`).
    - Geometry-kind compatibility against live B-Rep `SurfaceDef`:
      - `Flatness`: target must be planar or evaluable surface; measures peak-to-valley plane fit deviation.
      - `Cylindricity`, `Concentricity`, `Runout`: target must be cylindrical/revolved (`Cylinder`, `Cone`, `Revolution`); refuses planar faces with `PmiViolationKind::IncompatibleTargetGeometry`.
      - `MMC` / `LMC`: allowed only on features of size (cylindrical bores/shafts or opposing parallel-plane pairs); refuses single planar surfaces with `PmiViolationKind::ModifierRequiresFeatureOfSize`.
      - `Parallelism` / `Perpendicularity`: verifies datum plane/axis exists and measures actual live angular deviation / projected zone deviation across target face vertices.
      - `Position`: evaluates axis/centroid deviation relative to datum frame origin/axes.
    - Stale/dangling anchors (target `FaceId` or `anchor_id` missing after upstream topology edit) report `PmiViolationKind::DanglingAnchor` cleanly without panicking.
  - **2D Drawing Projection (`pmi/project.rs` + `cadio-exchange/src/{dxf,svg,pdf}/pmi_render.rs`)**:
    - Projects resolved 3D anchor attachment points through each `DrawingView`'s orthographic projection transform into 2D sheet space, emitting deterministic non-overlapping `DatumFeature` triangle flags and compartmentalized `FeatureControlFrame` boxes (`|symbol|Ø tol Ⓜ|A|B|C|`) across SVG 1.1, Vector PDF 1.4, and DXF R12/R2010 (`LAYER_GDT`).

- **STEP AP242 Semantic PMI Round-Trip (`cadio-exchange/src/step/pmi_ap242.rs`)**:
  - Extends `step/pmi.rs` cleanly without growing `step/assembly.rs` (1,451 lines):
    - Emits ISO 10303-242 `DATUM_FEATURE`, `DATUM`, `DATUM_SYSTEM` / `DATUM_REFERENCE_COMPARTMENT` (preserving primary/secondary/tertiary precedence and datum material modifiers), `GEOMETRIC_TOLERANCE` subtypes for all 8 characteristics (`FLATNESS_TOLERANCE`, `CYLINDRICITY_TOLERANCE`, `PARALLELISM_TOLERANCE`, `PERPENDICULARITY_TOLERANCE`, `CONCENTRICITY_TOLERANCE`, `POSITION_TOLERANCE`, `CIRCULAR_RUNOUT_TOLERANCE`, `TOTAL_RUNOUT_TOLERANCE`, `SURFACE_PROFILE_TOLERANCE`), plus complex `GEOMETRIC_TOLERANCE_WITH_MODIFIERS` (`MAXIMUM_MATERIAL_REQUIREMENT`, `LEAST_MATERIAL_REQUIREMENT`, `DIAMETER` zone).
    - Parses all emitted AP242 entities back into `cadio-model::pmi` / `StepPmiData`, preserving standard tags, tolerance values (unit-converted cleanly), modifiers, datum order, and target face/product associations losslessly.

- **2D Drawing Import (`cadio-model/src/drawing_import.rs`, `cadio-exchange/src/drawing_import/`)**:
  - Supports **DXF R12 (`AC1009`) and R2010 (`AC1024`)** ASCII drawings (`dxf_sheet.rs`) and **SVG 1.1** drawings (`svg_sheet.rs`):
    - **DXF R12/R2010**: Parses `$INSUNITS` / `$ACADVER`, `TABLES` (`LAYER` name/color/linetype/flags, `LTYPE` dash patterns -> `LinetypeSemantic`), `ENTITIES` (`LINE`, `ARC`, `CIRCLE`, `LWPOLYLINE`, `POLYLINE`/`VERTEX`, `ELLIPSE`, `SPLINE`, `DIMENSION`, `TEXT`, `MTEXT`, `LEADER`, `INSERT` title-block attributes), mapping layers/linetypes, dimensions, callouts, and title-block fields (`drawing_number`, `title`, `revision`, `scale`, `author`, `material`, `sheet_size`, `unit`) into a Cadio `DrawingSheet` (`ImportedDrawingView` / sheet annotations).
    - **SVG 1.1**: Parses physical dimensions (`width`/`height`/`viewBox` -> mm), layered `<g id="..." data-layer="...">` groups, stroke dasharrays (`stroke-dasharray` -> `LinetypeSemantic`), primitives (`<line>`, `<rect>`, `<circle>`, `<ellipse>`, `<polyline>`, `<polygon>`, `<path>`), `<text>` dimensions/callouts, and `<metadata>` / title-block `<g data-titleblock>` attributes into the same `DrawingSheet` model.
    - **Explicit Provenance Diagnostics (`DrawingImportReport`)**: Every encountered entity increments `preserved_counts: BTreeMap<String, usize>`, `approximated_counts: BTreeMap<String, usize>` (e.g., cubic SVG Bézier or DXF `SPLINE` chorded for polyline view display with explicit chord tolerance), or pushes an `UnmappedDrawingEntity { entity_type, layer, location, reason }` (for `3DSOLID`, `IMAGE`, `XREF`, `OLE2FRAME`, SVG `<filter>`, `<foreignObject>`, `<script>`). Zero silent drops; `.dwg` files return `DrawingImportError::UnsupportedFormat("DWG")`.

### 2. Track 4D — Out-of-Core 10k+ Assembly Streaming, Open Multi-Axis CAM & Conceptual Modal CAE

- **Out-of-Core 10k+ Assembly Streaming & Hierarchical Spatial LOD (`cadio-viewer/src/streaming/`, `cadio-app/src/session/streaming_cache.rs`, `cadio-app/src/gpu/streaming_lod.rs`)**:
  - **Zero-dependency, zero-`unsafe`, zero-`mmap` architecture**:
    - `cadio-viewer/src/streaming/codec.rs`: Pure `std` deterministic little-endian binary mesh codec (`CADM` magic + format version + FNV-1a/CRC-64/SHA-256 pure-Rust 64-bit/256-bit integrity digest + vertex/normal/owner/edge arrays) with strict bounds checking and zero `unsafe`.
    - `cadio-viewer/src/streaming/cache.rs`: Content-addressed on-disk mesh store (`DiskMeshCache`) keyed by `(ContentDigest, LodTier)` using safe `std::fs::File` + `BufReader`/`BufWriter` + atomic temp-file write + rename. Maintains a deterministic `BTreeMap`-backed LRU resident cache enforcing `max_resident_bytes: usize`: when inserting/loading a definition mesh would exceed `max_resident_bytes`, evicts least-recently-used unpinned `(DefinitionId, LodTier)` entries (recording `eviction_count`, `disk_read_count`, `disk_write_count`, `resident_bytes`, `peak_resident_bytes`). Corrupt or truncated on-disk cache files fail checksum verification cleanly, delete/bypass the corrupt file, and regenerate from the definition deterministically.
    - `cadio-viewer/src/streaming/bvh.rs`: Deterministic top-down median/SAH `StreamingBvh` over world-space occurrence AABBs (`(OccurrenceIndex, DefinitionId, Bounds, model_mat)`). Supports:
      - Exact 6-plane camera `FrustumPlanes` extraction from `CameraState` + `Viewport`,
      - Hierarchical subtree culling (`visible_occurrences(frustum, camera, viewport, lod_policy)`): rejects subtrees completely outside any frustum plane, classifies visible leaves into `LodTier::{Coarse, Medium, Fine}` via projected pixel diameter (reusing `cadio_viewer::instancing::LodTier`), and never drops an occurrence whose world AABB intersects the frustum (zero false-negative culling!).
  - **10,000-Occurrence Deterministic Benchmark (`crates/cadio-app/tests/benchmarks/large_scale_streaming.rs`)**:
    - Generates a deterministic 10,000-occurrence hierarchical assembly (100 sub-assemblies × 100 occurrences over `>= 40` unique definitions) and runs streaming evaluation under an explicit LRU byte budget:
      - Asserts `peak_resident_bytes <= 0.25 * eager_expansion_bytes` (strict `<= 25%` resident RAM bound!),
      - Asserts frustum culling retains 100% of in-frustum occurrences (verified against brute-force AABB-frustum oracle) while culling out-of-frustum subtrees,
      - Asserts on-disk cache eviction + reload + corrupt-entry recovery produce bit-identical meshes,
      - Asserts **exact BOM and world-AABB bounds parity** (`total_occurrences == 10_000`, every definition quantity/volume/area row and global world bounds match eager evaluation bit-for-bit).

- **Open Multi-Axis CAM Toolpath Interface (`cadio-model/src/cam.rs`, `cadio-kernel/src/cam/`, `cadio-exchange/src/gcode/`)**:
  - **Neutral `CamOperation` & `ToolSpec` (`cadio-model/src/cam.rs`)**:
    - `ToolSpec`: `FlatEndMill`, `BallEndMill`, `Drill` with `diameter_mm > 0`, `flute_length_mm > 0`, `corner_radius_mm`, `spindle_rpm > 0`, `feed_mm_min > 0`, `plunge_mm_min > 0`, `tool_number >= 1`.
    - `CamOperation` (all 6 required operations):
      1. `Facing { stock_z_top, target_z, stepover_mm, axial_depth_mm }`
      2. `Pocket25D { floor_face_id, stepover_mm, axial_depth_mm, finish_allowance_mm }`
      3. `Contour25D { profile_face_or_edges, depth_mm, axial_depth_mm, climb: bool }`
      4. `DrillCycle { hole_face_ids, peck_depth_mm: Option<f64>, retract_z_mm }`
      5. `BallEnd3Axis { target_face_ids, target_scallop_mm, step_along_mm }`
      6. `Indexed5Axis { work_plane: Plane, rotary_axes: RotaryConvention::{AB, BC}, sub_operation: Box<CamOperation> }` (3+2 indexed positioning transforming the local machining frame into exact rotary `(A, B)` or `(B, C)` angles).
  - **Exact B-Rep Toolpath Generation, Gouge Check & Scallop Bounds (`cadio-kernel/src/cam/`)**:
    - Computes cutter-location (`CL`) paths directly from exact B-Rep `SurfaceEval` / face loops (not tessellation approximations).
    - **Closed-form Ball-End Scallop Bound (`ball_end.rs`)**: Computes stepover $s$ analytically from ball radius $R$, target scallop height $h_{\text{target}}$, and local cross-feed surface curvature $\kappa_{\perp}$ via exact formula $s = 2\sqrt{2 R_{\text{eff}} h_{\text{target}} - h_{\text{target}}^2}$ (with $R_{\text{eff}} = \frac{R}{1 \pm \kappa_\perp R}$ clamped safely), verifying `max_measured_scallop_mm <= target_scallop_mm`.
    - **Exact B-Rep Gouge Checker (`gouge.rs`)**: Samples cutter-contact and cutter-envelope clearance along every cutting move against all protected target solid faces; verifies `max_gouge_mm <= gouge_tolerance_mm` (`<= 0.005 mm` default) and refuses with `CamError::GougeDetected { move_index, face_id, penetration_mm }` or `CamError::InaccessibleFeature` whenever a cutter is oversized for a pocket/slot or violates protected walls.
  - **Deterministic ISO 6983 RS-274 G-Code Writer (`cadio-exchange/src/gcode/rs274.rs`)**:
    - Emits pure-ASCII RS-274 G-code (`%`, program number `O0001`, unit `G21`/`G20`, `G90 G17 G40 G49 G80`, tool change `T<n> M06`, spindle `S<rpm> M03`, safe retract `G00 Z...`, `G01`/`G02`/`G03` with `F<feed>`, `G81`/`G83` + `G80` for `DrillCycle`, indexed rotary `G00 A... B...` / `G68.2` work-plane tilt for `Indexed5Axis`, `M05`, `M30`, `%`).
    - Byte-identical deterministic formatting (`BTreeMap`-ordered setups, fixed decimal precision, no `-0.000` sign flicker), refusing invalid feeds/spindle speeds or non-finite moves upfront.

- **Conceptual Modal CAE (`cadio-kernel/src/fea/modal/`)**:
  - **Consistent/Lumped Tetrahedral Mass Matrix (`fea/modal/mass.rs`)**:
    - Reuses `cadio_kernel::fea::mesh::build_tet_mesh` and `cadio_kernel::fea::assemble` stiffness matrix $K$ (eliminating fixed boundary face DOFs identically to static FEA).
    - Extends material input via `ModalMaterial { youngs_modulus_mpa, poisson_ratio, density_kg_m3 }` (keeping `FeaMaterial` unchanged for static callers; converts $\rho$ cleanly into consistent `(mm, N, tonne, s)` FEA units: `1 tonne/mm^3 = 1e12 kg/m^3`, so $\omega$ comes out in exact `rad/s` and $f = \omega / (2\pi)$ in exact `Hz`!).
    - Assembles exact 4-node tetrahedral (TET4) consistent mass matrix $M_e = \frac{\rho V_e}{20} (I_4 + \mathbf{1}\mathbf{1}^T) \otimes I_3$ (symmetric positive definite) and supports diagonal lumped mass validation check, reduced to free DOFs $M_{\text{free}}$.
  - **Pure-Rust Generalized Symmetric Eigenvalue Solver (`fea/modal/eigensolver.rs`)**:
    - Zero external BLAS/LAPACK, zero `unsafe`, `wasm32`-clean, deterministic seed vectors (no PRNG / no `HashMap`).
    - Solves $K \phi = \omega^2 M \phi$ for the lowest `num_modes` eigenpairs via **deterministic shift-invert subspace iteration (or Lanczos) + dense symmetric Jacobi eigensolver** on the reduced $q \times q$ Rayleigh-Ritz projected pencil ($q = \min(\max(2 \cdot \text{num\_modes} + 4, 12), n_{\text{free}})$):
      - Inner linear solves $K y = M x$ reuse `cadio_kernel::fea::solver::solve_pcg` (exact SPD matrix $K$ on fixed-boundary bodies).
      - Gram-Schmidt $M$-orthonormalization ensures $|\phi_i^T M \phi_j - \delta_{ij}| \le 10^{-8}$.
      - Convergence stops when every requested mode $i \in 1..\text{num\_modes}$ satisfies relative eigen-residual $\|K \phi_i - \omega_i^2 M \phi_i\|_2 / (\omega_i^2 \|M \phi_i\|_2) \le \text{tol}$ (default `1e-5`).
  - **Euler-Bernoulli Cantilever Verification & Mandatory Disclaimer**:
    - Verified against a fixed-free rectangular cantilever beam (e.g., 240 × 20 × 6 mm 6061-T6 aluminum, $E = 68{,}900\text{ MPa}$, $\nu = 0.33$, $\rho = 2{,}700\text{ kg/m}^3$) using closed-form 1st bending frequency $f_1 = \frac{1.87510407^2}{2\pi L^2}\sqrt{\frac{EI}{\rho A}}$ with **`<= 3%` relative error** (matching mesh convergence and shear/3D Poisson effects cleanly, noting tetrahedral mesh density / locking-mitigation refinement or quadratic/sufficient through-thickness divisions so TET4 converges cleanly within `<= 3%`!).
    - Note on TET4 bending locking mitigation: For slender beams (`L/h = 40`), coarse linear TET4 elements exhibit shear locking; `fea/modal` either supports fine through-thickness divisions / 10-node quadratic tetrahedra (TET10) upgrade option in `modal/` so the 240 × 20 × 6 mm cantilever beam converges comfortably within `<= 3%` of Euler-Bernoulli theory under fast CI runtime budgets!
    - Every `ModalResult` and read-only `observe.modal_estimate` response unconditionally sets `early_warning_only: true` and `disclaimer: EARLY_WARNING_DISCLAIMER`, leaving `session.revision()` untouched.

## Risks / Trade-offs

- **[Risk] Linear TET4 elements suffer shear locking on slender cantilever beams, inflating the 1st bending frequency past `3%` error** -> **Mitigation:** Support quadratic TET10 (midpoint edge nodes promoted deterministically from `TetMesh`) inside `cadio-kernel/src/fea/modal` so bending modes on slender beams converge to `< 1–2%` of Euler-Bernoulli theory with compact DOF counts and fast pure-Rust PCG solves.
- **[Risk] Adding a workspace or third-party dependency to `cadio-viewer` for disk-cache hashing/serialization would fail `just arch-check` (`scripts/rust-dependency-baseline.txt`: `cadio-viewer|`)** -> **Mitigation:** Implement the binary mesh codec and cryptographic/64-bit content hash in pure `std` Rust inside `cadio-viewer/src/streaming/codec.rs` with zero new dependencies and zero `unsafe`.
- **[Risk] Expanding STEP AP242 PMI inside `cadio-exchange/src/step/assembly.rs` (1,451 lines) risks exceeding the 1,500-line ratchet or colliding with Wave 3D** -> **Mitigation:** Confine all extended AP242 semantic PMI emission/parsing to the dedicated new file `crates/cadio-exchange/src/step/pmi_ap242.rs` wired via `step/pmi.rs` (653 lines).
- **[Risk] DXF R2010 files contain entity types (`3DSOLID`, `WIPEOUT`, `OLE2FRAME`) outside 2D sheet scope** -> **Mitigation:** Never silently skip unknown entities; record every unmapped entity type, layer, and source line in `DrawingImportReport.unmapped_entities` while cleanly importing all supported geometry, layers, linetypes, dimensions, callouts, and title-block metadata.
- **[Risk] Adding new session handlers could push `crates/cadio-app/src/session/mod.rs` (1,499 lines) past 1,500 lines** -> **Mitigation:** Place all Track 4C and 4D session handlers in dedicated `session/{pmi_import.rs,streaming_cache.rs,cam_modal.rs}` and `session/builtin/{pmi_import.rs,cam_modal.rs}` modules wired through `session/builtin.rs` (270 lines).

## Parallel Execution & Integration Plan

1. **Track 4C** and **Track 4D** branch independently from `origin/main` in isolated worktrees and execute concurrently with zero primary-file collisions (and concurrently with Change 1 Tracks **4A** and **4B**).
2. Each track lands with unit tests, closed-form/invariant tests, negative-control refusal tests, `command_contract_matrix` updates, and passes the full offline verification ladder (`just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, `just governance-test`, `just spec-check`, `just clippy`, `just test-fast`, plus targeted `benchmarks`, `modeling`, `dsl`, `gpu_display`, and `agent` suites).
3. After both tracks merge to `main`, run full `just check`, `just test-ui`, `just test-dsl`, `just test-agent`, sync delta specs to `openspec/specs/`, and archive `openspec/changes/deliver-wave4-mbd-pmi-and-large-scale-interfaces/`.
