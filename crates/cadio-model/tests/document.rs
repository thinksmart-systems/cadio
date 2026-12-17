#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeMap;

use cadio_model::{
    AnchorCurveKind, AnchorKind, AnchorSurfaceKind, Document, DocumentError, DocumentId, Record,
    SignatureAnchor, Unit,
};
use serde_json::json;

fn sample() -> Document {
    let mut document = Document::new(
        DocumentId::new("fx-1").expect("id"),
        "Fixture document",
        Unit::Millimetre,
    );
    document.push(
        Record::new(
            "f1",
            "doc.create_body",
            json!({"profile": "ring", "size": 100}),
        )
        .resolving("edges", ["e17".to_owned(), "e23".to_owned()]),
    );
    document.push(Record::new(
        "f2",
        "doc.set_feature",
        json!({"id": "f1", "size": 120}),
    ));
    document
}

#[test]
fn a_document_round_trips_through_text() {
    let document = sample();
    let text = document.to_text();
    let reread = Document::parse(&text).expect("parses");
    assert_eq!(reread, document);
}

#[test]
fn the_same_document_always_serialises_to_the_same_bytes() {
    let first = sample();
    // The same content, with the parameter object built in a different order.
    let mut program: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    program.insert("size".to_owned(), json!(100));
    program.insert("profile".to_owned(), json!("ring"));
    let mut second = Document::new(
        DocumentId::new("fx-1").expect("id"),
        "Fixture document",
        Unit::Millimetre,
    );
    second.push(
        Record::new("f1", "doc.create_body", json!(program))
            .resolving("edges", ["e17".to_owned(), "e23".to_owned()]),
    );
    second.push(Record::new(
        "f2",
        "doc.set_feature",
        json!({"id": "f1", "size": 120}),
    ));

    assert_eq!(first.to_text(), second.to_text());
    assert_eq!(first.digest(), second.digest());
}

#[test]
fn a_digest_names_a_version() {
    let document = sample();
    let digest = document.digest();
    assert_eq!(digest, document.digest(), "the digest is stable");
    assert_eq!(
        digest,
        Document::parse(&document.to_text())
            .expect("parses")
            .digest(),
        "and survives a round trip"
    );

    let mut changed = sample();
    changed.program[1].params["size"] = json!(121);
    assert_ne!(
        digest,
        changed.digest(),
        "a changed value is a changed version"
    );
}

#[test]
fn a_newer_schema_is_refused_with_both_versions() {
    let error = Document::parse("# cadio-document 3\n! id a\n! name b\n! units mm\n")
        .expect_err("a newer schema is not readable");
    assert_eq!(
        error,
        DocumentError::UnsupportedSchema {
            declared: "3".to_owned(),
            supported: 2,
            line: 1,
        }
    );
    assert_eq!(
        error.to_string(),
        "line 1: document schema 3 is not supported (this build reads 2)"
    );
}

/// The format moved to version 2 in place: the earlier version is refused, and the refusal
/// names what the file declares and what this build reads.
#[test]
fn an_earlier_schema_is_refused_naming_both_versions() {
    let error = Document::parse("# cadio-document 1\n! id a\n! name b\n! units mm\n")
        .expect_err("the earlier schema is not readable");
    assert_eq!(
        error,
        DocumentError::UnsupportedSchema {
            declared: "1".to_owned(),
            supported: 2,
            line: 1,
        }
    );
    assert_eq!(
        error.to_string(),
        "line 1: document schema 1 is not supported (this build reads 2)"
    );
}

/// A record names the design source statement it lowers from, so the window can open that
/// line and a finding can quote it.
#[test]
fn a_record_carries_its_source_location() {
    use cadio_model::SourceLocation;
    let mut document = Document::new(DocumentId::new("a").unwrap(), "part", Unit::Millimetre);
    document.push(
        Record::new(
            "back_cover/shell",
            "doc.create_body",
            json!({"width": 120.0}),
        )
        .at(SourceLocation::new("src/design.rs", 42)),
    );
    let text = document.to_text();
    assert!(
        text.contains("+ back_cover/shell doc.create_body {\"width\":120.0} @ src/design.rs:42\n"),
        "{text}"
    );
    let reopened = Document::parse(&text).expect("a document with a location reopens");
    assert_eq!(
        reopened.program[0].at,
        Some(SourceLocation::new("src/design.rs", 42))
    );
    assert_eq!(reopened, document);
}

#[test]
fn a_malformed_source_location_is_refused() {
    let text = "# cadio-document 2\n! id a\n! name b\n! units mm\n\
                + f1 doc.undo {} @ src/design.rs\n";
    assert_eq!(
        Document::parse(text).expect_err("a location is file:line"),
        DocumentError::Malformed {
            line: 5,
            reason: "a source location is written file:line",
        }
    );
}

#[test]
fn a_missing_header_is_refused() {
    assert_eq!(
        Document::parse("! id a\n").expect_err("no header"),
        DocumentError::MissingHeader
    );
}

#[test]
fn an_unknown_record_kind_is_refused_with_its_line() {
    let text = "# cadio-document 2\n! id a\n! name b\n! units mm\n* whatever\n";
    assert_eq!(
        Document::parse(text).expect_err("unknown record"),
        DocumentError::UnknownRecord {
            kind: "*".to_owned(),
            line: 5,
        }
    );
}

#[test]
fn a_duplicate_record_id_is_refused() {
    let text = concat!(
        "# cadio-document 2\n! id a\n! name b\n! units mm\n",
        "+ f1 doc.undo {}\n",
        "+ f1 doc.redo {}\n",
    );
    assert_eq!(
        Document::parse(text).expect_err("duplicate id"),
        DocumentError::DuplicateRecordId {
            id: "f1".to_owned(),
            line: 6,
        }
    );
}

#[test]
fn parameters_must_be_an_object() {
    let text = "# cadio-document 2\n! id a\n! name b\n! units mm\n+ f1 doc.undo 7\n";
    assert_eq!(
        Document::parse(text).expect_err("scalar parameters"),
        DocumentError::Malformed {
            line: 5,
            reason: "parameters must be a JSON object",
        }
    );
}

#[test]
fn an_unknown_unit_is_refused() {
    let text = "# cadio-document 2\n! id a\n! name b\n! units furlong\n";
    assert_eq!(
        Document::parse(text).expect_err("unknown unit"),
        DocumentError::InvalidValue {
            what: "unit",
            line: 4,
        }
    );
}

#[test]
fn resolved_identities_keep_their_order_within_a_kind() {
    let text = concat!(
        "# cadio-document 2\n! id a\n! name b\n! units mm\n",
        "+ f1 doc.create_body {} -> {\"edges\":[\"e23\",\"e17\"]}\n",
    );
    let document = Document::parse(text).expect("parses");
    assert_eq!(
        document.program[0].resolved["edges"],
        vec!["e23".to_owned(), "e17".to_owned()],
        "resolution order is recorded, because it is what the command saw"
    );
    assert!(document.to_text().contains("{\"edges\":[\"e23\",\"e17\"]}"));
}

#[test]
fn a_record_without_resolution_omits_the_arrow() {
    let text = sample().to_text();
    let line = text
        .lines()
        .find(|line| line.starts_with("+ f2"))
        .expect("f2 record");
    assert!(!line.contains("->"), "no resolution, no arrow: {line}");
}

#[test]
fn empty_anchors_omit_anchor_lines_and_preserve_canonical_text() {
    let doc = sample();
    assert!(doc.anchors.is_empty());
    let text = doc.to_text();
    assert!(
        !text.lines().any(|line| line.starts_with("! anchor ")),
        "empty anchors must not emit ! anchor lines"
    );
    let reparsed = Document::parse(&text).expect("parses");
    assert_eq!(reparsed.to_text(), text);
    assert_eq!(reparsed.digest(), doc.digest());
}

#[test]
fn signature_anchors_round_trip_in_sorted_canonical_order() {
    let mut doc = sample();
    doc.anchors.push(SignatureAnchor {
        feature_id: "box_2".to_owned(),
        entity_id: 5,
        kind: AnchorKind::Face(AnchorSurfaceKind::Plane),
        normal: [0, 0, 1_000_000],
        at: [0, 0, 5_000_000],
        size: 100_000_000,
    });
    doc.anchors.push(SignatureAnchor {
        feature_id: "box_1".to_owned(),
        entity_id: 12,
        kind: AnchorKind::Edge(AnchorCurveKind::Line),
        normal: [0, 0, 0],
        at: [5_000_000, 0, 5_000_000],
        size: 10_000_000,
    });
    doc.anchors.push(SignatureAnchor {
        feature_id: "box_1".to_owned(),
        entity_id: 3,
        kind: AnchorKind::Vertex,
        normal: [0, 0, 0],
        at: [0, 0, 0],
        size: 0,
    });

    let text = doc.to_text();
    let anchor_lines: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("! anchor "))
        .collect();
    assert_eq!(anchor_lines.len(), 3);
    assert!(anchor_lines[0].starts_with("! anchor box_1 3 "));
    assert!(anchor_lines[1].starts_with("! anchor box_1 12 "));
    assert!(anchor_lines[2].starts_with("! anchor box_2 5 "));

    let reparsed = Document::parse(&text).expect("parses");
    assert_eq!(reparsed.to_text(), text);
    assert_eq!(reparsed.digest(), doc.digest());
    assert_eq!(reparsed.anchors.len(), 3);
}

#[test]
fn signature_anchors_keep_the_whole_qualified_occurrence_identity() {
    let mut doc = sample();
    for id in [
        "plate/stock",
        "plate/底板:v2#aux#1",
        "root/holder#0/plate/stock#1",
        "root/holder#0/plate/stock#2",
    ] {
        doc.anchors.push(SignatureAnchor {
            feature_id: id.into(),
            entity_id: 3,
            kind: AnchorKind::Vertex,
            at: [0; 3],
            normal: [0; 3],
            size: 0,
        });
    }
    let saved = doc.to_text();
    let reopened = Document::parse(&saved).unwrap();
    assert_eq!(reopened.anchors, doc.anchors);
    assert_eq!(reopened.digest(), doc.digest());
}

#[test]
fn malformed_or_duplicate_signature_anchors_are_refused() {
    let header = "# cadio-document 2\n! id a\n! name b\n! units mm\n";

    for invalid in [
        "/part",
        "part/",
        "part//edge",
        "part/../edge",
        "part/#2",
        "part/edge#",
        "part/edge##2",
        "part/ed\tge",
    ] {
        let bad_feature = format!(
            "{header}! anchor {invalid} 1 {{\"at\":[0,0,0],\"kind\":\"vertex\",\"normal\":[0,0,0],\"size\":0}}\n"
        );
        assert_eq!(
            Document::parse(&bad_feature).expect_err("bad feature id"),
            DocumentError::InvalidValue {
                what: "anchor feature id",
                line: 5
            },
            "{invalid}"
        );
    }

    let bad_entity = format!(
        "{header}! anchor box_1 nope {{\"at\":[0,0,0],\"kind\":\"vertex\",\"normal\":[0,0,0],\"size\":0}}\n"
    );
    assert_eq!(
        Document::parse(&bad_entity).expect_err("bad entity id"),
        DocumentError::InvalidValue {
            what: "anchor entity id",
            line: 5,
        }
    );

    let bad_kind = format!(
        "{header}! anchor box_1 1 {{\"at\":[0,0,0],\"kind\":\"face:bogus\",\"normal\":[0,0,1],\"size\":10}}\n"
    );
    assert_eq!(
        Document::parse(&bad_kind).expect_err("bad anchor kind"),
        DocumentError::InvalidValue {
            what: "anchor kind",
            line: 5,
        }
    );

    let unknown_field = format!(
        "{header}! anchor box_1 1 {{\"at\":[0,0,0],\"extra\":1,\"kind\":\"vertex\",\"normal\":[0,0,0],\"size\":0}}\n"
    );
    assert_eq!(
        Document::parse(&unknown_field).expect_err("unknown field"),
        DocumentError::Malformed {
            line: 5,
            reason: "anchor payload contains an unknown field",
        }
    );

    let duplicate = format!(
        "{header}! anchor box_1 1 {{\"at\":[0,0,0],\"kind\":\"vertex\",\"normal\":[0,0,0],\"size\":0}}\n! anchor box_1 1 {{\"at\":[0,0,0],\"kind\":\"vertex\",\"normal\":[0,0,0],\"size\":0}}\n"
    );
    assert_eq!(
        Document::parse(&duplicate).expect_err("duplicate anchor"),
        DocumentError::Malformed {
            line: 6,
            reason: "duplicate signature anchor",
        }
    );
}

#[test]
fn entity_materials_round_trip_canonically_and_reject_invalid_lines() {
    let mut doc = Document::new(
        DocumentId::new("pbr-doc").unwrap(),
        "PBR Doc",
        Unit::Millimetre,
    );
    doc.entity_materials
        .insert("plate.v2/f2".to_owned(), "carbon_fiber".to_owned());
    doc.entity_materials
        .insert("f1".to_owned(), "brushed_aluminum".to_owned());
    doc.entity_materials
        .insert("stock#1".to_owned(), "anodized_black".to_owned());
    doc.entity_materials
        .insert("sub/bolt#2".to_owned(), "knurled_steel".to_owned());

    let text = doc.to_text();
    assert!(text.contains("! material f1 brushed_aluminum\n"));
    assert!(text.contains("! material plate.v2/f2 carbon_fiber\n"));
    assert!(text.contains("! material stock#1 anodized_black\n"));
    assert!(text.contains("! material sub/bolt#2 knurled_steel\n"));

    let parsed = Document::parse(&text).expect("valid material lines parse");
    assert_eq!(parsed.entity_materials, doc.entity_materials);
    assert_eq!(parsed.to_text(), text);

    let header = "# cadio-document 2\n! id pbr-doc\n! name PBR Doc\n! units mm\n";
    assert_eq!(
        Document::parse(&format!(
            "{header}! material f1 clay\n! material f1 slate\n"
        ))
        .expect_err("duplicate entity material"),
        DocumentError::Malformed {
            line: 6,
            reason: "duplicate material declaration for entity",
        }
    );
    assert_eq!(
        Document::parse(&format!("{header}! material f1 bad/name\n"))
            .expect_err("invalid material name"),
        DocumentError::InvalidValue {
            what: "material name",
            line: 5,
        }
    );
    for bad_id in ["#1", "stock#", ".."] {
        assert_eq!(
            Document::parse(&format!("{header}! material {bad_id} clay\n"))
                .expect_err("invalid entity id"),
            DocumentError::InvalidValue {
                what: "material entity id",
                line: 5,
            }
        );
    }
}
