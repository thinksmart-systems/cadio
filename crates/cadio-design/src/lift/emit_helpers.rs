//! Expression, constraint, placement, and assembly-step emission helpers for [`super::lift_document`].

use super::*;

pub(super) fn opt_str_owned(value: Option<&str>) -> String {
    match value {
        Some(text) => format!("Some({}.to_owned())", rust_str(text)),
        None => "None".to_owned(),
    }
}

pub(super) fn push_opt_vec3(
    w: &mut SourceWriter,
    coords: Option<[f64; 3]>,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    match coords {
        None => w.push_str("None"),
        Some(vec) => {
            w.push_str("Some([");
            push_vec3_fields(w, &vec, prefix, record, record_index, bindings);
            w.push_str("])");
        }
    }
}

pub(super) fn push_vec3_fields(
    w: &mut SourceWriter,
    coords: &[f64; 3],
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    for (idx, coord) in coords.iter().enumerate() {
        if idx > 0 {
            w.push_str(", ");
        }
        let path = format!("{prefix}[{idx}]");
        w.push_field(*coord, record, record_index, &path, &path, bindings);
    }
}

pub(super) fn push_plane_ref_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    plane_ref: &PlaneRef,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    imports.plane_ref = true;
    match plane_ref {
        PlaneRef::Named(name) => {
            w.push_str(&format!("PlaneRef::Named({}.to_owned())", rust_str(name)))
        }
        PlaneRef::Explicit(ep) => {
            imports.explicit_plane = true;
            w.push_str("PlaneRef::Explicit(ExplicitPlane { origin: [");
            push_vec3_fields(
                w,
                &ep.origin,
                &format!("{prefix}.origin"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], normal: [");
            push_vec3_fields(
                w,
                &ep.normal,
                &format!("{prefix}.normal"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], x_axis: ");
            match ep.x_axis {
                None => w.push_str("None"),
                Some(x) => w.push_str(&format!(
                    "Some([{}, {}, {}])",
                    fmt_f64(x[0]),
                    fmt_f64(x[1]),
                    fmt_f64(x[2]),
                )),
            }
            w.push_str(" })");
        }
    }
}

pub(super) fn push_direction_ref_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    dir_ref: &DirectionRef,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    imports.direction_ref = true;
    match dir_ref {
        DirectionRef::Named(name) => w.push_str(&format!(
            "DirectionRef::Named({}.to_owned())",
            rust_str(name)
        )),
        DirectionRef::Vector(vec) => {
            w.push_str("DirectionRef::Vector([");
            push_vec3_fields(w, vec, prefix, record, record_index, bindings);
            w.push_str("])");
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_sweep_curve_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    curve: &SweepCurve,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
) {
    imports.sweep_curve = true;
    match curve {
        SweepCurve::Line { start, end } => {
            w.push_str("SweepCurve::Line { start: [");
            push_vec3_fields(
                w,
                start,
                &format!("{prefix}.start"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], end: [");
            push_vec3_fields(
                w,
                end,
                &format!("{prefix}.end"),
                record,
                record_index,
                bindings,
            );
            w.push_str("] }");
        }
        SweepCurve::Circle {
            centre,
            normal,
            x_axis,
            radius,
            start,
            span,
        } => {
            w.push_str("SweepCurve::Circle { centre: [");
            push_vec3_fields(
                w,
                centre,
                &format!("{prefix}.centre"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], normal: [");
            push_vec3_fields(
                w,
                normal,
                &format!("{prefix}.normal"),
                record,
                record_index,
                bindings,
            );
            if let Some(x_axis) = x_axis {
                w.push_str("], x_axis: Some([");
                push_vec3_fields(
                    w,
                    x_axis,
                    &format!("{prefix}.x_axis"),
                    record,
                    record_index,
                    bindings,
                );
                w.push_str("]), radius: ");
            } else {
                w.push_str("], x_axis: None, radius: ");
            }
            let r_key = format!("{prefix}.radius");
            w.push_field(*radius, record, record_index, &r_key, &r_key, bindings);
            w.push_str(", start: ");
            let s_key = format!("{prefix}.start");
            w.push_field(*start, record, record_index, &s_key, &s_key, bindings);
            w.push_str(", span: ");
            let sp_key = format!("{prefix}.span");
            w.push_field(*span, record, record_index, &sp_key, &sp_key, bindings);
            w.push_str(" }");
        }
        SweepCurve::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            w.push_str("SweepCurve::Ellipse { centre: [");
            push_vec3_fields(
                w,
                centre,
                &format!("{prefix}.centre"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], normal: [");
            push_vec3_fields(
                w,
                normal,
                &format!("{prefix}.normal"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], x_axis: [");
            push_vec3_fields(
                w,
                x_axis,
                &format!("{prefix}.x_axis"),
                record,
                record_index,
                bindings,
            );
            w.push_str("], major: ");
            let maj_key = format!("{prefix}.major");
            w.push_field(*major, record, record_index, &maj_key, &maj_key, bindings);
            w.push_str(", minor: ");
            let min_key = format!("{prefix}.minor");
            w.push_field(*minor, record, record_index, &min_key, &min_key, bindings);
            w.push_str(", start: ");
            let s_key = format!("{prefix}.start");
            w.push_field(*start, record, record_index, &s_key, &s_key, bindings);
            w.push_str(", span: ");
            let sp_key = format!("{prefix}.span");
            w.push_field(*span, record, record_index, &sp_key, &sp_key, bindings);
            w.push_str(" }");
        }
        SweepCurve::Nurbs {
            degree,
            control,
            weights,
            knots,
        } => {
            w.push_str(&format!(
                "SweepCurve::Nurbs {{ degree: {degree}, control: vec!["
            ));
            for (idx, pt) in control.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str("[");
                push_vec3_fields(
                    w,
                    pt,
                    &format!("{prefix}.control[{idx}]"),
                    record,
                    record_index,
                    bindings,
                );
                w.push_str("]");
            }
            w.push_str("], weights: vec![");
            for (idx, w_val) in weights.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                let k = format!("{prefix}.weights[{idx}]");
                w.push_field(*w_val, record, record_index, &k, &k, bindings);
            }
            w.push_str("], knots: vec![");
            for (idx, k_val) in knots.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                let k = format!("{prefix}.knots[{idx}]");
                w.push_field(*k_val, record, record_index, &k, &k, bindings);
            }
            w.push_str("] }");
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_sweep_path_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    part_name: &str,
    path: &SweepPath,
    prefix: &str,
    record: &Record,
    record_index: usize,
    bindings: &LiftContext<'_>,
    as_enum: bool,
) {
    match path {
        SweepPath::Text(text) => {
            if as_enum {
                imports.cmd_imports.insert("SweepPath");
                w.push_str(&format!("SweepPath::Text({}.to_owned())", rust_str(text)));
            } else {
                let target = strip_part_prefix(part_name, text);
                w.push_str(&rust_str(target));
            }
        }
        SweepPath::Points(pts) => {
            if as_enum {
                imports.cmd_imports.insert("SweepPath");
                w.push_str("SweepPath::Points(vec![");
            } else {
                w.push_str("[");
            }
            for (idx, pt) in pts.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                w.push_str("[");
                push_vec3_fields(
                    w,
                    pt,
                    &format!("{prefix}[{idx}]"),
                    record,
                    record_index,
                    bindings,
                );
                w.push_str("]");
            }
            if as_enum {
                w.push_str("])");
            } else {
                w.push_str("]");
            }
        }
        SweepPath::Curve(curve) => {
            if as_enum {
                imports.cmd_imports.insert("SweepPath");
                w.push_str("SweepPath::Curve(Box::new(");
                push_sweep_curve_expr(w, imports, curve, prefix, record, record_index, bindings);
                w.push_str("))");
            } else {
                push_sweep_curve_expr(w, imports, curve, prefix, record, record_index, bindings);
            }
        }
    }
}

pub(super) fn emit_constrain_block(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    indent: &str,
    record_index: usize,
    record: &Record,
    constraints: &[crate::sketch::SketchConstraint],
) {
    w.push_line(&format!("{indent}.constrain(|c| {{"));
    emit_constraint_calls(
        w,
        imports,
        bindings,
        &format!("{indent}    "),
        record_index,
        record,
        constraints,
    );
    w.push_line(&format!("{indent}}})"));
}

pub(super) fn emit_constraint_calls(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    indent: &str,
    record_index: usize,
    record: &Record,
    constraints: &[crate::sketch::SketchConstraint],
) {
    let last_idx = constraints.len().saturating_sub(1);
    for (idx, c) in constraints.iter().enumerate() {
        let prefix = if idx == 0 {
            format!("{indent}c.")
        } else {
            format!("{indent} .")
        };
        w.push_str(&prefix);
        match c.kind {
            ConstraintKind::Fixed { vertex, x, y } => {
                w.push_str(&format!("fixed({vertex}, "));
                w.push_field(
                    x,
                    record,
                    record_index,
                    &format!("constraints[{idx}].x"),
                    "x",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    y,
                    record,
                    record_index,
                    &format!("constraints[{idx}].y"),
                    "y",
                    bindings,
                );
                w.push_str(")");
            }
            ConstraintKind::Horizontal { segment } => {
                w.push_str(&format!("horizontal({segment})"));
            }
            ConstraintKind::Vertical { segment } => {
                w.push_str(&format!("vertical({segment})"));
            }
            ConstraintKind::Distance { a, b, value } => {
                w.push_str(&format!("distance({a}, {b}, "));
                w.push_field(
                    value,
                    record,
                    record_index,
                    &format!("constraints[{idx}].value"),
                    "value",
                    bindings,
                );
                w.push_str(")");
            }
            ConstraintKind::Parallel { a, b } => {
                w.push_str(&format!("parallel({a}, {b})"));
            }
            ConstraintKind::Perpendicular { a, b } => {
                w.push_str(&format!("perpendicular({a}, {b})"));
            }
            ConstraintKind::Equal { a, b } => {
                w.push_str(&format!("equal({a}, {b})"));
            }
            ConstraintKind::Concentric { a, b } => {
                imports.arc_target = true;
                match b {
                    ArcTarget::SketchArc(seg) => {
                        w.push_str(&format!("concentric({a}, ArcTarget::SketchArc({seg}))"));
                    }
                    ArcTarget::ProjectedCircle { index, center } => {
                        w.push_str(&format!(
                            "concentric({a}, ArcTarget::ProjectedCircle {{ index: {index}, center: ["
                        ));
                        w.push_field(
                            center[0],
                            record,
                            record_index,
                            &format!("constraints[{idx}].b.projected_circle.center.x"),
                            "x",
                            bindings,
                        );
                        w.push_str(", ");
                        w.push_field(
                            center[1],
                            record,
                            record_index,
                            &format!("constraints[{idx}].b.projected_circle.center.y"),
                            "y",
                            bindings,
                        );
                        w.push_str("] })");
                    }
                }
            }
            ConstraintKind::Tangent { line, arc } => {
                w.push_str(&format!("tangent({line}, {arc})"));
            }
            ConstraintKind::Radius { arc, value } => {
                w.push_str(&format!("radius({arc}, "));
                w.push_field(
                    value,
                    record,
                    record_index,
                    &format!("constraints[{idx}].value"),
                    "value",
                    bindings,
                );
                w.push_str(")");
            }
        }
        if idx == last_idx {
            w.push_line(";");
        } else {
            w.push_line("");
        }
    }
}

pub(super) fn emit_placement_expr(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    [x, y, z]: [f64; 3],
    angles: [f64; 3],
) {
    if x == 0.0
        && y == 0.0
        && z == 0.0
        && !bindings.has(&record.id, "x")
        && !bindings.has(&record.id, "y")
        && !bindings.has(&record.id, "z")
    {
        w.push_str("Placement::origin()");
    } else {
        imports.mm = true;
        w.push_str("Placement::at(mm(");
        w.push_field(x, record, record_index, "x", "x", bindings);
        w.push_str("), mm(");
        w.push_field(y, record, record_index, "y", "y", bindings);
        w.push_str("), mm(");
        w.push_field(z, record, record_index, "z", "z", bindings);
        w.push_str("))");
    }
    emit_angles(w, bindings, record, record_index, angles);
}

pub(super) fn emit_angles(
    w: &mut SourceWriter,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    angles: [f64; 3],
) {
    for ((key, method), value) in [("spin", "turned"), ("tilt", "tilted"), ("roll", "rolled")]
        .into_iter()
        .zip(angles)
    {
        if value != 0.0 || bindings.has(&record.id, key) {
            w.push_str(&format!(".{method}("));
            w.push_field(value, record, record_index, key, key, bindings);
            w.push_str(")");
        }
    }
}

pub(super) fn emit_assembly_step(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    record_index: usize,
    record: &Record,
    entity_ids: &[String],
) -> Result<(), String> {
    match record.command.as_str() {
        OCCURRENCE => {
            let p: OccurrenceParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {OCCURRENCE} params: {e}"))?;
            let start_line = w.current_line();
            let place_method = if p.flexible {
                "place_flexible"
            } else {
                "place"
            };
            w.push_str(&format!(
                "    assembly = assembly.{place_method}({}, ",
                rust_str(bindings.definition(&p.definition)?)
            ));
            emit_placement_expr(
                w,
                imports,
                bindings,
                record,
                record_index,
                [p.x, p.y, p.z],
                [p.spin, p.tilt, p.roll],
            );
            w.push_line(&format!(", {})?;", p.quantity.max(1)));
            if p.grounded {
                let raw_id = record
                    .resolved
                    .get("created")
                    .and_then(|ids| ids.first())
                    .map(String::as_str)
                    .unwrap_or(&record.id);
                let grounded_id = bindings.definition(raw_id)?;
                w.push_line(&format!(
                    "    assembly = assembly.ground({});",
                    rust_str(grounded_id)
                ));
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(())
        }
        FIT => {
            let p: FitParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FIT} params: {e}"))?;
            let start_line = w.current_line();
            w.push_str(&format!(
                "    assembly = assembly.fit({}, {}, mm(",
                rust_str(bindings.definition(&p.a)?),
                rust_str(bindings.definition(&p.b)?)
            ));
            w.push_field(
                p.declared,
                record,
                record_index,
                "declared",
                "declared",
                bindings,
            );
            w.push_str("), mm(");
            w.push_field(
                p.tolerance,
                record,
                record_index,
                "tolerance",
                "tolerance",
                bindings,
            );
            w.push_line("))?;");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(())
        }
        MATE => {
            let p = bindings.placed_mate(record)?;
            if super::assembly_advanced::emit_advanced_mate(
                w,
                imports,
                bindings,
                record_index,
                record,
                &p,
                entity_ids,
            ) {
                return Ok(());
            }
            imports.mate = true;
            let start_line = w.current_line();
            w.push_str(&format!(
                "    assembly = assembly.mate({}, ",
                rust_str(&p.id)
            ));
            emit_topology_anchor(w, bindings, record, "parent", &p.parent);
            w.push_str(", ");
            emit_topology_anchor(w, bindings, record, "child", &p.child);
            w.push_str(", ");
            emit_mate_kind(w, bindings, record, record_index, &p.kind);
            w.push_line(")?;");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(())
        }
        PATTERN_LINEAR | PATTERN_CIRCULAR => {
            pattern::emit(w, imports, bindings, record_index, record, entity_ids)
        }
        other => Err(format!("`{other}` has no typed `cadio-design` constructor")),
    }
}

pub(super) fn emit_anchor_vec3(
    w: &mut SourceWriter,
    bindings: &LiftContext<'_>,
    record: &Record,
    prefix: &str,
    values: [f64; 3],
) {
    w.push_str("[");
    for (idx, value) in values.iter().enumerate() {
        if idx > 0 {
            w.push_str(", ");
        }
        w.push_coord(*value, record, &format!("{prefix}[{idx}]"), bindings);
    }
    w.push_str("]");
}

pub(super) fn emit_topology_anchor(
    w: &mut SourceWriter,
    bindings: &LiftContext<'_>,
    record: &Record,
    role: &str,
    anchor: &TopologyAnchor,
) {
    w.push_str(&format!(
        "TopologyAnchor::new({}, ",
        rust_str(&anchor.entity)
    ));
    emit_anchor_vec3(
        w,
        bindings,
        record,
        &format!("{role}.origin"),
        anchor.origin,
    );
    w.push_str(", ");
    emit_anchor_vec3(
        w,
        bindings,
        record,
        &format!("{role}.normal"),
        anchor.normal,
    );
    w.push_str(", ");
    emit_anchor_vec3(
        w,
        bindings,
        record,
        &format!("{role}.ref_axis"),
        anchor.ref_axis,
    );
    w.push_str(&format!(", {})", rust_str(&anchor.label)));
}

pub(super) fn emit_mate_kind(
    w: &mut SourceWriter,
    bindings: &LiftContext<'_>,
    record: &Record,
    record_index: usize,
    kind: &MateKind,
) {
    match kind {
        MateKind::Coincident => w.push_str("MateKind::Coincident"),
        MateKind::Concentric => w.push_str("MateKind::Concentric"),
        MateKind::Parallel => w.push_str("MateKind::Parallel"),
        MateKind::Perpendicular => w.push_str("MateKind::Perpendicular"),
        MateKind::FreeRevolute => w.push_str("MateKind::FreeRevolute"),
        MateKind::FreeSlider => w.push_str("MateKind::FreeSlider"),
        MateKind::Distance { value } => {
            w.push_str("MateKind::Distance { value: ");
            w.push_field(
                *value,
                record,
                record_index,
                "kind.value",
                "value",
                bindings,
            );
            w.push_str(" }");
        }
        MateKind::Angle { degrees } => {
            w.push_str("MateKind::Angle { degrees: ");
            w.push_field(
                *degrees,
                record,
                record_index,
                "kind.degrees",
                "degrees",
                bindings,
            );
            w.push_str(" }");
        }
        MateKind::Revolute { angle } => {
            w.push_str("MateKind::Revolute { angle: ");
            w.push_field(
                *angle,
                record,
                record_index,
                "kind.angle",
                "angle",
                bindings,
            );
            w.push_str(" }");
        }
        MateKind::Slider { offset } => {
            w.push_str("MateKind::Slider { offset: ");
            w.push_field(
                *offset,
                record,
                record_index,
                "kind.offset",
                "offset",
                bindings,
            );
            w.push_str(" }");
        }
        MateKind::Fastened { offset, angles } => {
            w.push_str("MateKind::Fastened { offset: [");
            for (idx, val) in offset.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                let path = format!("kind.offset[{idx}]");
                w.push_field(*val, record, record_index, &path, &path, bindings);
            }
            w.push_str("], angles: [");
            for (idx, val) in angles.iter().enumerate() {
                if idx > 0 {
                    w.push_str(", ");
                }
                let path = format!("kind.angles[{idx}]");
                w.push_field(*val, record, record_index, &path, &path, bindings);
            }
            w.push_str("] }");
        }
        MateKind::Gear { .. }
        | MateKind::RackAndPinion { .. }
        | MateKind::CamFollower { .. }
        | MateKind::LimitDistance { .. }
        | MateKind::LimitAngle { .. } => {
            w.push_str("MateKind::Coincident");
        }
    }
}

pub(super) fn emit_unlifted_comment(
    w: &mut SourceWriter,
    indent: &str,
    record_index: usize,
    record: &Record,
    reason: String,
    entity_ids: &[String],
) {
    let line = w.current_line();
    let compact = serde_json::to_string(&record.params).unwrap_or_else(|_| "{}".to_owned());
    w.push_line(&format!(
        "{indent}// unlifted: {} {} {}",
        record.id, record.command, compact
    ));
    w.record_line_range(line, line, record_index, &record.id, entity_ids);
    w.unlifted.push(UnliftedRecord {
        record_index,
        record_id: record.id.clone(),
        command: record.command.clone(),
        reason,
    });
}

pub(super) fn reason_owned(record: &Record, reason: &str) -> String {
    if reason.is_empty() {
        reason_for_unlifted(record)
    } else {
        reason.to_owned()
    }
}

pub(super) fn reason_for_unlifted(record: &Record) -> String {
    format!(
        "`{}` is a shell/session command without a typed `cadio-design` builder",
        record.command
    )
}
