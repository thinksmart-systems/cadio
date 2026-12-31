use serde_json::json;

use super::{ContractSpec, SeedKind, UndoContract, bogus, empty, flat_patch_spec, line_curve_spec};

pub(super) fn specs() -> Vec<ContractSpec> {
    use SeedKind::*;
    use UndoContract::*;
    vec![
        // ---- Solid Construction & Modeling ----
        ContractSpec {
            id: "doc.create_cylinder",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "radius": 5.0, "height": 10.0 }),
            invalid_params: |_| json!({ "radius": -2.0, "height": 10.0 }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| r["id"] == json!("f1") && r["volume"].as_f64().unwrap() > 100.0),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.torus",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "major_radius": 7.0, "minor_radius": 2.5 }),
            invalid_params: |_| json!({ "major_radius": 2.0, "minor_radius": 5.0 }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| {
                r["id"] == json!("f1")
                    && (r["volume"].as_f64().unwrap()
                        - 2.0 * std::f64::consts::PI * std::f64::consts::PI * 7.0 * 2.5 * 2.5)
                        .abs()
                        < 1e-6
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_slot",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "length": 30.0, "width": 8.0, "height": 10.0 }),
            invalid_params: |_| json!({ "length": 4.0, "width": 10.0, "height": 10.0 }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| r["id"] == json!("f1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_profile",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]], "below": 3.0, "above": 3.0 }),
            invalid_params: |_| json!({ "points": [[0.0, 0.0], [1.0, 0.0]] }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| r["id"] == json!("f1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.revolve",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "inner": 2.0, "outer": 5.0, "height": 6.0, "axis": "z", "angle": 360.0 }),
            invalid_params: |_| json!({ "inner": 8.0, "outer": 5.0, "height": 6.0 }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| r["id"] == json!("f1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_body",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            invalid_params: |_| json!({ "width": -5.0, "height": 10.0 }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| {
                r["id"] == json!("f1") && (r["volume"].as_f64().unwrap() - 2000.0).abs() < 1e-4
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fixture_add_body",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "fixture_box" }),
            invalid_params: bogus,
            expect_result_keys: &["created", "revision"],
            result_check: Some(|r| r["created"] == json!(["f1"])),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.sweep",
            seed: TwoProfilesLoft,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "on": c.body_id,
                    "spine": { "kind": "line", "start": [0.0, 0.0, 0.0], "end": [0.0, 0.0, 15.0] }
                })
            },
            invalid_params: |_| json!({ "on": "missing_profile" }),
            expect_result_keys: &["id", "name", "volume"],
            result_check: Some(|r| r["volume"].as_f64().unwrap_or(0.0) > 100.0),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.loft",
            seed: TwoProfilesLoft,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "sections": [{ "feature": c.body_id }, { "feature": c.second_id }]
                })
            },
            invalid_params: |c| json!({ "sections": [{ "feature": c.body_id }] }),
            expect_result_keys: &["id", "name", "volume"],
            result_check: Some(|r| r["volume"].as_f64().unwrap_or(0.0) > 100.0),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.extrude_to_limit",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "points": [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
                    "limit": "offset",
                    "offset": 10.0,
                    "thickness": 1.0
                })
            },
            invalid_params: |_| {
                json!({
                    "points": [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
                    "limit": "next",
                    "target": ""
                })
            },
            expect_result_keys: &["id", "name", "volume"],
            result_check: Some(|r| r["volume"].as_f64().unwrap_or(0.0) > 100.0),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_datum_plane",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "dp1", "plane": "xy", "offset": 10.0 }),
            invalid_params: |_| json!({ "name": "", "plane": "xy", "offset": 10.0 }),
            expect_result_keys: &["id", "name", "datum"],
            result_check: Some(|r| r["datum"]["kind"] == json!("plane")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_datum_axis",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "ax1", "origin": [0.0, 0.0, 0.0], "direction": [0.0, 0.0, 1.0] }),
            invalid_params: |_| json!({ "name": "ax_bad", "origin": [0.0, 0.0, 0.0], "direction": [0.0, 0.0, 0.0] }),
            expect_result_keys: &["id", "name", "datum"],
            result_check: Some(|r| r["datum"]["kind"] == json!("axis")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_feature",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "id": "missing_or_fixture", "size": 2.0 }), // overridden below
            invalid_params: |_| json!({ "id": "missing_feature", "size": 2.0 }),
            expect_result_keys: &["id", "size"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.cut_hole",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "radius": 3.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "radius": 200.0 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"] == json!(7)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.union_rod",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "radius": 2.5, "reach": 4.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "radius": -1.0, "reach": 4.0 }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "radius": 1.5 }),
            invalid_params: |c| json!({ "id": c.body_id, "radius": 50.0 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap() > 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.chamfer",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "edge_ids": [c.edge_id], "distance": 1.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "edges": [], "distance": 1.0 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap() > 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_variable",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "edge_id": c.edge_id, "r0": 0.6, "r1": 1.4 }),
            invalid_params: |c| json!({ "id": c.body_id, "edge_id": 999999, "r0": 0.6, "r1": 1.4 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap() > 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_tritangent",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face_a": c.neg_y_face_id,
                    "face_b": c.pos_y_face_id,
                    "face_c_remove": c.pos_x_face_id
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face_a": c.neg_y_face_id,
                    "face_b": c.neg_y_face_id,
                    "face_c_remove": c.pos_x_face_id
                })
            },
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap_or(0) >= 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_face_to_face",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face_a": c.top_face_id,
                    "face_b": c.pos_x_face_id,
                    "radius": 1.0
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face_a": c.neg_y_face_id,
                    "face_b": c.pos_y_face_id,
                    "radius": 1.0
                })
            },
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap_or(0) > 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_vertex_setback",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "vertex": 0,
                    "radius": 1.0,
                    "setback": 2.0
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "vertex": 0,
                    "radius": 2.0,
                    "setback": 1.5
                })
            },
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap_or(0) > 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.draft",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "faces": [2],
                    "neutral_plane": "xy",
                    "pull_direction": "z",
                    "angle_degrees": 4.0
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "faces": [],
                    "neutral_plane": "xy",
                    "pull_direction": "z",
                    "angle_degrees": 4.0
                })
            },
            expect_result_keys: &["id", "faces", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.offset_faces",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "faces": [c.top_face_id], "distance": 2.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "faces": [c.top_face_id], "distance": -50.0 }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 2400.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.move_faces",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "faces": [c.top_face_id], "translation": [0.0, 0.0, 2.0] }),
            invalid_params: |c| json!({ "id": c.body_id, "faces": [], "translation": [0.0, 0.0, 2.0] }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 2400.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.replace_face",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face": c.top_face_id,
                    "surface": { "kind": "plane", "origin": [0.0, 0.0, 7.0], "normal": [0.0, 0.0, 1.0] },
                    "sense": "forward"
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face": 999999,
                    "surface": { "kind": "plane", "origin": [0.0, 0.0, 7.0], "normal": [0.0, 0.0, 1.0] },
                    "sense": "forward"
                })
            },
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 2400.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.delete_faces",
            seed: HoledBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "faces": [c.hole_cyl_face_id] }),
            invalid_params: |c| json!({ "id": c.body_id, "faces": [c.top_face_id] }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 4000.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.defeature",
            seed: HoledBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "mode": "holes" }),
            invalid_params: |c| json!({ "id": c.body_id, "mode": "faces", "faces": [] }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 4000.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.heal",
            seed: WithOpenStep,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["id", "sewn_edges", "closed_after"],
            result_check: Some(|r| r["closed_after"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.concatenate_surfaces",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "patches": [flat_patch_spec()], "continuity": "G1" }),
            invalid_params: |_| json!({ "patches": [], "continuity": "G1" }),
            expect_result_keys: &["id", "faces", "area"],
            result_check: Some(|r| r["faces"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fill_n_sided",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "curves": [
                        line_curve_spec([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                        line_curve_spec([10.0, 0.0, 0.0], [0.0, 10.0, 0.0]),
                        line_curve_spec([0.0, 10.0, 0.0], [0.0, 0.0, 0.0]),
                    ],
                    "tangents": [[0.0, 1.0, 0.0], [-1.0, -1.0, 0.0], [1.0, 0.0, 0.0]],
                })
            },
            invalid_params: |_| json!({ "curves": [], "tangents": [] }),
            expect_result_keys: &["id", "faces", "area"],
            result_check: Some(|r| r["faces"].as_u64().unwrap() >= 3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.occurrence",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "definition": c.body_id, "x": 30.0, "y": 0.0, "z": 0.0 }),
            invalid_params: |_| json!({ "definition": "missing_def" }),
            expect_result_keys: &["id", "placement"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.pattern_linear",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "definition": c.body_id, "direction": [1.0, 0.0, 0.0], "count": 2, "spacing": 25.0 }),
            invalid_params: |c| json!({ "definition": c.body_id, "direction": [0.0, 0.0, 0.0], "count": 2, "spacing": 25.0 }),
            expect_result_keys: &["definition", "count", "created"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.pattern_circular",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "definition": c.body_id, "origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0], "count": 3, "angle_degrees": 360.0 }),
            invalid_params: |c| json!({ "definition": c.body_id, "origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 0.0], "count": 3, "angle_degrees": 360.0 }),
            expect_result_keys: &["definition", "count", "created"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.place",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "x": 12.0, "y": -3.0, "z": 1.0 }),
            invalid_params: |_| json!({ "id": "missing_body", "x": 12.0 }),
            expect_result_keys: &["id", "placement"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_params",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "params": { "width": 30.0 } }),
            invalid_params: |c| json!({ "id": c.body_id, "params": { "bogus_key": 10.0 } }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 3000.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_four",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "radius": 1.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "radius": 200.0 }),
            expect_result_keys: &["id", "faces"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_top",
            seed: ProfileBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "segment": 0, "radius": 1.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "segment": 99, "radius": 1.0 }),
            expect_result_keys: &["id", "faces"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.dimension",
            seed: ProfileBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "segment": 0, "kind": "length", "value": 25.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "segment": 99, "kind": "length", "value": 25.0 }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_arc",
            seed: ProfileBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "from": [0.0, 0.0],
                    "through": [10.0, -3.0],
                    "to": [20.0, 0.0]
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "from": [99.0, 99.0],
                    "through": [100.0, 100.0],
                    "to": [101.0, 101.0]
                })
            },
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_constraints",
            seed: ProfileBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "constraints": [{ "kind": "horizontal", "segment": 0 }]
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "constraints": [{ "kind": "horizontal", "segment": 999 }]
                })
            },
            expect_result_keys: &["id", "constraints"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_parameter",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "depth_p", "expr": "w * 0.5" }),
            invalid_params: |_| json!({ "name": "123bad", "expr": "10" }),
            expect_result_keys: &["name", "expr", "value"],
            result_check: Some(|r| r["value"] == json!(12.5)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.remove_parameter",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "unused_p" }),
            invalid_params: |_| json!({ "name": "nonexistent_p" }),
            expect_result_keys: &["removed"],
            result_check: Some(|r| r["removed"] == json!("unused_p")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.bind_parameter",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |c| json!({ "record_id": c.body_id, "field": "width", "expr": "w" }),
            invalid_params: |_| json!({ "record_id": "missing_rec", "field": "width", "expr": "w" }),
            expect_result_keys: &["target", "expr", "value", "bound"],
            result_check: Some(|r| r["bound"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_configuration",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "cfg2", "parameters": { "w": 40.0 } }),
            invalid_params: |_| json!({ "name": "", "parameters": { "w": 40.0 } }),
            expect_result_keys: &["name", "parameters", "active"],
            result_check: Some(|r| r["name"] == json!("cfg2")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.remove_configuration",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "cfg1" }),
            invalid_params: |_| json!({ "name": "missing_cfg" }),
            expect_result_keys: &["removed", "was_active"],
            result_check: Some(|r| r["removed"] == json!("cfg1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.activate_configuration",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "cfg1" }),
            invalid_params: |_| json!({ "name": "missing_cfg" }),
            expect_result_keys: &["active", "parameters", "bindings"],
            result_check: Some(|r| r["active"] == json!("cfg1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_title_block",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |_| json!({ "title": "Bracket", "part_number": "BR-01", "author": "Ada", "revision": "A" }),
            invalid_params: |_| json!({ "title": "   " }),
            expect_result_keys: &["title", "part_number", "author", "revision"],
            result_check: Some(|r| r["title"] == json!("Bracket")),
            needs_allow_paths: false,
        },
        // ---- Booleans & Dress-up ----
        ContractSpec {
            id: "doc.combine",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "operation": "union" }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing", "operation": "union" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.partition",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "bodies": [c.body_id, c.second_id], "keep": "all_volumes" }),
            invalid_params: |c| json!({ "bodies": [c.body_id, "missing"], "keep": "all_volumes" }),
            expect_result_keys: &[
                "id",
                "features",
                "suppressed_ids",
                "volume_cells",
                "sheet_cells",
                "wire_cells",
            ],
            result_check: Some(|r| {
                r["features"].is_array()
                    && r["suppressed_ids"].as_array().map(|s| s.len()) == Some(2)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.cut",
            seed: BoxAndCylinder,
            undo: DocUndo,
            valid_params: |c| json!({ "target": c.body_id, "tool": c.second_id }),
            invalid_params: |c| json!({ "target": c.body_id, "tool": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.combine_union",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.combine_removal",
            seed: TwoBoxesThrough,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.combine_intersection",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.union",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.subtract",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.intersect",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.boolean",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "operation": "difference" }),
            invalid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "operation": "xor_bad" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.shell",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "wall": 1.5, "open": "top" }),
            invalid_params: |c| json!({ "id": c.body_id, "wall": 20.0 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.mirror",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "plane": "yz" }),
            invalid_params: |_| json!({ "id": "missing", "plane": "yz" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fit",
            seed: TwoBoxesThrough,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "declared": 1.0, "tolerance": 0.1 }),
            invalid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "declared": -5.0 }),
            expect_result_keys: &["id", "name"],
            result_check: None,
            needs_allow_paths: false,
        },
        // ---- Assembly Mates ----
        ContractSpec {
            id: "doc.mate",
            seed: TwoOccurrencesUnmated,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": "m2",
                    "parent": { "entity": c.body_id, "origin": [0.0, 0.0, 5.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "child": { "entity": c.second_id, "origin": [0.0, 0.0, -5.0], "normal": [0.0, 0.0, -1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "kind": { "kind": "coincident" }
                })
            },
            invalid_params: |c| {
                json!({
                    "id": "m_bad",
                    "parent": { "entity": c.body_id, "origin": [0.0, 0.0, 5.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "child": { "entity": c.body_id, "origin": [0.0, 0.0, -5.0], "normal": [0.0, 0.0, -1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "kind": { "kind": "coincident" }
                })
            },
            expect_result_keys: &["id", "parent_entity", "child_entity", "solved_placement"],
            result_check: Some(|r| r["id"] == json!("m2")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.remove_mate",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.mate_id }),
            invalid_params: |_| json!({ "id": "missing_mate" }),
            expect_result_keys: &["id", "removed"],
            result_check: Some(|r| r["removed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_mate_value",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.mate_id, "value": 12.0 }),
            invalid_params: |_| json!({ "id": "missing_mate", "value": 12.0 }),
            expect_result_keys: &["id", "scalar_value", "solved_placement"],
            result_check: Some(|r| r["scalar_value"] == json!(12.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.drag_dof",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "target": c.second_id, "delta": [0.0, 2.0, 0.0], "commit": true }),
            invalid_params: |_| json!({ "target": "missing_occ", "delta": [0.0, 2.0, 0.0], "commit": true }),
            expect_result_keys: &["target", "committed", "placements", "dof"],
            result_check: Some(|r| r["committed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.mate_from_picks",
            seed: TwoOccurrencesUnmated,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": "m_picks",
                    "parent_entity": c.body_id,
                    "parent_face": 0,
                    "child_entity": c.second_id,
                    "child_face": 1,
                    "kind": { "kind": "coincident" }
                })
            },
            invalid_params: |c| {
                json!({
                    "id": "m_self",
                    "parent_entity": c.body_id,
                    "parent_face": 0,
                    "child_entity": c.body_id,
                    "child_face": 1,
                    "kind": { "kind": "coincident" }
                })
            },
            expect_result_keys: &["id", "parent_entity", "child_entity"],
            result_check: Some(|r| r["id"] == json!("m_picks")),
            needs_allow_paths: false,
        },
        // ---- Feature Management & History ----
        ContractSpec {
            id: "doc.set_suppressed",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "suppressed": true }),
            invalid_params: |_| json!({ "id": "missing_body", "suppressed": true }),
            expect_result_keys: &["id", "suppressed"],
            result_check: Some(|r| r["suppressed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_hidden",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "hidden": true }),
            invalid_params: |_| json!({ "id": "missing_body", "hidden": true }),
            expect_result_keys: &["id", "hidden"],
            result_check: Some(|r| r["hidden"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.rename_feature",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "name": "RenamedBox" }),
            invalid_params: |_| json!({ "id": "missing_body", "name": "RenamedBox" }),
            expect_result_keys: &["id", "name"],
            result_check: Some(|r| r["name"] == json!("RenamedBox")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.delete_features",
            seed: TwoBoxesThrough,
            undo: DocUndo,
            valid_params: |c| json!({ "ids": [c.second_id] }),
            invalid_params: |_| json!({ "ids": ["missing_body"] }),
            expect_result_keys: &["deleted", "remaining"],
            result_check: Some(|r| r["remaining"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.delete_feature",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["deleted", "remaining"],
            result_check: Some(|r| r["remaining"] == json!(0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.undo",
            seed: ExtrudedBox,
            undo: HistoryNav,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["changed", "revision", "undo_depth", "redo_depth"],
            result_check: Some(|r| r["changed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.rollback",
            seed: TwoBoxesThrough,
            undo: HistoryNav,
            valid_params: |_| json!({ "index": 1 }),
            invalid_params: |_| json!({ "index": 99 }),
            expect_result_keys: &["changed", "rollback", "features", "revision"],
            result_check: Some(|r| r["rollback"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.redo",
            seed: ExtrudedBox,
            undo: HistoryNav,
            valid_params: empty, // special-cased after doc.undo
            invalid_params: bogus,
            expect_result_keys: &["changed", "revision", "undo_depth", "redo_depth"],
            result_check: Some(|r| r["changed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "edit.undo",
            seed: ExtrudedBox,
            undo: HistoryNav,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["undone"],
            result_check: Some(|r| r["undone"] == json!("document")),
            needs_allow_paths: false,
        },
        // ---- Structural Weldments ----
        ContractSpec {
            id: "doc.weld_member",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "profile_spec": "BAR D20",
                    "start": [0.0, 0.0, 0.0],
                    "end": [100.0, 0.0, 0.0],
                    "circle_radius": 10.0,
                    "name": "rail_1"
                })
            },
            invalid_params: |_| {
                json!({
                    "profile_spec": "",
                    "start": [0.0, 0.0, 0.0],
                    "end": [0.0, 0.0, 0.0]
                })
            },
            expect_result_keys: &["id", "name", "suppressed", "hidden", "faces", "volume"],
            result_check: Some(|r| {
                r["name"] == json!("rail_1") && r["volume"].as_f64().is_some_and(|v| v > 0.0)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.trim_member",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "member": c.body_id,
                    "kind": "miter",
                    "plane_origin": [0.0, 0.0, 0.0],
                    "plane_normal": [1.0, 0.0, 0.0],
                    "keep_anchor": [5.0, 0.0, 0.0]
                })
            },
            invalid_params: |_| {
                json!({
                    "member": "missing_member",
                    "kind": "miter",
                    "plane_origin": [0.0, 0.0, 0.0],
                    "plane_normal": [1.0, 0.0, 0.0]
                })
            },
            expect_result_keys: &["id", "name", "suppressed", "hidden", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().is_some_and(|f| f >= 6)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.cope_member",
            seed: BoxAndCylinder,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "member": c.body_id,
                    "target": c.second_id,
                    "keep_anchor": [-8.0, 0.0, 0.0]
                })
            },
            invalid_params: |c| {
                json!({
                    "member": c.body_id,
                    "target": c.body_id
                })
            },
            expect_result_keys: &["id", "name", "suppressed", "hidden", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().is_some_and(|f| f >= 6)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.weld_callout",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "standard": "aws_a24",
                    "kind": "fillet",
                    "size_mm": 4.0,
                    "target_bodies": [c.body_id]
                })
            },
            invalid_params: |_| {
                json!({
                    "standard": "aws_a24",
                    "kind": "fillet",
                    "size_mm": -1.0
                })
            },
            expect_result_keys: &["standard", "kind", "size_mm"],
            result_check: Some(|r| r["size_mm"] == json!(4.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.cut_list",
            seed: Empty,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["items", "stock_totals"],
            result_check: Some(|r| r["items"].is_array() && r["stock_totals"].is_array()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.sheet_base_flange",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "width_mm": 100.0,
                    "height_mm": 50.0,
                    "thickness_mm": 2.0,
                    "k_factor": 0.40,
                    "inside_radius_mm": 3.0
                })
            },
            invalid_params: |_| {
                json!({
                    "width_mm": 100.0,
                    "height_mm": 50.0,
                    "thickness_mm": 0.0
                })
            },
            expect_result_keys: &["id", "name", "suppressed", "hidden", "faces", "volume"],
            result_check: Some(|r| r["faces"] == json!(6)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.sheet_edge_flange",
            seed: WithSheetMetal,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "bend_id": "b2",
                    "edge": "neg_x",
                    "angle_deg": 90.0,
                    "length_mm": 40.0
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "edge": "pos_x",
                    "angle_deg": 0.0,
                    "length_mm": 40.0
                })
            },
            expect_result_keys: &["id", "name", "suppressed", "hidden", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().is_some_and(|f| f > 6)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.sheet_corner_relief",
            seed: WithSheetMetal,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "bend_id": "b1",
                    "kind": "rectangular",
                    "width_mm": 2.0,
                    "depth_mm": 4.0
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "bend_id": "missing_bend",
                    "kind": "rectangular"
                })
            },
            expect_result_keys: &["id", "name", "suppressed", "hidden", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().is_some_and(|f| f > 6)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.sheet_metal",
            seed: WithSheetMetal,
            undo: ReadOnly,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_sheet" }),
            expect_result_keys: &[
                "id",
                "thickness_mm",
                "k_factor",
                "inside_radius_mm",
                "flange_count",
                "bend_count",
                "relief_count",
                "flat_width_mm",
                "flat_height_mm",
                "flat_bounds_min",
                "flat_bounds_max",
                "unfolded_area_mm2",
                "bends",
            ],
            result_check: Some(|r| {
                r["bend_count"] == json!(1) && r["bends"].as_array().is_some_and(|b| b.len() == 1)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fair_curve",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "curve": {
                        "degree": 3,
                        "control": [
                            [0.0, 0.0, 0.0],
                            [16.6666666667, 0.0, 0.0],
                            [33.3333333333, 0.0, 0.0],
                            [50.0, 0.0, 3.0],
                            [66.6666666667, 0.0, 0.0],
                            [83.3333333333, 0.0, 0.0],
                            [100.0, 0.0, 0.0]
                        ],
                        "weights": [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
                        "knots": [0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0]
                    },
                    "boundary": "g1",
                    "delta_max": 2.0
                })
            },
            invalid_params: |_| {
                json!({
                    "curve": {
                        "degree": 3,
                        "control": [[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [2.0, 0.0, -1.0], [3.0, 0.0, 0.0]],
                        "weights": [1.0, 1.0, 1.0, 1.0],
                        "knots": [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
                    },
                    "boundary": "c0",
                    "delta_max": 0.0
                })
            },
            expect_result_keys: &[
                "id",
                "name",
                "initial_energy",
                "final_energy",
                "max_deviation",
                "initial_curvature_tv",
                "final_curvature_tv",
                "iterations",
                "boundary",
            ],
            result_check: Some(|r| {
                r["final_energy"].as_f64().unwrap_or(f64::INFINITY)
                    < r["initial_energy"].as_f64().unwrap_or(0.0)
                    && r["max_deviation"].as_f64().unwrap_or(f64::INFINITY) <= 2.0 + 1e-9
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fair_surface",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "surface": {
                        "degree_u": 3,
                        "degree_v": 3,
                        "control": [
                            [[0.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 20.0, 0.0], [0.0, 30.0, 0.0]],
                            [[10.0, 0.0, 0.0], [10.0, 10.0, 2.0], [10.0, 20.0, 2.0], [10.0, 30.0, 0.0]],
                            [[20.0, 0.0, 0.0], [20.0, 10.0, 2.0], [20.0, 20.0, 2.0], [20.0, 30.0, 0.0]],
                            [[30.0, 0.0, 0.0], [30.0, 10.0, 0.0], [30.0, 20.0, 0.0], [30.0, 30.0, 0.0]]
                        ],
                        "weights": [[1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0]],
                        "knots_u": [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                        "knots_v": [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
                    },
                    "boundary": "c0",
                    "delta_max": 2.0
                })
            },
            invalid_params: |_| {
                json!({
                    "id": "missing_body",
                    "face": 0,
                    "boundary": "c0",
                    "delta_max": -1.0
                })
            },
            expect_result_keys: &[
                "id",
                "name",
                "faces",
                "initial_energy",
                "final_energy",
                "max_deviation",
                "initial_curvature_tv",
                "final_curvature_tv",
                "iterations",
                "boundary",
            ],
            result_check: Some(|r| {
                r["faces"] == json!(1)
                    && r["final_energy"].as_f64().unwrap_or(f64::INFINITY)
                        < r["initial_energy"].as_f64().unwrap_or(0.0)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.match_surface",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "target_surface": {
                        "degree_u": 3,
                        "degree_v": 3,
                        "control": [
                            [[0.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 20.0, 0.0], [0.0, 30.0, 0.0]],
                            [[10.0, 0.0, 3.0], [10.0, 10.0, 3.0], [10.0, 20.0, 3.0], [10.0, 30.0, 3.0]],
                            [[20.0, 0.0, 1.0], [20.0, 10.0, 1.0], [20.0, 20.0, 1.0], [20.0, 30.0, 1.0]],
                            [[30.0, 0.0, 0.0], [30.0, 10.0, 0.0], [30.0, 20.0, 0.0], [30.0, 30.0, 0.0]]
                        ],
                        "weights": [[1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0]],
                        "knots_u": [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                        "knots_v": [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
                    },
                    "target_side": "low_u",
                    "reference": {
                        "type": "analytic",
                        "surface": {
                            "kind": "plane",
                            "origin": [0.0, 0.0, 0.0],
                            "normal": [0.0, 0.0, 1.0]
                        }
                    },
                    "order": "g2",
                    "preserve_opposite": "c0",
                    "c0_tolerance": 0.01
                })
            },
            invalid_params: |_| {
                json!({
                    "id": "missing_body",
                    "target_face": 0,
                    "reference_face": 1,
                    "order": "g2",
                    "c0_tolerance": -0.1
                })
            },
            expect_result_keys: &[
                "id",
                "name",
                "faces",
                "achieved_order",
                "max_position_gap",
                "max_g1_angle_deg",
                "max_g2_rel_curvature_err",
                "max_g2_abs_curvature_err",
                "max_g3_rel_derivative_err",
                "max_g3_abs_derivative_err",
                "sample_count",
                "g0_pass",
                "g1_pass",
                "g2_pass",
                "g3_pass",
            ],
            result_check: Some(|r| r["g2_pass"] == json!(true) && r["g1_pass"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.subd_to_nurbs",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "cage": {
                        "vertices": [
                            [-5.0, -5.0, -5.0], [5.0, -5.0, -5.0], [5.0, 5.0, -5.0], [-5.0, 5.0, -5.0],
                            [-5.0, -5.0,  5.0], [5.0, -5.0,  5.0], [5.0, 5.0,  5.0], [-5.0, 5.0,  5.0]
                        ],
                        "quads": [
                            [0, 3, 2, 1],
                            [4, 5, 6, 7],
                            [0, 1, 5, 4],
                            [1, 2, 6, 5],
                            [2, 3, 7, 6],
                            [3, 0, 4, 7]
                        ]
                    }
                })
            },
            invalid_params: |_| {
                json!({
                    "cage": {
                        "vertices": [],
                        "quads": []
                    }
                })
            },
            expect_result_keys: &[
                "id",
                "name",
                "faces",
                "volume",
                "patch_count",
                "regular_patch_count",
                "extraordinary_patch_count",
                "subdivision_levels",
                "max_g1_angle_deg",
                "watertight",
            ],
            result_check: Some(|r| {
                r["watertight"] == json!(true)
                    && r["patch_count"].as_u64().is_some_and(|n| n >= 24)
                    && r["max_g1_angle_deg"].as_f64().is_some_and(|a| a <= 0.5)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.nurbs_to_subd",
            seed: WithSubdSolid,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_subd_body" }),
            expect_result_keys: &[
                "id",
                "name",
                "vertex_count",
                "quad_count",
                "crease_count",
                "max_limit_error",
                "cage",
            ],
            result_check: Some(|r| r["quad_count"].as_u64().is_some_and(|n| n >= 24)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.surface_continuity",
            seed: WithSubdSolid,
            undo: ReadOnly,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face_a": c.top_face_id,
                    "face_b": c.pos_x_face_id,
                    "samples": 9
                })
            },
            invalid_params: |_| {
                json!({
                    "id": "missing_subd_body",
                    "face_a": 0,
                    "face_b": 1
                })
            },
            expect_result_keys: &[
                "achieved_order",
                "max_position_gap",
                "max_g1_angle_deg",
                "max_g2_rel_curvature_err",
                "max_g2_abs_curvature_err",
                "max_g3_rel_derivative_err",
                "max_g3_abs_derivative_err",
                "sample_count",
                "g0_pass",
                "g1_pass",
                "g2_pass",
                "g3_pass",
            ],
            result_check: Some(|r| r["g0_pass"] == json!(true) && r["g1_pass"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.add_datum_feature",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": "datum_a",
                    "label": "A",
                    "body_id": c.body_id,
                    "face_id": c.top_face_id,
                    "datum_kind": "plane"
                })
            },
            invalid_params: |c| {
                json!({
                    "label": "9",
                    "body_id": c.body_id,
                    "face_id": c.top_face_id
                })
            },
            expect_result_keys: &["id", "label", "anchor", "datum_kind"],
            result_check: Some(|r| r["label"] == json!("A") && r["datum_kind"] == json!("plane")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.add_fcf",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": "fcf_flat",
                    "standard": "iso1101",
                    "characteristic": { "kind": "flatness" },
                    "tolerance_mm": 0.05,
                    "body_id": c.body_id,
                    "face_id": c.top_face_id
                })
            },
            invalid_params: |c| {
                json!({
                    "characteristic": { "kind": "flatness" },
                    "tolerance_mm": -0.05,
                    "body_id": c.body_id,
                    "face_id": c.top_face_id
                })
            },
            expect_result_keys: &[
                "id",
                "standard",
                "characteristic",
                "diameter_zone",
                "tolerance_mm",
                "material_condition",
                "target",
            ],
            result_check: Some(|r| {
                r["id"] == json!("fcf_flat") && r["tolerance_mm"] == json!(0.05)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_coil_spring",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "wire_diameter": 4.0, "mean_diameter": 28.0, "active_coils": 5.0, "free_length": 64.0, "travel": 8.0 }),
            invalid_params: |_| json!({ "wire_diameter": 6.0, "mean_diameter": 40.0, "active_coils": 8.0, "free_length": 80.0, "travel": 40.0 }),
            expect_result_keys: &["id", "name", "suppressed"],
            result_check: Some(|r| r["suppressed"] == json!(false)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.pmi_validate",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |c| json!({ "body_id": c.body_id }),
            invalid_params: |_| json!({ "body_id": "missing_pmi_body" }),
            expect_result_keys: &["valid", "datums", "frames", "violations"],
            result_check: Some(|r| r["valid"] == json!(true)),
            needs_allow_paths: false,
        },
    ]
}
