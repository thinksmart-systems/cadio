//! An elliptical prism: two caps and a swept wall, measured against `π·a·b·h`.
//!
//! Built here rather than read from a file so the geometry is unambiguous; the reader's `ELLIPSE` and
//! `SURFACE_OF_LINEAR_EXTRUSION` are pinned separately in `cadio-exchange/tests/swept_surface.rs`.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

const A: f64 = 3.0;
const B: f64 = 2.0;
const H: f64 = 10.0;

fn ellipse(z: f64, major: f64, minor: f64) -> CurveDef {
    CurveDef::Ellipse {
        centre: Point3::new(0.0, 0.0, z),
        normal: Vector3::new(0.0, 0.0, 1.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
        major,
        minor,
        start: 0.0,
        span: std::f64::consts::TAU,
    }
}

fn prism() -> Body {
    prism_with_axes(A, B)
}

fn prism_with_axes(a: f64, b: f64) -> Body {
    let cap = |id: u64, surface: usize, sense: Sense, edge: u64| Face {
        id: EntityId::new(id),
        surface: SurfaceRef(surface),
        sense,
        loops: vec![Loop {
            internal: false,
            coedges: vec![Coedge {
                pcurve: None,
                edge: EntityId::new(edge),
                sense: Sense::Forward,
            }],
            split: None,
        }],
        domain: None,
        tolerance: cadio_model::Tolerance::default(),
    };
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                cap(2, 0, Sense::Reversed, 20),
                cap(3, 1, Sense::Forward, 21),
                Face {
                    id: EntityId::new(4),
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        coedges: vec![
                            Coedge {
                                pcurve: None,
                                edge: EntityId::new(20),
                                sense: Sense::Reversed,
                            },
                            Coedge {
                                pcurve: None,
                                edge: EntityId::new(21),
                                sense: Sense::Forward,
                            },
                        ],
                        split: None,
                    }],
                    domain: None,
                    tolerance: cadio_model::Tolerance::default(),
                },
            ],
        }],
        edges: vec![
            Edge {
                id: EntityId::new(20),
                curve: CurveRef(0),
                vertices: [EntityId::new(10), EntityId::new(10)],
                tolerance: cadio_model::Tolerance::default(),
            },
            Edge {
                id: EntityId::new(21),
                curve: CurveRef(1),
                vertices: [EntityId::new(11), EntityId::new(11)],
                tolerance: cadio_model::Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: EntityId::new(10),
                point: Point3::new(a, 0.0, 0.0),
                tolerance: cadio_model::Tolerance::default(),
            },
            Vertex {
                id: EntityId::new(11),
                point: Point3::new(a, 0.0, H),
                tolerance: cadio_model::Tolerance::default(),
            },
        ],
        surfaces: vec![
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, 1.0),
            },
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, H),
                normal: Vector3::new(0.0, 0.0, 1.0),
            },
            SurfaceDef::Extrusion {
                generator: Box::new(ellipse(0.0, a, b)),
                direction: Vector3::new(0.0, 0.0, 1.0),
            },
        ],
        curves: vec![ellipse(0.0, a, b), ellipse(H, a, b)],
        tolerance: Tolerance::default(),
    }
}

/// Every rim of the prism states its run in its own face's plane: the caps' rims are the ellipse in the
/// cap's coordinates, and the wall's two rims are the generator's whole parameter at each height.
#[test]
fn an_elliptical_prism_states_a_pcurve_on_every_rim() {
    let mut body = prism();
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    let mut rims = 0;
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        let surface = body.surface(face.surface).expect("a surface");
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            let pcurve = coedge
                .pcurve
                .as_ref()
                .unwrap_or_else(|| panic!("edge {} states no pcurve", coedge.edge.value()));
            let edge = body.edge(coedge.edge).expect("an edge");
            let curve = body.curve(edge.curve).expect("a curve");
            assert!(
                cadio_kernel::pcurve::agrees(surface, curve, pcurve, edge.tolerance.linear()),
                "edge {}: {pcurve:?} is not its curve on the face's surface",
                edge.id.value()
            );
            rims += 1;
        }
    }
    assert_eq!(rims, 4, "two caps and two wall rims");
}

#[test]
fn an_elliptical_prism_meshes_closed_and_weighs_pi_a_b_h() {
    let body = prism();
    let triangles = tessellate(&body, Tolerance::default()).expect("a prism meshes");
    assert!(
        is_closed(&triangles),
        "the cap's ring and the wall's chords are the same points, so the mesh closes"
    );
    let closed_form = std::f64::consts::PI * A * B * H;
    let mesh = mesh_volume(&triangles);
    assert!(
        (mesh - closed_form).abs() / closed_form < 0.02,
        "the mesh is {mesh} against {closed_form}"
    );
}

#[test]
fn an_elliptical_prism_answers_its_closed_form_inertia() {
    // A sweep whose section is an ellipse has a second moment anyone can write down: about the sweep axis
    // `m (a² + b²) / 4`, about a section axis `m (3b² + h²) / 12` (and its mirror with `a`). The mesh it used to be
    // measured through carried the chord error; this is the formula, and it is exact to rounding.
    let body = prism();
    let centre = mass::centroid(&body).expect("a prism has a centroid");
    assert!(
        centre.distance(Point3::new(0.0, 0.0, H / 2.0)) <= 1e-12,
        "an elliptical prism is centred on its own axis, halfway along it: {centre:?}"
    );
    let inertia = mass::inertia(&body).expect("a prism has an inertia tensor");
    let mass = std::f64::consts::PI * A * B * H;
    let axial = mass * (A * A + B * B) / 4.0;
    let about_a = mass * (3.0 * B * B + H * H) / 12.0;
    let about_b = mass * (3.0 * A * A + H * H) / 12.0;
    // The section's major axis is along x, so the tensor's `x` entry is the moment about the `a` axis and its `y`
    // entry the moment about the `b` axis.
    let worst = [
        (inertia[2][2] - axial).abs() / axial,
        (inertia[0][0] - about_a).abs() / about_a,
        (inertia[1][1] - about_b).abs() / about_b,
    ]
    .into_iter()
    .fold(0.0f64, f64::max);
    println!("elliptical prism inertia off the closed form by {worst:e} relative");
    assert!(
        worst < 1e-9,
        "the closed form is exact to rounding: it is {worst:e} off"
    );
}

#[test]
fn eccentric_sweep_measures_the_whole_wall() {
    // P = 4a E(1 - b²/a²), with E the complete elliptic integral (parameter form).
    for (a, b, perimeter) in [(10., 1., 40.63974180100896), (100., 1., 400.1098329722652)] {
        let body = prism_with_axes(a, b);
        let caps = 2. * std::f64::consts::PI * a * b;
        let area = mass::try_area(&body).unwrap_or_else(|e| panic!("{a}:{b} {e:?}"));
        let measured = (area - caps) / H;
        assert!(
            (measured - perimeter).abs() < 1e-9,
            "{a}:{b} rim {measured}"
        );
        let volume = mass::try_volume(&body).expect("elliptical prism");
        assert!(
            (volume - caps * H / 2.).abs() < 1e-9,
            "{a}:{b} volume {volume}"
        );
    }
}

#[test]
fn a_swept_rim_inverts_on_both_sides_of_the_seam_and_turns() {
    use cadio_kernel::surface_eval::SurfaceEval;
    let body = prism_with_axes(100., 1.);
    let wall = &body.surfaces[2];
    for k in 0..=4096 {
        let t = k as f64 / 4096.;
        let p = wall.eval(t, H).point;
        let hit = wall.closest_point(p, None, 1e-9).unwrap();
        assert!(
            hit.distance < 1e-9,
            "u={t}, got {} at {}",
            hit.distance,
            hit.u
        );
    }
}
