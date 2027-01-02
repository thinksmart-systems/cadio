//! Trimmed `SurfaceDef::Revolution` area and divergence volume integrals via Green's theorem.
//!
//! By axial symmetry about `axis`, the surface normal `p_u × p_v` at angle `u` is simply the
//! meridian normal `n_0(v) = (axis × (g(v) - O)) × g'(v)` rotated by `u` about `axis`:
//! - Area density `|p_u × p_v| = |n_0(v)|` is independent of `u`.
//! - Volume flux density `(1/3) p · (p_u × p_v)` is a 1-harmonic trigonometric polynomial in `u`:
//!   `c_0(v) + c_c(v) cos(u) + c_s(v) sin(u)`.
//!
//! Therefore the `u`-antiderivatives `G_A(u, v)` and `G_V(u, v)` are closed-form elementary
//! functions, enabling exact Green's-theorem boundary integration `∮ G(u, v) dv` for arbitrary
//! trimmed patches (including curved spline trims, seam-split loops, holes, and `v`-winding bends)
//! and exact `v`-primitive integration `∮ (-F(u, v) du)` for seam-free `u`-winding periodic bands.

use std::f64::consts::TAU;

use cadio_model::{Body, CurveDef, Face, Point3, SurfaceDef, Vector3};

use super::torus::{GAUSS16, spatial_steps};
use crate::surface_eval::{SurfaceEval, generator_derivatives};

/// Exact area and divergence volume term `(1/3) ∬ p · (p_u × p_v) du dv` for a
/// `SurfaceDef::Revolution` face.
pub(super) fn revolution_integrals(
    body: &Body,
    face: &Face,
    axis_origin: Point3,
    axis_dir: Vector3,
    generator: &CurveDef,
) -> (f64, f64) {
    let Some(axis) = axis_dir.normalized() else {
        return (f64::NAN, f64::NAN);
    };
    let surface = SurfaceDef::Revolution {
        axis_origin,
        axis_dir: axis,
        generator: Box::new(generator.clone()),
    };
    if face.loops.is_empty() || face.is_pure_seam_loop() {
        let domain = crate::tessellate::stated_domain(&surface, face);
        return revolution_box_integrals(axis_origin, axis, generator, domain);
    }
    revolution_trimmed_integrals(body, face, &surface, axis_origin, axis, generator)
}

/// Evaluate `(area_density, c0, cc, cs)` at normalized generator parameter `v` in `[0, 1]`.
///
/// Satisfies:
/// - `|p_u × p_v| = area_density`
/// - `(1/3) p(u, v) · (p_u × p_v) = c0 + cc * cos(u) + cs * sin(u)`
#[inline]
fn meridian_coefficients(
    axis_origin: Point3,
    axis: Vector3,
    generator: &CurveDef,
    v: f64,
) -> (f64, f64, f64, f64) {
    let offset = generator.point_at(v) - axis_origin;
    let (tangent, _) = generator_derivatives(generator, v);
    let n0 = axis.cross(offset).cross(tangent);
    let area_density = n0.length();
    let o = Vector3::from(axis_origin);
    let n_a = axis.dot(n0);
    let n_perp = n0 - axis * n_a;
    let c0 = (offset.dot(n0) + o.dot(axis) * n_a) / 3.0;
    let cc = o.dot(n_perp) / 3.0;
    let cs = o.dot(axis.cross(n0)) / 3.0;
    (area_density, c0, cc, cs)
}

/// Smooth `[a, b]` sub-intervals in normalized generator parameter `[0, 1]` spanning `[v0, v1]`.
fn generator_v_panels(generator: &CurveDef, v0: f64, v1: f64) -> Vec<(f64, f64)> {
    let (lo, hi) = if v0 <= v1 { (v0, v1) } else { (v1, v0) };
    if (hi - lo) <= 1e-15 {
        return Vec::new();
    }
    let mut breaks = Vec::new();
    breaks.push(lo);
    if let CurveDef::Nurbs(spline) = generator {
        let [k0, k1] = spline.domain();
        let k_span = k1 - k0;
        if k_span > 1e-15 {
            for &k in &spline.knots {
                let v = (k - k0) / k_span;
                if v > lo + 1e-12
                    && v < hi - 1e-12
                    && breaks.last().is_none_or(|&prev| v - prev > 1e-12)
                {
                    breaks.push(v);
                }
            }
        }
    } else if matches!(
        generator,
        CurveDef::Circle { .. } | CurveDef::Ellipse { .. }
    ) {
        // Subdivide full/partial conic generators into 4 smooth panels for 16-pt Gauss-Legendre.
        for i in 1..4 {
            let v = lo + (hi - lo) * (i as f64 / 4.0);
            breaks.push(v);
        }
    }
    breaks.push(hi);
    breaks.windows(2).map(|w| (w[0], w[1])).collect()
}

/// Integrate `(area_density, c0, cc, cs)` along normalized generator parameter `v` from `v0` to `v1`.
fn integrate_meridian_v(
    axis_origin: Point3,
    axis: Vector3,
    generator: &CurveDef,
    v0: f64,
    v1: f64,
    closed_v: bool,
) -> (f64, f64, f64, f64) {
    if (v1 - v0).abs() <= 1e-15 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let sign = if v1 >= v0 { 1.0 } else { -1.0 };
    let (lo, hi) = if v1 >= v0 { (v0, v1) } else { (v1, v0) };
    let mut sum_a = 0.0;
    let mut sum_c0 = 0.0;
    let mut sum_cc = 0.0;
    let mut sum_cs = 0.0;

    let mut integrate_unit_segment = |a: f64, b: f64| {
        for (p0, p1) in generator_v_panels(generator, a, b) {
            let half = 0.5 * (p1 - p0);
            let mid = 0.5 * (p0 + p1);
            for (node, weight) in GAUSS16 {
                let v = mid + half * node;
                let w = weight * half;
                let (da, c0, cc, cs) = meridian_coefficients(axis_origin, axis, generator, v);
                sum_a += da * w;
                sum_c0 += c0 * w;
                sum_cc += cc * w;
                sum_cs += cs * w;
            }
        }
    };

    if closed_v {
        // Split across integer wrap boundaries so every sub-segment maps cleanly into [0, 1].
        let mut cur = lo;
        while cur < hi - 1e-15 {
            let base = cur.floor();
            let next = (base + 1.0).min(hi);
            integrate_unit_segment((cur - base).clamp(0.0, 1.0), (next - base).clamp(0.0, 1.0));
            cur = next;
        }
    } else {
        integrate_unit_segment(lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0));
    }

    (sign * sum_a, sign * sum_c0, sign * sum_cc, sign * sum_cs)
}

/// Exact area and divergence volume term over a rectangular parameter box `[u0, u1] × [v0, v1]`.
fn revolution_box_integrals(
    axis_origin: Point3,
    axis: Vector3,
    generator: &CurveDef,
    domain: cadio_model::Domain,
) -> (f64, f64) {
    let closed_v = generator.point_at(0.0).distance(generator.point_at(1.0)) <= 1e-7;
    let (sum_a, sum_c0, sum_cc, sum_cs) =
        integrate_meridian_v(axis_origin, axis, generator, domain.v0, domain.v1, closed_v);
    let du = domain.u1 - domain.u0;
    let area = (du * sum_a).abs();
    let vol = sum_c0 * du + sum_cc * (domain.u1.sin() - domain.u0.sin())
        - sum_cs * (domain.u1.cos() - domain.u0.cos());
    (area, vol)
}

struct RevContext<'a> {
    surface: &'a SurfaceDef,
    axis_origin: Point3,
    axis: Vector3,
    generator: &'a CurveDef,
    closed_v: bool,
    tol: f64,
}

/// Find the generator parameter `v` closest to `(radial, along)` near `seed_v` (or globally if needed).
fn project_revolution_point(
    ctx: &RevContext<'_>,
    point: Point3,
    prev_u: Option<f64>,
    prev_v: Option<f64>,
) -> Option<(f64, f64, bool)> {
    let RevContext {
        surface,
        axis_origin,
        axis,
        generator,
        closed_v,
        tol,
    } = *ctx;
    let offset = point - axis_origin;
    let along = offset.dot(axis);
    let across = offset - axis * along;
    let radial = across.length();
    let on_axis = radial <= 1e-12;

    let v_raw = if let Some(seed) = prev_v {
        // Local golden-section search in a small window around the previous station prevents
        // branch jumping on self-folding or closed generators and avoids full-curve rescanning.
        let squared = |v: f64| {
            let vv = if closed_v {
                v.rem_euclid(1.0)
            } else {
                v.clamp(0.0, 1.0)
            };
            let go = generator.point_at(vv) - axis_origin;
            let gh = go.dot(axis);
            let gr = (go - axis * gh).length();
            (gr - radial) * (gr - radial) + (gh - along) * (gh - along)
        };
        let win = 0.05;
        let (mut lo, mut hi) = if closed_v {
            (seed - win, seed + win)
        } else {
            ((seed - win).max(0.0), (seed + win).min(1.0))
        };
        const RATIO: f64 = 0.618_033_988_749_894_8;
        let mut c = hi - RATIO * (hi - lo);
        let mut d = lo + RATIO * (hi - lo);
        let (mut fc, mut fd) = (squared(c), squared(d));
        for _ in 0..50 {
            if hi - lo <= 1e-15 * (1.0 + lo.abs() + hi.abs()) {
                break;
            }
            if fc < fd {
                hi = d;
                d = c;
                fd = fc;
                c = hi - RATIO * (hi - lo);
                fc = squared(c);
            } else {
                lo = c;
                c = d;
                fc = fd;
                d = lo + RATIO * (hi - lo);
                fd = squared(d);
            }
        }
        let v_local = 0.5 * (lo + hi);
        let d2 = squared(v_local);
        if d2 <= (tol * tol).max(1e-10) {
            if closed_v {
                v_local.rem_euclid(1.0)
            } else {
                v_local.clamp(0.0, 1.0)
            }
        } else {
            surface.closest_point(point, None, tol)?.v
        }
    } else {
        surface.closest_point(point, None, tol)?.v
    };

    let v = if closed_v {
        match prev_v {
            Some(pv) => v_raw - (v_raw - pv).round(),
            None => v_raw,
        }
    } else {
        v_raw
    };

    let v_eval = if closed_v {
        v.rem_euclid(1.0)
    } else {
        v.clamp(0.0, 1.0)
    };
    let u = if on_axis {
        prev_u.unwrap_or(0.0)
    } else {
        let (right, up) = CurveDef::basis(axis);
        let at = generator.point_at(v_eval) - axis_origin;
        let gen_across = at - axis * at.dot(axis);
        if gen_across.length() <= 1e-12 {
            prev_u.unwrap_or(0.0)
        } else {
            let raw_u = across.dot(up).atan2(across.dot(right))
                - gen_across.dot(up).atan2(gen_across.dot(right));
            match prev_u {
                Some(pu) => raw_u - ((raw_u - pu) / TAU).round() * TAU,
                None => raw_u,
            }
        }
    };
    Some((u, v, on_axis))
}

/// One sampled boundary quadrature station in unwrapped `(u, v)` space.
struct Station {
    u: f64,
    v: f64,
    du: f64,
    dv: f64,
}

/// Green's-theorem 16-point Gauss-Legendre `(u, v)` boundary integration for trimmed/hole
/// `SurfaceDef::Revolution` faces.
fn revolution_trimmed_integrals(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    axis_origin: Point3,
    axis: Vector3,
    generator: &CurveDef,
) -> (f64, f64) {
    let closed_v = generator.point_at(0.0).distance(generator.point_at(1.0))
        <= body.tolerance.linear().max(1e-7);
    let tol = face
        .tolerance
        .linear()
        .max(body.tolerance.linear())
        .max(1e-5);
    let states_holes = face.states_holes();

    let mut total_area = 0.0;
    let mut total_vol = 0.0;
    let mut periodic_u_uv_area = 0.0;
    let mut periodic_u_area = 0.0;
    let mut periodic_u_vol = 0.0;
    let mut periodic_v_uv_area = 0.0;
    let mut periodic_v_area = 0.0;
    let mut periodic_v_vol = 0.0;
    let mut u_winding_loops: Vec<(Vec<Station>, f64)> = Vec::new();
    let mut closed_loops: Vec<(usize, bool, f64, f64, f64)> = Vec::new();

    let ctx = RevContext {
        surface,
        axis_origin,
        axis,
        generator,
        closed_v,
        tol,
    };

    for (loop_index, loop_) in face.loops.iter().enumerate() {
        let mut stations: Vec<Station> = Vec::new();
        let mut prev_u: Option<f64> = None;
        let mut prev_v: Option<f64> = None;
        let mut loop_du = 0.0;
        let mut loop_dv = 0.0;

        for coedge in &loop_.coedges {
            let valid = spatial_steps(body, coedge, |point, dp| {
                let (u, v, on_axis) = project_revolution_point(&ctx, point, prev_u, prev_v)?;
                if !on_axis {
                    prev_u = Some(u);
                }
                prev_v = Some(v);

                let v_eval = if closed_v {
                    v.rem_euclid(1.0)
                } else {
                    v.clamp(0.0, 1.0)
                };
                let sample = surface.eval(u, v_eval);
                let g11 = sample.du.dot(sample.du);
                let g12 = sample.du.dot(sample.dv);
                let g22 = sample.dv.dot(sample.dv);
                let det = g11 * g22 - g12 * g12;
                let (du, dv) = if g11 > 1e-24 && det.abs() > 1e-24 * g11 * g22 {
                    let b1 = dp.dot(sample.du);
                    let b2 = dp.dot(sample.dv);
                    ((g22 * b1 - g12 * b2) / det, (g11 * b2 - g12 * b1) / det)
                } else if g22 > 1e-24 {
                    (0.0, dp.dot(sample.dv) / g22)
                } else {
                    (0.0, 0.0)
                };
                loop_du += du;
                loop_dv += dv;
                stations.push(Station { u, v, du, dv });
                Some(())
            });
            if valid.is_none() {
                return (f64::NAN, f64::NAN);
            }
        }
        if stations.is_empty() {
            continue;
        }

        let is_hole = if states_holes { loop_.internal } else { false };

        if !is_hole && loop_du.abs() > 1e-3 {
            u_winding_loops.push((stations, loop_du));
            continue;
        }

        // Closed loop in `(u, v)` (or `v`-winding rim loop on a closed generator):
        // integrate `∮ G(u, v) dv` using the closed-form `u`-antiderivatives.
        let mut uv_area = 0.0;
        let mut area_loop = 0.0;
        let mut vol_loop = 0.0;
        for st in &stations {
            let v_eval = if closed_v {
                st.v.rem_euclid(1.0)
            } else {
                st.v.clamp(0.0, 1.0)
            };
            let (area_density, c0, cc, cs) =
                meridian_coefficients(axis_origin, axis, generator, v_eval);
            uv_area += st.u * st.dv;
            area_loop += st.u * area_density * st.dv;
            let gv = c0 * st.u + cc * st.u.sin() - cs * st.u.cos();
            vol_loop += gv * st.dv;
        }

        if !is_hole && closed_v && loop_dv.abs() > 1e-3 {
            periodic_v_uv_area += uv_area;
            periodic_v_area += area_loop;
            periodic_v_vol += vol_loop;
        } else if uv_area.abs() > 1e-14 {
            closed_loops.push((loop_index, loop_.internal, uv_area, area_loop, vol_loop));
        }
    }

    if !u_winding_loops.is_empty() {
        let total_u_wind: f64 = u_winding_loops.iter().map(|(_, du)| *du).sum();
        let v_ref = if total_u_wind.abs() <= 1e-3 {
            // Balanced paired `u`-winding rims (periodic band): any common `v_ref` cancels
            // identically across opposite-winding rims.
            u_winding_loops[0].0[0].v
        } else {
            // Singly bounded `u`-winding cap closed at a collapsed pole on the revolution axis.
            // Anchor `v_ref` at the collapsed pole so `F(u, v_pole) = 0` identically and `∮ (-F du)`
            // over the physical rim recovers the exact cap integral (including oblique rims and
            // off-origin translations).
            if closed_v || (total_u_wind.abs() - TAU).abs() > 0.25 * TAU {
                return (f64::NAN, f64::NAN);
            }
            let toward_upper = total_u_wind * face.sense.sign() > 0.0;
            let radial_at = |v: f64| {
                let offset = generator.point_at(v.clamp(0.0, 1.0)) - axis_origin;
                (offset - axis * offset.dot(axis)).length()
            };
            let pole_tol = tol.max(1e-7);
            let default_end = if toward_upper { 1.0 } else { 0.0 };
            let domain_end = face
                .domain
                .map(|d| if toward_upper { d.v1 } else { d.v0 })
                .filter(|v| (0.0..=1.0).contains(v));
            let v_pole = if let Some(dv) = domain_end
                && radial_at(dv) <= pole_tol
            {
                dv
            } else if radial_at(default_end) <= pole_tol {
                default_end
            } else {
                return (f64::NAN, f64::NAN);
            };
            let valid_side = u_winding_loops.iter().all(|(sts, _)| {
                sts.iter().all(|st| {
                    if toward_upper {
                        st.v <= v_pole + 1e-6
                    } else {
                        st.v >= v_pole - 1e-6
                    }
                })
            });
            if !valid_side {
                return (f64::NAN, f64::NAN);
            }
            v_pole
        };

        for (stations, _) in &u_winding_loops {
            let mut uv_area = 0.0;
            let mut area_loop = 0.0;
            let mut vol_loop = 0.0;
            // Cache constant-v circular rims (the common case) so 1D meridian quadrature runs once.
            let v_first = stations[0].v;
            let constant_v = stations.iter().all(|s| (s.v - v_first).abs() <= 1e-12);
            if constant_v {
                let (fa, fc0, fcc, fcs) =
                    integrate_meridian_v(axis_origin, axis, generator, v_ref, v_first, closed_v);
                for st in stations {
                    uv_area += -(st.v - v_ref) * st.du;
                    area_loop += -fa * st.du;
                    let fv = fc0 + fcc * st.u.cos() + fcs * st.u.sin();
                    vol_loop += -fv * st.du;
                }
            } else {
                for st in stations {
                    let (fa, fc0, fcc, fcs) =
                        integrate_meridian_v(axis_origin, axis, generator, v_ref, st.v, closed_v);
                    uv_area += -(st.v - v_ref) * st.du;
                    area_loop += -fa * st.du;
                    let fv = fc0 + fcc * st.u.cos() + fcs * st.u.sin();
                    vol_loop += -fv * st.du;
                }
            }
            periodic_u_uv_area += uv_area;
            periodic_u_area += area_loop;
            periodic_u_vol += vol_loop;
        }
    }

    if periodic_u_uv_area.abs() > 1e-14 {
        let orient = periodic_u_uv_area.signum();
        total_area += orient * periodic_u_area;
        total_vol += orient * periodic_u_vol;
    }
    if periodic_v_uv_area.abs() > 1e-14 {
        let orient = periodic_v_uv_area.signum();
        total_area += orient * periodic_v_area;
        total_vol += orient * periodic_v_vol;
    }
    let has_winding = periodic_u_uv_area.abs() > 1e-14 || periodic_v_uv_area.abs() > 1e-14;
    for (loop_index, internal, uv_area, area_loop, vol_loop) in closed_loops {
        let hole = if states_holes {
            internal
        } else {
            has_winding || loop_index > 0
        };
        let orient = if hole {
            -uv_area.signum()
        } else {
            uv_area.signum()
        };
        total_area += orient * area_loop;
        total_vol += orient * vol_loop;
    }

    (total_area.abs(), total_vol)
}
