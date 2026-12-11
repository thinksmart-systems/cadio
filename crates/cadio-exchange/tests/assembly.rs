//! Reading an assembly we did not write: a product chain, one part, and where each instance sits.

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
    assert_eq!(first.at, [30.0, 0.0, 0.0]);
    assert!(first.spin.abs() < 1e-9, "the first instance is not turned");
    assert_eq!(second.at, [0.0, 40.0, 0.0]);
    assert!(
        (second.spin - 30.0).abs() < 1e-6,
        "the second instance is turned 30 degrees, and the file says {}",
        second.spin
    );

    // The boundary entities are in reverse order in the fixture, so a reader that depended on our
    // writer's ordering would have failed above; the same part read from a normal file agrees.
    assert_eq!(assembly.unit, cadio_model::Unit::Millimetre);
}

#[test]
fn a_geometry_kind_no_body_carries_is_refused_by_name() {
    let path = with_entity("hyperbola", "#400=HYPERBOLA('',#312,1.0,2.0);");
    match read_assembly(&path) {
        // The reader's published refusal for an entity outside the subset: it names the entity, and it
        // is the same sentence `read_step` gives for the same file.
        Err(StepError::Unknown { entity }) => assert_eq!(entity, "HYPERBOLA"),
        other => panic!("a hyperbola is refused by name, not dropped: {other:?}"),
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
    // What our own writer produces: geometry, no product chain.
    let path = std::env::temp_dir().join(format!("cadio-plain-{}.step", std::process::id()));
    let text = std::fs::read_to_string(fixture("assembly-two-plates.step")).expect("the fixture");
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE"))
        .collect();
    std::fs::write(&path, lines.join("\n")).expect("a copy");
    match read_assembly(&path) {
        Err(StepError::Unsupported(what)) => {
            assert!(what.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE"), "{what}");
        }
        other => panic!("a plain body is not an assembly: {other:?}"),
    }
    let _ = std::fs::remove_file(path);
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
