//! Construction, validation, mass properties and the capability matrix, through
//! the public surface.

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
        15,
        "twelve box edges, two circles, one seam"
    );
    assert_eq!(holed.vertices.len(), 10, "eight corners, two seam ends");
    validate::validate(&holed).expect("the holed box is a valid body");

    let caps = holed.shells[0]
        .faces
        .iter()
        .filter(|face| face.loops.len() == 2)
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
        18,
        "twelve box edges, four circles, two seams"
    );
    assert_eq!(
        merged.vertices.len(),
        12,
        "eight corners, four circle seams"
    );
    validate::validate(&merged).expect("the merged body is valid");

    // The box's own caps still carry an inner loop, because the rod's material
    // continues through them.
    let punctured = merged.shells[0]
        .faces
        .iter()
        .filter(|face| face.loops.len() == 2)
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
fn a_target_that_is_not_a_box_is_refused_rather_than_guessed_at() {
    use cadio_kernel::{Hole, cut_through_hole};

    let cylinder = extrude(
        &Profile::circle(5.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("extrudes");
    let error = cut_through_hole(&cylinder, Hole::at(0.0, 0.0, 1.0)).expect_err("not a box");
    assert!(matches!(
        error,
        KernelError::Unsupported {
            capability: Capability::Boolean(cadio_kernel::BooleanOperation::Removal),
            ..
        }
    ));
}

mod a_cylinder_through_a_plate {
    use super::*;
    use cadio_kernel::{BooleanOperation, cut};
    use cadio_model::{
        Body, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Sense, Shell, SurfaceDef,
        SurfaceRef, Turn, Vertex,
    };

    /// 20 by 10 on the xy plane, 10 thick: plan area 200, perimeter 60, caps at z = -5 and 5.
    fn plate() -> Body {
        box_body(20.0, 10.0, 5.0)
    }

    /// The tool as a body: a circle swept between two offsets, so its lateral surface is
    /// the cylinder the boolean has to intersect with the plate's caps.
    fn tool_at(x: f64, y: f64, radius: f64, below: f64, above: f64) -> Body {
        let start = Point2::new(x + radius, y);
        let profile = Profile::from_segments(vec![Segment::Arc {
            centre: Point2::new(x, y),
            radius,
            from: start,
            to: start,
            turn: Turn::Ccw,
        }]);
        extrude(
            &profile,
            Limit::offset(below),
            Limit::offset(above),
            Tolerance::default(),
        )
        .expect("a cylindrical tool")
    }

    /// A frustum: two planar ends and one conical wall, which is what a countersink tool
    /// would present to the plate. The kernel has no constructor for one, so the test
    /// states the three faces itself.
    fn frustum(bottom_radius: f64, top_radius: f64, bottom_z: f64, top_z: f64) -> Body {
        let axis = Vector3::new(0.0, 0.0, 1.0);
        let mut builder = Builder::new();
        let mut body = Body {
            kind: cadio_model::BodyKind::Solid,
            id: builder.id(),
            sweep: None,
            shells: Vec::new(),
            edges: Vec::new(),
            vertices: Vec::new(),
            surfaces: Vec::new(),
            curves: Vec::new(),
            tolerance: Tolerance::for_scale(20.0),
        };
        let bottom_point = Point3::new(bottom_radius, 0.0, bottom_z);
        let top_point = Point3::new(top_radius, 0.0, top_z);
        let v_bottom = builder.id();
        body.vertices.push(Vertex {
            id: v_bottom,
            point: bottom_point,
            tolerance: cadio_model::Tolerance::default(),
        });
        let v_top = builder.id();
        body.vertices.push(Vertex {
            id: v_top,
            point: top_point,
            tolerance: cadio_model::Tolerance::default(),
        });

        let bottom_circle = CurveRef(body.curves.len());
        body.curves.push(CurveDef::circle(
            Point3::new(0.0, 0.0, bottom_z),
            axis,
            bottom_radius,
        ));
        let top_circle = CurveRef(body.curves.len());
        body.curves.push(CurveDef::circle(
            Point3::new(0.0, 0.0, top_z),
            axis,
            top_radius,
        ));
        let seam_curve = CurveRef(body.curves.len());
        body.curves.push(CurveDef::line(bottom_point, top_point));

        let bottom_edge = builder.id();
        body.edges.push(Edge {
            id: bottom_edge,
            curve: bottom_circle,
            vertices: [v_bottom, v_bottom],
            tolerance: cadio_model::Tolerance::default(),
        });
        let top_edge = builder.id();
        body.edges.push(Edge {
            id: top_edge,
            curve: top_circle,
            vertices: [v_top, v_top],
            tolerance: cadio_model::Tolerance::default(),
        });
        let seam_edge = builder.id();
        body.edges.push(Edge {
            id: seam_edge,
            curve: seam_curve,
            vertices: [v_bottom, v_top],
            tolerance: cadio_model::Tolerance::default(),
        });

        let surface = |body: &mut Body, surface: SurfaceDef| {
            let reference = SurfaceRef(body.surfaces.len());
            body.surfaces.push(surface);
            reference
        };
        let bottom_surface = surface(
            &mut body,
            SurfaceDef::plane(
                Point3::new(0.0, 0.0, bottom_z),
                Vector3::new(0.0, 0.0, -1.0),
            ),
        );
        let bottom_face = builder.id();
        let top_surface = surface(
            &mut body,
            SurfaceDef::plane(Point3::new(0.0, 0.0, top_z), Vector3::new(0.0, 0.0, 1.0)),
        );
        let top_face = builder.id();
        let slope = (top_radius - bottom_radius) / (top_z - bottom_z);
        let apex = Point3::new(0.0, 0.0, bottom_z - bottom_radius / slope);
        let wall_surface = surface(&mut body, SurfaceDef::cone(apex, axis, slope));
        let wall_face = builder.id();

        let coedge = |edge| Coedge {
            pcurve: None,
            edge,
            sense: Sense::Forward,
        };
        body.shells.push(Shell {
            faces: vec![
                Face {
                    domain: None,
                    id: bottom_face,
                    surface: bottom_surface,
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![coedge(bottom_edge)],
                    }],
                    tolerance: cadio_model::Tolerance::default(),
                },
                Face {
                    domain: None,
                    id: top_face,
                    surface: top_surface,
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![coedge(top_edge)],
                    }],
                    tolerance: cadio_model::Tolerance::default(),
                },
                Face {
                    domain: None,
                    id: wall_face,
                    surface: wall_surface,
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![
                            coedge(seam_edge),
                            coedge(top_edge),
                            Coedge {
                                pcurve: None,
                                edge: seam_edge,
                                sense: Sense::Reversed,
                            },
                            Coedge {
                                pcurve: None,
                                edge: bottom_edge,
                                sense: Sense::Reversed,
                            },
                        ],
                    }],
                    tolerance: cadio_model::Tolerance::default(),
                },
            ],
        });
        body
    }

    fn assert_refused(plate: &Body, tool: &Body, expected: &str) {
        match cut(plate, tool) {
            Err(KernelError::Unsupported { capability, reason }) => {
                assert_eq!(capability, Capability::Boolean(BooleanOperation::Removal));
                assert_eq!(reason, expected, "the refusal must name the case");
            }
            other => panic!("expected the refusal `{expected}`, got {other:?}"),
        }
    }

    #[test]
    fn the_hole_punctures_both_caps_and_leaves_the_four_walls() {
        let holed = cut(&plate(), &tool_at(0.0, 0.0, 2.0, 7.0, 7.0)).expect("a through hole");
        assert_eq!(
            holed.face_count(),
            7,
            "four walls, two punctured caps and the tool's wall"
        );
        assert_eq!(
            holed.edges.len(),
            15,
            "twelve plate edges, the two rims and the seam"
        );
        assert_eq!(
            holed.vertices.len(),
            10,
            "eight corners and the seam's two ends"
        );
        validate::validate(&holed).expect("the cut body is valid");
        let punctured = holed.shells[0]
            .faces
            .iter()
            .filter(|face| face.loops.len() == 2)
            .count();
        assert_eq!(punctured, 2, "both caps carry the hole's rim");
        let circles = holed
            .curves
            .iter()
            .filter(|curve| matches!(curve, cadio_model::CurveDef::Circle { .. }))
            .count();
        assert_eq!(circles, 2, "the two rims are the cap-plane sections");
    }

    #[test]
    fn the_hole_removes_exactly_its_closed_form() {
        let (width, height, thickness, radius) = (20.0, 10.0, 10.0, 2.0);
        let holed = cut(&plate(), &tool_at(0.0, 0.0, radius, 7.0, 7.0)).expect("a through hole");

        // A * h - pi * r^2 * h, with A = width * height.
        let area = width * height;
        let volume = area * thickness - std::f64::consts::PI * radius * radius * thickness;
        assert!(
            (mass::volume(&holed) - volume).abs() < 1e-9,
            "volume {} against {volume}",
            mass::volume(&holed)
        );

        // 2A - 2 pi r^2 + 2 pi r h + perimeter * h, with perimeter = 2 (width + height).
        let perimeter = 2.0 * (width + height);
        let surface = 2.0 * area - 2.0 * std::f64::consts::PI * radius * radius
            + std::f64::consts::TAU * radius * thickness
            + perimeter * thickness;
        assert!(
            (mass::area(&holed) - surface).abs() < 1e-9,
            "area {} against {surface}",
            mass::area(&holed)
        );
    }

    #[test]
    fn a_target_that_is_not_a_plate_is_refused_by_name() {
        assert_refused(
            &tool_at(0.0, 0.0, 2.0, 7.0, 7.0),
            &tool_at(0.0, 0.0, 1.0, 7.0, 7.0),
            "the target must be a plate: six planar faces, twelve straight edges and eight corners",
        );
    }

    #[test]
    fn a_tool_that_is_not_a_cylinder_is_refused_by_name() {
        assert_refused(
            &plate(),
            &box_body(4.0, 4.0, 1.0),
            "the tool must be a cylinder: one cylindrical wall and two planar ends",
        );
    }

    #[test]
    fn an_axis_parallel_to_the_caps_is_refused_by_name() {
        // The tool runs along y, parallel to the plate's caps: an oblique cap gives a rim, but
        // a cap the axis lies in gives lines, which is a different construction.
        let along_y = cadio_kernel::extrude_on(
            &Profile::circle(2.0),
            Plane::new(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(0.0, 1.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
            ),
            Limit::offset(7.0),
            Limit::offset(7.0),
            Tolerance::default(),
        )
        .expect("a tool along y");
        assert_refused(
            &plate(),
            &along_y,
            "a cap plane parallel to the tool's axis meets its wall in lines, not a rim",
        );
    }

    #[test]
    fn a_blind_tool_is_refused_by_name() {
        assert_refused(
            &plate(),
            &tool_at(0.0, 0.0, 2.0, 7.0, 1.0),
            "the tool is not fully penetrating: a blind pocket needs a floor this closure does \
             not build",
        );
    }

    #[test]
    fn a_tool_end_on_a_cap_plane_is_refused_by_name() {
        assert_refused(
            &plate(),
            &tool_at(0.0, 0.0, 2.0, 5.0, 5.0),
            "a tool end lies in the plane of a plate cap: coincident faces are outside this \
             closure",
        );
    }

    #[test]
    fn a_tool_that_lies_entirely_outside_is_refused_by_name() {
        assert_refused(
            &plate(),
            &tool_at(30.0, 0.0, 2.0, 7.0, 7.0),
            "the tool lies entirely outside the plate's outline, so it removes nothing",
        );
    }

    #[test]
    fn an_axis_that_exits_a_side_wall_is_refused_by_name() {
        // The axis is inside, but the wall reaches 1 from the wall at x = 10 while the
        // radius is 2: the hole would break the wall instead of passing through the caps.
        assert_refused(
            &plate(),
            &tool_at(9.0, 0.0, 2.0, 7.0, 7.0),
            "the tool's axis is not strictly inside the plate's outline by more than its radius, \
             so it would exit through a side wall",
        );
    }

    #[test]
    fn a_tool_tangent_to_a_wall_is_refused_by_name() {
        assert_refused(
            &plate(),
            &tool_at(8.0, 0.0, 2.0, 7.0, 7.0),
            "the tool is tangent to a side wall of the plate",
        );
    }

    #[test]
    fn a_surface_pair_outside_the_intersection_closure_is_refused_by_name() {
        // A conical wall is not a cylinder, and the plate's wall plane cuts the cone in a
        // hyperbola, which the intersection module refuses in its own words.
        assert_refused(
            &plate(),
            &frustum(1.0, 3.0, -7.0, 7.0),
            "the plane cuts the cone in a hyperbola, which this closure does not sample",
        );
    }
}

#[test]
fn a_slot_extrudes_with_exact_mass_properties() {
    // 30 long over the ends, 8 wide: two semicircular ends of radius 4.
    let profile = Profile::slot(30.0, 8.0);
    let body = extrude(
        &profile,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a slot extrudes");
    validate::validate(&body).expect("the slot is a valid body");

    let face_area = 22.0 * 8.0 + std::f64::consts::PI * 16.0;
    let perimeter = 2.0 * 22.0 + 2.0 * std::f64::consts::PI * 4.0;
    let height = 10.0;

    assert!((mass::volume(&body) - face_area * height).abs() < 1e-9);
    assert!((mass::area(&body) - (2.0 * face_area + perimeter * height)).abs() < 1e-9);

    // two planar sides, two cylindrical ends, two caps
    assert_eq!(body.face_count(), 6);
    assert_eq!(body.vertices.len(), 8);
}

#[test]
fn a_rounded_rectangle_extrudes_with_exact_mass_properties() {
    use cadio_model::{Point2, Segment, Turn};
    // 40 x 30 with 5 mm corners: four lines and four quarter arcs.
    let (w, h, r) = (20.0, 15.0, 5.0);
    let corner = |cx: f64, cy: f64, from: (f64, f64), to: (f64, f64), turn| Segment::Arc {
        centre: Point2::new(cx, cy),
        radius: r,
        from: Point2::new(from.0, from.1),
        to: Point2::new(to.0, to.1),
        turn,
    };
    let profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(-w + r, -h),
            to: Point2::new(w - r, -h),
        },
        corner(w - r, -h + r, (w - r, -h), (w, -h + r), Turn::Ccw),
        Segment::Line {
            from: Point2::new(w, -h + r),
            to: Point2::new(w, h - r),
        },
        corner(w - r, h - r, (w, h - r), (w - r, h), Turn::Ccw),
        Segment::Line {
            from: Point2::new(w - r, h),
            to: Point2::new(-w + r, h),
        },
        corner(-w + r, h - r, (-w + r, h), (-w, h - r), Turn::Ccw),
        Segment::Line {
            from: Point2::new(-w, h - r),
            to: Point2::new(-w, -h + r),
        },
        corner(-w + r, -h + r, (-w, -h + r), (-w + r, -h), Turn::Ccw),
    ]);
    assert!((profile.area() - (1200.0 - (4.0 - std::f64::consts::PI) * 25.0)).abs() < 1e-9);

    let body = extrude(
        &profile,
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a rounded rectangle extrudes");
    validate::validate(&body).expect("the rounded rectangle is a valid body");
    let face_area = profile.area();
    let expected = face_area * 4.0;
    assert!(
        (mass::volume(&body) - expected).abs() < 1e-9,
        "{:?}",
        mass::volume(&body)
    );
    // the walls: two long flats, two short flats, four quarter arcs, times the height
    let perimeter = 2.0 * (40.0 - 10.0) + 2.0 * (30.0 - 10.0) + 2.0 * std::f64::consts::PI * 5.0;
    let expected_area = 2.0 * face_area + perimeter * 4.0;
    assert!(
        (mass::area(&body) - expected_area).abs() < 1e-9,
        "{:?} vs {expected_area:?}",
        mass::area(&body)
    );
    assert_eq!(body.face_count(), 10); // 4 flats + 4 rounds + 2 caps
}

#[test]
fn a_profile_mixing_lines_and_arcs_measures_exactly() {
    use cadio_model::{Point2, Segment, Turn};
    // 20 x 10 with the two right-hand corners rounded to r = 2: lines and arcs in one
    // loop, which is the case neither the slot nor the rounded rectangle covers alone.
    let (w, h, r) = (10.0, 5.0, 2.0);
    let profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(-w, -h),
            to: Point2::new(w - r, -h),
        },
        Segment::Arc {
            centre: Point2::new(w - r, -h + r),
            radius: r,
            from: Point2::new(w - r, -h),
            to: Point2::new(w, -h + r),
            turn: Turn::Ccw,
        },
        Segment::Line {
            from: Point2::new(w, -h + r),
            to: Point2::new(w, h - r),
        },
        Segment::Arc {
            centre: Point2::new(w - r, h - r),
            radius: r,
            from: Point2::new(w, h - r),
            to: Point2::new(w - r, h),
            turn: Turn::Ccw,
        },
        Segment::Line {
            from: Point2::new(w - r, h),
            to: Point2::new(-w, h),
        },
        Segment::Line {
            from: Point2::new(-w, h),
            to: Point2::new(-w, -h),
        },
    ]);
    // two corners lost a quarter disc each, and their half-edges became quarter arcs
    let corner = r * r * (1.0 - std::f64::consts::FRAC_PI_4);
    let face_area = 20.0 * 10.0 - 2.0 * corner;
    let perimeter = 2.0 * 20.0 + 2.0 * 10.0 - 4.0 * r + 2.0 * std::f64::consts::FRAC_PI_2 * r;
    assert!((profile.area() - face_area).abs() < 1e-9);

    let body = extrude(
        &profile,
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a mixed profile extrudes");
    validate::validate(&body).expect("valid");
    assert!((mass::volume(&body) - face_area * 6.0).abs() < 1e-9);
    assert!((mass::area(&body) - (2.0 * face_area + perimeter * 6.0)).abs() < 1e-9);
    assert_eq!(body.face_count(), 8); // six walls (four flats, two rounds), two caps
}

#[test]
fn every_bad_profile_is_refused_with_its_own_reason() {
    use cadio_model::{Point2, Segment, Turn};
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    let cases = [
        (
            "not closed",
            vec![
                line((0.0, 0.0), (10.0, 0.0)),
                line((10.0, 0.0), (10.0, 10.0)),
            ],
            "not closed",
        ),
        (
            "arc off its circle",
            vec![
                Segment::Arc {
                    centre: Point2::new(0.0, 0.0),
                    radius: 5.0,
                    from: Point2::new(5.0, 0.0),
                    to: Point2::new(0.0, 4.0),
                    turn: Turn::Ccw,
                },
                line((0.0, 4.0), (5.0, 0.0)),
            ],
            "not on its own circle",
        ),
        (
            "arc with no radius",
            vec![Segment::Arc {
                centre: Point2::new(0.0, 0.0),
                radius: 0.0,
                from: Point2::new(0.0, 0.0),
                to: Point2::new(0.0, 0.0),
                turn: Turn::Ccw,
            }],
            "no positive radius",
        ),
        (
            "clockwise",
            Profile::rectangle(4.0, 6.0)
                .segments()
                .iter()
                .rev()
                .map(|segment| match *segment {
                    Segment::Line { from, to } => Segment::Line { from: to, to: from },
                    other => other,
                })
                .collect(),
            "runs clockwise",
        ),
    ];
    for (name, segments, expected) in cases {
        let refused = extrude(
            &Profile::from_segments(segments),
            Limit::offset(1.0),
            Limit::offset(1.0),
            Tolerance::default(),
        );
        let message = format!("{refused:?}");
        assert!(refused.is_err(), "{name} should be refused");
        assert!(message.contains(expected), "{name}: {message}");
    }
}

#[test]
fn every_structural_refusal_says_its_own_reason() {
    use cadio_model::{Point2, Segment, Turn};
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    let cases: Vec<(&str, Vec<Segment>, &str)> = vec![
        ("empty", vec![], "has no segments"),
        (
            "not closed",
            vec![
                line((0.0, 0.0), (10.0, 0.0)),
                line((10.0, 0.0), (10.0, 10.0)),
            ],
            "is not closed",
        ),
        (
            "arc off its circle",
            vec![
                Segment::Arc {
                    centre: Point2::new(0.0, 0.0),
                    radius: 5.0,
                    from: Point2::new(5.0, 0.0),
                    to: Point2::new(0.0, 4.0),
                    turn: Turn::Ccw,
                },
                line((0.0, 4.0), (5.0, 0.0)),
            ],
            "not on its own circle",
        ),
        (
            "arc past a half turn",
            vec![
                Segment::Arc {
                    centre: Point2::new(0.0, 0.0),
                    radius: 1.0,
                    from: Point2::new(1.0, 0.0),
                    to: Point2::new(0.0, -1.0),
                    turn: Turn::Ccw,
                },
                line((0.0, -1.0), (1.0, 0.0)),
            ],
            "sweeps more than a half turn",
        ),
        (
            "no area",
            vec![
                line((0.0, 0.0), (10.0, 10.0)),
                line((10.0, 10.0), (10.0, 0.0)),
                line((10.0, 0.0), (0.0, 10.0)),
                line((0.0, 10.0), (0.0, 0.0)),
            ],
            "bounds no area",
        ),
        (
            "touching without crossing",
            vec![
                line((0.0, 0.0), (10.0, 0.0)),
                line((10.0, 0.0), (10.0, 10.0)),
                line((10.0, 10.0), (5.0, 10.0)),
                line((5.0, 10.0), (5.0, 0.0)),
                line((5.0, 0.0), (0.0, 0.0)),
            ],
            "crosses itself",
        ),
    ];
    for (name, segments, expected) in cases {
        let refused = extrude(
            &Profile::from_segments(segments),
            Limit::offset(1.0),
            Limit::offset(1.0),
            Tolerance::default(),
        );
        let message = format!("{refused:?}");
        assert!(refused.is_err(), "{name} should be refused");
        assert!(message.contains(expected), "{name}: {message}");
    }
}

#[test]
fn an_extrusion_with_no_height_is_refused() {
    for offset in [0.0, -2.0] {
        let refused = extrude(
            &Profile::rectangle(2.0, 3.0),
            Limit::offset(offset),
            Limit::offset(1.0),
            Tolerance::default(),
        );
        assert!(refused.is_err(), "offset {offset} should be refused");
    }
}

#[test]
fn a_profile_that_crosses_itself_is_refused() {
    use cadio_model::{Point2, Segment};
    // A roof with a spike through it: closed, with a bounded area, but the spike
    // crosses the ground line — a bow tie would have zero net area and be refused
    // for that reason instead, which would not test simplicity at all.
    let profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(10.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(10.0, 0.0),
            to: Point2::new(10.0, 10.0),
        },
        Segment::Line {
            from: Point2::new(10.0, 10.0),
            to: Point2::new(5.0, -5.0),
        },
        Segment::Line {
            from: Point2::new(5.0, -5.0),
            to: Point2::new(0.0, 10.0),
        },
        Segment::Line {
            from: Point2::new(0.0, 10.0),
            to: Point2::new(0.0, 0.0),
        },
    ]);
    assert_eq!(
        profile.check(),
        Err(cadio_model::sketch::ProfileError::SelfCrossing),
        "the loop meets itself away from its corners"
    );
    let refused = extrude(
        &profile,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    );
    let message = format!("{refused:?}");
    assert!(refused.is_err(), "a self-crossing loop is not a swept body");
    assert!(message.contains("crosses itself"), "{message}");
}

#[test]
fn an_l_shaped_profile_extrudes_exactly() {
    use cadio_model::{Point2, Segment};
    // 20 x 10 with a 10 x 5 bite: six lines, one concave corner.
    let profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(20.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(20.0, 0.0),
            to: Point2::new(20.0, 5.0),
        },
        Segment::Line {
            from: Point2::new(20.0, 5.0),
            to: Point2::new(10.0, 5.0),
        },
        Segment::Line {
            from: Point2::new(10.0, 5.0),
            to: Point2::new(10.0, 10.0),
        },
        Segment::Line {
            from: Point2::new(10.0, 10.0),
            to: Point2::new(0.0, 10.0),
        },
        Segment::Line {
            from: Point2::new(0.0, 10.0),
            to: Point2::new(0.0, 0.0),
        },
    ]);
    assert!((profile.area() - 150.0).abs() < 1e-9);
    let body = extrude(
        &profile,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("an L extrudes");
    validate::validate(&body).expect("valid");
    assert!((mass::volume(&body) - 150.0 * 10.0).abs() < 1e-9);
    // perimeter 60, so the walls are 600 and the two caps add 300
    assert!((mass::area(&body) - (2.0 * 150.0 + 60.0 * 10.0)).abs() < 1e-9);
    assert_eq!(body.face_count(), 8);
    assert_eq!(body.edges.len(), 18);
    assert_eq!(body.vertices.len(), 12);
}

/// A clockwise circle, the way a hole must be written.
fn hole_circle(cx: f64, cy: f64, radius: f64) -> Vec<cadio_model::Segment> {
    use cadio_model::{Point2, Segment, Turn};
    let start = Point2::new(cx + radius, cy);
    vec![Segment::Arc {
        centre: Point2::new(cx, cy),
        radius,
        from: start,
        to: start,
        turn: Turn::Cw,
    }]
}

#[test]
fn a_plate_with_three_holes_measures_exactly() {
    use cadio_model::Profile;
    let outer = Profile::rectangle(20.0, 10.0);
    let holes = vec![
        hole_circle(-6.0, 0.0, 1.0),
        hole_circle(0.0, 0.0, 1.0),
        hole_circle(6.0, 0.0, 1.0),
    ];
    let profile = Profile::from_loops({
        let mut loops = vec![outer.segments().to_vec()];
        loops.extend(holes);
        loops
    });
    let face_area = 20.0 * 10.0 - 3.0 * std::f64::consts::PI;
    assert!(
        (profile.area() - face_area).abs() < 1e-9,
        "{:?}",
        profile.area()
    );

    let body = extrude(
        &profile,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a plate with holes extrudes");
    validate::validate(&body).expect("the plate is a valid body");

    let height = 10.0;
    let outer_perimeter = 2.0 * (20.0 + 10.0);
    let hole_perimeter = 3.0 * 2.0 * std::f64::consts::PI;
    assert!((mass::volume(&body) - face_area * height).abs() < 1e-9);
    assert!(
        (mass::area(&body) - (2.0 * face_area + (outer_perimeter + hole_perimeter) * height)).abs()
            < 1e-9,
        "{:?}",
        mass::area(&body)
    );
    // four outer walls, three hole walls, two caps
    assert_eq!(body.face_count(), 9);
    // outer: 4 bottom + 4 top + 4 seams; each hole: a closed bottom, a closed top, a seam
    assert_eq!(body.edges.len(), 12 + 3 * 3);
}

#[test]
fn a_square_hole_keeps_the_shell_euler_characteristic() {
    use cadio_model::{Point2, Profile, Segment};
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    // a hole is written clockwise: right, down, left, up
    let hole = vec![
        line((2.0, 2.0), (2.0, 4.0)),
        line((2.0, 4.0), (4.0, 4.0)),
        line((4.0, 4.0), (4.0, 2.0)),
        line((4.0, 2.0), (2.0, 2.0)),
    ];
    let mut loops = vec![Profile::rectangle(20.0, 10.0).segments().to_vec()];
    loops.push(hole);
    let profile = Profile::from_loops(loops);
    let body = extrude(
        &profile,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("a plate with a square hole extrudes");
    validate::validate(&body).expect("genus one passes the Euler check");
    let area = 200.0 - 4.0;
    assert!((mass::volume(&body) - area * 2.0).abs() < 1e-9);
    assert_eq!(body.face_count(), 10);
}

#[test]
fn a_hole_that_is_not_a_hole_is_refused_in_words() {
    use cadio_model::{Profile, Segment, Turn};
    let outer = Profile::rectangle(20.0, 10.0);
    let mut ccw = hole_circle(0.0, 0.0, 1.0);
    // flip the turn back: the same hole, drawn the wrong way round
    if let Segment::Arc { turn, .. } = &mut ccw[0] {
        *turn = Turn::Ccw;
    }
    let cases: Vec<(&str, Vec<Vec<Segment>>, &str)> = vec![
        (
            "clockwise hole",
            vec![ccw.clone()],
            "must be written clockwise",
        ),
        (
            "hole outside",
            vec![hole_circle(40.0, 40.0, 1.0)],
            "not entirely inside",
        ),
        (
            "hole crossing the outer loop",
            vec![hole_circle(10.0, 0.0, 4.0)],
            "cross or touch",
        ),
        (
            "hole inside a hole",
            vec![hole_circle(0.0, 0.0, 4.0), hole_circle(0.0, 0.0, 1.0)],
            "inside another hole",
        ),
    ];
    for (name, holes, expected) in cases {
        let mut loops = vec![outer.segments().to_vec()];
        loops.extend(holes);
        let profile = Profile::from_loops(loops);
        let message = profile.check().unwrap_err().words().to_string();
        assert!(profile.check().is_err(), "{name} should be refused");
        assert!(message.contains(expected), "{name}: {message}");
    }
}

#[test]
fn a_profile_can_be_swept_on_another_plane() {
    use cadio_kernel::extrude_on;
    use cadio_model::{Plane, Point3, Vector3};

    // The profile's own plane is xz: normal +y, x axis +x. The sweep runs along y, so
    // every vertex must sit on one of the two caps, one unit either side.
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let profile = Profile::rectangle(20.0, 10.0);
    let body = extrude_on(
        &profile,
        plane,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("a profile on the xz plane extrudes");
    validate::validate(&body).expect("valid");
    assert!((mass::volume(&body) - 200.0 * 2.0).abs() < 1e-9);
    assert!((mass::area(&body) - (2.0 * 200.0 + 60.0 * 2.0)).abs() < 1e-9);
    for vertex in &body.vertices {
        assert!(
            (vertex.point.y.abs() - 1.0).abs() < 1e-9,
            "{:?} is not on a cap",
            vertex.point
        );
    }
}

#[test]
fn a_tilted_plane_sweeps_the_same_solid() {
    use cadio_kernel::extrude_on;
    use cadio_model::{Plane, Point3, Vector3};

    // A 45-degree plane through the origin: the volume and the area cannot depend on
    // which way the solid points.
    let plane = Plane::new(
        Point3::new(1.0, 2.0, 3.0),
        Vector3::new(1.0, 1.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
    );
    let profile = Profile::slot(30.0, 8.0);
    let body = extrude_on(
        &profile,
        plane,
        Limit::offset(2.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a slot on a tilted plane extrudes");
    validate::validate(&body).expect("valid");
    let face_area = 22.0 * 8.0 + std::f64::consts::PI * 16.0;
    assert!((mass::volume(&body) - face_area * 5.0).abs() < 1e-9);
    let perimeter = 2.0 * 22.0 + 2.0 * std::f64::consts::PI * 4.0;
    assert!((mass::area(&body) - (2.0 * face_area + perimeter * 5.0)).abs() < 1e-9);
    // every vertex is five units from the plane's origin along its normal, one side or
    // the other, which is what "the profile was drawn on this plane" means
    let normal = Vector3::new(1.0, 1.0, 0.0)
        .normalized()
        .expect("a unit normal");
    let origin = Point3::new(1.0, 2.0, 3.0);
    for vertex in &body.vertices {
        let d = (vertex.point - origin).dot(normal);
        assert!(
            (d.abs() - 2.0).abs() < 1e-9 || (d.abs() - 3.0).abs() < 1e-9,
            "{d} is not on a cap"
        );
    }
}

#[test]
fn a_box_with_its_vertical_edges_filleted_measures_its_closed_form() {
    // The reference measured this case (10 faces, 24 edges, 16 vertices, volume
    // 1965.66367133, area 958.796328713); the closed form is what our kernel has to hit.
    let body = box_body(20.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&body);
    assert_eq!(edges.len(), 4, "a box has four vertical edges");
    let filleted = cadio_kernel::fillet::fillet_vertical_edges(&body, &edges, 2.0)
        .expect("the four edges fillet");
    validate::validate(&filleted).expect("the filleted box is a valid body");

    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let expected_volume = w * d * h - (4.0 - std::f64::consts::PI) * r * r * h;
    // each corner replaces two r-wide strips with a quarter cylinder: (π/2 − 2)·r·h
    let walls = 2.0 * (w + d) * h + (2.0 * std::f64::consts::PI - 8.0) * r * h;
    let caps = 2.0 * (w * d - (4.0 - std::f64::consts::PI) * r * r);
    assert!(
        (mass::volume(&filleted) - expected_volume).abs() < 1e-9,
        "{:?} vs {expected_volume:?}",
        mass::volume(&filleted)
    );
    assert!(
        (mass::area(&filleted) - (walls + caps)).abs() < 1e-9,
        "{:?} vs {:?}",
        mass::area(&filleted),
        walls + caps
    );
    // four flats, four fillets, two caps
    assert_eq!(filleted.face_count(), 10);
}

#[test]
fn two_edges_fillet_and_the_rest_of_the_box_keeps_its_shape() {
    let body = box_body(20.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&body);
    let two = &edges[..2];
    let filleted =
        cadio_kernel::fillet::fillet_vertical_edges(&body, two, 2.0).expect("two edges fillet");
    validate::validate(&filleted).expect("valid");
    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let corner = 1.0 - std::f64::consts::FRAC_PI_4;
    let expected = w * d * h - 2.0 * corner * r * r * h;
    assert!(
        (mass::volume(&filleted) - expected).abs() < 1e-9,
        "{:?} vs {expected:?}",
        mass::volume(&filleted)
    );
    // and the surface: two corners each replace two r-wide strips with a quarter cylinder
    let walls = 2.0 * (w + d) * h + 2.0 * (std::f64::consts::FRAC_PI_2 - 2.0) * r * h;
    let caps = 2.0 * (w * d - 2.0 * corner * r * r);
    assert!(
        (mass::area(&filleted) - (walls + caps)).abs() < 1e-9,
        "{:?} vs {:?}",
        mass::area(&filleted),
        walls + caps
    );
    assert_eq!(filleted.face_count(), 8, "two fillets, so eight faces");
}

#[test]
fn a_fillet_outside_its_closure_is_refused_in_words() {
    let body = box_body(20.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&body);

    // A radius that would eat both faces it has to trim.
    let too_big = cadio_kernel::fillet::fillet_vertical_edges(&body, &edges[..1], 40.0);
    let message = too_big
        .expect_err("a radius that large cannot fit")
        .to_string();
    assert!(message.contains("too large"), "{message}");

    // An edge that does not run along the sweep.
    let horizontal = body
        .edges
        .iter()
        .map(|edge| edge.id)
        .find(|id| !edges.contains(id))
        .expect("a horizontal edge");
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&body, &[horizontal], 1.0);
    let message = refused
        .expect_err("a horizontal edge is outside the closure")
        .to_string();
    assert!(message.contains("along the sweep"), "{message}");

    // A body with no bottom cap at all is not a prism.
    let mut orphan = body.clone();
    orphan.shells.clear();
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&orphan, &edges[..1], 1.0);
    assert!(
        refused.is_err(),
        "a body with no shell has nothing to fillet"
    );
}

#[test]
fn the_closures_edges_are_refused_where_they_end() {
    // an edge next to a curved face: a cylinder's cap has a circular boundary
    let cylinder = extrude(
        &Profile::circle(5.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let any = cylinder.edges[0].id;
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&cylinder, &[any], 1.0);
    let message = refused
        .expect_err("a cylinder's edge is outside the closure")
        .to_string();
    assert!(message.contains("curved boundary"), "{message}");

    // a concave corner: the L profile has one, and it is refused rather than rounded
    use cadio_model::{Point2, Segment};
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    let l = Profile::from_segments(vec![
        line((0.0, 0.0), (20.0, 0.0)),
        line((20.0, 0.0), (20.0, 5.0)),
        line((20.0, 5.0), (10.0, 5.0)),
        line((10.0, 5.0), (10.0, 10.0)),
        line((10.0, 10.0), (0.0, 10.0)),
        line((0.0, 10.0), (0.0, 0.0)),
    ]);
    let body = extrude(
        &l,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("the L extrudes");
    let vertical = cadio_kernel::fillet::vertical_edges(&body);
    assert_eq!(
        vertical.len(),
        6,
        "every corner of the L is a vertical edge"
    );
    // the corner at (10, 5) is the one that bites inwards
    let concave = vertical
        .iter()
        .copied()
        .find(|id| {
            body.edge(*id).is_some_and(|edge| {
                body.vertex(edge.vertices[0]).is_some_and(|vertex| {
                    (vertex.point.x - 10.0).abs() < 1e-9 && (vertex.point.y - 5.0).abs() < 1e-9
                })
            })
        })
        .expect("the concave corner");
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&body, &[concave], 1.0);
    let message = refused
        .expect_err("a concave corner is refused")
        .to_string();
    assert!(message.contains("concave"), "{message}");

    // two fillets that would meet on one short segment
    let narrow = box_body(20.0, 4.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&narrow);
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&narrow, &edges, 2.5);
    let message = refused.expect_err("two fillets cannot meet").to_string();
    assert!(message.contains("meet"), "{message}");

    // the exact fit - a fully rounded end, r = half the width - is the same refusal, not
    // an internal complaint about a zero-length segment
    let exact = box_body(4.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&exact);
    let refused = cadio_kernel::fillet::fillet_vertical_edges(&exact, &edges, 2.0);
    let message = refused
        .expect_err("two fillets that touch cannot both be built")
        .to_string();
    assert!(
        message.contains("too large") && message.contains("meet"),
        "{message}"
    );

    // and a hair under it still builds: the boundary is the refusal, not the arithmetic
    let almost = cadio_kernel::fillet::fillet_vertical_edges(&exact, &edges, 1.99)
        .expect("a fillet that fits");
    assert_eq!(
        almost.face_count(),
        10,
        "four flats, four fillets, two caps"
    );
}

#[test]
fn the_fillet_closure_names_the_inner_loop_it_refuses() {
    // A profile with holes is a supported sweep, so saying "a prism which rebuilds from its
    // profile" without more would claim reach over bodies the fillet refuses. The stated
    // closure names the inner loop, and the refusal is the same words.
    let reach = Capability::FilletVerticalEdges.closure();
    assert!(reach.contains("single planar loop"), "{reach}");
    assert!(reach.contains("inner loop"), "{reach}");
    // The reach is stated in terms of the body's own sweep, not one axis.
    assert!(reach.contains("recorded sweep"), "{reach}");
    assert!(!reach.contains("along z"), "{reach}");

    // A hole swept in the profile, not cut by a boolean: this body *has* a sweep record,
    // so the refusal that fires is the one about the cap's inner loop.
    // A square hole, written clockwise, which is how a hole is written.
    let hole = vec![
        Segment::Line {
            from: Point2::new(1.0, 1.0),
            to: Point2::new(1.0, -1.0),
        },
        Segment::Line {
            from: Point2::new(1.0, -1.0),
            to: Point2::new(-1.0, -1.0),
        },
        Segment::Line {
            from: Point2::new(-1.0, -1.0),
            to: Point2::new(-1.0, 1.0),
        },
        Segment::Line {
            from: Point2::new(-1.0, 1.0),
            to: Point2::new(1.0, 1.0),
        },
    ];
    let holed = extrude(
        &Profile::rectangle(20.0, 10.0).with_holes(vec![hole]),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate with a swept hole");
    let edges = cadio_kernel::fillet::vertical_edges(&holed);
    assert!(!edges.is_empty(), "the swept plate has vertical edges");
    let message = cadio_kernel::fillet::fillet_vertical_edges(&holed, &edges[..1], 0.5)
        .expect_err("a cap with an inner loop is outside the closure")
        .to_string();
    assert!(message.contains("inner loop"), "{message}");
}

#[test]
fn a_fillet_refuses_a_body_a_boolean_rebuilt() {
    // A boolean rebuilds faces and loops rather than sweeping a profile, so the body has no
    // record of a sweep. That is the refusal, and it is why no edge of it is offered as a
    // vertical edge either.
    let plate = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate");
    let holed = cadio_kernel::cut_through_hole(&plate, cadio_kernel::Hole::at(0.0, 0.0, 2.0))
        .expect("a hole");
    assert!(holed.sweep.is_none(), "a boolean has no sweep to record");
    assert!(
        cadio_kernel::fillet::vertical_edges(&holed).is_empty(),
        "no edge is offered as a vertical edge"
    );
    // Even naming one of its edges by hand is refused, and in words.
    let any = holed.edges[0].id;
    let message = cadio_kernel::fillet::fillet_vertical_edges(&holed, &[any], 0.5)
        .expect_err("a boolean-cut body is outside the closure")
        .to_string();
    assert!(message.contains("not swept from a profile"), "{message}");
}

#[test]
fn one_filleted_corner_matches_its_closed_form() {
    // The panel lets a person round a single picked edge; closed-form geometry is the evidence.
    let body = box_body(20.0, 10.0, 5.0);
    let edges = cadio_kernel::fillet::vertical_edges(&body);
    let one = cadio_kernel::fillet::fillet_vertical_edges(&body, &edges[..1], 2.0)
        .expect("one corner fillets");
    validate::validate(&one).expect("valid");

    let (w, d, h, r) = (20.0, 10.0, 10.0, 2.0);
    let corner = 1.0 - std::f64::consts::FRAC_PI_4;
    let volume = w * d * h - corner * r * r * h;
    // one corner loses two r-wide strips of wall and gains a quarter cylinder
    let walls = 2.0 * (w + d) * h + (std::f64::consts::FRAC_PI_2 - 2.0) * r * h;
    let caps = 2.0 * (w * d - corner * r * r);
    assert!(
        (mass::volume(&one) - volume).abs() < 1e-9,
        "{:?} vs {volume:?}",
        mass::volume(&one)
    );
    assert!(
        (mass::area(&one) - (walls + caps)).abs() < 1e-9,
        "{:?} vs {:?}",
        mass::area(&one),
        walls + caps
    );
    assert_eq!(one.face_count(), 7, "four flats, one fillet, two caps");
}

#[test]
fn a_prism_on_another_plane_fillets_its_own_vertical_edges() {
    // The sweep is a fact on the body now, so "vertical" means "along the body's own sweep"
    // and a prism drawn on xz or yz is inside the closure for the same reason a box is.
    let xz = cadio_model::Plane::new(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 1.0, 0.0),
        cadio_model::Vector3::new(1.0, 0.0, 0.0),
    );

    // A slot on xz is swept along y, so its vertical edges run along y. It is refused for
    // its curved walls, not for its orientation, and the body is untouched.
    let slot = cadio_kernel::extrude_on(
        &Profile::slot(30.0, 8.0),
        xz,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a slot on xz");
    assert_eq!(
        slot.sweep.map(|sweep| sweep.below),
        Some(5.0),
        "the sweep is recorded"
    );
    let before = (slot.face_count(), slot.edges.len(), slot.vertices.len());
    let edges = cadio_kernel::fillet::vertical_edges(&slot);
    assert!(
        !edges.is_empty(),
        "the slot's own vertical edges are offered"
    );
    let message = cadio_kernel::fillet::fillet_vertical_edges(&slot, &edges, 2.0)
        .expect_err("a curved boundary is outside the closure")
        .to_string();
    assert!(message.contains("curved"), "{message}");
    assert_eq!(
        before,
        (slot.face_count(), slot.edges.len(), slot.vertices.len())
    );

    // A trapezoid on xz: planar walls, non-right-angle corners, one diagonal edge that does
    // not run along the sweep. It fillets, and to the same numbers as its xy twin.
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    let trapezoid = Profile::from_segments(vec![
        line((-10.0, -3.0), (10.0, -3.0)),
        line((10.0, -3.0), (5.0, 3.0)),
        line((5.0, 3.0), (-5.0, 3.0)),
        line((-5.0, 3.0), (-10.0, -3.0)),
    ]);
    trapezoid.check().expect("a trapezoid");
    let bent = cadio_kernel::extrude_on(
        &trapezoid,
        xz,
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a trapezoid prism on xz");
    let edges = cadio_kernel::fillet::vertical_edges(&bent);
    assert_eq!(edges.len(), 4, "four edges run along the sweep");
    let rounded = cadio_kernel::fillet::fillet_vertical_edges(&bent, &edges, 1.0)
        .expect("a planar prism on xz fillets");
    assert_eq!(rounded.face_count(), 10);
    validate::validate(&rounded).expect("a valid solid");
    assert!(
        (mass::volume(&rounded) - 527.6085572179122).abs() < 1e-9,
        "{}",
        mass::volume(&rounded)
    );
    assert!(
        (mass::area(&rounded) - 424.80962961934154).abs() < 1e-9,
        "{}",
        mass::area(&rounded)
    );

    // One of the trapezoid's cap edges — a diagonal in xz — is not a vertical edge, and
    // naming it is refused by name.
    let diagonal = bent
        .edges
        .iter()
        .find(|edge| {
            let (Some(a), Some(b)) = (bent.vertex(edge.vertices[0]), bent.vertex(edge.vertices[1]))
            else {
                return false;
            };
            (a.point.x - b.point.x).abs() > 1e-9 && (a.point.z - b.point.z).abs() > 1e-9
        })
        .expect("a diagonal cap edge");
    let message = cadio_kernel::fillet::fillet_vertical_edges(&bent, &[diagonal.id], 1.0)
        .expect_err("a diagonal is not a vertical edge")
        .to_string();
    assert!(message.contains("along the sweep"), "{message}");

    // A box on yz: the same closed form as on xy, because the solid is congruent.
    let yz = cadio_model::Plane::new(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(1.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 1.0, 0.0),
    );
    let block = cadio_kernel::extrude_on(
        &Profile::rectangle(20.0, 10.0),
        yz,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a block on yz");
    let edges = cadio_kernel::fillet::vertical_edges(&block);
    assert_eq!(edges.len(), 4);
    let rounded =
        cadio_kernel::fillet::fillet_vertical_edges(&block, &edges, 2.0).expect("yz fillets");
    assert_eq!(
        (
            rounded.face_count(),
            rounded.edges.len(),
            rounded.vertices.len()
        ),
        (10, 24, 16),
        "the same structure as the xy box"
    );
    let volume = 2000.0 - (4.0 - std::f64::consts::PI) * 4.0 * 10.0;
    assert!((mass::volume(&rounded) - volume).abs() < 1e-9);
    let walls = 2.0 * (20.0 + 10.0) * 10.0 + (2.0 * std::f64::consts::PI - 8.0) * 2.0 * 10.0;
    let caps = 2.0 * (200.0 - (4.0 - std::f64::consts::PI) * 4.0);
    assert!((mass::area(&rounded) - (walls + caps)).abs() < 1e-9);
}

#[test]
fn a_trapezoid_prism_fillets_its_slanted_side_too() {
    // A slanted lateral face is a plane, so it is inside the closure — the reach is
    // "planar laterals", not "rectangular ones". The corner angles are not right angles,
    // so the number below is the closed form for a general corner:
    // trim = r^2 (cot(phi/2) - (pi - phi)/2) at each interior angle phi.
    use cadio_model::{Point2, Segment};
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    let trapezoid = Profile::from_segments(vec![
        line((-10.0, -3.0), (10.0, -3.0)),
        line((10.0, -3.0), (5.0, 3.0)),
        line((5.0, 3.0), (-5.0, 3.0)),
        line((-5.0, 3.0), (-10.0, -3.0)),
    ]);
    trapezoid.check().expect("a trapezoid");
    let body = extrude(
        &trapezoid,
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a trapezoid prism");
    assert!((mass::volume(&body) - 540.0).abs() < 1e-9, "wrong prism");

    let edges = cadio_kernel::fillet::vertical_edges(&body);
    assert_eq!(edges.len(), 4, "four vertical edges");
    let filleted =
        cadio_kernel::fillet::fillet_vertical_edges(&body, &edges, 1.0).expect("slanted walls");
    assert_eq!(
        filleted.face_count(),
        10,
        "four walls, four fillets, two caps"
    );
    validate::validate(&filleted).expect("a valid solid");
    assert!(
        (mass::volume(&filleted) - 527.6085572179122).abs() < 1e-9,
        "{}",
        mass::volume(&filleted)
    );
    assert!(
        (mass::area(&filleted) - 424.80962961934154).abs() < 1e-9,
        "{}",
        mass::area(&filleted)
    );
}

/// The plane whose own (x, y) coordinates are the world's (x, z).
fn xz_profile_plane() -> Plane {
    Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    )
}

fn polygon(points: &[(f64, f64)]) -> Profile {
    let segments = (0..points.len())
        .map(|index| {
            let (from, to) = (points[index], points[(index + 1) % points.len()]);
            Segment::Line {
                from: Point2::new(from.0, from.1),
                to: Point2::new(to.0, to.1),
            }
        })
        .collect();
    let profile = Profile::from_segments(segments);
    profile.check().expect("a simple counter-clockwise polygon");
    profile
}

#[test]
fn a_tube_revolved_about_z_matches_pappus() {
    // A rectangle 2 wide from r = 1 to r = 3, 4 tall, turned about z: four faces (two
    // annuli and two cylinders), and Pappus gives the volume from the profile's moment.
    let profile = polygon(&[(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    let body = cadio_kernel::revolve(
        &profile,
        xz_profile_plane(),
        cadio_model::Axis::Z,
        Tolerance::default(),
    )
    .expect("a tube");
    validate::validate(&body).expect("valid");
    assert_eq!(
        (body.face_count(), body.edges.len(), body.vertices.len()),
        (4, 4, 4),
        "two annuli, two cylinders, one circle per profile vertex"
    );
    // Pappus: V = 2π · (first moment of the profile's area about the axis).
    let volume = 2.0 * std::f64::consts::PI * 16.0;
    assert!(
        (mass::volume(&body) - volume).abs() < 1e-9,
        "{}",
        mass::volume(&body)
    );
    let area =
        2.0 * std::f64::consts::PI * (3.0 + 1.0) * 4.0 + 2.0 * std::f64::consts::PI * (9.0 - 1.0);
    assert!(
        (mass::area(&body) - area).abs() < 1e-9,
        "{}",
        mass::area(&body)
    );
}

#[test]
fn a_frustum_revolved_about_z_uses_its_cone_exactly() {
    // A slanted segment turns into a cone. Profile 1..2 on the floor, 1..3 on the ceiling,
    // 4 tall: an inner cylinder, two annuli and a conical outer wall.
    let profile = polygon(&[(1.0, 0.0), (2.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    let body = cadio_kernel::revolve(
        &profile,
        xz_profile_plane(),
        cadio_model::Axis::Z,
        Tolerance::default(),
    )
    .expect("a frustum");
    validate::validate(&body).expect("valid");
    assert_eq!(
        (body.face_count(), body.edges.len(), body.vertices.len()),
        (4, 4, 4)
    );
    assert!(
        body.surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cone { .. })),
        "the slanted segment is a cone"
    );
    // Pappus: the profile's area is 6 and its moment about z is 32/3.
    let volume = 2.0 * std::f64::consts::PI * (32.0 / 3.0);
    assert!(
        (mass::volume(&body) - volume).abs() < 1e-9,
        "{}",
        mass::volume(&body)
    );
    let area = std::f64::consts::PI * (4.0 - 1.0)          // floor annulus, r 1..2
        + std::f64::consts::PI * (9.0 - 1.0)               // ceiling annulus, r 1..3
        + 2.0 * std::f64::consts::PI * 1.0 * 4.0           // inner cylinder
        + std::f64::consts::PI * (2.0 + 3.0) * 17.0_f64.sqrt(); // the cone
    assert!(
        (mass::area(&body) - area).abs() < 1e-9,
        "{}",
        mass::area(&body)
    );
}

#[test]
fn an_l_profile_revolves_into_planes_and_cylinders() {
    let profile = polygon(&[
        (1.0, 0.0),
        (2.0, 0.0),
        (2.0, 1.0),
        (3.0, 1.0),
        (3.0, 3.0),
        (1.0, 3.0),
    ]);
    let body = cadio_kernel::revolve(
        &profile,
        xz_profile_plane(),
        cadio_model::Axis::Z,
        Tolerance::default(),
    )
    .expect("a stepped tube");
    validate::validate(&body).expect("valid");
    assert_eq!(
        (body.face_count(), body.edges.len(), body.vertices.len()),
        (6, 6, 6),
        "one face per segment, one circle per vertex"
    );
    assert!(
        !body
            .surfaces
            .iter()
            .any(|surface| matches!(surface, cadio_model::SurfaceDef::Cone { .. })),
        "an L has no slanted segment"
    );
    let volume = 2.0 * std::f64::consts::PI * 9.5;
    assert!((mass::volume(&body) - volume).abs() < 1e-9);
    let area = std::f64::consts::PI * (4.0 - 1.0)
        + 2.0 * std::f64::consts::PI * 2.0 * 1.0
        + std::f64::consts::PI * (9.0 - 4.0)
        + 2.0 * std::f64::consts::PI * 3.0 * 2.0
        + std::f64::consts::PI * (9.0 - 1.0)
        + 2.0 * std::f64::consts::PI * 1.0 * 3.0;
    assert!(
        (mass::area(&body) - area).abs() < 1e-9,
        "{}",
        mass::area(&body)
    );
}

#[test]
fn a_revolve_about_x_is_the_same_solid_as_about_z() {
    // The same tube drawn in the xy plane and turned about x: distances from the axis are
    // the profile's y, so it is the solid the xz case gives, turned.
    let profile = polygon(&[(0.0, 1.0), (4.0, 1.0), (4.0, 3.0), (0.0, 3.0)]);
    let body = cadio_kernel::revolve(
        &profile,
        Plane::xy(),
        cadio_model::Axis::X,
        Tolerance::default(),
    )
    .expect("a tube about x");
    validate::validate(&body).expect("valid");
    let volume = 2.0 * std::f64::consts::PI * 16.0;
    assert!(
        (mass::volume(&body) - volume).abs() < 1e-9,
        "{}",
        mass::volume(&body)
    );
    let area =
        2.0 * std::f64::consts::PI * (3.0 + 1.0) * 4.0 + 2.0 * std::f64::consts::PI * (9.0 - 1.0);
    assert!(
        (mass::area(&body) - area).abs() < 1e-9,
        "{}",
        mass::area(&body)
    );
}

#[test]
fn a_revolve_refuses_what_is_outside_its_closure() {
    let axis = cadio_model::Axis::Z;
    // An arc would sweep a torus.
    let rounded = Profile::slot(4.0, 1.0);
    let message = cadio_kernel::revolve(&rounded, xz_profile_plane(), axis, Tolerance::default())
        .expect_err("an arc sweeps a torus")
        .to_string();
    assert!(message.contains("torus"), "{message}");

    // A hole would be a cavity bounded by a torus.
    let hole = vec![
        Segment::Line {
            from: Point2::new(1.5, 1.5),
            to: Point2::new(1.5, 2.5),
        },
        Segment::Line {
            from: Point2::new(1.5, 2.5),
            to: Point2::new(2.5, 2.5),
        },
        Segment::Line {
            from: Point2::new(2.5, 2.5),
            to: Point2::new(2.5, 1.5),
        },
        Segment::Line {
            from: Point2::new(2.5, 1.5),
            to: Point2::new(1.5, 1.5),
        },
    ];
    let holed = polygon(&[(1.0, 0.0), (4.0, 0.0), (4.0, 4.0), (1.0, 4.0)]).with_holes(vec![hole]);
    let message = cadio_kernel::revolve(&holed, xz_profile_plane(), axis, Tolerance::default())
        .expect_err("a hole is outside the closure")
        .to_string();
    assert!(message.contains("hole"), "{message}");

    // A profile that touches the axis.
    let touching = polygon(&[(0.0, 1.0), (2.0, 1.0), (2.0, 3.0), (0.0, 3.0)]);
    let message = cadio_kernel::revolve(&touching, xz_profile_plane(), axis, Tolerance::default())
        .expect_err("touching the axis is refused")
        .to_string();
    assert!(message.contains("touches the axis"), "{message}");

    // A profile that crosses it.
    let crossing = polygon(&[(-1.0, 1.0), (1.0, 1.0), (1.0, 3.0), (-1.0, 3.0)]);
    let message = cadio_kernel::revolve(&crossing, xz_profile_plane(), axis, Tolerance::default())
        .expect_err("crossing the axis is refused")
        .to_string();
    assert!(message.contains("crosses the axis"), "{message}");

    // A plane that does not contain the axis.
    let off_plane = polygon(&[(0.0, 1.0), (4.0, 1.0), (4.0, 3.0), (0.0, 3.0)]);
    let message = cadio_kernel::revolve(&off_plane, Plane::xy(), axis, Tolerance::default())
        .expect_err("a plane without the axis is refused")
        .to_string();
    assert!(message.contains("must contain the axis"), "{message}");
}

#[test]
fn a_revolve_refuses_a_plane_parallel_to_the_axis_but_not_through_it() {
    // The auditor's case: a plane at x = 5 with the x axis. The axis is parallel to the
    // plane, but not in it, so a skew segment in that plane sweeps a hyperboloid rather
    // than a plane, cylinder or cone. Refusing it is the whole point of the closure.
    let offset = Plane::new(
        Point3::new(5.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
    );
    let profile = polygon(&[(0.0, 1.0), (4.0, 1.0), (4.0, 3.0), (0.0, 3.0)]);
    let message =
        cadio_kernel::revolve(&profile, offset, cadio_model::Axis::X, Tolerance::default())
            .expect_err("a plane that misses the axis has no analytic surfaces")
            .to_string();
    assert!(message.contains("must contain the axis"), "{message}");

    // A skew segment on that plane is the case that produced a bogus cone before the
    // check: it must not reach the builder at all.
    let skew = polygon(&[(0.0, 1.0), (4.0, 1.0), (6.0, 3.0), (1.0, 3.0)]);
    let message = cadio_kernel::revolve(&skew, offset, cadio_model::Axis::X, Tolerance::default())
        .expect_err("a skew segment on a plane that misses the axis is refused")
        .to_string();
    assert!(message.contains("must contain the axis"), "{message}");
}

/// The plane the polygon tests draw on: the world's (x, y).
fn xy_profile() -> Profile {
    Profile::rectangle(1.0, 1.0)
}

#[test]
fn two_boxes_combine_by_their_profiles_and_stay_exact() {
    use cadio_kernel::capability::BooleanOperation;
    // A 4 x 2 box and a 2 x 1 bar poking into its right side: the bar's edges cross the
    // box's, so nothing is shared and every answer can be checked on paper.
    let a = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let b = polygon(&[(3.0, 0.5), (5.0, 0.5), (5.0, 1.5), (3.0, 1.5)]);

    let subtracted =
        cadio_kernel::combine_profiles(&a, &b, BooleanOperation::Removal, Tolerance::default())
            .expect("a box with a bite out of it");
    assert!(subtracted.is_valid());
    assert!(
        (subtracted.area() - 7.0).abs() < 1e-9,
        "{}",
        subtracted.area()
    );
    assert_eq!(
        subtracted.segments().len(),
        8,
        "the box with a notch cut into its right side"
    );

    let union =
        cadio_kernel::combine_profiles(&a, &b, BooleanOperation::Union, Tolerance::default())
            .expect("the two boxes together");
    assert!(union.is_valid());
    assert!((union.area() - 9.0).abs() < 1e-9, "{}", union.area());
    assert_eq!(
        union.segments().len(),
        8,
        "the box with a bar sticking out of its right side"
    );

    let intersection = cadio_kernel::combine_profiles(
        &a,
        &b,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the overlap");
    assert!(intersection.is_valid());
    assert!(
        (intersection.area() - 1.0).abs() < 1e-9,
        "{}",
        intersection.area()
    );
    assert_eq!(
        intersection.segments().len(),
        4,
        "the overlap is a rectangle"
    );

    // All three are swept as well, so each result's faces and Euler characteristic are
    // checked, not only its outline's area: a combined outline that swept into a broken
    // body would pass an area assertion and fail here.
    for (name, profile, volume, faces) in [
        ("union", union, 90.0, 10),
        ("intersection", intersection, 10.0, 6),
    ] {
        let body = extrude(
            &profile,
            Limit::offset(5.0),
            Limit::offset(5.0),
            Tolerance::default(),
        )
        .expect("a combined outline sweeps");
        validate::validate(&body).expect("the combined body is valid");
        assert_eq!(body.face_count(), faces, "{name}: walls plus two caps");
        assert!(
            (mass::volume(&body) - volume).abs() < 1e-9,
            "{name}: {}",
            mass::volume(&body)
        );
    }
}

#[test]
fn a_combined_outline_sweeps_to_the_solid_the_volumes_predict() {
    use cadio_kernel::capability::BooleanOperation;
    // The same subtraction, swept: 7 units of area, ten deep.
    let a = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let b = polygon(&[(3.0, 0.5), (5.0, 0.5), (5.0, 1.5), (3.0, 1.5)]);
    let profile =
        cadio_kernel::combine_profiles(&a, &b, BooleanOperation::Removal, Tolerance::default())
            .expect("a bite");
    let body = extrude(
        &profile,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("the bitten box");
    validate::validate(&body).expect("valid");
    assert!(
        (mass::volume(&body) - 70.0).abs() < 1e-9,
        "{}",
        mass::volume(&body)
    );
    assert_eq!(body.face_count(), 10, "eight walls and two caps");
    let _ = xy_profile();
}

#[test]
fn combining_outlines_refuses_what_it_cannot_state() {
    use cadio_kernel::capability::BooleanOperation;
    // Two boxes sharing a whole edge: a tolerance would decide the answer.
    let left = polygon(&[(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]);
    let right = polygon(&[(2.0, 0.0), (4.0, 0.0), (4.0, 2.0), (2.0, 2.0)]);
    let message = cadio_kernel::combine_profiles(
        &left,
        &right,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("a shared edge is refused")
    .to_string();
    assert!(
        message.contains("share part of their boundary"),
        "{message}"
    );

    // An outline with an arc: it would need an arc-to-line intersection.
    let rounded = Profile::slot(6.0, 2.0);
    let boxed = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let message = cadio_kernel::combine_profiles(
        &rounded,
        &boxed,
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect_err("an arc is refused")
    .to_string();
    assert!(message.contains("arc in an outline"), "{message}");

    // Subtracting a region that covers the first leaves nothing.
    let big = polygon(&[(-1.0, -1.0), (9.0, -1.0), (9.0, 9.0), (-1.0, 9.0)]);
    let message = cadio_kernel::combine_profiles(
        &boxed,
        &big,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect_err("nothing left")
    .to_string();
    assert!(message.contains("leaves no region"), "{message}");
}

#[test]
fn an_operation_that_leaves_two_outlines_returns_two_pieces() {
    use cadio_kernel::capability::BooleanOperation;
    // A union of two boxes that do not touch: one arrangement, two regions.
    let left = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let right = polygon(&[(10.0, 0.0), (14.0, 0.0), (14.0, 2.0), (10.0, 2.0)]);
    let pieces =
        cadio_kernel::combine_pieces(&left, &right, BooleanOperation::Union, Tolerance::default())
            .expect("two separate regions");
    assert_eq!(pieces.len(), 2, "the union of two boxes that do not touch");
    for piece in &pieces {
        assert!(piece.is_valid(), "each piece is a region of its own");
        assert!((piece.area() - 8.0).abs() < 1e-9);
    }
    // `combine` refuses them, by name, because one profile cannot be two regions.
    let message = cadio_kernel::combine_profiles(
        &left,
        &right,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("one profile cannot be two regions")
    .to_string();
    assert!(
        message.contains("more than one separate outline"),
        "{message}"
    );

    // A bar cut clean through a plate leaves two islands, and the same rule applies.
    let plate = polygon(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
    let bar = polygon(&[(-1.0, 4.0), (11.0, 4.0), (11.0, 6.0), (-1.0, 6.0)]);
    let pieces = cadio_kernel::combine_pieces(
        &plate,
        &bar,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a plate cut in two");
    assert_eq!(pieces.len(), 2, "the cut leaves two islands");
    for piece in &pieces {
        assert!(piece.is_valid());
        assert!((piece.area() - 40.0).abs() < 1e-9, "{}", piece.area());
    }
}

#[test]
fn the_named_outline_operations_are_the_combine_with_their_operation() {
    // The capability names its three operations; these wrappers are that contract, not a
    // second implementation.
    let a = polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)]);
    let b = polygon(&[(3.0, 0.5), (5.0, 0.5), (5.0, 1.5), (3.0, 1.5)]);
    let tolerance = Tolerance::default();
    assert!(
        (cadio_kernel::union_profiles(&a, &b, tolerance)
            .expect("union")
            .area()
            - 9.0)
            .abs()
            < 1e-9
    );
    assert!(
        (cadio_kernel::subtract_profiles(&a, &b, tolerance)
            .expect("subtraction")
            .area()
            - 7.0)
            .abs()
            < 1e-9
    );
    assert!(
        (cadio_kernel::intersect_profiles(&a, &b, tolerance)
            .expect("intersection")
            .area()
            - 1.0)
            .abs()
            < 1e-9
    );
}
