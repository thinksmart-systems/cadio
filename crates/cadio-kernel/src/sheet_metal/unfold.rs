//! Exact 2D sheet metal flat-pattern unfolding and 2D self-intersection detection.
//!
//! Unfolds the resolved flange tree into the base flange plane in deterministic `BTreeMap` order,
//! assembling a closed CCW outer contour (`OUTER_CUT`), interior hole loops, explicit corner
//! relief cutout contours (`RELIEF_CUT`), bend centerlines (`BEND_UP` / `BEND_DOWN`), and the
//! ordered bend table, while refusing any overlapping flanges or self-intersecting flat contours
//! by naming the colliding flange IDs.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::Turn;
use cadio_model::sheet_metal::{BendDirection, BendTableRow, CornerReliefKind, SheetMetalModel};

use crate::capability::Capability;
use crate::error::KernelError;

use super::relief::{
    BoundaryEdge, LocalReliefSegment, ResolvedFlange, ResolvedSheetMetal, resolve_sheet_metal,
};

/// One 2D segment in an unfolded flat-pattern contour (`LINE` or circular `ARC`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlatSegment {
    Line {
        from: [f64; 2],
        to: [f64; 2],
    },
    Arc {
        centre: [f64; 2],
        radius: f64,
        from: [f64; 2],
        to: [f64; 2],
        turn: Turn,
    },
}

impl FlatSegment {
    pub fn start(self) -> [f64; 2] {
        match self {
            Self::Line { from, .. } | Self::Arc { from, .. } => from,
        }
    }

    pub fn end(self) -> [f64; 2] {
        match self {
            Self::Line { to, .. } | Self::Arc { to, .. } => to,
        }
    }

    /// Sample this segment into a polyline of chords for bounding-box and intersection checks.
    pub fn sample_points(self, arc_steps: usize) -> Vec<[f64; 2]> {
        match self {
            Self::Line { from, to } => vec![from, to],
            Self::Arc {
                centre,
                radius,
                from,
                to,
                turn,
            } => {
                let steps = arc_steps.max(8);
                let a0 = (from[1] - centre[1]).atan2(from[0] - centre[0]);
                let a1 = (to[1] - centre[1]).atan2(to[0] - centre[0]);
                let mut span = a1 - a0;
                match turn {
                    Turn::Ccw => {
                        while span <= 0.0 {
                            span += std::f64::consts::TAU;
                        }
                    }
                    Turn::Cw => {
                        while span >= 0.0 {
                            span -= std::f64::consts::TAU;
                        }
                    }
                }
                let mut pts = Vec::with_capacity(steps + 1);
                pts.push(from);
                for k in 1..steps {
                    let ang = a0 + span * (k as f64 / steps as f64);
                    pts.push([
                        centre[0] + radius * ang.cos(),
                        centre[1] + radius * ang.sin(),
                    ]);
                }
                pts.push(to);
                pts
            }
        }
    }
}

/// One unfolded bend centerline positioned at the exact midpoint of its bend allowance zone.
#[derive(Clone, Debug, PartialEq)]
pub struct BendLine {
    pub bend_id: String,
    pub direction: BendDirection,
    pub angle_deg: f64,
    pub inside_radius_mm: f64,
    pub bend_allowance_mm: f64,
    pub bend_deduction_mm: f64,
    pub start: [f64; 2],
    pub end: [f64; 2],
}

/// One explicit corner relief cutout contour emitted to DXF layer `RELIEF_CUT`.
#[derive(Clone, Debug, PartialEq)]
pub struct ReliefContour {
    pub flange_id: String,
    pub bend_id: String,
    pub kind: CornerReliefKind,
    pub segments: Vec<FlatSegment>,
}

/// Complete exact 2D unfolded flat pattern of a sheet metal part.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatPattern {
    pub thickness_mm: f64,
    pub default_k_factor: f64,
    pub default_inside_radius_mm: f64,
    /// Strictly closed CCW outer cut boundary (`OUTER_CUT`).
    pub outer_contour: Vec<FlatSegment>,
    /// Strictly closed CW interior hole loops (`OUTER_CUT`).
    pub holes: Vec<Vec<FlatSegment>>,
    /// Explicit corner relief cutout contours (`RELIEF_CUT`).
    pub relief_contours: Vec<ReliefContour>,
    /// Unfolded bend centerlines sorted deterministically by `bend_id` (`BEND_UP` / `BEND_DOWN`).
    pub bend_lines: Vec<BendLine>,
    /// Deterministic bend table rows sorted by `bend_id`.
    pub bend_table: Vec<BendTableRow>,
    /// Flat-pattern axis-aligned bounding box minimum `[x_min, y_min]` in millimetres.
    pub bounds_min: [f64; 2],
    /// Flat-pattern axis-aligned bounding box maximum `[x_max, y_max]` in millimetres.
    pub bounds_max: [f64; 2],
    /// Exact unfolded sheet area in `mm^2` (outer area minus interior holes).
    pub unfolded_area_mm2: f64,
}

impl FlatPattern {
    /// Total unfolded width along global flat `+X` in millimetres.
    pub fn width_mm(&self) -> f64 {
        (self.bounds_max[0] - self.bounds_min[0]).max(0.0)
    }

    /// Total unfolded height along global flat `+Y` in millimetres.
    pub fn height_mm(&self) -> f64 {
        (self.bounds_max[1] - self.bounds_min[1]).max(0.0)
    }
}

/// Unfold `model` into an exact 2D [`FlatPattern`], refusing invalid inputs or colliding flanges.
pub fn unfold_flat_pattern(model: &SheetMetalModel) -> Result<FlatPattern, KernelError> {
    let resolved = resolve_sheet_metal(model)?;
    unfold_resolved(&resolved, model)
}

pub(crate) fn unfold_resolved(
    resolved: &ResolvedSheetMetal,
    model: &SheetMetalModel,
) -> Result<FlatPattern, KernelError> {
    // 1. Check pairwise 2D overlap between all non-adjacent unfolded flanges (naming colliding IDs!).
    check_2d_flange_overlaps(resolved)?;

    // 2. Walk the flange tree starting from "base" to assemble one strictly closed CCW outer loop.
    let mut outer_contour: Vec<FlatSegment> = Vec::new();
    let base = &resolved.flanges["base"];
    walk_flange_outer(base, None, resolved, &mut outer_contour)?;

    // Verify outer loop closure and non-self-intersection.
    verify_closed_non_self_intersecting(&outer_contour)?;

    // 3. Collect interior holes from every flange in deterministic `BTreeMap` order.
    let mut holes: Vec<Vec<FlatSegment>> = Vec::new();
    for flange in resolved.flanges.values() {
        for hole in &flange.holes {
            let mut segs = Vec::with_capacity(hole.len());
            for i in 0..hole.len() {
                let a = flange.frame_2d.point_at(hole[i]);
                let b = flange.frame_2d.point_at(hole[(i + 1) % hole.len()]);
                segs.push(FlatSegment::Line {
                    from: [a.x, a.y],
                    to: [b.x, b.y],
                });
            }
            if !segs.is_empty() {
                holes.push(segs);
            }
        }
    }

    // 4. Collect relief cutout contours in deterministic `(flange_id, bend_id)` order.
    let mut relief_contours: Vec<ReliefContour> = Vec::new();
    for flange in resolved.flanges.values() {
        for relief in &flange.reliefs {
            let segments = relief
                .contour
                .iter()
                .map(|seg| match *seg {
                    LocalReliefSegment::Line { from, to } => {
                        let a = flange.frame_2d.point_at(from);
                        let b = flange.frame_2d.point_at(to);
                        FlatSegment::Line {
                            from: [a.x, a.y],
                            to: [b.x, b.y],
                        }
                    }
                    LocalReliefSegment::Arc {
                        centre,
                        radius,
                        from,
                        to,
                        turn,
                    } => {
                        let c = flange.frame_2d.point_at(centre);
                        let a = flange.frame_2d.point_at(from);
                        let b = flange.frame_2d.point_at(to);
                        FlatSegment::Arc {
                            centre: [c.x, c.y],
                            radius,
                            from: [a.x, a.y],
                            to: [b.x, b.y],
                            turn,
                        }
                    }
                })
                .collect();
            relief_contours.push(ReliefContour {
                flange_id: relief.flange_id.clone(),
                bend_id: relief.bend_id.clone(),
                kind: relief.kind,
                segments,
            });
        }
    }

    // 5. Collect bend lines and bend table rows in deterministic `BTreeMap` `bend_id` order.
    let mut bend_lines: Vec<BendLine> = Vec::with_capacity(resolved.bends.len());
    let mut bend_table: Vec<BendTableRow> = Vec::with_capacity(resolved.bends.len());
    for bend in resolved.bends.values() {
        let start = [bend.flat_centerline_start.x, bend.flat_centerline_start.y];
        let end = [bend.flat_centerline_end.x, bend.flat_centerline_end.y];
        bend_lines.push(BendLine {
            bend_id: bend.id.clone(),
            direction: bend.direction,
            angle_deg: bend.metrics.angle_deg,
            inside_radius_mm: bend.metrics.inside_radius_mm,
            bend_allowance_mm: bend.metrics.bend_allowance_mm,
            bend_deduction_mm: bend.metrics.bend_deduction_mm,
            start,
            end,
        });
        bend_table.push(BendTableRow {
            bend_id: bend.id.clone(),
            parent_flange: bend.parent_flange.clone(),
            child_flange: bend.child_flange.clone(),
            angle_deg: bend.metrics.angle_deg,
            inside_radius_mm: bend.metrics.inside_radius_mm,
            k_factor: bend.metrics.k_factor,
            outside_setback_mm: bend.metrics.outside_setback_mm,
            bend_allowance_mm: bend.metrics.bend_allowance_mm,
            bend_deduction_mm: bend.metrics.bend_deduction_mm,
            direction: bend.direction,
            centerline_start: start,
            centerline_end: end,
            layer: bend.direction.dxf_layer().to_owned(),
        });
    }

    // 6. Compute exact bounds and unfolded area.
    let (bounds_min, bounds_max) = contour_bounds(&outer_contour);
    let mut area = contour_signed_area(&outer_contour);
    for hole in &holes {
        area += contour_signed_area(hole); // CW holes have negative area
    }

    Ok(FlatPattern {
        thickness_mm: model.thickness_mm,
        default_k_factor: model.default_k_factor,
        default_inside_radius_mm: model.default_inside_radius_mm,
        outer_contour,
        holes,
        relief_contours,
        bend_lines,
        bend_table,
        bounds_min,
        bounds_max,
        unfolded_area_mm2: area.max(0.0),
    })
}

fn walk_flange_outer(
    flange: &ResolvedFlange,
    entry_bend_id: Option<&str>,
    resolved: &ResolvedSheetMetal,
    out: &mut Vec<FlatSegment>,
) -> Result<(), KernelError> {
    let n = flange.boundary.len();
    let start_idx = match entry_bend_id {
        Some(bid) => {
            let entry_pos = flange
                .boundary
                .iter()
                .position(
                    |e| matches!(e, BoundaryEdge::BendEntry { bend_id, .. } if bend_id == bid),
                )
                .ok_or(KernelError::InvalidTopology {
                    check: "missing child bend entry during flat-pattern walk",
                })?;
            (entry_pos + 1) % n
        }
        None => 0,
    };

    let count = if entry_bend_id.is_some() { n - 1 } else { n };
    for step in 0..count {
        let seg = &flange.boundary[(start_idx + step) % n];
        match seg {
            BoundaryEdge::FreeLine { from, to } => {
                let a = flange.frame_2d.point_at(*from);
                let b = flange.frame_2d.point_at(*to);
                push_segment_merging_collinear(
                    out,
                    FlatSegment::Line {
                        from: [a.x, a.y],
                        to: [b.x, b.y],
                    },
                );
            }
            BoundaryEdge::FreeArc {
                centre,
                radius,
                from,
                to,
                turn,
            } => {
                let c = flange.frame_2d.point_at(*centre);
                let a = flange.frame_2d.point_at(*from);
                let b = flange.frame_2d.point_at(*to);
                out.push(FlatSegment::Arc {
                    centre: [c.x, c.y],
                    radius: *radius,
                    from: [a.x, a.y],
                    to: [b.x, b.y],
                    turn: *turn,
                });
            }
            BoundaryEdge::BendExit { bend_id, .. } => {
                let bend = &resolved.bends[bend_id];
                let [g0, c0, c1, g1] = bend.flat_strip_quad;
                // Bridge parent boundary across bend allowance zone to child entry corner c0.
                push_segment_merging_collinear(
                    out,
                    FlatSegment::Line {
                        from: [g0.x, g0.y],
                        to: [c0.x, c0.y],
                    },
                );
                // Recursively walk the child flange outer boundary (c0 -> ... -> c1).
                let child = &resolved.flanges[&bend.child_flange];
                walk_flange_outer(child, Some(bend_id), resolved, out)?;
                // Bridge child exit corner c1 back across bend allowance zone to parent g1.
                push_segment_merging_collinear(
                    out,
                    FlatSegment::Line {
                        from: [c1.x, c1.y],
                        to: [g1.x, g1.y],
                    },
                );
            }
            BoundaryEdge::BendEntry { .. } => {}
        }
    }

    Ok(())
}

fn push_segment_merging_collinear(out: &mut Vec<FlatSegment>, seg: FlatSegment) {
    if let FlatSegment::Line { from, to } = seg {
        let len = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        if len <= 1e-9 {
            return;
        }
        if let Some(FlatSegment::Line {
            from: p_from,
            to: p_to,
        }) = out.last_mut()
        {
            let d1x = p_to[0] - p_from[0];
            let d1y = p_to[1] - p_from[1];
            let l1 = (d1x * d1x + d1y * d1y).sqrt();
            let d2x = to[0] - from[0];
            let d2y = to[1] - from[1];
            if l1 > 1e-9 {
                let cross = (d1x * d2y - d1y * d2x) / (l1 * len);
                let dot = (d1x * d2x + d1y * d2y) / (l1 * len);
                let gap = ((from[0] - p_to[0]).powi(2) + (from[1] - p_to[1]).powi(2)).sqrt();
                if gap <= 1e-7 && cross.abs() <= 1e-8 && dot > 0.999999 {
                    *p_to = to;
                    return;
                }
            }
        }
    }
    out.push(seg);
}

/// Detect 2D polygon overlaps between any two non-adjacent unfolded flanges or bend strips,
/// returning `KernelError::Unsupported` naming both colliding flange IDs.
fn check_2d_flange_overlaps(resolved: &ResolvedSheetMetal) -> Result<(), KernelError> {
    let mut adj: BTreeSet<(String, String)> = BTreeSet::new();
    for bend in resolved.bends.values() {
        adj.insert((bend.parent_flange.clone(), bend.child_flange.clone()));
        adj.insert((bend.child_flange.clone(), bend.parent_flange.clone()));
    }

    // Build sampled 2D polygons in global flat coordinates keyed deterministically by flange ID.
    let mut flange_polys: BTreeMap<String, Vec<[f64; 2]>> = BTreeMap::new();
    for (id, flange) in &resolved.flanges {
        let mut poly = Vec::new();
        for seg in &flange.boundary {
            match *seg {
                BoundaryEdge::FreeArc {
                    centre,
                    radius,
                    from,
                    to,
                    turn,
                } => {
                    let c = flange.frame_2d.point_at(centre);
                    let a = flange.frame_2d.point_at(from);
                    let b = flange.frame_2d.point_at(to);
                    let flat_arc = FlatSegment::Arc {
                        centre: [c.x, c.y],
                        radius,
                        from: [a.x, a.y],
                        to: [b.x, b.y],
                        turn,
                    };
                    let pts = flat_arc.sample_points(8);
                    poly.extend_from_slice(&pts[..pts.len() - 1]);
                }
                _ => {
                    let p = flange.frame_2d.point_at(seg.start());
                    poly.push([p.x, p.y]);
                }
            }
        }
        flange_polys.insert(id.clone(), poly);
    }

    let ids: Vec<String> = flange_polys.keys().cloned().collect();
    for i in 0..ids.len() {
        for j in (i + 1)..ids.len() {
            let id_a = &ids[i];
            let id_b = &ids[j];
            if polygons_overlap_interior(&flange_polys[id_a], &flange_polys[id_b]) {
                return Err(KernelError::unsupported(
                    Capability::Thickness,
                    format!(
                        "2D flat-pattern self-intersection: flange `{id_a}` overlaps flange `{id_b}`"
                    ),
                ));
            }
        }
    }

    // Also check each bend strip against every non-incident flange.
    for bend in resolved.bends.values() {
        let strip: Vec<[f64; 2]> = bend.flat_strip_quad.iter().map(|p| [p.x, p.y]).collect();
        for (fid, poly) in &flange_polys {
            if fid == &bend.parent_flange || fid == &bend.child_flange {
                continue;
            }
            if polygons_overlap_interior(&strip, poly) {
                return Err(KernelError::unsupported(
                    Capability::Thickness,
                    format!(
                        "2D flat-pattern self-intersection: bend `{}` overlaps flange `{fid}`",
                        bend.id
                    ),
                ));
            }
        }
    }

    let _ = adj;
    Ok(())
}

/// Verify that `outer_contour` is strictly closed and has zero non-adjacent segment crossings.
fn verify_closed_non_self_intersecting(contour: &[FlatSegment]) -> Result<(), KernelError> {
    if contour.len() < 3 {
        return Err(KernelError::Degenerate {
            what: "flat-pattern outer contour must have at least 3 segments",
        });
    }
    for i in 0..contour.len() {
        let end = contour[i].end();
        let next_start = contour[(i + 1) % contour.len()].start();
        let gap = ((end[0] - next_start[0]).powi(2) + (end[1] - next_start[1]).powi(2)).sqrt();
        if !gap.is_finite() || gap > 1e-4 {
            return Err(KernelError::InvalidTopology {
                check: "flat-pattern outer contour is not closed",
            });
        }
    }

    // Flatten into dense polyline chords and verify no non-adjacent segments strictly cross.
    let mut chords: Vec<([f64; 2], [f64; 2])> = Vec::new();
    for &seg in contour {
        let pts = seg.sample_points(12);
        for w in pts.windows(2) {
            let len = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
            if len > 1e-9 {
                chords.push((w[0], w[1]));
            }
        }
    }
    let m = chords.len();
    for i in 0..m {
        for j in (i + 2)..m {
            if i == 0 && j + 1 == m {
                continue;
            }
            if segments_strictly_intersect(chords[i].0, chords[i].1, chords[j].0, chords[j].1) {
                return Err(KernelError::unsupported(
                    Capability::Thickness,
                    "2D flat-pattern outer contour self-intersects",
                ));
            }
        }
    }
    Ok(())
}

fn polygons_overlap_interior(a: &[[f64; 2]], b: &[[f64; 2]]) -> bool {
    if a.len() < 3 || b.len() < 3 {
        return false;
    }
    let (amin, amax) = poly_bbox(a);
    let (bmin, bmax) = poly_bbox(b);
    let eps = 1e-5;
    if amax[0] <= bmin[0] + eps
        || bmax[0] <= amin[0] + eps
        || amax[1] <= bmin[1] + eps
        || bmax[1] <= amin[1] + eps
    {
        return false;
    }
    // Check strict edge crossings.
    for i in 0..a.len() {
        let a0 = a[i];
        let a1 = a[(i + 1) % a.len()];
        for j in 0..b.len() {
            let b0 = b[j];
            let b1 = b[(j + 1) % b.len()];
            if segments_strictly_intersect(a0, a1, b0, b1) {
                return true;
            }
        }
    }
    // Check interior containment (centroid and edge-offset interior points).
    let test_points = |poly: &[[f64; 2]]| -> Vec<[f64; 2]> {
        let mut pts = Vec::with_capacity(poly.len() + 1);
        let cx = poly.iter().map(|p| p[0]).sum::<f64>() / poly.len() as f64;
        let cy = poly.iter().map(|p| p[1]).sum::<f64>() / poly.len() as f64;
        pts.push([cx, cy]);
        for i in 0..poly.len() {
            let p0 = poly[i];
            let p1 = poly[(i + 1) % poly.len()];
            let mx = 0.5 * (p0[0] + p1[0]);
            let my = 0.5 * (p0[1] + p1[1]);
            // Pull slightly toward centroid to stay strictly inside the polygon.
            pts.push([mx + 0.05 * (cx - mx), my + 0.05 * (cy - my)]);
        }
        pts
    };
    for pt in test_points(a) {
        if point_strictly_in_polygon(pt, b, 1e-4) {
            return true;
        }
    }
    for pt in test_points(b) {
        if point_strictly_in_polygon(pt, a, 1e-4) {
            return true;
        }
    }
    false
}

fn poly_bbox(poly: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for p in poly {
        min[0] = min[0].min(p[0]);
        min[1] = min[1].min(p[1]);
        max[0] = max[0].max(p[0]);
        max[1] = max[1].max(p[1]);
    }
    (min, max)
}

fn segments_strictly_intersect(a0: [f64; 2], a1: [f64; 2], b0: [f64; 2], b1: [f64; 2]) -> bool {
    let eps = 1e-6;
    let d1 = orient2d(a0, a1, b0);
    let d2 = orient2d(a0, a1, b1);
    let d3 = orient2d(b0, b1, a0);
    let d4 = orient2d(b0, b1, a1);
    let proper = ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps))
        && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps));
    if proper {
        return true;
    }
    // Check collinear overlapping interior segments.
    let scale_a = ((a1[0] - a0[0]).powi(2) + (a1[1] - a0[1]).powi(2)).sqrt();
    let scale_b = ((b1[0] - b0[0]).powi(2) + (b1[1] - b0[1]).powi(2)).sqrt();
    let col_tol = eps * (scale_a + scale_b).max(1.0);
    if d1.abs() <= col_tol && d2.abs() <= col_tol && scale_a > eps && scale_b > eps {
        let ux = (a1[0] - a0[0]) / scale_a;
        let uy = (a1[1] - a0[1]) / scale_a;
        let tb0 = (b0[0] - a0[0]) * ux + (b0[1] - a0[1]) * uy;
        let tb1 = (b1[0] - a0[0]) * ux + (b1[1] - a0[1]) * uy;
        let lo = tb0.min(tb1).max(0.0);
        let hi = tb0.max(tb1).min(scale_a);
        if hi - lo > 1e-4 {
            return true;
        }
    }
    false
}

fn orient2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn point_strictly_in_polygon(pt: [f64; 2], poly: &[[f64; 2]], margin: f64) -> bool {
    let n = poly.len();
    for i in 0..n {
        if dist_point_to_segment(pt, poly[i], poly[(i + 1) % n]) <= margin {
            return false;
        }
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        if ((pi[1] > pt[1]) != (pj[1] > pt[1]))
            && (pt[0] < (pj[0] - pi[0]) * (pt[1] - pi[1]) / (pj[1] - pi[1]) + pi[0])
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dist_point_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-18 {
        return ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt();
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0);
    let qx = a[0] + t * dx;
    let qy = a[1] + t * dy;
    ((p[0] - qx).powi(2) + (p[1] - qy).powi(2)).sqrt()
}

fn contour_bounds(contour: &[FlatSegment]) -> ([f64; 2], [f64; 2]) {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for &seg in contour {
        for p in seg.sample_points(32) {
            min[0] = min[0].min(p[0]);
            min[1] = min[1].min(p[1]);
            max[0] = max[0].max(p[0]);
            max[1] = max[1].max(p[1]);
        }
    }
    if !min[0].is_finite() {
        return ([0.0, 0.0], [0.0, 0.0]);
    }
    (min, max)
}

fn contour_signed_area(contour: &[FlatSegment]) -> f64 {
    // Exact Green's theorem area integral for lines and circular arcs!
    let mut area = 0.0;
    for &seg in contour {
        match seg {
            FlatSegment::Line { from, to } => {
                area += 0.5 * (from[0] * to[1] - to[0] * from[1]);
            }
            FlatSegment::Arc {
                centre,
                radius,
                from,
                to,
                turn,
            } => {
                let a0 = (from[1] - centre[1]).atan2(from[0] - centre[0]);
                let a1 = (to[1] - centre[1]).atan2(to[0] - centre[0]);
                let mut span = a1 - a0;
                match turn {
                    Turn::Ccw => {
                        while span <= 0.0 {
                            span += std::f64::consts::TAU;
                        }
                    }
                    Turn::Cw => {
                        while span >= 0.0 {
                            span -= std::f64::consts::TAU;
                        }
                    }
                }
                // Chord contribution + exact circular segment area: 0.5 * r^2 * (span - sin(span)).
                area += 0.5 * (from[0] * to[1] - to[0] * from[1]);
                area += 0.5 * radius * radius * (span - span.sin());
            }
        }
    }
    area
}
