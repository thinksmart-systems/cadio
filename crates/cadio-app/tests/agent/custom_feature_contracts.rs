use cadio_app::session::{Registry, Session, UiSnapshot};
use serde_json::json;

use super::command_contract_matrix::{ContractSpec, SeedKind, UndoContract};

const SAMPLE_DSL_PACKAGE: &str = r#"//! @cadio-feature
//! type_id: cadio.test/matrix_block
//! version: 1.0.0
//! display_name: Matrix Block
//! category: test
//! summary: Minimal open-source .rs DSL custom feature for contract matrix verification.
//!
//! @param width | Width | length | min=4 | max=100 | default=20 | unit=mm

#[param(range = 4.0..=100.0)]
const width: f64 = 20.0;

pub fn matrix_block() -> Part {
    Part::new("matrix_block").box_("body", mm(width), mm(12.0), mm(4.0), mm(4.0))
}
"#;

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
            expect_result_keys: &["features", "packages"],
            result_check: Some(|r| {
                let dsl_ids = [
                    "cadio.dsl/mounting_gusset",
                    "cadio.dsl/snap_fit_hook",
                    "cadio.dsl/vent_grille",
                    "cadio.dsl/bearing_boss",
                    "cadio.dsl/rib_web",
                    "cadio.dsl/cable_clip",
                    "cadio.dsl/mounting_lug",
                ];
                r["features"].as_array().is_some_and(|arr| !arr.is_empty())
                    && r["packages"].as_array().is_some_and(|arr| {
                        dsl_ids.iter().all(|id| {
                            arr.iter().any(|p| {
                                p["type_id"] == json!(id)
                                    && p["runtime"] == json!("dsl")
                                    && p["source"].as_str().is_some_and(|s| !s.is_empty())
                            })
                        }) && arr.iter().any(|p| p["runtime"] == json!("wasm"))
                    })
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.register_custom_feature",
            seed: SeedKind::Empty,
            undo: UndoContract::NaUiOrStaging,
            valid_params: |_| json!({ "source": SAMPLE_DSL_PACKAGE }),
            invalid_params: |_| json!({}),
            expect_result_keys: &["type_id", "version", "display_name", "runtime", "sha256"],
            result_check: Some(|r| {
                r["type_id"] == json!("cadio.test/matrix_block") && r["runtime"] == json!("dsl")
            }),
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
