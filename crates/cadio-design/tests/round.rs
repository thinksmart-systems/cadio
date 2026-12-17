//! A plate with a round feature: a boss by union, a hole by removal.
//!
//! The volumes are closed forms. A 60 x 40 x 4 plate is 9600; a radius-5 boss standing 3 above
//! its top face adds 75π, and a radius-4 hole through it takes away 64π. The files have to hold
//! the same numbers: the STL is the tessellation of it, the STEP round-trips it.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadio_design::rules::check;
use cadio_design::{Checked, Context, Part, Rule, mm};
use cadio_kernel::mass::volume;
use cadio_model::commands::{BooleanParams, Command, CreateProfileParams, ProfileArc};
use cadio_model::{Tolerance, Unit};

const PLATE: f64 = 60.0 * 40.0 * 4.0;

fn context() -> Context {
    Context {
        kernel: "cadio-kernel 0.4.1".to_owned(),
        units: Unit::Millimetre,
        tolerance: Tolerance::default(),
    }
}

/// A circle of `radius` drawn as two half-turn arcs, swept from `below` to `above`.
fn disc(centre_x: f64, radius: f64, below: f64, above: f64) -> CreateProfileParams {
    CreateProfileParams {
        projections: Vec::new(),
        points: vec![[centre_x + radius, 0.0], [centre_x - radius, 0.0]],
        arcs: vec![
            ProfileArc {
                after: 0,
                through: [centre_x, radius],
            },
            ProfileArc {
                after: 1,
                through: [centre_x, -radius],
            },
        ],
        dimensions: Vec::new(),
        holes: Vec::new(),
        width: 0.0,
        height: 0.0,
        below,
        above,
        plane: Some("xy".to_owned()),
        at: 0.0,
        name: None,
    }
}

fn boolean(a: &str, b: &str, operation: &str) -> Command {
    Command::Boolean(BooleanParams {
        a: a.to_owned(),
        b: b.to_owned(),
        operation: operation.to_owned(),
        ..Default::default()
    })
}

/// A plate with a radius-5 boss standing 3 above its top face and a radius-4 hole through it.
fn cover() -> Part {
    Part::new("cover")
        .feature("wall", cadio_design::body_command(60.0, 40.0, 2.0, 2.0))
        .expect("one distinct id")
        .feature("boss", Command::CreateProfile(disc(20.0, 5.0, 1.0, 5.0)))
        .expect("one distinct id")
        .feature("raised", boolean("cover/wall", "cover/boss", "union"))
        .expect("one distinct id")
        .feature("hole", Command::CreateProfile(disc(-20.0, 4.0, 3.0, 3.0)))
        .expect("one distinct id")
        .feature(
            "drilled",
            boolean("cover/raised", "cover/hole", "difference"),
        )
        .expect("one distinct id")
        .rule(Rule::MinWall(mm(1.3)))
}

/// A plate with a radius-4 hole drilled through it.
fn bracket() -> Part {
    Part::new("bracket")
        .feature("wall", cadio_design::body_command(60.0, 40.0, 2.0, 2.0))
        .expect("one distinct id")
        .feature("hole", Command::CreateProfile(disc(0.0, 4.0, 3.0, 3.0)))
        .expect("one distinct id")
        .feature(
            "drilled",
            boolean("bracket/wall", "bracket/hole", "difference"),
        )
        .expect("one distinct id")
}

fn bodies() -> BTreeMap<String, cadio_model::Body> {
    BTreeMap::from([
        (
            "cover".to_owned(),
            cover().body().expect("a boss on a plate"),
        ),
        (
            "bracket".to_owned(),
            bracket().body().expect("a hole through a plate"),
        ),
    ])
}

#[test]
fn a_round_feature_composes_into_the_body_the_rules_measure() {
    let bodies = bodies();
    assert!(
        (volume(&bodies["cover"]) - (PLATE + 75.0 * PI - 64.0 * PI)).abs() < 1e-9,
        "9600 + 11π, measured {}",
        volume(&bodies["cover"])
    );
    assert!(
        (volume(&bodies["bracket"]) - (PLATE - 64.0 * PI)).abs() < 1e-9,
        "9600 - 64π, measured {}",
        volume(&bodies["bracket"])
    );
}

#[test]
fn the_mass_the_check_reports_is_the_composed_body() {
    let parts = vec![
        cover().rule(Rule::Mass {
            max_grams: 20.0,
            density: Some(0.00124),
        }),
        bracket().rule(Rule::Mass {
            max_grams: 20.0,
            density: Some(0.00124),
        }),
    ];
    let report = check(&parts, &bodies(), &[], &context());
    let mass: Vec<&cadio_design::Finding> = report
        .findings
        .iter()
        .filter(|finding| finding.subject.starts_with("mass"))
        .collect();
    assert_eq!(mass.len(), 2);
    assert_eq!(mass[0].value, "11.65 g", "{:?}", mass[0]);
    assert_eq!(mass[1].value, "11.95 g", "{:?}", mass[1]);
    assert_eq!(report.status(), cadio_design::Status::Passed);
}

#[test]
fn the_stl_holds_the_meshed_body_and_the_step_round_trips_it() {
    let parts = vec![cover(), bracket()];
    let bodies = bodies();
    let report = check(&parts, &bodies, &[], &context());
    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("the rules hold");

    let dir = std::env::temp_dir().join(format!("cadio-round-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch dir");

    let stl = checked.export_stl(&dir).expect("the STLs are written");
    assert_eq!(stl.len(), 2);
    for (path, expect) in stl
        .iter()
        .zip([PLATE + 75.0 * PI - 64.0 * PI, PLATE - 64.0 * PI])
    {
        let text = std::fs::read_to_string(path).expect("the file reads back");
        let triangles = cadio_exchange::stl::read_ascii(&text).expect("the mesh reads back");
        assert!(cadio_kernel::tessellate::is_closed(&triangles));
        let meshed = cadio_kernel::tessellate::mesh_volume(&triangles);
        assert!(
            (meshed - expect).abs() < 1.0,
            "the mesh is the closed form within a cubic millimetre: {meshed} against {expect}"
        );
    }

    let step = checked.export_step(&dir).expect("the STEPs are written");
    assert_eq!(step.len(), 2);
    for (path, name) in step.iter().zip(["cover", "bracket"]) {
        let (read, unit) = cadio_exchange::read_step(path).expect("the file reads back");
        assert_eq!(unit, Unit::Millimetre);
        assert!(
            (volume(&read) - volume(&bodies[name])).abs() < 1e-6,
            "{name} round-trips: {} against {}",
            volume(&read),
            volume(&bodies[name])
        );
    }
}
