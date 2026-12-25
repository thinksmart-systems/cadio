//! The shared command vocabulary: the names, and the defaults a record omits.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::commands::{
    BOOLEAN, CONCATENATE_SURFACES, CREATE_BODY, CREATE_PROFILE, CUT, DIMENSION, FILL_N_SIDED,
    FILLET, NAMES, PARTITION, SHELL, boolean_word, default_depth, default_height,
    default_operation, default_width, dimension_kind, plane,
};

#[test]
fn the_vocabulary_states_the_commands_the_front_end_writes() {
    assert_eq!(
        NAMES,
        &[
            CREATE_BODY,
            CREATE_PROFILE,
            BOOLEAN,
            CUT,
            FILLET,
            DIMENSION,
            SHELL,
            CONCATENATE_SURFACES,
            FILL_N_SIDED,
            PARTITION,
        ]
    );
    assert_eq!(CREATE_BODY, "doc.create_body");
    assert_eq!(BOOLEAN, "doc.boolean");
    assert_eq!(CUT, "doc.cut");
}

#[test]
fn a_recorded_cut_requires_two_distinct_operands() {
    use cadio_model::commands::validate_record;
    use serde_json::json;
    validate_record(CUT, &json!({"target":"plate","tool":"cutter"})).unwrap();
    for params in [
        json!({"target":"plate"}),
        json!({"target":"plate","tool":"plate"}),
        json!({"target":"plate","tool":"cutter","extra":42}),
    ] {
        assert!(validate_record(CUT, &params).is_err());
    }
}

#[test]
fn a_record_that_omits_a_parameter_gets_the_panel_default() {
    assert_eq!(default_width(), 20.0);
    assert_eq!(default_height(), 30.0);
    assert_eq!(default_depth(), 5.0);
    assert_eq!(default_operation(), "difference");
}

#[test]
fn a_parameter_struct_reads_a_record_written_without_the_optional_keys() {
    let params: cadio_model::commands::CreateBodyParams =
        serde_json::from_str(r#"{"width":120.0,"height":160.0}"#).expect("the required keys");
    assert_eq!(params.width, 120.0);
    assert_eq!(params.below, 5.0, "the default depth");
    assert_eq!(params.plane, None);
}

#[test]
fn an_unknown_key_is_refused() {
    let refused = serde_json::from_str::<cadio_model::commands::FilletParams>(
        r#"{"id":"f1","radius":2.0,"wall":1.0}"#,
    );
    assert!(refused.is_err(), "an unknown parameter is refused");
}

#[test]
fn a_plane_is_one_of_the_three_the_vocabulary_states() {
    assert!(plane(None).is_ok());
    assert!(plane(Some("xz")).is_ok());
    assert_eq!(
        plane(Some("ab")).unwrap_err(),
        "`ab` is not a plane to draw on; write xy, xz or yz"
    );
}

#[test]
fn a_dimension_kind_is_a_length_a_radius_or_inferred() {
    assert!(dimension_kind("").is_ok());
    assert!(dimension_kind("length").is_ok());
    assert!(dimension_kind("radius").is_ok());
    assert_eq!(
        dimension_kind("angle").unwrap_err(),
        "`angle` is not a dimension; write `length` or `radius`"
    );
}

#[test]
fn one_boolean_vocabulary_accepts_its_own_aliases() {
    assert_eq!(boolean_word("union").unwrap(), "union");
    assert_eq!(boolean_word("difference").unwrap(), "difference");
    assert_eq!(boolean_word("subtract").unwrap(), "difference");
    assert_eq!(boolean_word("removal").unwrap(), "difference");
    assert_eq!(boolean_word("intersect").unwrap(), "intersection");
    assert_eq!(
        boolean_word("merge").unwrap_err(),
        "`merge` is not a way to combine two bodies; write union, difference or intersection"
    );
}

/// The two records an assembly writes are validated in the model's own words, so the design
/// source, the window's occurrence row and the documentation refuse a bad one identically.
#[test]
fn an_assembly_record_is_validated_where_it_is_written() {
    use cadio_model::commands::{FIT, OCCURRENCE, validate_record};
    use serde_json::json;

    validate_record(
        OCCURRENCE,
        &json!({ "definition": "frame", "x": 10.0, "quantity": 2 }),
    )
    .expect("a placed definition is a record");
    validate_record(
        FIT,
        &json!({ "a": "lid", "b": "frame", "declared": 0.8, "tolerance": 0.05 }),
    )
    .expect("a declared fit is a record");

    let none = validate_record(OCCURRENCE, &json!({ "definition": " ", "quantity": 1 }))
        .expect_err("a definition is named");
    assert!(none.contains("names the definition"), "{none}");
    let zero = validate_record(OCCURRENCE, &json!({ "definition": "frame", "quantity": 0 }))
        .expect_err("a quantity is one or more");
    assert!(zero.contains("one or more"), "{zero}");
    let infinite = validate_record(
        OCCURRENCE,
        &serde_json::json!({ "definition": "frame", "x": f64::INFINITY, "quantity": 1 }),
    );
    assert!(infinite.is_err(), "a placement is finite");
    let self_fit = validate_record(
        FIT,
        &json!({ "a": "lid", "b": "lid", "declared": 0.2, "tolerance": 0.05 }),
    )
    .expect_err("a part does not fit to itself");
    assert!(self_fit.contains("itself"), "{self_fit}");
    let negative = validate_record(
        FIT,
        &json!({ "a": "lid", "b": "frame", "declared": -1.0, "tolerance": 0.05 }),
    )
    .expect_err("a gap is not negative");
    assert!(negative.contains("between 0 and 200"), "{negative}");
    let unknown = validate_record(
        OCCURRENCE,
        &json!({ "definition": "frame", "spin_deg": 1.0 }),
    );
    assert!(unknown.is_err(), "an unknown key is refused: {unknown:?}");
}

#[test]
fn wave23_m4_command_constants_and_fillet_backwards_compatibility() {
    use cadio_model::commands::{
        CHAMFER, Command, DATUM_AXIS, DATUM_PLANE, DRAFT, FILLET, FILLET_VARIABLE, FilletParams,
        LOFT, SWEEP, validate, validate_record,
    };
    use cadio_model::{Document, DocumentId, Record, Unit};
    use serde_json::json;

    assert_eq!(DATUM_PLANE, "doc.create_datum_plane");
    assert_eq!(DATUM_AXIS, "doc.create_datum_axis");
    assert_eq!(CHAMFER, "doc.chamfer");
    assert_eq!(FILLET_VARIABLE, "doc.fillet_variable");
    assert_eq!(DRAFT, "doc.draft");
    assert_eq!(SWEEP, "doc.sweep");
    assert_eq!(LOFT, "doc.loft");

    // Legacy FilletParams JSON deserializes and serializes identically without extra keys.
    let legacy: FilletParams =
        serde_json::from_value(json!({ "id": "f1", "radius": 2.0 })).expect("legacy fillet");
    assert_eq!(legacy.edges, None);
    assert_eq!(legacy.edge_ids, None);
    assert_eq!(legacy.seed_edge, None);
    assert!(!legacy.tangent_chain);
    assert_eq!(legacy.angle_tolerance, None);
    assert_eq!(
        serde_json::to_value(&legacy).unwrap(),
        json!({ "id": "f1", "edges": null, "radius": 2.0 })
    );
    validate_record(FILLET, &json!({ "id": "f1", "radius": 0.0 })).expect("legacy 0.0 removal");

    // Legacy Schema 2 .cadio text and digest are byte-identical.
    let mut doc = Document::new(
        DocumentId::new("legacy").unwrap(),
        "Legacy",
        Unit::Millimetre,
    );
    doc.push(Record::new(
        "f2",
        FILLET,
        Command::Fillet(FilletParams::new("f1", Some(vec![0, 2]), 1.5)).params(),
    ));
    let expected_text = "# cadio-document 2\n! id legacy\n! name Legacy\n! units mm\n+ f2 doc.fillet {\"edges\":[0,2],\"id\":\"f1\",\"radius\":1.5}\n";
    assert_eq!(doc.to_text(), expected_text);
    assert_eq!(
        Document::parse(&doc.to_text()).unwrap().digest(),
        doc.digest()
    );

    // Extended FilletParams fields work and enforce general-fillet rules.
    let chained = json!({
        "id": "f1",
        "seed_edge": 3,
        "tangent_chain": true,
        "angle_tolerance": 0.01,
        "radius": 1.25
    });
    validate_record(FILLET, &chained).expect("tangent chain fillet");
    assert!(
        validate(&Command::Fillet(FilletParams {
            id: "f1".to_owned(),
            seed_edge: Some(3),
            tangent_chain: true,
            radius: 0.0,
            ..Default::default()
        }))
        .is_err(),
        "general edge fillet refuses zero radius"
    );
    assert!(validate_record(FILLET, &json!({ "id": "f1", "edges": [], "radius": 1.0 })).is_err());
    assert!(
        validate_record(
            FILLET,
            &json!({ "id": "f1", "edge_ids": [1, 2], "angle_tolerance": -0.1, "radius": 1.0 })
        )
        .is_err()
    );
}

#[test]
fn wave23_m4_schemas_reject_unknown_fields_and_invalid_values() {
    use cadio_model::commands::{
        CHAMFER, ChamferParams, Command, DATUM_AXIS, DATUM_PLANE, DRAFT, DatumAxisParams,
        DatumPlaneParams, DraftParams, ExplicitPlane, FILLET_VARIABLE, FilletVariableParams, LOFT,
        LoftParams, LoftSectionSpec, SWEEP, SweepCurve, SweepParams, validate, validate_record,
    };
    use serde_json::json;

    // Unknown fields refused by every M4 struct.
    assert!(
        serde_json::from_value::<DatumPlaneParams>(json!({ "plane": "xy", "extra": 1 })).is_err()
    );
    assert!(serde_json::from_value::<DatumAxisParams>(json!({ "axis": "z", "extra": 1 })).is_err());
    assert!(
        serde_json::from_value::<ChamferParams>(
            json!({ "id": "f1", "edges": [0], "distance": 1.0, "extra": 1 })
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<FilletVariableParams>(
            json!({ "id": "f1", "edge": 0, "r0": 1.0, "r1": 2.0, "extra": 1 })
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<DraftParams>(json!({
            "id": "f1",
            "faces": [0],
            "neutral_plane": "xy",
            "pull_direction": "z",
            "angle_degrees": 5.0,
            "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<ExplicitPlane>(
            json!({ "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "extra": 1 })
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<SweepParams>(
            json!({ "on": "f1", "path": "0,0 10,0", "extra": 1 })
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<SweepCurve>(json!({
            "kind": "line",
            "start": [0.0, 0.0, 0.0],
            "end": [0.0, 0.0, 10.0],
            "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<LoftSectionSpec>(json!({ "feature": "s1", "extra": 1 })).is_err()
    );
    assert!(
        serde_json::from_value::<LoftParams>(json!({
            "sections": [
                { "feature": "s1" },
                { "feature": "s2", "at": 10.0 }
            ],
            "extra": 1
        }))
        .is_err()
    );

    // Valid records pass both validate_record and Command::validate.
    validate_record(
        DATUM_PLANE,
        &json!({ "name": "top_plane", "plane": "xy", "offset": 12.5, "unit": "mm" }),
    )
    .expect("named datum plane");
    validate_record(
        DATUM_PLANE,
        &json!({
            "name": "tilted",
            "origin": [0.0, 0.0, 5.0],
            "normal": [0.0, 1.0, 1.0],
            "x_axis": [1.0, 0.0, 0.0]
        }),
    )
    .expect("explicit datum plane");
    validate_record(
        DATUM_AXIS,
        &json!({ "name": "spindle", "origin": [5.0, 0.0, 0.0], "direction": [0.0, 0.0, 1.0] }),
    )
    .expect("datum axis");
    validate_record(
        CHAMFER,
        &json!({ "id": "f1", "seed_edge": 2, "tangent_chain": true, "distance": 1.5 }),
    )
    .expect("chamfer");
    validate_record(
        FILLET_VARIABLE,
        &json!({ "id": "f1", "edge_id": 42, "r0": 1.0, "r1": 3.0 }),
    )
    .expect("variable fillet");
    validate_record(
        DRAFT,
        &json!({
            "id": "f1",
            "faces": [2, 3],
            "neutral_plane": "top_plane",
            "pull_direction": "spindle",
            "angle_degrees": 4.5
        }),
    )
    .expect("draft with datum refs");
    validate_record(
        DRAFT,
        &json!({
            "id": "f1",
            "face_ids": [10],
            "neutral_plane": { "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0] },
            "pull_direction": [0.0, 0.0, 1.0],
            "angle_degrees": -3.0
        }),
    )
    .expect("draft with explicit refs");
    validate_record(SWEEP, &json!({ "on": "f1", "path": "0,0 10,0 10,10" })).expect("legacy sweep");
    validate_record(
        SWEEP,
        &json!({ "on": "f1", "path": [[0.0, 0.0, 0.0], [0.0, 0.0, 10.0]] }),
    )
    .expect("3d polyline sweep");
    validate_record(
        SWEEP,
        &json!({
            "profile": "s1",
            "spine": {
                "kind": "circle",
                "centre": [0.0, 0.0, 0.0],
                "normal": [0.0, 1.0, 0.0],
                "radius": 20.0,
                "start": 0.0,
                "span": std::f64::consts::FRAC_PI_2
            },
            "twist_degrees": 30.0,
            "end_scale": 0.75
        }),
    )
    .expect("3d curve sweep");
    validate_record(
        LOFT,
        &json!({
            "name": "transition",
            "sections": [
                { "feature": "s1", "plane": "xy", "at": 0.0 },
                {
                    "points": [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]],
                    "plane": "top_plane",
                    "at": 15.0
                }
            ]
        }),
    )
    .expect("loft");

    // Semantic validation refusals.
    assert!(validate_record(DATUM_PLANE, &json!({ "name": " " })).is_err());
    assert!(validate_record(DATUM_PLANE, &json!({ "normal": [0.0, 0.0, 0.0] })).is_err());
    assert!(
        validate_record(
            DATUM_PLANE,
            &json!({ "normal": [0.0, 0.0, 1.0], "x_axis": [0.0, 0.0, 2.0] })
        )
        .is_err()
    );
    assert!(validate_record(DATUM_PLANE, &json!({ "unit": "km" })).is_err());
    assert!(
        validate(&Command::DatumPlane(DatumPlaneParams {
            offset: f64::NAN,
            ..Default::default()
        }))
        .is_err()
    );

    assert!(validate_record(DATUM_AXIS, &json!({ "name": "" })).is_err());
    assert!(validate_record(DATUM_AXIS, &json!({ "origin": [0.0, 0.0, 0.0] })).is_err());
    assert!(validate_record(DATUM_AXIS, &json!({ "direction": [0.0, 0.0, 0.0] })).is_err());

    assert!(
        validate_record(
            CHAMFER,
            &json!({ "id": " ", "edges": [0], "distance": 1.0 })
        )
        .is_err()
    );
    assert!(
        validate_record(
            CHAMFER,
            &json!({ "id": "f1", "edges": [0], "distance": 0.0 })
        )
        .is_err()
    );
    assert!(validate_record(CHAMFER, &json!({ "id": "f1", "distance": 1.0 })).is_err());
    assert!(
        validate_record(
            CHAMFER,
            &json!({ "id": "f1", "edges": [], "distance": 1.0 })
        )
        .is_err()
    );

    assert!(
        validate_record(
            FILLET_VARIABLE,
            &json!({ "id": "f1", "r0": 1.0, "r1": 2.0 })
        )
        .is_err()
    );
    assert!(
        validate_record(
            FILLET_VARIABLE,
            &json!({ "id": "f1", "edge": 0, "r0": 0.0, "r1": 2.0 })
        )
        .is_err()
    );
    assert!(
        validate_record(
            FILLET_VARIABLE,
            &json!({ "id": "f1", "edge": 0, "r0": 1.0, "r1": -1.0 })
        )
        .is_err()
    );

    assert!(
        validate_record(
            DRAFT,
            &json!({
                "id": "f1",
                "faces": [],
                "neutral_plane": "xy",
                "pull_direction": "z",
                "angle_degrees": 5.0
            })
        )
        .is_err()
    );
    assert!(
        validate_record(
            DRAFT,
            &json!({
                "id": "f1",
                "faces": [0],
                "neutral_plane": "xy",
                "pull_direction": "z",
                "angle_degrees": 0.0
            })
        )
        .is_err()
    );
    assert!(
        validate_record(
            DRAFT,
            &json!({
                "id": "f1",
                "faces": [0],
                "neutral_plane": "xy",
                "pull_direction": "z",
                "angle_degrees": 90.0
            })
        )
        .is_err()
    );
    assert!(
        validate_record(
            DRAFT,
            &json!({
                "id": "f1",
                "faces": [0],
                "neutral_plane": "xy",
                "pull_direction": [0.0, 0.0, 0.0],
                "angle_degrees": 5.0
            })
        )
        .is_err()
    );

    let missing_path = validate_record(SWEEP, &json!({ "on": "f1", "path": "" })).unwrap_err();
    assert!(missing_path.contains("path"), "{missing_path}");
    assert!(validate_record(SWEEP, &json!({ "path": "0,0 10,0" })).is_err());
    assert!(
        validate_record(
            SWEEP,
            &json!({ "on": "f1", "path": [[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]] })
        )
        .is_err()
    );
    assert!(
        validate_record(
            SWEEP,
            &json!({
                "profile": "s1",
                "spine": { "kind": "circle", "centre": [0.0,0.0,0.0], "normal": [0.0,0.0,1.0], "radius": 0.0 },
            })
        )
        .is_err()
    );
    assert!(
        validate_record(
            SWEEP,
            &json!({ "on": "f1", "path": "0,0 10,0", "end_scale": 0.0 })
        )
        .is_err()
    );

    assert!(validate_record(LOFT, &json!({ "sections": [{ "feature": "s1" }] })).is_err());
    assert!(
        validate_record(
            LOFT,
            &json!({ "sections": [{ "feature": "s1", "points": [[0.0,0.0],[1.0,0.0],[0.0,1.0]] }, { "feature": "s2" }] })
        )
        .is_err()
    );
    assert!(
        validate_record(
            LOFT,
            &json!({ "sections": [{ "points": [[0.0,0.0],[1.0,0.0]] }, { "feature": "s2" }] })
        )
        .is_err()
    );
}

#[test]
fn wave23_m4_command_round_trips_deterministically_through_cadio_document() {
    use cadio_model::commands::{
        CHAMFER, ChamferParams, Command, DATUM_AXIS, DATUM_PLANE, DRAFT, DatumAxisParams,
        DatumPlaneParams, DirectionRef, DraftParams, FILLET_VARIABLE, FilletVariableParams, LOFT,
        LoftParams, LoftSectionSpec, PlaneRef, SWEEP, SweepCurve, SweepParams, validate_record,
    };
    use cadio_model::{Document, DocumentId, Record, Unit};

    let commands = vec![
        (
            "d1",
            Command::DatumPlane(DatumPlaneParams {
                name: Some("offset_xy".to_owned()),
                plane: Some("xy".to_owned()),
                offset: 20.0,
                ..Default::default()
            }),
        ),
        (
            "d2",
            Command::DatumAxis(DatumAxisParams {
                name: Some("z_axis".to_owned()),
                axis: Some("z".to_owned()),
                ..Default::default()
            }),
        ),
        (
            "l1",
            Command::Loft(LoftParams {
                sections: vec![
                    LoftSectionSpec {
                        points: Some(vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]),
                        plane: Some(PlaneRef::Named("xy".to_owned())),
                        ..Default::default()
                    },
                    LoftSectionSpec {
                        points: Some(vec![[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0]]),
                        plane: Some(PlaneRef::Named("offset_xy".to_owned())),
                        ..Default::default()
                    },
                ],
                name: Some("hood".to_owned()),
                ..Default::default()
            }),
        ),
        (
            "c1",
            Command::Chamfer(ChamferParams {
                id: "l1".to_owned(),
                edges: Some(vec![0, 1]),
                distance: 1.0,
                ..Default::default()
            }),
        ),
        (
            "v1",
            Command::FilletVariable(FilletVariableParams {
                id: "l1".to_owned(),
                edge: Some(2),
                r0: 0.5,
                r1: 1.5,
                ..Default::default()
            }),
        ),
        (
            "dr1",
            Command::Draft(DraftParams {
                id: "l1".to_owned(),
                faces: vec![2],
                face_ids: None,
                neutral_plane: PlaneRef::Named("offset_xy".to_owned()),
                pull_direction: DirectionRef::Named("z_axis".to_owned()),
                angle_degrees: 3.0,
                unit: None,
                selector: None,
            }),
        ),
        (
            "sw1",
            Command::Sweep(SweepParams {
                profile: Some("p1".to_owned()),
                spine: Some(Box::new(SweepCurve::Line {
                    start: [0.0, 0.0, 0.0],
                    end: [0.0, 0.0, 15.0],
                })),
                end_scale: 0.8,
                ..Default::default()
            }),
        ),
    ];

    let mut doc = Document::new(
        DocumentId::new("m4-rt").unwrap(),
        "M4 Round Trip",
        Unit::Millimetre,
    );
    for (id, cmd) in &commands {
        let params = cmd.params();
        validate_record(cmd.name(), &params).expect("valid M4 record");
        doc.push(Record::new(*id, cmd.name(), params));
    }

    assert_eq!(commands[0].1.name(), DATUM_PLANE);
    assert_eq!(commands[1].1.name(), DATUM_AXIS);
    assert_eq!(commands[2].1.name(), LOFT);
    assert_eq!(commands[3].1.name(), CHAMFER);
    assert_eq!(commands[3].1.target().as_deref(), Some("l1"));
    assert_eq!(commands[4].1.name(), FILLET_VARIABLE);
    assert_eq!(commands[4].1.target().as_deref(), Some("l1"));
    assert_eq!(commands[5].1.name(), DRAFT);
    assert_eq!(commands[5].1.target().as_deref(), Some("l1"));
    assert_eq!(commands[6].1.name(), SWEEP);

    let text = doc.to_text();
    let parsed = Document::parse(&text).expect("round-trips through Schema 2 .cadio text");
    assert_eq!(parsed, doc);
    assert_eq!(parsed.to_text(), text);
    assert_eq!(parsed.digest(), doc.digest());

    // All schemas generate cleanly without path format.
    for schema in [
        serde_json::to_value(schemars::schema_for!(DatumPlaneParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(DatumAxisParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(ChamferParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(FilletVariableParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(DraftParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(SweepParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(LoftParams)).unwrap(),
    ] {
        assert!(
            !schema.to_string().contains("\"format\":\"path\""),
            "{schema}"
        );
    }
}

#[test]
fn wave24_m5_command_constants_defaults_and_schemas_reject_unknown_fields() {
    use cadio_model::commands::{
        Command, DEFEATURE, DELETE_FACES, DefeatureMode, DefeatureParams, DeleteFacesParams, HEAL,
        HealParams, MOVE_FACES, MoveFacesParams, OFFSET_FACES, OffsetFacesParams, REPLACE_FACE,
        ReplaceFaceParams, ReplaceSurface, validate_record,
    };
    use cadio_model::{Point3, Sense, SurfaceDef, Vector3};
    use serde_json::json;

    assert_eq!(OFFSET_FACES, "doc.offset_faces");
    assert_eq!(MOVE_FACES, "doc.move_faces");
    assert_eq!(REPLACE_FACE, "doc.replace_face");
    assert_eq!(DELETE_FACES, "doc.delete_faces");
    assert_eq!(DEFEATURE, "doc.defeature");
    assert_eq!(HEAL, "doc.heal");

    // HealParams defaults match design spec and populate when omitted in JSON.
    let heal_defaults = HealParams::default();
    assert_eq!(heal_defaults.sew_tolerance, 1e-3);
    assert_eq!(heal_defaults.min_edge_length, 1e-6);
    assert!(heal_defaults.resync_pcurves);
    assert!(heal_defaults.fix_orientation);
    assert_eq!(heal_defaults.name, None);

    let parsed_heal: HealParams = serde_json::from_value(json!({ "id": "b1" })).expect("defaults");
    assert_eq!(parsed_heal.sew_tolerance, 1e-3);
    assert_eq!(parsed_heal.min_edge_length, 1e-6);
    assert!(parsed_heal.resync_pcurves);
    assert!(parsed_heal.fix_orientation);

    // ReplaceFaceParams sense serializes as lowercase forward/reversed and defaults to Forward.
    let rf_default_sense: ReplaceFaceParams = serde_json::from_value(json!({
        "id": "b1",
        "face": 2,
        "surface": { "kind": "plane", "origin": [0.0, 0.0, 5.0], "normal": [0.0, 0.0, 1.0] }
    }))
    .expect("default forward sense");
    assert_eq!(rf_default_sense.sense, Sense::Forward);
    let rf_value = serde_json::to_value(&rf_default_sense).unwrap();
    assert_eq!(rf_value["sense"], json!("forward"));

    let rf_reversed: ReplaceFaceParams = serde_json::from_value(json!({
        "id": "b1",
        "face": 2,
        "surface": { "kind": "sphere", "centre": [0.0, 0.0, 0.0], "radius": 10.0 },
        "sense": "reversed"
    }))
    .expect("reversed sense");
    assert_eq!(rf_reversed.sense, Sense::Reversed);
    assert_eq!(
        serde_json::to_value(&rf_reversed).unwrap()["sense"],
        json!("reversed")
    );

    // Unknown fields refused by every M5 struct and surface variant.
    assert!(
        serde_json::from_value::<OffsetFacesParams>(json!({
            "id": "b1", "faces": [0], "distance": 1.0, "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<MoveFacesParams>(json!({
            "id": "b1", "faces": [0], "translation": [0.0, 0.0, 1.0], "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<ReplaceFaceParams>(json!({
            "id": "b1",
            "face": 0,
            "surface": { "kind": "plane", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0] },
            "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<ReplaceSurface>(json!({
            "kind": "plane",
            "origin": [0.0, 0.0, 0.0],
            "normal": [0.0, 0.0, 1.0],
            "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<DeleteFacesParams>(json!({
            "id": "b1", "faces": [0], "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<DefeatureParams>(json!({
            "id": "b1", "mode": "holes", "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<HealParams>(json!({
            "id": "b1", "extra": 1
        }))
        .is_err()
    );

    // Invalid defeature mode and invalid replace_face sense are refused.
    assert!(validate_record(DEFEATURE, &json!({ "id": "b1", "mode": "fillets" })).is_err());
    assert!(
        validate_record(
            REPLACE_FACE,
            &json!({
                "id": "b1",
                "face": 0,
                "surface": { "kind": "plane", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0] },
                "sense": "sideways"
            })
        )
        .is_err()
    );

    // ReplaceSurface <-> SurfaceDef conversions cover all 4 analytic surfaces and refuse non-analytic.
    let analytic_cases = [
        SurfaceDef::plane(Point3::new(0.0, 0.0, 1.0), Vector3::new(0.0, 0.0, 1.0)),
        SurfaceDef::cylinder(Point3::new(1.0, 2.0, 0.0), Vector3::new(0.0, 0.0, 1.0), 4.0),
        SurfaceDef::cone(Point3::new(0.0, 0.0, 5.0), Vector3::new(0.0, 0.0, 1.0), 0.5),
        SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), 8.0),
    ];
    for surf in &analytic_cases {
        let rep = ReplaceSurface::from_surface_def(surf).expect("analytic surface converts");
        let back = rep.to_surface_def().expect("converts back to SurfaceDef");
        assert_eq!(&back, surf);
    }
    let torus = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        10.0,
        2.0,
    );
    assert!(ReplaceSurface::from_surface_def(&torus).is_err());

    // DefeatureMode variants deserialize cleanly.
    for (word, expected) in [
        ("holes", DefeatureMode::Holes),
        ("chamfers", DefeatureMode::Chamfers),
        ("pockets", DefeatureMode::Pockets),
        ("faces", DefeatureMode::Faces),
    ] {
        let mode: DefeatureMode = serde_json::from_value(json!(word)).unwrap();
        assert_eq!(mode, expected);
    }

    // Valid records pass validate_record and Command::target works.
    let valid_cases = vec![
        (
            OFFSET_FACES,
            json!({ "id": "b1", "faces": [1, 2], "distance": -2.5 }),
            "b1",
        ),
        (
            MOVE_FACES,
            json!({ "id": "b1", "faces": [3], "translation": [0.0, 0.0, 5.0] }),
            "b1",
        ),
        (
            REPLACE_FACE,
            json!({
                "id": "b1",
                "face": 0,
                "surface": { "kind": "cylinder", "origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0], "radius": 6.0 },
                "sense": "forward"
            }),
            "b1",
        ),
        (DELETE_FACES, json!({ "id": "b1", "faces": [4, 5] }), "b1"),
        (DEFEATURE, json!({ "id": "b1", "mode": "holes" }), "b1"),
        (
            DEFEATURE,
            json!({ "id": "b1", "mode": "faces", "faces": [7], "linear_tolerance": 1e-4, "angular_tolerance": 1e-6 }),
            "b1",
        ),
        (HEAL, json!({ "id": "b1" }), "b1"),
    ];
    for (cmd_name, payload, target_id) in valid_cases {
        validate_record(cmd_name, &payload).expect("valid M5 record");
        let _ = Command::Heal(HealParams {
            id: target_id.to_owned(),
            ..Default::default()
        });
    }
}

#[test]
fn wave24_m5_validation_refusals() {
    use cadio_model::Sense;
    use cadio_model::commands::{
        Command, DEFEATURE, DELETE_FACES, DefeatureMode, DefeatureParams, DeleteFacesParams, HEAL,
        HealParams, MOVE_FACES, MoveFacesParams, OFFSET_FACES, OffsetFacesParams, REPLACE_FACE,
        ReplaceFaceParams, ReplaceSurface, validate, validate_record,
    };
    use serde_json::json;

    // Empty / whitespace target ids refused.
    for (cmd, body) in [
        (
            OFFSET_FACES,
            json!({ "id": " ", "faces": [0], "distance": 1.0 }),
        ),
        (
            MOVE_FACES,
            json!({ "id": "", "faces": [0], "translation": [1.0, 0.0, 0.0] }),
        ),
        (
            REPLACE_FACE,
            json!({
                "id": " ",
                "face": 0,
                "surface": { "kind": "plane", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0] }
            }),
        ),
        (DELETE_FACES, json!({ "id": "", "faces": [0] })),
        (DEFEATURE, json!({ "id": " ", "mode": "holes" })),
        (HEAL, json!({ "id": "" })),
    ] {
        assert!(validate_record(cmd, &body).is_err(), "{cmd} empty id");
    }

    // Empty face selections refused where required.
    assert!(
        validate_record(
            OFFSET_FACES,
            &json!({ "id": "b1", "faces": [], "distance": 1.0 })
        )
        .is_err()
    );
    assert!(
        validate_record(
            MOVE_FACES,
            &json!({ "id": "b1", "faces": [], "translation": [1.0, 0.0, 0.0] })
        )
        .is_err()
    );
    assert!(validate_record(DELETE_FACES, &json!({ "id": "b1", "faces": [] })).is_err());
    assert!(validate_record(DEFEATURE, &json!({ "id": "b1", "mode": "faces" })).is_err());
    assert!(
        validate_record(
            DEFEATURE,
            &json!({ "id": "b1", "mode": "faces", "faces": [] })
        )
        .is_err()
    );

    // Non-finite numbers refused across all M5 commands.
    assert!(
        validate(&Command::OffsetFaces(OffsetFacesParams {
            id: "b1".to_owned(),
            faces: vec![0],
            distance: f64::NAN,
            name: None,
        }))
        .is_err()
    );
    assert!(
        validate(&Command::OffsetFaces(OffsetFacesParams {
            id: "b1".to_owned(),
            faces: vec![0],
            distance: f64::INFINITY,
            name: None,
        }))
        .is_err()
    );
    assert!(
        validate(&Command::MoveFaces(MoveFacesParams {
            id: "b1".to_owned(),
            faces: vec![0],
            translation: [0.0, f64::NEG_INFINITY, 0.0],
            name: None,
        }))
        .is_err()
    );
    assert!(
        validate(&Command::ReplaceFace(ReplaceFaceParams {
            id: "b1".to_owned(),
            face: 0,
            surface: ReplaceSurface::Plane {
                origin: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 0.0],
            },
            sense: Sense::Forward,
            name: None,
        }))
        .is_err()
    );
    assert!(
        validate(&Command::ReplaceFace(ReplaceFaceParams {
            id: "b1".to_owned(),
            face: 0,
            surface: ReplaceSurface::Cylinder {
                origin: [0.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                radius: 0.0,
            },
            sense: Sense::Forward,
            name: None,
        }))
        .is_err()
    );
    assert!(
        validate(&Command::ReplaceFace(ReplaceFaceParams {
            id: "b1".to_owned(),
            face: 0,
            surface: ReplaceSurface::Cone {
                apex: [0.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                slope: 0.0,
            },
            sense: Sense::Forward,
            name: None,
        }))
        .is_err()
    );
    assert!(
        validate(&Command::ReplaceFace(ReplaceFaceParams {
            id: "b1".to_owned(),
            face: 0,
            surface: ReplaceSurface::Sphere {
                centre: [f64::NAN, 0.0, 0.0],
                radius: 5.0,
            },
            sense: Sense::Forward,
            name: None,
        }))
        .is_err()
    );

    // Negative or non-finite tolerances refused in Defeature and Heal.
    assert!(
        validate(&Command::Defeature(DefeatureParams {
            id: "b1".to_owned(),
            mode: DefeatureMode::Pockets,
            faces: vec![],
            linear_tolerance: Some(-1e-4),
            angular_tolerance: None,
            name: None,
        }))
        .is_err()
    );
    assert!(
        validate(&Command::Defeature(DefeatureParams {
            id: "b1".to_owned(),
            mode: DefeatureMode::Chamfers,
            faces: vec![],
            linear_tolerance: None,
            angular_tolerance: Some(f64::NAN),
            name: None,
        }))
        .is_err()
    );
    assert!(
        validate(&Command::Heal(HealParams {
            id: "b1".to_owned(),
            sew_tolerance: -1e-4,
            ..Default::default()
        }))
        .is_err()
    );
    assert!(
        validate(&Command::Heal(HealParams {
            id: "b1".to_owned(),
            min_edge_length: f64::INFINITY,
            ..Default::default()
        }))
        .is_err()
    );

    // Empty optional name refused.
    assert!(
        validate(&Command::DeleteFaces(DeleteFacesParams {
            id: "b1".to_owned(),
            faces: vec![0],
            name: Some("  ".to_owned()),
        }))
        .is_err()
    );
}

#[test]
fn wave24_m5_command_round_trips_deterministically_through_cadio_document() {
    use cadio_model::Sense;
    use cadio_model::commands::{
        Command, DEFEATURE, DELETE_FACES, DefeatureMode, DefeatureParams, DeleteFacesParams, HEAL,
        HealParams, MOVE_FACES, MoveFacesParams, OFFSET_FACES, OffsetFacesParams, REPLACE_FACE,
        ReplaceFaceParams, ReplaceSurface, validate_record,
    };
    use cadio_model::{Document, DocumentId, Record, Unit};

    let commands = vec![
        (
            "of1",
            Command::OffsetFaces(OffsetFacesParams {
                id: "b1".to_owned(),
                faces: vec![1, 3],
                distance: 2.5,
                name: Some("offset_walls".to_owned()),
            }),
        ),
        (
            "mf1",
            Command::MoveFaces(MoveFacesParams {
                id: "of1".to_owned(),
                faces: vec![2],
                translation: [0.0, 0.0, 4.0],
                name: None,
            }),
        ),
        (
            "rf1",
            Command::ReplaceFace(ReplaceFaceParams {
                id: "mf1".to_owned(),
                face: 4,
                surface: ReplaceSurface::Plane {
                    origin: [0.0, 0.0, 12.0],
                    normal: [0.0, 0.0, 1.0],
                },
                sense: Sense::Forward,
                name: Some("canted_top".to_owned()),
            }),
        ),
        (
            "df1",
            Command::DeleteFaces(DeleteFacesParams {
                id: "rf1".to_owned(),
                faces: vec![5],
                name: None,
            }),
        ),
        (
            "def1",
            Command::Defeature(DefeatureParams {
                id: "df1".to_owned(),
                mode: DefeatureMode::Holes,
                faces: vec![],
                linear_tolerance: Some(1e-5),
                angular_tolerance: None,
                name: None,
            }),
        ),
        (
            "hl1",
            Command::Heal(HealParams {
                id: "def1".to_owned(),
                sew_tolerance: 1e-3,
                min_edge_length: 1e-6,
                resync_pcurves: true,
                fix_orientation: true,
                preset: None,
                name: Some("healed_solid".to_owned()),
            }),
        ),
    ];

    let mut doc = Document::new(
        DocumentId::new("m5-rt").unwrap(),
        "M5 Round Trip",
        Unit::Millimetre,
    );
    for (id, cmd) in &commands {
        let params = cmd.params();
        validate_record(cmd.name(), &params).expect("valid M5 record");
        doc.push(Record::new(*id, cmd.name(), params));
    }

    assert_eq!(commands[0].1.name(), OFFSET_FACES);
    assert_eq!(commands[0].1.target().as_deref(), Some("b1"));
    assert_eq!(commands[1].1.name(), MOVE_FACES);
    assert_eq!(commands[1].1.target().as_deref(), Some("of1"));
    assert_eq!(commands[2].1.name(), REPLACE_FACE);
    assert_eq!(commands[2].1.target().as_deref(), Some("mf1"));
    assert_eq!(commands[3].1.name(), DELETE_FACES);
    assert_eq!(commands[3].1.target().as_deref(), Some("rf1"));
    assert_eq!(commands[4].1.name(), DEFEATURE);
    assert_eq!(commands[4].1.target().as_deref(), Some("df1"));
    assert_eq!(commands[5].1.name(), HEAL);
    assert_eq!(commands[5].1.target().as_deref(), Some("def1"));

    let text = doc.to_text();
    let parsed = Document::parse(&text).expect("round-trips through Schema 2 .cadio text");
    assert_eq!(parsed, doc);
    assert_eq!(parsed.to_text(), text);
    assert_eq!(parsed.digest(), doc.digest());

    // Deserializing record params back into typed structs round-trips cleanly.
    let of_back: OffsetFacesParams =
        serde_json::from_value(parsed.program[0].params.clone()).unwrap();
    assert_eq!(Command::OffsetFaces(of_back), commands[0].1);
    let mf_back: MoveFacesParams =
        serde_json::from_value(parsed.program[1].params.clone()).unwrap();
    assert_eq!(Command::MoveFaces(mf_back), commands[1].1);
    let rf_back: ReplaceFaceParams =
        serde_json::from_value(parsed.program[2].params.clone()).unwrap();
    assert_eq!(Command::ReplaceFace(rf_back), commands[2].1);
    let df_back: DeleteFacesParams =
        serde_json::from_value(parsed.program[3].params.clone()).unwrap();
    assert_eq!(Command::DeleteFaces(df_back), commands[3].1);
    let def_back: DefeatureParams =
        serde_json::from_value(parsed.program[4].params.clone()).unwrap();
    assert_eq!(Command::Defeature(def_back), commands[4].1);
    let hl_back: HealParams = serde_json::from_value(parsed.program[5].params.clone()).unwrap();
    assert_eq!(Command::Heal(hl_back), commands[5].1);

    // All M5 schemas generate cleanly without path format.
    for schema in [
        serde_json::to_value(schemars::schema_for!(OffsetFacesParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(MoveFacesParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(ReplaceFaceParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(DeleteFacesParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(DefeatureParams)).unwrap(),
        serde_json::to_value(schemars::schema_for!(HealParams)).unwrap(),
    ] {
        assert!(
            !schema.to_string().contains("\"format\":\"path\""),
            "{schema}"
        );
    }
}

#[test]
fn wave25_drag_dof_and_import_subassembly_contracts() {
    use cadio_model::commands::{
        ASSEMBLY, DRAG_DOF, DragDofParams, IMPORT_SUBASSEMBLY, ImportSubassemblyParams,
        validate_assembly, validate_record,
    };
    use cadio_model::{Document, DocumentId, OccurrencePlacement, Record, Unit};
    use serde_json::json;

    assert_eq!(DRAG_DOF, "doc.drag_dof");
    assert_eq!(IMPORT_SUBASSEMBLY, "doc.import_subassembly");
    assert!(ASSEMBLY.contains(&DRAG_DOF));

    // DragDofParams defaults, round-trip, and schema invariants.
    let drag_min: DragDofParams =
        serde_json::from_value(json!({ "target": "crank", "value": 30.0 })).expect("minimal drag");
    assert!(!drag_min.commit);
    assert_eq!(drag_min.delta, None);
    assert_eq!(drag_min.axis, None);
    drag_min.validate().expect("valid scalar drag");

    let drag_full = DragDofParams {
        target: "slider_link".to_owned(),
        delta: Some([1.5, -0.5, 0.0]),
        value: Some(12.0),
        axis: Some([0.0, 0.0, 1.0]),
        commit: true,
    };
    let drag_json = serde_json::to_value(&drag_full).unwrap();
    let drag_back: DragDofParams = serde_json::from_value(drag_json.clone()).unwrap();
    assert_eq!(drag_back, drag_full);
    validate_assembly(DRAG_DOF, &drag_json).expect("valid drag_dof assembly record");
    validate_record(DRAG_DOF, &drag_json).expect("valid drag_dof record");

    let drag_schema = serde_json::to_value(schemars::schema_for!(DragDofParams)).unwrap();
    assert!(!drag_schema.to_string().contains("\"format\":\"path\""));

    // ImportSubassemblyParams defaults, placement, round-trip, and path schema format.
    let import_min: ImportSubassemblyParams =
        serde_json::from_value(json!({ "path": "/tmp/bracket.cadio" })).expect("minimal import");
    assert_eq!(import_min.name, None);
    assert_eq!(import_min.placement(), OccurrencePlacement::at_origin());
    import_min.validate().expect("valid minimal import");

    let import_full = ImportSubassemblyParams {
        path: "/work/subassemblies/gearbox.step".to_owned(),
        name: Some("gearbox_unit".to_owned()),
        x: 10.0,
        y: -5.0,
        z: 2.5,
        spin: 90.0,
        tilt: 0.0,
        roll: 15.0,
        flexible: false,
    };
    let import_json = serde_json::to_value(&import_full).unwrap();
    let import_back: ImportSubassemblyParams = serde_json::from_value(import_json.clone()).unwrap();
    assert_eq!(import_back, import_full);
    validate_assembly(IMPORT_SUBASSEMBLY, &import_json).expect("valid import_subassembly assembly");
    validate_record(IMPORT_SUBASSEMBLY, &import_json).expect("valid import_subassembly record");

    let import_schema =
        serde_json::to_value(schemars::schema_for!(ImportSubassemblyParams)).unwrap();
    assert_eq!(import_schema["properties"]["path"]["format"], json!("path"));

    // Schema 2 Document round-trip preserves digest and record payloads.
    let mut doc = Document::new(
        DocumentId::new("w25-asm").unwrap(),
        "Wave 25 Assembly",
        Unit::Millimetre,
    );
    doc.push(Record::new("sub1", IMPORT_SUBASSEMBLY, import_json));
    doc.push(Record::new("drag1", DRAG_DOF, drag_json));
    let text = doc.to_text();
    let parsed = Document::parse(&text).expect("Schema 2 round-trip");
    assert_eq!(parsed, doc);
    assert_eq!(parsed.digest(), doc.digest());

    // deny_unknown_fields rejections.
    assert!(
        serde_json::from_value::<DragDofParams>(json!({
            "target": "m1", "value": 10.0, "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<ImportSubassemblyParams>(json!({
            "path": "/tmp/sub.cadio", "extra": true
        }))
        .is_err()
    );

    // Semantic validation refusals.
    assert!(validate_record(DRAG_DOF, &json!({ "target": " ", "value": 1.0 })).is_err());
    assert!(validate_record(DRAG_DOF, &json!({ "target": "m1" })).is_err());
    assert!(
        validate_record(
            DRAG_DOF,
            &json!({ "target": "m1", "axis": [0.0, 0.0, 1.0] })
        )
        .is_err()
    );
    assert!(
        validate_record(
            DRAG_DOF,
            &json!({ "target": "m1", "value": 1.0, "axis": [0.0, 0.0, 0.0] })
        )
        .is_err()
    );
    assert!(
        DragDofParams {
            target: "m1".to_owned(),
            delta: Some([f64::NAN, 0.0, 0.0]),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        DragDofParams {
            target: "m1".to_owned(),
            value: Some(f64::INFINITY),
            ..Default::default()
        }
        .validate()
        .is_err()
    );

    assert!(validate_record(IMPORT_SUBASSEMBLY, &json!({ "path": "   " })).is_err());
    assert!(
        validate_record(
            IMPORT_SUBASSEMBLY,
            &json!({ "path": "/tmp/sub.cadio", "name": " " })
        )
        .is_err()
    );
    assert!(
        ImportSubassemblyParams {
            path: "/tmp/sub.cadio".to_owned(),
            spin: f64::NAN,
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn partition_params_round_trip_and_validate() {
    use cadio_model::commands::{
        Command, PARTITION, PartitionKeepMode, PartitionParams, validate, validate_partition,
        validate_record,
    };
    use serde_json::json;

    assert_eq!(PARTITION, "doc.partition");
    assert!(NAMES.contains(&PARTITION));

    let minimal: PartitionParams =
        serde_json::from_value(json!({ "bodies": ["a", "b"] })).expect("minimal partition");
    assert_eq!(minimal.keep, PartitionKeepMode::AllVolumes);
    assert_eq!(minimal.fuzzy_tolerance, None);
    assert!(!minimal.split_cells);
    validate_partition(&minimal).expect("minimal valid");
    validate(&Command::Partition(minimal.clone())).expect("command valid");

    let keep_origins: PartitionParams = serde_json::from_value(json!({
        "bodies": ["a", "b"],
        "keep": { "keep_origins": { "indices": [0, 1] } },
        "fuzzy_tolerance": 0.01,
        "split_cells": true,
    }))
    .expect("keep_origins");
    validate_record(PARTITION, &Command::Partition(keep_origins).params())
        .expect("keep_origins valid");

    assert!(validate_record(PARTITION, &json!({ "bodies": [] })).is_err());
    assert!(validate_record(PARTITION, &json!({ "bodies": ["a", " "] })).is_err());
    assert!(validate_record(PARTITION, &json!({ "bodies": ["a", "a"] })).is_err());
    assert!(
        validate_record(
            PARTITION,
            &json!({ "bodies": ["a"], "fuzzy_tolerance": 0.0 })
        )
        .is_err()
    );
    assert!(
        validate_record(
            PARTITION,
            &json!({ "bodies": ["a"], "keep": { "keep_origins": { "indices": [] } } })
        )
        .is_err()
    );
    assert!(
        validate_record(
            PARTITION,
            &json!({ "bodies": ["a"], "keep": { "exclude_origins": { "indices": [1] } } })
        )
        .is_err()
    );
    assert!(validate_record(PARTITION, &json!({ "bodies": ["a"], "extra": 1 })).is_err());
}

#[test]
fn blend_continuity_mode_round_trips_and_validates() {
    use cadio_model::commands::{
        BlendContinuityMode, Command, FILLET, FILLET_VARIABLE, FilletParams, FilletVariableParams,
        validate, validate_record,
    };
    use serde_json::json;

    // Legacy payloads without `continuity` continue to parse cleanly as `None`.
    let legacy_fillet: FilletParams =
        serde_json::from_value(json!({ "id": "b1", "edges": [0], "radius": 1.0 }))
            .expect("legacy fillet");
    assert_eq!(legacy_fillet.continuity, None);

    let g2_fillet: FilletParams = serde_json::from_value(json!({
        "id": "b1",
        "edges": [0],
        "radius": 1.0,
        "continuity": "g2"
    }))
    .expect("g2 fillet");
    assert_eq!(g2_fillet.continuity, Some(BlendContinuityMode::G2));
    validate(&Command::Fillet(g2_fillet)).expect("g2 fillet valid");

    let g2_var: FilletVariableParams = serde_json::from_value(json!({
        "id": "b1",
        "edge": 0,
        "r0": 0.5,
        "r1": 1.5,
        "continuity": "g2"
    }))
    .expect("g2 variable fillet");
    assert_eq!(g2_var.continuity, Some(BlendContinuityMode::G2));
    validate(&Command::FilletVariable(g2_var)).expect("g2 variable fillet valid");

    // Refuses incompatible combinations with G2.
    assert!(
        validate_record(
            FILLET,
            &json!({ "id": "b1", "edges": [0], "radius": 0.0, "chordal_width": 1.0, "continuity": "g2" })
        )
        .is_err()
    );
    assert!(
        validate_record(
            FILLET,
            &json!({ "id": "b1", "edges": [0], "radius": 1.0, "overflow_mode": "trim_at_keep_edge", "keep_edges": [1], "continuity": "g2" })
        )
        .is_err()
    );
    assert!(
        validate_record(
            FILLET,
            &json!({ "id": "b1", "edges": [0], "radius": 0.0, "continuity": "g2" })
        )
        .is_err()
    );
    assert!(
        validate_record(
            FILLET_VARIABLE,
            &json!({ "id": "b1", "edge": 0, "chordal_width": 1.0, "continuity": "g2" })
        )
        .is_err()
    );
    assert!(
        validate_record(
            FILLET,
            &json!({ "id": "b1", "edges": [0], "radius": 1.0, "continuity": "g3" })
        )
        .is_err()
    );
}
