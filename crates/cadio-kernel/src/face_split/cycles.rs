//! Planar half-edge cycle tracing and trimmed-region containment.

use super::*;

// ---------------------------------------------------------------------------------------------
// The planar arrangement
// ---------------------------------------------------------------------------------------------

fn start_node(arcs: &[Arc], half: usize) -> usize {
    if half.is_multiple_of(2) {
        arcs[half / 2].from
    } else {
        arcs[half / 2].to
    }
}

fn end_node(arcs: &[Arc], half: usize) -> usize {
    if half.is_multiple_of(2) {
        arcs[half / 2].to
    } else {
        arcs[half / 2].from
    }
}

/// The direction a half-edge leaves its node, and the side it turns to over a short step.
///
/// The direction is read a tiny step along the arc rather than across a quarter of it: the chord of
/// a quarter of a 330-degree arc is some forty degrees away from where the arc actually leaves, and
/// a cyclic order built from it inverts the wedges at a shallow corner. Two arcs that leave in the
/// same direction are ordered by which way they turn there, and the direction itself is rounded to
/// a nanoradian grid first so that near-identical tangents are decided by that turn rather than by
/// the last bits of their arctangent.
fn half_key(arc: &Arc, forward: bool) -> (i64, f64, f64) {
    let (from, to) = if forward { (0.0, 1.0) } else { (1.0, 0.0) };
    let span = to - from;
    // Rounding may take an angle just below a turn back to zero.
    let key = |angle: f64, turn: f64| {
        let full = std::f64::consts::TAU;
        let angle = angle.rem_euclid(full);
        let bucket = (angle / 1e-9).round() as i64 % (full / 1e-9).round() as i64;
        (bucket, turn, angle)
    };
    // At a tangency the chord angles also depend on the lengths of
    // the split arcs. Their signed curvatures are independent of span.
    if let PCurve::Circle2 {
        radius,
        start,
        span: sweep,
        ..
    } = arc.pcurve
    {
        let sign = (span * sweep).signum();
        let t = start + from * sweep + sign * std::f64::consts::FRAC_PI_2;
        return key(t, sign / radius);
    }
    let one = arc.pcurve.point_at(from);
    let two = arc.pcurve.point_at(from + span * 1e-6);
    let three = arc.pcurve.point_at(from + span * 1e-4);
    let angle = (two.y - one.y).atan2(two.x - one.x);
    key(angle, orient2d(one, two, three))
}

/// The minimal cycles of the half-edge arrangement, each keeping the material on its left.
pub(super) fn trace(arcs: &[Arc], node_count: usize) -> Vec<Vec<usize>> {
    let halves = arcs.len() * 2;
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); node_count];
    for half in 0..halves {
        outgoing[start_node(arcs, half)].push(half);
    }
    let keys: Vec<(i64, f64, f64)> = (0..halves)
        .map(|half| half_key(&arcs[half / 2], half.is_multiple_of(2)))
        .collect();
    for list in &mut outgoing {
        list.sort_by(|one, other| {
            keys[*one]
                .0
                .cmp(&keys[*other].0)
                .then(keys[*one].1.total_cmp(&keys[*other].1))
                .then(keys[*one].2.total_cmp(&keys[*other].2))
                .then(one.cmp(other))
        });
    }
    let mut position = vec![0usize; halves];
    for list in &outgoing {
        for (index, half) in list.iter().enumerate() {
            position[*half] = index;
        }
    }
    // At the node a half-edge arrives at, the next one is the first met turning clockwise from the
    // way it came: tracing that keeps the face on the left of every arrival, which is the side the
    // material is on.
    let mut next = vec![0usize; halves];
    for half in 0..halves {
        let list = &outgoing[end_node(arcs, half)];
        let back = position[half ^ 1];
        next[half] = list[(back + list.len() - 1) % list.len()];
    }
    let mut visited = vec![false; halves];
    let mut cycles = Vec::new();
    for half in 0..halves {
        if visited[half] {
            continue;
        }
        let mut cycle = Vec::new();
        let mut current = half;
        while !visited[current] {
            visited[current] = true;
            // A dangling cut returns along its own twin. It separates no
            // cells and cannot become a seam in the material boundary.
            if cycle.last() == Some(&(current ^ 1)) {
                cycle.pop();
            } else {
                cycle.push(current);
            }
            current = next[current];
        }
        // The walk may start halfway along such a branch.
        let mut head = 0;
        while head < cycle.len() && cycle[head] == (cycle[cycle.len() - 1] ^ 1) {
            head += 1;
            cycle.pop();
        }
        if head < cycle.len() {
            cycle.drain(..head);
            cycles.push(cycle);
        }
    }
    cycles
}

/// The cycle's outline in a chart that stays continuous as it wraps.
pub(super) fn cycle_polygon(cycle: &[usize], arcs: &[Arc], chart: &Chart) -> Vec<Point2> {
    let mut points: Vec<Point2> = Vec::new();
    let mut previous: Option<Point2> = None;
    for &half in cycle {
        let arc = &arcs[half / 2];
        walk_polyline(
            &arc.pcurve,
            half.is_multiple_of(2),
            chart,
            &mut points,
            &mut previous,
        );
    }
    points
}

/// Append one curve's samples to a ring, walked in the given direction, and keep the chart
/// continuous across periods.
///
/// The samples are the adaptive polyline the imprint is found on, not a fixed handful per arc: a
/// sixteen-gon standing in for a circle is a fifth of a millimetre inside it, which is far more
/// than the distance a witness point is moved, and it would put a probe outside its own face.
pub(super) fn walk_polyline(
    pcurve: &PCurve,
    forward: bool,
    chart: &Chart,
    points: &mut Vec<Point2>,
    previous: &mut Option<Point2>,
) {
    let sampled = samples(pcurve, chart);
    let steps = sampled.len() - 1;
    for step in 0..steps {
        let at = if forward { step } else { steps - step };
        let mut point = sampled[at].1;
        if let Some(last) = previous {
            point.x = chart.continued(chart.period.0, point.x, last.x);
            point.y = chart.continued(chart.period.1, point.y, last.y);
        }
        points.push(point);
        *previous = Some(point);
    }
    let end_at = if forward { steps } else { 0 };
    let mut end_point = sampled[end_at].1;
    if let Some(last) = previous {
        end_point.x = chart.continued(chart.period.0, end_point.x, last.x);
        end_point.y = chart.continued(chart.period.1, end_point.y, last.y);
    }
    *previous = Some(end_point);
}

pub(super) fn signed_area(polygon: &[Point2]) -> f64 {
    if polygon.len() < 3 {
        return 0.0;
    }
    let mut total = 0.0;
    let mut previous = polygon[polygon.len() - 1];
    for point in polygon {
        total += previous.x * point.y - point.x * previous.y;
        previous = *point;
    }
    total * 0.5
}

/// A point just inside the cycle: on one of its arcs, moved along the true perpendicular until the
/// cycle's own winding confirms which side the probe landed on.
///
/// The step is the cycle's own size, not the face's: a thousandth of a long plate is wider than a
/// small punched hole, and a probe that starts outside its own cycle can never witness it. The step
/// is halved until the crossing number agrees with the sign of the cycle's own area, and another
/// arc is tried when no step on this one agrees.
/// Invert a 3D boundary curve onto a surface (such as NURBS) when no analytic `PCurve` exists.
pub(super) fn invert_curve_pcurve(
    surface: &SurfaceDef,
    curve: &CurveDef,
    domain: Option<Domain>,
    chart: &Chart,
    tolerance: Tolerance,
) -> Option<PCurve> {
    const STEPS: usize = 32;
    let invert_tol = (tolerance.linear() * 0.1).max(1e-12);
    let admit_tol = (tolerance.linear() * 100.0).max(1e-6);
    let mut control = Vec::with_capacity(STEPS + 1);
    let mut previous: Option<(f64, f64)> = None;
    for step in 0..=STEPS {
        let point = curve.point_at(step as f64 / STEPS as f64);
        let (mut u, mut v) = pcurve::parameters(surface, point)
            .or_else(|| surface.invert(point, domain, invert_tol))?;
        if surface.eval(u, v).point.distance(point) > admit_tol {
            return None;
        }
        if let Some((last_u, last_v)) = previous {
            u = chart.continued(chart.period.0, u, last_u);
            v = chart.continued(chart.period.1, v, last_v);
        }
        previous = Some((u, v));
        control.push(Point2::new(u, v));
    }
    let mut knots = vec![0.0, 0.0];
    for step in 1..STEPS {
        knots.push(step as f64 / STEPS as f64);
    }
    knots.push(1.0);
    knots.push(1.0);
    NurbsCurve2::new(1, control, vec![1.0; STEPS + 1], knots)
        .ok()
        .map(PCurve::Nurbs2)
}

fn segments_cross(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let o1 = orient2d(a, b, c);
    let o2 = orient2d(a, b, d);
    let o3 = orient2d(c, d, a);
    let o4 = orient2d(c, d, b);
    (o1 > 0.0) != (o2 > 0.0) && (o3 > 0.0) != (o4 > 0.0)
}

/// A cycle's outline in the chart, with the box it reaches: a probe is only crossed against the
/// outlines whose box it meets.
pub(super) struct Outline {
    points: Vec<Point2>,
    bounds: Bounds2,
}

impl Outline {
    pub(super) fn of(points: Vec<Point2>) -> Self {
        Self {
            bounds: Bounds2::of(&points),
            points,
        }
    }
}

/// A chart rectangle.
#[derive(Clone, Copy)]
struct Bounds2 {
    low: Point2,
    high: Point2,
}

impl Bounds2 {
    fn of(points: &[Point2]) -> Self {
        let mut low = Point2::new(f64::INFINITY, f64::INFINITY);
        let mut high = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for point in points {
            low.x = low.x.min(point.x);
            low.y = low.y.min(point.y);
            high.x = high.x.max(point.x);
            high.y = high.y.max(point.y);
        }
        Self { low, high }
    }

    fn width(self) -> f64 {
        self.high.x - self.low.x
    }

    fn height(self) -> f64 {
        self.high.y - self.low.y
    }

    fn overlaps(self, other: Self) -> bool {
        self.low.x <= other.high.x
            && other.low.x <= self.high.x
            && self.low.y <= other.high.y
            && other.low.y <= self.high.y
    }
}

/// Pick a point in this cell before asking whether it belongs to the
/// original face. Requiring material here pushes a sample inside an
/// existing opening back onto its boundary as the search step shrinks.
pub(super) fn cycle_representative(
    cycle_index: usize,
    cycle: &[usize],
    outlines: &[Outline],
    area: f64,
    arcs: &[Arc],
) -> Point2 {
    let polygon = &outlines[cycle_index].points;
    let extent = outlines[cycle_index]
        .bounds
        .width()
        .max(outlines[cycle_index].bounds.height())
        .max(f64::MIN_POSITIVE);
    // A material cycle holds its interior on the left; a hole's cycle holds the face's material on
    // the left, which is outside the hole's own outline.
    let inside = area > 0.0;
    let mut candidate = polygon[0];
    for &half in cycle {
        let arc = &arcs[half / 2];
        let (from, to) = if half.is_multiple_of(2) {
            (0.0, 1.0)
        } else {
            (1.0, 0.0)
        };
        for along in [0.5, 0.25, 0.75] {
            let t = from + (to - from) * along;
            let point = arc.pcurve.point_at(t);
            let near = arc.pcurve.point_at(t + (to - from) * 0.01);
            let (dx, dy) = (near.x - point.x, near.y - point.y);
            let length = dx.hypot(dy);
            if !(length.is_finite() && length > 0.0) {
                continue;
            }
            let mut reach = extent * 1e-3;
            for _ in 0..40 {
                let probe =
                    Point2::new(point.x - dy / length * reach, point.y + dx / length * reach);
                candidate = probe;
                let reach_box = Bounds2::of(&[point, probe]);
                let crosses_other = outlines.iter().enumerate().any(|(idx, other)| {
                    let points = &other.points;
                    idx != cycle_index
                        && points.len() >= 2
                        && other.bounds.overlaps(reach_box)
                        && (0..points.len()).any(|k| {
                            segments_cross(point, probe, points[k], points[(k + 1) % points.len()])
                        })
                });
                if !crosses_other && crosses(polygon, probe) == inside {
                    return probe;
                }
                reach *= 0.5;
            }
        }
    }
    candidate
}

/// The face's material in the chart: its outer boundary and its holes, each a closed ring.
pub(super) fn region_polygons(
    boundary: &[Source],
    loops: &[Vec<usize>],
    chart: &Chart,
) -> Vec<Vec<Point2>> {
    let mut region = Vec::new();
    for members in loops {
        let mut points = Vec::new();
        let mut previous: Option<Point2> = None;
        for member in members {
            let source = &boundary[*member];
            walk_polyline(
                &source.pcurve,
                source.forward,
                chart,
                &mut points,
                &mut previous,
            );
        }
        if points.len() >= 3 {
            region.push(points);
        }
    }
    region
}

pub(super) fn region_area(region: &[Vec<Point2>]) -> f64 {
    region.iter().map(|polygon| signed_area(polygon)).sum()
}

pub(super) fn point_in_region(point: Point2, region: &[Vec<Point2>], chart: &Chart) -> bool {
    for (du, dv) in chart.turns() {
        let probe = Point2::new(point.x + du, point.y + dv);
        let mut inside = false;
        for polygon in region {
            inside ^= crosses(polygon, probe);
        }
        if inside {
            return true;
        }
    }
    false
}

pub(super) fn inside_polygon(point: Point2, polygon: &[Point2], chart: &Chart) -> bool {
    chart
        .turns()
        .into_iter()
        .any(|(du, dv)| crosses(polygon, Point2::new(point.x + du, point.y + dv)))
}

/// The crossing number of a ray from `point`: odd inside, even outside.
fn crosses(polygon: &[Point2], point: Point2) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let mut previous = polygon[polygon.len() - 1];
    let mut inside = false;
    for current in polygon {
        if (current.y > point.y) != (previous.y > point.y) {
            let where_ = (previous.x - current.x) * (point.y - current.y)
                / (previous.y - current.y)
                + current.x;
            if point.x < where_ {
                inside = !inside;
            }
        }
        previous = *current;
    }
    inside
}
