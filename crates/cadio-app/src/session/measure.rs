//! Exact B-Rep geometry queries and selection measurement without GPU or UI dependencies.

use cadio_model::{Body, CurveDef, Face, Point3, Sense, SurfaceDef, Vector3};
use cadio_viewer::{Pick, PickKind};
use schemars::JsonSchema;
use serde::Serialize;

use super::{Feature, Placement, Session};

/// A planar B-Rep face's placed world centroid and outward unit normal.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanarFaceFrame {
    pub entity: String,
    pub face_index: usize,
    pub centroid: Point3,
    pub normal: Vector3,
}

/// Canonical cardinal sketch host derived from a selected planar B-Rep face.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchFaceTarget {
    pub entity: String,
    pub face_index: usize,
    pub plane_name: &'static str,
    pub face_offset: f64,
    pub outward_sign: f64,
    pub origin: Point3,
    pub normal: Vector3,
}

/// One secondary metric or delta row inside a [`MeasureReport`].
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct MeasureDetail {
    pub label: String,
    pub value: String,
}

/// Exact B-Rep measurement summary of the active viewport selection.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct MeasureReport {
    /// `none`, `edge`, `face`, `pair`, or `selection`.
    pub kind: String,
    pub primary_label: String,
    pub primary_value: Option<f64>,
    pub formatted: String,
    pub unit: String,
    pub details: Vec<MeasureDetail>,
    pub anchor_a: Option<[f32; 3]>,
    pub anchor_b: Option<[f32; 3]>,
    pub entities: Vec<String>,
}

fn transform_dir(placement: Placement, dir: Vector3) -> Vector3 {
    let origin = placement.apply(Point3::new(0.0, 0.0, 0.0));
    let tip = placement.apply(Point3::new(dir.x, dir.y, dir.z));
    (tip - origin).normalized().unwrap_or(dir)
}

fn to_f32_3(p: Point3) -> [f32; 3] {
    [p.x as f32, p.y as f32, p.z as f32]
}

fn find_feature<'a>(session: &'a Session, id: &str) -> Option<&'a Feature> {
    session.features().iter().find(|feature| feature.id == id)
}

fn body_face(body: &Body, index: usize) -> Option<&Face> {
    body.shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .nth(index)
}

fn face_local_centroid(body: &Body, face: &Face, fallback: Point3) -> Point3 {
    let mut sum = Vector3::new(0.0, 0.0, 0.0);
    let mut count = 0usize;
    if let Some(outer) = face.loops.first() {
        for coedge in &outer.coedges {
            if let Some(edge) = body.edge(coedge.edge)
                && let Some(curve) = body.curve(edge.curve)
            {
                let p = curve.point_at(0.5);
                sum = sum + Vector3::from(p);
                count += 1;
            }
        }
    }
    if count == 0 {
        return fallback;
    }
    let inv = 1.0 / count as f64;
    Point3::new(sum.x * inv, sum.y * inv, sum.z * inv)
}

fn face_anchor_local(body: &Body, face: &Face, surface: &SurfaceDef) -> Point3 {
    let fallback = match surface {
        SurfaceDef::Plane { origin, .. }
        | SurfaceDef::Cylinder { origin, .. }
        | SurfaceDef::Cone { apex: origin, .. }
        | SurfaceDef::Sphere { centre: origin, .. } => *origin,
        SurfaceDef::Extrusion { generator, .. } => generator.point_at(0.5),
        SurfaceDef::Revolution {
            axis_origin: _,
            generator,
            ..
        } => generator.point_at(0.5),
        SurfaceDef::Torus { centre, .. } => *centre,
        SurfaceDef::Nurbs(_) | SurfaceDef::Offset { .. } => Point3::new(0.0, 0.0, 0.0),
    };
    face_local_centroid(body, face, fallback)
}

fn loop_oriented_area_vector(body: &Body, coedges: &[cadio_model::Coedge]) -> Vector3 {
    let mut area_vec = Vector3::new(0.0, 0.0, 0.0);
    for coedge in coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        let reverse = coedge.sense == Sense::Reversed;
        match curve.clone() {
            CurveDef::Line { .. } => {
                let (p0, p1) = if reverse {
                    (curve.point_at(1.0), curve.point_at(0.0))
                } else {
                    (curve.point_at(0.0), curve.point_at(1.0))
                };
                area_vec = area_vec + Vector3::from(p0).cross(Vector3::from(p1)) * 0.5;
            }
            CurveDef::Circle {
                centre,
                normal,
                radius,
                span,
                ..
            } => {
                let (p0, p1) = if reverse {
                    (curve.point_at(1.0), curve.point_at(0.0))
                } else {
                    (curve.point_at(0.0), curve.point_at(1.0))
                };
                let delta_phi = if reverse { -span } else { span };
                let term =
                    Vector3::from(centre).cross(p1 - p0) + normal * (radius * radius * delta_phi);
                area_vec = area_vec + term * 0.5;
            }
            CurveDef::Ellipse { .. } | CurveDef::CylinderSeam { .. } | CurveDef::Nurbs(_) => {
                const SAMPLES: usize = 64;
                for idx in 0..SAMPLES {
                    let t0 = idx as f64 / SAMPLES as f64;
                    let t1 = (idx + 1) as f64 / SAMPLES as f64;
                    let (u0, u1) = if reverse {
                        (1.0 - t0, 1.0 - t1)
                    } else {
                        (t0, t1)
                    };
                    let p0 = curve.point_at(u0);
                    let p1 = curve.point_at(u1);
                    area_vec = area_vec + Vector3::from(p0).cross(Vector3::from(p1)) * 0.5;
                }
            }
        }
    }
    area_vec
}

fn exact_planar_face_area(body: &Body, face: &Face, normal: Vector3) -> f64 {
    let mut total = 0.0;
    for (idx, loop_) in face.loops.iter().enumerate() {
        let loop_area = loop_oriented_area_vector(body, &loop_.coedges)
            .dot(normal)
            .abs();
        if idx == 0 {
            total += loop_area;
        } else {
            total -= loop_area;
        }
    }
    total.max(0.0)
}

fn clean_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

fn deterministic_ref_axis(normal: Vector3) -> [f64; 3] {
    let helper = if normal.x.abs() < 0.9 {
        Vector3::new(1.0, 0.0, 0.0)
    } else {
        Vector3::new(0.0, 1.0, 0.0)
    };
    let u = normal
        .cross(helper)
        .normalized()
        .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
    [clean_zero(u.x), clean_zero(u.y), clean_zero(u.z)]
}

fn planar_face_origin_local(body: &Body, face: &Face, fallback: Point3) -> Point3 {
    if let Some(outer) = face.loops.first()
        && !outer.coedges.is_empty()
    {
        let mut circle_sum = Vector3::new(0.0, 0.0, 0.0);
        let mut circle_count = 0usize;
        let mut all_circles = true;
        for coedge in &outer.coedges {
            if let Some(edge) = body.edge(coedge.edge)
                && let Some(CurveDef::Circle { centre, .. }) = body.curve(edge.curve)
            {
                circle_sum = circle_sum + Vector3::from(*centre);
                circle_count += 1;
            } else {
                all_circles = false;
                break;
            }
        }
        if all_circles && circle_count > 0 {
            let inv = 1.0 / circle_count as f64;
            return Point3::new(circle_sum.x * inv, circle_sum.y * inv, circle_sum.z * inv);
        }
    }
    face_local_centroid(body, face, fallback)
}

/// Derive a local-coordinate [`cadio_model::mate::TopologyAnchor`] from an evaluated B-Rep
/// planar or cylindrical face on `entity`.
pub fn derive_topology_anchor(
    session: &Session,
    entity: &str,
    face_index: usize,
) -> Result<cadio_model::mate::TopologyAnchor, String> {
    let feature = find_feature(session, entity)
        .ok_or_else(|| format!("unknown entity `{entity}` for face {face_index}"))?;
    if feature.suppressed {
        return Err(format!(
            "entity `{entity}` is suppressed and cannot anchor face {face_index}"
        ));
    }
    let body = feature.body.as_ref().ok_or_else(|| {
        format!("entity `{entity}` has no evaluated B-Rep body for face {face_index}")
    })?;
    let total_faces: usize = body.shells.iter().map(|shell| shell.faces.len()).sum();
    let face = body_face(body, face_index).ok_or_else(|| {
        format!("face index {face_index} out of range on entity `{entity}` ({total_faces} faces)")
    })?;
    let surface = body
        .surface(face.surface)
        .ok_or_else(|| format!("missing surface on entity `{entity}` face {face_index}"))?;
    let label = format!("face#{face_index}");
    let anchor = match surface {
        SurfaceDef::Plane { origin, normal } => {
            let raw_normal = match face.sense {
                Sense::Forward => *normal,
                Sense::Reversed => *normal * -1.0,
            };
            let unit_normal = raw_normal.normalized().ok_or_else(|| {
                format!("degenerate planar normal on entity `{entity}` face {face_index}")
            })?;
            let local_origin = planar_face_origin_local(body, face, *origin);
            let ref_axis = deterministic_ref_axis(unit_normal);
            cadio_model::mate::TopologyAnchor::new(
                entity,
                [
                    clean_zero(local_origin.x),
                    clean_zero(local_origin.y),
                    clean_zero(local_origin.z),
                ],
                [
                    clean_zero(unit_normal.x),
                    clean_zero(unit_normal.y),
                    clean_zero(unit_normal.z),
                ],
                ref_axis,
                label,
            )
        }
        SurfaceDef::Cylinder { origin, axis, .. } => {
            let unit_axis = axis.normalized().ok_or_else(|| {
                format!("degenerate cylinder axis on entity `{entity}` face {face_index}")
            })?;
            let ref_axis = deterministic_ref_axis(unit_axis);
            cadio_model::mate::TopologyAnchor::new(
                entity,
                [
                    clean_zero(origin.x),
                    clean_zero(origin.y),
                    clean_zero(origin.z),
                ],
                [
                    clean_zero(unit_axis.x),
                    clean_zero(unit_axis.y),
                    clean_zero(unit_axis.z),
                ],
                ref_axis,
                label,
            )
        }
        SurfaceDef::Cone { .. }
        | SurfaceDef::Sphere { .. }
        | SurfaceDef::Extrusion { .. }
        | SurfaceDef::Torus { .. }
        | SurfaceDef::Revolution { .. }
        | SurfaceDef::Nurbs(_)
        | SurfaceDef::Offset { .. } => {
            let kind = match surface {
                SurfaceDef::Cone { .. } => "cone",
                SurfaceDef::Sphere { .. } => "sphere",
                SurfaceDef::Extrusion { .. } => "extrusion",
                SurfaceDef::Torus { .. } => "torus",
                SurfaceDef::Revolution { .. } => "revolution",
                SurfaceDef::Nurbs(_) => "nurbs",
                SurfaceDef::Offset { .. } => "offset",
                _ => unreachable!(),
            };
            return Err(format!(
                "unsupported surface `{kind}` on entity `{entity}` face {face_index}: only planar and cylindrical faces can anchor a mate"
            ));
        }
    };
    anchor
        .validate()
        .map_err(|err| format!("invalid anchor on entity `{entity}` face {face_index}: {err}"))?;
    Ok(anchor)
}

/// World-space curve boundary extracted from an evaluated B-Rep face loop.
#[derive(Clone, Debug)]
pub(crate) enum FaceBoundaryCurve {
    Line {
        from: Point3,
        to: Point3,
    },
    Circle {
        centre: Point3,
        normal: Vector3,
        radius: f64,
        samples: Vec<Point3>,
    },
    Sampled {
        samples: Vec<Point3>,
    },
}

/// Extract deduplicated world-space boundary loop curves for `face_index` on `entity`.
pub(crate) fn face_boundary_curves_world(
    session: &Session,
    entity: &str,
    face_index: usize,
) -> Result<Vec<FaceBoundaryCurve>, String> {
    let feature = find_feature(session, entity)
        .ok_or_else(|| format!("unknown entity `{entity}` for face {face_index}"))?;
    if feature.suppressed {
        return Err(format!(
            "entity `{entity}` is suppressed and cannot be projected"
        ));
    }
    let body = feature.body.as_ref().ok_or_else(|| {
        format!("entity `{entity}` has no evaluated B-Rep body for face {face_index}")
    })?;
    let total_faces: usize = body.shells.iter().map(|shell| shell.faces.len()).sum();
    let face = body_face(body, face_index).ok_or_else(|| {
        format!("face index {face_index} is out of bounds for `{entity}` ({total_faces} faces)")
    })?;
    let place = feature.placement;
    let mut seen_edges = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if !seen_edges.insert(coedge.edge) {
                continue;
            }
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            match curve {
                CurveDef::Line { .. } => {
                    let from = place.apply(curve.point_at(0.0));
                    let to = place.apply(curve.point_at(1.0));
                    if from.distance(to) >= 1e-6 {
                        out.push(FaceBoundaryCurve::Line { from, to });
                    }
                }
                CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    ..
                } => {
                    const STEPS: usize = 32;
                    let samples = (0..=STEPS)
                        .map(|i| place.apply(curve.point_at(i as f64 / STEPS as f64)))
                        .collect();
                    out.push(FaceBoundaryCurve::Circle {
                        centre: place.apply(*centre),
                        normal: transform_dir(place, *normal),
                        radius: *radius,
                        samples,
                    });
                }
                CurveDef::Ellipse { .. } | CurveDef::CylinderSeam { .. } | CurveDef::Nurbs(_) => {
                    const STEPS: usize = 32;
                    let samples = (0..=STEPS)
                        .map(|i| place.apply(curve.point_at(i as f64 / STEPS as f64)))
                        .collect();
                    out.push(FaceBoundaryCurve::Sampled { samples });
                }
            }
        }
    }
    Ok(out)
}

/// Resolve the target planar face either from an explicit `(entity, index)` or the first
/// selected planar face in the viewport selection.
pub fn selected_planar_face(
    session: &Session,
    explicit: Option<(&str, usize)>,
) -> Option<PlanarFaceFrame> {
    let (entity, face_index) = match explicit {
        Some((e, i)) => (e.to_owned(), i),
        None => {
            let pick = session
                .view()
                .selection()
                .picks()
                .iter()
                .find(|pick| pick.kind == PickKind::Face)?;
            (pick.entity.to_string(), pick.index)
        }
    };
    let feature = find_feature(session, &entity)?;
    let body = feature.body.as_ref()?;
    let face = body_face(body, face_index)?;
    let SurfaceDef::Plane { origin, normal } = body.surface(face.surface)? else {
        return None;
    };
    let local_normal = match face.sense {
        Sense::Forward => *normal,
        Sense::Reversed => *normal * -1.0,
    };
    let local_centroid = face_local_centroid(body, face, *origin);
    Some(PlanarFaceFrame {
        entity,
        face_index,
        centroid: feature.placement.apply(local_centroid),
        normal: transform_dir(feature.placement, local_normal),
    })
}

/// Classify the active selected face as a cardinal sketch host plane (`xy`, `xz`, or `yz`),
/// returning `Ok(None)` when no planar face is selected and refusing tilted planar faces.
pub fn selected_planar_face_target(session: &Session) -> Result<Option<SketchFaceTarget>, String> {
    let Some(frame) = selected_planar_face(session, None) else {
        return Ok(None);
    };
    let n = frame.normal;
    let (plane_name, face_offset, outward_sign) = if n.z.abs() >= 0.999 {
        ("xy", frame.centroid.z, n.z.signum())
    } else if n.y.abs() >= 0.999 {
        ("xz", frame.centroid.y, n.y.signum())
    } else if n.x.abs() >= 0.999 {
        ("yz", frame.centroid.x, n.x.signum())
    } else {
        return Err(
            "only faces aligned with the XY, XZ, or YZ planes can host a profile sketch yet"
                .to_owned(),
        );
    };
    Ok(Some(SketchFaceTarget {
        entity: frame.entity,
        face_index: frame.face_index,
        plane_name,
        face_offset,
        outward_sign,
        origin: frame.centroid,
        normal: frame.normal,
    }))
}

enum PlacedGeom {
    Plane {
        centroid: Point3,
        normal: Vector3,
    },
    Cylinder {
        origin: Point3,
        axis: Vector3,
        radius: f64,
    },
    Line {
        a: Point3,
        b: Point3,
    },
    Circle {
        centre: Point3,
        radius: f64,
    },
    Point(Point3),
}

impl PlacedGeom {
    fn anchor(&self) -> Point3 {
        match *self {
            PlacedGeom::Plane { centroid, .. } => centroid,
            PlacedGeom::Cylinder { origin, .. } => origin,
            PlacedGeom::Line { a, b } => {
                Point3::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5, (a.z + b.z) * 0.5)
            }
            PlacedGeom::Circle { centre, .. } => centre,
            PlacedGeom::Point(p) => p,
        }
    }
}

fn resolve_pick_geom(session: &Session, pick: &Pick) -> Option<PlacedGeom> {
    let feature = find_feature(session, &pick.entity.to_string())?;
    let body = feature.body.as_ref()?;
    let place = feature.placement;
    match pick.kind {
        PickKind::Face => {
            let face = body_face(body, pick.index)?;
            let surface = body.surface(face.surface)?;
            match *surface {
                SurfaceDef::Plane { origin, normal } => {
                    let local_normal = match face.sense {
                        Sense::Forward => normal,
                        Sense::Reversed => normal * -1.0,
                    };
                    let centroid = place.apply(face_local_centroid(body, face, origin));
                    Some(PlacedGeom::Plane {
                        centroid,
                        normal: transform_dir(place, local_normal),
                    })
                }
                SurfaceDef::Cylinder {
                    origin,
                    axis,
                    radius,
                } => Some(PlacedGeom::Cylinder {
                    origin: place.apply(origin),
                    axis: transform_dir(place, axis),
                    radius,
                }),
                _ => Some(PlacedGeom::Point(
                    place.apply(face_anchor_local(body, face, surface)),
                )),
            }
        }
        PickKind::Edge => {
            let edge = body.edges.get(pick.index)?;
            let curve = body.curve(edge.curve)?;
            match curve.clone() {
                CurveDef::Line { .. } => Some(PlacedGeom::Line {
                    a: place.apply(curve.point_at(0.0)),
                    b: place.apply(curve.point_at(1.0)),
                }),
                CurveDef::Circle { centre, radius, .. } => Some(PlacedGeom::Circle {
                    centre: place.apply(centre),
                    radius,
                }),
                _ => Some(PlacedGeom::Point(place.apply(curve.point_at(0.5)))),
            }
        }
    }
}

fn delta_details(a: Point3, b: Point3, unit: &str) -> Vec<MeasureDetail> {
    let d = b - a;
    vec![
        MeasureDetail {
            label: "ΔX".to_owned(),
            value: format!("{:.3} {unit}", d.x.abs()),
        },
        MeasureDetail {
            label: "ΔY".to_owned(),
            value: format!("{:.3} {unit}", d.y.abs()),
        },
        MeasureDetail {
            label: "ΔZ".to_owned(),
            value: format!("{:.3} {unit}", d.z.abs()),
        },
    ]
}

fn closest_points_segments(p1: Point3, q1: Point3, p2: Point3, q2: Point3) -> (Point3, Point3) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (s, t) = if a <= 1e-12 && e <= 1e-12 {
        (0.0, 0.0)
    } else if a <= 1e-12 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom.abs() > 1e-12 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (p1 + d1 * s, p2 + d2 * t)
}

fn closest_points_lines(o1: Point3, d1: Vector3, o2: Point3, d2: Vector3) -> (Point3, Point3) {
    let r = o1 - o2;
    let a = d1.dot(d1).max(1e-12);
    let e = d2.dot(d2).max(1e-12);
    let b = d1.dot(d2);
    let c = d1.dot(r);
    let f = d2.dot(r);
    let denom = a * e - b * b;
    if denom.abs() <= 1e-12 {
        let t = ((o2 - o1).dot(d1)) / a;
        return (o1 + d1 * t, o2);
    }
    let s = (b * f - c * e) / denom;
    let t = (a * f - b * c) / denom;
    (o1 + d1 * s, o2 + d2 * t)
}

fn measure_single_edge(
    session: &Session,
    pick: &Pick,
    unit: &str,
    entities: Vec<String>,
) -> MeasureReport {
    let Some(feature) = find_feature(session, &pick.entity.to_string()) else {
        return empty_measure(unit, entities);
    };
    let Some(body) = feature.body.as_ref() else {
        return empty_measure(unit, entities);
    };
    let Some(edge) = body.edges.get(pick.index) else {
        return empty_measure(unit, entities);
    };
    let Some(curve) = body.curve(edge.curve) else {
        return empty_measure(unit, entities);
    };
    let place = feature.placement;
    match *curve {
        CurveDef::Line { .. } => {
            let a = place.apply(curve.point_at(0.0));
            let b = place.apply(curve.point_at(1.0));
            let len = a.distance(b);
            MeasureReport {
                kind: "edge".to_owned(),
                primary_label: "Length".to_owned(),
                primary_value: Some(len),
                formatted: format!("{len:.3} {unit}"),
                unit: unit.to_owned(),
                details: delta_details(a, b, unit),
                anchor_a: Some(to_f32_3(a)),
                anchor_b: Some(to_f32_3(b)),
                entities,
            }
        }
        CurveDef::Circle {
            centre,
            radius,
            span,
            ..
        } => {
            let centre_w = place.apply(centre);
            let arc_pt_w = place.apply(curve.point_at(0.5));
            let diam = 2.0 * radius;
            let arc_len = radius * span.abs();
            let sweep_deg = span.abs().to_degrees();
            let closed = curve.is_closed();
            let (primary_label, primary_value, formatted) = if closed {
                (
                    "Diameter".to_owned(),
                    Some(diam),
                    format!("Ø{diam:.3} {unit}"),
                )
            } else {
                (
                    "Radius".to_owned(),
                    Some(radius),
                    format!("R{radius:.3} {unit}"),
                )
            };
            let mut details = vec![
                MeasureDetail {
                    label: "Radius".to_owned(),
                    value: format!("{radius:.3} {unit}"),
                },
                MeasureDetail {
                    label: "Diameter".to_owned(),
                    value: format!("{diam:.3} {unit}"),
                },
                MeasureDetail {
                    label: "Arc length".to_owned(),
                    value: format!("{arc_len:.3} {unit}"),
                },
            ];
            if !closed {
                details.push(MeasureDetail {
                    label: "Sweep".to_owned(),
                    value: format!("{sweep_deg:.1}°"),
                });
            }
            MeasureReport {
                kind: "edge".to_owned(),
                primary_label,
                primary_value,
                formatted,
                unit: unit.to_owned(),
                details,
                anchor_a: Some(to_f32_3(centre_w)),
                anchor_b: Some(to_f32_3(arc_pt_w)),
                entities,
            }
        }
        CurveDef::Ellipse {
            centre,
            major,
            minor,
            ..
        } => {
            let centre_w = place.apply(centre);
            let pt_w = place.apply(curve.point_at(0.0));
            MeasureReport {
                kind: "edge".to_owned(),
                primary_label: "Major radius".to_owned(),
                primary_value: Some(major),
                formatted: format!("{major:.3} {unit}"),
                unit: unit.to_owned(),
                details: vec![MeasureDetail {
                    label: "Minor radius".to_owned(),
                    value: format!("{minor:.3} {unit}"),
                }],
                anchor_a: Some(to_f32_3(centre_w)),
                anchor_b: Some(to_f32_3(pt_w)),
                entities,
            }
        }
        // A spline has no radius to report; what it has is its two ends, which is what a person measuring an
        // edge wants from a curve they cannot name.
        CurveDef::Nurbs(_) => {
            let p0 = place.apply(curve.point_at(0.0));
            let p1 = place.apply(curve.point_at(1.0));
            MeasureReport {
                kind: "edge".to_owned(),
                primary_label: "Spline chord".to_owned(),
                primary_value: Some(p0.distance(p1)),
                formatted: format!("{:.3} {unit}", p0.distance(p1)),
                unit: unit.to_owned(),
                details: delta_details(p0, p1, unit),
                anchor_a: Some(to_f32_3(p0)),
                anchor_b: Some(to_f32_3(p1)),
                entities,
            }
        }
        CurveDef::CylinderSeam { radius, .. } => {
            let p0 = place.apply(curve.point_at(0.0));
            let p1 = place.apply(curve.point_at(1.0));
            MeasureReport {
                kind: "edge".to_owned(),
                primary_label: "Seam radius".to_owned(),
                primary_value: Some(radius),
                formatted: format!("R{radius:.3} {unit}"),
                unit: unit.to_owned(),
                details: delta_details(p0, p1, unit),
                anchor_a: Some(to_f32_3(p0)),
                anchor_b: Some(to_f32_3(p1)),
                entities,
            }
        }
    }
}

fn measure_single_face(
    session: &Session,
    pick: &Pick,
    unit: &str,
    entities: Vec<String>,
) -> MeasureReport {
    let Some(feature) = find_feature(session, &pick.entity.to_string()) else {
        return empty_measure(unit, entities);
    };
    let Some(body) = feature.body.as_ref() else {
        return empty_measure(unit, entities);
    };
    let Some(face) = body_face(body, pick.index) else {
        return empty_measure(unit, entities);
    };
    let Some(surface) = body.surface(face.surface) else {
        return empty_measure(unit, entities);
    };
    let place = feature.placement;
    match *surface {
        SurfaceDef::Plane { origin, normal } => {
            let local_n = match face.sense {
                Sense::Forward => normal,
                Sense::Reversed => normal * -1.0,
            };
            let area = exact_planar_face_area(body, face, normal);
            let centroid = place.apply(face_local_centroid(body, face, origin));
            let world_n = transform_dir(place, local_n);
            MeasureReport {
                kind: "face".to_owned(),
                primary_label: "Area".to_owned(),
                primary_value: Some(area),
                formatted: format!("{area:.3} {unit}²"),
                unit: unit.to_owned(),
                details: vec![
                    MeasureDetail {
                        label: "Normal".to_owned(),
                        value: format!("({:.2}, {:.2}, {:.2})", world_n.x, world_n.y, world_n.z),
                    },
                    MeasureDetail {
                        label: "Centre".to_owned(),
                        value: format!("({:.2}, {:.2}, {:.2})", centroid.x, centroid.y, centroid.z),
                    },
                ],
                anchor_a: Some(to_f32_3(centroid)),
                anchor_b: None,
                entities,
            }
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let diam = 2.0 * radius;
            let world_origin = place.apply(origin);
            let world_axis = transform_dir(place, axis);
            MeasureReport {
                kind: "face".to_owned(),
                primary_label: "Diameter".to_owned(),
                primary_value: Some(diam),
                formatted: format!("Ø{diam:.3} {unit}"),
                unit: unit.to_owned(),
                details: vec![
                    MeasureDetail {
                        label: "Radius".to_owned(),
                        value: format!("{radius:.3} {unit}"),
                    },
                    MeasureDetail {
                        label: "Axis".to_owned(),
                        value: format!(
                            "({:.2}, {:.2}, {:.2})",
                            world_axis.x, world_axis.y, world_axis.z
                        ),
                    },
                ],
                anchor_a: Some(to_f32_3(world_origin)),
                anchor_b: None,
                entities,
            }
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let half_angle = slope.abs().atan().to_degrees();
            let world_apex = place.apply(apex);
            let world_axis = transform_dir(place, axis);
            MeasureReport {
                kind: "face".to_owned(),
                primary_label: "Half-angle".to_owned(),
                primary_value: Some(half_angle),
                formatted: format!("{half_angle:.2}°"),
                unit: unit.to_owned(),
                details: vec![
                    MeasureDetail {
                        label: "Slope".to_owned(),
                        value: format!("{:.4}", slope.abs()),
                    },
                    MeasureDetail {
                        label: "Axis".to_owned(),
                        value: format!(
                            "({:.2}, {:.2}, {:.2})",
                            world_axis.x, world_axis.y, world_axis.z
                        ),
                    },
                ],
                anchor_a: Some(to_f32_3(world_apex)),
                anchor_b: None,
                entities,
            }
        }
        SurfaceDef::Sphere { centre, radius } => {
            let diam = 2.0 * radius;
            let world_centre = place.apply(centre);
            MeasureReport {
                kind: "face".to_owned(),
                primary_label: "Diameter".to_owned(),
                primary_value: Some(diam),
                formatted: format!("Ø{diam:.3} {unit}"),
                unit: unit.to_owned(),
                details: vec![MeasureDetail {
                    label: "Radius".to_owned(),
                    value: format!("{radius:.3} {unit}"),
                }],
                anchor_a: Some(to_f32_3(world_centre)),
                anchor_b: None,
                entities,
            }
        }
        SurfaceDef::Torus {
            centre,
            major_radius,
            minor_radius,
            ..
        } => {
            let world_centre = place.apply(centre);
            MeasureReport {
                kind: "face".to_owned(),
                primary_label: "Major radius".to_owned(),
                primary_value: Some(major_radius),
                formatted: format!("R{major_radius:.3} {unit}"),
                unit: unit.to_owned(),
                details: vec![MeasureDetail {
                    label: "Minor radius".to_owned(),
                    value: format!("{minor_radius:.3} {unit}"),
                }],
                anchor_a: Some(to_f32_3(world_centre)),
                anchor_b: None,
                entities,
            }
        }
        SurfaceDef::Extrusion { .. }
        | SurfaceDef::Revolution { .. }
        | SurfaceDef::Nurbs(_)
        | SurfaceDef::Offset { .. } => {
            let anchor = place.apply(face_anchor_local(body, face, surface));
            MeasureReport {
                kind: "face".to_owned(),
                primary_label: "Surface".to_owned(),
                primary_value: None,
                formatted: match surface {
                    SurfaceDef::Nurbs(_) => "free-form".to_owned(),
                    SurfaceDef::Revolution { .. } => "revolved".to_owned(),
                    SurfaceDef::Offset { .. } => "offset".to_owned(),
                    _ => "extruded".to_owned(),
                },
                unit: unit.to_owned(),
                details: Vec::new(),
                anchor_a: Some(to_f32_3(anchor)),
                anchor_b: None,
                entities,
            }
        }
    }
}

fn measure_pair(
    a: &PlacedGeom,
    b: &PlacedGeom,
    unit: &str,
    entities: Vec<String>,
) -> MeasureReport {
    match (a, b) {
        (
            PlacedGeom::Plane {
                centroid: c1,
                normal: n1,
            },
            PlacedGeom::Plane {
                centroid: c2,
                normal: n2,
            },
        ) => {
            let cross_len = n1.cross(*n2).length();
            let dot = n1.dot(*n2).clamp(-1.0, 1.0);
            let angle = dot.acos().to_degrees();
            if cross_len < 1e-5 {
                let signed = (*c2 - *c1).dot(*n1);
                let dist = signed.abs();
                let anchor_b = *c1 + *n1 * signed;
                MeasureReport {
                    kind: "pair".to_owned(),
                    primary_label: "Parallel distance".to_owned(),
                    primary_value: Some(dist),
                    formatted: format!("{dist:.3} {unit}"),
                    unit: unit.to_owned(),
                    details: vec![
                        MeasureDetail {
                            label: "Angle".to_owned(),
                            value: format!("{angle:.2}°"),
                        },
                        MeasureDetail {
                            label: "Centres".to_owned(),
                            value: format!("{:.3} {unit}", c1.distance(*c2)),
                        },
                    ],
                    anchor_a: Some(to_f32_3(*c1)),
                    anchor_b: Some(to_f32_3(anchor_b)),
                    entities,
                }
            } else {
                let dihedral = (180.0 - angle).min(angle);
                let mut details = vec![
                    MeasureDetail {
                        label: "Supplement".to_owned(),
                        value: format!("{:.2}°", 180.0 - dihedral),
                    },
                    MeasureDetail {
                        label: "Centres".to_owned(),
                        value: format!("{:.3} {unit}", c1.distance(*c2)),
                    },
                ];
                details.extend(delta_details(*c1, *c2, unit));
                MeasureReport {
                    kind: "pair".to_owned(),
                    primary_label: "Dihedral angle".to_owned(),
                    primary_value: Some(dihedral),
                    formatted: format!("{dihedral:.2}°"),
                    unit: unit.to_owned(),
                    details,
                    anchor_a: Some(to_f32_3(*c1)),
                    anchor_b: Some(to_f32_3(*c2)),
                    entities,
                }
            }
        }
        (
            PlacedGeom::Cylinder {
                origin: o1,
                axis: a1,
                radius: r1,
            },
            PlacedGeom::Cylinder {
                origin: o2,
                axis: a2,
                radius: r2,
            },
        ) => {
            let (p1, p2) = closest_points_lines(*o1, *a1, *o2, *a2);
            let dist = p1.distance(p2);
            let angle = a1.dot(*a2).abs().clamp(0.0, 1.0).acos().to_degrees();
            MeasureReport {
                kind: "pair".to_owned(),
                primary_label: "Axis distance".to_owned(),
                primary_value: Some(dist),
                formatted: format!("{dist:.3} {unit}"),
                unit: unit.to_owned(),
                details: vec![
                    MeasureDetail {
                        label: "Axis angle".to_owned(),
                        value: format!("{angle:.2}°"),
                    },
                    MeasureDetail {
                        label: "Min wall".to_owned(),
                        value: format!("{:.3} {unit}", (dist - r1 - r2).max(0.0)),
                    },
                    MeasureDetail {
                        label: "Radii".to_owned(),
                        value: format!("R{r1:.2}, R{r2:.2}"),
                    },
                ],
                anchor_a: Some(to_f32_3(p1)),
                anchor_b: Some(to_f32_3(p2)),
                entities,
            }
        }
        (
            PlacedGeom::Plane { centroid, normal },
            PlacedGeom::Cylinder {
                origin,
                axis,
                radius,
            },
        )
        | (
            PlacedGeom::Cylinder {
                origin,
                axis,
                radius,
            },
            PlacedGeom::Plane { centroid, normal },
        ) => {
            let par = axis.dot(*normal).abs();
            if par < 1e-5 {
                let t = (*centroid - *origin).dot(*axis);
                let p_axis = *origin + *axis * t;
                let signed = (*centroid - p_axis).dot(*normal);
                let dist = signed.abs();
                let p_plane = p_axis + *normal * signed;
                MeasureReport {
                    kind: "pair".to_owned(),
                    primary_label: "Axis to plane".to_owned(),
                    primary_value: Some(dist),
                    formatted: format!("{dist:.3} {unit}"),
                    unit: unit.to_owned(),
                    details: vec![
                        MeasureDetail {
                            label: "Wall gap".to_owned(),
                            value: format!("{:.3} {unit}", (dist - radius).max(0.0)),
                        },
                        MeasureDetail {
                            label: "Radius".to_owned(),
                            value: format!("{radius:.3} {unit}"),
                        },
                    ],
                    anchor_a: Some(to_f32_3(p_axis)),
                    anchor_b: Some(to_f32_3(p_plane)),
                    entities,
                }
            } else {
                let inc = par.clamp(0.0, 1.0).asin().to_degrees();
                MeasureReport {
                    kind: "pair".to_owned(),
                    primary_label: "Axis angle".to_owned(),
                    primary_value: Some(inc),
                    formatted: format!("{inc:.2}°"),
                    unit: unit.to_owned(),
                    details: vec![MeasureDetail {
                        label: "Centres".to_owned(),
                        value: format!("{:.3} {unit}", origin.distance(*centroid)),
                    }],
                    anchor_a: Some(to_f32_3(*origin)),
                    anchor_b: Some(to_f32_3(*centroid)),
                    entities,
                }
            }
        }
        (PlacedGeom::Line { a: p1, b: q1 }, PlacedGeom::Line { a: p2, b: q2 }) => {
            let (c1, c2) = closest_points_segments(*p1, *q1, *p2, *q2);
            let dist = c1.distance(c2);
            let angle = match ((*q1 - *p1).normalized(), (*q2 - *p2).normalized()) {
                (Some(d1), Some(d2)) => d1.dot(d2).abs().clamp(0.0, 1.0).acos().to_degrees(),
                _ => 0.0,
            };
            let mut details = vec![MeasureDetail {
                label: "Angle".to_owned(),
                value: format!("{angle:.2}°"),
            }];
            details.extend(delta_details(c1, c2, unit));
            MeasureReport {
                kind: "pair".to_owned(),
                primary_label: "Min distance".to_owned(),
                primary_value: Some(dist),
                formatted: format!("{dist:.3} {unit}"),
                unit: unit.to_owned(),
                details,
                anchor_a: Some(to_f32_3(c1)),
                anchor_b: Some(to_f32_3(c2)),
                entities,
            }
        }
        (
            PlacedGeom::Circle {
                centre: c1,
                radius: r1,
                ..
            },
            PlacedGeom::Circle {
                centre: c2,
                radius: r2,
                ..
            },
        ) => {
            let dist = c1.distance(*c2);
            let mut details = vec![MeasureDetail {
                label: "Radii".to_owned(),
                value: format!("R{r1:.2}, R{r2:.2}"),
            }];
            details.extend(delta_details(*c1, *c2, unit));
            MeasureReport {
                kind: "pair".to_owned(),
                primary_label: "Centre distance".to_owned(),
                primary_value: Some(dist),
                formatted: format!("{dist:.3} {unit}"),
                unit: unit.to_owned(),
                details,
                anchor_a: Some(to_f32_3(*c1)),
                anchor_b: Some(to_f32_3(*c2)),
                entities,
            }
        }
        _ => {
            let pa = a.anchor();
            let pb = b.anchor();
            let dist = pa.distance(pb);
            MeasureReport {
                kind: "pair".to_owned(),
                primary_label: "Centre distance".to_owned(),
                primary_value: Some(dist),
                formatted: format!("{dist:.3} {unit}"),
                unit: unit.to_owned(),
                details: delta_details(pa, pb, unit),
                anchor_a: Some(to_f32_3(pa)),
                anchor_b: Some(to_f32_3(pb)),
                entities,
            }
        }
    }
}

fn empty_measure(unit: &str, entities: Vec<String>) -> MeasureReport {
    MeasureReport {
        kind: "none".to_owned(),
        primary_label: "Measure".to_owned(),
        primary_value: None,
        formatted: "Select 1 or 2 faces or edges".to_owned(),
        unit: unit.to_owned(),
        details: Vec::new(),
        anchor_a: None,
        anchor_b: None,
        entities,
    }
}

/// Measure the active viewport selection using placed exact B-Rep geometry.
pub fn measure_selection(session: &Session) -> MeasureReport {
    let unit = session.unit().as_str();
    let picks = session.view().selection().picks();
    let entities: Vec<String> = picks
        .iter()
        .map(|pick| {
            let kind = match pick.kind {
                PickKind::Face => "face",
                PickKind::Edge => "edge",
            };
            format!("{}/{kind}/{}", pick.entity, pick.index)
        })
        .collect();

    match picks {
        [] => empty_measure(unit, entities),
        [pick] => match pick.kind {
            PickKind::Edge => measure_single_edge(session, pick, unit, entities),
            PickKind::Face => measure_single_face(session, pick, unit, entities),
        },
        [first, second] => {
            if let (Some(a), Some(b)) = (
                resolve_pick_geom(session, first),
                resolve_pick_geom(session, second),
            ) {
                measure_pair(&a, &b, unit, entities)
            } else {
                empty_measure(unit, entities)
            }
        }
        many => {
            let faces = many
                .iter()
                .filter(|pick| pick.kind == PickKind::Face)
                .count();
            let edges = many.len() - faces;
            MeasureReport {
                kind: "selection".to_owned(),
                primary_label: "Selected".to_owned(),
                primary_value: Some(many.len() as f64),
                formatted: format!("{} entities", many.len()),
                unit: unit.to_owned(),
                details: vec![
                    MeasureDetail {
                        label: "Faces".to_owned(),
                        value: faces.to_string(),
                    },
                    MeasureDetail {
                        label: "Edges".to_owned(),
                        value: edges.to_string(),
                    },
                ],
                anchor_a: None,
                anchor_b: None,
                entities,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(entity: &str, kind: PickKind, index: usize) -> Pick {
        Pick {
            entity: cadio_viewer::EntityId::new(entity),
            kind,
            index,
            depth: 0.0,
        }
    }

    #[test]
    fn measures_line_edge_circle_rim_planar_face_and_parallel_faces() {
        let mut session = Session::new();
        let box1 = session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("box1")
            .id
            .clone();
        session.cut_hole(&box1, 3.0).expect("hole");

        let body = session.features()[0].body.clone().expect("body");
        let line_idx = body
            .edges
            .iter()
            .position(|edge| {
                matches!(
                    body.curve(edge.curve),
                    Some(CurveDef::Line { length, .. }) if (*length - 20.0).abs() < 1e-6
                )
            })
            .expect("20 mm edge");
        session
            .view_mut()
            .selection_mut()
            .hover(Some(pick(&box1, PickKind::Edge, line_idx)));
        session.view_mut().selection_mut().click(false);
        let line_report = measure_selection(&session);
        assert_eq!(line_report.kind, "edge");
        assert!((line_report.primary_value.unwrap() - 20.0).abs() < 1e-6);
        assert!(line_report.anchor_a.is_some() && line_report.anchor_b.is_some());

        let circle_idx = body
            .edges
            .iter()
            .position(|edge| {
                matches!(
                    body.curve(edge.curve),
                    Some(CurveDef::Circle { radius, .. }) if (*radius - 3.0).abs() < 1e-6
                )
            })
            .expect("r=3 hole rim");
        session
            .view_mut()
            .selection_mut()
            .hover(Some(pick(&box1, PickKind::Edge, circle_idx)));
        session.view_mut().selection_mut().click(false);
        let circle_report = measure_selection(&session);
        assert_eq!(circle_report.primary_label, "Diameter");
        assert!((circle_report.primary_value.unwrap() - 6.0).abs() < 1e-6);

        // Two opposite planar faces 10 mm apart (z = -5 and z = +5).
        let planes: Vec<usize> = body.shells[0]
            .faces
            .iter()
            .enumerate()
            .filter_map(|(idx, face)| match body.surface(face.surface) {
                Some(SurfaceDef::Plane { normal, .. }) if normal.z.abs() > 0.9 => Some(idx),
                _ => None,
            })
            .collect();
        assert_eq!(planes.len(), 2);

        session
            .view_mut()
            .selection_mut()
            .hover(Some(pick(&box1, PickKind::Face, planes[0])));
        session.view_mut().selection_mut().click(false);
        let area_report = measure_selection(&session);
        assert_eq!(area_report.primary_label, "Area");
        let expected_area = 200.0 - std::f64::consts::PI * 9.0;
        assert!(
            (area_report.primary_value.unwrap() - expected_area).abs() < 1e-6,
            "holed cap area: got {:?}, expected {expected_area}",
            area_report.primary_value
        );

        session
            .view_mut()
            .selection_mut()
            .hover(Some(pick(&box1, PickKind::Face, planes[1])));
        session.view_mut().selection_mut().click(true);
        let pair_report = measure_selection(&session);
        assert_eq!(pair_report.primary_label, "Parallel distance");
        assert!((pair_report.primary_value.unwrap() - 10.0).abs() < 1e-6);
        assert!(pair_report.anchor_a.is_some() && pair_report.anchor_b.is_some());
    }

    #[test]
    fn planar_face_normal_and_pair_distance_honour_body_placement() {
        let mut session = Session::new();
        let f1 = session
            .create_body(10.0, 10.0, 2.0, 2.0, None, None)
            .expect("box1")
            .id
            .clone();
        let f2 = session
            .create_body(10.0, 10.0, 2.0, 2.0, None, None)
            .expect("box2")
            .id
            .clone();
        // Move f2 so it sits 50 mm above origin in Z and rotated 90 deg spin about Z.
        session
            .place_feature(&f2, Placement::from_degrees(0.0, 0.0, 50.0, 90.0, 0.0, 0.0))
            .expect("place f2");

        // Find bottom/top Z planes on f1 and f2.
        let top_idx = |session: &Session, id: &str| {
            let body = session
                .features()
                .iter()
                .find(|f| f.id == id)
                .unwrap()
                .body
                .as_ref()
                .unwrap();
            body.shells[0]
                .faces
                .iter()
                .enumerate()
                .find_map(|(i, face)| match body.surface(face.surface) {
                    Some(SurfaceDef::Plane { normal, origin })
                        if (match face.sense {
                            Sense::Forward => *normal,
                            Sense::Reversed => *normal * -1.0,
                        })
                        .z > 0.9
                            && origin.z > 0.0 =>
                    {
                        Some(i)
                    }
                    _ => None,
                })
                .expect("top face")
        };
        let i1 = top_idx(&session, &f1);
        let i2 = top_idx(&session, &f2);
        let frame2 = selected_planar_face(&session, Some((&f2, i2))).expect("placed face");
        assert!((frame2.centroid.z - 52.0).abs() < 1e-6);
        assert!((frame2.normal.z - 1.0).abs() < 1e-6);

        session
            .view_mut()
            .selection_mut()
            .hover(Some(pick(&f1, PickKind::Face, i1)));
        session.view_mut().selection_mut().click(false);
        session
            .view_mut()
            .selection_mut()
            .hover(Some(pick(&f2, PickKind::Face, i2)));
        session.view_mut().selection_mut().click(true);
        let dist_report = measure_selection(&session);
        assert_eq!(dist_report.primary_label, "Parallel distance");
        assert!((dist_report.primary_value.unwrap() - 50.0).abs() < 1e-6);
    }

    #[test]
    fn selected_planar_face_target_classifies_cardinal_faces_and_refuses_tilted() {
        let mut session = Session::new();
        assert_eq!(selected_planar_face_target(&session).unwrap(), None);

        let f1 = session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("box")
            .id
            .clone();
        session.cut_hole(&f1, 3.0).expect("hole");

        let body = session.features()[0].body.as_ref().unwrap().clone();
        let bore_idx = body.shells[0]
            .faces
            .iter()
            .enumerate()
            .find_map(|(i, f)| {
                matches!(body.surface(f.surface), Some(SurfaceDef::Cylinder { .. })).then_some(i)
            })
            .expect("cylinder bore");
        session
            .view_mut()
            .selection_mut()
            .hover(Some(pick(&f1, PickKind::Face, bore_idx)));
        session.view_mut().selection_mut().click(false);
        assert_eq!(
            selected_planar_face_target(&session).unwrap(),
            None,
            "non-planar face returns None"
        );

        let mut seen_planes = Vec::new();
        for (idx, face) in body.shells[0].faces.iter().enumerate() {
            if !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. })) {
                continue;
            }
            session
                .view_mut()
                .selection_mut()
                .hover(Some(pick(&f1, PickKind::Face, idx)));
            session.view_mut().selection_mut().click(false);
            let target = selected_planar_face_target(&session)
                .expect("cardinal face")
                .expect("planar host");
            seen_planes.push((
                target.plane_name,
                target.face_offset.round() as i64,
                target.outward_sign.round() as i64,
            ));
        }
        assert!(seen_planes.contains(&("xy", 5, 1)));
        assert!(seen_planes.contains(&("xy", -5, -1)));
        assert!(seen_planes.contains(&("xz", 5, 1)));
        assert!(seen_planes.contains(&("xz", -5, -1)));
        assert!(seen_planes.contains(&("yz", 10, 1)));
        assert!(seen_planes.contains(&("yz", -10, -1)));

        // Tilted body: +Z face tilted 35 degrees -> contextual refusal.
        session
            .place_feature(&f1, Placement::from_degrees(0.0, 0.0, 0.0, 0.0, 35.0, 0.0))
            .expect("tilt f1");
        let z_idx = body.shells[0]
            .faces
            .iter()
            .enumerate()
            .find_map(|(i, f)| match body.surface(f.surface) {
                Some(SurfaceDef::Plane { normal, .. }) if normal.z.abs() > 0.9 => Some(i),
                _ => None,
            })
            .expect("z face");
        session
            .view_mut()
            .selection_mut()
            .hover(Some(pick(&f1, PickKind::Face, z_idx)));
        session.view_mut().selection_mut().click(false);
        let err = selected_planar_face_target(&session).unwrap_err();
        assert!(err.contains("XY, XZ, or YZ"), "{err}");
    }
    #[test]
    fn create_profile_with_at_offset_builds_flush_without_lateral_shift() {
        let mut session = Session::new();
        session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("base box");
        let boss = session
            .create_profile(
                crate::session::DrawnProfile {
                    points: vec![[-4.0, -2.0], [4.0, -2.0], [4.0, 2.0], [-4.0, 2.0]],
                    arcs: Vec::new(),
                    dimensions: Vec::new(),
                    projections: Vec::new(),
                    holes: Vec::new(),
                    width: 0.0,
                    height: 0.0,
                    plane: Some("xy".to_owned()),
                    below: 5.0,
                    above: 5.0,
                    at: 10.0,
                },
                None,
            )
            .expect("flush boss");
        assert_eq!(boss.placement, Placement::default());
        let tris = cadio_kernel::tessellate(
            boss.body.as_ref().unwrap(),
            cadio_model::Tolerance::default(),
        )
        .expect("tessellate");
        let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut min_z, mut max_z) = (f64::INFINITY, f64::NEG_INFINITY);
        for t in &tris {
            for p in [t.a, t.b, t.c] {
                min_x = min_x.min(p.x);
                max_x = max_x.max(p.x);
                min_z = min_z.min(p.z);
                max_z = max_z.max(p.z);
            }
        }
        assert!((min_x - (-4.0)).abs() < 1e-6);
        assert!((max_x - 4.0).abs() < 1e-6);
        assert!((min_z - 5.0).abs() < 1e-6);
        assert!((max_z - 15.0).abs() < 1e-6);
    }
}
