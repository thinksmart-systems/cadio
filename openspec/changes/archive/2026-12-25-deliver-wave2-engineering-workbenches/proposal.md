# Proposal: Wave 2A — Engineering Workbenches, Fabrication Deliverables, and Viewport Surface Diagnostics

## Why

Cadio's verified baseline delivers deterministic pure-Rust B-Rep/NURBS solid modeling, associative assemblies, exact HLR engineering drawings, fabrication DFM rules, structural weldments, and real-time `wgpu` rendering. However, everyday mechanical product design and shop-floor release still hit four high-frequency friction points:

1. **Standard Hardware & Mechanical Components**: Engineers currently hand-author fasteners, helical threads, involute gears, bearings, and extruded framing profiles (or rely on minimal prototype helpers in `cadio-design::stdlib` that omit true helical threads, nuts, involute gear flanks, and ISO dimension tables). Providing a built-in, typed, deterministic `cadio-design::standard` library eliminates repetitive boilerplate in Rust DSL without introducing a plugin host or runtime sandboxing complexity.
2. **Sheet Metal Fabrication**: Enclosures, brackets, and chassis panels fabricated on press brakes and laser/waterjet cutters require bend-allowance modeling (K-factor / bend allowance / bend deduction), corner bend relief cuts, bend tables, and exact layered 2D flat-pattern DXF output (`OUTER_CUT`, `BEND_UP`, `BEND_DOWN`) rather than manually unfolding thin-walled prisms.
3. **Workshop Drawing Readiness**: Assembly drawings already project orthographic, isometric, section, detail, and auxiliary views with associative dimensions and weld symbols, but lack associative **BOM callout balloons** synchronized with `observe.bom` and **orthographic Break Views** for long shafts, beams, and aluminum extrusions where true unshortened B-Rep dimensions must remain exact.
4. **Real-Time Surface Quality Interrogation**: Free-form sweeps, lofts, blends, and revolved housings require immediate visual verification of G0/G1/G2 continuity and inflection points in the 3D viewport via real-time **Zebra reflection stripes** and **Curvature Combs** derived from exact `SurfaceEval` derivatives rather than offline mesh inspection.

## What Changes

This change delivers four independent, parallelizable Wave 2A tracks across `cadio-model`, `cadio-kernel`, `cadio-exchange`, `cadio-design`, and `cadio-app`:

- **Track 2A-1 — Built-In Standard Parts & Engineering Feature Library (`cadio-design` + `cadio-kernel`)**:
  - Introduce typed, deterministic `cadio-design::standard` builders for ISO metric fasteners (hex bolts per ISO 4014/4017, socket-head cap screws per ISO 4762, hex nuts per ISO 4032, flat washers per ISO 7089), true helical thread geometry (`cadio_kernel::thread`: exact swept/revolved helical profiles with configurable nominal diameter, pitch, length, and lead-in/lead-out runout, plus a schematic cosmetic cylindrical option), involute spur and helical gears (`cadio_kernel::gear`: exact involute flank curves, root fillets, backlash, profile shift, bore and keyway), rolling bearings (deep-groove ball and cylindrical roller profiles), and standard aluminum T-slot extrusions (2020/3030/4040 series).
  - Expose all builders natively in Rust DSL (`eval_rust_dsl`) and fluent `cadio-design` APIs without requiring an external plugin runtime, while retaining backward compatibility for existing `cadio-design::stdlib` entry points.

- **Track 2A-2 — Sheet Metal MVP (`cadio-model` + `cadio-kernel` + `cadio-design` + `cadio-exchange` + `cadio-app`)**:
  - Add pure-Rust sheet metal B-Rep modeling and flat-pattern unfolding in `cadio-kernel::sheet_metal`: constant-thickness base flange, edge bend flange parameterized by bend angle, flange length, inside bend radius, and neutral-axis K-factor (computing exact bend allowance $BA$ and bend deduction $BD$), corner bend relief cuts (`Rectangular`, `Obround`, `Tear`), deterministic bend-table extraction, and exact 2D flat-pattern unfolding.
  - Add `.cadio` document commands (`doc.sheet_base_flange`, `doc.sheet_edge_flange`, `doc.sheet_corner_relief`), declarative `cadio-design::sheet_metal` Rust DSL builders, read-only bend-table inspection (`observe.sheet_metal`), and layered 2D flat-pattern DXF R12 export (`cadio-exchange::dxf`, `doc.export_flat_pattern_dxf`) emitting distinct `OUTER_CUT`, `BEND_UP`, `BEND_DOWN`, and `RELIEF_CUT` layers.

- **Track 2A-3 — Workshop Drawing Polish: Assembly BOM Balloons & Orthographic Break Views (`cadio-model` + `cadio-kernel` + `cadio-exchange` + `cadio-app`)**:
  - Extend `cadio-model::drawing` with associative `BomBalloon` annotations (linked to occurrence/definition identity and synchronized with `observe.bom` item numbers) and `BreakViewSpec` intervals (`Horizontal` / `Vertical`, `Zigzag` / `SCurve` break lines) on orthographic `DrawingViewSpec` views.
  - Implement deterministic visible-occurrence anchoring and collision-free balloon layout (`cadio-kernel::hlr::balloon`) and orthographic view-shortening projection (`cadio-kernel::hlr::break_view`) that collapses removed span intervals while keeping associative B-Rep dimension values equal to true unshortened 3D geometry.
  - Render BOM balloons and break views identically across the interactive 2D drawing workbench (`cadio-app`) and SVG 1.1, Vector PDF 1.4, and DXF R12 exports (`cadio-exchange`).

- **Track 2A-4 — Viewport Surface Quality Diagnostics (`cadio-kernel` + `cadio-app`)**:
  - Add exact B-Rep edge and surface curvature comb sampling (`cadio-kernel::curvature_comb`) computed directly from `SurfaceEval::curvature` (Gaussian, mean, and principal curvatures) and curve second derivatives (`evaluate_curve_d2`).
  - Add a real-time `wgpu` Zebra reflection-stripe shader pass (`cadio-app/src/gpu/zebra.rs`, `zebra.wgsl`) with configurable stripe count, orientation angle, and reflection axis (world-locked or view-locked), plus a 3D Curvature Comb line/envelope overlay pass (`cadio-app/src/gpu/curvature_comb.rs`), toggleable via view style / command surface (`view.zebra`, `view.curvature_comb`) and desktop controls without mutating document revision or undo history.

### Long-Term Target vs. This Deliverable

- **Long-term target**: Full vertical manufacturing workbenches (multi-stage progressive sheet metal with hems, jogs, lofted bends, forming tools, and springback; complete ISO/ASME/GB semantic GD&T/MBD/PMI and drawing import; sandboxed Rust/Wasm custom feature marketplace; Class-A G3 surface fairing and variational highlight-line editing).
- **This change's deliverable**: Deterministic, closed-form-verified MVP closures for (1) built-in `cadio-design::standard` parametric mechanical parts with exact helical threads and involute gears, (2) planar-flange + cylindrical-bend Sheet Metal with K-factor unfolding and layered fabrication DXF export, (3) associative assembly BOM balloons and single/multi-gap orthographic Break Views across interactive 2D view and SVG/PDF/DXF, and (4) display-only `wgpu` Zebra stripe and exact `SurfaceEval` Curvature Comb viewport diagnostics. Hems, jogs, lofted sheet metal bends, forming tools, non-developable unfolding, full GD&T PMI import, and custom Wasm plugin hosts remain explicitly out of scope and refused by name where invoked.

## Capabilities

### New Capabilities

None — this change extends Cadio's existing core engineering specifications with scoped Wave 2A requirements.

### Modified Capabilities

- `design-source`: Add requirements for the built-in `cadio-design::standard` parametric standard-parts and engineering-feature library (ISO fasteners, helical threads, involute gears, rolling bearings, T-slot extrusions) and declarative `SheetMetal` Rust DSL builders with rule/export integration.
- `cad-kernel`: Add requirements for exact helical thread and involute spur/helical gear B-Rep construction, constant-thickness Sheet Metal B-Rep modeling and exact flat-pattern unfolding with closed-form bend allowance verification, HLR orthographic Break View shortening and collision-free BOM balloon layout, and exact `SurfaceEval`-backed curvature comb sampling.
- `document-program`: Add requirements for Sheet Metal commands, read-only `observe.sheet_metal` bend-table queries, layered flat-pattern DXF R12 export, and persisted associative BOM balloons and Break Views synchronized with `observe.bom` and SVG/PDF/DXF sheet exports.
- `cad-desktop-shell`: Add requirements for interactive 2D drawing workbench rendering of BOM balloons and Break Views and real-time `wgpu` Zebra reflection-stripe and Curvature Comb viewport diagnostics that never mutate document revision.
- `cadio-architecture`: Add cross-crate ownership, pure-Rust `wasm32` compilation preservation, and GPU-isolation invariants for Wave 2A workbenches and diagnostics.

## Impact

- **Affected specs**:
  - `openspec/specs/design-source/spec.md`
  - `openspec/specs/cad-kernel/spec.md`
  - `openspec/specs/document-program/spec.md`
  - `openspec/specs/cad-desktop-shell/spec.md`
  - `openspec/specs/cadio-architecture/spec.md`
- **Affected crates & non-overlapping track ownership**:
  - **Track 2A-1**: `crates/cadio-kernel/src/{thread,gear}/`, `crates/cadio-design/src/standard/` (and additive eval hooks in `crates/cadio-design/src/eval/standard_methods.rs`).
  - **Track 2A-2**: `crates/cadio-model/src/{sheet_metal.rs,commands/sheet_metal.rs}`, `crates/cadio-kernel/src/sheet_metal/`, `crates/cadio-design/src/sheet_metal.rs`, `crates/cadio-exchange/src/dxf/flat_pattern.rs`, `crates/cadio-app/src/session/{sheet_metal.rs,builtin/sheet_metal.rs}`.
  - **Track 2A-3**: `crates/cadio-model/src/drawing/{balloon.rs,break_view.rs}` (or additive types in `drawing.rs` split), `crates/cadio-kernel/src/hlr/{balloon.rs,break_view.rs}`, `crates/cadio-exchange/src/{svg,pdf,dxf}/` balloon & break render helpers, `crates/cadio-app/src/session/drawing.rs` & `shell_nsh/drawing.rs`.
  - **Track 2A-4**: `crates/cadio-kernel/src/curvature_comb.rs`, `crates/cadio-app/src/session/surface_diagnostics.rs`, `crates/cadio-app/src/session/builtin/view_diagnostics.rs`, `crates/cadio-app/src/gpu/{zebra.rs,zebra.wgsl,curvature_comb.rs}`, `crates/cadio-app/src/shell_nsh/viewport/surface_diagnostics.rs`.
- **Dependencies & provenance**: Zero new third-party dependencies required; pure safe Rust (`unsafe_code = "deny"`), deterministic `BTreeMap`/`BTreeSet` collections only, all Rust files `<= 1,500` lines, `just wasm-check` preserved for core crates, and 100% independent authorship under `docs/provenance.md`.
