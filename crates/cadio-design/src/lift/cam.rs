//! Lossless lifting of `doc.generate_toolpath` records into idiomatic `cadio-design::cam` Rust DSL.

use cadio_model::commands::{GENERATE_TOOLPATH, GenerateToolpathParams};
use cadio_model::{
    CamOperation, DEFAULT_GOUGE_TOLERANCE_MM, DEFAULT_SAFE_Z_MM, Record, RotaryConvention,
    ToolKind, ToolSpec,
};

use super::*;

/// Lift a `doc.generate_toolpath` record into `.cam_toolpath(id, CamSetup::...)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_cam_feature(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    part_name: &str,
    record_index: usize,
    record: &Record,
    feature_id: &str,
    entity_ids: &[String],
) -> Result<Option<String>, String> {
    let params: GenerateToolpathParams = serde_json::from_value(record.params.clone())
        .map_err(|e| format!("invalid {GENERATE_TOOLPATH} params: {e}"))?;
    params.validate()?;

    imports.cam_dsl = true;
    let start_line = w.current_line();
    w.push_line("        .cam_toolpath(");
    w.push_line(&format!("            {},", rust_str(feature_id)));
    let setup_expr = format_operation_expr(&params.tool, &params.operation, imports);
    w.push_line(&format!("            {setup_expr}"));
    if let Some(name) = params.name.as_deref() {
        w.push_line(&format!("                .named({})", rust_str(name)));
    }
    if let Some(body) = params.body_id.as_deref() {
        let local_body = strip_part_prefix(part_name, body);
        w.push_line(&format!(
            "                .on_body({})",
            rust_str(local_body)
        ));
    }
    if (params.safe_z_mm - DEFAULT_SAFE_Z_MM).abs() > 1e-12 {
        w.push_line(&format!(
            "                .safe_z_mm({})",
            fmt_f64(params.safe_z_mm)
        ));
    }
    if (params.gouge_tolerance_mm - DEFAULT_GOUGE_TOLERANCE_MM).abs() > 1e-12 {
        w.push_line(&format!(
            "                .gouge_tolerance_mm({})",
            fmt_f64(params.gouge_tolerance_mm)
        ));
    }
    w.push_line("        )");

    let end_line = w.current_line() - 1;
    w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
    Ok(None)
}

fn format_tool_expr(tool: &ToolSpec) -> String {
    let mut expr = match tool.kind {
        ToolKind::FlatEndMill => format!(
            "ToolSpec::flat_end_mill({}, {}, {}, {}, {}, {})",
            tool.tool_number,
            fmt_f64(tool.diameter_mm),
            fmt_f64(tool.flute_length_mm),
            fmt_f64(tool.spindle_rpm),
            fmt_f64(tool.feed_mm_min),
            fmt_f64(tool.plunge_mm_min),
        ),
        ToolKind::BallEndMill => format!(
            "ToolSpec::ball_end_mill({}, {}, {}, {}, {}, {})",
            tool.tool_number,
            fmt_f64(tool.diameter_mm),
            fmt_f64(tool.flute_length_mm),
            fmt_f64(tool.spindle_rpm),
            fmt_f64(tool.feed_mm_min),
            fmt_f64(tool.plunge_mm_min),
        ),
        ToolKind::Drill => format!(
            "ToolSpec::drill({}, {}, {}, {}, {})",
            tool.tool_number,
            fmt_f64(tool.diameter_mm),
            fmt_f64(tool.flute_length_mm),
            fmt_f64(tool.spindle_rpm),
            fmt_f64(tool.plunge_mm_min),
        ),
    };
    if tool.kind == ToolKind::FlatEndMill && tool.corner_radius_mm.abs() > 1e-12 {
        expr.push_str(&format!(
            ".with_corner_radius_mm({})",
            fmt_f64(tool.corner_radius_mm)
        ));
    }
    if tool.kind == ToolKind::Drill {
        if tool.corner_radius_mm.abs() > 1e-12 {
            expr.push_str(&format!(
                ".with_corner_radius_mm({})",
                fmt_f64(tool.corner_radius_mm)
            ));
        }
        if (tool.feed_mm_min - tool.plunge_mm_min).abs() > 1e-12 {
            expr.push_str(&format!(".with_feed_mm_min({})", fmt_f64(tool.feed_mm_min)));
        }
    }
    expr
}

fn format_operation_expr(tool: &ToolSpec, op: &CamOperation, imports: &mut UsedImports) -> String {
    let tool_expr = format_tool_expr(tool);
    match op {
        CamOperation::Facing {
            stock_z_top_mm,
            target_z_mm,
            stepover_mm,
            axial_depth_mm,
        } => format!(
            "CamSetup::facing({tool_expr}, {}, {}, {}, {})",
            fmt_f64(*stock_z_top_mm),
            fmt_f64(*target_z_mm),
            fmt_f64(*stepover_mm),
            fmt_f64(*axial_depth_mm),
        ),
        CamOperation::Pocket25D {
            floor_face_id,
            stepover_mm,
            axial_depth_mm,
            finish_allowance_mm,
        } => format!(
            "CamSetup::pocket_25d({tool_expr}, {floor_face_id}, {}, {}, {})",
            fmt_f64(*stepover_mm),
            fmt_f64(*axial_depth_mm),
            fmt_f64(*finish_allowance_mm),
        ),
        CamOperation::Contour25D {
            profile_face_id,
            edge_ids,
            depth_mm,
            axial_depth_mm,
            climb,
        } => {
            if let Some(fid) = profile_face_id {
                format!(
                    "CamSetup::contour_25d({tool_expr}, {fid}, {}, {}, {climb})",
                    fmt_f64(*depth_mm),
                    fmt_f64(*axial_depth_mm),
                )
            } else {
                let ids = edge_ids
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "CamSetup::contour_edges_25d({tool_expr}, vec![{ids}], {}, {}, {climb})",
                    fmt_f64(*depth_mm),
                    fmt_f64(*axial_depth_mm),
                )
            }
        }
        CamOperation::DrillCycle {
            hole_face_ids,
            peck_depth_mm,
            retract_z_mm,
        } => {
            let ids = hole_face_ids
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let peck = match peck_depth_mm {
                Some(p) => format!("Some({})", fmt_f64(*p)),
                None => "None".to_owned(),
            };
            format!(
                "CamSetup::drill_cycle({tool_expr}, vec![{ids}], {peck}, {})",
                fmt_f64(*retract_z_mm),
            )
        }
        CamOperation::BallEnd3Axis {
            target_face_ids,
            target_scallop_mm,
            step_along_mm,
        } => {
            let ids = target_face_ids
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "CamSetup::ball_end_3axis({tool_expr}, vec![{ids}], {}, {})",
                fmt_f64(*target_scallop_mm),
                fmt_f64(*step_along_mm),
            )
        }
        CamOperation::Indexed5Axis {
            work_plane,
            rotary_axes,
            sub_operation,
        } => {
            imports.cam_indexed = true;
            let rotary_word = match rotary_axes {
                RotaryConvention::Ab => "RotaryConvention::Ab",
                RotaryConvention::Bc => "RotaryConvention::Bc",
            };
            let plane_expr = format!(
                "CamWorkPlane::new([{}, {}, {}], [{}, {}, {}], [{}, {}, {}])",
                fmt_f64(work_plane.origin[0]),
                fmt_f64(work_plane.origin[1]),
                fmt_f64(work_plane.origin[2]),
                fmt_f64(work_plane.normal[0]),
                fmt_f64(work_plane.normal[1]),
                fmt_f64(work_plane.normal[2]),
                fmt_f64(work_plane.x_axis[0]),
                fmt_f64(work_plane.x_axis[1]),
                fmt_f64(work_plane.x_axis[2]),
            );
            let sub_expr = format_operation_expr(tool, sub_operation, imports);
            format!("CamSetup::indexed_5axis({plane_expr}, {rotary_word}, {sub_expr})")
        }
    }
}

fn fmt_f64(v: f64) -> String {
    let clean = if v.abs() < 1e-12 { 0.0 } else { v };
    if clean.fract() == 0.0 {
        format!("{clean:.1}")
    } else {
        format!("{clean}")
    }
}
