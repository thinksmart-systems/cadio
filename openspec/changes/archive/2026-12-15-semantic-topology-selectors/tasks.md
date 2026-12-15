# Tasks: `semantic-topology-selectors`

## 1. Selector AST & Schema (`crates/cadio-model`)
- [x] Add `crates/cadio-model/src/selector.rs` with `FaceSelector`, `EdgeSelector`, `Axis`, and `SurfaceKindFilter` deriving `Serialize`, `Deserialize`, `JsonSchema`, `PartialEq`, and `Clone`.
- [x] Add round-trip JSON and `# cadio-document 2` serialization tests.

## 2. Exact B-Rep Evaluator (`crates/cadio-kernel`)
- [x] Implement `crates/cadio-kernel/src/selector.rs` evaluating `FaceSelector` and `EdgeSelector` against exact `Body` topology, analytic surfaces, edge dihedral convexity, and `TopologyJournal` lineage (`CreatedBy`, `SeamOf`).
- [x] Add deterministic unit tests on box, cylinder, bored plate, oblique-hole plate, and L-bracket verifying exact selected entity sets, byte-identical repeatability, and `Bore` vs `Boss` discrimination.
- [x] Add negative controls verifying empty selection refusal, unknown `feature_id` refusal, and explicit `KernelError::Unsupported` outside the analytic closure.

## 3. Fluent DSL & Command Wiring (`crates/cadio-design`, `crates/cadio-app`)
- [x] Add fluent `FaceQuery` / `EdgeQuery` builders in `cadio-design` and wire lowering/lifting so Rust DSL code (`part.fillet(edges().vertical().convex(), mm(2.0))`) round-trips cleanly.
- [x] Extend `doc.fillet`, `doc.chamfer`, `doc.shell`, and `doc.draft` command schemas in `cadio-app` to accept optional `selector` (mutually exclusive with explicit `edge_ids`/`face_ids`).
- [x] Add end-to-end tests in `crates/cadio-app/tests/modeling/` and `crates/cadio-app/tests/dsl/` proving that parametric resize of a box or plate keeps `edges().vertical()` and `edges().seam_of("bore")` fillets valid without re-querying raw IDs.

## 4. Verification
- [x] Run `just test-fast`, `just test-dsl`, `just test-agent`, and `just spec-check`.
