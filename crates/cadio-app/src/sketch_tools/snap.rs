use super::{SketchSnapKind, clean_sketch_zero};
use cadio_model::Point2;

/// Angular capture band (~3.5°) for H / V / Parallel / Perpendicular / Tangent inference.
const ANGLE_SNAP_RAD: f64 = 0.061;
/// Arc-from-line start tangent capture band (~4.5°).
const ARC_TANGENT_SNAP_RAD: f64 = 0.079;
/// Maximum screen-space hit radius (logical pixels) for point snaps.
const POINT_SNAP_PX: f32 = 10.0;
/// Maximum screen-space hit radius (logical pixels) for close-loop & concentric snaps.
const TARGET_SNAP_PX: f32 = 12.0;
/// Maximum screen-space perpendicular deviation (logical pixels) for directional guides.
const DIR_SNAP_PX: f64 = 12.0;

/// Specific geometric target inferred from an active snap for auto-constraint persistence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InferredSnapTarget {
    Origin,
    Horizontal,
    Vertical,
    Parallel { ref_segment: usize },
    Perpendicular { ref_segment: usize },
    Tangent { arc_segment: usize },
    TangentLine { line_segment: usize },
    ConcentricProjected { index: usize, center: Point2 },
    ConcentricArc { arc_segment: usize, center: Point2 },
    Midpoint(Point2),
    Coincident(Point2),
}

/// A live floating constraint badge previewed on the sketch canvas during hover.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LiveConstraintCue {
    pub kind: &'static str,
    pub glyph: &'static str,
    pub label: &'static str,
    pub anchor: Point2,
    pub commits: bool,
}

/// Visual guide geometry in sketch-plane `(u, v)` coordinates rendered while hovering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SnapGuide {
    /// Dashed alignment or directional inference guide line.
    Line {
        from: Point2,
        to: Point2,
        secondary: bool,
    },
    /// Highlight over the referenced existing segment (Parallel, Perpendicular, Midpoint, Tangent).
    ReferenceSegment { from: Point2, to: Point2 },
    /// Right-angle square corner tick (`∟`) at a perpendicular junction.
    PerpendicularCorner {
        corner: Point2,
        dir_a: Point2,
        dir_b: Point2,
    },
    /// Triangle marker (`△`) placed at a snapped segment midpoint.
    MidpointMarker { pos: Point2 },
    /// Filled dot + ring marker (`●`) at a snapped origin, vertex, or close-loop point.
    CoincidentMarker { pos: Point2 },
    /// Double-ring + crosshair (`◎`) at a concentric circle/arc target center.
    ConcentricMarker { center: Point2, radius: Option<f64> },
}

/// Reference circle center candidate for Concentric (`◎`) snapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CircleCenterRef {
    pub center: Point2,
    pub screen: Option<(f32, f32)>,
    pub radius: Option<f64>,
    pub source: CircleCenterSource,
}

/// Origin of a concentric snap candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CircleCenterSource {
    ProjectedCircle(usize),
    SketchArc(usize),
}

/// Reference midpoint candidate (`mid`, optional projected screen point, and host segment endpoints).
pub(crate) type RefMidpoint = (Point2, Option<(f32, f32)>, Point2, Point2);

/// Structured input context for full-tool implicit snap & constraint inference.
pub(crate) struct SnapContext<'a> {
    pub raw: Point2,
    pub screen: (f32, f32),
    pub px_per_unit: Option<f64>,
    pub origin_screen: Option<(f32, f32)>,
    pub first_screen: Option<(f32, f32)>,
    pub tool: &'a str,
    pub anchor: Option<Point2>,
    pub arc_armed: bool,
    pub arc_through: Option<Point2>,
    pub construction: bool,
    pub contour_closed: bool,
    pub auto_constrain: bool,
    pub shift: bool,
    pub alt: bool,
    pub grid_snap: bool,
    pub points: &'a [Point2],
    pub arcs: &'a [(usize, Point2)],
    pub ref_endpoints: &'a [(Point2, Option<(f32, f32)>)],
    pub ref_midpoints: &'a [RefMidpoint],
    pub ref_segments: &'a [(Point2, Point2)],
    pub circle_centers: &'a [CircleCenterRef],
    pub plane_snap_tol: f64,
}

/// Full outcome of snap & implicit constraint inference for hover preview and click commit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SnapOutcome {
    pub point: Point2,
    pub kind: Option<SketchSnapKind>,
    pub target: Option<InferredSnapTarget>,
    pub suppressed: bool,
    pub cues: Vec<LiveConstraintCue>,
    pub guides: Vec<SnapGuide>,
}

pub(crate) fn clean_point(pt: Point2) -> Point2 {
    Point2::new(clean_sketch_zero(pt.x), clean_sketch_zero(pt.y))
}

fn quantize_coord(value: f64, grid_snap: bool) -> f64 {
    let rounded = if grid_snap {
        value.round()
    } else {
        (value * 10.0).round() / 10.0
    };
    clean_sketch_zero(rounded)
}

fn snap_round_dir_point(prev: Point2, dir: Point2, along: f64) -> Point2 {
    clean_point(Point2::new(prev.x + dir.x * along, prev.y + dir.y * along))
}

fn directional_perp_tol(seg_len: f64, plane_snap_tol: f64, px_per_unit: Option<f64>) -> f64 {
    let angular = seg_len * ANGLE_SNAP_RAD.tan();
    let base = 0.08_f64.max(angular);
    if let Some(ppu) = px_per_unit.filter(|p| p.is_finite() && *p > 1e-4) {
        let screen_cap = DIR_SNAP_PX / ppu;
        base.min(screen_cap).max(0.08_f64.min(plane_snap_tol))
    } else {
        base.min(plane_snap_tol * 2.5).max(0.08)
    }
}

fn screen_within(screen: (f32, f32), target: Option<(f32, f32)>, radius_px: f32) -> Option<f64> {
    let (sx, sy) = target?;
    let dist = (sx - screen.0).hypot(sy - screen.1);
    (dist <= radius_px).then_some(f64::from(dist))
}

pub(crate) fn arc_tangent_at_end(from: Point2, through: Point2, to: Point2) -> Option<Point2> {
    let seg = cadio_model::Segment::arc_through(from, through, to).ok()?;
    let cadio_model::Segment::Arc { centre, turn, .. } = seg else {
        return None;
    };
    let rx = to.x - centre.x;
    let ry = to.y - centre.y;
    let r_len = rx.hypot(ry);
    if !r_len.is_finite() || r_len <= 1e-9 {
        return None;
    }
    let ux = rx / r_len;
    let uy = ry / r_len;
    Some(match turn {
        cadio_model::Turn::Ccw => Point2::new(-uy, ux),
        cadio_model::Turn::Cw => Point2::new(uy, -ux),
    })
}

fn arc_tangent_at_start(from: Point2, through: Point2, to: Point2) -> Option<Point2> {
    let seg = cadio_model::Segment::arc_through(from, through, to).ok()?;
    let cadio_model::Segment::Arc { centre, turn, .. } = seg else {
        return None;
    };
    let rx = from.x - centre.x;
    let ry = from.y - centre.y;
    let r_len = rx.hypot(ry);
    if !r_len.is_finite() || r_len <= 1e-9 {
        return None;
    }
    let ux = rx / r_len;
    let uy = ry / r_len;
    Some(match turn {
        cadio_model::Turn::Ccw => Point2::new(-uy, ux),
        cadio_model::Turn::Cw => Point2::new(uy, -ux),
    })
}

fn project_point_onto_segment_interior(pt: Point2, a: Point2, b: Point2) -> Option<(f64, Point2)> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if !len_sq.is_finite() || len_sq <= 1e-9 {
        return None;
    }
    let t = ((pt.x - a.x) * dx + (pt.y - a.y) * dy) / len_sq;
    if !(0.05..=0.95).contains(&t) {
        return None;
    }
    let proj = Point2::new(a.x + dx * t, a.y + dy * t);
    Some((pt.distance(proj), clean_point(proj)))
}

fn cue(
    kind: &'static str,
    glyph: &'static str,
    label: &'static str,
    anchor: Point2,
    commits: bool,
) -> LiveConstraintCue {
    LiveConstraintCue {
        kind,
        glyph,
        label,
        anchor,
        commits,
    }
}

fn extend_guide(from: Point2, to: Point2, extra: f64) -> (Point2, Point2) {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let len = dx.hypot(dy);
    if !len.is_finite() || len <= 1e-9 {
        return (from, to);
    }
    let ux = dx / len;
    let uy = dy / len;
    (from, Point2::new(to.x + ux * extra, to.y + uy * extra))
}

fn closing_edge_cue(
    points: &[Point2],
    arcs: &[(usize, Point2)],
    commits: bool,
) -> Option<LiveConstraintCue> {
    if points.len() < 3 {
        return None;
    }
    let last = *points.last()?;
    let first = points[0];
    let dx = first.x - last.x;
    let dy = first.y - last.y;
    let len = dx.hypot(dy);
    if len <= 0.05 {
        return None;
    }
    let mid = last.midpoint(first);
    if dy.abs() <= 1e-4 && dx.abs() > 0.05 {
        return Some(cue("horizontal", "H", "Horizontal", mid, commits));
    }
    if dx.abs() <= 1e-4 && dy.abs() > 0.05 {
        return Some(cue("vertical", "V", "Vertical", mid, commits));
    }
    // Check tangent leaving preceding arc.
    let prev_seg = points.len() - 2;
    if let Some(&(_, through)) = arcs.iter().find(|(after, _)| *after == prev_seg)
        && let Some(tan_dir) = arc_tangent_at_end(points[prev_seg], through, last)
    {
        let u = Point2::new(dx / len, dy / len);
        if (u.x * tan_dir.y - u.y * tan_dir.x).abs() <= ANGLE_SNAP_RAD.sin() {
            return Some(cue("tangent", "T", "Tangent", last, commits));
        }
    }
    // Check perpendicular / parallel to an existing non-axis straight segment.
    let u_close = Point2::new(dx / len, dy / len);
    for seg_idx in (0..=(points.len() - 2)).rev() {
        if arcs.iter().any(|(after, _)| *after == seg_idx) {
            continue;
        }
        let a = points[seg_idx];
        let b = points[seg_idx + 1];
        let slen = a.distance(b);
        if slen <= 1e-6 {
            continue;
        }
        let u = Point2::new((b.x - a.x) / slen, (b.y - a.y) / slen);
        if u.x.abs() < 1e-4 || u.y.abs() < 1e-4 {
            continue;
        }
        if (u_close.x * u.x + u_close.y * u.y).abs() <= ANGLE_SNAP_RAD.sin() {
            return Some(cue("perpendicular", "⊥", "Perpendicular", mid, commits));
        }
        if (u_close.x * u.y - u_close.y * u.x).abs() <= ANGLE_SNAP_RAD.sin() {
            return Some(cue("parallel", "∥", "Parallel", mid, commits));
        }
    }
    None
}

fn append_rect_preview_cues(ctx: &SnapContext<'_>, corner: Point2, out: &mut SnapOutcome) {
    if ctx.construction || !matches!(ctx.tool, "rect" | "center_rect") {
        return;
    }
    let Some(anchor) = ctx.anchor else {
        return;
    };
    let (a, b) = if ctx.tool == "center_rect" {
        (
            Point2::new(2.0 * anchor.x - corner.x, 2.0 * anchor.y - corner.y),
            corner,
        )
    } else {
        (anchor, corner)
    };
    if (a.x - b.x).abs() < 0.05 || (a.y - b.y).abs() < 0.05 {
        return;
    }
    let min_x = a.x.min(b.x);
    let max_x = a.x.max(b.x);
    let min_y = a.y.min(b.y);
    let max_y = a.y.max(b.y);
    let commits = ctx.auto_constrain;
    out.cues.push(cue(
        "horizontal",
        "H",
        "Horizontal",
        Point2::new((min_x + max_x) * 0.5, min_y),
        commits,
    ));
    out.cues.push(cue(
        "vertical",
        "V",
        "Vertical",
        Point2::new(max_x, (min_y + max_y) * 0.5),
        commits,
    ));
}

/// Try snapping a 3-point arc endpoint onto an exact tangent circle leaving `prev_seg`,
/// or concentric with an existing projected circle / sketch arc center.
fn resolve_arc_endpoint_inference(ctx: &SnapContext<'_>) -> Option<SnapOutcome> {
    if !ctx.arc_armed || ctx.construction {
        return None;
    }
    let from = ctx.points.last().copied()?;
    let through = ctx.arc_through?;
    let commits = ctx.auto_constrain;
    let pt_tol = ctx
        .px_per_unit
        .filter(|p| *p > 1e-4)
        .map_or(ctx.plane_snap_tol * 2.0, |ppu| {
            (f64::from(TARGET_SNAP_PX) / ppu).max(ctx.plane_snap_tol)
        });

    // 1. Concentric arc: resulting circle center matches a projected circle or existing sketch arc.
    if let Ok(cadio_model::Segment::Arc { centre, radius, .. }) =
        cadio_model::Segment::arc_through(from, through, ctx.raw)
    {
        let mut best: Option<(f64, CircleCenterRef, Point2)> = None;
        for &c_ref in ctx.circle_centers {
            let center_dist = centre.distance(c_ref.center);
            let r_from = from.distance(c_ref.center);
            let r_through = through.distance(c_ref.center);
            if center_dist > pt_tol || r_from < 0.05 || (r_from - r_through).abs() > pt_tol {
                continue;
            }
            let dir_x = ctx.raw.x - c_ref.center.x;
            let dir_y = ctx.raw.y - c_ref.center.y;
            let dlen = dir_x.hypot(dir_y);
            if dlen <= 1e-9 {
                continue;
            }
            let snapped = clean_point(Point2::new(
                c_ref.center.x + dir_x / dlen * r_from,
                c_ref.center.y + dir_y / dlen * r_from,
            ));
            if snapped.distance(ctx.raw) <= pt_tol
                && cadio_model::Segment::arc_through(from, through, snapped).is_ok()
                && best.is_none_or(|(bd, _, _)| center_dist < bd)
            {
                best = Some((center_dist, c_ref, snapped));
            }
        }
        if let Some((_, c_ref, snapped)) = best {
            let target = match c_ref.source {
                CircleCenterSource::ProjectedCircle(index) => {
                    InferredSnapTarget::ConcentricProjected {
                        index,
                        center: c_ref.center,
                    }
                }
                CircleCenterSource::SketchArc(arc_segment) => InferredSnapTarget::ConcentricArc {
                    arc_segment,
                    center: c_ref.center,
                },
            };
            return Some(SnapOutcome {
                point: snapped,
                kind: Some(SketchSnapKind::Concentric),
                target: Some(target),
                suppressed: false,
                cues: vec![cue("concentric", "◎", "Concentric", c_ref.center, commits)],
                guides: vec![SnapGuide::ConcentricMarker {
                    center: c_ref.center,
                    radius: c_ref.radius.or(Some(radius)),
                }],
            });
        }
    }

    // 2. Tangent arc leaving an immediately preceding straight segment.
    if ctx.points.len() >= 2 {
        let prev_seg = ctx.points.len() - 2;
        if !ctx.arcs.iter().any(|(after, _)| *after == prev_seg) {
            let p_prev = ctx.points[prev_seg];
            let sdx = from.x - p_prev.x;
            let sdy = from.y - p_prev.y;
            let slen = sdx.hypot(sdy);
            if slen > 1e-6 {
                let u = Point2::new(sdx / slen, sdy / slen);
                let n = Point2::new(-u.y, u.x);
                let dx = through.x - from.x;
                let dy = through.y - from.y;
                let denom = 2.0 * (dx * n.x + dy * n.y);
                if denom.abs() > 1e-6 {
                    let k = (dx * dx + dy * dy) / denom;
                    let radius = k.abs();
                    if radius.is_finite() && (0.05..=1e5).contains(&radius) {
                        let centre = Point2::new(from.x + k * n.x, from.y + k * n.y);
                        let rx = ctx.raw.x - centre.x;
                        let ry = ctx.raw.y - centre.y;
                        let r_cur = rx.hypot(ry);
                        if r_cur > 1e-6 {
                            let snapped = clean_point(Point2::new(
                                centre.x + rx / r_cur * radius,
                                centre.y + ry / r_cur * radius,
                            ));
                            let radial_err = (r_cur - radius).abs();
                            let start_tangent_ok = arc_tangent_at_start(from, through, ctx.raw)
                                .is_some_and(|t0| {
                                    (t0.x * u.y - t0.y * u.x).abs() <= ARC_TANGENT_SNAP_RAD.sin()
                                });
                            if (start_tangent_ok || radial_err <= pt_tol)
                                && snapped.distance(ctx.raw) <= pt_tol * 1.5
                                && snapped.distance(from) >= 0.05
                                && snapped.distance(through) >= 0.05
                                && cadio_model::Segment::arc_through(from, through, snapped).is_ok()
                            {
                                let guide_end = Point2::new(
                                    from.x + u.x * (radius * 0.6).clamp(2.0, 12.0),
                                    from.y + u.y * (radius * 0.6).clamp(2.0, 12.0),
                                );
                                return Some(SnapOutcome {
                                    point: snapped,
                                    kind: Some(SketchSnapKind::Tangent),
                                    target: Some(InferredSnapTarget::TangentLine {
                                        line_segment: prev_seg,
                                    }),
                                    suppressed: false,
                                    cues: vec![cue("tangent", "T", "Tangent", from, commits)],
                                    guides: vec![
                                        SnapGuide::ReferenceSegment {
                                            from: p_prev,
                                            to: from,
                                        },
                                        SnapGuide::Line {
                                            from,
                                            to: guide_end,
                                            secondary: false,
                                        },
                                    ],
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    None
}

/// Resolve full sketch snap, inferred constraint target, live canvas cues, and alignment guides.
pub(crate) fn resolve_sketch_snap(ctx: &SnapContext<'_>) -> SnapOutcome {
    if ctx.alt {
        let free = clean_point(Point2::new(
            (ctx.raw.x * 10.0).round() / 10.0,
            (ctx.raw.y * 10.0).round() / 10.0,
        ));
        return SnapOutcome {
            point: free,
            kind: None,
            target: None,
            suppressed: true,
            cues: Vec::new(),
            guides: Vec::new(),
        };
    }

    let commits = ctx.auto_constrain && !ctx.construction;
    let suppress_segment_snap =
        ctx.arc_armed || ctx.tool != "line" || (ctx.contour_closed && !ctx.construction);

    // 1. Close-loop snap (highest priority on open polyline >= 3 vertices).
    if !suppress_segment_snap
        && !ctx.arc_armed
        && ctx.points.len() >= 3
        && screen_within(ctx.screen, ctx.first_screen, TARGET_SNAP_PX).is_some()
    {
        let first = clean_point(ctx.points[0]);
        let mut cues = vec![cue("coincident", "●", "Close loop", first, commits)];
        if let Some(closing) = closing_edge_cue(ctx.points, ctx.arcs, commits) {
            cues.push(closing);
        }
        let mut guides = vec![SnapGuide::CoincidentMarker { pos: first }];
        if let Some(&last) = ctx.points.last() {
            guides.push(SnapGuide::Line {
                from: last,
                to: first,
                secondary: false,
            });
        }
        return SnapOutcome {
            point: first,
            kind: Some(SketchSnapKind::CloseLoop),
            target: Some(InferredSnapTarget::Coincident(first)),
            suppressed: false,
            cues,
            guides,
        };
    }

    // 2. Concentric center snap for Circle tool (center pick).
    if ctx.tool == "circle" && ctx.anchor.is_none() && !ctx.circle_centers.is_empty() {
        let mut best: Option<(f64, CircleCenterRef)> = None;
        for &c_ref in ctx.circle_centers {
            let screen_hit = screen_within(ctx.screen, c_ref.screen, TARGET_SNAP_PX);
            let plane_dist = c_ref.center.distance(ctx.raw);
            if screen_hit.is_some() || plane_dist <= ctx.plane_snap_tol {
                let score = screen_hit.unwrap_or(plane_dist * 50.0);
                if best.is_none_or(|(best_score, _)| score < best_score) {
                    best = Some((score, c_ref));
                }
            }
        }
        if let Some((_, c_ref)) = best {
            let pt = clean_point(c_ref.center);
            let target = match c_ref.source {
                CircleCenterSource::ProjectedCircle(index) => {
                    InferredSnapTarget::ConcentricProjected { index, center: pt }
                }
                CircleCenterSource::SketchArc(arc_segment) => InferredSnapTarget::ConcentricArc {
                    arc_segment,
                    center: pt,
                },
            };
            return SnapOutcome {
                point: pt,
                kind: Some(SketchSnapKind::Concentric),
                target: Some(target),
                suppressed: false,
                cues: vec![cue("concentric", "◎", "Concentric", pt, commits)],
                guides: vec![SnapGuide::ConcentricMarker {
                    center: pt,
                    radius: c_ref.radius,
                }],
            };
        }
    }

    // 2b. Arc endpoint inference (Concentric or Tangent leaving straight line).
    if let Some(arc_outcome) = resolve_arc_endpoint_inference(ctx) {
        return arc_outcome;
    }

    // 3. Existing reference endpoint snap (coincident).
    let mut best_end: Option<(f64, Point2)> = None;
    for &(pt, pt_screen) in ctx.ref_endpoints {
        let screen_hit = screen_within(ctx.screen, pt_screen, POINT_SNAP_PX);
        let plane_dist = pt.distance(ctx.raw);
        if screen_hit.is_some() || plane_dist <= ctx.plane_snap_tol {
            let score = screen_hit.unwrap_or(plane_dist * 50.0);
            if best_end.is_none_or(|(best_score, _)| score < best_score) {
                best_end = Some((score, pt));
            }
        }
    }
    if let Some((_, pt)) = best_end {
        let snapped = clean_point(pt);
        let mut out = SnapOutcome {
            point: snapped,
            kind: Some(SketchSnapKind::Endpoint),
            target: Some(InferredSnapTarget::Coincident(snapped)),
            suppressed: false,
            cues: vec![cue("coincident", "●", "Coincident", snapped, commits)],
            guides: vec![SnapGuide::CoincidentMarker { pos: snapped }],
        };
        append_rect_preview_cues(ctx, snapped, &mut out);
        return out;
    }

    // 4. Midpoint snap on existing contour, construction, or projected segments.
    let mut best_mid: Option<(f64, Point2, Point2, Point2)> = None;
    for &(mid, mid_screen, seg_a, seg_b) in ctx.ref_midpoints {
        let screen_hit = screen_within(ctx.screen, mid_screen, POINT_SNAP_PX);
        let plane_dist = mid.distance(ctx.raw);
        if screen_hit.is_some() || plane_dist <= ctx.plane_snap_tol {
            let score = screen_hit.unwrap_or(plane_dist * 50.0);
            if best_mid.is_none_or(|(best_score, _, _, _)| score < best_score) {
                best_mid = Some((score, mid, seg_a, seg_b));
            }
        }
    }
    if let Some((_, mid, seg_a, seg_b)) = best_mid {
        let snapped = clean_point(mid);
        let mut out = SnapOutcome {
            point: snapped,
            kind: Some(SketchSnapKind::Midpoint),
            target: Some(InferredSnapTarget::Midpoint(snapped)),
            suppressed: false,
            cues: vec![cue("midpoint", "△", "Midpoint", snapped, commits)],
            guides: vec![
                SnapGuide::ReferenceSegment {
                    from: seg_a,
                    to: seg_b,
                },
                SnapGuide::MidpointMarker { pos: snapped },
            ],
        };
        append_rect_preview_cues(ctx, snapped, &mut out);
        return out;
    }

    // 5. Origin `(0, 0)` coincident snap.
    let origin_hit = screen_within(ctx.screen, ctx.origin_screen, POINT_SNAP_PX).is_some()
        || ctx.raw.x.hypot(ctx.raw.y) <= 0.15;
    if origin_hit {
        let origin = Point2::new(0.0, 0.0);
        let mut out = SnapOutcome {
            point: origin,
            kind: Some(SketchSnapKind::Origin),
            target: Some(InferredSnapTarget::Origin),
            suppressed: false,
            cues: vec![cue("coincident", "●", "Origin", origin, commits)],
            guides: vec![SnapGuide::CoincidentMarker { pos: origin }],
        };
        append_rect_preview_cues(ctx, origin, &mut out);
        return out;
    }

    // 6. Directional line inference: Tangent (from arc), Horizontal, Vertical, Perpendicular, Parallel.
    if !suppress_segment_snap
        && !ctx.arc_armed
        && let Some(prev) = ctx.points.last().copied()
    {
        let dx = ctx.raw.x - prev.x;
        let dy = ctx.raw.y - prev.y;
        let seg_len = dx.hypot(dy);
        if seg_len >= 0.2 {
            let perp_tol = directional_perp_tol(seg_len, ctx.plane_snap_tol, ctx.px_per_unit);

            // 6a. Shift axis-lock (always Horizontal or Vertical).
            if ctx.shift {
                if dy.abs() <= dx.abs() {
                    let snapped = Point2::new(
                        quantize_coord(ctx.raw.x, ctx.grid_snap),
                        clean_sketch_zero(prev.y),
                    );
                    let (g0, g1) = extend_guide(prev, snapped, (seg_len * 0.18).clamp(1.0, 8.0));
                    return SnapOutcome {
                        point: snapped,
                        kind: Some(SketchSnapKind::Horizontal),
                        target: Some(InferredSnapTarget::Horizontal),
                        suppressed: false,
                        cues: vec![cue(
                            "horizontal",
                            "H",
                            "Horizontal",
                            prev.midpoint(snapped),
                            commits,
                        )],
                        guides: vec![SnapGuide::Line {
                            from: g0,
                            to: g1,
                            secondary: false,
                        }],
                    };
                }
                let snapped = Point2::new(
                    clean_sketch_zero(prev.x),
                    quantize_coord(ctx.raw.y, ctx.grid_snap),
                );
                let (g0, g1) = extend_guide(prev, snapped, (seg_len * 0.18).clamp(1.0, 8.0));
                return SnapOutcome {
                    point: snapped,
                    kind: Some(SketchSnapKind::Vertical),
                    target: Some(InferredSnapTarget::Vertical),
                    suppressed: false,
                    cues: vec![cue(
                        "vertical",
                        "V",
                        "Vertical",
                        prev.midpoint(snapped),
                        commits,
                    )],
                    guides: vec![SnapGuide::Line {
                        from: g0,
                        to: g1,
                        secondary: false,
                    }],
                };
            }

            // 6b. Tangent leaving an immediately preceding arc segment.
            if ctx.points.len() >= 2 {
                let prev_seg = ctx.points.len() - 2;
                if let Some(&(_, through)) = ctx.arcs.iter().find(|(after, _)| *after == prev_seg)
                    && let Some(tan_dir) = arc_tangent_at_end(ctx.points[prev_seg], through, prev)
                {
                    let perp_dist = (dx * tan_dir.y - dy * tan_dir.x).abs();
                    let along = dx * tan_dir.x + dy * tan_dir.y;
                    if perp_dist <= perp_tol && along.abs() >= 0.2 {
                        let snapped = snap_round_dir_point(prev, tan_dir, along);
                        let (g0, g1) =
                            extend_guide(prev, snapped, (seg_len * 0.18).clamp(1.0, 8.0));
                        return SnapOutcome {
                            point: snapped,
                            kind: Some(SketchSnapKind::Tangent),
                            target: Some(InferredSnapTarget::Tangent {
                                arc_segment: prev_seg,
                            }),
                            suppressed: false,
                            cues: vec![cue("tangent", "T", "Tangent", prev, commits)],
                            guides: vec![SnapGuide::Line {
                                from: g0,
                                to: g1,
                                secondary: false,
                            }],
                        };
                    }
                }
            }

            // 6c. Horizontal (`H`) with optional closing-corner alignment to vertex 0.
            if dy.abs() <= perp_tol && dx.abs() > perp_tol {
                let base_pt = Point2::new(
                    quantize_coord(ctx.raw.x, ctx.grid_snap),
                    clean_sketch_zero(prev.y),
                );
                let align_tol = directional_perp_tol(
                    ctx.points
                        .first()
                        .map_or(1.0, |f| (prev.y - f.y).abs().max(1.0)),
                    ctx.plane_snap_tol,
                    ctx.px_per_unit,
                );
                let mut guides = Vec::new();
                let refined = if ctx.points.len() >= 3
                    && let Some(first) = ctx.points.first().copied()
                    && (ctx.raw.x - first.x).abs() <= align_tol
                {
                    let aligned = Point2::new(clean_sketch_zero(first.x), base_pt.y);
                    guides.push(SnapGuide::Line {
                        from: first,
                        to: aligned,
                        secondary: true,
                    });
                    aligned
                } else {
                    base_pt
                };
                let (g0, g1) = extend_guide(prev, refined, (seg_len * 0.18).clamp(1.0, 8.0));
                guides.insert(
                    0,
                    SnapGuide::Line {
                        from: g0,
                        to: g1,
                        secondary: false,
                    },
                );
                return SnapOutcome {
                    point: refined,
                    kind: Some(SketchSnapKind::Horizontal),
                    target: Some(InferredSnapTarget::Horizontal),
                    suppressed: false,
                    cues: vec![cue(
                        "horizontal",
                        "H",
                        "Horizontal",
                        prev.midpoint(refined),
                        commits,
                    )],
                    guides,
                };
            }

            // 6d. Vertical (`V`) with optional closing-corner alignment to vertex 0.
            if dx.abs() <= perp_tol && dy.abs() > perp_tol {
                let base_pt = Point2::new(
                    clean_sketch_zero(prev.x),
                    quantize_coord(ctx.raw.y, ctx.grid_snap),
                );
                let align_tol = directional_perp_tol(
                    ctx.points
                        .first()
                        .map_or(1.0, |f| (prev.x - f.x).abs().max(1.0)),
                    ctx.plane_snap_tol,
                    ctx.px_per_unit,
                );
                let mut guides = Vec::new();
                let refined = if ctx.points.len() >= 3
                    && let Some(first) = ctx.points.first().copied()
                    && (ctx.raw.y - first.y).abs() <= align_tol
                {
                    let aligned = Point2::new(base_pt.x, clean_sketch_zero(first.y));
                    guides.push(SnapGuide::Line {
                        from: first,
                        to: aligned,
                        secondary: true,
                    });
                    aligned
                } else {
                    base_pt
                };
                let (g0, g1) = extend_guide(prev, refined, (seg_len * 0.18).clamp(1.0, 8.0));
                guides.insert(
                    0,
                    SnapGuide::Line {
                        from: g0,
                        to: g1,
                        secondary: false,
                    },
                );
                return SnapOutcome {
                    point: refined,
                    kind: Some(SketchSnapKind::Vertical),
                    target: Some(InferredSnapTarget::Vertical),
                    suppressed: false,
                    cues: vec![cue(
                        "vertical",
                        "V",
                        "Vertical",
                        prev.midpoint(refined),
                        commits,
                    )],
                    guides,
                };
            }

            // 6e. Perpendicular (`⊥`) and Parallel (`∥`) relative to non-axis-aligned prior straight segments.
            if ctx.points.len() >= 2 {
                for seg_idx in (0..=(ctx.points.len() - 2)).rev() {
                    if ctx.arcs.iter().any(|(after, _)| *after == seg_idx) {
                        continue;
                    }
                    let a = ctx.points[seg_idx];
                    let b = ctx.points[seg_idx + 1];
                    let sdx = b.x - a.x;
                    let sdy = b.y - a.y;
                    let slen = sdx.hypot(sdy);
                    if !slen.is_finite() || slen <= 1e-6 {
                        continue;
                    }
                    let u = Point2::new(sdx / slen, sdy / slen);
                    if u.x.abs() < 1e-4 || u.y.abs() < 1e-4 {
                        continue;
                    }
                    let n = Point2::new(-u.y, u.x);
                    let perp_err = (dx * u.x + dy * u.y).abs();
                    let along_perp = dx * n.x + dy * n.y;
                    if perp_err <= perp_tol && along_perp.abs() >= 0.2 {
                        let snapped = snap_round_dir_point(prev, n, along_perp);
                        let (g0, g1) =
                            extend_guide(prev, snapped, (seg_len * 0.18).clamp(1.0, 8.0));
                        let dir_a = Point2::new(-u.x, -u.y);
                        let sign = if along_perp >= 0.0 { 1.0 } else { -1.0 };
                        let dir_b = Point2::new(n.x * sign, n.y * sign);
                        return SnapOutcome {
                            point: snapped,
                            kind: Some(SketchSnapKind::Perpendicular),
                            target: Some(InferredSnapTarget::Perpendicular {
                                ref_segment: seg_idx,
                            }),
                            suppressed: false,
                            cues: vec![cue(
                                "perpendicular",
                                "⊥",
                                "Perpendicular",
                                prev.midpoint(snapped),
                                commits,
                            )],
                            guides: vec![
                                SnapGuide::ReferenceSegment { from: a, to: b },
                                SnapGuide::Line {
                                    from: g0,
                                    to: g1,
                                    secondary: false,
                                },
                                SnapGuide::PerpendicularCorner {
                                    corner: prev,
                                    dir_a,
                                    dir_b,
                                },
                            ],
                        };
                    }
                    let par_err = (dx * u.y - dy * u.x).abs();
                    let along_par = dx * u.x + dy * u.y;
                    if par_err <= perp_tol && along_par.abs() >= 0.2 {
                        let snapped = snap_round_dir_point(prev, u, along_par);
                        let (g0, g1) =
                            extend_guide(prev, snapped, (seg_len * 0.18).clamp(1.0, 8.0));
                        return SnapOutcome {
                            point: snapped,
                            kind: Some(SketchSnapKind::Parallel),
                            target: Some(InferredSnapTarget::Parallel {
                                ref_segment: seg_idx,
                            }),
                            suppressed: false,
                            cues: vec![cue(
                                "parallel",
                                "∥",
                                "Parallel",
                                prev.midpoint(snapped),
                                commits,
                            )],
                            guides: vec![
                                SnapGuide::ReferenceSegment { from: a, to: b },
                                SnapGuide::Line {
                                    from: g0,
                                    to: g1,
                                    secondary: false,
                                },
                            ],
                        };
                    }
                }
            }
        }
    }

    // 7. Coincident point-on-segment snap against projected or construction reference lines.
    let dir_tol = 0.08_f64.min(ctx.plane_snap_tol);
    let mut best_coinc: Option<(f64, Point2, Point2, Point2)> = None;
    for &(a, b) in ctx.ref_segments {
        if let Some((dist, proj)) = project_point_onto_segment_interior(ctx.raw, a, b)
            && dist <= dir_tol
            && best_coinc.is_none_or(|(best_d, _, _, _)| dist < best_d)
        {
            best_coinc = Some((dist, proj, a, b));
        }
    }
    if let Some((_, proj, seg_a, seg_b)) = best_coinc {
        let mut out = SnapOutcome {
            point: proj,
            kind: Some(SketchSnapKind::Coincident),
            target: Some(InferredSnapTarget::Coincident(proj)),
            suppressed: false,
            cues: vec![cue("coincident", "●", "Coincident", proj, commits)],
            guides: vec![
                SnapGuide::ReferenceSegment {
                    from: seg_a,
                    to: seg_b,
                },
                SnapGuide::CoincidentMarker { pos: proj },
            ],
        };
        append_rect_preview_cues(ctx, proj, &mut out);
        return out;
    }

    // 8. Grid snap or clean 0.1 mm quantization.
    let (pt, kind) = if ctx.grid_snap {
        (
            clean_point(Point2::new(ctx.raw.x.round(), ctx.raw.y.round())),
            Some(SketchSnapKind::Grid),
        )
    } else {
        (
            clean_point(Point2::new(
                (ctx.raw.x * 10.0).round() / 10.0,
                (ctx.raw.y * 10.0).round() / 10.0,
            )),
            None,
        )
    };
    let mut out = SnapOutcome {
        point: pt,
        kind,
        target: None,
        suppressed: false,
        cues: Vec::new(),
        guides: Vec::new(),
    };
    append_rect_preview_cues(ctx, pt, &mut out);
    out
}
