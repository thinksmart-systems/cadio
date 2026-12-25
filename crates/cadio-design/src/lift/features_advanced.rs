//! Advanced part-feature lifting (`CHAMFER`, variable fillet, `SWEEP`, `LOFT`, direct-edit, `DEFEATURE`, `HEAL`).

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_advanced_feature(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    part_name: &str,
    record_index: usize,
    record: &Record,
    feature_id: &str,
    entity_ids: &[String],
    _known_datums: &BTreeSet<String>,
) -> Result<Option<String>, String> {
    match record.command.as_str() {
        CHAMFER => {
            let p: ChamferParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {CHAMFER} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if selectors::try_lift_chamfer_selector(
                w,
                imports,
                bindings,
                record,
                record_index,
                feature_id,
                target,
                &p,
            ) {
            } else if let Some(seed_edge) = p.seed_edge
                && p.tangent_chain
                && p.edges.is_none()
                && p.edge_ids.is_none()
                && p.angle_tolerance.is_none()
            {
                w.push_str(&format!(
                    "        .chamfer_chain({}, {}, {seed_edge}, ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                w.push_line(")");
            } else if let Some(edges) = &p.edges
                && p.edge_ids.is_none()
                && p.seed_edge.is_none()
                && !p.tangent_chain
                && p.angle_tolerance.is_none()
            {
                let items = edges
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                w.push_str(&format!(
                    "        .chamfer({}, {}, [{items}], ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("ChamferParams");
                w.push_str(&format!(
                    "        .feature({}, Command::Chamfer(ChamferParams {{ id: {}.to_owned(), edges: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                match &p.edges {
                    None => w.push_str("None"),
                    Some(edges) => {
                        let items = edges
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", edge_ids: ");
                match &p.edge_ids {
                    None => w.push_str("None"),
                    Some(edge_ids) => {
                        let items = edge_ids
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", seed_edge: ");
                match p.seed_edge {
                    None => w.push_str("None"),
                    Some(seed) => w.push_str(&format!("Some({seed})")),
                }
                w.push_str(&format!(
                    ", tangent_chain: {}, angle_tolerance: ",
                    p.tangent_chain
                ));
                match p.angle_tolerance {
                    None => w.push_str("None"),
                    Some(tol) => {
                        w.push_str("Some(");
                        w.push_field(
                            tol,
                            record,
                            record_index,
                            "angle_tolerance",
                            "angle_tolerance",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", distance: ");
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                selectors::finish_edge_fallback(
                    w,
                    imports,
                    bindings,
                    record,
                    record_index,
                    p.selector.as_ref(),
                );
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        FILLET_VARIABLE => {
            let p: FilletVariableParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FILLET_VARIABLE} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if let Some(edge) = p.edge
                && p.edge_id.is_none()
                && p.edges.is_none()
                && p.edge_ids.is_none()
                && p.law.is_none()
                && p.chordal_width.is_none()
                && p.continuity.is_none()
            {
                w.push_str(&format!(
                    "        .fillet_variable({}, {}, {edge}, ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(p.r0, record, record_index, "r0", "r0", bindings);
                w.push_str(", ");
                w.push_field(p.r1, record, record_index, "r1", "r1", bindings);
                w.push_line(")");
            } else if let Some(edges) = &p.edges
                && let Some(law) = &p.law
                && p.edge.is_none()
                && p.edge_id.is_none()
                && p.edge_ids.is_none()
                && p.chordal_width.is_none()
                && p.continuity.is_none()
            {
                imports.cmd_imports.insert("FilletRadiusLaw");
                let items = edges
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                w.push_line(&format!(
                    "        .fillet_variable_edges({}, {}, [{items}], {})",
                    rust_str(feature_id),
                    rust_str(target),
                    format_fillet_radius_law(law),
                ));
            } else if let Some(edge) = p.edge
                && let Some(law) = &p.law
                && p.edge_id.is_none()
                && p.edges.is_none()
                && p.edge_ids.is_none()
                && p.chordal_width.is_none()
                && p.continuity.is_none()
            {
                imports.cmd_imports.insert("FilletRadiusLaw");
                w.push_line(&format!(
                    "        .fillet_variable_law({}, {}, {edge}, {})",
                    rust_str(feature_id),
                    rust_str(target),
                    format_fillet_radius_law(law),
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("FilletVariableParams");
                if p.law.is_some() {
                    imports.cmd_imports.insert("FilletRadiusLaw");
                }
                w.push_str(&format!(
                    "        .feature({}, Command::FilletVariable(FilletVariableParams {{ id: {}.to_owned(), edge: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                match p.edge {
                    None => w.push_str("None"),
                    Some(idx) => w.push_str(&format!("Some({idx})")),
                }
                w.push_str(", edge_id: ");
                match p.edge_id {
                    None => w.push_str("None"),
                    Some(eid) => w.push_str(&format!("Some({eid})")),
                }
                w.push_str(", edges: ");
                match &p.edges {
                    None => w.push_str("None"),
                    Some(edges) => {
                        let items = edges
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", edge_ids: ");
                match &p.edge_ids {
                    None => w.push_str("None"),
                    Some(edge_ids) => {
                        let items = edge_ids
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!("Some(vec![{items}])"));
                    }
                }
                w.push_str(", r0: ");
                w.push_field(p.r0, record, record_index, "r0", "r0", bindings);
                w.push_str(", r1: ");
                w.push_field(p.r1, record, record_index, "r1", "r1", bindings);
                w.push_str(", law: ");
                match &p.law {
                    None => w.push_str("None"),
                    Some(law) => w.push_str(&format!("Some({})", format_fillet_radius_law(law))),
                }
                w.push_str(", chordal_width: ");
                match p.chordal_width {
                    None => w.push_str("None"),
                    Some(cw) => {
                        w.push_str("Some(");
                        w.push_field(
                            cw,
                            record,
                            record_index,
                            "chordal_width",
                            "chordal_width",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", continuity: ");
                match p.continuity {
                    None => w.push_str("None"),
                    Some(continuity) => {
                        imports.cmd_imports.insert("BlendContinuityMode");
                        let variant = match continuity {
                            BlendContinuityMode::G1 => "G1",
                            BlendContinuityMode::G2 => "G2",
                        };
                        w.push_str(&format!("Some(BlendContinuityMode::{variant})"));
                    }
                }
                w.push_line(" }))");
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        FILLET_FACE_TO_FACE => {
            let p: FilletFaceToFaceParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FILLET_FACE_TO_FACE} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if p.name.is_none() {
                w.push_str(&format!(
                    "        .fillet_face_to_face({}, {}, {}, {}, ",
                    rust_str(feature_id),
                    rust_str(target),
                    p.face_a,
                    p.face_b,
                ));
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("FilletFaceToFaceParams");
                w.push_str(&format!(
                    "        .feature({}, Command::FilletFaceToFace(FilletFaceToFaceParams {{ id: {}.to_owned(), face_a: {}, face_b: {}, radius: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                    p.face_a,
                    p.face_b,
                ));
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                w.push_line(&format!(
                    ", name: {} }}))",
                    opt_str_owned(p.name.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        FILLET_VERTEX_SETBACK => {
            let p: FilletVertexSetbackParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FILLET_VERTEX_SETBACK} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if p.name.is_none() && p.edge_setbacks.is_empty() {
                w.push_str(&format!(
                    "        .fillet_vertex_setback({}, {}, {}, ",
                    rust_str(feature_id),
                    rust_str(target),
                    p.vertex,
                ));
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                w.push_str(", ");
                w.push_field(
                    p.setback,
                    record,
                    record_index,
                    "setback",
                    "setback",
                    bindings,
                );
                w.push_line(")");
            } else if p.name.is_none() {
                imports.vertex_edge_setback_param = true;
                let items = p
                    .edge_setbacks
                    .iter()
                    .map(format_vertex_edge_setback)
                    .collect::<Vec<_>>()
                    .join(", ");
                w.push_line(&format!(
                    "        .fillet_vertex_setback_per_edge({}, {}, {}, [{items}])",
                    rust_str(feature_id),
                    rust_str(target),
                    p.vertex,
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("FilletVertexSetbackParams");
                if !p.edge_setbacks.is_empty() {
                    imports.vertex_edge_setback_param = true;
                }
                let items = p
                    .edge_setbacks
                    .iter()
                    .map(format_vertex_edge_setback)
                    .collect::<Vec<_>>()
                    .join(", ");
                w.push_str(&format!(
                    "        .feature({}, Command::FilletVertexSetback(FilletVertexSetbackParams {{ id: {}.to_owned(), vertex: {}, radius: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                    p.vertex,
                ));
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                w.push_str(", setback: ");
                w.push_field(
                    p.setback,
                    record,
                    record_index,
                    "setback",
                    "setback",
                    bindings,
                );
                w.push_line(&format!(
                    ", edge_setbacks: vec![{items}], name: {} }}))",
                    opt_str_owned(p.name.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        PARTITION => {
            let p: PartitionParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {PARTITION} params: {e}"))?;
            imports.cmd_imports.insert("PartitionKeepMode");
            let bodies = p
                .bodies
                .iter()
                .map(|b| rust_str(strip_part_prefix(part_name, b)))
                .collect::<Vec<_>>()
                .join(", ");
            let keep = format_partition_keep_mode(&p.keep);
            let start_line = w.current_line();
            if p.fuzzy_tolerance.is_none() && !p.split_cells {
                w.push_line(&format!(
                    "        .partition({}, [{bodies}], {keep})",
                    rust_str(feature_id),
                ));
            } else {
                let fuzzy = match p.fuzzy_tolerance {
                    None => "None".to_owned(),
                    Some(tol) => format!("Some({})", fmt_f64(tol)),
                };
                w.push_line(&format!(
                    "        .partition_with({}, [{bodies}], {keep}, {fuzzy}, {})",
                    rust_str(feature_id),
                    p.split_cells,
                ));
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DRAFT => selectors::lift_draft_record(
            w,
            imports,
            bindings,
            record,
            record_index,
            part_name,
            feature_id,
            entity_ids,
        ),
        SWEEP => {
            let p: SweepParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {SWEEP} params: {e}"))?;
            if let Some(res) = super::sketch3d::try_emit_sketch3d_or_hollow_sweep(
                w,
                imports,
                bindings,
                part_name,
                record_index,
                record,
                feature_id,
                entity_ids,
                &p,
            )? {
                return Ok(res);
            }
            let is_legacy_on_path = p.profile.is_none()
                && p.spine.is_none()
                && p.on.is_some()
                && matches!(p.path, Some(SweepPath::Text(_) | SweepPath::Points(_)))
                && p.twist_degrees.is_none()
                && p.twist_radians.is_none()
                && p.twist_law.is_none()
                && p.scale_law.is_none()
                && (p.end_scale - 1.0).abs() <= f64::EPSILON
                && p.plane.is_none()
                && p.unit.is_none()
                && p.name.is_none()
                && p.source.is_none();
            if is_legacy_on_path {
                return Err(format!(
                    "`{SWEEP}` legacy `on`/`path` sweep has no typed constructor"
                ));
            }
            if p.source.is_some() && p.profile.is_none() && p.on.is_none() {
                return Err(format!(
                    "`{SWEEP}` with embedded `source` recipe has no typed constructor"
                ));
            }
            if p.inner_radius.is_some() {
                return Err(format!(
                    "`{SWEEP}` with `inner_radius` has no lossless lifter yet"
                ));
            }
            let start_line = w.current_line();
            let profile_raw = p.profile.as_deref().or(p.on.as_deref());
            if let Some(profile) = profile_raw
                && (p.spine.is_some() || p.path.is_some())
                && p.plane.is_none()
                && p.unit.is_none()
                && p.name.is_none()
            {
                let profile_target = strip_part_prefix(part_name, profile);
                let has_options = p.twist_degrees.is_some()
                    || p.twist_radians.is_some()
                    || p.twist_law.is_some()
                    || p.scale_law.is_some()
                    || (p.end_scale - 1.0).abs() > 1e-12
                    || bindings.has(&record.id, "end_scale");
                if has_options {
                    w.push_str(&format!(
                        "        .sweep_with({}, {}, ",
                        rust_str(feature_id),
                        rust_str(profile_target),
                    ));
                } else {
                    w.push_str(&format!(
                        "        .sweep({}, {}, ",
                        rust_str(feature_id),
                        rust_str(profile_target),
                    ));
                }
                if let Some(curve) = p.spine.as_deref() {
                    push_sweep_curve_expr(
                        w,
                        imports,
                        curve,
                        "spine",
                        record,
                        record_index,
                        bindings,
                    );
                } else if let Some(path) = p.path.as_ref() {
                    push_sweep_path_expr(
                        w,
                        imports,
                        part_name,
                        path,
                        "path",
                        record,
                        record_index,
                        bindings,
                        false,
                    );
                }
                if has_options {
                    imports.sweep_options = true;
                    w.push_str(", SweepOptions::new()");
                    if let Some(deg) = p.twist_degrees {
                        w.push_str(".twist_degrees(");
                        w.push_field(
                            deg,
                            record,
                            record_index,
                            "twist_degrees",
                            "twist_degrees",
                            bindings,
                        );
                        w.push_str(")");
                    } else if let Some(rad) = p.twist_radians {
                        w.push_str(".twist_radians(");
                        w.push_field(
                            rad,
                            record,
                            record_index,
                            "twist_radians",
                            "twist_radians",
                            bindings,
                        );
                        w.push_str(")");
                    }
                    if (p.end_scale - 1.0).abs() > 1e-12 || bindings.has(&record.id, "end_scale") {
                        w.push_str(".end_scale(");
                        w.push_field(
                            p.end_scale,
                            record,
                            record_index,
                            "end_scale",
                            "end_scale",
                            bindings,
                        );
                        w.push_str(")");
                    }
                    if let Some(law) = &p.twist_law {
                        imports.sweep_law = true;
                        w.push_str(&format!(".twist_law({})", format_sweep_law(law)));
                    }
                    if let Some(law) = &p.scale_law {
                        imports.sweep_law = true;
                        w.push_str(&format!(".scale_law({})", format_sweep_law(law)));
                    }
                }
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("SweepParams");
                w.push_str(&format!(
                    "        .feature({}, Command::Sweep(SweepParams {{ on: {}, profile: {}, source: None, path: ",
                    rust_str(feature_id),
                    opt_str_owned(p.on.as_deref()),
                    opt_str_owned(p.profile.as_deref()),
                ));
                match &p.path {
                    None => w.push_str("None"),
                    Some(path) => {
                        w.push_str("Some(");
                        push_sweep_path_expr(
                            w,
                            imports,
                            part_name,
                            path,
                            "path",
                            record,
                            record_index,
                            bindings,
                            true,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", spine: ");
                match p.spine.as_deref() {
                    None => w.push_str("None"),
                    Some(curve) => {
                        w.push_str("Some(Box::new(");
                        push_sweep_curve_expr(
                            w,
                            imports,
                            curve,
                            "spine",
                            record,
                            record_index,
                            bindings,
                        );
                        w.push_str("))");
                    }
                }
                w.push_str(", spine_sketch_3d: None, plane: ");
                match &p.plane {
                    None => w.push_str("None"),
                    Some(plane_ref) => {
                        w.push_str("Some(");
                        push_plane_ref_expr(
                            w,
                            imports,
                            plane_ref,
                            "plane",
                            record,
                            record_index,
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", twist_degrees: ");
                match p.twist_degrees {
                    None => w.push_str("None"),
                    Some(deg) => {
                        w.push_str("Some(");
                        w.push_field(
                            deg,
                            record,
                            record_index,
                            "twist_degrees",
                            "twist_degrees",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", twist_radians: ");
                match p.twist_radians {
                    None => w.push_str("None"),
                    Some(rad) => {
                        w.push_str("Some(");
                        w.push_field(
                            rad,
                            record,
                            record_index,
                            "twist_radians",
                            "twist_radians",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", end_scale: ");
                w.push_field(
                    p.end_scale,
                    record,
                    record_index,
                    "end_scale",
                    "end_scale",
                    bindings,
                );
                w.push_str(", twist_law: ");
                match &p.twist_law {
                    None => w.push_str("None"),
                    Some(law) => {
                        imports.sweep_law = true;
                        w.push_str(&format!("Some({})", format_sweep_law(law)));
                    }
                }
                w.push_str(", scale_law: ");
                match &p.scale_law {
                    None => w.push_str("None"),
                    Some(law) => {
                        imports.sweep_law = true;
                        w.push_str(&format!("Some({})", format_sweep_law(law)));
                    }
                }
                w.push_line(&format!(
                    ", inner_radius: None, name: {}, unit: {} }}))",
                    opt_str_owned(p.name.as_deref()),
                    opt_str_owned(p.unit.as_deref()),
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        LOFT => {
            let p: LoftParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {LOFT} params: {e}"))?;
            let start_line = w.current_line();
            let all_sections_fluent = p
                .sections
                .iter()
                .all(|sec| (sec.feature.is_some() || sec.points.is_some()) && sec.unit.is_none());
            if all_sections_fluent {
                imports.loft_section = true;
                match p.name.as_deref() {
                    None => w.push_line(&format!("        .loft({}, [", rust_str(feature_id))),
                    Some(name) => w.push_line(&format!(
                        "        .loft_named({}, {}, [",
                        rust_str(feature_id),
                        rust_str(name),
                    )),
                }
                for (s_idx, sec) in p.sections.iter().enumerate() {
                    w.push_str("            ");
                    if let Some(feat) = sec.feature.as_deref() {
                        let target = strip_part_prefix(part_name, feat);
                        w.push_str(&format!("LoftSection::feature({})", rust_str(target)));
                    } else if let Some(pts) = &sec.points {
                        w.push_str("LoftSection::points([");
                        for (p_idx, pt) in pts.iter().enumerate() {
                            if p_idx > 0 {
                                w.push_str(", ");
                            }
                            w.push_str("[");
                            w.push_coord(
                                pt[0],
                                record,
                                &format!("sections[{s_idx}].points[{p_idx}][0]"),
                                bindings,
                            );
                            w.push_str(", ");
                            w.push_coord(
                                pt[1],
                                record,
                                &format!("sections[{s_idx}].points[{p_idx}][1]"),
                                bindings,
                            );
                            w.push_str("]");
                        }
                        w.push_str("])");
                    }
                    if let Some(plane) = &sec.plane {
                        match plane {
                            PlaneRef::Named(name) => {
                                w.push_str(&format!(".on({})", rust_str(name)))
                            }
                            PlaneRef::Explicit(_) => {
                                w.push_str(".on(");
                                push_plane_ref_expr(
                                    w,
                                    imports,
                                    plane,
                                    &format!("sections[{s_idx}].plane"),
                                    record,
                                    record_index,
                                    bindings,
                                );
                                w.push_str(")");
                            }
                        }
                    }
                    let at_key = format!("sections[{s_idx}].at");
                    if sec.at != 0.0 || bindings.has(&record.id, &at_key) {
                        w.push_str(".at(");
                        w.push_field(sec.at, record, record_index, &at_key, &at_key, bindings);
                        w.push_str(")");
                    }
                    for (a_idx, arc) in sec.arcs.iter().enumerate() {
                        w.push_str(&format!(".arc({}, [", arc.after));
                        w.push_coord(
                            arc.through[0],
                            record,
                            &format!("sections[{s_idx}].arcs[{a_idx}].through[0]"),
                            bindings,
                        );
                        w.push_str(", ");
                        w.push_coord(
                            arc.through[1],
                            record,
                            &format!("sections[{s_idx}].arcs[{a_idx}].through[1]"),
                            bindings,
                        );
                        w.push_str("])");
                    }
                    for (h_idx, hole) in sec.holes.iter().enumerate() {
                        w.push_str(".hole([");
                        for (p_idx, pt) in hole.iter().enumerate() {
                            if p_idx > 0 {
                                w.push_str(", ");
                            }
                            w.push_str("[");
                            w.push_coord(
                                pt[0],
                                record,
                                &format!("sections[{s_idx}].holes[{h_idx}][{p_idx}][0]"),
                                bindings,
                            );
                            w.push_str(", ");
                            w.push_coord(
                                pt[1],
                                record,
                                &format!("sections[{s_idx}].holes[{h_idx}][{p_idx}][1]"),
                                bindings,
                            );
                            w.push_str("]");
                        }
                        w.push_str("])");
                    }
                    w.push_line(",");
                }
                w.push_line("        ])");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("LoftParams");
                imports.cmd_imports.insert("LoftSectionSpec");
                w.push_line(&format!(
                    "        .feature({}, Command::Loft(LoftParams {{ sections: vec![",
                    rust_str(feature_id),
                ));
                for (s_idx, sec) in p.sections.iter().enumerate() {
                    w.push_str(&format!(
                        "            LoftSectionSpec {{ feature: {}, points: ",
                        opt_str_owned(sec.feature.as_deref()),
                    ));
                    match &sec.points {
                        None => w.push_str("None"),
                        Some(pts) => {
                            w.push_str("Some(vec![");
                            for (p_idx, pt) in pts.iter().enumerate() {
                                if p_idx > 0 {
                                    w.push_str(", ");
                                }
                                w.push_str("[");
                                w.push_coord(
                                    pt[0],
                                    record,
                                    &format!("sections[{s_idx}].points[{p_idx}][0]"),
                                    bindings,
                                );
                                w.push_str(", ");
                                w.push_coord(
                                    pt[1],
                                    record,
                                    &format!("sections[{s_idx}].points[{p_idx}][1]"),
                                    bindings,
                                );
                                w.push_str("]");
                            }
                            w.push_str("])");
                        }
                    }
                    w.push_str(", arcs: vec![");
                    for (a_idx, arc) in sec.arcs.iter().enumerate() {
                        if a_idx > 0 {
                            w.push_str(", ");
                        }
                        imports.cmd_imports.insert("ProfileArc");
                        w.push_str(&format!("ProfileArc {{ after: {}, through: [", arc.after));
                        w.push_coord(
                            arc.through[0],
                            record,
                            &format!("sections[{s_idx}].arcs[{a_idx}].through[0]"),
                            bindings,
                        );
                        w.push_str(", ");
                        w.push_coord(
                            arc.through[1],
                            record,
                            &format!("sections[{s_idx}].arcs[{a_idx}].through[1]"),
                            bindings,
                        );
                        w.push_str("] }");
                    }
                    w.push_str("], holes: vec![");
                    for (h_idx, hole) in sec.holes.iter().enumerate() {
                        if h_idx > 0 {
                            w.push_str(", ");
                        }
                        w.push_str("vec![");
                        for (p_idx, pt) in hole.iter().enumerate() {
                            if p_idx > 0 {
                                w.push_str(", ");
                            }
                            w.push_str("[");
                            w.push_coord(
                                pt[0],
                                record,
                                &format!("sections[{s_idx}].holes[{h_idx}][{p_idx}][0]"),
                                bindings,
                            );
                            w.push_str(", ");
                            w.push_coord(
                                pt[1],
                                record,
                                &format!("sections[{s_idx}].holes[{h_idx}][{p_idx}][1]"),
                                bindings,
                            );
                            w.push_str("]");
                        }
                        w.push_str("]");
                    }
                    w.push_str("], plane: ");
                    match &sec.plane {
                        None => w.push_str("None"),
                        Some(plane) => {
                            w.push_str("Some(");
                            push_plane_ref_expr(
                                w,
                                imports,
                                plane,
                                &format!("sections[{s_idx}].plane"),
                                record,
                                record_index,
                                bindings,
                            );
                            w.push_str(")");
                        }
                    }
                    let at_key = format!("sections[{s_idx}].at");
                    w.push_str(", at: ");
                    w.push_field(sec.at, record, record_index, &at_key, &at_key, bindings);
                    w.push_line(&format!(
                        ", unit: {} }},",
                        opt_str_owned(sec.unit.as_deref())
                    ));
                }
                w.push_line(&format!(
                    "        ], name: {}, ..Default::default() }}))",
                    opt_str_owned(p.name.as_deref()),
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        OFFSET_FACES => {
            let p: OffsetFacesParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {OFFSET_FACES} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let faces = p
                .faces
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let start_line = w.current_line();
            if p.name.is_none() {
                w.push_str(&format!(
                    "        .offset_faces({}, {}, [{faces}], ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("OffsetFacesParams");
                w.push_str(&format!(
                    "        .feature({}, Command::OffsetFaces(OffsetFacesParams {{ id: {}.to_owned(), faces: vec![{faces}], distance: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                w.push_field(
                    p.distance,
                    record,
                    record_index,
                    "distance",
                    "distance",
                    bindings,
                );
                w.push_line(&format!(
                    ", name: {} }}))",
                    opt_str_owned(p.name.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        MOVE_FACES => {
            let p: MoveFacesParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {MOVE_FACES} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let faces = p
                .faces
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let start_line = w.current_line();
            if p.name.is_none() {
                w.push_str(&format!(
                    "        .move_faces({}, {}, [{faces}], [",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                push_vec3_fields(
                    w,
                    &p.translation,
                    "translation",
                    record,
                    record_index,
                    bindings,
                );
                w.push_line("])");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("MoveFacesParams");
                w.push_str(&format!(
                    "        .feature({}, Command::MoveFaces(MoveFacesParams {{ id: {}.to_owned(), faces: vec![{faces}], translation: [",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                push_vec3_fields(
                    w,
                    &p.translation,
                    "translation",
                    record,
                    record_index,
                    bindings,
                );
                w.push_line(&format!(
                    "], name: {} }}))",
                    opt_str_owned(p.name.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        REPLACE_FACE => {
            let p: ReplaceFaceParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {REPLACE_FACE} params: {e}"))?;
            imports.cmd_imports.insert("Command");
            imports.cmd_imports.insert("ReplaceFaceParams");
            imports.cmd_imports.insert("ReplaceSurface");
            imports.sense = true;
            let start_line = w.current_line();
            w.push_str(&format!(
                "        .feature({}, Command::ReplaceFace(ReplaceFaceParams {{ id: {}.to_owned(), face: {}, surface: ",
                rust_str(feature_id),
                rust_str(&p.id),
                p.face,
            ));
            match &p.surface {
                ReplaceSurface::Plane { origin, normal } => {
                    w.push_str("ReplaceSurface::Plane { origin: [");
                    push_vec3_fields(w, origin, "surface.origin", record, record_index, bindings);
                    w.push_str("], normal: [");
                    push_vec3_fields(w, normal, "surface.normal", record, record_index, bindings);
                    w.push_str("] }");
                }
                ReplaceSurface::Cylinder {
                    origin,
                    axis,
                    radius,
                } => {
                    w.push_str("ReplaceSurface::Cylinder { origin: [");
                    push_vec3_fields(w, origin, "surface.origin", record, record_index, bindings);
                    w.push_str("], axis: [");
                    push_vec3_fields(w, axis, "surface.axis", record, record_index, bindings);
                    w.push_str("], radius: ");
                    w.push_field(
                        *radius,
                        record,
                        record_index,
                        "surface.radius",
                        "surface.radius",
                        bindings,
                    );
                    w.push_str(" }");
                }
                ReplaceSurface::Cone { apex, axis, slope } => {
                    w.push_str("ReplaceSurface::Cone { apex: [");
                    push_vec3_fields(w, apex, "surface.apex", record, record_index, bindings);
                    w.push_str("], axis: [");
                    push_vec3_fields(w, axis, "surface.axis", record, record_index, bindings);
                    w.push_str("], slope: ");
                    w.push_field(
                        *slope,
                        record,
                        record_index,
                        "surface.slope",
                        "surface.slope",
                        bindings,
                    );
                    w.push_str(" }");
                }
                ReplaceSurface::Sphere { centre, radius } => {
                    w.push_str("ReplaceSurface::Sphere { centre: [");
                    push_vec3_fields(w, centre, "surface.centre", record, record_index, bindings);
                    w.push_str("], radius: ");
                    w.push_field(
                        *radius,
                        record,
                        record_index,
                        "surface.radius",
                        "surface.radius",
                        bindings,
                    );
                    w.push_str(" }");
                }
            }
            let sense_str = match p.sense {
                Sense::Forward => "Sense::Forward",
                Sense::Reversed => "Sense::Reversed",
            };
            w.push_line(&format!(
                ", sense: {sense_str}, name: {} }}))",
                opt_str_owned(p.name.as_deref())
            ));
            w.push_line("        .expect(\"valid unique feature id\")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DELETE_FACES => {
            let p: DeleteFacesParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DELETE_FACES} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let faces = p
                .faces
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let start_line = w.current_line();
            if p.name.is_none() {
                w.push_line(&format!(
                    "        .delete_faces({}, {}, [{faces}])",
                    rust_str(feature_id),
                    rust_str(target),
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("DeleteFacesParams");
                w.push_line(&format!(
                    "        .feature({}, Command::DeleteFaces(DeleteFacesParams {{ id: {}.to_owned(), faces: vec![{faces}], name: {} }}))",
                    rust_str(feature_id),
                    rust_str(&p.id),
                    opt_str_owned(p.name.as_deref()),
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DEFEATURE => {
            let p: DefeatureParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DEFEATURE} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let faces = p
                .faces
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let start_line = w.current_line();
            if p.linear_tolerance.is_none() && p.angular_tolerance.is_none() && p.name.is_none() {
                let mode_word = match p.mode {
                    DefeatureMode::Holes => "holes",
                    DefeatureMode::Chamfers => "chamfers",
                    DefeatureMode::Pockets => "pockets",
                    DefeatureMode::Faces => "faces",
                };
                w.push_line(&format!(
                    "        .defeature({}, {}, {}, [{faces}])",
                    rust_str(feature_id),
                    rust_str(target),
                    rust_str(mode_word),
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("DefeatureMode");
                imports.cmd_imports.insert("DefeatureParams");
                let mode_variant = match p.mode {
                    DefeatureMode::Holes => "DefeatureMode::Holes",
                    DefeatureMode::Chamfers => "DefeatureMode::Chamfers",
                    DefeatureMode::Pockets => "DefeatureMode::Pockets",
                    DefeatureMode::Faces => "DefeatureMode::Faces",
                };
                w.push_str(&format!(
                    "        .feature({}, Command::Defeature(DefeatureParams {{ id: {}.to_owned(), mode: {mode_variant}, faces: vec![{faces}], linear_tolerance: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                match p.linear_tolerance {
                    None => w.push_str("None"),
                    Some(tol) => {
                        w.push_str("Some(");
                        w.push_field(
                            tol,
                            record,
                            record_index,
                            "linear_tolerance",
                            "linear_tolerance",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_str(", angular_tolerance: ");
                match p.angular_tolerance {
                    None => w.push_str("None"),
                    Some(tol) => {
                        w.push_str("Some(");
                        w.push_field(
                            tol,
                            record,
                            record_index,
                            "angular_tolerance",
                            "angular_tolerance",
                            bindings,
                        );
                        w.push_str(")");
                    }
                }
                w.push_line(&format!(
                    ", name: {} }}))",
                    opt_str_owned(p.name.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        HEAL => {
            let p: HealParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {HEAL} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if p.preset.as_deref() == Some("industrial") && p.name.is_none() {
                w.push_line(&format!(
                    "        .heal_industrial({}, {})",
                    rust_str(feature_id),
                    rust_str(target),
                ));
            } else if p.name.is_none() && p.preset.is_none() {
                w.push_str(&format!(
                    "        .heal({}, {}, ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(
                    p.sew_tolerance,
                    record,
                    record_index,
                    "sew_tolerance",
                    "sew_tolerance",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.min_edge_length,
                    record,
                    record_index,
                    "min_edge_length",
                    "min_edge_length",
                    bindings,
                );
                w.push_line(&format!(", {}, {})", p.resync_pcurves, p.fix_orientation));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("HealParams");
                w.push_str(&format!(
                    "        .feature({}, Command::Heal(HealParams {{ id: {}.to_owned(), sew_tolerance: ",
                    rust_str(feature_id),
                    rust_str(&p.id),
                ));
                w.push_field(
                    p.sew_tolerance,
                    record,
                    record_index,
                    "sew_tolerance",
                    "sew_tolerance",
                    bindings,
                );
                w.push_str(", min_edge_length: ");
                w.push_field(
                    p.min_edge_length,
                    record,
                    record_index,
                    "min_edge_length",
                    "min_edge_length",
                    bindings,
                );
                w.push_line(&format!(
                    ", resync_pcurves: {}, fix_orientation: {}, preset: {}, name: {} }}))",
                    p.resync_pcurves,
                    p.fix_orientation,
                    opt_str_owned(p.preset.as_deref()),
                    opt_str_owned(p.name.as_deref()),
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        other => Err(format!("`{other}` has no typed `cadio-design` constructor")),
    }
}
