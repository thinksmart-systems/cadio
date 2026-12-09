//! The four-edge fillet as a command: what it builds, and what it refuses.

use cadio_app::session::Session;

fn session() -> Session {
    Session::new()
}

#[test]
fn the_command_builds_a_body_that_weighs_the_closed_form() {
    let mut session = session();
    session
        .create_body(20.0, 10.0, 5.0, 5.0, None, None)
        .expect("a box");
    let feature = session.fillet_four("f1", 2.0).expect("a four-edge fillet");
    let body = feature.body.as_ref().expect("a body");
    let volume = cadio_kernel::mass::volume(body);
    let closed = cadio_kernel::fillet_four::four_top_edges_volume(20.0, 10.0, 10.0, 2.0);
    println!("COMMAND volume {volume:.6}, closed form {closed:.6}");
    assert!(
        (volume - closed).abs() < 0.1,
        "the command builds the body the closed form describes: {volume} against {closed}"
    );
    assert!(
        cadio_kernel::validate::validate(body).is_ok(),
        "and it validates"
    );
    assert_eq!(
        session.features()[0].four_edge,
        Some(2.0),
        "the feature remembers the radius, so a rebuild keeps it"
    );
}

#[test]
fn a_radius_that_does_not_fit_is_refused_in_words() {
    let mut session = session();
    session
        .create_body(20.0, 10.0, 5.0, 5.0, None, None)
        .expect("a box");
    let refused = session.fillet_four("f1", 6.0).expect_err("too big");
    println!("REFUSED {refused}");
    assert!(refused.contains("does not fit"), "{refused}");
    assert!(
        refused.contains("the box is 10 deep") && refused.contains("half of it"),
        "the refusal names the edge it constrains: {refused}"
    );
    // And the body is untouched.
    let body = session.features()[0].body.as_ref().expect("a body");
    assert!(
        (cadio_kernel::mass::volume(body) - 2000.0).abs() < 1e-9,
        "a refused radius leaves the box as it was"
    );
}

#[test]
fn a_box_too_shallow_for_the_blend_is_refused_by_the_depth_it_lacks() {
    // The same limit seen from the box's own depth: the four top edges are long enough, and the
    // box is not deep enough for the blend to fit between its faces. This is the "edge shorter
    // than the blend needs" case, exercised on its own rather than folded into the width.
    let mut session = session();
    session
        .create_body(20.0, 10.0, 0.5, 0.5, None, None)
        .expect("a shallow box");
    let refused = session
        .fillet_four("f1", 2.0)
        .expect_err("too deep a blend");
    println!("REFUSED {refused}");
    assert!(refused.contains("does not fit"), "{refused}");
    assert!(
        refused.contains("the box is 1 tall"),
        "the refusal names the depth: {refused}"
    );
    assert!(
        refused.contains("edge shorter than the blend needs"),
        "and the case in words: {refused}"
    );
}

#[test]
fn another_fillet_on_the_same_body_is_refused() {
    let mut session = session();
    session
        .create_body(20.0, 10.0, 5.0, 5.0, None, None)
        .expect("a box");
    session.fillet_top("f1", 0, 1.0).expect("one top edge");
    let refused = session.fillet_four("f1", 1.0).expect_err("two blends");
    println!("REFUSED {refused}");
    assert!(refused.contains("already carries a fillet"), "{refused}");
    assert!(
        refused.contains("meeting an unfilleted one at a vertex"),
        "the refusal names the case it cannot build: {refused}"
    );
}

#[test]
fn a_body_that_is_not_a_box_is_refused() {
    let mut session = session();
    session
        .create_cylinder(6.0, 10.0, None)
        .expect("a cylinder");
    let refused = session
        .fillet_four("f1", 1.0)
        .expect_err("a cylinder is not a box");
    println!("REFUSED {refused}");
    assert!(refused.contains("not drawn as a box"), "{refused}");
}

#[test]
fn a_box_offers_the_row_that_rounds_it() {
    // Reachable means visible: the panel draws one row for the four edges, and its command is the
    // one the test above runs.
    let registry = cadio_app::session::Registry::new(cadio_app::session::builtin());
    let mut first = Session::new();
    first
        .create_body(20.0, 10.0, 5.0, 5.0, None, None)
        .expect("a box");
    let rows = cadio_app::session::params::feature_rows(&registry, &first.features()[0]);
    let row = rows
        .iter()
        .find(|row| row.key == "four_radius")
        .expect("a row for the four edges");
    assert_eq!(row.command, "doc.fillet_four");
    assert_eq!(row.value_key, "radius");
    // A cylinder gets no such row: a control that always refuses is not a control.
    let mut second = Session::new();
    second.create_cylinder(6.0, 10.0, None).expect("a cylinder");
    let rows = cadio_app::session::params::feature_rows(&registry, &second.features()[0]);
    assert!(!rows.iter().any(|row| row.key == "four_radius"));
}
