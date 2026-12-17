//! Forty parts of a thousand faces each, checked in the time the roadmap allows.
//!
//! Each part is a thousand-sided prism: a circle drawn finely, which is the cheapest way to make
//! a body with a thousand faces and still be a real body — every face is a plane, the mesh closes,
//! and the minimum-wall measurement has a thousand faces to cast a ray from.
//!
//! The five-second bound is the roadmap's gate, and it is a release bound: a debug build of the
//! kernel is about eleven times slower, so the debug run records its number and holds a bound it
//! can keep.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;
use std::time::Instant;

use cadio_design::rules::check;
use cadio_design::{Context, Part, Placement, Rule, mm};
use cadio_model::commands::{Command, CreateProfileParams};
use cadio_model::{Tolerance, Unit};

fn polygon(sides: usize, radius: f64) -> CreateProfileParams {
    let points = (0..sides)
        .map(|index| {
            let angle = std::f64::consts::TAU * index as f64 / sides as f64;
            [radius * angle.cos(), radius * angle.sin()]
        })
        .collect();
    CreateProfileParams {
        projections: Vec::new(),
        points,
        arcs: Vec::new(),
        dimensions: Vec::new(),
        holes: Vec::new(),
        width: 0.0,
        height: 0.0,
        below: 2.0,
        above: 2.0,
        plane: Some("xy".to_owned()),
        at: 0.0,
        name: None,
    }
}

fn context() -> Context {
    Context {
        kernel: "cadio-kernel 0.4.1".to_owned(),
        units: Unit::Millimetre,
        tolerance: Tolerance::default(),
    }
}

#[test]
fn forty_parts_of_a_thousand_faces_check_inside_the_gate() {
    let count = 40usize;
    let mut parts = Vec::with_capacity(count);
    let mut bodies = BTreeMap::new();
    for index in 0..count {
        let part = Part::new(format!("part{index}"))
            // A thousand-sided prism: one lateral face per side and two caps, and every face is
            // a plane the wall measurement can cast a ray from.
            .feature("plate", Command::CreateProfile(polygon(1000, 10.0)))
            .expect("one distinct id")
            .placed(Placement::at(
                mm(50.0 * (index % 8) as f64),
                mm(50.0 * (index / 8) as f64),
                mm(0.0),
            ))
            .rule(Rule::MinWall(mm(1.0)));
        let body = part.body().expect("a prism with a notch");
        bodies.insert(part.name().to_owned(), body);
        parts.push(part);
    }
    let faces: usize = bodies.values().map(|body| body.face_count()).sum();
    println!(
        "{count} parts, {faces} faces in all ({:.0} each)",
        faces as f64 / count as f64
    );

    let started = Instant::now();
    let report = check(&parts, &bodies, &[], &context());
    let took = started.elapsed();
    println!("check of {count} parts took {:.3} s", took.as_secs_f64());
    // Every part declares a wall rule, and interference measures all 780 pairs.
    assert!(
        report
            .findings
            .iter()
            .filter(|finding| finding.kind == "rule")
            .count()
            == count
    );
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.kind == "clear" && finding.value == "780 pairs"),
        "{:?}",
        report.findings.last()
    );
    let bound = if cfg!(debug_assertions) { 60.0 } else { 5.0 };
    assert!(
        took.as_secs_f64() < bound,
        "{:.3} s against the {bound} s gate",
        took.as_secs_f64()
    );
}
