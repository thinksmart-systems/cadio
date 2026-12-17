//! A rim on an open shell must bound the same material for mass, mesh and exchange.
#![allow(clippy::expect_used, reason = "test fixtures")]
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
                Some(CurveDef::Circle { centre, .. }) if (centre.z - 5.).abs() < plate.tolerance.linear()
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

#[test]
fn creased_loft_opens_the_whole_cap_and_keeps_its_curved_walls() {
    use cadio_model::{Plane, Point3, Vector3};
    let tol = Tolerance::default();
    let z_plane = |z: f64| {
        Plane::new(
            Point3::new(0.0, 0.0, z),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        )
    };

    let s0 = cadio_kernel::loft::LoftSection::new(Profile::rectangle(8.0, 8.0), z_plane(0.0));
    let s1 = cadio_kernel::loft::LoftSection::new(Profile::rectangle(14.0, 12.0), z_plane(10.0));
    let s2 = cadio_kernel::loft::LoftSection::new(Profile::rectangle(8.0, 8.0), z_plane(20.0));
    let lofted = cadio_kernel::loft::loft_sections(&[s0, s1, s2], tol).expect("3-section loft");
    let loft_shell = shell(
        &lofted,
        &ShellParams::new("outer", 0.6, Some("top".into())),
        tol,
    )
    .expect("3-section loft shells open");
    validate(&loft_shell).expect("shelled 3-section loft validates");
    // Station values alone let a loose UV chord pass. Compare the full
    // walk against the same spatial edge an independent reader receives.
    for face in &loft_shell.shells[0].faces {
        let surface = loft_shell.surface(face.surface).expect("surface");
        if !matches!(surface, cadio_model::SurfaceDef::Nurbs(_)) {
            continue;
        }
        for c in face.loops.iter().flat_map(|wire| &wire.coedges) {
            let edge = loft_shell.edge(c.edge).expect("edge");
            let curve = loft_shell.curve(edge.curve).expect("curve");
            let uv = c.pcurve.as_ref().expect("a trim on the offset wall");
            for i in 0..=1024 {
                let t = f64::from(i) / 1024.;
                let p = uv.point_at(t);
                let actual =
                    cadio_kernel::pcurve::point_at(surface, (p.x, p.y)).expect("trimmed point");
                let gap = curve.point_at(t).distance(actual);
                assert!(gap <= tol.linear(), "edge {:?} at {t} gap {gap}", c.edge);
            }
        }
    }
    let volume = mass::volume(&loft_shell);
    assert!(volume > 0. && volume < mass::volume(&lofted));
    let mesh = tessellate(&loft_shell, tol).expect("shell mesh");
    assert!(is_closed(&mesh));
    // Only the rim remains at z = 20.
    let top_area: f64 = mesh
        .iter()
        .filter(|t| {
            [t.a, t.b, t.c]
                .iter()
                .all(|p| (p.z - 20.).abs() <= tol.linear())
        })
        .map(|t| (t.b - t.a).cross(t.c - t.a).length() * 0.5)
        .sum();
    let measured = mesh_volume(&mesh);
    // Normal offset of each half-width h - a(z-10)^2 by 0.6 mm:
    // (x,z) -> (x-d,z+d*x'), d = 0.6 / hypot(1,x'). Continue the end
    // tangent up to the open plane. Integrating 4*x(z)*y(z) from z=0.6
    // to 20 gives 2040.718083 mm³ of air in the ideal offset.
    assert!((top_area - 19.72626738).abs() < 1e-4, "top area {top_area}");
    assert!((measured - 561.948583).abs() < 0.3, "mesh {measured}");
    assert!((volume - 561.948583).abs() < 0.01, "flux {volume}");
    assert!(
        (measured - volume).abs() < 0.001 * volume,
        "mesh {measured}, flux {volume}"
    );
    // Overly thick wall exceeding half the minimum cross-section width must refuse explicitly.
    assert!(
        shell(
            &lofted,
            &ShellParams::new("outer", 4.5, Some("top".into())),
            tol
        )
        .is_err()
    );
}

#[test]
fn an_open_shell_needs_a_cavity_inside_the_stock() {
    let tol = Tolerance::default();
    for opening in ["top", "bottom"] {
        let params = ShellParams::new("stock", 2.5, Some(opening.to_owned()));
        for height in [2., 2.5, 2.52, 4.] {
            let stock = extrude(
                &Profile::rectangle(24., 20.),
                Limit::offset(height / 2.),
                Limit::offset(height / 2.),
                tol,
            )
            .unwrap();
            let result = shell(&stock, &params, tol);
            if height <= params.wall {
                assert!(
                    result.is_err(),
                    "{opening} opens no cavity at height {height}"
                );
            } else {
                let body = result.unwrap();
                validate(&body).unwrap();
                let expected = 24. * 20. * height - 19. * 15. * (height - params.wall);
                assert!((mass::try_volume(&body).unwrap() - expected).abs() < 1e-7);
            }
        }
    }
}
