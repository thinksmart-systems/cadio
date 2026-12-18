//! Canonical analytic surface recognition from NURBS patches.

use super::*;

/// Detect whether a NURBS surface is an exact canonical analytic surface (`Plane`, `Cylinder`,
/// `Cone`, `Sphere`, or `Torus`) within `tol`, returning the fitted [`cadio_model::SurfaceDef`].
pub fn surface_to_canonic(surface: &NurbsSurface, tol: f64) -> Option<cadio_model::SurfaceDef> {
    if !tol.is_finite() || tol <= 0.0 || surface.validate().is_err() {
        return None;
    }
    let ([u0, u1], [v0, v1]) = surface.domain();
    if u1 <= u0 || v1 <= v0 {
        return None;
    }
    const GRID: usize = 9;
    let mut samples: Vec<SurfaceDerivatives2> = Vec::with_capacity(GRID * GRID);
    let mut min_pt = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max_pt = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for i in 0..GRID {
        let u = u0 + (u1 - u0) * i as f64 / (GRID - 1) as f64;
        for j in 0..GRID {
            let v = v0 + (v1 - v0) * j as f64 / (GRID - 1) as f64;
            let d2 = evaluate_surface_d2(surface, u, v);
            let p = d2.point;
            if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                return None;
            }
            min_pt = Point3::new(min_pt.x.min(p.x), min_pt.y.min(p.y), min_pt.z.min(p.z));
            max_pt = Point3::new(max_pt.x.max(p.x), max_pt.y.max(p.y), max_pt.z.max(p.z));
            if d2.normal.length() > 0.5 {
                samples.push(d2);
            }
        }
    }
    let diag = min_pt.distance(max_pt);
    if samples.len() < 9 || !diag.is_finite() || diag <= tol {
        return None;
    }

    // 1. Plane
    if let Some(plane) = try_fit_plane(&samples, tol, diag) {
        return Some(plane);
    }
    // 2. Sphere
    if let Some(sphere) = try_fit_sphere(&samples, tol) {
        return Some(sphere);
    }
    // 3. Cylinder
    if let Some(cylinder) = try_fit_cylinder(&samples, tol) {
        return Some(cylinder);
    }
    // 4. Cone
    if let Some(cone) = try_fit_cone(&samples, tol) {
        return Some(cone);
    }
    // 5. Torus
    try_fit_torus(&samples, tol)
}

fn mean_point(points: impl Iterator<Item = Point3>, count: usize) -> Point3 {
    let mut sum = Vector3::ZERO;
    for p in points {
        sum = sum + Vector3::from(p);
    }
    let s = sum * (1.0 / count as f64);
    Point3::new(s.x, s.y, s.z)
}

fn solve_3x3(mut a: [[f64; 3]; 3], mut b: [f64; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let mut pivot = col;
        for row in (col + 1)..3 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col].abs() <= 1e-18 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let inv = 1.0 / a[col][col];
        for row in (col + 1)..3 {
            let factor = a[row][col] * inv;
            let (head, tail) = a.split_at_mut(row);
            for (dst, &src) in tail[0].iter_mut().zip(head[col].iter()).skip(col) {
                *dst -= factor * src;
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = [0.0; 3];
    for row in (0..3).rev() {
        let mut sum = b[row];
        for col in (row + 1)..3 {
            sum -= a[row][col] * x[col];
        }
        x[row] = sum / a[row][row];
    }
    Some(x)
}

fn try_fit_plane(
    samples: &[SurfaceDerivatives2],
    tol: f64,
    diag: f64,
) -> Option<cadio_model::SurfaceDef> {
    let mut n_sum = Vector3::ZERO;
    for s in samples {
        n_sum = n_sum + s.normal;
    }
    let n_bar = n_sum.normalized()?;
    let p0 = mean_point(samples.iter().map(|s| s.point), samples.len());
    let k_bound = (8.0 * tol / (diag * diag)).max(1e-6 / diag.max(1.0));
    for s in samples {
        if s.normal.dot(n_bar) < 0.99 {
            return None;
        }
        if (Vector3::from(s.point) - Vector3::from(p0))
            .dot(n_bar)
            .abs()
            > tol
        {
            return None;
        }
        if s.principal_curvatures[0].abs() > k_bound || s.principal_curvatures[1].abs() > k_bound {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::plane(p0, n_bar))
}

fn try_fit_sphere(samples: &[SurfaceDerivatives2], tol: f64) -> Option<cadio_model::SurfaceDef> {
    let mut k_sum = 0.0;
    for s in samples {
        let [k0, k1] = s.principal_curvatures;
        let km = 0.5 * (k0 + k1);
        if km.abs() <= 1e-12 || (k0 - k1).abs() > 0.05 * km.abs() {
            return None;
        }
        k_sum += km;
    }
    let k_mean = k_sum / samples.len() as f64;
    if k_mean.abs() <= 1e-12 {
        return None;
    }
    for s in samples {
        if (s.mean_curvature - k_mean).abs() > 0.05 * k_mean.abs() {
            return None;
        }
    }
    let centre = mean_point(
        samples.iter().map(|s| {
            let c = Vector3::from(s.point) + s.normal * (1.0 / k_mean);
            Point3::new(c.x, c.y, c.z)
        }),
        samples.len(),
    );
    let radius: f64 = samples
        .iter()
        .map(|s| s.point.distance(centre))
        .sum::<f64>()
        / samples.len() as f64;
    if !radius.is_finite() || radius <= tol {
        return None;
    }
    for s in samples {
        if (s.point.distance(centre) - radius).abs() > tol {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::sphere(centre, radius))
}

fn try_fit_cylinder(samples: &[SurfaceDerivatives2], tol: f64) -> Option<cadio_model::SurfaceDef> {
    let mut k_sum = 0.0;
    for s in samples {
        let [k0, k1] = s.principal_curvatures;
        let (k_small, k_big) = if k0.abs() <= k1.abs() {
            (k0, k1)
        } else {
            (k1, k0)
        };
        if k_big.abs() <= 1e-12 || k_small.abs() > 0.05 * k_big.abs() {
            return None;
        }
        k_sum += k_big;
    }
    let k_cyl = k_sum / samples.len() as f64;
    if k_cyl.abs() <= 1e-12 {
        return None;
    }
    let axis = smallest_eigenvector_of_vectors(samples.iter().map(|s| s.normal))?;
    let mut c_sum = Vector3::ZERO;
    for s in samples {
        if s.normal.dot(axis).abs() > 0.02 {
            return None;
        }
        let c_i = Vector3::from(s.point) + s.normal * (1.0 / k_cyl);
        let c_proj = c_i - axis * c_i.dot(axis);
        c_sum = c_sum + c_proj;
    }
    let c_perp = c_sum * (1.0 / samples.len() as f64);
    let p_mean = mean_point(samples.iter().map(|s| s.point), samples.len());
    let orig_v = c_perp + axis * Vector3::from(p_mean).dot(axis);
    let origin = Point3::new(orig_v.x, orig_v.y, orig_v.z);
    let radial_dist = |p: Point3| -> f64 {
        let off = Vector3::from(p) - Vector3::from(origin);
        (off - axis * off.dot(axis)).length()
    };
    let radius: f64 =
        samples.iter().map(|s| radial_dist(s.point)).sum::<f64>() / samples.len() as f64;
    if !radius.is_finite() || radius <= tol {
        return None;
    }
    for s in samples {
        if (radial_dist(s.point) - radius).abs() > tol {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::cylinder(origin, axis, radius))
}

fn try_fit_cone(samples: &[SurfaceDerivatives2], tol: f64) -> Option<cadio_model::SurfaceDef> {
    let mut n_mean = Vector3::ZERO;
    let mut h_min = f64::INFINITY;
    let mut h_max = f64::NEG_INFINITY;
    for s in samples {
        let h2 = s.mean_curvature * s.mean_curvature;
        if h2 > 1e-16 && s.gaussian_curvature.abs() > 0.05 * h2 {
            return None;
        }
        n_mean = n_mean + s.normal;
        h_min = h_min.min(s.mean_curvature);
        h_max = h_max.max(s.mean_curvature);
    }
    if (h_max - h_min).abs() <= 1e-9 * h_max.abs().max(1.0) {
        return None;
    }
    n_mean = n_mean * (1.0 / samples.len() as f64);
    let mut axis = smallest_eigenvector_of_vectors(samples.iter().map(|s| s.normal - n_mean))?;
    let cos_avg: f64 =
        samples.iter().map(|s| s.normal.dot(axis)).sum::<f64>() / samples.len() as f64;
    if cos_avg.abs() <= 1e-4 || cos_avg.abs() >= 1.0 - 1e-4 {
        return None;
    }
    for s in samples {
        if (s.normal.dot(axis) - cos_avg).abs() > 0.02 {
            return None;
        }
    }
    // Solve sum(n_i n_i^T) A = sum((n_i . p_i) n_i)
    let mut mat = [[0.0_f64; 3]; 3];
    let mut rhs = [0.0_f64; 3];
    for s in samples {
        let nv = [s.normal.x, s.normal.y, s.normal.z];
        let d = s.normal.dot(Vector3::from(s.point));
        for r in 0..3 {
            rhs[r] += d * nv[r];
            for c in 0..3 {
                mat[r][c] += nv[r] * nv[c];
            }
        }
    }
    let sol = solve_3x3(mat, rhs)?;
    let apex = Point3::new(sol[0], sol[1], sol[2]);
    if !apex.x.is_finite() || !apex.y.is_finite() || !apex.z.is_finite() {
        return None;
    }
    let along_mean: f64 = samples
        .iter()
        .map(|s| (Vector3::from(s.point) - Vector3::from(apex)).dot(axis))
        .sum::<f64>()
        / samples.len() as f64;
    if along_mean < 0.0 {
        axis = axis * -1.0;
    }
    let mut slope_sum = 0.0;
    let mut count = 0usize;
    for s in samples {
        let off = Vector3::from(s.point) - Vector3::from(apex);
        let along = off.dot(axis);
        if along.abs() <= tol {
            continue;
        }
        let radial = (off - axis * along).length();
        slope_sum += radial / along;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let slope = slope_sum / count as f64;
    if !slope.is_finite() || slope.abs() <= 1e-6 {
        return None;
    }
    for s in samples {
        let off = Vector3::from(s.point) - Vector3::from(apex);
        let along = off.dot(axis);
        let radial = (off - axis * along).length();
        if (radial - slope * along).abs() > tol {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::cone(apex, axis, slope))
}

fn try_fit_torus(samples: &[SurfaceDerivatives2], tol: f64) -> Option<cadio_model::SurfaceDef> {
    let mut k0s: Vec<f64> = samples.iter().map(|s| s.principal_curvatures[0]).collect();
    let mut k1s: Vec<f64> = samples.iter().map(|s| s.principal_curvatures[1]).collect();
    k0s.sort_by(f64::total_cmp);
    k1s.sort_by(f64::total_cmp);
    let candidates = [k0s[k0s.len() / 2], k1s[k1s.len() / 2]];
    let mut chosen_kv: Option<f64> = None;
    for cand in candidates {
        if cand.abs() <= 1e-12 {
            continue;
        }
        let ok = samples.iter().all(|s| {
            let [a, b] = s.principal_curvatures;
            (a - cand).abs().min((b - cand).abs()) <= 0.05 * cand.abs()
        });
        if ok {
            chosen_kv = Some(cand);
            break;
        }
    }
    let kv = chosen_kv?;
    let minor_radius = 1.0 / kv.abs();
    if !minor_radius.is_finite() || minor_radius <= tol {
        return None;
    }
    let centers: Vec<Point3> = samples
        .iter()
        .map(|s| {
            let c = Vector3::from(s.point) + s.normal * (1.0 / kv);
            Point3::new(c.x, c.y, c.z)
        })
        .collect();
    let c_mean = mean_point(centers.iter().copied(), centers.len());
    let axis = smallest_eigenvector_of_vectors(
        centers
            .iter()
            .map(|&c| Vector3::from(c) - Vector3::from(c_mean)),
    )?;
    let (e1, e2) = cadio_model::CurveDef::basis(axis);
    let mut mat = [[0.0_f64; 3]; 3];
    let mut rhs = [0.0_f64; 3];
    for &c in &centers {
        let d = Vector3::from(c) - Vector3::from(c_mean);
        let x = d.dot(e1);
        let y = d.dot(e2);
        let row = [2.0 * x, 2.0 * y, 1.0];
        let b = x * x + y * y;
        for r in 0..3 {
            rhs[r] += row[r] * b;
            for col in 0..3 {
                mat[r][col] += row[r] * row[col];
            }
        }
    }
    let sol = solve_3x3(mat, rhs)?;
    let cx = sol[0];
    let cy = sol[1];
    let major_r2 = cx * cx + cy * cy + sol[2];
    if !major_r2.is_finite() || major_r2 <= 0.0 {
        return None;
    }
    let major_radius = major_r2.sqrt();
    if major_radius <= tol {
        return None;
    }
    let centre = c_mean + e1 * cx + e2 * cy;
    for s in samples {
        let off = Vector3::from(s.point) - Vector3::from(centre);
        let along = off.dot(axis);
        let radial = (off - axis * along).length();
        let dist = ((radial - major_radius).powi(2) + along * along).sqrt();
        if (dist - minor_radius).abs() > tol {
            return None;
        }
    }
    Some(cadio_model::SurfaceDef::torus(
        centre,
        axis,
        major_radius,
        minor_radius,
    ))
}

/// Unit eigenvector corresponding to the smallest eigenvalue of `sum(v_i v_i^T)` via 3x3 Jacobi.
fn smallest_eigenvector_of_vectors(vectors: impl Iterator<Item = Vector3>) -> Option<Vector3> {
    let mut a = [[0.0_f64; 3]; 3];
    for v in vectors {
        let c = [v.x, v.y, v.z];
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += c[i] * c[j];
            }
        }
    }
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..24 {
        let mut p = 0;
        let mut q = 1;
        let mut max_off = a[0][1].abs();
        for (i, j) in [(0, 2), (1, 2)] {
            if a[i][j].abs() > max_off {
                max_off = a[i][j].abs();
                p = i;
                q = j;
            }
        }
        if max_off <= 1e-18 {
            break;
        }
        let tau = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = if tau >= 0.0 {
            1.0 / (tau + (1.0 + tau * tau).sqrt())
        } else {
            -1.0 / (-tau + (1.0 + tau * tau).sqrt())
        };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        let mut col_p = [0.0; 3];
        let mut col_q = [0.0; 3];
        for (r, row) in a.iter_mut().enumerate() {
            if r != p && r != q {
                let arp = row[p];
                let arq = row[q];
                row[p] = c * arp - s * arq;
                row[q] = s * arp + c * arq;
                col_p[r] = row[p];
                col_q[r] = row[q];
            }
        }
        a[p][..3].iter_mut().enumerate().for_each(|(r, val)| {
            if r != p && r != q {
                *val = col_p[r];
            }
        });
        a[q][..3].iter_mut().enumerate().for_each(|(r, val)| {
            if r != p && r != q {
                *val = col_q[r];
            }
        });
        for row in &mut v {
            let vrp = row[p];
            let vrq = row[q];
            row[p] = c * vrp - s * vrq;
            row[q] = s * vrp + c * vrq;
        }
    }
    let mut min_col = 0;
    if a[1][1] < a[min_col][min_col] {
        min_col = 1;
    }
    if a[2][2] < a[min_col][min_col] {
        min_col = 2;
    }
    Vector3::new(v[0][min_col], v[1][min_col], v[2][min_col]).normalized()
}
