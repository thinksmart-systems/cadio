use super::*;

/// Triangulate a trimmed `SurfaceDef::Torus` face from its boundary rings so shared edges keep
/// the exact vertices drawn by adjacent planar or analytic faces.
pub(super) fn trimmed_torus(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Option<Vec<Triangle>>, KernelError> {
    trimmed_parameter_surface(
        body, face, surface, domain, sense, edge_cache, tolerance, true,
    )
}

/// Triangulate a trimmed `SurfaceDef::Revolution` face from its boundary rings so shared edges
/// keep the exact vertices drawn by adjacent planar or analytic faces.
pub(super) fn trimmed_revolution(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Option<Vec<Triangle>>, KernelError> {
    trimmed_parameter_surface(
        body, face, surface, domain, sense, edge_cache, tolerance, false,
    )
}

/// Triangulate a loop-trimmed periodic parameter surface (`Torus` or `Revolution`) from its
/// boundary rings so shared edges keep exact vertices.
#[allow(clippy::too_many_arguments)]
pub(super) fn trimmed_parameter_surface(
    body: &Body,
    face: &cadio_model::Face,
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
    unwrap_v: bool,
) -> Result<Option<Vec<Triangle>>, KernelError> {
    let mut rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.is_empty() {
        return Ok(None);
    }
    let tau = std::f64::consts::TAU;
    let unwrap_into =
        |value: f64, previous: Option<f64>, low: f64, high: f64, period: f64| -> f64 {
            let half = 0.5 * period;
            let mut angle = value;
            match previous {
                Some(prev) => {
                    while angle - prev > half {
                        angle -= period;
                    }
                    while prev - angle > half {
                        angle += period;
                    }
                }
                None => {
                    let mid = 0.5 * (low + high);
                    while angle - mid > half {
                        angle -= period;
                    }
                    while mid - angle > half {
                        angle += period;
                    }
                }
            }
            angle
        };
    let (period_u, period_v) = crate::surface_eval::SurfaceEval::period(surface);
    let mut max_admit = 1e-2_f64.max(face.tolerance.linear() * 2.0);
    for c in face.loops.iter().flat_map(|l| &l.coedges) {
        if let Some(edge) = body.edge(c.edge) {
            max_admit = max_admit.max(edge.tolerance.linear() * 2.0);
        }
    }
    let mut parameter: Vec<Vec<Point3>> = Vec::with_capacity(rings.len());
    for ring in &rings {
        let mut loop_ = Vec::with_capacity(ring.len());
        let mut prev_u: Option<f64> = None;
        let mut prev_v: Option<f64> = None;
        for point in ring {
            let mut admitted = tolerance.linear().max(1e-12);
            let inverted = loop {
                match crate::surface_eval::SurfaceEval::invert(
                    surface,
                    *point,
                    Some(domain),
                    admitted,
                ) {
                    Some(found) => break Some(found),
                    None if admitted < max_admit => admitted = (admitted * 10.0).min(max_admit),
                    None => break None,
                }
            }
            .or_else(|| {
                crate::surface_eval::SurfaceEval::closest_point(
                    surface,
                    *point,
                    Some(domain),
                    max_admit,
                )
                .filter(|proj| proj.distance <= max_admit)
                .map(|proj| (proj.u, proj.v))
            });
            let Some((raw_u, raw_v)) = inverted else {
                return Ok(None);
            };
            let u = if let Some(pu) = period_u {
                unwrap_into(raw_u, prev_u, domain.u0, domain.u1, pu)
            } else {
                raw_u
            };
            let v = if unwrap_v {
                unwrap_into(raw_v, prev_v, domain.v0, domain.v1, period_v.unwrap_or(tau))
            } else {
                raw_v
            };
            prev_u = Some(u);
            prev_v = Some(v);
            loop_.push(Point3::new(u, v, 0.0));
        }
        if loop_.len() < 3 {
            return Ok(None);
        }
        parameter.push(loop_);
    }
    if period_u.is_some()
        && let Some(band_tris) =
            trimmed_periodic_band(surface, domain, sense, &rings, &parameter, tolerance)
    {
        return Ok(Some(band_tris));
    }
    if period_u.is_some()
        && face.loops.len() == 1
        && let Some((seam_rings, seam_params)) =
            split_seam_periodic_rings(body, face, &rings[0], &parameter[0], edge_cache, tolerance)
        && let Some(band_tris) =
            trimmed_periodic_band(surface, domain, sense, &seam_rings, &seam_params, tolerance)
    {
        return Ok(Some(band_tris));
    }
    if let Some(period) = period_u {
        open_perforated_band(&mut rings, &mut parameter, period);
        // Align every closed inner hole loop's `u` coordinate into `parameter[0]`'s `[u_min, u_max]`
        // chart window (both for seam-split full-period cylinders and partial cylindrical sectors
        // where the outer and inner loops started unwrapping on opposite sides of the seam).
        if parameter.len() >= 2 {
            let outer_min = parameter[0]
                .iter()
                .map(|p| p.x)
                .fold(f64::INFINITY, f64::min);
            let outer_max = parameter[0]
                .iter()
                .map(|p| p.x)
                .fold(f64::NEG_INFINITY, f64::max);
            let outer_mid = 0.5 * (outer_min + outer_max);
            for hole in parameter.iter_mut().skip(1) {
                let h_min = hole.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
                let h_max = hole.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
                if (h_max - h_min) < period * 0.75 {
                    let h_mid = 0.5 * (h_min + h_max);
                    let shift = ((outer_mid - h_mid) / period).round() * period;
                    if shift != 0.0 {
                        for p in hole.iter_mut() {
                            p.x += shift;
                        }
                    }
                }
            }
        }
    }
    if parameter.len() == 1 && signed_parameter_area(&parameter[0]).abs() <= 1e-12 {
        return Ok(None);
    }
    let (span_u, span_v) = (
        parameter_span(&parameter, true),
        parameter_span(&parameter, false),
    );
    if span_u <= 1e-12 || span_v <= 1e-12 {
        return Ok(None);
    }
    let mut originals: std::collections::BTreeMap<(i64, i64), Point3> =
        std::collections::BTreeMap::new();
    for (ring, points) in parameter.iter().zip(&rings) {
        for (point, stated) in ring.iter().zip(points) {
            originals.insert(parameter_key(point.x, point.y), *stated);
        }
    }
    let extent = domain_extent(surface, domain);
    let (u_steps, v_steps) = match surface {
        SurfaceDef::Torus {
            major_radius,
            minor_radius,
            ..
        } => {
            // Each interior point contributes two triangles. Leave room for every
            // rim edge, including the two bridges per hole, before sizing the grid.
            let boundary =
                parameter.iter().map(Vec::len).sum::<usize>() + 2 * (parameter.len() - 1);
            let free = super::refine::MAX_FACE_TRIANGLES.saturating_sub(boundary) / 2;
            let per_turn = free.isqrt();
            let steps = |radius, span: f64| {
                let count = steps_for(radius, tolerance).min(per_turn);
                (count as f64 * span / tau)
                    .ceil()
                    .clamp(4., per_turn.max(4) as f64) as usize
            };
            (
                steps(major_radius.abs() + minor_radius.abs(), span_u),
                steps(*minor_radius, span_v),
            )
        }
        SurfaceDef::Cylinder { radius, .. } => {
            let su = ((steps_for(*radius, tolerance) as f64) * span_u / tau).ceil() as usize;
            (su.clamp(4, 32), 2)
        }
        SurfaceDef::Cone { .. } => {
            let su = (patch_steps_of(extent, tolerance) as f64 * span_u / tau).ceil() as usize;
            (su.clamp(4, 32), 2)
        }
        SurfaceDef::Extrusion { .. } => {
            let su = (patch_steps_of(extent, tolerance) as f64 * span_u).ceil() as usize;
            (su.clamp(4, 32), 2)
        }
        _ => {
            let s = patch_steps_of(extent, tolerance).clamp(2, 48);
            (s, s)
        }
    };
    let target = (span_u * span_v / (2 * u_steps * v_steps) as f64).max(1e-300);
    let area_floor = 1e-18 * extent * extent;
    let filled = match (surface, parameter.as_slice()) {
        (SurfaceDef::Torus { .. }, _) => {
            let mesh = angular_grid(&parameter, u_steps, v_steps).ok_or_else(|| {
                KernelError::unsupported(
                    Capability::MassProperties,
                    "the parameter grid could not preserve all trim edges",
                )
            })?;
            Some(mesh)
        }
        (
            SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } | SurfaceDef::Extrusion { .. },
            [ring],
        ) => ring_fill(ring, RingRows::Chordal(u_steps)),
        (_, [ring]) => ring_fill(ring, RingRows::AreaTarget(target)),
        _ => None,
    };
    let corners = match filled {
        Some(corners) => corners,
        None => {
            let clipped = triangulate_rings(&parameter, Vector3::new(0.0, 0.0, 1.0))?;
            let mut rim: BTreeSet<RimEdge> = BTreeSet::new();
            for ring in &parameter {
                for index in 0..ring.len() {
                    let one = parameter_key(ring[index].x, ring[index].y);
                    let next = ring[(index + 1) % ring.len()];
                    let two = parameter_key(next.x, next.y);
                    rim.insert(if one < two { (one, two) } else { (two, one) });
                }
            }
            refine_parameter_mesh(
                clipped
                    .into_iter()
                    .map(|triangle| [triangle.a, triangle.b, triangle.c])
                    .collect(),
                &rim,
                target,
            )
        }
    };
    let mut triangles = Vec::with_capacity(corners.len());
    for corners in corners {
        let mut placed = [Point3::new(0.0, 0.0, 0.0); 3];
        for (slot, corner) in corners.iter().enumerate() {
            let key = parameter_key(corner.x, corner.y);
            placed[slot] = match originals.get(&key) {
                Some(point) => *point,
                None => crate::surface_eval::SurfaceEval::eval(surface, corner.x, corner.y).point,
            };
        }
        let mut triangle = Triangle {
            a: placed[0],
            b: placed[1],
            c: placed[2],
        };
        if sense == Sense::Reversed {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
        if triangle.area_vector().length() > area_floor {
            triangles.push(triangle);
        }
    }
    Ok(Some(triangles))
}

type SeamRingPair = (Vec<Vec<Point3>>, Vec<Vec<Point3>>);

/// Split a single loop containing repeated seam edges (traversed both forward and reversed)
/// into two periodic rings and their unwrapped `(u, v)` parameter coordinates.
fn split_seam_periodic_rings(
    body: &Body,
    face: &cadio_model::Face,
    outer: &[Point3],
    uv: &[Point3],
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<SeamRingPair> {
    let loop_ = face.loops.first()?;
    let mut dir_seen: BTreeMap<EntityId, (bool, bool)> = BTreeMap::new();
    for c in &loop_.coedges {
        let entry = dir_seen.entry(c.edge).or_insert((false, false));
        match c.sense {
            Sense::Forward => entry.0 = true,
            Sense::Reversed => entry.1 = true,
        }
    }
    let seam_edges: BTreeSet<EntityId> = dir_seen
        .into_iter()
        .filter_map(|(id, (f, r))| (f && r).then_some(id))
        .collect();
    if seam_edges.is_empty() {
        return None;
    }

    // Group contiguous non-seam coedges (wrapping around the loop if needed).
    let n = loop_.coedges.len();
    let first_seam = loop_
        .coedges
        .iter()
        .position(|c| seam_edges.contains(&c.edge))?;
    let mut chains: Vec<Vec<&cadio_model::Coedge>> = Vec::new();
    let mut current: Vec<&cadio_model::Coedge> = Vec::new();
    for offset in 0..n {
        let c = &loop_.coedges[(first_seam + 1 + offset) % n];
        if seam_edges.contains(&c.edge) {
            if !current.is_empty() {
                chains.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        chains.push(current);
    }
    if chains.len() != 2 {
        return None;
    }

    let mut rings = Vec::with_capacity(2);
    let mut params = Vec::with_capacity(2);
    for chain in chains {
        let pts = super::rings::ring_of_chain_cached(body, chain, edge_cache, tolerance);
        if pts.len() < 3 {
            return None;
        }
        // Read the subchain from the continuous outer wire. Unwrapping
        // the rims separately can choose the complementary band in v.
        let n = outer.len();
        let start = (0..n).find(|&i| {
            pts.iter()
                .enumerate()
                .all(|(j, p)| p.distance(outer[(i + j) % n]) <= tolerance.linear())
        })?;
        let uv_loop = (0..pts.len()).map(|j| uv[(start + j) % n]).collect();
        rings.push(pts);
        params.push(uv_loop);
    }
    Some((rings, params))
}

/// Join two rims that wind around a closed u direction, preserving cached boundary vertices.
pub(super) fn trimmed_periodic_band(
    surface: &SurfaceDef,
    domain: cadio_model::Domain,
    sense: Sense,
    rings: &[Vec<Point3>],
    parameter: &[Vec<Point3>],
    tolerance: Tolerance,
) -> Option<Vec<Triangle>> {
    if rings.len() != 2 || parameter.len() != 2 {
        return None;
    }
    let tau = crate::surface_eval::SurfaceEval::period(surface)
        .0
        .unwrap_or(match surface {
            SurfaceDef::Nurbs(_) => domain.u1 - domain.u0,
            _ => std::f64::consts::TAU,
        });
    let ring_turn = |ring: &[Point3]| -> f64 {
        let mut turn = 0.0;
        for i in 0..ring.len() {
            let step = ring[(i + 1) % ring.len()].x - ring[i].x;
            turn += step - tau * (step / tau).round();
        }
        turn
    };
    let turn0 = ring_turn(&parameter[0]);
    let turn1 = ring_turn(&parameter[1]);
    if (turn0.abs() - tau).abs() > tau * 0.25 || (turn1.abs() - tau).abs() > tau * 0.25 {
        return None;
    }

    let normalize_ring = |pts3d: &[Point3], uv: &[Point3], turn: f64| -> Vec<(f64, f64, Point3)> {
        let mut out: Vec<(f64, f64, Point3)> = uv
            .iter()
            .zip(pts3d.iter())
            .map(|(p, p3)| ((p.x - domain.u0).rem_euclid(tau), p.y, *p3))
            .collect();
        if turn < 0.0 {
            out.reverse();
        }
        if let Some((min_idx, _)) = out
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0))
        {
            out.rotate_left(min_idx);
        }
        out
    };
    let ring0 = normalize_ring(&rings[0], &parameter[0], turn0);
    let ring1 = normalize_ring(&rings[1], &parameter[1], turn1);
    // Interpolating a height at each longitude requires a graph.
    // A vertical run or a return in U can fold the strip over itself.
    // Keep those runs in the full chart for triangulation.
    if [&ring0, &ring1].into_iter().any(|r| {
        r.len() < 3
            || !r.is_sorted_by(|a, b| a.0 + tolerance.angular() < b.0)
            || r[r.len() - 1].0 + tolerance.angular() >= r[0].0 + tau
    }) {
        return None;
    }

    let v0_avg = ring0.iter().map(|x| x.1).sum::<f64>() / ring0.len() as f64;
    let v1_avg = ring1.iter().map(|x| x.1).sum::<f64>() / ring1.len() as f64;
    let v_span = (v1_avg - v0_avg).abs();
    if v_span <= 1e-12 {
        return None;
    }

    // Within one quadrant both radius and height are monotone, so
    // the compact band grid can use the two rims as its bounds. A
    // return between the rims can hide a whole lobe from that grid.
    let quarter = std::f64::consts::FRAC_PI_2;
    let (low, high) = parameter
        .iter()
        .flatten()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.y), hi.max(p.y))
        });
    let turns = ((low + tolerance.angular()) / quarter).floor()
        < ((high - tolerance.angular()) / quarter).floor();
    let columns = ring0.len().max(ring1.len()).clamp(16, 132);
    // Even a monotone meridian can belong to a thin lens. If the
    // longitudinal chord error exceeds the bow across the whole
    // meridian, the two walls can turn inside out between their rims.
    let sag = |angle: f64| 2. * (angle * 0.25).sin().powi(2);
    let (u_int, v_steps) = match surface {
        SurfaceDef::Torus {
            major_radius,
            minor_radius,
            ..
        } if turns
            || (major_radius.abs() + minor_radius.abs()) * sag(tau / columns as f64)
                > minor_radius.abs() * sag(high - low) =>
        {
            // Each interior grid vertex adds two triangles. Balance the
            // angular steps on both axes within the remaining budget.
            let budget =
                super::refine::MAX_FACE_TRIANGLES.saturating_sub(ring0.len() + ring1.len()) / 2;
            let fraction = (high - low) / tau;
            // A slender circular segment loses about 1 / n² of its
            // area to n chords, even when its angle is very small.
            let rows = ((budget as f64 * fraction).sqrt() as usize).max(32);
            let v = ((steps_for(*minor_radius, tolerance) as f64 * fraction).ceil() as usize)
                .clamp(32, rows)
                .min(budget / 16 + 1);
            let u = steps_for(major_radius.abs() + minor_radius.abs(), tolerance)
                .max(ring0.len().max(ring1.len()))
                .clamp(16, (budget / (v - 1).max(1)).max(16));
            (u, v)
        }
        // A cylinder or extrusion is straight along each generator. Stitch its
        // cached rims directly. A coarser interior ring would flatten
        // the wall between two accurately sampled openings.
        SurfaceDef::Cylinder { .. } | SurfaceDef::Extrusion { .. } => (0, 1),
        _ => {
            let p_a = crate::surface_eval::SurfaceEval::eval(surface, domain.u0, v0_avg).point;
            let p_b =
                crate::surface_eval::SurfaceEval::eval(surface, domain.u0, 0.5 * (v0_avg + v1_avg))
                    .point;
            let p_c = crate::surface_eval::SurfaceEval::eval(surface, domain.u0, v1_avg).point;
            let chord = p_a.distance(p_c);
            let arc_est = p_a.distance(p_b) + p_b.distance(p_c);
            let bow = (arc_est - chord).max(0.0);
            let steps = if bow <= tolerance.linear() * 0.5 {
                4
            } else {
                let m = (arc_est / tolerance.linear().max(1e-9)).sqrt().ceil() as usize;
                m.clamp(4, 19)
            };
            (columns, steps)
        }
    };
    let sample_v = |ring: &[(f64, f64, Point3)], u: f64| -> f64 {
        let n = ring.len();
        let pos = ring.partition_point(|x| x.0 <= u);
        let (prev_idx, next_idx) = if pos == 0 || pos >= n {
            (n - 1, 0)
        } else {
            (pos - 1, pos)
        };
        let u0 = ring[prev_idx].0;
        let mut u1 = ring[next_idx].0;
        if u1 <= u0 {
            u1 += tau;
        }
        let mut u_q = u;
        if u_q < u0 {
            u_q += tau;
        }
        let span = u1 - u0;
        let t = if span > 1e-12 {
            ((u_q - u0) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        ring[prev_idx].1 * (1.0 - t) + ring[next_idx].1 * t
    };

    let mut rows: Vec<Vec<(f64, f64, Point3)>> = Vec::with_capacity(v_steps + 1);
    rows.push(ring0);
    for step in 1..v_steps {
        let t = step as f64 / v_steps as f64;
        let mut row = Vec::with_capacity(u_int);
        for k in 0..u_int {
            let u_local = tau * (k as f64 / u_int as f64);
            let v = sample_v(&rows[0], u_local) * (1.0 - t) + sample_v(&ring1, u_local) * t;
            let p = crate::surface_eval::SurfaceEval::eval(surface, domain.u0 + u_local, v).point;
            row.push((u_local, v, p));
        }
        rows.push(row);
    }
    rows.push(ring1);

    let mut triangles =
        Vec::with_capacity(v_steps * u_int * 2 + rows[0].len() + rows[v_steps].len());
    for r in 0..v_steps {
        stitch_periodic_rings(
            surface,
            domain.u0,
            sense,
            &rows[r],
            &rows[r + 1],
            tau,
            &mut triangles,
        );
    }
    Some(triangles)
}

/// Stitch two `u`-periodic rings into a conformal triangle strip oriented by `surface` normal.
fn stitch_periodic_rings(
    surface: &SurfaceDef,
    u_origin: f64,
    sense: Sense,
    a: &[(f64, f64, Point3)],
    b_in: &[(f64, f64, Point3)],
    tau: f64,
    out: &mut Vec<Triangle>,
) {
    let n_a = a.len();
    let n_b = b_in.len();
    let mut b = b_in.to_vec();
    let ang_dist = |x: f64, y: f64| -> f64 {
        let d = (x - y).abs();
        d.min(tau - d)
    };
    if let Some((best_j, _)) = b
        .iter()
        .enumerate()
        .min_by(|(_, p), (_, q)| ang_dist(p.0, a[0].0).total_cmp(&ang_dist(q.0, a[0].0)))
    {
        b.rotate_left(best_j);
    }
    let shift = ((a[0].0 - b[0].0) / tau).round() * tau;
    for item in &mut b {
        item.0 += shift;
    }
    for j in 1..n_b {
        while b[j].0 < b[j - 1].0 - tau * 0.5 {
            b[j].0 += tau;
        }
        if b[j].0 < b[j - 1].0 {
            b[j].0 = b[j - 1].0;
        }
    }

    let u_a = |i: usize| if i < n_a { a[i].0 } else { a[0].0 + tau };
    let u_b = |j: usize| if j < n_b { b[j].0 } else { b[0].0 + tau };

    let mut push_tri = |p0: (f64, f64, Point3), p1: (f64, f64, Point3), p2: (f64, f64, Point3)| {
        if (p1.2 - p0.2).cross(p2.2 - p0.2).length() <= 1e-18 {
            return;
        }
        let u_mid = u_origin + ((p0.0 + p1.0 + p2.0) / 3.0).rem_euclid(tau);
        let v_mid = (p0.1 + p1.1 + p2.1) / 3.0;
        let mut facing = crate::surface_eval::SurfaceEval::eval(surface, u_mid, v_mid).normal;
        if facing == Vector3::ZERO {
            facing = (p1.2 - p0.2).cross(p2.2 - p0.2);
        }
        if sense == Sense::Reversed {
            facing = facing * -1.0;
        }
        out.push(oriented(p0.2, p1.2, p2.2, facing));
    };

    let (mut i, mut j) = (0usize, 0usize);
    let pt_a = |idx: usize| (u_a(idx), a[idx % n_a].1, a[idx % n_a].2);
    let pt_b = |idx: usize| (u_b(idx), b[idx % n_b].1, b[idx % n_b].2);
    while i < n_a || j < n_b {
        if i == n_a {
            push_tri(pt_a(n_a), pt_b(j), pt_b(j + 1));
            j += 1;
        } else if j == n_b {
            push_tri(pt_a(i), pt_a(i + 1), pt_b(n_b));
            i += 1;
        } else if u_a(i + 1) <= u_b(j + 1) {
            push_tri(pt_a(i), pt_a(i + 1), pt_b(j));
            i += 1;
        } else {
            push_tri(pt_a(i), pt_b(j + 1), pt_b(j));
            j += 1;
        }
    }
}

/// Cut a periodic band along a generator clear of all its holes. In the
/// unwrapped chart each winding rim is an open chain, not a polygon. Walk both
/// chains and both copies of the seam as one outer wire. Keep every 3D sample
/// so the adjoining caps and hole walls use exactly the same chords.
fn open_perforated_band(rings: &mut Vec<Vec<Point3>>, uv: &mut Vec<Vec<Point3>>, period: f64) {
    if uv.len() < 2 {
        return;
    }
    let mut rims = Vec::new();
    let mut holes = Vec::new();
    for (i, ring) in uv.iter().enumerate() {
        let (Some(first), Some(last)) = (ring.first(), ring.last()) else {
            return;
        };
        let turns = ((last.x - first.x) / period).round();
        if turns.abs() == 1. {
            rims.push((i, turns));
        } else if turns == 0. {
            let min = ring.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let max = ring.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
            holes.push((i, min, max));
        } else {
            return;
        }
    }
    let [(first, _), (second, _)] = rims.as_slice() else {
        return;
    };
    // Choose an existing pair of vertices. A new seam sample would create
    // a T junction on the adjacent face.
    let angle = |x: f64, seam: f64| {
        let a = (x - seam).rem_euclid(period);
        if a.min(period - a) < period * 1e-12 {
            0.
        } else {
            a
        }
    };
    let hole_clear = |x_lo: f64, x_hi: f64| -> bool {
        let span = x_hi - x_lo;
        !holes.iter().any(|&(_, h_lo, h_hi)| {
            let h_span = h_hi - h_lo;
            // Overlap test on the circle `S¹` of circumference `period`.
            let d1 = (x_lo - h_lo).rem_euclid(period);
            let d2 = (h_lo - x_lo).rem_euclid(period);
            d1 <= h_span || d2 <= span
        })
    };
    let exact_seam = uv[*first].iter().enumerate().find_map(|(start, p)| {
        let x = p.x;
        if !hole_clear(x, x) {
            return None;
        }
        let other = uv[*second].iter().position(|q| angle(q.x, x) == 0.)?;
        Some(([x, x], [start, other]))
    });
    // When the two rims come from dissimilar curves (e.g. a NURBS saddle rim and a circular rim),
    // no two cached vertices need share an identical longitude. Pick the closest vertex pair across
    // the two rims whose angular interval stays strictly inside a hole-free gap so every bridge
    // endpoint remains an existing cached vertex with zero T-junctions.
    let best_bridge = exact_seam.or_else(|| {
        let mut best: Option<(f64, [f64; 2], [usize; 2])> = None;
        for (start, p) in uv[*first].iter().enumerate() {
            let xa = p.x;
            if !hole_clear(xa, xa) {
                continue;
            }
            for (other, q) in uv[*second].iter().enumerate() {
                let mut xb = q.x + ((xa - q.x) / period).round() * period;
                if (xb - xa).abs() > period * 0.5 {
                    xb += (xa - xb).signum() * period;
                }
                let gap = (xb - xa).abs();
                if gap >= period * 0.25 {
                    continue;
                }
                let (lo, hi) = (xa.min(xb), xa.max(xb));
                if !hole_clear(lo, hi) {
                    continue;
                }
                if best.is_none_or(|(best_gap, _, _)| gap < best_gap) {
                    best = Some((gap, [xa, xb], [start, other]));
                }
            }
        }
        best.map(|(_, xs, starts)| (xs, starts))
    });
    let Some(([xa, xb], starts)) = best_bridge else {
        return;
    };
    let seam_lo = xa.min(xb);
    let seam_hi = xa.max(xb);
    let mut outer = Vec::new();
    let mut points = Vec::new();
    for (side, (((i, turn), start), anchor)) in
        rims.into_iter().zip(starts).zip([xa, xb]).enumerate()
    {
        let n = uv[i].len();
        let reverse = (turn < 0.) != (side == 1);
        for k in 0..=n {
            let j = (start + if reverse { n - k } else { k }) % n;
            let u = if k == n * (1 - side) {
                anchor + period
            } else {
                anchor + angle(uv[i][j].x, anchor)
            };
            outer.push(Point3::new(u, uv[i][j].y, 0.));
            points.push(rings[i][j]);
        }
    }
    let mut parameters = vec![outer];
    let mut spatial = vec![points];
    for (i, h_lo, h_hi) in holes {
        let mut hole = std::mem::take(&mut uv[i]);
        let h_mid = 0.5 * (h_lo + h_hi);
        let target_mid = 0.5 * (seam_hi + seam_lo + period);
        let shift = ((target_mid - h_mid) / period).round() * period;
        for p in &mut hole {
            p.x += shift;
        }
        parameters.push(hole);
        spatial.push(std::mem::take(&mut rings[i]));
    }
    *rings = spatial;
    *uv = parameters;
}

/// The boundary can have thousands of points while two adjacent triangles
/// still span a complete turn. Build the angular interior independently
/// of rim density. A constrained edge is an exact copy of a neighbour's
/// chord, including at a hole, so no new point may split one.
pub(super) fn angular_grid(rings: &[Vec<Point3>], u: usize, v: usize) -> Option<Vec<[Point3; 3]>> {
    angular_grid_scaled(rings, u, v, 1.0, 1.0)
}

/// Physical-aspect-scaled variant of `angular_grid`.
///
/// Scaling `(u, v)` by `(scale_u, scale_v)` evaluates the Delaunay circumcircle predicate in an
/// approximately isotropic physical metric (preventing anisotropic parameter charts from collapsing
/// into boundary-to-boundary slivers) while preserving bit-exact original boundary `(u, v)` values.
pub(super) fn angular_grid_scaled(
    rings: &[Vec<Point3>],
    u: usize,
    v: usize,
    scale_u: f64,
    scale_v: f64,
) -> Option<Vec<[Point3; 3]>> {
    use spade::{
        ConstrainedDelaunayTriangulation as Cdt, Point2, RefinementParameters, Triangulation,
    };
    let sx = if scale_u.is_finite() && scale_u > 1e-12 {
        scale_u
    } else {
        1.0
    };
    let sy = if scale_v.is_finite() && scale_v > 1e-12 {
        scale_v
    } else {
        1.0
    };
    let mut raw_boundary = Vec::new();
    let mut pts = Vec::new();
    let mut edges = Vec::new();
    for ring in rings {
        let start = pts.len();
        for (i, p) in ring.iter().enumerate() {
            raw_boundary.push(*p);
            pts.push(Point2::new(p.x * sx, p.y * sy));
            edges.push([start + i, start + (i + 1) % ring.len()]);
        }
    }
    let n = pts.len();
    let mut conflict = false;
    let mut mesh = Cdt::<_>::try_bulk_load_cdt(pts, edges, |_| conflict = true).ok()?;
    if conflict || mesh.num_constraints() != n || mesh.num_vertices() != n {
        return None;
    }
    let min_u = rings
        .iter()
        .flatten()
        .map(|p| p.x)
        .fold(f64::INFINITY, f64::min);
    let min_v = rings
        .iter()
        .flatten()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    let span_u = parameter_span(rings, true);
    let span_v = parameter_span(rings, false);
    let du = span_u / u as f64;
    let dv = span_v / v as f64;
    // Keep interior lattice samples clear of boundary vertices and constraint edges so a
    // sample never lands within 3D vertex-quantization distance of a rim vertex (`count = 4`).
    let sdu = du * sx;
    let sdv = dv * sy;
    let min_clearance = (sdu.min(sdv) * 1e-5).max(1e-7 * (span_u * sx).max(span_v * sy));
    let min_clearance2 = min_clearance * min_clearance;
    let point_seg_dist2 = |px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64| -> f64 {
        let abx = bx - ax;
        let aby = by - ay;
        let len2 = abx * abx + aby * aby;
        if len2 <= 1e-30 {
            return (px - ax).powi(2) + (py - ay).powi(2);
        }
        let t = (((px - ax) * abx + (py - ay) * aby) / len2).clamp(0.0, 1.0);
        let qx = ax + t * abx;
        let qy = ay + t * aby;
        (px - qx).powi(2) + (py - qy).powi(2)
    };
    let near_face_constraints = |face_handle: spade::handles::FaceHandle<
        '_,
        spade::handles::InnerTag,
        Point2<f64>,
        _,
        spade::CdtEdge<()>,
        _,
    >,
                                 p: Point2<f64>|
     -> bool {
        face_handle.adjacent_edges().into_iter().any(|edge| {
            let from = edge.from().position();
            let to = edge.to().position();
            let d_v = (p.x - from.x).powi(2) + (p.y - from.y).powi(2);
            if d_v <= min_clearance2 {
                return true;
            }
            edge.is_constraint_edge()
                && point_seg_dist2(p.x, p.y, from.x, from.y, to.x, to.y) <= min_clearance2
        })
    };
    for i in 1..u {
        for j in 1..v {
            let p = Point2::new((min_u + i as f64 * du) * sx, (min_v + j as f64 * dv) * sy);
            match mesh.locate(p) {
                spade::PositionInTriangulation::OnFace(face_handle) => {
                    if near_face_constraints(mesh.face(face_handle), p) {
                        continue;
                    }
                }
                spade::PositionInTriangulation::OnEdge(edge_handle) => {
                    let edge = mesh.directed_edge(edge_handle);
                    if edge.is_constraint_edge() {
                        continue;
                    }
                    let [a, b] = edge.positions();
                    if (p.x - a.x).powi(2) + (p.y - a.y).powi(2) <= min_clearance2
                        || (p.x - b.x).powi(2) + (p.y - b.y).powi(2) <= min_clearance2
                    {
                        continue;
                    }
                    if edge
                        .face()
                        .as_inner()
                        .is_some_and(|f| near_face_constraints(f, p))
                        || edge
                            .rev()
                            .face()
                            .as_inner()
                            .is_some_and(|f| near_face_constraints(f, p))
                    {
                        continue;
                    }
                }
                _ => continue,
            }
            mesh.insert(p).ok()?;
        }
    }
    if mesh.num_constraints() != n {
        return None;
    }
    // Ask the triangulator to mark the outside and holes by crossing
    // constraints. The lattice already supplied all interior samples.
    let skip = mesh
        .refine(
            RefinementParameters::new()
                .exclude_outer_faces(true)
                .keep_constraint_edges()
                .with_max_additional_vertices(0),
        )
        .excluded_faces
        .into_iter()
        .collect::<BTreeSet<_>>();
    // Certify exact 2-manifold boundary conformance: every original constraint chord must appear
    // on exactly 1 kept triangle and every interior chord on exactly 2 kept triangles. If Spade
    // excluded or included a degenerate sliver across a rim edge, fall back cleanly.
    let constraint_edges: BTreeSet<(usize, usize)> = mesh
        .undirected_edges()
        .filter(|e| e.is_constraint_edge())
        .map(|e| {
            let [a, b] = e.vertices().map(|v| v.fix().index());
            if a < b { (a, b) } else { (b, a) }
        })
        .collect();
    if constraint_edges.len() != n {
        return None;
    }
    let mut edge_counts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut triangles = Vec::new();
    for f in mesh.inner_faces() {
        if skip.contains(&f.fix()) {
            continue;
        }
        let verts = f.vertices();
        let ids = verts.map(|v| v.fix().index());
        for (a, b) in [(ids[0], ids[1]), (ids[1], ids[2]), (ids[2], ids[0])] {
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
        let unscaled = verts.map(|v| {
            let idx = v.fix().index();
            if idx < raw_boundary.len() {
                raw_boundary[idx]
            } else {
                let p = v.position();
                Point3::new(p.x / sx, p.y / sy, 0.0)
            }
        });
        triangles.push(unscaled);
    }
    if triangles.is_empty() {
        return None;
    }
    for (edge, count) in &edge_counts {
        let expected = if constraint_edges.contains(edge) {
            1
        } else {
            2
        };
        if *count != expected {
            return None;
        }
    }
    if !constraint_edges
        .iter()
        .all(|edge| edge_counts.get(edge) == Some(&1))
    {
        return None;
    }
    Some(triangles)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(low: f64, high: f64) -> Vec<Point3> {
        [(low, low), (high, low), (high, high), (low, high)]
            .map(|(x, y)| Point3::new(x, y, 0.))
            .to_vec()
    }

    #[test]
    fn angular_samples_leave_each_hole_chord_whole() {
        let rim = square(0., 4.);
        let hole = square(1., 3.);
        // The grid lands on both ends and the midpoint of every hole edge.
        let cells = angular_grid(&[rim, hole.clone()], 4, 4).expect("valid trims");
        let area = cells.iter().map(|t| signed_parameter_area(t)).sum::<f64>();
        assert!((area - 12.).abs() < 1e-12);
        for i in 0..4 {
            let a = hole[i];
            let b = hole[(i + 1) % 4];
            assert_eq!(
                cells
                    .iter()
                    .filter(|t| t.contains(&a) && t.contains(&b))
                    .count(),
                1
            );
        }
    }

    #[test]
    fn a_crossing_trim_cannot_be_dropped_from_the_angular_grid() {
        assert!(angular_grid(&[square(0., 4.), square(2., 6.)], 4, 4).is_none());
    }

    #[test]
    fn angular_grid_skips_lattice_samples_within_quantization_distance_of_rim() {
        // Place a boundary vertex 1e-11 off the (2.0, 2.0) interior lattice point; `angular_grid`
        // must skip inserting that near-duplicate lattice sample rather than emitting sliver pairs
        // that collapse to count=4 edges under 3D quantization.
        let rim = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(4.0, 4.0, 0.0),
            Point3::new(2.0 + 1e-11, 2.0 - 1e-11, 0.0),
            Point3::new(0.0, 4.0, 0.0),
        ];
        let cells = angular_grid(&[rim], 2, 2).expect("valid concave rim");
        assert!(
            cells.iter().flatten().all(|p| {
                let d = (p.x - 2.0).hypot(p.y - 2.0);
                (p.x == 2.0 + 1e-11 && p.y == 2.0 - 1e-11) || d > 1e-3
            }),
            "near-duplicate lattice point must not be inserted beside rim vertex"
        );
    }

    #[test]
    fn angular_grid_inserts_interior_lattice_points_lying_on_non_constraint_edges() {
        // Subdivide all four edges of `[0, 8] x [0, 8]` at every integer coordinate so initial
        // non-constraint diagonals and verticals pass straight through the 7x7 interior lattice.
        // Every interior lattice sample must still be inserted (no whole columns skipped).
        let mut rim = Vec::new();
        for x in 0..8 {
            rim.push(Point3::new(x as f64, 0.0, 0.0));
        }
        for y in 0..8 {
            rim.push(Point3::new(8.0, y as f64, 0.0));
        }
        for x in (1..=8).rev() {
            rim.push(Point3::new(x as f64, 8.0, 0.0));
        }
        for y in (1..=8).rev() {
            rim.push(Point3::new(0.0, y as f64, 0.0));
        }
        let b = rim.len();
        let expected_tris = b - 2 + 2 * 49; // 7x7 interior vertices in a simple B-gon
        let unit = angular_grid(&[rim.clone()], 8, 8).expect("unit grid");
        let scaled = angular_grid_scaled(&[rim], 8, 8, 1.0, 3.0).expect("scaled grid");
        assert_eq!(
            unit.len(),
            expected_tris,
            "unit grid dropped interior points"
        );
        assert_eq!(
            scaled.len(),
            expected_tris,
            "scaled grid dropped interior points"
        );
    }
}
