//! A cylinder standing on a plate: a boss by union, a pocket by removal.
//!
//! The volumes are closed forms: a 20 x 20 x 4 plate is 1600, and a radius-5 cylinder standing
//! 3 above the plate's top face is 75π — added by a union, taken away by a pocket.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::PI;

use cadio_kernel::boolean::{combine_cylinder, cut};
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::mass::volume;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Body, Plane, Point3, Profile, SurfaceDef, Tolerance, Vector3};

const PLATE: f64 = 1600.0;
const SIXTY: f64 = 75.0 * PI;

/// A 20 x 20 x 4 plate, centred at the origin: z from -2 to 2.
fn plate() -> Body {
    extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::xy(),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

/// A radius-5 cylinder running from `z0` to `z1`.
fn cylinder(z0: f64, z1: f64) -> Body {
    let middle = (z0 + z1) / 2.0;
    let half = (z1 - z0) / 2.0;
    let plane = Plane::new(
        Point3::new(0.0, 0.0, middle),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(5.0),
        plane,
        Limit::offset(half),
        Limit::offset(half),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// A cylinder of `radius` about the vertical line through (`x`, `y`), running from `z0` to `z1`.
fn cylinder_at(x: f64, y: f64, radius: f64, z0: f64, z1: f64) -> Body {
    let middle = (z0 + z1) / 2.0;
    let half = (z1 - z0) / 2.0;
    let plane = Plane::new(
        Point3::new(x, y, middle),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(radius),
        plane,
        Limit::offset(half),
        Limit::offset(half),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// A radius-5 cylinder lying on its side, so its axis is not the plate's normal.
fn lying_cylinder() -> Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 4.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    extrude_on(
        &Profile::circle(5.0),
        plane,
        Limit::offset(6.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("a lying cylinder")
}

#[test]
fn a_boss_is_the_plate_plus_the_cylinder_standing_on_it() {
    let body = combine_cylinder(
        &plate(),
        &cylinder(0.0, 5.0),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    let measured = volume(&body);
    assert!(
        (measured - (PLATE + SIXTY)).abs() < 1e-9,
        "1600 + 75π, measured {measured}"
    );
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the boss's mesh closes");
    assert_eq!(body.face_count(), 8, "plate's six, with the top face holed");
}

#[test]
fn a_pocket_is_the_plate_less_the_cylinder_it_takes_out() {
    let body = combine_cylinder(
        &plate(),
        &cylinder(-1.0, 3.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a pocket");
    let measured = volume(&body);
    assert!(
        (measured - (PLATE - SIXTY)).abs() < 1e-9,
        "1600 - 75π, measured {measured}"
    );
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the pocket's mesh closes");
}

#[test]
fn a_through_hole_is_the_cut_closure_and_matches_its_closed_form() {
    // The cut closure is still the one that passes through: 4 thick, radius 5.
    let body = cut(&plate(), &cylinder(-3.0, 3.0)).expect("a hole");
    let measured = volume(&body);
    assert!(
        (measured - (PLATE - 100.0 * PI)).abs() < 1e-9,
        "1600 - 100π, measured {measured}"
    );
    assert!(is_closed(
        &tessellate(&body, Tolerance::default()).expect("a mesh")
    ));
}

#[test]
fn a_tool_that_passes_through_both_caps_is_the_through_hole_case() {
    // Both ends strictly outside the plate is the same boolean with a rim on each cap, and the
    // two paths have to agree to the last digit.
    let through = combine_cylinder(
        &plate(),
        &cylinder(-3.0, 3.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a through hole");
    let direct = cut(&plate(), &cylinder(-3.0, 3.0)).expect("the cut closure");
    assert!((volume(&through) - volume(&direct)).abs() < 1e-9);
    assert!((volume(&through) - (PLATE - 100.0 * PI)).abs() < 1e-9);
}

#[test]
fn an_oblique_axis_is_refused_by_name() {
    let error = combine_cylinder(
        &plate(),
        &lying_cylinder(),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("an oblique axis");
    assert!(
        error
            .to_string()
            .contains("not perpendicular to the plate's caps"),
        "{error}"
    );
}

#[test]
fn a_tool_end_in_a_cap_plane_is_refused_as_coincident() {
    let error = combine_cylinder(
        &plate(),
        &cylinder(-2.0, 3.0),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("an end in the bottom cap's plane");
    assert!(error.to_string().contains("coincident faces"), "{error}");
}

#[test]
fn a_cylinder_that_leaves_the_outline_is_refused_by_name() {
    let tool = {
        let plane = Plane::new(
            Point3::new(9.0, 0.0, 2.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        extrude_on(
            &Profile::circle(5.0),
            plane,
            Limit::offset(2.5),
            Limit::offset(2.5),
            Tolerance::default(),
        )
        .expect("a cylinder off centre")
    };
    let error = combine_cylinder(
        &plate(),
        &tool,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("it leaves the outline");
    assert!(
        error.to_string().contains("exit through a side wall"),
        "{error}"
    );
}

#[test]
fn a_cylinder_tangent_to_a_side_wall_is_refused_by_name() {
    // The plate spans x from -10 to 10, so a radius-5 cylinder centred at x = 5 touches it.
    let tool = {
        let plane = Plane::new(
            Point3::new(5.0, 0.0, 2.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        extrude_on(
            &Profile::circle(5.0),
            plane,
            Limit::offset(2.5),
            Limit::offset(2.5),
            Tolerance::default(),
        )
        .expect("a tangent cylinder")
    };
    let error = combine_cylinder(
        &plate(),
        &tool,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("it touches");
    assert!(
        error.to_string().contains("tangent to a side wall"),
        "{error}"
    );
}

#[test]
fn a_tool_that_is_not_a_cylinder_is_refused_by_name() {
    let box_tool = extrude_on(
        &Profile::rectangle(4.0, 4.0),
        Plane::new(
            Point3::new(0.0, 0.0, 2.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.5),
        Limit::offset(2.5),
        Tolerance::default(),
    )
    .expect("a box");
    let error = combine_cylinder(
        &plate(),
        &box_tool,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("a box is not a cylinder");
    assert!(
        error.to_string().contains("the tool must be a cylinder"),
        "{error}"
    );
}

#[test]
fn an_intersection_of_a_cylinder_and_a_plate_is_outside_this_closure() {
    let error = combine_cylinder(
        &plate(),
        &cylinder(0.0, 5.0),
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect_err("intersection");
    assert!(error.to_string().contains("union or removal"), "{error}");
}

#[test]
fn the_plate_is_kept_as_it_was_and_the_tool_is_read_not_rebuilt() {
    // The boss's wall is a cylinder about the tool's own axis: the face is one surface, and
    // its rim points sit at the tool's radius.
    let body = combine_cylinder(
        &plate(),
        &cylinder(0.0, 5.0),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    let walls: Vec<&SurfaceDef> = body
        .surfaces
        .iter()
        .filter(|surface| matches!(surface, SurfaceDef::Cylinder { .. }))
        .collect();
    assert_eq!(walls.len(), 1, "one cylindrical wall");
    match walls[0] {
        SurfaceDef::Cylinder { radius, .. } => assert!((radius - 5.0).abs() < 1e-12),
        other => panic!("{other:?}"),
    }
}

/// A conical tool is refused by name: its radius changes along the axis, so the disc the
/// operation would end at could not meet its wall.
#[test]
fn a_conical_tool_is_refused_by_name() {
    use cadio_kernel::revolve;
    // A cone shell: a slanted outer wall and a narrow bore, which is the closest a revolve
    // comes to a cone (it refuses a profile that touches its axis).
    let profile = {
        let points = [
            cadio_model::Point2::new(0.2, 0.0),
            cadio_model::Point2::new(2.0, 0.0),
            cadio_model::Point2::new(0.2, 4.0),
        ];
        Profile::polyline(&points).expect("a triangle")
    };
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let cone =
        revolve(&profile, plane, cadio_model::Axis::Z, Tolerance::default()).expect("a cone");
    let error = combine_cylinder(
        &plate(),
        &cone,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("a cone is not a cylinder");
    assert!(
        error.to_string().contains("conical"),
        "the refusal says why: {error}"
    );
}

/// A boss and a pocket on one plate: the second statement acts on the body the first left.
#[test]
fn a_boss_and_a_pocket_compose_on_one_plate() {
    let boss = cylinder_at(5.0, 0.0, 4.0, 0.0, 5.0);
    let pocket = cylinder_at(-5.0, 0.0, 3.0, -1.0, 3.0);
    let step = combine_cylinder(
        &plate(),
        &boss,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    let body = combine_cylinder(
        &step,
        &pocket,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a pocket beside the boss");
    // 1600 + π·16·3 for the boss above the plate, less π·9·3 for the pocket.
    let expect = PLATE + 48.0 * PI - 27.0 * PI;
    let measured = volume(&body);
    assert!(
        (measured - expect).abs() < 1e-9,
        "1600 + 21π, measured {measured}"
    );
    assert!(
        is_closed(&tessellate(&body, Tolerance::default()).expect("a mesh")),
        "the composed mesh closes"
    );
    assert_eq!(
        body.face_count(),
        10,
        "the plate's six, a wall and a disc for each of the two features"
    );
}

/// A boss and a hole through the same plate, which is what an enclosure's panel is.
#[test]
fn a_boss_and_a_through_hole_share_one_plate() {
    let boss = cylinder_at(5.0, 0.0, 4.0, 0.0, 5.0);
    let hole = cylinder_at(-5.0, 0.0, 3.0, -3.0, 3.0);
    let step = combine_cylinder(
        &plate(),
        &boss,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    let body = combine_cylinder(
        &step,
        &hole,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a hole through the same plate");
    let expect = PLATE + 48.0 * PI - 36.0 * PI;
    let measured = volume(&body);
    assert!(
        (measured - expect).abs() < 1e-9,
        "1600 + 12π, measured {measured}"
    );
    assert!(is_closed(
        &tessellate(&body, Tolerance::default()).expect("a mesh")
    ));
}

/// A third step: a pocket inside the boss's disc is a rim on a plane that is not a cap, which
/// this closure does not read.
#[test]
fn two_features_whose_circles_overlap_are_refused_by_name() {
    let boss = cylinder_at(0.0, 0.0, 4.0, 0.0, 5.0);
    let pocket = cylinder_at(2.0, 0.0, 3.0, -1.0, 3.0);
    let step = combine_cylinder(
        &plate(),
        &boss,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    let error = combine_cylinder(
        &step,
        &pocket,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect_err("their circles overlap");
    assert!(error.to_string().contains("overlap"), "{error}");
}

/// A cut that would leave two separate solids has to touch the side walls first, and that is
/// refused as tangent: this closure cannot return a body in two pieces because it never
/// reaches one.
#[test]
fn a_hole_that_would_split_the_plate_is_refused_as_tangent() {
    // The plate is 20 wide, so a radius-10 circle centred on it touches both walls.
    let tool = cylinder_at(0.0, 0.0, 10.0, -3.0, 3.0);
    let error = combine_cylinder(
        &plate(),
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect_err("it would split the plate");
    let words = error.to_string();
    assert!(
        words.contains("tangent") || words.contains("exit through a side wall"),
        "{words}"
    );
}

/// A free-form tool is refused by name: a sphere in this model is a B-spline patch, and the
/// closure builds a circular rim, not a patch's boundary.
#[test]
fn a_free_form_tool_is_refused_by_name() {
    let tool = {
        use cadio_model::{
            Body, Builder, Coedge, Edge, EntityId, Face, Loop, NurbsSurface, Point3, Sense, Shell,
            SurfaceDef, SurfaceRef, Vertex,
        };
        let mut builder = Builder::new();
        let control = vec![
            vec![
                Point3::new(-5.0, -5.0, 0.0),
                Point3::new(-5.0, 5.0, 0.0),
                Point3::new(-5.0, 15.0, 0.0),
            ],
            vec![
                Point3::new(5.0, -5.0, 3.0),
                Point3::new(5.0, 5.0, 3.0),
                Point3::new(5.0, 15.0, 3.0),
            ],
            vec![
                Point3::new(15.0, -5.0, 6.0),
                Point3::new(15.0, 5.0, 6.0),
                Point3::new(15.0, 15.0, 6.0),
            ],
        ];
        let surface = NurbsSurface {
            degree_u: 2,
            degree_v: 2,
            weights: control.iter().map(|row| vec![1.0; row.len()]).collect(),
            knots_u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            knots_v: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            control,
        };
        let corners = [
            Point3::new(-5.0, -5.0, 0.0),
            Point3::new(5.0, -5.0, 3.0),
            Point3::new(15.0, 15.0, 6.0),
            Point3::new(-5.0, 15.0, 0.0),
        ];
        let mut body = Body {
            kind: cadio_model::BodyKind::Solid,
            id: EntityId::new(1),
            sweep: None,
            shells: Vec::new(),
            edges: Vec::new(),
            vertices: Vec::new(),
            surfaces: vec![SurfaceDef::Nurbs(Box::new(surface))],
            curves: Vec::new(),
            tolerance: Tolerance::default(),
        };
        let mut loop_ = Loop {
            internal: false,
            split: None,
            coedges: Vec::new(),
        };
        for corner in corners {
            let edge = builder.id();
            let id = builder.id();
            body.vertices.push(Vertex {
                id,
                point: corner,
                tolerance: cadio_model::Tolerance::default(),
            });
            body.edges.push(Edge {
                id: edge,
                curve: cadio_model::CurveRef(0),
                vertices: [id, id],
                tolerance: cadio_model::Tolerance::default(),
            });
            loop_.coedges.push(Coedge {
                pcurve: None,
                edge,
                sense: Sense::Forward,
            });
        }
        let id = builder.id();
        body.shells.push(Shell {
            boundary: None,
            faces: vec![Face {
                domain: None,
                id,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![loop_],
                tolerance: cadio_model::Tolerance::default(),
            }],
        });
        body
    };
    let error = combine_cylinder(
        &plate(),
        &tool,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("a patch is not a cylinder");
    assert!(error.to_string().contains("must be a cylinder"), "{error}");
}

/// A circle that touches the outline at a corner touches two walls at once, and is refused as
/// tangent: a feature that reached the outline is the only way this closure could be asked for a
/// plate cut in two.
#[test]
fn a_circle_tangent_to_a_corner_is_refused_as_tangent() {
    // The plate spans ±10, so a radius-5 circle centred at (5, 5) touches x = 10 and y = 10.
    let tool = cylinder_at(5.0, 5.0, 5.0, -3.0, 3.0);
    let error = combine_cylinder(
        &plate(),
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect_err("it touches two walls at their corner");
    assert!(error.to_string().contains("tangent"), "{error}");
}

/// A target in more than one piece is refused by name rather than measured as a plate.
#[test]
fn a_target_of_two_shells_is_refused_by_name() {
    let mut target = plate();
    let apart = plate().translated([100.0, 0.0, 0.0]);
    target.shells.extend(apart.shells);
    let error = combine_cylinder(
        &target,
        &cylinder(0.0, 5.0),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect_err("two shells are not a plate");
    let words = error.to_string();
    assert!(
        words.contains("plate") || words.contains("separate solid"),
        "{words}"
    );
}

/// A pocket in the top of a boss: the rim is on the boss's own face, and the feature is an
/// ordinary one — a hole in the face it opens on.
#[test]
fn a_pocket_in_the_top_of_a_boss_is_one_feature() {
    let boss = combine_cylinder(
        &plate(),
        &cylinder(0.0, 5.0),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    // From the boss's top at 5 down to 3: two millimetres of the boss, radius 3.
    let pocket = combine_cylinder(
        &boss,
        &cylinder_at(0.0, 0.0, 3.0, 3.0, 6.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a pocket in the boss's top");
    // 1600 + π·25·3 for the boss, less π·9·2 for the pocket.
    let expect = PLATE + 75.0 * PI - 18.0 * PI;
    let measured = volume(&pocket);
    assert!(
        (measured - expect).abs() < 1e-9,
        "1600 + 57π, measured {measured}"
    );
    assert!(
        is_closed(&tessellate(&pocket, Tolerance::default()).expect("a mesh")),
        "the nested mesh closes"
    );
}

/// A pocket that starts in a boss's top and ends in the plate crosses the plate's own top face:
/// that face is a level of the run, so the pocket is one feature with two walls rather than two
/// features stacked, and its volume is the cylinder from its rim to its floor.
#[test]
fn a_pocket_that_crosses_the_plate_top_is_one_run() {
    let boss = combine_cylinder(
        &plate(),
        &cylinder_at(0.0, 0.0, 4.0, 0.0, 5.0),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    // From the boss's top at 5 down to 1: through the boss and into the plate.
    let body = combine_cylinder(
        &boss,
        &cylinder_at(0.0, 0.0, 3.0, 1.0, 6.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a pocket through the boss and into the plate");
    // 1600 + π·16·3 for the boss, less π·9·4 for the pocket.
    let expect = PLATE + 48.0 * PI - 36.0 * PI;
    let measured = volume(&body);
    assert!(
        (measured - expect).abs() < 1e-9,
        "1600 + 12π, measured {measured}"
    );
    assert!(is_closed(
        &tessellate(&body, Tolerance::default()).expect("a mesh")
    ));
}

/// A feature that opens on a face smaller than itself is refused by name: the rim has to fit
/// inside the face it opens on.
#[test]
fn a_feature_that_does_not_fit_the_face_it_opens_on_is_refused() {
    let boss = combine_cylinder(
        &plate(),
        &cylinder_at(0.0, 0.0, 3.0, 0.0, 5.0),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    // A radius-1 pocket centred on the boss's edge straddles it: its centre is outside the face
    // it would open on, and the rim is therefore not inside that face.
    let error = combine_cylinder(
        &boss,
        &cylinder_at(3.5, 0.0, 1.0, 3.0, 6.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect_err("the pocket is wider than the face it opens on");
    assert!(
        error.to_string().contains("no bigger than itself"),
        "{error}"
    );
}

/// A hole that opens on a boss's top and runs out of the plate's bottom passes both faces and
/// the plate's top between them: the run's levels are all three, and its volume is the cylinder
/// through the material it crosses.
#[test]
fn a_hole_through_a_boss_and_the_plate_is_one_run() {
    let boss = combine_cylinder(
        &plate(),
        &cylinder_at(0.0, 0.0, 4.0, 0.0, 5.0),
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("a boss");
    let body = combine_cylinder(
        &boss,
        &cylinder_at(0.0, 0.0, 3.0, -3.0, 6.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a hole through the boss and the plate");
    // 1600 + π·16·3 for the boss, less π·9·7 for the hole from the boss's top to the plate's
    // bottom.
    let expect = PLATE + 48.0 * PI - 63.0 * PI;
    let measured = volume(&body);
    assert!(
        (measured - expect).abs() < 1e-9,
        "1600 - 15π, measured {measured}"
    );
    assert!(is_closed(
        &tessellate(&body, Tolerance::default()).expect("a mesh")
    ));
}

/// A hole through a plate whose way is blocked by a pocket's void is refused by name: a feature
/// is material from the face it opens on to the face it ends at, and a pocket's floor has air
/// above it.
#[test]
fn a_feature_that_crosses_a_pocket_floor_is_refused() {
    let pocket = combine_cylinder(
        &plate(),
        &cylinder_at(0.0, 0.0, 6.0, 0.0, 3.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a blind pocket in the plate");
    // A hole from below the plate to above it would pass through the pocket's void between the
    // floor at 0 and the plate's top at 2.
    let error = combine_cylinder(
        &pocket,
        &cylinder_at(0.0, 0.0, 2.0, -3.0, 6.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect_err("the way is blocked by the pocket");
    assert!(error.to_string().contains("pocket's floor"), "{error}");
}

fn analytic_sphere_for_cut(centre: Point3, radius: f64) -> Body {
    use cadio_model::{
        Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Sense, Shell, SurfaceRef, Vertex,
    };
    let mut b = Builder::new();
    let v = b.id();
    let e = b.id();
    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell::default()],
        edges: vec![Edge {
            id: e,
            curve: CurveRef(0),
            vertices: [v, v],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v,
            point: Point3::new(centre.x + radius, centre.y, centre.z),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::Sphere { centre, radius }],
        curves: vec![CurveDef::Circle {
            centre,
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: 0.0,
            span: std::f64::consts::TAU,
        }],
        tolerance: Tolerance::default(),
    };
    for sense in [Sense::Forward, Sense::Reversed] {
        body.shells[0].faces.push(Face {
            id: b.id(),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge: e,
                    sense,
                }],
            }],
            domain: None,
            tolerance: Tolerance::default(),
        });
    }
    body
}

#[test]
fn generalized_cut_and_combine_cylinder_route_curved_solids_deterministically() {
    let tol = Tolerance::default();
    let sphere_a = analytic_sphere_for_cut(Point3::new(0.0, 0.0, 0.0), 1.0);
    let sphere_b = analytic_sphere_for_cut(Point3::new(1.0, 0.0, 0.0), 1.0);

    // 1. Generalized boolean::cut(sphere_a, sphere_b) -> bitten ball of volume 11π/12.
    let cut_a = cut(&sphere_a, &sphere_b).expect("cut sphere with sphere");
    let cut_b = cut(&sphere_a, &sphere_b).expect("cut sphere with sphere deterministically");
    cadio_kernel::validate::validate(&cut_a).expect("cut_a validates");
    let cut_mesh = tessellate(&cut_a, tol).expect("cut mesh");
    assert!(is_closed(&cut_mesh), "cut mesh closes");
    let expected_cut = 11.0 * PI / 12.0;
    assert!(
        (volume(&cut_a) - expected_cut).abs() < 1e-2,
        "cut volume {} != {}",
        volume(&cut_a),
        expected_cut
    );
    assert_eq!(cut_a.face_count(), cut_b.face_count());
    assert_eq!(volume(&cut_a).to_bits(), volume(&cut_b).to_bits());

    // 2. Generalized boolean::combine_cylinder on curved solids (sphere_a U sphere_b -> 9π/4).
    let combined_a = combine_cylinder(&sphere_a, &sphere_b, BooleanOperation::Union, tol)
        .expect("combine_cylinder on curved target");
    let combined_b = combine_cylinder(&sphere_a, &sphere_b, BooleanOperation::Union, tol)
        .expect("combine_cylinder deterministic");
    cadio_kernel::validate::validate(&combined_a).expect("combined_a validates");
    let combined_mesh = tessellate(&combined_a, tol).expect("combined mesh");
    assert!(is_closed(&combined_mesh), "combined mesh closes");
    let expected_combined = 9.0 * PI / 4.0;
    assert!(
        (volume(&combined_a) - expected_combined).abs() < 1e-4,
        "combined volume {} != {}",
        volume(&combined_a),
        expected_combined
    );
    assert_eq!(combined_a.face_count(), combined_b.face_count());
    assert_eq!(volume(&combined_a).to_bits(), volume(&combined_b).to_bits());

    // 3. Generalized boolean::cut on a Cylinder-containing non-plate target (holed plate \ cyl_2).
    let holed_plate =
        cut(&plate(), &cylinder_at(-5.0, 0.0, 2.0, -5.0, 5.0)).expect("first hole through plate");
    let cyl_2 = cylinder_at(5.0, 0.0, 2.0, -5.0, 5.0);
    let two_holes_a = cut(&holed_plate, &cyl_2).expect("cut second hole in holed plate");
    let two_holes_b = cut(&holed_plate, &cyl_2).expect("cut second hole deterministic");
    cadio_kernel::validate::validate(&two_holes_a).expect("two_holes_a validates");
    let two_holes_mesh = tessellate(&two_holes_a, tol).expect("two_holes mesh");
    assert!(is_closed(&two_holes_mesh), "two_holes mesh closes");
    let expected_two_holes = PLATE - 32.0 * PI;
    let two_holes_mesh_vol = cadio_kernel::tessellate::mesh_volume(&two_holes_mesh);
    assert!(
        (two_holes_mesh_vol - expected_two_holes).abs() < 1e-1,
        "two-hole plate mesh volume {} != {} (mass::volume={})",
        two_holes_mesh_vol,
        expected_two_holes,
        volume(&two_holes_a)
    );
    assert_eq!(two_holes_a.face_count(), two_holes_b.face_count());
    assert_eq!(
        volume(&two_holes_a).to_bits(),
        volume(&two_holes_b).to_bits()
    );
}

#[test]
fn the_feature_and_solid_commands_share_cellular_topology_after_each_cut() {
    let tolerance = Tolerance::default();
    let mut stock = plate();
    for (operation, tool, extra) in [
        (BooleanOperation::Union, cylinder(0., 5.), 75.),
        (
            BooleanOperation::Removal,
            cylinder_at(0., 0., 2., -3., 6.),
            47.,
        ),
        (
            BooleanOperation::Removal,
            cylinder_at(7., 0., 1., 1., 3.),
            46.,
        ),
    ] {
        let expected = cadio_kernel::fuse::general_fuse(&stock, &tool, operation, tolerance)
            .unwrap()
            .body;
        let feature = combine_cylinder(&stock, &tool, operation, tolerance).unwrap();
        let solid =
            cadio_kernel::solid_boolean::combine_bodies(&stock, &tool, operation, tolerance)
                .unwrap();
        assert_eq!(feature, expected);
        assert_eq!(solid, expected);
        assert!((volume(&solid) - (PLATE + extra * PI)).abs() < 1e-9);
        cadio_kernel::validate::validate(&solid).unwrap();
        assert!(is_closed(&tessellate(&solid, tolerance).unwrap()));
        stock = solid;
    }
}

#[test]
fn a_coaxial_cut_with_flush_caps_leaves_a_closed_tube() {
    let outer = cylinder_at(0., 0., 2., -7., 7.);
    let inner = cylinder_at(0., 0., 1., -7., 7.);
    let tube = cut(&outer, &inner).expect("a cylindrical target can be drilled");
    cadio_kernel::validate::validate(&tube).unwrap();
    assert!((volume(&tube) - 42. * PI).abs() < 1e-8);
    assert_eq!(tube.face_count(), 4);
    for face in tube.shells.iter().flat_map(|s| &s.faces) {
        match tube.surface(face.surface).unwrap() {
            SurfaceDef::Plane { .. } => {
                assert_eq!(face.loops.iter().filter(|rim| rim.internal).count(), 1)
            }
            SurfaceDef::Cylinder { radius, .. } => {
                assert_eq!(face.sense == cadio_model::Sense::Reversed, *radius == 1.)
            }
            other => panic!("unexpected tube boundary {other:?}"),
        }
    }
    assert!(is_closed(&tessellate(&tube, tube.tolerance).unwrap()));
}
