use super::*;

/// Tritangent 3-face fillet: rolls a variable-radius ball tangent to `face_a`, `face_b`, and
/// `face_c_remove`, removes `face_c_remove`, trims `face_a` and `face_b` to the contact rails,
/// and sews the resulting blend face into a closed solid.
pub fn fillet_tritangent(
    body: &Body,
    face_a: EntityId,
    face_b: EntityId,
    face_c_remove: EntityId,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;

    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a tritangent fillet rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    if face_a == face_b || face_a == face_c_remove || face_b == face_c_remove {
        return Err(KernelError::Degenerate {
            what: "a tritangent fillet needs three distinct faces",
        });
    }
    let fa = find_face(body, face_a).ok_or(KernelError::Degenerate {
        what: "tritangent fillet names a face_a this body does not have",
    })?;
    let fb = find_face(body, face_b).ok_or(KernelError::Degenerate {
        what: "tritangent fillet names a face_b this body does not have",
    })?;
    let fc = find_face(body, face_c_remove).ok_or(KernelError::Degenerate {
        what: "tritangent fillet names a face_c_remove this body does not have",
    })?;
    let surf_a = body
        .surface(fa.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_a states no surface",
        })?
        .clone();
    let surf_b = body
        .surface(fb.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_b states no surface",
        })?
        .clone();
    let surf_c = body
        .surface(fc.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_c_remove states no surface",
        })?
        .clone();

    let tol = stated(body, tolerance);
    let index = body.index();
    let find_shared = |f1: EntityId, f2: EntityId| -> Option<EntityId> {
        body.edges
            .iter()
            .find(|e| {
                let fs = index.faces_of_edge(e.id);
                fs.contains(&f1) && fs.contains(&f2)
            })
            .map(|e| e.id)
    };
    let e_ac_id = find_shared(face_a, face_c_remove).ok_or_else(|| {
        refuse("tritangent fillet requires face_a and face_c_remove to share an edge")
    })?;
    let e_bc_id = find_shared(face_b, face_c_remove).ok_or_else(|| {
        refuse("tritangent fillet requires face_b and face_c_remove to share an edge")
    })?;
    let e_ac = body.edge(e_ac_id).ok_or(KernelError::Degenerate {
        what: "missing shared edge e_ac",
    })?;
    let e_bc = body.edge(e_bc_id).ok_or(KernelError::Degenerate {
        what: "missing shared edge e_bc",
    })?;
    let c_ac = body
        .curve(e_ac.curve)
        .ok_or(KernelError::Degenerate {
            what: "missing curve on e_ac",
        })?
        .clone();
    let c_bc = body
        .curve(e_bc.curve)
        .ok_or(KernelError::Degenerate {
            what: "missing curve on e_bc",
        })?
        .clone();

    let closed = e_ac.vertices[0] == e_ac.vertices[1] && e_bc.vertices[0] == e_bc.vertices[1];
    let bc_flip = c_bc.point_at(1.0).distance(c_ac.point_at(0.0))
        < c_bc.point_at(0.0).distance(c_ac.point_at(0.0));
    let eval_bc = |s: f64| -> Point3 {
        let u = if bc_flip { 1.0 - s } else { s };
        c_bc.point_at(u)
    };
    let spine_pt = |s: f64| -> Point3 { c_ac.point_at(s).midpoint(eval_bc(s)) };

    // Determine signs (convex = -1, concave = +1) at midpoint s = 0.5
    let p_mid_ac = c_ac.point_at(0.5);
    let p_mid_bc = eval_bc(0.5);
    let _t_mid = (spine_pt(0.501) - spine_pt(0.499))
        .normalized()
        .ok_or_else(|| refuse("tritangent spine has degenerate tangent at midpoint"))?;
    let proj_a0 = surf_a
        .closest_point(p_mid_ac, fa.domain, tol.linear())
        .ok_or_else(|| refuse("tritangent cannot project onto face_a"))?;
    let proj_b0 = surf_b
        .closest_point(p_mid_bc, fb.domain, tol.linear())
        .ok_or_else(|| refuse("tritangent cannot project onto face_b"))?;
    let proj_c0 = surf_c
        .closest_point(spine_pt(0.5), fc.domain, tol.linear())
        .ok_or_else(|| refuse("tritangent cannot project onto face_c_remove"))?;
    let na_mid = outward_normal_at(&surf_a, fa.sense, proj_a0.u, proj_a0.v)
        .ok_or_else(|| refuse("degenerate normal on face_a"))?;
    let nb_mid = outward_normal_at(&surf_b, fb.sense, proj_b0.u, proj_b0.v)
        .ok_or_else(|| refuse("degenerate normal on face_b"))?;
    let nc_mid = outward_normal_at(&surf_c, fc.sense, proj_c0.u, proj_c0.v)
        .ok_or_else(|| refuse("degenerate normal on face_c_remove"))?;

    let span_c = p_mid_bc - p_mid_ac;
    let in_c_a = (span_c - nc_mid * span_c.dot(nc_mid))
        .normalized()
        .unwrap_or(na_mid * -1.0);
    let sign_a = if in_c_a.dot(na_mid) < 0.0 { -1.0 } else { 1.0 };
    let sign_b = if (in_c_a * -1.0).dot(nb_mid) < 0.0 {
        -1.0
    } else {
        1.0
    };
    let sign_c = if in_c_a.dot(na_mid) < 0.0 { -1.0 } else { 1.0 };

    // Solve (O(s), r(s)) at each station s_k via 4x4 Newton-Raphson
    let n_samples = adaptive_spine_samples(spine_pt, None, closed, tol);
    let mut centers = Vec::with_capacity(n_samples + 1);
    let mut qa_pts = Vec::with_capacity(n_samples + 1);
    let mut qb_pts = Vec::with_capacity(n_samples + 1);
    let mut qc_pts = Vec::with_capacity(n_samples + 1);
    let mut prev_sol: Option<(Point3, f64)> = None;

    for k in 0..=n_samples {
        let s = k as f64 / n_samples as f64;
        let pk = spine_pt(s);
        let h = 1e-4;
        let tk = if closed {
            let sm = if s - h < 0.0 { s - h + 1.0 } else { s - h };
            let sp = if s + h > 1.0 { s + h - 1.0 } else { s + h };
            (spine_pt(sp) - spine_pt(sm)).normalized()
        } else {
            (spine_pt((s + h).min(1.0)) - spine_pt((s - h).max(0.0))).normalized()
        }
        .ok_or_else(|| refuse("tritangent spine has degenerate tangent"))?;

        let (mut c, mut r) = if let Some((pc, pr)) = prev_sol {
            (pc + (pk - spine_pt((k - 1) as f64 / n_samples as f64)), pr)
        } else {
            let pa0 = surf_a
                .closest_point(c_ac.point_at(s), fa.domain, tol.linear())
                .ok_or_else(|| refuse("closest_point failed on face_a"))?;
            let pb0 = surf_b
                .closest_point(eval_bc(s), fb.domain, tol.linear())
                .ok_or_else(|| refuse("closest_point failed on face_b"))?;
            let pc0 = surf_c
                .closest_point(pk, fc.domain, tol.linear())
                .ok_or_else(|| refuse("closest_point failed on face_c_remove"))?;
            let na0 = outward_normal_at(&surf_a, fa.sense, pa0.u, pa0.v).unwrap_or(na_mid);
            let nb0 = outward_normal_at(&surf_b, fb.sense, pb0.u, pb0.v).unwrap_or(nb_mid);
            let nc0 = outward_normal_at(&surf_c, fc.sense, pc0.u, pc0.v).unwrap_or(nc_mid);
            let init = solve4([
                [
                    na0.x,
                    na0.y,
                    na0.z,
                    -sign_a,
                    na0.dot(Vector3::from(pa0.point)),
                ],
                [
                    nb0.x,
                    nb0.y,
                    nb0.z,
                    -sign_b,
                    nb0.dot(Vector3::from(pb0.point)),
                ],
                [
                    nc0.x,
                    nc0.y,
                    nc0.z,
                    -sign_c,
                    nc0.dot(Vector3::from(pc0.point)),
                ],
                [tk.x, tk.y, tk.z, 0.0, tk.dot(Vector3::from(pk))],
            ])
            .ok_or_else(|| {
                refuse("tritangent faces are linearly dependent so no rolling ball fits all three")
            })?;
            (
                Point3::new(init[0], init[1], init[2]),
                init[3].abs().max(tol.linear()),
            )
        };

        let mut qa = c_ac.point_at(s);
        let mut qb = eval_bc(s);
        let mut qc = pk;
        let mut converged = false;
        for _ in 0..24 {
            let pa = surf_a
                .closest_point(c, None, tol.linear() * 0.01)
                .ok_or_else(|| refuse("closest_point failed during tritangent Newton on face_a"))?;
            let pb = surf_b
                .closest_point(c, None, tol.linear() * 0.01)
                .ok_or_else(|| refuse("closest_point failed during tritangent Newton on face_b"))?;
            let pc = surf_c
                .closest_point(c, None, tol.linear() * 0.01)
                .ok_or_else(|| refuse("closest_point failed during tritangent Newton on face_c"))?;
            let na = outward_normal_at(&surf_a, fa.sense, pa.u, pa.v)
                .ok_or_else(|| refuse("degenerate normal on face_a"))?;
            let nb = outward_normal_at(&surf_b, fb.sense, pb.u, pb.v)
                .ok_or_else(|| refuse("degenerate normal on face_b"))?;
            let nc = outward_normal_at(&surf_c, fc.sense, pc.u, pc.v)
                .ok_or_else(|| refuse("degenerate normal on face_c"))?;
            qa = pa.point;
            qb = pb.point;
            qc = pc.point;
            let f0 = (c - qa).dot(na) - sign_a * r;
            let f1 = (c - qb).dot(nb) - sign_b * r;
            let f2 = (c - qc).dot(nc) - sign_c * r;
            let f3 = (c - pk).dot(tk);
            let err = f0.abs().max(f1.abs()).max(f2.abs()).max(f3.abs());
            if err <= tol.linear() * 1e-2 {
                converged = true;
                break;
            }
            let Some(delta) = solve4([
                [na.x, na.y, na.z, -sign_a, -f0],
                [nb.x, nb.y, nb.z, -sign_b, -f1],
                [nc.x, nc.y, nc.z, -sign_c, -f2],
                [tk.x, tk.y, tk.z, 0.0, -f3],
            ]) else {
                break;
            };
            c = Point3::new(c.x + delta[0], c.y + delta[1], c.z + delta[2]);
            r = (r + delta[3]).max(tol.linear());
        }
        if !converged || !(r.is_finite() && r > tol.linear()) {
            return Err(refuse(format!(
                "tritangent rolling ball failed to converge at s={s:.3}"
            )));
        }
        prev_sol = Some((c, r));
        centers.push(c);
        qa_pts.push(qa);
        qb_pts.push(qb);
        qc_pts.push(qc);
    }

    if closed {
        centers[n_samples] = centers[0];
        qa_pts[n_samples] = qa_pts[0];
        qb_pts[n_samples] = qb_pts[0];
        qc_pts[n_samples] = qc_pts[0];
    }

    let eval_piecewise = |pts: &[Point3], t: f64| -> Point3 {
        let s = (t.clamp(0.0, 1.0) * (pts.len() - 1) as f64).min((pts.len() - 1) as f64);
        let idx = (s.floor() as usize).min(pts.len() - 2);
        let frac = s - idx as f64;
        Point3::new(
            pts[idx].x + (pts[idx + 1].x - pts[idx].x) * frac,
            pts[idx].y + (pts[idx + 1].y - pts[idx].y) * frac,
            pts[idx].z + (pts[idx + 1].z - pts[idx].z) * frac,
        )
    };

    let spans = n_samples.clamp(6, 24);
    let n_u = spans + 3;
    let knots_u = uniform_cubic_knots(spans);
    let ctrl_a = fit_uniform_cubic(|t| eval_piecewise(&qa_pts, t), spans)?;
    let ctrl_b = fit_uniform_cubic(|t| eval_piecewise(&qb_pts, t), spans)?;
    let ctrl_qc = fit_uniform_cubic(|t| eval_piecewise(&qc_pts, t), spans)?;
    let ctrl_c = fit_uniform_cubic(|t| eval_piecewise(&centers, t), spans)?;
    let rail_a_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(3, ctrl_a.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "tritangent rail A construction failed",
            },
        )?,
    );
    let rail_b_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(3, ctrl_b.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "tritangent rail B construction failed",
            },
        )?,
    );
    // 2-span rational quadratic NURBS in `v` through `[qa, m1, qc, m2, qb]` so 180 deg
    // full-round fillets (parallel face_a / face_b) are represented exactly without singularity.
    let knots_v = vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
    let mut control = Vec::with_capacity(n_u);
    let mut weights = Vec::with_capacity(n_u);
    for i in 0..n_u {
        let r_i = ctrl_a[i].distance(ctrl_c[i]).max(tol.linear());
        let d0 = (ctrl_a[i] - ctrl_c[i]).normalized().unwrap_or(na_mid);
        let dc = (ctrl_qc[i] - ctrl_c[i]).normalized().unwrap_or(nc_mid);
        let d2 = (ctrl_b[i] - ctrl_c[i]).normalized().unwrap_or(nb_mid);
        let w1 = (0.5 * (1.0 + d0.dot(dc))).max(1e-6).sqrt();
        let w2 = (0.5 * (1.0 + dc.dot(d2))).max(1e-6).sqrt();
        let bis1 = (d0 + dc).normalized().unwrap_or(d0);
        let bis2 = (dc + d2).normalized().unwrap_or(dc);
        let m1 = ctrl_c[i] + bis1 * (r_i / w1);
        let m2 = ctrl_c[i] + bis2 * (r_i / w2);
        control.push(vec![ctrl_a[i], m1, ctrl_qc[i], m2, ctrl_b[i]]);
        weights.push(vec![1.0, w1, 1.0, w2, 1.0]);
    }
    let end_c0 = control[0].clone();
    let end_w0 = weights[0].clone();
    let end_c1 = control[n_u - 1].clone();
    let end_w1 = weights[n_u - 1].clone();
    let mut rib_nurbs =
        NurbsSurface::new(3, 2, control, weights, knots_u, knots_v).map_err(|_| {
            KernelError::Degenerate {
                what: "tritangent NURBS ribbon construction failed",
            }
        })?;
    for side in [
        crate::nurbs_ops::SurfaceSide::LowV,
        crate::nurbs_ops::SurfaceSide::HighV,
    ] {
        extrapolate_surface_if_low_span(&mut rib_nurbs, side, 0.05);
    }
    let (r_du, r_dv) = rib_nurbs.domain();
    let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
    let rib_surf = SurfaceDef::Nurbs(Box::new(rib_nurbs));
    let rib_n_mid = rib_surf
        .eval(0.5 * (r_du[0] + r_du[1]), r_dv[0])
        .normal
        .normalized()
        .unwrap_or(na_mid);
    let rib_sense = if rib_n_mid.dot(na_mid) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance: tol,
        vertices: body.vertices.clone(),
        edges: body.edges.clone(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let va0 = sink.vertex_at(rail_a_curve.point_at(0.0));
    let va1 = if closed {
        va0
    } else {
        sink.vertex_at(rail_a_curve.point_at(1.0))
    };
    let vb0 = sink.vertex_at(rail_b_curve.point_at(0.0));
    let vb1 = if closed {
        vb0
    } else {
        sink.vertex_at(rail_b_curve.point_at(1.0))
    };
    let rail_edge_a = sink.push_edge(rail_a_curve.clone(), [va0, va1]);
    let rail_edge_b = sink.push_edge(rail_b_curve.clone(), [vb0, vb1]);

    // Shorten boundary edges of `fa` and `fb` that met `e_ac` / `e_bc` to end at `va0/va1` and `vb0/vb1`.
    let v_ac_start = if c_ac.point_at(0.0).distance(
        body.vertex(e_ac.vertices[0])
            .map_or(c_ac.point_at(0.0), |v| v.point),
    ) <= tol.linear() * 16.0
    {
        e_ac.vertices[0]
    } else {
        e_ac.vertices[1]
    };
    let v_ac_end = if v_ac_start == e_ac.vertices[0] {
        e_ac.vertices[1]
    } else {
        e_ac.vertices[0]
    };
    let v_bc_start = if eval_bc(0.0).distance(
        body.vertex(e_bc.vertices[0])
            .map_or(eval_bc(0.0), |v| v.point),
    ) <= tol.linear() * 16.0
    {
        e_bc.vertices[0]
    } else {
        e_bc.vertices[1]
    };
    let v_bc_end = if v_bc_start == e_bc.vertices[0] {
        e_bc.vertices[1]
    } else {
        e_bc.vertices[0]
    };

    if !closed {
        let mut rewire_vertex = |old_v: EntityId, new_v: EntityId, new_pt: Point3| {
            for e in &mut sink.edges {
                if e.id == e_ac_id || e.id == e_bc_id || e.id == rail_edge_a || e.id == rail_edge_b
                {
                    continue;
                }
                let mut changed = false;
                for v in &mut e.vertices {
                    if *v == old_v {
                        *v = new_v;
                        changed = true;
                    }
                }
                if changed {
                    let p0 = sink
                        .vertices
                        .iter()
                        .find(|v| v.id == e.vertices[0])
                        .map_or(new_pt, |v| v.point);
                    let p1 = sink
                        .vertices
                        .iter()
                        .find(|v| v.id == e.vertices[1])
                        .map_or(new_pt, |v| v.point);
                    let cref = CurveRef(sink.curves.len());
                    sink.curves.push(line_between(p0, p1));
                    e.curve = cref;
                }
            }
        };
        rewire_vertex(v_ac_start, va0, rail_a_curve.point_at(0.0));
        rewire_vertex(v_ac_end, va1, rail_a_curve.point_at(1.0));
        rewire_vertex(v_bc_start, vb0, rail_b_curve.point_at(0.0));
        rewire_vertex(v_bc_end, vb1, rail_b_curve.point_at(1.0));
    }

    let end_arc_knots = vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
    let end_arc_0_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(2, end_c0, end_w0, end_arc_knots.clone()).map_err(|_| {
            KernelError::Degenerate {
                what: "tritangent end arc 0 failed",
            }
        })?,
    );
    let end_arc_0 = sink.push_edge(end_arc_0_curve, [va0, vb0]);
    let end_arc_1 = if closed {
        end_arc_0
    } else {
        let c1 = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(2, end_c1, end_w1, end_arc_knots).map_err(|_| {
                KernelError::Degenerate {
                    what: "tritangent end arc 1 failed",
                }
            })?,
        );
        sink.push_edge(c1, [va1, vb1])
    };

    let replace_edge_in = |face: &Face, old_e: EntityId, new_e: EntityId, flip: bool| -> Face {
        let mut out = face.clone();
        for l in &mut out.loops {
            for c in &mut l.coedges {
                if c.edge == old_e {
                    c.edge = new_e;
                    if flip {
                        c.sense = c.sense.flipped();
                    }
                }
                c.pcurve = None;
            }
        }
        out
    };
    let new_fa = replace_edge_in(fa, e_ac_id, rail_edge_a, false);
    let new_fb = replace_edge_in(fb, e_bc_id, rail_edge_b, bc_flip);

    let ra_sense = new_fa
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == rail_edge_a)
        .map_or(Sense::Forward, |c| c.sense.flipped());
    let rb_sense = new_fb
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == rail_edge_b)
        .map_or(Sense::Reversed, |c| c.sense.flipped());

    let rib_surf_ref = sink.push_surface(rib_surf);
    let rib_face = Face {
        id: sink.builder.id(),
        surface: rib_surf_ref,
        sense: rib_sense,
        loops: vec![Loop {
            coedges: vec![
                Coedge {
                    edge: rail_edge_a,
                    sense: ra_sense,
                    pcurve: None,
                },
                Coedge {
                    edge: if ra_sense == Sense::Forward {
                        end_arc_1
                    } else {
                        end_arc_0
                    },
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: rail_edge_b,
                    sense: rb_sense,
                    pcurve: None,
                },
                Coedge {
                    edge: if ra_sense == Sense::Forward {
                        end_arc_0
                    } else {
                        end_arc_1
                    },
                    sense: Sense::Reversed,
                    pcurve: None,
                },
            ],
            split: None,
            internal: false,
        }],
        domain: Some(rib_dom),
        tolerance: tol,
    };

    // Identify end-cap edges of `face_c_remove` (other than `e_ac_id` and `e_bc_id`)
    let fc_other_edges: Vec<EntityId> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .filter(|&eid| eid != e_ac_id && eid != e_bc_id)
        .collect();

    let mut occupants: Vec<Vec<Face>> = Vec::with_capacity(body.shells.len());
    let mut rib_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len());
        for f in &shell.faces {
            if f.id == face_c_remove {
                rib_shell = s_idx;
                continue;
            } else if f.id == face_a {
                faces_out.push(new_fa.clone());
            } else if f.id == face_b {
                faces_out.push(new_fb.clone());
            } else {
                let mut f_cloned = f.clone();
                for &old_e in &fc_other_edges {
                    if let Some(edge_obj) = sink.edges.iter().find(|e| e.id == old_e) {
                        let [ev0, ev1] = edge_obj.vertices;
                        let target = if (ev0 == va0 && ev1 == vb0) || (ev0 == vb0 && ev1 == va0) {
                            Some((end_arc_0, ev0 == vb0))
                        } else if (ev0 == va1 && ev1 == vb1) || (ev0 == vb1 && ev1 == va1) {
                            Some((end_arc_1, ev0 == vb1))
                        } else {
                            None
                        };
                        if let Some((arc_e, flip)) = target {
                            f_cloned = replace_edge_in(&f_cloned, old_e, arc_e, flip);
                        }
                    }
                }
                for l in &mut f_cloned.loops {
                    for c in &mut l.coedges {
                        c.pcurve = None;
                    }
                }
                ensure_face_pcurves(&sink, &mut f_cloned, tolerance);
                faces_out.push(f_cloned);
            }
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(rib_shell) {
        shell.push(rib_face);
    }

    let mut gone = Vec::new();
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|f| f.loops.iter())
        .flat_map(|l| l.coedges.iter())
        .map(|c| c.edge.value())
        .collect();
    sink.edges.retain(|e| {
        if live.contains(&e.id.value()) {
            true
        } else {
            gone.push(e.id);
            false
        }
    });
    let live_v: BTreeSet<u64> = sink
        .edges
        .iter()
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    sink.vertices.retain(|v| live_v.contains(&v.id.value()));

    let mut journal = sink.builder.take_journal().unwrap_or_default();
    journal.deleted(face_c_remove);
    for e in gone {
        journal.deleted(e);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: rebuilt_shells(body, occupants)?,
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance: tol,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    grade_blend_tolerance_order(&mut out, &journal);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}
