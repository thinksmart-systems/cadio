//! Cubic spline interpolation for offset boundaries and blend rails.
use crate::surface_eval::SurfaceEval;
use cadio_model::{CurveDef, NurbsCurve2, PCurve, Point2, SurfaceDef};

pub(crate) fn on_surface(surface: &SurfaceDef, edge: &CurveDef, tol: f64) -> Option<PCurve> {
    let trim = cubic(
        6,
        |t| {
            let hit = surface.closest_point(edge.point_at(t), None, tol)?;
            Some([hit.u, hit.v])
        },
        |points, knots| {
            let weights = vec![1.; points.len()];
            let control = points.into_iter().map(|[u, v]| Point2::new(u, v)).collect();
            NurbsCurve2::new(3, control, weights, knots)
                .ok()
                .map(PCurve::Nurbs2)
        },
        |trim, t| {
            let uv = trim.point_at(t);
            surface.eval(uv.x, uv.y).point.distance(edge.point_at(t)) <= tol
        },
    )?;
    crate::pcurve::agrees(surface, edge, &trim, tol).then_some(trim)
}

/// Refine only spans where an interpolated curve misses its support.
/// All coordinates share a knot vector, including paired contact rails.
pub(crate) fn cubic<const N: usize, T>(
    spans: usize,
    sample: impl Fn(f64) -> Option<[f64; N]>,
    build: impl Fn(Vec<[f64; N]>, Vec<f64>) -> Option<T>,
    agrees: impl Fn(&T, f64) -> bool,
) -> Option<T> {
    let mut knots = clamped_uniform_knots(0., 1., 3, spans + 3);
    while knots.len() <= 260 {
        let stations = greville_abscissae(&knots, 3);
        let basis: Vec<_> = stations
            .iter()
            .map(|&t| bspline_basis_row(&knots, 3, stations.len(), t))
            .collect();
        let rhs: Vec<_> = stations.into_iter().map(&sample).collect::<Option<_>>()?;
        let curve = build(solve_linear_system(&basis, &rhs)?, knots.clone())?;
        let mut extra = Vec::new();
        for span in knots.windows(2).filter(|k| k[1] > k[0]) {
            if [0.25, 0.5, 0.75]
                .into_iter()
                .any(|f| !agrees(&curve, span[0] + f * (span[1] - span[0])))
            {
                extra.push((span[0] + span[1]) * 0.5);
            }
        }
        if extra.is_empty() {
            return Some(curve);
        }
        knots.extend(extra);
        knots.sort_by(f64::total_cmp);
    }
    None
}

pub(crate) fn clamped_uniform_knots(low: f64, high: f64, degree: usize, count: usize) -> Vec<f64> {
    let interior = count.saturating_sub(degree + 1);
    let mut knots = Vec::with_capacity(count + degree + 1);
    knots.extend(std::iter::repeat_n(low, degree + 1));
    for i in 1..=interior {
        knots.push(low + (high - low) * i as f64 / (interior + 1) as f64);
    }
    knots.extend(std::iter::repeat_n(high, degree + 1));
    knots
}

pub(crate) fn greville_abscissae(knots: &[f64], degree: usize) -> Vec<f64> {
    let count = knots.len() - degree - 1;
    (0..count)
        .map(|i| knots[i + 1..i + 1 + degree].iter().sum::<f64>() / degree as f64)
        .collect()
}

pub(crate) fn bspline_basis_row(knots: &[f64], degree: usize, count: usize, t: f64) -> Vec<f64> {
    let mut row = vec![0.0; count];
    let n = count - 1;
    if (t - knots[n + 1]).abs() <= 1e-14 || t >= knots[n + 1] {
        row[n] = 1.0;
        return row;
    }
    if (t - knots[degree]).abs() <= 1e-14 || t <= knots[degree] {
        row[0] = 1.0;
        return row;
    }
    let mut span = degree;
    for i in degree..=n {
        if t >= knots[i] && t < knots[i + 1] {
            span = i;
            break;
        }
    }
    let mut basis = vec![0.0; degree + 1];
    basis[0] = 1.0;
    let mut left = vec![0.0; degree + 1];
    let mut right = vec![0.0; degree + 1];
    for j in 1..=degree {
        left[j] = t - knots[span + 1 - j];
        right[j] = knots[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let denom = right[r + 1] + left[j - r];
            let temp = if denom.abs() > 1e-30 {
                basis[r] / denom
            } else {
                0.0
            };
            basis[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        basis[j] = saved;
    }
    for (r, val) in basis.into_iter().enumerate() {
        row[span - degree + r] = val;
    }
    row
}

pub(crate) fn solve_linear_system<const K: usize>(
    matrix: &[Vec<f64>],
    rhs: &[[f64; K]],
) -> Option<Vec<[f64; K]>> {
    let n = matrix.len();
    if n == 0 || rhs.len() != n {
        return None;
    }
    let mut a: Vec<Vec<f64>> = matrix.to_vec();
    let mut b: Vec<[f64; K]> = rhs.to_vec();
    for col in 0..n {
        let mut pivot = col;
        let mut best = a[col][col].abs();
        for (row, r_vals) in a.iter().enumerate().skip(col + 1) {
            if r_vals[col].abs() > best {
                best = r_vals[col].abs();
                pivot = row;
            }
        }
        if best <= 1e-14 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let inv = 1.0 / a[col][col];
        for val in a[col].iter_mut().skip(col) {
            *val *= inv;
        }
        for val in &mut b[col] {
            *val *= inv;
        }
        for row in 0..n {
            if row == col {
                continue;
            }
            let factor = a[row][col];
            if factor.abs() <= 1e-18 {
                continue;
            }
            let (pivot_row, target_row) = if row < col {
                let (head, tail) = a.split_at_mut(col);
                (&tail[0], &mut head[row])
            } else {
                let (head, tail) = a.split_at_mut(row);
                (&head[col], &mut tail[0])
            };
            for (t, p) in target_row.iter_mut().zip(pivot_row.iter()).skip(col) {
                *t -= factor * *p;
            }
            let (b_pivot, b_target) = if row < col {
                let (head, tail) = b.split_at_mut(col);
                (&tail[0], &mut head[row])
            } else {
                let (head, tail) = b.split_at_mut(row);
                (&head[col], &mut tail[0])
            };
            for (t, p) in b_target.iter_mut().zip(b_pivot.iter()) {
                *t -= factor * *p;
            }
        }
    }
    Some(b)
}
