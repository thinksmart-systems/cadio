use super::*;

/// A spherical face's triangles: rings about the cap's own axis, ending on the trim loop's own
/// samples, because that ring is the edge the neighbouring face draws too.
pub(crate) fn sphere_cap(
    body: &Body,
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let refuse =
        |reason: &'static str| KernelError::unsupported(Capability::MassProperties, reason);
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.is_empty() || face.is_pure_seam_loop() {
        let surface = SurfaceDef::Sphere { centre, radius };
        let domain = cadio_model::Domain::new(
            0.0,
            std::f64::consts::TAU,
            -std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
        );
        return Ok(parameter_grid(&surface, domain, face.sense, tolerance));
    }
    if rings.len() != 1 {
        return sphere_multi_loop(body, face, centre, radius, edge_cache, tolerance);
    }
    let trim = &rings[0];
    if trim.len() < 3 {
        return Err(refuse("the spherical face's trim has no measurable ring"));
    }
    // The cap turns about the line from the sphere's centre to the trim's middle. A ring that
    // passes through the centre leaves two equal halves, and the loops do not say which one the
    // face is, so that face is refused rather than guessed.
    let middle = trim.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
        sum + Vector3::from(*point)
    }) * (1.0 / trim.len() as f64);
    let from_centre = middle - Vector3::from(centre);
    let thin = from_centre.length() <= tolerance.linear;
    // A ring that passes through the centre still names which half it bounds: its own winding about
    // the sphere's outward side. The face's sense says which way that is, so a ball is two
    // hemispheres whose loops wind the same way and whose poles point opposite.
    let axis = match from_centre.normalized() {
        Some(axis) if !thin => axis,
        _ => match polygon_area_vector(trim).normalized() {
            Some(normal) if face.sense == cadio_model::Sense::Forward => normal,
            Some(normal) => normal * -1.0,
            None => {
                return Err(refuse(
                    "the spherical face's trim has no plane, so the face does not say which half \
                     of the sphere it is",
                ));
            }
        },
    };
    let phi_max = if thin {
        std::f64::consts::FRAC_PI_2
    } else {
        (from_centre.length() / radius).clamp(-1.0, 1.0).acos()
    };
    if phi_max <= 1e-9 || phi_max >= std::f64::consts::PI - 1e-9 {
        return Err(refuse(
            "the spherical face is a whole sphere, so there is no trim to end its rings on",
        ));
    }
    // Each trim point names a ray from the centre; the rings are those rays at smaller angles from
    // the axis. No chart angle is used, so no branch cut stands between two neighbouring samples.
    let rays: Vec<Vector3> = trim
        .iter()
        .map(|point| {
            let offset = Vector3::from(*point) - Vector3::from(centre);
            (offset - axis * offset.dot(axis))
                .normalized()
                .unwrap_or(axis)
        })
        .collect();
    // The rings are spaced to match the trim's own samples: a ring's turn per point is about
    // `2 pi / count` radians of the sphere, so the cap is equally fine along both.
    let count = trim.len();
    let steps = ((phi_max / (std::f64::consts::TAU / count as f64)).ceil() as usize).clamp(2, 32);
    let mut grid: Vec<Vec<Point3>> = Vec::with_capacity(steps);
    for step in 1..=steps {
        if step == steps {
            grid.push(trim.clone());
            continue;
        }
        let phi = phi_max * step as f64 / steps as f64;
        grid.push(
            rays.iter()
                .map(|ray| {
                    let direction = *ray * phi.sin() + axis * phi.cos();
                    Point3::new(
                        centre.x + radius * direction.x,
                        centre.y + radius * direction.y,
                        centre.z + radius * direction.z,
                    )
                })
                .collect(),
        );
    }
    let pole = Point3::new(
        centre.x + radius * axis.x,
        centre.y + radius * axis.y,
        centre.z + radius * axis.z,
    );
    let mut triangles = Vec::new();
    for index in 0..count {
        let next = (index + 1) % count;
        // The fan runs opposite to the strips, so the ring it shares with the first strip is
        // walked one way by each of them: same direction twice would leave the patch open.
        triangles.push(Triangle {
            a: pole,
            b: grid[0][next],
            c: grid[0][index],
        });
    }
    for step in 0..steps - 1 {
        let low = &grid[step];
        let high = &grid[step + 1];
        for index in 0..count {
            let next = (index + 1) % count;
            triangles.push(Triangle {
                a: low[index],
                b: low[next],
                c: high[next],
            });
            triangles.push(Triangle {
                a: low[index],
                b: high[next],
                c: high[index],
            });
        }
    }
    // The whole patch is flipped at most once. Flipping a triangle on its own would leave a quad
    // whose halves disagree, closing the boundary and opening the diagonal.
    // When the pole came from the ring's own winding it already points to the face's outside — the
    // sense chose it — so the winding follows it; a pole taken from the trim's middle is the
    // surface's outward direction only for a forward face.
    // The cap's own outside is the way its pole points when the face is forward, and the
    // opposite direction when the face is a true reversed sphere (cavity/shell/planar-rim).
    let outward = if face.sense == cadio_model::Sense::Forward
        || !crate::mass::is_true_reversed_sphere(body, face)
    {
        axis
    } else {
        axis * -1.0
    };
    let agreement: f64 = triangles
        .iter()
        .map(|t| {
            let ab = Vector3::from(t.b) - Vector3::from(t.a);
            let ac = Vector3::from(t.c) - Vector3::from(t.a);
            ab.cross(ac).dot(outward)
        })
        .sum();
    if agreement < 0.0 {
        for triangle in &mut triangles {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
    }
    Ok(triangles)
}

/// A spherical **belt** between two rings: the collar a bore leaves.
///
/// The two rims are walked together and the surface between them is the great-circle arc from one rim
/// point to the other, so every intermediate ring is on the sphere and each rim's chords are the ones
/// the neighbouring face draws.
pub(super) fn seam_split_belt_rings(
    body: &Body,
    face: &cadio_model::Face,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Option<(Vec<Point3>, Vec<Point3>)> {
    if face.loops.len() != 1 {
        return None;
    }
    let coedges = &face.loops[0].coedges;
    if coedges.len() < 4 {
        return None;
    }
    let mut seam_indices: Vec<usize> = Vec::new();
    let mut counts: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
    for (idx, coedge) in coedges.iter().enumerate() {
        counts.entry(coedge.edge).or_default().push(idx);
    }
    for indices in counts.values() {
        if indices.len() == 2 {
            if !seam_indices.is_empty() {
                return None;
            }
            seam_indices.extend_from_slice(indices);
        }
    }
    if seam_indices.len() != 2 {
        return None;
    }
    let (s0, s1) = (seam_indices[0], seam_indices[1]);
    let ring_a_coedges: Vec<_> = coedges[(s0 + 1)..s1].to_vec();
    let mut ring_b_coedges: Vec<_> = coedges[(s1 + 1)..].to_vec();
    ring_b_coedges.extend_from_slice(&coedges[..s0]);
    if ring_a_coedges.is_empty() || ring_b_coedges.is_empty() {
        return None;
    }
    let ring_a = ring_of_loop_cached(
        body,
        &cadio_model::Loop {
            coedges: ring_a_coedges,
            split: None,
            internal: false,
        },
        edge_cache,
        tolerance,
    );
    let ring_b = ring_of_loop_cached(
        body,
        &cadio_model::Loop {
            coedges: ring_b_coedges,
            split: None,
            internal: false,
        },
        edge_cache,
        tolerance,
    );
    if ring_a.len() < 3 || ring_b.len() < 3 {
        return None;
    }
    Some((ring_a, ring_b))
}

pub(super) fn sphere_zone(
    body: &Body,
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let refuse =
        |reason: &'static str| KernelError::unsupported(Capability::MassProperties, reason);
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.len() != 2 {
        return Err(refuse(
            "a spherical belt needs exactly two rings, one at each of its edges",
        ));
    }
    let (low, high) = (rings[0].clone(), rings[1].clone());
    sphere_zone_rings(face, centre, radius, low, high)
}

pub(super) fn sphere_zone_rings(
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    low: Vec<Point3>,
    mut high: Vec<Point3>,
) -> Result<Vec<Triangle>, KernelError> {
    let refuse =
        |reason: &'static str| KernelError::unsupported(Capability::MassProperties, reason);
    if low.len() < 3 || high.len() < 3 {
        return Err(refuse(
            "a spherical belt's rings must have at least three samples each",
        ));
    }
    if low.len() != high.len() {
        return sphere_zone_unequal(face, centre, radius, &low, &high);
    }
    let centre_vector = Vector3::from(centre);
    let count = low.len();
    // The two rims have to be walked the same way round before they are striped together: the belt's
    // own two loops are walked opposite (each cap of the ball walked its rim the other way), so
    // pairing them by index would twist the belt and half its triangles would face in.
    if count > 2 {
        let along_low = Vector3::from(low[1]) - Vector3::from(low[0]);
        let along_high = Vector3::from(high[1]) - Vector3::from(high[0]);
        if along_low.dot(along_high) < 0.0 {
            high.reverse();
        }
    }
    // Pair the two rims by **angle about the belt's own axis**, choosing between the two ways a rim can
    // be read: away from the first rim's direction, or back along it. Where a rim's loop starts is
    // arbitrary, and a great circle and a small circle can be walked opposite ways; aligning the first
    // point alone then leaves every other point antipodal, and each strip sweeps the other side of the
    // sphere — which is how the band came out as the sphere *less* the band (area 286.956 where the band
    // is 31.4). The candidate with the smaller total gap is the one that pairs point to point.
    if count > 3 {
        let middle = |ring: &[Point3]| -> Vector3 {
            ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
                sum + Vector3::from(*point)
            }) * (1.0 / ring.len() as f64)
        };
        if let Some(axis) = (middle(&low) - middle(&high)).normalized() {
            let helper = if axis.z.abs() < 0.9 {
                Vector3::new(0.0, 0.0, 1.0)
            } else {
                Vector3::new(1.0, 0.0, 0.0)
            };
            let right = axis.cross(helper).normalized().unwrap_or(helper);
            let up = axis.cross(right);
            let angle_of = |point: &Point3| -> f64 {
                let offset = Vector3::from(*point) - centre_vector;
                offset.dot(up).atan2(offset.dot(right))
            };
            let gap = |one: f64, two: f64| -> f64 {
                let mut apart = (one - two).abs();
                if apart > std::f64::consts::PI {
                    apart = std::f64::consts::TAU - apart;
                }
                apart
            };
            let aligned = |ring: &[Point3]| -> Vec<Point3> {
                let target = angle_of(&low[0]);
                let mut best = (f64::INFINITY, 0usize);
                for (index, point) in ring.iter().enumerate() {
                    let apart = gap(angle_of(point), target);
                    if apart < best.0 {
                        best = (apart, index);
                    }
                }
                let mut rotated: Vec<Point3> = ring[best.1..].to_vec();
                rotated.extend_from_slice(&ring[..best.1]);
                rotated
            };
            let mut backwards = high.clone();
            backwards.reverse();
            let forward_ring = aligned(&high);
            let backward_ring = aligned(&backwards);
            let score = |ring: &[Point3]| -> f64 {
                ring.iter()
                    .zip(low.iter())
                    .map(|(one, two)| gap(angle_of(one), angle_of(two)))
                    .sum::<f64>()
            };
            high = if score(&forward_ring) <= score(&backward_ring) {
                forward_ring
            } else {
                backward_ring
            };
        }
    }
    let high = &high;
    if tracing::enabled!(tracing::Level::TRACE) {
        for index in [0usize, 128, 256, 384] {
            let one = low[index % low.len()];
            let two = high[index % high.len()];
            tracing::trace!(
                index,
                one_x = one.x,
                one_y = one.y,
                one_z = one.z,
                two_x = two.x,
                two_y = two.y,
                two_z = two.z,
                "zone_pair",
            );
        }
    }
    let steps = count.div_ceil(2).clamp(2, 32);
    let mut grid: Vec<Vec<Point3>> = Vec::with_capacity(steps + 1);
    for step in 0..=steps {
        // The two boundary rows are the rims themselves, not the sphere's re-evaluation of them: the
        // face across each rim draws those same cached points, and putting them back on the sphere
        // moves them by the rounding the cut left in its circle, which is enough to open every edge
        // of the rim. Only the rows between the rims are interpolated here.
        if step == 0 {
            grid.push(low.clone());
            continue;
        }
        if step == steps {
            grid.push(high.to_vec());
            continue;
        }
        let fraction = step as f64 / steps as f64;
        let mut ring = Vec::with_capacity(count);
        for index in 0..count {
            let one = (Vector3::from(low[index]) - centre_vector).normalized();
            let two = (Vector3::from(high[index]) - centre_vector).normalized();
            let (Some(one), Some(two)) = (one, two) else {
                return Err(refuse("a rim point of the belt is the sphere's own centre"));
            };
            let angle = one.dot(two).clamp(-1.0, 1.0).acos();
            let direction = if angle < 1e-9 {
                one
            } else {
                let sine = angle.sin();
                (one * (((1.0 - fraction) * angle).sin() / sine)
                    + two * ((fraction * angle).sin() / sine))
                    .normalized()
                    .unwrap_or(one)
            };
            let point = centre_vector + direction * radius;
            ring.push(Point3::new(point.x, point.y, point.z));
        }
        grid.push(ring);
    }
    let mut triangles = Vec::with_capacity(steps * count * 2);
    for step in 0..steps {
        for index in 0..count {
            let next = (index + 1) % count;
            let (a, b, c, d) = (
                grid[step][index],
                grid[step][next],
                grid[step + 1][next],
                grid[step + 1][index],
            );
            triangles.push(Triangle { a, b, c });
            triangles.push(Triangle { a, b: c, c: d });
        }
    }
    // The whole belt is flipped at most once, so its halves cannot disagree at a diagonal.
    let outward = |point: Point3| (Vector3::from(point) - centre_vector).normalized();
    let agreement: f64 = triangles
        .iter()
        .map(|triangle| {
            let ab = Vector3::from(triangle.b) - Vector3::from(triangle.a);
            let ac = Vector3::from(triangle.c) - Vector3::from(triangle.a);
            let own = outward(triangle.a).unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            ab.cross(ac).dot(own)
        })
        .sum();
    if (agreement > 0.0) != (face.sense == Sense::Forward) {
        for triangle in &mut triangles {
            std::mem::swap(&mut triangle.b, &mut triangle.c);
        }
    }
    Ok(triangles)
}

/// Stitch a spherical belt whose two latitude rings carry different sample counts.
fn sphere_zone_unequal(
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    low: &[Point3],
    high: &[Point3],
) -> Result<Vec<Triangle>, KernelError> {
    let refuse =
        |reason: &'static str| KernelError::unsupported(Capability::MassProperties, reason);
    let centre_vector = Vector3::from(centre);
    let middle = |ring: &[Point3]| -> Vector3 {
        ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, point| {
            sum + Vector3::from(*point)
        }) * (1.0 / ring.len() as f64)
    };
    let axis = (middle(low) - middle(high))
        .normalized()
        .ok_or_else(|| refuse("spherical belt rings have coinciding centres"))?;
    let helper = if axis.z.abs() < 0.9 {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let right = axis.cross(helper).normalized().unwrap_or(helper);
    let up = axis.cross(right);
    let tau = std::f64::consts::TAU;

    let normalize_ring = |ring: &[Point3]| -> Option<Vec<(f64, Vector3, Point3)>> {
        let mut pts: Vec<(f64, Vector3, Point3)> = Vec::with_capacity(ring.len());
        for p in ring {
            let dir = (Vector3::from(*p) - centre_vector).normalized()?;
            let theta = dir.dot(up).atan2(dir.dot(right)).rem_euclid(tau);
            pts.push((theta, dir, *p));
        }
        // Determine winding turn in theta.
        let mut turn = 0.0;
        for i in 0..pts.len() {
            let mut d = pts[(i + 1) % pts.len()].0 - pts[i].0;
            while d > std::f64::consts::PI {
                d -= tau;
            }
            while d < -std::f64::consts::PI {
                d += tau;
            }
            turn += d;
        }
        if (turn.abs() - tau).abs() > tau * 0.25 {
            return None;
        }
        if turn < 0.0 {
            pts.reverse();
        }
        if let Some((min_idx, _)) = pts
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0))
        {
            pts.rotate_left(min_idx);
        }
        Some(pts)
    };

    let ring_low = normalize_ring(low)
        .ok_or_else(|| refuse("spherical belt ring does not wrap a full turn"))?;
    let ring_high = normalize_ring(high)
        .ok_or_else(|| refuse("spherical belt ring does not wrap a full turn"))?;

    let sample_dir = |ring: &[(f64, Vector3, Point3)], theta: f64| -> Vector3 {
        let n = ring.len();
        let pos = ring.partition_point(|x| x.0 <= theta);
        let (i0, i1) = if pos == 0 || pos >= n {
            (n - 1, 0)
        } else {
            (pos - 1, pos)
        };
        let t0 = ring[i0].0;
        let mut t1 = ring[i1].0;
        if t1 <= t0 {
            t1 += tau;
        }
        let mut tq = theta;
        if tq < t0 {
            tq += tau;
        }
        let span = t1 - t0;
        let frac = if span > 1e-12 {
            ((tq - t0) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d0 = ring[i0].1;
        let d1 = ring[i1].1;
        (d0 * (1.0 - frac) + d1 * frac).normalized().unwrap_or(d0)
    };

    let steps = low.len().max(high.len()).div_ceil(2).clamp(2, 16);
    let u_int = low.len().max(high.len()).clamp(16, 132);
    let mut rows: Vec<Vec<(f64, Point3)>> = Vec::with_capacity(steps + 1);
    rows.push(ring_low.iter().map(|(t, _, p)| (*t, *p)).collect());
    for step in 1..steps {
        let frac = step as f64 / steps as f64;
        let mut row = Vec::with_capacity(u_int);
        for k in 0..u_int {
            let theta = tau * (k as f64 / u_int as f64);
            let one = sample_dir(&ring_low, theta);
            let two = sample_dir(&ring_high, theta);
            let angle = one.dot(two).clamp(-1.0, 1.0).acos();
            let dir = if angle < 1e-9 {
                one
            } else {
                let sine = angle.sin();
                (one * (((1.0 - frac) * angle).sin() / sine) + two * ((frac * angle).sin() / sine))
                    .normalized()
                    .unwrap_or(one)
            };
            let pt = centre_vector + dir * radius;
            row.push((theta, Point3::new(pt.x, pt.y, pt.z)));
        }
        rows.push(row);
    }
    rows.push(ring_high.iter().map(|(t, _, p)| (*t, *p)).collect());

    let mut triangles = Vec::with_capacity(steps * u_int * 2 + low.len() + high.len());
    for r in 0..steps {
        let a = &rows[r];
        let b_in = &rows[r + 1];
        let n_a = a.len();
        let n_b = b_in.len();
        let mut b = b_in.clone();
        let ang_dist = |x: f64, y: f64| -> f64 {
            let mut d = (x - y).abs();
            if d > std::f64::consts::PI {
                d = tau - d;
            }
            d
        };
        if let Some((best_j, _)) = b
            .iter()
            .enumerate()
            .min_by(|(_, p), (_, q)| ang_dist(p.0, a[0].0).total_cmp(&ang_dist(q.0, a[0].0)))
        {
            b.rotate_left(best_j);
        }
        while b[0].0 - a[0].0 > std::f64::consts::PI {
            for item in &mut b {
                item.0 -= tau;
            }
        }
        while a[0].0 - b[0].0 > std::f64::consts::PI {
            for item in &mut b {
                item.0 += tau;
            }
        }
        for j in 1..n_b {
            while b[j].0 < b[j - 1].0 - 1e-12 {
                b[j].0 += tau;
            }
        }
        let u_a = |i: usize| if i < n_a { a[i].0 } else { a[0].0 + tau };
        let u_b = |j: usize| if j < n_b { b[j].0 } else { b[0].0 + tau };
        let mut push_tri = |p0: Point3, p1: Point3, p2: Point3| {
            let ab = Vector3::from(p1) - Vector3::from(p0);
            let ac = Vector3::from(p2) - Vector3::from(p0);
            let cross = ab.cross(ac);
            if cross.length() <= 1e-18 {
                return;
            }
            let own = (Vector3::from(p0) - centre_vector)
                .normalized()
                .unwrap_or(axis);
            let mut tri = Triangle {
                a: p0,
                b: p1,
                c: p2,
            };
            if cross.dot(own) < 0.0 {
                std::mem::swap(&mut tri.b, &mut tri.c);
            }
            if face.sense == Sense::Reversed {
                std::mem::swap(&mut tri.b, &mut tri.c);
            }
            triangles.push(tri);
        };
        let (mut i, mut j) = (0usize, 0usize);
        while i < n_a || j < n_b {
            if i == n_a {
                push_tri(a[0].1, b[j % n_b].1, b[(j + 1) % n_b].1);
                j += 1;
            } else if j == n_b {
                push_tri(a[i % n_a].1, a[(i + 1) % n_a].1, b[0].1);
                i += 1;
            } else if u_a(i + 1) <= u_b(j + 1) {
                push_tri(a[i % n_a].1, a[(i + 1) % n_a].1, b[j % n_b].1);
                i += 1;
            } else {
                push_tri(a[i % n_a].1, b[(j + 1) % n_b].1, b[j % n_b].1);
                j += 1;
            }
        }
    }
    Ok(triangles)
}

/// Mesh a multi-loop or seam-trimmed `Sphere` face preserving exact cached boundary vertices.
pub(super) fn sphere_multi_loop(
    body: &Body,
    face: &cadio_model::Face,
    centre: Point3,
    radius: f64,
    edge_cache: &BTreeMap<EntityId, Vec<Point3>>,
    tolerance: Tolerance,
) -> Result<Vec<Triangle>, KernelError> {
    let surface = SurfaceDef::Sphere { centre, radius };
    let domain = cadio_model::Domain::new(
        0.0,
        std::f64::consts::TAU,
        -std::f64::consts::FRAC_PI_2,
        std::f64::consts::FRAC_PI_2,
    );
    let rings = rings_of_cached(body, face, edge_cache, tolerance);
    if rings.is_empty() {
        return Ok(parameter_grid(&surface, domain, face.sense, tolerance));
    }
    // Check if any ring wraps around world-Z (enclosing a world pole). If none wraps, or if two
    // rings form a world-Z periodic band, `trimmed_parameter_surface` handles it directly.
    let tau = std::f64::consts::TAU;
    let wraps_world_pole = rings.iter().any(|ring| {
        let mut turn = 0.0;
        for i in 0..ring.len() {
            let d0 = Vector3::from(ring[i]) - Vector3::from(centre);
            let d1 = Vector3::from(ring[(i + 1) % ring.len()]) - Vector3::from(centre);
            let u0 = d0.y.atan2(d0.x);
            let u1 = d1.y.atan2(d1.x);
            let mut du = u1 - u0;
            while du > std::f64::consts::PI {
                du -= tau;
            }
            while du < -std::f64::consts::PI {
                du += tau;
            }
            turn += du;
        }
        turn.abs() > std::f64::consts::PI
    });
    if !wraps_world_pole
        && let Some(tris) = trimmed_parameter_surface(
            body, face, &surface, domain, face.sense, edge_cache, tolerance, false,
        )?
    {
        return Ok(tris);
    }

    // Azimuthal projection about the cap pole so pole-enclosing caps with holes (including > 90 deg
    // major caps) become simple 2D polygons with no branch cut.
    let outer = &rings[0];
    let middle = outer.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, p| {
        sum + Vector3::from(*p)
    }) * (1.0 / outer.len() as f64);
    let from_centre = middle - Vector3::from(centre);
    let area_axis = polygon_area_vector(outer).normalized().map(|n| {
        if face.sense == Sense::Forward {
            n
        } else {
            n * -1.0
        }
    });
    let mut axis = area_axis
        .or_else(|| from_centre.normalized())
        .ok_or_else(|| {
            KernelError::unsupported(
                Capability::MassProperties,
                "multi-loop spherical face has degenerate outer boundary",
            )
        })?;
    // If interior hole rings exist, verify the chosen pole keeps the holes inside the outer ring
    // in azimuthal projection (a > 90 deg major cap has `middle - centre` pointing to the missing
    // pole, whereas its outer loop winding or hole side points to the active pole).
    if rings.len() > 1 {
        let hole_mid = rings[1].iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, p| {
            sum + Vector3::from(*p)
        }) * (1.0 / rings[1].len() as f64);
        let hole_dir = (hole_mid - Vector3::from(centre)).normalized();
        let outer_phi = outer
            .iter()
            .map(|p| {
                (Vector3::from(*p) - Vector3::from(centre))
                    .normalized()
                    .unwrap_or(axis)
                    .dot(axis)
                    .clamp(-1.0, 1.0)
                    .acos()
            })
            .sum::<f64>()
            / outer.len() as f64;
        if let Some(hd) = hole_dir {
            let hole_phi = hd.dot(axis).clamp(-1.0, 1.0).acos();
            if hole_phi > outer_phi {
                axis = axis * -1.0;
            }
        }
    }
    let helper = if axis.z.abs() < 0.9 {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let right = axis.cross(helper).normalized().unwrap_or(helper);
    let up = axis.cross(right);
    let centre_vec = Vector3::from(centre);

    let mut projected: Vec<Vec<Point3>> = Vec::with_capacity(rings.len());
    let mut originals: BTreeMap<(i64, i64), Point3> = BTreeMap::new();
    for ring in &rings {
        let mut loop2d = Vec::with_capacity(ring.len());
        for p in ring {
            let d = (Vector3::from(*p) - centre_vec)
                .normalized()
                .unwrap_or(axis);
            let phi = d.dot(axis).clamp(-1.0, 1.0).acos();
            let x = d.dot(right);
            let y = d.dot(up);
            let planar = (x * x + y * y).sqrt();
            let (u, v) = if planar > 1e-12 {
                (phi * x / planar, phi * y / planar)
            } else {
                (0.0, 0.0)
            };
            originals.insert(parameter_key(u, v), *p);
            loop2d.push(Point3::new(u, v, 0.0));
        }
        if loop2d.len() >= 3 {
            projected.push(loop2d);
        }
    }
    if projected.is_empty() {
        return Ok(Vec::new());
    }
    let clipped = triangulate_rings(&projected, Vector3::new(0.0, 0.0, 1.0))?;
    let mut rim: BTreeSet<RimEdge> = BTreeSet::new();
    for ring in &projected {
        for index in 0..ring.len() {
            let one = parameter_key(ring[index].x, ring[index].y);
            let next = ring[(index + 1) % ring.len()];
            let two = parameter_key(next.x, next.y);
            rim.insert(if one < two { (one, two) } else { (two, one) });
        }
    }
    let (span_u, span_v) = (
        parameter_span(&projected, true),
        parameter_span(&projected, false),
    );
    let steps = (steps_for(radius, tolerance) / 4).clamp(4, 32);
    let target = (span_u * span_v / (2 * steps * steps) as f64).max(1e-300);
    let refined = refine_parameter_mesh(
        clipped.into_iter().map(|t| [t.a, t.b, t.c]).collect(),
        &rim,
        target,
    );
    let mut triangles = Vec::with_capacity(refined.len());
    for corners in refined {
        let mut placed = [Point3::new(0.0, 0.0, 0.0); 3];
        for (slot, corner) in corners.iter().enumerate() {
            let key = parameter_key(corner.x, corner.y);
            placed[slot] = match originals.get(&key) {
                Some(p) => *p,
                None => {
                    let phi = (corner.x * corner.x + corner.y * corner.y).sqrt();
                    let dir = if phi > 1e-12 {
                        let c = corner.x / phi;
                        let s = corner.y / phi;
                        axis * phi.cos() + (right * c + up * s) * phi.sin()
                    } else {
                        axis
                    };
                    let pt = centre_vec + dir * radius;
                    Point3::new(pt.x, pt.y, pt.z)
                }
            };
        }
        let ab = Vector3::from(placed[1]) - Vector3::from(placed[0]);
        let ac = Vector3::from(placed[2]) - Vector3::from(placed[0]);
        let cross = ab.cross(ac);
        if cross.length() <= 1e-18 {
            continue;
        }
        let own = (Vector3::from(placed[0]) - centre_vec)
            .normalized()
            .unwrap_or(axis);
        let mut tri = Triangle {
            a: placed[0],
            b: placed[1],
            c: placed[2],
        };
        if (cross.dot(own) > 0.0) != (face.sense == Sense::Forward) {
            std::mem::swap(&mut tri.b, &mut tri.c);
        }
        triangles.push(tri);
    }
    Ok(triangles)
}
