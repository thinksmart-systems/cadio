//! A part's body is its features, applied in order.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use cadio_design::rules::{Refusal, check};
use cadio_design::{Context, Part, Placement, Rule, Status, mm};
use cadio_kernel::mass::volume;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, tessellate};
use cadio_model::commands::{BooleanParams, Command, CreateBodyParams, FilletParams};
use cadio_model::{Tolerance, Unit};

fn box_command(width: f64, height: f64, below: f64, above: f64) -> Command {
    Command::CreateBody(CreateBodyParams {
        width,
        height,
        below,
        above,
        name: None,
        plane: None,
    })
}

/// A 120 x 160 x 20 plate with a 40 x 40 pocket cut from the top.
///
/// The tool runs from `above` down to `-below`, so the floor is `20 - (10 + below)` thick: 4 mm
/// at 6, 1 mm at 9. It reaches past the top face rather than ending on it, because two coincident
/// faces are outside the boolean's closure.
fn tray(pocket_below: f64) -> Part {
    Part::new("tray")
        .feature("wall", box_command(120.0, 160.0, 10.0, 10.0))
        .expect("one distinct id")
        .feature("pocket", box_command(40.0, 40.0, pocket_below, 12.0))
        .expect("one distinct id")
        .feature(
            "cut",
            Command::Boolean(BooleanParams {
                a: "tray/wall".to_owned(),
                b: "tray/pocket".to_owned(),
                operation: "difference".to_owned(),
                ..Default::default()
            }),
        )
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
        .rule(Rule::Mass {
            max_grams: 500.0,
            density: Some(0.00124),
        })
}

fn context() -> Context {
    Context {
        kernel: "cadio-kernel 0.4.1".to_owned(),
        units: Unit::Millimetre,
        tolerance: Tolerance::default(),
    }
}

#[test]
fn a_part_composes_its_bodies_in_order() {
    let body = tray(6.0).body().expect("a plate with a pocket");
    // 120 x 160 x 20 less a 40 x 40 x 16 pocket.
    assert!(
        (volume(&body) - 358_400.0).abs() < 1e-6,
        "measured {}",
        volume(&body)
    );
    assert!(body.sweep.is_none(), "a boolean rebuilds the body");
}

#[test]
fn a_rule_answers_the_composed_body() {
    let parts = vec![tray(6.0)];
    let bodies = BTreeMap::from([("tray".to_owned(), tray(6.0).body().expect("a body"))]);
    let report = check(&parts, &bodies, &[], &context());
    assert_eq!(report.status(), Status::Passed);
    let wall = report
        .findings
        .iter()
        .find(|finding| finding.subject.starts_with("min_wall"))
        .expect("a wall");
    assert!(wall.value.starts_with("4.00"), "{}", wall.value);
    let mass = report
        .findings
        .iter()
        .find(|finding| finding.subject.starts_with("mass"))
        .expect("a mass");
    assert_eq!(mass.value, "444.42 g");
}

#[test]
fn a_deeper_pocket_thins_the_floor_and_flips_the_wall_rule() {
    let parts = vec![tray(9.0)];
    let bodies = BTreeMap::from([("tray".to_owned(), tray(9.0).body().expect("a body"))]);
    let report = check(&parts, &bodies, &[], &context());
    let wall = report
        .findings
        .iter()
        .find(|finding| finding.subject.starts_with("min_wall"))
        .expect("a wall");
    assert_eq!(wall.outcome.words(), "FAIL");
    assert!(wall.value.starts_with("1.00"), "{}", wall.value);
    assert_eq!(report.status(), Status::Failed);
    // The mass changes with the pocket, and the value the check prints is the composed one.
    let mass = report
        .findings
        .iter()
        .find(|finding| finding.subject.starts_with("mass"))
        .expect("a mass");
    assert_eq!(mass.value, "438.46 g");
}

#[test]
fn a_fillet_after_a_boolean_is_refused_in_the_kernels_words() {
    let part = tray(6.0)
        .feature(
            "round",
            Command::Fillet(FilletParams {
                id: "tray/cut".to_owned(),
                edges: None,
                radius: 2.0,
                ..Default::default()
            }),
        )
        .expect("one distinct id");
    let refusal = part.body().expect_err("a boolean rebuilds the body");
    assert!(
        refusal.reason.contains("was not swept from a profile"),
        "{}",
        refusal.reason
    );
    assert_eq!(refusal.capability, "doc.fillet");
}

#[test]
fn a_rule_on_a_body_that_was_refused_quotes_the_refusal() {
    let part = tray(6.0)
        .feature(
            "round",
            Command::Fillet(FilletParams {
                id: "tray/cut".to_owned(),
                edges: None,
                radius: 2.0,
                ..Default::default()
            }),
        )
        .expect("one distinct id");
    let refusal: Refusal = part.body().expect_err("the fillet is refused");
    let parts = vec![part];
    let report = check(&parts, &BTreeMap::new(), &[refusal], &context());
    let wall = report
        .findings
        .iter()
        .find(|finding| finding.subject.starts_with("min_wall"))
        .expect("a wall");
    assert_eq!(wall.outcome.words(), "refused");
    assert!(wall.value.starts_with("refused: "), "{}", wall.value);
    assert!(
        wall.value.contains("was not swept from a profile"),
        "{}",
        wall.value
    );
}

#[test]
fn a_fillet_rounds_a_body_its_own_part_built() {
    let part = Part::new("block")
        .feature("box", box_command(20.0, 20.0, 5.0, 5.0))
        .expect("one distinct id")
        .feature(
            "round",
            Command::Fillet(FilletParams {
                id: "block/box".to_owned(),
                edges: None,
                radius: 2.0,
                ..Default::default()
            }),
        )
        .expect("one distinct id");
    let body = part.body().expect("a swept body rounds");
    assert!(body.sweep.is_some(), "the fillet re-sweeps the profile");
    assert!(
        volume(&body) < 20.0 * 20.0 * 10.0,
        "rounding removes material"
    );
}

/// Several features in a row on one plate: each statement is a boolean against the body before
/// it, and the pieces stay planar so the cell decomposition carries them.
#[test]
fn a_plate_takes_several_pockets_in_a_row() {
    use cadio_model::commands::CreateProfileParams;

    fn rect(x: f64, y: f64, width: f64, height: f64, below: f64, above: f64) -> Command {
        let (half_width, half_height) = (width / 2.0, height / 2.0);
        Command::CreateProfile(CreateProfileParams {
            projections: Vec::new(),
            points: vec![
                [x - half_width, y - half_height],
                [x + half_width, y - half_height],
                [x + half_width, y + half_height],
                [x - half_width, y + half_height],
            ],
            arcs: Vec::new(),
            dimensions: Vec::new(),
            holes: Vec::new(),
            width: 0.0,
            height: 0.0,
            below,
            above,
            plane: Some("xy".to_owned()),
            at: 0.0,
            name: None,
        })
    }

    let part = Part::new("panel")
        .feature("plate", box_command(100.0, 60.0, 2.0, 2.0))
        .expect("one")
        .feature("port", rect(-25.0, 0.0, 20.0, 10.0, 0.5, 3.0))
        .expect("one")
        .feature(
            "first",
            Command::Boolean(BooleanParams {
                a: "panel/plate".to_owned(),
                b: "panel/port".to_owned(),
                operation: "difference".to_owned(),
                ..Default::default()
            }),
        )
        .expect("one")
        .feature("slot", rect(25.0, 0.0, 10.0, 10.0, 0.5, 3.0))
        .expect("one")
        .feature(
            "second",
            Command::Boolean(BooleanParams {
                a: "panel/first".to_owned(),
                b: "panel/slot".to_owned(),
                operation: "difference".to_owned(),
                ..Default::default()
            }),
        )
        .expect("one")
        // A notch that reaches past the outline: the plate loses its corner.
        .feature("notch", rect(50.0, 30.0, 20.0, 20.0, 3.0, 3.0))
        .expect("one")
        .feature(
            "third",
            Command::Boolean(BooleanParams {
                a: "panel/second".to_owned(),
                b: "panel/notch".to_owned(),
                operation: "difference".to_owned(),
                ..Default::default()
            }),
        )
        .expect("one");
    let body = part.body().expect("three cuts in a row");
    // 100 x 60 x 4, less 20 x 10 x 2.5, less 10 x 10 x 2.5, less the 10 x 10 corner.
    let expect = 24_000.0 - 500.0 - 250.0 - 400.0;
    assert!(
        (volume(&body) - expect).abs() < 1e-9,
        "22850, measured {}",
        volume(&body)
    );
    let mesh = cadio_kernel::tessellate::tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(cadio_kernel::tessellate::is_closed(&mesh));
}

/// A nested placement is the leaf's own, then each parent's: applying it to a body is applying
/// both, and the composed angles are the rotation product.
#[test]
fn a_nested_placement_is_the_leaf_inside_its_parent() {
    use cadio_design::Placement;
    let plate = cadio_design::Part::new("plate")
        .feature("wall", cadio_design::body_command(20.0, 10.0, 2.0, 2.0))
        .expect("a plate")
        .body()
        .expect("a body");
    for (child, parent) in [
        (
            Placement::at(mm(30.0), mm(0.0), mm(0.0)),
            Placement::at(mm(0.0), mm(0.0), mm(20.0)).turned(90.0),
        ),
        (
            Placement::at(mm(5.0), mm(7.0), mm(11.0)).tilted(30.0),
            Placement::at(mm(-4.0), mm(2.0), mm(1.0))
                .rolled(45.0)
                .turned(20.0),
        ),
    ] {
        let both = parent.apply(&child.apply(&plate));
        let one = child.then(&parent).apply(&plate);
        let volume = |body: &cadio_model::Body| cadio_kernel::mass::volume(body);
        assert!(
            (volume(&both) - volume(&one)).abs() <= 1e-9,
            "the composed placement puts the part where both do"
        );
        // And a corner lands in the same place: the rotation is the product, not an average.
        let centre = |body: &cadio_model::Body| {
            let mut sum = [0.0; 3];
            for vertex in &body.vertices {
                sum[0] += vertex.point.x;
                sum[1] += vertex.point.y;
                sum[2] += vertex.point.z;
            }
            let count = body.vertices.len() as f64;
            [sum[0] / count, sum[1] / count, sum[2] / count]
        };
        let (a, b) = (centre(&both), centre(&one));
        for axis in 0..3 {
            assert!(
                (a[axis] - b[axis]).abs() < 1e-6,
                "the body sits in one place: {a:?} against {b:?}"
            );
        }
    }
}

#[test]
fn aligned_faces_do_not_bound_an_intersection() {
    let intersect = |tolerance| {
        Part::new("thin")
            .box_("a", 10.0, 10.0, 5.0, 5.0)
            .box_("stock", 5.0, 6.0, 3.0, 3.0)
            .place_feature("b", "stock", Placement::at(mm(7.4995), mm(0.0), mm(0.0)))
            .intersect_fuzzy("overlap", "a", "b", tolerance)
            .body()
    };
    assert!(intersect(0.001).is_err());
    let thin = intersect(0.0001).unwrap();
    validate(&thin).unwrap();
    assert!(is_closed(&tessellate(&thin, thin.tolerance).unwrap()));
    assert!((volume(&thin) - 0.018).abs() < 1e-9);
}

#[test]
fn exact_and_unshifted_fuzzy_operations_share_the_same_boundary() {
    for (operation, expected) in [
        ("union", 1728.0),
        ("subtract", 1344.0),
        ("intersect", 256.0),
    ] {
        let build = |fuzzy_tolerance| {
            Part::new("joint")
                .box_("plate", 20.0, 20.0, 2.0, 2.0)
                .box_("tool", 8.0, 8.0, 3.0, 3.0)
                .feature(
                    "joint",
                    Command::Boolean(BooleanParams {
                        a: "joint/plate".into(),
                        b: "joint/tool".into(),
                        operation: operation.into(),
                        fuzzy_tolerance,
                        tools: vec![],
                    }),
                )
                .unwrap()
                .body()
                .unwrap()
        };
        let exact = build(None);
        validate(&exact).unwrap();
        assert!((volume(&exact) - expected).abs() < 1e-6);
        assert!(
            exact == build(Some(1e-10)),
            "{operation} changed topology without moving any geometry"
        );
    }
}

#[test]
fn a_multi_body_operation_cannot_consume_the_same_tool_twice() {
    for tools in [vec!["b"], vec!["c", "c"]] {
        let command = Command::Boolean(BooleanParams {
            a: "a".into(),
            b: "b".into(),
            operation: "difference".into(),
            tools: tools.into_iter().map(str::to_owned).collect(),
            fuzzy_tolerance: None,
        });
        let error = Part::new("joint")
            .feature("cut", command)
            .expect_err("duplicate tools");
        assert!(error.to_string().contains("distinct"));
    }
}
