use super::*;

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
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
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
    let seam_eps = (period * 1e-5).max(1e-7);
    let mut projection = None;
    let mut parameter: Vec<Vec<Point3>> = Vec::with_capacity(rings.len());
    for ring in rings.iter() {
        // The loop is inverted, not taken from the face's own statement of it: the ring is what the
        // neighbour across the rim draws, and a boundary the two faces drew from different sources met a
        // few parts in ten thousand apart — 512 open edges round one cap, one per rim point.
        let mut loop_ = Vec::with_capacity(ring.len());
        let mut prev_uv: Option<(f64, f64)> = None;
        for point in ring {
            // A rim's samples are the vertices of a polygon on the surface, so they miss it by the polygon's
            // own chord error and not by the body's tolerance: the admission is raised until that error is
            // covered, and the samples themselves stay the ones the neighbour draws.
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
            let (mut u, v) = match warm {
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
                            projection.get_or_insert_with(|| crate::nurbs::TrimProjection::new(surface)).parameters(*point,max_gap)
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
            // On a u-periodic NURBS patch, seam points satisfy `S(u0, v) == S(u1, v)`. Keep a
            // newly inverted seam sample on the same side of the seam as its predecessor so
            // long meridian edges never jump diagonally across the parameter box.
            if closed
                && let Some((pu, _)) = prev_uv
                && ((u - us[0]).abs() <= seam_eps || (u - us[1]).abs() <= seam_eps)
            {
                u = if (us[1] - pu).abs() < (us[0] - pu).abs() {
                    us[1]
                } else {
                    us[0]
                };
            }
            prev_uv = Some((u, v));
            loop_.push(Point3::new(u, v, 0.0));
        }
        if closed
            && loop_.len() >= 2
            && ((loop_[0].x - us[0]).abs() <= seam_eps || (loop_[0].x - us[1]).abs() <= seam_eps)
            && let Some(anchor) = loop_
                .iter()
                .skip(1)
                .find(|p| (p.x - us[0]).abs() > seam_eps && (p.x - us[1]).abs() > seam_eps)
                .copied()
        {
            let target = if (us[1] - anchor.x).abs() < (us[0] - anchor.x).abs() {
                us[1]
            } else {
                us[0]
            };
            for pt in &mut loop_ {
                if (pt.x - us[0]).abs() <= seam_eps || (pt.x - us[1]).abs() <= seam_eps {
                    pt.x = target;
                } else {
                    break;
                }
            }
        }
        parameter.push(loop_);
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
            refine_nurbs_parameter_mesh(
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
    Ok(triangles)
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
