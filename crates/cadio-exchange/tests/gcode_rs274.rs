//! Integration tests for deterministic pure-ASCII ISO 6983 RS-274 G-code writer.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use cadio_exchange::gcode::{GcodeError, GcodeOptions, GcodeUnits, rs274_text};
use cadio_model::{
    CamOperation, CamUnit, CamVerificationSummary, CamWorkPlane, Plane, Point3, RotaryAngles,
    RotaryConvention, ToolSpec, Toolpath, ToolpathMove, Vector3,
};

fn sample_toolpath(
    id: &str,
    moves: Vec<ToolpathMove>,
    op: CamOperation,
    tool: ToolSpec,
) -> Toolpath {
    Toolpath {
        id: id.to_owned(),
        name: format!("Op {id}"),
        body_id: "f1".to_owned(),
        tool,
        operation: op,
        unit: CamUnit::Millimetre,
        safe_z_mm: 10.0,
        gouge_tolerance_mm: 0.005,
        moves,
        verification: CamVerificationSummary {
            gouge_count: 0,
            max_gouge_mm: 0.0,
            gouge_tolerance_mm: 0.005,
            max_measured_scallop_mm: None,
            target_scallop_mm: None,
            computed_stepover_mm: None,
            cutting_move_count: 1,
            total_cutting_length_mm: 10.0,
            estimated_cycle_time_sec: 1.0,
            indexed_rotary_deg: None,
        },
    }
}

#[test]
fn rs274_writer_emits_byte_identical_pure_ascii_covering_all_modal_and_rotary_blocks() {
    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 12_000.0, 800.0, 250.0);
    let drill = ToolSpec::drill(2, 5.0, 30.0, 3_000.0, 180.0);

    let tp_mill = sample_toolpath(
        "tp1",
        vec![
            ToolpathMove::Rapid {
                to: [-0.00001, 0.0, 25.0],
            },
            ToolpathMove::Linear {
                to: [0.0, 0.0, 10.0],
                feed_mm_min: 250.0,
            },
            ToolpathMove::Arc {
                to: [10.0, 0.0, 10.0],
                center_offset_ij: [5.0, 0.0],
                clockwise: true,
                feed_mm_min: 800.0,
            },
            ToolpathMove::Arc {
                to: [0.0, 0.0, 10.0],
                center_offset_ij: [-5.0, 0.0],
                clockwise: false,
                feed_mm_min: 800.0,
            },
        ],
        CamOperation::Contour25D {
            profile_face_id: Some(1),
            edge_ids: vec![],
            depth_mm: 5.0,
            axial_depth_mm: 2.5,
            climb: true,
        },
        flat.clone(),
    );

    let tp_drill = sample_toolpath(
        "tp2",
        vec![
            ToolpathMove::Drill {
                xy: [10.0, 10.0],
                z_bottom: -5.0,
                r_plane: 2.0,
                peck_depth_mm: None,
                feed_mm_min: 180.0,
            },
            ToolpathMove::Drill {
                xy: [20.0, 10.0],
                z_bottom: -12.0,
                r_plane: 2.0,
                peck_depth_mm: Some(3.0),
                feed_mm_min: 180.0,
            },
            ToolpathMove::Rapid {
                to: [20.0, 10.0, 25.0],
            },
        ],
        CamOperation::DrillCycle {
            hole_face_ids: vec![3, 4],
            peck_depth_mm: Some(3.0),
            retract_z_mm: 2.0,
        },
        drill,
    );

    let tp_indexed = sample_toolpath(
        "tp3",
        vec![
            ToolpathMove::IndexWorkPlane {
                rotary: RotaryAngles {
                    a_deg: Some(30.0),
                    b_deg: Some(0.0),
                    c_deg: None,
                },
                origin: [0.0, 0.0, 10.0],
                euler_deg: [0.0, 30.0, 0.0],
            },
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 20.0],
            },
            ToolpathMove::Linear {
                to: [25.0, 0.0, 20.0],
                feed_mm_min: 800.0,
            },
        ],
        CamOperation::Indexed5Axis {
            work_plane: CamWorkPlane::from_plane(Plane::new(
                Point3::new(0.0, 0.0, 10.0),
                Vector3::new(0.0, -0.5, (3.0_f64).sqrt() * 0.5),
                Vector3::new(1.0, 0.0, 0.0),
            )),
            rotary_axes: RotaryConvention::Ab,
            sub_operation: Box::new(CamOperation::Facing {
                stock_z_top_mm: 22.0,
                target_z_mm: 20.0,
                stepover_mm: 4.0,
                axial_depth_mm: 1.0,
            }),
        },
        flat,
    );

    let opts = GcodeOptions {
        program_number: 1,
        units: GcodeUnits::Millimetres,
    };
    let text1 = rs274_text(&[&tp_mill, &tp_drill, &tp_indexed], opts).expect("rs274 mm");
    let text2 = rs274_text(&[&tp_mill, &tp_drill, &tp_indexed], opts).expect("rs274 mm repeat");
    assert_eq!(text1, text2, "RS-274 G-code must be byte-identical");
    assert!(text1.is_ascii(), "RS-274 output must be pure 7-bit ASCII");
    assert!(
        !text1.contains("-0.000"),
        "must never emit -0.000 sign flicker"
    );

    let lines: Vec<&str> = text1.lines().collect();
    assert_eq!(lines.first(), Some(&"%"));
    assert_eq!(lines.get(1), Some(&"O0001"));
    assert!(text1.contains("G21\n"));
    assert!(text1.contains("G90 G17 G40 G49 G80\n"));
    assert!(text1.contains("T1 M06\n"));
    assert!(text1.contains("S12000 M03\n"));
    assert!(text1.contains("G00 X0.000 Y0.000 Z25.000\n"));
    assert!(text1.contains("G01 "));
    assert!(text1.contains("G02 "));
    assert!(text1.contains("G03 "));
    assert!(text1.contains("G81 "));
    assert!(text1.contains("G83 "));
    assert!(text1.contains("G80\n"));
    assert!(text1.contains("G00 A30.000 B0.000\n"));
    assert!(text1.contains("G68.2 X0.000 Y0.000 Z10.000 I0.000 J30.000 K0.000\n"));
    assert!(text1.contains("G69\n"));
    assert!(text1.contains("M05\n"));
    assert!(text1.contains("M30\n"));
    assert_eq!(lines.last(), Some(&"%"));

    // Inch mode emits `G20` with scaled coordinates (`25.4 mm == 1.000 in`).
    let inch_text = rs274_text(
        &[&tp_mill],
        GcodeOptions {
            program_number: 42,
            units: GcodeUnits::Inches,
        },
    )
    .expect("rs274 inches");
    assert!(inch_text.contains("O0042\n"));
    assert!(inch_text.contains("G20\n"));
}

#[test]
fn rs274_writer_refuses_empty_or_invalid_inputs_upfront() {
    assert_eq!(
        rs274_text(&[], GcodeOptions::default()),
        Err(GcodeError::EmptyProgram)
    );

    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 12_000.0, 800.0, 250.0);
    let empty_tp = sample_toolpath(
        "empty",
        vec![],
        CamOperation::Facing {
            stock_z_top_mm: 2.0,
            target_z_mm: 0.0,
            stepover_mm: 3.0,
            axial_depth_mm: 1.0,
        },
        flat.clone(),
    );
    assert!(matches!(
        rs274_text(&[&empty_tp], GcodeOptions::default()),
        Err(GcodeError::EmptyToolpath { .. })
    ));

    let nan_tp = sample_toolpath(
        "nan",
        vec![ToolpathMove::Linear {
            to: [f64::NAN, 0.0, 0.0],
            feed_mm_min: 500.0,
        }],
        CamOperation::Facing {
            stock_z_top_mm: 2.0,
            target_z_mm: 0.0,
            stepover_mm: 3.0,
            axial_depth_mm: 1.0,
        },
        flat,
    );
    assert!(matches!(
        rs274_text(&[&nan_tp], GcodeOptions::default()),
        Err(GcodeError::InvalidMove { .. })
    ));
}
