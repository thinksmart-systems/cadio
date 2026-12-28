//! Independent geometric evidence measurements for Blend Lab candidates:
//! - exact analytic + sampled NURBS radius bounds,
//! - seam G0/G1/G2 continuity via `fairing::measure_body_face_continuity`,
//! - pre/post topology events, disappearing-flat & shared-seam detection,
//! - protected-interface & minimum-wall checks,
//! - canonical K0 body digests for deterministic replay equality,
//! - separate shape review summaries.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, CurveDef, EntityId, Face, Point3, Sense, SurfaceDef, Tolerance, TopologyChange,
    TopologyJournal, Vector3,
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
fn is_contact_seam_edge(
    body: &Body,
    blend_face: &Face,
    adj_face: &Face,
    edge_id: EntityId,
) -> bool {
    let Some(blend_surf) = body.surface(blend_face.surface) else {
        return false;
    };
    let Some(adj_surf) = body.surface(adj_face.surface) else {
        return false;
    };
    let Some(edge) = body.edge(edge_id) else {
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
        SurfaceDef::Nurbs(_) => {
            // On a NURBS ribbon, check midpoint normal angle against the adjacent face:
            // end-cap planar walls meet the ribbon roughly perpendicularly (~90 deg), whereas
            // contact rails are nearly tangent (<< 45 deg).
            let mid = curve.point_at(0.5);
            let tol = body.tolerance.linear().max(1e-5);
            let na = blend_surf
                .closest_point(mid, blend_face.domain, tol)
                .and_then(|uv| {
                    let n = blend_surf.eval(uv.u, uv.v).normal;
                    let n = match blend_face.sense {
                        Sense::Forward => n,
                        Sense::Reversed => n * -1.0,
                    };
                    n.normalized()
                });
            let nb = adj_surf
                .closest_point(mid, adj_face.domain, tol)
                .and_then(|uv| {
                    let n = adj_surf.eval(uv.u, uv.v).normal;
                    let n = match adj_face.sense {
                        Sense::Forward => n,
                        Sense::Reversed => n * -1.0,
                    };
                    n.normalized()
                });
            if let (Some(a), Some(b)) = (na, nb) {
                a.dot(b).clamp(-1.0, 1.0).acos().to_degrees() < 45.0
            } else {
                false
            }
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
                if !is_contact_seam_edge(blended, blend_face, adj_face, coedge.edge) {
                    continue;
                }
                visited_pairs.insert(pair);

                if let Ok(report) =
                    measure_body_face_continuity(blended, blend_face, blended, adj_face, stations)
                {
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
    // Quantize to 1e-11 mm (sub-picometre) and normalize -0.0 -> +0.0 for cross-run stability.
    let q = if v.is_finite() {
        let rounded = (v * 1e11).round();
        if rounded == 0.0 { 0i64 } else { rounded as i64 }
    } else {
        i64::MIN
    };
    buf.extend_from_slice(&q.to_le_bytes());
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

/// Deterministic K0 SHA-256 digest of a [`Body`], optionally including `EntityId`s.
pub fn canonical_body_digest(body: &Body, include_identities: bool) -> String {
    let mut buf = Vec::with_capacity(4096);
    let kind_byte: u8 = match body.kind {
        BodyKind::Solid => 1,
        BodyKind::Sheet => 2,
        BodyKind::Wire => 3,
        BodyKind::NonManifold => 4,
    };
    buf.push(kind_byte);
    if include_identities {
        buf.extend_from_slice(&body.id.value().to_le_bytes());
    }

    buf.extend_from_slice(&(body.vertices.len() as u64).to_le_bytes());
    for v in &body.vertices {
        if include_identities {
            buf.extend_from_slice(&v.id.value().to_le_bytes());
        }
        push_pt3(&mut buf, v.point);
    }

    buf.extend_from_slice(&(body.edges.len() as u64).to_le_bytes());
    for e in &body.edges {
        if include_identities {
            buf.extend_from_slice(&e.id.value().to_le_bytes());
            buf.extend_from_slice(&e.vertices[0].value().to_le_bytes());
            buf.extend_from_slice(&e.vertices[1].value().to_le_bytes());
        }
        if let Some(c) = body.curve(e.curve) {
            push_pt3(&mut buf, c.point_at(0.0));
            push_pt3(&mut buf, c.point_at(0.5));
            push_pt3(&mut buf, c.point_at(1.0));
        }
    }

    buf.extend_from_slice(&(body.shells.len() as u64).to_le_bytes());
    for s in &body.shells {
        buf.extend_from_slice(&(s.faces.len() as u64).to_le_bytes());
        for f in &s.faces {
            if include_identities {
                buf.extend_from_slice(&f.id.value().to_le_bytes());
            }
            buf.push(u8::from(f.sense == Sense::Forward));
            if let Some(surf) = body.surface(f.surface) {
                match surf {
                    SurfaceDef::Plane { origin, normal } => {
                        buf.push(1);
                        push_pt3(&mut buf, *origin);
                        push_vec3(&mut buf, *normal);
                    }
                    SurfaceDef::Cylinder {
                        origin,
                        axis,
                        radius,
                    } => {
                        buf.push(2);
                        push_pt3(&mut buf, *origin);
                        push_vec3(&mut buf, *axis);
                        push_f64(&mut buf, *radius);
                    }
                    SurfaceDef::Torus {
                        centre,
                        axis,
                        major_radius,
                        minor_radius,
                    } => {
                        buf.push(3);
                        push_pt3(&mut buf, *centre);
                        push_vec3(&mut buf, *axis);
                        push_f64(&mut buf, *major_radius);
                        push_f64(&mut buf, *minor_radius);
                    }
                    SurfaceDef::Sphere { centre, radius } => {
                        buf.push(4);
                        push_pt3(&mut buf, *centre);
                        push_f64(&mut buf, *radius);
                    }
                    SurfaceDef::Nurbs(ns) => {
                        buf.push(5);
                        buf.extend_from_slice(&(ns.degree_u as u32).to_le_bytes());
                        buf.extend_from_slice(&(ns.degree_v as u32).to_le_bytes());
                        for row in &ns.control {
                            for pt in row {
                                push_pt3(&mut buf, *pt);
                            }
                        }
                        for row in &ns.weights {
                            for w in row {
                                push_f64(&mut buf, *w);
                            }
                        }
                    }
                    _ => {
                        buf.push(9);
                    }
                }
            }
            buf.extend_from_slice(&(f.loops.len() as u64).to_le_bytes());
            for l in &f.loops {
                buf.extend_from_slice(&(l.coedges.len() as u64).to_le_bytes());
                for c in &l.coedges {
                    if include_identities {
                        buf.extend_from_slice(&c.edge.value().to_le_bytes());
                    }
                    buf.push(u8::from(c.sense == Sense::Forward));
                }
            }
        }
    }

    sha256_hex(&buf)
}
