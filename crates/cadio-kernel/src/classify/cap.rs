//! An oriented circular boundary on a sphere separates two complementary
//! faces. Longitude parity alone cannot say which one the face occupies.
use super::{Body, CurveDef, Face, Point3, SurfaceDef, SurfaceEval, Vector3};
use crate::wall::ParameterBox;
use std::f64::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy)]
pub(crate) struct Cap {
    centre: Point3,
    radius: f64,
    pub(crate) axis: Vector3,
    rim: Point3,
    rim_radius: f64,
}

impl Cap {
    pub(crate) fn of(body: &Body, face: &Face) -> Option<Self> {
        let SurfaceDef::Sphere { centre, radius } = *body.surface(face.surface)? else {
            return None;
        };
        let [ring] = face.loops.as_slice() else {
            return None;
        };
        if ring.internal {
            return None;
        }
        let arc = |c: &cadio_model::Coedge| {
            let edge = body.edge(c.edge)?;
            let CurveDef::Circle {
                centre,
                normal,
                radius,
                span,
                ..
            } = *body.curve(edge.curve)?
            else {
                return None;
            };
            let sweep = span * c.sense.sign() * body.edge_curve_sense(edge).sign();
            Some((
                centre,
                normal.normalized()? * sweep.signum(),
                radius,
                span.abs(),
            ))
        };
        let (first, rest) = ring.coedges.split_first()?;
        let (rim, normal, rim_radius, mut angle) = arc(first)?;
        let tol = body.tolerance.linear();
        for c in rest {
            let (p, n, r, turn) = arc(c)?;
            if p.distance(rim) > tol
                || (r - rim_radius).abs() > tol
                || (n - normal).length() * radius > tol
            {
                return None;
            }
            angle += turn;
        }
        let mut axis = normal * face.sense.sign();
        // A full latitude band states which side it keeps, even when
        // complementary patches use the same rim traversal. A loose
        // support box or a tilted trim cannot supply this information.
        if let Some(d) = super::usable_domain(face)
            && cadio_model::orientation::whole_rim(d.u1 - d.u0)
            && normal.x.hypot(normal.y) * radius <= tol
        {
            let at_rim = |v: f64| (radius * v.sin() - (rim.z - centre.z)).abs() <= tol;
            let north = d.v1 >= FRAC_PI_2 && at_rim(d.v0);
            let south = d.v0 <= -FRAC_PI_2 && at_rim(d.v1);
            if north != south && north != (axis.z > 0.) {
                axis = axis * -1.;
            }
        }
        cadio_model::orientation::whole_rim(angle).then_some(Self {
            centre,
            radius,
            axis,
            rim,
            rim_radius,
        })
    }

    pub(super) fn contains(self, uv: (f64, f64)) -> bool {
        let s = SurfaceDef::Sphere {
            centre: self.centre,
            radius: self.radius,
        };
        (s.eval(uv.0, uv.1).point - self.rim).dot(self.axis) >= 0.
    }

    pub(super) fn pole(self) -> Point3 {
        self.centre + self.axis * self.radius
    }

    pub(crate) fn range(self) -> ParameterBox {
        let latitude = self.axis.z.clamp(-1., 1.).asin();
        let arc = self
            .rim_radius
            .atan2((self.rim - self.centre).dot(self.axis));
        (
            (0., TAU),
            (
                (latitude - arc).max(-FRAC_PI_2),
                (latitude + arc).min(FRAC_PI_2),
            ),
        )
    }

    /// Each extremum is a sphere pole if retained, otherwise it lies
    /// on the circle projected onto that coordinate.
    pub(crate) fn bounds(self) -> [[f64; 3]; 2] {
        let c = self.centre;
        let r = self.rim;
        let n = self.axis;
        let height = (r - c).dot(n);
        [-1., 1.].map(|sign| {
            [(c.x, r.x, n.x), (c.y, r.y, n.y), (c.z, r.z, n.z)].map(|(origin, rim, axis)| {
                if sign * self.radius * axis >= height {
                    origin + sign * self.radius
                } else {
                    rim + sign * self.rim_radius * (1. - axis * axis).max(0.).sqrt()
                }
            })
        })
    }
}
