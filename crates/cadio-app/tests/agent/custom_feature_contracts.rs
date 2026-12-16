use cadio_app::session::{Registry, Session, UiSnapshot};
use serde_json::json;

use super::command_contract_matrix::{ContractSpec, SeedKind, UndoContract};

pub(super) fn seed(registry: &Registry, session: &mut Session) {
    let ui = UiSnapshot::default();
    let _ = registry.call(
        "doc.apply_custom_feature",
        json!({ "type_id": "cadio.std/mounting_boss", "id": "boss_seed", "params": {} }),
        session,
        &ui,
    );
}

pub(super) fn specs() -> Vec<ContractSpec> {
    vec![
        ContractSpec {
            id: "doc.list_custom_features",
            seed: SeedKind::Empty,
            undo: UndoContract::ReadOnly,
            valid_params: |_| json!({}),
            invalid_params: |_| json!({ "unknown": true }),
            expect_result_keys: &["features"],
            result_check: Some(|r| r["features"].as_array().is_some_and(|arr| !arr.is_empty())),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.apply_custom_feature",
            seed: SeedKind::Empty,
            undo: UndoContract::DocUndo,
            valid_params: |_| {
                json!({
                    "type_id": "cadio.std/mounting_boss",
                    "id": "boss_matrix",
                    "params": { "outer_diameter": 12.0, "inner_diameter": 5.0, "height": 10.0 }
                })
            },
            invalid_params: |_| json!({ "type_id": "missing.ns/unknown" }),
            expect_result_keys: &["id", "type_id", "version", "params", "member_records"],
            result_check: Some(|r| r["id"] == json!("boss_matrix")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.edit_custom_feature",
            seed: SeedKind::WithCustomFeature,
            undo: UndoContract::DocUndo,
            valid_params: |_| json!({ "id": "boss_seed", "params": { "height": 14.0 } }),
            invalid_params: |_| json!({ "id": "missing_cf", "params": { "height": 14.0 } }),
            expect_result_keys: &["id", "type_id", "params", "member_records"],
            result_check: Some(|r| r["params"]["height"] == json!(14.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_custom_feature_suppressed",
            seed: SeedKind::WithCustomFeature,
            undo: UndoContract::DocUndo,
            valid_params: |_| json!({ "id": "boss_seed", "suppressed": true }),
            invalid_params: |_| json!({ "id": "missing_cf", "suppressed": true }),
            expect_result_keys: &["id", "suppressed", "member_records"],
            result_check: Some(|r| r["suppressed"] == json!(true)),
            needs_allow_paths: false,
        },
    ]
}
