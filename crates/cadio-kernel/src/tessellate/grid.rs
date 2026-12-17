use super::*;

/// Adaptive chordal and angular isoparametric discretizer for NURBS surfaces.
///
/// Samples representative u/v iso-curves and recursively subdivides intervals whose 3D midpoint
/// chordal sag exceeds `tolerance.linear()` or whose surface normal turns by more than the angular
/// bound, so flat or gently curved patches use minimal steps instead of a fixed bounding-box cap.
pub(super) struct ChordalPatchSampler {
    linear_tol: f64,
    angular_tol: f64,
    max_depth: usize,
}

impl ChordalPatchSampler {
    pub(super) fn new(tolerance: Tolerance) -> Self {
        Self {
            linear_tol: tolerance.linear().max(1e-12),
            // `Tolerance::default().angular()` is 1e-9 (geometric coincidence); floor tessellation
            // normal-turn tolerance at ~2.86 deg while relaxing proportionally for coarse linear tolerances.
            angular_tol: tolerance
                .angular()
                .max(0.05)
                .max((tolerance.linear() * 0.8).min(0.8)),
            max_depth: 5,
        }
    }

    pub(super) fn iso_steps(&self, surface: &cadio_model::NurbsSurface) -> (usize, usize) {
        let ([u0, u1], [v0, v1]) = surface.domain();
        let u_mid = 0.5 * (u0 + u1);
        let v_mid = 0.5 * (v0 + v1);

        let mut steps_u = 2usize;
        for &v in &[v0, v_mid, v1] {
            steps_u = steps_u.max(self.curve_steps(surface, true, u0, u1, v));
        }

        let mut steps_v = 2usize;
        for &u in &[u0, u_mid, u1] {
            steps_v = steps_v.max(self.curve_steps(surface, false, v0, v1, u));
        }

        (steps_u, steps_v)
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
        total.clamp(2, 64)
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
        tolerance
            .linear()
            .max(face.tolerance.linear())
            .max(body.tolerance.linear()),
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
        // Wrapped grids and fans keep their own boundary rows. They
        // supply those samples to their neighbours, never the reverse.
        if crate::nurbs_intersect::closes_along(patch.as_ref(), true)
            || crate::nurbs_intersect::closes_along(patch.as_ref(), false)
            || has_pole(patch)
        {
            continue;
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
                            && point.distance(corner)
                                <= face.tolerance.linear().max(body.tolerance.linear())
                    })
                })
        };
        if edges.iter().any(|c| cached.contains(&c.edge)) || edges.iter().any(shifted) {
            conforming.insert(face.id);
            perimeter.extend(edges.iter().map(|c| c.edge));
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

fn has_pole(surface: &cadio_model::NurbsSurface) -> bool {
    let last = surface.control[0].len() - 1;
    let apex = surface.control[0][last];
    surface
        .control
        .iter()
        .all(|row| row[last].distance(apex) <= 1e-9)
}

fn grid_positions(
    surface: &cadio_model::NurbsSurface,
    tolerance: Tolerance,
) -> (Vec<f64>, Vec<f64>) {
    let (domain_u, domain_v) = surface.domain();
    let (steps_u, steps_v) = ChordalPatchSampler::new(tolerance).iso_steps(surface);

    // A `u` sample lies on the patch's two `v` edges — its first and last columns — and a `v`
    // sample on its two `u` edges, so those curves' own bow is what sets how close the first
    // layer must sit. A neighbour across an edge holds those same control points and derives
    // the same layers; the interior decides nothing here.
    let last_row = surface.control.len() - 1;
    let last_column = surface.control[0].len() - 1;
    let column =
        |column: usize| -> Vec<Point3> { surface.control.iter().map(|row| row[column]).collect() };
    let bow_u = bow(&column(0)).max(bow(&column(last_column)));
    let bow_v = bow(&surface.control[0]).max(bow(&surface.control[last_row]));

    // A closed direction is one ring, not two: its last sample is its first, so the seam column is
    // dropped and the quads that reach it wrap. Without this a hemisphere's mesh keeps a duplicate
    // seam ring and every edge on it is used once — a closed ball read as an open one.
    let closed_u = crate::nurbs_intersect::closes_along(surface, true);
    let closed_v = crate::nurbs_intersect::closes_along(surface, false);
    // A closed direction has no boundary to grade near: its layers would sit on the seam, and beside a
    // pole they collapse onto the seam's own points (the u = 2.5e-7 column and u = 0 are 2e-13 apart on a
    // ring of radius 8e-7), which gives one key two edges and the closure check four uses where two are
    // right. So a closed direction is sampled uniformly.
    let mut us = if closed_u {
        uniform_positions(domain_u, steps_u.max(4))
    } else {
        sample_positions(domain_u, steps_u, bow_u, tolerance)
    };
    let mut vs = if closed_v {
        uniform_positions(domain_v, steps_v.max(4))
    } else {
        sample_positions(domain_v, steps_v, bow_v, tolerance)
    };
    // Merge C0 interior knots (multiplicity >= degree) so sharp polygonal loft/sweep corners land
    // on exact mesh vertices rather than straddling a cell. `uniform_positions` already omits the
    // closing endpoint `domain[1]` once when closed, and interior knots lie strictly inside `(low, high)`.
    us.extend(c0_interior_knots(
        &surface.knots_u,
        surface.degree_u,
        domain_u,
    ));
    us.sort_by(f64::total_cmp);
    us.dedup_by(|one, two| (*one - *two).abs() <= 1e-12);
    if closed_u {
        us.retain(|u| (domain_u[1] - *u).abs() > 1e-12);
    }

    vs.extend(c0_interior_knots(
        &surface.knots_v,
        surface.degree_v,
        domain_v,
    ));
    vs.sort_by(f64::total_cmp);
    vs.dedup_by(|one, two| (*one - *two).abs() <= 1e-12);
    if closed_v {
        vs.retain(|v| (domain_v[1] - *v).abs() > 1e-12);
    }

    (us, vs)
}

/// Triangulate an untrimmed NURBS patch using `ChordalPatchSampler` for the interior grid,
/// optionally conforming the outer boundary strip to `outer_ring` so shared `edge_cache` vertices
/// stay bit-identical with adjacent faces.
pub(super) fn patch_grid_with_ring(
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
    outer_ring: Option<&[Point3]>,
    corner_tolerance: f64,
) -> Vec<Triangle> {
    let (domain_u, domain_v) = surface.domain();
    let closed_u = crate::nurbs_intersect::closes_along(surface, true);
    let closed_v = crate::nurbs_intersect::closes_along(surface, false);
    let (mut us, mut vs) = grid_positions(surface, tolerance);
    // When conforming the boundary strip to an outer ring, ensure any non-3x3 patch has a
    // non-degenerate interior rectangle `[1..columns-2] x [1..rows-2]` (at least 4x4).
    if outer_ring.is_some() && !closed_u && !closed_v {
        if us.len() == 3 && vs.len() > 3 {
            us.push(0.5 * (us[0] + us[1]));
            us.push(0.5 * (us[1] + us[2]));
            us.sort_by(f64::total_cmp);
            us.dedup_by(|one, two| (*one - *two).abs() <= 1e-12);
        } else if vs.len() == 3 && us.len() > 3 {
            vs.push(0.5 * (vs[0] + vs[1]));
            vs.push(0.5 * (vs[1] + vs[2]));
            vs.sort_by(f64::total_cmp);
            vs.dedup_by(|one, two| (*one - *two).abs() <= 1e-12);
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

    let (last_i, last_j) = if closed_u {
        (columns, rows.saturating_sub(1))
    } else {
        (columns - 1, rows - 1)
    };
    let mut last_j = if closed_v { rows } else { last_j };
    // A pole is one point: the last row of the grid collapses onto it. Meshing that degenerate ring
    // as cells gives the fan's own edges to two cells at once — 18 edges the closure check counted
    // four and eight times — so the band next to a pole is a fan from the row before it.
    let pole = (!closed_v && rows > 2)
        .then(|| at(0, rows - 1))
        .filter(|pole| (1..columns).all(|i| at(i, rows - 1).distance(*pole) <= 1e-9));
    if pole.is_some() {
        last_j = rows - 2;
    }

    if let Some(outer) = outer_ring
        && !closed_u
        && !closed_v
        && pole.is_none()
        && columns >= 3
        && rows >= 3
        && let Some(conformed) =
            conformed_patch_grid(surface, sense, corner_tolerance, &us, &vs, &grid, outer)
    {
        return conformed;
    }

    let mut triangles = Vec::with_capacity(last_i * last_j * 2);
    for i in 0..last_i {
        let u0 = us[i];
        let u1 = if i + 1 < columns {
            us[i + 1]
        } else {
            domain_u[1]
        };
        for j in 0..last_j {
            let v0 = vs[j];
            let v1 = if j + 1 < rows { vs[j + 1] } else { domain_v[1] };
            let low_u = !closed_u && i == 0;
            let high_u = !closed_u && i + 1 == last_i;
            let low_v = !closed_v && j == 0;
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
    if let Some(pole) = pole {
        let v0 = vs[rows - 2];
        let v1 = domain_v[1];
        for i in 0..last_i {
            let u0 = us[i];
            let u1 = if i + 1 < columns {
                us[i + 1]
            } else {
                domain_u[1]
            };
            let (one, two) = (at(i, rows - 2), at(i + 1, rows - 2));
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

/// How far a boundary curve bows away from its own chord, read from its control points: one of
/// the patch's own iso-rows or iso-columns, never its interior.
fn bow(points: &[Point3]) -> f64 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return 0.0;
    };
    // A boundary whose ends meet has no chord to bow away from, and no layer to derive from it.
    let Some(direction) = (*last - *first).normalized() else {
        return 0.0;
    };
    let start = Vector3::from(*first);
    points.iter().fold(0.0, |bow, point| {
        let offset = Vector3::from(*point) - start;
        bow.max((offset - direction * offset.dot(direction)).length())
    })
}

/// The parameter positions a patch is sampled at in one direction: the uniform grid, plus a few
/// layers doubling outwards from each end where the boundary curve's bow asks for them.
///
/// The boundary's departure from its chord is twice its bow times the parameter fraction, which is
/// what a quadratic's is exactly, so a fraction `tolerance / 2·bow` of the way in from a corner it
/// is already the tolerance clear of that chord: a straight chord from the corner to a layer placed
/// there replaces the arc within the tolerance. Doubling out from that layer reaches the uniform
/// spacing in a few steps, and four layers a side is the cap, so a tiny tolerance cannot run away.
fn sample_positions(domain: [f64; 2], steps: usize, bow: f64, tolerance: Tolerance) -> Vec<f64> {
    let span = domain[1] - domain[0];
    let spacing = span / steps as f64;
    let fraction = (tolerance.linear().max(1e-12) / (2.0 * bow.max(1e-12))).min(1.0);
    let mut layers: Vec<f64> = Vec::new();
    let mut thickness = span * fraction;
    while thickness < spacing && layers.len() < 4 {
        layers.push(thickness);
        thickness *= 2.0;
    }
    // The domain's own two ends are the outer rows, and the graded layers sit **inside** them. Emitting
    // a layer before the end put the layer outside its own domain: the outermost ring of the mesh was
    // then a layer row rather than the boundary, so it was used by one cell and not two, and a ball of
    // two hemisphere patches came out with 816 edges used once — all of them on those layer rows.
    let mut positions = Vec::with_capacity(2 + steps + 1 + 2 * layers.len());
    positions.push(domain[0]);
    positions.extend(layers.iter().map(|thickness| domain[0] + thickness));
    positions.extend((1..steps).map(|step| domain[0] + spacing * step as f64));
    positions.extend(layers.iter().rev().map(|thickness| domain[1] - thickness));
    positions.push(domain[1]);
    // Two rows closer than the key the closure check rounds at are one row: leaving them in gives the
    // cells on either side of the pair the same edges, and an edge used four times instead of two.
    positions.dedup_by(|one, two| (*one - *two).abs() <= 1e-9 * span.abs().max(1.0));
    positions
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
