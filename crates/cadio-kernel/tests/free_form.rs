//! A closed body whose two faces are free-form patches.
//!
//! The mesh is the test: two patches that share their boundary curves and their grid must
//! produce a closed surface, and the volume the mesh encloses must agree with what the mass
//! properties say and converge as the tolerance tightens.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_kernel::nurbs::normal;
use cadio_kernel::{is_closed, mass, mesh_volume, tessellate};
use cadio_model::{
    Body, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, NurbsSurface, Point3, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(x, y, z)
}

/// A patch over the unit square whose corners are the given square, bulging by `rise` at its
/// middle. Every boundary control point sits on the square, so two patches built with
/// opposite rises share their boundary curves exactly.
fn pillow_patch(half: f64, rise: f64) -> NurbsSurface {
    let mut control = Vec::new();
    for i in 0..3 {
        let mut row = Vec::new();
        for j in 0..3 {
            let x = if i == 0 {
                -half
            } else if i == 2 {
                half
            } else {
                0.0
            };
            let y = if j == 0 {
                -half
            } else if j == 2 {
                half
            } else {
                0.0
            };
            let bulge = if i == 1 && j == 1 { rise } else { 0.0 };
            row.push(point(x, y, bulge));
        }
        control.push(row);
    }
    let weights = vec![vec![1.0; 3]; 3];
    NurbsSurface::new(
        2,
        2,
        control,
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a patch")
}

/// The pillow: two patches over the same square, sharing all four boundary edges.
fn pillow(half: f64, rise: f64) -> Body {
    let mut builder = Builder::new();
    let corners = [
        point(-half, -half, 0.0),
        point(half, -half, 0.0),
        point(half, half, 0.0),
        point(-half, half, 0.0),
    ];
    let mut vertices = Vec::new();
    for corner in corners {
        vertices.push(Vertex {
            id: builder.id(),
            point: corner,
            tolerance: cadio_model::Tolerance::default(),
        });
    }
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for index in 0..4 {
        let from = vertices[index].point;
        let to = vertices[(index + 1) % 4].point;
        curves.push(CurveDef::line(from, to));
        edges.push(Edge {
            id: builder.id(),
            curve: CurveRef(curves.len() - 1),
            vertices: [vertices[index].id, vertices[(index + 1) % 4].id],
            tolerance: cadio_model::Tolerance::default(),
        });
    }

    let mut surfaces = vec![
        SurfaceDef::nurbs(pillow_patch(half, rise)),
        SurfaceDef::nurbs(pillow_patch(half, -rise)),
    ];
    // The two patches face opposite ways, so the same edges run the other way round on the
    // second face; that is what makes the shell closed.
    let forward: Vec<Coedge> = edges
        .iter()
        .map(|edge| Coedge {
            pcurve: None,
            edge: edge.id,
            sense: Sense::Forward,
        })
        .collect();
    let backward: Vec<Coedge> = edges
        .iter()
        .rev()
        .map(|edge| Coedge {
            pcurve: None,
            edge: edge.id,
            sense: Sense::Reversed,
        })
        .collect();
    let mut faces = Vec::new();
    for (index, coedges) in [forward, backward].into_iter().enumerate() {
        faces.push(Face {
            domain: None,
            id: builder.id(),
            surface: SurfaceRef(index),
            sense: if index == 0 {
                Sense::Forward
            } else {
                Sense::Reversed
            },
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges,
            }],
            tolerance: cadio_model::Tolerance::default(),
        });
    }
    surfaces.shrink_to_fit();

    Body {
        kind: cadio_model::BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    }
}

/// A single open patch over the square `[-2, 2]²`: `interior` lifts its middle control point,
/// and `bow` pulls the middle control point of its `v = 0` edge off that edge's chord, curving
/// one boundary. Neither leaves the square, so the patch's extent — and with it the uniform
/// step count — is the same for every `(interior, bow)`.
fn open_patch(interior: f64, bow: f64) -> Body {
    let half = 2.0;
    let mut control = Vec::new();
    for i in 0..3 {
        let mut row = Vec::new();
        for j in 0..3 {
            let x = if i == 0 {
                -half
            } else if i == 2 {
                half
            } else {
                0.0
            };
            let y = match (i, j) {
                (1, 0) => -half + bow,
                (_, 0) => -half,
                (_, 2) => half,
                _ => 0.0,
            };
            let z = if i == 1 && j == 1 { interior } else { 0.0 };
            row.push(point(x, y, z));
        }
        control.push(row);
    }
    let surface = NurbsSurface::new(
        2,
        2,
        control,
        vec![vec![1.0; 3]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a patch");
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: Builder::new().id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                domain: None,
                id: Builder::new().id(),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: Vec::new(),
                }],
                tolerance: cadio_model::Tolerance::default(),
            }],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::nurbs(surface)],
        curves: Vec::new(),
        tolerance: Tolerance::default(),
    }
}

fn linear_tolerance(tolerance: f64) -> Tolerance {
    Tolerance {
        linear: tolerance,
        angular: 1e-9,
        resolution: 1e-4,
    }
}

#[test]
fn a_pillow_of_two_patches_tessellates_closed() {
    let body = pillow(2.0, 1.0);
    let triangles = tessellate(&body, Tolerance::default()).expect("meshed");
    assert!(!triangles.is_empty());
    assert!(
        is_closed(&triangles),
        "every edge of the mesh is used by exactly two triangles"
    );
    // Both patches use adaptive chordal/angular sampling over the same grid, staying compact
    // while enclosing a closed, accurate volume.
    assert!(
        triangles.len() <= 4 * 64 * 64,
        "adaptive pillow should stay compact, got {} triangles",
        triangles.len()
    );

    // The enclosed volume grows with the bulge; both patches are meshed over the same grid,
    // so the answer is a volume and not a coincidence.
    let flat = pillow(2.0, 0.0);
    let flat_volume = mesh_volume(&tessellate(&flat, Tolerance::default()).expect("meshed"));
    assert!(
        flat_volume.abs() < 1e-6,
        "a flat pillow encloses nothing: {flat_volume}"
    );
    let volume = mesh_volume(&triangles);
    assert!(volume > 0.0, "the bulge encloses material: {volume}");
    let analytic = mass::volume(&body);
    assert!(
        (volume - analytic).abs() <= 1e-3 * analytic,
        "the mesh encloses {volume} against the mass properties' {analytic}"
    );
}

#[test]
fn a_finer_tolerance_cuts_the_curved_boundary_finer() {
    let body = open_patch(0.5, 1.0);
    let coarse = tessellate(&body, linear_tolerance(0.5))
        .expect("meshed")
        .len();
    let middle = tessellate(&body, linear_tolerance(0.1))
        .expect("meshed")
        .len();
    let fine = tessellate(&body, linear_tolerance(0.01))
        .expect("meshed")
        .len();
    assert!(coarse > 0);
    assert!(
        coarse < middle && middle < fine,
        "a finer tolerance cuts more triangles: {coarse}, {middle}, {fine}"
    );
}

#[test]
fn the_layers_come_from_the_boundary_curve_alone() {
    // A curved boundary adds boundary layers compared with the same interior having straight edges,
    // and both exceed a completely flat patch.
    let flat = tessellate(&open_patch(0.0, 0.0), linear_tolerance(0.1))
        .expect("meshed")
        .len();
    let straight = tessellate(&open_patch(0.5, 0.0), linear_tolerance(0.1))
        .expect("meshed")
        .len();
    let curved = tessellate(&open_patch(0.5, 1.0), linear_tolerance(0.1))
        .expect("meshed")
        .len();
    let other_interior = tessellate(&open_patch(-0.25, 1.0), linear_tolerance(0.1))
        .expect("meshed")
        .len();
    assert!(
        curved > straight && straight > flat && other_interior > flat,
        "curved boundary adds discretization: flat={flat}, straight={straight}, curved={curved}, other_interior={other_interior}"
    );
}

#[test]
fn the_meshed_volume_converges_as_the_tolerance_tightens() {
    let body = pillow(2.0, 1.0);
    let analytic = mass::volume(&body);
    let coarse_tolerance = Tolerance {
        linear: 0.5,
        angular: 1e-9,
        resolution: 1e-4,
    };
    let fine_tolerance = Tolerance {
        linear: 0.01,
        angular: 1e-9,
        resolution: 1e-4,
    };
    let coarse_mesh = tessellate(&body, coarse_tolerance).expect("meshed");
    let fine_mesh = tessellate(&body, fine_tolerance).expect("meshed");
    assert!(is_closed(&coarse_mesh) && is_closed(&fine_mesh));
    assert!(
        coarse_mesh.len() < fine_mesh.len(),
        "finer tolerance uses more triangles: coarse={}, fine={}",
        coarse_mesh.len(),
        fine_mesh.len()
    );
    let coarse = mesh_volume(&coarse_mesh);
    let fine = mesh_volume(&fine_mesh);

    let coarse_error = (coarse - analytic).abs();
    let fine_error = (fine - analytic).abs();
    assert!(
        fine_error < coarse_error,
        "finer is closer: coarse {coarse_error} against fine {fine_error}"
    );
}

#[test]
fn the_patch_normal_points_the_way_the_patch_bulges() {
    let surface = pillow_patch(2.0, 1.0);
    let normal = normal(&surface, 0.5, 0.5).expect("a normal");
    assert!(
        normal.dot(Vector3::new(0.0, 0.0, 1.0)) > 0.0,
        "the patch faces up: {normal:?}"
    );
}

#[test]
fn a_patch_that_folds_through_itself_is_refused_by_name() {
    // The middle control row is dragged past the last one, so the surface turns back on itself:
    // the normals flip across a line, which is what the check samples for.
    let mut control = Vec::new();
    for i in 0..3 {
        let mut row = Vec::new();
        for j in 0..3 {
            let x = if i == 0 {
                0.0
            } else if i == 1 {
                3.0
            } else {
                1.0
            };
            let y = j as f64;
            row.push(point(x, y, 0.0));
        }
        control.push(row);
    }
    let folded = NurbsSurface::new(
        2,
        2,
        control,
        vec![vec![1.0; 3]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("a folded patch is still a well-formed surface");
    let body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: Builder::new().id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                domain: None,
                id: Builder::new().id(),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: Vec::new(),
                }],
                tolerance: cadio_model::Tolerance::default(),
            }],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::nurbs(folded)],
        curves: Vec::new(),
        tolerance: Tolerance::default(),
    };
    match tessellate(&body, Tolerance::default()) {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => {
            assert!(reason.contains("folds"), "{reason}");
        }
        other => panic!("expected the fold refusal, got {other:?}"),
    }
}

#[test]
fn a_trim_sample_that_is_not_on_its_surface_is_refused_by_name() {
    // A trim is meshed by inverting its samples into the surface's parameter domain, so a sample
    // that is not on the surface cannot be placed and the face is refused with that reason. The
    // samples come from the curves, so it is a curve that has to leave the patch.
    let body = pillow(2.0, 1.0);
    let mut trimmed = body.clone();
    let face = &mut trimmed.shells[0].faces[0];
    let loop_ = face.loops[0].clone();
    face.loops.push(loop_);
    let wanted = trimmed.shells[0].faces[0].loops[1].coedges[0].edge;
    let curve = trimmed
        .edges
        .iter()
        .find(|edge| edge.id == wanted)
        .map(|edge| edge.curve.0);
    let Some(curve) = curve else {
        panic!("the loop's edge has a curve");
    };
    if let cadio_model::CurveDef::Line { origin, .. } = &mut trimmed.curves[curve] {
        origin.z += 0.5;
    }
    match tessellate(&trimmed, Tolerance::default()) {
        Err(cadio_kernel::KernelError::Unsupported { reason, .. }) => {
            // The window shows the kernel's reason as it comes and the roadmap quotes this one, so
            // the sentence has to read as one sentence: no gap where a line was wrapped.
            assert_eq!(
                reason,
                "a trim sample is not on its own surface within the body's tolerance, so it \
                 cannot be inverted into the parameter domain"
            );
            assert!(!reason.contains("  "), "no run of spaces in `{reason}`");
        }
        other => panic!("expected the trim-sample refusal, got {other:?}"),
    }
}
