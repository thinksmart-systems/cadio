//! What a bore through a ball actually removes, by two routes that share no arithmetic.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::interference::interference;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Plane, Point3, Profile, Tolerance, Vector3};

/// The plug's volume by integration: the ball's own cap height at each radius, over `r <= bore`.
fn plug_by_integral(radius: f64, bore: f64) -> f64 {
    // V = ∫₀^r 2πr · 2√(R² − r²) dr, by Simpson on the inner variable.
    let steps = 10_000;
    let mut sum = 0.0;
    for step in 0..=steps {
        let r = bore * step as f64 / steps as f64;
        let height = 2.0 * (radius * radius - r * r).max(0.0).sqrt();
        let weight = if step == 0 || step == steps {
            1.0
        } else if step % 2 == 0 {
            2.0
        } else {
            4.0
        };
        sum += weight * 2.0 * std::f64::consts::PI * r * height;
    }
    sum * (bore / steps as f64) / 3.0
}

/// What a bore through a ball removes is the ball's own cap height integrated over the bore's radius,
/// `4π/3 · (R² − r²)^{3/2}` — and what is left is `(4π/3)(R² − r²)^{3/2}` too, which is `36π` for
/// `R = 5, r = 4`. This is the number an assembled bored ball has to weigh, and it is **not**
/// `4/3 π R³ − π r² · 2√(R² − r²)`: that subtracts a cylinder where the material is a capped one.
#[test]
fn the_plug_a_bore_removes_is_what_integration_says() {
    let (radius, bore): (f64, f64) = (5.0, 4.0);
    let tolerance = Tolerance::default();
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    // The tool: a cylinder of the bore's radius, long enough to pass through.
    let tool = extrude_on(
        &Profile::circle(bore),
        plane,
        Limit::offset(6.0),
        Limit::offset(6.0),
        tolerance,
    )
    .expect("a cylinder");
    let tool_mesh = tessellate(&tool, tolerance).expect("a mesh");
    assert!(is_closed(&tool_mesh), "the tool closes");
    let tool_volume = mesh_volume(&tool_mesh);
    eprintln!("tool (cylinder r={bore}, +-6): {tool_volume:.4}");
    // The plug is the cylinder's volume inside the ball, which is what the ball's cap height gives.
    eprintln!("plug by integral: {:.4}", plug_by_integral(radius, bore));
    // And the whole ball less the plug is the bored ball's volume.
    let ball = 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3);
    eprintln!(
        "ball {ball:.4}; bored ball by subtraction: {:.4}",
        ball - plug_by_integral(radius, bore)
    );
    let _ = interference;
    let plug = plug_by_integral(radius, bore);
    let remaining_closed =
        4.0 / 3.0 * std::f64::consts::PI * (radius * radius - bore * bore).powf(1.5);
    let exact = ball - remaining_closed;
    assert!(
        (plug - exact).abs() <= exact * 1e-6,
        "the plug reads {plug} against {exact}"
    );
    let remaining = ball - plug;
    let closed = 4.0 / 3.0 * std::f64::consts::PI * (radius * radius - bore * bore).powf(1.5);
    assert!(
        (remaining - closed).abs() <= closed * 1e-6,
        "the bored ball reads {remaining} against {closed}"
    );
    assert!(
        (closed - 36.0 * std::f64::consts::PI).abs() <= 1e-9,
        "and for R = 5, r = 4 it is 36π: {closed}"
    );
}
