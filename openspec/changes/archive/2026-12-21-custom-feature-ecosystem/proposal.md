## Why

Cadio designs are already standard Rust crates (`cadio-design`) that lower to the canonical document program, making Cargo crates a natural distribution channel for reusable parametric features. Today, however, helper functions flatten immediately into anonymous low-level records: the feature tree cannot fold or suppress them as a single engineering intent, the inspector cannot render a typed parameter form for them, and agents cannot discover or re-parameterise them through a uniform schema.

## What Changes

- **Model contract (`cadio-model`)**: Define `CustomFeatureSchema`, `CustomFeatureParam`, `CustomFeatureParamKind`, and `CustomFeatureInstance` metadata persisted canonically in `# cadio-document 2` via `! custom_feature <id> <json>`. Lowered atomic commands remain ordinary `+` records, so any Cadio build can open, replay, diff, and export the geometry even without the authoring plugin installed.
- **Design SDK (`cadio-design`)**: Introduce the `CustomFeature` trait, `CustomFeatureRegistry`, and `Part::apply_custom_feature` so any Rust crate can declare a versioned custom feature with typed parameter/selector descriptors and lower it into a grouped custom feature instance. Ship built-in reference custom features (`counterbore_hole`, `mounting_boss`, `snap_cantilever`) to exercise the contract end to end.
- **Session & Agent surface (`cadio-app`)**: Register typed commands to list registered custom feature schemas (`doc.list_custom_features`), apply a custom feature (`doc.apply_custom_feature`), edit its parameters and regenerate its lowered records (`doc.edit_custom_feature`), and suppress/unsuppress the whole custom feature (`doc.set_custom_feature_suppressed`).
- **Desktop shell (`cadio-app` / `shell_nsh`)**: Fold member records belonging to a `CustomFeatureInstance` into a single expandable composite node in the feature tree, and auto-generate typed parameter editors in the Inspector from `CustomFeatureSchema`.

## Impact

- Affected specs: `document-program`, `design-source`, `agent-surface`
- Affected crates: `cadio-model`, `cadio-design`, `cadio-app`
- Architecture invariants preserved: zero dynamic linking (ADR 0022), zero windowing/GPU crates outside `cadio-app`, byte-identical serialization for documents without custom features, and protocol decoupling so future sandboxed execution backends (e.g. WASM) can plug into the same schema and document representation.
