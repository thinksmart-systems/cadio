//! Construction, validation, mass properties and the capability matrix, through
//! the public surface.
#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::capability::{Capability, Evidence, Limit, LimitKind, Support, matrix};
use cadio_kernel::{KernelError, extrude, mass, validate};
use cadio_model::{Plane, Point2, Point3, Profile, Segment, Tolerance, Vector3};

fn box_body(width: f64, height: f64, depth: f64) -> cadio_model::Body {
    extrude(
        &Profile::rectangle(width, height),
        Limit::offset(depth),
        Limit::offset(depth),
        Tolerance::default(),
    )
    .expect("a rectangle extrudes")
}

#[test]
fn a_box_has_six_faces_twelve_edges_and_eight_vertices() {
    let body = box_body(2.0, 3.0, 4.0);
    assert_eq!(body.face_count(), 6);
    assert_eq!(body.edges.len(), 12);
    assert_eq!(body.vertices.len(), 8);
    validate::validate(&body).expect("the box is a valid body");
}

#[test]
fn a_box_measures_its_own_volume_and_area() {
    let body = box_body(2.0, 3.0, 4.0);
    // Depth is below + above, so the extruded length is 2 * 4 = 8.
    assert_eq!(mass::volume(&body), 2.0 * 3.0 * 8.0);
    assert_eq!(mass::area(&body), 2.0 * (2.0 * 3.0 + 2.0 * 8.0 + 3.0 * 8.0));
}

#[test]
fn every_edge_is_used_twice_in_opposite_senses() {
    let body = box_body(1.0, 1.0, 1.0);
    for edge in &body.edges {
        let mut forward = 0;
        let mut reversed = 0;
        for shell in &body.shells {
            for face in &shell.faces {
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        if coedge.edge == edge.id {
                            match coedge.sense {
                                cadio_model::Sense::Forward => forward += 1,
                                cadio_model::Sense::Reversed => reversed += 1,
                            }
                        }
                    }
                }
            }
        }
        assert_eq!((forward, reversed), (1, 1), "edge {edge:?}");
    }
}

#[test]
fn volumes_scale_with_their_parameters() {
    let small = box_body(1.0, 1.0, 0.5);
    let large = box_body(2.0, 2.0, 1.0);
    assert_eq!(mass::volume(&large), 8.0 * mass::volume(&small));
    assert_eq!(mass::area(&large), 4.0 * mass::area(&small));
}

#[test]
fn a_profile_that_bounds_nothing_is_refused() {
    let error = extrude(
        &Profile::rectangle(0.0, 1.0),
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect_err("refused");
    assert_eq!(
        error,
        KernelError::Degenerate {
            what: "the profile has a segment of zero length"
        }
    );
}

#[test]
fn extrude_on_refuses_non_offset_limits_with_a_helpful_message() {
    let until = Limit {
        kind: LimitKind::UntilGeometry,
        offset: 1.0,
        reversed: false,
        thickness: 0.0,
    };
    let error = extrude(
        &Profile::rectangle(1.0, 1.0),
        Limit::offset(1.0),
        until,
        Tolerance::default(),
    )
    .expect_err("refused");
    match error {
        KernelError::Unsupported { capability, reason } => {
            assert_eq!(capability, Capability::ExtrudeUntilGeometry);
            assert!(!reason.is_empty(), "a refusal always says why");
        }
        other => panic!("expected an unsupported capability, got {other:?}"),
    }
}

#[test]
fn a_thin_wall_limit_extrudes_into_a_hollow_solid() {
    let thin = Limit {
        kind: LimitKind::OffsetFromProfile,
        offset: 1.0,
        reversed: false,
        thickness: 0.2,
    };
    let body = extrude(
        &Profile::rectangle(2.0, 2.0),
        Limit::offset(1.0),
        thin,
        Tolerance::default(),
    )
    .expect("thin-wall rectangle extrudes");
    validate::validate(&body).expect("thin-wall solid validates");
    // Outer 2x2 = 4, inner 1.6x1.6 = 2.56, height = 2.0 => volume = (4 - 2.56) * 2 = 2.88.
    let vol = mass::volume(&body);
    assert!((vol - 2.88).abs() < 1e-9, "expected 2.88, got {vol}");
}

#[test]
fn a_circular_profile_is_supported_and_says_by_how_much() {
    let support = Capability::ExtrudeCircle.support();
    assert_eq!(
        support,
        Support::Supported(Evidence::ComparedAndDiffers),
        "analytic wire-sheet observation vs closed solid representation; registered in capability.rs"
    );
}

#[test]
fn the_matrix_names_the_four_edge_fillet() {
    // The product's capability report is built from `matrix()`, which is built from `all()`: a
    // variant that exists but is not listed is a capability the window never mentions.
    let entry = matrix()
        .into_iter()
        .find(|(capability, _)| *capability == Capability::FilletFourEdges)
        .expect("the four-edge fillet is in the matrix");
    assert!(
        matches!(entry.1, Support::Supported(Evidence::InvariantOnly)),
        "and states its evidence: {:?}",
        entry.1
    );
    assert!(
        entry.0.closure().contains("four top edges"),
        "and what it covers: {}",
        entry.0.closure()
    );
}

#[test]
fn the_matrix_states_every_capability_and_why_not() {
    let matrix = matrix();
    assert_eq!(matrix.len(), Capability::all().len());
    for (capability, support) in matrix {
        match support {
            Support::Supported(evidence) => {
                // Only a capability with a recorded observation may claim more
                // than its own invariants; the gate for that is tests/observations.rs.
                let expected = match capability {
                    Capability::ExtrudeRectangle => Evidence::ReferenceMatched,
                    Capability::ExtrudeCircle
                    | Capability::ExtrudeProfile
                    | Capability::FilletVerticalEdges
                    | Capability::Revolve => Evidence::ComparedAndDiffers,
                    _ => Evidence::InvariantOnly,
                };
                assert_eq!(
                    evidence,
                    expected,
                    "{} has the wrong evidence level",
                    capability.label()
                );
            }
            Support::Unsupported(reason) => {
                assert!(!reason.is_empty(), "{} has no reason", capability.label());
            }
        }
    }
}

#[test]
fn a_cylinder_is_one_lateral_face_two_circles_and_a_seam() {
    let body = extrude(
        &Profile::circle(2.0),
        Limit::offset(2.5),
        Limit::offset(2.5),
        Tolerance::default(),
    )
    .expect("a circle extrudes");
    assert_eq!(body.face_count(), 3, "bottom, top, lateral");
    assert_eq!(body.edges.len(), 3, "two circles and one seam");
    assert_eq!(body.vertices.len(), 2, "one closure vertex per circle");
    validate::validate(&body).expect("the cylinder is a valid body");
}

#[test]
fn a_cylinder_measures_exactly_without_tessellating() {
    let radius = 2.0;
    let height = 5.0;
    let body = extrude(
        &Profile::circle(radius),
        Limit::offset(height * 0.5),
        Limit::offset(height * 0.5),
        Tolerance::default(),
    )
    .expect("a circle extrudes");
    let volume = mass::volume(&body);
    let area = mass::area(&body);
    let tau = std::f64::consts::TAU;
    assert!(
        (volume - std::f64::consts::PI * radius * radius * height).abs() < 1e-9,
        "volume {volume}"
    );
    assert!(
        (area - (tau * radius * height + 2.0 * std::f64::consts::PI * radius * radius)).abs()
            < 1e-9,
        "area {area}"
    );
}

#[test]
fn a_box_with_a_through_hole_is_one_shell_with_an_inner_loop() {
    use cadio_kernel::{Hole, cut_through_hole};

    let box_body = box_body(20.0, 30.0, 5.0);
    let holed = cut_through_hole(&box_body, Hole::at(0.0, 0.0, 4.0)).expect("the hole is cut");
    assert_eq!(holed.face_count(), 7, "four walls, two caps, one hole wall");
    assert_eq!(
        holed.edges.len(),
        14,
        "twelve box edges and two closed rims"
    );
    assert_eq!(
        holed.vertices.len(),
        10,
        "eight corners, two circle vertices"
    );
    validate::validate(&holed).expect("the holed box is a valid body");

    let caps = holed.shells[0]
        .faces
        .iter()
        .filter(|face| face.loops.len() == 2 && face.states_holes())
        .count();
    assert_eq!(caps, 2, "both caps carry the inner loop");
}

#[test]
fn a_hole_removes_exactly_its_own_volume_and_adds_its_own_wall() {
    use cadio_kernel::{Hole, cut_through_hole};

    let (width, height, depth, radius) = (20.0, 30.0, 10.0, 4.0);
    let box_body = box_body(width, height, depth * 0.5);
    let before_volume = mass::volume(&box_body);
    let before_area = mass::area(&box_body);
    let holed = cut_through_hole(&box_body, Hole::at(0.0, 0.0, radius)).expect("cut");

    let length = depth;
    let hole_volume = std::f64::consts::PI * radius * radius * length;
    let hole_wall = std::f64::consts::TAU * radius * length;
    let two_disks = 2.0 * std::f64::consts::PI * radius * radius;
    assert!(
        (mass::volume(&holed) - (before_volume - hole_volume)).abs() < 1e-9,
        "volume {}",
        mass::volume(&holed)
    );
    assert!(
        (mass::area(&holed) - (before_area - two_disks + hole_wall)).abs() < 1e-9,
        "area {}",
        mass::area(&holed)
    );
}

#[test]
fn a_rod_through_a_box_is_one_shell_with_the_two_ends_capped() {
    use cadio_kernel::{Hole, Rod, union_through_rod};

    let box_body = box_body(20.0, 30.0, 5.0);
    let merged = union_through_rod(&box_body, Rod::new(Hole::at(0.0, 0.0, 4.0), -12.0, 12.0))
        .expect("the rod is merged");
    assert_eq!(
        merged.face_count(),
        10,
        "four walls, two punctured caps, two bands, two rod caps"
    );
    assert_eq!(
        merged.edges.len(),
        16,
        "twelve box edges and four closed rims"
    );
    assert_eq!(merged.vertices.len(), 12, "four new circle vertices");
    validate::validate(&merged).expect("the merged body is valid");

    // The box's own caps still carry an inner loop, because the rod's material
    // continues through them.
    let punctured = merged.shells[0]
        .faces
        .iter()
        .filter(|face| face.loops.len() == 2 && face.states_holes())
        .count();
    assert_eq!(punctured, 2, "both caps carry the inner loop");
}

#[test]
fn a_union_adds_exactly_the_material_that_sits_outside_the_box() {
    use cadio_kernel::{Hole, Rod, union_through_rod};

    let (radius, below, above) = (4.0, 7.0, 7.0);
    let box_body = box_body(20.0, 30.0, 5.0);
    let before_volume = mass::volume(&box_body);
    let before_area = mass::area(&box_body);
    let merged = union_through_rod(
        &box_body,
        Rod::new(Hole::at(0.0, 0.0, radius), -5.0 - below, 5.0 + above),
    )
    .expect("merged");

    let added = std::f64::consts::PI * radius * radius * (below + above);
    assert!(
        (mass::volume(&merged) - (before_volume + added)).abs() < 1e-9,
        "volume {}",
        mass::volume(&merged)
    );
    // The two caps lose a disc each, the rod contributes two bands, and its two
    // ends are discs of the same size: the discs cancel.
    let bands = std::f64::consts::TAU * radius * (below + above);
    assert!(
        (mass::area(&merged) - (before_area + bands)).abs() < 1e-9,
        "area {}",
        mass::area(&merged)
    );
}

#[test]
fn a_rod_that_does_not_reach_past_the_box_is_refused_by_name() {
    use cadio_kernel::{Hole, Rod, union_through_rod};

    let box_body = box_body(20.0, 30.0, 5.0);
    let error = union_through_rod(&box_body, Rod::new(Hole::at(0.0, 0.0, 4.0), -5.0, 5.0))
        .expect_err("a rod that ends at the caps adds nothing outside them");
    match error {
        KernelError::Unsupported { capability, reason } => {
            assert_eq!(
                capability,
                cadio_kernel::Capability::Boolean(cadio_kernel::BooleanOperation::Union)
            );
            assert!(reason.contains("outside"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_hole_that_breaks_the_wall_is_refused_by_name() {
    use cadio_kernel::{Hole, cut_through_hole};

    let box_body = box_body(20.0, 30.0, 5.0);
    let error = cut_through_hole(&box_body, Hole::at(9.0, 0.0, 4.0)).expect_err("a notch");
    match error {
        KernelError::Unsupported { capability, reason } => {
            assert_eq!(
                capability,
                Capability::Boolean(cadio_kernel::BooleanOperation::Removal)
            );
            assert!(reason.contains("notch"), "{reason}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_non_box_cylinder_solid_supports_a_through_hole_and_refuses_misses() {
    use cadio_kernel::tessellate::{is_closed, tessellate};
    use cadio_kernel::{Hole, cut_through_hole};

    let cylinder = extrude(
        &Profile::circle(5.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("extrudes");
    let bored = cut_through_hole(&cylinder, Hole::at(0.0, 0.0, 1.0))
        .expect("a coaxial through-hole in a cylinder succeeds");
    validate::validate(&bored).expect("the bored cylinder is a valid solid");
    let mesh = tessellate(&bored, bored.tolerance).expect("tessellates");
    assert!(is_closed(&mesh), "the bored cylinder mesh closes");
    let expected = std::f64::consts::PI * (25.0 - 1.0) * 10.0;
    assert!(
        (mass::volume(&bored) - expected).abs() < 1e-6,
        "volume {} vs {expected}",
        mass::volume(&bored)
    );

    let miss = cut_through_hole(&cylinder, Hole::at(20.0, 0.0, 1.0))
        .expect_err("a disjoint hole outside the cylinder is refused");
    assert!(matches!(
        miss,
        KernelError::Unsupported {
            capability: Capability::Boolean(cadio_kernel::BooleanOperation::Removal),
            ..
        }
    ));
}

mod fillet_revolve_outline;
mod frustum;
mod profiles_and_holes;
