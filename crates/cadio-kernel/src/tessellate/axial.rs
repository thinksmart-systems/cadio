use super::*;

/// Compute a `[0, TAU] x [v_min, v_max]` parameter domain from a face's vertices and cached
/// edge samples along `axis`.
pub(super) fn axial_domain(
    body: &Body,
    face: &cadio_model::Face,
    origin: Point3,
    axis: Vector3,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
) -> cadio_model::Domain {
    let unit = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let origin_vec = Vector3::from(origin);
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for l in &face.loops {
        for c in &l.coedges {
            if let Some(pts) = edge_cache.get(&c.edge) {
                for p in pts {
                    let h = (Vector3::from(*p) - origin_vec).dot(unit);
                    v_min = v_min.min(h);
                    v_max = v_max.max(h);
                }
            }
            if let Some(e) = body.edge(c.edge) {
                for vid in e.vertices {
                    if let Some(v) = body.vertex(vid) {
                        let h = (Vector3::from(v.point) - origin_vec).dot(unit);
                        v_min = v_min.min(h);
                        v_max = v_max.max(h);
                    }
                }
            }
        }
    }
    if !v_min.is_finite() || !v_max.is_finite() || (v_max - v_min).abs() < 1e-12 {
        return cadio_model::Domain::new(0.0, std::f64::consts::TAU, -1.0, 1.0);
    }
    let pad = (v_max - v_min) * 0.1 + 1e-4;
    cadio_model::Domain::new(0.0, std::f64::consts::TAU, v_min - pad, v_max + pad)
}

/// Tessellate a cone face bounded by a single circular/elliptical rim and an apex vertex.
pub(super) fn cone_apex_fan(
    body: &Body,
    face: &cadio_model::Face,
    apex: Point3,
    axis: Vector3,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<Vec<Triangle>> {
    if face.loops.len() != 1 {
        return None;
    }
    let unit = axis.normalized()?;
    let apex_tol = tolerance.linear().max(1e-6) * 10.0;
    let mut rim_points: Vec<Point3> = Vec::new();
    let mut rim_sweep = 0.0;
    let mut apex_point: Option<Point3> = None;

    for l in &face.loops {
        for c in &l.coedges {
            let e = body.edge(c.edge)?;
            let curve = body.curve(e.curve)?;
            match curve {
                CurveDef::Circle { span, .. } | CurveDef::Ellipse { span, .. } => {
                    rim_sweep += span.abs();
                    let mut pts = edge_cache
                        .get(&e.id)
                        .cloned()
                        .or_else(|| discretize_edge(body, e, tolerance))?;
                    if c.sense == Sense::Reversed {
                        pts.reverse();
                    }
                    for p in pts {
                        if rim_points
                            .last()
                            .is_none_or(|last: &Point3| last.distance(p) > tolerance.linear())
                            && rim_points
                                .first()
                                .is_none_or(|first| first.distance(p) > tolerance.linear())
                        {
                            rim_points.push(p);
                        }
                    }
                }
                CurveDef::Line { .. } => {
                    for vid in e.vertices {
                        if let Some(v) = body.vertex(vid)
                            && v.point.distance(apex) <= apex_tol
                        {
                            apex_point = Some(v.point);
                        }
                    }
                }
                _ => return None,
            }
        }
    }
    let closed = (rim_sweep - std::f64::consts::TAU).abs() <= 1e-6;
    // A solid cone's face is one whole rim and the surface's own apex; no edge has to
    // spell the apex out for the fan to reach it.
    let apex_pt = apex_point.or_else(|| {
        (closed && face.loops.len() == 1 && face.loops[0].coedges.len() == 1).then_some(apex)
    })?;
    if rim_points.len() < 3 {
        return None;
    }
    let pairs = if closed {
        rim_points.len()
    } else {
        rim_points.len() - 1
    };
    let apex_vec = Vector3::from(apex_pt);
    let mut triangles = Vec::with_capacity(pairs);
    let mut agreement = 0.0;
    for i in 0..pairs {
        let next = (i + 1) % rim_points.len();
        let (a, b, c) = (apex_pt, rim_points[i], rim_points[next]);
        let ab = Vector3::from(b) - apex_vec;
        let ac = Vector3::from(c) - apex_vec;
        let mid = (ab + ac) * 0.5;
        let radial = mid - unit * mid.dot(unit);
        agreement += ab.cross(ac).dot(radial);
        triangles.push(Triangle { a, b, c });
    }
    if (agreement > 0.0) != (face.sense == Sense::Forward) {
        for tri in &mut triangles {
            std::mem::swap(&mut tri.b, &mut tri.c);
        }
    }
    Some(triangles)
}

/// A cylindrical patch meshed in its **own parameter domain**.
///
/// A lobe face is one closed loop: along the first rim, then back along the second, and every coedge
/// carries the `(angle, height)` its segment runs over. So the face is the set
/// `{ (θ, h) : h_low(θ) ≤ h ≤ h_high(θ) }`, and the mesh is a grid over it — no rim has to be paired
/// with another rim, which is the question that could not be answered from 3D. Two faces of one lobe
/// read the same loop, so they build the same grid and the same boundary chords.
#[allow(clippy::needless_range_loop)] // the grid is written by row and column, not read in order
pub(super) fn cylinder_domain_strip(
    body: &Body,
    face: &cadio_model::Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    sense: Sense,
) -> Option<Vec<Triangle>> {
    let axis = axis.normalized()?;
    let origin_vector = Vector3::from(origin);
    // The frame the face's pcurves are written in: a grid read in one basis and rims stated in another
    // would put the same band in two places (`CurveDef::basis`).
    let (right, up) = cadio_model::CurveDef::basis(axis);
    let place = |angle: f64, height: f64| -> Point3 {
        let point = origin_vector
            + right * (radius * angle.cos())
            + up * (radius * angle.sin())
            + axis * height;
        Point3::new(point.x, point.y, point.z)
    };
    // The rims, each walked in its own direction with the parameter pair its coedge records.
    // `pcurve_at` reads the rim the way the coedge runs, so the vertex beside it has to be read the same
    // way: taking `vertices[0]` unconditionally would pair a reversed coedge's first parameter with the
    // forward end of the edge it is walking backwards.
    let ends = |coedge: &cadio_model::Coedge, edge: &cadio_model::Edge| match coedge.sense {
        Sense::Forward => (edge.vertices[0], edge.vertices[1]),
        Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
    };
    let mut rims: Vec<Vec<(Point3, (f64, f64))>> = Vec::new();
    for loop_ in &face.loops {
        let mut walked: Vec<(Point3, (f64, f64))> = Vec::new();
        for coedge in &loop_.coedges {
            let edge = body.edge(coedge.edge)?;
            let (start, _) = ends(coedge, edge);
            let pair = coedge.pcurve_at(0.0)?;
            let point = body.vertex(start)?.point;
            walked.push((point, (pair.x, pair.y)));
        }
        if let Some(coedge) = loop_.coedges.last() {
            let edge = body.edge(coedge.edge)?;
            let (_, end) = ends(coedge, edge);
            let pair = coedge.pcurve_at(1.0)?;
            let point = body.vertex(end)?.point;
            walked.push((point, (pair.x, pair.y)));
        }
        rims.push(walked);
    }
    if tracing::enabled!(tracing::Level::TRACE) {
        let coedges: usize = face.loops.iter().map(|loop_| loop_.coedges.len()).sum();
        let walked: Vec<usize> = rims.iter().map(Vec::len).collect();
        let uv_head = rims
            .first()
            .map(|rim| rim.iter().map(|(_, uv)| uv.0).take(3).collect::<Vec<f64>>());
        tracing::trace!(
            loops = face.loops.len(),
            coedges,
            ?walked,
            ?uv_head,
            "strip_domain"
        );
    }
    // This grid joins coedge vertices by straight `(angle, height)` chords. Any curved rim
    // (`Nurbs`, `Circle`, or `Ellipse`) needs its cached interior samples shared with adjacent
    // faces (handled by `trimmed_parameter_surface`).
    for loop_ in &face.loops {
        for c in &loop_.coedges {
            if matches!(
                body.curve(body.edge(c.edge)?.curve)?,
                CurveDef::Nurbs(_) | CurveDef::Circle { .. } | CurveDef::Ellipse { .. }
            ) {
                return None;
            }
        }
    }
    // A face states its two rims as two loops, or as one loop whose `split` says where the second rim
    // starts. Both are read here, so a band bounded by two closed rims is meshed the same way a lobe
    // bounded by the two halves of one crossing curve is.
    let (first, second) = match rims.as_slice() {
        [one, two] => (one.clone(), two.clone()),
        [only] => {
            // The loop says where it turns: the coedge index at which it starts running back along the
            // other rim. Guessing the turn from the points was wrong for one of the two cylinders — its
            // farthest point sits mid-arc, not at the crossing — which is why the topology carries the
            // index.
            let ring = face.loops.first()?;
            let turn = ring.split?;
            if turn == 0 || turn + 1 >= only.len() {
                return None;
            }
            (only[..=turn].to_vec(), only[turn..].to_vec())
        }
        _ => return None,
    };
    let walked = first.len() + second.len();
    if walked < 6 {
        return None;
    }
    // Both rims as (angle, height) graphs, with the angles made monotone.
    let graph = |rim: &[(Point3, (f64, f64))]| -> Option<Vec<(f64, f64)>> {
        let mut read: Vec<(f64, f64)> = rim.iter().map(|(_, uv)| *uv).collect();
        for index in 1..read.len() {
            while read[index].0 - read[index - 1].0 > std::f64::consts::PI {
                read[index].0 -= std::f64::consts::TAU;
            }
            while read[index].0 - read[index - 1].0 < -std::f64::consts::PI {
                read[index].0 += std::f64::consts::TAU;
            }
        }
        Some(read)
    };
    let mut one = graph(&first)?;
    let mut two = graph(&second)?;
    if one.len() < 2 || two.len() < 2 {
        return None;
    }
    // Both rims are brought into the same turn of the circle before one grid is taken from them: each
    // rim is read from its own crossing, so their angles can differ by whole turns.
    one.sort_by(|a, b| a.0.total_cmp(&b.0));
    two.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mid = |read: &[(f64, f64)]| read[read.len() / 2].0;
    let shift = std::f64::consts::TAU * ((mid(&one) - mid(&two)) / std::f64::consts::TAU).round();
    for entry in &mut two {
        entry.0 += shift;
    }
    // One grid for both rims: every angle either rim samples is on it, so a neighbouring face draws the
    // same boundary chords.
    let mut grid: Vec<f64> = one
        .iter()
        .chain(two.iter())
        .map(|(angle, _)| *angle)
        .collect();
    grid.sort_by(f64::total_cmp);
    grid.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
    if grid.len() < 2 {
        return None;
    }
    let at = |read: &[(f64, f64)], angle: f64| -> Option<f64> {
        let mut previous = read[0];
        for next in read.iter().skip(1) {
            if angle >= previous.0 && angle <= next.0 {
                let span = next.0 - previous.0;
                if span <= 1e-12 {
                    return Some(previous.1);
                }
                let fraction = (angle - previous.0) / span;
                return Some(previous.1 + (next.1 - previous.1) * fraction);
            }
            previous = *next;
        }
        // Outside the rim's own range the height is taken from the nearest end: the domain has no width
        // there, and clamping keeps the grid rectangular without inventing material.
        if angle < read[0].0 {
            Some(read[0].1)
        } else {
            Some(read[read.len() - 1].1)
        }
    };
    one.sort_by(|a, b| a.0.total_cmp(&b.0));
    two.sort_by(|a, b| a.0.total_cmp(&b.0));
    const ROWS: usize = 4;
    let mut points = vec![vec![Point3::new(0.0, 0.0, 0.0); grid.len()]; ROWS + 1];
    for (index, angle) in grid.iter().enumerate() {
        let (left, right) = (at(&one, *angle)?, at(&two, *angle)?);
        let (low, high) = if left <= right {
            (left, right)
        } else {
            (right, left)
        };
        for row in 0..=ROWS {
            let height = low + (high - low) * (row as f64 / ROWS as f64);
            points[row][index] = place(*angle, height);
        }
    }
    if tracing::enabled!(tracing::Level::TRACE) {
        let h = |read: &[(f64, f64)]| {
            (
                read.iter().map(|p| p.1).fold(f64::INFINITY, f64::min),
                read.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max),
            )
        };
        tracing::trace!(
            angles = grid.len(),
            start = grid[0],
            end = grid[grid.len() - 1],
            one_h = ?h(&one),
            two_h = ?h(&two),
            walked,
            "strip_domain_grid",
        );
    }
    let mut triangles = Vec::with_capacity(grid.len() * ROWS * 2);
    for row in 0..ROWS {
        for index in 0..grid.len() - 1 {
            let (a, b) = (points[row][index], points[row][index + 1]);
            let (c, d) = (points[row + 1][index + 1], points[row + 1][index]);
            // At a crossing the band has no width, so the quad collapses to a triangle. Emitting that
            // triangle keeps each boundary chord used by the two faces that share it; skipping the quad
            // leaves chords used once and the shell open.
            let joined_start = a.distance(d) <= 1e-12;
            let joined_end = b.distance(c) <= 1e-12;
            if joined_start && joined_end {
                continue;
            }
            if joined_start {
                triangles.push(Triangle { a, b, c });
                continue;
            }
            if joined_end {
                triangles.push(Triangle { a, b: c, c: d });
                continue;
            }
            triangles.push(Triangle { a, b, c });
            triangles.push(Triangle { a, b: c, c: d });
        }
    }
    if triangles.is_empty() {
        return None;
    }
    let outward = |point: Point3| {
        let offset = Vector3::from(point) - origin_vector;
        (offset - axis * offset.dot(axis))
            .normalized()
            .unwrap_or(axis)
    };
    let agreement: f64 = triangles
        .iter()
        .map(|triangle| {
            let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
            let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
            ab.cross(ac).dot(outward(triangle.a))
        })
        .sum();
    if (agreement > 0.0) != (sense == Sense::Forward) {
        for triangle in &mut triangles {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
    }
    Some(triangles)
}

/// A cylindrical patch built from its own two rims, when they are chains of lines rather than circles.
///
/// The two rims are the patch's boundary, sampled once and shared with the face on the other cylinder;
/// the inside is the blend of them pushed onto **this** face's own surface. Two faces of one lobe
/// therefore share every boundary point and differ inside, which is what makes the lobe a solid rather
/// than one surface counted twice.
#[allow(clippy::needless_range_loop, clippy::too_many_arguments)] // the grid is written by row and column, not read in order
pub(super) fn cylinder_strip(
    body: &Body,
    face: &cadio_model::Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<Vec<Triangle>> {
    // A strip between two arcs is open at their common endpoints. Separate
    // complete rims (whether single-edge or multi-edge closed loops) must stitch
    // the last sample to the first on both loops. Leave those to the periodic
    // triangulator, which preserves shared nodes.
    let loop_is_closed = |ring: &cadio_model::Loop| -> bool {
        let (Some(first), Some(last)) = (ring.coedges.first(), ring.coedges.last()) else {
            return false;
        };
        let (Some(e0), Some(e1)) = (body.edge(first.edge), body.edge(last.edge)) else {
            return false;
        };
        let start = if first.sense == Sense::Forward {
            e0.vertices[0]
        } else {
            e0.vertices[1]
        };
        let end = if last.sense == Sense::Forward {
            e1.vertices[1]
        } else {
            e1.vertices[0]
        };
        start == end
    };
    if face.loops.len() == 2 && face.loops.iter().all(loop_is_closed) {
        return None;
    }
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.len() != 2 || rings[0].len() < 2 || rings[1].len() < 2 {
        return None;
    }
    let axis = axis.normalized()?;
    let origin_vector = Vector3::from(origin);
    // Both rims are walked from one crossing to the next by their own loop, so their points pair up by
    // index; reversing one of them would skew every quad across the patch.
    // A rim may carry the crossing point twice — the curve already had a sample there — and a repeated
    // point makes zero-length edges that no neighbour can pair.
    let dedupe = |ring: &Vec<Point3>| -> Vec<Point3> {
        let mut out: Vec<Point3> = Vec::new();
        for point in ring {
            if out
                .last()
                .is_none_or(|last: &Point3| last.distance(*point) > 1e-12)
            {
                out.push(*point);
            }
        }
        out
    };
    let low = dedupe(&rings[0]);
    let high = dedupe(&rings[1]);
    let (low, high) = (&low, &high);
    const ROWS: usize = 4;
    // Two arcs bound **two** regions, and which one is the face cannot be read off the rims: a face
    // whose pairing is wrong folds over itself, and a folded band is visible in its own normals — they
    // cancel. So both pairings are built and the one whose normals agree is kept, answering the
    // orientation question directly from the band itself.
    let build = |mirrored: bool| -> (Vec<Triangle>, f64) {
        let count = low.len().min(high.len());
        if count < 2 {
            return (Vec::new(), 0.0);
        }
        let sample = |rim: &[Point3], index: usize| -> Point3 {
            let last = rim.len() - 1;
            let position = index as f64 * last as f64 / (count - 1).max(1) as f64;
            let below = position.floor() as usize;
            let above = (below + 1).min(last);
            let fraction = position - below as f64;
            let point = Vector3::from(rim[below])
                + (Vector3::from(rim[above]) - Vector3::from(rim[below])) * fraction;
            Point3::new(point.x, point.y, point.z)
        };
        let mut points = vec![vec![Point3::new(0.0, 0.0, 0.0); count]; ROWS + 1];
        for index in 0..count {
            let other = if mirrored { count - 1 - index } else { index };
            let (from, to) = (sample(low, index), sample(high, other));
            points[0][index] = from;
            points[ROWS][index] = to;
            for row in 1..ROWS {
                let blend = Vector3::from(from)
                    + (Vector3::from(to) - Vector3::from(from)) * (row as f64 / ROWS as f64);
                let offset = blend - origin_vector;
                let across = offset - axis * offset.dot(axis);
                let Some(outward) = across.normalized() else {
                    points[row][index] = Point3::new(blend.x, blend.y, blend.z);
                    continue;
                };
                let pushed = blend + outward * (radius - across.length());
                points[row][index] = Point3::new(pushed.x, pushed.y, pushed.z);
            }
        }
        let mut triangles = Vec::with_capacity(count * ROWS * 2);
        for row in 0..ROWS {
            for index in 0..count - 1 {
                let (a, b) = (points[row][index], points[row][index + 1]);
                let (c, d) = (points[row + 1][index + 1], points[row + 1][index]);
                let joined_start = a.distance(d) <= 1e-12;
                let joined_end = b.distance(c) <= 1e-12;
                if joined_start && joined_end {
                    continue;
                }
                if joined_start {
                    triangles.push(Triangle { a, b, c });
                    continue;
                }
                if joined_end {
                    triangles.push(Triangle { a, b: c, c: d });
                    continue;
                }
                triangles.push(Triangle { a, b, c });
                triangles.push(Triangle { a, b: c, c: d });
            }
        }
        let agreement: f64 = triangles
            .iter()
            .map(|triangle| {
                let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
                let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
                let outward = Vector3::from(triangle.a) - origin_vector;
                let outward = (outward - axis * outward.dot(axis))
                    .normalized()
                    .unwrap_or(axis);
                ab.cross(ac).dot(outward)
            })
            .sum();
        (triangles, agreement)
    };
    let (paired, mirrored_agreement) = build(false);
    let (crossed, aligned_agreement) = build(true);
    let mut triangles = if aligned_agreement.abs() > mirrored_agreement.abs() {
        crossed
    } else {
        paired
    };
    if triangles.is_empty() {
        return None;
    }
    let outward = |point: Point3| {
        let offset = Vector3::from(point) - origin_vector;
        (offset - axis * offset.dot(axis))
            .normalized()
            .unwrap_or(axis)
    };
    let agreement: f64 = triangles
        .iter()
        .map(|triangle| {
            let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
            let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
            ab.cross(ac).dot(outward(triangle.a))
        })
        .sum();
    if tracing::enabled!(tracing::Level::TRACE) {
        let area: f64 = triangles
            .iter()
            .map(|triangle| {
                let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
                let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
                0.5 * ab.cross(ac).length()
            })
            .sum();
        tracing::trace!(
            low_mid = ?low[low.len() / 2],
            high_mid = ?high[high.len() / 2],
            low_quarter = ?low[low.len() / 4],
            high_quarter = ?high[high.len() / 4],
            area,
            radius,
            ?origin,
            ?axis,
            triangles = triangles.len(),
            "assemble_strip",
        );
    }
    if (agreement > 0.0) != (sense == Sense::Forward) {
        for triangle in &mut triangles {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
    }
    Some(triangles)
}
