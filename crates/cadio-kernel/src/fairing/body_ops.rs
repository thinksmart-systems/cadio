//! Body-level Class-A surface continuity matching, boundary propagation, and read-only face-pair
//! continuity diagnostics on B-Rep [`Body`] instances.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, CurveDef, EntityId, Face, FairingBoundaryConstraint, NurbsCurve, NurbsSurface, Point3,
    Sense, SurfaceBoundarySide, SurfaceContinuityOrder, SurfaceDef, Vector3,
};

use crate::error::KernelError;
use crate::nurbs_ops::{
    elevate_curve_degree, elevate_surface_degree_v, insert_curve_knot, insert_surface_knot_v,
};
use crate::surface_eval::SurfaceEval;

use super::continuity::{
    AchievedContinuity, G0_GAP_THRESHOLD, G1_ANGLE_THRESHOLD_DEG, G2_ABS_CURVATURE_FLOOR,
    G2_REL_CURVATURE_THRESHOLD, G3_ABS_DERIVATIVE_FLOOR, G3_REL_DERIVATIVE_THRESHOLD,
    MatchReference, MatchSurfaceRequest, SurfaceMatchReport, directional_curvature_and_rate,
    find_closest_nurbs_sides, find_closest_side_to_analytic, match_surface_continuity,
    measure_surface_continuity, orient_side_to_low_u, restore_low_u_to_side, surface_def_d3,
};
use super::{is_clamped_knots, is_clamped_nurbs_surface};

/// Read-only G0/G1/G2/G3 continuity diagnostic between two B-Rep faces (on the same or different
/// bodies), automatically locating their shared edge or closest boundary side.
pub fn measure_body_face_continuity(
    body_a: &Body,
    face_a: &Face,
    body_b: &Body,
    face_b: &Face,
    samples: usize,
) -> Result<SurfaceMatchReport, KernelError> {
    if samples < 2 {
        return Err(KernelError::Degenerate {
            what: "continuity measurement requires at least 2 sample stations",
        });
    }
    let surf_a = body_a
        .surface(face_a.surface)
        .ok_or(KernelError::InvalidTopology {
            check: "face A missing surface definition",
        })?;
    let surf_b = body_b
        .surface(face_b.surface)
        .ok_or(KernelError::InvalidTopology {
            check: "face B missing surface definition",
        })?;

    // If both faces share an edge in the same body, sample directly along that shared edge.
    if std::ptr::eq(body_a, body_b)
        && let Some(shared_edge_id) = find_shared_edge(face_a, face_b)
        && let Some(edge) = body_a.edge(shared_edge_id)
        && let Some(curve) = body_a.curve(edge.curve)
    {
        return measure_along_shared_curve(
            surf_a,
            face_a.sense,
            face_a.domain,
            surf_b,
            face_b.sense,
            face_b.domain,
            curve,
            samples,
        );
    }

    // Otherwise if face A is NURBS, find the closest boundary side of A to B.
    if let SurfaceDef::Nurbs(ns_a) = surf_a {
        let (side_a, reference) = match surf_b {
            SurfaceDef::Nurbs(ns_b) => {
                let (sa, sb, _) = find_closest_nurbs_sides(ns_a, ns_b);
                (
                    sa,
                    MatchReference::Nurbs {
                        surface: (**ns_b).clone(),
                        side: sb,
                    },
                )
            }
            analytic => {
                let sa = find_closest_side_to_analytic(ns_a, analytic)?;
                (sa, MatchReference::Analytic(analytic.clone()))
            }
        };
        return measure_surface_continuity(ns_a, side_a, &reference, samples);
    }

    // Symmetric case: face A is analytic and face B is NURBS.
    if let SurfaceDef::Nurbs(ns_b) = surf_b {
        let side_b = find_closest_side_to_analytic(ns_b, surf_a)?;
        return measure_surface_continuity(
            ns_b,
            side_b,
            &MatchReference::Analytic(surf_a.clone()),
            samples,
        );
    }

    Err(KernelError::Degenerate {
        what: "continuity observation requires at least one NURBS face or a shared B-Rep edge",
    })
}

/// Match a NURBS face inside `target_body` against another face (`ref_body` + `ref_face_selector`)
/// or an explicit inline [`MatchReference`], propagating any boundary curve updates across shared
/// NURBS edges so the updated B-Rep body remains watertight and passes [`crate::validate::validate`].
#[allow(clippy::too_many_arguments)]
pub fn match_body_faces(
    target_body: &Body,
    target_face_selector: u64,
    ref_body: Option<&Body>,
    ref_face_selector: Option<u64>,
    target_side_override: Option<SurfaceBoundarySide>,
    inline_reference: Option<MatchReference>,
    order: SurfaceContinuityOrder,
    preserve_opposite: FairingBoundaryConstraint,
    c0_tolerance: f64,
) -> Result<(Body, SurfaceMatchReport), KernelError> {
    let target_faces: Vec<&Face> = target_body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .collect();
    let target_face = target_faces
        .iter()
        .copied()
        .find(|f| f.id.value() == target_face_selector)
        .or_else(|| target_faces.get(target_face_selector as usize).copied())
        .ok_or(KernelError::Degenerate {
            what: "match_surface target face not found on body",
        })?;
    let Some(SurfaceDef::Nurbs(target_ns)) = target_body.surface(target_face.surface) else {
        return Err(KernelError::Degenerate {
            what: "match_surface target face must be a NURBS surface",
        });
    };

    let (target_side, reference) = if let Some(inline_ref) = inline_reference {
        let side = match target_side_override {
            Some(s) => s,
            None => match &inline_ref {
                MatchReference::Nurbs { surface, .. } => {
                    find_closest_nurbs_sides(target_ns, surface).0
                }
                MatchReference::Analytic(def) => find_closest_side_to_analytic(target_ns, def)?,
            },
        };
        (side, inline_ref)
    } else {
        let ref_b = ref_body.unwrap_or(target_body);
        let ref_sel = ref_face_selector.ok_or(KernelError::Degenerate {
            what: "match_surface requires either reference_face or inline reference",
        })?;
        let ref_faces: Vec<&Face> = ref_b.shells.iter().flat_map(|s| s.faces.iter()).collect();
        let ref_face = ref_faces
            .iter()
            .copied()
            .find(|f| f.id.value() == ref_sel)
            .or_else(|| ref_faces.get(ref_sel as usize).copied())
            .ok_or(KernelError::Degenerate {
                what: "match_surface reference face not found on body",
            })?;
        if std::ptr::eq(target_body, ref_b) && target_face.id == ref_face.id {
            return Err(KernelError::Degenerate {
                what: "match_surface target_face and reference_face must be distinct faces",
            });
        }
        let shared_edge = if std::ptr::eq(target_body, ref_b) {
            find_shared_edge(target_face, ref_face)
        } else {
            None
        };
        if std::ptr::eq(target_body, ref_b) && shared_edge.is_none() {
            return Err(KernelError::Degenerate {
                what: "match_surface target_face and reference_face are not adjacent (no shared edge)",
            });
        }
        let ref_surf = ref_b
            .surface(ref_face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "reference face missing surface definition",
            })?;
        match ref_surf {
            SurfaceDef::Nurbs(ref_ns) => {
                let (auto_t_side, auto_r_side, _) = find_closest_nurbs_sides(target_ns, ref_ns);
                let t_side = target_side_override
                    .or_else(|| {
                        shared_edge
                            .and_then(|eid| detect_face_side_for_edge(target_face, target_ns, eid))
                    })
                    .unwrap_or(auto_t_side);
                let r_side = shared_edge
                    .and_then(|eid| detect_face_side_for_edge(ref_face, ref_ns, eid))
                    .unwrap_or(auto_r_side);
                (
                    t_side,
                    MatchReference::Nurbs {
                        surface: (**ref_ns).clone(),
                        side: r_side,
                    },
                )
            }
            analytic => {
                let t_side = target_side_override
                    .or_else(|| {
                        shared_edge
                            .and_then(|eid| detect_face_side_for_edge(target_face, target_ns, eid))
                    })
                    .unwrap_or(find_closest_side_to_analytic(target_ns, analytic)?);
                (t_side, MatchReference::Analytic(analytic.clone()))
            }
        }
    };

    let matched = match_surface_continuity(
        target_ns,
        &MatchSurfaceRequest {
            target_side,
            reference,
            order,
            preserve_opposite,
            c0_tolerance,
        },
    )?;

    let mut updated = target_body.clone();
    updated.surfaces[target_face.surface.0] = SurfaceDef::Nurbs(Box::new(matched.surface.clone()));

    // Propagate updated boundary curves of the target face onto its coedges' shared 3D curves
    // and any adjacent NURBS faces sharing those edges so the body stays watertight.
    propagate_nurbs_face_boundaries(&mut updated, target_face.id, &matched.surface)?;

    crate::validate::validate(&updated)
        .map_err(|err| KernelError::InvalidTopology { check: err.check() })?;
    Ok((updated, matched.report))
}

fn find_shared_edge(face_a: &Face, face_b: &Face) -> Option<EntityId> {
    for la in &face_a.loops {
        for ca in &la.coedges {
            for lb in &face_b.loops {
                for cb in &lb.coedges {
                    if ca.edge == cb.edge {
                        return Some(ca.edge);
                    }
                }
            }
        }
    }
    None
}

fn detect_face_side_for_edge(
    face: &Face,
    ns: &NurbsSurface,
    edge_id: EntityId,
) -> Option<SurfaceBoundarySide> {
    let ([u0, u1], [v0, v1]) = ns.domain();
    let tol = 1e-6 * ((u1 - u0).abs() + (v1 - v0).abs()).max(1.0);
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if coedge.edge == edge_id
                && let Some(pc) = &coedge.pcurve
            {
                let a = pc.point_at(0.0);
                let b = pc.point_at(1.0);
                if (a.x - u0).abs() <= tol && (b.x - u0).abs() <= tol {
                    return Some(SurfaceBoundarySide::LowU);
                }
                if (a.x - u1).abs() <= tol && (b.x - u1).abs() <= tol {
                    return Some(SurfaceBoundarySide::HighU);
                }
                if (a.y - v0).abs() <= tol && (b.y - v0).abs() <= tol {
                    return Some(SurfaceBoundarySide::LowV);
                }
                if (a.y - v1).abs() <= tol && (b.y - v1).abs() <= tol {
                    return Some(SurfaceBoundarySide::HighV);
                }
            }
        }
    }
    None
}

fn extract_side_curve(
    ns: &NurbsSurface,
    side: SurfaceBoundarySide,
) -> Result<NurbsCurve, KernelError> {
    if !is_clamped_nurbs_surface(ns) {
        return Err(KernelError::Degenerate {
            what: "extracting a NURBS boundary curve requires clamped u and v knot vectors",
        });
    }
    let nu = ns.control.len();
    let nv = ns.control[0].len();
    let (deg, ctrl, weights, knots) = match side {
        SurfaceBoundarySide::LowU => (
            ns.degree_v,
            ns.control[0].clone(),
            ns.weights[0].clone(),
            ns.knots_v.clone(),
        ),
        SurfaceBoundarySide::HighU => (
            ns.degree_v,
            ns.control[nu - 1].clone(),
            ns.weights[nu - 1].clone(),
            ns.knots_v.clone(),
        ),
        SurfaceBoundarySide::LowV => (
            ns.degree_u,
            (0..nu).map(|i| ns.control[i][0]).collect(),
            (0..nu).map(|i| ns.weights[i][0]).collect(),
            ns.knots_u.clone(),
        ),
        SurfaceBoundarySide::HighV => (
            ns.degree_u,
            (0..nu).map(|i| ns.control[i][nv - 1]).collect(),
            (0..nu).map(|i| ns.weights[i][nv - 1]).collect(),
            ns.knots_u.clone(),
        ),
    };
    NurbsCurve::new(deg, ctrl, weights, knots).map_err(|_| KernelError::Degenerate {
        what: "extracted boundary curve failed NURBS validation",
    })
}

fn set_vertex_point(body: &mut Body, vid: EntityId, pt: Point3) {
    if let Some(v) = body.vertices.iter_mut().find(|v| v.id == vid) {
        v.point = pt;
    }
}

fn conform_adjacent_nurbs_faces_for_edge(
    body: &mut Body,
    edge_id: EntityId,
    skip_face_id: EntityId,
    curve: &NurbsCurve,
) -> Result<(), KernelError> {
    let neighbor_ids: Vec<EntityId> = body
        .faces_of_edge(edge_id)
        .into_iter()
        .filter(|&fid| fid != skip_face_id)
        .collect();
    for nbr_fid in neighbor_ids {
        let Some(nbr_face) = body.face_by_id(nbr_fid.into()).cloned() else {
            continue;
        };
        let Some(SurfaceDef::Nurbs(nbr_ns_box)) = body.surface(nbr_face.surface) else {
            continue;
        };
        let mut nbr_ns = (**nbr_ns_box).clone();
        let Some(nbr_side) = detect_face_side_for_edge(&nbr_face, &nbr_ns, edge_id) else {
            continue;
        };
        let nbr_pc = nbr_face
            .outer_loop()
            .and_then(|l| l.coedges.iter().find(|c| c.edge == edge_id))
            .and_then(|c| c.pcurve.as_ref());
        let Some(nbr_pc) = nbr_pc else {
            continue;
        };
        let nbr_rev = match nbr_side {
            SurfaceBoundarySide::LowU | SurfaceBoundarySide::HighU => {
                nbr_pc.point_at(1.0).y < nbr_pc.point_at(0.0).y
            }
            SurfaceBoundarySide::LowV | SurfaceBoundarySide::HighV => {
                nbr_pc.point_at(1.0).x < nbr_pc.point_at(0.0).x
            }
        };
        let mut aligned_curve = curve.clone();
        if nbr_rev {
            aligned_curve.control.reverse();
            aligned_curve.weights.reverse();
            let [a, b] = aligned_curve.domain();
            aligned_curve.knots = aligned_curve
                .knots
                .iter()
                .rev()
                .map(|&k| a + b - k)
                .collect();
        }
        conform_nurbs_side_to_curve(&mut nbr_ns, nbr_side, &aligned_curve)?;
        body.surfaces[nbr_face.surface.0] = SurfaceDef::Nurbs(Box::new(nbr_ns));
    }
    Ok(())
}

fn propagate_nurbs_face_boundaries(
    body: &mut Body,
    target_face_id: EntityId,
    new_surface: &NurbsSurface,
) -> Result<(), KernelError> {
    let Some(target_face) = body.face_by_id(target_face_id.into()).cloned() else {
        return Ok(());
    };
    let Some(outer) = target_face.outer_loop() else {
        return Ok(());
    };

    let mut updated_edges: BTreeSet<EntityId> = BTreeSet::new();
    let mut moved_vertices: BTreeMap<EntityId, (Point3, Point3)> = BTreeMap::new();

    for coedge in &outer.coedges {
        let Some(side) = detect_face_side_for_edge(&target_face, new_surface, coedge.edge) else {
            continue;
        };
        let Some(pc) = &coedge.pcurve else {
            continue;
        };
        let mut curve = extract_side_curve(new_surface, side)?;
        // Align curve direction with pcurve(0) -> pcurve(1) (which matches edge.curve(0) -> (1)).
        let p_start = pc.point_at(0.0);
        let p_end = pc.point_at(1.0);
        let reverse_needed = match side {
            SurfaceBoundarySide::LowU | SurfaceBoundarySide::HighU => p_end.y < p_start.y,
            SurfaceBoundarySide::LowV | SurfaceBoundarySide::HighV => p_end.x < p_start.x,
        };
        if reverse_needed {
            curve.control.reverse();
            curve.weights.reverse();
            let [a, b] = curve.domain();
            curve.knots = curve.knots.iter().rev().map(|&k| a + b - k).collect();
        }

        let Some(edge) = body.edge(coedge.edge).cloned() else {
            continue;
        };
        let [ca, cb] = curve.domain();
        let mut max_diff = 0.0_f64;
        if let Some(old_curve) = body.curve(edge.curve) {
            for k in 0..=8 {
                let t = k as f64 / 8.0;
                let p_old = old_curve.point_at(t);
                let p_new = curve.point_at(ca + (cb - ca) * t);
                max_diff = max_diff.max(p_old.distance(p_new));
            }
        }
        if max_diff <= 1e-12 {
            continue;
        }

        // Update the shared edge's 3D curve and record any corner vertices that moved.
        body.curves[edge.curve.0] = CurveDef::Nurbs(curve.clone());
        updated_edges.insert(edge.id);

        let p0_new = curve.point_at(ca);
        let p1_new = curve.point_at(cb);
        let [v0_id, v1_id] = edge.vertices;
        if let (Some(v0), Some(v1)) = (body.vertex(v0_id), body.vertex(v1_id)) {
            let v0_old = moved_vertices.get(&v0_id).map(|p| p.0).unwrap_or(v0.point);
            let v1_old = moved_vertices.get(&v1_id).map(|p| p.0).unwrap_or(v1.point);
            let same_dist = v0_old.distance(p0_new) + v1_old.distance(p1_new);
            let swap_dist = v0_old.distance(p1_new) + v1_old.distance(p0_new);
            let (t0, t1) = if same_dist <= swap_dist {
                (p0_new, p1_new)
            } else {
                (p1_new, p0_new)
            };
            if v0_old.distance(t0) > 1e-12 {
                moved_vertices.entry(v0_id).or_insert((v0_old, t0)).1 = t0;
                set_vertex_point(body, v0_id, t0);
            }
            if v1_id != v0_id && v1_old.distance(t1) > 1e-12 {
                moved_vertices.entry(v1_id).or_insert((v1_old, t1)).1 = t1;
                set_vertex_point(body, v1_id, t1);
            }
        }

        // Conform adjacent NURBS faces sharing this edge to `curve`.
        conform_adjacent_nurbs_faces_for_edge(body, coedge.edge, target_face_id, &curve)?;
    }

    // Reconcile any other edges in the body meeting a moved corner vertex (and their incident
    // NURBS faces) so corner snaps stay watertight and pass `VertexOffCurve` / `Sync3d2d`.
    if !moved_vertices.is_empty() {
        let other_edges: Vec<cadio_model::Edge> = body
            .edges
            .iter()
            .filter(|e| !updated_edges.contains(&e.id))
            .filter(|e| {
                moved_vertices.contains_key(&e.vertices[0])
                    || moved_vertices.contains_key(&e.vertices[1])
            })
            .cloned()
            .collect();

        for other in other_edges {
            let m0 = moved_vertices.get(&other.vertices[0]).copied();
            let m1 = moved_vertices.get(&other.vertices[1]).copied();
            let old0 = m0
                .map(|p| p.0)
                .or_else(|| body.vertex(other.vertices[0]).map(|v| v.point));
            let old1 = m1
                .map(|p| p.0)
                .or_else(|| body.vertex(other.vertices[1]).map(|v| v.point));
            let (Some(old0), Some(old1)) = (old0, old1) else {
                continue;
            };
            let new0 = m0.map(|p| p.1).unwrap_or(old0);
            let new1 = m1.map(|p| p.1).unwrap_or(old1);

            let Some(cur_def) = body.curve(other.curve).cloned() else {
                continue;
            };
            let updated_nurbs: Option<NurbsCurve> = match cur_def {
                CurveDef::Line {
                    origin,
                    direction,
                    length,
                } => {
                    let start = origin;
                    let end = origin + direction * length;
                    let same = start.distance(old0) + end.distance(old1);
                    let swap = start.distance(old1) + end.distance(old0);
                    let (ns, ne) = if same <= swap {
                        (new0, new1)
                    } else {
                        (new1, new0)
                    };
                    body.curves[other.curve.0] = CurveDef::line(ns, ne);
                    NurbsCurve::new(1, vec![ns, ne], vec![1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]).ok()
                }
                CurveDef::Nurbs(mut nc) => {
                    if !is_clamped_knots(&nc.knots, nc.degree, nc.control.len()) {
                        return Err(KernelError::Degenerate {
                            what: "reconciling an incident NURBS edge requires a clamped knot vector",
                        });
                    }
                    if let (Some(&c_start), Some(&c_end)) = (nc.control.first(), nc.control.last())
                    {
                        let same = c_start.distance(old0) + c_end.distance(old1);
                        let swap = c_start.distance(old1) + c_end.distance(old0);
                        let (ns, ne) = if same <= swap {
                            (new0, new1)
                        } else {
                            (new1, new0)
                        };
                        let last = nc.control.len() - 1;
                        nc.control[0] = ns;
                        nc.control[last] = ne;
                        body.curves[other.curve.0] = CurveDef::Nurbs(nc.clone());
                        Some(nc)
                    } else {
                        None
                    }
                }
                _ => None,
            };

            if let Some(nc) = updated_nurbs {
                conform_adjacent_nurbs_faces_for_edge(body, other.id, target_face_id, &nc)?;
            }
        }
    }
    Ok(())
}

fn interior_knot_multiplicities(knots: &[f64], low: f64, high: f64) -> Vec<(f64, usize)> {
    let mut out: Vec<(f64, usize)> = Vec::new();
    for &k in knots {
        if k <= low + 1e-10 || k >= high - 1e-10 {
            continue;
        }
        if let Some(last) = out.last_mut()
            && (last.0 - k).abs() <= 1e-10
        {
            last.1 += 1;
        } else {
            out.push((k, 1));
        }
    }
    out
}

fn knot_multiplicity_near(knots: &[f64], target: f64) -> usize {
    knots
        .iter()
        .filter(|&&k| (k - target).abs() <= 1e-10)
        .count()
}

/// Conform `surface`'s boundary along `side` to match `curve` exactly in homogeneous coordinates
/// `(w*P, w)` by unifying degree and interior knot multiplicities and copying the full rational
/// boundary control net and positive weights.
fn conform_nurbs_side_to_curve(
    surface: &mut NurbsSurface,
    side: SurfaceBoundarySide,
    curve: &NurbsCurve,
) -> Result<(), KernelError> {
    if !is_clamped_nurbs_surface(surface) {
        return Err(KernelError::Degenerate {
            what: "conforming an adjacent NURBS boundary requires clamped u and v knot vectors",
        });
    }
    if !is_clamped_knots(&curve.knots, curve.degree, curve.control.len()) {
        return Err(KernelError::Degenerate {
            what: "conforming an adjacent NURBS boundary requires a clamped boundary curve",
        });
    }
    let mut work = orient_side_to_low_u(surface, side);
    let ([_, _], [v0, v1]) = work.domain();
    let [c0, c1] = curve.domain();
    let c_span = (c1 - c0).max(f64::MIN_POSITIVE);
    let remapped_knots: Vec<f64> = curve
        .knots
        .iter()
        .map(|&k| v0 + (v1 - v0) * ((k - c0) / c_span))
        .collect();
    let mut aligned = NurbsCurve::new(
        curve.degree,
        curve.control.clone(),
        curve.weights.clone(),
        remapped_knots,
    )
    .map_err(|_| KernelError::Degenerate {
        what: "failed to remap boundary curve onto neighbor surface parameter domain",
    })?;

    let target_deg = work.degree_v.max(aligned.degree);
    if work.degree_v < target_deg {
        work = elevate_surface_degree_v(&work, target_deg - work.degree_v)?;
    }
    if aligned.degree < target_deg {
        aligned = elevate_curve_degree(&aligned, target_deg - aligned.degree)?;
    }

    for (val, c_mult) in interior_knot_multiplicities(&aligned.knots, v0, v1) {
        let w_mult = knot_multiplicity_near(&work.knots_v, val);
        if c_mult > w_mult {
            work = insert_surface_knot_v(&work, val, c_mult - w_mult)?;
        }
    }
    for (val, w_mult) in interior_knot_multiplicities(&work.knots_v, v0, v1) {
        let c_mult = knot_multiplicity_near(&aligned.knots, val);
        if w_mult > c_mult {
            aligned = insert_curve_knot(&aligned, val, w_mult - c_mult)?;
        }
    }

    let nv = work.control[0].len();
    if aligned.control.len() != nv {
        return Err(KernelError::Degenerate {
            what: "failed to unify knot vectors for rational boundary conformance",
        });
    }

    let old_w0 = work.weights[0][0];
    let w_scale = if aligned.weights[0] > f64::MIN_POSITIVE && old_w0 > f64::MIN_POSITIVE {
        old_w0 / aligned.weights[0]
    } else {
        1.0
    };
    for j in 0..nv {
        work.control[0][j] = aligned.control[j];
        work.weights[0][j] = aligned.weights[j] * w_scale;
    }
    *surface = restore_low_u_to_side(&work, side);
    Ok(())
}

/// Measure continuity between two arbitrary surfaces sharing a 3D boundary curve.
#[allow(clippy::too_many_arguments)]
fn measure_along_shared_curve(
    surf_a: &SurfaceDef,
    sense_a: Sense,
    dom_a: Option<cadio_model::Domain>,
    surf_b: &SurfaceDef,
    sense_b: Sense,
    dom_b: Option<cadio_model::Domain>,
    curve: &CurveDef,
    samples: usize,
) -> Result<SurfaceMatchReport, KernelError> {
    let mut max_gap = 0.0_f64;
    let mut max_g1_deg = 0.0_f64;
    let mut max_g2_rel = 0.0_f64;
    let mut max_g2_abs = 0.0_f64;
    let mut max_g3_rel = 0.0_f64;
    let mut max_g3_abs = 0.0_f64;
    let mut g2_all_pass = true;
    let mut g3_all_pass = true;

    for k in 0..samples {
        let t = k as f64 / (samples - 1) as f64;
        let pt = curve.point_at(t);
        let t_prev = (t - 1e-4).max(0.0);
        let t_next = (t + 1e-4).min(1.0);
        let tang_curve = (curve.point_at(t_next) - curve.point_at(t_prev))
            .normalized()
            .ok_or(KernelError::Degenerate {
                what: "shared edge curve has zero tangent length",
            })?;

        let proj_a = surf_a
            .closest_point(pt, dom_a, 1e-9)
            .ok_or(KernelError::Degenerate {
                what: "failed to project shared edge point onto face A",
            })?;
        let proj_b = surf_b
            .closest_point(pt, dom_b, 1e-9)
            .ok_or(KernelError::Degenerate {
                what: "failed to project shared edge point onto face B",
            })?;
        max_gap = max_gap.max(proj_a.point.distance(proj_b.point));

        let da = surface_def_d3(surf_a, proj_a.u, proj_a.v)?;
        let db = surface_def_d3(surf_b, proj_b.u, proj_b.v)?;
        let na = da.normal * sense_a.sign();
        let nb = db.normal * sense_b.sign();
        if na.length() <= 1e-10 || nb.length() <= 1e-10 {
            return Err(KernelError::Degenerate {
                what: "degenerate surface normal along shared edge",
            });
        }
        let angle_deg = na.dot(nb).clamp(-1.0, 1.0).acos().to_degrees();
        max_g1_deg = max_g1_deg.max(angle_deg);

        let cross_a = na
            .cross(tang_curve)
            .normalized()
            .unwrap_or_else(|| da.du.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0)));
        let cross_b = (cross_a - nb * cross_a.dot(nb))
            .normalized()
            .unwrap_or(cross_a);

        let (ka, dka) = directional_curvature_and_rate(&da, na, cross_a)?;
        let (kb, dkb) = directional_curvature_and_rate(&db, nb, cross_b)?;

        let k_abs = (ka - kb).abs();
        let k_rel = if kb.abs() >= G2_ABS_CURVATURE_FLOOR {
            k_abs / kb.abs()
        } else {
            k_abs
        };
        max_g2_abs = max_g2_abs.max(k_abs);
        max_g2_rel = max_g2_rel.max(k_rel);
        if kb.abs() >= G2_ABS_CURVATURE_FLOOR {
            if k_rel > G2_REL_CURVATURE_THRESHOLD {
                g2_all_pass = false;
            }
        } else if k_abs > G2_ABS_CURVATURE_FLOOR {
            g2_all_pass = false;
        }

        let dk_abs = (dka - dkb).abs();
        let dk_rel = if dkb.abs() >= G3_ABS_DERIVATIVE_FLOOR {
            dk_abs / dkb.abs()
        } else {
            dk_abs
        };
        max_g3_abs = max_g3_abs.max(dk_abs);
        max_g3_rel = max_g3_rel.max(dk_rel);
        if dkb.abs() >= G3_ABS_DERIVATIVE_FLOOR {
            if dk_rel > G3_REL_DERIVATIVE_THRESHOLD {
                g3_all_pass = false;
            }
        } else if dk_abs > G3_ABS_DERIVATIVE_FLOOR {
            g3_all_pass = false;
        }
    }

    let g0_pass = max_gap <= G0_GAP_THRESHOLD;
    let g1_pass = g0_pass && max_g1_deg <= G1_ANGLE_THRESHOLD_DEG;
    let g2_pass = g1_pass && g2_all_pass;
    let g3_pass = g2_pass && g3_all_pass;
    let achieved_order = if g3_pass {
        AchievedContinuity::G3
    } else if g2_pass {
        AchievedContinuity::G2
    } else if g1_pass {
        AchievedContinuity::G1
    } else if g0_pass {
        AchievedContinuity::G0
    } else {
        AchievedContinuity::None
    };

    Ok(SurfaceMatchReport {
        achieved_order,
        max_position_gap: max_gap,
        max_g1_angle_deg: max_g1_deg,
        max_g2_rel_curvature_err: max_g2_rel,
        max_g2_abs_curvature_err: max_g2_abs,
        max_g3_rel_derivative_err: max_g3_rel,
        max_g3_abs_derivative_err: max_g3_abs,
        sample_count: samples,
        g0_pass,
        g1_pass,
        g2_pass,
        g3_pass,
    })
}
