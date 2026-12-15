//! A disk has one physical rim even though its parameter rectangle has four sides.

use super::{NurbsSurface, Point3, evaluate, invert};
use cadio_model::Face;

pub(crate) enum Region {
    Full,
    Polar(PolarRim),
    Trimmed,
}

pub(crate) struct PolarRim {
    pub along_u: bool,
    pub angles: Vec<f64>,
    pub rim: f64,
    pub pole: f64,
    pub forward: bool,
}

impl PolarRim {
    pub fn uv(&self, angle: f64, radial: f64) -> (f64, f64) {
        if self.along_u {
            (angle, radial)
        } else {
            (radial, angle)
        }
    }
}

/// Only a clamped end interpolates its boundary control row.
pub(super) fn collapsed(surface: &NurbsSurface, along_u: bool, side: usize) -> bool {
    let (knots, degree) = if along_u {
        (&surface.knots_v, surface.degree_v)
    } else {
        (&surface.knots_u, surface.degree_u)
    };
    let end = side * (knots.len() - 1);
    if knots[end] != knots[end.abs_diff(degree)] {
        return false;
    }
    let net = &surface.control;
    let (rows, cols) = (net.len(), net[0].len());
    let at = |i: usize| {
        if along_u {
            net[i][side * (cols - 1)]
        } else {
            net[side * (rows - 1)][i]
        }
    };
    let count = if along_u { rows } else { cols };
    (1..count).all(|i| at(i).distance(at(0)) <= 1e-9)
}

/// Return the periodic coordinate and the unique collapsed end of its
/// transverse coordinate. A patch with two poles needs an explicit side.
pub(crate) fn polar_axis(surface: &NurbsSurface) -> Option<(bool, usize)> {
    [true, false].into_iter().find_map(|along_u| {
        let side = match (
            collapsed(surface, along_u, 0),
            collapsed(surface, along_u, 1),
        ) {
            (true, false) => 0,
            (false, true) => 1,
            _ => return None,
        };
        crate::nurbs_intersect::closes_along(surface, along_u).then_some((along_u, side))
    })
}

/// A full rim is a line in UV. Require both a collapsed opposite side and one
/// complete traversal of the boundary. An interior latitude is still a trim.
pub(super) fn polar_rim(
    surface: &NurbsSurface,
    points: &[Point3],
    tolerance: f64,
) -> Option<PolarRim> {
    if points.len() < 3 {
        return None;
    }
    let (us, vs) = surface.domain();
    for along_u in [true, false] {
        let (angular, radial) = if along_u { (us, vs) } else { (vs, us) };
        let period = angular[1] - angular[0];
        for side in [0, 1] {
            if !collapsed(surface, along_u, side)
                || !crate::nurbs_intersect::closes_along(surface, along_u)
            {
                continue;
            }
            let mut polar = PolarRim {
                along_u,
                angles: Vec::with_capacity(points.len()),
                rim: radial[1 - side],
                pole: radial[side],
                forward: false,
            };
            for &point in points {
                let (u, v) = invert(surface, point, tolerance)?;
                let angle = if along_u { u } else { v };
                let (u, v) = polar.uv(angle, polar.rim);
                if evaluate(surface, u, v).0.distance(point) > tolerance {
                    break;
                }
                polar.angles.push(angle);
            }
            if polar.angles.len() != points.len() {
                continue;
            }
            let mut last = polar.angles[points.len() - 1];
            let mut turns = 0.0;
            let mut length = 0.0;
            for &angle in &polar.angles {
                let step = (angle - last) / period;
                let step = step - step.round();
                if step == 0. || step.abs() == 0.5 {
                    return None;
                }
                turns += step;
                length += step.abs();
                last = angle;
            }
            if (turns.abs() - 1.).abs() < 1e-9 && (length - 1.).abs() < 1e-9 {
                polar.forward = (turns * (polar.pole - polar.rim) > 0.) == along_u;
                return Some(polar);
            }
        }
    }
    None
}

pub(crate) fn region(
    face: &Face,
    surface: &NurbsSurface,
    rings: &[Vec<Point3>],
    tolerance: f64,
) -> Region {
    if face.loops.len() > 1 {
        return Region::Trimmed;
    }
    let Some(outer) = rings.first() else {
        return Region::Full;
    };
    if let Some(polar) = polar_rim(surface, outer, tolerance) {
        return Region::Polar(polar);
    }
    let share = super::stated_coverage(face, surface)
        .or_else(|| super::parameter_coverage(surface, outer, tolerance));
    if share.is_some_and(|s| s < 1. - 1e-6) {
        Region::Trimmed
    } else {
        Region::Full
    }
}
