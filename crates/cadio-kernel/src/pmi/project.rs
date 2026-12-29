//! Deterministic orthographic 2D projection and non-overlapping layout of semantic MBD/PMI
//! datum feature flags and GD&T feature control frames onto drawing views and sheets.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, DatumFeature, DatumGeometryKind, DatumRefEntry, MaterialCondition, PmiStandard,
    SemanticFeatureControlFrame, SemanticGdtKind, Vector3,
};
use serde::{Deserialize, Serialize};

use crate::hlr::{BreakCoordinateMap, ProjectionView, SectionPlane, project_point_to_view};

use super::validate::{
    average_point, face_unit_normal, resolve_pmi_anchor, sample_face_points, surface_axis,
};

/// Mapping from a view's projected local 2D coordinates into placed sheet millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewSheetTransform {
    /// Lower-left corner of the view's geometry in sheet millimetres.
    pub sheet_origin_mm: [f64; 2],
    /// Lower-left corner of the view's projected 2D geometry in view coordinates.
    pub view_bounds_min: [f64; 2],
    /// Drawing scale applied when placing this view onto the sheet (`1.0` for 1:1).
    pub scale: f64,
}

impl Default for ViewSheetTransform {
    fn default() -> Self {
        Self {
            sheet_origin_mm: [0.0, 0.0],
            view_bounds_min: [0.0, 0.0],
            scale: 1.0,
        }
    }
}

impl ViewSheetTransform {
    /// Map a projected 2D view point into sheet coordinates.
    pub fn map_point(self, pt: [f64; 2]) -> [f64; 2] {
        [
            self.sheet_origin_mm[0] + (pt[0] - self.view_bounds_min[0]) * self.scale,
            self.sheet_origin_mm[1] + (pt[1] - self.view_bounds_min[1]) * self.scale,
        ]
    }
}

/// One projected semantic datum triangle + square box flag on a 2D drawing view/sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectedDatumFlag {
    pub datum_id: String,
    pub label: char,
    /// Attachment point on the projected 2D geometry.
    pub anchor_2d: [f64; 2],
    /// Center of the square `[A]` datum flag box.
    pub flag_pos_2d: [f64; 2],
    /// Half-size of the square datum flag box in mm.
    pub box_half_mm: f64,
}

impl ProjectedDatumFlag {
    /// Axis-aligned bounding box `[min_x, min_y, max_x, max_y]` of the flag box.
    pub fn box_bounds(&self) -> [f64; 4] {
        [
            self.flag_pos_2d[0] - self.box_half_mm,
            self.flag_pos_2d[1] - self.box_half_mm,
            self.flag_pos_2d[0] + self.box_half_mm,
            self.flag_pos_2d[1] + self.box_half_mm,
        ]
    }
}

/// One projected semantic GD&T Feature Control Frame box on a 2D drawing view/sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectedFcfBox {
    pub frame_id: String,
    pub standard: PmiStandard,
    pub characteristic: SemanticGdtKind,
    pub diameter_zone: bool,
    pub tolerance_mm: f64,
    pub material_condition: MaterialCondition,
    pub datum_frame: Vec<DatumRefEntry>,
    /// Leader attachment point on the projected 2D geometry.
    pub anchor_2d: [f64; 2],
    /// Lower-left corner of the compartmentalized FCF box in Y-up drawing millimetres.
    pub box_origin_2d: [f64; 2],
    /// Total width of the compartmentalized FCF box in mm.
    pub width_mm: f64,
    /// Height of the FCF box in mm.
    pub height_mm: f64,
    /// Ordered compartment cell widths in mm (`[symbol, zone, datum1, ...]`).
    pub cell_widths_mm: Vec<f64>,
}

impl ProjectedFcfBox {
    /// Axis-aligned bounding box `[min_x, min_y, max_x, max_y]` of the FCF box.
    pub fn box_bounds(&self) -> [f64; 4] {
        [
            self.box_origin_2d[0],
            self.box_origin_2d[1],
            self.box_origin_2d[0] + self.width_mm,
            self.box_origin_2d[1] + self.height_mm,
        ]
    }

    /// Format the UTF-8 zone cell label (`Ø0.05Ⓜ`).
    pub fn zone_label_utf8(&self) -> String {
        let frame = SemanticFeatureControlFrame {
            id: self.frame_id.clone(),
            standard: self.standard,
            characteristic: self.characteristic,
            diameter_zone: self.diameter_zone,
            tolerance_mm: self.tolerance_mm,
            material_condition: self.material_condition,
            datum_frame: self.datum_frame.clone(),
            target: cadio_model::PmiAnchor::face("_", 0),
        };
        frame.zone_label_utf8()
    }

    /// Format the 7-bit ASCII zone cell label (`%%c0.05(M)`).
    pub fn zone_label_ascii(&self) -> String {
        let frame = SemanticFeatureControlFrame {
            id: self.frame_id.clone(),
            standard: self.standard,
            characteristic: self.characteristic,
            diameter_zone: self.diameter_zone,
            tolerance_mm: self.tolerance_mm,
            material_condition: self.material_condition,
            datum_frame: self.datum_frame.clone(),
            target: cadio_model::PmiAnchor::face("_", 0),
        };
        frame.zone_label_ascii()
    }
}

/// Complete projected semantic PMI annotation set for one 2D drawing view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectedViewPmi {
    pub view_name: String,
    pub datums: Vec<ProjectedDatumFlag>,
    pub frames: Vec<ProjectedFcfBox>,
}

impl ProjectedViewPmi {
    pub fn is_empty(&self) -> bool {
        self.datums.is_empty() && self.frames.is_empty()
    }

    /// Translate and scale all projected datum flags and FCF boxes into sheet coordinates.
    pub fn transformed(&self, scale: f64, offset: [f64; 2]) -> Self {
        let map = |pt: [f64; 2]| [pt[0] * scale + offset[0], pt[1] * scale + offset[1]];
        Self {
            view_name: self.view_name.clone(),
            datums: self
                .datums
                .iter()
                .map(|d| ProjectedDatumFlag {
                    datum_id: d.datum_id.clone(),
                    label: d.label,
                    anchor_2d: map(d.anchor_2d),
                    flag_pos_2d: map(d.flag_pos_2d),
                    box_half_mm: d.box_half_mm * scale,
                })
                .collect(),
            frames: self
                .frames
                .iter()
                .map(|f| ProjectedFcfBox {
                    frame_id: f.frame_id.clone(),
                    standard: f.standard,
                    characteristic: f.characteristic,
                    diameter_zone: f.diameter_zone,
                    tolerance_mm: f.tolerance_mm,
                    material_condition: f.material_condition,
                    datum_frame: f.datum_frame.clone(),
                    anchor_2d: map(f.anchor_2d),
                    box_origin_2d: map(f.box_origin_2d),
                    width_mm: f.width_mm * scale,
                    height_mm: f.height_mm * scale,
                    cell_widths_mm: f.cell_widths_mm.iter().map(|w| *w * scale).collect(),
                })
                .collect(),
        }
    }
}

type CanonicalViewKey<'a> = (u8, i32, u8, &'a str);
type BestViewMatch<'a> = (usize, CanonicalViewKey<'a>, [f64; 2]);

/// Candidate view descriptor for sheet-wide canonical PMI assignment and collision-free layout.
#[derive(Clone, Debug)]
pub struct SheetViewPmiInput<'a> {
    pub view_name: &'a str,
    pub view: ProjectionView,
    /// True when this view is a magnified detail crop (preferred for features inside its crop).
    pub is_detail: bool,
    /// Optional set of datum IDs eligible for this view (used by detail crops).
    pub eligible_datum_ids: Option<BTreeSet<String>>,
    /// Optional set of FCF frame IDs eligible for this view (used by detail crops).
    pub eligible_frame_ids: Option<BTreeSet<String>>,
    /// Placed view geometry bounds `[min, max]` in sheet millimetres.
    pub sheet_view_bounds: ([f64; 2], [f64; 2]),
    /// Mapping from projected view-local 2D coordinates into placed sheet millimetres.
    pub transform: ViewSheetTransform,
    /// Optional orthographic break coordinate remap applied before `transform`.
    pub break_map: Option<&'a BreakCoordinateMap>,
    /// Optional section cutting plane for section views (or detail views whose parent is a
    /// section view). Features clipped away in the positive half-space are excluded from
    /// canonical assignment onto this view while the view remains a sheet layout obstacle.
    pub section_plane: Option<SectionPlane>,
}

/// Project semantic PMI datums and feature control frames across all views of a drawing sheet:
///
/// 1. Assigns every semantic Datum and FCF to its **single best canonical view** (zero duplicates
///    across multi-view sheets), preferring detail crops for cropped features and orthographic
///    views over Isometric (falling back to Isometric only if no orthographic view exists).
/// 2. Places datum flags and FCF boxes cleanly inside the sheet margins without colliding with
///    any view's geometry footprint, the title block, or other PMI callouts.
pub fn project_pmi_to_sheet(
    sheet_size_mm: [f64; 2],
    views: &[SheetViewPmiInput<'_>],
    bodies: &[(&str, &Body)],
    datums: &[DatumFeature],
    frames: &[SemanticFeatureControlFrame],
) -> Vec<ProjectedViewPmi> {
    if views.is_empty() || (datums.is_empty() && frames.is_empty()) {
        return Vec::new();
    }
    let body_map: BTreeMap<String, &Body> = bodies
        .iter()
        .map(|(name, body)| ((*name).to_owned(), *body))
        .collect();

    let mut assigned_datums: Vec<Vec<(&DatumFeature, [f64; 2])>> = vec![Vec::new(); views.len()];
    let mut assigned_frames: Vec<Vec<(&SemanticFeatureControlFrame, [f64; 2])>> =
        vec![Vec::new(); views.len()];

    for datum in datums {
        let Some((body, face)) = resolve_pmi_anchor(&datum.anchor, &body_map) else {
            continue;
        };
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let pts = sample_face_points(body, face, surface);
        let Some(center_3d) = average_point(&pts) else {
            continue;
        };
        let axis_dir = surface_axis(surface).map(|(_, dir)| dir);
        let face_normal = face_unit_normal(body, face, surface);

        let mut best: Option<BestViewMatch<'_>> = None;
        for (idx, v) in views.iter().enumerate() {
            if let Some(allowed) = &v.eligible_datum_ids
                && !allowed.contains(datum.id.as_str())
            {
                continue;
            }
            let Some(effective_center) = retained_center_for_view(&pts, center_3d, v.section_plane)
            else {
                continue;
            };
            let p_view = project_point_to_view(
                [effective_center.x, effective_center.y, effective_center.z],
                v.view,
            );
            let p_mapped = v.break_map.map_or(p_view, |m| m.map_point(p_view));
            let anchor_2d = v.transform.map_point(p_mapped);
            if !anchor_2d.iter().all(|c| c.is_finite()) {
                continue;
            }
            let key = canonical_datum_view_key(v, datum.datum_kind, axis_dir, face_normal);
            if best
                .as_ref()
                .is_none_or(|(_, best_key, _)| is_better_view_key(key, *best_key))
            {
                best = Some((idx, key, anchor_2d));
            }
        }
        if let Some((idx, _, anchor_2d)) = best {
            assigned_datums[idx].push((datum, anchor_2d));
        }
    }

    for frame in frames {
        let Some((body, face)) = resolve_pmi_anchor(&frame.target, &body_map) else {
            continue;
        };
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let pts = sample_face_points(body, face, surface);
        let Some(center_3d) = average_point(&pts) else {
            continue;
        };
        let axis_dir = surface_axis(surface).map(|(_, dir)| dir);
        let face_normal = face_unit_normal(body, face, surface);

        let mut best: Option<BestViewMatch<'_>> = None;
        for (idx, v) in views.iter().enumerate() {
            if let Some(allowed) = &v.eligible_frame_ids
                && !allowed.contains(frame.id.as_str())
            {
                continue;
            }
            let Some(effective_center) = retained_center_for_view(&pts, center_3d, v.section_plane)
            else {
                continue;
            };
            let p_view = project_point_to_view(
                [effective_center.x, effective_center.y, effective_center.z],
                v.view,
            );
            let p_mapped = v.break_map.map_or(p_view, |m| m.map_point(p_view));
            let anchor_2d = v.transform.map_point(p_mapped);
            if !anchor_2d.iter().all(|c| c.is_finite()) {
                continue;
            }
            let key = canonical_fcf_view_key(v, frame.characteristic, axis_dir, face_normal);
            if best
                .as_ref()
                .is_none_or(|(_, best_key, _)| is_better_view_key(key, *best_key))
            {
                best = Some((idx, key, anchor_2d));
            }
        }
        if let Some((idx, _, anchor_2d)) = best {
            assigned_frames[idx].push((frame, anchor_2d));
        }
    }

    // Build sheet-wide obstacle list: every view geometry footprint, view label strip, and title block.
    let [sheet_w, sheet_h] = sheet_size_mm;
    let margin = 5.0_f64.min(sheet_w * 0.05).min(sheet_h * 0.05);
    let safe_min = [margin, margin];
    let safe_max = [
        (sheet_w - margin).max(margin),
        (sheet_h - margin).max(margin),
    ];

    let mut occupied: Vec<[f64; 4]> = Vec::new();
    for v in views {
        let (v_lo, v_hi) = v.sheet_view_bounds;
        occupied.push([v_lo[0] - 1.5, v_lo[1] - 1.5, v_hi[0] + 1.5, v_hi[1] + 1.5]);
        // Protect the view label rendered just below the lower-left corner of each view.
        let label_w = ((v.view_name.len().max(4) as f64) * 2.4).min((v_hi[0] - v_lo[0]).max(18.0));
        occupied.push([v_lo[0] - 0.5, v_lo[1] - 7.5, v_lo[0] + label_w, v_lo[1]]);
    }
    // Protect the sheet title block in the lower-right corner (matching SVG/PDF/DXF exporters).
    if sheet_w > 40.0 && sheet_h > 30.0 {
        let tb_w = (sheet_w * 0.42)
            .clamp(60.0, 180.0)
            .min((sheet_w - 8.0).max(0.0));
        let tb_h = (sheet_h * 0.14).clamp(20.0, 46.0);
        occupied.push([sheet_w - tb_w - 4.0, 4.0, sheet_w - 4.0, 4.0 + tb_h]);
    }

    let mut result = Vec::new();
    for (idx, v) in views.iter().enumerate() {
        if assigned_datums[idx].is_empty() && assigned_frames[idx].is_empty() {
            continue;
        }
        let (v_lo, v_hi) = v.sheet_view_bounds;
        let span = ((v_hi[0] - v_lo[0]).max(v_hi[1] - v_lo[1])).max(12.0);
        let box_h = (span * 0.08).clamp(4.8, 7.2);
        let flag_half = box_h * 0.45;
        let gap = box_h * 0.55;

        let mut datum_list = std::mem::take(&mut assigned_datums[idx]);
        datum_list.sort_by(|a, b| a.0.label.cmp(&b.0.label).then_with(|| a.0.id.cmp(&b.0.id)));
        let mut projected_datums = Vec::with_capacity(datum_list.len());
        for (datum, anchor_2d) in datum_list {
            let flag_pos_2d = place_datum_flag_on_sheet(
                anchor_2d,
                flag_half,
                gap,
                (v_lo, v_hi),
                safe_min,
                safe_max,
                &occupied,
            );
            occupied.push([
                flag_pos_2d[0] - flag_half,
                flag_pos_2d[1] - flag_half,
                flag_pos_2d[0] + flag_half,
                flag_pos_2d[1] + flag_half,
            ]);
            projected_datums.push(ProjectedDatumFlag {
                datum_id: datum.id.clone(),
                label: datum.label,
                anchor_2d,
                flag_pos_2d,
                box_half_mm: flag_half,
            });
        }

        let mut frame_list = std::mem::take(&mut assigned_frames[idx]);
        frame_list.sort_by(|a, b| b.1[1].total_cmp(&a.1[1]).then_with(|| a.0.id.cmp(&b.0.id)));
        let mut projected_frames = Vec::with_capacity(frame_list.len());
        for (frame, anchor_2d) in frame_list {
            let (cells, width_mm) = compute_fcf_cell_widths(frame, box_h);
            let origin = place_fcf_box_on_sheet(
                anchor_2d,
                width_mm,
                box_h,
                gap,
                (v_lo, v_hi),
                safe_min,
                safe_max,
                &occupied,
            );
            occupied.push([
                origin[0],
                origin[1],
                origin[0] + width_mm,
                origin[1] + box_h,
            ]);
            projected_frames.push(ProjectedFcfBox {
                frame_id: frame.id.clone(),
                standard: frame.standard,
                characteristic: frame.characteristic,
                diameter_zone: frame.diameter_zone,
                tolerance_mm: frame.tolerance_mm,
                material_condition: frame.material_condition,
                datum_frame: frame.datum_frame.clone(),
                anchor_2d,
                box_origin_2d: origin,
                width_mm,
                height_mm: box_h,
                cell_widths_mm: cells,
            });
        }

        result.push(ProjectedViewPmi {
            view_name: v.view_name.to_owned(),
            datums: projected_datums,
            frames: projected_frames,
        });
    }
    result
}

fn retained_center_for_view(
    pts: &[cadio_model::Point3],
    fallback_center: cadio_model::Point3,
    section_plane: Option<SectionPlane>,
) -> Option<cadio_model::Point3> {
    let Some(plane) = section_plane else {
        return Some(fallback_center);
    };
    let n = Vector3::new(plane.normal[0], plane.normal[1], plane.normal[2]).normalized()?;
    let o = cadio_model::Point3::new(plane.origin[0], plane.origin[1], plane.origin[2]);
    let kept: Vec<cadio_model::Point3> = pts
        .iter()
        .copied()
        .filter(|p| (*p - o).dot(n) <= 1e-4)
        .collect();
    if kept.is_empty() {
        None
    } else {
        average_point(&kept)
    }
}

fn view_forward_dir(view: ProjectionView) -> Vector3 {
    match view {
        ProjectionView::Front => Vector3::new(0.0, -1.0, 0.0),
        ProjectionView::Back => Vector3::new(0.0, 1.0, 0.0),
        ProjectionView::Top => Vector3::new(0.0, 0.0, -1.0),
        ProjectionView::Bottom => Vector3::new(0.0, 0.0, 1.0),
        ProjectionView::Right => Vector3::new(-1.0, 0.0, 0.0),
        ProjectionView::Left => Vector3::new(1.0, 0.0, 0.0),
        ProjectionView::Iso => {
            let s = 1.0 / 3.0_f64.sqrt();
            Vector3::new(-s, -s, -s)
        }
        ProjectionView::Custom { direction, .. } => {
            Vector3::new(direction[0], direction[1], direction[2])
                .normalized()
                .unwrap_or(Vector3::new(0.0, -1.0, 0.0))
        }
    }
}

fn canonical_view_rank(view: ProjectionView) -> u8 {
    match view {
        ProjectionView::Front => 0,
        ProjectionView::Top => 1,
        ProjectionView::Right => 2,
        ProjectionView::Left => 3,
        ProjectionView::Back => 4,
        ProjectionView::Bottom => 5,
        ProjectionView::Custom { .. } => 6,
        ProjectionView::Iso => 7,
    }
}

fn view_tier(v: &SheetViewPmiInput<'_>) -> u8 {
    if v.is_detail {
        2
    } else if matches!(v.view, ProjectionView::Iso) {
        0
    } else {
        1
    }
}

fn canonical_datum_view_key<'a>(
    v: &SheetViewPmiInput<'a>,
    kind: DatumGeometryKind,
    axis_dir: Option<Vector3>,
    face_normal: Option<Vector3>,
) -> CanonicalViewKey<'a> {
    let fwd = view_forward_dir(v.view);
    let clarity = if matches!(kind, DatumGeometryKind::Axis) || axis_dir.is_some() {
        axis_dir.map_or(0.5, |a| a.dot(fwd).abs())
    } else if let Some(n) = face_normal {
        1.0 - n.dot(fwd).abs()
    } else {
        0.5
    };
    (
        view_tier(v),
        (clarity.clamp(0.0, 1.0) * 100.0).round() as i32,
        canonical_view_rank(v.view),
        v.view_name,
    )
}

fn canonical_fcf_view_key<'a>(
    v: &SheetViewPmiInput<'a>,
    characteristic: SemanticGdtKind,
    axis_dir: Option<Vector3>,
    face_normal: Option<Vector3>,
) -> CanonicalViewKey<'a> {
    let fwd = view_forward_dir(v.view);
    let clarity = if let Some(a) = axis_dir {
        match characteristic {
            SemanticGdtKind::Position | SemanticGdtKind::Concentricity => a.dot(fwd).abs(),
            SemanticGdtKind::Cylindricity | SemanticGdtKind::Runout { .. } => {
                1.0 - a.dot(fwd).abs()
            }
            _ => 1.0 - a.dot(fwd).abs(),
        }
    } else if let Some(n) = face_normal {
        1.0 - n.dot(fwd).abs()
    } else {
        0.5
    };
    (
        view_tier(v),
        (clarity.clamp(0.0, 1.0) * 100.0).round() as i32,
        canonical_view_rank(v.view),
        v.view_name,
    )
}

fn is_better_view_key(cand: CanonicalViewKey<'_>, best: CanonicalViewKey<'_>) -> bool {
    // Higher tier wins, then higher clarity score, then LOWER canonical_view_rank, then lexicographically smaller view_name.
    cand.0 > best.0
        || (cand.0 == best.0
            && (cand.1 > best.1
                || (cand.1 == best.1
                    && (cand.2 < best.2 || (cand.2 == best.2 && cand.3 < best.3)))))
}

fn compute_fcf_cell_widths(frame: &SemanticFeatureControlFrame, box_h: f64) -> (Vec<f64>, f64) {
    let sym_w = box_h * 1.15;
    let zone_chars = frame.zone_label_utf8().chars().count().max(4) as f64;
    let zone_w = (zone_chars * box_h * 0.42 + box_h * 0.6).max(box_h * 2.1);
    let mut cells = vec![sym_w, zone_w];
    for entry in &frame.datum_frame {
        let extra = if entry.modifier == MaterialCondition::Rfs {
            1.0
        } else {
            1.55
        };
        cells.push(box_h * extra);
    }
    let width_mm: f64 = cells.iter().sum();
    (cells, width_mm)
}

fn rect_inside_safe(rect: [f64; 4], safe_min: [f64; 2], safe_max: [f64; 2]) -> bool {
    rect[0] >= safe_min[0] - 1e-6
        && rect[1] >= safe_min[1] - 1e-6
        && rect[2] <= safe_max[0] + 1e-6
        && rect[3] <= safe_max[1] + 1e-6
}

#[allow(clippy::too_many_arguments)]
fn place_datum_flag_on_sheet(
    anchor_2d: [f64; 2],
    flag_half: f64,
    gap: f64,
    view_bounds: ([f64; 2], [f64; 2]),
    safe_min: [f64; 2],
    safe_max: [f64; 2],
    occupied: &[[f64; 4]],
) -> [f64; 2] {
    let (v_lo, v_hi) = view_bounds;
    let step = flag_half * 2.0 + gap;
    let min_cx = safe_min[0] + flag_half;
    let max_cx = (safe_max[0] - flag_half).max(min_cx);
    let min_cy = safe_min[1] + flag_half;
    let max_cy = (safe_max[1] - flag_half).max(min_cy);
    let pad = 1.0;

    let try_pos = |cx: f64, cy: f64| -> Option<[f64; 2]> {
        let rect = [
            cx - flag_half,
            cy - flag_half,
            cx + flag_half,
            cy + flag_half,
        ];
        if rect_inside_safe(rect, safe_min, safe_max) && !has_overlap(occupied, rect, pad) {
            Some([cx, cy])
        } else {
            None
        }
    };

    // 1. Below view (below view label strip), fanning out from anchor x.
    let base_below_y = v_lo[1] - 8.5 - flag_half;
    for row in 0..4 {
        let cy = base_below_y - (row as f64) * step;
        let base_x = anchor_2d[0].clamp(min_cx, max_cx);
        for k in 0..10 {
            for sign in [1.0, -1.0] {
                if k == 0 && sign < 0.0 {
                    continue;
                }
                if let Some(pos) = try_pos(base_x + sign * (k as f64) * step, cy) {
                    return pos;
                }
            }
        }
    }

    // 2. Above view.
    let base_above_y = v_hi[1] + gap + flag_half * 2.0;
    for row in 0..4 {
        let cy = base_above_y + (row as f64) * step;
        let base_x = anchor_2d[0].clamp(min_cx, max_cx);
        for k in 0..10 {
            for sign in [1.0, -1.0] {
                if k == 0 && sign < 0.0 {
                    continue;
                }
                if let Some(pos) = try_pos(base_x + sign * (k as f64) * step, cy) {
                    return pos;
                }
            }
        }
    }

    // 3. Left or right of view.
    for cx in [
        v_lo[0] - gap - flag_half * 2.0,
        v_hi[0] + gap + flag_half * 2.0,
    ] {
        let base_y = anchor_2d[1].clamp(min_cy, max_cy);
        for k in 0..10 {
            for sign in [1.0, -1.0] {
                if k == 0 && sign < 0.0 {
                    continue;
                }
                if let Some(pos) = try_pos(cx, base_y + sign * (k as f64) * step) {
                    return pos;
                }
            }
        }
    }

    // Last resort: clamp strictly inside sheet safe bounds.
    [
        anchor_2d[0].clamp(min_cx, max_cx),
        base_below_y.clamp(min_cy, max_cy),
    ]
}

#[allow(clippy::too_many_arguments)]
fn place_fcf_box_on_sheet(
    anchor_2d: [f64; 2],
    width_mm: f64,
    box_h: f64,
    gap: f64,
    view_bounds: ([f64; 2], [f64; 2]),
    safe_min: [f64; 2],
    safe_max: [f64; 2],
    occupied: &[[f64; 4]],
) -> [f64; 2] {
    let (v_lo, v_hi) = view_bounds;
    let step_y = box_h + gap;
    let max_x = (safe_max[0] - width_mm).max(safe_min[0]);
    let max_y = (safe_max[1] - box_h).max(safe_min[1]);
    let pad = 1.2;

    let try_origin = |ox: f64, oy: f64| -> Option<[f64; 2]> {
        let rect = [ox, oy, ox + width_mm, oy + box_h];
        if rect_inside_safe(rect, safe_min, safe_max) && !has_overlap(occupied, rect, pad) {
            Some([ox, oy])
        } else {
            None
        }
    };

    // 1. Right of view (preferred drafting convention), stacked top-to-bottom.
    let right_x = v_hi[0] + gap * 1.6;
    for row in 0..8 {
        if let Some(pos) = try_origin(right_x, v_hi[1] - box_h - (row as f64) * step_y) {
            return pos;
        }
    }
    for row in 1..4 {
        if let Some(pos) = try_origin(right_x, v_hi[1] - box_h + (row as f64) * step_y) {
            return pos;
        }
    }

    // 2. Above view, aligned near anchor_2d[0] or view left, stacked upward.
    let above_base_y = v_hi[1] + gap * 1.6;
    let aligned_x = (anchor_2d[0] - width_mm * 0.5).clamp(safe_min[0], max_x);
    let view_left_x = v_lo[0].clamp(safe_min[0], max_x);
    for row in 0..6 {
        let oy = above_base_y + (row as f64) * step_y;
        for ox in [
            aligned_x,
            view_left_x,
            (v_hi[0] - width_mm).clamp(safe_min[0], max_x),
        ] {
            if let Some(pos) = try_origin(ox, oy) {
                return pos;
            }
        }
    }

    // 3. Left of view, stacked top-to-bottom.
    let left_x = v_lo[0] - gap * 1.6 - width_mm;
    for row in 0..8 {
        if let Some(pos) = try_origin(left_x, v_hi[1] - box_h - (row as f64) * step_y) {
            return pos;
        }
    }
    for row in 1..4 {
        if let Some(pos) = try_origin(left_x, v_hi[1] - box_h + (row as f64) * step_y) {
            return pos;
        }
    }

    // 4. Below view (below view label strip), stacked downward.
    let below_base_y = v_lo[1] - 9.0 - box_h;
    for row in 0..6 {
        let oy = below_base_y - (row as f64) * step_y;
        for ox in [
            aligned_x,
            view_left_x,
            (v_hi[0] - width_mm).clamp(safe_min[0], max_x),
        ] {
            if let Some(pos) = try_origin(ox, oy) {
                return pos;
            }
        }
    }

    // 5. Deterministic sheet-wide search for the closest non-overlapping slot inside safe bounds.
    let mut best_slot: Option<(f64, [f64; 2])> = None;
    let step_x = (width_mm * 0.5).max(10.0);
    let mut oy = safe_max[1] - box_h;
    while oy >= safe_min[1] - 1e-6 {
        let mut ox = safe_min[0];
        while ox <= max_x + 1e-6 {
            if let Some(pos) = try_origin(ox, oy) {
                let cx = pos[0] + width_mm * 0.5;
                let cy = pos[1] + box_h * 0.5;
                let d2 = (cx - anchor_2d[0]).powi(2) + (cy - anchor_2d[1]).powi(2);
                if best_slot.as_ref().is_none_or(|(best_d2, _)| d2 < *best_d2) {
                    best_slot = Some((d2, pos));
                }
            }
            ox += step_x;
        }
        oy -= step_y;
    }
    if let Some((_, pos)) = best_slot {
        return pos;
    }

    // Absolute last resort: clamp strictly inside sheet safe bounds.
    [
        right_x.clamp(safe_min[0], max_x),
        (v_hi[1] - box_h).clamp(safe_min[1], max_y),
    ]
}

/// Project semantic PMI datums and feature control frames into view-local 2D coordinates.
pub fn project_pmi_to_view(
    view_name: &str,
    view: ProjectionView,
    bodies: &[(&str, &Body)],
    datums: &[DatumFeature],
    frames: &[SemanticFeatureControlFrame],
) -> ProjectedViewPmi {
    let bounds = scene_projected_bounds(bodies, view);
    project_pmi_to_sheet_view(
        view_name,
        view,
        bodies,
        datums,
        frames,
        bounds,
        ViewSheetTransform::default(),
    )
}

/// Project semantic PMI datums and feature control frames into placed sheet 2D millimetres,
/// guaranteeing finite coordinates and non-overlapping datum flag and FCF bounding boxes.
pub fn project_pmi_to_sheet_view(
    view_name: &str,
    view: ProjectionView,
    bodies: &[(&str, &Body)],
    datums: &[DatumFeature],
    frames: &[SemanticFeatureControlFrame],
    sheet_view_bounds: ([f64; 2], [f64; 2]),
    transform: ViewSheetTransform,
) -> ProjectedViewPmi {
    project_pmi_to_sheet_view_with_break(
        view_name,
        view,
        bodies,
        datums,
        frames,
        sheet_view_bounds,
        transform,
        None,
    )
}

/// Project semantic PMI datums and feature control frames into placed sheet 2D millimetres,
/// optionally remapping 2D view anchors through an orthographic [`BreakCoordinateMap`] before
/// applying `transform`.
#[allow(clippy::too_many_arguments)]
pub fn project_pmi_to_sheet_view_with_break(
    view_name: &str,
    view: ProjectionView,
    bodies: &[(&str, &Body)],
    datums: &[DatumFeature],
    frames: &[SemanticFeatureControlFrame],
    sheet_view_bounds: ([f64; 2], [f64; 2]),
    transform: ViewSheetTransform,
    break_map: Option<&BreakCoordinateMap>,
) -> ProjectedViewPmi {
    let body_map: BTreeMap<String, &Body> = bodies
        .iter()
        .map(|(name, body)| ((*name).to_owned(), *body))
        .collect();

    let (v_lo, v_hi) = sheet_view_bounds;
    let span = ((v_hi[0] - v_lo[0]).max(v_hi[1] - v_lo[1])).max(12.0);
    let box_h = (span * 0.08).clamp(4.8, 7.5);
    let flag_half = box_h * 0.45;
    let gap = box_h * 0.55;

    let mut occupied: Vec<[f64; 4]> = Vec::new();
    let mut projected_datums = Vec::new();
    let mut projected_frames = Vec::new();

    // Place datum flags deterministically along the bottom/left margin of the view bounds.
    let mut datum_candidates: Vec<(char, &DatumFeature, [f64; 2])> = Vec::new();
    for datum in datums {
        let Some((body, face)) = resolve_pmi_anchor(&datum.anchor, &body_map) else {
            continue;
        };
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let pts = sample_face_points(body, face, surface);
        let Some(center_3d) = average_point(&pts) else {
            continue;
        };
        let p_view = project_point_to_view([center_3d.x, center_3d.y, center_3d.z], view);
        let p_mapped = break_map.map_or(p_view, |m| m.map_point(p_view));
        let anchor_2d = transform.map_point(p_mapped);
        if anchor_2d.iter().all(|v| v.is_finite()) {
            datum_candidates.push((datum.label, datum, anchor_2d));
        }
    }
    datum_candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));

    let mut next_datum_x = v_lo[0] + flag_half;
    let datum_y = v_lo[1] - gap - flag_half * 2.2;
    for (_, datum, anchor_2d) in datum_candidates {
        let mut candidate_pos = [next_datum_x.max(anchor_2d[0]), datum_y];
        let mut rect = [
            candidate_pos[0] - flag_half,
            candidate_pos[1] - flag_half,
            candidate_pos[0] + flag_half,
            candidate_pos[1] + flag_half,
        ];
        while has_overlap(&occupied, rect, 0.8) {
            candidate_pos[0] += flag_half * 2.0 + gap;
            rect = [
                candidate_pos[0] - flag_half,
                candidate_pos[1] - flag_half,
                candidate_pos[0] + flag_half,
                candidate_pos[1] + flag_half,
            ];
        }
        occupied.push(rect);
        next_datum_x = candidate_pos[0] + flag_half * 2.0 + gap;
        projected_datums.push(ProjectedDatumFlag {
            datum_id: datum.id.clone(),
            label: datum.label,
            anchor_2d,
            flag_pos_2d: candidate_pos,
            box_half_mm: flag_half,
        });
    }

    // Place FCF boxes deterministically to the right of the view bounds, stacked top-to-bottom.
    let mut frame_candidates: Vec<(&SemanticFeatureControlFrame, [f64; 2])> = Vec::new();
    for frame in frames {
        let Some((body, face)) = resolve_pmi_anchor(&frame.target, &body_map) else {
            continue;
        };
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let pts = sample_face_points(body, face, surface);
        let Some(center_3d) = average_point(&pts) else {
            continue;
        };
        let p_view = project_point_to_view([center_3d.x, center_3d.y, center_3d.z], view);
        let p_mapped = break_map.map_or(p_view, |m| m.map_point(p_view));
        let anchor_2d = transform.map_point(p_mapped);
        if anchor_2d.iter().all(|v| v.is_finite()) {
            frame_candidates.push((frame, anchor_2d));
        }
    }
    frame_candidates.sort_by(|a, b| b.1[1].total_cmp(&a.1[1]).then_with(|| a.0.id.cmp(&b.0.id)));

    let base_x = v_hi[0] + gap * 1.6;
    let mut cursor_y = v_hi[1] - box_h;
    for (frame, anchor_2d) in frame_candidates {
        let sym_w = box_h * 1.15;
        let zone_chars = frame.zone_label_utf8().chars().count().max(4) as f64;
        let zone_w = (zone_chars * box_h * 0.42 + box_h * 0.6).max(box_h * 2.1);
        let mut cells = vec![sym_w, zone_w];
        for entry in &frame.datum_frame {
            let extra = if entry.modifier == MaterialCondition::Rfs {
                1.0
            } else {
                1.55
            };
            cells.push(box_h * extra);
        }
        let width_mm: f64 = cells.iter().sum();

        let mut origin = [base_x, cursor_y];
        let mut rect = [
            origin[0],
            origin[1],
            origin[0] + width_mm,
            origin[1] + box_h,
        ];
        while has_overlap(&occupied, rect, 0.8) {
            origin[1] -= box_h + gap;
            rect = [
                origin[0],
                origin[1],
                origin[0] + width_mm,
                origin[1] + box_h,
            ];
        }
        occupied.push(rect);
        cursor_y = origin[1] - box_h - gap;

        projected_frames.push(ProjectedFcfBox {
            frame_id: frame.id.clone(),
            standard: frame.standard,
            characteristic: frame.characteristic,
            diameter_zone: frame.diameter_zone,
            tolerance_mm: frame.tolerance_mm,
            material_condition: frame.material_condition,
            datum_frame: frame.datum_frame.clone(),
            anchor_2d,
            box_origin_2d: origin,
            width_mm,
            height_mm: box_h,
            cell_widths_mm: cells,
        });
    }

    ProjectedViewPmi {
        view_name: view_name.to_owned(),
        datums: projected_datums,
        frames: projected_frames,
    }
}

fn scene_projected_bounds(bodies: &[(&str, &Body)], view: ProjectionView) -> ([f64; 2], [f64; 2]) {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for (_, body) in bodies {
        for v in &body.vertices {
            let p = project_point_to_view([v.point.x, v.point.y, v.point.z], view);
            lo[0] = lo[0].min(p[0]);
            lo[1] = lo[1].min(p[1]);
            hi[0] = hi[0].max(p[0]);
            hi[1] = hi[1].max(p[1]);
        }
    }
    if lo[0].is_finite() && hi[0].is_finite() {
        (lo, hi)
    } else {
        ([0.0, 0.0], [20.0, 20.0])
    }
}

fn has_overlap(occupied: &[[f64; 4]], rect: [f64; 4], pad: f64) -> bool {
    occupied.iter().any(|o| {
        rect[0] - pad < o[2] && rect[2] + pad > o[0] && rect[1] - pad < o[3] && rect[3] + pad > o[1]
    })
}
