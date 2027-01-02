//! Signed integrals on regular NURBS charts.
use super::{Capability, GAUSS, KernelError, Sums, exact, per_span, shells, spans};
use crate::nurbs::{TrimProjection, evaluate};
use cadio_model::{Body, BodyKind, Domain, Face, NurbsSurface, PCurve, Sense, SurfaceDef, Vector3};

/// An explicit, continuous walk along the four sides of the knot rectangle.
/// Sides can be subdivided. Strict progress and a single visit to the lower
/// left corner rule out backtracking and multiple turns.
fn full_panel(face: &Face, surface: &NurbsSurface) -> bool {
    let [rim] = face.loops.as_slice() else {
        return false;
    };
    let ([u0, u1], [v0, v1]) = surface.domain();
    // The trim walk must prove full coverage even when no construction box
    // was recorded. An explicit box must agree with that same rectangle.
    if rim.internal
        || rim.split.is_some()
        || face
            .domain
            .is_some_and(|d| d != Domain::new(u0, u1, v0, v1))
    {
        return false;
    }
    let mut previous = rim.coedges.last().and_then(|c| c.pcurve_at(1.));
    let mut turns = 0;
    for edge in &rim.coedges {
        let Some(PCurve::Line2 { from, to }) = edge.pcurve else {
            return false;
        };
        let (a, b) = match edge.sense {
            Sense::Forward => (from, to),
            Sense::Reversed => (to, from),
        };
        if previous != Some(a) || !(u0..=u1).contains(&a.x) || !(v0..=v1).contains(&a.y) {
            return false;
        }
        previous = Some(b);
        let dx = (b.x - a.x) * face.sense.sign();
        let dy = (b.y - a.y) * face.sense.sign();
        if !(dy == 0. && ((a.y == v0 && dx > 0.) || (a.y == v1 && dx < 0.))
            || dx == 0. && ((a.x == u0 && dy < 0.) || (a.x == u1 && dy > 0.)))
        {
            return false;
        }
        if a.x == u0 && a.y == v0 {
            turns += 1;
        }
    }
    turns == 1
}

/// For a homogeneous monomial f of degree k, div(p f) = (3+k) f.
/// Integrate the three orders together, with p relative to the same origin
/// as the signed volume. A partially covered patch needs its own trim.
pub(super) fn full_patch_moments(body: &Body) -> Result<Option<(f64, Sums, Vector3)>, KernelError> {
    if body.kind != BodyKind::Solid
        || !body.shells.iter().flat_map(|s| &s.faces).all(|face| {
            matches!(body.surface(face.surface), Some(SurfaceDef::Nurbs(patch)) if full_panel(face, patch))
        })
    {
        return Ok(None);
    }
    let local = shells::local_frame(body);
    let (body, origin) = local
        .as_ref()
        .map_or((body, Vector3::ZERO), |(b, o)| (b, *o));
    let mut total = 0.;
    let mut sums = Sums::default();
    for shell in &body.shells {
        let uses = exact::edge_uses(std::slice::from_ref(shell));
        if uses.is_empty() || uses.values().any(|&pair| pair != (1, 1)) {
            return Err(KernelError::InvalidTopology { check: "edge use" });
        }
        for face in &shell.faces {
            let SurfaceDef::Nurbs(surface) = &body.surfaces[face.surface.0] else {
                return Ok(None);
            };
            if !rims_agree(body, face, surface) {
                return Err(KernelError::InvalidTopology {
                    check: "3D and 2D disagree",
                });
            }
            per_span(surface, 2, |p, normal, w| {
                let flux = face.sense.sign() * w * Vector3::from(p).dot(normal);
                total += flux / 3.;
                let xyz = [p.x, p.y, p.z];
                for (i, a) in xyz.into_iter().enumerate() {
                    sums.first[i] += flux * a / 4.;
                    for (j, b) in xyz.into_iter().enumerate() {
                        sums.second[i][j] += flux * a * b / 5.;
                    }
                }
            });
        }
    }
    if !total.is_finite() || total <= 0. {
        return Err(KernelError::InvalidTopology {
            check: "no enclosed volume",
        });
    }
    Ok(Some((total, sums, origin)))
}

// Green's theorem with a primitive integrated from u_min to the edge.
// The two partials include the Jacobian.
pub(super) fn terms(
    body: &Body,
    face: &Face,
    surface: &cadio_model::SurfaceDef,
) -> Result<Option<(f64, f64)>, KernelError> {
    let cadio_model::SurfaceDef::Nurbs(surface) = surface else {
        return Ok(None);
    };
    if face.loops.is_empty()
        || face.loops.iter().any(|ring| ring.coedges.is_empty())
        || crate::nurbs_intersect::closes_along(surface.as_ref(), true)
        || crate::nurbs_intersect::closes_along(surface.as_ref(), false)
    {
        return Ok(None);
    }
    // Use each coedge's own verified PCurve directly when it agrees densely with the 3D edge
    // curve on the surface; fall back to spatial `TrimProjection` only for unstated or loose pcurves.
    let analytic = face.loops.iter().all(|ring| {
        ring.coedges
            .iter()
            .all(|c| !matches!(c.pcurve, None | Some(PCurve::Nurbs2(_))))
    });
    if analytic
        && face.loops.len() == 1
        && !matches!(
            super::patch_region(body, face, surface),
            crate::nurbs::Region::Trimmed
        )
    {
        return Ok(None);
    }
    let face_tol = face.tolerance.linear().max(body.tolerance.linear());
    let mut rim_tol = face_tol;
    for c in face.loops.iter().flat_map(|l| &l.coedges) {
        if let Some(edge) = body.edge(c.edge) {
            rim_tol = rim_tol.max(edge.tolerance.linear());
        }
    }
    // A 3-sided collapsed-pole patch whose single loop traces all 3 non-collapsed boundary
    // iso-curves covers its entire `[u0, u1] x [v0, v1]` domain; defer to exact whole-patch
    // Gauss-Legendre quadrature (whose interior nodes never hit the pole singularity).
    if face.loops.len() == 1
        && crate::nurbs::collapsed_side(surface).is_some()
        && let Some(outer) = crate::tessellate::rings_of(body, face, body.tolerance).first()
        && crate::nurbs::is_full_collapsed_patch(surface, outer, rim_tol).is_some()
    {
        return Ok(None);
    }
    let direct = if analytic || rims_agree(body, face, surface) {
        integrate(body, face, surface, None, face_tol)
    } else {
        None
    };
    direct
        .or_else(|| {
            integrate(
                body,
                face,
                surface,
                Some(TrimProjection::new(surface)),
                face_tol,
            )
        })
        .map(Some)
        .ok_or_else(|| {
            KernelError::unsupported(
                Capability::MassProperties,
                "a spatial trim could not be projected or integrated on its spline patch within tolerance",
            )
        })
}

fn rims_agree(body: &Body, face: &Face, surface: &NurbsSurface) -> bool {
    let face_tol = face.tolerance.linear().max(body.tolerance.linear());
    face.loops.iter().all(|ring| {
        ring.coedges.iter().all(|c| {
            let Some(trim) = c.pcurve.as_ref() else {
                return false;
            };
            let Some(edge) = body.edge(c.edge) else {
                return false;
            };
            let Some(curve) = body.curve(edge.curve) else {
                return false;
            };
            let edge_tol = face_tol.max(edge.tolerance.linear());
            pcurve_densely_agrees(surface, curve, trim, edge_tol)
        })
    })
}

fn pcurve_densely_agrees(
    surface: &NurbsSurface,
    curve: &cadio_model::CurveDef,
    trim: &PCurve,
    tolerance: f64,
) -> bool {
    if let PCurve::Nurbs2(spline) = trim
        && spline.validate().is_err()
    {
        return false;
    }
    let check = |t: f64| {
        let uv = trim.point_at(t);
        evaluate(surface, uv.x, uv.y).0.distance(curve.point_at(t)) <= tolerance
    };
    for step in 0..=32 {
        if !check(step as f64 / 32.0) {
            return false;
        }
    }
    // A straight UV rim can still traverse a very short span of its support.
    // Include breaks on both sides of the comparison in edge parameter order.
    let agrees_on_spans = |knots: &[f64], start: f64, end: f64| {
        start == end
            || spans(knots, start.min(end), start.max(end))
                .into_iter()
                .all(|(a, b)| {
                    [a, (a + b) * 0.5, b]
                        .into_iter()
                        .all(|x| check((x - start) / (end - start)))
                })
    };
    if let cadio_model::CurveDef::Nurbs(spline) = curve {
        let [lo, hi] = spline.domain();
        if !agrees_on_spans(&spline.knots, lo, hi) {
            return false;
        }
    }
    // A sampled UV rim can hit the spatial curve at every uniform probe
    // yet cut across the arc between them. Check its own knot intervals.
    if let PCurve::Nurbs2(spline) = trim {
        let [lo, hi] = spline.domain();
        return agrees_on_spans(&spline.knots, lo, hi);
    }
    if let PCurve::Line2 { from, to } = trim {
        return agrees_on_spans(&surface.knots_u, from.x, to.x)
            && agrees_on_spans(&surface.knots_v, from.y, to.y);
    }
    true
}

fn integrate(
    body: &Body,
    face: &Face,
    surface: &NurbsSurface,
    projection: Option<TrimProjection<'_>>,
    tolerance: f64,
) -> Option<(f64, f64)> {
    let mut total_area = 0.;
    let mut total_term = 0.;
    let states_holes = face.states_holes();
    let collapsed = crate::nurbs::collapsed_side(surface);
    let pole_point = collapsed.map(|(along_u, side)| {
        let ([u0, u1], [v0, v1]) = surface.domain();
        if along_u {
            evaluate(surface, u0, if side == 0 { v0 } else { v1 }).0
        } else {
            evaluate(surface, if side == 0 { u0 } else { u1 }, v0).0
        }
    });
    for (loop_index, ring) in face.loops.iter().enumerate() {
        let mut area = 0.;
        let mut term = 0.;
        let mut corners = std::collections::BTreeMap::new();
        for c in &ring.coedges {
            let edge = body.edge(c.edge)?;
            let curve = body.curve(edge.curve)?;
            let sense = body.edge_curve_sense(edge);
            let sign = if c.sense == sense { 1. } else { -1. };
            let edge_tol = tolerance.max(edge.tolerance.linear());
            let trim = if projection.is_none() {
                let trim = c.pcurve.as_ref()?;
                let support = body.surface(face.surface)?;
                if !crate::pcurve::agrees(support, curve, trim, edge_tol) {
                    return None;
                }
                Some(trim)
            } else {
                None
            };

            // Close the walk at the shared vertices in stored curve order.
            // Even a tolerance-sized gap would multiply the full strip width.
            // A vertex at a collapsed pole maps to the entire collapsed boundary side, so two
            // incident edges legitimately arrive at different transverse parameters and must not
            // share a single pinned `(u, v)` coordinate.
            let mut ends = edge.vertices;
            if sense == cadio_model::Sense::Reversed {
                ends.reverse();
            }
            let mut corner = |i: usize| -> Option<Option<(f64, f64)>> {
                let vertex = body.vertex(ends[i])?;
                let limit = vertex.tolerance.linear().max(edge_tol);
                // By the triangle inequality, a vertex within `vertex.tolerance` of its edge curve
                // whose edge curve lies within `edge_tol` of the surface can legitimately stand up
                // to `vertex.tolerance + edge_tol` from the surface.
                let surf_limit = vertex.tolerance.linear() + edge_tol;
                // A closed curve can start anywhere along its seam.
                let closed = ends[0] == ends[1];
                let shared = if closed {
                    curve.point_at(0.)
                } else {
                    vertex.point
                };
                if curve.point_at(i as f64).distance(shared) > limit {
                    return None;
                }
                if pole_point.is_some_and(|pole| shared.distance(pole) <= surf_limit) {
                    return Some(None);
                }
                if !closed && let Some(&uv) = corners.get(&vertex.id) {
                    return Some(Some(uv));
                }
                let uv = if let Some(projection) = &projection {
                    projection.parameters(shared, surf_limit)?
                } else {
                    // Refine from the stated branch. A global projection can
                    // jump to another branch near a pole.
                    let seed = trim?.point_at(if closed { 0. } else { i as f64 });
                    let ([u0, u1], [v0, v1]) = surface.domain();
                    let (gap, u, v) = crate::surface_eval::refine_spline(
                        surface,
                        shared.into(),
                        (seed.x, seed.y),
                        (u0, u1),
                        (v0, v1),
                    )?;
                    (gap <= surf_limit).then_some((u, v))?
                };
                if !closed {
                    corners.insert(vertex.id, uv);
                }
                Some(Some(uv))
            };
            let endpoints = [corner(0)?, corner(1)?];
            let ([u0, u1], [v0, v1]) = surface.domain();
            let snap_pole = |uv: &mut (f64, f64)| {
                if let Some((along_u, side)) = collapsed {
                    if along_u {
                        uv.1 = if side == 0 { v0 } else { v1 };
                    } else {
                        uv.0 = if side == 0 { u0 } else { u1 };
                    }
                }
            };
            // Preserve the face/body quadrature accuracy budget (`tolerance`) while admitting
            // per-edge geometric surface-fit residuals up to `edge_tol`.
            let (a, t) = boundary_terms(surface, tolerance, |count| {
                let mut points = if let Some(projection) = &projection {
                    let (gap, points) = projection.sample_curve(curve, count)?;
                    if gap > edge_tol {
                        return None;
                    }
                    points
                } else {
                    let trim = trim?;
                    (0..=count)
                        .map(|i| {
                            let p = trim.point_at(f64::from(i) / f64::from(count));
                            (p.x, p.y)
                        })
                        .collect()
                };
                if let Some(uv) = endpoints[0] {
                    *points.first_mut()? = uv;
                } else {
                    snap_pole(points.first_mut()?);
                }
                if let Some(uv) = endpoints[1] {
                    *points.last_mut()? = uv;
                } else {
                    snap_pole(points.last_mut()?);
                }
                Some(points)
            })?;
            area += sign * a;
            term += sign * t;
        }
        if area.abs() <= 0. {
            return None;
        }
        let is_hole = if states_holes {
            ring.internal
        } else {
            loop_index > 0
        };
        let loop_area = area.abs();
        let loop_term = term * area.signum();
        if is_hole {
            total_area -= loop_area;
            total_term -= loop_term;
        } else {
            total_area += loop_area;
            total_term += loop_term;
        }
    }
    (total_area > 0.).then_some((total_area, total_term))
}

/// On each knot span both the projected chord and the midpoint strip
/// have a leading quadratic error. Cancel it using nested walks and
/// check convergence in physical units for both area and flux.
fn boundary_terms(
    surface: &NurbsSurface,
    tolerance: f64,
    sample: impl Fn(u32) -> Option<Vec<(f64, f64)>>,
) -> Option<(f64, f64)> {
    struct LevelWalk {
        points: Vec<(f64, f64)>,
        fine: (f64, f64),
        mid: (f64, f64),
    }
    let mut prev: Option<LevelWalk> = None;
    for level in 0..=6 {
        let points = sample(64 << level)?;
        // A boundary moving by the linear tolerance sweeps a strip
        // of that width. Flux also scales with distance to the origin.
        let mut length = 0.;
        let mut reach = 0_f64;
        let mut last = None;
        for &(u, v) in points.iter().step_by(4) {
            let p = evaluate(surface, u, v).0;
            if let Some(q) = last {
                length += p.distance(q);
            }
            last = Some(p);
            reach = reach.max(Vector3::from(p).length());
        }
        let budget = length * tolerance;
        let walk = |stride| strips(surface, &points, stride, tolerance);
        let fine = walk(1)?;
        // When `points` nests the previous level's samples bit-for-bit at even indices,
        // `walk(2)` and `walk(4)` are identical to the previous level's `fine` and `mid`.
        let reused = prev.as_ref().and_then(|prior| {
            (prior.points.len() >= 2
                && prior.points.len() * 2 - 1 == points.len()
                && prior
                    .points
                    .iter()
                    .enumerate()
                    .all(|(i, &p)| points[i * 2] == p))
            .then_some((prior.fine, prior.mid))
        });
        let (mid, coarse) = match reused {
            Some(pair) => pair,
            None => (walk(2)?, walk(4)?),
        };
        let extrapolate = |a: f64, b: f64| a + (a - b) / 3.;
        let area = extrapolate(fine.0, mid.0);
        let flux = extrapolate(fine.1, mid.1);
        if (area - extrapolate(mid.0, coarse.0)).abs() <= budget
            && (flux - extrapolate(mid.1, coarse.1)).abs() <= budget * reach
        {
            return Some((area, flux));
        }
        prev = Some(LevelWalk { points, fine, mid });
    }
    None
}

fn strips(
    surface: &NurbsSurface,
    points: &[(f64, f64)],
    stride: usize,
    tolerance: f64,
) -> Option<(f64, f64)> {
    let mut area = 0.;
    let mut term = 0.;
    let from_upper = crate::nurbs::collapsed_side(surface) == Some((false, 1));
    let mut iso = crate::nurbs::IsoVSlice::new();
    for pair in points.windows(stride + 1).step_by(stride) {
        let (u0, v0) = pair[0];
        let (u1, v1) = pair[stride];
        if v0 == v1 {
            continue;
        }
        // The Jacobian can jump at a knot in either direction.
        // Keep the sign of the walk even for a descending segment.
        for (a, b) in spans(&surface.knots_v, v0.min(v1), v0.max(v1)) {
            let v = (a + b) * 0.5;
            let u = u0 + (u1 - u0) * ((v - v0) / (v1 - v0));
            let (da, dt) = strip(surface, &mut iso, from_upper, u, v, tolerance)?;
            let width = (b - a).copysign(v1 - v0);
            area += width * da;
            term += width * dt;
        }
    }
    Some((area, term))
}

// Refining the boundary alone cannot see quadrature error along u.
// Compare each primitive against its two halves. A linear displacement
// sweeps area at a rate bounded by |dv| per unit of v.
fn strip(
    surface: &NurbsSurface,
    iso: &mut crate::nurbs::IsoVSlice,
    from_upper: bool,
    end: f64,
    v: f64,
    tolerance: f64,
) -> Option<(f64, f64)> {
    iso.reset(surface, v);
    let sample = |a: f64, b: f64| {
        let (mut area, mut flux) = (0., 0.);
        let half = (b - a) * 0.5;
        for (node, w) in GAUSS {
            let (p, du, dv) = iso.eval(surface, a + half * (1. + node));
            let normal = du.cross(dv);
            area += w * half * normal.length();
            flux += w * half * Vector3::from(p).dot(normal) / 3.;
        }
        (area, flux)
    };
    let ([u_min, u_max], _) = surface.domain();
    // Anchor the Green's-theorem u-primitive at `u_max` when `u = u_max` is a collapsed pole so
    // any jump along the collapsed boundary contributes zero.
    let (intervals, sign) = if from_upper {
        (spans(&surface.knots_u, end, u_max), -1.0)
    } else {
        (spans(&surface.knots_u, u_min, end), 1.0)
    };
    let mut area = 0.;
    let mut flux = 0.;
    let mut pending = Vec::new();
    for &(a, b) in &intervals {
        let (p, _, dv) = iso.eval(surface, (a + b) * 0.5);
        let reach = Vector3::from(p).length().max(tolerance);
        let budget = tolerance * dv.length() / intervals.len() as f64;
        pending.push((a, b, sample(a, b), budget, 0));
        while let Some((lo, hi, whole, limit, depth)) = pending.pop() {
            let mid = (lo + hi) * 0.5;
            let left = sample(lo, mid);
            let right = sample(mid, hi);
            let da = left.0 + right.0;
            let dt = left.1 + right.1;
            if (da - whole.0).abs() <= limit && (dt - whole.1).abs() <= limit * reach {
                area += da;
                flux += dt;
            } else if depth < 16 {
                pending.push((mid, hi, right, limit * 0.5, depth + 1));
                pending.push((lo, mid, left, limit * 0.5, depth + 1));
            } else {
                return None;
            }
        }
    }
    Some((sign * area, sign * flux))
}
