# Proposal: Semantic Topology Selectors (`semantic-topology-selectors`)

## Why

Today, addressing specific faces or edges in Cadio's modeling commands (`doc.fillet`, `doc.chamfer`, `doc.draft`, `doc.shell`, `doc.move_face`, `doc.offset_face`) and in `cadio-design` Rust DSL requires raw `EntityId` values, explicit geometric anchors, or rigid operation-specific shortcuts (like `doc.fillet_four`).

For both human DSL authors and AI agents, raw topology IDs are brittle across upstream edits and require extra inspection turns just to discover which edges are vertical, which rim borders the top face, or which seam edges were created by a previous boolean cut. Unlike mesh engines that approximate normals from tessellated triangles, Cadio already owns **exact analytic surfaces (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`)** and **`TopologyJournal` lineage** — making semantic selection both mathematically exact and TNP-resistant.

## What Changes

- **Long-term target vs. this deliverable**: Long-term, semantic selectors will power associative face-hosted sketches, assembly mates, and drawing annotations. This change delivers deterministic B-Rep `FaceSelector` and `EdgeSelector` evaluation in `cadio-model` / `cadio-kernel`, exposes fluent selector builders in `cadio-design`, and accepts optional `selector` parameters in edge/face local-operation commands (`doc.fillet`, `doc.chamfer`, `doc.shell`, `doc.draft`).
- **Deterministic B-Rep Selector Algebra (`cadio-model` + `cadio-kernel`)**:
  - `FaceSelector`: `All`, `Top` (`+Z`), `Bottom` (`-Z`), `Front` (`-Y`), `Back` (`+Y`), `Left` (`-X`), `Right` (`+X`), `Sides`, `MaxAxis(Axis)` / `MinAxis(Axis)`, `CoordGt(Axis, f64)` / `CoordLt(Axis, f64)`, `SurfaceKind(Plane|Cylinder|Cone|Sphere|Torus|Nurbs)`, `Bore` (inward-facing cylinder), `Boss` (outward-facing cylinder), `CreatedBy(FeatureId)` (via `TopologyJournal`), plus boolean combinators `And`, `Or`, `Not`.
  - `EdgeSelector`: `All`, `Vertical`, `Horizontal`, `TopRim`, `BottomRim`, `OuterRim`, `Convex`, `Concave`, `Sharp { min_deg }`, `SeamOf(FeatureId)` (intersection seam edges introduced by a named feature/boolean), `OnFaces(FaceSelector)`, `Between(FaceSelector, FaceSelector)`, plus `And`, `Or`, `Not`.
  - **Explicit closure & determinism**: Evaluation returns `Vec<EntityId>` in canonical body-topology order (never hash-ordered). An empty match returns a structured refusal (`empty_selection`) naming the selector rather than silently succeeding as a no-op; unsupported free-form dihedral classification outside the analytic closure returns `KernelError::Unsupported` by name.
- **Typed Rust DSL & Command Integration (`cadio-design` + `cadio-app`)**:
  - Fluent DSL builders (`edges().vertical().convex()`, `edges().seam_of("bore")`, `faces().top()`) that serialize deterministically into `# cadio-document 2` records and preserve Strict AST Ownership.
  - Optional `selector` field on `doc.fillet`, `doc.chamfer`, `doc.shell`, and `doc.draft` (mutually exclusive with explicit raw `edge_ids` / `face_ids`; supplying both refuses with `invalid_params`).

## Impact

- New spec capability `semantic-selectors` under `openspec/specs/`.
- Pure-Rust additions in `cadio-model` (selector AST types), `cadio-kernel` (exact B-Rep selector evaluator), `cadio-design` (fluent DSL builders + lowering/lifting), and `cadio-app` (command parameter schemas).
- Preserves strict crate dependency direction and `unsafe_code = "deny"`.
