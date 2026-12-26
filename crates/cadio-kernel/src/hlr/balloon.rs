//! Associative assembly BOM callout balloon anchoring and deterministic collision-free layout.
//!
//! Anchors each BOM balloon onto an unoccluded visible segment of its occurrence (refusing
//! unknown or 100%-occluded occurrences explicitly), then places balloon circles along perimeter
//! rails using a deterministic 1D PAV non-overlapping slot solver with 2-opt leader untangling.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::FRAC_PI_4;

use cadio_model::drawing::{AnnotationGeometry, DrawingError};
use serde::{Deserialize, Serialize};

use super::{
    DrawingProjection, ProjectedCurve2D, ProjectedEdgeKind, ProjectedSegment, arc_sweep, dist_2d,
    dot_2d, normalize_angle, sub_2d,
};

/// Canonical BOM lookup mapping each scene occurrence ID to `(definition_id, 1-based item_number)`.
pub type BomLookup = BTreeMap<String, (String, u32)>;

/// One occurrence to annotate with an associative BOM callout balloon.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BomBalloonTarget {
    /// Scene occurrence / body identifier matching [`ProjectedSegment::source_body`].
    pub occurrence_id: String,
    /// Canonical BOM definition identifier matching `observe.bom`.
    pub definition_id: String,
    /// Canonical 1-based BOM item number (`>= 1`).
    pub item_number: u32,
}

/// Deterministic perimeter layout parameters for BOM callout balloons, in view coordinates.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct BalloonLayoutConfig {
    /// Balloon circle radius in view coordinates (`> 0`).
    pub radius_mm: f64,
    /// Minimum edge-to-edge clearance between any two balloon circles (`>= 0`).
    pub min_clearance_mm: f64,
    /// Distance from the view bounding box edge to the balloon rail centerline (`> 0`).
    pub rail_offset_mm: f64,
}

impl Default for BalloonLayoutConfig {
    fn default() -> Self {
        Self {
            radius_mm: 4.5,
            min_clearance_mm: 2.5,
            rail_offset_mm: 10.0,
        }
    }
}

impl BalloonLayoutConfig {
    /// Construct view-space layout parameters that render at exact physical sheet millimetres
    /// when the view is placed at `view_scale`.
    pub fn for_view_scale(
        sheet_radius_mm: f64,
        sheet_min_clearance_mm: f64,
        view_scale: f64,
    ) -> Self {
        let scale = if view_scale.is_finite() && view_scale > 1e-6 {
            view_scale
        } else {
            1.0
        };
        let radius_mm = sheet_radius_mm / scale;
        let min_clearance_mm = sheet_min_clearance_mm / scale;
        let rail_offset_mm = (sheet_radius_mm + sheet_min_clearance_mm + 4.5) / scale;
        Self {
            radius_mm,
            min_clearance_mm,
            rail_offset_mm,
        }
    }

    fn validate(self) -> Result<(), DrawingError> {
        if !self.radius_mm.is_finite() || self.radius_mm <= 0.0 {
            return Err(DrawingError::NotPositive {
                what: "BOM balloon radius",
            });
        }
        if !self.min_clearance_mm.is_finite() || self.min_clearance_mm < 0.0 {
            return Err(DrawingError::NonFinite {
                what: "BOM balloon clearance",
            });
        }
        if !self.rail_offset_mm.is_finite() || self.rail_offset_mm <= 0.0 {
            return Err(DrawingError::NotPositive {
                what: "BOM balloon rail offset",
            });
        }
        Ok(())
    }
}

/// Select a deterministic anchor point lying strictly on a visible projected segment owned by
/// `occurrence_id`, preferring interior midpoints of long segments furthest from neighboring
/// occurrence boundaries. Refuses cleanly when zero visible segments belong to `occurrence_id`.
pub fn select_occurrence_anchor(
    projection: &DrawingProjection,
    occurrence_id: &str,
) -> Result<[f64; 2], DrawingError> {
    if occurrence_id.trim().is_empty() {
        return Err(DrawingError::InvalidBalloonTarget {
            occurrence: occurrence_id.to_owned(),
            reason: "occurrence_id cannot be empty".to_owned(),
        });
    }

    let own_visible: Vec<&ProjectedSegment> = projection
        .segments
        .iter()
        .filter(|seg| {
            seg.source_body == occurrence_id
                && matches!(
                    seg.kind,
                    ProjectedEdgeKind::Visible | ProjectedEdgeKind::Silhouette
                )
        })
        .collect();

    if own_visible.is_empty() {
        return Err(DrawingError::InvalidBalloonTarget {
            occurrence: occurrence_id.to_owned(),
            reason: "occurrence has zero visible projected segments in this view (absent or 100% occluded)".to_owned(),
        });
    }

    let other_visible: Vec<&ProjectedSegment> = projection
        .segments
        .iter()
        .filter(|seg| {
            seg.source_body != occurrence_id
                && matches!(
                    seg.kind,
                    ProjectedEdgeKind::Visible | ProjectedEdgeKind::Silhouette
                )
        })
        .collect();

    let mut best: Option<(f64, f64, [f64; 2])> = None;
    for seg in own_visible {
        let len = curve_length(seg.curve);
        if !len.is_finite() || len <= 1e-9 {
            continue;
        }
        for candidate in candidate_anchor_points(seg.curve) {
            let clearance = min_distance_to_segments(candidate, &other_visible);
            let boundary_bonus = if clearance > 1e-3 {
                1.0 + (clearance / (len + 1.0)).min(2.0)
            } else {
                0.05
            };
            let score = len * boundary_bonus;
            let replace = match best {
                None => true,
                Some((best_score, best_len, best_pt)) => {
                    score.total_cmp(&best_score).is_gt()
                        || (score == best_score
                            && (len.total_cmp(&best_len).is_gt()
                                || (len == best_len
                                    && (candidate[0].total_cmp(&best_pt[0]).is_lt()
                                        || (candidate[0] == best_pt[0]
                                            && candidate[1].total_cmp(&best_pt[1]).is_lt())))))
                }
            };
            if replace {
                best = Some((score, len, candidate));
            }
        }
    }

    best.map(|(_, _, pt)| pt)
        .ok_or_else(|| DrawingError::InvalidBalloonTarget {
            occurrence: occurrence_id.to_owned(),
            reason: "occurrence carries only degenerate projected segments in this view".to_owned(),
        })
}

/// Anchor and lay out collision-free associative BOM balloons around `projection`.
///
/// Every returned [`AnnotationGeometry::BomBalloon`] satisfies:
/// - `anchor_mm` lies strictly on a visible projected segment owned by `occurrence_id`
/// - `item_number` matches the target's canonical 1-based BOM row
/// - pairwise balloon centers satisfy `center_dist >= 2 * radius_mm + min_clearance_mm`
/// - leaders are untangled deterministically via 2-opt Euclidean crossing elimination
/// - repeated calls produce byte-identical coordinates (K0 determinism, `BTreeMap`/`BTreeSet` only)
pub fn layout_bom_balloons(
    projection: &DrawingProjection,
    targets: &[BomBalloonTarget],
    config: BalloonLayoutConfig,
) -> Result<Vec<AnnotationGeometry>, DrawingError> {
    config.validate()?;
    if targets.is_empty() {
        return Ok(Vec::new());
    }

    let mut seen = BTreeSet::new();
    let mut items = Vec::with_capacity(targets.len());
    for target in targets {
        if target.occurrence_id.trim().is_empty() {
            return Err(DrawingError::InvalidBalloonTarget {
                occurrence: target.occurrence_id.clone(),
                reason: "occurrence_id cannot be empty".to_owned(),
            });
        }
        if target.definition_id.trim().is_empty() {
            return Err(DrawingError::InvalidBalloonTarget {
                occurrence: target.occurrence_id.clone(),
                reason: "definition_id cannot be empty".to_owned(),
            });
        }
        if target.item_number == 0 {
            return Err(DrawingError::InvalidBalloonTarget {
                occurrence: target.occurrence_id.clone(),
                reason: "BOM item_number must be >= 1".to_owned(),
            });
        }
        if !seen.insert(target.occurrence_id.clone()) {
            return Err(DrawingError::InvalidBalloonTarget {
                occurrence: target.occurrence_id.clone(),
                reason: "duplicate BOM balloon target for occurrence".to_owned(),
            });
        }
        let anchor_mm = select_occurrence_anchor(projection, &target.occurrence_id)?;
        items.push((target.clone(), anchor_mm));
    }

    // Canonical deterministic ordering before rail assignment so slot output is independent of
    // caller slice ordering.
    items.sort_by(|a, b| {
        a.0.item_number
            .cmp(&b.0.item_number)
            .then_with(|| a.0.occurrence_id.cmp(&b.0.occurrence_id))
    });

    let bounds_min = projection.bounds_min;
    let bounds_max = projection.bounds_max;
    let width = (bounds_max[0] - bounds_min[0]).max(1.0);
    let height = (bounds_max[1] - bounds_min[1]).max(1.0);
    let centroid = [
        0.5 * (bounds_min[0] + bounds_max[0]),
        0.5 * (bounds_min[1] + bounds_max[1]),
    ];

    let min_center_dist = 2.0 * config.radius_mm + config.min_clearance_mm + 1e-5;
    let offset = config
        .rail_offset_mm
        .max(config.radius_mm + config.min_clearance_mm + 2.0);

    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Rail {
        Top,
        Right,
        Bottom,
        Left,
    }

    let mut buckets: BTreeMap<Rail, Vec<usize>> = BTreeMap::new();
    for (idx, (_, anchor)) in items.iter().enumerate() {
        let nx = (anchor[0] - centroid[0]) / (0.5 * width + 1e-6);
        let ny = (anchor[1] - centroid[1]) / (0.5 * height + 1e-6);
        let rail = if ny.abs() >= nx.abs() {
            if ny >= 0.0 { Rail::Top } else { Rail::Bottom }
        } else if nx >= 0.0 {
            Rail::Right
        } else {
            Rail::Left
        };
        buckets.entry(rail).or_default().push(idx);
    }

    let mut centers = vec![[0.0_f64; 2]; items.len()];
    let mut normals = vec![[0.0_f64; 2]; items.len()];

    for (rail, mut indices) in buckets {
        let is_horizontal = matches!(rail, Rail::Top | Rail::Bottom);
        indices.sort_by(|&ia, &ib| {
            let ca = if is_horizontal {
                items[ia].1[0]
            } else {
                items[ia].1[1]
            };
            let cb = if is_horizontal {
                items[ib].1[0]
            } else {
                items[ib].1[1]
            };
            ca.total_cmp(&cb)
                .then_with(|| items[ia].0.item_number.cmp(&items[ib].0.item_number))
                .then_with(|| items[ia].0.occurrence_id.cmp(&items[ib].0.occurrence_id))
        });

        let desired: Vec<f64> = indices
            .iter()
            .map(|&i| {
                if is_horizontal {
                    items[i].1[0]
                } else {
                    items[i].1[1]
                }
            })
            .collect();
        let solved = solve_1d_non_overlapping(&desired, min_center_dist);
        for (&idx, coord) in indices.iter().zip(solved) {
            match rail {
                Rail::Top => {
                    centers[idx] = [coord, bounds_max[1] + offset];
                    normals[idx] = [0.0, 1.0];
                }
                Rail::Bottom => {
                    centers[idx] = [coord, bounds_min[1] - offset];
                    normals[idx] = [0.0, -1.0];
                }
                Rail::Right => {
                    centers[idx] = [bounds_max[0] + offset, coord];
                    normals[idx] = [1.0, 0.0];
                }
                Rail::Left => {
                    centers[idx] = [bounds_min[0] - offset, coord];
                    normals[idx] = [-1.0, 0.0];
                }
            }
        }
    }

    // Resolve any corner collisions between perpendicular rails deterministically.
    enforce_global_balloon_clearance(&mut centers, &normals, min_center_dist);

    // Deterministic 2-opt leader untangling on the fixed collision-free balloon centers.
    let anchors: Vec<[f64; 2]> = items.iter().map(|(_, a)| *a).collect();
    untangle_leaders(&anchors, &mut centers);

    // Map back to caller's target order so callers retain deterministic ordering matching input.
    let mut by_occurrence: BTreeMap<String, AnnotationGeometry> = BTreeMap::new();
    for ((target, anchor_mm), center_mm) in items.into_iter().zip(centers) {
        by_occurrence.insert(
            target.occurrence_id.clone(),
            AnnotationGeometry::BomBalloon {
                anchor_mm,
                center_mm,
                radius_mm: config.radius_mm,
                item_number: target.item_number,
                occurrence_id: target.occurrence_id,
                definition_id: target.definition_id,
            },
        );
    }

    let mut out = Vec::with_capacity(targets.len());
    for target in targets {
        if let Some(geom) = by_occurrence.remove(&target.occurrence_id) {
            out.push(geom);
        }
    }
    Ok(out)
}

/// Exact O(n) Pool Adjacent Violators (PAV) 1D non-overlapping slot solver.
///
/// Minimizes `sum((c_i - desired_i)^2)` subject to `c_{i+1} - c_i >= min_spacing`.
fn solve_1d_non_overlapping(desired: &[f64], min_spacing: f64) -> Vec<f64> {
    if desired.is_empty() {
        return Vec::new();
    }
    // Transform z_i = desired_i - i * min_spacing, then project onto z_0 <= z_1 <= ... <= z_{n-1}.
    struct Block {
        sum: f64,
        count: usize,
    }
    let mut blocks: Vec<Block> = Vec::with_capacity(desired.len());
    for (i, &d) in desired.iter().enumerate() {
        let z = d - (i as f64) * min_spacing;
        blocks.push(Block { sum: z, count: 1 });
        while blocks.len() >= 2 {
            let n = blocks.len();
            let prev_mean = blocks[n - 2].sum / blocks[n - 2].count as f64;
            let last_mean = blocks[n - 1].sum / blocks[n - 1].count as f64;
            if prev_mean > last_mean {
                let merged = blocks.pop().unwrap_or(Block { sum: 0.0, count: 0 });
                blocks[n - 2].sum += merged.sum;
                blocks[n - 2].count += merged.count;
            } else {
                break;
            }
        }
    }
    let mut out = Vec::with_capacity(desired.len());
    let mut idx = 0usize;
    for block in blocks {
        let mean = block.sum / block.count as f64;
        for _ in 0..block.count {
            out.push(mean + (idx as f64) * min_spacing);
            idx += 1;
        }
    }
    out
}

/// Guarantee pairwise center distance `>= min_center_dist` across all rails (including corners).
fn enforce_global_balloon_clearance(
    centers: &mut [[f64; 2]],
    normals: &[[f64; 2]],
    min_center_dist: f64,
) {
    let n = centers.len();
    for _pass in 0..(n * 8 + 8) {
        let mut moved = false;
        for i in 0..n {
            for j in (i + 1)..n {
                let d = dist_2d(centers[i], centers[j]);
                if d + 1e-9 < min_center_dist {
                    let deficit = min_center_dist - d + 1e-4;
                    let push = if d > 1e-9 {
                        [
                            (centers[j][0] - centers[i][0]) / d,
                            (centers[j][1] - centers[i][1]) / d,
                        ]
                    } else {
                        normals[j]
                    };
                    // Move the later balloon outward along its rail normal or separation vector.
                    let dir = if dot_2d(push, normals[j]) > 0.25 {
                        normals[j]
                    } else {
                        push
                    };
                    centers[j][0] += dir[0] * deficit;
                    centers[j][1] += dir[1] * deficit;
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

/// Eliminate proper intersections between leader segments via deterministic 2-opt swaps.
///
/// Because each swap strictly decreases total Euclidean leader length while keeping the set of
/// collision-free balloon center positions unchanged, the pass always terminates cleanly.
fn untangle_leaders(anchors: &[[f64; 2]], centers: &mut [[f64; 2]]) {
    let n = anchors.len();
    if n < 2 {
        return;
    }
    for _pass in 0..(n * n + 4) {
        let mut swapped = false;
        for i in 0..n {
            for j in (i + 1)..n {
                if segments_properly_intersect(anchors[i], centers[i], anchors[j], centers[j]) {
                    let before = dist_2d(anchors[i], centers[i]) + dist_2d(anchors[j], centers[j]);
                    let after = dist_2d(anchors[i], centers[j]) + dist_2d(anchors[j], centers[i]);
                    if after + 1e-9 < before {
                        centers.swap(i, j);
                        swapped = true;
                    }
                }
            }
        }
        if !swapped {
            break;
        }
    }
}

fn orient_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn segments_properly_intersect(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let o1 = orient_2d(a, b, c);
    let o2 = orient_2d(a, b, d);
    let o3 = orient_2d(c, d, a);
    let o4 = orient_2d(c, d, b);
    let eps = 1e-9;
    ((o1 > eps && o2 < -eps) || (o1 < -eps && o2 > eps))
        && ((o3 > eps && o4 < -eps) || (o3 < -eps && o4 > eps))
}

fn curve_length(curve: ProjectedCurve2D) -> f64 {
    match curve {
        ProjectedCurve2D::Line { start, end } => dist_2d(start, end),
        ProjectedCurve2D::Circle { radius, .. } => std::f64::consts::TAU * radius.abs(),
        ProjectedCurve2D::Arc {
            radius,
            start_angle,
            end_angle,
            ccw,
            ..
        } => radius.abs() * arc_sweep(start_angle, end_angle, ccw),
    }
}

fn candidate_anchor_points(curve: ProjectedCurve2D) -> Vec<[f64; 2]> {
    match curve {
        ProjectedCurve2D::Line { start, end } => {
            vec![[0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])]]
        }
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let sweep = arc_sweep(start_angle, end_angle, ccw);
            let dir = if ccw { 1.0 } else { -1.0 };
            let mid = start_angle + dir * 0.5 * sweep;
            vec![[
                center[0] + radius * mid.cos(),
                center[1] + radius * mid.sin(),
            ]]
        }
        ProjectedCurve2D::Circle { center, radius } => (0..8)
            .map(|k| {
                let angle = (k as f64) * FRAC_PI_4;
                [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ]
            })
            .collect(),
    }
}

fn min_distance_to_segments(point: [f64; 2], segments: &[&ProjectedSegment]) -> f64 {
    if segments.is_empty() {
        return 1e6;
    }
    let mut best = f64::INFINITY;
    for seg in segments {
        best = best.min(point_to_curve_distance(point, seg.curve));
    }
    best
}

/// Exact Euclidean distance from `point` to a 2D projected curve.
pub fn point_to_curve_distance(point: [f64; 2], curve: ProjectedCurve2D) -> f64 {
    match curve {
        ProjectedCurve2D::Line { start, end } => {
            let ab = sub_2d(end, start);
            let len_sq = dot_2d(ab, ab);
            if len_sq <= 1e-18 {
                return dist_2d(point, start);
            }
            let t = (dot_2d(sub_2d(point, start), ab) / len_sq).clamp(0.0, 1.0);
            let proj = [start[0] + ab[0] * t, start[1] + ab[1] * t];
            dist_2d(point, proj)
        }
        ProjectedCurve2D::Circle { center, radius } => (dist_2d(point, center) - radius).abs(),
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let angle = (point[1] - center[1]).atan2(point[0] - center[0]);
            let sweep = arc_sweep(start_angle, end_angle, ccw);
            let dir = if ccw { 1.0 } else { -1.0 };
            let delta = normalize_angle(dir * (angle - start_angle));
            if delta <= sweep + 1e-9 {
                (dist_2d(point, center) - radius).abs()
            } else {
                let p0 = [
                    center[0] + radius * start_angle.cos(),
                    center[1] + radius * start_angle.sin(),
                ];
                let p1 = [
                    center[0] + radius * end_angle.cos(),
                    center[1] + radius * end_angle.sin(),
                ];
                dist_2d(point, p0).min(dist_2d(point, p1))
            }
        }
    }
}
