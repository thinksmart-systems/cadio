//! Contract-matrix coverage for Wave 4B Mold & Castings and `Sketch3D`-Based Piping / Wire
//! Routing commands (7 commands: 5 mutating `DocUndo`, 2 read-only `ReadOnly`).

use serde_json::json;

use super::{ContractSpec, SeedKind, UndoContract};

pub(super) fn specs() -> Vec<ContractSpec> {
    use SeedKind::*;
    use UndoContract::*;
    vec![
        ContractSpec {
            id: "doc.mold_shrinkage",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "shrinkage": {
                        "kind": "anisotropic",
                        "x_percent": 1.2,
                        "y_percent": 1.8,
                        "z_percent": 1.0
                    }
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "shrinkage": {
                        "kind": "isotropic",
                        "percent": -100.0
                    }
                })
            },
            expect_result_keys: &[
                "id",
                "source_id",
                "scale_factors",
                "volume_before",
                "volume_after",
                "volume_ratio",
                "expected_volume_ratio",
            ],
            result_check: Some(|r| {
                let ratio = r["volume_ratio"].as_f64().unwrap_or(0.0);
                let expected = r["expected_volume_ratio"].as_f64().unwrap_or(0.0);
                (ratio - expected).abs() <= 1e-6
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.mold_split",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "pull_direction": [0.0, 0.0, 1.0],
                    "min_draft_angle_deg": 2.0,
                    "shrinkage": { "kind": "isotropic", "percent": 1.5 },
                    "block": {
                        "kind": "padding",
                        "pad_xy_mm": 10.0,
                        "pad_z_plus_mm": 10.0,
                        "pad_z_minus_mm": 10.0
                    }
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "pull_direction": [0.0, 0.0, 0.0],
                    "block": {
                        "kind": "padding",
                        "pad_xy_mm": 10.0,
                        "pad_z_plus_mm": 10.0,
                        "pad_z_minus_mm": 10.0
                    }
                })
            },
            expect_result_keys: &[
                "id",
                "source_id",
                "core_id",
                "cavity_id",
                "core_volume",
                "cavity_volume",
                "part_scaled_volume",
                "mold_block_volume",
                "volume_conservation_error",
                "volume_conservation_relative_error",
                "parting_loop_segment_count",
                "undercut_count",
            ],
            result_check: Some(|r| {
                r["core_volume"].as_f64().unwrap_or(0.0) > 0.0
                    && r["cavity_volume"].as_f64().unwrap_or(0.0) > 0.0
                    && r["volume_conservation_relative_error"]
                        .as_f64()
                        .unwrap_or(1.0)
                        <= 1e-5
                    && r["undercut_count"] == json!(0)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.draft_analysis",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "pull_direction": [0.0, 0.0, 1.0],
                    "min_draft_angle_deg": 2.0
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "pull_direction": [0.0, 0.0, 0.0]
                })
            },
            expect_result_keys: &[
                "id",
                "pull_direction",
                "min_draft_angle_deg",
                "faces",
                "undercut_face_ids",
                "positive_draft_count",
                "insufficient_draft_count",
                "zero_draft_count",
                "undercut_count",
            ],
            result_check: Some(|r| {
                r["undercut_count"] == json!(0)
                    && r["faces"].as_object().is_some_and(|m| m.len() == 6)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_pipe_route",
            seed: WithSketch3D,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "sketch_3d": c.body_id,
                    "spec": {
                        "outer_diameter_mm": 20.0,
                        "wall_thickness_mm": 2.0,
                        "min_bend_radius_mm": 25.0,
                        "material_density_g_cm3": 7.85
                    }
                })
            },
            invalid_params: |c| {
                json!({
                    "sketch_3d": c.body_id,
                    "spec": {
                        "outer_diameter_mm": 20.0,
                        "wall_thickness_mm": 12.0,
                        "min_bend_radius_mm": 25.0
                    }
                })
            },
            expect_result_keys: &[
                "id",
                "sketch_3d_id",
                "straight_length_mm",
                "bend_length_mm",
                "spline_length_mm",
                "total_length_mm",
                "bend_count",
                "volume_mm3",
            ],
            result_check: Some(|r| {
                r["total_length_mm"].as_f64().unwrap_or(0.0) > 99.0
                    && r["volume_mm3"].as_f64().unwrap_or(0.0) > 0.0
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_wire_harness",
            seed: WithSketch3D,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "sketch_3d": c.body_id,
                    "spec": {
                        "wires": [
                            { "id": "PWR", "outer_diameter_mm": 3.0, "strip_allowance_mm": 10.0 },
                            { "id": "GND", "outer_diameter_mm": 3.0, "strip_allowance_mm": 10.0 }
                        ],
                        "jacket_thickness_mm": 1.0,
                        "min_bend_radius_mm": 20.0
                    }
                })
            },
            invalid_params: |c| {
                json!({
                    "sketch_3d": c.body_id,
                    "spec": {
                        "wires": [],
                        "min_bend_radius_mm": 20.0
                    }
                })
            },
            expect_result_keys: &[
                "id",
                "sketch_3d_id",
                "centerline_length_mm",
                "bundle_outer_diameter_mm",
                "jacket_thickness_mm",
                "wire_count",
                "volume_mm3",
            ],
            result_check: Some(|r| {
                r["wire_count"] == json!(2)
                    && (r["bundle_outer_diameter_mm"].as_f64().unwrap_or(0.0) - 8.0).abs() < 1e-6
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.add_routing_fitting",
            seed: WithSketch3D,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "sketch_3d": c.body_id,
                    "point_id": 0,
                    "fitting": {
                        "kind": "flange",
                        "nominal_size_mm": 20.0,
                        "outer_diameter_mm": 65.0,
                        "thickness_mm": 10.0,
                        "bolt_count": 4,
                        "bolt_circle_diameter_mm": 48.0,
                        "bolt_hole_diameter_mm": 8.0
                    }
                })
            },
            invalid_params: |_| {
                json!({
                    "origin": [0.0, 0.0, 0.0],
                    "fitting": {
                        "kind": "elbow",
                        "nominal_size_mm": -5.0,
                        "bend_radius_mm": 30.0,
                        "angle_deg": 90.0
                    }
                })
            },
            expect_result_keys: &["id", "kind", "nominal_size_mm", "volume_mm3"],
            result_check: Some(|r| {
                r["kind"] == json!("flange") && r["volume_mm3"].as_f64().unwrap_or(0.0) > 0.0
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.routing_bom",
            seed: WithSketch3D,
            undo: ReadOnly,
            valid_params: |_| json!({}),
            invalid_params: |_| json!({ "route_ids": ["missing_route_id"] }),
            expect_result_keys: &[
                "pipes",
                "fittings",
                "harnesses",
                "total_pipe_length_mm",
                "total_wire_cut_length_mm",
                "total_fitting_count",
                "clashes",
                "bend_violations",
                "passed",
            ],
            result_check: Some(|r| r["passed"] == json!(true)),
            needs_allow_paths: false,
        },
    ]
}
