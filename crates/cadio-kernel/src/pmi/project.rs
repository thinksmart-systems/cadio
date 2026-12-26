//! Deterministic orthographic 2D projection and non-overlapping layout of semantic MBD/PMI
//! datum feature flags and GD&T feature control frames onto drawing views and sheets.

use std::collections::BTreeMap;

use cadio_model::{
    Body, DatumFeature, DatumRefEntry, MaterialCondition, PmiStandard, SemanticFeatureControlFrame,
    SemanticGdtKind,
};
use serde::{Deserialize, Serialize};

use crate::hlr::{BreakCoordinateMap, ProjectionView, project_point_to_view};

use super::validate::{average_point, resolve_pmi_anchor, sample_face_points};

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
