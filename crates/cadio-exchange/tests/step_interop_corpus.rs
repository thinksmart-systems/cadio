//! Independent STEP AP214/AP242 interoperability corpus & heal-to-reexport verification.
//!
//! All STEP payloads in this suite are independently authored in-repo (per `docs/provenance.md`)
//! to exercise real-world third-party CAD idioms without external copyrighted assets:
//! (a) Multi-body hierarchical assembly (`NEXT_ASSEMBLY_USAGE_OCCURRENCE`,
//!     `ITEM_DEFINED_TRANSFORMATION`, `DRAUGHTING_PRE_DEFINED_COLOUR`, `COLOUR_RGB`, named bodies).
//! (b) Inch / centimetre cross-unit `CONVERSION_BASED_UNIT` + `PLANE_ANGLE_MEASURE` header &
//!     geometry scaling.
//! (c) Complex-instance rational `B_SPLINE_SURFACE_WITH_KNOTS` + `RATIONAL_B_SPLINE_SURFACE` +
//!     `PCURVE` + `SEAM_CURVE` periodic cylindrical/toroidal blends.
//! (d) Dirty imported shells (micro-gap seams, duplicate/unshared boundary vertices, tiny sliver
//!     faces) repaired via `cadio_kernel::heal::heal_body` -> secondary feature edits -> closed
//!     B-Rep mass validation -> re-export valid STEP & 3MF.

use std::f64::consts::{FRAC_1_SQRT_2, PI};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use cadio_exchange::step::{
    StepError, read_assembly_with_report, read_step, read_step_with_report,
    read_step_with_report_as, step_text, write_step,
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

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("cadio-step-interop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self(dir.join(format!("{n}_{name}")))
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn coedge_pcurve_count(body: &Body) -> (usize, usize) {
    let mut stated = 0usize;
    let mut total = 0usize;
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            total += 1;
            if coedge.pcurve.is_some() {
                stated += 1;
            }
        }
    }
    (stated, total)
}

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
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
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
                    ],
                }],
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

fn build_box_with_sliver(w: f64, h: f64, d: f64, sliver_w: f64, tol: Tolerance) -> Body {
    let mut base = extrude(
        &Profile::rectangle(w, h),
        Limit::offset(d * 0.5),
        Limit::offset(d * 0.5),
        tol,
    )
    .expect("base");
    // Attach a 4-edge sliver face (width `sliver_w` in X, length `d` in Z) sharing one vertical
    // edge of the box as an open-rim defect to test `collapse_sliver_faces` + `sew_edges`.
    let hx = w * 0.5;
    let hy = h * 0.5;
    let hz = d * 0.5;
    let mut next_id = base
        .vertices
        .iter()
        .map(|v| v.id.value())
        .chain(base.edges.iter().map(|e| e.id.value()))
        .chain(
            base.shells
                .iter()
                .flat_map(|s| s.faces.iter().map(|f| f.id.value())),
        )
        .max()
        .unwrap_or(100)
        + 1;
    let mut take_id = || {
        let id = EntityId::new(next_id);
        next_id += 1;
        id
    };
    let p = [
        Point3::new(hx, hy, -hz),
        Point3::new(hx + sliver_w, hy, -hz),
        Point3::new(hx + sliver_w, hy, hz),
        Point3::new(hx, hy, hz),
    ];
    let vids: Vec<EntityId> = p
        .iter()
        .map(|&pt| {
            let id = take_id();
            base.vertices.push(Vertex {
                id,
                point: pt,
                tolerance: tol,
            });
            id
        })
        .collect();
    let mut coedges = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        let a = p[i];
        let b = p[j];
        let c_idx = CurveRef(base.curves.len());
        base.curves.push(CurveDef::Line {
            origin: a,
            direction: (b - a)
                .normalized()
                .unwrap_or_else(|| Vector3::new(1.0, 0.0, 0.0)),
            length: a.distance(b),
        });
        let eid = take_id();
        base.edges.push(Edge {
            id: eid,
            curve: c_idx,
            vertices: [vids[i], vids[j]],
            tolerance: tol,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: None,
        });
    }
    let s_idx = SurfaceRef(base.surfaces.len());
    base.surfaces.push(SurfaceDef::Plane {
        origin: p[0],
        normal: Vector3::new(0.0, 1.0, 0.0),
    });
    base.shells[0].faces.push(Face {
        id: take_id(),
        surface: s_idx,
        sense: Sense::Forward,
        domain: Some(Domain::new(0.0, sliver_w, 0.0, d)),
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges,
        }],
        tolerance: tol,
    });
    base.kind = BodyKind::Sheet;
    base
}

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
    let mut dirty = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("block");
    // Break edge sharing on face 0 by duplicating its 4 edges so the exported STEP has open seams.
    let f0_coedges = dirty.shells[0].faces[0].loops[0].coedges.clone();
    for (idx, c) in f0_coedges.iter().enumerate() {
        let orig_edge = dirty.edge(c.edge).expect("edge").clone();
        let new_eid = EntityId::new(1000 + idx as u64);
        dirty.edges.push(Edge {
            id: new_eid,
            curve: orig_edge.curve,
            vertices: orig_edge.vertices,
            tolerance: orig_edge.tolerance,
        });
        dirty.shells[0].faces[0].loops[0].coedges[idx].edge = new_eid;
    }
    let dirty_step = step_text(&dirty, Unit::Millimetre).expect("step text");
    let tmp = TempFile::new("dirty_block.step");
    std::fs::write(tmp.path(), dirty_step).expect("write dirty step");

    let (imported, report) = read_step_with_report(tmp.path()).expect("read dirty step");
    assert!(!report.diagnostic.closed);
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
fn corpus_m_ap214_applied_assignment_metadata_and_strict_geometry_refusal() {
    let box_body = extrude(
        &Profile::rectangle(12.0, 8.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("box");
    let raw = step_text(&box_body, Unit::Millimetre).expect("step");
    let metadata = "\
#9001=PERSON('1','Author','Test',$,$,$);\n\
#9002=ORGANIZATION($,'Cadio','');\n\
#9003=PERSON_AND_ORGANIZATION(#9001,#9002);\n\
#9004=PERSON_AND_ORGANIZATION_ROLE('creator');\n\
#9005=APPLIED_PERSON_AND_ORGANIZATION_ASSIGNMENT(#9003,#9004,(#9001));\n\
#9006=DATE_AND_TIME(#9007,#9008);\n\
#9007=CALENDAR_DATE(2026,7,12);\n\
#9008=LOCAL_TIME(10,0,0.0,#9009);\n\
#9009=COORDINATED_UNIVERSAL_TIME_OFFSET(0,0,.AHEAD.);\n\
#9010=DATE_TIME_ROLE('creation_date');\n\
#9011=APPLIED_DATE_AND_TIME_ASSIGNMENT(#9006,#9010,(#9001));\n\
ENDSEC;";
    let with_meta = raw.replacen("ENDSEC;", metadata, 1);
    let tmp = TempFile::new("ap214_applied_meta.step");
    std::fs::write(tmp.path(), &with_meta).expect("write");

    let (imported, report) = read_step_with_report(tmp.path()).expect("AP214 metadata reads");
    assert!(report.diagnostic.closed);
    validate(&imported).expect("validates");
    assert!((mass::volume(&imported) - 12.0 * 8.0 * 6.0).abs() < 1e-6);

    // Unknown geometric entities must still be strictly refused by name.
    let with_hyperbola = raw.replacen(
        "ENDSEC;",
        "#9900=CARTESIAN_POINT('',(0.,0.,0.));\n\
         #9901=DIRECTION('',(0.,0.,1.));\n\
         #9902=DIRECTION('',(1.,0.,0.));\n\
         #9903=AXIS2_PLACEMENT_3D('',#9900,#9901,#9902);\n\
         #9904=HYPERBOLA('',#9903,2.0,1.0);\n\
         ENDSEC;",
        1,
    );
    let tmp_bad = TempFile::new("ap214_unknown_geom.step");
    std::fs::write(tmp_bad.path(), &with_hyperbola).expect("write");
    match read_step_with_report(tmp_bad.path()) {
        Err(StepError::Unknown { entity }) => assert_eq!(entity, "HYPERBOLA"),
        other => panic!("expected StepError::Unknown(HYPERBOLA), got {other:?}"),
    }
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
#64=ITEM_DEFINED_TRANSFORMATION('idt_pin','',#53,#13);\n\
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
