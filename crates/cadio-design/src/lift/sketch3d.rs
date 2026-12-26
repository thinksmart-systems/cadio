//! Lossless lifting for Constrained 3D Sketch commands (`doc.create_sketch_3d`,
//! `sketch3d.add_line`, `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`),
//! hollow-tube / 3D-sketch sweeps, and `Weldment::build` structural frames.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::commands::{
    COPE_MEMBER, CREATE_SKETCH_3D, CopeMemberParams, CreateSketch3DParams, PlaneRef,
    SKETCH3D_ADD_ARC, SKETCH3D_ADD_LINE, SKETCH3D_ADD_SPLINE, SKETCH3D_CONSTRAIN,
    Sketch3DAddArcParams, Sketch3DAddLineParams, Sketch3DAddSplineParams, Sketch3DConstrainParams,
    Sketch3DConstraintSpec, SweepParams, TRIM_MEMBER, TrimMemberKind, TrimMemberParams,
    WELD_CALLOUT, WELD_MEMBER, WeldMemberParams,
};
use cadio_model::{Axis3D, Document, Record, WeldCallout, WeldKind, WeldStandard};

use super::*;

/// Paired follow-up `sketch3d.*` operations grouped onto a `doc.create_sketch_3d` record.
pub(super) struct GroupedSketch3D<'a> {
    pub(super) ops: Vec<(usize, &'a Record)>,
}

/// Pre-pair `doc.create_sketch_3d` records with their matching `sketch3d.add_*` and
/// `sketch3d.constrain` records in the same part so they lift into a single clean
/// `.sketch_3d(id, Sketch3D::new()...)` call.
pub(super) fn group_sketch3d_records<'a>(
    part_name: &str,
    items: &[(usize, &'a Record, String)],
    chosen_ids: &BTreeMap<usize, String>,
) -> (BTreeMap<usize, GroupedSketch3D<'a>>, BTreeSet<usize>) {
    let mut sketch_by_key: BTreeMap<String, usize> = BTreeMap::new();
    let mut grouped: BTreeMap<usize, GroupedSketch3D<'a>> = BTreeMap::new();
    let mut consumed: BTreeSet<usize> = BTreeSet::new();

    for &(record_index, record, ref raw_feat_id) in items {
        match record.command.as_str() {
            CREATE_SKETCH_3D => {
                if serde_json::from_value::<CreateSketch3DParams>(record.params.clone()).is_ok() {
                    sketch_by_key.insert(record.id.clone(), record_index);
                    sketch_by_key.insert(raw_feat_id.clone(), record_index);
                    if let Some(chosen) = chosen_ids.get(&record_index) {
                        sketch_by_key.insert(chosen.clone(), record_index);
                        sketch_by_key.insert(format!("{part_name}/{chosen}"), record_index);
                    }
                    if let Some(created) = record.resolved.get("created") {
                        for cid in created {
                            sketch_by_key.insert(cid.clone(), record_index);
                            sketch_by_key
                                .insert(strip_part_prefix(part_name, cid).to_owned(), record_index);
                        }
                    }
                    grouped.insert(record_index, GroupedSketch3D { ops: Vec::new() });
                }
            }
            SKETCH3D_ADD_LINE | SKETCH3D_ADD_ARC | SKETCH3D_ADD_SPLINE | SKETCH3D_CONSTRAIN => {
                if let Some(target_id) = record.params.get("id").and_then(serde_json::Value::as_str)
                {
                    let stripped = strip_part_prefix(part_name, target_id);
                    if let Some(&owner_idx) = sketch_by_key
                        .get(target_id)
                        .or_else(|| sketch_by_key.get(stripped))
                        && let Some(group) = grouped.get_mut(&owner_idx)
                    {
                        group.ops.push((record_index, record));
                        consumed.insert(record_index);
                    }
                }
            }
            _ => {}
        }
    }

    (grouped, consumed)
}

/// Lift a `doc.create_sketch_3d` record together with all grouped `sketch3d.*` operations.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_sketch3d_feature(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    record_index: usize,
    record: &Record,
    feature_id: &str,
    entity_ids: &[String],
    grouped: Option<&GroupedSketch3D<'_>>,
) -> Result<Option<String>, String> {
    let create: CreateSketch3DParams = serde_json::from_value(record.params.clone())
        .map_err(|e| format!("invalid {CREATE_SKETCH_3D} params: {e}"))?;
    imports.sketch3d = true;
    let start_line = w.current_line();
    w.push_line("        .sketch_3d(");
    w.push_line(&format!("            {},", rust_str(feature_id)));
    w.push_line("            Sketch3D::new()");
    if let Some(name) = create.name.as_deref() {
        w.push_line(&format!("                .named({})", rust_str(name)));
    }
    for pt in &create.points {
        w.push_line(&format!(
            "                .point([{}, {}, {}])",
            fmt_f64(pt[0]),
            fmt_f64(pt[1]),
            fmt_f64(pt[2])
        ));
    }

    if let Some(group) = grouped {
        for &(op_idx, op_rec) in &group.ops {
            let op_start = w.current_line();
            match op_rec.command.as_str() {
                SKETCH3D_ADD_LINE => {
                    let p: Sketch3DAddLineParams = serde_json::from_value(op_rec.params.clone())
                        .map_err(|e| format!("invalid {SKETCH3D_ADD_LINE} params: {e}"))?;
                    match (p.start_id, p.end_id, p.start, p.end) {
                        (Some(s), Some(e), None, None) => {
                            w.push_line(&format!("                .line_3d({s}, {e})"));
                        }
                        (None, None, Some(s), Some(e)) => {
                            w.push_line(&format!(
                                "                .line_3d_pts({}, {})",
                                fmt_vec3(s),
                                fmt_vec3(e)
                            ));
                        }
                        (Some(s), None, None, Some(e)) => {
                            w.push_line(&format!(
                                "                .line_3d_from({s}, {})",
                                fmt_vec3(e)
                            ));
                        }
                        _ => {
                            return Err(
                                "unsupported mixed sketch3d.add_line endpoint form".to_owned()
                            );
                        }
                    }
                }
                SKETCH3D_ADD_ARC => {
                    let p: Sketch3DAddArcParams = serde_json::from_value(op_rec.params.clone())
                        .map_err(|e| format!("invalid {SKETCH3D_ADD_ARC} params: {e}"))?;
                    match (p.start_id, p.mid_id, p.end_id, p.start, p.mid, p.end) {
                        (Some(s), Some(m), Some(e), None, None, None) => {
                            w.push_line(&format!("                .arc_3d({s}, {m}, {e})"));
                        }
                        (None, None, None, Some(s), Some(m), Some(e)) => {
                            w.push_line(&format!(
                                "                .arc_3d_pts({}, {}, {})",
                                fmt_vec3(s),
                                fmt_vec3(m),
                                fmt_vec3(e)
                            ));
                        }
                        (Some(s), None, None, None, Some(m), Some(e)) => {
                            w.push_line(&format!(
                                "                .arc_3d_from({s}, {}, {})",
                                fmt_vec3(m),
                                fmt_vec3(e)
                            ));
                        }
                        _ => {
                            return Err(
                                "unsupported mixed sketch3d.add_arc endpoint form".to_owned()
                            );
                        }
                    }
                }
                SKETCH3D_ADD_SPLINE => {
                    let p: Sketch3DAddSplineParams = serde_json::from_value(op_rec.params.clone())
                        .map_err(|e| format!("invalid {SKETCH3D_ADD_SPLINE} params: {e}"))?;
                    if let Some(ids) = &p.point_ids {
                        let degree = p.degree.unwrap_or_else(|| (ids.len() - 1).min(3));
                        let list = ids
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        let method = if p.closed {
                            "spline_3d_closed"
                        } else {
                            "spline_3d"
                        };
                        w.push_line(&format!("                .{method}([{list}], {degree})"));
                    } else if let Some(pts) = &p.points {
                        if p.start_id.is_some() || p.end_id.is_some() || p.closed {
                            return Err(
                                "unsupported inline spline with start_id/end_id/closed".to_owned()
                            );
                        }
                        let degree = p.degree.unwrap_or_else(|| (pts.len() - 1).min(3));
                        let list = pts
                            .iter()
                            .map(|pt| fmt_vec3(*pt))
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_line(&format!(
                            "                .spline_3d_pts([{list}], {degree})"
                        ));
                    } else {
                        return Err("spline missing points/point_ids".to_owned());
                    }
                }
                SKETCH3D_CONSTRAIN => {
                    let p: Sketch3DConstrainParams = serde_json::from_value(op_rec.params.clone())
                        .map_err(|e| format!("invalid {SKETCH3D_CONSTRAIN} params: {e}"))?;
                    for spec in p.all_constraints() {
                        emit_constraint_spec(w, imports, spec);
                    }
                }
                _ => {}
            }
            let op_end = w.current_line().saturating_sub(1);
            let op_entities = collect_entity_ids(op_rec);
            w.record_line_range(op_start, op_end, op_idx, &op_rec.id, &op_entities);
        }
    }

    w.push_line("        )");
    let end_line = w.current_line() - 1;
    w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
    Ok(Some(feature_id.to_owned()))
}

fn emit_constraint_spec(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    spec: &Sketch3DConstraintSpec,
) {
    match spec {
        Sketch3DConstraintSpec::Fixed { point, target } => {
            w.push_line(&format!(
                "                .fixed({point}, {})",
                fmt_vec3(*target)
            ));
        }
        Sketch3DConstraintSpec::Coincident { a, b } => {
            w.push_line(&format!("                .coincident({a}, {b})"));
        }
        Sketch3DConstraintSpec::AlongAxis { line, axis } => {
            imports.axis3d = true;
            let ax = match axis {
                Axis3D::X => "Axis3D::X".to_owned(),
                Axis3D::Y => "Axis3D::Y".to_owned(),
                Axis3D::Z => "Axis3D::Z".to_owned(),
                Axis3D::Direction { dir } => format!("Axis3D::direction({})", fmt_vec3(*dir)),
            };
            w.push_line(&format!("                .along_axis({line}, {ax})"));
        }
        Sketch3DConstraintSpec::Distance { a, b, value } => {
            w.push_line(&format!(
                "                .distance({a}, {b}, {})",
                fmt_f64(*value)
            ));
        }
        Sketch3DConstraintSpec::Parallel { a, b } => {
            w.push_line(&format!("                .parallel({a}, {b})"));
        }
        Sketch3DConstraintSpec::Perpendicular { a, b } => {
            w.push_line(&format!("                .perpendicular({a}, {b})"));
        }
        Sketch3DConstraintSpec::Tangent { a, b, at } => {
            w.push_line(&format!("                .tangent({a}, {b}, {at})"));
        }
        Sketch3DConstraintSpec::EqualLength { a, b } => {
            w.push_line(&format!("                .equal_length({a}, {b})"));
        }
        Sketch3DConstraintSpec::OnPlane { point, plane } => match plane {
            PlaneRef::Named(word) => {
                w.push_line(&format!(
                    "                .on_plane({point}, {})",
                    rust_str(word)
                ));
            }
            PlaneRef::Explicit(exp) => {
                imports.plane_ref = true;
                imports.explicit_plane = true;
                let x_ax = match exp.x_axis {
                    Some(v) => format!("Some({})", fmt_vec3(v)),
                    None => "None".to_owned(),
                };
                w.push_line(&format!(
                    "                .on_plane({point}, PlaneRef::Explicit(ExplicitPlane {{ origin: {}, normal: {}, x_axis: {x_ax} }}))",
                    fmt_vec3(exp.origin),
                    fmt_vec3(exp.normal)
                ));
            }
        },
        Sketch3DConstraintSpec::Angle { a, b, degrees } => {
            w.push_line(&format!(
                "                .angle({a}, {b}, {})",
                fmt_f64(*degrees)
            ));
        }
    }
}

/// Lift a `doc.sweep` record that carries `spine_sketch_3d` and/or `inner_radius` (hollow tube).
#[allow(clippy::too_many_arguments)]
pub(super) fn try_emit_sketch3d_or_hollow_sweep(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    part_name: &str,
    record_index: usize,
    record: &Record,
    feature_id: &str,
    entity_ids: &[String],
    p: &SweepParams,
) -> Result<Option<Option<String>>, String> {
    if p.spine_sketch_3d.is_none() && p.inner_radius.is_none() {
        return Ok(None);
    }
    let start_line = w.current_line();
    let spine_expr = if let Some(sk_id) = &p.spine_sketch_3d {
        imports.sketch3d = true;
        let local = strip_part_prefix(part_name, sk_id);
        format!("Sketch3DRef::new({})", rust_str(local))
    } else if let Some(curve) = p.spine.as_deref() {
        let mut tmp = SourceWriter::default();
        push_sweep_curve_expr(
            &mut tmp,
            imports,
            curve,
            "spine",
            record,
            record_index,
            bindings,
        );
        tmp.buf
    } else {
        return Err("hollow sweep requires `spine_sketch_3d` or `spine`".to_owned());
    };

    if let Some(inner_r) = p.inner_radius {
        let outer_r = extract_circle_radius_from_source(p.source.as_ref())
            .ok_or_else(|| "hollow sweep missing circular `source` radius".to_owned())?;
        w.push_str(&format!(
            "        .sweep_hollow_tube({}, ",
            rust_str(feature_id)
        ));
        w.push_num(outer_r, record_index, "outer_radius");
        w.push_str(", ");
        w.push_field(
            inner_r,
            record,
            record_index,
            "inner_radius",
            "inner_radius",
            bindings,
        );
        w.push_line(&format!(", {spine_expr})"));
    } else if let Some(outer_r) = extract_circle_radius_from_source(p.source.as_ref()) {
        imports.profile = true;
        w.push_line(&format!(
            "        .sweep({}, Profile::circle({}), {spine_expr})",
            rust_str(feature_id),
            fmt_f64(outer_r)
        ));
    } else if let Some(profile) = p.profile.as_deref().or(p.on.as_deref()) {
        let local_prof = strip_part_prefix(part_name, profile);
        w.push_line(&format!(
            "        .sweep({}, {}, {spine_expr})",
            rust_str(feature_id),
            rust_str(local_prof)
        ));
    } else {
        return Err(
            "sweep with `spine_sketch_3d` has unsupported inline source profile".to_owned(),
        );
    }

    let end_line = w.current_line() - 1;
    w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
    Ok(Some(Some(feature_id.to_owned())))
}

fn extract_circle_radius_from_source(
    source: Option<&cadio_model::commands::SweepSourceRecipe>,
) -> Option<f64> {
    let src = source?;
    let pts = src.params.get("points")?.as_array()?;
    let first = pts.first()?.as_array()?;
    let x = first.first()?.as_f64()?;
    let y = first.get(1)?.as_f64()?;
    let r = x.hypot(y);
    (r.is_finite() && r > 0.0).then_some(r)
}

/// Check whether a part group consists exclusively of structural weldment records
/// (`doc.weld_member`, `doc.trim_member`, `doc.cope_member`, `doc.weld_callout`).
pub(super) fn is_weldment_group(items: &[(usize, &Record, String)]) -> bool {
    !items.is_empty()
        && items.iter().all(|(_, rec, _)| {
            matches!(
                rec.command.as_str(),
                WELD_MEMBER | TRIM_MEMBER | COPE_MEMBER | WELD_CALLOUT
            )
        })
}

/// Emit a lossless `pub fn <name>() -> Weldment` function for a structural weldment group.
pub(super) fn emit_weldment_fn(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    document: &Document,
    weldment_name: &str,
    fn_name: &str,
    items: &[(usize, &Record, String)],
) {
    imports.weldment = true;
    imports.profile = true;
    w.push_line("");
    w.push_line(&format!("/// Weldment `{weldment_name}`."));
    w.push_line(&format!("pub fn {fn_name}() -> Weldment {{"));
    w.push_line(&format!(
        "    Weldment::build({}, |w| {{",
        rust_str(weldment_name)
    ));

    for &(record_index, record, ref raw_feat_id) in items {
        let start_line = w.current_line();
        let entity_ids = collect_entity_ids(record);
        match record.command.as_str() {
            WELD_MEMBER => {
                match serde_json::from_value::<WeldMemberParams>(record.params.clone()) {
                    Ok(p) => {
                        let local = strip_part_prefix(weldment_name, raw_feat_id);
                        let prof_expr = format_weld_profile_expr(&p);
                        if p.roll_deg.abs() > 1e-12 {
                            w.push_line(&format!(
                                "        w.member_rolled({}, &{prof_expr}, {}, {}, {});",
                                rust_str(local),
                                fmt_vec3(p.start),
                                fmt_vec3(p.end),
                                fmt_f64(p.roll_deg)
                            ));
                        } else {
                            w.push_line(&format!(
                                "        w.member({}, &{prof_expr}, {}, {});",
                                rust_str(local),
                                fmt_vec3(p.start),
                                fmt_vec3(p.end)
                            ));
                        }
                        if let Some(mat) = document.entity_materials.get(&record.id) {
                            w.push_line(&format!("        // material `{mat}` on `{}`", record.id));
                        }
                    }
                    Err(err) => {
                        emit_unlifted_comment(
                            w,
                            "        ",
                            record_index,
                            record,
                            format!("invalid {WELD_MEMBER}: {err}"),
                            &entity_ids,
                        );
                    }
                }
            }
            TRIM_MEMBER => {
                match serde_json::from_value::<TrimMemberParams>(record.params.clone()) {
                    Ok(p) => {
                        if let Some(target) = p.target.as_deref() {
                            imports.joint_kind = true;
                            let m_local = strip_part_prefix(weldment_name, &p.member);
                            let t_local = strip_part_prefix(weldment_name, target);
                            let kind = match p.kind {
                                TrimMemberKind::Miter => "JointKind::Miter",
                                TrimMemberKind::Butt => "JointKind::Butt",
                            };
                            w.push_line(&format!(
                                "        w.trim({}, {}, {kind});",
                                rust_str(m_local),
                                rust_str(t_local)
                            ));
                        } else {
                            emit_unlifted_comment(
                                w,
                                "        ",
                                record_index,
                                record,
                                "explicit-plane trim_member without target".to_owned(),
                                &entity_ids,
                            );
                        }
                    }
                    Err(err) => {
                        emit_unlifted_comment(
                            w,
                            "        ",
                            record_index,
                            record,
                            format!("invalid {TRIM_MEMBER}: {err}"),
                            &entity_ids,
                        );
                    }
                }
            }
            COPE_MEMBER => {
                match serde_json::from_value::<CopeMemberParams>(record.params.clone()) {
                    Ok(p) => {
                        imports.joint_kind = true;
                        let m_local = strip_part_prefix(weldment_name, &p.member);
                        let t_local = strip_part_prefix(weldment_name, &p.target);
                        w.push_line(&format!(
                            "        w.trim({}, {}, JointKind::Cope);",
                            rust_str(m_local),
                            rust_str(t_local)
                        ));
                    }
                    Err(err) => {
                        emit_unlifted_comment(
                            w,
                            "        ",
                            record_index,
                            record,
                            format!("invalid {COPE_MEMBER}: {err}"),
                            &entity_ids,
                        );
                    }
                }
            }
            WELD_CALLOUT => match serde_json::from_value::<WeldCallout>(record.params.clone()) {
                Ok(c) => {
                    imports.weld_callout = true;
                    let kind = match c.kind {
                        WeldKind::Fillet => "WeldKind::Fillet",
                        WeldKind::Groove => "WeldKind::Groove",
                        WeldKind::Butt => "WeldKind::Butt",
                        WeldKind::Plug => "WeldKind::Plug",
                        WeldKind::Seam => "WeldKind::Seam",
                    };
                    let std_str = match c.standard {
                        WeldStandard::AwsA24 => "WeldStandard::AwsA24",
                        WeldStandard::Iso2553 => "WeldStandard::Iso2553",
                    };
                    let pitch = c
                        .pitch_mm
                        .map_or_else(|| "None".to_owned(), |v| format!("Some({})", fmt_f64(v)));
                    let length = c
                        .length_mm
                        .map_or_else(|| "None".to_owned(), |v| format!("Some({})", fmt_f64(v)));
                    let anchor = c.anchor_edge.as_deref().map_or_else(
                        || "None".to_owned(),
                        |s| format!("Some({}.to_owned())", rust_str(s)),
                    );
                    let targets = c
                        .target_bodies
                        .iter()
                        .map(|t| {
                            format!(
                                "{}.to_owned()",
                                rust_str(strip_part_prefix(weldment_name, t))
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    w.push_line(&format!(
                        "        w.weld_callout(WeldCallout {{ standard: {std_str}, kind: {kind}, size_mm: {}, pitch_mm: {pitch}, length_mm: {length}, all_around: {}, field_weld: {}, target_bodies: vec![{targets}], anchor_edge: {anchor} }});",
                        fmt_f64(c.size_mm),
                        c.all_around,
                        c.field_weld,
                    ));
                }
                Err(err) => {
                    emit_unlifted_comment(
                        w,
                        "        ",
                        record_index,
                        record,
                        format!("invalid {WELD_CALLOUT}: {err}"),
                        &entity_ids,
                    );
                }
            },
            _ => {}
        }
        let end_line = w.current_line().saturating_sub(1);
        w.record_line_range(start_line, end_line, record_index, &record.id, &entity_ids);
    }

    w.push_line("    })");
    w.push_line("}");
}

fn format_weld_profile_expr(p: &WeldMemberParams) -> String {
    if let Some(rest) = p.profile_spec.strip_prefix("SHS ") {
        let mut parts = rest.split_whitespace();
        if let Some(dims) = parts.next() {
            let nums: Vec<f64> = dims.split('x').filter_map(|s| s.parse().ok()).collect();
            let rad = parts
                .next()
                .and_then(|s| s.strip_prefix('R'))
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            if nums.len() == 3 {
                return format!(
                    "Profile::square_tube({}, {}, {})",
                    fmt_f64(nums[0]),
                    fmt_f64(nums[2]),
                    fmt_f64(rad)
                );
            }
        }
    }
    if let Some(rest) = p.profile_spec.strip_prefix("RHS ") {
        let mut parts = rest.split_whitespace();
        if let Some(dims) = parts.next() {
            let nums: Vec<f64> = dims.split('x').filter_map(|s| s.parse().ok()).collect();
            let rad = parts
                .next()
                .and_then(|s| s.strip_prefix('R'))
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            if nums.len() == 3 {
                return format!(
                    "Profile::rect_tube({}, {}, {}, {})",
                    fmt_f64(nums[0]),
                    fmt_f64(nums[1]),
                    fmt_f64(nums[2]),
                    fmt_f64(rad)
                );
            }
        }
    }
    if let (Some(ro), Some(ri)) = (p.circle_radius, p.inner_radius) {
        let od = 2.0 * ro;
        let wall = ro - ri;
        return format!("Profile::round_tube({}, {})", fmt_f64(od), fmt_f64(wall));
    }
    if let Some(r) = p.circle_radius {
        return format!("Profile::circle({})", fmt_f64(r));
    }
    if p.points.len() == 4 && p.arcs.is_empty() {
        let min_x = p.points.iter().map(|q| q[0]).fold(f64::INFINITY, f64::min);
        let max_x = p
            .points
            .iter()
            .map(|q| q[0])
            .fold(f64::NEG_INFINITY, f64::max);
        let min_y = p.points.iter().map(|q| q[1]).fold(f64::INFINITY, f64::min);
        let max_y = p
            .points
            .iter()
            .map(|q| q[1])
            .fold(f64::NEG_INFINITY, f64::max);
        let w = max_x - min_x;
        let h = max_y - min_y;
        if let Some(hole) = p.holes.first()
            && hole.len() == 4
        {
            let h_min_x = hole.iter().map(|q| q[0]).fold(f64::INFINITY, f64::min);
            let h_max_x = hole.iter().map(|q| q[0]).fold(f64::NEG_INFINITY, f64::max);
            let wall = 0.5 * (w - (h_max_x - h_min_x));
            if (w - h).abs() <= 1e-6 {
                return format!(
                    "Profile::square_tube({}, {}, 0.0)",
                    fmt_f64(w),
                    fmt_f64(wall)
                );
            }
            return format!(
                "Profile::rect_tube({}, {}, {}, 0.0)",
                fmt_f64(w),
                fmt_f64(h),
                fmt_f64(wall)
            );
        }
        return format!("Profile::rectangle({}, {})", fmt_f64(w), fmt_f64(h));
    }
    let pts = p
        .points
        .iter()
        .map(|q| format!("[{}, {}]", fmt_f64(q[0]), fmt_f64(q[1])))
        .collect::<Vec<_>>()
        .join(", ");
    format!("Profile::polygon([{pts}])")
}

fn fmt_vec3(v: [f64; 3]) -> String {
    format!("[{}, {}, {}]", fmt_f64(v[0]), fmt_f64(v[1]), fmt_f64(v[2]))
}
