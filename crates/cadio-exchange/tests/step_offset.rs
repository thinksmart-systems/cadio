#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_exchange::step::{read_step_with_report, write_step};
use cadio_kernel::{Limit, extrude};
use cadio_model::{NurbsSurface, Point3, Profile, SurfaceDef, Tolerance, Unit};

#[test]
fn step_offset_surface_round_trips_with_unit_scaling() {
    let base_nurbs = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(-0.5, -0.5, 0.0), Point3::new(-0.5, 0.5, 0.0)],
            vec![Point3::new(0.5, -0.5, 0.0), Point3::new(0.5, 0.5, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid nurbs");
    let mut body = extrude(
        &Profile::rectangle(1.0, 1.0),
        Limit::offset(0.25),
        Limit::offset(0.25),
        Tolerance::default(),
    )
    .expect("box");
    let top = body
        .surfaces
        .iter()
        .position(|s| matches!(s, SurfaceDef::Plane { normal, .. } if normal.z > 0.9))
        .expect("top plane");
    for face in &mut body.shells[0].faces {
        if face.surface.0 == top {
            for coedge in &mut face.loops[0].coedges {
                coedge.pcurve = None;
            }
        }
    }
    body.surfaces[top] = SurfaceDef::offset(SurfaceDef::nurbs(base_nurbs), 0.25);

    let path = std::env::temp_dir().join("cadio_step_offset_roundtrip.step");
    write_step(&path, &body, Unit::Metre).expect("write OFFSET_SURFACE");
    let text = std::fs::read_to_string(&path).expect("read written step");
    assert!(text.contains("OFFSET_SURFACE("));

    let (parsed, report) = read_step_with_report(&path).expect("read OFFSET_SURFACE");
    let _ = std::fs::remove_file(&path);
    assert!(report.diagnostic.closed, "{:?}", report.diagnostic.warnings);
    let (base, distance) = parsed.shells[0]
        .faces
        .iter()
        .find_map(|face| match parsed.surface(face.surface)? {
            SurfaceDef::Offset { base, distance } => Some((base, distance)),
            _ => None,
        })
        .expect("face on OFFSET_SURFACE");
    assert!((distance - 0.25).abs() < 1e-9);
    assert!(matches!(**base, SurfaceDef::Nurbs(_)));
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
