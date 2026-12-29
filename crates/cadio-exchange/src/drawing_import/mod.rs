//! Pure-Rust 2D Engineering Drawing Import (`DXF R12 AC1009`, `DXF R2010 AC1024`, and `SVG 1.1`).
//!
//! Loads existing 2D engineering drawings into a neutral Cadio [`DrawingSheet`], preserving
//! layers, linetypes, 2D entities, dimensions, callouts, and title-block metadata while
//! emitting a deterministic [`DrawingImportReport`] accounting for every preserved,
//! approximated, and unmapped entity. Proprietary `.dwg` files are refused upfront by name.

mod dxf_helpers;
pub mod dxf_sheet;
#[cfg(test)]
mod dxf_tests;
pub mod svg_sheet;
mod svg_style;
#[cfg(test)]
mod svg_tests;
mod svg_transform;
mod title_block;

use std::path::Path;

use cadio_model::drawing::LinetypeSemantic;
use cadio_model::{DrawingImportError, DrawingImportReport, DrawingSheet, Unit};

pub use dxf_sheet::import_dxf_drawing_str;
pub use svg_sheet::import_svg_drawing_str;

/// Default chord tolerance in millimetres when tessellating cubic splines / Bézier curves
/// into 2D sheet polylines.
pub const DEFAULT_DRAWING_CHORD_TOLERANCE_MM: f64 = 0.05;

/// Import an existing 2D engineering drawing (`.dxf` or `.svg`) from `path` into a neutral
/// Cadio [`DrawingSheet`] alongside a deterministic [`DrawingImportReport`].
///
/// Refuses proprietary `.dwg` files (by extension or binary `AC10xx` header) upfront with
/// `DrawingImportError::UnsupportedFormat("DWG")`.
pub fn import_drawing(
    path: &Path,
    target_unit: Unit,
    chord_tolerance_mm: Option<f64>,
) -> Result<(DrawingSheet, DrawingImportReport), DrawingImportError> {
    if path.as_os_str().is_empty() {
        return Err(DrawingImportError::Io(
            "drawing import path must not be empty".to_owned(),
        ));
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "dwg" {
        return Err(DrawingImportError::UnsupportedFormat("DWG".to_owned()));
    }
    let bytes = std::fs::read(path)
        .map_err(|err| DrawingImportError::Io(format!("{}: {err}", path.display())))?;
    import_drawing_bytes(&bytes, Some(&ext), target_unit, chord_tolerance_mm)
}

/// Import an existing 2D engineering drawing from raw bytes and an optional file extension hint.
pub fn import_drawing_bytes(
    bytes: &[u8],
    extension_hint: Option<&str>,
    target_unit: Unit,
    chord_tolerance_mm: Option<f64>,
) -> Result<(DrawingSheet, DrawingImportReport), DrawingImportError> {
    let chord_tol = validate_chord_tol(chord_tolerance_mm)?;
    if let Some(ext) = extension_hint {
        let lower = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if lower == "dwg" {
            return Err(DrawingImportError::UnsupportedFormat("DWG".to_owned()));
        }
    }
    if looks_like_binary_dwg(bytes) {
        return Err(DrawingImportError::UnsupportedFormat("DWG".to_owned()));
    }

    let text = std::str::from_utf8(bytes).map_err(|_| DrawingImportError::Malformed {
        line: 1,
        what: "2D drawing file is not valid UTF-8/ASCII text".to_owned(),
    })?;

    let ext_lower = extension_hint.map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase());
    match ext_lower.as_deref() {
        Some("dxf") => import_dxf_drawing_str(text, target_unit, Some(chord_tol)),
        Some("svg") => import_svg_drawing_str(text, target_unit, Some(chord_tol)),
        Some(other) if !other.is_empty() => Err(DrawingImportError::UnsupportedFormat(
            other.to_ascii_uppercase(),
        )),
        _ => {
            let trimmed = text.trim_start();
            if trimmed.starts_with('<') {
                import_svg_drawing_str(text, target_unit, Some(chord_tol))
            } else {
                import_dxf_drawing_str(text, target_unit, Some(chord_tol))
            }
        }
    }
}

pub(crate) fn validate_chord_tol(
    chord_tolerance_mm: Option<f64>,
) -> Result<f64, DrawingImportError> {
    let tol = chord_tolerance_mm.unwrap_or(DEFAULT_DRAWING_CHORD_TOLERANCE_MM);
    if !tol.is_finite() || tol <= 0.0 {
        return Err(DrawingImportError::InvalidSheet(format!(
            "drawing import chord tolerance must be finite and positive, got {tol}"
        )));
    }
    Ok(tol)
}

fn looks_like_binary_dwg(bytes: &[u8]) -> bool {
    if bytes.len() >= 6
        && &bytes[0..4] == b"AC10"
        && bytes[4].is_ascii_digit()
        && bytes[5].is_ascii_digit()
    {
        // ASCII DXF starts with group code "0" / whitespace, whereas binary DWG starts directly with "AC10xx".
        return true;
    }
    false
}

/// Classify a DXF/SVG linetype name or stroke pattern into Cadio's [`LinetypeSemantic`].
pub(crate) fn classify_linetype(
    layer_name: &str,
    ltype_name: &str,
    dash_pattern: Option<&str>,
) -> LinetypeSemantic {
    let lt = ltype_name.trim().to_ascii_uppercase();
    let ly = layer_name.trim().to_ascii_uppercase();

    if ly.contains("DIM") {
        return LinetypeSemantic::Dimension;
    }
    if ly.contains("HATCH") {
        return LinetypeSemantic::Hatch;
    }
    if ly.contains("CALLOUT") || ly.contains("BALLOON") || ly.contains("LEADER") {
        return LinetypeSemantic::Callout;
    }
    if lt.contains("CENTER")
        || lt.contains("CENTRE")
        || lt.contains("DASHDOT")
        || lt.contains("PHANTOM")
    {
        return LinetypeSemantic::Centerline;
    }
    if lt.contains("HIDDEN") || lt.contains("DASH") {
        return LinetypeSemantic::HiddenDashed;
    }
    if let Some(dash) = dash_pattern {
        let nums: Vec<f64> = dash
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        if nums.len() >= 4 {
            return LinetypeSemantic::Centerline;
        }
        if nums.len() >= 2 {
            return LinetypeSemantic::HiddenDashed;
        }
        return LinetypeSemantic::VisibleThick;
    }
    if lt == "CONTINUOUS" || lt == "SOLID" || lt == "BYBLOCK" {
        return LinetypeSemantic::VisibleThick;
    }
    if ly.contains("CENTER") {
        return LinetypeSemantic::Centerline;
    }
    if ly.contains("HIDDEN") {
        return LinetypeSemantic::HiddenDashed;
    }
    LinetypeSemantic::VisibleThick
}

/// Choose a standard [`cadio_model::SheetSize`] matching `[w, h]` in mm (or `Custom`).
pub(crate) fn sheet_size_from_extents(width_mm: f64, height_mm: f64) -> cadio_model::SheetSize {
    let w = width_mm.max(10.0);
    let h = height_mm.max(10.0);
    for (std_size, [sw, sh]) in [
        (cadio_model::SheetSize::A4, [297.0, 210.0]),
        (cadio_model::SheetSize::A3, [420.0, 297.0]),
        (cadio_model::SheetSize::A2, [594.0, 420.0]),
    ] {
        if (w - sw).abs() <= 1.5 && (h - sh).abs() <= 1.5 {
            return std_size;
        }
    }
    cadio_model::SheetSize::Custom {
        width_mm: w,
        height_mm: h,
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests fail fast"
)]
mod tests {
    use super::import_svg_drawing_str;
    use cadio_model::Unit;

    #[test]
    fn svg_clip_path_and_mask_are_reported_unmapped_and_skipped_without_unclipped_geometry() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <defs>
    <clipPath id="c1"><rect x="0" y="0" width="50" height="50"/></clipPath>
    <mask id="m1"><rect x="0" y="0" width="50" height="50"/></mask>
  </defs>
  <g id="KEPT" stroke="black">
    <line x1="0" y1="0" x2="40" y2="0" clip-path="none" style="mask: none"/>
    <line x1="0" y1="10" x2="40" y2="10" clip-path="url(#c1)" style="clip-path: none"/>
    <rect x="0" y="0" width="80" height="80" clip-path="url(#c1)"/>
    <circle cx="50" cy="50" r="20" style="mask: url(#m1) !important; mask: none"/>
    <text x="10" y="20" clip-path="url(#c1)">CLIPPED_LABEL</text>
  </g>
  <g id="CLIPPED_GROUP" style="clip-path: url(#c1)">
    <line x1="0" y1="20" x2="90" y2="20"/>
    <circle cx="30" cy="30" r="10"/>
  </g>
  <g id="MASKED_GROUP" mask="url(#m1)">
    <rect x="5" y="5" width="30" height="30"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("valid SVG with kept and clipped elements");
        let imported = sheet.imported.as_ref().expect("imported SVG content");

        // Only the two unclipped lines (`clip-path="none"` and CSS `clip-path: none` override)
        // are emitted and counted as preserved.
        assert_eq!(imported.entities.len(), 2);
        assert!(imported.texts.is_empty());
        assert_eq!(report.preserved_counts.get("line").copied(), Some(2));
        assert!(!report.preserved_counts.contains_key("rect"));
        assert!(!report.preserved_counts.contains_key("circle"));
        assert!(!report.preserved_counts.contains_key("text"));

        // Every clipped/masked element and container is explicitly reported unmapped.
        assert_eq!(report.unmapped_entities.len(), 5);
        let kinds: Vec<&str> = report
            .unmapped_entities
            .iter()
            .map(|u| u.entity_type.as_str())
            .collect();
        assert_eq!(kinds, vec!["<rect>", "<circle>", "<text>", "<g>", "<g>"]);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.reason.contains("clip-path") || u.reason.contains("mask"))
        );
        assert_eq!(report.unmapped_entities[3].layer, "CLIPPED_GROUP");
        assert_eq!(report.unmapped_entities[4].layer, "MASKED_GROUP");
        assert!(!imported.layers.contains_key("CLIPPED_GROUP"));
        assert!(!imported.layers.contains_key("MASKED_GROUP"));
    }

    #[test]
    fn svg_positioned_tspan_emits_separate_notes_and_reports_unresolvable_offsets() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20" font-size="4">
      <tspan x="10" y="20">DRILL</tspan>
      <tspan x="10" dy="6">Ø10 THRU</tspan>
      <tspan x="10" dy="1.5em">2 PLACES</tspan>
    </text>
    <text x="10" y="50" font-size="4">NOTE <tspan font-weight="bold">A</tspan></text>
    <text x="10" y="70" font-size="4">PREFIX<tspan dx="5">SHIFTED</tspan><tspan x="10 20">LIST</tspan></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("valid SVG with positioned and unpositioned tspans");
        let imported = sheet.imported.as_ref().expect("imported content");

        // Multi-line positioned tspans produce distinct notes at their resolved Y-up mm positions,
        // unpositioned inline tspan concatenates cleanly, and unresolvable tspans are reported.
        assert_eq!(imported.texts.len(), 5);
        assert_eq!(imported.texts[0].text, "DRILL");
        assert!((imported.texts[0].position_mm[0] - 10.0).abs() < 1e-6);
        assert!((imported.texts[0].position_mm[1] - 80.0).abs() < 1e-6);

        assert_eq!(imported.texts[1].text, "Ø10 THRU");
        assert!((imported.texts[1].position_mm[0] - 10.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[1] - 74.0).abs() < 1e-6);

        assert_eq!(imported.texts[2].text, "2 PLACES");
        assert!((imported.texts[2].position_mm[0] - 10.0).abs() < 1e-6);
        assert!((imported.texts[2].position_mm[1] - 68.0).abs() < 1e-6);

        assert_eq!(imported.texts[3].text, "NOTE A");
        assert_eq!(imported.texts[4].text, "PREFIX");

        assert_eq!(report.unmapped_entities.len(), 2);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<tspan>")
        );
    }

    #[test]
    fn svg_unpositioned_hidden_tspan_does_not_leak_into_visible_parent_text() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20">DRILL<tspan display="none"> DO NOT USE</tspan></text>
    <text x="10" y="30">REAM<tspan style="display: none"> SECRET</tspan> H7</text>
    <text x="10" y="40">BORE<tspan visibility="hidden"><tspan visibility="visible"> Ø12</tspan></tspan></text>
    <text x="10" y="50">TAP<tspan display="none"> NO<tspan visibility="visible"> STILL NO</tspan></tspan></text>
  </g>
</svg>"##;

        let (sheet, _report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("valid SVG with hidden tspans");
        let imported = sheet.imported.as_ref().expect("imported content");
        let texts: Vec<&str> = imported.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, vec!["DRILL", "REAM H7", "BORE Ø12", "TAP"]);
        assert!(imported.texts.iter().all(|t| t.visible));
    }

    #[test]
    fn svg_style_blocks_and_filter_attributes_are_explicitly_reported_unmapped() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <style>.hidden { display: none; }</style>
  <defs>
    <style>.muted { visibility: hidden; }</style>
    <filter id="f1"><feGaussianBlur stdDeviation="2"/></filter>
  </defs>
  <g id="OUTLINE" stroke="black">
    <line x1="0" y1="0" x2="50" y2="0" filter="none"/>
    <rect x="0" y="0" width="20" height="20" filter="url(#f1)"/>
    <circle cx="20" cy="20" r="5" style="filter: blur(2px)"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("valid SVG with style blocks and filter attributes");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.entities.len(), 1);
        assert_eq!(report.preserved_counts.get("line").copied(), Some(1));
        assert!(!report.preserved_counts.contains_key("rect"));
        assert!(!report.preserved_counts.contains_key("circle"));

        let kinds: Vec<&str> = report
            .unmapped_entities
            .iter()
            .map(|u| u.entity_type.as_str())
            .collect();
        assert_eq!(kinds, vec!["<style>", "<style>", "<rect>", "<circle>"]);
        assert!(report.unmapped_entities[2].reason.contains("filter"));
        assert!(report.unmapped_entities[3].reason.contains("filter"));
    }

    #[test]
    fn svg_xml_numeric_character_references_decode_in_single_pass() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES" data-title="&#216;10 SHAFT &amp;#216;">
    <text x="10" y="20">&#216;10 &#177;0.1</text>
    <text x="10" y="30">&#xD8;12 &#xB1;0.05 &amp;#216;</text>
  </g>
</svg>"##;

        let (sheet, _report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with decimal and hex XML character references");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 2);
        assert_eq!(imported.texts[0].text, "Ø10 ±0.1");
        assert_eq!(imported.texts[1].text, "Ø12 ±0.05 &#216;");
        assert_eq!(
            imported.title_block.title.as_deref(),
            Some("Ø10 SHAFT &#216;")
        );
    }

    #[test]
    fn dxf_disconnected_c_minus_1_spline_reports_unmapped_without_bridging() {
        use super::import_dxf_drawing_str;

        let dxf = "\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\nOUTLINE\n10\n0.0\n20\n0.0\n11\n20.0\n21\n0.0\n\
0\nSPLINE\n8\nCURVE\n70\n8\n71\n1\n72\n6\n73\n4\n74\n0\n\
40\n0.0\n40\n0.0\n40\n0.5\n40\n0.5\n40\n1.0\n40\n1.0\n\
10\n0.0\n20\n0.0\n10\n1.0\n20\n0.0\n10\n10.0\n20\n10.0\n10\n11.0\n20\n10.0\n\
0\nENDSEC\n0\nEOF\n";

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, Some(0.01))
            .expect("DXF with valid line and disconnected spline");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(
            imported.entities.len(),
            1,
            "disconnected spline must not emit a fabricated bridge polyline"
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "SPLINE"),
            "disconnected C^-1 spline must be reported unmapped: {:?}",
            report.unmapped_entities
        );
    }

    #[test]
    fn svg_dim_callout_labels_avoid_synthetic_leaders_and_inherit_group_font_size() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 100 100" style="font-size: 6">
  <g id="dimensions" stroke="black">
    <line x1="10" y1="20" x2="50" y2="20"/>
    <text x="30" y="18">40.00</text>
  </g>
  <g id="CALLOUTS" font-size="10">
    <text x="15" y="40">DRILL</text>
  </g>
  <g id="NOTES" font-size="1.5em">
    <text x="10" y="70">SCALED</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with dimensions, callouts, and inherited font-size");
        // No synthetic [x + 6, y + 4] LeaderNote annotations fabricated on import.
        assert!(
            sheet.annotations.values().flatten().next().is_none(),
            "SVG dimension/callout text must not fabricate synthetic LeaderNote stems"
        );
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.dimensions.len(), 1);
        assert_eq!(imported.callouts.len(), 1);
        assert_eq!(imported.texts.len(), 3);
        assert_eq!(report.preserved_counts.get("dimension_text"), Some(&1));
        assert_eq!(report.preserved_counts.get("callout_text"), Some(&1));

        // 200mm / 100 viewBox = 2.0 mm/user scale:
        // 1. `<g id="dimensions">` inherits root `style="font-size: 6"` -> 6 * 2 = 12 mm at exact [60, 164].
        assert_eq!(imported.texts[0].text, "40.00");
        assert!((imported.texts[0].position_mm[0] - 60.0).abs() < 1e-6);
        assert!((imported.texts[0].position_mm[1] - 164.0).abs() < 1e-6);
        assert!((imported.texts[0].height_mm - 12.0).abs() < 1e-6);

        // 2. `<g id="CALLOUTS" font-size="10">` -> 10 * 2 = 20 mm at exact [30, 120].
        assert_eq!(imported.texts[1].text, "DRILL");
        assert!((imported.texts[1].position_mm[0] - 30.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[1] - 120.0).abs() < 1e-6);
        assert!((imported.texts[1].height_mm - 20.0).abs() < 1e-6);

        // 3. `<g id="NOTES" font-size="1.5em">` inherits root 6 * 1.5 = 9 user units -> 9 * 2 = 18 mm.
        assert_eq!(imported.texts[2].text, "SCALED");
        assert!((imported.texts[2].height_mm - 18.0).abs() < 1e-6);
    }

    #[test]
    fn svg_text_anchor_inherits_and_round_trips_through_svg_dxf_and_pdf() {
        use cadio_kernel::hlr::{ResolvedAnnotation, ResolvedSheet, ResolvedView, TitleBlock};
        use cadio_model::drawing::{AnnotationGeometry, LinetypeSemantic, ToleranceSpec};

        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100" text-anchor="middle">
  <g id="NOTES">
    <text x="50" y="20">CENTER</text>
  </g>
  <g id="ALIGNED" style="text-anchor: end">
    <text x="80" y="40">RIGHT<tspan x="85" y="50">SPAN</tspan></text>
    <text x="10" y="60" text-anchor="start">LEFT</text>
  </g>
</svg>"##;

        let (sheet, _report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with inherited and overridden text-anchor");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 4);
        assert_eq!(imported.texts[0].text, "CENTER");
        assert_eq!(imported.texts[0].text_anchor.as_deref(), Some("middle"));
        assert_eq!(imported.texts[1].text, "RIGHT");
        assert_eq!(imported.texts[1].text_anchor.as_deref(), Some("end"));
        assert_eq!(imported.texts[2].text, "SPAN");
        assert_eq!(imported.texts[2].text_anchor.as_deref(), Some("end"));
        assert_eq!(imported.texts[3].text, "LEFT");
        assert_eq!(imported.texts[3].text_anchor, None);

        let annotations: Vec<ResolvedAnnotation> = imported
            .texts
            .iter()
            .map(|note| ResolvedAnnotation {
                geometry: AnnotationGeometry::LeaderNote {
                    anchor_mm: note.position_mm,
                    knee_mm: note.position_mm,
                    text: note.text.clone(),
                },
                tolerance: ToleranceSpec::None,
                datums: Vec::new(),
                linetype: LinetypeSemantic::Dimension,
                label_override: None,
                text_height_mm: Some(note.height_mm),
                text_rotation_deg: Some(note.rotation_deg),
                text_anchor: note.text_anchor.clone(),
            })
            .collect();
        let resolved = ResolvedSheet {
            size_mm: [100.0, 100.0],
            title_block: TitleBlock::default(),
            views: vec![ResolvedView {
                name: "imported".to_owned(),
                label: "IMPORTED".to_owned(),
                bounds_mm: ([0.0, 0.0], [100.0, 100.0]),
                curves: Vec::new(),
                callouts: Vec::new(),
                annotations,
            }],
        };

        // SVG round-trip preserves text-anchor attributes.
        let svg_out = crate::svg::svg_resolved_sheet(&resolved).expect("SVG export");
        assert!(svg_out.contains("text-anchor=\"middle\""));
        assert!(svg_out.contains("text-anchor=\"end\""));
        let (re_svg, _) =
            import_svg_drawing_str(&svg_out, Unit::Millimetre, None).expect("re-import SVG");
        let re_svg_texts = &re_svg.imported.as_ref().expect("re-imported SVG").texts;
        assert!(
            re_svg_texts
                .iter()
                .any(|t| t.text == "CENTER" && t.text_anchor.as_deref() == Some("middle"))
        );
        assert!(
            re_svg_texts
                .iter()
                .any(|t| t.text == "RIGHT" && t.text_anchor.as_deref() == Some("end"))
        );

        // DXF round-trip preserves group 72 alignment + alignment point (11/21).
        let dxf_out = crate::dxf::dxf_resolved_sheet_text(&resolved).expect("DXF export");
        let dxf_drawing = crate::dxf::read_dxf_str(&dxf_out).expect("read exported DXF");
        assert!(dxf_drawing.entities.iter().any(|e| matches!(
            e,
            crate::dxf::DxfEntity::Text { text, halign: 1, position, .. }
                if text == "CENTER" && (position[0] - 50.0).abs() < 1e-3
        )));
        assert!(dxf_drawing.entities.iter().any(|e| matches!(
            e,
            crate::dxf::DxfEntity::Text { text, halign: 2, position, .. }
                if text == "RIGHT" && (position[0] - 80.0).abs() < 1e-3
        )));
        let (re_dxf, _) =
            super::import_dxf_drawing_str(&dxf_out, Unit::Millimetre, None).expect("re-import DXF");
        let re_dxf_texts = &re_dxf.imported.as_ref().expect("re-imported DXF").texts;
        assert!(
            re_dxf_texts
                .iter()
                .any(|t| t.text == "CENTER" && t.text_anchor.as_deref() == Some("middle"))
        );
        assert!(
            re_dxf_texts
                .iter()
                .any(|t| t.text == "RIGHT" && t.text_anchor.as_deref() == Some("end"))
        );

        // PDF export renders valid bytes and shifts middle/end anchors left of the nominal X.
        let pdf_bytes = crate::pdf::pdf_resolved_sheet_bytes(&resolved).expect("PDF export");
        let pdf_text = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_text.starts_with("%PDF-1.4"));
        assert!(pdf_text.contains("(CENTER) Tj"));
        assert!(pdf_text.contains("(RIGHT) Tj"));
        assert!(pdf_text.contains("(LEFT) Tj"));
    }

    #[test]
    fn svg_cdata_preserves_literal_text_without_entity_unescaping_and_rejects_unterminated() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <title><![CDATA[PLATE &lt;A&gt;]]></title>
  <style><![CDATA[.hid { display: none; } /* a > b */]]></style>
  <g id="NOTES">
    <text x="10" y="20">DRILL &#216;10 <![CDATA[THRU &amp; <RAW>]]></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with XML CDATA sections");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 1);
        assert_eq!(imported.texts[0].text, "DRILL Ø10 THRU &amp; <RAW>");
        assert_eq!(
            imported.title_block.title.as_deref(),
            Some("PLATE &lt;A&gt;")
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "<style>"),
            "style block with CDATA must still be reported unmapped"
        );

        let unterminated = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm">
  <text x="10" y="20"><![CDATA[unterminated</text>
</svg>"##;
        let err = import_svg_drawing_str(unterminated, Unit::Millimetre, None)
            .expect_err("unterminated CDATA must return Malformed");
        assert!(
            matches!(err, cadio_model::DrawingImportError::Malformed { ref what, .. } if what.contains("CDATA")),
            "expected Malformed CDATA error, got {err:?}"
        );
    }

    #[test]
    fn svg_trailing_text_after_positioned_tspan_reports_unmapped_without_merging() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20">A<tspan x="30">B</tspan>C</text>
    <text x="10" y="40">X<tspan x="30">Y</tspan>   <tspan x="60">Z</tspan></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with trailing text after positioned tspan");
        let imported = sheet.imported.as_ref().expect("imported content");
        let labels: Vec<&str> = imported.texts.iter().map(|t| t.text.as_str()).collect();
        // `A` at x=10, `B` at x=30, `X` at x=10, `Y` at x=30, `Z` at x=60; trailing `C` is NOT merged into `A`.
        assert_eq!(labels, vec!["A", "B", "X", "Y", "Z"]);
        assert!((imported.texts[0].position_mm[0] - 10.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[0] - 30.0).abs() < 1e-6);
        assert!((imported.texts[4].position_mm[0] - 60.0).abs() < 1e-6);

        assert_eq!(
            report.unmapped_entities.len(),
            1,
            "only trailing non-whitespace text `C` should be reported unmapped, not whitespace between positioned spans: {:?}",
            report.unmapped_entities
        );
        assert_eq!(report.unmapped_entities[0].entity_type, "<text>");
        assert!(
            report.unmapped_entities[0]
                .reason
                .contains("positioned <tspan>"),
            "unexpected reason: {}",
            report.unmapped_entities[0].reason
        );
    }

    #[test]
    fn svg_unpositioned_tspan_preserves_font_size_anchor_and_visible_override_or_reports_unmapped()
    {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20" font-size="10"><tspan font-size="5" text-anchor="middle">DRILL</tspan></text>
    <text x="10" y="40" visibility="hidden"><tspan visibility="visible">SHOWN</tspan></text>
    <text x="10" y="60" font-size="10">PREFIX <tspan font-size="5">SMALL</tspan></text>
    <text x="10" y="80" font-size="10"><tspan font-size="5">HEAD</tspan> TAIL</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with unpositioned styled/visible-override tspans");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 4);

        // 1. `<tspan font-size="5" text-anchor="middle">` overrides parent font-size=10.
        assert_eq!(imported.texts[0].text, "DRILL");
        assert!((imported.texts[0].height_mm - 5.0).abs() < 1e-6);
        assert_eq!(imported.texts[0].text_anchor.as_deref(), Some("middle"));
        assert!(imported.texts[0].visible);

        // 2. `<text visibility="hidden"><tspan visibility="visible">SHOWN</tspan></text>` stays visible.
        assert_eq!(imported.texts[1].text, "SHOWN");
        assert!(imported.texts[1].visible);

        // 3. `PREFIX <tspan font-size="5">SMALL</tspan>` keeps `PREFIX` at 10mm and reports `<tspan>` unmapped.
        assert_eq!(imported.texts[2].text, "PREFIX");
        assert!((imported.texts[2].height_mm - 10.0).abs() < 1e-6);

        // 4. `<tspan font-size="5">HEAD</tspan> TAIL` emits `HEAD` at 5mm and reports trailing `TAIL` unmapped.
        assert_eq!(imported.texts[3].text, "HEAD");
        assert!((imported.texts[3].height_mm - 5.0).abs() < 1e-6);

        assert_eq!(
            report.unmapped_entities.len(),
            2,
            "expected unmapped `<tspan>` after `PREFIX` and trailing `<text>` after `HEAD`: {:?}",
            report.unmapped_entities
        );
        assert_eq!(report.unmapped_entities[0].entity_type, "<tspan>");
        assert_eq!(report.unmapped_entities[1].entity_type, "<text>");
    }

    #[test]
    fn svg_text_applies_dx_dy_offsets_and_reports_unmapped_coord_lists_and_rotate() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20" dx="5" dy="3">DRILL</text>
    <text x="10" y="40" font-size="4" dx="1.5em" dy="-0.5em">EM_SHIFT</text>
    <text x="10 20" y="60">LIST_X</text>
    <text x="10" y="80" rotate="15">GLYPH_ROT</text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with text dx/dy offsets and unsupported coord list / rotate");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 2);

        // 1. x=10+5=15, y=20+3=23 -> Y-up sheet [15, 77].
        assert_eq!(imported.texts[0].text, "DRILL");
        assert!((imported.texts[0].position_mm[0] - 15.0).abs() < 1e-6);
        assert!((imported.texts[0].position_mm[1] - 77.0).abs() < 1e-6);

        // 2. x=10 + 1.5*4 = 16, y=40 - 0.5*4 = 38 -> Y-up sheet [16, 62].
        assert_eq!(imported.texts[1].text, "EM_SHIFT");
        assert!((imported.texts[1].position_mm[0] - 16.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[1] - 62.0).abs() < 1e-6);

        // 3 & 4. Multi-value x list and per-glyph rotate attribute are reported unmapped and skipped.
        assert_eq!(report.unmapped_entities.len(), 2);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<text>")
        );
        assert!(report.unmapped_entities[0].reason.contains("list"));
        assert!(report.unmapped_entities[1].reason.contains("rotate"));
    }

    #[test]
    fn dxf_mtext_splits_paragraph_breaks_along_rotated_baseline_normal() {
        use std::f64::consts::FRAC_PI_2;

        use super::import_dxf_drawing_str;

        let dxf = format!(
            "\
0\nSECTION\n2\nENTITIES\n\
0\nMTEXT\n8\nNOTES\n10\n20.0\n20\n50.0\n40\n3.0\n44\n1.0\n50\n0.0\n1\nDRILL\\P%%c10 THRU\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n10.0\n40\n3.0\n50\n{FRAC_PI_2}\n1\nRAD1\\PRAD2\n\
0\nMTEXT\n8\nNOTES\n10\n30.0\n20\n10.0\n40\n3.0\n50\n0.0\n11\n0.0\n21\n1.0\n31\n0.0\n1\nDIR1\\PDIR2\n\
0\nMTEXT\n8\nNOTES\n10\n50.0\n20\n10.0\n40\n3.0\n11\n0.0\n21\n1.0\n31\n0.0\n50\n0.0\n1\nOVERRIDE\n\
0\nMTEXT\n8\nNOTES\n10\n70.0\n20\n10.0\n40\n3.0\n11\n0.0\n21\n0.0\n31\n1.0\n1\nOUT_OF_PLANE\n\
0\nENDSEC\n0\nEOF\n"
        );

        let (sheet, report) = import_dxf_drawing_str(&dxf, Unit::Millimetre, None)
            .expect("DXF with radian/direction/precedence/3D MTEXT orientations");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(report.preserved_counts.get("MTEXT"), Some(&4));
        assert_eq!(imported.texts.len(), 7);

        // 1. Horizontal MTEXT (rot=0, default 71=1 Top-Left, h=3, pitch=5):
        //    cap top at y=50 -> line 0 baseline at y=47, line 1 baseline at y=42.
        assert_eq!(imported.texts[0].text, "DRILL");
        assert!((imported.texts[0].position_mm[0] - 20.0).abs() < 1e-6);
        assert!((imported.texts[0].position_mm[1] - 47.0).abs() < 1e-6);
        assert_eq!(imported.texts[1].text, "Ø10 THRU");
        assert!((imported.texts[1].position_mm[0] - 20.0).abs() < 1e-6);
        assert!((imported.texts[1].position_mm[1] - 42.0).abs() < 1e-6);

        // 2. Group 50 = pi/2 radians => 90 deg CCW: down normal is +X (+3 for cap height, +5 pitch).
        assert_eq!(imported.texts[2].text, "RAD1");
        assert!((imported.texts[2].rotation_deg - 90.0).abs() < 1e-6);
        assert!((imported.texts[2].position_mm[0] - 13.0).abs() < 1e-6);
        assert_eq!(imported.texts[3].text, "RAD2");
        assert!((imported.texts[3].position_mm[0] - 18.0).abs() < 1e-6);
        assert!((imported.texts[3].position_mm[1] - 10.0).abs() < 1e-6);

        // 3. WCS direction (0, 1, 0) supplied AFTER group 50 = 0 overrides to 90 deg CCW.
        assert_eq!(imported.texts[4].text, "DIR1");
        assert!((imported.texts[4].rotation_deg - 90.0).abs() < 1e-6);
        assert!((imported.texts[4].position_mm[0] - 33.0).abs() < 1e-6);
        assert_eq!(imported.texts[5].text, "DIR2");
        assert!((imported.texts[5].position_mm[0] - 38.0).abs() < 1e-6);
        assert!((imported.texts[5].position_mm[1] - 10.0).abs() < 1e-6);

        // 4. Group 50 = 0 supplied AFTER direction (0, 1, 0) overrides back to 0 deg.
        assert_eq!(imported.texts[6].text, "OVERRIDE");
        assert!(imported.texts[6].rotation_deg.abs() < 1e-6);

        // 5. Out-of-plane 3D direction (0, 0, 1) is reported unmapped without emitting broken 2D text.
        assert_eq!(report.unmapped_entities.len(), 1);
        assert_eq!(report.unmapped_entities[0].entity_type, "MTEXT");
        assert!(report.unmapped_entities[0].reason.contains("non-planar"));
    }

    #[test]
    fn dxf_unicode_escapes_and_mtext_group_71_attachment_points() {
        use super::import_dxf_drawing_str;

        let dxf = "\
0\nSECTION\n2\nENTITIES\n\
0\nTEXT\n8\nNOTES\n10\n10.0\n20\n20.0\n40\n3.0\n1\n90\\U+00B0 \\U+00D810 \\U+00B10.05 \\\\U+00B0\n\
0\nMTEXT\n8\nNOTES\n10\n80.0\n20\n60.0\n40\n3.0\n71\n3\n1\nTOP_RIGHT\\PLINE2\n\
0\nMTEXT\n8\nNOTES\n10\n50.0\n20\n40.0\n40\n3.0\n71\n5\n1\nMID_CENTER\\PLINE2\n\
0\nMTEXT\n8\nNOTES\n10\n20.0\n20\n10.0\n40\n3.0\n71\n7\n1\nBOT_LEFT\\PLINE2\n\
0\nENDSEC\n0\nEOF\n";

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with \\U+XXXX escapes and MTEXT group 71 attachment points");
        assert!(report.unmapped_entities.is_empty());
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 7);

        // 1. Single-pass Unicode escape decoding respects `\\` escaped backslashes.
        assert_eq!(imported.texts[0].text, "90° Ø10 ±0.05 \\U+00B0");

        // 2. 71=3 (Top-Right): anchor="end", cap top at y=60 -> baselines at y=57 and y=52.
        assert_eq!(imported.texts[1].text, "TOP_RIGHT");
        assert_eq!(imported.texts[1].text_anchor.as_deref(), Some("end"));
        assert!((imported.texts[1].position_mm[1] - 57.0).abs() < 1e-6);
        assert_eq!(imported.texts[2].text, "LINE2");
        assert_eq!(imported.texts[2].text_anchor.as_deref(), Some("end"));
        assert!((imported.texts[2].position_mm[1] - 52.0).abs() < 1e-6);

        // 3. 71=5 (Middle-Center): anchor="middle", 2-line block centered at y=40
        //    (block_h = 3 + 5 = 8 => [36, 44], baselines at y=41 and y=36).
        assert_eq!(imported.texts[3].text, "MID_CENTER");
        assert_eq!(imported.texts[3].text_anchor.as_deref(), Some("middle"));
        assert!((imported.texts[3].position_mm[1] - 41.0).abs() < 1e-6);
        assert_eq!(imported.texts[4].text, "LINE2");
        assert_eq!(imported.texts[4].text_anchor.as_deref(), Some("middle"));
        assert!((imported.texts[4].position_mm[1] - 36.0).abs() < 1e-6);

        // 4. 71=7 (Bottom-Left): anchor=None, line 1 baseline at y=10, line 0 at y=15.
        assert_eq!(imported.texts[5].text, "BOT_LEFT");
        assert_eq!(imported.texts[5].text_anchor, None);
        assert!((imported.texts[5].position_mm[1] - 15.0).abs() < 1e-6);
        assert_eq!(imported.texts[6].text, "LINE2");
        assert!((imported.texts[6].position_mm[1] - 10.0).abs() < 1e-6);
    }

    #[test]
    fn svg_non_similarity_text_transforms_report_unmapped_and_skip() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="20" transform="translate(5 5) rotate(30) scale(2)">UNIFORM</text>
    <text x="10" y="40" transform="scale(2 1)">STRETCHED</text>
    <text x="10" y="60" transform="skewX(20)">SHEARED</text>
    <text x="10" y="80" transform="scale(-1 1)"><tspan>MIRRORED</tspan></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with uniform, nonuniform, sheared, and reflected text transforms");
        let imported = sheet.imported.as_ref().expect("imported content");
        assert_eq!(imported.texts.len(), 1);
        assert_eq!(imported.texts[0].text, "UNIFORM");
        assert!((imported.texts[0].rotation_deg - (-30.0)).abs() < 1e-4);

        assert_eq!(report.unmapped_entities.len(), 3);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<text>")
        );
        assert!(report.unmapped_entities[0].reason.contains("nonuniform"));
        assert!(report.unmapped_entities[1].reason.contains("sheared"));
        assert!(report.unmapped_entities[2].reason.contains("reflected"));
    }

    #[test]
    fn dxf_insunits_refuses_unsupported_nonzero_and_non_integer_codes_while_accepting_zero() {
        use super::import_dxf_drawing_str;

        let make_dxf = |insunits: &str| {
            format!(
                "\
0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n{insunits}\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0.0\n20\n0.0\n11\n10.0\n21\n0.0\n0\nENDSEC\n0\nEOF\n"
            )
        };

        // $INSUNITS=0 (unitless) succeeds cleanly and adopts target_unit.
        let (_sheet, report) = import_dxf_drawing_str(&make_dxf("0"), Unit::Millimetre, None)
            .expect("unitless DXF ($INSUNITS=0) must succeed");
        assert_eq!(report.source_unit, None);

        // $INSUNITS=2 (feet) is explicitly refused instead of silently scaling 1 ft as 1 mm.
        let err_feet = import_dxf_drawing_str(&make_dxf("2"), Unit::Millimetre, None)
            .expect_err("unsupported $INSUNITS=2 must be refused");
        assert!(
            matches!(err_feet, cadio_model::DrawingImportError::Malformed { ref what, .. } if what.contains("$INSUNITS") && what.contains('2')),
            "expected explicit $INSUNITS=2 refusal, got {err_feet:?}"
        );

        // Non-integer $INSUNITS is also explicitly refused.
        let err_bad = import_dxf_drawing_str(&make_dxf("feet"), Unit::Millimetre, None)
            .expect_err("non-integer $INSUNITS must be refused");
        assert!(
            matches!(err_bad, cadio_model::DrawingImportError::Malformed { ref what, .. } if what.contains("$INSUNITS")),
            "expected explicit invalid $INSUNITS refusal, got {err_bad:?}"
        );
    }

    #[test]
    fn svg_zero_opacity_suppresses_subtree_and_sub_half_mm_text_heights_are_preserved() {
        use super::import_dxf_drawing_str;

        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="HIDDEN_OPACITY" opacity="0">
    <text x="10" y="20" opacity="1" visibility="visible">DO NOT USE</text>
  </g>
  <g id="HIDDEN_CSS" style="opacity: 0%">
    <text x="10" y="30">HIDDEN CSS</text>
  </g>
  <g id="VISIBLE_OVERRIDE" opacity="0" style="opacity: 1">
    <text x="10" y="40" font-size="0.2">FINE_SVG</text>
    <text x="10" y="50" font-size="1"><tspan font-size="0.25">FINE_TSPAN</tspan></text>
    <text x="10" y="60" font-size="2">KEPT<tspan opacity="0"> SECRET</tspan></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with zero opacity and sub-0.5 mm text heights");
        assert!(report.unmapped_entities.is_empty());
        let imported = sheet.imported.as_ref().expect("imported content");
        let hidden_1 = imported
            .texts
            .iter()
            .find(|t| t.text == "DO NOT USE")
            .expect("DO NOT USE recorded with visible=false");
        assert!(
            !hidden_1.visible,
            "child inside opacity=\"0\" group must stay non-overridably hidden"
        );
        let hidden_2 = imported
            .texts
            .iter()
            .find(|t| t.text == "HIDDEN CSS")
            .expect("HIDDEN CSS recorded with visible=false");
        assert!(!hidden_2.visible);

        let fine_svg = imported
            .texts
            .iter()
            .find(|t| t.text == "FINE_SVG")
            .expect("FINE_SVG visible via style override");
        assert!(fine_svg.visible);
        assert!(
            (fine_svg.height_mm - 0.2).abs() < 1e-9,
            "expected exact 0.2 mm SVG text height, got {}",
            fine_svg.height_mm
        );
        let fine_tspan = imported
            .texts
            .iter()
            .find(|t| t.text == "FINE_TSPAN")
            .expect("FINE_TSPAN present");
        assert!((fine_tspan.height_mm - 0.25).abs() < 1e-9);
        let kept = imported
            .texts
            .iter()
            .find(|t| t.text == "KEPT")
            .expect("opacity=0 inline tspan must not leak into parent text");
        assert!(kept.visible);

        // DXF TEXT and MTEXT preserve exact sub-0.5 mm heights without clamping to 0.5 mm.
        let dxf = "\
0\nSECTION\n2\nENTITIES\n\
0\nTEXT\n8\nNOTES\n10\n10.0\n20\n20.0\n40\n0.2\n1\nFINE_DXF_TEXT\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n30.0\n40\n0.15\n1\nFINE_DXF_MTEXT\n\
0\nENDSEC\n0\nEOF\n";
        let (dxf_sheet, _) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with sub-0.5 mm text heights");
        let dxf_texts = &dxf_sheet.imported.as_ref().expect("imported DXF").texts;
        assert_eq!(dxf_texts.len(), 2);
        assert!((dxf_texts[0].height_mm - 0.2).abs() < 1e-9);
        assert!((dxf_texts[1].height_mm - 0.15).abs() < 1e-9);
    }

    #[test]
    fn dxf_mtext_inline_formatting_and_svg_percentage_or_keyword_font_size() {
        use super::import_dxf_drawing_str;

        // 1. DXF MTEXT with inline formatting controls reports unmapped while plain escapes decode.
        let dxf = "\
0\nSECTION\n2\nENTITIES\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n20.0\n40\n3.0\n1\nOK\\~\\{BRACE\\}\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n30.0\n40\n3.0\n1\n10\\S+0.1^-0.0;\n\
0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n40.0\n40\n3.0\n1\n{\\H2x;BIG}\n\
0\nENDSEC\n0\nEOF\n";
        let (dxf_sheet, dxf_report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with plain and formatted MTEXT");
        let dxf_texts = &dxf_sheet.imported.as_ref().expect("imported DXF").texts;
        assert_eq!(dxf_texts.len(), 1);
        assert_eq!(dxf_texts[0].text, "OK {BRACE}");
        assert_eq!(dxf_report.preserved_counts.get("MTEXT"), Some(&1));
        assert_eq!(dxf_report.unmapped_entities.len(), 2);
        assert!(
            dxf_report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "MTEXT")
        );
        assert!(dxf_report.unmapped_entities[0].reason.contains("\\S"));
        assert!(dxf_report.unmapped_entities[1].reason.contains("{...}"));

        // 2. SVG percentage font-size resolves against parent font-size; unsupported keywords report unmapped.
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="PCT" font-size="10">
    <text x="10" y="20" font-size="50%">HALF</text>
    <text x="10" y="35"><tspan font-size="25%">QUARTER</tspan></text>
    <text x="10" y="50" font-size="large">BAD_KEYWORD</text>
  </g>
  <g id="BAD_GROUP" font-size="xx-large" stroke="black">
    <line x1="0" y1="0" x2="10" y2="0"/>
    <text x="10" y="65">INHERITED_BAD</text>
    <text x="10" y="80" font-size="4">EXPLICIT_OK</text>
  </g>
</svg>"##;
        let (svg_sheet, svg_report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with percentage and unsupported keyword font-size");
        let svg_imp = svg_sheet.imported.as_ref().expect("imported SVG");
        assert_eq!(svg_imp.entities.len(), 1);
        let labels: Vec<(&str, f64)> = svg_imp
            .texts
            .iter()
            .map(|t| (t.text.as_str(), t.height_mm))
            .collect();
        assert_eq!(labels.len(), 3);
        assert_eq!(labels[0].0, "HALF");
        assert!((labels[0].1 - 5.0).abs() < 1e-9);
        assert_eq!(labels[1].0, "QUARTER");
        assert!((labels[1].1 - 2.5).abs() < 1e-9);
        assert_eq!(labels[2].0, "EXPLICIT_OK");
        assert!((labels[2].1 - 4.0).abs() < 1e-9);

        assert_eq!(
            svg_report.unmapped_entities.len(),
            2,
            "expected unmapped reports for `large` and inherited `xx-large`: {:?}",
            svg_report.unmapped_entities
        );
        assert!(
            svg_report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "<text>" && u.reason.contains("font-size"))
        );
    }

    #[test]
    fn dxf_nonzero_origin_translates_entities_texts_callouts_and_dimensions_onto_sheet() {
        use super::import_dxf_drawing_str;
        use cadio_model::ImportedCurve2D;
        use cadio_model::drawing::AnnotationGeometry;

        // 1. Explicit $LIMMIN/$LIMMAX window at (1000, 1000)-(1100, 1100).
        let dxf_lim = "\
0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n\
9\n$LIMMIN\n10\n1000.0\n20\n1000.0\n9\n$LIMMAX\n10\n1100.0\n20\n1100.0\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\nOUTLINE\n10\n1010.0\n20\n1010.0\n11\n1090.0\n21\n1010.0\n\
0\nCIRCLE\n8\nOUTLINE\n10\n1050.0\n20\n1050.0\n40\n10.0\n\
0\nTEXT\n8\nNOTES\n10\n1020.0\n20\n1080.0\n40\n3.0\n1\nOFFSET_NOTE\n\
0\nLEADER\n8\nCALLOUT\n10\n1030.0\n20\n1030.0\n10\n1060.0\n20\n1060.0\n\
0\nDIMENSION\n8\nDIMENSIONS\n70\n0\n13\n1010.0\n23\n1010.0\n14\n1090.0\n24\n1010.0\n10\n1050.0\n20\n1025.0\n42\n80.0\n\
0\nENDSEC\n0\nEOF\n";

        let (sheet, _report) = import_dxf_drawing_str(dxf_lim, Unit::Millimetre, None)
            .expect("DXF with nonzero $LIMMIN/$LIMMAX origin");
        assert_eq!(sheet.size.dimensions_mm(), [100.0, 100.0]);
        let imp = sheet.imported.as_ref().expect("imported DXF");
        assert!(matches!(
            imp.entities[0].curve,
            ImportedCurve2D::Line { start, end }
                if (start[0] - 10.0).abs() < 1e-6 && (start[1] - 10.0).abs() < 1e-6
                    && (end[0] - 90.0).abs() < 1e-6 && (end[1] - 10.0).abs() < 1e-6
        ));
        assert!(matches!(
            imp.entities[1].curve,
            ImportedCurve2D::Circle { center, radius }
                if (center[0] - 50.0).abs() < 1e-6 && (center[1] - 50.0).abs() < 1e-6 && (radius - 10.0).abs() < 1e-6
        ));
        assert!((imp.texts[0].position_mm[0] - 20.0).abs() < 1e-6);
        assert!((imp.texts[0].position_mm[1] - 80.0).abs() < 1e-6);
        assert!((imp.callouts[0].vertices_mm[0][0] - 30.0).abs() < 1e-6);
        assert!((imp.callouts[0].vertices_mm[1][0] - 60.0).abs() < 1e-6);
        let ann = sheet
            .annotations
            .values()
            .flatten()
            .next()
            .expect("translated linear dimension annotation");
        assert!(matches!(
            ann.geometry,
            AnnotationGeometry::Linear { start_mm, end_mm, offset_mm, .. }
                if (start_mm[0] - 10.0).abs() < 1e-6 && (end_mm[0] - 90.0).abs() < 1e-6 && (offset_mm[1] - 25.0).abs() < 1e-6
        ));

        // 2. Far-from-origin DXF without $LIMMIN/$EXTMIN and negative-coordinate DXF both land on-sheet.
        let dxf_far = "\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\n0\n10\n1000.0\n20\n1000.0\n11\n1100.0\n21\n1100.0\n\
0\nENDSEC\n0\nEOF\n";
        let (far_sheet, _) =
            import_dxf_drawing_str(dxf_far, Unit::Millimetre, None).expect("far-from-origin DXF");
        assert_eq!(far_sheet.size.dimensions_mm(), [100.0, 100.0]);
        assert!(matches!(
            far_sheet.imported.as_ref().unwrap().entities[0].curve,
            ImportedCurve2D::Line { start, end }
                if start[0].abs() < 1e-6 && start[1].abs() < 1e-6
                    && (end[0] - 100.0).abs() < 1e-6 && (end[1] - 100.0).abs() < 1e-6
        ));

        let dxf_neg = "\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\n0\n10\n-50.0\n20\n-30.0\n11\n50.0\n21\n40.0\n\
0\nENDSEC\n0\nEOF\n";
        let (neg_sheet, _) =
            import_dxf_drawing_str(dxf_neg, Unit::Millimetre, None).expect("negative-origin DXF");
        assert_eq!(neg_sheet.size.dimensions_mm(), [100.0, 70.0]);
        assert!(matches!(
            neg_sheet.imported.as_ref().unwrap().entities[0].curve,
            ImportedCurve2D::Line { start, end }
                if start[0].abs() < 1e-6 && start[1].abs() < 1e-6
                    && (end[0] - 100.0).abs() < 1e-6 && (end[1] - 70.0).abs() < 1e-6
        ));
    }

    #[test]
    fn svg_paint_suppression_honors_direct_and_inherited_stroke_none_and_empty_fill_stroke() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="DIRECT">
    <line x1="0" y1="0" x2="20" y2="0" stroke="none"/>
    <line x1="0" y1="2" x2="20" y2="2"/>
    <line x1="0" y1="5" x2="20" y2="5" stroke="#000" style="stroke: none !important"/>
    <line x1="0" y1="10" x2="20" y2="10" stroke="#000" stroke-opacity="0"/>
    <line x1="0" y1="15" x2="20" y2="15" stroke="#000" stroke-width="0"/>
    <line x1="0" y1="20" x2="20" y2="20" stroke="#000"/>
    <rect x="0" y="30" width="10" height="10" fill="none" stroke="none"/>
    <rect x="20" y="30" width="10" height="10" fill="none" stroke="#000"/>
    <text x="10" y="60" fill="none">INVIS_TEXT</text>
    <text x="10" y="70" fill="none" stroke="#000">OUTLINE_TEXT</text>
  </g>
  <g id="INHERITED_STROKE_NONE" stroke="none">
    <line x1="0" y1="25" x2="20" y2="25"/>
    <line x1="30" y1="25" x2="50" y2="25" stroke="#000"/>
  </g>
  <g id="INHERITED_UNPAINTED" fill="none" stroke="none">
    <circle cx="50" cy="50" r="10"/>
    <circle cx="70" cy="50" r="10" stroke="#000" stroke-opacity="0"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with direct and inherited paint suppression");
        let imp = sheet.imported.as_ref().expect("imported SVG");

        let visible_lines = imp
            .entities
            .iter()
            .filter(|e| e.visible && matches!(e.curve, cadio_model::ImportedCurve2D::Line { .. }))
            .count();
        assert_eq!(
            visible_lines, 2,
            "only the explicit stroke=#000 line and child override line should be visible"
        );
        let visible_rects = imp
            .entities
            .iter()
            .filter(|e| {
                e.visible && matches!(e.curve, cadio_model::ImportedCurve2D::Polyline { .. })
            })
            .count();
        assert_eq!(visible_rects, 1);
        let visible_circles = imp
            .entities
            .iter()
            .filter(|e| e.visible && matches!(e.curve, cadio_model::ImportedCurve2D::Circle { .. }))
            .count();
        assert_eq!(visible_circles, 0);

        // Paint-suppressed geometry must not inflate preserved_counts.
        assert_eq!(report.preserved_counts.get("line").copied(), Some(2));
        assert_eq!(report.preserved_counts.get("rect").copied(), Some(1));
        assert!(!report.preserved_counts.contains_key("circle"));

        let invis_txt = imp.texts.iter().find(|t| t.text == "INVIS_TEXT").unwrap();
        assert!(!invis_txt.visible);
        let outline_txt = imp.texts.iter().find(|t| t.text == "OUTLINE_TEXT").unwrap();
        assert!(outline_txt.visible);
    }

    #[test]
    fn svg_stroke_dasharray_none_overrides_inherited_dashes_across_groups_and_css() {
        use cadio_model::drawing::LinetypeSemantic;

        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g stroke="black" stroke-dasharray="4,2">
    <line x1="0" y1="5" x2="20" y2="5"/>
    <line x1="0" y1="10" x2="20" y2="10" stroke-dasharray="none"/>
    <line x1="0" y1="15" x2="20" y2="15" style="stroke-dasharray: none"/>
    <line x1="0" y1="20" x2="20" y2="20" stroke-dasharray="4,2" style="stroke-dasharray: none !important; stroke-dasharray: 4,2"/>
    <g stroke-dasharray="none">
      <line x1="0" y1="25" x2="20" y2="25"/>
      <line x1="0" y1="30" x2="20" y2="30" stroke-dasharray="inherit"/>
      <line x1="0" y1="35" x2="20" y2="35" stroke-dasharray="6,1.5,1.5,1.5"/>
    </g>
    <g style="stroke-dasharray: none">
      <line x1="0" y1="40" x2="20" y2="40"/>
    </g>
  </g>
  <g id="HIDDEN" stroke="black" stroke-dasharray="4,2">
    <line x1="0" y1="50" x2="20" y2="50"/>
    <line x1="0" y1="55" x2="20" y2="55" stroke-dasharray="none"/>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with explicit solid stroke-dasharray overrides");
        assert!(report.unmapped_entities.is_empty());
        let imp = sheet.imported.as_ref().expect("imported SVG");
        let linetypes: Vec<LinetypeSemantic> = imp.entities.iter().map(|e| e.linetype).collect();
        assert_eq!(
            linetypes,
            vec![
                LinetypeSemantic::HiddenDashed, // inherited 4,2
                LinetypeSemantic::VisibleThick, // child stroke-dasharray="none"
                LinetypeSemantic::VisibleThick, // child style="stroke-dasharray: none"
                LinetypeSemantic::VisibleThick, // CSS !important none overrides attr and later decl
                LinetypeSemantic::VisibleThick, // nested <g stroke-dasharray="none">
                LinetypeSemantic::VisibleThick, // stroke-dasharray="inherit" from solid nested <g>
                LinetypeSemantic::Centerline,   // explicit 4-value pattern re-enables centerline
                LinetypeSemantic::VisibleThick, // nested <g style="stroke-dasharray: none">
                LinetypeSemantic::HiddenDashed, // HIDDEN layer inherited 4,2
                LinetypeSemantic::VisibleThick, // explicit none overrides HIDDEN dashed semantics
            ]
        );
    }

    #[test]
    fn svg_nested_tspan_restores_paint_without_tainting_visibility_stack() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="NOTES">
    <text x="10" y="15"><tspan fill="none"><tspan fill="black">VISIBLE</tspan></tspan></text>
    <text x="10" y="25">BORE<tspan fill="none"><tspan fill="black"> Ø12</tspan></tspan></text>
    <text x="10" y="35" fill="none"><tspan fill="black">FROM_UNPAINTED_TEXT</tspan></text>
    <text x="10" y="45">PREFIX<tspan x="10" y="55" fill="none"><tspan fill="black">POS_RESTORED</tspan></tspan></text>
    <text x="10" y="65"><tspan x="10" y="75" fill="none">POS_INVIS</tspan></text>
    <text x="10" y="85"><tspan opacity="0"><tspan fill="black">OPACITY_STAYS_HIDDEN</tspan></tspan></text>
  </g>
</svg>"##;

        let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
            .expect("SVG with nested tspan paint restoration");
        assert!(
            report.unmapped_entities.is_empty(),
            "unexpected unmapped: {:?}",
            report.unmapped_entities
        );
        let imp = sheet.imported.as_ref().expect("imported SVG");
        let by_text = |s: &str| {
            imp.texts
                .iter()
                .find(|t| t.text == s)
                .unwrap_or_else(|| panic!("missing text `{s}` in {:?}", imp.texts))
        };
        assert!(by_text("VISIBLE").visible);
        assert!(by_text("BORE Ø12").visible);
        assert!(by_text("FROM_UNPAINTED_TEXT").visible);
        assert!(by_text("PREFIX").visible);
        let pos_restored = by_text("POS_RESTORED");
        assert!(pos_restored.visible);
        assert!((pos_restored.position_mm[1] - 45.0).abs() < 1e-6);
        assert!(!by_text("POS_INVIS").visible);
        assert!(
            imp.texts.iter().all(|t| t.text != "OPACITY_STAYS_HIDDEN"),
            "opacity=0 ancestor must stay non-overridably hidden"
        );
    }

    #[test]
    fn dxf_mtext_preserves_boundary_whitespace_across_group_3_and_1_chunks() {
        use super::import_dxf_drawing_str;

        let dxf = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\n  AC1024  \n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            // Trailing space on group-3 chunk + group-1 chunk
            "0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n20.0\n40\n3.0\n",
            "3\nDRILL \n1\nTHRU\n",
            // Leading space on group-1 chunk after group-3 chunk
            "0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n30.0\n40\n3.0\n",
            "3\nREAM\n1\n H7\n",
            // Multi-chunk with whitespace-only middle chunk and paragraph break
            "0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n40.0\n40\n3.0\n",
            "3\nTAP\n3\n \n3\nM6\\P\n3\nDEPTH \n1\n12MM\n",
            "0\nENDSEC\n0\nEOF\n",
        );

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with multi-chunk MTEXT whitespace boundaries");
        assert_eq!(report.source_version, "AC1024");
        assert!(report.unmapped_entities.is_empty());
        let texts: Vec<&str> = sheet
            .imported
            .as_ref()
            .expect("imported DXF")
            .texts
            .iter()
            .map(|t| t.text.as_str())
            .collect();
        assert_eq!(texts, vec!["DRILL THRU", "REAM H7", "TAP M6", "DEPTH 12MM"]);
    }

    #[test]
    fn dxf_text_honors_vertical_justification_and_reports_aligned_fit_unmapped() {
        use super::import_dxf_drawing_str;

        let dxf = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            // 1. Top-Left (72=0, 73=3): (10,20) ignored; (11,21)=(20,50), h=4 => baseline (20,46)
            "0\nTEXT\n8\nNOTES\n10\n0.0\n20\n0.0\n11\n20.0\n21\n50.0\n40\n4.0\n72\n0\n73\n3\n1\nTOP_LEFT\n",
            // 2. Middle-Left (72=0, 73=2): (11,21)=(30,50), h=4 => baseline (30,48)
            "0\nTEXT\n8\nNOTES\n10\n0.0\n20\n0.0\n11\n30.0\n21\n50.0\n40\n4.0\n72\n0\n73\n2\n1\nMID_LEFT\n",
            // 3. Middle (72=4, 73=0): (11,21)=(40,50), h=4 => anchor=middle, baseline (40,48)
            "0\nTEXT\n8\nNOTES\n10\n0.0\n20\n0.0\n11\n40.0\n21\n50.0\n40\n4.0\n72\n4\n73\n0\n1\nMIDDLE_4\n",
            // 4. Top-Right rotated 90 deg CCW (72=2, 73=3, 50=90): (11,21)=(60,50), h=6 => anchor=end, baseline (66,50)
            "0\nTEXT\n8\nNOTES\n10\n0.0\n20\n0.0\n11\n60.0\n21\n50.0\n40\n6.0\n50\n90.0\n72\n2\n73\n3\n1\nTOP_RIGHT_90\n",
            // 5. Aligned (72=3) and Fit (72=5) depend on glyph width stretching => reported unmapped
            "0\nTEXT\n8\nNOTES\n10\n10.0\n20\n10.0\n11\n50.0\n21\n10.0\n40\n4.0\n72\n3\n73\n0\n1\nALIGNED_SKIP\n",
            "0\nTEXT\n8\nNOTES\n10\n10.0\n20\n20.0\n11\n50.0\n21\n20.0\n40\n4.0\n72\n5\n73\n0\n1\nFIT_SKIP\n",
            "0\nENDSEC\n0\nEOF\n",
        );

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with justified TEXT entities");
        let imp = sheet.imported.as_ref().expect("imported DXF");
        assert_eq!(imp.texts.len(), 4);
        assert_eq!(report.preserved_counts.get("TEXT"), Some(&4));
        assert_eq!(report.unmapped_entities.len(), 2);
        assert!(
            report
                .unmapped_entities
                .iter()
                .all(|u| u.entity_type == "TEXT" && u.reason.contains("72="))
        );

        let tl = &imp.texts[0];
        assert_eq!(tl.text, "TOP_LEFT");
        assert_eq!(tl.text_anchor, None);
        assert!((tl.position_mm[0] - 20.0).abs() < 1e-6 && (tl.position_mm[1] - 46.0).abs() < 1e-6);

        let ml = &imp.texts[1];
        assert_eq!(ml.text, "MID_LEFT");
        assert_eq!(ml.text_anchor, None);
        assert!((ml.position_mm[0] - 30.0).abs() < 1e-6 && (ml.position_mm[1] - 48.0).abs() < 1e-6);

        let m4 = &imp.texts[2];
        assert_eq!(m4.text, "MIDDLE_4");
        assert_eq!(m4.text_anchor.as_deref(), Some("middle"));
        assert!((m4.position_mm[0] - 40.0).abs() < 1e-6 && (m4.position_mm[1] - 48.0).abs() < 1e-6);

        let tr90 = &imp.texts[3];
        assert_eq!(tr90.text, "TOP_RIGHT_90");
        assert_eq!(tr90.text_anchor.as_deref(), Some("end"));
        assert!(
            (tr90.position_mm[0] - 66.0).abs() < 1e-6 && (tr90.position_mm[1] - 50.0).abs() < 1e-6
        );
    }

    #[test]
    fn dxf_text_modifiers_and_dimension_space_suppression_are_diagnosed_unmapped() {
        use super::import_dxf_drawing_str;

        let dxf = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            // Default TEXT modifiers (41=1.0, 51=0.0, 71=0) are accepted normally.
            "0\nTEXT\n8\nNOTES\n10\n10.0\n20\n10.0\n40\n3.0\n41\n1.0\n51\n0.0\n71\n0\n1\nDEFAULT_OK\n",
            // Non-default TEXT width factor (41=2.0), oblique angle (51=15.0), and gen flags (71=2).
            "0\nTEXT\n8\nNOTES\n10\n10.0\n20\n20.0\n40\n3.0\n41\n2.0\n1\nWIDE_TEXT\n",
            "0\nTEXT\n8\nNOTES\n10\n10.0\n20\n30.0\n40\n3.0\n51\n15.0\n1\nSLANT_TEXT\n",
            "0\nTEXT\n8\nNOTES\n10\n10.0\n20\n40.0\n40\n3.0\n71\n2\n1\nMIRROR_TEXT\n",
            // Unbounded MTEXT (41=0.0, 75=0) is accepted; width-constrained (41>0), multi-column
            // (75!=0), and vertical drawing direction (72=3) MTEXT are diagnosed unmapped.
            "0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n45.0\n40\n3.0\n41\n0.0\n75\n0\n1\nUNBOUNDED_MTEXT\n",
            "0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n50.0\n40\n3.0\n72\n3\n1\nVERT_MTEXT\n",
            "0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n55.0\n40\n3.0\n41\n15.0\n1\nWRAPPED_MTEXT\n",
            "0\nMTEXT\n8\nNOTES\n10\n10.0\n20\n60.0\n40\n3.0\n75\n1\n1\nCOLUMN_MTEXT\n",
            // Normal DIMENSION with empty group-1 displays measurement; single-space group-1
            // suppression marker is diagnosed unmapped without fabricating a visible label.
            "0\nDIMENSION\n8\nDIMENSIONS\n70\n0\n13\n0.0\n23\n0.0\n14\n40.0\n24\n0.0\n10\n20.0\n20\n10.0\n42\n40.0\n1\n\n",
            "0\nDIMENSION\n8\nDIMENSIONS\n70\n0\n13\n0.0\n23\n20.0\n14\n40.0\n24\n20.0\n10\n20.0\n20\n30.0\n42\n40.0\n1\n \n",
            "0\nENDSEC\n0\nEOF\n",
        );

        let (sheet, report) = import_dxf_drawing_str(dxf, Unit::Millimetre, None)
            .expect("DXF with TEXT modifiers and suppressed DIMENSION text");
        let imp = sheet.imported.as_ref().expect("imported DXF");
        let labels: Vec<&str> = imp.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(labels, vec!["DEFAULT_OK", "UNBOUNDED_MTEXT"]);
        assert_eq!(report.preserved_counts.get("TEXT"), Some(&1));
        assert_eq!(report.preserved_counts.get("MTEXT"), Some(&1));
        assert_eq!(imp.dimensions.len(), 1);
        assert_eq!(imp.dimensions[0].text, "40.00");
        assert_eq!(report.preserved_counts.get("DIMENSION"), Some(&1));
        assert_eq!(sheet.annotations.values().flatten().count(), 1);

        assert_eq!(report.unmapped_entities.len(), 7);
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "TEXT" && u.reason.contains("group 41"))
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "TEXT" && u.reason.contains("group 51"))
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "TEXT" && u.reason.contains("group 71"))
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "MTEXT" && u.reason.contains("group 72"))
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "MTEXT" && u.reason.contains("group 41"))
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "MTEXT" && u.reason.contains("group 75"))
        );
        assert!(
            report
                .unmapped_entities
                .iter()
                .any(|u| u.entity_type == "DIMENSION" && u.reason.contains("suppression"))
        );
    }
}
