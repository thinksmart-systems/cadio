//! Integration tests for industrial Clean -> Check healing rules (`heal.rs`):
//! - `pcurve_domain_clamp`
//! - `small_geometry_absorb`
//! - `surface_closure_align` (seam split mismatches, collapsed pole/apex loops, `edge_sharpness_simplify`)
//! - `manifoldise`
//! - `HealReport.rule_stats` & `TopologyJournal`

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{FRAC_PI_2, TAU};

use cadio_kernel::heal::{HealOptions, HealRuleStats, heal_body};
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, NurbsCurve2,
    NurbsSurface, PCurve, Point2, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance,
    TopologyChange, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

#[test]
fn industrial_options_enable_all_new_rules() {
    let def = HealOptions::default();
    assert!(!def.pcurve_domain_clamp);
    assert!(!def.surface_closure_align);
    assert!(!def.manifoldise);

    let ind = HealOptions::industrial();
    assert!(ind.pcurve_domain_clamp);
    assert!(ind.surface_closure_align);
    assert!(ind.manifoldise);
}

#[test]
fn pcurve_domain_clamp_repairs_out_of_domain_nurbs_pcurve() {
    // Build a bilinear NURBS planar patch over [0, 1] x [0, 1] in XY.
    let nurbs = NurbsSurface::new(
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

    let tol = Tolerance::default();
    let vertices = vec![
        Vertex {
            id: id(2),
            point: Point3::new(0.0, 0.0, 0.0),
            tolerance: tol,
        },
        Vertex {
            id: id(3),
            point: Point3::new(10.0, 0.0, 0.0),
            tolerance: tol,
        },
        Vertex {
            id: id(4),
            point: Point3::new(10.0, 10.0, 0.0),
            tolerance: tol,
        },
        Vertex {
            id: id(5),
            point: Point3::new(0.0, 10.0, 0.0),
            tolerance: tol,
        },
    ];
    let curves = vec![
        CurveDef::Line {
            origin: Point3::new(0.0, 0.0, 0.0),
            direction: Vector3::new(1.0, 0.0, 0.0),
            length: 10.0,
        },
        CurveDef::Line {
            origin: Point3::new(10.0, 0.0, 0.0),
            direction: Vector3::new(0.0, 1.0, 0.0),
            length: 10.0,
        },
        CurveDef::Line {
            origin: Point3::new(10.0, 10.0, 0.0),
            direction: Vector3::new(-1.0, 0.0, 0.0),
            length: 10.0,
        },
        CurveDef::Line {
            origin: Point3::new(0.0, 10.0, 0.0),
            direction: Vector3::new(0.0, -1.0, 0.0),
            length: 10.0,
        },
    ];
    let edges = vec![
        Edge {
            id: id(10),
            curve: CurveRef(0),
            vertices: [id(2), id(3)],
            tolerance: tol,
        },
        Edge {
            id: id(11),
            curve: CurveRef(1),
            vertices: [id(3), id(4)],
            tolerance: tol,
        },
        Edge {
            id: id(12),
            curve: CurveRef(2),
            vertices: [id(4), id(5)],
            tolerance: tol,
        },
        Edge {
            id: id(13),
            curve: CurveRef(3),
            vertices: [id(5), id(2)],
            tolerance: tol,
        },
    ];

    // Out-of-domain Nurbs2 pcurve on coedge 0: v escapes to -0.35 and u escapes to 1.4.
    let bad_pc = PCurve::Nurbs2(
        NurbsCurve2::new(
            1,
            vec![Point2::new(0.0, -0.35), Point2::new(1.4, 0.0)],
            vec![1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .expect("bad_pc"),
    );

    let body = Body {
        id: id(1),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices,
        edges,
        curves,
        surfaces: vec![SurfaceDef::nurbs(nurbs)],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(20),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: id(10),
                            sense: Sense::Forward,
                            pcurve: Some(bad_pc),
                        },
                        Coedge {
                            edge: id(11),
                            sense: Sense::Forward,
                            pcurve: Some(PCurve::Line2 {
                                from: Point2::new(1.0, 0.0),
                                to: Point2::new(1.0, 1.0),
                            }),
                        },
                        Coedge {
                            edge: id(12),
                            sense: Sense::Forward,
                            pcurve: Some(PCurve::Line2 {
                                from: Point2::new(1.0, 1.0),
                                to: Point2::new(0.0, 1.0),
                            }),
                        },
                        Coedge {
                            edge: id(13),
                            sense: Sense::Forward,
                            pcurve: Some(PCurve::Line2 {
                                from: Point2::new(0.0, 1.0),
                                to: Point2::new(0.0, 0.0),
                            }),
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
                tolerance: tol,
            }],
        }],
        tolerance: tol,
    };

    let options = HealOptions {
        canonicalize_surfaces: false,
        ..HealOptions::industrial()
    };
    let (healed, report) = heal_body(&body, options).expect("heal");
    let stats = report
        .rule_stats
        .get("pcurve_domain_clamp")
        .copied()
        .unwrap_or(HealRuleStats::default());
    assert!(
        stats.checked >= 4,
        "expected >=4 checked pcurves, got {stats:?}"
    );
    assert_eq!(
        stats.fixed, 1,
        "expected 1 clamped/rebuilt pcurve: {stats:?}"
    );
    assert_eq!(stats.remaining, 0);

    // Every pcurve sample must now stay within [0, 1] x [0, 1].
    for coedge in &healed.shells[0].faces[0].loops[0].coedges {
        if let Some(pc) = &coedge.pcurve {
            for k in 0..=8 {
                let pt = pc.point_at(k as f64 / 8.0);
                assert!(
                    (-1e-6..=1.0 + 1e-6).contains(&pt.x) && (-1e-6..=1.0 + 1e-6).contains(&pt.y),
                    "pcurve sample {pt:?} escaped [0, 1]^2"
                );
            }
        }
    }
    validate(&healed).expect("healed NURBS sheet must validate");
}

#[test]
fn pcurve_domain_clamp_clamps_sphere_latitude_bounds() {
    let tol = Tolerance::default();
    let r = 5.0;
    let body = Body {
        id: id(1),
        kind: BodyKind::Sheet,
        sweep: None,
        vertices: vec![Vertex {
            id: id(2),
            point: Point3::new(r, 0.0, 0.0),
            tolerance: tol,
        }],
        edges: vec![Edge {
            id: id(10),
            curve: CurveRef(0),
            vertices: [id(2), id(2)],
            tolerance: tol,
        }],
        curves: vec![CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius: r,
            start: 0.0,
            span: TAU,
        }],
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), r)],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: id(20),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: vec![Coedge {
                        edge: id(10),
                        sense: Sense::Forward,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(0.0, FRAC_PI_2 + 0.5),
                            to: Point2::new(TAU, FRAC_PI_2 + 0.5),
                        }),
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

    let (healed, report) = heal_body(&body, HealOptions::industrial()).expect("heal");
    let stats = report.rule_stats["pcurve_domain_clamp"];
    assert_eq!(stats.fixed, 1);
    assert_eq!(stats.remaining, 0);
    validate(&healed).expect("healed sphere cap must validate");
}

#[test]
fn surface_closure_align_repairs_seam_split_mismatch_into_watertight_solid() {
    // Start with a valid 20x10x10 box, then split edge 0 on face 0 at its midpoint
    // while leaving the adjacent face unsplit as a free-rim seam mismatch.
    let mut box_b = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");

    let target_edge_id = box_b.shells[0].faces[0].loops[0].coedges[0].edge;
    let target_edge = box_b.edge(target_edge_id).expect("edge").clone();
    let v0 = box_b.vertex(target_edge.vertices[0]).expect("v0").point;
    let v1 = box_b.vertex(target_edge.vertices[1]).expect("v1").point;
    let mid = Point3::new(
        0.5 * (v0.x + v1.x),
        0.5 * (v0.y + v1.y),
        0.5 * (v0.z + v1.z),
    );
    let dir = (v1 - v0).normalized().expect("dir");
    let half_len = 0.5 * v0.distance(v1);

    let tol = box_b.tolerance;
    let v_mid = id(9001);
    box_b.vertices.push(Vertex {
        id: v_mid,
        point: mid,
        tolerance: tol,
    });
    let c_a = CurveRef(box_b.curves.len());
    box_b.curves.push(CurveDef::Line {
        origin: v0,
        direction: dir,
        length: half_len,
    });
    let c_b = CurveRef(box_b.curves.len());
    box_b.curves.push(CurveDef::Line {
        origin: mid,
        direction: dir,
        length: half_len,
    });
    let e_a = id(9002);
    let e_b = id(9003);
    box_b.edges.push(Edge {
        id: e_a,
        curve: c_a,
        vertices: [target_edge.vertices[0], v_mid],
        tolerance: tol,
    });
    box_b.edges.push(Edge {
        id: e_b,
        curve: c_b,
        vertices: [v_mid, target_edge.vertices[1]],
        tolerance: tol,
    });

    // Replace coedge in face 0 with [e_a, e_b] (respecting sense), leaving the neighbour with target_edge.
    let f0_loop = &mut box_b.shells[0].faces[0].loops[0];
    let c0_sense = f0_loop.coedges[0].sense;
    let replacement = match c0_sense {
        Sense::Forward => vec![
            Coedge {
                edge: e_a,
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: e_b,
                sense: Sense::Forward,
                pcurve: None,
            },
        ],
        Sense::Reversed => vec![
            Coedge {
                edge: e_b,
                sense: Sense::Reversed,
                pcurve: None,
            },
            Coedge {
                edge: e_a,
                sense: Sense::Reversed,
                pcurve: None,
            },
        ],
    };
    f0_loop.coedges.splice(0..1, replacement);

    assert!(
        validate(&box_b).is_err(),
        "unhealed split mismatch must fail validate"
    );

    let (healed, report) = heal_body(&box_b, HealOptions::industrial()).expect("heal");
    assert_eq!(healed.kind, BodyKind::Solid);
    validate(&healed).expect("healed box must validate as closed solid");
    let mesh = tessellate(&healed, healed.tolerance).expect("tessellate");
    assert!(is_closed(&mesh), "healed box mesh must be watertight");
    assert!(
        report.rule_stats["surface_closure_align"].fixed >= 1,
        "surface_closure_align should report fixes: {:?}",
        report.rule_stats
    );
    // Post-sew edge_sharpness_simplify should also collapse the redundant collinear split vertex!
    assert_eq!(
        healed.edges.len(),
        12,
        "redundant collinear seam split vertex should be simplified back to 12 box edges"
    );
    assert_eq!(healed.vertices.len(), 8);
    assert!(
        report
            .journal
            .changes()
            .iter()
            .any(|c| matches!(c, TopologyChange::Split { .. })),
        "journal should record seam split"
    );
}

#[test]
fn surface_closure_align_repairs_collapsed_cone_apex_vertex_loop_and_tessellates_closed() {
    let tol = Tolerance::default();
    let r = 5.0;
    let h = 10.0;
    let apex = Point3::new(0.0, 0.0, h);
    let axis = Vector3::new(0.0, 0.0, -1.0);
    let slope = r / h;

    // Closed cone with bottom planar disk (z=0), conical lateral face, and an extra
    // collapsed apex VERTEX_LOOP on the cone face.
    let body = Body {
        id: id(1),
        kind: BodyKind::Solid,
        sweep: None,
        vertices: vec![
            Vertex {
                id: id(2),
                point: Point3::new(r, 0.0, 0.0),
                tolerance: tol,
            },
            Vertex {
                id: id(3),
                point: apex,
                tolerance: tol,
            },
        ],
        edges: vec![
            Edge {
                id: id(10),
                curve: CurveRef(0),
                vertices: [id(2), id(2)],
                tolerance: tol,
            },
            Edge {
                id: id(11),
                curve: CurveRef(1),
                vertices: [id(2), id(3)],
                tolerance: tol,
            },
            Edge {
                id: id(12),
                curve: CurveRef(2),
                vertices: [id(3), id(3)],
                tolerance: tol,
            },
        ],
        curves: vec![
            CurveDef::Circle {
                centre: Point3::new(0.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, 1.0),
                radius: r,
                start: 0.0,
                span: TAU,
            },
            CurveDef::Line {
                origin: Point3::new(r, 0.0, 0.0),
                direction: (apex - Point3::new(r, 0.0, 0.0)).normalized().unwrap(),
                length: apex.distance(Point3::new(r, 0.0, 0.0)),
            },
            CurveDef::Line {
                origin: apex,
                direction: Vector3::new(1.0, 0.0, 0.0),
                length: 0.0,
            },
        ],
        surfaces: vec![
            SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)),
            SurfaceDef::cone(apex, axis, slope),
        ],
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                // Bottom cap
                Face {
                    id: id(20),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        coedges: vec![Coedge {
                            edge: id(10),
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                        split: None,
                        internal: false,
                    }],
                    domain: None,
                    tolerance: tol,
                },
                // Cone face with outer rim+seam loop AND degenerate apex VERTEX_LOOP
                Face {
                    id: id(21),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![
                        Loop {
                            coedges: vec![
                                Coedge {
                                    edge: id(10),
                                    sense: Sense::Forward,
                                    pcurve: None,
                                },
                                Coedge {
                                    edge: id(11),
                                    sense: Sense::Forward,
                                    pcurve: None,
                                },
                                Coedge {
                                    edge: id(11),
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                },
                            ],
                            split: None,
                            internal: false,
                        },
                        Loop {
                            coedges: vec![Coedge {
                                edge: id(12),
                                sense: Sense::Forward,
                                pcurve: None,
                            }],
                            split: None,
                            internal: false,
                        },
                    ],
                    domain: None,
                    tolerance: tol,
                },
            ],
        }],
        tolerance: tol,
    };

    let (healed, report) = heal_body(&body, HealOptions::industrial()).expect("heal");
    assert_eq!(healed.kind, BodyKind::Solid);
    validate(&healed).expect("healed cone must validate");
    let mesh = tessellate(&healed, healed.tolerance).expect("tessellate cone");
    assert!(
        is_closed(&mesh),
        "healed cone mesh must be watertight (tris={}, faces={}, loops={:?})",
        mesh.len(),
        healed.face_count(),
        healed.shells[0]
            .faces
            .iter()
            .map(|f| (f.id, f.sense, f.loops.len()))
            .collect::<Vec<_>>()
    );
    assert!(
        report.rule_stats["small_geometry_absorb"].fixed >= 1
            || report.rule_stats["surface_closure_align"].fixed >= 1
    );
}

#[test]
fn manifoldise_splits_non_manifold_fin_into_orientable_shells() {
    // Valid 20x10x10 box plus an extra fin face attached to one of its edges (3-use edge).
    let mut box_b = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");

    let shared_edge_id = box_b.shells[0].faces[0].loops[0].coedges[0].edge;
    let shared_edge = box_b.edge(shared_edge_id).expect("edge").clone();
    let p0 = box_b.vertex(shared_edge.vertices[0]).expect("v0").point;
    let p1 = box_b.vertex(shared_edge.vertices[1]).expect("v1").point;
    let edge_dir = (p1 - p0).normalized().expect("edge dir");
    let ortho = if edge_dir.x.abs() < 0.9 {
        edge_dir.cross(Vector3::new(1.0, 0.0, 0.0))
    } else {
        edge_dir.cross(Vector3::new(0.0, 1.0, 0.0))
    }
    .normalized()
    .expect("ortho");
    let fin_pt = Point3::new(
        0.5 * (p0.x + p1.x) + ortho.x * 15.0,
        0.5 * (p0.y + p1.y) + ortho.y * 15.0,
        0.5 * (p0.z + p1.z) + ortho.z * 15.0,
    );

    let tol = box_b.tolerance;
    let v_fin = id(8001);
    box_b.vertices.push(Vertex {
        id: v_fin,
        point: fin_pt,
        tolerance: tol,
    });
    let c_a = CurveRef(box_b.curves.len());
    box_b.curves.push(CurveDef::Line {
        origin: p1,
        direction: (fin_pt - p1).normalized().unwrap(),
        length: p1.distance(fin_pt),
    });
    let c_b = CurveRef(box_b.curves.len());
    box_b.curves.push(CurveDef::Line {
        origin: fin_pt,
        direction: (p0 - fin_pt).normalized().unwrap(),
        length: fin_pt.distance(p0),
    });
    let e_a = id(8002);
    let e_b = id(8003);
    box_b.edges.push(Edge {
        id: e_a,
        curve: c_a,
        vertices: [shared_edge.vertices[1], v_fin],
        tolerance: tol,
    });
    box_b.edges.push(Edge {
        id: e_b,
        curve: c_b,
        vertices: [v_fin, shared_edge.vertices[0]],
        tolerance: tol,
    });

    let fin_normal = (p1 - p0).cross(fin_pt - p0).normalized().unwrap();
    let s_fin = SurfaceRef(box_b.surfaces.len());
    box_b.surfaces.push(SurfaceDef::plane(p0, fin_normal));

    box_b.shells[0].faces.push(Face {
        id: id(8004),
        surface: s_fin,
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![
                Coedge {
                    edge: shared_edge_id,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: e_a,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: e_b,
                    sense: Sense::Forward,
                    pcurve: None,
                },
            ],
            split: None,
            internal: false,
        }],
        domain: None,
        tolerance: tol,
    });

    assert!(
        validate(&box_b).is_err(),
        "non-manifold body must fail validate"
    );

    let (healed, report) = heal_body(&box_b, HealOptions::industrial()).expect("heal");
    assert_eq!(
        healed.shells.len(),
        2,
        "fin should be split into its own shell"
    );
    assert_eq!(healed.kind, BodyKind::Sheet);
    assert!(report.rule_stats["manifoldise"].fixed >= 1);
    assert!(
        report.notes.iter().any(|n| n.contains("manifoldise:")),
        "notes should record manifoldise diagnostic: {:?}",
        report.notes
    );
    assert!(
        report
            .journal
            .changes()
            .iter()
            .any(|c| matches!(c, TopologyChange::Split { .. })),
        "journal should record split of non-manifold edge"
    );
    validate(&healed).expect("manifoldised sheet assembly must validate");
}
