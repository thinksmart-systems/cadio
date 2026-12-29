//! Exact Stokes'/Green's-theorem surface area and divergence volume integrals for arbitrarily
//! trimmed `SurfaceDef::Sphere` faces (including non-circular B-spline intersection trims and
//! seam-bridged multi-rim belts).

use super::torus::spatial_steps;
use super::*;

/// Pick a unit polar axis `e3` bounded strictly away from every sampled boundary point on `face`,
/// eliminating chart pole singularities (`rho -> 0`) regardless of where the trim sits on the sphere.
fn choose_polar_frame(
    body: &Body,
    face: &Face,
    centre: Point3,
    radius: f64,
) -> Option<(Vector3, Vector3, Vector3)> {
    const INV_SQRT3: f64 = 0.577_350_269_189_625_8;
    const CANDIDATES: [Vector3; 7] = [
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(INV_SQRT3, INV_SQRT3, INV_SQRT3),
        Vector3::new(-INV_SQRT3, INV_SQRT3, INV_SQRT3),
        Vector3::new(INV_SQRT3, -INV_SQRT3, INV_SQRT3),
        Vector3::new(INV_SQRT3, INV_SQRT3, -INV_SQRT3),
    ];

    let mut offsets: Vec<Vector3> = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let edge = body.edge(coedge.edge)?;
            let curve = body.curve(edge.curve)?;
            for step in 0..=8 {
                let pt = curve.point_at(step as f64 / 8.0);
                offsets.push(pt - centre);
            }
        }
    }
    if offsets.is_empty() {
        return None;
    }

    let mut best_axis = CANDIDATES[0];
    let mut best_min_rho = -1.0_f64;
    for axis in CANDIDATES {
        let min_rho = offsets
            .iter()
            .map(|off| off.cross(axis).length())
            .fold(f64::INFINITY, f64::min);
        if min_rho > best_min_rho {
            best_min_rho = min_rho;
            best_axis = axis;
        }
    }
    if best_min_rho <= radius * 1e-6 {
        return None;
    }
    let (e1, e2) = CurveDef::basis(best_axis);
    Some((e1, e2, best_axis))
}

/// Exact `(area, forward_volume_term)` for an arbitrarily trimmed spherical face via Stokes'
/// theorem on `S² \ {±e3}` integrated over the face's spatial coedges with 16-point Gauss-Legendre
/// quadrature.
///
/// On `S(u, v) = C + R (cos v cos u e1 + cos v sin u e2 + sin v e3)`:
/// - `dA = R² cos v du dv` -> primitive `F_A(u, v) = -R² sin v` (`-∂_v F_A = R² cos v`).
/// - `n_x dA = R² cos² v cos u du dv` -> `F_x = -½ R² (v + sin v cos v) cos u`.
/// - `n_y dA = R² cos² v sin u du dv` -> `F_y = -½ R² (v + sin v cos v) sin u`.
/// - `n_z dA = R² cos v sin v du dv` -> `F_z = +½ R² cos² v`.
///
/// Because `F_x`, `F_y`, `F_z` vanish in the integral around both poles `v = ±π/2` and the closed
/// sphere has zero net normal flux, `N = ∬ n dA` needs zero pole correction. For area, total
/// polar winding `W = round(Σ Δu / 2π)` contributes `|W| · 2π R²`, resolved modulo `4π R²`.
pub(super) fn sphere_trimmed_integrals(
    body: &Body,
    face: &Face,
    centre: Point3,
    radius: f64,
) -> Option<(f64, f64)> {
    if !(radius.is_finite() && radius > 0.0) || face.loops.is_empty() {
        return None;
    }
    let (e1, e2, e3) = choose_polar_frame(body, face, centre, radius)?;
    let r2 = radius * radius;
    let half_r2 = 0.5 * r2;
    let tau = std::f64::consts::TAU;
    let full_sphere_area = 2.0 * tau * r2;
    let dir = face.sense.sign();

    let mut total_du = 0.0_f64;
    let mut area_raw = 0.0_f64;
    let mut nx_raw = 0.0_f64;
    let mut ny_raw = 0.0_f64;
    let mut nz_raw = 0.0_f64;

    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            spatial_steps(body, coedge, |point, step| {
                let off = point - centre;
                let x = off.dot(e1);
                let y = off.dot(e2);
                let z = off.dot(e3);
                let rho2 = x * x + y * y;
                if rho2 <= (radius * 1e-9).powi(2) {
                    return None;
                }
                let rho = rho2.sqrt();
                let dx = step.dot(e1);
                let dy = step.dot(e2);
                let du = (x * dy - y * dx) / rho2;

                let sin_v = (z / radius).clamp(-1.0, 1.0);
                let cos_v = (rho / radius).clamp(0.0, 1.0);
                let v = z.atan2(rho);

                total_du += du;
                area_raw += (-r2 * sin_v) * du;

                let lat = v + sin_v * cos_v;
                nx_raw += -half_r2 * lat * (x / rho) * du;
                ny_raw += -half_r2 * lat * (y / rho) * du;
                nz_raw += half_r2 * cos_v * cos_v * du;
                Some(())
            })?;
        }
    }

    let winding = (dir * total_du / tau).round();
    if (dir * total_du / tau - winding).abs() > 1e-3 {
        return None;
    }
    let area = (dir * area_raw + winding.abs() * (tau * r2)).rem_euclid(full_sphere_area);
    let area = if area <= 1e-12 * r2 { 0.0 } else { area };
    let normal_integral = e1 * (dir * nx_raw) + e2 * (dir * ny_raw) + e3 * (dir * nz_raw);
    let volume_term = (Vector3::from(centre).dot(normal_integral) + radius * area) / 3.0;
    if !(area.is_finite() && volume_term.is_finite()) {
        return None;
    }
    Some((area, volume_term))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_model::{
        BodyKind, Builder, Coedge, CurveRef, Edge, Loop, NurbsCurve, Shell, SurfaceRef, Tolerance,
        Vertex,
    };

    /// Build a sphere face bounded by a non-circular cubic NURBS latitude belt (mimicking an
    /// off-axis cylinder-sphere intersection curve) and verify exact Stokes' theorem area & volume.
    #[test]
    fn trimmed_sphere_stokes_matches_analytical_belt_and_avoids_poles() {
        let r = 10.0_f64;
        let z_lo = -4.0_f64;
        let z_hi = 6.0_f64;
        let r_lo = (r * r - z_lo * z_lo).sqrt();
        let r_hi = (r * r - z_hi * z_hi).sqrt();

        // Fit the bottom and top circles as cubic NURBS curves so `sphere_belt_terms` and
        // `spherical_arc_terms` (which only accept `CurveDef::Circle`) both return `None` and
        // exercise `sphere_trimmed_integrals` directly.
        let make_nurbs_rim = |rad: f64, z: f64, ccw: bool| -> CurveDef {
            let sign = if ccw { 1.0 } else { -1.0 };
            let curve = crate::nurbs_ops::fit_cubic_curve(
                |t| {
                    let a = sign * std::f64::consts::TAU * t;
                    Point3::new(rad * a.cos(), rad * a.sin(), z)
                },
                1e-5,
                64,
            )
            .expect("fit rim");
            CurveDef::Nurbs(
                NurbsCurve::new(curve.degree, curve.control, curve.weights, curve.knots)
                    .expect("valid rim nurbs"),
            )
        };

        let mut b = Builder::new();
        let tol = Tolerance::default();
        let body_id = b.id();
        let v_lo = b.id();
        let v_hi = b.id();
        let e_lo = b.id();
        let e_hi = b.id();
        let f_id = b.id();
        let c_lo = make_nurbs_rim(r_lo, z_lo, true);
        let c_hi = make_nurbs_rim(r_hi, z_hi, false);
        let body = Body {
            id: body_id,
            kind: BodyKind::Sheet,
            tolerance: tol,
            vertices: vec![
                Vertex {
                    id: v_lo,
                    point: Point3::new(r_lo, 0.0, z_lo),
                    tolerance: tol,
                },
                Vertex {
                    id: v_hi,
                    point: Point3::new(r_hi, 0.0, z_hi),
                    tolerance: tol,
                },
            ],
            edges: vec![
                Edge {
                    id: e_lo,
                    vertices: [v_lo, v_lo],
                    curve: CurveRef(0),
                    tolerance: tol,
                },
                Edge {
                    id: e_hi,
                    vertices: [v_hi, v_hi],
                    curve: CurveRef(1),
                    tolerance: tol,
                },
            ],
            curves: vec![c_lo, c_hi],
            surfaces: vec![SurfaceDef::Sphere {
                centre: Point3::new(0.0, 0.0, 0.0),
                radius: r,
            }],
            shells: vec![Shell::new(vec![Face {
                id: f_id,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![
                    Loop::outer(vec![Coedge {
                        edge: e_lo,
                        sense: Sense::Forward,
                        pcurve: None,
                    }]),
                    Loop::outer(vec![Coedge {
                        edge: e_hi,
                        sense: Sense::Forward,
                        pcurve: None,
                    }]),
                ],
                domain: None,
                tolerance: tol,
            }])],
            sweep: None,
        };
        // Shift vertices & curves to match the translated centre `(2, -3, 5)` so the centre-dot-N
        // volume term is also exercised non-trivially.
        let body = body.translated([2.0, -3.0, 5.0]);
        let face = &body.shells[0].faces[0];
        let (area, vol_term) =
            sphere_trimmed_integrals(&body, face, Point3::new(2.0, -3.0, 5.0), r)
                .expect("stokes integral succeeds");

        let expected_area = 2.0 * std::f64::consts::PI * r * (z_hi - z_lo);
        let expected_nz = std::f64::consts::PI * (z_hi * z_hi - z_lo * z_lo);
        let expected_vol = (5.0 * expected_nz + r * expected_area) / 3.0;
        assert!(
            (area - expected_area).abs() <= 1e-4,
            "area {area} vs expected {expected_area}"
        );
        assert!(
            (vol_term - expected_vol).abs() <= 1e-4,
            "vol_term {vol_term} vs expected {expected_vol}"
        );

        // Also close the multi-loop translated sphere belt with two planar end caps and verify
        // `mass::try_volume` & `mass::try_area` dispatch through `sphere_trimmed_integrals`
        // (matching exact spherical-segment volume including the `centre · N` shift).
        let mut closed = body;
        let f_lo = b.id();
        let f_hi = b.id();
        let p_lo = SurfaceRef(closed.surfaces.len());
        closed.surfaces.push(SurfaceDef::Plane {
            origin: Point3::new(2.0, -3.0, 5.0 + z_lo),
            normal: Vector3::new(0.0, 0.0, -1.0),
        });
        let p_hi = SurfaceRef(closed.surfaces.len());
        closed.surfaces.push(SurfaceDef::Plane {
            origin: Point3::new(2.0, -3.0, 5.0 + z_hi),
            normal: Vector3::new(0.0, 0.0, 1.0),
        });
        closed.shells[0].faces.push(Face {
            id: f_lo,
            surface: p_lo,
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![Coedge {
                edge: e_lo,
                sense: Sense::Reversed,
                pcurve: None,
            }])],
            domain: None,
            tolerance: tol,
        });
        closed.shells[0].faces.push(Face {
            id: f_hi,
            surface: p_hi,
            sense: Sense::Forward,
            loops: vec![Loop::outer(vec![Coedge {
                edge: e_hi,
                sense: Sense::Reversed,
                pcurve: None,
            }])],
            domain: None,
            tolerance: tol,
        });
        closed.kind = BodyKind::Solid;

        let expected_solid_vol = std::f64::consts::PI
            * ((r * r * z_hi - z_hi.powi(3) / 3.0) - (r * r * z_lo - z_lo.powi(3) / 3.0));
        let expected_solid_area =
            expected_area + std::f64::consts::PI * (r_lo * r_lo + r_hi * r_hi);
        let got_vol = crate::mass::try_volume(&closed).expect("multi-loop sphere try_volume");
        let got_area = crate::mass::try_area(&closed).expect("multi-loop sphere try_area");
        assert!(
            (got_vol - expected_solid_vol).abs() <= 1e-2,
            "multi-loop translated sphere try_volume {got_vol} vs expected {expected_solid_vol}"
        );
        assert!(
            (got_area - expected_solid_area).abs() <= 1e-2,
            "multi-loop translated sphere try_area {got_area} vs expected {expected_solid_area}"
        );
    }
}
