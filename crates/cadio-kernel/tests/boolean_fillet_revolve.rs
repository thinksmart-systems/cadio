//! Regression tests for curved-surface Booleans:
//! 1. `CurveDef::CylinderSeam` pcurve evaluation and Booleans crossing `fillet_four` blends
//!    and corner seams (`Removal` and `Union`).
//! 2. Eccentric cylinder cuts on hollow/solid revolved frustums and revolved bores, including
//!    non-manifold single-point vertex-pinch refusal at exact base-rim tangency.

#![allow(clippy::expect_used, reason = "test fixtures")]

use std::f64::consts::PI;

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::error::KernelError;
use cadio_kernel::fillet_four::four_top_edges_volume;
use cadio_kernel::fillet_four_body;
use cadio_kernel::fuse::general_fuse;
use cadio_kernel::mass;
use cadio_kernel::pcurve;
use cadio_kernel::revolve::{plane_for, revolve, ring_profile};
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Axis, Body, CurveDef, Plane, Point3, Profile, SurfaceDef, Tolerance, Vector3};

fn vertical_cylinder(cx: f64, cy: f64, z0: f64, z1: f64, radius: f64) -> Body {
    let mid_z = 0.5 * (z0 + z1);
    let half = 0.5 * (z1 - z0);
    extrude_on(
        &Profile::circle(radius),
        Plane::new(
            Point3::new(cx, cy, mid_z),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(half),
        Limit::offset(half),
        Tolerance::default(),
    )
    .expect("vertical cylinder")
}

/// Exact area of intersection of two circles of radii `r1`, `r2` with centre distance `d`.
fn circle_overlap_area(r1: f64, r2: f64, d: f64) -> f64 {
    if d >= r1 + r2 {
        return 0.0;
    }
    if d <= (r1 - r2).abs() {
        let small = r1.min(r2);
        return PI * small * small;
    }
    let a1 = ((d * d + r1 * r1 - r2 * r2) / (2.0 * d * r1))
        .clamp(-1.0, 1.0)
        .acos();
    let a2 = ((d * d + r2 * r2 - r1 * r1) / (2.0 * d * r2))
        .clamp(-1.0, 1.0)
        .acos();
    let lens = 0.5 * ((-d + r1 + r2) * (d + r1 - r2) * (d - r1 + r2) * (d + r1 + r2)).sqrt();
    r1 * r1 * a1 + r2 * r2 * a2 - lens
}

/// Composite Simpson quadrature of a smooth 1D function over `[a, b]` with `2n` panels.
fn simpson(a: f64, b: f64, half_steps: usize, f: impl Fn(f64) -> f64) -> f64 {
    let n = half_steps * 2;
    let h = (b - a) / n as f64;
    let mut sum = f(a) + f(b);
    for i in 1..n {
        let x = a + h * i as f64;
        sum += if i % 2 == 0 { 2.0 } else { 4.0 } * f(x);
    }
    sum * h / 3.0
}

/// Exact volume of a revolved frustum (`inner`, `outer`, `top`, `height`) minus a vertical
/// cylinder of radius `cyl_r` at radial offset `offset` from the frustum axis.
fn exact_frustum_minus_cylinder_volume(
    inner: f64,
    outer: f64,
    top: f64,
    height: f64,
    offset: f64,
    cyl_r: f64,
) -> f64 {
    let frustum_vol = (PI * height / 3.0) * (outer * outer + outer * top + top * top)
        - PI * inner * inner * height;
    let removed = simpson(0.0, height, 200, |z| {
        let r_out = outer + (top - outer) * (z / height);
        circle_overlap_area(r_out, cyl_r, offset) - circle_overlap_area(inner, cyl_r, offset)
    });
    frustum_vol - removed
}

fn assert_valid_closed_solid(body: &Body, tol: Tolerance, label: &str) -> f64 {
    validate(body).unwrap_or_else(|err| panic!("{label}: validate failed: {err:?}"));
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let surface = body.surface(face.surface).expect("face surface");
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            let edge = body.edge(coedge.edge).expect("coedge edge");
            let curve = body.curve(edge.curve).expect("edge curve");
            let pc = coedge.pcurve.as_ref().unwrap_or_else(|| {
                panic!(
                    "{label}: face {} edge {} missing pcurve",
                    face.id.value(),
                    edge.id.value()
                )
            });
            assert!(
                pcurve::agrees(surface, curve, pc, edge.tolerance.linear()),
                "{label}: face {} edge {} pcurve disagrees with 3D curve",
                face.id.value(),
                edge.id.value()
            );
        }
    }
    let tris =
        tessellate(body, tol).unwrap_or_else(|err| panic!("{label}: tessellate failed: {err:?}"));
    assert!(is_closed(&tris), "{label}: tessellated mesh is not closed");
    mesh_volume(&tris)
}

#[test]
fn cylinder_seam_pcurve_agrees_on_cylinders_and_diagonal_plane() {
    let body = fillet_four_body::body(40.0, 40.0, 20.0, 5.0).expect("fillet_four");
    let mut seam_coedges = 0usize;
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let surface = body.surface(face.surface).expect("surface");
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            let edge = body.edge(coedge.edge).expect("edge");
            let curve = body.curve(edge.curve).expect("curve");
            if matches!(curve, CurveDef::CylinderSeam { .. }) {
                let pc = pcurve::curve_on(surface, curve)
                    .expect("CylinderSeam must produce a pcurve on its carrying cylinder");
                for step in 0..=100 {
                    let t = step as f64 / 100.0;
                    let uv = pc.point_at(t);
                    let on_surf = pcurve::point_at(surface, (uv.x, uv.y)).expect("surface point");
                    let err = on_surf.distance(curve.point_at(t));
                    assert!(
                        err <= 1e-7,
                        "CylinderSeam pcurve error {err:e} at t={t} on {surface:?}"
                    );
                }
                seam_coedges += 1;
            }
        }
    }
    assert_eq!(
        seam_coedges, 8,
        "four corner seams times two adjacent faces"
    );

    // Equal-radius perpendicular intersecting cylinders meet along a planar ellipse in the
    // diagonal plane x - y = 0; `pcurve::curve_on` must also state it on that plane and refuse
    // an off-plane surface.
    let seam = body
        .curves
        .iter()
        .find(|c| {
            matches!(c, CurveDef::CylinderSeam { .. })
                && c.point_at(0.0).distance(Point3::new(0.0, 0.0, 15.0)) <= 1e-6
        })
        .expect("c0-t0 seam");
    let diag_plane = SurfaceDef::plane(
        Point3::new(0.0, 0.0, 15.0),
        Vector3::new(1.0, -1.0, 0.0)
            .normalized()
            .expect("unit diagonal normal"),
    );
    let plane_pc = pcurve::curve_on(&diag_plane, seam)
        .expect("planar CylinderSeam must produce a pcurve on its diagonal plane");
    for step in 0..=50 {
        let t = step as f64 / 50.0;
        let uv = plane_pc.point_at(t);
        let on_plane = pcurve::point_at(&diag_plane, (uv.x, uv.y)).expect("plane point");
        assert!(on_plane.distance(seam.point_at(t)) <= 1e-7);
    }
    let off_plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    assert!(
        pcurve::curve_on(&off_plane, seam).is_none(),
        "CylinderSeam not lying on a plane must return None"
    );
}

#[test]
fn fillet_cross_cut_and_union_across_blend_edge_preserve_exact_volume() {
    let tol = Tolerance::default();
    let filleted = fillet_four_body::body(40.0, 40.0, 20.0, 5.0).expect("fillet_four");
    let v_filleted = four_top_edges_volume(40.0, 40.0, 20.0, 5.0);

    // Exact removed volume for vertical cylinder R=8 at (18, 0) cutting the y=0 fillet (r=5, h=20):
    // Since x in [10, 26] stays strictly inside the straight blend [5, 35], at each y in [0, 8]
    // the chord width is 2*sqrt(64 - y^2) and height is 15 + sqrt(25 - (5 - y)^2) for y <= 5,
    // else 20.
    let v_removed_blend = simpson(0.0, 5.0, 250, |y| {
        let chord = 2.0 * (64.0 - y * y).sqrt();
        let h = 15.0 + (25.0 - (5.0 - y) * (5.0 - y)).sqrt();
        chord * h
    }) + simpson(5.0, 8.0, 150, |y| 2.0 * (64.0 - y * y).sqrt() * 20.0);
    let expected_cut = v_filleted - v_removed_blend;
    let cyl_vol = PI * 8.0 * 8.0 * 40.0;
    let expected_union = expected_cut + cyl_vol;

    for (label, z0, z1) in [
        ("coplanar_top_z20", -20.0, 20.0),
        ("through_z_minus10_30", -10.0, 30.0),
    ] {
        let cyl = vertical_cylinder(18.0, 0.0, z0, z1, 8.0);
        let cut = general_fuse(&filleted, &cyl, BooleanOperation::Removal, tol)
            .unwrap_or_else(|e| panic!("fillet_cross_cut {label}: {e}"));
        let cut_mesh_vol = assert_valid_closed_solid(&cut.body, tol, &format!("cut {label}"));
        let cut_exact_vol = mass::volume(&cut.body);
        assert!(
            (cut_exact_vol - expected_cut).abs() <= 0.05,
            "cut {label}: mass volume {cut_exact_vol:.4} != expected {expected_cut:.4}"
        );
        assert!(
            (cut_mesh_vol - expected_cut).abs() <= 15.0,
            "cut {label}: mesh volume {cut_mesh_vol:.4} far from expected {expected_cut:.4}"
        );

        let joined = general_fuse(&filleted, &cyl, BooleanOperation::Union, tol)
            .unwrap_or_else(|e| panic!("fillet_cross_union {label}: {e}"));
        let union_mesh_vol =
            assert_valid_closed_solid(&joined.body, tol, &format!("union {label}"));
        let union_exact_vol = mass::volume(&joined.body);
        assert!(
            (union_exact_vol - expected_union).abs() <= 0.05,
            "union {label}: mass volume {union_exact_vol:.4} != expected {expected_union:.4}"
        );
        assert!(
            (union_mesh_vol - expected_union).abs() <= 20.0,
            "union {label}: mesh volume {union_mesh_vol:.4} far from expected {expected_union:.4}"
        );
    }
}

#[test]
fn fillet_four_cut_and_union_crossing_cylinder_seam_corners() {
    let tol = Tolerance::default();
    let filleted = fillet_four_body::body(40.0, 40.0, 20.0, 5.0).expect("fillet_four");
    let v_filleted = four_top_edges_volume(40.0, 40.0, 20.0, 5.0);

    for (label, cx, cy, r) in [
        ("seam_c0_5_5_R4", 5.0, 5.0, 4.0),
        ("seam_c0_3_0_R5", 3.0, 0.0, 5.0),
        ("seam_c1_37_3_R5", 37.0, 3.0, 5.0),
    ] {
        let cyl = vertical_cylinder(cx, cy, -10.0, 30.0, r);
        let cyl_vol = PI * r * r * 40.0;

        let cut = general_fuse(&filleted, &cyl, BooleanOperation::Removal, tol)
            .unwrap_or_else(|e| panic!("{label} cut: {e}"));
        assert_valid_closed_solid(&cut.body, tol, &format!("{label} cut"));
        let v_cut = mass::volume(&cut.body);

        let joined = general_fuse(&filleted, &cyl, BooleanOperation::Union, tol)
            .unwrap_or_else(|e| panic!("{label} union: {e}"));
        assert_valid_closed_solid(&joined.body, tol, &format!("{label} union"));
        let v_union = mass::volume(&joined.body);

        // Inclusion-exclusion: V(A \ B) + V(B) == V(A U B), and 0 < V(A \ B) < V(A).
        assert!(
            v_cut > 0.0 && v_cut < v_filleted,
            "{label}: cut volume {v_cut} out of range (0, {v_filleted})"
        );
        assert!(
            ((v_cut + cyl_vol) - v_union).abs() <= 0.1,
            "{label}: V(A\\B)+V(B) = {:.4} != V(AUB) = {:.4}",
            v_cut + cyl_vol,
            v_union
        );
    }
}

#[test]
fn eccentric_hollow_frustum_cuts_preserve_closed_manifold_and_exact_volume() {
    let tol = Tolerance::default();
    let hollow_frustum = revolve(
        &ring_profile(5.0, 20.0, 15.0, 40.0),
        plane_for(Axis::Z),
        Axis::Z,
        tol,
    )
    .expect("hollow frustum");

    for (label, cx, cy, r) in [
        ("hollow_frustum_x10_R4", 10.0, 0.0, 4.0),
        ("hollow_frustum_x11_R8", 11.0, 0.0, 8.0),
        ("hollow_frustum_x12_5_R8", 12.5, 0.0, 8.0),
        ("hollow_frustum_y12_5_R8", 0.0, 12.5, 8.0),
        ("hollow_frustum_x14_R8", 14.0, 0.0, 8.0),
    ] {
        let cyl = vertical_cylinder(cx, cy, -10.0, 50.0, r);
        let res = general_fuse(&hollow_frustum, &cyl, BooleanOperation::Removal, tol)
            .unwrap_or_else(|e| panic!("{label}: {e}"));
        let mesh_vol = assert_valid_closed_solid(&res.body, tol, label);
        let expected = exact_frustum_minus_cylinder_volume(5.0, 20.0, 15.0, 40.0, cx.hypot(cy), r);
        assert!(
            (mesh_vol - expected).abs() <= expected * 0.01,
            "{label}: mesh volume {mesh_vol:.4} deviates >1% from expected {expected:.4}"
        );
        if matches!(label, "hollow_frustum_x10_R4" | "hollow_frustum_x12_5_R8") {
            let exact_vol = mass::volume(&res.body);
            assert!(
                (exact_vol - expected).abs() <= 0.1,
                "{label}: mass volume {exact_vol:.4} != expected {expected:.4}"
            );
        }
    }
}

#[test]
fn eccentric_solid_frustum_and_revolved_bore_cuts_preserve_closed_manifold_and_exact_volume() {
    let tol = Tolerance::default();
    let solid_frustum = revolve(
        &ring_profile(0.0, 20.0, 15.0, 40.0),
        plane_for(Axis::Z),
        Axis::Z,
        tol,
    )
    .expect("solid frustum");
    let revolved_bore = revolve(
        &ring_profile(5.0, 20.0, 20.0, 40.0),
        plane_for(Axis::Z),
        Axis::Z,
        tol,
    )
    .expect("revolved bore");

    struct EccentricCase<'a> {
        label: &'a str,
        stock: &'a Body,
        inner: f64,
        outer: f64,
        top: f64,
        cx: f64,
        cy: f64,
        r: f64,
        check_exact_mass: bool,
    }
    let cases = [
        EccentricCase {
            label: "solid_frustum_x11_R8",
            stock: &solid_frustum,
            inner: 0.0,
            outer: 20.0,
            top: 15.0,
            cx: 11.0,
            cy: 0.0,
            r: 8.0,
            check_exact_mass: false,
        },
        EccentricCase {
            label: "solid_frustum_x12_5_R8",
            stock: &solid_frustum,
            inner: 0.0,
            outer: 20.0,
            top: 15.0,
            cx: 12.5,
            cy: 0.0,
            r: 8.0,
            check_exact_mass: true,
        },
        EccentricCase {
            label: "solid_frustum_x14_R8",
            stock: &solid_frustum,
            inner: 0.0,
            outer: 20.0,
            top: 15.0,
            cx: 14.0,
            cy: 0.0,
            r: 8.0,
            check_exact_mass: false,
        },
        EccentricCase {
            label: "revolved_bore_x12_5_R8",
            stock: &revolved_bore,
            inner: 5.0,
            outer: 20.0,
            top: 20.0,
            cx: 12.5,
            cy: 0.0,
            r: 8.0,
            check_exact_mass: false,
        },
        EccentricCase {
            label: "revolved_bore_x14_R8",
            stock: &revolved_bore,
            inner: 5.0,
            outer: 20.0,
            top: 20.0,
            cx: 14.0,
            cy: 0.0,
            r: 8.0,
            check_exact_mass: true,
        },
    ];

    for case in cases {
        let EccentricCase {
            label,
            stock,
            inner,
            outer,
            top,
            cx,
            cy,
            r,
            check_exact_mass,
        } = case;
        let cyl = vertical_cylinder(cx, cy, -10.0, 50.0, r);
        let res = general_fuse(stock, &cyl, BooleanOperation::Removal, tol)
            .unwrap_or_else(|e| panic!("{label}: {e}"));
        let mesh_vol = assert_valid_closed_solid(&res.body, tol, label);
        let expected =
            exact_frustum_minus_cylinder_volume(inner, outer, top, 40.0, cx.hypot(cy), r);
        assert!(
            (mesh_vol - expected).abs() <= expected * 0.01,
            "{label}: mesh volume {mesh_vol:.4} deviates >1% from expected {expected:.4}"
        );
        if check_exact_mass {
            let exact_vol = mass::volume(&res.body);
            assert!(
                (exact_vol - expected).abs() <= 0.1,
                "{label}: mass volume {exact_vol:.4} != expected {expected:.4}"
            );
        }
    }
}

#[test]
fn eccentric_revolved_frustum_point_tangency_pinch_is_refused_semantically() {
    // At offset d = 12 with cylinder R = 8 on a frustum whose base outer radius is 20 and top
    // radius is 15, d + R == 20 produces exact single-point tangency at z = 0 while breaking out
    // of the tapered cone for all z > 0. The two solid wedges meet only at one pinch vertex
    // ((20, 0, 0) on-seam or (0, 20, 0) off-seam), which is mathematically non-manifold.
    let tol = Tolerance::default();
    let hollow = revolve(
        &ring_profile(5.0, 20.0, 15.0, 40.0),
        plane_for(Axis::Z),
        Axis::Z,
        tol,
    )
    .expect("hollow frustum");
    let solid = revolve(
        &ring_profile(0.0, 20.0, 15.0, 40.0),
        plane_for(Axis::Z),
        Axis::Z,
        tol,
    )
    .expect("solid frustum");

    for (label, stock, cx, cy) in [
        ("hollow_on_seam_x12", &hollow, 12.0, 0.0),
        ("hollow_off_seam_y12", &hollow, 0.0, 12.0),
        ("solid_on_seam_x12", &solid, 12.0, 0.0),
        ("solid_off_seam_y12", &solid, 0.0, 12.0),
    ] {
        let cyl = vertical_cylinder(cx, cy, -10.0, 50.0, 8.0);
        let err = general_fuse(stock, &cyl, BooleanOperation::Removal, tol).expect_err(&format!(
            "{label} must refuse the non-manifold pinch vertex"
        ));
        match &err {
            KernelError::Unsupported { reason, .. } => {
                assert!(
                    reason.contains("non-manifold pinch vertex"),
                    "{label}: expected typed pinch-vertex refusal, got: {reason}"
                );
            }
            other => panic!("{label}: expected KernelError::Unsupported, got {other:?}"),
        }
    }
}
