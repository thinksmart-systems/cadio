//! Datum, selector, outline, mirror-plane, and constraint resolution helpers for [`super::Part`].

use super::*;

pub(super) fn qualify_in_part(part_name: &str, name: &str) -> String {
    if name.contains('/') {
        name.to_owned()
    } else {
        format!("{part_name}/{name}")
    }
}

pub(super) fn resolve_plane_word(
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    word: Option<&str>,
    part_name: &str,
) -> Result<cadio_model::Plane, String> {
    let Some(name) = word else {
        return Ok(cadio_model::Plane::xy());
    };
    if let Some(plane) = datum_planes
        .get(name)
        .or_else(|| datum_planes.get(&qualify_in_part(part_name, name)))
    {
        return Ok(*plane);
    }
    cadio_model::commands::plane(Some(name))
}

pub(super) fn resolve_plane_ref(
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    plane_ref: &PlaneRef,
    unit: Option<&str>,
    part_name: &str,
) -> Result<cadio_model::Plane, String> {
    match plane_ref {
        PlaneRef::Named(name) => resolve_plane_word(datum_planes, Some(name.as_str()), part_name),
        PlaneRef::Explicit(explicit) => {
            let scale = Unit::Millimetre.length_scale_from(unit)?;
            let origin = cadio_model::Point3::new(
                explicit.origin[0] * scale,
                explicit.origin[1] * scale,
                explicit.origin[2] * scale,
            );
            let normal = cadio_model::Vector3::new(
                explicit.normal[0],
                explicit.normal[1],
                explicit.normal[2],
            );
            let normal_unit = normal
                .normalized()
                .ok_or_else(|| "plane normal must be finite and non-zero".to_owned())?;
            let x_axis = explicit
                .x_axis
                .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
                .unwrap_or_else(|| {
                    let helper = if normal_unit.x.abs() < 0.9 {
                        cadio_model::Vector3::new(1.0, 0.0, 0.0)
                    } else {
                        cadio_model::Vector3::new(0.0, 1.0, 0.0)
                    };
                    normal_unit.cross(helper)
                });
            Ok(cadio_model::Plane::new(origin, normal_unit, x_axis))
        }
    }
}

pub(super) fn resolve_direction_ref(
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    dir_ref: &DirectionRef,
    part_name: &str,
) -> Result<cadio_model::Vector3, String> {
    match dir_ref {
        DirectionRef::Vector(vec) => cadio_model::Vector3::new(vec[0], vec[1], vec[2])
            .normalized()
            .ok_or_else(|| "direction vector must be finite and non-zero".to_owned()),
        DirectionRef::Named(name) => {
            if let Some((_, dir)) = datum_axes
                .get(name.as_str())
                .or_else(|| datum_axes.get(&qualify_in_part(part_name, name)))
            {
                return cadio_model::Vector3::new(dir[0], dir[1], dir[2])
                    .normalized()
                    .ok_or_else(|| format!("datum axis `{name}` has zero direction"));
            }
            if let Some(plane) = datum_planes
                .get(name.as_str())
                .or_else(|| datum_planes.get(&qualify_in_part(part_name, name)))
            {
                return plane
                    .normal
                    .normalized()
                    .ok_or_else(|| format!("datum plane `{name}` has zero normal"));
            }
            match name.as_str() {
                "x" | "X" => Ok(cadio_model::Vector3::new(1.0, 0.0, 0.0)),
                "y" | "Y" => Ok(cadio_model::Vector3::new(0.0, 1.0, 0.0)),
                "z" | "Z" => Ok(cadio_model::Vector3::new(0.0, 0.0, 1.0)),
                other => Err(format!(
                    "`{other}` is not a direction or datum axis; write x, y, z, or a datum name"
                )),
            }
        }
    }
}

pub(super) fn resolve_datum_plane(
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    params: &DatumPlaneParams,
    part_name: &str,
) -> Result<cadio_model::Plane, String> {
    let scale = Unit::Millimetre.length_scale_from(params.unit.as_deref())?;
    let base = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
    let normal = params
        .normal
        .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
        .unwrap_or(base.normal)
        .normalized()
        .ok_or_else(|| "datum plane normal must be finite and non-zero".to_owned())?;
    let x_axis = params
        .x_axis
        .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
        .unwrap_or(base.x_axis);
    let base_origin = params
        .origin
        .map(|[x, y, z]| cadio_model::Point3::new(x * scale, y * scale, z * scale))
        .unwrap_or(base.origin);
    let origin = base_origin + normal * (params.offset * scale);
    Ok(cadio_model::Plane::new(origin, normal, x_axis))
}

pub(super) fn resolve_datum_axis(
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    params: &DatumAxisParams,
    part_name: &str,
) -> Result<([f64; 3], [f64; 3]), String> {
    let scale = Unit::Millimetre.length_scale_from(params.unit.as_deref())?;
    let (default_origin, default_dir) = if let Some(axis_name) = params.axis.as_deref() {
        if let Some((orig, dir)) = datum_axes
            .get(axis_name)
            .or_else(|| datum_axes.get(&qualify_in_part(part_name, axis_name)))
        {
            (*orig, *dir)
        } else if let Some(plane) = datum_planes
            .get(axis_name)
            .or_else(|| datum_planes.get(&qualify_in_part(part_name, axis_name)))
        {
            (
                [plane.origin.x, plane.origin.y, plane.origin.z],
                [plane.normal.x, plane.normal.y, plane.normal.z],
            )
        } else {
            match axis_name {
                "x" | "X" => ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                "y" | "Y" => ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                "z" | "Z" => ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
                other => {
                    return Err(format!(
                        "`{other}` is not a datum axis or plane; write x, y, z, or a datum name"
                    ));
                }
            }
        }
    } else {
        ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0])
    };
    let origin = params
        .origin
        .map(|[x, y, z]| [x * scale, y * scale, z * scale])
        .unwrap_or(default_origin);
    let raw_dir = params.direction.unwrap_or(default_dir);
    let unit_dir = cadio_model::Vector3::new(raw_dir[0], raw_dir[1], raw_dir[2])
        .normalized()
        .ok_or_else(|| "datum axis direction must be finite and non-zero".to_owned())?;
    Ok((origin, [unit_dir.x, unit_dir.y, unit_dir.z]))
}

pub(super) fn register_datum_plane(
    datum_planes: &mut BTreeMap<String, cadio_model::Plane>,
    datum_keys: &mut BTreeMap<String, u64>,
    feature: &Feature,
    display_name: Option<&str>,
    plane: cadio_model::Plane,
    key: u64,
) {
    datum_planes.insert(feature.id.qualified(), plane);
    datum_planes.insert(feature.id.feature().to_owned(), plane);
    datum_keys.insert(feature.id.qualified(), key);
    datum_keys.insert(feature.id.feature().to_owned(), key);
    if let Some(name) = display_name {
        datum_planes.insert(name.to_owned(), plane);
        datum_keys.insert(name.to_owned(), key);
    }
}

pub(super) fn register_datum_axis(
    datum_axes: &mut BTreeMap<String, ([f64; 3], [f64; 3])>,
    datum_keys: &mut BTreeMap<String, u64>,
    feature: &Feature,
    display_name: Option<&str>,
    axis: ([f64; 3], [f64; 3]),
    key: u64,
) {
    datum_axes.insert(feature.id.qualified(), axis);
    datum_axes.insert(feature.id.feature().to_owned(), axis);
    datum_keys.insert(feature.id.qualified(), key);
    datum_keys.insert(feature.id.feature().to_owned(), key);
    if let Some(name) = display_name {
        datum_axes.insert(name.to_owned(), axis);
        datum_keys.insert(name.to_owned(), key);
    }
}

pub(super) fn resolve_edge_list(
    body: &Body,
    edges: Option<&[usize]>,
    edge_ids: Option<&[u64]>,
    seed_edge: Option<usize>,
    tangent_chain: bool,
    angle_tolerance: Option<f64>,
) -> Result<Vec<cadio_model::EntityId>, String> {
    let mut seeds = Vec::new();
    if let Some(ids) = edge_ids {
        for &raw in ids {
            let eid = cadio_model::EntityId::new(raw);
            if body.edge(eid).is_none() {
                return Err(format!("edge id {raw} does not exist on target body"));
            }
            if !seeds.contains(&eid) {
                seeds.push(eid);
            }
        }
    }
    if let Some(indices) = edges {
        for &idx in indices {
            let edge = body.edges.get(idx).ok_or_else(|| {
                format!("edge index {idx} out of range ({} edges)", body.edges.len())
            })?;
            if !seeds.contains(&edge.id) {
                seeds.push(edge.id);
            }
        }
    }
    if let Some(seed_idx) = seed_edge {
        let edge = body.edges.get(seed_idx).ok_or_else(|| {
            format!(
                "seed_edge index {seed_idx} out of range ({} edges)",
                body.edges.len()
            )
        })?;
        if !seeds.contains(&edge.id) {
            seeds.push(edge.id);
        }
    }
    if seeds.is_empty() {
        return Err("no edges selected".to_owned());
    }
    if !tangent_chain {
        return Ok(seeds);
    }
    let tol = angle_tolerance.unwrap_or(1e-6);
    let mut expanded = Vec::new();
    for seed in seeds {
        for eid in cadio_kernel::blend::propagate_tangent_chain(body, seed, tol) {
            if !expanded.contains(&eid) {
                expanded.push(eid);
            }
        }
    }
    Ok(expanded)
}

pub(super) fn resolve_single_edge(
    body: &Body,
    edge: Option<usize>,
    edge_id: Option<u64>,
) -> Result<cadio_model::EntityId, String> {
    if let Some(raw) = edge_id {
        let eid = cadio_model::EntityId::new(raw);
        if body.edge(eid).is_none() {
            return Err(format!("edge id {raw} does not exist on target body"));
        }
        return Ok(eid);
    }
    if let Some(idx) = edge {
        return body
            .edges
            .get(idx)
            .map(|e| e.id)
            .ok_or_else(|| format!("edge index {idx} out of range ({} edges)", body.edges.len()));
    }
    Err("variable fillet selects no edge".to_owned())
}

pub(super) fn resolve_face_list(
    body: &Body,
    faces: &[usize],
    face_ids: Option<&[u64]>,
) -> Result<Vec<cadio_model::EntityId>, String> {
    let all_faces: Vec<&cadio_model::Face> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .collect();
    let mut resolved = Vec::new();
    if let Some(ids) = face_ids {
        for &raw in ids {
            let fid = cadio_model::EntityId::new(raw);
            if !all_faces.iter().any(|face| face.id == fid) {
                return Err(format!("face id {raw} does not exist on target body"));
            }
            if !resolved.contains(&fid) {
                resolved.push(fid);
            }
        }
    }
    for &idx in faces {
        let face = all_faces
            .get(idx)
            .ok_or_else(|| format!("face index {idx} out of range ({} faces)", all_faces.len()))?;
        if !resolved.contains(&face.id) {
            resolved.push(face.id);
        }
    }
    if resolved.is_empty() {
        return Err("no faces selected".to_owned());
    }
    Ok(resolved)
}

pub(super) fn resolve_face_selector(
    body: &Body,
    selector: u64,
) -> Result<cadio_model::EntityId, String> {
    let all_faces: Vec<&cadio_model::Face> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .collect();
    if let Some(face) = all_faces.iter().find(|face| face.id.value() == selector) {
        return Ok(face.id);
    }
    if let Ok(idx) = usize::try_from(selector)
        && let Some(face) = all_faces.get(idx)
    {
        return Ok(face.id);
    }
    Err(format!(
        "face selector {selector} does not match a face id or index ({} faces)",
        all_faces.len()
    ))
}

pub(super) fn resolve_face_selectors(
    body: &Body,
    selectors: &[u64],
) -> Result<Vec<cadio_model::EntityId>, String> {
    if selectors.is_empty() {
        return Err("no faces selected".to_owned());
    }
    let mut resolved = Vec::with_capacity(selectors.len());
    for &selector in selectors {
        let fid = resolve_face_selector(body, selector)?;
        if !resolved.contains(&fid) {
            resolved.push(fid);
        }
    }
    Ok(resolved)
}

pub(super) fn resolve_vertex_selector(
    body: &Body,
    selector: u64,
) -> Result<cadio_model::EntityId, String> {
    if let Some(vertex) = body.vertices.iter().find(|v| v.id.value() == selector) {
        return Ok(vertex.id);
    }
    if let Ok(idx) = usize::try_from(selector)
        && let Some(vertex) = body.vertices.get(idx)
    {
        return Ok(vertex.id);
    }
    Err(format!(
        "vertex selector {selector} does not match a vertex id or index ({} vertices)",
        body.vertices.len()
    ))
}

pub(super) fn build_profile_from_outline(
    points: &[[f64; 2]],
    arcs: &[ProfileArc],
    holes: &[Vec<[f64; 2]>],
) -> Result<Profile, String> {
    let pts: Vec<cadio_model::Point2> = points
        .iter()
        .map(|point| cadio_model::Point2::new(point[0], point[1]))
        .collect();
    let segments = (0..pts.len())
        .map(|index| {
            let from = pts[index];
            let to = pts[(index + 1) % pts.len()];
            match arcs.iter().find(|arc| arc.after == index) {
                Some(arc) => cadio_model::Segment::arc_through(
                    from,
                    cadio_model::Point2::new(arc.through[0], arc.through[1]),
                    to,
                ),
                None => Ok(cadio_model::Segment::Line { from, to }),
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|problem| problem.words().to_owned())?;
    let mut profile = Profile::from_segments(segments);
    if !holes.is_empty() {
        let hole_loops = holes
            .iter()
            .map(|hole| {
                if hole.len() < 3 {
                    return Err(if hole.is_empty() {
                        cadio_model::ProfileError::Empty.words().to_owned()
                    } else {
                        cadio_model::ProfileError::NoArea.words().to_owned()
                    });
                }
                let corners: Vec<cadio_model::Point2> = hole
                    .iter()
                    .map(|point| cadio_model::Point2::new(point[0], point[1]))
                    .collect();
                Ok((0..corners.len())
                    .map(|index| cadio_model::Segment::Line {
                        from: corners[index],
                        to: corners[(index + 1) % corners.len()],
                    })
                    .collect::<Vec<_>>())
            })
            .collect::<Result<Vec<_>, _>>()?;
        profile = profile.with_holes(hole_loops);
    }
    profile
        .check()
        .map_err(|problem| problem.words().to_owned())?;
    Ok(profile)
}

pub(super) fn profile_from_recipe(
    command: &str,
    params_val: &Value,
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    part_name: &str,
) -> Result<(Profile, cadio_model::Plane), String> {
    match command {
        CREATE_BODY => {
            let params: CreateBodyParams =
                serde_json::from_value(params_val.clone()).map_err(|e| e.to_string())?;
            let plane = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
            Ok((Profile::rectangle(params.width, params.height), plane))
        }
        CREATE_PROFILE => {
            let params: CreateProfileParams =
                serde_json::from_value(params_val.clone()).map_err(|e| e.to_string())?;
            let profile = build_profile_from_outline(&params.points, &params.arcs, &params.holes)?;
            let base = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
            let plane = cadio_model::Plane {
                origin: base.origin + base.normal * params.at,
                ..base
            };
            Ok((profile, plane))
        }
        CREATE_CYLINDER => {
            let params = CylinderParams::from_json(params_val)?;
            Ok((Profile::circle(params.radius), cadio_model::Plane::xy()))
        }
        CREATE_SLOT => {
            let params = SlotParams::from_json(params_val)?;
            let plane = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
            Ok((Profile::slot(params.length, params.width), plane))
        }
        other => Err(format!("`{other}` does not define a 2D profile")),
    }
}

pub(super) fn scale_curve_def(
    curve: &cadio_model::CurveDef,
    scale: f64,
) -> Result<cadio_model::CurveDef, String> {
    if (scale - 1.0).abs() <= f64::EPSILON {
        return Ok(curve.clone());
    }
    let scale_pt =
        |p: cadio_model::Point3| cadio_model::Point3::new(p.x * scale, p.y * scale, p.z * scale);
    match curve {
        cadio_model::CurveDef::Line {
            origin,
            direction,
            length,
        } => Ok(cadio_model::CurveDef::Line {
            origin: scale_pt(*origin),
            direction: *direction,
            length: length * scale,
        }),
        cadio_model::CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Ok(cadio_model::CurveDef::Circle {
            centre: scale_pt(*centre),
            normal: *normal,
            radius: radius * scale,
            start: *start,
            span: *span,
        }),
        cadio_model::CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Ok(cadio_model::CurveDef::Ellipse {
            centre: scale_pt(*centre),
            normal: *normal,
            x_axis: *x_axis,
            major: major * scale,
            minor: minor * scale,
            start: *start,
            span: *span,
        }),
        cadio_model::CurveDef::Nurbs(nurbs) => {
            let mut scaled = nurbs.clone();
            scaled.control = scaled.control.into_iter().map(scale_pt).collect();
            scaled.validate().map_err(|e| e.to_string())?;
            Ok(cadio_model::CurveDef::Nurbs(scaled))
        }
        cadio_model::CurveDef::CylinderSeam { .. } => {
            Err("cylinder seam curves cannot be used as a sweep spine".to_owned())
        }
    }
}

pub(super) fn parse_sweep_text_path(
    text: &str,
    plane: &cadio_model::Plane,
    scale: f64,
) -> Result<Vec<cadio_model::Point3>, String> {
    let mut points = Vec::new();
    for pair in text.split_whitespace() {
        let Some((xs, ys)) = pair.split_once(',') else {
            return Err(format!("invalid sweep path waypoint `{pair}`"));
        };
        let x: f64 = xs
            .parse()
            .map_err(|_| format!("invalid x coordinate in `{pair}`"))?;
        let y: f64 = ys
            .parse()
            .map_err(|_| format!("invalid y coordinate in `{pair}`"))?;
        points.push(plane.point_at(x * scale, y * scale, 0.0));
    }
    if points.len() < 2 {
        return Err("sweep path needs at least two waypoints".to_owned());
    }
    Ok(points)
}

pub(super) fn mirror_params(
    id: String,
    name: Option<&str>,
    plane: cadio_model::Plane,
) -> MirrorParams {
    MirrorParams {
        id,
        name: name.map(ToOwned::to_owned),
        plane: None,
        origin: Some([plane.origin.x, plane.origin.y, plane.origin.z]),
        normal: Some([plane.normal.x, plane.normal.y, plane.normal.z]),
        unit: None,
    }
}

pub(super) fn resolve_mirror_plane(
    params: &MirrorParams,
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    part_name: &str,
) -> Result<cadio_model::Plane, String> {
    let base = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
    let unit_scale = Unit::Millimetre.length_scale_from(params.unit.as_deref())?;
    let origin = params
        .origin
        .map(|[x, y, z]| cadio_model::Point3::new(x * unit_scale, y * unit_scale, z * unit_scale))
        .unwrap_or(base.origin);
    let normal = params
        .normal
        .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
        .unwrap_or(base.normal);
    if !origin.x.is_finite() || !origin.y.is_finite() || !origin.z.is_finite() {
        return Err("mirror plane origin must have finite coordinates".to_owned());
    }
    if normal.normalized().is_none() {
        return Err("mirror plane normal must be finite and non-zero".to_owned());
    }
    Ok(cadio_model::Plane::new(origin, normal, base.x_axis))
}

pub(super) fn validate_document_records(records: &[Record]) -> Result<(), String> {
    let mut datum_names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for record in records {
        match record.command.as_str() {
            DATUM_PLANE => {
                cadio_model::commands::validate_record(DATUM_PLANE, &record.params)
                    .map_err(|err| format!("`{}`: {err}", record.id))?;
                datum_names.insert(record.id.clone());
                if let Some((_, feat)) = record.id.split_once('/') {
                    datum_names.insert(feat.to_owned());
                }
                if let Some(name) = record.params.get("name").and_then(Value::as_str) {
                    datum_names.insert(name.to_owned());
                }
            }
            MIRROR => {
                let mut params = record.params.clone();
                if let Some(plane) = params.get("plane").and_then(Value::as_str)
                    && datum_names.contains(plane)
                    && let Some(obj) = params.as_object_mut()
                {
                    obj.remove("plane");
                }
                cadio_model::commands::validate_record(MIRROR, &params)
                    .map_err(|err| format!("`{}`: {err}", record.id))?;
            }
            DATUM_AXIS
            | CHAMFER
            | FILLET_VARIABLE
            | FILLET_TRITANGENT
            | FILLET_FACE_TO_FACE
            | FILLET_VERTEX_SETBACK
            | DRAFT
            | SWEEP
            | LOFT
            | EXTRUDE_TO_LIMIT
            | FILLET
            | OFFSET_FACES
            | MOVE_FACES
            | REPLACE_FACE
            | DELETE_FACES
            | DEFEATURE
            | HEAL
            | CONCATENATE_SURFACES
            | FILL_N_SIDED
            | cadio_model::commands::FAIR_CURVE
            | cadio_model::commands::FAIR_SURFACE
            | cadio_model::commands::MATCH_SURFACE
            | cadio_model::commands::SUBD_TO_NURBS
            | cadio_model::commands::NURBS_TO_SUBD
            | PARTITION
            | TORUS => {
                cadio_model::commands::validate_record(&record.command, &record.params)
                    .map_err(|err| format!("`{}`: {err}", record.id))?;
            }
            CREATE_BODY | CREATE_PROFILE => {
                let mut params = record.params.clone();
                if let Some(plane) = params.get("plane").and_then(Value::as_str)
                    && datum_names.contains(plane)
                    && let Some(obj) = params.as_object_mut()
                {
                    obj.remove("plane");
                }
                cadio_model::commands::validate_record(&record.command, &params)
                    .map_err(|err| format!("`{}`: {err}", record.id))?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn validate_document_constraints(records: &[Record]) -> Result<(), String> {
    for record in records {
        if record.command == SET_CONSTRAINTS {
            let params = SetConstraintsParams::from_json(&record.params)
                .map_err(|err| format!("`{}`: {err}", record.id))?;
            validate_constraints(&record.id, &params.constraints)?;
        }
    }
    Ok(())
}

pub(super) fn validate_constraints(
    record_id: &str,
    constraints: &[SketchConstraint],
) -> Result<(), String> {
    for constraint in constraints {
        if let crate::sketch::ConstraintKind::Radius { arc, value } = constraint.kind
            && (!value.is_finite() || value <= 0.0)
        {
            return Err(format!(
                "`{record_id}`: radius constraint on arc {arc} must be positive and finite, got {value}"
            ));
        }
    }
    Ok(())
}

/// The edges a fillet may round on a swept body: the straight ones running along the sweep.
pub(super) fn vertical_edges(body: &Body) -> Vec<cadio_model::EntityId> {
    body.edges
        .iter()
        .filter(|edge| {
            matches!(
                body.curves.get(edge.curve.0),
                Some(cadio_model::CurveDef::Line { direction, .. })
                    if direction.z.abs() > 0.999
            )
        })
        .map(|edge| edge.id)
        .collect()
}

/// Build a `BodyKind::Sheet` from one or more NURBS surface patches with boundary loops and pcurves.
pub(super) fn nurbs_surfaces_to_sheet_body(
    surfaces: &[NurbsSurface],
    tolerance: Tolerance,
) -> Result<Body, String> {
    cadio_kernel::shell::sheet_body_from_surfaces(surfaces, tolerance)
}
