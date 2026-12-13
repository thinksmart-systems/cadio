//! A bore through a ball, assembled from its own intersection: the topology comes from the curves.

use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::{Limit, extrude_on};
use cadio_kernel::{capability::BooleanOperation, fuse::general_fuse, validate::validate};
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Plane, Point3, Profile, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// A ball of two hemispheres over one seam.
fn ball(radius: f64) -> Body {
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves: Vec<CurveDef> = (0..4usize)
        .map(|step| CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: step as f64 * quarter,
            span: quarter,
        })
        .collect();
    let edges: Vec<Edge> = (0..4usize)
        .map(|step| Edge {
            id: id(20 + step as u64),
            curve: CurveRef(step),
            vertices: [id(10 + step as u64), id(10 + ((step + 1) % 4) as u64)],
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let vertices: Vec<Vertex> = (0..4usize)
        .map(|step| Vertex {
            id: id(10 + step as u64),
            point: Point3::new(
                radius * (step as f64 * quarter).cos(),
                radius * (step as f64 * quarter).sin(),
                0.0,
            ),
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let walk = |sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: (0..4)
            .map(|step| Coedge {
                pcurve: None,
                edge: id(20 + step as u64),
                sense,
            })
            .collect(),
    };
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: id(5),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    domain: None,
                    id: id(3),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Forward)],
                    tolerance: cadio_model::Tolerance::default(),
                },
                Face {
                    domain: None,
                    id: id(4),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Reversed)],
                    tolerance: cadio_model::Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius)],
        curves,
        tolerance: Tolerance::default(),
    }
}

/// The tool: a cylinder long enough to pass through the ball.
fn cylinder(radius: f64) -> Body {
    shifted_cylinder(radius, 0.)
}

fn shifted_cylinder(radius: f64, x: f64) -> Body {
    let plane = Plane::new(
        Point3::new(x, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(radius),
        plane,
        Limit::offset(6.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// `(4π/3)(R² − r²)^{3/2} = 36π = 113.0973` for `R = 5, r = 4`.
#[test]
fn a_bore_through_a_ball_is_assembled_from_its_own_circles() {
    let (radius, bore_radius): (f64, f64) = (5.0, 4.0);
    let body = general_fuse(
        &ball(radius),
        &cylinder(bore_radius),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("assembled")
    .body;
    validate(&body).unwrap();
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    let from_mesh = mesh_volume(&mesh);
    let from_faces = cadio_kernel::mass::volume(&body);
    let closed =
        4.0 / 3.0 * std::f64::consts::PI * (radius * radius - bore_radius * bore_radius).powf(1.5);
    eprintln!("assembled bore: mesh {from_mesh:.4}, faces {from_faces:.4}, closed {closed:.4}");
    assert!(is_closed(&mesh), "the assembled bore's mesh closes");
    assert!(
        (from_faces - closed).abs() < 1e-8,
        "the faces weigh {from_faces} against {closed}"
    );
    assert!(
        (from_mesh - closed).abs() <= closed * 3e-2,
        "the mesh weighs {from_mesh} against {closed}"
    );
}

#[test]
fn the_common_material_of_a_ball_and_a_drill_complements_the_bore() {
    use cadio_kernel::solid_boolean::combine_bodies;
    let kept = ball(5.);
    for radius in [2., 4.] {
        let tool = cylinder(radius);
        let ring = 4. * std::f64::consts::PI / 3. * (25. - radius * radius).powf(1.5);
        let expected = 4. * std::f64::consts::PI / 3. * 125. - ring;
        for (a, b) in [(&kept, &tool), (&tool, &kept)] {
            let result =
                combine_bodies(a, b, BooleanOperation::Intersection, Tolerance::default()).unwrap();
            validate(&result).unwrap();
            assert!((cadio_kernel::mass::volume(&result) - expected).abs() < 1e-8);
        }
    }
}

/// The general entry reaches it: `combine_bodies` with the curved kept body and a removal now returns
/// the assembled collar instead of refusing, and it weighs the same closed form.
#[test]
fn the_general_boolean_entry_assembles_a_curved_removal() {
    use cadio_kernel::solid_boolean::combine_bodies;

    let (radius, bore_radius): (f64, f64) = (5.0, 4.0);
    let body = combine_bodies(
        &ball(radius),
        &cylinder(bore_radius),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("the general entry assembles the curved removal");
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    let from_mesh = mesh_volume(&mesh);
    let from_faces = cadio_kernel::mass::volume(&body);
    let closed =
        4.0 / 3.0 * std::f64::consts::PI * (radius * radius - bore_radius * bore_radius).powf(1.5);
    eprintln!("combine_bodies: mesh {from_mesh:.4}, faces {from_faces:.4}, closed {closed:.4}");
    assert!(is_closed(&mesh), "the assembled body's mesh closes");
    assert!(
        (from_faces - closed).abs() < 1e-8,
        "the faces weigh {from_faces} against {closed}"
    );
    assert!(
        (from_mesh - closed).abs() <= closed * 3e-2,
        "the mesh weighs {from_mesh} against {closed}"
    );
}

/// A bore through a plate **carves** its top and bottom faces: each keeps its square boundary and gains the
/// bore's circle as an internal loop, and its area is the square's minus the disc's.
///
/// The flag is what makes this expressible: a loop says whether it is a hole, so a reader never has to guess
/// from the order the loops were built in — a convention that cannot tell this face from a band.
#[test]
fn a_bore_through_a_plate_marks_the_bore_as_a_hole() {
    use cadio_kernel::solid_boolean::combine_bodies;
    let plate = extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate");
    let carved = combine_bodies(
        &plate,
        &cylinder(3.0),
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("a plate less a cylinder through it");
    let holes: Vec<_> = carved
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter(|face| face.loops.iter().any(|loop_| loop_.internal))
        .collect();
    assert_eq!(holes.len(), 2, "the top and bottom faces are carved");
    for face in holes {
        assert_eq!(
            face.loops.iter().filter(|loop_| loop_.internal).count(),
            1,
            "one bore, one hole"
        );
        assert!(
            face.outer_loop().is_some_and(|loop_| !loop_.internal),
            "and the square is still its outer boundary"
        );
    }
}

/// The ids an assembled body mints continue its own numbering, and are the same on a second run.
#[test]
fn an_assembled_body_continues_the_numbering_and_runs_again_identically() {
    let kept = ball(5.0);
    let tool = cylinder(4.0);
    let held: Vec<u64> = kept
        .vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .chain(kept.edges.iter().map(|edge| edge.id.value()))
        .chain(
            kept.shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .map(|face| face.id.value()),
        )
        .collect();
    let collect = |body: &Body| {
        let mut all: Vec<u64> = body
            .vertices
            .iter()
            .map(|vertex| vertex.id.value())
            .chain(body.edges.iter().map(|edge| edge.id.value()))
            .chain(
                body.shells
                    .iter()
                    .flat_map(|shell| shell.faces.iter())
                    .map(|face| face.id.value()),
            )
            .collect();
        all.sort_unstable();
        all
    };
    let one = general_fuse(
        &kept,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("assembled")
    .body;
    let two = general_fuse(
        &kept,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("assembled again")
    .body;
    let (first, second) = (collect(&one), collect(&two));
    assert_eq!(first, second, "two runs agree on every identity");
    let distinct: std::collections::BTreeSet<u64> = first.iter().copied().collect();
    assert_eq!(distinct.len(), first.len(), "no id is held by two entities");
    // A minted id continues past what the body held: no jump to a reserved range that a later edit could
    // hand out twice.
    let highest_held = held.iter().copied().max().unwrap_or(0);
    let minted: Vec<u64> = first
        .iter()
        .copied()
        .filter(|id| !held.contains(id))
        .collect();
    assert!(!minted.is_empty(), "the bore mints entities");
    assert!(
        minted.iter().all(|id| *id > highest_held),
        "every new id stands past the body's own: {minted:?} against {highest_held}"
    );
}

#[test]
fn an_enclosed_tool_removes_a_void_with_both_caps() {
    // All points on the tool satisfy x² + y² + z² <= 3² + 6² < 7².
    let sphere = ball(7.);
    let tool = cylinder(3.);
    let result = cadio_kernel::solid_boolean::combine_bodies(
        &sphere,
        &tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .unwrap();
    validate(&result).unwrap();
    let expected = std::f64::consts::PI * (4. * 7_f64.powi(3) / 3. - 9. * 12.);
    assert!((cadio_kernel::mass::volume(&result) - expected).abs() < 1e-8);
}

#[test]
fn a_cap_box_crossing_the_sphere_does_not_imprint_either_body() {
    // Even the far side of the shifted disk clears the section at z = ±6.
    // Its bounding square, however, crosses that section at all four corners.
    let sphere = ball(7.);
    let tool = shifted_cylinder(3., 0.25);
    let ball_volume = std::f64::consts::PI * 4. * 7_f64.powi(3) / 3.;
    let tool_volume = std::f64::consts::PI * 9. * 12.;
    for (a, b) in [(&sphere, &tool), (&tool, &sphere)] {
        for (operation, expected) in [
            (BooleanOperation::Intersection, tool_volume),
            (BooleanOperation::Union, ball_volume),
        ] {
            let result = general_fuse(a, b, operation, Tolerance::default())
                .unwrap()
                .body;
            validate(&result).unwrap();
            assert!((cadio_kernel::mass::volume(&result) - expected).abs() < 1e-8);
        }
    }
}
