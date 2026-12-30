use super::*;

// Split any periodic 2-loop Cylinder (`new_face_a` or `new_face_b`) whose rail wraps `TAU`
// into two non-periodic 180° NURBS half-cylinder faces so `tessellate::trimmed_patch_cached`
// stitches every edge from `edge_cache` watertightly.
type SplitRimPair = (EntityId, [EntityId; 2], bool);
/// Split a periodic 2-loop `Cylinder` or `Torus` face whose rail wraps `TAU` into two
/// non-periodic 180° half-faces so `tessellate` and `validate` stitch every shared rim watertightly.
#[allow(clippy::too_many_arguments)]
pub(super) fn split_periodic_face(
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
    split_periodic_cyl_face(
        body,
        sink,
        face,
        surf,
        excluded_edges,
        r0_nurbs,
        r1_nurbs,
        e0,
        e1,
        v0,
        v1,
        edge_sense_in_ribbon,
    )
    .or_else(|| {
        split_periodic_torus_face(
            body,
            sink,
            face,
            surf,
            excluded_edges,
            r0_nurbs,
            r1_nurbs,
            e0,
            e1,
            v0,
            v1,
            edge_sense_in_ribbon,
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn split_periodic_cyl_face(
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
            .closest_point(p_mid, None, tolerance.linear())
            .map_or(mid_radial, |pr| sdef.eval(pr.u, pr.v).normal);
        let sense = if n_eval.dot(mid_radial) >= 0.0 {
            face_sense
        } else {
            face_sense.flipped()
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
            crate::nurbs::fit::on_surface(&sdef, cv, tolerance.linear())
        };
        let pc_eb = Some(curve_pc(eb)?);
        let pc_sb = line_pc(sw_b, 1.0);
        let pc_ea = Some(curve_pc(ea)?);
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

/// Split a periodic 2-loop `SurfaceDef::Torus` face whose filleted tube-section rim wraps `v` by
/// `TAU` into two non-periodic 180° analytic half-torus faces joined by exact constant-`v`
/// circular seam arcs.
#[allow(clippy::too_many_arguments)]
pub(super) fn split_periodic_torus_face(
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
    let tolerance = sink.tolerance;
    let SurfaceDef::Torus {
        centre,
        axis,
        major_radius,
        minor_radius,
    } = *surf
    else {
        return None;
    };
    if major_radius <= minor_radius + tolerance.linear() * 16.0
        || minor_radius <= tolerance.linear() * 16.0
    {
        return None;
    }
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
    if sink.edges[other_idx].vertices[0] != sink.edges[other_idx].vertices[1] {
        return None;
    }
    let other_curve = sink.curves.get(sink.edges[other_idx].curve.0)?.clone();
    let CurveDef::Circle {
        centre: c_bot,
        radius: r_bot,
        ..
    } = other_curve
    else {
        return None;
    };

    let (right, up) = CurveDef::basis(axis_u);
    let uv_of = |p: Point3| -> (f64, f64) {
        let d = p - centre;
        let u = d.dot(up).atan2(d.dot(right));
        let radial = right * u.cos() + up * u.sin();
        let v = d.dot(axis_u).atan2(d.dot(radial) - major_radius);
        (u, v)
    };
    let torus_pt = |u: f64, v: f64| -> Point3 {
        let radial = right * u.cos() + up * u.sin();
        let ring = major_radius + minor_radius * v.cos();
        centre + radial * ring + axis_u * (minor_radius * v.sin())
    };
    let unwrap_near = |mut ang: f64, target: f64| -> f64 {
        while ang - target > std::f64::consts::PI {
            ang -= TAU;
        }
        while target - ang > std::f64::consts::PI {
            ang += TAU;
        }
        ang
    };

    // Confirm the rim wraps the minor tube angle `v` by ~TAU while `u` stays within a partial arc.
    let (u0_init, v0_init) = uv_of(r0_nurbs.point_at(0.0));
    let mut prev_u = u0_init;
    let mut prev_v = v0_init;
    let mut u_rail_min = u0_init;
    let mut u_rail_max = u0_init;
    for curve_half in [r0_nurbs, r1_nurbs] {
        for i in 1..=16 {
            let (u_raw, v_raw) = uv_of(curve_half.point_at(i as f64 / 16.0));
            let u = unwrap_near(u_raw, prev_u);
            let v = unwrap_near(v_raw, prev_v);
            u_rail_min = u_rail_min.min(u);
            u_rail_max = u_rail_max.max(u);
            prev_u = u;
            prev_v = v;
        }
    }
    let dv_total = (prev_v - v0_init).abs();
    if (dv_total - TAU).abs() > 0.25 || (u_rail_max - u_rail_min) >= std::f64::consts::PI {
        return None;
    }

    let (u_a0_raw, v_a0) = uv_of(r0_nurbs.point_at(0.0));
    let (_, v_a_mid) = uv_of(r0_nurbs.point_at(0.5));
    let (u_a1_raw, v_a1) = uv_of(r0_nurbs.point_at(1.0));
    let d_to_mid = (v_a_mid - v_a0).rem_euclid(TAU);
    let dv0 = if d_to_mid <= std::f64::consts::PI {
        let mut d = (v_a1 - v_a0).rem_euclid(TAU);
        if d < 1e-6 {
            d = TAU;
        }
        d
    } else {
        let mut d = (v_a1 - v_a0).rem_euclid(TAU) - TAU;
        if d > -1e-6 {
            d = -TAU;
        }
        d
    };
    let dv1 = if dv0 > 0.0 { TAU - dv0 } else { -TAU - dv0 };
    if dv0.abs() < 0.2 || dv0.abs() > TAU - 0.2 {
        return None;
    }

    let u_other_raw = (c_bot - centre).dot(up).atan2((c_bot - centre).dot(right));
    let u_other = if let Some(d) = face.domain {
        unwrap_near(u_other_raw, 0.5 * (d.u0 + d.u1))
    } else {
        u_other_raw
    };
    let u_a0 = unwrap_near(u_a0_raw, u_other);
    let u_a1 = unwrap_near(u_a1_raw, u_other);
    let du0 = u_a0 - u_other;
    let du1 = u_a1 - u_other;
    if du0 * du1 <= 0.0
        || du0.abs() <= 1e-5
        || du1.abs() <= 1e-5
        || du0.abs() >= std::f64::consts::PI
        || du1.abs() >= std::f64::consts::PI
    {
        return None;
    }

    let tol_check = (tolerance.linear() * 64.0).max(1e-4);
    let p_b0 = torus_pt(u_other, v_a0);
    let p_b_mid = torus_pt(u_other, v_a0 + 0.5 * dv0);
    let p_b1 = torus_pt(u_other, v_a0 + dv0);
    if (p_b0.distance(c_bot) - r_bot).abs() > tol_check
        || (p_b1.distance(c_bot) - r_bot).abs() > tol_check
        || (p_b_mid.distance(c_bot) - r_bot).abs() > tol_check
    {
        return None;
    }
    let n_c = (p_b0 - c_bot).cross(p_b_mid - c_bot).normalized()?;
    let (b_right, b_up) = CurveDef::basis(n_c);
    let s_bot_0 = (p_b0 - c_bot).dot(b_up).atan2((p_b0 - c_bot).dot(b_right));
    let c_bot_0 = CurveDef::Circle {
        centre: c_bot,
        normal: n_c,
        radius: r_bot,
        start: s_bot_0,
        span: dv0.abs(),
    };
    let c_bot_1 = CurveDef::Circle {
        centre: c_bot,
        normal: n_c,
        radius: r_bot,
        start: s_bot_0 + dv0.abs(),
        span: TAU - dv0.abs(),
    };
    if c_bot_0.point_at(0.0).distance(p_b0) > tol_check
        || c_bot_0.point_at(1.0).distance(p_b1) > tol_check
    {
        return None;
    }

    let p_r0 = sink.point_of(v0).unwrap_or_else(|| r0_nurbs.point_at(0.0));
    let p_r1 = sink.point_of(v1).unwrap_or_else(|| r0_nurbs.point_at(1.0));
    let make_seam_arc = |v_ang: f64, du: f64, p_start: Point3, p_end: Point3| -> Option<CurveDef> {
        let ring = major_radius + minor_radius * v_ang.cos();
        if ring <= tolerance.linear() * 16.0 {
            return None;
        }
        let c_seam = centre + axis_u * (minor_radius * v_ang.sin());
        let n_seam = if du >= 0.0 { axis_u } else { axis_u * -1.0 };
        let (sr, su) = CurveDef::basis(n_seam);
        let s0 = (p_start - c_seam).dot(su).atan2((p_start - c_seam).dot(sr));
        let arc = CurveDef::Circle {
            centre: c_seam,
            normal: n_seam,
            radius: ring,
            start: s0,
            span: du.abs(),
        };
        if arc.point_at(0.0).distance(p_start) > tol_check
            || arc.point_at(1.0).distance(p_end) > tol_check
        {
            return None;
        }
        Some(arc)
    };
    let seam_0 = make_seam_arc(v_a0, du0, p_b0, p_r0)?;
    let seam_1 = make_seam_arc(v_a0 + dv0, du1, p_b1, p_r1)?;

    let vb_0 = sink.vertex_at(p_b0);
    let vb_1 = sink.vertex_at(p_b1);
    let e_bot_0 = sink.push_edge(c_bot_0, [vb_0, vb_1]);
    let e_bot_1 = sink.push_edge(c_bot_1, [vb_1, vb_0]);
    let ew_0 = sink.push_edge(seam_0, [vb_0, v0]);
    let ew_1 = sink.push_edge(seam_1, [vb_1, v1]);

    let mut u_min = u_other.min(u_a0).min(u_a1);
    let mut u_max = u_other.max(u_a0).max(u_a1);
    for curve_half in [r0_nurbs, r1_nurbs] {
        for i in 0..=64 {
            let (u_raw, _) = uv_of(curve_half.point_at(i as f64 / 64.0));
            let u = unwrap_near(u_raw, 0.5 * (u_min + u_max));
            u_min = u_min.min(u);
            u_max = u_max.max(u);
        }
    }

    let surf_ref = face.surface;
    let face_sense = face.sense;
    let make_torus_half = |sink: &mut Sink,
                           v_start: f64,
                           dv: f64,
                           eb: EntityId,
                           ea: EntityId,
                           sw_a: EntityId,
                           sw_b: EntityId|
     -> Face {
        let v_lo = v_start.min(v_start + dv);
        let v_hi = v_start.max(v_start + dv);
        let coedges = if edge_sense_in_ribbon == Sense::Forward {
            vec![
                Coedge {
                    edge: eb,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: sw_b,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: ea,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
                Coedge {
                    edge: sw_a,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
            ]
        } else {
            vec![
                Coedge {
                    edge: sw_a,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: ea,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: sw_b,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
                Coedge {
                    edge: eb,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
            ]
        };
        Face {
            id: sink.builder.id(),
            surface: surf_ref,
            sense: face_sense,
            loops: vec![Loop {
                coedges,
                split: None,
                internal: false,
            }],
            domain: Some(Domain::new(u_min, u_max, v_lo, v_hi)),
            tolerance,
        }
    };

    let w0 = make_torus_half(sink, v_a0, dv0, e_bot_0, e0, ew_0, ew_1);
    let w1 = make_torus_half(sink, v_a0 + dv0, dv1, e_bot_1, e1, ew_1, ew_0);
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
