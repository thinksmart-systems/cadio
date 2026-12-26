//! Layered 7-bit ASCII DXF R12 (`AC1009`) sheet metal flat-pattern writer.
//!
//! Emits fabrication-ready CNC/laser flat patterns separated into distinct DXF layers:
//! - `OUTER_CUT`: closed outer perimeter contour and interior cutouts
//! - `RELIEF_CUT`: explicit corner bend relief cutout contours
//! - `BEND_UP`: upward press-brake bend centerlines (`DASHED`)
//! - `BEND_DOWN`: downward press-brake bend centerlines (`CENTER`)
//! - `DIMENSIONS`: 7-bit ASCII bend angle / inside radius / direction callout annotations
//!
//! Validates contour closure, finiteness, and non-self-intersection in memory before writing
//! any bytes to disk so a refusal never produces a partial DXF file.

use std::collections::BTreeSet;
use std::path::Path;

use cadio_kernel::sheet_metal::{FlatPattern, FlatSegment};
use cadio_model::sheet_metal::BendDirection;
use cadio_model::{Turn, Unit};

use super::writer::normalize_deg;
use super::{
    DxfEntity, DxfError, LAYER_BEND_DOWN, LAYER_BEND_UP, LAYER_DIMENSIONS, LAYER_OUTER_CUT,
    LAYER_RELIEF_CUT, dxf_ascii_sanitize, mm_per,
};

/// Summary metadata produced alongside a rendered flat-pattern DXF R12 document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatPatternDxfOutput {
    /// Complete 7-bit ASCII DXF R12 (`AC1009`) text.
    pub text: String,
    /// Distinct layer names present on emitted entities, in deterministic order.
    pub layers: Vec<String>,
    /// Total entity count emitted into the DXF `ENTITIES` section.
    pub entity_count: usize,
}

/// Validate `flat` and render it as a 7-bit ASCII DXF R12 (`AC1009`) string.
pub fn dxf_flat_pattern_text(flat: &FlatPattern, unit: Unit) -> Result<String, DxfError> {
    dxf_flat_pattern_output(flat, unit).map(|out| out.text)
}

/// Validate `flat` and render both the DXF R12 text and its layer/entity inventory.
pub fn dxf_flat_pattern_output(
    flat: &FlatPattern,
    unit: Unit,
) -> Result<FlatPatternDxfOutput, DxfError> {
    validate_flat_pattern_for_dxf(flat)?;

    let inv_scale = 1.0 / mm_per(unit);
    let scale_pt = |p: [f64; 2]| [p[0] * inv_scale, p[1] * inv_scale];

    let mut entities: Vec<DxfEntity> = Vec::new();

    // 1. Closed outer perimeter on `OUTER_CUT`.
    for &seg in &flat.outer_contour {
        entities.push(flat_segment_to_dxf(seg, LAYER_OUTER_CUT, inv_scale));
    }

    // 2. Interior hole cutouts on `OUTER_CUT`.
    for hole in &flat.holes {
        for &seg in hole {
            entities.push(flat_segment_to_dxf(seg, LAYER_OUTER_CUT, inv_scale));
        }
    }

    // 3. Explicit corner relief contours on `RELIEF_CUT`.
    for relief in &flat.relief_contours {
        for &seg in &relief.segments {
            entities.push(flat_segment_to_dxf(seg, LAYER_RELIEF_CUT, inv_scale));
        }
    }

    // 4. Bend centerlines on `BEND_UP` / `BEND_DOWN` + callout text on `DIMENSIONS`.
    let span = flat.width_mm().max(flat.height_mm()).max(20.0);
    let text_height = (span * 0.025).clamp(1.8, 4.5) * inv_scale;
    for bend in &flat.bend_lines {
        let layer = match bend.direction {
            BendDirection::Up => LAYER_BEND_UP,
            BendDirection::Down => LAYER_BEND_DOWN,
        };
        let s = scale_pt(bend.start);
        let e = scale_pt(bend.end);
        entities.push(DxfEntity::Line {
            layer: layer.to_owned(),
            start: s,
            end: e,
        });
        let mid = [0.5 * (s[0] + e[0]), 0.5 * (s[1] + e[1])];
        let callout = format!(
            "{} {} {:.1} deg R{:.1}",
            bend.bend_id,
            bend.direction.label(),
            bend.angle_deg,
            bend.inside_radius_mm
        );
        entities.push(DxfEntity::Text {
            layer: LAYER_DIMENSIONS.to_owned(),
            position: mid,
            height: text_height,
            rotation_deg: 0.0,
            halign: 0,
            text: dxf_ascii_sanitize(&callout),
        });
    }

    let layers: Vec<String> = entities
        .iter()
        .map(|e| e.layer().to_owned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let entity_count = entities.len();
    let text = render_flat_pattern_dxf(unit, &entities);
    Ok(FlatPatternDxfOutput {
        text,
        layers,
        entity_count,
    })
}

/// Validate `flat` in memory and write a 7-bit ASCII DXF R12 (`AC1009`) file to `path`.
///
/// Refuses invalid, open, or self-intersecting contours without creating or modifying `path`.
pub fn write_dxf_flat_pattern(
    flat: &FlatPattern,
    unit: Unit,
    path: &Path,
) -> Result<FlatPatternDxfOutput, DxfError> {
    let output = dxf_flat_pattern_output(flat, unit)?;
    std::fs::write(path, &output.text)
        .map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))?;
    Ok(output)
}

fn validate_flat_pattern_for_dxf(flat: &FlatPattern) -> Result<(), DxfError> {
    if flat.outer_contour.len() < 3 {
        return Err(DxfError::InvalidProfile(
            "flat-pattern outer contour must contain at least 3 segments".to_owned(),
        ));
    }
    for (idx, seg) in flat.outer_contour.iter().enumerate() {
        check_segment_finite(*seg, "outer_contour", idx)?;
    }
    // Verify closed outer contour chain.
    for i in 0..flat.outer_contour.len() {
        let a = flat.outer_contour[i].end();
        let b = flat.outer_contour[(i + 1) % flat.outer_contour.len()].start();
        let gap = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        if !gap.is_finite() || gap > 1e-4 {
            return Err(DxfError::InvalidProfile(format!(
                "flat-pattern outer contour is open at segment {i} (gap = {gap:.6} mm)"
            )));
        }
    }
    // Verify non-self-intersection of outer contour before writing any file.
    let mut chords: Vec<([f64; 2], [f64; 2])> = Vec::new();
    for &seg in &flat.outer_contour {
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
            if segments_strictly_cross(chords[i].0, chords[i].1, chords[j].0, chords[j].1) {
                return Err(DxfError::InvalidProfile(
                    "flat-pattern outer contour self-intersects; refusing DXF export".to_owned(),
                ));
            }
        }
    }
    for (hi, hole) in flat.holes.iter().enumerate() {
        if hole.len() < 3 {
            return Err(DxfError::InvalidProfile(format!(
                "flat-pattern hole {hi} must contain at least 3 segments"
            )));
        }
        for (si, seg) in hole.iter().enumerate() {
            check_segment_finite(*seg, "hole", si)?;
        }
    }
    for (ri, relief) in flat.relief_contours.iter().enumerate() {
        for (si, seg) in relief.segments.iter().enumerate() {
            check_segment_finite(*seg, &format!("relief[{ri}]"), si)?;
        }
    }
    for bend in &flat.bend_lines {
        if !bend.start[0].is_finite()
            || !bend.start[1].is_finite()
            || !bend.end[0].is_finite()
            || !bend.end[1].is_finite()
            || !bend.angle_deg.is_finite()
            || !bend.inside_radius_mm.is_finite()
        {
            return Err(DxfError::InvalidProfile(format!(
                "bend `{}` contains non-finite coordinates",
                bend.bend_id
            )));
        }
    }
    Ok(())
}

fn check_segment_finite(seg: FlatSegment, label: &str, idx: usize) -> Result<(), DxfError> {
    match seg {
        FlatSegment::Line { from, to } => {
            if !from[0].is_finite()
                || !from[1].is_finite()
                || !to[0].is_finite()
                || !to[1].is_finite()
            {
                return Err(DxfError::InvalidProfile(format!(
                    "{label}[{idx}] contains non-finite coordinates"
                )));
            }
        }
        FlatSegment::Arc {
            centre,
            radius,
            from,
            to,
            ..
        } => {
            if !centre[0].is_finite()
                || !centre[1].is_finite()
                || !radius.is_finite()
                || radius <= 0.0
                || !from[0].is_finite()
                || !from[1].is_finite()
                || !to[0].is_finite()
                || !to[1].is_finite()
            {
                return Err(DxfError::InvalidProfile(format!(
                    "{label}[{idx}] arc contains non-finite or non-positive radius"
                )));
            }
        }
    }
    Ok(())
}

fn flat_segment_to_dxf(seg: FlatSegment, layer: &str, scale: f64) -> DxfEntity {
    match seg {
        FlatSegment::Line { from, to } => DxfEntity::Line {
            layer: layer.to_owned(),
            start: [from[0] * scale, from[1] * scale],
            end: [to[0] * scale, to[1] * scale],
        },
        FlatSegment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            let a_from = (from[1] - centre[1]).atan2(from[0] - centre[0]);
            let a_to = (to[1] - centre[1]).atan2(to[0] - centre[0]);
            // DXF ARC always sweeps CCW from start_angle_deg to end_angle_deg.
            let (s_rad, e_rad) = match turn {
                Turn::Ccw => (a_from, a_to),
                Turn::Cw => (a_to, a_from),
            };
            DxfEntity::Arc {
                layer: layer.to_owned(),
                center: [centre[0] * scale, centre[1] * scale],
                radius: radius * scale,
                start_angle_deg: normalize_deg(s_rad.to_degrees()),
                end_angle_deg: normalize_deg(e_rad.to_degrees()),
            }
        }
    }
}

fn segments_strictly_cross(a0: [f64; 2], a1: [f64; 2], b0: [f64; 2], b1: [f64; 2]) -> bool {
    let eps = 1e-6;
    let orient = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let d1 = orient(a0, a1, b0);
    let d2 = orient(a0, a1, b1);
    let d3 = orient(b0, b1, a0);
    let d4 = orient(b0, b1, a1);
    ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps))
        && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps))
}

fn insunits_code(unit: Unit) -> i32 {
    match unit {
        Unit::Inch => 1,
        Unit::Millimetre => 4,
        Unit::Centimetre => 5,
        Unit::Metre => 6,
    }
}

fn fmt_num(v: f64) -> String {
    let clean = if v.abs() < 1e-12 { 0.0 } else { v };
    format!("{clean}")
}

fn render_flat_pattern_dxf(unit: Unit, entities: &[DxfEntity]) -> String {
    let mut out = String::with_capacity(1024 + entities.len() * 96);
    let mut pair = |code: i32, value: &str| {
        out.push_str(&format!("{code}\n{value}\n"));
    };

    // HEADER
    pair(0, "SECTION");
    pair(2, "HEADER");
    pair(9, "$ACADVER");
    pair(1, "AC1009");
    pair(9, "$INSUNITS");
    pair(70, &insunits_code(unit).to_string());
    pair(0, "ENDSEC");

    // TABLES
    pair(0, "SECTION");
    pair(2, "TABLES");

    // LTYPE table
    pair(0, "TABLE");
    pair(2, "LTYPE");
    pair(70, "3");
    pair(0, "LTYPE");
    pair(2, "CONTINUOUS");
    pair(70, "0");
    pair(3, "Solid line");
    pair(72, "65");
    pair(73, "0");
    pair(40, "0.0");
    pair(0, "LTYPE");
    pair(2, "DASHED");
    pair(70, "0");
    pair(3, "Dashed __ __ __");
    pair(72, "65");
    pair(73, "2");
    pair(40, "5.0");
    pair(49, "3.0");
    pair(49, "-2.0");
    pair(0, "LTYPE");
    pair(2, "CENTER");
    pair(70, "0");
    pair(3, "Center ____ _ ____ _");
    pair(72, "65");
    pair(73, "4");
    pair(40, "14.0");
    pair(49, "8.0");
    pair(49, "-2.0");
    pair(49, "2.0");
    pair(49, "-2.0");
    pair(0, "ENDTAB");

    // LAYER table — always declare all five sheet metal fabrication layers.
    let layer_records = [
        (LAYER_OUTER_CUT, "7", "CONTINUOUS"),
        (LAYER_RELIEF_CUT, "6", "CONTINUOUS"),
        (LAYER_BEND_UP, "3", "DASHED"),
        (LAYER_BEND_DOWN, "1", "CENTER"),
        (LAYER_DIMENSIONS, "5", "CONTINUOUS"),
    ];
    pair(0, "TABLE");
    pair(2, "LAYER");
    pair(70, &layer_records.len().to_string());
    for (name, color, ltype) in layer_records {
        pair(0, "LAYER");
        pair(2, name);
        pair(70, "0");
        pair(62, color);
        pair(6, ltype);
    }
    pair(0, "ENDTAB");
    pair(0, "ENDSEC");

    // ENTITIES
    pair(0, "SECTION");
    pair(2, "ENTITIES");
    for entity in entities {
        match entity {
            DxfEntity::Line { layer, start, end } => {
                pair(0, "LINE");
                pair(8, layer);
                pair(10, &fmt_num(start[0]));
                pair(20, &fmt_num(start[1]));
                pair(30, "0.0");
                pair(11, &fmt_num(end[0]));
                pair(21, &fmt_num(end[1]));
                pair(31, "0.0");
            }
            DxfEntity::Arc {
                layer,
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
            } => {
                pair(0, "ARC");
                pair(8, layer);
                pair(10, &fmt_num(center[0]));
                pair(20, &fmt_num(center[1]));
                pair(30, "0.0");
                pair(40, &fmt_num(*radius));
                pair(50, &fmt_num(*start_angle_deg));
                pair(51, &fmt_num(*end_angle_deg));
            }
            DxfEntity::Circle {
                layer,
                center,
                radius,
            } => {
                pair(0, "CIRCLE");
                pair(8, layer);
                pair(10, &fmt_num(center[0]));
                pair(20, &fmt_num(center[1]));
                pair(30, "0.0");
                pair(40, &fmt_num(*radius));
            }
            DxfEntity::Text {
                layer,
                position,
                height,
                rotation_deg,
                halign,
                text,
            } => {
                pair(0, "TEXT");
                pair(8, layer);
                pair(10, &fmt_num(position[0]));
                pair(20, &fmt_num(position[1]));
                pair(30, "0.0");
                pair(40, &fmt_num(*height));
                if rotation_deg.is_finite() && rotation_deg.abs() > 1e-6 {
                    pair(50, &fmt_num(*rotation_deg));
                }
                if *halign != 0 {
                    pair(72, &halign.to_string());
                    pair(11, &fmt_num(position[0]));
                    pair(21, &fmt_num(position[1]));
                }
                pair(1, &dxf_ascii_sanitize(text));
            }
            DxfEntity::LwPolyline { .. } | DxfEntity::Polyline { .. } => {}
        }
    }
    pair(0, "ENDSEC");
    pair(0, "EOF");
    out
}
