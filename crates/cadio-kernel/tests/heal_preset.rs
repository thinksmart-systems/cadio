//! Falsifiable tests for industrial-preset B-Rep topology healing (`heal.rs`).

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::heal::{HealOptions, heal_body};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, NurbsSurface, PCurve,
    Point2, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, TopologyChange,
    Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

#[test]
fn heal_options_defaults_and_industrial_preset() {
    let def = HealOptions::default();
    assert!(!def.collapse_sliver_faces);
    assert_eq!(def.sliver_aspect_ratio, 50.0);
    assert!(!def.split_self_intersecting_loops);
    assert!(!def.canonicalize_surfaces);

    let ind = HealOptions::industrial();
    assert!(ind.collapse_sliver_faces);
    assert!(ind.split_self_intersecting_loops);
    assert!(ind.canonicalize_surfaces);
    assert_eq!(ind.sew_tolerance, 5e-2);
}

#[test]
fn four_edge_sliver_face_collapses_into_watertight_solid() {
    // Take a valid 20x10x10 box and split one edge into a 4-edge sliver face of width 1e-4
    // between two faces, then verify `HealOptions::industrial()` collapses it and `validate` passes.
    let mut box_b = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");

    // Pick the first edge on face 0 and replace its use on face 0's neighbour with a shifted edge
    // connected by two tiny 1e-4 end edges, forming a 4-edge sliver face.
    let target_edge_id = box_b.shells[0].faces[0].loops[0].coedges[0].edge;
    let target_edge = box_b.edge(target_edge_id).expect("edge").clone();
    let v0 = box_b.vertex(target_edge.vertices[0]).expect("v0").point;
    let v1 = box_b.vertex(target_edge.vertices[1]).expect("v1").point;
    let dir = (v1 - v0).normalized().expect("dir");
    let len = v0.distance(v1);

    // Offset 1e-4 inside face 0's plane, perpendicular to the edge.
    let f0_normal = match box_b.surface(box_b.shells[0].faces[0].surface) {
        Some(SurfaceDef::Plane { normal, .. }) => *normal,
        _ => Vector3::new(0.0, 0.0, 1.0),
    };
    let perp = f0_normal.cross(dir).normalized().expect("perp");
    let w = 1e-4;
    let p0_new = v0 + perp * w;
    let p1_new = v1 + perp * w;

    let tol = box_b.tolerance;
    let max_id = 10_000u64;
    let v0_new_id = id(max_id + 1);
    let v1_new_id = id(max_id + 2);
    box_b.vertices.push(Vertex {
        id: v0_new_id,
        point: p0_new,
        tolerance: tol,
    });
    box_b.vertices.push(Vertex {
        id: v1_new_id,
        point: p1_new,
        tolerance: tol,
    });

    let c_long = CurveRef(box_b.curves.len());
    box_b.curves.push(CurveDef::Line {
        origin: p0_new,
        direction: dir,
        length: len,
    });
    let c_short0 = CurveRef(box_b.curves.len());
    box_b.curves.push(CurveDef::Line {
        origin: v0,
        direction: perp,
        length: w,
    });
    let c_short1 = CurveRef(box_b.curves.len());
    box_b.curves.push(CurveDef::Line {
        origin: v1,
        direction: perp,
        length: w,
    });

    let e_long = id(max_id + 3);
    let e_short0 = id(max_id + 4);
    let e_short1 = id(max_id + 5);
    box_b.edges.push(Edge {
        id: e_long,
        curve: c_long,
        vertices: [v0_new_id, v1_new_id],
        tolerance: tol,
    });
    box_b.edges.push(Edge {
        id: e_short0,
        curve: c_short0,
        vertices: [target_edge.vertices[0], v0_new_id],
        tolerance: tol,
    });
    box_b.edges.push(Edge {
        id: e_short1,
        curve: c_short1,
        vertices: [target_edge.vertices[1], v1_new_id],
        tolerance: tol,
    });

    // Re-point face 0's coedge from target_edge to e_long (with short edges on its ends).
    let f0_sense = box_b.shells[0].faces[0].loops[0].coedges[0].sense;
    // Build sliver loop: target_edge (same sense as f0 originally had, since f0 moved to e_long),
    // then opposite to f0 along e_short1, e_long, e_short0.
    let sliver_coedges = match f0_sense {
        Sense::Forward => vec![
            Coedge {
                edge: target_edge_id,
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: e_short1,
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: e_long,
                sense: Sense::Reversed,
                pcurve: None,
            },
            Coedge {
                edge: e_short0,
                sense: Sense::Reversed,
                pcurve: None,
            },
        ],
        Sense::Reversed => vec![
            Coedge {
                edge: target_edge_id,
                sense: Sense::Reversed,
                pcurve: None,
            },
            Coedge {
                edge: e_short0,
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: e_long,
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: e_short1,
                sense: Sense::Reversed,
                pcurve: None,
            },
        ],
    };

    // Update face 0 to use e_long instead of target_edge_id (keeping its loop closed via short edges).
    let mut new_f0_coedges = Vec::new();
    for c in &box_b.shells[0].faces[0].loops[0].coedges {
        if c.edge == target_edge_id {
            match c.sense {
                Sense::Forward => {
                    new_f0_coedges.push(Coedge {
                        edge: e_short0,
                        sense: Sense::Forward,
                        pcurve: None,
                    });
                    new_f0_coedges.push(Coedge {
                        edge: e_long,
                        sense: Sense::Forward,
                        pcurve: None,
                    });
                    new_f0_coedges.push(Coedge {
                        edge: e_short1,
                        sense: Sense::Reversed,
                        pcurve: None,
                    });
                }
                Sense::Reversed => {
                    new_f0_coedges.push(Coedge {
                        edge: e_short1,
                        sense: Sense::Forward,
                        pcurve: None,
                    });
                    new_f0_coedges.push(Coedge {
                        edge: e_long,
                        sense: Sense::Reversed,
                        pcurve: None,
                    });
                    new_f0_coedges.push(Coedge {
                        edge: e_short0,
                        sense: Sense::Reversed,
                        pcurve: None,
                    });
                }
            }
        } else {
            new_f0_coedges.push(c.clone());
        }
    }
    box_b.shells[0].faces[0].loops[0].coedges = new_f0_coedges;

    let sliver_surf = SurfaceRef(box_b.surfaces.len());
    box_b.surfaces.push(SurfaceDef::Plane {
        origin: v0,
        normal: dir.cross(perp).normalized().expect("n"),
    });
    let sliver_face_id = id(max_id + 6);
    box_b.shells[0].faces.push(Face {
        id: sliver_face_id,
        surface: sliver_surf,
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: sliver_coedges,
            split: None,
            internal: false,
        }],
        domain: None,
        tolerance: tol,
    });

    validate(&box_b).expect("input with sliver must be valid before heal");

    // Under default options, sliver face is NOT removed.
    let (untouched, rep_def) = heal_body(&box_b, HealOptions::default()).expect("default heal");
    assert_eq!(rep_def.sliver_faces_removed, 0);
    assert_eq!(untouched.shells[0].faces.len(), 7);

    // Under industrial options, sliver face IS removed and the body validates as a watertight solid.
    let (healed, report) = heal_body(&box_b, HealOptions::industrial()).expect("industrial heal");
    assert_eq!(report.sliver_faces_removed, 1);
    assert_eq!(healed.shells[0].faces.len(), 6);
    assert!(
        report
            .journal
            .changes()
            .iter()
            .any(|c| matches!(c, TopologyChange::Deleted { id } if *id == sliver_face_id)),
        "journal should record deleted sliver face"
    );
    validate(&healed).expect("healed solid must be watertight and valid");
}

#[test]
fn two_edge_lens_sliver_face_collapses_cleanly() {
    let tol = Tolerance::default();
    let v0 = id(10);
    let v1 = id(11);
    let e0 = id(20);
    let e1 = id(21);
    let f_sliver = id(30);

    // 2-edge lens of length 10.0 and width 0.05 (aspect ratio 200 > 50).
    let body = Body {
        id: id(1),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices: vec![
            Vertex {
                id: v0,
                point: Point3::new(0.0, 0.0, 0.0),
                tolerance: tol,
            },
            Vertex {
                id: v1,
                point: Point3::new(10.0, 0.0, 0.0),
                tolerance: tol,
            },
        ],
        edges: vec![
            Edge {
                id: e0,
                curve: CurveRef(0),
                vertices: [v0, v1],
                tolerance: tol,
            },
            Edge {
                id: e1,
                curve: CurveRef(1),
                vertices: [v0, v1],
                tolerance: tol,
            },
        ],
        curves: vec![
            CurveDef::Line {
                origin: Point3::new(0.0, 0.0, 0.0),
                direction: Vector3::new(1.0, 0.0, 0.0),
                length: 10.0,
            },
            CurveDef::Nurbs(
                cadio_model::NurbsCurve::new(
                    2,
                    vec![
                        Point3::new(0.0, 0.0, 0.0),
                        Point3::new(5.0, 0.05, 0.0),
                        Point3::new(10.0, 0.0, 0.0),
                    ],
                    vec![1.0, 1.0, 1.0],
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                )
                .expect("nurbs"),
            ),
        ],
        surfaces: vec![SurfaceDef::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: f_sliver,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: e0,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e1,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };

    let (healed, report) = heal_body(&body, HealOptions::industrial()).expect("heal");
    assert_eq!(report.sliver_faces_removed, 1);
    assert!(healed.shells.is_empty());
}

#[test]
fn degenerate_zero_length_edge_and_pole_loop_are_dropped() {
    let mut body = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");

    // Add a degenerate zero-length closed pole edge and pole loop on face 0.
    let v_pole = id(9001);
    let e_pole = id(9002);
    let c_pole = CurveRef(body.curves.len());
    body.vertices.push(Vertex {
        id: v_pole,
        point: Point3::new(0.0, 0.0, 5.0),
        tolerance: Tolerance::default(),
    });
    body.curves.push(CurveDef::Line {
        origin: Point3::new(0.0, 0.0, 5.0),
        direction: Vector3::new(1.0, 0.0, 0.0),
        length: 0.0,
    });
    body.edges.push(Edge {
        id: e_pole,
        curve: c_pole,
        vertices: [v_pole, v_pole],
        tolerance: Tolerance::default(),
    });
    body.shells[0].faces[0].loops.push(Loop {
        coedges: vec![Coedge {
            edge: e_pole,
            sense: Sense::Forward,
            pcurve: None,
        }],
        split: None,
        internal: true,
    });

    let (healed, report) = heal_body(&body, HealOptions::default()).expect("heal");
    assert!(report.collapsed_micro_edges >= 1);
    assert_eq!(healed.shells[0].faces[0].loops.len(), 1);
    validate(&healed).expect("pole loop dropped cleanly");
}

#[test]
fn figure_eight_crossing_loop_splits_into_simple_loops() {
    let tol = Tolerance::default();
    // Bowtie loop on z=0 plane: (0,0)->(10,0)->(0,10)->(10,10)->(0,0) crossing at (5,5).
    let pts = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(10.0, 0.0, 0.0),
        Point3::new(0.0, 10.0, 0.0),
        Point3::new(10.0, 10.0, 0.0),
    ];
    let vertices: Vec<Vertex> = pts
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: id(10 + i as u64),
            point: p,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut coedges = Vec::new();
    for i in 0..4 {
        let a = pts[i];
        let b = pts[(i + 1) % 4];
        let dir = (b - a).normalized().expect("dir");
        let len = a.distance(b);
        curves.push(CurveDef::Line {
            origin: a,
            direction: dir,
            length: len,
        });
        let eid = id(20 + i as u64);
        edges.push(Edge {
            id: eid,
            curve: CurveRef(i),
            vertices: [id(10 + i as u64), id(10 + ((i + 1) % 4) as u64)],
            tolerance: tol,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: None,
        });
    }

    let body = Body {
        id: id(1),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices,
        edges,
        curves,
        surfaces: vec![SurfaceDef::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(30),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges,
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };

    let (healed, report) = heal_body(
        &body,
        HealOptions {
            split_self_intersecting_loops: true,
            ..HealOptions::default()
        },
    )
    .expect("heal");

    assert_eq!(healed.shells[0].faces[0].loops.len(), 2);
    assert!(
        healed.shells[0].faces[0].loops.iter().all(|l| !l.internal),
        "disjoint exterior bowtie lobes must not be marked internal"
    );
    assert!(
        report
            .journal
            .changes()
            .iter()
            .any(|c| matches!(c, TopologyChange::Split { .. })),
        "journal should record split crossing edges"
    );
    validate(&healed).expect("split loops must validate");
}

#[test]
fn pinched_inner_hole_figure_eight_splits_into_outer_and_inner_loop() {
    let tol = Tolerance::default();
    // Outer square (0,0)->(20,0)->(20,20)->(0,20)->(0,0) pinched at (0,0) with an inner
    // triangle (0,0)->(5,10)->(10,5)->(0,0) nested inside it.
    let pts = [
        Point3::new(0.0, 0.0, 0.0),   // v0 (pinch)
        Point3::new(20.0, 0.0, 0.0),  // v1
        Point3::new(20.0, 20.0, 0.0), // v2
        Point3::new(0.0, 20.0, 0.0),  // v3
        Point3::new(5.0, 10.0, 0.0),  // v4
        Point3::new(10.0, 5.0, 0.0),  // v5
    ];
    let vertices: Vec<Vertex> = pts
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: id(10 + i as u64),
            point: p,
            tolerance: tol,
        })
        .collect();
    let pairs = [(0, 1), (1, 2), (2, 3), (3, 0), (0, 4), (4, 5), (5, 0)];
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut coedges = Vec::new();
    for (idx, &(a, b)) in pairs.iter().enumerate() {
        let pa = pts[a];
        let pb = pts[b];
        curves.push(CurveDef::Line {
            origin: pa,
            direction: (pb - pa).normalized().expect("dir"),
            length: pa.distance(pb),
        });
        let eid = id(20 + idx as u64);
        edges.push(Edge {
            id: eid,
            curve: CurveRef(idx),
            vertices: [id(10 + a as u64), id(10 + b as u64)],
            tolerance: tol,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: None,
        });
    }

    let body = Body {
        id: id(1),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices,
        edges,
        curves,
        surfaces: vec![SurfaceDef::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(30),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges,
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };

    let (healed, _report) = heal_body(
        &body,
        HealOptions {
            split_self_intersecting_loops: true,
            ..HealOptions::default()
        },
    )
    .expect("heal");

    let loops = &healed.shells[0].faces[0].loops;
    assert_eq!(loops.len(), 2);
    assert_eq!(loops.iter().filter(|l| !l.internal).count(), 1);
    assert_eq!(loops.iter().filter(|l| l.internal).count(), 1);
    validate(&healed).expect("pinched inner hole split must validate");
}

#[test]
fn drifted_nurbs_torus_and_offset_pcurves_reconstruct_cleanly() {
    let tol = Tolerance::default();
    // 1) Planar-ish NURBS surface with a curved rim and a wrong/corrupt pcurve.
    let nurbs_surf = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 10.0, 0.0)],
            vec![Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 10.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("nurbs");

    let wrong_pcurve = PCurve::Line2 {
        from: Point2::new(99.0, 99.0),
        to: Point2::new(99.0, 98.0),
    };

    // Build a 1-face sheet on NURBS with a circle arc or line edge and corrupt pcurve.
    let p0 = Point3::new(2.0, 2.0, 0.0);
    let p1 = Point3::new(8.0, 2.0, 0.0);
    let p2 = Point3::new(8.0, 8.0, 0.0);
    let p3 = Point3::new(2.0, 8.0, 0.0);
    let pts = [p0, p1, p2, p3];
    let vertices: Vec<Vertex> = pts
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: id(10 + i as u64),
            point: p,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut coedges = Vec::new();
    for i in 0..4 {
        let a = pts[i];
        let b = pts[(i + 1) % 4];
        curves.push(CurveDef::Line {
            origin: a,
            direction: (b - a).normalized().expect("dir"),
            length: a.distance(b),
        });
        let eid = id(20 + i as u64);
        edges.push(Edge {
            id: eid,
            curve: CurveRef(i),
            vertices: [id(10 + i as u64), id(10 + ((i + 1) % 4) as u64)],
            tolerance: tol,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: if i == 0 {
                Some(wrong_pcurve.clone())
            } else {
                None
            },
        });
    }

    let nurbs_body = Body {
        id: id(1),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices,
        edges,
        curves,
        surfaces: vec![SurfaceDef::Nurbs(Box::new(nurbs_surf))],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(30),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges,
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };

    let (healed_nurbs, rep_nurbs) =
        heal_body(&nurbs_body, HealOptions::default()).expect("heal nurbs");
    assert_eq!(rep_nurbs.resynced_pcurves, 4);
    assert!(
        healed_nurbs.shells[0].faces[0].loops[0]
            .coedges
            .iter()
            .all(|c| c.pcurve.is_some())
    );
    validate(&healed_nurbs).expect("nurbs pcurves must pass Sync3d2d");

    // 2) Offset surface with missing pcurves (using Offset over Cylinder with a circular rim).
    let offset_surf = SurfaceDef::Offset {
        base: Box::new(SurfaceDef::Cylinder {
            origin: Point3::new(0.0, 0.0, 0.0),
            axis: Vector3::new(0.0, 0.0, 1.0),
            radius: 4.0,
        }),
        distance: 1.0,
    };
    let r = 5.0;
    let c0 = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius: r,
        start: 0.0,
        span: std::f64::consts::TAU,
    };
    let v_seam = c0.point_at(0.0);
    let offset_body = Body {
        id: id(2),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices: vec![Vertex {
            id: id(100),
            point: v_seam,
            tolerance: tol,
        }],
        edges: vec![Edge {
            id: id(101),
            curve: CurveRef(0),
            vertices: [id(100), id(100)],
            tolerance: tol,
        }],
        curves: vec![c0],
        surfaces: vec![offset_surf],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(102),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: vec![Coedge {
                        edge: id(101),
                        sense: Sense::Forward,
                        pcurve: None,
                    }],
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };
    let (healed_offset, rep_offset) =
        heal_body(&offset_body, HealOptions::default()).expect("heal offset");
    assert_eq!(rep_offset.resynced_pcurves, 1);
    assert!(
        healed_offset.shells[0].faces[0].loops[0].coedges[0]
            .pcurve
            .is_some()
    );
    validate(&healed_offset).expect("offset pcurve must pass Sync3d2d");

    // 3) Torus surface with missing pcurve on a full meridian circle.
    let torus_surf = SurfaceDef::Torus {
        centre: Point3::new(0.0, 0.0, 0.0),
        axis: Vector3::new(0.0, 0.0, 1.0),
        major_radius: 10.0,
        minor_radius: 2.0,
    };
    let torus_rim = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius: 12.0,
        start: 0.0,
        span: std::f64::consts::TAU,
    };
    let tv0 = torus_rim.point_at(0.0);
    let torus_body = Body {
        id: id(3),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices: vec![Vertex {
            id: id(200),
            point: tv0,
            tolerance: tol,
        }],
        edges: vec![Edge {
            id: id(201),
            curve: CurveRef(0),
            vertices: [id(200), id(200)],
            tolerance: tol,
        }],
        curves: vec![torus_rim],
        surfaces: vec![torus_surf],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(202),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: vec![Coedge {
                        edge: id(201),
                        sense: Sense::Forward,
                        pcurve: None,
                    }],
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };
    let (healed_torus, rep_torus) =
        heal_body(&torus_body, HealOptions::default()).expect("heal torus");
    assert_eq!(rep_torus.resynced_pcurves, 1);
    assert!(
        healed_torus.shells[0].faces[0].loops[0].coedges[0]
            .pcurve
            .is_some()
    );
    validate(&healed_torus).expect("torus pcurve must pass Sync3d2d");
}

#[test]
fn local_tolerance_sewing_does_not_bloat_unrelated_entities() {
    let tight = Tolerance::stated(1e-6, 1e-6, 1e-6).expect("tight tolerance");
    let mut body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tight,
    )
    .expect("box");

    // Duplicate edge 0 so face 0 and its neighbour become unsewn along that rim with a 2e-3 gap
    // in-plane, while all other edges/faces remain tight (1e-6).
    let edge0 = body.edges[0].clone();
    let v0_pt = body.vertex(edge0.vertices[0]).expect("v0").point;
    let v1_pt = body.vertex(edge0.vertices[1]).expect("v1").point;
    let gap_vec = Vector3::new(0.0, 0.0, 2e-3);

    let new_v0 = id(8001);
    let new_v1 = id(8002);
    body.vertices.push(Vertex {
        id: new_v0,
        point: v0_pt + gap_vec,
        tolerance: tight,
    });
    body.vertices.push(Vertex {
        id: new_v1,
        point: v1_pt + gap_vec,
        tolerance: tight,
    });
    let mut shifted_curve = body.curve(edge0.curve).expect("curve").clone();
    if let CurveDef::Line { origin, .. } = &mut shifted_curve {
        *origin = *origin + gap_vec;
    }
    let c_ref = CurveRef(body.curves.len());
    body.curves.push(shifted_curve);
    let new_e = id(8003);
    body.edges.push(Edge {
        id: new_e,
        curve: c_ref,
        vertices: [new_v0, new_v1],
        tolerance: tight,
    });

    // Re-point the second face that uses edge0 to use new_e (leaving other edges untouched).
    let mut repointed = false;
    for face in &mut body.shells[0].faces {
        for coedge in &mut face.loops[0].coedges {
            if coedge.edge == edge0.id {
                if repointed {
                    coedge.edge = new_e;
                    coedge.pcurve = None;
                } else {
                    repointed = true;
                }
            }
        }
    }

    let (healed, report) = heal_body(&body, HealOptions::industrial()).expect("heal");
    assert_eq!(report.sewn_edges, 1);
    assert!(report.max_tolerance_inflation >= 2e-3);
    validate(&healed).expect("sewn body must pass validate");

    // Unrelated edges and vertices must NOT be inflated to the seam gap!
    let tight_edges = healed
        .edges
        .iter()
        .filter(|e| e.tolerance.linear() <= 1e-5)
        .count();
    let tight_vertices = healed
        .vertices
        .iter()
        .filter(|v| v.tolerance.linear() <= 1e-5)
        .count();
    assert!(
        tight_edges >= 10,
        "expected unrelated edges to stay at 1e-6, got only {tight_edges} tight edges"
    );
    assert!(
        tight_vertices >= 4,
        "expected unrelated vertices to stay at 1e-6, got only {tight_vertices} tight vertices"
    );
}

#[test]
fn three_edge_sliver_face_collapses_with_cumulative_tolerance() {
    let base_tol = Tolerance::stated(1e-3, 1e-4, 1e-4).expect("tol");
    // A 3-edge needle sliver face (v0=(0,0), v1=(10,0), v2=(10,0.05)) adjacent to a normal
    // quad face sharing edge (v0->v2) and having a surviving incident edge from v1.
    let v0 = id(10);
    let v1 = id(11);
    let v2 = id(12);
    let v3 = id(13);
    let v4 = id(14);
    let pts = [
        (v0, Point3::new(0.0, 0.0, 0.0)),
        (v1, Point3::new(10.0, 0.0, 0.0)),
        (v2, Point3::new(10.0, 0.05, 0.0)),
        (v3, Point3::new(10.0, 10.0, 0.0)),
        (v4, Point3::new(0.0, 10.0, 0.0)),
    ];
    let vertices: Vec<Vertex> = pts
        .iter()
        .map(|&(vid, pt)| Vertex {
            id: vid,
            point: pt,
            tolerance: base_tol,
        })
        .collect();

    let pt_of = |vid: EntityId| pts.iter().find(|(id, _)| *id == vid).unwrap().1;
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let edge_defs = [
        (id(20), v0, v1), // long 0
        (id(21), v1, v2), // short 0.05
        (id(22), v2, v0), // long 1 (shared with quad)
        (id(23), v2, v3), // quad edge
        (id(24), v3, v4), // quad edge
        (id(25), v4, v0), // quad edge
    ];
    for (idx, &(eid, a, b)) in edge_defs.iter().enumerate() {
        let pa = pt_of(a);
        let pb = pt_of(b);
        curves.push(CurveDef::Line {
            origin: pa,
            direction: (pb - pa).normalized().expect("dir"),
            length: pa.distance(pb),
        });
        edges.push(Edge {
            id: eid,
            curve: CurveRef(idx),
            vertices: [a, b],
            tolerance: base_tol,
        });
    }

    let body = Body {
        id: id(1),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices,
        edges,
        curves,
        surfaces: vec![SurfaceDef::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: id(30),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        coedges: vec![
                            Coedge {
                                edge: id(20),
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: id(21),
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: id(22),
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                        ],
                        split: None,
                        internal: false,
                    }],
                    domain: None,
                    tolerance: base_tol,
                },
                Face {
                    id: id(31),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        coedges: vec![
                            Coedge {
                                edge: id(22),
                                sense: Sense::Reversed,
                                pcurve: None,
                            },
                            Coedge {
                                edge: id(23),
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: id(24),
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: id(25),
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                        ],
                        split: None,
                        internal: false,
                    }],
                    domain: None,
                    tolerance: base_tol,
                },
            ],
        }],
        tolerance: base_tol,
    };

    let (healed, report) = heal_body(&body, HealOptions::industrial()).expect("heal");
    assert_eq!(report.sliver_faces_removed, 1);
    assert_eq!(healed.shells[0].faces.len(), 1);
    validate(&healed).expect("remaining quad face must validate");
    let max_v_tol = healed
        .vertices
        .iter()
        .map(|v| v.tolerance.linear())
        .fold(0.0_f64, f64::max);
    assert!(
        max_v_tol > base_tol.linear() + 0.04,
        "surviving vertex tolerance {max_v_tol} should accumulate onto base_tol {}",
        base_tol.linear()
    );
}
