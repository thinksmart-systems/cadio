//! A profile swept along a polyline, mitred where the path turns.
//!
//! A sweep carries a profile along a path. Here the path is a polyline in one plane and the profile
//! keeps its orientation as it travels, so each segment is a prism and a joint is where two prisms
//! meet. A joint is **mitred**: both segments are cut on the plane through the joint that separates
//! them, so they share that plane face to face and their union has a sharp corner rather than a step
//! or a gap. That plane exists for any turn short of a doubling back, which is refused by name
//! because there the face has no width.

use cadio_model::{Body, CurveDef, Plane, Point2, Point3, Profile, Tolerance, Vector3};

use crate::capability::Capability;
use crate::error::KernelError;
use crate::loft::{Station, SweepOptions, skin_stations, sweep_along_curve, sweep_frames};
use crate::nurbs_ops::evaluate_curve_d2;
use crate::solid_boolean::combine_bodies;

/// How far past its ends a segment is built before it is cut back, in the body's own size.
const SLACK: f64 = 4.0;

/// The sharpest turn a mitre still separates: `d · d'` above this is a doubling back.
const SHARPEST: f64 = -0.866_025_403_784_438_6;

/// `profile` swept from `path[0]` through the corners to the last point, `up` being the direction
/// the profile's second axis keeps.
pub fn sweep_along(
    profile: &Profile,
    path: &[Point3],
    up: Vector3,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let refuse = |reason: String| KernelError::unsupported(Capability::Sweep, reason);
    if path.len() < 2 {
        return Err(refuse(
            "a sweep needs a path of at least two points to carry the profile along".to_owned(),
        ));
    }
    let up = up
        .normalized()
        .ok_or_else(|| refuse("the profile's up direction has no length".to_owned()))?;
    let directions: Vec<Vector3> = path
        .windows(2)
        .filter_map(|pair| (Vector3::from(pair[1]) - Vector3::from(pair[0])).normalized())
        .collect();
    if directions.len() != path.len() - 1 {
        return Err(refuse(
            "the path has two points in the same place, so it has no direction there".to_owned(),
        ));
    }
    // The path lies in one plane across the profile's up direction: a path that bends out of that
    // plane would need the frame to turn with it, which is a different sweep.
    let height = Vector3::from(path[0]).dot(up);
    for point in path {
        if (Vector3::from(*point).dot(up) - height).abs() > tolerance.linear() {
            return Err(refuse(
                "the path leaves its plane: a sweep along a path that bends out of one plane needs \
                 the profile's frame to turn with it, which this closure does not carry"
                    .to_owned(),
            ));
        }
    }
    // A joint that doubles back has no separating plane, and one whose mitre would be a face of no
    // width is refused rather than cut.
    for pair in directions.windows(2) {
        if pair[0].dot(pair[1]) <= SHARPEST {
            return Err(refuse(format!(
                "the joint is sharper than a mitre carries: the path turns {:.1}° there, and the \
                 two segments would share a face of no width",
                pair[0].dot(pair[1]).clamp(-1.0, 1.0).acos().to_degrees()
            )));
        }
    }
    let size = span_between(path, up);
    let mut body: Option<Body> = None;
    for (index, direction) in directions.iter().enumerate() {
        let (start, end) = (path[index], path[index + 1]);
        let reach = (end.distance(start)).max(tolerance.linear()) * SLACK.max(1.0);
        let (low, high) = (
            Vector3::from(start) - *direction * reach,
            Vector3::from(end) + *direction * reach,
        );
        let middle = (low + high) * 0.5;
        let half = (high - low).length() * 0.5;
        let plane = Plane::new(
            Point3::new(middle.x, middle.y, middle.z),
            *direction,
            up.cross(*direction),
        );
        let mut trimmed = crate::extrude::extrude_on(
            profile,
            plane,
            crate::Limit::offset(half),
            crate::Limit::offset(half),
            tolerance,
        )?;
        // Cut the slack off, and mitre both joints on the plane that separates the segments.
        trimmed = cut(
            &trimmed,
            Vector3::from(start),
            *direction * -1.0,
            up,
            size,
            tolerance,
        )?;
        trimmed = cut(
            &trimmed,
            Vector3::from(end),
            *direction,
            up,
            size,
            tolerance,
        )?;
        if index > 0 {
            let face = directions[index - 1] + *direction;
            trimmed = cut(
                &trimmed,
                Vector3::from(start),
                face * -1.0,
                up,
                size,
                tolerance,
            )?;
        }
        if index + 1 < directions.len() {
            let face = *direction + directions[index + 1];
            trimmed = cut(&trimmed, Vector3::from(end), face, up, size, tolerance)?;
        }
        body = Some(match body {
            None => trimmed,
            Some(already) => combine_bodies(
                &already,
                &trimmed,
                crate::BooleanOperation::Union,
                tolerance,
            )?,
        });
    }
    let result = body.ok_or_else(|| refuse("the path carried no segment".to_owned()))?;
    debug_assert!(
        crate::validate::validate(&result).is_ok(),
        "sweep_along postcondition failed: {:?}",
        crate::validate::validate(&result),
    );
    Ok(result)
}

/// Cut `body` with the plane through `at`, removing the side `far` points to.
fn cut(
    body: &Body,
    at: Vector3,
    far: Vector3,
    up: Vector3,
    size: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let Some(far) = far.normalized() else {
        return Err(KernelError::unsupported(
            Capability::Sweep,
            "a cut face has no direction: the joint doubles back".to_owned(),
        ));
    };
    let reach = size.max(1.0) * 2.0;
    // The cutter stands on the far side of the plane, so what is removed is everything beyond it.
    let centre = at + far * reach;
    let plane = Plane::new(
        Point3::new(centre.x, centre.y, centre.z),
        far,
        up.cross(far),
    );
    let cutter = crate::extrude::extrude_on(
        &Profile::rectangle(reach * 2.0, reach * 2.0),
        plane,
        crate::Limit::offset(reach),
        crate::Limit::offset(reach),
        tolerance,
    )?;
    combine_bodies(body, &cutter, crate::BooleanOperation::Removal, tolerance)
}

/// A size for the cutters and the slack: the path's own extent, so a box is always big enough.
fn span_between(path: &[Point3], up: Vector3) -> f64 {
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for point in path {
        let along = Vector3::from(*point).dot(up);
        low = low.min(along);
        high = high.max(along);
    }
    let first = path[0];
    let last = path[path.len() - 1];
    (high - low).max(first.distance(last)).max(1.0)
}

/// Sweep `profile` along `spine`, orienting and scaling each station to follow `guides`.
///
/// With zero guides, falls back to a standard rotation-minimizing sweep. With one guide, the
/// profile twists so its initial anchor direction tracks the guide intersection at each normal
/// plane `Π(v_k)`. With two or more guides, a per-station 2D similarity transform (rotation,
/// uniform scale, and in-plane translation) maps the profile's initial anchor points onto the
/// guide intersections, then skins the stations into `SurfaceDef::Nurbs` faces.
pub fn sweep_with_guides(
    profile: &Profile,
    spine: &CurveDef,
    guides: &[CurveDef],
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if guides.is_empty() {
        return sweep_along_curve(profile, spine, SweepOptions::default(), tolerance);
    }

    let closed = spine.is_closed();
    let count = if closed { 25 } else { 13 };
    let frames = sweep_frames(spine, count)?;

    let mut anchors: Vec<Point2> = Vec::with_capacity(guides.len());
    let mut prev_params = vec![0.0_f64; guides.len()];
    for (g_idx, guide) in guides.iter().enumerate() {
        let (t0, hit) = intersect_plane_curve(
            frames[0].point,
            frames[0].tangent,
            guide,
            0.0,
            tolerance.linear(),
        )?;
        prev_params[g_idx] = t0;
        let offset = Vector3::from(hit) - Vector3::from(frames[0].point);
        anchors.push(Point2::new(
            offset.dot(frames[0].normal),
            offset.dot(frames[0].binormal),
        ));
    }

    if guides.len() == 1 && anchors[0].x.hypot(anchors[0].y) <= tolerance.linear() {
        return Err(KernelError::Degenerate {
            what: "single guide curve passes through the spine origin at start station",
        });
    }

    let mut stations = Vec::with_capacity(count);
    for frame in &frames {
        let mut targets = Vec::with_capacity(guides.len());
        for (g_idx, guide) in guides.iter().enumerate() {
            let guess = prev_params[g_idx];
            let (t_hit, hit) = intersect_plane_curve(
                frame.point,
                frame.tangent,
                guide,
                guess,
                tolerance.linear(),
            )?;
            prev_params[g_idx] = t_hit;
            let offset = Vector3::from(hit) - Vector3::from(frame.point);
            targets.push(Point2::new(
                offset.dot(frame.normal),
                offset.dot(frame.binormal),
            ));
        }

        let station = if guides.len() == 1 {
            let a0 = anchors[0];
            let b0 = targets[0];
            let len_b = b0.x.hypot(b0.y);
            if len_b <= tolerance.linear() {
                return Err(KernelError::Degenerate {
                    what: "guide curve intersects the spine at an intermediate station",
                });
            }
            let theta = b0.y.atan2(b0.x) - a0.y.atan2(a0.x);
            let (sin_t, cos_t) = theta.sin_cos();
            Station {
                centre: frame.point,
                x: frame.normal * cos_t + frame.binormal * sin_t,
                y: frame.normal * -sin_t + frame.binormal * cos_t,
                scale: 1.0,
            }
        } else {
            let (c, s, tx, ty) = solve_similarity_2d(&anchors, &targets)?;
            let scale = c.hypot(s);
            if !scale.is_finite() || scale <= tolerance.linear() {
                return Err(KernelError::Degenerate {
                    what: "guide curves collapse the profile scale to zero",
                });
            }
            let (cos_t, sin_t) = (c / scale, s / scale);
            Station {
                centre: frame.point + frame.normal * tx + frame.binormal * ty,
                x: frame.normal * cos_t + frame.binormal * sin_t,
                y: frame.normal * -sin_t + frame.binormal * cos_t,
                scale,
            }
        };
        stations.push(station);
    }

    skin_stations(profile, &stations, closed, tolerance)
}

/// Intersect plane `(origin, normal)` with `curve` via damped Newton-Raphson in `[0, 1]`.
fn intersect_plane_curve(
    origin: Point3,
    normal: Vector3,
    curve: &CurveDef,
    initial_guess: f64,
    tol: f64,
) -> Result<(f64, Point3), KernelError> {
    let eval_f_df = |t: f64| -> (f64, f64, Point3) {
        let t = t.clamp(0.0, 1.0);
        let p = curve.point_at(t);
        let f = (Vector3::from(p) - Vector3::from(origin)).dot(normal);
        let d1 = match curve {
            CurveDef::Nurbs(nurbs) => {
                let [low, high] = nurbs.domain();
                evaluate_curve_d2(nurbs, low + (high - low) * t).d1 * (high - low)
            }
            _ => {
                let eps = 1e-6;
                let t0 = (t - eps).max(0.0);
                let t1 = (t + eps).min(1.0);
                (Vector3::from(curve.point_at(t1)) - Vector3::from(curve.point_at(t0)))
                    * (1.0 / (t1 - t0).max(1e-12))
            }
        };
        (f, d1.dot(normal), p)
    };

    let mut t = initial_guess.clamp(0.0, 1.0);
    for _ in 0..32 {
        let (f, df, p) = eval_f_df(t);
        if f.abs() <= tol.max(1e-10) {
            return Ok((t, p));
        }
        if df.abs() <= 1e-12 {
            break;
        }
        let next = (t - f / df).clamp(0.0, 1.0);
        if (next - t).abs() <= 1e-13 {
            let (f_next, _, p_next) = eval_f_df(next);
            if f_next.abs() <= tol.max(1e-8) {
                return Ok((next, p_next));
            }
            break;
        }
        t = next;
    }

    // Fallback: scan [0, 1] for sign-change brackets, pick the one closest to initial_guess,
    // and refine via bisection + Newton to tolerance.
    let samples = 64;
    let mut best_bracket: Option<(f64, f64, f64)> = None;
    let mut prev_t = 0.0;
    let (mut prev_f, _, prev_p) = eval_f_df(prev_t);
    if prev_f.abs() <= tol.max(1e-10) {
        return Ok((prev_t, prev_p));
    }
    for i in 1..=samples {
        let cand_t = i as f64 / samples as f64;
        let (f, _, p) = eval_f_df(cand_t);
        if f.abs() <= tol.max(1e-10) {
            return Ok((cand_t, p));
        }
        if prev_f * f <= 0.0 {
            let mid = 0.5 * (prev_t + cand_t);
            let dist = (mid - initial_guess).abs();
            if best_bracket.is_none_or(|(_, _, best_d)| dist < best_d) {
                best_bracket = Some((prev_t, cand_t, dist));
            }
        }
        prev_t = cand_t;
        prev_f = f;
    }
    if let Some((mut lo, mut hi, _)) = best_bracket {
        let (mut f_lo, _, _) = eval_f_df(lo);
        for _ in 0..56 {
            let mid = 0.5 * (lo + hi);
            let (f_mid, _, p_mid) = eval_f_df(mid);
            if f_mid.abs() <= tol.max(1e-10) || (hi - lo) <= 1e-13 {
                return Ok((mid, p_mid));
            }
            if f_lo * f_mid <= 0.0 {
                hi = mid;
            } else {
                lo = mid;
                f_lo = f_mid;
            }
        }
    }
    Err(KernelError::Degenerate {
        what: "guide curve does not intersect the spine normal plane",
    })
}

/// Solve `b_m ≈ [c, -s; s, c] * a_m + [tx, ty]` in least squares for `(c, s, tx, ty)`.
fn solve_similarity_2d(
    anchors: &[Point2],
    targets: &[Point2],
) -> Result<(f64, f64, f64, f64), KernelError> {
    let mut ata = [[0.0_f64; 4]; 4];
    let mut atb = [0.0_f64; 4];
    for (a, b) in anchors.iter().zip(targets) {
        let rows = [([a.x, -a.y, 1.0, 0.0], b.x), ([a.y, a.x, 0.0, 1.0], b.y)];
        for (row, rhs) in rows {
            for r in 0..4 {
                atb[r] += row[r] * rhs;
                for col in 0..4 {
                    ata[r][col] += row[r] * row[col];
                }
            }
        }
    }
    let sol = solve_4x4(ata, atb).ok_or(KernelError::Degenerate {
        what: "guide anchors are collinear or coincident, cannot solve similarity transform",
    })?;
    Ok((sol[0], sol[1], sol[2], sol[3]))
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
        let div = a[col][col];
        for row in (col + 1)..4 {
            let factor = a[row][col] / div;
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
