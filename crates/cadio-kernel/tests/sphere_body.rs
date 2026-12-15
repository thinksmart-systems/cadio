//! A ball as a body of two hemispheres, and what a bore through it shares with it.

use cadio_kernel::interference::interference;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Plane, Point3, Profile, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// The seam at `z = 0` on a circle of `radius`, drawn as four quarter arcs.
fn seam(radius: f64) -> (Vec<CurveDef>, Vec<Edge>, Vec<Vertex>) {
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves: Vec<_> = (0..4usize)
        .map(|step| CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: step as f64 * quarter,
            span: quarter,
        })
        .collect();
    let edges = (0..4usize)
        .map(|step| Edge {
            id: id(20 + step as u64),
            curve: CurveRef(step),
            vertices: [id(10 + step as u64), id(10 + ((step + 1) % 4) as u64)],
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let vertices = (0..4usize)
        .map(|step| Vertex {
            id: id(10 + step as u64),
            point: curves[step].point_at(0.),
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    (curves, edges, vertices)
}

/// Two outward hemispheres traverse the same segmented seam in opposite directions.
fn ball(radius: f64) -> Body {
    let (curves, edges, vertices) = seam(radius);
    let walk = |sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: (0..4)
            .map(|step| Coedge {
                pcurve: None,
                edge: id(20
                    + if sense == Sense::Forward {
                        step
                    } else {
                        3 - step
                    }),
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

/// A bore of `radius` through the ball, from `z = -height` to `z = +height`.
fn bore(bore_radius: f64, height: f64) -> Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(bore_radius),
        plane,
        Limit::offset(height),
        Limit::offset(height),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

/// Two hemispheres that share the seam's edges close on it, their **area** is `4 π r²`, and the ball
/// **weighs** `4/3 π r³` both from its mesh and from the integral over its faces.
///
/// Both halves face out of the ball, so both are `Forward`; the seam's edge is walked one way by each,
/// and that — not the sense — is what closes the shell. A `Reversed` southern cap looked right in the
/// winding and weighed nothing.
#[test]
fn a_ball_of_two_hemispheres_closes_on_its_seam() {
    let radius: f64 = 5.0;
    let body = ball(radius);
    cadio_kernel::validate::validate(&body).expect("the seam closes a valid solid");
    let mesh = tessellate(&body, Tolerance::default()).expect("a mesh");
    assert!(is_closed(&mesh), "the ball's mesh closes");
    let from_faces = cadio_kernel::mass::volume(&body);
    let sphere = 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3);
    assert!(
        (from_faces - sphere).abs() <= sphere * 1e-6,
        "the ball's faces weigh {from_faces} against {sphere}"
    );
    let meshed = cadio_kernel::tessellate::mesh_volume(&mesh);
    assert!(
        (meshed - sphere).abs() < sphere * 0.02,
        "{meshed} vs {sphere}"
    );
    let area: f64 = mesh
        .iter()
        .map(|t| {
            let ab = Vector3::from(t.b) - Vector3::from(t.a);
            let ac = Vector3::from(t.c) - Vector3::from(t.a);
            ab.cross(ac).length() * 0.5
        })
        .sum();
    let closed = 4.0 * std::f64::consts::PI * radius * radius;
    assert!(
        (area - closed).abs() <= closed * 2e-2,
        "the ball's mesh area is {area} against {closed}"
    );
}

/// A radius-4 bore through a radius-5 ball shares `π r² · 2√(R² − r²) = 96π` with it — the plug a
/// boolean would remove — measured on both meshes at the resolution the measurement states.
#[test]
fn a_bore_through_a_ball_shares_its_plugs_own_volume() {
    let (radius, bore_radius): (f64, f64) = (5.0, 4.0);
    let reach = (radius * radius - bore_radius * bore_radius).sqrt();
    let tool = bore(bore_radius, reach);
    let hit = interference(&ball(radius), &tool, Tolerance::default())
        .expect("the two meshes")
        .expect("they share the plug");
    let closed = std::f64::consts::PI * bore_radius * bore_radius * 2.0 * reach;
    eprintln!(
        "plug: {:.4} against {closed:.4} at resolution {:.4}",
        hit.overlap, hit.resolution
    );
    assert!(
        (hit.overlap - closed).abs() <= closed * 1e-2,
        "the plug reads {:.4} against {closed:.4} at {:.4}",
        hit.overlap,
        hit.resolution
    );
}

/// Two equal cylinders, perpendicular, their axes meeting: the Steinmetz solid, `16 r³ / 3`.
///
/// This is the same measurement the bore's plug gets, on a grid fine enough to earn a per-cent: the
/// default twenty-four a side is what the plug's 0.97 per cent was measured at, and a crossing needs
/// more.
#[test]
fn two_crossing_cylinders_share_the_steinmetz_solid() {
    use cadio_kernel::interference::interference_with;

    let radius: f64 = 5.0;
    let tolerance = Tolerance::default();
    let about_z = bore(radius, 6.0);
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
    );
    let about_x = extrude_on(
        &Profile::circle(radius),
        plane,
        Limit::offset(6.0),
        Limit::offset(6.0),
        tolerance,
    )
    .expect("a cylinder on its side");
    let hit = interference_with(&about_z, &about_x, tolerance, 96)
        .expect("both meshes")
        .expect("the axes meet");
    let closed = 16.0 / 3.0 * radius.powi(3);
    eprintln!(
        "Steinmetz: {:.4} against {closed:.4} at resolution {:.4}",
        hit.overlap, hit.resolution
    );
    assert!(
        (hit.overlap - closed).abs() <= closed * 1e-2,
        "the shared solid reads {:.4} against {closed:.4} at {:.4}",
        hit.overlap,
        hit.resolution
    );
}
