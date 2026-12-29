#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "exchange PMI 2D layout integration tests fail fast"
)]

//! Regression tests for 2D PMI SVG/PDF/DXF sheet bounds, dynamic title-block scale,
//! SVG vector Total Runout symbol, and clean title-block import parsing.

use cadio_exchange::{
    dxf_resolved_sheet_text_with_pmi, import_dxf_drawing_str, import_svg_drawing_str,
    pdf_resolved_sheet_bytes_with_pmi, svg_resolved_sheet_with_pmi,
};
use cadio_kernel::boolean::{Hole, cut_through_hole};
use cadio_kernel::capability::Limit;
use cadio_kernel::extrude::extrude;
use cadio_kernel::hlr::{ProjectionView, TitleBlock, project_scene, resolve_drawing_sheet};
use cadio_kernel::pmi::{SheetViewPmiInput, ViewSheetTransform, project_pmi_to_sheet};
use cadio_model::drawing::{DrawingSheet, DrawingViewSpec, Placement, SheetSize, StandardView};
use cadio_model::{
    Body, DatumFeature, DatumGeometryKind, DatumRefEntry, ImportedCurve2D, MaterialCondition,
    PmiAnchor, PmiStandard, Profile, SemanticFeatureControlFrame, SemanticGdtKind, SurfaceDef,
    Tolerance, Unit,
};

fn build_scaled_multiview_sheet_and_pmi() -> (
    cadio_kernel::hlr::ResolvedSheet,
    Vec<cadio_kernel::pmi::ProjectedViewPmi>,
) {
    let raw = extrude(
        &Profile::rectangle(80.0, 50.0),
        Limit::offset(6.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("plate");
    let plate = cut_through_hole(&raw, Hole::at(0.0, 0.0, 8.0)).expect("holed plate");
    let bottom_face = plate.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                plate.surface(f.surface),
                Some(SurfaceDef::Plane { normal, origin, .. })
                    if normal.z.abs() > 0.9 && origin.z < -4.0
            )
        })
        .expect("bottom face")
        .id
        .value();
    let bore_face = plate.shells[0]
        .faces
        .iter()
        .find(|f| matches!(plate.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
        .expect("bore face")
        .id
        .value();

    let bodies: Vec<(&str, &Body)> = vec![("plate", &plate)];
    let scale = 1.5;
    let sheet = DrawingSheet::new(SheetSize::A3)
        .with_view(
            "front",
            DrawingViewSpec::orthographic(StandardView::Front, Placement::new([90.0, 95.0], scale)),
        )
        .with_view(
            "top",
            DrawingViewSpec::orthographic(StandardView::Top, Placement::new([90.0, 195.0], scale)),
        )
        .with_view(
            "right",
            DrawingViewSpec::orthographic(
                StandardView::Right,
                Placement::new([235.0, 95.0], scale),
            ),
        )
        .with_view(
            "iso",
            DrawingViewSpec::Isometric {
                placement: Placement::new([315.0, 190.0], 1.0),
            },
        );
    let resolved =
        resolve_drawing_sheet(&sheet, &bodies, TitleBlock::default(), Tolerance::default())
            .expect("resolve A3 sheet");

    let datums = vec![
        DatumFeature {
            id: "datum_a".to_owned(),
            label: 'A',
            anchor: PmiAnchor::face("plate", bottom_face),
            datum_kind: DatumGeometryKind::Plane,
        },
        DatumFeature {
            id: "datum_b".to_owned(),
            label: 'B',
            anchor: PmiAnchor::face("plate", bore_face),
            datum_kind: DatumGeometryKind::Axis,
        },
    ];
    let frames = vec![
        SemanticFeatureControlFrame {
            id: "fcf_pos".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Position,
            diameter_zone: true,
            tolerance_mm: 0.12,
            material_condition: MaterialCondition::Mmc,
            datum_frame: vec![
                DatumRefEntry::new('A'),
                DatumRefEntry::with_modifier('B', MaterialCondition::Mmc),
            ],
            target: PmiAnchor::face("plate", bore_face),
        },
        SemanticFeatureControlFrame {
            id: "fcf_total_runout".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.03,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('B')],
            target: PmiAnchor::face("plate", bore_face),
        },
    ];

    let view_map = [
        ("front", ProjectionView::Front, scale),
        ("top", ProjectionView::Top, scale),
        ("right", ProjectionView::Right, scale),
        ("iso", ProjectionView::Iso, 1.0),
    ];
    let mut inputs = Vec::new();
    for rv in &resolved.views {
        let (_, proj_view, vscale) = view_map
            .iter()
            .copied()
            .find(|(n, _, _)| *n == rv.name)
            .expect("known view");
        let proj = project_scene(&bodies, proj_view, Tolerance::default());
        inputs.push(SheetViewPmiInput {
            view_name: &rv.name,
            view: proj_view,
            is_detail: false,
            eligible_datum_ids: None,
            eligible_frame_ids: None,
            sheet_view_bounds: rv.bounds_mm,
            transform: ViewSheetTransform {
                sheet_origin_mm: rv.bounds_mm.0,
                view_bounds_min: proj.bounds_min,
                scale: vscale,
            },
            break_map: None,
            section_plane: None,
        });
    }

    let pmi = project_pmi_to_sheet(resolved.size_mm, &inputs, &bodies, &datums, &frames);
    (resolved, pmi)
}

#[test]
fn svg_pdf_dxf_pmi_sheet_stays_within_a3_uses_dynamic_scale_and_vector_total_runout() {
    let (resolved, pmi) = build_scaled_multiview_sheet_and_pmi();
    assert_eq!(resolved.title_block.scale_label, "1.5:1");

    // 1. SVG export: dynamic scale, vector Total Runout symbol, no raw fallback glyph, clean re-import.
    let svg = svg_resolved_sheet_with_pmi(&resolved, &[], &pmi).expect("svg export");
    assert!(
        svg.contains("REV A | mm | 1.5:1"),
        "SVG title block must show dynamic scale 1.5:1"
    );
    assert!(
        svg.contains("data-pmi-symbol=\"total_runout\""),
        "SVG must render Total Runout as crisp vector geometry"
    );
    assert!(
        !svg.contains('\u{2330}'),
        "SVG must not rely on fallback system font glyph U+2330 for Total Runout"
    );
    let (imported_svg, _) =
        import_svg_drawing_str(&svg, Unit::Millimetre, None).expect("re-import SVG");
    let svg_tb = &imported_svg.imported.as_ref().unwrap().title_block;
    assert_eq!(svg_tb.revision.as_deref(), Some("A"));
    assert_eq!(svg_tb.unit.as_deref(), Some("mm"));
    assert_eq!(svg_tb.scale.as_deref(), Some("1.5:1"));
    assert!(
        svg_tb.extra_fields.is_empty(),
        "SVG title block parse must not leak corrupted extra_fields: {:?}",
        svg_tb.extra_fields
    );

    // 2. PDF export: dynamic scale present in stream and valid PDF 1.4.
    let pdf = pdf_resolved_sheet_bytes_with_pmi(&resolved, &[], &pmi).expect("pdf export");
    let pdf_str = String::from_utf8_lossy(&pdf);
    assert!(pdf_str.starts_with("%PDF-1.4"));
    assert!(
        pdf_str.contains("REV A | mm | 1.5:1"),
        "PDF title block must show dynamic scale 1.5:1"
    );

    // 3. DXF export + re-import: dynamic scale, clean title-block parse, and extents <= 420x297 mm!
    let dxf = dxf_resolved_sheet_text_with_pmi(&resolved, &pmi).expect("dxf export");
    assert!(
        dxf.contains("A mm | 1.5:1"),
        "DXF title block must show dynamic scale 1.5:1"
    );
    let (imported_dxf, _) =
        import_dxf_drawing_str(&dxf, Unit::Millimetre, None).expect("re-import DXF");
    let dxf_content = imported_dxf.imported.as_ref().unwrap();
    let dxf_tb = &dxf_content.title_block;
    assert_eq!(dxf_tb.revision.as_deref(), Some("A"));
    assert_eq!(dxf_tb.unit.as_deref(), Some("mm"));
    assert_eq!(dxf_tb.scale.as_deref(), Some("1.5:1"));
    assert!(
        dxf_tb.extra_fields.is_empty(),
        "DXF title block parse must not leak corrupted extra_fields (like a_mm_|_1): {:?}",
        dxf_tb.extra_fields
    );

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for ent in &dxf_content.entities {
        match &ent.curve {
            ImportedCurve2D::Line { start, end } => {
                for p in [start, end] {
                    min_x = min_x.min(p[0]);
                    min_y = min_y.min(p[1]);
                    max_x = max_x.max(p[0]);
                    max_y = max_y.max(p[1]);
                }
            }
            ImportedCurve2D::Polyline { points, .. } => {
                for p in points {
                    min_x = min_x.min(p[0]);
                    min_y = min_y.min(p[1]);
                    max_x = max_x.max(p[0]);
                    max_y = max_y.max(p[1]);
                }
            }
            ImportedCurve2D::Circle { center, radius } => {
                min_x = min_x.min(center[0] - radius);
                min_y = min_y.min(center[1] - radius);
                max_x = max_x.max(center[0] + radius);
                max_y = max_y.max(center[1] + radius);
            }
            ImportedCurve2D::Arc { center, radius, .. } => {
                min_x = min_x.min(center[0] - radius);
                min_y = min_y.min(center[1] - radius);
                max_x = max_x.max(center[0] + radius);
                max_y = max_y.max(center[1] + radius);
            }
        }
    }
    assert!(
        min_x >= -1e-3 && min_y >= -1e-3 && max_x <= 420.0 + 1e-3 && max_y <= 297.0 + 1e-3,
        "re-imported DXF sheet extents must stay strictly within A3 (420x297 mm), got [{min_x:.2}, {min_y:.2}]..[{max_x:.2}, {max_y:.2}]"
    );
}

#[test]
fn pipe_containing_drawing_title_is_preserved_not_discarded_as_metadata() {
    let svg = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 200 100">
  <g id="visible" stroke="#000000" stroke-width="0.5" fill="none">
    <line x1="10" y1="10" x2="90" y2="10"/>
  </g>
  <g id="title-block">
    <rect x="110" y="70" width="85" height="25" fill="#FFFFFF" stroke="#000000" stroke-width="0.4"/>
    <text x="115" y="80" font-size="4">Pump | Assembly</text>
    <text x="115" y="90" font-size="3">PN-42</text>
    <text x="155" y="90" font-size="3">REV B | mm | 1:2</text>
  </g>
</svg>
"##;
    let (sheet, _) =
        import_svg_drawing_str(svg, Unit::Millimetre, None).expect("import SVG with pipe title");
    let tb = &sheet.imported.as_ref().unwrap().title_block;
    assert_eq!(tb.title.as_deref(), Some("Pump | Assembly"));
    assert_eq!(tb.drawing_number.as_deref(), Some("PN-42"));
    assert_eq!(tb.revision.as_deref(), Some("B"));
    assert_eq!(tb.unit.as_deref(), Some("mm"));
    assert_eq!(tb.scale.as_deref(), Some("1:2"));
    assert!(
        tb.extra_fields.is_empty(),
        "unexpected extra_fields: {:?}",
        tb.extra_fields
    );
}
