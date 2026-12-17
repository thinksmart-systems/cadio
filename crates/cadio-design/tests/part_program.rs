//! A part lowers to the document program, with its identity and its source line.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_design::{FeatureError, Part, inches, mm};
use cadio_model::{Document, Unit};

fn body(width: f64) -> cadio_model::commands::Command {
    cadio_model::commands::Command::CreateBody(cadio_model::commands::CreateBodyParams {
        width,
        ..Default::default()
    })
}

#[test]
fn a_part_lowers_to_records_with_its_identity_and_line() {
    let part = Part::new("frame")
        .feature("wall", body(120.0))
        .expect("the wall")
        .feature("usb", body(9.0))
        .expect("two distinct ids");

    let text = part.text(Unit::Millimetre);
    assert!(text.starts_with("# cadio-document 2\n"), "{text}");
    // A typed command writes every parameter it carries, defaults included, so the record
    // states what the part is rather than relying on a reader's defaults.
    assert!(
        text.contains("+ frame/wall doc.create_body {") && text.contains("\"width\":120.0"),
        "{text}"
    );
    assert!(text.contains("@ "), "{text}");

    let reopened = Document::parse(&text).expect("the emitted program parses");
    let ids: Vec<&str> = reopened.program.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["frame/wall", "frame/usb"]);
    assert!(reopened.program.iter().all(|record| record.at.is_some()));
}

#[test]
fn a_duplicate_names_the_line_it_first_appeared_on() {
    let part = Part::new("frame")
        .feature("usb", body(20.0))
        .expect("the first one");
    let first = part.features()[0].at.clone();

    let error = part.feature("usb", body(20.0)).unwrap_err();
    let FeatureError::Duplicate(error) = &error else {
        panic!("expected a duplicate, got {error:?}");
    };
    assert_eq!(error.part, "frame");
    assert_eq!(error.feature, "usb");
    assert_eq!(error.first.as_ref(), Some(&first));
    let second = error
        .second
        .clone()
        .expect("the repeating statement's line");
    assert!(second.line > first.line, "{second:?} after {first:?}");
    assert_eq!(
        error.to_string(),
        format!(
            "`frame/usb`: an id is unique within its part (first at {first}, again at {second})"
        )
    );
}

/// A feature built inside a loop records the statement's own line, which is the same line on
/// every iteration: one statement builds one feature per turn. The loop's line is what the
/// editor reports as the target (see `source_edits.rs`).
#[test]
fn a_feature_built_in_a_loop_records_one_line_for_every_iteration() {
    let mut part = Part::new("back_cover");
    for i in 0..4 {
        part = part
            .feature(&format!("boss_{i}"), body(3.0))
            .expect("one id per iteration");
    }
    let lines: Vec<u32> = part.features().iter().map(|f| f.at.line).collect();
    assert_eq!(lines.len(), 4);
    assert!(
        lines.windows(2).all(|pair| pair[0] == pair[1]),
        "every iteration records the same statement: {lines:?}"
    );
}

#[test]
fn a_length_lowers_into_the_document_unit() {
    assert!((inches(1.0).in_unit(Unit::Millimetre) - 25.4).abs() < 1e-12);
    assert!((mm(25.4).in_unit(Unit::Inch) - 1.0).abs() < 1e-12);
    assert!((mm(1.0).in_unit(Unit::Centimetre) - 0.1).abs() < 1e-12);
}

/// The program is a function of the source: building the same design twice emits the same
/// bytes, so an id that derived from a clock or a random draw fails the gate.
#[test]
fn two_builds_of_the_same_source_emit_the_same_bytes() {
    fn frame() -> Part {
        Part::new("frame")
            .feature("wall", body(120.0))
            .expect("the wall")
            .feature("usb", body(9.0))
            .expect("the usb")
    }
    assert_eq!(
        frame().text(Unit::Millimetre),
        frame().text(Unit::Millimetre)
    );
}

/// The plane a source names is the plane the body is swept on, so the check answers about the
/// body the program describes.
#[test]
fn a_part_swept_on_xz_builds_a_body_on_that_plane() {
    let part = Part::new("frame")
        .feature(
            "wall",
            cadio_model::commands::Command::CreateBody(cadio_model::commands::CreateBodyParams {
                plane: Some("xz".to_owned()),
                ..Default::default()
            }),
        )
        .expect("the wall");
    let body = part.body().expect("the wall builds");
    let sweep = body.sweep.expect("a sweeps body");
    let normal = sweep.plane.normal;
    assert!(
        (normal.x).abs() < 1e-12 && (normal.y - 1.0).abs() < 1e-12 && (normal.z).abs() < 1e-12,
        "the sweep follows xz: {normal:?}"
    );
}
