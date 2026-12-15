//! A rim on an open shell must bound the same material for mass, mesh and exchange.
use cadio_kernel::{
    Limit,
    blend::chamfer_edges,
    capability::BooleanOperation,
    extrude,
    fuse::general_fuse,
    mass,
    shell::shell,
    tessellate::{is_closed, mesh_volume, tessellate},
    validate::validate,
};
use cadio_model::{Body, CurveDef, Profile, Tolerance, commands::ShellParams};
use std::f64::consts::{PI, SQRT_2};

fn plate_with_bore() -> Body {
    let tol = Tolerance::default();
    let solid = |profile, half| {
        extrude(&profile, Limit::offset(half), Limit::offset(half), tol)
            .expect("extrude the blank or tool")
    };
    let stock = solid(Profile::rectangle(24., 20.), 5.);
    let tool = solid(Profile::circle(3.), 9.).translated([2., 1., 0.]);
    general_fuse(&stock, &tool, BooleanOperation::Removal, tol)
        .expect("cut the bore")
        .body
}

fn top_rim(plate: &Body) -> cadio_model::EntityId {
    plate
        .edges
        .iter()
        .find(|e| {
            matches!(
                plate.curve(e.curve),
                Some(CurveDef::Circle { centre, .. }) if (centre.z - 5.).abs() < plate.tolerance.linear
            )
        })
        .expect("upper circular rim")
        .id
}

fn open_top(blank: &Body) -> Body {
    let params = ShellParams::new("outer", 0.5, Some("top".into()));
    let cup = shell(blank, &params, blank.tolerance).expect("offset the walls below the opening");
    validate(&cup).expect("closed offset shell");
    cup
}

#[test]
fn an_open_shell_keeps_the_larger_offset_hole_as_the_outer_rim() {
    let plate = plate_with_bore();
    let tol = plate.tolerance;
    let blank = chamfer_edges(&plate, &[top_rim(&plate)], 1., tol)
        .expect("chamfer the upper rim")
        .body;
    let cup = open_top(&blank);
    // Subtract two prisms, each drilled with a straight bore and a 45 degree countersink.
    let drilled = |area: f64, height: f64, r: f64, depth: f64| {
        let mouth = r + depth;
        area * height
            - PI * (r * r * (height - depth) + depth * (r * r + r * mouth + mouth * mouth) / 3.)
    };
    let expected =
        drilled(24. * 20., 10., 3., 1.) - drilled(23. * 19., 9.5, 3.5, (1. + SQRT_2) * 0.5);
    let value = mass::volume(&cup);
    assert!((value - expected).abs() < 1e-8, "{value} vs {expected}");
    let mesh = tessellate(&cup, tol).expect("mesh the chamfered shell");
    assert!(is_closed(&mesh));
    assert!((mesh_volume(&mesh) - expected).abs() < 0.01);
    let band = cup.shells[0]
        .faces
        .iter()
        .find(|f| {
            f.loops.len() == 2
                && f.loops.iter().all(|l| l.coedges.len() == 1)
                && matches!(
                    cup.surface(f.surface),
                    Some(cadio_model::SurfaceDef::Plane { .. })
                )
        })
        .expect("annular end face");
    assert_eq!(band.loops.iter().filter(|l| l.internal).count(), 1);
}

#[test]
fn an_opening_tangent_to_a_blend_follows_the_offset_lip() {
    let plate = plate_with_bore();
    let tol = plate.tolerance;
    let blank = cadio_kernel::blend::fillet_edges(&plate, &[top_rim(&plate)], 1., tol)
        .expect("round the upper rim")
        .body;
    let cup = open_top(&blank);
    // Integrate the square of 4 - sqrt(r² - z²) from 0 to r at the rounded mouth.
    // The offset lip stops half a millimetre short of the removed cap.
    let lip = |r: f64| 16. * r - 2. * PI * r * r + 2. * r.powi(3) / 3.;
    let blank_volume = 4800. - PI * (81. + lip(1.));
    let cavity = 23. * 19. * 9.5 - PI * (8.5 * 3.5_f64.powi(2) + lip(0.5) + 0.5 * 16.);
    let expected = blank_volume - cavity;
    let value = mass::volume(&cup);
    assert!((value - expected).abs() < 1e-8, "{value} vs {expected}");
    let mesh = tessellate(&cup, tol).expect("mesh the rounded shell");
    assert!(is_closed(&mesh));
    assert!((mesh_volume(&mesh) - expected).abs() < 0.02);
}
