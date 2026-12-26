//! Trimmed face parameter-domain inference on Engineering Model surfaces.

use std::f64::consts::{PI, TAU};

use cadio_model::{Body, Domain, Loop, Sense, SurfaceDef, SurfaceRef};

use super::SurfaceEval;

/// Infer the trimmed parameter domain of a partial-turn [`SurfaceDef::Revolution`] face from its
/// single outer boundary loop so mass integrals and tessellation cover only the trimmed patch.
///
/// Returns `None` for non-revolution surfaces, multi-loop faces, full-turn (`>= 2π`) revolutions,
/// or loops whose sample points cannot be projected onto the surface.
pub fn infer_revolution_face_domain(
    body: &Body,
    surface: SurfaceRef,
    loops: &[Loop],
) -> Option<Domain> {
    let surf = body.surface(surface)?;
    let SurfaceDef::Revolution {
        axis_origin,
        axis_dir,
        ..
    } = surf
    else {
        return None;
    };
    let [outer] = loops else { return None };
    let axis = axis_dir.normalized()?;

    let mut prev_u: Option<f64> = None;
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;

    for coedge in &outer.coedges {
        let edge = body.edge(coedge.edge)?;
        let curve = body.curve(edge.curve)?;
        for step in 0..=8 {
            let s = step as f64 / 8.0;
            let t = match coedge.sense {
                Sense::Forward => s,
                Sense::Reversed => 1.0 - s,
            };
            let pt = curve.point_at(t);
            let proj = surf.closest_point(pt, None, edge.tolerance.linear().max(1e-6))?;
            let (mut u, v) = (proj.u, proj.v);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
            let rel = pt - *axis_origin;
            let radial = (rel - axis * rel.dot(axis)).length();
            if radial > 1e-9 {
                if let Some(prev) = prev_u {
                    while u - prev > PI {
                        u -= TAU;
                    }
                    while prev - u > PI {
                        u += TAU;
                    }
                }
                prev_u = Some(u);
                u_min = u_min.min(u);
                u_max = u_max.max(u);
            }
        }
    }
    if !(u_min.is_finite() && u_max.is_finite() && v_min.is_finite() && v_max.is_finite()) {
        return None;
    }
    let u_span = u_max - u_min;
    let v_span = v_max - v_min;
    if u_span <= 1e-6 || u_span >= TAU - 1e-4 || v_span <= 1e-6 {
        return None;
    }
    let shift = if u_min < -1e-9 || u_min >= TAU {
        -(u_min / TAU).floor() * TAU
    } else {
        0.0
    };
    Some(Domain::new(
        u_min + shift,
        u_max + shift,
        v_min.clamp(0.0, 1.0),
        v_max.clamp(0.0, 1.0),
    ))
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "unit tests fail fast")]
mod tests {
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

    use cadio_model::{
        Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Loop, Point3, Sense,
        SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
    };

    use super::infer_revolution_face_domain;

    /// Build a body holding a revolution of the vertical line `(R, 0, 0) -> (R, 0, 10)` about `+Z`
    /// plus a 4-edge rectangular loop spanning `u in [u0, u1]` and `v in [v0, v1]`.
    fn revolution_patch_fixture(u0: f64, u1: f64, v0: f64, v1: f64) -> (Body, SurfaceRef, Loop) {
        let r = 5.0;
        let h = 10.0;
        let tol = Tolerance::default();
        let pt = |u: f64, v: f64| Point3::new(r * u.cos(), r * u.sin(), h * v);
        let p00 = pt(u0, v0);
        let p10 = pt(u1, v0);
        let p11 = pt(u1, v1);
        let p01 = pt(u0, v1);
        let z_axis = Vector3::new(0.0, 0.0, 1.0);

        let vertices: Vec<Vertex> = [p00, p10, p11, p01]
            .into_iter()
            .enumerate()
            .map(|(i, point)| Vertex {
                id: EntityId::new((i + 1) as u64),
                point,
                tolerance: tol,
            })
            .collect();
        let line = |a: Point3, b: Point3| CurveDef::Line {
            origin: a,
            direction: (b - a).normalized().expect("non-zero segment"),
            length: a.distance(b),
        };
        let curves = vec![
            CurveDef::arc_between(Point3::new(0.0, 0.0, h * v0), z_axis, r, p00, p10, true),
            line(p10, p11),
            CurveDef::arc_between(Point3::new(0.0, 0.0, h * v1), z_axis, r, p11, p01, false),
            line(p01, p00),
        ];
        let edges: Vec<Edge> = [(1, 2, 0), (2, 3, 1), (3, 4, 2), (4, 1, 3)]
            .into_iter()
            .enumerate()
            .map(|(i, (a, b, c))| Edge {
                id: EntityId::new(100 + i as u64),
                vertices: [EntityId::new(a), EntityId::new(b)],
                curve: CurveRef(c),
                tolerance: tol,
            })
            .collect();
        let loop_ = Loop {
            coedges: edges
                .iter()
                .map(|e| Coedge {
                    edge: e.id,
                    sense: Sense::Forward,
                    pcurve: None,
                })
                .collect(),
            split: None,
            internal: false,
        };
        let generator = CurveDef::Line {
            origin: Point3::new(r, 0.0, 0.0),
            direction: z_axis,
            length: h,
        };
        let surf = SurfaceDef::Revolution {
            generator: Box::new(generator),
            axis_origin: Point3::new(0.0, 0.0, 0.0),
            axis_dir: z_axis,
        };
        let body = Body {
            id: EntityId::new(1),
            kind: BodyKind::Sheet,
            sweep: None,
            tolerance: tol,
            vertices,
            edges,
            curves,
            surfaces: vec![surf],
            shells: Vec::new(),
        };
        (body, SurfaceRef(0), loop_)
    }

    #[test]
    fn infers_partial_turn_and_sub_v_domain() {
        let (body, surf, outer) = revolution_patch_fixture(0.0, FRAC_PI_2, 0.25, 0.75);
        let dom = infer_revolution_face_domain(&body, surf, &[outer]).expect("partial domain");
        assert!((dom.u0 - 0.0).abs() < 1e-6, "u0={}", dom.u0);
        assert!((dom.u1 - FRAC_PI_2).abs() < 1e-6, "u1={}", dom.u1);
        assert!((dom.v0 - 0.25).abs() < 1e-6, "v0={}", dom.v0);
        assert!((dom.v1 - 0.75).abs() < 1e-6, "v1={}", dom.v1);
    }

    #[test]
    fn unwraps_seam_crossing_partial_turn_without_collapsing_span() {
        let (body, surf, outer) = revolution_patch_fixture(-FRAC_PI_4, FRAC_PI_4, 0.0, 1.0);
        let dom = infer_revolution_face_domain(&body, surf, &[outer]).expect("seam domain");
        assert!(dom.u0 >= -1e-9 && dom.u0 < TAU, "u0={}", dom.u0);
        assert!(
            ((dom.u1 - dom.u0) - FRAC_PI_2).abs() < 1e-6,
            "u_span={}",
            dom.u1 - dom.u0
        );
        assert!((dom.v0 - 0.0).abs() < 1e-6);
        assert!((dom.v1 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn returns_none_for_non_revolution_and_multi_loop_faces() {
        let (mut body, surf, outer) = revolution_patch_fixture(0.0, FRAC_PI_2, 0.0, 1.0);
        assert!(
            infer_revolution_face_domain(&body, surf, &[outer.clone(), outer.clone()]).is_none()
        );
        body.surfaces[0] = SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
        };
        assert!(infer_revolution_face_domain(&body, surf, &[outer]).is_none());
    }
}
