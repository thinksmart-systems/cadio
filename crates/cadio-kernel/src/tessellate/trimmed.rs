use super::*;

/// Both ends of a closed parameter interval map to the seam. Keep each
/// visit on its incoming side. If the rim starts on the seam, the first
/// sample away from it determines the outgoing side instead.
fn align_seam(ring: &mut [Point3], [lo, hi]: [f64; 2], axis: fn(&mut Point3) -> &mut f64) {
    let eps = ((hi - lo) * 1e-5).max(1e-7);
    let on_seam = |x: f64| (x - lo).abs() <= eps || (x - hi).abs() <= eps;
    let Some(mut previous) = ring.iter_mut().map(|p| *axis(p)).find(|&x| !on_seam(x)) else {
        return;
    };
    for point in ring {
        let x = axis(point);
        if on_seam(*x) {
            *x = if (hi - previous).abs() < (lo - previous).abs() {
                hi
            } else {
                lo
            };
        }
        previous = *x;
    }
}

/// A free-form face with holes, meshed in the surface's own parameter domain.
///
/// Every loop's 3D samples are inverted into `(u, v)` via parameter-domain projection, and the region between the loops is
/// triangulated there by the bridging ear-clipper a planar face already uses. Each parameter is then
/// mapped back to the surface, **except** where it came from a loop: there the loop's own 3D sample
/// is kept, so the chord this face draws on the boundary is the chord its neighbour draws, and the
/// mesh stays watertight.
pub(crate) fn trimmed_patch(
    body: &Body,
    face: &cadio_model::Face,
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let edge_cache = discretize_edges_for(
        body,
        face.loops
            .iter()
            .flat_map(|loop_| loop_.coedges.iter().map(|c| c.edge)),
        tolerance,
    );
    trimmed_patch_cached(body, face, surface, sense, &edge_cache, tolerance)
}

pub(super) fn trimmed_patch_cached(
    body: &Body,
    face: &cadio_model::Face,
    surface: &cadio_model::NurbsSurface,
    sense: Sense,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let mut rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.is_empty() {
        return Ok(Vec::new());
    }
    // `rings_of` drops a loop with fewer than three samples before this point: such a loop bounds no
    // region, so there is nothing to mesh and nothing to refuse. **One** ring is a face trimmed to
    // part of its patch, and its interior in the parameter domain is that part.
    // The loops, in the surface's parameter domain.
    let (us, vs) = surface.domain();
    let period = us[1] - us[0];
    let closed = crate::nurbs_intersect::closes_along(surface, true) && period > 1e-12;
    let closed_v = crate::nurbs_intersect::closes_along(surface, false) && (vs[1] - vs[0]) > 1e-12;
    if !closed && closed_v {
        // Transpose a v-periodic NURBS surface so every periodic band, seam-splitting, and chart
        // unwrapping path handles it uniformly along `u`; swapping `u <-> v` flips `du x dv`.
        let transposed = transpose_nurbs_surface(surface);
        return trimmed_patch_cached(
            body,
            face,
            &transposed,
            sense.flipped(),
            edge_cache,
            tolerance,
        );
    }
    let mut projection = None;
    let mut parameter: Vec<Vec<Point3>> = Vec::with_capacity(rings.len());
    for ring in rings.iter() {
        parameter.push(invert_nurbs_ring(
            face,
            surface,
            ring,
            us,
            vs,
            closed,
            closed_v,
            tolerance,
            &mut projection,
        )?);
    }
    // A closed-in-u polar cap or belt may be bounded by a single loop containing paired F/R
    // meridian seam edges (e.g. an ellipsoid dome truncated at a latitude circle). Strip the
    // paired seam edges before sweeping `patch_band` / `trimmed_periodic_band` so the seam itself
    // is never swept into overlapping sliver triangles.
    if closed
        && face.loops.len() == 1
        && let Some(seam_chains) =
            split_nurbs_seam_chains(body, &face.loops[0], edge_cache, tolerance)
    {
        if seam_chains.len() == 1
            && let Ok(uv_rim) = invert_nurbs_ring(
                face,
                surface,
                &seam_chains[0],
                us,
                vs,
                closed,
                closed_v,
                tolerance,
                &mut projection,
            )
            && let Some(triangles) = patch_band(surface, &uv_rim, &seam_chains[0], sense, tolerance)
        {
            return Ok(triangles);
        }
        if seam_chains.len() == 2
            && let (Ok(uv0), Ok(uv1)) = (
                invert_nurbs_ring(
                    face,
                    surface,
                    &seam_chains[0],
                    us,
                    vs,
                    closed,
                    closed_v,
                    tolerance,
                    &mut projection,
                ),
                invert_nurbs_ring(
                    face,
                    surface,
                    &seam_chains[1],
                    us,
                    vs,
                    closed,
                    closed_v,
                    tolerance,
                    &mut projection,
                ),
            )
            && let Some(strip) = trimmed_periodic_band(
                &SurfaceDef::Nurbs(Box::new(surface.clone())),
                cadio_model::Domain::new(us[0], us[1], vs[0], vs[1]),
                sense,
                &seam_chains,
                &[uv0, uv1],
                tolerance,
            )
        {
            return Ok(strip);
        }
    }
    if let ([ring], [uv]) = (rings.as_slice(), parameter.as_slice())
        && let Some(triangles) = super::polar::trimmed_disk(surface, sense, tolerance, ring, uv)
    {
        return Ok(triangles);
    }
    // A winding rim bounds a strip up to the patch boundary or a second winding rim.
    // These loops enclose no polygon in the parameter chart.
    if parameter.len() == 1
        && let Some(triangles) = patch_band(surface, &parameter[0], &rings[0], sense, tolerance)
    {
        return Ok(triangles);
    }
    if closed
        && rings.len() == 2
        && let Some(strip) = trimmed_periodic_band(
            &SurfaceDef::Nurbs(Box::new(surface.clone())),
            cadio_model::Domain::new(us[0], us[1], vs[0], vs[1]),
            sense,
            &rings,
            &parameter,
            tolerance,
        )
    {
        return Ok(strip);
    }
    // Even exactly coincident end rows do not extend the evaluator's knot
    // interval. Triangulate in one continuous chart and wrap for evaluation.
    if closed {
        for ring in &mut parameter {
            let mut previous: Option<f64> = None;
            for point in ring.iter_mut() {
                let mut u = point.x;
                match previous {
                    Some(previous) => {
                        while u - previous > period * 0.5 {
                            u -= period;
                        }
                        while previous - u > period * 0.5 {
                            u += period;
                        }
                    }
                    None => {
                        while u - us[0] > period {
                            u -= period;
                        }
                        while us[0] - u > period {
                            u += period;
                        }
                    }
                }
                point.x = u;
                previous = Some(u);
            }
        }
    }
    // On a closed periodic NURBS tube, STEP exporters sometimes tag a small interior cutout as
    // `FACE_OUTER_BOUND` and the full seam-split outer boundary as `FACE_BOUND`. In the 2D UV
    // chart the enclosing outer boundary strictly has the largest area; place it at index 0 so
    // `triangulate_rings` treats all smaller loops as holes.
    if parameter.len() >= 2
        && let Some((max_idx, max_area)) = parameter
            .iter()
            .enumerate()
            .map(|(i, ring)| (i, signed_parameter_area(ring).abs()))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    {
        let first_area = signed_parameter_area(&parameter[0]).abs();
        if max_idx != 0 && max_area > first_area * (1.0 + 1e-6) {
            parameter.swap(0, max_idx);
            rings.swap(0, max_idx);
        }
    }
    let mut originals: std::collections::BTreeMap<(i64, i64), Point3> =
        std::collections::BTreeMap::new();
    for (ring, points) in parameter.iter().zip(&rings) {
        for (point, stated) in ring.iter().zip(points) {
            originals.insert(parameter_key(point.x, point.y), *stated);
        }
    }
    let (span_u, span_v) = (
        parameter_span(&parameter, true),
        parameter_span(&parameter, false),
    );
    let aspect = (span_u / span_v.max(1e-12)).max(span_v / span_u.max(1e-12));
    let is_narrow = aspect > 16.0;
    let steps = patch_steps(surface, tolerance).max(2);
    // One ring is a region with no hole in it, and a region the rays from one interior point cover
    // is filled by rings: the rim's own points stay the outer ring, so the chord a neighbour draws
    // is the chord this face draws, and the rows inside are the surface's own samples. High-aspect
    // narrow trims skip radial ring-fill and use constrained ear-clipping + chordal refinement.
    let filled = (parameter.len() == 1 && !is_narrow)
        .then(|| {
            let max_rows = chordal_ring_rows(
                surface,
                &parameter[0],
                steps,
                tolerance,
                closed,
                us[0],
                period,
            );
            ring_fill(&parameter[0], RingRows::Chordal(max_rows))
        })
        .flatten();
    let place_corners = |corners: &[[Point3; 3]]| -> Vec<Triangle> {
        let mut triangles = Vec::with_capacity(corners.len());
        for corners in corners {
            let mut placed = [Point3::new(0.0, 0.0, 0.0); 3];
            for (slot, corner) in corners.iter().enumerate() {
                let key = parameter_key(corner.x, corner.y);
                placed[slot] = originals.get(&key).copied().unwrap_or_else(|| {
                    refine::eval_nurbs_param(surface, corner.x, corner.y, closed, us[0], period).0
                });
            }
            let mut triangle = Triangle {
                a: placed[0],
                b: placed[1],
                c: placed[2],
            };
            if sense == Sense::Reversed {
                std::mem::swap(&mut triangle.b, &mut triangle.c);
            }
            triangles.push(triangle);
        }
        triangles
    };
    let placed_is_manifold = |tris: &[Triangle]| -> bool {
        let q3 = |p: Point3| {
            [
                (p.x * 1e9).round() as i64,
                (p.y * 1e9).round() as i64,
                (p.z * 1e9).round() as i64,
            ]
        };
        let mut counts: BTreeMap<([i64; 3], [i64; 3]), usize> = BTreeMap::new();
        for t in tris {
            let (a, b, c) = (q3(t.a), q3(t.b), q3(t.c));
            if a == b || b == c || c == a {
                return false;
            }
            for (u, v) in [(a, b), (b, c), (c, a)] {
                let key = if u < v { (u, v) } else { (v, u) };
                let entry = counts.entry(key).or_insert(0);
                *entry += 1;
                if *entry > 2 {
                    return false;
                }
            }
        }
        true
    };
    if let Some(corners) = filled {
        return Ok(place_corners(&corners));
    }
    let mut rim: BTreeSet<RimEdge> = BTreeSet::new();
    for ring in &parameter {
        for index in 0..ring.len() {
            let one = parameter_key(ring[index].x, ring[index].y);
            let next = ring[(index + 1) % ring.len()];
            let two = parameter_key(next.x, next.y);
            rim.insert(if one < two { (one, two) } else { (two, one) });
        }
    }
    // For curved multi-loop or non-star-shaped NURBS faces, seed a constrained interior UV lattice
    // via Spade CDT (matching `ChordalPatchSampler`'s 64-step ceiling), conformally refine interior
    // edges within a bounded per-face triangle budget to catch nonuniform knots and localized
    // bulges, and verify 3D manifoldness before accepting.
    const MAX_CDT_SEED_STEPS: usize = 64;
    const MAX_CDT_REFINE_TRIANGLES: usize = 6_144;
    const MAX_CDT_REFINE_PASSES: usize = 6;
    let (iso_u, iso_v) = ChordalPatchSampler::new(tolerance).iso_steps(surface);
    let dom_u = (us[1] - us[0]).abs().max(1e-12);
    let dom_v = (vs[1] - vs[0]).abs().max(1e-12);
    let grid_u = ((iso_u as f64 * (span_u / dom_u)).ceil() as usize).clamp(2, MAX_CDT_SEED_STEPS);
    let grid_v = ((iso_v as f64 * (span_v / dom_v)).ceil() as usize).clamp(2, MAX_CDT_SEED_STEPS);
    let (scale_u, scale_v) = {
        let (u_lo, u_hi, v_lo, v_hi) = parameter.iter().flatten().fold(
            (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ),
            |(ul, uh, vl, vh), p| (ul.min(p.x), uh.max(p.x), vl.min(p.y), vh.max(p.y)),
        );
        let um = 0.5 * (u_lo + u_hi);
        let vm = 0.5 * (v_lo + v_hi);
        let mut phys_u = 0.0_f64;
        let mut phys_v = 0.0_f64;
        let mut prev_u = refine::eval_nurbs_param(surface, u_lo, vm, closed, us[0], period).0;
        let mut prev_v = refine::eval_nurbs_param(surface, um, v_lo, closed, us[0], period).0;
        for step in 1..=4 {
            let f = step as f64 / 4.0;
            let pu = refine::eval_nurbs_param(
                surface,
                u_lo + (u_hi - u_lo) * f,
                vm,
                closed,
                us[0],
                period,
            )
            .0;
            phys_u += prev_u.distance(pu);
            prev_u = pu;
            let pv = refine::eval_nurbs_param(
                surface,
                um,
                v_lo + (v_hi - v_lo) * f,
                closed,
                us[0],
                period,
            )
            .0;
            phys_v += prev_v.distance(pv);
            prev_v = pv;
        }
        (
            (phys_u / span_u.max(1e-12)).max(1e-6),
            (phys_v / span_v.max(1e-12)).max(1e-6),
        )
    };
    if (iso_u > 2 || iso_v > 2)
        && let Some(cdt_tris) =
            super::periodic::angular_grid_scaled(&parameter, grid_u, grid_v, scale_u, scale_v)
    {
        let refined_cdt = refine_nurbs_parameter_mesh_with_budget(
            surface,
            cdt_tris.clone(),
            &rim,
            tolerance,
            closed,
            us[0],
            period,
            MAX_CDT_REFINE_TRIANGLES,
            MAX_CDT_REFINE_PASSES,
        );
        let placed = place_corners(&refined_cdt);
        if placed_is_manifold(&placed) {
            return Ok(placed);
        }
        let placed_raw = place_corners(&cdt_tris);
        if placed_is_manifold(&placed_raw) {
            return Ok(placed_raw);
        }
    }
    let clipped = triangulate_rings(&parameter, Vector3::new(0.0, 0.0, 1.0))?;
    let corners = refine_nurbs_parameter_mesh(
        surface,
        clipped
            .into_iter()
            .map(|triangle| [triangle.a, triangle.b, triangle.c])
            .collect(),
        &rim,
        tolerance,
        closed,
        us[0],
        period,
    );
    Ok(place_corners(&corners))
}

/// Invert a cached 3D ring of samples onto `surface`'s `(u, v)` parameter domain, using warm-start
/// Newton continuation and falling back to global inversion / closest-point projection.
#[allow(clippy::too_many_arguments)]
fn invert_nurbs_ring<'a>(
    face: &cadio_model::Face,
    surface: &'a cadio_model::NurbsSurface,
    ring: &[Point3],
    us: [f64; 2],
    vs: [f64; 2],
    closed: bool,
    closed_v: bool,
    tolerance: Tolerance,
    projection: &mut Option<crate::nurbs::TrimProjection<'a>>,
) -> Result<Vec<Point3>, KernelError> {
    let mut loop_ = Vec::with_capacity(ring.len());
    let mut prev_uv: Option<(f64, f64)> = None;
    let mut verified_gap = 0.0_f64;
    let base_tol = tolerance.linear().max(face.tolerance.linear()).max(1e-12);
    let patch_ext = patch_extent(surface);
    let max_gap = base_tol.max(0.05 * patch_ext).max(0.1);
    let warm_cap = base_tol.max(5e-3).min(max_gap);
    for point in ring {
        // A warm start may stop at the seam while the next point lies on its other side.
        // Admit the face's own tolerance (and a bounded multiple of the last globally verified
        // offset along a per-edge-widened trim) without feeding back warm residuals, preventing
        // multiplicative drift while avoiding redundant global searches per vertex.
        let warm_tol = base_tol.max((verified_gap * 1.15).min(warm_cap));
        let warm = prev_uv.and_then(|seed| warm_start_nurbs_uv(surface, *point, seed, warm_tol));
        let (u, v) = match warm {
            Some((u, v)) => {
                let gap = crate::nurbs::evaluate_point(surface, u, v).distance(*point);
                if gap <= base_tol {
                    verified_gap = verified_gap.min(gap);
                }
                (u, v)
            }
            None => {
                let (gap, u, v) = projection
                    .get_or_insert_with(|| crate::nurbs::TrimProjection::new(surface))
                    .closest_within(*point, max_gap)
                    .ok_or_else(|| {
                        KernelError::unsupported(
                            Capability::MassProperties,
                            "a trim sample is not on its own surface within the body's tolerance, so it cannot be \
                             inverted into the parameter domain",
                        )
                    })?;
                verified_gap = gap;
                (u, v)
            }
        };
        prev_uv = Some((u, v));
        loop_.push(Point3::new(u, v, 0.0));
    }
    if closed {
        align_seam(&mut loop_, us, |p| &mut p.x);
    }
    if closed_v {
        align_seam(&mut loop_, vs, |p| &mut p.y);
    }
    Ok(loop_)
}

/// Split a single loop containing paired F/R seam edges into 1 or 2 contiguous non-seam rings
/// (e.g. a truncated polar cap with a meridian seam, or a seam-split periodic band).
fn split_nurbs_seam_chains(
    body: &Body,
    loop_: &cadio_model::Loop,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<Vec<Vec<Point3>>> {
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
    if chains.is_empty() || chains.len() > 2 {
        return None;
    }
    let mut rings = Vec::with_capacity(chains.len());
    for chain in chains {
        let pts = super::rings::ring_of_chain_cached(body, chain, edge_cache, tolerance);
        if pts.len() < 3 {
            return None;
        }
        rings.push(pts);
    }
    Some(rings)
}

fn transpose_nurbs_surface(surface: &cadio_model::NurbsSurface) -> cadio_model::NurbsSurface {
    let nu = surface.control.len();
    let nv = surface.control.first().map_or(0, Vec::len);
    let mut control = vec![vec![Point3::new(0.0, 0.0, 0.0); nu]; nv];
    let mut weights = vec![vec![1.0; nu]; nv];
    for i in 0..nu {
        for j in 0..nv {
            control[j][i] = surface.control[i][j];
            weights[j][i] = surface.weights[i][j];
        }
    }
    cadio_model::NurbsSurface {
        degree_u: surface.degree_v,
        degree_v: surface.degree_u,
        control,
        weights,
        knots_u: surface.knots_v.clone(),
        knots_v: surface.knots_u.clone(),
    }
}

/// Closest-point UV projection fallback on a `NurbsSurface` when `nurbs::invert` cannot reach
/// within `1e-2` (e.g. production STEP edge-to-surface gaps). Boundary vertices are still snapped
/// back to exact cached 3D edge samples via `originals`.
pub(super) fn patch_extent(surface: &cadio_model::NurbsSurface) -> f64 {
    let mut low = Point3::new(f64::MAX, f64::MAX, f64::MAX);
    let mut high = Point3::new(f64::MIN, f64::MIN, f64::MIN);
    for row in &surface.control {
        for p in row {
            low = Point3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z));
            high = Point3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z));
        }
    }
    if low.x > high.x {
        1.0
    } else {
        low.distance(high)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_model::{
        BodyKind, Coedge, CurveDef, CurveRef, Edge, Face, Loop, NurbsSurface, Shell, SurfaceDef,
        SurfaceRef, Vertex,
    };

    #[test]
    fn trim_projection_restarts_across_a_closed_seam_before_accepting_a_gap() {
        // A rectangular tube with its seam in the middle of one flat side.
        let control = [
            (1., 0.),
            (1., 1.),
            (-1., 1.),
            (-1., -1.),
            (1., -1.),
            (1., 0.),
        ]
        .map(|(x, y)| vec![Point3::new(x, y, 0.), Point3::new(x, y, 1.)])
        .to_vec();
        let surface = NurbsSurface::new(
            1,
            1,
            control,
            vec![vec![1.; 2]; 6],
            vec![0., 0., 1., 2., 3., 4., 5., 5.],
            vec![0., 0., 1., 1.],
        )
        .expect("tube");
        let tol = Tolerance::for_scale(10.);
        let face = Face {
            id: EntityId::new(1),
            surface: SurfaceRef(0),
            loops: Vec::new(),
            sense: Sense::Forward,
            domain: None,
            tolerance: tol,
        };
        let points = [(-0.01, 0.2), (0.0003, 0.2), (0.01, 0.8), (-0.0003, 0.8)]
            .map(|(y, z)| Point3::new(1., y, z));
        let (u, v) = surface.domain();
        let ring = invert_nurbs_ring(&face, &surface, &points, u, v, true, false, tol, &mut None)
            .expect("the entire trim lies on the patch");
        for (uv, point) in ring.iter().zip(points) {
            let gap = crate::nurbs::evaluate(&surface, uv.x, uv.y)
                .0
                .distance(point);
            assert!(gap <= tol.linear(), "{uv:?} misses {point:?} by {gap}");
        }
    }

    #[test]
    fn cdt_multi_loop_nurbs_mesh_refines_nonuniform_localized_bulge_within_tolerance() {
        // Build a degree-3 NURBS surface on [0, 10] x [0, 10] with tightly clustered interior
        // knots forming a localized C1 bulge at u in [2.1, 2.7], v in [2.1, 2.7]. Because the
        // face carries an internal hole at [6, 8] x [6, 8], it takes the Spade CDT path.
        let knots_u = vec![
            0.0, 0.0, 0.0, 0.0, 2.1, 2.4, 2.4, 2.7, 10.0, 10.0, 10.0, 10.0,
        ];
        let knots_v = vec![
            0.0, 0.0, 0.0, 0.0, 2.1, 2.4, 2.4, 2.7, 10.0, 10.0, 10.0, 10.0,
        ];
        // Greville abscissae for these knots: [0, 0.7, 1.5, 2.3, 2.5, 5.033, 7.567, 10].
        let greville = [
            0.0,
            0.7,
            1.5,
            2.3,
            2.5,
            5.033333333333333,
            7.566666666666666,
            10.0,
        ];
        let mut control = vec![vec![Point3::new(0.0, 0.0, 0.0); 8]; 8];
        for (i, &u) in greville.iter().enumerate() {
            for (j, &v) in greville.iter().enumerate() {
                let z = if (3..=4).contains(&i) && (3..=4).contains(&j) {
                    2.5
                } else {
                    0.0
                };
                control[i][j] = Point3::new(u, v, z);
            }
        }
        let weights = vec![vec![1.0; 8]; 8];
        let surface = NurbsSurface::new(3, 3, control, weights, knots_u, knots_v)
            .expect("valid localized-bulge NURBS surface");
        let peak_z = crate::nurbs::evaluate(&surface, 2.4, 2.4).0.z;
        assert!(
            peak_z > 1.0,
            "expected pronounced localized bulge, got {peak_z}"
        );

        let tol = Tolerance::stated(0.02, 1e-3, 1e-6).expect("valid tolerance");
        // Verify unrefined uniform CDT alone misses the localized bulge peak significantly.
        let outer_uv = vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 10.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
        ];
        let hole_uv = vec![
            Point3::new(6.0, 6.0, 0.0),
            Point3::new(6.0, 8.0, 0.0),
            Point3::new(8.0, 8.0, 0.0),
            Point3::new(8.0, 6.0, 0.0),
        ];
        let (iso_u, iso_v) = ChordalPatchSampler::new(tol).iso_steps(&surface);
        let grid_u = iso_u.clamp(2, 64);
        let grid_v = iso_v.clamp(2, 64);
        let raw_cdt = super::super::periodic::angular_grid(&[outer_uv, hole_uv], grid_u, grid_v)
            .expect("raw CDT succeeds");
        let max_mesh_sag = |tris: &[Triangle]| -> f64 {
            let mut worst = 0.0_f64;
            for t in tris {
                let centroid = Point3::new(
                    (t.a.x + t.b.x + t.c.x) / 3.0,
                    (t.a.y + t.b.y + t.c.y) / 3.0,
                    (t.a.z + t.b.z + t.c.z) / 3.0,
                );
                if let Some((u, v)) = crate::nurbs::invert(&surface, centroid, 5.0) {
                    let on_surf = crate::nurbs::evaluate(&surface, u, v).0;
                    worst = worst.max(on_surf.distance(centroid));
                }
            }
            worst
        };
        let raw_3d: Vec<Triangle> = raw_cdt
            .iter()
            .map(|c| Triangle {
                a: crate::nurbs::evaluate(&surface, c[0].x, c[0].y).0,
                b: crate::nurbs::evaluate(&surface, c[1].x, c[1].y).0,
                c: crate::nurbs::evaluate(&surface, c[2].x, c[2].y).0,
            })
            .collect();
        let raw_sag = max_mesh_sag(&raw_3d);
        assert!(
            raw_sag > tol.linear() * 2.0,
            "expected unrefined uniform CDT to exceed tolerance on localized bulge (raw_sag={raw_sag})"
        );

        // Build a matching B-Rep face (outer rectangle + square hole, both on the flat z=0 apron)
        // and verify `trimmed_patch_cached` refines the CDT mesh down within tolerance.
        let mut vertices = Vec::new();
        let mut curves = Vec::new();
        let mut edges = Vec::new();
        let mut edge_cache = BTreeMap::new();
        let mut next_id = 1u64;
        let mut add_loop = |pts: &[(f64, f64)], internal: bool| -> Loop {
            let v_ids: Vec<EntityId> = pts
                .iter()
                .map(|&(x, y)| {
                    let id = EntityId::new(next_id);
                    next_id += 1;
                    vertices.push(Vertex {
                        id,
                        point: Point3::new(x, y, 0.0),
                        tolerance: tol,
                    });
                    id
                })
                .collect();
            let mut coedges = Vec::new();
            for i in 0..pts.len() {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % pts.len()];
                let p0 = Point3::new(x0, y0, 0.0);
                let p1 = Point3::new(x1, y1, 0.0);
                let cref = CurveRef(curves.len());
                curves.push(CurveDef::line(p0, p1));
                let eid = EntityId::new(next_id);
                next_id += 1;
                edges.push(Edge {
                    id: eid,
                    curve: cref,
                    vertices: [v_ids[i], v_ids[(i + 1) % pts.len()]],
                    tolerance: tol,
                });
                edge_cache.insert(eid, vec![p0, p1]);
                coedges.push(Coedge {
                    edge: eid,
                    sense: Sense::Forward,
                    pcurve: None,
                });
            }
            Loop {
                coedges,
                internal,
                split: None,
            }
        };
        let outer_loop = add_loop(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], false);
        let hole_loop = add_loop(&[(6.0, 6.0), (6.0, 8.0), (8.0, 8.0), (8.0, 6.0)], true);
        let face = Face {
            id: EntityId::new(next_id),
            surface: SurfaceRef(0),
            loops: vec![outer_loop, hole_loop],
            sense: Sense::Forward,
            domain: None,
            tolerance: tol,
        };
        let body = Body {
            id: EntityId::new(next_id + 1),
            kind: BodyKind::Sheet,
            shells: vec![Shell::new(vec![face.clone()])],
            edges,
            vertices,
            surfaces: vec![SurfaceDef::Nurbs(Box::new(surface.clone()))],
            curves,
            tolerance: tol,
            sweep: None,
        };

        let refined =
            trimmed_patch_cached(&body, &face, &surface, Sense::Forward, &edge_cache, tol)
                .expect("trimmed_patch_cached succeeds");
        assert!(
            refined.len() > raw_3d.len(),
            "CDT refinement must subdivide triangles over the localized bulge ({} vs {})",
            refined.len(),
            raw_3d.len()
        );
        let refined_sag = max_mesh_sag(&refined);
        assert!(
            refined_sag <= tol.linear() * 2.0,
            "refined CDT mesh sag {refined_sag} exceeded tolerance budget (raw_sag={raw_sag})"
        );
    }
}
