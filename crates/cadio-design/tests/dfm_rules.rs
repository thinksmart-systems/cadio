#![allow(clippy::expect_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use cadio_design::rules::{Context, Process, Rule, Status, check_with_assembly};
use cadio_design::{Assembly, Axis, Outcome, Part, Placement, deg, eval_rust_dsl, mm};
use cadio_kernel::Limit;
use cadio_kernel::extrude::{extrude, extrude_on};
use cadio_model::{Plane, Point2, Point3, Profile, Tolerance, Unit, Vector3};

fn ctx() -> Context {
    Context {
        kernel: "cadio-kernel".to_owned(),
        units: Unit::Millimetre,
        tolerance: Tolerance::default(),
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Profile {
    Profile::polyline(&[
        Point2::new(x0, y0),
        Point2::new(x1, y0),
        Point2::new(x1, y1),
        Point2::new(x0, y1),
    ])
    .expect("valid rect")
}

#[test]
fn print_clearance_rule_passes_and_fails_by_process_preset() {
    let tol = Tolerance::default();
    let part_a = Part::new("a").rule(Rule::print_clearance(Process::Fdm));
    let part_b = Part::new("b");

    // 0.10 mm gap < FDM 0.30 mm -> fail.
    let body_a = extrude(
        &rect(0.0, 0.0, 10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("body a");
    let body_b_tight = extrude(
        &rect(10.10, 0.0, 20.10, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("body b tight");
    let mut tight_bodies = BTreeMap::new();
    tight_bodies.insert("a".to_owned(), body_a.clone());
    tight_bodies.insert("b".to_owned(), body_b_tight);

    let fail_report = check_with_assembly(
        &[part_a.clone(), part_b.clone()],
        &tight_bodies,
        &[],
        &ctx(),
        &[],
    );
    assert_eq!(fail_report.status(), Status::Failed);
    assert!(
        fail_report
            .findings
            .iter()
            .any(|f| f.subject.starts_with("print_clearance(fdm") && f.outcome == Outcome::Failed)
    );

    // 0.40 mm gap >= FDM 0.30 mm -> pass.
    let body_b_ok = extrude(
        &rect(10.40, 0.0, 20.40, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("body b ok");
    let mut ok_bodies = BTreeMap::new();
    ok_bodies.insert("a".to_owned(), body_a);
    ok_bodies.insert("b".to_owned(), body_b_ok);

    let pass_report = check_with_assembly(&[part_a, part_b], &ok_bodies, &[], &ctx(), &[]);
    assert_eq!(pass_report.status(), Status::Passed);
}

#[test]
fn print_clearance_rule_with_assembly_matches_by_definition() {
    let tol = Tolerance::default();
    let base = Part::new("base").rule(Rule::print_clearance(Process::Fdm));
    let lid = Part::new("lid");

    let unit_cube = extrude(
        &rect(0.0, 0.0, 10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("unit cube");
    let mut bodies = BTreeMap::new();
    bodies.insert("base".to_owned(), unit_cube.clone());
    bodies.insert("lid".to_owned(), unit_cube);

    // Assembly with 0.15 mm gap (< FDM 0.30 mm) -> must fail.
    let tight_asm = Assembly::new("enclosure")
        .place("base", Placement::origin(), 1)
        .expect("place base")
        .place("lid", Placement::at_x(mm(10.15)), 1)
        .expect("place lid");
    let fail_report = check_with_assembly(
        &[base.clone(), lid.clone()],
        &bodies,
        &[],
        &ctx(),
        &[tight_asm],
    );
    assert_eq!(fail_report.status(), Status::Failed);
    assert!(
        fail_report
            .findings
            .iter()
            .any(|f| f.subject.starts_with("print_clearance(fdm") && f.outcome == Outcome::Failed),
        "assembly with 0.15mm gap must fail FDM print_clearance: {:?}",
        fail_report.findings
    );

    // Assembly with 0.35 mm gap (>= FDM 0.30 mm) -> must pass.
    let ok_asm = Assembly::new("enclosure")
        .place("base", Placement::origin(), 1)
        .expect("place base")
        .place("lid", Placement::at_x(mm(10.35)), 1)
        .expect("place lid");
    let pass_report = check_with_assembly(&[base, lid], &bodies, &[], &ctx(), &[ok_asm]);
    assert_eq!(pass_report.status(), Status::Passed);
}

#[test]
fn max_overhang_rule_integrates_with_check_with_assembly() {
    let tol = Tolerance::default();
    let xz = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let dz = 10.0 / 3.0_f64.sqrt();
    let cantilever = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 0.0),
        Point2::new(10.0, 10.0),
        Point2::new(20.0, 10.0 + dz),
        Point2::new(20.0, 22.0),
        Point2::new(0.0, 22.0),
    ])
    .expect("cantilever profile");
    let body = extrude_on(&cantilever, xz, Limit::offset(6.0), Limit::offset(6.0), tol)
        .expect("cantilever");
    let mut bodies = BTreeMap::new();
    bodies.insert("bracket".to_owned(), body);

    let strict = Part::new("bracket").rule(Rule::max_overhang(deg(45.0), Axis::Z));
    let fail = check_with_assembly(&[strict], &bodies, &[], &ctx(), &[]);
    assert_eq!(fail.status(), Status::Failed);

    let relaxed = Part::new("bracket").rule(Rule::max_overhang(deg(65.0), Axis::Z));
    let pass = check_with_assembly(&[relaxed], &bodies, &[], &ctx(), &[]);
    assert_eq!(pass.status(), Status::Passed);
}

#[test]
fn dsl_evaluates_all_five_dfm_rules() {
    let source = r#"
use cadio_design::prelude::*;

pub fn bracket() -> Part {
    Part::new("bracket")
        .sketch(
            "body",
            Sketch::on(Plane::XY)
                .closed_loop([[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]])
                .extrude(mm(5.0), 5.0),
        )
        .rule(Rule::max_overhang(deg(45.0), Axis::Z))
        .rule(Rule::print_clearance(Process::Sla))
        .rule(Rule::min_internal_fillet(mm(2.0), Axis::Z))
        .rule(Rule::no_undercuts([Axis::Z, Axis::NegZ]))
        .rule(Rule::max_pocket_aspect_ratio(4.0, Axis::Z))
}
"#;
    let evaluated = eval_rust_dsl(source).expect("eval_rust_dsl with DFM rules");
    assert_eq!(evaluated.parts.len(), 1);
    let rules = evaluated.parts[0].rules();
    assert_eq!(
        rules,
        &[
            Rule::max_overhang(deg(45.0), Axis::Z),
            Rule::print_clearance(Process::Sla),
            Rule::min_internal_fillet(mm(2.0), Axis::Z),
            Rule::no_undercuts([Axis::Z, Axis::NegZ]),
            Rule::max_pocket_aspect_ratio(4.0, Axis::Z),
        ]
    );
}
