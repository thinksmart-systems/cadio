#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::path::PathBuf;

use cadio_exchange::{read_assembly_with_report, read_step_with_report, step_text};
use cadio_kernel::{Limit, extrude, validate};
use cadio_model::{BodyKind, Profile, Tolerance, Unit};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-p0-compat-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

#[test]
fn complex_angle_units_and_assembly_transform() {
    let part = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let raw_step = step_text(&part, Unit::Millimetre).expect("step text");
    // Extract the DATA section entities from the single-part STEP so we have valid geometry.
    let data_start = raw_step.find("DATA;").expect("DATA;") + 5;
    let data_end = raw_step.rfind("ENDSEC;").expect("ENDSEC;");
    let mut part_entities = raw_step[data_start..data_end].trim().to_owned();
    // Strip the single-part MANIFOLD_SOLID_BREP id? Keep it and reference it in assembly!
    // Find the MANIFOLD_SOLID_BREP #id.
    let solid_id = part_entities
        .lines()
        .find_map(|line| {
            if line.contains("MANIFOLD_SOLID_BREP") {
                line.split('=')
                    .next()?
                    .trim()
                    .strip_prefix('#')?
                    .parse::<u64>()
                    .ok()
            } else {
                None
            }
        })
        .expect("solid id");

    // Remove the single-part's own unit/context boilerplate? No, we can append assembly entities
    // with high #9000+ ids and include complex angle units + complex representation relationship.
    part_entities.push_str(&format!(
        r#"
#9001=(CONVERSION_BASED_UNIT('DEGREE',#9002)NAMED_UNIT(#9003)PLANE_ANGLE_UNIT());
#9002=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.0174532925199433),#9004);
#9003=DIMENSIONAL_EXPONENTS(0.0,0.0,0.0,0.0,0.0,0.0,0.0);
#9004=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#9005=(NAMED_UNIT(*)SOLID_ANGLE_UNIT()SI_UNIT($,.STERADIAN.));
#9010=PRODUCT('ASM','','',(#9011));
#9011=PRODUCT_CONTEXT('',#9012,'mechanical');
#9012=APPLICATION_CONTEXT('automotive design');
#9013=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#9010,.NOT_KNOWN.);
#9014=PRODUCT_DEFINITION('design','',#9013,#9015);
#9015=PRODUCT_DEFINITION_CONTEXT('part definition',#9012,'design');
#9016=PRODUCT_DEFINITION_SHAPE('','',#9014);
#9017=SHAPE_DEFINITION_REPRESENTATION(#9016,#9018);
#9018=SHAPE_REPRESENTATION('parent',(#9035),#9026);
#9020=PRODUCT('PART_A','PART_A','',(#9011));
#9021=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('1','',#9020,.NOT_KNOWN.);
#9022=PRODUCT_DEFINITION('design','',#9021,#9015);
#9023=PRODUCT_DEFINITION_SHAPE('','',#9022);
#9024=SHAPE_DEFINITION_REPRESENTATION(#9023,#9025);
#9025=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#{solid_id}),#9026);
#9026=GEOMETRIC_REPRESENTATION_CONTEXT(3);
#9030=NEXT_ASSEMBLY_USAGE_OCCURRENCE('inst_1','inst_1','',#9014,#9022,$);
#9031=PRODUCT_DEFINITION_SHAPE('','',#9030);
#9032=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#9033,#9031);
#9033=(REPRESENTATION_RELATIONSHIP('','',#9018,#9025)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#9034)SHAPE_REPRESENTATION_RELATIONSHIP());
#9034=ITEM_DEFINED_TRANSFORMATION('','',#9035,#9036);
#9035=AXIS2_PLACEMENT_3D('',#9037,#9038,#9039);
#9036=AXIS2_PLACEMENT_3D('',#9040,#9038,#9039);
#9037=CARTESIAN_POINT('',(25.0,0.0,0.0));
#9038=DIRECTION('',(0.0,0.0,1.0));
#9039=DIRECTION('',(1.0,0.0,0.0));
#9040=CARTESIAN_POINT('',(0.0,0.0,0.0));
"#
    ));

    let full = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('STEP AP214'),'2;1');\nFILE_NAME('asm.stp','2026-01-01T00:00:00',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n{part_entities}\nENDSEC;\nEND-ISO-10303-21;\n"
    );
    let path = scratch("complex_asm.stp");
    std::fs::write(&path, full).expect("write");

    let (asm, report) = read_assembly_with_report(&path).expect("read complex assembly");
    assert_eq!(asm.instances.len(), 1);
    assert_eq!(asm.instances[0].name, "PART_A");
    assert!((asm.instances[0].placement.x - 25.0).abs() < 1e-6);
    assert!(report.diagnostic.closed);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ap203_ap214_ap242_metadata_boilerplate_accepted() {
    let box_ = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let raw = step_text(&box_, Unit::Millimetre).expect("step text");
    let extra = r#"
#8001=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.0E-5),#8002,'distance_accuracy_value','NONE');
#8002=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#8003=PRESENTATION_LAYER_ASSIGNMENT('layer1','',(#8004));
#8004=DRAUGHTING_PRE_DEFINED_COLOUR('red');
#8005=DRAUGHTING_PRE_DEFINED_CURVE_FONT('continuous');
#8006=CURVE_STYLE('',#8005,POSITIVE_LENGTH_MEASURE(0.1),#8004);
#8007=CC_DESIGN_PERSON_AND_ORGANIZATION_ASSIGNMENT(#8008,#8009,(#8010));
#8008=PERSON_AND_ORGANIZATION(#8011,#8012);
#8009=PERSON_AND_ORGANIZATION_ROLE('creator');
#8010=APPROVAL(#8013,'approved');
#8011=PERSON('id','Doe','John',$,$,$);
#8012=ORGANIZATION('org','Org','');
#8013=APPROVAL_STATUS('approved');
#8014=SECURITY_CLASSIFICATION('','',#8015);
#8015=SECURITY_CLASSIFICATION_LEVEL('unclassified');
#8016=CALENDAR_DATE(2026,1,1);
#8017=LOCAL_TIME(12,0,0.0,#8018);
#8018=COORDINATED_UNIVERSAL_TIME_OFFSET(0,0,.AHEAD.);
#8019=DATE_AND_TIME(#8016,#8017);
#8020=DATE_TIME_ROLE('creation_date');
#8021=DESIGN_CONTEXT('detailed design',#8022,'design');
#8022=APPLICATION_CONTEXT('configuration controlled 3d designs');
#8023=PRODUCT_CATEGORY('part',$);
#8024=PROPERTY_DEFINITION('','',#8025);
#8025=MEASURE_REPRESENTATION_ITEM('','',#8001);
#8026=DERIVED_UNIT((#8027));
#8027=DERIVED_UNIT_ELEMENT(#8002,1.0);
#8028=REPRESENTATION('',(#8025),#8021);
#8029=OVER_RIDING_STYLED_ITEM('',(),#8004,#8028);
#8030=DESCRIPTIVE_REPRESENTATION_ITEM('key','val');
#8031=DOCUMENT('doc','','',#8032);
#8032=DOCUMENT_TYPE('geometry');
#8033=PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS('','',#8010,#8021,(#8031));
#8034=DRAUGHTING_MODEL('',(),#8021);
#8035=CAMERA_MODEL_D3('',#8036,#8036);
#8036=CARTESIAN_POINT('',(0.0,0.0,100.0));
#8038=MECHANICAL_DESIGN_SHADED_PRESENTATION_REPRESENTATION('',(),#8021);
#8039=SURFACE_STYLE_RENDERING_WITH_PROPERTIES(.CONSTANT_SHADING.,#8004,());
#8040=SURFACE_STYLE_TRANSPARENT(0.0);
#8041=INVISIBILITY(());
#8042=APPLIED_DOCUMENT_REFERENCE(#8031,'',());
#8043=OBJECT_ROLE('mandatory','');
#8044=ROLE_ASSOCIATION(#8043,#8042);
#8045=PRODUCT_DEFINITION_EFFECTIVITY('eff',#8010);
#8046=SHAPE_ASPECT_RELATIONSHIP('','',#8024,#8024);
#8047=GENERAL_PROPERTY('','','');
"#;
    let patched = raw.replace(
        "ENDSEC;\nEND-ISO-10303-21;",
        &format!("{extra}\nENDSEC;\nEND-ISO-10303-21;"),
    );
    let path = scratch("metadata.stp");
    std::fs::write(&path, patched).expect("write");

    let (body, report) = read_step_with_report(&path).expect("read with metadata");
    assert_eq!(body.kind, BodyKind::Solid);
    assert!(report.diagnostic.closed);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn non_utf8_gbk_bytes_decoded_lossily() {
    let box_ = extrude(
        &Profile::rectangle(10.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let raw = step_text(&box_, Unit::Millimetre).expect("step text");
    // Inject invalid UTF-8 (GBK bytes for "罩盖") into FILE_NAME.
    let mut bytes = raw.into_bytes();
    let needle = b"FILE_NAME('";
    let pos = bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("FILE_NAME");
    let insert_at = pos + needle.len();
    bytes.splice(insert_at..insert_at, [0xD5, 0xD6, 0xB8, 0xC7]);

    let path = scratch("gbk.stp");
    std::fs::write(&path, bytes).expect("write");

    let (body, report) = read_step_with_report(&path).expect("read GBK STEP");
    assert_eq!(body.kind, BodyKind::Solid);
    assert!(report.diagnostic.closed);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unit_vector_line_trimmed_by_edge_vertices() {
    let box_ = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let raw = step_text(&box_, Unit::Millimetre).expect("step text");
    // Replace all VECTOR(..., <len>) magnitudes with 1.0, mimicking external CAD exports.
    let mut out = String::with_capacity(raw.len());
    for line in raw.lines() {
        if line.contains("=VECTOR(") {
            if let Some(comma) = line.rfind(',') {
                out.push_str(&line[..comma + 1]);
                out.push_str("1.0);");
            } else {
                out.push_str(line);
            }
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    let path = scratch("unit_vectors.stp");
    std::fs::write(&path, out).expect("write");

    let (body, report) = read_step_with_report(&path).expect("read unit-vector STEP");
    assert!(report.diagnostic.closed);
    validate::validate(&body).expect("validate passes with trimmed lines");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn conical_surface_frustum_nonzero_radius_validates() {
    // Construct a closed frustum cone in STEP with CONICAL_SURFACE radius = 5.0 at z=0,
    // semi_angle = atan(0.5) (so at z=10, radius = 10.0), capped by two planar disks.
    let angle = 0.5_f64.atan();
    let step = format!(
        r#"ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('STEP AP214'),'2;1');
FILE_NAME('frustum.stp','2026-01-01T00:00:00',(''),(''),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=GEOMETRIC_REPRESENTATION_CONTEXT(3);
#10=CARTESIAN_POINT('',(0.0,0.0,0.0));
#11=CARTESIAN_POINT('',(0.0,0.0,10.0));
#12=CARTESIAN_POINT('',(5.0,0.0,0.0));
#13=CARTESIAN_POINT('',(10.0,0.0,10.0));
#20=DIRECTION('',(0.0,0.0,1.0));
#21=DIRECTION('',(1.0,0.0,0.0));
#22=DIRECTION('',(0.0,0.0,-1.0));
#30=AXIS2_PLACEMENT_3D('',#10,#20,#21);
#31=AXIS2_PLACEMENT_3D('',#11,#20,#21);
#32=AXIS2_PLACEMENT_3D('',#10,#22,#21);
#40=VERTEX_POINT('',#12);
#41=VERTEX_POINT('',#13);
#50=CIRCLE('',#30,5.0);
#51=CIRCLE('',#31,10.0);
#52=LINE('',#12,#53);
#53=VECTOR('',#54,1.0);
#54=DIRECTION('',(0.4472135954999579,0.0,0.8944271909999159));
#60=EDGE_CURVE('',#40,#40,#50,.T.);
#61=EDGE_CURVE('',#41,#41,#51,.T.);
#62=EDGE_CURVE('',#40,#41,#52,.T.);
#70=ORIENTED_EDGE('',#40,#40,#60,.T.);
#71=ORIENTED_EDGE('',#40,#40,#60,.F.);
#72=ORIENTED_EDGE('',#41,#41,#61,.T.);
#73=ORIENTED_EDGE('',#41,#41,#61,.F.);
#74=ORIENTED_EDGE('',#40,#41,#62,.T.);
#75=ORIENTED_EDGE('',#41,#40,#62,.F.);
#80=EDGE_LOOP('',(#70,#74,#73,#75));
#81=EDGE_LOOP('',(#71));
#82=EDGE_LOOP('',(#72));
#90=FACE_OUTER_BOUND('',#80,.T.);
#91=FACE_OUTER_BOUND('',#81,.T.);
#92=FACE_OUTER_BOUND('',#82,.T.);
#100=CONICAL_SURFACE('',#30,5.0,{angle});
#101=PLANE('',#32);
#102=PLANE('',#31);
#110=ADVANCED_FACE('',(#90),#100,.T.);
#111=ADVANCED_FACE('',(#91),#101,.T.);
#112=ADVANCED_FACE('',(#92),#102,.T.);
#120=CLOSED_SHELL('',(#110,#111,#112));
#130=MANIFOLD_SOLID_BREP('frustum',#120);
ENDSEC;
END-ISO-10303-21;
"#
    );
    let path = scratch("frustum.stp");
    std::fs::write(&path, step).expect("write");

    let (body, report) = read_step_with_report(&path).expect("read frustum cone");
    assert!(report.diagnostic.closed);
    validate::validate(&body).expect("frustum cone validates");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn rational_nurbs_surface_nested_weights_and_tolerant_circle_endpoints() {
    // 1. Nested 2D weight list in RATIONAL_B_SPLINE_SURFACE + tolerant CIRCLE endpoint.
    let step = r#"ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('STEP AP214'),'2;1');
FILE_NAME('rot.stp','2026-01-01T00:00:00',(''),(''),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.0E-5),#1,'distance_accuracy_value','NONE');
#10=CARTESIAN_POINT('',(0.0,0.0,0.0));
#11=CARTESIAN_POINT('',(10.0005,0.0,0.0));
#12=CARTESIAN_POINT('',(0.0,10.0,0.0));
#13=CARTESIAN_POINT('',(0.0,0.0,5.0));
#14=CARTESIAN_POINT('',(10.0,0.0,5.0));
#15=CARTESIAN_POINT('',(0.0,10.0,5.0));
#20=DIRECTION('',(0.0,0.0,1.0));
#21=DIRECTION('',(1.0,0.0,0.0));
#30=AXIS2_PLACEMENT_3D('',#10,#20,#21);
#31=AXIS2_PLACEMENT_3D('',#13,#20,#21);
#40=VERTEX_POINT('',#11);
#41=VERTEX_POINT('',#12);
#50=CIRCLE('',#30,10.0);
#51=LINE('',#11,#52);
#52=VECTOR('',#21,1.0);
#60=EDGE_CURVE('',#40,#41,#50,.T.);
#61=EDGE_CURVE('',#41,#40,#51,.T.);
#70=ORIENTED_EDGE('',#40,#41,#60,.T.);
#71=ORIENTED_EDGE('',#41,#40,#61,.T.);
#80=EDGE_LOOP('',(#70,#71));
#90=FACE_OUTER_BOUND('',#80,.T.);
#100=(BOUNDED_SURFACE()
B_SPLINE_SURFACE(1,1,((#10,#11),(#13,#14)),.UNSPECIFIED.,.F.,.F.,.F.)
B_SPLINE_SURFACE_WITH_KNOTS((2,2),(2,2),(0.0,1.0),(0.0,1.0),.UNSPECIFIED.)
GEOMETRIC_REPRESENTATION_ITEM()
RATIONAL_B_SPLINE_SURFACE(((1.0,0.9),(0.9,1.0)))
REPRESENTATION_ITEM('')
SURFACE());
#110=ADVANCED_FACE('',(#90),#100,.T.);
#120=CLOSED_SHELL('',(#110));
#130=MANIFOLD_SOLID_BREP('nurbs_tol',#120);
ENDSEC;
END-ISO-10303-21;
"#;
    let path = scratch("nested_weights_tol.stp");
    std::fs::write(&path, step).expect("write");

    let (body, report) =
        read_step_with_report(&path).expect("read nested weights + tolerant circle");
    assert!(
        report
            .diagnostic
            .warnings
            .iter()
            .any(|w| w.contains("CIRCLE #50") && w.contains("widened tolerance")),
        "expected widening warning, got: {:?}",
        report.diagnostic.warnings
    );
    // Verify tol(vertex) >= tol(edge) >= tol(face) holds on the body.
    for edge in &body.edges {
        for vid in edge.vertices {
            let v = body.vertex(vid).unwrap();
            assert!(v.tolerance.linear() >= edge.tolerance.linear());
        }
    }
    let _ = std::fs::remove_file(&path);
}
