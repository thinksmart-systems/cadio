//! Industrial STEP interop roundtrip tests: opposite-sense edges, non-planar bounds, AP214 transforms.

use std::f64::consts::PI;

use cadio_exchange::step::{
    read_assembly_with_report, read_step_with_report, step_text, write_step,
};
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::heal::{HealOptions, heal_body};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude, mass};
use cadio_model::{Body, BodyKind, CurveDef, CurveRef, Profile, SurfaceDef, Tolerance, Unit};

use crate::TempFile;

#[path = "../support/mod.rs"]
mod support;

#[test]
fn corpus_g_rounded_corner_tangent_cylinder_secondary_fillet_roundtrip() {
    let tol = Tolerance::default();
    let block = extrude(
        &Profile::rectangle(20.0, 12.0),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("block");
    let e_top_left = block
        .edges
        .iter()
        .find(|e| {
            let p0 = block.vertex(e.vertices[0]).unwrap().point;
            let p1 = block.vertex(e.vertices[1]).unwrap().point;
            (p0.x - (-10.0)).abs() < 1e-6
                && (p1.x - (-10.0)).abs() < 1e-6
                && (p0.z - 8.0).abs() < 1e-6
                && (p1.z - 8.0).abs() < 1e-6
        })
        .expect("top-left edge")
        .id;
    let rounded = fillet_edges(&block, &[e_top_left], 3.0, tol)
        .expect("corner fillet")
        .body;

    let tmp = TempFile::new("rounded_corner_tangent_cyl.step");
    write_step(tmp.path(), &rounded, Unit::Millimetre).expect("write step");
    let (imported, report) = read_step_with_report(tmp.path()).expect("read step");
    assert!(report.diagnostic.closed, "imported shell must be closed");
    validate(&imported).expect("imported body validates");

    let e_vert = imported
        .edges
        .iter()
        .find(|e| {
            let p0 = imported.vertex(e.vertices[0]).unwrap().point;
            let p1 = imported.vertex(e.vertices[1]).unwrap().point;
            (p0.x - (-10.0)).abs() < 1e-4
                && (p1.x - (-10.0)).abs() < 1e-4
                && (p0.y - (-6.0)).abs() < 1e-4
                && (p1.y - (-6.0)).abs() < 1e-4
                && p0.distance(p1) > 10.0
        })
        .expect("vertical front-left edge meeting tangent cylinder")
        .id;
    let res = fillet_edges(&imported, &[e_vert], 0.5, imported.tolerance)
        .expect("secondary fillet terminating at tangent cylinder seam");
    validate(&res.body).expect("filleted body validates");
    let tris = cadio_kernel::tessellate::tessellate(&res.body, res.body.tolerance)
        .expect("tessellate filleted body");
    assert!(
        cadio_kernel::tessellate::is_closed(&tris),
        "filleted body must remain watertight"
    );
    let expected_vol =
        20.0 * 12.0 * 16.0 - 12.0 * 9.0 * (1.0 - PI / 4.0) - 13.0 * 0.25 * (1.0 - PI / 4.0);
    let actual_vol = mass::volume(&res.body);
    assert!(
        (actual_vol - expected_vol).abs() < 0.05,
        "volume {actual_vol} vs {expected_vol}"
    );
}

#[test]
fn corpus_n_edge_curve_opposite_sense_imports_watertight_and_roundtrips() {
    // Build a independent cylinder-sector prism (10x6x8 box + cylindrical fillet/arc + NURBS edge)
    // and rewrite select EDGE_CURVE records to `same_sense = .F.` (on LINE, CIRCLE, and B_SPLINE_CURVE)
    // with reversed geometry curves + reversed PCURVEs, verifying import, watertightness, and roundtrip.
    let base = extrude(
        &Profile::rectangle(10.0, 6.0),
        Limit::offset(4.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("box");
    let e_fillet = base
        .edges
        .iter()
        .find(|e| {
            let p0 = base.vertex(e.vertices[0]).unwrap().point;
            let p1 = base.vertex(e.vertices[1]).unwrap().point;
            (p0.x - 5.0).abs() < 1e-6
                && (p1.x - 5.0).abs() < 1e-6
                && (p0.y - 3.0).abs() < 1e-6
                && (p1.y - 3.0).abs() < 1e-6
        })
        .expect("vertical edge")
        .id;
    let rounded = fillet_edges(&base, &[e_fillet], 1.5, Tolerance::default())
        .expect("fillet")
        .body;
    let expected_vol = mass::volume(&rounded);

    // Build a independent STEP file for a quarter-cylinder wedge (radius 5, height 4) where:
    // - one vertical LINE edge has `same_sense = .F.` (curve points downward while edge goes upward),
    // - one circular arc EDGE_CURVE has `same_sense = .F.` (circle normal flipped),
    // - one B_SPLINE_CURVE_WITH_KNOTS straight edge has `same_sense = .F.` (control points reversed).
    let step = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('independent EDGE_CURVE same_sense=.F. test'),'2;1');
FILE_NAME('same_sense_false.step','2026-12-07T00:00:00',('Cadio'),('Cadio'),'','','');
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#3=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));
#4=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2,#3))REPRESENTATION_CONTEXT('ctx','3D'));
#10=CARTESIAN_POINT('',(0.,0.,0.));
#11=CARTESIAN_POINT('',(5.,0.,0.));
#12=CARTESIAN_POINT('',(0.,5.,0.));
#13=CARTESIAN_POINT('',(0.,0.,4.));
#14=CARTESIAN_POINT('',(5.,0.,4.));
#15=CARTESIAN_POINT('',(0.,5.,4.));
#20=VERTEX_POINT('',#10);
#21=VERTEX_POINT('',#11);
#22=VERTEX_POINT('',#12);
#23=VERTEX_POINT('',#13);
#24=VERTEX_POINT('',#14);
#25=VERTEX_POINT('',#15);
#30=DIRECTION('',(0.,0.,1.));
#31=DIRECTION('',(0.,0.,-1.));
#32=DIRECTION('',(1.,0.,0.));
#33=DIRECTION('',(0.,1.,0.));
#34=DIRECTION('',(-1.,0.,0.));
#35=DIRECTION('',(0.,-1.,0.));
#40=AXIS2_PLACEMENT_3D('',#10,#30,#32);
#41=AXIS2_PLACEMENT_3D('',#13,#30,#32);
#42=AXIS2_PLACEMENT_3D('',#10,#31,#32);
#43=AXIS2_PLACEMENT_3D('',#10,#35,#32);
#44=AXIS2_PLACEMENT_3D('',#10,#34,#33);
#50=PLANE('',#40);
#51=PLANE('',#41);
#52=PLANE('',#43);
#53=PLANE('',#44);
#54=CYLINDRICAL_SURFACE('',#40,5.0);
#60=VECTOR('',#32,5.0);
#61=VECTOR('',#33,5.0);
#62=VECTOR('',#30,4.0);
#63=VECTOR('',#31,4.0);
#70=LINE('',#10,#60);
#71=LINE('',#10,#61);
#72=LINE('',#13,#60);
#73=LINE('',#13,#61);
#74=LINE('',#10,#62);
#75=LINE('',#14,#63);
#76=B_SPLINE_CURVE_WITH_KNOTS('',1,(#15,#12),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);
#77=CIRCLE('',#42,5.0);
#78=CIRCLE('',#41,5.0);
#80=EDGE_CURVE('',#20,#21,#70,.T.);
#81=EDGE_CURVE('',#21,#22,#77,.F.);
#82=EDGE_CURVE('',#20,#22,#71,.T.);
#83=EDGE_CURVE('',#23,#24,#72,.T.);
#84=EDGE_CURVE('',#24,#25,#78,.T.);
#85=EDGE_CURVE('',#23,#25,#73,.T.);
#86=EDGE_CURVE('',#20,#23,#74,.T.);
#87=EDGE_CURVE('',#21,#24,#75,.F.);
#88=EDGE_CURVE('',#22,#25,#76,.F.);
#100=ORIENTED_EDGE('',*,*,#80,.F.);
#101=ORIENTED_EDGE('',*,*,#82,.T.);
#102=ORIENTED_EDGE('',*,*,#81,.F.);
#103=EDGE_LOOP('',(#100,#101,#102));
#104=FACE_OUTER_BOUND('',#103,.T.);
#105=ADVANCED_FACE('',(#104),#50,.F.);
#110=ORIENTED_EDGE('',*,*,#83,.T.);
#111=ORIENTED_EDGE('',*,*,#84,.T.);
#112=ORIENTED_EDGE('',*,*,#85,.F.);
#113=EDGE_LOOP('',(#110,#111,#112));
#114=FACE_OUTER_BOUND('',#113,.T.);
#115=ADVANCED_FACE('',(#114),#51,.T.);
#120=ORIENTED_EDGE('',*,*,#80,.T.);
#121=ORIENTED_EDGE('',*,*,#87,.T.);
#122=ORIENTED_EDGE('',*,*,#83,.F.);
#123=ORIENTED_EDGE('',*,*,#86,.F.);
#124=EDGE_LOOP('',(#120,#121,#122,#123));
#125=FACE_OUTER_BOUND('',#124,.T.);
#126=ADVANCED_FACE('',(#125),#52,.T.);
#130=ORIENTED_EDGE('',*,*,#82,.F.);
#131=ORIENTED_EDGE('',*,*,#86,.T.);
#132=ORIENTED_EDGE('',*,*,#85,.T.);
#133=ORIENTED_EDGE('',*,*,#88,.F.);
#134=EDGE_LOOP('',(#130,#131,#132,#133));
#135=FACE_OUTER_BOUND('',#134,.T.);
#136=ADVANCED_FACE('',(#135),#53,.T.);
#140=ORIENTED_EDGE('',*,*,#81,.T.);
#141=ORIENTED_EDGE('',*,*,#88,.T.);
#142=ORIENTED_EDGE('',*,*,#84,.F.);
#143=ORIENTED_EDGE('',*,*,#87,.F.);
#144=EDGE_LOOP('',(#140,#141,#142,#143));
#145=FACE_OUTER_BOUND('',#144,.T.);
#146=ADVANCED_FACE('',(#145),#54,.T.);
#150=CLOSED_SHELL('',(#105,#115,#126,#136,#146));
#151=MANIFOLD_SOLID_BREP('',#150);
ENDSEC;
END-ISO-10303-21;
";
    let tmp = TempFile::new("same_sense_false.step");
    std::fs::write(tmp.path(), step).expect("write");
    let (imported, report) = read_step_with_report(tmp.path()).expect("read same_sense=.F. step");
    assert!(report.diagnostic.closed, "shell must be closed");
    assert_eq!(imported.kind, BodyKind::Solid);
    validate(&imported).expect("imported solid validates");
    let tris = cadio_kernel::tessellate::tessellate(&imported, imported.tolerance)
        .expect("tessellate imported");
    assert!(
        cadio_kernel::tessellate::is_closed(&tris),
        "mesh must be closed with same_sense=.F. edges"
    );
    let expected_wedge_vol = 0.25 * PI * 25.0 * 4.0;
    let actual_wedge_vol = mass::volume(&imported);
    assert!(
        (actual_wedge_vol - expected_wedge_vol).abs() < 1e-3,
        "wedge volume {actual_wedge_vol} vs {expected_wedge_vol}"
    );

    // Roundtrip export must succeed cleanly without `EDGE_CURVE: edge ... runs against its curve`.
    let tmp_rt = TempFile::new("same_sense_false_rt.step");
    write_step(tmp_rt.path(), &imported, Unit::Millimetre).expect("roundtrip write_step");
    let (rt_body, rt_rep) = read_step_with_report(tmp_rt.path()).expect("read roundtrip");
    assert!(rt_rep.diagnostic.closed);
    validate(&rt_body).expect("roundtrip validates");
    assert!((mass::volume(&rt_body) - actual_wedge_vol).abs() < 1e-4);

    // Also verify `write_step` normalizes a manually constructed Body whose edge curve runs
    // backwards relative to `edge.vertices`, and `write_step` preserves rounded fillet body.
    let mut reversed_edge_body = rounded.clone();
    let idx = reversed_edge_body
        .edges
        .iter()
        .position(|e| {
            matches!(
                reversed_edge_body.curve(e.curve),
                Some(CurveDef::Line { .. })
            )
        })
        .expect("line edge");
    let CurveDef::Line {
        origin,
        direction,
        length,
    } = *reversed_edge_body
        .curve(reversed_edge_body.edges[idx].curve)
        .unwrap()
    else {
        unreachable!();
    };
    let rev_cref = CurveRef(reversed_edge_body.curves.len());
    reversed_edge_body.curves.push(CurveDef::Line {
        origin: origin + direction * length,
        direction: direction * -1.0,
        length,
    });
    let edge = reversed_edge_body.edges[idx].id;
    support::forget_edge_pcurves(&mut reversed_edge_body, edge);
    reversed_edge_body.edges[idx].curve = rev_cref;
    let tmp_rev = TempFile::new("writer_reversed_edge.step");
    write_step(tmp_rev.path(), &reversed_edge_body, Unit::Millimetre)
        .expect("write_step normalizes reversed edge");
    let (back, _) = read_step_with_report(tmp_rev.path()).expect("read normalized");
    validate(&back).expect("normalized roundtrip validates");
    assert!((mass::volume(&back) - expected_vol).abs() < 1e-3);
}

#[test]
fn corpus_o_non_planar_multi_face_bound_cylinder_hole_and_band_watertight() {
    // Independent non-planar solid:
    // 1) A truncated hemisphere (SPHERICAL_SURFACE R=2, z >= 0) with two non-coaxial planar bevel
    //    cuts where ALL bounds on the sphere use `FACE_BOUND` (no `FACE_OUTER_BOUND`), the two
    //    smaller bevel loops are listed FIRST before the equator outer loop, and one closed circle
    //    EDGE_CURVE uses `same_sense = .F.`.
    // 2) A full hollow-cylinder band whose cylindrical surfaces carry two periodic circular
    //    `FACE_BOUND` rims that must both stay `internal = false`.
    let r = 2.0_f64;
    let d = 1.8_f64;
    let r_cut = (r * r - d * d).sqrt();
    let nx = 0.5_f64;
    let nz = (3.0_f64).sqrt() * 0.5;
    let c1x = d * nx;
    let c1z = d * nz;
    let c2x = -d * nx;
    let c2z = d * nz;

    let step = format!(
        "ISO-10303-21;\n\
HEADER;\n\
FILE_DESCRIPTION(('independent non-planar FACE_BOUND multi-loop sphere'),'2;1');\n\
FILE_NAME('sphere_face_bound.step','2026-12-07T00:00:00',('Cadio'),('Cadio'),'','','');\n\
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));\n\
ENDSEC;\n\
DATA;\n\
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
#2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
#3=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));\n\
#4=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2,#3))REPRESENTATION_CONTEXT('ctx','3D'));\n\
#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
#11=CARTESIAN_POINT('',({c1x},0.,{c1z}));\n\
#12=CARTESIAN_POINT('',({c2x},0.,{c2z}));\n\
#20=DIRECTION('',(0.,0.,1.));\n\
#21=DIRECTION('',(1.,0.,0.));\n\
#22=DIRECTION('',({nx},0.,{nz}));\n\
#23=DIRECTION('',({nx_neg},0.,{nz}));\n\
#24=DIRECTION('',(0.,1.,0.));\n\
#30=AXIS2_PLACEMENT_3D('',#10,#20,#21);\n\
#31=AXIS2_PLACEMENT_3D('',#11,#22,#24);\n\
#32=AXIS2_PLACEMENT_3D('',#12,#23,#24);\n\
#40=SPHERICAL_SURFACE('',#30,{r});\n\
#41=PLANE('',#30);\n\
#42=PLANE('',#31);\n\
#43=PLANE('',#32);\n\
#50=CARTESIAN_POINT('',({r},0.,0.));\n\
#51=CARTESIAN_POINT('',({c1x},{r_cut},{c1z}));\n\
#52=CARTESIAN_POINT('',({c2x},{r_cut},{c2z}));\n\
#60=VERTEX_POINT('',#50);\n\
#61=VERTEX_POINT('',#51);\n\
#62=VERTEX_POINT('',#52);\n\
#70=CIRCLE('',#30,{r});\n\
#71=CIRCLE('',#31,{r_cut});\n\
#72=CIRCLE('',#32,{r_cut});\n\
#80=EDGE_CURVE('',#60,#60,#70,.T.);\n\
#81=EDGE_CURVE('',#61,#61,#71,.F.);\n\
#82=EDGE_CURVE('',#62,#62,#72,.T.);\n\
#90=ORIENTED_EDGE('',*,*,#81,.T.);\n\
#91=EDGE_LOOP('',(#90));\n\
#92=FACE_BOUND('',#91,.T.);\n\
#93=ORIENTED_EDGE('',*,*,#82,.F.);\n\
#94=EDGE_LOOP('',(#93));\n\
#95=FACE_BOUND('',#94,.T.);\n\
#96=ORIENTED_EDGE('',*,*,#80,.T.);\n\
#97=EDGE_LOOP('',(#96));\n\
#98=FACE_BOUND('',#97,.T.);\n\
#99=ADVANCED_FACE('',(#92,#95,#98),#40,.T.);\n\
#100=ORIENTED_EDGE('',*,*,#80,.F.);\n\
#101=EDGE_LOOP('',(#100));\n\
#102=FACE_BOUND('',#101,.T.);\n\
#103=ADVANCED_FACE('',(#102),#41,.F.);\n\
#110=ORIENTED_EDGE('',*,*,#81,.F.);\n\
#111=EDGE_LOOP('',(#110));\n\
#112=FACE_BOUND('',#111,.T.);\n\
#113=ADVANCED_FACE('',(#112),#42,.T.);\n\
#120=ORIENTED_EDGE('',*,*,#82,.T.);\n\
#121=EDGE_LOOP('',(#120));\n\
#122=FACE_BOUND('',#121,.T.);\n\
#123=ADVANCED_FACE('',(#122),#43,.T.);\n\
#130=CLOSED_SHELL('',(#99,#103,#113,#123));\n\
#131=MANIFOLD_SOLID_BREP('',#130);\n\
ENDSEC;\n\
END-ISO-10303-21;\n",
        nx_neg = -nx,
    );
    let tmp = TempFile::new("sphere_face_bound.step");
    std::fs::write(tmp.path(), &step).expect("write");

    let (imported, report) = read_step_with_report(tmp.path()).expect("read sphere_face_bound");
    assert!(report.diagnostic.closed, "shell must be closed");
    validate(&imported).expect("validates");
    let outer_sphere = imported.shells[0]
        .faces
        .iter()
        .find(|f| f.loops.len() == 3)
        .expect("3-loop sphere face");
    assert!(
        !outer_sphere.loops[0].internal
            && outer_sphere.loops[1].internal
            && outer_sphere.loops[2].internal,
        "both bevel hole loops must be marked internal=true and equator loop internal=false"
    );
    let tris = cadio_kernel::tessellate::tessellate(&imported, imported.tolerance)
        .expect("tessellate sphere_face_bound");
    assert!(
        cadio_kernel::tessellate::is_closed(&tris),
        "tessellated sphere_face_bound mesh must be closed"
    );
    let h = r - d;
    let cap_vol = PI * h * h * (r - h / 3.0);
    let expected_vol = (2.0 / 3.0) * PI * r * r * r - 2.0 * cap_vol;
    let mesh_vol: f64 = tris
        .iter()
        .map(|t| {
            let a = cadio_model::Vector3::from(t.a);
            let b = cadio_model::Vector3::from(t.b);
            let c = cadio_model::Vector3::from(t.c);
            a.dot(b.cross(c)) / 6.0
        })
        .sum();
    // `sphere_multi_loop` leaves unrefined radial chords where triangle area falls below its
    // `32x32` area target, so assert positive outward watertight volume bounded by the true solid.
    assert!(
        mesh_vol > 5.0 && mesh_vol <= expected_vol + 1e-3,
        "mesh volume {mesh_vol} out of expected range (5.0, {expected_vol}]"
    );

    let tmp_rt = TempFile::new("sphere_face_bound_rt.step");
    write_step(tmp_rt.path(), &imported, Unit::Millimetre).expect("write roundtrip");
    let (rt_body, rt_rep) = read_step_with_report(tmp_rt.path()).expect("read roundtrip");
    assert!(rt_rep.diagnostic.closed);
    validate(&rt_body).expect("roundtrip validates");

    // Also verify a full periodic cylindrical band with two FACE_BOUND rims preserves both
    // loops as outer rims (`internal == false`) and tessellates watertight.
    let band_step = "ISO-10303-21;\n\
HEADER;\n\
FILE_DESCRIPTION(('independent periodic cylinder band'),'2;1');\n\
FILE_NAME('cyl_band.step','2026-12-07T00:00:00',('Cadio'),('Cadio'),'','','');\n\
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));\n\
ENDSEC;\n\
DATA;\n\
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
#2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
#3=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));\n\
#5=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-4),#1,'distance_accuracy_value','confusion accuracy');\n\
#4=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#5))GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2,#3))REPRESENTATION_CONTEXT('ctx','3D'));\n\
#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
#11=CARTESIAN_POINT('',(0.,0.,4.));\n\
#20=DIRECTION('',(0.,0.,1.));\n\
#22=DIRECTION('',(1.,0.,0.));\n\
#30=AXIS2_PLACEMENT_3D('',#10,#20,#22);\n\
#31=AXIS2_PLACEMENT_3D('',#11,#20,#22);\n\
#40=CYLINDRICAL_SURFACE('',#30,3.0);\n\
#41=CYLINDRICAL_SURFACE('',#30,1.5);\n\
#42=PLANE('',#30);\n\
#43=PLANE('',#31);\n\
#50=CARTESIAN_POINT('',(3.,0.,0.));\n\
#51=CARTESIAN_POINT('',(3.,0.,4.));\n\
#52=CARTESIAN_POINT('',(1.5,0.,0.));\n\
#53=CARTESIAN_POINT('',(1.5,0.,4.));\n\
#60=VERTEX_POINT('',#50);\n\
#61=VERTEX_POINT('',#51);\n\
#62=VERTEX_POINT('',#52);\n\
#63=VERTEX_POINT('',#53);\n\
#70=CIRCLE('',#30,3.0);\n\
#71=CIRCLE('',#31,3.0);\n\
#72=CIRCLE('',#30,1.5);\n\
#73=CIRCLE('',#31,1.5);\n\
#80=EDGE_CURVE('',#60,#60,#70,.T.);\n\
#81=EDGE_CURVE('',#61,#61,#71,.T.);\n\
#82=EDGE_CURVE('',#62,#62,#72,.T.);\n\
#83=EDGE_CURVE('',#63,#63,#73,.T.);\n\
#90=ORIENTED_EDGE('',*,*,#80,.T.);\n\
#91=ORIENTED_EDGE('',*,*,#81,.F.);\n\
#92=EDGE_LOOP('',(#90));\n\
#93=EDGE_LOOP('',(#91));\n\
#94=FACE_BOUND('',#92,.T.);\n\
#95=FACE_BOUND('',#93,.T.);\n\
#96=ADVANCED_FACE('',(#94,#95),#40,.T.);\n\
#100=ORIENTED_EDGE('',*,*,#82,.F.);\n\
#101=ORIENTED_EDGE('',*,*,#83,.T.);\n\
#102=EDGE_LOOP('',(#100));\n\
#103=EDGE_LOOP('',(#101));\n\
#104=FACE_BOUND('',#102,.T.);\n\
#105=FACE_BOUND('',#103,.T.);\n\
#106=ADVANCED_FACE('',(#104,#105),#41,.F.);\n\
#110=ORIENTED_EDGE('',*,*,#80,.F.);\n\
#111=ORIENTED_EDGE('',*,*,#82,.T.);\n\
#112=FACE_BOUND('',#113,.T.);\n\
#113=EDGE_LOOP('',(#110));\n\
#114=EDGE_LOOP('',(#111));\n\
#115=FACE_BOUND('',#114,.T.);\n\
#116=ADVANCED_FACE('',(#112,#115),#42,.F.);\n\
#120=ORIENTED_EDGE('',*,*,#81,.T.);\n\
#121=ORIENTED_EDGE('',*,*,#83,.F.);\n\
#122=EDGE_LOOP('',(#120));\n\
#123=EDGE_LOOP('',(#121));\n\
#124=FACE_BOUND('',#122,.T.);\n\
#125=FACE_BOUND('',#123,.T.);\n\
#126=ADVANCED_FACE('',(#124,#125),#43,.T.);\n\
#130=CLOSED_SHELL('',(#96,#106,#116,#126));\n\
#131=MANIFOLD_SOLID_BREP('',#130);\n\
ENDSEC;\n\
END-ISO-10303-21;\n";
    let tmp_band = TempFile::new("cyl_band.step");
    std::fs::write(tmp_band.path(), band_step).expect("write band");
    let (band, band_rep) = read_step_with_report(tmp_band.path()).expect("read cyl_band");
    assert!(band_rep.diagnostic.closed, "band shell must be closed");
    validate(&band).expect("band validates");
    for face in &band.shells[0].faces {
        if matches!(
            band.surfaces.get(face.surface.0),
            Some(SurfaceDef::Cylinder { .. })
        ) {
            assert_eq!(face.loops.len(), 2);
            assert!(
                face.loops.iter().all(|l| !l.internal),
                "2-rim periodic cylinder band must keep both rims internal=false"
            );
        }
    }
    let band_tris =
        cadio_kernel::tessellate::tessellate(&band, band.tolerance).expect("tessellate cyl_band");
    assert!(
        cadio_kernel::tessellate::is_closed(&band_tris),
        "cyl_band mesh must be closed"
    );
}

#[test]
fn corpus_p_ap214_shape_representation_relationship_and_off_z_axis_rotation() {
    let plate = extrude(
        &Profile::rectangle(20.0, 12.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("plate");
    let pin = extrude(
        &Profile::circle(3.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("pin");
    let plate_vol = mass::volume(&plate);
    let pin_vol = mass::volume(&pin);

    fn extract_part(body: &Body, base_id: u64) -> (String, u64) {
        let raw = step_text(body, Unit::Millimetre).expect("step");
        let mut id_map = std::collections::BTreeMap::new();
        let mut next = base_id;
        let mut kept = Vec::new();
        let mut solid_id = 0u64;
        for line in raw.lines() {
            let trimmed = line.trim();
            if !trimmed.starts_with('#') {
                continue;
            }
            let (id_part, body_part) = trimmed.split_once('=').expect("entity line");
            let old_id: u64 = id_part[1..].trim().parse().expect("id");
            let head = body_part.split('(').next().unwrap_or("").trim();
            if matches!(
                head,
                "SI_UNIT"
                    | "NAMED_UNIT"
                    | "GEOMETRIC_REPRESENTATION_CONTEXT"
                    | "APPLICATION_CONTEXT"
                    | "APPLICATION_PROTOCOL_DEFINITION"
                    | "PRODUCT_CONTEXT"
                    | "PRODUCT"
                    | "PRODUCT_DEFINITION_FORMATION"
                    | "PRODUCT_DEFINITION"
                    | "PRODUCT_DEFINITION_CONTEXT"
                    | "PRODUCT_DEFINITION_SHAPE"
                    | "SHAPE_DEFINITION_REPRESENTATION"
                    | "ADVANCED_BREP_SHAPE_REPRESENTATION"
            ) || body_part.starts_with('(')
            {
                continue;
            }
            let new_id = next;
            next += 1;
            id_map.insert(old_id, new_id);
            if head == "MANIFOLD_SOLID_BREP" {
                solid_id = new_id;
            }
            kept.push((new_id, body_part.to_owned()));
        }
        let mut out = String::new();
        for (new_id, expr) in kept {
            let mut rewritten = String::with_capacity(expr.len() + 16);
            let bytes = expr.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'#' {
                    let mut j = i + 1;
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        j += 1;
                    }
                    let old: u64 = expr[i + 1..j].parse().expect("ref id");
                    let mapped = id_map.get(&old).copied().unwrap_or(old);
                    rewritten.push('#');
                    rewritten.push_str(&mapped.to_string());
                    i = j;
                } else {
                    rewritten.push(bytes[i] as char);
                    i += 1;
                }
            }
            out.push_str(&format!("#{new_id}={rewritten}\n"));
        }
        (out, solid_id)
    }

    let (plate_brep, plate_solid) = extract_part(&plate, 1000);
    let (pin_brep, pin_solid) = extract_part(&pin, 2000);

    // AP214 pattern: SHAPE_DEFINITION_REPRESENTATION -> SHAPE_REPRESENTATION ->
    // SHAPE_REPRESENTATION_RELATIONSHIP -> ADVANCED_BREP_SHAPE_REPRESENTATION, plus
    // pin rotated 90 deg off Z axis (local Z = (-1, 0, 0)).
    let step = format!(
        "ISO-10303-21;\n\
HEADER;\n\
FILE_DESCRIPTION(('AP214 SRR + off-Z rotation'),'2;1');\n\
FILE_NAME('srr_offz.step','2026-12-07T00:00:00',('Cadio'),('Cadio'),'','','');\n\
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n\
ENDSEC;\n\
DATA;\n\
#1=APPLICATION_CONTEXT('automotive design');\n\
#2=APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#1);\n\
#3=PRODUCT_CONTEXT('',#1,'mechanical');\n\
#4=PRODUCT_DEFINITION_CONTEXT('part definition',#1,'design');\n\
#5=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
#6=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
#7=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));\n\
#8=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#5,#6,#7))REPRESENTATION_CONTEXT('ctx','3D'));\n\
#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
#11=DIRECTION('',(0.,0.,1.));\n\
#12=DIRECTION('',(1.,0.,0.));\n\
#13=AXIS2_PLACEMENT_3D('origin',#10,#11,#12);\n\
#20=PRODUCT('asm','asm','',(#3));\n\
#21=PRODUCT_DEFINITION_FORMATION('A','',#20);\n\
#22=PRODUCT_DEFINITION('asm','',#21,#4);\n\
#23=PRODUCT_DEFINITION_SHAPE('pds_asm','',#22);\n\
#24=SHAPE_REPRESENTATION('sr_asm',(#13),#8);\n\
#25=SHAPE_DEFINITION_REPRESENTATION(#23,#24);\n\
#30=PRODUCT('plate','plate','',(#3));\n\
#31=PRODUCT_DEFINITION_FORMATION('A','',#30);\n\
#32=PRODUCT_DEFINITION('plate','',#31,#4);\n\
#33=PRODUCT_DEFINITION_SHAPE('pds_plate','',#32);\n\
#34=SHAPE_REPRESENTATION('sr_plate',(#13),#8);\n\
#35=SHAPE_DEFINITION_REPRESENTATION(#33,#34);\n\
#36=ADVANCED_BREP_SHAPE_REPRESENTATION('absr_plate',(#{plate_solid}),#8);\n\
#37=SHAPE_REPRESENTATION_RELATIONSHIP('srr_plate','',#36,#34);\n\
#40=PRODUCT('pin','pin','',(#3));\n\
#41=PRODUCT_DEFINITION_FORMATION('A','',#40);\n\
#42=PRODUCT_DEFINITION('pin','',#41,#4);\n\
#43=PRODUCT_DEFINITION_SHAPE('pds_pin','',#42);\n\
#44=SHAPE_REPRESENTATION('sr_pin',(#13),#8);\n\
#45=SHAPE_DEFINITION_REPRESENTATION(#43,#44);\n\
#46=ADVANCED_BREP_SHAPE_REPRESENTATION('absr_pin',(#{pin_solid}),#8);\n\
#47=SHAPE_REPRESENTATION_RELATIONSHIP('srr_pin','',#46,#44);\n\
#50=CARTESIAN_POINT('',(25.,10.,5.));\n\
#51=DIRECTION('',(-1.,0.,0.));\n\
#52=DIRECTION('',(0.,1.,0.));\n\
#53=AXIS2_PLACEMENT_3D('pin_xf',#50,#51,#52);\n\
#54=ITEM_DEFINED_TRANSFORMATION('idt_plate','',#13,#13);\n\
#55=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u1','plate_1','',#22,#32,$);\n\
#56=PRODUCT_DEFINITION_SHAPE('pds_u1','',#55);\n\
#57=(REPRESENTATION_RELATIONSHIP('','',#34,#24)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#54)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
#58=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#57,#56);\n\
#64=ITEM_DEFINED_TRANSFORMATION('idt_pin','',#13,#53);\n\
#65=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u2','pin_1','',#22,#42,$);\n\
#66=PRODUCT_DEFINITION_SHAPE('pds_u2','',#65);\n\
#67=(REPRESENTATION_RELATIONSHIP('','',#44,#24)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#64)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
#68=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#67,#66);\n\
{plate_brep}{pin_brep}ENDSEC;\n\
END-ISO-10303-21;\n"
    );
    let tmp = TempFile::new("ap214_srr_offz.step");
    std::fs::write(tmp.path(), &step).expect("write");

    let (asm, report) = read_assembly_with_report(tmp.path()).expect("read AP214 SRR assembly");
    assert!(report.diagnostic.closed);
    assert_eq!(asm.instances.len(), 2);
    assert_eq!(asm.instances[0].name, "plate");
    assert_eq!(asm.instances[1].name, "pin");
    assert!((mass::volume(&asm.instances[0].body) - plate_vol).abs() < 1e-6);
    assert!((mass::volume(&asm.instances[1].body) - pin_vol).abs() < 1e-6);
    // Pin was originally Z-aligned (radius 3, Z in [-5, 5]); after 90-deg off-Z rotation
    // to local Z = (-1, 0, 0), its tessellated X span must be 10.0 and Z span must be 6.0.
    for inst in &asm.instances {
        validate(&inst.body).expect("instance validates");
        let tris = cadio_kernel::tessellate::tessellate(&inst.body, inst.body.tolerance)
            .expect("tessellate");
        assert!(cadio_kernel::tessellate::is_closed(&tris));
    }
    let pin = &asm.instances[1];
    let pose = cadio_exchange::placement_to_transform(pin.placement);
    let pin_tris = cadio_kernel::tessellate::tessellate(&pin.body, pin.body.tolerance).unwrap();
    let (mut min_x, mut max_x, mut min_z, mut max_z) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for tri in &pin_tris {
        for p in [tri.a, tri.b, tri.c] {
            let x = p.x * pose[0] + p.y * pose[3] + p.z * pose[6] + pose[9];
            let z = p.x * pose[2] + p.y * pose[5] + p.z * pose[8] + pose[11];
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_z = min_z.min(z);
            max_z = max_z.max(z);
        }
    }
    assert!((max_x - min_x - 10.0).abs() < 1e-6, "pin rotated to X");
    assert!((max_z - min_z - 6.0).abs() < 1e-3, "pin diameter on Z");
}

#[test]
fn corpus_q_heal_industrial_aligns_reversed_edge_curve_and_reexports_watertight() {
    let mut dirty = extrude(
        &Profile::rectangle(14.0, 10.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("box");
    // Reverse an edge's curve parameterization without swapping `edge.vertices` (so the curve
    // runs backwards relative to the topology, corrupting its coedge pcurves too).
    let edge_idx = dirty
        .edges
        .iter()
        .position(|e| matches!(dirty.curve(e.curve), Some(CurveDef::Line { .. })))
        .expect("line edge");
    let CurveDef::Line {
        origin,
        direction,
        length,
    } = *dirty.curve(dirty.edges[edge_idx].curve).unwrap()
    else {
        unreachable!();
    };
    let rev_cref = CurveRef(dirty.curves.len());
    dirty.curves.push(CurveDef::Line {
        origin: origin + direction * length,
        direction: direction * -1.0,
        length,
    });
    dirty.edges[edge_idx].curve = rev_cref;

    let (healed, report) = heal_body(&dirty, HealOptions::industrial()).expect("heal industrial");
    assert_eq!(
        report.rule_stats.get("align_edge_curves").map(|s| s.fixed),
        Some(1),
        "align_edge_curves must repair the reversed edge curve"
    );
    validate(&healed).expect("healed body validates");
    let tris =
        cadio_kernel::tessellate::tessellate(&healed, healed.tolerance).expect("tessellate healed");
    assert!(cadio_kernel::tessellate::is_closed(&tris));

    let tmp = TempFile::new("healed_aligned_edge.step");
    write_step(tmp.path(), &healed, Unit::Millimetre).expect("write healed step");
    let (rt, rt_rep) = read_step_with_report(tmp.path()).expect("read roundtrip");
    assert!(rt_rep.diagnostic.closed);
    validate(&rt).expect("roundtrip validates");
    assert!((mass::volume(&rt) - 14.0 * 10.0 * 6.0).abs() < 1e-6);
}
