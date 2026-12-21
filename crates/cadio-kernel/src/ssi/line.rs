//! Clip a line against a pair of bounded surfaces.
use super::*;

impl SsiBranch {
    pub(crate) fn curve(&self) -> CurveDef {
        // Preserve the SSI parameter shared by both charts. Unequal weights
        // would trace a straight segment at a non-linear rate.
        let c = &self.curve_3d;
        match (c.degree, c.control.as_slice(), c.weights.as_slice()) {
            (1, [a, b], [u, v]) if u == v => CurveDef::line(*a, *b),
            _ => CurveDef::Nurbs(c.clone()),
        }
    }
}

/// Two transverse planes share a line. Clip its parameter against all four
/// chart coordinates so even a short section in a large face is retained.
pub(super) fn plane_section(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    tolerance: Tolerance,
) -> Result<SsiOutcome, SsiError> {
    let left = a.eval(0., 0.);
    let right = b.eval(0., 0.);
    let cross = left.normal.cross(right.normal);
    let direction = cross
        .normalized()
        .ok_or_else(|| refused("a plane section has no direction"))?;
    // Work relative to the first plane to avoid differencing large world offsets.
    let distance = (right.point - left.point).dot(right.normal);
    let origin = left.point + direction.cross(left.normal) * (distance / cross.length());
    let Some((low, high)) = line_interval(a, domain_a, b, domain_b, origin, direction, tolerance)
    else {
        return Ok(SsiOutcome::Disjoint);
    };
    if high - low <= tolerance.linear() {
        return Ok(SsiOutcome::Disjoint);
    }
    let start = origin + direction * low;
    let end = origin + direction * high;
    let curve_3d = NurbsCurve::new(1, vec![start, end], vec![1., 1.], vec![0., 0., 1., 1.])
        .map_err(|_| SsiError::Fitting("invalid plane intersection segment"))?;
    let line = CurveDef::line(start, end);
    let chart = |surface| {
        crate::pcurve::curve_on(surface, &line)
            .ok_or(SsiError::Fitting("a plane section has no parameter line"))
    };
    let pcurve_a = chart(a)?;
    let pcurve_b = chart(b)?;
    let max_error = branch_error(&curve_3d, &pcurve_a, &pcurve_b, a, b);
    if max_error > tolerance.linear() {
        return Err(SsiError::Fitting("plane section exceeds linear tolerance"));
    }
    Ok(SsiOutcome::Transverse {
        branches: vec![SsiBranch {
            curve_3d,
            pcurve_a,
            pcurve_b,
            closed: false,
            max_error,
        }],
    })
}

/// The stretch of a line inside a box, as a parameter interval, or `None` when it misses the box.
fn clip_to_box(origin: Point3, direction: Vector3, bounds: Aabb3) -> Option<(f64, f64)> {
    let mut low = f64::NEG_INFINITY;
    let mut high = f64::INFINITY;
    for axis in 0..3 {
        let start = component(Vector3::from(origin), axis);
        let along = component(direction, axis);
        let lower = component(Vector3::from(bounds.min), axis);
        let upper = component(Vector3::from(bounds.max), axis);
        if along.abs() <= f64::EPSILON {
            if start < lower || start > upper {
                return None;
            }
            continue;
        }
        let first = (lower - start) / along;
        let second = (upper - start) / along;
        low = low.max(first.min(second));
        high = high.min(first.max(second));
    }
    (low <= high && low.is_finite() && high.is_finite()).then_some((low, high))
}

/// The stretch of a line that lies inside both patches' boxes, as a parameter interval.
///
/// Each patch is clipped on its own and the two intervals are intersected. Clipping the one box that
/// holds both patches instead would name a stretch of line that neither patch carries: two faces a
/// long way apart along the line still share that one box, and the stretch between them is on
/// neither of them.
///
/// A box sampled from a curved patch misses its own extremes — the widest `x` of a quarter of a tube
/// is a vertex the grid steps over — so each is grown by the caller's margin and a fraction of its
/// own size before it is allowed to reject a line. The box only prunes; `on_patch` is the answer.
fn shared_clip(
    origin: Point3,
    direction: Vector3,
    bounds_a: Aabb3,
    bounds_b: Aabb3,
    margin: f64,
) -> Option<(f64, f64)> {
    let grown = |bounds: Aabb3| bounds.expanded(margin + 0.05 * bounds.diagonal());
    let (low_a, high_a) = clip_to_box(origin, direction, grown(bounds_a))?;
    let (low_b, high_b) = clip_to_box(origin, direction, grown(bounds_b))?;
    let low = low_a.max(low_b);
    let high = high_a.min(high_b);
    (low <= high).then_some((low, high))
}

/// Clip the same spatial line for intersection and imprint. Plane coordinates
/// and the axial coordinate of a generator are affine in its distance. A
/// short overlap can fall between every sample of an expanded box.
pub(crate) fn line_interval(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    origin: Point3,
    direction: Vector3,
    tolerance: Tolerance,
) -> Option<(f64, f64)> {
    let mut low = f64::NEG_INFINITY;
    let mut high = f64::INFINITY;
    for (surface, domain) in [(a, domain_a), (b, domain_b)] {
        let first = match surface {
            SurfaceDef::Plane { .. } => 0,
            SurfaceDef::Cylinder { .. } => 1,
            _ => {
                return shared_clip(
                    origin,
                    direction,
                    patch_bounds(a, domain_a)?,
                    patch_bounds(b, domain_b)?,
                    tolerance.linear(),
                );
            }
        };
        let frame = surface.eval(0., 0.);
        let coordinates = [
            (frame.du, domain.u0, domain.u1),
            (frame.dv, domain.v0, domain.v1),
        ];
        for &(axis, min, max) in &coordinates[first..] {
            let start = (origin - frame.point).dot(axis);
            let rate = direction.dot(axis);
            if rate.abs() <= f64::EPSILON {
                if start < min - tolerance.linear() || start > max + tolerance.linear() {
                    return None;
                }
                continue;
            }
            let u = (min - start) / rate;
            let v = (max - start) / rate;
            low = low.max(u.min(v));
            high = high.min(u.max(v));
        }
    }
    (low <= high && low.is_finite() && high.is_finite()).then_some((low, high))
}

/// Analytic tangency lines have constant angle on each cylinder. The
/// shared interval fixes the other coordinates, so one witness suffices.
pub(super) fn line_reaches_both(
    a: &SurfaceDef,
    domain_a: Domain,
    b: &SurfaceDef,
    domain_b: Domain,
    origin: Point3,
    direction: Vector3,
    tolerance: Tolerance,
) -> bool {
    let Some((low, high)) = line_interval(a, domain_a, b, domain_b, origin, direction, tolerance)
    else {
        return false;
    };
    let point = origin + direction * (0.5 * (low + high));
    on_patch(a, domain_a, point, tolerance.linear())
        && on_patch(b, domain_b, point, tolerance.linear())
}

#[test]
fn separate_boxes_have_no_common_line_segment() {
    // A line is clipped to each box on its own, so two boxes far apart along it share nothing.
    let origin = Point3::new(1.0, 0.0, 0.0);
    let along = Vector3::new(0.0, 0.0, 1.0);
    let near = Aabb3::new(Point3::new(0.0, -1.0, -2.0), Point3::new(2.0, 1.0, 2.0));
    let far = Aabb3::new(Point3::new(0.0, -1.0, 10.0), Point3::new(2.0, 1.0, 14.0));
    // Each box is grown by a fraction of its own size, so the stretch brackets the box's own
    // extent and never reaches a box that starts a whole box away.
    let Some((low, high)) = shared_clip(origin, along, near, near, 0.0) else {
        panic!("a line through both boxes is inside both");
    };
    assert!((-3.0..=-2.0).contains(&low), "low {low}");
    assert!((2.0..=3.0).contains(&high), "high {high}");
    assert_eq!(shared_clip(origin, along, near, far, 0.0), None);
    assert_eq!(shared_clip(origin, along, near, far, 1.0), None);
}
