use super::*;

/// The parameter box a face of a closed-parameter surface covers: the face's own when it states
/// one, and the whole period of the surface when it does not.
///
/// A torus is bounded geometry — the whole ring is the piece a face can carry without being told
/// which piece — so an unstated domain is read as the whole surface rather than refused. A
/// revolution's `v` is its generator's own parameter, whose only stated range is `[0, 1]`.
pub(crate) fn offset_mesh(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    sense: Sense,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let domain = stated_domain(surface, face);
    if !face.loops.is_empty() {
        let edge_cache = discretize_edges_for(
            body,
            face.loops
                .iter()
                .flat_map(|loop_| loop_.coedges.iter().map(|c| c.edge)),
            tolerance,
        );
        if let Some(trimmed) = trimmed_parameter_surface(
            body,
            face,
            surface,
            domain,
            sense,
            &edge_cache,
            tolerance,
            false,
        )? {
            return Ok(trimmed);
        }
    }
    Ok(parameter_grid(surface, domain, sense, tolerance))
}

pub(crate) fn stated_domain(surface: &SurfaceDef, face: &Face) -> cadio_model::Domain {
    if let Some(domain) = face.domain {
        return domain;
    }
    match surface {
        SurfaceDef::Offset { base, .. } => stated_domain(base, face),
        SurfaceDef::Nurbs(patch) => {
            let ([u0, u1], [v0, v1]) = patch.domain();
            cadio_model::Domain::new(u0, u1, v0, v1)
        }
        _ => {
            let (period_u, period_v) = crate::surface_eval::SurfaceEval::period(surface);
            cadio_model::Domain::new(
                0.0,
                period_u.unwrap_or(std::f64::consts::TAU),
                0.0,
                period_v.unwrap_or(1.0),
            )
        }
    }
}

/// A surface meshed on its own `(u, v)` grid.
///
/// A direction whose domain is exactly one period has no boundary there: its samples wrap, so the
/// seam is not a rim and the mesh closes across it. The step count follows the domain's own extent,
/// so the same surface meshes the same way whichever face of it is asked for.
pub(super) fn parameter_grid(
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    tolerance: Tolerance,
) -> Vec<Triangle> {
    let extent = domain_extent(surface, domain);
    let (steps_u, steps_v) = match surface {
        SurfaceDef::Torus {
            major_radius,
            minor_radius,
            ..
        } => {
            let tau = std::f64::consts::TAU;
            let patch_s = patch_steps_of(extent, tolerance);
            let su = (((steps_for(major_radius.abs() + minor_radius.abs(), tolerance) as f64)
                * (domain.u1 - domain.u0).abs()
                / tau)
                .ceil() as usize)
                .max(patch_s);
            let sv = (((steps_for(*minor_radius, tolerance) as f64) * (domain.v1 - domain.v0).abs()
                / tau)
                .ceil() as usize)
                .max(patch_s);
            (su.clamp(8, 96), sv.clamp(8, 48))
        }
        _ => {
            let s = patch_steps_of(extent, tolerance).clamp(4, 64);
            (s, s)
        }
    };
    // A cell with no area is nothing at all; the floor is a length to the fourth so that a
    // millimetre-scale ring and a metre-scale one lose exactly the cells they should.
    let floor = 1e-18 * extent * extent;
    let (period_u, period_v) = crate::surface_eval::SurfaceEval::period(surface);
    let closes = |period: Option<f64>, low: f64, high: f64| {
        period.is_some_and(|period| {
            period > 0.0 && (high - low - period).abs() <= 1e-9 * period.abs().max(1.0)
        })
    };
    let closed_u = closes(period_u, domain.u0, domain.u1);
    let closed_v = closes(period_v, domain.v0, domain.v1);
    let positions = |closed: bool, low: f64, high: f64, steps: usize| -> Vec<f64> {
        if closed {
            uniform_positions([low, high], steps)
        } else {
            (0..=steps)
                .map(|step| low + (high - low) * step as f64 / steps as f64)
                .collect()
        }
    };
    let us = positions(closed_u, domain.u0, domain.u1, steps_u);
    let vs = positions(closed_v, domain.v0, domain.v1, steps_v);
    let (columns, rows) = (us.len(), vs.len());
    if columns < 2 || rows < 2 {
        return Vec::new();
    }
    let mut grid = Vec::with_capacity(columns * rows);
    for u in &us {
        for v in &vs {
            grid.push(crate::surface_eval::SurfaceEval::eval(surface, *u, *v).point);
        }
    }
    let at = |i: usize, j: usize| grid[(i % columns) * rows + (j % rows)];
    let step_u = (domain.u1 - domain.u0) / if closed_u { columns } else { columns - 1 } as f64;
    let step_v = (domain.v1 - domain.v0) / if closed_v { rows } else { rows - 1 } as f64;

    let last_i = if closed_u { columns } else { columns - 1 };
    let last_j = if closed_v { rows } else { rows - 1 };
    let mut triangles = Vec::with_capacity(last_i * last_j * 2);
    for i in 0..last_i {
        for j in 0..last_j {
            let corners = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            // The reference is the **cell's** own normal, not one normal for the whole face: a
            // torus's normal turns a whole turn as its tube is walked, so a single one would flip
            // half the ring inside out and its mesh would weigh nothing.
            let mut facing = crate::surface_eval::SurfaceEval::eval(
                surface,
                domain.u0 + (i as f64 + 0.5) * step_u,
                domain.v0 + (j as f64 + 0.5) * step_v,
            )
            .normal;
            if facing == Vector3::ZERO {
                facing = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
            }
            if sense == Sense::Reversed {
                facing = facing * -1.0;
            }
            for (a, b, c) in [
                (corners[0], corners[1], corners[2]),
                (corners[0], corners[2], corners[3]),
            ] {
                // A cell with no area is nothing at all, which is what a pole's own ring states.
                if (b - a).cross(c - a).length() > floor {
                    triangles.push(oriented(a, b, c, facing));
                }
            }
        }
    }
    triangles
}

/// The diagonal of the box the surface's own samples over `domain` span.
pub(super) fn domain_extent(surface: &SurfaceDef, domain: cadio_model::Domain) -> f64 {
    let mut low = Point3::new(f64::MAX, f64::MAX, f64::MAX);
    let mut high = Point3::new(f64::MIN, f64::MIN, f64::MIN);
    for i in 0..=4 {
        let u = domain.u0 + (domain.u1 - domain.u0) * i as f64 / 4.0;
        for j in 0..=4 {
            let v = domain.v0 + (domain.v1 - domain.v0) * j as f64 / 4.0;
            let point = crate::surface_eval::SurfaceEval::eval(surface, u, v).point;
            low = Point3::new(low.x.min(point.x), low.y.min(point.y), low.z.min(point.z));
            high = Point3::new(
                high.x.max(point.x),
                high.y.max(point.y),
                high.z.max(point.z),
            );
        }
    }
    if low.x > high.x {
        return 1.0;
    }
    low.distance(high)
}

/// The points an elliptical arc is sampled at, on the ellipse's own axes.
///
/// The count comes from the larger semi-axis, so a long thin ellipse is sampled finely enough
/// along its flat ends, and every face that uses the same curve produces the same points.
pub(super) fn ellipse_points(curve: &CurveDef, tolerance: Tolerance) -> Vec<Point3> {
    let CurveDef::Ellipse {
        major, minor, span, ..
    } = *curve
    else {
        return Vec::new();
    };
    let sweep = span.abs();
    let steps = steps_for(major.abs().max(minor.abs()), tolerance);
    let count = (((steps as f64) * sweep / std::f64::consts::TAU).ceil() as usize).max(1);
    let whole = (sweep - std::f64::consts::TAU).abs() <= 1e-9;
    let samples = if whole { count } else { count + 1 };
    (0..samples)
        .map(|step| curve.point_at(step as f64 / count as f64))
        .collect()
}

/// How many steps a circle of this radius is sampled in, so a chord's sag stays inside the
/// tolerance.
pub(super) fn steps_for(radius: f64, tolerance: Tolerance) -> usize {
    let sag = tolerance.linear().max(1e-9);
    let radius = radius.abs().max(1e-9);
    let ratio = (1.0 - sag / radius).clamp(-1.0, 1.0);
    let angle = 2.0 * ratio.acos();
    if angle <= 1e-6 {
        return 512;
    }
    ((std::f64::consts::TAU / angle).ceil() as usize).clamp(8, 512)
}

/// One point of a circle, in the circle's own basis.
fn on_circle(centre: Point3, normal: Vector3, radius: f64, angle: f64) -> Point3 {
    let (u, v) = CurveDef::basis(normal);
    let (sin, cos) = angle.sin_cos();
    Point3::new(
        centre.x + radius * (cos * u.x + sin * v.x),
        centre.y + radius * (cos * u.y + sin * v.y),
        centre.z + radius * (cos * u.z + sin * v.z),
    )
}

/// The points of a circle curve, sampled the one way both a cap and a band use.
pub(super) fn circle_points(
    centre: Point3,
    normal: Vector3,
    radius: f64,
    start: f64,
    span: f64,
    tolerance: Tolerance,
) -> Vec<Point3> {
    let sweep = span.abs();
    let steps = steps_for(radius, tolerance);
    let count = (((steps as f64) * sweep / std::f64::consts::TAU).ceil() as usize).max(1);
    let direction = if span >= 0.0 { 1.0 } else { -1.0 };
    // A whole turn ends where it began, so the last sample is the first. A partial arc ends
    // somewhere else, and the faces on either side of it close against that end: the end is a
    // sample like the start, or the wall stops one step short of its own seam.
    let whole = (sweep - std::f64::consts::TAU).abs() <= 1e-9;
    let samples = if whole { count } else { count + 1 };
    (0..samples)
        .map(|step| {
            let angle = start + direction * sweep * (step as f64) / (count as f64);
            on_circle(centre, normal, radius, angle)
        })
        .collect()
}

/// Every loop of a face as a ring of points, outer first.
pub(crate) fn rings_of(
    body: &Body,
    face: &cadio_model::Face,
    tolerance: Tolerance,
) -> Vec<Vec<Point3>> {
    // A single face only needs its own edges. Sample them on cache misses.
    rings_of_cached(body, face, &BTreeMap::new(), tolerance)
}

/// Every loop of a face as a ring of points, outer first, consuming Stage 1 cached edge polylines.
pub(super) fn rings_of_cached(
    body: &Body,
    face: &cadio_model::Face,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Vec<Vec<Point3>> {
    // The outer boundary first, then the holes: the triangulator treats the first ring as the region. The
    // ordering is stable, so a face that states no holes reads exactly as it did.
    let mut loops: Vec<&cadio_model::Loop> = face.loops.iter().collect();
    loops.sort_by_key(|loop_| loop_.internal);
    loops
        .into_iter()
        .map(|loop_| ring_of_loop_cached(body, loop_, edge_cache, tolerance))
        .filter(|ring| ring.len() >= 3)
        .collect()
}

/// One loop as a ring of points.
pub(crate) fn ring_of_loop(
    body: &Body,
    loop_: &cadio_model::Loop,
    tolerance: Tolerance,
) -> Vec<Point3> {
    let edge_cache = discretize_edges_for(body, loop_.coedges.iter().map(|c| c.edge), tolerance);
    ring_of_loop_cached(body, loop_, &edge_cache, tolerance)
}

/// One loop as a ring of points, consuming Stage 1 cached edge polylines forward or reversed.
pub(super) fn ring_of_loop_cached(
    body: &Body,
    loop_: &cadio_model::Loop,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Vec<Point3> {
    ring_of_chain_cached(body, &loop_.coedges, edge_cache, tolerance)
}

/// Both whole loops and the two rims left by opening a seam consume
/// the same samples, including the final corner at closure.
pub(super) fn ring_of_chain_cached<'a>(
    body: &Body,
    coedges: impl IntoIterator<Item = &'a cadio_model::Coedge>,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Vec<Point3> {
    let mut points = Vec::new();
    for coedge in coedges {
        if let Some(sampled) = edge_cache.get(&coedge.edge) {
            match coedge.sense {
                Sense::Forward => {
                    for point in sampled {
                        push_new(&mut points, *point, tolerance);
                    }
                }
                Sense::Reversed => {
                    for point in sampled.iter().rev() {
                        push_new(&mut points, *point, tolerance);
                    }
                }
            }
            continue;
        }
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        if let Some(mut sampled) = discretize_edge(body, edge, tolerance) {
            if coedge.sense == Sense::Reversed {
                sampled.reverse();
            }
            for point in sampled {
                push_new(&mut points, point, tolerance);
            }
        }
    }
    // A closed ring does not repeat where it started. The last edge ends at a corner computed
    // from a different angle than the first one started from, so they meet to the tolerance and
    // not to the last bit.
    let closes = match (points.first(), points.last()) {
        (Some(first), Some(last)) => {
            (Vector3::from(*first) - Vector3::from(*last)).length() <= tolerance.linear()
        }
        _ => false,
    };
    if points.len() > 2 && closes {
        points.pop();
    }
    points
}

/// Drop the samples that stand on the chord between their neighbours.
///
/// A curve this build fits — the crossing of two surfaces, a straight run stated as a spline —
/// carries points that the chord already states, and a ring made of them is a polygon with a
/// thousand nearly-collinear corners: ear clipping then clips across them, and the chord it draws
/// on the rim is not the chord the face across the rim draws. The simplification is a property of
/// the curve's own samples, so both faces of one rim apply exactly the same one.
pub(super) fn simplify_chords(sampled: &mut Vec<Point3>, tolerance: Tolerance) {
    if sampled.len() < 3 {
        return;
    }
    let admitted = tolerance.linear() * 0.1;
    let mut kept: Vec<Point3> = Vec::with_capacity(sampled.len());
    kept.push(sampled[0]);
    for index in 1..sampled.len() - 1 {
        let (previous, point, next) = (kept[kept.len() - 1], sampled[index], sampled[index + 1]);
        let span = Vector3::from(next) - Vector3::from(previous);
        let offset = Vector3::from(point) - Vector3::from(previous);
        let length = span.length();
        let distance = if length <= f64::MIN_POSITIVE {
            offset.length()
        } else {
            (offset - span * (offset.dot(span) / (length * length))).length()
        };
        if distance > admitted {
            kept.push(point);
        }
    }
    kept.push(sampled[sampled.len() - 1]);
    *sampled = kept;
}

/// Put an arc's own corners on the vertices its edge states.
///
/// A curve sampled from its own parameters ends within a rounding of its corner, and the face across
/// the rim draws the same arc from the same edge — but the two faces' rings may keep different ends of
/// the two arcs meeting there, and a corner one part in `1e9` apart is an open edge in the mesh. The
/// vertex is the corner both faces share, so both rings end exactly there.
pub(super) fn snap_corners(edge: &cadio_model::Edge, sampled: &mut [Point3], body: &Body) {
    // Mesh resolution controls chords, not vertex identity. Each
    // incident edge shares the endpoint certified by the model.
    if edge.vertices[0] == edge.vertices[1] {
        // A closed rim that meets a seam edge at its single topological vertex must share that
        // exact vertex coordinate so the seam and rim do not split apart at the 1e-9 boundary.
        if let Some(vertex) = body.vertex(edge.vertices[0]) {
            if let Some(start) = sampled.first_mut()
                && start.distance(vertex.point) <= vertex.tolerance.linear()
            {
                *start = vertex.point;
            }
            if sampled.len() > 1
                && let Some(end) = sampled.last_mut()
                && end.distance(vertex.point) <= vertex.tolerance.linear()
            {
                *end = vertex.point;
            }
        }
        return;
    }
    let ends = edge.vertices.map(|id| body.vertex(id));
    if let [Some(first), Some(last)] = ends {
        let chord = first.point.distance(last.point);
        let snap_tol_first = first
            .tolerance
            .linear()
            .max(edge.tolerance.linear())
            .max(body.tolerance.linear())
            .max(1e-2 * chord);
        let snap_tol_last = last
            .tolerance
            .linear()
            .max(edge.tolerance.linear())
            .max(body.tolerance.linear())
            .max(1e-2 * chord);
        if let Some(start) = sampled.first_mut() {
            let d_first = start.distance(first.point);
            let d_last = start.distance(last.point);
            if d_first <= snap_tol_first && d_first < d_last {
                *start = first.point;
            }
        }
        if let Some(end) = sampled.last_mut() {
            let d_last = end.distance(last.point);
            let d_first = end.distance(first.point);
            if d_last <= snap_tol_last && d_last < d_first {
                *end = last.point;
            }
        }
    }
}

/// Append a point unless it is already the last one.
pub(super) fn push_new(points: &mut Vec<Point3>, point: Point3, tolerance: Tolerance) {
    // Two arc ends that meet at a corner are computed from different arguments and differ in the
    // last bits; a ring that keeps both draws a sliver whose corners are one point to the mesh.
    let close = points
        .last()
        .map(|last| (Vector3::from(*last) - Vector3::from(point)).length() <= tolerance.linear())
        .unwrap_or(false);
    if !close {
        points.push(point);
    }
}

/// A straight connection between two circular rims cannot represent a
/// curved side trim, whether it belongs to the outer wire or a hole.
pub(super) fn has_spline_trim(body: &Body, face: &cadio_model::Face) -> bool {
    face.loops.iter().flat_map(|l| &l.coedges).any(|c| {
        matches!(
            body.edge(c.edge).and_then(|e| body.curve(e.curve)),
            Some(CurveDef::Nurbs(_))
        )
    })
}

/// The two rings a cylinder or cone face runs between.
pub(super) fn band_rings(
    body: &Body,
    face: &cadio_model::Face,
    axis: Vector3,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<(Vec<Point3>, Vec<Point3>, bool)> {
    // A face with internal holes cannot be represented by a simple two-ring band.
    if face.loops.iter().any(|loop_| loop_.internal) {
        return None;
    }
    // Each entry carries the rim, and how much of a full turn its arcs have added up to.
    let mut rings: Vec<(f64, Vec<Point3>, f64)> = Vec::new();
    let mut line_edges: Vec<(EntityId, Point3, Point3)> = Vec::new();
    let mut edge_uses: BTreeMap<EntityId, usize> = BTreeMap::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            *edge_uses.entry(coedge.edge).or_insert(0) += 1;
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            // The rim's own centre, and its own sampling: a slanted cut leaves an ellipse, and
            // the ring still has one point per parameter, so the band stays untwisted.
            let (centre, sweep_arc) = match curve {
                CurveDef::Circle { centre, span, .. } => (*centre, span.abs()),
                CurveDef::Ellipse { centre, span, .. } => (*centre, span.abs()),
                CurveDef::Line { .. } => {
                    let (Some(v0), Some(v1)) =
                        (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
                    else {
                        return None;
                    };
                    line_edges.push((edge.id, v0.point, v1.point));
                    continue;
                }
                // A curved seam or spline side edge needs the general trimmed surface tessellator.
                CurveDef::CylinderSeam { .. } | CurveDef::Nurbs(_) => return None,
            };
            let mut points = edge_cache
                .get(&edge.id)
                .cloned()
                .or_else(|| discretize_edge(body, edge, tolerance))
                .unwrap_or_default();
            if coedge.sense == Sense::Reversed {
                points.reverse();
            }
            // Measured along the face's own axis, not along each rim circle's normal: a
            // cylinder face's two rims carry opposite circle normals, and projecting on
            // those would put both rims at the same end of the axis.
            let along =
                Vector3::from(centre).dot(axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)));
            // A rim drawn as several arcs is **one** rim: the arcs at one height are appended to each
            // other, so a wall whose rims are quarter circles is a wall and not a quarter of one.
            if let Some((_, existing, sweep_total)) = rings
                .iter_mut()
                .find(|(height, _, _)| (*height - along).abs() < 1e-9)
            {
                // A wire may start midway along a rim. Its last arc then
                // precedes the first one. Never bridge disconnected arcs.
                if existing.last()?.distance(*points.first()?) > tolerance.linear() {
                    if points.last()?.distance(*existing.first()?) > tolerance.linear() {
                        return None;
                    }
                    std::mem::swap(existing, &mut points);
                }
                for point in points {
                    if existing
                        .last()
                        .is_none_or(|last: &Point3| last.distance(point) > tolerance.linear())
                        && existing
                            .first()
                            .is_none_or(|first| first.distance(point) > tolerance.linear())
                    {
                        existing.push(point);
                    }
                }
                *sweep_total += sweep_arc;
                continue;
            }
            rings.push((along, points, sweep_arc));
        }
    }
    rings.sort_by(|left, right| left.0.total_cmp(&right.0));
    if rings.len() != 2 {
        return None;
    }
    let (_, mut high, high_sweep) = rings.pop()?;
    let (_, mut low, low_sweep) = rings.pop()?;
    let whole_turn = |sweep: f64| (sweep - std::f64::consts::TAU).abs() <= 1e-6;
    let closed = whole_turn(high_sweep) && whole_turn(low_sweep);
    // Reject bands whose side generator lines are subdivided by intermediate vertices (e.g. a
    // cooling fin or step meeting the side of a cylinder): `band()` emits one straight chord from
    // `low` to `high` and would skip the intermediate vertex, creating a T-junction crack.
    let end_tol = tolerance.linear().max(1e-7);
    if closed {
        let on_rings = |p: Point3| {
            low.iter().any(|q| q.distance(p) <= end_tol)
                || high.iter().any(|q| q.distance(p) <= end_tol)
        };
        for &(eid, p0, p1) in &line_edges {
            if edge_uses.get(&eid).copied().unwrap_or(0) != 2 || !on_rings(p0) || !on_rings(p1) {
                return None;
            }
        }
    } else {
        let (&l0, &l1, &h0, &h1) = (low.first()?, low.last()?, high.first()?, high.last()?);
        let at_corner = |p: Point3| {
            p.distance(l0) <= end_tol
                || p.distance(l1) <= end_tol
                || p.distance(h0) <= end_tol
                || p.distance(h1) <= end_tol
        };
        for &(_, p0, p1) in &line_edges {
            if !at_corner(p0) || !at_corner(p1) {
                return None;
            }
        }
    }
    if closed {
        // Both rims must run the same way round the axis, or the band they make is a twist that
        // still closes and still has the right counts, and encloses the wrong volume. An open
        // arc has no way round: its two rims are paired point for point by their own sampling.
        orient_ring(&mut low, axis);
        orient_ring(&mut high, axis);
        // Match across generators. On oblique cuts a shorter axial
        // distance can put the spatially nearest point on the far
        // side of the cylinder, twisting a closed strip by half a turn.
        if let Some(start) = low.first().copied()
            && let Some((offset, _)) = high.iter().enumerate().min_by(|(_, one), (_, other)| {
                let across = |p: Point3| axis.cross(p - start).length();
                across(**one).total_cmp(&across(**other))
            })
        {
            high.rotate_left(offset);
        }
    } else if let (Some(&l0), Some(&l1), Some(&h0), Some(&h1)) =
        (low.first(), low.last(), high.first(), high.last())
        && l0.distance(h0) + l1.distance(h1) > l0.distance(h1) + l1.distance(h0)
    {
        high.reverse();
    }
    Some((low, high, closed))
}

/// Whether a ring runs counter-clockwise about an axis, and reversing it when it does not.
fn orient_ring(ring: &mut [Point3], axis: Vector3) {
    let centre = ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
        sum + Vector3::from(*point)
    }) * (1.0 / ring.len() as f64);
    let mut total = 0.0;
    for index in 0..ring.len() {
        let a = Vector3::from(ring[index]) - centre;
        let b = Vector3::from(ring[(index + 1) % ring.len()]) - centre;
        total += a.cross(b).dot(axis);
    }
    if total < 0.0 {
        ring.reverse();
    }
}

/// Stitch both sampled rims in parameter order. Rounding a step count at
/// either end of an arc can give the two sides different numbers of chords.
pub(super) fn band(
    low: &[Point3],
    high: &[Point3],
    origin: Point3,
    axis: Vector3,
    sense: Sense,
    closed: bool,
) -> Vec<Triangle> {
    if low.len() < 3 || high.len() < 3 {
        return Vec::new();
    }
    let axis = axis.normalized().unwrap_or(Vector3::new(0., 0., 1.));
    let n = low.len() - usize::from(!closed);
    let m = high.len() - usize::from(!closed);
    let (mut i, mut j) = (0, 0);
    let mut triangles = Vec::with_capacity(n + m);
    let mut agreement = 0.;
    while i < n || j < m {
        let a = low[i % low.len()];
        let c = high[j % high.len()];
        let b = if (i + 1) * m < (j + 1) * n {
            i += 1;
            low[i % low.len()]
        } else {
            j += 1;
            high[j % high.len()]
        };
        let t = Triangle { a, b, c };
        // Two rims meeting at a shared corner vertex (a 3-sided wedge band) produce a degenerate
        // pinch triangle on the first/last step; emitting it would duplicate the adjacent rim edge.
        if a == b || b == c || c == a {
            continue;
        }
        let offset = ((t.a - origin) + (t.b - origin) + (t.c - origin)) * (1. / 3.);
        agreement += t.area_vector().dot(offset - axis * offset.dot(axis));
        triangles.push(t);
    }
    if (agreement > 0.) != (sense == Sense::Forward) {
        for t in &mut triangles {
            std::mem::swap(&mut t.b, &mut t.c);
        }
    }
    triangles
}

/// Split any interior generator edge of a closed cylinder/cone `band` that happens to coincide
/// with an unrelated topological `Line` edge of `body` (e.g. a bore tangent to a planar wall).
///
/// Splitting an interior straight generator at its exact midpoint keeps the new vertex on the
/// exact ruled surface and prevents the cylinder's interior chord from aliasing the tangent edge.
pub(super) fn split_aliased_band_chords(
    body: &Body,
    face: &cadio_model::Face,
    triangles: &mut Vec<Triangle>,
) {
    let key_pt = |p: Point3| {
        (
            (p.x * 1e9).round() as i64,
            (p.y * 1e9).round() as i64,
            (p.z * 1e9).round() as i64,
        )
    };
    let key_edge = |a: Point3, b: Point3| {
        let (ka, kb) = (key_pt(a), key_pt(b));
        if ka < kb { (ka, kb) } else { (kb, ka) }
    };
    let face_edges: BTreeSet<EntityId> = face
        .loops
        .iter()
        .flat_map(|l| l.coedges.iter().map(|c| c.edge))
        .collect();
    let mut foreign_lines: BTreeSet<EdgeKey> = BTreeSet::new();
    for edge in &body.edges {
        if face_edges.contains(&edge.id) {
            continue;
        }
        if matches!(body.curve(edge.curve), Some(CurveDef::Line { .. }))
            && let (Some(v0), Some(v1)) =
                (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
        {
            foreign_lines.insert(key_edge(v0.point, v1.point));
        }
    }
    if foreign_lines.is_empty() {
        return;
    }
    let mut counts: BTreeMap<EdgeKey, usize> = BTreeMap::new();
    for t in triangles.iter() {
        for (a, b) in [(t.a, t.b), (t.b, t.c), (t.c, t.a)] {
            *counts.entry(key_edge(a, b)).or_default() += 1;
        }
    }
    let to_split: BTreeSet<EdgeKey> = counts
        .into_iter()
        .filter_map(|(k, c)| (c == 2 && foreign_lines.contains(&k)).then_some(k))
        .collect();
    if to_split.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(triangles.len() + to_split.len() * 2);
    for t in triangles.drain(..) {
        let corners = [t.a, t.b, t.c];
        let mut split_slot = None;
        for idx in 0..3 {
            if to_split.contains(&key_edge(corners[idx], corners[(idx + 1) % 3])) {
                split_slot = Some(idx);
                break;
            }
        }
        if let Some(idx) = split_slot {
            let a = corners[idx];
            let b = corners[(idx + 1) % 3];
            let c = corners[(idx + 2) % 3];
            let mid = Point3::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y), 0.5 * (a.z + b.z));
            out.push(Triangle { a, b: mid, c });
            out.push(Triangle { a: mid, b, c });
        } else {
            out.push(t);
        }
    }
    *triangles = out;
}

/// Conforming closed band tessellation for a `SurfaceDef::Extrusion` face bounded by two
/// constant-elevation closed rim loops (including NURBS intersection curves produced by booleans).
///
/// Consumes the exact shared Stage 1 `edge_cache` polylines via `ring_of_chain_cached` so the
/// extruded wall shares vertices bit-for-bit with its adjacent planar end caps, and orients the
/// strip directly against the surface's analytic normal.
pub(super) fn extrusion_band(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    unit: Vector3,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<Vec<Triangle>> {
    use crate::surface_eval::SurfaceEval;

    // Skip seam edges used twice on the same face; keep only rim coedges.
    let mut edge_uses: BTreeMap<EntityId, usize> = BTreeMap::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            *edge_uses.entry(coedge.edge).or_insert(0) += 1;
        }
    }

    let plane_tol = (tolerance.linear() * 16.0).max(1e-6);
    let mut buckets: Vec<(f64, Vec<&cadio_model::Coedge>)> = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if edge_uses.get(&coedge.edge).copied().unwrap_or(0) > 1 {
                continue;
            }
            let pts: Vec<Point3> = if let Some(cached) = edge_cache.get(&coedge.edge) {
                cached.clone()
            } else {
                let edge = body.edge(coedge.edge)?;
                discretize_edge(body, edge, tolerance)?
            };
            if pts.is_empty() {
                return None;
            }
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for p in &pts {
                let along = Vector3::from(*p).dot(unit);
                lo = lo.min(along);
                hi = hi.max(along);
            }
            if !lo.is_finite() || !hi.is_finite() || hi - lo > plane_tol {
                return None;
            }
            let mid_along = 0.5 * (lo + hi);
            if let Some((_, list)) = buckets
                .iter_mut()
                .find(|(h, _)| (*h - mid_along).abs() <= plane_tol)
            {
                list.push(coedge);
            } else {
                buckets.push((mid_along, vec![coedge]));
            }
        }
    }

    if buckets.len() != 2 {
        return None;
    }
    buckets.sort_by(|a, b| a.0.total_cmp(&b.0));
    if (buckets[1].0 - buckets[0].0).abs() <= plane_tol {
        return None;
    }

    let is_closed_chain = |coedges: &[&cadio_model::Coedge]| -> bool {
        if coedges.is_empty() {
            return false;
        }
        let mut first_start = None;
        let mut prev_end = None;
        for c in coedges {
            let Some(e) = body.edge(c.edge) else {
                return false;
            };
            let (s, end) = match c.sense {
                Sense::Forward => (e.vertices[0], e.vertices[1]),
                Sense::Reversed => (e.vertices[1], e.vertices[0]),
            };
            if first_start.is_none() {
                first_start = Some(s);
            }
            if let Some(pe) = prev_end
                && pe != s
            {
                return false;
            }
            prev_end = Some(end);
        }
        first_start.is_some() && first_start == prev_end
    };
    if !is_closed_chain(&buckets[0].1) || !is_closed_chain(&buckets[1].1) {
        return None;
    }

    let mut low = ring_of_chain_cached(body, buckets[0].1.iter().copied(), edge_cache, tolerance);
    let mut high = ring_of_chain_cached(body, buckets[1].1.iter().copied(), edge_cache, tolerance);
    if low.len() < 3 || high.len() < 3 {
        return None;
    }

    orient_ring(&mut low, unit);
    orient_ring(&mut high, unit);
    let mut triangles = stitch_rings_by_arc_length(&mut low, &mut high, unit)?;

    // Orient the whole strip once against the exact analytic surface normal times `face.sense`.
    let step = (triangles.len() / 8).max(1);
    let mut agreement = 0.0_f64;
    for t in triangles.iter().step_by(step) {
        let mid = Point3::new(
            (t.a.x + t.b.x + t.c.x) / 3.0,
            (t.a.y + t.b.y + t.c.y) / 3.0,
            (t.a.z + t.b.z + t.c.z) / 3.0,
        );
        if let Some(pr) = surface.closest_point(mid, None, tolerance.linear()) {
            let expected = surface.eval(pr.u, pr.v).normal * face.sense.sign();
            agreement += t.area_vector().dot(expected);
        }
    }
    if agreement < 0.0 {
        for t in &mut triangles {
            std::mem::swap(&mut t.b, &mut t.c);
        }
    }
    Some(triangles)
}

/// Stitch two CCW-oriented closed planar rims around an extrusion axis by advancing the zipper
/// along their shared normalized projected cross-section arc-length `s ∈ [0, 1]` rather than
/// proportional vertex indices. Preserves every input rim vertex verbatim for watertight cap seams
/// even when the two rims have heavily asymmetric sample distributions.
fn stitch_rings_by_arc_length(
    low: &mut [Point3],
    high: &mut [Point3],
    unit: Vector3,
) -> Option<Vec<Triangle>> {
    let n = low.len();
    let m = high.len();
    if n < 3 || m < 3 {
        return None;
    }

    // Align the seam start `(best_i, best_j)` to a cross-sectionally coincident pair so both
    // arc-length parameterizations begin at the same point on the generator.
    let stride = (n / 64).max(1);
    let mut best_i = 0usize;
    let mut best_j = 0usize;
    let mut best_dist = f64::INFINITY;
    for i in (0..n).step_by(stride) {
        let pi = low[i];
        for (j, &pj) in high.iter().enumerate() {
            let d = unit.cross(pj - pi).length();
            if d < best_dist {
                best_dist = d;
                best_i = i;
                best_j = j;
            }
        }
    }
    low.rotate_left(best_i);
    high.rotate_left(best_j);

    let normalized_arc_params = |ring: &[Point3]| -> Option<Vec<f64>> {
        let len = ring.len();
        let mut cum = Vec::with_capacity(len + 1);
        cum.push(0.0_f64);
        let mut total = 0.0_f64;
        for idx in 0..len {
            let delta = ring[(idx + 1) % len] - ring[idx];
            let planar = delta - unit * delta.dot(unit);
            total += planar.length();
            cum.push(total);
        }
        if !total.is_finite() || total <= f64::MIN_POSITIVE {
            return None;
        }
        for s in &mut cum {
            *s /= total;
        }
        if let Some(last) = cum.last_mut() {
            *last = 1.0;
        }
        Some(cum)
    };

    let s_low = normalized_arc_params(low)?;
    let s_high = normalized_arc_params(high)?;

    let (mut i, mut j) = (0usize, 0usize);
    let mut triangles = Vec::with_capacity(n + m);
    while i < n || j < m {
        let a = low[i % n];
        let c = high[j % m];
        let advance_low = if i == n {
            false
        } else if j == m {
            true
        } else {
            s_low[i + 1] <= s_high[j + 1]
        };
        let b = if advance_low {
            i += 1;
            low[i % n]
        } else {
            j += 1;
            high[j % m]
        };
        triangles.push(Triangle { a, b, c });
    }
    Some(triangles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stitch_rings_by_arc_length_stays_on_wall_for_asymmetric_rim_sampling() {
        // Radius-10 extruded cylinder with 512 uniform points on the bottom rim and 512 heavily
        // skewed points on the top rim (384 on the first semicircle, 128 on the second).
        let r = 10.0_f64;
        let h = 20.0_f64;
        let unit = Vector3::new(0.0, 0.0, 1.0);
        let mut low: Vec<Point3> = (0..512)
            .map(|k| {
                let a = std::f64::consts::TAU * (k as f64 / 512.0);
                Point3::new(r * a.cos(), r * a.sin(), 0.0)
            })
            .collect();
        let mut high: Vec<Point3> = Vec::with_capacity(512);
        for k in 0..384 {
            let a = std::f64::consts::PI * (k as f64 / 384.0);
            high.push(Point3::new(r * a.cos(), r * a.sin(), h));
        }
        for k in 0..128 {
            let a = std::f64::consts::PI + std::f64::consts::PI * (k as f64 / 128.0);
            high.push(Point3::new(r * a.cos(), r * a.sin(), h));
        }

        let tris = stitch_rings_by_arc_length(&mut low, &mut high, unit)
            .expect("arc-length zipper succeeds");
        assert_eq!(tris.len(), 1024);

        // Every triangle centroid must lie within 1e-2 of the radius-10 cylinder wall (index-ratio
        // zippering previously pulled centroids > 2.5 mm inside the wall).
        let mut max_radial_err = 0.0_f64;
        for t in &tris {
            let cx = (t.a.x + t.b.x + t.c.x) / 3.0;
            let cy = (t.a.y + t.b.y + t.c.y) / 3.0;
            let radial = cx.hypot(cy);
            max_radial_err = max_radial_err.max((radial - r).abs());
        }
        assert!(
            max_radial_err < 1e-2,
            "expected triangle centroids on radius-10 wall (< 1e-2), got {max_radial_err}"
        );

        // Close with bottom & top fan caps sharing the exact rim vertices and verify watertightness
        // and volume parity.
        let mut full = tris;
        let bot_c = Point3::new(0.0, 0.0, 0.0);
        let top_c = Point3::new(0.0, 0.0, h);
        for idx in 0..low.len() {
            full.push(Triangle {
                a: bot_c,
                b: low[(idx + 1) % low.len()],
                c: low[idx],
            });
        }
        for idx in 0..high.len() {
            full.push(Triangle {
                a: top_c,
                b: high[idx],
                c: high[(idx + 1) % high.len()],
            });
        }
        assert!(
            crate::tessellate::is_closed(&full),
            "asymmetric-rim stitched wall + caps must remain watertight"
        );
        let expected_vol = std::f64::consts::PI * r * r * h;
        let got_vol = crate::tessellate::mesh_volume(&full).abs();
        assert!(
            (got_vol - expected_vol).abs() / expected_vol < 1e-3,
            "mesh volume {got_vol} vs expected {expected_vol}"
        );
    }

    #[test]
    fn band_skips_degenerate_pinch_triangles_on_three_sided_wedge() {
        // Two open cylinder rims meeting at the same start vertex (3-sided cylinder wedge).
        // Emitting a pinch triangle `(p0, p1, p0)` duplicates `(p0, p1)` and breaks watertightness.
        let r = 2.0;
        let steps = 16usize;
        let mut low = Vec::with_capacity(steps + 1);
        let mut high = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let theta = 1.0 * (i as f64 / steps as f64);
            let (y, z) = (r * theta.cos(), r * theta.sin());
            low.push(Point3::new(0.0, y, z));
            high.push(Point3::new(5.0 * (i as f64 / steps as f64), y, z));
        }
        let tris = band(
            &low,
            &high,
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            Sense::Forward,
            false,
        );
        assert!(!tris.is_empty());
        let key = |p: Point3| {
            (
                (p.x * 1e9).round() as i64,
                (p.y * 1e9).round() as i64,
                (p.z * 1e9).round() as i64,
            )
        };
        let mut edge_counts: BTreeMap<_, usize> = BTreeMap::new();
        for t in &tris {
            assert!(
                t.a != t.b && t.b != t.c && t.c != t.a,
                "degenerate triangle"
            );
            let pts = [t.a, t.b, t.c];
            for k in 0..3 {
                let a = key(pts[k]);
                let b = key(pts[(k + 1) % 3]);
                *edge_counts
                    .entry(if a < b { (a, b) } else { (b, a) })
                    .or_default() += 1;
            }
        }
        assert!(
            edge_counts.values().all(|&c| c <= 2),
            "pinched wedge band must have zero non-manifold duplicate edges"
        );
    }
}
