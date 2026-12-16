//! A document pattern starts at the seed's placement at the time of the
//! command. The typed assembly takes that starting placement explicitly.
use super::*;

pub(super) fn seeds(document: &Document) -> BTreeMap<usize, (usize, &Record)> {
    let mut instances = BTreeSet::new();
    let mut places = BTreeMap::new();
    let mut seeds = BTreeMap::new();
    for (i, r) in document.program.iter().enumerate() {
        match r.command.as_str() {
            OCCURRENCE => {
                let id = r
                    .resolved
                    .get("created")
                    .and_then(|ids| ids.first())
                    .unwrap_or(&r.id);
                instances.insert(id.as_str());
            }
            PLACE => {
                // A nested seed contributes its own transform when the
                // assembly is composed. Only a raw body needs a starting pose.
                if let Some(id) = r.params["id"].as_str()
                    && !instances.contains(id)
                {
                    places.insert(id, (i, r));
                }
            }
            PATTERN_LINEAR | PATTERN_CIRCULAR => {
                if let Some(id) = r.params["definition"].as_str()
                    && let Some(&place) = places.get(id)
                {
                    seeds.insert(i, place);
                }
            }
            _ => {}
        }
    }
    seeds
}

pub(super) fn emit(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    index: usize,
    record: &Record,
    entity_ids: &[String],
) -> Result<(), String> {
    let start = w.current_line();
    if record.command == PATTERN_LINEAR {
        let p: PatternLinearParams = serde_json::from_value(record.params.clone())
            .map_err(|e| format!("invalid {PATTERN_LINEAR} params: {e}"))?;
        let scale = bindings.units.length_scale_from(p.unit.as_deref())?;
        w.push_str(&format!(
            "    assembly = assembly.pattern_linear({}, ",
            rust_str(bindings.definition(&p.definition)?)
        ));
        emit_start(
            w,
            imports,
            bindings,
            index,
            record,
            p.offset.map(|v| (v, scale)),
        )?;
        w.push_str(", [");
        push_vec3_fields(w, &p.direction, "direction", record, index, bindings);
        w.push_str(&format!("], {}, ", p.count));
        length(w, bindings, index, record, "spacing", p.spacing, scale);
    } else {
        let p: PatternCircularParams = serde_json::from_value(record.params.clone())
            .map_err(|e| format!("invalid {PATTERN_CIRCULAR} params: {e}"))?;
        let scale = bindings.units.length_scale_from(p.unit.as_deref())?;
        w.push_str(&format!(
            "    assembly = assembly.pattern_circular({}, ",
            rust_str(bindings.definition(&p.definition)?)
        ));
        emit_start(w, imports, bindings, index, record, None)?;
        w.push_str(", [");
        for (axis, value) in p.origin.into_iter().enumerate() {
            if axis > 0 {
                w.push_str(", ");
            }
            length(
                w,
                bindings,
                index,
                record,
                &format!("origin[{axis}]"),
                value,
                scale,
            );
        }
        w.push_str("], [");
        push_vec3_fields(w, &p.axis, "axis", record, index, bindings);
        w.push_str(&format!("], {}, ", p.count));
        w.push_field(
            p.angle_degrees,
            record,
            index,
            "angle_degrees",
            "angle_degrees",
            bindings,
        );
    }
    w.push_line(", 1)?;");
    w.record_line_range(start, w.current_line() - 1, index, &record.id, entity_ids);
    Ok(())
}

fn emit_start(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    index: usize,
    record: &Record,
    offset: Option<([f64; 3], f64)>,
) -> Result<(), String> {
    let seed = bindings.pattern_seeds.get(&index).copied();
    let pose = seed
        .map(|(_, r)| PlaceParams::from_json(&r.params))
        .transpose()?;
    let (xyz, angles) = pose.map_or(([0.; 3], [0.; 3]), |p| {
        ([p.x, p.y, p.z], [p.spin, p.tilt, p.roll])
    });
    let (i, r) = seed.unwrap_or((index, record));
    if let Some((delta, scale)) = offset {
        imports.mm = true;
        w.push_str("Placement::at(");
        for (axis, key) in ["x", "y", "z"].into_iter().enumerate() {
            if axis > 0 {
                w.push_str(", ");
            }
            w.push_str("mm(");
            if seed.is_some() && (xyz[axis] != 0. || bindings.has(&r.id, key)) {
                w.push_field(xyz[axis], r, i, key, key, bindings);
                w.push_str(" + ");
            }
            let path = format!("offset[{axis}]");
            length(w, bindings, index, record, &path, delta[axis], scale);
            w.push_str(")");
        }
        w.push_str(")");
        emit_angles(w, bindings, r, i, angles);
    } else {
        emit_placement_expr(w, imports, bindings, r, i, xyz, angles);
    }
    Ok(())
}

/// Scale the expression, leaving the parameter and the editable literal in
/// their stated units. Directions, angles and seed coordinates are independent.
fn length(
    w: &mut SourceWriter,
    bindings: &LiftContext<'_>,
    index: usize,
    record: &Record,
    path: &str,
    value: f64,
    scale: f64,
) {
    if scale != 1.0 {
        w.push_str(&format!("{} * (", fmt_f64(scale)));
    }
    w.push_field(value, record, index, path, path, bindings);
    if scale != 1.0 {
        w.push_str(")");
    }
}
