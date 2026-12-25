//! Resolved-sheet export: DXF layers and linetypes, SVG layers, and vector PDF 1.4 fidelity.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_exchange::{
    DxfEntity, LAYER_CALLOUT, LAYER_CENTER, LAYER_DIMENSIONS, LAYER_GDT, LAYER_HATCH, LAYER_HIDDEN,
    LAYER_SHEET, LAYER_SILHOUETTE, dxf_resolved_sheet_text, pdf_resolved_sheet_bytes, read_dxf_str,
    svg_resolved_sheet, write_dxf_resolved_sheet, write_pdf_resolved_sheet,
    write_svg_resolved_sheet,
};
use cadio_kernel::capability::Limit;
use cadio_kernel::hlr::{
    ProjectionView, ResolvedSheet, TitleBlock, project_body, resolve_drawing_sheet,
};
use cadio_kernel::{Hole, cut_through_hole, extrude};
use cadio_model::drawing::{
    AnnotationGeometry, AssociativeTarget, DatumSymbol, DetailCrop, DrawingAnnotation,
    DrawingSheet, DrawingViewSpec, LinetypeSemantic, Placement, SheetSize, StandardView,
    ToleranceSpec,
};
use cadio_model::{Body, CurveDef, EntityId, Profile, Tolerance, Unit};
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "cadio-exchange-sheet-{}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

fn plate_with_bore(tol: Tolerance) -> Body {
    let plate = extrude(
        &Profile::rectangle(40.0, 30.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("plate");
    cut_through_hole(&plate, Hole::at(0.0, 0.0, 4.0)).expect("bored plate")
}

fn bore_rim(body: &Body) -> EntityId {
    body.edges
        .iter()
        .find(|edge| matches!(body.curve(edge.curve), Some(CurveDef::Circle { .. })))
        .map(|edge| edge.id)
        .expect("the bore states a circular rim")
}

fn title() -> TitleBlock {
    TitleBlock {
        title: "BORED PLATE".to_owned(),
        part_number: "CADIO-38".to_owned(),
        author: "Cadio".to_owned(),
        revision: "B".to_owned(),
        unit_label: "mm".to_owned(),
        scale_label: "1:1".to_owned(),
    }
}

/// A sheet holding an orthographic front view, a section, an auxiliary view, a detail with a
/// circular crop, associative dimensions with both tolerance shapes, and datum flags A and B.
fn production_sheet(body: &Body) -> DrawingSheet {
    let rim = bore_rim(body);
    let diameter = DrawingAnnotation::new(AnnotationGeometry::Diameter {
        center_mm: [0.0, 0.0],
        radius_mm: 4.0,
        leader_angle: std::f64::consts::FRAC_PI_4,
        value_mm: 8.0,
        label: "Ø8.00".to_owned(),
    })
    .with_tolerance(ToleranceSpec::Symmetric { plus_minus: 0.05 })
    .with_datums([
        DatumSymbol {
            label: 'A',
            anchor_mm: [10.0, 5.0],
        },
        DatumSymbol {
            label: 'B',
            anchor_mm: [20.0, 5.0],
        },
    ])
    .following(AssociativeTarget::entity("plate", rim));

    let width = DrawingAnnotation::new(AnnotationGeometry::Linear {
        start_mm: [-20.0, 5.0],
        end_mm: [20.0, 5.0],
        offset_mm: [0.0, 9.0],
        value_mm: 40.0,
        label: "40.00".to_owned(),
    })
    .with_tolerance(ToleranceSpec::Limits {
        upper: 40.08,
        lower: 39.95,
    });

    DrawingSheet::new(SheetSize::A3)
        .with_view(
            "front",
            DrawingViewSpec::Orthographic {
                view: StandardView::Front,
                placement: Placement::new([30.0, 40.0], 1.0),
                breaks: Vec::new(),
            },
        )
        .with_view(
            "section",
            DrawingViewSpec::Section {
                plane_origin_mm: [0.0, 0.0, 0.0],
                plane_normal: [0.0, 1.0, 0.0],
                direction: [0.0, -1.0, 0.0],
                up: [0.0, 0.0, 1.0],
                placement: Placement::new([30.0, 130.0], 1.0),
                label: "SECTION A-A".to_owned(),
            },
        )
        .with_view(
            "aux",
            DrawingViewSpec::Auxiliary {
                direction: [-1.0, -1.0, 0.0],
                up: Some([0.0, 0.0, 1.0]),
                placement: Placement::new([140.0, 40.0], 1.0),
                label: "AUX A".to_owned(),
            },
        )
        .with_view(
            "detail",
            DrawingViewSpec::Detail {
                parent: "front".to_owned(),
                crop: DetailCrop::Circular {
                    center_mm: [0.0, 0.0],
                    radius_mm: 8.0,
                },
                placement: Placement::new([240.0, 40.0], 2.0),
                label: "DETAIL A".to_owned(),
            },
        )
        .with_annotations(
            "front",
            [
                diameter,
                width,
                DrawingAnnotation::new(AnnotationGeometry::CenterMark {
                    center_mm: [0.0, 0.0],
                    radius_mm: 6.0,
                }),
            ],
        )
        .with_annotations(
            "detail",
            [DrawingAnnotation::new(AnnotationGeometry::LeaderNote {
                anchor_mm: [0.0, 4.0],
                knee_mm: [10.0, 9.0],
                text: "DEBURR".to_owned(),
            })],
        )
}

fn resolved() -> ResolvedSheet {
    let tol = Tolerance::default();
    let body = plate_with_bore(tol);
    resolve_drawing_sheet(&production_sheet(&body), &[("plate", &body)], title(), tol)
        .expect("resolved sheet")
}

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

#[test]
fn dxf_resolved_sheet_uses_one_layer_per_linetype_semantic() {
    let sheet = resolved();
    let text = dxf_resolved_sheet_text(&sheet).expect("dxf text");
    let parsed = read_dxf_str(&text).expect("dxf parses back");
    assert_eq!(parsed.acad_version, "AC1009");
    assert_eq!(parsed.unit, Some(Unit::Millimetre));

    // The layer table states every semantic layer the sheet draws on.
    for layer in [
        LAYER_SILHOUETTE,
        LAYER_HIDDEN,
        LAYER_CENTER,
        LAYER_HATCH,
        LAYER_DIMENSIONS,
        LAYER_CALLOUT,
        LAYER_GDT,
        LAYER_SHEET,
    ] {
        assert!(
            parsed.layers.iter().any(|record| record.name == layer),
            "the DXF layer table states `{layer}`"
        );
    }
    // Linetypes carry the weight and pattern each semantic means.
    let linetype_of = |name: &str| {
        parsed
            .layers
            .iter()
            .find(|layer| layer.name == name)
            .map(|layer| layer.linetype.clone())
            .expect("layer present")
    };
    assert_eq!(linetype_of(LAYER_HIDDEN), "DASHED");
    assert_eq!(linetype_of(LAYER_CENTER), "CENTER");
    assert_eq!(linetype_of(LAYER_SILHOUETTE), "CONTINUOUS");
    assert!(parsed.linetypes.contains(&"DASHED".to_owned()));
    assert!(parsed.linetypes.contains(&"CENTER".to_owned()));

    // Every semantic the resolved sheet states reached the DXF on its own layer.
    let expected: Vec<&str> = sheet
        .views
        .iter()
        .flat_map(|view| view.curves.iter())
        .map(|curve| cadio_exchange::layer_for_linetype(curve.linetype))
        .collect();
    for layer in expected {
        assert!(
            parsed.entities.iter().any(|entity| entity.layer() == layer),
            "a resolved `{layer}` curve is written to that layer"
        );
    }

    // The title block, view labels, callouts and datum flags all reach the file as text.
    let texts: Vec<&str> = parsed
        .entities
        .iter()
        .filter_map(|entity| match entity {
            DxfEntity::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"BORED PLATE"));
    assert!(texts.contains(&"CADIO-38"));
    assert!(texts.contains(&"FRONT"));
    assert!(texts.contains(&"SECTION A-A"));
    assert!(texts.contains(&"AUX A"));
    assert!(texts.contains(&"DETAIL A"));
    assert!(texts.contains(&"A"), "datum A reaches the sheet");
    assert!(texts.contains(&"B"), "datum B reaches the sheet");
    assert!(texts.contains(&"DEBURR"));
    // Tolerances are stated in 7-bit ASCII on a DXF R12 file.
    assert!(
        texts
            .iter()
            .any(|text| text.starts_with("%%c") && text.contains("+/-0.05")),
        "the diameter dimension states its symmetric tolerance: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text.contains("39.95") && text.contains("40.08")),
        "the linear dimension states its limits: {texts:?}"
    );

    // Exact sheet millimetres: the border spans exactly the A3 trim size.
    let border = parsed
        .entities
        .iter()
        .filter_map(|entity| match entity {
            DxfEntity::Line { layer, start, end } if layer == LAYER_SHEET => Some((*start, *end)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(border.iter().any(|(start, end)| {
        start[0] == 0.0 && start[1] == 0.0 && end[0] == 420.0 && end[1] == 0.0
    }));
    assert!(border.iter().any(|(start, end)| {
        start[0] == 420.0 && start[1] == 0.0 && end[0] == 420.0 && end[1] == 297.0
    }));

    // Determinism: the same resolved sheet states the same bytes.
    assert_eq!(text, dxf_resolved_sheet_text(&sheet).unwrap());
}

#[test]
fn dxf_resolved_sheet_round_trips_through_the_reader_in_exact_millimetres() {
    let sheet = resolved();
    let path = scratch("production.dxf");
    write_dxf_resolved_sheet(&sheet, &path).expect("write resolved dxf");
    let parsed = cadio_exchange::read_dxf(&path).expect("read resolved dxf");
    assert_eq!(parsed.unit, Some(Unit::Millimetre));

    // The callout circle around the detail crop is 8 mm radius in the parent's sheet space.
    let callout_circles: Vec<f64> = parsed
        .entities
        .iter()
        .filter_map(|entity| match entity {
            DxfEntity::Circle { layer, radius, .. } if layer == LAYER_CALLOUT => Some(*radius),
            _ => None,
        })
        .collect();
    assert_eq!(callout_circles.len(), 1, "one circular detail callout");
    assert!((callout_circles[0] - 8.0).abs() < 1e-9);

    // Datum flags are closed four-vertex polylines on the GD&T layer.
    let datum_boxes = parsed
        .entities
        .iter()
        .filter(|entity| {
            matches!(entity, DxfEntity::LwPolyline { layer, closed, vertices }
                if layer == LAYER_GDT && *closed && vertices.len() == 4)
        })
        .count();
    assert_eq!(datum_boxes, 2, "datum flags A and B each state a box");

    // The detail view's hatched geometry and the section's hatching share the HATCH layer.
    assert!(
        parsed
            .entities
            .iter()
            .any(|entity| entity.layer() == LAYER_HATCH),
        "the section states hatch lines"
    );
    // The bore's hidden generators reached the HIDDEN layer.
    assert!(
        parsed
            .entities
            .iter()
            .any(|entity| entity.layer() == LAYER_HIDDEN)
    );

    // A resolved sheet is in millimetres, and the file says so: `$INSUNITS` is mm, never a
    // second unit that would silently rescale the numbers.
    assert_eq!(parsed.unit, Some(Unit::Millimetre));
}

#[test]
fn svg_resolved_sheet_states_every_layer_in_physical_millimetres() {
    let sheet = resolved();
    let text = svg_resolved_sheet(&sheet).expect("svg sheet");
    assert!(text.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));

    // The physical page is exactly the A3 trim size.
    assert!(text.contains("width=\"420mm\""), "A3 width in millimetres");
    assert!(
        text.contains("height=\"297mm\""),
        "A3 height in millimetres"
    );
    assert!(text.contains("viewBox=\"0 0 420 297\""));

    // One `<g>` layer per linetype semantic a sheet can state.
    for layer in [
        "visible",
        "hidden",
        "centerline",
        "hatch",
        "dimensions",
        "gdt",
        "callout",
    ] {
        assert!(
            text.contains(&format!("<g id=\"{layer}\"")),
            "SVG layer `{layer}`"
        );
    }
    // The hidden layer states its dash pattern, and the centerline its dash-dot.
    assert!(text.contains("stroke-dasharray=\"3,2\""));
    assert!(text.contains("stroke-dasharray=\"6,1.5,1.5,1.5\""));

    // Text content: title block, view labels, callouts, datum flags, tolerances.
    for expected in [
        "BORED PLATE",
        "CADIO-38",
        "FRONT",
        "AUX A",
        "DETAIL A",
        "DEBURR",
        "±0.05",
        "39.95",
        "40.08",
    ] {
        assert!(text.contains(expected), "SVG states `{expected}`");
    }
    // The diameter leader is a real callout, not a bare number.
    assert!(
        text.contains("Ø8.00 ±0.05"),
        "the toleranced diameter label"
    );
    // Datum letters A and B are drawn as their own text tags.
    assert!(text.matches(">A</text>").count() >= 1);
    assert!(text.matches(">B</text>").count() >= 1);

    // Determinism: the same resolved sheet states the same bytes.
    assert_eq!(text, svg_resolved_sheet(&sheet).unwrap());
}

#[test]
fn pdf_resolved_sheet_is_a_valid_pdf_14_on_the_sheet_trim_size() {
    let sheet = resolved();
    let bytes = pdf_resolved_sheet_bytes(&sheet).expect("pdf bytes");
    assert!(bytes.starts_with(b"%PDF-1.4\n"));
    assert!(bytes.ends_with(b"%%EOF\n"));

    // The page is the A3 trim size in points: 420 mm and 297 mm.
    let expected_w = 420.0 * 72.0 / 25.4;
    let expected_h = 297.0 * 72.0 / 25.4;
    let head = String::from_utf8_lossy(&bytes[..4096.min(bytes.len())]).into_owned();
    let media = head
        .lines()
        .find(|line| line.contains("/MediaBox"))
        .expect("MediaBox present");
    let box_part = media
        .split("/MediaBox")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .expect("MediaBox array");
    let numbers: Vec<f64> = box_part
        .split_whitespace()
        .map(|token| token.trim_start_matches('['))
        .filter(|token| !token.is_empty())
        .map(|token| token.parse::<f64>().expect("numeric MediaBox entry"))
        .collect();
    assert_eq!(
        numbers.len(),
        4,
        "MediaBox states four numbers: {numbers:?}"
    );
    assert_eq!(numbers[0], 0.0);
    assert_eq!(numbers[1], 0.0);
    assert!(
        (numbers[2] - expected_w).abs() < 0.01,
        "page width {numbers:?}"
    );
    assert!(
        (numbers[3] - expected_h).abs() < 0.01,
        "page height {numbers:?}"
    );

    // A strict xref check: every offset points at its own object header.
    let startxref_at = bytes
        .windows(b"startxref\n".len())
        .rposition(|w| w == b"startxref\n")
        .expect("startxref");
    let tail = std::str::from_utf8(&bytes[startxref_at + b"startxref\n".len()..]).expect("ASCII");
    let xref_offset: usize = tail
        .lines()
        .next()
        .expect("xref offset line")
        .trim()
        .parse()
        .expect("numeric offset");
    assert_eq!(&bytes[xref_offset..xref_offset + 5], b"xref\n");
    let xref_end = startxref_at;
    let xref = std::str::from_utf8(&bytes[xref_offset..xref_end]).expect("ASCII xref");
    let mut lines = xref.lines();
    assert_eq!(lines.next(), Some("xref"));
    let count: usize = lines
        .next()
        .expect("range line")
        .split_whitespace()
        .nth(1)
        .expect("object count")
        .parse()
        .expect("numeric count");
    assert!(count >= 7);
    assert_eq!(lines.next(), Some("0000000000 65535 f "));
    for id in 1..count {
        let entry = lines.next().expect("xref entry");
        assert_eq!(entry.len() + 1, 20, "20-byte xref entry: {entry:?}");
        let offset: usize = entry[..10].parse().expect("10-digit offset");
        let header = format!("{id} 0 obj\n");
        assert_eq!(
            &bytes[offset..offset + header.len()],
            header.as_bytes(),
            "object {id} offset"
        );
    }

    // The content stream draws each linetype band with its own operator and dash pattern.
    let stream = pdf_stream(&bytes);
    assert!(stream.contains("[4 2] 0 d"), "hidden dashes");
    assert!(stream.contains("[8 2 2 2] 0 d"), "centerline dash-dot");
    assert!(stream.contains("1 J 1 j"), "visible round caps");
    // Circles and arcs are cubic Beziers, so the section and detail stay vector.
    let beziers = stream.lines().filter(|line| line.ends_with(" c")).count();
    assert!(beziers >= 4, "curves stay vector Beziers, found {beziers}");
    // Text: the title block, view labels, callouts and toleranced dimensions.
    for expected in [
        "BORED PLATE",
        "CADIO-38",
        "FRONT",
        "AUX A",
        "DETAIL A",
        "DEBURR",
    ] {
        assert!(stream.contains(expected), "PDF states `{expected}`");
    }
    // WinAnsi encoding: `Ø` is octal `\\330` and `±` is octal `\\261`.
    assert!(
        stream.contains("\\3308.00 \\2610.05"),
        "the diameter dimension states Ø and ± in WinAnsi: {stream}"
    );
    assert!(stream.contains("39.95") && stream.contains("40.08"));

    // Determinism: the same sheet states the same bytes.
    assert_eq!(bytes, pdf_resolved_sheet_bytes(&sheet).unwrap());
}

#[test]
fn resolved_sheet_writers_refuse_empty_inputs_and_bad_paths() {
    use cadio_exchange::{DxfError, PdfSheetError, SvgSheetError};
    let sheet = resolved();

    // An empty sheet size is refused by every writer rather than drawn at a guessed size.
    let mut broken = sheet.clone();
    broken.size_mm = [0.0, 297.0];
    assert!(dxf_resolved_sheet_text(&broken).is_err());
    assert!(svg_resolved_sheet(&broken).is_err());
    assert!(pdf_resolved_sheet_bytes(&broken).is_err());

    let mut non_finite = sheet.clone();
    non_finite.views[0].bounds_mm.0[0] = f64::NAN;
    assert!(dxf_resolved_sheet_text(&non_finite).is_err());
    assert!(svg_resolved_sheet(&non_finite).is_err());
    assert!(matches!(
        pdf_resolved_sheet_bytes(&non_finite),
        Err(PdfSheetError::Invalid(_))
    ));

    assert!(matches!(
        write_pdf_resolved_sheet(&sheet, std::path::Path::new("")),
        Err(PdfSheetError::Invalid(_))
    ));
    let missing = scratch("missing").join("nested").join("sheet.pdf");
    assert!(matches!(
        write_pdf_resolved_sheet(&sheet, &missing),
        Err(PdfSheetError::Io(_))
    ));
    assert!(matches!(
        write_dxf_resolved_sheet(&broken, &scratch("bad.dxf")),
        Err(DxfError::InvalidProfile(_))
    ));
    assert!(matches!(
        write_svg_resolved_sheet(&broken, &scratch("bad.svg")),
        Err(SvgSheetError::Invalid(_))
    ));

    // A projection from the kernel keeps its own semantics, so writers see one truth.
    let body = plate_with_bore(Tolerance::default());
    let front = project_body(&body, "plate", ProjectionView::Front, Tolerance::default());
    assert!(front.segments.iter().any(|segment| {
        cadio_exchange::layer_for_linetype(cadio_kernel::hlr::linetype_of(segment.kind))
            == LAYER_HIDDEN
    }));
    assert_eq!(
        cadio_exchange::layer_for_linetype(LinetypeSemantic::Callout),
        LAYER_CALLOUT
    );
    assert_eq!(
        cadio_exchange::layer_for_linetype(LinetypeSemantic::VisibleThick),
        LAYER_SILHOUETTE
    );
}
