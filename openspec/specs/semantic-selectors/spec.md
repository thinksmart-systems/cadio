# semantic-selectors Specification

## Purpose
Define deterministic semantic face and edge topology selectors evaluated over exact B-Rep geometry and `TopologyJournal` lineage across `cadio-model`, `cadio-kernel`, `cadio-design`, and `cadio-app` commands.

## Requirements

### Requirement: `cadio-kernel` SHALL evaluate semantic face and edge selectors deterministically over exact B-Rep topology

`cadio-kernel` SHALL provide `select_faces` and `select_edges` over composable `FaceSelector` and `EdgeSelector` predicates (directional, coordinate, analytic surface kind, bore/boss orientation, convexity/dihedral sharpness, and `TopologyJournal` lineage such as `CreatedBy` and `SeamOf`), returning entity IDs in deterministic body topology order.

#### Scenario: Vertical convex edges of a prism and bore seam edges of a cut plate resolve exactly

- **WHEN** `select_edges` runs `EdgeSelector::And(Vertical, Convex)` on a 20 x 10 x 4 box
- **THEN** it returns the exact 4 vertical outer edges in deterministic order on repeated calls
- **AND** when `select_edges` runs `EdgeSelector::SeamOf("bore")` on a plate cut by cylindrical feature `"bore"`, it returns the exact top and bottom rim edges of that bore
- **AND** `select_faces` with `FaceSelector::Bore` selects the cylindrical bore wall while `FaceSelector::Boss` does not

#### Scenario: Unsatisfiable or unknown lineage selectors refuse explicitly

- **WHEN** a modeling command receives a selector that matches zero entities or names a `FeatureId` absent from the document lineage
- **THEN** the command refuses with a structured error (`empty_selection` or `unknown_feature`) naming the selector
- **AND** the document revision remains unchanged

### Requirement: Modeling commands and `cadio-design` DSL SHALL accept semantic selectors without breaking raw ID addressing

`doc.fillet`, `doc.chamfer`, `doc.shell`, and `doc.draft` SHALL accept an optional `selector` parameter (mutually exclusive with explicit raw `edge_ids`/`face_ids`), and `cadio-design` SHALL provide typed fluent selector builders that lower to and lift from `# cadio-document 2` records while preserving Strict AST Ownership.

#### Scenario: Parametric resize preserves a semantic fillet across rebuilds

- **WHEN** a design applies `fillet` with `edges().vertical().convex()` to a parameterized box and the box width parameter is subsequently changed
- **THEN** the rebuilt document re-applies the fillet to the 4 vertical outer edges with zero manual entity ID updates and exact closed-form volume agreement

#### Scenario: Supplying both raw IDs and a selector is refused

- **WHEN** `doc.fillet` is called with both `edge_ids` and `selector` populated
- **THEN** it refuses with `invalid_params` before modifying the document
