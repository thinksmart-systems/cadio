//! Fit a spatial trim and its image on each offset wall to the same tolerance.
use super::{bspline_basis_row, clamped_uniform_knots, greville_abscissae, solve_linear_system};
use crate::surface_eval::SurfaceEval;
use cadio_model::{CurveDef, NurbsCurve2, PCurve, Point2, SurfaceDef};

/// An offset can meet its tangent extension in a short span. Refine the
/// offending spans instead of checking a fixed grid across the whole edge.
pub(super) fn cubic<const N: usize, T>(
    sample: impl Fn(f64) -> Option<[f64; N]>,
    build: impl Fn(Vec<[f64; N]>, Vec<f64>) -> Option<T>,
    agrees: impl Fn(&T, f64) -> bool,
) -> Option<T> {
    let mut knots = clamped_uniform_knots(0., 1., 3, 9);
    while knots.len() <= 260 {
        let stations = greville_abscissae(&knots, 3);
        let basis: Vec<_> = stations
            .iter()
            .map(|&t| bspline_basis_row(&knots, 3, stations.len(), t))
            .collect();
        let rhs: Vec<_> = stations.into_iter().map(&sample).collect::<Option<_>>()?;
        let curve = build(solve_linear_system(&basis, &rhs)?, knots.clone())?;
        let mut extra = Vec::new();
        for span in knots.windows(2).filter(|k| k[1] > k[0]) {
            if [0.25, 0.5, 0.75]
                .into_iter()
                .any(|f| !agrees(&curve, span[0] + f * (span[1] - span[0])))
            {
                extra.push((span[0] + span[1]) * 0.5);
            }
        }
        if extra.is_empty() {
            return Some(curve);
        }
        knots.extend(extra);
        knots.sort_by(f64::total_cmp);
    }
    None
}

pub(super) fn on_surface(surface: &SurfaceDef, edge: &CurveDef, tol: f64) -> Option<PCurve> {
    let trim = cubic(
        |t| {
            let hit = surface.closest_point(edge.point_at(t), None, tol)?;
            Some([hit.u, hit.v])
        },
        |points, knots| {
            let weights = vec![1.; points.len()];
            let control = points.into_iter().map(|[u, v]| Point2::new(u, v)).collect();
            NurbsCurve2::new(3, control, weights, knots)
                .ok()
                .map(PCurve::Nurbs2)
        },
        |trim, t| {
            let uv = trim.point_at(t);
            surface.eval(uv.x, uv.y).point.distance(edge.point_at(t)) <= tol
        },
    )?;
    crate::pcurve::agrees(surface, edge, &trim, tol).then_some(trim)
}
