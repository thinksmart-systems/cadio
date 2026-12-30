//! Synthetic tests for P1 STEP topology completion:
//! - `BREP_WITH_VOIDS` + `ORIENTED_CLOSED_SHELL`
//! - `OPEN_SHELL` + `SHELL_BASED_SURFACE_MODEL` + `MANIFOLD_SURFACE_SHAPE_REPRESENTATION`
//! - `VERTEX_LOOP`
//! - `GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION` + `GEOMETRIC_CURVE_SET`

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::PathBuf;

use cadio_exchange::{read_assembly_with_report, read_step, read_step_with_report};
use cadio_kernel::{mass, validate};
use cadio_model::BodyKind;

fn write_temp_step(name: &str, content: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-p1-topo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(name);
    std::fs::write(&path, content).expect("write step");
    path
}

fn box_shell_entities(base: u64, min: [f64; 3], max: [f64; 3]) -> (u64, String) {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    // 8 vertices: base+1 .. base+8
    let pts = [
        (x0, y0, z0),
        (x1, y0, z0),
        (x1, y1, z0),
        (x0, y1, z0),
        (x0, y0, z1),
        (x1, y0, z1),
        (x1, y1, z1),
        (x0, y1, z1),
    ];
    let mut s = String::new();
    for (i, (x, y, z)) in pts.iter().enumerate() {
        let p = base + 1 + i as u64;
        let v = base + 10 + i as u64;
        s.push_str(&format!("#{p}=CARTESIAN_POINT('',({x},{y},{z}));\n"));
        s.push_str(&format!("#{v}=VERTEX_POINT('',#{p});\n"));
    }
    // 12 edges: base+20 .. base+31
    let edge_defs = [
        (0, 1, (1., 0., 0.)),
        (1, 2, (0., 1., 0.)),
        (2, 3, (-1., 0., 0.)),
        (3, 0, (0., -1., 0.)),
        (4, 5, (1., 0., 0.)),
        (5, 6, (0., 1., 0.)),
        (6, 7, (-1., 0., 0.)),
        (7, 4, (0., -1., 0.)),
        (0, 4, (0., 0., 1.)),
        (1, 5, (0., 0., 1.)),
        (2, 6, (0., 0., 1.)),
        (3, 7, (0., 0., 1.)),
    ];
    for (i, (a, b, (dx, dy, dz))) in edge_defs.iter().enumerate() {
        let e = base + 20 + i as u64;
        let lp = base + 40 + i as u64;
        let ld = base + 60 + i as u64;
        let lv = base + 80 + i as u64;
        let lc = base + 100 + i as u64;
        let (px, py, pz) = pts[*a];
        s.push_str(&format!("#{lp}=CARTESIAN_POINT('',({px},{py},{pz}));\n"));
        s.push_str(&format!("#{ld}=DIRECTION('',({dx},{dy},{dz}));\n"));
        s.push_str(&format!("#{lv}=VECTOR('',#{ld},1.0);\n"));
        s.push_str(&format!("#{lc}=LINE('',#{lp},#{lv});\n"));
        s.push_str(&format!(
            "#{e}=EDGE_CURVE('',#{},#{},#{lc},.T.);\n",
            base + 10 + *a as u64,
            base + 10 + *b as u64
        ));
    }
    // 6 faces: base+120 .. base+125
    type BoxFaceDef = ([(usize, bool); 4], (f64, f64, f64), (f64, f64, f64), usize);
    let face_defs: [BoxFaceDef; 6] = [
        // bottom z=z0, outward normal -Z
        (
            [(0, false), (3, false), (2, false), (1, false)],
            (0., 0., -1.),
            (1., 0., 0.),
            0,
        ),
        // top z=z1, outward normal +Z
        (
            [(4, true), (5, true), (6, true), (7, true)],
            (0., 0., 1.),
            (1., 0., 0.),
            4,
        ),
        // front y=y0, outward normal -Y
        (
            [(0, true), (9, true), (4, false), (8, false)],
            (0., -1., 0.),
            (1., 0., 0.),
            0,
        ),
        // back y=y1, outward normal +Y
        (
            [(2, true), (11, true), (6, false), (10, false)],
            (0., 1., 0.),
            (-1., 0., 0.),
            2,
        ),
        // left x=x0, outward normal -X
        (
            [(3, true), (8, true), (7, false), (11, false)],
            (-1., 0., 0.),
            (0., -1., 0.),
            3,
        ),
        // right x=x1, outward normal +X
        (
            [(1, true), (10, true), (5, false), (9, false)],
            (1., 0., 0.),
            (0., 1., 0.),
            1,
        ),
    ];
    let mut face_refs = Vec::new();
    for (fi, (oes, (nx, ny, nz), (rx, ry, rz), origin_idx)) in face_defs.iter().enumerate() {
        let mut oe_refs = Vec::new();
        for (oi, (edge_idx, sense)) in oes.iter().enumerate() {
            let oe = base + 120 + fi as u64 * 10 + oi as u64;
            let flag = if *sense { ".T." } else { ".F." };
            s.push_str(&format!(
                "#{oe}=ORIENTED_EDGE('',*,*,#{},{flag});\n",
                base + 20 + *edge_idx as u64
            ));
            oe_refs.push(format!("#{oe}"));
        }
        let lp = base + 200 + fi as u64;
        let bnd = base + 210 + fi as u64;
        let sp = base + 220 + fi as u64;
        let sd = base + 230 + fi as u64;
        let sr = base + 240 + fi as u64;
        let ax = base + 250 + fi as u64;
        let pl = base + 260 + fi as u64;
        let fc = base + 270 + fi as u64;
        let (ox, oy, oz) = pts[*origin_idx];
        s.push_str(&format!("#{lp}=EDGE_LOOP('',({}));\n", oe_refs.join(",")));
        s.push_str(&format!("#{bnd}=FACE_OUTER_BOUND('',#{lp},.T.);\n"));
        s.push_str(&format!("#{sp}=CARTESIAN_POINT('',({ox},{oy},{oz}));\n"));
        s.push_str(&format!("#{sd}=DIRECTION('',({nx},{ny},{nz}));\n"));
        s.push_str(&format!("#{sr}=DIRECTION('',({rx},{ry},{rz}));\n"));
        s.push_str(&format!(
            "#{ax}=AXIS2_PLACEMENT_3D('',#{sp},#{sd},#{sr});\n"
        ));
        s.push_str(&format!("#{pl}=PLANE('',#{ax});\n"));
        s.push_str(&format!("#{fc}=ADVANCED_FACE('',(#{bnd}),#{pl},.T.);\n"));
        face_refs.push(format!("#{fc}"));
    }
    let shell_id = base + 300;
    s.push_str(&format!(
        "#{shell_id}=CLOSED_SHELL('',({}));\n",
        face_refs.join(",")
    ));
    (shell_id, s)
}

#[test]
fn two_solids_in_one_product_survive_standalone_and_assembly_transfer() {
    use cadio_exchange::step::{StepExportAssembly, StepPartSpec, write_step_assembly};
    use cadio_model::{OccurrencePlacement, Unit};
    let (a, first) = box_shell_entities(1000, [0., 0., 0.], [2., 3., 4.]);
    let (b, second) = box_shell_entities(2000, [10., 0., 0.], [11., 2., 3.]);
    let geometry = format!(
        "{first}{second}#3000=MANIFOLD_SOLID_BREP('',#{a});\n#3001=MANIFOLD_SOLID_BREP('',#{b});\n"
    );
    let standalone = format!(
        "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n{geometry}ENDSEC;\nEND-ISO-10303-21;\n"
    );
    let (body, _) = read_step(&write_temp_step("two_solids.step", &standalone)).unwrap();
    let check = |body: &cadio_model::Body| {
        assert_eq!(body.shells.len(), 2);
        assert_eq!(body.face_count(), 12);
        assert!((mass::volume(body) - 30.).abs() < 1e-8);
    };
    check(&body);
    let original = include_str!("../../../fixtures/exchange/assembly-two-plates.step");
    let source = original
        .replace("#153,#312", "#3000,#3001,#312")
        .replace("ENDSEC;\nEND-ISO", &format!("{geometry}ENDSEC;\nEND-ISO"));
    let asm = read_assembly_with_report(&write_temp_step("two_solids_per_instance.step", &source))
        .unwrap()
        .0;
    for instance in asm.instances {
        check(&instance.body);
    }
    let path = write_temp_step("generated_two_solid_assembly.step", "");
    write_step_assembly(
        &path,
        &StepExportAssembly {
            name: "kit".into(),
            unit: Unit::Millimetre,
            parts: vec![StepPartSpec {
                name: "pair".into(),
                body,
                color_rgb: Some([1., 0., 0.]),
                placements: vec![OccurrencePlacement::at_origin()],
            }],
        },
    )
    .unwrap();
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        let verified = std::process::Command::new(reader)
            .arg(&path)
            .args(["12", "30", "1", "1.5", "2", "10.5", "1", "1.5"])
            .status()
            .expect("run independent STEP reader for both solids");
        assert!(
            verified.success(),
            "the assembly product must transfer both solids at their stated centers"
        );
    }
    let output = std::fs::read_to_string(&path).unwrap();
    assert_eq!(output.matches("STYLED_ITEM(").count(), 2);
    check(&read_assembly_with_report(&path).unwrap().0.instances[0].body);
}

fn plate_with_sibling_solids() -> String {
    // The part is placed twice. One solid is a 2000 mm³ plate and one a 6 mm³ block.
    let (shell, block) = box_shell_entities(1000, [14., 0., 0.], [15., 2., 3.]);
    include_str!("../../../fixtures/exchange/assembly-two-plates.step").replace(
        "#347=ADVANCED_BREP_SHAPE_REPRESENTATION('plate',(#153,#312),#349);",
        &format!(
            "{block}#3000=MANIFOLD_SOLID_BREP('',#{shell});
#347=SHAPE_REPRESENTATION('plate',(#312),#349);
#3001=ADVANCED_BREP_SHAPE_REPRESENTATION('a',(#153),#349);
#3002=ADVANCED_BREP_SHAPE_REPRESENTATION('b',(#3000),#349);
#3003=SHAPE_REPRESENTATION_RELATIONSHIP('','',#347,#3001);
#3004=SHAPE_REPRESENTATION_RELATIONSHIP('','',#3002,#347);"
        ),
    )
}

#[test]
fn all_sibling_solids_belong_to_each_occurrence_independent_of_link_order() {
    let text = plate_with_sibling_solids();
    for source in [
        text.replace("#3003=", "#3005="),
        text.replace("(#3000),#349", "(#153,#3000),#349"),
        text.replace(
            "SHAPE_REPRESENTATION_RELATIONSHIP('','',#3002,#347)",
            "SHAPE_DEFINITION_REPRESENTATION(#346,#3002)",
        ),
        text,
    ] {
        let assembly = cadio_exchange::step::parse_assembly(&source).expect("two solids");
        assert_eq!(assembly.instances.len(), 2);
        for instance in assembly.instances {
            assert_eq!(instance.body.shells.len(), 2);
            assert_eq!(instance.body.face_count(), 12);
            assert!((mass::volume(&instance.body) - 2006.).abs() < 1e-8);
        }
    }
}

#[test]
fn products_sharing_one_representation_keep_distinct_siblings() {
    let text = plate_with_sibling_solids()
        .replace("'plate two','',#327,#323", "'plate two','',#327,#403")
        .replace(
            "#348=SHAPE_DEFINITION_REPRESENTATION",
            "#401=PRODUCT('other','other','',(#321));
#402=PRODUCT_DEFINITION_FORMATION('','',#401);
#403=PRODUCT_DEFINITION('design','',#402,#324);
#404=PRODUCT_DEFINITION_SHAPE('','',#403);
#405=SHAPE_DEFINITION_REPRESENTATION(#404,#347);
#348=SHAPE_DEFINITION_REPRESENTATION",
        );
    // Share the placement representation and bind the block to one product,
    // or share only the plate detail between two distinct representations.
    let shared_root = text.replace(
        "SHAPE_REPRESENTATION_RELATIONSHIP('','',#3002,#347)",
        "SHAPE_DEFINITION_REPRESENTATION(#346,#3002)",
    );
    let shared_detail = text
        .replace(
            "#405=SHAPE_DEFINITION_REPRESENTATION(#404,#347);",
            "#405=SHAPE_DEFINITION_REPRESENTATION(#404,#406);
#406=SHAPE_REPRESENTATION('other',(#312),#349);
#407=SHAPE_REPRESENTATION_RELATIONSHIP('','',#406,#3001);",
        )
        .replace("'2','',#334,#347", "'2','',#334,#406");
    // The plate carries its private block itself. The other product binds
    // the shared plate detail directly, so it must not inherit that block.
    let bound_detail = text
        .replace("#404,#347", "#404,#3001")
        .replace("'2','',#334,#347", "'2','',#334,#3001")
        .replace("(#153),#349", "(#153,#312),#349")
        .replace("(#312),#349", "(#312,#3000),#349");
    // With two directly bound B-Reps the association alone makes neither
    // product the other's detail.
    let peers = bound_detail.replace("#347=SHAPE_", "#347=ADVANCED_BREP_SHAPE_");
    for (source, plate_volume) in [
        (shared_root, 2006.),
        (shared_detail, 2006.),
        (bound_detail.replace("#347,#3001", "#3001,#347"), 2006.),
        (bound_detail, 2006.),
        (peers, 6.),
    ] {
        let assembly = cadio_exchange::step::parse_assembly(&source).expect("two products");
        assert_eq!(assembly.instances.len(), 2);
        for part in assembly.instances {
            let expected = if part.name == "other" {
                2000.
            } else {
                plate_volume
            };
            assert!(
                (mass::volume(&part.body) - expected).abs() < 1e-8,
                "{}",
                part.name
            );
        }
    }
}

#[test]
fn missing_or_incompatible_siblings_cannot_leave_a_partial_assembly() {
    let text = plate_with_sibling_solids();
    for source in [
        text.replace("(#3000),#349", "(#9999),#349"),
        text.replace("#3002,#347", "#9999,#347"),
        // Linking to the plate detail alone leaves the block without a product.
        text.replace("#3002,#347", "#3002,#3001"),
        // The two solids still exist, but this leaf no longer references them.
        text.lines()
            .filter(|line| !line.contains("=SHAPE_REPRESENTATION_RELATIONSHIP("))
            .collect::<Vec<_>>()
            .join("\n"),
        text.replace(
            "(#3000),#349);",
            "(#3000),#3005);
#3005=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#3006,#351,#352))REPRESENTATION_CONTEXT('',''));
#3006=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.CENTI.,.METRE.));",
        ),
    ] {
        assert!(cadio_exchange::step::parse_assembly_with_report(&source).is_err());
    }
}

#[test]
fn unsupported_faceted_solid_must_not_disappear_beside_an_advanced_solid() {
    let (shell, block) = box_shell_entities(1000, [0., 0., 0.], [2., 3., 4.]);
    let text = format!(
        "ISO-10303-21;
HEADER;
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
{block}
#2=MANIFOLD_SOLID_BREP('',#{shell});
#3=FACETED_BREP('',#4);
#4=CLOSED_SHELL('',(#5,#6,#7,#8));
#5=FACE('',(#11));
#6=FACE('',(#12));
#7=FACE('',(#13));
#8=FACE('',(#14));
#11=FACE_OUTER_BOUND('',#21,.T.);
#12=FACE_OUTER_BOUND('',#22,.T.);
#13=FACE_OUTER_BOUND('',#23,.T.);
#14=FACE_OUTER_BOUND('',#24,.T.);
#21=POLY_LOOP('',(#31,#33,#32));
#22=POLY_LOOP('',(#31,#32,#34));
#23=POLY_LOOP('',(#31,#34,#33));
#24=POLY_LOOP('',(#32,#33,#34));
#31=CARTESIAN_POINT('',(10.,0.,0.));
#32=CARTESIAN_POINT('',(11.,0.,0.));
#33=CARTESIAN_POINT('',(10.,1.,0.));
#34=CARTESIAN_POINT('',(10.,0.,1.));
ENDSEC;
END-ISO-10303-21;"
    );
    let mixed = write_temp_step("mixed_breps.step", &text);
    for error in [
        read_step(&mixed).err(),
        read_step_with_report(&mixed).err(),
        read_assembly_with_report(&mixed).err(),
    ] {
        assert!(
            matches!(error, Some(cadio_exchange::StepError::Unknown { ref entity }) if entity == "FACETED_BREP"),
            "unexpected import result {error:?}"
        );
    }

    // Without the second solid, its unreferenced polygon records are ancillary.
    let standalone = text.replace("#3=FACETED_BREP('',#4);", "");
    let (body, _) =
        read_step(&write_temp_step("unused_polygons.step", &standalone)).expect("block");
    assert_eq!(body.shells.len(), 1);
    assert!((mass::volume(&body) - 24.).abs() < 1e-9);
}

#[test]
fn brep_with_voids_and_oriented_closed_shell_computes_outer_minus_void_volume() {
    let (outer_shell, outer_txt) = box_shell_entities(100, [0., 0., 0.], [10., 10., 10.]);
    let (void_shell, void_txt) = box_shell_entities(500, [4., 4., 4.], [6., 6., 6.]);
    let step = format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
         {outer_txt}{void_txt}\
         #900=ORIENTED_CLOSED_SHELL('',*,#{void_shell},.F.);\n\
         #901=BREP_WITH_VOIDS('',#{outer_shell},(#900));\n\
         ENDSEC;\nEND-ISO-10303-21;\n"
    );
    let path = write_temp_step("brep_with_voids.step", &step);

    let (body, _unit) = read_step(&path).expect("BREP_WITH_VOIDS reads as valid solid");
    assert_eq!(body.kind, BodyKind::Solid);
    assert_eq!(body.shells.len(), 2);
    validate::validate(&body).expect("multi-shell solid validates");
    let vol = mass::volume(&body);
    assert!(
        (vol - 992.0).abs() < 1e-6,
        "expected outer (1000) minus void (8) = 992, got {vol}"
    );

    let (rep_body, report) = read_step_with_report(&path).expect("with report");
    assert_eq!(rep_body.kind, BodyKind::Solid);
    assert!(report.diagnostic.closed, "cavity solid should be closed");
    // Reordering shells cannot change which region is empty.
    use cadio_exchange::{
        StepError, StepExportAssembly, StepPartSpec, write_step, write_step_assembly,
    };
    use cadio_model::{OccurrencePlacement, Unit};
    let output = path.with_file_name("void-output.step");
    let mut body = body;
    body.shells.reverse();
    write_step(&output, &body, Unit::Millimetre).unwrap();
    let restored = read_step(&output).unwrap().0;
    assert!((mass::volume(&restored) - 992.).abs() < 1e-6);
    // Without the owner an inward shell must never turn into positive material.
    for shell in &mut body.shells {
        shell.boundary = None;
    }
    std::fs::remove_file(&output).unwrap();
    let refused = write_step(&output, &body, Unit::Millimetre);
    assert!(
        matches!(refused, Err(StepError::Unsupported(e)) if e.contains("BREP_WITH_VOIDS")),
        "a standalone unowned cavity must refuse"
    );
    assert!(!output.exists());
    std::fs::write(&output, "keep existing file").unwrap();
    let assembly = StepExportAssembly {
        name: "kit".into(),
        unit: Unit::Millimetre,
        parts: vec![StepPartSpec {
            name: "hollow box".into(),
            body,
            color_rgb: None,
            placements: vec![OccurrencePlacement::at_origin()],
        }],
    };
    let refused = write_step_assembly(&output, &assembly);
    assert!(
        matches!(refused, Err(StepError::Unsupported(e)) if e.contains("BREP_WITH_VOIDS")),
        "an unowned assembly cavity must refuse"
    );
    assert_eq!(
        std::fs::read_to_string(&output).unwrap(),
        "keep existing file"
    );
    std::fs::remove_file(output).unwrap();

    let _ = std::fs::remove_file(&path);
}

#[test]
fn open_shell_surface_model_reads_as_sheet_with_report_and_refuses_strict_read_step() {
    let step = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=CARTESIAN_POINT('',(0.,0.,0.));
#3=DIRECTION('',(0.,0.,1.));
#4=DIRECTION('',(1.,0.,0.));
#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);
#6=PLANE('',#5);
#10=CARTESIAN_POINT('',(0.,0.,0.));
#11=CARTESIAN_POINT('',(10.,0.,0.));
#12=CARTESIAN_POINT('',(10.,10.,0.));
#13=CARTESIAN_POINT('',(0.,10.,0.));
#14=VERTEX_POINT('',#10);
#15=VERTEX_POINT('',#11);
#16=VERTEX_POINT('',#12);
#17=VERTEX_POINT('',#13);
#20=DIRECTION('',(1.,0.,0.));
#21=DIRECTION('',(0.,1.,0.));
#22=DIRECTION('',(-1.,0.,0.));
#23=DIRECTION('',(0.,-1.,0.));
#24=VECTOR('',#20,1.);
#25=VECTOR('',#21,1.);
#26=VECTOR('',#22,1.);
#27=VECTOR('',#23,1.);
#30=LINE('',#10,#24);
#31=LINE('',#11,#25);
#32=LINE('',#12,#26);
#33=LINE('',#13,#27);
#40=EDGE_CURVE('',#14,#15,#30,.T.);
#41=EDGE_CURVE('',#15,#16,#31,.T.);
#42=EDGE_CURVE('',#16,#17,#32,.T.);
#43=EDGE_CURVE('',#17,#14,#33,.T.);
#50=ORIENTED_EDGE('',*,*,#40,.T.);
#51=ORIENTED_EDGE('',*,*,#41,.T.);
#52=ORIENTED_EDGE('',*,*,#42,.T.);
#53=ORIENTED_EDGE('',*,*,#43,.T.);
#60=EDGE_LOOP('',(#50,#51,#52,#53));
#61=FACE_OUTER_BOUND('',#60,.T.);
#62=ADVANCED_FACE('',(#61),#6,.T.);
#63=OPEN_SHELL('',(#62));
#64=SHELL_BASED_SURFACE_MODEL('',(#63));
#65=MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',(#5,#64),#70);
#70=GEOMETRIC_REPRESENTATION_CONTEXT(3);
ENDSEC;
END-ISO-10303-21;
";
    let path = write_temp_step("open_shell.step", step);

    assert!(
        read_step(&path).is_err(),
        "strict read_step must refuse non-solid surface model"
    );

    let (body, report) = read_step_with_report(&path).expect("read_step_with_report");
    assert_eq!(body.kind, BodyKind::Sheet);
    assert_eq!(report.diagnostic.open_edges, 4);
    assert!(!report.diagnostic.closed);
    validate::validate(&body).expect("sheet validates");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn vertex_loop_pole_is_handled_cleanly() {
    // A sphere face with only a VERTEX_LOOP (a closed spherical topology some STEP exporters emit)
    let step_sphere = include_str!("../../../fixtures/exchange/vertex-loop-sphere.step");
    let path = write_temp_step("vertex_loop_sphere.step", step_sphere);
    let (body, report) = read_step_with_report(&path).expect("read_step_with_report");
    assert_eq!(body.shells.len(), 1);
    assert_eq!(body.shells[0].faces.len(), 1);
    assert!(
        report
            .diagnostic
            .warnings
            .iter()
            .any(|w| w.contains("VERTEX_LOOP")),
        "expected VERTEX_LOOP warning, got {:?}",
        report.diagnostic.warnings
    );
    let expected = 4. * std::f64::consts::PI * 5_f64.powi(3) / 3.;
    assert!((mass::volume(&body) - expected).abs() < 1e-8);
    assert!((mass::area(&body) - 100. * std::f64::consts::PI).abs() < 1e-8);
    let output = path.with_file_name("sphere-transfer.step");
    cadio_exchange::write_step(&output, &body, cadio_model::Unit::Millimetre).unwrap();
    let (again, report) = read_step_with_report(&output).unwrap();
    assert_eq!(again.kind, BodyKind::Solid);
    assert!(report.diagnostic.closed);
    assert_eq!(again.edges.len(), body.edges.len());
    assert!((mass::volume(&again) - expected).abs() < 1e-8);
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        assert!(
            std::process::Command::new(reader)
                .arg(&output)
                .arg("1")
                .arg(expected.to_string())
                .status()
                .unwrap()
                .success()
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn geometric_curve_set_reads_as_wire_with_report_and_refuses_strict_read_step() {
    let step = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=CARTESIAN_POINT('',(0.,0.,0.));
#3=DIRECTION('',(0.,0.,1.));
#4=DIRECTION('',(1.,0.,0.));
#5=AXIS2_PLACEMENT_3D('',#2,#3,#4);
#10=CARTESIAN_POINT('',(0.,0.,0.));
#11=DIRECTION('',(1.,0.,0.));
#12=VECTOR('',#11,1.);
#13=LINE('',#10,#12);
#14=CARTESIAN_POINT('',(10.,0.,0.));
#15=TRIMMED_CURVE('',#13,(#10,PARAMETER_VALUE(0.)),(#14,PARAMETER_VALUE(10.)),.T.,.PARAMETER.);
#20=CIRCLE('',#5,5.);
#21=CARTESIAN_POINT('',(5.,0.,0.));
#22=CARTESIAN_POINT('',(0.,5.,0.));
#23=TRIMMED_CURVE('',#20,(#21,PARAMETER_VALUE(0.)),(#22,PARAMETER_VALUE(1.570796326795)),.T.,.PARAMETER.);
#24=TRIMMED_CURVE('',#20,(#21,PARAMETER_VALUE(0.)),(#22,PARAMETER_VALUE(1.570796326795)),.F.,.PARAMETER.);
#30=GEOMETRIC_CURVE_SET('',(#15,#23,#24));
#31=GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION('',(#5,#30),#40);
#40=GEOMETRIC_REPRESENTATION_CONTEXT(3);
ENDSEC;
END-ISO-10303-21;
";
    let path = write_temp_step("wireframe.step", step);

    assert!(
        read_step(&path).is_err(),
        "strict read_step must refuse wireframe"
    );

    let (body, _report) = read_step_with_report(&path).expect("read_step_with_report");
    assert_eq!(body.kind, BodyKind::Wire);
    assert_eq!(body.edges.len(), 3);
    validate::validate(&body).expect("wire validates");
    // Verify TRIMMED_CURVE Circle with sense == .F. keeps edge.vertices[0] at t=0 and [1] at t=1.
    for edge in &body.edges {
        let curve = body.curve(edge.curve).expect("curve");
        let v0 = body.vertex(edge.vertices[0]).expect("v0");
        let v1 = body.vertex(edge.vertices[1]).expect("v1");
        assert!(curve.point_at(0.0).distance(v0.point) < 1e-6);
        assert!(curve.point_at(1.0).distance(v1.point) < 1e-6);
    }

    let _ = std::fs::remove_file(&path);
}

#[test]
fn assembly_supports_surface_model_and_wire_parts() {
    let step = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=APPLICATION_CONTEXT('core');
#3=PRODUCT_CONTEXT('',#2,'mechanical');
#4=PRODUCT('asm','asm','',(#3));
#5=PRODUCT_DEFINITION_FORMATION('','',#4);
#6=PRODUCT_DEFINITION_CONTEXT('part',#2,'design');
#7=PRODUCT_DEFINITION('design','',#5,#6);
#8=PRODUCT('sheet','sheet','',(#3));
#9=PRODUCT_DEFINITION_FORMATION('','',#8);
#10=PRODUCT_DEFINITION('design','',#9,#6);
#11=PRODUCT_DEFINITION_SHAPE('','',#10);
#12=SHAPE_DEFINITION_REPRESENTATION(#11,#13);
#13=MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',(#20,#30),#99);
#20=AXIS2_PLACEMENT_3D('',#21,#22,#23);
#21=CARTESIAN_POINT('',(0.,0.,0.));
#22=DIRECTION('',(0.,0.,1.));
#23=DIRECTION('',(1.,0.,0.));
#24=PLANE('',#20);
#25=CARTESIAN_POINT('',(0.,0.,0.));
#26=CARTESIAN_POINT('',(10.,0.,0.));
#27=CARTESIAN_POINT('',(10.,10.,0.));
#28=CARTESIAN_POINT('',(0.,10.,0.));
#40=VERTEX_POINT('',#25);
#41=VERTEX_POINT('',#26);
#42=VERTEX_POINT('',#27);
#43=VERTEX_POINT('',#28);
#44=DIRECTION('',(1.,0.,0.));
#45=DIRECTION('',(0.,1.,0.));
#46=DIRECTION('',(-1.,0.,0.));
#47=DIRECTION('',(0.,-1.,0.));
#48=VECTOR('',#44,1.);
#49=VECTOR('',#45,1.);
#50=VECTOR('',#46,1.);
#51=VECTOR('',#47,1.);
#52=LINE('',#25,#48);
#53=LINE('',#26,#49);
#54=LINE('',#27,#50);
#55=LINE('',#28,#51);
#56=EDGE_CURVE('',#40,#41,#52,.T.);
#57=EDGE_CURVE('',#41,#42,#53,.T.);
#58=EDGE_CURVE('',#42,#43,#54,.T.);
#59=EDGE_CURVE('',#43,#40,#55,.T.);
#60=ORIENTED_EDGE('',*,*,#56,.T.);
#61=ORIENTED_EDGE('',*,*,#57,.T.);
#62=ORIENTED_EDGE('',*,*,#58,.T.);
#63=ORIENTED_EDGE('',*,*,#59,.T.);
#64=EDGE_LOOP('',(#60,#61,#62,#63));
#65=FACE_OUTER_BOUND('',#64,.T.);
#66=ADVANCED_FACE('',(#65),#24,.T.);
#67=OPEN_SHELL('',(#66));
#30=SHELL_BASED_SURFACE_MODEL('',(#67));
#70=NEXT_ASSEMBLY_USAGE_OCCURRENCE('NAUO1','','',#7,#10,$);
#71=PRODUCT_DEFINITION_SHAPE('','',#70);
#72=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#73,#71);
#73=(REPRESENTATION_RELATIONSHIP('','',#13,#75)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#74)SHAPE_REPRESENTATION_RELATIONSHIP());
#74=ITEM_DEFINED_TRANSFORMATION('','',#20,#20);
#75=SHAPE_REPRESENTATION('',(#20),#99);
#76=PRODUCT_DEFINITION_SHAPE('','',#7);
#77=SHAPE_DEFINITION_REPRESENTATION(#76,#75);
#80=PRODUCT('wire','wire','',(#3));
#81=PRODUCT_DEFINITION_FORMATION('','',#80);
#82=PRODUCT_DEFINITION('design','',#81,#6);
#83=PRODUCT_DEFINITION_SHAPE('','',#82);
#84=SHAPE_DEFINITION_REPRESENTATION(#83,#85);
#85=GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION('',(#20,#88),#99);
#86=CARTESIAN_POINT('',(0.,0.,5.));
#87=TRIMMED_CURVE('',#52,(#25,PARAMETER_VALUE(0.)),(#26,PARAMETER_VALUE(10.)),.T.,.PARAMETER.);
#88=GEOMETRIC_CURVE_SET('',(#87));
#89=NEXT_ASSEMBLY_USAGE_OCCURRENCE('NAUO2','','',#7,#82,$);
#90=PRODUCT_DEFINITION_SHAPE('','',#89);
#91=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#92,#90);
#92=(REPRESENTATION_RELATIONSHIP('','',#85,#75)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#93)SHAPE_REPRESENTATION_RELATIONSHIP());
#93=ITEM_DEFINED_TRANSFORMATION('','',#20,#20);
#99=GEOMETRIC_REPRESENTATION_CONTEXT(3);
ENDSEC;
END-ISO-10303-21;
";
    let path = write_temp_step("asm_sheet_wire.step", step);
    let (asm, _report) = read_assembly_with_report(&path).expect("read_assembly_with_report");
    assert_eq!(asm.instances.len(), 2);
    assert_eq!(asm.instances[0].body.kind, BodyKind::Sheet);
    assert_eq!(asm.instances[1].body.kind, BodyKind::Wire);
    assert_eq!(asm.instances[1].body.edges.len(), 1);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn degree_unit_conical_surface_and_cone_with_vertex_loop_validate() {
    // Closed cone: base planar disk + conical lateral face with EDGE_LOOP + VERTEX_LOOP pole,
    // using CONVERSION_BASED_UNIT('DEGREE', ...) for the cone's 45-degree semi-angle.
    let step = "\
ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''),'2;1');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#2=(CONVERSION_BASED_UNIT('DEGREE',#3)NAMED_UNIT(#4)PLANE_ANGLE_UNIT());
#3=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.017453292519943295),#5);
#4=DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.);
#5=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#10=CARTESIAN_POINT('',(0.,0.,0.));
#11=DIRECTION('',(0.,0.,1.));
#12=DIRECTION('',(1.,0.,0.));
#13=AXIS2_PLACEMENT_3D('',#10,#11,#12);
#14=PLANE('',#13);
#15=CONICAL_SURFACE('',#13,5.,45.);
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
    let path = write_temp_step("cone_degree_vertex_loop.step", step);
    let (body, _unit) = read_step(&path).expect("cone with DEGREE unit and VERTEX_LOOP reads");
    assert_eq!(body.kind, BodyKind::Solid);
    validate::validate(&body).expect("closed cone validates");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn shelling_records_which_material_each_cavity_removes() {
    use cadio_exchange::write_step;
    use cadio_kernel::{
        Limit, capability::BooleanOperation, extrude, fuse::general_fuse, shell::shell,
    };
    use cadio_model::{Profile, SolidBoundary, Tolerance, Unit, commands::ShellParams};

    let tol = Tolerance::default();
    let stock = |profile| extrude(&profile, Limit::offset(5.), Limit::offset(5.), tol).unwrap();
    let box_ = stock(Profile::rectangle(10., 10.));
    let rod = stock(Profile::circle(3.)).translated([20., 0., 0.]);
    let pair = general_fuse(&box_, &rod, BooleanOperation::Union, tol)
        .unwrap()
        .body;
    let params = ShellParams::new("stock", 1., Some("none".into()));
    let mut hollow = shell(&pair, &params, tol).unwrap();
    validate::validate(&hollow).unwrap();
    assert_eq!(hollow.shells.len(), 4);
    hollow.shells.reverse();
    let output = write_temp_step("generated-void.step", "");
    write_step(&output, &hollow, Unit::Millimetre).unwrap();
    let text = std::fs::read_to_string(&output).unwrap();
    assert_eq!(text.matches("BREP_WITH_VOIDS(").count(), 2);
    let restored = read_step(&output).unwrap().0;
    std::fs::remove_file(output).unwrap();
    validate::validate(&restored).unwrap();
    let expected = 1000. - 512. + std::f64::consts::PI * (90. - 32.);
    assert!((mass::volume(&restored) - expected).abs() < 1e-6);
    for outer in &restored.shells {
        if let Some(SolidBoundary::Outer(id)) = outer.boundary {
            let cavity = restored
                .shells
                .iter()
                .find(|s| s.boundary == Some(SolidBoundary::Void(id)))
                .unwrap();
            assert_eq!(
                outer.faces.len(),
                cavity.faces.len(),
                "a cylinder cannot own the box cavity"
            );
        }
    }
    assert!(
        shell(&restored, &params, tol).is_err(),
        "an existing void is not independent stock"
    );
}

#[test]
fn edge_blends_preserve_the_owner_of_an_enclosed_cut_through_step() {
    use cadio_exchange::write_step;
    use cadio_kernel::{
        Limit,
        blend::{BlendResult, RadiusLaw, chamfer_edges, fillet_edges, fillet_edges_variable},
        capability::BooleanOperation::Removal,
        classify::{PointLocation, classify_point},
        extrude,
        fuse::general_fuse,
    };
    use cadio_model::{Body, Point3, Profile, SolidBoundary, Tolerance, TopologyChange, Unit};

    let tol = Tolerance::default();
    let stock =
        |profile, z| extrude(&profile, Limit::offset(z), Limit::offset(z), tol).expect("solid");
    let block = stock(Profile::rectangle(10., 10.), 5.);
    let tool = stock(Profile::circle(0.15), 2.).translated([4.3, 4.3, -2.]);
    let mut hollow = general_fuse(&block, &tool, Removal, tol)
        .expect("enclosed cut")
        .body;
    hollow.shells.reverse();
    let edge_at = |stock: &Body, p: Point3| {
        stock
            .edges
            .iter()
            .find(|e| stock.curves[e.curve.0].point_at(0.5).distance(p) < tol.linear())
            .expect("outer edge")
            .id
    };
    let x = edge_at(&hollow, Point3::new(0., 5., 5.));
    let z = edge_at(&hollow, Point3::new(5., 5., 0.));
    let law = RadiusLaw::Table(vec![(0., 1.), (0.5, 2.), (1., 1.)]);
    let rounded =
        fillet_edges_variable(&hollow, &[x, z], law.clone(), tol).expect("variable fillet");
    // The cavity must stay on the material side even when its centre
    // still clears the cut or the entire shell disappears beyond it.
    let diagonal = std::f64::consts::SQRT_2;
    let bevel_limit = 1.4 - diagonal * 0.15;
    let roll_limit = (0.7 * diagonal - 0.15) / (diagonal - 1.);
    assert!(chamfer_edges(&hollow, &[z], 1.18, tol).is_ok());
    for d in [bevel_limit, 1.19, 1.4, 1.7] {
        assert!(chamfer_edges(&hollow, &[z], d, tol).is_err(), "d={d}");
    }
    assert!(fillet_edges(&hollow, &[z], roll_limit - 0.01, tol).is_ok());
    for r in [roll_limit, roll_limit + 0.01, 2.4] {
        assert!(fillet_edges(&hollow, &[z], r, tol).is_err(), "R={r}");
    }
    let beveled = chamfer_edges(&hollow, &[z], 0.25, tol).expect("chamfer");
    let boundaries = |body: &Body| body.shells.iter().map(|s| s.boundary).collect::<Vec<_>>();
    let transfer = |name, edit: BlendResult| {
        assert_eq!(boundaries(&edit.body), boundaries(&hollow));
        for shell in &hollow.shells {
            if let Some(SolidBoundary::Outer(id)) = shell.boundary {
                assert!(
                    !edit
                        .journal
                        .changes()
                        .contains(&TopologyChange::Created { id })
                );
            }
        }
        let path = write_temp_step(name, "");
        write_step(&path, &edit.body, Unit::Millimetre).expect("export edited cavity");
        let (restored, report) = read_step_with_report(&path).expect("reopen edited cavity");
        std::fs::remove_file(path).expect("cleanup");
        assert!(report.diagnostic.closed);
        validate::validate(&restored).expect("valid edited solid");
        let [a, b] = restored.shells.as_slice() else {
            panic!("expected one exterior and one cavity")
        };
        assert!(matches!(
            (a.boundary, b.boundary),
            (Some(SolidBoundary::Outer(owner)), Some(SolidBoundary::Void(inner)))
            | (Some(SolidBoundary::Void(inner)), Some(SolidBoundary::Outer(owner))) if owner == inner
        ));
        assert_eq!(
            classify_point(&restored, Point3::new(4.3, 4.3, -2.), tol),
            Ok(PointLocation::Outside)
        );
        assert_eq!(
            classify_point(&restored, Point3::new(0., 0., 0.), tol),
            Ok(PointLocation::Inside)
        );
        restored
    };
    transfer("miter.step", rounded);
    let back = transfer("bevel.step", beveled);
    let expected = 1000. - 4. * std::f64::consts::PI * 0.15_f64.powi(2) - 5. * 0.25_f64.powi(2);
    assert!((mass::try_volume(&back).expect("chamfered volume") - expected).abs() < 1e-7);
    // A pointed revolution has no edge at its tip. The circular base
    // clears the blend while the tip at (4.9, 4.3, -2) crosses it.
    use cadio_kernel::revolve::{plane_for, revolve, ring_profile};
    use cadio_model::Axis;
    let cone = revolve(
        &ring_profile(0., 0.15, 0., 1.6),
        plane_for(Axis::X),
        Axis::X,
        tol,
    )
    .unwrap()
    .translated([3.3, 4.3, -2.]);
    let pointed = general_fuse(&block, &cone, Removal, tol).unwrap().body;
    assert_eq!(pointed.shells.len(), 2);
    let px = edge_at(&pointed, Point3::new(0., 5., 5.));
    let pz = edge_at(&pointed, Point3::new(5., 5., 0.));
    assert!(chamfer_edges(&pointed, &[pz], 0.25, tol).is_ok());
    assert!(chamfer_edges(&pointed, &[pz], 1.4, tol).is_err());
    assert!(fillet_edges_variable(&pointed, &[px, pz], law, tol).is_err());
    for shell in &mut hollow.shells {
        shell.boundary = None;
    }
    let unowned = chamfer_edges(&hollow, &[z], 0.25, tol)
        .expect("unowned stock")
        .body;
    assert!(unowned.shells.iter().all(|s| s.boundary.is_none()));
}

#[test]
fn internal_cuts_keep_their_owner_across_reassembly_and_reordered_transfer() {
    use cadio_exchange::write_step;
    use cadio_kernel::{
        Limit,
        capability::BooleanOperation::{Removal, Union},
        extrude,
        fuse::{FuseOptions, general_fuse, general_fuse_many},
    };
    use cadio_model::{Profile, SolidBoundary, Tolerance, Unit};
    use std::f64::consts::PI;

    let tol = Tolerance::default();
    let solid = |profile, z| extrude(&profile, Limit::offset(z), Limit::offset(z), tol).unwrap();
    let stock = solid(Profile::rectangle(20., 12.), 5.);
    let tool = solid(Profile::circle(2.), 3.);
    let first = general_fuse(&stock, &tool.translated([-5., 0., 0.]), Removal, tol)
        .unwrap()
        .body;
    let second = general_fuse(
        &first,
        &solid(Profile::circle(1.), 3.).translated([5., 0., 0.]),
        Removal,
        tol,
    )
    .unwrap()
    .body;
    let pair = general_fuse(&stock.translated([35., 0., 0.]), &second, Union, tol)
        .unwrap()
        .body;
    let many = general_fuse_many(
        &[
            &first,
            &second.translated([35., 0., 0.]),
            &stock.translated([70., 0., 0.]),
        ],
        Union,
        FuseOptions::default(),
        tol,
    )
    .unwrap()
    .body;
    for (mut body, expected) in [
        (first, vec![2400. - 24. * PI]),
        (second, vec![2400. - 30. * PI]),
        (pair, vec![2400. - 30. * PI, 2400.]),
        (many, vec![2400. - 24. * PI, 2400. - 30. * PI, 2400.]),
    ] {
        body.shells.reverse();
        validate::validate(&body).unwrap();
        let path = write_temp_step("internal-cuts.step", "");
        write_step(&path, &body, Unit::Millimetre).unwrap();
        let restored = read_step(&path).unwrap().0;
        std::fs::remove_file(path).unwrap();
        validate::validate(&restored).unwrap();
        let mut totals = std::collections::BTreeMap::new();
        for (shell, vol) in restored
            .shells
            .iter()
            .zip(mass::try_shell_volumes(&restored).unwrap())
        {
            let Some(SolidBoundary::Outer(owner) | SolidBoundary::Void(owner)) = shell.boundary
            else {
                panic!("missing solid owner")
            };
            // Each outer and all of its voids must be in the same stock.
            let edge = restored
                .edge(shell.faces[0].loops[0].coedges[0].edge)
                .unwrap();
            let x = restored.vertex(edge.vertices[0]).unwrap().point.x;
            let index = (x / 35.).round() as usize;
            let (part, volume) = totals.entry(owner).or_insert((index, 0.));
            assert_eq!(*part, index, "cavity assigned to a different part");
            *volume += vol;
        }
        let actual: std::collections::BTreeMap<_, _> = totals.into_values().collect();
        assert_eq!(actual.len(), expected.len());
        for (index, e) in expected.into_iter().enumerate() {
            let a = actual[&index];
            assert!((a - e).abs() < 1e-7, "{a} vs {e}");
        }
    }
}
