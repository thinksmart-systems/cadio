//! Deterministic cut-length and end-treatment measurement for structural members.

use std::collections::BTreeMap;

use cadio_model::{Body, BodyKind, EntityId, Face, Sense, SurfaceDef, Tolerance, Vector3};

use crate::classify::sample_interior_point;
use crate::error::KernelError;
use crate::surface_eval::SurfaceEval;
use crate::tessellate::tessellate_faces;

use super::{CutMemberMeasurement, EndTreatment};

/// Angular threshold below which a planar end face is classified as `EndTreatment::Square`.
const SQUARE_ANGLE_TOL_DEG: f64 = 0.5;

/// Measure the cut length and classify both end treatments of a structural member along `spine_dir`.
///
/// Uses per-face tessellated vertices and B-Rep vertices projected onto the normalized `spine_dir`
/// so curved/coped ends report exact overall cut length rather than vertex-only bounds.
pub fn measure_cut_member(
    body: &Body,
    spine_dir: Vector3,
    tolerance: Tolerance,
) -> Result<CutMemberMeasurement, KernelError> {
    if body.kind != BodyKind::Solid || body.shells.iter().all(|s| s.faces.is_empty()) {
        return Err(KernelError::Degenerate {
            what: "measure_cut_member requires a non-empty solid body",
        });
    }
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "tolerance must be finite and positive",
        });
    }
    let axis = spine_dir.normalized().ok_or(KernelError::Degenerate {
        what: "spine_dir must be finite and non-zero",
    })?;

    // Collect per-face projection ranges along `axis` from both tessellation and B-Rep vertices.
    let mut face_ranges: BTreeMap<EntityId, (f64, f64)> = BTreeMap::new();
    let mut global_min = f64::INFINITY;
    let mut global_max = f64::NEG_INFINITY;

    let tagged = tessellate_faces(body, tolerance)?;
    for (face_id, tris) in &tagged {
        for tri in tris {
            for pt in [tri.a, tri.b, tri.c] {
                let p = Vector3::from(pt).dot(axis);
                global_min = global_min.min(p);
                global_max = global_max.max(p);
                face_ranges
                    .entry(*face_id)
                    .and_modify(|(lo, hi)| {
                        *lo = lo.min(p);
                        *hi = hi.max(p);
                    })
                    .or_insert((p, p));
            }
        }
    }

    // Also include exact B-Rep vertex projections in case any vertex sits slightly beyond a chord.
    let vertex_map: BTreeMap<EntityId, cadio_model::Point3> =
        body.vertices.iter().map(|v| (v.id, v.point)).collect();
    let edge_map: BTreeMap<EntityId, [EntityId; 2]> =
        body.edges.iter().map(|e| (e.id, e.vertices)).collect();

    for shell in &body.shells {
        for face in &shell.faces {
            for lp in &face.loops {
                for coedge in &lp.coedges {
                    if let Some(&[s_id, e_id]) = edge_map.get(&coedge.edge) {
                        for v_id in [s_id, e_id] {
                            if let Some(&pt) = vertex_map.get(&v_id) {
                                let p = Vector3::from(pt).dot(axis);
                                global_min = global_min.min(p);
                                global_max = global_max.max(p);
                                face_ranges
                                    .entry(face.id)
                                    .and_modify(|(lo, hi)| {
                                        *lo = lo.min(p);
                                        *hi = hi.max(p);
                                    })
                                    .or_insert((p, p));
                            }
                        }
                    }
                }
            }
        }
    }

    if !global_min.is_finite() || !global_max.is_finite() {
        return Err(KernelError::Degenerate {
            what: "member has no finite geometry along spine_dir",
        });
    }
    let cut_length_mm = global_max - global_min;
    if cut_length_mm <= tolerance.linear() {
        return Err(KernelError::Degenerate {
            what: "member has zero length along spine_dir",
        });
    }

    let end_band = (tolerance.linear() * 100.0).max(1e-3);
    let start_treatment = classify_end(
        body,
        &face_ranges,
        axis,
        axis * -1.0,
        global_min,
        true,
        end_band,
        tolerance,
    );
    let end_treatment = classify_end(
        body,
        &face_ranges,
        axis,
        axis,
        global_max,
        false,
        end_band,
        tolerance,
    );

    Ok(CutMemberMeasurement {
        cut_length_mm,
        min_proj_mm: global_min,
        max_proj_mm: global_max,
        start_treatment,
        end_treatment,
    })
}

#[allow(clippy::too_many_arguments)]
fn classify_end(
    body: &Body,
    face_ranges: &BTreeMap<EntityId, (f64, f64)>,
    spine_axis: Vector3,
    outward_dir: Vector3,
    extremum: f64,
    is_min_end: bool,
    end_band: f64,
    tolerance: Tolerance,
) -> EndTreatment {
    let mut curved_candidates: Vec<(&Face, f64, cadio_model::Point3)> = Vec::new();
    let mut planar_candidates: Vec<(Vector3, f64)> = Vec::new();

    for shell in &body.shells {
        for face in &shell.faces {
            let Some(&(f_min, f_max)) = face_ranges.get(&face.id) else {
                continue;
            };
            let touches_end = if is_min_end {
                f_min <= extremum + end_band
            } else {
                f_max >= extremum - end_band
            };
            if !touches_end {
                continue;
            }
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            let Some((outward_n, sample_pt)) =
                face_outward_normal_and_point(body, face, surface, tolerance)
            else {
                continue;
            };
            let alignment = outward_n.dot(outward_dir);
            if alignment <= tolerance.angular().sin() {
                continue;
            }
            match surface {
                SurfaceDef::Plane { .. } => {
                    planar_candidates.push((outward_n, alignment));
                }
                _ => {
                    curved_candidates.push((face, alignment, sample_pt));
                }
            }
        }
    }

    // Curved saddle cope takes precedence when a curved face bounds the end.
    if let Some((face, _, sample_pt)) = curved_candidates
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        && let Some(surface) = body.surface(face.surface)
    {
        return classify_curved_cope(surface, sample_pt, spine_axis, outward_dir);
    }

    if let Some((normal, alignment)) = planar_candidates
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
    {
        let angle_deg = alignment.clamp(-1.0, 1.0).acos().to_degrees();
        if angle_deg <= SQUARE_ANGLE_TOL_DEG {
            return EndTreatment::Square;
        }
        return EndTreatment::Miter {
            angle_deg,
            normal: [
                clean_zero(normal.x),
                clean_zero(normal.y),
                clean_zero(normal.z),
            ],
        };
    }

    EndTreatment::Square
}

fn classify_curved_cope(
    surface: &SurfaceDef,
    sample_pt: cadio_model::Point3,
    spine_axis: Vector3,
    outward_dir: Vector3,
) -> EndTreatment {
    match surface {
        SurfaceDef::Cylinder { axis, radius, .. } => {
            let cyl_axis = axis.normalized().unwrap_or(outward_dir);
            let canonical = canonicalize_axis(cyl_axis);
            let angle_deg = spine_axis
                .dot(canonical)
                .abs()
                .clamp(0.0, 1.0)
                .acos()
                .to_degrees();
            EndTreatment::Cope {
                target_radius_mm: *radius,
                intersection_angle_deg: angle_deg,
                axis: [
                    clean_zero(canonical.x),
                    clean_zero(canonical.y),
                    clean_zero(canonical.z),
                ],
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            minor_radius,
            ..
        } => {
            let tor_axis = axis.normalized().unwrap_or(outward_dir);
            // Derive the torus tube's local centerline tangent at the joint:
            // project radial vector from torus centre to the joint into the equatorial plane,
            // then cross with the torus symmetry axis.
            let radial_raw = Vector3::from(sample_pt) - Vector3::from(*centre);
            let radial = radial_raw - tor_axis * radial_raw.dot(tor_axis);
            let local_tangent = tor_axis.cross(radial).normalized().unwrap_or(tor_axis);
            let canonical = canonicalize_axis(local_tangent);
            let angle_deg = spine_axis
                .dot(canonical)
                .abs()
                .clamp(0.0, 1.0)
                .acos()
                .to_degrees();
            EndTreatment::Cope {
                target_radius_mm: *minor_radius,
                intersection_angle_deg: angle_deg,
                axis: [
                    clean_zero(canonical.x),
                    clean_zero(canonical.y),
                    clean_zero(canonical.z),
                ],
            }
        }
        SurfaceDef::Sphere { radius, .. } => EndTreatment::Cope {
            target_radius_mm: *radius,
            intersection_angle_deg: 90.0,
            axis: [
                clean_zero(outward_dir.x),
                clean_zero(outward_dir.y),
                clean_zero(outward_dir.z),
            ],
        },
        _ => EndTreatment::Cope {
            target_radius_mm: 0.0,
            intersection_angle_deg: 90.0,
            axis: [
                clean_zero(outward_dir.x),
                clean_zero(outward_dir.y),
                clean_zero(outward_dir.z),
            ],
        },
    }
}

fn face_outward_normal_and_point(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<(Vector3, cadio_model::Point3)> {
    let (raw, pt) = match surface {
        SurfaceDef::Plane { origin, normal } => (normal.normalized()?, *origin),
        _ => {
            let (pt, (u, v)) = sample_interior_point(body, face, tolerance)?;
            (surface.eval(u, v).normal.normalized()?, pt)
        }
    };
    let n = match face.sense {
        Sense::Forward => raw,
        Sense::Reversed => raw * -1.0,
    };
    Some((n, pt))
}

fn canonicalize_axis(v: Vector3) -> Vector3 {
    let flip = if v.x.abs() > 1e-9 {
        v.x < 0.0
    } else if v.y.abs() > 1e-9 {
        v.y < 0.0
    } else {
        v.z < 0.0
    };
    if flip { v * -1.0 } else { v }
}

fn clean_zero(v: f64) -> f64 {
    if v.abs() < 1e-12 { 0.0 } else { v }
}
