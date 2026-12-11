//! Wave 23 M4 modeling operations: construction datums, general edge blends,
//! variable-radius fillets, face drafting, 3D curve sweeps, and multi-section lofts.

use std::collections::BTreeMap;

use cadio_model::commands::{
    BlendContinuityMode, CHAMFER, CONCATENATE_SURFACES, ChamferParams, ConcatenateSurfacesParams,
    DATUM_AXIS, DATUM_PLANE, DRAFT, DatumAxisParams, DatumPlaneParams, DirectionRef, DraftParams,
    EXTRUDE_TO_LIMIT, ExtrudeToLimitParams, FILL_N_SIDED, FILLET, FILLET_TRITANGENT,
    FILLET_VARIABLE, FillNSidedParams, FilletParams, FilletRadiusLaw, FilletTritangentParams,
    FilletVariableParams, LOFT, LimitKind, LoftParams, OverflowMode, PlaneRef, SWEEP, SweepParams,
    SweepPath, SweepSourceRecipe, validate_record,
};
use cadio_model::{Body, EntityId, Plane, Point3, Profile, Tolerance, Vector3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Feature, Fillet, Placement, Recipe, Session};

/// Resolved non-solid construction datum geometry stored on a [`Feature`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DatumGeometry {
    Plane {
        origin: [f64; 3],
        normal: [f64; 3],
        x_axis: [f64; 3],
    },
    Axis {
        origin: [f64; 3],
        direction: [f64; 3],
    },
}

/// Summary returned by read-only `observe.tangent_chain`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TangentChainObservation {
    pub edges: Vec<usize>,
    pub edge_ids: Vec<u64>,
}

/// A blend refusal that names the edges or faces it was asked to blend, so an operator can see
/// which entity the kernel would not touch rather than only that something was refused.
fn blend_refusal_string(why: String, entities: &[EntityId]) -> String {
    if entities.is_empty() {
        return why;
    }
    let named = entities
        .iter()
        .map(|entity| entity.value().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    format!("{why} (entities {named})")
}

fn blend_refusal(error: cadio_kernel::KernelError, entities: &[EntityId]) -> String {
    blend_refusal_string(error.to_string(), entities)
}

fn rebind_method_from_str(method: &str) -> super::brep_scope::RebindMethod {
    match method {
        "direct_identity" => super::brep_scope::RebindMethod::DirectIdentity,
        "lineage" => super::brep_scope::RebindMethod::Lineage,
        "signature_fallback" => super::brep_scope::RebindMethod::SignatureFallback,
        _ => super::brep_scope::RebindMethod::Unresolved,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_edge_list(
    body: &Body,
    edges: Option<&[usize]>,
    edge_ids: Option<&[u64]>,
    seed_edge: Option<usize>,
    tangent_chain: bool,
    angle_tolerance: Option<f64>,
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<Vec<EntityId>, String> {
    if let Some(tol) = angle_tolerance
        && (!tol.is_finite() || tol < 0.0)
    {
        return Err(format!(
            "`angle_tolerance` is {tol}; angle tolerance must be finite and non-negative"
        ));
    }
    let mut seeds = Vec::new();
    if let Some(ids) = edge_ids {
        for &raw in ids {
            let eid = EntityId::new(raw);
            if body.edge(eid).is_some() {
                if !seeds.contains(&eid) {
                    seeds.push(eid);
                }
            } else {
                let (resolved, method) = brep_scope.resolve_typed_entity(
                    feature_id,
                    eid,
                    super::brep_scope::EntityCategory::Edge,
                    body,
                );
                if resolved.is_empty() {
                    return Err(format!("edge id {raw} does not exist on target body"));
                }
                rebinds.push(super::brep_scope::RebindRecord {
                    consumer_feature: consumer_feature.to_owned(),
                    target_feature: feature_id.to_owned(),
                    origin_id: raw,
                    resolved_ids: resolved.iter().map(|id| id.value()).collect(),
                    method: rebind_method_from_str(method),
                    category: super::brep_scope::EntityCategory::Edge,
                });
                for id in resolved {
                    if !seeds.contains(&id) {
                        seeds.push(id);
                    }
                }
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
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<EntityId, String> {
    if let Some(raw) = edge_id {
        let eid = EntityId::new(raw);
        if body.edge(eid).is_some() {
            return Ok(eid);
        }
        let (resolved, method) = brep_scope.resolve_typed_entity(
            feature_id,
            eid,
            super::brep_scope::EntityCategory::Edge,
            body,
        );
        let Some(&first) = resolved.first() else {
            return Err(format!("edge id {raw} does not exist on target body"));
        };
        rebinds.push(super::brep_scope::RebindRecord {
            consumer_feature: consumer_feature.to_owned(),
            target_feature: feature_id.to_owned(),
            origin_id: raw,
            resolved_ids: resolved.iter().map(|id| id.value()).collect(),
            method: rebind_method_from_str(method),
            category: super::brep_scope::EntityCategory::Edge,
        });
        return Ok(first);
    }
    if let Some(idx) = edge {
        return body
            .edges
            .get(idx)
            .map(|e| e.id)
            .ok_or_else(|| format!("edge index {idx} out of range ({} edges)", body.edges.len()));
    }
    Err("edge selector names neither `edge` index nor `edge_id`".to_owned())
}

pub(super) fn resolve_face_list(
    body: &Body,
    faces: &[usize],
    face_ids: Option<&[u64]>,
    brep_scope: &super::brep_scope::BRepScope,
    feature_id: &str,
    consumer_feature: &str,
    rebinds: &mut Vec<super::brep_scope::RebindRecord>,
) -> Result<Vec<EntityId>, String> {
    let all_faces: Vec<&cadio_model::Face> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .collect();
    let mut resolved = Vec::new();
    if let Some(ids) = face_ids {
        for &raw in ids {
            let fid = EntityId::new(raw);
            if all_faces.iter().any(|face| face.id == fid) {
                if !resolved.contains(&fid) {
                    resolved.push(fid);
                }
            } else {
                let (rebound, method) = brep_scope.resolve_typed_entity(
                    feature_id,
                    fid,
                    super::brep_scope::EntityCategory::Face,
                    body,
                );
                if rebound.is_empty() {
                    return Err(format!("face id {raw} does not exist on target body"));
                }
                rebinds.push(super::brep_scope::RebindRecord {
                    consumer_feature: consumer_feature.to_owned(),
                    target_feature: feature_id.to_owned(),
                    origin_id: raw,
                    resolved_ids: rebound.iter().map(|id| id.value()).collect(),
                    method: rebind_method_from_str(method),
                    category: super::brep_scope::EntityCategory::Face,
                });
                for id in rebound {
                    if !resolved.contains(&id) {
                        resolved.push(id);
                    }
                }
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

pub(super) fn resolve_plane_in_maps(
    datum_planes: &BTreeMap<String, Plane>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    word: Option<&str>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Plane, String> {
    let Some(name) = word else {
        return Ok(Plane::xy());
    };
    if let Some(plane) = datum_planes.get(name) {
        return Ok(*plane);
    }
    if let Some(is_plane) = unavailable_datums.get(name) {
        if *is_plane {
            return Err(format!("datum plane `{name}` is suppressed or rolled back"));
        }
        return Err(format!("`{name}` is a datum axis, not a plane"));
    }
    if datum_axes.contains_key(name) {
        return Err(format!("`{name}` is a datum axis, not a plane"));
    }
    cadio_model::commands::plane(Some(name))
}

pub(super) fn resolve_plane_ref_in_maps(
    datum_planes: &BTreeMap<String, Plane>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
    plane_ref: &PlaneRef,
    scale: f64,
) -> Result<Plane, String> {
    match plane_ref {
        PlaneRef::Named(name) => resolve_plane_in_maps(
            datum_planes,
            datum_axes,
            Some(name.as_str()),
            unavailable_datums,
        ),
        PlaneRef::Explicit(explicit) => {
            let origin = Point3::new(
                explicit.origin[0] * scale,
                explicit.origin[1] * scale,
                explicit.origin[2] * scale,
            );
            let normal = Vector3::new(explicit.normal[0], explicit.normal[1], explicit.normal[2])
                .normalized()
                .ok_or_else(|| "plane normal must be finite and non-zero".to_owned())?;
            let x_axis = explicit
                .x_axis
                .map(|[x, y, z]| Vector3::new(x, y, z))
                .unwrap_or_else(|| {
                    let helper = if normal.x.abs() < 0.9 {
                        Vector3::new(1.0, 0.0, 0.0)
                    } else {
                        Vector3::new(0.0, 1.0, 0.0)
                    };
                    normal.cross(helper)
                });
            Ok(Plane::new(origin, normal, x_axis))
        }
    }
}

pub(super) fn resolve_direction_ref_in_maps(
    datum_planes: &BTreeMap<String, Plane>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
    dir_ref: &DirectionRef,
) -> Result<Vector3, String> {
    match dir_ref {
        DirectionRef::Vector(vec) => Vector3::new(vec[0], vec[1], vec[2])
            .normalized()
            .ok_or_else(|| "direction vector must be finite and non-zero".to_owned()),
        DirectionRef::Named(name) => {
            if let Some((_, dir)) = datum_axes.get(name.as_str()) {
                return Vector3::new(dir[0], dir[1], dir[2])
                    .normalized()
                    .ok_or_else(|| format!("datum axis `{name}` has zero direction"));
            }
            if let Some(plane) = datum_planes.get(name.as_str()) {
                return plane
                    .normal
                    .normalized()
                    .ok_or_else(|| format!("datum plane `{name}` has zero normal"));
            }
            if unavailable_datums.contains_key(name.as_str()) {
                return Err(format!("datum `{name}` is suppressed or rolled back"));
            }
            match name.as_str() {
                "x" | "X" => Ok(Vector3::new(1.0, 0.0, 0.0)),
                "y" | "Y" => Ok(Vector3::new(0.0, 1.0, 0.0)),
                "z" | "Z" => Ok(Vector3::new(0.0, 0.0, 1.0)),
                other => Err(format!(
                    "`{other}` is not a direction or datum axis; write x, y, z, or a datum name"
                )),
            }
        }
    }
}

pub(super) fn scale_curve_def(
    curve: &cadio_model::CurveDef,
    scale: f64,
) -> Result<cadio_model::CurveDef, String> {
    if (scale - 1.0).abs() <= f64::EPSILON {
        return Ok(curve.clone());
    }
    let scale_pt = |p: Point3| Point3::new(p.x * scale, p.y * scale, p.z * scale);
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

pub(super) fn build_profile_from_outline(
    points: &[[f64; 2]],
    arcs: &[cadio_model::commands::ProfileArc],
    holes: &[Vec<[f64; 2]>],
) -> Result<Profile, String> {
    let corners: Vec<cadio_model::Point2> = points
        .iter()
        .map(|[x, y]| cadio_model::Point2::new(*x, *y))
        .collect();
    let arc_points: Vec<(usize, cadio_model::Point2)> = arcs
        .iter()
        .map(|arc| {
            (
                arc.after,
                cadio_model::Point2::new(arc.through[0], arc.through[1]),
            )
        })
        .collect();
    let mut profile = Profile::from_segments(Session::segments_of(&corners, &arc_points)?);
    profile
        .check()
        .map_err(|problem| problem.words().to_owned())?;
    if !holes.is_empty() {
        let hole_loops: Vec<Vec<cadio_model::Segment>> = holes
            .iter()
            .filter(|hole| hole.len() >= 3)
            .map(|hole| {
                (0..hole.len())
                    .map(|idx| {
                        let a = hole[idx];
                        let b = hole[(idx + 1) % hole.len()];
                        cadio_model::Segment::Line {
                            from: cadio_model::Point2::new(a[0], a[1]),
                            to: cadio_model::Point2::new(b[0], b[1]),
                        }
                    })
                    .collect()
            })
            .collect();
        if !hole_loops.is_empty() {
            profile = profile.with_holes(hole_loops);
            profile
                .check()
                .map_err(|problem| problem.words().to_owned())?;
        }
    }
    Ok(profile)
}

fn build_loft_spine(origins: &[Point3]) -> Result<cadio_model::CurveDef, String> {
    if origins.len() < 2 {
        return Err("guide-curve loft requires at least two sections".to_owned());
    }
    let first = origins[0];
    let last = origins[origins.len() - 1];
    let chord = Vector3::from(last) - Vector3::from(first);
    let dir = chord
        .normalized()
        .ok_or_else(|| "guide-curve loft section origins must be distinct".to_owned())?;
    let collinear = origins[1..origins.len() - 1].iter().all(|pt| {
        let delta = Vector3::from(*pt) - Vector3::from(first);
        let perp = delta - dir * delta.dot(dir);
        perp.length() <= 1e-5
    });
    if !collinear {
        return Err(
            "guide-curve loft with non-collinear intermediate sections is unsupported; use two sections or `doc.sweep`"
                .to_owned(),
        );
    }
    Ok(cadio_model::CurveDef::line(first, last))
}

fn execute_loft(
    params: &LoftParams,
    sections: &[cadio_kernel::loft::LoftSection],
    datum_planes: &BTreeMap<String, Plane>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Body, String> {
    if !params.guides.is_empty() {
        let mut guide_curves = Vec::with_capacity(params.guides.len());
        for guide in &params.guides {
            guide_curves.push(guide.to_curve_def()?);
        }
        let origins: Vec<Point3> = sections.iter().map(|s| s.plane.origin).collect();
        let spine = build_loft_spine(&origins)?;
        return cadio_kernel::sweep::sweep_with_guides(
            &sections[0].profile,
            &spine,
            &guide_curves,
            Tolerance::default(),
        )
        .map_err(|error| error.to_string());
    }
    let start_tangent = params
        .start_tangent
        .as_ref()
        .map(|d| resolve_direction_ref_in_maps(datum_planes, datum_axes, unavailable_datums, d))
        .transpose()?;
    let end_tangent = params
        .end_tangent
        .as_ref()
        .map(|d| resolve_direction_ref_in_maps(datum_planes, datum_axes, unavailable_datums, d))
        .transpose()?;
    let options = cadio_kernel::loft::LoftOptions {
        start_tangent,
        end_tangent,
        start_magnitude: params.start_magnitude,
        end_magnitude: params.end_magnitude,
    };
    cadio_kernel::loft::loft_sections_with_options(sections, options, Tolerance::default())
        .map_err(|error| error.to_string())
}

fn execute_extrude_to_limit(
    profile: &Profile,
    plane: Plane,
    params: &ExtrudeToLimitParams,
    target: Option<&Body>,
    scale: f64,
) -> Result<Body, String> {
    let kernel_kind = match params.limit {
        LimitKind::Offset => cadio_kernel::LimitKind::OffsetFromProfile,
        LimitKind::Next => cadio_kernel::LimitKind::NextAlongAxis,
        LimitKind::ThroughAll => cadio_kernel::LimitKind::ThroughNextAlongAxis,
        LimitKind::Last => cadio_kernel::LimitKind::LastAlongAxis,
        LimitKind::UntilGeometry => cadio_kernel::LimitKind::UntilGeometry,
    };
    let thickness = params.thickness * scale;
    let primary = cadio_kernel::Limit {
        kind: kernel_kind,
        offset: params.offset * scale,
        reversed: false,
        thickness,
    };
    let secondary = cadio_kernel::Limit {
        kind: cadio_kernel::LimitKind::OffsetFromProfile,
        offset: params.below * scale,
        reversed: false,
        thickness,
    };
    let (limit_a, limit_b) = if params.reversed {
        (primary, secondary)
    } else {
        (secondary, primary)
    };
    cadio_kernel::extrude::extrude_to_limit(
        profile,
        plane,
        limit_a,
        limit_b,
        target,
        Tolerance::default(),
    )
    .map_err(|error| error.to_string())
}

pub(super) fn build_extrude_to_limit_standalone(
    params: &ExtrudeToLimitParams,
    datum_planes: &BTreeMap<String, Plane>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Body, String> {
    if params.limit != LimitKind::Offset {
        return Err("standalone extrude_to_limit rebuild supports `offset` limit only".to_owned());
    }
    let Some(points) = &params.points else {
        return Err("standalone extrude_to_limit rebuild requires inline `points`".to_owned());
    };
    let profile = build_profile_from_outline(points, &params.arcs, &params.holes)?;
    let scale = Session::resolve_unit_scale(params.unit.as_deref(), cadio_model::Unit::Millimetre)?;
    let base = match &params.plane {
        Some(plane_ref) => resolve_plane_ref_in_maps(
            datum_planes,
            datum_axes,
            unavailable_datums,
            plane_ref,
            scale,
        )?,
        None => Plane::xy(),
    };
    let plane = Plane {
        origin: base.origin + base.normal * (params.at * scale),
        ..base
    };
    execute_extrude_to_limit(&profile, plane, params, None, scale)
}

pub(super) fn build_loft_standalone(
    params: &LoftParams,
    datum_planes: &BTreeMap<String, Plane>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Body, String> {
    let mut sections = Vec::with_capacity(params.sections.len());
    for spec in &params.sections {
        let Some(points) = &spec.points else {
            return Err("standalone loft rebuild requires inline section points".to_owned());
        };
        let profile = build_profile_from_outline(points, &spec.arcs, &spec.holes)?;
        let scale =
            Session::resolve_unit_scale(spec.unit.as_deref(), cadio_model::Unit::Millimetre)?;
        let base = match &spec.plane {
            Some(plane_ref) => resolve_plane_ref_in_maps(
                datum_planes,
                datum_axes,
                unavailable_datums,
                plane_ref,
                scale,
            )?,
            None => Plane::xy(),
        };
        let plane = Plane {
            origin: base.origin + base.normal * (spec.at * scale),
            ..base
        };
        sections.push(cadio_kernel::loft::LoftSection::new(profile, plane));
    }
    execute_loft(
        params,
        &sections,
        datum_planes,
        datum_axes,
        unavailable_datums,
    )
}

pub(super) fn build_sweep_standalone(
    params: &SweepParams,
    datum_planes: &BTreeMap<String, Plane>,
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    unavailable_datums: &BTreeMap<String, bool>,
) -> Result<Body, String> {
    let source = params
        .source
        .as_ref()
        .ok_or_else(|| "a sweep needs `source`, and this record does not carry it".to_owned())?;
    let source_recipe = Recipe {
        command: source.command.clone(),
        params: source.params.clone(),
    };
    let profile = Session::profile_from_recipe(&source_recipe)?;
    let source_plane = resolve_plane_in_maps(
        datum_planes,
        datum_axes,
        source.params.get("plane").and_then(Value::as_str),
        unavailable_datums,
    )?;
    let at = source
        .params
        .get("at")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let default_plane = Plane {
        origin: source_plane.origin + source_plane.normal * at,
        ..source_plane
    };
    let scale = Session::resolve_unit_scale(params.unit.as_deref(), cadio_model::Unit::Millimetre)?;
    let plane = match &params.plane {
        Some(plane_ref) => resolve_plane_ref_in_maps(
            datum_planes,
            datum_axes,
            unavailable_datums,
            plane_ref,
            scale,
        )?,
        None => default_plane,
    };
    execute_sweep(&profile, &plane, params, scale)
}

fn execute_sweep(
    profile: &Profile,
    plane: &Plane,
    params: &SweepParams,
    scale: f64,
) -> Result<Body, String> {
    let twist_radians = params
        .twist_radians
        .or_else(|| params.twist_degrees.map(f64::to_radians))
        .unwrap_or(0.0);
    let options = cadio_kernel::loft::SweepOptions {
        twist_radians,
        end_scale: params.end_scale,
    };

    if let Some(spine) = &params.spine {
        let curve = spine
            .to_curve_def()
            .and_then(|c| scale_curve_def(&c, scale))?;
        return cadio_kernel::loft::sweep_along_curve(
            profile,
            &curve,
            options,
            Tolerance::default(),
        )
        .map_err(|error| error.to_string());
    }

    let path = params
        .path
        .as_ref()
        .ok_or_else(|| "a sweep needs a `path` or `spine` curve".to_owned())?;
    match path {
        SweepPath::Curve(curve) => {
            let curve = curve
                .to_curve_def()
                .and_then(|c| scale_curve_def(&c, scale))?;
            cadio_kernel::loft::sweep_along_curve(profile, &curve, options, Tolerance::default())
                .map_err(|error| error.to_string())
        }
        SweepPath::Points(points) => {
            if points.len() == 2 {
                let p0 = Point3::new(
                    points[0][0] * scale,
                    points[0][1] * scale,
                    points[0][2] * scale,
                );
                let p1 = Point3::new(
                    points[1][0] * scale,
                    points[1][1] * scale,
                    points[1][2] * scale,
                );
                let curve = cadio_model::CurveDef::line(p0, p1);
                cadio_kernel::loft::sweep_along_curve(
                    profile,
                    &curve,
                    options,
                    Tolerance::default(),
                )
                .map_err(|error| error.to_string())
            } else {
                if twist_radians != 0.0 || (params.end_scale - 1.0).abs() > 1e-12 {
                    return Err(
                        "twist and end_scale require a 2-point line or analytic/NURBS spine curve"
                            .to_owned(),
                    );
                }
                let pts: Vec<Point3> = points
                    .iter()
                    .map(|[x, y, z]| Point3::new(x * scale, y * scale, z * scale))
                    .collect();
                cadio_kernel::sweep::sweep_along(profile, &pts, plane.normal, Tolerance::default())
                    .map_err(|error| error.to_string())
            }
        }
        SweepPath::Text(text) => {
            if twist_radians != 0.0 || (params.end_scale - 1.0).abs() > 1e-12 {
                return Err("twist and end_scale require a 3D spine curve".to_owned());
            }
            let pts: Vec<Point3> = Session::sweep_path(text)?
                .into_iter()
                .map(|point| plane.point_at(point.x * scale, point.y * scale, 0.0))
                .collect();
            cadio_kernel::sweep::sweep_along(profile, &pts, plane.normal, Tolerance::default())
                .map_err(|error| error.to_string())
        }
    }
}

impl Session {
    /// Collect active (computed, non-suppressed) construction datum planes keyed by ID and name.
    pub(super) fn datum_planes_map(&self) -> BTreeMap<String, Plane> {
        let mut map = BTreeMap::new();
        for feature in self.computed_features() {
            if feature.suppressed {
                continue;
            }
            if let Some(DatumGeometry::Plane {
                origin,
                normal,
                x_axis,
            }) = feature.datum
            {
                let plane = Plane::new(
                    Point3::new(origin[0], origin[1], origin[2]),
                    Vector3::new(normal[0], normal[1], normal[2]),
                    Vector3::new(x_axis[0], x_axis[1], x_axis[2]),
                );
                map.insert(feature.id.clone(), plane);
                map.insert(feature.name.clone(), plane);
            }
        }
        map
    }

    /// Collect active (computed, non-suppressed) construction datum axes keyed by ID and name.
    pub(super) fn datum_axes_map(&self) -> BTreeMap<String, ([f64; 3], [f64; 3])> {
        let mut map = BTreeMap::new();
        for feature in self.computed_features() {
            if feature.suppressed {
                continue;
            }
            if let Some(DatumGeometry::Axis { origin, direction }) = feature.datum {
                map.insert(feature.id.clone(), (origin, direction));
                map.insert(feature.name.clone(), (origin, direction));
            }
        }
        map
    }

    /// Track datum names that exist in the document but are currently suppressed or rolled back.
    pub(super) fn unavailable_datums_map(&self) -> BTreeMap<String, bool> {
        let computed = self.rollback();
        let mut map = BTreeMap::new();
        for (idx, feature) in self.document.features.iter().enumerate() {
            if !feature.suppressed && idx < computed {
                continue;
            }
            if let Some(datum) = &feature.datum {
                let is_plane = matches!(datum, DatumGeometry::Plane { .. });
                map.insert(feature.id.clone(), is_plane);
                map.insert(feature.name.clone(), is_plane);
            }
        }
        map
    }

    /// Sorted unique active datum plane names for UI selectors.
    pub fn active_datum_plane_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for feature in self.computed_features() {
            if !feature.suppressed
                && matches!(feature.datum, Some(DatumGeometry::Plane { .. }))
                && !names.contains(&feature.name)
            {
                names.push(feature.name.clone());
            }
        }
        names
    }

    /// Sorted unique active datum axis/plane direction names for UI selectors.
    pub fn active_datum_direction_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for feature in self.computed_features() {
            if !feature.suppressed && feature.datum.is_some() && !names.contains(&feature.name) {
                names.push(feature.name.clone());
            }
        }
        names
    }

    /// Shared datum-aware plane word lookup (`xy`, `xz`, `yz`, or active datum plane ID/name).
    pub fn resolve_plane_word(&self, word: Option<&str>) -> Result<Plane, String> {
        let planes = self.datum_planes_map();
        let axes = self.datum_axes_map();
        let unavailable = self.unavailable_datums_map();
        resolve_plane_in_maps(&planes, &axes, word, &unavailable)
    }

    /// Shared datum-aware [`PlaneRef`] resolver.
    pub fn resolve_plane_ref(
        &self,
        plane_ref: &PlaneRef,
        unit: Option<&str>,
    ) -> Result<Plane, String> {
        let planes = self.datum_planes_map();
        let axes = self.datum_axes_map();
        let unavailable = self.unavailable_datums_map();
        let scale = Self::resolve_unit_scale(unit, self.unit())?;
        resolve_plane_ref_in_maps(&planes, &axes, &unavailable, plane_ref, scale)
    }

    /// Shared datum-aware [`DirectionRef`] resolver (`x`, `y`, `z`, datum axis, datum plane normal, or vector).
    pub fn resolve_direction_ref(&self, dir_ref: &DirectionRef) -> Result<Vector3, String> {
        let planes = self.datum_planes_map();
        let axes = self.datum_axes_map();
        let unavailable = self.unavailable_datums_map();
        resolve_direction_ref_in_maps(&planes, &axes, &unavailable, dir_ref)
    }

    /// Resolve a [`cadio_model::commands::MirrorParams`] plane using active construction datums.
    pub fn resolve_mirror_plane_with_datums(
        &self,
        params: &cadio_model::commands::MirrorParams,
    ) -> Result<Plane, String> {
        let mut validation_val = serde_json::to_value(params).map_err(|error| error.to_string())?;
        let datum_planes = self.datum_planes_map();
        if let Some(plane_name) = params.plane.as_deref()
            && datum_planes.contains_key(plane_name)
            && let Some(obj) = validation_val.as_object_mut()
        {
            obj.remove("plane");
        }
        validate_record(cadio_model::commands::MIRROR, &validation_val)?;
        let base = self.resolve_plane_word(params.plane.as_deref())?;
        let scale = Self::resolve_unit_scale(params.unit.as_deref(), self.unit())?;
        let origin = params
            .origin
            .map(|[x, y, z]| Point3::new(x * scale, y * scale, z * scale))
            .unwrap_or(base.origin);
        let normal = params
            .normal
            .map(|[x, y, z]| Vector3::new(x, y, z))
            .unwrap_or(base.normal);
        if !origin.x.is_finite() || !origin.y.is_finite() || !origin.z.is_finite() {
            return Err("mirror plane origin must have finite coordinates".to_owned());
        }
        let unit_normal = normal
            .normalized()
            .ok_or_else(|| "mirror plane normal must be finite and non-zero".to_owned())?;
        Ok(Plane::new(origin, unit_normal, base.x_axis))
    }

    /// Create a named non-solid construction datum plane in one undoable step.
    pub fn create_datum_plane(&mut self, params: DatumPlaneParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(&params).map_err(|e| e.to_string())?;
        validate_record(DATUM_PLANE, &params_value)?;
        let scale = Self::resolve_unit_scale(params.unit.as_deref(), self.unit())?;
        let base = self.resolve_plane_word(params.plane.as_deref())?;
        let normal = params
            .normal
            .map(|[x, y, z]| Vector3::new(x, y, z))
            .unwrap_or(base.normal)
            .normalized()
            .ok_or_else(|| "datum plane normal must be finite and non-zero".to_owned())?;
        let x_axis = params
            .x_axis
            .map(|[x, y, z]| Vector3::new(x, y, z))
            .unwrap_or(base.x_axis);
        let base_origin = params
            .origin
            .map(|[x, y, z]| Point3::new(x * scale, y * scale, z * scale))
            .unwrap_or(base.origin);
        let origin = base_origin + normal * (params.offset * scale);
        let plane = Plane::new(origin, normal, x_axis);
        let datum = DatumGeometry::Plane {
            origin: [plane.origin.x, plane.origin.y, plane.origin.z],
            normal: [plane.normal.x, plane.normal.y, plane.normal.z],
            x_axis: [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z],
        };
        let recipe = Recipe::new(DATUM_PLANE, params_value);
        self.checkpoint();
        let id = self.take_id();
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Datum plane {id}"));
        self.document.features.push(Feature {
            id,
            name,
            geometry: false,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: 0.0,
            body: None,
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: Some(datum),
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| "the datum plane vanished".to_owned())
    }

    /// Create a named non-solid construction datum axis in one undoable step.
    pub fn create_datum_axis(&mut self, params: DatumAxisParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(&params).map_err(|e| e.to_string())?;
        validate_record(DATUM_AXIS, &params_value)?;
        let scale = Self::resolve_unit_scale(params.unit.as_deref(), self.unit())?;
        let axes = self.datum_axes_map();
        let planes = self.datum_planes_map();
        let unavailable = self.unavailable_datums_map();
        let (default_origin, default_dir) = if let Some(axis_name) = params.axis.as_deref() {
            if let Some((orig, dir)) = axes.get(axis_name) {
                (*orig, *dir)
            } else if let Some(plane) = planes.get(axis_name) {
                (
                    [plane.origin.x, plane.origin.y, plane.origin.z],
                    [plane.normal.x, plane.normal.y, plane.normal.z],
                )
            } else if unavailable.contains_key(axis_name) {
                return Err(format!("datum `{axis_name}` is suppressed or rolled back"));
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
        let unit_dir = Vector3::new(raw_dir[0], raw_dir[1], raw_dir[2])
            .normalized()
            .ok_or_else(|| "datum axis direction must be finite and non-zero".to_owned())?;
        let datum = DatumGeometry::Axis {
            origin,
            direction: [unit_dir.x, unit_dir.y, unit_dir.z],
        };
        let recipe = Recipe::new(DATUM_AXIS, params_value);
        self.checkpoint();
        let id = self.take_id();
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Datum axis {id}"));
        self.document.features.push(Feature {
            id,
            name,
            geometry: false,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: 0.0,
            body: None,
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: Some(datum),
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| "the datum axis vanished".to_owned())
    }

    pub(super) fn feature_body_index(&self, id: &str, verb: &str) -> Result<(usize, Body), String> {
        let resolved_id = self.resolve_feature_alias(id);
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == resolved_id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let feature = &self.document.features[index];
        let body = feature.body.as_ref().ok_or_else(|| {
            if feature.datum.is_some() {
                format!("`{id}` is a construction datum and has no solid body to {verb}")
            } else {
                format!("`{id}` has no solid body to {verb}")
            }
        })?;
        Ok((index, (**body).clone()))
    }
}

fn default_face_a_for_edge(body: &Body, edge: EntityId) -> Result<EntityId, String> {
    body.index()
        .faces_of_edge(edge)
        .iter()
        .copied()
        .min_by_key(|f| f.value())
        .ok_or_else(|| format!("edge {} has no adjacent face for `face_a`", edge.value()))
}

impl Session {
    fn apply_blend_result(
        &mut self,
        index: usize,
        body: Body,
        name: Option<&str>,
        journal: Option<&cadio_model::TopologyJournal>,
    ) -> Feature {
        let next_size = Self::body_extent(&body) as f32;
        let feature_id = self.document.features[index].id.clone();
        let before_body = self.document.features[index].body.clone();
        if let Some(before) = before_body.as_ref() {
            self.brep_scope
                .record_transition(&feature_id, before, &body, journal);
        } else {
            self.brep_scope.seed_body(&feature_id, &body);
        }
        let feature = &mut self.document.features[index];
        feature.body = Some(std::sync::Arc::new(body));
        feature.size = next_size;
        feature.fillet = None;
        feature.top_fillet = None;
        feature.four_edge = None;
        if let Some(custom_name) = name.map(str::trim).filter(|s| !s.is_empty()) {
            feature.name = custom_name.to_owned();
        }
        let updated = feature.clone();
        self.refresh_occurrences();
        self.invalidate_caches();
        updated
    }

    /// Bevel selected edges of a feature's solid body in one undoable step.
    pub fn chamfer_feature(&mut self, params: &ChamferParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(CHAMFER, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "chamfer")?;
        let mut rebinds = Vec::new();
        let edge_ids = resolve_edge_list(
            &body,
            params.edges.as_deref(),
            params.edge_ids.as_deref(),
            params.seed_edge,
            params.tangent_chain,
            params.angle_tolerance,
            &self.brep_scope,
            &params.id,
            CHAMFER,
            &mut rebinds,
        )?;
        let result = if let (Some(d_a), Some(d_b)) = (params.distance_a, params.distance_b) {
            let face_a = match params.face_a {
                Some(sel) => super::m5::resolve_face_selector(
                    &body,
                    sel,
                    &self.brep_scope,
                    &params.id,
                    CHAMFER,
                    &mut rebinds,
                )?,
                None => default_face_a_for_edge(&body, edge_ids[0])?,
            };
            cadio_kernel::blend::chamfer_edges_asymmetric(
                &body,
                &edge_ids,
                face_a,
                d_a,
                d_b,
                Tolerance::default(),
            )
        } else if let Some(angle_deg) = params.angle {
            let face_a = match params.face_a {
                Some(sel) => super::m5::resolve_face_selector(
                    &body,
                    sel,
                    &self.brep_scope,
                    &params.id,
                    CHAMFER,
                    &mut rebinds,
                )?,
                None => default_face_a_for_edge(&body, edge_ids[0])?,
            };
            cadio_kernel::blend::chamfer_edges_distance_angle(
                &body,
                &edge_ids,
                face_a,
                params.distance,
                angle_deg.to_radians(),
                Tolerance::default(),
            )
        } else {
            cadio_kernel::blend::chamfer_edges(
                &body,
                &edge_ids,
                params.distance,
                Tolerance::default(),
            )
        }
        .map_err(|error| blend_refusal(error, &edge_ids))?;
        self.checkpoint();
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(self.apply_blend_result(index, result.body, None, Some(&result.journal)))
    }

    /// Upgrade `doc.fillet` to support general edges / `seed_edge` / `tangent_chain` /
    /// `chordal_width` / `overflow_mode` via `cadio_kernel::blend`, while preserving
    /// legacy vertical-edge behavior.
    pub fn fillet_with_params(&mut self, params: &FilletParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILLET, &params_value)?;

        let force_general = params.seed_edge.is_some()
            || params.tangent_chain
            || params.edge_ids.is_some()
            || params.chordal_width.is_some()
            || params.overflow_mode.is_some()
            || params.keep_edges.is_some()
            || params.keep_edge_ids.is_some()
            || params.continuity == Some(BlendContinuityMode::G2);
        if !force_general && (params.edges.is_none() || params.radius == 0.0) {
            return self.fillet_feature(&params.id, params.edges.clone(), params.radius);
        }

        // Changing the radius of a fillet the body already carries is a rebuild of that fillet's
        // own body, not a second blend applied on top of the first: a body remembers the fillet it
        // was built with, and rounding its edges again would round the round body instead.
        let filleted = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == params.id)
            .is_some_and(|feature| feature.fillet.is_some());
        if !force_general && filleted {
            return self.fillet_feature(&params.id, params.edges.clone(), params.radius);
        }

        let (index, body) = self.feature_body_index(&params.id, "fillet")?;
        if !force_general && let Some(indices) = params.edges.as_deref() {
            let vertical = cadio_kernel::fillet::vertical_edges(&body);
            if indices.iter().all(|&idx| idx < vertical.len()) {
                let chosen: Vec<EntityId> = indices
                    .iter()
                    .filter_map(|idx| vertical.get(*idx).copied())
                    .collect();
                match cadio_kernel::fillet::fillet_vertical_edges(&body, &chosen, params.radius) {
                    Ok(filleted) => {
                        let fillet = Some(Fillet {
                            radius: params.radius,
                            edges: params.edges.clone(),
                        });
                        self.checkpoint();
                        let feature = &mut self.document.features[index];
                        feature.fillet = fillet;
                        feature.body = Some(std::sync::Arc::new(filleted));
                        let updated = feature.clone();
                        self.refresh_occurrences();
                        self.invalidate_caches();
                        return Ok(updated);
                    }
                    Err(cadio_kernel::KernelError::Unsupported { reason, .. })
                        if !reason.contains("concave") => {}
                    Err(error) => return Err(error.to_string()),
                }
            }
        }

        let mut rebinds = Vec::new();
        let edges = if params.edges.is_none()
            && params.edge_ids.is_none()
            && params.seed_edge.is_none()
        {
            let vertical = cadio_kernel::fillet::vertical_edges(&body);
            if vertical.is_empty() {
                return Err("the body has no vertical edge to round".to_owned());
            }
            if params.tangent_chain {
                if let Some(tol) = params.angle_tolerance
                    && (!tol.is_finite() || tol < 0.0)
                {
                    return Err(format!(
                        "`angle_tolerance` is {tol}; angle tolerance must be finite and non-negative"
                    ));
                }
                let tol = params.angle_tolerance.unwrap_or(1e-6);
                let mut expanded = Vec::new();
                for seed in vertical {
                    for eid in cadio_kernel::blend::propagate_tangent_chain(&body, seed, tol) {
                        if !expanded.contains(&eid) {
                            expanded.push(eid);
                        }
                    }
                }
                expanded
            } else {
                vertical
            }
        } else {
            resolve_edge_list(
                &body,
                params.edges.as_deref(),
                params.edge_ids.as_deref(),
                params.seed_edge,
                params.tangent_chain,
                params.angle_tolerance,
                &self.brep_scope,
                &params.id,
                FILLET,
                &mut rebinds,
            )?
        };
        let result = if let Some(chordal_width) = params.chordal_width {
            cadio_kernel::blend::fillet_edges_chordal(
                &body,
                &edges,
                chordal_width,
                Tolerance::default(),
            )
        } else if let Some(mode) = params.overflow_mode {
            let keep_edges = resolve_edge_list(
                &body,
                params.keep_edges.as_deref(),
                params.keep_edge_ids.as_deref(),
                None,
                false,
                None,
                &self.brep_scope,
                &params.id,
                FILLET,
                &mut rebinds,
            )?;
            let kernel_mode = match mode {
                OverflowMode::TrimAtKeepEdge => cadio_kernel::blend::OverflowMode::TrimAtKeepEdge,
                OverflowMode::RollOverKeepEdge => {
                    cadio_kernel::blend::OverflowMode::RollOverKeepEdge
                }
            };
            cadio_kernel::blend::fillet_edges_with_overflow(
                &body,
                &edges,
                &keep_edges,
                params.radius,
                kernel_mode,
                Tolerance::default(),
            )
        } else if params.continuity == Some(BlendContinuityMode::G2) {
            cadio_kernel::blend::fillet_edges_g2(&body, &edges, params.radius, Tolerance::default())
        } else {
            cadio_kernel::blend::fillet_edges(&body, &edges, params.radius, Tolerance::default())
        }
        .map_err(|error| blend_refusal(error, &edges))?;
        self.checkpoint();
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(self.apply_blend_result(index, result.body, None, Some(&result.journal)))
    }

    /// Create a constant-radius fillet tangent to `face_a`, `face_b`, and replacing `face_c_remove`.
    pub fn fillet_tritangent_feature(
        &mut self,
        params: &FilletTritangentParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILLET_TRITANGENT, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "fillet_tritangent")?;
        let mut rebinds = Vec::new();
        let face_a = super::m5::resolve_face_selector(
            &body,
            params.face_a,
            &self.brep_scope,
            &params.id,
            FILLET_TRITANGENT,
            &mut rebinds,
        )?;
        let face_b = super::m5::resolve_face_selector(
            &body,
            params.face_b,
            &self.brep_scope,
            &params.id,
            FILLET_TRITANGENT,
            &mut rebinds,
        )?;
        let face_c_remove = super::m5::resolve_face_selector(
            &body,
            params.face_c_remove,
            &self.brep_scope,
            &params.id,
            FILLET_TRITANGENT,
            &mut rebinds,
        )?;
        let mut result = cadio_kernel::blend::fillet_tritangent(
            &body,
            face_a,
            face_b,
            face_c_remove,
            Tolerance::default(),
        )
        .map_err(|error| blend_refusal(error, &[face_a, face_b, face_c_remove]))?;
        cadio_kernel::pcurve::fill_pcurves(&mut result.body);
        self.checkpoint();
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(self.apply_blend_result(index, result.body, None, Some(&result.journal)))
    }

    /// Apply a variable-radius or chordal-width rolling-ball fillet to one or more edges in one undo step.
    pub fn fillet_variable_feature(
        &mut self,
        params: &FilletVariableParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILLET_VARIABLE, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "fillet")?;
        let mut rebinds = Vec::new();
        let mut target_edges = Vec::new();
        if params.edge.is_some() || params.edge_id.is_some() {
            let eid = resolve_single_edge(
                &body,
                params.edge,
                params.edge_id,
                &self.brep_scope,
                &params.id,
                FILLET_VARIABLE,
                &mut rebinds,
            )?;
            target_edges.push(eid);
        }
        if params.edges.is_some() || params.edge_ids.is_some() {
            let extra = resolve_edge_list(
                &body,
                params.edges.as_deref(),
                params.edge_ids.as_deref(),
                None,
                false,
                None,
                &self.brep_scope,
                &params.id,
                FILLET_VARIABLE,
                &mut rebinds,
            )?;
            for eid in extra {
                if !target_edges.contains(&eid) {
                    target_edges.push(eid);
                }
            }
        }
        // The record's chordal_width or law wins; a record written before laws existed states its two radii,
        // and those are a linear law from start to end.
        let law = match params.law.as_ref() {
            Some(FilletRadiusLaw::Linear { r0, r1 }) => cadio_kernel::blend::RadiusLaw::Linear {
                start: *r0,
                end: *r1,
            },
            Some(FilletRadiusLaw::Smooth { r0, r1 }) => cadio_kernel::blend::RadiusLaw::Smooth {
                start: *r0,
                end: *r1,
            },
            Some(FilletRadiusLaw::Table { samples }) => {
                cadio_kernel::blend::RadiusLaw::Table(samples.clone())
            }
            None => cadio_kernel::blend::RadiusLaw::Linear {
                start: params.r0,
                end: params.r1,
            },
        };
        let (body, journal) = if let Some(chordal_width) = params.chordal_width {
            let blended = cadio_kernel::blend::fillet_edges_chordal(
                &body,
                &target_edges,
                chordal_width,
                Tolerance::default(),
            )
            .map_err(|error| blend_refusal(error, &target_edges))?;
            (blended.body, Some(blended.journal))
        } else if params.continuity == Some(BlendContinuityMode::G2) {
            let blended = cadio_kernel::blend::fillet_edges_variable_with_continuity(
                &body,
                &target_edges,
                law.clone(),
                cadio_kernel::blend::BlendContinuity::G2Curvature,
                Tolerance::default(),
            )
            .map_err(|error| blend_refusal(error, &target_edges))?;
            (blended.body, Some(blended.journal))
        } else {
            let result = cadio_kernel::blend::fillet_edges_variable(
                &body,
                &target_edges,
                law.clone(),
                Tolerance::default(),
            )
            .map_err(|error| error.to_string());
            match result {
                Ok(blended) => (blended.body, Some(blended.journal)),
                Err(why) if target_edges.len() == 1 => {
                    let edge_id = target_edges[0];
                    match law {
                        cadio_kernel::blend::RadiusLaw::Linear { start, end }
                        | cadio_kernel::blend::RadiusLaw::Smooth { start, end } => {
                            let blended = cadio_kernel::fillet_variable::fillet_edge_variable(
                                &body,
                                edge_id,
                                start,
                                end,
                                Tolerance::default(),
                            )
                            .map_err(|_| blend_refusal_string(why, &[edge_id]))?;
                            (blended.body, Some(blended.journal))
                        }
                        _ => return Err(blend_refusal_string(why, &[edge_id])),
                    }
                }
                Err(why) => return Err(blend_refusal_string(why, &target_edges)),
            }
        };
        self.checkpoint();
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(self.apply_blend_result(index, body, None, journal.as_ref()))
    }

    /// Concatenate NURBS surface patches along `u` into one sheet body in one undo step.
    pub fn concatenate_surfaces_feature(
        &mut self,
        params: &ConcatenateSurfacesParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(CONCATENATE_SURFACES, &params_value)?;
        let surfaces = params
            .patches
            .iter()
            .map(cadio_model::commands::NurbsSurfaceSpec::to_nurbs_surface)
            .collect::<Result<Vec<_>, _>>()?;
        let continuity = if params.continuity == "G2" {
            cadio_kernel::nurbs_ops::Continuity::G2
        } else {
            cadio_kernel::nurbs_ops::Continuity::G1
        };
        let tolerance = Tolerance::default();
        let joined = cadio_kernel::nurbs_ops::concatenate_surfaces_u(
            &surfaces,
            continuity,
            params.tolerance.unwrap_or(tolerance.linear),
        )
        .map_err(|error| error.to_string())?;
        let body = cadio_kernel::shell::sheet_body_from_surfaces(&[joined], tolerance)?;
        self.push_body_feature(
            body,
            Recipe::new(CONCATENATE_SURFACES, params_value),
            "Concatenated surface",
            params.name.as_deref(),
        )
    }

    /// Fill an N-sided boundary loop with `G1` NURBS patches as one sheet body in one undo step.
    pub fn fill_n_sided_feature(&mut self, params: &FillNSidedParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(FILL_N_SIDED, &params_value)?;
        let curves = params
            .curves
            .iter()
            .map(cadio_model::commands::NurbsCurveSpec::to_nurbs_curve)
            .collect::<Result<Vec<_>, _>>()?;
        let tangents: Vec<Vector3> = params
            .tangents
            .iter()
            .map(|[x, y, z]| Vector3::new(*x, *y, *z))
            .collect();
        let tolerance = Tolerance::default();
        let patches = cadio_kernel::nurbs_ops::fill_n_sided_patch(
            &curves,
            &tangents,
            params.tolerance.unwrap_or(tolerance.linear),
        )
        .map_err(|error| error.to_string())?;
        let body = cadio_kernel::shell::sheet_body_from_surfaces(&patches, tolerance)?;
        self.push_body_feature(
            body,
            Recipe::new(FILL_N_SIDED, params_value),
            "N-sided patch",
            params.name.as_deref(),
        )
    }

    /// Read-only tangent-chain propagation query on a feature's body.
    pub fn observe_tangent_chain(
        &self,
        id: &str,
        seed_edge: Option<usize>,
        edge_id: Option<u64>,
        angle_tolerance: Option<f64>,
    ) -> Result<TangentChainObservation, String> {
        if let Some(tol) = angle_tolerance
            && (!tol.is_finite() || tol < 0.0)
        {
            return Err(format!(
                "`angle_tolerance` is {tol}; angle tolerance must be finite and non-negative"
            ));
        }
        let (_, body) = self.feature_body_index(id, "inspect")?;
        let mut ignored_rebinds = Vec::new();
        let seed = resolve_single_edge(
            &body,
            seed_edge,
            edge_id,
            &self.brep_scope,
            id,
            "observe.tangent_chain",
            &mut ignored_rebinds,
        )?;
        let chain = cadio_kernel::blend::propagate_tangent_chain(
            &body,
            seed,
            angle_tolerance.unwrap_or(1e-6),
        );
        let edges = chain
            .iter()
            .filter_map(|eid| body.edges.iter().position(|e| e.id == *eid))
            .collect();
        let edge_ids = chain.into_iter().map(|eid| eid.value()).collect();
        Ok(TangentChainObservation { edges, edge_ids })
    }

    /// Draft (taper) selected faces about a neutral plane along a pull direction in one undo step.
    pub fn draft_feature(&mut self, params: &DraftParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(DRAFT, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "draft")?;
        let mut rebinds = Vec::new();
        let face_ids = resolve_face_list(
            &body,
            &params.faces,
            params.face_ids.as_deref(),
            &self.brep_scope,
            &params.id,
            DRAFT,
            &mut rebinds,
        )?;
        let neutral_plane =
            self.resolve_plane_ref(&params.neutral_plane, params.unit.as_deref())?;
        let pull_direction = self.resolve_direction_ref(&params.pull_direction)?;
        let result = cadio_kernel::draft::draft_faces(
            &body,
            &face_ids,
            neutral_plane,
            pull_direction,
            params.angle_degrees.to_radians(),
            Tolerance::default(),
        )
        .map_err(|error| error.to_string())?;
        self.checkpoint();
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(self.apply_blend_result(index, result.body, None, Some(&result.journal)))
    }

    /// Extract a 2D [`Profile`] and its host [`Plane`] from a feature for lofting.
    fn loft_profile_from_feature(&self, feature_id: &str) -> Result<(Profile, Plane), String> {
        let feature = self
            .document
            .features
            .iter()
            .find(|f| f.id == feature_id)
            .ok_or_else(|| format!("no feature `{feature_id}`"))?;
        if feature.suppressed {
            return Err(format!("feature `{feature_id}` is suppressed"));
        }
        let recipe = feature
            .recipe
            .as_ref()
            .ok_or_else(|| format!("`{feature_id}` has no profile recipe a loft can reference"))?;
        match recipe.command.as_str() {
            cadio_model::commands::CREATE_PROFILE => {
                let profile = Self::profile_from_recipe(recipe)?;
                let base =
                    self.resolve_plane_word(recipe.params.get("plane").and_then(Value::as_str))?;
                let at = recipe
                    .params
                    .get("at")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                Ok((
                    profile,
                    Plane {
                        origin: base.origin + base.normal * at,
                        ..base
                    },
                ))
            }
            cadio_model::commands::CREATE_BODY => {
                let width = recipe
                    .params
                    .get("width")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(cadio_model::commands::default_width);
                let height = recipe
                    .params
                    .get("height")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(cadio_model::commands::default_height);
                let plane =
                    self.resolve_plane_word(recipe.params.get("plane").and_then(Value::as_str))?;
                Ok((Profile::rectangle(width, height), plane))
            }
            "doc.create_cylinder" => {
                let radius = recipe
                    .params
                    .get("radius")
                    .and_then(Value::as_f64)
                    .unwrap_or(10.0);
                Ok((Profile::circle(radius), Plane::xy()))
            }
            "doc.create_slot" => {
                let length = recipe
                    .params
                    .get("length")
                    .and_then(Value::as_f64)
                    .unwrap_or(40.0);
                let width = recipe
                    .params
                    .get("width")
                    .and_then(Value::as_f64)
                    .unwrap_or(12.0);
                let plane =
                    self.resolve_plane_word(recipe.params.get("plane").and_then(Value::as_str))?;
                Ok((Profile::slot(length, width), plane))
            }
            other => Err(format!(
                "`{other}` does not define a 2D loft section profile"
            )),
        }
    }

    /// Sweep a drawn outline along a 2D polyline or 3D curve spine in one undoable step.
    pub fn sweep_with_params(&mut self, params: &SweepParams) -> Result<&Feature, String> {
        let mut normalized = params.clone();
        if normalized.on.is_none()
            && normalized.profile.is_none()
            && normalized.source.is_none()
            && let Some(selected) = self.selected_feature_id()
        {
            normalized.on = Some(selected.to_owned());
        }
        let params_value = serde_json::to_value(&normalized).map_err(|e| e.to_string())?;
        validate_record(SWEEP, &params_value)?;

        let (profile, default_plane, source_id, embedded_source) = if let Some(source) =
            &normalized.source
        {
            let source_recipe = Recipe {
                command: source.command.clone(),
                params: source.params.clone(),
            };
            let profile = Self::profile_from_recipe(&source_recipe)
                .map_err(|error| format!("sweep `source` is not a valid outline: {error}"))?;
            let base_plane =
                self.resolve_plane_word(source.params.get("plane").and_then(Value::as_str))?;
            let at = source
                .params
                .get("at")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let plane = Plane {
                origin: base_plane.origin + base_plane.normal * at,
                ..base_plane
            };
            (profile, plane, None, Some(source.clone()))
        } else {
            let source_id = normalized
                .profile
                .clone()
                .or_else(|| normalized.on.clone())
                .ok_or_else(|| {
                    "a sweep needs an outline: choose one, or draw one with the Profile command"
                        .to_owned()
                })?;
            let recipe = self
                    .document
                    .features
                    .iter()
                    .find(|feature| feature.id == source_id)
                    .and_then(|feature| feature.recipe.clone())
                    .ok_or_else(|| {
                        format!(
                            "`{source_id}` is not an outline a sweep can carry: draw one with the Profile \
                             command first"
                        )
                    })?;
            let profile = Self::profile_from_recipe(&recipe).map_err(|error| {
                format!("`{source_id}` is not an outline a sweep can carry: {error}")
            })?;
            let base_plane =
                self.resolve_plane_word(recipe.params.get("plane").and_then(Value::as_str))?;
            let at = recipe
                .params
                .get("at")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let plane = Plane {
                origin: base_plane.origin + base_plane.normal * at,
                ..base_plane
            };
            let embedded = SweepSourceRecipe {
                command: recipe.command,
                params: recipe.params,
            };
            (profile, plane, Some(source_id), Some(embedded))
        };

        let scale = Self::resolve_unit_scale(normalized.unit.as_deref(), self.unit())?;
        let plane = match &normalized.plane {
            Some(plane_ref) => self.resolve_plane_ref(plane_ref, normalized.unit.as_deref())?,
            None => default_plane,
        };
        let body = execute_sweep(&profile, &plane, &normalized, scale)?;

        let mut persisted = normalized.clone();
        if persisted.source.is_none() {
            persisted.source = embedded_source;
        }
        let recipe = Recipe::new(
            SWEEP,
            serde_json::to_value(&persisted).map_err(|e| e.to_string())?,
        );
        let is_3d_curve = persisted.spine.is_some()
            || matches!(
                persisted.path,
                Some(SweepPath::Curve(_)) | Some(SweepPath::Points(_))
            );

        self.checkpoint();
        let made = if is_3d_curve || self.statement_record {
            let id = self.take_id();
            let feature_name = persisted
                .name
                .clone()
                .unwrap_or_else(|| format!("Body {id}"));
            self.document.features.push(Feature {
                id: id.clone(),
                name: feature_name,
                geometry: true,
                suppressed: false,
                hidden: false,
                top_fillet: None,
                four_edge: None,
                fillet: None,
                size: Self::body_extent(&body) as f32,
                body: Some(std::sync::Arc::new(body)),
                recipe: Some(recipe),
                placement: Placement::default(),
                sketch_constraints: Vec::new(),
                datum: None,
            });
            self.rollback = self.document.features.len();
            id
        } else {
            self.push_feature(recipe, body, persisted.name.clone())
        };
        if let Some(src_id) = source_id
            && let Some(feature) = self
                .document
                .features
                .iter_mut()
                .find(|feature| feature.id == src_id)
        {
            feature.suppressed = true;
        }
        self.invalidate_caches();
        self.document
            .features
            .iter()
            .position(|feature| feature.id == made)
            .map(|index| &self.document.features[index])
            .ok_or_else(|| "the swept body vanished".to_owned())
    }

    /// Interpolate a lofted solid across two or more positioned section profiles in one undo step.
    pub fn loft_feature(&mut self, params: &LoftParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(LOFT, &params_value)?;

        let mut sections = Vec::with_capacity(params.sections.len());
        for spec in &params.sections {
            let scale = Self::resolve_unit_scale(spec.unit.as_deref(), self.unit())?;
            let (profile, default_plane) = if let Some(feat) = &spec.feature {
                self.loft_profile_from_feature(feat)?
            } else if let Some(points) = &spec.points {
                let profile = build_profile_from_outline(points, &spec.arcs, &spec.holes)?;
                (profile, Plane::xy())
            } else {
                return Err(
                    "loft section must specify either `feature` or inline `points`".to_owned(),
                );
            };
            let base = match &spec.plane {
                Some(plane_ref) => self.resolve_plane_ref(plane_ref, spec.unit.as_deref())?,
                None => default_plane,
            };
            let plane = Plane {
                origin: base.origin + base.normal * (spec.at * scale),
                ..base
            };
            sections.push(cadio_kernel::loft::LoftSection::new(profile, plane));
        }

        let datum_planes = self.datum_planes_map();
        let datum_axes = self.datum_axes_map();
        let unavailable_datums = self.unavailable_datums_map();
        let body = execute_loft(
            params,
            &sections,
            &datum_planes,
            &datum_axes,
            &unavailable_datums,
        )?;
        self.push_body_feature(
            body,
            Recipe::new(LOFT, params_value),
            "Loft",
            params.name.as_deref(),
        )
    }

    fn push_body_feature(
        &mut self,
        body: Body,
        recipe: Recipe,
        default_prefix: &str,
        custom_name: Option<&str>,
    ) -> Result<Feature, String> {
        self.checkpoint();
        let id = self.take_id();
        let name = custom_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{default_prefix} {id}"));
        self.brep_scope.seed_body(&id, &body);
        self.document.features.push(Feature {
            id,
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: Self::body_extent(&body) as f32,
            body: Some(std::sync::Arc::new(body)),
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| format!("the {default_prefix} body vanished"))
    }

    /// Extrude a 2D profile or inline contour with optional thin-wall thickness and geometric limit.
    pub fn extrude_to_limit_feature(
        &mut self,
        params: &ExtrudeToLimitParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(EXTRUDE_TO_LIMIT, &params_value)?;

        let scale = Self::resolve_unit_scale(params.unit.as_deref(), self.unit())?;
        let (profile, default_plane) = if let Some(feat) = &params.profile {
            self.loft_profile_from_feature(feat)?
        } else if let Some(points) = &params.points {
            let profile = build_profile_from_outline(points, &params.arcs, &params.holes)?;
            (profile, Plane::xy())
        } else {
            return Err(
                "extrude_to_limit must specify either `profile` or inline `points`".to_owned(),
            );
        };
        let base = match &params.plane {
            Some(plane_ref) => self.resolve_plane_ref(plane_ref, params.unit.as_deref())?,
            None => default_plane,
        };
        let plane = Plane {
            origin: base.origin + base.normal * (params.at * scale),
            ..base
        };
        let target_body = match &params.target {
            Some(target_id) => Some(self.feature_body_index(target_id, "extrude_to_limit")?.1),
            None => None,
        };
        let body = execute_extrude_to_limit(&profile, plane, params, target_body.as_ref(), scale)?;
        self.push_body_feature(
            body,
            Recipe::new(EXTRUDE_TO_LIMIT, params_value),
            "Extrude",
            params.name.as_deref(),
        )
    }

    /// Selected edges on `id` against `body.edges()` (any edge type, in pick order).
    pub fn selected_body_edges(&self, id: &str) -> Vec<usize> {
        let Some(feature) = self.document.features.iter().find(|f| f.id == id) else {
            return Vec::new();
        };
        let Some(body) = feature.body.as_ref() else {
            return Vec::new();
        };
        let mut indices = Vec::new();
        for pick in self.view.selection().picks() {
            if pick.entity.to_string() != id || pick.kind != cadio_viewer::PickKind::Edge {
                continue;
            }
            if pick.index < body.edges.len() && !indices.contains(&pick.index) {
                indices.push(pick.index);
            }
        }
        indices
    }

    /// Selected faces on `id` against `body.faces()` (in pick order).
    pub fn selected_body_faces(&self, id: &str) -> Vec<usize> {
        let Some(feature) = self.document.features.iter().find(|f| f.id == id) else {
            return Vec::new();
        };
        let Some(body) = feature.body.as_ref() else {
            return Vec::new();
        };
        let face_count = body.face_count();
        let mut indices = Vec::new();
        for pick in self.view.selection().picks() {
            if pick.entity.to_string() != id || pick.kind != cadio_viewer::PickKind::Face {
                continue;
            }
            if pick.index < face_count && !indices.contains(&pick.index) {
                indices.push(pick.index);
            }
        }
        indices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::builtin::builtin;
    use crate::session::program::{replay, save};
    use crate::session::{Registry, UiSnapshot};

    #[test]
    fn changing_a_fillets_radius_rounds_it_once_rather_than_twice() {
        // A radius row is dragged in steps, and each step runs `doc.fillet` on a body that already
        // carries the fillet the last step put there. Rounding that body's edges again would round
        // the rounds, so the body must be rebuilt from its own recipe instead: one picked edge is
        // one fillet, whatever the radius.
        let registry = Registry::new(builtin());
        let ui = UiSnapshot::default();
        let mut session = Session::new();
        registry
            .call(
                "doc.create_body",
                serde_json::json!({
                    "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0, "plane": "xz"
                }),
                &mut session,
                &ui,
            )
            .expect("a box on xz");
        let id = session.features()[0].id.clone();
        assert_eq!(session.features()[0].face_count(), Some(6), "a box");

        for radius in [1.0, 2.625, 3.25, 3.875] {
            registry
                .call(
                    "doc.fillet",
                    serde_json::json!({ "id": id, "edges": [2], "radius": radius }),
                    &mut session,
                    &ui,
                )
                .unwrap_or_else(|error| panic!("radius {radius}: {error}"));
            let feature = &session.features()[0];
            assert_eq!(
                feature.face_count(),
                Some(7),
                "radius {radius}: one fillet, four flats, two caps"
            );
            assert_eq!(
                feature.fillet.as_ref().map(|fillet| fillet.radius),
                Some(radius)
            );
        }
    }

    #[test]
    fn fillet_g2_produces_validated_body_distinct_from_g1_and_replays() {
        let registry = Registry::new(builtin());
        let ui = UiSnapshot::default();

        let mut g1_session = Session::new();
        registry
            .call(
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
                &mut g1_session,
                &ui,
            )
            .expect("create body g1");
        let id_g1 = g1_session.features()[0].id.clone();
        registry
            .call(
                "doc.fillet",
                serde_json::json!({ "id": id_g1, "edges": [0], "radius": 2.0, "continuity": "g1" }),
                &mut g1_session,
                &ui,
            )
            .expect("fillet g1");

        let mut g2_session = Session::new();
        registry
            .call(
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
                &mut g2_session,
                &ui,
            )
            .expect("create body g2");
        let id_g2 = g2_session.features()[0].id.clone();
        registry
            .call(
                "doc.fillet",
                serde_json::json!({ "id": id_g2, "edges": [0], "radius": 2.0, "continuity": "g2" }),
                &mut g2_session,
                &ui,
            )
            .expect("fillet g2");

        let g1_body = g1_session.features()[0].body.as_ref().expect("g1 body");
        let g2_body = g2_session.features()[0].body.as_ref().expect("g2 body");
        cadio_kernel::validate::validate(g2_body).expect("g2 body valid");
        assert_ne!(
            g1_body.shells, g2_body.shells,
            "G2 blend shells should differ from G1 circular blend shells"
        );

        let document = save(&g2_session);
        let replayed = replay(&registry, &document).expect("replay g2 fillet");
        assert_eq!(
            replayed.features()[0].body.as_ref().map(|b| &b.shells),
            Some(&g2_body.shells),
            "replayed G2 fillet should match original body shells"
        );
    }

    #[test]
    fn fillet_g2_without_edges_rounds_vertical_edges() {
        let registry = Registry::new(builtin());
        let ui = UiSnapshot::default();
        let mut session = Session::new();
        registry
            .call(
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
                &mut session,
                &ui,
            )
            .expect("create body");
        let id = session.features()[0].id.clone();
        registry
            .call(
                "doc.fillet",
                serde_json::json!({ "id": id, "radius": 2.0, "continuity": "g2" }),
                &mut session,
                &ui,
            )
            .expect("fillet g2 all vertical edges");
        let body = session.features()[0].body.as_ref().expect("body");
        cadio_kernel::validate::validate(body).expect("valid body");
    }

    #[test]
    fn fillet_variable_g2_produces_validated_body_distinct_from_g1_and_replays() {
        let registry = Registry::new(builtin());
        let ui = UiSnapshot::default();

        let mut g1_session = Session::new();
        registry
            .call(
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
                &mut g1_session,
                &ui,
            )
            .expect("create body g1");
        let id_g1 = g1_session.features()[0].id.clone();
        registry
            .call(
                "doc.fillet_variable",
                serde_json::json!({ "id": id_g1, "edge": 0, "r0": 1.0, "r1": 2.5 }),
                &mut g1_session,
                &ui,
            )
            .expect("variable fillet g1");

        let mut g2_session = Session::new();
        registry
            .call(
                "doc.create_body",
                serde_json::json!({ "width": 20.0, "height": 20.0, "above": 10.0 }),
                &mut g2_session,
                &ui,
            )
            .expect("create body g2");
        let id_g2 = g2_session.features()[0].id.clone();
        registry
            .call(
                "doc.fillet_variable",
                serde_json::json!({ "id": id_g2, "edge": 0, "r0": 1.0, "r1": 2.5, "continuity": "g2" }),
                &mut g2_session,
                &ui,
            )
            .expect("variable fillet g2");

        let g1_body = g1_session.features()[0].body.as_ref().expect("g1 body");
        let g2_body = g2_session.features()[0].body.as_ref().expect("g2 body");
        cadio_kernel::validate::validate(g2_body).expect("g2 body valid");
        assert_ne!(
            g1_body.shells, g2_body.shells,
            "G2 variable blend shells should differ from G1"
        );

        let document = save(&g2_session);
        let replayed = replay(&registry, &document).expect("replay g2 variable fillet");
        assert_eq!(
            replayed.features()[0].body.as_ref().map(|b| &b.shells),
            Some(&g2_body.shells),
            "replayed G2 variable fillet should match original body shells"
        );
    }

    #[test]
    fn fillet_seed_edge_tangent_chain_expands_mixed_analytic_nurbs_and_replays() {
        let registry = Registry::new(builtin());
        let ui = UiSnapshot::default();
        let mut session = Session::new();

        // 1. Mixed analytic (Line + Circle) G1 closed rim via doc.create_slot
        registry
            .call(
                "doc.create_slot",
                serde_json::json!({ "length": 24.0, "width": 10.0, "height": 8.0 }),
                &mut session,
                &ui,
            )
            .expect("create slot");
        let slot_id = session.features().last().expect("slot feature").id.clone();
        let slot_body = session
            .features()
            .last()
            .and_then(|f| f.body.as_ref())
            .expect("slot body");
        let slot_top_seed = slot_body
            .edges
            .iter()
            .position(|e| {
                matches!(
                    slot_body.curve(e.curve),
                    Some(cadio_model::CurveDef::Line { .. })
                ) && slot_body
                    .curve(e.curve)
                    .is_some_and(|c| c.point_at(0.5).z > 3.9)
            })
            .expect("slot top straight edge");
        let slot_obs = registry
            .call(
                "observe.tangent_chain",
                serde_json::json!({
                    "id": slot_id,
                    "seed_edge": slot_top_seed,
                    "angle_tolerance": 1e-4
                }),
                &mut session,
                &ui,
            )
            .expect("observe.tangent_chain slot");
        assert_eq!(
            slot_obs.result["edges"].as_array().map(Vec::len),
            Some(4),
            "slot top G1 chain should propagate across 2 Lines + 2 Circles"
        );
        registry
            .call(
                "doc.fillet",
                serde_json::json!({
                    "id": slot_id,
                    "seed_edge": slot_top_seed,
                    "tangent_chain": true,
                    "angle_tolerance": 1e-4,
                    "radius": 0.5
                }),
                &mut session,
                &ui,
            )
            .expect("fillet slot G1 tangent chain");
        let filleted_slot = session
            .features()
            .iter()
            .find(|f| f.id == slot_id)
            .and_then(|f| f.body.as_ref())
            .expect("filleted slot body");
        cadio_kernel::validate::validate(filleted_slot).expect("valid filleted slot");
        let slot_mesh =
            cadio_kernel::tessellate::tessellate(filleted_slot, filleted_slot.tolerance)
                .expect("slot mesh");
        assert!(
            cadio_kernel::tessellate::is_closed(&slot_mesh),
            "filleted slot tangent chain must tessellate watertightly"
        );

        // 2. Mixed analytic + NURBS G1 rim via tapered loft between two slots
        registry
            .call(
                "doc.create_slot",
                serde_json::json!({ "length": 30.0, "width": 12.0, "height": 6.0 }),
                &mut session,
                &ui,
            )
            .expect("create loft base slot");
        let s0_id = session.features().last().expect("s0").id.clone();
        registry
            .call(
                "doc.create_slot",
                serde_json::json!({ "length": 20.0, "width": 8.0, "height": 6.0 }),
                &mut session,
                &ui,
            )
            .expect("create loft top slot");
        let s1_id = session.features().last().expect("s1").id.clone();
        registry
            .call(
                "doc.loft",
                serde_json::json!({
                    "sections": [
                        { "feature": s0_id, "at": 0.0 },
                        { "feature": s1_id, "at": 10.0 }
                    ]
                }),
                &mut session,
                &ui,
            )
            .expect("loft tapered slots");
        let loft_id = session.features().last().expect("loft").id.clone();
        let loft_body = session
            .features()
            .last()
            .and_then(|f| f.body.as_ref())
            .expect("loft body");
        let loft_top_seed = loft_body
            .edges
            .iter()
            .position(|e| {
                let p0 = loft_body.vertex(e.vertices[0]).map(|v| v.point.z);
                let p1 = loft_body.vertex(e.vertices[1]).map(|v| v.point.z);
                p0.is_some_and(|z| (z - 10.0).abs() < 1e-4)
                    && p1.is_some_and(|z| (z - 10.0).abs() < 1e-4)
            })
            .expect("loft top rim edge");
        let loft_obs = registry
            .call(
                "observe.tangent_chain",
                serde_json::json!({
                    "id": loft_id,
                    "seed_edge": loft_top_seed,
                    "angle_tolerance": 1e-4
                }),
                &mut session,
                &ui,
            )
            .expect("observe.tangent_chain loft");
        assert!(
            loft_obs.result["edges"]
                .as_array()
                .is_some_and(|a| a.len() >= 4),
            "loft top G1 rim must expand across full closed chain: {:?}",
            loft_obs.result
        );

        // Negative angle_tolerance must be rejected cleanly before mutating session
        let err = registry
            .call(
                "doc.fillet",
                serde_json::json!({
                    "id": loft_id,
                    "seed_edge": loft_top_seed,
                    "tangent_chain": true,
                    "angle_tolerance": -0.01,
                    "radius": 0.4
                }),
                &mut session,
                &ui,
            )
            .expect_err("negative angle_tolerance must fail");
        assert!(
            err.to_string().contains("angle tolerance"),
            "unexpected error for negative angle_tolerance: {err}"
        );

        registry
            .call(
                "doc.fillet",
                serde_json::json!({
                    "id": loft_id,
                    "seed_edge": loft_top_seed,
                    "tangent_chain": true,
                    "angle_tolerance": 1e-4,
                    "radius": 0.4
                }),
                &mut session,
                &ui,
            )
            .expect("fillet loft G1 tangent chain");
        let filleted_loft = session
            .features()
            .iter()
            .find(|f| f.id == loft_id)
            .and_then(|f| f.body.as_ref())
            .expect("filleted loft body");
        cadio_kernel::validate::validate(filleted_loft).expect("valid filleted loft");
        let loft_mesh =
            cadio_kernel::tessellate::tessellate(filleted_loft, filleted_loft.tolerance)
                .expect("loft mesh");
        assert!(
            cadio_kernel::tessellate::is_closed(&loft_mesh),
            "filleted loft tangent chain must tessellate watertightly"
        );

        let document = save(&session);
        let replayed = replay(&registry, &document).expect("replay tangent-chain fillets");
        assert_eq!(
            replayed
                .features()
                .iter()
                .find(|f| f.id == loft_id)
                .and_then(|f| f.body.as_ref())
                .map(|b| &b.shells),
            Some(&filleted_loft.shells),
            "replayed tangent-chain loft fillet should match original shells"
        );
    }
}
