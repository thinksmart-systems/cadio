//! Reading an assembly we did not write: a product chain, one part, and where each instance sits.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::{Path, PathBuf};

use cadio_exchange::{StepError, read_assembly};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/exchange")
        .join(name)
}

/// The fixture with one extra entity line appended to its data section.
fn with_entity(tag: &str, entity: &str) -> PathBuf {
    let text = std::fs::read_to_string(fixture("assembly-two-plates.step")).expect("the fixture");
    let text = text.replace(
        "ENDSEC;\nEND-ISO-10303-21;",
        &format!("{entity}\nENDSEC;\nEND-ISO-10303-21;"),
    );
    let path =
        std::env::temp_dir().join(format!("cadio-assembly-{tag}-{}.step", std::process::id()));
    std::fs::write(&path, text).expect("a copy");
    path
}

// This hand-authored fixture is independent of the assembly writer. Reverse both the
// representation endpoints and their corresponding transform frames as external writers do.
#[test]
fn child_first_relationships_preserve_the_same_rigid_placement() {
    let original = std::fs::read_to_string(fixture("assembly-two-plates.step")).unwrap();
    let foreign = original
        .replace("#334,#347)", "#347,#334)")
        .replace("#310,#312);", "#312,#310);")
        .replace("#311,#312);", "#312,#311);")
        .replace(
            "#303=CARTESIAN_POINT('',(0.0,0.0,0.0));",
            "#303=CARTESIAN_POINT('',(2.,3.,4.));",
        )
        .replace(
            "#303,#304,#305);",
            "#303,#304,#350);\n#350=DIRECTION('',(0.,1.,0.));",
        );
    let path = std::env::temp_dir().join(format!("cadio-child-first-{}.step", std::process::id()));
    std::fs::write(&path, &foreign).unwrap();
    let assembly = read_assembly(&path).unwrap();
    // A +90 degree datum on the child at (2,3,4) coincides with each parent frame.
    let [a, b] = &assembly.instances[..] else {
        panic!("two plates")
    };
    let v = 3_f64.sqrt();
    for (pose, expected) in [
        (a.placement, [27., 2., -4., -90.]),
        (b.placement, [-1. - 1.5 * v, 38.5 + v, -4., -60.]),
    ] {
        let actual = [pose.x, pose.y, pose.z, pose.spin];
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-8),
            "{actual:?} vs {expected:?}"
        );
    }
    std::fs::write(&path, foreign.replace("#347,#334)", "#347,#347)")).unwrap();
    assert!(
        matches!(read_assembly(&path), Err(StepError::Unsupported(e)) if e.contains("parent") && e.contains("child"))
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn single_body_readers_refuse_an_occurrence_graph() {
    use cadio_exchange::step::*;
    let path = fixture("assembly-two-plates.step");
    let unit = cadio_model::Unit::Millimetre;
    for result in [
        read_step(&path).map(|_| ()),
        read_step_as(&path, unit).map(|_| ()),
        read_step_with_report(&path).map(|_| ()),
        read_step_with_report_as(&path, unit).map(|_| ()),
        read_step_with_pmi(&path).map(|_| ()),
        read_step_with_pmi_as(&path, unit).map(|_| ()),
    ] {
        let reason = result.expect_err("a part import would discard placed occurrences");
        assert_eq!(reason, StepError::IsAssembly);
    }
}

#[test]
fn a_tipped_occurrence_keeps_the_same_definition_body() {
    let text = std::fs::read_to_string(fixture("assembly-two-plates.step")).unwrap();
    let tipped = text.replace(
        "#311=AXIS2_PLACEMENT_3D('',#302,#304,#306);",
        "#311=AXIS2_PLACEMENT_3D('',#302,#350,#305);\n#350=DIRECTION('',(0.0,1.0,0.0));",
    );
    let path = std::env::temp_dir().join(format!("cadio-tipped-{}.step", std::process::id()));
    std::fs::write(&path, tipped).unwrap();
    let assembly = read_assembly(&path).expect("tipped assembly");
    std::fs::remove_file(path).unwrap();
    let [a, b] = &assembly.instances[..] else {
        panic!("expected two instances")
    };
    assert!(
        a.body == b.body,
        "placement must not change the product's definition body"
    );
    assert_eq!(a.product_id, b.product_id);
    assert_eq!(a.usage_path[0], b.usage_path[0]);
    assert_eq!(a.usage_path[1..], ["1"]);
    assert_eq!(b.usage_path[1..], ["2"]);
    let transform = cadio_exchange::placement_to_transform(b.placement);
    assert!(
        transform
            .iter()
            .zip([1., 0., 0., 0., 0., -1., 0., 1., 0., 0., 40., 0.])
            .all(|(actual, expected)| (actual - expected).abs() < 1e-10)
    );
}

#[test]
fn an_assembly_reads_its_instances_and_their_placements() {
    let assembly = read_assembly(&fixture("assembly-two-plates.step")).expect("an assembly");
    assert_eq!(assembly.instances.len(), 2, "two instances");

    let first = &assembly.instances[0];
    let second = &assembly.instances[1];
    // The part is the plate the file states: 20 × 10 × 10, six faces, two thousand cubic millimetres.
    for instance in [first, second] {
        assert_eq!(
            instance.name, "plate",
            "the product's own name: {instance:?}"
        );
        assert_eq!(instance.body.face_count(), 6);
        let volume = cadio_kernel::mass::volume(&instance.body);
        assert!(
            (volume - 2000.0).abs() < 1e-9,
            "the plate is 20 x 10 x 10, and the instance weighs {volume}"
        );
    }
    assert_eq!(
        [first.placement.x, first.placement.y, first.placement.z],
        [30.0, 0.0, 0.0]
    );
    assert!(
        first.placement.spin.abs() < 1e-9,
        "the first instance is not turned"
    );
    assert_eq!(
        [second.placement.x, second.placement.y, second.placement.z],
        [0.0, 40.0, 0.0]
    );
    assert!(
        (second.placement.spin - 30.0).abs() < 1e-6,
        "the second instance is turned 30 degrees, and the file says {}",
        second.placement.spin
    );

    // The boundary entities are in reverse order in the fixture, so a reader that depended on our
    // writer's ordering would have failed above; the same part read from a normal file agrees.
    assert_eq!(assembly.unit, cadio_model::Unit::Millimetre);
}

#[test]
fn an_unsupported_curve_used_by_a_placed_part_is_refused_by_name() {
    let path = with_entity("clothoid", "#400=CLOTHOID('',#312,1.0);");
    let text = std::fs::read_to_string(&path).unwrap();
    let placed_part = text.replace("#19,#67,.T.", "#19,#400,.T.");
    assert_ne!(placed_part, text);
    std::fs::write(&path, placed_part).unwrap();
    match read_assembly(&path) {
        // The reader's published refusal for an entity outside the subset: it names the entity, and it
        // is the same sentence `read_step` gives for the same file.
        Err(StepError::Unknown { entity }) => assert_eq!(entity, "CLOTHOID"),
        other => panic!("a clothoid is refused by name, not dropped: {other:?}"),
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_product_that_places_itself_is_refused_as_cyclic() {
    // #323 is the plate; placing it inside itself creates a cyclic assembly reference.
    let path = with_entity(
        "nested",
        "#401=NEXT_ASSEMBLY_USAGE_OCCURRENCE('3','inner','',#323,#323,$);",
    );
    match read_assembly(&path) {
        Err(StepError::Unsupported(what)) => {
            assert!(what.contains("cyclic"), "{what}");
        }
        other => panic!("a cyclic assembly is refused by name: {other:?}"),
    }
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_file_that_states_no_instance_is_not_an_assembly() {
    assert!(matches!(
        read_assembly(&fixture("trimmed-bspline-cap.step")),
        Err(StepError::NoAssembly)
    ));
}

#[test]
fn missing_usage_or_geometry_binding_is_not_a_single_part() {
    for (tag, missing) in [("usage-removed", "#331="), ("binding-removed", "#348=")] {
        let text = std::fs::read_to_string(fixture("assembly-two-plates.step")).unwrap();
        let path = std::env::temp_dir().join(format!("cadio-{tag}-{}.step", std::process::id()));
        let remaining: Vec<_> = text
            .lines()
            .filter(|line| !line.starts_with(missing))
            .collect();
        std::fs::write(&path, remaining.join("\n")).unwrap();
        assert!(matches!(
            read_assembly(&path),
            Err(StepError::Unsupported(_))
        ));
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn product_identity_comes_from_identifiers_and_survives_record_renumbering() {
    let text = std::fs::read_to_string(fixture("assembly-two-plates.step")).unwrap();
    let first = read_assembly(&fixture("assembly-two-plates.step"))
        .unwrap()
        .instances
        .remove(0);
    let path = std::env::temp_dir().join(format!("cadio-identity-{}.step", std::process::id()));
    // Change the part's display name and renumber the PD and both usages, reversing their order.
    std::fs::write(
        &path,
        text.replace("'plate','plate'", "'plate','new label'")
            .replace("#323", "#1323")
            .replace("#330", "#2330")
            .replace("#331", "#1331"),
    )
    .unwrap();
    let renamed = read_assembly(&path).unwrap().instances.remove(0);
    assert_eq!(renamed.name, "new label");
    assert_eq!(renamed.product_id, first.product_id);
    assert_eq!(renamed.usage_path, first.usage_path);
    // Another source product has the same display name and shares the same geometry representation.
    let split = text.replace("'plate two','',#327,#323","'plate two','',#327,#403")
        .replace("ENDSEC;\nEND-ISO", "#401=PRODUCT('other part','plate','',(#321));\n#402=PRODUCT_DEFINITION_FORMATION('','',#401);\n#403=PRODUCT_DEFINITION('design','',#402,#324);\n#404=PRODUCT_DEFINITION_SHAPE('','',#403);\n#405=SHAPE_DEFINITION_REPRESENTATION(#404,#347);\nENDSEC;\nEND-ISO");
    // Distinct leaves with identical identifiers are still ambiguous, even
    // when they point to the same representation.
    let ambiguous = split.replace("'other part','plate'", "'plate','plate'");
    assert!(matches!(
        cadio_exchange::step::parse_assembly(&ambiguous),
        Err(StepError::Unsupported(reason)) if reason.contains("ambiguous source product")
    ));
    std::fs::write(&path, split).unwrap();
    let pair = read_assembly(&path).unwrap().instances;
    assert!(pair[0].body == pair[1].body);
    assert_eq!(pair[0].name, pair[1].name);
    assert_ne!(pair[0].product_id, pair[1].product_id);
    std::fs::remove_file(path).unwrap();
}

/// A solid with one face carried by a trimmed B-spline surface reads, and weighs what the same box
/// weighs: the free-form face is not dropped and not approximated away.
#[test]
fn a_trimmed_b_spline_face_reads_and_weighs_the_closed_form() {
    let (body, unit) = cadio_exchange::read_step(&fixture("trimmed-bspline-cap.step"))
        .expect("a box with one face on a B-spline surface");
    assert_eq!(unit, cadio_model::Unit::Millimetre);
    assert_eq!(body.face_count(), 6, "the face is kept, not skipped");
    assert_eq!(body.edges.len(), 12);

    // One face lies on the B-spline surface; the rest are planes.
    let free_form = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter(|face| {
            matches!(
                body.surface(face.surface),
                Some(cadio_model::SurfaceDef::Nurbs(_))
            )
        })
        .count();
    assert_eq!(
        free_form, 1,
        "one face is carried by the surface the file states"
    );

    // The closed forms of the 20 x 10 x 10 box the fixture is.
    let volume = cadio_kernel::mass::volume(&body);
    assert!((volume - 2000.0).abs() < 1e-6, "the box weighs {volume}");
    let area = cadio_kernel::mass::area(&body);
    assert!((area - 1000.0).abs() < 1e-6, "the box measures {area}");
}

/// A free-form face whose loop covers **half** its patch is measured over the loop, not the patch.
///
/// This is the case that was silently wrong: the whole-patch quadrature answered 2333.33 mm³ and
/// 1200 mm² for a body that weighs 2000 and measures 1000.
#[test]
fn a_free_form_face_is_measured_over_its_trim_not_its_patch() {
    let (body, _) = cadio_exchange::read_step(&fixture("trimmed-bspline-window.step"))
        .expect("a box whose wall is a trimmed patch");
    assert_eq!(body.face_count(), 6);

    // The face is free-form, and its loop covers half of the surface the file states.
    let free_form: Vec<_> = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter(|face| {
            matches!(
                body.surface(face.surface),
                Some(cadio_model::SurfaceDef::Nurbs(_))
            )
        })
        .collect();
    assert_eq!(free_form.len(), 1);

    // The closed forms of the 20 x 10 x 10 box the loop bounds: the patch is twice as tall.
    let volume = cadio_kernel::mass::volume(&body);
    assert!(
        (volume - 2000.0).abs() < 0.5,
        "the trimmed body weighs {volume}, and the box it is weighs 2000"
    );
    let area = cadio_kernel::mass::area(&body);
    assert!(
        (area - 1000.0).abs() < 0.5,
        "the trimmed body measures {area}, and the box it is measures 1000"
    );
}

#[test]
fn through_bore_bounds_follow_the_retained_wall_across_step_transfer() {
    use cadio_kernel::{
        Limit, capability::BooleanOperation::Removal, extrude, facts::compile_body_facts,
        fuse::general_fuse,
    };
    use cadio_model::{Profile, Tolerance, Unit};

    let tol = Tolerance::default();
    let (stock, _) = cadio_exchange::read_step(&fixture("trimmed-bspline-window.step")).unwrap();
    let tool = extrude(
        &Profile::circle(2.),
        Limit::offset(10.),
        Limit::offset(10.),
        tol,
    )
    .unwrap();
    let cut = general_fuse(&stock, &tool, Removal, tol).unwrap().body;
    let path = std::env::temp_dir().join(format!("cadio-window-cut-{}.step", std::process::id()));
    cadio_exchange::write_step(&path, &cut, Unit::Millimetre).unwrap();
    let (restored, _) = cadio_exchange::read_step(&path).unwrap();
    std::fs::remove_file(path).unwrap();

    // The wall spans only z = -5..5 on a supporting patch that extends down to -15.
    for (stage, body) in [("stock", &stock), ("cut", &cut), ("restored", &restored)] {
        let facts = compile_body_facts(body, tol);
        for (corner, sign) in facts.bounds.iter().zip([-1., 1.]) {
            for (actual, half) in corner.iter().zip([10., 5., 5.]) {
                assert!(
                    (actual - sign * half).abs() < 1e-6,
                    "{stage}: {:?}",
                    facts.bounds
                );
            }
        }
    }
}

#[test]
fn a_fitted_patch_obeys_the_import_limit_and_the_spatial_trim() {
    let original = std::fs::read_to_string(fixture("trimmed-bspline-window.step")).unwrap();
    // Shift only the supporting patch. Keep the box and its spatial trims fixed.
    let (box_data, patch) = original.split_once("#401=").unwrap();
    let import = |y: &str| {
        let path = std::env::temp_dir().join(format!("cadio-fit-{}-{y}.step", std::process::id()));
        let patch = patch.replace(",-5.0,", &format!(",{y},"));
        std::fs::write(&path, format!("{box_data}#401={patch}")).unwrap();
        let (body, _) = cadio_exchange::read_step(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(body.face_count(), 6);
        body
    };
    let fitted = import("-5.0002");
    let area = cadio_kernel::mass::try_area(&fitted).unwrap();
    let volume = cadio_kernel::mass::try_volume(&fitted).unwrap();
    assert!((area - 1000.).abs() < 1e-5, "{area}");
    assert!((volume - 2000.).abs() < 0.03, "{volume}");

    let detached = import("-6.0");
    assert!(cadio_kernel::mass::try_area(&detached).is_err());
    assert!(cadio_kernel::mass::try_volume(&detached).is_err());
}

/// A free-form face that carries a **hole** is measured over its trim too: the outer loop traces the
/// patch and the inner one is the bore, and asking only the outer loop measured the patch.
#[test]
fn a_free_form_face_with_a_hole_is_measured_over_its_trim() {
    let (body, _) = cadio_exchange::read_step(&fixture("bored-bspline-cap.step"))
        .expect("a box with a bored, free-form cap");
    assert_eq!(body.face_count(), 7);
    assert_eq!(body.edges.len(), 15);

    // The cap is free-form and has two loops: its own boundary and the bore's.
    let free_form = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| {
            matches!(
                body.surface(face.surface),
                Some(cadio_model::SurfaceDef::Nurbs(_))
            )
        })
        .expect("the cap is free-form");
    assert_eq!(free_form.loops.len(), 2, "the bore is a loop of the cap");

    // 20 x 10 x 10 with a Ø6 bore: `2000 - 90 pi` and `1000 - 18 pi + 60 pi`.
    let volume = cadio_kernel::mass::volume(&body);
    assert!(
        (volume - 1717.2567).abs() < 0.01,
        "the bored body weighs {volume}, and the closed form is 1717.2567"
    );
    let area = cadio_kernel::mass::area(&body);
    assert!(
        (area - 1131.9469).abs() < 0.01,
        "the bored body measures {area}, and the closed form is 1131.9469"
    );
}

#[test]
fn direction_ratios_preserve_each_plate_and_its_placement_through_step() {
    use cadio_exchange::step::{
        Assembly, StepExportAssembly, StepPartSpec, parse_assembly, read_assembly_as,
        write_step_assembly_in_unit,
    };
    use cadio_kernel::{is_closed, mass, mesh_volume, tessellate};
    use cadio_model::Unit;
    let source = std::fs::read_to_string(fixture("assembly-two-plates.step")).unwrap();
    let baseline = parse_assembly(&source).unwrap();
    let check = |assembly: &Assembly| {
        assert_eq!(assembly.instances.len(), 2);
        for (part, reference) in assembly.instances.iter().zip(&baseline.instances) {
            let body = &part.body;
            let volume = mass::try_volume(body).unwrap();
            let area = mass::try_area(body).unwrap();
            assert!((volume - 2000.).abs() < 1e-8, "{volume} mm³");
            assert!((area - 1000.).abs() < 1e-8, "{area} mm²");
            let mesh = tessellate(body, body.tolerance).unwrap();
            assert!(is_closed(&mesh));
            assert!((mesh_volume(&mesh) - 2000.).abs() < 1e-8);
            let transform = cadio_exchange::placement_to_transform;
            for (got, want) in transform(part.placement)
                .iter()
                .zip(transform(reference.placement))
            {
                assert!((got - want).abs() < 1e-10, "placement {got} vs {want}");
            }
        }
    };
    let path = std::env::temp_dir().join(format!("cadio-ratios-{}.step", std::process::id()));
    for ratio in ["0.5", "2.", "1.E-200", "1.E200"] {
        let text = source.replace(
            "#94=DIRECTION('',(0.0,0.0,1.0))",
            &format!("#94=DIRECTION('',(0.0,0.0,{ratio}))"),
        );
        assert_ne!(text, source);
        let text = text.replace(
            "#306=DIRECTION('',(0.8660254037844387,0.5,0.0))",
            "#306=DIRECTION('',(1.7320508075688774,1.,0.))",
        );
        let assembly = parse_assembly(&text).unwrap();
        check(&assembly);
        let export = StepExportAssembly {
            name: "Pair".into(),
            unit: assembly.unit,
            parts: vec![StepPartSpec {
                name: "Plate".into(),
                body: assembly.instances[0].body.clone(),
                color_rgb: None,
                placements: assembly
                    .instances
                    .iter()
                    .map(|part| part.placement)
                    .collect(),
            }],
        };
        write_step_assembly_in_unit(&path, &export, Unit::Inch).unwrap();
        check(&read_assembly_as(&path, Unit::Millimetre).unwrap());
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn invalid_direction_ratios_do_not_produce_measurable_plates() {
    let source = std::fs::read_to_string(fixture("assembly-two-plates.step")).unwrap();
    for ratio in ["0.", "1.E999", "NaN"] {
        let text = source.replace(
            "#94=DIRECTION('',(0.0,0.0,1.0))",
            &format!("#94=DIRECTION('',(0.0,0.0,{ratio}))"),
        );
        let err = cadio_exchange::step::parse_assembly(&text).unwrap_err();
        assert!(
            matches!(err, StepError::Malformed { ref what, .. } if what.contains("DIRECTION")),
            "{err}"
        );
    }
}

#[test]
fn colliding_leaf_product_identities_with_disjoint_shapes_disambiguate_stably() {
    use cadio_exchange::step::parse_assembly;

    let source = std::fs::read_to_string(fixture("assembly-two-plates.step")).unwrap();
    // Create a second leaf PRODUCT_DEFINITION (#402) with the exact same (product, formation,
    // definition) tuple as #323, but owning its own disjoint shape representation (#404).
    let extra = "\
#400=PRODUCT('plate','plate','',(#321));\n\
#401=PRODUCT_DEFINITION_FORMATION('','',#400);\n\
#402=PRODUCT_DEFINITION('design','',#401,#324);\n\
#403=PRODUCT_DEFINITION_SHAPE('','',#402);\n\
#404=ADVANCED_BREP_SHAPE_REPRESENTATION('plate2',(#153,#312),#349);\n\
#405=SHAPE_DEFINITION_REPRESENTATION(#403,#404);\n";
    let disambiguated = source
        .replace(
            "#331=NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','plate two','',#327,#323,$);",
            "#331=NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','plate two','',#327,#402,$);",
        )
        .replace(
            "#344=(REPRESENTATION_RELATIONSHIP('2','',#334,#347)",
            "#344=(REPRESENTATION_RELATIONSHIP('2','',#334,#404)",
        )
        .replace(
            "ENDSEC;\nEND-ISO-10303-21;",
            &format!("{extra}ENDSEC;\nEND-ISO-10303-21;"),
        );

    let asm = parse_assembly(&disambiguated).expect("disjoint-rep colliding leaves must import");
    assert_eq!(asm.instances.len(), 2);
    assert_ne!(
        asm.instances[0].product_id, asm.instances[1].product_id,
        "disambiguated leaf product_ids must be distinct"
    );

    // Renumbering every entity record (`#N -> #(N+1000)`) must yield identical product_ids
    // and usage_paths (record-number independence).
    let mut renumbered = String::with_capacity(disambiguated.len() + 512);
    let bytes = disambiguated.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 {
                let n: u64 = disambiguated[i + 1..j].parse().unwrap();
                renumbered.push('#');
                renumbered.push_str(&(n + 1000).to_string());
                i = j;
                continue;
            }
        }
        renumbered.push(bytes[i] as char);
        i += 1;
    }
    let asm_renum = parse_assembly(&renumbered).expect("renumbered colliding assembly imports");
    assert_eq!(asm_renum.instances.len(), 2);
    for (a, b) in asm.instances.iter().zip(&asm_renum.instances) {
        assert_eq!(a.product_id, b.product_id);
        assert_eq!(a.usage_path, b.usage_path);
    }
}

#[test]
fn colliding_leaf_product_identities_sharing_a_representation_remain_rejected() {
    use cadio_exchange::step::parse_assembly;

    let source = std::fs::read_to_string(fixture("assembly-two-plates.step")).unwrap();
    // Two distinct PRODUCT_DEFINITIONs sharing both the same identity tuple AND the same
    // ADVANCED_BREP_SHAPE_REPRESENTATION (#347) remain a genuine identity conflict.
    let extra = "\
#400=PRODUCT('plate','plate','',(#321));\n\
#401=PRODUCT_DEFINITION_FORMATION('','',#400);\n\
#402=PRODUCT_DEFINITION('design','',#401,#324);\n\
#403=PRODUCT_DEFINITION_SHAPE('','',#402);\n\
#405=SHAPE_DEFINITION_REPRESENTATION(#403,#347);\n";
    let conflicting = source
        .replace(
            "#331=NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','plate two','',#327,#323,$);",
            "#331=NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','plate two','',#327,#402,$);",
        )
        .replace(
            "ENDSEC;\nEND-ISO-10303-21;",
            &format!("{extra}ENDSEC;\nEND-ISO-10303-21;"),
        );

    let err = parse_assembly(&conflicting).unwrap_err();
    assert!(
        matches!(err, StepError::Unsupported(ref msg) if msg.contains("ambiguous source product identity")),
        "expected ambiguous source product identity error, got: {err}"
    );
}
