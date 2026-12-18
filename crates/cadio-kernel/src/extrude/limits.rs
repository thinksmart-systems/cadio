//! Geometry-limited extrusion (`extrude_to_limit`) helpers.

use super::offset::norm2;
use super::*;

// ---------------------------------------------------------------------------
// Limit extrude (`extrude_to_limit`) helpers
// ---------------------------------------------------------------------------

pub(super) struct SideLimitPlan {
    pub(super) reach: f64,
    pub(super) min_hit: Option<f64>,
    pub(super) needs_trim: bool,
}

pub(super) fn resolve_side_limit(
    limit: Limit,
    plane: cadio_model::Plane,
    default_dir: cadio_model::Vector3,
    samples: &[Point2],
    target: &Body,
    tolerance: Tolerance,
) -> Result<SideLimitPlan, KernelError> {
    if limit.kind == LimitKind::OffsetFromProfile {
        if !(limit.offset.is_finite() && limit.offset >= 0.0) {
            return Err(KernelError::Degenerate {
                what: "a limit offset must be finite and non-negative",
            });
        }
        return Ok(SideLimitPlan {
            reach: limit.offset,
            min_hit: None,
            needs_trim: false,
        });
    }

    let dir = if limit.reversed {
        default_dir * -1.0
    } else {
        default_dir
    };

    let mut per_ray_hits: Vec<Vec<f64>> = Vec::new();
    for p2 in samples {
        let origin = plane.point_at(p2.x, p2.y, 0.0);
        let mut ts: Vec<f64> = Vec::new();
        for shell in &target.shells {
            for face in &shell.faces {
                for hit in ray_face_hits(target, face, origin, dir, tolerance) {
                    if hit.t > tolerance.linear() {
                        ts.push(hit.t);
                    }
                }
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() <= tolerance.linear() * 4.0);
        if !ts.is_empty() {
            per_ray_hits.push(ts);
        }
    }

    if per_ray_hits.is_empty() {
        return Err(KernelError::Degenerate {
            what: "extrusion ray misses the target body completely",
        });
    }

    let target_slack = target_extent_along(target, plane.origin, dir).max(1.0);
    let min_first = per_ray_hits
        .iter()
        .map(|h| h[0])
        .fold(f64::INFINITY, f64::min);
    let max_first = per_ray_hits.iter().map(|h| h[0]).fold(0.0f64, f64::max);
    let max_all = per_ray_hits
        .iter()
        .flatten()
        .copied()
        .fold(0.0f64, f64::max);

    match limit.kind {
        LimitKind::NextAlongAxis => {
            if (max_first - min_first).abs() <= tolerance.linear() * 4.0 {
                Ok(SideLimitPlan {
                    reach: max_first,
                    min_hit: Some(min_first),
                    needs_trim: false,
                })
            } else {
                Ok(SideLimitPlan {
                    reach: max_first + target_slack * 0.5,
                    min_hit: Some(min_first),
                    needs_trim: true,
                })
            }
        }
        LimitKind::ThroughNextAlongAxis => {
            let max_through = per_ray_hits
                .iter()
                .map(|h| if h.len() >= 2 { h[1] } else { h[0] })
                .fold(0.0f64, f64::max);
            Ok(SideLimitPlan {
                reach: max_through,
                min_hit: Some(min_first),
                needs_trim: false,
            })
        }
        LimitKind::LastAlongAxis => Ok(SideLimitPlan {
            reach: max_all,
            min_hit: Some(min_first),
            needs_trim: false,
        }),
        LimitKind::UntilGeometry => {
            let flat_hit = (max_first - min_first).abs() <= tolerance.linear() * 4.0
                && per_ray_hits.iter().all(|h| h.len() == 1);
            if flat_hit {
                Ok(SideLimitPlan {
                    reach: max_first,
                    min_hit: Some(min_first),
                    needs_trim: false,
                })
            } else {
                let min_second = per_ray_hits
                    .iter()
                    .filter_map(|h| h.get(1).copied())
                    .fold(f64::INFINITY, f64::min);
                let tol4 = tolerance.linear() * 4.0;
                let reach = if min_second.is_finite() && min_second > max_first + tol4 {
                    0.5 * (max_first + min_second)
                } else {
                    max_all + target_slack
                };
                Ok(SideLimitPlan {
                    reach,
                    min_hit: Some(min_first),
                    needs_trim: true,
                })
            }
        }
        LimitKind::OffsetFromProfile => unreachable!(),
    }
}

fn target_extent_along(target: &Body, origin: Point3, dir: cadio_model::Vector3) -> f64 {
    let mut min_d = f64::INFINITY;
    let mut max_d = f64::NEG_INFINITY;
    for v in &target.vertices {
        let d = (v.point - origin).dot(dir);
        min_d = min_d.min(d);
        max_d = max_d.max(d);
    }
    if min_d.is_finite() && max_d.is_finite() {
        (max_d - min_d).abs().max(1.0)
    } else {
        10.0
    }
}

pub(super) fn trim_prism_against_target(
    prism: &Body,
    target: &Body,
    probe: Point3,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let fused = match target.kind {
        BodyKind::Sheet => {
            if let Ok(res) = split_solid_by_sheet(prism, target, true, true, tolerance) {
                res
            } else {
                let mut picked = None;
                for (kf, kb) in [(true, false), (false, true)] {
                    if let Ok(res) = split_solid_by_sheet(prism, target, kf, kb, tolerance)
                        && matches!(
                            classify_point(&res.body, probe, tolerance),
                            Ok(PointLocation::Inside)
                        )
                    {
                        picked = Some(res);
                        break;
                    }
                }
                match picked {
                    Some(res) => res,
                    None => split_solid_by_sheet(prism, target, true, true, tolerance)?,
                }
            }
        }
        BodyKind::Solid => {
            let op = match classify_point(target, probe, tolerance)? {
                PointLocation::Inside => BooleanOperation::Intersection,
                PointLocation::Outside | PointLocation::OnBoundary { .. } => {
                    BooleanOperation::Removal
                }
            };
            general_fuse(prism, target, op, tolerance)?
        }
        BodyKind::Wire => {
            return Err(KernelError::Degenerate {
                what: "cannot trim extrusion against a wire body",
            });
        }
        BodyKind::NonManifold => {
            return Err(KernelError::Degenerate {
                what: "cannot trim extrusion against a non-manifold body",
            });
        }
    };

    if fused.body.shells.len() <= 1 {
        return Ok(fused.body);
    }

    for shell in &fused.body.shells {
        let mut candidate = fused.body.clone();
        candidate.shells = vec![shell.clone()];
        let used_edges: BTreeSet<EntityId> = shell
            .faces
            .iter()
            .flat_map(|f| &f.loops)
            .flat_map(|l| &l.coedges)
            .map(|c| c.edge)
            .collect();
        candidate.edges.retain(|e| used_edges.contains(&e.id));
        let used_vertices: BTreeSet<EntityId> = candidate
            .edges
            .iter()
            .flat_map(|e| [e.vertices[0], e.vertices[1]])
            .collect();
        candidate.vertices.retain(|v| used_vertices.contains(&v.id));
        if matches!(
            classify_point(&candidate, probe, tolerance),
            Ok(PointLocation::Inside)
        ) {
            return Ok(candidate);
        }
    }

    Ok(fused.body)
}

pub(super) fn sample_points_in_profile(profile: &Profile) -> Vec<Point2> {
    let (low, high) = profile.bounds();
    let dx = high[0] - low[0];
    let dy = high[1] - low[1];
    let mut pts = Vec::new();
    for ix in 1..=5 {
        for iy in 1..=5 {
            let p = Point2::new(
                low[0] + dx * (ix as f64) / 6.0,
                low[1] + dy * (iy as f64) / 6.0,
            );
            if point_in_profile_2d(profile, p) {
                pts.push(p);
            }
        }
    }
    if pts.is_empty() {
        // Fallback for narrow/thin-wall profiles: nudge segment midpoints inward along the
        // midpoint's left normal across decreasing step fractions.
        let min_span = dx.min(dy).max(1e-6);
        for scale in [0.05, 0.01, 0.002, 0.0005] {
            let eps = (min_span * scale).max(1e-6);
            for seg in &profile.loops()[0] {
                let mid = seg_midpoint_2d(*seg);
                let t = seg_midpoint_tangent(*seg);
                let inward = Point2::new(mid.x - t.1 * eps, mid.y + t.0 * eps);
                if point_in_profile_2d(profile, inward) {
                    pts.push(inward);
                }
            }
            if !pts.is_empty() {
                break;
            }
        }
    }
    pts
}

fn seg_midpoint_tangent(seg: Segment) -> (f64, f64) {
    match seg {
        Segment::Line { from, to } => norm2(to.x - from.x, to.y - from.y),
        Segment::Arc {
            centre, from, turn, ..
        } => {
            let a0 = (from.y - centre.y).atan2(from.x - centre.x);
            let amid = a0 + 0.5 * seg.sweep();
            let (rx, ry) = (amid.cos(), amid.sin());
            match turn {
                Turn::Ccw => (-ry, rx),
                Turn::Cw => (ry, -rx),
            }
        }
    }
}

fn seg_midpoint_2d(seg: Segment) -> Point2 {
    match seg {
        Segment::Line { from, to } => Point2::new(0.5 * (from.x + to.x), 0.5 * (from.y + to.y)),
        Segment::Arc {
            centre,
            radius,
            from,
            ..
        } => {
            let a0 = (from.y - centre.y).atan2(from.x - centre.x);
            let amid = a0 + 0.5 * seg.sweep();
            Point2::new(
                centre.x + radius * amid.cos(),
                centre.y + radius * amid.sin(),
            )
        }
    }
}

fn point_in_profile_2d(profile: &Profile, p: Point2) -> bool {
    let loops = profile.loops();
    if loops.is_empty() || !point_in_loop_2d(&loops[0], p) {
        return false;
    }
    for hole in &loops[1..] {
        if point_in_loop_2d(hole, p) {
            return false;
        }
    }
    true
}

fn point_in_loop_2d(segs: &[Segment], p: Point2) -> bool {
    // Sample each arc into 16 chords for fast, robust 2D ray-casting parity.
    let mut inside = false;
    let mut ray_cross = |a: Point2, b: Point2| {
        if (a.y > p.y) != (b.y > p.y) {
            let x_int = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x_int {
                inside = !inside;
            }
        }
    };
    for seg in segs {
        match *seg {
            Segment::Line { from, to } => ray_cross(from, to),
            Segment::Arc {
                centre,
                radius,
                from,
                ..
            } => {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let sweep = seg.sweep();
                let steps = 16;
                let mut prev = from;
                for k in 1..=steps {
                    let ang = a0 + sweep * (k as f64) / (steps as f64);
                    let curr =
                        Point2::new(centre.x + radius * ang.cos(), centre.y + radius * ang.sin());
                    ray_cross(prev, curr);
                    prev = curr;
                }
            }
        }
    }
    inside
}
