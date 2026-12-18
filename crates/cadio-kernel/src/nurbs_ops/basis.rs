//! Homogeneous B-spline evaluation, differentiation, and linear solver helpers.

use super::*;

// ---------------------------------------------------------------------------------------------
// Spline machinery
// ---------------------------------------------------------------------------------------------

/// A homogeneous tensor-product net and the two knot vectors that index it.
pub(super) struct TensorNet<'a> {
    pub(super) knots_u: &'a [f64],
    pub(super) degree_u: usize,
    pub(super) knots_v: &'a [f64],
    pub(super) degree_v: usize,
    pub(super) control: &'a [Vec<Homogeneous>],
}

impl<'a> TensorNet<'a> {
    pub(super) fn new(
        knots_u: &'a [f64],
        degree_u: usize,
        knots_v: &'a [f64],
        degree_v: usize,
        control: &'a [Vec<Homogeneous>],
    ) -> TensorNet<'a> {
        TensorNet {
            knots_u,
            degree_u,
            knots_v,
            degree_v,
            control,
        }
    }

    pub(super) fn eval(&self, u: f64, v: f64) -> Homogeneous {
        let (rows, columns) = (self.control.len(), self.control[0].len());
        let u = u.clamp(self.knots_u[self.degree_u], self.knots_u[rows]);
        let v = v.clamp(self.knots_v[self.degree_v], self.knots_v[columns]);
        let span_u = find_span(self.knots_u, self.degree_u, rows, u);
        let span_v = find_span(self.knots_v, self.degree_v, columns, v);
        let basis_u = basis_values(self.knots_u, self.degree_u, span_u, u);
        let basis_v = basis_values(self.knots_v, self.degree_v, span_v, v);
        let mut sum = [0.0; 4];
        for (index_u, value_u) in basis_u.iter().enumerate() {
            let row = span_u - self.degree_u + index_u;
            for (index_v, value_v) in basis_v.iter().enumerate() {
                let column = span_v - self.degree_v + index_v;
                let weight = value_u * value_v;
                for (axis, slot) in sum.iter_mut().enumerate() {
                    *slot += weight * self.control[row][column][axis];
                }
            }
        }
        sum
    }
}

/// The homogeneous control points of a curve.
pub(super) fn curve_homogeneous(curve: &NurbsCurve) -> Vec<Homogeneous> {
    curve
        .control
        .iter()
        .zip(&curve.weights)
        .map(|(point, weight)| {
            [
                point.x * weight,
                point.y * weight,
                point.z * weight,
                *weight,
            ]
        })
        .collect()
}

/// The homogeneous control net of a surface.
pub(super) fn surface_homogeneous(surface: &NurbsSurface) -> Vec<Vec<Homogeneous>> {
    surface
        .control
        .iter()
        .zip(&surface.weights)
        .map(|(points, weights)| {
            points
                .iter()
                .zip(weights)
                .map(|(point, weight)| {
                    [
                        point.x * weight,
                        point.y * weight,
                        point.z * weight,
                        *weight,
                    ]
                })
                .collect()
        })
        .collect()
}

pub(super) fn curve_from_homogeneous(
    degree: usize,
    knots: Vec<f64>,
    control: Vec<Homogeneous>,
) -> Result<NurbsCurve, KernelError> {
    let mut points = Vec::with_capacity(control.len());
    let mut weights = Vec::with_capacity(control.len());
    for point in &control {
        if !point[3].is_finite() || point[3] <= 0.0 {
            return Err(refused("a control weight that is not a positive number"));
        }
        points.push(Point3::new(
            point[0] / point[3],
            point[1] / point[3],
            point[2] / point[3],
        ));
        weights.push(point[3]);
    }
    NurbsCurve::new(degree, points, weights, knots)
        .map_err(|_| refused("a result that is not a well-formed rational B-spline curve"))
}

pub(super) fn surface_from_homogeneous(
    degree_u: usize,
    degree_v: usize,
    knots_u: Vec<f64>,
    knots_v: Vec<f64>,
    control: Vec<Vec<Homogeneous>>,
) -> Result<NurbsSurface, KernelError> {
    let mut points = Vec::with_capacity(control.len());
    let mut weights = Vec::with_capacity(control.len());
    for row in &control {
        let mut points_row = Vec::with_capacity(row.len());
        let mut weights_row = Vec::with_capacity(row.len());
        for point in row {
            if !point[3].is_finite() || point[3] <= 0.0 {
                return Err(refused("a control weight that is not a positive number"));
            }
            points_row.push(Point3::new(
                point[0] / point[3],
                point[1] / point[3],
                point[2] / point[3],
            ));
            weights_row.push(point[3]);
        }
        points.push(points_row);
        weights.push(weights_row);
    }
    NurbsSurface::new(degree_u, degree_v, points, weights, knots_u, knots_v)
        .map_err(|_| refused("a result that is not a well-formed rational B-spline surface"))
}

/// The value, first and second derivatives of a curve's homogeneous spline at `t`.
pub(super) fn curve_homogeneous_derivatives(
    curve: &NurbsCurve,
    control: &[Homogeneous],
    t: f64,
) -> [Homogeneous; 3] {
    let mut knots = curve.knots.clone();
    let mut degree = curve.degree;
    let mut current = control.to_vec();
    let mut out = [de_boor(&knots, degree, &current, t), [0.0; 4], [0.0; 4]];
    for slot in out.iter_mut().skip(1) {
        if degree == 0 {
            break;
        }
        let (next_knots, next) = differentiate_polygon(&knots, degree, &current);
        knots = next_knots;
        degree -= 1;
        current = next;
        *slot = de_boor(&knots, degree, &current, t);
    }
    out
}

/// The control polygon of a spline's derivative, on the derivative knot vector: the classical
/// difference `p·(P[i+1] − P[i]) / (U[i+p+1] − U[i+1])`.
pub(super) fn differentiate_polygon(
    knots: &[f64],
    degree: usize,
    control: &[Homogeneous],
) -> (Vec<f64>, Vec<Homogeneous>) {
    let mut out = Vec::with_capacity(control.len() - 1);
    for index in 0..control.len() - 1 {
        let denominator = knots[index + degree + 1] - knots[index + 1];
        let factor = if denominator > 0.0 {
            degree as f64 / denominator
        } else {
            0.0
        };
        let mut point = [0.0; 4];
        for (axis, slot) in point.iter_mut().enumerate() {
            *slot = (control[index + 1][axis] - control[index][axis]) * factor;
        }
        out.push(point);
    }
    (knots[1..knots.len() - 1].to_vec(), out)
}

/// The net of the surface's u derivative, on the trimmed u knot vector.
pub(super) fn differentiate_u(
    knots: &[f64],
    degree: usize,
    control: &[Vec<Homogeneous>],
) -> (Vec<f64>, Vec<Vec<Homogeneous>>) {
    let columns = control[0].len();
    let mut out = zeros(control.len() - 1, columns);
    for (row, polygon) in control.windows(2).enumerate() {
        let denominator = knots[row + degree + 1] - knots[row + 1];
        let factor = if denominator > 0.0 {
            degree as f64 / denominator
        } else {
            0.0
        };
        for column in 0..columns {
            for (axis, slot) in out[row][column].iter_mut().enumerate() {
                *slot = (polygon[1][column][axis] - polygon[0][column][axis]) * factor;
            }
        }
    }
    (knots[1..knots.len() - 1].to_vec(), out)
}

/// The net of the surface's v derivative, on the trimmed v knot vector.
pub(super) fn differentiate_v(
    knots: &[f64],
    degree: usize,
    control: &[Vec<Homogeneous>],
) -> (Vec<f64>, Vec<Vec<Homogeneous>>) {
    let mut out = Vec::with_capacity(control.len());
    for row in control {
        let (trimmed, polygon) = differentiate_polygon(knots, degree, row);
        debug_assert_eq!(trimmed.len(), knots.len() - 2);
        out.push(polygon);
    }
    (knots[1..knots.len() - 1].to_vec(), out)
}

/// The value of one homogeneous B-spline at `t`, by de Boor's algorithm.
pub(super) fn de_boor(
    knots: &[f64],
    degree: usize,
    control: &[Homogeneous],
    t: f64,
) -> Homogeneous {
    let t = t.clamp(knots[degree], knots[control.len()]);
    let span = find_span(knots, degree, control.len(), t);
    let mut work: Vec<Homogeneous> = (0..=degree)
        .map(|index| control[span - degree + index])
        .collect();
    for level in 1..=degree {
        for index in (level..=degree).rev() {
            let at = span - degree + index;
            let denominator = knots[at + degree + 1 - level] - knots[at];
            let alpha = if denominator > 0.0 {
                (t - knots[at]) / denominator
            } else {
                0.0
            };
            let (head, tail) = work.split_at_mut(index);
            for (slot, prev_val) in tail[0].iter_mut().zip(head[index - 1].iter()) {
                *slot = (1.0 - alpha) * *prev_val + alpha * *slot;
            }
        }
    }
    work[degree]
}

/// The degree-`degree` basis functions that are non-zero on `span`, evaluated at `t`.
pub(super) fn basis_values(knots: &[f64], degree: usize, span: usize, t: f64) -> Vec<f64> {
    let mut values = vec![0.0; degree + 1];
    let mut left = vec![0.0; degree + 1];
    let mut right = vec![0.0; degree + 1];
    values[0] = 1.0;
    for level in 1..=degree {
        left[level] = t - knots[span + 1 - level];
        right[level] = knots[span + level] - t;
        let mut saved = 0.0;
        for index in 0..level {
            let denominator = right[index + 1] + left[level - index];
            let temp = if denominator == 0.0 {
                0.0
            } else {
                values[index] / denominator
            };
            values[index] = saved + right[index + 1] * temp;
            saved = left[level - index] * temp;
        }
        values[level] = saved;
    }
    values
}

/// One row of the collocation matrix: every basis function at `t`, in index order.
pub(super) fn basis_row(knots: &[f64], degree: usize, count: usize, t: f64) -> Vec<f64> {
    let span = find_span(knots, degree, count, t);
    let values = basis_values(knots, degree, span, t);
    let mut row = vec![0.0; count];
    row[span - degree..=span].copy_from_slice(&values);
    row
}

/// The knot span containing `t`, as the index `k` with `U[k] <= t < U[k+1]`.
pub(super) fn find_span(knots: &[f64], degree: usize, count: usize, t: f64) -> usize {
    if t >= knots[count] {
        return count - 1;
    }
    if t <= knots[degree] {
        return degree;
    }
    let (mut low, mut high) = (degree, count);
    let mut middle = (low + high) / 2;
    while t < knots[middle] || t >= knots[middle + 1] {
        if t < knots[middle] {
            high = middle;
        } else {
            low = middle;
        }
        middle = (low + high) / 2;
        if middle == low {
            break;
        }
    }
    middle
}

/// How often `value` appears in the knot vector.
/// How often `value` appears in the knot vector, counted by exact equality.
///
/// The count has to agree with `find_span`, which places a parameter after every knot it equals;
/// a tolerance here would claim repeats the span lookup cannot see and index past the net. Knots
/// are produced from one value, so a repeat is always a bit-for-bit repeat.
pub(super) fn multiplicity(knots: &[f64], value: f64) -> usize {
    knots.iter().filter(|knot| **knot == value).count()
}

/// Whether a parameter is inside a domain with room on both sides.
///
/// The margin is the model's own knot clustering: two knots within `f64::EPSILON` of each other
/// are one knot to `NurbsSurface::validate`, so an insertion or split that close to an end would
/// produce a spline the model refuses.
pub(super) fn strictly_inside(value: f64, low: f64, high: f64) -> bool {
    value.is_finite()
        && value > low
        && value < high
        && value - low > f64::EPSILON
        && high - value > f64::EPSILON
}

/// The Greville abscissae of a knot vector: one strictly increasing sample per basis function,
/// the parameter each control point is most closely attached to.
pub(super) fn greville(knots: &[f64], degree: usize) -> Vec<f64> {
    let count = knots.len() - degree - 1;
    (0..count)
        .map(|index| {
            if degree == 0 {
                knots[index]
            } else {
                knots[index + 1..=index + degree].iter().sum::<f64>() / degree as f64
            }
        })
        .collect()
}

/// Solve `matrix · x = rhs` by Gaussian elimination with partial pivoting, on `columns` of the
/// right-hand side. `None` when the matrix has no pivot: the samples did not determine a net.
pub(super) fn solve(
    mut matrix: Vec<Vec<f64>>,
    mut rhs: Vec<Homogeneous>,
    columns: usize,
) -> Option<Vec<Homogeneous>> {
    let size = matrix.len();
    if rhs.len() != size || size == 0 {
        return None;
    }
    for column in 0..size {
        let mut pivot = column;
        for row in column + 1..size {
            if matrix[row][column].abs() > matrix[pivot][column].abs() {
                pivot = row;
            }
        }
        if matrix[pivot][column].abs() <= f64::MIN_POSITIVE {
            return None;
        }
        matrix.swap(column, pivot);
        rhs.swap(column, pivot);
        let divisor = matrix[column][column];
        for row in column + 1..size {
            let factor = matrix[row][column] / divisor;
            if factor == 0.0 {
                continue;
            }
            let (m_head, m_tail) = matrix.split_at_mut(row);
            for (m_row, m_col) in m_tail[0].iter_mut().zip(m_head[column].iter()).skip(column) {
                *m_row -= factor * *m_col;
            }
            let (r_head, r_tail) = rhs.split_at_mut(row);
            for (r_row, r_col) in r_tail[0]
                .iter_mut()
                .zip(r_head[column].iter())
                .take(columns)
            {
                *r_row -= factor * *r_col;
            }
        }
    }
    for column in (0..size).rev() {
        let divisor = matrix[column][column];
        for entry in rhs[column].iter_mut().take(columns) {
            *entry /= divisor;
        }
        for row in 0..column {
            let factor = matrix[row][column];
            if factor == 0.0 {
                continue;
            }
            let (r_head, r_tail) = rhs.split_at_mut(column);
            for (r_row, r_col) in r_head[row].iter_mut().zip(r_tail[0].iter()).take(columns) {
                *r_row -= factor * *r_col;
            }
        }
    }
    Some(rhs)
}

pub(super) fn zeros(rows: usize, columns: usize) -> Vec<Vec<Homogeneous>> {
    vec![vec![[0.0; 4]; columns]; rows]
}

pub(super) fn transpose(net: &[Vec<Homogeneous>]) -> Vec<Vec<Homogeneous>> {
    (0..net[0].len())
        .map(|column| net.iter().map(|row| row[column]).collect())
        .collect()
}

pub(super) fn xyz(point: Homogeneous) -> Vector3 {
    Vector3::new(point[0], point[1], point[2])
}
