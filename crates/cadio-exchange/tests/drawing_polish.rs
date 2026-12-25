//! Track 2A-3 exchange verification: identical BOM balloons, break-line strokes, and true
//! unshortened B-Rep dimensions across SVG 1.1, Vector PDF 1.4, and DXF R12 (`AC1009`).

#![allow(clippy::expect_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use cadio_exchange::{
    DxfEntity, LAYER_CALLOUT, LAYER_DIMENSIONS, LAYER_SILHOUETTE, dxf_resolved_sheet_text,
    pdf_resolved_sheet_bytes, read_dxf_str, svg_resolved_sheet,
};
use cadio_kernel::capability::Limit;
use cadio_kernel::hlr::{
    BalloonLayoutConfig, BomBalloonTarget, ProjectionView, TitleBlock, layout_bom_balloons,
    project_scene, resolve_drawing_sheet_with_bom,
};
use cadio_kernel::{extrude, extrude_on};
use cadio_model::drawing::{
    AnnotationGeometry, AssociativeTarget, BreakInterval, BreakStyle, DrawingAnnotation,
    DrawingSheet, DrawingViewSpec, Placement, SheetSize, StandardView,
};
use cadio_model::{Body, CurveDef, EntityId, Plane, Point3, Profile, Tolerance, Vector3};

fn pdf_stream(bytes: &[u8]) -> String {
    let marker = b"stream\n";
    let start = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("stream present")
        + marker.len();
    let end = bytes[start..]
        .windows(b"endstream".len())
        .position(|w| w == b"endstream")
        .expect("stream end");
    String::from_utf8(bytes[start..start + end].to_vec()).expect("ASCII content stream")
}

fn horizontal_shaft(length_mm: f64, diameter_mm: f64, tol: Tolerance) -> Body {
    let yz_plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let half = 0.5 * length_mm;
    extrude_on(
        &Profile::circle(0.5 * diameter_mm),
        yz_plane,
        Limit::offset(half),
        Limit::offset(half),
        tol,
    )
    .expect("shaft")
    .translated([half, 0.0, 0.0])
}

fn long_edge_id(body: &Body, expected_len: f64) -> EntityId {
    body.edges
        .iter()
        .find_map(|edge| {
            let CurveDef::Line {
                direction, length, ..
            } = body.curve(edge.curve)?
            else {
                return None;
            };
            (((direction.x * *length).abs() - expected_len).abs() <= 1e-3).then_some(edge.id)
        })
        .expect("long edge")
}

#[test]
fn svg_pdf_and_dxf_render_broken_shaft_true_dimension_and_bom_balloons_identically() {
    let tol = Tolerance::default();
    let shaft = horizontal_shaft(600.0, 20.0, tol);
    let collar_left = extrude(
        &Profile::rectangle(24.0, 24.0),
        Limit::offset(16.0),
        Limit::offset(16.0),
        tol,
    )
    .expect("collar")
    .translated([30.0, 0.0, 0.0]);
    let collar_right = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(14.0),
        Limit::offset(14.0),
        tol,
    )
    .expect("end cap")
    .translated([560.0, 0.0, 0.0]);

    let scene = [
        ("occ_shaft", &shaft),
        ("occ_collar", &collar_left),
        ("occ_cap", &collar_right),
    ];
    let bom: BTreeMap<String, (String, u32)> = [
        ("occ_shaft".to_owned(), ("def_shaft".to_owned(), 1)),
        ("occ_collar".to_owned(), ("def_collar".to_owned(), 2)),
        ("occ_cap".to_owned(), ("def_cap".to_owned(), 3)),
    ]
    .into_iter()
    .collect();

    let front_proj = project_scene(&scene, ProjectionView::Front, tol);
    let targets = vec![
        BomBalloonTarget {
            occurrence_id: "occ_shaft".to_owned(),
            definition_id: "def_shaft".to_owned(),
            item_number: 1,
        },
        BomBalloonTarget {
            occurrence_id: "occ_collar".to_owned(),
            definition_id: "def_collar".to_owned(),
            item_number: 2,
        },
        BomBalloonTarget {
            occurrence_id: "occ_cap".to_owned(),
            definition_id: "def_cap".to_owned(),
            item_number: 3,
        },
    ];
    let balloons = layout_bom_balloons(&front_proj, &targets, BalloonLayoutConfig::default())
        .expect("balloons");

    let seam = long_edge_id(&shaft, 600.0);
    let length_dim = DrawingAnnotation::new(AnnotationGeometry::Linear {
        start_mm: [0.0, 10.0],
        end_mm: [600.0, 10.0],
        offset_mm: [300.0, 28.0],
        value_mm: 600.0,
        label: "600.00".to_owned(),
    })
    .following(AssociativeTarget::entity("occ_shaft", seam));

    let mut annotations = vec![length_dim];
    annotations.extend(balloons.into_iter().map(DrawingAnnotation::new));

    let sheet = DrawingSheet::new(SheetSize::A3)
        .with_view(
            "front",
            DrawingViewSpec::Orthographic {
                view: StandardView::Front,
                placement: Placement::new([60.0, 100.0], 1.0),
                breaks: vec![BreakInterval::horizontal(
                    120.0,
                    480.0,
                    8.0,
                    BreakStyle::Zigzag,
                )],
            },
        )
        .with_annotations("front", annotations);

    let resolved = resolve_drawing_sheet_with_bom(&sheet, &scene, &bom, TitleBlock::default(), tol)
        .expect("resolve sheet");
    let view = &resolved.views[0];
    assert!(
        (view.size_mm()[0] - 248.0).abs() <= 1e-3,
        "broken view spans 248 mm, got {}",
        view.size_mm()[0]
    );

    // 1. SVG 1.1 parity & determinism
    let svg = svg_resolved_sheet(&resolved).expect("svg");
    assert_eq!(
        svg,
        svg_resolved_sheet(&resolved).expect("deterministic svg")
    );
    assert!(svg.contains("<g id=\"bom-balloons\""));
    assert!(svg.contains("<g id=\"callout\""));
    assert!(
        svg.contains(">600.00<"),
        "SVG displays true 600.00 dimension"
    );
    assert!(
        !svg.contains(">248.00<"),
        "SVG never displays shortened 248.00"
    );
    for item in ["1", "2", "3"] {
        assert!(
            svg.contains(&format!(">{item}</text>")),
            "SVG contains BOM balloon item {item}"
        );
    }

    // 2. Vector PDF 1.4 parity & determinism
    let pdf = pdf_resolved_sheet_bytes(&resolved).expect("pdf");
    assert!(pdf.starts_with(b"%PDF-1.4"));
    assert_eq!(
        pdf,
        pdf_resolved_sheet_bytes(&resolved).expect("deterministic pdf")
    );
    let stream = pdf_stream(&pdf);
    assert!(
        stream.contains("(600.00) Tj"),
        "PDF displays true 600.00 dimension"
    );
    assert!(
        !stream.contains("(248.00) Tj"),
        "PDF never displays shortened 248.00"
    );
    for item in ["1", "2", "3"] {
        assert!(
            stream.contains(&format!("({item}) Tj")),
            "PDF contains BOM balloon item {item}"
        );
    }

    // 3. DXF R12 (AC1009) parity, round-trip parse & exact shortened span
    let dxf = dxf_resolved_sheet_text(&resolved).expect("dxf");
    assert_eq!(
        dxf,
        dxf_resolved_sheet_text(&resolved).expect("deterministic dxf")
    );
    let parsed = read_dxf_str(&dxf).expect("dxf parses back");
    assert_eq!(parsed.acad_version, "AC1009");

    let balloon_circles = parsed
        .entities
        .iter()
        .filter(|e| matches!(e, DxfEntity::Circle { layer, .. } if layer == LAYER_DIMENSIONS))
        .count();
    assert_eq!(balloon_circles, 3, "DXF contains 3 BOM balloon circles");

    let callout_lines = parsed
        .entities
        .iter()
        .filter(|e| matches!(e, DxfEntity::Line { layer, .. } if layer == LAYER_CALLOUT))
        .count();
    assert!(
        callout_lines >= 6,
        "DXF emits zigzag break-line segments on CALLOUT layer, got {callout_lines}"
    );

    let dxf_texts: Vec<&str> = parsed
        .entities
        .iter()
        .filter_map(|e| match e {
            DxfEntity::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        dxf_texts.contains(&"600.00"),
        "DXF contains true unshortened 600.00: {dxf_texts:?}"
    );
    assert!(!dxf_texts.contains(&"248.00"));
    for item in ["1", "2", "3"] {
        assert!(
            dxf_texts.contains(&item),
            "DXF contains BOM balloon item {item}: {dxf_texts:?}"
        );
    }

    // Verify DXF visible/silhouette curves span the shortened 248.0 mm shaft width.
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    for entity in &parsed.entities {
        if let DxfEntity::Line { layer, start, end } = entity
            && layer == LAYER_SILHOUETTE
        {
            min_x = min_x.min(start[0]).min(end[0]);
            max_x = max_x.max(start[0]).max(end[0]);
        }
    }
    assert!(
        ((max_x - min_x) - 248.0).abs() <= 1e-3,
        "DXF shortened shaft spans 248.0 mm, got {}",
        max_x - min_x
    );
}
