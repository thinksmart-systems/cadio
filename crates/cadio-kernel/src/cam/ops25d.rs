//! 2.5D exact B-Rep toolpath generators: `Facing`, `Pocket25D`, `Contour25D`, and `DrillCycle`.

use std::collections::BTreeSet;

use cadio_model::{
    Body, CurveDef, EdgeId, FaceId, Point2, Sense, SurfaceDef, ToolSpec, ToolpathMove,
};

use super::{CamError, body_aabb, face_outward_normal, face_surface, find_face, sample_loop_3d};

/// Maximum permitted concentric inward clearing rings in `Pocket25D` before explicit refusal.
pub const MAX_POCKET_RINGS: usize = 2_048;

/// Generate raster zig-zag planar `Facing` passes from `stock_z_top_mm` down to `target_z_mm`.
pub(crate) fn generate_facing(
    body: &Body,
    tool: &ToolSpec,
    stock_z_top_mm: f64,
    target_z_mm: f64,
    stepover_mm: f64,
    axial_depth_mm: f64,
    safe_z_mm: f64,
) -> Result<Vec<ToolpathMove>, CamError> {
    let bounds = body_aabb(body)?;
    let r = tool.radius_mm();
    let clear_z = stock_z_top_mm.max(bounds.max.z) + safe_z_mm;

    let x_min = bounds.min.x - r - 1.0;
    let x_max = bounds.max.x + r + 1.0;
    let y_min = bounds.min.y - r * 0.5;
    let y_max = bounds.max.y + r * 0.5;

    let z_levels = stepdown_levels(stock_z_top_mm, target_z_mm, axial_depth_mm);
    let mut moves = Vec::new();
    moves.push(ToolpathMove::Rapid {
        to: [x_min, y_min, clear_z],
    });

    for z in z_levels {
        let y_passes = sample_span(y_min, y_max, stepover_mm);
        let mut forward = true;
        for (pass_idx, y) in y_passes.into_iter().enumerate() {
            let (xs, xe) = if forward {
                (x_min, x_max)
            } else {
                (x_max, x_min)
            };
            if pass_idx == 0 {
                moves.push(ToolpathMove::Rapid {
                    to: [xs, y, clear_z],
                });
                moves.push(ToolpathMove::Linear {
                    to: [xs, y, z],
                    feed_mm_min: tool.plunge_mm_min,
                });
            } else {
                moves.push(ToolpathMove::Linear {
                    to: [xs, y, z],
                    feed_mm_min: tool.feed_mm_min,
                });
            }
            moves.push(ToolpathMove::Linear {
                to: [xe, y, z],
                feed_mm_min: tool.feed_mm_min,
            });
            forward = !forward;
        }
        moves.push(ToolpathMove::Rapid {
            to: [if forward { x_min } else { x_max }, y_max, clear_z],
        });
    }

    Ok(moves)
}

/// Generate exact B-Rep `Pocket25D` clearing toolpaths from a planar pocket floor face.
///
/// Refuses with [`CamError::InaccessibleFeature`] when the cutter radius + finish allowance
/// cannot fit inside the pocket boundary.
#[allow(clippy::too_many_arguments)]
pub(crate) fn generate_pocket_25d(
    body: &Body,
    tool: &ToolSpec,
    floor_face_id: FaceId,
    stepover_mm: f64,
    axial_depth_mm: f64,
    finish_allowance_mm: f64,
    safe_z_mm: f64,
    gouge_tol: f64,
) -> Result<Vec<ToolpathMove>, CamError> {
    let face = find_face(body, floor_face_id)?;
    let surface = face_surface(body, face)?;
    let outward =
        face_outward_normal(surface, face.sense).ok_or_else(|| CamError::InaccessibleFeature {
            operation: "pocket_25d".to_owned(),
            face_id: Some(floor_face_id),
            reason: "pocket floor face must be planar".to_owned(),
        })?;
    if outward.z < 0.999 {
        return Err(CamError::InaccessibleFeature {
            operation: "pocket_25d".to_owned(),
            face_id: Some(floor_face_id),
            reason: format!(
                "pocket floor normal ({:.3}, {:.3}, {:.3}) is not aligned with +Z machining axis (use Indexed5Axis for tilted pockets)",
                outward.x, outward.y, outward.z
            ),
        });
    }

    let outer = face
        .outer_loop()
        .ok_or_else(|| CamError::UnsupportedGeometry {
            reason: format!("pocket floor face `{floor_face_id}` has no outer loop"),
        })?;
    let poly3 = sample_loop_3d(body, outer)?;
    let floor_z = poly3.iter().map(|p| p.z).sum::<f64>() / poly3.len() as f64;
    let poly2 = ensure_ccw_2d(poly3.iter().map(|p| Point2::new(p.x, p.y)).collect());

    let bounds = body_aabb(body)?;
    let top_z = bounds.max.z;
    let clear_z = top_z + safe_z_mm;
    let total_depth = (top_z - floor_z).max(0.0);
    if total_depth > tool.flute_length_mm + gouge_tol {
        return Err(CamError::InaccessibleFeature {
            operation: "pocket_25d".to_owned(),
            face_id: Some(floor_face_id),
            reason: format!(
                "pocket depth ({total_depth:.3} mm) exceeds tool flute length ({:.3} mm)",
                tool.flute_length_mm
            ),
        });
    }

    let inset_margin = tool.radius_mm() + finish_allowance_mm;
    let first_ring = offset_convex_or_simple_polygon_2d(&poly2, -inset_margin).ok_or_else(|| {
        CamError::InaccessibleFeature {
            operation: "pocket_25d".to_owned(),
            face_id: Some(floor_face_id),
            reason: format!(
                "tool diameter {:.3} mm (plus finish allowance {:.3} mm) is too large to fit inside pocket boundary",
                tool.diameter_mm, finish_allowance_mm
            ),
        }
    })?;

    // Build concentric inward offset rings from outer clearing contour until pocket collapses.
    // When `stepover_mm > cutter_radius`, stepping by full `stepover_mm` can collapse past an
    // uncut central island; step inward with `residual_step <= 0.75 * radius` after primary
    // collapse so zero central stock remains untouched!
    let mut rings = vec![first_ring];
    let mut last_offset = inset_margin;
    let mut collapsed = false;
    while rings.len() < MAX_POCKET_RINGS {
        let next_offset = last_offset + stepover_mm;
        if let Some(inner) = offset_convex_or_simple_polygon_2d(&poly2, -next_offset) {
            rings.push(inner);
            last_offset = next_offset;
        } else {
            collapsed = true;
            break;
        }
    }
    if !collapsed
        && offset_convex_or_simple_polygon_2d(&poly2, -(last_offset + stepover_mm)).is_some()
    {
        return Err(CamError::InvalidParameters {
            reason: format!(
                "pocket_25d requires more than {MAX_POCKET_RINGS} clearing rings at stepover {stepover_mm:.4} mm; \
                 increase stepover_mm or use a larger cutter"
            ),
        });
    }

    let residual_step = (tool.radius_mm() * 0.75).max(1e-3);
    if stepover_mm > residual_step {
        let mut residual_collapsed = false;
        while rings.len() < MAX_POCKET_RINGS {
            let next_offset = last_offset + residual_step;
            if let Some(inner) = offset_convex_or_simple_polygon_2d(&poly2, -next_offset) {
                rings.push(inner);
                last_offset = next_offset;
            } else {
                residual_collapsed = true;
                break;
            }
        }
        if !residual_collapsed
            && offset_convex_or_simple_polygon_2d(&poly2, -(last_offset + residual_step)).is_some()
        {
            return Err(CamError::InvalidParameters {
                reason: format!(
                    "pocket_25d requires more than {MAX_POCKET_RINGS} clearing rings including residual interior cleanup; \
                     use a larger cutter or subdivide the pocket"
                ),
            });
        }
    }
    // Machine inside-out so the cutter plunges near pocket center and spirals outward cleanly.
    rings.reverse();

    let z_levels = if top_z > floor_z + 1e-6 {
        stepdown_levels(top_z, floor_z, axial_depth_mm)
    } else {
        vec![floor_z]
    };

    let mut moves = Vec::new();
    for z in z_levels {
        let start = rings[0][0];
        moves.push(ToolpathMove::Rapid {
            to: [start.x, start.y, clear_z],
        });
        moves.push(ToolpathMove::Linear {
            to: [start.x, start.y, z],
            feed_mm_min: tool.plunge_mm_min,
        });
        for ring in &rings {
            let p0 = ring[0];
            moves.push(ToolpathMove::Linear {
                to: [p0.x, p0.y, z],
                feed_mm_min: tool.feed_mm_min,
            });
            for pt in &ring[1..] {
                moves.push(ToolpathMove::Linear {
                    to: [pt.x, pt.y, z],
                    feed_mm_min: tool.feed_mm_min,
                });
            }
            moves.push(ToolpathMove::Linear {
                to: [p0.x, p0.y, z],
                feed_mm_min: tool.feed_mm_min,
            });
        }
        if let Some(last_ring) = rings.last() {
            let p0 = last_ring[0];
            moves.push(ToolpathMove::Rapid {
                to: [p0.x, p0.y, clear_z],
            });
        }
    }

    Ok(moves)
}

/// Generate exact B-Rep `Contour25D` exterior perimeter passes around a face loop or explicit edges.
#[allow(clippy::too_many_arguments)]
pub(crate) fn generate_contour_25d(
    body: &Body,
    tool: &ToolSpec,
    profile_face_id: Option<FaceId>,
    edge_ids: &[u64],
    depth_mm: f64,
    axial_depth_mm: f64,
    climb: bool,
    safe_z_mm: f64,
) -> Result<Vec<ToolpathMove>, CamError> {
    let bounds = body_aabb(body)?;
    let clear_z = bounds.max.z + safe_z_mm;
    let r = tool.radius_mm();

    if depth_mm > tool.flute_length_mm + 1e-6 {
        return Err(CamError::InaccessibleFeature {
            operation: "contour_25d".to_owned(),
            face_id: profile_face_id,
            reason: format!(
                "contour depth ({depth_mm:.3} mm) exceeds tool flute length ({:.3} mm)",
                tool.flute_length_mm
            ),
        });
    }

    let (top_z, poly2) = if let Some(fid) = profile_face_id {
        let face = find_face(body, fid)?;
        let outer = face
            .outer_loop()
            .ok_or_else(|| CamError::UnsupportedGeometry {
                reason: format!("contour profile face `{fid}` has no outer loop"),
            })?;
        // Check if this is a pure single-circle profile so we can emit exact G02/G03 arcs!
        if outer.coedges.len() == 1
            && let Some(edge) = body.edge(outer.coedges[0].edge)
            && let Some(CurveDef::Circle {
                centre,
                normal,
                radius,
                span,
                ..
            }) = body.curves.get(edge.curve.0)
            && normal.z.abs() > 0.999
            && (span.abs() - std::f64::consts::TAU).abs() < 1e-4
        {
            return generate_circular_contour_25d(
                *centre,
                *radius,
                depth_mm,
                axial_depth_mm,
                climb,
                tool,
                clear_z,
            );
        }
        let poly3 = sample_loop_3d(body, outer)?;
        let z0 = poly3.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
        let p2 = ensure_ccw_2d(poly3.iter().map(|p| Point2::new(p.x, p.y)).collect());
        (z0, p2)
    } else {
        // Explicit edge chain.
        let mut pts = Vec::new();
        let mut max_z = f64::NEG_INFINITY;
        for &raw_eid in edge_ids {
            let eid = EdgeId::new(raw_eid);
            let edge = body
                .edge_by_id(eid)
                .ok_or(CamError::UnknownEdge { edge_id: eid })?;
            let curve =
                body.curves
                    .get(edge.curve.0)
                    .ok_or_else(|| CamError::UnsupportedGeometry {
                        reason: format!("edge `{eid}` missing curve definition"),
                    })?;
            let samples = match curve {
                CurveDef::Line { .. } => 1,
                _ => 16,
            };
            for i in 0..=samples {
                let p = curve.point_at(i as f64 / samples as f64);
                max_z = max_z.max(p.z);
                if pts.last().is_none_or(|prev: &Point2| {
                    prev.x.hypot(prev.y) >= 0.0 && ((prev.x - p.x).hypot(prev.y - p.y) > 1e-6)
                }) {
                    pts.push(Point2::new(p.x, p.y));
                }
            }
        }
        if pts.len() >= 2
            && let (Some(first), Some(last)) = (pts.first(), pts.last())
            && (first.x - last.x).hypot(first.y - last.y) <= 1e-6
        {
            pts.pop();
        }
        if pts.len() < 3 {
            return Err(CamError::UnsupportedGeometry {
                reason: "Contour25D edge chain must form a closed loop with >= 3 points".to_owned(),
            });
        }
        (max_z, ensure_ccw_2d(pts))
    };

    // Offset outward by `tool.radius_mm()` so the cutter exterior kisses the profile walls.
    let mut offset_loop = offset_convex_or_simple_polygon_2d(&poly2, r).ok_or_else(|| {
        CamError::UnsupportedGeometry {
            reason: "failed to compute outward cutter offset for Contour25D".to_owned(),
        }
    })?;
    // Climb milling on an external boss runs clockwise (CW); conventional runs counter-clockwise (CCW).
    if climb {
        offset_loop.reverse();
    }

    let target_z = top_z - depth_mm;
    let z_levels = stepdown_levels(top_z, target_z, axial_depth_mm);
    let mut moves = Vec::new();
    let start = offset_loop[0];
    moves.push(ToolpathMove::Rapid {
        to: [start.x, start.y, clear_z],
    });
    for z in z_levels {
        moves.push(ToolpathMove::Rapid {
            to: [start.x, start.y, clear_z],
        });
        moves.push(ToolpathMove::Linear {
            to: [start.x, start.y, z],
            feed_mm_min: tool.plunge_mm_min,
        });
        for pt in &offset_loop[1..] {
            moves.push(ToolpathMove::Linear {
                to: [pt.x, pt.y, z],
                feed_mm_min: tool.feed_mm_min,
            });
        }
        moves.push(ToolpathMove::Linear {
            to: [start.x, start.y, z],
            feed_mm_min: tool.feed_mm_min,
        });
    }
    moves.push(ToolpathMove::Rapid {
        to: [start.x, start.y, clear_z],
    });
    Ok(moves)
}

fn generate_circular_contour_25d(
    centre: cadio_model::Point3,
    radius: f64,
    depth_mm: f64,
    axial_depth_mm: f64,
    climb: bool,
    tool: &ToolSpec,
    clear_z: f64,
) -> Result<Vec<ToolpathMove>, CamError> {
    let cl_r = radius + tool.radius_mm();
    let top_z = centre.z;
    let target_z = top_z - depth_mm;
    let z_levels = stepdown_levels(top_z, target_z, axial_depth_mm);
    let sx = centre.x + cl_r;
    let sy = centre.y;
    let mx = centre.x - cl_r;
    let my = centre.y;

    let mut moves = vec![ToolpathMove::Rapid {
        to: [sx, sy, clear_z],
    }];
    for z in z_levels {
        moves.push(ToolpathMove::Linear {
            to: [sx, sy, z],
            feed_mm_min: tool.plunge_mm_min,
        });
        // Two exact 180-degree G02/G03 arcs completing the circle cleanly.
        moves.push(ToolpathMove::Arc {
            to: [mx, my, z],
            center_offset_ij: [-cl_r, 0.0],
            clockwise: climb,
            feed_mm_min: tool.feed_mm_min,
        });
        moves.push(ToolpathMove::Arc {
            to: [sx, sy, z],
            center_offset_ij: [cl_r, 0.0],
            clockwise: climb,
            feed_mm_min: tool.feed_mm_min,
        });
    }
    moves.push(ToolpathMove::Rapid {
        to: [sx, sy, clear_z],
    });
    Ok(moves)
}

/// Generate exact B-Rep `DrillCycle` (`G81`/`G83`) moves targeting cylindrical hole faces.
///
/// Refuses oversized drills (`tool.diameter_mm > 2 * hole_radius + gouge_tol`) with
/// [`CamError::InaccessibleFeature`].
pub(crate) fn generate_drill_cycle(
    body: &Body,
    tool: &ToolSpec,
    hole_face_ids: &[u64],
    peck_depth_mm: Option<f64>,
    retract_z_mm: f64,
    safe_z_mm: f64,
    gouge_tol: f64,
) -> Result<Vec<ToolpathMove>, CamError> {
    let bounds = body_aabb(body)?;
    let clear_z = bounds.max.z.max(retract_z_mm) + safe_z_mm;
    let mut seen = BTreeSet::new();
    let mut holes: Vec<(FaceId, f64, f64, f64, f64)> = Vec::new();

    for &raw_id in hole_face_ids {
        let fid = FaceId::new(raw_id);
        if !seen.insert(fid) {
            continue;
        }
        let face = find_face(body, fid)?;
        let surface = face_surface(body, face)?;
        let SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } = surface
        else {
            return Err(CamError::InaccessibleFeature {
                operation: "drill_cycle".to_owned(),
                face_id: Some(fid),
                reason: "target hole face must be cylindrical".to_owned(),
            });
        };
        if face.sense != Sense::Reversed {
            return Err(CamError::InaccessibleFeature {
                operation: "drill_cycle".to_owned(),
                face_id: Some(fid),
                reason: "target cylindrical face is an exterior convex wall, not an interior concave bore"
                    .to_owned(),
            });
        }
        let axis_u = axis
            .normalized()
            .ok_or_else(|| CamError::UnsupportedGeometry {
                reason: format!("cylindrical hole face `{fid}` has zero axis"),
            })?;
        if axis_u.z.abs() < 0.999 {
            return Err(CamError::InaccessibleFeature {
                operation: "drill_cycle".to_owned(),
                face_id: Some(fid),
                reason: "hole axis is not aligned with Z axis (use Indexed5Axis for tilted holes)"
                    .to_owned(),
            });
        }
        let hole_dia = 2.0 * *radius;
        if tool.diameter_mm > hole_dia + gouge_tol {
            return Err(CamError::InaccessibleFeature {
                operation: "drill_cycle".to_owned(),
                face_id: Some(fid),
                reason: format!(
                    "drill diameter ({:.3} mm) exceeds hole bore diameter ({:.3} mm) by {:.4} mm",
                    tool.diameter_mm,
                    hole_dia,
                    tool.diameter_mm - hole_dia
                ),
            });
        }

        // Exact Z span of this cylindrical hole from its boundary loops.
        let mut z_min = f64::INFINITY;
        let mut z_max = f64::NEG_INFINITY;
        for lp in &face.loops {
            let pts = sample_loop_3d(body, lp)?;
            for p in pts {
                z_min = z_min.min(p.z);
                z_max = z_max.max(p.z);
            }
        }
        if !z_min.is_finite() || !z_max.is_finite() || z_max <= z_min {
            return Err(CamError::UnsupportedGeometry {
                reason: format!("could not determine axial span of hole face `{fid}`"),
            });
        }
        let hole_depth = z_max - z_min;
        if hole_depth > tool.flute_length_mm + gouge_tol {
            return Err(CamError::InaccessibleFeature {
                operation: "drill_cycle".to_owned(),
                face_id: Some(fid),
                reason: format!(
                    "hole depth ({hole_depth:.3} mm) exceeds drill flute length ({:.3} mm)",
                    tool.flute_length_mm
                ),
            });
        }

        holes.push((fid, origin.x, origin.y, z_min, z_max));
    }

    // Deterministic hole order sorted by `(x, y, face_id)` for clean rapid traversal.
    holes.sort_by(|a, b| {
        a.1.total_cmp(&b.1)
            .then_with(|| a.2.total_cmp(&b.2))
            .then_with(|| a.0.cmp(&b.0))
    });

    let mut moves = Vec::new();
    if let Some(&(_, x0, y0, _, _)) = holes.first() {
        moves.push(ToolpathMove::Rapid {
            to: [x0, y0, clear_z],
        });
    }
    for &(_, hx, hy, z_min, z_max) in &holes {
        let r_plane = retract_z_mm.max(z_max + 1.0);
        moves.push(ToolpathMove::Drill {
            xy: [hx, hy],
            z_bottom: z_min,
            r_plane,
            peck_depth_mm,
            feed_mm_min: tool.plunge_mm_min,
        });
    }
    if let Some(&(_, xl, yl, _, _)) = holes.last() {
        moves.push(ToolpathMove::Rapid {
            to: [xl, yl, clear_z],
        });
    }

    Ok(moves)
}

fn stepdown_levels(top_z: f64, bottom_z: f64, axial_depth: f64) -> Vec<f64> {
    if top_z <= bottom_z + 1e-9 {
        return vec![bottom_z];
    }
    let span = top_z - bottom_z;
    let count = (span / axial_depth).ceil().max(1.0) as usize;
    (1..=count)
        .map(|i| {
            if i == count {
                bottom_z
            } else {
                top_z - span * (i as f64 / count as f64)
            }
        })
        .collect()
}

fn sample_span(start: f64, end: f64, step: f64) -> Vec<f64> {
    if end <= start + 1e-9 {
        return vec![start];
    }
    let count = ((end - start) / step).ceil().max(1.0) as usize;
    (0..=count)
        .map(|i| start + (end - start) * (i as f64 / count as f64))
        .collect()
}

fn signed_area_2d(pts: &[Point2]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += a.x * b.y - b.x * a.y;
    }
    0.5 * sum
}

fn ensure_ccw_2d(mut pts: Vec<Point2>) -> Vec<Point2> {
    if signed_area_2d(&pts) < 0.0 {
        pts.reverse();
    }
    pts
}

/// Exact miter-clipped polygon offset (`delta > 0` outward for CCW polygon, `delta < 0` inward).
///
/// Returns `None` if an inward offset collapses the polygon or reverses edge orientation.
pub(crate) fn offset_convex_or_simple_polygon_2d(
    pts: &[Point2],
    delta: f64,
) -> Option<Vec<Point2>> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    // Remove collinear vertices cleanly first.
    let mut clean: Vec<Point2> = Vec::with_capacity(n);
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let e1 = [curr.x - prev.x, curr.y - prev.y];
        let e2 = [next.x - curr.x, next.y - curr.y];
        let cross = e1[0] * e2[1] - e1[1] * e2[0];
        let len1 = e1[0].hypot(e1[1]);
        let len2 = e2[0].hypot(e2[1]);
        if len1 > 1e-9 && len2 > 1e-9 && cross.abs() > 1e-9 * len1 * len2 {
            clean.push(curr);
        }
    }
    let m = clean.len();
    if m < 3 {
        return None;
    }

    // Compute shifted line equations `(p_i + delta * n_i, d_i)` where `n_i` is outward right-hand normal of CCW edge.
    let mut offset_pts = Vec::with_capacity(m);
    for i in 0..m {
        let p_prev = clean[(i + m - 1) % m];
        let p_curr = clean[i];
        let p_next = clean[(i + 1) % m];

        let d1x = p_curr.x - p_prev.x;
        let d1y = p_curr.y - p_prev.y;
        let l1 = d1x.hypot(d1y);
        let d2x = p_next.x - p_curr.x;
        let d2y = p_next.y - p_curr.y;
        let l2 = d2x.hypot(d2y);
        if l1 <= 1e-12 || l2 <= 1e-12 {
            return None;
        }
        let u1x = d1x / l1;
        let u1y = d1y / l1;
        let u2x = d2x / l2;
        let u2y = d2y / l2;

        // Outward normal for CCW edge `(ux, uy)` is `(uy, -ux)`.
        let n1x = u1y;
        let n1y = -u1x;
        let n2x = u2y;
        let n2y = -u2x;

        let a1x = p_curr.x + delta * n1x;
        let a1y = p_curr.y + delta * n1y;
        let a2x = p_curr.x + delta * n2x;
        let a2y = p_curr.y + delta * n2y;

        let det = u1x * u2y - u1y * u2x;
        if det.abs() <= 1e-9 {
            offset_pts.push(Point2::new(0.5 * (a1x + a2x), 0.5 * (a1y + a2y)));
        } else {
            let rx = a2x - a1x;
            let ry = a2y - a1y;
            let t = (rx * u2y - ry * u2x) / det;
            let ix = a1x + t * u1x;
            let iy = a1y + t * u1y;
            if !ix.is_finite() || !iy.is_finite() {
                return None;
            }
            offset_pts.push(Point2::new(ix, iy));
        }
    }

    // For inward offsets (`delta < 0`), verify the polygon has positive remaining area and no edge flipped.
    if delta < 0.0 {
        if signed_area_2d(&offset_pts) <= 1e-6 {
            return None;
        }
        for i in 0..m {
            let orig_e = [
                clean[(i + 1) % m].x - clean[i].x,
                clean[(i + 1) % m].y - clean[i].y,
            ];
            let new_e = [
                offset_pts[(i + 1) % m].x - offset_pts[i].x,
                offset_pts[(i + 1) % m].y - offset_pts[i].y,
            ];
            if orig_e[0] * new_e[0] + orig_e[1] * new_e[1] <= 1e-9 {
                return None;
            }
        }
        // Verify every offset vertex lies strictly inside the original polygon and at distance >= |delta| - eps from edges.
        let required = delta.abs() - 1e-5;
        for &op in &offset_pts {
            if !point_in_polygon_2d(op, &clean) {
                return None;
            }
            let min_edge_d = min_distance_to_polygon_edges_2d(op, &clean);
            if min_edge_d < required {
                return None;
            }
        }
    }

    Some(offset_pts)
}

fn point_in_polygon_2d(p: Point2, poly: &[Point2]) -> bool {
    let n = poly.len();
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        let crosses = (pi.y > p.y) != (pj.y > p.y);
        if crosses {
            let x_int = pj.x + (p.y - pj.y) * (pi.x - pj.x) / (pi.y - pj.y);
            if p.x < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn min_distance_to_polygon_edges_2d(p: Point2, poly: &[Point2]) -> f64 {
    let n = poly.len();
    let mut best = f64::INFINITY;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let abx = b.x - a.x;
        let aby = b.y - a.y;
        let len_sq = abx * abx + aby * aby;
        let t = if len_sq <= 1e-18 {
            0.0
        } else {
            (((p.x - a.x) * abx + (p.y - a.y) * aby) / len_sq).clamp(0.0, 1.0)
        };
        let cx = a.x + t * abx;
        let cy = a.y + t * aby;
        best = best.min((p.x - cx).hypot(p.y - cy));
    }
    best
}
