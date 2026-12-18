use super::*;

fn offset_cone_surface(
    body: &Body,
    face: &Face,
    apex: &Point3,
    axis: &Vector3,
    slope: f64,
    d_signed: f64,
    tolerance: Tolerance,
) -> Result<(SurfaceDef, Option<Domain>), KernelError> {
    let min_r = tolerance.linear().max(1e-9);
    let ax = axis.normalized().ok_or(KernelError::Degenerate {
        what: "cone axis is zero",
    })?;
    if !slope.is_finite() || slope.abs() <= 1e-12 {
        return Err(KernelError::Degenerate {
            what: "cone slope is zero",
        });
    }
    if !d_signed.is_finite() {
        return Err(KernelError::Degenerate {
            what: "cone offset distance is not finite",
        });
    }
    let delta_apex = -d_signed * (1.0 + slope * slope).sqrt() / slope;
    let new_apex = *apex + ax * delta_apex;
    // Verify non-apex vertices do not collapse past the cone apex.
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if let Some(edge) = body.edge(coedge.edge) {
                for vid in edge.vertices {
                    if let Some(v) = body.vertex(vid) {
                        if v.point.distance(*apex) <= min_r {
                            continue;
                        }
                        let along = (v.point - new_apex).dot(ax);
                        let new_r = slope * along;
                        if !new_r.is_finite() || new_r <= min_r {
                            return Err(KernelError::Degenerate {
                                what: "cone offset collapses past apex",
                            });
                        }
                    }
                }
            }
        }
    }
    let new_dom = face
        .domain
        .map(|dom| Domain::new(dom.u0, dom.u1, dom.v0 - delta_apex, dom.v1 - delta_apex));
    Ok((SurfaceDef::cone(new_apex, ax, slope), new_dom))
}

fn guard_nurbs_offset_curvature(patch: &NurbsSurface, d_signed: f64) -> Result<(), KernelError> {
    let ([u_low, u_high], [v_low, v_high]) = patch.domain();
    let check_steps = 10usize;
    for i in 0..=check_steps {
        let u = u_low + (u_high - u_low) * i as f64 / check_steps as f64;
        for j in 0..=check_steps {
            let v = v_low + (v_high - v_low) * j as f64 / check_steps as f64;
            let d2 = nurbs_ops::evaluate_surface_d2(patch, u, v);
            if d2.normal.length() <= 1e-12 {
                continue;
            }
            for k in d2.principal_curvatures {
                // Symmetric collapse guard from the supplied offset direction.
                if 1.0 - d_signed * k <= 1e-4 {
                    return Err(KernelError::Degenerate {
                        what: "NURBS surface offset collapses curvature",
                    });
                }
            }
        }
    }
    Ok(())
}

/// Validate that a signed offset of `surface` does not pass its local radius of curvature,
/// collapse an analytic radius, or leave the supported offset closure.
fn guard_offset_collapse(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    d_signed: f64,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    let min_r = tolerance.linear().max(1e-9);
    if !d_signed.is_finite() {
        return Err(KernelError::Degenerate {
            what: "offset distance is not finite",
        });
    }
    match surface {
        SurfaceDef::Plane { normal, .. } => {
            if normal.normalized().is_none() {
                return Err(KernelError::Degenerate {
                    what: "plane normal is zero",
                });
            }
            Ok(())
        }
        SurfaceDef::Cylinder { radius, .. } => {
            let new_radius = *radius + d_signed;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "cylinder offset collapses radius to zero or negative",
                });
            }
            Ok(())
        }
        SurfaceDef::Sphere { radius, .. } => {
            let new_radius = *radius + d_signed;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "sphere offset collapses radius to zero or negative",
                });
            }
            Ok(())
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            offset_cone_surface(body, face, apex, axis, *slope, d_signed, tolerance).map(|_| ())
        }
        SurfaceDef::Torus {
            major_radius,
            minor_radius,
            ..
        } => {
            let new_minor = *minor_radius + d_signed;
            if !new_minor.is_finite() || new_minor <= min_r {
                return Err(KernelError::Degenerate {
                    what: "torus offset collapses minor radius",
                });
            }
            if new_minor >= *major_radius - min_r {
                return Err(KernelError::Degenerate {
                    what: "torus offset becomes self-intersecting spindle",
                });
            }
            Ok(())
        }
        SurfaceDef::Nurbs(patch) => guard_nurbs_offset_curvature(patch, d_signed),
        SurfaceDef::Offset { base, distance } => {
            guard_offset_collapse(body, face, base, *distance + d_signed, tolerance)
        }
        SurfaceDef::Extrusion { .. } | SurfaceDef::Revolution { .. } => {
            Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Removal),
                "surface kind is outside the offset closure",
            ))
        }
    }
}

pub(super) fn offset_surface_def(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    distance: f64,
    tolerance: Tolerance,
) -> Result<(SurfaceDef, Option<Domain>), KernelError> {
    let min_r = tolerance.linear().max(1e-9);
    let sense_sign = match face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let d_signed = sense_sign * distance;

    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let n = normal.normalized().ok_or(KernelError::Degenerate {
                what: "plane normal is zero",
            })?;
            Ok((SurfaceDef::plane(*origin + n * d_signed, n), face.domain))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let new_radius = *radius + d_signed;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "cylinder offset collapses radius to zero or negative",
                });
            }
            Ok((
                SurfaceDef::cylinder(*origin, *axis, new_radius),
                face.domain,
            ))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let new_radius = *radius + d_signed;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "sphere offset collapses radius to zero or negative",
                });
            }
            Ok((SurfaceDef::sphere(*centre, new_radius), face.domain))
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            offset_cone_surface(body, face, apex, axis, *slope, d_signed, tolerance)
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let new_minor = *minor_radius + d_signed;
            if !new_minor.is_finite() || new_minor <= min_r {
                return Err(KernelError::Degenerate {
                    what: "torus offset collapses minor radius",
                });
            }
            if new_minor >= *major_radius - min_r {
                return Err(KernelError::Degenerate {
                    what: "torus offset becomes self-intersecting spindle",
                });
            }
            Ok((
                SurfaceDef::torus(*centre, *axis, *major_radius, new_minor),
                face.domain,
            ))
        }
        SurfaceDef::Nurbs(patch) => {
            guard_nurbs_offset_curvature(patch, d_signed)?;
            let off_surf = offset_nurbs_surface_or_exact(patch, d_signed, tolerance)?;
            Ok((off_surf, face.domain))
        }
        SurfaceDef::Offset { base, distance: d0 } => {
            let total = *d0 + d_signed;
            guard_offset_collapse(body, face, base, total, tolerance)?;
            Ok((simplify_offset(base, total), face.domain))
        }
        _ => Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "surface kind is outside the offset closure",
        )),
    }
}

pub(super) fn extend_offset_surface_for_trim(surface: &SurfaceDef) -> SurfaceDef {
    match surface {
        SurfaceDef::Nurbs(patch) => {
            let ([u0, u1], [v0, v1]) = patch.domain();
            let pu = ((u1 - u0) * 0.25).max(1e-3);
            let pv = ((v1 - v0) * 0.25).max(1e-3);
            extend_nurbs_surface_tangent(patch, pu, pu, pv, pv)
                .map(SurfaceDef::nurbs)
                .unwrap_or_else(|_| surface.clone())
        }
        SurfaceDef::Offset { base, distance } => {
            let ext_base = extend_offset_surface_for_trim(base);
            SurfaceDef::offset(ext_base, *distance)
        }
        _ => surface.clone(),
    }
}

/// Extend a clamped `NurbsSurface` linearly along its boundary tangents without altering
/// its geometry inside `[u_low, u_high] x [v_low, v_high]`.
fn extend_nurbs_surface_tangent(
    patch: &NurbsSurface,
    pad_u_low: f64,
    pad_u_high: f64,
    pad_v_low: f64,
    pad_v_high: f64,
) -> Result<NurbsSurface, KernelError> {
    let u_ext = extend_nurbs_axis_u(patch, pad_u_low, pad_u_high)?;
    extend_nurbs_axis_v(&u_ext, pad_v_low, pad_v_high)
}

fn extend_nurbs_axis_u(
    patch: &NurbsSurface,
    pad_low: f64,
    pad_high: f64,
) -> Result<NurbsSurface, KernelError> {
    let p = patch.degree_u;
    let nu = patch.control.len();
    let nv = patch.control[0].len();
    if p == 0 || nu <= p {
        return Ok(patch.clone());
    }
    let ([u_low, u_high], _) = patch.domain();
    let clamped_low = patch.knots_u[..=p]
        .iter()
        .all(|&k| (k - u_low).abs() <= 1e-12);
    let clamped_high = patch.knots_u[nu..]
        .iter()
        .all(|&k| (k - u_high).abs() <= 1e-12);
    if !clamped_low || !clamped_high {
        return Ok(patch.clone());
    }

    let mut knots_u = patch.knots_u.clone();
    let mut control = patch.control.clone();
    let mut weights = patch.weights.clone();

    if pad_low > 0.0 && knots_u[p + 1] > u_low + 1e-14 {
        let span0 = knots_u[p + 1] - u_low;
        let mut pre_ctrl = vec![vec![Point3::default(); nv]; p];
        let mut pre_wt = vec![vec![1.0; nv]; p];
        for j in 0..nv {
            let p0 = control[0][j];
            let p1 = control[1][j];
            let w0 = weights[0][j];
            let w1 = weights[1][j];
            let deriv = (Vector3::from(p1) - Vector3::from(p0)) * (w1 / w0 / span0);
            for (slot, k) in (1..=p).rev().enumerate() {
                let pt = p0 + deriv * (-(pad_low * k as f64 / p as f64));
                pre_ctrl[slot][j] = pt;
                pre_wt[slot][j] = w0;
            }
        }
        knots_u.remove(0);
        let mut new_knots = vec![u_low - pad_low; p + 1];
        new_knots.extend(knots_u);
        knots_u = new_knots;
        pre_ctrl.extend(control);
        pre_wt.extend(weights);
        control = pre_ctrl;
        weights = pre_wt;
    }

    let cur_nu = control.len();
    if pad_high > 0.0 && u_high > knots_u[cur_nu - 1] + 1e-14 {
        let span1 = u_high - knots_u[cur_nu - 1];
        let mut post_ctrl = vec![vec![Point3::default(); nv]; p];
        let mut post_wt = vec![vec![1.0; nv]; p];
        for j in 0..nv {
            let pn = control[cur_nu - 1][j];
            let pm = control[cur_nu - 2][j];
            let wn = weights[cur_nu - 1][j];
            let wm = weights[cur_nu - 2][j];
            let deriv = (Vector3::from(pn) - Vector3::from(pm)) * (wm / wn / span1);
            for k in 1..=p {
                let pt = pn + deriv * (pad_high * k as f64 / p as f64);
                post_ctrl[k - 1][j] = pt;
                post_wt[k - 1][j] = wn;
            }
        }
        knots_u.pop();
        knots_u.extend(std::iter::repeat_n(u_high + pad_high, p + 1));
        control.extend(post_ctrl);
        weights.extend(post_wt);
    }

    NurbsSurface::new(
        patch.degree_u,
        patch.degree_v,
        control,
        weights,
        knots_u,
        patch.knots_v.clone(),
    )
    .map_err(|_| KernelError::Degenerate {
        what: "extended NURBS surface is invalid",
    })
}

fn extend_nurbs_axis_v(
    patch: &NurbsSurface,
    pad_low: f64,
    pad_high: f64,
) -> Result<NurbsSurface, KernelError> {
    let nu = patch.control.len();
    let nv = patch.control[0].len();
    let transposed_ctrl: Vec<Vec<Point3>> = (0..nv)
        .map(|j| (0..nu).map(|i| patch.control[i][j]).collect())
        .collect();
    let transposed_wt: Vec<Vec<f64>> = (0..nv)
        .map(|j| (0..nu).map(|i| patch.weights[i][j]).collect())
        .collect();
    let trans = NurbsSurface::new(
        patch.degree_v,
        patch.degree_u,
        transposed_ctrl,
        transposed_wt,
        patch.knots_v.clone(),
        patch.knots_u.clone(),
    )
    .map_err(|_| KernelError::Degenerate {
        what: "transposed NURBS surface is invalid",
    })?;
    let ext = extend_nurbs_axis_u(&trans, pad_low, pad_high)?;
    let enu = ext.control.len();
    let env = ext.control[0].len();
    let back_ctrl: Vec<Vec<Point3>> = (0..env)
        .map(|j| (0..enu).map(|i| ext.control[i][j]).collect())
        .collect();
    let back_wt: Vec<Vec<f64>> = (0..env)
        .map(|j| (0..enu).map(|i| ext.weights[i][j]).collect())
        .collect();
    NurbsSurface::new(
        patch.degree_u,
        patch.degree_v,
        back_ctrl,
        back_wt,
        patch.knots_u.clone(),
        ext.knots_u,
    )
    .map_err(|_| KernelError::Degenerate {
        what: "extended NURBS surface is invalid",
    })
}

/// Collapse an offset of a canonical analytic surface into the shifted/resized canonical
/// surface, keeping `SurfaceDef::Offset` for free-form/general bases or collapsed radii.
pub fn simplify_offset(base: &SurfaceDef, distance: f64) -> SurfaceDef {
    if !distance.is_finite() {
        return SurfaceDef::offset(base.clone(), distance);
    }
    match base {
        SurfaceDef::Plane { origin, normal } => {
            if let Some(n) = normal.normalized() {
                SurfaceDef::plane(*origin + n * distance, n)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let new_radius = *radius + distance;
            if new_radius.is_finite() && new_radius > 1e-12 {
                SurfaceDef::cylinder(*origin, *axis, new_radius)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Sphere { centre, radius } => {
            let new_radius = *radius + distance;
            if new_radius.is_finite() && new_radius > 1e-12 {
                SurfaceDef::sphere(*centre, new_radius)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            if let Some(ax) = axis.normalized()
                && slope.is_finite()
                && slope.abs() > 1e-12
            {
                let delta_apex = -distance * (1.0 + slope * slope).sqrt() / *slope;
                SurfaceDef::cone(*apex + ax * delta_apex, ax, *slope)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let new_minor = *minor_radius + distance;
            if new_minor.is_finite() && new_minor > 1e-12 {
                SurfaceDef::torus(*centre, *axis, *major_radius, new_minor)
            } else {
                SurfaceDef::offset(base.clone(), distance)
            }
        }
        SurfaceDef::Offset {
            base: inner,
            distance: d0,
        } => simplify_offset(inner, *d0 + distance),
        SurfaceDef::Extrusion { .. } | SurfaceDef::Revolution { .. } | SurfaceDef::Nurbs(_) => {
            SurfaceDef::offset(base.clone(), distance)
        }
    }
}

/// Smoothly fit a bicubic `NurbsSurface` to `S(u, v) + d_signed * n(u, v)`, falling back to
/// exact `SurfaceDef::Offset` when uniform B-spline fitting cannot reach tolerance.
fn offset_nurbs_surface_or_exact(
    patch: &NurbsSurface,
    d_signed: f64,
    tolerance: Tolerance,
) -> Result<SurfaceDef, KernelError> {
    let ([u_low, u_high], [v_low, v_high]) = patch.domain();

    // Interpolate on a clamped cubic B-spline grid over `[u_low, u_high] x [v_low, v_high]`,
    // refining if mid-span deviation exceeds `tolerance.linear()`.
    let mut n_u = (patch.control.len() + 2).clamp(6, 16);
    let mut n_v = (patch.control[0].len() + 2).clamp(6, 16);
    let tol_limit = (tolerance.linear() * 100.0).max(1e-4);

    loop {
        let knots_u = clamped_uniform_knots(u_low, u_high, 3, n_u);
        let knots_v = clamped_uniform_knots(v_low, v_high, 3, n_v);
        let grev_u = greville_abscissae(&knots_u, 3);
        let grev_v = greville_abscissae(&knots_v, 3);

        let mut grid = vec![vec![Point3::default(); n_v]; n_u];
        for (i, &u) in grev_u.iter().enumerate() {
            for (j, &v) in grev_v.iter().enumerate() {
                let d2 = nurbs_ops::evaluate_surface_d2(patch, u, v);
                if d2.normal.length() <= 1e-12 {
                    return Ok(SurfaceDef::offset(
                        SurfaceDef::nurbs(patch.clone()),
                        d_signed,
                    ));
                }
                grid[i][j] = d2.point + d2.normal * d_signed;
            }
        }

        let mat_u: Vec<Vec<f64>> = grev_u
            .iter()
            .map(|&u| bspline_basis_row(&knots_u, 3, n_u, u))
            .collect();
        let mat_v: Vec<Vec<f64>> = grev_v
            .iter()
            .map(|&v| bspline_basis_row(&knots_v, 3, n_v, v))
            .collect();

        let mut temp = vec![vec![Point3::default(); n_v]; n_u];
        for j in 0..n_v {
            let rhs: Vec<[f64; 3]> = (0..n_u)
                .map(|i| [grid[i][j].x, grid[i][j].y, grid[i][j].z])
                .collect();
            let Some(sol) = solve_linear_system(&mat_u, &rhs) else {
                return Ok(SurfaceDef::offset(
                    SurfaceDef::nurbs(patch.clone()),
                    d_signed,
                ));
            };
            for i in 0..n_u {
                temp[i][j] = Point3::new(sol[i][0], sol[i][1], sol[i][2]);
            }
        }

        let mut control = vec![vec![Point3::default(); n_v]; n_u];
        for i in 0..n_u {
            let rhs: Vec<[f64; 3]> = (0..n_v)
                .map(|j| [temp[i][j].x, temp[i][j].y, temp[i][j].z])
                .collect();
            let Some(sol) = solve_linear_system(&mat_v, &rhs) else {
                return Ok(SurfaceDef::offset(
                    SurfaceDef::nurbs(patch.clone()),
                    d_signed,
                ));
            };
            for j in 0..n_v {
                control[i][j] = Point3::new(sol[j][0], sol[j][1], sol[j][2]);
            }
        }

        let weights = vec![vec![1.0; n_v]; n_u];
        let fitted = NurbsSurface::new(3, 3, control, weights, knots_u, knots_v).map_err(|_| {
            KernelError::Degenerate {
                what: "fitted offset NURBS surface is invalid",
            }
        })?;

        // Check mid-span fit accuracy against `tolerance.linear()`.
        let mut max_err = 0.0_f64;
        let eval_steps = 12usize;
        for i in 0..=eval_steps {
            let u = u_low + (u_high - u_low) * i as f64 / eval_steps as f64;
            for j in 0..=eval_steps {
                let v = v_low + (v_high - v_low) * j as f64 / eval_steps as f64;
                let d2 = nurbs_ops::evaluate_surface_d2(patch, u, v);
                let target = d2.point + d2.normal * d_signed;
                let (got, _, _) = crate::nurbs::evaluate(&fitted, u, v);
                max_err = max_err.max(got.distance(target));
            }
        }
        if max_err <= tol_limit {
            return Ok(SurfaceDef::nurbs(fitted));
        }
        if n_u >= 24 && n_v >= 24 {
            if max_err <= tol_limit * 10.0 {
                return Ok(SurfaceDef::nurbs(fitted));
            }
            return Ok(SurfaceDef::offset(
                SurfaceDef::nurbs(patch.clone()),
                d_signed,
            ));
        }
        n_u = (n_u + 4).min(24);
        n_v = (n_v + 4).min(24);
    }
}
