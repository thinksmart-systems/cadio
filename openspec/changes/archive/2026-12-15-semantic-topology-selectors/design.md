# Design: Semantic Topology Selectors

## Ownership & Dependency Direction

- **`cadio-model::selector`**: Pure serializable AST types `FaceSelector`, `EdgeSelector`, `Axis`, `SurfaceKindFilter`, with `serde` + `schemars::JsonSchema` derives so command schemas and `# cadio-document 2` share one canonical representation.
- **`cadio-kernel::selector`**: Pure evaluation functions:
  - `select_faces(body: &Body, journal: Option<&TopologyJournal>, selector: &FaceSelector) -> Result<Vec<FaceId>, KernelError>`
  - `select_edges(body: &Body, journal: Option<&TopologyJournal>, selector: &EdgeSelector) -> Result<Vec<EdgeId>, KernelError>`
- **`cadio-design`**: Ergonomic builder API (`FaceQuery`, `EdgeQuery`) lowering directly to `cadio_model::selector::{FaceSelector, EdgeSelector}` and round-tripping through `lift_document`.
- **`cadio-app`**: Commands `doc.fillet`, `doc.chamfer`, `doc.shell`, and `doc.draft` accept `selector` in their typed parameter structs, resolving it against the live `Body` + `TopologyJournal` during evaluation.

## Exact B-Rep Evaluation Semantics

1. **Exact Analytic Normals & Convexity**:
   - Planar faces use their exact `Plane` normal adjusted by `Face::same_sense`.
   - Cylindrical faces classify `Bore` vs `Boss` using `same_sense` (inward material normal = `Bore`, outward = `Boss`) — zero tessellation heuristic.
   - Edge convexity (`Convex` / `Concave` / `Sharp { min_deg }`) is computed from the exact adjacent face normals at the edge midpoint and the oriented coedge tangent; edges with non-manifold valence (`!= 2`) or un-evaluable tangent degeneracy refuse explicitly rather than guessing.
2. **Lineage-Backed Selectors (`CreatedBy`, `SeamOf`)**:
   - `CreatedBy(feature_id)` queries `TopologyJournal` for surviving faces descended from `feature_id`.
   - `SeamOf(feature_id)` selects manifold edges shared between a face descended from `feature_id` and a face descended from a different feature (for example, the exact circular/elliptical rim created where a cylindrical cut meets a plate cap).
   - If `TopologyJournal` is unavailable or `feature_id` does not exist in the document, evaluation returns a structured refusal naming the missing feature ID.
3. **Determinism & Empty-Selection Guard**:
   - Output `Vec<FaceId>` / `Vec<EdgeId>` iterates `body.faces` / `body.edges` in deterministic `Vec` storage order (no `HashSet`/`HashMap` iteration).
   - Local operations receiving an empty selector match refuse with `empty_selection` rather than silently succeeding with an unchanged body.
