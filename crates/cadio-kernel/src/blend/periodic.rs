use super::*;

// Split any periodic 2-loop Cylinder (`new_face_a` or `new_face_b`) whose rail wraps `TAU`
// into two non-periodic 180° NURBS half-cylinder faces so `tessellate::trimmed_patch_cached`
// stitches every edge from `edge_cache` watertightly.
type SplitRimPair = (EntityId, [EntityId; 2], bool);
#[allow(clippy::too_many_arguments)]
pub(super) fn split_periodic_cyl_face(
    body: &Body,
    sink: &mut Sink,
    face: &mut Face,
    surf: &SurfaceDef,
    excluded_edges: &[EntityId],
    r0_nurbs: &cadio_model::NurbsCurve,
    r1_nurbs: &cadio_model::NurbsCurve,
    e0: EntityId,
    e1: EntityId,
    v0: EntityId,
    v1: EntityId,
    edge_sense_in_ribbon: Sense,
) -> Option<(Face, SplitRimPair)> {
    use crate::surface_eval::SurfaceEval;
    let tolerance = sink.tolerance;
    let SurfaceDef::Cylinder {
        origin,
        axis,
        radius: cyl_r,
    } = *surf
    else {
        return None;
    };
    let axis_u = axis.normalized()?;
    let other_edges: Vec<EntityId> = face
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .filter(|eid| !excluded_edges.contains(eid))
        .collect();
    if other_edges.len() != 1 {
        return None;
    }
    let other_e_id = other_edges[0];
    let other_idx = sink.edges.iter().position(|e| e.id == other_e_id)?;
    let other_curve = sink.curves.get(sink.edges[other_idx].curve.0)?.clone();
    if sink.edges[other_idx].vertices[0] != sink.edges[other_idx].vertices[1] {
        return None;
    }
    let (right, up) = CurveDef::basis(axis_u);
    let ang_of = |p: Point3| (p - origin).dot(up).atan2((p - origin).dot(right));
    let a0 = ang_of(r0_nurbs.point_at(0.0));
    let a_mid_ra = ang_of(r0_nurbs.point_at(0.5));
    let a1 = ang_of(r0_nurbs.point_at(1.0));
    let d_to_mid = (a_mid_ra - a0).rem_euclid(TAU);
    let da0 = if d_to_mid <= std::f64::consts::PI {
        let mut d = (a1 - a0).rem_euclid(TAU);
        if d < 1e-6 {
            d = TAU;
        }
        d
    } else {
        let mut d = (a1 - a0).rem_euclid(TAU) - TAU;
        if d > -1e-6 {
            d = -TAU;
        }
        d
    };
    let da1 = if da0 > 0.0 { TAU - da0 } else { -TAU - da0 };

    let (c_bot_0, c_bot_1) = match other_curve {
        CurveDef::Circle {
            centre: c_bot,
            radius: r_bot,
            ..
        } => {
            let c_bot_dir = if da0 > 0.0 { axis_u } else { axis_u * -1.0 };
            let (b_right, b_up) = CurveDef::basis(c_bot_dir);
            let p_ra0 = r0_nurbs.point_at(0.0);
            let rad_0 = (p_ra0 - origin) - axis_u * (p_ra0 - origin).dot(axis_u);
            let s_bot_0 = rad_0.dot(b_up).atan2(rad_0.dot(b_right));
            (
                CurveDef::Circle {
                    centre: c_bot,
                    normal: c_bot_dir,
                    radius: r_bot,
                    start: s_bot_0,
                    span: da0.abs(),
                },
                CurveDef::Circle {
                    centre: c_bot,
                    normal: c_bot_dir,
                    radius: r_bot,
                    start: s_bot_0 + da0.abs(),
                    span: TAU - da0.abs(),
                },
            )
        }
        CurveDef::Nurbs(ref oc) => {
            let eval_oc = |t: f64| {
                let [lo, hi] = oc.domain();
                oc.point_at(lo + (hi - lo) * t.rem_euclid(1.0))
            };
            let ang_diff = |a: f64, b: f64| {
                let mut d = (a - b).rem_euclid(TAU);
                if d > std::f64::consts::PI {
                    d -= TAU;
                }
                d.abs()
            };
            let find_t = |target_a: f64| -> f64 {
                let mut best_t = 0.0;
                let mut best_d = f64::INFINITY;
                for i in 0..256 {
                    let t = i as f64 / 256.0;
                    let d = ang_diff(ang_of(eval_oc(t)), target_a);
                    if d < best_d {
                        best_d = d;
                        best_t = t;
                    }
                }
                let mut lo = best_t - 1.0 / 256.0;
                let mut hi = best_t + 1.0 / 256.0;
                for _ in 0..32 {
                    let m1 = lo + (hi - lo) / 3.0;
                    let m2 = hi - (hi - lo) / 3.0;
                    if ang_diff(ang_of(eval_oc(m1)), target_a)
                        < ang_diff(ang_of(eval_oc(m2)), target_a)
                    {
                        hi = m2;
                    } else {
                        lo = m1;
                    }
                }
                0.5 * (lo + hi)
            };
            let t0 = find_t(a0).rem_euclid(1.0);
            let t1 = find_t(a1).rem_euclid(1.0);
            let d_oc_step = {
                let mut d = (ang_of(eval_oc(t0 + 0.01)) - ang_of(eval_oc(t0))).rem_euclid(TAU);
                if d > std::f64::consts::PI {
                    d -= TAU;
                }
                d
            };
            let same_dir = (d_oc_step >= 0.0) == (da0 >= 0.0);
            let span_fwd = if same_dir {
                let mut s = (t1 - t0).rem_euclid(1.0);
                if s < 1e-6 {
                    s = 1.0;
                }
                s
            } else {
                let mut s = (t0 - t1).rem_euclid(1.0);
                if s < 1e-6 {
                    s = 1.0;
                }
                -s
            };
            let span_rem = if same_dir {
                1.0 - span_fwd
            } else {
                -(1.0 + span_fwd)
            };
            let sp = 24usize;
            let n_u_oc = sp + 3;
            let knots_oc = uniform_cubic_knots(sp);
            let p_b0 = eval_oc(t0);
            let p_b1 = eval_oc(t1);
            let mut ctrl0 = fit_uniform_cubic(|s| eval_oc(t0 + span_fwd * s), sp).ok()?;
            ctrl0[0] = p_b0;
            ctrl0[n_u_oc - 1] = p_b1;
            let mut ctrl1 = fit_uniform_cubic(|s| eval_oc(t1 + span_rem * s), sp).ok()?;
            ctrl1[0] = p_b1;
            ctrl1[n_u_oc - 1] = p_b0;
            (
                CurveDef::Nurbs(
                    cadio_model::NurbsCurve::new(3, ctrl0, vec![1.0; n_u_oc], knots_oc.clone())
                        .ok()?,
                ),
                CurveDef::Nurbs(
                    cadio_model::NurbsCurve::new(3, ctrl1, vec![1.0; n_u_oc], knots_oc).ok()?,
                ),
            )
        }
        _ => return None,
    };

    let pb0 = c_bot_0.point_at(0.0);
    let pb1 = c_bot_0.point_at(1.0);
    let vb_0 = sink.vertex_at(pb0);
    let vb_1 = sink.vertex_at(pb1);
    let e_bot_0 = sink.push_edge(c_bot_0, [vb_0, vb_1]);
    let e_bot_1 = sink.push_edge(c_bot_1, [vb_1, vb_0]);
    let ew_0 = sink.push_edge(line_between(pb0, r0_nurbs.point_at(0.0)), [vb_0, v0]);
    let ew_1 = sink.push_edge(line_between(pb1, r0_nurbs.point_at(1.0)), [vb_1, v1]);

    let mut z_min = (pb0 - origin).dot(axis_u).min((pb1 - origin).dot(axis_u));
    let mut z_max = (pb0 - origin).dot(axis_u).max((pb1 - origin).dot(axis_u));
    for i in 0..=128 {
        let t = i as f64 / 128.0;
        for z in [
            (r0_nurbs.point_at(t) - origin).dot(axis_u),
            (r1_nurbs.point_at(t) - origin).dot(axis_u),
            (sink.curves[sink.edges.iter().find(|e| e.id == e_bot_0)?.curve.0].point_at(t)
                - origin)
                .dot(axis_u),
            (sink.curves[sink.edges.iter().find(|e| e.id == e_bot_1)?.curve.0].point_at(t)
                - origin)
                .dot(axis_u),
        ] {
            z_min = z_min.min(z);
            z_max = z_max.max(z);
        }
    }
    let z0 = z_min - cyl_r * 0.1;
    let z1 = z_max + cyl_r * 0.1;
    let face_sense = face.sense;
    let make_cyl_half = |sink: &mut Sink,
                         a0: f64,
                         da: f64,
                         eb: EntityId,
                         ea: EntityId,
                         sw_a: EntityId,
                         sw_b: EntityId|
     -> Option<Face> {
        let w_q = (da.abs() * 0.25).cos().max(1e-4);
        let pts = [0.0, 0.25, 0.5, 0.75, 1.0];
        let ws = [1.0, w_q, 1.0, w_q, 1.0];
        let mut ctrl = Vec::with_capacity(5);
        let mut wts = Vec::with_capacity(5);
        for (idx_p, &f) in pts.iter().enumerate() {
            let ang = a0 + da * f;
            let scale = if idx_p % 2 == 1 { cyl_r / w_q } else { cyl_r };
            let radial = (right * ang.cos() + up * ang.sin()) * scale;
            ctrl.push(vec![
                origin + radial + axis_u * z0,
                origin + radial + axis_u * z1,
            ]);
            wts.push(vec![ws[idx_p], ws[idx_p]]);
        }
        let ns = NurbsSurface::new(
            2,
            1,
            ctrl,
            wts,
            vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .ok()?;
        let (du, dv) = ns.domain();
        let dom = Domain::new(du[0], du[1], dv[0], dv[1]);
        let sdef = SurfaceDef::Nurbs(Box::new(ns));
        let mid_ang = a0 + da * 0.5;
        let mid_radial = right * mid_ang.cos() + up * mid_ang.sin();
        let p_mid = origin + mid_radial * cyl_r + axis_u * (0.5 * (z0 + z1));
        let n_eval = sdef
            .closest_point(p_mid, None, tolerance.linear)
            .map_or(mid_radial, |pr| sdef.eval(pr.u, pr.v).normal);
        let sense = if n_eval.dot(mid_radial) >= 0.0 {
            face_sense
        } else {
            face_sense.flipped()
        };
        let theta = da.abs() * 0.25;
        let tan_half_theta = (theta * 0.5).tan().max(1e-12);
        let a_mid = a0 + 0.5 * da;
        let uv_of = |p: Point3| -> Point2 {
            let rel = p - origin;
            let v = ((rel.dot(axis_u) - z0) / (z1 - z0)).clamp(0.0, 1.0);
            let ang = rel.dot(up).atan2(rel.dot(right));
            let mut d_ang = (ang - a_mid).rem_euclid(TAU);
            if d_ang > std::f64::consts::PI {
                d_ang -= TAU;
            }
            let f = (0.5 + d_ang / da).clamp(0.0, 1.0);
            let u = if f <= 0.5 {
                let a = 2.0 * theta * (2.0 * f);
                let s = 0.5 * (1.0 + ((a - theta) * 0.5).tan() / tan_half_theta);
                0.5 * s
            } else {
                let a = 2.0 * theta * (2.0 * f - 1.0);
                let s = 0.5 * (1.0 + ((a - theta) * 0.5).tan() / tan_half_theta);
                0.5 + 0.5 * s
            };
            Point2::new(u.clamp(0.0, 1.0), v)
        };
        let line_pc = |eid: EntityId, u_const: f64| -> Option<cadio_model::PCurve> {
            let e = sink.edges.iter().find(|e| e.id == eid)?;
            let cv = sink.curves.get(e.curve.0)?;
            let v0 = ((cv.point_at(0.0) - origin).dot(axis_u) - z0) / (z1 - z0);
            let v1 = ((cv.point_at(1.0) - origin).dot(axis_u) - z0) / (z1 - z0);
            Some(cadio_model::PCurve::Line2 {
                from: Point2::new(u_const, v0),
                to: Point2::new(u_const, v1),
            })
        };
        let curve_pc = |eid: EntityId| -> Option<cadio_model::PCurve> {
            let e = sink.edges.iter().find(|e| e.id == eid)?;
            let cv = sink.curves.get(e.curve.0)?;
            let n_pc = 96usize;
            let pts_uv: Vec<Point2> = (0..=n_pc)
                .map(|i| uv_of(cv.point_at(i as f64 / n_pc as f64)))
                .collect();
            let sp_pc = 48usize;
            let n_u_pc = sp_pc + 3;
            let ctrl_3d = fit_uniform_cubic(
                |t| {
                    let s = (t.clamp(0.0, 1.0) * n_pc as f64).min(n_pc as f64);
                    let idx = (s.floor() as usize).min(n_pc - 1);
                    let frac = s - idx as f64;
                    let x = pts_uv[idx].x + (pts_uv[idx + 1].x - pts_uv[idx].x) * frac;
                    let y = pts_uv[idx].y + (pts_uv[idx + 1].y - pts_uv[idx].y) * frac;
                    Point3::new(x, y, 0.0)
                },
                sp_pc,
            )
            .ok()?;
            let ctrl_2d: Vec<Point2> = ctrl_3d.into_iter().map(|p| Point2::new(p.x, p.y)).collect();
            let knots_pc = uniform_cubic_knots(sp_pc);
            let nc2 =
                cadio_model::NurbsCurve2::new(3, ctrl_2d, vec![1.0; n_u_pc], knots_pc).ok()?;
            Some(cadio_model::PCurve::Nurbs2(nc2))
        };
        let pc_eb = curve_pc(eb);
        let pc_sb = line_pc(sw_b, 1.0);
        let pc_ea = curve_pc(ea);
        let pc_sa = line_pc(sw_a, 0.0);
        let sref = sink.push_surface(sdef);
        let coedges = if edge_sense_in_ribbon == Sense::Forward {
            vec![
                Coedge {
                    edge: eb,
                    sense: Sense::Forward,
                    pcurve: pc_eb,
                },
                Coedge {
                    edge: sw_b,
                    sense: Sense::Forward,
                    pcurve: pc_sb,
                },
                Coedge {
                    edge: ea,
                    sense: Sense::Reversed,
                    pcurve: pc_ea,
                },
                Coedge {
                    edge: sw_a,
                    sense: Sense::Reversed,
                    pcurve: pc_sa,
                },
            ]
        } else {
            vec![
                Coedge {
                    edge: sw_a,
                    sense: Sense::Forward,
                    pcurve: pc_sa,
                },
                Coedge {
                    edge: ea,
                    sense: Sense::Forward,
                    pcurve: pc_ea,
                },
                Coedge {
                    edge: sw_b,
                    sense: Sense::Reversed,
                    pcurve: pc_sb,
                },
                Coedge {
                    edge: eb,
                    sense: Sense::Reversed,
                    pcurve: pc_eb,
                },
            ]
        };
        Some(Face {
            id: sink.builder.id(),
            surface: sref,
            sense,
            loops: vec![Loop {
                coedges,
                split: None,
                internal: false,
            }],
            domain: Some(dom),
            tolerance,
        })
    };
    let w0 = make_cyl_half(sink, a0, da0, e_bot_0, e0, ew_0, ew_1)?;
    let w1 = make_cyl_half(sink, a0 + da0, da1, e_bot_1, e1, ew_1, ew_0)?;
    let w0_bot_sense = w0
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == e_bot_0)
        .map_or(Sense::Forward, |c| c.sense);
    let old_bot_sense = body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| f.id != face.id)
        .flat_map(|f| f.loops.iter())
        .flat_map(|l| l.coedges.iter())
        .find(|c| c.edge == other_e_id)
        .map_or(Sense::Forward, |c| c.sense);
    let bot_flipped = old_bot_sense == w0_bot_sense;
    *face = w0;
    Some((w1, (other_e_id, [e_bot_0, e_bot_1], bot_flipped)))
}
