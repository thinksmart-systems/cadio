# Cadio architecture

## Purpose

Define the independent three-pillar stack, shared Engineering Model, and truthful
capability/admission requirements. These are architecture requirements, not
evidence that future CAD operations are implemented.

## Requirements

### Requirement: Independent three-pillar stack

Cadio SHALL separate Exchange, Kernel, and Viewer responsibilities and SHALL use
one shared Engineering Model. Its core SHALL NOT depend on a commercial product
runtime, product accounts, cloud services, or application state.

#### Scenario: Inspect the initial workspace

- **WHEN** a developer inspects Cargo workspace metadata
- **THEN** `cadio-model`, `cadio-kernel`, `cadio-exchange`, and `cadio-viewer` exist
- **AND** Model has no workspace dependencies, Kernel depends only on Model,
  and Exchange and Viewer depend only on Model and Kernel
- **AND** no proprietary CAD runtime or external product package is a dependency

### Requirement: Shared engineering meaning

Geometric definitions, topology, Drawing, assembly, identity, units, provenance,
and capability contracts SHALL belong to the shared Engineering Model. Kernel
SHALL own geometric algorithms; Exchange SHALL own format translation; Viewer
SHALL own rendering and interaction. New public types SHALL be introduced with
their first demonstrated use rather than fabricated as bootstrap APIs.

#### Scenario: Add Drawing behavior

- **WHEN** a change introduces a Drawing operation
- **THEN** document meaning uses the shared model
- **AND** reading/writing, geometric computation, and presentation are assigned
  to Exchange, Kernel, and Viewer respectively

### Requirement: Capability claims require scoped evidence

Cadio SHALL distinguish precise geometry, saved display data, complete
representation, source fidelity, and consumer eligibility. A successful build,
parsed file, reference observation, or completed plan SHALL NOT alone establish
format support, exact-solid qualification, or platform support.

#### Scenario: Inspect bootstrap capability

- **WHEN** a user reads the initial project status
- **THEN** the project reports scaffolding only and no implemented CAD formats
- **AND** long-term modeling, Drawing, and Viewer goals are not reported complete

### Requirement: Independent execution and asset admission

Core CAD execution SHALL be independent of proprietary CAD kernels and vendor
reference outputs. Existing code and assets SHALL require explicit provenance
and rights admission. The bootstrap SHALL neither import private evaluation
material nor configure publication or an outbound remote.

#### Scenario: Build the initial workspace offline

- **WHEN** Cargo builds the initialized workspace offline
- **THEN** no commercial SDK, runtime license, external CAD kernel, or other
  repository checkout is required
- **AND** every package remains non-publishable until distribution is decided

### Requirement: Deterministic exact B-Rep HLR projection in cadio-kernel::hlr

`cadio-kernel::hlr` SHALL project B-Rep bodies and multi-body scenes into `DrawingProjection` and `OrthographicSheet` via `project_body`, `project_scene`, and `orthographic_sheet`, classifying `ProjectedCurve2D::{Line, Arc, Circle}` segments deterministically as `ProjectedEdgeKind::{Visible, Hidden, Silhouette}` with analytic silhouettes and 2D edge-vs-face occlusion splitting.

#### Scenario: Project single-body and multi-body scenes with deterministic occlusion and silhouettes

- **WHEN** `project_body`, `project_scene`, or `orthographic_sheet` evaluates a box, cylinder, bored block, or multi-body scene across `ProjectionView::{Front, Top, Right, Back, Bottom, Left, Iso, Custom}`
- **THEN** planar boundary edges project as exact `Line`/`Arc`/`Circle` primitives, curved lateral boundaries emit `Silhouette` generators, occluded spans split deterministically into `Hidden` and `Visible` segments, and repeated runs produce identical output

### Requirement: Pure-Rust 3MF Core 1.2.3 exchange in cadio-exchange

`cadio-exchange` SHALL write and read **3MF** Core 1.2.3 archives using zero external crates via OPC/ZIP `STORE` with IEEE CRC-32, encoding document units, `<basematerials>` sRGB colors, multi-body meshes, and `<build><item transform=...>`, with `read_3mf` recovering geometry, materials, units, and build transforms.

#### Scenario: Round-trip multi-body 3MF archive with units, basematerials, and transforms

- **WHEN** `cadio-exchange` writes a multi-body scene with sRGB `<basematerials>` and rigid `<build><item transform=...>` matrices and `read_3mf` parses the resulting bytes
- **THEN** CRC-32 checksums, unit metadata, sRGB colors, multi-body meshes, and rigid transforms round-trip cleanly, while corrupted CRC-32 or invalid OPC/XML entries refuse by name

### Requirement: Pure-Rust DXF R12 exchange in cadio-exchange

`cadio-exchange` SHALL write and read **DXF R12** (`AC1009`) ASCII drawings using zero external crates with `$INSUNITS`, `VISIBLE`, `HIDDEN`, `SILHOUETTE`, and `PROFILE` layers, and `LINE`, `ARC`, and `CIRCLE` entities, with `read_dxf` recovering layered 2D geometry and units.

#### Scenario: Round-trip layered DXF R12 projection and profile entities

- **WHEN** `cadio-exchange` writes a `DrawingProjection` or `Profile` to DXF R12 (`AC1009`) and `read_dxf` reads the output
- **THEN** `$INSUNITS`, layer names (`VISIBLE`, `HIDDEN`, `SILHOUETTE`, `PROFILE`), and `LINE`/`ARC`/`CIRCLE` entities round-trip deterministically without external dependencies

### Requirement: Pure-Rust SVG 1.1 engineering sheet exchange in cadio-exchange

`cadio-exchange` SHALL write **SVG 1.1** drawings using zero external crates with an exact millimetre `viewBox`, layered `<g>` groups (`VISIBLE`, `HIDDEN`, `SILHOUETTE`, `PROFILE`), and a 4-view third-angle orthographic engineering sheet (`Front`, `Top`, `Right`, `Iso`) with a structured title block.

#### Scenario: Emit 4-view third-angle orthographic SVG 1.1 sheet with title block

- **WHEN** `cadio-exchange` writes an `OrthographicSheet` to SVG 1.1 with document metadata
- **THEN** the SVG declares exact millimetre dimensions and `viewBox`, groups primitives by visibility layer inside `<g>` elements, places third-angle `Front`/`Top`/`Right`/`Iso` views cleanly, and renders the title block

### Requirement: Exact B-Rep reflection and shared-definition assembly patterns in Engineering Model

Exact B-Rep reflection (`Body::mirrored(Plane)`) SHALL belong to `cadio-model`, preserving outward shell orientation without converting analytic surfaces to splines, while `cadio_kernel::pcurve::fill_pcurves` refills 2D pcurves deterministically. Assembly patterns SHALL expand into placed `Occurrence`s referencing one shared definition without duplicating solid geometry.

#### Scenario: Reflect exact B-Rep solids and expand assembly patterns without duplicating geometry

- **WHEN** a solid `Body` with analytic planar/cylindrical/circular/elliptical or NURBS faces is reflected via `Body::mirrored(Plane)` and refilled via `cadio_kernel::pcurve::fill_pcurves`, or an assembly expands linear/circular patterns into placed `Occurrence`s
- **THEN** the reflected B-Rep retains exact analytic surfaces, `BodyKind`, entity IDs, outward shell orientation, and matching closed volume while the pattern emits placed `Occurrence`s sharing one definition rather than copying `Body` solids

### Requirement: Multi-SKU configuration evaluation and persistence separation

Per-SKU configuration override tables (`[configurations.<name>]`), batch evaluation (`evaluate_configurations`), and all-or-nothing rule-gated export (`export_configurations`) SHALL reside in `cadio-design` atop the shared Engineering Model and Kernel without GPUI or product-account dependencies, while desktop session configuration state SHALL persist canonically in the `.cadio` Document Program (`! config`, `! active_config`).

#### Scenario: Evaluate and persist multi-SKU configurations independently of viewer and cloud state

- **WHEN** `evaluate_configurations` and `export_configurations` run headless in `cadio-design` or a `.cadio` Document Program stores `! config` and `! active_config` directives
- **THEN** core model, kernel, and design evaluation compile and execute with zero windowing, commercial-account, or cloud dependencies (`just ui-layering`)

### Requirement: Zero-dependency DXF, SVG, and glTF 2.0 codecs in cadio-exchange

`cadio-exchange` SHALL own DXF/SVG 2D profile extraction (`dxf_to_profiles`, `read_dxf_profiles`, `SvgDrawing`, `SvgEntity`, `read_svg_str`, `read_svg`, `svg_to_profiles`, `read_svg_profiles`) and zero-dependency glTF 2.0 export and inspection (`GltfMaterial`, `GltfMeshObject`, `GltfNode`, `GltfSummary`, `write_glb_bytes`, `write_glb`, `write_gltf_json`, `write_gltf`, `read_glb_summary`) atop `cadio-model` and `cadio-kernel`, with zero external crate, windowing, or cloud dependencies.

#### Scenario: Translate 2D profiles and glTF 2.0 assets through cadio-exchange without core layering violations

- **WHEN** `cadio-exchange` imports closed DXF/SVG 2D contours into `cadio_model::Profile`s or exports `cadio_kernel::Triangle` meshes and `OccurrencePlacement` transforms to `.glb`/`.gltf`
- **THEN** all parsing, unit scaling, coordinate transforms, and binary/JSON packing execute inside `cadio-exchange` atop `cadio-model` and `cadio-kernel` with zero new external crates (`--offline --locked`), zero GPUI/wgpu/windowing references (`just ui-layering`), and explicit refusals on open, degenerate, or unclosed geometry

### Requirement: Three-stage STEP AP214/AP242 + CAx-IF separation with non-healing boundary

`cadio-exchange::step` SHALL organize STEP translation into three explicit stages (Part 21 Lex/Graph -> Analytic/NURBS Translation -> Post-Import Diagnostic Report), keeping `docs/exchange/step-subset.md` and `crates/cadio-exchange/tests/step_subset.rs` synchronized on every dispatched entity type, while keeping geometric healing and tolerance repair strictly in kernel M5 (`cadio-kernel`) per `docs/provenance.md` with zero silent tolerance inflation.

#### Scenario: Separate STEP parsing, rational NURBS/assembly translation, and non-mutating sewing diagnostics

- **WHEN** `read_step_with_report` or `read_assembly_with_report` reads an AP214/AP242 STEP file containing rational NURBS complex instances, `PRODUCT`/`NEXT_ASSEMBLY_USAGE_OCCURRENCE` hierarchy, or `COLOUR_RGB`/`STYLED_ITEM` presentation, including a shell with open edges
- **THEN** Stage 1 parses Part 21 simple and complex instances, Stage 2 constructs exact `cadio_model::{NurbsCurve, NurbsSurface}` and placement/style metadata without altering geometry or inflating tolerances, Stage 3 emits honest `StepSewingDiagnostic` (`closed`, `open_edges`, `warnings`) in `StepImportReport`, and `crates/cadio-exchange/tests/step_subset.rs` agrees with `docs/exchange/step-subset.md`

### Requirement: Kernel-owned section views, deterministic hatching, and automatic 2D drawing annotations

`cadio-kernel::hlr` SHALL own section-plane clipping (`SectionPlane`, `project_section_view`), `ProjectedEdgeKind::{Centerline, Hatch}`, automatic engineering annotations (`DrawingDimension::{Linear, Diameter, Centerline}`, `DrawingAnnotations`, `auto_annotate_projection`), and engineering drawing assembly (`TitleBlock`, `EngineeringDrawing`, `build_engineering_drawing`), keeping all geometric computation inside `cadio-kernel` without format-specific encoding.

#### Scenario: Compute section views, 45-degree hatching, and auto-annotations deterministically in Kernel

- **WHEN** `project_section_view`, `auto_annotate_projection`, or `build_engineering_drawing` evaluates a B-Rep solid or scene with bores/bosses and a valid `SectionPlane`
- **THEN** `project_section_view` clips geometry deterministically and emits cut boundaries, 45° `Hatch` segments, and remaining HLR curves, `auto_annotate_projection` emits overall width/height `Linear` dimensions, circular `Diameter` (`Ø`) callouts, and orthogonal `Centerline` markers, and `build_engineering_drawing` packages views, annotations, and `TitleBlock` with zero exchange/UI dependencies

### Requirement: Zero-dependency pure-Rust vector PDF 1.4, layered DXF, and annotated SVG exchange

`cadio-exchange` SHALL translate `EngineeringDrawing` and `OrthographicSheet` into layered DXF R12 (`CENTER`, `HATCH`), annotated SVG 1.1 (`svg_engineering_drawing`), and zero-external-dependency vector `%PDF-1.4` (`cadio-exchange::pdf`: `pdf_drawing_bytes`, `write_pdf_drawing`, `pdf_sheet_bytes`, `PdfError`) while preserving `docs/architecture.md` dependency direction and offline `--locked` builds.

#### Scenario: Emit layered DXF, annotated SVG, and vector PDF 1.4 without external crates

- **WHEN** `cadio-exchange` writes an `EngineeringDrawing` or `OrthographicSheet` to DXF, SVG (`svg_engineering_drawing`), or PDF 1.4 (`pdf_drawing_bytes` / `write_pdf_drawing` / `pdf_sheet_bytes`)
- **THEN** `dxf.rs` and `svg.rs` emit `CENTER` and `HATCH` layers cleanly, `pdf.rs` emits `%PDF-1.4` with exact `xref` offsets and `%%EOF` using zero external PDF crates, and Cargo builds offline with no proprietary runtime or windowing dependency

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

### Requirement: Direct B-Rep push-pull modeling, feature recognition/defeaturing, and explicit healing contracts in the shared Engineering Model

`cadio-model` SHALL define the shared typed commands (`cadio_model::commands::{OFFSET_FACES, MOVE_FACES, REPLACE_FACE, DELETE_FACES, DEFEATURE, HEAL}`), `validate_record` rules, and `.cadio` persistence for direct modeling, defeaturing, and healing, while all geometric evaluation executes strictly in `cadio-kernel::{direct, recognition, heal}` with zero viewer, exchange, or cloud dependencies.

#### Scenario: Persist and validate direct modeling, defeaturing, and healing commands across model and kernel boundaries

- **WHEN** a `.cadio` Document Program records `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, `doc.delete_faces`, `doc.defeature`, or `doc.heal` commands and replays them deterministically
- **THEN** `cadio-model` validates and persists each command canonically without geometric evaluation logic, `cadio-kernel::{direct, recognition, heal}` executes all B-Rep topology and analytic surface computations deterministically, and edits outside the direct or defeaturing closure refuse explicitly by name without silent approximation

### Requirement: Strict separation between diagnostic STEP import and explicit B-Rep healing

Per `docs/provenance.md` and `docs/product/roadmap.md`, `cadio-exchange::step` and `doc.import_step` SHALL report post-import sewing diagnostics (`closed`, `open_edges`, `warnings`) without silently inflating tolerances or repairing geometry, and `doc.heal` SHALL invoke `cadio_kernel::heal::heal_body` explicitly returning full `HealReport` counts and `closed_after`.

#### Scenario: Keep STEP import non-mutating and require explicit heal for open boundaries

- **WHEN** an imperfect STEP body with unpaired boundary edges is imported via `doc.import_step` and subsequently repaired via explicit `doc.heal`
- **THEN** `doc.import_step` preserves the exact imported topology with `closed: false`, accurate `open_edges`, and zero tolerance inflation
- **AND** `doc.heal` invokes `cadio_kernel::heal::heal_body` explicitly, reports `sewn_edges`, `collapsed_micro_edges`, `resynced_pcurves`, `flipped_faces`, `max_tolerance_inflation`, `notes`, and `closed_after`, and leaves gaps wider than `sew_tolerance` unsewn and named in `notes`

### Requirement: Closed-loop SO(3) assembly constraint solver bridging cadio-model and cadio-kernel

`cadio-app::session::mate_solver` SHALL combine `cadio_model::mate::solve_mate_tree` with `cadio_kernel::constraint::AssemblySystem3` to solve both acyclic assembly trees and cyclic closed-loop kinematic chains (including four-bar and triangular mate loops and multi-parent occurrences) in `SO(3)` without windowing dependencies (`just ui-layering`), reporting residual, Jacobian rank, free DOF count, and `ConstraintStatus` and refusing inconsistent loops before mutating document state.

#### Scenario: Solve four-bar and triangular closed kinematic mate loops alongside tree mates

- **WHEN** `mate_solver` evaluates an assembly containing a closed four-bar or triangular mate cycle (such as revolute/coaxial/coincident joints closing back to a grounded root) or a standard acyclic mate tree
- **THEN** acyclic trees resolve deterministically with matching Jacobian rank diagnostics and closed kinematic loops converge via `cadio_kernel::constraint::AssemblySystem3` to consistent `OccurrencePlacement`s within solver tolerance while reporting `residual`, `rank`, `dof`, and `ConstraintStatus`
- **AND** geometrically inconsistent loops refuse with conflicting constraint diagnostics without mutating session placements or undo history

### Requirement: 2D sketch solver unification atop cadio_kernel::constraint::SketchSystem2

`cadio-app`'s 2D sketch constraint solver (`sketch.solve` and live `re_solve`) SHALL evaluate mixed straight segments, circular arcs, and circles through `cadio_kernel::constraint::SketchSystem2` alongside all existing sketch constraints while preserving `docs/architecture.md` dependency direction and zero windowing dependencies in `session/`.

#### Scenario: Solve mixed lines, arcs, and circles via SketchSystem2 with rank and DOF diagnostics

- **WHEN** `sketch.solve` or interactive sketch editing solves a profile mixing straight lines, circular arcs, and circles under coincident, distance, horizontal, vertical, parallel, perpendicular, fixed, tangent, concentric, equal, and radius constraints
- **THEN** `cadio_kernel::constraint::SketchSystem2` converges the geometry deterministically and reports residual, Jacobian rank, free DOF count, and `ConstraintStatus`, while conflicting constraints report `OverConstrained` or `Inconsistent` without producing non-finite coordinates

### Requirement: Multi-file sub-assembly composition contracts in Engineering Model

`cadio-model` SHALL declare `DRAG_DOF` (`"doc.drag_dof"`), `IMPORT_SUBASSEMBLY` (`"doc.import_subassembly"`), `DragDofParams`, `ImportSubassemblyParams`, and pure-model sub-assembly provenance and sketch spline/edge-link descriptors without adding workspace dependencies or file-decoding logic to `cadio-model`.

#### Scenario: Validate closed-schema sub-assembly and DOF contracts in cadio-model

- **WHEN** `cadio-model` contracts for `DRAG_DOF`, `IMPORT_SUBASSEMBLY`, `SubassemblyRef`, `SketchSpline`, and `ProjectedEdgeLink` are serialized, deserialized, and checked via `cargo test -p cadio-model`
- **THEN** `cadio-model` retains zero workspace dependencies, all parameter schemas reject unknown fields (`deny_unknown_fields`), and `ImportSubassemblyParams::path` declares `"format": "path"`

### Requirement: Exact interference measurement in the host's clash and fit reports

`cadio-app` SHALL measure every interference pair — `observe.clash`, `doc.fit` and the interference
highlight — through `cadio_kernel::interference::exact_interference`, and its `ClashPair` result SHALL
carry the exact shared volume and whether the grid answered instead, alongside the fields an older
reader already reads.

#### Scenario: Report an overlapping pair with its exact shared volume and no fallback

- **WHEN** two solid bodies overlap and `observe.clash` (or `doc.fit`) evaluates the pair
- **THEN** the reported pair carries `overlap_volume` equal to the shared volume the B-Rep intersection
  measured, `overlap` equal to it in the same units, `fallback_used` false, and `samples` zero
- **AND** the pair names the two bodies in `a` and `b`, and `entities` names exactly the bodies that
  actually interfere

#### Scenario: Say so when the exact route fell back to the grid estimate

- **WHEN** `general_fuse` refuses a pair that has genuine interior overlap and the ray-grid estimate
  answers instead
- **THEN** the pair reports `fallback_used` true with the `resolution` the estimate was measured at,
  rather than presenting an estimate as an exact volume

### Requirement: One radius law from the record to the kernel blend

`cadio-app`'s variable-radius fillet SHALL evaluate `FilletVariableParams.law` through
`cadio_kernel::blend::fillet_edges_variable`, mapping `FilletRadiusLaw::{Linear, Smooth, Table}` onto
`cadio_kernel::blend::RadiusLaw`, and SHALL read a record that states no law as the linear law its own
`r0`/`r1` state, matching the reading `cadio-design` makes of the same record.

#### Scenario: Blend with a smooth or table law, and with the record's own radii

- **WHEN** `doc.fillet_variable` runs with `law` stating a `linear`, `smooth` or `table` radius, and
  again with `r0`/`r1` and no `law`
- **THEN** each blend builds the body the law describes in one undoable step, the same edge at the same
  two radii produces the same volume whether stated as `r0`/`r1` or as a `linear` law, and a law that
  states no valid radius refuses without moving the body

#### Scenario: Name the entity a blend refused

- **WHEN** a blend command (`doc.fillet`, `doc.chamfer`, `doc.fillet_tritangent`,
  `doc.fillet_variable`) is refused by the kernel
- **THEN** the refusal sentence carries the kernel's own words and the identifiers of the entities it
  was asked to blend

### Requirement: Fuzzy alignment and multi-body booleans through `doc.boolean`

`doc.boolean` SHALL pass `BooleanParams.fuzzy_tolerance` to
`cadio_kernel::fuse::general_fuse_with_options` and `BooleanParams.tools` to
`cadio_kernel::fuse::general_fuse_many`, and the `doc.combine` record it writes SHALL carry both so the
document replays to the same body without a session.

#### Scenario: Combine with a fuzzy tolerance and with tool bodies, then replay

- **WHEN** `doc.boolean` runs with a stated `fuzzy_tolerance` and/or a list of extra `tools`
- **THEN** the stated tolerance reaches the general decomposition, the named tools combine in the same
  one undoable step, every combined source is suppressed so one body survives, the written record
  carries the tolerance and the tools' own recipes, and `program::replay` rebuilds the same body
- **AND** a fuzzy tolerance that states no positive distance is refused by the model rather than
  silently ignored

### Requirement: The heal preset and its per-rule statistics reach the caller

`doc.heal` SHALL start from `HealOptions::industrial()` when `HealParams.preset` is `"industrial"` and
`HealOptions::default()` otherwise, SHALL let a parameter the record states itself override the preset,
and SHALL report `HealReport.rule_stats` in its `HealResult`.

#### Scenario: Heal under a preset and read which rules ran

- **WHEN** `doc.heal` runs with `preset: "industrial"` and again with `preset: "default"` or no preset
- **THEN** each pass runs that preset's rules in one undoable step, `HealResult.rule_stats` states for
  every rule how many candidates it `checked`, how many defects it `fixed` and how many it `remaining`
  left, and the result round-trips through JSON with its statistics intact
- **AND** a preset the model does not state (`"cosmetic"`) is refused with the preset named

### Requirement: Kernel diagnostics reach the agent payload and the inspector

The host SHALL propagate the kernel's own diagnostics into structured payloads: the minimal conflicting
constraint subset QuickXplain names for an inconsistent sketch or assembly system, and the per-rule heal
statistics, while keeping the existing command error formats unchanged.

#### Scenario: Read the conflicting constraints of an over-constrained sketch

- **WHEN** a sketch's constraint system is inconsistent and `sketch.solve` or `observe.sketch` reports it
- **THEN** the result carries `conflicting_constraints` with the indices the kernel's minimal conflicting
  subset named, `sketch.close` refuses before mutating the document and names those indices in its
  sentence, and the sketch status reads the indices beside its own status word

#### Scenario: Read the heal rules in the desktop inspector

- **WHEN** a `doc.heal` call succeeds in the desktop shell
- **THEN** the inspector's heal report block adds a line stating how many rules ran, how much they fixed
  and how much they left behind, naming the rules that left something behind, while the existing
  `inspector:heal:report` control keeps its name and the counts it showed

### Requirement: NURBS surface concatenation and N-sided patch fill as commands

The registry SHALL expose `doc.concatenate_surfaces` (`CONCATENATE_SURFACES`) and `doc.fill_n_sided`
(`FILL_N_SIDED`) as path-free `.off_tile()` recorded commands calling
`cadio_kernel::nurbs_ops::{concatenate_surfaces_u, fill_n_sided_patch}`, building their result through
`cadio_kernel::shell::sheet_body_from_surfaces`, and both names SHALL be part of the vocabulary a design
source writes.

#### Scenario: Join two patches, fill a three-sided hole, undo and replay

- **WHEN** `doc.concatenate_surfaces` runs with two coplanar patches at `G1` and `doc.fill_n_sided` runs
  with a closed three-curve loop and its inward tangents
- **THEN** the concatenation builds one `BodyKind::Sheet` face whose area is the sum of the patches',
  the fill builds a three-face sheet, both validate at the kernel's own `validate`, one `doc.undo`
  removes the last one, and `program::replay` rebuilds the remaining sheet from its record
- **AND** a record stating no patch is refused by the model, and a boundary that does not close is
  refused in the kernel's words rather than approximated
- **AND** both commands declare closed parameter schemas with `additionalProperties: false`, take no
  path, and `the_scoped_commands_are_the_reviewed_ones` is unchanged

### Requirement: Sheet construction belongs to the kernel

Building a `BodyKind::Sheet` from NURBS surface patches — faces, boundary loops, domain and pcurves —
SHALL live in `cadio-kernel`, and `cadio-design` SHALL reach it rather than carrying its own copy,
preserving the dependency direction in `docs/architecture.md`.

#### Scenario: One sheet builder serves the design front end and the host

- **WHEN** a design source's `Part::concatenate_surfaces` / `Part::fill_n_sided` builds a sheet body, and
  when the host's `doc.concatenate_surfaces` / `doc.fill_n_sided` builds one
- **THEN** both call `cadio_kernel::shell::sheet_body_from_surfaces` and produce the same topology for
  the same patches, and `cadio-design` names no body-construction algorithm of its own

### Requirement: Kernel L5 modules maintain layer separation and deterministic execution

`cadio-kernel` SHALL provide independent `cell_tracker`, multi-ribbon `blend`, `cellular_partition`, and
`kinematics` modules independently of UI and document storage, using deterministic ordered collections
with zero forbidden vendor identifiers or `unsafe` blocks.

#### Scenario: Partition hybrid geometry and evaluate topological lineage deterministically

- **WHEN** callers run `partition_mixed_bodies` with `select_cells`, `fillet_edges_variable`,
  `fillet_edges_chordal`, or `analyze_dof` / `sweep_kinematic_motion` across identical inputs
- **THEN** every kernel routine returns identical results and valid topology/geometry across repeated
  runs while `cadio-app` consumes them strictly downward across the dependency boundary

### Requirement: Read-only kinematic sweep and `BRepScope` partition transitions preserve layer boundaries

`cadio-app` SHALL execute `observe.kinematic_sweep` purely over `&Session` using `cadio-kernel`
kinematics, interference, and gap routines without mutating document state, and SHALL record
`doc.partition` `TopologyJournal` transitions in `BRepScope` using deterministic ordered collections
(`BTreeMap`/`BTreeSet`), zero `unsafe`, and domain-native naming.

#### Scenario: Evaluate dynamic kinematic sweep and cellular partition deterministically across layers

- **WHEN** `sweep_assembly_kinematics` or `doc.partition` executes across identical inputs
- **THEN** `cadio-app` consumes `cadio-kernel` strictly downward across the dependency boundary,
  produces identical ordered placements, clearance, clash pairs, and lineage records across runs,
  and leaves `Session` untouched on `observe.kinematic_sweep`

### Requirement: Full-operator `BRepScope` coverage and undo/redo/async-rebuild fidelity

`Session` SHALL record `BRepScope` topology transitions across all modeling operators (`shell`,
`cut`, `boolean`/`combine`, `draft`, `direct`, `heal`, `mirror`, `partition`, and `blend`), enforce
strict `EntityCategory` (`Face`, `Edge`, `Vertex`) matching during lineage and signature fallback,
and preserve `BRepScope` state identically across `Session::undo`, `Session::redo`, and
`EvaluatedDocument` async rebuilds.

#### Scenario: Preserve `BRepScope` lineage and rebinds across undo, redo, and async rebuild

- **WHEN** a modeling session executes topology-mutating operators, performs `undo` and `redo`, or
  applies an `EvaluatedDocument` from `rebuild::replay_document_cancellable`
- **THEN** `Session::brep_scope()` reflects the exact pre-undo/post-redo lineage, prior-scope
  signatures, and `RebindRecord` audit entries with zero cross-category (`Face` vs `Edge`) fallback

### Requirement: Non-manifold body contract and cellular complex assembly

`cadio-model` SHALL define `BodyKind::NonManifold`, and `cadio-kernel::validate` SHALL validate
non-manifold complexes under `EdgeRule::NonManifold` (`*count >= 1`) while enforcing loop chains,
coedge geometry, and tolerance ordering. `cadio-kernel::cellular_partition` SHALL provide
`SelectiveKeepRule::AssembleNonManifold` and `assemble_non_manifold_complex` to recombine cells
into a validated, tessellatable `BodyKind::NonManifold` complex.

#### Scenario: Validate a T-junction non-manifold body and assemble a partitioned complex

- **WHEN** three planar faces meet along a shared edge under `BodyKind::NonManifold`, or
  `assemble_non_manifold_complex` combines adjacent `CellularPartitionResult` cells
- **THEN** `validate` accepts the valid non-manifold complex, rejects open loops or bad tolerance
  ordering, and `tessellate` produces a non-empty triangle mesh while single-solid operations
  refuse `BodyKind::NonManifold` explicitly

### Requirement: L5 freeform curvature-continuous blends and vertex setback corners

`cadio-kernel::blend` SHALL provide `BlendContinuity::G2Curvature` (`fillet_edges_g2` and
`fillet_edges_variable_with_continuity`), NURBS-NURBS multi-edge variable-radius and chordal-width
blending with synchronized `PCurve`s, `fillet_vertex_setback` for four or more converging edges,
and deterministic narrow-face overflow/absorption handling.

#### Scenario: Construct G2 blends, NURBS-NURBS ribbons, and 4+ edge setback corners

- **WHEN** `fillet_edges_g2`, `fillet_edges_variable_with_continuity`, or `fillet_vertex_setback`
  is invoked on valid solid topology
- **THEN** the resulting body passes `validate` with synchronized `PCurve`s verified by
  `pcurve::agrees`, or refuses unsupported/unrecoverable narrow-face overflow explicitly

### Requirement: Offline STEP corpus benchmark contract

Cadio SHALL provide an offline, deterministic STEP corpus benchmark contract over repository
fixtures (`fixtures/exchange/` and optional local corpus directories) that records per-fixture
parse/topology/tessellation outcomes, explicit named refusals, entity counts, and elapsed timings
without network access or unreviewed third-party fixture admission.

#### Scenario: Offline STEP corpus run reports deterministic outcomes and named refusals

- **WHEN** the offline STEP corpus benchmark executes against the fixture set
- **THEN** each fixture produces deterministic pass or named-refusal classification, entity counts,
  and timing metrics without mutating tracked repository provenance boundaries

### Requirement: Oriented STEP edge curves, non-planar multi-bound classification, and AP214 assembly fidelity

`cadio-exchange::step` SHALL import AP214/AP242 `APPLIED_*_ASSIGNMENT` metadata, resolve `SHAPE_REPRESENTATION_RELATIONSHIP` links and 3D rigid assembly rotations, normalize `EDGE_CURVE` `.F.` curves/pcurves onto `edge.vertices[0] -> edge.vertices[1]` on import and export, and classify non-planar multi-`FACE_BOUND` holes vs periodic bands without relaxing `StepError::Unknown`.

#### Scenario: AP214 assembly, opposite-sense edges, and non-planar multi-bound faces round-trip watertightly

- **WHEN** `cadio-exchange::step` imports an AP214/AP242 file with `APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT`, `SHAPE_REPRESENTATION_RELATIONSHIP` part links, off-Z-axis rigid `ITEM_DEFINED_TRANSFORMATION` poses, `EDGE_CURVE(..., .F.)` trims, or multi-`FACE_BOUND` cylindrical faces with inner hole loops
- **THEN** every part imports as a validated, watertight `BodyKind::Solid` whose edges align with `edge.vertices[0] -> edge.vertices[1]`, re-exports cleanly via `write_step`, and continues to refuse unsupported geometry (such as `HYPERBOLA`) by `StepError::Unknown`

### Requirement: Deterministic closest-gap sewing and edge-curve direction alignment in kernel healing

`cadio-kernel::heal::heal_body` SHALL align open-endpoint edge curves whose parameterization runs opposite to `edge.vertices[0] -> edge.vertices[1]` (`align_edge_curves` rule) and pair free boundary rims in deterministic ascending `(gap, first, second)` order during `sew_edges`, using ordered collections (`BTreeMap`/`BTreeSet`) and domain-native naming.

#### Scenario: Healing normalizes reversed edge curves and welds closest-gap seams deterministically

- **WHEN** `heal_body` runs with `HealOptions::industrial()` on a body containing reversed edge-curve parameterizations or adjacent free rims within `sew_tolerance`
- **THEN** `align_edge_curves` normalizes the reversed curves, `resync_pcurves` restates coherent 2D pcurves, `sew_edges` welds the tightest-gap pairs deterministically, and the resulting body passes `validate` and watertight `tessellate`

### Requirement: Unified curved and mixed B-Rep booleans via general_fuse

`cadio-kernel::solid_boolean` SHALL classify operand planarity consistently from evaluated faces and curves without panicking, and SHALL route curved and mixed B-Rep booleans through analytic cylinder closures (when strictly applicable) and `fuse::general_fuse` with hardened coplanar/tangent classification, multi-hole NURBS splits, and chained `TopologyJournal` propagation.

#### Scenario: Combine mixed, coplanar, tangent, and chained curved solids via general_fuse

- **WHEN** `combine_bodies` or `general_fuse` evaluates planar operands carrying `CurveDef::Nurbs` edges, coplanar/tangent-contact curved cells, multi-hole NURBS trims, or chained booleans (`A union B - C`)
- **THEN** the boolean resolves cleanly without hitting fast-path panics or legacy `assemble` fallbacks and preserves `TopologyJournal` lineage

### Requirement: G1 tangent-chain, post-boolean, and face-to-face blends

`cadio-kernel::blend` and `cadio-app::session::m4` SHALL propagate $G^1$ tangent-edge chains (`seed_edge`, `tangent_chain`, `angle_tolerance`) across mixed analytic and NURBS edges, fillet post-boolean cylinder/sphere intersection rims, and support independent `fillet_face_to_face` blends while refusing unsupported topologies via `KernelError::unsupported`.

#### Scenario: Propagate tangent-chain fillets and blend post-boolean or face-to-face rims

- **WHEN** `doc.fillet` runs with `seed_edge` and `tangent_chain`, or `blend` receives cylinder-plane, cylinder-cylinder, sphere-plane, or face-to-face blend inputs
- **THEN** valid topologies produce closed, validated, watertight solids and unsupported configurations refuse explicitly

### Requirement: Generalized 3D curved, multi-shell, holed, and concave shelling

`cadio-kernel::shell` SHALL hollow curved analytic, NURBS, filleted, multi-shell, holed-plate, polyline-sweep, and concave 3D solids using `SurfaceDef::Offset`, boundary tangent extension, adaptive offset curve fitting, direct boundary sewing, and `fuse::general_fuse` trimming while preserving `TopologyJournal` and refusing zero-thickness collapses.

#### Scenario: Shell curved, holed, multi-shell, and concave solids cleanly

- **WHEN** `shell` or `shell_faces` runs on curved, holed-plate, polyline-sweep, multi-shell, or concave 3D solids
- **THEN** valid walls close watertightly with preserved per-shell Euler characteristics and coherent `PCurve`s, while radius or zero-thickness collapses refuse explicitly

### Requirement: Partial-turn revolutions with exact planar end caps

`cadio-kernel::revolve` SHALL keep full-turn `revolve` intact and SHALL provide `revolve_angle(profile, plane, axis, angle_radians, tolerance)` for `0 < |angle_radians| < 2π` (and `±2π`) with exact planar start and end caps, refusing zero, over-turn, and self-intersecting angles explicitly.

#### Scenario: Revolve a profile by a partial turn and refuse invalid angles

- **WHEN** `revolve_angle` sweeps a straight-segment profile by `0 < |angle| < 2π`
- **THEN** the solid closes with exact planar caps, matches Pappus-fraction volume and area, passes `validate` and watertight `tessellate`, and refuses zero, `|angle| > 2π`, or near-full-turn self-overlapping angles

### Requirement: Cross-file external component links in the engineering model

`cadio-model` SHALL declare a read-only external link as a relative source path with an optional
named configuration and an optional content digest (`SourcePath`, `ExternalLink`, `DocumentLink`),
carry a link on `Occurrence` and the document's links on `Document`, and serialize them as sorted
`! link` lines omitted entirely when no link exists. A document with no links SHALL therefore keep
byte-identical canonical text and SHA-256 digest at `SCHEMA = 2`.

#### Scenario: Link, save, and replay a nested cross-file project

- **WHEN** a root `.cadio` document links an external sub-assembly `.cadio` that links an external
  part `.cadio` and an external `.step` part, and the root is saved and opened again
- **THEN** the definitions the files state are read once each under namespaced identities, the
  occurrences keep the placements the files made, the saved text names every file relatively with
  no absolute path, and replaying the saved text rebuilds the same features at the same volumes
- **AND** a document with no links writes the bytes and digest it wrote before links existed

#### Scenario: Refuse an absolute path, an escaping path, and a cyclic link graph

- **WHEN** `doc.link_component` names an absolute path, a path that lands outside the project, or a
  file whose link graph returns to a document already being read
- **THEN** the command refuses by name — absolute path, escaping path, or the cycle as
  `a.cadio -> b.cadio -> a.cadio` — and creates no feature and no undo step

### Requirement: Atomic external link reload with BRepScope re-attachment

`cadio-app::session` SHALL link a relative `.cadio`, `.step`, or `.stp` file as read-only
definitions, and `doc.reload_links` SHALL refresh a link whose file changed. A changed definition
SHALL keep the identity it has and take the new geometry, every mate anchor on it SHALL be found
again on the rebuilt body and restated, and each re-attachment SHALL be recorded as a rebind. Mates
SHALL be re-solved, and a link whose file no longer reads SHALL be reported and left as it was.

#### Scenario: Edit a leaf part on disk and reload the document that links it

- **WHEN** a leaf `.cadio` part is edited on disk and `doc.reload_links` runs in a document that
  links it and mates it to a local body
- **THEN** the link is refreshed in one undo step, the mated face is re-attached on the rebuilt body
  with a recorded rebind (`direct_identity` or `signature_fallback`), the assembly still solves, the
  bill measures the edited part, and a second reload with unchanged files reports it as `unchanged`
- **AND** a link whose file no longer parses is reported in `failures` while the definitions it had
  are left in place

### Requirement: Recursive bill of materials across external links

`observe.bom` SHALL expand a linked component's stated parts as it expands a nested assembly,
multiplying quantities down the chain, so three sub-assemblies that each hold two plates are one row
of six, and SHALL report the source path and part label each linked row was read from.

#### Scenario: Count a part three link levels deep

- **WHEN** a root document places three instances of a linked sub-assembly whose own link places one
  leaf part
- **THEN** the bill reports one row of three for that leaf, naming the file the part is read from and
  the label it carries where it is defined

### Requirement: Formal neutral drawing model

`cadio-model::drawing` SHALL state a production drawing sheet without display geometry: the sheet
size and placement, the views on it, the linetype each drawn line means, and the annotations with
their tolerances, datum flags and model associations. Every collection SHALL be ordered
(`BTreeMap`/`BTreeSet`), and the model SHALL refuse a statement no renderer could honour.

#### Scenario: State and validate a production sheet

- **WHEN** a caller builds a `DrawingSheet` with a `SheetSize`, `Placement`s, `DrawingViewSpec`s
  (`Orthographic`, `Isometric`, `Section`, `Detail`, `Auxiliary`), and `DrawingAnnotation`s
  carrying `ToleranceSpec`, `DatumSymbol`s and `AssociativeTarget`s
- **THEN** `validate()` accepts the sheet, two serializations agree byte for byte, and view order
  is the model's own name order

#### Scenario: Refuse an unstatable drawing

- **WHEN** a sheet states a non-positive or non-finite sheet size or view scale, a zero-radius or
  inverted detail crop, a zero/non-finite view normal, an up axis parallel to its view, a negative
  symmetric tolerance, inverted limit bounds, a datum label outside `A`..`Z`, an association with
  no body or no entity/feature, a detail of an unstated or nested parent, or an annotation on a
  view the sheet does not state
- **THEN** `validate()` and the kernel resolve refuse with a `DrawingError` variant naming the
  condition, and no partial sheet is produced

### Requirement: Detail and auxiliary HLR views

`cadio-kernel::hlr` SHALL derive a detail view by cropping a parent projection to a circular or
rectangular region, rescaling it independently, and emitting the parent's callout, and SHALL derive
an auxiliary view by projecting along an explicit non-zero normal with an optional up axis.

#### Scenario: Crop a parent view into an independently scaled detail

- **WHEN** `detail_view` receives a parent `DrawingProjection`, a `DetailCrop`, a positive scale and
  a label
- **THEN** every returned segment lies inside the crop when read back through
  `parent = local / scale + crop centre`, fully contained curves stay exact, crossing curves are
  split into segments, the detail's extent scales with the requested scale, and the callout states
  the crop boundary with a label anchor outside it

#### Scenario: Project an auxiliary view and refuse a bad normal

- **WHEN** `auxiliary_view` receives a scene and an explicit viewing normal with an optional up hint
- **THEN** a normal equal to the front view's reproduces the front projection exactly, an oblique
  normal foreshortens it, and a zero/non-finite normal, a zero up axis, or an up axis parallel to
  the view is refused

### Requirement: Associative dimensions and tolerances

`cadio-kernel::hlr` SHALL re-evaluate a `DrawingAnnotation` from the live `Body` and `EntityId` it
is associated with, updating its measured value and anchors while preserving its `ToleranceSpec`,
`DatumSymbol`s and association, and SHALL refuse a vanished body or a stale entity by name.

#### Scenario: Follow a resized feature

- **WHEN** `remeasure_annotation` or `reevaluate_annotation` measures an annotation associated with
  a bore rim or a plate edge after that feature is enlarged or stretched
- **THEN** the diameter/radius or linear extent and its anchors follow the new B-Rep, the tolerance
  and datum flags are unchanged, and the formatted label states the new value with its tolerance

#### Scenario: Refuse a stale association

- **WHEN** an association names a body the scene does not state, or an `EntityId` the body no
  longer carries, or only a design `FeatureId`
- **THEN** the re-evaluation refuses with a `DrawingError` naming the missing body, the stale
  entity, or the feature-only target, and no dimension is silently dropped or left stale

### Requirement: Production sheet export in exact millimetres

`cadio-kernel::hlr` SHALL resolve a `DrawingSheet` into a `ResolvedSheet` of placed curves with
linetype semantics, callouts, and annotations with tolerances and datum tags, and
`cadio-exchange::{dxf, svg, pdf}` SHALL write that sheet deterministically in exact sheet
millimetres with one layer or group per linetype semantic.

#### Scenario: Export a resolved sheet to DXF, SVG and vector PDF

- **WHEN** a sheet holds orthographic, section, detail and auxiliary views with hatching, associative
  dimensions carrying `±` and limit tolerances, datum flags `A`/`B`, and a title block
- **THEN** the DXF states a layer record and linetype for every semantic it draws on with `$INSUNITS`
  millimetres and 7-bit ASCII tolerance text, the SVG states the trim size as a physical `viewBox`
  with one `<g>` per semantic, and the PDF is a valid `%PDF-1.4` whose `MediaBox` is the trim size
  with WinAnsi `Ø`/`±` text, each file byte-identical across two runs of the same sheet

#### Scenario: Refuse a sheet the writers cannot draw

- **WHEN** a resolved sheet states a non-positive size or a non-finite view bound, or the
  destination path is empty or unwritable
- **THEN** each writer refuses with its own error rather than writing a partial or rescaled file

### Requirement: Stated sheets and session commands

`cadio-app` SHALL hold production drawing sheets in the document snapshot and reach them through
closed commands, so a person or an agent states a sheet the same way, and every command is one undo
step.

#### Scenario: Author a sheet through the command layer

- **WHEN** `doc.create_drawing_sheet` states a name, a `SheetSize` and a scale, and
  `doc.add_drawing_view` states an orthographic, isometric, section, detail or auxiliary view
- **THEN** the sheet is held on the document, a detail view refuses a parent the sheet does not
  state, `doc.undo` restores the sheet exactly as it was, and `doc.redo` states it again

#### Scenario: Refuse an annotation the model cannot support

- **WHEN** `doc.add_drawing_annotation` names a body the document does not state, an `EntityId` the
  body no longer carries, or states a tolerance without the values it needs
- **THEN** the command refuses with the kernel's or the model's own sentence naming the condition,
  and no annotation is added to the sheet

### Requirement: Resolved sheets in the desktop shell

The desktop shell SHALL draw the document's stated sheet through `resolve_drawing_sheet`, showing
each view's semantic linetypes, callouts, toleranced dimensions and datum flags, and SHALL show the
same sheets and the document's external links in the browser and the inspector.

#### Scenario: Draw a stated sheet instead of the fallback preview

- **WHEN** the document states a sheet and the 2D view is open
- **THEN** the view paints that sheet's trim edge, title block, every placed view and its callouts,
  and a document with no stated sheet keeps the `build_engineering_drawing` preview

#### Scenario: Report a stale association rather than a stale value

- **WHEN** a stated sheet can no longer be resolved — a measured body or edge vanished
- **THEN** the inspector states the refusal beside the sheet, and the view keeps the last sheet it
  could resolve instead of drawing a dimension at a value the model no longer holds

#### Scenario: Show a linked part and refresh it

- **WHEN** the document links an external sub-assembly whose file changed on disk
- **THEN** the browser and the inspector list the link as changed with the file it reads, and
  pressing `doc.reload_links` from either surface refreshes it in one undo step

### Requirement: Sketch corner and end editing

`cadio-kernel::sketch_edit` SHALL extend one end of an open sketch segment along its own line to the
nearest segment it meets, SHALL round the corner where two segments meet with a tangent arc, and SHALL
bevel it at two independent distances, trimming both legs in each case, and SHALL refuse an edit it
cannot honour rather than clamping it.

#### Scenario: Extend a segment onto the next thing it meets

- **WHEN** `extend_to_first_intersection` receives an open segment end and a loop or construction line
  ahead of it
- **THEN** the named end moves onto the first crossing along the segment's own line, the geometry it
  runs onto is unchanged, and an end with nothing ahead is refused in words

#### Scenario: Round or bevel a corner and refuse an edit that does not fit

- **WHEN** `fillet_corner` or `chamfer_corner` receives two adjacent segments of a closed outline and a
  radius or two distances that fit the legs
- **THEN** the shared vertex is replaced by two tangent points and one arc (or one straight bevel), both
  legs are trimmed, and a zero, non-finite, over-long, or same-segment edit is refused by naming the
  condition while leaving the outline exactly as it was

### Requirement: Published sketch inference and constraint state

`cadio-app` SHALL publish the live inference cue, the sketch's degrees of freedom, and its constraint
state through the same accessors the overlay, the status bar and the inspector read, and SHALL clear
them when no sketch is open.

#### Scenario: Read the cue and the freedom of a drawn outline

- **WHEN** the cursor hovers a position that infers a horizontal, vertical or coincident relation, and
  a constraint is stated on the outline
- **THEN** `sketch_snap_preview` returns that relation as one word, `sketch_dof` reports the remaining
  freedom before and after the constraint, `sketch_constraint_state` reports `under_constrained` for a
  free outline, and closing the sketch clears the cue

#### Scenario: Keep a corner edit and its constraints coherent

- **WHEN** a constraint names a segment index and a fillet or chamfer renumbers that segment
- **THEN** the constraint that can no longer describe the edited loop is dropped rather than re-applied
  to the new bevel, the arc or bevel survives the re-solve, and undo restores the exact pre-edit loop

### Requirement: Stage 1 graduation benchmarks

`crates/cadio-app/tests/benchmarks/mechanical_benchmarks.rs` SHALL hold one end-to-end benchmark per
Stage 1 closure, each authored through the real command, session or shell layer and each asserting on
geometry, a bill of materials, or a written file rather than on a response shape.

#### Scenario: Measure every Stage 1 closure as one part

- **WHEN** the benchmarks suite runs
- **THEN** a bored plate round-trips STEP with its face and shell topology and volume conserved, a
  curved boolean cut and multi-body union plus a tangent-chain fillet and a walled shell each land as a
  valid closed manifold of positive volume, a linked external sub-assembly is measured on the bill and
  reloads after its file changes, a production sheet resolves to DXF, SVG and vector PDF with every
  view and an associative dimension, and a closed sketched loop extrudes into a solid whose volume
  matches the loop's own polygon area less its bevel

### Requirement: Native presentation ownership

The cadio-app host SHALL own the window toolkit, GPU integration and installed application resources. Model, kernel, viewer, design, exchange and document session logic SHALL remain independent of native host types.

#### Scenario: A session runs without a window

- **WHEN** an agent opens a document or runs a plan headlessly
- **THEN** the existing program, registry and output contracts remain available without initializing a desktop runtime

### Requirement: Public STEP commands transfer placed instances

A single-body import SHALL refuse a STEP assembly. Assembly import SHALL resolve the frame for each product from its relationship regardless of endpoint order. When an evaluated document contains occurrences, `doc.export_step` without a part ID SHALL write the evaluated leaf instances with their world placements and multiplied quantities under one assembly root. An explicit part ID SHALL export that part in local coordinates.

#### Scenario: Two placements share one part

- **WHEN** a STEP assembly places the same part twice and the document imports and exports it
- **THEN** an independent reader transfers one root and finds both valid solids at their original world positions

#### Scenario: A document nests quantities and reuses a label

- **WHEN** a parent quantity places a repeated part and a second definition uses the same display name
- **THEN** the exported leaf counts multiply and the two definitions remain distinct

### Requirement: STEP shape dependencies govern decoding

STEP import SHALL refuse an unsupported entity needed by a transferred shape or placement. Unsupported ancillary records SHALL be reported without blocking transfer of a supported shape.

#### Scenario: An optional annotation accompanies a solid

- **WHEN** a supported STEP solid carries a presentation record outside its geometry and placement dependencies
- **THEN** the solid imports with its units and topology intact, and the report identifies the omitted record

#### Scenario: An edge depends on an unsupported curve

- **WHEN** an edge of a transferred solid references an unsupported curve
- **THEN** import refuses the curve by type before changing the document

### Requirement: Transferable STEP single-part product

A successful single-part STEP export SHALL associate the product definition with a shape representation containing the exported solid geometry and its representation context. This association SHALL exist even when the part has no PMI.

#### Scenario: An independent reader transfers a plain or bored plate

- **WHEN** `doc.export_step` exports a 40 × 24 × 10 mm plate, or that plate after a through hole of radius 4 mm
- **THEN** an independent STEP reader using its ordinary root transfer finds one product root and transfers one valid solid with six or seven faces respectively
- **AND** the volume in cubic millimetres agrees with 9600 or 9600 − 160π respectively within the test tolerance

#### Scenario: An independent reader transfers a three-level assembly

- **WHEN** a STEP assembly places two modules, each containing a plate and a rotated pair of pins
- **THEN** an independent STEP reader transfers one root with six validly placed solids and all six centers of mass match their composed world positions

#### Scenario: Separate part definitions share a display name

- **WHEN** different sub-assemblies each define a part with the same display name
- **THEN** their exported product definitions have distinct stable identifiers and read back with the same display name
- **AND** repeated placements of one part share its definition identifier

#### Scenario: An independent reader transfers multi-taper revolved parts

- **WHEN** STEP exports a double taper or a grooved pulley formed by revolving a closed profile that includes widening and narrowing sections
- **THEN** an independent STEP reader transfers one root containing one valid solid with the expected face count and analytical volume

### Requirement: Quantity and rigid placement across linked assemblies

An occurrence in a linked assembly SHALL contribute its quantity once per level to the bill of materials. The reported placement SHALL transform local coordinates through each enclosing placement in order. Reopening or reloading a link SHALL preserve this relationship.

#### Scenario: A root places a sub-assembly containing three copies

- **WHEN** a child document places a part at x = 5 mm with quantity three and its parent places that sub-assembly at x = 100 mm with quantity two
- **THEN** the parent's bill reports six parts and the occurrence is at x = 105 mm

#### Scenario: A rotated parent carries its child's local frame

- **WHEN** a placed sub-assembly has a rotated parent and a child with a translation and rotation of its own
- **THEN** the child's origin and axes follow the parent rotation and translation, including after the parent is saved and reopened or a changed child is reloaded

#### Scenario: Only a nested source file changes

- **WHEN** a leaf's quantity or placement changes on disk and the intermediate assembly file stays byte-for-byte unchanged
- **THEN** reloading the root link and reopening the root document produce the same updated bill and world placement

#### Scenario: A local placement override survives source geometry refresh

- **WHEN** `doc.place` moves a linked occurrence and reloading its source changes the definition geometry
- **THEN** the existing occurrence takes the refreshed geometry without losing the authored local placement
- **AND** saving and reopening the assembly preserves that placement

#### Scenario: A linked STEP product has instances at different angles

- **WHEN** two occurrences reference the same STEP product and only one occurrence's tilt changes
- **THEN** reloading or reopening preserves one definition, its total quantity and both world placements
- **AND** a declared occurrence without its placement relationship is refused before the session changes

#### Scenario: Link identity preserves a distinct member namespace

- **WHEN** a caller supplies a link definition containing the slash reserved for member identities
- **THEN** the command refuses it before modifying the document
- **AND** independently named links continue to save, reopen, and reload with separate membership and quantities

### Requirement: Circular geometry for associative diameter dimensions

A model-associated diameter SHALL report the diameter of a circular model edge in model units, independently of view foreshortening. Creation and remeasurement SHALL refuse an edge whose geometry cannot establish a circle. A failed command SHALL leave the sheet unchanged.

#### Scenario: A straight edge cannot supply a diameter

- **WHEN** a diameter annotation targets a straight edge on a box, or asks for an edge implicitly on a body with no circular edge
- **THEN** the command refuses the annotation and the sheet contains no such dimension

#### Scenario: A projected bore retains its model diameter

- **WHEN** a diameter annotation targets a circular bore edge of radius 4 mm
- **THEN** the sheet reports a diameter of 8 mm, including in an oblique view

### Requirement: A solid retains its material boundaries

A STEP solid with voids SHALL preserve the ownership and inward orientation of its cavity boundaries through rigid placement, replay and export. The part and assembly writers SHALL transfer each outer boundary with its own voids. An unowned inward shell SHALL fail before replacing an output file.

#### Scenario: A hollow block is placed in an assembly

- **WHEN** a block enclosing 1000 cubic millimetres with an 8 cubic millimetre internal void is saved, reopened and placed
- **THEN** the output transfers one valid solid with two shells and 992 cubic millimetres of material

#### Scenario: A complete spherical boundary uses vertex loops

- **WHEN** a complete spherical face is imported and exported
- **THEN** the writer retains a complete sphere without introducing a circular trim

### Requirement: A placed product retains its ancestry

STEP assembly transfer SHALL preserve the parent chain, local frames, shared definitions and world geometry of placed products through document replay. An assembly's own solid SHALL transfer alongside its children.

#### Scenario: Branches share a definition

- **WHEN** two instances of a cluster and their parent all place the same pin
- **THEN** the exported root and cluster refer to one pin definition, and three pins transfer at their evaluated positions

### Requirement: Edited circular openings retain clearance

After a direct surface edit the kernel SHALL reject a surviving circular opening on an affected planar face if its disk leaves the face or reaches any other trim within tolerance.

#### Scenario: Losing material between boundaries
- **WHEN** a hole grows to a side, moves outside the plate, meets another hole or loses clearance because a side moves inward
- **THEN** the command explains the lost clearance and preserves the previous document

#### Scenario: Keeping a thin web
- **WHEN** the edited rim stays inside the face and clear of every other trim by more than tolerance
- **THEN** a supported edit still produces the expected solid

### Requirement: Polar patch measurement and mesh agree

The kernel SHALL integrate a complete polar NURBS face over its full domain and join its mesh to the shared rim. A zero-area UV polygon alone SHALL NOT establish coverage.

#### Scenario: Moving a domed part
- **WHEN** a cylindrical part capped by a rational hemisphere with one circular boundary is rotated and translated
- **THEN** its volume and area still agree with the analytic solid within integration tolerance and the oriented mesh remains closed

#### Scenario: Other walks on the same patch
- **WHEN** the boundary follows an interior latitude, reverses partway or winds twice
- **THEN** it does not qualify as the complete outer rim

### Requirement: Rigid placement preserves the volume of a trimmed solid

The kernel SHALL keep a numerical trim's integration error independent of world translation. Signed contributions SHALL retain shell order and cavity orientation.

#### Scenario: Position a clipped free-form part
- **WHEN** a rational ball cut by a box leaves a spherical cap and that cap is placed by a rigid transform
- **THEN** the placed and original volumes agree within numerical precision and the cap still satisfies its analytic volume test

#### Scenario: Fillet or chamfer a tilted cylinder rim
- **WHEN** a blend joins two complete rims on a closed spline surface
- **THEN** its mesh closes against both neighbours, material is removed and rigid placement preserves volume

### Requirement: Both sides of a complete perpendicular bore section share its analytic circle

The kernel SHALL use the cutter radius for a complete circular intersection of a cylinder with a perpendicular plane, retaining restricted arc extents when the branch is partial.

#### Scenario: An asymmetric rounded plate is cut and raised
- **WHEN** a perpendicular cylindrical cutter pierces the rounded stock and the top cap is subsequently offset
- **THEN** the solid before and after the edit has the volume of the perforated section times the respective height
- **AND** an independent STEP reader observes the same volume and centroid for each solid

### Requirement: Preserve STEP product display names

The STEP assembly reader and writer SHALL preserve product display text independently of the definition identifier.

#### Scenario: A placed product has a non-ASCII name
- **WHEN** the source uses Part 21 hex escapes, punctuation or quoted apostrophes
- **THEN** the application reads the decoded name
- **AND** the output round-trips that name and keeps distinct definitions separate

### Requirement: STEP shell definitions have coherent winding

The STEP writer SHALL emit each closed shell with boundary walks consistent with its outward faces before an oriented cavity use reverses the shell. This SHALL hold for parts and occurrences.

#### Scenario: An enclosed box after placement

- **WHEN** a block with a centred box cavity is saved, reopened and placed
- **THEN** the underlying box loops bound positive signed volumes of 1000 and 8 cubic millimetres
- **AND** the placed solid contains 992 cubic millimetres of material

#### Scenario: A curved cavity in a rectangular block

- **WHEN** a block encloses a quarter torus
- **THEN** the outer shell has positive signed volume and the cavity retains the quarter turn

#### Scenario: An edge runs against its geometric curve

- **WHEN** a box uses reversed line geometry or a slot uses reversed semicircle geometry without changing the order of its edge vertices
- **THEN** the underlying shell retains its outward orientation
- **AND** the slot volume agrees with the design dimensions and the exported solid

### Requirement: Imported STEP part names are independent of their source directory

A STEP part import SHALL use the filename for its default label and retain the supplied path on its recorded operation. The default label SHALL preserve the extension and exclude parent directories.

#### Scenario: An imported part appears in an assembly

- **WHEN** identical parts with the same filename are imported from different directories, placed identically, saved and reopened
- **THEN** their bills and STEP assembly exports match
- **AND** the product label contains the filename without any source directory

### Requirement: Current assembly findings in the native inspector

The native inspector SHALL offer an explicit assembly check when a fit declaration is active. It SHALL display the result of the shared diagnostic command only for the checked document, revision and rollback position. A failed or unverified check SHALL NOT be shown as a clean result.

#### Scenario: A lid sits above its declared seat

- **WHEN** the user checks a lid 2 mm above a required zero clearance seat
- **THEN** the inspector reports the measured excess clearance even without a collision
- **AND** the user can continue editing the draft

#### Scenario: The active configuration changes

- **WHEN** a checked assembly changes configuration or another tab becomes active
- **THEN** the previous result is absent from the new view
- **AND** a new check on an interfering configuration reports overlap

#### Scenario: No measurement is available

- **WHEN** the partner of a declared fit is hidden
- **THEN** the inspector reports the missing pair without claiming success

#### Scenario: The rollback bar changes which bodies participate

- **WHEN** the user checks a seated pair and rolls forward to include an interfering body
- **THEN** the clean result disappears and checking again reports interference
- **AND** rolling back past the interfering body hides the previous interference result

#### Scenario: A recovered document has the same history position

- **WHEN** the user recovers a different assembly with the same revision and rollback position
- **THEN** the previous report disappears and checking again evaluates the recovered geometry
- **AND** a failed recovery keeps the current document and its report

### Requirement: Selection context for named body inputs

The inspector SHALL identify the selected feature and active configuration, highlight named inputs consumed by its source recipes, and keep other parameters editable. Selection SHALL leave the design and undo history unchanged.

#### Scenario: Select a configured instance of a cut shell
- **WHEN** a user selects a face of a nested instance
- **THEN** the inspector highlights the stock height and placements used by that instance path, excluding independent stock placement
- **AND** it distinguishes the base expression from the active value and stops tracing expressions replaced by a configuration
- **AND** selecting another body or clearing selection removes the previous highlights

#### Scenario: Mates constrain some components of a pose
- **WHEN** a selected child inherits motion through one or more mates
- **THEN** its inputs include the root placement, active offsets and child placement components consumed by the solution
- **AND** orientation-only paths exclude translation inputs, and selecting a parent excludes mates used only by its children

#### Scenario: A command generates several parts
- **WHEN** a user selects a generated member
- **THEN** its inputs follow the generating operation, any constrained seed and subsequent placement overrides
- **AND** selecting the original part excludes parameters used only by generated members

#### Scenario: A loft, sweep or extrusion reuses an edited section
- **WHEN** the selected body consumes another feature's outline
- **THEN** it includes effective dimensions, segment arcs, constraints and inherited datum inputs
- **AND** it excludes replaced fields, explicitly overridden frames, independent placement and depth of the source solid

#### Scenario: A construction plane locates a geometric stop
- **WHEN** the selected extrusion ends against another part
- **THEN** its inputs include the local stop geometry and construction datums referenced by name or ID
- **AND** moving the stop independently in the assembly leaves its placement unmarked

#### Scenario: A section reads projected vertices before the profile changes
- **WHEN** a loft consumes a projected profile and a later edit clears those projections
- **THEN** the selected loft retains the projected source inputs as of the loft command
- **AND** a later section retains the inputs of coordinates kept by a link-only edit but excludes those replaced by new points

### Requirement: Declared fits govern gap diagnostics

The document lint command SHALL evaluate each active fit against its placed pair. A measured gap outside the declared band SHALL produce a finding naming the pair, expected band and measured distance. A permitted positive clearance SHALL take precedence over a generic near-gap warning. Missing partners, unavailable distances and unknown interference SHALL remain unverified and SHALL prevent a clean result.

#### Scenario: A raised lid

- **WHEN** a seat declares zero gap and a lid is lifted 2 mm
- **THEN** lint reports the 2 mm mismatch, even though no volume overlaps

#### Scenario: The declared clearance is intentional

- **WHEN** the assembly measures the requested 0.125 mm clearance within tolerance
- **THEN** the pair emits no unintended near-gap warning

#### Scenario: A required partner is unavailable

- **WHEN** the pair cannot be measured or an endpoint has no evaluated placement
- **THEN** the result is unverified and the draft remains intact

#### Scenario: A definition has multiple placements

- **WHEN** a fit names two part definitions
- **THEN** it is measured on each visible pair of their instances and identifies the specific pair outside the band
- **AND** a fit naming an individual occurrence applies only to that occurrence

### Requirement: Unnamed STEP export covers evaluated standalone solids

With no explicit part ID, the public STEP command SHALL use all evaluated document members, independently of selection. A sole standalone part SHALL use a part root. Multiple standalone parts SHALL share an assembly root and retain their placements. An empty scope SHALL be refused.

#### Scenario: Export several independent solids

- **WHEN** a document contains multiple independent solids without occurrence records
- **THEN** STEP readback yields each member at its document placement exactly once

#### Scenario: Export one named part

- **WHEN** the caller names a standalone part in that document
- **THEN** the result is just that definition in local coordinates

### Requirement: Shells follow their evaluated solid inputs

A direct change to a source solid or its placement SHALL rebuild dependent shells and their occurrences before commit. The live shell, replay and reopened document SHALL agree on the boundary and persistent references. A collapsed cavity SHALL refuse the edit with a reason and preserve the prior document and undo history.

#### Scenario: A taller enclosure

- **WHEN** the 100 by 65 mm enclosure with a 2.5 mm wall grows from 30 to 38 mm with the bottom fixed through a direct edit or a parameter binding
- **THEN** the derived shell measures 44650 mm³ and its opening reference resolves after undo, redo, save and reopen

#### Scenario: The cavity no longer fits

- **WHEN** the thickness of the floor reaches or exceeds the full stock depth in a convex open box
- **THEN** the shell operation refuses the missing cavity and leaves the original stock intact

### Requirement: STEP directions encode orientation only

The STEP reader SHALL interpret finite nonzero DIRECTION ratios as a unit orientation, independent of positive ratio scale and document length unit. It SHALL preserve the sign and the separate VECTOR magnitude. It SHALL reject zero and non-finite directions before reporting geometry.

#### Scenario: Positive rescaling in an assembly

- **WHEN** a plane axis on a 20 by 10 by 10 mm plate and a rotated occurrence reference direction are positively rescaled
- **THEN** each occurrence keeps its placement, volume of 2000 mm³ and area of 1000 mm² through export in inches and import in millimetres

#### Scenario: A line has a signed oblique direction

- **WHEN** a generator uses a VECTOR of magnitude 3 with direction ratios (-3, 0, 4)
- **THEN** the line runs 3 length units along (-0.6, 0, 0.8)

#### Scenario: Invalid axis

- **WHEN** a DIRECTION has only zero components or contains a non-finite component
- **THEN** import reports a malformed direction

### Requirement: Core modeling crates compile cleanly to `wasm32-unknown-unknown`

`cadio-model`, `cadio-kernel`, and `cadio-design` SHALL compile cleanly for `--target wasm32-unknown-unknown` without windowing, GPU, or mandatory host-OS filesystem dependencies, enabling deterministic browser-side evaluation and interactive parameter-slider previews while preserving the native desktop shell as the primary workstation.

#### Scenario: Core crates pass offline wasm32 check

- **WHEN** `cargo check --target wasm32-unknown-unknown -p cadio-model -p cadio-kernel -p cadio-design --no-default-features` is executed
- **THEN** compilation succeeds with zero errors and zero `unsafe` blocks

### Requirement: Wave 2A workbenches preserve pure-Rust crate layering, wasm32 compilation, and GPU isolation

Wave 2A tracks SHALL preserve `docs/architecture.md` crate ownership: neutral schemas in `cadio-model`, exact algorithms (`thread`, `gear`, `sheet_metal`, `hlr`, `curvature_comb`) in `cadio-kernel`, DXF/SVG/PDF codecs in `cadio-exchange`, plugin-free `standard` and `sheet_metal` DSL in `cadio-design`, and `wgpu`/NSH rendering exclusively in `cadio-app`. Core crates SHALL stay `wasm32`-clean (`just wasm-check`), `unsafe`-free, `BTreeMap`/`BTreeSet`-only, and `<= 1,500` lines per file.

#### Scenario: All Wave 2A crates pass workspace architecture, layering, determinism, size, and wasm32 gates

- **WHEN** `just arch-check`, `just ui-layering`, `just deterministic-collections`, `just source-size`, `just test-layout`, and `just wasm-check` run after all four Wave 2A tracks land
- **THEN** every gate exits with status `0` and zero warnings or violations

#### Scenario: Core crate GPU leakage, non-deterministic maps, or file-size overrun is rejected by static gates

- **WHEN** a Wave 2A change introduces `wgpu` or host-windowing imports outside `cadio-app`, `HashMap`/`HashSet` in crate `src/`, host-only `std::fs` calls without feature gating in `cadio-model`/`cadio-kernel`/`cadio-design`, or a Rust file exceeding `1,500` lines
- **THEN** the corresponding static gate (`ui-layering`, `deterministic-collections`, `wasm-check`, or `source-size`) fails immediately before merge

### Requirement: Wave 2B kernel consolidation enforces single-assembler Booleans, R5 source-size health, and wasm32 compatibility

Wave 2B SHALL maintain `cadio-kernel::fuse` as the sole solid Boolean assembler (`#143`, `zone.rs` removed), keep every Rust file `<= 1,500` lines (`just source-size`) across cohesive non-overlapping submodules (`fuse/nbody/`, `ssi/nurbs_pair.rs`, `face_split/nurbs_trim.rs`, `blend/face_pair/`, `blend/setback/`, `loft/laws.rs`), preserve `BTreeMap`/`BTreeSet` K0 determinism and `unsafe_code = "deny"`, and pass `just wasm-check`.

#### Scenario: All Wave 2B kernel modules pass static, ratchet, wasm32, and kernel-eval gates

- **WHEN** `just arch-check`, `just source-size`, `just deterministic-collections`, `just ui-layering`, `just wasm-check`, and `just kernel-eval` run after Tracks 2B-1, 2B-2, and 2B-3 land
- **THEN** every gate passes with zero errors, zero files exceed `1,500` lines, and `crates/cadio-kernel/src/zone.rs` no longer exists

#### Scenario: Re-introducing a fallback Boolean assembler, non-deterministic map, or oversized file fails workspace gates

- **WHEN** a change adds `HashMap`/`HashSet` or `unsafe` in `cadio-kernel/src/`, breaks `wasm32-unknown-unknown` feature gating, or grows a kernel file past `1,500` lines
- **THEN** the workspace static gates (`deterministic-collections`, `wasm-check`, `source-size`, `clippy`) reject the change before merge

### Requirement: Wave 3A–3C tracks preserve crate layering, K0 determinism, wasm32 compatibility, GPU isolation, and source-size ratchets

Wave 3A–3C tracks SHALL preserve `docs/architecture.md` crate ownership (neutral schemas in `cadio-model`, solvers/TNP in `cadio-kernel`, host-neutral instancing/LOD in `cadio-viewer`, DSL in `cadio-design`, GPU/UI in `cadio-app`). Crate `src/` SHALL stay `BTreeMap`/`BTreeSet`-only, `unsafe`-free, `wasm32`-clean (`just wasm-check`), `<= 1,500` lines per file, and inside 6 app test suites.

#### Scenario: All Wave 3A–3C static, architecture, wasm32, and layout gates pass cleanly

- **WHEN** `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, and `just spec-check` run after Tracks 3A, 3B, and 3C land
- **THEN** every gate exits with status `0` and zero violations

#### Scenario: GPU leakage into cadio-viewer, non-deterministic maps, or file-size overruns fail static gates

- **WHEN** any Wave 3A–3C change introduces `wgpu` or NSH imports outside `cadio-app`, adds `HashMap`/`HashSet` in crate `src/`, introduces non-`wasm32` dependencies into `cadio-model`/`cadio-kernel`/`cadio-design`, adds a stray top-level test file under `crates/cadio-app/tests/`, or grows a Rust file past `1,500` lines
- **THEN** the corresponding static gate (`ui-layering`, `arch-check`, `deterministic-collections`, `wasm-check`, `test-layout`, or `source-size`) fails immediately before merge

### Requirement: Wave 3D–3E preserves provenance policy, core-crate platform isolation, zero unsafe, and source-size ratchets

Track 3D fixtures and generators SHALL obey `docs/provenance.md` (zero unlicensed third-party CAD models in Git). Track 3E SHALL confine `nsh-platform-windows` strictly to `crates/cadio-app/Cargo.toml` and forbid it in core crates via `scripts/check-rust-architecture.sh`. Both tracks SHALL preserve zero `unsafe`, `BTreeMap`/`BTreeSet` only, `just deny`, `just wasm-check`, and `<= 1,500` lines per `.rs` file.

#### Scenario: Architecture, dependency audit, layering, determinism, size, and wasm32 gates pass after Tracks 3D and 3E

- **WHEN** `just arch-check`, `just deny`, `just ui-layering`, `just deterministic-collections`, `just source-size`, `just test-layout`, `just wasm-check`, and `just spec-check` run with `nsh-platform-windows = "=0.10.1"` locked in `Cargo.lock` and all Track 3D/3E code present
- **THEN** every gate exits with status `0`, zero core crates depend directly or transitively on `nsh-platform-windows` or any GPU/windowing crate, and zero `unsafe` blocks exist in the Windows IPC or host layers

#### Scenario: Core-crate Windows dependency leakage, unsafe IPC, or repository-local synthetic STEP writes fail gates

- **WHEN** a change adds `nsh-platform-windows` to any core crate, introduces `unsafe` in `agent/transport.rs`, grows `step/assembly.rs`, `step/part21_shells.rs`, or `blend/stitch.rs` past `1,500` lines, or attempts to write generated dirty-STEP corpus files inside the repository root
- **THEN** `just arch-check`, Rust's `unsafe_code = "deny"` lint, `just source-size`, or `ensure_synthetic_outside_repo` rejects the change immediately

### Requirement: Wave 4A–4B tracks preserve crate layering, K0 determinism, wasm32 compatibility, zero unsafe, hot-file protection, and clean provenance

Tracks 4A and 4B SHALL preserve `docs/architecture.md` crate boundaries (schemas in `cadio-model`, algorithms in `cadio-kernel`, DSL in `cadio-design`, host UX in `cadio-app`) with zero new dependencies, zero `unsafe`, `BTreeMap`/`BTreeSet`-only `src/`, `wasm32` core compatibility (`just wasm-check`), `<= 1,500`-line files (`just source-size`), 6 app test suites, and clean `docs/provenance.md` authorship.

#### Scenario: All Wave 4A–4B static, architecture, wasm32, governance, and spec gates pass cleanly

- **WHEN** `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, `just governance-test`, and `just spec-check` run after Tracks 4A and 4B land
- **THEN** every gate exits with status `0` and zero warnings or violations

#### Scenario: Crate layering violations, non-deterministic collections, unsafe blocks, or hot-file growth past 1,500 lines fail gates immediately

- **WHEN** any Track 4A or 4B edit introduces windowing/GPU imports outside `cadio-app`, adds `HashMap`/`HashSet` or `unsafe` in crate `src/`, breaks `wasm32` compilation on `cadio-model`/`cadio-kernel`/`cadio-design`, adds a stray top-level test under `crates/cadio-app/tests/`, or grows any Rust file (including protected hotspots such as `session/mod.rs` at 1,499 lines or `document.rs` at 1,478 lines) beyond `1,500` lines
- **THEN** the corresponding static or build gate (`ui-layering`, `arch-check`, `deterministic-collections`, `clippy`, `wasm-check`, `test-layout`, or `source-size`) rejects the change before merge

### Requirement: Wave 4C–4D tracks preserve crate layering, zero-dependency cadio-viewer, zero unsafe/mmap, zero external BLAS, K0 determinism, wasm32 core compatibility, and source-size ratchets

Tracks 4C and 4D SHALL preserve `docs/architecture.md` crate boundaries (keeping `cadio-viewer` zero-dependency and GPU confined to `cadio-app`), zero `unsafe`/`mmap`, zero external BLAS, `BTreeMap`/`BTreeSet`-only `src/`, `wasm32` core compatibility (`just wasm-check`), `<= 1,500`-line files (`just source-size`), 6 app test suites, and clean `docs/provenance.md` authorship.

#### Scenario: All Wave 4C–4D static, architecture, wasm32, governance, and spec gates pass cleanly

- **WHEN** `just fmt-check`, `just source-size`, `just arch-check`, `just deterministic-collections`, `just ui-tokens`, `just ui-type`, `just ui-layering`, `just test-layout`, `just wasm-check`, `just governance-test`, and `just spec-check` run after Tracks 4C and 4D land
- **THEN** every gate exits with status `0` and zero warnings or violations

#### Scenario: Dependency creep on cadio-viewer, unsafe/mmap usage, non-deterministic collections, or hot-file overruns fail gates immediately

- **WHEN** any Track 4C or 4D edit adds a workspace or third-party dependency to `cadio-viewer`, introduces `unsafe` or `mmap`, adds `HashMap`/`HashSet` in crate `src/`, breaks `wasm32` compilation on `cadio-model`/`cadio-kernel`/`cadio-design`, adds a stray top-level test file under `crates/cadio-app/tests/`, or grows any Rust file (including protected hotspots such as `step_transfer.rs` at 1,500 lines, `session/mod.rs` at 1,499 lines, `rebuild_cache.rs` at 1,496 lines, or `step/assembly.rs` at 1,451 lines) past `1,500` lines
- **THEN** the corresponding static or build gate (`arch-check`, `deny`, `ui-layering`, `clippy`, `deterministic-collections`, `wasm-check`, `test-layout`, or `source-size`) rejects the change before merge
