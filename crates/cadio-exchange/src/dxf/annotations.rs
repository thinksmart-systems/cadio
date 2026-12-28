//! Resolved sheet and engineering drawing annotation emitters for DXF R12.

use std::fmt;
use std::path::Path;

use cadio_kernel::hlr::{DrawingDimension, ProjectedCurve2D, ResolvedAnnotation, ResolvedSheet};
use cadio_model::Unit;
use cadio_model::drawing::{AnnotationGeometry, DrawingError, LinetypeSemantic};

use super::drawing_polish::emit_bom_balloon_dxf;
use super::gdt::{DatumSymbol, FeatureControlFrame, GdtCharacteristic, TolerancedDimension};
use super::writer::{normalize_deg, render_dxf};
use super::{
    DxfEntity, DxfError, DxfPolylineVertex, LAYER_CALLOUT, LAYER_CENTER, LAYER_DIMENSIONS,
    LAYER_GDT, LAYER_SHEET, dxf_ascii_sanitize, layer_for_linetype,
};

/// Why a resolved sheet could not be written as DXF.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DxfSheetError {
    /// The sheet states geometry the writer refuses.
    Invalid(String),
}

impl fmt::Display for DxfSheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for DxfSheetError {}

impl From<DrawingError> for DxfSheetError {
    fn from(err: DrawingError) -> Self {
        Self::Invalid(err.to_string())
    }
}

/// Write a resolved drawing sheet as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_resolved_sheet(sheet: &ResolvedSheet, path: &Path) -> Result<(), DxfError> {
    let text = dxf_resolved_sheet_text(sheet).map_err(|err| match err {
        DxfSheetError::Invalid(what) => DxfError::InvalidProfile(what),
    })?;
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

pub(super) fn emit_title_block(
    entities: &mut Vec<DxfEntity>,
    block: &cadio_kernel::hlr::TitleBlock,
    (x, y, w, h): (f64, f64, f64, f64),
    text_h: f64,
) {
    emit_dxf_box(x, y, w, h, LAYER_SHEET, entities);
    let mid = y + h * 0.5;
    entities.push(sheet_line([x, mid], [x + w, mid], LAYER_SHEET, 1.0));
    let revision = format!(
        "{} {} | {}",
        block.revision, block.unit_label, block.scale_label
    );
    for (at, height, text) in [
        ([x + 3.0, y + h * 0.62], text_h * 1.15, &block.title),
        ([x + 3.0, y + h * 0.16], text_h, &block.part_number),
        ([x + w * 0.55, y + h * 0.16], text_h * 0.85, &revision),
    ] {
        entities.push(sheet_text(at, height, text, LAYER_SHEET, 1.0));
    }
}

/// The title block rectangle in sheet millimetres: lower-left `x`, `y`, then width and height.
fn title_block_box(width_mm: f64, height_mm: f64) -> (f64, f64, f64, f64) {
    let w = (width_mm * 0.42).clamp(60.0, 180.0);
    let h = (height_mm * 0.14).clamp(20.0, 46.0);
    (width_mm - w - 4.0, 4.0, w, h)
}

/// One curve as a DXF entity in sheet millimetres: the model curve is scaled, never re-derived.
fn sheet_curve_to_entity(curve: ProjectedCurve2D, layer: &str, scale: f64) -> DxfEntity {
    match curve {
        ProjectedCurve2D::Line { start, end } => DxfEntity::Line {
            layer: layer.to_owned(),
            start: [start[0] * scale, start[1] * scale],
            end: [end[0] * scale, end[1] * scale],
        },
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let (from, to) = if ccw {
                (start_angle.to_degrees(), end_angle.to_degrees())
            } else {
                (end_angle.to_degrees(), start_angle.to_degrees())
            };
            DxfEntity::Arc {
                layer: layer.to_owned(),
                center: [center[0] * scale, center[1] * scale],
                radius: radius * scale,
                start_angle_deg: normalize_deg(from),
                end_angle_deg: normalize_deg(to),
            }
        }
        ProjectedCurve2D::Circle { center, radius } => DxfEntity::Circle {
            layer: layer.to_owned(),
            center: [center[0] * scale, center[1] * scale],
            radius: radius * scale,
        },
    }
}

fn sheet_line(from: [f64; 2], to: [f64; 2], layer: &str, scale: f64) -> DxfEntity {
    DxfEntity::Line {
        layer: layer.to_owned(),
        start: [from[0] * scale, from[1] * scale],
        end: [to[0] * scale, to[1] * scale],
    }
}

fn sheet_text(at: [f64; 2], height: f64, text: &str, layer: &str, scale: f64) -> DxfEntity {
    DxfEntity::Text {
        layer: layer.to_owned(),
        position: [at[0] * scale, at[1] * scale],
        height: height * scale,
        rotation_deg: 0.0,
        halign: 0,
        text: text.to_owned(),
    }
}

/// Render a resolved drawing sheet to an ASCII DXF R12 (`AC1009`) string.
///
/// Every curve carries the layer of its [`LinetypeSemantic`], and annotations are drawn as
/// dimension geometry with their tolerance text and datum flags in exact sheet millimetres.
pub fn dxf_resolved_sheet_text(sheet: &ResolvedSheet) -> Result<String, DxfSheetError> {
    if !sheet.size_mm.iter().all(|v| v.is_finite() && *v > 0.0) {
        return Err(DxfSheetError::Invalid(
            "resolved sheet size must be finite and positive".to_owned(),
        ));
    }
    for view in &sheet.views {
        let (lo, hi) = view.bounds_mm;
        if !lo.iter().chain(hi.iter()).all(|v| v.is_finite()) {
            return Err(DxfSheetError::Invalid(format!(
                "view `{}` states non-finite bounds",
                view.name
            )));
        }
    }

    // A resolved sheet is stated in millimetres; `$INSUNITS` says so and no scale is applied.
    let scale = 1.0;
    let [width_mm, height_mm] = sheet.size_mm;
    let text_h = (height_mm * 0.008).clamp(2.2, 3.6);
    let mut entities = Vec::new();

    emit_dxf_box(0.0, 0.0, width_mm, height_mm, LAYER_SHEET, &mut entities);
    emit_title_block(
        &mut entities,
        &sheet.title_block,
        title_block_box(width_mm, height_mm),
        text_h,
    );

    for view in &sheet.views {
        for curve in &view.curves {
            entities.push(sheet_curve_to_entity(
                curve.curve,
                layer_for_linetype(curve.linetype),
                scale,
            ));
        }
        for callout in &view.callouts {
            for curve in &callout.boundary {
                entities.push(sheet_curve_to_entity(*curve, LAYER_CALLOUT, scale));
            }
            entities.push(sheet_line(
                callout.attach,
                callout.label_anchor,
                LAYER_CALLOUT,
                scale,
            ));
            if !callout.label.trim().is_empty() {
                entities.push(sheet_text(
                    [
                        callout.label_anchor[0],
                        callout.label_anchor[1] + text_h * 0.4,
                    ],
                    text_h,
                    &callout.label,
                    LAYER_CALLOUT,
                    scale,
                ));
            }
        }
        entities.push(sheet_text(
            [view.bounds_mm.0[0], view.bounds_mm.0[1] - text_h * 2.2],
            text_h * 1.1,
            &view.label,
            LAYER_CALLOUT,
            scale,
        ));
        for annotation in &view.annotations {
            emit_dxf_resolved_annotation(annotation, text_h, scale, &mut entities);
        }
    }
    Ok(render_dxf(Unit::Millimetre, &entities))
}

fn emit_dxf_resolved_annotation(
    annotation: &ResolvedAnnotation,
    text_h: f64,
    scale: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let layer = match annotation.linetype {
        LinetypeSemantic::Centerline => LAYER_CENTER,
        _ => LAYER_DIMENSIONS,
    };
    let mut label_at = None;
    match &annotation.geometry {
        AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            offset_mm,
            ..
        } => {
            let dx = end_mm[0] - start_mm[0];
            let dy = end_mm[1] - start_mm[1];
            let len = dx.hypot(dy);
            if len > 1e-9 {
                let nx = -dy / len;
                let ny = dx / len;
                let dist = (offset_mm[0] - start_mm[0]) * nx + (offset_mm[1] - start_mm[1]) * ny;
                let p1 = [start_mm[0] + nx * dist, start_mm[1] + ny * dist];
                let p2 = [end_mm[0] + nx * dist, end_mm[1] + ny * dist];
                let sign = if dist >= 0.0 { 1.0 } else { -1.0 };
                entities.push(sheet_line(
                    [start_mm[0] + nx * sign * 0.6, start_mm[1] + ny * sign * 0.6],
                    [p1[0] + nx * sign * 1.4, p1[1] + ny * sign * 1.4],
                    layer,
                    scale,
                ));
                entities.push(sheet_line(
                    [end_mm[0] + nx * sign * 0.6, end_mm[1] + ny * sign * 0.6],
                    [p2[0] + nx * sign * 1.4, p2[1] + ny * sign * 1.4],
                    layer,
                    scale,
                ));
                entities.push(sheet_line(p1, p2, layer, scale));
                label_at = Some([
                    0.5 * (p1[0] + p2[0]) + nx * sign * 1.6,
                    0.5 * (p1[1] + p2[1]) + ny * sign * 1.6,
                ]);
            }
        }
        AnnotationGeometry::Diameter {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            if *radius_mm > 1e-6 {
                let dir = [leader_angle.cos(), leader_angle.sin()];
                let rim = [
                    center_mm[0] + radius_mm * dir[0],
                    center_mm[1] + radius_mm * dir[1],
                ];
                let knee = [
                    center_mm[0] + (radius_mm + text_h * 2.4) * dir[0],
                    center_mm[1] + (radius_mm + text_h * 2.4) * dir[1],
                ];
                let sign = if dir[0] < -1e-9 { -1.0 } else { 1.0 };
                let shelf = [knee[0] + sign * text_h * 4.0, knee[1]];
                entities.push(sheet_line(rim, knee, layer, scale));
                entities.push(sheet_line(knee, shelf, layer, scale));
                label_at = Some([knee[0] + sign * text_h * 0.4, knee[1] + text_h * 0.6]);
            }
        }
        AnnotationGeometry::Radius {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            let dir = [leader_angle.cos(), leader_angle.sin()];
            let rim = [
                center_mm[0] + radius_mm * dir[0],
                center_mm[1] + radius_mm * dir[1],
            ];
            let knee = [
                center_mm[0] + (radius_mm + text_h * 2.6) * dir[0],
                center_mm[1] + (radius_mm + text_h * 2.6) * dir[1],
            ];
            entities.push(sheet_line(rim, knee, layer, scale));
            label_at = Some([knee[0] + text_h * 0.6, knee[1] + text_h * 0.6]);
        }
        AnnotationGeometry::Angular {
            vertex_mm,
            start_mm,
            end_mm,
            ..
        } => {
            entities.push(sheet_line(*vertex_mm, *start_mm, layer, scale));
            entities.push(sheet_line(*vertex_mm, *end_mm, layer, scale));
            let radius = (start_mm[0] - vertex_mm[0]).hypot(start_mm[1] - vertex_mm[1]) * 0.6;
            entities.push(DxfEntity::Arc {
                layer: layer.to_owned(),
                center: [vertex_mm[0] * scale, vertex_mm[1] * scale],
                radius: radius * scale,
                start_angle_deg: normalize_deg(
                    (start_mm[1] - vertex_mm[1])
                        .atan2(start_mm[0] - vertex_mm[0])
                        .to_degrees(),
                ),
                end_angle_deg: normalize_deg(
                    (end_mm[1] - vertex_mm[1])
                        .atan2(end_mm[0] - vertex_mm[0])
                        .to_degrees(),
                ),
            });
            label_at = Some([
                0.5 * (start_mm[0] + end_mm[0]),
                0.5 * (start_mm[1] + end_mm[1]),
            ]);
        }
        AnnotationGeometry::Chamfer {
            start_mm, end_mm, ..
        } => {
            entities.push(sheet_line(*start_mm, *end_mm, layer, scale));
            label_at = Some([
                0.5 * (start_mm[0] + end_mm[0]),
                0.5 * (start_mm[1] + end_mm[1]),
            ]);
        }
        AnnotationGeometry::CenterMark {
            center_mm,
            radius_mm,
        } => {
            for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
                entities.push(sheet_line(
                    [center_mm[0] - dx * radius_mm, center_mm[1] - dy * radius_mm],
                    [center_mm[0] + dx * radius_mm, center_mm[1] + dy * radius_mm],
                    LAYER_CENTER,
                    scale,
                ));
            }
        }
        AnnotationGeometry::LeaderNote {
            anchor_mm,
            knee_mm,
            text,
        } => {
            let has_stem = (knee_mm[0] - anchor_mm[0]).hypot(knee_mm[1] - anchor_mm[1]) > 1e-9;
            if has_stem {
                entities.push(sheet_line(*anchor_mm, *knee_mm, layer, scale));
            }
            let note_h = annotation
                .text_height_mm
                .filter(|h| h.is_finite() && *h > 0.0)
                .unwrap_or(text_h);
            let rot_deg = annotation
                .text_rotation_deg
                .filter(|r| r.is_finite())
                .unwrap_or(0.0);
            let pos = if has_stem {
                [knee_mm[0] + note_h * 0.4, knee_mm[1] + note_h * 0.4]
            } else {
                *knee_mm
            };
            let halign = match annotation.text_anchor.as_deref() {
                Some("middle") => 1,
                Some("end") => 2,
                _ => 0,
            };
            entities.push(DxfEntity::Text {
                layer: LAYER_DIMENSIONS.to_owned(),
                position: [pos[0] * scale, pos[1] * scale],
                height: note_h * scale,
                rotation_deg: rot_deg,
                halign,
                text: text.clone(),
            });
        }
        AnnotationGeometry::BomBalloon {
            anchor_mm,
            center_mm,
            radius_mm,
            item_number,
            ..
        } => {
            emit_bom_balloon_dxf(
                *anchor_mm,
                *center_mm,
                *radius_mm,
                *item_number,
                scale,
                entities,
            );
        }
    }

    if let Some(at) = label_at {
        let label = cadio_kernel::hlr::resolved_annotation_label(annotation, false);
        if !label.trim().is_empty() {
            entities.push(sheet_text(at, text_h, &label, LAYER_DIMENSIONS, scale));
        }
    }

    for datum in &annotation.datums {
        entities.push(sheet_line(datum.anchor_mm, datum.tag_mm, LAYER_GDT, scale));
        entities.push(DxfEntity::LwPolyline {
            layer: LAYER_GDT.to_owned(),
            closed: true,
            vertices: [
                [datum.tag_mm[0] - text_h, datum.tag_mm[1] - text_h],
                [datum.tag_mm[0] + text_h, datum.tag_mm[1] - text_h],
                [datum.tag_mm[0] + text_h, datum.tag_mm[1] + text_h],
                [datum.tag_mm[0] - text_h, datum.tag_mm[1] + text_h],
            ]
            .into_iter()
            .map(|p| DxfPolylineVertex {
                x: p[0] * scale,
                y: p[1] * scale,
                bulge: 0.0,
            })
            .collect(),
        });
        entities.push(sheet_text(
            [
                datum.tag_mm[0] - text_h * 0.45,
                datum.tag_mm[1] - text_h * 0.5,
            ],
            text_h,
            &datum.label.to_string(),
            LAYER_GDT,
            scale,
        ));
    }
}

pub(super) fn emit_dxf_toleranced_dim(
    tdim: &TolerancedDimension,
    offset: [f64; 2],
    text_h: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let shift = |p: [f64; 2]| [p[0] + offset[0], p[1] + offset[1]];
    match &tdim.dimension {
        DrawingDimension::Centerline { start, end } => {
            entities.push(DxfEntity::Line {
                layer: LAYER_CENTER.to_owned(),
                start: shift(*start),
                end: shift(*end),
            });
        }
        DrawingDimension::Linear {
            start,
            end,
            offset_pos,
            ..
        } => {
            let s = shift(*start);
            let e = shift(*end);
            let o = shift(*offset_pos);
            let dx = e[0] - s[0];
            let dy = e[1] - s[1];
            let len = dx.hypot(dy);
            if len <= 1e-9 {
                return;
            }
            let nx = -dy / len;
            let ny = dx / len;
            let dist = (o[0] - s[0]) * nx + (o[1] - s[1]) * ny;
            let p1 = [s[0] + nx * dist, s[1] + ny * dist];
            let p2 = [e[0] + nx * dist, e[1] + ny * dist];
            let sign = if dist >= 0.0 { 1.0 } else { -1.0 };
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: [s[0] + nx * sign * 0.5, s[1] + ny * sign * 0.5],
                end: [p1[0] + nx * sign * 1.0, p1[1] + ny * sign * 1.0],
            });
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: [e[0] + nx * sign * 0.5, e[1] + ny * sign * 0.5],
                end: [p2[0] + nx * sign * 1.0, p2[1] + ny * sign * 1.0],
            });
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: p1,
                end: p2,
            });
            if let Some(label) = tdim.display_ascii_label() {
                entities.push(DxfEntity::Text {
                    layer: LAYER_DIMENSIONS.to_owned(),
                    position: [
                        0.5 * (p1[0] + p2[0]) + nx * sign * text_h * 0.8,
                        0.5 * (p1[1] + p2[1]) + ny * sign * text_h * 0.8,
                    ],
                    height: text_h,
                    rotation_deg: 0.0,
                    halign: 0,
                    text: label,
                });
            }
        }
        DrawingDimension::Diameter {
            center,
            radius,
            leader_angle,
            ..
        } => {
            if *radius <= 1e-6 {
                return;
            }
            let c = shift(*center);
            let dir_x = leader_angle.cos();
            let dir_y = leader_angle.sin();
            let rim = [c[0] + *radius * dir_x, c[1] + *radius * dir_y];
            let knee = [
                c[0] + (*radius + text_h * 1.8) * dir_x,
                c[1] + (*radius + text_h * 1.8) * dir_y,
            ];
            let sign = if dir_x >= 0.0 { 1.0 } else { -1.0 };
            let shelf = [knee[0] + sign * text_h * 5.0, knee[1]];
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: rim,
                end: knee,
            });
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: knee,
                end: shelf,
            });
            if let Some(label) = tdim.display_ascii_label() {
                entities.push(DxfEntity::Text {
                    layer: LAYER_DIMENSIONS.to_owned(),
                    position: [knee[0].min(shelf[0]) + text_h * 0.2, knee[1] + text_h * 0.3],
                    height: text_h,
                    rotation_deg: 0.0,
                    halign: 0,
                    text: label,
                });
            }
        }
    }
}

fn emit_dxf_box(x: f64, y: f64, w: f64, h: f64, layer: &str, entities: &mut Vec<DxfEntity>) {
    let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    for i in 0..4 {
        entities.push(DxfEntity::Line {
            layer: layer.to_owned(),
            start: corners[i],
            end: corners[(i + 1) % 4],
        });
    }
}

fn emit_dxf_gdt_symbol(
    characteristic: GdtCharacteristic,
    cx: f64,
    cy: f64,
    cell: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let r = cell * 0.28;
    fn push_line(entities: &mut Vec<DxfEntity>, start: [f64; 2], end: [f64; 2]) {
        entities.push(DxfEntity::Line {
            layer: LAYER_GDT.to_owned(),
            start,
            end,
        });
    }
    match characteristic {
        GdtCharacteristic::Flatness => {
            let slant = r * 0.45;
            push_line(
                entities,
                [cx - r - slant * 0.5, cy - r * 0.6],
                [cx + r - slant * 0.5, cy - r * 0.6],
            );
            push_line(
                entities,
                [cx + r - slant * 0.5, cy - r * 0.6],
                [cx + r + slant * 0.5, cy + r * 0.6],
            );
            push_line(
                entities,
                [cx + r + slant * 0.5, cy + r * 0.6],
                [cx - r + slant * 0.5, cy + r * 0.6],
            );
            push_line(
                entities,
                [cx - r + slant * 0.5, cy + r * 0.6],
                [cx - r - slant * 0.5, cy - r * 0.6],
            );
        }
        GdtCharacteristic::Perpendicularity => {
            push_line(entities, [cx - r, cy - r * 0.8], [cx + r, cy - r * 0.8]);
            push_line(entities, [cx, cy - r * 0.8], [cx, cy + r * 0.9]);
        }
        GdtCharacteristic::Concentricity => {
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r,
            });
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r * 0.5,
            });
        }
        GdtCharacteristic::Position => {
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r * 0.72,
            });
            push_line(entities, [cx - r, cy], [cx + r, cy]);
            push_line(entities, [cx, cy - r], [cx, cy + r]);
        }
        GdtCharacteristic::Parallelism => {
            push_line(
                entities,
                [cx - r * 0.65, cy - r * 0.8],
                [cx - r * 0.15, cy + r * 0.8],
            );
            push_line(
                entities,
                [cx + r * 0.15, cy - r * 0.8],
                [cx + r * 0.65, cy + r * 0.8],
            );
        }
    }
}

pub(super) fn emit_dxf_fcf(
    fcf: &FeatureControlFrame,
    offset: [f64; 2],
    text_h: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let anchor = [fcf.anchor[0] + offset[0], fcf.anchor[1] + offset[1]];
    let bx = fcf.frame_pos[0] + offset[0];
    let by = fcf.frame_pos[1] + offset[1];
    let box_h = text_h * 1.9;
    let sym_w = box_h;
    let zone_text = fcf.zone_label_ascii();
    let zone_w = (zone_text.len() as f64 * text_h * 0.72).max(box_h * 1.6);
    let datum_w = box_h;
    let total_w = sym_w + zone_w + (fcf.datums.len() as f64) * datum_w;

    // Leader from frame edge to feature anchor
    let leader_start = if anchor[0] < bx {
        [bx, by + box_h * 0.5]
    } else {
        [bx + total_w, by + box_h * 0.5]
    };
    entities.push(DxfEntity::Line {
        layer: LAYER_GDT.to_owned(),
        start: leader_start,
        end: anchor,
    });

    emit_dxf_box(bx, by, total_w, box_h, LAYER_GDT, entities);
    emit_dxf_gdt_symbol(
        fcf.characteristic,
        bx + sym_w * 0.5,
        by + box_h * 0.5,
        box_h,
        entities,
    );

    let mut cur_x = bx + sym_w;
    entities.push(DxfEntity::Line {
        layer: LAYER_GDT.to_owned(),
        start: [cur_x, by],
        end: [cur_x, by + box_h],
    });
    entities.push(DxfEntity::Text {
        layer: LAYER_GDT.to_owned(),
        position: [cur_x + text_h * 0.25, by + (box_h - text_h) * 0.5],
        height: text_h,
        rotation_deg: 0.0,
        halign: 0,
        text: zone_text,
    });
    cur_x += zone_w;

    for datum in &fcf.datums {
        entities.push(DxfEntity::Line {
            layer: LAYER_GDT.to_owned(),
            start: [cur_x, by],
            end: [cur_x, by + box_h],
        });
        entities.push(DxfEntity::Text {
            layer: LAYER_GDT.to_owned(),
            position: [cur_x + datum_w * 0.32, by + (box_h - text_h) * 0.5],
            height: text_h,
            rotation_deg: 0.0,
            halign: 0,
            text: dxf_ascii_sanitize(datum),
        });
        cur_x += datum_w;
    }
}

pub(super) fn emit_dxf_datum(
    datum: &DatumSymbol,
    offset: [f64; 2],
    text_h: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let anchor = [datum.anchor[0] + offset[0], datum.anchor[1] + offset[1]];
    let cx = datum.tag_pos[0] + offset[0];
    let cy = datum.tag_pos[1] + offset[1];
    let box_s = text_h * 1.8;
    entities.push(DxfEntity::Line {
        layer: LAYER_GDT.to_owned(),
        start: anchor,
        end: [cx, cy],
    });
    emit_dxf_box(
        cx - box_s * 0.5,
        cy - box_s * 0.5,
        box_s,
        box_s,
        LAYER_GDT,
        entities,
    );
    entities.push(DxfEntity::Text {
        layer: LAYER_GDT.to_owned(),
        position: [cx - text_h * 0.3, cy - text_h * 0.45],
        height: text_h,
        rotation_deg: 0.0,
        halign: 0,
        text: dxf_ascii_sanitize(&datum.label),
    });
}
