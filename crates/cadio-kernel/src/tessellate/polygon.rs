use super::*;

/// Triangulate a planar face: one ring, or an outer ring with holes, in O(N log N) time using
/// sweep-line y-monotone partitioning and linear-time monotone polygon triangulation.
///
/// Every output triangle uses the exact original 3D `Point3` vertices from `rings` so shared
/// boundary edges remain bit-identical across adjacent faces.
pub(super) fn triangulate_rings(
    rings: &[Vec<Point3>],
    outward: Vector3,
) -> Result<Vec<Triangle>, KernelError> {
    let Some(outer) = rings.first() else {
        return Ok(Vec::new());
    };
    if outer.len() < 3 {
        return Ok(Vec::new());
    }
    let outward_unit = outward.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (u_axis, mut v_axis) = cadio_model::CurveDef::basis(outward_unit);
    if u_axis.cross(v_axis).dot(outward_unit) < 0.0 {
        v_axis = v_axis * -1.0;
    }

    let mut pts3: Vec<Point3> = Vec::new();
    let mut pts2: Vec<(f64, f64)> = Vec::new();
    let mut ring_ranges: Vec<(usize, usize)> = Vec::with_capacity(rings.len());

    for (ring_idx, ring) in rings.iter().enumerate() {
        let mut clean: Vec<Point3> = Vec::with_capacity(ring.len());
        for point in ring {
            let repeated = clean.last().is_some_and(|last: &Point3| {
                (last.x - point.x).abs() < 1e-12
                    && (last.y - point.y).abs() < 1e-12
                    && (last.z - point.z).abs() < 1e-12
            });
            if !repeated {
                clean.push(*point);
            }
        }
        if clean.len() > 3
            && let Some(&last) = clean.last()
        {
            let first = clean[0];
            if (last.x - first.x).abs() < 1e-12
                && (last.y - first.y).abs() < 1e-12
                && (last.z - first.z).abs() < 1e-12
            {
                clean.pop();
            }
        }
        if clean.len() < 3 {
            if ring_idx == 0 {
                return Ok(Vec::new());
            }
            continue;
        }
        let mut proj: Vec<(f64, f64)> = clean
            .iter()
            .map(|p| {
                let v = Vector3::from(*p);
                (v.dot(u_axis), v.dot(v_axis))
            })
            .collect();
        let mut area2 = 0.0;
        for i in 0..proj.len() {
            let j = (i + 1) % proj.len();
            area2 += proj[i].0 * proj[j].1 - proj[j].0 * proj[i].1;
        }
        let want_ccw = ring_idx == 0;
        if (area2 > 0.0) != want_ccw {
            clean.reverse();
            proj.reverse();
        }
        let start = pts3.len();
        pts3.extend(clean);
        pts2.extend(proj);
        ring_ranges.push((start, pts3.len()));
    }

    if ring_ranges.is_empty() {
        return Ok(Vec::new());
    }

    let tris_opt = monotone_triangulate_pslg(&pts2, &ring_ranges)
        .or_else(|| {
            // Axis-aligned horizontal edges can create sweep tie-breaks where monotone partitioning
            // returns None; retry once with an irrational-angle rotation of the 2D projection.
            const THETA: f64 = 0.371_234_5;
            let (sin_t, cos_t) = THETA.sin_cos();
            let pts2_rot: Vec<(f64, f64)> = pts2
                .iter()
                .map(|&(u, v)| (u * cos_t - v * sin_t, u * sin_t + v * cos_t))
                .collect();
            monotone_triangulate_pslg(&pts2_rot, &ring_ranges)
        })
        .or_else(|| cdt_triangulate_pslg(&pts2, &ring_ranges));
    if let Some(tris) = tris_opt {
        let mut out = Vec::with_capacity(tris.len());
        for (i, j, k) in tris {
            let (a, b, c) = (pts3[i], pts3[j], pts3[k]);
            let geom = (b - a).cross(c - a);
            if geom.dot(outward_unit) < 0.0 {
                out.push(Triangle { a, b: c, c: b });
            } else {
                out.push(Triangle { a, b, c });
            }
        }
        return Ok(out);
    }

    bridge_and_ear_clip(rings, outward)
}

/// Fallback bridging + ear-clipping for degenerate parameter-space loops (e.g. 0-area periodic
/// UV ribbons where sweep-line y-monotone partitioning cannot find a strictly interior left edge).
pub(super) fn bridge_and_ear_clip(
    rings: &[Vec<Point3>],
    outward: Vector3,
) -> Result<Vec<Triangle>, KernelError> {
    let Some(outer) = rings.first() else {
        return Ok(Vec::new());
    };
    let outward_unit = outward.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (u_axis, mut v_axis) = cadio_model::CurveDef::basis(outward_unit);
    if u_axis.cross(v_axis).dot(outward_unit) < 0.0 {
        v_axis = v_axis * -1.0;
    }
    let project2 = |p: Point3| -> (f64, f64) {
        let v = Vector3::from(p);
        (v.dot(u_axis), v.dot(v_axis))
    };
    let dedup_clean = |ring: &[Point3]| -> Vec<(Point3, (f64, f64))> {
        let mut clean: Vec<Point3> = Vec::with_capacity(ring.len());
        for point in ring {
            let repeated = clean.last().is_some_and(|last: &Point3| {
                (last.x - point.x).abs() < 1e-12
                    && (last.y - point.y).abs() < 1e-12
                    && (last.z - point.z).abs() < 1e-12
            });
            if !repeated {
                clean.push(*point);
            }
        }
        if clean.len() > 3
            && let Some(&last) = clean.last()
        {
            let first = clean[0];
            if (last.x - first.x).abs() < 1e-12
                && (last.y - first.y).abs() < 1e-12
                && (last.z - first.z).abs() < 1e-12
            {
                clean.pop();
            }
        }
        clean.into_iter().map(|p| (p, project2(p))).collect()
    };
    let signed_area2 = |verts: &[(Point3, (f64, f64))]| -> f64 {
        let mut area = 0.0;
        for i in 0..verts.len() {
            let j = (i + 1) % verts.len();
            area += verts[i].1.0 * verts[j].1.1 - verts[j].1.0 * verts[i].1.1;
        }
        area
    };
    let orient = |verts: &mut [(Point3, (f64, f64))], positive: bool| {
        if (signed_area2(verts) > 0.0) != positive {
            verts.reverse();
        }
    };
    let cross2 = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> f64 {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let segments_cross2 = |a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)| -> bool {
        if a.0.max(b.0) < c.0.min(d.0)
            || c.0.max(d.0) < a.0.min(b.0)
            || a.1.max(b.1) < c.1.min(d.1)
            || c.1.max(d.1) < a.1.min(b.1)
        {
            return false;
        }
        let (d1, d2) = (cross2(c, d, a), cross2(c, d, b));
        let (d3, d4) = (cross2(a, b, c), cross2(a, b, d));
        (d1 * d2 < 0.0) && (d3 * d4 < 0.0)
    };
    let point_on_open_seg2 = |pt: (f64, f64), a: (f64, f64), b: (f64, f64)| -> bool {
        let ab_u = b.0 - a.0;
        let ab_v = b.1 - a.1;
        let len2 = ab_u * ab_u + ab_v * ab_v;
        if len2 <= 1e-24 {
            return false;
        }
        let cross = cross2(a, b, pt);
        if cross * cross > 1e-20 * len2 {
            return false;
        }
        let t = ((pt.0 - a.0) * ab_u + (pt.1 - a.1) * ab_v) / len2;
        t > 1e-9 && t < 1.0 - 1e-9
    };
    let in_cone2 = |a: (f64, f64), b: (f64, f64), c: (f64, f64), q: (f64, f64)| -> bool {
        let turn = cross2(a, b, c);
        if turn > 1e-12 {
            cross2(a, b, q) > 1e-12 && cross2(b, c, q) > 1e-12
        } else if turn < -1e-12 {
            cross2(a, b, q) > 1e-12 || cross2(b, c, q) > 1e-12
        } else {
            let dot = (b.0 - a.0) * (c.0 - b.0) + (b.1 - a.1) * (c.1 - b.1);
            if dot >= 0.0 {
                cross2(a, b, q) > 1e-12
            } else {
                let ab_u = b.0 - a.0;
                let ab_v = b.1 - a.1;
                let bq_u = q.0 - b.0;
                let bq_v = q.1 - b.1;
                cross2(a, b, q).abs() > 1e-12 || (ab_u * bq_u + ab_v * bq_v) > 0.0
            }
        }
    };
    let crosses_ring2 = |a: (f64, f64),
                         b: (f64, f64),
                         ring: &[(Point3, (f64, f64))],
                         skip: usize,
                         check_open_seg: bool|
     -> bool {
        let (min_u, max_u) = (a.0.min(b.0), a.0.max(b.0));
        let (min_v, max_v) = (a.1.min(b.1), a.1.max(b.1));
        for index in 0..ring.len() {
            if index == skip || (index + 1) % ring.len() == skip {
                continue;
            }
            let (c, d) = (ring[index].1, ring[(index + 1) % ring.len()].1);
            if c.0.max(d.0) < min_u
                || c.0.min(d.0) > max_u
                || c.1.max(d.1) < min_v
                || c.1.min(d.1) > max_v
            {
                continue;
            }
            if segments_cross2(a, b, c, d) || (check_open_seg && point_on_open_seg2(c, a, b)) {
                return true;
            }
        }
        false
    };
    let crosses_any2 =
        |a: (f64, f64), b: (f64, f64), ring: &[(Point3, (f64, f64))], skip: usize| {
            crosses_ring2(a, b, ring, skip, true)
        };
    let crosses_strict2 =
        |a: (f64, f64), b: (f64, f64), ring: &[(Point3, (f64, f64))], skip: usize| {
            crosses_ring2(a, b, ring, skip, false)
        };

    let mut polygon = dedup_clean(outer);
    if polygon.len() < 3 {
        return Ok(Vec::new());
    }
    orient(&mut polygon, true);

    // Order holes from rightmost max-u to leftmost (Eberly's rightmost-vertex bridge method).
    type ProjectedRing = Vec<(Point3, (f64, f64))>;
    let mut holes: Vec<(f64, usize, ProjectedRing)> = Vec::new();
    for hole in &rings[1..] {
        let mut ring = dedup_clean(hole);
        if ring.len() < 3 {
            continue;
        }
        orient(&mut ring, false);
        let Some((right_idx, right_pt)) =
            ring.iter().enumerate().max_by(|(_, (_, a)), (_, (_, b))| {
                a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1))
            })
        else {
            continue;
        };
        holes.push((right_pt.1.0, right_idx, ring));
    }
    holes.sort_by(|a, b| b.0.total_cmp(&a.0));

    for (_, right_j, ring) in holes {
        let n = polygon.len();
        let can_bridge = |i: usize, k: usize| -> bool {
            let p = polygon[i].1;
            let q = ring[k].1;
            let prev_i = (i + n - 1) % n;
            let next_i = (i + 1) % n;
            let prev_k = (k + ring.len() - 1) % ring.len();
            let next_k = (k + 1) % ring.len();
            in_cone2(polygon[prev_i].1, p, polygon[next_i].1, q)
                && in_cone2(ring[prev_k].1, q, ring[next_k].1, p)
                && !crosses_any2(q, p, &polygon, i)
                && !crosses_any2(q, p, &ring, k)
        };

        // Tier 0: Coincident / touching vertex between hole and polygon (filter by bbox first).
        let mut chosen: Option<(usize, usize)> = None;
        let (mut rmin_u, mut rmax_u) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut rmin_v, mut rmax_v) = (f64::INFINITY, f64::NEG_INFINITY);
        for &(_, pt) in &ring {
            rmin_u = rmin_u.min(pt.0);
            rmax_u = rmax_u.max(pt.0);
            rmin_v = rmin_v.min(pt.1);
            rmax_v = rmax_v.max(pt.1);
        }
        'tier0: for (i, &(_, p)) in polygon.iter().enumerate() {
            if p.0 < rmin_u - 1e-9
                || p.0 > rmax_u + 1e-9
                || p.1 < rmin_v - 1e-9
                || p.1 > rmax_v + 1e-9
            {
                continue;
            }
            for (k, &(_, r)) in ring.iter().enumerate() {
                if (p.0 - r.0).abs() < 1e-9 && (p.1 - r.1).abs() < 1e-9 {
                    chosen = Some((i, k));
                    break 'tier0;
                }
            }
        }

        // Tier 1: Eberly +u ray from rightmost hole vertex `right_j`.
        let m = ring[right_j].1;
        if chosen.is_none() {
            let mut hit: Option<(f64, usize, (f64, f64))> = None;
            for e in 0..n {
                let a = polygon[e].1;
                let b = polygon[(e + 1) % n].1;
                if !(a.1 <= m.1 && b.1 > m.1) {
                    continue;
                }
                let denom = b.1 - a.1;
                if denom.abs() <= 1e-18 {
                    continue;
                }
                let t = (m.1 - a.1) / denom;
                let u_hit = a.0 + t * (b.0 - a.0);
                if u_hit >= m.0 - 1e-12 && hit.is_none_or(|(best_u, _, _)| u_hit < best_u) {
                    hit = Some((u_hit, e, (u_hit, m.1)));
                }
            }
            if let Some((_, e_hit, inter)) = hit {
                let a_idx = e_hit;
                let b_idx = (e_hit + 1) % n;
                let p_idx = if polygon[a_idx].1.0 >= polygon[b_idx].1.0 {
                    a_idx
                } else {
                    b_idx
                };
                let p = polygon[p_idx].1;
                let cand_i = if (inter.0 - p.0).abs() <= 1e-12 && (inter.1 - p.1).abs() <= 1e-12 {
                    p_idx
                } else {
                    let mut best_cand: Option<(f64, f64, usize)> = None;
                    let tri_sign = cross2(m, inter, p);
                    for (r_idx, &(_, r)) in polygon.iter().enumerate() {
                        if r_idx == p_idx || r.0 < m.0 - 1e-12 {
                            continue;
                        }
                        let c1 = cross2(m, inter, r);
                        let c2 = cross2(inter, p, r);
                        let c3 = cross2(p, m, r);
                        let inside = if tri_sign >= 0.0 {
                            c1 >= -1e-12 && c2 >= -1e-12 && c3 >= -1e-12
                        } else {
                            c1 <= 1e-12 && c2 <= 1e-12 && c3 <= 1e-12
                        };
                        if !inside {
                            continue;
                        }
                        let du = r.0 - m.0;
                        let dv = r.1 - m.1;
                        let dist2 = du * du + dv * dv;
                        if dist2 <= 1e-24 {
                            continue;
                        }
                        let cos_theta = (du / dist2.sqrt()).clamp(-1.0, 1.0);
                        if best_cand.is_none_or(|(best_cos, best_d2, _)| {
                            cos_theta > best_cos + 1e-12
                                || ((cos_theta - best_cos).abs() <= 1e-12 && dist2 < best_d2)
                        }) {
                            best_cand = Some((cos_theta, dist2, r_idx));
                        }
                    }
                    best_cand.map_or(p_idx, |(_, _, idx)| idx)
                };
                if can_bridge(cand_i, right_j) {
                    chosen = Some((cand_i, right_j));
                }
            }
        }

        let nearest_poly_for = |q: (f64, f64), cap: usize| -> Vec<(f64, usize)> {
            let mut order: Vec<(f64, usize)> = polygon
                .iter()
                .enumerate()
                .map(|(i, (_, p))| ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2), i))
                .collect();
            if cap < order.len() {
                order.select_nth_unstable_by(cap, |a, b| a.0.total_cmp(&b.0));
                order.truncate(cap);
            }
            order.sort_by(|a, b| a.0.total_cmp(&b.0));
            order
        };

        // Tier 2: Rightmost hole vertex `right_j` strict visibility over all polygon vertices.
        if chosen.is_none() {
            for (_, i) in nearest_poly_for(m, n) {
                if can_bridge(i, right_j) {
                    chosen = Some((i, right_j));
                    break;
                }
            }
        }

        let sample_count = ring.len().min(16);
        let sampled_hole_indices: Vec<usize> = (0..sample_count)
            .map(|s| (s * ring.len()) / sample_count)
            .collect();

        // Tier 3: Bounded multi-vertex strict visibility around hole vertices (`k != right_j`).
        if chosen.is_none() {
            let mut best: Option<(f64, usize, usize)> = None;
            for &k in &sampled_hole_indices {
                if k == right_j {
                    continue;
                }
                let q = ring[k].1;
                for (d2, i) in nearest_poly_for(q, 32) {
                    if best.is_some_and(|(cur_d2, _, _)| d2 >= cur_d2) {
                        break;
                    }
                    if can_bridge(i, k) {
                        best = Some((d2, i, k));
                        break;
                    }
                }
            }
            if let Some((_, i, k)) = best {
                chosen = Some((i, k));
            }
        }

        // Tier 4: Permissive non-crossing fallback (2D segment crossing only, bounded).
        if chosen.is_none() {
            let mut best: Option<(f64, usize, usize)> = None;
            let poly_cap = n.min(64);
            for &k in &sampled_hole_indices {
                let q = ring[k].1;
                for (d2, i) in nearest_poly_for(q, poly_cap) {
                    if best.is_some_and(|(cur_d2, _, _)| d2 >= cur_d2) {
                        break;
                    }
                    let p = polygon[i].1;
                    if !crosses_strict2(q, p, &polygon, i) && !crosses_strict2(q, p, &ring, k) {
                        best = Some((d2, i, k));
                        break;
                    }
                }
            }
            if let Some((_, i, k)) = best {
                chosen = Some((i, k));
            }
        }

        let Some((i, j)) = chosen else {
            return Err(KernelError::unsupported(
                Capability::MassProperties,
                "a hole in this face cannot be bridged to its boundary without crossing it, so \
                 the face is not tessellated",
            ));
        };
        let mut merged = Vec::with_capacity(polygon.len() + ring.len() + 2);
        merged.extend_from_slice(&polygon[..=i]);
        for step in 0..ring.len() {
            merged.push(ring[(j + step) % ring.len()]);
        }
        merged.push(ring[j]);
        merged.extend_from_slice(&polygon[i..]);
        polygon = merged;
    }

    let mut points: Vec<(Point3, (f64, f64))> = Vec::with_capacity(polygon.len());
    for &(pt3, pt2) in &polygon {
        let repeated = points.last().is_some_and(|(last, _)| {
            (last.x - pt3.x).abs() < 1e-12
                && (last.y - pt3.y).abs() < 1e-12
                && (last.z - pt3.z).abs() < 1e-12
        });
        if !repeated {
            points.push((pt3, pt2));
        }
    }
    if points.len() > 3
        && let Some(&(last, _)) = points.last()
    {
        let (first, _) = points[0];
        if (last.x - first.x).abs() < 1e-12
            && (last.y - first.y).abs() < 1e-12
            && (last.z - first.z).abs() < 1e-12
        {
            points.pop();
        }
    }
    if points.len() < 3 {
        return Ok(Vec::new());
    }
    orient(&mut points, true);

    let coincident2 = |one: (f64, f64), other: (f64, f64)| {
        (one.0 - other.0).abs() < 1e-9 && (one.1 - other.1).abs() < 1e-9
    };
    let point_in_tri2 = |pt: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)| -> bool {
        let min_u = a.0.min(b.0).min(c.0);
        let max_u = a.0.max(b.0).max(c.0);
        let min_v = a.1.min(b.1).min(c.1);
        let max_v = a.1.max(b.1).max(c.1);
        if pt.0 < min_u || pt.0 > max_u || pt.1 < min_v || pt.1 > max_v {
            return false;
        }
        let s1 = cross2(a, b, pt);
        let s2 = cross2(b, c, pt);
        let s3 = cross2(c, a, pt);
        (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
    };
    const GRID: usize = 32;
    let m = points.len();
    let (mut min_u, mut max_u) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_v, mut max_v) = (f64::INFINITY, f64::NEG_INFINITY);
    for &(_, pt) in &points {
        min_u = min_u.min(pt.0);
        max_u = max_u.max(pt.0);
        min_v = min_v.min(pt.1);
        max_v = max_v.max(pt.1);
    }
    let span_u = (max_u - min_u).max(1e-12);
    let span_v = (max_v - min_v).max(1e-12);
    let cell_of = |pt: (f64, f64)| -> (usize, usize) {
        let gx = (((pt.0 - min_u) / span_u) * (GRID as f64 - 1e-9)).floor() as isize;
        let gy = (((pt.1 - min_v) / span_v) * (GRID as f64 - 1e-9)).floor() as isize;
        (
            gx.clamp(0, GRID as isize - 1) as usize,
            gy.clamp(0, GRID as isize - 1) as usize,
        )
    };
    let mut grid: Vec<Vec<usize>> = vec![Vec::new(); GRID * GRID];
    let mut prev = vec![0usize; m];
    let mut next = vec![0usize; m];
    let mut alive = vec![true; m];
    for (idx, &(_, pt)) in points.iter().enumerate() {
        prev[idx] = (idx + m - 1) % m;
        next[idx] = (idx + 1) % m;
        let (gx, gy) = cell_of(pt);
        grid[gy * GRID + gx].push(idx);
    }

    let mut triangles = Vec::with_capacity(m.saturating_sub(2));
    let mut remaining = m;
    let mut curr = 0usize;
    let mut no_clip_streak = 0usize;
    let mut allow_collinear = false;
    while remaining > 3 {
        if no_clip_streak >= remaining {
            if !allow_collinear {
                allow_collinear = true;
                no_clip_streak = 0;
            } else {
                // Degenerate or grazing remaining pocket: never drop boundary vertices silently;
                // clip the best-scoring remaining ear so every boundary chord stays watertight.
                let mut best: Option<(bool, f64, usize)> = None;
                let mut scan = curr;
                for _ in 0..remaining {
                    let p_idx = prev[scan];
                    let nx_idx = next[scan];
                    let (a2, b2, c2) = (points[p_idx].1, points[scan].1, points[nx_idx].1);
                    let a = cross2(a2, b2, c2);
                    let clean = !points.iter().enumerate().any(|(other, &(_, pt))| {
                        alive[other]
                            && other != p_idx
                            && other != scan
                            && other != nx_idx
                            && !coincident2(pt, a2)
                            && !coincident2(pt, b2)
                            && !coincident2(pt, c2)
                            && point_in_tri2(pt, a2, b2, c2)
                    });
                    if best.is_none_or(|(bc, ba, _)| (clean && !bc) || (clean == bc && a > ba)) {
                        best = Some((clean, a, scan));
                    }
                    scan = nx_idx;
                }
                let Some((_, _, pick)) = best else {
                    break;
                };
                let p_idx = prev[pick];
                let nx_idx = next[pick];
                triangles.push(Triangle {
                    a: points[p_idx].0,
                    b: points[pick].0,
                    c: points[nx_idx].0,
                });
                alive[pick] = false;
                next[p_idx] = nx_idx;
                prev[nx_idx] = p_idx;
                remaining -= 1;
                no_clip_streak = 0;
                allow_collinear = false;
                curr = nx_idx;
                continue;
            }
        }
        let p = prev[curr];
        let nx = next[curr];
        let (a3, a2) = points[p];
        let (b3, b2) = points[curr];
        let (c3, c2) = points[nx];
        let area2 = cross2(a2, b2, c2);
        let min_area2 = if allow_collinear {
            0.0
        } else {
            let e1 = (b2.0 - a2.0).hypot(b2.1 - a2.1);
            let e2 = (c2.0 - b2.0).hypot(c2.1 - b2.1);
            1e-9 * e1 * e2
        };
        if area2 <= min_area2 {
            curr = nx;
            no_clip_streak += 1;
            continue;
        }
        let tri_min_u = a2.0.min(b2.0).min(c2.0) - 1e-12;
        let tri_max_u = a2.0.max(b2.0).max(c2.0) + 1e-12;
        let tri_min_v = a2.1.min(b2.1).min(c2.1) - 1e-12;
        let tri_max_v = a2.1.max(b2.1).max(c2.1) + 1e-12;
        let (gx0, gy0) = cell_of((tri_min_u, tri_min_v));
        let (gx1, gy1) = cell_of((tri_max_u, tri_max_v));
        let mut inside = false;
        'cell_scan: for gy in gy0..=gy1 {
            for gx in gx0..=gx1 {
                for &other in &grid[gy * GRID + gx] {
                    if !alive[other] || other == p || other == curr || other == nx {
                        continue;
                    }
                    let p2 = points[other].1;
                    if !coincident2(p2, a2)
                        && !coincident2(p2, b2)
                        && !coincident2(p2, c2)
                        && point_in_tri2(p2, a2, b2, c2)
                    {
                        inside = true;
                        break 'cell_scan;
                    }
                }
            }
        }
        if inside {
            curr = nx;
            no_clip_streak += 1;
            continue;
        }
        triangles.push(Triangle {
            a: a3,
            b: b3,
            c: c3,
        });
        alive[curr] = false;
        next[p] = nx;
        prev[nx] = p;
        remaining -= 1;
        no_clip_streak = 0;
        allow_collinear = false;
        curr = nx;
    }
    if remaining == 3 {
        triangles.push(Triangle {
            a: points[prev[curr]].0,
            b: points[curr].0,
            c: points[next[curr]].0,
        });
    }
    Ok(triangles)
}

/// Partition a 2D PSLG (outer CCW ring + CW hole rings) into y-monotone faces via sweep-line
/// and triangulate each monotone face in linear time.
fn monotone_triangulate_pslg(
    pts2: &[(f64, f64)],
    ring_ranges: &[(usize, usize)],
) -> Option<Vec<(usize, usize, usize)>> {
    let n = pts2.len();
    if n < 3 {
        return Some(Vec::new());
    }

    let above = |a: usize, b: usize| -> bool {
        let (ax, ay) = pts2[a];
        let (bx, by) = pts2[b];
        ay > by || (ay == by && ax < bx)
    };
    let orient2d = |a: usize, b: usize, c: usize| -> f64 {
        let (ax, ay) = pts2[a];
        let (bx, by) = pts2[b];
        let (cx, cy) = pts2[c];
        (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
    };

    let mut prev = vec![0usize; n];
    let mut next = vec![0usize; n];
    for &(start, end) in ring_ranges {
        let len = end - start;
        for offset in 0..len {
            let v = start + offset;
            prev[v] = start + (offset + len - 1) % len;
            next[v] = start + (offset + 1) % len;
        }
    }

    // Edge `e` is directed `e -> next[e]`.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        if a == b {
            std::cmp::Ordering::Equal
        } else if above(a, b) {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });

    let edge_x_at = |e: usize, y: f64| -> f64 {
        let u = e;
        let v = next[e];
        let (x0, y0) = pts2[u];
        let (x1, y1) = pts2[v];
        let dy = y1 - y0;
        if dy.abs() <= 1e-15 {
            x0.min(x1)
        } else {
            x0 + (x1 - x0) * ((y - y0) / dy)
        }
    };

    let mut active: Vec<usize> = Vec::new();
    let mut helper: Vec<(usize, bool)> = vec![(0, false); n];
    let mut diagonals: Vec<(usize, usize)> = Vec::new();

    let find_left_edge = |active: &[usize], v: usize| -> Option<usize> {
        let (vx, vy) = pts2[v];
        let mut best: Option<(f64, usize)> = None;
        for &e in active {
            if e == v || next[e] == v {
                continue;
            }
            let x = edge_x_at(e, vy);
            if x <= vx + 1e-11 && best.is_none_or(|(bx, _)| x > bx) {
                best = Some((x, e));
            }
        }
        best.map(|(_, e)| e)
    };

    let remove_edge = |active: &mut Vec<usize>, e: usize| {
        if let Some(pos) = active.iter().position(|&x| x == e) {
            active.swap_remove(pos);
        }
    };

    for &v in &order {
        let p = prev[v];
        let nx = next[v];
        let p_below = above(v, p);
        let n_below = above(v, nx);
        let convex = orient2d(p, v, nx) >= 0.0;

        if p_below && n_below {
            if convex {
                // Start vertex
                helper[v] = (v, false);
                active.push(v);
            } else {
                // Split vertex
                let left = find_left_edge(&active, v)?;
                diagonals.push((v, helper[left].0));
                helper[left] = (v, false);
                helper[v] = (v, false);
                active.push(v);
            }
        } else if !p_below && !n_below {
            if convex {
                // End vertex
                if helper[p].1 {
                    diagonals.push((v, helper[p].0));
                }
                remove_edge(&mut active, p);
            } else {
                // Merge vertex
                if helper[p].1 {
                    diagonals.push((v, helper[p].0));
                }
                remove_edge(&mut active, p);
                let left = find_left_edge(&active, v)?;
                if helper[left].1 {
                    diagonals.push((v, helper[left].0));
                }
                helper[left] = (v, true);
            }
        } else if !p_below && n_below {
            // RegularLeft: interior is to the right of `p -> v -> nx`.
            if helper[p].1 {
                diagonals.push((v, helper[p].0));
            }
            remove_edge(&mut active, p);
            helper[v] = (v, false);
            active.push(v);
        } else {
            // RegularRight: interior is to the left of `p -> v -> nx`.
            let left = find_left_edge(&active, v)?;
            if helper[left].1 {
                diagonals.push((v, helper[left].0));
            }
            helper[left] = (v, false);
        }
    }

    // Build half-edge adjacency list: each original edge `v -> next[v]` has 1 half-edge,
    // each deduplicated non-boundary diagonal `(a, b)` has 2 half-edges `a -> b` and `b -> a`.
    let mut boundary_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (v, &nx) in next.iter().enumerate() {
        boundary_edges.insert(if v < nx { (v, nx) } else { (nx, v) });
    }
    let mut unique_diagonals: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (a, b) in diagonals {
        if a != b {
            let key = if a < b { (a, b) } else { (b, a) };
            if !boundary_edges.contains(&key) {
                unique_diagonals.insert(key);
            }
        }
    }

    #[derive(Clone, Copy)]
    struct HalfEdge {
        from: usize,
        to: usize,
        angle: f64,
        used: bool,
    }
    let mut half_edges: Vec<HalfEdge> = Vec::with_capacity(n + unique_diagonals.len() * 2);
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut add_he = |from: usize, to: usize| {
        let id = half_edges.len();
        let angle = (pts2[to].1 - pts2[from].1).atan2(pts2[to].0 - pts2[from].0);
        half_edges.push(HalfEdge {
            from,
            to,
            angle,
            used: false,
        });
        adj[from].push(id);
    };
    for (v, &nx) in next.iter().enumerate() {
        add_he(v, nx);
    }
    for (a, b) in unique_diagonals {
        add_he(a, b);
        add_he(b, a);
    }
    for list in &mut adj {
        list.sort_by(|&a, &b| half_edges[a].angle.total_cmp(&half_edges[b].angle));
    }

    let mut triangles: Vec<(usize, usize, usize)> = Vec::with_capacity(n);
    for start_he in 0..half_edges.len() {
        if half_edges[start_he].used {
            continue;
        }
        let mut face: Vec<usize> = Vec::new();
        let mut cur = start_he;
        let mut guard = 0usize;
        while !half_edges[cur].used && guard <= half_edges.len() {
            guard += 1;
            half_edges[cur].used = true;
            let u = half_edges[cur].from;
            let v = half_edges[cur].to;
            face.push(u);
            let list = &adj[v];
            if list.is_empty() {
                break;
            }
            // Find the reverse half-edge `(v -> u)` in `adj[v]` (or match opposite angle).
            let rev_pos = list.iter().position(|&id| half_edges[id].to == u);
            let next_he = match rev_pos {
                Some(pos) => list[(pos + list.len() - 1) % list.len()],
                None => {
                    // For boundary half-edges without a twin (outer/hole boundary), find the
                    // outgoing edge closest clockwise from the incoming reverse direction.
                    let back_angle = (pts2[u].1 - pts2[v].1).atan2(pts2[u].0 - pts2[v].0);
                    let pos = list.partition_point(|&id| half_edges[id].angle < back_angle);
                    list[(pos + list.len() - 1) % list.len()]
                }
            };
            cur = next_he;
            if cur == start_he {
                break;
            }
        }
        if face.len() >= 3 {
            triangulate_monotone_face(pts2, &face, &above, &orient2d, &mut triangles);
        }
    }

    let holes = ring_ranges.len().saturating_sub(1);
    let expected_tris = n + 2 * holes - 2;
    if triangles.len() != expected_tris {
        return None;
    }
    let pslg_area: f64 = 0.5
        * (0..n)
            .map(|i| {
                let j = next[i];
                pts2[i].0 * pts2[j].1 - pts2[j].0 * pts2[i].1
            })
            .sum::<f64>();
    let tri_area: f64 = 0.5
        * triangles
            .iter()
            .map(|&(i, j, k)| orient2d(i, j, k).abs())
            .sum::<f64>();
    if (tri_area - pslg_area.abs()).abs() > 1e-5 * pslg_area.abs() + 1e-9 {
        return None;
    }

    Some(triangles)
}

/// Exact-predicate Constrained Delaunay Triangulation fallback for planar or parameter-space
/// PSLGs where sweep-line monotone partitioning hits grazing tangents or sharp cusps.
///
/// Inserts zero Steiner points and certifies exact 2-manifold boundary conformance (every input
/// boundary chord appears on 1 kept triangle; every interior diagonal appears on 2).
fn cdt_triangulate_pslg(
    pts2: &[(f64, f64)],
    ring_ranges: &[(usize, usize)],
) -> Option<Vec<(usize, usize, usize)>> {
    use spade::{
        ConstrainedDelaunayTriangulation as Cdt, Point2, RefinementParameters, Triangulation,
    };
    let n = pts2.len();
    if n < 3 {
        return Some(Vec::new());
    }
    let spade_pts: Vec<Point2<f64>> = pts2.iter().map(|&(x, y)| Point2::new(x, y)).collect();
    let mut edges = Vec::with_capacity(n);
    for &(start, end) in ring_ranges {
        let len = end - start;
        for offset in 0..len {
            edges.push([start + offset, start + (offset + 1) % len]);
        }
    }
    let mut conflict = false;
    let mut mesh = Cdt::<_>::try_bulk_load_cdt(spade_pts, edges, |_| conflict = true).ok()?;
    if conflict || mesh.num_constraints() != n || mesh.num_vertices() != n {
        return None;
    }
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
    let mut triangles = Vec::with_capacity(n);
    for f in mesh.inner_faces() {
        if skip.contains(&f.fix()) {
            continue;
        }
        let ids = f.vertices().map(|v| v.fix().index());
        for (a, b) in [(ids[0], ids[1]), (ids[1], ids[2]), (ids[2], ids[0])] {
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
        triangles.push((ids[0], ids[1], ids[2]));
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

/// Triangulate a single y-monotone CCW polygon in O(M) time using a reflex chain stack.
fn triangulate_monotone_face<F, G>(
    pts2: &[(f64, f64)],
    face: &[usize],
    above: &F,
    orient2d: &G,
    out: &mut Vec<(usize, usize, usize)>,
) where
    F: Fn(usize, usize) -> bool,
    G: Fn(usize, usize, usize) -> f64,
{
    let m = face.len();
    if m < 3 {
        return;
    }
    if m == 3 {
        out.push((face[0], face[1], face[2]));
        return;
    }
    // Find top-most and bottom-most vertices in `face`.
    let mut top_idx = 0usize;
    let mut bot_idx = 0usize;
    for i in 1..m {
        if above(face[i], face[top_idx]) {
            top_idx = i;
        }
        if above(face[bot_idx], face[i]) {
            bot_idx = i;
        }
    }
    // In a CCW face, walking forward from `top_idx` to `bot_idx` is the LEFT chain,
    // and walking backward from `top_idx` to `bot_idx` is the RIGHT chain.
    let mut left_chain: Vec<usize> = Vec::new();
    let mut idx = (top_idx + 1) % m;
    while idx != bot_idx {
        left_chain.push(face[idx]);
        idx = (idx + 1) % m;
    }
    let mut right_chain: Vec<usize> = Vec::new();
    let mut idx = (top_idx + m - 1) % m;
    while idx != bot_idx {
        right_chain.push(face[idx]);
        idx = (idx + m - 1) % m;
    }

    // Merge top, left_chain, right_chain, bottom into top-to-bottom order with chain flag (true = left).
    let mut sorted: Vec<(usize, bool)> = Vec::with_capacity(m);
    sorted.push((face[top_idx], true));
    let (mut li, mut ri) = (0usize, 0usize);
    while li < left_chain.len() || ri < right_chain.len() {
        if ri >= right_chain.len()
            || (li < left_chain.len() && above(left_chain[li], right_chain[ri]))
        {
            sorted.push((left_chain[li], true));
            li += 1;
        } else {
            sorted.push((right_chain[ri], false));
            ri += 1;
        }
    }
    sorted.push((face[bot_idx], true));

    let _ = pts2;
    let mut stack: Vec<(usize, bool)> = Vec::with_capacity(m);
    stack.push(sorted[0]);
    stack.push(sorted[1]);

    for idx in 2..m - 1 {
        let (u, u_left) = sorted[idx];
        let Some(&(_, top_left)) = stack.last() else {
            break;
        };
        if u_left != top_left {
            while stack.len() > 1 {
                if let Some((v1, _)) = stack.pop()
                    && let Some(&(v2, _)) = stack.last()
                {
                    out.push((u, v1, v2));
                }
            }
            stack.pop();
            let prev_v = sorted[idx - 1];
            stack.push(prev_v);
            stack.push((u, u_left));
        } else {
            let Some(mut last) = stack.pop() else {
                break;
            };
            while let Some(&prev) = stack.last() {
                // Diagonal (u, prev.0) is inside iff:
                // - on left chain (`u_left == true`): `orient2d(prev.0, last.0, u) > 0`
                // - on right chain (`u_left == false`): `orient2d(prev.0, last.0, u) < 0`
                // Keep collinear boundary runs on the stack so they fan to the opposite chain
                // instead of emitting zero-area boundary slivers that drop shared rim vertices.
                let cross = orient2d(prev.0, last.0, u);
                let (p0, p1, p2) = (pts2[prev.0], pts2[last.0], pts2[u]);
                let e1 = (p1.0 - p0.0).hypot(p1.1 - p0.1);
                let e2 = (p2.0 - p1.0).hypot(p2.1 - p1.1);
                let eps = 1e-9 * e1 * e2;
                let inside = if u_left { cross > eps } else { cross < -eps };
                if !inside {
                    break;
                }
                out.push((u, last.0, prev.0));
                let Some(popped) = stack.pop() else {
                    break;
                };
                last = popped;
            }
            stack.push(last);
            stack.push((u, u_left));
        }
    }

    let (bot, _) = sorted[m - 1];
    while stack.len() > 1 {
        if let Some((v1, _)) = stack.pop()
            && let Some(&(v2, _)) = stack.last()
        {
            out.push((bot, v1, v2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle_area(t: Triangle) -> f64 {
        let ab = t.b - t.a;
        let ac = t.c - t.a;
        0.5 * ab.cross(ac).length()
    }

    #[test]
    fn monotone_and_ear_clip_preserve_collinear_boundary_vertices_without_slivers() {
        // Rectangle [0, 10] x [0, 4] with three collinear intermediate vertices on the left edge
        // (matching subdivided cylinder generator / NURBS iso-curve rims shared with neighbours).
        let ring = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 4.0, 0.0),
            Point3::new(0.0, 4.0, 0.0),
            Point3::new(0.0, 3.0, 0.0),
            Point3::new(0.0, 2.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
        ];
        let outward = Vector3::new(0.0, 0.0, 1.0);

        // Monotone PSLG path (via `triangulate_rings`).
        let mono_tris = triangulate_rings(std::slice::from_ref(&ring), outward)
            .expect("monotone triangulate_rings succeeds");
        assert_eq!(mono_tris.len(), ring.len() - 2);
        let mono_area: f64 = mono_tris.iter().copied().map(triangle_area).sum();
        assert!((mono_area - 40.0).abs() < 1e-9, "monotone area {mono_area}");
        assert!(
            mono_tris.iter().all(|&t| triangle_area(t) > 1e-6),
            "monotone path must not emit zero-area boundary slivers on collinear runs"
        );

        // Ear-clipping fallback path (`bridge_and_ear_clip`).
        let ear_tris =
            bridge_and_ear_clip(std::slice::from_ref(&ring), outward).expect("ear clip succeeds");
        assert_eq!(ear_tris.len(), ring.len() - 2);
        let ear_area: f64 = ear_tris.iter().copied().map(triangle_area).sum();
        assert!((ear_area - 40.0).abs() < 1e-9, "ear-clip area {ear_area}");
        assert!(
            ear_tris.iter().all(|&t| triangle_area(t) > 1e-6),
            "ear-clip path must defer collinear boundary ears instead of emitting slivers"
        );
    }
}
