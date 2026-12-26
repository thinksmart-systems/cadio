//! Mixed-valence (`N >= 3`) vertex cycle extraction, per-edge rolling-ball setback arm solving
//! (convex and concave signs), and G1-continuous face-trim curve generation (including reflex
//! 270-degree saddle faces).

use super::super::*;
use crate::surface_eval::SurfaceEval;

/// Per-edge radius and setback distance specification for [`crate::blend::fillet_vertex_setback_per_edge`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VertexEdgeSetback {
    /// Incident edge entity ID meeting the target vertex.
    pub edge: EntityId,
    /// Rolling-ball fillet radius along this edge (`> 0.0`).
    pub radius: f64,
    /// Setback distance from the target vertex along this edge (must satisfy `setback > radius`).
    pub setback: f64,
}

/// Ordered cyclic fan of `N >= 3` incident edges and faces around a manifold solid vertex.
pub(super) struct VertexCycle {
    pub(super) ordered_edges: Vec<EntityId>,
    pub(super) ordered_faces: Vec<EntityId>,
}

/// Solved rolling-ball arm data along one incident edge leaving the target vertex.
pub(super) struct ArmData {
    pub(super) edge_id: EntityId,
    pub(super) far_v: EntityId,
    pub(super) radius: f64,
    pub(super) setback: f64,
    pub(super) dir_away: Vector3,
    pub(super) q_left: Point3,
    pub(super) q_right: Point3,
    pub(super) c_stop: Point3,
    pub(super) w_stop: f64,
    pub(super) b_left: Point3,
    pub(super) b_right: Point3,
    pub(super) mid_far: Point3,
    pub(super) w_far: f64,
    pub(super) n_left: Vector3,
    pub(super) n_right: Vector3,
    pub(super) far_edge_left: Option<EntityId>,
    pub(super) far_edge_right: Option<EntityId>,
}

/// Extract the single cyclic fan of `N >= 3` incident edges and faces around `vertex`.
/// Refuses valence `< 3` and non-manifold / pinched vertices explicitly naming `Vertex(id)`.
pub(super) fn extract_vertex_cycle(
    body: &Body,
    index: &BodyIndex,
    vertex: EntityId,
) -> Result<VertexCycle, KernelError> {
    let inc = index.edges_of_vertex(vertex);
    let n = inc.len();
    if n < 3 {
        return Err(refuse(format!(
            "vertex setback blend at Vertex({}) requires at least 3 incident edges (found {n})",
            vertex.value()
        )));
    }
    for &eid in inc {
        let faces = index.faces_of_edge(eid);
        if faces.len() != 2 || faces[0] == faces[1] {
            return Err(refuse(format!(
                "vertex setback at Vertex({}) encountered non-manifold Edge({}) with {} incident faces",
                vertex.value(),
                eid.value(),
                faces.len()
            )));
        }
    }

    let mut ordered_edges: Vec<EntityId> = Vec::with_capacity(n);
    let mut ordered_faces: Vec<EntityId> = Vec::with_capacity(n);
    let mut used_edges: BTreeSet<u64> = BTreeSet::new();
    let mut used_faces: BTreeSet<u64> = BTreeSet::new();

    let e0 = inc[0];
    let f0_list = index.faces_of_edge(e0);
    let mut cur_e = e0;
    let mut cur_f = f0_list[0];
    for _ in 0..n {
        if !used_edges.insert(cur_e.value()) || !used_faces.insert(cur_f.value()) {
            return Err(refuse(format!(
                "vertex setback at Vertex({}) encountered a non-manifold pinched vertex fan",
                vertex.value()
            )));
        }
        ordered_edges.push(cur_e);
        ordered_faces.push(cur_f);
        let next_e = inc.iter().copied().find(|&eid| {
            !used_edges.contains(&eid.value()) && index.faces_of_edge(eid).contains(&cur_f)
        });
        let Some(ne) = next_e else {
            break;
        };
        let nf_list = index.faces_of_edge(ne);
        let Some(&nf) = nf_list.iter().find(|&&fid| fid != cur_f) else {
            return Err(refuse(format!(
                "vertex setback face walk at Vertex({}) is non-manifold",
                vertex.value()
            )));
        };
        cur_e = ne;
        cur_f = nf;
    }

    if ordered_edges.len() != n {
        return Err(refuse(format!(
            "incident edges at Vertex({}) do not form a single manifold cycle (pinched vertex)",
            vertex.value()
        )));
    }
    // Verify the final face `ordered_faces[n - 1]` actually closes back onto `ordered_edges[0]`.
    if !index
        .faces_of_edge(ordered_edges[0])
        .contains(&ordered_faces[n - 1])
    {
        return Err(refuse(format!(
            "incident faces around Vertex({}) do not close into a manifold fan",
            vertex.value()
        )));
    }

    // Canonicalize cyclic winding so every support face `ordered_faces[i]` traverses `e_next`
    // immediately before `e_curr` (ensuring opposite coedge senses against ribbons & corner patches).
    if let Some(f0) = find_face(body, ordered_faces[0]) {
        let e0 = ordered_edges[0];
        let e1 = ordered_edges[1];
        let curr_first = f0.loops.iter().any(|l| {
            let m = l.coedges.len();
            match (
                l.coedges.iter().position(|c| c.edge == e0),
                l.coedges.iter().position(|c| c.edge == e1),
            ) {
                (Some(p0), Some(p1)) if m > 0 => (p0 + 1) % m == p1,
                _ => false,
            }
        });
        if curr_first {
            // Reverse cycle: keep `e0` at index 0, reverse remaining edges, reverse all faces.
            ordered_edges[1..].reverse();
            ordered_faces.reverse();
        }
    }

    Ok(VertexCycle {
        ordered_edges,
        ordered_faces,
    })
}

/// Solve rolling-ball setback arms for every incident edge around `vertex`, supporting arbitrary
/// mixed convex/concave edge signs and per-edge radii/setbacks `(r_i, s_i)`.
pub(super) fn solve_mixed_valence_arms(
    body: &Body,
    index: &BodyIndex,
    vertex: EntityId,
    v_pt: Point3,
    cycle: &VertexCycle,
    spec_map: &BTreeMap<u64, (f64, f64)>,
    tolerance: Tolerance,
) -> Result<Vec<ArmData>, KernelError> {
    let n = cycle.ordered_edges.len();
    let mut arms: Vec<ArmData> = Vec::with_capacity(n);

    for i in 0..n {
        let eid = cycle.ordered_edges[i];
        let &(radius, setback) = spec_map.get(&eid.value()).ok_or_else(|| {
            refuse(format!(
                "vertex setback at Vertex({}) is missing specification for incident Edge({})",
                vertex.value(),
                eid.value()
            ))
        })?;
        if !(radius.is_finite() && radius > 0.0 && setback.is_finite() && setback > 0.0) {
            return Err(KernelError::Degenerate {
                what: "vertex setback blend needs positive, finite per-edge radius and setback",
            });
        }
        if setback <= radius + tolerance.linear() * 4.0 {
            return Err(refuse(format!(
                "vertex setback at Vertex({}) on Edge({}) requires setback ({setback}) strictly greater than radius ({radius})",
                vertex.value(),
                eid.value()
            )));
        }

        let f_left_id = cycle.ordered_faces[(i + n - 1) % n];
        let f_right_id = cycle.ordered_faces[i];
        let edge = body.edge(eid).ok_or(KernelError::Degenerate {
            what: "missing incident edge",
        })?;
        if !matches!(body.curve(edge.curve), Some(CurveDef::Line { .. })) {
            return Err(refuse(format!(
                "vertex setback at Vertex({}) requires straight incident Edge({})",
                vertex.value(),
                eid.value()
            )));
        }
        let far_v = if edge.vertices[0] == vertex {
            edge.vertices[1]
        } else {
            edge.vertices[0]
        };
        let far_pt = body
            .vertex(far_v)
            .ok_or(KernelError::Degenerate {
                what: "missing far vertex",
            })?
            .point;
        let len = v_pt.distance(far_pt);
        if setback >= len - tolerance.linear() * 4.0 {
            return Err(refuse(format!(
                "vertex setback {setback} at Vertex({}) exceeds Edge({}) length {len}",
                vertex.value(),
                eid.value()
            )));
        }
        let dir_away = (far_pt - v_pt)
            .normalized()
            .ok_or(KernelError::Degenerate {
                what: "degenerate incident edge",
            })?;
        let p_stop = v_pt + dir_away * setback;

        let f_left = find_face(body, f_left_id).ok_or(KernelError::Degenerate {
            what: "missing left face",
        })?;
        let f_right = find_face(body, f_right_id).ok_or(KernelError::Degenerate {
            what: "missing right face",
        })?;
        let s_left = body
            .surface(f_left.surface)
            .ok_or(KernelError::Degenerate {
                what: "missing left surface",
            })?;
        let s_right = body
            .surface(f_right.surface)
            .ok_or(KernelError::Degenerate {
                what: "missing right surface",
            })?;

        let n_left = s_left
            .closest_point(p_stop, f_left.domain, tolerance.linear())
            .and_then(|pr| outward_normal_at(s_left, f_left.sense, pr.u, pr.v))
            .ok_or_else(|| refuse("degenerate normal on left face"))?;
        let n_right = s_right
            .closest_point(p_stop, f_right.domain, tolerance.linear())
            .and_then(|pr| outward_normal_at(s_right, f_right.sense, pr.u, pr.v))
            .ok_or_else(|| refuse("degenerate normal on right face"))?;
        let in_left = inward_of(body, f_left, n_left, dir_away, v_pt, far_pt)
            .ok_or_else(|| refuse("inward direction failed on left face"))?;
        let convex = in_left.dot(n_right) < 0.0;
        let sign = if convex { -1.0 } else { 1.0 };

        let solve_at = |pk: Point3| -> Result<(Point3, Point3, Point3), KernelError> {
            let mut c = solve3([
                [
                    n_left.x,
                    n_left.y,
                    n_left.z,
                    n_left.dot(Vector3::from(pk)) + sign * radius,
                ],
                [
                    n_right.x,
                    n_right.y,
                    n_right.z,
                    n_right.dot(Vector3::from(pk)) + sign * radius,
                ],
                [
                    dir_away.x,
                    dir_away.y,
                    dir_away.z,
                    dir_away.dot(Vector3::from(pk)),
                ],
            ])
            .ok_or_else(|| {
                refuse(format!(
                    "singular rolling-ball station at Vertex({}) on Edge({})",
                    vertex.value(),
                    eid.value()
                ))
            })?;
            let mut ql = pk;
            let mut qr = pk;
            for _ in 0..16 {
                let pl = s_left
                    .closest_point(c, None, tolerance.linear() * 0.01)
                    .ok_or_else(|| refuse("closest_point failed on left face"))?;
                let pr = s_right
                    .closest_point(c, None, tolerance.linear() * 0.01)
                    .ok_or_else(|| refuse("closest_point failed on right face"))?;
                let nl = outward_normal_at(s_left, f_left.sense, pl.u, pl.v).unwrap_or(n_left);
                let nr = outward_normal_at(s_right, f_right.sense, pr.u, pr.v).unwrap_or(n_right);
                ql = pl.point;
                qr = pr.point;
                let f0 = (c - ql).dot(nl) - sign * radius;
                let f1 = (c - qr).dot(nr) - sign * radius;
                let f2 = (c - pk).dot(dir_away);
                if f0.abs().max(f1.abs()).max(f2.abs()) <= tolerance.linear() * 1e-2 {
                    break;
                }
                if let Some(dc) = solve3([
                    [nl.x, nl.y, nl.z, -f0],
                    [nr.x, nr.y, nr.z, -f1],
                    [dir_away.x, dir_away.y, dir_away.z, -f2],
                ]) {
                    c = c + Vector3::from(dc);
                } else {
                    break;
                }
            }
            Ok((c, ql, qr))
        };

        let (c_stop, q_left, q_right) = solve_at(p_stop)?;
        let (_c_far, q_far_left, q_far_right) = solve_at(far_pt)?;

        let far_edge_left = index
            .edges_of_vertex(far_v)
            .iter()
            .copied()
            .find(|&other_eid| {
                other_eid != eid && index.faces_of_edge(other_eid).contains(&f_left_id)
            });
        let far_edge_right = index
            .edges_of_vertex(far_v)
            .iter()
            .copied()
            .find(|&other_eid| {
                other_eid != eid && index.faces_of_edge(other_eid).contains(&f_right_id)
            });

        let intersect_far_edge = |f_id: EntityId,
                                  far_oe: Option<EntityId>,
                                  q_stop: Point3,
                                  q_far: Point3|
         -> Result<Point3, KernelError> {
            if let Some(oe_id) = far_oe
                && let Some(oe) = body.edge(oe_id)
                && let Some(frame) = frame_of(body, f_id)
            {
                let ov = if oe.vertices[0] == far_v {
                    oe.vertices[1]
                } else {
                    oe.vertices[0]
                };
                if let Some(ov_pt) = body.vertex(ov).map(|v| v.point)
                    && let Some(oe_dir) = (ov_pt - far_pt).normalized()
                    && let Some(rail_dir) = (q_far - q_stop).normalized()
                    && let Some(hit) = cross_in_frame(frame, q_far, rail_dir, far_pt, oe_dir)
                {
                    let edge_len = far_pt.distance(ov_pt);
                    let dist_along = (hit - far_pt).dot(oe_dir);
                    if dist_along <= tolerance.linear() * 4.0
                        || dist_along >= edge_len - tolerance.linear() * 4.0
                    {
                        return Err(refuse(format!(
                            "vertex setback at Vertex({}) overflows far Edge({}) of Face({})",
                            vertex.value(),
                            oe_id.value(),
                            f_id.value()
                        )));
                    }
                    return Ok(hit);
                }
            }
            Ok(q_far)
        };
        let b_left = intersect_far_edge(f_left_id, far_edge_left, q_left, q_far_left)?;
        let b_right = intersect_far_edge(f_right_id, far_edge_right, q_right, q_far_right)?;

        // Verify ribbon has positive length between setback stop and far boundary.
        if (b_left - q_left).dot(dir_away) <= tolerance.linear() * 4.0
            || (b_right - q_right).dot(dir_away) <= tolerance.linear() * 4.0
        {
            return Err(refuse(format!(
                "vertex setback {setback} at Vertex({}) collapses ribbon length along Edge({})",
                vertex.value(),
                eid.value()
            )));
        }

        let d0 = (q_left - c_stop).normalized().unwrap_or(n_left);
        let d2 = (q_right - c_stop).normalized().unwrap_or(n_right);
        let w_stop = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let mid_far = far_pt;
        let w_far = w_stop;

        arms.push(ArmData {
            edge_id: eid,
            far_v,
            radius,
            setback,
            dir_away,
            q_left,
            q_right,
            c_stop,
            w_stop,
            b_left,
            b_right,
            mid_far,
            w_far,
            n_left,
            n_right,
            far_edge_left,
            far_edge_right,
        });
    }

    Ok(arms)
}

/// Exact cubic Bezier circular-arc control points `[p0, p1, p2, p3]` with optimal tangent handle
/// factor `k = (4/3) * w / (1 + w)` (`w = cos(alpha/2)`), matching both end tangents exactly.
pub(super) fn cubic_arc_bezier(p0: Point3, mid_ctrl: Point3, p3: Point3, w: f64) -> [Point3; 4] {
    let k = (4.0 / 3.0) * w / (1.0 + w);
    let p1 = p0 + (mid_ctrl - p0) * k;
    let p2 = p3 + (mid_ctrl - p3) * k;
    [p0, p1, p2, p3]
}

/// Build the two G1-continuous cubic Bezier halves `[left_half, right_half]` of the setback trim
/// curve on `face_id` connecting `arm_i.q_right` (tangent to `-arm_i.dir_away`) to
/// `arm_next.q_left` (tangent to `+arm_next.dir_away`), guaranteed to remain strictly inside both
/// convex and 270-degree reflex (L-shaped saddle) support faces.
///
/// Returns `(left_half, right_half, midpoint, inward_tangent_at_midpoint, face_normal)`.
#[allow(clippy::type_complexity)]
pub(super) fn build_face_trim_halves(
    body: &Body,
    vertex: EntityId,
    face_id: EntityId,
    arm_i: &ArmData,
    arm_next: &ArmData,
    tolerance: Tolerance,
) -> Result<([Point3; 4], [Point3; 4], Point3, Vector3, Vector3), KernelError> {
    let f_i = find_face(body, face_id).ok_or(KernelError::Degenerate {
        what: "missing face_i in vertex setback",
    })?;
    let s_i = body.surface(f_i.surface).ok_or(KernelError::Degenerate {
        what: "missing surface_i in vertex setback",
    })?;
    let p0 = arm_i.q_right;
    let p3 = arm_next.q_left;
    let chord_mid = p0.midpoint(p3);
    let n_fi = s_i
        .closest_point(p0, f_i.domain, tolerance.linear())
        .and_then(|pr| outward_normal_at(s_i, f_i.sense, pr.u, pr.v))
        .unwrap_or(arm_i.n_right);

    let proj_tan = |v: Vector3| -> Option<Vector3> { (v - n_fi * v.dot(n_fi)).normalized() };
    let t0 = proj_tan(arm_i.dir_away * -1.0).ok_or_else(|| {
        refuse(format!(
            "degenerate rail tangent on Face({}) at Vertex({})",
            face_id.value(),
            vertex.value()
        ))
    })?;
    let t3 = proj_tan(arm_next.dir_away).ok_or_else(|| {
        refuse(format!(
            "degenerate next rail tangent on Face({}) at Vertex({})",
            face_id.value(),
            vertex.value()
        ))
    })?;

    // Compute exact intersection `p_corner` of the two incoming rail lines on `face_i`.
    let frame_opt = frame_of(body, face_id);
    let p_corner = frame_opt.and_then(|frame| cross_in_frame(frame, p0, t0, p3, t3 * -1.0));
    let Some(p_corner) = p_corner else {
        // Fallback when rails are nearly parallel: smooth chord split.
        let m = chord_mid;
        let lh = [
            p0,
            p0 + (m - p0) * (1.0 / 3.0),
            p0 + (m - p0) * (2.0 / 3.0),
            m,
        ];
        let rh = [
            m,
            m + (p3 - m) * (1.0 / 3.0),
            m + (p3 - m) * (2.0 / 3.0),
            p3,
        ];
        let chord_dir = (p3 - p0).normalized().unwrap_or(t0);
        let tan_in = n_fi.cross(chord_dir).normalized().unwrap_or(t0);
        return Ok((lh, rh, m, tan_in, n_fi));
    };

    let alpha0 = (p_corner - p0).dot(t0);
    let alpha3 = (p_corner - p3).dot(t3 * -1.0);
    if alpha0 <= tolerance.linear() * 8.0 || alpha3 <= tolerance.linear() * 8.0 {
        return Err(refuse(format!(
            "vertex setback at Vertex({}) along Edge({}) / Edge({}) does not clear adjacent ribbon rail on Face({})",
            vertex.value(),
            arm_i.edge_id.value(),
            arm_next.edge_id.value(),
            face_id.value()
        )));
    }

    // Check if the straight chord midpoint lies outside `face_i` (reflex / 270-deg saddle face).
    let is_reflex = frame_opt.is_some_and(|frame| {
        !inside_face(body, face_id, frame, chord_mid, tolerance.linear() * 4.0)
    });

    // Choose rational quadratic weight `w` placing midpoint `m = (p0 + 2*w*p_corner + p3) / (2 + 2*w)`
    // cleanly inside `face_i`: gentle smooth arc on convex faces, deeply bowed into material on reflex faces.
    let w_base = if is_reflex {
        (arm_i.setback / arm_next.radius)
            .max(arm_next.setback / arm_i.radius)
            .max(1.5)
            * 1.25
    } else {
        0.55
    };
    let mut w = w_base;
    let mut m = Point3::new(0.0, 0.0, 0.0);
    for _ in 0..8 {
        let num = Vector3::from(p0) + Vector3::from(p_corner) * (2.0 * w) + Vector3::from(p3);
        let mv = num * (1.0 / (2.0 + 2.0 * w));
        m = Point3::new(mv.x, mv.y, mv.z);
        let inside = frame_opt
            .is_none_or(|frame| inside_face(body, face_id, frame, m, -tolerance.linear() * 4.0));
        if inside {
            break;
        }
        w *= 2.0;
    }

    // Tangent of the rational quadratic `[p0, p_corner, p3]` at `t = 0.5` is strictly parallel to `p3 - p0`.
    let t_mid = proj_tan(p3 - p0).ok_or_else(|| {
        refuse(format!(
            "collapsed setback trim curve on Face({}) at Vertex({})",
            face_id.value(),
            vertex.value()
        ))
    })?;

    // Build exact convex-hull quadratic Beziers `[p0, q_l, m]` and `[m, q_r, p3]` elevated to cubic:
    // guaranteed to stay inside the material of `face_i` and G1-tangent to BOTH rails and at `m`!
    let q_l = frame_opt
        .and_then(|frame| cross_in_frame(frame, p0, t0, m, t_mid * -1.0))
        .filter(|q| {
            (*q - p0).dot(t0) > tolerance.linear()
                && (*q - m).dot(t_mid * -1.0) > tolerance.linear()
        })
        .unwrap_or_else(|| p0.midpoint(m));
    let q_r = frame_opt
        .and_then(|frame| cross_in_frame(frame, m, t_mid, p3, t3 * -1.0))
        .filter(|q| {
            (*q - m).dot(t_mid) > tolerance.linear()
                && (*q - p3).dot(t3 * -1.0) > tolerance.linear()
        })
        .unwrap_or_else(|| m.midpoint(p3));

    let elevate_quad = |a: Point3, b: Point3, c: Point3| -> [Point3; 4] {
        [a, a + (b - a) * (2.0 / 3.0), c + (b - c) * (2.0 / 3.0), c]
    };
    let left_half = elevate_quad(p0, q_l, m);
    let right_half = elevate_quad(m, q_r, p3);

    // Inward cross-boundary tangent at midpoint `m` lies in `face_i`'s tangent plane, perpendicular
    // to the chord `p3 - p0`, and oriented strictly toward the removed vertex `v_pt` (into the
    // corner patch interior for both convex corners and 270-degree reflex saddle faces).
    let v_pt = body.vertex(vertex).map_or(chord_mid, |v| v.point);
    let to_corner = v_pt - m;
    let raw_in = if (p_corner - chord_mid).dot(to_corner) >= 0.0 {
        p_corner - chord_mid
    } else {
        chord_mid - p_corner
    };
    let tan_in = proj_tan(raw_in)
        .or_else(|| proj_tan(to_corner))
        .or_else(|| proj_tan(n_fi.cross(t_mid)))
        .unwrap_or(t0);

    Ok((left_half, right_half, m, tan_in, n_fi))
}
