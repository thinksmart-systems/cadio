//! Core STEP AP214/AP242 corpus tests: assemblies, units, rational NURBS, and dirty shell healing.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use cadio_exchange::step::{
    read_assembly_with_report, read_step, read_step_with_report, read_step_with_report_as,
    step_text, write_step,
};
use cadio_exchange::threemf::{ThreeMfItem, ThreeMfObject, ThreeMfUnit, read_3mf, write_3mf};
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::heal::{HealOptions, heal_body};
use cadio_kernel::validate::validate;
use cadio_kernel::{Hole, Limit, cut_through_hole, extrude, mass};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    OccurrencePlacement, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Unit,
    Vector3, Vertex,
};

use crate::{TempFile, build_box_with_sliver, coedge_pcurve_count};

#[test]
fn corpus_a_hierarchical_assembly_with_transforms_colors_and_named_bodies() {
    // Independent multi-level AP242 assembly:
    // - `housing_asm` (root)
    //   - `carrier_sub` placed at (100, 20, 0), spin +90 deg via complex
    //     REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION + non-origin local datum frame
    //     - `carrier_block` (16x8x4 box, styled via DRAUGHTING_PRE_DEFINED_COLOUR('blue')
    //       and direct SURFACE_STYLE_USAGE)
    //     - `guide_pin` (6x6x10 prism, placed twice at local (5, 0, 2) and (-5, 0, 2),
    //       styled via COLOUR_RGB)
    //   - `cover_plate` (24x12x3 box, placed at (0, 50, 5) with spin 30 deg)
    let block = extrude(
        &Profile::rectangle(16.0, 8.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("block");
    let pin = extrude(
        &Profile::rectangle(4.0, 4.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("pin");
    let cover = extrude(
        &Profile::rectangle(24.0, 12.0),
        Limit::offset(1.5),
        Limit::offset(1.5),
        Tolerance::default(),
    )
    .expect("cover");

    // Extract pure B-Rep DATA records for each part by writing standalone STEP and renumbering IDs.
    fn extract_brep_records(body: &Body, base_id: u64) -> (String, u64) {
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
            let entity_head = body_part.split('(').next().unwrap_or("").trim();
            if matches!(
                entity_head,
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
            if entity_head == "MANIFOLD_SOLID_BREP" {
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
        assert!(solid_id > 0);
        (out, solid_id)
    }

    let (block_brep, block_solid) = extract_brep_records(&block, 1000);
    let (pin_brep, pin_solid) = extract_brep_records(&pin, 2000);
    let (cover_brep, cover_solid) = extract_brep_records(&cover, 3000);

    let (s30, c30) = 30.0_f64.to_radians().sin_cos();
    let step = format!(
        "ISO-10303-21;\n\
HEADER;\n\
FILE_DESCRIPTION(('AP242 multi-body hierarchical assembly'),'2;1');\n\
FILE_NAME('housing_asm.step','2026-11-29T00:00:00',('Cadio'),('Cadio'),'','','');\n\
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));\n\
ENDSEC;\n\
DATA;\n\
#1=APPLICATION_CONTEXT('managed model based 3d engineering');\n\
#2=APPLICATION_PROTOCOL_DEFINITION('international standard','ap242_managed_model_based_3d_engineering',2014,#1);\n\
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
#20=PRODUCT('housing_asm','housing_asm','',(#3));\n\
#21=PRODUCT_DEFINITION_FORMATION('A','',#20);\n\
#22=PRODUCT_DEFINITION('asm','',#21,#4);\n\
#23=SHAPE_REPRESENTATION('housing_asm',(#13),#8);\n\
#24=PRODUCT_DEFINITION_SHAPE('','',#22);\n\
#25=SHAPE_DEFINITION_REPRESENTATION(#24,#23);\n\
#30=PRODUCT('carrier_sub','carrier_sub','',(#3));\n\
#31=PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE('A','',#30,.MADE.);\n\
#32=PRODUCT_DEFINITION('sub','',#31,#4);\n\
#33=SHAPE_REPRESENTATION('carrier_sub',(#13),#8);\n\
#34=PRODUCT_DEFINITION_SHAPE('','',#32);\n\
#35=SHAPE_DEFINITION_REPRESENTATION(#34,#33);\n\
#40=PRODUCT('carrier_block','carrier_block','',(#3));\n\
#41=PRODUCT_DEFINITION_FORMATION('A','',#40);\n\
#42=PRODUCT_DEFINITION('part','',#41,#4);\n\
#43=ADVANCED_BREP_SHAPE_REPRESENTATION('carrier_block',(#{block_solid}),#8);\n\
#44=PRODUCT_DEFINITION_SHAPE('','',#42);\n\
#45=SHAPE_DEFINITION_REPRESENTATION(#44,#43);\n\
#50=PRODUCT('guide_pin','guide_pin','',(#3));\n\
#51=PRODUCT_DEFINITION_FORMATION('A','',#50);\n\
#52=PRODUCT_DEFINITION('part','',#51,#4);\n\
#53=ADVANCED_BREP_SHAPE_REPRESENTATION('guide_pin',(#{pin_solid}),#8);\n\
#54=PRODUCT_DEFINITION_SHAPE('','',#52);\n\
#55=SHAPE_DEFINITION_REPRESENTATION(#54,#53);\n\
#60=PRODUCT('cover_plate','cover_plate','',(#3));\n\
#61=PRODUCT_DEFINITION_FORMATION('A','',#60);\n\
#62=PRODUCT_DEFINITION('part','',#61,#4);\n\
#63=ADVANCED_BREP_SHAPE_REPRESENTATION('cover_plate',(#{cover_solid}),#8);\n\
#64=PRODUCT_DEFINITION_SHAPE('','',#62);\n\
#65=SHAPE_DEFINITION_REPRESENTATION(#64,#63);\n\
#70=DRAUGHTING_PRE_DEFINED_COLOUR('blue');\n\
#71=FILL_AREA_STYLE_COLOUR('',#70);\n\
#72=FILL_AREA_STYLE('',(#71));\n\
#73=SURFACE_STYLE_FILL_AREA(#72);\n\
#74=SURFACE_SIDE_STYLE('',(#73));\n\
#75=SURFACE_STYLE_USAGE(.BOTH.,#74);\n\
#76=STYLED_ITEM('',(#75),#{block_solid});\n\
#80=COLOUR_RGB('pin_red',0.85,0.15,0.1);\n\
#81=FILL_AREA_STYLE_COLOUR('',#80);\n\
#82=FILL_AREA_STYLE('',(#81));\n\
#83=SURFACE_STYLE_FILL_AREA(#82);\n\
#84=SURFACE_SIDE_STYLE('',(#83));\n\
#85=SURFACE_STYLE_USAGE(.BOTH.,#84);\n\
#86=PRESENTATION_STYLE_ASSIGNMENT((#85));\n\
#87=STYLED_ITEM('',(#86),#{pin_solid});\n\
#100=CARTESIAN_POINT('',(100.,20.,0.));\n\
#101=DIRECTION('',(0.,1.,0.));\n\
#102=AXIS2_PLACEMENT_3D('',#100,#11,#101);\n\
#103=ITEM_DEFINED_TRANSFORMATION('','',#102,#13);\n\
#104=NEXT_ASSEMBLY_USAGE_OCCURRENCE('1','carrier_sub_1','',#22,#32,'U1');\n\
#105=PRODUCT_DEFINITION_SHAPE('','',#104);\n\
#106=(REPRESENTATION_RELATIONSHIP('1','',#23,#33)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#103)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
#107=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#106,#105);\n\
#110=ITEM_DEFINED_TRANSFORMATION('','',#13,#13);\n\
#111=NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','carrier_block_1','',#32,#42,'U2');\n\
#112=PRODUCT_DEFINITION_SHAPE('','',#111);\n\
#113=REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION('2','',#33,#43,#110);\n\
#114=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#113,#112);\n\
#120=CARTESIAN_POINT('',(5.,0.,2.));\n\
#121=AXIS2_PLACEMENT_3D('',#120,#11,#12);\n\
#122=ITEM_DEFINED_TRANSFORMATION('','',#121,#13);\n\
#123=NEXT_ASSEMBLY_USAGE_OCCURRENCE('3','guide_pin_1','',#32,#52,'U3');\n\
#124=PRODUCT_DEFINITION_SHAPE('','',#123);\n\
#125=REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION('3','',#33,#53,#122);\n\
#126=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#125,#124);\n\
#130=CARTESIAN_POINT('',(-5.,0.,2.));\n\
#131=AXIS2_PLACEMENT_3D('',#130,#11,#12);\n\
#132=ITEM_DEFINED_TRANSFORMATION('','',#131,#13);\n\
#133=NEXT_ASSEMBLY_USAGE_OCCURRENCE('4','guide_pin_2','',#32,#52,'U4');\n\
#134=PRODUCT_DEFINITION_SHAPE('','',#133);\n\
#135=(REPRESENTATION_RELATIONSHIP('4','',#33,#53)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#132)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
#136=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#135,#134);\n\
#140=CARTESIAN_POINT('',(0.,50.,5.));\n\
#141=DIRECTION('',({c30},{s30},0.));\n\
#142=AXIS2_PLACEMENT_3D('',#140,#11,#141);\n\
#143=ITEM_DEFINED_TRANSFORMATION('','',#142,#13);\n\
#144=NEXT_ASSEMBLY_USAGE_OCCURRENCE('5','cover_plate_1','',#22,#62,'U5');\n\
#145=PRODUCT_DEFINITION_SHAPE('','',#144);\n\
#146=REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION('5','',#23,#63,#143);\n\
#147=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#146,#145);\n\
{block_brep}{pin_brep}{cover_brep}\
ENDSEC;\n\
END-ISO-10303-21;\n"
    );

    let file = TempFile::new("hierarchical_asm.step");
    std::fs::write(file.path(), step).expect("write asm");
    let (asm, report) = read_assembly_with_report(file.path()).expect("read hierarchical asm");

    assert!(report.diagnostic.closed);
    assert_eq!(report.diagnostic.open_edges, 0);
    // DRAUGHTING_PRE_DEFINED_COLOUR('blue') resolved via direct SURFACE_STYLE_USAGE:
    assert_eq!(report.color_rgb, Some([0.0, 0.0, 1.0]));

    assert_eq!(asm.instances.len(), 4);
    assert_eq!(asm.instances[0].name, "carrier_block");
    assert!((asm.instances[0].placement.x - 100.0).abs() < 1e-9);
    assert!((asm.instances[0].placement.y - 20.0).abs() < 1e-9);
    assert!((asm.instances[0].placement.spin - 90.0).abs() < 1e-6);

    // guide_pin #1: parent at (100,20,0) spin 90 -> local (5,0,2) becomes (100, 25, 2)
    assert_eq!(asm.instances[1].name, "guide_pin");
    assert!((asm.instances[1].placement.x - 100.0).abs() < 1e-9);
    assert!((asm.instances[1].placement.y - 25.0).abs() < 1e-9);
    assert!((asm.instances[1].placement.z - 2.0).abs() < 1e-9);
    assert!((asm.instances[1].placement.spin - 90.0).abs() < 1e-6);

    // guide_pin #2: local (-5,0,2) -> (100, 15, 2)
    assert_eq!(asm.instances[2].name, "guide_pin");
    assert!((asm.instances[2].placement.x - 100.0).abs() < 1e-9);
    assert!((asm.instances[2].placement.y - 15.0).abs() < 1e-9);

    // cover_plate at (0, 50, 5) spin 30
    assert_eq!(asm.instances[3].name, "cover_plate");
    assert!((asm.instances[3].placement.x - 0.0).abs() < 1e-9);
    assert!((asm.instances[3].placement.y - 50.0).abs() < 1e-9);
    assert!((asm.instances[3].placement.z - 5.0).abs() < 1e-9);
    assert!((asm.instances[3].placement.spin - 30.0).abs() < 1e-6);

    assert!((mass::volume(&asm.instances[0].body) - mass::volume(&block)).abs() < 1e-6);
    assert!((mass::volume(&asm.instances[1].body) - mass::volume(&pin)).abs() < 1e-6);
    assert!((mass::volume(&asm.instances[3].body) - mass::volume(&cover)).abs() < 1e-6);
}

#[test]
fn corpus_b_conversion_based_inch_cm_and_plane_angle_measure_scaling() {
    // Independent conical frustum in INCHES with DEGREE angle conversion:
    // Bottom radius R = 1.5 in at z = 0, height h = 1.0 in, semi-angle = 30 deg ->
    // top radius r_top = 1.5 + tan(30°) * 1.0 in at z = 1.0 in.
    let semi_deg = 30.0_f64;
    let r_bot_in = 1.5_f64;
    let h_in = 1.0_f64;
    let r_top_in = r_bot_in + semi_deg.to_radians().tan() * h_in;

    let step_inch_deg = format!(
        "ISO-10303-21;\n\
HEADER;\n\
FILE_DESCRIPTION(('Inch frustum with degree angle conversion'),'2;1');\n\
FILE_NAME('frustum_inch.step','2026-11-29T00:00:00',('Cadio'),('Cadio'),'','','');\n\
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n\
ENDSEC;\n\
DATA;\n\
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.CENTI.,.METRE.));\n\
#2=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(2.54),#1);\n\
#3=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n\
#4=(CONVERSION_BASED_UNIT('INCH',#2)LENGTH_UNIT()NAMED_UNIT(#3));\n\
#5=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
#6=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.017453292519943295),#5);\n\
#7=DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.);\n\
#8=(CONVERSION_BASED_UNIT('DEGREE',#6)NAMED_UNIT(#7)PLANE_ANGLE_UNIT());\n\
#9=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());\n\
#10=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#4,#8,#9))REPRESENTATION_CONTEXT('ctx','3D'));\n\
#11=CARTESIAN_POINT('',(0.,0.,0.));\n\
#12=CARTESIAN_POINT('',(0.,0.,{h_in}));\n\
#13=DIRECTION('',(0.,0.,1.));\n\
#14=DIRECTION('',(0.,0.,-1.));\n\
#15=DIRECTION('',(1.,0.,0.));\n\
#16=AXIS2_PLACEMENT_3D('',#11,#13,#15);\n\
#17=AXIS2_PLACEMENT_3D('',#12,#13,#15);\n\
#18=AXIS2_PLACEMENT_3D('',#11,#14,#15);\n\
#19=PLANE('',#18);\n\
#20=PLANE('',#17);\n\
#21=CONICAL_SURFACE('',#16,{r_bot_in},{semi_deg});\n\
#22=CARTESIAN_POINT('',({r_bot_in},0.,0.));\n\
#23=CARTESIAN_POINT('',({r_top_in},0.,{h_in}));\n\
#24=VERTEX_POINT('',#22);\n\
#25=VERTEX_POINT('',#23);\n\
#26=CIRCLE('',#16,{r_bot_in});\n\
#27=CIRCLE('',#17,{r_top_in});\n\
#28=DIRECTION('',(0.5,0.,0.8660254037844386));\n\
#29=VECTOR('',#28,1.);\n\
#30=LINE('',#22,#29);\n\
#31=EDGE_CURVE('',#24,#24,#26,.T.);\n\
#32=EDGE_CURVE('',#25,#25,#27,.T.);\n\
#33=EDGE_CURVE('',#24,#25,#30,.T.);\n\
#40=ORIENTED_EDGE('',*,*,#31,.F.);\n\
#41=EDGE_LOOP('',(#40));\n\
#42=FACE_OUTER_BOUND('',#41,.T.);\n\
#43=ADVANCED_FACE('',(#42),#19,.T.);\n\
#44=ORIENTED_EDGE('',*,*,#32,.T.);\n\
#45=EDGE_LOOP('',(#44));\n\
#46=FACE_OUTER_BOUND('',#45,.T.);\n\
#47=ADVANCED_FACE('',(#46),#20,.T.);\n\
#48=ORIENTED_EDGE('',*,*,#31,.T.);\n\
#49=ORIENTED_EDGE('',*,*,#33,.T.);\n\
#50=ORIENTED_EDGE('',*,*,#32,.F.);\n\
#51=ORIENTED_EDGE('',*,*,#33,.F.);\n\
#52=EDGE_LOOP('',(#48,#49,#50,#51));\n\
#53=FACE_OUTER_BOUND('',#52,.T.);\n\
#54=ADVANCED_FACE('',(#53),#21,.T.);\n\
#55=CLOSED_SHELL('',(#43,#47,#54));\n\
#56=MANIFOLD_SOLID_BREP('Frustum',#55);\n\
ENDSEC;\n\
END-ISO-10303-21;\n"
    );

    let file = TempFile::new("frustum_inch_deg.step");
    std::fs::write(file.path(), step_inch_deg).expect("write frustum");

    let vol_in =
        (PI * h_in / 3.0) * (r_bot_in * r_bot_in + r_bot_in * r_top_in + r_top_in * r_top_in);

    // Default read converts INCH -> Millimetre (factor 25.4^3).
    let (body_mm, rep_mm) = read_step_with_report(file.path()).expect("read mm");
    assert_eq!(rep_mm.unit, Unit::Millimetre);
    assert!(rep_mm.diagnostic.closed);
    validate(&body_mm).expect("validate mm");
    let expected_vol_mm = vol_in * 25.4_f64.powi(3);
    let actual_vol_mm = mass::volume(&body_mm);
    assert!(
        (actual_vol_mm - expected_vol_mm).abs() <= expected_vol_mm * 1e-6,
        "mm vol mismatch: {actual_vol_mm} vs {expected_vol_mm}"
    );

    // Cross-unit read into Centimetre (factor 2.54^3).
    let (body_cm, rep_cm) =
        read_step_with_report_as(file.path(), Unit::Centimetre).expect("read cm");
    assert_eq!(rep_cm.unit, Unit::Centimetre);
    assert!(rep_cm.diagnostic.closed);
    validate(&body_cm).expect("validate cm");
    let expected_vol_cm = vol_in * 2.54_f64.powi(3);
    assert!(
        (mass::volume(&body_cm) - expected_vol_cm).abs() <= expected_vol_cm * 1e-6,
        "cm vol mismatch"
    );

    // Read natively as Inch (1:1).
    let (body_in, rep_in) = read_step_with_report_as(file.path(), Unit::Inch).expect("read inch");
    assert_eq!(rep_in.unit, Unit::Inch);
    assert!(rep_in.diagnostic.closed);
    validate(&body_in).expect("validate inch");
    assert!((mass::volume(&body_in) - vol_in).abs() <= vol_in * 1e-6);

    // Also verify CONVERSION_BASED_UNIT('CENTIMETRE', 10 mm) -> mm scaling.
    let step_cm = "\
ISO-10303-21;\n\
HEADER;\n\
FILE_DESCRIPTION(('Centimetre conversion unit'),'2;1');\n\
FILE_NAME('cm_box.step','2026-11-29',('Cadio'),('Cadio'),'','','');\n\
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n\
ENDSEC;\n\
DATA;\n\
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
#2=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(10.),#1);\n\
#3=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n\
#4=(CONVERSION_BASED_UNIT('CENTIMETRE',#2)LENGTH_UNIT()NAMED_UNIT(#3));\n\
#5=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
#6=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());\n\
#7=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#4,#5,#6))REPRESENTATION_CONTEXT('ctx','3D'));\n\
#10=CARTESIAN_POINT('',(0.,0.,0.));\n\
#11=CARTESIAN_POINT('',(2.,0.,0.));\n\
#12=POLYLINE('',#10_dummy);\n\
ENDSEC;\n\
END-ISO-10303-21;\n"
        .replace("#12=POLYLINE('',#10_dummy);", "#12=POLYLINE('',(#10,#11));\n#13=GEOMETRIC_CURVE_SET('',(#12));");
    let cm_file = TempFile::new("cm_wire.step");
    std::fs::write(cm_file.path(), step_cm).expect("write cm wire");
    let (wire_mm, _) = read_step_with_report(cm_file.path()).expect("read cm wire as mm");
    assert!((wire_mm.vertices[1].point.x - 20.0).abs() < 1e-9);
}

#[test]
fn corpus_c_rational_nurbs_complex_instance_pcurve_and_seam_curve_periodic_blends() {
    // 1. Periodic toroidal blend solid with explicit SEAM_CURVE + two PCURVEs on the torus face.
    let major = 15.0_f64;
    let minor = 4.0_f64;
    let tol = Tolerance::for_scale(major + minor);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let (e1, _) = CurveDef::basis(axis);
    let torus = Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                domain: Some(Domain::new(
                    0.0,
                    std::f64::consts::TAU,
                    0.0,
                    std::f64::consts::TAU,
                )),
                loops: vec![Loop::outer(vec![
                    Coedge {
                        edge: EntityId::new(3),
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: EntityId::new(3),
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ])],
                tolerance: tol,
            }],
        }],
        edges: vec![Edge {
            id: EntityId::new(3),
            curve: CurveRef(0),
            vertices: [EntityId::new(4), EntityId::new(4)],
            tolerance: tol,
        }],
        vertices: vec![Vertex {
            id: EntityId::new(4),
            point: Point3::new(0.0, 0.0, 0.0) + e1 * (major + minor),
            tolerance: tol,
        }],
        surfaces: vec![SurfaceDef::torus(
            Point3::new(0.0, 0.0, 0.0),
            axis,
            major,
            minor,
        )],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, 0.0),
            axis,
            major + minor,
        )],
        tolerance: tol,
    };
    let mut torus_with_pcurves = torus.clone();
    torus_with_pcurves.shells[0].faces[0].loops[0].coedges[0].pcurve =
        Some(cadio_model::PCurve::Line2 {
            from: cadio_model::Point2::new(0.0, 0.0),
            to: cadio_model::Point2::new(std::f64::consts::TAU, 0.0),
        });
    torus_with_pcurves.shells[0].faces[0].loops[0].coedges[1].pcurve =
        Some(cadio_model::PCurve::Line2 {
            from: cadio_model::Point2::new(0.0, std::f64::consts::TAU),
            to: cadio_model::Point2::new(std::f64::consts::TAU, std::f64::consts::TAU),
        });
    let torus_step = step_text(&torus_with_pcurves, Unit::Millimetre).expect("torus step");
    assert!(torus_step.contains("SEAM_CURVE("));
    assert!(torus_step.contains("PCURVE("));
    let torus_file = TempFile::new("periodic_torus_seam.step");
    std::fs::write(torus_file.path(), &torus_step).expect("write torus");
    let (torus_back, torus_rep) = read_step_with_report(torus_file.path()).expect("read torus");
    assert!(torus_rep.diagnostic.closed);
    validate(&torus_back).expect("validate periodic torus");
    let (torus_pcurves, torus_coedges) = coedge_pcurve_count(&torus_back);
    assert_eq!(torus_pcurves, torus_coedges, "both seam pcurves retained");
    assert_ne!(
        torus_back.shells[0].faces[0].loops[0].coedges[0].pcurve,
        torus_back.shells[0].faces[0].loops[0].coedges[1].pcurve,
        "seam coedges must resolve to distinct v=0 and v=2pi branches"
    );
    let expected_torus_vol = 2.0 * PI * PI * major * minor * minor;
    assert!((mass::volume(&torus_back) - expected_torus_vol).abs() < 1e-4);

    // 2. Independent Part 21 complex-instance rational B_SPLINE_SURFACE_WITH_KNOTS +
    // RATIONAL_B_SPLINE_SURFACE representing an exact 90-degree cylindrical blend patch
    // (radius 10, height 10, corner weights 1.0, mid weight FRAC_1_SQRT_2) closed with planar caps
    // and accompanied by PCURVE + DEFINITIONAL_REPRESENTATION on its boundary edges.
    let w = FRAC_1_SQRT_2;
    let rational_blend_step = format!(
        "ISO-10303-21;\n\
HEADER;\n\
FILE_DESCRIPTION(('Complex rational B-spline blend with PCURVEs'),'2;1');\n\
FILE_NAME('rational_blend.step','2026-11-29T00:00:00',('Cadio'),('Cadio'),'','','');\n\
FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF'));\n\
ENDSEC;\n\
DATA;\n\
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
#2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
#3=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());\n\
#4=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2,#3))REPRESENTATION_CONTEXT('ctx','3D'));\n\
#10=(PARAMETRIC_REPRESENTATION_CONTEXT()REPRESENTATION_CONTEXT('2D','PARAM'));\n\
#100=CARTESIAN_POINT('',(10.,0.,0.));\n\
#101=CARTESIAN_POINT('',(10.,0.,10.));\n\
#102=CARTESIAN_POINT('',(10.,10.,0.));\n\
#103=CARTESIAN_POINT('',(10.,10.,10.));\n\
#104=CARTESIAN_POINT('',(0.,10.,0.));\n\
#105=CARTESIAN_POINT('',(0.,10.,10.));\n\
#106=CARTESIAN_POINT('',(0.,0.,0.));\n\
#107=CARTESIAN_POINT('',(0.,0.,10.));\n\
#20=(\n\
  BOUNDED_SURFACE()\n\
  B_SPLINE_SURFACE(2,1,((#100,#101),(#102,#103),(#104,#105)),.CYLINDRICAL_SURF.,.F.,.F.,.F.)\n\
  B_SPLINE_SURFACE_WITH_KNOTS((3,3),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)\n\
  GEOMETRIC_REPRESENTATION_ITEM()\n\
  RATIONAL_B_SPLINE_SURFACE(((1.,1.),({w},{w}),(1.,1.)))\n\
  REPRESENTATION_ITEM('')\n\
  SURFACE()\n\
);\n\
#21=DIRECTION('',(0.,0.,1.));\n\
#22=DIRECTION('',(1.,0.,0.));\n\
#23=AXIS2_PLACEMENT_3D('',#106,#21,#22);\n\
#24=AXIS2_PLACEMENT_3D('',#107,#21,#22);\n\
#25=PLANE('',#23);\n\
#26=PLANE('',#24);\n\
#27=DIRECTION('',(0.,1.,0.));\n\
#28=AXIS2_PLACEMENT_3D('',#106,#27,#22);\n\
#29=PLANE('',#28);\n\
#30=DIRECTION('',(-1.,0.,0.));\n\
#31=AXIS2_PLACEMENT_3D('',#106,#30,#27);\n\
#32=PLANE('',#31);\n\
#200=VERTEX_POINT('',#100);\n\
#201=VERTEX_POINT('',#104);\n\
#202=VERTEX_POINT('',#106);\n\
#203=VERTEX_POINT('',#101);\n\
#204=VERTEX_POINT('',#105);\n\
#205=VERTEX_POINT('',#107);\n\
#300=CIRCLE('',#23,10.);\n\
#301=CIRCLE('',#24,10.);\n\
#310=CARTESIAN_POINT('',(0.,0.,0.));\n\
#311=DIRECTION('',(1.,0.,0.));\n\
#312=VECTOR('',#311,1.);\n\
#313=LINE('',#310,#312);\n\
#314=DEFINITIONAL_REPRESENTATION('',(#313),#10);\n\
#315=PCURVE('',#20,#314);\n\
#316=SURFACE_CURVE('',#300,(#315),.PCURVE_S1.);\n\
#320=CARTESIAN_POINT('',(0.,1.,0.));\n\
#321=DIRECTION('',(1.,0.,0.));\n\
#322=VECTOR('',#321,1.);\n\
#323=LINE('',#320,#322);\n\
#324=DEFINITIONAL_REPRESENTATION('',(#323),#10);\n\
#325=PCURVE('',#20,#324);\n\
#326=SURFACE_CURVE('',#301,(#325),.PCURVE_S1.);\n\
#330=DIRECTION('',(0.,1.,0.));\n\
#331=DIRECTION('',(-1.,0.,0.));\n\
#332=DIRECTION('',(0.,0.,1.));\n\
#333=VECTOR('',#330,10.);\n\
#334=VECTOR('',#331,10.);\n\
#335=VECTOR('',#332,10.);\n\
#340=LINE('',#106,#333);\n\
#341=LINE('',#104,#335);\n\
#342=LINE('',#107,#333);\n\
#343=LINE('',#106,#335);\n\
#344=LINE('',#106,#312);\n\
#345=LINE('',#100,#335);\n\
#346=LINE('',#107,#312);\n\
#400=EDGE_CURVE('',#200,#201,#316,.T.);\n\
#401=EDGE_CURVE('',#201,#204,#341,.T.);\n\
#402=EDGE_CURVE('',#203,#204,#326,.T.);\n\
#403=EDGE_CURVE('',#200,#203,#345,.T.);\n\
#404=EDGE_CURVE('',#202,#200,#344,.T.);\n\
#405=EDGE_CURVE('',#201,#202,#340,.T.);\n\
#406=EDGE_CURVE('',#205,#203,#346,.T.);\n\
#407=EDGE_CURVE('',#204,#205,#342,.T.);\n\
#408=EDGE_CURVE('',#202,#205,#343,.T.);\n\
#500=ADVANCED_FACE('',(#510),#20,.T.);\n\
#510=FACE_OUTER_BOUND('',#511,.T.);\n\
#511=EDGE_LOOP('',(#512,#513,#514,#515));\n\
#512=ORIENTED_EDGE('',*,*,#400,.T.);\n\
#513=ORIENTED_EDGE('',*,*,#401,.T.);\n\
#514=ORIENTED_EDGE('',*,*,#402,.F.);\n\
#515=ORIENTED_EDGE('',*,*,#403,.F.);\n\
#520=ADVANCED_FACE('',(#521),#25,.F.);\n\
#521=FACE_OUTER_BOUND('',#522,.T.);\n\
#522=EDGE_LOOP('',(#523,#524,#525));\n\
#523=ORIENTED_EDGE('',*,*,#404,.F.);\n\
#524=ORIENTED_EDGE('',*,*,#405,.F.);\n\
#525=ORIENTED_EDGE('',*,*,#400,.F.);\n\
#530=ADVANCED_FACE('',(#531),#26,.T.);\n\
#531=FACE_OUTER_BOUND('',#532,.T.);\n\
#532=EDGE_LOOP('',(#533,#534,#535));\n\
#533=ORIENTED_EDGE('',*,*,#406,.T.);\n\
#534=ORIENTED_EDGE('',*,*,#402,.T.);\n\
#535=ORIENTED_EDGE('',*,*,#407,.T.);\n\
#540=ADVANCED_FACE('',(#541),#29,.F.);\n\
#541=FACE_OUTER_BOUND('',#542,.T.);\n\
#542=EDGE_LOOP('',(#543,#544,#545,#546));\n\
#543=ORIENTED_EDGE('',*,*,#404,.T.);\n\
#544=ORIENTED_EDGE('',*,*,#403,.T.);\n\
#545=ORIENTED_EDGE('',*,*,#406,.F.);\n\
#546=ORIENTED_EDGE('',*,*,#408,.F.);\n\
#550=ADVANCED_FACE('',(#551),#32,.T.);\n\
#551=FACE_OUTER_BOUND('',#552,.T.);\n\
#552=EDGE_LOOP('',(#553,#554,#555,#556));\n\
#553=ORIENTED_EDGE('',*,*,#405,.T.);\n\
#554=ORIENTED_EDGE('',*,*,#408,.T.);\n\
#555=ORIENTED_EDGE('',*,*,#407,.F.);\n\
#556=ORIENTED_EDGE('',*,*,#401,.F.);\n\
#600=CLOSED_SHELL('',(#500,#520,#530,#540,#550));\n\
#601=MANIFOLD_SOLID_BREP('QuarterCylinderBlend',#600);\n\
ENDSEC;\n\
END-ISO-10303-21;\n"
    );

    let blend_file = TempFile::new("rational_blend.step");
    std::fs::write(blend_file.path(), rational_blend_step).expect("write blend");
    let (blend_body, blend_rep) =
        read_step_with_report(blend_file.path()).expect("read rational blend");
    assert!(blend_rep.diagnostic.closed, "{:?}", blend_rep.diagnostic);
    validate(&blend_body).expect("validate rational blend");

    let nurbs_surf = blend_body
        .surfaces
        .iter()
        .find_map(|s| match s {
            SurfaceDef::Nurbs(n) => Some(n.as_ref()),
            _ => None,
        })
        .expect("rational nurbs surface");
    assert!((nurbs_surf.weights[1][0] - w).abs() < 1e-12);

    // Quarter cylinder volume = pi * r^2 * h / 4 = pi * 100 * 10 / 4 = 250 * pi
    let expected_blend_vol = 250.0 * PI;
    let actual_blend_vol = mass::volume(&blend_body);
    assert!(
        (actual_blend_vol - expected_blend_vol).abs() < 1e-2,
        "rational quarter cylinder vol: {actual_blend_vol} vs {expected_blend_vol}"
    );
}

#[test]
fn corpus_d_dirty_step_heal_repair_secondary_edit_mass_and_reexport() {
    // 1. Construct a dirty 6-face STEP box (40 x 30 x 10) with:
    //    - Duplicate VERTEX_POINTs and split unshared EDGE_CURVEs
    //    - A 0.004 mm micro-gap seam on one face's edge & vertices
    let clean_box = extrude(
        &Profile::rectangle(40.0, 30.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("clean box");
    let clean_step = step_text(&clean_box, Unit::Millimetre).expect("clean step");

    // Split the first EDGE_CURVE into an unshared duplicate edge with perturbed vertices (+0.004 mm in Z).
    let edge_line = clean_step
        .lines()
        .find(|l| l.contains("=EDGE_CURVE("))
        .expect("edge curve")
        .to_owned();
    let orig_edge_id = edge_line.split('=').next().unwrap().trim().to_owned();
    let max_id: u64 = clean_step
        .lines()
        .filter_map(|l| l.strip_prefix('#')?.split('=').next()?.trim().parse().ok())
        .max()
        .unwrap_or(1000);
    // Parse vertex refs and curve ref of orig_edge_id: EDGE_CURVE('',#v1,#v2,#c,.T.);
    let inner = edge_line
        .split('(')
        .nth(1)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let parts: Vec<&str> = inner.split(',').collect();
    let v1_ref = parts[1].trim();
    let v2_ref = parts[2].trim();
    let c_ref = parts[3].trim();

    let find_line = |id: &str| -> String {
        clean_step
            .lines()
            .find(|l| l.starts_with(&format!("{id}=")))
            .expect("line")
            .to_owned()
    };
    let vp1_line = find_line(v1_ref);
    let vp2_line = find_line(v2_ref);
    let cp1_ref = vp1_line
        .split('#')
        .nth(2)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let cp2_ref = vp2_line
        .split('#')
        .nth(2)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let cp1_line = find_line(&format!("#{cp1_ref}"));
    let cp2_line = find_line(&format!("#{cp2_ref}"));

    fn perturb_cp(line: &str, new_id: u64, dz: f64) -> String {
        let coords = line.split(",(").nth(1).unwrap().split("))").next().unwrap();
        let nums: Vec<f64> = coords
            .split(',')
            .map(|s| s.trim().parse().unwrap())
            .collect();
        format!(
            "#{new_id}=CARTESIAN_POINT('',({},{},{}));",
            nums[0],
            nums[1],
            nums[2] + dz
        )
    }

    let cp1_dup = max_id + 1;
    let cp2_dup = max_id + 2;
    let vp1_dup = max_id + 3;
    let vp2_dup = max_id + 4;
    let edge_dup = max_id + 5;
    let line_dup_id = max_id + 6;

    // Duplicate the underlying LINE too with shifted origin so the micro-gap seam is geometric.
    let c_line = find_line(c_ref);
    let extra_lines = if c_line.contains("=LINE(") {
        let c_vec = c_line.split('#').nth(3).unwrap().split(')').next().unwrap();
        format!(
            "{}\n{}\n#{vp1_dup}=VERTEX_POINT('',#{cp1_dup});\n#{vp2_dup}=VERTEX_POINT('',#{cp2_dup});\n#{line_dup_id}=LINE('',#{cp1_dup},#{c_vec});\n#{edge_dup}=EDGE_CURVE('',#{vp1_dup},#{vp2_dup},#{line_dup_id},.T.);",
            perturb_cp(&cp1_line, cp1_dup, 0.004),
            perturb_cp(&cp2_line, cp2_dup, 0.004),
        )
    } else {
        format!(
            "{}\n{}\n#{vp1_dup}=VERTEX_POINT('',#{cp1_dup});\n#{vp2_dup}=VERTEX_POINT('',#{cp2_dup});\n#{edge_dup}=EDGE_CURVE('',#{vp1_dup},#{vp2_dup},{c_ref},.T.);",
            perturb_cp(&cp1_line, cp1_dup, 0.004),
            perturb_cp(&cp2_line, cp2_dup, 0.004),
        )
    };

    let mut replaced_oe = false;
    let mut dirty_lines = Vec::new();
    for line in clean_step.lines() {
        if !replaced_oe
            && line.contains("=ORIENTED_EDGE(")
            && line.contains(&format!("{orig_edge_id},"))
        {
            dirty_lines.push(line.replacen(
                &format!("{orig_edge_id},"),
                &format!("#{edge_dup},"),
                1,
            ));
            replaced_oe = true;
        } else {
            dirty_lines.push(line.to_owned());
        }
        if line == edge_line {
            dirty_lines.push(extra_lines.clone());
        }
    }
    assert!(replaced_oe);
    let dirty_step = dirty_lines.join("\n") + "\n";

    let dirty_file = TempFile::new("dirty_micro_gap.step");
    std::fs::write(dirty_file.path(), dirty_step).expect("write dirty step");

    // Stage 3 import reports open seam without silent healing.
    let (dirty_body, dirty_report) =
        read_step_with_report(dirty_file.path()).expect("read dirty step");
    assert_eq!(dirty_body.kind, BodyKind::Sheet);
    assert!(!dirty_report.diagnostic.closed);
    assert!(dirty_report.diagnostic.open_edges >= 2);

    // Heal the dirty body under tolerance bound.
    let (healed_body, heal_rep) = heal_body(
        &dirty_body,
        HealOptions {
            sew_tolerance: 0.02,
            ..HealOptions::default()
        },
    )
    .expect("heal micro-gap body");
    assert!(heal_rep.sewn_edges >= 1);
    validate(&healed_body).expect("healed body validates as closed solid");
    assert!((mass::volume(&healed_body) - 12000.0).abs() < 5.0);

    // Secondary feature edits on healed body:
    // (1) Cut a through-hole (radius 4 -> pi*16*10 removed)
    let healed_vol = mass::volume(&healed_body);
    let holed = cut_through_hole(&healed_body, Hole::at(0.0, 0.0, 4.0)).expect("cut hole");
    validate(&holed).expect("holed healed body validates");
    let expected_holed_vol = healed_vol - PI * 16.0 * 10.0;
    let holed_vol = mass::volume(&holed);
    assert!(
        (holed_vol - expected_holed_vol).abs() < 1.0,
        "healed_vol={healed_vol}, holed_vol={holed_vol}, expected={expected_holed_vol}"
    );

    // (2) Fillet a vertical edge of the healed body as well.
    let vertical_edge = healed_body
        .edges
        .iter()
        .find(|e| {
            let p0 = healed_body.vertex(e.vertices[0]).unwrap().point;
            let p1 = healed_body.vertex(e.vertices[1]).unwrap().point;
            (p0.x - p1.x).abs() < 1e-6 && (p0.y - p1.y).abs() < 1e-6
        })
        .expect("vertical edge")
        .id;
    let filleted =
        fillet_edges(&healed_body, &[vertical_edge], 2.0, Tolerance::default()).expect("fillet");
    validate(&filleted.body).expect("filleted healed body validates");
    assert!(mass::volume(&filleted.body) < mass::volume(&healed_body));

    // Re-export holed healed body to STEP & 3MF and validate round-trips.
    let reexport_step = TempFile::new("healed_holed_reexport.step");
    write_step(reexport_step.path(), &holed, Unit::Millimetre).expect("write step");
    let (step_back, _) = read_step(reexport_step.path()).expect("read back reexported step");
    validate(&step_back).expect("reexported step validates");
    assert!((mass::volume(&step_back) - holed_vol).abs() < 1e-4);

    let reexport_3mf = TempFile::new("healed_holed_reexport.3mf");
    write_3mf(
        reexport_3mf.path(),
        &[ThreeMfObject {
            id: "healed_holed".to_owned(),
            body: &holed,
            color_srgb: None,
            mesh: None,
        }],
        &[ThreeMfItem {
            object_index: 0,
            placement: OccurrencePlacement::at_origin(),
        }],
        ThreeMfUnit::Millimeter,
        Tolerance::default(),
    )
    .expect("write 3mf");
    let threemf_back = read_3mf(reexport_3mf.path()).expect("read back reexported 3mf");
    assert_eq!(threemf_back.objects.len(), 1);
    assert!(!threemf_back.objects[0].triangles.is_empty());

    // 2. Also verify sliver-face collapse + sew via `HealOptions::industrial()` on a body
    //    carrying a 4-edge micro-width sliver face (0.004 mm wide, 20 mm long).
    let tol = Tolerance::default();
    let sliver_body = build_box_with_sliver(20.0, 10.0, 10.0, 0.004, tol);
    let (sliver_healed, sliver_rep) =
        heal_body(&sliver_body, HealOptions::industrial()).expect("heal sliver body");
    assert!(
        sliver_rep.sliver_faces_removed >= 1,
        "expected sliver collapse, got {sliver_rep:?}"
    );
    validate(&sliver_healed).expect("sliver-healed body validates");
    let sliver_holed =
        cut_through_hole(&sliver_healed, Hole::at(0.0, 0.0, 2.5)).expect("cut hole after sliver");
    validate(&sliver_holed).expect("holed sliver-healed body validates");
}

#[test]
fn mixed_unit_assembly_resolves_sheet_and_wire_units_from_owning_representation() {
    check_sheet_and_wire_assembly(
        "#145=SHAPE_DEFINITION_REPRESENTATION(#143,#144);
#215=SHAPE_DEFINITION_REPRESENTATION(#213,#214);",
    );
}

#[test]
fn sheet_and_wire_keep_geometry_and_placement_through_two_representation_links() {
    // The occurrence transforms reference the detail at the far end of each chain.
    check_sheet_and_wire_assembly(
        "#145=SHAPE_DEFINITION_REPRESENTATION(#143,#146);
#146=SHAPE_REPRESENTATION('',(#23),#13);
#147=SHAPE_REPRESENTATION('',(#23),#13);
#148=SHAPE_REPRESENTATION_RELATIONSHIP('','',#146,#147);
#149=SHAPE_REPRESENTATION_RELATIONSHIP('','',#147,#144);
#215=SHAPE_DEFINITION_REPRESENTATION(#213,#216);
#216=SHAPE_REPRESENTATION('',(#23),#13);
#217=SHAPE_REPRESENTATION('',(#23),#13);
#218=REPRESENTATION_RELATIONSHIP('','',#217,#216);
#219=REPRESENTATION_RELATIONSHIP('','',#214,#217);",
    );
}

fn check_sheet_and_wire_assembly(bindings: &str) {
    // Mixed-unit STEP assembly declaring an INCH conversion unit (making the file-wide unit 25.4 mm)
    // alongside millimetre sheet (SHELL_BASED_SURFACE_MODEL) and millimetre wire (GEOMETRIC_CURVE_SET)
    // representations plus an inch wire representation. Sheet and wire geometry must scale by their
    // owning representation's context, not the file-wide INCH fallback.
    let step = format!(
        "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Mixed-unit assembly with mm sheet, mm wire, and inch wire'),'2;1');
FILE_NAME('mixed_sheet_wire.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=APPLICATION_CONTEXT('automotive design');
#2=PRODUCT_CONTEXT('',#1,'mechanical');
#3=PRODUCT_DEFINITION_CONTEXT('part',#1,'design');
#10=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#11=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#12=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());
#13=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#10,#11,#12))REPRESENTATION_CONTEXT('mm_ctx','3D'));
#14=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#10);
#15=(CONVERSION_BASED_UNIT('INCH',#14)LENGTH_UNIT()NAMED_UNIT(*));
#16=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#15,#11,#12))REPRESENTATION_CONTEXT('inch_ctx','3D'));
#20=CARTESIAN_POINT('',(0.,0.,0.));
#21=DIRECTION('',(0.,0.,1.));
#22=DIRECTION('',(1.,0.,0.));
#23=AXIS2_PLACEMENT_3D('',#20,#21,#22);
#30=PRODUCT('asm_root','asm_root','',(#2));
#31=PRODUCT_DEFINITION_FORMATION('','',#30);
#32=PRODUCT_DEFINITION('d_root','',#31,#3);
#33=PRODUCT_DEFINITION_SHAPE('','',#32);
#24=AXIS2_PLACEMENT_3D('',#101,#21,#22);
#25=AXIS2_PLACEMENT_3D('',#103,#21,#22);
#34=SHAPE_REPRESENTATION('asm_root',(#23,#24,#25),#13);
#35=SHAPE_DEFINITION_REPRESENTATION(#33,#34);
#100=CARTESIAN_POINT('',(0.,0.,0.));
#101=CARTESIAN_POINT('',(10.,0.,0.));
#102=CARTESIAN_POINT('',(10.,10.,0.));
#103=CARTESIAN_POINT('',(0.,10.,0.));
#104=VERTEX_POINT('',#100);
#105=VERTEX_POINT('',#101);
#106=VERTEX_POINT('',#102);
#107=VERTEX_POINT('',#103);
#108=DIRECTION('',(1.,0.,0.));
#109=DIRECTION('',(0.,1.,0.));
#110=DIRECTION('',(-1.,0.,0.));
#111=DIRECTION('',(0.,-1.,0.));
#112=VECTOR('',#108,10.);
#113=VECTOR('',#109,10.);
#114=VECTOR('',#110,10.);
#115=VECTOR('',#111,10.);
#116=LINE('',#100,#112);
#117=LINE('',#101,#113);
#118=LINE('',#102,#114);
#119=LINE('',#103,#115);
#120=EDGE_CURVE('',#104,#105,#116,.T.);
#121=EDGE_CURVE('',#105,#106,#117,.T.);
#122=EDGE_CURVE('',#106,#107,#118,.T.);
#123=EDGE_CURVE('',#107,#104,#119,.T.);
#124=ORIENTED_EDGE('',*,*,#120,.T.);
#125=ORIENTED_EDGE('',*,*,#121,.T.);
#126=ORIENTED_EDGE('',*,*,#122,.T.);
#127=ORIENTED_EDGE('',*,*,#123,.T.);
#128=EDGE_LOOP('',(#124,#125,#126,#127));
#129=FACE_OUTER_BOUND('',#128,.T.);
#130=PLANE('',#23);
#131=ADVANCED_FACE('',(#129),#130,.T.);
#132=OPEN_SHELL('',(#131));
#133=SHELL_BASED_SURFACE_MODEL('mm_patch',(#132));
#140=PRODUCT('mm_sheet','mm_sheet','',(#2));
#141=PRODUCT_DEFINITION_FORMATION('','',#140);
#142=PRODUCT_DEFINITION('d_sheet','',#141,#3);
#143=PRODUCT_DEFINITION_SHAPE('','',#142);
#144=MANIFOLD_SURFACE_SHAPE_REPRESENTATION('mm_sheet',(#133,#23),#13);
#200=CARTESIAN_POINT('',(0.,0.,0.));
#201=CARTESIAN_POINT('',(15.,0.,0.));
#202=POLYLINE('',(#200,#201));
#203=GEOMETRIC_CURVE_SET('mm_wire_set',(#202));
#210=PRODUCT('mm_wire','mm_wire','',(#2));
#211=PRODUCT_DEFINITION_FORMATION('','',#210);
#212=PRODUCT_DEFINITION('d_mm_wire','',#211,#3);
#213=PRODUCT_DEFINITION_SHAPE('','',#212);
#214=GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION('mm_wire',(#203,#23),#13);
#300=CARTESIAN_POINT('',(0.,0.,0.));
#301=CARTESIAN_POINT('',(1.,0.,0.));
#302=POLYLINE('',(#300,#301));
#303=GEOMETRIC_CURVE_SET('inch_wire_set',(#302));
#310=PRODUCT('inch_wire','inch_wire','',(#2));
#311=PRODUCT_DEFINITION_FORMATION('','',#310);
#312=PRODUCT_DEFINITION('d_inch_wire','',#311,#3);
#313=PRODUCT_DEFINITION_SHAPE('','',#312);
#314=GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION('inch_wire',(#303,#23),#16);
#315=SHAPE_DEFINITION_REPRESENTATION(#313,#314);
{bindings}
#400=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u_sheet','u_sheet','',#32,#142,$);
#401=PRODUCT_DEFINITION_SHAPE('','',#400);
#402=ITEM_DEFINED_TRANSFORMATION('','',#23,#24);
#403=(REPRESENTATION_RELATIONSHIP('','',#144,#34)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#402)SHAPE_REPRESENTATION_RELATIONSHIP());
#404=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#403,#401);
#410=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u_mm_wire','u_mm_wire','',#32,#212,$);
#411=PRODUCT_DEFINITION_SHAPE('','',#410);
#412=ITEM_DEFINED_TRANSFORMATION('','',#23,#25);
#413=(REPRESENTATION_RELATIONSHIP('','',#214,#34)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#412)SHAPE_REPRESENTATION_RELATIONSHIP());
#414=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#413,#411);
#420=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u_inch_wire','u_inch_wire','',#32,#312,$);
#421=PRODUCT_DEFINITION_SHAPE('','',#420);
#422=ITEM_DEFINED_TRANSFORMATION('','',#23,#23);
#423=(REPRESENTATION_RELATIONSHIP('','',#314,#34)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#422)SHAPE_REPRESENTATION_RELATIONSHIP());
#424=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#423,#421);
ENDSEC;
END-ISO-10303-21;
"
    );

    let file = TempFile::new("mixed_sheet_wire.step");
    std::fs::write(file.path(), step).expect("write mixed-unit sheet/wire STEP");
    let (asm, _report) =
        cadio_exchange::step::read_assembly_with_report_as(file.path(), Unit::Millimetre)
            .expect("import mixed-unit sheet/wire assembly");
    assert_eq!(asm.instances.len(), 3, "expected 3 instances");

    let by_name = |name: &str| {
        asm.instances
            .iter()
            .find(|inst| inst.name == name)
            .unwrap_or_else(|| panic!("missing instance {name}"))
    };

    let mm_sheet = by_name("mm_sheet");
    assert_eq!(mm_sheet.body.kind, cadio_model::BodyKind::Sheet);
    assert!((mm_sheet.placement.x - 10.0).abs() < 1e-6);
    let max_x_sheet = mm_sheet
        .body
        .vertices
        .iter()
        .map(|v| v.point.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let max_y_sheet = mm_sheet
        .body
        .vertices
        .iter()
        .map(|v| v.point.y)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (max_x_sheet - 10.0).abs() < 1e-6 && (max_y_sheet - 10.0).abs() < 1e-6,
        "mm_sheet scaled wrongly: ({max_x_sheet}, {max_y_sheet})"
    );

    let mm_wire = by_name("mm_wire");
    assert_eq!(mm_wire.body.kind, cadio_model::BodyKind::Wire);
    assert!((mm_wire.placement.y - 10.0).abs() < 1e-6);
    let mm_wire_len = mm_wire
        .body
        .curve(mm_wire.body.edges[0].curve)
        .expect("mm_wire curve")
        .point_at(0.0)
        .distance(
            mm_wire
                .body
                .curve(mm_wire.body.edges[0].curve)
                .expect("mm_wire curve")
                .point_at(1.0),
        );
    assert!(
        (mm_wire_len - 15.0).abs() < 1e-6,
        "mm_wire length {mm_wire_len} vs 15.0 mm"
    );

    let inch_wire = by_name("inch_wire");
    assert_eq!(inch_wire.body.kind, cadio_model::BodyKind::Wire);
    let inch_wire_len = inch_wire
        .body
        .curve(inch_wire.body.edges[0].curve)
        .expect("inch_wire curve")
        .point_at(0.0)
        .distance(
            inch_wire
                .body
                .curve(inch_wire.body.edges[0].curve)
                .expect("inch_wire curve")
                .point_at(1.0),
        );
    assert!(
        (inch_wire_len - 25.4).abs() < 1e-6,
        "inch_wire length {inch_wire_len} vs 25.4 mm"
    );
}

#[test]
fn trimmed_composite_preserves_conic_angles_and_periodic_wrapped_arc_span() {
    let pi_2 = std::f64::consts::FRAC_PI_2;
    let pi_8 = std::f64::consts::FRAC_PI_8;
    // 1) One-segment COMPOSITE_CURVE containing a [0, pi/2] CIRCLE (R=10) and an ELLIPSE (12, 6),
    //    each trimmed to [0, pi/8] via TRIMMED_CURVE -> must land at exact angle pi/8 (0.392699),
    //    NOT the distorted rational-NURBS linear parameter 0.25 (~0.376959).
    let conic_comp_step = format!(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('Trimmed COMPOSITE_CURVE over CIRCLE and ELLIPSE'),'2;1');\n\
         FILE_NAME('trimmed_comp_conic.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #20=CIRCLE('',#13,10.);\n\
         #21=TRIMMED_CURVE('',#20,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({pi_2})),.T.,.PARAMETER.);\n\
         #22=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#21);\n\
         #23=COMPOSITE_CURVE('',(#22),.F.);\n\
         #24=TRIMMED_CURVE('',#23,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({pi_8})),.T.,.PARAMETER.);\n\
         #30=ELLIPSE('',#13,12.,6.);\n\
         #31=TRIMMED_CURVE('',#30,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({pi_2})),.T.,.PARAMETER.);\n\
         #32=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#31);\n\
         #33=COMPOSITE_CURVE('',(#32),.F.);\n\
         #34=TRIMMED_CURVE('',#33,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE({pi_8})),.T.,.PARAMETER.);\n\
         #40=GEOMETRIC_CURVE_SET('',(#24,#34));\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    );
    let conic_file = TempFile::new("trimmed_comp_conic.step");
    std::fs::write(conic_file.path(), conic_comp_step).expect("write trimmed_comp_conic.step");
    let (wire, _) =
        read_step_with_report(conic_file.path()).expect("import trimmed composite conic wire");
    validate(&wire).expect("trimmed composite conic wire validates");
    assert_eq!(wire.edges.len(), 2);

    let c_end = wire
        .curve(wire.edges[0].curve)
        .expect("circle comp")
        .point_at(1.0);
    let expected_c = Point3::new(10.0 * pi_8.cos(), 10.0 * pi_8.sin(), 0.0);
    assert!(
        c_end.distance(expected_c) < 1e-7,
        "composite CIRCLE end {c_end:?} vs exact pi/8 {expected_c:?} (angle={:.6})",
        c_end.y.atan2(c_end.x)
    );
    let e_end = wire
        .curve(wire.edges[1].curve)
        .expect("ellipse comp")
        .point_at(1.0);
    let expected_e = Point3::new(12.0 * pi_8.cos(), 6.0 * pi_8.sin(), 0.0);
    assert!(
        e_end.distance(expected_e) < 1e-7,
        "composite ELLIPSE end {e_end:?} vs exact pi/8 {expected_e:?}"
    );

    // 2) Wrapped forward circular arc 350° -> 10° (20° span, degree angle unit) followed by a
    //    LINE segment of span 1.0 (composite domain [0, 21]).
    //    - Trim [20.0, 21.0] must select the LINE segment (not part of a bogus 340° arc).
    //    - Trim [5.0, 20.5] must start at exact angle 355° (-5°) and end at the line midpoint.
    let rad10 = 10.0_f64.to_radians();
    let rad355 = 355.0_f64.to_radians();
    let line_start = Point3::new(10.0 * rad10.cos(), 10.0 * rad10.sin(), 0.0);
    let line_end = Point3::new(line_start.x + 10.0, line_start.y, 0.0);
    let line_mid = Point3::new(line_start.x + 5.0, line_start.y, 0.0);
    let wrapped_step = format!(
        "ISO-10303-21;\nHEADER;\n\
         FILE_DESCRIPTION(('Wrapped 350->10 deg arc + line COMPOSITE_CURVE'),'2;1');\n\
         FILE_NAME('wrapped_arc_comp.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
         #3=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.017453292519943295),#2);\n\
         #4=(CONVERSION_BASED_UNIT('DEGREE',#3)NAMED_UNIT(*)PLANE_ANGLE_UNIT());\n\
         #5=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#4))REPRESENTATION_CONTEXT('ctx','3D'));\n\
         #10=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #11=DIRECTION('',(0.,0.,1.));\n\
         #12=DIRECTION('',(1.,0.,0.));\n\
         #13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n\
         #14=CARTESIAN_POINT('',({:.12},{:.12},0.));\n\
         #15=VECTOR('',#12,10.);\n\
         #20=CIRCLE('',#13,10.);\n\
         #21=TRIMMED_CURVE('',#20,(PARAMETER_VALUE(350.)),(PARAMETER_VALUE(10.)),.T.,.PARAMETER.);\n\
         #22=LINE('',#14,#15);\n\
         #23=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#21);\n\
         #24=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#22);\n\
         #25=COMPOSITE_CURVE('',(#23,#24),.F.);\n\
         #26=TRIMMED_CURVE('',#25,(PARAMETER_VALUE(20.)),(PARAMETER_VALUE(21.)),.T.,.PARAMETER.);\n\
         #27=TRIMMED_CURVE('',#25,(PARAMETER_VALUE(5.)),(PARAMETER_VALUE(20.5)),.T.,.PARAMETER.);\n\
         #30=GEOMETRIC_CURVE_SET('',(#26,#27));\n\
         ENDSEC;\nEND-ISO-10303-21;\n",
        line_start.x, line_start.y
    );
    let wrapped_file = TempFile::new("wrapped_arc_comp.step");
    std::fs::write(wrapped_file.path(), wrapped_step).expect("write wrapped_arc_comp.step");
    let (wrapped_wire, _) =
        read_step_with_report(wrapped_file.path()).expect("import wrapped arc composite wire");
    validate(&wrapped_wire).expect("wrapped arc composite wire validates");
    assert_eq!(wrapped_wire.edges.len(), 2);

    let line_only = wrapped_wire
        .curve(wrapped_wire.edges[0].curve)
        .expect("line sub-trim");
    assert!(
        line_only.point_at(0.0).distance(line_start) < 1e-6,
        "line_only start {:?} vs {:?}",
        line_only.point_at(0.0),
        line_start
    );
    assert!(
        line_only.point_at(1.0).distance(line_end) < 1e-6,
        "line_only end {:?} vs {:?}",
        line_only.point_at(1.0),
        line_end
    );

    let across = wrapped_wire
        .curve(wrapped_wire.edges[1].curve)
        .expect("across sub-trim");
    let expected_355 = Point3::new(10.0 * rad355.cos(), 10.0 * rad355.sin(), 0.0);
    assert!(
        across.point_at(0.0).distance(expected_355) < 1e-6,
        "across start {:?} vs exact 355 deg {:?}",
        across.point_at(0.0),
        expected_355
    );
    assert!(
        across.point_at(1.0).distance(line_mid) < 1e-6,
        "across end {:?} vs line midpoint {:?}",
        across.point_at(1.0),
        line_mid
    );
}

#[test]
fn unclamped_bspline_composite_uses_active_knot_domain_for_trims() {
    // Degree-1 unclamped B-spline with controls at x = 0, 1, 2, 3 and knots [-1, 0, 1, 2, 3, 4]:
    // its active domain is [0, 3] (span 3), NOT [-1, 4] (span 5).
    // 1) One-segment COMPOSITE_CURVE trimmed to [0, 1] must end at x = 1.0 (NOT x = 0.6).
    // 2) Two-segment COMPOSITE_CURVE (unclamped spline span 3 + vertical LINE span 1 = [0, 4])
    //    trimmed to [3, 4] must select the vertical line (3,0,0) -> (3,10,0).
    let step = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Unclamped B-spline active knot domain composite trims'),'2;1');
FILE_NAME('unclamped_comp.step','2026-12-26T00:00:00',('Cadio'),('Cadio'),'cadio','test','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#3=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2))REPRESENTATION_CONTEXT('ctx','3D'));
#10=CARTESIAN_POINT('',(0.,0.,0.));
#11=CARTESIAN_POINT('',(1.,0.,0.));
#12=CARTESIAN_POINT('',(2.,0.,0.));
#13=CARTESIAN_POINT('',(3.,0.,0.));
#14=DIRECTION('',(0.,1.,0.));
#15=VECTOR('',#14,10.);
#20=B_SPLINE_CURVE_WITH_KNOTS('',1,(#10,#11,#12,#13),.UNSPECIFIED.,.F.,.F.,(1,1,1,1,1,1),(-1.,0.,1.,2.,3.,4.),.UNSPECIFIED.);
#21=LINE('',#13,#15);
#22=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#20);
#23=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#21);
#24=COMPOSITE_CURVE('',(#22),.F.);
#25=TRIMMED_CURVE('',#24,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(1.)),.T.,.PARAMETER.);
#26=COMPOSITE_CURVE('',(#22,#23),.F.);
#27=TRIMMED_CURVE('',#26,(PARAMETER_VALUE(3.)),(PARAMETER_VALUE(4.)),.T.,.PARAMETER.);
#30=GEOMETRIC_CURVE_SET('',(#25,#27));
ENDSEC;
END-ISO-10303-21;
";
    let file = TempFile::new("unclamped_comp.step");
    std::fs::write(file.path(), step).expect("write unclamped_comp.step");
    let (wire, _) = read_step_with_report(file.path()).expect("import unclamped composite trims");
    validate(&wire).expect("unclamped composite wire validates");
    assert_eq!(wire.edges.len(), 2);

    let sub1 = wire
        .curve(wire.edges[0].curve)
        .expect("1-seg unclamped trim");
    assert!(
        sub1.point_at(0.0).distance(Point3::new(0.0, 0.0, 0.0)) < 1e-9,
        "sub1 start {:?}",
        sub1.point_at(0.0)
    );
    assert!(
        sub1.point_at(1.0).distance(Point3::new(1.0, 0.0, 0.0)) < 1e-9,
        "sub1 end {:?} vs exact (1, 0, 0)",
        sub1.point_at(1.0)
    );

    let sub2 = wire.curve(wire.edges[1].curve).expect("2-seg line trim");
    assert!(
        sub2.point_at(0.0).distance(Point3::new(3.0, 0.0, 0.0)) < 1e-9,
        "sub2 start {:?}",
        sub2.point_at(0.0)
    );
    assert!(
        sub2.point_at(1.0).distance(Point3::new(3.0, 10.0, 0.0)) < 1e-9,
        "sub2 end {:?}",
        sub2.point_at(1.0)
    );
}
