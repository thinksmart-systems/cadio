#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_exchange::step::{read_step_with_report, write_step};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, NurbsSurface, Point3,
    Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Unit, Vertex,
};

#[test]
fn step_offset_surface_round_trips_with_unit_scaling() {
    let base_nurbs = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0)],
            vec![Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid nurbs");
    let surface = SurfaceDef::offset(SurfaceDef::nurbs(base_nurbs), 0.25);

    let mut b = Builder::new();
    let p0 = Point3::new(0.0, 0.0, 0.25);
    let p1 = Point3::new(1.0, 0.0, 0.25);
    let p2 = Point3::new(1.0, 1.0, 0.25);
    let p3 = Point3::new(0.0, 1.0, 0.25);
    let (v0, v1, v2, v3) = (b.id(), b.id(), b.id(), b.id());
    let (e0, e1, e2, e3) = (b.id(), b.id(), b.id(), b.id());
    let body = Body {
        id: b.id(),
        kind: BodyKind::Sheet,
        vertices: vec![
            Vertex {
                id: v0,
                point: p0,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v1,
                point: p1,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v2,
                point: p2,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v3,
                point: p3,
                tolerance: Tolerance::default(),
            },
        ],
        curves: vec![
            CurveDef::line(p0, p1),
            CurveDef::line(p1, p2),
            CurveDef::line(p2, p3),
            CurveDef::line(p3, p0),
        ],
        edges: vec![
            Edge {
                id: e0,
                vertices: [v0, v1],
                curve: CurveRef(0),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e1,
                vertices: [v1, v2],
                curve: CurveRef(1),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e2,
                vertices: [v2, v3],
                curve: CurveRef(2),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e3,
                vertices: [v3, v0],
                curve: CurveRef(3),
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![surface],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: b.id(),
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
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e2,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e3,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        tolerance: Tolerance::default(),
        sweep: None,
    };

    let path = std::env::temp_dir().join("cadio_step_offset_roundtrip.step");
    write_step(&path, &body, Unit::Metre).expect("write OFFSET_SURFACE");
    let text = std::fs::read_to_string(&path).expect("read written step");
    assert!(text.contains("OFFSET_SURFACE("));

    let (parsed, _report) = read_step_with_report(&path).expect("read OFFSET_SURFACE");
    let _ = std::fs::remove_file(&path);
    let face_surface = parsed
        .surface(parsed.shells[0].faces[0].surface)
        .expect("face surface");
    match face_surface {
        SurfaceDef::Offset { base, distance } => {
            assert!((distance - 0.25).abs() < 1e-9);
            assert!(matches!(**base, SurfaceDef::Nurbs(_)));
        }
        other => panic!("expected Offset surface, got {other:?}"),
    }
}

#[test]
fn step_offset_surface_two_node_cycle_is_refused() {
    let step_text = "ISO-10303-21;\n\
HEADER;\n\
FILE_DESCRIPTION((''), '2;1');\n\
FILE_NAME('', '', (''), (''), '', '', '');\n\
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n\
ENDSEC;\n\
DATA;\n\
#1=APPLICATION_CONTEXT('automotive design');\n\
#2=MECHANICAL_CONTEXT('', #1, 'mechanical');\n\
#3=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
#4=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
#5=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));\n\
#6=GLOBAL_UNIT_ASSIGNED_CONTEXT((#3,#4,#5));\n\
#7=GEOMETRIC_REPRESENTATION_CONTEXT(3);\n\
#8=(REPRESENTATION_CONTEXT('','')GLOBAL_UNIT_ASSIGNED_CONTEXT((#3,#4,#5))GEOMETRIC_REPRESENTATION_CONTEXT(3));\n\
#10=OFFSET_SURFACE('',#11,1.0,.F.);\n\
#11=OFFSET_SURFACE('',#10,1.0,.F.);\n\
#12=CARTESIAN_POINT('',(0.,0.,0.));\n\
#13=CARTESIAN_POINT('',(1.,0.,0.));\n\
#14=VERTEX_POINT('',#12);\n\
#15=VERTEX_POINT('',#13);\n\
#16=DIRECTION('',(1.,0.,0.));\n\
#17=VECTOR('',#16,1.);\n\
#18=LINE('',#12,#17);\n\
#19=EDGE_CURVE('',#14,#15,#18,.T.);\n\
#20=ORIENTED_EDGE('',*,*,#19,.T.);\n\
#21=EDGE_LOOP('',(#20));\n\
#22=FACE_OUTER_BOUND('',#21,.T.);\n\
#23=ADVANCED_FACE('',(#22),#10,.T.);\n\
#24=OPEN_SHELL('',(#23));\n\
#25=SHELL_BASED_SURFACE_MODEL('',(#24));\n\
#26=MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',(#25),#8);\n\
ENDSEC;\n\
END-ISO-10303-21;\n";

    let path = std::env::temp_dir().join("cadio_step_offset_cycle.step");
    std::fs::write(&path, step_text).expect("write cycle step");
    let err = read_step_with_report(&path).expect_err("2-node cycle must be refused");
    let _ = std::fs::remove_file(&path);
    assert!(
        err.to_string().contains("cyclic"),
        "expected cyclic error, got: {err}"
    );
}
