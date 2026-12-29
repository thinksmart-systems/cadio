//! Integration tests for deterministic pure-ASCII ISO 6983 RS-274 G-code writer.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use cadio_exchange::gcode::{
    GcodeError, GcodeOptions, GcodeUnits, angle_decimals, quantize_toolpath, rs274_text,
};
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
    assert!(text1.contains("G94 G91.1 G98\n"));
    assert!(text1.contains("T1 M06\n"));
    assert!(text1.contains("S12000 M03\n"));
    assert!(text1.contains("G00 X0.000 Y0.000 Z25.000\n"));
    assert!(text1.contains("G01 "));
    assert!(text1.contains("G02 "));
    assert!(text1.contains("G03 "));
    assert!(text1.contains("G98 G81 "));
    assert!(text1.contains("G98 G83 "));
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

#[test]
fn rs274_inch_and_tight_tolerance_formatting_preserves_gouge_tolerance() {
    // Regression: `Z = 20.0 mm` at `gouge_tolerance_mm = 0.005 mm` exported in `G20` inches MUST
    // NOT quantize to `Z0.787` (`19.9898 mm`, cutting `0.0102 mm` into a solid!).
    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 12_000.0, 800.0, 250.0);
    let tp = sample_toolpath(
        "inch_tol",
        vec![
            ToolpathMove::Rapid {
                to: [-1e-7, 0.0, 30.0],
            },
            ToolpathMove::Linear {
                to: [10.0, 0.0, 20.0],
                feed_mm_min: 1.0,
            },
        ],
        CamOperation::Facing {
            stock_z_top_mm: 21.0,
            target_z_mm: 20.0,
            stepover_mm: 4.0,
            axial_depth_mm: 1.0,
        },
        flat.clone(),
    );

    let inch_text = rs274_text(
        &[&tp],
        GcodeOptions {
            program_number: 7,
            units: GcodeUnits::Inches,
        },
    )
    .expect("G20 export");
    assert!(inch_text.contains("G20\n"));
    assert!(
        !inch_text.contains("-0.000"),
        "must never emit negative zero flicker in G20 output:\n{inch_text}"
    );
    assert!(
        !inch_text.contains("F0.00"),
        "positive slow inch feed must never round to F0.00:\n{inch_text}"
    );

    // Extract the formatted Z coordinate on the G01 line and verify round-trip mm error <= 0.005 mm!
    let g01_line = inch_text
        .lines()
        .find(|l| l.starts_with("G01 "))
        .expect("G01 move");
    let z_word = g01_line
        .split_whitespace()
        .find(|w| w.starts_with('Z'))
        .expect("Z word");
    let z_in: f64 = z_word[1..].parse().expect("parse Z inches");
    let z_mm_roundtrip = z_in * 25.4;
    let err_mm = (z_mm_roundtrip - 20.0).abs();
    assert!(
        err_mm <= 0.005 * 0.25,
        "G20 formatted `{z_word}` converts to {z_mm_roundtrip:.6} mm (error {err_mm:.6} mm > 0.00125 mm)"
    );

    // Ultra-tight metric tolerance (`0.0005 mm`) automatically steps G21 up from 3 to 4 decimals.
    let mut tight_mm_tp = sample_toolpath(
        "tight_mm",
        vec![ToolpathMove::Linear {
            to: [0.0, 0.0, 20.0004],
            feed_mm_min: 500.0,
        }],
        CamOperation::Facing {
            stock_z_top_mm: 21.0,
            target_z_mm: 20.0004,
            stepover_mm: 4.0,
            axial_depth_mm: 1.0,
        },
        flat,
    );
    tight_mm_tp.gouge_tolerance_mm = 0.0005;
    let tight_text = rs274_text(&[&tight_mm_tp], GcodeOptions::default()).expect("tight G21");
    assert!(
        tight_text.contains("Z20.0004"),
        "tight G21 tolerance must preserve 4th decimal:\n{tight_text}"
    );
}

#[test]
fn rs274_indexed_angle_precision_scales_with_machining_extent_and_quantizes_work_plane() {
    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 12_000.0, 800.0, 250.0);
    let tilt_rad = (-0.00049_f64).to_radians();
    let (s, c) = tilt_rad.sin_cos();

    // 1,000 mm machining extent with a 0.00049 deg tilt (`0.00855 mm` displacement if rounded to 0).
    let large_indexed = sample_toolpath(
        "idx_large",
        vec![
            ToolpathMove::IndexWorkPlane {
                rotary: RotaryAngles {
                    a_deg: Some(0.0),
                    b_deg: Some(-0.00049),
                    c_deg: None,
                },
                origin: [0.0, 0.0, 0.0],
                euler_deg: [-90.0, 0.00049, 90.0],
            },
            ToolpathMove::Rapid {
                to: [980.0, 0.0, 20.0],
            },
            ToolpathMove::Linear {
                to: [1_020.0, 0.0, 9.992],
                feed_mm_min: 800.0,
            },
        ],
        CamOperation::Indexed5Axis {
            work_plane: CamWorkPlane::new([0.0, 0.0, 0.0], [s, 0.0, c], [c, 0.0, -s]),
            rotary_axes: RotaryConvention::Ab,
            sub_operation: Box::new(CamOperation::Facing {
                stock_z_top_mm: 10.992,
                target_z_mm: 9.992,
                stepover_mm: 4.0,
                axial_depth_mm: 1.0,
            }),
        },
        flat,
    );

    let ang_dec = angle_decimals(&[&large_indexed]);
    assert!(
        ang_dec >= 5,
        "1,000 mm extent at 0.005 mm tolerance must require >= 5 angular decimals (got {ang_dec})"
    );

    let text = rs274_text(&[&large_indexed], GcodeOptions::default()).expect("large indexed gcode");
    assert!(
        text.contains("G00 A0.00000 B-0.00049\n"),
        "G00 rotary block must preserve 0.00049 deg precision:\n{text}"
    );
    assert!(
        text.contains("G68.2 X0.000 Y0.000 Z0.000 I-90.00000 J0.00049 K90.00000\n"),
        "G68.2 block must preserve 0.00049 deg Euler precision:\n{text}"
    );

    // `quantize_toolpath` rounds BOTH `IndexWorkPlane` (rotary + Euler) AND `operation.work_plane`.
    let q_exact = quantize_toolpath(&large_indexed, GcodeUnits::Millimetres, 3, ang_dec);
    if let ToolpathMove::IndexWorkPlane {
        rotary, euler_deg, ..
    } = q_exact.moves[0]
    {
        assert!((rotary.b_deg.unwrap() - (-0.00049)).abs() <= 1e-12);
        assert!((euler_deg[1] - 0.00049).abs() <= 1e-12);
    } else {
        panic!("expected IndexWorkPlane move");
    }

    let q_coarse = quantize_toolpath(&large_indexed, GcodeUnits::Millimetres, 3, 3);
    if let ToolpathMove::IndexWorkPlane {
        rotary, euler_deg, ..
    } = q_coarse.moves[0]
    {
        assert_eq!(rotary.b_deg, Some(0.0));
        assert_eq!(euler_deg[1], 0.0);
    } else {
        panic!("expected IndexWorkPlane move");
    }
    if let CamOperation::Indexed5Axis { work_plane, .. } = &q_coarse.operation {
        assert!(
            work_plane.normal[0].abs() <= 1e-12 && (work_plane.normal[2] - 1.0).abs() <= 1e-12,
            "coarse 3-decimal quantization must update operation.work_plane to un-tilted +Z"
        );
    } else {
        panic!("expected Indexed5Axis operation");
    }
}

#[test]
fn rs274_restores_rotary_axes_after_g69_before_subsequent_non_indexed_operations() {
    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 12_000.0, 800.0, 250.0);
    let drill = ToolSpec::drill(2, 5.0, 30.0, 3_000.0, 180.0);

    let tp_indexed_ab = sample_toolpath(
        "idx_ab",
        vec![
            ToolpathMove::IndexWorkPlane {
                rotary: RotaryAngles {
                    a_deg: Some(30.0),
                    b_deg: Some(15.0),
                    c_deg: None,
                },
                origin: [0.0, 0.0, 10.0],
                euler_deg: [0.0, 30.0, 0.0],
            },
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 25.0],
            },
            ToolpathMove::Linear {
                to: [20.0, 0.0, 10.0],
                feed_mm_min: 800.0,
            },
            ToolpathMove::Rapid {
                to: [20.0, 0.0, 25.0],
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
                stock_z_top_mm: 12.0,
                target_z_mm: 10.0,
                stepover_mm: 4.0,
                axial_depth_mm: 1.0,
            }),
        },
        flat.clone(),
    );

    let tp_facing = sample_toolpath(
        "face_3ax",
        vec![
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 25.0],
            },
            ToolpathMove::Linear {
                to: [30.0, 0.0, 10.0],
                feed_mm_min: 800.0,
            },
        ],
        CamOperation::Facing {
            stock_z_top_mm: 12.0,
            target_z_mm: 10.0,
            stepover_mm: 4.0,
            axial_depth_mm: 1.0,
        },
        flat,
    );

    let tp_indexed_bc = sample_toolpath(
        "idx_bc",
        vec![
            ToolpathMove::IndexWorkPlane {
                rotary: RotaryAngles {
                    a_deg: None,
                    b_deg: Some(45.0),
                    c_deg: Some(90.0),
                },
                origin: [0.0, 0.0, 10.0],
                euler_deg: [90.0, 45.0, 0.0],
            },
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 25.0],
            },
            ToolpathMove::Drill {
                xy: [0.0, 0.0],
                z_bottom: 0.0,
                r_plane: 12.0,
                peck_depth_mm: None,
                feed_mm_min: 180.0,
            },
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 25.0],
            },
        ],
        CamOperation::Indexed5Axis {
            work_plane: CamWorkPlane::from_plane(Plane::new(
                Point3::new(0.0, 0.0, 10.0),
                Vector3::new(0.0, (0.5_f64).sqrt(), (0.5_f64).sqrt()),
                Vector3::new(1.0, 0.0, 0.0),
            )),
            rotary_axes: RotaryConvention::Bc,
            sub_operation: Box::new(CamOperation::DrillCycle {
                hole_face_ids: vec![1],
                peck_depth_mm: None,
                retract_z_mm: 12.0,
            }),
        },
        drill.clone(),
    );

    let tp_drill = sample_toolpath(
        "drill_3ax",
        vec![
            ToolpathMove::Rapid {
                to: [5.0, 5.0, 25.0],
            },
            ToolpathMove::Drill {
                xy: [5.0, 5.0],
                z_bottom: 0.0,
                r_plane: 12.0,
                peck_depth_mm: None,
                feed_mm_min: 180.0,
            },
        ],
        CamOperation::DrillCycle {
            hole_face_ids: vec![2],
            peck_depth_mm: None,
            retract_z_mm: 12.0,
        },
        drill,
    );

    let text = rs274_text(
        &[&tp_indexed_ab, &tp_facing, &tp_indexed_bc, &tp_drill],
        GcodeOptions::default(),
    )
    .expect("mixed indexed + 3-axis RS-274 program");

    let lines: Vec<&str> = text.lines().collect();
    let idx_ab_end = lines
        .iter()
        .position(|&l| l == "G69")
        .expect("G69 after idx_ab");
    let face_op_start = lines
        .iter()
        .position(|l| l.starts_with("(OP face_3ax:"))
        .expect("face_3ax op header");
    assert_eq!(
        lines.get(idx_ab_end + 1),
        Some(&"G00 A0.000 B0.000"),
        "must restore A/B rotary axes to zero right after G69 before non-indexed facing:\n{text}"
    );
    assert!(
        idx_ab_end + 1 < face_op_start,
        "rotary reset must precede subsequent non-indexed op:\n{text}"
    );

    let idx_bc_end = lines
        .iter()
        .rposition(|&l| l == "G69")
        .expect("G69 after idx_bc");
    let drill_op_start = lines
        .iter()
        .position(|l| l.starts_with("(OP drill_3ax:"))
        .expect("drill_3ax op header");
    assert_eq!(
        lines.get(idx_bc_end + 1),
        Some(&"G00 B0.000 C0.000"),
        "must restore B/C rotary axes to zero right after G69 before non-indexed drilling:\n{text}"
    );
    assert!(
        idx_bc_end + 1 < drill_op_start,
        "B/C rotary reset must precede subsequent non-indexed drill op:\n{text}"
    );
}

#[test]
fn rs274_deduplicates_consecutive_identical_g00_rapids_and_preserves_retracts() {
    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 8000.0, 600.0, 180.0);
    let tp1 = sample_toolpath(
        "face_op1",
        vec![
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 25.0],
            },
            // Exact duplicate at op start (e.g. initial approach + first pass rapid)
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 25.0],
            },
            // Sub-ULP duplicate that formats identically
            ToolpathMove::Rapid {
                to: [0.00001, -0.00001, 25.0],
            },
            ToolpathMove::Linear {
                to: [0.0, 0.0, 10.0],
                feed_mm_min: 180.0,
            },
            ToolpathMove::Linear {
                to: [20.0, 0.0, 10.0],
                feed_mm_min: 600.0,
            },
            // Safe clearance retract back to the same XY/Z after cutting MUST be preserved
            ToolpathMove::Rapid {
                to: [0.0, 0.0, 25.0],
            },
            // Distinct rapid traverse MUST be preserved
            ToolpathMove::Rapid {
                to: [10.0, 0.0, 25.0],
            },
            // Redundant duplicate of the traverse MUST be dropped
            ToolpathMove::Rapid {
                to: [10.0, 0.0, 25.0],
            },
        ],
        CamOperation::Facing {
            stock_z_top_mm: 12.0,
            target_z_mm: 10.0,
            stepover_mm: 4.0,
            axial_depth_mm: 2.0,
        },
        flat.clone(),
    );
    let tp2 = sample_toolpath(
        "face_op2",
        vec![
            // New op starting at same coordinate as end of op1 MUST still emit its opening rapid
            ToolpathMove::Rapid {
                to: [10.0, 0.0, 25.0],
            },
            ToolpathMove::Linear {
                to: [10.0, 0.0, 9.0],
                feed_mm_min: 180.0,
            },
            ToolpathMove::Rapid {
                to: [10.0, 0.0, 25.0],
            },
        ],
        CamOperation::Facing {
            stock_z_top_mm: 10.0,
            target_z_mm: 9.0,
            stepover_mm: 4.0,
            axial_depth_mm: 1.0,
        },
        flat,
    );

    let text1 = rs274_text(&[&tp1, &tp2], GcodeOptions::default()).expect("rs274");
    let text2 = rs274_text(&[&tp1, &tp2], GcodeOptions::default()).expect("rs274 repeat");
    assert_eq!(text1, text2, "deduplicated RS-274 must be byte-identical");

    let lines: Vec<&str> = text1.lines().collect();
    for pair in lines.windows(2) {
        assert!(
            !(pair[0].starts_with("G00 ") && pair[0] == pair[1]),
            "duplicate consecutive G00 rapid line found: `{}`\n{text1}",
            pair[0]
        );
    }
    // Op1 opening rapid + post-cut retract both exist (2 occurrences of X0 Y0 Z25).
    assert_eq!(
        lines
            .iter()
            .filter(|&&l| l == "G00 X0.000 Y0.000 Z25.000")
            .count(),
        2,
        "opening rapid and post-cut safe retract must both be preserved:\n{text1}"
    );
    // Op1 traverse + Op2 opening rapid + Op2 final retract = 3 occurrences of X10 Y0 Z25.
    assert_eq!(
        lines
            .iter()
            .filter(|&&l| l == "G00 X10.000 Y0.000 Z25.000")
            .count(),
        3,
        "distinct traverse and subsequent operation opening/retract rapids must be preserved:\n{text1}"
    );
}
