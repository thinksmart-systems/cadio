//! Tests for `Part::mirror`, `Assembly::pattern_linear`, `Assembly::pattern_circular`,
//! BOM counting, and L1/L2 `eval_rust_dsl` / `lift_document` round-trips.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_design::{
    Assembly, BomRow, Manifest, Part, Placement, emit_with_assemblies, eval_rust_dsl,
    lift_document, mm,
};
use cadio_kernel::mass::volume;
use cadio_kernel::tessellate;
use cadio_model::commands::{MIRROR, OCCURRENCE, PATTERN_CIRCULAR, PATTERN_LINEAR};
use cadio_model::{Document, DocumentId, Plane, Point3, Record, Tolerance, Unit, Vector3};

#[test]
fn part_mirror_across_arbitrary_plane_fills_pcurves_validates_and_preserves_volume() {
    let base_only = Part::new("bracket")
        .box_("plate", 30.0, 20.0, 2.0, 2.0)
        .cut_hole_at("bore", "plate", 6.0, 3.0, 2.5);
    let base_body = base_only.body().expect("base body builds");
    let base_vol = volume(&base_body);

    let oblique_plane = Plane::new(
        Point3::new(25.0, 5.0, 0.0),
        Vector3::new(1.0, 1.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
    );

    let mirrored_part = base_only.clone().mirror("mirrored", "plate", oblique_plane);
    mirrored_part
        .validate()
        .expect("mirrored part validates cleanly");
    let mirrored_body = mirrored_part.body().expect("mirrored body builds");

    // Every coedge pcurve is filled after reflection.
    for shell in &mirrored_body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    assert!(
                        coedge.pcurve.is_some(),
                        "face {} coedge missing filled pcurve after mirror",
                        face.id.value()
                    );
                }
            }
        }
    }

    // Kernel solid validation and mesh closure succeed, and volume is preserved.
    cadio_kernel::validate::validate(&mirrored_body)
        .expect("mirrored body is a valid closed solid");
    let tris = tessellate(&mirrored_body, Tolerance::default()).expect("tessellate mirrored");
    assert!(tessellate::is_closed(&tris), "mirrored mesh must close");
    let mirrored_vol = volume(&mirrored_body);
    assert!(
        (mirrored_vol - base_vol).abs() < 1e-4,
        "volume changed across mirror: base={base_vol}, mirrored={mirrored_vol}"
    );

    // Involution check: mirroring twice across the same plane restores original vertex positions.
    let double_mirrored = mirrored_part
        .mirror("restored", "mirrored", oblique_plane)
        .body()
        .expect("double mirror builds");
    let double_vol = volume(&double_mirrored);
    assert!((double_vol - base_vol).abs() < 1e-4);
    for (orig_v, back_v) in base_body.vertices.iter().zip(&double_mirrored.vertices) {
        assert!(
            orig_v.point.distance(back_v.point) < 1e-6,
            "double mirror did not restore vertex: {:?} vs {:?}",
            orig_v.point,
            back_v.point
        );
    }
}

#[test]
fn part_mirror_refuses_degenerate_plane_normal() {
    let degenerate = Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 0.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
    };

    let err = Part::new("p")
        .box_("b", 10.0, 10.0, 1.0, 1.0)
        .try_mirror("m", "b", degenerate)
        .expect_err("try_mirror must refuse zero-length normal");
    assert!(err.to_string().contains("normal"), "{err}");

    let invalid = Part::new("p")
        .box_("b", 10.0, 10.0, 1.0, 1.0)
        .mirror("m", "b", degenerate);
    let val_err = invalid
        .validate()
        .expect_err("validate must refuse zero-length normal");
    assert!(val_err.contains("normal"), "{val_err}");
    let body_refusal = invalid
        .body()
        .expect_err("body() must refuse zero-length normal");
    assert!(body_refusal.reason.contains("normal"), "{body_refusal:?}");
}

#[test]
fn assembly_pattern_linear_and_circular_expand_deterministically_and_count_bom() {
    let bolt = Part::new("bolt").cylinder("shank", 2.0, 10.0);
    let asm = Assembly::new("rack")
        .pattern_linear(
            "bolt",
            Placement::at(mm(10.0), mm(0.0), mm(0.0)),
            [3.0, 4.0, 0.0],
            3,
            10.0,
            2,
        )
        .expect("linear pattern succeeds")
        .pattern_circular(
            "pin",
            Placement::at(mm(20.0), mm(0.0), mm(5.0)),
            [0.0, 0.0, 5.0],
            [0.0, 0.0, 1.0],
            4,
            360.0,
            1,
        )
        .expect("circular pattern succeeds");

    assert_eq!(asm.occurrences().len(), 7);
    // Linear step normalized along [3, 4, 0] -> [0.6, 0.8, 0.0] * 10 = [6, 8, 0].
    assert_eq!(asm.occurrences()[0].placement.offset(), [10.0, 0.0, 0.0]);
    assert_eq!(asm.occurrences()[1].placement.offset(), [16.0, 8.0, 0.0]);
    assert_eq!(asm.occurrences()[2].placement.offset(), [22.0, 16.0, 0.0]);
    assert_eq!(asm.occurrences()[0].quantity, 2);

    // Circular pattern around Z: 0°, 90°, 180°, 270°.
    let c0 = asm.occurrences()[3].placement;
    let c1 = asm.occurrences()[4].placement;
    let c2 = asm.occurrences()[5].placement;
    let c3 = asm.occurrences()[6].placement;
    assert!((c0.offset()[0] - 20.0).abs() < 1e-6 && c0.offset()[1].abs() < 1e-6);
    assert!(c1.offset()[0].abs() < 1e-6 && (c1.offset()[1] - 20.0).abs() < 1e-6);
    assert!((c2.offset()[0] + 20.0).abs() < 1e-6 && c2.offset()[1].abs() < 1e-6);
    assert!(c3.offset()[0].abs() < 1e-6 && (c3.offset()[1] + 20.0).abs() < 1e-6);
    assert!((c1.turn() - 90.0).abs() < 1e-6);
    assert!((c2.turn() - 180.0).abs() < 1e-6 || (c2.turn() + 180.0).abs() < 1e-6);

    // BOM counts: 3 * 2 bolts = 6, 4 * 1 pins = 4.
    assert_eq!(
        asm.bom().unwrap(),
        vec![
            BomRow {
                definition: "bolt".to_owned(),
                quantity: 6,
            },
            BomRow {
                definition: "pin".to_owned(),
                quantity: 4,
            },
        ]
    );

    // Emitting into a Document Program emits 1 part body definition + 7 occurrence records
    // (zero duplicate solid bodies).
    let manifest = Manifest::parse("[project]\nunits = \"mm\"\n").unwrap();
    let doc = emit_with_assemblies(&[bolt], &[asm], &manifest).unwrap();
    let body_creators = doc
        .program
        .iter()
        .filter(|r| r.command != OCCURRENCE)
        .count();
    let occ_records = doc
        .program
        .iter()
        .filter(|r| r.command == OCCURRENCE)
        .count();
    assert_eq!(body_creators, 1);
    assert_eq!(occ_records, 7);

    // Partial sweep circular pattern (180 degrees across 3 instances -> 0°, 90°, 180°).
    let partial = Assembly::new("arc_array")
        .pattern_circular(
            "bolt",
            Placement::at(mm(10.0), mm(0.0), mm(0.0)),
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            3,
            180.0,
            1,
        )
        .expect("partial circular pattern");
    assert!((partial.occurrences()[2].placement.offset()[0] + 10.0).abs() < 1e-6);
    assert!(partial.occurrences()[2].placement.offset()[1].abs() < 1e-6);
}

#[test]
fn assembly_patterns_refuse_invalid_counts_and_degenerate_vectors() {
    assert!(
        Assembly::new("a")
            .pattern_linear("b", Placement::origin(), [1.0, 0.0, 0.0], 0, 10.0, 1)
            .is_err()
    );
    assert!(
        Assembly::new("a")
            .pattern_linear("b", Placement::origin(), [0.0, 0.0, 0.0], 3, 10.0, 1)
            .is_err()
    );
    assert!(
        Assembly::new("a")
            .pattern_linear("b", Placement::origin(), [1.0, 0.0, 0.0], 3, -5.0, 1)
            .is_err()
    );
    assert!(
        Assembly::new("a")
            .pattern_circular(
                "b",
                Placement::origin(),
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                0,
                360.0,
                1
            )
            .is_err()
    );
    assert!(
        Assembly::new("a")
            .pattern_circular(
                "b",
                Placement::origin(),
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                4,
                360.0,
                1
            )
            .is_err()
    );
    assert!(
        Assembly::new("a")
            .pattern_circular(
                "b",
                Placement::origin(),
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                4,
                0.0,
                1
            )
            .is_err()
    );
}

#[test]
fn eval_rust_dsl_and_lift_document_round_trip_mirror_and_patterns() {
    let source = r#"
use cadio_design::{Assembly, Part, Placement, mm};

pub fn bracket() -> Part {
    Part::new("bracket")
        .box_("left", 20.0, 10.0, 2.0, 2.0)
        .cut_hole_at("hole", "left", 4.0, 1.0, 1.5)
        .mirror(
            "right",
            "left",
            cadio_model::Plane::new(
                cadio_model::Point3::new(15.0, 0.0, 0.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
                cadio_model::Vector3::new(0.0, 1.0, 0.0),
            ),
        )
        .mirror_named(
            "right_copy",
            "Mirrored Copy",
            "left",
            cadio_model::Plane::xy(),
        )
}

pub fn product() -> Result<Assembly, String> {
    let mut assembly = Assembly::new("product");
    assembly = assembly.pattern_linear(
        "bracket",
        Placement::origin(),
        [1.0, 0.0, 0.0],
        3,
        30.0,
        1,
    )?;
    assembly = assembly.pattern_circular(
        "bracket",
        Placement::at(mm(20.0), mm(0.0), mm(0.0)),
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        4,
        360.0,
        2,
    )?;
    Ok(assembly)
}
"#;

    let eval = eval_rust_dsl(source).expect("DSL with mirror & patterns evaluates");
    assert_eq!(eval.parts.len(), 1);
    assert_eq!(eval.assemblies.len(), 1);
    assert_eq!(eval.assemblies[0].occurrences().len(), 7);
    assert_eq!(eval.assemblies[0].bom().unwrap()[0].quantity, 11); // 3*1 + 4*2

    // Check MIRROR records and AstBindingMap entries exist.
    let mirror_indices: Vec<usize> = eval
        .document
        .program
        .iter()
        .enumerate()
        .filter(|(_, r)| r.command == MIRROR)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(mirror_indices.len(), 2);
    assert!(eval.binding(mirror_indices[0], "origin[0]").is_some());
    assert!(eval.binding(mirror_indices[0], "normal[0]").is_some());

    // Reflected part builds a valid closed solid with exact volume.
    let body = eval.parts[0].body().expect("mirrored part builds");
    cadio_kernel::validate::validate(&body).expect("valid solid");
    let expected_vol = 20.0 * 10.0 * 4.0 - std::f64::consts::PI * 1.5 * 1.5 * 4.0;
    assert!((volume(&body) - expected_vol).abs() < 1e-2);

    // Lift back to Rust source and verify complete round-trip.
    let lifted = lift_document(&eval.document);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    assert!(lifted.source.contains(".mirror("), "{}", lifted.source);
    assert!(
        lifted.source.contains(".mirror_named("),
        "{}",
        lifted.source
    );

    let re_eval = eval_rust_dsl(&lifted.source).expect("lifted source re-evaluates");
    assert_eq!(re_eval.document.program.len(), eval.document.program.len());
    let re_body = re_eval.parts[0].body().expect("re-evaluated mirror builds");
    assert!((volume(&re_body) - volume(&body)).abs() < 1e-6);

    // Raw Document containing `doc.pattern_linear` and `doc.pattern_circular` also lifts cleanly.
    let mut raw_doc = Document::new(
        DocumentId::new("pat_doc").unwrap(),
        "pat_doc",
        Unit::Millimetre,
    );
    raw_doc.push(Record::new(
        "asm/lin#0",
        PATTERN_LINEAR,
        serde_json::json!({
            "definition": "bracket",
            "direction": [1.0, 0.0, 0.0],
            "count": 3,
            "spacing": 25.0,
            "offset": [0.0, 0.0, 0.0]
        }),
    ));
    raw_doc.push(Record::new(
        "asm/circ#0",
        PATTERN_CIRCULAR,
        serde_json::json!({
            "definition": "bracket",
            "origin": [0.0, 0.0, 0.0],
            "axis": [0.0, 0.0, 1.0],
            "count": 4,
            "angle_degrees": 360.0
        }),
    ));
    let lifted_pat = lift_document(&raw_doc);
    assert!(
        lifted_pat.is_complete(),
        "raw patterns must lift cleanly: {:?}",
        lifted_pat.unlifted
    );
    assert!(lifted_pat.source.contains(".pattern_linear("));
    assert!(lifted_pat.source.contains(".pattern_circular("));
    let re_pat = eval_rust_dsl(&lifted_pat.source).expect("lifted pattern DSL evaluates");
    assert_eq!(re_pat.assemblies[0].occurrences().len(), 7);
}

#[test]
fn nested_mounts_preserve_the_local_frame_through_a_quarter_turn() {
    for tilt in [45.0, -45.0, 45.0 - 1e-8, -45.0 + 1e-8] {
        let inner = Placement::at(mm(12.), mm(3.), mm(1.))
            .turned(20.)
            .tilted(tilt);
        let outer = Placement::at(mm(80.), mm(0.), mm(0.))
            .tilted(tilt)
            .rolled(35.);
        let carrier = Assembly::new("carrier").place("plate", inner, 2).unwrap();
        let module = Assembly::new("module").place("carrier", outer, 3).unwrap();
        let leaves = Assembly::try_leaves(&[carrier, module]).unwrap();
        let world = leaves[0].placement;
        let local = Placement::from_occurrence_placement(
            world
                .to_occurrence_placement()
                .relative_to(outer.to_occurrence_placement()),
        );
        for point in [[0.; 3], [10., -5., 4.], [0., 20., 0.], [0., 0., 30.]] {
            let start = inner.offset_of_point(point);
            let expected = outer.offset_of_point(start);
            let restored = local.offset_of_point(point);
            let actual = world.offset_of_point(point);
            for axis in 0..3 {
                assert!((expected[axis] - actual[axis]).abs() < 1e-9, "{world:?}");
                assert!((start[axis] - restored[axis]).abs() < 1e-9, "{local:?}");
            }
        }
    }
}
