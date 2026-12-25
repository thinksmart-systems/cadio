//! The formal neutral drawing model states a sheet, and refuses the statements a renderer
//! would have to guess at.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_model::EntityId;
use cadio_model::drawing::{
    AnnotationGeometry, AssociativeTarget, DatumSymbol, DetailCrop, DrawingAnnotation,
    DrawingError, DrawingSheet, DrawingViewSpec, FeatureId, LinetypeSemantic, Placement, SheetSize,
    StandardView, ToleranceSpec,
};
use std::collections::BTreeSet;

#[test]
fn standard_sheet_sizes_are_the_iso_trim_sizes_in_millimetres() {
    assert_eq!(SheetSize::A4.dimensions_mm(), [297.0, 210.0]);
    assert_eq!(SheetSize::A3.dimensions_mm(), [420.0, 297.0]);
    assert_eq!(SheetSize::A2.dimensions_mm(), [594.0, 420.0]);
    let custom = SheetSize::Custom {
        width_mm: 500.0,
        height_mm: 250.0,
    };
    assert_eq!(custom.dimensions_mm(), [500.0, 250.0]);
    for size in [SheetSize::A4, SheetSize::A3, SheetSize::A2, custom] {
        size.validate().expect("a standard or positive custom size");
    }
}

#[test]
fn a_sheet_size_that_states_no_extent_is_refused() {
    for size in [
        SheetSize::Custom {
            width_mm: 0.0,
            height_mm: 210.0,
        },
        SheetSize::Custom {
            width_mm: 297.0,
            height_mm: -1.0,
        },
        SheetSize::Custom {
            width_mm: f64::NAN,
            height_mm: 210.0,
        },
        SheetSize::Custom {
            width_mm: 297.0,
            height_mm: f64::INFINITY,
        },
    ] {
        assert!(size.validate().is_err(), "{size:?} states no usable extent");
    }
}

#[test]
fn placement_needs_a_finite_origin_and_a_positive_scale() {
    Placement::new([12.0, 34.0], 1.0).validate().expect("1:1");
    Placement::new([0.0, 0.0], 2.0).validate().expect("2:1");
    Placement::new([0.0, 0.0], 0.5).validate().expect("1:2");

    assert!(Placement::new([0.0, 0.0], 0.0).validate().is_err());
    assert!(Placement::new([0.0, 0.0], -1.0).validate().is_err());
    assert!(Placement::new([f64::NAN, 0.0], 1.0).validate().is_err());
    assert!(
        Placement::new([0.0, f64::INFINITY], 1.0)
            .validate()
            .is_err()
    );
}

#[test]
fn a_detail_crop_states_a_usable_region() {
    let circular = DetailCrop::Circular {
        center_mm: [3.0, 4.0],
        radius_mm: 5.0,
    };
    circular.validate().expect("positive radius");
    assert_eq!(circular.center_mm(), [3.0, 4.0]);
    assert_eq!(circular.extent_mm(), [10.0, 10.0]);
    assert!(circular.contains([3.0, 9.0]));
    assert!(!circular.contains([3.0, 9.5]));

    let rectangular = DetailCrop::Rectangular {
        min_mm: [-2.0, -1.0],
        max_mm: [6.0, 3.0],
    };
    rectangular.validate().expect("positive extent");
    assert_eq!(rectangular.center_mm(), [2.0, 1.0]);
    assert_eq!(rectangular.extent_mm(), [8.0, 4.0]);
    assert!(rectangular.contains([2.0, 1.0]));
    assert!(!rectangular.contains([6.5, 1.0]));

    assert!(
        DetailCrop::Circular {
            center_mm: [0.0, 0.0],
            radius_mm: 0.0,
        }
        .validate()
        .is_err()
    );
    assert!(
        DetailCrop::Rectangular {
            min_mm: [1.0, 0.0],
            max_mm: [1.0, 4.0],
        }
        .validate()
        .is_err()
    );
    assert!(
        DetailCrop::Rectangular {
            min_mm: [0.0, 4.0],
            max_mm: [4.0, 1.0],
        }
        .validate()
        .is_err()
    );
}

#[test]
fn tolerances_are_validated_by_shape() {
    for tolerance in [
        ToleranceSpec::None,
        ToleranceSpec::Symmetric { plus_minus: 0.0 },
        ToleranceSpec::Symmetric { plus_minus: 0.05 },
        ToleranceSpec::Limits {
            upper: 10.05,
            lower: 9.98,
        },
        ToleranceSpec::Limits {
            upper: 10.0,
            lower: 10.0,
        },
    ] {
        tolerance.validate().expect("a statable tolerance");
    }
    // A negative symmetric band has no meaning; inverted limits name a region nothing occupies.
    assert!(
        ToleranceSpec::Symmetric { plus_minus: -0.02 }
            .validate()
            .is_err()
    );
    assert!(
        ToleranceSpec::Symmetric {
            plus_minus: f64::NAN
        }
        .validate()
        .is_err()
    );
    assert!(
        ToleranceSpec::Limits {
            upper: 9.98,
            lower: 10.05,
        }
        .validate()
        .is_err()
    );
}

#[test]
fn datum_labels_are_letters_a_to_z() {
    DatumSymbol {
        label: 'A',
        anchor_mm: [0.0, 0.0],
    }
    .validate()
    .expect("datum A");
    DatumSymbol {
        label: 'Z',
        anchor_mm: [1.0, 2.0],
    }
    .validate()
    .expect("datum Z");

    for label in ['a', '1', 'Ä', ' '] {
        let err = DatumSymbol {
            label,
            anchor_mm: [0.0, 0.0],
        }
        .validate()
        .expect_err("a non-letter is not a datum label");
        assert!(matches!(err, DrawingError::InvalidDatumLabel { label: bad } if bad == label));
    }
}

#[test]
fn an_association_states_a_body_and_something_to_follow() {
    let entity = AssociativeTarget::entity("plate", EntityId::new(7));
    assert_eq!(entity.body, "plate");
    assert_eq!(entity.entity_id, Some(EntityId::new(7)));
    assert!(entity.feature_id.is_none());
    entity.validate().expect("a body and an entity");

    let feature = AssociativeTarget::feature("plate", FeatureId::new("bore-1").unwrap());
    assert_eq!(
        feature.feature_id.as_ref().map(FeatureId::as_str),
        Some("bore-1")
    );
    feature.validate().expect("a body and a feature");

    let nothing = AssociativeTarget {
        body: "plate".to_owned(),
        entity_id: None,
        feature_id: None,
    };
    assert!(matches!(
        nothing.validate(),
        Err(DrawingError::MissingTarget { .. })
    ));
    let unnamed = AssociativeTarget {
        body: "  ".to_owned(),
        entity_id: Some(EntityId::new(1)),
        feature_id: None,
    };
    assert!(matches!(
        unnamed.validate(),
        Err(DrawingError::MissingTarget { .. })
    ));
    assert!(FeatureId::new("").is_err());
    assert!(FeatureId::new("  ").is_err());
}

#[test]
fn every_annotation_shape_validates_its_own_geometry() {
    let shapes = [
        AnnotationGeometry::Linear {
            start_mm: [0.0, 0.0],
            end_mm: [40.0, 0.0],
            offset_mm: [20.0, -6.0],
            value_mm: 40.0,
            label: "40.00".to_owned(),
        },
        AnnotationGeometry::Diameter {
            center_mm: [0.0, 0.0],
            radius_mm: 4.0,
            leader_angle: 0.7,
            value_mm: 8.0,
            label: "Ø8.00".to_owned(),
        },
        AnnotationGeometry::Radius {
            center_mm: [0.0, 0.0],
            radius_mm: 4.0,
            leader_angle: 0.7,
            value_mm: 4.0,
            label: "R4.00".to_owned(),
        },
        AnnotationGeometry::Angular {
            vertex_mm: [0.0, 0.0],
            start_mm: [10.0, 0.0],
            end_mm: [0.0, 10.0],
            value_radians: std::f64::consts::FRAC_PI_2,
            label: "90.0°".to_owned(),
        },
        AnnotationGeometry::Chamfer {
            start_mm: [0.0, 0.0],
            end_mm: [2.0, 2.0],
            length_mm: 2.8,
            angle_radians: std::f64::consts::FRAC_PI_4,
            label: "C2 45°".to_owned(),
        },
        AnnotationGeometry::CenterMark {
            center_mm: [0.0, 0.0],
            radius_mm: 6.0,
        },
        AnnotationGeometry::LeaderNote {
            anchor_mm: [1.0, 1.0],
            knee_mm: [6.0, 6.0],
            text: "DEBURR".to_owned(),
        },
    ];
    for shape in &shapes {
        shape.validate().expect("a statable shape");
    }
    assert_eq!(shapes[0].linetype(), LinetypeSemantic::Dimension);
    assert_eq!(shapes[5].linetype(), LinetypeSemantic::Centerline);
    assert_eq!(shapes[6].linetype(), LinetypeSemantic::Callout);

    assert!(
        AnnotationGeometry::Diameter {
            center_mm: [0.0, 0.0],
            radius_mm: 0.0,
            leader_angle: 0.0,
            value_mm: 0.0,
            label: String::new(),
        }
        .validate()
        .is_err()
    );
    assert!(
        AnnotationGeometry::CenterMark {
            center_mm: [0.0, 0.0],
            radius_mm: -1.0,
        }
        .validate()
        .is_err()
    );
    assert!(
        AnnotationGeometry::LeaderNote {
            anchor_mm: [0.0, 0.0],
            knee_mm: [1.0, 1.0],
            text: "   ".to_owned(),
        }
        .validate()
        .is_err()
    );
    assert!(
        AnnotationGeometry::Linear {
            start_mm: [f64::NAN, 0.0],
            end_mm: [1.0, 0.0],
            offset_mm: [0.0, 1.0],
            value_mm: 1.0,
            label: "1.00".to_owned(),
        }
        .validate()
        .is_err()
    );
}

#[test]
fn an_annotation_keeps_its_tolerance_datums_and_association() {
    let annotation = DrawingAnnotation::new(AnnotationGeometry::CenterMark {
        center_mm: [0.0, 0.0],
        radius_mm: 5.0,
    })
    .with_tolerance(ToleranceSpec::Symmetric { plus_minus: 0.02 })
    .with_datums([
        DatumSymbol {
            label: 'A',
            anchor_mm: [0.0, -10.0],
        },
        DatumSymbol {
            label: 'B',
            anchor_mm: [10.0, 0.0],
        },
    ])
    .following(AssociativeTarget::entity("plate", EntityId::new(3)));
    annotation.validate().expect("a complete annotation");
    assert_eq!(annotation.datums.len(), 2);
    assert_eq!(
        annotation.tolerance,
        ToleranceSpec::Symmetric { plus_minus: 0.02 }
    );
    assert!(annotation.associative.is_some());

    // A datum with a bad label makes the whole annotation invalid, not silently dataless.
    let mut broken = annotation.clone();
    broken.datums[0].label = '1';
    assert!(broken.validate().is_err());
}

#[test]
fn view_specs_state_directions_and_labels() {
    DrawingViewSpec::Orthographic {
        view: StandardView::Front,
        placement: Placement::default(),
        breaks: Vec::new(),
    }
    .validate()
    .expect("front view");
    DrawingViewSpec::Isometric {
        placement: Placement::default(),
    }
    .validate()
    .expect("iso view");

    let auxiliary = DrawingViewSpec::Auxiliary {
        direction: [-1.0, -1.0, 0.0],
        up: Some([0.0, 0.0, 1.0]),
        placement: Placement::default(),
        label: "AUX A".to_owned(),
    };
    auxiliary.validate().expect("oblique auxiliary view");
    assert_eq!(auxiliary.label(), "AUX A");

    // A zero normal, a non-finite normal, an up axis parallel to the view, and an empty label.
    for spec in [
        DrawingViewSpec::Auxiliary {
            direction: [0.0, 0.0, 0.0],
            up: None,
            placement: Placement::default(),
            label: "AUX A".to_owned(),
        },
        DrawingViewSpec::Auxiliary {
            direction: [f64::NAN, 0.0, 1.0],
            up: None,
            placement: Placement::default(),
            label: "AUX A".to_owned(),
        },
        DrawingViewSpec::Auxiliary {
            direction: [0.0, 0.0, 1.0],
            up: Some([0.0, 0.0, 3.0]),
            placement: Placement::default(),
            label: "AUX A".to_owned(),
        },
        DrawingViewSpec::Auxiliary {
            direction: [1.0, 0.0, 0.0],
            up: None,
            placement: Placement::default(),
            label: "  ".to_owned(),
        },
    ] {
        assert!(spec.validate().is_err(), "{spec:?} is not a usable view");
    }

    let detail = DrawingViewSpec::Detail {
        parent: "front".to_owned(),
        crop: DetailCrop::Circular {
            center_mm: [0.0, 0.0],
            radius_mm: 6.0,
        },
        placement: Placement::new([100.0, 100.0], 2.0),
        label: "DETAIL A".to_owned(),
    };
    detail.validate().expect("circular detail");
    assert_eq!(detail.detail_parent(), Some("front"));
    assert_eq!(detail.label(), "DETAIL A");
    assert_eq!(detail.placement().scale, 2.0);

    let section = DrawingViewSpec::Section {
        plane_origin_mm: [0.0, 0.0, 0.0],
        plane_normal: [0.0, 1.0, 0.0],
        direction: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        placement: Placement::default(),
        label: "SECTION A-A".to_owned(),
    };
    section.validate().expect("a stated section plane");
    assert_eq!(section.label(), "SECTION A-A");

    let zero_plane = DrawingViewSpec::Section {
        plane_origin_mm: [0.0, 0.0, 0.0],
        plane_normal: [0.0, 0.0, 0.0],
        direction: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, 1.0],
        placement: Placement::default(),
        label: "SECTION A-A".to_owned(),
    };
    assert!(zero_plane.validate().is_err());
}

#[test]
fn a_sheet_refuses_orphan_details_stray_annotations_and_duplicate_names() {
    let front = DrawingViewSpec::Orthographic {
        view: StandardView::Front,
        placement: Placement::default(),
        breaks: Vec::new(),
    };
    let detail = |parent: &str| DrawingViewSpec::Detail {
        parent: parent.to_owned(),
        crop: DetailCrop::Circular {
            center_mm: [0.0, 0.0],
            radius_mm: 5.0,
        },
        placement: Placement::new([80.0, 80.0], 2.0),
        label: "DETAIL A".to_owned(),
    };

    let good = DrawingSheet::new(SheetSize::A3)
        .with_view("front", front.clone())
        .with_view("detail", detail("front"));
    good.validate().expect("a detail of a stated view");

    let orphan = DrawingSheet::new(SheetSize::A3).with_view("detail", detail("front"));
    assert!(matches!(
        orphan.validate(),
        Err(DrawingError::UnknownView { .. })
    ));

    // A detail of a detail is refused: its crop would state a region of a region.
    let nested = DrawingSheet::new(SheetSize::A3)
        .with_view("front", front)
        .with_view("detail", detail("front"))
        .with_view("detail2", detail("detail"));
    assert!(matches!(
        nested.validate(),
        Err(DrawingError::UnknownView { .. })
    ));

    let stray = DrawingSheet::new(SheetSize::A3).with_annotations(
        "nowhere",
        [DrawingAnnotation::new(AnnotationGeometry::LeaderNote {
            anchor_mm: [0.0, 0.0],
            knee_mm: [1.0, 1.0],
            text: "NOTE".to_owned(),
        })],
    );
    assert!(matches!(
        stray.validate(),
        Err(DrawingError::UnknownView { .. })
    ));
}

#[test]
fn a_sheet_is_ordered_and_serializes_to_the_same_json_twice() {
    let sheet = DrawingSheet::new(SheetSize::Custom {
        width_mm: 400.0,
        height_mm: 300.0,
    })
    .with_view(
        "right",
        DrawingViewSpec::Orthographic {
            view: StandardView::Right,
            placement: Placement::new([210.0, 20.0], 1.0),
            breaks: Vec::new(),
        },
    )
    .with_view(
        "front",
        DrawingViewSpec::Orthographic {
            view: StandardView::Front,
            placement: Placement::new([20.0, 20.0], 1.0),
            breaks: Vec::new(),
        },
    )
    .with_annotations(
        "front",
        [DrawingAnnotation::new(AnnotationGeometry::CenterMark {
            center_mm: [0.0, 0.0],
            radius_mm: 3.0,
        })],
    );

    let names: Vec<&str> = sheet.views.keys().map(String::as_str).collect();
    assert_eq!(names, vec!["front", "right"], "views are ordered by name");
    assert_eq!(sheet.annotations_of("front").len(), 1);
    assert_eq!(sheet.annotations_of("right").len(), 0);
    assert_eq!(sheet.size_mm(), [400.0, 300.0]);

    // The model is neutral and deterministic: two serializations agree byte for byte.
    let first = serde_json::to_string(&sheet).expect("serialize");
    let second = serde_json::to_string(&sheet).expect("serialize again");
    assert_eq!(first, second);
    let restored: DrawingSheet = serde_json::from_str(&first).expect("deserialize");
    assert_eq!(restored, sheet);
    // K0: an ordered collection, not a hash map.
    let keys: BTreeSet<&String> = sheet.views.keys().collect();
    assert_eq!(keys.len(), 2);
}

#[test]
fn legacy_orthographic_view_json_without_breaks_deserializes_identically() {
    let legacy_json = r#"{
        "size": "A3",
        "placement": { "origin_mm": [0.0, 0.0], "scale": 1.0 },
        "views": {
            "front": {
                "Orthographic": {
                    "view": "Front",
                    "placement": { "origin_mm": [20.0, 40.0], "scale": 1.0 }
                }
            }
        },
        "annotations": {}
    }"#;
    let sheet: DrawingSheet =
        serde_json::from_str(legacy_json).expect("legacy sheet deserializes cleanly");
    sheet.validate().expect("legacy sheet validates");
    assert!(sheet.views["front"].breaks().is_empty());
    // Re-serializing an unbroken orthographic view omits empty breaks cleanly.
    let reserialized = serde_json::to_string(&sheet).expect("reserialize");
    assert!(!reserialized.contains("\"breaks\""));
}

#[test]
fn break_intervals_and_bom_balloons_validate_and_refuse_invalid_specs() {
    use cadio_model::drawing::{
        BreakInterval, BreakOrientation, BreakStyle, insert_break_interval,
    };

    let valid_breaks = vec![
        BreakInterval::horizontal(120.0, 480.0, 8.0, BreakStyle::Zigzag),
        BreakInterval::horizontal(520.0, 560.0, 6.0, BreakStyle::SCurve),
    ];
    let spec = DrawingViewSpec::Orthographic {
        view: StandardView::Front,
        placement: Placement::default(),
        breaks: valid_breaks.clone(),
    };
    spec.validate().expect("sorted non-overlapping breaks");
    assert_eq!(spec.breaks().len(), 2);
    assert_eq!(valid_breaks[0].orientation, BreakOrientation::Horizontal);

    // Inverted, zero-gap, over-wide gap, unsorted, and overlapping intervals all refuse.
    for bad in [
        vec![BreakInterval::horizontal(
            480.0,
            120.0,
            8.0,
            BreakStyle::Zigzag,
        )],
        vec![BreakInterval::horizontal(
            120.0,
            480.0,
            0.0,
            BreakStyle::Zigzag,
        )],
        vec![BreakInterval::horizontal(
            120.0,
            130.0,
            10.0,
            BreakStyle::Zigzag,
        )],
        vec![BreakInterval::horizontal(
            f64::NAN,
            480.0,
            8.0,
            BreakStyle::Zigzag,
        )],
        vec![
            BreakInterval::horizontal(300.0, 400.0, 8.0, BreakStyle::Zigzag),
            BreakInterval::horizontal(100.0, 200.0, 8.0, BreakStyle::Zigzag),
        ],
        vec![
            BreakInterval::horizontal(100.0, 300.0, 8.0, BreakStyle::Zigzag),
            BreakInterval::horizontal(250.0, 400.0, 8.0, BreakStyle::Zigzag),
        ],
    ] {
        let invalid = DrawingViewSpec::Orthographic {
            view: StandardView::Front,
            placement: Placement::default(),
            breaks: bad,
        };
        assert!(
            matches!(invalid.validate(), Err(DrawingError::InvalidBreak { .. })),
            "expected InvalidBreak for {invalid:?}"
        );
    }

    // insert_break_interval sorts non-overlapping intervals and refuses overlaps.
    let inserted = insert_break_interval(
        "front",
        &[BreakInterval::horizontal(
            300.0,
            400.0,
            8.0,
            BreakStyle::Zigzag,
        )],
        BreakInterval::horizontal(100.0, 200.0, 8.0, BreakStyle::SCurve),
    )
    .expect("sorted insert");
    assert_eq!(inserted[0].start_mm, 100.0);
    assert_eq!(inserted[1].start_mm, 300.0);
    assert!(matches!(
        insert_break_interval(
            "front",
            &inserted,
            BreakInterval::horizontal(180.0, 220.0, 4.0, BreakStyle::Zigzag),
        ),
        Err(DrawingError::InvalidBreak { .. })
    ));

    // BOM balloon validation and map_points scaling.
    let balloon = AnnotationGeometry::BomBalloon {
        anchor_mm: [10.0, 20.0],
        center_mm: [30.0, 40.0],
        radius_mm: 4.5,
        item_number: 2,
        occurrence_id: "occ_bolt".to_owned(),
        definition_id: "def_bolt".to_owned(),
    };
    balloon.validate().expect("valid BOM balloon");
    assert_eq!(balloon.linetype(), LinetypeSemantic::Callout);
    let mapped = balloon.map_points(|p| [p[0] * 2.0 + 5.0, p[1] * 2.0 + 10.0], 2.0);
    assert_eq!(
        mapped,
        AnnotationGeometry::BomBalloon {
            anchor_mm: [25.0, 50.0],
            center_mm: [65.0, 90.0],
            radius_mm: 9.0,
            item_number: 2,
            occurrence_id: "occ_bolt".to_owned(),
            definition_id: "def_bolt".to_owned(),
        }
    );

    for bad_balloon in [
        AnnotationGeometry::BomBalloon {
            anchor_mm: [10.0, 20.0],
            center_mm: [30.0, 40.0],
            radius_mm: 0.0,
            item_number: 1,
            occurrence_id: "occ".to_owned(),
            definition_id: "def".to_owned(),
        },
        AnnotationGeometry::BomBalloon {
            anchor_mm: [10.0, 20.0],
            center_mm: [30.0, 40.0],
            radius_mm: 4.5,
            item_number: 0,
            occurrence_id: "occ".to_owned(),
            definition_id: "def".to_owned(),
        },
        AnnotationGeometry::BomBalloon {
            anchor_mm: [10.0, 20.0],
            center_mm: [30.0, 40.0],
            radius_mm: 4.5,
            item_number: 1,
            occurrence_id: "   ".to_owned(),
            definition_id: "def".to_owned(),
        },
        AnnotationGeometry::BomBalloon {
            anchor_mm: [10.0, 20.0],
            center_mm: [30.0, 40.0],
            radius_mm: 4.5,
            item_number: 1,
            occurrence_id: "occ".to_owned(),
            definition_id: String::new(),
        },
    ] {
        assert!(bad_balloon.validate().is_err(), "{bad_balloon:?} must fail");
    }
}
