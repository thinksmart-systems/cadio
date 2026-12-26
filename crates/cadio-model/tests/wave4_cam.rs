//! Unit and schema contract tests for Wave 4 Track 4D neutral CAM data contracts.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use cadio_model::commands::{
    EXPORT_GCODE, ExportGcodeParams, GENERATE_TOOLPATH, GenerateToolpathParams,
    ObserveCamVerifyParams, ObserveModalEstimateParams, validate_record,
};
use cadio_model::{CamOperation, CamWorkPlane, Plane, Point3, RotaryConvention, ToolSpec, Vector3};

#[test]
fn cam_operations_serde_roundtrip_and_schema_closed_for_all_six_kinds() {
    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 12_000.0, 800.0, 250.0);
    let ball = ToolSpec::ball_end_mill(2, 8.0, 25.0, 16_000.0, 1_200.0, 300.0);
    let drill = ToolSpec::drill(3, 5.0, 30.0, 3_000.0, 180.0);

    let cases = vec![
        (
            flat.clone(),
            CamOperation::Facing {
                stock_z_top_mm: 22.0,
                target_z_mm: 20.0,
                stepover_mm: 4.0,
                axial_depth_mm: 1.0,
            },
        ),
        (
            flat.clone(),
            CamOperation::Pocket25D {
                floor_face_id: 7,
                stepover_mm: 3.0,
                axial_depth_mm: 2.0,
                finish_allowance_mm: 0.25,
            },
        ),
        (
            flat.clone(),
            CamOperation::Contour25D {
                profile_face_id: Some(9),
                edge_ids: vec![],
                depth_mm: 10.0,
                axial_depth_mm: 2.5,
                climb: true,
            },
        ),
        (
            drill.clone(),
            CamOperation::DrillCycle {
                hole_face_ids: vec![12, 14],
                peck_depth_mm: Some(3.0),
                retract_z_mm: 5.0,
            },
        ),
        (
            ball.clone(),
            CamOperation::BallEnd3Axis {
                target_face_ids: vec![21],
                target_scallop_mm: 0.02,
                step_along_mm: 2.0,
            },
        ),
        (
            flat.clone(),
            CamOperation::Indexed5Axis {
                work_plane: CamWorkPlane::from_plane(Plane::new(
                    Point3::new(0.0, 0.0, 10.0),
                    Vector3::new(0.0, 0.5, (3.0_f64).sqrt() * 0.5),
                    Vector3::new(1.0, 0.0, 0.0),
                )),
                rotary_axes: RotaryConvention::Ab,
                sub_operation: Box::new(CamOperation::Facing {
                    stock_z_top_mm: 2.0,
                    target_z_mm: 0.0,
                    stepover_mm: 3.0,
                    axial_depth_mm: 1.0,
                }),
            },
        ),
    ];

    for (tool, op) in cases {
        let params = GenerateToolpathParams {
            body_id: Some("f1".to_owned()),
            name: Some(format!("op_{}", op.kind_label())),
            tool,
            operation: op,
            safe_z_mm: 12.0,
            gouge_tolerance_mm: 0.005,
        };
        assert!(params.validate().is_ok());
        let json = serde_json::to_value(&params).expect("serialize");
        validate_record(GENERATE_TOOLPATH, &json).expect("validate_record");
        let rt: GenerateToolpathParams = serde_json::from_value(json).expect("deserialize");
        assert_eq!(params, rt);
    }

    // Verify all 4 command schemas are closed objects, and `doc.export_gcode` declares format="path".
    let gen_schema = serde_json::to_value(schemars::schema_for!(GenerateToolpathParams)).unwrap();
    assert_eq!(gen_schema["type"], "object");
    assert_eq!(gen_schema["additionalProperties"], false);

    let exp_schema = serde_json::to_value(schemars::schema_for!(ExportGcodeParams)).unwrap();
    assert_eq!(exp_schema["type"], "object");
    assert_eq!(exp_schema["additionalProperties"], false);
    assert_eq!(exp_schema["properties"]["path"]["format"], "path");
    assert_eq!(EXPORT_GCODE, "doc.export_gcode");

    let ver_schema = serde_json::to_value(schemars::schema_for!(ObserveCamVerifyParams)).unwrap();
    assert_eq!(ver_schema["type"], "object");
    assert_eq!(ver_schema["additionalProperties"], false);

    let mod_schema =
        serde_json::to_value(schemars::schema_for!(ObserveModalEstimateParams)).unwrap();
    assert_eq!(mod_schema["type"], "object");
    assert_eq!(mod_schema["additionalProperties"], false);
}

#[test]
fn invalid_tool_and_cam_operations_refuse_upfront() {
    let mut bad_tool = ToolSpec::flat_end_mill(0, 6.0, 20.0, 12_000.0, 800.0, 250.0);
    assert!(bad_tool.validate().is_err());

    bad_tool.tool_number = 1;
    bad_tool.diameter_mm = 0.0;
    assert!(bad_tool.validate().is_err());

    bad_tool.diameter_mm = 6.0;
    bad_tool.feed_mm_min = -10.0;
    assert!(bad_tool.validate().is_err());

    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 12_000.0, 800.0, 250.0);
    // Flat end mill rejected for BallEnd3Axis.
    let ball_op = CamOperation::BallEnd3Axis {
        target_face_ids: vec![1],
        target_scallop_mm: 0.02,
        step_along_mm: 1.0,
    };
    assert!(ball_op.validate(&flat).is_err());

    // Scallop >= tool radius rejected.
    let ball = ToolSpec::ball_end_mill(2, 4.0, 20.0, 14_000.0, 900.0, 200.0);
    let huge_scallop = CamOperation::BallEnd3Axis {
        target_face_ids: vec![1],
        target_scallop_mm: 2.5,
        step_along_mm: 1.0,
    };
    assert!(huge_scallop.validate(&ball).is_err());

    // Nested Indexed5Axis rejected.
    let nested = CamOperation::Indexed5Axis {
        work_plane: CamWorkPlane::from_plane(Plane::xy()),
        rotary_axes: RotaryConvention::Bc,
        sub_operation: Box::new(CamOperation::Indexed5Axis {
            work_plane: CamWorkPlane::from_plane(Plane::xy()),
            rotary_axes: RotaryConvention::Ab,
            sub_operation: Box::new(CamOperation::Facing {
                stock_z_top_mm: 2.0,
                target_z_mm: 0.0,
                stepover_mm: 3.0,
                axial_depth_mm: 1.0,
            }),
        }),
    };
    assert!(nested.validate(&flat).is_err());

    // Incompatible tool shapes rejected across every operation kind (including bull-nose stepover).
    let drill = ToolSpec::drill(3, 6.0, 30.0, 3_000.0, 180.0);
    let facing = CamOperation::Facing {
        stock_z_top_mm: 2.0,
        target_z_mm: 0.0,
        stepover_mm: 3.0,
        axial_depth_mm: 1.0,
    };
    assert!(facing.validate(&ball).is_err());
    assert!(facing.validate(&drill).is_err());
    let bull_nose = flat.clone().with_corner_radius_mm(2.0); // flat bottom = 6 - 4 = 2 mm
    assert!(facing.validate(&bull_nose).is_err()); // stepover 3 mm > 2 mm flat bottom
    assert!(
        CamOperation::Facing {
            stock_z_top_mm: 2.0,
            target_z_mm: 0.0,
            stepover_mm: 2.0,
            axial_depth_mm: 1.0,
        }
        .validate(&bull_nose)
        .is_ok()
    );
    assert!(
        facing
            .validate(&flat.clone().with_corner_radius_mm(3.0))
            .is_err()
    );

    let pocket = CamOperation::Pocket25D {
        floor_face_id: 7,
        stepover_mm: 3.0,
        axial_depth_mm: 1.0,
        finish_allowance_mm: 0.0,
    };
    assert!(pocket.validate(&ball).is_err());
    assert!(pocket.validate(&drill).is_err());
    assert!(pocket.validate(&bull_nose).is_err());

    let contour = CamOperation::Contour25D {
        profile_face_id: Some(7),
        edge_ids: vec![],
        depth_mm: 5.0,
        axial_depth_mm: 2.5,
        climb: true,
    };
    assert!(contour.validate(&ball).is_err());
    assert!(contour.validate(&drill).is_err());

    let drill_op = CamOperation::DrillCycle {
        hole_face_ids: vec![9],
        peck_depth_mm: None,
        retract_z_mm: 5.0,
    };
    assert!(drill_op.validate(&flat).is_err());
    assert!(drill_op.validate(&ball).is_err());
}
