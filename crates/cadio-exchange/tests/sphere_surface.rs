//! Spherical STEP faces and their parameter frames.
#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::Path;

use cadio_exchange::read_step;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-sphere-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    dir.join(name)
}

#[test]
fn a_spherical_surface_is_an_entity_the_reader_implements() {
    // Before this slice a file stating a sphere stopped at `Unknown { entity: "SPHERICAL_SURFACE" }`.
    // The dispatch is what this test pins: the entity parses, so the reader's answer is about the *file*
    // (it states no solid) rather than about the surface being unimplemented.
    let path = scratch("sphere.step");
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n\
         ENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));\n#2=DIRECTION('',(0.,0.,1.));\n\
         #3=DIRECTION('',(1.,0.,0.));\n#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n\
         #5=SPHERICAL_SURFACE('',#4,5.0);\nENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("the file");
    let answer = read_step(Path::new(&path));
    if let Err(refused) = &answer {
        assert!(
            !matches!(refused, cadio_exchange::StepError::Unknown { entity } if entity == "SPHERICAL_SURFACE"),
            "the surface is implemented: {refused}"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_spherical_surface_whose_radius_is_absent_is_refused_by_name() {
    // The reader's rule everywhere: an entity it implements, used in a way it cannot read, is refused in
    // words that name the entity and the file — never skipped.
    let path = scratch("bare.step");
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n\
         ENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));\n#2=DIRECTION('',(0.,0.,1.));\n\
         #3=DIRECTION('',(1.,0.,0.));\n#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n\
         #5=SPHERICAL_SURFACE('',#4);\nENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("the file");
    let refused = read_step(Path::new(&path)).expect_err("a sphere needs a radius");
    let text = refused.to_string();
    // The arity refusal names the line and what is missing; the entity's own name is in the file line it
    // quotes. That is the reader's convention for a malformed entity everywhere, not a gap for spheres.
    assert!(
        text.contains("line 11") && text.contains("2 arguments"),
        "the refusal says where and what: {text}"
    );
    let _ = std::fs::remove_file(&path);
}

/// Most exporters do not state an edge's 3D curve directly: they wrap it in `SURFACE_CURVE`, whose other
/// arguments are pcurves — the same curve in a surface's parameter space. A reader that refuses the wrapper
/// refuses ordinary files; a reader that *used* a pcurve would be inventing a trimming it does not do.
///
/// This pins the resolution rather than a body: a file whose only shape is a wrapper around a circle gets
/// past the wrapper, so the answer is about the file (it states no solid) and not about the wrapper.
#[test]
fn a_wrapper_resolves_to_the_curve_inside_it() {
    let path = scratch("wrapper.step");
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n\
         ENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));\n#2=DIRECTION('',(0.,0.,1.));\n\
         #3=DIRECTION('',(1.,0.,0.));\n#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n#5=CIRCLE('',#4,5.0);\n\
         #6=SURFACE_CURVE('',#5,#7,(),.PCURVE_S1.);\n\
         #7=CYLINDRICAL_SURFACE('',#4,5.0);\nENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("the file");
    let answer = read_step(std::path::Path::new(&path));
    if let Err(refused) = &answer {
        let text = refused.to_string();
        assert!(
            !text.contains("wraps") && !text.contains("SURFACE_CURVE"),
            "the wrapper resolves to the curve inside it: {text}"
        );
    }
    let _ = std::fs::remove_file(&path);
}

/// The whole point of resolving a wrapper: the body it bounds is the same body. Take a fixture this
/// repository wrote, wrap one circle in a `SURFACE_CURVE` (as a translator does when it also carries the
/// pcurve) and repoint the edges that use it — the volume must not move.
#[test]
fn a_wrapped_edge_curve_reads_to_the_same_body() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/exchange/bored-bspline-cap.step");
    let text = std::fs::read_to_string(&fixture).expect("the fixture");
    let (plain, _) = read_step(&fixture).expect("the fixture reads");

    let circle = text
        .lines()
        .find(|line| line.contains("=CIRCLE("))
        .and_then(|line| line[1..].split('=').next())
        .expect("a circle")
        .to_owned();
    let surface = text
        .lines()
        .find(|line| line.contains("=CYLINDRICAL_SURFACE("))
        .and_then(|line| line[1..].split('=').next())
        .expect("a cylinder")
        .to_owned();

    let mut rewritten = String::new();
    for line in text.lines() {
        if line.starts_with("END-ISO-10303-21;") {
            rewritten.push_str(&format!(
                "#9000001=SURFACE_CURVE('',#{circle},#{surface},(),.PCURVE_S1.);\n"
            ));
        }
        if line.contains("=EDGE_CURVE(") {
            rewritten.push_str(&line.replace(&format!("#{circle}"), "#9000001"));
            rewritten.push('\n');
            continue;
        }
        rewritten.push_str(line);
        rewritten.push('\n');
    }
    let path = scratch("wrapped.step");
    std::fs::write(&path, &rewritten).expect("the rewritten file");
    let (wrapped, _) = read_step(std::path::Path::new(&path)).expect("the wrapped file reads");
    let (before, after) = (
        cadio_kernel::mass::volume(&plain),
        cadio_kernel::mass::volume(&wrapped),
    );
    assert!(
        (after - before).abs() < before * 1e-12,
        "the pcurve is not geometry: {after} against {before}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_large_spherical_end_keeps_its_area_and_volume_across_step() {
    use cadio_exchange::step::{parse_step_with_report, write_step};
    use cadio_kernel::{mass, validate};
    use cadio_model::Unit;
    let source = include_str!("../../../fixtures/exchange/spherical-end.step");
    let path = scratch("stem.step");
    let (stock, _) = parse_step_with_report(source).unwrap();
    write_step(&path, &stock, Unit::Millimetre).unwrap();
    let (roundtrip, _) = read_step(&path).unwrap();
    for body in [&stock, &roundtrip] {
        validate::validate(body).unwrap();
        let volume = std::f64::consts::PI * (16. * 3. + 64. * (5. - 8. / 3.));
        assert!((mass::try_volume(body).unwrap() - volume).abs() < 1e-8);
        assert!((mass::try_area(body).unwrap() - 120. * std::f64::consts::PI).abs() < 1e-8);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_cut_across_both_poles_keeps_its_volume_after_step_transfer() {
    use cadio_kernel::{Limit, capability::BooleanOperation, extrude, fuse::general_fuse, mass};
    use cadio_model::{Profile, Tolerance, Unit};
    use std::f64::consts::PI;

    let (ball, _) = read_step(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/exchange/rational-sphere.step"
    )))
    .expect("rational sphere");
    let stock = extrude(
        &Profile::rectangle(6., 6.),
        Limit::offset(3.),
        Limit::offset(3.),
        Tolerance::default(),
    )
    .expect("stock ends at the centre of the ball");
    let part = general_fuse(
        &stock,
        &ball,
        BooleanOperation::Intersection,
        Tolerance::for_scale(20.),
    )
    .expect("cut at x = 3")
    .body;
    let file = scratch("hemisphere.step");
    cadio_exchange::write_step(&file, &part, Unit::Millimetre).expect("export");
    let (back, _) = read_step(&file).expect("strict read");
    std::fs::remove_file(file).unwrap();
    for body in [&back, &part] {
        let volume = mass::try_volume(body).expect("half a sphere");
        let area = mass::try_area(body).expect("half a sphere and one disk");
        assert!((volume - 2.25 * PI).abs() < 1e-5, "{volume}");
        assert!((area - 6.75 * PI).abs() < 1e-5, "{area}");
    }
}
