//! Derive dimension, translation and rotation handles from the live modeling commands.
use super::*;
use cadio_model::Point3;
fn entity_world_bounds(entity: &SceneEntity) -> Option<(Vec3, Vec3)> {
    let mut min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut any = false;
    let mut consider = |p: Vec3| {
        if !p.is_finite() {
            return;
        }
        any = true;
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        min.z = min.z.min(p.z);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
        max.z = max.z.max(p.z);
    };
    for ring in &entity.faces {
        for &p in ring {
            consider(p);
        }
    }
    for curve in &entity.edges {
        for p in curve.sampled_between() {
            consider(p);
        }
    }
    any.then_some((min, max))
}

fn place_point(placement: Placement, p: Vec3) -> Vec3 {
    let out = placement.apply(Point3::new(f64::from(p.x), f64::from(p.y), f64::from(p.z)));
    Vec3::new(out.x as f32, out.y as f32, out.z as f32)
}

fn place_dir(placement: Placement, d: Vec3) -> Vec3 {
    let p0 = placement.apply(Point3::new(0.0, 0.0, 0.0));
    let p1 = placement.apply(Point3::new(f64::from(d.x), f64::from(d.y), f64::from(d.z)));
    Vec3::new(
        (p1.x - p0.x) as f32,
        (p1.y - p0.y) as f32,
        (p1.z - p0.z) as f32,
    )
    .normalize()
    .unwrap_or(d)
}

fn bounds_face_anchor(min: Vec3, max: Vec3, dir: Vec3) -> Vec3 {
    let center = Vec3::new(
        (min.x + max.x) * 0.5,
        (min.y + max.y) * 0.5,
        (min.z + max.z) * 0.5,
    );
    let d = dir.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let half = 0.5
        * (d.x.abs() * (max.x - min.x) + d.y.abs() * (max.y - min.y) + d.z.abs() * (max.z - min.z));
    center + d * half
}

fn plane_axes(plane_word: Option<&str>) -> (Vec3, Vec3, Vec3) {
    let plane =
        cadio_model::commands::plane(plane_word).unwrap_or_else(|_| cadio_model::Plane::xy());
    let u = plane.x_axis;
    let v = plane.y_axis();
    let n = plane.normal;
    (
        Vec3::new(u.x as f32, u.y as f32, u.z as f32),
        Vec3::new(v.x as f32, v.y as f32, v.z as f32),
        Vec3::new(n.x as f32, n.y as f32, n.z as f32),
    )
}

fn find_row<'a>(rows: &'a [ParamRow], key: &str) -> Option<&'a ParamRow> {
    rows.iter().find(|row| row.key == key)
}

fn push_move_triad(
    out: &mut Vec<GizmoHandle>,
    rows: &[ParamRow],
    min: Vec3,
    max: Vec3,
    is_session_edit: bool,
) {
    let hub = Vec3::new(
        (min.x + max.x) * 0.5,
        (min.y + max.y) * 0.5,
        (min.z + max.z) * 0.5,
    );
    for (key, axis_label, dir, color) in [
        ("x", "X", Vec3::new(1.0, 0.0, 0.0), GizmoColor::AxisX),
        ("y", "Y", Vec3::new(0.0, 1.0, 0.0), GizmoColor::AxisY),
        ("z", "Z", Vec3::new(0.0, 0.0, 1.0), GizmoColor::AxisZ),
    ] {
        if let Some(row) = find_row(rows, key) {
            out.push(GizmoHandle {
                name: format!("gizmo:move:{key}"),
                label: axis_label.to_owned(),
                origin: hub,
                axis: dir,
                scale: 1.0,
                color,
                row: row.clone(),
                is_session_edit,
                is_context_preview: false,
                triad: true,
                is_rotate: false,
            });
        }
    }
}

fn push_rotate_rings(
    out: &mut Vec<GizmoHandle>,
    rows: &[ParamRow],
    min: Vec3,
    max: Vec3,
    is_session_edit: bool,
) {
    let center = Vec3::new(
        (min.x + max.x) * 0.5,
        (min.y + max.y) * 0.5,
        (min.z + max.z) * 0.5,
    );
    for (key, label, axis, color) in [
        ("tilt", "Tilt", Vec3::new(1.0, 0.0, 0.0), GizmoColor::AxisX),
        ("roll", "Roll", Vec3::new(0.0, 1.0, 0.0), GizmoColor::AxisY),
        ("spin", "Spin", Vec3::new(0.0, 0.0, 1.0), GizmoColor::AxisZ),
    ] {
        if let Some(row) = find_row(rows, key) {
            out.push(GizmoHandle {
                name: format!("gizmo:rotate:{key}"),
                label: label.to_owned(),
                origin: center,
                axis,
                scale: 1.0,
                color,
                row: row.clone(),
                is_session_edit,
                is_context_preview: false,
                triad: false,
                is_rotate: true,
            });
        }
    }
}

fn push_dimension_handles(
    out: &mut Vec<GizmoHandle>,
    command: &str,
    params: &Value,
    rows: &[ParamRow],
    bounds: (Vec3, Vec3),
    placement: Placement,
    is_session_edit: bool,
) {
    let (min, max) = bounds;
    let center = Vec3::new(
        (min.x + max.x) * 0.5,
        (min.y + max.y) * 0.5,
        (min.z + max.z) * 0.5,
    );
    let plane = params.get("plane").and_then(Value::as_str);
    let (local_u, local_v, local_n) = plane_axes(plane);
    let world_u = place_dir(placement, local_u);
    let world_v = place_dir(placement, local_v);
    let world_n = place_dir(placement, local_n);

    let dim_handle = |name: String,
                      label: String,
                      origin: Vec3,
                      axis: Vec3,
                      scale: f32,
                      color: GizmoColor,
                      row: &ParamRow| {
        GizmoHandle {
            name,
            label,
            origin,
            axis,
            scale,
            color,
            row: row.clone(),
            is_session_edit,
            is_context_preview: false,
            triad: false,
            is_rotate: false,
        }
    };

    match command {
        cadio_model::commands::CREATE_BODY => {
            if let Some(row) = find_row(rows, "above") {
                out.push(dim_handle(
                    "gizmo:above".to_owned(),
                    "Above".to_owned(),
                    bounds_face_anchor(min, max, world_n),
                    world_n,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "width") {
                out.push(dim_handle(
                    "gizmo:width".to_owned(),
                    "Width".to_owned(),
                    bounds_face_anchor(min, max, world_u),
                    world_u,
                    2.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "height") {
                out.push(dim_handle(
                    "gizmo:height".to_owned(),
                    "Height".to_owned(),
                    bounds_face_anchor(min, max, world_v),
                    world_v,
                    2.0,
                    GizmoColor::AxisY,
                    row,
                ));
            }
        }
        "doc.create_cylinder" => {
            if let Some(row) = find_row(rows, "height") {
                let axis = place_dir(placement, Vec3::new(0.0, 0.0, 1.0));
                out.push(dim_handle(
                    "gizmo:height".to_owned(),
                    "Height".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    2.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "radius") {
                let axis = place_dir(placement, Vec3::new(1.0, 0.0, 0.0));
                out.push(dim_handle(
                    "gizmo:radius".to_owned(),
                    "Radius".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
        }
        "doc.create_slot" => {
            if let Some(row) = find_row(rows, "height") {
                out.push(dim_handle(
                    "gizmo:height".to_owned(),
                    "Height".to_owned(),
                    bounds_face_anchor(min, max, world_n),
                    world_n,
                    2.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "length") {
                out.push(dim_handle(
                    "gizmo:length".to_owned(),
                    "Length".to_owned(),
                    bounds_face_anchor(min, max, world_u),
                    world_u,
                    2.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
        }
        cadio_model::commands::FILLET => {
            if let Some(row) = find_row(rows, "radius") {
                let corner = Vec3::new(max.x, min.y, center.z);
                let dir = Vec3::new(1.0, -1.0, 0.0)
                    .normalize()
                    .unwrap_or(Vec3::new(1.0, 0.0, 0.0));
                let inset = row.value.min((max.x - min.x).min(max.y - min.y) * 0.45)
                    * (2.0_f32.sqrt() - 1.0);
                let origin = corner - dir * inset;
                out.push(dim_handle(
                    "gizmo:radius".to_owned(),
                    "Fillet R".to_owned(),
                    origin,
                    dir,
                    1.0,
                    GizmoColor::Modify,
                    row,
                ));
            }
        }
        cadio_model::commands::SHELL => {
            if let Some(row) = find_row(rows, "wall") {
                out.push(dim_handle(
                    "gizmo:wall".to_owned(),
                    "Wall".to_owned(),
                    Vec3::new(max.x, center.y, max.z),
                    Vec3::new(-1.0, 0.0, 0.0),
                    1.0,
                    GizmoColor::Modify,
                    row,
                ));
            }
        }
        cadio_model::commands::CREATE_PROFILE => {
            if let Some(row) = find_row(rows, "above").or_else(|| find_row(rows, "below")) {
                out.push(dim_handle(
                    format!("gizmo:{}", row.key),
                    row.label.clone(),
                    bounds_face_anchor(min, max, world_n),
                    world_n,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
        }
        "doc.cut_hole" => {
            if let Some(row) = find_row(rows, "radius") {
                let hx = params.get("hole_x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let hy = params.get("hole_y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let above = params
                    .get("above")
                    .and_then(Value::as_f64)
                    .unwrap_or(f64::from(max.z)) as f32;
                let radial = Vec3::new(0.54, 0.84, 0.)
                    .normalize()
                    .unwrap_or(Vec3::new(1., 0., 0.));
                let rim = place_point(placement, Vec3::new(hx, hy, above) + radial * row.value);
                out.push(dim_handle(
                    "gizmo:radius".to_owned(),
                    "Hole R".to_owned(),
                    rim,
                    place_dir(placement, radial),
                    1.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "above") {
                let axis = place_dir(placement, Vec3::new(0.0, 0.0, 1.0));
                out.push(dim_handle(
                    "gizmo:above".to_owned(),
                    "Above".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
        }
        "doc.union_rod" => {
            if let Some(row) = find_row(rows, "reach") {
                let hx = params.get("hole_x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let hy = params.get("hole_y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let axis = place_dir(placement, Vec3::new(0.0, 0.0, 1.0));
                let pt = place_point(placement, Vec3::new(hx, hy, 0.0));
                let anchor = Vec3::new(pt.x, pt.y, max.z);
                out.push(dim_handle(
                    "gizmo:reach".to_owned(),
                    "Reach".to_owned(),
                    anchor,
                    axis,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "radius") {
                let axis = place_dir(placement, Vec3::new(1.0, 0.0, 0.0));
                out.push(dim_handle(
                    "gizmo:radius".to_owned(),
                    "Rod R".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
        }
        "doc.revolve" => {
            if let Some(row) = find_row(rows, "height") {
                let axis = place_dir(placement, Vec3::new(0.0, 0.0, 1.0));
                out.push(dim_handle(
                    "gizmo:height".to_owned(),
                    "Height".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "outer") {
                let axis = place_dir(placement, Vec3::new(1.0, 0.0, 0.0));
                out.push(dim_handle(
                    "gizmo:outer".to_owned(),
                    "Outer R".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
        }
        "doc.place" => push_move_triad(out, rows, min, max, is_session_edit),
        _ => {}
    }

    if out.is_empty() {
        push_move_triad(out, rows, min, max, is_session_edit);
    }
    out.truncate(3);
}

fn fallback_bounds_from_params(command: &str, params: &Value) -> (Vec3, Vec3) {
    let num =
        |k: &str, def: f32| params.get(k).and_then(Value::as_f64).unwrap_or(def as f64) as f32;
    match command {
        cadio_model::commands::CREATE_BODY => {
            let hw = num("width", 20.0) * 0.5;
            let hh = num("height", 30.0) * 0.5;
            let below = num("below", 5.0);
            let above = num("above", 5.0);
            let plane = params.get("plane").and_then(Value::as_str);
            let (u, v, n) = plane_axes(plane);
            let corners = [
                u * -hw + v * -hh + n * -below,
                u * hw + v * -hh + n * -below,
                u * hw + v * hh + n * -below,
                u * -hw + v * hh + n * -below,
                u * -hw + v * -hh + n * above,
                u * hw + v * -hh + n * above,
                u * hw + v * hh + n * above,
                u * -hw + v * hh + n * above,
            ];
            let mut min = corners[0];
            let mut max = corners[0];
            for c in &corners[1..] {
                min.x = min.x.min(c.x);
                min.y = min.y.min(c.y);
                min.z = min.z.min(c.z);
                max.x = max.x.max(c.x);
                max.y = max.y.max(c.y);
                max.z = max.z.max(c.z);
            }
            (min, max)
        }
        "doc.create_cylinder" => {
            let r = num("radius", 1.0);
            let hh = num("height", 3.0) * 0.5;
            (Vec3::new(-r, -r, -hh), Vec3::new(r, r, hh))
        }
        "doc.create_slot" => {
            let hl = num("length", 40.0) * 0.5;
            let hw = num("width", 8.0) * 0.5;
            let hh = num("height", 20.0) * 0.5;
            (Vec3::new(-hl, -hw, -hh), Vec3::new(hl, hw, hh))
        }
        _ => (Vec3::new(-10.0, -10.0, -5.0), Vec3::new(10.0, 10.0, 5.0)),
    }
}

pub(crate) fn handles(
    session: &Session,
    registry: &Registry,
    scene: &[SceneEntity],
    mode: GizmoMode,
    task: Option<(&str, &Value)>,
    selected_feature: Option<&Feature>,
    explicit_faces: &[cadio_viewer::Pick],
) -> Vec<GizmoHandle> {
    if mode == GizmoMode::Off {
        return Vec::new();
    }
    // Priority 1: Active pending build.
    if let Some(pending) = session.pending() {
        let rows = params::pending_rows(registry, Some(pending));
        let (min, max) = scene
            .iter()
            .find(|e| e.visible && e.id.to_string() == PENDING_ID)
            .and_then(entity_world_bounds)
            .unwrap_or_else(|| fallback_bounds_from_params(&pending.command, &pending.params));
        let mut out = Vec::new();
        push_dimension_handles(
            &mut out,
            &pending.command,
            &pending.params,
            &rows,
            (min, max),
            Placement::default(),
            false,
        );
        return out;
    }

    // Priority 2: Active open task card.
    if let Some((command, values)) = task {
        let fields = params::task_fields(registry, command, values);
        let rows: Vec<ParamRow> = fields
            .into_iter()
            .filter_map(|f| match f.kind {
                params::TaskFieldKind::Number { row, .. } => Some(row),
                _ => None,
            })
            .collect();
        if rows.is_empty() {
            return Vec::new();
        }
        let target_id = ["id", "a", "target", "first"]
            .iter()
            .find_map(|key| values.get(*key).and_then(Value::as_str));
        let bounds = scene
            .iter()
            .find(|e| e.visible && e.id.to_string().starts_with("task_preview:"))
            .and_then(entity_world_bounds)
            .or_else(|| {
                target_id.and_then(|id| {
                    scene
                        .iter()
                        .find(|e| e.visible && e.id.to_string() == id)
                        .and_then(entity_world_bounds)
                })
            })
            .unwrap_or_else(|| fallback_bounds_from_params(command, values));
        let placement = target_id
            .and_then(|id| session.features().iter().find(|f| f.id == id))
            .map(|f| f.placement)
            .unwrap_or_default();
        let mut out = Vec::new();
        push_dimension_handles(&mut out, command, values, &rows, bounds, placement, false);
        return out;
    }

    // Priority 3: Selected committed feature.
    let Some(feature) = selected_feature else {
        return Vec::new();
    };
    let Some(entity) = scene
        .iter()
        .find(|e| e.visible && e.id.to_string() == feature.id)
    else {
        return Vec::new();
    };
    let Some((min, max)) = entity_world_bounds(entity) else {
        return Vec::new();
    };
    let selected_edges = session.selected_vertical_edges(&feature.id);
    let rows = params::feature_rows_selected(registry, feature, selected_edges);
    let mut out = Vec::new();
    if mode == GizmoMode::Rotate {
        push_rotate_rings(&mut out, &rows, min, max, true);
        return out;
    }
    if mode == GizmoMode::Move || feature.occurrence().is_some() {
        push_move_triad(&mut out, &rows, min, max, true);
        return out;
    }
    if let Some(recipe) = feature.recipe.as_ref() {
        push_dimension_handles(
            &mut out,
            &recipe.command,
            &recipe.params,
            &rows,
            (min, max),
            feature.placement,
            true,
        );
    } else {
        push_move_triad(&mut out, &rows, min, max, true);
    }
    push_context_direct_handles(
        session,
        explicit_faces,
        &mut out,
        feature,
        entity,
        (min, max),
    );
    out
}

fn push_context_direct_handles(
    session: &Session,
    explicit_faces: &[cadio_viewer::Pick],
    out: &mut Vec<GizmoHandle>,
    feature: &Feature,
    entity: &SceneEntity,
    bounds: (Vec3, Vec3),
) {
    let Some(body) = feature.body.as_ref() else {
        return;
    };
    let (min, max) = bounds;

    let selected_body_edges = session.selected_body_edges(&feature.id);
    if !selected_body_edges.is_empty() {
        let v_edges = session.selected_vertical_edges(&feature.id);
        let mut base = json!({ "id": feature.id });
        if let Some(vertical) = v_edges {
            base["edges"] = json!(vertical);
        } else {
            let edge_ids: Vec<u64> = selected_body_edges
                .iter()
                .filter_map(|&idx| body.edges.get(idx).map(|e| e.id.value()))
                .collect();
            if !edge_ids.is_empty() {
                base["edge_ids"] = json!(edge_ids);
            }
        }
        if base.get("edges").is_some() || base.get("edge_ids").is_some() {
            let center = Vec3::new(
                (min.x + max.x) * 0.5,
                (min.y + max.y) * 0.5,
                (min.z + max.z) * 0.5,
            );
            let (origin, axis) = selected_body_edges
                .first()
                .and_then(|&idx| entity.edges.get(idx))
                .map(|curve| {
                    let pts = curve.sampled_between();
                    let mid = if pts.len() >= 2 {
                        let a = pts[0];
                        let b = pts[pts.len() - 1];
                        if pts.len() == 2 {
                            Vec3::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5, (a.z + b.z) * 0.5)
                        } else {
                            pts[pts.len() / 2]
                        }
                    } else {
                        Vec3::new(max.x, min.y, center.z)
                    };
                    let tangent = if pts.len() >= 2 {
                        (pts[pts.len() - 1] - pts[0]).normalize()
                    } else {
                        None
                    };
                    let out_vec = mid - center;
                    let radial = match tangent {
                        Some(t_dir) => (out_vec - t_dir * out_vec.dot(t_dir))
                            .normalize()
                            .or_else(|| out_vec.normalize()),
                        None => out_vec.normalize(),
                    }
                    .unwrap_or_else(|| {
                        Vec3::new(1.0, -1.0, 0.0)
                            .normalize()
                            .unwrap_or(Vec3::new(1.0, 0.0, 0.0))
                    });
                    (mid, radial)
                })
                .unwrap_or_else(|| {
                    (
                        Vec3::new(max.x, min.y, center.z),
                        Vec3::new(1.0, -1.0, 0.0)
                            .normalize()
                            .unwrap_or(Vec3::new(1.0, 0.0, 0.0)),
                    )
                });
            let current_radius = feature
                .fillet
                .as_ref()
                .map(|f| f.radius as f32)
                .unwrap_or(0.0);
            // Edge sub-selection switches viewport intent exclusively to the selected edge(s)
            // rather than mixing body-level dimension/move arrows with edge radius handles.
            out.clear();
            out.push(GizmoHandle {
                name: "gizmo:edge_radius".to_owned(),
                label: "Fillet R".to_owned(),
                origin,
                axis,
                scale: 1.0,
                color: GizmoColor::Modify,
                row: ParamRow {
                    command: cadio_model::commands::FILLET,
                    key: "fillet_radius".to_owned(),
                    label: "Fillet R".to_owned(),
                    min: 0.05,
                    max: 50.0,
                    value: current_radius,
                    base,
                    value_key: "radius".to_owned(),
                    group: None,
                    choices: None,
                    word: None,
                },
                is_session_edit: false,
                is_context_preview: true,
                triad: false,
                is_rotate: false,
            });
            return;
        }
    }

    // Entity picks use face zero as a placeholder. Use only live, explicit face
    // picks for both the operation targets and the origin of its handle.
    let mut selected_faces = session.selected_body_faces(&feature.id);
    selected_faces.retain(|index| {
        explicit_faces
            .iter()
            .any(|p| p.entity == entity.id && p.index == *index)
    });
    if let Some(&first) = selected_faces.first()
        && let Some(frame) = session.selected_planar_face(Some((&feature.id, first)))
    {
        let all_faces: Vec<&cadio_model::Face> = body
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .collect();
        let face_ids: Vec<u64> = selected_faces
            .iter()
            .filter_map(|&idx| all_faces.get(idx).map(|f| f.id.value()))
            .collect();
        if !face_ids.is_empty() {
            let centroid = Vec3::new(
                frame.centroid.x as f32,
                frame.centroid.y as f32,
                frame.centroid.z as f32,
            );
            let normal = Vec3::new(
                frame.normal.x as f32,
                frame.normal.y as f32,
                frame.normal.z as f32,
            )
            .normalize()
            .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
            // Option A: suppress redundant direct `gizmo:face_offset` whenever a parametric
            // dimension arrow already owns the selected face's plane and outward direction.
            let driven_by_parametric = out.iter().any(|h| {
                !h.is_rotate
                    && !h.triad
                    && h.axis.dot(normal) > 0.85
                    && (h.origin - centroid).dot(normal).abs() < 1.5
            });
            if driven_by_parametric {
                return;
            }
            out.push(GizmoHandle {
                name: "gizmo:face_offset".to_owned(),
                label: "Offset".to_owned(),
                origin: centroid,
                axis: normal,
                scale: 1.0,
                color: GizmoColor::Modify,
                row: ParamRow {
                    command: cadio_model::commands::OFFSET_FACES,
                    key: "distance".to_owned(),
                    label: "Offset".to_owned(),
                    min: -500.0,
                    max: 500.0,
                    value: 0.0,
                    base: json!({
                        "id": feature.id,
                        "faces": face_ids,
                    }),
                    value_key: "distance".to_owned(),
                    group: None,
                    choices: None,
                    word: None,
                },
                is_session_edit: false,
                is_context_preview: true,
                triad: false,
                is_rotate: false,
            });
        }
    }
}
