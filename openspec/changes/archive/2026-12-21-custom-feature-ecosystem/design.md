## Context

ADR 0022 establishes that a Cadio design is a Rust crate whose features lower to the canonical document program (`cadio-model::Document`), with no dynamic linking. Because Rust already provides a type system, unit safety, package registry (Cargo), and testing, Cadio does not need a bespoke scripting language to support a custom feature plugin ecosystem. What is missing is the thin contract connecting a Rust custom feature implementation to document identity, agent discovery, feature tree grouping, and automatic Inspector forms.

## Decisions

### 1. Persist intent alongside lowered records (`! custom_feature`)

A custom feature instance is persisted in `cadio-model::Document` as:

```text
! custom_feature <instance_id> {"display_name":"...","member_records":["..."],"params":{...},"suppressed":false,"type_id":"...","version":"..."}
```

- Lowered atomic commands remain ordinary `+ <record_id> <command> <params>` records in `Document::program`.
- **Portability**: A document opened on a machine without the custom feature crate still replays, validates, diffs, and exports identical geometry from the lowered `+` records.
- **Re-parameterisation**: When the custom feature's `type_id` is registered, editing its parameters re-runs the custom feature implementation to regenerate its member records in place while preserving the instance identity.
- **Backwards compatibility**: Documents with `custom_features.is_empty()` produce byte-identical canonical text to schema 2 today.

### 2. Schema-driven parameters and selector slots

`CustomFeatureSchema` lives in `cadio-model` (pure data, `serde` + `schemars` friendly, zero UI/GPU deps) and describes:
- `type_id`: namespaced identifier (e.g. `cadio.std/counterbore_hole`)
- `version`: semver string
- `display_name`, `category`, `summary`
- `params: Vec<CustomFeatureParam>` where each parameter declares `name`, `label`, `kind` (`Length`, `Angle`, `Number`, `Integer`, `Bool`, `Enum { options }`, `String`, `FaceSelector`, `EdgeSelector`, `BodyRef`), `default`, optional `min`/`max`, and `description`.

Both the Agent surface and the desktop Inspector consume `CustomFeatureSchema` directly—no per-feature UI boilerplate is required.

### 3. Rust trait in `cadio-design`, protocol-decoupled for future sandboxes

`cadio-design::custom_feature::CustomFeature` is a plain Rust trait (`schema(&self) -> CustomFeatureSchema`, `apply(&self, instance_id, params, part: &mut Part) -> Result<(), CustomFeatureError>`). External Cargo crates implement this trait and register their features into a `CustomFeatureRegistry`. Because the boundary between host and feature is purely `(CustomFeatureSchema, serde_json::Value) -> lowered Document records`, a future WASM or subprocess backend can implement the exact same protocol without changing `cadio-model` or `shell_nsh`.

### 4. Feature tree folding & Inspector auto-form

`shell_nsh` groups features whose IDs appear in a `CustomFeatureInstance::member_records` under a collapsible parent row representing the custom feature instance. Selecting that row opens an auto-generated Inspector form built from `CustomFeatureSchema` (or a read-only parameter view if the plugin is not loaded in this session), committing edits through `doc.edit_custom_feature`.

## Risks / Trade-offs

- **Re-evaluating a custom feature in the middle of history**: Regenerating member records replaces the previous member records while keeping the instance's position in the program; downstream references targeting stable semantic selectors or unaffected bodies survive cleanly, while broken references surface standard rebuild diagnostics.
- **Scope control**: Phase 1–4 delivers the complete vertical slice (model, SDK, built-in reference features, session/agent commands, feature tree + Inspector). Interactive viewport pick-slot mode and bidirectional `lift.rs` write-back for arbitrary external crates remain clean follow-up increments.
