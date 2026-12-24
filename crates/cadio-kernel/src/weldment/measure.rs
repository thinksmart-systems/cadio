//! Deterministic cut-length and end-treatment measurement for structural members.

use std::collections::BTreeMap;

use cadio_model::commands::WeldMemberParams;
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
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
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
                target_origin: Some([
                    clean_zero(origin.x),
                    clean_zero(origin.y),
                    clean_zero(origin.z),
                ]),
                target_torus_major_radius_mm: None,
                target_torus_normal: None,
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let tor_axis = axis.normalized().unwrap_or(outward_dir);
            let canonical_tor_axis = canonicalize_axis(tor_axis);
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
            let tube_center = radial
                .normalized()
                .map(|r_dir| Vector3::from(*centre) + r_dir * *major_radius)
                .unwrap_or_else(|| Vector3::from(*centre));
            EndTreatment::Cope {
                target_radius_mm: *minor_radius,
                intersection_angle_deg: angle_deg,
                axis: [
                    clean_zero(canonical.x),
                    clean_zero(canonical.y),
                    clean_zero(canonical.z),
                ],
                target_origin: Some([
                    clean_zero(tube_center.x),
                    clean_zero(tube_center.y),
                    clean_zero(tube_center.z),
                ]),
                target_torus_major_radius_mm: Some(*major_radius),
                target_torus_normal: Some([
                    clean_zero(canonical_tor_axis.x),
                    clean_zero(canonical_tor_axis.y),
                    clean_zero(canonical_tor_axis.z),
                ]),
            }
        }
        SurfaceDef::Sphere { centre, radius } => EndTreatment::Cope {
            target_radius_mm: *radius,
            intersection_angle_deg: 90.0,
            axis: [
                clean_zero(outward_dir.x),
                clean_zero(outward_dir.y),
                clean_zero(outward_dir.z),
            ],
            target_origin: Some([
                clean_zero(centre.x),
                clean_zero(centre.y),
                clean_zero(centre.z),
            ]),
            target_torus_major_radius_mm: None,
            target_torus_normal: None,
        },
        _ => EndTreatment::Cope {
            target_radius_mm: 0.0,
            intersection_angle_deg: 90.0,
            axis: [
                clean_zero(outward_dir.x),
                clean_zero(outward_dir.y),
                clean_zero(outward_dir.z),
            ],
            target_origin: None,
            target_torus_major_radius_mm: None,
            target_torus_normal: None,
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

/// Check whether the 2D cross-section of `params` is invariant under `(x, y) -> (sx * x, sy * y)`.
pub fn profile_preserves_transform(params: &WeldMemberParams, sx: f64, sy: f64) -> bool {
    if params.circle_radius.is_some() {
        return true;
    }
    if (sx - 1.0).abs() < 1e-12 && (sy - 1.0).abs() < 1e-12 {
        return true;
    }
    let pts = &params.points;
    if pts.is_empty() {
        return false;
    }
    let match_pt = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) <= 1e-4;
    if !pts
        .iter()
        .all(|&p| pts.iter().any(|&q| match_pt([sx * p[0], sy * p[1]], q)))
    {
        return false;
    }
    for arc in &params.arcs {
        let p0 = pts[arc.after];
        let p1 = pts[(arc.after + 1) % pts.len()];
        let tp = [sx * arc.through[0], sy * arc.through[1]];
        let q0 = [sx * p0[0], sy * p0[1]];
        let q1 = [sx * p1[0], sy * p1[1]];
        let found = params.arcs.iter().any(|other| {
            let op0 = pts[other.after];
            let op1 = pts[(other.after + 1) % pts.len()];
            match_pt(other.through, tp)
                && ((match_pt(op0, q0) && match_pt(op1, q1))
                    || (match_pt(op0, q1) && match_pt(op1, q0)))
        });
        if !found {
            return false;
        }
    }
    for hole in &params.holes {
        let found = params.holes.iter().any(|other| {
            other.len() == hole.len()
                && hole
                    .iter()
                    .all(|&p| other.iter().any(|&q| match_pt([sx * p[0], sy * p[1]], q)))
        });
        if !found {
            return false;
        }
    }
    true
}

/// Canonicalize the pair of end treatments under consistent whole-piece rigid symmetries (`D_2`:
/// identity, 180° roll about spine, and 180° end-for-end flips about `u` and `v`), restricted to
/// transforms that actually preserve the member's cross-section geometry.
#[allow(clippy::too_many_arguments)]
pub fn canonicalize_cut_treatments(
    params: &WeldMemberParams,
    start: &EndTreatment,
    end: &EndTreatment,
    butt_start: bool,
    butt_end: bool,
    u_axis: Vector3,
    v_axis: Vector3,
    spine_axis: Vector3,
) -> (String, String) {
    const SYMMETRIES: [(f64, f64, bool); 4] = [
        (1.0, 1.0, false),
        (-1.0, -1.0, false),
        (-1.0, 1.0, true),
        (1.0, -1.0, true),
    ];

    let member_origin = Vector3::new(params.start[0], params.start[1], params.start[2]);
    SYMMETRIES
        .into_iter()
        .filter(|&(su, sv, _)| profile_preserves_transform(params, su, sv))
        .map(|(su, sv, swap)| {
            let ss = if swap { -1.0 } else { 1.0 };
            let (first, first_butt, second, second_butt) = if swap {
                (end, butt_end, start, butt_start)
            } else {
                (start, butt_start, end, butt_end)
            };
            let s_fmt = format_end_treatment_signed(
                first,
                first_butt,
                member_origin,
                u_axis,
                v_axis,
                spine_axis,
                su,
                sv,
                ss,
            );
            let e_fmt = format_end_treatment_signed(
                second,
                second_butt,
                member_origin,
                u_axis,
                v_axis,
                spine_axis,
                su,
                sv,
                ss,
            );
            (s_fmt, e_fmt)
        })
        .min()
        .unwrap_or_else(|| ("square".to_owned(), "square".to_owned()))
}

#[allow(clippy::too_many_arguments)]
fn format_end_treatment_signed(
    treatment: &EndTreatment,
    is_butt_hint: bool,
    member_origin: Vector3,
    u_axis: Vector3,
    v_axis: Vector3,
    spine_axis: Vector3,
    su: f64,
    sv: f64,
    ss: f64,
) -> String {
    match treatment {
        EndTreatment::Square => {
            if is_butt_hint {
                "butt".to_owned()
            } else {
                "square".to_owned()
            }
        }
        EndTreatment::Butt => "butt".to_owned(),
        EndTreatment::Miter { angle_deg, normal } => {
            let n = Vector3::new(normal[0], normal[1], normal[2]);
            let nu = round_hundredths_clean(n.dot(u_axis) * su);
            let nv = round_hundredths_clean(n.dot(v_axis) * sv);
            format!(
                "miter({:.1}deg, u={:.2}, v={:.2})",
                round_tenths(*angle_deg),
                nu,
                nv
            )
        }
        EndTreatment::Cope {
            target_radius_mm,
            intersection_angle_deg,
            axis,
            target_origin,
            target_torus_major_radius_mm,
            target_torus_normal,
        } => {
            let a = Vector3::new(axis[0], axis[1], axis[2]);
            let mut au = round_hundredths_clean(a.dot(u_axis) * su);
            let mut av = round_hundredths_clean(a.dot(v_axis) * sv);
            let mut as_ = round_hundredths_clean(a.dot(spine_axis) * ss);
            let flip = if au.abs() > 1e-9 {
                au < 0.0
            } else if av.abs() > 1e-9 {
                av < 0.0
            } else {
                as_ < 0.0
            };
            if flip {
                au = round_hundredths_clean(-au);
                av = round_hundredths_clean(-av);
                as_ = round_hundredths_clean(-as_);
            }
            let (off_u, off_v) = if let Some(orig) = target_origin {
                let d = Vector3::new(orig[0], orig[1], orig[2]) - member_origin;
                let w = spine_axis.cross(a);
                let perp = if let Some(w_unit) = w.normalized() {
                    w_unit * d.dot(w_unit)
                } else {
                    d - spine_axis * d.dot(spine_axis)
                };
                (
                    round_tenths_clean(perp.dot(u_axis) * su),
                    round_tenths_clean(perp.dot(v_axis) * sv),
                )
            } else {
                (0.0, 0.0)
            };
            let torus_suffix = if let Some(rmaj) = target_torus_major_radius_mm {
                if let Some(tn) = target_torus_normal {
                    let tvec = Vector3::new(tn[0], tn[1], tn[2]);
                    let mut tu = round_hundredths_clean(tvec.dot(u_axis) * su);
                    let mut tv = round_hundredths_clean(tvec.dot(v_axis) * sv);
                    let mut ts = round_hundredths_clean(tvec.dot(spine_axis) * ss);
                    let tflip = if tu.abs() > 1e-9 {
                        tu < 0.0
                    } else if tv.abs() > 1e-9 {
                        tv < 0.0
                    } else {
                        ts < 0.0
                    };
                    if tflip {
                        tu = round_hundredths_clean(-tu);
                        tv = round_hundredths_clean(-tv);
                        ts = round_hundredths_clean(-ts);
                    }
                    format!(
                        ", torR{:.1}mm, torN=[{:.2},{:.2},{:.2}]",
                        round_tenths(*rmaj),
                        tu,
                        tv,
                        ts
                    )
                } else {
                    format!(", torR{:.1}mm", round_tenths(*rmaj))
                }
            } else {
                String::new()
            };
            format!(
                "cope(R{:.1}mm, {:.1}deg, [{:.2},{:.2},{:.2}], off=[{:.1},{:.1}]{})",
                round_tenths(*target_radius_mm),
                round_tenths(*intersection_angle_deg),
                au,
                av,
                as_,
                off_u,
                off_v,
                torus_suffix
            )
        }
    }
}

fn round_hundredths_clean(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

fn round_tenths(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round_tenths_clean(v: f64) -> f64 {
    let r = round_tenths(v);
    if r.abs() < 1e-9 { 0.0 } else { r }
}
