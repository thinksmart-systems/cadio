//! Non-manifold shells, closed analytic solids, multi-face-bound loops, and untrimmed NURBS tests.

use std::f64::consts::PI;

use cadio_exchange::step::{read_step_with_report, step_text, write_step};
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::heal::{HealOptions, heal_body};
use cadio_kernel::validate::validate;
use cadio_kernel::{Hole, Limit, cut_through_hole, extrude, mass};
use cadio_model::{BodyKind, Point3, Profile, Sense, SurfaceDef, Tolerance, Unit};

use crate::TempFile;

#[test]
fn corpus_e_non_manifold_surface_shape_representation_t_junction_sheet() {
    // Self-authored synthetic STEP using NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION with two
    // perpendicular open shells meeting at a T-junction (base XY sheet + vertical XZ fin).
    let step_t_junction = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('independent T-junction sheet'),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#3=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));
#4=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2,#3))REPRESENTATION_CONTEXT('','3D'));
#10=CARTESIAN_POINT('',(0.,0.,0.));
#11=DIRECTION('',(0.,0.,1.));
#12=DIRECTION('',(1.,0.,0.));
#13=AXIS2_PLACEMENT_3D('',#10,#11,#12);
#14=PLANE('',#13);
#15=DIRECTION('',(0.,1.,0.));
#16=AXIS2_PLACEMENT_3D('',#10,#15,#12);
#17=PLANE('',#16);
#20=CARTESIAN_POINT('',(-5.,-5.,0.));
#21=CARTESIAN_POINT('',(5.,-5.,0.));
#22=CARTESIAN_POINT('',(5.,5.,0.));
#23=CARTESIAN_POINT('',(-5.,5.,0.));
#24=CARTESIAN_POINT('',(-5.,0.,0.));
#25=CARTESIAN_POINT('',(5.,0.,0.));
#26=CARTESIAN_POINT('',(5.,0.,5.));
#27=CARTESIAN_POINT('',(-5.,0.,5.));
#30=VERTEX_POINT('',#20);
#31=VERTEX_POINT('',#21);
#32=VERTEX_POINT('',#22);
#33=VERTEX_POINT('',#23);
#34=VERTEX_POINT('',#24);
#35=VERTEX_POINT('',#25);
#36=VERTEX_POINT('',#26);
#37=VERTEX_POINT('',#27);
#40=DIRECTION('',(1.,0.,0.));
#41=DIRECTION('',(0.,1.,0.));
#42=DIRECTION('',(-1.,0.,0.));
#43=DIRECTION('',(0.,-1.,0.));
#44=DIRECTION('',(0.,0.,1.));
#45=DIRECTION('',(0.,0.,-1.));
#50=VECTOR('',#40,10.);
#51=VECTOR('',#41,10.);
#52=VECTOR('',#42,10.);
#53=VECTOR('',#43,10.);
#54=VECTOR('',#40,10.);
#55=VECTOR('',#44,5.);
#56=VECTOR('',#42,10.);
#57=VECTOR('',#45,5.);
#60=LINE('',#20,#50);
#61=LINE('',#21,#51);
#62=LINE('',#22,#52);
#63=LINE('',#23,#53);
#64=LINE('',#24,#54);
#65=LINE('',#25,#55);
#66=LINE('',#26,#56);
#67=LINE('',#27,#57);
#70=EDGE_CURVE('',#30,#31,#60,.T.);
#71=EDGE_CURVE('',#31,#32,#61,.T.);
#72=EDGE_CURVE('',#32,#33,#62,.T.);
#73=EDGE_CURVE('',#33,#30,#63,.T.);
#74=EDGE_CURVE('',#34,#35,#64,.T.);
#75=EDGE_CURVE('',#35,#36,#65,.T.);
#76=EDGE_CURVE('',#36,#37,#66,.T.);
#77=EDGE_CURVE('',#37,#34,#67,.T.);
#80=ORIENTED_EDGE('',*,*,#70,.T.);
#81=ORIENTED_EDGE('',*,*,#71,.T.);
#82=ORIENTED_EDGE('',*,*,#72,.T.);
#83=ORIENTED_EDGE('',*,*,#73,.T.);
#84=ORIENTED_EDGE('',*,*,#74,.T.);
#85=ORIENTED_EDGE('',*,*,#75,.T.);
#86=ORIENTED_EDGE('',*,*,#76,.T.);
#87=ORIENTED_EDGE('',*,*,#77,.T.);
#90=EDGE_LOOP('',(#80,#81,#82,#83));
#91=EDGE_LOOP('',(#84,#85,#86,#87));
#92=FACE_OUTER_BOUND('',#90,.T.);
#93=FACE_OUTER_BOUND('',#91,.T.);
#94=ADVANCED_FACE('',(#92),#14,.T.);
#95=ADVANCED_FACE('',(#93),#17,.T.);
#96=OPEN_SHELL('',(#94));
#97=OPEN_SHELL('',(#95));
#98=SHELL_BASED_SURFACE_MODEL('',(#96,#97));
#99=NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',(#98),#4);
ENDSEC;
END-ISO-10303-21;
";
    let tmp = TempFile::new("non_manifold_t_junction.step");
    std::fs::write(tmp.path(), step_t_junction).expect("write step");
    let (body, report) = read_step_with_report(tmp.path()).expect("read non-manifold sheet");
    assert_eq!(body.kind, BodyKind::Sheet);
    assert_eq!(body.shells.len(), 2);
    assert_eq!(body.face_count(), 2);
    assert!(!report.diagnostic.closed);
    validate(&body).expect("two-shell T-junction sheet validates");
    let tris = cadio_kernel::tessellate::tessellate(&body, Tolerance::default())
        .expect("tessellate non-manifold sheet");
    assert!(!tris.is_empty(), "non-manifold sheet must tessellate");

    // Also verify direct OPEN_SHELL items inside NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION
    // (without SHELL_BASED_SURFACE_MODEL wrapper).
    let step_direct = step_t_junction.replace(
        "#98=SHELL_BASED_SURFACE_MODEL('',(#96,#97));\n#99=NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',(#98),#4);",
        "#99=NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',(#96,#97),#4);",
    );
    let tmp_direct = TempFile::new("non_manifold_direct_shells.step");
    std::fs::write(tmp_direct.path(), step_direct).expect("write direct step");
    let (direct_body, _) =
        read_step_with_report(tmp_direct.path()).expect("read direct non-manifold sheet");
    assert_eq!(direct_body.kind, BodyKind::Sheet);
    assert_eq!(direct_body.shells.len(), 2);
    validate(&direct_body).expect("direct non-manifold sheet validates");
}

#[test]
fn corpus_f_closed_sphere_torus_cone_apex_and_blind_hole_plate() {
    // 1. Full closed SPHERICAL_SURFACE with VERTEX_LOOP.
    let step_sphere = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('independent sphere'),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=CARTESIAN_POINT('',(0.,0.,0.));
#3=DIRECTION('',(0.,0.,1.));
#4=DIRECTION('',(1.,0.,0.));
#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);
#6=SPHERICAL_SURFACE('',#5,5.);
#7=CARTESIAN_POINT('',(0.,0.,-5.));
#8=VERTEX_POINT('',#7);
#9=VERTEX_LOOP('',#8);
#10=FACE_BOUND('',#9,.T.);
#11=ADVANCED_FACE('',(#10),#6,.T.);
#12=CLOSED_SHELL('',(#11));
#13=MANIFOLD_SOLID_BREP('',#12);
ENDSEC;
END-ISO-10303-21;
";
    let tmp_sphere = TempFile::new("sphere_vertex_loop.step");
    std::fs::write(tmp_sphere.path(), step_sphere).expect("write sphere");
    let (sphere_raw, _) = read_step_with_report(tmp_sphere.path()).expect("read sphere");
    let (sphere_healed, _) =
        heal_body(&sphere_raw, HealOptions::industrial()).expect("heal sphere");
    validate(&sphere_healed).expect("healed sphere validates");
    let sphere_tris = cadio_kernel::tessellate::tessellate(&sphere_healed, Tolerance::default())
        .expect("tessellate sphere");
    assert!(
        cadio_kernel::tessellate::is_closed(&sphere_tris),
        "sphere mesh must be closed"
    );
    let sphere_vol = cadio_kernel::tessellate::mesh_volume(&sphere_tris);
    let expected_sphere_vol = 4.0 / 3.0 * PI * 5.0_f64.powi(3);
    assert!(
        (sphere_vol - expected_sphere_vol).abs() / expected_sphere_vol < 0.05,
        "sphere volume {sphere_vol} vs expected {expected_sphere_vol}"
    );

    // 2. Full closed TOROIDAL_SURFACE with 2 seam CIRCLE edges in EDGE_LOOP.
    let step_torus = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('independent torus'),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=CARTESIAN_POINT('',(0.,0.,0.));
#3=DIRECTION('',(0.,0.,1.));
#4=DIRECTION('',(1.,0.,0.));
#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);
#6=TOROIDAL_SURFACE('',#5,10.,3.);
#7=CARTESIAN_POINT('',(13.,0.,0.));
#8=VERTEX_POINT('',#7);
#9=CIRCLE('',#5,13.);
#10=CARTESIAN_POINT('',(10.,0.,0.));
#11=DIRECTION('',(0.,-1.,0.));
#12=AXIS2_PLACEMENT_3D('',#10,#11,#4);
#13=CIRCLE('',#12,3.);
#14=EDGE_CURVE('',#8,#8,#9,.T.);
#15=EDGE_CURVE('',#8,#8,#13,.T.);
#16=ORIENTED_EDGE('',*,*,#14,.T.);
#17=ORIENTED_EDGE('',*,*,#15,.T.);
#18=EDGE_LOOP('',(#16,#17));
#19=FACE_OUTER_BOUND('',#18,.T.);
#20=ADVANCED_FACE('',(#19),#6,.T.);
#21=CLOSED_SHELL('',(#20));
#22=MANIFOLD_SOLID_BREP('',#21);
ENDSEC;
END-ISO-10303-21;
";
    let tmp_torus = TempFile::new("torus_two_seams.step");
    std::fs::write(tmp_torus.path(), step_torus).expect("write torus");
    let (torus_raw, _) = read_step_with_report(tmp_torus.path()).expect("read torus");
    let (torus_healed, _) = heal_body(&torus_raw, HealOptions::industrial()).expect("heal torus");
    validate(&torus_healed).expect("healed torus validates");
    let torus_tris = cadio_kernel::tessellate::tessellate(&torus_healed, Tolerance::default())
        .expect("tessellate torus");
    assert!(
        cadio_kernel::tessellate::is_closed(&torus_tris),
        "torus mesh must be closed"
    );
    let torus_vol = cadio_kernel::tessellate::mesh_volume(&torus_tris);
    let expected_torus_vol = 2.0 * PI * PI * 10.0 * 3.0_f64.powi(2);
    assert!(
        (torus_vol - expected_torus_vol).abs() / expected_torus_vol < 0.05,
        "torus volume {torus_vol} vs expected {expected_torus_vol}"
    );

    // 3. CONICAL_SURFACE with apex VERTEX_LOOP.
    let step_cone = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('independent cone with apex'),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#10=CARTESIAN_POINT('',(0.,0.,0.));
#11=DIRECTION('',(0.,0.,1.));
#12=DIRECTION('',(1.,0.,0.));
#13=AXIS2_PLACEMENT_3D('',#10,#11,#12);
#16=DIRECTION('',(0.,0.,-1.));
#17=AXIS2_PLACEMENT_3D('',#10,#16,#12);
#14=PLANE('',#13);
#15=CONICAL_SURFACE('',#17,5.,0.7853981633974483);
#20=CARTESIAN_POINT('',(5.,0.,0.));
#21=CARTESIAN_POINT('',(0.,0.,5.));
#22=VERTEX_POINT('',#20);
#23=VERTEX_POINT('',#21);
#24=CIRCLE('',#13,5.);
#25=EDGE_CURVE('',#22,#22,#24,.T.);
#26=ORIENTED_EDGE('',*,*,#25,.T.);
#27=ORIENTED_EDGE('',*,*,#25,.F.);
#28=EDGE_LOOP('',(#26));
#29=EDGE_LOOP('',(#27));
#30=VERTEX_LOOP('',#23);
#31=FACE_OUTER_BOUND('',#28,.T.);
#32=FACE_OUTER_BOUND('',#29,.T.);
#33=FACE_BOUND('',#30,.T.);
#34=ADVANCED_FACE('',(#31),#14,.F.);
#35=ADVANCED_FACE('',(#32,#33),#15,.T.);
#36=CLOSED_SHELL('',(#34,#35));
#37=MANIFOLD_SOLID_BREP('',#36);
ENDSEC;
END-ISO-10303-21;
";
    let tmp_cone = TempFile::new("cone_apex_vertex_loop.step");
    std::fs::write(tmp_cone.path(), step_cone).expect("write cone");
    let (cone_raw, _) = read_step_with_report(tmp_cone.path()).expect("read cone");
    let (cone_healed, _) = heal_body(&cone_raw, HealOptions::industrial()).expect("heal cone");
    validate(&cone_healed).expect("healed cone validates");
    let cone_tris = cadio_kernel::tessellate::tessellate(&cone_healed, Tolerance::default())
        .expect("tessellate cone");
    assert!(
        cadio_kernel::tessellate::is_closed(&cone_tris),
        "cone mesh must be closed"
    );
    let cone_vol = cadio_kernel::tessellate::mesh_volume(&cone_tris);
    let expected_cone_vol = (1.0 / 3.0) * PI * 25.0 * 5.0;
    assert!(
        (cone_vol - expected_cone_vol).abs() / expected_cone_vol < 0.05,
        "cone volume {cone_vol} vs expected {expected_cone_vol}"
    );

    // 4. Blind-hole plate: 20x20x10 block with cylindrical blind hole (r=3, depth=6 from z=10 to z=4).
    let step_blind_hole = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('independent blind hole plate'),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#10=DIRECTION('',(0.,0.,1.));
#11=DIRECTION('',(0.,0.,-1.));
#12=DIRECTION('',(1.,0.,0.));
#13=DIRECTION('',(-1.,0.,0.));
#14=DIRECTION('',(0.,1.,0.));
#15=DIRECTION('',(0.,-1.,0.));
#20=CARTESIAN_POINT('',(0.,0.,0.));
#21=CARTESIAN_POINT('',(0.,0.,10.));
#22=CARTESIAN_POINT('',(0.,0.,4.));
#23=CARTESIAN_POINT('',(0.,-10.,0.));
#24=CARTESIAN_POINT('',(10.,0.,0.));
#25=CARTESIAN_POINT('',(0.,10.,0.));
#26=CARTESIAN_POINT('',(-10.,0.,0.));
#30=AXIS2_PLACEMENT_3D('',#20,#10,#12);
#31=AXIS2_PLACEMENT_3D('',#21,#10,#12);
#32=AXIS2_PLACEMENT_3D('',#22,#10,#12);
#33=AXIS2_PLACEMENT_3D('',#23,#15,#12);
#34=AXIS2_PLACEMENT_3D('',#24,#12,#14);
#35=AXIS2_PLACEMENT_3D('',#25,#14,#13);
#36=AXIS2_PLACEMENT_3D('',#26,#13,#15);
#40=PLANE('',#30);
#41=PLANE('',#31);
#42=PLANE('',#32);
#43=PLANE('',#33);
#44=PLANE('',#34);
#45=PLANE('',#35);
#46=PLANE('',#36);
#47=CYLINDRICAL_SURFACE('',#32,3.);
#50=CARTESIAN_POINT('',(-10.,-10.,0.));
#51=CARTESIAN_POINT('',(10.,-10.,0.));
#52=CARTESIAN_POINT('',(10.,10.,0.));
#53=CARTESIAN_POINT('',(-10.,10.,0.));
#54=CARTESIAN_POINT('',(-10.,-10.,10.));
#55=CARTESIAN_POINT('',(10.,-10.,10.));
#56=CARTESIAN_POINT('',(10.,10.,10.));
#57=CARTESIAN_POINT('',(-10.,10.,10.));
#58=CARTESIAN_POINT('',(3.,0.,10.));
#59=CARTESIAN_POINT('',(3.,0.,4.));
#60=VERTEX_POINT('',#50);
#61=VERTEX_POINT('',#51);
#62=VERTEX_POINT('',#52);
#63=VERTEX_POINT('',#53);
#64=VERTEX_POINT('',#54);
#65=VERTEX_POINT('',#55);
#66=VERTEX_POINT('',#56);
#67=VERTEX_POINT('',#57);
#68=VERTEX_POINT('',#58);
#69=VERTEX_POINT('',#59);
#70=VECTOR('',#12,20.);
#71=VECTOR('',#14,20.);
#72=VECTOR('',#13,20.);
#73=VECTOR('',#15,20.);
#74=VECTOR('',#10,10.);
#80=LINE('',#50,#70);
#81=LINE('',#51,#71);
#82=LINE('',#52,#72);
#83=LINE('',#53,#73);
#84=LINE('',#54,#70);
#85=LINE('',#55,#71);
#86=LINE('',#56,#72);
#87=LINE('',#57,#73);
#88=LINE('',#50,#74);
#89=LINE('',#51,#74);
#90=LINE('',#52,#74);
#91=LINE('',#53,#74);
#92=CIRCLE('',#31,3.);
#93=CIRCLE('',#32,3.);
#100=EDGE_CURVE('',#60,#61,#80,.T.);
#101=EDGE_CURVE('',#61,#62,#81,.T.);
#102=EDGE_CURVE('',#62,#63,#82,.T.);
#103=EDGE_CURVE('',#63,#60,#83,.T.);
#104=EDGE_CURVE('',#64,#65,#84,.T.);
#105=EDGE_CURVE('',#65,#66,#85,.T.);
#106=EDGE_CURVE('',#66,#67,#86,.T.);
#107=EDGE_CURVE('',#67,#64,#87,.T.);
#108=EDGE_CURVE('',#60,#64,#88,.T.);
#109=EDGE_CURVE('',#61,#65,#89,.T.);
#110=EDGE_CURVE('',#62,#66,#90,.T.);
#111=EDGE_CURVE('',#63,#67,#91,.T.);
#112=EDGE_CURVE('',#68,#68,#92,.T.);
#113=EDGE_CURVE('',#69,#69,#93,.T.);
#120=ORIENTED_EDGE('',*,*,#100,.F.);
#121=ORIENTED_EDGE('',*,*,#103,.F.);
#122=ORIENTED_EDGE('',*,*,#102,.F.);
#123=ORIENTED_EDGE('',*,*,#101,.F.);
#124=EDGE_LOOP('',(#120,#121,#122,#123));
#125=FACE_OUTER_BOUND('',#124,.T.);
#126=ADVANCED_FACE('',(#125),#40,.F.);
#130=ORIENTED_EDGE('',*,*,#104,.T.);
#131=ORIENTED_EDGE('',*,*,#105,.T.);
#132=ORIENTED_EDGE('',*,*,#106,.T.);
#133=ORIENTED_EDGE('',*,*,#107,.T.);
#134=EDGE_LOOP('',(#130,#131,#132,#133));
#135=FACE_OUTER_BOUND('',#134,.T.);
#136=ORIENTED_EDGE('',*,*,#112,.F.);
#137=EDGE_LOOP('',(#136));
#138=FACE_BOUND('',#137,.T.);
#139=ADVANCED_FACE('',(#135,#138),#41,.T.);
#140=ORIENTED_EDGE('',*,*,#100,.T.);
#141=ORIENTED_EDGE('',*,*,#109,.T.);
#142=ORIENTED_EDGE('',*,*,#104,.F.);
#143=ORIENTED_EDGE('',*,*,#108,.F.);
#144=EDGE_LOOP('',(#140,#141,#142,#143));
#145=FACE_OUTER_BOUND('',#144,.T.);
#146=ADVANCED_FACE('',(#145),#43,.T.);
#150=ORIENTED_EDGE('',*,*,#101,.T.);
#151=ORIENTED_EDGE('',*,*,#110,.T.);
#152=ORIENTED_EDGE('',*,*,#105,.F.);
#153=ORIENTED_EDGE('',*,*,#109,.F.);
#154=EDGE_LOOP('',(#150,#151,#152,#153));
#155=FACE_OUTER_BOUND('',#154,.T.);
#156=ADVANCED_FACE('',(#155),#44,.T.);
#160=ORIENTED_EDGE('',*,*,#102,.T.);
#161=ORIENTED_EDGE('',*,*,#111,.T.);
#162=ORIENTED_EDGE('',*,*,#106,.F.);
#163=ORIENTED_EDGE('',*,*,#110,.F.);
#164=EDGE_LOOP('',(#160,#161,#162,#163));
#165=FACE_OUTER_BOUND('',#164,.T.);
#166=ADVANCED_FACE('',(#165),#45,.T.);
#170=ORIENTED_EDGE('',*,*,#103,.T.);
#171=ORIENTED_EDGE('',*,*,#108,.T.);
#172=ORIENTED_EDGE('',*,*,#107,.F.);
#173=ORIENTED_EDGE('',*,*,#111,.F.);
#174=EDGE_LOOP('',(#170,#171,#172,#173));
#175=FACE_OUTER_BOUND('',#174,.T.);
#176=ADVANCED_FACE('',(#175),#46,.T.);
#180=ORIENTED_EDGE('',*,*,#112,.T.);
#181=EDGE_LOOP('',(#180));
#182=FACE_OUTER_BOUND('',#181,.T.);
#183=ORIENTED_EDGE('',*,*,#113,.F.);
#184=EDGE_LOOP('',(#183));
#185=FACE_BOUND('',#184,.T.);
#186=ADVANCED_FACE('',(#182,#185),#47,.F.);
#190=ORIENTED_EDGE('',*,*,#113,.T.);
#191=EDGE_LOOP('',(#190));
#192=FACE_OUTER_BOUND('',#191,.T.);
#193=ADVANCED_FACE('',(#192),#42,.T.);
#200=CLOSED_SHELL('',(#126,#139,#146,#156,#166,#176,#186,#193));
#201=MANIFOLD_SOLID_BREP('',#200);
ENDSEC;
END-ISO-10303-21;
";
    let tmp_hole = TempFile::new("blind_hole_plate.step");
    std::fs::write(tmp_hole.path(), step_blind_hole).expect("write blind hole");
    let (hole_raw, _) = read_step_with_report(tmp_hole.path()).expect("read blind hole");
    let (hole_healed, _) =
        heal_body(&hole_raw, HealOptions::industrial()).expect("heal blind hole");
    validate(&hole_healed).expect("healed blind hole validates");
    let hole_tris = cadio_kernel::tessellate::tessellate(&hole_healed, Tolerance::default())
        .expect("tessellate blind hole");
    assert!(
        cadio_kernel::tessellate::is_closed(&hole_tris),
        "blind hole mesh must be closed"
    );
    let hole_vol = cadio_kernel::tessellate::mesh_volume(&hole_tris);
    let expected_hole_vol = 20.0 * 20.0 * 10.0 - PI * 9.0 * 6.0;
    assert!(
        (hole_vol - expected_hole_vol).abs() / expected_hole_vol < 0.02,
        "blind hole volume {hole_vol} vs expected {expected_hole_vol}"
    );
}

#[test]
fn corpus_g_dirty_synthetic_step_heal_to_secondary_boolean_cut() {
    // Dirty synthetic STEP: 20x10x10 block with unshared boundary edges (open shell),
    // healed via HealOptions::industrial() -> cut_through_hole -> validate + closed tessellate.
    let block = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("block");
    // Introduce open seams in the input file, after writing the intact block.
    let mut dirty_step = step_text(&block, Unit::Millimetre).expect("step text");
    let first_face_edges: Vec<_> = dirty_step
        .lines()
        .filter(|line| line.contains("=ORIENTED_EDGE("))
        .take(4)
        .map(|line| line.split(',').nth(3).expect("edge").to_owned())
        .collect();
    assert_eq!(first_face_edges.len(), 4);
    for (index, edge) in first_face_edges.iter().enumerate() {
        let copy = format!("#{}", 1000 + index);
        let record = dirty_step
            .lines()
            .find(|line| line.starts_with(&format!("{edge}=EDGE_CURVE(")))
            .expect("edge definition");
        let pair = format!("{record}\n{}", record.replacen(edge, &copy, 1));
        dirty_step = dirty_step.replacen(record, &pair, 1).replacen(
            &format!("*,*,{edge},"),
            &format!("*,*,{copy},"),
            1,
        );
    }
    let tmp = TempFile::new("dirty_block.step");
    std::fs::write(tmp.path(), dirty_step).expect("write dirty step");

    let (imported, report) = read_step_with_report(tmp.path()).expect("read dirty step");
    assert!(!report.diagnostic.closed);
    assert_eq!(report.diagnostic.open_edges, 8);
    assert!(step_text(&imported, Unit::Millimetre).is_err());
    let (healed, heal_report) =
        heal_body(&imported, HealOptions::industrial()).expect("heal dirty block");
    assert!(heal_report.sewn_edges > 0, "expected sewn edges");
    validate(&healed).expect("healed block validates");

    let cut =
        cut_through_hole(&healed, Hole::at(0.0, 0.0, 2.0)).expect("secondary cut_through_hole");
    validate(&cut).expect("cut block validates");
    let tris = cadio_kernel::tessellate::tessellate(&cut, Tolerance::default())
        .expect("tessellate cut block");
    assert!(
        cadio_kernel::tessellate::is_closed(&tris),
        "cut block mesh must be closed"
    );
    let vol = mass::volume(&cut);
    let expected = 20.0 * 10.0 * 10.0 - PI * 4.0 * 10.0;
    assert!(
        (vol - expected).abs() < 1e-3,
        "cut volume {vol} vs expected {expected}"
    );
}

#[test]
fn corpus_h_planar_multi_face_bound_hole_before_outer_closes() {
    // Self-authored synthetic solid whose top planar face exports ALL bounds as `FACE_BOUND`
    // (zero `FACE_OUTER_BOUND`s) and lists the smaller circular hole bound BEFORE the larger
    // outer rectangular bound.
    let step = "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Planar multi-FACE_BOUND hole-first blind pocket'),'2;1');
FILE_NAME('multi_face_bound.step','2026-12-01T00:00:00',('Cadio'),('Cadio'),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));
ENDSEC;
DATA;
#1=APPLICATION_CONTEXT('core data for automotive mechanical design processes');
#2=PRODUCT_CONTEXT('',#1,'mechanical');
#3=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');
#4=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#5=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#6=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());
#7=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#8))GLOBAL_UNIT_ASSIGNED_CONTEXT((#4,#5,#6))REPRESENTATION_CONTEXT('',''));
#8=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-07),#4,'','');
#9=PRODUCT('Plate','Plate','',(#2));
#10=PRODUCT_DEFINITION_FORMATION('','',#9);
#11=PRODUCT_DEFINITION('design','',#10,#3);
#12=PRODUCT_DEFINITION_SHAPE('','',#11);
#13=SHAPE_DEFINITION_REPRESENTATION(#12,#14);
#14=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#20,#201),#7);
#202=DIRECTION('',(0.,0.,1.));
#203=DIRECTION('',(0.,0.,-1.));
#204=DIRECTION('',(1.,0.,0.));
#205=DIRECTION('',(-1.,0.,0.));
#206=DIRECTION('',(0.,1.,0.));
#207=DIRECTION('',(0.,-1.,0.));
#20=CARTESIAN_POINT('',(0.,0.,0.));
#21=CARTESIAN_POINT('',(0.,0.,10.));
#22=CARTESIAN_POINT('',(0.,0.,4.));
#23=CARTESIAN_POINT('',(0.,-10.,0.));
#24=CARTESIAN_POINT('',(10.,0.,0.));
#25=CARTESIAN_POINT('',(0.,10.,0.));
#26=CARTESIAN_POINT('',(-10.,0.,0.));
#30=AXIS2_PLACEMENT_3D('',#20,#203,#204);
#31=AXIS2_PLACEMENT_3D('',#21,#202,#204);
#32=AXIS2_PLACEMENT_3D('',#22,#202,#204);
#33=AXIS2_PLACEMENT_3D('',#23,#207,#204);
#34=AXIS2_PLACEMENT_3D('',#24,#204,#206);
#35=AXIS2_PLACEMENT_3D('',#25,#206,#205);
#36=AXIS2_PLACEMENT_3D('',#26,#205,#207);
#40=PLANE('',#30);
#41=PLANE('',#31);
#42=PLANE('',#32);
#43=PLANE('',#33);
#44=PLANE('',#34);
#45=PLANE('',#35);
#46=PLANE('',#36);
#47=CYLINDRICAL_SURFACE('',#32,3.);
#50=CARTESIAN_POINT('',(-10.,-10.,0.));
#51=CARTESIAN_POINT('',(10.,-10.,0.));
#52=CARTESIAN_POINT('',(10.,10.,0.));
#53=CARTESIAN_POINT('',(-10.,10.,0.));
#54=CARTESIAN_POINT('',(-10.,-10.,10.));
#55=CARTESIAN_POINT('',(10.,-10.,10.));
#56=CARTESIAN_POINT('',(10.,10.,10.));
#57=CARTESIAN_POINT('',(-10.,10.,10.));
#58=CARTESIAN_POINT('',(3.,0.,10.));
#59=CARTESIAN_POINT('',(3.,0.,4.));
#60=VERTEX_POINT('',#50);
#61=VERTEX_POINT('',#51);
#62=VERTEX_POINT('',#52);
#63=VERTEX_POINT('',#53);
#64=VERTEX_POINT('',#54);
#65=VERTEX_POINT('',#55);
#66=VERTEX_POINT('',#56);
#67=VERTEX_POINT('',#57);
#68=VERTEX_POINT('',#58);
#69=VERTEX_POINT('',#59);
#70=VECTOR('',#204,20.);
#71=VECTOR('',#206,20.);
#72=VECTOR('',#205,20.);
#73=VECTOR('',#207,20.);
#74=VECTOR('',#202,10.);
#80=LINE('',#50,#70);
#81=LINE('',#51,#71);
#82=LINE('',#52,#72);
#83=LINE('',#53,#73);
#84=LINE('',#54,#70);
#85=LINE('',#55,#71);
#86=LINE('',#56,#72);
#87=LINE('',#57,#73);
#88=LINE('',#50,#74);
#89=LINE('',#51,#74);
#90=LINE('',#52,#74);
#91=LINE('',#53,#74);
#92=CIRCLE('',#31,3.);
#93=CIRCLE('',#32,3.);
#100=EDGE_CURVE('',#60,#61,#80,.T.);
#101=EDGE_CURVE('',#61,#62,#81,.T.);
#102=EDGE_CURVE('',#62,#63,#82,.T.);
#103=EDGE_CURVE('',#63,#60,#83,.T.);
#104=EDGE_CURVE('',#64,#65,#84,.T.);
#105=EDGE_CURVE('',#65,#66,#85,.T.);
#106=EDGE_CURVE('',#66,#67,#86,.T.);
#107=EDGE_CURVE('',#67,#64,#87,.T.);
#108=EDGE_CURVE('',#60,#64,#88,.T.);
#109=EDGE_CURVE('',#61,#65,#89,.T.);
#110=EDGE_CURVE('',#62,#66,#90,.T.);
#111=EDGE_CURVE('',#63,#67,#91,.T.);
#112=EDGE_CURVE('',#68,#68,#92,.T.);
#113=EDGE_CURVE('',#69,#69,#93,.T.);
#120=ORIENTED_EDGE('',*,*,#100,.F.);
#121=ORIENTED_EDGE('',*,*,#103,.F.);
#122=ORIENTED_EDGE('',*,*,#102,.F.);
#123=ORIENTED_EDGE('',*,*,#101,.F.);
#124=EDGE_LOOP('',(#120,#121,#122,#123));
#125=FACE_BOUND('',#124,.T.);
#126=ADVANCED_FACE('',(#125),#40,.F.);
#130=ORIENTED_EDGE('',*,*,#104,.T.);
#131=ORIENTED_EDGE('',*,*,#105,.T.);
#132=ORIENTED_EDGE('',*,*,#106,.T.);
#133=ORIENTED_EDGE('',*,*,#107,.T.);
#134=EDGE_LOOP('',(#130,#131,#132,#133));
#135=FACE_BOUND('',#134,.T.);
#136=ORIENTED_EDGE('',*,*,#112,.F.);
#137=EDGE_LOOP('',(#136));
#138=FACE_BOUND('',#137,.T.);
#139=ADVANCED_FACE('',(#138,#135),#41,.T.);
#140=ORIENTED_EDGE('',*,*,#100,.T.);
#141=ORIENTED_EDGE('',*,*,#109,.T.);
#142=ORIENTED_EDGE('',*,*,#104,.F.);
#143=ORIENTED_EDGE('',*,*,#108,.F.);
#144=EDGE_LOOP('',(#140,#141,#142,#143));
#145=FACE_BOUND('',#144,.T.);
#146=ADVANCED_FACE('',(#145),#43,.T.);
#150=ORIENTED_EDGE('',*,*,#101,.T.);
#151=ORIENTED_EDGE('',*,*,#110,.T.);
#152=ORIENTED_EDGE('',*,*,#105,.F.);
#153=ORIENTED_EDGE('',*,*,#109,.F.);
#154=EDGE_LOOP('',(#150,#151,#152,#153));
#155=FACE_BOUND('',#154,.T.);
#156=ADVANCED_FACE('',(#155),#44,.T.);
#160=ORIENTED_EDGE('',*,*,#102,.T.);
#161=ORIENTED_EDGE('',*,*,#111,.T.);
#162=ORIENTED_EDGE('',*,*,#106,.F.);
#163=ORIENTED_EDGE('',*,*,#110,.F.);
#164=EDGE_LOOP('',(#160,#161,#162,#163));
#165=FACE_BOUND('',#164,.T.);
#166=ADVANCED_FACE('',(#165),#45,.T.);
#170=ORIENTED_EDGE('',*,*,#103,.T.);
#171=ORIENTED_EDGE('',*,*,#108,.T.);
#172=ORIENTED_EDGE('',*,*,#107,.F.);
#173=ORIENTED_EDGE('',*,*,#111,.F.);
#174=EDGE_LOOP('',(#170,#171,#172,#173));
#175=FACE_BOUND('',#174,.T.);
#176=ADVANCED_FACE('',(#175),#46,.T.);
#180=ORIENTED_EDGE('',*,*,#112,.T.);
#181=EDGE_LOOP('',(#180));
#182=FACE_BOUND('',#181,.T.);
#183=ORIENTED_EDGE('',*,*,#113,.F.);
#184=EDGE_LOOP('',(#183));
#185=FACE_BOUND('',#184,.T.);
#186=ADVANCED_FACE('',(#182,#185),#47,.F.);
#190=ORIENTED_EDGE('',*,*,#113,.T.);
#191=EDGE_LOOP('',(#190));
#192=FACE_BOUND('',#191,.T.);
#193=ADVANCED_FACE('',(#192),#42,.T.);
#200=CLOSED_SHELL('',(#126,#139,#146,#156,#166,#176,#186,#193));
#201=MANIFOLD_SOLID_BREP('',#200);
ENDSEC;
END-ISO-10303-21;
";
    let tmp = TempFile::new("multi_face_bound.step");
    std::fs::write(tmp.path(), step).expect("write multi_face_bound step");

    let (raw, _) = read_step_with_report(tmp.path()).expect("read multi_face_bound step");
    let holed_face = raw.shells[0]
        .faces
        .iter()
        .find(|f| f.loops.len() == 2)
        .expect("planar face with 2 loops");
    assert!(
        !holed_face.loops[0].internal && holed_face.loops[0].coedges.len() == 4,
        "largest loop (4-edge outer rectangle) must be rotated to index 0 with internal=false"
    );
    assert!(
        holed_face.loops[1].internal && holed_face.loops[1].coedges.len() == 1,
        "smaller circular hole loop must be marked internal=true"
    );

    let (healed, _) = heal_body(&raw, HealOptions::industrial()).expect("heal multi_face_bound");
    validate(&healed).expect("healed multi_face_bound validates");
    let tris = cadio_kernel::tessellate::tessellate(&healed, Tolerance::default())
        .expect("tessellate multi_face_bound");
    assert!(
        cadio_kernel::tessellate::is_closed(&tris),
        "multi_face_bound mesh must be closed"
    );
    let vol = cadio_kernel::tessellate::mesh_volume(&tris);
    let expected = 20.0 * 20.0 * 10.0 - PI * 9.0 * 6.0;
    assert!(
        (vol - expected).abs() / expected < 0.02,
        "multi_face_bound volume {vol} vs expected {expected}"
    );
}

#[test]
fn untrimmed_non_periodic_nurbs_face_tessellates_watertight_across_step_roundtrip() {
    let mut body = extrude(
        &Profile::rectangle(10.0, 8.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("extrude box");

    let top_face_idx = body.shells[0]
        .faces
        .iter()
        .position(|face| {
            matches!(
                body.surface(face.surface),
                Some(SurfaceDef::Plane { normal, .. }) if normal.z > 0.9
            )
        })
        .expect("top +Z planar face");

    let nurbs = cadio_model::NurbsSurface {
        degree_u: 1,
        degree_v: 1,
        control: vec![
            vec![Point3::new(-5.0, -4.0, 3.0), Point3::new(-5.0, 4.0, 3.0)],
            vec![Point3::new(5.0, -4.0, 3.0), Point3::new(5.0, 4.0, 3.0)],
        ],
        weights: vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        knots_u: vec![0.0, 0.0, 1.0, 1.0],
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
    };
    let top_surf_id = body.shells[0].faces[top_face_idx].surface;
    body.surfaces[top_surf_id.0] = SurfaceDef::Nurbs(Box::new(nurbs));
    body.shells[0].faces[top_face_idx].sense = Sense::Forward;
    body.shells[0].faces[top_face_idx].domain = None;
    for loop_ in &mut body.shells[0].faces[top_face_idx].loops {
        for coedge in &mut loop_.coedges {
            coedge.pcurve = None;
        }
    }

    let tmp = TempFile::new("untrimmed_nurbs_cap.step");
    write_step(tmp.path(), &body, Unit::Millimetre).expect("write step");
    let (imported, report) = read_step_with_report(tmp.path()).expect("read step");
    assert!(report.diagnostic.closed, "imported shell must be closed");
    validate(&imported).expect("imported body validates");

    let tris = cadio_kernel::tessellate::tessellate(&imported, imported.tolerance)
        .expect("tessellate imported body");
    assert!(
        cadio_kernel::tessellate::is_closed(&tris),
        "untrimmed non-periodic NURBS face must share boundary vertices with adjacent planes"
    );
    let vol = cadio_kernel::tessellate::mesh_volume(&tris);
    assert!(
        (vol - 480.0).abs() < 1e-3,
        "expected volume 480.0, got {vol}"
    );
}

#[test]
fn corpus_f_holed_bspline_cap_secondary_fillet_roundtrip() {
    let tol = Tolerance::default();
    let plate = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("plate");
    let mut bored = cut_through_hole(&plate, Hole::at(0.0, 0.0, 3.0)).expect("bore");
    bored.sweep = None;

    let top_face_idx = bored.shells[0]
        .faces
        .iter()
        .position(|face| {
            matches!(
                bored.surface(face.surface),
                Some(SurfaceDef::Plane { normal, .. }) if normal.z > 0.9
            )
        })
        .expect("top +Z planar face");
    let nurbs = cadio_model::NurbsSurface {
        degree_u: 1,
        degree_v: 1,
        control: vec![
            vec![Point3::new(-10.0, -5.0, 5.0), Point3::new(-10.0, 5.0, 5.0)],
            vec![Point3::new(10.0, -5.0, 5.0), Point3::new(10.0, 5.0, 5.0)],
        ],
        weights: vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        knots_u: vec![0.0, 0.0, 1.0, 1.0],
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
    };
    let top_surf_id = bored.shells[0].faces[top_face_idx].surface;
    bored.surfaces[top_surf_id.0] = SurfaceDef::Nurbs(Box::new(nurbs));
    bored.shells[0].faces[top_face_idx].sense = Sense::Forward;
    bored.shells[0].faces[top_face_idx].domain = None;
    for loop_ in &mut bored.shells[0].faces[top_face_idx].loops {
        for coedge in &mut loop_.coedges {
            coedge.pcurve = None;
        }
    }

    let tmp = TempFile::new("holed_bspline_cap_fillet.step");
    write_step(tmp.path(), &bored, Unit::Millimetre).expect("write step");
    let (imported, report) = read_step_with_report(tmp.path()).expect("read step");
    assert!(report.diagnostic.closed, "imported shell must be closed");
    validate(&imported).expect("imported body validates");

    // Fillet a bottom edge on the holed planar cap (mirrors step_corpus_bench secondary edit probe).
    let bot_edge = imported
        .edges
        .iter()
        .find(|e| {
            let p0 = imported.vertex(e.vertices[0]).unwrap().point;
            let p1 = imported.vertex(e.vertices[1]).unwrap().point;
            (p0.z - (-5.0)).abs() < 1e-6
                && (p1.z - (-5.0)).abs() < 1e-6
                && (p0.y - (-5.0)).abs() < 1e-6
                && (p1.y - (-5.0)).abs() < 1e-6
                && p0.distance(p1) > 15.0
        })
        .expect("bottom front edge")
        .id;
    let res = fillet_edges(&imported, &[bot_edge], 1.0, imported.tolerance)
        .expect("secondary fillet on holed bspline-cap STEP import");
    validate(&res.body).expect("filleted body validates");
    let tris = cadio_kernel::tessellate::tessellate(&res.body, res.body.tolerance)
        .expect("tessellate filleted body");
    assert!(
        cadio_kernel::tessellate::is_closed(&tris),
        "filleted body must remain watertight"
    );
    let expected_vol = 2000.0 - PI * 9.0 * 10.0 - 20.0 * 1.0 * (1.0 - PI / 4.0);
    let actual_vol = mass::volume(&res.body);
    assert!(
        (actual_vol - expected_vol).abs() < 1e-2,
        "volume {actual_vol} vs {expected_vol}"
    );
}
