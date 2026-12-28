#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests fail fast"
)]

use cadio_model::{ImportedCurve2D, Unit};

use super::import_svg_drawing_str;

#[test]
fn svg_marker_references_diagnose_unmapped_with_inheritance_shorthand_and_resets() {
    let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="100mm" viewBox="0 0 120 100">
  <defs>
    <marker id="arrow" viewBox="0 0 10 10" refX="5" refY="5" markerWidth="6" markerHeight="6">
      <path d="M 0 0 L 10 5 L 0 10 z"/>
    </marker>
    <marker id="dot" viewBox="0 0 6 6" refX="3" refY="3" markerWidth="4" markerHeight="4">
      <circle cx="3" cy="3" r="2"/>
    </marker>
  </defs>
  <g id="DIRECT">
    <line x1="5" y1="10" x2="25" y2="10" stroke="black" marker-end="url(#arrow)"/>
    <line x1="5" y1="20" x2="25" y2="20" marker-end="url(#arrow)"/>
    <path d="M 5 30 L 25 30 L 25 45" style="marker: url(#dot)" stroke="black" fill="none"/>
  </g>
  <g id="INHERITED" marker-start="url(#arrow)" stroke="black">
    <polyline points="40,10 55,10 55,25" fill="none"/>
    <line x1="40" y1="35" x2="60" y2="35" marker-start="none"/>
    <rect x="40" y="45" width="15" height="10"/>
  </g>
  <g id="HIDDEN_MARKER" display="none" marker-end="url(#arrow)">
    <line x1="5" y1="80" x2="25" y2="80" stroke="black"/>
  </g>
</svg>"##;

    let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
        .expect("SVG with direct, shorthand, inherited, reset, and hidden markers");
    let imp = sheet.imported.as_ref().expect("imported SVG");

    // Only the reset line and the rect (markers do not apply to <rect>) emit geometry.
    assert!(imp.entities.iter().all(|e| e.layer != "DIRECT"));
    assert!(imp.entities.iter().all(|e| e.layer != "HIDDEN_MARKER"));
    let kept_inherited: Vec<_> = imp
        .entities
        .iter()
        .filter(|e| e.layer == "INHERITED" && e.visible)
        .collect();
    assert_eq!(kept_inherited.len(), 2);
    assert_eq!(report.preserved_counts.get("line"), Some(&1));
    assert_eq!(report.preserved_counts.get("rect"), Some(&1));
    assert_eq!(report.preserved_counts.get("path"), None);
    assert_eq!(report.preserved_counts.get("polyline"), None);

    // 4 visible marker-bearing elements (2 lines, 1 path, 1 polyline); hidden group emits 0.
    assert_eq!(report.unmapped_entities.len(), 4);
    assert!(
        report
            .unmapped_entities
            .iter()
            .all(|u| u.reason.contains("marker symbols"))
    );
    let types: Vec<&str> = report
        .unmapped_entities
        .iter()
        .map(|u| u.entity_type.as_str())
        .collect();
    assert_eq!(types, vec!["<line>", "<line>", "<path>", "<polyline>"]);
}

#[test]
fn svg_zero_radius_and_zero_size_shapes_skip_cleanly_while_negative_radii_error() {
    let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g id="SHAPES" stroke="black">
    <circle cx="10" cy="10" r="0"/>
    <circle cx="15" cy="15" r="0"><title>zero</title></circle>
    <circle cx="20" cy="20"/>
    <ellipse cx="30" cy="30" rx="0" ry="10"/>
    <ellipse cx="40" cy="40" rx="10" ry="0"></ellipse>
    <rect x="5" y="5" width="0" height="10"></rect>
    <circle cx="60" cy="60" r="8"/>
    <text x="10" y="85">KEPT_NOTE</text>
  </g>
</svg>"##;

    let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
        .expect("SVG with zero-radius circle/ellipse and zero-width rect must succeed");
    assert!(report.unmapped_entities.is_empty());
    let imp = sheet.imported.as_ref().expect("imported SVG");
    assert_eq!(imp.entities.len(), 1);
    assert!(matches!(
        imp.entities[0].curve,
        ImportedCurve2D::Circle { radius, .. } if (radius - 8.0).abs() < 1e-6
    ));
    assert_eq!(imp.texts.len(), 1);
    assert_eq!(imp.texts[0].text, "KEPT_NOTE");
    assert_eq!(report.preserved_counts.get("circle"), Some(&1));

    for bad_shape in [
        r#"<circle cx="10" cy="10" r="-5"/>"#,
        r#"<ellipse cx="10" cy="10" rx="-1" ry="5"/>"#,
    ] {
        let bad = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="50mm">{bad_shape}</svg>"#
        );
        assert!(matches!(
            import_svg_drawing_str(&bad, Unit::Millimetre, None),
            Err(cadio_model::DrawingImportError::Malformed { .. })
        ));
    }
}

#[test]
fn svg_preserved_whitespace_diagnoses_significant_spaces_while_plain_and_reset_preserve() {
    let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="100mm" viewBox="0 0 120 100">
  <g id="DIRECT_WS">
    <text x="10" y="15" xml:space="preserve">  DRILL</text>
    <text x="10" y="25" style="white-space: pre">A  B</text>
    <text x="10" y="35" style="white-space: pre-wrap">LINE1
LINE2</text>
    <text x="10" y="45" xml:space="preserve">INKSCAPE_PLAIN_OK</text>
    <text x="10" y="55">
      <tspan xml:space="preserve">SPAN_PLAIN_OK</tspan>
    </text>
    <text x="10" y="65">
      <tspan xml:space="preserve">  SPAN_LEAD_UNMAPPED</tspan>
    </text>
    <text x="10" y="75" xml:space="preserve" visibility="hidden">  HIDDEN_PRESERVED</text>
  </g>
  <g id="INHERITED_WS" xml:space="preserve">
    <text x="60" y="15">  INHERITED_LEAD</text>
    <text x="60" y="25" xml:space="default">  RESET_DEFAULT_OK</text>
    <text x="60" y="35" style="white-space: normal">  RESET_CSS_OK</text>
  </g>
</svg>"##;

    let (sheet, report) = import_svg_drawing_str(svg, Unit::Millimetre, None)
        .expect("SVG with xml:space=preserve and CSS white-space");
    let imp = sheet.imported.as_ref().expect("imported SVG");
    let labels: Vec<&str> = imp.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "INKSCAPE_PLAIN_OK",
            "SPAN_PLAIN_OK",
            "RESET_DEFAULT_OK",
            "RESET_CSS_OK",
        ]
    );
    assert_eq!(report.preserved_counts.get("text"), Some(&4));

    // 5 visible runs with significant preserved whitespace; hidden run emits 0 diagnostics.
    assert_eq!(report.unmapped_entities.len(), 5);
    assert!(
        report
            .unmapped_entities
            .iter()
            .all(|u| u.entity_type == "<text>" && u.reason.contains("xml:space"))
    );
}

#[test]
fn svg_default_whitespace_collapses_ascii_runs_across_tspans_and_preserves_nbsp() {
    let svg = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100mm\" height=\"100mm\" viewBox=\"0 0 100 100\">\n",
        "  <g id=\"NOTES\">\n",
        "    <text x=\"10\" y=\"15\">DRILL  THRU</text>\n",
        "    <text x=\"10\" y=\"30\">DRILL <tspan>  THRU</tspan></text>\n",
        "    <text x=\"10\" y=\"45\">  REAM\t\n  H7  </text>\n",
        "    <text x=\"10\" y=\"60\">M8\u{00A0}X\u{00A0}1.25</text>\n",
        "  </g>\n",
        "</svg>\n",
    );

    let (sheet, report) =
        import_svg_drawing_str(svg, Unit::Millimetre, None).expect("SVG with default whitespace");
    assert!(report.unmapped_entities.is_empty());
    let imp = sheet.imported.as_ref().expect("imported SVG");
    let labels: Vec<&str> = imp.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "DRILL THRU",
            "DRILL THRU",
            "REAM H7",
            "M8\u{00A0}X\u{00A0}1.25"
        ]
    );
    assert_eq!(report.preserved_counts.get("text"), Some(&4));
}
