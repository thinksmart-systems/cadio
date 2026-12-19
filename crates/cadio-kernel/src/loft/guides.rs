//! Guide-curve coupling for lofted sections.

use super::*;

/// How many stations along `v` a guided loft samples, including the ends.
const GUIDE_STATIONS: usize = 25;

struct GuideAnchor {
    u_start: f64,
    u_end: f64,
}

pub(super) struct GuidedRows {
    pub(super) stations: Vec<Station>,
    pub(super) rows: Vec<Vec<Point3>>,
    pub(super) weights: Vec<Vec<f64>>,
}

/// Add intermediate guided cross-sections between the input sections.
pub(super) fn guided_rows(
    sections: &[LoftSection],
    nets: &[Net],
    base_stations: &[Station],
    guides: &[CurveDef],
    tolerance: Tolerance,
) -> Result<GuidedRows, KernelError> {
    let tol = tolerance.linear();
    let count = sections.len();
    let pieces = nets[0].pieces;
    let mut anchors = Vec::with_capacity(guides.len());
    for guide in guides {
        validate_guide_curve(guide, tol)?;
        let start = guide.point_at(0.0);
        let end = guide.point_at(1.0);
        if sections[0].plane.offset_of(start).abs() > tol {
            return Err(KernelError::Degenerate {
                what: "a guide curve does not start on the first section plane",
            });
        }
        if sections[count - 1].plane.offset_of(end).abs() > tol {
            return Err(KernelError::Degenerate {
                what: "a guide curve does not end on the last section plane",
            });
        }
        let start_2d = sections[0].plane.to_2d(start);
        let (u_start, distance_start) = nearest_on_net(&nets[0], start_2d);
        if distance_start > tol {
            return Err(KernelError::Degenerate {
                what: "a guide curve starts away from the first section's profile boundary",
            });
        }
        let end_2d = sections[count - 1].plane.to_2d(end);
        let (u_end, distance_end) = nearest_on_net(&nets[count - 1], end_2d);
        if distance_end > tol {
            return Err(KernelError::Degenerate {
                what: "a guide curve ends away from the last section's profile boundary",
            });
        }
        let mut delta = u_end - u_start;
        let period = pieces as f64;
        while delta > period * 0.5 {
            delta -= period;
        }
        while delta < -period * 0.5 {
            delta += period;
        }
        anchors.push(GuideAnchor {
            u_start,
            u_end: u_start + delta,
        });
    }

    let section_v = section_parameters(base_stations)?;
    let section_rows: Vec<Vec<Point3>> = sections
        .iter()
        .zip(nets)
        .map(|(section, net)| {
            net.points
                .iter()
                .map(|point| section.plane.point_at(point.x, point.y, 0.0))
                .collect()
        })
        .collect();
    let section_weights: Vec<Vec<f64>> = nets.iter().map(|net| net.weights.clone()).collect();

    let mut samples: Vec<f64> = (0..GUIDE_STATIONS)
        .map(|index| index as f64 / (GUIDE_STATIONS - 1) as f64)
        .collect();
    for &value in &section_v {
        if let Some(existing) = samples
            .iter_mut()
            .find(|sample| (**sample - value).abs() <= 1e-9)
        {
            *existing = value;
        } else {
            samples.push(value);
        }
    }
    samples.sort_by(f64::total_cmp);
    let mut unique = Vec::with_capacity(samples.len());
    for value in samples {
        if unique
            .last()
            .is_none_or(|last: &f64| (value - *last).abs() > 1e-12)
        {
            unique.push(value);
        }
    }

    let mut stations = Vec::with_capacity(unique.len());
    let mut rows = Vec::with_capacity(unique.len());
    let mut weights = Vec::with_capacity(unique.len());
    let mut previous_guide_params = vec![0.0f64; guides.len()];
    for &v in &unique {
        if let Some(index) = section_v
            .iter()
            .position(|section_value| (section_value - v).abs() <= 1e-10)
        {
            stations.push(base_stations[index]);
            rows.push(section_rows[index].clone());
            weights.push(section_weights[index].clone());
            if index == 0 {
                previous_guide_params.fill(0.0);
            }
            continue;
        }
        let mut lower = 0usize;
        while lower + 1 < count && section_v[lower + 1] < v {
            lower += 1;
        }
        let lower = lower.min(count - 2);
        let upper = lower + 1;
        let span = (section_v[upper] - section_v[lower]).max(1e-12);
        let t = ((v - section_v[lower]) / span).clamp(0.0, 1.0);
        let plane = interpolate_plane(&sections[lower].plane, &sections[upper].plane, t);
        let lower_net = &nets[lower];
        let upper_net = &nets[upper];
        let base_points: Vec<Point2> = lower_net
            .points
            .iter()
            .zip(&upper_net.points)
            .map(|(a, b)| Point2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t))
            .collect();
        let base_weights: Vec<f64> = lower_net
            .weights
            .iter()
            .zip(&upper_net.weights)
            .map(|(a, b)| a + (b - a) * t)
            .collect();
        let base_row: Vec<Point3> = base_points
            .iter()
            .map(|point| plane.point_at(point.x, point.y, 0.0))
            .collect();
        let centre_3d = row_centre(&base_row);
        let centre = plane.to_2d(centre_3d);

        let mut targets = Vec::with_capacity(guides.len());
        for (guide_index, guide) in guides.iter().enumerate() {
            let guess = previous_guide_params[guide_index];
            let (t_hit, hit) =
                intersect_plane_curve(plane.origin, plane.normal, guide, guess, tol)?;
            previous_guide_params[guide_index] = t_hit;
            targets.push(plane.to_2d(hit));
        }

        let sources: Vec<Point2> = anchors
            .iter()
            .map(|anchor| {
                let u = anchor.u_start + (anchor.u_end - anchor.u_start) * v;
                eval_net_local(&base_points, &base_weights, pieces, u)
            })
            .collect();

        let (c, s, tx, ty, residuals) = if guides.len() == 1 {
            let from = Point2::new(sources[0].x - centre.x, sources[0].y - centre.y);
            let to = Point2::new(targets[0].x - centre.x, targets[0].y - centre.y);
            let denominator = from.x * from.x + from.y * from.y;
            let reach = to.x.hypot(to.y);
            if denominator <= 1e-24 || reach <= tol.max(1e-12) {
                return Err(KernelError::Degenerate {
                    what: "a single guide collapses the cross-section scale to zero",
                });
            }
            let c = (to.x * from.x + to.y * from.y) / denominator;
            let s = (to.y * from.x - to.x * from.y) / denominator;
            let scale = c.hypot(s);
            if !scale.is_finite() || scale <= tol.max(1e-12) {
                return Err(KernelError::Degenerate {
                    what: "a single guide collapses the cross-section scale to zero",
                });
            }
            let tx = centre.x - (c * centre.x - s * centre.y);
            let ty = centre.y - (s * centre.x + c * centre.y);
            (c, s, tx, ty, None)
        } else {
            let (c, s, tx, ty) = solve_similarity_2d(&sources, &targets)?;
            let scale = c.hypot(s);
            if !scale.is_finite() || scale <= tol.max(1e-12) {
                return Err(KernelError::Degenerate {
                    what: "guide curves collapse the cross-section scale to zero",
                });
            }
            let residuals = if guides.len() > 2 {
                let mut residuals = Vec::with_capacity(guides.len());
                for (source, target) in sources.iter().zip(&targets) {
                    let mapped = Point2::new(
                        c * source.x - s * source.y + tx,
                        s * source.x + c * source.y + ty,
                    );
                    residuals.push(Point2::new(target.x - mapped.x, target.y - mapped.y));
                }
                Some(residuals)
            } else {
                None
            };
            (c, s, tx, ty, residuals)
        };

        let size = base_points
            .iter()
            .map(|point| point.distance(centre))
            .fold(0.0f64, f64::max);
        let smoothing = (size * 1e-6).max(1e-12);
        let smoothing2 = smoothing * smoothing;
        let mut transformed = Vec::with_capacity(base_points.len());
        for point in &base_points {
            let mut mapped = Point2::new(
                c * point.x - s * point.y + tx,
                s * point.x + c * point.y + ty,
            );
            if let Some(residuals) = &residuals {
                let mut total = 0.0f64;
                let mut shift = Point2::new(0.0, 0.0);
                for (residual, source) in residuals.iter().zip(&sources) {
                    let dx = point.x - source.x;
                    let dy = point.y - source.y;
                    let weight = 1.0 / (dx * dx + dy * dy + smoothing2);
                    total += weight;
                    shift =
                        Point2::new(shift.x + residual.x * weight, shift.y + residual.y * weight);
                }
                if total > 0.0 {
                    mapped = Point2::new(mapped.x + shift.x / total, mapped.y + shift.y / total);
                }
            }
            transformed.push(plane.point_at(mapped.x, mapped.y, 0.0));
        }
        stations.push(Station {
            centre: plane.origin,
            x: plane.x_axis,
            y: plane.y_axis(),
            scale: 1.0,
        });
        rows.push(transformed);
        weights.push(base_weights);
    }
    Ok(GuidedRows {
        stations,
        rows,
        weights,
    })
}

fn section_parameters(stations: &[Station]) -> Result<Vec<f64>, KernelError> {
    let mut lengths = Vec::with_capacity(stations.len());
    let mut total = 0.0f64;
    for pair in stations.windows(2) {
        let step = pair[0].centre.distance(pair[1].centre);
        if !step.is_finite() || step <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "the sections give no path along which to place guide stations",
            });
        }
        lengths.push(step);
        total += step;
    }
    if !total.is_finite() || total <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "the sections give no path along which to place guide stations",
        });
    }
    let mut walked = 0.0f64;
    let mut values = Vec::with_capacity(stations.len());
    values.push(0.0);
    for length in lengths {
        walked += length;
        values.push(walked / total);
    }
    if let Some(last) = values.last_mut() {
        *last = 1.0;
    }
    Ok(values)
}

fn interpolate_plane(a: &Plane, b: &Plane, t: f64) -> Plane {
    let origin = Point3::new(
        a.origin.x + (b.origin.x - a.origin.x) * t,
        a.origin.y + (b.origin.y - a.origin.y) * t,
        a.origin.z + (b.origin.z - a.origin.z) * t,
    );
    let normal = (a.normal * (1.0 - t) + b.normal * t)
        .normalized()
        .unwrap_or(a.normal);
    let x_axis = a.x_axis * (1.0 - t) + b.x_axis * t;
    Plane::new(origin, normal, x_axis)
}

fn validate_guide_curve(guide: &CurveDef, tol: f64) -> Result<(), KernelError> {
    let mut first: Option<Point3> = None;
    let mut span = 0.0f64;
    for step in 0..=8 {
        let point = guide.point_at(step as f64 / 8.0);
        if !(point.x.is_finite() && point.y.is_finite() && point.z.is_finite()) {
            return Err(KernelError::Degenerate {
                what: "a guide curve has a non-finite point",
            });
        }
        match first {
            Some(start) => span = span.max(start.distance(point)),
            None => first = Some(point),
        }
    }
    if !(span.is_finite() && span > tol.max(1e-12)) {
        return Err(KernelError::Degenerate {
            what: "a guide curve is degenerate and has no length",
        });
    }
    let start = guide.point_at(0.0);
    let end = guide.point_at(1.0);
    if start.distance(end) <= tol.max(1e-12) {
        return Err(KernelError::Degenerate {
            what: "a guide curve's start and end coincide",
        });
    }
    Ok(())
}

fn piece_point(net: &Net, piece: usize, t: f64) -> Point2 {
    let at = piece % net.pieces;
    let p0 = net.points[2 * at];
    let p1 = net.points[2 * at + 1];
    let p2 = net.points[2 * at + 2];
    rational_point(
        p0,
        net.weights[2 * at],
        p1,
        net.weights[2 * at + 1],
        p2,
        net.weights[2 * at + 2],
        t,
    )
}

fn rational_point(p0: Point2, w0: f64, p1: Point2, w1: f64, p2: Point2, w2: f64, t: f64) -> Point2 {
    let s = 1.0 - t;
    let a = s * s * w0;
    let b = 2.0 * s * t * w1;
    let c = t * t * w2;
    let denominator = a + b + c;
    if denominator.abs() <= f64::MIN_POSITIVE {
        return p0;
    }
    Point2::new(
        (a * p0.x + b * p1.x + c * p2.x) / denominator,
        (a * p0.y + b * p1.y + c * p2.y) / denominator,
    )
}

fn eval_net_local(points: &[Point2], weights: &[f64], pieces: usize, u: f64) -> Point2 {
    let period = pieces as f64;
    let wrapped = u.rem_euclid(period);
    let mut piece = wrapped.floor() as usize;
    let mut t = wrapped - piece as f64;
    if piece >= pieces {
        piece = pieces - 1;
        t = 1.0;
    }
    rational_point(
        points[2 * piece],
        weights[2 * piece],
        points[2 * piece + 1],
        weights[2 * piece + 1],
        points[2 * piece + 2],
        weights[2 * piece + 2],
        t,
    )
}

fn nearest_on_net(net: &Net, target: Point2) -> (f64, f64) {
    const COARSE: usize = 16;
    let mut best_piece = 0usize;
    let mut best_t = 0.0f64;
    let mut best_distance = f64::INFINITY;
    for piece in 0..net.pieces {
        for step in 0..=COARSE {
            let t = step as f64 / COARSE as f64;
            let point = piece_point(net, piece, t);
            let distance = point.distance(target);
            if distance < best_distance {
                best_distance = distance;
                best_piece = piece;
                best_t = t;
            }
        }
    }
    let mut low = (best_t - 2.0 / COARSE as f64).max(0.0);
    let mut high = (best_t + 2.0 / COARSE as f64).min(1.0);
    for _ in 0..40 {
        let first = (2.0 * low + high) / 3.0;
        let second = (low + 2.0 * high) / 3.0;
        let d1 = piece_point(net, best_piece, first).distance(target);
        let d2 = piece_point(net, best_piece, second).distance(target);
        if d1 <= d2 {
            high = second;
        } else {
            low = first;
        }
    }
    let refined_t = 0.5 * (low + high);
    let refined_distance = piece_point(net, best_piece, refined_t).distance(target);
    if refined_distance <= best_distance {
        (
            (best_piece as f64 + refined_t) % net.pieces as f64,
            refined_distance,
        )
    } else {
        (
            (best_piece as f64 + best_t) % net.pieces as f64,
            best_distance,
        )
    }
}

/// Intersect plane `(origin, normal)` with `curve` via damped Newton-Raphson in `[0, 1]`.
fn intersect_plane_curve(
    origin: Point3,
    normal: Vector3,
    curve: &CurveDef,
    initial_guess: f64,
    tol: f64,
) -> Result<(f64, Point3), KernelError> {
    let eval = |t: f64| -> (f64, f64, Point3) {
        let t = t.clamp(0.0, 1.0);
        let point = curve.point_at(t);
        let value = (Vector3::from(point) - Vector3::from(origin)).dot(normal);
        let derivative = match curve {
            CurveDef::Nurbs(nurbs) => {
                let [low, high] = nurbs.domain();
                crate::nurbs_ops::evaluate_curve_d2(nurbs, low + (high - low) * t).d1 * (high - low)
            }
            _ => {
                let eps = 1e-6;
                let t0 = (t - eps).max(0.0);
                let t1 = (t + eps).min(1.0);
                (Vector3::from(curve.point_at(t1)) - Vector3::from(curve.point_at(t0)))
                    * (1.0 / (t1 - t0).max(1e-12))
            }
        };
        (value, derivative.dot(normal), point)
    };

    let mut t = initial_guess.clamp(0.0, 1.0);
    for _ in 0..32 {
        let (value, derivative, point) = eval(t);
        if value.abs() <= tol.max(1e-10) {
            return Ok((t, point));
        }
        if derivative.abs() <= 1e-12 {
            break;
        }
        let next = (t - value / derivative).clamp(0.0, 1.0);
        if (next - t).abs() <= 1e-13 {
            let (next_value, _, next_point) = eval(next);
            if next_value.abs() <= tol.max(1e-8) {
                return Ok((next, next_point));
            }
            break;
        }
        t = next;
    }

    let samples = 64usize;
    let mut best_bracket: Option<(f64, f64, f64)> = None;
    let mut previous_t = 0.0f64;
    let (mut previous_value, _, previous_point) = eval(previous_t);
    if previous_value.abs() <= tol.max(1e-10) {
        return Ok((previous_t, previous_point));
    }
    for index in 1..=samples {
        let candidate_t = index as f64 / samples as f64;
        let (value, _, point) = eval(candidate_t);
        if value.abs() <= tol.max(1e-10) {
            return Ok((candidate_t, point));
        }
        if previous_value * value <= 0.0 {
            let midpoint = 0.5 * (previous_t + candidate_t);
            let distance = (midpoint - initial_guess).abs();
            if best_bracket.is_none_or(|(_, _, best)| distance < best) {
                best_bracket = Some((previous_t, candidate_t, distance));
            }
        }
        previous_t = candidate_t;
        previous_value = value;
    }
    if let Some((mut low, mut high, _)) = best_bracket {
        let (mut value_low, _, _) = eval(low);
        for _ in 0..56 {
            let midpoint = 0.5 * (low + high);
            let (value_mid, _, point_mid) = eval(midpoint);
            if value_mid.abs() <= tol.max(1e-10) || (high - low) <= 1e-13 {
                return Ok((midpoint, point_mid));
            }
            if value_low * value_mid <= 0.0 {
                high = midpoint;
            } else {
                low = midpoint;
                value_low = value_mid;
            }
        }
    }
    Err(KernelError::Degenerate {
        what: "a guide curve does not meet an intermediate section plane",
    })
}

fn solve_similarity_2d(
    sources: &[Point2],
    targets: &[Point2],
) -> Result<(f64, f64, f64, f64), KernelError> {
    let mut ata = [[0.0f64; 4]; 4];
    let mut atb = [0.0f64; 4];
    for (source, target) in sources.iter().zip(targets) {
        let rows = [
            ([source.x, -source.y, 1.0, 0.0], target.x),
            ([source.y, source.x, 0.0, 1.0], target.y),
        ];
        for (row, rhs) in rows {
            for r in 0..4 {
                atb[r] += row[r] * rhs;
                for col in 0..4 {
                    ata[r][col] += row[r] * row[col];
                }
            }
        }
    }
    let solution = solve_4x4(ata, atb).ok_or(KernelError::Degenerate {
        what: "guide anchors are coincident or degenerate, so no in-plane similarity exists",
    })?;
    Ok((solution[0], solution[1], solution[2], solution[3]))
}

fn solve_4x4(mut a: [[f64; 4]; 4], mut b: [f64; 4]) -> Option<[f64; 4]> {
    for col in 0..4 {
        let mut pivot = col;
        for row in (col + 1)..4 {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col].abs() <= 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        let divisor = a[col][col];
        for row in (col + 1)..4 {
            let factor = a[row][col] / divisor;
            let (head, tail) = a.split_at_mut(row);
            for (dst, src) in tail[0][col..].iter_mut().zip(&head[col][col..]) {
                *dst -= factor * *src;
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = [0.0; 4];
    for col in (0..4).rev() {
        let mut sum = b[col];
        for k in (col + 1)..4 {
            sum -= a[col][k] * x[k];
        }
        x[col] = sum / a[col][col];
    }
    Some(x)
}
