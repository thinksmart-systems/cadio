//! Independent geometric evidence measurements for Blend Lab candidates:
//! - exact analytic + sampled NURBS radius bounds,
//! - seam G0/G1/G2 continuity via `fairing::measure_body_face_continuity`,
//! - pre/post topology events, disappearing-flat & shared-seam detection,
//! - protected-interface & minimum-wall checks,
//! - canonical K0 body digests for deterministic replay equality,
//! - separate shape review summaries.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, EntityId, Face, PCurve, Point2, Point3, Sense, SolidBoundary,
    SurfaceDef, Tolerance, TopologyChange, TopologyJournal, Vector2, Vector3,
};

use crate::blend_lab::housing::{ProtectedInterfaces, check_protected_interfaces};
use crate::blend_lab::{ContinuityEvidence, ShapeReviewSummary, TopologyEventEvidence, sha256_hex};
use crate::fairing::{AchievedContinuity, measure_body_face_continuity};
use crate::pcurve;
use crate::surface_eval::SurfaceEval;
use crate::wall::min_wall;

/// Measured radius bounds across newly created blend faces.
#[derive(Clone, Debug, PartialEq)]
pub struct RadiusMeasurement {
    pub curved_faces: usize,
    pub min_mm: f64,
    pub max_mm: f64,
    pub sampled: bool,
    pub sample_count: usize,
}

fn circumradius(a: Point3, b: Point3, c: Point3) -> f64 {
    let (x, y, z) = (a.distance(b), b.distance(c), c.distance(a));
    let h = (x + y + z) * 0.5;
    let area_sq = h * (h - x) * (h - y) * (h - z);
    if area_sq <= 0.0 {
        return f64::NAN;
    }
    x * y * z / (4.0 * area_sq.sqrt())
}

/// Identify faces that were newly minted by a blend (curved faces absent from `stock`).
pub fn newly_created_blend_face_ids(
    stock: &Body,
    blended: &Body,
    journal: &TopologyJournal,
) -> BTreeSet<u64> {
    let stock_faces: BTreeSet<u64> = stock
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| f.id.value())
        .collect();
    let mut created_in_journal: BTreeSet<u64> = BTreeSet::new();
    for ch in journal.changes() {
        match ch {
            TopologyChange::Created { id } => {
                created_in_journal.insert(id.value());
            }
            TopologyChange::Split { into, .. } => {
                for id in into {
                    created_in_journal.insert(id.value());
                }
            }
            _ => {}
        }
    }

    let mut out = BTreeSet::new();
    for face in blended.shells.iter().flat_map(|s| &s.faces) {
        let is_curved = blended
            .surface(face.surface)
            .is_some_and(|s| !matches!(s, SurfaceDef::Plane { .. }));
        if !is_curved {
            continue;
        }
        let id = face.id.value();
        if !stock_faces.contains(&id) || created_in_journal.contains(&id) {
            out.insert(id);
        }
    }
    out
}

/// Measure delivered radii across newly created curved blend faces.
///
/// Analytic cylinders and tori are read directly (`sampled = false`). NURBS blend ribbons sample
/// five longitudinal stations and three circumcircles per station (`sampled = true`, 15 samples
/// per NURBS face).
pub fn measure_blend_radii(
    stock: &Body,
    blended: &Body,
    journal: &TopologyJournal,
) -> Option<RadiusMeasurement> {
    let new_ids = newly_created_blend_face_ids(stock, blended, journal);
    let mut sampled = false;
    let mut sample_count = 0usize;
    let mut samples = Vec::new();
    let mut count = 0usize;

    for face in blended.shells.iter().flat_map(|s| &s.faces) {
        if !new_ids.contains(&face.id.value()) {
            continue;
        }
        let surface = blended.surface(face.surface)?;
        match surface {
            SurfaceDef::Plane { .. } => continue,
            SurfaceDef::Cylinder { radius, .. } => {
                samples.push(*radius);
                sample_count += 1;
            }
            SurfaceDef::Torus { minor_radius, .. } => {
                samples.push(*minor_radius);
                sample_count += 1;
            }
            SurfaceDef::Sphere { radius, .. } => {
                samples.push(*radius);
                sample_count += 1;
            }
            SurfaceDef::Nurbs(_) => {
                sampled = true;
                for u in [0.1, 0.3, 0.5, 0.7, 0.9] {
                    let at = |v| pcurve::point_at(surface, (u, v));
                    for mid in [0.25, 0.5, 0.75] {
                        let r = circumradius(at(mid - 0.15)?, at(mid)?, at(mid + 0.15)?);
                        samples.push(r);
                        sample_count += 1;
                    }
                }
            }
            _ => return None,
        }
        count += 1;
    }

    if samples.is_empty() || samples.iter().any(|r| !r.is_finite()) {
        return None;
    }
    let min_mm = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let max_mm = samples.into_iter().fold(0.0_f64, f64::max);
    Some(RadiusMeasurement {
        curved_faces: count,
        min_mm,
        max_mm,
        sampled,
        sample_count,
    })
}

/// Determine whether a shared edge between a blend face and an adjacent face is a contact seam
/// (tangent rail / blend-to-blend seam) rather than a transverse cross-section end cap.
///
/// Classification relies strictly on topology and blend-ribbon parameterization — never on
/// normal continuity — so a defective contact rail with a large G1 discontinuity is always
/// retained and measured.
fn is_contact_seam_edge(
    body: &Body,
    blend_face: &Face,
    coedge: &Coedge,
    adj_is_new_blend: bool,
) -> bool {
    let Some(blend_surf) = body.surface(blend_face.surface) else {
        return false;
    };
    let Some(edge) = body.edge(coedge.edge) else {
        return false;
    };
    let Some(curve) = body.curve(edge.curve) else {
        return false;
    };

    match blend_surf {
        SurfaceDef::Cylinder { axis, .. } => {
            // Contact seam of a cylindrical fillet runs parallel to the cylinder axis;
            // an end-cap arc lies perpendicular to the axis.
            let Some(au) = axis.normalized() else {
                return false;
            };
            match curve {
                CurveDef::Line { .. } => {
                    let dir = (curve.point_at(1.0) - curve.point_at(0.0)).normalized();
                    dir.is_some_and(|d| d.dot(au).abs() > 0.8)
                }
                _ => false,
            }
        }
        SurfaceDef::Torus { axis, .. } => {
            // Contact rails of a torus rim fillet are circles whose normal is parallel to torus axis.
            let Some(au) = axis.normalized() else {
                return false;
            };
            match curve {
                CurveDef::Circle { normal, .. } => {
                    normal.normalized().is_some_and(|n| n.dot(au).abs() > 0.8)
                }
                _ => false,
            }
        }
        SurfaceDef::Nurbs(ns) => {
            // 1. Any edge shared with another newly created blend face is always a blend-to-blend seam.
            if adj_is_new_blend {
                return true;
            }
            // 2. On Cadio NURBS blend ribbons, `u` runs along the spine/contact rails (`v = v_min`
            //    or `v = v_max`) and `v` runs across the cross-section arc (`u = u_min` or `u = u_max`
            //    are transverse end caps). Exclude only constant-`u` end-cap boundaries meeting
            //    non-blend faces; retain all contact rails regardless of normal discontinuity.
            let (u0, u1, v0, v1) = if let Some(dom) = blend_face.domain {
                (dom.u0, dom.u1, dom.v0, dom.v1)
            } else if ns.knots_u.len() > ns.degree_u && ns.knots_v.len() > ns.degree_v {
                (
                    ns.knots_u[ns.degree_u],
                    ns.knots_u[ns.knots_u.len() - ns.degree_u - 1],
                    ns.knots_v[ns.degree_v],
                    ns.knots_v[ns.knots_v.len() - ns.degree_v - 1],
                )
            } else {
                (0.0, 1.0, 0.0, 1.0)
            };
            let u_len = (u1 - u0).abs();
            let v_len = (v1 - v0).abs();
            if u_len <= 1e-12 || v_len <= 1e-12 {
                return true;
            }
            let tol = body.tolerance.linear().max(1e-5);
            let mut u_min = f64::INFINITY;
            let mut u_max = f64::NEG_INFINITY;
            let mut v_min = f64::INFINITY;
            let mut v_max = f64::NEG_INFINITY;
            let mut count = 0usize;
            for t in [0.1, 0.3, 0.5, 0.7, 0.9] {
                let uv_opt = coedge.pcurve_at(t).map(|p| (p.x, p.y)).or_else(|| {
                    blend_surf
                        .closest_point(curve.point_at(t), blend_face.domain, tol)
                        .map(|uv| (uv.u, uv.v))
                });
                if let Some((u, v)) = uv_opt {
                    let un = (u - u0) / u_len;
                    let vn = (v - v0) / v_len;
                    u_min = u_min.min(un);
                    u_max = u_max.max(un);
                    v_min = v_min.min(vn);
                    v_max = v_max.max(vn);
                    count += 1;
                }
            }
            if count < 3 {
                // Fail closed: never exclude an edge whose ribbon parameterization is unresolved.
                return true;
            }
            let u_span = u_max - u_min;
            let v_span = v_max - v_min;
            let u_mid = 0.5 * (u_min + u_max);
            let is_transverse_end_cap =
                u_span <= 0.05 && v_span > 0.05 && (u_mid <= 0.05 || u_mid >= 0.95);
            !is_transverse_end_cap
        }
        _ => false,
    }
}

/// Independently measure G0/G1/G2 continuity along every contact seam of newly created blend faces.
pub fn measure_blend_continuity(
    stock: &Body,
    blended: &Body,
    journal: &TopologyJournal,
    stations_per_seam: usize,
) -> Option<ContinuityEvidence> {
    let new_ids = newly_created_blend_face_ids(stock, blended, journal);
    if new_ids.is_empty() {
        return None;
    }

    let index = blended.index();
    let faces_by_id: BTreeMap<u64, &Face> = blended
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| (f.id.value(), f))
        .collect();

    let mut visited_pairs: BTreeSet<(u64, u64)> = BTreeSet::new();
    let mut seam_count = 0usize;
    let mut sample_count = 0usize;
    let mut max_g0 = 0.0_f64;
    let mut max_g1 = 0.0_f64;
    let mut max_g2: Option<f64> = None;
    let mut worst_achieved = AchievedContinuity::G3;

    let stations = stations_per_seam.max(3);

    for &blend_id in &new_ids {
        let Some(&blend_face) = faces_by_id.get(&blend_id) else {
            continue;
        };
        for coedge in blend_face.loops.iter().flat_map(|l| &l.coedges) {
            let adj_ids = index.faces_of_edge(coedge.edge);
            for &adj_eid in adj_ids {
                let adj_id = adj_eid.value();
                if adj_id == blend_id {
                    continue;
                }
                let pair = if blend_id < adj_id {
                    (blend_id, adj_id)
                } else {
                    (adj_id, blend_id)
                };
                if visited_pairs.contains(&pair) {
                    continue;
                }
                let Some(&adj_face) = faces_by_id.get(&adj_id) else {
                    continue;
                };
                if !is_contact_seam_edge(blended, blend_face, coedge, new_ids.contains(&adj_id)) {
                    continue;
                }
                visited_pairs.insert(pair);

                let Ok(report) =
                    measure_body_face_continuity(blended, blend_face, blended, adj_face, stations)
                else {
                    // Fail closed: any identified contact seam that cannot be measured leaves
                    // continuity evidence incomplete rather than certifying only the remaining seams.
                    return None;
                };
                seam_count += 1;
                sample_count += report.sample_count;
                max_g0 = max_g0.max(report.max_position_gap);
                max_g1 = max_g1.max(report.max_g1_angle_deg);
                if report.max_g2_rel_curvature_err.is_finite() {
                    max_g2 = Some(max_g2.map_or(report.max_g2_rel_curvature_err, |m| {
                        m.max(report.max_g2_rel_curvature_err)
                    }));
                }
                if report.achieved_order < worst_achieved {
                    worst_achieved = report.achieved_order;
                }
            }
        }
    }

    if seam_count == 0 {
        return None;
    }

    Some(ContinuityEvidence {
        seam_count,
        sample_count,
        g0_max_gap_mm: max_g0,
        g1_max_angle_deg: max_g1,
        g2_max_rel_curvature_jump: max_g2,
        achieved: worst_achieved.as_str().to_string(),
    })
}

/// Extract topology events, disappearing-flat / shared-seam markers, protected-interface checks,
/// and minimum wall thickness comparing `stock` against `blended`.
pub fn extract_topology_events(
    stock: &Body,
    blended: &Body,
    journal: &TopologyJournal,
    protected: Option<&ProtectedInterfaces>,
    tol: Tolerance,
) -> TopologyEventEvidence {
    let stock_plane_faces: BTreeSet<u64> = stock
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| matches!(stock.surface(f.surface), Some(SurfaceDef::Plane { .. })))
        .map(|f| f.id.value())
        .collect();
    let blended_face_ids: BTreeSet<u64> = blended
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .map(|f| f.id.value())
        .collect();

    let mut created_entities = 0usize;
    let mut deleted_entities = 0usize;
    let mut split_events = 0usize;
    let mut merged_events = 0usize;
    for ch in journal.changes() {
        match ch {
            TopologyChange::Created { .. } => created_entities += 1,
            TopologyChange::Deleted { .. } => deleted_entities += 1,
            TopologyChange::Split { .. } => split_events += 1,
            TopologyChange::Merged { .. } => merged_events += 1,
        }
    }

    // A disappearing flat occurs when at least one planar face present in `stock` was retired.
    let flat_consumed = stock_plane_faces
        .iter()
        .any(|fid| !blended_face_ids.contains(fid));

    // Detect whether two distinct newly-created curved blend faces directly share a seam edge.
    let new_blend_ids = newly_created_blend_face_ids(stock, blended, journal);
    let index = blended.index();
    let mut shared_seam_created = false;
    for edge in &blended.edges {
        let faces = index.faces_of_edge(edge.id);
        if faces.len() == 2
            && faces[0] != faces[1]
            && new_blend_ids.contains(&faces[0].value())
            && new_blend_ids.contains(&faces[1].value())
        {
            shared_seam_created = true;
            break;
        }
    }

    let prot = protected.map(|spec| check_protected_interfaces(blended, spec, tol));
    let wall_mm = min_wall(blended, tol)
        .ok()
        .map(|w| w.thickness)
        .filter(|t| t.is_finite());

    TopologyEventEvidence {
        faces_before: stock.face_count(),
        faces_after: blended.face_count(),
        edges_before: stock.edges.len(),
        edges_after: blended.edges.len(),
        vertices_before: stock.vertices.len(),
        vertices_after: blended.vertices.len(),
        created_entities,
        deleted_entities,
        split_events,
        merged_events,
        flat_consumed,
        shared_seam_created,
        protected_mounting_dev_mm: prot.as_ref().and_then(|p| p.mounting_dev_mm),
        protected_mounting_area_err_mm2: prot.as_ref().and_then(|p| p.mounting_area_err_mm2),
        protected_bore_dev_mm: prot.as_ref().and_then(|p| p.bore_dev_mm),
        protected_bore_span_ok: prot.as_ref().and_then(|p| p.bore_span_ok),
        min_wall_mm: wall_mm,
    }
}

/// Build a separate post-hard-check shape review record (never mixed into hard pass/fail).
pub fn build_shape_review(
    stock: &Body,
    blended: &Body,
    journal: &TopologyJournal,
    continuity: Option<&ContinuityEvidence>,
    section_station_samples: BTreeMap<String, Vec<[f64; 3]>>,
) -> ShapeReviewSummary {
    let new_ids = newly_created_blend_face_ids(stock, blended, journal);
    let mut k_min = f64::INFINITY;
    let mut k_max = 0.0_f64;

    if let Some(rm) = measure_blend_radii(stock, blended, journal) {
        if rm.max_mm > 0.0 {
            k_min = k_min.min(1.0 / rm.max_mm);
        }
        if rm.min_mm > 0.0 {
            k_max = k_max.max(1.0 / rm.min_mm);
        }
    }

    ShapeReviewSummary {
        human_review_required: true,
        curved_face_count: new_ids.len(),
        section_curvature_min: k_min.is_finite().then_some(k_min),
        section_curvature_max: (k_max > 0.0 && k_max.is_finite()).then_some(k_max),
        highlight_angle_max_deg: continuity.map(|c| c.g1_max_angle_deg),
        section_station_samples,
    }
}

fn push_f64(buf: &mut Vec<u8>, v: f64) {
    // Normalize -0.0 -> +0.0 and NaN to a single canonical bit pattern while preserving
    // exact IEEE-754 bit-for-bit equality for all finite numbers and infinities.
    let bits = if v == 0.0 {
        0.0_f64.to_bits()
    } else if v.is_nan() {
        f64::NAN.to_bits()
    } else {
        v.to_bits()
    };
    buf.extend_from_slice(&bits.to_le_bytes());
}

fn push_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_pt2(buf: &mut Vec<u8>, p: Point2) {
    push_f64(buf, p.x);
    push_f64(buf, p.y);
}

fn push_vec2(buf: &mut Vec<u8>, v: Vector2) {
    push_f64(buf, v.x);
    push_f64(buf, v.y);
}

fn push_pt3(buf: &mut Vec<u8>, p: Point3) {
    push_f64(buf, p.x);
    push_f64(buf, p.y);
    push_f64(buf, p.z);
}

fn push_vec3(buf: &mut Vec<u8>, v: Vector3) {
    push_f64(buf, v.x);
    push_f64(buf, v.y);
    push_f64(buf, v.z);
}

fn push_tolerance(buf: &mut Vec<u8>, tol: Tolerance) {
    push_f64(buf, tol.linear());
    push_f64(buf, tol.angular());
    push_f64(buf, tol.resolution());
}

fn push_curve(buf: &mut Vec<u8>, curve: &CurveDef) {
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            buf.push(1);
            push_pt3(buf, *origin);
            push_vec3(buf, *direction);
            push_f64(buf, *length);
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            buf.push(2);
            push_pt3(buf, *centre);
            push_vec3(buf, *normal);
            push_f64(buf, *radius);
            push_f64(buf, *start);
            push_f64(buf, *span);
        }
        CurveDef::Nurbs(nc) => {
            buf.push(3);
            push_u64(buf, nc.degree as u64);
            push_u64(buf, nc.control.len() as u64);
            for pt in &nc.control {
                push_pt3(buf, *pt);
            }
            push_u64(buf, nc.weights.len() as u64);
            for w in &nc.weights {
                push_f64(buf, *w);
            }
            push_u64(buf, nc.knots.len() as u64);
            for k in &nc.knots {
                push_f64(buf, *k);
            }
        }
        CurveDef::CylinderSeam {
            first_origin,
            first_axis,
            second_origin,
            second_axis,
            radius,
            branch,
            start,
            span,
        } => {
            buf.push(4);
            push_pt3(buf, *first_origin);
            push_vec3(buf, *first_axis);
            push_pt3(buf, *second_origin);
            push_vec3(buf, *second_axis);
            push_f64(buf, *radius);
            buf.push(u8::from(*branch));
            push_f64(buf, *start);
            push_f64(buf, *span);
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            buf.push(5);
            push_pt3(buf, *centre);
            push_vec3(buf, *normal);
            push_vec3(buf, *x_axis);
            push_f64(buf, *major);
            push_f64(buf, *minor);
            push_f64(buf, *start);
            push_f64(buf, *span);
        }
    }
}

fn push_pcurve(buf: &mut Vec<u8>, pcurve: &PCurve) {
    match pcurve {
        PCurve::Line2 { from, to } => {
            buf.push(1);
            push_pt2(buf, *from);
            push_pt2(buf, *to);
        }
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => {
            buf.push(2);
            push_pt2(buf, *centre);
            push_f64(buf, *radius);
            push_f64(buf, *start);
            push_f64(buf, *span);
        }
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            buf.push(3);
            push_pt2(buf, *centre);
            push_vec2(buf, *x_axis);
            push_f64(buf, *major);
            push_f64(buf, *minor);
            push_f64(buf, *start);
            push_f64(buf, *span);
        }
        PCurve::Nurbs2(nc) => {
            buf.push(4);
            push_u64(buf, nc.degree as u64);
            push_u64(buf, nc.control.len() as u64);
            for pt in &nc.control {
                push_pt2(buf, *pt);
            }
            push_u64(buf, nc.weights.len() as u64);
            for w in &nc.weights {
                push_f64(buf, *w);
            }
            push_u64(buf, nc.knots.len() as u64);
            for k in &nc.knots {
                push_f64(buf, *k);
            }
        }
    }
}

fn push_surface(buf: &mut Vec<u8>, surf: &SurfaceDef) {
    match surf {
        SurfaceDef::Plane { origin, normal } => {
            buf.push(1);
            push_pt3(buf, *origin);
            push_vec3(buf, *normal);
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            buf.push(2);
            push_pt3(buf, *origin);
            push_vec3(buf, *axis);
            push_f64(buf, *radius);
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            buf.push(3);
            push_pt3(buf, *apex);
            push_vec3(buf, *axis);
            push_f64(buf, *slope);
        }
        SurfaceDef::Sphere { centre, radius } => {
            buf.push(4);
            push_pt3(buf, *centre);
            push_f64(buf, *radius);
        }
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => {
            buf.push(5);
            push_curve(buf, generator);
            push_vec3(buf, *direction);
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            buf.push(6);
            push_pt3(buf, *centre);
            push_vec3(buf, *axis);
            push_f64(buf, *major_radius);
            push_f64(buf, *minor_radius);
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            buf.push(7);
            push_pt3(buf, *axis_origin);
            push_vec3(buf, *axis_dir);
            push_curve(buf, generator);
        }
        SurfaceDef::Nurbs(ns) => {
            buf.push(8);
            push_u64(buf, ns.degree_u as u64);
            push_u64(buf, ns.degree_v as u64);
            push_u64(buf, ns.control.len() as u64);
            for row in &ns.control {
                push_u64(buf, row.len() as u64);
                for pt in row {
                    push_pt3(buf, *pt);
                }
            }
            push_u64(buf, ns.weights.len() as u64);
            for row in &ns.weights {
                push_u64(buf, row.len() as u64);
                for w in row {
                    push_f64(buf, *w);
                }
            }
            push_u64(buf, ns.knots_u.len() as u64);
            for k in &ns.knots_u {
                push_f64(buf, *k);
            }
            push_u64(buf, ns.knots_v.len() as u64);
            for k in &ns.knots_v {
                push_f64(buf, *k);
            }
        }
        SurfaceDef::Offset { base, distance } => {
            buf.push(9);
            push_surface(buf, base);
            push_f64(buf, *distance);
        }
    }
}

/// Deterministic K0 SHA-256 digest of a [`Body`], serializing complete geometry,
/// knot vectors, face domains, loop metadata, coedge pcurves, and tolerances
/// (optionally including raw `EntityId`s).
pub fn canonical_body_digest(body: &Body, include_identities: bool) -> String {
    let mut buf = Vec::with_capacity(8192);
    let kind_byte: u8 = match body.kind {
        BodyKind::Solid => 1,
        BodyKind::Sheet => 2,
        BodyKind::Wire => 3,
        BodyKind::NonManifold => 4,
    };
    buf.push(kind_byte);
    push_tolerance(&mut buf, body.tolerance);
    if include_identities {
        push_u64(&mut buf, body.id.value());
    }
    match &body.sweep {
        None => buf.push(0),
        Some(sw) => {
            buf.push(1);
            push_pt3(&mut buf, sw.plane.origin);
            push_vec3(&mut buf, sw.plane.normal);
            push_vec3(&mut buf, sw.plane.x_axis);
            push_f64(&mut buf, sw.below);
            push_f64(&mut buf, sw.above);
        }
    }

    let mut vertex_pos: BTreeMap<EntityId, u64> = BTreeMap::new();
    push_u64(&mut buf, body.vertices.len() as u64);
    for (idx, v) in body.vertices.iter().enumerate() {
        vertex_pos.insert(v.id, idx as u64);
        if include_identities {
            push_u64(&mut buf, v.id.value());
        }
        push_pt3(&mut buf, v.point);
        push_tolerance(&mut buf, v.tolerance);
    }

    let mut edge_pos: BTreeMap<EntityId, u64> = BTreeMap::new();
    push_u64(&mut buf, body.edges.len() as u64);
    for (idx, e) in body.edges.iter().enumerate() {
        edge_pos.insert(e.id, idx as u64);
        if include_identities {
            push_u64(&mut buf, e.id.value());
            push_u64(&mut buf, e.vertices[0].value());
            push_u64(&mut buf, e.vertices[1].value());
        }
        for vid in e.vertices {
            match vertex_pos.get(&vid) {
                Some(&pos) => {
                    buf.push(1);
                    push_u64(&mut buf, pos);
                }
                None => buf.push(0),
            }
        }
        push_tolerance(&mut buf, e.tolerance);
        match body.curve(e.curve) {
            Some(c) => {
                buf.push(1);
                push_curve(&mut buf, c);
            }
            None => buf.push(0),
        }
    }

    push_u64(&mut buf, body.shells.len() as u64);
    for s in &body.shells {
        match s.boundary {
            None => buf.push(0),
            Some(SolidBoundary::Outer(id)) => {
                buf.push(1);
                if include_identities {
                    push_u64(&mut buf, id.value());
                }
            }
            Some(SolidBoundary::Void(id)) => {
                buf.push(2);
                if include_identities {
                    push_u64(&mut buf, id.value());
                }
            }
        }
        push_u64(&mut buf, s.faces.len() as u64);
        for f in &s.faces {
            if include_identities {
                push_u64(&mut buf, f.id.value());
            }
            buf.push(u8::from(f.sense == Sense::Forward));
            push_tolerance(&mut buf, f.tolerance);
            match f.domain {
                None => buf.push(0),
                Some(dom) => {
                    buf.push(1);
                    push_f64(&mut buf, dom.u0);
                    push_f64(&mut buf, dom.u1);
                    push_f64(&mut buf, dom.v0);
                    push_f64(&mut buf, dom.v1);
                }
            }
            match body.surface(f.surface) {
                Some(surf) => {
                    buf.push(1);
                    push_surface(&mut buf, surf);
                }
                None => buf.push(0),
            }
            push_u64(&mut buf, f.loops.len() as u64);
            for l in &f.loops {
                buf.push(u8::from(l.internal));
                match l.split {
                    None => buf.push(0),
                    Some(split_idx) => {
                        buf.push(1);
                        push_u64(&mut buf, split_idx as u64);
                    }
                }
                push_u64(&mut buf, l.coedges.len() as u64);
                for c in &l.coedges {
                    if include_identities {
                        push_u64(&mut buf, c.edge.value());
                    }
                    match edge_pos.get(&c.edge) {
                        Some(&pos) => {
                            buf.push(1);
                            push_u64(&mut buf, pos);
                        }
                        None => buf.push(0),
                    }
                    buf.push(u8::from(c.sense == Sense::Forward));
                    match &c.pcurve {
                        None => buf.push(0),
                        Some(pc) => {
                            buf.push(1);
                            push_pcurve(&mut buf, pc);
                        }
                    }
                }
            }
        }
    }

    sha256_hex(&buf)
}
