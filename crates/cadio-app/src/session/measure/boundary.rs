//! Curves of an evaluated face in document coordinates.
use super::*;

/// World-space curve boundary extracted from an evaluated B-Rep face loop.
#[cfg_attr(
    not(feature = "nsh-workbench"),
    allow(
        dead_code,
        reason = "headless projection validates the face; the sketch editor consumes the curves"
    )
)]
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
