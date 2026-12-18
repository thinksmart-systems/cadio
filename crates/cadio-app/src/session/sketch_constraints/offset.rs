//! Pure 2D sketch builders (`center_rect_points`, `slot_profile`) and closed-loop parallel offset.

use super::*;

/// Generate a CCW 4-corner rectangle centered at `center` with half-extents `(half_w, half_h)`.
pub fn center_rect_points(center: Point2, half_w: f64, half_h: f64) -> Result<Vec<Point2>, String> {
    if !point_is_finite(center)
        || !half_w.is_finite()
        || !half_h.is_finite()
        || half_w < MIN_EXTENT
        || half_h < MIN_EXTENT
    {
        return Err(
            "center rectangle needs finite coordinates and half-extents of at least 0.05"
                .to_owned(),
        );
    }
    Ok(vec![
        Point2::new(clean_zero(center.x - half_w), clean_zero(center.y - half_h)),
        Point2::new(clean_zero(center.x + half_w), clean_zero(center.y - half_h)),
        Point2::new(clean_zero(center.x + half_w), clean_zero(center.y + half_h)),
        Point2::new(clean_zero(center.x - half_w), clean_zero(center.y + half_h)),
    ])
}

/// Generate a stadium slot loop (4 CCW points + 2 semicircle arcs matching
/// `cadio_model::Profile::slot` topology) and validate it with `Profile::check()`.
pub fn slot_profile(a: Point2, b: Point2, radius: f64) -> Result<ProfileLoop, String> {
    if !point_is_finite(a) || !point_is_finite(b) {
        return Err("slot centerline endpoints must be finite".to_owned());
    }
    if !radius.is_finite() || radius < MIN_EXTENT {
        return Err("slot radius must be finite and at least 0.05".to_owned());
    }
    let delta = sub(b, a);
    let length = norm(delta);
    if !length.is_finite() || length < MIN_EXTENT {
        return Err("slot centerline length must be at least 0.05".to_owned());
    }
    let u = scale(delta, 1.0 / length);
    let n = left_normal(u);
    let offset_n = scale(n, radius);
    let offset_u = scale(u, radius);
    let clean_pt = |p: Point2| Point2::new(clean_zero(p.x), clean_zero(p.y));
    let points = vec![
        clean_pt(sub(a, offset_n)),
        clean_pt(sub(b, offset_n)),
        clean_pt(add(b, offset_n)),
        clean_pt(add(a, offset_n)),
    ];
    let arcs = vec![
        (1, clean_pt(add(b, offset_u))),
        (3, clean_pt(sub(a, offset_u))),
    ];
    let segments = segments_from_loop(&points, &arcs)?;
    Profile::from_segments(segments)
        .check()
        .map_err(|e| e.words().to_owned())?;
    Ok((points, arcs))
}

#[derive(Clone, Copy)]
struct OffsetLine {
    origin: Point2,
    dir: Point2,
    outward_normal: Point2,
}

#[derive(Clone, Copy)]
struct OffsetArc {
    centre: Point2,
    orig_radius: f64,
    next_radius: f64,
    turn: Turn,
    orig_from: Point2,
    orig_to: Point2,
}

#[derive(Clone, Copy)]
enum OffsetPrimitive {
    Line(OffsetLine),
    Arc(OffsetArc),
}

impl OffsetPrimitive {
    fn outward_normal_at(&self, vertex: Point2) -> Option<Point2> {
        match *self {
            Self::Line(line) => Some(line.outward_normal),
            Self::Arc(arc) => {
                let radial = normalized(sub(vertex, arc.centre))?;
                Some(match arc.turn {
                    Turn::Ccw => radial,
                    Turn::Cw => scale(radial, -1.0),
                })
            }
        }
    }
}

fn normalize_ccw_loop(points: &[Point2], arcs: &[(usize, Point2)]) -> Result<ProfileLoop, String> {
    if points.len() < 3 && arcs.len() < 2 {
        return Err("parallel offset requires a closed loop".to_owned());
    }
    let segments = segments_from_loop(points, arcs)?;
    let profile = Profile::from_segments(segments);
    let area = profile.signed_area();
    if !area.is_finite() || area.abs() <= 1e-12 {
        return Err("the profile bounds no area".to_owned());
    }
    if area > 0.0 {
        profile.check().map_err(|e| e.words().to_owned())?;
        return Ok((points.to_vec(), arcs.to_vec()));
    }
    let n = points.len();
    let mut rev_points = points.to_vec();
    rev_points.reverse();
    let rev_arcs: Vec<(usize, Point2)> = arcs
        .iter()
        .map(|&(after, through)| ((2 * n - 2 - after) % n, through))
        .collect();
    let rev_segments = segments_from_loop(&rev_points, &rev_arcs)?;
    Profile::from_segments(rev_segments)
        .check()
        .map_err(|e| e.words().to_owned())?;
    Ok((rev_points, rev_arcs))
}

fn build_offset_primitive(segment: &Segment, distance: f64) -> Result<OffsetPrimitive, String> {
    match *segment {
        Segment::Line { from, to } => {
            let dir = normalized(sub(to, from))
                .ok_or_else(|| "the profile has a segment of zero length".to_owned())?;
            let outward_normal = right_normal(dir);
            let origin = add(from, scale(outward_normal, distance));
            Ok(OffsetPrimitive::Line(OffsetLine {
                origin,
                dir,
                outward_normal,
            }))
        }
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            let next_radius = match turn {
                Turn::Ccw => radius + distance,
                Turn::Cw => radius - distance,
            };
            if !next_radius.is_finite() || next_radius < MIN_EXTENT {
                return Err(format!(
                    "offset radius {next_radius:.3} is below minimum {MIN_EXTENT}"
                ));
            }
            Ok(OffsetPrimitive::Arc(OffsetArc {
                centre,
                orig_radius: radius,
                next_radius,
                turn,
                orig_from: from,
                orig_to: to,
            }))
        }
    }
}

fn intersect_offset_lines(
    a: OffsetLine,
    b: OffsetLine,
    orig_vertex: Point2,
    distance: f64,
) -> Result<Point2, String> {
    let denom = cross(a.dir, b.dir);
    if denom.abs() <= 1e-9 {
        if dot(a.dir, b.dir) > 0.0 {
            return Ok(add(orig_vertex, scale(a.outward_normal, distance)));
        }
        return Err("cannot offset degenerate parallel reversal at corner".to_owned());
    }
    let delta = sub(b.origin, a.origin);
    let t = cross(delta, b.dir) / denom;
    let candidate = add(a.origin, scale(a.dir, t));
    if !point_is_finite(candidate) {
        return Err("offset corner produced non-finite coordinates".to_owned());
    }
    Ok(candidate)
}

fn corner_reference_point(
    prev: &OffsetPrimitive,
    next: &OffsetPrimitive,
    orig_vertex: Point2,
    distance: f64,
) -> Point2 {
    let n0 = prev
        .outward_normal_at(orig_vertex)
        .unwrap_or(Point2::new(0.0, 0.0));
    let n1 = next
        .outward_normal_at(orig_vertex)
        .unwrap_or(Point2::new(0.0, 0.0));
    let avg = normalized(add(n0, n1)).unwrap_or(n0);
    add(orig_vertex, scale(avg, distance))
}

fn intersect_offset_line_arc(
    line: OffsetLine,
    arc: OffsetArc,
    orig_vertex: Point2,
    ref_point: Point2,
) -> Result<Point2, String> {
    // Preserve exact tangency when the straight segment and arc share the same outward radial
    // normal at `orig_vertex`, avoiding quadratic rounding near zero discriminant.
    if let Some(radial) = normalized(sub(orig_vertex, arc.centre)) {
        let arc_out = match arc.turn {
            Turn::Ccw => radial,
            Turn::Cw => scale(radial, -1.0),
        };
        if dot(line.outward_normal, arc_out) >= 1.0 - 1e-6 {
            return Ok(add(arc.centre, scale(radial, arc.next_radius)));
        }
    }
    let f = sub(line.origin, arc.centre);
    let b = dot(f, line.dir);
    let c = dot(f, f) - arc.next_radius * arc.next_radius;
    let disc = b * b - c;
    if disc < -1e-7 {
        return Err("offset line and adjacent arc no longer meet".to_owned());
    }
    let root = disc.max(0.0).sqrt();
    let p1 = add(line.origin, scale(line.dir, -b - root));
    let p2 = add(line.origin, scale(line.dir, -b + root));
    if p1.distance(ref_point) <= p2.distance(ref_point) {
        Ok(p1)
    } else {
        Ok(p2)
    }
}

fn intersect_offset_arcs(
    a: OffsetArc,
    b: OffsetArc,
    orig_vertex: Point2,
    ref_point: Point2,
) -> Result<Point2, String> {
    let delta = sub(b.centre, a.centre);
    let d = norm(delta);
    if d <= 1e-6 && a.turn == b.turn && (a.next_radius - b.next_radius).abs() <= 1e-6 {
        let radial = normalized(sub(orig_vertex, a.centre))
            .ok_or_else(|| "degenerate concentric arc vertex".to_owned())?;
        return Ok(add(a.centre, scale(radial, a.next_radius)));
    }
    if d <= 1e-9
        || d > a.next_radius + b.next_radius + 1e-7
        || d < (a.next_radius - b.next_radius).abs() - 1e-7
    {
        return Err("offset arcs no longer meet".to_owned());
    }
    let along = (a.next_radius * a.next_radius - b.next_radius * b.next_radius + d * d) / (2.0 * d);
    let h_sq = (a.next_radius * a.next_radius - along * along).max(0.0);
    let base = add(a.centre, scale(delta, along / d));
    let h = h_sq.sqrt();
    let perp = Point2::new(-delta.y * h / d, delta.x * h / d);
    let p1 = add(base, perp);
    let p2 = sub(base, perp);
    if p1.distance(ref_point) <= p2.distance(ref_point) {
        Ok(p1)
    } else {
        Ok(p2)
    }
}

fn intersect_offset_pair(
    prev: &OffsetPrimitive,
    next: &OffsetPrimitive,
    orig_vertex: Point2,
    distance: f64,
) -> Result<Point2, String> {
    let ref_point = corner_reference_point(prev, next, orig_vertex, distance);
    let pt = match (*prev, *next) {
        (OffsetPrimitive::Line(a), OffsetPrimitive::Line(b)) => {
            intersect_offset_lines(a, b, orig_vertex, distance)?
        }
        (OffsetPrimitive::Line(line), OffsetPrimitive::Arc(arc))
        | (OffsetPrimitive::Arc(arc), OffsetPrimitive::Line(line)) => {
            intersect_offset_line_arc(line, arc, orig_vertex, ref_point)?
        }
        (OffsetPrimitive::Arc(a), OffsetPrimitive::Arc(b)) => {
            intersect_offset_arcs(a, b, orig_vertex, ref_point)?
        }
    };
    Ok(Point2::new(clean_zero(pt.x), clean_zero(pt.y)))
}

/// Signed outward (`distance > 0`) or inward (`distance < 0`) parallel offset for a
/// closed loop of straight segments and circular arcs, preserving polygon / circle / slot
/// topology and validating the result via [`Profile::check`].
pub fn offset_profile_loop(
    points: &[Point2],
    arcs: &[(usize, Point2)],
    distance: f64,
) -> Result<ProfileLoop, String> {
    if !distance.is_finite() || distance.abs() < MIN_OFFSET_DISTANCE {
        return Err("offset distance must be finite and non-zero".to_owned());
    }
    let (ccw_points, ccw_arcs) = normalize_ccw_loop(points, arcs)?;
    let ccw_segments = segments_from_loop(&ccw_points, &ccw_arcs)?;
    let primitives: Vec<OffsetPrimitive> = ccw_segments
        .iter()
        .map(|seg| build_offset_primitive(seg, distance))
        .collect::<Result<Vec<_>, _>>()?;

    let n = ccw_points.len();
    let mut out_points = Vec::with_capacity(n);
    for i in 0..n {
        let prev = &primitives[(i + n - 1) % n];
        let next = &primitives[i];
        out_points.push(intersect_offset_pair(prev, next, ccw_points[i], distance)?);
    }

    let mut out_arcs = Vec::with_capacity(ccw_arcs.len());
    for (i, prim) in primitives.iter().enumerate() {
        let from_new = out_points[i];
        let to_new = out_points[(i + 1) % n];
        match *prim {
            OffsetPrimitive::Line(line) => {
                // Guard against inward offsets that flip every edge 180° (e.g. a square
                // offset past its center turns back into a CCW square of inverted edges).
                if dot(sub(to_new, from_new), line.dir) <= 1e-9 {
                    return Err("offset collapsed or inverted a straight segment".to_owned());
                }
            }
            OffsetPrimitive::Arc(arc) => {
                let sweep = arc_sweep(arc.centre, from_new, to_new, arc.turn);
                if !sweep.is_finite()
                    || sweep.abs() <= 1e-6
                    || sweep.abs() > std::f64::consts::PI + 1e-6
                {
                    return Err("offset arc sweep is collapsed or exceeds half turn".to_owned());
                }
                let orig_sweep = arc_sweep(arc.centre, arc.orig_from, arc.orig_to, arc.turn);
                if arc.orig_radius <= 0.0 || orig_sweep.abs() <= 1e-6 {
                    return Err("degenerate source arc in offset".to_owned());
                }
                let through_new =
                    arc_through_midpoint(arc.centre, arc.next_radius, from_new, to_new, arc.turn);
                out_arcs.push((i, through_new));
            }
        }
    }

    let out_segments = segments_from_loop(&out_points, &out_arcs)?;
    Profile::from_segments(out_segments)
        .check()
        .map_err(|e| e.words().to_owned())?;
    Ok((out_points, out_arcs))
}
