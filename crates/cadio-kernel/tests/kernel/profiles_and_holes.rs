use super::*;

mod a_cylinder_through_a_plate {
    use super::*;
    use crate::frustum::frustum;
    use cadio_kernel::{BooleanOperation, cut};
    use cadio_model::{Body, Turn};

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
            14,
            "twelve plate edges and two shared rims without an artificial seam"
        );
        assert_eq!(
            holed.vertices.len(),
            10,
            "eight corners and one vertex on each closed rim"
        );
        validate::validate(&holed).expect("the cut body is valid");
        let punctured = holed.shells[0]
            .faces
            .iter()
            .filter(|face| {
                matches!(
                    holed.surface(face.surface),
                    Some(cadio_model::SurfaceDef::Plane { .. })
                ) && face.loops.len() == 2
                    && face.loops.iter().filter(|l| l.internal).count() == 1
            })
            .count();
        assert_eq!(punctured, 2, "both caps carry the hole's rim");
        let wall = holed.shells[0]
            .faces
            .iter()
            .find(|f| {
                matches!(
                    holed.surface(f.surface),
                    Some(cadio_model::SurfaceDef::Cylinder { .. })
                )
            })
            .expect("one bore wall");
        assert_eq!(wall.loops.len(), 2);
        for rim in &wall.loops {
            assert_eq!(rim.coedges.len(), 1);
            let edge = holed.edge(rim.coedges[0].edge).unwrap();
            assert_eq!(edge.vertices[0], edge.vertices[1]);
            assert_eq!(holed.faces_of_edge(edge.id).len(), 2);
        }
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
    fn an_empty_target_reports_the_actual_topology_failure() {
        let mut target = tool_at(0., 0., 2., 7., 7.);
        target.shells.clear();
        let tool = tool_at(0., 0., 1., 7., 7.);
        assert_refused(&target, &tool, "a solid with no face bounds nothing");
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
    fn a_blind_tool_cuts_a_validated_pocket_with_exact_volume() {
        let (width, height, thickness, radius, depth) = (20.0, 10.0, 10.0, 2.0, 6.0);
        let expected_vol =
            width * height * thickness - std::f64::consts::PI * radius * radius * depth;
        // Removing a blind disc from one cap and adding an identical floor disc leaves planar area
        // unchanged; only the cylindrical wall 2π·r·depth is added.
        let expected_area = 2.0 * (width * height + (width + height) * thickness)
            + std::f64::consts::TAU * radius * depth;

        for (label, tool) in [
            ("bottom blind pocket", tool_at(0.0, 0.0, radius, 7.0, 1.0)),
            ("top blind pocket", tool_at(0.0, 0.0, radius, 1.0, 7.0)),
        ] {
            let pocket = cut(&plate(), &tool).unwrap_or_else(|e| panic!("{label}: {e}"));
            validate::validate(&pocket).unwrap_or_else(|e| panic!("{label}: {e:?}"));
            let mesh =
                cadio_kernel::tessellate::tessellate(&pocket, Tolerance::default()).expect("mesh");
            assert!(
                cadio_kernel::tessellate::is_closed(&mesh),
                "{label} mesh must close"
            );
            assert!(
                (mass::volume(&pocket) - expected_vol).abs() < 1e-9,
                "{label}: volume {} against {expected_vol}",
                mass::volume(&pocket)
            );
            assert!(
                (mass::area(&pocket) - expected_area).abs() < 1e-9,
                "{label}: area {} against {expected_area}",
                mass::area(&pocket)
            );
        }

        // Overlapping same-depth blind pockets from placed cylinders starting on a pristine plate.
        let placed_cyl = |x: f64| {
            cadio_kernel::extrude_on(
                &Profile::circle(radius),
                Plane::new(
                    Point3::new(x, 0.0, 0.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(1.0, 0.0, 0.0),
                ),
                Limit::offset(1.0),
                Limit::offset(7.0),
                Tolerance::default(),
            )
            .expect("placed cylindrical tool")
        };
        let first = cut(&plate(), &placed_cyl(-1.0)).expect("first pocket");
        let second = cut(&first, &placed_cyl(1.0)).expect("overlapping pocket");
        validate::validate(&second).expect("overlapping blind pockets validate");
        let mesh =
            cadio_kernel::tessellate::tessellate(&second, Tolerance::default()).expect("mesh");
        assert!(
            cadio_kernel::tessellate::is_closed(&mesh),
            "overlapping pockets mesh must close"
        );
        let lens = 8.0 * std::f64::consts::PI / 3.0 - 2.0 * 3.0_f64.sqrt();
        let expected_overlap =
            width * height * thickness - (2.0 * std::f64::consts::PI * 4.0 - lens) * depth;
        assert!(
            (mass::volume(&second) - expected_overlap).abs() < 1e-7,
            "overlapping pockets volume {} against {expected_overlap}",
            mass::volume(&second)
        );

        // Overlapping stepped-depth blind pockets via `tool_at` (depths 6 and 7).
        let stepped_first = cut(&plate(), &tool_at(-1.0, 0.0, radius, 1.0, 7.0)).expect("step 1");
        let stepped_second =
            cut(&stepped_first, &tool_at(1.0, 0.0, radius, 2.0, 7.0)).expect("step 2");
        validate::validate(&stepped_second).expect("stepped blind pockets validate");
        let stepped_mesh =
            cadio_kernel::tessellate::tessellate(&stepped_second, Tolerance::default())
                .expect("stepped mesh");
        assert!(cadio_kernel::tessellate::is_closed(&stepped_mesh));
        let expected_stepped = width * height * thickness
            - (std::f64::consts::PI * 4.0 * 6.0 + std::f64::consts::PI * 4.0 * 7.0 - lens * 6.0);
        assert!(
            (mass::volume(&stepped_second) - expected_stepped).abs() < 1e-7,
            "stepped pockets volume {} against {expected_stepped}",
            mass::volume(&stepped_second)
        );
    }

    #[test]
    fn flush_drill_ends_cut_only_the_material_between_the_caps() {
        let stock = plate();
        for (below, above, depth) in [
            (5., 5., 10.),
            (5., 7., 10.),
            (7., 5., 10.),
            (1., 5., 6.),
            (5., 1., 6.),
        ] {
            let tool = tool_at(1., 0., 2., below, above);
            let (body, journal) = cadio_kernel::boolean::cut_journalled(&stock, &tool).unwrap();
            validate::validate(&body).unwrap();
            let expected = 2000. - std::f64::consts::PI * 4. * depth;
            assert!((mass::volume(&body) - expected).abs() < 1e-8);
            let difference = cadio_kernel::fuse::general_fuse(
                &stock,
                &tool,
                BooleanOperation::Removal,
                Tolerance::for_scale(stock.extent().max(tool.extent())),
            )
            .unwrap();
            assert_eq!(body, difference.body);
            assert_eq!(journal.changes(), difference.journal.changes());
        }
    }

    #[test]
    fn touching_a_cap_without_removing_material_is_not_a_cut() {
        for z in [-8., 8.] {
            let tool = tool_at(1., 0., 2., 3., 3.).translated([0., 0., z]);
            assert_refused(
                &plate(),
                &tool,
                "the tool lies outside the stock material and removes nothing",
            );
        }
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
