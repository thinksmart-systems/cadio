//! Exact 2D local offset arrangements (inward erosion & outward dilation) and planar polygon helpers.

use std::collections::BTreeMap;

use cadio_model::{Body, CurveDef, Point2, Point3, Vector3};

use crate::error::KernelError;
use crate::spatial::orient2d;

/// Compute all surviving positive-area CCW inner offset loops of `points` at inward distance `wall`,
/// trimming away local self-intersections (thin ribs, narrow legs, short steps) and returning
/// `None` when the entire region collapses.
pub(super) fn erode_profile_trimmed(
    points: &[Point2],
    wall: f64,
    sagitta: f64,
) -> Option<Vec<Vec<Point2>>> {
    if points.len() < 3 || !wall.is_finite() || wall <= 0.0 {
        return None;
    }
    let mut ring = clean_ring_2d(points);
    if ring.len() < 3 {
        return None;
    }
    if signed_area_2d(&ring) < 0.0 {
        ring.reverse();
    }

    let count = ring.len();
    let mut candidates: Vec<(Point2, Point2)> = Vec::new();
    for i in 0..count {
        let a = ring[i];
        let b = ring[(i + 1) % count];
        let Some(dir) = unit_2d(a, b) else {
            continue;
        };
        let n = Point2::new(-dir.y, dir.x);
        candidates.push((
            Point2::new(a.x + n.x * wall, a.y + n.y * wall),
            Point2::new(b.x + n.x * wall, b.y + n.y * wall),
        ));
    }
    for i in 0..count {
        let prev = ring[(i + count - 1) % count];
        let here = ring[i];
        let next = ring[(i + 1) % count];
        let (Some(into), Some(out)) = (unit_2d(prev, here), unit_2d(here, next)) else {
            continue;
        };
        let turn = into.x * out.y - into.y * out.x;
        if turn < -1e-12 {
            let n_in = Point2::new(-into.y, into.x);
            let n_out = Point2::new(-out.y, out.x);
            let from = n_in.y.atan2(n_in.x);
            let mut to = n_out.y.atan2(n_out.x);
            while to > from {
                to -= std::f64::consts::TAU;
            }
            let sweep = from - to;
            let each = if sagitta >= wall {
                std::f64::consts::PI
            } else {
                2.0 * (1.0 - sagitta / wall).acos()
            };
            let steps = ((sweep / each).ceil() as usize).clamp(2, 64);
            let mut prev_pt = Point2::new(here.x + wall * from.cos(), here.y + wall * from.sin());
            for step in 1..=steps {
                let angle = from - sweep * (step as f64 / steps as f64);
                let cur_pt = Point2::new(here.x + wall * angle.cos(), here.y + wall * angle.sin());
                if prev_pt.distance(cur_pt) > 1e-12 {
                    candidates.push((prev_pt, cur_pt));
                    prev_pt = cur_pt;
                }
            }
        }
    }
    if candidates.len() < 3 {
        return None;
    }

    let n_segs = candidates.len();
    let mut splits: Vec<Vec<f64>> = vec![vec![0.0, 1.0]; n_segs];
    for i in 0..n_segs {
        let (a, b) = candidates[i];
        for j in (i + 1)..n_segs {
            let (c, d) = candidates[j];
            if let Some((t, u)) = segment_intersection_2d(a, b, c, d) {
                if t > 1e-11 && t < 1.0 - 1e-11 {
                    splits[i].push(t);
                }
                if u > 1e-11 && u < 1.0 - 1e-11 {
                    splits[j].push(u);
                }
            }
        }
    }

    let dist_tol = (sagitta * 2.5).max(1e-6);
    let mut kept: Vec<(Point2, Point2)> = Vec::new();
    for (idx, (a, b)) in candidates.iter().enumerate() {
        let ts = &mut splits[idx];
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|x, y| (*x - *y).abs() <= 1e-10);
        for pair in ts.windows(2) {
            let p = lerp_2d(*a, *b, pair[0]);
            let q = lerp_2d(*a, *b, pair[1]);
            if p.distance(q) <= 1e-8 {
                continue;
            }
            let mid = lerp_2d(p, q, 0.5);
            if !point_in_polygon_2d(mid, &ring) {
                continue;
            }
            let d = dist_point_to_polygon_2d(mid, &ring);
            if d + dist_tol < wall {
                continue;
            }
            let dup = kept.iter().any(|&(ka, kb)| {
                (ka.distance(p) <= 1e-7 && kb.distance(q) <= 1e-7)
                    || (ka.distance(q) <= 1e-7 && kb.distance(p) <= 1e-7)
            });
            if !dup {
                kept.push((p, q));
            }
        }
    }
    if kept.len() < 3 {
        return None;
    }

    let merge_tol = (wall * 1e-6).clamp(1e-8, 1e-5);
    let cycles = trace_ccw_cycles(kept, merge_tol, 1e-6 * wall * wall);
    if cycles.is_empty() {
        None
    } else {
        Some(cycles)
    }
}

/// Exact 2D trimmed outward dilation of a CCW polygon with per-edge outward extensions `exts`:
/// trims locally self-intersecting notches/grooves to the single outer CCW boundary.
pub(super) fn dilate_polygon_2d(poly: &[Point2], exts: &[f64]) -> Option<Vec<Point2>> {
    let n = poly.len();
    if n < 3 || exts.len() != n {
        return None;
    }
    let mut lines: Vec<(Point2, Point2)> = Vec::with_capacity(n);
    let mut strips: Vec<[Point2; 4]> = Vec::new();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let dir = unit_2d(a, b)?;
        let out_n = Point2::new(dir.y, -dir.x);
        let d = exts[i];
        lines.push((Point2::new(a.x + out_n.x * d, a.y + out_n.y * d), dir));
        if d > 1e-9 {
            let pad_a = exts[(i + n - 1) % n];
            let pad_b = exts[(i + 1) % n];
            let a_e = Point2::new(a.x - dir.x * pad_a, a.y - dir.y * pad_a);
            let b_e = Point2::new(b.x + dir.x * pad_b, b.y + dir.y * pad_b);
            strips.push([
                a_e,
                Point2::new(a_e.x + out_n.x * d, a_e.y + out_n.y * d),
                Point2::new(b_e.x + out_n.x * d, b_e.y + out_n.y * d),
                b_e,
            ]);
        }
    }
    let mut candidates: Vec<(Point2, Point2)> = Vec::with_capacity(n);
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let p0 = intersect_lines_2d(lines[prev].0, lines[prev].1, lines[i].0, lines[i].1)
            .unwrap_or(lines[i].0);
        let p1 = intersect_lines_2d(lines[i].0, lines[i].1, lines[next].0, lines[next].1)
            .unwrap_or(Point2::new(
                lines[i].0.x + lines[i].1.x * poly[i].distance(poly[next]),
                lines[i].0.y + lines[i].1.y * poly[i].distance(poly[next]),
            ));
        if p0.distance(p1) > 1e-9 {
            candidates.push((p0, p1));
        }
    }
    if candidates.len() < 3 {
        return None;
    }
    let n_segs = candidates.len();
    let mut splits: Vec<Vec<f64>> = vec![vec![0.0, 1.0]; n_segs];
    for i in 0..n_segs {
        let (a, b) = candidates[i];
        for j in (i + 1)..n_segs {
            let (c, d) = candidates[j];
            if let Some((t, u)) = segment_intersection_2d(a, b, c, d) {
                if t > 1e-11 && t < 1.0 - 1e-11 {
                    splits[i].push(t);
                }
                if u > 1e-11 && u < 1.0 - 1e-11 {
                    splits[j].push(u);
                }
            }
        }
    }
    let eps = 1e-5;
    let strictly_inside_dilated = |pt: Point2| -> bool {
        if point_in_polygon_2d(pt, poly) && dist_point_to_polygon_2d(pt, poly) > eps {
            return true;
        }
        strips.iter().any(|strip| {
            point_in_polygon_2d(pt, strip) && dist_point_to_polygon_2d(pt, strip) > eps
        })
    };
    let mut kept: Vec<(Point2, Point2)> = Vec::new();
    for (idx, (a, b)) in candidates.iter().enumerate() {
        let ts = &mut splits[idx];
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|x, y| (*x - *y).abs() <= 1e-10);
        for pair in ts.windows(2) {
            let p = lerp_2d(*a, *b, pair[0]);
            let q = lerp_2d(*a, *b, pair[1]);
            if p.distance(q) <= 1e-8 {
                continue;
            }
            let mid = lerp_2d(p, q, 0.5);
            if strictly_inside_dilated(mid) {
                continue;
            }
            let Some(dir) = unit_2d(p, q) else {
                continue;
            };
            let probe_out = Point2::new(mid.x + dir.y * 1e-4, mid.y - dir.x * 1e-4);
            if strictly_inside_dilated(probe_out) {
                continue;
            }
            let dup = kept.iter().any(|&(ka, kb)| {
                (ka.distance(p) <= 1e-6 && kb.distance(q) <= 1e-6)
                    || (ka.distance(q) <= 1e-6 && kb.distance(p) <= 1e-6)
            });
            if !dup {
                kept.push((p, q));
            }
        }
    }
    if kept.len() < 3 {
        return None;
    }
    trace_ccw_cycles(kept, 1e-5, 1e-9).into_iter().next()
}

fn trace_ccw_cycles(
    kept: Vec<(Point2, Point2)>,
    merge_tol: f64,
    min_area: f64,
) -> Vec<Vec<Point2>> {
    let mut nodes: Vec<Point2> = Vec::new();
    let mut intern = |pt: Point2| -> usize {
        if let Some(pos) = nodes.iter().position(|nd| nd.distance(pt) <= merge_tol) {
            return pos;
        }
        nodes.push(pt);
        nodes.len() - 1
    };
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let mut outgoing: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (p, q) in kept {
        let u = intern(p);
        let v = intern(q);
        if u == v || edges.contains(&(u, v)) {
            continue;
        }
        let ei = edges.len();
        edges.push((u, v));
        outgoing.entry(u).or_default().push(ei);
    }

    let mut used = vec![false; edges.len()];
    let mut cycles: Vec<Vec<Point2>> = Vec::new();
    for start_edge in 0..edges.len() {
        if used[start_edge] {
            continue;
        }
        let mut path_edges = Vec::new();
        let mut visited_in_walk: BTreeMap<usize, usize> = BTreeMap::new();
        let mut cur_e = start_edge;
        let mut closed_from: Option<usize> = None;
        for _ in 0..=edges.len() {
            if used[cur_e] {
                break;
            }
            let (u, v) = edges[cur_e];
            if let Some(&pos) = visited_in_walk.get(&u) {
                closed_from = Some(pos);
                break;
            }
            visited_in_walk.insert(u, path_edges.len());
            path_edges.push(cur_e);
            let Some(nexts) = outgoing.get(&v) else {
                break;
            };
            let pu = nodes[u];
            let pv = nodes[v];
            let back_angle = (pu.y - pv.y).atan2(pu.x - pv.x);
            let mut best: Option<(f64, usize)> = None;
            for &ne in nexts {
                if used[ne] && ne != start_edge {
                    continue;
                }
                let (_, nw) = edges[ne];
                if nw == u {
                    continue;
                }
                let pw = nodes[nw];
                let out_angle = (pw.y - pv.y).atan2(pw.x - pv.x);
                let cw = (back_angle - out_angle).rem_euclid(std::f64::consts::TAU);
                let score = if cw <= 1e-12 {
                    std::f64::consts::TAU
                } else {
                    cw
                };
                if best.is_none_or(|(bs, bi)| (score, ne) < (bs, bi)) {
                    best = Some((score, ne));
                }
            }
            let Some((_, next_e)) = best else {
                break;
            };
            if next_e == start_edge {
                closed_from = Some(0);
                break;
            }
            cur_e = next_e;
        }
        if let Some(pos) = closed_from {
            for &ei in &path_edges[pos..] {
                used[ei] = true;
            }
            let poly = clean_ring_2d(
                &path_edges[pos..]
                    .iter()
                    .map(|&ei| nodes[edges[ei].0])
                    .collect::<Vec<_>>(),
            );
            let area = signed_area_2d(&poly);
            if poly.len() >= 3 && area > min_area && !ring_self_intersects(&poly) {
                cycles.push(poly);
            }
        } else {
            used[start_edge] = true;
        }
    }
    cycles.sort_by(|a, b| signed_area_2d(b).total_cmp(&signed_area_2d(a)));
    cycles
}

pub(super) fn clean_ring_2d(pts: &[Point2]) -> Vec<Point2> {
    let mut out: Vec<Point2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out.last().is_none_or(|last| last.distance(p) > 1e-9) {
            out.push(p);
        }
    }
    if out.len() > 2
        && out
            .first()
            .is_some_and(|&f| f.distance(out[out.len() - 1]) <= 1e-9)
    {
        out.pop();
    }
    let mut reduced = Vec::with_capacity(out.len());
    let n = out.len();
    for i in 0..n {
        let a = out[(i + n - 1) % n];
        let b = out[i];
        let c = out[(i + 1) % n];
        let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
        let dot = (b.x - a.x) * (c.x - b.x) + (b.y - a.y) * (c.y - b.y);
        if cross.abs() > 1e-12 || dot < 0.0 {
            reduced.push(b);
        }
    }
    reduced
}

pub(super) fn signed_area_2d(pts: &[Point2]) -> f64 {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            a.x * b.y - b.x * a.y
        })
        .sum::<f64>()
        * 0.5
}

pub(super) fn unit_2d(from: Point2, to: Point2) -> Option<Point2> {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let len = dx.hypot(dy);
    (len > 1e-12).then(|| Point2::new(dx / len, dy / len))
}

fn lerp_2d(a: Point2, b: Point2, t: f64) -> Point2 {
    Point2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

pub(super) fn intersect_lines_2d(p1: Point2, d1: Point2, p2: Point2, d2: Point2) -> Option<Point2> {
    let det = d1.x * (-d2.y) - d1.y * (-d2.x);
    if det.abs() <= 1e-12 {
        return None;
    }
    let rx = p2.x - p1.x;
    let ry = p2.y - p1.y;
    let t = (rx * (-d2.y) - ry * (-d2.x)) / det;
    Some(Point2::new(p1.x + d1.x * t, p1.y + d1.y * t))
}

fn segment_intersection_2d(a: Point2, b: Point2, c: Point2, d: Point2) -> Option<(f64, f64)> {
    let r = (b.x - a.x, b.y - a.y);
    let s = (d.x - c.x, d.y - c.y);
    let denom = r.0 * s.1 - r.1 * s.0;
    if denom.abs() <= 1e-15 {
        return None;
    }
    let qp = (c.x - a.x, c.y - a.y);
    let t = (qp.0 * s.1 - qp.1 * s.0) / denom;
    let u = (qp.0 * r.1 - qp.1 * r.0) / denom;
    if (-1e-10..=1.0 + 1e-10).contains(&t) && (-1e-10..=1.0 + 1e-10).contains(&u) {
        Some((t.clamp(0.0, 1.0), u.clamp(0.0, 1.0)))
    } else {
        None
    }
}

fn point_in_polygon_2d(pt: Point2, poly: &[Point2]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if ((a.y > pt.y) != (b.y > pt.y)) && (pt.x < (b.x - a.x) * (pt.y - a.y) / (b.y - a.y) + a.x)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dist_point_to_segment_2d(p: Point2, a: Point2, b: Point2) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-24 {
        return p.distance(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    p.distance(Point2::new(a.x + dx * t, a.y + dy * t))
}

fn dist_point_to_polygon_2d(p: Point2, poly: &[Point2]) -> f64 {
    let n = poly.len();
    let mut best = f64::INFINITY;
    for i in 0..n {
        best = best.min(dist_point_to_segment_2d(p, poly[i], poly[(i + 1) % n]));
    }
    best
}

pub(super) fn ring_self_intersects(poly: &[Point2]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let c = poly[j];
            let d = poly[(j + 1) % n];
            let o1 = orient2d(a, b, c);
            let o2 = orient2d(a, b, d);
            let o3 = orient2d(c, d, a);
            let o4 = orient2d(c, d, b);
            if o1 * o2 < 0.0 && o3 * o4 < 0.0 {
                return true;
            }
        }
    }
    false
}

pub(super) fn expand_polygon_per_edge(
    poly: &[Point2],
    exts: &[f64],
    thickness: f64,
) -> Result<Vec<Point2>, KernelError> {
    let n = poly.len();
    if n < 3 || exts.len() != n {
        return Err(KernelError::Degenerate {
            what: "mismatched polygon and extension counts",
        });
    }
    if exts.iter().all(|&e| e.abs() <= 1e-12) {
        return Ok(poly.to_vec());
    }
    let mut lines: Vec<(Point2, Point2)> = Vec::with_capacity(n);
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let dir = unit_2d(a, b).ok_or(KernelError::Degenerate {
            what: "zero-length edge in planar slab",
        })?;
        // Outward normal for CCW polygon is `(dir.y, -dir.x)`.
        let out_n = Point2::new(dir.y, -dir.x);
        let d = exts[i];
        lines.push((Point2::new(a.x + out_n.x * d, a.y + out_n.y * d), dir));
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let p = intersect_lines_2d(lines[prev].0, lines[prev].1, lines[i].0, lines[i].1)
            .unwrap_or(lines[i].0);
        if out
            .last()
            .is_none_or(|last: &Point2| last.distance(p) > 1e-9)
        {
            out.push(p);
        }
    }
    let cleaned = clean_ring_2d(&out);
    if cleaned.len() >= 3 && signed_area_2d(&cleaned) > 1e-12 && !ring_self_intersects(&cleaned) {
        return Ok(cleaned);
    }
    let _ = thickness;
    Err(KernelError::Degenerate {
        what: "expanded wall slab self-intersected",
    })
}

pub(super) fn body_aabb(body: &Body) -> Option<([f64; 3], [f64; 3])> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut include = |p: Point3| {
        if p.x.is_finite() && p.y.is_finite() && p.z.is_finite() {
            lo[0] = lo[0].min(p.x);
            lo[1] = lo[1].min(p.y);
            lo[2] = lo[2].min(p.z);
            hi[0] = hi[0].max(p.x);
            hi[1] = hi[1].max(p.y);
            hi[2] = hi[2].max(p.z);
        }
    };
    for v in &body.vertices {
        include(v.point);
    }
    // Include curved edge extrema so full-circle cylinders (whose only vertices lie on one seam)
    // and curved arcs produce conservative bounds rather than collapsing to their seam endpoints.
    for curve in &body.curves {
        match curve {
            CurveDef::Line { .. } => {}
            CurveDef::Circle {
                centre,
                normal,
                radius,
                ..
            } => {
                let n = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                let ex = *radius * (1.0 - n.x * n.x).max(0.0).sqrt();
                let ey = *radius * (1.0 - n.y * n.y).max(0.0).sqrt();
                let ez = *radius * (1.0 - n.z * n.z).max(0.0).sqrt();
                include(Point3::new(centre.x - ex, centre.y - ey, centre.z - ez));
                include(Point3::new(centre.x + ex, centre.y + ey, centre.z + ez));
            }
            CurveDef::Ellipse {
                centre,
                major,
                minor,
                ..
            } => {
                let r = major.abs().max(minor.abs());
                include(Point3::new(centre.x - r, centre.y - r, centre.z - r));
                include(Point3::new(centre.x + r, centre.y + r, centre.z + r));
            }
            CurveDef::Nurbs(nurbs) => {
                for &cp in &nurbs.control {
                    include(cp);
                }
            }
            CurveDef::CylinderSeam { .. } => {
                for s in 0..=16 {
                    include(curve.point_at(s as f64 / 16.0));
                }
            }
        }
    }
    lo[0].is_finite().then_some((lo, hi))
}
