//! Semantic MBD/PMI rendering onto DXF R12 `LAYER_GDT`.
//!
//! Renders projected [`ProjectedDatumFlag`]s (attachment triangle, leader, square `[A]` flag)
//! and [`ProjectedFcfBox`]es (leader, compartmentalized frame, vector GD&T symbols for all 8
//! characteristics, pure 7-bit ASCII zone values, `MMC`/`LMC` modifiers, and ordered datum
//! compartments) deterministically onto `LAYER_GDT`.

use std::path::Path;

use cadio_kernel::hlr::ResolvedSheet;
use cadio_kernel::pmi::{ProjectedDatumFlag, ProjectedFcfBox, ProjectedViewPmi};
use cadio_model::{SemanticGdtKind, Unit};

use super::annotations::{DxfSheetError, dxf_resolved_sheet_text};
use super::writer::render_dxf;
use super::{DxfEntity, DxfError, DxfPolylineVertex, LAYER_GDT, dxf_ascii_sanitize};

/// Write a resolved drawing sheet with projected semantic PMI as DXF R12 to `path`.
pub fn write_dxf_resolved_sheet_with_pmi(
    sheet: &ResolvedSheet,
    pmi: &[ProjectedViewPmi],
    path: &Path,
) -> Result<(), DxfError> {
    let text = dxf_resolved_sheet_text_with_pmi(sheet, pmi).map_err(|err| match err {
        DxfSheetError::Invalid(what) => DxfError::InvalidProfile(what),
    })?;
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// Render a resolved drawing sheet with projected semantic PMI on `LAYER_GDT`.
pub fn dxf_resolved_sheet_text_with_pmi(
    sheet: &ResolvedSheet,
    pmi: &[ProjectedViewPmi],
) -> Result<String, DxfSheetError> {
    let base = dxf_resolved_sheet_text(sheet)?;
    if pmi.iter().all(ProjectedViewPmi::is_empty) {
        return Ok(base);
    }
    let text_h = (sheet.size_mm[1] * 0.008).clamp(2.2, 3.6);
    let mut pmi_entities = Vec::new();
    emit_projected_pmi_dxf(pmi, text_h, &mut pmi_entities);
    let extra_dxf = render_dxf(Unit::Millimetre, &pmi_entities);
    let Some(entities_body) = extract_dxf_entities_body(&extra_dxf) else {
        return Ok(base);
    };
    let needle = "0\nENDSEC\n0\nEOF";
    if let Some(pos) = base.rfind(needle) {
        let mut combined = String::with_capacity(base.len() + entities_body.len());
        combined.push_str(&base[..pos]);
        combined.push_str(entities_body);
        combined.push_str(&base[pos..]);
        Ok(combined)
    } else {
        Ok(base)
    }
}

fn extract_dxf_entities_body(dxf: &str) -> Option<&str> {
    let start_marker = "0\nSECTION\n2\nENTITIES\n";
    let start = dxf.find(start_marker)? + start_marker.len();
    let end = dxf.rfind("0\nENDSEC\n0\nEOF")?;
    (end >= start).then_some(&dxf[start..end])
}

/// Emit DXF entities on `LAYER_GDT` for all projected semantic PMI datum flags and FCF boxes.
pub fn emit_projected_pmi_dxf(
    views: &[ProjectedViewPmi],
    text_h: f64,
    entities: &mut Vec<DxfEntity>,
) {
    for view in views {
        for datum in &view.datums {
            emit_datum_flag_dxf(datum, text_h, entities);
        }
        for fcf in &view.frames {
            emit_fcf_box_dxf(fcf, text_h, entities);
        }
    }
}

fn gdt_line(start: [f64; 2], end: [f64; 2]) -> DxfEntity {
    DxfEntity::Line {
        layer: LAYER_GDT.to_owned(),
        start,
        end,
    }
}

fn emit_gdt_rect(x: f64, y: f64, w: f64, h: f64, entities: &mut Vec<DxfEntity>) {
    entities.push(DxfEntity::LwPolyline {
        layer: LAYER_GDT.to_owned(),
        closed: true,
        vertices: [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
            .into_iter()
            .map(|p| DxfPolylineVertex {
                x: p[0],
                y: p[1],
                bulge: 0.0,
            })
            .collect(),
    });
}

fn emit_datum_flag_dxf(datum: &ProjectedDatumFlag, text_h: f64, entities: &mut Vec<DxfEntity>) {
    let a = datum.anchor_2d;
    let c = datum.flag_pos_2d;
    let half = datum.box_half_mm.max(text_h * 0.85);

    // Attachment triangle at the datum surface anchor.
    let dx = c[0] - a[0];
    let dy = c[1] - a[1];
    let len = dx.hypot(dy).max(1e-6);
    let ux = dx / len;
    let uy = dy / len;
    let px = -uy;
    let py = ux;
    let tri_h = half * 0.7;
    let tri_w = half * 0.55;
    let tip = [a[0] + ux * tri_h, a[1] + uy * tri_h];
    let base_l = [a[0] + px * tri_w, a[1] + py * tri_w];
    let base_r = [a[0] - px * tri_w, a[1] - py * tri_w];
    entities.push(DxfEntity::LwPolyline {
        layer: LAYER_GDT.to_owned(),
        closed: true,
        vertices: [base_l, base_r, tip]
            .into_iter()
            .map(|p| DxfPolylineVertex {
                x: p[0],
                y: p[1],
                bulge: 0.0,
            })
            .collect(),
    });

    // Leader line from triangle apex to flag box center edge.
    let box_edge = [c[0] - ux * half, c[1] - uy * half];
    entities.push(gdt_line(tip, box_edge));
    emit_gdt_rect(c[0] - half, c[1] - half, half * 2.0, half * 2.0, entities);
    entities.push(DxfEntity::Text {
        layer: LAYER_GDT.to_owned(),
        position: [c[0] - text_h * 0.35, c[1] - text_h * 0.45],
        height: text_h,
        rotation_deg: 0.0,
        halign: 0,
        text: datum.label.to_string(),
    });
}

fn emit_fcf_box_dxf(fcf: &ProjectedFcfBox, text_h: f64, entities: &mut Vec<DxfEntity>) {
    let bx = fcf.box_origin_2d[0];
    let by = fcf.box_origin_2d[1];
    let h = fcf.height_mm;
    let w = fcf.width_mm;

    let leader_start = if fcf.anchor_2d[0] < bx {
        [bx, by + h * 0.5]
    } else if fcf.anchor_2d[0] > bx + w {
        [bx + w, by + h * 0.5]
    } else if fcf.anchor_2d[1] < by {
        [bx + w * 0.5, by]
    } else {
        [bx + w * 0.5, by + h]
    };
    entities.push(gdt_line(leader_start, fcf.anchor_2d));
    emit_gdt_rect(bx, by, w, h, entities);

    let sym_w = fcf.cell_widths_mm.first().copied().unwrap_or(h);
    let zone_w = fcf.cell_widths_mm.get(1).copied().unwrap_or(h * 2.2);
    emit_semantic_gdt_symbol_dxf(
        fcf.characteristic,
        bx + sym_w * 0.5,
        by + h * 0.5,
        h * 0.62,
        entities,
    );

    let mut cur_x = bx + sym_w;
    entities.push(gdt_line([cur_x, by], [cur_x, by + h]));
    let th = text_h.min(h * 0.58);
    entities.push(DxfEntity::Text {
        layer: LAYER_GDT.to_owned(),
        position: [cur_x + th * 0.25, by + (h - th) * 0.5],
        height: th,
        rotation_deg: 0.0,
        halign: 0,
        text: dxf_ascii_sanitize(&fcf.zone_label_ascii()),
    });
    cur_x += zone_w;

    for (idx, entry) in fcf.datum_frame.iter().enumerate() {
        let cell_w = fcf.cell_widths_mm.get(2 + idx).copied().unwrap_or(h);
        entities.push(gdt_line([cur_x, by], [cur_x, by + h]));
        entities.push(DxfEntity::Text {
            layer: LAYER_GDT.to_owned(),
            position: [cur_x + th * 0.25, by + (h - th) * 0.5],
            height: th,
            rotation_deg: 0.0,
            halign: 0,
            text: dxf_ascii_sanitize(&entry.label_ascii()),
        });
        cur_x += cell_w;
    }
}

fn emit_semantic_gdt_symbol_dxf(
    kind: SemanticGdtKind,
    cx: f64,
    cy: f64,
    size: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let r = size * 0.45;
    match kind {
        SemanticGdtKind::Flatness => {
            let s = r * 0.35;
            entities.push(gdt_line(
                [cx - r - s * 0.5, cy - r * 0.55],
                [cx + r - s * 0.5, cy - r * 0.55],
            ));
            entities.push(gdt_line(
                [cx + r - s * 0.5, cy - r * 0.55],
                [cx + r + s * 0.5, cy + r * 0.55],
            ));
            entities.push(gdt_line(
                [cx + r + s * 0.5, cy + r * 0.55],
                [cx - r + s * 0.5, cy + r * 0.55],
            ));
            entities.push(gdt_line(
                [cx - r + s * 0.5, cy + r * 0.55],
                [cx - r - s * 0.5, cy - r * 0.55],
            ));
        }
        SemanticGdtKind::Parallelism => {
            entities.push(gdt_line(
                [cx - r * 0.65, cy - r * 0.8],
                [cx - r * 0.15, cy + r * 0.8],
            ));
            entities.push(gdt_line(
                [cx + r * 0.15, cy - r * 0.8],
                [cx + r * 0.65, cy + r * 0.8],
            ));
        }
        SemanticGdtKind::Perpendicularity => {
            entities.push(gdt_line([cx - r, cy - r * 0.75], [cx + r, cy - r * 0.75]));
            entities.push(gdt_line([cx, cy - r * 0.75], [cx, cy + r * 0.85]));
        }
        SemanticGdtKind::Concentricity => {
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r,
            });
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r * 0.48,
            });
        }
        SemanticGdtKind::Position => {
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r * 0.7,
            });
            entities.push(gdt_line([cx - r, cy], [cx + r, cy]));
            entities.push(gdt_line([cx, cy - r], [cx, cy + r]));
        }
        SemanticGdtKind::Cylindricity => {
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r * 0.55,
            });
            entities.push(gdt_line(
                [cx - r * 0.9, cy - r * 0.8],
                [cx - r * 0.3, cy + r * 0.8],
            ));
            entities.push(gdt_line(
                [cx + r * 0.3, cy - r * 0.8],
                [cx + r * 0.9, cy + r * 0.8],
            ));
        }
        SemanticGdtKind::Runout { total: false } => {
            entities.push(gdt_line(
                [cx - r * 0.7, cy - r * 0.7],
                [cx + r * 0.7, cy + r * 0.7],
            ));
            entities.push(gdt_line(
                [cx + r * 0.7, cy + r * 0.7],
                [cx + r * 0.15, cy + r * 0.65],
            ));
            entities.push(gdt_line(
                [cx + r * 0.7, cy + r * 0.7],
                [cx + r * 0.65, cy + r * 0.15],
            ));
        }
        SemanticGdtKind::Runout { total: true } => {
            entities.push(gdt_line(
                [cx - r * 0.8, cy - r * 0.7],
                [cx + r * 0.8, cy - r * 0.7],
            ));
            entities.push(gdt_line([cx - r * 0.7, cy - r * 0.7], [cx, cy + r * 0.7]));
            entities.push(gdt_line([cx, cy - r * 0.7], [cx + r * 0.7, cy + r * 0.7]));
        }
        SemanticGdtKind::ProfileOfSurface { .. } => {
            entities.push(DxfEntity::Arc {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy - r * 0.35],
                radius: r * 0.9,
                start_angle_deg: 0.0,
                end_angle_deg: 180.0,
            });
            entities.push(gdt_line(
                [cx - r * 0.9, cy - r * 0.35],
                [cx + r * 0.9, cy - r * 0.35],
            ));
        }
    }
}
