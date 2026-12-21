//! A rule is declared on the part; evaluation answers it and states what it measured at.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeMap;

use cadio_design::rules::{Refusal, check};
use cadio_design::{Context, Exit, FailOn, Manifest, Part, Placement, Rule, Status, mm};
use cadio_kernel::{Limit, extrude, extrude_on};
use cadio_model::{Body, Plane, Point3, Profile, Tolerance, Unit, Vector3};

fn context() -> Context {
    Context {
        kernel: "cadio-kernel 0.4.1".to_owned(),
        units: Unit::Millimetre,
        tolerance: Tolerance::default(),
    }
}

fn body(width: f64, height: f64, thickness: f64) -> Body {
    extrude(
        &Profile::rectangle(width, height),
        Limit::offset(thickness / 2.0),
        Limit::offset(thickness / 2.0),
        Tolerance::default(),
    )
    .expect("a plate extrudes")
}

fn command(width: f64) -> cadio_model::commands::Command {
    cadio_model::commands::Command::CreateBody(cadio_model::commands::CreateBodyParams {
        width,
        ..Default::default()
    })
}

fn part(name: &str) -> Part {
    Part::new(name)
        .feature("wall", command(20.0))
        .expect("the wall")
}

fn wall_of(thickness: f64) -> BTreeMap<String, Body> {
    let mut bodies = BTreeMap::new();
    bodies.insert("frame".to_owned(), body(20.0, 20.0, thickness));
    bodies
}

fn refusal(capability: &str) -> Refusal {
    Refusal {
        capability: capability.to_owned(),
        entity: "frame/port".to_owned(),
        reason: "this closure cuts a round hole through a plate".to_owned(),
        at: None,
    }
}

#[test]
fn a_minimum_wall_holds_when_the_material_is_thick_enough() {
    let parts = vec![part("frame").rule(Rule::MinWall(mm(1.2)))];
    let report = check(&parts, &wall_of(2.0), &[], &context());
    assert_eq!(report.status(), Status::Passed);
    assert!(
        report.findings[0].value.starts_with("2.00 at "),
        "{}",
        report.findings[0].value
    );
}

#[test]
fn a_minimum_wall_fails_and_names_the_entity_and_the_value() {
    let parts = vec![part("frame").rule(Rule::MinWall(mm(1.2)))];
    let report = check(&parts, &wall_of(1.0), &[], &context());
    assert_eq!(report.status(), Status::Failed);
    let finding = &report.findings[0];
    assert_eq!(finding.entity, "frame");
    assert_eq!(finding.subject, "min_wall(1.2)");
    assert!(finding.value.starts_with("1.00 at "), "{}", finding.value);
    assert_eq!(finding.outcome.words(), "FAIL");
}

#[test]
fn a_wall_thinned_from_1_5_to_1_2_fails_the_check_within_a_second() {
    let started = std::time::Instant::now();
    let parts = vec![part("frame").rule(Rule::MinWall(mm(1.3)))];
    let before = check(&parts, &wall_of(1.5), &[], &context());
    assert_eq!(before.status(), Status::Passed);
    assert!(before.findings[0].value.starts_with("1.50 at "));

    let after = check(&parts, &wall_of(1.2), &[], &context());
    assert_eq!(after.status(), Status::Failed);
    assert_eq!(after.findings[0].entity, "frame");
    assert_eq!(after.findings[0].subject, "min_wall(1.3)");
    assert!(after.findings[0].value.starts_with("1.20 at "));
    assert!(started.elapsed().as_secs_f64() < 1.0);
}

#[test]
fn a_mass_rule_needs_a_density_and_says_so() {
    let parts = vec![part("frame").rule(Rule::Mass {
        max_grams: 180.0,
        density: None,
    })];
    let report = check(&parts, &wall_of(2.0), &[], &context());
    assert_eq!(report.findings[0].outcome.words(), "refused");
    assert_eq!(report.findings[0].value, "no density declared");
    assert_eq!(report.status(), Status::Failed);
}

#[test]
fn a_mass_rule_answered_reports_grams() {
    let parts = vec![part("frame").rule(Rule::Mass {
        max_grams: 180.0,
        // Aluminium, grams per cubic millimetre.
        density: Some(0.0027),
    })];
    let report = check(&parts, &wall_of(2.0), &[], &context());
    assert_eq!(report.status(), Status::Passed);
    assert_eq!(report.findings[0].value, "2.16 g");
}

#[test]
fn an_unconfirmed_refusal_fails_and_quotes_the_kernel() {
    let parts = vec![part("frame")];
    let report = check(&parts, &BTreeMap::new(), &[refusal("hole")], &context());
    let finding = &report.findings[0];
    assert_eq!(finding.kind, "refuse");
    assert_eq!(finding.entity, "frame/port");
    assert_eq!(finding.outcome.words(), "refused");
    assert!(finding.value.contains("round hole"), "{finding:?}");
    assert_eq!(report.exit(), Exit::Findings);
}

#[test]
fn a_confirmed_refusal_holds_and_keeps_its_reason() {
    let parts = vec![part("frame").allow_refused("hole", "the port is a slot here")];
    let report = check(&parts, &BTreeMap::new(), &[refusal("hole")], &context());
    let finding = &report.findings[0];
    assert_eq!(finding.outcome.words(), "ok");
    assert!(
        finding.value.contains("the port is a slot here"),
        "{finding:?}"
    );
    assert_eq!(report.exit(), Exit::Passed);
}

#[test]
fn a_confirmation_that_matches_nothing_is_stale() {
    let parts = vec![part("frame").allow_refused("hole", "kept for an older kernel")];
    let report = check(&parts, &BTreeMap::new(), &[], &context());
    let finding = &report.findings[0];
    assert_eq!(finding.kind, "stale");
    assert_eq!(finding.outcome.words(), "FAIL");
    assert_eq!(report.status(), Status::Failed);
}

#[test]
fn a_policy_decides_which_findings_stop_the_run() {
    let parts = vec![part("frame")];
    let report = check(&parts, &BTreeMap::new(), &[refusal("hole")], &context());
    assert_eq!(report.status(), Status::Failed);
    assert_eq!(
        report.status_with(&[FailOn::RuleFail]),
        Status::Passed,
        "a project that reads a refusal without gating on it passes its own run"
    );
    assert_eq!(
        report.status_with(&[FailOn::UnallowedRefusal]),
        Status::Failed
    );
    assert_eq!(report.exit_with(&[FailOn::RuleFail]), Exit::Passed);
    assert_eq!(
        report.exit_with(&[FailOn::UnallowedRefusal]),
        Exit::Findings
    );
}

/// Two parts sit 30 apart with a 20 wide face, so the surfaces are 10 apart.
fn two_placed_parts(gap_declared: f64, tolerance: f64) -> (Vec<Part>, BTreeMap<String, Body>) {
    let parts = vec![
        part("frame").rule(Rule::Fit {
            with: "lid",
            declared: mm(gap_declared),
            tolerance: mm(tolerance),
        }),
        part("lid").placed(Placement::at(mm(30.0), mm(0.0), mm(0.0))),
    ];
    let mut bodies = BTreeMap::new();
    bodies.insert("frame".to_owned(), body(20.0, 20.0, 2.0));
    bodies.insert(
        "lid".to_owned(),
        body(20.0, 20.0, 2.0).translated([30.0, 0.0, 0.0]),
    );
    (parts, bodies)
}

#[test]
fn a_fit_measures_the_gap_between_two_placed_parts() {
    let (parts, bodies) = two_placed_parts(10.0, 0.10);
    let report = check(&parts, &bodies, &[], &context());
    let fit = report
        .findings
        .iter()
        .find(|finding| finding.kind == "fit")
        .expect("a fit");
    assert_eq!(fit.subject, "gap(10.00 ±0.10)");
    assert_eq!(fit.entity, "frame ↔ lid");
    assert!(fit.value.starts_with("10.00 at frame:"), "{}", fit.value);
    assert!(fit.value.ends_with(":lid"), "{}", fit.value);
    assert_eq!(fit.outcome.words(), "ok");
    assert_eq!(report.status(), Status::Passed);
}

#[test]
fn a_fit_fails_when_the_parts_land_outside_it() {
    let (parts, mut bodies) = two_placed_parts(10.0, 0.10);
    bodies.insert(
        "lid".to_owned(),
        body(20.0, 20.0, 2.0).translated([30.5, 0.0, 0.0]),
    );
    let report = check(&parts, &bodies, &[], &context());
    let fit = report
        .findings
        .iter()
        .find(|finding| finding.kind == "fit")
        .expect("a fit");
    assert!(fit.value.starts_with("10.50 at "), "{}", fit.value);
    assert_eq!(fit.outcome.words(), "FAIL");
    assert_eq!(report.status_with(&[FailOn::FitOutOfBand]), Status::Failed);
}

#[test]
fn a_fit_against_a_part_that_built_no_body_is_refused() {
    let parts = vec![part("frame").rule(Rule::Fit {
        with: "lid",
        declared: mm(0.80),
        tolerance: mm(0.05),
    })];
    let report = check(&parts, &wall_of(2.0), &[], &context());
    let fit = report
        .findings
        .iter()
        .find(|finding| finding.kind == "fit")
        .expect("a fit");
    assert_eq!(fit.outcome.words(), "refused");
    assert_eq!(fit.value, "`lid` built no body");
}

#[test]
fn a_clearance_is_the_least_gap_and_fails_below_it() {
    let (_, bodies) = two_placed_parts(10.0, 0.10);
    let spacing = |least: f64| {
        let parts = vec![part("frame").rule(Rule::Clearance {
            with: "lid",
            least: mm(least),
        })];
        let report = check(&parts, &bodies, &[], &context());
        let finding = report
            .findings
            .iter()
            .find(|finding| finding.subject.starts_with("clearance"))
            .expect("a clearance")
            .clone();
        (finding, report.status())
    };
    assert_eq!(spacing(9.0).0.outcome.words(), "ok");
    assert_eq!(spacing(9.0).1, Status::Passed);
    assert!(
        spacing(12.0).0.value.starts_with("10.00 at "),
        "{}",
        spacing(12.0).0.value
    );
    assert_eq!(spacing(12.0).0.outcome.words(), "FAIL");
    assert_eq!(spacing(12.0).1, Status::Failed);
}

#[test]
fn a_part_with_no_body_is_refused_rather_than_passed() {
    let parts = vec![part("frame").rule(Rule::MinWall(mm(1.2)))];
    let report = check(&parts, &BTreeMap::new(), &[], &context());
    let rule = report
        .findings
        .iter()
        .find(|finding| finding.kind == "rule")
        .expect("the rule's own answer");
    assert_eq!(rule.outcome.words(), "refused");
    assert_eq!(rule.value, "no body built");
    let interference = report
        .findings
        .iter()
        .find(|finding| finding.kind == "hit")
        .expect("the pair has nothing to measure");
    assert_eq!(interference.outcome.words(), "refused");
    assert!(
        interference.value.contains("`frame`"),
        "{}",
        interference.value
    );
}

/// Findings are ordered part, then rule, then entity, and the same report prints the same
/// bytes twice.
#[test]
fn findings_order_by_part_then_rule_then_entity() {
    let parts = vec![
        part("frame").rule(Rule::MinWall(mm(1.2))).rule(Rule::Mass {
            max_grams: 10.0,
            density: Some(0.0027),
        }),
        part("back_cover").rule(Rule::MinWall(mm(1.5))),
    ];
    let mut bodies = wall_of(2.0);
    // The second part sits away from the first, so the report is rules only plus one clear
    // interference line.
    bodies.insert("back_cover".to_owned(), box_at("back_cover", 100.0).1);
    let report = check(&parts, &bodies, &[], &context());
    let keys: Vec<(String, String)> = report
        .findings
        .iter()
        .map(|finding| (finding.entity.clone(), finding.subject.clone()))
        .collect();
    assert_eq!(
        keys,
        vec![
            ("assembly".to_owned(), "interference".to_owned()),
            ("back_cover".to_owned(), "min_wall(1.5)".to_owned()),
            ("frame".to_owned(), "mass(<= 10 g)".to_owned()),
            ("frame".to_owned(), "min_wall(1.2)".to_owned()),
        ]
    );
    assert_eq!(
        report.text(),
        check(&parts, &bodies, &[], &context()).text()
    );
}

#[test]
fn the_context_states_the_projects_own_tolerance() {
    let manifest = Manifest::parse(
        "[project]\nunits = \"mm\"\nkernel = \"cadio-kernel 0.4.1\"\n[check]\ntolerance = \"0.2\"\n",
    )
    .expect("a project");
    let context = Context::from_manifest(&manifest);
    assert!((context.tolerance.linear() - 0.2).abs() < 1e-12);
    assert!(
        context.header().ends_with("tol=0.2"),
        "{}",
        context.header()
    );
}

/// A refusal names the statement that asked.
#[test]
fn a_refusal_carries_the_line_that_asked() {
    let mut where_ = refusal("hole");
    where_.at = Some(cadio_model::SourceLocation::new("src/lib.rs", 12));
    let parts = vec![part("frame")];
    let report = check(&parts, &BTreeMap::new(), &[where_], &context());
    assert!(
        report.findings[0].value.ends_with("@ src/lib.rs:12"),
        "{:?}",
        report.findings[0].value
    );
}

/// A box whose centre sits at `x`, so two parts can be placed apart.
fn box_at(name: &str, x: f64) -> (Part, Body) {
    let plane = Plane::new(
        Point3::new(x, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let body = extrude_on(
        &Profile::rectangle(10.0, 10.0),
        plane,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box");
    (part(name), body)
}

#[test]
fn two_parts_that_share_space_are_a_hit_and_the_policy_gates_it() {
    let (first, one) = box_at("frame", 0.0);
    let (second, other) = box_at("lid", 2.0);
    let parts = vec![first, second];
    let mut bodies = BTreeMap::new();
    bodies.insert("frame".to_owned(), one);
    bodies.insert("lid".to_owned(), other);

    let report = check(&parts, &bodies, &[], &context());
    let hit = report
        .findings
        .iter()
        .find(|finding| finding.kind == "hit")
        .expect("a hit");
    assert_eq!(hit.outcome.words(), "FAIL");
    assert!(hit.entity.contains("frame") && hit.entity.contains("lid"));
    assert!(hit.value.contains("mm³"), "{}", hit.value);

    assert_eq!(report.status_with(&[FailOn::Interference]), Status::Failed);
    assert_eq!(report.status_with(&[FailOn::RuleFail]), Status::Passed);
}

#[test]
fn two_parts_that_keep_their_space_are_clear() {
    let (first, one) = box_at("frame", 0.0);
    let (second, other) = box_at("lid", 20.0);
    let parts = vec![first, second];
    let mut bodies = BTreeMap::new();
    bodies.insert("frame".to_owned(), one);
    bodies.insert("lid".to_owned(), other);

    let report = check(&parts, &bodies, &[], &context());
    let clear = report
        .findings
        .iter()
        .find(|finding| finding.kind == "clear")
        .expect("a clear line");
    assert_eq!(clear.value, "1 pairs");
    assert_eq!(report.status(), Status::Passed);
}

/// Forty parts are 780 pairs: the check answers inside a second, which is what the roadmap's
/// gate asks for.
#[test]
fn forty_parts_are_checked_pairwise_inside_a_second() {
    let mut parts = Vec::new();
    let mut bodies = BTreeMap::new();
    for i in 0..40 {
        let (part, body) = box_at(&format!("part{i}"), (i as f64) * 20.0);
        bodies.insert(part.name().to_owned(), body);
        parts.push(part);
    }

    let started = std::time::Instant::now();
    let report = check(&parts, &bodies, &[], &context());
    let elapsed = started.elapsed();

    let clear = report
        .findings
        .iter()
        .find(|finding| finding.kind == "clear")
        .expect("a clear line");
    assert_eq!(clear.value, "780 pairs");
    assert!(
        elapsed.as_secs_f64() < 1.0,
        "780 pairs took {:.3}s",
        elapsed.as_secs_f64()
    );
}

/// A pair that could not be measured is refused by name, not reported as clear.
#[test]
fn a_part_without_a_body_makes_the_pair_refused_rather_than_clear() {
    let (first, one) = box_at("frame", 0.0);
    let (second, _) = box_at("lid", 20.0);
    let parts = vec![first, second];
    let mut bodies = BTreeMap::new();
    bodies.insert("frame".to_owned(), one);

    let report = check(&parts, &bodies, &[], &context());
    let finding = report
        .findings
        .iter()
        .find(|finding| finding.kind == "hit")
        .expect("a refused pair");
    assert_eq!(finding.outcome.words(), "refused");
    assert!(finding.value.contains("`lid`"), "{}", finding.value);
    assert!(
        !report.findings.iter().any(|f| f.kind == "clear"),
        "an unmeasured pair is not clear"
    );
    assert_eq!(report.status_with(&[FailOn::Interference]), Status::Failed);
}

/// A part entirely inside another is a hit, not a clear pair.
#[test]
fn a_nested_part_is_a_hit_rather_than_clear() {
    let outer = Part::new("frame")
        .feature("wall", cadio_design::body_command(20.0, 20.0, 1.0, 1.0))
        .expect("the outer");
    let inner = Part::new("battery")
        .feature("cell", cadio_design::body_command(4.0, 4.0, 0.25, 0.25))
        .expect("the inner");
    let parts = vec![outer, inner];
    let bodies = BTreeMap::from([
        ("frame".to_owned(), body(20.0, 20.0, 2.0)),
        ("battery".to_owned(), body(4.0, 4.0, 0.5)),
    ]);

    let report = check(&parts, &bodies, &[], &context());
    let hit = report
        .findings
        .iter()
        .find(|finding| finding.kind == "hit")
        .expect("a nested part is interference");
    assert_eq!(hit.outcome.words(), "FAIL");
    assert!(hit.entity.contains("battery") && hit.entity.contains("frame"));
    assert!(
        !report
            .findings
            .iter()
            .any(|finding| finding.kind == "clear"),
        "a nested pair is not clear"
    );
    assert_eq!(report.status_with(&[FailOn::Interference]), Status::Failed);
}

/// A turned part is measured turned: a lid square on its frame leaves a gap, and the same lid
/// turned forty-five degrees reaches further, so the gap the rule measures shrinks.
#[test]
fn a_turn_changes_the_gap_a_fit_measures() {
    let frame = part("frame");
    // The lid is 20 wide and sits at 30, so its near face is 10 from the frame's far face at 10.
    let square = part("lid").placed(Placement::at(mm(30.0), mm(0.0), mm(0.0)));
    let turned = part("lid").placed(Placement::at(mm(30.0), mm(0.0), mm(0.0)).turned(45.0));
    let bodies_of = |lid: &Part| {
        let mut bodies = BTreeMap::new();
        bodies.insert("frame".to_owned(), frame.body().expect("the frame"));
        bodies.insert("lid".to_owned(), lid.body().expect("the lid"));
        bodies
    };
    let measure = |lid: &Part| {
        let parts = vec![frame.clone().rule(Rule::Fit {
            with: "lid",
            declared: mm(10.0),
            tolerance: mm(0.10),
        })];
        let report = check(&parts, &bodies_of(lid), &[], &context());
        report
            .findings
            .iter()
            .find(|finding| finding.kind == "fit")
            .cloned()
            .expect("a fit")
    };
    let square = measure(&square);
    assert!(square.value.starts_with("10.00 at "), "{}", square.value);
    assert_eq!(square.outcome.words(), "ok");
    let turned = measure(&turned);
    // Turned forty-five degrees, a 20 by 30 lid reaches (20 + 30) / 2√2 = 17.68 from its centre,
    // so its near side lands at 12.32 and the gap is 2.32.
    assert!(turned.value.starts_with("2.32 at "), "{}", turned.value);
    assert_eq!(turned.outcome.words(), "FAIL");
}

/// A clearance and an interference measurement are taken on the turned body as well: the same
/// lid clears its frame while it is square and does not once it is turned.
#[test]
fn a_turn_changes_what_clearance_and_interference_measure() {
    let frame = part("frame");
    let bodies_of = |lid: &Part| {
        let mut bodies = BTreeMap::new();
        bodies.insert("frame".to_owned(), frame.body().expect("the frame"));
        bodies.insert("lid".to_owned(), lid.body().expect("the lid"));
        bodies
    };
    // A lid ten millimetres away clears a five-millimetre requirement; turned forty-five
    // degrees its corner reaches to 2.32 and the same requirement fails.
    let clearance = |lid: &Part| {
        let parts = vec![frame.clone().rule(Rule::Clearance {
            with: "lid",
            least: mm(5.0),
        })];
        let report = check(&parts, &bodies_of(lid), &[], &context());
        report
            .findings
            .iter()
            .find(|finding| finding.subject.starts_with("clearance"))
            .cloned()
            .expect("a clearance")
    };
    let square = part("lid").placed(Placement::at(mm(30.0), mm(0.0), mm(0.0)));
    assert_eq!(clearance(&square).outcome.words(), "ok");
    let turned = part("lid").placed(Placement::at(mm(30.0), mm(0.0), mm(0.0)).turned(45.0));
    let measured = clearance(&turned);
    assert!(
        measured.subject.starts_with("clearance("),
        "{}",
        measured.subject
    );
    assert!(measured.value.starts_with("2.32 at "), "{}", measured.value);
    assert_eq!(measured.outcome.words(), "FAIL");

    // A lid touching its frame is not interference — touching is assembly. Turned, its corner
    // reaches into the frame and the pair is a hit.
    let touching = part("lid").placed(Placement::at(mm(20.0), mm(0.0), mm(0.0)));
    let report = check(
        &[frame.clone(), touching.clone()],
        &bodies_of(&touching),
        &[],
        &context(),
    );
    assert!(
        report.findings.iter().all(|finding| finding.kind != "hit"),
        "{:?}",
        report.findings
    );
    let into = part("lid").placed(Placement::at(mm(20.0), mm(0.0), mm(0.0)).turned(45.0));
    let report = check(
        &[frame.clone(), into.clone()],
        &bodies_of(&into),
        &[],
        &context(),
    );
    let hit = report
        .findings
        .iter()
        .find(|finding| finding.kind == "hit")
        .expect("a turned corner that reaches in is a hit");
    assert_eq!(hit.outcome.words(), "FAIL");
}

/// A part stacked above another is measured where it stands: a lid lying flat leaves its gap, and
/// the same lid tilted onto its edge reaches down into it.
#[test]
fn a_tilt_changes_the_gap_a_fit_measures() {
    let frame = part("frame");
    let bodies_of = |lid: &Part| {
        let mut bodies = BTreeMap::new();
        bodies.insert("frame".to_owned(), frame.body().expect("the frame"));
        bodies.insert("lid".to_owned(), lid.body().expect("the lid"));
        bodies
    };
    let measure = |lid: &Part| {
        let parts = vec![frame.clone().rule(Rule::Fit {
            with: "lid",
            declared: mm(20.0),
            tolerance: mm(0.10),
        })];
        let report = check(&parts, &bodies_of(lid), &[], &context());
        report
            .findings
            .iter()
            .find(|finding| finding.kind == "fit")
            .cloned()
            .expect("a fit")
    };
    // The frame is 20 x 30 x 10 (z from -5 to 5); the lid lies at 30, so its own underside is ten
    // millimetres above the frame's top face.
    let flat = part("lid").placed(Placement::at(mm(0.0), mm(0.0), mm(30.0)));
    let square = measure(&flat);
    assert_eq!(square.outcome.words(), "ok", "{}", square.value);
    // Tilted onto its edge, the lid's half-height is 15 rather than 5: its underside drops ten,
    // and the gap is ten instead of twenty.
    let tilted = part("lid").placed(Placement::at(mm(0.0), mm(0.0), mm(30.0)).tilted(90.0));
    let measured = measure(&tilted);
    assert!(
        measured.value.starts_with("10.00 at "),
        "{}",
        measured.value
    );
    assert_eq!(measured.outcome.words(), "FAIL");
}

/// A placement applies the spin, then the tilt, then the roll, then the translation — the order an
/// occurrence states. The order is a claim, so a different order has to give a different body.
#[test]
fn a_placement_applies_spin_then_tilt_then_roll_then_the_translation() {
    use cadio_model::Axis;

    let placed = |placement: Placement| {
        Part::new("p")
            .feature("wall", cadio_design::body_command(20.0, 10.0, 1.0, 1.0))
            .expect("one distinct id")
            .placed(placement)
            .body()
            .expect("a body")
    };
    let unplaced = placed(Placement::origin());
    let turned = placed(
        Placement::at(mm(5.0), mm(6.0), mm(7.0))
            .turned(30.0)
            .tilted(40.0)
            .rolled(50.0),
    );
    let manual = unplaced
        .rotated_about(Axis::Z, 30.0)
        .rotated_about(Axis::X, 40.0)
        .rotated_about(Axis::Y, 50.0)
        .translated([5.0, 6.0, 7.0]);
    assert_eq!(turned, manual, "spin, tilt, roll, then the translation");

    // The same three angles in another order are another body: the order is not a detail.
    let other = unplaced
        .rotated_about(Axis::X, 40.0)
        .rotated_about(Axis::Z, 30.0)
        .rotated_about(Axis::Y, 50.0)
        .translated([5.0, 6.0, 7.0]);
    assert_ne!(turned, other);
}

/// A bound can carry the allowance the design accepts, declared where the bound is: a wall just
/// outside it fails and says how short it is and what was allowed, and a wall inside it passes.
#[test]
fn a_banded_min_wall_fails_just_outside_the_band_and_passes_inside_it() {
    let banded = || part("frame").rule(Rule::min_wall(mm(1.05), mm(0.005)));

    // 1.04 is one hundredth short of 1.05, which is twice the allowance: a failure that names both.
    let failed = check(&[banded()], &wall_of(1.04), &[], &context());
    assert_eq!(failed.status(), Status::Failed);
    let finding = &failed.findings[0];
    assert_eq!(finding.subject, "min_wall(1.05±0.005)");
    assert_eq!(finding.entity, "frame");
    assert_eq!(finding.outcome.words(), "FAIL");
    assert!(
        finding.value.contains("0.01 short of 1.05"),
        "the finding says how short it is: {}",
        finding.value
    );
    assert!(
        finding.value.contains("0.005 allowance"),
        "and what the design allowed: {}",
        finding.value
    );

    // 1.047 is below the bound and inside the allowance: the design accepts it.
    let inside = check(&[banded()], &wall_of(1.047), &[], &context());
    assert_eq!(
        inside.status(),
        Status::Passed,
        "{}",
        inside.findings[0].value
    );

    // And 1.06 is above the bound outright.
    let thick = check(&[banded()], &wall_of(1.06), &[], &context());
    assert_eq!(thick.status(), Status::Passed);
}

/// A body that must fit a box: the rule measures the mesh's extent, passes inside the box, and a
/// part that is too big fails naming the axis and by how much — which is the question a person
/// asks about a printer bed or a stock size.
#[test]
fn an_envelope_passes_inside_the_box_and_fails_naming_the_axis_that_is_over() {
    let fits = || part("frame").rule(Rule::envelope(mm(200.0), mm(200.0), mm(50.0)));
    let report = check(&[fits()], &wall_of(20.0), &[], &context());
    assert_eq!(
        report.status(),
        Status::Passed,
        "{}",
        report.findings[0].value
    );
    assert_eq!(report.findings[0].subject, "envelope");
    assert!(
        report.findings[0]
            .value
            .starts_with("20.00 × 20.00 × 20.00, inside 200.00 × 200.00 × 50.00"),
        "the finding states the measured extent and the box: {}",
        report.findings[0].value
    );

    // The same part against a box it does not fit: the x extent is over by the difference.
    let too_big = part("frame").rule(Rule::envelope(mm(10.0), mm(200.0), mm(50.0)));
    let report = check(&[too_big], &wall_of(20.0), &[], &context());
    assert_eq!(report.status(), Status::Failed);
    let finding = &report.findings[0];
    assert_eq!(finding.entity, "frame");
    assert_eq!(finding.outcome.words(), "FAIL");
    assert!(
        finding.value.contains("10.00 beyond 10.00 on x"),
        "the failure names the axis and the overage: {}",
        finding.value
    );
    assert!(
        !finding.value.contains("on y") && !finding.value.contains("on z"),
        "and only the axis that is over: {}",
        finding.value
    );
}

/// The report is a fixed-column text format, so a subject longer than its 22-character column
/// pushes the entity and the value out of place and the reader sees a mangled row. Every subject a
/// rule produces fits, and this is the check that keeps it that way.
#[test]
fn every_rule_subject_fits_the_report_column() {
    let subjects = [
        Rule::MinWall(mm(1.2)),
        Rule::min_wall(mm(1.05), mm(0.005)),
        Rule::min_wall(mm(999.99), mm(0.005)),
        Rule::envelope(mm(200.0), mm(200.0), mm(50.0)),
        Rule::envelope(mm(9999.0), mm(9999.0), mm(9999.0)),
        Rule::Mass {
            max_grams: 60.0,
            density: None,
        },
        Rule::Fit {
            with: "base",
            declared: mm(22.0),
            tolerance: mm(0.1),
        },
        Rule::Clearance {
            with: "base",
            least: mm(1.0),
        },
    ];
    let parts = vec![part("frame").rule(Rule::MinWall(mm(1.0)))];
    let report = check(&parts, &wall_of(20.0), &[], &context());
    let width = report.findings[0].subject.len();
    for rule in subjects {
        let report = check(&[part("frame").rule(rule)], &wall_of(20.0), &[], &context());
        let subject = &report.findings[0].subject;
        assert!(
            subject.chars().count() <= 22,
            "`{subject}` is {} characters, and the report's subject column is {width}: a longer one \
             shifts the entity and the value",
            subject.chars().count()
        );
    }
}

#[test]
fn an_unmeasured_intersection_or_a_missing_occurrence_cannot_clear_an_assembly() {
    let parts = [Part::new("inner"), Part::new("outer"), Part::new("spare")];
    let assembly = cadio_design::Assembly::new("rings")
        .place("inner", Placement::origin(), 1)
        .expect("inner")
        .place("outer", Placement::origin(), 1)
        .expect("outer")
        .place("spare", Placement::origin(), 1)
        .expect("spare");
    let mut bodies = BTreeMap::from([
        (
            "inner".to_owned(),
            cadio_kernel::torus(20., 2., Tolerance::default()).expect("ring"),
        ),
        (
            "outer".to_owned(),
            cadio_kernel::torus(23.99999, 2., Tolerance::default()).expect("ring"),
        ),
        ("spare".to_owned(), body(1., 1., 1.)),
    ]);
    for missing in [false, true] {
        if missing {
            bodies.remove("outer");
        }
        let report = cadio_design::rules::check_with_assembly(
            &parts,
            &bodies,
            &[],
            &context(),
            std::slice::from_ref(&assembly),
        );
        assert_eq!(report.status_with(&[FailOn::Interference]), Status::Failed);
        assert!(!report.findings.iter().any(|f| f.kind == "clear"));
        let issue = report
            .findings
            .iter()
            .find(|f| f.kind == "hit")
            .expect("named refusal");
        assert!(issue.entity.contains("outer"));
        assert_eq!(issue.outcome.words(), "refused");
        assert!(issue.value.contains(if missing {
            "built no body"
        } else {
            "interior overlap"
        }));
    }
}
