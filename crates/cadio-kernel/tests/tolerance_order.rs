//! A corner is pinned more tightly than the curve that meets it, and the curve more tightly than the patch.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_kernel::Limit;
use cadio_kernel::extrude::extrude_on;
use cadio_kernel::validate::{ValidationError, validate};
use cadio_model::{Plane, Point3, Profile, Tolerance, Vector3};

fn box_body() -> cadio_model::Body {
    extrude_on(
        &Profile::rectangle(10.0, 10.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a box")
}

#[test]
fn a_body_whose_parts_are_pinned_in_the_wrong_order_is_refused() {
    // The body a construction builds states one tolerance for all three kinds, which is in order.
    let body = box_body();
    validate(&body).expect("a box the kernel built states tolerances in order");

    // A **vertex** pinned more tightly than the edge that ends at it: the corner could not hold the end of the curve
    // it sits on, which is the wrong way round.
    let mut loose_vertex = body.clone();
    let edge = loose_vertex.edges[0].clone();
    let vertex = edge.vertices[0];
    let at = loose_vertex
        .vertices
        .iter()
        .position(|candidate| candidate.id == vertex)
        .expect("a vertex");
    loose_vertex.vertices[at].tolerance = Tolerance::for_scale(0.0001);
    assert_eq!(
        validate(&loose_vertex),
        Err(ValidationError::ToleranceOrder),
        "a vertex looser than its own edge"
    );

    // A **face** pinned less tightly than one of its edges: the patch could stand further off its own boundary.
    let mut loose_face = body.clone();
    loose_face.shells[0].faces[0].tolerance = Tolerance::for_scale(1000.0);
    assert_eq!(
        validate(&loose_face),
        Err(ValidationError::ToleranceOrder),
        "a face looser than one of its edges"
    );

    // And the other direction is legal: a vertex looser than its edges, and a face tighter than them.
    let mut fine = body.clone();
    let edge = fine.edges[0].clone();
    let vertex = edge.vertices[0];
    let at = fine
        .vertices
        .iter()
        .position(|candidate| candidate.id == vertex)
        .expect("a vertex");
    fine.vertices[at].tolerance = Tolerance::for_scale(1000.0);
    fine.shells[0].faces[0].tolerance = Tolerance::for_scale(0.0001);
    validate(&fine).expect("a vertex may be looser than its edge, and a face tighter");
}

#[test]
fn a_body_hands_its_own_tolerance_to_its_parts_and_judges_them_by_it() {
    // A body built at a coarser scale states that tolerance on every entity it makes.
    let coarse = extrude_on(
        &Profile::rectangle(10.0, 10.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::for_scale(1000.0),
    )
    .expect("a coarse box");
    assert!(
        coarse.tolerance.linear() > Tolerance::default().linear(),
        "the coarse body states a coarser tolerance: {} against {}",
        coarse.tolerance.linear(),
        Tolerance::default().linear()
    );
    for vertex in &coarse.vertices {
        assert_eq!(
            coarse.tolerance_of(vertex.id).linear(),
            coarse.tolerance.linear(),
            "a vertex inherits the body's tolerance"
        );
    }
    for edge in &coarse.edges {
        assert_eq!(
            edge.tolerance.linear(),
            coarse.tolerance.linear(),
            "and so does an edge"
        );
    }
    for face in coarse.shells.iter().flat_map(|shell| &shell.faces) {
        assert_eq!(
            face.tolerance.linear(),
            coarse.tolerance.linear(),
            "and a face"
        );
    }

    // A corner that drifted a thousandth is refused by a body at the default tolerance, and accepted when that
    // corner's **own** tolerance says it may stand there: the entity's number is the one the check reads.
    let drift = |body: &cadio_model::Body, by: f64| {
        let mut drifted = body.clone();
        drifted.vertices[0].point.x += by;
        validate(&drifted)
    };
    assert_eq!(
        drift(&box_body(), 1e-3),
        Err(ValidationError::VertexOffCurve),
        "a thousandth is outside the default 1e-7"
    );

    let mut forgiving = box_body();
    forgiving.vertices[0].tolerance = Tolerance::for_scale(1.0e5);
    assert!(
        forgiving.vertices[0].tolerance.linear() > 1e-3,
        "the corner states a tolerance wide enough to hold the drift: {}",
        forgiving.vertices[0].tolerance.linear()
    );
    assert_eq!(
        drift(&forgiving, 1e-3),
        Ok(()),
        "and the check reads that number, not the body's"
    );
}
