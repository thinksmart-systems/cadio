//! Shared 2D contour chaining, orientation, and hole nesting for DXF and SVG import.

use cadio_model::{Point2, Profile, Segment, Turn};

const HALF_TURN: f64 = std::f64::consts::PI;
const FULL_TURN: f64 = std::f64::consts::TAU;

/// Default chord tolerance (in millimetres) for adaptive Bezier curve flattening.
pub const DEFAULT_PROFILE_CHORD_TOLERANCE_MM: f64 = 0.05;

/// Provenance and approximation report for 2D profile import (SVG / DXF).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileImportReport {
    /// Whether any curve was approximated (e.g. SVG cubic/quadratic Bezier flattening).
    pub approximated: bool,
    /// Chord tolerance (in the target profile's unit) used for curve approximation,
    /// or `None` when `approximated == false`.
    pub chord_tolerance: Option<f64>,
    /// Number of exact geometric primitives or path commands mapped without approximation.
    pub exact_entities: usize,
    /// Number of curve entities or path commands approximated via adaptive flattening.
    pub approximated_entities: usize,
    /// Number of non-profile entities skipped (e.g. DXF `TEXT` annotations).
    pub skipped_entities: usize,
}

/// Collects closed loops and open segments from a 2D format reader and assembles
/// validated `Profile`s (outer CCW, nested holes CW).
#[derive(Default)]
pub(crate) struct ContourCollector {
    pub(crate) closed_loops: Vec<Vec<Segment>>,
    pub(crate) open_segments: Vec<Segment>,
}

impl ContourCollector {
    /// Push a closed loop of segments (splitting any >180° arc into two halves).
    pub(crate) fn push_closed_loop(&mut self, segments: Vec<Segment>) -> Result<(), String> {
        let mut normalized = Vec::with_capacity(segments.len());
        for seg in segments {
            split_arc_if_needed(seg, &mut normalized)?;
        }
        self.closed_loops.push(normalized);
        Ok(())
    }

    /// Push a full circle as two CCW semicircles.
    pub(crate) fn push_circle(&mut self, centre: Point2, radius: f64) -> Result<(), String> {
        if !radius.is_finite() || radius <= 0.0 {
            return Err(format!("circle radius must be positive, got {radius}"));
        }
        if !centre.x.is_finite() || !centre.y.is_finite() {
            return Err("circle center coordinates must be finite".to_owned());
        }
        let right = Point2::new(centre.x + radius, centre.y);
        let left = Point2::new(centre.x - radius, centre.y);
        self.closed_loops.push(vec![
            Segment::Arc {
                centre,
                radius,
                from: right,
                to: left,
                turn: Turn::Ccw,
            },
            Segment::Arc {
                centre,
                radius,
                from: left,
                to: right,
                turn: Turn::Ccw,
            },
        ]);
        Ok(())
    }

    /// Push an open segment (splitting any >180° arc into two halves).
    pub(crate) fn push_open_segment(&mut self, seg: Segment) -> Result<(), String> {
        match seg {
            Segment::Line { from, to } => {
                if !from.x.is_finite()
                    || !from.y.is_finite()
                    || !to.x.is_finite()
                    || !to.y.is_finite()
                {
                    return Err("line segment has non-finite endpoint".to_owned());
                }
                let scale = from
                    .x
                    .abs()
                    .max(from.y.abs())
                    .max(to.x.abs())
                    .max(to.y.abs());
                if from.distance(to) <= 1e-9 * (1.0 + scale) {
                    return Err("degenerate zero-length line segment".to_owned());
                }
                self.open_segments.push(seg);
            }
            Segment::Arc {
                centre,
                radius,
                from,
                to,
                ..
            } => {
                if !radius.is_finite() || radius <= 0.0 {
                    return Err(format!("arc radius must be positive, got {radius}"));
                }
                let tol = 1e-6 * (1.0 + radius);
                if (from.distance(centre) - radius).abs() > tol
                    || (to.distance(centre) - radius).abs() > tol
                {
                    return Err("arc endpoint does not lie on its circle".to_owned());
                }
                if is_full_circle_pts(from, to, radius) {
                    return self.push_circle(centre, radius);
                }
                split_arc_if_needed(seg, &mut self.open_segments)?;
            }
        }
        Ok(())
    }

    /// Chain all open segments, orient outer loops CCW and holes CW, nest holes,
    /// and validate each resulting `Profile`.
    pub(crate) fn build_profiles(mut self) -> Result<Vec<Profile>, String> {
        if !self.open_segments.is_empty() {
            let chained = chain_open_segments(&self.open_segments)?;
            self.closed_loops.extend(chained);
        }

        if self.closed_loops.is_empty() {
            return Err("drawing contains no closed 2D contours".to_owned());
        }

        // Validate each loop individually and normalize orientation to CCW.
        let mut ccw_loops: Vec<(Vec<Segment>, f64)> = Vec::with_capacity(self.closed_loops.len());
        for mut loop_ in self.closed_loops {
            snap_closing_line_endpoints(&mut loop_);
            let mut area = loop_signed_area(&loop_);
            if !area.is_finite() || area.abs() <= 1e-12 {
                return Err("closed contour bounds zero area".to_owned());
            }
            if area < 0.0 {
                loop_ = reverse_loop(&loop_);
                area = -area;
            }
            Profile::from_segments(loop_.clone())
                .check()
                .map_err(|err| err.words().to_owned())?;
            ccw_loops.push((loop_, area));
        }

        // Sort largest area first so outer boundaries precede nested holes deterministically.
        ccw_loops.sort_by(|a, b| b.1.total_cmp(&a.1));

        let n = ccw_loops.len();
        let mut parents: Vec<Option<usize>> = vec![None; n];
        let mut depths: Vec<usize> = vec![0; n];

        for i in 0..n {
            let probe = loop_probe_point(&ccw_loops[i].0);
            let mut enclosing: Vec<usize> = Vec::new();
            for (j, (outer, outer_area)) in ccw_loops.iter().enumerate() {
                if i == j || *outer_area <= ccw_loops[i].1 {
                    continue;
                }
                if point_in_loop(probe, outer) {
                    enclosing.push(j);
                }
            }
            depths[i] = enclosing.len();
            // Direct parent is the smallest-area enclosing loop (last in sorted order).
            parents[i] = enclosing.into_iter().max();
        }

        let mut profiles = Vec::new();
        for (i, (outer, _)) in ccw_loops.iter().enumerate() {
            if !depths[i].is_multiple_of(2) {
                continue;
            }
            let mut loops = vec![outer.clone()];
            for (j, (hole_ccw, _)) in ccw_loops.iter().enumerate() {
                if parents[j] == Some(i) && depths[j] == depths[i] + 1 {
                    loops.push(reverse_loop(hole_ccw));
                }
            }
            let profile = Profile::from_loops(loops);
            profile.check().map_err(|err| err.words().to_owned())?;
            profiles.push(profile);
        }

        if profiles.is_empty() {
            return Err("no valid outer contour found".to_owned());
        }

        Ok(profiles)
    }
}

/// Convert a DXF bulge segment from `from` to `to` into `Segment`s.
pub(crate) fn segments_from_bulge(
    from: Point2,
    to: Point2,
    bulge: f64,
) -> Result<Vec<Segment>, String> {
    let scale = from
        .x
        .abs()
        .max(from.y.abs())
        .max(to.x.abs())
        .max(to.y.abs());
    let chord = from.distance(to);
    if chord <= 1e-9 * (1.0 + scale) {
        return Ok(Vec::new());
    }
    if bulge.abs() <= 1e-12 {
        return Ok(vec![Segment::Line { from, to }]);
    }

    let theta = 4.0 * bulge.atan();
    let half_sin = (theta.abs() * 0.5).sin();
    let radius = chord / (2.0 * half_sin);
    if !radius.is_finite() || radius <= 0.0 {
        return Err("polyline bulge produces invalid arc radius".to_owned());
    }

    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let mid_x = 0.5 * (from.x + to.x);
    let mid_y = 0.5 * (from.y + to.y);
    let nx = -dy / chord;
    let ny = dx / chord;
    let offset = 0.5 * chord * (1.0 - bulge * bulge) / (2.0 * bulge);
    let centre = Point2::new(mid_x + offset * nx, mid_y + offset * ny);
    let turn = if bulge > 0.0 { Turn::Ccw } else { Turn::Cw };

    let mut out = Vec::new();
    split_arc_if_needed(
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        },
        &mut out,
    )?;
    Ok(out)
}

fn is_full_circle_pts(from: Point2, to: Point2, radius: f64) -> bool {
    from.distance(to) <= 1e-9 * (1.0 + radius.abs())
}

fn split_arc_if_needed(seg: Segment, out: &mut Vec<Segment>) -> Result<(), String> {
    match seg {
        Segment::Line { .. } => {
            out.push(seg);
            Ok(())
        }
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            if !radius.is_finite() || radius <= 0.0 {
                return Err(format!("arc radius must be positive, got {radius}"));
            }
            let sweep = seg.sweep();
            let abs_sweep = sweep.abs();
            if abs_sweep <= 1e-12 {
                return Err("degenerate zero-sweep arc".to_owned());
            }
            if abs_sweep > HALF_TURN + 1e-9 && (abs_sweep - FULL_TURN).abs() > 1e-9 {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let a_mid = a0 + sweep * 0.5;
                let mid = Point2::new(
                    centre.x + radius * a_mid.cos(),
                    centre.y + radius * a_mid.sin(),
                );
                out.push(Segment::Arc {
                    centre,
                    radius,
                    from,
                    to: mid,
                    turn,
                });
                out.push(Segment::Arc {
                    centre,
                    radius,
                    from: mid,
                    to,
                    turn,
                });
            } else {
                out.push(seg);
            }
            Ok(())
        }
    }
}

fn chain_open_segments(segments: &[Segment]) -> Result<Vec<Vec<Segment>>, String> {
    let n = segments.len();
    let max_coord = segments
        .iter()
        .flat_map(|s| {
            [
                s.start().x.abs(),
                s.start().y.abs(),
                s.end().x.abs(),
                s.end().y.abs(),
            ]
        })
        .fold(0.0f64, f64::max);
    let tol = 1e-6 * (1.0 + max_coord);

    // Every endpoint in a set of closed 2-manifold loops must have degree 2.
    for seg in segments {
        for pt in [seg.start(), seg.end()] {
            let mut degree = 0usize;
            for other in segments {
                if other.start().distance(pt) <= tol {
                    degree += 1;
                }
                if other.end().distance(pt) <= tol {
                    degree += 1;
                }
            }
            if degree == 1 {
                return Err(format!(
                    "open contour at ({:.4}, {:.4}): endpoint has no matching segment",
                    pt.x, pt.y
                ));
            }
            if degree != 2 {
                return Err(format!(
                    "non-manifold contour at ({:.4}, {:.4}): {degree} segment ends meet",
                    pt.x, pt.y
                ));
            }
        }
    }

    let mut used = vec![false; n];
    let mut loops = Vec::new();
    for start_idx in 0..n {
        if used[start_idx] {
            continue;
        }
        used[start_idx] = true;
        let first = segments[start_idx];
        let loop_start = first.start();
        let mut chain = vec![first];
        let mut current_end = first.end();

        while current_end.distance(loop_start) > tol {
            let mut best: Option<(usize, bool, f64)> = None;
            for (idx, seg) in segments.iter().enumerate() {
                if used[idx] {
                    continue;
                }
                let d_start = seg.start().distance(current_end);
                if d_start <= tol && best.is_none_or(|(_, _, bd)| d_start < bd) {
                    best = Some((idx, false, d_start));
                }
                let d_end = seg.end().distance(current_end);
                if d_end <= tol && best.is_none_or(|(_, _, bd)| d_end < bd) {
                    best = Some((idx, true, d_end));
                }
            }
            let Some((next_idx, flip, _)) = best else {
                return Err(format!(
                    "open contour: chain ends at ({:.4}, {:.4}) without closing to ({:.4}, {:.4})",
                    current_end.x, current_end.y, loop_start.x, loop_start.y
                ));
            };
            used[next_idx] = true;
            let seg = if flip {
                reverse_segment(segments[next_idx])
            } else {
                segments[next_idx]
            };
            current_end = seg.end();
            chain.push(seg);
        }

        loops.push(chain);
    }

    Ok(loops)
}

fn snap_closing_line_endpoints(loop_: &mut [Segment]) {
    let n = loop_.len();
    if n < 2 {
        return;
    }
    for i in 0..n {
        let next = (i + 1) % n;
        let a_end = loop_[i].end();
        let b_start = loop_[next].start();
        let d = a_end.distance(b_start);
        if d > 0.0 && d <= 1e-6 * (1.0 + a_end.x.abs().max(a_end.y.abs())) {
            match (loop_[i], loop_[next]) {
                (Segment::Line { from, .. }, _) => {
                    loop_[i] = Segment::Line { from, to: b_start };
                }
                (_, Segment::Line { to, .. }) => {
                    loop_[next] = Segment::Line { from: a_end, to };
                }
                _ => {}
            }
        }
    }
}

fn reverse_segment(seg: Segment) -> Segment {
    match seg {
        Segment::Line { from, to } => Segment::Line { from: to, to: from },
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => Segment::Arc {
            centre,
            radius,
            from: to,
            to: from,
            turn: match turn {
                Turn::Ccw => Turn::Cw,
                Turn::Cw => Turn::Ccw,
            },
        },
    }
}

fn reverse_loop(loop_: &[Segment]) -> Vec<Segment> {
    loop_.iter().rev().copied().map(reverse_segment).collect()
}

fn loop_signed_area(loop_: &[Segment]) -> f64 {
    Profile::from_segments(loop_.to_vec()).signed_area()
}

fn loop_probe_point(loop_: &[Segment]) -> Point2 {
    match loop_[0] {
        Segment::Line { from, to } => Point2::new(0.5 * (from.x + to.x), 0.5 * (from.y + to.y)),
        Segment::Arc {
            centre,
            radius,
            from,
            ..
        } => {
            let a0 = (from.y - centre.y).atan2(from.x - centre.x);
            let a_mid = a0 + loop_[0].sweep() * 0.5;
            Point2::new(
                centre.x + radius * a_mid.cos(),
                centre.y + radius * a_mid.sin(),
            )
        }
    }
}

fn point_in_loop(point: Point2, loop_: &[Segment]) -> bool {
    const TOUCH: f64 = 1e-9;
    let probe = Point2::new(point.x + TOUCH, point.y + TOUCH * (1.0 + point.y.abs()));
    let crossings: usize = loop_.iter().map(|s| ray_crossings(probe, s)).sum();
    crossings % 2 == 1
}

fn ray_crossings(point: Point2, segment: &Segment) -> usize {
    match *segment {
        Segment::Line { from, to } => {
            let (y0, y1) = (from.y, to.y);
            let straddles = (y0 > point.y) != (y1 > point.y);
            if !straddles {
                return 0;
            }
            let t = (point.y - y0) / (y1 - y0);
            let x = from.x + (to.x - from.x) * t;
            usize::from(x > point.x)
        }
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            let dy = point.y - centre.y;
            let disc = radius * radius - dy * dy;
            if disc < 0.0 {
                return 0;
            }
            let root = disc.sqrt();
            let start = (from.y - centre.y).atan2(from.x - centre.x);
            let sweep = Segment::Arc {
                centre,
                radius,
                from,
                to,
                turn,
            }
            .sweep();
            [centre.x - root, centre.x + root]
                .into_iter()
                .filter(|x| *x > point.x)
                .filter(|x| within_arc(centre, Point2::new(*x, point.y), start, sweep))
                .count()
        }
    }
}

fn within_arc(centre: Point2, point: Point2, start: f64, sweep: f64) -> bool {
    const TOUCH: f64 = 1e-9;
    let angle = (point.y - centre.y).atan2(point.x - centre.x);
    let mut delta = angle - start;
    if sweep >= 0.0 {
        while delta < 0.0 {
            delta += FULL_TURN;
        }
        delta <= sweep + TOUCH
    } else {
        while delta > 0.0 {
            delta -= FULL_TURN;
        }
        delta >= sweep - TOUCH
    }
}
