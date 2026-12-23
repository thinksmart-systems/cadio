//! NURBS wall panel and cap interpolation for sweep and loft.

use super::*;

// ---------------------------------------------------------------------------------------------
// The patch: one window of the profile, one run of the stations
// ---------------------------------------------------------------------------------------------

/// One wall patch, and where along `v` its rows stand.
pub(super) struct Panel {
    pub(super) surface: cadio_model::NurbsSurface,
    pub(super) params: Vec<f64>,
}

/// The patch carrying a window of the profile through `rows`, interpolated in `v`.
///
/// The columns are interpolated rather than the surface, because one station's ring is one
/// control polygon: an interpolant that passes through every section's own polygon passes through
/// every section's own ring, which is the property a loft is stated in.
pub(super) fn panel(
    rows: &[Vec<Point3>],
    row_weights: &[&[f64]],
    window: Window,
) -> Result<Panel, KernelError> {
    let options = LoftOptions::default();
    panel_with_options(rows, row_weights, window, &options)
}

pub(super) fn panel_with_options(
    rows: &[Vec<Point3>],
    row_weights: &[&[f64]],
    window: Window,
    options: &LoftOptions,
) -> Result<Panel, KernelError> {
    if options.start_tangent.is_none() && options.end_tangent.is_none() {
        let (degree, knots, params) = v_layout(rows);
        let columns = 2 * window.pieces() + 1;
        let mut control: Vec<Vec<Point3>> = Vec::with_capacity(columns);
        let mut weights: Vec<Vec<f64>> = Vec::with_capacity(columns);
        for column in 0..columns {
            let at = 2 * window.from + column;
            let values: Vec<Point3> = rows.iter().map(|row| row[at]).collect();
            let column_weights: Vec<f64> = row_weights.iter().map(|row| row[at]).collect();
            if weights_vary(&column_weights) {
                let fitted = fit_homogeneous(&values, &column_weights, degree, &knots, &params)?;
                control.push(fitted.0);
                weights.push(fitted.1);
            } else {
                let fitted = interpolate(&values, degree, &knots, &params).ok_or(
                    KernelError::Degenerate {
                        what: "the sections do not determine a smooth wall between them",
                    },
                )?;
                control.push(fitted);
                weights.push(vec![column_weights[0]; rows.len()]);
            }
        }
        let surface = cadio_model::NurbsSurface::new(
            2,
            degree,
            control,
            weights,
            window_knots(window.pieces()),
            knots,
        )
        .map_err(|_| KernelError::Degenerate {
            what: "the sweep's own surface is not a well-formed rational B-spline surface",
        })?;
        return Ok(Panel { surface, params });
    }

    let k = rows.len();
    let params = chord_params(rows);
    let degree = 3usize;
    let n_ctrl = k + 2;
    let mut knots = vec![0.0; 4];
    for &p in &params[1..(k - 1)] {
        knots.push(p);
    }
    knots.extend(std::iter::repeat_n(1.0, 4));

    let columns = 2 * window.pieces() + 1;
    let mut control: Vec<Vec<Point3>> = Vec::with_capacity(columns);
    let mut weights: Vec<Vec<f64>> = Vec::with_capacity(columns);
    for column in 0..columns {
        let at = 2 * window.from + column;
        let values: Vec<Point3> = rows.iter().map(|row| row[at]).collect();
        let column_weights: Vec<f64> = row_weights.iter().map(|row| row[at]).collect();
        let d_start = match options.start_tangent {
            Some(t) => t * options.start_magnitude,
            None => {
                let dt = (params[1] - params[0]).max(1e-12);
                (Vector3::from(values[1]) - Vector3::from(values[0])) * (1.0 / dt)
            }
        };
        let d_end = match options.end_tangent {
            Some(t) => t * options.end_magnitude,
            None => {
                let dt = (params[k - 1] - params[k - 2]).max(1e-12);
                (Vector3::from(values[k - 1]) - Vector3::from(values[k - 2])) * (1.0 / dt)
            }
        };
        if weights_vary(&column_weights) {
            let dt_start = (params[1] - params[0]).max(1e-12);
            let dt_end = (params[k - 1] - params[k - 2]).max(1e-12);
            let dw_start = (column_weights[1] - column_weights[0]) / dt_start;
            let dw_end = (column_weights[k - 1] - column_weights[k - 2]) / dt_end;
            let h_values: Vec<Point3> = values
                .iter()
                .zip(&column_weights)
                .map(|(point, weight)| {
                    Point3::new(point.x * weight, point.y * weight, point.z * weight)
                })
                .collect();
            let w_values: Vec<Point3> = column_weights
                .iter()
                .map(|weight| Point3::new(*weight, 0.0, 0.0))
                .collect();
            let h_start = d_start * column_weights[0] + Vector3::from(values[0]) * dw_start;
            let h_end = d_end * column_weights[k - 1] + Vector3::from(values[k - 1]) * dw_end;
            let h_control = interpolate_with_tangents(&h_values, &knots, &params, h_start, h_end)
                .ok_or(KernelError::Degenerate {
                what: "the tangent-constrained sections do not determine a smooth wall",
            })?;
            let w_control = interpolate_with_tangents(
                &w_values,
                &knots,
                &params,
                Vector3::new(dw_start, 0.0, 0.0),
                Vector3::new(dw_end, 0.0, 0.0),
            )
            .ok_or(KernelError::Degenerate {
                what: "the tangent-constrained sections do not determine a smooth wall",
            })?;
            let mut points = Vec::with_capacity(n_ctrl);
            let mut control_weights = Vec::with_capacity(n_ctrl);
            for (h, w) in h_control.iter().zip(&w_control) {
                let weight = w.x;
                if !(weight.is_finite() && weight > 1e-12) {
                    return Err(KernelError::Degenerate {
                        what: "the interpolated section weights are not positive along the loft",
                    });
                }
                points.push(Point3::new(h.x / weight, h.y / weight, h.z / weight));
                control_weights.push(weight);
            }
            control.push(points);
            weights.push(control_weights);
        } else {
            let fitted = interpolate_with_tangents(&values, &knots, &params, d_start, d_end)
                .ok_or(KernelError::Degenerate {
                    what: "the tangent-constrained sections do not determine a smooth wall",
                })?;
            control.push(fitted);
            weights.push(vec![column_weights[0]; n_ctrl]);
        }
    }
    let surface = cadio_model::NurbsSurface::new(
        2,
        degree,
        control,
        weights,
        window_knots(window.pieces()),
        knots,
    )
    .map_err(|_| KernelError::Degenerate {
        what: "the tangent-constrained loft surface is not a well-formed NURBS surface",
    })?;
    Ok(Panel { surface, params })
}

fn weights_vary(weights: &[f64]) -> bool {
    weights
        .iter()
        .any(|weight| (weight - weights[0]).abs() > 1e-12)
}

/// Fit control points and weights in homogeneous coordinates so every section's rational curve is
/// reproduced exactly.
fn fit_homogeneous(
    values: &[Point3],
    weights: &[f64],
    degree: usize,
    knots: &[f64],
    params: &[f64],
) -> Result<(Vec<Point3>, Vec<f64>), KernelError> {
    let homogeneous: Vec<Point3> = values
        .iter()
        .zip(weights)
        .map(|(point, weight)| Point3::new(point.x * weight, point.y * weight, point.z * weight))
        .collect();
    let weight_values: Vec<Point3> = weights
        .iter()
        .map(|weight| Point3::new(*weight, 0.0, 0.0))
        .collect();
    let h_control =
        interpolate(&homogeneous, degree, knots, params).ok_or(KernelError::Degenerate {
            what: "the sections do not determine a smooth wall between them",
        })?;
    let w_control =
        interpolate(&weight_values, degree, knots, params).ok_or(KernelError::Degenerate {
            what: "the sections do not determine a smooth wall between them",
        })?;
    let mut points = Vec::with_capacity(h_control.len());
    let mut control_weights = Vec::with_capacity(w_control.len());
    for (h, w) in h_control.iter().zip(&w_control) {
        let weight = w.x;
        if !(weight.is_finite() && weight > 1e-12) {
            return Err(KernelError::Degenerate {
                what: "the interpolated section weights are not positive along the loft",
            });
        }
        points.push(Point3::new(h.x / weight, h.y / weight, h.z / weight));
        control_weights.push(weight);
    }
    Ok((points, control_weights))
}

/// The flat disc that closes a ring: `v` runs from the rim to the ring's own centre.
pub(super) fn cap_surface(
    net: &Net,
    rim: &[Point3],
    window: Window,
    centre: Point3,
) -> Result<cadio_model::NurbsSurface, KernelError> {
    // The centre is stated as a ring `NUB` across rather than as one point repeated: a row whose
    // points are all equal leaves the patch's normal there to the rounding of a cancellation, and
    // a normal that is noise reads as a fold. A ring this small states the normal the disc has
    // everywhere, and the mesher treats a ring below its own point identity as the point it is, so
    // the cap still closes as a fan to that point.
    const NUB: f64 = 1e-10;
    let reach = rim
        .iter()
        .map(|point| point.distance(centre))
        .fold(0.0f64, f64::max);
    let shrink = if reach > 0.0 { NUB / reach } else { 0.0 };
    let offset = |point: Point3| Vector3::from(point) - Vector3::from(centre);
    let control: Vec<Vec<Point3>> = rim
        .iter()
        .map(|point| vec![*point, centre + offset(*point) * shrink])
        .collect();
    let weights: Vec<Vec<f64>> = net.weights[2 * window.from..=2 * window.to]
        .iter()
        .map(|weight| vec![*weight, *weight])
        .collect();
    cadio_model::NurbsSurface::new(
        2,
        1,
        control,
        weights,
        window_knots(window.pieces()),
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .map_err(|_| KernelError::Degenerate {
        what: "the cap's own surface is not a well-formed rational B-spline surface",
    })
}

/// The flat annular ring patch joining an outer rim (`v = 0`) to a concentric inner rim (`v = 1`).
pub(super) fn annular_cap_surface(
    net: &Net,
    outer_rim: &[Point3],
    inner_rim: &[Point3],
    window: Window,
) -> Result<cadio_model::NurbsSurface, KernelError> {
    let control: Vec<Vec<Point3>> = outer_rim
        .iter()
        .zip(inner_rim)
        .map(|(outer, inner)| vec![*outer, *inner])
        .collect();
    let weights: Vec<Vec<f64>> = net.weights[2 * window.from..=2 * window.to]
        .iter()
        .map(|weight| vec![*weight, *weight])
        .collect();
    cadio_model::NurbsSurface::new(
        2,
        1,
        control,
        weights,
        window_knots(window.pieces()),
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .map_err(|_| KernelError::Degenerate {
        what: "the annular cap's own surface is not a well-formed rational B-spline surface",
    })
}

/// The degree, knots and station parameters of a `v` direction through `rows` stations.
///
/// The stations are spaced by the distance between them, not by their index. A loft whose sections
/// stand at `z = 0`, `0.5` and `2.5` is not a loft whose middle section is half way along `v`:
/// spacing the parameters by index fits `z(v) = 3v² - 0.5v` through them, whose slope at the start
/// is negative — the wall leaves the start cap *backwards*, crosses it, and passes through itself.
/// Chord-length parameters put the middle section at `v = 0.2`, where the interpolant through three
/// collinear-in-`z` stations is the straight line they describe. The knots are then Piegl and
/// Tiller's averages of those parameters, which keeps the collocation matrix solvable.
///
/// The parameters are already the share of the way along `v` each row stands at, so a caller that
/// wants to probe the patch *at* a station has the number it needs.
fn v_layout(rows: &[Vec<Point3>]) -> (usize, Vec<f64>, Vec<f64>) {
    let count = rows.len();
    let degree = 3.min(count - 1).max(1);
    let params = chord_params(rows);
    let mut knots = vec![0.0; degree + 1];
    for index in 1..=(count - degree - 1) {
        let sum: f64 = params[index..index + degree].iter().sum();
        knots.push(sum / degree as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, degree + 1));
    (degree, knots, params)
}

/// How far along `v` each row stands, by the chord length between the rows' own centres.
///
/// Rows that all stand in one place have no chord to measure: they state uniform parameters rather
/// than dividing by zero. The callers have already refused a loft of no length, so this is the
/// fallback of a surface that is degenerate anyway, not a case a caller can reach.
fn chord_params(rows: &[Vec<Point3>]) -> Vec<f64> {
    let centres: Vec<Point3> = rows.iter().map(|row| row_centre(row)).collect();
    let steps: Vec<f64> = centres
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .collect();
    let total: f64 = steps.iter().sum();
    let uniform = |count: usize| -> Vec<f64> {
        (0..count)
            .map(|index| index as f64 / (count - 1) as f64)
            .collect()
    };
    if !total.is_finite() || total <= 0.0 || steps.iter().any(|step| *step <= 0.0) {
        return uniform(rows.len());
    }
    let mut walked = 0.0;
    let mut params = Vec::with_capacity(rows.len());
    params.push(0.0);
    for step in steps {
        walked += step;
        params.push(walked / total);
    }
    params
}

/// The centre of a ring's own control polygon: the point the ring stands about.
///
/// A closed ring repeats its first corner at the end, so the closing point is not counted twice.
pub(super) fn row_centre(row: &[Point3]) -> Point3 {
    let closes = row.len() > 2 && row[0] == row[row.len() - 1];
    let count = if closes { row.len() - 1 } else { row.len() };
    let sum = row[..count]
        .iter()
        .fold(Vector3::ZERO, |sum, point| sum + Vector3::from(*point));
    let mean = sum * (1.0 / count as f64);
    Point3::new(mean.x, mean.y, mean.z)
}

/// Solve the `(K + 2) × (K + 2)` clamped-end cubic B-spline interpolation system with end
/// derivative equations `S_v(u, 0) = d_start` and `S_v(u, 1) = d_end`.
fn interpolate_with_tangents(
    values: &[Point3],
    knots: &[f64],
    params: &[f64],
    d_start: Vector3,
    d_end: Vector3,
) -> Option<Vec<Point3>> {
    let k = values.len();
    let count = k + 2;
    let degree = 3usize;
    if knots.len() != count + degree + 1 || params.len() != k || k < 2 {
        return None;
    }
    let mut matrix = vec![vec![0.0; count]; count];
    let mut rhs = vec![Vector3::ZERO; count];

    matrix[0][0] = 1.0;
    rhs[0] = Vector3::from(values[0]);

    matrix[1][0] = -1.0;
    matrix[1][1] = 1.0;
    rhs[1] = d_start * (knots[4] / 3.0);

    for i in 1..(k - 1) {
        let span = find_span(knots, degree, count, params[i]);
        let basis = basis_values(knots, degree, span, params[i]);
        matrix[i + 1][span - degree..=span].copy_from_slice(&basis);
        rhs[i + 1] = Vector3::from(values[i]);
    }

    matrix[k][k] = -1.0;
    matrix[k][k + 1] = 1.0;
    rhs[k] = d_end * ((1.0 - knots[k + 1]) / 3.0);

    matrix[k + 1][k + 1] = 1.0;
    rhs[k + 1] = Vector3::from(values[k - 1]);

    solve_linear_points(matrix, rhs)
}

/// The control points of the degree-`degree` spline whose curve passes through `values` at
/// `params`, on `knots`.
///
/// A clamped spline through `n` parameters is `n` linear conditions, so the net is one solve of a
/// square system: Gaussian elimination with partial pivoting, which is what a knot vector this
/// small and this well conditioned needs.
fn interpolate(
    values: &[Point3],
    degree: usize,
    knots: &[f64],
    params: &[f64],
) -> Option<Vec<Point3>> {
    let count = values.len();
    if knots.len() != count + degree + 1 || params.len() != count {
        return None;
    }
    let mut matrix: Vec<Vec<f64>> = Vec::with_capacity(count);
    for parameter in params {
        let span = find_span(knots, degree, count, *parameter);
        let basis = basis_values(knots, degree, span, *parameter);
        let mut row = vec![0.0; count];
        row[span - degree..=span].copy_from_slice(&basis);
        matrix.push(row);
    }
    let rhs: Vec<Vector3> = values.iter().map(|point| Vector3::from(*point)).collect();
    solve_linear_points(matrix, rhs)
}

fn solve_linear_points(mut matrix: Vec<Vec<f64>>, mut rhs: Vec<Vector3>) -> Option<Vec<Point3>> {
    let count = rhs.len();
    if matrix.len() != count || count == 0 {
        return None;
    }
    for column in 0..count {
        let mut pivot = column;
        for row in column + 1..count {
            if matrix[row][column].abs() > matrix[pivot][column].abs() {
                pivot = row;
            }
        }
        if matrix[pivot][column].abs() <= 1e-12 {
            return None;
        }
        matrix.swap(column, pivot);
        rhs.swap(column, pivot);
        let head = matrix[column][column];
        for row in column + 1..count {
            let factor = matrix[row][column] / head;
            if factor == 0.0 {
                continue;
            }
            let (head, tail) = matrix.split_at_mut(row);
            let source = &head[column][column..];
            let target = &mut tail[0][column..];
            for (slot, value) in target.iter_mut().zip(source) {
                *slot -= factor * value;
            }
            rhs[row] = rhs[row] - rhs[column] * factor;
        }
    }
    for column in (0..count).rev() {
        let mut point = rhs[column];
        for at in (column + 1)..count {
            let factor = matrix[column][at];
            if factor != 0.0 {
                point = point - rhs[at] * factor;
            }
        }
        rhs[column] = point * (1.0 / matrix[column][column]);
    }
    Some(
        rhs.into_iter()
            .map(|point| Point3::new(point.x, point.y, point.z))
            .collect(),
    )
}

/// The knot span `k` with `knots[k] <= t < knots[k + 1]`, in `[degree, count - 1]`.
fn find_span(knots: &[f64], degree: usize, count: usize, t: f64) -> usize {
    if t >= knots[count] {
        return count - 1;
    }
    let mut span = degree;
    while span + 1 < count && knots[span + 1] <= t {
        span += 1;
    }
    span
}

/// The `degree + 1` basis functions that are not zero at `t`, in knot order.
fn basis_values(knots: &[f64], degree: usize, span: usize, t: f64) -> Vec<f64> {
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
            let share = if denominator == 0.0 {
                0.0
            } else {
                values[index] / denominator
            };
            values[index] = saved + right[index + 1] * share;
            saved = left[level - index] * share;
        }
        values[level] = saved;
    }
    values
}
