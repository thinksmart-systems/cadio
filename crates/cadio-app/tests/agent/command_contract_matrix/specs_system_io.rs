use serde_json::json;

use super::{ContractSpec, SeedKind, UndoContract, bogus, empty};

pub(super) fn specs() -> Vec<ContractSpec> {
    use SeedKind::*;
    use UndoContract::*;
    vec![
        // ---- System & Observe ----
        ContractSpec {
            id: "system.press",
            seed: WithUiHandles,
            undo: ChannelOrDispatch,
            valid_params: |_| json!({ "name": "toolbar:doc.create_body" }),
            invalid_params: |_| json!({ "name": "furniture:spacer" }),
            expect_result_keys: &["name", "command", "result"],
            result_check: Some(|r| r["command"] == json!("doc.create_body")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "system.commands",
            seed: Empty,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["commands"],
            result_check: Some(|r| r["commands"].as_array().is_some_and(|a| !a.is_empty())),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.program",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["text", "digest", "records"],
            result_check: Some(|r| r["records"].as_u64() == Some(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.document",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["name", "unit", "source", "revision", "features"],
            result_check: Some(|r| r["features"].as_array().is_some_and(|a| a.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.ui",
            seed: SelectedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["theme", "projection", "grid", "display", "material"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.tabs",
            seed: Empty,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["active", "count", "tabs"],
            result_check: Some(|r| r["count"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.clash",
            seed: TwoBoxesThrough,
            undo: ReadOnly,
            valid_params: |_| json!({ "highlight": false }),
            invalid_params: |_| json!({ "a": "missing_body" }),
            expect_result_keys: &["clashes", "entities", "highlighted"],
            result_check: Some(|r| !r["clashes"].as_array().unwrap().is_empty()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.measure",
            seed: SelectedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &[
                "kind",
                "primary_label",
                "primary_value",
                "formatted",
                "unit",
                "details",
                "entities",
            ],
            result_check: Some(|r| r["entities"].as_array().is_some_and(|a| !a.is_empty())),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.handles",
            seed: WithUiHandles,
            undo: ReadOnly,
            valid_params: |_| json!({ "prefix": "toolbar:" }),
            invalid_params: bogus,
            expect_result_keys: &["handles"],
            result_check: Some(|r| r["handles"].as_array().is_some_and(|a| a.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.hlr_projection",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |_| json!({ "view": "iso" }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["view", "segment_count", "visible", "svg"],
            result_check: Some(|r| r["svg"].as_str().is_some_and(|s| s.contains("<svg"))),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.drawing_sheet",
            seed: HoledBox,
            undo: ReadOnly,
            valid_params: |_| json!({ "include_section": true }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["views", "linear_annotations", "title_block"],
            result_check: Some(|r| r["views"].as_array().is_some_and(|v| v.len() == 5)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.tangent_chain",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |c| json!({ "id": c.body_id, "seed_edge": 0 }),
            invalid_params: |c| json!({ "id": c.body_id, "seed_edge": 999 }),
            expect_result_keys: &["edges", "edge_ids"],
            result_check: Some(|r| !r["edges"].as_array().unwrap().is_empty()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.recognize_features",
            seed: HoledBox,
            undo: ReadOnly,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["holes", "total", "features"],
            result_check: Some(|r| r["holes"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.report",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["source", "bodies", "faces", "volume", "area"],
            result_check: Some(|r| {
                r["bodies"] == json!(1)
                    && r.get("claims").is_none()
                    && r.get("refusals").is_none()
                    && r.get("evidence").is_none()
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.capabilities",
            seed: Empty,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["evidence", "claims", "refusals"],
            result_check: Some(|r| {
                r["claims"].as_array().is_some_and(|c| !c.is_empty()) && r["refusals"].is_array()
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.topology",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |c| json!({ "body_id": c.body_id, "kind": "edges", "limit": 12 }),
            invalid_params: |_| json!({ "body_id": "no-such-body" }),
            expect_result_keys: &["body_id", "kind", "total", "offset", "truncated", "edges"],
            result_check: Some(|r| {
                r["total"] == json!(12)
                    && r["truncated"] == json!(false)
                    && r["edges"].as_array().is_some_and(|e| e.len() == 12)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.sketch",
            seed: ProfileBox,
            undo: ReadOnly,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_sketch" }),
            expect_result_keys: &["sketches"],
            result_check: Some(|r| r["sketches"].as_array().is_some_and(|s| s.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.bom",
            seed: WithAssemblyMates,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &[],
            result_check: Some(|r| r.as_array().is_some_and(|a| a.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.facts",
            seed: HoledBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["bodies"],
            result_check: Some(|r| {
                r["bodies"].as_array().is_some_and(|b| {
                    b.len() == 1
                        && b[0]["planes"].as_array().is_some_and(|p| !p.is_empty())
                        && b[0]["cylinders"].as_array().is_some_and(|c| c.len() == 1)
                })
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.lint",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: |_| json!({ "min_wall": -1.0 }),
            expect_result_keys: &["clean"],
            result_check: Some(|r| *r == json!({ "clean": true })),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.review_sheet",
            seed: TwoBoxesThrough,
            undo: ReadOnly,
            valid_params: |_| {
                json!({
                    "width": 64,
                    "height": 64,
                    "section": { "axis": "z", "offset": 0.0 }
                })
            },
            invalid_params: |_| json!({ "section": { "axis": "w", "offset": 0.0 } }),
            expect_result_keys: &[
                "sheet",
                "section",
                "backend",
                "revision",
                "body_count",
                "clash_count",
                "rule_failures",
                "refusals",
                "clean",
            ],
            result_check: Some(|r| {
                r["sheet"]["mime"] == json!("image/png")
                    && r["sheet"]["width"] == json!(64)
                    && r["sheet"]["height"] == json!(64)
                    && r["sheet"]["views"] == json!(["iso", "top", "front", "right"])
                    && r["section"]["axis"] == json!("z")
                    && r["body_count"] == json!(2)
                    && r["clash_count"].as_u64().is_some_and(|c| c >= 1)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.stress_estimate",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |c| {
                json!({
                    "body_id": c.body_id,
                    "fixed_faces": [c.neg_y_face_id],
                    "loads": [{ "face_id": c.pos_y_face_id, "force_n": [0.0, 100.0, 0.0] }],
                    "target_elements_per_axis": 2,
                })
            },
            invalid_params: |c| {
                json!({
                    "body_id": c.body_id,
                    "fixed_faces": [],
                    "loads": [{ "face_id": c.pos_y_face_id, "force_n": [0.0, 100.0, 0.0] }],
                })
            },
            expect_result_keys: &[
                "early_warning_only",
                "disclaimer",
                "body_id",
                "peak_von_mises_mpa",
                "max_displacement_mm",
                "safety_factor",
                "convergence",
                "mesh_stats",
                "heatmap_applied",
            ],
            result_check: Some(|r| {
                r["early_warning_only"] == json!(true)
                    && r["peak_von_mises_mpa"]
                        .as_f64()
                        .is_some_and(|v| v > 0.0 && v.is_finite())
                    && r["max_displacement_mm"]
                        .as_f64()
                        .is_some_and(|v| v > 0.0 && v.is_finite())
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.configurations",
            seed: WithParamsAndConfigs,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["active", "configurations"],
            result_check: Some(|r| r["configurations"].as_array().is_some_and(|c| c.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.parameters",
            seed: WithParamsAndConfigs,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["parameters", "bindings"],
            result_check: Some(|r| !r["parameters"].as_array().unwrap().is_empty()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.rust_dsl",
            seed: WithRustDsl,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["source", "complete", "part_entries"],
            result_check: Some(|r| r["complete"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.ast_ownership",
            seed: WithRustDsl,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["active", "entries"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.mates",
            seed: WithAssemblyMates,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["roots", "mates"],
            result_check: Some(|r| r["mates"].as_array().is_some_and(|m| m.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.assembly_dof",
            seed: WithAssemblyMates,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["dof", "rank", "residual", "status", "mate_count"],
            result_check: Some(|r| r["mate_count"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.assembly_constraints",
            seed: WithAssemblyMates,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &[
                "status",
                "total_dof",
                "jacobian_rank",
                "residual",
                "singular_values_summary",
                "redundant_mates",
                "conflicting_mates",
                "active_limits",
                "part_dofs",
                "flexible_occurrences",
            ],
            result_check: Some(|r| r["mate_count"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.brep_scope",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["features"],
            result_check: Some(|r| r["features"].is_array()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.kinematic_sweep",
            seed: WithAssemblyMates,
            undo: ReadOnly,
            valid_params: |c| {
                json!({
                    "target": c.second_id,
                    "waypoints": [[30.0, 0.0, 0.0], [35.0, 0.0, 0.0]],
                    "check_interference": true
                })
            },
            invalid_params: |_| {
                json!({
                    "target": "",
                    "waypoints": [[0.0, 0.0, 0.0]]
                })
            },
            expect_result_keys: &[
                "target",
                "converged",
                "max_residual",
                "has_clash",
                "waypoints",
            ],
            result_check: Some(|r| {
                r["waypoints"].is_array() && r["waypoints"].as_array().map(|w| w.len()) == Some(2)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.design",
            seed: WithDesignProject,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["parts", "header", "status", "findings"],
            result_check: None,
            needs_allow_paths: false,
        },
        // ---- View & Orient & Display ----
        ContractSpec {
            id: "view.fit",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["target", "distance", "yaw", "pitch", "projection"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.zoom_feature",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["target", "distance"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.orbit",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "yaw": 0.25, "pitch": 0.1 }),
            invalid_params: |_| json!({ "yaw": "not_a_number", "pitch": 0.1 }),
            expect_result_keys: &["yaw", "pitch"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.pan",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "dx": 10.0, "dy": -5.0 }),
            invalid_params: |_| json!({ "dx": "bad", "dy": 0.0 }),
            expect_result_keys: &["target"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.zoom",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "factor": 0.8 }),
            invalid_params: |_| json!({ "factor": "bad" }),
            expect_result_keys: &["distance"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.projection",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "projection": "orthographic" }),
            invalid_params: |_| json!({ "projection": "isometric_bogus" }),
            expect_result_keys: &["projection"],
            result_check: Some(|r| r["projection"] == json!("orthographic")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.normal_to",
            seed: SelectedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "index": 0 }),
            invalid_params: |c| json!({ "entity": c.body_id }),
            expect_result_keys: &["target", "distance"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.section",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "enabled": true, "axis": "z", "offset": 0.0 }),
            invalid_params: |_| json!({ "axis": "invalid_axis" }),
            expect_result_keys: &["enabled", "axis", "offset", "flip"],
            result_check: Some(|r| r["enabled"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.zebra",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| {
                json!({
                    "enabled": true,
                    "stripe_count": 16,
                    "orientation_deg": 15.0,
                    "axis": "view"
                })
            },
            invalid_params: |_| json!({ "stripe_count": 0 }),
            expect_result_keys: &["enabled", "stripe_count", "orientation_deg", "axis"],
            result_check: Some(|r| r["enabled"] == json!(true) && r["stripe_count"] == json!(16)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.curvature_comb",
            seed: BoxAndCylinder,
            undo: NaUiOrStaging,
            valid_params: |_| {
                json!({
                    "enabled": true,
                    "metric": "mean",
                    "scale": 10.0,
                    "samples": 24
                })
            },
            invalid_params: |_| json!({ "scale": 0.0 }),
            expect_result_keys: &[
                "enabled",
                "metric",
                "scale",
                "samples",
                "iso_curves",
                "strand_count",
                "quill_count",
            ],
            result_check: Some(|r| {
                r["enabled"] == json!(true)
                    && r["metric"] == json!("mean")
                    && r["non_zero_quill_count"].as_u64().unwrap_or(0) > 0
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.named",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "name": "iso" }),
            invalid_params: |_| json!({ "name": "mars" }),
            expect_result_keys: &["target", "distance", "yaw", "pitch"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.toggle_grid",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["grid"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.style",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "style": "wireframe" }),
            invalid_params: |_| json!({ "style": "neon" }),
            expect_result_keys: &["style", "pick_filter", "changed"],
            result_check: Some(|r| r["style"] == json!("wireframe")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.material",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "material": "aluminum" }),
            invalid_params: |_| json!({ "material": "unobtanium" }),
            expect_result_keys: &["material", "changed"],
            result_check: Some(|r| r["material"] == json!("aluminum")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.render_mode",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "mode": "studio_rt" }),
            invalid_params: |_| json!({ "mode": "raymarch_invalid" }),
            expect_result_keys: &["mode", "changed"],
            result_check: Some(|r| r["mode"] == json!("studio_rt")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.explode",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "factor": 25.0, "open": true }),
            invalid_params: |_| json!({ "factor": 250.0 }),
            expect_result_keys: &["factor", "open"],
            result_check: Some(|r| r["factor"] == json!(25.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.style_next",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["style", "pick_filter", "changed"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.capture",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |_| json!({ "width": 64, "height": 48 }),
            invalid_params: |_| json!({ "width": "wide" }),
            expect_result_keys: &["data", "mime", "width", "height"],
            result_check: Some(|r| r["mime"] == json!("image/png") && r["width"] == json!(64)),
            needs_allow_paths: false,
        },
        // ---- Selection ----
        ContractSpec {
            id: "select.hover",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "x": 100.0, "y": 100.0 }),
            invalid_params: |_| json!({ "x": "bad", "y": 0.0 }),
            expect_result_keys: &["filter", "picks"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.at",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "x": 100.0, "y": 100.0, "additive": false }),
            invalid_params: |_| json!({ "x": 0.0, "y": 0.0, "additive": "yes" }),
            expect_result_keys: &["filter", "picks"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.hover_entity",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id }),
            invalid_params: bogus,
            expect_result_keys: &["filter", "preselect", "picks"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.entity",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "additive": false }),
            invalid_params: bogus,
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["picks"].as_array().is_some_and(|p| p.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.next",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["picks"].as_array().is_some_and(|p| p.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.hover_face",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "index": 0 }),
            invalid_params: |_| json!({ "entity": 42, "index": 0 }),
            expect_result_keys: &["filter", "preselect"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.face",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "index": 0, "additive": false }),
            invalid_params: |_| json!({ "entity": "f1", "index": "bad" }),
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["picks"].as_array().is_some_and(|p| p.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.clear",
            seed: SelectedBox,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["picks"].as_array().is_some_and(Vec::is_empty)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.filter",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "filter": "edges" }),
            invalid_params: |_| json!({ "filter": "vertices_bad" }),
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["filter"] == json!("edges")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.box",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "x0": 0.0, "y0": 0.0, "x1": 640.0, "y1": 480.0, "mode": "crossing", "additive": false }),
            invalid_params: |_| json!({ "x0": "bad", "y0": 0.0, "x1": 10.0, "y1": 10.0 }),
            expect_result_keys: &["filter", "picks"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.box_mode",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "enabled": true }),
            invalid_params: |_| json!({ "enabled": "yes" }),
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        // ---- Pending Builder ----
        ContractSpec {
            id: "doc.begin_body",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "name": "box_preview" }),
            invalid_params: bogus,
            expect_result_keys: &["pending", "revision", "undo_depth"],
            result_check: Some(|r| r["pending"]["command"] == json!("doc.create_body")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.begin_cylinder",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"]["command"] == json!("doc.create_cylinder")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.begin",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "command": "doc.create_body", "params": { "width": 12.0 } }),
            invalid_params: |_| json!({ "command": "doc.invented", "params": {} }),
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"]["command"] == json!("doc.create_body")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_pending_param",
            seed: PendingBody,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "key": "width", "value": 15.0 }),
            invalid_params: |_| json!({ "key": "width", "value": 9999.0 }),
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"]["params"]["width"] == json!(15.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.preview_body_size",
            seed: PendingBody,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "size": 4.0 }),
            invalid_params: |_| json!({ "size": "big" }),
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"]["size"] == json!(4.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.commit_body",
            seed: PendingBody,
            undo: DocUndo,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["created", "revision", "undo_depth"],
            result_check: Some(|r| r["created"] == json!("f1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.cancel_body",
            seed: PendingBody,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"].is_null()),
            needs_allow_paths: false,
        },
        // ---- Document Lifecycle & File I/O ----
        ContractSpec {
            id: "doc.recent",
            seed: Empty,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["entries", "autosave"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.recover",
            seed: WithRecoveredAutosave,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "path": c.autosave_file.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing_autosave.cadio").display().to_string() }),
            expect_result_keys: &["path", "name", "dirty", "records"],
            result_check: Some(|r| r["records"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.discard_recovery",
            seed: Empty,
            undo: FileIoOrLifecycle,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["discarded"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.load_text",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "text": "# cadio-document 2\n! id doc\n! name doc\n! units mm\n+ h1 doc.create_body {\"width\":10.0,\"height\":10.0,\"below\":5.0,\"above\":5.0}\n"
                })
            },
            invalid_params: |_| json!({ "text": "" }),
            expect_result_keys: &["ran", "features"],
            result_check: Some(|r| r["ran"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.apply_rust_dsl",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "source": "use cadio_design::{Part, body_command};\npub fn p() -> Part { Part::new(\"p\").feature(\"b\", body_command(12.0, 8.0, 4.0, 4.0)).unwrap() }\n"
                })
            },
            invalid_params: |_| json!({ "source": "fn broken( { {" }),
            expect_result_keys: &["records", "parameters", "bindings", "revision", "features"],
            result_check: Some(|r| r["records"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.new",
            seed: Empty,
            undo: FileIoOrLifecycle,
            valid_params: |_| json!({ "unit": "mm", "discard": true }),
            invalid_params: |_| json!({ "unit": "furlong", "discard": true }),
            expect_result_keys: &["name", "dirty", "records"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.save",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "path": c.tmp.path("saved_out.cadio").display().to_string() }),
            invalid_params: |_| json!({ "path": "/etc/cadio-contract-escape.cadio" }),
            expect_result_keys: &["path", "name", "dirty", "records"],
            result_check: Some(|r| r["dirty"] == json!(false) && r["records"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.open",
            seed: WithSavedDoc,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "path": c.saved_doc.display().to_string(), "discard": true }),
            invalid_params: |c| json!({ "path": c.tmp.path("does_not_exist.cadio").display().to_string(), "discard": true }),
            expect_result_keys: &["path", "name", "dirty", "records"],
            result_check: Some(|r| r["records"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.patch",
            seed: WithSavedDoc,
            undo: ReadOnly,
            valid_params: |c| json!({ "path": c.patched_doc.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("no_patch.cadio").display().to_string() }),
            expect_result_keys: &["text", "digest", "base_digest", "changes", "drift"],
            result_check: Some(|r| r["drift"].as_array().is_some_and(Vec::is_empty)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.apply_patch",
            seed: WithSavedDoc,
            undo: DocUndo,
            valid_params: |c| json!({"path":c.patched_doc,"base_digest":c.review["base_digest"],"expected_digest":c.review["digest"]}),
            invalid_params: |c| json!({"path":c.patched_doc,"base_digest":"stale","expected_digest":c.review["digest"]}),
            expect_result_keys: &["path", "name", "dirty", "records"],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.compare",
            seed: WithSavedDoc,
            undo: ReadOnly,
            valid_params: |c| json!({ "path": c.patched_doc.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("no_cmp.cadio").display().to_string() }),
            expect_result_keys: &["added", "removed", "changed", "unchanged", "volumes"],
            result_check: None,
            needs_allow_paths: true,
        },
        // ---- Export & Import ----
        ContractSpec {
            id: "doc.export_stl",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.stl").display().to_string(), "binary": false }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.stl").display().to_string() }),
            expect_result_keys: &["path", "triangles", "id", "format"],
            result_check: Some(|r| r["triangles"].as_u64() == Some(12)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_step",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.step").display().to_string() }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.step").display().to_string() }),
            expect_result_keys: &["path", "faces", "id"],
            result_check: Some(|r| r["faces"] == json!(6)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_3mf",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.3mf").display().to_string() }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.3mf").display().to_string() }),
            expect_result_keys: &["path", "objects", "triangles", "bytes"],
            result_check: Some(|r| r["objects"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_gltf",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.glb").display().to_string() }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.glb").display().to_string() }),
            expect_result_keys: &["path", "objects", "triangles", "bytes", "format"],
            result_check: Some(|r| r["format"] == json!("glb")),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_dxf",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.dxf").display().to_string(), "view": "iso" }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.dxf").display().to_string() }),
            expect_result_keys: &["path", "view", "segments", "visible"],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_flat_pattern_dxf",
            seed: WithSheetMetal,
            undo: FileIoOrLifecycle,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "path": c.tmp.path("flat_pattern.dxf").display().to_string()
                })
            },
            invalid_params: |c| {
                json!({
                    "id": "missing",
                    "path": c.tmp.path("bad_flat_pattern.dxf").display().to_string()
                })
            },
            expect_result_keys: &[
                "id",
                "path",
                "flat_width_mm",
                "flat_height_mm",
                "bend_count",
                "relief_count",
                "layers",
                "bytes",
            ],
            result_check: Some(|r| {
                r["bend_count"] == json!(1) && r["bytes"].as_u64().unwrap_or(0) > 100
            }),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_svg",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.svg").display().to_string(), "view": "front" }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.svg").display().to_string() }),
            expect_result_keys: &["path", "view", "segments", "visible"],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_pdf",
            seed: HoledBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.pdf").display().to_string(), "include_section": true }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.pdf").display().to_string() }),
            expect_result_keys: &[
                "path",
                "bytes",
                "segments",
                "section_included",
                "title_block",
            ],
            result_check: Some(|r| r["bytes"].as_u64().unwrap_or(0) > 100),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.create_drawing_sheet",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "plate_sheet", "size": "a3" }),
            invalid_params: |_| json!({ "name": "   " }),
            expect_result_keys: &["name", "size_mm", "origin_mm", "views"],
            result_check: Some(|r| r["name"] == json!("plate_sheet") && r["views"] == json!([])),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.add_drawing_view",
            seed: WithDrawingSheet,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "sheet": "sheet1",
                    "view": "detail",
                    "kind": "detail",
                    "parent": "front",
                    "crop_center_mm": [0.0, 0.0],
                    "crop_radius_mm": 4.0,
                    "origin_mm": [160.0, 40.0],
                    "scale": 2.0,
                })
            },
            invalid_params: |_| json!({ "sheet": "missing_sheet", "view": "top" }),
            expect_result_keys: &["name", "size_mm", "origin_mm", "views"],
            result_check: Some(|r| {
                r["views"].as_array().is_some_and(|views| {
                    views
                        .iter()
                        .any(|view| view["name"] == json!("detail") && view["scale"] == json!(2.0))
                })
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.add_drawing_annotation",
            seed: WithDrawingSheet,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "sheet": "sheet1",
                    "view": "front",
                    "kind": "linear",
                    "body": c.body_id,
                    "entity_id": c.edge_id,
                    "start_mm": [-10.0, 0.0],
                    "end_mm": [10.0, 0.0],
                    "tolerance": "symmetric",
                    "plus_minus": 0.05,
                    "datums": ["A"],
                })
            },
            // The same straight edge can supply a linear dimension, but has no diameter.
            invalid_params: |c| {
                json!({
                    "sheet": "sheet1",
                    "view": "front",
                    "kind": "diameter",
                    "body": c.body_id,
                    "entity_id": c.edge_id,
                })
            },
            expect_result_keys: &[
                "sheet",
                "view",
                "index",
                "label",
                "value_mm",
                "tolerance",
                "datums",
                "body",
            ],
            result_check: Some(|r| {
                r["body"].as_str().is_some_and(|body| !body.is_empty())
                    && r["value_mm"].as_f64().is_some_and(|value| value > 0.0)
                    && r["datums"] == json!(["A"])
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.add_drawing_break",
            seed: WithDrawingSheet,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "sheet": "sheet1",
                    "view": "front",
                    "orientation": "horizontal",
                    "start_mm": -4.0,
                    "end_mm": 4.0,
                    "gap_mm": 2.0,
                    "style": "zigzag",
                })
            },
            invalid_params: |_| {
                json!({
                    "sheet": "sheet1",
                    "view": "front",
                    "orientation": "horizontal",
                    "start_mm": 4.0,
                    "end_mm": -4.0,
                    "gap_mm": 2.0,
                })
            },
            expect_result_keys: &[
                "sheet",
                "view",
                "orientation",
                "style",
                "start_mm",
                "end_mm",
                "gap_mm",
                "break_count",
                "shortened_width_mm",
                "shortened_height_mm",
            ],
            result_check: Some(|r| {
                r["break_count"] == json!(1)
                    && r["shortened_width_mm"]
                        .as_f64()
                        .is_some_and(|w| (w - 14.0).abs() < 1e-3)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.add_drawing_balloons",
            seed: WithDrawingSheet,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "sheet": "sheet1",
                    "view": "front",
                    "occurrences": [c.body_id],
                })
            },
            invalid_params: |_| {
                json!({
                    "sheet": "sheet1",
                    "view": "front",
                    "occurrences": ["missing_occurrence"],
                })
            },
            expect_result_keys: &["sheet", "view", "balloons"],
            result_check: Some(|r| {
                r["balloons"].as_array().is_some_and(|balloons| {
                    balloons.len() == 1 && balloons[0]["item_number"] == json!(1)
                })
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.export_drawing_sheet",
            seed: WithDrawingSheet,
            undo: FileIoOrLifecycle,
            valid_params: |c| {
                json!({
                    "sheet": "sheet1",
                    "path": c.tmp.path("sheet.dxf").display().to_string(),
                })
            },
            invalid_params: |c| {
                json!({
                    "sheet": "missing_sheet",
                    "path": c.tmp.path("bad.dxf").display().to_string(),
                })
            },
            expect_result_keys: &[
                "path",
                "format",
                "bytes",
                "views",
                "curves",
                "annotations",
                "callouts",
                "size_mm",
            ],
            result_check: Some(|r| {
                r["format"] == json!("dxf")
                    && r["bytes"].as_u64().unwrap_or(0) > 100
                    && r["views"] == json!(["front"])
            }),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.import_assembly",
            seed: Empty,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.step_assembly.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing_asm.step").display().to_string() }),
            expect_result_keys: &["instances", "created", "volume", "revision"],
            result_check: Some(|r| r["instances"].as_u64().unwrap_or(0) >= 1),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.import_subassembly",
            seed: WithSavedDoc,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.subassembly_file.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing_sub.cadio").display().to_string() }),
            expect_result_keys: &[
                "definitions",
                "occurrences",
                "created",
                "subassembly",
                "volume",
            ],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.link_component",
            seed: WithSavedDoc,
            undo: DocUndo,
            valid_params: |_| json!({ "path": "leaf.cadio", "definition": "leaf" }),
            // A link names a file inside the project; one that climbs out is what it may not name.
            invalid_params: |_| json!({ "path": "../outside.cadio", "definition": "leaf" }),
            expect_result_keys: &[
                "definition",
                "definitions",
                "occurrences",
                "created",
                "source",
                "parts",
            ],
            result_check: Some(|r| r["definition"] == json!("leaf")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.reload_links",
            seed: WithLinkedComponent,
            undo: DocUndo,
            valid_params: |_| json!({ "definition": "late" }),
            invalid_params: |_| json!({ "definition": "missing_link" }),
            expect_result_keys: &["reloaded", "unchanged", "failures", "rebinds"],
            result_check: Some(|r| {
                r["failures"].as_array().is_some_and(|a| a.is_empty())
                    && r["reloaded"].as_array().is_some_and(|a| a.len() == 1)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.import_step",
            seed: Empty,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.step_solid.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing.step").display().to_string() }),
            expect_result_keys: &["id", "name", "closed", "open_edges", "warnings"],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.import_dxf",
            seed: Empty,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.dxf_file.display().to_string(), "above": 4.0, "below": 4.0 }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing.dxf").display().to_string() }),
            expect_result_keys: &["ids", "profiles", "unit"],
            result_check: Some(|r| r["profiles"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.import_svg",
            seed: Empty,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.svg_file.display().to_string(), "above": 4.0, "below": 4.0 }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing.svg").display().to_string() }),
            expect_result_keys: &["ids", "profiles", "unit"],
            result_check: Some(|r| r["profiles"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.import_drawing",
            seed: Empty,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "path": c.dxf_file.display().to_string(),
                    "sheet_name": "imported_dxf"
                })
            },
            invalid_params: |c| json!({ "path": c.tmp.path("unsupported.dwg").display().to_string() }),
            expect_result_keys: &[
                "sheet",
                "path",
                "format",
                "size_mm",
                "layer_count",
                "entity_count",
                "dimension_count",
                "callout_count",
                "title_block",
                "report",
            ],
            result_check: Some(|r| {
                r["sheet"] == json!("imported_dxf") && r["entity_count"].as_u64().unwrap_or(0) >= 1
            }),
            needs_allow_paths: true,
        },
    ]
}
