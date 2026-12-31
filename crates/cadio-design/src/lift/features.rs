//! Core part-feature lifting (`CREATE_BODY` through `DATUM_AXIS`).

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_part_feature(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    part_name: &str,
    record_index: usize,
    record: &Record,
    feature_id: &str,
    entity_ids: &[String],
    paired_constraints: Option<&(usize, &Record, SetConstraintsParams)>,
    last_created_id: Option<&str>,
    known_datums: &BTreeSet<String>,
    emitted: &BTreeSet<String>,
) -> Result<Option<String>, String> {
    if let Some(previous) = record.resolved.get("beside").and_then(|ids| ids.first()) {
        identity::require_local(previous, part_name, emitted)?;
    }
    match record.command.as_str() {
        CREATE_BODY => {
            let p: CreateBodyParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {CREATE_BODY} params: {e}"))?;
            let datum_plane_name = p
                .plane
                .as_deref()
                .filter(|name| known_datums.contains(*name));
            let plane_word = if let Some(datum) = datum_plane_name {
                datum
            } else {
                Plane::parse(p.plane.as_deref())?.as_str()
            };
            let non_xy = plane_word != "xy";
            let start_line = w.current_line();
            match (non_xy, p.name.as_deref()) {
                (false, None) => {
                    w.push_str(&format!("        .box_({}, ", rust_str(feature_id)));
                }
                (false, Some(name)) => {
                    w.push_str(&format!(
                        "        .box_named({}, {}, ",
                        rust_str(feature_id),
                        rust_str(name)
                    ));
                }
                (true, None) => {
                    w.push_str(&format!(
                        "        .box_on({}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_word)
                    ));
                }
                (true, Some(name)) => {
                    w.push_str(&format!(
                        "        .box_on_named({}, {}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_word),
                        rust_str(name)
                    ));
                }
            }
            w.push_field(p.width, record, record_index, "width", "width", bindings);
            w.push_str(", ");
            w.push_field(p.height, record, record_index, "height", "height", bindings);
            w.push_str(", ");
            w.push_field(p.below, record, record_index, "below", "below", bindings);
            w.push_str(", ");
            w.push_field(p.above, record, record_index, "above", "above", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        CREATE_PROFILE => {
            let p: CreateProfileParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {CREATE_PROFILE} params: {e}"))?;
            for link in &p.projections {
                identity::require_local(&link.entity, part_name, emitted)?;
            }
            let datum_plane_name = p
                .plane
                .as_deref()
                .filter(|name| known_datums.contains(*name));
            imports.sketch = true;

            let outer_start = w.current_line();
            w.push_line("        .sketch(");
            w.push_line(&format!("            {},", rust_str(feature_id)));
            if let Some(datum) = datum_plane_name {
                w.push_line(&format!(
                    "            Sketch::on_datum({})",
                    rust_str(datum)
                ));
            } else {
                let parsed_plane = Plane::parse(p.plane.as_deref())?;
                imports.plane = true;
                let plane_variant = match parsed_plane {
                    Plane::XY => "Plane::XY",
                    Plane::XZ => "Plane::XZ",
                    Plane::YZ => "Plane::YZ",
                };
                w.push_line(&format!("            Sketch::on({plane_variant})"));
            }
            if let Some(name) = p.name.as_deref() {
                w.push_line(&format!("                .named({})", rust_str(name)));
            }
            if p.at != 0.0 || bindings.has(&record.id, "at") {
                w.push_str("                .at(");
                w.push_field(p.at, record, record_index, "at", "at", bindings);
                w.push_line(")");
            }
            outline::emit(w, bindings, part_name, record, &p);
            for (arc_idx, arc) in p.arcs.iter().enumerate() {
                w.push_str(&format!("                .arc({}, [", arc.after));
                w.push_coord(
                    arc.through[0],
                    record,
                    &format!("arcs[{arc_idx}].through[0]"),
                    bindings,
                );
                w.push_str(", ");
                w.push_coord(
                    arc.through[1],
                    record,
                    &format!("arcs[{arc_idx}].through[1]"),
                    bindings,
                );
                w.push_line("])");
            }
            for (hole_idx, hole) in p.holes.iter().enumerate() {
                w.push_str("                .hole([");
                for (pt_idx, pt) in hole.iter().enumerate() {
                    if pt_idx > 0 {
                        w.push_str(", ");
                    }
                    w.push_str("[");
                    w.push_coord(
                        pt[0],
                        record,
                        &format!("holes[{hole_idx}][{pt_idx}][0]"),
                        bindings,
                    );
                    w.push_str(", ");
                    w.push_coord(
                        pt[1],
                        record,
                        &format!("holes[{hole_idx}][{pt_idx}][1]"),
                        bindings,
                    );
                    w.push_str("]");
                }
                w.push_line("])");
            }
            if p.width != 0.0
                || p.height != 0.0
                || bindings.has(&record.id, "width")
                || bindings.has(&record.id, "height")
            {
                w.push_str("                .size(");
                w.push_field(p.width, record, record_index, "width", "width", bindings);
                w.push_str(", ");
                w.push_field(p.height, record, record_index, "height", "height", bindings);
                w.push_line(")");
            }
            for (dim_idx, dim) in p.dimensions.iter().enumerate() {
                w.push_str(&format!(
                    "                .dimension({}, {}, ",
                    dim.segment,
                    rust_str(&dim.kind)
                ));
                w.push_field(
                    dim.value,
                    record,
                    record_index,
                    &format!("dimensions[{dim_idx}].value"),
                    "value",
                    bindings,
                );
                w.push_line(")");
            }

            let pre_constrain_end = w.current_line() - 1;
            w.record_line_range(
                outer_start,
                pre_constrain_end,
                record_index,
                &record.id,
                entity_ids,
            );

            if let Some(&(sc_index, sc_record, ref sc_params)) = paired_constraints {
                let sc_entity_ids = collect_entity_ids(sc_record);
                if !sc_params.constraints.is_empty() {
                    let sc_start = w.current_line();
                    emit_constrain_block(
                        w,
                        imports,
                        bindings,
                        "                ",
                        sc_index,
                        sc_record,
                        &sc_params.constraints,
                    );
                    let sc_end = w.current_line() - 1;
                    w.record_line_range(sc_start, sc_end, sc_index, &sc_record.id, &sc_entity_ids);
                } else {
                    w.record_line_range(
                        outer_start,
                        outer_start,
                        sc_index,
                        &sc_record.id,
                        &sc_entity_ids,
                    );
                }
            }

            let extrude_start = w.current_line();
            w.push_str("                .extrude(");
            w.push_field(p.below, record, record_index, "below", "below", bindings);
            w.push_str(", ");
            w.push_field(p.above, record, record_index, "above", "above", bindings);
            w.push_line("),");
            w.push_line("        )");
            let extrude_end = w.current_line() - 1;
            w.record_line_range(
                extrude_start,
                extrude_end,
                record_index,
                &record.id,
                entity_ids,
            );
            Ok(Some(feature_id.to_owned()))
        }
        SET_CONSTRAINTS => {
            let p = SetConstraintsParams::from_json(&record.params)?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            w.push_line(&format!(
                "        .set_constraints({}, {}, |c| {{",
                rust_str(feature_id),
                rust_str(target)
            ));
            emit_constraint_calls(
                w,
                imports,
                bindings,
                "            ",
                record_index,
                record,
                &p.constraints,
            );
            w.push_line("        })");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        CREATE_CYLINDER => {
            let p = CylinderParams::from_json(&record.params)?;
            let start_line = w.current_line();
            match p.name.as_deref() {
                None => w.push_str(&format!("        .cylinder({}, ", rust_str(feature_id))),
                Some(name) => w.push_str(&format!(
                    "        .cylinder_named({}, {}, ",
                    rust_str(feature_id),
                    rust_str(name)
                )),
            }
            w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
            w.push_str(", ");
            w.push_field(p.height, record, record_index, "height", "height", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        CREATE_COIL_SPRING => {
            let p: cadio_model::commands::CoilSpringParams =
                serde_json::from_value(record.params.clone())
                    .map_err(|e| format!("invalid {CREATE_COIL_SPRING} params: {e}"))?;
            let start_line = w.current_line();
            let has_travel_binding = bindings.get(&record.id, "travel").is_some();
            let has_compressed_binding = bindings.get(&record.id, "compressed_length").is_some();
            let simple_defaults = p.compressed_length.is_none()
                && !has_compressed_binding
                && p.right_handed
                && p.end_style == cadio_model::commands::CoilSpringEndStyle::ClosedAndGround
                && p.name.is_none();
            if simple_defaults && p.travel.abs() <= 1e-12 && !has_travel_binding {
                w.push_str(&format!("        .coil_spring({}, ", rust_str(feature_id)));
                w.push_field(
                    p.wire_diameter,
                    record,
                    record_index,
                    "wire_diameter",
                    "wire_diameter",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.mean_diameter,
                    record,
                    record_index,
                    "mean_diameter",
                    "mean_diameter",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.active_coils,
                    record,
                    record_index,
                    "active_coils",
                    "active_coils",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.free_length,
                    record,
                    record_index,
                    "free_length",
                    "free_length",
                    bindings,
                );
                w.push_line(")");
            } else if simple_defaults {
                w.push_str(&format!(
                    "        .coil_spring_compressed({}, ",
                    rust_str(feature_id)
                ));
                w.push_field(
                    p.wire_diameter,
                    record,
                    record_index,
                    "wire_diameter",
                    "wire_diameter",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.mean_diameter,
                    record,
                    record_index,
                    "mean_diameter",
                    "mean_diameter",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.active_coils,
                    record,
                    record_index,
                    "active_coils",
                    "active_coils",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.free_length,
                    record,
                    record_index,
                    "free_length",
                    "free_length",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(p.travel, record, record_index, "travel", "travel", bindings);
                w.push_line(")");
            } else {
                w.push_str(&format!(
                    "        .coil_spring_full({}, ",
                    rust_str(feature_id)
                ));
                w.push_field(
                    p.wire_diameter,
                    record,
                    record_index,
                    "wire_diameter",
                    "wire_diameter",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.mean_diameter,
                    record,
                    record_index,
                    "mean_diameter",
                    "mean_diameter",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.active_coils,
                    record,
                    record_index,
                    "active_coils",
                    "active_coils",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.free_length,
                    record,
                    record_index,
                    "free_length",
                    "free_length",
                    bindings,
                );
                w.push_str(", ");
                if p.compressed_length.is_some() || has_compressed_binding {
                    let cl = p.compressed_length.unwrap_or(p.free_length);
                    w.push_str("Some(");
                    w.push_field(
                        cl,
                        record,
                        record_index,
                        "compressed_length",
                        "compressed_length",
                        bindings,
                    );
                    w.push_str(")");
                } else {
                    w.push_str("None");
                }
                w.push_str(", ");
                w.push_field(p.travel, record, record_index, "travel", "travel", bindings);
                let style_tok = match p.end_style {
                    cadio_model::commands::CoilSpringEndStyle::Open => "SpringEndStyle::Open",
                    cadio_model::commands::CoilSpringEndStyle::ClosedAndGround => {
                        "SpringEndStyle::ClosedAndGround"
                    }
                };
                match p.name.as_deref() {
                    Some(name) => w.push_line(&format!(
                        ", {}, {style_tok}, Some({}))",
                        p.right_handed,
                        rust_str(name)
                    )),
                    None => w.push_line(&format!(", {}, {style_tok}, None)", p.right_handed)),
                }
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        TORUS => {
            let p = TorusParams::from_json(&record.params)?;
            let start_line = w.current_line();
            if let Some(inner_radius) = p.inner_radius {
                if p.name.is_some() {
                    return Err(format!(
                        "`{TORUS}` with both `inner_radius` and `name` has no typed constructor"
                    ));
                }
                w.push_str(&format!("        .torus_tube({}, ", rust_str(feature_id)));
                w.push_field(
                    p.major_radius,
                    record,
                    record_index,
                    "major_radius",
                    "major_radius",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    p.minor_radius,
                    record,
                    record_index,
                    "minor_radius",
                    "minor_radius",
                    bindings,
                );
                w.push_str(", ");
                w.push_field(
                    inner_radius,
                    record,
                    record_index,
                    "inner_radius",
                    "inner_radius",
                    bindings,
                );
                w.push_line(")");
                let end_line = w.current_line() - 1;
                w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
                return Ok(Some(feature_id.to_owned()));
            }
            match p.name.as_deref() {
                None => w.push_str(&format!("        .torus({}, ", rust_str(feature_id))),
                Some(name) => w.push_str(&format!(
                    "        .torus_named({}, {}, ",
                    rust_str(feature_id),
                    rust_str(name)
                )),
            }
            w.push_field(
                p.major_radius,
                record,
                record_index,
                "major_radius",
                "major_radius",
                bindings,
            );
            w.push_str(", ");
            w.push_field(
                p.minor_radius,
                record,
                record_index,
                "minor_radius",
                "minor_radius",
                bindings,
            );
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        CREATE_SLOT => {
            let p = SlotParams::from_json(&record.params)?;
            let plane_arg =
                if let Some(name) = p.plane.as_deref().filter(|n| known_datums.contains(*n)) {
                    Some(name.to_owned())
                } else {
                    let parsed_plane = Plane::parse(p.plane.as_deref())?;
                    (parsed_plane != Plane::XY).then(|| parsed_plane.as_str().to_owned())
                };
            let start_line = w.current_line();
            match (plane_arg.as_deref(), p.name.as_deref()) {
                (None, None) => {
                    w.push_str(&format!("        .slot({}, ", rust_str(feature_id)));
                }
                (None, Some(name)) => {
                    w.push_str(&format!(
                        "        .slot_named({}, {}, ",
                        rust_str(feature_id),
                        rust_str(name)
                    ));
                }
                (Some(plane_name), None) => {
                    w.push_str(&format!(
                        "        .slot_on({}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_name)
                    ));
                }
                (Some(plane_name), Some(name)) => {
                    w.push_str(&format!(
                        "        .slot_on_named({}, {}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_name),
                        rust_str(name)
                    ));
                }
            }
            w.push_field(p.length, record, record_index, "length", "length", bindings);
            w.push_str(", ");
            w.push_field(p.width, record, record_index, "width", "width", bindings);
            w.push_str(", ");
            w.push_field(p.height, record, record_index, "height", "height", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        REVOLVE => {
            let p = RevolveParams::from_json(&record.params)?;
            let start_line = w.current_line();
            if p.axis == "z"
                && (p.angle - 360.0).abs() <= 1e-9
                && !bindings.has(&record.id, "angle")
            {
                match p.name.as_deref() {
                    None => w.push_str(&format!("        .revolve({}, ", rust_str(feature_id))),
                    Some(name) => w.push_str(&format!(
                        "        .revolve_named({}, {}, ",
                        rust_str(feature_id),
                        rust_str(name)
                    )),
                }
                w.push_field(p.inner, record, record_index, "inner", "inner", bindings);
                w.push_str(", ");
                w.push_field(p.outer, record, record_index, "outer", "outer", bindings);
                w.push_str(", ");
                w.push_field(p.top, record, record_index, "top", "top", bindings);
                w.push_str(", ");
                w.push_field(p.height, record, record_index, "height", "height", bindings);
                w.push_line(")");
            } else {
                w.push_str(&format!(
                    "        .revolve_about({}, {}, ",
                    rust_str(feature_id),
                    rust_str(&p.axis)
                ));
                w.push_field(p.angle, record, record_index, "angle", "angle", bindings);
                w.push_str(", ");
                w.push_field(p.inner, record, record_index, "inner", "inner", bindings);
                w.push_str(", ");
                w.push_field(p.outer, record, record_index, "outer", "outer", bindings);
                w.push_str(", ");
                w.push_field(p.top, record, record_index, "top", "top", bindings);
                w.push_str(", ");
                w.push_field(p.height, record, record_index, "height", "height", bindings);
                w.push_line(&format!(", {})", opt_str_ref(p.name.as_deref())));
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        CUT_HOLE => {
            let p = CutHoleParams::from_json(&record.params)?;
            let target_raw =
                p.id.as_deref()
                    .or_else(|| {
                        record
                            .resolved
                            .get("target")
                            .and_then(|v| v.first())
                            .map(String::as_str)
                    })
                    .or(last_created_id)
                    .ok_or_else(|| "doc.cut_hole missing target `id`".to_owned())?;
            let target = strip_part_prefix(part_name, target_raw);
            let (hx, hy) = p.xy();
            let x_path = if bindings.has(&record.id, "hole_x") {
                "hole_x"
            } else {
                "x"
            };
            let y_path = if bindings.has(&record.id, "hole_y") {
                "hole_y"
            } else {
                "y"
            };
            let start_line = w.current_line();
            if hx == 0.0
                && hy == 0.0
                && !bindings.has(&record.id, x_path)
                && !bindings.has(&record.id, y_path)
            {
                w.push_str(&format!(
                    "        .cut_hole({}, {}, ",
                    rust_str(feature_id),
                    rust_str(target)
                ));
            } else {
                w.push_str(&format!(
                    "        .cut_hole_at({}, {}, ",
                    rust_str(feature_id),
                    rust_str(target)
                ));
                w.push_field(hx, record, record_index, x_path, "hole_x", bindings);
                w.push_str(", ");
                w.push_field(hy, record, record_index, y_path, "hole_y", bindings);
                w.push_str(", ");
            }
            w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        CUT => {
            let p: CutBodiesParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {CUT} params: {e}"))?;
            let line = w.current_line();
            w.push_line(&format!(
                "        .cut({}, {}, {})",
                rust_str(feature_id),
                rust_str(strip_part_prefix(part_name, &p.target)),
                rust_str(strip_part_prefix(part_name, &p.tool))
            ));
            w.record_line_range(line, line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        BOOLEAN => {
            let p: BooleanParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {BOOLEAN} params: {e}"))?;
            let a = strip_part_prefix(part_name, &p.a);
            let b = strip_part_prefix(part_name, &p.b);
            let start_line = w.current_line();
            if p.tools.is_empty()
                && let Ok(op) = boolean_word(&p.operation)
            {
                let method = match op {
                    "union" => "union",
                    "difference" => "subtract",
                    _ => "intersect",
                };
                let (suffix, tolerance) = match p.fuzzy_tolerance {
                    Some(ft) => ("_fuzzy", format!(", {ft:?}")),
                    None => ("", String::new()),
                };
                w.push_line(&format!(
                    "        .{method}{suffix}({}, {}, {}{tolerance})",
                    rust_str(feature_id),
                    rust_str(a),
                    rust_str(b)
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("BooleanParams");
                let ft = p
                    .fuzzy_tolerance
                    .map_or_else(|| "None".to_owned(), |v| format!("Some({v:?})"));
                let tools = if p.tools.is_empty() {
                    "Vec::new()".to_owned()
                } else {
                    let items: Vec<String> = p
                        .tools
                        .iter()
                        .map(|t| format!("{}.to_owned()", rust_str(t)))
                        .collect();
                    format!("vec![{}]", items.join(", "))
                };
                w.push_line(&format!(
                    "        .feature({}, Command::Boolean(BooleanParams {{ a: {}.to_owned(), b: {}.to_owned(), operation: {}.to_owned(), fuzzy_tolerance: {ft}, tools: {tools} }}))",
                    rust_str(feature_id),
                    rust_str(&p.a),
                    rust_str(&p.b),
                    rust_str(&p.operation)
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        FILLET => {
            let p: FilletParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {FILLET} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if selectors::try_lift_fillet_selector(
                w,
                imports,
                bindings,
                record,
                record_index,
                feature_id,
                target,
                &p,
            ) {
            } else if let Some(seed) = p.seed_edge
                && p.tangent_chain
                && p.edges.is_none()
                && p.edge_ids.is_none()
                && p.angle_tolerance.is_none()
                && p.chordal_width.is_none()
                && p.overflow_mode.is_none()
                && p.keep_edges.is_none()
                && p.keep_edge_ids.is_none()
                && p.continuity.is_none()
            {
                w.push_str(&format!(
                    "        .fillet_chain({}, {}, {seed}, ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                w.push_line(")");
            } else if let Some(chordal_width) = p.chordal_width
                && let Some(edges) = &p.edges
                && p.seed_edge.is_none()
                && !p.tangent_chain
                && p.edge_ids.is_none()
                && p.angle_tolerance.is_none()
                && p.overflow_mode.is_none()
                && p.keep_edges.is_none()
                && p.keep_edge_ids.is_none()
                && p.radius == 0.0
                && p.continuity.is_none()
            {
                let items = edges
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                w.push_str(&format!(
                    "        .fillet_chordal({}, {}, [{items}], ",
                    rust_str(feature_id),
                    rust_str(target),
                ));
                w.push_field(
                    chordal_width,
                    record,
                    record_index,
                    "chordal_width",
                    "chordal_width",
                    bindings,
                );
                w.push_line(")");
            } else if p.seed_edge.is_none()
                && !p.tangent_chain
                && p.edge_ids.is_none()
                && p.angle_tolerance.is_none()
                && p.chordal_width.is_none()
                && p.overflow_mode.is_none()
                && p.keep_edges.is_none()
                && p.keep_edge_ids.is_none()
                && p.continuity.is_none()
            {
                match &p.edges {
                    None => {
                        w.push_str(&format!(
                            "        .fillet({}, {}, ",
                            rust_str(feature_id),
                            rust_str(target)
                        ));
                    }
                    Some(edges) => {
                        let items = edges
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", ");
                        w.push_str(&format!(
                            "        .fillet_edges({}, {}, [{items}], ",
                            rust_str(feature_id),
                            rust_str(target)
                        ));
                    }
                }
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                w.push_line(")");
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("FilletParams");
                w.push_str(&format!(
                    "        .feature({}, Command::Fillet(FilletParams {{ id: {}.to_owned(), edges: ",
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
                w.push_str(", radius: ");
                w.push_field(p.radius, record, record_index, "radius", "radius", bindings);
                selectors::finish_fillet_fallback(w, imports, bindings, record, record_index, &p);
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DIMENSION => {
            let p: DimensionParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DIMENSION} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            w.push_str(&format!(
                "        .dimension({}, {}, {}, {}, ",
                rust_str(feature_id),
                rust_str(target),
                p.segment,
                rust_str(&p.kind)
            ));
            w.push_field(p.value, record, record_index, "value", "value", bindings);
            w.push_line(")");
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        SHELL => selectors::lift_shell_record(
            w,
            imports,
            bindings,
            record,
            record_index,
            part_name,
            feature_id,
            entity_ids,
        ),
        PLACE | OCCURRENCE => {
            if record.params.get("assembly_path").is_some() {
                return Err("a projected mount cannot become a local occurrence".into());
            }
            let (p, quantity) = PlaceParams::read(&record.command, &record.params)?;
            identity::require_local(&p.id, part_name, emitted)?;
            let method = if quantity.is_some() {
                "occurrence"
            } else {
                "place_feature"
            };
            imports.placement = true;
            let start_line = w.current_line();
            w.push_str(&format!(
                "        .{method}({}, {}, ",
                rust_str(feature_id),
                rust_str(strip_part_prefix(part_name, &p.id))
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
            if let Some(quantity) = quantity {
                w.push_line(&format!(", {quantity}).expect(\"valid occurrence\")"));
            } else {
                w.push_line(")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        SET_HIDDEN => {
            let p = SetHiddenParams::from_json(&record.params)?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            w.push_line(&format!(
                "        .hide({}, {}, {})",
                rust_str(feature_id),
                rust_str(target),
                p.hidden
            ));
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        MIRROR => {
            let p: MirrorParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {MIRROR} params: {e}"))?;
            let target = strip_part_prefix(part_name, &p.id);
            let start_line = w.current_line();
            if p.origin.is_none()
                && p.normal.is_none()
                && p.name.is_none()
                && p.unit.is_none()
                && let Some(plane_name) = p.plane.as_deref()
                && known_datums.contains(plane_name)
            {
                w.push_line(&format!(
                    "        .mirror_on({}, {}, {})",
                    rust_str(feature_id),
                    rust_str(target),
                    rust_str(plane_name),
                ));
            } else {
                let base = cadio_model::commands::plane(p.plane.as_deref())?;
                let origin = p
                    .origin
                    .unwrap_or([base.origin.x, base.origin.y, base.origin.z]);
                let normal = p
                    .normal
                    .unwrap_or([base.normal.x, base.normal.y, base.normal.z]);
                let model_plane = cadio_model::Plane::new(
                    cadio_model::Point3::new(origin[0], origin[1], origin[2]),
                    cadio_model::Vector3::new(normal[0], normal[1], normal[2]),
                    base.x_axis,
                );
                match p.name.as_deref() {
                    None => w.push_str(&format!(
                        "        .mirror({}, {}, ",
                        rust_str(feature_id),
                        rust_str(target)
                    )),
                    Some(name) => w.push_str(&format!(
                        "        .mirror_named({}, {}, {}, ",
                        rust_str(feature_id),
                        rust_str(name),
                        rust_str(target)
                    )),
                }
                w.push_str("cadio_model::Plane::new(cadio_model::Point3::new(");
                for (idx, coord) in origin.iter().enumerate() {
                    if idx > 0 {
                        w.push_str(", ");
                    }
                    let path = format!("origin[{idx}]");
                    if p.origin.is_some() {
                        w.push_field(*coord, record, record_index, &path, &path, bindings);
                    } else {
                        w.push_coord(*coord, record, &path, bindings);
                    }
                }
                w.push_str("), cadio_model::Vector3::new(");
                for (idx, coord) in normal.iter().enumerate() {
                    if idx > 0 {
                        w.push_str(", ");
                    }
                    let path = format!("normal[{idx}]");
                    if p.normal.is_some() {
                        w.push_field(*coord, record, record_index, &path, &path, bindings);
                    } else {
                        w.push_coord(*coord, record, &path, bindings);
                    }
                }
                w.push_line(&format!(
                    "), cadio_model::Vector3::new({}, {}, {})))",
                    fmt_f64(model_plane.x_axis.x),
                    fmt_f64(model_plane.x_axis.y),
                    fmt_f64(model_plane.x_axis.z),
                ));
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(Some(feature_id.to_owned()))
        }
        DATUM_PLANE => {
            let p: DatumPlaneParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DATUM_PLANE} params: {e}"))?;
            let start_line = w.current_line();
            if let Some(plane_name) = p.plane.as_deref()
                && p.origin.is_none()
                && p.normal.is_none()
                && p.x_axis.is_none()
                && p.unit.is_none()
            {
                match p.name.as_deref() {
                    None => w.push_str(&format!(
                        "        .datum_plane({}, {}, ",
                        rust_str(feature_id),
                        rust_str(plane_name),
                    )),
                    Some(name) => w.push_str(&format!(
                        "        .datum_plane_named({}, {}, {}, ",
                        rust_str(feature_id),
                        rust_str(name),
                        rust_str(plane_name),
                    )),
                }
                w.push_field(p.offset, record, record_index, "offset", "offset", bindings);
                w.push_line(")");
            } else if p.plane.is_none()
                && p.name.is_none()
                && p.unit.is_none()
                && p.offset == 0.0
                && !bindings.has(&record.id, "offset")
                && let (Some(origin), Some(normal), Some(x_axis)) = (p.origin, p.normal, p.x_axis)
            {
                w.push_str(&format!(
                    "        .datum_plane_frame({}, cadio_model::Plane::new(cadio_model::Point3::new(",
                    rust_str(feature_id),
                ));
                push_vec3_fields(w, &origin, "origin", record, record_index, bindings);
                w.push_str("), cadio_model::Vector3::new(");
                push_vec3_fields(w, &normal, "normal", record, record_index, bindings);
                w.push_line(&format!(
                    "), cadio_model::Vector3::new({}, {}, {})))",
                    fmt_f64(x_axis[0]),
                    fmt_f64(x_axis[1]),
                    fmt_f64(x_axis[2]),
                ));
            } else {
                imports.cmd_imports.insert("Command");
                imports.cmd_imports.insert("DatumPlaneParams");
                w.push_str(&format!(
                    "        .feature({}, Command::DatumPlane(DatumPlaneParams {{ name: {}, plane: {}, offset: ",
                    rust_str(feature_id),
                    opt_str_owned(p.name.as_deref()),
                    opt_str_owned(p.plane.as_deref()),
                ));
                w.push_field(p.offset, record, record_index, "offset", "offset", bindings);
                w.push_str(", origin: ");
                push_opt_vec3(w, p.origin, "origin", record, record_index, bindings);
                w.push_str(", normal: ");
                push_opt_vec3(w, p.normal, "normal", record, record_index, bindings);
                w.push_str(", x_axis: ");
                match p.x_axis {
                    None => w.push_str("None"),
                    Some(x) => w.push_str(&format!(
                        "Some([{}, {}, {}])",
                        fmt_f64(x[0]),
                        fmt_f64(x[1]),
                        fmt_f64(x[2]),
                    )),
                }
                w.push_line(&format!(
                    ", unit: {} }}))",
                    opt_str_owned(p.unit.as_deref())
                ));
                w.push_line("        .expect(\"valid unique feature id\")");
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        DATUM_AXIS => {
            let p: DatumAxisParams = serde_json::from_value(record.params.clone())
                .map_err(|e| format!("invalid {DATUM_AXIS} params: {e}"))?;
            let start_line = w.current_line();
            match (&p.axis, &p.origin, &p.direction) {
                (Some(axis), None, None) if p.name.is_none() && p.unit.is_none() => {
                    w.push_line(&format!(
                        "        .datum_axis_on({}, {})",
                        rust_str(feature_id),
                        rust_str(axis),
                    ));
                }
                (None, Some(origin), Some(dir)) if p.unit.is_none() => {
                    match p.name.as_deref() {
                        None => {
                            w.push_str(&format!("        .datum_axis({}, [", rust_str(feature_id),))
                        }
                        Some(name) => w.push_str(&format!(
                            "        .datum_axis_named({}, {}, [",
                            rust_str(feature_id),
                            rust_str(name),
                        )),
                    }
                    push_vec3_fields(w, origin, "origin", record, record_index, bindings);
                    w.push_str("], [");
                    push_vec3_fields(w, dir, "direction", record, record_index, bindings);
                    w.push_line("])");
                }
                _ => {
                    imports.cmd_imports.insert("Command");
                    imports.cmd_imports.insert("DatumAxisParams");
                    w.push_str(&format!(
                        "        .feature({}, Command::DatumAxis(DatumAxisParams {{ name: {}, axis: {}, origin: ",
                        rust_str(feature_id),
                        opt_str_owned(p.name.as_deref()),
                        opt_str_owned(p.axis.as_deref()),
                    ));
                    push_opt_vec3(w, p.origin, "origin", record, record_index, bindings);
                    w.push_str(", direction: ");
                    push_opt_vec3(w, p.direction, "direction", record, record_index, bindings);
                    w.push_line(&format!(
                        ", unit: {} }}))",
                        opt_str_owned(p.unit.as_deref())
                    ));
                    w.push_line("        .expect(\"valid unique feature id\")");
                }
            }
            let end_line = w.current_line() - 1;
            w.record_line_range(start_line, end_line, record_index, &record.id, entity_ids);
            Ok(None)
        }
        _ => super::features_advanced::emit_advanced_feature(
            w,
            imports,
            bindings,
            part_name,
            record_index,
            record,
            feature_id,
            entity_ids,
            known_datums,
        ),
    }
}
