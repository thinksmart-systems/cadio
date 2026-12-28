//! DXF R12 (`AC1009`) emitters for associative BOM callout balloons.

use super::{DxfEntity, LAYER_DIMENSIONS};

/// Emit one associative BOM callout balloon as continuous DXF R12 `LINE`, `CIRCLE`, and `TEXT`
/// entities on `LAYER_DIMENSIONS` in exact sheet millimetres.
pub(super) fn emit_bom_balloon_dxf(
    anchor_mm: [f64; 2],
    center_mm: [f64; 2],
    radius_mm: f64,
    item_number: u32,
    scale: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let r = radius_mm.max(1.0);
    let dx = anchor_mm[0] - center_mm[0];
    let dy = anchor_mm[1] - center_mm[1];
    let dist = dx.hypot(dy);
    if dist > r + 1e-6 {
        let rim = [center_mm[0] + dx / dist * r, center_mm[1] + dy / dist * r];
        entities.push(DxfEntity::Line {
            layer: LAYER_DIMENSIONS.to_owned(),
            start: [anchor_mm[0] * scale, anchor_mm[1] * scale],
            end: [rim[0] * scale, rim[1] * scale],
        });
    }

    entities.push(DxfEntity::Circle {
        layer: LAYER_DIMENSIONS.to_owned(),
        center: [center_mm[0] * scale, center_mm[1] * scale],
        radius: r * scale,
    });

    let label = item_number.to_string();
    let text_h = (r * 0.85).clamp(2.0, 4.0);
    let approx_w = (label.len() as f64) * text_h * 0.6;
    entities.push(DxfEntity::Text {
        layer: LAYER_DIMENSIONS.to_owned(),
        position: [
            (center_mm[0] - 0.5 * approx_w) * scale,
            (center_mm[1] - text_h * 0.45) * scale,
        ],
        height: text_h * scale,
        rotation_deg: 0.0,
        halign: 0,
        text: label,
    });
}
