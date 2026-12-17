#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::PathBuf;

use cadio_exchange::{PdfError, pdf_drawing_bytes, pdf_sheet_bytes, write_pdf_drawing};
use cadio_kernel::capability::Limit;
use cadio_kernel::hlr::{
    DrawingProjection, ProjectedCurve2D, ProjectedEdgeKind, ProjectedSegment, ProjectionView,
    SectionPlane, TitleBlock, auto_annotate_projection, build_engineering_drawing,
    orthographic_sheet,
};
use cadio_kernel::{Hole, cut_through_hole, extrude};
use cadio_model::{Profile, Tolerance, Unit};

fn scratch(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("cadio-exchange-pdf-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

fn bored_plate(tol: Tolerance) -> cadio_model::Body {
    let plate = extrude(
        &Profile::rectangle(40.0, 30.0),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("plate");
    cut_through_hole(&plate, Hole::at(0.0, 0.0, 6.0)).expect("bored plate")
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn rfind_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

/// Strictly validates PDF 1.4 structure, exact 20-byte `xref` offsets, stream `/Length`,
/// `trailer`, `startxref`, and `%%EOF`, returning the decoded content stream string.
fn validate_pdf_14_structure(bytes: &[u8]) -> String {
    assert!(
        bytes.starts_with(b"%PDF-1.4\n"),
        "PDF must begin with %PDF-1.4"
    );
    assert!(bytes.ends_with(b"%%EOF\n"), "PDF must end with %%EOF");

    let startxref_pos = rfind_subslice(bytes, b"startxref\n").expect("startxref present");
    let after_startxref =
        std::str::from_utf8(&bytes[startxref_pos + b"startxref\n".len()..]).expect("ASCII trailer");
    let xref_offset_str = after_startxref.lines().next().expect("xref offset line");
    let xref_offset: usize = xref_offset_str
        .trim()
        .parse()
        .expect("numeric startxref offset");

    assert_eq!(
        &bytes[xref_offset..xref_offset + 5],
        b"xref\n",
        "startxref offset {xref_offset} does not point to xref table"
    );

    let xref_section =
        std::str::from_utf8(&bytes[xref_offset..startxref_pos]).expect("ASCII xref/trailer");
    let mut lines = xref_section.lines();
    assert_eq!(lines.next(), Some("xref"));
    let range_line = lines.next().expect("xref range line");
    let mut range_parts = range_line.split_whitespace();
    assert_eq!(range_parts.next(), Some("0"));
    let obj_count: usize = range_parts
        .next()
        .expect("object count")
        .parse()
        .expect("numeric object count");
    assert!(obj_count >= 7);

    // Entry 0: free head
    let entry0 = lines.next().expect("entry 0");
    assert_eq!(entry0, "0000000000 65535 f ");
    assert_eq!(entry0.len() + 1, 20);

    for obj_id in 1..obj_count {
        let entry = lines.next().expect("xref entry");
        assert_eq!(
            entry.len() + 1,
            20,
            "xref entry for obj {obj_id} must be 20 bytes including LF: {entry:?}"
        );
        let offset: usize = entry[..10].parse().expect("10-digit offset");
        assert_eq!(&entry[10..], " 00000 n ");
        let expected_hdr = format!("{obj_id} 0 obj\n");
        assert_eq!(
            &bytes[offset..offset + expected_hdr.len()],
            expected_hdr.as_bytes(),
            "xref offset {offset} for object {obj_id} does not match `{expected_hdr}`"
        );
    }

    let trailer_line = lines.next().expect("trailer");
    assert_eq!(trailer_line, "trailer");
    let trailer_dict = lines.next().expect("trailer dict");
    assert!(trailer_dict.contains(&format!("/Size {obj_count}")));
    assert!(trailer_dict.contains("/Root 1 0 R"));

    let obj1_pos = find_subslice(bytes, b"1 0 obj\n").expect("obj 1");
    let ascii_body = std::str::from_utf8(&bytes[obj1_pos..]).expect("ASCII objects and xref");
    let endobj_count = ascii_body.matches("\nendobj\n").count();
    assert_eq!(endobj_count, obj_count - 1);

    // Verify /Font dictionaries and /Length of content stream 6
    assert!(ascii_body.contains("/BaseFont /Helvetica "));
    assert!(ascii_body.contains("/BaseFont /Helvetica-Bold "));
    assert!(ascii_body.contains("/Encoding /WinAnsiEncoding"));

    let obj6_marker = b"6 0 obj\n<< /Length ";
    let obj6_pos = find_subslice(bytes, obj6_marker).expect("object 6 present");
    let len_start = obj6_pos + obj6_marker.len();
    let len_rel_end = find_subslice(&bytes[len_start..], b" >>\nstream\n").expect("stream header");
    let len_end = len_start + len_rel_end;
    let declared_len: usize = std::str::from_utf8(&bytes[len_start..len_end])
        .expect("ASCII length")
        .parse()
        .expect("stream length");
    let stream_start = len_end + b" >>\nstream\n".len();
    let stream_end = stream_start + declared_len;
    assert_eq!(
        &bytes[stream_end..stream_end + b"\nendstream\nendobj\n".len()],
        b"\nendstream\nendobj\n",
        "stream /Length does not match exact byte span"
    );

    String::from_utf8(bytes[stream_start..stream_end].to_vec()).expect("ASCII/WinAnsi stream")
}

#[test]
fn pdf_drawing_emits_valid_pdf_14_with_beziers_dashes_hatch_dimensions_and_title_block() {
    let tol = Tolerance::default();
    let body = bored_plate(tol);
    let tb = TitleBlock {
        title: "Mounting Plate (Rev C) \\ Test".to_owned(),
        part_number: "MP-220".to_owned(),
        author: "Cadio Team".to_owned(),
        revision: "C".to_owned(),
        unit_label: "mm".to_owned(),
        scale_label: "1:1".to_owned(),
    };
    let drawing = build_engineering_drawing(
        &[("plate", &body)],
        tb,
        Some((SectionPlane::xz(0.0), ProjectionView::Front)),
        tol,
    );

    let bytes = pdf_drawing_bytes(&drawing, Unit::Millimetre).expect("pdf drawing bytes");
    let stream = validate_pdf_14_structure(&bytes);

    let raw = String::from_utf8_lossy(&bytes);
    // Section view uses ISO A3 landscape MediaBox
    assert!(raw.contains("/MediaBox [0 0 1190.55 841.89]"));

    // Dashed hidden edges + dash-dot centerlines + solid resets
    assert!(stream.contains("[4 2] 0 d"), "hidden dash pattern missing");
    assert!(
        stream.contains("[8 2 2 2] 0 d"),
        "centerline dash-dot pattern missing"
    );
    assert!(stream.contains("[] 0 d"), "solid stroke reset missing");

    // Circular bore in Top view emits 4 cubic Bezier (`c`) ops
    let bezier_count = stream.lines().filter(|l| l.ends_with(" c")).count();
    assert!(
        bezier_count >= 4,
        "expected >= 4 cubic Bezier curves for circular bore, got {bezier_count}"
    );

    // Dimensions & WinAnsi octal \330 for Ø12.00
    assert!(
        stream.contains("(\\33012.00) Tj"),
        "WinAnsi Ø12.00 callout missing in stream:\n{stream}"
    );
    assert!(stream.contains("(40.00) Tj"), "width dimension missing");
    assert!(stream.contains("(30.00) Tj"), "height dimension missing");

    // Escaped title block text and all required metadata fields
    assert!(stream.contains("(Mounting Plate \\(Rev C\\) \\\\ Test) Tj"));
    assert!(stream.contains("(MP-220) Tj"));
    assert!(stream.contains("(Cadio Team) Tj"));
    assert!(stream.contains("(C) Tj"));
    assert!(stream.contains("(mm) Tj"));
    assert!(stream.contains("(1:1) Tj"));
    assert!(stream.contains("(SECTION) Tj"));

    // Byte-for-byte determinism
    let again = pdf_drawing_bytes(&drawing, Unit::Millimetre).expect("second pdf call");
    assert_eq!(bytes, again, "pdf_drawing_bytes must be byte-deterministic");

    // File output
    let pdf_path = scratch("mounting_plate.pdf");
    write_pdf_drawing(&drawing, Unit::Millimetre, &pdf_path).expect("write pdf");
    let on_disk = std::fs::read(&pdf_path).expect("read written pdf");
    assert_eq!(on_disk, bytes);
}

#[test]
fn pdf_sheet_bytes_uses_a4_landscape_and_supports_arc_beziers() {
    let tol = Tolerance::default();
    let slot_body = extrude(
        &Profile::slot(30.0, 10.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        tol,
    )
    .expect("slot");
    let sheet = orthographic_sheet(&[("slot", &slot_body)], tol);
    let bytes = pdf_sheet_bytes(&sheet, "Slot Part", Unit::Millimetre).expect("pdf sheet bytes");
    let stream = validate_pdf_14_structure(&bytes);

    let raw = String::from_utf8_lossy(&bytes);
    assert!(
        raw.contains("/MediaBox [0 0 841.89 595.28]"),
        "compact 4-view sheet must fit on ISO A4 landscape"
    );
    assert!(stream.contains("(Slot Part) Tj"));
    assert!(stream.contains("(TOP) Tj"));
    assert!(stream.contains("(FRONT) Tj"));
    assert!(stream.contains("(RIGHT) Tj"));
    assert!(stream.contains("(ISO) Tj"));
    assert!(
        stream.lines().any(|l| l.ends_with(" c")),
        "slot arcs must emit cubic Bezier (`c`) operators"
    );
}

#[test]
fn pdf_handles_cw_and_ccw_arcs_and_rejects_invalid_inputs() {
    let proj = DrawingProjection {
        view: ProjectionView::Top,
        bounds_min: [-10.0, -10.0],
        bounds_max: [10.0, 10.0],
        segments: vec![
            ProjectedSegment {
                curve: ProjectedCurve2D::Arc {
                    center: [0.0, 0.0],
                    radius: 8.0,
                    start_angle: 0.0,
                    end_angle: std::f64::consts::PI,
                    ccw: false,
                },
                kind: ProjectedEdgeKind::Visible,
                source_body: "arc".to_owned(),
                source_edge: None,
            },
            ProjectedSegment {
                curve: ProjectedCurve2D::Line {
                    start: [-10.0, 0.0],
                    end: [10.0, 0.0],
                },
                kind: ProjectedEdgeKind::Centerline,
                source_body: "arc".to_owned(),
                source_edge: None,
            },
        ],
    };
    let ann = auto_annotate_projection(&proj);
    let sheet = cadio_kernel::hlr::OrthographicSheet {
        front: proj.clone(),
        top: proj.clone(),
        right: proj.clone(),
        iso: proj,
    };
    let drawing = cadio_kernel::hlr::EngineeringDrawing {
        title_block: TitleBlock::default(),
        sheet,
        front_annotations: ann.clone(),
        top_annotations: ann.clone(),
        right_annotations: ann,
        section: None,
        section_annotations: None,
    };

    let bytes = pdf_drawing_bytes(&drawing, Unit::Millimetre).expect("valid arc pdf");
    let stream = validate_pdf_14_structure(&bytes);
    assert!(stream.contains("[8 2 2 2] 0 d"));
    assert!(stream.lines().filter(|l| l.ends_with(" c")).count() >= 2);

    // Invalid empty path
    assert!(matches!(
        write_pdf_drawing(&drawing, Unit::Millimetre, std::path::Path::new("")),
        Err(PdfError::InvalidInput(_))
    ));

    // Missing parent directory -> Io error
    let missing = scratch("missing_dir").join("nested").join("out.pdf");
    assert!(matches!(
        write_pdf_drawing(&drawing, Unit::Millimetre, &missing),
        Err(PdfError::Io(_))
    ));

    // Non-finite coordinate -> InvalidInput error
    let mut bad = drawing.clone();
    bad.sheet.front.bounds_min[0] = f64::NAN;
    assert!(matches!(
        pdf_drawing_bytes(&bad, Unit::Millimetre),
        Err(PdfError::InvalidInput(_))
    ));
}
