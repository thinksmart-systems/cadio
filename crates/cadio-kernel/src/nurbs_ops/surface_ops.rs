//! Multi-patch surface concatenation, N-sided patch fill, and surface extrapolation.

use super::*;

// ---------------------------------------------------------------------------------------------
// Multi-patch concatenation and N-sided patch fill
// ---------------------------------------------------------------------------------------------

/// Concatenate `patches` along `u` into a single `NurbsSurface` with `continuity` (`G1` or `G2`).
///
/// All patches are elevated to `(p_max, q_max)` (with `p_max >= k + 1`), their `v`-knots are
/// normalized to `[0, 1]` and merged via `insert_surface_knot_v`, and their `u`-domains are
/// shifted contiguously with interior knot multiplicity `p_max - k` after verifying control-column
/// alignment at every join.
pub fn concatenate_surfaces_u(
    patches: &[NurbsSurface],
    continuity: Continuity,
    tol: f64,
) -> Result<NurbsSurface, KernelError> {
    if !tol.is_finite() || tol <= 0.0 {
        return Err(refused("a concatenation tolerance that is not positive"));
    }
    if patches.is_empty() {
        return Err(refused("no patches provided for concatenation"));
    }
    for patch in patches {
        checked_surface(patch)?;
    }
    if patches.len() == 1 {
        return Ok(patches[0].clone());
    }

    let order = match continuity {
        Continuity::G1 => 1usize,
        Continuity::G2 => 2usize,
    };
    let p_max = patches
        .iter()
        .map(|s| s.degree_u)
        .max()
        .unwrap_or(0)
        .max(order + 1);
    let q_max = patches.iter().map(|s| s.degree_v).max().unwrap_or(0);

    // 1. Elevate all patches to (p_max, q_max) and normalize v-knots to [0, 1].
    let mut elevated = Vec::with_capacity(patches.len());
    for patch in patches {
        let s = elevate_surface_degree_u(patch, p_max - patch.degree_u)?;
        let mut s = elevate_surface_degree_v(&s, q_max - s.degree_v)?;
        s.knots_u = normalize_knots(&s.knots_u);
        s.knots_v = normalize_knots(&s.knots_v);
        elevated.push(s);
    }

    // 2. Collect merged interior v-knots (with max multiplicity) and insert into every patch.
    let mut merged_v: Vec<(f64, usize)> = Vec::new();
    for patch in &elevated {
        let mut idx = 0;
        while idx < patch.knots_v.len() {
            let k = patch.knots_v[idx];
            let mut end = idx + 1;
            while end < patch.knots_v.len() && (patch.knots_v[end] - k).abs() <= 1e-12 {
                end += 1;
            }
            let mult = end - idx;
            if k > 1e-12 && k < 1.0 - 1e-12 {
                if let Some(entry) = merged_v.iter_mut().find(|(v, _)| (*v - k).abs() <= 1e-12) {
                    entry.1 = entry.1.max(mult);
                } else {
                    merged_v.push((k, mult));
                }
            }
            idx = end;
        }
    }
    merged_v.sort_by(|a, b| a.0.total_cmp(&b.0));

    for patch in &mut elevated {
        for &(v_knot, target_mult) in &merged_v {
            // Canonicalize existing near-equal v-knots so multiplicity() matches bit-for-bit.
            for slot in &mut patch.knots_v {
                if (*slot - v_knot).abs() <= 1e-12 {
                    *slot = v_knot;
                }
            }
            let cur_mult = multiplicity(&patch.knots_v, v_knot);
            if cur_mult < target_mult {
                *patch = insert_surface_knot_v(patch, v_knot, target_mult - cur_mult)?;
            }
        }
    }

    // 3. Verify C0 / G1 / G2 continuity at each join, align seam weights, and compute u-scales.
    let mut u_scales = vec![1.0_f64; elevated.len()];
    for pair_idx in 0..elevated.len() - 1 {
        let (left_slice, right_slice) = elevated.split_at_mut(pair_idx + 1);
        let left = &left_slice[pair_idx];
        let right = &mut right_slice[0];
        let rows_l = left.control.len();
        let cols = left.control[0].len();
        if right.control[0].len() != cols {
            return Err(refused("patches have mismatched v-column counts"));
        }

        // C0 check + uniform weight scaling on right patch so seam weights match identically.
        for col in 0..cols {
            let p_l = left.control[rows_l - 1][col];
            let p_r = right.control[0][col];
            if p_l.distance(p_r) > tol {
                return Err(refused("patches do not meet within tolerance at u-join"));
            }
        }
        let w_scale = left.weights[rows_l - 1][0] / right.weights[0][0];
        if !w_scale.is_finite() || w_scale <= 0.0 {
            return Err(refused("invalid rational weight at u-join"));
        }
        for row in &mut right.weights {
            for w in row {
                *w *= w_scale;
            }
        }
        for col in 0..cols {
            if (left.weights[rows_l - 1][col] - right.weights[0][col]).abs() > tol * 10.0 {
                return Err(refused(
                    "rational weights along v do not match across u-join",
                ));
            }
        }

        // Compute G1 ratio alpha from true rational surface derivatives at Greville v-samples.
        let v_samples = greville(&left.knots_v, q_max);
        let (_, [v_low, v_high]) = left.domain();
        let mut alpha_sum = 0.0;
        let mut alpha_count = 0usize;
        let mut deriv_pairs = Vec::with_capacity(v_samples.len());
        for &v in &v_samples {
            let v = v.clamp(v_low, v_high);
            let d_l = evaluate_surface_d2(left, 1.0, v);
            let d_r = evaluate_surface_d2(right, 0.0, v);
            deriv_pairs.push((d_l, d_r));
            let len_l2 = d_l.du.dot(d_l.du);
            if len_l2 > tol * tol {
                let ratio = d_r.du.dot(d_l.du) / len_l2;
                if ratio <= 0.0 {
                    return Err(refused("patches reverse direction across u-join (not G1)"));
                }
                alpha_sum += ratio;
                alpha_count += 1;
            }
        }
        let alpha = if alpha_count > 0 {
            alpha_sum / alpha_count as f64
        } else {
            1.0
        };
        for (d_l, d_r) in &deriv_pairs {
            let residual = (d_r.du - d_l.du * alpha).length();
            let scale_ref = 1.0 + d_l.du.length() + d_r.du.length();
            if residual > tol * scale_ref * 10.0 {
                return Err(refused("patches are not G1-continuous across u-join"));
            }
        }

        // Scale right patch u-domain so S_u matches C1 across the join.
        let scale_right = alpha * u_scales[pair_idx];
        u_scales[pair_idx + 1] = scale_right;

        // G2 check: verify second-difference / normal-curvature matching at the join.
        if continuity == Continuity::G2 {
            for (d_left, d_right) in &deriv_pairs {
                let su_l = d_left.du * (1.0 / u_scales[pair_idx]);
                let su_r = d_right.du * (1.0 / scale_right);
                if (su_r - su_l).length() > tol * (1.0 + su_l.length()) * 10.0 {
                    return Err(refused("patches are not G1-compatible for G2 join"));
                }
                let suu_l = d_left.duu * (1.0 / (u_scales[pair_idx] * u_scales[pair_idx]));
                let suu_r = d_right.duu * (1.0 / (scale_right * scale_right));
                let normal = d_left.normal;
                let curv_jump = (suu_r - suu_l).dot(normal).abs();
                let ref_mag = 1.0 + suu_l.length() + suu_r.length();
                if curv_jump > tol * ref_mag * 50.0 {
                    return Err(refused("patches are not G2-continuous across u-join"));
                }
            }
        }
    }

    // 4. Shift u-domains contiguously and build combined u-knot vector with multiplicity p_max - order.
    let mut u_starts = Vec::with_capacity(elevated.len());
    let mut u_ends = Vec::with_capacity(elevated.len());
    let mut cursor = 0.0;
    for &scale in &u_scales {
        u_starts.push(cursor);
        cursor += scale;
        u_ends.push(cursor);
    }

    let join_mult = p_max - order;
    let mut combined_knots_u = vec![0.0; p_max + 1];
    for (idx, patch) in elevated.iter().enumerate() {
        let u0 = u_starts[idx];
        let scale = u_scales[idx];
        let inner = &patch.knots_u[(p_max + 1)..(patch.knots_u.len() - p_max - 1)];
        for &k in inner {
            combined_knots_u.push(u0 + k * scale);
        }
        if idx + 1 < elevated.len() {
            combined_knots_u.extend(std::iter::repeat_n(u_ends[idx], join_mult));
        }
    }
    combined_knots_u.extend(std::iter::repeat_n(cursor, p_max + 1));

    // 5. Recover combined homogeneous control net via Greville collocation along u.
    let n_u = combined_knots_u.len() - p_max - 1;
    let samples = greville(&combined_knots_u, p_max);
    let matrix: Vec<Vec<f64>> = samples
        .iter()
        .map(|&u| basis_row(&combined_knots_u, p_max, n_u, u))
        .collect();

    let cols = elevated[0].control[0].len();
    let patch_homog: Vec<Vec<Vec<Homogeneous>>> =
        elevated.iter().map(surface_homogeneous).collect();

    let mut combined_homog = vec![vec![[0.0; 4]; cols]; n_u];
    for col in 0..cols {
        let mut rhs = Vec::with_capacity(n_u);
        for &u_g in &samples {
            let patch_idx = u_ends
                .iter()
                .position(|&end| u_g <= end + 1e-12)
                .unwrap_or(elevated.len() - 1);
            let local_u = ((u_g - u_starts[patch_idx]) / u_scales[patch_idx]).clamp(0.0, 1.0);
            let polygon: Vec<Homogeneous> =
                patch_homog[patch_idx].iter().map(|row| row[col]).collect();
            rhs.push(de_boor(
                &elevated[patch_idx].knots_u,
                p_max,
                &polygon,
                local_u,
            ));
        }
        let solved = solve(matrix.clone(), rhs, 4)
            .ok_or_else(|| refused("concatenated u-net could not be recovered"))?;
        for (row, val) in solved.into_iter().enumerate() {
            combined_homog[row][col] = val;
        }
    }

    let joined = surface_from_homogeneous(
        p_max,
        q_max,
        combined_knots_u,
        elevated[0].knots_v.clone(),
        combined_homog,
    )?;

    // 6. Verify max point error between joined and each input patch is within tolerance.
    for (patch_idx, patch) in elevated.iter().enumerate() {
        let u0 = u_starts[patch_idx];
        let scale = u_scales[patch_idx];
        for iu in 0..=4 {
            let local_u = iu as f64 / 4.0;
            let u_j = u0 + local_u * scale;
            for iv in 0..=4 {
                let v = iv as f64 / 4.0;
                let p_in = evaluate_surface_d2(patch, local_u, v).point;
                let p_out = evaluate_surface_d2(&joined, u_j, v).point;
                if p_in.distance(p_out) > tol * 10.0 {
                    return Err(refused(
                        "concatenated surface deviates from input patch beyond tolerance",
                    ));
                }
            }
        }
    }

    Ok(joined)
}

/// Fill an N-sided hole (`N >= 3`) bounded by `curves` with inward cross-boundary `tangents`.
///
/// Splits each boundary curve at its midpoint, computes a shared center `P_c` and normal `N_c`,
/// and builds `N` bicubic `NurbsSurface` Coons/Gregory patches meeting at `P_c` with `G1` outer
/// boundary tangents and `G1`-compatible radial spokes.
pub fn fill_n_sided_patch(
    curves: &[NurbsCurve],
    tangents: &[Vector3],
    tol: f64,
) -> Result<Vec<NurbsSurface>, KernelError> {
    if !tol.is_finite() || tol <= 0.0 {
        return Err(refused("a patch-fill tolerance that is not positive"));
    }
    let n = curves.len();
    if n < 3 || tangents.len() != n {
        return Err(refused(
            "n-sided patch fill requires at least 3 curves and matching tangents",
        ));
    }
    for curve in curves {
        checked_curve(curve)?;
    }

    // Verify closed boundary loop and collect vertices + midpoints.
    let mut vertices = Vec::with_capacity(n);
    let mut midpoints = Vec::with_capacity(n);
    let mut left_halves = Vec::with_capacity(n);
    let mut right_halves = Vec::with_capacity(n);

    for i in 0..n {
        let [low, high] = curves[i].domain();
        let start = evaluate_curve_d2(&curves[i], low).point;
        let end = evaluate_curve_d2(&curves[i], high).point;
        let next_low = curves[(i + 1) % n].domain()[0];
        let next_start = evaluate_curve_d2(&curves[(i + 1) % n], next_low).point;
        if end.distance(next_start) > tol {
            return Err(refused("boundary curves do not form a closed loop"));
        }
        vertices.push(start);

        let mid_u = 0.5 * (low + high);
        let (left, right) = split_curve(&curves[i], mid_u)?;
        let mid_pt = evaluate_curve_d2(&curves[i], mid_u).point;
        midpoints.push(mid_pt);
        left_halves.push(curve_to_cubic_bezier(&left)?);
        right_halves.push(curve_to_cubic_bezier(&right)?);
    }

    // Compute center P_c and Newell normal N_c from the 2N-gon [V_0, M_0, V_1, M_1, ...].
    let mut center_sum = Vector3::ZERO;
    let mut ring = Vec::with_capacity(2 * n);
    for i in 0..n {
        center_sum = center_sum + Vector3::from(midpoints[i]);
        ring.push(vertices[i]);
        ring.push(midpoints[i]);
    }
    let center_vec = center_sum * (1.0 / n as f64);
    let center = Point3::new(center_vec.x, center_vec.y, center_vec.z);
    let normal = newell_normal(&ring)
        .ok_or_else(|| refused("degenerate boundary loop with no well-defined normal"))?;

    // Build N radial spokes S_i from P_c (t=0) to M_i (t=1) with equal center-plane radial
    // steps r_0 at equal angles 2*pi*i/N in the plane perp N_c, and elevate to quartic [Point3; 5].
    let (basis_u, basis_v) = cadio_model::CurveDef::basis(normal);
    let chord0 = Vector3::from(midpoints[0]) - Vector3::from(center);
    let ref_dir = (chord0 - normal * chord0.dot(normal))
        .normalized()
        .unwrap_or(basis_u);
    let ref_perp = normal.cross(ref_dir).normalized().unwrap_or(basis_v);

    let mut mean_len = 0.0;
    for mid in &midpoints {
        let len = mid.distance(center);
        if len <= tol {
            return Err(refused("boundary midpoint coincides with patch center"));
        }
        mean_len += len;
    }
    mean_len /= n as f64;
    let r0 = mean_len / 3.0;

    let mut spokes_cubic = Vec::with_capacity(n);
    let mut spokes_quartic = Vec::with_capacity(n);
    for i in 0..n {
        let len = midpoints[i].distance(center);
        let angle = (i as f64) * std::f64::consts::TAU / (n as f64);
        let (sin_a, cos_a) = angle.sin_cos();
        let radial_dir = ref_dir * cos_a + ref_perp * sin_a;
        let tan_in = tangents[i]
            .normalized()
            .unwrap_or_else(|| radial_dir * -1.0);
        let q0 = center;
        let q1 = center + radial_dir * r0;
        let q2 = midpoints[i] + tan_in * (len / 3.0);
        let q3 = midpoints[i];
        let cubic = [q0, q1, q2, q3];
        spokes_cubic.push(cubic);
        spokes_quartic.push(elevate_cubic_bezier_to_quartic(cubic));
    }

    // Solve G1 spoke compatibility A(t) + B(t) = 2*cos(2*pi/N)*(1-t)*S'_i(t) at j = 0..4.
    let c_n = 2.0 * (std::f64::consts::TAU / (n as f64)).cos();
    let mut f_coeff = Vec::with_capacity(n);
    for cubic in &spokes_cubic {
        let [q0, q1, q2, q3] = *cubic;
        let d0 = Vector3::from(q1) - Vector3::from(q0);
        let d1 = Vector3::from(q2) - Vector3::from(q1);
        let d2 = Vector3::from(q3) - Vector3::from(q2);
        let f0 = d0 * (3.0 * c_n);
        let f1 = (d1 * 2.0 - d0) * (0.75 * c_n);
        let f2 = (d1 * 2.0 + d2) * (0.5 * c_n);
        let f3 = d2 * (0.75 * c_n);
        let f4 = Vector3::ZERO;
        f_coeff.push([f0, f1, f2, f3, f4]);
    }

    // Solve delta_i + delta_{(i+1)%N} = (F_1 - F_0) / 4 for P_i[1][1] = S_i[1] + S_{prev}[1] - P_c + delta_i.
    let r_vec: Vec<Vector3> = f_coeff.iter().map(|f| (f[1] - f[0]) * 0.25).collect();
    let deltas = solve_cyclic_pair_sum(&r_vec);

    // Build N biquartic (4x4 degree, 5x5 control) Coons/Gregory quad patches meeting at P_c.
    let quartic_knots = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let ones = vec![vec![1.0; 5]; 5];
    let mut patches = Vec::with_capacity(n);
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let spoke_prev = spokes_quartic[prev];
        let spoke_curr = spokes_quartic[i];
        let edge_prev_right = elevate_cubic_bezier_to_quartic(right_halves[prev]);
        let mut edge_curr_left = elevate_cubic_bezier_to_quartic(left_halves[i]);
        edge_curr_left.reverse();

        let mut net = [[Point3::default(); 5]; 5];
        for a in 0..5 {
            net[a][0] = spoke_prev[a];
            net[a][4] = edge_curr_left[a];
        }
        net[0].copy_from_slice(&spoke_curr);
        net[4].copy_from_slice(&edge_prev_right);

        // Snap shared corners.
        net[0][0] = center;
        net[4][0] = midpoints[prev];
        net[0][4] = midpoints[i];
        net[4][4] = vertices[i];

        // j = 1 corner twist (compatible with both S_{prev} and S_i).
        let p11 = Vector3::from(net[1][0]) + Vector3::from(net[0][1]) - Vector3::from(net[0][0])
            + deltas[i];
        net[1][1] = Point3::new(p11.x, p11.y, p11.z);

        // j = 2, 3 along u = 0 (spoke S_i): B_j = F_{j,i}/8 - 0.5 * W_j,
        // and along v = 0 (spoke S_{prev}): A_j = F_{j,prev}/8 + 0.5 * W_j.
        for j in 2..4 {
            let w_curr = Vector3::from(spokes_quartic[next][j]) - Vector3::from(spoke_prev[j]);
            let b_j = f_coeff[i][j] * 0.125 - w_curr * 0.25;
            net[1][j] = spoke_curr[j] + b_j;

            let prev2 = (prev + n - 1) % n;
            let w_prev = Vector3::from(spoke_curr[j]) - Vector3::from(spokes_quartic[prev2][j]);
            let a_j = f_coeff[prev][j] * 0.125 + w_prev * 0.25;
            net[j][1] = spoke_prev[j] + a_j;
        }

        // Outer boundary cross-derivatives near M_{prev} (net[3][1..4]) and M_i (net[1..4][3]).
        let d_prev = Vector3::from(net[3][0]) - Vector3::from(net[4][0]);
        let d_curr = Vector3::from(net[0][3]) - Vector3::from(net[0][4]);
        let p31 = Vector3::from(net[4][1]) + d_prev;
        net[3][1] = Point3::new(p31.x, p31.y, p31.z);
        let p13 = Vector3::from(net[1][4]) + d_curr;
        net[1][3] = Point3::new(p13.x, p13.y, p13.z);

        // Smooth interior points net[2][2], net[3][2], net[2][3], net[3][3].
        let p32 = Vector3::from(net[4][2]) + d_prev * 0.75 + d_curr * 0.25;
        net[3][2] = Point3::new(p32.x, p32.y, p32.z);
        let p23 = Vector3::from(net[2][4]) + d_curr * 0.75 + d_prev * 0.25;
        net[2][3] = Point3::new(p23.x, p23.y, p23.z);
        let p33 = (Vector3::from(net[4][3]) + d_prev + Vector3::from(net[3][4]) + d_curr) * 0.5;
        net[3][3] = Point3::new(p33.x, p33.y, p33.z);
        let p22 = (Vector3::from(net[1][2])
            + Vector3::from(net[2][1])
            + Vector3::from(net[3][2])
            + Vector3::from(net[2][3]))
            * 0.25;
        net[2][2] = Point3::new(p22.x, p22.y, p22.z);

        let control: Vec<Vec<Point3>> = net.iter().map(|row| row.to_vec()).collect();
        let surf = NurbsSurface::new(
            4,
            4,
            control,
            ones.clone(),
            quartic_knots.clone(),
            quartic_knots.clone(),
        )
        .map_err(|_| refused("n-sided patch quad is not a well-formed NURBS surface"))?;
        patches.push(surf);
    }

    Ok(patches)
}

fn elevate_cubic_bezier_to_quartic(c: [Point3; 4]) -> [Point3; 5] {
    let p1 = Vector3::from(c[0]) * 0.25 + Vector3::from(c[1]) * 0.75;
    let p2 = Vector3::from(c[1]) * 0.5 + Vector3::from(c[2]) * 0.5;
    let p3 = Vector3::from(c[2]) * 0.75 + Vector3::from(c[3]) * 0.25;
    [
        c[0],
        Point3::new(p1.x, p1.y, p1.z),
        Point3::new(p2.x, p2.y, p2.z),
        Point3::new(p3.x, p3.y, p3.z),
        c[3],
    ]
}

fn solve_cyclic_pair_sum(rhs: &[Vector3]) -> Vec<Vector3> {
    let n = rhs.len();
    if n % 2 == 1 {
        let mut out = vec![Vector3::ZERO; n];
        for (i, slot) in out.iter_mut().enumerate() {
            let mut acc = Vector3::ZERO;
            for k in 0..n {
                let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
                acc = acc + rhs[(i + k) % n] * sign;
            }
            *slot = acc * 0.5;
        }
        out
    } else {
        rhs.iter().map(|&r| r * 0.5).collect()
    }
}

fn normalize_knots(knots: &[f64]) -> Vec<f64> {
    let low = knots[0];
    let high = knots[knots.len() - 1];
    let span = high - low;
    if span <= 0.0 {
        return knots.to_vec();
    }
    knots.iter().map(|&k| (k - low) / span).collect()
}

fn curve_to_cubic_bezier(curve: &NurbsCurve) -> Result<[Point3; 4], KernelError> {
    let [low, high] = curve.domain();
    if curve.degree <= 3 && curve.control.len() == curve.degree + 1 && curve.is_polynomial() {
        let elevated = elevate_curve_degree(curve, 3 - curve.degree)?;
        return Ok([
            elevated.control[0],
            elevated.control[1],
            elevated.control[2],
            elevated.control[3],
        ]);
    }
    let span = high - low;
    let d0 = evaluate_curve_d2(curve, low);
    let d1 = evaluate_curve_d2(curve, high);
    Ok([
        d0.point,
        d0.point + d0.d1 * (span / 3.0),
        d1.point + d1.d1 * (-span / 3.0),
        d1.point,
    ])
}

fn newell_normal(points: &[Point3]) -> Option<Vector3> {
    let mut sum = Vector3::ZERO;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        sum.x += (a.y - b.y) * (a.z + b.z);
        sum.y += (a.z - b.z) * (a.x + b.x);
        sum.z += (a.x - b.x) * (a.y + b.y);
    }
    sum.normalized()
}

/// Concatenate `patches` along `v` into a single `NurbsSurface` with `continuity` (`G1` or `G2`).
///
/// Each patch is transposed so its `v` direction becomes `u`, joined by [`concatenate_surfaces_u`],
/// and transposed back.
pub fn concatenate_surfaces_v(
    patches: &[NurbsSurface],
    continuity: Continuity,
    tol: f64,
) -> Result<NurbsSurface, KernelError> {
    let transposed: Vec<NurbsSurface> = patches
        .iter()
        .map(transpose_surface)
        .collect::<Result<_, _>>()?;
    let joined = concatenate_surfaces_u(&transposed, continuity, tol)?;
    transpose_surface(&joined)
}

fn transpose_surface(surface: &NurbsSurface) -> Result<NurbsSurface, KernelError> {
    checked_surface(surface)?;
    let columns = surface.control[0].len();
    let mut control = Vec::with_capacity(columns);
    let mut weights = Vec::with_capacity(columns);
    for column in 0..columns {
        control.push(
            surface
                .control
                .iter()
                .map(|row| row[column])
                .collect::<Vec<_>>(),
        );
        weights.push(
            surface
                .weights
                .iter()
                .map(|row| row[column])
                .collect::<Vec<_>>(),
        );
    }
    NurbsSurface::new(
        surface.degree_v,
        surface.degree_u,
        control,
        weights,
        surface.knots_v.clone(),
        surface.knots_u.clone(),
    )
    .map_err(|_| {
        refused("a transposed surface that is not a well-formed rational B-spline surface")
    })
}

/// Fit a polynomial tensor-product B-spline surface that interpolates `grid[i][j]`.
///
/// The global parameters are centripetal, averaged over the non-degenerate columns along `u` and
/// rows along `v`; the knot vectors are the averaging knots of those parameters. The control net
/// is recovered by two collocation solves: one along `u` for every column and one along `v` for
/// every row.
pub fn fit_nurbs_surface(
    grid: &[Vec<Point3>],
    degree_u: usize,
    degree_v: usize,
) -> Result<NurbsSurface, KernelError> {
    if degree_u < 1 || degree_v < 1 {
        return Err(refused(
            "a surface fit needs positive degrees in both directions",
        ));
    }
    let rows = grid.len();
    if rows == 0 || rows <= degree_u {
        return Err(refused(
            "a surface fit grid needs more rows than its u degree",
        ));
    }
    let cols = grid[0].len();
    if cols == 0 || cols <= degree_v {
        return Err(refused(
            "a surface fit grid needs more columns than its v degree",
        ));
    }
    if grid.iter().any(|row| row.len() != cols) {
        return Err(refused("a surface fit grid that is not rectangular"));
    }
    for row in grid {
        for point in row {
            if !point.x.is_finite() || !point.y.is_finite() || !point.z.is_finite() {
                return Err(refused("a surface fit grid with a non-finite point"));
            }
        }
    }

    let u_params = global_centripetal(grid, true);
    let v_params = global_centripetal(grid, false);
    let knots_u = averaging_knots(&u_params, degree_u);
    let knots_v = averaging_knots(&v_params, degree_v);

    let matrix_u: Vec<Vec<f64>> = u_params
        .iter()
        .map(|&u| basis::basis_row(&knots_u, degree_u, rows, u))
        .collect();
    let matrix_v: Vec<Vec<f64>> = v_params
        .iter()
        .map(|&v| basis::basis_row(&knots_v, degree_v, cols, v))
        .collect();

    let mut along_u = vec![vec![Point3::default(); cols]; rows];
    for column in 0..cols {
        let rhs = grid
            .iter()
            .map(|row| {
                let point = row[column];
                [point.x, point.y, point.z, 0.0]
            })
            .collect::<Vec<_>>();
        let solved = basis::solve(matrix_u.clone(), rhs, 3)
            .ok_or_else(|| refused("a surface fit whose u interpolation could not be solved"))?;
        for (row, value) in solved.into_iter().enumerate() {
            along_u[row][column] = Point3::new(value[0], value[1], value[2]);
        }
    }

    let mut control = vec![vec![Point3::default(); cols]; rows];
    for row in 0..rows {
        let rhs = along_u[row]
            .iter()
            .map(|point| [point.x, point.y, point.z, 0.0])
            .collect::<Vec<_>>();
        let solved = basis::solve(matrix_v.clone(), rhs, 3)
            .ok_or_else(|| refused("a surface fit whose v interpolation could not be solved"))?;
        for (column, value) in solved.into_iter().enumerate() {
            control[row][column] = Point3::new(value[0], value[1], value[2]);
        }
    }

    let surface = NurbsSurface::new(
        degree_u,
        degree_v,
        control,
        vec![vec![1.0; cols]; rows],
        knots_u,
        knots_v,
    )
    .map_err(|_| refused("a fitted surface that is not a well-formed B-spline surface"))?;
    checked_surface(&surface)?;
    Ok(surface)
}

/// Global centripetal parameters along `u` (across columns) or `v` (across rows), averaged over
/// the non-degenerate lines and normalized to `[0, 1]`.
fn global_centripetal(grid: &[Vec<Point3>], along_u: bool) -> Vec<f64> {
    let rows = grid.len();
    let cols = grid[0].len();
    let (count, lines) = if along_u { (rows, cols) } else { (cols, rows) };
    let mut sums = vec![0.0_f64; count];
    let mut used = 0usize;
    for line in 0..lines {
        let point = |index: usize| -> Point3 {
            if along_u {
                grid[index][line]
            } else {
                grid[line][index]
            }
        };
        let mut cumulative = 0.0_f64;
        let mut values = vec![0.0_f64; count];
        for index in 1..count {
            let step = point(index).distance(point(index - 1));
            cumulative += step.sqrt();
            values[index] = cumulative;
        }
        if cumulative > f64::MIN_POSITIVE && cumulative.is_finite() {
            used += 1;
            for index in 0..count {
                sums[index] += values[index] / cumulative;
            }
        }
    }
    if used == 0 {
        return (0..count)
            .map(|index| index as f64 / (count - 1) as f64)
            .collect();
    }
    (0..count)
        .map(|index| (sums[index] / used as f64).clamp(0.0, 1.0))
        .collect()
}

/// Averaging knot vector for `params` and `degree`, clamped with `degree + 1` zeros and ones.
fn averaging_knots(params: &[f64], degree: usize) -> Vec<f64> {
    let count = params.len();
    let n = count - 1;
    let mut knots = vec![0.0; degree + 1];
    for j in 1..=n.saturating_sub(degree) {
        let mut sum = 0.0;
        for index in 0..degree {
            sum += params[j + index];
        }
        knots.push(sum / degree as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, degree + 1));
    knots
}

// ---------------------------------------------------------------------------------------------
// Surface extrapolation
// ---------------------------------------------------------------------------------------------

/// Extend the surface past one side of its parameter rectangle by `distance`, keeping the
/// original domain exactly.
///
/// The extension is the boundary span's own polynomial continued past its end, which is what makes
/// the join seamless: position, tangent plane and every higher derivative already agree, because
/// it is the same polynomial. Only the boundary span is rewritten, so the rest of the net — and
/// the whole original domain — is untouched.
pub fn extrapolate_surface(
    surface: &NurbsSurface,
    side: SurfaceSide,
    distance: f64,
) -> Result<NurbsSurface, KernelError> {
    if !distance.is_finite() || distance <= 0.0 {
        return Err(refused(
            "an extrapolation distance that is not a positive finite length",
        ));
    }
    checked_surface(surface)?;
    let control = surface_homogeneous(surface);
    match side {
        SurfaceSide::LowU | SurfaceSide::HighU => {
            let (knots, net) = extend_rows(
                &surface.knots_u,
                surface.degree_u,
                &control,
                side == SurfaceSide::LowU,
                distance,
            )?;
            surface_from_homogeneous(
                surface.degree_u,
                surface.degree_v,
                knots,
                surface.knots_v.clone(),
                net,
            )
        }
        SurfaceSide::LowV | SurfaceSide::HighV => {
            // The v direction is the same problem on transposed rows.
            let transposed = transpose(&control);
            let (knots, net) = extend_rows(
                &surface.knots_v,
                surface.degree_v,
                &transposed,
                side == SurfaceSide::LowV,
                distance,
            )?;
            surface_from_homogeneous(
                surface.degree_u,
                surface.degree_v,
                surface.knots_u.clone(),
                knots,
                transpose(&net),
            )
        }
    }
}

/// Continue the net's parameter direction past the low or high end of its domain.
fn extend_rows(
    knots: &[f64],
    degree: usize,
    control: &[Vec<Homogeneous>],
    low: bool,
    distance: f64,
) -> Result<(Vec<f64>, Vec<Vec<Homogeneous>>), KernelError> {
    let count = control.len();
    let (start, end) = (knots[degree], knots[count]);
    // The inner knot that bounds the boundary span. When it is the other end of the domain the
    // surface is one span wide there and its net already is its Bézier form.
    let inner = if low {
        knots[degree + 1]
    } else {
        knots[count - 1]
    };
    // A boundary end knot carries `degree + 1` repeats: more than `degree` repeats means `inner`
    // is the other end of the domain, so the net already is the boundary span's Bézier form.
    let existing = multiplicity(knots, inner);
    let (inner_knots, inner_control) = if existing > degree {
        (knots.to_vec(), control.to_vec())
    } else {
        insert_net_rows(knots, degree, control, inner, degree - existing)
    };

    let mut span: Vec<Vec<Homogeneous>> = if low {
        inner_control[..=degree].to_vec()
    } else {
        inner_control[inner_control.len() - degree - 1..].to_vec()
    };
    let width = (inner - if low { start } else { end }).abs();
    if width <= f64::MIN_POSITIVE {
        return Err(refused("a surface with no boundary span to continue"));
    }
    // The boundary span's parameter runs 0 at the domain edge and 1 at the inner knot, so the
    // extension's far edge is that far past the edge, signed towards the side being extended.
    let reach = if low { -distance } else { distance } / width;
    let extension = continued_span(&span, reach, low);

    let mut out_knots;
    let mut out_control: Vec<Vec<Homogeneous>>;
    if low {
        out_knots = vec![start - distance; degree + 1];
        out_knots.extend(std::iter::repeat_n(start, degree));
        out_knots.extend_from_slice(&inner_knots[degree + 1..]);
        out_control = extension[..degree].to_vec();
        out_control.append(&mut span);
        out_control.extend_from_slice(&inner_control[degree + 1..]);
    } else {
        let prefix = inner_control.len() - degree - 1;
        out_knots = inner_knots[..=(inner_knots.len() - degree - 2)].to_vec();
        out_knots.extend(std::iter::repeat_n(end, degree));
        out_knots.extend(std::iter::repeat_n(end + distance, degree + 1));
        out_control = inner_control[..prefix].to_vec();
        out_control.append(&mut span);
        out_control.extend_from_slice(&extension[1..]);
    }
    debug_assert_eq!(
        out_knots.len(),
        out_control.len() + degree + 1,
        "the extended knot vector must fit its net"
    );
    Ok((out_knots, out_control))
}

/// The Bézier rows of the boundary span continued past its end, one row per Bézier coefficient.
///
/// The de Casteljau triangle at an extrapolated parameter still holds the two sub-curves it
/// divides at; past the span its left edge is the polynomial's Bézier form on `[offset, 0]` and its
/// right edge the form on `[1, 1 + offset]`, reversed where the new span runs the other way.
fn continued_span(span: &[Vec<Homogeneous>], offset: f64, low: bool) -> Vec<Vec<Homogeneous>> {
    let degree = span.len() - 1;
    let columns = span[0].len();
    let t = if low { offset } else { 1.0 + offset };
    let mut out = zeros(degree + 1, columns);
    for column in 0..columns {
        let mut work: Vec<Homogeneous> = span.iter().map(|row| row[column]).collect();
        let mut left = Vec::with_capacity(degree + 1);
        let mut right = Vec::with_capacity(degree + 1);
        left.push(work[0]);
        right.push(work[degree]);
        for level in 1..=degree {
            for index in 0..=(degree - level) {
                let (head, tail) = work.split_at_mut(index + 1);
                for (slot, next_val) in head[index].iter_mut().zip(tail[0].iter()) {
                    *slot = (1.0 - t) * *slot + t * *next_val;
                }
            }
            left.push(work[0]);
            right.push(work[degree - level]);
        }
        for coefficient in 0..=degree {
            out[coefficient][column] = if low {
                left[degree - coefficient]
            } else {
                right[coefficient]
            };
        }
    }
    out
}
