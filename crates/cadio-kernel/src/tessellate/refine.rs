use super::*;

/// Maximum triangles allowed for a single trimmed NURBS face fill/refinement pass.
pub(super) const MAX_FACE_TRIANGLES: usize = 65_536;

/// Outer rim sample count above which `ring_fill` bridges onto a compact interior ring.
const DENSE_RIM_THRESHOLD: usize = 600;

/// Target spoke count before accounting for polar knot spans.
const INNER_RING_TARGET: usize = 192;

fn ring_row_limit(len: usize) -> usize {
    if len > DENSE_RIM_THRESHOLD { 48 } else { 96 }
}

/// How `ring_fill` chooses its concentric radial row count.
#[derive(Clone, Copy)]
pub(super) enum RingRows {
    AreaTarget(f64),
    /// Row count from curvature or angular span, independent of trim density.
    Chordal(usize),
}

/// Maximum triangles added during interior chordal refinement on a trimmed NURBS face.
const MAX_REFINE_TRIANGLES: usize = 4_096;

/// Fast local Newton projection from a previous rim point's `(u, v)` before falling back to
/// a full surface grid search.
pub(super) fn warm_start_nurbs_uv(
    surface: &cadio_model::NurbsSurface,
    point: Point3,
    seed: (f64, f64),
    admitted: f64,
) -> Option<(f64, f64)> {
    let ([u_low, u_high], [v_low, v_high]) = surface.domain();
    let target = Vector3::from(point);
    let tight = (1e-12 * (1.0 + target.length())).min(admitted);
    let (mut u, mut v) = (seed.0.clamp(u_low, u_high), seed.1.clamp(v_low, v_high));
    for _ in 0..12 {
        let (at, along_u, along_v) = crate::nurbs::evaluate(surface, u, v);
        let residual = Vector3::from(at) - target;
        if residual.length() <= tight {
            return Some((u, v));
        }
        let a = along_u.dot(along_u);
        let b = along_u.dot(along_v);
        let c = along_v.dot(along_v);
        let det = a * c - b * b;
        if det.abs() <= 1e-18 {
            return None;
        }
        let p = -along_u.dot(residual);
        let q = -along_v.dot(residual);
        let step_u = (p * c - q * b) / det;
        let step_v = (a * q - b * p) / det;
        if !step_u.is_finite() || !step_v.is_finite() {
            return None;
        }
        let next_u = (u + step_u).clamp(u_low, u_high);
        let next_v = (v + step_v).clamp(v_low, v_high);
        let moved = (next_u - u).abs().max((next_v - v).abs());
        u = next_u;
        v = next_v;
        if moved <= 1e-15 {
            break;
        }
    }
    let (at, _, _) = crate::nurbs::evaluate(surface, u, v);
    ((Vector3::from(at) - target).length() <= admitted).then_some((u, v))
}

/// Evaluate a parameter-space point `(u, v)` on a NURBS surface, unwrapping periodic `u` when needed.
pub(super) fn eval_nurbs_param(
    surface: &cadio_model::NurbsSurface,
    u: f64,
    v: f64,
    unwrapped: bool,
    u_start: f64,
    period: f64,
) -> (Point3, Vector3, Vector3) {
    let eval_u = if unwrapped {
        u_start + (u - u_start).rem_euclid(period)
    } else {
        u
    };
    crate::nurbs::evaluate(surface, eval_u, v)
}

/// Compute a chordal-error-bounded row count for `ring_fill` on a trimmed NURBS face.
pub(super) fn chordal_ring_rows(
    surface: &cadio_model::NurbsSurface,
    ring: &[Point3],
    iso_steps: usize,
    tolerance: Tolerance,
    unwrapped: bool,
    u_start: f64,
    period: f64,
) -> usize {
    if ring.len() < 3 {
        return 1;
    }
    let centre = ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
        sum + Vector3::new(point.x, point.y, 0.0)
    }) * (1.0 / ring.len() as f64);
    let (pc, duc, dvc) = eval_nurbs_param(surface, centre.x, centre.y, unwrapped, u_start, period);
    let nc = unit_normal(duc, dvc);
    let linear_tol = tolerance.linear().max(1e-12);
    let angular_tol =
        crate::tessellate::grid::tessellation_angular_tolerance(tolerance, linear_tol);

    let sample_count = ring.len().min(32);
    let stride = (ring.len() / sample_count).max(1);
    let mut max_sag = 0.0_f64;
    let mut max_ang = 0.0_f64;
    for idx in (0..ring.len()).step_by(stride) {
        let rim = ring[idx];
        let (pr, dur, dvr) = eval_nurbs_param(surface, rim.x, rim.y, unwrapped, u_start, period);
        let (pm, dum, dvm) = eval_nurbs_param(
            surface,
            0.5 * (centre.x + rim.x),
            0.5 * (centre.y + rim.y),
            unwrapped,
            u_start,
            period,
        );
        max_sag = max_sag.max(point_to_segment_distance(pm, pc, pr));
        let nr = unit_normal(dur, dvr);
        let nm = unit_normal(dum, dvm);
        max_ang = max_ang
            .max(normal_angle(nc, nr))
            .max(normal_angle(nc, nm))
            .max(normal_angle(nm, nr));
    }

    if max_sag <= linear_tol && max_ang <= angular_tol {
        return 1;
    }
    let sag_rows = (max_sag / linear_tol).sqrt().ceil() as usize;
    let ang_rows = (max_ang / angular_tol).ceil() as usize;
    sag_rows
        .max(ang_rows)
        .max(iso_steps / 2)
        .clamp(2, ring_row_limit(ring.len()))
}

/// Downsample by direction. Equal index strides can skip an entire
/// sector when one side of the trim has many more samples than the rest.
/// Split sectors again at knot spans to retain sampled meridian creases.
fn dense_anchors(outer: &[Point3], pole: Option<&crate::nurbs::PolarDisk>) -> Vec<usize> {
    let Some(chart) = pole else {
        // In a general UV chart polar angles do not measure surface extent.
        return (0..=INNER_RING_TARGET)
            .map(|i| i * outer.len() / INNER_RING_TARGET)
            .collect();
    };
    let sector = |p: Point3| {
        let angle = p.y.atan2(p.x);
        let bin = (angle * (INNER_RING_TARGET / 2) as f64 / std::f64::consts::TAU).floor() as i32;
        (bin, chart.angular_span(angle))
    };
    let mut anchors = vec![0];
    let mut prev = sector(outer[0]);
    for (i, &point) in outer.iter().enumerate().skip(1) {
        let next = sector(point);
        if next != prev {
            anchors.extend([i - 1, i]);
        }
        prev = next;
    }
    // The final strip wraps to the first spoke.
    anchors.extend([outer.len() - 1, outer.len()]);
    anchors.dedup();
    anchors
}

/// Fill a trim's parameter polygon with rings between one interior point and its own rim.
///
/// The rim is the outer ring, one ring per row inside it, and the innermost row is the point itself.
/// Dense rims use compact inner rings while retaining every outer vertex.
pub(super) fn ring_fill(ring: &[Point3], mode: RingRows) -> Option<Vec<[Point3; 3]>> {
    ring_fill_from(ring, mode, None)
}

pub(super) fn ring_fill_from(
    ring: &[Point3],
    mode: RingRows,
    pole: Option<&crate::nurbs::PolarDisk>,
) -> Option<Vec<[Point3; 3]>> {
    if ring.len() < 3 {
        return None;
    }
    let mut outer = ring.to_vec();
    let signed = signed_parameter_area(&outer);
    if signed.abs() <= 1e-18 {
        return None;
    }
    // The rings are built counter-clockwise in the patch's parameters, which is the winding the
    // clipper states and the one the face's sense is read against.
    if signed < 0.0 {
        outer.reverse();
    }
    let outer_len = outer.len();
    let count = outer_len as f64;
    let (mut min_u, mut max_u) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_v, mut max_v) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut sum_uv = Vector3::new(0.0, 0.0, 0.0);
    for point in &outer {
        min_u = min_u.min(point.x);
        max_u = max_u.max(point.x);
        min_v = min_v.min(point.y);
        max_v = max_v.max(point.y);
        sum_uv = sum_uv + Vector3::new(point.x, point.y, 0.0);
    }
    let bbox_centre = Point3::new(0.5 * (min_u + max_u), 0.5 * (min_v + max_v), 0.0);
    let mean_centre = {
        let c = sum_uv * (1.0 / count);
        Point3::new(c.x, c.y, 0.0)
    };
    let centre = if pole.is_some() {
        Point3::new(0., 0., 0.)
    } else if inside_parameter_polygon(&outer, bbox_centre) {
        bbox_centre
    } else if inside_parameter_polygon(&outer, mean_centre) {
        mean_centre
    } else {
        return None;
    };
    // Star-shaped concentric rings are valid only when `centre` lies strictly inside the
    // polygon's kernel: every CCW boundary edge must subtend a strictly positive area from
    // `centre`, otherwise a concave notch or collinear edge produces folded or zero-area
    // triangles that get dropped and crack the mesh.
    let reach = (max_u - min_u).hypot(max_v - min_v).max(1.0);
    for index in 0..outer_len {
        let a = outer[index];
        let b = outer[(index + 1) % outer_len];
        let edge_len = (b.x - a.x).hypot(b.y - a.y);
        if edge_len <= 1e-15 {
            continue;
        }
        let cross = (a.x - centre.x) * (b.y - centre.y) - (a.y - centre.y) * (b.x - centre.x);
        if cross <= 1e-10 * edge_len * reach {
            return None;
        }
    }
    let area = signed.abs();
    let mut budget_cap = ring_row_limit(outer_len);
    let anchors = if outer_len > DENSE_RIM_THRESHOLD {
        let anchors = dense_anchors(&outer, pole);
        // The outer strip and inner rings cost N + 2M(rows - 1).
        let spare = MAX_FACE_TRIANGLES.saturating_sub(outer_len);
        budget_cap = budget_cap.min(1 + spare / (2 * (anchors.len() - 1)));
        anchors
    } else {
        Vec::new()
    };
    let rows = match mode {
        RingRows::Chordal(chord_rows) => chord_rows.clamp(1, budget_cap),
        RingRows::AreaTarget(target) => ((area / (target * count)).ceil() as usize)
            .max(2)
            .min(budget_cap),
    };

    if anchors.is_empty() || rows == 1 {
        // A reflex rim can put a row outside the region; the fill is only right when every row is in it.
        for row in 1..rows {
            let share = row as f64 / rows as f64;
            for point in &outer {
                let at = centre + (Vector3::from(*point) - Vector3::from(centre)) * share;
                if !inside_parameter_polygon(&outer, at) {
                    return None;
                }
            }
        }
        let row_point = |row: usize, index: usize| -> Point3 {
            if row == 0 {
                return centre;
            }
            let point = outer[index];
            let share = row as f64 / rows as f64;
            centre + (Vector3::from(point) - Vector3::from(centre)) * share
        };
        let mut out = Vec::with_capacity(2 * rows * outer_len);
        for row in 0..rows {
            for index in 0..outer_len {
                let next = (index + 1) % outer_len;
                let inside = (row_point(row, index), row_point(row, next));
                let outside = (row_point(row + 1, index), row_point(row + 1, next));
                // The innermost row is one point, so its quads are the fan's triangles.
                out.push([inside.0, outside.0, outside.1]);
                if row > 0 {
                    out.push([inside.0, outside.1, inside.1]);
                }
            }
        }
        return Some(out);
    }

    let inner_len = anchors.len() - 1;
    let outermost_inner_share = (rows - 1) as f64 / rows as f64;
    let inner_outer_ring: Vec<Point3> = (0..inner_len)
        .map(|j| {
            let p = outer[anchors[j]];
            centre + (Vector3::from(p) - Vector3::from(centre)) * outermost_inner_share
        })
        .collect();
    for j in 0..inner_len {
        let next_j = (j + 1) % inner_len;
        let mid_inner = Point3::new(
            0.5 * (inner_outer_ring[j].x + inner_outer_ring[next_j].x),
            0.5 * (inner_outer_ring[j].y + inner_outer_ring[next_j].y),
            0.0,
        );
        let bridge_end = outer[anchors[j + 1] % outer_len];
        let mid_bridge = Point3::new(
            0.5 * (inner_outer_ring[j].x + bridge_end.x),
            0.5 * (inner_outer_ring[j].y + bridge_end.y),
            0.0,
        );
        if !inside_parameter_polygon(&outer, inner_outer_ring[j])
            || !inside_parameter_polygon(&outer, mid_inner)
            || !inside_parameter_polygon(&outer, mid_bridge)
        {
            return None;
        }
    }

    let inner_row_point = |row: usize, j: usize| -> Point3 {
        if row == 0 {
            return centre;
        }
        let p = outer[anchors[j]];
        let share = row as f64 / rows as f64;
        centre + (Vector3::from(p) - Vector3::from(centre)) * share
    };
    let inner_rows = rows - 1;
    let mut out = Vec::with_capacity(2 * inner_rows * inner_len + outer_len + inner_len);
    for row in 0..inner_rows {
        for j in 0..inner_len {
            let next = (j + 1) % inner_len;
            let inside = (inner_row_point(row, j), inner_row_point(row, next));
            let outside = (inner_row_point(row + 1, j), inner_row_point(row + 1, next));
            out.push([inside.0, outside.0, outside.1]);
            if row > 0 {
                out.push([inside.0, outside.1, inside.1]);
            }
        }
    }
    for j in 0..inner_len {
        let k0 = anchors[j];
        let k1 = anchors[j + 1];
        let inner_cur = inner_outer_ring[j];
        let inner_next = inner_outer_ring[(j + 1) % inner_len];
        for k in k0..k1 {
            out.push([inner_cur, outer[k % outer_len], outer[(k + 1) % outer_len]]);
        }
        out.push([inner_cur, outer[k1 % outer_len], inner_next]);
    }
    Some(out)
}

/// The area a parameter polygon encloses, signed by its winding.
pub(super) fn signed_parameter_area(points: &[Point3]) -> f64 {
    let mut total = 0.0;
    for index in 0..points.len() {
        let one = points[index];
        let two = points[(index + 1) % points.len()];
        total += one.x * two.y - two.x * one.y;
    }
    total * 0.5
}

/// Whether a point stands inside a parameter polygon, by the crossings of the ray to `+u`.
fn inside_parameter_polygon(points: &[Point3], at: Point3) -> bool {
    let mut inside = false;
    for index in 0..points.len() {
        let one = points[index];
        let two = points[(index + 1) % points.len()];
        if (one.y > at.y) != (two.y > at.y) {
            let crossing = one.x + (at.y - one.y) * (two.x - one.x) / (two.y - one.y);
            if at.x < crossing {
                inside = !inside;
            }
        }
    }
    inside
}

/// The extent a parameter ring spans along one of its own directions.
pub(super) fn parameter_span(rings: &[Vec<Point3>], along_u: bool) -> f64 {
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for ring in rings {
        for point in ring {
            let value = if along_u { point.x } else { point.y };
            low = low.min(value);
            high = high.max(value);
        }
    }
    if low.is_finite() && high.is_finite() && high > low {
        high - low
    } else {
        1.0
    }
}

/// One edge of a parameter-space mesh: two quantised corners in a fixed order.
pub(super) type RimEdge = ((i64, i64), (i64, i64));

/// Chordal-error-driven conforming refinement for trimmed NURBS parameter meshes.
///
/// Only interior (non-rim) edges whose 3D chordal sag or normal turn exceeds tolerance are split,
/// with an explicit per-face triangle budget guard and short-edge isolation for narrow trims.
/// Rim edges are never split, keeping neighboring faces watertight.
pub(super) fn refine_nurbs_parameter_mesh(
    surface: &cadio_model::NurbsSurface,
    triangles: Vec<[Point3; 3]>,
    rim: &BTreeSet<RimEdge>,
    tolerance: Tolerance,
    unwrapped: bool,
    u_start: f64,
    period: f64,
) -> Vec<[Point3; 3]> {
    let max_total = (triangles.len() + MAX_REFINE_TRIANGLES * 2).min(16_384);
    refine_nurbs_parameter_mesh_with_budget(
        surface, triangles, rim, tolerance, unwrapped, u_start, period, max_total, 10,
    )
}

/// Chordal-error-driven conforming refinement with explicit triangle and pass budgets, caching
/// per-vertex NURBS evaluations and already-converged interior edges across passes.
#[allow(clippy::too_many_arguments)]
pub(super) fn refine_nurbs_parameter_mesh_with_budget(
    surface: &cadio_model::NurbsSurface,
    triangles: Vec<[Point3; 3]>,
    rim: &BTreeSet<RimEdge>,
    tolerance: Tolerance,
    unwrapped: bool,
    u_start: f64,
    period: f64,
    max_total_cap: usize,
    max_passes: usize,
) -> Vec<[Point3; 3]> {
    let linear_tol = tolerance.linear().max(1e-12);
    let angular_tol =
        crate::tessellate::grid::tessellation_angular_tolerance(tolerance, linear_tol);
    let max_total = max_total_cap.max(triangles.len());

    let edge_key = |one: Point3, two: Point3| -> RimEdge {
        let (a, b) = (parameter_key(one.x, one.y), parameter_key(two.x, two.y));
        if a < b { (a, b) } else { (b, a) }
    };

    // Lock every rim edge and every edge of any collinear (zero-UV-area) boundary triangle so
    // refinement never splits a boundary chord onto an existing rim vertex and creates duplicate
    // degenerate triangles (`count > 2` in `is_closed`).
    let mut locked = rim.clone();
    let mut locked_vertices: BTreeSet<(i64, i64)> = BTreeSet::new();
    for &(a, b) in rim {
        locked_vertices.insert(a);
        locked_vertices.insert(b);
    }
    for tri in &triangles {
        let area2 = ((tri[1].x - tri[0].x) * (tri[2].y - tri[0].y)
            - (tri[2].x - tri[0].x) * (tri[1].y - tri[0].y))
            .abs();
        let e0 = (tri[1].x - tri[0].x).hypot(tri[1].y - tri[0].y);
        let e1 = (tri[2].x - tri[1].x).hypot(tri[2].y - tri[1].y);
        let e2 = (tri[0].x - tri[2].x).hypot(tri[0].y - tri[2].y);
        let max_e = e0.max(e1).max(e2);
        if area2 <= 1e-10 * max_e * max_e + 1e-16 {
            locked.insert(edge_key(tri[0], tri[1]));
            locked.insert(edge_key(tri[1], tri[2]));
            locked.insert(edge_key(tri[2], tri[0]));
        }
    }

    let mut mesh = triangles;
    let mut eval_cache: BTreeMap<(u64, u64), (Point3, Vector3, Vector3)> = BTreeMap::new();
    let mut eval_cached = |u: f64, v: f64| -> (Point3, Vector3, Vector3) {
        *eval_cache
            .entry((u.to_bits(), v.to_bits()))
            .or_insert_with(|| eval_nurbs_param(surface, u, v, unwrapped, u_start, period))
    };

    // Measure the locked boundary rim's own chordal sag on angularly-converged rim edges (for
    // example circular arcs capped at 512 steps under tight 1e-6 tolerance). Refining interior
    // chords finer than the locked boundary they stitch to cannot reduce geometric error and
    // otherwise blows up narrow curved slivers.
    let mut rim_sag = 0.0_f64;
    let mut seen_rim: BTreeSet<RimEdge> = BTreeSet::new();
    for corners in &mesh {
        for index in 0..3 {
            let (one, two) = (corners[index], corners[(index + 1) % 3]);
            let key = edge_key(one, two);
            if !rim.contains(&key) || !seen_rim.insert(key) {
                continue;
            }
            let (p1, du1, dv1) = eval_cached(one.x, one.y);
            let (p2, du2, dv2) = eval_cached(two.x, two.y);
            let mid_u = 0.5 * (one.x + two.x);
            let mid_v = 0.5 * (one.y + two.y);
            let (pm, dum, dvm) = eval_cached(mid_u, mid_v);
            let angle = max_normal_turn((du1, dv1), (dum, dvm), (du2, dv2));
            if angle <= angular_tol {
                rim_sag = rim_sag.max(point_to_segment_distance(pm, p1, p2));
            }
        }
    }
    let effective_linear_tol = linear_tol.max(rim_sag * 1.05);

    let mut converged: BTreeSet<RimEdge> = BTreeSet::new();
    for pass in 0..max_passes {
        if mesh.is_empty() || mesh.len() >= max_total {
            break;
        }
        // Score every unlockable, unconverged interior edge by its 3D chordal sag and normal turn
        // so coarse high-error spans always refine before tiny dense-hole slivers exhaust
        // `max_total`.
        let mut edge_scores: BTreeMap<RimEdge, f64> = BTreeMap::new();
        for corners in &mesh {
            for index in 0..3 {
                let (one, two) = (corners[index], corners[(index + 1) % 3]);
                let key = edge_key(one, two);
                if locked.contains(&key)
                    || converged.contains(&key)
                    || edge_scores.contains_key(&key)
                {
                    continue;
                }
                let mid_u = 0.5 * (one.x + two.x);
                let mid_v = 0.5 * (one.y + two.y);
                if locked_vertices.contains(&parameter_key(mid_u, mid_v)) {
                    converged.insert(key);
                    continue;
                }
                let (p1, du1, dv1) = eval_cached(one.x, one.y);
                let (p2, du2, dv2) = eval_cached(two.x, two.y);
                let edge_len = p1.distance(p2);
                if edge_len <= effective_linear_tol * 2.0 {
                    converged.insert(key);
                    continue;
                }
                let (pm, dum, dvm) = eval_cached(mid_u, mid_v);
                let sag = point_to_segment_distance(pm, p1, p2);
                let angle = max_normal_turn((du1, dv1), (dum, dvm), (du2, dv2));
                if sag > effective_linear_tol || angle > angular_tol {
                    // Prioritize physical 3D sag * edge_length (proportional to triangle volume
                    // error) so coarse outer dome spans converge across all passes before tiny
                    // dense-rim slivers consume the budget.
                    let score = sag * edge_len + (angle * edge_len * edge_len * 1e-3);
                    edge_scores.insert(key, score);
                } else {
                    converged.insert(key);
                }
            }
        }
        if edge_scores.is_empty() {
            break;
        }
        let passes_left = max_passes - pass;
        let per_pass_budget = (max_total.saturating_sub(mesh.len()) / (2 * passes_left)).max(32);
        let allowed: BTreeSet<RimEdge> = if edge_scores.len() <= per_pass_budget
            && mesh.len() + edge_scores.len() * 2 <= max_total
        {
            edge_scores.keys().copied().collect()
        } else {
            let room = per_pass_budget.min(max_total.saturating_sub(mesh.len()) / 2);
            if room == 0 {
                break;
            }
            let mut ranked: Vec<(RimEdge, f64)> = edge_scores.into_iter().collect();
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            ranked.into_iter().take(room).map(|(k, _)| k).collect()
        };
        let next = split_interior_edges_where(&mesh, &locked, |one, two| {
            allowed.contains(&edge_key(one, two))
        });
        if next.len() == mesh.len() {
            break;
        }
        mesh = next;
    }
    mesh
}

/// Refine a parameter-space mesh until its cells are as small as the patch's own grading asks.
///
/// Ear clipping fills a parameter polygon with a fan over its own boundary, so a curved cap's
/// interior is the plane through its rim and the cap is weighed as a cone. Every **interior** edge
/// is split at its midpoint — one midpoint per edge, shared by both triangles that meet there, so
/// the mesh stays conforming — while a rim edge is never split: its chord is the one the face
/// across the rim draws, and a face cannot refine a rim its neighbour does not.
pub(super) fn refine_parameter_mesh(
    triangles: Vec<[Point3; 3]>,
    rim: &BTreeSet<RimEdge>,
    target: f64,
) -> Vec<[Point3; 3]> {
    let area = |corners: &[Point3; 3]| {
        ((corners[1].x - corners[0].x) * (corners[2].y - corners[0].y)
            - (corners[2].x - corners[0].x) * (corners[1].y - corners[0].y))
            .abs()
            * 0.5
    };
    let mut mesh = triangles;
    // A fan over a rim already has one triangle per rim point, so five levels is a cell far
    // smaller than any rounding this build states; the cap keeps a degenerate patch bounded.
    for _ in 0..7 {
        // Each `split_interior_edges` pass can quadruple the triangle count, so stop before
        // exceeding the ~2,048-triangle per-face interior budget.
        if mesh.is_empty() || mesh.len() > 512 {
            break;
        }
        let mean: f64 = mesh.iter().map(area).sum::<f64>() / mesh.len() as f64;
        if mean <= target {
            break;
        }
        mesh = split_interior_edges(&mesh, rim);
    }
    mesh
}

/// One conforming refinement: every non-rim edge gets its own midpoint, used by both of its sides.
fn split_interior_edges(triangles: &[[Point3; 3]], rim: &BTreeSet<RimEdge>) -> Vec<[Point3; 3]> {
    split_interior_edges_where(triangles, rim, |_, _| true)
}

/// Conforming 1-to-2/3/4 edge refinement for interior edges satisfying `should_split`.
fn split_interior_edges_where<F>(
    triangles: &[[Point3; 3]],
    rim: &BTreeSet<RimEdge>,
    mut should_split: F,
) -> Vec<[Point3; 3]>
where
    F: FnMut(Point3, Point3) -> bool,
{
    let edge = |one: Point3, two: Point3| {
        let (a, b) = (parameter_key(one.x, one.y), parameter_key(two.x, two.y));
        if a < b { (a, b) } else { (b, a) }
    };
    let mut decisions: BTreeMap<RimEdge, bool> = BTreeMap::new();
    let mut midpoints: BTreeMap<RimEdge, Point3> = BTreeMap::new();
    let mut refined = Vec::with_capacity(triangles.len() * 2);
    for corners in triangles {
        let mut split = [false; 3];
        let mut middle = [Point3::new(0.0, 0.0, 0.0); 3];
        for index in 0..3 {
            let (one, two) = (corners[index], corners[(index + 1) % 3]);
            let key = edge(one, two);
            if rim.contains(&key) {
                continue;
            }
            let do_split = *decisions
                .entry(key)
                .or_insert_with(|| should_split(one, two));
            if !do_split {
                continue;
            }
            split[index] = true;
            middle[index] = *midpoints
                .entry(key)
                .or_insert_with(|| Point3::new((one.x + two.x) * 0.5, (one.y + two.y) * 0.5, 0.0));
        }
        // Rotate the triangle so the case reads the same whichever edges were split.
        let turned = match split {
            [true, true, true] | [false, false, false] => 0,
            [true, false, false] => 0,
            [false, true, false] => 1,
            [false, false, true] => 2,
            [true, true, false] | [false, true, true] | [true, false, true] => {
                if !split[2] {
                    0
                } else if !split[0] {
                    1
                } else {
                    2
                }
            }
        };
        let corner = |index: usize| corners[(index + turned) % 3];
        let mid = |index: usize| middle[(index + turned) % 3];
        let split_at = |index: usize| split[(index + turned) % 3];
        let (a, b, c) = (corner(0), corner(1), corner(2));
        match (split_at(0), split_at(1), split_at(2)) {
            (false, false, false) => refined.push([a, b, c]),
            (true, false, false) => {
                let (ab, bc, ca) = (mid(0), mid(1), mid(2));
                let _ = (bc, ca);
                refined.push([a, ab, c]);
                refined.push([ab, b, c]);
            }
            (true, true, false) => {
                let (ab, bc) = (mid(0), mid(1));
                refined.push([a, ab, c]);
                refined.push([ab, b, bc]);
                refined.push([ab, bc, c]);
            }
            (true, true, true) => {
                let (ab, bc, ca) = (mid(0), mid(1), mid(2));
                refined.push([a, ab, ca]);
                refined.push([ab, b, bc]);
                refined.push([ca, bc, c]);
                refined.push([ab, bc, ca]);
            }
            _ => unreachable!("the rotation states every split pattern"),
        }
    }
    refined
}

/// A patch face whose rim runs a whole turn of the patch's closed direction: a band between the rim and
/// the patch's own boundary row.
///
/// The rim's own samples are the band's near row, so the chord this face draws on the rim is the chord
/// its neighbour draws. Which boundary the band runs to is the **left of the rim's traversal**: with
/// `(u, v, n)` right-handed, material on the left of a rim that advances in `+u` lies at `v` above it.
pub(super) fn patch_band(
    surface: &cadio_model::NurbsSurface,
    rim: &[Point3],
    rim3d: &[Point3],
    sense: Sense,
    tolerance: Tolerance,
) -> Option<Vec<Triangle>> {
    if rim.len() < 3 || rim3d.len() != rim.len() {
        return None;
    }
    let (us, vs) = surface.domain();
    // A patch's own `u` need not be an angle — this hemisphere's is a fraction of a turn — so the
    // question is whether the surface *closes* along it, not what its span equals.
    if !crate::nurbs_intersect::closes_along(surface, true) {
        return None;
    }
    // And the rim has to run that closed direction **once**. A rim that turns only part of the way
    // bounds an interior region of the chart, and a band drawn from it fills the rest of the patch
    // — which weighs a lune as the whole patch it was cut from.
    let period = us[1] - us[0];
    if period.abs() <= 1e-12 {
        return None;
    }
    let mut turn = 0.0;
    for index in 0..rim.len() {
        let mut step = rim[(index + 1) % rim.len()].x - rim[index].x;
        while step > period * 0.5 {
            step -= period;
        }
        while step < -period * 0.5 {
            step += period;
        }
        turn += step;
    }
    if (turn.abs() - period.abs()).abs() > period.abs() * 0.25 {
        return None;
    }
    let radiate = us[1] - us[0];
    let across = (vs[1] - vs[0]).abs();
    if radiate.abs() <= 1e-12 || across <= 0.0 {
        return None;
    }
    // The retained region is on the left in the oriented chart. Turning
    // a carrier over reverses the radial direction as well as its normal.
    let side = usize::from(turn * sense.sign() > 0.);
    let far = vs[side];
    // The last row of a polar band is one vertex (including two-pole surfaces such as ellipsoids).
    // Evaluating it at different longitudes can produce a sliver triangle at every spoke.
    let pole = crate::nurbs::collapsed(surface, true, side)
        .then(|| crate::nurbs::evaluate(surface, us[0], far).0);

    // The band's chord error is what sets the rows: a step of `across / ROWS` of the parameter is what
    // the mass term reads as a few parts in a thousand.
    let rows = (((across * 1024.0).sqrt() as usize).clamp(8, 64)).max(8);
    let mut triangles = Vec::with_capacity(rim.len() * rows * 2);
    let point_at = |u: f64, v: f64| crate::nurbs::evaluate(surface, u, v).0;
    let push = |corners: [Point3; 3],
                parameters: [(f64, f64); 3],
                triangles: &mut Vec<Triangle>| {
        if (corners[1] - corners[0])
            .cross(corners[2] - corners[0])
            .length()
            <= 1e-18
        {
            return;
        }
        // Each triangle is oriented by the surface's own normal at its own parameters: one `facing` for
        // the whole band is a normal at one point, and where that point's normal is degenerate the
        // fallback leaves the band half one way and half the other, cancelling the mass term.
        // Average inside one chart period. A chord crossing the seam
        // otherwise samples the normal on the opposite side of the patch.
        let u0 = parameters[0].0;
        let offset = |u: f64| {
            let delta = u - u0;
            delta - period * (delta / period).round()
        };
        let middle = u0 + (offset(parameters[1].0) + offset(parameters[2].0)) / 3.;
        let u = us[0] + (middle - us[0]).rem_euclid(period);
        let v = (parameters[0].1 + parameters[1].1 + parameters[2].1) / 3.;
        let mut facing = crate::nurbs::normal(surface, u, v).unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        if sense == Sense::Reversed {
            facing = facing * -1.0;
        }
        triangles.push(oriented(corners[0], corners[1], corners[2], facing));
    };
    for index in 0..rim.len() {
        let next = (index + 1) % rim.len();
        let (u0, v0) = (rim[index].x, rim[index].y);
        let (u1, v1) = (rim[next].x, rim[next].y);
        let mut one = (u0, v0);
        let mut two = (u1, v1);
        let mut one_point = rim3d[index];
        let mut two_point = rim3d[next];
        for row in 1..=rows {
            let share = row as f64 / rows as f64;
            let a = (u0, v0 + (far - v0) * share);
            let b = (u1, v1 + (far - v1) * share);
            if row == rows
                && let Some(pole) = pole
            {
                push([one_point, two_point, pole], [one, two, b], &mut triangles);
                break;
            }
            let a_point = point_at(a.0, a.1);
            let b_point = point_at(b.0, b.1);
            push(
                [one_point, two_point, b_point],
                [one, two, b],
                &mut triangles,
            );
            push([one_point, b_point, a_point], [one, b, a], &mut triangles);
            one = a;
            two = b;
            one_point = a_point;
            two_point = b_point;
        }
    }
    let _ = tolerance;
    Some(triangles)
}

/// A parameter, quantised so a loop's sample can be recognised again after triangulation.
pub(super) fn parameter_key(u: f64, v: f64) -> (i64, i64) {
    ((u * 1e9).round() as i64, (v * 1e9).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk_rim(count: usize) -> Vec<Point3> {
        (0..count)
            .map(|i| {
                let angle = std::f64::consts::TAU * i as f64 / count as f64;
                Point3::new(0.5 + 0.4 * angle.cos(), 0.5 + 0.4 * angle.sin(), 0.)
            })
            .collect()
    }

    #[test]
    fn uneven_samples_leave_no_large_angular_holes_in_the_inner_ring() {
        // A square pyramid with a collapsed first row. Pack 1024 samples into
        // the first sixteenth of a turn. Check both sparse and dense sampling
        // elsewhere, starting between sectors to exercise the closing strip.
        let base = [(1., 0.), (0., 1.), (-1., 0.), (0., -1.), (1., 0.)];
        let patch = cadio_model::NurbsSurface::new(
            1,
            1,
            base.map(|(x, y)| vec![Point3::new(0., 0., 1.), Point3::new(x, y, 0.)])
                .to_vec(),
            vec![vec![1.; 2]; 5],
            vec![0., 0., 1., 2., 3., 4., 4.],
            vec![0., 0., 1., 1.],
        )
        .expect("pyramid");
        let chart =
            crate::nurbs::PolarDisk::new(&patch, cadio_model::Sense::Forward).expect("disk");
        for steps in [8, 64] {
            let rim: Vec<_> = (0..1024 + 15 * steps)
                .map(|i| {
                    let sector = if i < 1024 {
                        i as f64 / 1024.
                    } else {
                        1. + (i - 1024) as f64 / steps as f64
                    };
                    let angle = 2.5_f64.to_radians() + std::f64::consts::TAU * sector / 16.;
                    Point3::new(angle.cos(), angle.sin(), 0.)
                })
                .collect();
            let anchors = dense_anchors(&rim, Some(&chart));
            assert_eq!(anchors.first(), Some(&0));
            assert_eq!(anchors.last(), Some(&rim.len()));
            assert!(anchors.len() <= INNER_RING_TARGET + 10);
            for pair in anchors.windows(2) {
                let [start, end] = [pair[0], pair[1]];
                assert!(start < end);
                let chord = rim[start].distance(rim[end % rim.len()]);
                // Retain angular coverage to within four degrees on a unit disk.
                assert!(
                    chord < 2. * 2_f64.to_radians().sin(),
                    "angular hole at spoke {start}"
                );
            }
        }
    }

    #[test]
    fn compact_rings_preserve_area_winding_and_the_triangle_budget() {
        // A compact ring has 192 spokes. With the last rim there is
        // space for exactly seven additional rows of 192 quads each.
        for (count, mode, expected) in [
            (600, RingRows::Chordal(2), 1800),
            (601, RingRows::Chordal(1), 601),
            (601, RingRows::AreaTarget(0.0003), 601 + 4 * 192),
            (
                MAX_FACE_TRIANGLES - 14 * 192,
                RingRows::Chordal(48),
                MAX_FACE_TRIANGLES,
            ),
        ] {
            let rim = disk_rim(count);
            let triangles = ring_fill(&rim, mode).expect("convex rim");
            assert_eq!(triangles.len(), expected, "{count} rim samples");
            let area: f64 = triangles
                .iter()
                .map(|[a, b, c]| {
                    let signed = (*b - *a).cross(*c - *a).z / 2.;
                    assert!(signed > 0.);
                    signed
                })
                .sum();
            assert!((area - signed_parameter_area(&rim)).abs() < 1e-11);
        }
    }

    #[test]
    fn a_curved_patch_keeps_radial_resolution_until_the_rim_is_dense() {
        // z = 4uv has radial curvature away from the coordinate axes.
        // With a tight chord tolerance, both budgets should be saturated.
        let saddle = cadio_model::NurbsSurface::new(
            1,
            1,
            [0., 1.]
                .map(|u| vec![Point3::new(u, 0., 0.), Point3::new(u, 1., 4. * u)])
                .to_vec(),
            vec![vec![1.; 2]; 2],
            vec![0., 0., 1., 1.],
            vec![0., 0., 1., 1.],
        )
        .expect("bilinear patch");
        for (count, expected) in [(2, 1), (3, 96), (600, 96), (601, 48)] {
            let rim = disk_rim(count);
            let rows = chordal_ring_rows(&saddle, &rim, 4, Tolerance::for_scale(1.), false, 0., 1.);
            assert_eq!(rows, expected, "{count} rim samples");
        }
        // At coarser tolerance the requested iso density sets the floor.
        let coarse = Tolerance::stated(0.01, 0.1, 0.1).expect("coarse tolerance");
        assert_eq!(
            chordal_ring_rows(&saddle, &disk_rim(32), 48, coarse, false, 0., 1.),
            24
        );
    }

    #[test]
    fn ring_fill_rejects_concave_and_collinear_kernel_polygons() {
        // C-shaped concave polygon whose bounding-box center `(1.5, 0.0)` sits collinear with both
        // vertical notch walls at `u = 1.5` (regression for H02 concave cylindrical faces).
        let c_shape = vec![
            Point3::new(0.0, -20.0, 0.0),
            Point3::new(1.5, -20.0, 0.0),
            Point3::new(1.5, -18.0, 0.0),
            Point3::new(3.0, -18.0, 0.0),
            Point3::new(3.0, 18.0, 0.0),
            Point3::new(1.5, 18.0, 0.0),
            Point3::new(1.5, 20.0, 0.0),
            Point3::new(0.0, 20.0, 0.0),
        ];
        assert!(
            ring_fill(&c_shape, RingRows::Chordal(8)).is_none(),
            "concave polygon with collinear bbox center must defer to ear-clipping"
        );

        // Convex rectangle still succeeds cleanly.
        let rect = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(2.0, 4.0, 0.0),
            Point3::new(0.0, 4.0, 0.0),
        ];
        assert!(ring_fill(&rect, RingRows::Chordal(4)).is_some());
    }
}
