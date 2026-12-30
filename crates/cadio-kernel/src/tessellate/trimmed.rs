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
    let edge_cache = discretize_edges(body, tolerance);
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
    let closed_v = crate::surface_eval::spline_periods(surface).1.is_some();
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
            && let Some(carrier) = body.surface(face.surface)
            && let Some(strip) = trimmed_periodic_band(
                carrier,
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
    // A winding rim bounds a strip up to the patch boundary or a second winding rim.
    // These loops enclose no polygon in the parameter chart.
    if parameter.len() == 1
        && let Some(triangles) = patch_band(surface, &parameter[0], &rings[0], sense, tolerance)
    {
        return Ok(triangles);
    }
    if closed
        && rings.len() == 2
        && let Some(carrier) = body.surface(face.surface)
        && let Some(strip) = trimmed_periodic_band(
            carrier,
            cadio_model::Domain::new(us[0], us[1], vs[0], vs[1]),
            sense,
            &rings,
            &parameter,
            tolerance,
        )
    {
        return Ok(strip);
    }
    // A chart the evaluator wraps reads a run past its own end; a clamped rational patch reads the
    // end as its boundary row, so a rim that crosses the seam comes back from the inversion in two
    // pieces. The pieces are unwrapped into the one band the region actually is, and a parameter
    // that leaves the box is read back as its remainder when the mesh is placed on the patch. A
    // chart whose period is exact is left as it is: the evaluator already wraps it.
    let unwrapped = closed && !wraps_along_u(surface);
    if unwrapped {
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
                unwrapped,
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
                placed[slot] = match originals.get(&key) {
                    Some(point) => *point,
                    None if unwrapped => {
                        let u = us[0] + (corner.x - us[0]).rem_euclid(period);
                        crate::nurbs::evaluate(surface, u, corner.y).0
                    }
                    None => crate::nurbs::evaluate(surface, corner.x, corner.y).0,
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
    // For curved multi-loop or non-star-shaped NURBS faces, seed a constrained interior UV lattice
    // via Spade CDT (certified 2-manifold in UV and verified non-collapsed in 3D) before falling
    // back to ear-clipping + chordal edge refinement.
    let (iso_u, iso_v) = ChordalPatchSampler::new(tolerance).iso_steps(surface);
    let dom_u = (us[1] - us[0]).abs().max(1e-12);
    let dom_v = (vs[1] - vs[0]).abs().max(1e-12);
    let grid_u = ((iso_u as f64 * (span_u / dom_u)).ceil() as usize).clamp(2, 64);
    let grid_v = ((iso_v as f64 * (span_v / dom_v)).ceil() as usize).clamp(2, 64);
    if (iso_u > 2 || iso_v > 2)
        && let Some(cdt_tris) = super::periodic::angular_grid(&parameter, grid_u, grid_v)
    {
        let placed = place_corners(&cdt_tris);
        if placed_is_manifold(&placed) {
            return Ok(placed);
        }
    }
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
    let corners = refine_nurbs_parameter_mesh(
        surface,
        clipped
            .into_iter()
            .map(|triangle| [triangle.a, triangle.b, triangle.c])
            .collect(),
        &rim,
        tolerance,
        unwrapped,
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
    for point in ring {
        let base_tol = tolerance.linear().max(1e-12);
        let warm = prev_uv.and_then(|seed| {
            let mut admitted = base_tol;
            loop {
                if let Some(found) = warm_start_nurbs_uv(surface, *point, seed, admitted) {
                    return Some(found);
                }
                if admitted >= 1e-3 {
                    return None;
                }
                admitted *= 10.0;
            }
        });
        let (u, v) = match warm {
            Some(uv) => uv,
            None => {
                let mut admitted = base_tol;
                let inverted = loop {
                    match crate::nurbs::invert(surface, *point, admitted) {
                        Some(found) => break Some(found),
                        None if admitted < 1e-2 => admitted *= 10.0,
                        None => break None,
                    }
                };
                match inverted {
                    Some(uv) => uv,
                    None => {
                        let patch_ext = patch_extent(surface);
                        let max_gap = face
                            .tolerance
                            .linear()
                            .max(tolerance.linear())
                            .max(0.05 * patch_ext)
                            .max(0.1);
                        projection
                            .get_or_insert_with(|| crate::nurbs::TrimProjection::new(surface))
                            .parameters(*point, max_gap)
                            .ok_or_else(|| {
                                KernelError::unsupported(
                                    Capability::MassProperties,
                                    "a trim sample is not on its own surface within the body's tolerance, so it cannot be \
                     inverted into the parameter domain",
                                )
                            })?
                    }
                }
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

/// Whether the evaluator reads this patch past its own `u` end.
///
/// That is exactly the period `SurfaceEval` states for a patch: its first and last control rows are
/// the same net with the same weights. A patch that closes only to the last bits is the clamped box
/// it is written as, and its parameter has to be read back as a remainder instead.
fn wraps_along_u(surface: &cadio_model::NurbsSurface) -> bool {
    let rows = surface.control.len();
    if rows < 2 {
        return false;
    }
    let columns = surface.control[0].len();
    (0..columns).all(|column| {
        surface.control[0][column] == surface.control[rows - 1][column]
            && surface.weights[0][column] == surface.weights[rows - 1][column]
    })
}
