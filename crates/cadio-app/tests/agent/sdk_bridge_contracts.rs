use serde_json::json;

use super::command_contract_matrix::{ContractSpec, SeedKind, UndoContract};

pub(super) fn specs() -> Vec<ContractSpec> {
    vec![
        ContractSpec {
            id: "ui.sdk_snapshot",
            seed: SeedKind::Empty,
            undo: UndoContract::ReadOnly,
            valid_params: |_| json!({ "limit": 25 }),
            invalid_params: |_| json!({ "unknown": true }),
            expect_result_keys: &["mounted", "components"],
            result_check: Some(|r| r["components"].is_array() && r["mounted"].is_boolean()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.sdk_act",
            seed: SeedKind::Empty,
            undo: UndoContract::NaUiOrStaging,
            valid_params: |_| {
                json!({
                    "steps": [{ "ref": "c1", "action": "press" }]
                })
            },
            invalid_params: |_| json!({ "steps": [] }),
            expect_result_keys: &["mounted", "ok", "results"],
            result_check: Some(|r| r["results"].is_array() && r["ok"].is_boolean()),
            needs_allow_paths: false,
        },
    ]
}
