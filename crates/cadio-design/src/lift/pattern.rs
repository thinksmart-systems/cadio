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

pub(super) fn emit_start(
    w: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &LiftContext<'_>,
    index: usize,
    record: &Record,
    offset: Option<[f64; 3]>,
) -> Result<(), String> {
    let seed = bindings.pattern_seeds.get(&index).copied();
    let pose = seed
        .map(|(_, r)| PlaceParams::from_json(&r.params))
        .transpose()?;
    let (xyz, angles) = pose.map_or(([0.; 3], [0.; 3]), |p| {
        ([p.x, p.y, p.z], [p.spin, p.tilt, p.roll])
    });
    let (i, r) = seed.unwrap_or((index, record));
    if let Some(delta) = offset {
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
            w.push_field(delta[axis], record, index, &path, &path, bindings);
            w.push_str(")");
        }
        w.push_str(")");
        emit_angles(w, bindings, r, i, angles);
    } else {
        emit_placement_expr(w, imports, bindings, r, i, xyz, angles);
    }
    Ok(())
}
