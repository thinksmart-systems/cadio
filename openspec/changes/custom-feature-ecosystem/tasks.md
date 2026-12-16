## 1. Model Contract (`cadio-model`)

- [x] 1.1 Define `CustomFeatureSchema`, `CustomFeatureParam`, `CustomFeatureParamKind`, and `CustomFeatureInstance` in `crates/cadio-model/src/custom_feature.rs`.
- [x] 1.2 Persist `! custom_feature <id> <canonical_json>` in `Document::to_text` / `Document::parse`, preserving byte-identical output when empty, and cover round-trip/validation tests.

## 2. Design SDK & Reference Features (`cadio-design`)

- [x] 2.1 Implement `CustomFeature` trait, `CustomFeatureRegistry`, parameter validation, and `Part::apply_custom_feature` in `crates/cadio-design/src/custom_feature.rs`.
- [x] 2.2 Ship built-in reference custom features (`cadio.std/counterbore_hole`, `cadio.std/mounting_boss`, `cadio.std/snap_cantilever`) and unit/geometry tests verifying deterministic lowering and analytic volume checks.

## 3. Session & Agent Command Surface (`cadio-app`)

- [x] 3.1 Store `custom_features` on `Session`, preserve them across save/load/replay, and register `doc.list_custom_features`, `doc.apply_custom_feature`, `doc.edit_custom_feature`, and `doc.set_custom_feature_suppressed`.
- [x] 3.2 Add behavioral tests covering schema discovery, application, parameter re-evaluation, suppression, and plugin-absent replay portability.

## 4. Desktop Feature Tree & Inspector (`cadio-app` / `shell_nsh`)

- [x] 4.1 Fold custom feature member records into expandable composite rows in the feature tree.
- [x] 4.2 Render automatic typed parameter controls in the Inspector from `CustomFeatureSchema` and wire edits to `doc.edit_custom_feature`.
