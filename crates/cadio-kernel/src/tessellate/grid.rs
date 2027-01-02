use super::*;

/// Adaptive chordal and angular isoparametric discretizer for NURBS surfaces.
///
/// Representative u/v iso-curves are walked knot span by knot span and recursively subdivided at
/// the midpoint while the 3D chordal sag exceeds `tolerance.linear()` or the surface normal turns
/// by more than the angular bound. Flat spans therefore keep one chord, gently curved spans use
/// only the steps their own curvature asks for, and the total per direction stays bounded.
pub(super) struct ChordalPatchSampler {
    linear_tol: f64,
    angular_tol: f64,
    max_depth: usize,
}

/// Budget for ordinary midpoint refinement.
const MAX_PATCH_STEPS: usize = 64;
/// Keep the tensor grid bounded even for imported surfaces with many knot spans.
const MAX_SPAN_STEPS: usize = 1024;

/// Deepest per-span midpoint recursion. A curved span that would need more than this falls back
/// to the bounded uniform sampling below rather than growing without limit.
const MAX_PATCH_DEPTH: usize = 6;

/// Normal-turn floor for tessellation. `Tolerance::default().angular()` is a geometric
/// coincidence bound (1e-9), not a display deflection angle.
const MIN_TESSELLATION_ANGULAR_TOLERANCE: f64 = 0.05;

/// The angular bound tessellation should use for a linear tolerance.
///
/// A very tight linear tolerance keeps the old ~2.9 degree bound. A coarse display tolerance
/// relaxes the angular bound in step with the chord error, so a small circular profile is not
/// forced to the tight-angle step count when the chordal sag already permits fewer segments.
pub(super) fn tessellation_angular_tolerance(tolerance: Tolerance, linear_tol: f64) -> f64 {
    tolerance
        .angular()
        .max(MIN_TESSELLATION_ANGULAR_TOLERANCE)
        .max((linear_tol * 6.0).min(0.8))
        .min(std::f64::consts::PI)
}

impl ChordalPatchSampler {
    pub(super) fn new(tolerance: Tolerance) -> Self {
        let linear_tol = tolerance.linear().max(1e-12);
        Self {
            linear_tol,
            angular_tol: tessellation_angular_tolerance(tolerance, linear_tol),
            max_depth: MAX_PATCH_DEPTH,
        }
    }

    pub(super) fn iso_steps(&self, surface: &cadio_model::NurbsSurface) -> (usize, usize) {
        let steps_for = |along_u: bool| {
            let positions = self.positions(surface, along_u);
            let closed = crate::nurbs_intersect::closes_along(surface, along_u);
            if closed {
                positions.len()
            } else {
                positions.len().saturating_sub(1)
            }
            .max(2)
        };
        (steps_for(true), steps_for(false))
    }

    /// Parameter positions along one direction: the exact C0 knot breaks plus the midpoints the
    /// recursive sag/angle test asked for. When the adaptive count would exceed `MAX_PATCH_STEPS`,
    /// fall back to that many uniform intervals (plus the breaks) so a tight tolerance cannot
    /// explode a face.
    pub(super) fn positions(&self, surface: &cadio_model::NurbsSurface, along_u: bool) -> Vec<f64> {
        let ([u0, u1], [v0, v1]) = surface.domain();
        let (t0, t1, o0, o1) = if along_u {
            (u0, u1, v0, v1)
        } else {
            (v0, v1, u0, u1)
        };
        let (knots, degree, across) = if along_u {
            (&surface.knots_u, surface.degree_u, &surface.knots_v)
        } else {
            (&surface.knots_v, surface.degree_v, &surface.knots_u)
        };
        let closed = crate::nurbs_intersect::closes_along(surface, along_u);
        let mut breaks = vec![t0];
        breaks.extend(c0_interior_knots(knots, degree, [t0, t1]));
        breaks.push(t1);
        breaks.sort_by(f64::total_cmp);
        breaks.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);

        let fixed_samples = [o0, 0.5 * (o0 + o1), o1];
        let mut split_positions = Vec::new();
        let mut overflow = false;
        let mut curved = false;
        for span in breaks.windows(2) {
            let mut span_splits = Vec::new();
            for &fixed in &fixed_samples {
                let mut curve_splits = Vec::new();
                self.collect_subdivisions(
                    surface,
                    along_u,
                    span[0],
                    span[1],
                    fixed,
                    0,
                    &mut curve_splits,
                    &mut overflow,
                    &mut curved,
                );
                if overflow {
                    break;
                }
                span_splits.extend(curve_splits);
            }
            if overflow {
                break;
            }
            span_splits.sort_by(f64::total_cmp);
            span_splits.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
            split_positions.extend(span_splits);
            if breaks.len() - 1 + split_positions.len() > MAX_PATCH_STEPS {
                overflow = true;
                break;
            }
        }

        let mut positions = if overflow {
            uniform_positions([t0, t1], MAX_PATCH_STEPS)
        } else {
            split_positions
        };

        // A uniform grid can miss a complete turn between consecutive rows.
        // Keep rows inside curved spans. Extra knots on a straight generator
        // must not split just one side of a shared edge.
        if knots.len() > MAX_PATCH_STEPS / 2 {
            let spans = crate::nurbs::spans(knots, t0, t1);
            let steps = 2 * spans.len();
            if steps > MAX_PATCH_STEPS
                && fixed_samples.iter().any(|&fixed| {
                    let point = |t| {
                        let (u, v) = if along_u { (t, fixed) } else { (fixed, t) };
                        crate::nurbs::evaluate(surface, u, v).0
                    };
                    let (a, b) = (point(t0), point(t1));
                    spans
                        .iter()
                        .any(|&(t, _)| point_to_segment_distance(point(t), a, b) > self.linear_tol)
                })
            {
                // A long strip can afford a midpoint in every span when
                // the other direction fits the ordinary patch budget.
                // Two dense directions still share the same grid bound.
                let limit = if across.len() <= MAX_PATCH_STEPS {
                    2 * MAX_SPAN_STEPS
                } else {
                    MAX_SPAN_STEPS
                };
                // A knot cluster can leave a long curved span. Its midpoint
                // supplements the chordal samples, which still bound its error.
                if steps <= limit {
                    positions.extend(spans.iter().flat_map(|&(a, b)| [a, (a + b) * 0.5]));
                } else {
                    positions.extend(uniform_positions([t0, t1], limit));
                }
            }
        }

        // A knot can be the vertex between two coedges. The adjacent
        // strip keeps that vertex even when we exhaust the sampling budget.
        positions.extend(breaks);
        positions.sort_by(f64::total_cmp);
        let eps = 1e-12 * (t1 - t0).abs().max(1.);
        positions.dedup_by(|a, b| (*a - *b).abs() <= eps);
        if closed {
            positions.retain(|t| t1 - *t > eps);
            if positions.len() < 2 {
                positions = uniform_positions([t0, t1], 4);
            }
            return positions;
        }
        if positions.len() < 2 {
            positions = vec![t0, t1];
        }
        if curved && positions.len() == 2 {
            positions.insert(1, 0.5 * (t0 + t1));
        }
        positions
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_subdivisions(
        &self,
        surface: &cadio_model::NurbsSurface,
        along_u: bool,
        ta: f64,
        tb: f64,
        fixed: f64,
        depth: usize,
        splits: &mut Vec<f64>,
        overflow: &mut bool,
        curved: &mut bool,
    ) {
        if *overflow || depth >= self.max_depth {
            return;
        }
        let tm = 0.5 * (ta + tb);
        let eps = (tb - ta) * 1e-6;
        let eval = |t: f64| {
            if along_u {
                crate::nurbs::evaluate(surface, t, fixed)
            } else {
                crate::nurbs::evaluate(surface, fixed, t)
            }
        };
        let (pa, _, _) = eval(ta);
        let (pm, dum, dvm) = eval(tm);
        let (pb, _, _) = eval(tb);
        // Sample endpoint normals slightly inside `(ta, tb)` so C0 corner knots do not
        // pull an adjacent span's normal into a flat span.
        let (_, dua, dva) = eval(ta + eps);
        let (_, dub, dvb) = eval(tb - eps);

        let sag = point_to_segment_distance(pm, pa, pb);
        let angle = max_normal_turn((dua, dva), (dum, dvm), (dub, dvb));
        if sag > 1e-8 * (1.0 + pa.distance(pb)) || angle > 1e-6 {
            *curved = true;
        }
        if sag <= self.linear_tol && angle <= self.angular_tol {
            return;
        }
        splits.push(tm);
        if splits.len() > MAX_PATCH_STEPS {
            *overflow = true;
            return;
        }
        self.collect_subdivisions(
            surface,
            along_u,
            ta,
            tm,
            fixed,
            depth + 1,
            splits,
            overflow,
            curved,
        );
        self.collect_subdivisions(
            surface,
            along_u,
            tm,
            tb,
            fixed,
            depth + 1,
            splits,
            overflow,
            curved,
        );
    }

    pub(super) fn curve_steps(
        &self,
        surface: &cadio_model::NurbsSurface,
        along_u: bool,
        t0: f64,
        t1: f64,
        fixed: f64,
    ) -> usize {
        if (t1 - t0).abs() <= 1e-12 {
            return 2;
        }
        let (knots, degree) = if along_u {
            (&surface.knots_u, surface.degree_u)
        } else {
            (&surface.knots_v, surface.degree_v)
        };
        let mut breaks = vec![t0];
        breaks.extend(c0_interior_knots(knots, degree, [t0, t1]));
        breaks.push(t1);
        breaks.sort_by(f64::total_cmp);
        breaks.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);

        let mut total = 0usize;
        if breaks.len() == 2 {
            let t_mid = 0.5 * (t0 + t1);
            total += self.interval_steps(surface, along_u, t0, t_mid, fixed, 0);
            total += self.interval_steps(surface, along_u, t_mid, t1, fixed, 0);
        } else {
            for span in breaks.windows(2) {
                total += self.interval_steps(surface, along_u, span[0], span[1], fixed, 0);
            }
        }
        total.clamp(2, MAX_PATCH_STEPS)
    }

    fn interval_steps(
        &self,
        surface: &cadio_model::NurbsSurface,
        along_u: bool,
        ta: f64,
        tb: f64,
        fixed: f64,
        depth: usize,
    ) -> usize {
        if depth >= self.max_depth {
            return 1;
        }
        let tm = 0.5 * (ta + tb);
        let eps = (tb - ta) * 1e-6;
        let eval = |t: f64| {
            if along_u {
                crate::nurbs::evaluate(surface, t, fixed)
            } else {
                crate::nurbs::evaluate(surface, fixed, t)
            }
        };
        let (pa, _, _) = eval(ta);
        let (pm, dum, dvm) = eval(tm);
        let (pb, _, _) = eval(tb);
        // Sample endpoint normals slightly inside `(ta, tb)` so C0 corner knots do not
        // pull an adjacent span's normal into a flat span.
        let (_, dua, dva) = eval(ta + eps);
        let (_, dub, dvb) = eval(tb - eps);

        let sag = point_to_segment_distance(pm, pa, pb);
        let angle = max_normal_turn((dua, dva), (dum, dvm), (dub, dvb));
        if sag <= self.linear_tol && angle <= self.angular_tol {
            return 1;
        }
        self.interval_steps(surface, along_u, ta, tm, fixed, depth + 1)
            + self.interval_steps(surface, along_u, tm, tb, fixed, depth + 1)
    }
}

pub(super) fn point_to_segment_distance(p: Point3, a: Point3, b: Point3) -> f64 {
    let ab = Vector3::from(b) - Vector3::from(a);
    let len_sq = ab.dot(ab);
    if len_sq <= 1e-24 {
        return p.distance(a);
    }
    let t = ((Vector3::from(p) - Vector3::from(a)).dot(ab) / len_sq).clamp(0.0, 1.0);
    let proj = Vector3::from(a) + ab * t;
    (Vector3::from(p) - proj).length()
}

pub(super) fn unit_normal(du: Vector3, dv: Vector3) -> Option<Vector3> {
    let n = du.cross(dv);
    let len = n.length();
    (len > 1e-18).then(|| n * (1.0 / len))
}

pub(super) fn normal_angle(n1: Option<Vector3>, n2: Option<Vector3>) -> f64 {
    match (n1, n2) {
        (Some(a), Some(b)) => a.dot(b).clamp(-1.0, 1.0).acos(),
        _ => 0.0,
    }
}

pub(super) fn max_normal_turn(
    a: (Vector3, Vector3),
    m: (Vector3, Vector3),
    b: (Vector3, Vector3),
) -> f64 {
    let na = unit_normal(a.0, a.1);
    let nm = unit_normal(m.0, m.1);
    let nb = unit_normal(b.0, b.1);
    normal_angle(na, nb)
        .max(normal_angle(na, nm))
        .max(normal_angle(nm, nb))
}

/// The step count a NURBS patch gets from adaptive chordal and angular isoparametric sampling.
pub(crate) fn patch_steps(surface: &cadio_model::NurbsSurface, tolerance: Tolerance) -> usize {
    let (steps_u, steps_v) = ChordalPatchSampler::new(tolerance).iso_steps(surface);
    steps_u.max(steps_v)
}

pub(super) fn patch_steps_of(extent: f64, tolerance: Tolerance) -> usize {
    let target = tolerance.linear().max(1e-12);
    ((extent.max(1e-6) / target).sqrt().ceil() as usize).clamp(2, 200)
}

/// The `n` positions a closed direction is sampled at, without layers: a closed direction has no boundary
/// to grade near (see `patch_grid`).
pub(crate) fn uniform_positions(domain: [f64; 2], steps: usize) -> Vec<f64> {
    let spacing = (domain[1] - domain[0]) / steps as f64;
    (0..steps)
        .map(|step| domain[0] + spacing * step as f64)
        .collect()
}

pub(super) fn nurbs_face_tolerance(body: &Body, face: &Face) -> f64 {
    let mut tol = face.tolerance.linear().max(body.tolerance.linear());
    for c in face.loops.iter().flat_map(|l| &l.coedges) {
        if let Some(edge) = body.edge(c.edge) {
            tol = tol.max(edge.tolerance.linear());
        }
    }
    tol
}

pub(super) fn nurbs_region(
    body: &Body,
    face: &Face,
    surface: &cadio_model::NurbsSurface,
    rings: &[Vec<Point3>],
    tolerance: Tolerance,
) -> Region {
    crate::nurbs::region(
        face,
        surface,
        rings,
        tolerance.linear().max(nurbs_face_tolerance(body, face)),
    )
}

/// A complete patch next to a trimmed face conforms its perimeter to the
/// edge cache. At the other side of that patch the neighbour can still be
/// using a regular grid. Carry its actual rows into the shared perimeter.
pub(super) fn conforming_faces(
    body: &Body,
    cache: &mut BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> BTreeSet<EntityId> {
    if !body
        .surfaces
        .iter()
        .any(|s| matches!(s, SurfaceDef::Nurbs(_)))
    {
        return BTreeSet::new();
    }
    let mut cached = BTreeSet::new();
    let mut grids = Vec::new();
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if let Some(SurfaceDef::Nurbs(patch)) = body.surface(face.surface)
            && face.loops.len() == 1
            && !crate::nurbs::folds(patch)
            && matches!(
                nurbs_region(
                    body,
                    face,
                    patch,
                    &rings_of_cached(body, face, cache, tolerance),
                    tolerance
                ),
                Region::Full
            )
        {
            grids.push((face, patch));
        } else {
            cached.extend(
                face.loops
                    .iter()
                    .flat_map(|l| l.coedges.iter().map(|c| c.edge)),
            );
        }
    }
    let mut conforming = BTreeSet::new();
    let mut perimeter = BTreeSet::new();
    for &(face, patch) in &grids {
        // Wrapped walls share rows with grid caps. Only a single-period
        // wall next to a cached boundary needs to follow its rim samples.
        let wrapped = wraps(patch);
        if wrapped {
            if crate::nurbs::collapsed_side(patch).is_some() {
                continue;
            }
            let (u, v) = crate::surface_eval::spline_periods(patch);
            if u.is_some() == v.is_some() {
                continue;
            }
        }
        let edges = &face.loops[0].coedges;
        // A grid whose support misses a topological corner must follow
        // the shared boundary too. Otherwise even its intermediate samples
        // can pull a neighbouring wall away from the edge.
        let shifted = |coedge: &cadio_model::Coedge| {
            let Some(trim) = &coedge.pcurve else {
                return false;
            };
            let Some(rim) = cache.get(&coedge.edge) else {
                return false;
            };
            [(0., rim.first()), (1., rim.last())]
                .into_iter()
                .any(|(t, p)| {
                    let uv = trim.point_at(t);
                    let corner = crate::nurbs::evaluate(patch, uv.x, uv.y).0;
                    p.is_some_and(|point| {
                        *point != corner
                            && point.distance(corner) <= nurbs_face_tolerance(body, face)
                    })
                })
        };
        if edges.iter().any(|c| cached.contains(&c.edge)) || (!wrapped && edges.iter().any(shifted))
        {
            conforming.insert(face.id);
            perimeter.extend(edges.iter().map(|c| c.edge));
        }
    }
    // Propagate conforming status across adjacent unstated-pcurve (e.g. STEP-imported) full NURBS
    // patches so their shared edges all conform to the same `edge_cache` vertices.
    loop {
        let mut added = false;
        for &(face, patch) in &grids {
            if conforming.contains(&face.id) || wraps(patch) {
                continue;
            }
            let edges = &face.loops[0].coedges;
            if edges
                .iter()
                .any(|c| c.pcurve.is_none() && perimeter.contains(&c.edge))
            {
                conforming.insert(face.id);
                perimeter.extend(edges.iter().map(|c| c.edge));
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    for (face, patch) in grids {
        if conforming.contains(&face.id) {
            continue;
        }
        let mut positions = None;
        for coedge in &face.loops[0].coedges {
            if !perimeter.contains(&coedge.edge) {
                continue;
            }
            let Some(trim) = coedge.pcurve.as_ref() else {
                continue;
            };
            let (from, to) = (trim.point_at(0.), trim.point_at(1.));
            let (us, vs) = positions.get_or_insert_with(|| grid_positions(patch, tolerance));
            let (du, dv) = patch.domain();
            let (axis, start, end, along_u) = if (from.y - to.y).abs() <= 1e-12 * (dv[1] - dv[0]) {
                (us, from.x, to.x, true)
            } else if (from.x - to.x).abs() <= 1e-12 * (du[1] - du[0]) {
                (vs, from.y, to.y, false)
            } else {
                continue;
            };
            let Some(points) = cache.get_mut(&coedge.edge) else {
                continue;
            };
            if points.len() < 2 {
                continue;
            }
            let mut samples: Vec<_> = axis
                .iter()
                .copied()
                .filter(|&t| {
                    (t - start.min(end)).min(start.max(end) - t) > 1e-12 * (end - start).abs()
                })
                .map(|t| {
                    if along_u {
                        crate::nurbs::evaluate(patch, t, from.y).0
                    } else {
                        crate::nurbs::evaluate(patch, from.x, t).0
                    }
                })
                .collect();
            if start > end {
                samples.reverse();
            }
            points.splice(1..points.len() - 1, samples);
        }
    }
    conforming
}

pub(super) fn wraps(patch: &cadio_model::NurbsSurface) -> bool {
    crate::nurbs_intersect::closes_along(patch, true)
        || crate::nurbs_intersect::closes_along(patch, false)
}

fn grid_positions(
    surface: &cadio_model::NurbsSurface,
    tolerance: Tolerance,
) -> (Vec<f64>, Vec<f64>) {
    let sampler = ChordalPatchSampler::new(tolerance);
    (
        sampler.positions(surface, true),
        sampler.positions(surface, false),
    )
}

/// Triangulate an untrimmed NURBS patch using `ChordalPatchSampler` for the interior grid,
/// optionally conforming the outer boundary strip to `outer_ring` so shared `edge_cache` vertices
/// stay bit-identical with adjacent faces.
pub(super) fn patch_grid_with_ring(
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
    boundary: Option<&[Point3]>,
    conforming: bool,
    corner_tolerance: f64,
) -> Vec<Triangle> {
    let outer_ring = boundary.filter(|_| conforming);
    let (domain_u, domain_v) = surface.domain();
    let closed_u = crate::nurbs_intersect::closes_along(surface, true);
    let closed_v = crate::nurbs_intersect::closes_along(surface, false);
    let (mut us, mut vs) = grid_positions(surface, tolerance);
    // When conforming the boundary strip to an outer ring, ensure any non-3x3 patch has a
    // non-degenerate interior rectangle `[1..columns-2] x [1..rows-2]` (at least 4x4).
    if outer_ring.is_some() && !closed_u && !closed_v {
        for (positions, domain) in [(&mut us, domain_u), (&mut vs, domain_v)] {
            if positions.len() < 5 {
                let span = domain[1] - domain[0];
                positions.extend((1..4).map(|step| domain[0] + span * step as f64 / 4.0));
                positions.sort_by(f64::total_cmp);
                positions.dedup_by(|one, two| (*one - *two).abs() <= 1e-12);
            }
        }
    }

    let (columns, rows) = (us.len(), vs.len());
    if columns < 2 || rows < 2 {
        return Vec::new();
    }
    let mut grid = Vec::with_capacity(columns * rows);
    for u in &us {
        for v in &vs {
            grid.push(crate::nurbs::evaluate(surface, *u, *v).0);
        }
    }
    let at = |i: usize, j: usize| grid[(i % columns) * rows + (j % rows)];

    let (mut first_i, mut last_i) = if closed_u {
        (0, columns)
    } else {
        (0, columns - 1)
    };
    let (mut first_j, mut last_j) = if closed_v { (0, rows) } else { (0, rows - 1) };
    // A pole is one point: one or both boundary rows/columns collapse onto a single vertex.
    // Meshing a degenerate pole band as quads gives the fan's own edges to two cells at once,
    // so every collapsed end is meshed as a single fan from the adjacent interior row/column.
    let collapsed = crate::nurbs::collapsed_side(surface).filter(|&(along_u, _)| {
        if along_u {
            !closed_v && rows >= 2
        } else {
            !closed_u && columns >= 2
        }
    });

    if let Some(outer) = outer_ring
        && !closed_u
        && !closed_v
        && columns >= 3
        && rows >= 3
    {
        if let Some((along_u, side)) = collapsed {
            if let Some(conformed) = conformed_collapsed_patch_grid(
                surface,
                sense,
                corner_tolerance,
                &us,
                &vs,
                &grid,
                outer,
                along_u,
                side,
            ) {
                return conformed;
            }
        } else if let Some(conformed) =
            conformed_patch_grid(surface, sense, corner_tolerance, &us, &vs, &grid, outer)
        {
            return conformed;
        }
    }

    let mut collapsed_ends: Vec<(bool, usize)> = Vec::new();
    if let Some(single) = collapsed {
        collapsed_ends.push(single);
    } else {
        if !closed_v && rows >= 3 {
            if crate::nurbs::collapsed(surface, true, 0) {
                collapsed_ends.push((true, 0));
            }
            if crate::nurbs::collapsed(surface, true, 1) {
                collapsed_ends.push((true, 1));
            }
        }
        if collapsed_ends.is_empty() && !closed_u && columns >= 3 {
            if crate::nurbs::collapsed(surface, false, 0) {
                collapsed_ends.push((false, 0));
            }
            if crate::nurbs::collapsed(surface, false, 1) {
                collapsed_ends.push((false, 1));
            }
        }
    }
    for &(along_u, side) in &collapsed_ends {
        match (along_u, side) {
            (true, 0) => first_j = 1,
            (true, 1) => last_j = rows - 2,
            (false, 0) => first_i = 1,
            (false, 1) => last_i = columns - 2,
            _ => {}
        }
    }

    let mut triangles = Vec::with_capacity(
        last_i.saturating_sub(first_i) * last_j.saturating_sub(first_j) * 2 + columns + rows,
    );
    for i in first_i..last_i {
        let u0 = us[i];
        let u1 = if i + 1 < columns {
            us[i + 1]
        } else {
            domain_u[1]
        };
        for j in first_j..last_j {
            let v0 = vs[j];
            let v1 = if j + 1 < rows { vs[j + 1] } else { domain_v[1] };
            let low_u = !closed_u && i == first_i;
            let high_u = !closed_u && i + 1 == last_i;
            let low_v = !closed_v && j == first_j;
            let high_v = !closed_v && j + 1 == last_j;
            let shared = if (low_u && low_v) || (high_u && high_v) {
                0
            } else if (high_u && low_v) || (low_u && high_v) {
                1
            } else {
                0
            };
            emit_patch_quad(
                surface,
                sense,
                u0,
                u1,
                v0,
                v1,
                [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)],
                shared,
                &mut triangles,
            );
        }
    }
    for (along_u, side) in collapsed_ends {
        let raw_pole = if along_u {
            at(0, side * (rows - 1))
        } else {
            at(side * (columns - 1), 0)
        };
        // Adjacent fans share a topological apex. The two collapsed
        // control rows can approach that point from different directions.
        let pole = boundary
            .and_then(|ring| ring.iter().find(|p| p.distance(raw_pole) <= 1e-9))
            .copied()
            .unwrap_or(raw_pole);
        if along_u {
            let adj_j = if side == 0 { 1 } else { rows - 2 };
            let (v0, v1) = if side == 0 {
                (domain_v[0], vs[1])
            } else {
                (vs[rows - 2], domain_v[1])
            };
            for i in first_i..last_i {
                let u0 = us[i];
                let u1 = if i + 1 < columns {
                    us[i + 1]
                } else {
                    domain_u[1]
                };
                let (one, two) = (at(i, adj_j), at(i + 1, adj_j));
                if (two - one).cross(pole - one).length() > 1e-18 {
                    let facing = cell_facing(surface, u0, u1, v0, v1, sense).unwrap_or_else(|| {
                        let fallback = (two - one).cross(pole - one);
                        if sense == Sense::Reversed {
                            fallback * -1.0
                        } else {
                            fallback
                        }
                    });
                    triangles.push(oriented(pole, two, one, facing));
                }
            }
        } else {
            let adj_i = if side == 0 { 1 } else { columns - 2 };
            let (u0, u1) = if side == 0 {
                (domain_u[0], us[1])
            } else {
                (us[columns - 2], domain_u[1])
            };
            for j in first_j..last_j {
                let v0 = vs[j];
                let v1 = if j + 1 < rows { vs[j + 1] } else { domain_v[1] };
                let (one, two) = (at(adj_i, j), at(adj_i, j + 1));
                if (two - one).cross(pole - one).length() > 1e-18 {
                    let facing = cell_facing(surface, u0, u1, v0, v1, sense).unwrap_or_else(|| {
                        let fallback = (two - one).cross(pole - one);
                        if sense == Sense::Reversed {
                            fallback * -1.0
                        } else {
                            fallback
                        }
                    });
                    triangles.push(oriented(pole, two, one, facing));
                }
            }
        }
    }
    triangles
}

/// Emit the two oriented triangles of one parameter cell `[u0, u1] x [v0, v1]`.
#[allow(clippy::too_many_arguments)]
fn emit_patch_quad(
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    u0: f64,
    u1: f64,
    v0: f64,
    v1: f64,
    corners: [Point3; 4],
    diagonal_corner: usize,
    triangles: &mut Vec<Triangle>,
) {
    let facing = cell_facing(surface, u0, u1, v0, v1, sense).unwrap_or_else(|| {
        let fallback = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        if sense == Sense::Reversed {
            fallback * -1.0
        } else {
            fallback
        }
    });
    let (one, two) = if diagonal_corner == 0 {
        (
            (corners[0], corners[1], corners[2]),
            (corners[0], corners[2], corners[3]),
        )
    } else {
        (
            (corners[0], corners[1], corners[3]),
            (corners[1], corners[2], corners[3]),
        )
    };
    for (a, b, c) in [one, two] {
        if (b - a).cross(c - a).length() > 1e-18 {
            triangles.push(oriented(a, b, c, facing));
        }
    }
}

/// Mesh an untrimmed non-periodic NURBS patch with its interior grid `(1..columns-1) x (1..rows-1)`
/// and an outer boundary strip conformed to `outer` (`edge_cache` vertices).
fn conformed_patch_grid(
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    corner_tolerance: f64,
    us: &[f64],
    vs: &[f64],
    grid: &[Point3],
    outer: &[Point3],
) -> Option<Vec<Triangle>> {
    let (columns, rows) = (us.len(), vs.len());
    let at = |i: usize, j: usize| grid[i * rows + j];
    let max_gap = corner_tolerance.max(0.05 * patch_extent(surface)).max(1e-2);
    let mut outer_uv = project_ring_to_patch_boundary(surface, us, vs, grid, outer, max_gap)?;
    // Give the closest cached sample both side coordinates. A point that
    // projects slightly inside one strip is also the adjoining strip's end.
    // Keep the original 3D point and every other sample on its own side.
    // A chart seam can use the same physical corner twice. Assign
    // each occurrence once, so neither end loses its adjoining strip.
    let mut assigned = Vec::with_capacity(4);
    for (i, j) in [
        (0, 0),
        (columns - 1, 0),
        (columns - 1, rows - 1),
        (0, rows - 1),
    ] {
        let corner = at(i, j);
        if let Some((index, gap)) = outer
            .iter()
            .map(|p| p.distance(corner))
            .enumerate()
            .filter(|(index, _)| !assigned.contains(index))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            && gap <= corner_tolerance
        {
            assigned.push(index);
            outer_uv[index] = Point3::new(us[i], vs[j], 0.);
        }
    }

    let mut triangles = Vec::with_capacity(columns * rows * 2 + outer.len() * 2);
    // Interior quads `[1..columns-2] x [1..rows-2]`.
    for i in 1..columns - 2 {
        for j in 1..rows - 2 {
            emit_patch_quad(
                surface,
                sense,
                us[i],
                us[i + 1],
                vs[j],
                vs[j + 1],
                [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)],
                0,
                &mut triangles,
            );
        }
    }

    // Join each side to its first interior row in parameter order.
    // A polygon triangulator can span an entire curved side with a single
    // chord, even when the grid and every rim sample follow the surface.
    for (along_u, high) in [(true, false), (true, true), (false, false), (false, true)] {
        let (axis, across) = if along_u { (us, vs) } else { (vs, us) };
        let boundary = if high {
            across[across.len() - 1]
        } else {
            across[0]
        };
        let row = if high { across.len() - 2 } else { 1 };
        let inner = |k: usize| {
            let (i, j) = if along_u { (k, row) } else { (row, k) };
            (axis[k], at(i, j))
        };
        let mut side: Vec<_> = outer_uv
            .iter()
            .zip(outer)
            .filter_map(|(uv, &point)| {
                let (t, r) = if along_u { (uv.x, uv.y) } else { (uv.y, uv.x) };
                ((r - boundary).abs() <= 1e-12 * (across[across.len() - 1] - across[0]))
                    .then_some((t, point))
            })
            .collect();
        if side.len() < 2 {
            return None;
        }
        side.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut i, mut j) = (0, 1);
        while i + 1 < side.len() || j + 2 < axis.len() {
            let (t0, a) = side[i];
            let (t1, b) = inner(j);
            // Take the shorter next diagonal in the parameter chart.
            let (t2, c) = if j + 2 == axis.len()
                || (i + 1 < side.len() && (side[i + 1].0 - t1).abs() <= (axis[j + 1] - t0).abs())
            {
                i += 1;
                side[i]
            } else {
                j += 1;
                inner(j)
            };
            let low = t0.min(t1).min(t2);
            let high = t0.max(t1).max(t2);
            let near = boundary.min(across[row]);
            let far = boundary.max(across[row]);
            let facing = if along_u {
                cell_facing(surface, low, high, near, far, sense)
            } else {
                cell_facing(surface, near, far, low, high, sense)
            }?;
            triangles.push(oriented(a, b, c, facing));
        }
    }
    Some(triangles)
}

/// Mesh an untrimmed 3-sided collapsed-pole NURBS patch with an interior grid, a pole fan from
/// the last interior row to the exact `edge_cache` pole vertex, and 3 watertight zipper strips
/// conforming bit-for-bit to `outer`.
#[allow(clippy::too_many_arguments)]
fn conformed_collapsed_patch_grid(
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    corner_tolerance: f64,
    us: &[f64],
    vs: &[f64],
    grid: &[Point3],
    outer: &[Point3],
    along_u: bool,
    side: usize,
) -> Option<Vec<Triangle>> {
    if outer.len() < 3 {
        return None;
    }
    let (columns, rows) = (us.len(), vs.len());
    let (w, h) = if along_u {
        (columns, rows)
    } else {
        (rows, columns)
    };
    if w < 4 || h < 4 {
        return None;
    }

    // Virtual `(c, r)` grid with `r = 0` at the non-collapsed base and `r = h - 1` at the pole.
    let to_uv_idx = |c: usize, r: usize| -> (usize, usize) {
        let trans = if side == 1 { r } else { h - 1 - r };
        if along_u { (c, trans) } else { (trans, c) }
    };
    let vgrid = |c: usize, r: usize| -> Point3 {
        let (iu, iv) = to_uv_idx(c, r);
        grid[iu * rows + iv]
    };
    let col_pos: Vec<f64> = if along_u { us.to_vec() } else { vs.to_vec() };
    let row_pos: Vec<f64> = {
        let raw = if along_u { vs } else { us };
        if side == 1 {
            raw.to_vec()
        } else {
            raw.iter().copied().rev().collect()
        }
    };
    let cr_facing = |c0: f64, c1: f64, r0: f64, r1: f64| -> Option<Vector3> {
        let (ca, cb) = (c0.min(c1), c0.max(c1));
        let (ra, rb) = (r0.min(r1), r0.max(r1));
        if along_u {
            cell_facing(surface, ca, cb, ra, rb, sense)
        } else {
            cell_facing(surface, ra, rb, ca, cb, sense)
        }
    };
    let fallback_facing = {
        let ([u0, u1], [v0, v1]) = surface.domain();
        cell_facing(surface, u0, u1, v0, v1, sense)?
    };

    let c0_pt = vgrid(0, 0);
    let c1_pt = vgrid(w - 1, 0);
    let pole_raw = vgrid(0, h - 1);
    let match_tol = corner_tolerance.max(1e-6);
    let mut assigned = [usize::MAX; 3];
    for (slot, target) in [c0_pt, c1_pt, pole_raw].into_iter().enumerate() {
        let (idx, gap) = outer
            .iter()
            .enumerate()
            .filter(|(i, _)| !assigned[..slot].contains(i))
            .map(|(i, p)| (i, p.distance(target)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        if gap > match_tol {
            return None;
        }
        assigned[slot] = idx;
    }
    let [idx_c0, idx_c1, idx_pole] = assigned;
    let pole_pt = outer[idx_pole];

    let extract_arc = |from: usize, to: usize, avoid: usize| -> Vec<Point3> {
        let n = outer.len();
        let step_fwd = (to + n - from) % n;
        let avoid_fwd = (avoid + n - from) % n;
        let mut pts = Vec::new();
        if avoid_fwd > step_fwd {
            for k in 0..=step_fwd {
                pts.push(outer[(from + k) % n]);
            }
        } else {
            let step_bwd = (from + n - to) % n;
            for k in 0..=step_bwd {
                pts.push(outer[(from + n - k) % n]);
            }
        }
        pts
    };

    let arc_base = extract_arc(idx_c0, idx_c1, idx_pole);
    let arc_0 = extract_arc(idx_c0, idx_pole, idx_c1);
    let arc_1 = extract_arc(idx_c1, idx_pole, idx_c0);
    if arc_base.len() < 2 || arc_0.len() < 2 || arc_1.len() < 2 {
        return None;
    }

    // Parameterize each boundary arc onto its grid polyline (normalized to [0, 1]) so the zipper
    // follows exact `edge_cache` vertex order while picking the shortest diagonals in UV space.
    let max_gap = corner_tolerance.max(0.05 * patch_extent(surface)).max(1e-2);
    let param_on_polyline =
        |arc: &[Point3], poly: &[(f64, Point3)]| -> Option<Vec<(f64, Point3)>> {
            let t_first = poly.first()?.0;
            let t_last = poly.last()?.0;
            let span = (t_last - t_first).abs().max(1e-12);
            let dir = (t_last - t_first).signum();
            let mut out = Vec::with_capacity(arc.len());
            let mut prev_norm = 0.0_f64;
            for (idx, &p) in arc.iter().enumerate() {
                let norm = if idx == 0 {
                    0.0
                } else if idx + 1 == arc.len() {
                    1.0
                } else {
                    let mut best_t = t_first;
                    let mut best_d2 = f64::INFINITY;
                    for win in poly.windows(2) {
                        let (ta, pa) = win[0];
                        let (tb, pb) = win[1];
                        let ab = pb - pa;
                        let len_sq = ab.dot(ab);
                        let f = if len_sq <= 1e-24 {
                            0.0
                        } else {
                            ((p - pa).dot(ab) / len_sq).clamp(0.0, 1.0)
                        };
                        let proj = pa + ab * f;
                        let d2 = (p - proj).dot(p - proj);
                        if d2 < best_d2 {
                            best_d2 = d2;
                            best_t = ta + f * (tb - ta);
                        }
                    }
                    if best_d2.sqrt() > max_gap {
                        return None;
                    }
                    let raw_norm = ((best_t - t_first) * dir / span).clamp(0.0, 1.0);
                    raw_norm.max(prev_norm)
                };
                prev_norm = norm;
                out.push((norm, p));
            }
            Some(out)
        };

    let base_poly: Vec<(f64, Point3)> = (0..w).map(|c| (col_pos[c], vgrid(c, 0))).collect();
    let side0_poly: Vec<(f64, Point3)> = (0..h).map(|r| (row_pos[r], vgrid(0, r))).collect();
    let side1_poly: Vec<(f64, Point3)> = (0..h).map(|r| (row_pos[r], vgrid(w - 1, r))).collect();

    let side_base = param_on_polyline(&arc_base, &base_poly)?;
    let side_0 = param_on_polyline(&arc_0, &side0_poly)?;
    let side_1 = param_on_polyline(&arc_1, &side1_poly)?;

    let col_span = (col_pos[w - 1] - col_pos[0]).abs().max(1e-12);
    let col_dir = (col_pos[w - 1] - col_pos[0]).signum();
    let row_span = (row_pos[h - 1] - row_pos[0]).abs().max(1e-12);
    let row_dir = (row_pos[h - 1] - row_pos[0]).signum();
    let col_norm = |c: usize| ((col_pos[c] - col_pos[0]) * col_dir / col_span).clamp(0.0, 1.0);
    let row_norm = |r: usize| ((row_pos[r] - row_pos[0]) * row_dir / row_span).clamp(0.0, 1.0);
    let col_from_norm = |n: f64| col_pos[0] + col_dir * n * col_span;
    let row_from_norm = |n: f64| row_pos[0] + row_dir * n * row_span;

    let mut triangles = Vec::with_capacity(w * h * 2 + outer.len() * 2);

    // 1. Interior quads `[1..w-2] x [1..h-2]`.
    for c in 1..w - 2 {
        for r in 1..h - 2 {
            let (u0, v0) = if along_u {
                (
                    col_pos[c].min(col_pos[c + 1]),
                    row_pos[r].min(row_pos[r + 1]),
                )
            } else {
                (
                    row_pos[r].min(row_pos[r + 1]),
                    col_pos[c].min(col_pos[c + 1]),
                )
            };
            let (u1, v1) = if along_u {
                (
                    col_pos[c].max(col_pos[c + 1]),
                    row_pos[r].max(row_pos[r + 1]),
                )
            } else {
                (
                    row_pos[r].max(row_pos[r + 1]),
                    col_pos[c].max(col_pos[c + 1]),
                )
            };
            emit_patch_quad(
                surface,
                sense,
                u0,
                u1,
                v0,
                v1,
                [
                    vgrid(c, r),
                    vgrid(c + 1, r),
                    vgrid(c + 1, r + 1),
                    vgrid(c, r + 1),
                ],
                0,
                &mut triangles,
            );
        }
    }

    // 2. Pole fan from top interior row `r = h - 2`, `c = 1..w-2` to `pole_pt`.
    for c in 1..w - 2 {
        let a = vgrid(c, h - 2);
        let b = vgrid(c + 1, h - 2);
        let facing = cr_facing(col_pos[c], col_pos[c + 1], row_pos[h - 2], row_pos[h - 1])
            .unwrap_or(fallback_facing);
        triangles.push(oriented(a, b, pole_pt, facing));
    }

    // Helper: monotone zipper between an outer chain and an interior grid chain.
    let zipper = |out: &mut Vec<Triangle>,
                  outer_chain: &[(f64, Point3)],
                  inner_chain: &[(f64, Point3)],
                  is_base: bool,
                  fixed_col_lo: f64,
                  fixed_col_hi: f64| {
        let (mut i, mut j) = (0usize, 0usize);
        while i + 1 < outer_chain.len() || j + 1 < inner_chain.len() {
            let (t0, a) = outer_chain[i];
            let (t1, b) = inner_chain[j];
            let (t2, c) = if j + 1 == inner_chain.len()
                || (i + 1 < outer_chain.len()
                    && (outer_chain[i + 1].0 - t1).abs() <= (inner_chain[j + 1].0 - t0).abs())
            {
                i += 1;
                outer_chain[i]
            } else {
                j += 1;
                inner_chain[j]
            };
            let lo = t0.min(t1).min(t2);
            let hi = t0.max(t1).max(t2);
            let facing = if is_base {
                cr_facing(col_from_norm(lo), col_from_norm(hi), row_pos[0], row_pos[1])
            } else {
                cr_facing(
                    fixed_col_lo,
                    fixed_col_hi,
                    row_from_norm(lo),
                    row_from_norm(hi),
                )
            }
            .unwrap_or(fallback_facing);
            out.push(oriented(a, b, c, facing));
        }
    };

    // 3. Base zipper strip (`r = 0` outer chain vs `r = 1`, `c = 1..=w-2` interior chain).
    let inner_base: Vec<(f64, Point3)> = (1..=w - 2).map(|c| (col_norm(c), vgrid(c, 1))).collect();
    zipper(&mut triangles, &side_base, &inner_base, true, 0.0, 0.0);

    // 4. Side 0 zipper strip (`side_0[..len-1]` vs `c = 1`, `r = 1..=h-2`) + final pole triangle.
    let inner_0: Vec<(f64, Point3)> = (1..=h - 2).map(|r| (row_norm(r), vgrid(1, r))).collect();
    let s0_body = &side_0[..side_0.len() - 1];
    zipper(
        &mut triangles,
        s0_body,
        &inner_0,
        false,
        col_pos[0],
        col_pos[1],
    );
    let s0_last = s0_body[s0_body.len() - 1];
    let s0_pole_facing = cr_facing(
        col_pos[0],
        col_pos[1],
        row_from_norm(s0_last.0.min(row_norm(h - 2))),
        row_pos[h - 1],
    )
    .unwrap_or(fallback_facing);
    triangles.push(oriented(
        s0_last.1,
        vgrid(1, h - 2),
        pole_pt,
        s0_pole_facing,
    ));

    // 5. Side 1 zipper strip (`side_1[..len-1]` vs `c = w - 2`, `r = 1..=h-2`) + final pole triangle.
    let inner_1: Vec<(f64, Point3)> = (1..=h - 2)
        .map(|r| (row_norm(r), vgrid(w - 2, r)))
        .collect();
    let s1_body = &side_1[..side_1.len() - 1];
    zipper(
        &mut triangles,
        s1_body,
        &inner_1,
        false,
        col_pos[w - 2],
        col_pos[w - 1],
    );
    let s1_last = s1_body[s1_body.len() - 1];
    let s1_pole_facing = cr_facing(
        col_pos[w - 2],
        col_pos[w - 1],
        row_from_norm(s1_last.0.min(row_norm(h - 2))),
        row_pos[h - 1],
    )
    .unwrap_or(fallback_facing);
    triangles.push(oriented(
        s1_last.1,
        vgrid(w - 2, h - 2),
        pole_pt,
        s1_pole_facing,
    ));

    Some(triangles)
}

/// Project a 3D boundary ring onto the 4 boundary curves of `surface` using 1D Newton-Raphson
/// seeded from the already-evaluated `grid` boundary polylines.
fn project_ring_to_patch_boundary(
    surface: &cadio_model::NurbsSurface,
    us: &[f64],
    vs: &[f64],
    grid: &[Point3],
    outer: &[Point3],
    max_gap: f64,
) -> Option<Vec<Point3>> {
    let (columns, rows) = (us.len(), vs.len());
    let ([u0, u1], [v0, v1]) = surface.domain();
    let at = |i: usize, j: usize| grid[i * rows + j];

    #[derive(Clone, Copy)]
    enum Side {
        Bottom,
        Right,
        Top,
        Left,
    }

    let project_seg = |p: Point3, pa: Point3, pb: Point3, ta: f64, tb: f64| -> (f64, f64) {
        let ab = pb - pa;
        let len_sq = ab.dot(ab);
        let f = if len_sq <= 1e-24 {
            0.0
        } else {
            ((p - pa).dot(ab) / len_sq).clamp(0.0, 1.0)
        };
        let proj = pa + ab * f;
        let diff = p - proj;
        (ta + f * (tb - ta), diff.dot(diff))
    };

    let mut result = Vec::with_capacity(outer.len());
    for &p in outer {
        let mut best = (Side::Bottom, u0, f64::INFINITY);
        for i in 0..columns - 1 {
            let (t, d2) = project_seg(p, at(i, 0), at(i + 1, 0), us[i], us[i + 1]);
            if d2 < best.2 {
                best = (Side::Bottom, t, d2);
            }
            let (t, d2) = project_seg(p, at(i, rows - 1), at(i + 1, rows - 1), us[i], us[i + 1]);
            if d2 < best.2 {
                best = (Side::Top, t, d2);
            }
        }
        for j in 0..rows - 1 {
            let (t, d2) = project_seg(
                p,
                at(columns - 1, j),
                at(columns - 1, j + 1),
                vs[j],
                vs[j + 1],
            );
            if d2 < best.2 {
                best = (Side::Right, t, d2);
            }
            let (t, d2) = project_seg(p, at(0, j), at(0, j + 1), vs[j], vs[j + 1]);
            if d2 < best.2 {
                best = (Side::Left, t, d2);
            }
        }

        let (side, mut t, _) = best;
        let (low, high) = match side {
            Side::Bottom | Side::Top => (u0, u1),
            Side::Right | Side::Left => (v0, v1),
        };
        let span = (high - low).abs().max(1.0);
        for _ in 0..6 {
            let (q, deriv) = match side {
                Side::Bottom => {
                    let (q, du, _) = crate::nurbs::evaluate(surface, t, v0);
                    (q, du)
                }
                Side::Top => {
                    let (q, du, _) = crate::nurbs::evaluate(surface, t, v1);
                    (q, du)
                }
                Side::Right => {
                    let (q, _, dv) = crate::nurbs::evaluate(surface, u1, t);
                    (q, dv)
                }
                Side::Left => {
                    let (q, _, dv) = crate::nurbs::evaluate(surface, u0, t);
                    (q, dv)
                }
            };
            let denom = deriv.dot(deriv);
            if denom <= 1e-24 {
                break;
            }
            let step = (p - q).dot(deriv) / denom;
            t = (t + step).clamp(low, high);
            if step.abs() <= 1e-12 * span {
                break;
            }
        }

        let (u, v) = match side {
            Side::Bottom => (t, v0),
            Side::Top => (t, v1),
            Side::Right => (u1, t),
            Side::Left => (u0, t),
        };
        let q = crate::nurbs::evaluate(surface, u, v).0;
        if p.distance(q) > max_gap {
            return None;
        }
        result.push(Point3::new(u, v, 0.0));
    }
    Some(result)
}

/// Interior knots where continuity drops to C0 (`multiplicity >= degree`).
pub(super) fn c0_interior_knots(knots: &[f64], degree: usize, domain: [f64; 2]) -> Vec<f64> {
    let mut interior = Vec::new();
    let mut index = 0;
    while index < knots.len() {
        let value = knots[index];
        let mut end = index + 1;
        while end < knots.len() && (knots[end] - value).abs() <= 1e-12 {
            end += 1;
        }
        let multiplicity = end - index;
        if multiplicity >= degree && value > domain[0] + 1e-12 && value < domain[1] - 1e-12 {
            interior.push(value);
        }
        index = end;
    }
    interior
}

/// Local outward normal for a parameter cell `[u0, u1] x [v0, v1]`, probing nearby interior
/// points if the midpoint Jacobian is degenerate.
fn cell_facing(
    surface: &cadio_model::NurbsSurface,
    u0: f64,
    u1: f64,
    v0: f64,
    v1: f64,
    sense: Sense,
) -> Option<Vector3> {
    const PROBES: [(f64, f64); 5] = [
        (0.5, 0.5),
        (0.25, 0.25),
        (0.75, 0.25),
        (0.25, 0.75),
        (0.75, 0.75),
    ];
    for (fu, fv) in PROBES {
        let u = u0 + (u1 - u0) * fu;
        let v = v0 + (v1 - v0) * fv;
        if let Some(normal) = crate::nurbs::normal(surface, u, v) {
            return Some(if sense == Sense::Reversed {
                normal * -1.0
            } else {
                normal
            });
        }
    }
    None
}

/// A triangle wound so its normal agrees with `facing`.
pub(super) fn oriented(a: Point3, b: Point3, c: Point3, facing: Vector3) -> Triangle {
    let ab = b - a;
    let ac = c - a;
    let normal = ab.cross(ac);
    if normal.dot(facing) < 0.0 {
        Triangle { a, b: c, c: b }
    } else {
        Triangle { a, b, c }
    }
}
