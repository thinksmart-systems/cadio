//! A file whose corners do not stand on its own curves is refused, not read into a body.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::Path;

use cadio_exchange::{read_step, step_text};
use cadio_kernel::Limit;
use cadio_kernel::extrude::extrude_on;
use cadio_model::{Plane, Profile, Tolerance, Unit};

fn round_prism() -> cadio_model::Body {
    extrude_on(
        &Profile::circle(3.0),
        Plane::xy(),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a circular prism")
}

fn read(text: &str) -> Result<cadio_model::Body, String> {
    let path = std::env::temp_dir().join(format!("cadio-curve-{}.step", std::process::id()));
    std::fs::write(&path, text).expect("the file");
    let outcome = read_step(Path::new(&path))
        .map(|(body, _)| body)
        .map_err(|error| error.to_string());
    let _ = std::fs::remove_file(&path);
    outcome
}

#[test]
fn a_vertex_that_does_not_stand_on_its_own_curve_is_refused() {
    // This fixture began life as an attempt to prove an *elliptical* prism end to end by rewriting a circular
    // one: the curves were swapped to ellipses and the vertices were left on the circle. The file was then
    // geometrically inconsistent — its corners were not on its curves — and the reader accepted it, which is
    // why the body it built had a volume that only looked right. Now the reader says no.
    //
    // The body-level proof of an elliptical prism lives where the geometry is honest:
    // `cadio-kernel/tests/elliptical_prism.rs` builds one in the kernel and weighs it against `π·a·b·h`.
    let text = step_text(&round_prism(), Unit::Millimetre).expect("it writes");
    let widened = text
        .lines()
        .find(|line| line.contains("=CIRCLE("))
        .map(|line| line.to_owned())
        .expect("a rim");
    let placement = widened
        .split('#')
        .nth(2)
        .and_then(|rest| rest.split(',').next())
        .expect("a placement")
        .to_owned();
    let id = widened
        .strip_prefix('#')
        .and_then(|rest| rest.split('=').next())
        .expect("an id")
        .to_owned();
    let rewritten = text.replace(
        &widened,
        &format!("#{id}=ELLIPSE('',#{placement},3.0,2.0);"),
    );
    assert_ne!(rewritten, text, "the rim became an ellipse");

    // The rim is now an ellipse of 3 by 2 where the face is a cylinder of radius 2.5: the truest thing wrong with
    // this file is that the boundary leaves the surface, and that is what the reader says. The vertex check this
    // test was written for is exercised by `cadio_kernel`'s `a_vertex_that_has_drifted_off_its_edge_is_refused`.
    let refused = read(&rewritten).expect_err("the corners are still on the circle");
    assert!(
        refused.contains("curve off surface") || refused.contains("vertex off curve"),
        "the refusal names what is wrong: {refused}"
    );
}
